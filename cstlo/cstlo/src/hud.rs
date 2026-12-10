//! Draws the HUD (see `ui.rs` for how you declare one) into the framebuffer.
//!
//! Everything is pixels: panels, bars, icons, a minimap and text from the built-in font.
//! The HUD works at its own scale (1 or 2 "HUD pixels" per picture pixel, chosen from the
//! picture size) so it stays readable on both small and large terminals.

use crate::color::Rgb;
use crate::font::{draw_text, draw_text_shadowed, text_width, GLYPH_H};
use crate::game::Phase;
use crate::level::{KeyColor, Level};
use crate::math::Vec2;
use crate::render::Framebuffer;
use crate::sprite::{Sprite, SpriteKind, SpriteTexture};
use crate::ui::*;
use std::collections::HashMap;

/// An enemy the reticle is locked onto, in picture pixels.
#[derive(Clone, Copy, Debug)]
pub struct LockOn {
    /// (left, top, right, bottom) of the enemy's sprite.
    pub rect: (i32, i32, i32, i32),
    /// Remaining health, 0..1.
    pub health_frac: f32,
}

/// A snapshot of the game, handed to the HUD each frame.
pub struct HudData<'a> {
    pub health: i32,
    pub max_health: i32,
    pub keys: &'a [KeyColor],
    pub treasure: usize,
    pub treasure_total: usize,
    pub enemies: usize,
    pub level_index: usize,
    pub level_count: usize,
    pub level_name: &'a str,
    pub room: &'a str,
    pub title: &'a str,
    /// Current message and how many seconds it has left.
    pub message: Option<(&'a str, f64)>,
    pub selected: usize,
    pub selected_label: &'a str,
    pub phase: Phase,
    /// Screen tint (color, strength 0..1) after being hurt or picking something up.
    pub flash: Option<(Rgb, f32)>,
    pub vars: &'a HashMap<String, String>,
    pub show_map: bool,
    pub level: &'a Level,
    pub pos: Vec2,
    pub angle: f64,
    pub sprites: &'a [&'a Sprite],
    /// The enemy the reticle is hooked onto, if the equipped item tracks.
    pub lock: Option<LockOn>,
}

/// Fill in `{placeholders}` in a template string.
pub fn expand(template: &str, d: &HudData) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let Some(len) = rest[start..].find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let name = &rest[start + 1..start + len];
        out.push_str(&lookup(name, d));
        rest = &rest[start + len + 1..];
    }
    out.push_str(rest);
    out
}

fn lookup(name: &str, d: &HudData) -> String {
    match name {
        "health" => d.health.to_string(),
        "max_health" => d.max_health.to_string(),
        "treasure" => d.treasure.to_string(),
        "treasure_total" => d.treasure_total.to_string(),
        "enemies" => d.enemies.to_string(),
        "level" => (d.level_index + 1).to_string(),
        "levels" => d.level_count.to_string(),
        "level_name" => d.level_name.to_string(),
        "room" => d.room.to_string(),
        "title" => d.title.to_string(),
        "selected" => d.selected_label.to_string(),
        "keys" if d.keys.is_empty() => "none".into(),
        "keys" => d.keys.iter().map(|k| k.name()).collect::<Vec<_>>().join("+"),
        other => d.vars.get(other).cloned().unwrap_or_else(|| "?".into()),
    }
}

/// Holds the pre-baked icon pictures. Build once with the world's `Ui`.
pub struct Hud {
    icons: HashMap<SpriteKind, SpriteTexture>,
}

