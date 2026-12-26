//! The printed artwork of the jewel case, painted by code: a cover, an inside page, a back with the track list, a
//! disc label and the tray, one set per track. For your own music the cover is the picture inside the file, if it has
//! one. All the painting is this project's own; it carries no console maker's marks.
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use cstlo_prism::Texture;
use std::sync::Arc;
use vexlo::demo::BOLD;

/// Paint surface; the printed faces of the case use u from 0.11 to 0.85 of it, so it is wider than tall.
const W: usize = 704;
const H: usize = 512;
const LEFT: f32 = 0.11 * W as f32;
const RIGHT: f32 = 0.85 * W as f32;
/// The lid's printed face starts further in than the others (the hinge is there).
const FRONT: f32 = 0.165 * W as f32;
const DISC: usize = 512;

type Rgb = [f32; 3];

/// What there is to print: a built-in track, or one of your files.
#[derive(Clone, Debug, PartialEq)]
pub enum Sleeve {
    Builtin(usize),
    File(Box<FileSleeve>),
}

#[derive(Clone, Debug)]
pub struct FileSleeve {
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// The cover as the file stores it (JPEG or PNG).
    pub picture: Option<Arc<Vec<u8>>>,
    /// Its place in the list, from 1, and how long the list is.
    pub number: usize,
    pub of: usize,
    /// The few tracks listed on the back: number and name.
    pub rows: Vec<(usize, String)>,
}

impl PartialEq for FileSleeve {
    fn eq(&self, other: &Self) -> bool {
        // compared every frame: the picture by which one it is, not byte by byte
        let same_picture = match (&self.picture, &other.picture) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        same_picture && (&self.title, &self.artist, &self.album, self.number, self.of, &self.rows) == (&other.title, &other.artist, &other.album, other.number, other.of, &other.rows)
    }
}

impl FileSleeve {
    /// Which of the four looks a file without a picture gets: the same one every time.
    fn look(&self) -> usize {
        self.album.as_deref().unwrap_or(&self.title).bytes().fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619)) as usize % 4
    }
}

/// How wide `text` paints.
fn width(text: &str, size: f32) -> f32 {
    let Ok(font) = FontRef::try_from_slice(BOLD) else { return 0.0 };
    let scaled = font.as_scaled(PxScale::from(size));
    text.chars().map(|c| scaled.h_advance(font.glyph_id(c))).sum()
}

/// As much of `text` as fits in `max` pixels.
fn fit(text: &str, size: f32, max: f32) -> String {
    let mut out: String = text.chars().filter(|c| !c.is_control()).take(80).collect();
    if width(&out, size) <= max {
        return out;
    }
    while !out.is_empty() && width(&format!("{out}..."), size) > max {
        out.pop();
    }
    format!("{}...", out.trim_end())
}

/// The embedded picture, cut to shape and scaled to `w` by `h`, as RGB. `None` if it cannot be read.
fn picture(bytes: &[u8], w: u32, h: u32) -> Option<image::RgbImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    // a cover is a few thousand pixels across at most; anything far beyond that is not worth the memory
    limits.max_image_width = Some(10_000);
    limits.max_image_height = Some(10_000);
    limits.max_alloc = Some(256 << 20);
    reader.limits(limits);
    let full = reader.decode().ok()?;
    Some(full.resize_to_fill(w, h, image::imageops::FilterType::Triangle).to_rgb8())
}

/// (name, note, dark colour, light colour) for each track, in the music widget's order.
pub const ALBUMS: [(&str, &str, Rgb, Rgb); 4] = [
    ("FOCUS", "for heads-down work", [0.05, 0.09, 0.24], [0.35, 0.72, 1.00]),
    ("BREAK", "stretch and breathe", [0.20, 0.07, 0.16], [1.00, 0.66, 0.36]),
    ("EXPLORE", "walking music", [0.03, 0.17, 0.14], [0.55, 0.95, 0.60]),
    ("BATTLE", "when it gets serious", [0.15, 0.02, 0.04], [1.00, 0.28, 0.24]),
];

