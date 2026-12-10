//! Laid-out boxes -> a flat list of drawing commands. Nothing here touches a window, so the same
//! commands can be run by Vexlo (see `WebView::ui`), by tests, or by the `snapshot` example.
//!
//! Overlay boxes become pixel `Rect`/`Text` commands. Grid boxes are snapped to whole cells with
//! Weblo's `snap_to_cells` and become `Grid` commands that ratatui draws.

use ratatui::{buffer::Buffer, layout::Rect, style::{Color, Style}};
use weblo::render::{PxRect, RenderMode, snap_to_cells};

use crate::inline::{break_lines, grid_lines, Align};
use crate::layout::{Content, Laid};
use crate::text::Fonts;

#[derive(Clone, Debug)]
pub enum Cmd {
    /// A filled rectangle: `[x, y, w, h]` in window pixels, straight-alpha RGBA 0..1.
    Rect { rect: [f32; 4], color: [f32; 4] },
    /// Text whose image top-left is `(x, y)`, as `Overlay::label_with` expects.
    Text { x: f32, y: f32, text: String, px: f32, font: usize, color: [f32; 4] },
    /// A picture file (`src`, resolved with [`crate::res`]) stretched over `rect`, faded by `alpha`.
    Image { rect: [f32; 4], src: String, alpha: f32 },
    /// A rectangle with rounded corners: `ring` 0 fills it, otherwise it is an outline that wide.
    Rounded { rect: [f32; 4], color: [f32; 4], radius: f32, ring: f32 },
    /// A cell-based box (may stick out of the window; use [`draw_grid`] to clip it).
    Grid(GridBox),
}

#[derive(Clone, Debug)]
pub struct GridBox {
    /// Position and size in cells, relative to the window (can be negative when scrolled).
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// Border + padding in cells: `[top, right, bottom, left]`.
    pub inset: [i32; 4],
    pub lines: Vec<String>,
    pub fg: [f32; 4],
    pub bg: Option<[f32; 4]>,
}

fn rgb(c: [f32; 4]) -> Color {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::Rgb(b(c[0]), b(c[1]), b(c[2]))
}

