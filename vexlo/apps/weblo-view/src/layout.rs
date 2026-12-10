//! Weblo's styled DOM -> a taffy tree -> pixel boxes.
//!
//! Every element becomes a taffy node. A block whose children are all text/inline elements
//! becomes a *leaf* whose size comes from [`break_lines`]; a block that mixes in block children
//! gets anonymous leaves for each run of inline content (like CSS anonymous boxes). An element
//! whose `vexlo-render` is `grid` becomes a leaf measured in terminal cells, and its subtree is
//! flattened to text.

use std::collections::HashMap;

use taffy::{AvailableSpace, Layout, NodeId as TNode, Size, Style, TaffyTree};
use weblo::NodeId;
use weblo::dom::NodeKind;
use weblo::render::{RenderMode, SnapMode};
use weblo::Document;
use weblo::style::{Cascade, ComputedStyle, MediaEnv, PageRef};
use weblo::css::matching::MatchContext;

use crate::css::{self, Edge, Env, Kind};
use crate::inline::{Inline, InlineBuilder, WhiteSpace, break_lines, grid_lines};
use crate::text::Fonts;

pub struct GridText {
    pub text: String,
    pub preserve: bool,
}

pub enum Content {
    /// Only its children draw.
    Boxes,
    Inline(Inline),
    Grid(GridText),
    /// An `<img>` whose file loaded: the `src` to draw into the content box.
    Image(String),
}

/// Everything the painter needs about one box (taffy only knows sizes).
pub struct Info {
    /// CSS `opacity` of this box (multiplies with its ancestors').
    pub opacity: f32,
    /// `visibility: hidden`: takes space, draws nothing, ignores taps.
    pub hidden: bool,
    /// `position: fixed` (or inside one): drawn at the same place however far the page is scrolled.
    pub fixed: bool,
    /// The DOM element this box came from (None for anonymous boxes).
    pub node: Option<NodeId>,
    pub label: String,
    pub mode: RenderMode,
    pub snap: SnapMode,
    pub bg: Option<[f32; 4]>,
    /// `false` for `<html>` and for a `<body>` whose background moved to the canvas.
    pub paint_bg: bool,
    /// `border-radius` (rounded corners are drawn by the overlay only; cells cannot curve).
    pub radius: Option<css::Radius>,
    /// `[top, right, bottom, left]`
    pub borders: [Edge; 4],
    pub fg: [f32; 4],
    /// Text sits in the vertical middle of the box (a `<button>`'s label), not at the top.
    pub center_v: bool,
    pub content: Content,
}

pub struct Laid {
    pub tree: TaffyTree<()>,
    pub root: TNode,
    pub infos: HashMap<TNode, Info>,
    pub canvas: Canvas,
    /// Total document height in pixels.
    pub height: f32,
}

/// Page-level facts: the window background/text color come from `<html>`/`<body>`.
#[derive(Clone, Debug, Default)]
pub struct Canvas {
    pub bg: Option<[f32; 4]>,
    pub fg: Option<[f32; 4]>,
    pub title: String,
}

pub fn canvas(page: PageRef) -> Canvas {
    let doc = &page.document;
    let bg_of = |n: Option<NodeId>| n.and_then(|n| page.style(n)).and_then(css::background);
    let body_style = doc.body().and_then(|b| page.style(b));
    Canvas {
        bg: bg_of(doc.document_element()).or(bg_of(doc.body())),
        fg: body_style.map(css::text_color),
        title: doc
            .get_elements_by_tag_name("title")
            .first()
            .map(|&t| doc.text_content(t).split_whitespace().collect::<Vec<_>>().join(" "))
            .unwrap_or_default(),
    }
}

/// Weblo copies an inherited `font-size` as it was written, so `em` would compound down the tree.
/// A value identical to the parent's is therefore treated as inherited.
fn font_px(style: &ComputedStyle, parent: Option<&ComputedStyle>, parent_fs: f32) -> f32 {
    match parent {
        Some(p) if p.get("font-size") == style.get("font-size") => parent_fs,
        _ => style.font_size_px(parent_fs as f64) as f32,
    }
}

fn label(page: PageRef, el: NodeId) -> String {
    let doc = &page.document;
    let mut s = doc.tag_name(el).unwrap_or("?").to_string();
    if let Some(e) = doc.element(el) {
        if let Some(id) = e.id() {
            s.push('#');
            s.push_str(id);
        }
        for c in e.classes() {
            s.push('.');
            s.push_str(c);
        }
    }
    s
}

