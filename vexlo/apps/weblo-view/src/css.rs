//! Turns Weblo's computed styles into what layout and painting need: taffy styles, border
//! edges, colors, and text properties. Weblo hands out *specified* values (`2em`, `1px solid red`),
//! so this is where units become pixels and shorthands Weblo does not expand get parsed.

use std::slice::from_ref;

use taffy::prelude::*;
use weblo::css::syntax::Component;
use weblo::css::value::{
    CssColor, Length, LengthContext, LengthUnit, parse_box_lengths, parse_color, parse_keyword, parse_length, parse_number,
};
use weblo::style::ComputedStyle;

use crate::text::Fonts;
use crate::inline::{Align, Run, WhiteSpace};

/// Things relative units need that are not per element.
#[derive(Clone, Copy, Debug)]
pub struct Env {
    pub viewport: (f64, f64),
    pub root_fs: f64,
}

pub fn cx(fs: f64, env: &Env) -> LengthContext {
    LengthContext { font_size: fs, root_font_size: env.root_fs, viewport: env.viewport, percent_base: 0.0 }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    None,
    Block,
    Flex,
    /// `inline-block` (buttons, inputs, images): a box that sits in a line of text.
    InlineBlock,
    Inline,
}

pub fn kind(style: &ComputedStyle) -> Kind {
    match style.display().as_str() {
        "none" => Kind::None,
        "flex" => Kind::Flex,
        "inline-block" | "inline-flex" | "inline-table" | "inline-grid" => Kind::InlineBlock,
        // Tables, grid and list items are laid out as plain blocks for now.
        "block" | "list-item" | "table" | "grid" | "flow-root" | "table-row" | "table-row-group" | "table-header-group"
        | "table-footer-group" | "table-caption" => Kind::Block,
        _ => Kind::Inline,
    }
}

pub fn is_list_item(style: &ComputedStyle) -> bool {
    style.display() == "list-item"
}

// ---- lengths ---------------------------------------------------------------------------

fn one(style: &ComputedStyle, name: &str) -> Option<Length> {
    style.get(name).and_then(parse_length)
}

/// A margin/padding side. Weblo expands `padding: 1px 2px` into `padding-top`... but not when the
/// value contains `var()` (`padding: var(--gap)`), so fall back to reading the shorthand.
fn side_len(style: &ComputedStyle, name: &str) -> Option<Length> {
    one(style, name).or_else(|| {
        let (shorthand, side) = name.rsplit_once('-')?;
        let i = ["top", "right", "bottom", "left"].iter().position(|s| *s == side)?;
        style.get(shorthand).and_then(parse_box_lengths).map(|b| b[i])
    })
}

fn to_px(l: Length, cx: &LengthContext) -> f32 {
    l.to_px(cx) as f32
}

fn dim(style: &ComputedStyle, name: &str, cx: &LengthContext) -> Dimension {
    match one(style, name) {
        Some(l) if l.unit == LengthUnit::Percent => Dimension::percent(l.value as f32 / 100.0),
        Some(l) => Dimension::length(to_px(l, cx)),
        None => Dimension::auto(),
    }
}

/// Margins default to 0; only an explicit `auto` is auto (that is what centers a block).
fn lpa(style: &ComputedStyle, name: &str, cx: &LengthContext) -> LengthPercentageAuto {
    match side_len(style, name) {
        Some(l) if l.unit == LengthUnit::Percent => LengthPercentageAuto::percent(l.value as f32 / 100.0),
        Some(l) => LengthPercentageAuto::length(to_px(l, cx)),
        None if style.keyword(name).as_deref() == Some("auto") => LengthPercentageAuto::auto(),
        None => LengthPercentageAuto::length(0.0),
    }
}

fn lp(style: &ComputedStyle, name: &str, cx: &LengthContext) -> LengthPercentage {
    match side_len(style, name) {
        Some(l) if l.unit == LengthUnit::Percent => LengthPercentage::percent(l.value as f32 / 100.0),
        Some(l) => LengthPercentage::length(to_px(l, cx)),
        None => LengthPercentage::length(0.0),
    }
}

// ---- colors ----------------------------------------------------------------------------

pub fn rgba(c: weblo::css::value::Color) -> [f32; 4] {
    c.to_f32()
}

