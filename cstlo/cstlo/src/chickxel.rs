//! Reader for [Chickxel](https://chickxel.com) art: its PNG sprite sheet plus the Unity `.meta` file it writes
//! next to it on every save (slices and pivots), so art made in Chickxel works like Aseprite art does.
//!
//! Chickxel's own `.chickxel` project file is not documented, so it is not read; export (save) the sheet and
//! load the `sheet.png` together with `sheet.png.meta`. What the `.meta` gives us is Unity's standard
//! `TextureImporter` sprite list (`spriteSheet: sprites:` with each slice's `name`, `rect` and `pivot`), and that
//! is all that is used.
//!
//! * Each slice becomes a frame. Rectangles are measured from the bottom-left in Unity and are flipped here.
//! * Slices of different sizes are laid on one canvas with their pivots on top of each other.
//! * A name ending in a number (`walk_0`, `walk 1`, `walk-2`) is read as "frame n of the animation `walk`";
//!   when there is more than one such name, each becomes a tag, and frames follow the numbers. Chickxel's tags are
//!   not written to the `.meta` as far as is documented, so this naming rule is the way to keep animations apart.
//! * Frame lengths are not in the `.meta`: every frame is 100 ms (change with `d` in the Sprite Maker).
//! * With no `.meta` (or no slices in it) the PNG is one picture, or a grid when you give a frame size.

use crate::art::{ArtError, SpriteArt, Tag, MAX_FRAMES, MAX_SIDE};