struct Builder<'a> {
    page: PageRef<'a>,
    cell: (f32, f32),
    env: Env,
    fonts: &'a Fonts,
    tree: TaffyTree<()>,
    infos: HashMap<TNode, Info>,
    html_has_bg: bool,
    /// `position: fixed` boxes; they hang off the root so they are placed against the window.
    fixed: Vec<TNode>,
}

impl<'a> Builder<'a> {
    fn is_block(&self, node: NodeId, in_flex: bool) -> bool {
        let Some(style) = self.page.style(node) else { return false };
        if !self.page.document.is_element(node) {
            return false;
        }
        match css::kind(style) {
            Kind::None => false,
            Kind::Block | Kind::Flex => true,
            Kind::Inline | Kind::InlineBlock => in_flex, // flex items are blockified
        }
    }

    fn is_inline_block(&self, node: NodeId) -> bool {
        self.page.document.is_element(node)
            && self.page.style(node).is_some_and(|s| {
                let k = css::kind(s);
                k == Kind::InlineBlock || (k == Kind::Inline && self.is_loaded_img(node))
            })
    }

    /// An `<img>` whose file can be read (otherwise it draws nothing, as before).
    fn is_loaded_img(&self, node: NodeId) -> bool {
        let doc = &self.page.document;
        doc.tag_name(node) == Some("img") && doc.element(node).and_then(|e| e.attr("src")).is_some_and(|s| crate::res::size(s).is_some())
    }

    fn leaf(&mut self, style: Style, info: Info) -> TNode {
        let id = self.tree.new_leaf(style).expect("taffy leaf");
        self.infos.insert(id, info);
        id
    }

    fn element(&mut self, el: NodeId, parent: Option<&'a ComputedStyle>, parent_fs: f32) -> Option<TNode> {
        let n = self.element_inner(el, parent, parent_fs)?;
        if self.page.style(el).is_some_and(|s| css::position(s) == css::Pos::Fixed) {
            self.fixed.push(n);
            return None;
        }
        Some(n)
    }

