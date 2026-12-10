//! Fighter HUD: gunsight, target brackets, radar, gauges, warnings.

use super::canvas::{Cam, Canvas};
use super::game::{AirGame, Fate, Kind, Phase};
use super::vec3::Vec3;
use crate::color::Rgb;
use crate::font::{draw_text_shadowed, text_width, GLYPH_H};

const GREEN: Rgb = Rgb(110, 255, 140);
const DIM: Rgb = Rgb(70, 170, 95);
const RED: Rgb = Rgb(255, 80, 70);
const AMBER: Rgb = Rgb(255, 205, 70);

impl AirGame {
    pub(super) fn draw_hud(&self, cv: &mut Canvas, cam: &Cam) {
        let (w, h) = (cv.w, cv.h);
        let s = if h >= 190 { 2 } else { 1 };
        let m = 4 * s as i32;
        let txt = |cv: &mut Canvas, x: i32, y: i32, t: &str, c: Rgb| draw_text_shadowed(cv.fb, x, y, t, c, s);
        let lh = (GLYPH_H * s) as i32 + 3;

        if self.hit_flash > 0.0 {
            let a = self.hit_flash * 0.35;
            let b = (4 * s) as i32;
            cv.rect(0, 0, w, b, RED, a);
            cv.rect(0, h - b, w, b, RED, a);
            cv.rect(0, b, b, h - 2 * b, RED, a);
            cv.rect(w - b, b, b, h - 2 * b, RED, a);
        }

        // boss health bar across the top
        if let Some(b) = self.enemies.iter().find(|e| e.kind == Kind::SkyShip) {
            let bw = (w / 2).max(80);
            let (bx, by) = ((w - bw) / 2, m + (GLYPH_H * s) as i32 + 6);
            let label = "SKY SHIP";
            draw_text_shadowed(cv.fb, (w - text_width(label, s) as i32) / 2, m, label, Rgb(255, 90, 70), s);
            cv.rect(bx - 1, by - 1, bw + 2, 6 * s as i32 + 2, Rgb(0, 0, 0), 0.6);
            cv.rect(bx, by, (bw as f64 * (b.hp / b.max_hp).clamp(0.0, 1.0)) as i32, 6 * s as i32, Rgb(235, 70, 60), 1.0);
        }

        // the rest between waves
        if let Phase::Intermission(t) = self.phase {
            if self.wave > 0 && t > 0.0 && !self.is_dead() {
                let msg = format!("NEXT WAVE IN {}", t.ceil() as i32);
                draw_text_shadowed(cv.fb, (w - text_width(&msg, s) as i32) / 2, h / 3, &msg, AMBER, s);
            }
        }

        // Support: Railgun status
        if self.world.escort.0 != 0 && self.wave == self.world.escort.0 {
            use super::game::WingRole;
            let alive = self.wingmen.iter().filter(|w| w.role == WingRole::Bomber).count();
            let en = self.wingmen.iter().filter(|w| w.role == WingRole::Bomber && !w.done).count();
            let (total, win) = (self.world.escort.1, self.world.escort.2);
            let msg = format!("BOMBERS {alive}/{total}  DROPPED {}/{win}  EN ROUTE {en}", self.delivered);
            let col = if self.delivered + en as u32 <= win + 1 { AMBER } else { GREEN };
            draw_text_shadowed(cv.fb, (w - text_width(&msg, s) as i32) / 2, m, &msg, col, s);
        }
        if self.railgun_wave() {
            let (msg, col) = if self.support_charge > 0.0 {
                (format!("RAILGUN CHARGING {:.1}", self.support_charge), AMBER)
            } else if self.support_cd > 0.0 {
                (format!("RAILGUN {:.0}s", self.support_cd.ceil()), DIM)
            } else {
                ("RAILGUN READY [C]".to_string(), GREEN)
            };
            let y = m + (GLYPH_H * s) as i32 + 6 + 6 * s as i32 + 6;
            draw_text_shadowed(cv.fb, (w - text_width(&msg, s) as i32) / 2, if self.enemies.iter().any(|e| e.kind == Kind::SkyShip) { y } else { m }, &msg, col, s);
        }

        let alive = !self.is_dead();
        if alive {
            self.draw_targets(cv, cam, s as i32);
            self.draw_wingmen(cv, cam, s as i32);
            self.draw_ground_marks(cv, cam, s as i32);
            // gunsight: where the bullets converge
            let aim = if self.cockpit { cam.screen(self.player.pos + self.player.att.fwd * 400.0) } else { cam.screen(self.player.pos + self.player.att.fwd * 350.0) };
            if let Some((x, y, _)) = aim {
                let (x, y, r) = (x as i32, y as i32, 5 * s as i32);
                cv.ring(x, y, r, GREEN);
                cv.put(x, y, GREEN);
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    cv.line(x + dx * r, y + dy * r, x + dx * (r + 3 * s as i32), y + dy * (r + 3 * s as i32), GREEN);
                }
            }
        }

