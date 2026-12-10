//! # weblo-view
//!
//! Weblo (HTML + CSS) on Vexlo (a ratatui UI on the GPU).
//!
//! ```text
//! HTML + CSS --weblo--> styled DOM --taffy--> pixel boxes --split by vexlo-render--> draw
//!                                                              |-- overlay: Overlay::fill / label_with
//!                                                              `-- grid:    ratatui cells
//! ```
//!
//! ```no_run
//! let html = std::fs::read_to_string("page.html").unwrap();
//! vexlo::shell::run(weblo_view::config_for(&html), weblo_view::WebView::new(html));
//! ```

pub mod css;
pub mod forms;
pub mod inline;
pub mod layout;
pub mod nav;
pub mod paint;
pub mod res;
pub mod select;
pub mod text;

use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent, KeyEventKind},
    style::Color,
};
use vexlo::{
    app::{App, Config},
    input::UiEvent,
    overlay::Overlay,
};
use weblo_js::JsPage;
use weblo::css::matching::ElementState;
use weblo::style::{MediaEnv, Page};

use crate::{
    layout::{Laid, StyleCache, layout_doc_with},
    nav::{Entry, History, Target},
    select::{Frag, Pos, Selection},
    paint::{Cmd, draw_grid, paint},
    text::Fonts,
};

/// One terminal cell is `FONT_PX` high, so a Grid box's text is the same size as `16px` page text.
pub const FONT_PX: u32 = 16;

fn to_color(c: [f32; 4]) -> Color {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::Rgb(b(c[0]), b(c[1]), b(c[2]))
}

/// A window config for `html`: title from `<title>`, window background from the page's
/// `<html>`/`<body>` background, default text color from `<body>`.
pub fn config_for(html: &str) -> Config {
    let page = Page::from_html(html, MediaEnv::default());
    config_from_canvas(layout::canvas(page.as_ref()))
}

fn config_from_canvas(canvas: layout::Canvas) -> Config {
    let title: &'static str = Box::leak(if canvas.title.is_empty() { "Weblo".into() } else { canvas.title }.into_boxed_str());
    Config {
        title,
        regular: vexlo::demo::REGULAR,
        bold: Some(vexlo::demo::BOLD),
        font_px: FONT_PX,
        bg: canvas.bg.map(to_color).unwrap_or(Config::DEFAULT_BG),
        fg: canvas.fg.map(to_color).unwrap_or(Config::DEFAULT_FG),
    }
}

/// An HTML page shown in a Vexlo window. Scroll with Up/Down, PageUp/PageDown, Home/End; Esc quits.
pub struct WebView {
    html: String,
    fonts: Fonts,
    laid: Option<Laid>,
    /// Window size in pixels the current layout was made for.
    viewport: (f32, f32),
    cell: (f32, f32),
    scroll: f32,
    quit: bool,
    /// Set by [`WebView::interactive`]: the page's scripts run, and clicks reach them.
    js: Option<JsPage>,
    seen_version: u64,
    /// Where the page's `localStorage` is kept between runs (none: only for this run).
    storage: Option<stolo::Area>,
    font_key: Option<u64>,
    styles: StyleCache,
    press: Option<(f32, f32)>,
    last_drag_y: f32,
    dragged: bool,
    /// A text box being typed into: the element and its text so far.
    edit: Option<(weblo::NodeId, String)>,
    /// File the page came from (relative links resolve against its folder).
    path: Option<std::path::PathBuf>,
    history: History,
    /// The element under the mouse (drives `:hover`), and the one held down (`:active`).
    hover: Option<weblo::NodeId>,
    active: Option<weblo::NodeId>,
    pointer: Option<(f32, f32)>,
    /// Re-style (not just re-lay-out) on the next frame: hover/active changed.
    restyle: bool,
    /// Text for the status bar at the bottom: the hovered link, or a note about what a click did.
    note: Option<String>,
    /// `#fragment` to scroll to once the next layout is done.
    pending_fragment: Option<String>,
    /// The mouse has been seen (it selects text by dragging; touch drags scroll instead).
    mouse: bool,
    selecting: bool,
    /// Where the current drag started (a caret position, so scrolling during the drag cannot move it).
    anchor_pos: Option<Pos>,
    sel: Option<Selection>,
    /// The page's text fragments (document coordinates), rebuilt after a layout when a selection needs them.
    frags: Option<Vec<Frag>>,
    last_click: Option<(std::time::Instant, (f32, f32))>,
    /// Text to hand to the system clipboard (`App::take_copy`).
    copy: Option<String>,
}

