//! Native sprite art: the `.cspr` file format and everything you can do to a picture in it.
//!
//! Cstlo's built-in sprites are drawn by code (see [`crate::sprite`]). This module is the other
//! way in: pixel art made in the Sprite Maker (`cstlo-sprite-maker`), or by hand in a text editor,
//! stored in a small text file that diffs and merges well in git, and handed to the engine with
//! [`World::sprite_art`](crate::world::World::sprite_art). It needs no other program: no Aseprite,
//! no image library. (PNG sheets, which Aseprite and nearly every pixel editor can export, can be
//! imported with [`SpriteArt::from_png`], so artists are not locked out of their favourite tool.)
//!
//! ## The file
//!
//! ```text
//! cspr 1                      ; first line: format name and version. `;` starts a comment line.
//! name Gem
//! size 8 8                    ; width height, in pixels
//! palette                     ; symbol, then colour. Symbols are letters or digits; `.` is "see-through".
//! a #ffe58a
//! b #d6a830
//! c #785c0c
//! frame 100                   ; one block per animation frame: its length in ms, then `height` rows
//! ...cc...
//! ..cbbc..
//! .cbaabc.
//! cbaaaabc
//! cbaaaabc
//! .cbaabc.
//! ..cbbc..
//! ...cc...
//! tag idle 0 0                ; optional named runs of frames: name first last
//! ```
//!
//! A picture can use up to [`MAX_COLORS`] palette colours. Symbols are re-assigned to `0-9a-zA-Z`
//! in palette order when the file is written, so hand-picked symbols are only a drafting aid.

use crate::color::Rgb;
use std::{fmt, io, path::Path};

/// Most colours one picture can hold (one symbol each: `0-9`, `a-z`, `A-Z`).
pub const MAX_COLORS: usize = 62;
/// Largest width or height of a picture.
pub const MAX_SIDE: usize = 512;
/// Most frames in one picture.
pub const MAX_FRAMES: usize = 1024;
/// Format version written to, and accepted from, files.
pub const VERSION: u32 = 1;

const SYMBOLS: &[u8; MAX_COLORS] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// One pixel: `None` is see-through, `Some(i)` is palette colour `i`.
pub type Px = Option<u8>;

/// One animation frame: how long it shows, and `w * h` pixels in row-major order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub ms: u32,
    pub px: Vec<Px>,
}

/// A named run of frames (`first..=last`), e.g. `walk 1 4`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub name: String,
    pub first: usize,
    pub last: usize,
}

/// A mistake in a `.cspr` file, with the (1-based) line it was found on (0 when it is about the whole file).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtError {
    pub line: usize,
    pub msg: String,
}

impl fmt::Display for ArtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line > 0 {
            write!(f, "line {}: {}", self.line, self.msg)
        } else {
            f.write_str(&self.msg)
        }
    }
}
impl std::error::Error for ArtError {}
impl From<ArtError> for io::Error {
    fn from(e: ArtError) -> Self {
        io::Error::new(io::ErrorKind::InvalidData, e.to_string())
    }
}

fn err(line: usize, msg: impl Into<String>) -> ArtError {
    ArtError { line, msg: msg.into() }
}

/// A pixel picture: a palette, one or more frames, and optional tags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpriteArt {
    pub name: String,
    pub w: usize,
    pub h: usize,
    pub palette: Vec<Rgb>,
    pub frames: Vec<Frame>,
    pub tags: Vec<Tag>,
}

/// A friendly 16-colour starting palette (dark to light greys, then hues), so a new picture is not empty-handed.
pub fn default_palette() -> Vec<Rgb> {
    [
        0x14121c, 0x44405a, 0x8884a0, 0xe8e4f0, 0x7a2e2e, 0xd24a3c, 0xf08a4b, 0xf6d35a, 0x2f5d3a, 0x5aa84c, 0xa8dc6a, 0x2a4a7a, 0x4a90d8,
        0x8ad4f0, 0x6a3a6e, 0xd08a60,
    ]
    .iter()
    .map(|&c| Rgb((c >> 16) as u8, (c >> 8) as u8, c as u8))
    .collect()
}

/// `#rrggbb` for a colour.
pub fn hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2)
}

/// Read `#rrggbb`, `rrggbb` or `#rgb`.
pub fn parse_hex(s: &str) -> Option<Rgb> {
    let s = s.trim().trim_start_matches('#');
    if !s.is_ascii() {
        return None;
    }
    let v = |t: &str| u8::from_str_radix(t, 16).ok();
    match s.len() {
        6 => Some(Rgb(v(&s[0..2])?, v(&s[2..4])?, v(&s[4..6])?)),
        3 => Some(Rgb(v(&s[0..1])? * 17, v(&s[1..2])? * 17, v(&s[2..3])? * 17)),
        _ => None,
    }
}

impl SpriteArt {
    /// A blank `w`×`h` picture (clamped to `1..=MAX_SIDE`) with one empty frame and the default palette.
    pub fn new(name: impl Into<String>, w: usize, h: usize) -> Self {
        let (w, h) = (w.clamp(1, MAX_SIDE), h.clamp(1, MAX_SIDE));
        SpriteArt {
            name: name.into(),
            w,
            h,
            palette: default_palette(),
            frames: vec![Frame { ms: 100, px: vec![None; w * h] }],
            tags: Vec::new(),
        }
    }

    // ---- reading and writing the file ----------------------------------------------------------