        // top-left: score / wave
        txt(cv, m, m, &format!("SCORE {}", self.score), GREEN);
        txt(cv, m, m + lh, &format!("WAVE {}  FOES {}{}", self.wave.max(1), self.enemies.len(), if self.objectives_left() > 0 { format!("  TGT {}", self.objectives_left()) } else { String::new() }), DIM);

        // gauges under the score (top-left keeps the bottom free for touch controls)
        let g = self.player.hp / (self.world.player_hp * self.hp_mult);
        let bw = 48 * s as i32;
        let bh = 4 * s as i32;
        txt(cv, m, m + lh * 2, &format!("SPD {:>3}", (self.player.speed * 3.6) as i32), GREEN);
        txt(cv, m, m + lh * 3, &format!("ALT {:>3}", self.player.pos.z.max(0.0) as i32), GREEN);
        txt(cv, m, m + lh * 4, &format!("MSL {}{}{}{}", self.missiles_left, if self.gmissiles_left > 0 { format!("  GND {}", self.gmissiles_left) } else { String::new() }, if self.world.bombs > 0 { format!("  BMB {}", self.bombs_left) } else { String::new() }, if self.world.wingmen > 0 { format!("  WING {}/{}", self.wingmen.iter().filter(|w| w.role == super::game::WingRole::Fighter).count(), self.fighter_slots()) } else { String::new() }), if self.missiles_left > 0 { GREEN } else { RED });
        let by = m + lh * 5 + 2;
        cv.rect(m, by, bw, bh, Rgb(0, 0, 0), 0.5);
        cv.rect(m, by, (bw as f64 * self.player.throttle) as i32, bh, AMBER, 0.95);
        let by = by + bh + 2 * s as i32;
        cv.rect(m, by, bw, bh, Rgb(0, 0, 0), 0.5);
        cv.rect(m, by, (bw as f64 * g.clamp(0.0, 1.0)) as i32, bh, if g > 0.35 { GREEN } else { RED }, 0.95);

        self.draw_radar(cv, s as i32);

        // warnings
        let blink = (self.time * 4.0) as i32 % 2 == 0;
        if alive {
            let vz = self.player.att.fwd.z * self.player.speed;
            let agl = self.player.pos.z - self.ground_below();
            if vz < -5.0 && agl / -vz < 3.5 && blink {
                let t = "PULL UP";
                txt(cv, (w - text_width(t, s) as i32) / 2, h * 3 / 4, t, RED);
            } else if self.stall && blink {
                let t = "STALL";
                txt(cv, (w - text_width(t, s) as i32) / 2, h * 3 / 4, t, AMBER);
            }
        }

