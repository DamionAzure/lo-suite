//! Text commands that change a picture. One language for the `:` prompt, the `process` subcommand and tests.
//!
//! ```text
//! flip-h  flip-v            mirror a frame
//! rotate-cw  rotate-ccw     quarter turns (all frames)
//! resize 32x32              stretch to a new size (crisp, nearest pixel)
//! canvas 24x24              change the canvas without stretching (top-left stays put)
//! trim                      cut away the empty border all frames share
//! pad 1                     add see-through pixels on every side
//! outline [#rrggbb|index]   one-pixel outline around the shape (default: the darkest palette colour)
//! shift 1 0 [wrap]          slide a frame
//! clear                     empty a frame
//! shade 120                 brightness of the whole palette, in percent
//! replace #from #to         turn one palette colour into another
//! compact                   drop unused and duplicate palette colours
//! ms 80                     frame length in milliseconds
//! name Gem                  rename the picture
//! tag walk 1 4  /  untag walk
//! ```
//! Commands that act on one frame take `frame: Some(i)`; with `None` they act on every frame.

use cstlo::art::{parse_hex, SpriteArt, Tag};
use cstlo::color::Rgb;

fn size(s: Option<&str>) -> Result<(usize, usize), String> {
    let s = s.ok_or("expected a size like 32x32")?;
    let (w, h) = s.split_once(['x', 'X', ',']).ok_or("expected a size like 32x32")?;
    match (w.trim().parse::<usize>(), h.trim().parse::<usize>()) {
        (Ok(w), Ok(h)) if (1..=cstlo::art::MAX_SIDE).contains(&w) && (1..=cstlo::art::MAX_SIDE).contains(&h) => Ok((w, h)),
        _ => Err(format!("sizes go from 1 to {}", cstlo::art::MAX_SIDE)),
    }
}

/// Read `WxH` (also used for command-line arguments).
pub fn parse_size(s: &str) -> Result<(usize, usize), String> {
    size(Some(s))
}

fn lum(c: Rgb) -> u32 {
    c.0 as u32 * 3 + c.1 as u32 * 6 + c.2 as u32
}

/// A colour argument: `#rrggbb` (added to the palette if new) or a palette number.
fn color_arg(art: &mut SpriteArt, s: &str) -> Result<u8, String> {
    if let Some(c) = s.starts_with('#').then(|| parse_hex(s)).flatten() {
        return art.add_color(c).ok_or_else(|| format!("the palette is full ({} colours)", cstlo::art::MAX_COLORS));
    }
    match s.parse::<usize>() {
        Ok(i) if i < art.palette.len() => Ok(i as u8),
        _ => Err(format!("'{s}' is not a colour: use #rrggbb or a palette number 0..{}", art.palette.len().saturating_sub(1))),
    }
}

