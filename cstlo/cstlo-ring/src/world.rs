cstlo::levels!();
use cstlo::prelude::*;
use cstlo::quality::Quality;
use levels::_01_the_ring::{altar_spots, ANNEXES};

/// Number of waves (the last one has the champion). A boon is offered every third clear.
const WAVES: u32 = 12;
/// Gate-opening and boons both hang off the number of waves cleared.
const BOON_EVERY: u32 = 3;

/// A boon: a permanent upgrade, kept as a stack count in the game variable `var`.
struct Boon {
    name: &'static str,
    blurb: &'static str,
    var: &'static str,
}

const BOONS: [Boon; 6] = [
    Boon { name: "Fury", blurb: "Sword and Nova +25% damage", var: "b_fury" },
    Boon { name: "Reach", blurb: "Sword swings wider and farther", var: "b_reach" },
    Boon { name: "Siphon", blurb: "Heal 3 HP per kill", var: "b_siphon" },
    Boon { name: "Font", blurb: "Focus returns faster", var: "b_font" },
    Boon { name: "Vigor", blurb: "Regenerate 1 HP/s, +30 HP now", var: "b_vigor" },
    Boon { name: "Ward", blurb: "Sword hits shield you briefly", var: "b_ward" },
];

/// Which three boons the altars offer after the 3rd, 6th and 9th clear: (red, green, blue).
const OFFERS: [[usize; 3]; 3] = [[0, 4, 3], [1, 2, 5], [0, 3, 4]];
const ALTAR_KINDS: [SpriteKind; 3] = [SpriteKind::AltarRed, SpriteKind::AltarGreen, SpriteKind::AltarBlue];
const ALTAR_NAMES: [&str; 3] = ["R", "G", "B"];
/// What the altar panel says when no altars stand.
const NO_ALTARS: &str = "Altars: -";

