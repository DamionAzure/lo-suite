const HELP: &str = "PRISM - the true-3D fork of cstlo: a textured, lit, depth-buffered hall you can walk around

  cargo run -p cstlo-vexlo --bin cstlo-prism-vexlo --release

Keys:  W/S forward/back   A/D strafe   arrows or Q/E look   Space jump   Shift run   Esc quit
       F3 debug gizmos (collision boxes, lights)   O orbit camera around you (arrows/mouse turn, +/- zoom)

Options:
  --sprite F  stand your own sprite (.cspr, Aseprite, PNG sheet, Chickxel export) in the hall; repeat for more
  --model F   stand a 3D model (.glb, .gltf or .obj with its .mtl) in the hall; repeat for more
  --sample    stand the built-in animated tentacle (skeletal animation demo) in the hall
  --clip NAME play this animation clip on the model added just before (models start on their first clip)
  --height H  how tall models added after this are, in metres (default 2)
  --scene F   build the world from a scene file (see cstlo-prism/assets/courtyard.prs); saving the file reloads it
  --hills     walk over rolling hills with trees and rocks instead of the hall
  --overworld an endless world: walk past an edge and you arrive in the next numbered Overworld (back returns)
  --world W   a generated world: overworld, maze, dungeon or voxel (voxel: F digs, G builds, R changes block)
  --seed N    the world seed for --overworld and --world (default 2024)
  --ssaa      render at double size and average down (smoother edges, slower)
  -h, --help  this text";

fn main() {
    let mut app = cstlo_vexlo::prism::PrismApp::new();
    let mut height = 2.0f32;
    // a scene file replaces the hall, so it is loaded before the options that add things to it
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if let Some(i) = argv.iter().position(|a| a == "--scene") {
        let Some(f) = argv.get(i + 1) else {
            eprintln!("--scene expects a file\n\n{HELP}");
            std::process::exit(2);
        };
        match cstlo_vexlo::prism::PrismApp::from_scene_file(std::path::Path::new(f)) {
            Ok(a) => app = a,
            Err(e) => {
                eprintln!("could not load {f}: {e}");
                std::process::exit(1);
            }
        }
    }
    if std::env::args().any(|a| a == "--hills") {
        app = cstlo_vexlo::prism::PrismApp::hills();
    }
    let world = argv.iter().position(|a| a == "--world").map(|i| argv.get(i + 1).cloned().unwrap_or_default());
    let want_overworld = argv.iter().any(|a| a == "--overworld") || world.as_deref() == Some("overworld");
    if let Some(w) = &world {
        if !matches!(w.as_str(), "overworld" | "maze" | "dungeon" | "voxel") {
            eprintln!("--world expects overworld, maze, dungeon or voxel\n\n{HELP}");
            std::process::exit(2);
        }
    }
    if want_overworld || world.is_some() {
        let seed = match argv.iter().position(|a| a == "--seed") {
            Some(i) => match argv.get(i + 1).and_then(|v| v.parse::<u32>().ok()) {
                Some(v) => v,
                None => {
                    eprintln!("--seed expects a whole number\n\n{HELP}");
                    std::process::exit(2);
                }
            },
            None => 2024,
        };
        app = match world.as_deref() {
            Some("maze") => cstlo_vexlo::prism::PrismApp::maze(seed),
            Some("dungeon") => cstlo_vexlo::prism::PrismApp::dungeon(seed),
            Some("voxel") => cstlo_vexlo::prism::PrismApp::voxel(seed),
            _ => cstlo_vexlo::prism::PrismApp::overworld(seed),
        };
    }
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--height" => match args.next().and_then(|v| v.parse::<f32>().ok()).filter(|v| *v > 0.0) {
                Some(v) => height = v,
                None => {
                    eprintln!("--height expects a positive number\n\n{HELP}");
                    std::process::exit(2);
                }
            },
            "--model" => {
                let Some(f) = args.next() else {
                    eprintln!("--model expects a file\n\n{HELP}");
                    std::process::exit(2);
                };
                match app.add_model_file(std::path::Path::new(&f), height) {
                    Ok(warnings) => warnings.iter().for_each(|w| eprintln!("{f}: {w}")),
                    Err(e) => {
                        eprintln!("could not load {f}: {e}");
                        std::process::exit(1);
                    }
                }
            }
            "--sample" => app.add_sample_model(height * 1.5),
            "--clip" => {
                let Some(name) = args.next() else {
                    eprintln!("--clip expects a clip name\n\n{HELP}");
                    std::process::exit(2);
                };
                if !app.play_clip(&name) {
                    eprintln!("no model with a clip called {name} (put --clip after the --model or --sample it is for)");
                    std::process::exit(1);
                }
            }
            "--sprite" => {
                let Some(f) = args.next() else {
                    eprintln!("--sprite expects a file\n\n{HELP}");
                    std::process::exit(2);
                };
                if let Err(e) = app.add_sprite_file(std::path::Path::new(&f)) {
                    eprintln!("could not load {f}: {e}");
                    std::process::exit(1);
                }
            }
            "-h" | "--help" => {
                println!("{HELP}");
                return;
            }
            "--hills" | "--overworld" => {}
            "--seed" | "--world" => {
                args.next();
            }
            "--scene" => {
                args.next();
            }
            "--ssaa" => app.renderer.supersample = 2,
            other => {
                eprintln!("unknown option '{other}'\n\n{HELP}");
                std::process::exit(2);
            }
        }
    }
    vexlo::shell::run(cstlo_vexlo::prism::config(), app);
}
