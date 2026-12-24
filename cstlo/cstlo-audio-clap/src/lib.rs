//! cstlo-audio as a CLAP and VST3 instrument: a DAW track plays the engine's adaptive music from MIDI notes.
//! This file is the CLAP side; `vst3_plugin.rs` is the VST3 side; `synth.rs` is the instrument they share.
//!
//! | Notes | Does |
//! |---|---|
//! | 35 (B1) | stop the music |
//! | 36–39 (C2–D#2) | play `explore`, `battle`, `focus`, `break` |
//! | 48–52 (C3–E3) | stingers `win`, `lose`, `escaped`, `chime`, `ping` |
//! | 60–68 (C4–G#4) | effects `tick pop hit step thud miss alarm chime select`, louder with velocity |
//!
//! Parameters: **Intensity** (also the mod wheel, CC 1) and **Volume**, both automatable and saved with the project.
//! The music follows the engine's own tempo, not the host's transport.
use clap_sys::audio_buffer::clap_audio_buffer;
use clap_sys::entry::clap_plugin_entry;
use clap_sys::events::*;
use clap_sys::ext::audio_ports::*;
use clap_sys::ext::note_ports::*;
use clap_sys::ext::params::*;
use clap_sys::ext::state::*;
use clap_sys::factory::plugin_factory::*;
use clap_sys::host::clap_host;
use clap_sys::id::{CLAP_INVALID_ID, clap_id};
use clap_sys::plugin::{clap_plugin, clap_plugin_descriptor};
use clap_sys::plugin_features::*;
use clap_sys::process::*;
use clap_sys::stream::{clap_istream, clap_ostream};
use clap_sys::version::CLAP_VERSION;
use std::cell::UnsafeCell;
use std::ffi::{CStr, c_char, c_void};
use std::sync::atomic::{AtomicU64, Ordering};

mod synth;
mod vst3_plugin;
pub use synth::{EFFECTS, STINGERS, TRACKS};
use synth::*;

pub const PLUGIN_ID: &CStr = c"com.github.damionazure.cstlo-audio";
struct Features([*const c_char; 4]);
// SAFETY: the pointers are to static C strings.
unsafe impl Sync for Features {}
static FEATURES: Features = Features([CLAP_PLUGIN_FEATURE_INSTRUMENT.as_ptr(), CLAP_PLUGIN_FEATURE_SYNTHESIZER.as_ptr(), CLAP_PLUGIN_FEATURE_STEREO.as_ptr(), std::ptr::null()]);

static DESCRIPTOR: clap_plugin_descriptor = clap_plugin_descriptor {
    clap_version: CLAP_VERSION,
    id: PLUGIN_ID.as_ptr(),
    name: c"cstlo audio".as_ptr(),
    vendor: c"DamionAzure".as_ptr(),
    url: c"https://github.com/DamionAzure/lo-suite".as_ptr(),
    manual_url: c"https://github.com/DamionAzure/lo-suite".as_ptr(),
    support_url: c"https://github.com/DamionAzure/lo-suite/issues".as_ptr(),
    version: c"0.1.0".as_ptr(),
    description: c"Adaptive music and sound effects from MIDI notes".as_ptr(),
    features: FEATURES.0.as_ptr(),
};

/// The parts any thread may touch (only atomics), with the audio thread's parts in a cell of their own, so a
/// main-thread call (reading a parameter, saving state) never aliases what `process` is using.
struct Plugin {
    clap: clap_plugin,
    /// The host, for telling it that parameter values changed (may be null in tests).
    host: *const clap_host,
    values: [AtomicU64; 2],
    audio: UnsafeCell<Synth>,
}

impl Plugin {
    fn value(&self, i: usize) -> f64 {
        f64::from_bits(self.values[i].load(Ordering::Relaxed))
    }

    fn values(&self) -> [f64; 2] {
        [self.value(0), self.value(1)]
    }

    fn set_value(&self, i: usize, v: f64) {
        let v = sanitize(i, v);
        self.values[i].store(v.to_bits(), Ordering::Relaxed);
    }
}

