//! Painting the world: the field (ground, buildings, props, people) and the battle stage.
use crate::art::*;
use crate::battle::*;
use crate::data::Spell;
use crate::map::*;
use crate::paint::*;
use crate::{TILE, VIEW_H, VIEW_W};
use cstlo::{color::Rgb, render::Framebuffer};

/// Somebody standing on the field.
#[derive(Clone, Copy)]
pub struct Ent {
    /// Feet, in map pixels.
    pub x: f32,
    pub y: f32,
    pub look: Look,
    pub face: Face,
    pub pose: Pose,
}

fn ground_colour(m: &Map, wx: i32, wy: i32, t: f32) -> Rgb {
    let (tx, ty) = (wx.div_euclid(TILE), wy.div_euclid(TILE));
    let g = m.ground_at(tx, ty);
    let low = 0.9 + 0.2 * noise(wx as f32 / 48.0, wy as f32 / 48.0, 3);
    match g {
        Ground::Cobble => {
            let row = wy.div_euclid(7);
            let off = (row & 1) * 5;
            let (col, lx) = ((wx + off).div_euclid(10), (wx + off).rem_euclid(10));
            let ly = wy.rem_euclid(7);
            if lx == 0 || ly == 0 {
                return Rgb(104, 88, 76).scale(low);
            }
            let v = hash(col, row, 5);
            let base = Rgb(196, 170, 136).lerp(Rgb(170, 150, 128), v).lerp(Rgb(206, 156, 120), hash(col, row, 9) * 0.35);
            let edge = if lx == 1 || ly == 1 { 1.1 } else if lx == 9 || ly == 6 { 0.86 } else { 1.0 };
            base.scale(edge * low * (0.96 + 0.08 * hash(wx, wy, 1)))
        }
        Ground::Sand => {
            let r = (((wx as f32 * 0.21 + wy as f32 * 0.37).sin()) * 0.5 + 0.5) * 0.06;
            let sp = if hash(wx, wy, 4) < 0.05 { 0.88 } else { 1.0 };
            Rgb(222, 198, 146).scale((0.94 + r) * low * sp)
        }
        Ground::Grass => {
            let n = noise(wx as f32 / 7.0, wy as f32 / 5.0, 8);
            let base = Rgb(86, 132, 64).lerp(Rgb(120, 168, 76), n);
            let tuft = if hash(wx / 2, wy / 2, 6) < 0.07 { 1.18 } else { 1.0 };
            let blade = if hash(wx, wy, 11) < 0.02 { Rgb(220, 230, 120) } else { base };
            blade.scale(low * tuft)
        }
        Ground::Plank => {
            let row = wy.rem_euclid(6);
            let col = (wx + (wy.div_euclid(6) & 1) * 9).rem_euclid(18);
            if row == 0 || col == 0 {
                return Rgb(70, 48, 36);
            }
            let g = hash(wy.div_euclid(6), (wx + (wy.div_euclid(6) & 1) * 9).div_euclid(18), 2);
            Rgb(166, 122, 78).lerp(Rgb(132, 94, 62), g).scale(0.95 + 0.1 * hash(wx, wy, 7))
        }
        Ground::Water => {
            let k = wy as f32 / 40.0;
            let base = Rgb(58, 132, 170).lerp(Rgb(40, 100, 146), (k.sin() * 0.5 + 0.5) * 0.5);
            let r = ((wx as f32 * 0.22 + t * 1.6 + (wy as f32 * 0.17 + t).sin() * 2.2).sin() * (wy as f32 * 0.31).cos()) as f32;
            let mut c = base;
            if r > 0.86 {
                c = c.lerp(Rgb(220, 240, 250), 0.55);
            } else if r > 0.7 {
                c = c.lerp(Rgb(150, 200, 224), 0.3);
            }
            // foam along the shore
            let (lx, ly) = (wx.rem_euclid(TILE), wy.rem_euclid(TILE));
            let near = |dx: i32, dy: i32| m.ground_at(tx + dx, ty + dy) != Ground::Water;
            let d = (near(0, 1) as i32 * (TILE - 1 - ly).max(0)).min(99).min(if near(0, 1) { TILE } else { 99 });
            let _ = d;
            let edge = (near(0, 1) && ly >= TILE - 2) || (near(0, -1) && ly < 2) || (near(1, 0) && lx >= TILE - 2) || (near(-1, 0) && lx < 2);
            if edge && ((wx as f32 * 0.5 + t * 3.0).sin() > -0.3) {
                c = c.lerp(Rgb(240, 250, 255), 0.7);
            }
            c
        }
    }
}