    fn element_inner(&mut self, el: NodeId, parent: Option<&'a ComputedStyle>, parent_fs: f32) -> Option<TNode> {
        let page = self.page;
        let doc = &page.document;
        let style = page.style(el)?;
        let k = css::kind(style);
        if k == Kind::None {
            return None;
        }
        let fs = font_px(style, parent, parent_fs);
        let c = css::cx(fs as f64, &self.env);
        let borders = css::borders(style, &c);
        let tag = doc.tag_name(el).unwrap_or("").to_string();
        let box_kind = if k == Kind::Flex { Kind::Flex } else { Kind::Block };
        let grid = style.render_mode() == RenderMode::Grid;
        let mut tstyle = css::taffy_style(style, &c, box_kind, &borders, grid.then_some(self.cell));
        let pos = css::position(style);
        if pos != css::Pos::Static {
            let vp = (self.env.viewport.0 as f32, self.env.viewport.1 as f32);
            css::apply_position(&mut tstyle, style, &c, vp, pos == css::Pos::Fixed);
        }
        let paint_bg = match tag.as_str() {
            "html" => false,
            "body" => self.html_has_bg,
            _ => true,
        };
        let mut info = Info {
            opacity: style.number("opacity").map_or(1.0, |o| (o as f32).clamp(0.0, 1.0)),
            hidden: matches!(style.keyword("visibility").as_deref(), Some("hidden" | "collapse")),
            fixed: pos == css::Pos::Fixed,
            node: Some(el),
            label: label(page, el),
            mode: style.render_mode(),
            snap: style.snap_mode(),
            bg: css::background(style),
            paint_bg,
            radius: css::border_radius(style, fs),
            borders,
            fg: css::text_color(style),
            center_v: tag == "button",
            content: Content::Boxes,
        };

        if info.mode == RenderMode::Grid {
            let ws = css::white_space(style);
            info.content = Content::Grid(GridText { text: doc.text_content(el), preserve: ws.preserve });
            return Some(self.leaf(tstyle, info));
        }

        if tag == "img" && self.is_loaded_img(el) {
            let src = doc.element(el).and_then(|e| e.attr("src")).unwrap_or("").to_string();
            let (nw, nh) = crate::res::size(&src).map(|(w, h)| (w as f32, h as f32)).unwrap_or((1.0, 1.0));
            let attr_px = |n: &str| doc.element(el).and_then(|e| e.attr(n)).and_then(|v| v.trim().trim_end_matches("px").parse::<f32>().ok());
            let (auto_w, auto_h) = (tstyle.size.width == taffy::Dimension::auto(), tstyle.size.height == taffy::Dimension::auto());
            let (aw, ah) = (attr_px("width"), attr_px("height"));
            // Natural size unless CSS or the width/height attributes say otherwise; the aspect ratio
            // keeps the other side in proportion (so `max-width: 100%` scales it down evenly).
            if auto_w && auto_h {
                match (aw, ah) {
                    (Some(w), Some(h)) => tstyle.size = Size { width: taffy::Dimension::length(w), height: taffy::Dimension::length(h) },
                    (Some(w), None) => tstyle.size.width = taffy::Dimension::length(w),
                    (None, Some(h)) => tstyle.size.height = taffy::Dimension::length(h),
                    (None, None) => tstyle.size.width = taffy::Dimension::length(nw),
                }
            }
            tstyle.aspect_ratio = Some(nw / nh);
            info.content = Content::Image(src);
            return Some(self.leaf(tstyle, info));
        }
        if let Some(txt) = control_text(doc, el) {
            let ws = css::white_space(style);
            let mut ib = InlineBuilder::new(ws.wrap, css::text_align(style));
            let mut rs = css::run_style(style, fs, &self.env, self.fonts);
            rs.node = Some(el);
            let r = ib.run(rs);
            ib.text(&txt, r, WhiteSpace::NORMAL);
            info.content = Content::Inline(ib.inl);
            return Some(self.leaf(tstyle, info));
        }
        let in_flex = k == Kind::Flex;
        let children = doc.children(el);
        if !children.iter().any(|&ch| self.is_block(ch, in_flex) || self.is_inline_block(ch)) {
            info.content = Content::Inline(self.inline_of(style, fs, children).inl);
            return Some(self.leaf(tstyle, info));
        }

        let mut kids = Vec::new();
        let mut group: Vec<NodeId> = Vec::new();
        for &ch in children {
            if self.is_block(ch, in_flex) {
                self.flush(&mut group, style, fs, &mut kids);
                if let Some(id) = self.element(ch, Some(style), fs) {
                    kids.push(id);
                }
            } else {
                group.push(ch);
            }
        }
        self.flush(&mut group, style, fs, &mut kids);
        let id = self.tree.new_with_children(tstyle, &kids).expect("taffy node");
        self.infos.insert(id, info);
        Some(id)
    }

    /// Turns pending inline children into boxes. Text becomes one anonymous box; if the run holds
    /// `inline-block` elements (buttons, inputs), the run becomes a wrapping row of boxes instead,
    /// an approximation of a line that mixes text and boxes.
    fn flush(&mut self, group: &mut Vec<NodeId>, style: &'a ComputedStyle, fs: f32, kids: &mut Vec<TNode>) {
        if !group.iter().any(|&n| self.is_inline_block(n)) {
            return self.flush_text(group, style, fs, kids);
        }
        let nodes = std::mem::take(group);
        let (mut items, mut run) = (Vec::new(), Vec::new());
        for n in nodes {
            if self.is_inline_block(n) {
                self.flush_text(&mut run, style, fs, &mut items);
                if let Some(id) = self.element(n, Some(style), fs) {
                    items.push(id);
                }
            } else {
                run.push(n);
            }
        }
        self.flush_text(&mut run, style, fs, &mut items);
        if items.is_empty() {
            return;
        }
        let mut rs = Style::default();
        rs.display = taffy::Display::Flex;
        rs.flex_wrap = taffy::FlexWrap::Wrap;
        rs.align_items = Some(taffy::AlignItems::Center);
        rs.justify_content = match css::text_align(style) {
            crate::inline::Align::Left => None,
            crate::inline::Align::Center => Some(taffy::JustifyContent::Center),
            crate::inline::Align::Right => Some(taffy::JustifyContent::FlexEnd),
        };
        rs.gap = Size { width: taffy::LengthPercentage::length(fs * 0.3), height: taffy::LengthPercentage::length(0.0) };
        let info = Info {
            opacity: 1.0,
            hidden: false,
            fixed: false,
            node: None,
            label: "(inline row)".into(),
            mode: RenderMode::Overlay,
            snap: SnapMode::Nearest,
            bg: None,
            paint_bg: false,
            radius: None,
            borders: Default::default(),
            fg: css::text_color(style),
            center_v: false,
            content: Content::Boxes,
        };
        let id = self.tree.new_with_children(rs, &items).expect("taffy node");
        self.infos.insert(id, info);
        kids.push(id);
    }

