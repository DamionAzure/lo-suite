//! A picture of Countant with made-up variables, drawn on the CPU (no GPU needed):
//! `cargo run -p countant-vexlo --example countant_shot -- out.ppm`
mod render;
use countant_vexlo::{Countant, config, model::{Raw, RawRow, Source, SourceError}};
use ratatui::{Terminal, backend::TestBackend};
use vexlo::{app::{App, render_frame}, demo::REGULAR, overlay::Shared};

struct Demo { step: u32 }
impl Source for Demo {
    fn label(&self) -> String { "sysmon".into() }
    fn read(&mut self) -> Result<Vec<RawRow>, SourceError> {
        self.step += 1;
        let s = self.step as f64;
        let r = |addr, name: &str, ty, v| RawRow { addr, name: name.into(), ty, value: v };
        Ok(vec![
            r(0, "tick", 1, Raw::Int(1000 + self.step as i64)),
            r(1, "cpu_percent", 2, Raw::Float(35.0 + 25.0 * (s * 0.4).sin() + if self.step > 20 { 12.0 } else { 0.0 })),
            r(2, "mem_percent", 2, Raw::Float(41.2)),
            r(3, "mem_used_mb", 1, Raw::Int(6312)),
            r(4, "mem_total_mb", 1, Raw::Int(16000)),
            r(5, "uptime_s", 1, Raw::Int(273_600 + self.step as i64)),
            r(6, "host", 4, Raw::Text("build-box".into())),
            r(7, "status", 4, Raw::Text(if self.step >= 29 { "degraded" } else { "ok" }.into())),
            r(8, "blob", 3, Raw::Bytes(vec![0xde, 0xad, 0xbe, 0xef, 0x01])),
        ])
    }
}

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "countant.ppm".into());
    let mut app = Countant::with_source("sysmon", Box::new(Demo { step: 0 }));
    app.poll_secs = 0.0;
    app.key(ratatui::crossterm::event::KeyEvent::new(ratatui::crossterm::event::KeyCode::Down, ratatui::crossterm::event::KeyModifiers::NONE));
    for _ in 0..30 { app.tick(0.1); }
    let cfg = config();
    let (shared, mut term) = (Shared::new(), Terminal::new(TestBackend::new(110, 28)).unwrap());
    for _ in 0..2 { render_frame(&mut app, &mut term, &shared, cfg.cell_size(), REGULAR, 0.0).unwrap(); }
    let shared = Shared::new();
    render_frame(&mut app, &mut term, &shared, cfg.cell_size(), REGULAR, 0.0).unwrap();
    let c = render::render(term.backend().buffer(), &shared, cfg.cell_size(), cfg.font_px as f32, cfg.bg, cfg.fg);
    render::write_ppm(&c, &out);
    println!("wrote {out} ({}x{})", c.w, c.h);
}
