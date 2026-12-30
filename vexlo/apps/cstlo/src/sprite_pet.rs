//! Pets drawn from a sprite sheet, so a character made for a Tauri desktop pet can live here as it is. Two common
//! layouts are read:
//!
//! * **Codex / petdex pets** (`pet.json` beside `spritesheet.webp` or `.png`): 8 columns of 192x208 cells, one
//!   animation per row.
//! * **WindowPet** JSON: `imageSrc`, `frameSize` and, for each state, `spriteLine` + `frameMax` (or `start` + `end`).
//!
//! Only the picture and that description are read; none of the other app's code runs. The art stays whoever's it
//! was: check its licence before passing it on.
use cstlo_prism::model::Json;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const MAX_BYTES: u64 = 20 * 1024 * 1024;
const MAX_SIDE: u32 = 8192;

/// What the pet is doing, as far as a sprite sheet can tell them apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Act {
    Idle,
    WalkRight,
    WalkLeft,
    Jump,
    Held,
    Fall,
    Sleep,
    Sit,
    /// Dancing, or pleased.
    Wave,
    /// Waiting for an AI's answer.
    Think,
    /// Something did not work.
    Oops,
}

/// A cell of the sheet, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

#[derive(Clone, Debug)]
struct Clip {
    /// Each frame and how long it shows, in seconds.
    frames: Vec<(Cell, f32)>,
    /// Mirrored when drawn.
    flip: bool,
}

#[derive(Clone, Debug)]
pub struct SpritePet {
    pub name: String,
    /// What was loaded: the folder or the JSON file.
    pub path: PathBuf,
    width: u32,
    rgba: Vec<u8>,
    clips: BTreeMap<Act, Clip>,
}

fn read_picture(path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    let size = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?.len();
    if size > MAX_BYTES {
        return Err("that sprite sheet is over 20 MB".into());
    }
    let mut reader = image::ImageReader::open(path).map_err(|e| e.to_string())?.with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    reader.limits(limits);
    let picture = reader.decode().map_err(|e| format!("could not read the sprite sheet: {e}"))?.to_rgba8();
    Ok((picture.width(), picture.height(), picture.into_raw()))
}

fn read_json(path: &Path) -> Result<Json, String> {
    let size = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?.len();
    if size > 256 * 1024 {
        return Err("that pet file is too big".into());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Json::parse(text.trim_start_matches('\u{feff}').trim()).map_err(|e| format!("{}: {e}", path.display()))
}

/// Where a picture named in a pet file may be: beside it, or (as in the WindowPet source tree) in a `public` folder
/// a few levels up. Only relative names without `..` are followed.
fn find_picture(beside: &Path, named: &str) -> Option<PathBuf> {
    let rel = Path::new(named);
    if rel.components().any(|c| !matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir)) {
        return None;
    }
    let file = rel.file_name()?;
    let mut tries = vec![beside.join(rel), beside.join(file)];
    let mut up = beside;
    for _ in 0..3 {
        let Some(parent) = up.parent() else { break };
        up = parent;
        tries.push(up.join("public").join(rel));
    }
    tries.into_iter().find(|p| p.is_file())
}

fn visible(rgba: &[u8], width: u32, c: Cell) -> bool {
    (c.y..c.y + c.h).any(|y| (c.x..c.x + c.w).any(|x| rgba[((y * width + x) * 4 + 3) as usize] > 8))
}

/// Seconds for each frame of the Codex rows: the usual frame, and the last one.
const CODEX_ROWS: [(f32, f32); 9] = [(0.14, 0.32), (0.12, 0.22), (0.12, 0.22), (0.14, 0.28), (0.14, 0.28), (0.14, 0.24), (0.15, 0.26), (0.12, 0.22), (0.15, 0.28)];
const IDLE_MS: [f32; 6] = [0.28, 0.11, 0.11, 0.14, 0.14, 0.32];

impl SpritePet {
    /// Is this a sprite pet (a folder with `pet.json`, or a `.json` file)?
    pub fn is_one(path: &Path) -> bool {
        if path.is_dir() {
            path.join("pet.json").is_file()
        } else {
            path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"))
        }
    }

