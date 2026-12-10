//! `weblo-view [page.html] [--js] [--res DIR] [--save-dir DIR | --no-save] [--dump [WIDTH]]`   (`--js` runs the page's scripts: jQuery, ...)
//! With `--js` the page's `localStorage` (game saves) is kept per page in DIR, by default the user's data folder `weblo`; `--no-save` turns that off.
//! `--res DIR` is the folder `<img src="res/img/a.png">` paths are relative to (default: the page's own folder).
//!
//! Opens an HTML file in a Vexlo window. With `--dump` it prints the laid-out boxes instead
//! (no window, no GPU needed), which is handy for checking layout.

use weblo_view::{FONT_PX, WebView, config_for, inline::{break_lines, grid_lines}, layout::{Content, layout}};

const DEMO: &str = include_str!("../pages/demo.html");

fn main() {
    let mut path = None;
    let mut dump: Option<f32> = None;
    let mut js = false;
    let mut res: Option<String> = None;
    let mut save_dir: Option<std::path::PathBuf> = None;
    let mut no_save = false;
    let mut args = std::env::args().skip(1).peekable();
    while let Some(a) = args.next() {
        if a == "--js" {
            js = true;
        } else if a == "--no-save" {
            no_save = true;
        } else if a == "--save-dir" {
            save_dir = args.next().map(Into::into);
        } else if a == "--res" {
            res = args.next();
        } else if a == "--dump" {
            dump = Some(args.next_if(|n| n.parse::<f32>().is_ok()).and_then(|n| n.parse().ok()).unwrap_or(800.0));
        } else {
            path = Some(a);
        }
    }
    // Pictures: --res, else $WEBLO_RES, else the page's folder.
    let dir = res.or_else(|| std::env::var("WEBLO_RES").ok()).or_else(|| path.as_ref().map(|p| std::path::Path::new(p).parent().map_or(".".into(), |d| d.to_string_lossy().into_owned())));
    if let Some(d) = dir {
        weblo_view::res::set_dir(if d.is_empty() { ".".to_string() } else { d });
    }
    let html = match &path {
        Some(p) => std::fs::read_to_string(p).unwrap_or_else(|e| panic!("cannot read {p}: {e}")),
        None => DEMO.to_string(),
    };

    if let Some(width) = dump {
        let cfg = config_for(&html);
        let cell = cfg.cell_size();
        let fonts = weblo_view::default_fonts();
        let laid = layout(&html, (width, 600.0), cell, &fonts);
        println!("viewport {width}px, cell {}x{}px (font {FONT_PX}px), document height {}px", cell.0, cell.1, laid.height);
        println!("canvas bg {:?}  fg {:?}  title {:?}\n", laid.canvas.bg, laid.canvas.fg, laid.canvas.title);
        laid.walk(&mut |v| {
            println!("{:<28} {:?}  x={:<4} y={:<5} w={:<5} h={}", v.info.label, v.info.mode, v.x, v.y, v.layout.size.width, v.layout.size.height);
            let l = v.layout;
            let cw = l.size.width - l.border.left - l.border.right - l.padding.left - l.padding.right;
            match &v.info.content {
                Content::Inline(inl) => {
                    for line in break_lines(inl, &fonts, cw).lines {
                        let t: Vec<&str> = line.segs.iter().map(|s| s.text.as_str()).collect();
                        println!("    | {:?}  (line h={:.1})", t.join(" "), line.h);
                    }
                }
                Content::Grid(g) => {
                    for t in grid_lines(&g.text, g.preserve, (cw / cell.0) as usize) {
                        println!("    # {t}");
                    }
                }
                Content::Image(src) => println!("{}  [image {src}]", ""),
                Content::Boxes => {}
            }
        });
        return;
    }

    if js {
        let mut view = if no_save {
            WebView::interactive(html)
        } else {
            // one area per page: its file stem plus a hash of its full path, so two `index.html`s differ
            let full = path.as_ref().and_then(|p| std::path::Path::new(p).canonicalize().ok());
            let stem = full.as_ref().and_then(|p| p.file_stem()).map_or("demo".into(), |s| s.to_string_lossy().into_owned());
            let name = match &full {
                Some(p) => format!("{stem}-{:08x}", fnv(p.to_string_lossy().as_bytes())),
                None => stem,
            };
            let dir = save_dir.unwrap_or_else(|| stolo::Stolo::default_dir("weblo"));
            eprintln!("saves: {}", dir.join(format!("{name}.stolo")).display());
            WebView::interactive_with(html, stolo::Stolo::open(dir).area(&name))
        }
        .expect("scripts");
        if let Some(p) = &path {
            view = view.with_path(p);
        }
        let cfg = view.config();
        vexlo::shell::run(cfg, view);
    } else {
        let cfg = config_for(&html);
        let mut view = WebView::new(html);
        if let Some(p) = &path {
            view = view.with_path(p);
        }
        vexlo::shell::run(cfg, view);
    }
}

/// A small stable hash (FNV-1a) for naming a page's save file.
fn fnv(b: &[u8]) -> u32 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &x in b {
        h = (h ^ x as u64).wrapping_mul(0x100000001b3);
    }
    h as u32
}
