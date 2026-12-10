//! Writes pictures of the game: `cargo run --release -p cstlo-rpg --example shots -- OUTDIR`
use cstlo::render::Framebuffer;
use cstlo_rpg::{battle::*, data::*, game::*, map::MapId, VIEW_H, VIEW_W};

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let mut fb = Framebuffer::new(VIEW_W, VIEW_H);
    let mut g = Game::new();
    g.t = 3.0;
    g.render(&mut fb);
    fb.write_ppm(format!("{dir}/town_dialog.ppm")).unwrap();
    g.scene = Scene::Field;
    g.teleport(MapId::Town, (19, 22));
    g.render(&mut fb);
    fb.write_ppm(format!("{dir}/town_plaza.ppm")).unwrap();
    g.teleport(MapId::Town, (7, 12));
    g.render(&mut fb);
    fb.write_ppm(format!("{dir}/town_shop.ppm")).unwrap();
    g.teleport(MapId::Town, (19, 3));
    g.render(&mut fb);
    fb.write_ppm(format!("{dir}/town_pier.ppm")).unwrap();
    g.teleport(MapId::Road, (14, 18));
    g.render(&mut fb);
    fb.write_ppm(format!("{dir}/road.ppm")).unwrap();
    g.teleport(MapId::Road, (17, 41));
    g.render(&mut fb);
    fb.write_ppm(format!("{dir}/cove.ppm")).unwrap();
    for (name, foes, boss) in [("battle_rats", vec![Foe::DockRat, Foe::BogSlime, Foe::Wisp, Foe::Crab], false), ("battle_boss", vec![Foe::Tidewyrm], true)] {
        let p = Party::new();
        let mut b = Battle::new(&p, &foes, boss, 3);
        let mut p2 = p.clone();
        for _ in 0..200 {
            b.step(1.0 / 60.0, &Default::default(), &mut p2);
        }
        g.party = p2;
        g.t = 2.0;
        b.banner_t = 0.0;
        g.battle = Some(b);
        g.scene = Scene::Battle;
        g.render(&mut fb);
        fb.write_ppm(format!("{dir}/{name}.ppm")).unwrap();
    }
}
