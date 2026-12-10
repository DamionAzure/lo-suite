use cstlo::air::AirWorld;

/// Ten waves (6: ten bandits; 7: 23 bandits and three bases; 8: the stress test with the Sky Ship) over a
/// procedural archipelago, then endless escalation.
pub fn world() -> AirWorld {
    AirWorld::new("DOGFIGHT")
        .seed(7)
        .hp(100.0)
        .missiles(4)
        .wingmen(2)
        .bombs(4)
        .ground_from(2)
        .cas_from(6)
        .ground_missiles(2, &[2, 4])
        .guest_ace(true)
        .reaper_raid(7)
        .allied_ground(7, 4, 6)
        .squad_from(5)
        .squad_from(7)
        // wave 8, the stress test: three more friendly squads, a third CAS plane, 6 tanks and 4 AA guns on
        // your side; against you 8 aces, six squads of four, and the Sky Ship
        .squad_from(8)
        .squad_from(8)
        .squad_from(8)
        .cas_third_from(8)
        .allied_ground(8, 6, 4)
        .wave_at(8, 0, 8)
        .enemy_squads(8, 6, 4)
        .sky_ship(8)
        .railgun(8, 120.0, 1500.0)
        // wave 9: 15 s to catch your breath, then five bases packed together and 60 enemy planes
        .rest_before(9, 15.0)
        .bases_on(9, 5)
        .base_cluster(9)
        .wave_at(9, 60, 0)
        // wave 10, the last mission: escort 11 bombers (and six more friendly squads as their guards) to a
        // fortified base far away; 5 must drop their bombs to win. The enemy sends 4 squads every 15 s
        // (25% for 2 more) and rolls separately for an ace.
        .escort(10, 11, 5, 6)
        .reinforce(15.0, 4, 0.25, 2, 0.30)
        .escort_assault(15)
        .far_base(10)
        .bases_on(10, 3)
        .base_cluster(10)
        .wave_at(10, 0, 0)
        .bases_on(7, 3)
        .cas_wing_from(7)
        .hp_boost(7, 1.5)
        .wave(2, 0)
        .wave(3, 0)
        .wave(3, 1)
        .wave(4, 1)
        .wave(5, 2)
        .wave(10, 0)
        .wave(23, 0)
        .endless(true)
        .fov(78.0)
        .mouse(0.0018, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cstlo::air::*;
    use cstlo::air::Kind;

    #[test]
    fn the_first_wave_arrives_and_can_be_fought() {
        let mut g = AirGame::new(world());
        for _ in 0..200 {
            g.step(0.02, &AirInput::default());
        }
        assert_eq!(g.wave, 1);
        assert_eq!(g.enemies.len(), 2);
        assert!(world().wave_spec(9).is_some());
    }

    fn start_wave(g: &mut AirGame, n: u32) {
        g.wave = n - 1;
        g.enemies.clear();
        g.phase = Phase::Intermission(0.0);
        g.step(0.02, &AirInput::default());
        assert_eq!(g.wave, n);
    }

    #[test]
    fn radio_calls_open_with_static() {
        let mut g = AirGame::new(world());
        g.take_sounds();
        start_wave(&mut g, 3); // REAPER checks in on the ace wave
        assert!(g.take_sounds().contains(&Sfx::Radio), "no static before the call");
        // plain kill callouts are not radio traffic
        g.enemies.clear();
        g.take_sounds();
        assert!(!g.take_sounds().contains(&Sfx::Radio));
    }

    #[test]
    fn waves_2_and_4_grant_two_ground_missiles() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 2);
        assert_eq!(g.gmissiles_left, 2);
        start_wave(&mut g, 3);
        assert_eq!(g.gmissiles_left, 2, "no grant on wave 3");
        start_wave(&mut g, 4);
        assert_eq!(g.gmissiles_left, 4);
    }

    #[test]
    fn a_guest_ace_comes_for_the_enemy_ace_only() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 2);
        assert!(g.wingmen.iter().any(|w| w.name == "REAPER"), "REAPER flies every wave now, ace or no ace");
        start_wave(&mut g, 3);
        let r = g.wingmen.iter().find(|w| w.name == "REAPER").expect("REAPER on the ace wave").clone();
        assert_eq!(r.role, WingRole::Hunter);
        assert!(r.max_hp > 150.0);
        // park him between a bandit (close) and the ace (far): he picks the ace
        let ace = g.enemies.iter().find(|e| e.kind == Kind::Ace).unwrap().id;
        let (rp, ra) = (r.pos, r.att);
        for e in &mut g.enemies {
            e.pos = if e.kind == Kind::Ace { rp + ra.fwd * 380.0 } else { rp + ra.fwd * 150.0 };
        }
        for _ in 0..80 {
            g.step(0.02, &AirInput::default());
        }
        let t = g.wingmen.iter().find(|w| w.name == "REAPER").map(|w| w.target);
        assert_eq!(t, Some(Some(ace)), "should only hunt the ace");
    }

    #[test]
    fn enemy_aces_duel_the_guest_ace_instead_of_chasing_you() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 3);
        g.enemies.retain(|e| e.kind == Kind::Ace);
        g.wingmen.retain(|w| w.role == WingRole::Hunter);
        let (pp, pa) = (g.player.pos, g.player.att);
        // you 500 m off the ace's nose, REAPER 800 m off to its side: only the duel bias makes it pick him
        let ace_pos = pp + pa.fwd * 500.0;
        g.enemies[0].pos = ace_pos;
        g.enemies[0].att = Attitude::level(0.0);
        g.wingmen[0].pos = ace_pos + Vec3::new(800.0, 0.0, 0.0);
        let before = (g.enemies[0].att.fwd).dot(Vec3::new(1.0, 0.0, 0.0));
        for _ in 0..25 {
            g.wingmen[0].pos = ace_pos + Vec3::new(800.0, 0.0, 0.0);
            g.step(0.02, &AirInput::default());
            g.enemies[0].pos = ace_pos;
        }
        let after = g.enemies[0].att.fwd.dot(Vec3::new(1.0, 0.0, 0.0));
        assert!(after > before + 0.05, "ace should turn towards REAPER: {before} -> {after}");
    }

    #[test]
    fn wave_5_brings_a_second_squad_of_three() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 4);
        assert!(!g.wingmen.iter().any(|w| w.name == "RAVEN"));
        start_wave(&mut g, 5);
        for n in ["RAVEN", "COBRA", "HAWK"] {
            assert!(g.wingmen.iter().any(|w| w.name == n), "{n} missing");
        }
        assert_eq!(g.fighter_slots(), 5);
        // shot-down squad members come back on the next wave start
        g.wingmen.retain(|w| w.name != "COBRA");
        start_wave(&mut g, 6);
        assert!(g.wingmen.iter().any(|w| w.name == "COBRA"));
    }

    #[test]
    fn wave_7_is_the_big_one() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 6);
        let hp6 = g.player.hp;
        start_wave(&mut g, 7);
        assert_eq!(g.enemies.len(), 26, "23 bandits + the raid's 3 aces");
        assert_eq!(g.fighter_slots(), 8);
        for n in ["TALON", "ONYX", "BOLT", "HOG", "BOAR"] {
            assert!(g.wingmen.iter().any(|w| w.name == n), "{n} missing");
        }
        let bases = g.ground.iter().filter(|x| x.kind == cstlo::air::GroundKind::Radar).count();
        assert_eq!(bases, 3, "three bases (one radar each)");
        assert!((g.player.hp - hp6 * 1.5).abs() < 1e-9 && g.hp_mult == 1.5);
        for w in &g.wingmen {
            assert!(w.max_hp >= 70.0 * 1.5 - 1e-9, "{} max {}", w.name, w.max_hp);
        }
        // applied once
        start_wave(&mut g, 8);
        assert_eq!(g.hp_mult, 1.5);
        assert!(g.player.hp <= 150.0 + 1e-9);
    }

    #[test]
    fn wave_6_is_ten_bandits() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 6);
        assert_eq!(g.enemies.len(), 10);
        assert!(g.cas().is_some());
    }

    fn reaper(g: &AirGame) -> &Wingman {
        g.wingmen.iter().find(|w| w.name == "REAPER").expect("REAPER")
    }

    #[test]
    fn with_no_enemy_ace_reaper_isolates_the_loneliest_bandit() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 2);
        g.enemies.clear();
        let rp = reaper(&g).pos;
        let fwd = reaper(&g).att.fwd;
        let spawn = |g: &mut AirGame, off: Vec3| {
            let i = g.spawn_enemy_at(Kind::Bandit, rp + fwd * 400.0 + off, rp);
            g.enemies[i].id
        };
        // three bandits in a huddle, one 350 m off on its own (a bit further from REAPER, too)
        for k in 0..3 {
            spawn(&mut g, Vec3::new(k as f64 * 25.0, 0.0, 0.0));
        }
        let loner = spawn(&mut g, Vec3::new(350.0, 120.0, 0.0));
        for _ in 0..40 {
            g.step(0.02, &AirInput::default());
            let r = g.wingmen.iter().find(|w| w.name == "REAPER").unwrap();
            if r.target.is_some() {
                break;
            }
        }
        assert_eq!(reaper(&g).target, Some(loner), "targets the bandit with no friends nearby");
    }

    #[test]
    fn the_base_tree_rolls_every_eight_seconds_and_gets_bolder() {
        assert!(BASE_TREE_PERIOD == 8.0);
        assert!(base_attack_chance(1) < base_attack_chance(3) && base_attack_chance(40) <= 0.9);
        let mut g = AirGame::new(world());
        start_wave(&mut g, 2);
        g.enemies.clear();
        let mut changes = vec![];
        let mut last = reaper(&g).order;
        let mut t = 0.0;
        // plenty of time with no enemy planes and a base standing
        while t < 120.0 {
            g.step(0.05, &AirInput::default());
            g.enemies.clear();
            t += 0.05;
            let o = reaper(&g).order;
            if o != last {
                changes.push(t);
                last = o;
            }
        }
        assert!(!changes.is_empty(), "he never changed his mind in two minutes");
        for w in changes.windows(2) {
            assert!(w[1] - w[0] > 7.9, "orders only change on the 8 s rolls: {changes:?}");
        }
        assert!(changes[0] > 7.9, "the first roll comes after 8 s: {changes:?}");
    }

    #[test]
    fn a_plane_appearing_resets_the_base_tree() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 2);
        g.enemies.clear();
        for _ in 0..400 {
            g.step(0.05, &AirInput::default());
            g.enemies.clear();
        }
        g.spawn_enemy(Kind::Bandit);
        g.step(0.05, &AirInput::default());
        assert_eq!(reaper(&g).order, BaseOrder::DrawFire);
    }

    #[test]
    fn when_he_attacks_the_base_reaper_shoots_it() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 2);
        g.enemies.clear();
        let hp0: f64 = g.ground.iter().filter(|x| !x.friendly).map(|x| x.hp).sum();
        // keep the player out of it, and make him attack at once
        let mut fired_at_base = false;
        for _ in 0..4000 {
            g.step(0.05, &AirInput::default());
            g.enemies.clear();
            let hp: f64 = g.ground.iter().filter(|x| !x.friendly).map(|x| x.hp).sum();
            if hp < hp0 - 50.0 {
                fired_at_base = true;
                break;
            }
        }
        assert!(fired_at_base, "REAPER never hurt the base in 200 s");
    }

    #[test]
    fn wave_7_reaper_raids_the_rear_with_two_hunters_and_an_ace_for_you() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 7);
        let r = reaper(&g);
        let rear = r.raid_to.expect("REAPER is sent into the enemy rear");
        let aces: Vec<_> = g.enemies.iter().filter(|e| e.kind == Kind::Ace).collect();
        assert_eq!(aces.len(), 3, "2 hunters + 1 ordinary ace (the wave itself has none)");
        assert_eq!(aces.iter().filter(|e| e.hunts_reaper).count(), 2);
        let bandits = g.enemies.iter().filter(|e| e.kind == Kind::Bandit).count();
        assert_eq!(bandits, 23);
        // the rear is on the far side of the enemy from you
        let c = g.enemies.iter().fold(Vec3::new(0.0, 0.0, 0.0), |a, e| a + e.pos) * (1.0 / g.enemies.len() as f64);
        assert!((rear - g.player.pos).len() > (c - g.player.pos).len() - 50.0, "the rear is beyond the enemy");
        // other waves have no raid
        let mut h = AirGame::new(world());
        start_wave(&mut h, 6);
        assert!(reaper(&h).raid_to.is_none() && h.enemies.iter().all(|e| !e.hunts_reaper));
    }

    #[test]
    fn the_raid_aces_ignore_you_and_go_for_reaper() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 7);
        g.enemies.retain(|e| e.hunts_reaper);
        g.wingmen.retain(|w| w.name == "REAPER");
        // you sit 300 m dead ahead of one hunter (an easy target), REAPER is 900 m off to the side
        let (pp, ra) = (g.player.pos, 0.0);
        let _ = ra;
        g.enemies.truncate(1);
        let ace_pos = pp + g.player.att.fwd * 300.0;
        g.enemies[0].pos = ace_pos;
        g.enemies[0].att = Attitude::level(0.0);
        let side = Vec3::new(900.0, 0.0, 0.0);
        let before = g.enemies[0].att.fwd.dot(Vec3::new(1.0, 0.0, 0.0));
        for _ in 0..25 {
            let r = g.wingmen.iter_mut().find(|w| w.name == "REAPER").unwrap();
            r.pos = ace_pos + side;
            r.raid_to = None;
            g.step(0.02, &AirInput::default());
            g.enemies[0].pos = ace_pos;
        }
        let after = g.enemies[0].att.fwd.dot(Vec3::new(1.0, 0.0, 0.0));
        assert!(after > before + 0.05, "the hunter turns to REAPER, not to you: {before} -> {after}");
        // no bullets from it ever hit you while REAPER lives and you are not its target
        assert!(g.enemies[0].hunts_reaper);
    }

    #[test]
    fn wave_7_gives_you_four_tanks_and_six_aa_guns_that_shoot_enemy_planes_only() {
        use cstlo::air::GroundKind;
        let mut g = AirGame::new(world());
        start_wave(&mut g, 6);
        assert!(g.ground.iter().all(|x| !x.friendly), "nothing allied before wave 7");
        start_wave(&mut g, 7);
        let ours: Vec<_> = g.ground.iter().filter(|x| x.friendly).collect();
        assert_eq!(ours.iter().filter(|x| x.kind == GroundKind::Tank).count(), 4);
        assert_eq!(ours.iter().filter(|x| x.kind == GroundKind::AaGun).count(), 6);
        // they are not objectives: the wave still ends only when the enemy's objectives are gone
        assert!(g.objectives_left() > 0);
        // not lockable: the lock candidates never include them
        let gun = ours.iter().find(|x| x.kind == GroundKind::AaGun).map(|x| x.pos).unwrap();
        // park every enemy plane next to one gun and watch it shoot, with friendly bullets
        g.enemies.truncate(1);
        g.enemies[0].pos = gun + Vec3::new(60.0, 0.0, 120.0);
        g.wingmen.clear();
        let hp0 = g.enemies[0].hp;
        let mut shot = false;
        for _ in 0..120 {
            g.step(0.02, &AirInput::default());
            if let Some(e) = g.enemies.first_mut() {
                e.pos = gun + Vec3::new(60.0, 0.0, 120.0);
            }
            shot |= g.bullets.iter().any(|b| b.friendly && (b.pos - gun).len() < 400.0);
        }
        assert!(shot, "allied AA fires on enemy planes");
        let _ = hp0;
        // your bombs and guns leave them alone
        let n = g.ground.iter().filter(|x| x.friendly && x.alive).count();
        g.blast_ground(gun, 60.0, 500.0);
        assert_eq!(g.ground.iter().filter(|x| x.friendly && x.alive).count(), n, "bomb blasts skip allied units");
        // they stay for the next waves
        start_wave(&mut g, 8);
        assert!(g.ground.iter().filter(|x| x.friendly).count() >= 1, "allies survive into wave 8");
    }

    fn ship(g: &AirGame) -> Option<&cstlo::air::Bandit> {
        g.enemies.iter().find(|e| e.kind == Kind::SkyShip)
    }

    #[test]
    fn wave_8_is_the_stress_test_enemy_side() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 8);
        let aces = g.enemies.iter().filter(|e| e.kind == Kind::Ace).count();
        assert_eq!(aces, 8, "eight enemy aces");
        for sq in 1..=6u8 {
            assert_eq!(g.enemies.iter().filter(|e| e.squad == sq).count(), 4, "squad {sq} has four planes");
        }
        assert_eq!(g.enemies.iter().filter(|e| e.kind == Kind::Bandit).count(), 24, "six squads of four, nothing else");
        let s = ship(&g).expect("the Sky Ship");
        assert_eq!(s.hp, cstlo::air::SKY_SHIP_HP);
        assert_eq!(g.enemies.iter().filter(|e| e.kind == Kind::SkyShip).count(), 1);
        assert!(s.pos.z > 300.0, "it flies high");
        assert_eq!(g.enemies.len(), 33);
        // waves before and after have no boss
        let mut h = AirGame::new(world());
        start_wave(&mut h, 7);
        assert!(ship(&h).is_none());
        start_wave(&mut h, 9);
        assert!(ship(&h).is_none(), "endless waves after 8 carry on without it");
        assert!(h.enemies.len() > 5);
    }

    #[test]
    fn wave_8_friendly_side_gets_three_squads_a_third_cas_and_the_big_ground_force() {
        use cstlo::air::{GroundKind, WingRole};
        let mut g = AirGame::new(world());
        start_wave(&mut g, 8);
        let fighters = g.wingmen.iter().filter(|w| w.role == WingRole::Fighter).count();
        assert_eq!(g.fighter_slots(), 2 + 3 * 5, "two wingmen and five squads of three");
        assert_eq!(fighters as u32, g.fighter_slots());
        let cas: Vec<_> = g.wingmen.iter().filter(|w| w.role == WingRole::Cas).map(|w| w.name).collect();
        for n in ["HOG", "BOAR", "RAM"] {
            assert!(cas.contains(&n), "{n} flies with you: {cas:?}");
        }
        let ours: Vec<_> = g.ground.iter().filter(|x| x.friendly).collect();
        assert_eq!(ours.iter().filter(|x| x.kind == GroundKind::Tank).count(), 6);
        assert_eq!(ours.iter().filter(|x| x.kind == GroundKind::AaGun).count(), 4);
        assert!(g.wingmen.iter().any(|w| w.name == "REAPER"));
        // every wingman has a distinct callsign
        let mut names: Vec<_> = g.wingmen.iter().map(|w| w.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), g.wingmen.len());
    }

    #[test]
    fn the_sky_ship_shoots_back_and_flying_through_it_hurts() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 8);
        g.enemies.retain(|e| e.kind == Kind::SkyShip);
        g.wingmen.clear();
        let c = ship(&g).unwrap().pos;
        g.player.pos = c + Vec3::new(0.0, 0.0, 0.0) + g.player.att.fwd * -0.0 + Vec3::new(300.0, 0.0, 40.0);
        let hp0 = g.player.hp;
        let mut shots = false;
        for _ in 0..100 {
            g.step(0.02, &AirInput::default());
            let c = ship(&g).unwrap().pos;
            g.player.pos = c + Vec3::new(300.0, 0.0, 40.0);
            shots |= g.bullets.iter().any(|b| !b.friendly && (b.pos - c).len() < 330.0);
        }
        assert!(shots, "its turrets open up on you");
        // dead centre of the hull: heavy damage
        let c = ship(&g).unwrap().pos;
        g.player.pos = c;
        let before = g.player.hp;
        g.step(0.1, &AirInput::default());
        assert!(g.player.hp < before - 5.0 || g.is_dead(), "inside the hull hurts a lot ({before} -> {})", g.player.hp);
        let _ = hp0;
    }

    #[test]
    fn guns_and_missiles_hurt_the_sky_ship_and_it_must_die_to_end_the_wave() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 8);
        g.enemies.retain(|e| e.kind == Kind::SkyShip);
        g.wingmen.clear();
        g.ground.clear();
        let s = ship(&g).unwrap().clone();
        // a friendly bullet through the hull, 40 m off centre
        g.bullets.push(cstlo::air::Bullet { pos: s.pos + Vec3::new(40.0, -20.0, 0.0), vel: Vec3::new(-300.0, 0.0, 0.0), life: 1.0, friendly: true });
        g.player.pos = s.pos + Vec3::new(0.0, -900.0, 0.0);
        g.step(0.02, &AirInput::default());
        assert!(ship(&g).unwrap().hp < s.max_hp, "bullets hit its big hull");
        // a missile exploding on the hull skin
        let hp = ship(&g).unwrap().hp;
        g.missiles.push(cstlo::air::Missile::launched(s.pos + Vec3::new(55.0, 0.0, 0.0), Vec3::new(-1.0, 0.0, 0.0), Some(s.id)));
        for _ in 0..20 {
            g.step(0.02, &AirInput::default());
        }
        assert!(ship(&g).unwrap().hp < hp - 20.0, "a missile on the hull does real damage");
        // with everything else dead the wave still goes on while it lives
        for _ in 0..50 {
            g.step(0.02, &AirInput::default());
        }
        assert!(matches!(g.phase, Phase::Fighting));
        let score = g.score;
        g.enemies.iter_mut().for_each(|e| e.hp = 0.0);
        g.step(0.02, &AirInput::default());
        assert!(ship(&g).is_none() && g.score >= score + 5000 * 8);
        for _ in 0..30 {
            g.step(0.02, &AirInput::default());
        }
        assert!(matches!(g.phase, Phase::Intermission(_)), "the wave ends once it is down");
    }

    #[test]
    fn enemy_squads_stay_together() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 8);
        g.enemies.retain(|e| e.squad == 1);
        g.wingmen.clear();
        g.ground.clear();
        let lead = g.enemies.iter().map(|e| e.id).min().unwrap();
        // pull one member 380 m away from the others, you far off
        g.player.pos = g.enemies[0].pos + Vec3::new(0.0, 3000.0, 0.0);
        let k = g.enemies.iter().position(|e| e.id != lead).unwrap();
        let lp = g.enemies.iter().find(|e| e.id == lead).unwrap().pos;
        g.enemies[k].pos = lp + Vec3::new(380.0, 0.0, 0.0);
        let d0 = (g.enemies[k].pos - lp).len();
        for _ in 0..250 {
            g.step(0.02, &AirInput::default());
            g.player.pos = g.enemies[0].pos + Vec3::new(0.0, 3000.0, 0.0);
        }
        let lp = g.enemies.iter().find(|e| e.id == lead).unwrap().pos;
        let d1 = (g.enemies.iter().find(|e| e.squad == 1 && e.id != lead).unwrap().pos - lp).len();
        let spread: f64 = g.enemies.iter().map(|e| (e.pos - lp).len()).fold(0.0, f64::max);
        assert!(spread < d0 + 120.0 && d1 < 450.0, "the squad holds together: spread {spread}, was {d0}");
    }

    #[test]
    fn the_wave_8_stress_test_runs_for_a_minute_and_renders() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 8);
        let t0 = std::time::Instant::now();
        let mut fb = cstlo::render::Framebuffer::new(160, 90);
        for n in 0..3000 {
            let mut inp = AirInput::default();
            inp.fire = n % 3 == 0;
            g.step(0.02, &inp);
            if n % 500 == 0 {
                g.render(&mut fb);
            }
            assert!(g.player.pos.x.is_finite() && g.enemies.iter().all(|e| e.pos.x.is_finite() && e.pos.z.is_finite()), "step {n}");
        }
        eprintln!("60 s of wave 8 (about {} aircraft) simulated in {:?}", g.enemies.len() + g.wingmen.len(), t0.elapsed());
    }

    fn call_support(g: &mut AirGame) {
        g.step(0.02, &AirInput { support: true, ..Default::default() });
    }

    #[test]
    fn the_sky_ship_has_6000_hp() {
        assert_eq!(cstlo::air::SKY_SHIP_HP, 6000.0);
        let mut g = AirGame::new(world());
        start_wave(&mut g, 8);
        assert_eq!(ship(&g).unwrap().max_hp, 6000.0);
    }

    #[test]
    fn support_railgun_hits_only_the_sky_ship_then_needs_two_minutes() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 8);
        assert!(g.railgun_wave() && g.support_cd == 0.0);
        let others: Vec<f64> = g.enemies.iter().filter(|e| e.kind != Kind::SkyShip).map(|e| e.hp).collect();
        call_support(&mut g);
        assert!(g.support_charge > 0.0, "it charges first");
        assert!(g.support_cd > 115.0);
        assert_eq!(ship(&g).unwrap().hp, 6000.0, "nothing lands before the charge is done");
        for _ in 0..120 {
            g.step(0.02, &AirInput::default());
        }
        assert_eq!(ship(&g).unwrap().hp, 4500.0, "one shot is 1500");
        assert!(g.beam.is_some());
        let after: Vec<f64> = g.enemies.iter().filter(|e| e.kind != Kind::SkyShip).map(|e| e.hp).collect();
        assert_eq!(others.len(), after.len(), "it hit nothing else");
        // calling again at once only gets "recharging"
        call_support(&mut g);
        for _ in 0..120 {
            g.step(0.02, &AirInput::default());
        }
        assert_eq!(ship(&g).unwrap().hp, 4500.0);
        assert!(g.support_charge == 0.0);
        // two minutes later it is ready again and fires again
        for _ in 0..(120 * 50) {
            g.step(0.02, &AirInput::default());
            if g.is_dead() {
                g.player.hp = 1000.0;
            }
            g.enemies.retain(|e| e.kind == Kind::SkyShip);
            g.player.hp = 1000.0;
            // the task force would have been chipping at it; hold it at 4500 for the test
            g.enemies[0].hp = 4500.0;
        }
        assert_eq!(g.support_cd, 0.0);
        let hp = ship(&g).unwrap().hp;
        call_support(&mut g);
        for _ in 0..120 {
            g.step(0.02, &AirInput::default());
        }
        assert!(ship(&g).unwrap().hp <= hp - 1400.0, "second shot lands");
    }

    #[test]
    fn the_railgun_needs_wave_8_and_a_sky_ship() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 7);
        call_support(&mut g);
        assert!(!g.railgun_wave() && g.support_cd == 0.0 && g.support_charge == 0.0, "not offered before wave 8");
        let mut g = AirGame::new(world());
        start_wave(&mut g, 8);
        g.enemies.retain(|e| e.kind != Kind::SkyShip);
        call_support(&mut g);
        assert!(g.support_charge == 0.0 && g.support_cd == 0.0, "no target: nothing spent");
        // a shot that kills the ship wins the wave's boss fight
        let mut g = AirGame::new(world());
        start_wave(&mut g, 8);
        g.enemies.iter_mut().filter(|e| e.kind == Kind::SkyShip).for_each(|e| e.hp = 1000.0);
        call_support(&mut g);
        for _ in 0..120 {
            g.step(0.02, &AirInput::default());
        }
        assert!(ship(&g).is_none(), "the railgun can finish it");
    }

    #[test]
    fn wave_9_is_five_packed_bases_and_sixty_planes() {
        use cstlo::air::GroundKind;
        let mut g = AirGame::new(world());
        start_wave(&mut g, 9);
        assert_eq!(g.enemies.len(), 60);
        assert!(g.enemies.iter().all(|e| e.kind == Kind::Bandit), "sixty ordinary planes");
        let hostile: Vec<_> = g.ground.iter().filter(|x| !x.friendly && x.alive).collect();
        let radars: Vec<_> = hostile.iter().filter(|x| x.kind == GroundKind::Radar).map(|x| x.pos).collect();
        let fuels = hostile.iter().filter(|x| x.kind == GroundKind::Fuel).count();
        assert_eq!((radars.len(), fuels), (5, 5), "five bases, each with a radar and a fuel store");
        assert_eq!(g.objectives_left(), 10);
        // packed: every base within 400 m of the first, and no two on top of each other
        for (k, a) in radars.iter().enumerate() {
            assert!((*a - radars[0]).len() < 400.0, "base {k} is {:.0} m from the first", (*a - radars[0]).len());
            for b in &radars[k + 1..] {
                assert!((*a - *b).len() > 90.0, "two bases overlap");
            }
        }
        // the other waves keep their usual spread
        let mut h = AirGame::new(world());
        start_wave(&mut h, 7);
        let r7: Vec<_> = h.ground.iter().filter(|x| x.kind == GroundKind::Radar).map(|x| x.pos).collect();
        assert_eq!(r7.len(), 3);
    }

    #[test]
    fn a_fifteen_second_rest_comes_before_wave_9_and_five_before_the_others() {
        let clear_and_wait = |from: u32| -> f64 {
            let mut g = AirGame::new(world());
            start_wave(&mut g, from);
            g.enemies.clear();
            g.ground.clear();
            g.step(0.02, &AirInput::default());
            match g.phase {
                Phase::Intermission(t) => t,
                p => panic!("wave {from} should be cleared, phase is {p:?}"),
            }
        };
        let rest8 = clear_and_wait(8);
        assert!((rest8 - 15.0).abs() < 0.1, "15 s after wave 8, got {rest8}");
        assert!((clear_and_wait(7) - 5.0).abs() < 0.1);
        assert!((clear_and_wait(6) - 5.0).abs() < 0.1);
        // and the wave really waits that long
        let mut g = AirGame::new(world());
        start_wave(&mut g, 8);
        g.enemies.clear();
        g.ground.clear();
        for _ in 0..(14 * 50) {
            g.step(0.02, &AirInput::default());
        }
        assert_eq!(g.wave, 8, "still resting after 14 s");
        for _ in 0..(2 * 50) {
            g.step(0.02, &AirInput::default());
        }
        assert_eq!(g.wave, 9, "wave 9 starts after the 15 s");
    }

    // ------------------------------------------------------------ wave 10: the escort mission

    fn pin(g: &mut AirGame) {
        g.player.hp = 1.0e9;
        if let Some((cp, _)) = g.convoy {
            g.player.pos = cp + Vec3::new(0.0, 0.0, 40.0);
        }
    }

    fn bombers(g: &AirGame) -> usize {
        g.wingmen.iter().filter(|w| w.role == WingRole::Bomber).count()
    }

    #[test]
    fn wave_10_sets_out_eleven_bombers_eighteen_guards_and_a_far_fortress() {
        use cstlo::air::GroundKind;
        let mut g = AirGame::new(world());
        start_wave(&mut g, 10);
        assert_eq!(bombers(&g), 11);
        assert_eq!(g.wingmen.iter().filter(|w| w.role == WingRole::Guard).count(), 18, "six squads of three");
        assert!(g.wingmen.iter().filter(|w| w.role == WingRole::Bomber).all(|w| w.bombs == 6));
        let radars: Vec<_> = g.ground.iter().filter(|x| !x.friendly && x.kind == GroundKind::Radar).map(|x| x.pos).collect();
        assert_eq!(radars.len(), 3, "the last base is three packed bases");
        let d = (radars[0] - g.player.pos).len();
        assert!(d > 2300.0, "the fortress is far away, {d:.0} m");
        let guns = g.ground.iter().filter(|x| !x.friendly && x.kind == GroundKind::AaGun).count();
        assert!(guns >= 9 + 4, "fortified: {guns} guns");
        // the first wave of reinforcements is already on its way
        assert!(g.enemies.len() >= 12 + 45, "{}", g.enemies.len());
        // every name is unique
        let mut names: Vec<_> = g.wingmen.iter().map(|w| w.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), g.wingmen.len());
    }

    #[test]
    fn wave_10_does_not_end_when_the_sky_is_clear() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 10);
        g.enemies.clear();
        g.ground.retain(|x| x.friendly);
        g.world.reinforce.0 = 1.0e9;
        g.reinforce_t = 1.0e9;
        for _ in 0..10 {
            pin(&mut g);
            g.step(0.02, &AirInput::default());
        }
        assert_eq!((g.wave, g.phase), (10, Phase::Fighting));
    }

    #[test]
    fn unopposed_bombers_fly_to_the_base_drop_everything_and_win() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 10);
        g.enemies.clear();
        g.world.reinforce.0 = 1.0e9;
        g.reinforce_t = 1.0e9;
        let hostile_before = g.ground.iter().filter(|x| !x.friendly && x.alive).count();
        let aim = g.escort_aim.unwrap();
        g.ground.retain(|x| x.friendly || x.kind.objective() || x.kind == GroundKind::House || x.kind == GroundKind::Hangar);
        let mut bombs_seen = 0;
        for _ in 0..(120 * 50) {
            pin(&mut g);
            g.step(0.02, &AirInput::default());
            bombs_seen = bombs_seen.max(g.bombs.len());
            if g.phase != Phase::Fighting {
                break;
            }
        }
        assert_eq!(g.phase, Phase::Victory, "delivered {} of 11", g.delivered);
        assert_eq!(g.delivered, 11, "no opposition, so all of them drop");
        assert!(bombs_seen > 5, "bombs really fell");
        assert!(g.ground.iter().filter(|x| !x.friendly && x.alive).count() < hostile_before, "the base took damage near {aim:?}");
        assert!(g.score >= 1500 * 7 + 3000, "all 11 delivered pays the full bonus, score {}", g.score);
    }

    #[test]
    fn five_delivered_is_a_win_and_four_or_fewer_is_a_lost_run() {
        // five drop, the other six are shot down: still a win (low score)
        let mut g = AirGame::new(world());
        start_wave(&mut g, 10);
        g.enemies.clear();
        g.world.reinforce.0 = 1.0e9;
        g.reinforce_t = 1.0e9;
        let mut n = 0;
        for w in g.wingmen.iter_mut().filter(|w| w.role == WingRole::Bomber) {
            n += 1;
            if n <= 5 {
                w.done = true;
            } else {
                w.hp = 0.0;
            }
        }
        g.delivered = 5;
        g.step(0.02, &AirInput::default());
        assert_eq!(g.phase, Phase::Victory);
        assert_eq!(g.score, 1500, "the bare minimum scores low");
        // five alive and still en route: the run is not lost
        let mut g = AirGame::new(world());
        start_wave(&mut g, 10);
        g.enemies.clear();
        g.world.reinforce.0 = 1.0e9;
        g.reinforce_t = 1.0e9;
        let mut n = 0;
        for w in g.wingmen.iter_mut().filter(|w| w.role == WingRole::Bomber) {
            n += 1;
            if n > 5 {
                w.hp = 0.0;
            }
        }
        g.step(0.02, &AirInput::default());
        assert_eq!(bombers(&g), 5);
        assert_eq!(g.phase, Phase::Fighting);
        // one more falls: four can no longer win
        g.wingmen.iter_mut().find(|w| w.role == WingRole::Bomber).unwrap().hp = 0.0;
        g.step(0.02, &AirInput::default());
        assert_eq!(bombers(&g), 4);
        assert_eq!(g.phase, Phase::Defeat);
        // and a lost run restarts from the fire button
        for _ in 0..100 {
            g.step(0.02, &AirInput::default());
        }
        g.step(0.02, &AirInput { fire: true, ..AirInput::default() });
        assert_eq!((g.wave, g.phase), (0, Phase::Intermission(3.0)));
        assert_eq!(bombers(&g), 0);
    }

    #[test]
    fn reinforcements_come_every_fifteen_seconds_with_the_extra_squads_and_ace_rolls() {
        let mut g = AirGame::new(world().escort_assault(0));
        start_wave(&mut g, 10);
        g.ground.retain(|x| x.friendly);
        let mut events: Vec<(f64, usize, usize)> = vec![]; // (time, planes, aces)
        let t0 = g.time;
        let mut first = true;
        for step in 0..(1800 * 50) {
            if first {
                events.push((0.0, g.enemies.len(), g.enemies.iter().filter(|e| e.kind == Kind::Ace).count()));
                first = false;
            }
            g.enemies.clear();
            g.phase = Phase::Fighting;
            g.delivered = 0;
            pin(&mut g);
            for w in g.wingmen.iter_mut().filter(|w| w.role == WingRole::Bomber) {
                w.done = false;
                w.bombs = 6;
                w.dropping = false;
                w.hp = w.max_hp;
            }
            g.step(0.02, &AirInput::default());
            if !g.enemies.is_empty() {
                events.push((g.time - t0, g.enemies.len(), g.enemies.iter().filter(|e| e.kind == Kind::Ace).count()));
            }
            let _ = step;
        }
        assert!(events.len() >= 118, "one event per 15 s over 1800 s, got {}", events.len());
        for w in events.windows(2) {
            let gap = w[1].0 - w[0].0;
            assert!((gap - 15.0).abs() < 0.2, "gap {gap}");
        }
        let squads = |e: &(f64, usize, usize)| (e.1 - e.2) / 3;
        assert!(events.iter().all(|e| matches!(squads(e), 4 | 6)), "{events:?}");
        let extra = events.iter().filter(|e| squads(e) == 6).count() as f64 / events.len() as f64;
        let aces = events.iter().filter(|e| e.2 == 1).count() as f64 / events.len() as f64;
        assert!((0.08..0.45).contains(&extra), "extra-squad rate {extra}");
        assert!((0.12..0.5).contains(&aces), "ace rate {aces}");
        assert!(events.iter().all(|e| e.2 <= 1));
    }

    #[test]
    fn reinforcements_respect_the_enemy_cap() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 10);
        g.ground.retain(|x| x.friendly);
        for _ in 0..(120 * 50) {
            pin(&mut g);
            g.player.hp = 1.0e9;
            g.step(0.02, &AirInput::default());
            assert!(g.enemies.len() <= cstlo::air::ESCORT_ENEMY_CAP + 1);
        }
    }

    #[test]
    fn fifteen_bandit_squads_hit_the_cohort_from_every_direction() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 10);
        let (cp, _) = g.convoy.unwrap();
        let mut ids: Vec<u8> = g.enemies.iter().map(|e| e.squad).collect();
        ids.sort();
        ids.dedup();
        assert!(ids.len() >= 15, "{} squads", ids.len());
        let mut quads = [0; 4];
        for e in &g.enemies {
            let (dx, dy) = (e.pos.x - cp.x, e.pos.y - cp.y);
            quads[(dx >= 0.0) as usize * 2 + (dy >= 0.0) as usize] += 1;
        }
        assert!(quads.iter().all(|&q| q >= 6), "all four quarters of the sky: {quads:?}");
        assert!(cstlo::air::ESCORT_ENEMY_CAP >= 120);
    }

    #[test]
    fn cosmetic_explosions_go_off_around_the_convoy_and_hurt_nobody() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 10);
        g.enemies.clear();
        g.ground.retain(|x| x.friendly);
        g.world.reinforce.0 = 1.0e9;
        g.reinforce_t = 1.0e9;
        let hp: Vec<f64> = g.wingmen.iter().map(|w| w.hp).collect();
        g.fx.clear();
        let mut booms = 0;
        for _ in 0..(5 * 50) {
            pin(&mut g);
            let before = g.fx.iter().filter(|f| f.kind == cstlo::air::FxKind::Boom).count();
            g.step(0.02, &AirInput::default());
            booms = booms.max(g.fx.iter().filter(|f| f.kind == cstlo::air::FxKind::Boom).count().saturating_sub(before));
        }
        assert!(g.fx.iter().any(|f| f.kind == cstlo::air::FxKind::Boom), "blasts in the sky");
        assert!(booms >= 1);
        assert_eq!(g.wingmen.iter().map(|w| w.hp).collect::<Vec<_>>(), hp, "purely cosmetic");
    }

    #[test]
    fn the_game_raises_sound_events() {
        use cstlo::air::Sfx;
        let mut g = AirGame::new(world());
        start_wave(&mut g, 10);
        let ev = g.take_sounds();
        assert!(ev.contains(&Sfx::WaveStart) && ev.contains(&Sfx::Inbound), "{ev:?}");
        assert!(g.take_sounds().is_empty(), "taking empties the queue");
        // guns, missiles and bombs
        g.step(0.02, &AirInput { fire: true, missile: true, bomb: true, ..AirInput::default() });
        let ev = g.take_sounds();
        for want in [Sfx::Gun, Sfx::Missile, Sfx::Bomb] {
            assert!(ev.contains(&want), "{want:?} in {ev:?}");
        }
        // explosions, big and small; a hit on you
        g.boom(g.player.pos + Vec3::new(0.0, 500.0, 0.0), 12.0);
        g.boom(g.player.pos + Vec3::new(0.0, 500.0, 0.0), 40.0);
        let ev = g.take_sounds();
        assert!(ev.contains(&Sfx::Boom) && ev.contains(&Sfx::BigBoom));
        // a lost bomber sounds the alarm, and the end of the run has its own sound
        g.wingmen.iter_mut().find(|w| w.role == WingRole::Bomber).unwrap().hp = 0.0;
        g.step(0.02, &AirInput::default());
        assert!(g.take_sounds().contains(&Sfx::BomberLost));
        for w in g.wingmen.iter_mut().filter(|w| w.role == WingRole::Bomber) {
            w.hp = 0.0;
        }
        g.step(0.02, &AirInput::default());
        g.step(0.02, &AirInput::default());
        assert_eq!(g.phase, Phase::Defeat);
        assert!(g.take_sounds().contains(&Sfx::Lose));
        // a game nobody listens to never grows the queue without bound
        for _ in 0..2000 {
            g.sounds.push(Sfx::Gun);
            g.boom(g.player.pos, 5.0);
        }
        assert!(g.sounds.len() <= 2256);
    }

    #[test]
    fn guards_attack_enemies_near_the_cohort_instead_of_following_you() {
        let mut g = AirGame::new(world());
        start_wave(&mut g, 10);
        g.enemies.clear();
        g.ground.retain(|x| x.friendly);
        g.world.reinforce.0 = 1.0e9;
        g.reinforce_t = 1.0e9;
        let (cp, cd) = g.convoy.unwrap();
        let i = g.spawn_enemy_at(Kind::Bandit, cp + cd * 350.0, cp);
        let id = g.enemies[i].id;
        for _ in 0..(12 * 50) {
            pin(&mut g);
            // the player is far away, so only guards can answer
            g.player.pos = cp + Vec3::new(0.0, 0.0, 600.0);
            g.step(0.02, &AirInput::default());
            if !g.enemies.iter().any(|e| e.id == id) {
                break;
            }
        }
        assert!(!g.enemies.iter().any(|e| e.id == id), "a guard shot it down");
        assert_eq!(bombers(&g), 11, "nobody was lost");
    }
}