enum Item<'a> {
    Bar { label: &'a str, value: String, frac: f32, color: Rgb, width: usize },
    Stat(&'a Stat, String),
    Keys,
    Text(&'a Custom, Vec<String>),
    Minimap(&'a Minimap),
    Hotbar(&'a Hotbar, Vec<Option<String>>),
    Toast(String, f32),
}

impl Hud {
    pub fn new(ui: &Ui) -> Self {
        Hud::with_art(ui, &[])
    }

    /// Like `new`, with some icons drawn from pictures instead of the built-in art.
    pub fn with_art(ui: &Ui, art: &[(SpriteKind, crate::art::SpriteArt)]) -> Self {
        let mut kinds = vec![SpriteKind::GoldKey, SpriteKind::SilverKey];
        let mut add = |i: Option<Icon>| {
            if let Some(Icon::Sprite(k)) = i {
                kinds.push(k);
            }
        };
        for s in &ui.hotbar.slots {
            add(s.icon);
        }
        for s in &ui.stats {
            add(s.icon);
        }
        let icons = kinds
            .into_iter()
            .map(|k| match art.iter().find(|(a, _)| *a == k) {
                Some((_, pic)) => (k, SpriteTexture::from_art(pic, 0)),
                None => (k, k.bake()),
            })
            .collect();
        Hud { icons }
    }

    pub fn scale_for(ui: &Ui, fb: &Framebuffer) -> i32 {
        ui.scale.unwrap_or(if fb.height() >= 190 { 2 } else { 1 }) as i32
    }

    /// Draw the whole HUD over the finished 3D view.
    pub fn draw(&self, fb: &mut Framebuffer, ui: &Ui, d: &HudData) {
        let s = Self::scale_for(ui, fb);
        if ui.flash {
            screen_effects(fb, d);
        }
        if ui.crosshair.enabled && d.phase == Phase::Playing {
            let mut cross = ui.crosshair;
            if let Some(lock) = d.lock {
                cross.color = cross.lock_color;
                draw_lock_on(fb, &lock, cross.lock_color, s);
            }
            draw_crosshair(fb, &cross, s);
        }

        // Collect widgets in stacking order (nearest the screen edge first).
        let mut items: Vec<(Anchor, Item)> = Vec::new();
        let hb = &ui.health_bar;
        if hb.enabled {
            let frac = d.health as f32 / d.max_health.max(1) as f32;
            let color = hb.color.unwrap_or(if frac > 0.6 { ui.theme.good } else if frac > 0.3 { ui.theme.warn } else { ui.theme.bad });
            let value = if hb.show_value { d.health.to_string() } else { String::new() };
            items.push((hb.anchor, Item::Bar { label: &hb.label, value, frac, color, width: hb.width }));
        }
        for g in ui.gauges.iter().filter(|g| g.enabled) {
            let v = d.vars.get(&g.var).and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0);
            let value = if g.show_value { format!("{}", v.round() as i64) } else { String::new() };
            items.push((g.anchor, Item::Bar { label: &g.label, value, frac: (v / g.max) as f32, color: g.color, width: g.width }));
        }
        for st in ui.stats.iter().filter(|st| st.enabled) {
            items.push((st.anchor, Item::Stat(st, expand(&st.text, d))));
        }
        if ui.keys.enabled {
            items.push((ui.keys.anchor, Item::Keys));
        }
        for c in ui.custom.iter().filter(|c| c.enabled && !c.text.is_empty()) {
            let lines = expand(&c.text, d).split('\n').map(str::to_string).collect();
            items.push((c.anchor, Item::Text(c, lines)));
        }
        if ui.minimap.enabled && d.show_map {
            items.push((ui.minimap.anchor, Item::Minimap(&ui.minimap)));
        }
        if ui.hotbar.enabled && !ui.hotbar.slots.is_empty() {
            let counts = ui.hotbar.slots.iter().map(|sl| sl.count.as_ref().map(|t| expand(t, d))).collect();
            items.push((ui.hotbar.anchor, Item::Hotbar(&ui.hotbar, counts)));
        }
        if ui.toast.enabled {
            if let Some((msg, left)) = d.message {
                if d.phase == Phase::Playing || !ui.end_screens {
                    items.push((ui.toast.anchor, Item::Toast(msg.to_string(), (left / 0.5).clamp(0.0, 1.0) as f32)));
                }
            }
        }

        // Stack the widgets of each anchor so they never overlap.
        let (w, h) = (fb.width() as i32, fb.height() as i32);
        let (margin, gap) = (4 * s, 3 * s);
        let mut used = [0i32; Anchor::COUNT];
        for (anchor, item) in &items {
            let (iw, ih) = self.size(item, s);
            let used = &mut used[anchor.index()];
            let x = match anchor.column() {
                0 => margin,
                1 => (w - iw) / 2,
                _ => w - margin - iw,
            };
            let y = if anchor.is_bottom() {
                h - margin - ih - *used
            } else if anchor.is_middle() {
                (h - ih) / 2 + *used
            } else {
                margin + *used
            };
            *used += ih + gap;
            self.draw_item(fb, item, ui, d, x, y, s);
        }

        if ui.end_screens {
            end_screen(fb, ui, d, s);
        }
    }

    fn size(&self, item: &Item, s: i32) -> (i32, i32) {
        let ts = |t: &str| text_width(t, s as usize) as i32;
        match item {
            Item::Bar { width, .. } => ((*width as i32 + 6) * s, 21 * s),
            Item::Stat(st, text) => ((6 + if st.icon.is_some() { 12 } else { 0 }) * s + ts(text), 13 * s),
            Item::Keys => (31 * s, 17 * s),
            Item::Text(c, lines) => {
                let widest = lines.iter().map(|l| ts(l)).max().unwrap_or(0);
                let n = lines.len() as i32;
                (widest + if c.panel { 6 * s } else { 0 }, (n * 7 + (n - 1) * 2 + if c.panel { 6 } else { 0 }) * s)
            }
            Item::Minimap(m) => ((m.size as i32 + 4) * s, (m.size as i32 + 4) * s),
            Item::Hotbar(hb, _) => {
                let n = hb.slots.len() as i32;
                ((n * 20 + (n - 1) * 2 + 6) * s, 35 * s)
            }
            Item::Toast(text, _) => (ts(text) + 8 * s, 13 * s),
        }
    }

    fn draw_item(&self, fb: &mut Framebuffer, item: &Item, ui: &Ui, d: &HudData, x: i32, y: i32, s: i32) {
        let th = &ui.theme;
        let (w, h) = self.size(item, s);
        match item {
            Item::Bar { label, value, frac, color, width } => {
                panel(fb, th, x, y, w, h, s, 1.0);
                draw_text(fb, x + 3 * s, y + 3 * s, label, th.dim, s as usize);
                let vw = text_width(value, s as usize) as i32;
                draw_text(fb, x + w - 3 * s - vw, y + 3 * s, value, th.text, s as usize);
                bar(fb, x + 3 * s, y + 12 * s, *width as i32 * s, 6 * s, s, *frac, *color);
            }
            Item::Stat(st, text) => {
                panel(fb, th, x, y, w, h, s, 1.0);
                let mut tx = x + 3 * s;
                if let Some(icon) = st.icon {
                    self.draw_icon(fb, icon, tx, y + 2 * s, 9 * s, true);
                    tx += 12 * s;
                }
                draw_text(fb, tx, y + 3 * s, text, st.color.unwrap_or(th.text), s as usize);
            }
            Item::Keys => {
                panel(fb, th, x, y, w, h, s, 1.0);
                for (i, key) in [KeyColor::Gold, KeyColor::Silver].into_iter().enumerate() {
                    let held = d.keys.contains(&key);
                    self.draw_icon(fb, Icon::Sprite(key.sprite()), x + (3 + i as i32 * 14) * s, y + 3 * s, 11 * s, held);
                }
            }
            Item::Text(c, lines) => {
                if c.panel {
                    panel(fb, th, x, y, w, h, s, 1.0);
                }
                let off = if c.panel { 3 * s } else { 0 };
                for (i, line) in lines.iter().enumerate() {
                    let ly = y + off + i as i32 * 9 * s;
                    if c.panel {
                        draw_text(fb, x + off, ly, line, c.color, s as usize);
                    } else {
                        draw_text_shadowed(fb, x, ly, line, c.color, s as usize);
                    }
                }
            }
            Item::Minimap(m) => {
                panel(fb, th, x, y, w, h, s, 1.0);
                draw_minimap(fb, m, d, x + 2 * s, y + 2 * s, m.size as i32 * s, s);
            }
            Item::Hotbar(hb, counts) => {
                panel(fb, th, x, y, w, h, s, 1.0);
                for (i, slot) in hb.slots.iter().enumerate() {
                    let sx = x + (3 + i as i32 * 22) * s;
                    let sy = y + 3 * s;
                    let on = i == d.selected;
                    rect(fb, sx, sy, 20 * s, 20 * s, if on { Rgb(44, 40, 24) } else { Rgb(22, 22, 30) });
                    frame(fb, sx, sy, 20 * s, 20 * s, if on { 2 * s } else { s }, if on { th.accent } else { th.border });
                    match slot.icon {
                        Some(icon) => self.draw_icon(fb, icon, sx + 3 * s, sy + 4 * s, 14 * s, true),
                        None => {
                            let abbr: String = slot.label.chars().take(3).collect::<String>().to_uppercase();
                            let tw = text_width(&abbr, s as usize) as i32;
                            draw_text(fb, sx + (20 * s - tw) / 2, sy + (20 * s - GLYPH_H as i32 * s) / 2, &abbr, th.text, s as usize);
                        }
                    }
                    draw_text(fb, sx + 2 * s, sy + 2 * s, &(i + 1).to_string(), if on { th.accent } else { th.dim }, s as usize);
                    if let Some(Some(count)) = counts.get(i) {
                        let cw = text_width(count, s as usize) as i32;
                        draw_text_shadowed(fb, sx + 19 * s - cw, sy + 19 * s - GLYPH_H as i32 * s, count, th.text, s as usize);
                    }
                }
                if let Some(sel) = hb.slots.get(d.selected) {
                    let tw = text_width(&sel.label, s as usize) as i32;
                    draw_text(fb, x + (w - tw) / 2, y + 26 * s, &sel.label, th.accent, s as usize);
                }
            }
            Item::Toast(text, fade) => {
                let mut faded = *th;
                faded.panel_alpha *= *fade;
                panel(fb, &faded, x, y, w, h, s, *fade);
                let c = th.text;
                let f = |v: u8| (v as f32 * fade) as u8;
                draw_text(fb, x + 4 * s, y + 3 * s, text, Rgb(f(c.0), f(c.1), f(c.2)), s as usize);
            }
        }
    }

    /// Draw an icon into a `size`×`size` box. `lit = false` draws a dark silhouette.
    fn draw_icon(&self, fb: &mut Framebuffer, icon: Icon, x: i32, y: i32, size: i32, lit: bool) {
        let dim = if lit { 1.0 } else { 0.16 };
        match icon {
            Icon::Sprite(k) => {
                let Some(tex) = self.icons.get(&k) else { return };
                for py in 0..size {
                    for px in 0..size {
                        if let Some(c) = tex.sample((px as f64 + 0.5) / size as f64, (py as f64 + 0.5) / size as f64) {
                            put(fb, x + px, y + py, c.scale(dim));
                        }
                    }
                }
            }
            glyph => {
                let (rows, base): (&[&str; 8], Rgb) = match glyph {
                    Icon::Heart => (&HEART, Rgb(225, 50, 60)),
                    Icon::Pistol => (&PISTOL, Rgb(190, 195, 210)),
                    Icon::Map => (&MAP, Rgb(210, 180, 120)),
                    Icon::Coin => (&COIN, Rgb(240, 190, 50)),
                    _ => (&SHIELD, Rgb(90, 140, 230)),
                };
                for py in 0..size {
                    for px in 0..size {
                        let (gx, gy) = ((px * 8 / size) as usize, (py * 8 / size) as usize);
                        if rows[gy].as_bytes()[gx] == b'#' {
                            let shade = 1.15 - 0.4 * (gy as f32 / 7.0);
                            put(fb, x + px, y + py, base.scale(shade * dim));
                        }
                    }
                }
            }
        }
    }
}

const HEART: [&str; 8] = [".##..##.", "########", "########", "########", ".######.", "..####..", "...##...", "........"];
const PISTOL: [&str; 8] = ["........", ".#######", ".#######", ".###....", ".###....", ".##.....", ".##.....", "........"];
const MAP: [&str; 8] = ["########", "#.##.#.#", "##..##.#", "#.#..#.#", "#..##..#", "##.#..##", "#.#.##.#", "########"];
const COIN: [&str; 8] = ["..####..", ".######.", "###..###", "###..###", "###..###", "###..###", ".######.", "..####.."];
const SHIELD: [&str; 8] = ["########", "########", "########", "########", ".######.", ".######.", "..####..", "...##..."];

// ------------------------------------------------------------------------------- primitives

fn put(fb: &mut Framebuffer, x: i32, y: i32, c: Rgb) {
    if x >= 0 && y >= 0 && (x as usize) < fb.width() && (y as usize) < fb.height() {
        fb.set(x as usize, y as usize, c);
    }
}

fn blend(fb: &mut Framebuffer, x: i32, y: i32, c: Rgb, a: f32) {
    if x >= 0 && y >= 0 && (x as usize) < fb.width() && (y as usize) < fb.height() {
        let old = fb.get(x as usize, y as usize);
        let m = |o: u8, n: u8| (o as f32 + (n as f32 - o as f32) * a) as u8;
        fb.set(x as usize, y as usize, Rgb(m(old.0, c.0), m(old.1, c.1), m(old.2, c.2)));
    }
}

fn rect(fb: &mut Framebuffer, x: i32, y: i32, w: i32, h: i32, c: Rgb) {
    for yy in y..y + h {
        for xx in x..x + w {
            put(fb, xx, yy, c);
        }
    }
}

fn rect_a(fb: &mut Framebuffer, x: i32, y: i32, w: i32, h: i32, c: Rgb, a: f32) {
    for yy in y..y + h {
        for xx in x..x + w {
            blend(fb, xx, yy, c, a);
        }
    }
}

fn frame(fb: &mut Framebuffer, x: i32, y: i32, w: i32, h: i32, t: i32, c: Rgb) {
    rect(fb, x, y, w, t, c);
    rect(fb, x, y + h - t, w, t, c);
    rect(fb, x, y, t, h, c);
    rect(fb, x + w - t, y, t, h, c);
}

fn panel(fb: &mut Framebuffer, th: &Theme, x: i32, y: i32, w: i32, h: i32, s: i32, fade: f32) {
    rect_a(fb, x, y, w, h, th.panel, th.panel_alpha);
    for t in 0..s {
        // 1-HUD-pixel border, blended so it also fades with the panel.
        let (bx, by, bw, bh) = (x + t, y + t, w - 2 * t, h - 2 * t);
        for xx in bx..bx + bw {
            blend(fb, xx, by, th.border, 0.85 * fade);
            blend(fb, xx, by + bh - 1, th.border, 0.85 * fade);
        }
        for yy in by..by + bh {
            blend(fb, bx, yy, th.border, 0.85 * fade);
            blend(fb, bx + bw - 1, yy, th.border, 0.85 * fade);
        }
    }
}

/// A framed bar filled to `frac` (0..1) with a light strip on top for a little depth.
fn bar(fb: &mut Framebuffer, x: i32, y: i32, w: i32, h: i32, s: i32, frac: f32, color: Rgb) {
    rect(fb, x, y, w, h, Rgb(8, 8, 12));
    frame(fb, x, y, w, h, s, Rgb(70, 72, 88));
    let (ix, iy, iw, ih) = (x + s, y + s, w - 2 * s, h - 2 * s);
    rect(fb, ix, iy, iw, ih, Rgb(34, 30, 36));
    let fill = (iw as f32 * frac.clamp(0.0, 1.0)).round() as i32;
    rect(fb, ix, iy, fill, ih, color);
    rect(fb, ix, iy, fill, (ih / 3).max(1), color.scale(1.35));
}

/// Corner brackets around the locked enemy plus a thin health bar under it.
fn draw_lock_on(fb: &mut Framebuffer, lock: &LockOn, color: Rgb, s: i32) {
    let (l, t, r, b) = lock.rect;
    let pad = 2 * s;
    let (l, t, r, b) = (l - pad, t - pad, r + pad, b + pad);
    let arm = (((r - l).min(b - t)) / 3).clamp(2 * s, 8 * s);
    for i in 0..arm {
        for k in 0..s {
            for (x, y, dx, dy) in [(l, t, 1, 1), (r - 1, t, -1, 1), (l, b - 1, 1, -1), (r - 1, b - 1, -1, -1)] {
                put(fb, x + dx * i, y + dy * k, color);
                put(fb, x + dx * k, y + dy * i, color);
            }
        }
    }
    // health under the brackets
    let w = (r - l).max(6 * s);
    let y = b + s;
    rect(fb, l, y, w, 2 * s, Rgb(20, 8, 8));
    rect(fb, l, y, (w as f32 * lock.health_frac.clamp(0.0, 1.0)) as i32, 2 * s, color);
}

fn draw_crosshair(fb: &mut Framebuffer, c: &Crosshair, s: i32) {
    let (cx, cy) = (fb.width() as i32 / 2, fb.height() as i32 / 2);
    let col = c.color;
    match c.style {
        CrosshairStyle::Plus => {
            for i in 2..=(3 + s) {
                put(fb, cx - i, cy, col);
                put(fb, cx + i, cy, col);
                put(fb, cx, cy - i, col);
                put(fb, cx, cy + i, col);
            }
        }
        CrosshairStyle::Dot => rect(fb, cx - s / 2, cy - s / 2, s.max(1) + 1, s.max(1) + 1, col),
        CrosshairStyle::Brackets => {
            let r = 4 * s;
            for i in 0..3 * s {
                for (sx, sy) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
                    put(fb, cx + sx * (r - i), cy + sy * r, col);
                    put(fb, cx + sx * r, cy + sy * (r - i), col);
                }
            }
        }
    }
}

/// Hurt / pickup tint, plus red screen edges when health is low.
fn screen_effects(fb: &mut Framebuffer, d: &HudData) {
    let (w, h) = (fb.width() as i32, fb.height() as i32);
    if let Some((color, strength)) = d.flash {
        rect_a(fb, 0, 0, w, h, color, 0.38 * strength.clamp(0.0, 1.0));
    }
    let frac = d.health as f32 / d.max_health.max(1) as f32;
    if d.health > 0 && frac <= 0.3 {
        let strength = (1.0 - frac / 0.3) * 0.7 + 0.15;
        for y in 0..h {
            for x in 0..w {
                let nx = (x as f32 + 0.5) / w as f32 * 2.0 - 1.0;
                let ny = (y as f32 + 0.5) / h as f32 * 2.0 - 1.0;
                let edge = ((nx * nx + ny * ny) * 0.5).powf(1.6);
                blend(fb, x, y, Rgb(190, 10, 10), (edge * strength).min(0.7));
            }
        }
    }
}

/// "YOU DIED" / "YOU ESCAPED" cards.
fn end_screen(fb: &mut Framebuffer, ui: &Ui, d: &HudData, s: i32) {
    let (w, h) = (fb.width() as i32, fb.height() as i32);
    let (title, sub, tint, color) = match d.phase {
        Phase::Playing => return,
        Phase::Defeated => ("YOU DIED", "Press F or Enter to retry".to_string(), Rgb(30, 0, 0), Rgb(210, 40, 40)),
        Phase::Won => (
            "YOU ESCAPED",
            format!("Treasure {}/{}   Esc to quit", d.treasure, d.treasure_total),
            Rgb(0, 24, 12),
            Rgb(255, 214, 90),
        ),
    };
    // The game may bring its own words.
    let custom = match d.phase {
        Phase::Defeated => ui.defeat_text.as_ref(),
        _ => ui.victory_text.as_ref(),
    };
    let (title, sub): (String, String) = match custom {
        Some((t, st)) => (expand(t, d), expand(st, d)),
        None => (title.to_string(), sub),
    };
    let (title, sub) = (title.as_str(), sub);
    rect_a(fb, 0, 0, w, h, tint, 0.62);
    let mut k = 3 * s;
    while k > 1 && text_width(title, k as usize) as i32 > w - 8 {
        k -= 1;
    }
    let tw = text_width(title, k as usize) as i32;
    let ty = h / 2 - GLYPH_H as i32 * k;
    draw_text_shadowed(fb, (w - tw) / 2, ty, title, color, k as usize);
    let ss = s.min(2);
    let sw = text_width(&sub, ss as usize) as i32;
    draw_text_shadowed(fb, (w - sw) / 2, ty + GLYPH_H as i32 * k + 6 * ss, &sub, Rgb(230, 230, 235), ss as usize);
}

/// The minimap: a window of `radius` tiles around the player, north up.
fn draw_minimap(fb: &mut Framebuffer, m: &Minimap, d: &HudData, x: i32, y: i32, side: i32, s: i32) {
    let ppt = side as f64 / (2.0 * m.radius); // pixels per tile
    let half = side as f64 / 2.0;
    for py in 0..side {
        for px in 0..side {
            let wx = d.pos.x + (px as f64 + 0.5 - half) / ppt;
            let wy = d.pos.y + (py as f64 + 0.5 - half) / ppt;
            let (tx, ty) = (wx.floor() as i32, wy.floor() as i32);
            let c = match d.level.tile(tx, ty) {
                None => Rgb(6, 6, 9),
                Some(_) if d.level.is_solid(tx, ty) => Rgb(138, 140, 156),
                Some(_) if d.level.door_index(tx, ty).is_some() => Rgb(80, 130, 220),
                Some(_) => Rgb(30, 32, 42),
            };
            put(fb, x + px, y + py, c);
        }
    }
    let to_px = |p: Vec2| ((p.x - d.pos.x) * ppt + half, (p.y - d.pos.y) * ppt + half);
    let dot = |fb: &mut Framebuffer, p: Vec2, c: Rgb, r: i32| {
        let (dx, dy) = to_px(p);
        if dx >= r as f64 && dy >= r as f64 && dx < (side - r) as f64 && dy < (side - r) as f64 {
            rect(fb, x + dx as i32 - r / 2, y + dy as i32 - r / 2, r, r, c);
        }
    };
    for sp in d.sprites {
        match sp.kind {
            SpriteKind::Treasure | SpriteKind::GoldKey => dot(fb, sp.pos, Rgb(255, 214, 60), 2 * s),
            SpriteKind::SilverKey => dot(fb, sp.pos, Rgb(210, 215, 235), 2 * s),
            SpriteKind::Medkit => dot(fb, sp.pos, Rgb(90, 220, 110), 2 * s),
            SpriteKind::Exit => dot(fb, sp.pos, Rgb(60, 255, 160), 3 * s),
            SpriteKind::Knight | SpriteKind::Archer if m.show_enemies => dot(fb, sp.pos, Rgb(70, 200, 255), 2 * s),
            k if m.show_enemies && k.is_enemy() => dot(fb, sp.pos, Rgb(235, 50, 50), 2 * s),
            _ => {}
        }
    }
    // Player: a dot with a heading line.
    let dir = Vec2::from_angle(d.angle);
    for i in 1..=(3 * s) {
        put(fb, x + half as i32 + (dir.x * i as f64).round() as i32, y + half as i32 + (dir.y * i as f64).round() as i32, Rgb(255, 120, 100));
    }
    rect(fb, x + half as i32 - s / 2, y + half as i32 - s / 2, s + 1, s + 1, Rgb(255, 235, 80));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::{Facing, Room};

    fn level() -> Level {
        Level::new("Test Level", 12, 8).room(Room::new("Hall", 1, 1, 10, 6)).spawn(3.5, 3.5, Facing::East).sprite(SpriteKind::Treasure, 6, 3)
    }

    fn data<'a>(level: &'a Level, vars: &'a HashMap<String, String>, keys: &'a [KeyColor], sprites: &'a [&'a Sprite]) -> HudData<'a> {
        HudData {
            health: 100, max_health: 100, keys, treasure: 2, treasure_total: 5, enemies: 3, level_index: 0, level_count: 2,
            level_name: level.name(), room: "Hall", title: "T", message: None, selected: 0, selected_label: "Pistol",
            phase: Phase::Playing, flash: None, vars, show_map: true, level, pos: level.spawn_pos(), angle: 0.0, sprites, lock: None,
        }
    }

    fn differs(a: &Framebuffer, b: &Framebuffer, x0: usize, y0: usize, x1: usize, y1: usize) -> bool {
        (y0..y1).any(|y| (x0..x1).any(|x| a.get(x, y) != b.get(x, y)))
    }

    #[test]
    fn templates_fill_builtins_and_game_variables() {
        let l = level();
        let mut vars = HashMap::new();
        vars.insert("ammo".to_string(), "12".to_string());
        let keys = [KeyColor::Gold, KeyColor::Silver];
        let d = data(&l, &vars, &keys, &[]);
        assert_eq!(expand("{treasure}/{treasure_total} in {room}", &d), "2/5 in Hall");
        assert_eq!(expand("Level {level}/{levels} {level_name}", &d), "Level 1/2 Test Level");
        assert_eq!(expand("ammo {ammo}, keys {keys}, ?{nope}", &d), "ammo 12, keys gold+silver, ??");
        assert_eq!(expand("no braces, lone { brace", &d), "no braces, lone { brace");
    }

    #[test]
    fn health_bar_fill_tracks_health_and_changes_colour() {
        let l = level();
        let vars = HashMap::new();
        let ui = Ui::new().health_bar(HealthBar::new().width(60));
        let hud = Hud::new(&ui);
        let mut full = Framebuffer::new(160, 90);
        let mut low = Framebuffer::new(160, 90);
        let mut d = data(&l, &vars, &[], &[]);
        hud.draw(&mut full, &ui, &d);
        d.health = 20;
        hud.draw(&mut low, &ui, &d);
        // Bottom-left corner: margin 4, panel 21 high, so the bar is around y = 90-4-21+12.
        let (bx, by) = (4 + 3 + 30, 90 - 4 - 21 + 12 + 3);
        let a = full.get(bx, by);
        let b = low.get(bx, by);
        assert!(a.1 > a.0, "full health should be green, got {a:?}");
        assert_ne!(a, b, "half way along the bar should be empty when low");
        let l_end = low.get(4 + 3 + 4, by);
        assert!(l_end.0 > l_end.1, "low health should be red, got {l_end:?}");
    }

    #[test]
    fn widgets_on_the_same_anchor_stack_without_overlapping() {
        let l = level();
        let vars = HashMap::new();
        let ui = Ui::new().stat(Stat::new("a").position(Anchor::TopLeft)).stat(Stat::new("b").position(Anchor::TopLeft));
        let hud = Hud::new(&ui);
        let mut fb = Framebuffer::new(120, 80);
        hud.draw(&mut fb, &ui, &data(&l, &vars, &[], &[]));
        let blank = Framebuffer::new(120, 80);
        // Two 13-pixel panels with a 3-pixel gap: rows 4..17 and 20..33, and nothing in the gap.
        assert!(differs(&fb, &blank, 4, 4, 20, 17));
        assert!(!differs(&fb, &blank, 4, 18, 20, 20));
        assert!(differs(&fb, &blank, 4, 20, 20, 33));
    }

    #[test]
    fn hotbar_highlights_the_selected_slot() {
        let l = level();
        let vars = HashMap::new();
        let ui = Ui::new().hotbar(Hotbar::new().slot("One").slot("Two").slot("Three"));
        let hud = Hud::new(&ui);
        let mut a = Framebuffer::new(160, 90);
        let mut b = Framebuffer::new(160, 90);
        let mut d = data(&l, &vars, &[], &[]);
        hud.draw(&mut a, &ui, &d);
        d.selected = 2;
        d.selected_label = "Three";
        hud.draw(&mut b, &ui, &d);
        assert!(differs(&a, &b, 0, 40, 160, 90));
    }

    #[test]
    fn key_ring_lights_up_held_keys() {
        let l = level();
        let vars = HashMap::new();
        let ui = Ui::new().keys(KeyRing::new());
        let hud = Hud::new(&ui);
        let (mut none, mut gold) = (Framebuffer::new(160, 90), Framebuffer::new(160, 90));
        hud.draw(&mut none, &ui, &data(&l, &vars, &[], &[]));
        hud.draw(&mut gold, &ui, &data(&l, &vars, &[KeyColor::Gold], &[]));
        assert!(differs(&none, &gold, 160 - 4 - 31, 90 - 4 - 17, 160 - 4, 90 - 4));
    }

    #[test]
    fn gauge_reads_a_game_variable() {
        let l = level();
        let ui = Ui::new().gauge(Gauge::new("AMMO", "ammo").max(30.0));
        let hud = Hud::new(&ui);
        let (mut a, mut b) = (Framebuffer::new(160, 90), Framebuffer::new(160, 90));
        let mut vars = HashMap::new();
        vars.insert("ammo".to_string(), "30".to_string());
        hud.draw(&mut a, &ui, &data(&l, &vars, &[], &[]));
        vars.insert("ammo".to_string(), "5".to_string());
        hud.draw(&mut b, &ui, &data(&l, &vars, &[], &[]));
        assert!(differs(&a, &b, 0, 60, 90, 90));
    }

    #[test]
    fn minimap_is_toggled_by_show_map_and_marks_the_player() {
        let l = level();
        let vars = HashMap::new();
        let ui = Ui::new().minimap(Minimap::new().size(40));
        let hud = Hud::new(&ui);
        let (mut on, mut off) = (Framebuffer::new(160, 90), Framebuffer::new(160, 90));
        let mut d = data(&l, &vars, &[], &[]);
        hud.draw(&mut on, &ui, &d);
        d.show_map = false;
        hud.draw(&mut off, &ui, &d);
        assert!(differs(&on, &off, 160 - 50, 0, 160, 50));
        assert!(!differs(&off, &Framebuffer::new(160, 90), 0, 0, 160, 90));
        // The player's yellow dot sits in the middle of the map box (top-right, margin 4, border 2).
        let (cx, cy) = (160 - 4 - 22, 4 + 2 + 20);
        assert_eq!(on.get(cx, cy), Rgb(255, 235, 80));
    }

    #[test]
    fn end_screens_cover_the_view_only_when_the_game_is_over() {
        let l = level();
        let vars = HashMap::new();
        let ui = Ui::new().end_screens(true);
        let hud = Hud::new(&ui);
        let mut playing = Framebuffer::new(200, 100);
        for y in 0..100 { for x in 0..200 { playing.set(x, y, Rgb(200, 200, 200)); } }
        let mut dead = Framebuffer::new(200, 100);
        for y in 0..100 { for x in 0..200 { dead.set(x, y, Rgb(200, 200, 200)); } }
        let mut d = data(&l, &vars, &[], &[]);
        hud.draw(&mut playing, &ui, &d);
        assert_eq!(playing.get(5, 5), Rgb(200, 200, 200));
        d.phase = Phase::Defeated;
        hud.draw(&mut dead, &ui, &d);
        assert!(dead.get(5, 5).0 < 120, "view should be darkened");
    }

    #[test]
    fn a_locked_enemy_gets_brackets_and_a_tinted_reticle() {
        let l = level();
        let vars = HashMap::new();
        let ui = Ui::new().crosshair(Crosshair::new());
        let hud = Hud::new(&ui);
        let (mut free, mut locked) = (Framebuffer::new(160, 90), Framebuffer::new(160, 90));
        let mut d = data(&l, &vars, &[], &[]);
        hud.draw(&mut free, &ui, &d);
        d.lock = Some(LockOn { rect: (100, 40, 120, 60), health_frac: 0.5 });
        hud.draw(&mut locked, &ui, &d);
        assert!(differs(&free, &locked, 95, 35, 125, 70), "brackets and health bar around the target");
        assert_eq!(locked.get(80 + 3, 45), Rgb(255, 80, 60), "reticle takes the lock colour");
        assert_eq!(free.get(80 + 3, 45), Rgb(235, 235, 235));
    }

    #[test]
    fn a_tiny_picture_never_panics() {
        let l = level();
        let vars = HashMap::new();
        let ui = Ui::standard().hotbar(Hotbar::new().slot("A").slot("B"));
        let hud = Hud::new(&ui);
        for (w, h) in [(1, 1), (10, 6), (40, 20), (80, 46)] {
            let mut fb = Framebuffer::new(w, h);
            let mut d = data(&l, &vars, &[], &[]);
            d.message = Some(("hello there, a long message indeed", 2.0));
            hud.draw(&mut fb, &ui, &d);
            d.phase = Phase::Won;
            hud.draw(&mut fb, &ui, &d);
        }
    }
}
