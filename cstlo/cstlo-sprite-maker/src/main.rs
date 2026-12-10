use cstlo::art::SpriteArt;
use cstlo_sprite_maker::{command, editor::Editor, ui::App};
use ratatui::crossterm::{
    event::{self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind},
    execute,
};
use std::{io::IsTerminal, path::Path, process::ExitCode, time::{Duration, Instant}};

const USAGE: &str = "\
Sprite Maker: pixel art for Cstlo, stored in native .cspr files.

  cstlo-sprite-maker <file.cspr> [WxH]       open the editor (creates the file if it does not exist; WxH sets the size, default 16x16)
  cstlo-sprite-maker new <file.cspr> [WxH]   create a blank picture without opening the editor
  cstlo-sprite-maker info <file.cspr>        size, frames, tags and palette
  cstlo-sprite-maker process <in.cspr> <out.cspr> <command>...
                                             run commands in order, e.g.  process in.cspr out.cspr \"resize 32x32\" trim \"outline #000000\"
  cstlo-sprite-maker export <in.cspr> <out.png> [columns]
                                             all frames as a PNG sprite sheet (columns 0 = one row)
  cstlo-sprite-maker import <in.aseprite|in.png|in.chickxel> <out.cspr> [WxH]
                                             an Aseprite file (all frames, tags, layers flattened) or a PNG sprite sheet to
                                             .cspr; for a sheet WxH is the size of one frame

Commands for `process` (and the `:` prompt in the editor): flip-h flip-v rotate-cw rotate-ccw resize canvas trim
pad outline shift clear shade replace compact ms name tag untag. Press ? in the editor for details.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn load(path: &str) -> Result<SpriteArt, String> {
    SpriteArt::load(path).map_err(|e| e.to_string())
}

fn name_of(path: &str) -> String {
    Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or("sprite").to_string()
}

fn run(args: &[String]) -> Result<(), String> {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match a[..] {
        [] | ["-h" | "--help" | "help"] => {
            print!("{USAGE}");
            Ok(())
        }
        ["new", file, ..] => {
            let (w, h) = a.get(2).map_or(Ok((16, 16)), |s| command::parse_size(s))?;
            if Path::new(file).exists() {
                return Err(format!("{file} already exists"));
            }
            SpriteArt::new(name_of(file), w, h).save(file).map_err(|e| e.to_string())?;
            println!("created {file} ({w}x{h})");
            Ok(())
        }
        ["info", file] => {
            let art = load(file)?;
            println!("{}: {}x{}, {} frame(s), {} colour(s)", art.name, art.w, art.h, art.frames.len(), art.palette.len());
            for (i, f) in art.frames.iter().enumerate() {
                println!("  frame {i}: {} ms, {} opaque pixels", f.ms, f.px.iter().flatten().count());
            }
            for t in &art.tags {
                println!("  tag {}: frames {}..{}", t.name, t.first, t.last);
            }
            for (i, c) in art.palette.iter().enumerate() {
                println!("  colour {i}: {}", cstlo::art::hex(*c));
            }
            Ok(())
        }
        ["process", input, output, ref cmds @ ..] if !cmds.is_empty() => {
            let mut art = load(input)?;
            for c in cmds {
                let msg = command::apply(&mut art, c, None).map_err(|e| format!("{c}: {e}"))?;
                println!("{msg}");
            }
            art.save(output).map_err(|e| e.to_string())?;
            println!("wrote {output}");
            Ok(())
        }
        ["export", input, output, ..] => {
            let art = load(input)?;
            let cols = a.get(3).map_or(Ok(0), |s| s.parse::<usize>().map_err(|_| "columns must be a number".to_string()))?;
            std::fs::write(output, art.to_png(cols)).map_err(|e| e.to_string())?;
            println!("wrote {output} ({} frame(s) of {}x{})", art.frames.len(), art.w, art.h);
            Ok(())
        }
        ["import", input, output, ..] => {
            let cell = a.get(3).map(|s| command::parse_size(s)).transpose()?;
            let mut art = SpriteArt::from_path(Path::new(input), cell).map_err(|e| e.to_string())?;
            art.name = name_of(output);
            art.save(output).map_err(|e| e.to_string())?;
            println!("wrote {output}: {}x{}, {} frame(s), {} colour(s)", art.w, art.h, art.frames.len(), art.palette.len());
            Ok(())
        }
        [file, ..] if !file.starts_with('-') && a.len() <= 2 => edit(file, a.get(1).copied()),
        _ => Err(format!("I did not understand that.\n\n{USAGE}")),
    }
}

/// `art.aseprite` or `art.png` opened in the editor is imported and saved next to it as `art.cspr`.
fn edit_target(file: &str) -> Result<(String, Option<SpriteArt>), String> {
    let ext = Path::new(file).extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    if matches!(ext.as_str(), "aseprite" | "ase" | "png" | "chickxel") && Path::new(file).exists() {
        let art = SpriteArt::from_path(Path::new(file), None).map_err(|e| e.to_string())?;
        let out = Path::new(file).with_extension("cspr").to_string_lossy().into_owned();
        return Ok((out, Some(art)));
    }
    Ok((file.to_string(), None))
}

fn edit(file: &str, size: Option<&str>) -> Result<(), String> {
    if !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() {
        return Err(format!("the editor needs a terminal; to work on {file} from a script use `process`, `export` or `info`"));
    }
    let (file, imported) = edit_target(file)?;
    let file = file.as_str();
    let art = if let Some(art) = imported {
        art
    } else if Path::new(file).exists() {
        load(file)?
    } else {
        let (w, h) = size.map_or(Ok((16, 16)), command::parse_size)?;
        SpriteArt::new(name_of(file), w, h)
    };
    let mut ed = Editor::new(art, Some(file.into()));
    if !Path::new(file).exists() {
        ed.status = format!("New picture. s saves it to {file}. Press ? for keys.");
        if ed.art.frames.len() > 1 || ed.art.palette.len() != cstlo::art::default_palette().len() {
            ed.status = format!("Imported. s saves it as {file} (the original is not touched). Press ? for keys.");
        }
    }
    let mut app = App::new(ed);

    let mut term = ratatui::init();
    let _ = execute!(std::io::stdout(), EnableMouseCapture);
    let result = (|| -> std::io::Result<()> {
        let mut last = Instant::now();
        while !app.ed.quit {
            term.draw(|f| app.draw(f))?;
            if event::poll(Duration::from_millis(33))? {
                match event::read()? {
                    Event::Key(k) if k.kind != KeyEventKind::Release => app.key(k),
                    Event::Mouse(m) => app.mouse(m),
                    _ => {}
                }
            }
            let now = Instant::now();
            app.tick(now.duration_since(last).as_secs_f32());
            last = now;
        }
        Ok(())
    })();
    let _ = execute!(std::io::stdout(), DisableMouseCapture);
    ratatui::restore();
    result.map_err(|e| e.to_string())
}