/// The built-in fonts: Vexlo's mono pair (for `monospace`, and the default when a page names no
/// family we know) plus Liberation Sans, which stands in for `sans-serif`, `serif` and friends.
pub fn default_fonts() -> Fonts {
    let mut f = Fonts::new(vexlo::demo::REGULAR, vexlo::demo::BOLD);
    for (bold, italic, data) in [
        (false, false, &include_bytes!("../../../assets/LiberationSans-Regular.ttf")[..]),
        (true, false, &include_bytes!("../../../assets/LiberationSans-Bold.ttf")[..]),
        (false, true, &include_bytes!("../../../assets/LiberationSans-Italic.ttf")[..]),
        (true, true, &include_bytes!("../../../assets/LiberationSans-BoldItalic.ttf")[..]),
    ] {
        f.register_static("sans-serif", bold, italic, data);
    }
    f
}

/// `:hover` / `:active` / `:focus` for the layout: the hovered element and its ancestors, and so on.
fn state_of(
    doc: &weblo::Document,
    n: weblo::NodeId,
    st: ElementState,
    hover: Option<weblo::NodeId>,
    active: Option<weblo::NodeId>,
    focus: Option<weblo::NodeId>,
) -> bool {
    match st {
        ElementState::Hover => nav::is_self_or_ancestor(doc, n, hover),
        ElementState::Active => nav::is_self_or_ancestor(doc, n, active),
        ElementState::Focus | ElementState::FocusVisible => focus == Some(n),
        ElementState::FocusWithin => nav::is_self_or_ancestor(doc, n, focus),
        _ => false,
    }
}

/// Hit-region id of the page area.
const PAGE_HIT: u32 = 1;
/// A press that moves more than this many pixels is a scroll, not a click.
const DRAG_SLOP: f32 = 8.0;

impl WebView {
    pub fn new(html: String) -> Self {
        Self {
            html,
            fonts: default_fonts(),
            laid: None,
            viewport: (0.0, 0.0),
            cell: (1.0, 1.0),
            scroll: 0.0,
            quit: false,
            js: None,
            seen_version: 0,
            storage: None,
            font_key: None,
            styles: StyleCache::default(),
            press: None,
            last_drag_y: 0.0,
            dragged: false,
            edit: None,
            path: None,
            history: History::new(Entry { path: None, html: String::new(), scroll: 0.0 }),
            hover: None,
            active: None,
            pointer: None,
            restyle: false,
            note: None,
            pending_fragment: None,
            mouse: false,
            selecting: false,
            anchor_pos: None,
            sel: None,
            frags: None,
            last_click: None,
            copy: None,
        }
        .with_history_root()
    }

    fn with_history_root(mut self) -> Self {
        self.history = History::new(Entry { path: self.path.clone(), html: self.html.clone(), scroll: 0.0 });
        self
    }

    /// Tells the view which file the page came from, so relative links (`next.html`) open files next to it.
    pub fn with_path(mut self, path: impl Into<std::path::PathBuf>) -> Self {
        self.path = Some(path.into());
        self.history = History::new(Entry { path: self.path.clone(), html: self.html.clone(), scroll: 0.0 });
        self
    }

