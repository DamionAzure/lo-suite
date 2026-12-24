//! The VST3 side. VST3 splits a plugin in two: a processor (audio thread, events, saved settings) and an edit
//! controller (the parameters as the host's UI sees them). The host passes parameter changes between them.
use crate::synth::*;
use std::cell::UnsafeCell;
use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicU64, Ordering};
use vst3::Steinberg::Vst::*;
use vst3::Steinberg::*;
use vst3::{Class, ComRef, ComWrapper, uid};

const PROCESSOR_CID: TUID = uid(0x7C1A5E20, 0x4B0D4F7A, 0x9C2E11D4, 0x63A0C701);
const CONTROLLER_CID: TUID = uid(0x7C1A5E20, 0x4B0D4F7A, 0x9C2E11D4, 0x63A0C702);
/// Room for this many notes and parameter points in one block without allocating.
const EVENTS: usize = 4096;

fn copy_ascii(src: &str, dst: &mut [c_char]) {
    dst.fill(0);
    let n = dst.len() - 1;
    for (d, b) in dst.iter_mut().zip(src.bytes().take(n)) {
        *d = b as c_char;
    }
}

fn copy_wide(src: &str, dst: &mut [TChar]) {
    dst.fill(0);
    let n = dst.len() - 1;
    for (d, c) in dst.iter_mut().zip(src.encode_utf16().take(n)) {
        *d = c as TChar;
    }
}

struct Values([AtomicU64; 2]);

impl Values {
    fn new() -> Values {
        Values(DEFAULTS.map(|v| AtomicU64::new(v.to_bits())))
    }
    fn get(&self) -> [f64; 2] {
        [0, 1].map(|i| f64::from_bits(self.0[i].load(Ordering::Relaxed)))
    }
    fn set(&self, i: usize, v: f64) {
        self.0[i].store(sanitize(i, v).to_bits(), Ordering::Relaxed);
    }
}

/// # Safety
/// `stream` is null or a live host stream.
unsafe fn read_state(stream: *mut IBStream) -> Option<[f64; 2]> {
    let stream = unsafe { ComRef::from_raw(stream) }?;
    let mut bytes = [0u8; STATE_LEN];
    let mut at = 0;
    while at < STATE_LEN {
        let mut n = 0;
        let r = unsafe { stream.read(bytes[at..].as_mut_ptr().cast(), (STATE_LEN - at) as i32, &mut n) };
        if r != kResultOk || n <= 0 {
            return None;
        }
        at += n as usize;
    }
    decode_state(&bytes)
}

enum Change {
    Note(i16, f32),
    Param(usize, f64),
}

struct Audio {
    synth: Synth,
    rate: f64,
    max_frames: usize,
    /// (sample offset, arrival order, what), sorted before rendering.
    pending: Vec<(usize, usize, Change)>,
}

struct Processor {
    values: Values,
    audio: UnsafeCell<Audio>,
}

impl Class for Processor {
    type Interfaces = (IComponent, IAudioProcessor, IProcessContextRequirements);
}

impl Processor {
    fn new() -> Processor {
        Processor { values: Values::new(), audio: UnsafeCell::new(Audio { synth: Synth::default(), rate: 44_100.0, max_frames: 4096, pending: Vec::new() }) }
    }

    /// # Safety
    /// Only from calls a VST3 host never runs at the same time as each other: setup, setActive and process.
    #[allow(clippy::mut_from_ref)]
    unsafe fn audio(&self) -> &mut Audio {
        unsafe { &mut *self.audio.get() }
    }
}