    fn flush_text(&mut self, group: &mut Vec<NodeId>, style: &'a ComputedStyle, fs: f32, kids: &mut Vec<TNode>) {
        if group.is_empty() {
            return;
        }
        let ib = self.inline_of(style, fs, group);
        group.clear();
        if !ib.has_content() {
            return;
        }
        let info = Info {
            opacity: 1.0,
            hidden: false,
            fixed: false,
            node: None,
            label: "(anonymous)".into(),
            mode: RenderMode::Overlay,
            snap: SnapMode::Nearest,
            bg: None,
            paint_bg: false,
            radius: None,
            borders: Default::default(),
            fg: css::text_color(style),
            center_v: false,
            content: Content::Inline(ib.inl),
        };
        kids.push(self.leaf(Style::default(), info));
    }

    fn inline_of(&self, style: &'a ComputedStyle, fs: f32, nodes: &[NodeId]) -> InlineBuilder {
        let ws = css::white_space(style);
        let mut ib = InlineBuilder::new(ws.wrap, css::text_align(style));
        let run = ib.run(css::run_style(style, fs, &self.env, self.fonts));
        if css::is_list_item(style) {
            ib.text("\u{2022} ", run, WhiteSpace::NORMAL);
        }
        for &n in nodes {
            self.collect(n, style, fs, run, &mut ib);
        }
        ib
    }

    fn collect(&self, n: NodeId, parent: &'a ComputedStyle, parent_fs: f32, run: usize, ib: &mut InlineBuilder) {
        let page = self.page;
        let doc = &page.document;
        match doc.kind(n) {
            NodeKind::Text(t) => ib.text(t, run, css::white_space(parent)),
            NodeKind::Element(_) => {
                if doc.tag_name(n) == Some("br") {
                    ib.br(run);
                    return;
                }
                let Some(st) = page.style(n) else { return };
                if css::kind(st) == Kind::None {
                    return;
                }
                let f = font_px(st, Some(parent), parent_fs);
                let mut rs = css::run_style(st, f, &self.env, self.fonts);
                rs.node = Some(n);
                let r = ib.run(rs);
                if let Some(txt) = control_text(doc, n) {
                    ib.text(&txt, r, WhiteSpace::NORMAL);
                    return;
                }
                for &c in doc.children(n) {
                    self.collect(c, st, f, r, ib);
                }
            }
            _ => {}
        }
    }
}

/// Parses `html`, cascades it for a `viewport`-sized window, and lays it out.
/// `cell` is the terminal cell size in pixels (Grid boxes are measured in whole cells).
pub fn layout(html: &str, viewport: (f32, f32), cell: (f32, f32), fonts: &Fonts) -> Laid {
    let doc = weblo::html::parse(html);
    layout_doc(&doc, viewport, cell, fonts, &mut StyleCache::default())
}

/// Remembers the parsed stylesheets between layouts of a changing document, so a script that
/// only edits text does not re-parse hundreds of KB of CSS.
#[derive(Default)]
pub struct StyleCache {
    key: Option<(u64, u32, u32)>,
    cascade: Option<Cascade>,
}

pub fn style_key(doc: &Document, viewport: (f32, f32)) -> (u64, u32, u32) {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for n in doc.descendant_elements(doc.root()) {
        let el = doc.element(n).unwrap();
        if el.is_html("style") {
            doc.text_content(n).hash(&mut h);
            el.attr("media").hash(&mut h);
            el.attr("type").hash(&mut h);
        } else if el.is_html("link") {
            el.attr("href").hash(&mut h);
        }
    }
    (h.finish(), viewport.0.to_bits(), viewport.1.to_bits())
}

/// Registers the `@font-face` fonts (base64 TTF/OTF) found in the page's `<style>`s.
/// Returns how many were added.
pub fn register_page_fonts(doc: &Document, fonts: &mut Fonts) -> usize {
    doc.descendant_elements(doc.root())
        .filter(|&n| doc.element(n).is_some_and(|e| e.is_html("style")))
        .map(|n| fonts.register_css(&doc.text_content(n)))
        .sum()
}

