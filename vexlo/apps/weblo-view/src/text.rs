//! Text measuring that matches what `vexlo::overlay::Image::text` draws, so layout and painting
//! agree to the pixel. (Vexlo rasterizes with `ab_glyph`; we walk the same advances and kerning.)
//!
//! Fonts are numbered. 0 is the built-in regular face and 1 the built-in bold one; pages can add
//! more with `@font-face` (see [`Fonts::register_css`]) and [`Fonts::pick`] chooses by `font-family`.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};

struct Face {
    name: String,
    bold: bool,
    italic: bool,
    font: FontRef<'static>,
    data: &'static [u8],
}

pub struct Fonts {
    faces: Vec<Face>,
}

impl Fonts {
    pub fn new(regular: &'static [u8], bold: &'static [u8]) -> Self {
        let face = |data: &'static [u8], bold| Face {
            name: String::new(),
            bold,
            italic: false,
            font: FontRef::try_from_slice(data).expect("built-in font"),
            data,
        };
        Self { faces: vec![face(regular, false), face(bold, true)] }
    }

    /// Adds a font under a family name. The bytes are kept for the life of the program.
    /// Returns its number, or `None` if the data is not a TrueType/OpenType font.
    pub fn register(&mut self, family: &str, bold: bool, italic: bool, data: Vec<u8>) -> Option<usize> {
        self.register_static(family, bold, italic, Box::leak(data.into_boxed_slice()))
    }

    /// Like [`Fonts::register`] for bytes that already live forever (`include_bytes!`).
    pub fn register_static(&mut self, family: &str, bold: bool, italic: bool, data: &'static [u8]) -> Option<usize> {
        let font = FontRef::try_from_slice(data).ok()?;
        self.faces.push(Face { name: family.to_ascii_lowercase(), bold, italic, font, data });
        Some(self.faces.len() - 1)
    }

    pub fn len(&self) -> usize {
        self.faces.len()
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    /// Registers every `@font-face` in `css` whose `src` is a base64 `data:` URL holding a TTF/OTF
    /// (WOFF/WOFF2 are skipped). Returns how many were added.
    pub fn register_css(&mut self, css: &str) -> usize {
        let mut added = 0;
        let mut rest = css;
        while let Some(i) = rest.find("@font-face") {
            rest = &rest[i + 10..];
            let Some(open) = rest.find('{') else { break };
            let Some(close) = rest[open..].find('}') else { break };
            let body = &rest[open + 1..open + close];
            rest = &rest[open + close..];
            let prop = |name: &str| -> Option<String> {
                let mut from = 0;
                while let Some(p) = body[from..].find(name) {
                    let at = from + p;
                    let ok_start = at == 0 || !body.as_bytes()[at - 1].is_ascii_alphanumeric() && body.as_bytes()[at - 1] != b'-';
                    let after = body[at + name.len()..].trim_start();
                    if ok_start && after.starts_with(':') {
                        let v = &after[1..];
                        // a data URL contains ';', so stop at ';' only outside url(...)
                        let end = if v.trim_start().starts_with("url(") || v.contains("url(") && v.find("url(") < v.find(';') {
                            v.find(')').map(|e| v[e..].find(';').map_or(v.len(), |s| e + s)).unwrap_or(v.len())
                        } else {
                            v.find(';').unwrap_or(v.len())
                        };
                        return Some(v[..end].trim().to_string());
                    }
                    from = at + name.len();
                }
                None
            };
            let Some(family) = prop("font-family") else { continue };
            let family = family.trim_matches(|c| c == '"' || c == '\'').to_string();
            let weight = prop("font-weight").unwrap_or_default().to_ascii_lowercase();
            let bold = weight == "bold" || weight.parse::<u32>().is_ok_and(|w| w >= 600);
            let italic = prop("font-style").is_some_and(|s| s.contains("italic") || s.contains("oblique"));
            let Some(src) = prop("src") else { continue };
            let Some(b64) = src.split("base64,").nth(1) else { continue };
            let b64: String = b64.chars().take_while(|c| !matches!(c, '"' | '\'' | ')')).collect();
            let Some(bytes) = base64(&b64) else { continue };
            let bytes = if bytes.starts_with(b"wOFF") { match woff_to_sfnt(&bytes) { Some(b) => b, None => continue } } else { bytes };
            if self.register(&family, bold, italic, bytes).is_some() {
                added += 1;
            }
        }
        added
    }

    /// The face for a `font-family` list and weight/style: the first family that has a face wins.
    /// Families named like `Lexend-Regular` / `Lexend-Bold` (one file per weight, a common way to
    /// embed fonts) switch between each other for bold and italic.
    pub fn pick(&self, families: &[String], bold: bool, italic: bool) -> usize {
        for fam in families {
            let mut fam = fam.to_ascii_lowercase();
            match fam.as_str() {
                "monospace" | "ui-monospace" | "courier" | "courier new" | "consolas" | "menlo" => return usize::from(bold),
                "serif" | "system-ui" | "ui-sans-serif" | "ui-serif" | "arial" | "helvetica" | "helvetica neue" | "segoe ui" | "roboto" | "cursive" | "fantasy" => fam = "sans-serif".into(),
                _ => {}
            }
            let best = |name: &str| {
                self.faces
                    .iter()
                    .enumerate()
                    .skip(2)
                    .filter(|(_, f)| f.name == name)
                    .min_by_key(|(_, f)| (f.bold != bold) as u8 * 2 + (f.italic != italic) as u8)
            };
            if let Some((i, f)) = best(&fam) {
                if (bold && !f.bold) || (italic && !f.italic) {
                    let swapped = [("regular", match (bold, italic) { (true, true) => "bolditalic", (true, false) => "bold", _ => "italic" }), ("bold", "bolditalic")];
                    for (from, to) in swapped {
                        if fam.contains(from) {
                            if let Some((j, _)) = best(&fam.replace(from, to)) {
                                return j;
                            }
                        }
                    }
                }
                return i;
            }
        }
        usize::from(bold)
    }

    /// The raw font bytes, for `Overlay::label_with`.
    pub fn data(&self, font: usize) -> &'static [u8] {
        self.faces[font].data
    }

    fn font(&self, font: usize) -> &FontRef<'static> {
        &self.faces[font].font
    }

    /// `(ascent, descent)` in pixels at `px`. Descent is negative, like in `ab_glyph`.
    pub fn vmetrics(&self, font: usize, px: f32) -> (f32, f32) {
        let s = self.font(font).as_scaled(PxScale::from(px));
        (s.ascent(), s.descent())
    }

    /// Advance width of `text` at `px`, including kerning.
    pub fn width(&self, font: usize, text: &str, px: f32) -> f32 {
        let s = self.font(font).as_scaled(PxScale::from(px));
        let (mut w, mut prev) = (0.0_f32, None);
        for ch in text.chars() {
            let id = s.glyph_id(ch);
            if let Some(p) = prev {
                w += s.kern(p, id);
            }
            w += s.h_advance(id);
            prev = Some(id);
        }
        w
    }
}

