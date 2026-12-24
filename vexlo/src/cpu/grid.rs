//! The Ratatui cell buffer, drawn with a font.

use std::collections::HashMap;

use ab_glyph::{Font as _, FontRef, PxScale, ScaleFont as _, point};
use ratatui::{
    buffer::Buffer,
    style::{Color, Modifier},
};

use super::{Canvas, Look, canvas::over};

/// The window's fonts and the glyphs already rasterized from them.
pub struct Fonts {
    regular: Option<FontRef<'static>>,
    bold: Option<FontRef<'static>>,
    /// (character, bold, italic, cell width, cell height) -> the glyph
    cache: HashMap<(char, bool, bool, u32, u32), Glyph>,
}

/// Coverage of one glyph, placed relative to its cell's top-left corner.
struct Glyph {
    left: i32,
    top: i32,
    width: u32,
    coverage: Vec<u8>,
}

/// Past this many distinct glyphs the cache is emptied (window resizes make new cell sizes).
const CACHE_LIMIT: usize = 4096;

impl Fonts {
    pub fn new(regular: &'static [u8], bold: Option<&'static [u8]>) -> Fonts {
        Fonts { regular: FontRef::try_from_slice(regular).ok(), bold: bold.and_then(|b| FontRef::try_from_slice(b).ok()), cache: HashMap::new() }
    }

    fn glyph(&mut self, ch: char, bold: bool, italic: bool, cw: u32, chh: u32) -> Option<&Glyph> {
        let key = (ch, bold, italic, cw, chh);
        if !self.cache.contains_key(&key) {
            if self.cache.len() >= CACHE_LIMIT {
                self.cache.clear();
            }
            // a separate bold font if there is one with this character, else thicken the regular one
            let own_bold = bold && self.bold.as_ref().is_some_and(|f| f.glyph_id(ch).0 != 0);
            let font = if own_bold { self.bold.as_ref()? } else { self.regular.as_ref()? };
            let glyph = rasterize(font, ch, bold && !own_bold, italic, cw, chh);
            self.cache.insert(key, glyph);
        }
        self.cache.get(&key)
    }
}

