cstlo::levels!();
use cstlo::prelude::*;

/// Everything about the game that isn't a specific level.
pub fn world() -> World {
    World::new("Twelve Rooms")
        .fov(66.0)
        .view_controller(ViewController::both())
        .player(
            PlayerConfig::new()
                .move_speed(3.2)
                .sprint_speed(5.4)
                .turn_speed_deg(125.0),
        )
        // ---- rules and tuning: plain data, nothing hardcoded in the engine ------------------
        .rules(Rules::new().max_health(100).door_hold(5.0))
        .enemy_stats(EnemyKind::Skeleton, EnemyStats::defaults(EnemyKind::Skeleton).health(60))
        .var("ammo", 24)
        .var("medkits", 0)
        .var("cells", 0)
        .var("has_bfg", 0)
        .var("has_wand", 0)
        // ---- items: what each hotbar slot does ---------------------------------------------
        .clear_items()
        .item(
            Item::new("pistol")
                .label("Pistol")
                .icon(Icon::Pistol)
                .action(Action::Hitscan(Hitscan::new(40).range(12.0).track(Track::new()))) // lock-on: spiders can't dodge it
                .cooldown(0.28)
                .ammo("ammo", 1.0)
                .empty_message("Out of ammo!"),
        )
        .item(Item::medkit())
        // weapons you have to find: `requires` is a variable the pickup sets
        .item(
            Item::bfg()
                .requires("has_bfg")
                .empty_message("Not enough cells"),
        )
        .item(Item::fire_wand().requires("has_wand")) // three fireballs per use, 2 cells
        .item(Item::new("hand").label("Use").icon(SpriteKind::GoldKey).action(Action::Interact).cooldown(0.2))
        .item(Item::new("map").label("Map").icon(Icon::Map).action(Action::ToggleMap).cooldown(0.2))
        .default_item(Some("pistol"))
        // ---- what touching things does -------------------------------------------------------
        .pickup(SpriteKind::Ammo, Pickup::new().effect(Effect::add_var_max("ammo", 8.0, 99.0)).message("+8 ammo ({ammo})").flash(Rgb(255, 200, 80)))
        .pickup(
            SpriteKind::Medkit,
            Pickup::new().effect(Effect::add_var_max("medkits", 1.0, 5.0)).message("Medkit stored — press 2 then Space to use it").flash(Rgb(70, 220, 110)),
        )
        .pickup(SpriteKind::Cells, Pickup::new().effect(Effect::add_var_max("cells", 15.0, 90.0)).message("+15 cells ({cells})").flash(Rgb(90, 255, 140)))
        .pickup(
            SpriteKind::BfgPickup,
            Pickup::new()
                .effect(Effect::add_var("has_bfg", 1.0))
                .effect(Effect::add_var_max("cells", 20.0, 90.0))
                .message("The BFG! Select it and fire: it eats 10 cells")
                .flash(Rgb(90, 255, 140)),
        )
        .pickup(
            SpriteKind::WandPickup,
            Pickup::new()
                .effect(Effect::add_var("has_wand", 1.0))
                .effect(Effect::add_var_max("cells", 10.0, 90.0))
                .message("Fire Wand: 2 cells a shot, splash damage")
                .flash(Rgb(255, 150, 60)),
        )
        // ---- scripting: react to what happens ------------------------------------------------
        .on_event(rewards)
        // ---- the HUD -------------------------------------------------------------------------
        .ui(
            Ui::new()
                .health_bar(HealthBar::new().position(Anchor::BottomLeft))
                .hotbar(Hotbar::new().position(Anchor::BottomCenter).item("pistol").item("medkit").item("hand").item("map").item("wand").item("bfg"))
                .keys(KeyRing::new().position(Anchor::BottomRight))
                .stat(Stat::new("{treasure}/{treasure_total}").icon(SpriteKind::Treasure).position(Anchor::TopLeft))
                .stat(Stat::new("{enemies} left").icon(SpriteKind::Skeleton).position(Anchor::TopLeft))
                .custom(Custom::new("Where", "{room}").position(Anchor::TopLeft))
                .minimap(Minimap::new().position(Anchor::TopRight))
                .toast(Toast::new().position(Anchor::TopCenter))
                .crosshair(Crosshair::new())
                .flash(true)
                .end_screens(true)
                .status_line(false),
        )
        .lighting(Lighting::new().half_distance(9.0).ambient(0.10))
        .levels(levels::all())
}

