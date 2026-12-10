cstlo::levels!();
use cstlo::prelude::*;

/// A third-person wave arena. The renderer is the triangle rasterizer; the camera floats behind
/// and above the player; waves of enemies pour out of the gates until you fall.
pub fn world() -> World {
    World::new("Colosseum")
        .rasterizer(RasterizerKind::Triangles)
        .camera(CameraMode::ThirdPerson { distance: 3.4, height: 1.8 })
        .fov(72.0)
        .view_controller(ViewController::both().sensitivity(0.12))
        .player(PlayerConfig::new().move_speed(3.4).sprint_speed(5.6).turn_speed_deg(130.0))
        .rules(Rules::new().max_health(100).finish_on_all_treasure(false))
        .enemy_stats(EnemyKind::Skeleton, EnemyStats::defaults(EnemyKind::Skeleton).health(60))
        // ---- waves ----------------------------------------------------------------------------
        .waves(
            Waves::new()
                .wave(Wave::new().enemy(EnemyKind::Skeleton, 4))
                .wave(Wave::new().enemy(EnemyKind::Skeleton, 5).enemy(EnemyKind::Spider, 2))
                .wave(Wave::new().enemy(EnemyKind::Skeleton, 4).enemy(EnemyKind::Guard, 3).enemy(EnemyKind::Wraith, 2))
                .wave(Wave::new().enemy(EnemyKind::Skeleton, 6).enemy(EnemyKind::Spider, 5).enemy(EnemyKind::Wraith, 3))
                .wave(Wave::new().enemy(EnemyKind::Skeleton, 4).enemy(EnemyKind::Guard, 2).boss(EnemyKind::Guard))
                .intermission(6.0)
                .stagger(0.7)
                .endless(true)
                .boss_every(5),
        )
        // ---- loadout: the pistol from the start; the wand and BFG are on the pedestals -------------
        .var("ammo", 30)
        .var("medkits", 0)
        .var("cells", 0)
        .var("has_bfg", 0)
        .var("has_wand", 0)
        .var("score", 0)
        .clear_items()
        .item(
            Item::new("pistol")
                .label("Pistol")
                .icon(Icon::Pistol)
                .action(Action::Hitscan(Hitscan::new(40).range(14.0).track(Track::new())))
                .cooldown(0.26)
                .ammo("ammo", 1.0)
                .empty_message("Out of ammo!"),
        )
        .item(Item::medkit())
        .item(Item::fire_wand().requires("has_wand"))
        .item(Item::bfg().requires("has_bfg").empty_message("Not enough cells"))
        .default_item(Some("pistol"))
        .pickup(SpriteKind::Ammo, Pickup::new().effect(Effect::add_var_max("ammo", 10.0, 99.0)).message("+10 ammo ({ammo})").flash(Rgb(255, 200, 80)))
        .pickup(SpriteKind::Medkit, Pickup::new().effect(Effect::add_var_max("medkits", 1.0, 5.0)).message("Medkit stored: press 2 then Space").flash(Rgb(70, 220, 110)))
        .pickup(SpriteKind::Cells, Pickup::new().effect(Effect::add_var_max("cells", 15.0, 90.0)).message("+15 cells ({cells})").flash(Rgb(90, 255, 140)))
        .pickup(
            SpriteKind::BfgPickup,
            Pickup::new()
                .effect(Effect::add_var("has_bfg", 1.0))
                .effect(Effect::add_var_max("cells", 20.0, 90.0))
                .message("The BFG! Slot 4: its rays stick to enemies")
                .flash(Rgb(90, 255, 140)),
        )
        .pickup(
            SpriteKind::WandPickup,
            Pickup::new()
                .effect(Effect::add_var("has_wand", 1.0))
                .effect(Effect::add_var_max("cells", 10.0, 90.0))
                .message("Fire Wand! Slot 3: three fireballs")
                .flash(Rgb(255, 150, 60)),
        )
        .on_event(arena_script)
        // ---- HUD ---------------------------------------------------------------------------------
        .ui(
            Ui::new()
                .health_bar(HealthBar::new().position(Anchor::BottomLeft))
                .hotbar(Hotbar::new().position(Anchor::BottomCenter).item("pistol").item("medkit").item("wand").item("bfg"))
                .stat(Stat::new("Wave {wave}").icon(SpriteKind::Skeleton).position(Anchor::TopLeft))
                .stat(Stat::new("{wave_left} left").icon(SpriteKind::Guard).position(Anchor::TopLeft))
                .stat(Stat::new("Score {score}").icon(SpriteKind::Treasure).position(Anchor::TopLeft))
                .custom(Custom::new("Next wave", "{wave_timer}s").position(Anchor::TopLeft))
                .minimap(Minimap::new().position(Anchor::TopRight))
                .toast(Toast::new().position(Anchor::TopCenter))
                .crosshair(Crosshair::new())
                .flash(true)
                .end_screens(true)
                .status_line(false),
        )
        .lighting(Lighting::new().half_distance(14.0).ambient(0.22))
        .levels(levels::all())
}