/// Ember Ring: a third-person melee battler. The engine supplies the camera, the triangle
/// rasterizer and the wave machine; this file is what makes it *this* game: a sword with a wide
/// arc, a dodge roll on the jump key, a focus gauge that fills when you hit things and pays for
/// the Bolt and the Nova, twelve waves ending in a champion, four sealed rooms that open as you
/// clear waves, and a choice of boons every third clear.
///
/// | key | does |
/// |---|---|
/// | W/S, A/D | walk, strafe (circle your enemy) |
/// | ←/→ or Q/E, mouse | turn (the camera turns with you) - PageUp/PageDown or mouse tilt it |
/// | Shift + move | sprint |
/// | J | dodge roll: nothing can hurt you for a moment |
/// | 1 2 3 4, Space | pick a move, use it: Sword, Bolt, Nova, Potion |
///
/// Clear waves 2, 4, 6 and 8 and a gold gate opens onto the Armory, Shrine, Vault and Sanctum. Clear
/// waves 3, 6 and 9 and three altars rise on the dais: walk into one to take its boon.
pub fn world() -> World {
    World::new("Ember Ring")
        .rasterizer(RasterizerKind::Triangles)
        // Look as good as the machine allows, and hold 60 fps: 4x anti-aliasing while there is time, then
        // a lower 3D resolution if frames run long (the HUD stays sharp). `--aa off` / `--fps` override it.
        .target_fps(60)
        .quality(Quality::high())
        .camera(CameraMode::ThirdPerson { distance: 3.4, height: 1.8 })
        .fov(72.0)
        .view_controller(ViewController::both().sensitivity(0.12))
        .player(
            PlayerConfig::new()
                .move_speed(3.4)
                .sprint_speed(5.4)
                .turn_speed_deg(130.0)
                .dodge(Dodge::new().distance(2.8).duration(0.3).invulnerable(0.42).cooldown(0.85)),
        )
        // ---- tuning: plain data -----------------------------------------------------------------
        // A gate that opens stays open (the door timer never runs out); treasure is just score.
        .rules(Rules::new().max_health(120).door_hold(1.0e9).finish_on_all_treasure(false))
        .enemy_stats(EnemyKind::Skeleton, EnemyStats::defaults(EnemyKind::Skeleton).health(60))
        .enemy_stats(EnemyKind::Guard, EnemyStats::defaults(EnemyKind::Guard).health(100))
        // ---- teammates: a knight who holds the line and an archer who covers you -------------------
        .ally(EnemyKind::Guard, AllyStyle::Fighter, EnemyStats::defaults(EnemyKind::Guard).health(240).damage(24).speed(1.2).aggro(13.0).attack_range(1.1).attack_cooldown(0.8))
        .ally(EnemyKind::Skeleton, AllyStyle::Archer, EnemyStats::defaults(EnemyKind::Skeleton).health(110).speed(1.5).aggro(14.0))
        // ---- the fight: twelve waves, a mini-champion at 6 and the champion at 12 --------------
        .waves(
            Waves::new()
                .wave(Wave::new().enemy(EnemyKind::Skeleton, 3))
                .wave(Wave::new().enemy(EnemyKind::Skeleton, 3).enemy(EnemyKind::Spider, 3))
                .wave(Wave::new().enemy(EnemyKind::Guard, 2).enemy(EnemyKind::Spider, 3))
                .wave(Wave::new().enemy(EnemyKind::Wraith, 3).enemy(EnemyKind::Skeleton, 3))
                .wave(Wave::new().enemy(EnemyKind::Guard, 2).enemy(EnemyKind::Wraith, 2).enemy(EnemyKind::Spider, 4))
                .wave(Wave::new().enemy(EnemyKind::Skeleton, 4).boss(EnemyKind::Guard))
                .wave(Wave::new().enemy(EnemyKind::Skeleton, 4).enemy(EnemyKind::Spider, 4).enemy(EnemyKind::Wraith, 2))
                .wave(Wave::new().enemy(EnemyKind::Guard, 3).enemy(EnemyKind::Wraith, 3))
                .wave(Wave::new().enemy(EnemyKind::Guard, 2).enemy(EnemyKind::Wraith, 3).enemy(EnemyKind::Spider, 5).enemy(EnemyKind::Skeleton, 3))
                .wave(Wave::new().enemy(EnemyKind::Skeleton, 6).enemy(EnemyKind::Wraith, 4).enemy(EnemyKind::Spider, 4))
                .wave(Wave::new().enemy(EnemyKind::Guard, 4).enemy(EnemyKind::Wraith, 4).enemy(EnemyKind::Spider, 4))
                .wave(Wave::new().enemy(EnemyKind::Guard, 3).enemy(EnemyKind::Wraith, 3).enemy(EnemyKind::Skeleton, 4).boss(EnemyKind::Guard))
                .intermission(5.0)
                .stagger(0.5),
        )
        // Game variables. `on_event` resets them whenever the fight (re)starts.
        .var("focus", 50)
        .var("potions", 2)
        .var("regen", 0)
        .var("hp_regen", 0)
        .var("kills", 0)
        .var("score", 0)
        .var("rooms", 0)
        .var("offer_open", 0)
        .var("offer_index", 0)
        .var("offer", NO_ALTARS)
        .var("boons", "none")
        .var("taken", 0)
        // ---- your moves ----------------------------------------------------------------------------
        .clear_items()
        .item(
            // Free, quick and wide; every enemy it connects with charges your focus.
            Item::new("sword").label("Sword").icon(SpriteKind::Slash).action(Action::Custom(sword)).cooldown(0.34),
        )
        .item(
            // A fast bolt of light: reach for what you can't touch.
            Item::new("bolt")
                .label("Bolt")
                .icon(SpriteKind::Bolt)
                .action(Action::Projectile(Projectile::new(ProjectileKind::Bolt, Faction::Origin).damage(55)))
                .cooldown(0.3)
                .ammo("focus", 12.0)
                .empty_message("Not enough focus"),
        )
        .item(
            // A shockwave all around you: hurts and shoves back everything close, and guards you briefly.
            Item::new("nova")
                .label("Nova")
                .icon(SpriteKind::Blast)
                .action(Action::Custom(nova))
                .cooldown(0.9)
                .ammo("focus", 40.0)
                .empty_message("Not enough focus"),
        )
        .item(
            Item::new("potion")
                .label("Potion")
                .icon(SpriteKind::Medkit)
                .action(Action::Heal(45))
                .cooldown(0.6)
                .ammo("potions", 1.0)
                .empty_message("No potions")
                .message("Potion: +45 HP"),
        )
        .default_item(Some("sword"))
        // ---- what the annex rooms hold, and the altars ---------------------------------------------
        .pickup(SpriteKind::Medkit, Pickup::new().effect(Effect::add_var_max("potions", 1.0, 5.0)).message("Potion stored ({potions}/5)").flash(Rgb(70, 220, 110)))
        .pickup(SpriteKind::Cells, Pickup::new().effect(Effect::add_var_max("focus", 25.0, 100.0)).message("+25 focus").flash(Rgb(110, 160, 255)))
        .pickup(SpriteKind::Treasure, Pickup::new().effect(Effect::add_var("score", 100.0)).message("+100 score").flash(Rgb(255, 214, 90)))
        .pickup(SpriteKind::GoldKey, Pickup::new().effect(Effect::GiveKey(KeyColor::Gold)).message("The Ring's old gate key. Every gate is open now.").flash(Rgb(255, 214, 90)))
        .pickup(SpriteKind::AltarRed, altar(Rgb(255, 80, 64)))
        .pickup(SpriteKind::AltarGreen, altar(Rgb(70, 230, 110)))
        .pickup(SpriteKind::AltarBlue, altar(Rgb(96, 156, 255)))
        .on_event(rules)
        // ---- the HUD -------------------------------------------------------------------------------
        .ui(
            Ui::new()
                .health_bar(HealthBar::new().position(Anchor::BottomLeft))
                .gauge(Gauge::new("FOCUS", "focus").max(100.0).color(Rgb(110, 160, 255)).position(Anchor::BottomLeft))
                .hotbar(Hotbar::new().position(Anchor::BottomRight).item("sword").item("bolt").item("nova").item("potion"))
                .stat(Stat::new(format!("WAVE {{wave}}/{WAVES}")).icon(SpriteKind::Slash).position(Anchor::TopLeft))
                .stat(Stat::new("Score {score}").icon(Icon::Coin).position(Anchor::TopLeft))
                .custom(Custom::new("foes", "{wave_left} foes  Next {wave_timer}s").position(Anchor::TopLeft))
                .custom(Custom::new("rooms", format!("Rooms {{rooms}}/{}", ANNEXES.len())).position(Anchor::TopLeft))
                // Under the minimap. (A Custom shows only its text, so the text carries its own label.)
                .custom(Custom::new("altars", "{offer}").position(Anchor::TopRight))
                .custom(Custom::new("boons", "Boons: {boons}").position(Anchor::TopRight))
                .minimap(Minimap::new().position(Anchor::TopRight).size(64).radius(14.5).show_enemies(true))
                .toast(Toast::new().position(Anchor::Center))
                .crosshair(Crosshair::new().style(CrosshairStyle::Dot))
                .theme(Theme::new().accent(Rgb(255, 150, 70)))
                .flash(true)
                .end_screens(true)
                .defeat_text("FALLEN", format!("Wave {{wave}}/{WAVES} - Score {{score}} - F to fight again"))
                .victory_text("CHAMPION", "{kills} foes defeated - Score {score} - Esc to leave the Ring")
                .status_line(false),
        )
        .lighting(Lighting::new().half_distance(13.0).ambient(0.2))
        .levels(levels::all())
}