    /// Like [`WebView::new`], but runs the page's `<script>`s (weblo-js) and sends clicks/taps to
    /// the elements under the pointer. The layout follows the live DOM.
    pub fn interactive(html: String) -> Result<Self, String> {
        Self::interactive_in(html, None)
    }

    /// [`WebView::interactive`] with the page's `localStorage` (game saves) kept in `storage`, a
    /// [`stolo::Area`]: it is loaded before the scripts run and written back whenever it changes.
    pub fn interactive_with(html: String, storage: stolo::Area) -> Result<Self, String> {
        Self::interactive_in(html, Some(storage))
    }

    fn interactive_in(html: String, storage: Option<stolo::Area>) -> Result<Self, String> {
        let js = Self::boot(&html, storage.as_ref())?;
        let mut v = Self::new(html);
        v.seen_version = js.version();
        v.js = Some(js);
        v.storage = storage;
        Ok(v)
    }

    /// Runs the page's scripts with `localStorage` preloaded from `storage`.
    fn boot(html: &str, storage: Option<&stolo::Area>) -> Result<JsPage, String> {
        let opts = weblo_js::LoadOptions { storage: storage.map(|a| a.to_json()), ..Default::default() };
        let js = JsPage::load_with(html, opts)?;
        js.advance(0);
        Ok(js)
    }

    /// Writes `localStorage` to the storage area if the page changed it since the last call.
    pub fn persist(&self) {
        if let (Some(js), Some(area)) = (&self.js, &self.storage) {
            if let Some(json) = js.take_storage() {
                if let Err(e) = area.replace_from_json(&json) {
                    eprintln!("could not save: {e}");
                }
            }
        }
    }

    pub fn js(&self) -> Option<&JsPage> {
        self.js.as_ref()
    }

    /// Window config for this page as it is now (after its scripts ran): title, background, text color.
    pub fn config(&self) -> Config {
        match &self.js {
            None => config_for(&self.html),
            Some(js) => {
                let doc = js.document();
                let (cascade, _) = weblo::style::Cascade::from_document(&doc, MediaEnv::default());
                let styles = cascade.compute_all(&doc, &weblo::css::matching::MatchContext::default());
                let canvas = layout::canvas(weblo::style::PageRef { document: &doc, styles: &styles });
                config_from_canvas(canvas)
            }
        }
    }

    pub fn from_file(path: &str) -> std::io::Result<Self> {
        Ok(Self::new(std::fs::read_to_string(path)?))
    }

    /// Lays the page out for a window of `viewport` pixels (re-parsing, so `@media` queries follow
    /// the window size).
    pub fn relayout(&mut self, viewport: (f32, f32), cell: (f32, f32)) {
        // Pages can bring their own fonts (`@font-face` with a base64 `data:` URL); register them once per change.
        let (hover, active, edit) = (self.hover, self.active, self.edit.as_ref().map(|e| e.0));
        let laid = match &self.js {
            Some(js) => {
                let doc = js.document();
                let key = layout::style_key(&doc, (0.0, 0.0)).0;
                if self.font_key != Some(key) {
                    layout::register_page_fonts(&doc, &mut self.fonts);
                    self.font_key = Some(key);
                }
                let state = |n, st| state_of(&doc, n, st, hover, active, edit);
                layout_doc_with(&doc, viewport, cell, &self.fonts, &mut self.styles, &state)
            }
            None => {
                let doc = weblo::html::parse(&self.html);
                if self.font_key.is_none() {
                    layout::register_page_fonts(&doc, &mut self.fonts);
                    self.font_key = Some(0);
                }
                let state = |n, st| state_of(&doc, n, st, hover, active, edit);
                layout_doc_with(&doc, viewport, cell, &self.fonts, &mut self.styles, &state)
            }
        };
        self.laid = Some(laid);
        if let Some(js) = &self.js {
            self.seen_version = js.version();
        }
        self.viewport = viewport;
        self.cell = cell;
        self.restyle = false;
        let old = self.frags.take();
        if self.sel.is_some() {
            let new = self.fragments().clone();
            if old.as_ref().map(|o| o.iter().map(|f| &f.text).eq(new.iter().map(|f| &f.text))) != Some(true) {
                self.sel = None; // the text changed under the selection
            }
        }
        if let Some(name) = self.pending_fragment.take() {
            self.scroll_to_fragment(&name);
        }
        self.scroll_by(0.0);
    }

