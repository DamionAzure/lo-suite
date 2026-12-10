//! The HUD maker: a declarative description of what is drawn on top of the 3D view.
//!
//! You build a [`Ui`] in your `world.rs` from widgets, the same chained-function style as levels:
//!
//! ```ignore
//! Ui::new()
//!     .health_bar(HealthBar::new().position(Anchor::BottomLeft))
//!     .hotbar(Hotbar::new().position(Anchor::BottomCenter)
//!         .slot(HotbarSlot::new("Pistol").icon(Icon::Pistol).count("{ammo}"))
//!         .slot(HotbarSlot::new("Medkit").icon(SpriteKind::Medkit)))
//!     .keys(KeyRing::new().position(Anchor::BottomRight))
//!     .stat(Stat::new("{treasure}/{treasure_total}").icon(SpriteKind::Treasure).position(Anchor::TopLeft))
//!     .minimap(Minimap::new().position(Anchor::TopRight))
//!     .crosshair(Crosshair::new())
//!     .toast(Toast::new())
//! ```
//!
//! Widgets are drawn *into the picture* with a built-in pixel font (see `hud.rs`), so they look the
//! same in every terminal. Widgets that share an [`Anchor`] **stack** instead of overlapping,
//! in this order, nearest the screen edge first: health, gauges, stats, keys, custom text,
//! minimap, hotbar, toast.
//!
//! Text in `Stat`, `Custom` and hotbar counts is a **template**: `{health}` `{max_health}`
//! `{treasure}` `{treasure_total}` `{keys}` `{enemies}` `{level}` `{levels}` `{level_name}`
//! `{room}` `{title}` `{selected}` — plus any variable your game sets with `Game::set_var`.
use crate::color::Rgb;
use crate::sprite::SpriteKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    TopLeft,
    TopCenter,
    TopRight,
    CenterLeft,
    Center,
    CenterRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl Anchor {
    pub(crate) const COUNT: usize = 9;
    pub(crate) fn index(self) -> usize {
        self as usize
    }
    pub(crate) fn is_bottom(self) -> bool {
        matches!(self, Anchor::BottomLeft | Anchor::BottomCenter | Anchor::BottomRight)
    }
    pub(crate) fn is_middle(self) -> bool {
        matches!(self, Anchor::CenterLeft | Anchor::Center | Anchor::CenterRight)
    }
    /// 0 = left, 1 = centre, 2 = right.
    pub(crate) fn column(self) -> u8 {
        match self {
            Anchor::TopLeft | Anchor::CenterLeft | Anchor::BottomLeft => 0,
            Anchor::TopCenter | Anchor::Center | Anchor::BottomCenter => 1,
            _ => 2,
        }
    }
}

/// A small picture for hotbar slots and stats: any sprite, or one of the built-in glyphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Sprite(SpriteKind),
    Heart,
    Pistol,
    Map,
    Coin,
    Shield,
}

impl From<SpriteKind> for Icon {
    fn from(k: SpriteKind) -> Self {
        Icon::Sprite(k)
    }
}

/// Colors shared by every widget.
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub panel: Rgb,
    /// 0 = transparent panels, 1 = solid.
    pub panel_alpha: f32,
    pub border: Rgb,
    pub text: Rgb,
    pub dim: Rgb,
    pub accent: Rgb,
    pub good: Rgb,
    pub warn: Rgb,
    pub bad: Rgb,
}