/// Paints `laid` for a window of `window` pixels, scrolled down by `scroll` pixels.
/// Scrolling is rounded to whole cell rows so Grid and Overlay content stay aligned.
pub fn paint(laid: &Laid, fonts: &Fonts, cell: (f32, f32), scroll: f32, window: (f32, f32)) -> Vec<Cmd> {
    let rows_scrolled = (scroll / cell.1).round() as i32;
    let scroll = rows_scrolled as f32 * cell.1;
    let mut cmds = Vec::new();

    // Pixel snapping, like browsers: round both edges so neighbours stay flush.
    let rect = |cmds: &mut Vec<Cmd>, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]| {
        let (x0, y0, x1, y1) = (x.round(), y.round(), (x + w).round(), (y + h).round());
        if x1 <= x0 || y1 <= y0 || color[3] <= 0.0 {
            return;
        }
        if y1 < 0.0 || y0 > window.1 || x1 < 0.0 || x0 > window.0 {
            return;
        }
        cmds.push(Cmd::Rect { rect: [x0, y0, x1 - x0, y1 - y0], color });
    };

    laid.walk(&mut |v| {
        if v.alpha <= 0.0 || v.info.hidden {
            return;
        }
        let (info, l) = (v.info, v.layout);
        let fade = |c: [f32; 4]| [c[0], c[1], c[2], c[3] * v.alpha];
        let (x, y) = (v.x, v.y - if v.fixed { 0.0 } else { scroll });
        let (w, h) = (l.size.width, l.size.height);
        match info.mode {
            RenderMode::Overlay => {
                let radius = info
                    .radius
                    .map_or(0.0, |r| match r {
                        crate::css::Radius::Px(p) => p,
                        crate::css::Radius::Pct(p) => w.min(h) * p / 100.0,
                    })
                    .min(w.min(h) / 2.0);
                let rounded = |cmds: &mut Vec<Cmd>, color: [f32; 4], ring: f32| {
                    if color[3] > 0.0 && w >= 1.0 && h >= 1.0 && y < window.1 && y + h > 0.0 {
                        cmds.push(Cmd::Rounded { rect: [x.round(), y.round(), w.round(), h.round()], color, radius, ring });
                    }
                };
                if let (true, Some(bg)) = (info.paint_bg, info.bg) {
                    if radius > 0.0 {
                        rounded(&mut cmds, fade(bg), 0.0);
                    } else {
                        rect(&mut cmds, x, y, w, h, fade(bg));
                    }
                }
                let [t, r, b, lf] = info.borders;
                // One ring for a uniform border; mixed borders on a rounded box fall back to straight edges.
                let uniform = t.w > 0.0 && t.w == r.w && t.w == b.w && t.w == lf.w && t.color == r.color && t.color == b.color && t.color == lf.color;
                if radius > 0.0 && uniform {
                    rounded(&mut cmds, fade(t.color), t.w);
                } else {
                    rect(&mut cmds, x, y, w, t.w, fade(t.color));
                    rect(&mut cmds, x, y + h - b.w, w, b.w, fade(b.color));
                    rect(&mut cmds, x, y + t.w, lf.w, h - t.w - b.w, fade(lf.color));
                    rect(&mut cmds, x + w - r.w, y + t.w, r.w, h - t.w - b.w, fade(r.color));
                }

                if let Content::Image(src) = &info.content {
                    let (ix, iy) = (x + l.border.left + l.padding.left, y + l.border.top + l.padding.top);
                    let iw = w - l.border.left - l.border.right - l.padding.left - l.padding.right;
                    let ih = h - l.border.top - l.border.bottom - l.padding.top - l.padding.bottom;
                    if iw > 0.0 && ih > 0.0 && iy + ih >= 0.0 && iy <= window.1 {
                        cmds.push(Cmd::Image { rect: [ix.round(), iy.round(), iw.round(), ih.round()], src: src.clone(), alpha: v.alpha });
                    }
                }
                if let Content::Inline(inl) = &info.content {
                    let ox = x + l.border.left + l.padding.left;
                    let oy = y + l.border.top + l.padding.top;
                    let cw = w - l.border.left - l.border.right - l.padding.left - l.padding.right;
                    let broken = break_lines(inl, fonts, cw);
                    let ch = h - l.border.top - l.border.bottom - l.padding.top - l.padding.bottom;
                    let text_h = broken.lines.last().map_or(0.0, |ln| ln.y + ln.h);
                    let oy = if info.center_v && ch > text_h { oy + (ch - text_h) / 2.0 } else { oy };
                    for line in broken.lines {
                        let dx = match inl.align {
                            Align::Left => 0.0,
                            Align::Center => ((cw - line.w) / 2.0).max(0.0),
                            Align::Right => (cw - line.w).max(0.0),
                        };
                        if oy + line.y + line.h < 0.0 || oy + line.y > window.1 {
                            continue;
                        }
                        for seg in line.segs {
                            let run = &inl.runs[seg.run];
                            let asc = fonts.vmetrics(run.font, run.px).0;
                            cmds.push(Cmd::Text {
                                // Vexlo's text images start 1px in and put the baseline 1px + ascent down.
                                x: (ox + dx + seg.x - 1.0).round(),
                                y: (oy + line.y + line.base - asc - 1.0).round(),
                                text: seg.text,
                                px: run.px,
                                font: run.font,
                                color: fade(run.color),
                            });
                        }
                    }
                }
            }
            RenderMode::Grid => {
                let Content::Grid(g) = &info.content else { return };
                // Snap in document space, then shift by the (whole-row) scroll.
                let c = snap_to_cells(PxRect { x: v.x, y: v.y, w, h }, cell, info.snap);
                let cells = |px: f32, size: f32| ((px / size).round() as i32).max(0);
                let inset = [
                    cells(l.border.top + l.padding.top, cell.1),
                    cells(l.border.right + l.padding.right, cell.0),
                    cells(l.border.bottom + l.padding.bottom, cell.1),
                    cells(l.border.left + l.padding.left, cell.0),
                ];
                let cols = (c.w as i32 - inset[1] - inset[3]).max(1) as usize;
                cmds.push(Cmd::Grid(GridBox {
                    x: c.x as i32,
                    y: c.y as i32 - rows_scrolled,
                    w: c.w as i32,
                    h: c.h as i32,
                    inset,
                    lines: grid_lines(&g.text, g.preserve, cols),
                    fg: info.fg,
                    bg: if info.paint_bg { info.bg } else { None },
                }));
            }
        }
    });
    cmds
}

/// Draws a grid box into a ratatui buffer, clipped to `win` (the cells of the window).
pub fn draw_grid(buf: &mut Buffer, win: Rect, g: &GridBox) {
    let style = Style::default().fg(rgb(g.fg));
    let (wx0, wy0, wx1, wy1) = (win.x as i32, win.y as i32, win.right() as i32, win.bottom() as i32);

    if let Some(bg) = g.bg {
        let fill = Style::default().bg(rgb(bg));
        for y in g.y.max(wy0)..(g.y + g.h).min(wy1) {
            for x in g.x.max(wx0)..(g.x + g.w).min(wx1) {
                buf[(x as u16, y as u16)].set_style(fill);
            }
        }
    }
    let [it, ir, ib, il] = g.inset;
    let (ix, iy) = (g.x + il, g.y + it);
    let (iw, ih) = (g.w - il - ir, g.h - it - ib);
    for (i, line) in g.lines.iter().enumerate() {
        let y = iy + i as i32;
        if i as i32 >= ih || y < wy0 || y >= wy1 {
            continue;
        }
        let skip = (wx0 - ix).max(0) as usize;
        let x = ix.max(wx0);
        let room = (iw - (x - ix)).min(wx1 - x);
        if room <= 0 {
            continue;
        }
        let text: String = line.chars().skip(skip).collect();
        buf.set_stringn(x as u16, y as u16, text, room as usize, style);
    }
}
