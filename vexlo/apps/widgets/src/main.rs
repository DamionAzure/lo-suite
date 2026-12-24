const HELP: &str = "WIDGETS - small see-through desktop widgets that float above your other windows

  cargo run -p widgets-vexlo --bin vexlo-widgets --release -- clock
  vexlo-widgets clock | timer | meters | music | all   [options]

  clock    the time, date and month calendar (click it), an alarm and a second time zone
  timer    a pomodoro cycle and a countdown with a daily tally; tells the companion pets about sessions
  meters   CPU and each core, memory, disk, network, battery, load and uptime (Linux only for now)
  music    now playing: the built-in focus, break, explore and battle tracks; can follow the timer
  all      all four, each in its own window (starts them and returns)

Drag a widget to move it (it opens where you left it); the small x closes it. There is a tray icon with hide/show,
the widget's own choices, start-at-login and 'quit all'.

Options:
  --scale S   size, 0.5 to 3 (default 1)
  --no-tray   no tray icon
  --mute      no sound (alarm, chimes and music)
  --cpu       draw without the graphics card (also: VEXLO_RENDER=cpu)
  --autostart on|off|status   start it when you log in (writes/removes one small startup entry), then exit
  -h, --help  this text

Needs a platform and GPU that can make see-through windows (the program says on stderr if not, and then you get an
opaque box). Where a program cannot move its own window (Wayland), widgets cannot be dragged. Not tested on a real
desktop.";

fn die(msg: &str) -> ! {
    eprintln!("{msg}\n\n{HELP}");
    std::process::exit(2)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut which, mut scale, mut tray, mut mute) = (None::<String>, 1.0f32, true, false);
    let mut autostart_cmd = None;
    let mut cpu = false;
    let mut kept: Vec<String> = vec![];
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => {
                println!("{HELP}");
                return;
            }
            "--scale" => {
                scale = args.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| die("--scale expects a number"));
                kept.extend(["--scale".into(), scale.to_string()]);
            }
            "--no-tray" => {
                tray = false;
                kept.push(a);
            }
            "--cpu" => {
                cpu = true;
                kept.push(a);
            }
            "--mute" => {
                mute = true;
                kept.push(a);
            }
            "--autostart" => autostart_cmd = Some(args.next().unwrap_or_else(|| die("--autostart expects on, off or status"))),
            "clock" | "timer" | "meters" | "music" | "all" if which.is_none() => which = Some(a),
            other => die(&format!("unknown option '{other}'")),
        }
    }
    let Some(which) = which else { die("say which widget: clock, timer, meters, music or all") };

    if let Some(cmd) = autostart_cmd {
        use vexlo::autostart::*;
        let mut run_args = vec![which.clone()];
        run_args.extend(kept.iter().cloned());
        let refs: Vec<&str> = run_args.iter().map(String::as_str).collect();
        let entry = Entry::current_exe(&format!("lo-widgets-{which}"), &refs).expect("find this program");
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

    if which == "all" {
        let exe = std::env::current_exe().expect("find this program");
        for w in ["clock", "timer", "meters", "music"] {
            match std::process::Command::new(&exe).arg(w).args(&kept).spawn() {
                Ok(_) => {}
                Err(e) => eprintln!("could not start {w}: {e}"),
            }
        }
        return;
    }

    use widgets_vexlo::{WidgetApp, clock::ClockBody, meters::MetersBody, music::MusicBody, timer::TimerBody};
    let mut _keep = None;
    let body: Box<dyn widgets_vexlo::Body> = match which.as_str() {
        "clock" => {
            let (keep, music) = widgets_vexlo::sound::open(mute);
            _keep = Some(keep);
            Box::new(ClockBody::with_music(music))
        }
        "music" => {
            let (keep, music) = widgets_vexlo::sound::open(mute);
            _keep = Some(keep);
            let mut body = MusicBody::new(music);
            body.prepare();
            Box::new(body)
        }
        "timer" => {
            let (keep, music) = widgets_vexlo::sound::open(mute);
            _keep = Some(keep);
            Box::new(TimerBody::with_music(music))
        }
        _ => Box::new(MetersBody::system()),
    };
    let mut app = WidgetApp::standard(body, scale).with_tray(tray);
    app.login_args = Some({
        let mut v = vec![which];
        v.extend(kept);
        v
    });
    let render = if cpu { vexlo::shell::Render::Cpu } else { vexlo::shell::Render::from_env() };
    vexlo::shell::run_with(widgets_vexlo::config(), app, render);
}