/// An altar is just an orb you walk into; `rules` turns the touch into a boon (the marker variable
/// only makes the engine count the pickup as used, so the orb is consumed).
fn altar(flash: Rgb) -> Pickup {
    Pickup::new().effect(Effect::add_var("taken", 1.0)).radius(0.75).flash(flash)
}

/// A wide swing: 50 damage in a 124° arc, a shove, and +7 focus for every enemy it connects with.
/// Boons: Fury +25% damage a stack, Reach +0.4 range and +10° a stack, Ward 0.25 s of shelter a stack per swing that connects.
fn sword(ctx: &mut Ctx) {
    let (fury, reach, ward) = (ctx.var_num("b_fury"), ctx.var_num("b_reach"), ctx.var_num("b_ward"));
    let damage = (50.0 * (1.0 + 0.25 * fury)).round() as i32;
    let hit = ctx.swing(1.9 + 0.4 * reach, 62.0 + 10.0 * reach, damage, 0.55);
    if hit > 0 {
        ctx.add_var("focus", 7.0 * hit as f64, Some(100.0));
        if ward > 0.0 {
            ctx.guard(0.25 * ward);
        }
    }
}

/// A shockwave around you: 90 damage (Fury: +25% a stack) to everything within 3.4 tiles, knocked back; brief invulnerability.
fn nova(ctx: &mut Ctx) {
    let at = ctx.position();
    let z = ctx.player_z() + 0.3;
    let damage = (90.0 * (1.0 + 0.25 * ctx.var_num("b_fury"))).round() as i32;
    ctx.guard(0.4);
    ctx.damage_in_arc(3.4, 180.0, damage, 1.3);
    ctx.burst(SpriteKind::Blast, at, z, 3.4, 0.5);
    ctx.flash(Rgb(255, 170, 70), 0.25);
}

/// A teammate the rules keep track of: who, which variable says they are alive, and where they return.
struct Mate {
    name: &'static str,
    kind: EnemyKind,
    var: &'static str,
    spot: (i32, i32),
}

const TEAM: [Mate; 2] = [
    Mate { name: "Sir Aldric", kind: EnemyKind::Guard, var: "knight", spot: (21, 21) },
    Mate { name: "Mira", kind: EnemyKind::Skeleton, var: "archer", spot: (24, 21) },
];

/// The rules of the Ring.
fn rules(ctx: &mut Ctx, event: &Event) {
    match event {
        Event::LevelStarted { .. } => {
            // Also runs on a retry: a fresh fight is a fresh start.
            for (name, value) in [("focus", 50), ("potions", 2), ("regen", 0), ("hp_regen", 0), ("kills", 0), ("score", 0), ("rooms", 0), ("offer_open", 0), ("offer_index", 0), ("taken", 0)] {
                ctx.set_var(name, value);
            }
            for boon in &BOONS {
                ctx.set_var(boon.var, 0);
            }
            for m in &TEAM {
                ctx.set_var(m.var, 1);
            }
            ctx.set_var("offer", NO_ALTARS);
            ctx.set_var("boons", "none");
        }
        Event::Tick { dt } => {
            // Keep `focus` and health whole numbers: bank the fractions.
            let rate = 3.0 + 2.0 * ctx.var_num("b_font");
            let banked = ctx.var_num("regen") + rate * dt;
            let whole = banked.floor();
            ctx.set_var("regen", banked - whole);
            if whole > 0.0 {
                ctx.add_var("focus", whole, Some(100.0));
            }
            let vigor = ctx.var_num("b_vigor");
            if vigor > 0.0 {
                let banked = ctx.var_num("hp_regen") + vigor * dt;
                let whole = banked.floor();
                ctx.set_var("hp_regen", banked - whole);
                if whole > 0.0 {
                    ctx.heal(whole as i32);
                }
            }
        }
        Event::EnemyKilled { .. } => {
            let wave = ctx.var_num("wave").max(1.0);
            ctx.add_var("kills", 1.0, None);
            ctx.add_var("score", 10.0 * wave, None);
            ctx.add_var("focus", 5.0 + 3.0 * ctx.var_num("b_font"), Some(100.0));
            let siphon = ctx.var_num("b_siphon");
            if siphon > 0.0 {
                ctx.heal((3.0 * siphon) as i32);
            }
        }
        Event::AllyKilled { kind } => {
            if let Some(m) = TEAM.iter().find(|m| m.kind == *kind) {
                ctx.set_var(m.var, 0);
                ctx.say(format!("{} has fallen! Clear the wave to call them back.", m.name));
            }
        }
        Event::WaveCleared { number } => wave_cleared(ctx, *number),
        Event::AllWavesCleared => ctx.say("The Ring is yours!"),
        Event::PickedUp { kind } => {
            if let Some(slot) = ALTAR_KINDS.iter().position(|k| k == kind) {
                take_boon(ctx, slot);
            }
        }
        _ => {}
    }
}