fn shadow(fb: &mut Framebuffer, x: i32, y: i32, w: i32, h: i32, a: f32) {
    rect_a(fb, x, y, w, h, Rgb(40, 30, 70), a);
}

pub fn building(fb: &mut Framebuffer, b: &Building, sx: i32, sy: i32, door: Option<i32>, t: f32) {
    let (w, h) = (b.w * TILE, b.h * TILE);
    let wall_h = 2 * TILE;
    let roof_h = h - wall_h;
    let (roof, trim) = match b.style {
        Style::Shop => (Rgb(58, 132, 134), Rgb(238, 206, 110)),
        Style::Inn => (Rgb(190, 88, 62), Rgb(250, 232, 190)),
        Style::Hall => (Rgb(86, 98, 156), Rgb(226, 190, 92)),
        Style::House => (Rgb(176, 112, 74), Rgb(226, 214, 190)),
    };
    // shadow cast down and to the right
    shadow(fb, sx + w, sy + 6, 9, h - 2, 0.30);
    shadow(fb, sx + 4, sy + h, w + 6, 7, 0.28);
    // wall
    let wy = sy + roof_h;
    let plaster = Rgb(232, 216, 188);
    for y in 0..wall_h {
        for x in 0..w {
            let n = hash(x / 3, y / 3, 21);
            let mut c = plaster.scale(0.94 + n * 0.08 - y as f32 * 0.0018);
            if y > wall_h - 7 {
                c = Rgb(150, 138, 124).scale(0.9 + n * 0.15);
            }
            if x < 2 {
                c = c.scale(1.06);
            }
            px(fb, sx + x, wy + y, c);
        }
    }
    // windows
    let door_x = door.map(|d| d * TILE).unwrap_or(-99);
    let n = (w / 26).max(1);
    for i in 0..n {
        let cx = (i as f32 + 0.5) * w as f32 / n as f32;
        if (cx - (door_x as f32 + 8.0)).abs() < 16.0 {
            continue;
        }
        let (wx0, wy0) = (sx + cx as i32 - 5, wy + 8);
        rect(fb, wx0 - 1, wy0 - 1, 12, 15, Rgb(86, 62, 52));
        for yy in 0..13 {
            for xx in 0..10 {
                let glow = (0.5 + 0.5 * ((t * 1.3 + i as f32).sin())) * 0.2;
                let c = Rgb(124, 178, 214).lerp(Rgb(255, 224, 140), 0.25 + glow).scale(1.0 - yy as f32 * 0.012);
                px(fb, wx0 + xx, wy0 + yy, c);
            }
        }
        rect(fb, wx0 + 4, wy0, 1, 13, Rgb(86, 62, 52));
        rect(fb, wx0, wy0 + 6, 10, 1, Rgb(86, 62, 52));
        ellipse(fb, wx0 as f32 + 5.0, wy0 as f32 + 0.5, 5.5, 3.0, Rgb(86, 62, 52), 1.0);
        rect(fb, wx0 - 2, wy0 + 13, 14, 2, Rgb(150, 120, 96));
    }
    // roof: shingle rows with an eave overhang
    let (rx, rw) = (sx - 4, w + 8);
    for y in 0..roof_h + 4 {
        let row = y / 6;
        let off = (row & 1) * 4;
        for x in 0..rw {
            let col = (x + off) / 8;
            let (lx, ly) = ((x + off) % 8, y % 6);
            let v = hash(col, row, 31 + b.x as u32);
            let mut c = roof.scale(0.84 + v * 0.3 - (y as f32 / roof_h.max(1) as f32) * 0.05);
            if ly == 5 || lx == 0 {
                c = c.scale(0.7);
            } else if ly == 0 {
                c = c.scale(1.12);
            }
            // light from the left
            c = c.scale(1.12 - 0.22 * (x as f32 / rw as f32));
            px(fb, rx + x, sy + y, c);
        }
    }
    // gutter and the shade the eave throws on the wall
    rect(fb, rx, sy + roof_h + 2, rw, 2, trim.scale(0.85));
    rect_a(fb, sx, sy + roof_h + 4, w, 6, Rgb(40, 30, 60), 0.35);
    // ridge
    rect(fb, rx, sy, rw, 3, trim);
    rect_a(fb, rx, sy + 3, rw, 1, Rgb(0, 0, 0), 0.3);
    // door
    if let Some(d) = door {
        let dx = sx + d * TILE;
        rect(fb, dx - 1, wy + wall_h - 26, 18, 26, Rgb(70, 46, 36));
        vgrad(fb, dx + 1, wy + wall_h - 24, 14, 24, Rgb(150, 98, 60), Rgb(112, 70, 44));
        ellipse(fb, dx as f32 + 8.0, wy as f32 + wall_h as f32 - 24.0, 7.0, 4.0, Rgb(70, 46, 36), 1.0);
        rect(fb, dx + 8, wy + wall_h - 22, 1, 22, Rgb(70, 46, 36));
        rect(fb, dx + 11, wy + wall_h - 12, 2, 2, trim);
        // awning
        for i in 0..20 {
            let c = if (i / 4) % 2 == 0 { roof } else { trim };
            rect(fb, dx - 2 + i, wy + wall_h - 34 + (i % 4 == 3) as i32 * 0, 1, 7 - (10 - (i - 10).abs()) / 5, c);
        }
        rect(fb, dx - 2, wy + wall_h - 34, 20, 7, roof.scale(0.9));
        for i in 0..5 {
            rect(fb, dx - 2 + i * 4, wy + wall_h - 34, 2, 7, trim);
        }
        // sign icon
        let (sx0, sy0) = (dx + 8, wy + wall_h - 44);
        rect(fb, sx0 - 7, sy0 - 5, 14, 10, Rgb(96, 66, 46));
        rect(fb, sx0 - 6, sy0 - 4, 12, 8, Rgb(236, 214, 160));
        match b.style {
            Style::Shop => {
                ellipse(fb, sx0 as f32, sy0 as f32 + 1.0, 3.0, 3.0, Rgb(210, 60, 80), 1.0);
                rect(fb, sx0 - 1, sy0 - 4, 2, 3, Rgb(120, 90, 60));
            }
            Style::Inn => {
                rect(fb, sx0 - 5, sy0, 10, 2, Rgb(80, 90, 160));
                rect(fb, sx0 - 5, sy0 - 2, 4, 2, Rgb(250, 250, 250));
            }
            _ => {
                disc(fb, sx0 as f32, sy0 as f32, 2.5, Rgb(214, 168, 48));
            }
        }
    }
    // dormer and chimney
    let cxm = sx + w / 2;
    if roof_h >= 48 {
        rect(fb, cxm - 9, sy + 14, 18, 16, Rgb(232, 216, 188));
        rect(fb, cxm - 5, sy + 17, 10, 11, Rgb(86, 62, 52));
        rect(fb, cxm - 4, sy + 18, 8, 9, Rgb(246, 214, 130));
        for i in 0..11 {
            rect(fb, cxm - 11 + i * 2, sy + 12 + (i - 5).abs() / 2, 2, 4, roof.scale(0.8));
        }
    }
    rect(fb, sx + w - 18, sy - 8, 8, 14, Rgb(140, 100, 84));
    rect(fb, sx + w - 19, sy - 10, 10, 3, Rgb(100, 72, 60));
    // smoke
    for i in 0..4 {
        let k = (t * 0.6 + i as f32 * 0.25).fract();
        ellipse(fb, (sx + w - 14) as f32 + (k * 6.0).sin() * 3.0 + k * 8.0, sy as f32 - 12.0 - k * 22.0, 2.0 + k * 4.0, 2.0 + k * 3.0, Rgb(236, 236, 244), 0.4 * (1.0 - k));
    }
}