    fn max_scroll(&self) -> f32 {
        let doc = self.laid.as_ref().map_or(0.0, |l| l.height);
        let over = (doc - self.viewport.1).max(0.0);
        (over / self.cell.1).ceil() * self.cell.1
    }

    /// Scrolls by `dy` pixels (clamped, rounded to whole rows).
    pub fn scroll_by(&mut self, dy: f32) {
        let max = self.max_scroll();
        self.scroll = (((self.scroll + dy) / self.cell.1).round() * self.cell.1).clamp(0.0, max);
    }

    pub fn laid(&self) -> Option<&Laid> {
        self.laid.as_ref()
    }
}

impl WebView {
    /// What a click on `n` does: forms first (when scripts run), then the page's own handlers, then links.
    fn click_node(&mut self, n: weblo::NodeId) {
        if self.js.is_some() {
            self.commit_edit();
            let js = self.js.as_ref().expect("js");
            match forms::control_at(&js.document(), n) {
                Some((id, forms::Control::Text(v))) => {
                    self.edit = Some((id, v));
                    self.restyle = true;
                    return;
                }
                Some((id, forms::Control::Toggle { checked, radio })) => {
                    js.set_value(id, if radio || !checked { "1" } else { "0" });
                    js.advance(300);
                    return;
                }
                Some((id, forms::Control::Select)) => {
                    js.select_next(id);
                    js.advance(300);
                    return;
                }
                None => {}
            }
            let proceed = js.click_node(n);
            js.advance(300);
            if !proceed {
                return; // the page handled it (preventDefault)
            }
        }
        // Follow an <a href>.
        let href = match &self.js {
            Some(js) => nav::link_at(&js.document(), n).map(|l| l.1),
            None => nav::link_at(&weblo::html::parse(&self.html), n).map(|l| l.1),
        };
        if let Some(href) = href {
            self.follow(&href);
        }
    }

    /// The page's text fragments (built on demand, dropped at each layout).
    fn fragments(&mut self) -> &Vec<Frag> {
        if self.frags.is_none() {
            let v = match &self.laid {
                Some(laid) => crate::select::collect(laid, &self.fonts, self.cell, self.viewport.0),
                None => vec![],
            };
            self.frags = Some(v);
        }
        self.frags.as_ref().expect("built")
    }

    /// The caret position under a window position.
    fn pos_at_screen(&mut self, p: (f32, f32)) -> Option<Pos> {
        let (x, y) = (p.0, p.1 + self.scroll);
        self.fragments();
        crate::select::pos_at(self.frags.as_ref()?, &self.fonts, x, y)
    }

    /// The selected text, if any.
    pub fn selected_text(&mut self) -> Option<String> {
        let sel = self.sel.filter(|s| !s.is_empty())?;
        if self.frags.is_none() {
            self.fragments();
        }
        Some(crate::select::text(self.frags.as_ref()?, &self.fonts, &sel))
    }

    /// Selects the whole page.
    pub fn select_all(&mut self) {
        let all = crate::select::all(self.fragments());
        self.sel = all;
    }

    /// How far the page is scrolled, in pixels.
    pub fn scroll(&self) -> f32 {
        self.scroll
    }