/// # Safety
/// `header` must point to a live CLAP event of the size it says.
unsafe fn event(a: &mut Synth, me: &Plugin, header: *const clap_event_header) {
    unsafe {
        if (*header).space_id != CLAP_CORE_EVENT_SPACE_ID {
            return;
        }
        match (*header).type_ {
            CLAP_EVENT_NOTE_ON => {
                let n = &*(header as *const clap_event_note);
                a.note_on(n.key, n.velocity as f32);
            }
            CLAP_EVENT_MIDI => {
                let m = &*(header as *const clap_event_midi);
                match (m.data[0] & 0xF0, m.data[1], m.data[2]) {
                    (0x90, key, vel) if vel > 0 => a.note_on(key as i16, vel as f32 / 127.0),
                    (0xB0, 1, v) => {
                        me.set_value(0, v as f64 / 127.0);
                        a.apply(me.values());
                    }
                    _ => {}
                }
            }
            CLAP_EVENT_PARAM_VALUE => {
                let p = &*(header as *const clap_event_param_value);
                if (p.param_id as usize) < 2 {
                    me.set_value(p.param_id as usize, p.value);
                    a.apply(me.values());
                }
            }
            _ => {}
        }
    }
}

/// # Safety
/// `out` is the host's buffer, with at least `to` frames in each channel.
unsafe fn render(a: &mut Synth, out: &clap_audio_buffer, from: usize, to: usize) {
    unsafe { a.render(out.data32, out.channel_count as usize, from, to) }
}

/// # Safety
/// `p` is a pointer this library returned from `create_plugin`.
unsafe fn plugin<'a>(p: *const clap_plugin) -> &'a Plugin {
    unsafe { &*((*p).plugin_data as *const Plugin) }
}

/// # Safety
/// As `plugin`, and only from calls CLAP never runs at the same time as each other: activate, deactivate, reset,
/// process, and flush.
unsafe fn audio<'a>(p: *const clap_plugin) -> &'a mut Synth {
    unsafe { &mut *plugin(p).audio.get() }
}

unsafe extern "C" fn init(_: *const clap_plugin) -> bool {
    true
}

unsafe extern "C" fn destroy(p: *const clap_plugin) {
    drop(unsafe { Box::from_raw((*p).plugin_data as *mut Plugin) });
}

unsafe extern "C" fn activate(p: *const clap_plugin, rate: f64, _min: u32, max: u32) -> bool {
    let (me, a) = unsafe { (plugin(p), audio(p)) };
    a.activate(rate, max as usize, me.values())
}

unsafe extern "C" fn deactivate(p: *const clap_plugin) {
    unsafe { audio(p) }.deactivate();
}

unsafe extern "C" fn start_processing(_: *const clap_plugin) -> bool {
    true
}
unsafe extern "C" fn stop_processing(_: *const clap_plugin) {}

unsafe extern "C" fn reset(p: *const clap_plugin) {
    unsafe { audio(p) }.reset();
}

unsafe extern "C" fn process(p: *const clap_plugin, data: *const clap_process) -> clap_process_status {
    let (me, a) = unsafe { (plugin(p), audio(p)) };
    let data = unsafe { &*data };
    let frames = data.frames_count as usize;
    if data.audio_outputs_count < 1 || data.audio_outputs.is_null() {
        return CLAP_PROCESS_ERROR;
    }
    let out = unsafe { &mut *data.audio_outputs };
    if out.data32.is_null() {
        return CLAP_PROCESS_ERROR;
    }
    a.apply(me.values()); // includes anything a state load changed
    let mut done = 0;
    if !data.in_events.is_null() {
        let list = unsafe { &*data.in_events };
        if let (Some(size), Some(get)) = (list.size, list.get) {
            for i in 0..unsafe { size(data.in_events) } {
                let h = unsafe { get(data.in_events, i) };
                if h.is_null() {
                    continue;
                }
                let at = (unsafe { (*h).time } as usize).min(frames);
                if at > done {
                    unsafe { render(a, out, done, at) };
                    done = at;
                }
                unsafe { event(a, me, h) };
            }
        }
    }
    unsafe { render(a, out, done, frames) };
    out.constant_mask = 0;
    CLAP_PROCESS_CONTINUE
}

unsafe extern "C" fn on_main_thread(_: *const clap_plugin) {}

fn write_name<const N: usize>(dst: &mut [c_char; N], s: &str) {
    dst.fill(0);
    for (d, b) in dst.iter_mut().zip(s.bytes().take(N - 1)) {
        *d = b as c_char;
    }
}

unsafe extern "C" fn audio_count(_: *const clap_plugin, is_input: bool) -> u32 {
    if is_input { 0 } else { 1 }
}
unsafe extern "C" fn audio_get(_: *const clap_plugin, index: u32, is_input: bool, info: *mut clap_audio_port_info) -> bool {
    if is_input || index != 0 {
        return false;
    }
    let info = unsafe { &mut *info };
    info.id = 0;
    write_name(&mut info.name, "Output");
    info.flags = CLAP_AUDIO_PORT_IS_MAIN;
    info.channel_count = 2;
    info.port_type = CLAP_PORT_STEREO.as_ptr();
    info.in_place_pair = CLAP_INVALID_ID;
    true
}
static AUDIO_PORTS: clap_plugin_audio_ports = clap_plugin_audio_ports { count: Some(audio_count), get: Some(audio_get) };