struct Paint {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

impl Paint {
    fn new(w: usize, h: usize, f: impl Fn(f32, f32) -> Rgb) -> Paint {
        let mut px = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let c = f(x as f32 + 0.5, y as f32 + 0.5);
                px.extend_from_slice(&[(c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8, 255]);
            }
        }
        Paint { w, h, px }
    }

    fn blend(&mut self, x: usize, y: usize, c: Rgb, a: f32) {
        if x < self.w && y < self.h {
            let i = (y * self.w + x) * 4;
            for k in 0..3 {
                let old = self.px[i + k] as f32;
                self.px[i + k] = (old + (c[k] * 255.0 - old) * a.clamp(0.0, 1.0)) as u8;
            }
        }
    }

    /// Text with its left end at `x` and its baseline at `y`. Returns the width.
    fn text(&mut self, x: f32, y: f32, text: &str, size: f32, colour: Rgb) -> f32 {
        let Ok(font) = FontRef::try_from_slice(BOLD) else { return 0.0 };
        let scale = PxScale::from(size);
        let scaled = font.as_scaled(scale);
        let mut cx = x;
        for ch in text.chars() {
            let id = font.glyph_id(ch);
            let glyph = id.with_scale_and_position(scale, ab_glyph::point(cx, y));
            if let Some(o) = font.outline_glyph(glyph) {
                let b = o.px_bounds();
                o.draw(|gx, gy, cov| {
                    let (px, py) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                    if px >= 0 && py >= 0 {
                        self.blend(px as usize, py as usize, colour, cov);
                    }
                });
            }
            cx += scaled.h_advance(id);
        }
        cx - x
    }

    fn texture(self) -> Texture {
        Texture::new(self.w, self.h, self.px)
    }
}

const WHITE: Rgb = [0.97, 0.97, 1.0];

/// The motif on the front, one of four.
fn motif(track: usize) -> Paint {
    let (_, _, dark, light) = ALBUMS[track % 4];
    let (cx, cy) = ((FRONT + RIGHT) * 0.5, H as f32 * 0.43);
    Paint::new(W, H, |x, y| {
        let sky = mix(dark, mix(dark, light, 0.35), y / H as f32);
        match track % 4 {
            // rings closing in on one point
            0 => {
                let d = (x - cx).hypot(y - cy);
                let ring = if d < 170.0 && (d / 24.0).fract() < 0.3 { 1.0 - d / 210.0 } else { 0.0 };
                mix(sky, light, if d < 18.0 { 1.0 } else { ring })
            }
            // a low sun over water
            1 => {
                let d = (x - cx).hypot(y - cy);
                if y < 300.0 && d < 105.0 {
                    mix(light, [1.0, 0.9, 0.6], (cy + 60.0 - y) / 160.0)
                } else if y >= 300.0 {
                    let wave = ((y - 300.0) / 9.0 + (x / 38.0).sin() * 0.7).fract();
                    mix(mix(dark, light, 0.18), light, if wave < 0.22 && (x - cx).abs() < 190.0 - (y - 300.0) * 0.7 { 0.7 } else { 0.0 })
                } else {
                    sky
                }
            }
            // ranges of hills, nearer ones darker
            2 => {
                let mut c = sky;
                for (i, (base, amp, freq)) in [(230.0, 60.0, 0.017), (285.0, 48.0, 0.024), (345.0, 34.0, 0.033)].into_iter().enumerate() {
                    let ridge = base + amp * ((x * freq + i as f32 * 2.1).sin() * 0.7 + (x * freq * 2.7).sin() * 0.3);
                    if y > ridge {
                        c = mix(light, dark, 0.35 + 0.22 * i as f32);
                    }
                }
                if (x - (FRONT + 90.0)).hypot(y - 110.0) < 34.0 { WHITE } else { c }
            }
            // slashes
            _ => {
                let s = (x + y * 0.75) / 58.0;
                let cut = s.fract() < 0.34 && y > 70.0 && y < 380.0 && (s as i32 % 3) != 0;
                mix(sky, light, if cut { 1.0 - (y - 70.0) / 420.0 } else { 0.0 })
            }
        }
    })
}