    /// The status-bar text: the hovered link's target, or a note about what the last click did.
    pub fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    /// Follows a link as a click would.
    pub fn follow(&mut self, href: &str) {
        match nav::classify(href, self.path.as_deref()) {
            Target::Nothing => {}
            Target::Fragment(name) => {
                self.history.save_scroll(self.scroll);
                self.scroll_to_fragment(&name);
                self.note = None;
            }
            Target::External(url) => self.note = Some(format!("Not opened (no network here): {url}")),
            Target::File(path, frag) => match std::fs::read_to_string(&path) {
                Ok(html) => {
                    self.history.save_scroll(self.scroll);
                    self.history.push(Entry { path: Some(path.clone()), html: html.clone(), scroll: 0.0 });
                    self.load(html, Some(path), frag, 0.0);
                }
                Err(e) => self.note = Some(format!("Cannot open {}: {e}", path.display())),
            },
        }
    }

    pub fn go_back(&mut self) {
        self.history.save_scroll(self.scroll);
        if let Some(e) = self.history.back().cloned() {
            self.load(e.html, e.path, None, e.scroll);
        }
    }

    pub fn go_forward(&mut self) {
        self.history.save_scroll(self.scroll);
        if let Some(e) = self.history.forward().cloned() {
            self.load(e.html, e.path, None, e.scroll);
        }
    }

    /// Replaces the page (scripts restart if this view runs them) and scrolls to `fragment` or `scroll`.
    fn load(&mut self, html: String, path: Option<std::path::PathBuf>, fragment: Option<String>, scroll: f32) {
        let interactive = self.js.is_some();
        self.persist();
        self.js = None;
        if interactive {
            match Self::boot(&html, self.storage.as_ref()) {
                Ok(js) => {
                    self.seen_version = js.version();
                    self.js = Some(js);
                }
                Err(e) => self.note = Some(format!("Scripts failed: {e}")),
            }
        }
        self.html = html;
        self.path = path;
        self.laid = None;
        self.styles = StyleCache::default();
        self.font_key = None;
        self.hover = None;
        self.active = None;
        self.edit = None;
        self.scroll = scroll;
        self.pending_fragment = fragment;
        self.note = None;
        self.sel = None;
        self.frags = None;
        self.last_click = None; // a click on the new page is not a double-click with one on the old
        // Force the next frame to rebuild even at the same window size.
        self.viewport = (0.0, 0.0);
    }

    fn set_hover(&mut self, over: Option<weblo::NodeId>) {
        if over == self.hover {
            return;
        }
        self.hover = over;
        self.restyle = true;
        self.note = over.and_then(|n| match &self.js {
            Some(js) => nav::link_at(&js.document(), n).map(|l| l.1),
            None => nav::link_at(&weblo::html::parse(&self.html), n).map(|l| l.1),
        });
        // Do not show script pseudo-links.
        if self.note.as_deref().is_some_and(|h| matches!(nav::classify(h, None), Target::Nothing)) {
            self.note = None;
        }
    }

    /// Scrolls so the element named by `#name` is at the top (the top of the page for an empty name).
    fn scroll_to_fragment(&mut self, name: &str) {
        let y = if name.is_empty() || name.eq_ignore_ascii_case("top") && self.find_fragment_node("top").is_none() {
            Some(0.0)
        } else {
            self.find_fragment_node(name).and_then(|n| self.laid.as_ref().and_then(|l| l.y_of(n)))
        };
        match y {
            Some(y) => {
                self.scroll = 0.0;
                self.scroll_by(y);
            }
            None if self.laid.is_none() => self.pending_fragment = Some(name.to_string()),
            None => self.note = Some(format!("No such anchor: #{name}")),
        }
    }

    fn find_fragment_node(&self, name: &str) -> Option<weblo::NodeId> {
        match &self.js {
            Some(js) => nav::find_fragment(&js.document(), name),
            None => nav::find_fragment(&weblo::html::parse(&self.html), name),
        }
    }

    /// Hands the text typed into a box to the page.
    fn commit_edit(&mut self) {
        if let (Some((node, value)), Some(js)) = (self.edit.take(), &self.js) {
            js.set_value(node, &value);
            js.advance(300);
        }
    }

