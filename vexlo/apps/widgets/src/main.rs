const HELP: &str = "WIDGETS - small see-through desktop widgets that float above your other windows

  cargo run -p widgets-vexlo --bin vexlo-widgets --release -- clock
  vexlo-widgets clock | timer | meters | music | case | jewel | all   [options]
  vexlo-widgets music | case | jewel  ~/Music/album  song.flac ...    (play your own files)

  clock    the time, date and month calendar (click it), an alarm and a second time zone
  timer    a pomodoro cycle and a countdown with a daily tally; tells the companion pets about sessions
  meters   CPU and each core, memory, disk, network, battery, load and uptime (Linux only for now)
  music    now playing: your music files, or the built-in focus, break, explore and battle tracks (which can
           follow the timer)
  case     the music player as a CD jewel case on a panel with buttons; it opens on a spinning disc
  jewel    the case alone, and the case is the player: click it to play, the disc to stop, the page in the lid for
           the next track, the hinge for the track list; the wheel sets the volume
  all      clock, timer, meters and music, each in its own window (starts them and returns)
           (music, case and jewel are three looks of one player: run one of them)

Your own music: drop files or folders on a player, name them on the command line, or right-click for 'Open
music files...'. MP3, FLAC, WAV, AIFF, Ogg, Opus, M4A/AAC/ALAC, and the sound of MP4 and WebM videos (not WMA).
Keys, while a player has the keyboard: space play/pause, n / p next/previous, left/right jump 5 seconds,
up/down volume, o open files, and the media keys.

Right-click a widget (or hold a finger on it) for its menu; the Menu key and Shift+F10 open it too.
Drag a widget to move it (it opens where you left it); the small x closes it (on jewel it shows when you point at
the case). There is a tray icon with hide/show, the widget's own choices, start-at-login and 'quit all'.

Options:
  --scale S   size, 0.5 to 3 (default 1)
  --no-tray   no tray icon
  --mute      no sound (alarm, chimes and music)
  --cpu       draw without the graphics card (also: VEXLO_RENDER=cpu)
  --autostart on|off|status   start it when you log in (writes/removes one small startup entry), then exit
  -h, --help  this text

See-through needs Windows, or a platform and GPU that can make see-through windows (the program says on stderr if
not, and then you get an opaque box). Where a program cannot move its own window (Wayland), widgets cannot be
dragged. Not tested on a real desktop.";

/// A player remembers your list, and plays what was named on the command line.
fn set_up(player: &mut widgets_vexlo::music::MusicBody, files: &[std::path::PathBuf]) {
    if let Some(dir) = vexlo::settings::config_dir() {
        player.keep_list_in(dir.join("player.m3u"));
    }
    player.prepare();
    player.play_soon(files);
}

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
    let mut files: Vec<std::path::PathBuf> = vec![];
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
            "clock" | "timer" | "meters" | "music" | "case" | "jewel" | "all" if which.is_none() => which = Some(a),
            // after a player's name: files and folders to play
            path if !path.starts_with('-') && matches!(which.as_deref(), Some("music" | "case" | "jewel")) => {
                let path = std::path::absolute(path).unwrap_or_else(|_| path.into());
                if !path.exists() {
                    die(&format!("no such file or folder: {}", path.display()));
                }
                files.push(path);
            }
            other => die(&format!("unknown option '{other}'")),
        }
    }
    let Some(which) = which else { die("say which widget: clock, timer, meters, music, case, jewel or all") };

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
            let (keep, music) = widgets_vexlo::sound::open_player(mute);
            _keep = Some(keep);
            let mut body = MusicBody::new(music);
            set_up(&mut body, &files);
            Box::new(body)
        }
        "timer" => {
            let (keep, music) = widgets_vexlo::sound::open(mute);
            _keep = Some(keep);
            Box::new(TimerBody::with_music(music))
        }
        "case" | "jewel" => {
            let (keep, music) = widgets_vexlo::sound::open_player(mute);
            _keep = Some(keep);
            let mut body = if which == "case" { widgets_vexlo::case::CaseBody::new(music) } else { widgets_vexlo::case::CaseBody::bare(music) };
            set_up(&mut body.player, &files);
            Box::new(body)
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