/// A dark band across the foot, for the title to stand on.
fn band(p: &mut Paint, from: usize) {
    for y in from..H {
        for x in 0..W {
            p.blend(x, y, [0.02, 0.02, 0.04], 0.72);
        }
    }
}

/// The picture on the front: a different motif for each track.
pub fn cover(track: usize) -> Texture {
    let (name, note, _, light) = ALBUMS[track % 4];
    let mut p = motif(track);
    band(&mut p, 388);
    p.text(FRONT + 24.0, 456.0, name, 66.0, WHITE);
    p.text(FRONT + 26.0, 490.0, note, 24.0, light);
    p.text(FRONT + 24.0, 46.0, "lo-suite  soundtrack", 24.0, WHITE);
    let number = format!("{} / 4", track % 4 + 1);
    p.text(RIGHT - 78.0, 46.0, &number, 24.0, light);
    p.texture()
}

/// The front for one of your files: its own picture if it has one, and the name under it.
pub fn file_cover(f: &FileSleeve) -> Texture {
    let (_, _, _, light) = ALBUMS[f.look()];
    let mut p = motif(f.look());
    // the printed face is the part of the paint from FRONT to RIGHT
    let (left, wide) = (FRONT as usize, (RIGHT - FRONT).ceil() as u32);
    if let Some(art) = f.picture.as_deref().and_then(|b| picture(b, wide, H as u32)) {
        for (x, y, c) in art.enumerate_pixels() {
            p.blend(left + x as usize, y as usize, c.0.map(|v| v as f32 / 255.0), 1.0);
        }
    }
    band(&mut p, 408);
    let room = RIGHT - FRONT - 40.0;
    p.text(FRONT + 20.0, 456.0, &fit(&f.title, 40.0, room), 40.0, WHITE);
    let under = f.artist.as_deref().or(f.album.as_deref()).unwrap_or("");
    p.text(FRONT + 20.0, 492.0, &fit(under, 26.0, room), 26.0, light);
    p.texture()
}

/// The page seen on the inside of the open lid.
pub fn inside(track: usize, bare: bool) -> Texture {
    let (name, note, dark, light) = ALBUMS[track % 4];
    let mut p = Paint::new(W, H, |x, y| mix(mix(dark, [0.95, 0.94, 0.9], 0.06), dark, (x + y) / 1200.0));
    p.text(LEFT + 40.0, 110.0, name, 52.0, light);
    p.text(LEFT + 42.0, 156.0, note, 24.0, WHITE);
    let help = if bare {
        ["Click the disc to stop.", "Click this page for the", "next track.", "Click the hinge for the", "track list. Wheel: volume.", ""]
    } else {
        ["Made by the cstlo-audio", "synthesizer as you listen.", "", "Click the case to stop.", "Turn energy up for more", "layers of the track."]
    };
    for (i, line) in help.into_iter().enumerate() {
        p.text(LEFT + 42.0, 230.0 + i as f32 * 36.0, line, 26.0, [0.82, 0.84, 0.9]);
    }
    p.texture()
}

/// The inside page for one of your files.
pub fn file_inside(f: &FileSleeve, bare: bool) -> Texture {
    let (_, _, dark, light) = ALBUMS[f.look()];
    let mut p = Paint::new(W, H, |x, y| mix(mix(dark, [0.95, 0.94, 0.9], 0.06), dark, (x + y) / 1200.0));
    let room = RIGHT - LEFT - 70.0;
    p.text(LEFT + 40.0, 100.0, &fit(&f.title, 36.0, room), 36.0, light);
    for (i, line) in [f.artist.as_deref(), f.album.as_deref()].into_iter().flatten().enumerate() {
        p.text(LEFT + 42.0, 142.0 + i as f32 * 32.0, &fit(line, 24.0, room), 24.0, WHITE);
    }
    let help = if bare {
        ["Click the disc to pause.", "Click this page for the", "next track.", "Click the hinge for the", "track list. Wheel: volume."]
    } else {
        ["Your own music.", "", "Click the case to pause.", "Back shows the list;", "the wheel moves it."]
    };
    for (i, line) in help.into_iter().enumerate() {
        p.text(LEFT + 42.0, 252.0 + i as f32 * 34.0, line, 24.0, [0.82, 0.84, 0.9]);
    }
    let number = format!("{} / {}", f.number, f.of);
    p.text(LEFT + 42.0, 470.0, &number, 24.0, light);
    p.texture()
}