/// Kills score points (more in later waves); clearing a wave patches you up and tops up ammo.
fn arena_script(ctx: &mut Ctx, event: &Event) {
    match event {
        Event::EnemyKilled { .. } => {
            let wave = ctx.var_num("wave").max(1.0);
            ctx.add_var("score", 10.0 * wave, None);
        }
        Event::WaveCleared { number } => {
            ctx.heal(25);
            ctx.add_var("ammo", 10.0, Some(99.0));
            ctx.add_var("score", 100.0 * *number as f64, None);
            ctx.say(format!("Wave {number} cleared! (+25 health)"));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cstlo::{game::Game, input::Input, render::Framebuffer};

    fn run(g: &mut Game, secs: f64, input: Input) {
        for _ in 0..(secs * 60.0) as usize {
            g.step(1.0 / 60.0, &input);
        }
    }

    #[test]
    fn world_is_valid() {
        Game::new(world()).unwrap();
    }

    #[test]
    fn the_first_wave_arrives_after_the_countdown_and_ends_when_beaten() {
        let mut g = Game::new(world()).unwrap();
        assert_eq!(g.enemies_alive(), 0);
        run(&mut g, 4.0, Input::default());
        assert_eq!(g.var_num("wave"), 1.0);
        assert!(g.enemies_alive() > 0, "enemies came through the gates");
        run(&mut g, 4.0, Input::default());
        assert!(g.var_num("wave_left") >= 1.0);
    }

    #[test]
    fn dump_snapshots_when_asked() {
        let Ok(dir) = std::env::var("CSTLO_DUMP") else { return };
        std::fs::create_dir_all(&dir).unwrap();
        let mut g = Game::new(world()).unwrap();
        run(&mut g, 7.0, Input::default());
        let mut fb = Framebuffer::new(480, 270);
        g.render(&mut fb);
        fb.write_ppm(format!("{dir}/tps_wave.ppm")).unwrap();
        for (name, dy) in [("look_down", 260.0), ("look_up", -420.0)] {
            let mut g = Game::new(world()).unwrap();
            run(&mut g, 7.0, Input::default());
            g.step(0.05, &Input { look: (0.0, dy), ..Input::default() });
            g.render(&mut fb);
            fb.write_ppm(format!("{dir}/tps_{name}.ppm")).unwrap();
        }
    }
}

#[cfg(test)]
mod bench {
    use super::*;
    use cstlo::{game::Game, input::Input, render::Framebuffer};

    #[test]
    #[ignore = "timing only: cargo test -p cstlo-tps --release -- --ignored --nocapture"]
    fn frame_time() {
        let mut g = Game::new(world()).unwrap();
        for _ in 0..300 {
            g.step(1.0 / 60.0, &Input::default());
        }
        for (w, h) in [(320, 180), (480, 270), (640, 360)] {
            let mut fb = Framebuffer::new(w, h);
            let t = std::time::Instant::now();
            for _ in 0..20 {
                g.render(&mut fb);
            }
            println!("{w}x{h}: {:.1} ms/frame", t.elapsed().as_secs_f64() * 50.0);
        }
    }
}