/// A wave is beaten: patch the player up, open whichever gate this clear earns, and on every third
/// clear raise the boon altars.
fn wave_cleared(ctx: &mut Ctx, number: u32) {
    ctx.add_var("score", 100.0 * number as f64, None);
    if number >= WAVES {
        return; // the last wave ends the fight; the victory screen takes over
    }
    let healed = ctx.heal(25);
    // fallen teammates return to the dais
    for m in &TEAM {
        if ctx.var_num(m.var) < 1.0 {
            ctx.set_var(m.var, 1);
            ctx.spawn_unit(Faction::Ally, m.kind, m.spot.0, m.spot.1);
        }
    }
    ctx.add_var("potions", 1.0, Some(5.0));
    ctx.add_var("focus", 25.0, Some(100.0));
    ctx.flash(Rgb(90, 200, 120), 0.35);

    // One short line: the toast is only so wide.
    let _ = healed;
    let mut parts = vec![format!("Wave {number} clear!")];
    for annex in ANNEXES.iter().filter(|a| a.unlock_after == number) {
        ctx.open_door(annex.door.0, annex.door.1);
        parts.push(format!("{} opens.", annex.name.trim_start_matches("The ")));
    }
    ctx.set_var("rooms", ANNEXES.iter().filter(|a| a.unlock_after <= number).count());
    if number % BOON_EVERY == 0 {
        raise_altars(ctx, (number / BOON_EVERY - 1) as usize);
        parts.push("Altars rise!".to_string());
    }
    ctx.say(parts.join(" "));
}

/// Three altars on the dais, one boon each. An unclaimed offer from before is swept away.
fn raise_altars(ctx: &mut Ctx, offer: usize) {
    let offer = offer.min(OFFERS.len() - 1);
    for kind in ALTAR_KINDS {
        ctx.remove_sprites(kind);
    }
    for (kind, spot) in ALTAR_KINDS.iter().zip(altar_spots()) {
        ctx.spawn_sprite(*kind, spot);
    }
    let text = (0..3).map(|slot| format!("{} {}", ALTAR_NAMES[slot], BOONS[OFFERS[offer][slot]].name)).collect::<Vec<_>>().join(" ");
    ctx.set_var("offer", text);
    ctx.set_var("offer_index", offer);
    ctx.set_var("offer_open", 1);
}

/// The player walked into altar `slot`: that boon is theirs, and the other altars fade.
fn take_boon(ctx: &mut Ctx, slot: usize) {
    if ctx.var_num("offer_open") <= 0.0 {
        return;
    }
    let offer = (ctx.var_num("offer_index") as usize).min(OFFERS.len() - 1);
    let boon = &BOONS[OFFERS[offer][slot]];
    ctx.add_var(boon.var, 1.0, None);
    if boon.var == "b_vigor" {
        ctx.heal(30);
    }
    for kind in ALTAR_KINDS {
        ctx.remove_sprites(kind);
    }
    ctx.set_var("offer_open", 0);
    ctx.set_var("offer", NO_ALTARS);
    ctx.set_var("boons", boons_text(ctx));
    ctx.flash(Rgb(255, 214, 120), 0.4);
    ctx.say(format!("{}: {}", boon.name, boon.blurb));
}