        if let Some((t, _)) = &self.toast {
            let sc = s + 1;
            let tw = text_width(t, sc) as i32;
            draw_text_shadowed(cv.fb, (w - tw) / 2, h / 6, t, AMBER, sc);
        }
        if let Fate::Dead { t, .. } = self.fate {
            if t > 1.2 {
                let m = "FIRE TO RESTART";
                txt(cv, (w - text_width(m, s) as i32) / 2, h / 2, m, GREEN);
            }
        } else if self.phase == Phase::Victory || self.phase == Phase::Defeat {
            let win = self.phase == Phase::Victory;
            let head = if self.world.escort.0 != 0 && self.wave == self.world.escort.0 {
                if win { "MISSION COMPLETE" } else { "MISSION FAILED" }
            } else {
                "VICTORY"
            };
            let (col, lh) = (if win { GREEN } else { RED }, (GLYPH_H * s) as i32 + 6);
            txt(cv, (w - text_width(head, s) as i32) / 2, h / 2 - lh, head, col);
            let m = format!("FINAL SCORE {}", self.score);
            txt(cv, (w - text_width(&m, s) as i32) / 2, h / 2, &m, col);
            if self.end_t > 1.5 {
                let r = "FIRE TO RESTART";
                txt(cv, (w - text_width(r, s) as i32) / 2, h / 2 + lh, r, DIM);
            }
        }
    }

    fn draw_ground_marks(&self, cv: &mut Canvas, cam: &Cam, s: i32) {
        // bomb sight: where a bomb dropped now would land
        if self.bombs_left > 0 {
            if let Some((x, y, _)) = self.bomb_impact().and_then(|p| cam.screen(p)) {
                let (x, y, r) = (x as i32, y as i32, 3 * s);
                if x > 0 && y > 0 && x < cv.w && y < cv.h {
                    cv.line(x - r, y - r, x + r, y + r, AMBER);
                    cv.line(x - r, y + r, x + r, y - r, AMBER);
                    cv.ring(x, y, r + 2, AMBER);
                }
            }
        }
        for g in self.ground.iter().filter(|g| g.alive && !g.friendly) {
            let important = g.kind.objective() || g.kind.lockable();
            if !important {
                continue;
            }
            let dist = (g.pos - self.player.pos).len();
            let Some((x, y, z)) = cam.screen(g.centre()) else { continue };
            if x < 2.0 || y < 2.0 || x > (cv.w - 2) as f64 || y > (cv.h - 2) as f64 || dist > 1300.0 {
                continue;
            }
            let is_lock = self.lock.is_some_and(|l| l.0 == g.id);
            let locked = self.locked() == Some(g.id);
            let col = if locked { RED } else if is_lock { AMBER } else if g.kind.objective() { Rgb(255, 150, 40) } else { Rgb(200, 90, 80) };
            let (x, y) = (x as i32, y as i32);
            let half = ((g.hit_radius() * cam.f / z) as i32).clamp(3 * s, 20 * s);
            if g.kind.objective() || is_lock || dist < 500.0 {
                let l = (half / 2).max(2);
                for (sx, sy) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
                    let (cx, cy) = (x + sx * half, y + sy * half);
                    cv.line(cx, cy, cx - sx * l, cy, col);
                    cv.line(cx, cy, cx, cy - sy * l, col);
                }
                let label = if g.kind.objective() || is_lock { format!("{} {}", g.kind.name(), dist as i32) } else { format!("{}", dist as i32) };
                draw_text_shadowed(cv.fb, x - text_width(&label, 1) as i32 / 2, y + half + 3, &label, col, 1);
            } else {
                cv.dot(x, y, 1, col);
            }
            if is_lock {
                let bw = half * 2;
                let p = self.lock.map_or(0.0, |l| l.1);
                cv.rect(x - half, y - half - 5, bw, 3, Rgb(0, 0, 0), 0.5);
                cv.rect(x - half, y - half - 5, (bw as f64 * p) as i32, 3, col, 1.0);
            }
        }
    }

    fn draw_wingmen(&self, cv: &mut Canvas, cam: &Cam, s: i32) {
        let col = Rgb(90, 220, 255);
        for w in &self.wingmen {
            let Some((x, y, z)) = cam.screen(w.pos) else { continue };
            if x < 2.0 || y < 2.0 || x > (cv.w - 2) as f64 || y > (cv.h - 2) as f64 {
                continue;
            }
            let (x, y) = (x as i32, y as i32);
            let half = ((4.0 * cam.f / z) as i32).clamp(3 * s, 9 * s);
            // a diamond marks a friend
            cv.line(x, y - half, x + half, y, col);
            cv.line(x + half, y, x, y + half, col);
            cv.line(x, y + half, x - half, y, col);
            cv.line(x - half, y, x, y - half, col);
            let label = if w.role == super::game::WingRole::Cas { format!("{} B{}", w.name, w.bombs) } else { w.name.to_string() };
            if w.role != super::game::WingRole::Guard {
                draw_text_shadowed(cv.fb, x - text_width(&label, 1) as i32 / 2, y - half - 9, &label, col, 1);
            }
            let hp = (w.hp / w.max_hp).clamp(0.0, 1.0);
            cv.rect(x - half, y + half + 3, half * 2, 2, Rgb(0, 0, 0), 0.5);
            cv.rect(x - half, y + half + 3, (half as f64 * 2.0 * hp) as i32, 2, if hp > 0.4 { col } else { RED }, 1.0);
        }
    }

    fn draw_targets(&self, cv: &mut Canvas, cam: &Cam, s: i32) {
        let (w, h) = (cv.w, cv.h);
        for e in &self.enemies {
            let c = cam.to_cam(e.pos);
            let dist = (e.pos - self.player.pos).len();
            let is_lock = self.lock.is_some_and(|l| l.0 == e.id);
            let locked = self.locked() == Some(e.id);
            let col = if locked { RED } else if is_lock { AMBER } else if e.kind == Kind::Ace { Rgb(255, 120, 200) } else if e.kind == Kind::SkyShip { Rgb(255, 90, 70) } else { DIM };
            let on = c.z > 0.6 && {
                let (x, y) = cam.project(c);
                x > 2.0 && y > 2.0 && x < (w - 2) as f64 && y < (h - 2) as f64
            };
            if on {
                let (x, y) = cam.project(c);
                let (x, y) = (x as i32, y as i32);
                let size = if e.kind == Kind::SkyShip { 70.0 } else { 11.0 };
                let half = ((size * cam.f / c.z) as i32).clamp(4 * s, if e.kind == Kind::SkyShip { 90 * s } else { 36 * s });
                let l = (half / 2).max(2);
                for (sx, sy) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
                    let (cx, cy) = (x + sx * half, y + sy * half);
                    cv.line(cx, cy, cx - sx * l, cy, col);
                    cv.line(cx, cy, cx, cy - sy * l, col);
                }
                let label = format!("{}", dist as i32);
                draw_text_shadowed(cv.fb, x - text_width(&label, 1) as i32 / 2, y + half + 3, &label, col, 1);
                if is_lock {
                    let bw = half * 2;
                    let p = self.lock.map_or(0.0, |l| l.1);
                    cv.rect(x - half, y - half - 5, bw, 3, Rgb(0, 0, 0), 0.5);
                    cv.rect(x - half, y - half - 5, (bw as f64 * p) as i32, 3, col, 1.0);
                    if locked {
                        draw_text_shadowed(cv.fb, x - text_width("LOCK", 1) as i32 / 2, y - half - 14, "LOCK", RED, 1);
                    }
                }
            } else {
                // arrow on the screen edge towards the off-screen enemy
                let (mut dx, mut dy) = (c.x, -c.y);
                if c.z < 0.0 {
                    dx = -dx;
                    dy = -dy;
                }
                let l = (dx * dx + dy * dy).sqrt().max(1e-6);
                let (dx, dy) = (dx / l, dy / l);
                let (ex, ey) = (w as f64 * 0.5 - 8.0 * s as f64, h as f64 * 0.5 - 8.0 * s as f64);
                let k = (ex / dx.abs().max(1e-6)).min(ey / dy.abs().max(1e-6)) * 0.98;
                let (ax, ay) = ((w as f64 * 0.5 + dx * k) as i32, (h as f64 * 0.5 + dy * k) as i32);
                let n = 5 * s;
                let (px, py) = (-dy, dx);
                let tip = (ax + (dx * n as f64) as i32, ay + (dy * n as f64) as i32);
                let b1 = (ax - (dx * n as f64 * 0.4) as i32 + (px * n as f64 * 0.7) as i32, ay - (dy * n as f64 * 0.4) as i32 + (py * n as f64 * 0.7) as i32);
                let b2 = (ax - (dx * n as f64 * 0.4) as i32 - (px * n as f64 * 0.7) as i32, ay - (dy * n as f64 * 0.4) as i32 - (py * n as f64 * 0.7) as i32);
                cv.line(tip.0, tip.1, b1.0, b1.1, col);
                cv.line(tip.0, tip.1, b2.0, b2.1, col);
                cv.line(b1.0, b1.1, b2.0, b2.1, col);
            }
        }
    }

    fn draw_radar(&self, cv: &mut Canvas, s: i32) {
        let r = ((cv.h as f64 * 0.14) as i32).max(16);
        let (cx, cy) = (cv.w - r - 4 * s, r + 4 * s);
        let range = 1400.0;
        for yy in -r..=r {
            for xx in -r..=r {
                if xx * xx + yy * yy <= r * r {
                    cv.blend(cx + xx, cy + yy, Rgb(0, 30, 10), 0.45);
                }
            }
        }
        cv.ring(cx, cy, r, DIM);
        cv.ring(cx, cy, r / 2, Rgb(40, 100, 60));
        // heading-up: rotate world offsets so the nose points up the radar
        let hd = self.player.att.heading();
        let (sn, cs) = hd.sin_cos();
        for e in &self.enemies {
            let d = e.pos - self.player.pos;
            // east/north -> right/forward
            let right = d.x * cs - d.y * sn;
            let fwd = d.x * sn + d.y * cs;
            let mut v = Vec3::new(right, fwd, 0.0);
            let l = v.len() / range;
            if l > 1.0 {
                v = v * (1.0 / l);
            }
            let (px, py) = (cx + (v.x / range * r as f64) as i32, cy - (v.y / range * r as f64) as i32);
            let col = if self.locked() == Some(e.id) { RED } else if e.kind == Kind::Ace { Rgb(255, 120, 200) } else { AMBER };
            cv.dot(px, py, if e.kind == Kind::SkyShip { (3 * s).max(3) } else { s.max(1) }, if e.kind == Kind::SkyShip { Rgb(255, 90, 70) } else { col });
        }
        for g in self.ground.iter().filter(|g| g.alive && !g.friendly && (g.kind.objective() || g.kind == super::ground::GroundKind::AaGun)) {
            let d = g.pos - self.player.pos;
            let (right, fwd) = (d.x * cs - d.y * sn, d.x * sn + d.y * cs);
            let (px, py) = (cx + (right / range * r as f64) as i32, cy - (fwd / range * r as f64) as i32);
            if (px - cx).pow(2) + (py - cy).pow(2) > r * r {
                continue;
            }
            let col = if g.kind.objective() { Rgb(255, 150, 40) } else { Rgb(170, 80, 70) };
            let n = if g.kind.objective() { s.max(1) } else { (s / 2).max(1) };
            cv.rect(px - n, py - n, 2 * n + 1, 2 * n + 1, col, 1.0);
        }
        for w in &self.wingmen {
            let d = w.pos - self.player.pos;
            let (right, fwd) = (d.x * cs - d.y * sn, d.x * sn + d.y * cs);
            let mut v = Vec3::new(right, fwd, 0.0);
            let l = v.len() / range;
            if l > 1.0 {
                v = v * (1.0 / l);
            }
            cv.dot(cx + (v.x / range * r as f64) as i32, cy - (v.y / range * r as f64) as i32, s.max(1), Rgb(90, 220, 255));
        }
        // your own tanks and guns: cyan squares
        for g in self.ground.iter().filter(|g| g.alive && g.friendly) {
            let d = g.pos - self.player.pos;
            let (right, fwd) = (d.x * cs - d.y * sn, d.x * sn + d.y * cs);
            let (px, py) = (cx + (right / range * r as f64) as i32, cy - (fwd / range * r as f64) as i32);
            if (px - cx).pow(2) + (py - cy).pow(2) > r * r {
                continue;
            }
            let n = (s / 2).max(1);
            cv.rect(px - n, py - n, 2 * n + 1, 2 * n + 1, Rgb(90, 220, 255), 1.0);
        }
        cv.line(cx, cy - 2 * s, cx - 2 * s, cy + 2 * s, GREEN);
        cv.line(cx, cy - 2 * s, cx + 2 * s, cy + 2 * s, GREEN);
    }
}
