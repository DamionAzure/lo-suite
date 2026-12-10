//! Command-line flags for the Vexlo builds of the first-person games (`cstlo-vexlo`, `cstlo-tps-vexlo`,
//! `cstlo-ring-vexlo`), the same quality flags the engine's own CLI has:
//!
//! ```text
//! cargo run -p cstlo-vexlo --bin cstlo-ring-vexlo --release -- --aa x64
//! cargo run -p cstlo-vexlo --bin cstlo-ring-vexlo --release -- --aa x16 --fps 60 --adaptive
//! ```

use crate::{CstloApp, config};
use cstlo::{
    game::Game,
    quality::{Aa, AaEdges},
    world::World,
};

pub const HELP: &str = "Quality options:
  --aa off|x4|x16|x64|x256  anti-aliasing (supersampling): x4 = 2x2, x16 = 4x4, x64 = 8x8, x256 = 16x16 samples
                            per pixel; each step costs that many times the work
  --aa-edges MODE   what the extra samples are spent on: `geometry` (polygon edges only: much faster, keeps
                    blocky texels crisp) or `contrast` (any visible edge, texture too; the default)
  --uniform-aa      supersample every pixel, not just edges (slow; for comparing)
  --fps N           target frames per second (what --adaptive tries to hold)
  --adaptive        drop anti-aliasing / resolution automatically when frames run long
  --no-lod          turn off mipmapped textures
  --no-cull         draw things that cannot be seen too (for comparing)
  --draw-distance N never draw anything further than N tiles
  --threads N       render threads (default: one per core, up to 8)
  -h, --help        this text";

/// What the command line asked for. Nothing is applied until every flag has been read, so a typo
/// never leaves the game half-configured.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    pub help: bool,
    pub aa: Option<Aa>,
    pub aa_edges: Option<AaEdges>,
    pub uniform_aa: bool,
    pub fps: Option<u32>,
    pub adaptive: bool,
    pub no_lod: bool,
    pub no_cull: bool,
    pub draw_distance: Option<f64>,
    pub threads: Option<usize>,
}

fn number<T: std::str::FromStr>(flag: &str, v: Option<&String>) -> Result<T, String> {
    let v = v.ok_or_else(|| format!("{flag} needs a value"))?;
    v.trim()
        .parse()
        .map_err(|_| format!("{flag}: couldn't read '{v}' as a number"))
}

pub fn parse(args: &[String]) -> Result<Options, String> {
    let mut o = Options::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-h" | "--help" => o.help = true,
            "--aa" => {
                let v = it
                    .next()
                    .ok_or("--aa needs a value (off, x4, x16, x64 or x256)")?;
                o.aa =
                    Some(Aa::parse(v).ok_or_else(|| {
                        format!("--aa expects off, x4, x16, x64 or x256, not '{v}'")
                    })?);
            }
            "--aa-edges" => {
                let v = it
                    .next()
                    .ok_or("--aa-edges needs a value (geometry or contrast)")?;
                o.aa_edges = Some(AaEdges::parse(v).ok_or_else(|| {
                    format!("--aa-edges expects geometry or contrast, not '{v}'")
                })?);
            }
            "--uniform-aa" => o.uniform_aa = true,
            "--fps" => {
                let n: u32 = number("--fps", it.next())?;
                if n == 0 {
                    return Err("--fps must be at least 1".into());
                }
                o.fps = Some(n);
            }
            "--adaptive" => o.adaptive = true,
            "--no-lod" => o.no_lod = true,
            "--no-cull" => o.no_cull = true,
            "--draw-distance" => {
                let d: f64 = number("--draw-distance", it.next())?;
                if !(d > 0.0) {
                    return Err("--draw-distance must be more than 0".into());
                }
                o.draw_distance = Some(d);
            }
            "--threads" => o.threads = Some(number("--threads", it.next())?),
            other => return Err(format!("unknown option '{other}' (try --help)")),
        }
    }
    Ok(o)
}

impl Options {
    pub fn apply(&self, game: &mut Game) {
        let mut q = game.quality();
        if let Some(aa) = self.aa {
            q.aa = aa;
        }
        if let Some(e) = self.aa_edges {
            q.aa_edges = e;
        }
        if self.uniform_aa {
            q.adaptive_aa = false;
        }
        if self.no_lod {
            q.lod = false;
        }
        if self.no_cull {
            q.cull = false;
        }
        if let Some(d) = self.draw_distance {
            q = q.draw_distance(d);
        }
        if let Some(t) = self.threads {
            q.threads = t;
        }
        if let Some(f) = self.fps {
            game.set_fps(f);
        }
        game.set_quality(q);
        if self.adaptive {
            game.set_adaptive(true);
        }
    }
}

