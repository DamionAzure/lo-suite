//! Text selection for [`WebView`](crate::WebView): which pieces of text are on the page, where a
//! pointer position falls in them, which parts are selected, and the text that Copy gives.
//!
//! Everything works on the page's text *fragments* — one run of one line, exactly what
//! [`paint`](crate::paint::paint) emits as [`Cmd::Text`] — in document coordinates (pixels from the
//! top-left of the page, ignoring scroll). Reading order is paint order.

use crate::{
    layout::Laid,
    paint::{Cmd, paint},
    text::Fonts,
};

/// One run of text on one line, where it sits on the page (top-left of its glyph box).
#[derive(Clone, Debug, PartialEq)]
pub struct Frag {
    pub x: f32,
    pub y: f32,
    pub h: f32,
    pub px: f32,
    pub font: usize,
    pub text: String,
}

impl Frag {
    pub fn width(&self, fonts: &Fonts) -> f32 {
        fonts.width(self.font, &self.text, self.px)
    }
    /// x of the boundary before character number `ch`.
    fn edge(&self, fonts: &Fonts, ch: usize) -> f32 {
        let prefix: String = self.text.chars().take(ch).collect();
        self.x + fonts.width(self.font, &prefix, self.px)
    }
}

/// A caret position between two characters: fragment number and character index within it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub frag: usize,
    pub ch: usize,
}

/// A selection: where the drag started and where it is now (either may be the earlier one).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Pos,
    pub focus: Pos,
}

impl Selection {
    pub fn ordered(&self) -> (Pos, Pos) {
        if self.anchor <= self.focus { (self.anchor, self.focus) } else { (self.focus, self.anchor) }
    }
    pub fn is_empty(&self) -> bool {
        self.anchor == self.focus
    }
}

/// All the text on the page, in document coordinates.
pub fn collect(laid: &Laid, fonts: &Fonts, cell: (f32, f32), width: f32) -> Vec<Frag> {
    paint(laid, fonts, cell, 0.0, (width, laid.height + 1000.0))
        .into_iter()
        .filter_map(|c| match c {
            Cmd::Text { x, y, text, px, font, .. } if !text.trim().is_empty() => {
                let (asc, desc) = fonts.vmetrics(font, px);
                // Text images start 1px in and 1px down from the position `paint` reports.
                Some(Frag { x: x + 1.0, y: y + 1.0, h: asc - desc, px, font, text })
            }
            _ => None,
        })
        .collect()
}

/// The caret position nearest to a point (document coordinates), or `None` if the page has no text.
pub fn pos_at(frags: &[Frag], fonts: &Fonts, x: f32, y: f32) -> Option<Pos> {
    // 1. the fragments on the line under `y`, else the line nearest to it
    let dist_y = |f: &Frag| if y < f.y { f.y - y } else if y > f.y + f.h { y - f.y - f.h } else { 0.0 };
    let best_y = frags.iter().map(dist_y).fold(f32::INFINITY, f32::min);
    if !best_y.is_finite() {
        return None;
    }
    // 2. among them, the one containing `x`, else the one whose edge is nearest
    let dist_x = |f: &Frag| {
        let w = f.width(fonts);
        if x < f.x { f.x - x } else if x > f.x + w { x - f.x - w } else { 0.0 }
    };
    let (idx, f) = frags
        .iter()
        .enumerate()
        .filter(|(_, f)| (dist_y(f) - best_y).abs() < 0.5)
        .min_by(|a, b| dist_x(a.1).total_cmp(&dist_x(b.1)))?;
    // 3. the character boundary nearest to `x`
    let n = f.text.chars().count();
    let mut best = (0, f32::INFINITY);
    for ch in 0..=n {
        let d = (f.edge(fonts, ch) - x).abs();
        if d < best.1 {
            best = (ch, d);
        }
    }
    Some(Pos { frag: idx, ch: best.0 })
}

/// The highlighted part of each fragment: `(fragment, x0, x1)` in document coordinates.
pub fn spans(frags: &[Frag], fonts: &Fonts, sel: &Selection) -> Vec<(usize, f32, f32)> {
    if sel.is_empty() {
        return vec![];
    }
    let (a, b) = sel.ordered();
    let mut out = vec![];
    for i in a.frag..=b.frag.min(frags.len().saturating_sub(1)) {
        let f = &frags[i];
        let n = f.text.chars().count();
        let from = if i == a.frag { a.ch.min(n) } else { 0 };
        let to = if i == b.frag { b.ch.min(n) } else { n };
        if to > from {
            out.push((i, f.edge(fonts, from), f.edge(fonts, to)));
        }
    }
    out
}