/// Like [`layout`] for an already-parsed (and possibly script-edited) document.
pub fn layout_doc(doc: &Document, viewport: (f32, f32), cell: (f32, f32), fonts: &Fonts, cache: &mut StyleCache) -> Laid {
    layout_doc_with(doc, viewport, cell, fonts, cache, &weblo::css::matching::NoState)
}

/// [`layout_doc`] where `state` answers `:hover`, `:active` and `:focus` (see [`weblo::css::matching::StateProvider`]).
pub fn layout_doc_with(
    doc: &Document,
    viewport: (f32, f32),
    cell: (f32, f32),
    fonts: &Fonts,
    cache: &mut StyleCache,
    state: &dyn weblo::css::matching::StateProvider,
) -> Laid {
    let key = style_key(doc, viewport);
    if cache.key != Some(key) {
        let env = MediaEnv { width: viewport.0 as f64, height: viewport.1 as f64, ..Default::default() };
        cache.cascade = Some(Cascade::from_document(doc, env).0);
        cache.key = Some(key);
    }
    let styles = cache.cascade.as_ref().unwrap().compute_all(doc, &MatchContext { state, scope: None });
    let page = PageRef { document: doc, styles: &styles };
    let canvas = canvas(page);
    let Some(root_el) = doc.document_element() else {
        let mut tree = TaffyTree::new();
        let root = tree.new_leaf(Style::default()).unwrap();
        return Laid { tree, root, infos: HashMap::new(), canvas, height: 0.0 };
    };
    let root_style = page.style(root_el).expect("root style");
    let root_fs = font_px(root_style, None, 16.0);
    let html_has_bg = css::background(root_style).is_some();
    let mut b = Builder {
        page,
        cell,
        env: Env { viewport: (viewport.0 as f64, viewport.1 as f64), root_fs: root_fs as f64 },
        fonts,
        tree: TaffyTree::new(),
        infos: HashMap::new(),
        html_has_bg,
        fixed: Vec::new(),
    };
    let root = b.element(root_el, None, 16.0).expect("html is display:block");
    let (mut tree, infos, fixed) = (b.tree, b.infos, b.fixed);
    for f in fixed {
        tree.add_child(root, f).expect("fixed child");
    }

    tree.compute_layout_with_measure(
        root,
        Size { width: AvailableSpace::Definite(viewport.0), height: AvailableSpace::MaxContent },
        |known, avail, id, _ctx, _style| {
            let Some(info) = infos.get(&id) else { return Size { width: 0.0, height: 0.0 } };
            let width_hint = |zero: f32, inf: f32| {
                known.width.unwrap_or(match avail.width {
                    AvailableSpace::Definite(w) => w,
                    AvailableSpace::MinContent => zero,
                    AvailableSpace::MaxContent => inf,
                })
            };
            match &info.content {
                Content::Inline(inl) => {
                    let lines = break_lines(inl, fonts, width_hint(0.0, f32::INFINITY));
                    Size { width: known.width.unwrap_or(lines.width), height: known.height.unwrap_or(lines.height) }
                }
                Content::Grid(g) => {
                    let cols = (width_hint(0.0, 1.0e6) / cell.0).floor().max(1.0) as usize;
                    let lines = grid_lines(&g.text, g.preserve, cols);
                    let widest = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
                    Size {
                        width: known.width.unwrap_or(widest as f32 * cell.0),
                        height: known.height.unwrap_or(lines.len() as f32 * cell.1),
                    }
                }
                Content::Image(_) => Size { width: known.width.unwrap_or(0.0), height: known.height.unwrap_or(0.0) },
                Content::Boxes => Size { width: 0.0, height: 0.0 },
            }
        },
    )
    .expect("layout");
    let height = tree.layout(root).expect("root layout").size.height;
    Laid { tree, root, infos, canvas, height }
}

/// One box while walking the laid-out tree, in document coordinates.
pub struct Visit<'a> {
    /// Product of the opacity of this box and its ancestors.
    pub alpha: f32,
    /// Inside a `position: fixed` box: does not scroll.
    pub fixed: bool,
    pub info: &'a Info,
    pub layout: &'a Layout,
    pub x: f32,
    pub y: f32,
}

impl Laid {
    /// Visits every box in paint order (parents before children).
    pub fn walk(&self, f: &mut impl FnMut(&Visit)) {
        self.walk_node(self.root, 0.0, 0.0, false, 1.0, f);
    }

