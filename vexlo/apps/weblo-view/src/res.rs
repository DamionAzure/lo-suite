//! The page's files on disk: `<img src="res/img/a.png">` is looked up under a base folder
//! (by default the folder the HTML file is in). Decoded images are cached, and a file that
//! is missing or cannot be decoded is remembered as missing, so a page without its assets still works.

use std::{collections::HashMap, path::PathBuf, sync::{Arc, Mutex, OnceLock}};

/// A decoded picture, straight-alpha RGBA8.
pub struct Decoded {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Default)]
struct State {
    dir: Option<PathBuf>,
    cache: HashMap<String, Option<Arc<Decoded>>>,
}

fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// Sets the folder `src` paths are relative to, and forgets everything loaded so far.
pub fn set_dir(dir: impl Into<PathBuf>) {
    let mut s = state().lock().unwrap();
    s.dir = Some(dir.into());
    s.cache.clear();
}

/// Where `src` would be read from, if a base folder is set. Query strings, fragments and a leading
/// `./` are dropped; URLs with a scheme (`http:`, `data:`) are not files.
pub fn resolve(src: &str) -> Option<PathBuf> {
    let dir = state().lock().unwrap().dir.clone()?;
    if src.contains("://") || src.starts_with("data:") {
        return None;
    }
    let clean = src.split(['?', '#']).next().unwrap_or(src).trim_start_matches("./").trim_start_matches('/');
    if clean.split('/').any(|p| p == "..") {
        return None;
    }
    Some(dir.join(clean))
}

/// The decoded image for `src`, loading it the first time.
pub fn load(src: &str) -> Option<Arc<Decoded>> {
    if let Some(v) = state().lock().unwrap().cache.get(src) {
        return v.clone();
    }
    let decoded = resolve(src).and_then(|p| image::open(p).ok()).map(|img| {
        let rgba = img.to_rgba8();
        Arc::new(Decoded { width: rgba.width(), height: rgba.height(), rgba: rgba.into_raw() })
    });
    state().lock().unwrap().cache.insert(src.to_string(), decoded.clone());
    decoded
}

/// Natural size in pixels, if the file loads.
pub fn size(src: &str) -> Option<(u32, u32)> {
    load(src).map(|d| (d.width, d.height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_and_loads_relative_files() {
        let dir = std::env::temp_dir().join(format!("weblo-res-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("res/img")).unwrap();
        image::RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 255])).save(dir.join("res/img/a.png")).unwrap();
        set_dir(&dir);
        assert_eq!(size("res/img/a.png"), Some((3, 2)));
        assert_eq!(size("./res/img/a.png?v=2"), Some((3, 2)));
        assert_eq!(size("res/img/missing.png"), None);
        assert!(resolve("../secret.png").is_none() && resolve("https://x/y.png").is_none());
        std::fs::remove_dir_all(dir).ok();
    }
}