impl IPluginBaseTrait for Processor {
    unsafe fn initialize(&self, _context: *mut FUnknown) -> tresult {
        kResultOk
    }
    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

impl IComponentTrait for Processor {
    unsafe fn getControllerClassId(&self, class_id: *mut TUID) -> tresult {
        unsafe { *class_id = CONTROLLER_CID };
        kResultOk
    }
    unsafe fn setIoMode(&self, _: IoMode) -> tresult {
        kResultOk
    }
    unsafe fn getBusCount(&self, media: MediaType, dir: BusDirection) -> i32 {
        let audio_out = media as MediaTypes == MediaTypes_::kAudio && dir as BusDirections == BusDirections_::kOutput;
        let notes_in = media as MediaTypes == MediaTypes_::kEvent && dir as BusDirections == BusDirections_::kInput;
        i32::from(audio_out || notes_in)
    }
    unsafe fn getBusInfo(&self, media: MediaType, dir: BusDirection, index: i32, bus: *mut BusInfo) -> tresult {
        if index != 0 || unsafe { self.getBusCount(media, dir) } == 0 {
            return kInvalidArgument;
        }
        let bus = unsafe { &mut *bus };
        let notes = media as MediaTypes == MediaTypes_::kEvent;
        bus.mediaType = media;
        bus.direction = dir;
        bus.channelCount = if notes { 16 } else { 2 };
        copy_wide(if notes { "Notes" } else { "Output" }, &mut bus.name);
        bus.busType = BusTypes_::kMain as BusType;
        bus.flags = BusInfo_::BusFlags_::kDefaultActive as u32;
        kResultOk
    }
    unsafe fn getRoutingInfo(&self, _: *mut RoutingInfo, _: *mut RoutingInfo) -> tresult {
        kNotImplemented
    }
    unsafe fn activateBus(&self, media: MediaType, dir: BusDirection, index: i32, _: TBool) -> tresult {
        if index == 0 && unsafe { self.getBusCount(media, dir) } == 1 { kResultOk } else { kInvalidArgument }
    }
    unsafe fn setActive(&self, state: TBool) -> tresult {
        let a = unsafe { self.audio() };
        if state != 0 {
            if !a.synth.activate(a.rate, a.max_frames, self.values.get()) {
                return kResultFalse;
            }
            a.pending = Vec::with_capacity(EVENTS);
        } else {
            a.synth.deactivate();
        }
        kResultOk
    }
    unsafe fn setState(&self, state: *mut IBStream) -> tresult {
        match unsafe { read_state(state) } {
            Some(v) => {
                self.values.set(0, v[0]);
                self.values.set(1, v[1]);
                kResultOk
            }
            None => kResultFalse,
        }
    }
    unsafe fn getState(&self, state: *mut IBStream) -> tresult {
        let Some(stream) = (unsafe { ComRef::from_raw(state) }) else { return kInvalidArgument };
        let mut bytes = encode_state(self.values.get());
        let mut at = 0;
        while at < STATE_LEN {
            let mut n = 0;
            let r = unsafe { stream.write(bytes[at..].as_mut_ptr().cast(), (STATE_LEN - at) as i32, &mut n) };
            if r != kResultOk || n <= 0 {
                return kResultFalse;
            }
            at += n as usize;
        }
        kResultOk
    }
}

impl IAudioProcessorTrait for Processor {
    unsafe fn setBusArrangements(&self, _: *mut SpeakerArrangement, num_ins: i32, outputs: *mut SpeakerArrangement, num_outs: i32) -> tresult {
        if num_ins == 0 && num_outs == 1 && unsafe { *outputs } == SpeakerArr::kStereo { kResultTrue } else { kResultFalse }
    }
    unsafe fn getBusArrangement(&self, dir: BusDirection, index: i32, arr: *mut SpeakerArrangement) -> tresult {
        if dir as BusDirections == BusDirections_::kOutput && index == 0 {
            unsafe { *arr = SpeakerArr::kStereo };
            kResultOk
        } else {
            kInvalidArgument
        }
    }
    unsafe fn canProcessSampleSize(&self, size: i32) -> tresult {
        if size as SymbolicSampleSizes == SymbolicSampleSizes_::kSample32 { kResultTrue } else { kResultFalse }
    }
    unsafe fn getLatencySamples(&self) -> u32 {
        0
    }
    unsafe fn setupProcessing(&self, setup: *mut ProcessSetup) -> tresult {
        let (a, setup) = unsafe { (self.audio(), &*setup) };
        a.rate = setup.sampleRate;
        a.max_frames = setup.maxSamplesPerBlock.max(1) as usize;
        kResultOk
    }
    unsafe fn setProcessing(&self, _: TBool) -> tresult {
        kResultOk
    }
    unsafe fn process(&self, data: *mut ProcessData) -> tresult {
        let (a, data) = unsafe { (self.audio(), &*data) };
        let frames = data.numSamples.max(0) as usize;
        a.pending.clear();
        let mut order = 0;
        let mut add = |pending: &mut Vec<(usize, usize, Change)>, at: i32, what: Change| {
            if pending.len() < EVENTS {
                pending.push(((at.max(0) as usize).min(frames), order, what));
                order += 1;
            }
        };
        if let Some(changes) = unsafe { ComRef::from_raw(data.inputParameterChanges) } {
            for i in 0..unsafe { changes.getParameterCount() } {
                let Some(queue) = (unsafe { ComRef::from_raw(changes.getParameterData(i)) }) else { continue };
                let id = unsafe { queue.getParameterId() } as usize;
                if id >= 2 {
                    continue;
                }
                for p in 0..unsafe { queue.getPointCount() } {
                    let (mut at, mut v) = (0, 0.0);
                    if unsafe { queue.getPoint(p, &mut at, &mut v) } == kResultOk {
                        add(&mut a.pending, at, Change::Param(id, v));
                    }
                }
            }
        }
        if let Some(events) = unsafe { ComRef::from_raw(data.inputEvents) } {
            for i in 0..unsafe { events.getEventCount() } {
                let mut e: Event = unsafe { std::mem::zeroed() };
                if unsafe { events.getEvent(i, &mut e) } == kResultOk && e.r#type as Event_::EventTypes == Event_::EventTypes_::kNoteOnEvent {
                    let n = unsafe { e.__field0.noteOn };
                    if n.velocity > 0.0 {
                        add(&mut a.pending, e.sampleOffset, Change::Note(n.pitch, n.velocity));
                    }
                }
            }
        }
        a.pending.sort_unstable_by_key(|x| (x.0, x.1)); // does not allocate

