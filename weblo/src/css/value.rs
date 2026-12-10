//! Typed values for the properties a renderer needs most: colors, lengths, numbers, keywords.
//! Everything takes component values (what a `Declaration` holds), so `var()` must already be resolved.

use super::colors::NAMED_COLORS;
use super::syntax::{trim_ws, Component};
use super::tokenizer::Token;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    /// 0 = transparent, 255 = opaque.
    pub a: u8,
}

impl Color {
    pub const TRANSPARENT: Color = Color { r: 0, g: 0, b: 0, a: 0 };

    pub fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }

    /// `[r, g, b, a]` in 0..1, the format Vexlo's overlay API uses.
    pub fn to_f32(self) -> [f32; 4] {
        [self.r as f32 / 255.0, self.g as f32 / 255.0, self.b as f32 / 255.0, self.a as f32 / 255.0]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CssColor {
    /// `currentcolor`: whatever the element's `color` property is.
    CurrentColor,
    Rgba(Color),
}

pub fn parse_color_str(s: &str) -> Option<CssColor> {
    parse_color(&super::syntax::parse_components(s))
}

/// `#rgb`, `#rrggbb[aa]`, `rgb()/rgba()`, `hsl()/hsla()`, `hwb()`, named colors, `transparent`, `currentcolor`.
/// (Not yet: `lab()`, `oklch()`, `color()`, `color-mix()`.)
pub fn parse_color(comps: &[Component]) -> Option<CssColor> {
    let comps = trim_ws(comps);
    let [one] = comps else { return None };
    match one {
        Component::Token(Token::Hash { value, .. }) => parse_hex(value).map(CssColor::Rgba),
        Component::Token(Token::Ident(name)) => {
            let n = name.to_ascii_lowercase();
            match n.as_str() {
                "currentcolor" => Some(CssColor::CurrentColor),
                "transparent" => Some(CssColor::Rgba(Color::TRANSPARENT)),
                _ => NAMED_COLORS
                    .binary_search_by(|(k, _)| (*k).cmp(n.as_str()))
                    .ok()
                    .map(|i| CssColor::Rgba(Color::rgb(NAMED_COLORS[i].1.0, NAMED_COLORS[i].1.1, NAMED_COLORS[i].1.2))),
            }
        }
        Component::Function(f) => {
            let args = color_args(&f.args)?;
            let name = f.name.to_ascii_lowercase();
            let alpha = match args.get(3) {
                Some(a) => channel_fraction(a)?,
                None => 1.0,
            };
            if args.len() < 3 {
                return None;
            }
            let rgba = |r: f64, g: f64, b: f64| {
                Some(CssColor::Rgba(Color { r: to_u8(r), g: to_u8(g), b: to_u8(b), a: to_u8(alpha * 255.0) }))
            };
            match name.as_str() {
                "rgb" | "rgba" => {
                    let ch = |a: &Arg| match a {
                        Arg::Num(n) => Some(*n),
                        Arg::Pct(p) => Some(p * 2.55),
                        _ => None,
                    };
                    rgba(ch(&args[0])?, ch(&args[1])?, ch(&args[2])?)
                }
                "hsl" | "hsla" => {
                    let h = hue(&args[0])?;
                    let (s, l) = (pct(&args[1])?, pct(&args[2])?);
                    let (r, g, b) = hsl_to_rgb(h, s, l);
                    rgba(r * 255.0, g * 255.0, b * 255.0)
                }
                "hwb" => {
                    let h = hue(&args[0])?;
                    let (w, bk) = (pct(&args[1])?, pct(&args[2])?);
                    let (w, bk) = if w + bk > 1.0 { (w / (w + bk), bk / (w + bk)) } else { (w, bk) };
                    let (r, g, b) = hsl_to_rgb(h, 1.0, 0.5);
                    let f = |c: f64| (c * (1.0 - w - bk) + w) * 255.0;
                    rgba(f(r), f(g), f(b))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

enum Arg {
    Num(f64),
    Pct(f64),
    /// number with an angle unit, in degrees
    Angle(f64),
    None,
}

/// Splits `r, g, b[, a]` or `r g b [/ a]` into up to 4 arguments.
fn color_args(args: &[Component]) -> Option<Vec<Arg>> {
    let mut out = Vec::new();
    for c in args {
        match c {
            c if c.is_whitespace() || c.is_comma() || c.is_delim('/') => {}
            Component::Token(Token::Number(n)) => out.push(Arg::Num(n.value)),
            Component::Token(Token::Percentage(n)) => out.push(Arg::Pct(n.value)),
            Component::Token(Token::Dimension(n, u)) => {
                let deg = match u.to_ascii_lowercase().as_str() {
                    "deg" => n.value,
                    "grad" => n.value * 0.9,
                    "rad" => n.value.to_degrees(),
                    "turn" => n.value * 360.0,
                    _ => return None,
                };
                out.push(Arg::Angle(deg));
            }
            Component::Token(Token::Ident(i)) if i.eq_ignore_ascii_case("none") => out.push(Arg::None),
            _ => return None,
        }
    }
    (out.len() == 3 || out.len() == 4).then_some(out)
}

fn channel_fraction(a: &Arg) -> Option<f64> {
    match a {
        Arg::Num(n) => Some(n.clamp(0.0, 1.0)),
        Arg::Pct(p) => Some((p / 100.0).clamp(0.0, 1.0)),
        Arg::None => Some(0.0),
        _ => None,
    }
}

fn hue(a: &Arg) -> Option<f64> {
    match a {
        Arg::Num(n) | Arg::Angle(n) => Some(n.rem_euclid(360.0)),
        Arg::None => Some(0.0),
        _ => None,
    }
}

fn pct(a: &Arg) -> Option<f64> {
    match a {
        Arg::Pct(p) => Some((p / 100.0).clamp(0.0, 1.0)),
        Arg::Num(n) => Some((n / 100.0).clamp(0.0, 1.0)), // legacy-tolerant
        Arg::None => Some(0.0),
        _ => None,
    }
}

fn to_u8(v: f64) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (f64, f64, f64) {
    let a = s * l.min(1.0 - l);
    let f = |n: f64| {
        let k = (n + h / 30.0) % 12.0;
        l - a * (k - 3.0).min(9.0 - k).min(1.0).max(-1.0)
    };
    (f(0.0), f(8.0), f(4.0))
}

fn parse_hex(h: &str) -> Option<Color> {
    if !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let d = |i: usize| u8::from_str_radix(&h[i..i + 1], 16).ok().map(|v| v * 17);
    let p = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    match h.len() {
        3 => Some(Color::rgb(d(0)?, d(1)?, d(2)?)),
        4 => Some(Color { r: d(0)?, g: d(1)?, b: d(2)?, a: d(3)? }),
        6 => Some(Color::rgb(p(0)?, p(2)?, p(4)?)),
        8 => Some(Color { r: p(0)?, g: p(2)?, b: p(4)?, a: p(6)? }),
        _ => None,
    }
}

// ---- lengths ------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LengthUnit {
    Px,
    Em,
    Rem,
    Ex,
    Ch,
    Vw,
    Vh,
    Vmin,
    Vmax,
    Cm,
    Mm,
    In,
    Pt,
    Pc,
    Q,
    Percent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Length {
    pub value: f64,
    pub unit: LengthUnit,
}

/// What relative units need in order to become pixels.
#[derive(Clone, Copy, Debug)]
pub struct LengthContext {
    /// The element's own `font-size`, in px (for `em`).
    pub font_size: f64,
    /// The root element's `font-size`, in px (for `rem`).
    pub root_font_size: f64,
    pub viewport: (f64, f64),
    /// What `100%` means for this property (a containing block width, usually).
    pub percent_base: f64,
}

impl Default for LengthContext {
    fn default() -> Self {
        LengthContext { font_size: 16.0, root_font_size: 16.0, viewport: (1280.0, 720.0), percent_base: 0.0 }
    }
}

impl Length {
    pub fn to_px(self, cx: &LengthContext) -> f64 {
        let v = self.value;
        match self.unit {
            LengthUnit::Px => v,
            LengthUnit::Em => v * cx.font_size,
            LengthUnit::Rem => v * cx.root_font_size,
            LengthUnit::Ex | LengthUnit::Ch => v * cx.font_size * 0.5,
            LengthUnit::Vw => v * cx.viewport.0 / 100.0,
            LengthUnit::Vh => v * cx.viewport.1 / 100.0,
            LengthUnit::Vmin => v * cx.viewport.0.min(cx.viewport.1) / 100.0,
            LengthUnit::Vmax => v * cx.viewport.0.max(cx.viewport.1) / 100.0,
            LengthUnit::Cm => v * 96.0 / 2.54,
            LengthUnit::Mm => v * 96.0 / 25.4,
            LengthUnit::In => v * 96.0,
            LengthUnit::Pt => v * 96.0 / 72.0,
            LengthUnit::Pc => v * 16.0,
            LengthUnit::Q => v * 96.0 / 101.6,
            LengthUnit::Percent => v * cx.percent_base / 100.0,
        }
    }
}

/// A single `<length>` or `<percentage>` (a bare `0` is accepted too).
pub fn parse_length(comps: &[Component]) -> Option<Length> {
    let [one] = trim_ws(comps) else { return None };
    length_of(one)
}

pub(crate) fn length_of(c: &Component) -> Option<Length> {
    match c {
        Component::Token(Token::Number(n)) if n.value == 0.0 => Some(Length { value: 0.0, unit: LengthUnit::Px }),
        Component::Token(Token::Percentage(n)) => Some(Length { value: n.value, unit: LengthUnit::Percent }),
        Component::Token(Token::Dimension(n, u)) => {
            let unit = match u.to_ascii_lowercase().as_str() {
                "px" => LengthUnit::Px,
                "em" => LengthUnit::Em,
                "rem" => LengthUnit::Rem,
                "ex" => LengthUnit::Ex,
                "ch" => LengthUnit::Ch,
                "vw" | "dvw" | "svw" | "lvw" => LengthUnit::Vw,
                "vh" | "dvh" | "svh" | "lvh" => LengthUnit::Vh,
                "vmin" => LengthUnit::Vmin,
                "vmax" => LengthUnit::Vmax,
                "cm" => LengthUnit::Cm,
                "mm" => LengthUnit::Mm,
                "in" => LengthUnit::In,
                "pt" => LengthUnit::Pt,
                "pc" => LengthUnit::Pc,
                "q" => LengthUnit::Q,
                _ => return None,
            };
            Some(Length { value: n.value, unit })
        }
        _ => None,
    }
}

pub fn parse_number(comps: &[Component]) -> Option<f64> {
    match trim_ws(comps) {
        [Component::Token(Token::Number(n))] => Some(n.value),
        _ => None,
    }
}

/// A single keyword, lower-cased: `"none"`, `"flex"`, `"bold"`, ...
pub fn parse_keyword(comps: &[Component]) -> Option<String> {
    match trim_ws(comps) {
        [Component::Token(Token::Ident(s))] => Some(s.to_ascii_lowercase()),
        _ => None,
    }
}

/// Up to four lengths, expanded the way `margin`/`padding` shorthands are: `[top, right, bottom, left]`.
pub fn parse_box_lengths(comps: &[Component]) -> Option<[Length; 4]> {
    let v: Vec<Length> = comps.iter().filter(|c| !c.is_whitespace()).map(length_of).collect::<Option<_>>()?;
    match v.as_slice() {
        [a] => Some([*a, *a, *a, *a]),
        [a, b] => Some([*a, *b, *a, *b]),
        [a, b, c] => Some([*a, *b, *c, *b]),
        [a, b, c, d] => Some([*a, *b, *c, *d]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgba(s: &str) -> Option<(u8, u8, u8, u8)> {
        match parse_color_str(s)? {
            CssColor::Rgba(c) => Some((c.r, c.g, c.b, c.a)),
            CssColor::CurrentColor => None,
        }
    }

    #[test]
    fn colors() {
        assert_eq!(rgba("#f80"), Some((255, 136, 0, 255)));
        assert_eq!(rgba("#ff8800cc"), Some((255, 136, 0, 204)));
        assert_eq!(rgba("RebeccaPurple"), Some((102, 51, 153, 255)));
        assert_eq!(rgba("rgb(255, 0, 128)"), Some((255, 0, 128, 255)));
        assert_eq!(rgba("rgb(100% 0% 0% / 50%)"), Some((255, 0, 0, 128)));
        assert_eq!(rgba("rgba(0,0,0,.5)"), Some((0, 0, 0, 128)));
        assert_eq!(rgba("hsl(120deg 100% 50%)"), Some((0, 255, 0, 255)));
        assert_eq!(rgba("hsl(0, 100%, 50%)"), Some((255, 0, 0, 255)));
        assert_eq!(rgba("hsl(0.5turn 100% 50%)"), Some((0, 255, 255, 255)));
        assert_eq!(rgba("hwb(0 0% 0%)"), Some((255, 0, 0, 255)));
        assert_eq!(rgba("transparent"), Some((0, 0, 0, 0)));
        assert_eq!(parse_color_str("CurrentColor"), Some(CssColor::CurrentColor));
        assert_eq!(rgba("#12"), None);
        assert_eq!(rgba("notacolor"), None);
        assert_eq!(rgba("rgb(1 2)"), None);
    }

    #[test]
    fn lengths() {
        let p = |s: &str| parse_length(&super::super::syntax::parse_components(s));
        let cx = LengthContext { font_size: 20.0, root_font_size: 10.0, viewport: (1000.0, 500.0), percent_base: 200.0 };
        assert_eq!(p("2em").unwrap().to_px(&cx), 40.0);
        assert_eq!(p("2rem").unwrap().to_px(&cx), 20.0);
        assert_eq!(p("10vw").unwrap().to_px(&cx), 100.0);
        assert_eq!(p("50%").unwrap().to_px(&cx), 100.0);
        assert_eq!(p("1in").unwrap().to_px(&cx), 96.0);
        assert_eq!(p("0").unwrap().to_px(&cx), 0.0);
        assert!(p("5").is_none() && p("5furlongs").is_none());
        let b = parse_box_lengths(&super::super::syntax::parse_components("1px 2px 3px")).unwrap();
        assert_eq!(b.map(|l| l.value), [1.0, 2.0, 3.0, 2.0]);
    }
}