/// `background-color`, or a color found inside the `background` shorthand. Fully transparent is `None`.
pub fn background(style: &ComputedStyle) -> Option<[f32; 4]> {
    let c = style.color("background-color").or_else(|| {
        style.get("background")?.iter().filter(|c| !c.is_whitespace()).find_map(|c| match parse_color(from_ref(c))? {
            CssColor::Rgba(c) => Some(c),
            CssColor::CurrentColor => None,
        })
    })?;
    (c.a > 0).then(|| rgba(c))
}

pub fn text_color(style: &ComputedStyle) -> [f32; 4] {
    style.color("color").map(rgba).unwrap_or([0.0, 0.0, 0.0, 1.0])
}

// ---- borders ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default)]
pub struct Edge {
    pub w: f32,
    pub color: [f32; 4],
}

#[derive(Default)]
struct Shorthand {
    width: Option<f32>,
    style: Option<String>,
    color: Option<[f32; 4]>,
}

const BORDER_STYLES: &[&str] = &["none", "hidden", "solid", "dashed", "dotted", "double", "groove", "ridge", "inset", "outset"];

fn width_keyword(kw: &str) -> Option<f32> {
    match kw {
        "thin" => Some(1.0),
        "medium" => Some(3.0),
        "thick" => Some(5.0),
        _ => None,
    }
}

fn parse_border_shorthand(comps: Option<&[Component]>, cx: &LengthContext) -> Shorthand {
    let mut out = Shorthand::default();
    for c in comps.unwrap_or(&[]).iter().filter(|c| !c.is_whitespace()) {
        if let Some(l) = parse_length(from_ref(c)) {
            out.width = Some(to_px(l, cx));
        } else if let Some(kw) = parse_keyword(from_ref(c)) {
            if let Some(w) = width_keyword(&kw) {
                out.width = Some(w);
            } else if BORDER_STYLES.contains(&kw.as_str()) {
                out.style = Some(kw);
            } else if let Some(CssColor::Rgba(col)) = parse_color(from_ref(c)) {
                out.color = Some(rgba(col));
            }
        } else if let Some(CssColor::Rgba(col)) = parse_color(from_ref(c)) {
            out.color = Some(rgba(col));
        }
    }
    out
}

/// `[top, right, bottom, left]`. Weblo expands `border-width/-color/-style` but not `border` or
/// `border-top`, so those shorthands are read here. All styles draw as solid lines.
pub fn borders(style: &ComputedStyle, cx: &LengthContext) -> [Edge; 4] {
    let all = parse_border_shorthand(style.get("border"), cx);
    let current = text_color(style);
    ["top", "right", "bottom", "left"].map(|side| {
        let sh = parse_border_shorthand(style.get(&format!("border-{side}")), cx);
        let width = style
            .get(&format!("border-{side}-width"))
            .and_then(|v| {
                parse_length(v).map(|l| to_px(l, cx)).or_else(|| parse_keyword(v).and_then(|k| width_keyword(&k)))
            })
            .or(sh.width)
            .or(all.width);
        let bstyle = style.keyword(&format!("border-{side}-style")).or(sh.style.clone()).or(all.style.clone());
        let color = style
            .color(&format!("border-{side}-color"))
            .map(rgba)
            .or(sh.color)
            .or(all.color)
            .unwrap_or(current);
        let w = match bstyle.as_deref() {
            None | Some("none" | "hidden") => 0.0,
            Some(_) => width.unwrap_or(3.0),
        };
        Edge { w, color }
    })
}

// ---- taffy ----------------------------------------------------------------------------

fn flex_direction(kw: &str) -> FlexDirection {
    match kw {
        "column" => FlexDirection::Column,
        "row-reverse" => FlexDirection::RowReverse,
        "column-reverse" => FlexDirection::ColumnReverse,
        _ => FlexDirection::Row,
    }
}

fn justify(kw: &str) -> Option<JustifyContent> {
    Some(match kw {
        "flex-start" | "start" | "left" => JustifyContent::FlexStart,
        "flex-end" | "end" | "right" => JustifyContent::FlexEnd,
        "center" => JustifyContent::Center,
        "space-between" => JustifyContent::SpaceBetween,
        "space-around" => JustifyContent::SpaceAround,
        "space-evenly" => JustifyContent::SpaceEvenly,
        "stretch" => JustifyContent::Stretch,
        _ => return None,
    })
}

fn align(kw: &str) -> Option<AlignItems> {
    Some(match kw {
        "flex-start" | "start" => AlignItems::FlexStart,
        "flex-end" | "end" => AlignItems::FlexEnd,
        "center" => AlignItems::Center,
        "baseline" => AlignItems::Baseline,
        "stretch" => AlignItems::Stretch,
        _ => return None,
    })
}