    pub fn load(path: &Path) -> Result<SpritePet, String> {
        let file = if path.is_dir() { path.join("pet.json") } else { path.to_path_buf() };
        let json = read_json(&file)?;
        let dir = file.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let name = ["displayName", "name", "id"].iter().find_map(|k| json.get(k).and_then(Json::str)).unwrap_or("stranger");
        let name: String = name.chars().filter(|c| !c.is_control()).take(30).collect();
        if let Some(src) = json.get("imageSrc").and_then(Json::str) {
            let picture = find_picture(dir, src).ok_or_else(|| format!("cannot find the picture {src} next to the pet file"))?;
            let (w, h, rgba) = read_picture(&picture)?;
            return window_pet(&json, name, path.to_path_buf(), w, h, rgba);
        }
        let named = json.get("spritesheetPath").and_then(Json::str);
        let picture = match named {
            Some(s) => find_picture(dir, s),
            None => ["spritesheet.webp", "spritesheet.png"].iter().find_map(|s| find_picture(dir, s)),
        }
        .ok_or("that is not a pet file I know, or its sprite sheet is missing")?;
        let (w, h, rgba) = read_picture(&picture)?;
        codex(name, path.to_path_buf(), w, h, rgba)
    }

    /// The frame for `act` after `time` seconds of it, and whether to mirror it.
    pub fn frame(&self, act: Act, time: f32) -> (Cell, bool) {
        let clip = self.clips.get(&act).unwrap_or(&self.clips[&Act::Idle]);
        let total: f32 = clip.frames.iter().map(|f| f.1).sum();
        let mut t = time.max(0.0) % total.max(0.01);
        for (cell, secs) in &clip.frames {
            if t < *secs {
                return (*cell, clip.flip);
            }
            t -= secs;
        }
        (clip.frames[clip.frames.len() - 1].0, clip.flip)
    }

    /// Draw a cell into a `w`x`h` straight-alpha picture: as large as fits, standing on the bottom edge.
    /// `squash` below 0 flattens it, `turn` (-1..1) narrows and mirrors it for spinning, `roll` tips it over and
    /// `lift` raises it (in heights of the picture).
    pub fn draw(&self, cell: Cell, flip: bool, (w, h): (usize, usize), squash: f32, turn: f32, roll: f32, lift: f32) -> Vec<u8> {
        let mut out = vec![0u8; w * h * 4];
        let fit = (w as f32 * 0.92 / cell.w as f32).min(h as f32 * 0.72 / cell.h as f32);
        // little pixel art is enlarged in whole steps so its dots stay square
        let fit = if fit >= 2.0 { fit.floor() } else { fit };
        let turn = if turn.abs() < 0.06 { 0.06f32.copysign(turn) } else { turn };
        let (sx, sy) = (fit * (1.0 - squash * 0.4) * turn * if flip { -1.0 } else { 1.0 }, fit * (1.0 + squash));
        let feet = h as f32 * 0.97 - lift * h as f32 * 0.25;
        let centre = (w as f32 * 0.5, feet - cell.h as f32 * sy * 0.5);
        let (sin, cos) = roll.sin_cos();
        // shrinking takes several samples per dot so thin lines do not vanish
        let n = if fit < 1.0 { 3 } else { 1 };
        for y in 0..h {
            for x in 0..w {
                let (mut sum, mut alpha) = ([0.0f32; 3], 0.0f32);
                for j in 0..n {
                    for i in 0..n {
                        let dx = x as f32 + (i as f32 + 0.5) / n as f32 - centre.0;
                        let dy = y as f32 + (j as f32 + 0.5) / n as f32 - centre.1;
                        let (rx, ry) = (dx * cos + dy * sin, -dx * sin + dy * cos);
                        let u = rx / sx + cell.w as f32 * 0.5;
                        let v = ry / sy + cell.h as f32 * 0.5;
                        if u < 0.0 || v < 0.0 || u >= cell.w as f32 || v >= cell.h as f32 {
                            continue;
                        }
                        let at = (((cell.y + v as u32) * self.width + cell.x + u as u32) * 4) as usize;
                        let a = self.rgba[at + 3] as f32;
                        for k in 0..3 {
                            sum[k] += self.rgba[at + k] as f32 * a;
                        }
                        alpha += a;
                    }
                }
                if alpha > 0.0 {
                    let at = (y * w + x) * 4;
                    for k in 0..3 {
                        out[at + k] = (sum[k] / alpha).round().min(255.0) as u8;
                    }
                    out[at + 3] = (alpha / (n * n) as f32).round().min(255.0) as u8;
                }
            }
        }
        out
    }
}