fn rasterize(font: &FontRef<'static>, ch: char, thicken: bool, italic: bool, cw: u32, chh: u32) -> Glyph {
    let scaled = font.as_scaled(PxScale::from(chh as f32));
    let id = scaled.glyph_id(ch);
    let empty = Glyph { left: 0, top: 0, width: 0, coverage: Vec::new() };
    let Some(outline) = font.outline_glyph(id.with_scale_and_position(scaled.scale(), point(0.0, scaled.ascent()))) else {
        return empty;
    };
    let b = outline.px_bounds();
    let (w, h) = (b.width().ceil() as u32, b.height().ceil() as u32);
    let advance = scaled.h_advance(id);
    // centre glyphs that are narrower or wider than the cells they sit in (wide characters take two)
    let cells = if advance > cw as f32 * 1.4 { 2.0 } else { 1.0 };
    let nudge = ((cw as f32 * cells - advance) * 0.5).round();
    let slant = if italic { 0.2 } else { 0.0 };
    let extra = (slant * chh as f32).ceil() as u32 + u32::from(thicken);
    let width = w + extra;
    let mut coverage = vec![0u8; (width * h) as usize];
    let baseline = scaled.ascent() - b.min.y;
    outline.draw(|x, y, cov| {
        if x >= w || y >= h {
            return;
        }
        let shift = if italic { ((baseline - y as f32) * slant).max(0.0).round() as u32 } else { 0 };
        let v = (cov.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        for dx in 0..=u32::from(thicken) {
            let i = (y * width + (x + shift + dx).min(width - 1)) as usize;
            coverage[i] = coverage[i].max(v);
        }
    });
    Glyph { left: (b.min.x + nudge).round() as i32, top: b.min.y.round() as i32, width, coverage }
}

/// The colours Ratatui-wgpu uses for the named colours, so both renderers agree.
pub(super) fn rgb(c: Color, reset: Color) -> [u8; 3] {
    match c {
        Color::Reset if reset != Color::Reset => rgb(reset, Color::Reset),
        Color::Reset | Color::Black => [0, 0, 0],
        Color::Red => [255, 0, 0],
        Color::Green => [0, 128, 0],
        Color::Yellow => [255, 255, 0],
        Color::Blue => [0, 0, 255],
        Color::Magenta => [255, 0, 255],
        Color::Cyan => [0, 255, 255],
        Color::Gray => [128, 128, 128],
        Color::DarkGray => [169, 169, 169],
        Color::LightRed => [240, 128, 128],
        Color::LightGreen => [144, 238, 144],
        Color::LightYellow => [255, 255, 224],
        Color::LightBlue => [173, 216, 230],
        Color::LightMagenta => [255, 128, 255],
        Color::LightCyan => [224, 255, 255],
        Color::White => [255, 255, 255],
        Color::Rgb(r, g, b) => [r, g, b],
        Color::Indexed(i) => indexed(i),
    }
}

/// The 256-colour terminal palette.
fn indexed(i: u8) -> [u8; 3] {
    const BASE: [[u8; 3]; 16] = [[0, 0, 0], [128, 0, 0], [0, 128, 0], [128, 128, 0], [0, 0, 128], [128, 0, 128], [0, 128, 128], [192, 192, 192], [128, 128, 128], [255, 0, 0], [0, 255, 0], [255, 255, 0], [0, 0, 255], [255, 0, 255], [0, 255, 255], [255, 255, 255]];
    match i {
        0..16 => BASE[i as usize],
        16..232 => {
            let n = i - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            [level(n / 36), level(n / 6 % 6), level(n % 6)]
        }
        _ => [8 + (i - 232) * 10; 3],
    }
}

/// Line weights of a box-drawing character towards up, right, down and left (0 none, 1 light, 2 heavy).
/// Double lines and dashes are left to the font.
fn box_arms(c: char) -> Option<[u8; 4]> {
    Some(match c {
        '─' => [0, 1, 0, 1], '━' => [0, 2, 0, 2], '│' => [1, 0, 1, 0], '┃' => [2, 0, 2, 0],
        '┌' | '╭' => [0, 1, 1, 0], '┐' | '╮' => [0, 0, 1, 1], '└' | '╰' => [1, 1, 0, 0], '┘' | '╯' => [1, 0, 0, 1],
        '┏' => [0, 2, 2, 0], '┓' => [0, 0, 2, 2], '┗' => [2, 2, 0, 0], '┛' => [2, 0, 0, 2],
        '├' => [1, 1, 1, 0], '┤' => [1, 0, 1, 1], '┬' => [0, 1, 1, 1], '┴' => [1, 1, 0, 1], '┼' => [1, 1, 1, 1],
        '┣' => [2, 2, 2, 0], '┫' => [2, 0, 2, 2], '┳' => [0, 2, 2, 2], '┻' => [2, 2, 0, 2], '╋' => [2, 2, 2, 2],
        '╴' => [0, 0, 0, 1], '╵' => [1, 0, 0, 0], '╶' => [0, 1, 0, 0], '╷' => [0, 0, 1, 0],
        _ => return None,
    })
}

/// Draw box, block and braille characters as exact shapes, so neighbouring cells join without gaps.
fn shape(canvas: &mut Canvas, c: char, [x0, y0, x1, y1]: [i64; 4], ink: [u8; 3], a: u8) -> bool {
    let (w, h) = (x1 - x0, y1 - y0);
    // the rectangle from (l, t) to (r, b), each in eighths of the cell
    let mut part = |l: i64, t: i64, r: i64, b: i64, a: u8| canvas.blend_rect(x0 + w * l / 8, y0 + h * t / 8, x0 + w * r / 8, y0 + h * b / 8, ink, a);
    match c {
        '█' => part(0, 0, 8, 8, a),
        '▀' => part(0, 0, 8, 4, a),
        '▐' => part(4, 0, 8, 8, a),
        '▔' => part(0, 0, 8, 1, a),
        '▕' => part(7, 0, 8, 8, a),
        '▁'..='▇' => part(0, 8 - (c as i64 - '▁' as i64 + 1), 8, 8, a),
        '▉'..='▏' => part(0, 0, 7 - (c as i64 - '▉' as i64), 8, a),
        '░' => part(0, 0, 8, 8, a / 4),
        '▒' => part(0, 0, 8, 8, a / 2),
        '▓' => part(0, 0, 8, 8, (a as u16 * 3 / 4) as u8),
        '▖' => part(0, 4, 4, 8, a),
        '▗' => part(4, 4, 8, 8, a),
        '▘' => part(0, 0, 4, 4, a),
        '▝' => part(4, 0, 8, 4, a),
        '▙' => { part(0, 0, 4, 4, a); part(0, 4, 8, 8, a) }
        '▚' => { part(0, 0, 4, 4, a); part(4, 4, 8, 8, a) }
        '▛' => { part(0, 0, 8, 4, a); part(0, 4, 4, 8, a) }
        '▜' => { part(0, 0, 8, 4, a); part(4, 4, 8, 8, a) }
        '▞' => { part(4, 0, 8, 4, a); part(0, 4, 4, 8, a) }
        '▟' => { part(4, 0, 8, 4, a); part(0, 4, 8, 8, a) }
        '\u{2800}'..='\u{28FF}' => {
            // braille: two columns of four dots, bit order 1 2 3 / 4 5 6 / 7 / 8
            let bits = c as u32 - 0x2800;
            const DOTS: [(i64, i64); 8] = [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 3), (1, 3)];
            let d = (w.min(h / 2) / 4).max(1);
            for (i, (col, row)) in DOTS.iter().enumerate() {
                if bits & (1 << i) != 0 {
                    let cx = x0 + w * (col * 2 + 1) / 4;
                    let cy = y0 + h * (row * 2 + 1) / 8;
                    canvas.blend_rect(cx - d / 2, cy - d / 2, cx - d / 2 + d, cy - d / 2 + d, ink, a);
                }
            }
        }
        _ => {
            let Some([up, right, down, left]) = box_arms(c) else { return false };
            let light = (w / 8).max(1);
            let thick = |weight: u8| light * weight as i64;
            let (mx, my) = (x0 + w / 2, y0 + h / 2);
            let vt = thick(up.max(down));
            let ht = thick(left.max(right));
            // each arm runs from an edge to just past the middle, so corners are solid
            for (weight, horizontal, from, to) in [(left, true, x0, mx - vt / 2 + vt.max(light)), (right, true, mx - vt / 2, x1), (up, false, y0, my - ht / 2 + ht.max(light)), (down, false, my - ht / 2, y1)] {
                if weight == 0 {
                    continue;
                }
                let t = thick(weight);
                if horizontal {
                    canvas.blend_rect(from, my - t / 2, to, my - t / 2 + t, ink, a);
                } else {
                    canvas.blend_rect(mx - t / 2, from, mx - t / 2 + t, to, ink, a);
                }
            }
        }
    }
    true
}