    fn walk_node(&self, id: TNode, px: f32, py: f32, fixed: bool, alpha: f32, f: &mut impl FnMut(&Visit)) {
        let l = self.tree.layout(id).expect("layout");
        let (x, y) = (px + l.location.x, py + l.location.y);
        let (mut fixed, mut alpha) = (fixed, alpha);
        if let Some(info) = self.infos.get(&id) {
            fixed |= info.fixed;
            alpha *= info.opacity;
            f(&Visit { alpha, fixed, info, layout: l, x, y });
        }
        for c in self.tree.children(id).expect("children") {
            self.walk_node(c, x, y, fixed, alpha, f);
        }
    }
}

impl Laid {
    /// Document y (pixels from the top) of the first box made for `node`, for scrolling to `#anchor`s.
    pub fn y_of(&self, node: NodeId) -> Option<f32> {
        let mut found = None;
        self.walk(&mut |v| {
            if found.is_none() && v.info.node == Some(node) {
                found = Some(v.y);
            }
        });
        found
    }

    /// The DOM element under a point in document coordinates: the deepest box, or, inside text,
    /// the element whose words are there (so a click on a link inside a paragraph finds the `<a>`).
    pub fn hit(&self, fonts: &Fonts, x: f32, y_screen: f32, scroll: f32) -> Option<NodeId> {
        let mut best = None;
        self.walk(&mut |v| {
            let y = y_screen + if v.fixed { 0.0 } else { scroll };
            let (w, h) = (v.layout.size.width, v.layout.size.height);
            if v.alpha <= 0.0 || v.info.hidden || x < v.x || x >= v.x + w || y < v.y || y >= v.y + h {
                return;
            }
            if let Some(n) = v.info.node {
                best = Some(n);
            }
            if let Content::Inline(inl) = &v.info.content {
                let l = v.layout;
                let ox = v.x + l.border.left + l.padding.left;
                let oy = v.y + l.border.top + l.padding.top;
                let cw = w - l.border.left - l.border.right - l.padding.left - l.padding.right;
                for line in break_lines(inl, fonts, cw).lines {
                    if y < oy + line.y || y >= oy + line.y + line.h {
                        continue;
                    }
                    let dx = match inl.align {
                        crate::inline::Align::Left => 0.0,
                        crate::inline::Align::Center => ((cw - line.w) / 2.0).max(0.0),
                        crate::inline::Align::Right => (cw - line.w).max(0.0),
                    };
                    for seg in &line.segs {
                        if x >= ox + dx + seg.x && x < ox + dx + seg.x + seg.w {
                            if let Some(n) = inl.runs[seg.run].node {
                                best = Some(n);
                            }
                        }
                    }
                }
            }
        });
        best
    }
}

/// What a form control looks like in a text window: `[x]`, `(o)`, `[name____]`, `‹choice›`.
/// Spaces become `_` so the text does not collapse or wrap inside the control.
pub fn control_text(doc: &Document, el: NodeId) -> Option<String> {
    let e = doc.element(el)?;
    let pad = |v: String| {
        let n = 12usize.saturating_sub(v.chars().count());
        format!("[{v}{}]", "_".repeat(n))
    };
    match e.name.as_str() {
        "input" => match e.attr("type").unwrap_or("text").to_ascii_lowercase().as_str() {
            "hidden" => Some(String::new()),
            "checkbox" => Some(if e.attr("checked").is_some() { "[x]" } else { "[_]" }.into()),
            "radio" => Some(if e.attr("checked").is_some() { "(o)" } else { "(_)" }.into()),
            "button" | "submit" | "reset" => Some(format!("[{}]", e.attr("value").unwrap_or("OK").replace(' ', "_"))),
            _ => Some(pad(e.attr("value").unwrap_or("").replace(' ', "_"))),
        },
        "textarea" => Some(pad(doc.text_content(el).replace(['\n', ' '], "_"))),
        "select" => {
            let opts: Vec<NodeId> = doc.descendant_elements(el).filter(|&o| doc.tag_name(o) == Some("option")).collect();
            let pick = opts.iter().copied().find(|&o| doc.element(o).is_some_and(|x| x.attr("selected").is_some())).or(opts.first().copied());
            let t = pick.map(|o| doc.text_content(o).split_whitespace().collect::<Vec<_>>().join("_")).unwrap_or_default();
            Some(format!("\u{2039}{t}\u{203a}"))
        }
        _ => None,
    }
}