#[derive(Clone, Debug, PartialEq)]
pub struct Slice {
    pub name: String,
    /// Rectangle in pixels, measured from the top left of the sheet (already flipped from Unity's bottom left).
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// Pivot as fractions of the slice, `(0, 0)` bottom left like Unity.
    pub pivot: (f32, f32),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Meta {
    pub pixels_per_unit: f32,
    pub slices: Vec<Slice>,
}

fn indent(l: &str) -> usize {
    l.len() - l.trim_start_matches(' ').len()
}

fn clean(v: &str) -> String {
    v.trim().trim_matches(|c| c == '"' || c == '\'').to_string()
}

/// `x: 1, y: 2` pairs out of `{x: 1, y: 2}` or a plain `x: 1` line.
fn pairs(s: &str) -> Vec<(String, f32)> {
    s.trim().trim_start_matches('{').trim_end_matches('}').split(',').filter_map(|kv| {
        let (k, v) = kv.split_once(':')?;
        Some((k.trim().to_string(), v.trim().parse::<f32>().ok()?))
    }).collect()
}

/// Read the sprite list out of a Unity `.meta` file (YAML). Anything it does not know is skipped.
pub fn parse_meta(text: &str, sheet_h: usize) -> Result<Meta, String> {
    let lines: Vec<&str> = text.lines().map(|l| l.trim_end_matches('\r')).collect();
    let mut meta = Meta { pixels_per_unit: 100.0, slices: vec![] };
    let mut i = 0;
    while i < lines.len() {
        let t = lines[i].trim();
        if let Some(v) = t.strip_prefix("spritePixelsToUnits:") {
            meta.pixels_per_unit = v.trim().parse().unwrap_or(100.0);
        }
        if t == "sprites:" {
            let base = indent(lines[i]);
            i += 1;
            // items: "- ..." at `base` or `base` (Unity writes them at the same indentation as the key)
            let mut item: Vec<&str> = vec![];
            let mut items: Vec<Vec<&str>> = vec![];
            while i < lines.len() {
                let l = lines[i];
                if l.trim().is_empty() {
                    i += 1;
                    continue;
                }
                let ind = indent(l);
                let is_item = l.trim_start().starts_with("- ") || l.trim() == "-";
                if ind < base || (ind == base && !is_item) {
                    break;
                }
                if is_item && ind <= base + 0 {
                    if !item.is_empty() {
                        items.push(std::mem::take(&mut item));
                    }
                    item.push(l);
                } else {
                    item.push(l);
                }
                i += 1;
            }
            if !item.is_empty() {
                items.push(item);
            }
            for it in items {
                if let Some(s) = slice_from(&it, sheet_h)? {
                    meta.slices.push(s);
                }
            }
            continue;
        }
        i += 1;
    }
    Ok(meta)
}

fn slice_from(lines: &[&str], sheet_h: usize) -> Result<Option<Slice>, String> {
    let (mut name, mut rect, mut pivot) = (None, [None::<f32>; 4], (0.5f32, 0.5f32));
    let mut block = String::new();
    for raw in lines {
        // the first line starts with "- "
        let l = raw.trim_start().trim_start_matches("- ").trim();
        if l.is_empty() {
            continue;
        }
        let Some((k, v)) = l.split_once(':') else { continue };
        let (k, v) = (k.trim(), v.trim());
        if v.is_empty() {
            block = k.to_string();
            continue;
        }
        match k {
            "name" if block.is_empty() || block == "rect" || block == "sprites" => name = Some(clean(v)),
            "rect" => {
                for (a, b) in pairs(v) {
                    match a.as_str() {
                        "x" => rect[0] = Some(b),
                        "y" => rect[1] = Some(b),
                        "width" => rect[2] = Some(b),
                        "height" => rect[3] = Some(b),
                        _ => {}
                    }
                }
            }
            "pivot" => {
                for (a, b) in pairs(v) {
                    match a.as_str() {
                        "x" => pivot.0 = b,
                        "y" => pivot.1 = b,
                        _ => {}
                    }
                }
            }
            "x" if block == "rect" => rect[0] = v.parse().ok(),
            "y" if block == "rect" => rect[1] = v.parse().ok(),
            "width" if block == "rect" => rect[2] = v.parse().ok(),
            "height" if block == "rect" => rect[3] = v.parse().ok(),
            "x" if block == "pivot" => pivot.0 = v.parse().unwrap_or(0.5),
            "y" if block == "pivot" => pivot.1 = v.parse().unwrap_or(0.5),
            // a key we do not use ends the nested block we were in (blocks are one or two lines deep)
            "serialVersion" | "serializedVersion" => {}
            _ => {
                if !matches!(k, "x" | "y" | "z" | "w" | "width" | "height") {
                    block.clear();
                }
            }
        }
    }
    let (Some(name), [Some(x), Some(y), Some(w), Some(h)]) = (name, rect) else { return Ok(None) };
    if w < 1.0 || h < 1.0 {
        return Ok(None);
    }
    // Unity measures y up from the bottom of the sheet
    let top = sheet_h as f32 - y - h;
    Ok(Some(Slice { name, x: x as i32, y: top as i32, w: w as i32, h: h as i32, pivot }))
}

/// Split `walk_12` into `("walk", Some(12))`; names with no trailing number come back whole.
pub fn split_name(name: &str) -> (String, Option<u32>) {
    let digits = name.chars().rev().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 || digits == name.chars().count() {
        return (name.trim().to_string(), None);
    }
    let cut = name.len() - digits;
    let n: u32 = name[cut..].parse().unwrap_or(0);
    let stem = name[..cut].trim_end_matches(['_', '-', ' ', '.']).trim();
    if stem.is_empty() { (name.trim().to_string(), None) } else { (stem.to_string(), Some(n)) }
}

impl SpriteArt {
    /// Build a picture from a Chickxel sprite sheet PNG and its Unity `.meta` text (see the [module](self)).
    /// With `meta` of `None`, or with no slices in it, the PNG is read as a single picture, or as a grid of
    /// `cell`-sized frames.
    pub fn from_chickxel(name: &str, png_bytes: &[u8], meta: Option<&str>, cell: Option<(usize, usize)>) -> Result<SpriteArt, ArtError> {
        let fail = |m: String| ArtError { line: 0, msg: format!("chickxel: {m}") };
        let (sw, sh, rgba) = crate::png::decode(png_bytes).map_err(|e| fail(format!("png: {e}")))?;
        let slices = match meta {
            Some(t) => parse_meta(t, sh).map_err(fail)?.slices,
            None => vec![],
        };
        let slices: Vec<Slice> = slices.into_iter().filter(|s| s.x >= 0 && s.y >= 0 && s.x + s.w <= sw as i32 && s.y + s.h <= sh as i32).collect();
        if slices.is_empty() {
            return SpriteArt::from_png(name, png_bytes, cell);
        }
        if slices.len() > MAX_FRAMES {
            return Err(fail(format!("{} slices is more than a sprite can have ({MAX_FRAMES})", slices.len())));
        }
        // order: by animation (first appearance), then frame number; unnumbered names keep file order
        let keyed: Vec<(String, Option<u32>, usize)> = slices.iter().enumerate().map(|(i, s)| {
            let (stem, n) = split_name(&s.name);
            (stem, n, i)
        }).collect();
        let mut stems: Vec<String> = vec![];
        for (s, _, _) in &keyed {
            if !stems.contains(s) {
                stems.push(s.clone());
            }
        }
        let mut order: Vec<usize> = (0..slices.len()).collect();
        order.sort_by_key(|&i| (stems.iter().position(|s| *s == keyed[i].0).unwrap_or(0), keyed[i].1.unwrap_or(0), i));
        // one canvas with every pivot on the same point
        let piv = |s: &Slice| (s.pivot.0 * s.w as f32, (1.0 - s.pivot.1) * s.h as f32); // pixels from the slice's top left
        let left = slices.iter().map(|s| piv(s).0).fold(0.0f32, f32::max);
        let up = slices.iter().map(|s| piv(s).1).fold(0.0f32, f32::max);
        let right = slices.iter().map(|s| s.w as f32 - piv(s).0).fold(0.0f32, f32::max);
        let down = slices.iter().map(|s| s.h as f32 - piv(s).1).fold(0.0f32, f32::max);
        let (cw, ch) = ((left + right).round() as usize, (up + down).round() as usize);
        if cw == 0 || ch == 0 || cw > MAX_SIDE || ch > MAX_SIDE {
            return Err(fail(format!("slices need a {cw}x{ch} canvas, bigger than a sprite can be ({MAX_SIDE}x{MAX_SIDE})")));
        }
        let mut frames: Vec<(u32, Vec<u8>)> = vec![];
        for &i in &order {
            let s = &slices[i];
            let (px, py) = piv(s);
            let (ox, oy) = ((left - px).round() as i32, (up - py).round() as i32);
            let mut f = vec![0u8; cw * ch * 4];
            for y in 0..s.h {
                for x in 0..s.w {
                    let (dx, dy) = (ox + x, oy + y);
                    if dx < 0 || dy < 0 || dx >= cw as i32 || dy >= ch as i32 {
                        continue;
                    }
                    let src = (((s.y + y) as usize) * sw + (s.x + x) as usize) * 4;
                    let dst = (dy as usize * cw + dx as usize) * 4;
                    f[dst..dst + 4].copy_from_slice(&rgba[src..src + 4]);
                }
            }
            frames.push((100, f));
        }
        let mut art = SpriteArt::from_frames_rgba(name, cw, ch, &frames)?;
        // tags: only when the names show two or more animations (or one numbered animation among others)
        let numbered: Vec<&(String, Option<u32>, usize)> = order.iter().map(|&i| &keyed[i]).collect();
        let mut stems_used: Vec<&str> = vec![];
        for (s, _, _) in &numbered {
            if !stems_used.contains(&s.as_str()) {
                stems_used.push(s);
            }
        }
        if stems_used.len() > 1 {
            let mut at = 0;
            for stem in stems_used {
                let n = numbered.iter().filter(|(s, _, _)| s == stem).count();
                let tag: String = stem.split_whitespace().collect::<Vec<_>>().join("_");
                if !tag.is_empty() {
                    art.tags.push(Tag { name: tag, first: at, last: at + n - 1 });
                }
                at += n;
            }
        }
        Ok(art)
    }