impl Theme {
    pub fn new() -> Self {
        Theme {
            panel: Rgb(14, 14, 20),
            panel_alpha: 0.72,
            border: Rgb(96, 100, 120),
            text: Rgb(236, 236, 240),
            dim: Rgb(130, 132, 146),
            accent: Rgb(255, 214, 90),
            good: Rgb(70, 200, 90),
            warn: Rgb(230, 170, 50),
            bad: Rgb(220, 60, 50),
        }
    }
    pub fn panel(mut self, color: Rgb, alpha: f32) -> Self {
        self.panel = color;
        self.panel_alpha = alpha.clamp(0.0, 1.0);
        self
    }
    pub fn border(mut self, c: Rgb) -> Self { self.border = c; self }
    pub fn text(mut self, c: Rgb) -> Self { self.text = c; self }
    pub fn accent(mut self, c: Rgb) -> Self { self.accent = c; self }
    /// Colors of a full / half / nearly empty health bar.
    pub fn health_colors(mut self, good: Rgb, warn: Rgb, bad: Rgb) -> Self {
        self.good = good;
        self.warn = warn;
        self.bad = bad;
        self
    }
}
impl Default for Theme { fn default() -> Self { Self::new() } }

// ------------------------------------------------------------------------------------ widgets

/// Shows the player's health: label, number and a bar that goes green → amber → red.
#[derive(Clone, Debug)]
pub struct HealthBar {
    pub enabled: bool,
    pub anchor: Anchor,
    pub show_value: bool,
    pub label: String,
    /// Bar length in HUD pixels.
    pub width: usize,
    /// A fixed fill color instead of the green/amber/red ramp.
    pub color: Option<Rgb>,
}
impl HealthBar {
    pub fn new() -> Self {
        Self { enabled: true, anchor: Anchor::BottomLeft, show_value: true, label: "HEALTH".into(), width: 78, color: None }
    }
    pub fn position(mut self, anchor: Anchor) -> Self { self.anchor = anchor; self }
    pub fn show_value(mut self, show: bool) -> Self { self.show_value = show; self }
    pub fn label(mut self, label: impl Into<String>) -> Self { self.label = label.into(); self }
    pub fn width(mut self, px: usize) -> Self { self.width = px.max(24); self }
    pub fn color(mut self, c: Rgb) -> Self { self.color = Some(c); self }
    pub fn enabled(mut self, on: bool) -> Self { self.enabled = on; self }
}
impl Default for HealthBar { fn default() -> Self { Self::new() } }

/// A bar for any number your game keeps with `Game::set_var` (ammo, stamina, mana…).
#[derive(Clone, Debug)]
pub struct Gauge {
    pub enabled: bool,
    pub anchor: Anchor,
    pub label: String,
    /// Name of the game variable holding the current value.
    pub var: String,
    pub max: f64,
    pub color: Rgb,
    pub width: usize,
    pub show_value: bool,
}
impl Gauge {
    pub fn new(label: impl Into<String>, var: impl Into<String>) -> Self {
        Self { enabled: true, anchor: Anchor::BottomLeft, label: label.into(), var: var.into(), max: 100.0, color: Rgb(90, 150, 240), width: 78, show_value: true }
    }
    pub fn max(mut self, max: f64) -> Self { self.max = max.max(f64::EPSILON); self }
    pub fn color(mut self, c: Rgb) -> Self { self.color = c; self }
    pub fn position(mut self, anchor: Anchor) -> Self { self.anchor = anchor; self }
    pub fn width(mut self, px: usize) -> Self { self.width = px.max(24); self }
    pub fn show_value(mut self, show: bool) -> Self { self.show_value = show; self }
}

/// An icon with a line of templated text next to it, e.g. a treasure counter.
#[derive(Clone, Debug)]
pub struct Stat {
    pub enabled: bool,
    pub anchor: Anchor,
    pub text: String,
    pub icon: Option<Icon>,
    pub color: Option<Rgb>,
}
impl Stat {
    pub fn new(template: impl Into<String>) -> Self {
        Self { enabled: true, anchor: Anchor::TopLeft, text: template.into(), icon: None, color: None }
    }
    pub fn icon(mut self, icon: impl Into<Icon>) -> Self { self.icon = Some(icon.into()); self }
    pub fn position(mut self, anchor: Anchor) -> Self { self.anchor = anchor; self }
    pub fn color(mut self, c: Rgb) -> Self { self.color = Some(c); self }
}

