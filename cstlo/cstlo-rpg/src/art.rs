//! Character and monster sprites, painted from shapes at any scale.
use crate::data::Foe;
use crate::paint::*;
use cstlo::{color::Rgb, render::Framebuffer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hat {
    None,
    Pointed,
    Helm,
    Hood,
    Cap,
    Bandana,
}

#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub skin: Rgb,
    pub hair: Rgb,
    pub cloth: Rgb,
    pub accent: Rgb,
    pub hat: Hat,
}

pub const KESS: Look = Look { skin: Rgb(240, 200, 170), hair: Rgb(120, 60, 40), cloth: Rgb(90, 110, 170), accent: Rgb(200, 60, 60), hat: Hat::Helm };
pub const ODO: Look = Look { skin: Rgb(232, 190, 160), hair: Rgb(60, 70, 120), cloth: Rgb(40, 140, 150), accent: Rgb(240, 210, 90), hat: Hat::Pointed };
pub const PIM: Look = Look { skin: Rgb(244, 210, 180), hair: Rgb(210, 140, 60), cloth: Rgb(110, 150, 80), accent: Rgb(230, 130, 50), hat: Hat::Bandana };
pub const HERO_LOOKS: [Look; 3] = [KESS, ODO, PIM];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Down,
    Up,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Pose {
    /// Walk phase in radians (0 when standing).
    pub walk: f32,
    /// Lunge forward (battle attack), 0..1.
    pub lunge: f32,
    /// Lying down.
    pub ko: bool,
    /// Arms raised (casting / victory).
    pub cheer: f32,
    /// Hit flash 0..1 (whitens the sprite).
    pub flash: f32,
    /// Crouched guarding.
    pub guard: bool,
}