    /// Open a picture from a file on disk: a `.cspr`, `.aseprite` / `.ase`, or a PNG. A PNG with a Unity `.meta` beside it
    /// (`sheet.png.meta`, as Chickxel writes) is read as a Chickxel sheet. `.chickxel` project files are refused with
    /// a pointer to the sheet that goes with them.
    pub fn from_path(path: &std::path::Path, cell: Option<(usize, usize)>) -> Result<SpriteArt, ArtError> {
        let fail = |m: String| ArtError { line: 0, msg: m };
        let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("sprite").to_string();
        let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
        if ext == "chickxel" {
            let png = path.with_extension("png");
            return if png.exists() {
                SpriteArt::from_path(&png, cell)
            } else {
                Err(fail("a .chickxel project file is Chickxel's own format; save in Chickxel and open the sprite sheet (.png with its .png.meta) it writes beside it".into()))
            };
        }
        if ext == "cspr" {
            let text = std::fs::read_to_string(path).map_err(|e| fail(format!("{}: {e}", path.display())))?;
            return SpriteArt::parse(&text);
        }
        let bytes = std::fs::read(path).map_err(|e| fail(format!("{}: {e}", path.display())))?;
        let meta = {
            let mut m = path.as_os_str().to_owned();
            m.push(".meta");
            std::fs::read_to_string(std::path::PathBuf::from(m)).ok()
        };
        if !crate::aseprite::is_aseprite(&bytes) && meta.is_some() {
            SpriteArt::from_chickxel(&name, &bytes, meta.as_deref(), cell)
        } else {
            SpriteArt::from_image_file(&name, &bytes, cell)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sheet in Unity's format: 4 frames of 8x8 laid out 2x2, `walk_0..walk_2` and `idle_0`.
    fn meta(sprites: &[(&str, i32, i32, i32, i32, (f32, f32))]) -> String {
        let mut s = String::from("fileFormatVersion: 2\nguid: 0123456789abcdef0123456789abcdef\nTextureImporter:\n  serializedVersion: 12\n  spriteMode: 2\n  spritePixelsToUnits: 16\n  spritePivot: {x: 0.5, y: 0.5}\n  spriteSheet:\n    serializedVersion: 2\n    sprites:\n");
        for (n, x, y, w, h, p) in sprites {
            s += &format!("    - serializedVersion: 2\n      name: {n}\n      rect:\n        serializedVersion: 2\n        x: {x}\n        y: {y}\n        width: {w}\n        height: {h}\n      alignment: 9\n      pivot: {{x: {}, y: {}}}\n      border: {{x: 0, y: 0, z: 0, w: 0}}\n      customData: \n      outline: []\n      physicsShape: []\n      tessellationDetail: 0\n      bones: []\n      spriteID: abc{n}\n      internalID: 1\n      vertices: []\n      indices: \n      edges: []\n      weights: []\n", p.0, p.1);
        }
        s += "    outline: []\n    customData: \n    physicsShape: []\n    bones: []\n  mipmaps:\n    mipMapMode: 0\n";
        s
    }

    /// 16x16 sheet; each 8x8 cell is a flat colour (cell k has red = 40 * (k + 1)).
    fn sheet() -> Vec<u8> {
        let mut px = vec![0u8; 16 * 16 * 4];
        for y in 0..16 {
            for x in 0..16 {
                let k = (y / 8) * 2 + x / 8;
                px[(y * 16 + x) * 4..][..4].copy_from_slice(&[40 * (k as u8 + 1), 10, 200, 255]);
            }
        }
        crate::png::encode(16, 16, &px)
    }

    #[test]
    fn unity_rects_are_flipped_and_slices_become_frames_in_number_order() {
        // Unity y counts up from the bottom: y = 8 is the top row of this 16 px sheet
        let m = meta(&[("walk_1", 8, 8, 8, 8, (0.5, 0.5)), ("walk_0", 0, 8, 8, 8, (0.5, 0.5)), ("idle_0", 0, 0, 8, 8, (0.5, 0.5))]);
        let art = SpriteArt::from_chickxel("hero", &sheet(), Some(&m), None).unwrap();
        assert_eq!((art.w, art.h, art.frames.len()), (8, 8, 3));
        // first appearance order: walk (0 then 1), then idle; cell colours: top-left k=0, top-right k=1, bottom-left k=2
        let red = |f: usize| art.palette[art.frames[f].px[0].unwrap() as usize].0;
        assert_eq!([red(0), red(1), red(2)], [40, 80, 120]);
        assert_eq!(art.tags, vec![Tag { name: "walk".into(), first: 0, last: 1 }, Tag { name: "idle".into(), first: 2, last: 2 }]);
    }

    #[test]
    fn one_numbered_animation_gets_no_tags_and_names_without_numbers_keep_file_order() {
        let m = meta(&[("a_0", 0, 8, 8, 8, (0.5, 0.5)), ("a_1", 8, 8, 8, 8, (0.5, 0.5))]);
        let art = SpriteArt::from_chickxel("a", &sheet(), Some(&m), None).unwrap();
        assert_eq!(art.frames.len(), 2);
        assert!(art.tags.is_empty());
        let m = meta(&[("sword", 8, 0, 8, 8, (0.5, 0.5)), ("shield", 0, 0, 8, 8, (0.5, 0.5))]);
        let art = SpriteArt::from_chickxel("g", &sheet(), Some(&m), None).unwrap();
        let red = |f: usize| art.palette[art.frames[f].px[0].unwrap() as usize].0;
        assert_eq!([red(0), red(1)], [160, 120], "file order");
        assert_eq!(art.tags.len(), 2);
    }

    #[test]
    fn slices_of_different_sizes_line_up_on_their_pivots() {
        // a 8x8 slice pivoting at its bottom centre and a 4x4 one pivoting at its bottom centre
        let m = meta(&[("big_0", 0, 8, 8, 8, (0.5, 0.0)), ("small_0", 8, 8, 4, 4, (0.5, 0.0))]);
        let art = SpriteArt::from_chickxel("p", &sheet(), Some(&m), None).unwrap();
        assert_eq!((art.w, art.h), (8, 8));
        // the small frame sits on the floor in the middle: its bottom row (y = 7) is filled from x = 2..6, the top is empty
        let f = &art.frames[1];
        assert!(f.px[7 * 8 + 3].is_some() && f.px[7 * 8 + 0].is_none() && f.px[0].is_none());
        assert!(f.px[4 * 8 + 3].is_some() && f.px[3 * 8 + 3].is_none());
    }

    #[test]
    fn no_meta_or_an_empty_one_falls_back_to_the_png_and_bad_rects_are_ignored() {
        let art = SpriteArt::from_chickxel("s", &sheet(), None, Some((8, 8))).unwrap();
        assert_eq!(art.frames.len(), 4);
        let empty = "fileFormatVersion: 2\nTextureImporter:\n  spriteMode: 1\n";
        let art = SpriteArt::from_chickxel("s", &sheet(), Some(empty), None).unwrap();
        assert_eq!((art.w, art.h, art.frames.len()), (16, 16, 1));
        let m = meta(&[("ok_0", 0, 0, 8, 8, (0.5, 0.5)), ("out_0", 12, 12, 8, 8, (0.5, 0.5))]);
        let art = SpriteArt::from_chickxel("s", &sheet(), Some(&m), None).unwrap();
        assert_eq!(art.frames.len(), 1, "the slice outside the sheet is dropped");
    }

    #[test]
    fn parses_windows_line_endings_inline_rects_and_quoted_names() {
        let t = "TextureImporter:\r\n  spriteSheet:\r\n    sprites:\r\n    - name: \"hero idle 3\"\r\n      rect: {x: 4, y: 2, width: 6, height: 5}\r\n      pivot: {x: 0.25, y: 1}\r\n    - name: b\r\n      rect:\r\n        x: 0\r\n        y: 0\r\n        width: 2\r\n        height: 2\r\n  mipmaps:\r\n    x: 1\r\n";
        let m = parse_meta(t, 16).unwrap();
        assert_eq!(m.slices.len(), 2);
        assert_eq!(m.slices[0], Slice { name: "hero idle 3".into(), x: 4, y: 9, w: 6, h: 5, pivot: (0.25, 1.0) });
        assert_eq!(m.slices[1].y, 14);
        assert_eq!(split_name("hero idle 3"), ("hero idle".to_string(), Some(3)));
        assert_eq!(split_name("42"), ("42".to_string(), None));
    }

    #[test]
    fn from_path_finds_the_meta_beside_the_png_and_explains_the_project_file() {
        let dir = std::env::temp_dir().join(format!("cstlo-chickxel-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("hero.png"), sheet()).unwrap();
        std::fs::write(dir.join("hero.png.meta"), meta(&[("run_0", 0, 8, 8, 8, (0.5, 0.5)), ("run_1", 8, 8, 8, 8, (0.5, 0.5)), ("hit_0", 0, 0, 8, 8, (0.5, 0.5))])).unwrap();
        let art = SpriteArt::from_path(&dir.join("hero.png"), None).unwrap();
        assert_eq!((art.frames.len(), art.tags.len()), (3, 2));
        // the project file points at its sheet when that exists, and explains itself when it does not
        std::fs::write(dir.join("hero.chickxel"), b"not readable").unwrap();
        assert_eq!(SpriteArt::from_path(&dir.join("hero.chickxel"), None).unwrap().frames.len(), 3);
        std::fs::write(dir.join("lone.chickxel"), b"x").unwrap();
        let e = SpriteArt::from_path(&dir.join("lone.chickxel"), None).unwrap_err();
        assert!(e.msg.contains("sprite sheet"), "{}", e.msg);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
