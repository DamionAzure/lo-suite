const HELP: &str = "COMPANION - a small 3D pet that lives in a see-through window on top of your other windows

  cargo run -p cstlo-vexlo --bin cstlo-companion-vexlo --release
  cstlo-companion-vexlo --pets 3 --look cat,mint,bow

It wanders along the bottom of your screen, blinks, naps, and falls back down if you pick it up and drop it.
Click it for a word and a small menu (feed / play / sleep / bye) with its food, rest and joy; drag it to carry it. Esc quits. The tray icon has the same
things plus hide/show, a new kind / colour / accessory, start-at-login and 'quit all'.

It remembers its name, its look, how often you poked it and how many days you have spent together (in
pet-<name>.cfg in your config folder: ~/.config/lo-suite on Linux), and greets you accordingly.

Playing with it:
  stroke it      move the mouse back and forth over it, or turn the wheel on it
  throw it       drag it and let go while it is moving
  double click   it spins
  type to it     click it, type and press Enter: sit, jump, spin, dance, come, stay, go, sleep, wake, feed,
                 catch, chase, hide, good pet, how are you, help. Only what is typed into the pet's own window
                 is read, and none of it is kept.
  drop a file    it says what it sniffs (nothing is moved or deleted); a .glb or .gltf model, or a sprite
                 pet (folder or .json), becomes its new body
  play music     it dances while the music widget plays

Real commands: list them in commands.txt in the config folder (%APPDATA%\\lo-suite, or ~/.config/lo-suite),
one 'name = command' per line, and type the name to the pet. Add 'allow-open = yes' for 'open <website, folder,
document or app>'. Nothing else can be run.

AI (off unless you ask): --ai claude or --ai openai, with ANTHROPIC_API_KEY / OPENAI_API_KEY set, or an ai.txt
(service, model, key, url, key-env). What you type that it does not know is sent there; if it suggests one of your
commands it asks, and waits for you to type yes.

Looking after it is gentle: it gets hungry, sleepy or lonely, but nothing bad happens if you leave it. Games:
catch (click the ball to toss it), chase the pointer, and hide and seek (it peeks up from the bottom edge).
Several pets notice each other: they say hello, visit, play tag and nap side by side.

It listens to the widgets (see vexlo-widgets): while a focus session runs it keeps still and quiet and cheers every
ten minutes, it hops when a break starts or a timer rings, and says well done when a session is finished.

It watches only where your mouse pointer is and how long since you last used the keyboard or mouse: it looks
at the pointer, stays still while you type, dozes off when you leave and says welcome back. It never sees which
keys you press or which windows you use. Turn that off with --no-watch.

Options:
  --name NAME   what it is called and which memory it uses (default Mochi)
  --pets N      N pets (1 to 5), each in its own window and with its own name, look and memory
  --look KIND,COLOUR,ACCESSORY   e.g. cat,mint,bow. Kinds: blob cat bunny bear robot. Colours: peach grey snow
                cocoa mint lilac. Accessories: none bow hat scarf glasses. Any part may be left out: ,,hat
  --model FILE  wear a 3D model (.glb or .gltf, with its own animations); remembered. --model none takes it off
  --sprites P   wear a sprite pet made for another app: a Codex/petdex folder, or a WindowPet .json
  --ai SERVICE  claude or openai (see above)
  --scale S   size, 0.5 to 3 (default 1)
  --seed N    its mood (default 1)
  --still     stay where it is instead of wandering
  --sleepy-after M   it dozes off after M minutes without any keyboard or mouse input (default 5)
  --no-watch  do not look at the mouse pointer or input idleness at all
  --no-tray   no tray icon
  --no-memory do not read or write the memory file
  --cpu       draw without the graphics card (also: VEXLO_RENDER=cpu)
  --mute      no sound (a small pop when poked; also silent if there is no sound card)
  --autostart on|off|status   start it when you log in (writes/removes one small startup entry), then exit
  -h, --help  this text

See-through needs Windows, or a platform and GPU that can make see-through windows (the program says on stderr if
not, and then you get an opaque box). Where a program cannot move its own window (Wayland), the pet stays put. Not tested on a real desktop.";