        // where to write, if the host gave us anywhere this block (a "flush" has no audio)
        let mut out: Option<(*mut *mut f32, usize)> = None;
        if data.numOutputs >= 1 && !data.outputs.is_null() && frames > 0 {
            let bus = unsafe { &mut *data.outputs };
            let channels = unsafe { bus.__field0.channelBuffers32 };
            if !channels.is_null() && bus.numChannels > 0 {
                out = Some((channels, bus.numChannels as usize));
                bus.silenceFlags = 0;
            }
        }
        a.synth.apply(self.values.get()); // includes anything a state load changed
        let mut done = 0;
        for (at, _, what) in a.pending.drain(..) {
            if at > done {
                if let Some((channels, count)) = out {
                    unsafe { a.synth.render(channels, count, done, at) };
                }
                done = at;
            }
            match what {
                Change::Note(key, velocity) => a.synth.note_on(key, velocity),
                Change::Param(i, v) => {
                    self.values.set(i, v);
                    a.synth.apply(self.values.get());
                }
            }
        }
        if let Some((channels, count)) = out {
            unsafe { a.synth.render(channels, count, done, frames) };
        }
        kResultOk
    }
    unsafe fn getTailSamples(&self) -> u32 {
        kInfiniteTail // the music plays on without any input
    }
}

impl IProcessContextRequirementsTrait for Processor {
    unsafe fn getProcessContextRequirements(&self) -> u32 {
        0
    }
}

struct Controller {
    values: Values,
}

impl Class for Controller {
    type Interfaces = (IEditController, IMidiMapping);
}