/// The gold and silver keys: lit when carried, dark outlines when not.
#[derive(Clone, Copy, Debug)]
pub struct KeyRing { pub enabled: bool, pub anchor: Anchor }
impl KeyRing {
    pub fn new() -> Self { Self { enabled: true, anchor: Anchor::BottomRight } }
    pub fn position(mut self, anchor: Anchor) -> Self { self.anchor = anchor; self }
}
impl Default for KeyRing { fn default() -> Self { Self::new() } }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrosshairStyle { Plus, Dot, Brackets }

#[derive(Clone, Copy, Debug)]
pub struct Crosshair { pub enabled: bool, pub color: Rgb, pub style: CrosshairStyle, pub lock_color: Rgb }
impl Crosshair {
    pub fn new() -> Self { Self { enabled: true, color: Rgb(235, 235, 235), style: CrosshairStyle::Plus, lock_color: Rgb(255, 80, 60) } }
    pub fn color(mut self, color: Rgb) -> Self { self.color = color; self }
    pub fn style(mut self, style: CrosshairStyle) -> Self { self.style = style; self }
    /// Color of the lock-on brackets and of the reticle while an enemy is locked.
    pub fn lock_color(mut self, color: Rgb) -> Self { self.lock_color = color; self }
}
impl Default for Crosshair { fn default() -> Self { Self::new() } }

/// A player-centred map. `M` shows or hides it.
#[derive(Clone, Copy, Debug)]
pub struct Minimap {
    pub enabled: bool,
    pub anchor: Anchor,
    /// Side length in HUD pixels.
    pub size: usize,
    /// How many tiles it shows in each direction from the player.
    pub radius: f64,
    pub visible_by_default: bool,
    pub show_enemies: bool,
}
impl Minimap {
    pub fn new() -> Self {
        Self { enabled: true, anchor: Anchor::TopRight, size: 56, radius: 8.0, visible_by_default: true, show_enemies: false }
    }
    pub fn position(mut self, anchor: Anchor) -> Self { self.anchor = anchor; self }
    pub fn size(mut self, px: usize) -> Self { self.size = px.clamp(16, 200); self }
    pub fn radius(mut self, tiles: f64) -> Self { self.radius = tiles.clamp(2.0, 64.0); self }
    pub fn visible_by_default(mut self, v: bool) -> Self { self.visible_by_default = v; self }
    /// A radar: show living enemies as red dots.
    pub fn show_enemies(mut self, v: bool) -> Self { self.show_enemies = v; self }
}
impl Default for Minimap { fn default() -> Self { Self::new() } }

/// One slot of a [`Hotbar`]. What a slot *does* is up to your game; the engine only draws it and
/// tracks which one is selected (`Game::selected_hotbar`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotbarSlot {
    pub label: String,
    /// Id of an `Item` (declared with `World::item`) this slot uses. Label, icon and ammo count
    /// are filled in from the item unless you set them here.
    pub item: Option<String>,
    pub icon: Option<Icon>,
    /// Template shown in the slot's corner, e.g. `"{ammo}"`.
    pub count: Option<String>,
}
impl HotbarSlot {
    pub fn new(label: impl Into<String>) -> Self { Self { label: label.into(), item: None, icon: None, count: None } }
    /// A slot bound to the item with this id; it takes the item's label and icon.
    pub fn item(id: impl Into<String>) -> Self {
        let id = id.into();
        Self { label: String::new(), item: Some(id), icon: None, count: None }
    }
    pub fn uses(mut self, item_id: impl Into<String>) -> Self { self.item = Some(item_id.into()); self }
    pub fn icon(mut self, icon: impl Into<Icon>) -> Self { self.icon = Some(icon.into()); self }
    pub fn count(mut self, template: impl Into<String>) -> Self { self.count = Some(template.into()); self }
}

