//! A scripted skirmish on the endless hex world, with pictures:
//! `cargo run --release -p cstlo-prism --example tactics_demo -- out_dir [seed]`
use cstlo::render::Framebuffer;
use cstlo_prism::hex::*;
use cstlo_prism::tactics::*;
use cstlo_prism::*;
use std::io::Write;

fn save(dir: &str, name: &str, g: &Game, focus: Hex, view: &View, dist: f32, yaw: f32, pitch: f32) {
    let (w, h) = (640, 360);
    let mut s = g.scene(focus, 15, view);
    g.frame(&mut s, focus, dist, yaw, pitch);
    let mut fb = Framebuffer::new(w, h);
    Renderer { supersample: 2, ..Default::default() }.render(&s, &mut fb);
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

/// The nearest walkable, non-water hex to `want`.
fn land(w: &HexWorld, want: Hex) -> Hex {
    want.disc(12).into_iter().find(|h| w.tile(*h).kind != Kind::Water).unwrap()
}

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let seed: u32 = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(11);
    let world = HexWorld::new(seed);
    let (me, ally) = (land(&world, hex(0, 0)), land(&world, hex(-1, 1)));
    let mut g = Game::new(world);
    let knight = g.add_unit("Knight", Team::Player, me, 30, 6, 1, 7, 0);
    let archer = g.add_unit("Archer", Team::Player, land(&g.world, ally), 18, 5, 4, 5, 0);
    let wolf = g.add_unit("Wolf", Team::Enemy, land(&g.world, me.neighbor(0).neighbor(0).neighbor(0).neighbor(0).neighbor(0).neighbor(0).neighbor(0).neighbor(0).neighbor(0)), 14, 8, 1, 4, 6);
    let brute = g.add_unit("Brute", Team::Enemy, land(&g.world, hex(me.q + 11, me.r - 2)), 40, 3, 1, 9, 5);
    println!("knight {:?} archer {:?} wolf {:?} brute {:?}", g.unit(knight).hex, g.unit(archer).hex, g.unit(wolf).hex, g.unit(brute).hex);
    let focus = me;
    save(&dir, "1_explore", &g, focus, &View::for_unit(&g, knight), 11.0, 0.5, -0.7);
    // walk towards the wolf until it notices
    let goal = g.unit(wolf).hex;
    let reach = g.reach(knight);
    let step = reach.hexes().into_iter().min_by_key(|h| (h.distance(goal), reach.cost[h])).unwrap();
    let ev = g.move_unit(knight, step).unwrap();
    println!("{ev:?}");
    let mid = Hex { q: (g.unit(knight).hex.q + goal.q) / 2, r: (g.unit(knight).hex.r + goal.r) / 2 };
    save(&dir, "2_noticed", &g, mid, &View::for_unit(&g, knight), 17.0, 0.5, -0.75);
    // battle: bring everyone up, shoot, end phase, let the enemy answer
    for round in 0..3 {
        if !g.in_battle() {
            break;
        }
        for id in [knight, archer] {
            if !g.unit(id).alive() {
                continue;
            }
            let target = g.living(Team::Enemy).into_iter().filter(|e| g.unit(*e).engaged).min_by_key(|e| g.unit(*e).hex.distance(g.unit(id).hex));
            let Some(t) = target else { continue };
            let reach = g.reach(id);
            let th = g.unit(t).hex;
            let range = g.unit(id).range;
            let pick = reach.hexes().into_iter().filter(|h| g.unit_at(*h).is_none() || *h == g.unit(id).hex).min_by_key(|h| ((h.distance(th) - range).abs(), reach.cost[h])).unwrap();
            if pick != g.unit(id).hex {
                let _ = g.move_unit(id, pick);
            }
            if round == 1 && id == archer {
                save(&dir, "3_battle", &g, mid, &View::for_unit(&g, archer), 15.0, 0.5, -0.7);
            }
            if g.can_attack(id, t) {
                let _ = g.attack(id, t);
            }
        }
        if g.in_battle() {
            let ev = g.end_phase().unwrap();
            println!("round {round}: {} events", ev.len());
        }
    }
    for l in &g.log {
        println!("  {l}");
    }
    // then run from what is left of it
    if g.in_battle() {
        for _ in 0..8 {
            for id in [knight, archer] {
                if !g.unit(id).alive() {
                    continue;
                }
                let away = g.living(Team::Enemy).first().map(|e| g.unit(*e).hex).unwrap_or(hex(0, 0));
                let reach = g.reach(id);
                let far = reach.hexes().into_iter().max_by_key(|h| (h.distance(away), -reach.cost[h])).unwrap();
                let _ = g.move_unit(id, far);
            }
            let ev = g.end_phase().unwrap();
            if ev.contains(&Event::Escaped) {
                println!("escaped");
                break;
            }
        }
    }
    let f = g.unit(knight).hex;
    save(&dir, "4_after", &g, f, &View::for_unit(&g, knight), 17.0, 0.5, -0.75);
    println!("mode {:?}", g.mode);
}