impl IPluginBaseTrait for Controller {
    unsafe fn initialize(&self, _: *mut FUnknown) -> tresult {
        kResultOk
    }
    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

impl IEditControllerTrait for Controller {
    unsafe fn setComponentState(&self, state: *mut IBStream) -> tresult {
        match unsafe { read_state(state) } {
            Some(v) => {
                self.values.set(0, v[0]);
                self.values.set(1, v[1]);
                kResultOk
            }
            None => kResultFalse,
        }
    }
    // the controller has no settings of its own beyond the processor's
    unsafe fn setState(&self, _: *mut IBStream) -> tresult {
        kResultOk
    }
    unsafe fn getState(&self, _: *mut IBStream) -> tresult {
        kResultOk
    }
    unsafe fn getParameterCount(&self) -> i32 {
        2
    }
    unsafe fn getParameterInfo(&self, index: i32, info: *mut ParameterInfo) -> tresult {
        if !(0..2).contains(&index) {
            return kInvalidArgument;
        }
        let i = index as usize;
        let info = unsafe { &mut *info };
        info.id = i as u32;
        copy_wide(NAMES[i], &mut info.title);
        copy_wide(NAMES[i], &mut info.shortTitle);
        copy_wide("%", &mut info.units);
        info.stepCount = 0;
        info.defaultNormalizedValue = DEFAULTS[i];
        info.unitId = 0;
        info.flags = ParameterInfo_::ParameterFlags_::kCanAutomate as i32;
        kResultOk
    }
    unsafe fn getParamStringByValue(&self, id: u32, value: f64, out: *mut String128) -> tresult {
        if id >= 2 {
            return kInvalidArgument;
        }
        copy_wide(&format!("{:.1}", value * 100.0), unsafe { &mut *out });
        kResultOk
    }
    unsafe fn getParamValueByString(&self, id: u32, text: *mut TChar, out: *mut f64) -> tresult {
        if id >= 2 || text.is_null() {
            return kInvalidArgument;
        }
        let mut units = Vec::new();
        for i in 0..128 {
            let c = unsafe { *text.add(i) };
            if c == 0 {
                break;
            }
            units.push(c as u16);
        }
        match String::from_utf16_lossy(&units).trim().trim_end_matches('%').trim().parse::<f64>() {
            Ok(v) if v.is_finite() => {
                unsafe { *out = (v / 100.0).clamp(0.0, 1.0) };
                kResultOk
            }
            _ => kResultFalse,
        }
    }
    unsafe fn normalizedParamToPlain(&self, _: u32, value: f64) -> f64 {
        value * 100.0
    }
    unsafe fn plainParamToNormalized(&self, _: u32, plain: f64) -> f64 {
        plain / 100.0
    }
    unsafe fn getParamNormalized(&self, id: u32) -> f64 {
        if id < 2 { self.values.get()[id as usize] } else { 0.0 }
    }
    unsafe fn setParamNormalized(&self, id: u32, value: f64) -> tresult {
        if id >= 2 {
            return kInvalidArgument;
        }
        self.values.set(id as usize, value);
        kResultOk
    }
    unsafe fn setComponentHandler(&self, _: *mut IComponentHandler) -> tresult {
        kResultOk
    }
    unsafe fn createView(&self, _: *const c_char) -> *mut IPlugView {
        std::ptr::null_mut() // the host draws the two sliders
    }
}

impl IMidiMappingTrait for Controller {
    unsafe fn getMidiControllerAssignment(&self, bus: i32, _channel: i16, controller: CtrlNumber, id: *mut ParamID) -> tresult {
        // the mod wheel drives Intensity, as in the CLAP build
        if bus == 0 && controller == ControllerNumbers_::kCtrlModWheel as CtrlNumber {
            unsafe { *id = 0 };
            kResultTrue
        } else {
            kResultFalse
        }
    }
}

struct Factory;

impl Class for Factory {
    type Interfaces = (IPluginFactory2,);
}

const CLASSES: [(TUID, &str); 2] = [(PROCESSOR_CID, "Audio Module Class"), (CONTROLLER_CID, "Component Controller Class")];

impl IPluginFactoryTrait for Factory {
    unsafe fn getFactoryInfo(&self, info: *mut PFactoryInfo) -> tresult {
        let info = unsafe { &mut *info };
        copy_ascii("DamionAzure", &mut info.vendor);
        copy_ascii("https://github.com/DamionAzure/lo-suite", &mut info.url);
        copy_ascii("", &mut info.email);
        info.flags = PFactoryInfo_::FactoryFlags_::kUnicode as i32;
        kResultOk
    }
    unsafe fn countClasses(&self) -> i32 {
        CLASSES.len() as i32
    }
    unsafe fn getClassInfo(&self, index: i32, info: *mut PClassInfo) -> tresult {
        let Some((cid, category)) = usize::try_from(index).ok().and_then(|i| CLASSES.get(i)) else { return kInvalidArgument };
        let info = unsafe { &mut *info };
        info.cid = *cid;
        info.cardinality = PClassInfo_::ClassCardinality_::kManyInstances as i32;
        copy_ascii(category, &mut info.category);
        copy_ascii("cstlo audio", &mut info.name);
        kResultOk
    }
    unsafe fn createInstance(&self, cid: FIDString, iid: FIDString, obj: *mut *mut c_void) -> tresult {
        let wanted = unsafe { *(cid as *const TUID) };
        let instance = if wanted == PROCESSOR_CID {
            ComWrapper::new(Processor::new()).to_com_ptr::<FUnknown>()
        } else if wanted == CONTROLLER_CID {
            ComWrapper::new(Controller { values: Values::new() }).to_com_ptr::<FUnknown>()
        } else {
            None
        };
        let Some(instance) = instance else { return kInvalidArgument };
        let p = instance.as_ptr();
        unsafe { ((*(*p).vtbl).queryInterface)(p, iid as *const TUID, obj) }
    }
}

impl IPluginFactory2Trait for Factory {
    unsafe fn getClassInfo2(&self, index: i32, info: *mut PClassInfo2) -> tresult {
        let Some((cid, category)) = usize::try_from(index).ok().and_then(|i| CLASSES.get(i)) else { return kInvalidArgument };
        let info = unsafe { &mut *info };
        info.cid = *cid;
        info.cardinality = PClassInfo_::ClassCardinality_::kManyInstances as i32;
        copy_ascii(category, &mut info.category);
        copy_ascii("cstlo audio", &mut info.name);
        info.classFlags = 0;
        copy_ascii(if index == 0 { "Instrument|Synth" } else { "" }, &mut info.subCategories);
        copy_ascii("DamionAzure", &mut info.vendor);
        copy_ascii(env!("CARGO_PKG_VERSION"), &mut info.version);
        copy_ascii("VST 3.8", &mut info.sdkVersion);
        kResultOk
    }
}

/// The symbol a VST3 host looks for.
#[unsafe(no_mangle)]
pub extern "system" fn GetPluginFactory() -> *mut IPluginFactory {
    ComWrapper::new(Factory).to_com_ptr::<IPluginFactory>().expect("the factory is a factory").into_raw()
}

// Module load and unload hooks, which VST3 names differently on each system.
#[cfg(target_os = "linux")]
#[unsafe(no_mangle)]
pub extern "system" fn ModuleEntry(_: *mut c_void) -> bool {
    true
}
#[cfg(target_os = "linux")]
#[unsafe(no_mangle)]
pub extern "system" fn ModuleExit() -> bool {
    true
}
#[cfg(target_os = "windows")]
#[unsafe(no_mangle)]
pub extern "system" fn InitDll() -> bool {
    true
}
#[cfg(target_os = "windows")]
#[unsafe(no_mangle)]
pub extern "system" fn ExitDll() -> bool {
    true
}
#[cfg(target_os = "macos")]
#[unsafe(no_mangle)]
pub extern "system" fn bundleEntry(_: *mut c_void) -> bool {
    true
}
#[cfg(target_os = "macos")]
#[unsafe(no_mangle)]
pub extern "system" fn bundleExit() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use vst3::ComPtr;