/// Number-key hotbar (1-9). Slots are generic: weapons, spells, tools, blocks — your call.
#[derive(Clone, Debug)]
pub struct Hotbar { pub enabled: bool, pub anchor: Anchor, pub slots: Vec<HotbarSlot>, pub selected: usize }
impl Hotbar {
    pub fn new() -> Self { Self { enabled: true, anchor: Anchor::BottomCenter, slots: Vec::new(), selected: 0 } }
    pub fn position(mut self, anchor: Anchor) -> Self { self.anchor = anchor; self }
    /// Add a slot from a label (`.slot("Pistol")`) or a full [`HotbarSlot`].
    pub fn slot(mut self, slot: impl Into<HotbarSlot>) -> Self { self.slots.push(slot.into()); self }
    /// Add a slot bound to the item with this id (`.item("pistol")`).
    pub fn item(mut self, id: impl Into<String>) -> Self { self.slots.push(HotbarSlot::item(id)); self }
    pub fn slots(mut self, slots: impl IntoIterator<Item = impl Into<HotbarSlot>>) -> Self {
        self.slots.extend(slots.into_iter().map(Into::into)); self
    }
    pub fn selected(mut self, index: usize) -> Self { self.selected = index; self }
    pub fn enabled(mut self, enabled: bool) -> Self { self.enabled = enabled; self }
}
impl Default for Hotbar { fn default() -> Self { Self::new() } }
impl From<&str> for HotbarSlot { fn from(s: &str) -> Self { HotbarSlot::new(s) } }
impl From<String> for HotbarSlot { fn from(s: String) -> Self { HotbarSlot::new(s) } }

/// A game-defined text panel. `text` is a template (see the module docs); `\n` starts a new line.
#[derive(Clone, Debug)]
pub struct Custom {
    pub id: String,
    pub text: String,
    pub anchor: Anchor,
    pub enabled: bool,
    pub color: Rgb,
    /// Draw a translucent panel behind the text.
    pub panel: bool,
}
impl Custom {
    pub fn new(id: impl Into<String>, text: impl Into<String>) -> Self {
        Self { id: id.into(), text: text.into(), anchor: Anchor::TopLeft, enabled: true, color: Rgb(235, 235, 235), panel: true }
    }
    pub fn position(mut self, anchor: Anchor) -> Self { self.anchor = anchor; self }
    pub fn color(mut self, color: Rgb) -> Self { self.color = color; self }
    pub fn enabled(mut self, enabled: bool) -> Self { self.enabled = enabled; self }
    pub fn text(mut self, text: impl Into<String>) -> Self { self.text = text.into(); self }
    pub fn panel(mut self, panel: bool) -> Self { self.panel = panel; self }
}

/// Pop-up game messages ("Picked up the gold key", "Locked — you need the gold key"…).
#[derive(Clone, Copy, Debug)]
pub struct Toast { pub enabled: bool, pub anchor: Anchor }
impl Toast {
    pub fn new() -> Self { Self { enabled: true, anchor: Anchor::TopCenter } }
    pub fn position(mut self, anchor: Anchor) -> Self { self.anchor = anchor; self }
}
impl Default for Toast { fn default() -> Self { Self::new() } }

// ------------------------------------------------------------------------------------ the Ui