pub fn prop(fb: &mut Framebuffer, p: &Prop, sx: i32, sy: i32, t: f32) {
    let (fx, fy) = (sx as f32, sy as f32);
    match p.kind {
        PropKind::Tree => {
            let sway = (t * 1.2 + p.x as f32).sin() * 1.2;
            ellipse(fb, fx + 8.0, fy + 14.0, 11.0, 3.5, Rgb(0, 0, 0), 0.25);
            rect(fb, sx + 6, sy - 6, 4, 18, Rgb(92, 62, 44));
            for (dx, dy, r, c) in [(0.0, -14.0, 12.0, Rgb(54, 110, 60)), (-6.0, -8.0, 9.0, Rgb(62, 124, 66)), (7.0, -9.0, 9.5, Rgb(70, 134, 70)), (1.0, -18.0, 9.0, Rgb(84, 150, 78))] {
                disc(fb, fx + 8.0 + dx + sway * 0.5, fy + dy, r, c);
            }
            for (dx, dy) in [(-3.0, -20.0), (4.0, -14.0), (-8.0, -10.0)] {
                disc(fb, fx + 8.0 + dx + sway * 0.5, fy + dy, 3.5, Rgb(130, 190, 96));
            }
        }
        PropKind::Barrel => {
            ellipse(fb, fx + 8.0, fy + 14.0, 8.0, 2.5, Rgb(0, 0, 0), 0.25);
            rect(fb, sx + 3, sy + 1, 10, 13, Rgb(118, 78, 48));
            rect(fb, sx + 3, sy + 1, 3, 13, Rgb(146, 100, 62));
            rect(fb, sx + 3, sy + 4, 10, 1, Rgb(60, 50, 56));
            rect(fb, sx + 3, sy + 10, 10, 1, Rgb(60, 50, 56));
            ellipse(fb, fx + 8.0, fy + 1.5, 5.0, 2.0, Rgb(170, 124, 82), 1.0);
        }
        PropKind::Crate => {
            ellipse(fb, fx + 8.0, fy + 14.0, 9.0, 2.5, Rgb(0, 0, 0), 0.25);
            rect(fb, sx + 2, sy + 2, 12, 12, Rgb(86, 58, 40));
            rect(fb, sx + 3, sy + 3, 10, 10, Rgb(164, 120, 76));
            line(fb, ((sx + 3) as f32, (sy + 3) as f32), ((sx + 12) as f32, (sy + 12) as f32), 1.0, Rgb(110, 76, 50));
            rect(fb, sx + 3, sy + 3, 10, 1, Rgb(190, 146, 98));
        }
        PropKind::Lamp => {
            ellipse(fb, fx + 8.0, fy + 14.5, 6.0, 2.0, Rgb(0, 0, 0), 0.25);
            rect(fb, sx + 7, sy - 14, 2, 28, Rgb(44, 44, 56));
            rect(fb, sx + 5, sy + 11, 6, 3, Rgb(44, 44, 56));
            rect(fb, sx + 4, sy - 22, 8, 8, Rgb(44, 44, 56));
            let fl = 0.85 + 0.15 * (t * 7.0 + p.x as f32).sin();
            rect(fb, sx + 5, sy - 21, 6, 6, Rgb(255, 214, 120));
            for (r, a) in [(26.0, 0.07), (17.0, 0.1), (10.0, 0.16)] {
                ellipse(fb, fx + 8.0, fy - 18.0, r * fl, r * fl, Rgb(255, 200, 110), a);
            }
        }
        PropKind::Flowers => {
            for i in 0..7 {
                let (dx, dy) = (hash(p.x, p.y, i) * 14.0, hash(p.y, p.x, i + 9) * 12.0 + 2.0);
                let c = [Rgb(240, 90, 120), Rgb(250, 220, 90), Rgb(250, 250, 250), Rgb(160, 120, 240)][(i % 4) as usize];
                rect(fb, sx + dx as i32, sy + dy as i32 + 2, 1, 3, Rgb(70, 120, 60));
                disc(fb, fx + dx, fy + dy + 1.0, 1.6, c);
            }
        }
        PropKind::Rock => {
            ellipse(fb, fx + 8.0, fy + 13.0, 10.0, 3.0, Rgb(0, 0, 0), 0.25);
            ellipse(fb, fx + 8.0, fy + 8.0, 9.0, 7.0, Rgb(72, 72, 84), 1.0);
            ellipse(fb, fx + 8.0, fy + 7.0, 8.0, 6.0, Rgb(136, 136, 148), 1.0);
            ellipse(fb, fx + 5.0, fy + 5.0, 4.0, 2.5, Rgb(186, 186, 196), 1.0);
        }
        PropKind::Boat => {
            let bob = (t * 1.5 + p.x as f32).sin() * 1.2;
            let (bx, by) = (fx, fy + 10.0 + bob);
            ellipse(fb, bx + 32.0, by + 14.0, 36.0, 4.0, Rgb(255, 255, 255), 0.18);
            rect(fb, sx + 31, sy - 28 + bob as i32, 2, 36, Rgb(90, 64, 50));
            for i in 0..22 {
                rect(fb, sx + 33 + i / 2, sy - 26 + bob as i32 + i, 24 - i, 1, Rgb(240, 232, 214));
            }
            ellipse(fb, bx + 32.0, by + 6.0, 31.0, 7.0, Rgb(60, 40, 36), 1.0);
            ellipse(fb, bx + 32.0, by + 4.5, 30.0, 6.0, Rgb(150, 94, 62), 1.0);
            rect(fb, sx + 6, sy + 10 + bob as i32, 52, 2, Rgb(230, 190, 100));
        }
        PropKind::Fountain => {
            ellipse(fb, fx + 17.0, fy + 28.0, 19.0, 6.0, Rgb(0, 0, 0), 0.25);
            ellipse(fb, fx + 16.0, fy + 22.0, 17.0, 9.0, Rgb(104, 100, 112), 1.0);
            ellipse(fb, fx + 16.0, fy + 20.0, 16.0, 8.0, Rgb(178, 176, 186), 1.0);
            ellipse(fb, fx + 16.0, fy + 20.0, 13.5, 6.4, Rgb(64, 150, 190), 1.0);
            for k in 0..3 {
                let ph = (t * 1.2 + k as f32 * 0.33).fract();
                ellipse(fb, fx + 16.0, fy + 20.0, 4.0 + ph * 9.0, 2.0 + ph * 4.0, Rgb(210, 236, 250), 0.35 * (1.0 - ph));
            }
            rect(fb, sx + 14, sy + 4, 5, 17, Rgb(150, 148, 160));
            ellipse(fb, fx + 16.5, fy + 5.0, 6.0, 2.6, Rgb(190, 188, 198), 1.0);
            for i in 0..14 {
                let k = i as f32 / 13.0;
                let a = (t * 6.0 + i as f32).sin() * 0.7;
                disc(fb, fx + 16.5 + a + (k - 0.5) * 12.0 * k, fy + 4.0 - (1.0 - (k * 2.0 - 1.0).powi(2)) * 8.0 + k * 10.0, 1.3, Rgb(220, 242, 252));
            }
        }
        PropKind::Booth => {
            // a round ticket kiosk with a striped awning
            ellipse(fb, fx + 40.0, fy + 46.0, 42.0, 5.0, Rgb(0, 0, 0), 0.25);
            rect(fb, sx + 6, sy + 22, 68, 24, Rgb(84, 56, 44));
            for x in 0..64 {
                let c = Rgb(170, 118, 76).scale(0.9 + 0.1 * hash(x / 4, 1, 3) + if x < 3 { 0.12 } else { 0.0 });
                rect(fb, sx + 8 + x, sy + 24, 1, 20, c);
            }
            rect(fb, sx + 8, sy + 36, 64, 2, Rgb(106, 70, 50));
            // counter and window
            rect(fb, sx + 18, sy + 14, 44, 20, Rgb(60, 44, 40));
            rect(fb, sx + 20, sy + 16, 40, 16, Rgb(250, 226, 160));
            rect(fb, sx + 14, sy + 31, 52, 4, Rgb(200, 150, 100));
            // awning
            for i in 0..80 {
                let k = (i as f32 - 40.0) / 40.0;
                let top = sy as f32 - 2.0 + k.abs().powf(1.6) * 6.0 + 10.0 * (1.0 - (1.0 - k * k).sqrt());
                let c = if (i / 8) % 2 == 0 { Rgb(214, 70, 70) } else { Rgb(248, 236, 214) };
                let bot = sy as f32 + 14.0 + (i % 8 > 3) as i32 as f32 * 1.0;
                rect(fb, sx + i, top as i32 + 6, 1, (bot - top - 6.0).max(1.0) as i32, c.scale(1.0 - (i % 8) as f32 * 0.012));
            }
            rect_a(fb, sx, sy + 14, 80, 5, Rgb(40, 30, 60), 0.3);
            rect(fb, sx + 39, sy - 14, 2, 12, Rgb(90, 64, 50));
            for i in 0..8 {
                rect(fb, sx + 41, sy - 14 + i / 2, 10 - i, 1, Rgb(240, 200, 60));
            }
            // ticket sign
            rect(fb, sx + 26, sy + 2, 28, 10, Rgb(70, 50, 44));
            rect(fb, sx + 27, sy + 3, 26, 8, Rgb(250, 214, 100));
            for i in 0..4 {
                rect(fb, sx + 29 + i * 6, sy + 5, 4, 4, Rgb(160, 100, 30));
            }
            rect(fb, sx + 40, sy + 3, 1, 8, Rgb(70, 50, 44));
        }
    }
}