    struct Notes(Vec<(i32, i16)>);
    impl Class for Notes {
        type Interfaces = (IEventList,);
    }
    impl IEventListTrait for Notes {
        unsafe fn getEventCount(&self) -> i32 {
            self.0.len() as i32
        }
        unsafe fn getEvent(&self, index: i32, e: *mut Event) -> tresult {
            let (at, pitch) = self.0[index as usize];
            let mut event: Event = unsafe { std::mem::zeroed() };
            event.sampleOffset = at;
            event.r#type = Event_::EventTypes_::kNoteOnEvent as u16;
            event.__field0.noteOn = NoteOnEvent { channel: 0, pitch, tuning: 0.0, velocity: 1.0, length: 0, noteId: -1 };
            unsafe { *e = event };
            kResultOk
        }
        unsafe fn addEvent(&self, _: *mut Event) -> tresult {
            kNotImplemented
        }
    }

    unsafe fn create<I: vst3::Interface>(cid: TUID) -> ComPtr<I> {
        let factory = unsafe { ComPtr::from_raw(GetPluginFactory()) }.expect("factory");
        let mut obj = std::ptr::null_mut();
        let r = unsafe { factory.createInstance(cid.as_ptr(), I::IID.as_ptr().cast(), &mut obj) };
        assert_eq!(r, kResultOk);
        unsafe { ComPtr::from_raw(obj.cast()) }.expect("instance")
    }