fn fail(msg: &str, code: i32) -> ! {
    eprintln!("{msg}");
    std::process::exit(code);
}

/// Start a first-person game in a Vexlo window, honouring the command-line flags. A bad flag prints a
/// message to stderr and exits with status 2; `--help` prints the options and exits without opening a window.
pub fn launch(world: World) {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opts = parse(&args).unwrap_or_else(|e| fail(&format!("{e}\n\n{HELP}"), 2));
    if opts.help {
        println!("{}\n\n{HELP}", world.title);
        return;
    }
    let mut app =
        CstloApp::new(world).unwrap_or_else(|e| fail(&format!("could not start the game: {e}"), 1));
    opts.apply(&mut app.game);
    vexlo::shell::run(config(), app);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn every_aa_level_parses() {
        for (flag, aa) in [
            ("off", Aa::Off),
            ("x4", Aa::X4),
            ("x16", Aa::X16),
            ("x64", Aa::X64),
            ("x256", Aa::X256),
            ("X64", Aa::X64),
            ("8x8", Aa::X64),
        ] {
            assert_eq!(
                parse(&a(&format!("--aa {flag}"))).unwrap().aa,
                Some(aa),
                "{flag}"
            );
        }
        assert_eq!(parse(&a("")).unwrap(), Options::default());
    }

    #[test]
    fn several_flags_together() {
        let o = parse(&a("--aa x16 --aa-edges geometry --uniform-aa --fps 60 --adaptive --no-lod --no-cull --draw-distance 40.5 --threads 4")).unwrap();
        assert_eq!(
            o,
            Options {
                help: false,
                aa: Some(Aa::X16),
                aa_edges: Some(AaEdges::Geometry),
                uniform_aa: true,
                fps: Some(60),
                adaptive: true,
                no_lod: true,
                no_cull: true,
                draw_distance: Some(40.5),
                threads: Some(4)
            }
        );
        assert!(parse(&a("-h")).unwrap().help && parse(&a("--help")).unwrap().help);
    }

    #[test]
    fn bad_input_gets_a_clear_message() {
        for (bad, needle) in [
            ("--aa", "needs a value"),
            ("--aa x3", "expects off, x4"),
            ("--aa-edges", "needs a value"),
            ("--aa-edges fast", "expects geometry or contrast"),
            ("--fps", "needs a value"),
            ("--fps fast", "couldn't read"),
            ("--fps 0", "at least 1"),
            ("--draw-distance -2", "more than 0"),
            ("--draw-distance NaN", "more than 0"),
            ("--threads many", "couldn't read"),
            ("--bogus", "unknown option"),
            ("x64", "unknown option"),
        ] {
            let e = parse(&a(bad)).unwrap_err();
            assert!(e.contains(needle), "{bad:?} -> {e}");
        }
    }

    #[test]
    fn the_flags_reach_the_game_in_all_three_worlds() {
        for world in [
            cstlo_ring::world::world(),
            cstlo_fps::world::world(),
            cstlo_tps::world::world(),
        ] {
            let mut app = CstloApp::new(world).unwrap();
            let before = app.game.quality();
            parse(&a("--aa x64 --aa-edges geometry --uniform-aa --no-lod --no-cull --threads 2 --draw-distance 33")).unwrap().apply(&mut app.game);
            let q = app.game.quality();
            assert_eq!(
                (q.aa, q.lod, q.cull, q.threads, q.aa_edges, q.adaptive_aa),
                (Aa::X64, false, false, 2, AaEdges::Geometry, false)
            );
            assert_ne!(q.aa, before.aa);
        }
    }

    #[test]
    fn higher_levels_really_render_and_differ_from_off() {
        let mut app = CstloApp::new(cstlo_ring::world::world()).unwrap();
        let shot = |app: &mut CstloApp, aa: Aa, w: usize, h: usize| {
            let mut q = app.game.quality();
            q.aa = aa;
            app.game.set_quality(q);
            let mut fb = cstlo::render::Framebuffer::new(w, h);
            app.game.render(&mut fb);
            (0..h)
                .flat_map(|y| (0..w).map(move |x| (x, y)))
                .map(|(x, y)| fb.get(x, y))
                .map(|c| (c.0, c.1, c.2))
                .collect::<Vec<_>>()
        };
        let off = shot(&mut app, Aa::Off, 96, 54);
        for aa in [Aa::X4, Aa::X16, Aa::X64] {
            let img = shot(&mut app, aa, 96, 54);
            assert_eq!(img.len(), off.len());
            assert!(
                img.iter().zip(&off).filter(|(a, b)| a != b).count() > 50,
                "{aa:?} should smooth edges"
            );
        }
        shot(&mut app, Aa::X256, 32, 18); // the heaviest level runs (tiny frame so the test stays quick)
    }
}