const NAMES: [&str; 5] = ["Mochi", "Pip", "Bean", "Nori", "Tofu"];

fn die(msg: &str) -> ! {
    eprintln!("{msg}\n\n{HELP}");
    std::process::exit(2)
}

/// "cat,mint,bow" (parts may be empty) onto a base look.
fn parse_look(text: &str, base: cstlo_vexlo::pet_look::Look) -> Result<cstlo_vexlo::pet_look::Look, String> {
    use cstlo_vexlo::pet_look::*;
    let mut look = base;
    for (i, part) in text.split(',').enumerate() {
        if part.trim().is_empty() {
            continue;
        }
        let bad = |what: &str, ok: String| format!("'{part}' is not a {what} (try {ok})");
        match i {
            0 => look.species = Species::parse(part).ok_or_else(|| bad("kind", Species::ALL.iter().map(|s| s.name()).collect::<Vec<_>>().join(" ")))?,
            1 => look.colour = Colour::parse(part).ok_or_else(|| bad("colour", Colour::ALL.iter().map(|s| s.name()).collect::<Vec<_>>().join(" ")))?,
            2 => look.accessory = Accessory::parse(part).ok_or_else(|| bad("accessory", Accessory::ALL.iter().map(|s| s.name()).collect::<Vec<_>>().join(" ")))?,
            _ => return Err("a look has at most three parts: kind,colour,accessory".into()),
        }
    }
    Ok(look)
}