/// "Fury x2, Siphon", or "none".
fn boons_text(ctx: &Ctx) -> String {
    let list: Vec<String> = BOONS
        .iter()
        .filter_map(|b| {
            let n = ctx.var_num(b.var) as u32;
            match n {
                0 => None,
                1 => Some(b.name.to_string()),
                n => Some(format!("{} x{n}", b.name)),
            }
        })
        .collect();
    if list.is_empty() { "none".to_string() } else { list.join(", ") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cstlo::{game::{Game, Phase}, input::Input, math::Vec2, render::Framebuffer};

    fn game() -> Game {
        Game::new(world()).unwrap()
    }

    fn run(g: &mut Game, secs: f64, input: Input) {
        for _ in 0..(secs * 60.0) as usize {
            g.step(1.0 / 60.0, &input);
        }
    }

    fn idle() -> Input {
        Input::default()
    }

    fn slot(g: &mut Game, n: usize) {
        g.step(1.0 / 60.0, &Input { select_hotbar: Some(n), ..idle() });
    }

    fn swing() -> Input {
        Input { fire: true, ..idle() }
    }

    /// Play until wave 1 has fully walked out of the gates (the first countdown is 3 s, then 3 skeletons 0.5 s apart).
    fn wave_one(g: &mut Game) {
        run(g, 3.2 + 3.0 * 0.5 + 0.2, idle());
    }

    /// Play until wave `n` has fully walked out of the gates, then slay all of it.
    fn clear_wave(g: &mut Game, n: u32) {
        for _ in 0..(30 * 60) {
            g.step(1.0 / 60.0, &idle());
            if g.var_num("wave") == n as f64 && g.enemies_alive() > 0 && g.var_num("wave_left") as usize == g.enemies_alive() {
                break;
            }
        }
        assert_eq!(g.var_num("wave"), n as f64, "wave {n} started");
        g.heal(1000);
        g.kill_all_hostiles();
        run(g, 0.1, idle());
    }

    fn walk_to(g: &mut Game, at: Vec2) {
        g.set_view(at, 0.0);
        run(g, 0.1, idle());
    }

    #[test]
    fn two_teammates_start_beside_you_and_use_their_own_looks_and_stats() {
        let mut g = game();
        run(&mut g, 0.1, idle());
        let allies = g.ally_positions();
        assert_eq!(allies.len(), 2);
        assert!(allies.iter().any(|a| a.1 == EnemyKind::Guard) && allies.iter().any(|a| a.1 == EnemyKind::Skeleton));
        for (p, _) in allies {
            assert!((p - g.position()).len() < 4.0, "on the dais with you");
        }
        assert_eq!(g.var_num("knight"), 1.0);
        assert_eq!(g.var_num("archer"), 1.0);
    }

    #[test]
    fn teammates_fight_the_wave_without_any_help_from_you() {
        let mut g = game();
        wave_one(&mut g);
        let mut first_bolt = false;
        for _ in 0..(40 * 60) {
            g.step(1.0 / 60.0, &idle());
            first_bolt |= g.projectiles_in_flight() > 0;
            if g.var_num("wave") >= 2.0 || g.var_num("kills") >= 3.0 {
                break;
            }
        }
        assert!(g.var_num("kills") >= 3.0, "the team killed {} of wave 1", g.var_num("kills"));
        assert!(first_bolt, "the archer shot bolts");
        assert!(g.health() > 0);
    }

    #[test]
    fn a_fallen_teammate_returns_when_the_wave_is_cleared() {
        let mut g = game();
        wave_one(&mut g);
        // knock the knight out
        g.hurt_ally_for_test(EnemyKind::Guard, 10_000);
        run(&mut g, 0.1, idle());
        assert_eq!(g.var_num("knight"), 0.0);
        assert_eq!(g.ally_positions().len(), 1);
        clear_wave(&mut g, 1);
        assert_eq!(g.var_num("knight"), 1.0);
        assert_eq!(g.ally_positions().len(), 2, "back on the dais");
    }

    #[test]
    fn the_world_is_valid_and_third_person() {
        let g = game();
        assert_eq!(g.level().name(), "The Ring");
        assert_eq!(g.max_health(), 120);
        assert!((g.view().pos - g.position()).len() > 2.0, "the camera hangs behind the player");
    }

    #[test]
    fn the_first_wave_walks_out_of_the_gates_after_the_countdown() {
        let mut g = game();
        run(&mut g, 2.5, idle());
        assert_eq!(g.enemies_alive(), 0, "still counting down");
        wave_one(&mut g);
        assert_eq!(g.var_num("wave"), 1.0);
        assert!((1..=3).contains(&g.enemies_alive()), "three skeletons (your teammates may already have cut one down)");
        for (pos, _) in g.hostile_positions() {
            assert!(!g.level().is_solid(pos.x.floor() as i32, pos.y.floor() as i32), "{pos:?} is in a wall");
        }
        assert_eq!(g.level().spawners().len(), 8);
    }

    #[test]
    fn it_asks_for_60_fps_with_4x_aa_and_backs_off_when_frames_run_long() {
        use cstlo::quality::Aa;
        let mut g = game();
        assert_eq!(g.render_tier().aa, Aa::X4, "starts at the best the player's machine might manage");
        // A machine that needs 30 ms a frame: the governor steps down...
        for _ in 0..12 {
            g.report_frame_time(0.030);
        }
        let low = g.render_tier();
        assert!(low.aa == Aa::Off && low.scale < 1.0, "backed off: {low:?}");
        // ...and climbs back once frames are cheap again.
        for _ in 0..600 {
            g.report_frame_time(0.001);
        }
        assert_eq!(g.render_tier().aa, Aa::X4);
        assert_eq!(g.render_tier().scale, 1.0);
    }

    #[test]
    fn the_sword_swings_at_what_is_in_front_and_charges_focus() {
        let mut g = game();
        wave_one(&mut g);
        let me = g.position();
        g.place_hostiles(me + Vec2::new(0.0, -1.2)); // straight ahead (north) of you
        let before = g.enemies_alive();
        let focus = g.var_num("focus");
        run(&mut g, 0.05, swing());
        assert!(g.hostile_health_total() < 3 * 60, "the swing connected");
        assert!(g.var_num("focus") > focus, "and charged focus");
        run(&mut g, 0.4, idle()); // the swing's cooldown
        run(&mut g, 0.05, swing());
        assert!(g.enemies_alive() < before, "two swings kill a skeleton ({} -> {})", before, g.enemies_alive());
    }

    #[test]
    fn the_sword_misses_what_is_behind_you() {
        let mut g = game();
        wave_one(&mut g);
        let me = g.position();
        g.place_hostiles(me + Vec2::new(0.0, 1.2)); // south: behind
        let hp = g.hostile_health_total();
        run(&mut g, 0.05, swing());
        assert_eq!(g.hostile_health_total(), hp);
    }

    #[test]
    fn the_dodge_roll_makes_you_untouchable_and_moves_you() {
        let mut g = game();
        run(&mut g, 0.5, idle()); // the countdown hasn't finished: nobody is here yet
        let start = g.position();
        run(&mut g, 0.02, Input { jump: true, forward: true, ..idle() });
        assert!(g.is_rolling() && g.is_invulnerable());
        let hp = g.health();
        g.hurt(30);
        assert_eq!(g.health(), hp, "no damage while rolling");
        run(&mut g, 0.4, idle());
        assert!(!g.is_rolling());
        assert!((g.position() - start).len() > 2.0, "the roll covered ground: {:?}", g.position());
        run(&mut g, 0.5, idle());
        assert!(!g.is_invulnerable());
        g.hurt(30);
        assert_eq!(g.health(), hp - 30);
    }

    #[test]
    fn nova_hurts_and_shoves_everything_close() {
        let mut g = game();
        wave_one(&mut g);
        g.set_var("focus", 100);
        let me = g.position();
        g.place_hostiles(me + Vec2::new(1.5, 0.0));
        slot(&mut g, 2);
        run(&mut g, 0.05, swing());
        assert_eq!(g.hostile_health_total(), 0, "90 damage kills skeletons");
        assert_eq!(g.var_num("kills"), 3.0);
    }

    #[test]
    fn nova_needs_focus() {
        let mut g = game();
        wave_one(&mut g);
        // (teammates would cut the dummies down while we wait: send them off)
        g.hurt_ally_for_test(EnemyKind::Guard, 10_000);
        g.hurt_ally_for_test(EnemyKind::Skeleton, 10_000);
        g.set_var("focus", 10);
        let me = g.position();
        g.place_hostiles(me + Vec2::new(1.5, 0.0));
        let hp = g.hostile_health_total();
        slot(&mut g, 2);
        run(&mut g, 0.05, swing());
        assert_eq!(g.hostile_health_total(), hp, "refused: not enough focus");
    }

    // ---------------------------------------------------------------- rooms

    #[test]
    fn every_gate_starts_sealed_and_cannot_be_walked_through() {
        let mut g = game();
        for a in &ANNEXES {
            assert_eq!(g.door_openness(a.door.0, a.door.1), Some(0.0), "{} is sealed", a.name);
        }
        // Walk at the north gate (the Armory) from the stage.
        g.set_view(Vec2::new(22.5, 11.5), 270.0);
        run(&mut g, 2.0, Input { forward: true, ..idle() });
        assert!(g.position().y > 8.9, "stopped by the sealed gate: {:?}", g.position());
        // Pressing F at it doesn't open it either (it is locked and you have no key).
        run(&mut g, 0.3, Input { use_: true, ..idle() });
        assert_eq!(g.door_openness(22, 8), Some(0.0));
    }

    #[test]
    fn gates_open_as_waves_are_cleared_and_stay_open() {
        let mut g = game();
        for wave in 1..=8u32 {
            clear_wave(&mut g, wave);
            run(&mut g, 1.0, idle()); // doors take half a second to slide
            for a in &ANNEXES {
                let want = if a.unlock_after <= wave { 1.0 } else { 0.0 };
                assert_eq!(g.door_openness(a.door.0, a.door.1), Some(want), "after wave {wave}: {}", a.name);
            }
            assert_eq!(g.var_num("rooms") as usize, ANNEXES.iter().filter(|a| a.unlock_after <= wave).count());
        }
        // Left alone for a long time, an opened gate does not shut again.
        run(&mut g, 20.0, idle());
        assert_eq!(g.door_openness(22, 8), Some(1.0));
    }

    #[test]
    fn the_armory_can_be_entered_once_its_gate_is_open_and_holds_supplies() {
        let mut g = game();
        clear_wave(&mut g, 1);
        clear_wave(&mut g, 2);
        run(&mut g, 1.0, idle());
        g.set_var("potions", 0);
        g.set_var("focus", 0);
        g.set_view(Vec2::new(22.5, 11.5), 270.0);
        run(&mut g, 2.5, Input { forward: true, ..idle() });
        assert!(g.position().y < 8.0, "inside the Armory now: {:?}", g.position());
        assert_eq!(g.level().room_at(g.position()).map(|r| r.name()), Some("The Armory"));
        // Walk onto the supplies: two potions and two focus crystals.
        for spot in [(20.5, 3.5), (24.5, 3.5), (21.5, 5.5), (23.5, 5.5)] {
            walk_to(&mut g, Vec2::new(spot.0, spot.1));
        }
        assert_eq!(g.var_num("potions"), 2.0);
        assert!(g.var_num("focus") >= 50.0);
    }

    #[test]
    fn treasure_in_the_vault_is_only_score_and_never_ends_the_fight() {
        let mut g = game();
        for wave in 1..=6u32 {
            clear_wave(&mut g, wave);
        }
        run(&mut g, 1.0, idle());
        let score = g.var_num("score");
        for spot in [(20.5, 40.5), (22.5, 39.5), (22.5, 41.5), (24.5, 40.5)] {
            walk_to(&mut g, Vec2::new(spot.0, spot.1));
        }
        assert_eq!(g.var_num("score"), score + 400.0);
        assert_eq!(g.phase(), Phase::Playing);
    }

    // ---------------------------------------------------------------- boons

    #[test]
    fn altars_rise_on_every_third_clear_and_not_otherwise() {
        let mut g = game();
        for wave in 1..=2u32 {
            clear_wave(&mut g, wave);
            assert!(g.sprite_positions(SpriteKind::AltarRed).is_empty(), "no altars after wave {wave}");
        }
        clear_wave(&mut g, 3);
        assert_eq!(g.var_num("offer_open"), 1.0);
        for (kind, spot) in ALTAR_KINDS.iter().zip(altar_spots()) {
            assert_eq!(g.sprite_positions(*kind), vec![spot], "{kind:?} stands on the dais");
        }
        assert!(g.var("offer").unwrap().contains("R Fury"), "{:?}", g.var("offer"));
        clear_wave(&mut g, 4);
        assert_eq!(g.var_num("offer_open"), 1.0, "an unclaimed offer waits");
    }

    #[test]
    fn walking_into_an_altar_takes_that_boon_and_the_others_fade() {
        let mut g = game();
        for wave in 1..=3u32 {
            clear_wave(&mut g, wave);
        }
        walk_to(&mut g, altar_spots()[0]); // RED: Fury, the first offer
        assert_eq!(g.var_num("b_fury"), 1.0);
        assert_eq!(g.var_num("offer_open"), 0.0);
        assert_eq!(g.var("boons"), Some("Fury"));
        for kind in ALTAR_KINDS {
            assert!(g.sprite_positions(kind).is_empty(), "{kind:?} is gone");
        }
        assert_eq!(g.var("offer"), Some(NO_ALTARS));
    }

    #[test]
    fn the_second_and_third_offers_differ_and_boons_stack() {
        let mut g = game();
        for wave in 1..=6u32 {
            clear_wave(&mut g, wave);
        }
        assert!(g.var("offer").unwrap().contains("R Reach") && g.var("offer").unwrap().contains("G Siphon"), "{:?}", g.var("offer"));
        for wave in 7..=9u32 {
            clear_wave(&mut g, wave);
        }
        assert!(g.var("offer").unwrap().contains("R Fury"), "{:?}", g.var("offer"));
        g.set_var("b_fury", 1);
        walk_to(&mut g, altar_spots()[0]);
        assert_eq!(g.var_num("b_fury"), 2.0);
        assert_eq!(g.var("boons"), Some("Fury x2"));
    }

    #[test]
    fn fury_makes_the_sword_kill_a_skeleton_in_one_swing() {
        let mut g = game();
        wave_one(&mut g);
        g.set_var("b_fury", 2); // 50 -> 75 damage; a skeleton has 60
        g.place_hostiles(g.position() + Vec2::new(0.0, -1.2));
        run(&mut g, 0.05, swing());
        assert_eq!(g.enemies_alive(), 0);
    }

    #[test]
    fn reach_lets_the_sword_hit_what_it_otherwise_cannot() {
        let mut g = game();
        wave_one(&mut g);
        let at = g.position() + Vec2::new(0.0, -2.6); // beyond 1.9 + body
        g.place_hostiles(at);
        let hp = g.hostile_health_total();
        run(&mut g, 0.05, swing());
        assert_eq!(g.hostile_health_total(), hp, "out of reach");
        g.set_var("b_reach", 2); // +0.8 tiles
        run(&mut g, 0.4, idle());
        g.place_hostiles(g.position() + Vec2::new(0.0, -2.6));
        run(&mut g, 0.05, swing());
        assert!(g.hostile_health_total() < hp, "reached");
    }

    #[test]
    fn siphon_heals_on_every_kill() {
        let mut g = game();
        wave_one(&mut g);
        g.set_var("b_siphon", 2);
        g.set_var("focus", 100);
        g.hurt(60);
        let hp = g.health();
        g.place_hostiles(g.position() + Vec2::new(1.5, 0.0));
        slot(&mut g, 2);
        run(&mut g, 0.05, swing()); // nova kills three skeletons: 3 x 6 HP
        // 3 kills x 6 HP, and clearing the wave heals 25 more.
        assert_eq!(g.health(), hp + 18 + 25, "healed on each of the three kills");
    }

    #[test]
    fn vigor_regenerates_and_font_returns_focus_faster() {
        let mut g = game();
        run(&mut g, 0.3, idle());
        g.set_var("b_vigor", 2);
        g.hurt(60);
        let hp = g.health();
        run(&mut g, 2.0, idle()); // 2 HP a second: before the first wave arrives
        assert!(g.health() >= hp + 3, "regenerating: {hp} -> {}", g.health());

        let (mut slow, mut fast) = (game(), game());
        // (3 a second becomes 7 with two stacks of Font)
        for g in [&mut slow, &mut fast] {
            run(g, 0.1, idle()); // the fight's own reset happens on the first step
        }
        fast.set_var("b_font", 2);
        for g in [&mut slow, &mut fast] {
            g.set_var("focus", 0);
            run(g, 2.0, idle());
        }
        assert!(fast.var_num("focus") >= slow.var_num("focus") + 5.0, "{} vs {}", fast.var_num("focus"), slow.var_num("focus"));
    }

    #[test]
    fn ward_shelters_you_after_a_sword_hit() {
        let mut g = game();
        wave_one(&mut g);
        g.set_var("b_ward", 2);
        g.place_hostiles(g.position() + Vec2::new(0.0, -1.2));
        run(&mut g, 0.05, swing());
        assert!(g.is_invulnerable());
        let hp = g.health();
        g.hurt(20);
        assert_eq!(g.health(), hp);
    }

    // ---------------------------------------------------------------- the whole fight

    #[test]
    fn clearing_all_twelve_waves_wins_the_fight() {
        let mut g = game();
        for wave in 1..=WAVES {
            clear_wave(&mut g, wave);
        }
        assert_eq!(g.phase(), Phase::Won);
        for a in &ANNEXES {
            assert_eq!(g.door_openness(a.door.0, a.door.1).map(|v| v > 0.0), Some(true));
        }
    }

    #[test]
    fn dying_and_retrying_restarts_everything() {
        let mut g = game();
        for wave in 1..=3u32 {
            clear_wave(&mut g, wave);
        }
        walk_to(&mut g, altar_spots()[0]);
        assert_eq!(g.var_num("b_fury"), 1.0);
        run(&mut g, 1.0, idle());
        g.set_var("potions", 0);
        g.hurt(1000);
        assert_eq!(g.phase(), Phase::Defeated);
        run(&mut g, 0.1, Input { use_: true, ..idle() });
        assert_eq!(g.phase(), Phase::Playing);
        assert_eq!(g.var_num("potions"), 2.0, "fresh gear");
        assert_eq!(g.var_num("b_fury"), 0.0, "boons are gone");
        assert_eq!(g.var("boons"), Some("none"));
        assert_eq!(g.var_num("rooms"), 0.0);
        assert_eq!(g.var_num("score"), 0.0);
        assert_eq!(g.var_num("wave"), 0.0);
        assert_eq!(g.enemies_alive(), 0);
        for a in &ANNEXES {
            assert_eq!(g.door_openness(a.door.0, a.door.1), Some(0.0), "{} is sealed again", a.name);
        }
    }

    #[test]
    fn dump_snapshots_when_asked() {
        let Ok(dir) = std::env::var("CSTLO_DUMP") else { return };
        std::fs::create_dir_all(&dir).unwrap();
        let mut fb = Framebuffer::new(480, 270);
        let mut shot = |g: &mut Game, name: &str| {
            g.render(&mut fb);
            fb.write_ppm(format!("{dir}/{name}.ppm")).unwrap();
        };
        let mut g = game();
        run(&mut g, 4.0, idle());
        shot(&mut g, "wave1");
        // wave 3 cleared: the altars on the dais, and the Armory and Shrine gates open
        let mut g = game();
        for wave in 1..=3u32 {
            clear_wave(&mut g, wave);
        }
        run(&mut g, 1.0, idle());
        shot(&mut g, "altars");
        // a gate opening in the wall
        g.set_view(Vec2::new(22.5, 13.5), 270.0);
        run(&mut g, 0.1, idle());
        shot(&mut g, "armory_gate");
        // inside the Armory, looking back at the stage
        g.set_view(Vec2::new(22.5, 3.5), 90.0);
        run(&mut g, 0.1, idle());
        shot(&mut g, "armory_inside");
        // a boon taken
        walk_to(&mut g, altar_spots()[0]);
        g.set_view(Vec2::new(22.5, 22.5), 270.0);
        run(&mut g, 0.1, idle());
        shot(&mut g, "boon_taken");
        // the Vault (wave 6) from its gate
        let mut g = game();
        for wave in 1..=6u32 {
            clear_wave(&mut g, wave);
        }
        run(&mut g, 1.0, idle());
        g.set_view(Vec2::new(22.5, 33.5), 90.0);
        run(&mut g, 0.1, idle());
        shot(&mut g, "vault_gate");
    }
}