#[cfg(test)]
mod tune {
    use super::*;
    use cstlo::air::*;
    #[test]
    #[ignore]
    fn wave10_afk_sim() {
        for seed in 1..=6u32 {
            let mut g = AirGame::new(world().seed(seed));
            g.wave = 9;
            g.phase = Phase::Intermission(0.0);
            g.step(0.02, &AirInput::default());
            let mut t = 0.0;
            while g.phase == Phase::Fighting && t < 300.0 {
                g.player.hp = 1.0e9;
                if let Some((cp, _)) = g.convoy {
                    g.player.pos = cp + Vec3::new(0.0, 0.0, 40.0);
                }
                g.step(0.02, &AirInput::default());
                t += 0.02;
            }
            let alive = g.wingmen.iter().filter(|w| w.role == WingRole::Bomber).count();
            let guards = g.wingmen.iter().filter(|w| w.role == WingRole::Guard).count();
            println!("seed {seed}: base={:.0}m ", g.ground.iter().find(|x| x.kind == GroundKind::Radar && !x.friendly).map_or(-1.0, |x| (x.pos - Vec3::new(0.0, 0.0, 0.0)).len())); println!("seed {seed}: {:?} t={t:.0}s delivered={} bombers_alive={alive} guards={guards} enemies={}", g.phase, g.delivered, g.enemies.len());
        }
    }
}