    /// The visible text of the last layout, one line per row (for tests and debugging).
    pub fn dump_text(&self) -> String {
        let Some(laid) = self.laid.as_ref() else { return String::new() };
        let mut rows: Vec<(i32, f32, String)> = Vec::new();
        for c in paint(laid, &self.fonts, self.cell, self.scroll, self.viewport) {
            if let Cmd::Text { x, y, text, .. } = c {
                let key = y.round() as i32;
                match rows.iter_mut().find(|r| (r.0 - key).abs() <= 3) {
                    Some(r) => r.2.push_str(&format!("{}{text}", if x > r.1 { " " } else { "" })),
                    None => rows.push((key, x, text)),
                }
            }
        }
        rows.sort_by_key(|r| r.0);
        rows.into_iter().map(|r| r.2).collect::<Vec<_>>().join("\n")
    }
}

impl App for WebView {
    fn ui(&mut self, frame: &mut Frame, ov: &mut Overlay, _t: f32) {
        let cell = ov.cells(1.0, 1.0);
        let area = frame.area();
        let viewport = (area.width as f32 * cell.0, area.height as f32 * cell.1);
        if let Some(js) = &self.js {
            if viewport != self.viewport {
                js.set_viewport(viewport.0, viewport.1);
                js.advance(0);
            }
        }
        let stale = self.js.as_ref().is_some_and(|j| j.version() != self.seen_version);
        if self.laid.is_none() || viewport != self.viewport || cell != self.cell || stale || self.restyle {
            self.relayout(viewport, cell);
        }
        ov.hit(PAGE_HIT, (0.0, 0.0), viewport);
        // The page's own background and text colour (they can change when the page does, or on navigation).
        {
            let c = &self.laid.as_ref().expect("laid out").canvas;
            let mut st = ratatui::style::Style::default();
            if let Some(bg) = c.bg {
                st = st.bg(to_color(bg));
            }
            if let Some(fg) = c.fg {
                st = st.fg(to_color(fg));
            }
            frame.buffer_mut().set_style(area, st);
        }
        // Highlights, by fragment, found again by position when its text is drawn.
        let highlights: std::collections::HashMap<(i32, i32, String), (f32, f32, f32, f32)> = match self.sel {
            Some(sel) if !sel.is_empty() => {
                let frags = self.fragments().clone();
                crate::select::spans(&frags, &self.fonts, &sel)
                    .into_iter()
                    .map(|(i, x0, x1)| {
                        let f = &frags[i];
                        ((f.x.round() as i32, f.y.round() as i32, f.text.clone()), (x0, x1, f.y, f.h))
                    })
                    .collect()
            }
            _ => Default::default(),
        };
        let laid = self.laid.as_ref().expect("laid out");
        for cmd in paint(laid, &self.fonts, cell, self.scroll, viewport) {
            match cmd {
                Cmd::Rect { rect, color } => ov.fill((rect[0], rect[1]), (rect[2], rect[3]), color),
                Cmd::Rounded { rect, color, radius, ring } => {
                    if ring > 0.0 {
                        ov.stroke_rounded((rect[0], rect[1]), (rect[2], rect[3]), radius, ring, color);
                    } else {
                        ov.fill_rounded((rect[0], rect[1]), (rect[2], rect[3]), radius, color);
                    }
                }
                Cmd::Text { x, y, text, px, font, color } => {
                    if let Some(&(x0, x1, fy, fh)) = highlights.get(&((x + 1.0).round() as i32, (y + 1.0 + self.scroll).round() as i32, text.clone())) {
                        ov.fill((x0, fy - self.scroll), (x1 - x0, fh), [0.25, 0.5, 0.95, 0.4]);
                    }
                    ov.label_with(self.fonts.data(font), (x, y), &text, px, color);
                }
                Cmd::Image { rect, src, alpha } => {
                    ov.picture(
                        &src,
                        || res::load(&src).map(|d| vexlo::overlay::Image { width: d.width, height: d.height, rgba: d.rgba.clone() }),
                        (rect[0], rect[1]),
                        (rect[2], rect[3]),
                        [1.0, 1.0, 1.0, alpha],
                    );
                }
                Cmd::Grid(g) => draw_grid(frame.buffer_mut(), area, &g),
            }
        }
        if let (Some(note), None) = (&self.note, &self.edit) {
            let h = cell.1 * 1.25;
            let w = (note.chars().count() as f32 + 2.0) * cell.0;
            ov.fill((0.0, viewport.1 - h), (w.min(viewport.0), h), [0.12, 0.12, 0.14, 0.92]);
            ov.label_with(self.fonts.data(0), (cell.0, viewport.1 - h + cell.1 * 0.1), note, 16.0, [0.95, 0.95, 0.95, 1.0]);
        }
        if let Some((_, buf)) = &self.edit {
            let h = cell.1 * 1.5;
            ov.fill((0.0, viewport.1 - h), (viewport.0, h), [0.1, 0.1, 0.1, 0.95]);
            ov.label_with(self.fonts.data(0), (cell.0, viewport.1 - h + cell.1 * 0.25), &format!("Type, Enter accepts, Esc cancels: {buf}_"), 16.0, [1.0, 1.0, 1.0, 1.0]);
        }
    }

