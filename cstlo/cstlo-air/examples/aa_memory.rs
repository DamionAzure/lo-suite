//! How much memory and time one frame of the flight game takes at each supersampling level.
//!
//!   cargo run -p cstlo-air --release --example aa_memory -- 16 [width height [threads]]
//!
//! Run it once per level (peak memory only ever grows within a process).

use cstlo::{air::*, render::Framebuffer};
use std::time::Instant;

fn peak_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find(|l| l.starts_with("VmHWM:")).and_then(|l| l.split_whitespace().nth(1)?.parse().ok()))
        .unwrap_or(0)
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let k: usize = a.first().and_then(|v| v.parse().ok()).unwrap_or(1);
    let w: usize = a.get(1).and_then(|v| v.parse().ok()).unwrap_or(960);
    let h: usize = a.get(2).and_then(|v| v.parse().ok()).unwrap_or(540);
    let mut g = AirGame::new(cstlo_air::world::world());
    g.wave = 9;
    g.phase = Phase::Intermission(0.0);
    for _ in 0..150 {
        g.step(1.0 / 60.0, &AirInput::default());
    }
    if let Some(t) = a.get(3).and_then(|v| v.parse().ok()) {
        g.aa_threads = t;
    }
    let mut fb = Framebuffer::new(w, h);
    let before = peak_kb();
    g.render_aa(&mut fb, k); // first frame allocates
    let t = Instant::now();
    let frames = if k >= 8 { 1 } else { 3 };
    for _ in 0..frames {
        g.render_aa(&mut fb, k);
    }
    let ms = t.elapsed().as_secs_f64() * 1000.0 / frames as f64;
    println!("{k:>2}x{k:<2} at {w}x{h}: {:>8.1} MB peak ({:+.1} MB for the frame), {:>8.1} ms/frame", peak_kb() as f64 / 1024.0, (peak_kb() - before) as f64 / 1024.0, ms);
}