/// The selected text: fragments on one line are joined (with a space where there was a gap), new lines
/// become `\n` and a big vertical gap (a paragraph break) a blank line.
pub fn text(frags: &[Frag], fonts: &Fonts, sel: &Selection) -> String {
    let (a, b) = sel.ordered();
    let mut out = String::new();
    let mut prev: Option<(&Frag, f32)> = None; // fragment and the x where its selected part ended
    for i in a.frag..=b.frag.min(frags.len().saturating_sub(1)) {
        let f = &frags[i];
        let n = f.text.chars().count();
        let from = if i == a.frag { a.ch.min(n) } else { 0 };
        let to = if i == b.frag { b.ch.min(n) } else { n };
        if to <= from {
            continue;
        }
        let piece: String = f.text.chars().skip(from).take(to - from).collect();
        if let Some((p, end_x)) = prev {
            let dy = f.y - p.y;
            if dy > p.h * 1.8 {
                out.push_str("\n\n");
            } else if dy > p.h * 0.5 {
                out.push('\n');
            } else if f.x - end_x > f.px * 0.25 && !out.ends_with(' ') && !piece.starts_with(' ') {
                out.push(' ');
            }
        }
        out.push_str(&piece);
        prev = Some((f, f.edge(fonts, to)));
    }
    out
}

/// Everything on the page.
pub fn all(frags: &[Frag]) -> Option<Selection> {
    let last = frags.last()?;
    Some(Selection { anchor: Pos { frag: 0, ch: 0 }, focus: Pos { frag: frags.len() - 1, ch: last.text.chars().count() } })
}

/// The word around a position (letters, digits and `_`; a run of anything else if on a separator).
pub fn word_at(frags: &[Frag], p: Pos) -> Option<Selection> {
    let f = frags.get(p.frag)?;
    let chars: Vec<char> = f.text.chars().collect();
    if chars.is_empty() {
        return None;
    }
    let i = p.ch.min(chars.len() - 1);
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let kind = is_word(chars[i]);
    let (mut s, mut e) = (i, i + 1);
    while s > 0 && is_word(chars[s - 1]) == kind {
        s -= 1;
    }
    while e < chars.len() && is_word(chars[e]) == kind {
        e += 1;
    }
    Some(Selection { anchor: Pos { frag: p.frag, ch: s }, focus: Pos { frag: p.frag, ch: e } })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{default_fonts, layout::layout};

    const CELL: (f32, f32) = (9.0, 18.0);

    fn frags(html: &str) -> (Vec<Frag>, Fonts) {
        let fonts = default_fonts();
        let laid = layout(html, (400.0, 300.0), CELL, &fonts);
        (collect(&laid, &fonts, CELL, 400.0), fonts)
    }

    #[test]
    fn positions_map_to_characters_and_back() {
        let (fr, fonts) = frags("<body style='margin:0'><p style='margin:0'>hello world</p></body>");
        assert_eq!(fr.len(), 1);
        let f = &fr[0];
        // the left edge is char 0, the right edge the end, the middle somewhere between
        assert_eq!(pos_at(&fr, &fonts, f.x - 5.0, f.y + 2.0), Some(Pos { frag: 0, ch: 0 }));
        assert_eq!(pos_at(&fr, &fonts, f.x + f.width(&fonts) + 50.0, f.y + 2.0), Some(Pos { frag: 0, ch: 11 }));
        let mid = pos_at(&fr, &fonts, f.edge(&fonts, 5) + 0.5, f.y + 2.0).unwrap();
        assert_eq!(mid.ch, 5);
        // below the text: still the nearest line
        assert_eq!(pos_at(&fr, &fonts, f.x + 1.0, f.y + 500.0).unwrap().frag, 0);
    }

    #[test]
    fn copy_text_keeps_lines_and_paragraphs() {
        let (fr, fonts) = frags("<body style='margin:0'><p>first line</p><p>second <b>bold</b> end</p></body>");
        let sel = all(&fr).unwrap();
        let t = text(&fr, &fonts, &sel);
        assert_eq!(t, "first line\n\nsecond bold end", "{t:?}");
        // a partial selection: from the middle of "first" to the middle of "second"
        let a = Pos { frag: 0, ch: 6 };
        let b = Pos { frag: 1, ch: 3 };
        let t = text(&fr, &fonts, &Selection { anchor: b, focus: a }); // reversed on purpose
        assert_eq!(t, "line\n\nsec", "{t:?}");
        assert!(spans(&fr, &fonts, &Selection { anchor: a, focus: b }).len() == 2);
    }

    #[test]
    fn empty_selection_copies_nothing_and_words_select() {
        let (fr, fonts) = frags("<body><p>say hello_there now</p></body>");
        let p = Pos { frag: 0, ch: 6 };
        let s = Selection { anchor: p, focus: p };
        assert!(s.is_empty() && text(&fr, &fonts, &s).is_empty() && spans(&fr, &fonts, &s).is_empty());
        let w = word_at(&fr, p).unwrap();
        assert_eq!(text(&fr, &fonts, &w), "hello_there");
    }
}
