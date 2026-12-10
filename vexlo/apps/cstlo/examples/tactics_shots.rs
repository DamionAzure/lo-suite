//! Pictures of the hex tactics app's 3D view (no text), played by script:
//! `cargo run --release -p cstlo-vexlo --example tactics_shots -- out_dir [seed]`
use cstlo_prism::hex::*;
use cstlo_prism::tactics::*;
use cstlo_vexlo::tactics::TacticsApp;
use std::io::Write;

fn save(dir: &str, name: &str, a: &mut TacticsApp, hover: Option<Hex>) {
    let (w, h) = (800, 450);
    let fb = a.snapshot(w, h, hover);
    let mut f = std::fs::File::create(format!("{dir}/{name}.ppm")).unwrap();
    write!(f, "P6\n{w} {h}\n255\n").unwrap();
    for y in 0..h {
        for x in 0..w {
            let c = fb.get(x, y);
            f.write_all(&[c.0, c.1, c.2]).unwrap();
        }
    }
    println!("wrote {name}");
}

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let seed: u32 = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(2024);
    let mut a = TacticsApp::new(seed);
    for _ in 0..60 {
        vexlo::app::App::tick(&mut a, 1.0 / 60.0);
    }
    let me = a.game.unit(0).hex;
    save(&dir, "app1_start", &mut a, Some(me.neighbor(0).neighbor(0).neighbor(5)));
    // walk to the nearest enemy until it sees us
    let enemy = a.game.living(Team::Enemy).into_iter().min_by_key(|e| a.game.unit(*e).hex.distance(me)).unwrap();
    println!("nearest enemy: {} at {} hexes", a.game.unit(enemy).name, a.game.unit(enemy).hex.distance(me));
    for _ in 0..6 {
        if a.game.in_battle() {
            break;
        }
        let reach = a.game.reach(0);
        let goal = a.game.unit(enemy).hex;
        let best = reach.hexes().into_iter().filter(|h| a.game.unit_at(*h).is_none()).min_by_key(|h| (h.distance(goal), reach.cost[h])).unwrap();
        a.click_hex(best);
        for _ in 0..90 {
            vexlo::app::App::tick(&mut a, 1.0 / 60.0);
        }
    }
    println!("in battle: {}", a.game.in_battle());
    let f = a.game.unit(0).hex;
    let eh = a.game.unit(enemy).hex;
    save(&dir, "app2_contact", &mut a, Some(eh));
    if a.game.in_battle() {
        a.click_hex(a.game.unit(enemy).hex);
        for _ in 0..60 {
            vexlo::app::App::tick(&mut a, 1.0 / 60.0);
        }
        save(&dir, "app3_attack", &mut a, None);
    }
    let _ = f;
    for l in &a.game.log {
        println!("  {l}");
    }
}