/// WOFF 1.0 to a plain TrueType/OpenType file (inflates each table, rebuilds the directory).
pub fn woff_to_sfnt(w: &[u8]) -> Option<Vec<u8>> {
    let be32 = |o: usize| w.get(o..o + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let be16 = |o: usize| w.get(o..o + 2).map(|b| u16::from_be_bytes([b[0], b[1]]) as usize);
    if w.get(..4)? != b"wOFF" {
        return None;
    }
    let flavor = be32(4)?;
    let n = be16(12)?;
    let mut tables = Vec::new();
    for i in 0..n {
        let e = 44 + i * 20;
        let (tag, off, comp, orig, sum) = (w.get(e..e + 4)?, be32(e + 4)?, be32(e + 8)?, be32(e + 12)?, be32(e + 16)?);
        let raw = w.get(off..off + comp)?;
        let data = if comp < orig { miniz_oxide::inflate::decompress_to_vec_zlib(raw).ok()? } else { raw.to_vec() };
        if data.len() != orig {
            return None;
        }
        tables.push((tag.to_vec(), sum, data));
    }
    let mut out = Vec::new();
    out.extend_from_slice(&(flavor as u32).to_be_bytes());
    out.extend_from_slice(&(n as u16).to_be_bytes());
    let mut pow = 1usize;
    let mut log = 0u16;
    while pow * 2 <= n {
        pow *= 2;
        log += 1;
    }
    out.extend_from_slice(&((pow * 16) as u16).to_be_bytes());
    out.extend_from_slice(&log.to_be_bytes());
    out.extend_from_slice(&((n * 16 - pow * 16) as u16).to_be_bytes());
    let mut offset = 12 + n * 16;
    for (tag, sum, data) in &tables {
        out.extend_from_slice(tag);
        out.extend_from_slice(&(*sum as u32).to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        offset += data.len().div_ceil(4) * 4;
    }
    for (_, _, data) in &tables {
        out.extend_from_slice(data);
        out.resize(out.len().div_ceil(4) * 4, 0);
    }
    Some(out)
}

/// Standard base64 (ignores whitespace and `=`).
pub fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_decodes() {
        assert_eq!(base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64("aGVs\nbG8").unwrap(), b"hello");
        assert!(base64("a*b").is_none());
    }

    #[test]
    fn family_names_swap_weights() {
        let mut f = Fonts::new(vexlo::demo::REGULAR, vexlo::demo::BOLD);
        let a = f.register("Lexend-Regular", false, false, vexlo::demo::REGULAR.to_vec()).unwrap();
        let b = f.register("Lexend-Bold", false, false, vexlo::demo::BOLD.to_vec()).unwrap();
        let fam = vec!["Lexend-Regular".to_string(), "sans-serif".to_string()];
        assert_eq!(f.pick(&fam, false, false), a);
        assert_eq!(f.pick(&fam, true, false), b);
        assert_eq!(f.pick(&["nope".into()], true, false), 1);
        assert_eq!(f.pick(&["nope".into()], false, false), 0);
    }
}
