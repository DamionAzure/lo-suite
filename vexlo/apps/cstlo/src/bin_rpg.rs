const HELP: &str = "LANTERN QUAY - a small painted-town RPG with active-time battles

  cargo run -p cstlo-vexlo --bin cstlo-rpg-vexlo --release

Keys:  arrows / WASD walk      Z, Enter, Space  talk / confirm      X, Backspace, Esc  cancel / open the menu
       Tab, C  field menu      (touch: the on-screen pad and buttons appear in small or portrait windows)

Options:
  --fps N       simulation rate, 30 to 360 (default 60)
  -h, --help    this text";

fn main() {
    let mut fps: u32 = 60;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" => {
                println!("{HELP}");
                return;
            }
            "--fps" => match it
                .next()
                .and_then(|v| v.parse::<u32>().ok())
                .filter(|v| (30..=360).contains(v))
            {
                Some(v) => fps = v,
                None => {
                    eprintln!("--fps expects a number from 30 to 360\n\n{HELP}");
                    std::process::exit(2);
                }
            },
            other => {
                eprintln!("unknown option '{other}'\n\n{HELP}");
                std::process::exit(2);
            }
        }
    }
    let mut app = cstlo_vexlo::rpg::RpgApp::new();
    app.fps = fps;
    vexlo::shell::run(cstlo_vexlo::rpg::config(), app);
}