#[derive(Clone, Debug)]
pub struct Ui {
    pub health_bar: HealthBar,
    pub crosshair: Crosshair,
    pub minimap: Minimap,
    pub hotbar: Hotbar,
    pub custom: Vec<Custom>,
    pub gauges: Vec<Gauge>,
    pub stats: Vec<Stat>,
    pub keys: KeyRing,
    pub toast: Toast,
    pub theme: Theme,
    /// HUD pixel scale; `None` picks 1 or 2 from the picture size.
    pub scale: Option<usize>,
    /// Keep the plain-text line on the terminal's last row (default on, for games without a HUD).
    pub status_line: bool,
    /// Red flash when hurt, tint when picking things up, red edges at low health.
    pub flash: bool,
    /// Full-screen "YOU DIED" / "YOU ESCAPED" cards.
    pub end_screens: bool,
    /// Replace the defeat card's text: (title, subtitle). Subtitles take `{templates}` like `Custom`.
    pub defeat_text: Option<(String, String)>,
    /// Replace the victory card's text: (title, subtitle).
    pub victory_text: Option<(String, String)>,
}
impl Ui {
    /// An empty HUD: only the minimap, and the status text line, are on. Add widgets below.
    pub fn new() -> Self {
        Self {
            health_bar: HealthBar { enabled: false, ..HealthBar::new() },
            crosshair: Crosshair { enabled: false, ..Crosshair::new() },
            minimap: Minimap { enabled: true, visible_by_default: false, ..Minimap::new() },
            hotbar: Hotbar { enabled: false, ..Hotbar::new() },
            custom: Vec::new(),
            gauges: Vec::new(),
            stats: Vec::new(),
            keys: KeyRing { enabled: false, ..KeyRing::new() },
            toast: Toast { enabled: false, ..Toast::new() },
            theme: Theme::new(),
            scale: None,
            status_line: true,
            flash: false,
            end_screens: false,
            defeat_text: None,
            victory_text: None,
        }
    }

    /// A ready-made HUD: health bottom-left, hotbar bottom-centre, keys bottom-right, treasure
    /// top-left, minimap top-right, messages top-centre, crosshair, flashes and end screens.
    /// Start here and change what you like, e.g. `Ui::standard().theme(..)`.
    pub fn standard() -> Self {
        Ui::new()
            .health_bar(HealthBar::new())
            .keys(KeyRing::new())
            .stat(Stat::new("{treasure}/{treasure_total}").icon(SpriteKind::Treasure).position(Anchor::TopLeft))
            .stat(Stat::new("Level {level}/{levels}  {level_name}").position(Anchor::TopLeft))
            .minimap(Minimap::new())
            .crosshair(Crosshair::new())
            .toast(Toast::new())
            .flash(true)
            .end_screens(true)
            .status_line(false)
    }

    pub fn health_bar(mut self, widget: HealthBar) -> Self { self.health_bar = widget; self }
    pub fn crosshair(mut self, widget: Crosshair) -> Self { self.crosshair = widget; self }
    pub fn minimap(mut self, widget: Minimap) -> Self { self.minimap = widget; self }
    pub fn hotbar(mut self, widget: Hotbar) -> Self { self.hotbar = widget; self }
    pub fn custom(mut self, widget: Custom) -> Self { self.custom.push(widget); self }
    pub fn customs(mut self, widgets: impl IntoIterator<Item = Custom>) -> Self { self.custom.extend(widgets); self }
    pub fn gauge(mut self, widget: Gauge) -> Self { self.gauges.push(widget); self }
    pub fn stat(mut self, widget: Stat) -> Self { self.stats.push(widget); self }
    pub fn keys(mut self, widget: KeyRing) -> Self { self.keys = widget; self }
    pub fn toast(mut self, widget: Toast) -> Self { self.toast = widget; self }
    pub fn theme(mut self, theme: Theme) -> Self { self.theme = theme; self }
    pub fn scale(mut self, scale: usize) -> Self { self.scale = Some(scale.clamp(1, 4)); self }
    pub fn status_line(mut self, on: bool) -> Self { self.status_line = on; self }
    pub fn flash(mut self, on: bool) -> Self { self.flash = on; self }
    pub fn end_screens(mut self, on: bool) -> Self { self.end_screens = on; self }
    /// Your own words on the defeat card, e.g. `.defeat_text("FALLEN", "Wave {wave} · F to try again")`.
    pub fn defeat_text(mut self, title: impl Into<String>, subtitle: impl Into<String>) -> Self { self.defeat_text = Some((title.into(), subtitle.into())); self }
    /// Your own words on the victory card, e.g. `.victory_text("CHAMPION", "{score} points")`.
    pub fn victory_text(mut self, title: impl Into<String>, subtitle: impl Into<String>) -> Self { self.victory_text = Some((title.into(), subtitle.into())); self }
}
impl Default for Ui { fn default() -> Self { Self::new() } }