unsafe extern "C" fn note_count(_: *const clap_plugin, is_input: bool) -> u32 {
    if is_input { 1 } else { 0 }
}
unsafe extern "C" fn note_get(_: *const clap_plugin, index: u32, is_input: bool, info: *mut clap_note_port_info) -> bool {
    if !is_input || index != 0 {
        return false;
    }
    let info = unsafe { &mut *info };
    info.id = 0;
    info.supported_dialects = CLAP_NOTE_DIALECT_CLAP | CLAP_NOTE_DIALECT_MIDI;
    info.preferred_dialect = CLAP_NOTE_DIALECT_CLAP;
    write_name(&mut info.name, "Notes");
    true
}
static NOTE_PORTS: clap_plugin_note_ports = clap_plugin_note_ports { count: Some(note_count), get: Some(note_get) };

unsafe extern "C" fn params_count(_: *const clap_plugin) -> u32 {
    2
}
unsafe extern "C" fn params_info(_: *const clap_plugin, index: u32, info: *mut clap_param_info) -> bool {
    if index >= 2 {
        return false;
    }
    let info = unsafe { &mut *info };
    info.id = index;
    info.flags = CLAP_PARAM_IS_AUTOMATABLE;
    info.cookie = std::ptr::null_mut();
    write_name(&mut info.name, NAMES[index as usize]);
    write_name(&mut info.module, "");
    info.min_value = 0.0;
    info.max_value = 1.0;
    info.default_value = DEFAULTS[index as usize];
    true
}
unsafe extern "C" fn params_value(p: *const clap_plugin, id: clap_id, out: *mut f64) -> bool {
    if id >= 2 {
        return false;
    }
    unsafe { *out = plugin(p).value(id as usize) };
    true
}
unsafe extern "C" fn value_to_text(_: *const clap_plugin, id: clap_id, value: f64, out: *mut c_char, cap: u32) -> bool {
    if id >= 2 || cap == 0 {
        return false;
    }
    let s = format!("{:.1} %", value * 100.0);
    let n = s.len().min(cap as usize - 1);
    unsafe {
        std::ptr::copy_nonoverlapping(s.as_ptr() as *const c_char, out, n);
        *out.add(n) = 0;
    }
    true
}
unsafe extern "C" fn text_to_value(_: *const clap_plugin, id: clap_id, text: *const c_char, out: *mut f64) -> bool {
    if id >= 2 {
        return false;
    }
    let Ok(s) = (unsafe { CStr::from_ptr(text) }).to_str() else { return false };
    match s.trim().trim_end_matches('%').trim().parse::<f64>() {
        Ok(v) if v.is_finite() => {
            unsafe { *out = (v / 100.0).clamp(0.0, 1.0) };
            true
        }
        _ => false,
    }
}
unsafe extern "C" fn params_flush(p: *const clap_plugin, input: *const clap_input_events, _: *const clap_output_events) {
    let (me, a) = unsafe { (plugin(p), audio(p)) };
    if input.is_null() {
        return;
    }
    let list = unsafe { &*input };
    if let (Some(size), Some(get)) = (list.size, list.get) {
        for i in 0..unsafe { size(input) } {
            let h = unsafe { get(input, i) };
            // only parameter changes belong to a flush; notes need processing
            if !h.is_null() && unsafe { (*h).type_ } == CLAP_EVENT_PARAM_VALUE {
                unsafe { event(a, me, h) };
            }
        }
    }
}
static PARAMS: clap_plugin_params = clap_plugin_params {
    count: Some(params_count),
    get_info: Some(params_info),
    get_value: Some(params_value),
    value_to_text: Some(value_to_text),
    text_to_value: Some(text_to_value),
    flush: Some(params_flush),
};

/// # Safety
/// `host` is null or the host pointer given to `create_plugin`; call on the main thread.
unsafe fn rescan_values(host: *const clap_host) {
    unsafe {
        let Some(get) = host.as_ref().and_then(|h| h.get_extension) else { return };
        let params = get(host, CLAP_EXT_PARAMS.as_ptr()) as *const clap_host_params;
        if let Some(rescan) = params.as_ref().and_then(|p| p.rescan) {
            rescan(host, CLAP_PARAM_RESCAN_VALUES);
        }
    }
}

