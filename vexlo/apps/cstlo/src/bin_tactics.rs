const HELP: &str = "TACTICS - hex tactics on an endless world of columns of different heights; battles happen in the world, so you can run

  cargo run -p cstlo-vexlo --bin cstlo-tactics-vexlo --release

Keys:   Q W E / A S D  move the selected unit one hex the way the key sits on the keyboard (W = up the screen,
                       E = up-right, D = down-right, S = down, A = down-left, Q = up-left)
        Tab / 1-9      pick a unit      Space / Enter  end your phase      arrows  turn the camera / zoom
        R              start over after a defeat        F4 bloom, F5 ambient occlusion      Esc  quit
Mouse:  click your unit to select it, a blue hex to walk there, an enemy to attack it (you walk up first if you
        must); drag to turn the camera; wheel to zoom; the END PHASE button ends your phase

Rules: outside a fight you walk freely and enemies stand still until one sees you (a hill hides you). Then each
side moves and attacks in turn. You win by beating everything that joined the fight, or you escape by ending
your phase more than 12 hexes from all of them. Forest and rock cost more to walk, water is blocked, a cliff of
more than one level cannot be climbed, high ground hits harder and forest cover softens hits.

Options:
  --seed N    the world seed (default 2024)
  --mute      no music or sound effects (also used if there is no sound card)
  --ao        ambient occlusion      --bloom   glow      --ssaa   smoother edges, slower
  -h, --help  this text";

fn main() {
    let mut seed = 2024u32;
    let (mut ao, mut bloom, mut ssaa, mut mute) = (false, false, false, false);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--seed" => match args.next().and_then(|v| v.parse().ok()) {
                Some(s) => seed = s,
                None => {
                    eprintln!("--seed expects a whole number\n\n{HELP}");
                    std::process::exit(2);
                }
            },
            "--mute" => mute = true,
            "--ao" => ao = true,
            "--bloom" => bloom = true,
            "--ssaa" => ssaa = true,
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
    let mut app = cstlo_vexlo::tactics::TacticsApp::new(seed);
    app.set_look(ao, bloom, ssaa);
    let (_keep, music) = cstlo_vexlo::music::open(mute);
    app.set_music(music);
    vexlo::shell::run(cstlo_vexlo::tactics::config(), app);
}
