//! A picture of Wakebouy with made-up traffic, drawn on the CPU (no GPU, no ADS library needed):
//! `cargo run -p wakebouy-vexlo --example wakebouy_shot -- out.ppm`
mod render;
use ratatui::{Terminal, backend::TestBackend};
use vexlo::{app::{App, render_frame}, demo::REGULAR, overlay::Shared};
use wakebouy_vexlo::{Wakebouy, config, model::{Event, Feed, FeedError, Kind}};

struct Demo { step: u64, seq: u64 }
impl Feed for Demo {
    fn label(&self) -> String { "770101".into() }
    fn read(&mut self, _after: u64, _max: usize) -> Result<(Vec<Event>, u64), FeedError> {
        self.step += 1;
        let n = 2 + ((self.step as f64 * 0.21).sin().abs() * 9.0) as u64 + if (30..36).contains(&self.step) { 14 } else { 0 };
        let keys = [("temperature", "float64", "23.75"), ("status", "string", "ok"), ("counter", "int64", "42"), ("door_front", "string", "open")];
        let mut out = vec![];
        for i in 0..n {
            let (key, ty, val) = keys[((self.step + i) % 4) as usize];
            let send = self.seq;
            let t = (self.step * 1_000_000_000 + i * 3_000_000) as i64;
            let ev = |seq, kind, ts_ns, send_seq| Event { seq, ts_ns, kind, to: 2, from: 1, dbid: 0, drid: (i % 3) as u8, verb: "SET".into(), func: "evt".into(), type_: ty.into(), key: key.into(), value_len: val.len() as u32 + 1, captured_len: val.len() as u32 + 1, send_seq, value: format!("{val}\0").into_bytes(), latency_ns: None };
            out.push(ev(send, Kind::Send, t, send));
            let (kind, lat) = if self.step.is_multiple_of(17) && i == 0 { (Kind::Reclaimed, 40_000_000) } else { (Kind::Consumed, 2_000 + ((self.step + i) % 7) as i64 * 900) };
            out.push(ev(send + 1, kind, t + lat, send));
            self.seq += 2;
        }
        Ok((out, 0))
    }
}

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "wakebouy.ppm".into());
    let mut app = Wakebouy::with_feed("770101", Box::new(Demo { step: 0, seq: 0 }));
    app.regions = vec![770101, 880002];
    app.poll_secs = 0.0;
    for _ in 0..52 { app.tick(1.0); }
    let cfg = config();
    let (shared, mut term) = (Shared::new(), Terminal::new(TestBackend::new(132, 34)).unwrap());
    render_frame(&mut app, &mut term, &shared, cfg.cell_size(), REGULAR, 0.0).unwrap();
    let c = render::render(term.backend().buffer(), &shared, cfg.cell_size(), cfg.font_px as f32, cfg.bg, cfg.fg);
    render::write_ppm(&c, &out);
    println!("wrote {out} ({}x{})", c.w, c.h);
}
