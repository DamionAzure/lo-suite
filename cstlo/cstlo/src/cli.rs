//! `cstlo::run(world)`: the one call your `main.rs` makes.
//!
//! Without arguments it starts the interactive terminal game. For screenshots and debugging:
//!
//! ```text
//! my-game --snapshot out.ppm [--size 320x200] [--pos 3.5,3.5] [--angle 0] [--minimap]
//! my-game --fps 144 --aa x4 --adaptive      # performance and quality, see below
//! ```

use crate::game::Game;
use crate::math::Vec2;
use crate::quality::{Aa, AaEdges};
use crate::render::Framebuffer;
use crate::terminal;
use crate::world::World;
use std::io;

const HELP: &str = "\
Controls: W/S move · A/D strafe · Left/Right or Q/E turn · J jump · Space fire · F/Enter use door · M minimap · Esc quit

Options:
  --snapshot FILE   render one frame to a PPM image and exit
  --size WxH        snapshot size in pixels (default 320x200)
  --pos X,Y         snapshot camera position in tiles (default: level spawn)
  --angle DEG       snapshot camera angle, 0 = east, 90 = south
  --minimap         force the minimap on in the snapshot
  --fps N           frame rate to aim for, 5-360 (physics is fixed-step, so the game plays the same at any rate)
  --adaptive        hold --fps: drop anti-aliasing / 3D resolution when frames run long, restore when there is room
  --aa off|x4|x16|x64|x256  anti-aliasing: x4 draws every pixel four times (2x2 supersampling) and averages them;
                    x16 = 4x4, x64 = 8x8, x256 = 16x16 samples (each is that many times the work)
  --aa-edges MODE   what the extra anti-aliasing samples are spent on: `geometry` (polygon edges only: fast, keeps
                    blocky texels crisp) or `contrast` (any visible edge, texture included: the default)
  --uniform-aa      supersample every pixel instead of only the edges (slow; for comparing)
  --no-lod          turn off mipmapped textures
  --no-cull         draw things that cannot be seen too (for comparing)
  --draw-distance N never draw anything further than N tiles
  --threads N       render threads (default: one per core, up to 8)
  -h, --help        this text";

pub fn run(world: World) -> crate::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{}\n\n{HELP}", world.title);
        return Ok(());
    }

    let mut game = Game::new(world)?;

    let mut snapshot: Option<String> = None;
    let (mut size, mut pos, mut angle, mut minimap) = ((320usize, 200usize), None, None, false);
    let mut quality = game.quality();
    let (mut fps, mut adaptive) = (None, None);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--snapshot" => snapshot = Some(value(&mut it, arg)?),
            "--size" => {
                let v = value(&mut it, arg)?;
                let (w, h) = v.split_once('x').ok_or_else(|| bad("--size expects WxH, e.g. 320x200"))?;
                size = (parse(w)?, parse(h)?);
            }
            "--pos" => {
                let v = value(&mut it, arg)?;
                let (x, y) = v.split_once(',').ok_or_else(|| bad("--pos expects X,Y, e.g. 3.5,3.5"))?;
                pos = Some(Vec2::new(parse(x)?, parse(y)?));
            }
            "--angle" => angle = Some(parse::<f64>(&value(&mut it, arg)?)?),
            "--minimap" => minimap = true,
            "--fps" => fps = Some(parse::<u32>(&value(&mut it, arg)?)?),
            "--adaptive" => adaptive = Some(true),
            "--aa" => {
                let v = value(&mut it, arg)?;
                quality.aa = Aa::parse(&v).ok_or_else(|| bad("--aa expects off, x4, x16, x64 or x256"))?;
            }
            "--aa-edges" => {
                let v = value(&mut it, arg)?;
                quality.aa_edges = AaEdges::parse(&v).ok_or_else(|| bad("--aa-edges expects geometry or contrast"))?;
            }
            "--uniform-aa" => quality.adaptive_aa = false,
            "--no-lod" => quality.lod = false,
            "--no-cull" => quality.cull = false,
            "--draw-distance" => quality = quality.draw_distance(parse(&value(&mut it, arg)?)?),
            "--threads" => quality.threads = parse(&value(&mut it, arg)?)?,
            other => return Err(bad(&format!("unknown option '{other}' (try --help)"))),
        }
    }

    if let Some(f) = fps {
        game.set_fps(f);
    }
    game.set_quality(quality);
    if let Some(on) = adaptive {
        game.set_adaptive(on);
    }

    match snapshot {
        Some(path) => {
            let start = pos.unwrap_or(game.level().spawn_pos());
            let facing = angle.unwrap_or(game.level().spawn_facing().radians().to_degrees());
            game.set_view(start, facing);
            if minimap {
                game.set_minimap(true);
            }
            let mut fb = Framebuffer::new(size.0, size.1);
            game.render(&mut fb);
            fb.write_ppm(&path)?;
            println!("wrote {path} ({}x{})", size.0, size.1);
            Ok(())
        }
        None => terminal::run(&mut game),
    }
}

fn value<'a>(it: &mut impl Iterator<Item = &'a String>, flag: &str) -> io::Result<String> {
    it.next().cloned().ok_or_else(|| bad(&format!("{flag} needs a value")))
}

fn parse<T: std::str::FromStr>(s: &str) -> io::Result<T> {
    s.trim().parse().map_err(|_| bad(&format!("couldn't read '{s}' as a number")))
}

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg.to_string())
}