    /// Parse the text of a `.cspr` file.
    pub fn parse(text: &str) -> Result<SpriteArt, ArtError> {
        // Lines that carry content: (1-based line number, trimmed text). Comments and blanks are dropped.
        let lines: Vec<(usize, &str)> = text
            .lines()
            .enumerate()
            .map(|(i, l)| (i + 1, l.trim()))
            .filter(|(_, l)| !l.is_empty() && !l.starts_with(';'))
            .collect();
        let mut at = 0;

        let Some(&(n, head)) = lines.first() else { return Err(err(0, "the file is empty")) };
        let mut it = head.split_whitespace();
        if it.next() != Some("cspr") {
            return Err(err(n, "not a Cstlo sprite file (the first line should be `cspr 1`)"));
        }
        match it.next().and_then(|v| v.parse::<u32>().ok()) {
            Some(v) if v <= VERSION => {}
            Some(v) => return Err(err(n, format!("this file is format version {v}; this build reads up to {VERSION}"))),
            None => return Err(err(n, "the first line should be `cspr 1`")),
        }
        at += 1;

        let mut art = SpriteArt { name: String::new(), w: 0, h: 0, palette: Vec::new(), frames: Vec::new(), tags: Vec::new() };
        let mut symbols: Vec<u8> = Vec::new(); // symbols[i] is the symbol written for palette colour i
        let mut have_size = false;

        while at < lines.len() {
            let (n, line) = lines[at];
            at += 1;
            let mut words = line.split_whitespace();
            match words.next().unwrap_or("") {
                "name" => art.name = line["name".len()..].trim().to_string(),
                "size" => {
                    let dims: Vec<usize> = words.filter_map(|t| t.parse().ok()).collect();
                    let [w, h] = dims[..] else { return Err(err(n, "expected `size <width> <height>`")) };
                    if !(1..=MAX_SIDE).contains(&w) || !(1..=MAX_SIDE).contains(&h) {
                        return Err(err(n, format!("size must be between 1 and {MAX_SIDE} in each direction")));
                    }
                    (art.w, art.h, have_size) = (w, h, true);
                }
                "palette" => {
                    // Entries: `<symbol> #rrggbb`, for as long as the lines look like that.
                    while at < lines.len() {
                        let (pn, pl) = lines[at];
                        let parts: Vec<&str> = pl.split_whitespace().collect();
                        let [sym, col] = parts[..] else { break };
                        if sym.len() != 1 || !col.starts_with('#') {
                            break;
                        }
                        at += 1;
                        let s = sym.as_bytes()[0];
                        if !s.is_ascii_alphanumeric() {
                            return Err(err(pn, format!("palette symbol '{sym}' must be a letter or digit")));
                        }
                        if symbols.contains(&s) {
                            return Err(err(pn, format!("palette symbol '{sym}' is used twice")));
                        }
                        let Some(c) = parse_hex(col) else { return Err(err(pn, format!("'{col}' is not a colour like #d6a830"))) };
                        if art.palette.len() == MAX_COLORS {
                            return Err(err(pn, format!("too many colours (the limit is {MAX_COLORS})")));
                        }
                        symbols.push(s);
                        art.palette.push(c);
                    }
                }
                "frame" => {
                    if !have_size {
                        return Err(err(n, "`size` must come before the first `frame`"));
                    }
                    if art.frames.len() == MAX_FRAMES {
                        return Err(err(n, format!("too many frames (the limit is {MAX_FRAMES})")));
                    }
                    let ms = match words.next() {
                        None => 100,
                        Some(t) => t.parse::<u32>().map_err(|_| err(n, "frame length should be whole milliseconds, e.g. `frame 100`"))?,
                    };
                    let mut px = Vec::with_capacity(art.w * art.h);
                    for _ in 0..art.h {
                        let Some(&(rn, row)) = lines.get(at) else { return Err(err(n, format!("this frame needs {} rows of pixels", art.h))) };
                        at += 1;
                        if row.len() != art.w {
                            return Err(err(rn, format!("this row has {} pixels but the picture is {} wide", row.chars().count(), art.w)));
                        }
                        for ch in row.bytes() {
                            if ch == b'.' {
                                px.push(None);
                            } else if let Some(i) = symbols.iter().position(|&s| s == ch) {
                                px.push(Some(i as u8));
                            } else {
                                return Err(err(rn, format!("'{}' is not in the palette (use '.' for see-through)", ch as char)));
                            }
                        }
                    }
                    art.frames.push(Frame { ms, px });
                }
                "tag" => {
                    let parts: Vec<&str> = words.collect();
                    let [name, a, b] = parts[..] else { return Err(err(n, "expected `tag <name> <first frame> <last frame>`")) };
                    let (Ok(first), Ok(last)) = (a.parse::<usize>(), b.parse::<usize>()) else {
                        return Err(err(n, "tag frame numbers should be whole numbers (the first frame is 0)"));
                    };
                    art.tags.push(Tag { name: name.to_string(), first, last });
                }
                other => return Err(err(n, format!("unknown line '{other}' (expected name, size, palette, frame or tag)"))),
            }
        }
        if !have_size {
            return Err(err(0, "the file has no `size` line"));
        }
        if art.frames.is_empty() {
            return Err(err(0, "the file has no `frame`"));
        }
        for t in &art.tags {
            if t.first > t.last || t.last >= art.frames.len() {
                return Err(err(0, format!("tag '{}' covers frames {}..{} but the picture has {} frames", t.name, t.first, t.last, art.frames.len())));
            }
        }
        Ok(art)
    }

    /// The text of the `.cspr` file for this picture.
    pub fn to_text(&self) -> String {
        let mut s = String::new();
        s.push_str(&format!("cspr {VERSION}\nname {}\nsize {} {}\npalette\n", self.name.trim(), self.w, self.h));
        for (i, c) in self.palette.iter().enumerate() {
            s.push_str(&format!("{} {}\n", SYMBOLS[i] as char, hex(*c)));
        }
        for f in &self.frames {
            s.push_str(&format!("frame {}\n", f.ms));
            for row in f.px.chunks(self.w) {
                s.extend(row.iter().map(|p| match p {
                    None => '.',
                    Some(i) => SYMBOLS[(*i as usize).min(MAX_COLORS - 1)] as char,
                }));
                s.push('\n');
            }
        }
        for t in &self.tags {
            s.push_str(&format!("tag {} {} {}\n", t.name.replace(char::is_whitespace, "_"), t.first, t.last));
        }
        s
    }

