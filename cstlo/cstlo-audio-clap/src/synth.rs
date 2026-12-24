//! The instrument itself, with nothing CLAP or VST3 about it: which note does what, the two parameters, how the
//! settings are saved, and an engine rendering into a host's buffers.
use cstlo_audio::Engine;
use cstlo_audio::backend::{Pull, SharedEngine};
use std::sync::{Arc, Mutex, MutexGuard};

pub const TRACKS: [&str; 4] = ["explore", "battle", "focus", "break"];
pub const STINGERS: [&str; 5] = ["win", "lose", "escaped", "chime", "ping"];
pub const EFFECTS: [&str; 9] = ["tick", "pop", "hit", "step", "thud", "miss", "alarm", "chime", "select"];
pub const STOP_KEY: i16 = 35;
pub const TRACK_KEY: i16 = 36;
pub const STINGER_KEY: i16 = 48;
pub const EFFECT_KEY: i16 = 60;

/// Parameter 0 is Intensity, parameter 1 is Volume, both 0 to 1.
pub const DEFAULTS: [f64; 2] = [0.5, 0.8];
pub const NAMES: [&str; 2] = ["Intensity", "Volume"];

pub fn sanitize(i: usize, v: f64) -> f64 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { DEFAULTS[i] }
}

const MAGIC: &[u8; 4] = b"LOA1";
pub const STATE_LEN: usize = 20;

pub fn encode_state(values: [f64; 2]) -> [u8; STATE_LEN] {
    let mut bytes = [0u8; STATE_LEN];
    bytes[..4].copy_from_slice(MAGIC);
    bytes[4..12].copy_from_slice(&values[0].to_le_bytes());
    bytes[12..].copy_from_slice(&values[1].to_le_bytes());
    bytes
}

pub fn decode_state(bytes: &[u8; STATE_LEN]) -> Option<[f64; 2]> {
    let number = |at: usize| f64::from_le_bytes(bytes[at..at + 8].try_into().expect("8 bytes"));
    (&bytes[..4] == MAGIC).then(|| [sanitize(0, number(4)), sanitize(1, number(12))])
}

/// The built-in sounds are synthesized at no more than this; faster host rates are resampled up to.
const MAX_ENGINE_RATE: u32 = 48_000;

/// A new engine for one plugin instance. The sounds are synthesized once per sample rate in this process and then
/// shared, so a project with several instances (or a host that scans and re-activates) does not wait each time.
fn new_engine(rate: u32) -> Engine {
    static LIBRARIES: Mutex<Vec<(u32, Engine)>> = Mutex::new(Vec::new());
    const KEPT: usize = 3;
    let mut libs = LIBRARIES.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((_, lib)) = libs.iter().find(|(r, _)| *r == rate) {
        return lib.new_sharing_library();
    }
    let lib = Engine::with_builtin(rate);
    let e = lib.new_sharing_library();
    if libs.len() == KEPT {
        libs.remove(0);
    }
    libs.push((rate, lib));
    e
}

/// Everything the audio thread works on.
#[derive(Default)]
pub struct Synth {
    /// Only the audio thread locks this, so the lock is never contended.
    engine: Option<SharedEngine>,
    pull: Option<Pull>,
    scratch: Vec<f32>,
}

impl Synth {
    /// Not realtime: may synthesize the sounds. `false` if the host's rate is nonsense.
    pub fn activate(&mut self, host_rate: f64, max_frames: usize, values: [f64; 2]) -> bool {
        if !(1000.0..=2_000_000.0).contains(&host_rate) {
            return false;
        }
        let host_rate = host_rate.round() as u32;
        let engine_rate = host_rate.min(MAX_ENGINE_RATE);
        let engine = Arc::new(Mutex::new(new_engine(engine_rate)));
        self.pull = Some(Pull::new(engine.clone(), engine_rate, host_rate));
        self.engine = Some(engine);
        self.scratch = Vec::with_capacity(max_frames.max(1) * 2);
        self.apply(values);
        true
    }

    pub fn deactivate(&mut self) {
        self.pull = None;
        self.engine = None;
    }

    pub fn reset(&mut self) {
        if let Some(mut e) = self.engine() {
            e.stop(0.0);
        }
    }

    fn engine(&self) -> Option<MutexGuard<'_, Engine>> {
        self.engine.as_ref().map(|e| e.lock().unwrap_or_else(|p| p.into_inner()))
    }

    pub fn apply(&mut self, values: [f64; 2]) {
        let (i, v) = (values[0] as f32, values[1] as f32);
        if let Some(mut e) = self.engine() {
            if (e.intensity() - i).abs() > f32::EPSILON {
                e.set_intensity(i);
            }
            e.set_volume(v);
        }
    }

    pub fn note_on(&mut self, key: i16, velocity: f32) {
        let Some(mut e) = self.engine() else { return };
        // an unknown name cannot happen (tested), and there is nowhere to report it from the audio thread
        match key {
            STOP_KEY => e.stop(2.0),
            k if (TRACK_KEY..TRACK_KEY + TRACKS.len() as i16).contains(&k) => drop(e.play(TRACKS[(k - TRACK_KEY) as usize])),
            k if (STINGER_KEY..STINGER_KEY + STINGERS.len() as i16).contains(&k) => drop(e.stinger(STINGERS[(k - STINGER_KEY) as usize])),
            k if (EFFECT_KEY..EFFECT_KEY + EFFECTS.len() as i16).contains(&k) => drop(e.sfx(EFFECTS[(k - EFFECT_KEY) as usize], velocity.clamp(0.0, 1.0))),
            _ => {}
        }
    }

    /// Fill frames `from..to` of up to two of the host's channels (silence if not activated).
    ///
    /// # Safety
    /// `channels` points to `count` channel pointers, each with room for `to` frames.
    pub unsafe fn render(&mut self, channels: *mut *mut f32, count: usize, from: usize, to: usize) {
        if to <= from {
            return;
        }
        let n = to - from;
        self.scratch.clear();
        self.scratch.resize(n * 2, 0.0); // capacity is reserved at activation
        if let Some(pull) = self.pull.as_mut() {
            pull.fill(&mut self.scratch);
        }
        unsafe {
            for ch in 0..count.min(2) {
                let dst = *channels.add(ch);
                for i in 0..n {
                    *dst.add(from + i) = self.scratch[i * 2 + ch];
                }
            }
        }
    }
}