/// `flex: <grow> [<shrink>] [<basis>]`, `flex: none`, `flex: auto`.
fn flex_shorthand(comps: &[Component], cx: &LengthContext) -> Option<(f32, f32, Dimension)> {
    let parts: Vec<&Component> = comps.iter().filter(|c| !c.is_whitespace()).collect();
    if let [only] = parts.as_slice() {
        match parse_keyword(from_ref(*only)).as_deref() {
            Some("none") => return Some((0.0, 0.0, Dimension::auto())),
            Some("auto") => return Some((1.0, 1.0, Dimension::auto())),
            _ => {}
        }
    }
    let (mut nums, mut basis) = (Vec::new(), None);
    for c in parts {
        if let Some(n) = parse_number(from_ref(c)) {
            nums.push(n as f32);
        } else if let Some(l) = parse_length(from_ref(c)) {
            basis = Some(if l.unit == LengthUnit::Percent {
                Dimension::percent(l.value as f32 / 100.0)
            } else {
                Dimension::length(to_px(l, cx))
            });
        }
    }
    let grow = *nums.first()?;
    let shrink = nums.get(1).copied().unwrap_or(1.0);
    // `flex: 1` means a zero basis, so equal grows give equal widths.
    Some((grow, shrink, basis.unwrap_or(Dimension::length(0.0))))
}

fn gap(style: &ComputedStyle, cx: &LengthContext) -> Size<LengthPercentage> {
    let to = |l: Length| if l.unit == LengthUnit::Percent { LengthPercentage::percent(l.value as f32 / 100.0) } else { LengthPercentage::length(to_px(l, cx)) };
    let mut row = LengthPercentage::length(0.0);
    let mut col = LengthPercentage::length(0.0);
    if let Some(v) = style.get("gap") {
        let ls: Vec<Length> = v.iter().filter(|c| !c.is_whitespace()).filter_map(|c| parse_length(from_ref(c))).collect();
        match ls.as_slice() {
            [a] => (row, col) = (to(*a), to(*a)),
            [a, b, ..] => (row, col) = (to(*a), to(*b)),
            _ => {}
        }
    }
    if let Some(l) = one(style, "row-gap") {
        row = to(l);
    }
    if let Some(l) = one(style, "column-gap") {
        col = to(l);
    }
    Size { width: col, height: row }
}

/// The taffy style of an element that becomes a box. Inline-level elements that need a box of
/// their own (inline-block and friends) are treated as block boxes.
///
/// `cells` is `Some(cell size)` for a Grid box: its padding and border are rounded to whole cells
/// here, so the box layout reserves exactly the rows and columns the painter will use.
pub fn taffy_style(style: &ComputedStyle, cx: &LengthContext, k: Kind, borders: &[Edge; 4], cells: Option<(f32, f32)>) -> Style {
    let mut s = Style::default();
    s.display = if k == Kind::Flex { Display::Flex } else { Display::Block };
    s.box_sizing = if style.keyword("box-sizing").as_deref() == Some("border-box") {
        BoxSizing::BorderBox
    } else {
        BoxSizing::ContentBox
    };
    s.size = Size { width: dim(style, "width", cx), height: dim(style, "height", cx) };
    s.min_size = Size { width: dim(style, "min-width", cx), height: dim(style, "min-height", cx) };
    s.max_size = Size { width: dim(style, "max-width", cx), height: dim(style, "max-height", cx) };
    s.margin = Rect {
        left: lpa(style, "margin-left", cx),
        right: lpa(style, "margin-right", cx),
        top: lpa(style, "margin-top", cx),
        bottom: lpa(style, "margin-bottom", cx),
    };
    s.padding = Rect {
        left: lp(style, "padding-left", cx),
        right: lp(style, "padding-right", cx),
        top: lp(style, "padding-top", cx),
        bottom: lp(style, "padding-bottom", cx),
    };
    s.border = Rect {
        top: LengthPercentage::length(borders[0].w),
        right: LengthPercentage::length(borders[1].w),
        bottom: LengthPercentage::length(borders[2].w),
        left: LengthPercentage::length(borders[3].w),
    };
    if let Some((cw, ch)) = cells {
        let snap = |v: f32, cell: f32| LengthPercentage::length((v / cell).round() * cell);
        let pad = |name: &str| side_len(style, name).filter(|l| l.unit != LengthUnit::Percent).map_or(0.0, |l| to_px(l, cx));
        s.padding = Rect {
            left: snap(pad("padding-left"), cw),
            right: snap(pad("padding-right"), cw),
            top: snap(pad("padding-top"), ch),
            bottom: snap(pad("padding-bottom"), ch),
        };
        s.border = Rect {
            top: snap(borders[0].w, ch),
            right: snap(borders[1].w, cw),
            bottom: snap(borders[2].w, ch),
            left: snap(borders[3].w, cw),
        };
    }
    if k == Kind::Flex {
        // `flex-flow: <direction> <wrap>` is shorthand for the two properties below (which win if also set).
        if let Some(v) = style.get("flex-flow") {
            for c in v.iter().filter(|c| !c.is_whitespace()) {
                match weblo::css::value::parse_keyword(from_ref(c)).as_deref() {
                    Some(kw @ ("row" | "column" | "row-reverse" | "column-reverse")) => s.flex_direction = flex_direction(kw),
                    Some("wrap" | "wrap-reverse") => s.flex_wrap = FlexWrap::Wrap,
                    _ => {}
                }
            }
        }
        if let Some(kw) = style.keyword("flex-direction") {
            s.flex_direction = flex_direction(&kw);
        }
        if style.keyword("flex-wrap").as_deref() == Some("wrap") {
            s.flex_wrap = FlexWrap::Wrap;
        }
        s.justify_content = style.keyword("justify-content").and_then(|k| justify(&k));
        s.align_items = style.keyword("align-items").and_then(|k| align(&k));
        s.gap = gap(style, cx);
    }
    s.align_self = style.keyword("align-self").and_then(|k| align(&k));
    if let Some((g, sh, b)) = style.get("flex").and_then(|v| flex_shorthand(v, cx)) {
        (s.flex_grow, s.flex_shrink, s.flex_basis) = (g, sh, b);
    }
    if let Some(n) = style.number("flex-grow") {
        s.flex_grow = n as f32;
    }
    if let Some(n) = style.number("flex-shrink") {
        s.flex_shrink = n as f32;
    }
    if one(style, "flex-basis").is_some() {
        s.flex_basis = dim(style, "flex-basis", cx);
    }
    s
}