    pub fn load(path: impl AsRef<Path>) -> io::Result<SpriteArt> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path)?;
        SpriteArt::parse(&text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", path.display())))
    }

    /// Write the file (through a temporary file, so a crash never leaves half a picture behind).
    pub fn save(&self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        std::fs::write(&tmp, self.to_text())?;
        std::fs::rename(&tmp, path)
    }

    /// Check the picture is self-consistent (what `parse` guarantees; useful after editing it in code).
    pub fn validate(&self) -> Result<(), ArtError> {
        if self.w == 0 || self.h == 0 || self.w > MAX_SIDE || self.h > MAX_SIDE {
            return Err(err(0, format!("size {}x{} is outside 1..={MAX_SIDE}", self.w, self.h)));
        }
        if self.palette.len() > MAX_COLORS {
            return Err(err(0, "too many palette colours"));
        }
        if self.frames.is_empty() || self.frames.len() > MAX_FRAMES {
            return Err(err(0, "a picture needs between 1 and 1024 frames"));
        }
        for (i, f) in self.frames.iter().enumerate() {
            if f.px.len() != self.w * self.h {
                return Err(err(0, format!("frame {i} has {} pixels, expected {}", f.px.len(), self.w * self.h)));
            }
            if f.px.iter().flatten().any(|&c| c as usize >= self.palette.len()) {
                return Err(err(0, format!("frame {i} uses a colour that is not in the palette")));
            }
        }
        for t in &self.tags {
            if t.first > t.last || t.last >= self.frames.len() {
                return Err(err(0, format!("tag '{}' is out of range", t.name)));
            }
        }
        Ok(())
    }

    // ---- pixels ---------------------------------------------------------------------------------

    fn idx(&self, x: i32, y: i32) -> Option<usize> {
        (x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h).then(|| y as usize * self.w + x as usize)
    }

    /// The pixel at `(x, y)` of `frame`; `None` outside the picture too.
    pub fn get(&self, frame: usize, x: i32, y: i32) -> Px {
        self.idx(x, y).and_then(|i| self.frames.get(frame)?.px[i])
    }

    /// Set a pixel; positions outside the picture are ignored.
    pub fn set(&mut self, frame: usize, x: i32, y: i32, px: Px) {
        if let (Some(i), Some(f)) = (self.idx(x, y), self.frames.get_mut(frame)) {
            f.px[i] = px;
        }
    }

    /// The colour of a pixel, if it is not see-through.
    pub fn color_at(&self, frame: usize, x: i32, y: i32) -> Option<Rgb> {
        self.get(frame, x, y).and_then(|i| self.palette.get(i as usize).copied())
    }

    pub fn clear(&mut self, frame: usize) {
        if let Some(f) = self.frames.get_mut(frame) {
            f.px.fill(None);
        }
    }

    // ---- drawing --------------------------------------------------------------------------------

    /// A straight line (Bresenham), both ends included.
    pub fn line(&mut self, frame: usize, (x0, y0): (i32, i32), (x1, y1): (i32, i32), px: Px) {
        let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
        let (sx, sy) = (if x0 < x1 { 1 } else { -1 }, if y0 < y1 { 1 } else { -1 });
        let (mut x, mut y, mut e) = (x0, y0, dx + dy);
        loop {
            self.set(frame, x, y, px);
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * e;
            if e2 >= dy {
                e += dy;
                x += sx;
            }
            if e2 <= dx {
                e += dx;
                y += sy;
            }
        }
    }

    /// A rectangle between two corners (either order), outlined or filled.
    pub fn rect(&mut self, frame: usize, (ax, ay): (i32, i32), (bx, by): (i32, i32), filled: bool, px: Px) {
        let (x0, x1, y0, y1) = (ax.min(bx), ax.max(bx), ay.min(by), ay.max(by));
        for y in y0..=y1 {
            for x in x0..=x1 {
                if filled || x == x0 || x == x1 || y == y0 || y == y1 {
                    self.set(frame, x, y, px);
                }
            }
        }
    }

    /// The ellipse that fits the box between two corners, outlined or filled.
    pub fn ellipse(&mut self, frame: usize, (ax, ay): (i32, i32), (bx, by): (i32, i32), filled: bool, px: Px) {
        let (x0, x1, y0, y1) = (ax.min(bx), ax.max(bx), ay.min(by), ay.max(by));
        let (cx, cy) = ((x0 + x1) as f64 / 2.0, (y0 + y1) as f64 / 2.0);
        let (rx, ry) = ((x1 - x0 + 1) as f64 / 2.0, (y1 - y0 + 1) as f64 / 2.0);
        let inside = |x: i32, y: i32| {
            let (dx, dy) = ((x as f64 - cx) / rx, (y as f64 - cy) / ry);
            dx * dx + dy * dy <= 1.0
        };
        for y in y0..=y1 {
            for x in x0..=x1 {
                if inside(x, y) && (filled || ![(1, 0), (-1, 0), (0, 1), (0, -1)].iter().all(|(ox, oy)| inside(x + ox, y + oy))) {
                    self.set(frame, x, y, px);
                }
            }
        }
    }

    /// Paint over the connected area (up and down, left and right) of same-coloured pixels around `(x, y)`.
    pub fn flood_fill(&mut self, frame: usize, x: i32, y: i32, px: Px) {
        if self.idx(x, y).is_none() {
            return;
        }
        let target = self.get(frame, x, y);
        if target == px {
            return;
        }
        let mut stack = vec![(x, y)];
        while let Some((x, y)) = stack.pop() {
            if self.idx(x, y).is_none() || self.get(frame, x, y) != target {
                continue;
            }
            self.set(frame, x, y, px);
            stack.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
        }
    }

    // ---- whole-picture processing ---------------------------------------------------------------

    pub fn flip_h(&mut self, frame: usize) {
        let w = self.w;
        if let Some(f) = self.frames.get_mut(frame) {
            f.px.chunks_mut(w).for_each(|row| row.reverse());
        }
    }

    pub fn flip_v(&mut self, frame: usize) {
        let (w, h) = (self.w, self.h);
        if let Some(f) = self.frames.get_mut(frame) {
            for y in 0..h / 2 {
                for x in 0..w {
                    f.px.swap(y * w + x, (h - 1 - y) * w + x);
                }
            }
        }
    }

    /// Turn every frame a quarter turn clockwise (the picture's width and height swap).
    pub fn rotate_cw(&mut self) {
        let (w, h) = (self.w, self.h);
        for f in &mut self.frames {
            let mut out = vec![None; w * h];
            for y in 0..h {
                for x in 0..w {
                    out[x * h + (h - 1 - y)] = f.px[y * w + x];
                }
            }
            f.px = out;
        }
        (self.w, self.h) = (h, w);
    }

    pub fn rotate_ccw(&mut self) {
        for _ in 0..3 {
            self.rotate_cw();
        }
    }

    /// Slide a frame by `(dx, dy)` pixels. With `wrap` what leaves one edge comes back on the other.
    pub fn shift(&mut self, frame: usize, dx: i32, dy: i32, wrap: bool) {
        let (w, h) = (self.w as i32, self.h as i32);
        let Some(f) = self.frames.get_mut(frame) else { return };
        let old = f.px.clone();
        for y in 0..h {
            for x in 0..w {
                let (mut sx, mut sy) = (x - dx, y - dy);
                let px = if wrap {
                    sx = sx.rem_euclid(w);
                    sy = sy.rem_euclid(h);
                    old[(sy * w + sx) as usize]
                } else if (0..w).contains(&sx) && (0..h).contains(&sy) {
                    old[(sy * w + sx) as usize]
                } else {
                    None
                };
                f.px[(y * w + x) as usize] = px;
            }
        }
    }

    /// Change the canvas to `nw`×`nh` by stretching (nearest neighbour, so pixels stay crisp).
    pub fn resize(&mut self, nw: usize, nh: usize) {
        let (nw, nh) = (nw.clamp(1, MAX_SIDE), nh.clamp(1, MAX_SIDE));
        for f in &mut self.frames {
            let mut out = Vec::with_capacity(nw * nh);
            for y in 0..nh {
                for x in 0..nw {
                    out.push(f.px[(y * self.h / nh) * self.w + x * self.w / nw]);
                }
            }
            f.px = out;
        }
        (self.w, self.h) = (nw, nh);
    }

    /// Change the canvas size without stretching: the picture stays where it is (top-left corner fixed)
    /// and is cut off or padded with see-through pixels.
    pub fn resize_canvas(&mut self, nw: usize, nh: usize) {
        let (nw, nh) = (nw.clamp(1, MAX_SIDE), nh.clamp(1, MAX_SIDE));
        for f in &mut self.frames {
            let mut out = vec![None; nw * nh];
            for y in 0..nh.min(self.h) {
                for x in 0..nw.min(self.w) {
                    out[y * nw + x] = f.px[y * self.w + x];
                }
            }
            f.px = out;
        }
        (self.w, self.h) = (nw, nh);
    }

    /// Cut away the empty border all frames share. Returns the `(x, y)` that was removed from the top-left.
    pub fn trim(&mut self) -> (usize, usize) {
        let (mut x0, mut y0, mut x1, mut y1) = (self.w, self.h, 0, 0);
        for f in &self.frames {
            for y in 0..self.h {
                for x in 0..self.w {
                    if f.px[y * self.w + x].is_some() {
                        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
                    }
                }
            }
        }
        if x1 <= x0 || y1 <= y0 || (x0, y0, x1, y1) == (0, 0, self.w, self.h) {
            return (0, 0);
        }
        let (nw, nh) = (x1 - x0, y1 - y0);
        for f in &mut self.frames {
            let mut out = Vec::with_capacity(nw * nh);
            for y in y0..y1 {
                out.extend_from_slice(&f.px[y * self.w + x0..y * self.w + x1]);
            }
            f.px = out;
        }
        (self.w, self.h) = (nw, nh);
        (x0, y0)
    }

    /// Add `n` see-through pixels on every side (so [`outline`](Self::outline) has room).
    pub fn pad(&mut self, n: usize) {
        let (ow, oh) = (self.w, self.h);
        let (nw, nh) = ((ow + 2 * n).min(MAX_SIDE), (oh + 2 * n).min(MAX_SIDE));
        let off = ((nw - ow) / 2, (nh - oh) / 2);
        for f in &mut self.frames {
            let mut out = vec![None; nw * nh];
            for y in 0..oh {
                for x in 0..ow {
                    out[(y + off.1) * nw + x + off.0] = f.px[y * ow + x];
                }
            }
            f.px = out;
        }
        (self.w, self.h) = (nw, nh);
    }

    /// Draw a one-pixel outline in palette colour `color` around the shape in `frame`, on see-through
    /// pixels that touch it (up, down, left or right). Stays inside the canvas: `pad` first for room.
    pub fn outline(&mut self, frame: usize, color: u8) {
        let mut add = Vec::new();
        for y in 0..self.h as i32 {
            for x in 0..self.w as i32 {
                if self.get(frame, x, y).is_none() && [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|(ox, oy)| self.get(frame, x + ox, y + oy).is_some()) {
                    add.push((x, y));
                }
            }
        }
        for (x, y) in add {
            self.set(frame, x, y, Some(color));
        }
    }

    // ---- palette --------------------------------------------------------------------------------

    /// The palette index of `c`, adding it if there is room. `None` when the palette is full.
    pub fn add_color(&mut self, c: Rgb) -> Option<u8> {
        if let Some(i) = self.palette.iter().position(|&p| p == c) {
            return Some(i as u8);
        }
        (self.palette.len() < MAX_COLORS).then(|| {
            self.palette.push(c);
            (self.palette.len() - 1) as u8
        })
    }

    /// Make every pixel of colour `from` use colour `to` instead (in every frame).
    pub fn replace_color(&mut self, from: u8, to: u8) {
        for f in &mut self.frames {
            for p in f.px.iter_mut().filter(|p| **p == Some(from)) {
                *p = Some(to);
            }
        }
    }

    /// Recolour the palette itself (team colours, a damaged look, a night tint): every pixel follows.
    pub fn map_palette(&mut self, mut f: impl FnMut(Rgb) -> Rgb) {
        for c in &mut self.palette {
            *c = f(*c);
        }
    }

    /// Drop colours nothing uses and merge identical ones. Returns how many palette entries went away.
    pub fn compact_palette(&mut self) -> usize {
        let before = self.palette.len();
        let mut used = vec![false; before];
        for f in &self.frames {
            for &p in f.px.iter().flatten() {
                used[p as usize] = true;
            }
        }
        let mut new_pal: Vec<Rgb> = Vec::new();
        let mut map = vec![0u8; before];
        for (i, &c) in self.palette.iter().enumerate() {
            if !used[i] {
                continue;
            }
            let j = new_pal.iter().position(|&p| p == c).unwrap_or_else(|| {
                new_pal.push(c);
                new_pal.len() - 1
            });
            map[i] = j as u8;
        }
        for f in &mut self.frames {
            for p in f.px.iter_mut().flatten() {
                *p = map[*p as usize];
            }
        }
        self.palette = new_pal;
        before - self.palette.len()
    }

    /// Remove palette colour `i`: its pixels turn see-through, and later colours move down one.
    pub fn remove_color(&mut self, i: u8) {
        if i as usize >= self.palette.len() {
            return;
        }
        self.palette.remove(i as usize);
        for f in &mut self.frames {
            for p in &mut f.px {
                *p = match *p {
                    Some(c) if c == i => None,
                    Some(c) if c > i => Some(c - 1),
                    other => other,
                };
            }
        }
    }

    // ---- frames ---------------------------------------------------------------------------------

    /// Insert a copy of `frame` after it (or a blank frame when `copy` is false). Returns the new index.
    pub fn add_frame(&mut self, frame: usize, copy: bool) -> Option<usize> {
        if self.frames.len() >= MAX_FRAMES || frame >= self.frames.len() {
            return None;
        }
        let new = if copy { self.frames[frame].clone() } else { Frame { ms: self.frames[frame].ms, px: vec![None; self.w * self.h] } };
        let at = frame + 1;
        self.frames.insert(at, new);
        for t in &mut self.tags {
            if t.first >= at {
                t.first += 1;
            }
            if t.last >= at {
                t.last += 1;
            }
        }
        Some(at)
    }

    /// Delete a frame (the last one cannot be deleted). Tags shrink or vanish to match.
    pub fn remove_frame(&mut self, frame: usize) -> bool {
        if self.frames.len() <= 1 || frame >= self.frames.len() {
            return false;
        }
        self.frames.remove(frame);
        self.tags.retain_mut(|t| {
            if frame < t.first {
                t.first -= 1;
                t.last -= 1;
            } else if frame <= t.last {
                if t.first == t.last {
                    return false; // the tag's only frame went away
                }
                t.last -= 1;
            }
            true
        });
        true
    }

    // ---- turning pictures into pixels and back --------------------------------------------------

    /// `w * h * 4` bytes of RGBA for one frame.
    pub fn to_rgba(&self, frame: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.w * self.h * 4);
        for p in &self.frames[frame.min(self.frames.len() - 1)].px {
            match p.and_then(|i| self.palette.get(i as usize)) {
                Some(c) => out.extend_from_slice(&[c.0, c.1, c.2, 255]),
                None => out.extend_from_slice(&[0, 0, 0, 0]),
            }
        }
        out
    }

    /// All frames side by side in a grid `cols` wide (`0` = one row). Returns `(width, height, rgba)`.
    pub fn sheet_rgba(&self, cols: usize) -> (usize, usize, Vec<u8>) {
        let n = self.frames.len();
        let cols = if cols == 0 { n } else { cols.min(n) };
        let rows = n.div_ceil(cols);
        let (sw, sh) = (cols * self.w, rows * self.h);
        let mut out = vec![0u8; sw * sh * 4];
        for i in 0..n {
            let src = self.to_rgba(i);
            let (ox, oy) = ((i % cols) * self.w, (i / cols) * self.h);
            for y in 0..self.h {
                let d = ((oy + y) * sw + ox) * 4;
                out[d..d + self.w * 4].copy_from_slice(&src[y * self.w * 4..(y + 1) * self.w * 4]);
            }
        }
        (sw, sh, out)
    }

    /// Build a picture from RGBA pixels laid out as a sheet of `cell_w`×`cell_h` frames (read left to right,
    /// top to bottom; empty cells at the end are dropped). Pixels under half-opaque turn see-through.
    /// Pictures with more than [`MAX_COLORS`] colours are reduced to fit.
    pub fn from_sheet(name: &str, w: usize, h: usize, rgba: &[u8], cell_w: usize, cell_h: usize) -> Result<SpriteArt, ArtError> {
        if rgba.len() != w * h * 4 {
            return Err(err(0, "the pixel data does not match the image size"));
        }
        if cell_w == 0 || cell_h == 0 || cell_w > MAX_SIDE || cell_h > MAX_SIDE || cell_w > w || cell_h > h || w % cell_w != 0 || h % cell_h != 0 {
            return Err(err(0, format!("frames of {cell_w}x{cell_h} do not tile a {w}x{h} image evenly")));
        }
        let (palette, px) = quantize(rgba);
        let (cols, rows) = (w / cell_w, h / cell_h);
        let mut frames = Vec::new();
        for r in 0..rows {
            for c in 0..cols {
                let mut f = Vec::with_capacity(cell_w * cell_h);
                for y in 0..cell_h {
                    let s = (r * cell_h + y) * w + c * cell_w;
                    f.extend_from_slice(&px[s..s + cell_w]);
                }
                frames.push(Frame { ms: 100, px: f });
            }
        }
        while frames.len() > 1 && frames.last().is_some_and(|f| f.px.iter().all(Option::is_none)) {
            frames.pop();
        }
        frames.truncate(MAX_FRAMES);
        let mut art = SpriteArt { name: name.to_string(), w: cell_w, h: cell_h, palette, frames, tags: Vec::new() };
        art.compact_palette();
        Ok(art)
    }

    /// Build a picture from already-separate RGBA frames (`(milliseconds, w*h*4 bytes)` each), keeping every frame.
    /// Colours are mapped exactly when there are at most [`MAX_COLORS`], otherwise reduced to fit.
    pub fn from_frames_rgba(name: &str, w: usize, h: usize, frames: &[(u32, Vec<u8>)]) -> Result<SpriteArt, ArtError> {
        if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
            return Err(err(0, format!("size {w}x{h} is outside 1..={MAX_SIDE}")));
        }
        if frames.is_empty() || frames.len() > MAX_FRAMES || frames.iter().any(|(_, f)| f.len() != w * h * 4) {
            return Err(err(0, "frames must be 1 to 1024 images of w*h*4 bytes"));
        }
        let all: Vec<u8> = frames.iter().flat_map(|(_, f)| f.iter().copied()).collect();
        let (palette, px) = quantize(&all);
        let frames = frames.iter().zip(px.chunks(w * h)).map(|((ms, _), p)| Frame { ms: (*ms).max(1), px: p.to_vec() }).collect();
        let mut art = SpriteArt { name: name.to_string(), w, h, palette, frames, tags: Vec::new() };
        art.compact_palette();
        Ok(art)
    }

    /// One image as one frame.
    pub fn from_rgba(name: &str, w: usize, h: usize, rgba: &[u8]) -> Result<SpriteArt, ArtError> {
        SpriteArt::from_sheet(name, w, h, rgba, w, h)
    }

    /// Import a PNG (8-bit; grey, RGB, palette, with or without alpha). With `cell` set the image is read as a
    /// sheet of frames that size (the usual "export sprite sheet" output of pixel editors, Aseprite included).
    pub fn from_png(name: &str, bytes: &[u8], cell: Option<(usize, usize)>) -> Result<SpriteArt, ArtError> {
        let (w, h, rgba) = crate::png::decode(bytes).map_err(|e| err(0, format!("png: {e}")))?;
        let (cw, ch) = cell.unwrap_or((w, h));
        SpriteArt::from_sheet(name, w, h, &rgba, cw, ch)
    }

    /// A PNG of all frames in a grid `cols` wide (`0` = one row).
    pub fn to_png(&self, cols: usize) -> Vec<u8> {
        let (w, h, rgba) = self.sheet_rgba(cols);
        crate::png::encode(w, h, &rgba)
    }
}