/// Game-wide script: every kill drops a little ammo.
fn rewards(ctx: &mut Ctx, event: &Event) {
    if let Event::EnemyKilled { .. } = event {
        ctx.add_var("ammo", 3.0, Some(99.0));
        ctx.say("Enemy down (+3 ammo)");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cstlo::{game::Game, input::Input, math::Vec2, render::Framebuffer};

    /// The demo world, started on the third level.
    fn observatory() -> Game {
        let mut w = world();
        w.levels.drain(..2);
        Game::new(w).unwrap()
    }

    fn run(g: &mut Game, secs: f64, input: Input) {
        for _ in 0..(secs * 60.0) as usize {
            g.step(1.0 / 60.0, &input);
        }
    }

    fn stand(g: &mut Game, x: f64, y: f64, deg: f64) {
        g.set_view(Vec2::new(x, y), deg);
        run(g, 0.05, Input::default());
    }

    #[test]
    fn weapons_must_be_found_before_they_work() {
        let mut g = observatory();
        let slot = |g: &mut Game, n| g.step(1.0 / 60.0, &Input { select_hotbar: Some(n), ..Input::default() });
        g.set_var("cells", 50);
        slot(&mut g, 5); // BFG
        run(&mut g, 0.1, Input { fire: true, ..Input::default() });
        assert_eq!(g.projectiles_in_flight(), 0, "no BFG yet");
        assert_eq!(g.var_num("cells"), 50.0, "and no cells spent");

        run(&mut g, 0.5, Input::default()); // let the failed attempt cool down
        stand(&mut g, 26.5, 12.5, 0.0); // the BFG pedestal
        assert_eq!(g.var_num("has_bfg"), 1.0);
        assert!(g.var_num("cells") >= 70.0, "the pedestal comes with cells");
        slot(&mut g, 5);
        run(&mut g, 0.1, Input { fire: true, ..Input::default() });
        assert_eq!(g.projectiles_in_flight(), 1, "a BigBall is in the air");
        assert!(g.var_num("cells") <= 60.0);
    }

    #[test]
    fn the_fire_wand_throws_three_fireballs() {
        let mut g = observatory();
        stand(&mut g, 15.5, 25.5, 0.0); // the Armory pedestal (sunk below the hall)
        assert_eq!(g.var_num("has_wand"), 1.0);
        let cells = g.var_num("cells");
        g.step(1.0 / 60.0, &Input { select_hotbar: Some(4), ..Input::default() });
        stand(&mut g, 18.5, 20.5, 270.0); // the open middle of the Great Hall, facing north
        run(&mut g, 0.02, Input { fire: true, ..Input::default() });
        assert_eq!(g.projectiles_in_flight(), 1, "the first fireball leaves at once");
        run(&mut g, 0.4, Input::default());
        assert_eq!(g.projectiles_in_flight(), 3, "then two more, a beat apart");
        assert_eq!(g.var_num("cells"), cells - 2.0, "all three for one 2-cell charge");
    }

    #[test]
    fn you_can_climb_the_stairs_and_hop_onto_the_plinth() {
        let mut g = observatory();
        stand(&mut g, 16.5, 12.5, 0.0);
        run(&mut g, 3.0, Input { forward: true, ..Input::default() }); // east, up the stairs
        assert!(g.position().x > 24.0 && g.player_z() > 1.0, "{:?} {}", g.position(), g.player_z());

        let mut g = observatory();
        stand(&mut g, 11.0, 7.5, 0.0); // just west of the plinth (x 12..15, y 6..9)
        run(&mut g, 0.02, Input { jump: true, forward: true, ..Input::default() });
        run(&mut g, 1.0, Input { forward: true, ..Input::default() });
        assert!(g.player_z() > 0.5, "standing on the plinth: {}", g.player_z());
    }

    #[test]
    fn dump_snapshots_when_asked() {
        let Ok(dir) = std::env::var("CSTLO_DUMP") else { return };
        std::fs::create_dir_all(&dir).unwrap();
        let mut fb = Framebuffer::new(320, 180);
        for (name, x, y, a) in [("stairs", 12.5, 12.5, 0.0), ("gallery", 26.5, 12.5, 0.0), ("plinth", 9.5, 7.5, 0.0), ("rotunda_door", 33.5, 12.5, 0.0), ("armory", 15.5, 24.5, 270.0)] {
            let mut g = observatory();
            stand(&mut g, x, y, a);
            g.render(&mut fb);
            fb.write_ppm(format!("{dir}/{name}.ppm")).unwrap();
        }
        // The BFG's rays hooked onto the gallery's guard and skeleton.
        let mut g = observatory();
        g.set_var("has_bfg", 1);
        g.set_var("cells", 50);
        stand(&mut g, 26.5, 8.0, 0.0);
        g.step(1.0 / 60.0, &Input { select_hotbar: Some(5), ..Input::default() });
        run(&mut g, 0.1, Input { fire: true, ..Input::default() });
        run(&mut g, 1.6, Input::default());
        g.render(&mut fb);
        fb.write_ppm(format!("{dir}/bfg_rays.ppm")).unwrap();
    }
}