unsafe extern "C" fn state_save(p: *const clap_plugin, stream: *const clap_ostream) -> bool {
    let me = unsafe { plugin(p) };
    let bytes = encode_state(me.values());
    let Some(write) = (unsafe { (*stream).write }) else { return false };
    let mut at = 0;
    while at < bytes.len() {
        let n = unsafe { write(stream, bytes[at..].as_ptr() as *const c_void, (bytes.len() - at) as u64) };
        if n <= 0 {
            return false;
        }
        at += n as usize;
    }
    true
}
unsafe extern "C" fn state_load(p: *const clap_plugin, stream: *const clap_istream) -> bool {
    let me = unsafe { plugin(p) };
    let mut bytes = [0u8; STATE_LEN];
    let Some(read) = (unsafe { (*stream).read }) else { return false };
    let mut at = 0;
    while at < bytes.len() {
        let n = unsafe { read(stream, bytes[at..].as_mut_ptr() as *mut c_void, (bytes.len() - at) as u64) };
        if n <= 0 {
            return false;
        }
        at += n as usize;
    }
    let Some(values) = decode_state(&bytes) else { return false };
    for (i, v) in values.into_iter().enumerate() {
        me.set_value(i, v);
    }
    // the engine picks the values up at the start of the next block; the host must be told to re-read them now
    unsafe { rescan_values(me.host) };
    true
}
static STATE: clap_plugin_state = clap_plugin_state { save: Some(state_save), load: Some(state_load) };

unsafe extern "C" fn get_extension(_: *const clap_plugin, id: *const c_char) -> *const c_void {
    let id = unsafe { CStr::from_ptr(id) };
    if id == CLAP_EXT_AUDIO_PORTS {
        &AUDIO_PORTS as *const _ as *const c_void
    } else if id == CLAP_EXT_NOTE_PORTS {
        &NOTE_PORTS as *const _ as *const c_void
    } else if id == CLAP_EXT_PARAMS {
        &PARAMS as *const _ as *const c_void
    } else if id == CLAP_EXT_STATE {
        &STATE as *const _ as *const c_void
    } else {
        std::ptr::null()
    }
}

unsafe extern "C" fn plugin_count(_: *const clap_plugin_factory) -> u32 {
    1
}
unsafe extern "C" fn plugin_descriptor(_: *const clap_plugin_factory, index: u32) -> *const clap_plugin_descriptor {
    if index == 0 { &DESCRIPTOR } else { std::ptr::null() }
}
unsafe extern "C" fn create_plugin(_: *const clap_plugin_factory, host: *const clap_host, id: *const c_char) -> *const clap_plugin {
    if id.is_null() || unsafe { CStr::from_ptr(id) } != PLUGIN_ID {
        return std::ptr::null();
    }
    let me = Box::into_raw(Box::new(Plugin {
        clap: clap_plugin {
            desc: &DESCRIPTOR,
            plugin_data: std::ptr::null_mut(),
            init: Some(init),
            destroy: Some(destroy),
            activate: Some(activate),
            deactivate: Some(deactivate),
            start_processing: Some(start_processing),
            stop_processing: Some(stop_processing),
            reset: Some(reset),
            process: Some(process),
            get_extension: Some(get_extension),
            on_main_thread: Some(on_main_thread),
        },
        host,
        values: DEFAULTS.map(|v| AtomicU64::new(v.to_bits())),
        audio: UnsafeCell::new(Synth::default()),
    }));
    unsafe {
        (*me).clap.plugin_data = me as *mut c_void;
        &(*me).clap
    }
}
static FACTORY: clap_plugin_factory = clap_plugin_factory { get_plugin_count: Some(plugin_count), get_plugin_descriptor: Some(plugin_descriptor), create_plugin: Some(create_plugin) };

unsafe extern "C" fn entry_init(_: *const c_char) -> bool {
    true
}
unsafe extern "C" fn entry_deinit() {}
unsafe extern "C" fn get_factory(id: *const c_char) -> *const c_void {
    if !id.is_null() && unsafe { CStr::from_ptr(id) } == CLAP_PLUGIN_FACTORY_ID { &FACTORY as *const _ as *const c_void } else { std::ptr::null() }
}

/// The symbol a CLAP host looks for.
#[unsafe(no_mangle)]
#[allow(non_upper_case_globals)]
pub static clap_entry: clap_plugin_entry = clap_plugin_entry { clap_version: CLAP_VERSION, init: Some(entry_init), deinit: Some(entry_deinit), get_factory: Some(get_factory) };