/// A person standing with feet at `(x, y)`, `s` pixels per sprite pixel (the sprite is about 12x22).
pub fn person(fb: &mut Framebuffer, x: f32, y: f32, l: &Look, face: Face, p: &Pose, s: f32) {
    let ink = Rgb(40, 28, 36);
    let flash = |c: Rgb| if p.flash > 0.0 { c.lerp(Rgb(255, 255, 255), p.flash.min(1.0) * 0.85) } else { c };
    ellipse(fb, x, y, 6.5 * s, 2.0 * s, Rgb(0, 0, 0), 0.28);
    if p.ko {
        // lying on its side
        ellipse(fb, x, y - 2.5 * s, 8.0 * s, 2.6 * s, ink, 1.0);
        ellipse(fb, x, y - 2.6 * s, 7.2 * s, 2.0 * s, flash(l.cloth), 1.0);
        disc(fb, x - 7.5 * s, y - 3.2 * s, 2.6 * s, ink);
        disc(fb, x - 7.5 * s, y - 3.2 * s, 2.1 * s, flash(l.skin));
        return;
    }
    let bob = if p.walk != 0.0 { (p.walk * 2.0).sin().abs() * 0.9 * s } else { 0.0 };
    let sway = p.walk.sin();
    let crouch = if p.guard { 3.0 * s } else { 0.0 };
    let (lx, ly) = (x + p.lunge * 9.0 * s * if face == Face::Left { -1.0 } else { 1.0 }, y);
    // legs
    let leg = |fb: &mut Framebuffer, dx: f32, off: f32| {
        rect_f(fb, lx + dx * s - 1.4 * s, ly - 7.0 * s + crouch - off.max(0.0) * 1.2 * s, 2.8 * s, 6.6 * s - crouch + off.max(0.0) * 1.2 * s, ink);
        rect_f(fb, lx + dx * s - 1.0 * s, ly - 7.0 * s + crouch - off.max(0.0) * 1.2 * s, 2.0 * s, 6.0 * s - crouch + off.max(0.0) * 1.2 * s, flash(Rgb(70, 60, 72)));
    };
    leg(fb, -2.0, sway);
    leg(fb, 2.0, -sway);
    // torso
    let ty = ly - 14.0 * s - bob + crouch;
    rect_f(fb, lx - 4.4 * s, ty - 0.4 * s, 8.8 * s, 8.4 * s, ink);
    rect_f(fb, lx - 3.8 * s, ty + 0.2 * s, 7.6 * s, 7.4 * s, flash(l.cloth));
    rect_f(fb, lx - 3.8 * s, ty + 5.4 * s, 7.6 * s, 1.2 * s, flash(l.accent)); // belt / hem
    rect_f(fb, lx - 3.8 * s, ty + 0.2 * s, 2.0 * s, 7.4 * s, flash(l.cloth.scale(1.2))); // lit side
    // arms
    let arm_y = ty + 1.0 * s;
    let (ar, al) = if p.cheer > 0.0 { (-6.0 * s * p.cheer, -6.0 * s * p.cheer) } else { (sway * 1.6 * s, -sway * 1.6 * s) };
    rect_f(fb, lx - 5.8 * s, arm_y + al.max(-6.0 * s) * 0.0 + if p.cheer > 0.0 { al } else { al * 0.5 }, 2.0 * s, 6.0 * s, ink);
    rect_f(fb, lx + 3.8 * s, arm_y + if p.cheer > 0.0 { ar } else { ar * 0.5 }, 2.0 * s, 6.0 * s, ink);
    rect_f(fb, lx - 5.5 * s, arm_y + if p.cheer > 0.0 { al } else { al * 0.5 } + 0.4 * s, 1.4 * s, 5.0 * s, flash(l.cloth));
    rect_f(fb, lx + 4.1 * s, arm_y + if p.cheer > 0.0 { ar } else { ar * 0.5 } + 0.4 * s, 1.4 * s, 5.0 * s, flash(l.cloth));
    // head
    let hy = ty - 3.6 * s;
    disc(fb, lx, hy, 5.0 * s, ink);
    disc(fb, lx, hy, 4.5 * s, flash(l.skin));
    // hair / hat
    if face != Face::Down || l.hat == Hat::None {
        let back = if face == Face::Up { 4.4 } else { 2.2 };
        ellipse(fb, lx, hy - 1.0 * s, 4.6 * s, back * s, flash(l.hair), 1.0);
    } else {
        ellipse(fb, lx, hy - 2.4 * s, 4.6 * s, 2.0 * s, flash(l.hair), 1.0);
    }
    match l.hat {
        Hat::Pointed => {
            ellipse(fb, lx, hy - 3.0 * s, 6.8 * s, 1.5 * s, ink, 1.0);
            for i in 0..8 {
                let k = i as f32 / 8.0;
                let w = (1.0 - k) * 4.2 * s;
                rect_f(fb, lx - w * 0.5 + k * 1.8 * s, hy - 3.2 * s - k * 9.0 * s, w, 1.3 * s + 0.4, flash(l.cloth.scale(0.9)));
            }
            rect_f(fb, lx - 3.4 * s, hy - 3.6 * s, 6.8 * s, 1.0 * s, flash(l.accent));
        }
        Hat::Helm => {
            ellipse(fb, lx, hy - 1.8 * s, 5.0 * s, 3.6 * s, ink, 1.0);
            ellipse(fb, lx, hy - 1.8 * s, 4.5 * s, 3.2 * s, flash(Rgb(176, 186, 206)), 1.0);
            rect_f(fb, lx - 0.7 * s, hy - 7.2 * s, 1.4 * s, 3.0 * s, flash(l.accent));
        }
        Hat::Hood => ellipse(fb, lx, hy - 0.8 * s, 5.2 * s, 4.0 * s, flash(l.cloth.scale(0.8)), 1.0),
        Hat::Cap => {
            ellipse(fb, lx, hy - 2.4 * s, 4.8 * s, 2.4 * s, flash(l.accent), 1.0);
            rect_f(fb, lx - 5.5 * s, hy - 1.6 * s, 11.0 * s, 1.0 * s, flash(l.accent.scale(0.8)));
        }
        Hat::Bandana => {
            rect_f(fb, lx - 4.5 * s, hy - 2.4 * s, 9.0 * s, 1.6 * s, flash(l.accent));
            line(fb, (lx + 4.0 * s, hy - 1.8 * s), (lx + 7.0 * s, hy - 0.2 * s + sway * 0.6 * s), 1.2 * s, flash(l.accent));
        }
        Hat::None => {}
    }
    // face
    let eye = Rgb(30, 24, 40);
    match face {
        Face::Down => {
            disc(fb, lx - 1.8 * s, hy + 0.4 * s, 0.75 * s, eye);
            disc(fb, lx + 1.8 * s, hy + 0.4 * s, 0.75 * s, eye);
            rect_f(fb, lx - 0.7 * s, hy + 2.4 * s, 1.4 * s, 0.5 * s, Rgb(170, 90, 90));
        }
        Face::Left => disc(fb, lx - 2.4 * s, hy + 0.5 * s, 0.75 * s, eye),
        Face::Right => disc(fb, lx + 2.4 * s, hy + 0.5 * s, 0.75 * s, eye),
        Face::Up => {}
    }
}

/// A rectangle with fractional coordinates (snapped).
pub fn rect_f(fb: &mut Framebuffer, x: f32, y: f32, w: f32, h: f32, c: Rgb) {
    let (x0, y0) = (x.round() as i32, y.round() as i32);
    rect(fb, x0, y0, (w.round() as i32).max(1), (h.round() as i32).max(1), c);
}