/// Map RGBA pixels to a palette and indices. Exact when there are at most [`MAX_COLORS`] opaque colours;
/// otherwise colours are bucketed ever more coarsely until they fit, each bucket becoming its average.
fn quantize(rgba: &[u8]) -> (Vec<Rgb>, Vec<Px>) {
    let opaque = |p: &[u8]| p[3] >= 128;
    let colors = |shift: u32| -> Vec<(Rgb, u64, [u64; 3])> {
        // (bucket key as Rgb, pixel count, channel sums); a small linear map is plenty for sprite-sized pictures.
        let mut v: Vec<(Rgb, u64, [u64; 3])> = Vec::new();
        for p in rgba.chunks_exact(4).filter(|p| opaque(p)) {
            let key = Rgb(p[0] >> shift, p[1] >> shift, p[2] >> shift);
            match v.iter_mut().find(|e| e.0 == key) {
                Some(e) => {
                    e.1 += 1;
                    for k in 0..3 {
                        e.2[k] += p[k] as u64;
                    }
                }
                None => v.push((key, 1, [p[0] as u64, p[1] as u64, p[2] as u64])),
            }
            if shift > 0 && v.len() > 4 * MAX_COLORS * 64 {
                break; // far too many to ever fit; the next coarser pass will do better
            }
        }
        v
    };
    let mut shift = 0;
    let mut buckets = colors(0);
    while buckets.len() > MAX_COLORS && shift < 8 {
        shift += 1;
        buckets = colors(shift);
    }
    let palette: Vec<Rgb> = buckets.iter().map(|(_, n, s)| Rgb((s[0] / n) as u8, (s[1] / n) as u8, (s[2] / n) as u8)).collect();
    let px = rgba
        .chunks_exact(4)
        .map(|p| {
            if !opaque(p) {
                return None;
            }
            let key = Rgb(p[0] >> shift, p[1] >> shift, p[2] >> shift);
            buckets.iter().position(|e| e.0 == key).map(|i| i as u8)
        })
        .collect();
    (palette, px)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gem() -> SpriteArt {
        let text = "cspr 1\n; a comment\nname Gem\nsize 4 3\npalette\na #ff0000\nb #00ff00\nframe 80\n.aa.\nabba\n.aa.\nframe\n....\n.bb.\n....\ntag spin 0 1\n";
        SpriteArt::parse(text).unwrap()
    }

    #[test]
    fn parses_and_round_trips() {
        let a = gem();
        assert_eq!((a.name.as_str(), a.w, a.h, a.frames.len()), ("Gem", 4, 3, 2));
        assert_eq!(a.frames[0].ms, 80);
        assert_eq!(a.frames[1].ms, 100); // default
        assert_eq!(a.get(0, 1, 0), Some(0));
        assert_eq!(a.get(0, 0, 0), None);
        assert_eq!(a.palette, vec![Rgb(255, 0, 0), Rgb(0, 255, 0)]);
        assert_eq!(a.tags, vec![Tag { name: "spin".into(), first: 0, last: 1 }]);
        let b = SpriteArt::parse(&a.to_text()).unwrap();
        assert_eq!(a, b);
        assert_eq!(b.to_text(), a.to_text(), "writing is stable");
        a.validate().unwrap();
    }

    #[test]
    fn mistakes_are_reported_with_their_line() {
        let e = |t: &str| SpriteArt::parse(t).unwrap_err();
        assert!(e("").msg.contains("empty"));
        assert!(e("png 1\n").msg.contains("not a Cstlo sprite file"));
        assert!(e("cspr 9\n").msg.contains("version 9"));
        assert!(e("cspr 1\nframe\n").msg.contains("size"));
        let bad_row = e("cspr 1\nsize 3 1\npalette\na #fff\nframe\naaaa\n");
        assert_eq!(bad_row.line, 6);
        assert!(bad_row.msg.contains("4 pixels"));
        let bad_sym = e("cspr 1\nsize 2 1\npalette\na #fff\nframe\nax\n");
        assert!(bad_sym.msg.contains("'x'"), "{bad_sym}");
        assert!(e("cspr 1\nsize 1 1\npalette\na #fff\na #000\n").msg.contains("twice"));
        assert!(e("cspr 1\nsize 1 1\npalette\na #xyz\n").msg.contains("not a colour"));
        assert!(e("cspr 1\nsize 1 1\npalette\na #fff\nframe\na\ntag t 0 3\n").msg.contains("tag 't'"));
        assert!(e("cspr 1\nsize 1 2\npalette\na #fff\nframe\na\n").msg.contains("2 rows"));
    }

    #[test]
    fn custom_symbols_are_normalised_on_save() {
        let a = SpriteArt::parse("cspr 1\nsize 2 1\npalette\nX #102030\nQ #ffffff\nframe\nXQ\n").unwrap();
        assert!(a.to_text().contains("frame 100\n01\n"));
    }

    #[test]
    fn hex_colours() {
        assert_eq!(parse_hex("#d6a830"), Some(Rgb(214, 168, 48)));
        assert_eq!(parse_hex("fff"), Some(Rgb(255, 255, 255)));
        assert_eq!(parse_hex("#12"), None);
        assert_eq!(parse_hex("#gg0000"), None);
        assert_eq!(hex(Rgb(1, 2, 255)), "#0102ff");
    }

    #[test]
    fn drawing_shapes() {
        let mut a = SpriteArt::new("t", 8, 8);
        a.line(0, (0, 0), (7, 7), Some(1));
        assert!((0..8).all(|i| a.get(0, i, i) == Some(1)));
        a.line(0, (7, 0), (0, 0), Some(2)); // reversed, horizontal
        assert!((0..8).all(|i| a.get(0, i, 0) == Some(2)));
        a.clear(0);
        a.rect(0, (5, 5), (2, 2), false, Some(3));
        assert_eq!(a.get(0, 2, 2), Some(3));
        assert_eq!(a.get(0, 3, 3), None, "hollow");
        a.rect(0, (2, 2), (5, 5), true, Some(3));
        assert_eq!(a.get(0, 3, 3), Some(3));
        a.set(0, 99, 99, Some(1)); // out of range is ignored
        a.clear(0);
        a.ellipse(0, (0, 0), (7, 7), true, Some(1));
        let filled = a.frames[0].px.iter().flatten().count();
        a.clear(0);
        a.ellipse(0, (0, 0), (7, 7), false, Some(1));
        let ring = a.frames[0].px.iter().flatten().count();
        assert!(ring > 12 && ring < filled && filled > 40, "ring {ring} filled {filled}");
        assert_eq!(a.get(0, 3, 3), None, "ring is hollow");
        assert_eq!(a.get(0, 0, 0), None, "corner is outside a circle");
    }

    #[test]
    fn flood_fill_stops_at_walls() {
        let mut a = SpriteArt::new("t", 6, 1);
        a.set(0, 3, 0, Some(1));
        a.flood_fill(0, 0, 0, Some(2));
        assert_eq!(a.frames[0].px, vec![Some(2), Some(2), Some(2), Some(1), None, None]);
        a.flood_fill(0, 0, 0, Some(2)); // same colour: nothing to do
        a.flood_fill(0, 99, 0, Some(2)); // outside
    }

    #[test]
    fn flips_rotations_and_shifts() {
        let mut a = SpriteArt::parse("cspr 1\nsize 3 2\npalette\na #fff\nb #000\nframe\nab.\n..a\n").unwrap();
        a.flip_h(0);
        assert_eq!(a.to_text().lines().skip(7).take(2).collect::<Vec<_>>(), [".10", "0.."]);
        a.flip_h(0);
        a.flip_v(0);
        assert_eq!(a.get(0, 2, 0), Some(0));
        a.flip_v(0);
        let orig = a.clone();
        a.rotate_cw();
        assert_eq!((a.w, a.h), (2, 3));
        assert_eq!(a.get(0, 1, 0), Some(0), "top-left 'a' goes to top-right");
        a.rotate_ccw();
        assert_eq!(a, orig);
        for _ in 0..4 {
            a.rotate_cw();
        }
        assert_eq!(a, orig);
        a.shift(0, 1, 0, true);
        assert_eq!(a.get(0, 0, 0), None);
        assert_eq!(a.get(0, 1, 0), Some(0));
        assert_eq!(a.get(0, 2, 0), Some(1));
        a.shift(0, 1, 0, false);
        assert_eq!(a.get(0, 0, 0), None);
        assert_eq!(a.get(0, 2, 0), Some(0));
    }

    #[test]
    fn resize_trim_pad_outline() {
        let mut a = SpriteArt::new("t", 2, 2);
        a.set(0, 0, 0, Some(1));
        a.resize(4, 4);
        assert_eq!(a.frames[0].px.iter().flatten().count(), 4, "one pixel became a 2x2 block");
        a.resize_canvas(6, 6);
        assert_eq!((a.w, a.h), (6, 6));
        assert_eq!(a.get(0, 1, 1), Some(1));
        assert_eq!(a.trim(), (0, 0));
        assert_eq!((a.w, a.h), (2, 2));
        a.pad(1);
        assert_eq!((a.w, a.h), (4, 4));
        assert_eq!(a.get(0, 1, 1), Some(1));
        a.outline(0, 3);
        assert_eq!(a.get(0, 0, 1), Some(3));
        assert_eq!(a.get(0, 3, 1), Some(3));
        assert_eq!(a.get(0, 0, 0), None, "corners are not touching: no outline there");
        let mut blank = SpriteArt::new("b", 3, 3);
        assert_eq!(blank.trim(), (0, 0));
        assert_eq!((blank.w, blank.h), (3, 3), "an empty picture is left alone");
    }

    #[test]
    fn palette_editing() {
        let mut a = SpriteArt::new("t", 2, 1);
        let n = a.palette.len();
        assert_eq!(a.add_color(a.palette[3]), Some(3), "existing colours are reused");
        let new = a.add_color(Rgb(1, 2, 3)).unwrap();
        assert_eq!(new as usize, n);
        a.set(0, 0, 0, Some(new));
        a.set(0, 1, 0, Some(5));
        a.replace_color(5, new);
        assert_eq!(a.get(0, 1, 0), Some(new));
        a.map_palette(|c| Rgb(c.2, c.1, c.0));
        assert_eq!(a.palette[new as usize], Rgb(3, 2, 1));
        let removed = a.compact_palette();
        assert_eq!(removed, n + 1 - 1);
        assert_eq!(a.palette, vec![Rgb(3, 2, 1)]);
        assert_eq!(a.frames[0].px, vec![Some(0), Some(0)]);
        let mut b = SpriteArt::new("t", 3, 1);
        b.set(0, 0, 0, Some(1));
        b.set(0, 1, 0, Some(2));
        b.set(0, 2, 0, Some(3));
        b.remove_color(2);
        assert_eq!(b.frames[0].px, vec![Some(1), None, Some(2)]);
        while b.add_color(Rgb(b.palette.len() as u8, 9, 9)).is_some() {}
        assert_eq!(b.palette.len(), MAX_COLORS);
        a.validate().unwrap();
        b.validate().unwrap();
    }

    #[test]
    fn frames_and_tags_follow_edits() {
        let mut a = SpriteArt::new("t", 2, 2);
        a.add_frame(0, false);
        a.add_frame(1, false);
        a.add_frame(2, false); // 4 frames
        a.tags.push(Tag { name: "all".into(), first: 0, last: 3 });
        a.tags.push(Tag { name: "tail".into(), first: 2, last: 3 });
        assert_eq!(a.add_frame(0, true), Some(1));
        assert_eq!((a.tags[0].last, a.tags[1].first), (4, 3), "inserting before a tag pushes it along");
        assert!(a.remove_frame(1));
        assert_eq!((a.tags[0].last, a.tags[1].first, a.tags[1].last), (3, 2, 3));
        a.validate().unwrap();
        while a.remove_frame(0) {}
        assert_eq!(a.frames.len(), 1);
        assert!(a.tags.iter().all(|t| t.last < 1));
        a.validate().unwrap();
    }

    #[test]
    fn rgba_sheet_round_trip() {
        let mut a = SpriteArt::new("t", 3, 2);
        a.add_frame(0, false);
        a.set(0, 0, 0, Some(4));
        a.set(1, 2, 1, Some(9));
        let (w, h, rgba) = a.sheet_rgba(0);
        assert_eq!((w, h), (6, 2));
        let back = SpriteArt::from_sheet("t", w, h, &rgba, 3, 2).unwrap();
        assert_eq!(back.frames.len(), 2);
        assert_eq!(back.color_at(0, 0, 0), Some(a.palette[4]));
        assert_eq!(back.color_at(1, 2, 1), Some(a.palette[9]));
        assert_eq!(back.get(0, 1, 1), None);
        assert_eq!(back.palette.len(), 2, "only used colours are kept");
        // A grid with the frames stacked in two columns reads the same cells.
        let (w2, h2, grid) = a.sheet_rgba(1);
        assert_eq!((w2, h2), (3, 4));
        assert_eq!(SpriteArt::from_sheet("t", w2, h2, &grid, 3, 2).unwrap().frames.len(), 2);
        assert!(SpriteArt::from_sheet("t", w, h, &rgba, 4, 2).is_err());
        assert!(SpriteArt::from_sheet("t", w, h, &rgba[1..], 3, 2).is_err());
    }

    #[test]
    fn too_many_colours_are_reduced_to_fit() {
        let mut rgba = Vec::new();
        for i in 0..200u32 {
            rgba.extend_from_slice(&[(i * 5 % 256) as u8, (i * 11 % 256) as u8, (i * 3 % 256) as u8, 255]);
        }
        rgba.extend_from_slice(&[9, 9, 9, 40]); // mostly transparent
        let a = SpriteArt::from_rgba("many", 201, 1, &rgba).unwrap();
        assert!(a.palette.len() <= MAX_COLORS && a.palette.len() > 8, "{}", a.palette.len());
        assert_eq!(a.get(0, 200, 0), None);
        assert!(a.get(0, 0, 0).is_some());
        a.validate().unwrap();
    }

    #[test]
    fn save_and_load_through_a_file() {
        let dir = std::env::temp_dir().join(format!("cspr-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("gem.cspr");
        let a = gem();
        a.save(&path).unwrap();
        assert!(!dir.join("gem.cspr.tmp").exists());
        assert_eq!(SpriteArt::load(&path).unwrap(), a);
        std::fs::write(&path, "nonsense").unwrap();
        let e = SpriteArt::load(&path).unwrap_err();
        assert!(e.to_string().contains("gem.cspr") && e.to_string().contains("not a Cstlo sprite file"), "{e}");
        std::fs::remove_dir_all(&dir).ok();
    }
}
