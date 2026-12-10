const HELP: &str = "COMPANION - a small 3D pet that lives in a see-through window on top of your other windows

  cargo run -p cstlo-vexlo --bin cstlo-companion-vexlo --release

It wanders along the bottom of your screen, blinks, naps, and falls back down if you pick it up and drop it.
Click it for a word and a small menu (sleep / bye); drag it to carry it. Esc quits. The tray icon has the same
things plus hide/show and start-at-login.

It watches only where your mouse pointer is and how long since you last used the keyboard or mouse: it looks
at the pointer, stays still while you type, dozes off when you leave and says welcome back. It never sees which
keys you press or which windows you use. Turn that off with --no-watch.

Options:
  --scale S   size, 0.5 to 3 (default 1)
  --seed N    its mood (default 1)
  --still     stay where it is instead of wandering
  --sleepy-after M   it dozes off after M minutes without any keyboard or mouse input (default 5)
  --no-watch  do not look at the mouse pointer or input idleness at all
  --no-tray   no tray icon
  --autostart on|off|status   start it when you log in (writes/removes one small startup entry), then exit
  -h, --help  this text

Needs a platform and GPU that can make see-through windows (the program says on stderr if not, and then you get an
opaque box). Where a program cannot move its own window (Wayland), the pet stays put. Not tested on a real desktop.";

fn main() {
    let (mut scale, mut seed, mut wander, mut sleepy, mut watch, mut tray) = (1.0f32, 1u32, true, 5.0f32, true, true);
    let mut autostart_cmd: Option<String> = None;
    let mut kept: Vec<String> = vec![];
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut num = |what: &str| -> f64 {
            match args.next().and_then(|v| v.parse().ok()) {
                Some(v) => v,
                None => {
                    eprintln!("{what} expects a number\n\n{HELP}");
                    std::process::exit(2);
                }
            }
        };
        match a.as_str() {
            "--scale" => scale = num("--scale") as f32,
            "--seed" => seed = num("--seed") as u32,
            "--still" => wander = false,
            "--sleepy-after" => sleepy = num("--sleepy-after") as f32,
            "--no-watch" => watch = false,
            "--no-tray" => tray = false,
            "--autostart" => {
                autostart_cmd = args.next();
            }
            "-h" | "--help" => {
                println!("{HELP}");
                return;
            }
            other => {
                eprintln!("unknown option '{other}'\n\n{HELP}");
                std::process::exit(2);
            }
        }
    }
    // what a login start should run: the same options, minus the --autostart request itself
    let mut all = std::env::args().skip(1).peekable();
    while let Some(a) = all.next() {
        if a == "--autostart" {
            all.next();
        } else {
            kept.push(a);
        }
    }
    if let Some(cmd) = autostart_cmd {
        use vexlo::autostart::*;
        let refs: Vec<&str> = kept.iter().map(String::as_str).collect();
        let entry = Entry::current_exe("cstlo-companion", &refs).expect("find this program");
        let result = match cmd.as_str() {
            "on" => enable(&entry).map(|w| format!("will start at login ({w})")),
            "off" => disable(&entry.name).map(|_| "will not start at login".to_string()),
            "status" => Ok(if is_enabled(&entry.name) { "starts at login".into() } else { "does not start at login".into() }),
            _ => {
                eprintln!("--autostart expects on, off or status\n\n{HELP}");
                std::process::exit(2);
            }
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
    let mut app = cstlo_vexlo::companion::CompanionApp::new(seed, scale, wander).sleepy_after_minutes(sleepy).with_desktop(watch, tray);
    app.login_args = Some(kept);
    vexlo::shell::run(cstlo_vexlo::companion::config(), app);
    #[cfg(any())]
    vexlo::shell::run(cstlo_vexlo::companion::config(), cstlo_vexlo::companion::CompanionApp::new(seed, scale, wander));
}