/// The back for your files: four names from the list, with the one that is on picked out.
pub fn file_back(f: &FileSleeve) -> Texture {
    let (_, _, dark, light) = ALBUMS[f.look()];
    let mut p = Paint::new(W, H, |_, y| mix(dark, [0.0; 3], y / 900.0));
    let heading = format!("TRACKS  ({})", f.of);
    p.text(LEFT + 36.0, 80.0, &heading, 34.0, WHITE);
    // the same places as the built-in list, which is where the clicks are
    for (i, (number, name)) in f.rows.iter().enumerate() {
        let y = 160.0 + i as f32 * 76.0;
        let colour = if *number == f.number { light } else { [0.72, 0.74, 0.8] };
        let label = format!("{number}  {name}");
        p.text(LEFT + 36.0, y + 8.0, &fit(&label, 32.0, RIGHT - LEFT - 60.0), 32.0, colour);
    }
    p.texture()
}

/// The disc's label for one of your files.
pub fn file_disc(f: &FileSleeve) -> Texture {
    let look = f.look();
    label(look, &fit(&f.title, 34.0, 300.0), 34.0)
}

/// The back: the four tracks, with the chosen one picked out.
pub fn back(track: usize) -> Texture {
    let (_, _, dark, light) = ALBUMS[track % 4];
    let mut p = Paint::new(W, H, |_, y| mix(dark, [0.0; 3], y / 900.0));
    p.text(LEFT + 36.0, 80.0, "TRACKS", 34.0, WHITE);
    for (i, (name, note, _, colour)) in ALBUMS.iter().enumerate() {
        let y = 160.0 + i as f32 * 76.0;
        let here = i == track % 4;
        let label = format!("{}  {name}", i + 1);
        p.text(LEFT + 36.0, y, &label, 36.0, if here { *colour } else { [0.72, 0.74, 0.8] });
        p.text(LEFT + 92.0, y + 28.0, note, 20.0, [0.6, 0.62, 0.7]);
    }
    // a bar code of sorts, only for the look of it
    for i in 0..60 {
        let x = RIGHT as usize - 210 + i * 3;
        if (i * 7 + i / 3) % 4 != 0 {
            for y in 462..494 {
                p.blend(x, y, light, 0.9);
                p.blend(x + 1, y, light, 0.9);
            }
        }
    }
    p.texture()
}

pub fn disc(track: usize) -> Texture {
    label(track, ALBUMS[track % 4].0, 46.0)
}

fn label(track: usize, name: &str, size: f32) -> Texture {
    let (_, _, dark, light) = ALBUMS[track % 4];
    let mid = DISC as f32 * 0.5;
    let mut p = Paint::new(DISC, DISC, |x, y| {
        let (dx, dy) = (x - mid, y - mid);
        let r = dx.hypot(dy);
        let a = dy.atan2(dx);
        // a two-armed swirl, so that it can be seen to turn
        let swirl = ((a * 2.0 + r / 46.0).sin() * 0.5 + 0.5).powi(3);
        let c = mix(mix(dark, light, 0.35), light, swirl * 0.7);
        if r < 62.0 { mix([0.75, 0.77, 0.82], [0.95, 0.96, 1.0], (a * 3.0).sin() * 0.5 + 0.5) } else { c }
    });
    p.text(mid - width(name, size) * 0.5, 130.0, name, size, WHITE);
    p.text(mid - 72.0, 420.0, "lo-suite", 34.0, WHITE);
    p.texture()
}

/// The dark plastic of the tray.
pub fn tray() -> Texture {
    Paint::new(W, H, |x, y| {
        let (dx, dy) = (x - (LEFT + RIGHT) * 0.5, y - H as f32 * 0.5);
        let r = dx.hypot(dy);
        let rim = if (r - 232.0).abs() < 5.0 || (r - 70.0).abs() < 4.0 { 0.13 } else { 0.0 };
        [0.075 + rim, 0.078 + rim, 0.095 + rim]
    })
    .texture()
}
