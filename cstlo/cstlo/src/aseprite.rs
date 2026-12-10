//! A reader for Aseprite's own `.aseprite` / `.ase` files, so art made in Aseprite works directly.
//!
//! It follows the published file spec (<https://github.com/aseprite/aseprite/blob/main/docs/ase-file-specs.md>)
//! and is checked pixel for pixel against images rendered by Aseprite itself (see `tests/aseprite_files.rs`).
//!
//! What comes across: every frame, flattened from its visible layers (groups, layer and cel opacity, all 19 blend
//! modes, linked cels, tilemap layers, RGBA / grayscale / indexed colour, the "background" layer); frame lengths; tags (their name and
//! frame range). What does not: slices, user data, and a tag's play direction
//! (forward / reverse / ping-pong): the game loops the tag forwards. Semi-transparent pixels become solid or see-through
//! (alpha 128 or more is solid), and a picture with more than 62 colours is reduced to 62.
//! Use [`decode`] for the flattened RGBA frames, or [`SpriteArt::from_aseprite`] to get a picture.

use crate::art::{ArtError, SpriteArt, Tag, MAX_FRAMES, MAX_SIDE};

const FILE_MAGIC: u16 = 0xA5E0;
const FRAME_MAGIC: u16 = 0xF1FA;

/// Does this look like an Aseprite file? (Checks the magic number only.)
pub fn is_aseprite(bytes: &[u8]) -> bool {
    bytes.len() >= 128 && u16::from_le_bytes([bytes[4], bytes[5]]) == FILE_MAGIC
}

/// A tag as stored in the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AseTag {
    pub name: String,
    pub from: usize,
    pub to: usize,
    /// 0 forward, 1 reverse, 2 ping-pong, 3 ping-pong reverse.
    pub direction: u8,
}

/// A file read and flattened: one RGBA image per frame.
#[derive(Clone, Debug)]
pub struct AseImage {
    pub w: usize,
    pub h: usize,
    /// `(milliseconds, w*h*4 bytes of RGBA)` for each frame.
    pub frames: Vec<(u32, Vec<u8>)>,
    pub tags: Vec<AseTag>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Rgba,
    Gray,
    Indexed,
}

struct Layer {
    visible: bool,
    /// Layer type: 0 image, 1 group, 2 tilemap.
    kind: u16,
    level: u16,
    blend: u16,
    opacity: u8,
    background: bool,
    reference: bool,
    /// For a tilemap layer: the id of its tileset.
    tileset: u32,
}

struct Tileset {
    w: usize,
    h: usize,
    count: usize,
    /// Tile id 0 is the empty tile.
    zero_empty: bool,
    /// `w * (h * count)` pixels in the file's pixel format, the tiles stacked top to bottom.
    raw: Vec<u8>,
}

struct Cel {
    layer: usize,
    x: i32,
    y: i32,
    opacity: u8,
    z: i16,
    w: usize,
    h: usize,
    /// Decoded straight into RGBA once the palette is known; until then the raw bytes of the file's pixel format.
    raw: Vec<u8>,
}