/// A monster standing at `(x, y)` (its feet/water line), `t` is the animation clock.
pub fn foe(fb: &mut Framebuffer, f: Foe, x: f32, y: f32, t: f32, flash: f32, fade: f32) {
    if fade >= 1.0 {
        return;
    }
    let fl = |c: Rgb| {
        let c = if flash > 0.0 { c.lerp(Rgb(255, 255, 255), (flash * 2.5).min(1.0) * 0.85) } else { c };
        c.lerp(Rgb(255, 255, 255), fade * 0.5)
    };
    let ink = Rgb(30, 24, 36);
    let a = 1.0 - fade;
    match f {
        Foe::DockRat => {
            let bob = (t * 6.0).sin() * 1.2;
            ellipse(fb, x, y, 17.0, 4.0, Rgb(0, 0, 0), 0.28 * a);
            // tail
            for i in 0..14 {
                let k = i as f32;
                disc(fb, x + 14.0 + k * 1.6, y - 5.0 - (k * 0.35 + (t * 3.0 + k * 0.4).sin() * 1.4), 1.3 - k * 0.04, fl(Rgb(200, 150, 150)));
            }
            ellipse(fb, x, y - 9.0 + bob, 16.0, 9.5, ink, a);
            ellipse(fb, x, y - 9.0 + bob, 15.0, 8.6, fl(Rgb(128, 108, 96)), a);
            ellipse(fb, x - 2.0, y - 12.0 + bob, 11.0, 4.5, fl(Rgb(160, 138, 122)), a);
            // head
            ellipse(fb, x - 14.0, y - 10.0 + bob, 8.5, 6.2, ink, a);
            ellipse(fb, x - 14.0, y - 10.0 + bob, 7.7, 5.5, fl(Rgb(146, 124, 110)), a);
            disc(fb, x - 21.0, y - 9.0 + bob, 2.0, fl(Rgb(236, 150, 160)));
            disc(fb, x - 11.0, y - 17.0 + bob, 3.6, ink);
            disc(fb, x - 11.0, y - 17.0 + bob, 2.6, fl(Rgb(230, 160, 170)));
            disc(fb, x - 16.0, y - 12.0 + bob, 1.3, fl(Rgb(255, 60, 50)));
            for i in 0..2 {
                rect_f(fb, x - 9.0 + i as f32 * 12.0, y - 3.0, 3.0, 3.0, ink);
            }
        }
        Foe::BogSlime => {
            let w = 1.0 + (t * 3.0).sin() * 0.07;
            ellipse(fb, x, y, 20.0, 4.0, Rgb(0, 0, 0), 0.28 * a);
            ellipse(fb, x, y - 11.0, 19.0 * w, 12.0 / w, Rgb(30, 80, 50), a);
            ellipse(fb, x, y - 11.0, 18.0 * w, 11.0 / w, fl(Rgb(96, 190, 100)), a);
            ellipse(fb, x - 5.0, y - 16.0, 8.0, 4.0, fl(Rgb(170, 240, 160)), a * 0.8);
            for (dx, dy) in [(-6.0, -10.0), (6.0, -10.0)] {
                disc(fb, x + dx, y + dy, 3.2, Rgb(250, 250, 250));
                disc(fb, x + dx + 0.7, y + dy + 0.4, 1.7, ink);
            }
            rect_f(fb, x - 3.0, y - 4.0, 6.0, 1.3, ink);
            disc(fb, x + 8.0, y - 22.0 - (t * 4.0).sin().abs() * 3.0, 2.0, fl(Rgb(150, 230, 150)));
        }
        Foe::Wisp => {
            let bob = (t * 2.5).sin() * 4.0;
            ellipse(fb, x, y + 2.0, 12.0, 3.0, Rgb(0, 0, 0), 0.2 * a);
            for i in 0..5 {
                let k = i as f32;
                let (gx, gy) = (x + (t * 3.0 + k).sin() * 3.0 * (k + 1.0) * 0.5, y - 20.0 - k * 7.0 + bob);
                ellipse(fb, gx, gy, 9.0 - k * 1.4, 10.0 - k * 1.2, fl(Rgb(255, 170 + i as u8 * 10, 60)), a * (0.8 - k * 0.12));
            }
            for k in [1.7f32, 1.3] {
                ellipse(fb, x, y - 14.0 + bob, 12.0 * k, 12.0 * k, fl(Rgb(255, 210, 120)), a * 0.12);
            }
            ellipse(fb, x, y - 15.0 + bob, 9.0, 10.0, fl(Rgb(255, 238, 150)), a);
            disc(fb, x - 3.0, y - 15.0 + bob, 1.7, ink);
            disc(fb, x + 3.0, y - 15.0 + bob, 1.7, ink);
            ellipse(fb, x, y - 11.0 + bob, 2.6, 1.4, ink, a);
        }
        Foe::Crab => {
            let sc = (t * 2.0).sin() * 2.0;
            ellipse(fb, x, y, 24.0, 4.0, Rgb(0, 0, 0), 0.28 * a);
            for i in 0..3 {
                let k = i as f32 * 6.0 - 6.0;
                line(fb, (x - 10.0, y - 6.0 + k * 0.2), (x - 20.0 - i as f32, y - 1.0), 1.8, ink);
                line(fb, (x + 10.0, y - 6.0 + k * 0.2), (x + 20.0 + i as f32, y - 1.0), 1.8, ink);
            }
            ellipse(fb, x, y - 11.0, 17.0, 10.0, ink, a);
            ellipse(fb, x, y - 11.0, 16.0, 9.0, fl(Rgb(214, 96, 64)), a);
            ellipse(fb, x - 4.0, y - 14.0, 9.0, 4.0, fl(Rgb(240, 150, 110)), a * 0.7);
            for s in [-1.0f32, 1.0] {
                line(fb, (x + s * 13.0, y - 14.0), (x + s * 21.0, y - 24.0 + sc * s), 2.4, ink);
                ellipse(fb, x + s * 23.0, y - 26.0 + sc * s, 7.5, 6.0, ink, a);
                ellipse(fb, x + s * 23.0, y - 26.0 + sc * s, 6.7, 5.2, fl(Rgb(228, 110, 74)), a);
                rect_f(fb, x + s * 23.0 - 1.0, y - 27.0 + sc * s, 2.0, 5.0, ink);
                line(fb, (x + s * 6.0, y - 19.0), (x + s * 6.0, y - 24.0), 1.5, ink);
                disc(fb, x + s * 6.0, y - 25.0, 2.4, Rgb(250, 250, 250));
                disc(fb, x + s * 6.0, y - 25.0, 1.2, ink);
            }
        }
        Foe::Tidewyrm => {
            // a serpent rising from the water in an arc, head turned to the party
            let sway = (t * 1.3).sin() * 5.0;
            ellipse(fb, x + 20.0, y + 4.0, 80.0, 8.0, Rgb(255, 255, 255), 0.18 * a);
            let n = 22;
            let pts: Vec<(f32, f32, f32)> = (0..n)
                .map(|i| {
                    let k = i as f32 / (n - 1) as f32;
                    let ang = k * 3.0 - 0.2;
                    (x + 70.0 - ang.sin() * 80.0 - k * 20.0 + (k * 9.0 + t * 2.0).sin() * 3.0, y - ang.cos().abs() * 10.0 - k.powf(0.7) * 112.0 + sway * k, 16.0 - k * 9.0)
                })
                .collect();
            for (i, &(px, py, r)) in pts.iter().enumerate().rev() {
                disc(fb, px, py, r + 1.6, ink);
                let _ = i;
            }
            for (i, &(px, py, r)) in pts.iter().enumerate().rev() {
                let k = i as f32 / n as f32;
                disc(fb, px, py, r, fl(Rgb(48, 120, 150).lerp(Rgb(24, 70, 110), k)));
                ellipse(fb, px - r * 0.3, py - r * 0.35, r * 0.55, r * 0.4, fl(Rgb(96, 190, 200)), a * 0.55);
                if i % 3 == 0 && i > 1 {
                    line(fb, (px, py - r), (px - 5.0, py - r - 9.0), 2.4, fl(Rgb(200, 90, 100)));
                }
            }
            let (hx, hy, _) = pts[n - 1];
            // head
            ellipse(fb, hx - 8.0, hy - 2.0, 16.0, 11.0, ink, a);
            ellipse(fb, hx - 8.0, hy - 2.0, 15.0, 10.0, fl(Rgb(58, 138, 164)), a);
            ellipse(fb, hx - 18.0, hy + 3.0, 9.0, 5.0, fl(Rgb(46, 110, 136)), a);
            disc(fb, hx - 6.0, hy - 6.0, 3.6, fl(Rgb(255, 230, 90)));
            disc(fb, hx - 6.5, hy - 6.0, 1.4, ink);
            line(fb, (hx + 2.0, hy - 10.0), (hx + 14.0, hy - 22.0), 3.0, fl(Rgb(236, 220, 190)));
            line(fb, (hx - 20.0, hy + 4.0), (hx - 26.0, hy + 7.0), 1.6, fl(Rgb(255, 255, 255)));
        }
    }
}

/// Approximate size of a monster sprite `(half width, height)` for placing cursors and numbers.
pub fn foe_size(f: Foe) -> (f32, f32) {
    match f {
        Foe::DockRat => (20.0, 24.0),
        Foe::BogSlime => (19.0, 26.0),
        Foe::Wisp => (13.0, 50.0),
        Foe::Crab => (26.0, 34.0),
        Foe::Tidewyrm => (60.0, 150.0),
    }
}
