//! Flight mode: a second kind of game for the engine. Where the raycaster paints corridors,
//! this module paints open sky: a procedural landscape, a six-degrees-of-freedom (but arcade)
//! aircraft, gun and homing missiles, AI bandits in waves, and a fighter HUD.
//!
//! The game crate describes an [`AirWorld`]; a front end (the Vexlo window app) feeds
//! [`AirInput`] into [`AirGame::step`] and calls [`AirGame::render`] into a framebuffer.

mod canvas;
mod game;
mod ground;
mod hud;
mod render;
pub mod sound;
pub mod terrain;
pub mod vec3;

pub use canvas::{Cam, NEAR, SceneGeom, SceneVertex};
pub use render::{SkyParams, TerrainMesh};
pub use sound::{Sfx, find_sound_file, synth, SAMPLE_RATE, SOUND_EXTS};
pub use game::{
    AirGame, AirInput, AirWave, AirWorld, Aircraft, Bandit, BaseOrder, Bullet, Fate, Fx, FxKind, Kind, Missile, Phase, WingRole, Wingman,
    BULLET_SPEED, BASE_TREE_PERIOD, MAX_MISSILES, RAILGUN_CHARGE, SKY_SHIP_HP, base_attack_chance, BOMBERS, GUARDS, ESCORT_ENEMY_CAP,
};
pub use ground::{Bomb, Ground, GroundKind, MAX_BOMBS};
pub use render::{plane_mesh, sky_ship_mesh};
pub use vec3::{Attitude, Vec3};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::Framebuffer;

    #[test]
    fn renders_a_full_scene_without_panicking_and_is_not_blank() {
        let mut g = AirGame::new(AirWorld::new("t").wave(3, 1));
        for _ in 0..200 {
            g.step(0.02, &AirInput { fire: true, ..Default::default() });
        }
        let mut fb = Framebuffer::new(240, 135);
        g.render(&mut fb);
        let mut colours = std::collections::HashSet::new();
        for y in 0..135 {
            for x in 0..240 {
                colours.insert(fb.get(x, y));
            }
        }
        assert!(colours.len() > 40, "only {} colours", colours.len());
        // sky above, sea or land below
        let top = fb.get(120, 2);
        assert!(top.2 > top.0, "sky should be bluish: {top:?}");
        if let Ok(p) = std::env::var("AIR_SHOT") {
            fb.write_ppm(p).unwrap();
        }
    }

    #[test]
    fn rolling_the_plane_rolls_the_horizon() {
        let mut g = AirGame::new(AirWorld::new("t"));
        g.cockpit = true;
        g.step(0.02, &AirInput::default());
        let far = |g: &AirGame, dx: f64| {
            let cam = g.camera(200, 120);
            cam.screen(Vec3::new(g.player.pos.x + dx, g.player.pos.y + 20000.0, 0.0)).map(|p| p.1)
        };
        let (l, r) = (far(&g, -9000.0).unwrap(), far(&g, 9000.0).unwrap());
        assert!((l - r).abs() < 1.5, "level: {l} vs {r}");
        for _ in 0..40 {
            g.player.att.roll(0.04);
        }
        g.step(0.001, &AirInput::default());
        let (l, r) = (far(&g, -9000.0).unwrap(), far(&g, 9000.0).unwrap());
        assert!(l > r + 20.0, "banked right: horizon tilts, left side lower on screen: {l} vs {r}");
    }

    #[test]
    fn supersampling_smooths_edges_and_keeps_the_hud_crisp() {
        let mut g = AirGame::new(AirWorld::new("t").wave(2, 0));
        for _ in 0..100 {
            g.step(0.02, &AirInput::default());
        }
        let (mut a, mut b) = (Framebuffer::new(160, 90), Framebuffer::new(160, 90));
        g.render_aa(&mut a, 1);
        g.render_aa(&mut b, 4);
        // 4x4 averaging produces blended colours that plain rendering cannot: more distinct colours
        let count = |fb: &Framebuffer| {
            let mut s = std::collections::HashSet::new();
            for y in 0..90 {
                for x in 0..160 {
                    s.insert(fb.get(x, y));
                }
            }
            s.len()
        };
        assert!(count(&b) > count(&a), "{} vs {}", count(&b), count(&a));
        // and the two agree on the broad picture
        let diff: u64 = (0..90).map(|y| (0..160).map(|x| (a.get(x, y).2 as i32 - b.get(x, y).2 as i32).unsigned_abs() as u64).sum::<u64>()).sum();
        assert!(diff / (160 * 90) < 30, "mean blue difference {}", diff / (160 * 90));
        // the HUD text is drawn after the downsample, so its green is at full strength somewhere
        let hud_green = (0..90).any(|y| (0..160).any(|x| b.get(x, y) == crate::color::Rgb(110, 255, 140)));
        assert!(hud_green, "HUD colour was blurred away");
    }

    #[test]
    fn every_hud_state_draws() {
        let mut g = AirGame::new(AirWorld::new("t").wave(4, 2).missiles(3));
        let mut fb = Framebuffer::new(320, 200);
        for secs in 0..40 {
            for _ in 0..25 {
                g.step(0.04, &AirInput { fire: secs % 2 == 0, missile: secs % 7 == 0, pitch: if secs > 30 { -1.0 } else { 0.0 }, ..Default::default() });
            }
            g.render(&mut fb);
        }
        g.render(&mut Framebuffer::new(64, 48));
    }
}