struct Reader<'a> {
    d: &'a [u8],
    p: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.p.checked_add(n).filter(|&e| e <= self.d.len()).ok_or("the file ends too soon")?;
        let s = &self.d[self.p..end];
        self.p = end;
        Ok(s)
    }
    fn skip(&mut self, n: usize) -> Result<(), String> {
        self.take(n).map(|_| ())
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn i16(&mut self) -> Result<i16, String> {
        Ok(i16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn string(&mut self) -> Result<String, String> {
        let n = self.u16()? as usize;
        Ok(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
}

/// Read an Aseprite file and flatten each frame into RGBA.
pub fn decode(bytes: &[u8]) -> Result<AseImage, String> {
    if !is_aseprite(bytes) {
        return Err("not an Aseprite file".into());
    }
    let mut r = Reader { d: bytes, p: 4 };
    r.skip(2)?; // magic, checked above
    let n_frames = r.u16()? as usize;
    let (w, h) = (r.u16()? as usize, r.u16()? as usize);
    let depth = r.u16()?;
    let flags = r.u32()?;
    let speed = r.u16()? as u32;
    r.skip(8)?;
    let transparent_index = r.u8()?;
    r.skip(3)?;
    r.skip(2)?; // number of colours (the palette chunk says it better)
    r.skip(2 + 4 + 4 + 84)?; // pixel ratio, grid, future use
    let mode = match depth {
        32 => Mode::Rgba,
        16 => Mode::Gray,
        8 => Mode::Indexed,
        d => return Err(format!("unsupported colour depth {d}")),
    };
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return Err(format!("unsupported picture size {w}x{h}"));
    }
    if n_frames == 0 {
        return Err("the file has no frames".into());
    }
    let layer_opacity_valid = flags & 1 != 0;

    let mut layers: Vec<Layer> = Vec::new();
    let mut palette: Vec<[u8; 4]> = vec![[0, 0, 0, 255]; 256];
    let mut new_palette = false;
    let mut tilesets: std::collections::HashMap<u32, Tileset> = std::collections::HashMap::new();
    let mut tags = Vec::new();
    let mut durations = Vec::new();
    // cels[frame] in file order; a linked cel is resolved on the spot to a copy of the earlier one.
    let mut cels: Vec<Vec<Cel>> = Vec::new();

    for fi in 0..n_frames {
        let frame_start = r.p;
        let frame_bytes = r.u32()? as usize;
        if r.u16()? != FRAME_MAGIC {
            return Err(format!("frame {fi} has a bad header"));
        }
        let old_chunks = r.u16()? as usize;
        let ms = r.u16()? as u32;
        r.skip(2)?;
        let new_chunks = r.u32()? as usize;
        let n_chunks = if new_chunks != 0 { new_chunks } else if old_chunks == 0xFFFF { 0 } else { old_chunks };
        durations.push(if ms == 0 { if speed == 0 { 100 } else { speed } } else { ms });
        let frame_end = frame_start.checked_add(frame_bytes).filter(|&e| e <= bytes.len() && frame_bytes >= 16).ok_or("a frame runs past the end of the file")?;
        let mut here: Vec<Cel> = Vec::new();

        for _ in 0..n_chunks {
            let chunk_start = r.p;
            let size = r.u32()? as usize;
            let kind = r.u16()?;
            if size < 6 || chunk_start + size > frame_end {
                return Err("a chunk runs past the end of its frame".into());
            }
            let mut c = Reader { d: &bytes[..chunk_start + size], p: r.p };
            match kind {
                0x2004 => {
                    let flags = c.u16()?;
                    let kind = c.u16()?;
                    let level = c.u16()?;
                    c.skip(4)?;
                    let blend = c.u16()?;
                    let opacity = c.u8()?;
                    c.skip(3)?;
                    c.string()?;
                    let tileset = if kind == 2 { c.u32()? } else { 0 };
                    layers.push(Layer {
                        visible: flags & 1 != 0,
                        kind,
                        level,
                        blend,
                        opacity: if layer_opacity_valid { opacity } else { 255 },
                        background: flags & 8 != 0,
                        reference: flags & 64 != 0,
                        tileset,
                    });
                }
                0x2005 => {
                    let layer = c.u16()? as usize;
                    let (x, y) = (c.i16()? as i32, c.i16()? as i32);
                    let opacity = c.u8()?;
                    let cel_type = c.u16()?;
                    let z = c.i16()?;
                    c.skip(5)?;
                    let bpp = match mode {
                        Mode::Rgba => 4,
                        Mode::Gray => 2,
                        Mode::Indexed => 1,
                    };
                    match cel_type {
                        0 | 2 => {
                            let (cw, ch) = (c.u16()? as usize, c.u16()? as usize);
                            let want = cw * ch * bpp;
                            let raw = if cel_type == 0 {
                                c.take(want)?.to_vec()
                            } else {
                                let rest = &c.d[c.p..];
                                let out = crate::png::inflate(rest, want)?;
                                if out.len() < want {
                                    return Err("a cel's pixel data is shorter than its size says".into());
                                }
                                out[..want].to_vec()
                            };
                            here.push(Cel { layer, x, y, opacity, z, w: cw, h: ch, raw });
                        }
                        1 => {
                            let src_frame = c.u16()? as usize;
                            let from = cels.get(src_frame).and_then(|f| f.iter().find(|k| k.layer == layer)).ok_or("a linked cel points at a cel that does not exist")?;
                            here.push(Cel { layer, x, y, opacity, z, w: from.w, h: from.h, raw: from.raw.clone() });
                        }
                        3 => {
                            let (tw, th) = (c.u16()? as usize, c.u16()? as usize);
                            let bits = c.u16()?;
                            let (id_mask, xflip, yflip, diag) = (c.u32()?, c.u32()?, c.u32()?, c.u32()?);
                            c.skip(10)?;
                            if bits != 32 {
                                return Err(format!("unsupported tilemap size ({bits} bits per tile)"));
                            }
                            let tiles = crate::png::inflate(&c.d[c.p..], tw * th * 4)?;
                            if tiles.len() < tw * th * 4 {
                                return Err("a tilemap's data is shorter than its size says".into());
                            }
                            let set = layers.get(layer).and_then(|l| tilesets.get(&l.tileset)).ok_or("a tilemap uses a tileset that is not in the file")?;
                            let (pw, ph) = (tw * set.w, th * set.h);
                            if pw * ph > 64 << 20 {
                                return Err("a tilemap is too big".into());
                            }
                            let mut raw = vec![0u8; pw * ph * bpp];
                            // An empty pixel: see-through in RGBA and grey; the transparent index when indexed.
                            if mode == Mode::Indexed {
                                raw.fill(transparent_index);
                            }
                            for ty in 0..th {
                                for tx in 0..tw {
                                    let v = u32::from_le_bytes(tiles[(ty * tw + tx) * 4..][..4].try_into().unwrap());
                                    let id = (v & id_mask) as usize;
                                    if (id == 0 && set.zero_empty) || id >= set.count {
                                        continue;
                                    }
                                    for py in 0..set.h {
                                        for px in 0..set.w {
                                            let (mut sx, mut sy) = (px, py);
                                            if v & diag != 0 {
                                                if set.w != set.h {
                                                    continue;
                                                }
                                                (sx, sy) = (sy, sx);
                                            }
                                            if v & xflip != 0 {
                                                sx = set.w - 1 - sx;
                                            }
                                            if v & yflip != 0 {
                                                sy = set.h - 1 - sy;
                                            }
                                            let from = ((id * set.h + sy) * set.w + sx) * bpp;
                                            let to = ((ty * set.h + py) * pw + tx * set.w + px) * bpp;
                                            raw[to..to + bpp].copy_from_slice(&set.raw[from..from + bpp]);
                                        }
                                    }
                                }
                            }
                            here.push(Cel { layer, x, y, opacity, z, w: pw, h: ph, raw });
                        }
                        _ => {}
                    }
                }
                0x2023 => {
                    let (id, flags, count) = (c.u32()?, c.u32()?, c.u32()? as usize);
                    let (tw, th) = (c.u16()? as usize, c.u16()? as usize);
                    c.skip(2 + 14)?;
                    c.string()?;
                    if flags & 1 != 0 {
                        c.skip(8)?; // link to an external file
                    }
                    if flags & 2 != 0 && tw > 0 && th > 0 && count <= 65536 {
                        let len = c.u32()? as usize;
                        let bpp = match mode {
                            Mode::Rgba => 4,
                            Mode::Gray => 2,
                            Mode::Indexed => 1,
                        };
                        let want = tw * th * count * bpp;
                        let raw = crate::png::inflate(c.take(len)?, want)?;
                        if raw.len() < want {
                            return Err("a tileset's pixel data is shorter than its size says".into());
                        }
                        tilesets.insert(id, Tileset { w: tw, h: th, count, zero_empty: flags & 4 != 0, raw });
                    }
                }
                0x2018 => {
                    let n = c.u16()?;
                    c.skip(8)?;
                    for _ in 0..n {
                        let (from, to) = (c.u16()? as usize, c.u16()? as usize);
                        let direction = c.u8()?;
                        c.skip(2 + 6 + 3 + 1)?;
                        let name = c.string()?;
                        tags.push(AseTag { name, from, to, direction });
                    }
                }
                0x2019 => {
                    new_palette = true;
                    let size = c.u32()? as usize;
                    let (first, last) = (c.u32()? as usize, c.u32()? as usize);
                    c.skip(8)?;
                    if size > 65536 || last >= size || first > last {
                        return Err("the palette chunk is damaged".into());
                    }
                    if palette.len() < size {
                        palette.resize(size, [0, 0, 0, 255]);
                    }
                    for i in first..=last {
                        let flags = c.u16()?;
                        let b = c.take(4)?;
                        palette[i] = [b[0], b[1], b[2], b[3]];
                        if flags & 1 != 0 {
                            c.string()?;
                        }
                    }
                }
                0x0004 | 0x0011 if !new_palette => {
                    // The old palette chunks (only used when there is no 0x2019 chunk).
                    let packets = c.u16()?;
                    let mut at = 0usize;
                    for _ in 0..packets {
                        at += c.u8()? as usize;
                        let n = match c.u8()? {
                            0 => 256,
                            n => n as usize,
                        };
                        for _ in 0..n {
                            let b = c.take(3)?;
                            let f = |v: u8| if kind == 0x0011 { (v << 2) | (v >> 4) } else { v };
                            if at < palette.len() {
                                palette[at] = [f(b[0]), f(b[1]), f(b[2]), 255];
                            }
                            at += 1;
                        }
                    }
                }
                _ => {} // colour profile, user data, slices, tilesets, external files ...
            }
            r.p = chunk_start + size;
        }
        r.p = frame_end;
        cels.push(here);
    }

    // Layer visibility includes the groups a layer sits in.
    let mut group_visible: Vec<bool> = Vec::new();
    let effective: Vec<bool> = layers
        .iter()
        .map(|l| {
            let lvl = l.level as usize;
            group_visible.truncate(lvl);
            let parent = lvl == 0 || group_visible.get(lvl - 1).copied().unwrap_or(true);
            let vis = l.visible && parent;
            if l.kind == 1 {
                group_visible.push(vis);
            }
            vis
        })
        .collect();

    let mut frames = Vec::with_capacity(n_frames);
    for (fi, frame_cels) in cels.iter().enumerate() {
        let mut order: Vec<&Cel> = frame_cels.iter().filter(|c| layers.get(c.layer).is_some_and(|l| effective[c.layer] && (l.kind == 0 || l.kind == 2) && !l.reference)).collect();
        order.sort_by_key(|c| (c.layer as i32 + c.z as i32, c.z));
        let mut canvas = vec![[0u8; 4]; w * h];
        for cel in order {
            let layer = &layers[cel.layer];
            let opacity = mul_un8(cel.opacity as i32, layer.opacity as i32) as u8;
            for cy in 0..cel.h {
                let y = cel.y + cy as i32;
                if y < 0 || y >= h as i32 {
                    continue;
                }
                for cx in 0..cel.w {
                    let x = cel.x + cx as i32;
                    if x < 0 || x >= w as i32 {
                        continue;
                    }
                    let src = match mode {
                        Mode::Rgba => {
                            let i = (cy * cel.w + cx) * 4;
                            [cel.raw[i], cel.raw[i + 1], cel.raw[i + 2], cel.raw[i + 3]]
                        }
                        Mode::Gray => {
                            let i = (cy * cel.w + cx) * 2;
                            [cel.raw[i], cel.raw[i], cel.raw[i], cel.raw[i + 1]]
                        }
                        Mode::Indexed => {
                            let idx = cel.raw[cy * cel.w + cx];
                            if idx == transparent_index && !layer.background {
                                [0, 0, 0, 0]
                            } else {
                                palette.get(idx as usize).copied().unwrap_or([0, 0, 0, 0])
                            }
                        }
                    };
                    let dst = &mut canvas[y as usize * w + x as usize];
                    *dst = blend(*dst, src, opacity, layer.blend);
                }
            }
        }
        let rgba: Vec<u8> = canvas.iter().flatten().copied().collect();
        frames.push((durations[fi], rgba));
    }
    Ok(AseImage { w, h, frames, tags })
}

// ---- compositing ---------------------------------------------------------------------------------
//
// Aseprite blends in 8-bit integers, with its own rounding and its own recipe for how a blend mode meets
// transparency. To match what Aseprite shows, this does the same sums (checked against images Aseprite rendered).

type P = [i32; 4];

/// `a * b / 255`, rounded the way Aseprite does (also fine for a negative `a`).
fn mul_un8(a: i32, b: i32) -> i32 {
    let t = a * b + 0x80;
    ((t >> 8) + t) >> 8
}

fn div_un8(a: i32, b: i32) -> i32 {
    (a * 255 + b / 2) / b
}

fn blend8(back: i32, src: i32, t: i32) -> i32 {
    back + mul_un8(src - back, t)
}

/// `src` over `back`, `opacity` 0..255.
fn normal(back: P, src: P, opacity: i32) -> P {
    if back[3] == 0 {
        return [src[0], src[1], src[2], mul_un8(src[3], opacity)];
    }
    if src[3] == 0 {
        return back;
    }
    let sa = mul_un8(src[3], opacity);
    let ra = sa + back[3] - mul_un8(back[3], sa);
    let ch = |b: i32, s: i32| b + ((s - b) * sa) / ra;
    [ch(back[0], src[0]), ch(back[1], src[1]), ch(back[2], src[2]), ra]
}

/// Linear mix of two pixels, `opacity` 0..255 of `src`.
fn merge(back: P, src: P, opacity: i32) -> P {
    let rgb = if back[3] == 0 {
        [src[0], src[1], src[2]]
    } else if src[3] == 0 {
        [back[0], back[1], back[2]]
    } else {
        [blend8(back[0], src[0], opacity), blend8(back[1], src[1], opacity), blend8(back[2], src[2], opacity)]
    };
    let a = blend8(back[3], src[3], opacity);
    if a == 0 {
        [0, 0, 0, 0]
    } else {
        [rgb[0], rgb[1], rgb[2], a]
    }
}

/// How the other blend modes treat a backdrop that is partly see-through: `f` makes the blended pixel, which is
/// then mixed with the plain result by how opaque the backdrop and the source are.
fn blender(back: P, src: P, opacity: i32, f: impl Fn(P, P, i32) -> P) -> P {
    if back[3] == 0 {
        return normal(back, src, opacity);
    }
    let plain = normal(back, src, opacity);
    let blended = f(back, src, opacity);
    let mixed = merge(plain, blended, back[3]);
    let src_alpha = mul_un8(src[3], opacity);
    merge(mixed, blended, mul_un8(back[3], src_alpha))
}

/// A blend mode that works on each colour channel separately.
fn per_channel(back: P, src: P, opacity: i32, f: impl Fn(i32, i32) -> i32) -> P {
    normal(back, [f(back[0], src[0]), f(back[1], src[1]), f(back[2], src[2]), src[3]], opacity)
}

fn hard_light(b: i32, s: i32) -> i32 {
    let screen = |b: i32, s: i32| b + s - mul_un8(b, s);
    if s < 128 { mul_un8(b, s << 1) } else { screen(b, (s << 1) - 255) }
}

fn soft_light(b: i32, s: i32) -> i32 {
    let (b, s) = (b as f64 / 255.0, s as f64 / 255.0);
    let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() };
    let r = if s <= 0.5 { b - (1.0 - 2.0 * s) * b * (1.0 - b) } else { b + (2.0 * s - 1.0) * (d - b) };
    (r * 255.0 + 0.5) as i32
}

fn lum(c: [f64; 3]) -> f64 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

fn sat(c: [f64; 3]) -> f64 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

fn clip_color(mut c: [f64; 3]) -> [f64; 3] {
    let l = lum(c);
    let (n, x) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    if n < 0.0 {
        c = c.map(|v| l + ((v - l) * l) / (l - n));
    }
    if x > 1.0 {
        c = c.map(|v| l + ((v - l) * (1.0 - l)) / (x - l));
    }
    c
}

fn set_lum(c: [f64; 3], l: f64) -> [f64; 3] {
    let d = l - lum(c);
    clip_color([c[0] + d, c[1] + d, c[2] + d])
}

/// Which channel is the smallest, middle and largest. Aseprite's own tie-breaking, kept as it is so results match.
fn rank(c: [f64; 3]) -> (usize, usize, usize) {
    let (r, g, b) = (c[0], c[1], c[2]);
    let min = if r < g.min(b) { 0 } else if g < b { 1 } else { 2 };
    let max = if r > g.max(b) { 0 } else if g > b { 1 } else { 2 };
    let mid = if r > g {
        if g > b { 1 } else if r > b { 2 } else { 0 }
    } else if g > b {
        if b > r { 2 } else { 0 }
    } else {
        1
    };
    (min, mid, max)
}

fn set_sat(c: [f64; 3], s: f64) -> [f64; 3] {
    let (mn, md, mx) = rank(c);
    let mut out = c;
    if c[mx] > c[mn] {
        out[md] = ((c[md] - c[mn]) * s) / (c[mx] - c[mn]);
        out[mx] = s;
    } else {
        out[md] = 0.0;
        out[mx] = 0.0;
    }
    out[mn] = 0.0;
    out
}

/// The four hue/saturation/colour/luminosity modes.
fn hsl(back: P, src: P, opacity: i32, mode: u16) -> P {
    let f = |p: P| [p[0] as f64 / 255.0, p[1] as f64 / 255.0, p[2] as f64 / 255.0];
    let (b, s) = (f(back), f(src));
    let c = match mode {
        12 => set_lum(set_sat(s, sat(b)), lum(b)),
        13 => set_lum(set_sat(b, sat(s)), lum(b)),
        14 => set_lum(s, lum(b)),
        _ => set_lum(b, lum(s)),
    };
    normal(back, [(c[0] * 255.0) as i32, (c[1] * 255.0) as i32, (c[2] * 255.0) as i32, src[3]], opacity)
}

/// Put `src` over `dst` the way Aseprite does for a layer with this blend mode and opacity (0..255).
fn blend(dst: [u8; 4], src: [u8; 4], opacity: u8, mode: u16) -> [u8; 4] {
    let (back, src, op) = (dst.map(i32::from), src.map(i32::from), opacity as i32);
    let out = match mode {
        1 => blender(back, src, op, |b, s, o| per_channel(b, s, o, mul_un8)),
        2 => blender(back, src, op, |b, s, o| per_channel(b, s, o, |b, s| b + s - mul_un8(b, s))),
        3 => blender(back, src, op, |b, s, o| per_channel(b, s, o, |b, s| hard_light(s, b))),
        4 => blender(back, src, op, |b, s, o| per_channel(b, s, o, i32::min)),
        5 => blender(back, src, op, |b, s, o| per_channel(b, s, o, i32::max)),
        6 => blender(back, src, op, |b, s, o| {
            per_channel(b, s, o, |b, s| {
                let s = 255 - s;
                if b == 0 { 0 } else if b >= s { 255 } else { div_un8(b, s) }
            })
        }),
        7 => blender(back, src, op, |b, s, o| {
            per_channel(b, s, o, |b, s| {
                if b == 255 {
                    return 255;
                }
                let b = 255 - b;
                if b >= s { 0 } else { 255 - div_un8(b, s) }
            })
        }),
        8 => blender(back, src, op, |b, s, o| per_channel(b, s, o, hard_light)),
        9 => blender(back, src, op, |b, s, o| per_channel(b, s, o, soft_light)),
        10 => blender(back, src, op, |b, s, o| per_channel(b, s, o, |b, s| (b - s).abs())),
        11 => blender(back, src, op, |b, s, o| per_channel(b, s, o, |b, s| b + s - 2 * mul_un8(b, s))),
        12..=15 => blender(back, src, op, |b, s, o| hsl(b, s, o, mode)),
        16 => blender(back, src, op, |b, s, o| per_channel(b, s, o, |b, s| (b + s).min(255))),
        17 => blender(back, src, op, |b, s, o| per_channel(b, s, o, |b, s| (b - s).max(0))),
        18 => blender(back, src, op, |b, s, o| {
            per_channel(b, s, o, |b, s| if b == 0 { 0 } else if b >= s { 255 } else { div_un8(b, s) })
        }),
        _ => normal(back, src, op),
    };
    out.map(|v| v.clamp(0, 255) as u8)
}

// ---- into a picture ------------------------------------------------------------------------------

impl SpriteArt {
    /// Read an Aseprite file as a picture (see the [module](self) for what is and is not carried over).
    pub fn from_aseprite(name: &str, bytes: &[u8]) -> Result<SpriteArt, ArtError> {
        let fail = |m: String| ArtError { line: 0, msg: format!("aseprite: {m}") };
        let img = decode(bytes).map_err(fail)?;
        if img.w > MAX_SIDE || img.h > MAX_SIDE {
            return Err(fail(format!("{}x{} is bigger than a sprite can be ({MAX_SIDE}x{MAX_SIDE})", img.w, img.h)));
        }
        if img.frames.len() > MAX_FRAMES {
            return Err(fail(format!("{} frames is more than a sprite can have ({MAX_FRAMES})", img.frames.len())));
        }
        let mut art = SpriteArt::from_frames_rgba(name, img.w, img.h, &img.frames)?;
        for t in &img.tags {
            if t.from <= t.to && t.to < art.frames.len() && !t.name.trim().is_empty() {
                let name: String = t.name.trim().split_whitespace().collect::<Vec<_>>().join("_");
                art.tags.retain(|e| e.name != name);
                art.tags.push(Tag { name, first: t.from, last: t.to });
            }
        }
        Ok(art)
    }

    /// Open a picture from either kind of file: `.aseprite` / `.ase`, or a PNG (`cell` = size of one frame when the
    /// PNG is a sprite sheet). The kind is found from the file's contents, not its name.
    pub fn from_image_file(name: &str, bytes: &[u8], cell: Option<(usize, usize)>) -> Result<SpriteArt, ArtError> {
        if is_aseprite(bytes) {
            SpriteArt::from_aseprite(name, bytes)
        } else {
            SpriteArt::from_png(name, bytes, cell)
        }
    }
}