// ---- text -----------------------------------------------------------------------------

pub fn is_bold(style: &ComputedStyle) -> bool {
    match style.get("font-weight") {
        Some(v) => match parse_keyword(v).as_deref() {
            Some("bold" | "bolder") => true,
            Some(_) => false,
            None => parse_number(v).is_some_and(|n| n >= 600.0),
        },
        None => false,
    }
}

fn line_height(style: &ComputedStyle, fs: f32, cx: &LengthContext) -> f32 {
    let Some(v) = style.get("line-height") else { return fs * 1.2 };
    if let Some(l) = parse_length(v) {
        return if l.unit == LengthUnit::Percent { fs * l.value as f32 / 100.0 } else { to_px(l, cx) };
    }
    parse_number(v).map(|n| fs * n as f32).unwrap_or(fs * 1.2)
}

/// The `font-family` list, in order (quotes removed, generic names kept).
pub fn font_families(style: &ComputedStyle) -> Vec<String> {
    use weblo::css::tokenizer::Token;
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in style.get("font-family").unwrap_or(&[]) {
        match c {
            Component::Token(Token::Ident(s)) | Component::Token(Token::String(s)) => {
                if !cur.is_empty() {
                    cur.push(' ');
                }
                cur.push_str(s);
            }
            Component::Token(Token::Comma) => out.push(std::mem::take(&mut cur)),
            _ => {}
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn is_italic(style: &ComputedStyle) -> bool {
    matches!(style.keyword("font-style").as_deref(), Some("italic" | "oblique"))
}

pub fn run_style(style: &ComputedStyle, fs: f32, env: &Env, fonts: &Fonts) -> Run {
    let font = fonts.pick(&font_families(style), is_bold(style), is_italic(style));
    Run { px: fs, font, color: text_color(style), lh: line_height(style, fs, &cx(fs as f64, env)), node: None }
}

pub fn text_align(style: &ComputedStyle) -> Align {
    match style.keyword("text-align").as_deref() {
        Some("center") => Align::Center,
        Some("right" | "end") => Align::Right,
        _ => Align::Left,
    }
}

pub fn white_space(style: &ComputedStyle) -> WhiteSpace {
    match style.keyword("white-space").as_deref() {
        Some("pre") => WhiteSpace { preserve: true, wrap: false },
        Some("pre-wrap") => WhiteSpace { preserve: true, wrap: true },
        Some("nowrap") => WhiteSpace { preserve: false, wrap: false },
        _ => WhiteSpace::NORMAL,
    }
}

// ---- positioning -----------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pos {
    Static,
    Absolute,
    Fixed,
}

pub fn position(style: &ComputedStyle) -> Pos {
    match style.keyword("position").as_deref() {
        Some("absolute") => Pos::Absolute,
        Some("fixed") => Pos::Fixed,
        _ => Pos::Static,
    }
}

/// Turns a taffy style into an absolutely positioned one. `fixed` boxes are measured against the
/// window (`viewport`), so `height: 100%` means the window's height, not the document's.
/// Other absolute boxes use taffy's rule: relative to their parent box.
pub fn apply_position(s: &mut Style, style: &ComputedStyle, cx: &LengthContext, viewport: (f32, f32), fixed: bool) {
    s.position = Position::Absolute;
    // Resolve a length (percent against `base` for fixed boxes) to px.
    let px = |name: &str, base: f32| -> Option<f32> {
        one(style, name).map(|l| if l.unit == LengthUnit::Percent { l.value as f32 / 100.0 * base } else { to_px(l, cx) })
    };
    if fixed {
        let (left, right) = (px("left", viewport.0), px("right", viewport.0));
        let (top, bottom) = (px("top", viewport.1), px("bottom", viewport.1));
        let (mut w, mut h) = (px("width", viewport.0), px("height", viewport.1));
        let pad_w = ["padding-left", "padding-right", "border-left-width", "border-right-width"].iter().filter_map(|n| px(n, 0.0)).sum::<f32>();
        let pad_h = ["padding-top", "padding-bottom", "border-top-width", "border-bottom-width"].iter().filter_map(|n| px(n, 0.0)).sum::<f32>();
        if w.is_none() {
            if let (Some(l), Some(r)) = (left, right) {
                w = Some(viewport.0 - l - r);
            }
        }
        if h.is_none() {
            if let (Some(t), Some(b)) = (top, bottom) {
                h = Some(viewport.1 - t - b);
            }
        }
        // The size above is the border box when box-sizing is border-box, else the content box.
        let content_box = style.keyword("box-sizing").as_deref() != Some("border-box");
        let _ = (pad_w, pad_h, content_box);
        s.size = Size {
            width: w.map(Dimension::length).unwrap_or(s.size.width),
            height: h.map(Dimension::length).unwrap_or(s.size.height),
        };
        let x = left.or_else(|| right.zip(w).map(|(r, w)| viewport.0 - r - w)).unwrap_or(0.0);
        let y = top.or_else(|| bottom.zip(h).map(|(b, h)| viewport.1 - b - h)).unwrap_or(0.0);
        s.inset = Rect {
            left: LengthPercentageAuto::length(x),
            top: LengthPercentageAuto::length(y),
            right: LengthPercentageAuto::auto(),
            bottom: LengthPercentageAuto::auto(),
        };
    } else {
        let inset = |name: &str| match one(style, name) {
            Some(l) if l.unit == LengthUnit::Percent => LengthPercentageAuto::percent(l.value as f32 / 100.0),
            Some(l) => LengthPercentageAuto::length(to_px(l, cx)),
            None => LengthPercentageAuto::auto(),
        };
        s.inset = Rect { left: inset("left"), right: inset("right"), top: inset("top"), bottom: inset("bottom") };
    }
}

/// A corner radius: pixels, or a percentage of the shorter side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Radius {
    Px(f32),
    Pct(f32),
}

/// `border-radius` (one radius for all four corners: the first value, or `border-top-left-radius`).
/// Percentages are of the shorter side, so `50%` on a square is a circle.
pub fn border_radius(style: &ComputedStyle, fs: f32) -> Option<Radius> {
    use weblo::css::tokenizer::Token;
    let comps = style.get("border-radius").or_else(|| style.get("border-top-left-radius"))?;
    let first = comps.iter().find(|c| !c.is_whitespace())?;
    let r = match first {
        Component::Token(Token::Percentage(n)) => Radius::Pct(n.value as f32),
        Component::Token(Token::Dimension(n, u)) => {
            let v = n.value as f32;
            match u.to_ascii_lowercase().as_str() {
                "px" => Radius::Px(v),
                "em" | "rem" => Radius::Px(v * fs),
                _ => return None,
            }
        }
        _ => return None,
    };
    match r {
        Radius::Px(p) | Radius::Pct(p) if p <= 0.0 => None,
        r => Some(r),
    }
}