    fn tick(&mut self, dt: f32) {
        if let Some(js) = &self.js {
            js.advance((dt * 1000.0).round() as u32);
        }
        self.persist();
    }

    fn wheel(&mut self, dy: f32) {
        self.scroll_by(dy);
    }

    fn title(&self) -> Option<String> {
        let t = &self.laid.as_ref()?.canvas.title;
        Some(if t.trim().is_empty() { "Weblo".to_string() } else { t.clone() })
    }

    fn take_copy(&mut self) -> Option<String> {
        self.copy.take()
    }

    fn pointer_moved(&mut self, pos: Option<(f32, f32)>) {
        self.mouse |= pos.is_some();
        self.pointer = pos;
        let over = match (pos, &self.laid) {
            (Some(p), Some(laid)) => laid.hit(&self.fonts, p.0, p.1, self.scroll),
            _ => None,
        };
        self.set_hover(over);
    }

    fn event(&mut self, ev: UiEvent) {
        match ev {
            UiEvent::Press { pos, .. } => {
                self.press = Some(pos);
                self.last_drag_y = pos.1;
                self.dragged = false;
                self.sel = None;
                self.selecting = false;
                if self.mouse {
                    self.anchor_pos = self.pos_at_screen(pos);
                    self.selecting = self.anchor_pos.is_some();
                    let now = std::time::Instant::now();
                    // double-click selects a word
                    let double = self.last_click.is_some_and(|(t, p)| now.duration_since(t).as_millis() < 450 && (p.0 - pos.0).abs() < 4.0 && (p.1 - pos.1).abs() < 4.0);
                    self.last_click = Some((now, pos));
                    if double {
                        if let Some(p) = self.pos_at_screen(pos) {
                            let frags = self.fragments().clone();
                            self.sel = crate::select::word_at(&frags, p);
                            self.selecting = false;
                            self.dragged = true; // not a click: do not follow a link on the word
                        }
                    }
                }
                let under = self.laid.as_ref().and_then(|l| l.hit(&self.fonts, pos.0, pos.1, self.scroll));
                if under != self.active {
                    self.active = under;
                    self.restyle = true;
                }
            }
            UiEvent::Drag { pos, .. } if self.mouse && self.selecting => {
                let Some(p) = self.press else { return };
                if self.dragged || (pos.1 - p.1).abs() > DRAG_SLOP || (pos.0 - p.0).abs() > DRAG_SLOP {
                    self.dragged = true;
                    // dragging past the top or bottom edge scrolls
                    if pos.1 < 0.0 {
                        self.scroll_by(-self.cell.1);
                    } else if pos.1 > self.viewport.1 {
                        self.scroll_by(self.cell.1);
                    }
                    let focus = self.pos_at_screen(pos);
                    if let (Some(anchor), Some(focus)) = (self.anchor_pos, focus) {
                        self.sel = Some(Selection { anchor, focus });
                    }
                }
            }
            UiEvent::Drag { pos, .. } => {
                if let Some(p) = self.press {
                    if self.dragged || (pos.1 - p.1).abs() > DRAG_SLOP || (pos.0 - p.0).abs() > DRAG_SLOP {
                        self.dragged = true;
                        self.scroll_by(self.last_drag_y - pos.1);
                        self.last_drag_y = pos.1;
                        if self.active.take().is_some() {
                            self.restyle = true;
                        }
                    }
                }
            }
            UiEvent::Click(_) if !self.dragged => {
                if self.active.take().is_some() {
                    self.restyle = true;
                }
                let Some(p) = self.press else { return };
                let hit = self.laid.as_ref().and_then(|l| l.hit(&self.fonts, p.0, p.1, self.scroll));
                let Some(n) = hit else { return };
                self.click_node(n);
            }
            UiEvent::Release | UiEvent::Click(_) => {
                if self.active.take().is_some() {
                    self.restyle = true;
                }
            }
            UiEvent::Hover(_) => {}
        }
    }