    unsafe fn run(p: &ComPtr<IAudioProcessor>, notes: Vec<(i32, i16)>, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![9.0f32; frames], vec![9.0f32; frames]);
        let mut channels = [l.as_mut_ptr(), r.as_mut_ptr()];
        let mut bus = AudioBusBuffers { numChannels: 2, silenceFlags: 3, __field0: AudioBusBuffers__type0 { channelBuffers32: channels.as_mut_ptr() } };
        let events = ComWrapper::new(Notes(notes)).to_com_ptr::<IEventList>().unwrap();
        let mut data: ProcessData = unsafe { std::mem::zeroed() };
        data.numSamples = frames as i32;
        data.numOutputs = 1;
        data.outputs = &mut bus;
        data.inputEvents = events.as_ptr();
        assert_eq!(unsafe { p.process(&mut data) }, kResultOk);
        assert_eq!(bus.silenceFlags, 0);
        (l, r)
    }

    #[test]
    fn a_host_hears_notes_on_the_right_sample() {
        unsafe {
            let component: ComPtr<IComponent> = create(PROCESSOR_CID);
            let p: ComPtr<IAudioProcessor> = component.cast().expect("also a processor");
            let mut setup = ProcessSetup { processMode: 0, symbolicSampleSize: 0, maxSamplesPerBlock: 4096, sampleRate: 22_050.0 };
            assert_eq!(p.setupProcessing(&mut setup), kResultOk);
            assert_eq!(component.setActive(1), kResultOk);
            assert!(run(&p, vec![], 4096).0.iter().all(|x| *x == 0.0), "silent until a note");
            let (l, r) = run(&p, vec![(1000, EFFECT_KEY + 2)], 4096);
            assert!(l[..1000].iter().all(|x| *x == 0.0), "sound before the note");
            assert!(l[1000..].iter().any(|x| x.abs() > 0.02) && r[1000..].iter().any(|x| x.abs() > 0.02));
            run(&p, vec![(0, TRACK_KEY)], 4096);
            assert!(run(&p, vec![], 4096).0.iter().any(|x| x.abs() > 0.005), "no music");
            assert_eq!(component.setActive(0), kResultOk);
        }
    }

    #[test]
    fn the_mod_wheel_is_intensity_and_the_controller_shows_percent() {
        unsafe {
            let controller: ComPtr<IEditController> = create(CONTROLLER_CID);
            let mapping: ComPtr<IMidiMapping> = controller.cast().expect("maps MIDI controllers");
            let mut id = 99;
            assert_eq!(mapping.getMidiControllerAssignment(0, 0, ControllerNumbers_::kCtrlModWheel as CtrlNumber, &mut id), kResultTrue);
            assert_eq!(id, 0);
            assert_eq!(mapping.getMidiControllerAssignment(0, 0, 7, &mut id), kResultFalse);
            let mut text: String128 = [0; 128];
            assert_eq!(controller.getParamStringByValue(0, 0.25, &mut text), kResultOk);
            let mut back = 0.0;
            assert_eq!(controller.getParamValueByString(0, text.as_mut_ptr(), &mut back), kResultOk);
            assert_eq!(back, 0.25);
        }
    }
}