fn main() {
    let (mut scale, mut seed, mut wander, mut sleepy, mut watch, mut tray) = (1.0f32, 1u32, true, 5.0f32, true, true);
    let (mut name, mut pets, mut index, mut look_text, mut memory) = (None::<String>, 1usize, 0usize, None::<String>, true);
    let mut autostart_cmd: Option<String> = None;
    let mut model: Option<String> = None;
    let mut ai_flag: Option<cstlo_vexlo::ai::Service> = None;
    let mut mute = false;
    let mut cpu = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut num = |what: &str| -> f64 { args.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| die(&format!("{what} expects a number"))) };
        match a.as_str() {
            "--scale" => scale = num("--scale") as f32,
            "--seed" => seed = num("--seed") as u32,
            "--still" => wander = false,
            "--sleepy-after" => sleepy = num("--sleepy-after") as f32,
            "--no-watch" => watch = false,
            "--no-tray" => tray = false,
            "--no-memory" => memory = false,
            "--mute" => mute = true,
            "--cpu" => cpu = true,
            "--pets" => pets = (num("--pets") as usize).clamp(1, 5),
            "--pet-index" => index = (num("--pet-index") as usize).min(4),
            "--name" => name = Some(args.next().unwrap_or_else(|| die("--name expects a name"))),
            "--model" | "--sprites" => model = Some(args.next().unwrap_or_else(|| die("--model expects a file or folder, or none"))),
            "--ai" => ai_flag = Some(args.next().as_deref().and_then(cstlo_vexlo::ai::Service::parse).unwrap_or_else(|| die("--ai expects claude or openai"))),
            "--look" => look_text = Some(args.next().unwrap_or_else(|| die("--look expects kind,colour,accessory"))),
            "--autostart" => autostart_cmd = Some(args.next().unwrap_or_else(|| die("--autostart expects on, off or status"))),
            "-h" | "--help" => {
                println!("{HELP}");
                return;
            }
            other => die(&format!("unknown option '{other}'")),
        }
    }
    // the options a login start (or another pet) should run: all of them except the ones that name one pet or one job
    let kept: Vec<String> = {
        let mut out = vec![];
        let mut it = std::env::args().skip(1);
        while let Some(a) = it.next() {
            match a.as_str() {
                "--autostart" | "--pet-index" | "--name" => {
                    it.next();
                }
                // a login start runs from somewhere else: keep the whole path
                "--model" | "--sprites" => {
                    if let Some(file) = it.next() {
                        let whole = if file == "none" { file } else { std::path::absolute(&file).map_or(file.clone(), |p| p.display().to_string()) };
                        out.extend([a, whole]);
                    }
                }
                _ => out.push(a),
            }
        }
        out
    };
    if let Some(cmd) = autostart_cmd {
        use vexlo::autostart::*;
        let refs: Vec<&str> = kept.iter().map(String::as_str).collect();
        let entry = Entry::current_exe("cstlo-companion", &refs).expect("find this program");
        let result = match cmd.as_str() {
            "on" => enable(&entry).map(|w| format!("will start at login ({w})")),
            "off" => disable(&entry.name).map(|_| "will not start at login".to_string()),
            "status" => Ok(if is_enabled(&entry.name) { "starts at login".into() } else { "does not start at login".into() }),
            _ => die("--autostart expects on, off or status"),
        };
        match result {
            Ok(m) => println!("{m}"),
            Err(e) => {
                eprintln!("autostart failed: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    // several pets: this process is the first; start the others as copies of this program
    if pets > 1 && index == 0 {
        let exe = std::env::current_exe().expect("find this program");
        let child_args: Vec<String> = {
            let mut out = vec![];
            let mut it = kept.iter();
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--pets" | "--look" | "--model" | "--sprites" => {
                        it.next();
                    }
                    _ => out.push(a.clone()),
                }
            }
            out
        };
        for i in 1..pets {
            let r = std::process::Command::new(&exe).args(&child_args).args(["--pet-index", &i.to_string(), "--name", NAMES[i]]).spawn();
            if let Err(e) = r {
                eprintln!("could not start pet {}: {e}", i + 1);
            }
        }
    }

    // a bad --look is reported before anything is read or written
    if let Some(text) = &look_text {
        if let Err(e) = parse_look(text, cstlo_vexlo::pet_look::Look::default()) {
            die(&e);
        }
    }
    use cstlo_vexlo::{companion::CompanionApp, pet_memory::slug};
    use vexlo::settings::Settings;
    let name = name.unwrap_or_else(|| NAMES[index].to_string());
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let settings = if memory { Settings::open(&format!("pet-{}", slug(&name))) } else { Settings::in_memory() };
    let mut app = CompanionApp::new(seed.wrapping_add(index as u32 * 7919), scale, wander)
        .sleepy_after_minutes(sleepy)
        .with_desktop(watch, tray)
        .with_identity(&name, index, settings, if memory { vexlo::bus::default_dir() } else { None }, now)
        .with_system_watch();
    // AI is off unless ai.txt or --ai turns it on; a mistake there is said and the pet starts without it
    let config_dir = vexlo::settings::config_dir();
    let ai = match cstlo_vexlo::ai::Config::load(config_dir.as_deref(), ai_flag) {
        Ok(found) => found.map(cstlo_vexlo::ai::Ai::new),
        Err(e) => {
            eprintln!("{e}");
            None
        }
    };
    if let Some(ai) = &ai {
        println!("AI is on ({}): what you type to the pet that it does not know goes to {}", ai.cfg.model, ai.cfg.url);
    }
    app = app.with_commands(config_dir, ai);
    if let Some(text) = look_text {
        // only the first pet takes --look; the others keep their own varied looks
        if index == 0 {
            match parse_look(&text, app.pet.look) {
                Ok(l) => app.set_look_quietly(l),
                Err(e) => die(&e),
            }
        }
    }
    // only the first pet takes --model; a model that will not load is reported and the pet starts without it
    if let Some(file) = model.filter(|_| index == 0) {
        if file == "none" {
            app.take_off();
        } else if let Err(e) = app.wear(&std::path::absolute(&file).unwrap_or_else(|_| file.into())) {
            eprintln!("could not wear that model: {e}");
        }
    }
    let (_keep, music) = cstlo_vexlo::music::open_sfx(mute);
    app.music = music;
    app.login_args = Some(kept);
    let render = if cpu { vexlo::shell::Render::Cpu } else { vexlo::shell::Render::from_env() };
    vexlo::shell::run_with(cstlo_vexlo::companion::config(), app, render);
}