fn codex(name: String, path: PathBuf, width: u32, height: u32, rgba: Vec<u8>) -> Result<SpritePet, String> {
    let cw = width / 8;
    let ch = cw * 208 / 192;
    if cw == 0 || width % 8 != 0 || ch == 0 || height % ch != 0 || height / ch < 9 {
        return Err(format!("that sheet is {width}x{height}; a Codex pet sheet is 8 columns by 9 (or more) rows, such as 1536x1872"));
    }
    let row = |r: u32| -> Option<Clip> {
        // cells after a row's last frame are left empty
        let cells: Vec<Cell> = (0..8).map(|c| Cell { x: c * cw, y: r * ch, w: cw, h: ch }).take_while(|c| visible(&rgba, width, *c)).collect();
        let n = cells.len();
        (n > 0).then(|| {
            let (usual, last) = CODEX_ROWS[r as usize];
            let frames = cells.into_iter().enumerate().map(|(i, c)| (c, if r == 0 && i < IDLE_MS.len() { IDLE_MS[i] } else if i + 1 == n { last } else { usual })).collect();
            Clip { frames, flip: false }
        })
    };
    let idle = row(0).ok_or("the first row of that sheet (standing still) is empty")?;
    let mut clips = BTreeMap::from([(Act::Idle, idle)]);
    let mut put = |act, r: u32, slow: f32| {
        if let Some(mut clip) = row(r) {
            clip.frames.iter_mut().for_each(|f| f.1 *= slow);
            clips.insert(act, clip);
        }
    };
    put(Act::WalkRight, 1, 1.0);
    put(Act::WalkLeft, 2, 1.0);
    put(Act::Wave, 3, 1.0);
    put(Act::Jump, 4, 1.0);
    put(Act::Fall, 4, 0.8);
    put(Act::Oops, 5, 1.0);
    put(Act::Held, 6, 1.0);
    put(Act::Sit, 6, 1.6);
    put(Act::Sleep, 6, 4.0);
    put(Act::Think, 7, 1.0);
    Ok(SpritePet { name, path, width, rgba, clips })
}

fn window_pet(json: &Json, name: String, path: PathBuf, width: u32, height: u32, rgba: Vec<u8>) -> Result<SpritePet, String> {
    let number = |j: &Json, k: &str| j.get(k).and_then(Json::num).filter(|n| *n >= 1.0 && *n <= MAX_SIDE as f64).map(|n| n as u32);
    let states = match json.get("states") {
        Some(Json::Obj(o)) => o,
        _ => return Err("that pet file has no states".into()),
    };
    let widest = number(json, "highestFrameMax").or_else(|| states.iter().filter_map(|(_, s)| number(s, "frameMax")).max()).unwrap_or(1);
    let (fw, fh) = match number(json, "frameSize") {
        Some(f) => (f, f),
        None => match (number(json, "width"), number(json, "height"), number(json, "totalSpriteLine")) {
            (Some(w), Some(h), Some(lines)) => (w / widest, h / lines),
            _ => return Err("that pet file does not say how big a frame is".into()),
        },
    };
    let columns = width.checked_div(fw).unwrap_or(0);
    let rows = height.checked_div(fh).unwrap_or(0);
    if columns == 0 || rows == 0 {
        return Err("the frames are bigger than the picture".into());
    }
    let clip = |state: &str| -> Option<Clip> {
        let s = &states.iter().find(|(k, _)| k == state)?.1;
        // frames are numbered along the rows, from 1
        let start = number(s, "start").map(|v| v - 1).or_else(|| number(s, "spriteLine").map(|l| (l - 1) * widest))?;
        let end = number(s, "end").map(|v| v - 1).or_else(|| number(s, "frameMax").map(|n| start + n - 1))?;
        let cells = (start..=end.min(columns.saturating_mul(rows).saturating_sub(1))).take(256).map(|i| Cell { x: (i % columns) * fw, y: (i / columns) * fh, w: fw, h: fh });
        let frames: Vec<(Cell, f32)> = cells.map(|c| (c, 1.0 / 9.0)).collect();
        (!frames.is_empty()).then_some(Clip { frames, flip: false })
    };
    let first = states.first().map(|s| s.0.as_str()).unwrap_or("");
    let idle = clip("stand").or_else(|| clip("idle")).or_else(|| clip(first)).ok_or("none of that pet's states has any frames")?;
    let mut clips = BTreeMap::from([(Act::Idle, idle)]);
    let mut put = |act, names: &[&str], slow: f32, flip: bool| {
        if let Some(mut c) = names.iter().find_map(|n| clip(n)) {
            c.frames.iter_mut().for_each(|f| f.1 *= slow);
            c.flip = flip;
            clips.insert(act, c);
        }
    };
    // its art faces right
    put(Act::WalkRight, &["walk"], 1.0, false);
    put(Act::WalkLeft, &["walk"], 1.0, true);
    put(Act::Jump, &["jump"], 1.0, false);
    put(Act::Held, &["drag"], 1.0, false);
    put(Act::Fall, &["fall", "jump"], 1.0, false);
    put(Act::Sit, &["sit"], 1.0, false);
    put(Act::Sleep, &["sleep", "sit"], 3.0, false);
    put(Act::Wave, &["greet"], 1.0, false);
    put(Act::Think, &["sit"], 1.0, false);
    Ok(SpritePet { name, path, width, rgba, clips })
}