pub(super) fn draw(canvas: &mut Canvas, fonts: &mut Fonts, buffer: &Buffer, look: Look, t: f32) {
    let area = buffer.area;
    let (cols, rows) = (area.width as usize, area.height as usize);
    let (w, h) = (canvas.width() as i64, canvas.height() as i64);
    let reset_bg = rgb(look.bg, Color::Black);
    let pack = |c: [u8; 3]| 0xFF00_0000 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32;
    if cols == 0 || rows == 0 {
        canvas.set_rect(0, 0, w, h, if look.transparent { 0 } else { pack(reset_bg) });
        return;
    }
    // the grid is stretched over the window: cell edges fall on whole pixels with no gaps
    let edge_x = |i: usize| (i as i64 * w) / cols as i64;
    let edge_y = |i: usize| (i as i64 * h) / rows as i64;

    // backgrounds first, so a wide or slanted glyph is not cut off by the next cell
    for (i, cell) in buffer.content.iter().enumerate().take(cols * rows) {
        let (col, row) = (i % cols, i / cols);
        let reverse = cell.modifier.contains(Modifier::REVERSED);
        let color = if reverse { rgb(cell.fg, look.fg) } else { rgb(cell.bg, look.bg) };
        let clear = look.transparent && !reverse && cell.bg == Color::Reset;
        canvas.set_rect(edge_x(col), edge_y(row), edge_x(col + 1), edge_y(row + 1), if clear { 0 } else { pack(color) });
    }

    for (i, cell) in buffer.content.iter().enumerate().take(cols * rows) {
        let (col, row) = (i % cols, i / cols);
        let m = cell.modifier;
        let symbol = cell.symbol();
        let lined = m.intersects(Modifier::UNDERLINED | Modifier::CROSSED_OUT);
        if (symbol == " " || symbol.is_empty()) && !lined {
            continue;
        }
        let blinked_out = (m.contains(Modifier::SLOW_BLINK) && t.rem_euclid(1.0) >= 0.5) || (m.contains(Modifier::RAPID_BLINK) && t.rem_euclid(0.3) >= 0.15);
        if m.contains(Modifier::HIDDEN) || blinked_out {
            continue;
        }
        let a: u8 = if m.contains(Modifier::DIM) { 127 } else { 255 };
        let ink = if m.contains(Modifier::REVERSED) { rgb(cell.bg, look.bg) } else { rgb(cell.fg, look.fg) };
        let rect = [edge_x(col), edge_y(row), edge_x(col + 1), edge_y(row + 1)];
        let (cw, chh) = ((rect[2] - rect[0]).max(1) as u32, (rect[3] - rect[1]).max(1) as u32);
        for ch in symbol.chars() {
            if ch == ' ' || shape(canvas, ch, rect, ink, a) {
                continue;
            }
            // cell widths differ by a pixel after stretching; rasterize for one width
            let nominal = (w / cols as i64).max(1) as u32;
            let Some(g) = fonts.glyph(ch, m.contains(Modifier::BOLD), m.contains(Modifier::ITALIC), nominal.min(cw), chh) else { continue };
            for (j, &cov) in g.coverage.iter().enumerate() {
                if cov == 0 {
                    continue;
                }
                let x = rect[0] + g.left as i64 + (j as u32 % g.width) as i64;
                let y = rect[1] + g.top as i64 + (j as u32 / g.width) as i64;
                if x >= 0 && y >= 0 && x < w && y < h {
                    let alpha = (cov as u32 * a as u32 + 127) / 255;
                    over(&mut canvas.pixels[(y * w + x) as usize], ink[0] as u32, ink[1] as u32, ink[2] as u32, alpha);
                }
            }
        }
        let line = (chh as i64 / 14).max(1);
        if m.contains(Modifier::UNDERLINED) {
            canvas.blend_rect(rect[0], rect[3] - 2 * line, rect[2], rect[3] - line, ink, a);
        }
        if m.contains(Modifier::CROSSED_OUT) {
            let mid = (rect[1] + rect[3]) / 2;
            canvas.blend_rect(rect[0], mid, rect[2], mid + line, ink, a);
        }
    }
}
