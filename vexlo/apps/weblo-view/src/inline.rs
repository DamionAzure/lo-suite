//! A tiny inline formatting context. Taffy lays out boxes but not text, so every block whose
//! children are text/inline elements becomes one *leaf* in the taffy tree. Taffy asks us how big
//! that leaf is for a given width ([`break_lines`] is the answer), and the painter calls the same
//! function again with the final width to get the exact line positions.

use crate::text::Fonts;

/// One style span of text: size, weight, color, line height.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub px: f32,
    /// Font number in [`Fonts`] (family + weight + style already resolved).
    pub font: usize,
    pub color: [f32; 4],
    pub lh: f32,
    /// The element this text belongs to (for hit testing); not part of the visual style.
    pub node: Option<weblo::NodeId>,
}

#[derive(Clone, Debug)]
pub enum Item {
    Word { run: usize, text: String },
    /// A collapsible space between words (never drawn at the start or end of a line).
    Space { run: usize },
    /// A forced line break (`<br>`, or a newline inside `white-space: pre`).
    Break { run: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WhiteSpace {
    /// Keep spaces and newlines as written (`pre`, `pre-wrap`).
    pub preserve: bool,
    /// Allow soft wraps between words.
    pub wrap: bool,
}

impl WhiteSpace {
    pub const NORMAL: WhiteSpace = WhiteSpace { preserve: false, wrap: true };
}

#[derive(Clone, Debug)]
pub struct Inline {
    pub runs: Vec<Run>,
    pub items: Vec<Item>,
    pub wrap: bool,
    pub align: Align,
}

/// Builds an [`Inline`] from a DOM walk, collapsing whitespace the way CSS does.
pub struct InlineBuilder {
    pub inl: Inline,
    last_space: bool,
}

impl InlineBuilder {
    pub fn new(wrap: bool, align: Align) -> Self {
        Self { inl: Inline { runs: Vec::new(), items: Vec::new(), wrap, align }, last_space: true }
    }

    /// Index of `run`, reusing the previous one when it is identical.
    pub fn run(&mut self, run: Run) -> usize {
        if self.inl.runs.last() != Some(&run) {
            self.inl.runs.push(run);
        }
        self.inl.runs.len() - 1
    }

    pub fn text(&mut self, text: &str, run: usize, ws: WhiteSpace) {
        let items = &mut self.inl.items;
        if ws.preserve {
            let text = text.replace('\t', "    ").replace('\r', "");
            for (i, line) in text.split('\n').enumerate() {
                if i > 0 {
                    items.push(Item::Break { run });
                }
                if !line.is_empty() {
                    items.push(Item::Word { run, text: line.to_string() });
                }
            }
            self.last_space = false;
            return;
        }
        let words: Vec<&str> = text.split_whitespace().collect();
        if words.is_empty() {
            if !text.is_empty() && !self.last_space {
                items.push(Item::Space { run });
                self.last_space = true;
            }
            return;
        }
        if text.starts_with(char::is_whitespace) && !self.last_space {
            items.push(Item::Space { run });
        }
        for (i, w) in words.iter().enumerate() {
            if i > 0 {
                items.push(Item::Space { run });
            }
            items.push(Item::Word { run, text: (*w).to_string() });
        }
        self.last_space = false;
        if text.ends_with(char::is_whitespace) {
            items.push(Item::Space { run });
            self.last_space = true;
        }
    }

    pub fn br(&mut self, run: usize) {
        self.inl.items.push(Item::Break { run });
        self.last_space = true;
    }

    /// A word or a break was added (so the block is not just whitespace).
    pub fn has_content(&self) -> bool {
        self.inl.items.iter().any(|i| !matches!(i, Item::Space { .. }))
    }
}

/// A piece of one line drawn with one run's style. `x` is relative to the content box.
#[derive(Clone, Debug)]
pub struct Seg {
    pub x: f32,
    pub run: usize,
    pub text: String,
    pub w: f32,
}

#[derive(Clone, Debug)]
pub struct Line {
    /// Top of the line box, relative to the content box.
    pub y: f32,
    pub h: f32,
    /// Width of the text on the line (no trailing space).
    pub w: f32,
    /// Distance from the top of the line box to the baseline.
    pub base: f32,
    pub segs: Vec<Seg>,
}

#[derive(Clone, Debug, Default)]
pub struct Lines {
    pub lines: Vec<Line>,
    /// Width of the widest line.
    pub width: f32,
    pub height: f32,
}

/// How far a run's glyphs reach above and below the baseline once its line height is applied
/// (CSS "half-leading": the extra line height is split above and below the text).
fn extents(fonts: &Fonts, r: &Run) -> (f32, f32) {
    let (asc, desc) = fonts.vmetrics(r.font, r.px);
    let half = (r.lh - (asc - desc)) / 2.0;
    let top = half + asc;
    (top, r.lh - top)
}

/// Greedy line breaking into lines no wider than `max_w` (a single word may overflow it).
/// `max_w = 0.0` gives min-content (one word per line), `f32::INFINITY` gives max-content.
#[allow(unused_assignments)] // the last `finish!()` resets state nobody reads
pub fn break_lines(inl: &Inline, fonts: &Fonts, max_w: f32) -> Lines {
    let mut out = Lines::default();
    let mut y = 0.0_f32;
    let (mut segs, mut x, mut top, mut bot): (Vec<Seg>, f32, f32, f32) = (Vec::new(), 0.0, 0.0, 0.0);
    let mut pending: Option<usize> = None;

    macro_rules! finish {
        () => {{
            let h = top + bot;
            out.width = out.width.max(x);
            out.lines.push(Line { y, h, w: x, base: top, segs: std::mem::take(&mut segs) });
            y += h;
            (x, top, bot, pending) = (0.0, 0.0, 0.0, None);
        }};
    }

    for item in &inl.items {
        match item {
            Item::Space { run } => {
                if !segs.is_empty() {
                    pending = Some(*run);
                }
            }
            Item::Break { run } => {
                let (t, b) = extents(fonts, &inl.runs[*run]);
                top = top.max(t);
                bot = bot.max(b);
                finish!();
            }
            Item::Word { run, text } => {
                let r = &inl.runs[*run];
                let ww = fonts.width(r.font, text, r.px);
                let mut sp = pending.map_or(0.0, |s| fonts.width(inl.runs[s].font, " ", inl.runs[s].px));
                if !segs.is_empty() && inl.wrap && x + sp + ww > max_w + 0.75 {
                    finish!();
                    sp = 0.0;
                }
                if segs.is_empty() {
                    sp = 0.0;
                }
                match segs.last_mut() {
                    Some(last) if last.run == *run => {
                        if sp > 0.0 {
                            last.text.push(' ');
                        }
                        last.text.push_str(text);
                        last.w += sp + ww;
                    }
                    _ => segs.push(Seg { x: x + sp, run: *run, text: text.clone(), w: ww }),
                }
                x += sp + ww;
                let (t, b) = extents(fonts, r);
                top = top.max(t);
                bot = bot.max(b);
                pending = None;
            }
        }
    }
    if !segs.is_empty() {
        finish!();
    }
    out.height = y;
    out
}

/// Wraps `text` into terminal-cell lines for a Grid box. `preserve` keeps lines as written
/// (like `<pre>`); otherwise words wrap at `cols`.
pub fn grid_lines(text: &str, preserve: bool, cols: usize) -> Vec<String> {
    if preserve {
        let t = text.replace('\t', "    ").replace('\r', "");
        let t = t.strip_prefix('\n').unwrap_or(&t).trim_end_matches('\n');
        return t.split('\n').map(str::to_string).collect();
    }
    let cols = cols.max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut n = 0usize;
    for word in text.split_whitespace() {
        let w: Vec<char> = word.chars().collect();
        for chunk in w.chunks(cols) {
            let len = chunk.len();
            let s: String = chunk.iter().collect();
            if n > 0 && n + 1 + len > cols {
                lines.push(std::mem::take(&mut cur));
                n = 0;
            }
            if n > 0 {
                cur.push(' ');
                n += 1;
            }
            cur.push_str(&s);
            n += len;
        }
    }
    if n > 0 || lines.is_empty() {
        lines.push(cur);
    }
    lines
}