#[cfg(test)]
mod tests {
    use super::*;
    use cstlo_audio::Engine;

    unsafe extern "C" fn size(l: *const clap_input_events) -> u32 {
        unsafe { (*((*l).ctx as *const Vec<clap_event_note>)).len() as u32 }
    }
    unsafe extern "C" fn get(l: *const clap_input_events, i: u32) -> *const clap_event_header {
        unsafe { &(&(*((*l).ctx as *const Vec<clap_event_note>)))[i as usize].header }
    }

    fn note(key: i16, time: u32) -> clap_event_note {
        clap_event_note {
            header: clap_event_header { size: size_of::<clap_event_note>() as u32, time, space_id: CLAP_CORE_EVENT_SPACE_ID, type_: CLAP_EVENT_NOTE_ON, flags: 0 },
            note_id: -1,
            port_index: 0,
            channel: 0,
            key,
            velocity: 1.0,
        }
    }

    unsafe fn run(p: *const clap_plugin, events: Vec<clap_event_note>, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![9.0f32; frames], vec![9.0f32; frames]);
        let mut chans = [l.as_mut_ptr(), r.as_mut_ptr()];
        let mut out = clap_audio_buffer { data32: chans.as_mut_ptr(), data64: std::ptr::null_mut(), channel_count: 2, latency: 0, constant_mask: 0 };
        let list = clap_input_events { ctx: &events as *const _ as *mut c_void, size: Some(size), get: Some(get) };
        let data = clap_process { steady_time: -1, frames_count: frames as u32, transport: std::ptr::null(), audio_inputs: std::ptr::null(), audio_outputs: &mut out, audio_inputs_count: 0, audio_outputs_count: 1, in_events: &list, out_events: std::ptr::null() };
        unsafe { assert_eq!(((*p).process.unwrap())(p, &data), CLAP_PROCESS_CONTINUE) };
        (l, r)
    }

    #[test]
    fn a_host_can_create_it_play_notes_and_hear_the_music_start_on_the_right_sample() {
        unsafe {
            let f = (clap_entry.get_factory.unwrap())(CLAP_PLUGIN_FACTORY_ID.as_ptr()) as *const clap_plugin_factory;
            assert_eq!(((*f).get_plugin_count.unwrap())(f), 1);
            let p = ((*f).create_plugin.unwrap())(f, std::ptr::null(), PLUGIN_ID.as_ptr());
            assert!(!p.is_null());
            assert!(((*p).init.unwrap())(p));
            assert!(((*p).activate.unwrap())(p, 22_050.0, 1, 4096));
            // silent until a note arrives
            let (l, _) = run(p, vec![], 4096);
            assert!(l.iter().all(|x| *x == 0.0));
            // an effect at frame 1000 is silent before it and audible after
            let (l, r) = run(p, vec![note(EFFECT_KEY + 2, 1000)], 4096);
            assert!(l[..1000].iter().all(|x| *x == 0.0), "sound before the note");
            assert!(l[1000..].iter().any(|x| x.abs() > 0.02) && r[1000..].iter().any(|x| x.abs() > 0.02));
            // music
            run(p, vec![note(TRACK_KEY, 0)], 4096);
            let (l, _) = run(p, vec![], 4096);
            assert!(l.iter().any(|x| x.abs() > 0.005), "no music");
            ((*p).deactivate.unwrap())(p);
            ((*p).destroy.unwrap())(p);
        }
    }

    #[test]
    fn a_very_high_host_rate_is_resampled_to_and_activation_stays_quick() {
        unsafe {
            let f = (clap_entry.get_factory.unwrap())(CLAP_PLUGIN_FACTORY_ID.as_ptr()) as *const clap_plugin_factory;
            let p = ((*f).create_plugin.unwrap())(f, std::ptr::null(), PLUGIN_ID.as_ptr());
            let started = std::time::Instant::now();
            assert!(((*p).activate.unwrap())(p, 768_000.0, 1, 4096));
            assert!(started.elapsed().as_secs() < 30);
            let (l, _) = run(p, vec![note(EFFECT_KEY + 2, 0)], 4096);
            assert!(l.iter().any(|x| x.abs() > 0.02));
            ((*p).destroy.unwrap())(p);
        }
    }

    #[test]
    fn every_name_a_note_can_reach_exists_in_the_engine() {
        let mut e = Engine::with_builtin(8_000);
        for t in TRACKS {
            e.play(t).unwrap();
        }
        for s in STINGERS {
            e.stinger(s).unwrap();
        }
        for s in EFFECTS {
            e.sfx(s, 1.0).unwrap();
        }
    }
}