/// Run one command. Returns a short message about what happened.
pub fn apply(art: &mut SpriteArt, cmd: &str, frame: Option<usize>) -> Result<String, String> {
    let mut it = cmd.split_whitespace();
    let Some(op) = it.next() else { return Err("empty command".into()) };
    let rest: Vec<&str> = it.collect();
    let frames: Vec<usize> = match frame {
        Some(f) if f < art.frames.len() => vec![f],
        _ => (0..art.frames.len()).collect(),
    };
    match op {
        "flip-h" => frames.iter().for_each(|&f| art.flip_h(f)),
        "flip-v" => frames.iter().for_each(|&f| art.flip_v(f)),
        "rotate-cw" => art.rotate_cw(),
        "rotate-ccw" => art.rotate_ccw(),
        "resize" => {
            let (w, h) = size(rest.first().copied())?;
            art.resize(w, h);
        }
        "canvas" => {
            let (w, h) = size(rest.first().copied())?;
            art.resize_canvas(w, h);
        }
        "trim" => {
            let (x, y) = art.trim();
            return Ok(if (x, y) == (0, 0) && art.w * art.h > 0 { format!("trimmed (now {}x{})", art.w, art.h) } else { format!("trimmed {x},{y} off the top-left (now {}x{})", art.w, art.h) });
        }
        "pad" => {
            let n: usize = rest.first().map_or(Ok(1), |s| s.parse()).map_err(|_| "pad takes a number of pixels")?;
            art.pad(n.min(64));
        }
        "outline" => {
            let c = match rest.first() {
                Some(s) => color_arg(art, s)?,
                None => match art.palette.iter().enumerate().min_by_key(|(_, c)| lum(**c)) {
                    Some((i, _)) => i as u8,
                    None => art.add_color(Rgb(0, 0, 0)).ok_or("the palette is full")?,
                },
            };
            frames.iter().for_each(|&f| art.outline(f, c));
        }
        "shift" => {
            let nums: Vec<i32> = rest.iter().filter_map(|s| s.parse().ok()).collect();
            let [dx, dy] = nums[..] else { return Err("expected `shift <dx> <dy> [wrap]`".into()) };
            let wrap = rest.contains(&"wrap");
            frames.iter().for_each(|&f| art.shift(f, dx, dy, wrap));
        }
        "clear" => frames.iter().for_each(|&f| art.clear(f)),
        "shade" => {
            let pct: f32 = rest.first().and_then(|s| s.trim_end_matches('%').parse().ok()).ok_or("expected `shade <percent>`, e.g. shade 120")?;
            art.map_palette(|c| c.scale(pct / 100.0));
        }
        "replace" => {
            let [a, b] = rest[..] else { return Err("expected `replace <colour> <colour>`".into()) };
            let (a, b) = (color_arg(art, a)?, color_arg(art, b)?);
            art.replace_color(a, b);
        }
        "compact" => {
            let n = art.compact_palette();
            return Ok(format!("removed {n} unused or duplicate colours ({} left)", art.palette.len()));
        }
        "ms" => {
            let ms: u32 = rest.first().and_then(|s| s.parse().ok()).filter(|m| (1..=60_000).contains(m)).ok_or("expected a length in ms, 1 to 60000")?;
            frames.iter().for_each(|&f| art.frames[f].ms = ms);
        }
        "name" => art.name = rest.join(" "),
        "tag" => {
            let [name, a, b] = rest[..] else { return Err("expected `tag <name> <first> <last>`".into()) };
            let (Ok(first), Ok(last)) = (a.parse::<usize>(), b.parse::<usize>()) else { return Err("frame numbers should be whole numbers (the first frame is 0)".into()) };
            if first > last || last >= art.frames.len() {
                return Err(format!("frames must be within 0..{}", art.frames.len() - 1));
            }
            art.tags.retain(|t| t.name != name);
            art.tags.push(Tag { name: name.to_string(), first, last });
        }
        "untag" => {
            let n = art.tags.len();
            art.tags.retain(|t| Some(t.name.as_str()) != rest.first().copied());
            if art.tags.len() == n {
                return Err("no such tag".into());
            }
        }
        other => return Err(format!("unknown command '{other}'")),
    }
    Ok(format!("{op}: ok"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn art() -> SpriteArt {
        let mut a = SpriteArt::new("t", 4, 2);
        a.set(0, 0, 0, Some(1));
        a
    }

    #[test]
    fn commands_change_the_picture() {
        let mut a = art();
        apply(&mut a, "flip-h", Some(0)).unwrap();
        assert_eq!(a.get(0, 3, 0), Some(1));
        apply(&mut a, "rotate-cw", None).unwrap();
        assert_eq!((a.w, a.h), (2, 4));
        apply(&mut a, "resize 8x8", None).unwrap();
        assert_eq!((a.w, a.h), (8, 8));
        apply(&mut a, "trim", None).unwrap();
        apply(&mut a, "pad 2", None).unwrap();
        apply(&mut a, "outline #000000", None).unwrap();
        assert!(a.palette.contains(&Rgb(0, 0, 0)));
        apply(&mut a, "compact", None).unwrap();
        assert_eq!(a.palette.len(), 2, "the shape colour and the outline");
        apply(&mut a, "name Big Gem", None).unwrap();
        assert_eq!(a.name, "Big Gem");
        a.validate().unwrap();
    }

    #[test]
    fn frame_scope_and_misc() {
        let mut a = art();
        a.add_frame(0, true);
        apply(&mut a, "clear", Some(1)).unwrap();
        assert_eq!(a.get(0, 0, 0), Some(1));
        assert_eq!(a.get(1, 0, 0), None);
        apply(&mut a, "ms 40", None).unwrap();
        assert!(a.frames.iter().all(|f| f.ms == 40));
        apply(&mut a, "tag run 0 1", None).unwrap();
        apply(&mut a, "tag run 1 1", None).unwrap();
        assert_eq!(a.tags.len(), 1, "tagging again replaces");
        apply(&mut a, "untag run", None).unwrap();
        assert!(a.tags.is_empty());
        apply(&mut a, "shift 1 0", Some(0)).unwrap();
        assert_eq!(a.get(0, 1, 0), Some(1));
        apply(&mut a, "shade 50", None).unwrap();
        apply(&mut a, "replace 0 1", None).unwrap();
        apply(&mut a, "outline", Some(0)).unwrap();
    }

    #[test]
    fn mistakes_are_explained() {
        let mut a = art();
        for bad in ["", "wobble", "resize", "resize 0x4", "resize 9999x2", "outline #zzz", "outline 99", "shift 1", "tag x 3 1", "tag x 0 9", "untag nope", "ms 0", "shade", "replace 1"] {
            let before = a.clone();
            assert!(apply(&mut a, bad, None).is_err(), "{bad:?} should fail");
            assert_eq!(a, before, "{bad:?} must not change anything");
        }
        assert_eq!(parse_size("12x7"), Ok((12, 7)));
    }
}