    fn key(&mut self, key: KeyEvent) {
        if key.kind == KeyEventKind::Release {
            return;
        }
        if let Some((_, buf)) = self.edit.as_mut() {
            match key.code {
                KeyCode::Enter => self.commit_edit(),
                KeyCode::Esc => self.edit = None,
                KeyCode::Backspace => {
                    buf.pop();
                }
                KeyCode::Char(c) if !key.modifiers.contains(ratatui::crossterm::event::KeyModifiers::CONTROL) => buf.push(c),
                _ => {}
            }
            return;
        }
        if let (KeyCode::Char(c), Some(js)) = (key.code, &self.js) {
            let target = forms::hotkey_target(&js.document(), c, key.modifiers);
            if let Some(n) = target {
                js.click_node(n);
                js.advance(300);
                return;
            }
        }
        let page = (self.viewport.1 - 2.0 * self.cell.1).max(self.cell.1);
        let alt = key.modifiers.contains(ratatui::crossterm::event::KeyModifiers::ALT);
        match key.code {
            KeyCode::Char(c) if key.modifiers.contains(ratatui::crossterm::event::KeyModifiers::CONTROL) && matches!(c, 'c' | 'C' | '\u{3}') => {
                self.copy = self.selected_text();
            }
            KeyCode::Char(c) if key.modifiers.contains(ratatui::crossterm::event::KeyModifiers::CONTROL) && matches!(c, 'a' | 'A' | '\u{1}') => self.select_all(),
            KeyCode::Esc if self.sel.is_some() => self.sel = None,
            KeyCode::Left if alt => self.go_back(),
            KeyCode::Right if alt => self.go_forward(),
            KeyCode::Backspace => self.go_back(),
            KeyCode::Down => self.scroll_by(3.0 * self.cell.1),
            KeyCode::Up => self.scroll_by(-3.0 * self.cell.1),
            KeyCode::PageDown | KeyCode::Char(' ') => self.scroll_by(page),
            KeyCode::PageUp => self.scroll_by(-page),
            KeyCode::Home => self.scroll_by(-self.scroll),
            KeyCode::End => self.scroll_by(self.max_scroll()),
            KeyCode::Esc => self.quit = true,
            _ => {}
        }
    }

    fn should_quit(&self) -> bool {
        self.quit
    }
}

impl Drop for WebView {
    fn drop(&mut self) {
        self.persist();
    }
}