/// A plain made-up character, for tests and screenshots: a Codex-layout folder at `dir` in small cells.
pub fn write_sample(dir: &Path) -> Result<(), String> {
    const CW: usize = 48;
    const CH: usize = 52;
    let used = [6usize, 8, 8, 4, 5, 8, 6, 6, 6];
    let mut rgba = vec![0u8; CW * 8 * CH * 9 * 4];
    for (row, &n) in used.iter().enumerate() {
        for col in 0..n {
            let phase = col as f32 / n as f32 * std::f32::consts::TAU;
            let bob = match row {
                4 => -(phase * 0.5).sin() * 9.0,
                1 | 2 => -(phase.sin().abs()) * 3.0,
                _ => phase.sin() * 1.2,
            };
            let mut disc = |cx: f32, cy: f32, rx: f32, ry: f32, colour: [u8; 3]| {
                for y in 0..CH {
                    for x in 0..CW {
                        let (dx, dy) = ((x as f32 + 0.5 - cx) / rx, (y as f32 + 0.5 - cy) / ry);
                        if dx * dx + dy * dy <= 1.0 {
                            let at = ((row * CH + y) * CW * 8 + col * CW + x) * 4;
                            rgba[at..at + 4].copy_from_slice(&[colour[0], colour[1], colour[2], 255]);
                        }
                    }
                }
            };
            let (body, belly, eye) = ([96, 176, 156], [222, 240, 226], [30, 40, 44]);
            let lean = match row {
                1 => 4.0,
                2 => -4.0,
                _ => 0.0,
            };
            let step = if matches!(row, 1 | 2) { phase.sin() * 4.0 } else { 0.0 };
            disc(17.0 + step, 46.0, 5.0, 4.0, body);
            disc(31.0 - step, 46.0, 5.0, 4.0, body);
            disc(24.0, 33.0 + bob, 14.0, 14.0, body);
            disc(24.0 + lean * 0.6, 38.0 + bob, 8.0, 8.0, belly);
            disc(15.0, 19.0 + bob, 4.0, 8.0, body);
            disc(33.0, 19.0 + bob, 4.0, 8.0, body);
            // closed eyes while waiting, a raised paw while waving
            let tall = if row == 6 { 0.8 } else { 3.0 };
            disc(19.0 + lean, 29.0 + bob, 2.0, tall, eye);
            disc(29.0 + lean, 29.0 + bob, 2.0, tall, eye);
            if row == 3 {
                disc(40.0, 24.0 + bob + phase.sin() * 4.0, 4.0, 4.0, body);
            }
        }
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    image::save_buffer(dir.join("spritesheet.png"), &rgba, (CW * 8) as u32, (CH * 9) as u32, image::ExtendedColorType::Rgba8).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("pet.json"), "{\"id\":\"sprout\",\"displayName\":\"Sprout\",\"description\":\"A made-up test pet.\",\"spritesheetPath\":\"spritesheet.png\"}\n").map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lo-sprites-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_codex_folder_loads_with_each_row_as_an_act() {
        let dir = temp("codex");
        write_sample(&dir).unwrap();
        assert!(SpritePet::is_one(&dir) && SpritePet::is_one(&dir.join("pet.json")));
        for path in [dir.clone(), dir.join("pet.json")] {
            let p = SpritePet::load(&path).unwrap();
            assert_eq!(p.name, "Sprout");
            assert_eq!(p.clips[&Act::Idle].frames.len(), 6, "empty cells are not frames");
            assert_eq!(p.clips[&Act::Wave].frames.len(), 4);
            assert_eq!(p.frame(Act::WalkLeft, 0.0).0.y, 2 * 52);
            assert_ne!(p.frame(Act::Idle, 0.0).0, p.frame(Act::Idle, 0.3).0);
            assert_eq!(p.frame(Act::Idle, 0.0).0, p.frame(Act::Idle, 1.1).0, "it loops");
        }
    }

    #[test]
    fn the_picture_stands_on_the_bottom_and_can_be_mirrored() {
        let dir = temp("draw");
        write_sample(&dir).unwrap();
        let p = SpritePet::load(&dir).unwrap();
        let (cell, _) = p.frame(Act::WalkRight, 0.0);
        let plain = p.draw(cell, false, (165, 195), 0.0, 1.0, 0.0, 0.0);
        let mirrored = p.draw(cell, true, (165, 195), 0.0, 1.0, 0.0, 0.0);
        let solid = |img: &[u8]| (0..195).filter(|y| (0..165).any(|x| img[(y * 165 + x) * 4 + 3] > 0)).collect::<Vec<usize>>();
        let rows = solid(&plain);
        assert!(*rows.last().unwrap() > 180 && rows[0] > 20, "{rows:?}");
        assert_ne!(plain, mirrored);
        for y in 0..195 {
            for x in 0..165 {
                assert_eq!(plain[(y * 165 + x) * 4 + 3], mirrored[(y * 165 + 164 - x) * 4 + 3]);
            }
        }
        assert!(solid(&p.draw(cell, false, (165, 195), -0.3, 1.0, 0.0, 0.0))[0] > rows[0], "squashed is shorter");
    }

    #[test]
    fn a_window_pet_file_loads_from_the_usual_places() {
        let dir = temp("windowpet");
        std::fs::create_dir_all(dir.join("public/media")).unwrap();
        std::fs::create_dir_all(dir.join("src/config")).unwrap();
        // 3 columns, 3 rows of 4x4 frames, all solid
        image::save_buffer(dir.join("public/media/t.png"), &[255u8; 12 * 12 * 4], 12, 12, image::ExtendedColorType::Rgba8).unwrap();
        let json = r#"{"name":"Testy","imageSrc":"media/t.png","frameSize":4,"states":{"stand":{"spriteLine":1,"frameMax":1},"walk":{"spriteLine":2,"frameMax":3},"jump":{"start":7,"end":8}}}"#;
        std::fs::write(dir.join("src/config/t.json"), json).unwrap();
        let p = SpritePet::load(&dir.join("src/config/t.json")).unwrap();
        assert_eq!(p.name, "Testy");
        assert_eq!(p.frame(Act::WalkLeft, 0.0), (Cell { x: 0, y: 4, w: 4, h: 4 }, true));
        assert_eq!(p.frame(Act::Jump, 0.0).0, Cell { x: 0, y: 8, w: 4, h: 4 });
        assert_eq!(p.frame(Act::Think, 0.0).0, p.frame(Act::Idle, 0.0).0, "missing states stand still");
    }

    #[test]
    fn nonsense_is_refused_with_a_reason() {
        let dir = temp("bad");
        let file = dir.join("p.json");
        for (json, why) in [
            ("{}", "not a pet file"),
            ("nope", "JSON"),
            (r#"{"imageSrc":"../../secret.png","states":{}}"#, "cannot find"),
        ] {
            std::fs::write(&file, json).unwrap();
            let e = SpritePet::load(&file).unwrap_err();
            assert!(e.contains(why), "{e}");
        }
        image::save_buffer(dir.join("spritesheet.png"), &[0u8; 8 * 8 * 4], 8, 8, image::ExtendedColorType::Rgba8).unwrap();
        std::fs::write(&file, "{}").unwrap();
        assert!(SpritePet::load(&file).unwrap_err().contains("8 columns"));
    }
}