/// Draws the ground for the screen, with its soft light.
fn ground(fb: &mut Framebuffer, m: &Map, cam: (i32, i32), t: f32) {
    for sy in 0..VIEW_H as i32 {
        for sx in 0..VIEW_W as i32 {
            let c = ground_colour(m, sx + cam.0, sy + cam.1, t);
            fb.set(sx as usize, sy as usize, c);
        }
    }
}

/// The whole field picture.
pub fn field(fb: &mut Framebuffer, m: &Map, cam: (i32, i32), t: f32, ents: &[Ent], extra: &[(f32, Box<dyn Fn(&mut Framebuffer, i32, i32)>)]) {
    ground(fb, m, cam, t);
    // everything that stands up is painted back to front
    enum D<'a> {
        B(&'a Building),
        P(&'a Prop),
        E(&'a Ent),
        X(usize),
    }
    let mut list: Vec<(f32, D)> = vec![];
    for b in &m.buildings {
        list.push((((b.y + b.h) * TILE) as f32, D::B(b)));
    }
    for p in &m.props {
        let (_, h) = p.kind.size();
        list.push((((p.y + h) * TILE) as f32, D::P(p)));
    }
    for e in ents {
        list.push((e.y, D::E(e)));
    }
    for (i, e) in extra.iter().enumerate() {
        list.push((e.0, D::X(i)));
    }
    // flowers lie on the ground, so they go first
    list.sort_by(|a, b| {
        let fa = matches!(a.1, D::P(p) if p.kind == PropKind::Flowers);
        let fb_ = matches!(b.1, D::P(p) if p.kind == PropKind::Flowers);
        fb_.cmp(&fa).then(a.0.partial_cmp(&b.0).unwrap())
    });
    for (_, d) in list {
        match d {
            D::B(b) => {
                let door = m.doors.iter().find(|d| d.y == b.y + b.h - 1 && d.x >= b.x && d.x < b.x + b.w).map(|d| d.x - b.x);
                building(fb, b, b.x * TILE - cam.0, b.y * TILE - cam.1, door, t);
            }
            D::P(p) => prop(fb, p, p.x * TILE - cam.0, p.y * TILE - cam.1, t),
            D::E(e) => person(fb, e.x - cam.0 as f32, e.y - cam.1 as f32, &e.look, e.face, &e.pose, 1.0),
            D::X(i) => (extra[i].1)(fb, cam.0, cam.1),
        }
    }
    // warm afternoon light from the top left, cool corners
    for y in 0..fb.height() {
        for x in 0..fb.width() {
            let k = 1.0 - (x as f32 / VIEW_W as f32 * 0.5 + y as f32 / VIEW_H as f32 * 0.5);
            let c = fb.get(x, y);
            fb.set(x, y, c.lerp(Rgb(255, 214, 150), (k * 0.10).max(0.0)));
        }
    }
    vignette(fb, 0.5);
}

// ---- battle -------------------------------------------------------------------------------

pub fn hero_pos(i: usize) -> (f32, f32) {
    (352.0 + i as f32 * 20.0, 112.0 + i as f32 * 30.0)
}

pub fn foe_pos(i: usize, n: usize, boss: bool) -> (f32, f32) {
    if boss {
        return (110.0, 160.0);
    }
    let (col, row) = (i % 2, i / 2);
    let _ = n;
    (84.0 + col as f32 * 92.0 + row as f32 * 12.0, 122.0 + row as f32 * 46.0 + col as f32 * 14.0)
}

fn stage(fb: &mut Framebuffer, boss: bool, t: f32) {
    let (w, h) = (VIEW_W as i32, VIEW_H as i32);
    let hor = 118;
    if boss {
        vgrad(fb, 0, 0, w, hor, Rgb(40, 34, 84), Rgb(214, 120, 120));
    } else {
        vgrad(fb, 0, 0, w, hor, Rgb(96, 158, 214), Rgb(252, 220, 170));
    }
    // sun
    let (sx, sy) = (330.0, hor as f32 - 14.0);
    for (r, a) in [(60.0, 0.12), (40.0, 0.16), (22.0, 0.5)] {
        ellipse(fb, sx, sy, r, r, if boss { Rgb(255, 150, 130) } else { Rgb(255, 240, 190) }, a);
    }
    // clouds
    for i in 0..9 {
        let x = ((i as f32 * 61.0 + t * 3.0) % (w as f32 + 80.0)) - 40.0;
        let y = 18.0 + (i % 4) as f32 * 20.0;
        for k in 0..4 {
            ellipse(fb, x + k as f32 * 12.0, y - (k % 2) as f32 * 3.0, 16.0, 6.0, if boss { Rgb(120, 90, 130) } else { Rgb(255, 246, 240) }, 0.55);
        }
    }
    // far islands
    for (x, r) in [(60.0, 40.0), (130.0, 26.0), (420.0, 34.0)] {
        ellipse(fb, x, hor as f32 + 2.0, r, r * 0.35, if boss { Rgb(40, 40, 76) } else { Rgb(120, 140, 170) }, 1.0);
    }
    // sea
    vgrad(fb, 0, hor, w, 26, if boss { Rgb(60, 70, 120) } else { Rgb(70, 140, 190) }, if boss { Rgb(30, 44, 90) } else { Rgb(46, 110, 160) });
    for y in 0..26 {
        for x in 0..w {
            let r = ((x as f32 * 0.08 + t * 1.5 + y as f32 * 0.6).sin() * (y as f32 * 0.5).cos()) as f32;
            if r > 0.9 {
                blend(fb, x, hor + y, Rgb(255, 255, 255), 0.35);
            }
        }
    }
    // the beach or the cove's black rock
    let (a, b) = if boss { (Rgb(70, 64, 86), Rgb(30, 28, 48)) } else { (Rgb(226, 204, 150), Rgb(184, 160, 112)) };
    vgrad(fb, 0, hor + 26, w, h - hor - 26, a, b);
    for y in (hor + 26)..h {
        let k = (y - hor - 26) as f32;
        let off = (k * k * 0.02) as i32;
        for x in 0..w {
            if hash(x + off, y, 4) < 0.03 {
                blend(fb, x, y, Rgb(0, 0, 0), 0.12);
            }
        }
        if (y - hor) % 13 == 0 {
            rect_a(fb, 0, y, w, 1, Rgb(255, 255, 255), 0.13);
        }
    }
    // foam line
    for x in 0..w {
        let y = hor + 26 + ((x as f32 * 0.07 + t * 1.2).sin() * 2.0) as i32;
        rect_a(fb, x, y, 1, 2, Rgb(255, 255, 255), 0.6);
    }
}

pub fn battle(fb: &mut Framebuffer, b: &Battle, party: &Party, t: f32) {
    stage(fb, b.boss, t);
    let n = b.foes.len();
    // draw back to front
    let mut order: Vec<(f32, bool, usize)> = vec![];
    for i in 0..n {
        order.push((foe_pos(i, n, b.boss).1, false, i));
    }
    for i in 0..b.heroes.len() {
        order.push((hero_pos(i).1, true, i));
    }
    order.sort_by(|a, c| a.0.partial_cmp(&c.0).unwrap());
    let anim = b.anim.as_ref();
    for (_, hero, i) in order {
        if hero {
            let h = &b.heroes[i];
            let (x, y) = hero_pos(i);
            let mut pose = Pose { ko: !h.alive(), flash: h.flash * 2.0, guard: h.defending, ..Default::default() };
            if h.alive() && b.outcome.is_none() && h.atb >= 1.0 {
                pose.cheer = 0.0;
            }
            if let Some(a) = anim {
                if a.actor == (true, i) {
                    let k = (a.t / a.dur).clamp(0.0, 1.0);
                    match a.action {
                        Action::Attack | Action::Skill => pose.lunge = -(k * std::f32::consts::PI).sin(),
                        Action::Cast(_) | Action::Use(_) => pose.cheer = (k * std::f32::consts::PI).sin(),
                        _ => {}
                    }
                }
            }
            if matches!(b.outcome, Some(Outcome::Victory { .. })) && h.alive() {
                pose.cheer = 0.5 + 0.5 * (t * 8.0 + i as f32).sin().abs();
            }
            let mut look = HERO_LOOKS[h.hero.unwrap_or(0)];
            let _ = &mut look;
            person(fb, x, y, &look, Face::Left, &pose, 1.8);
        } else {
            let f = &b.foes[i];
            let (mut x, y) = foe_pos(i, n, b.boss);
            if let Some(a) = anim {
                if a.actor == (false, i) {
                    let k = (a.t / a.dur).clamp(0.0, 1.0);
                    x += (k * std::f32::consts::PI).sin() * 22.0;
                }
            }
            let sc = if b.boss { 1.0 } else { 1.5 };
            // the foe art is drawn at its own size and scaled by drawing on a temporary buffer for small ones
            if sc == 1.0 {
                foe_draw(fb, f, x, y, t);
            } else {
                scaled_foe(fb, f, x, y, t, sc);
            }
        }
    }
    // spell effects on their targets
    if let Some(a) = anim {
        let k = (a.t / a.dur).clamp(0.0, 1.0);
        for &tg in &a.targets {
            let (x, y) = who_pos(b, tg);
            let mid = y - 16.0;
            match a.action {
                Action::Cast(Spell::Fire) | Action::Flare => {
                    for i in 0..10 {
                        let r = (k * 3.0 + i as f32 * 0.1).fract();
                        ellipse(fb, x + (i as f32 * 2.3).sin() * 14.0, mid - r * 26.0, 6.0 * (1.0 - r) + 1.0, 8.0 * (1.0 - r) + 1.0, Rgb(255, 120 + i as u8 * 12, 40), 0.7 * k.min(1.0 - k + 0.4));
                    }
                }
                Action::Cast(Spell::Frost) | Action::FrostBreath => {
                    for i in 0..9 {
                        let ang = i as f32 * 0.7 + k * 3.0;
                        let r = 22.0 * k;
                        line(fb, (x, mid), (x + ang.cos() * r, mid + ang.sin() * r * 0.7), 1.6, Rgb(200, 240, 255));
                        disc(fb, x + ang.cos() * r, mid + ang.sin() * r * 0.7, 2.0, Rgb(240, 252, 255));
                    }
                }
                Action::Cast(Spell::Bolt) => {
                    let mut px_ = x + (k * 40.0).sin() * 4.0;
                    for s in 0..6 {
                        let ny = mid - 70.0 + s as f32 * 15.0 + 8.0;
                        let nx = x + ((s * 37 + (k * 20.0) as i32) as f32 * 1.7).sin() * 9.0;
                        line(fb, (px_, mid - 70.0 + s as f32 * 15.0), (nx, ny), 2.6, Rgb(255, 250, 150));
                        px_ = nx;
                    }
                    rect_a(fb, 0, 0, VIEW_W as i32, 120, Rgb(255, 255, 220), 0.25 * (1.0 - k));
                }
                Action::Cast(Spell::Cure) => {
                    for i in 0..8 {
                        let r = (k * 2.0 + i as f32 * 0.125).fract();
                        let (sx, sy) = (x + (i as f32 * 1.9).sin() * 14.0, mid + 12.0 - r * 34.0);
                        rect(fb, sx as i32 - 1, sy as i32, 3, 1, Rgb(150, 255, 170));
                        rect(fb, sx as i32, sy as i32 - 1, 1, 3, Rgb(150, 255, 170));
                    }
                }
                Action::TidalWave => {
                    let wy = 150.0 + (k * 14.0).sin() * 3.0;
                    ellipse(fb, VIEW_W as f32 * (1.0 - k), wy, 120.0, 40.0 * (1.0 - (k - 0.5).abs()), Rgb(120, 200, 240), 0.6);
                }
                Action::Attack | Action::Bite | Action::Skill if k > 0.4 && k < 0.8 => {
                    let r = 6.0 + (k - 0.4) * 30.0;
                    for i in 0..4 {
                        let ang = i as f32 * 0.8 + 0.4;
                        line(fb, (x - ang.cos() * r, mid - ang.sin() * r), (x + ang.cos() * r, mid + ang.sin() * r), 1.6, Rgb(255, 255, 240));
                    }
                }
                _ => {}
            }
        }
    }
    let _ = party;
    vignette(fb, 0.35);
}

fn foe_draw(fb: &mut Framebuffer, f: &Battler, x: f32, y: f32, t: f32) {
    foe(fb, f.foe.unwrap(), x, y, t, f.flash, f.fade);
}

/// Small monsters are drawn bigger: paint them over black and over white to recover their transparency,
/// then scale that up (nearest neighbour) onto the stage.
fn scaled_foe(fb: &mut Framebuffer, f: &Battler, x: f32, y: f32, t: f32, sc: f32) {
    let (bw, bh) = (96usize, 72usize);
    let mut on_black = Framebuffer::new(bw, bh);
    let mut on_white = Framebuffer::new(bw, bh);
    on_white.fill(Rgb(255, 255, 255));
    for tmp in [&mut on_black, &mut on_white] {
        foe(tmp, f.foe.unwrap(), 48.0, 62.0, t, f.flash, f.fade);
    }
    let (ox, oy) = (x - 48.0 * sc, y - 62.0 * sc);
    for j in 0..(bh as f32 * sc) as i32 {
        for i in 0..(bw as f32 * sc) as i32 {
            let (sx, sy) = ((i as f32 / sc) as usize, (j as f32 / sc) as usize);
            let (k, w) = (on_black.get(sx, sy), on_white.get(sx, sy));
            let a = 1.0 - (w.0 as f32 - k.0 as f32).max(w.1 as f32 - k.1 as f32).max(w.2 as f32 - k.2 as f32) / 255.0;
            if a > 0.02 {
                let un = |v: u8| ((v as f32 / a).min(255.0)) as u8;
                blend(fb, ox as i32 + i, oy as i32 + j, Rgb(un(k.0), un(k.1), un(k.2)), a.min(1.0));
            }
        }
    }
}

/// Where a fighter stands on the battle stage (feet).
pub fn who_pos(b: &Battle, w: Who) -> (f32, f32) {
    if w.0 { hero_pos(w.1) } else { foe_pos(w.1, b.foes.len(), b.boss) }
}

/// Size (half width, height) for aiming cursors and numbers.
pub fn who_size(b: &Battle, w: Who) -> (f32, f32) {
    if w.0 {
        (12.0, 44.0)
    } else {
        let (hw, h) = foe_size(b.foes[w.1].foe.unwrap());
        if b.boss { (hw, h) } else { (hw * 1.5, h * 1.5) }
    }
}
