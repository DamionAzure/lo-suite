const HELP: &str = "DOGFIGHT

  cargo run -p cstlo-vexlo --bin cstlo-air-vexlo --release -- --aa x16

Options:
  --aa off|x4|x16|x64|x256  supersampling for the 3D scene (x4 = 2x2 ... x256 = 16x16); each step costs that many
                            times the work, and the frame-time governor lowers the resolution to cope
  --gpu                     draw the 3D scene on the graphics card (the default): full window resolution, anti-aliasing
                            in video memory (4x MSAA, plus supersampling for x16 and up; plain 4x MSAA even without --aa)
  --cpu                     draw it on the CPU instead (works anywhere, slower; what the tests use)
  --vram MB                 video memory the GPU renderer may spend on supersampling (default 512); high --aa levels
                            are lowered to fit it, and to the largest texture your GPU supports
  --mesh triangles|quads|greedy
                            terrain meshing: two triangles per cell (default), one flat quad per cell
                            (single rectangle), or greedy fill, which merges neighbouring cells on one surface and
                            colour into big rectangles (far fewer triangles; also CSTLO_MESH)
  --uniform-aa              supersample every band of the picture instead of only those with edges (slower; for comparing)
  --sounds DIR              play your own wav / flac / mp3 files from DIR instead of the built-in effects
                            (gun, missile, bomb, boom, bigboom, hit, railgun, lost, bomberlost, bombsaway,
                            inbound, ace, wavestart, waveclear, win, lose, down, radio; also CSTLO_SOUNDS, and ./sounds
                            is used when it exists)
  --fps 60|144              simulation rate and per-frame time budget the resolution governor aims for (default 60;
                            use 144 on a 144 Hz monitor; anything from 30 to 360 works)
  --mouse-sens X            mouse steering sensitivity multiplier (default 1.0; try 0.5 for gentler, 2 for twitchier)
  --mute, --no-sound        start with the sound off (N toggles it in the game)
  -h, --help                this text";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut aa = cstlo::quality::Aa::Off;
    let mut sounds: Option<String> = None;
    let mut mute = false;
    let mut uniform = false;
    let mut mesh: Option<cstlo::air::TerrainMesh> = std::env::var("CSTLO_MESH")
        .ok()
        .and_then(|v| cstlo::air::TerrainMesh::parse(&v));
    let mut gpu = !std::env::var("CSTLO_RENDER").is_ok_and(|v| v.eq_ignore_ascii_case("cpu"));
    let mut vram: u64 = 512;
    let mut fps: u32 = 60;
    let mut sens: f64 = 1.0;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" => {
                println!("{HELP}");
                return;
            }
            "--aa" => match it.next().and_then(|v| cstlo::quality::Aa::parse(v)) {
                Some(v) => aa = v,
                None => {
                    eprintln!("--aa expects off, x4, x16, x64 or x256\n\n{HELP}");
                    std::process::exit(2);
                }
            },
            "--sounds" => match it.next() {
                Some(d) => sounds = Some(d.clone()),
                None => {
                    eprintln!("--sounds expects a folder\n\n{HELP}");
                    std::process::exit(2);
                }
            },
            "--mute" | "--no-sound" => mute = true,
            "--uniform-aa" => uniform = true,
            "--mesh" => match it.next().and_then(|v| cstlo::air::TerrainMesh::parse(v)) {
                Some(m) => mesh = Some(m),
                None => {
                    eprintln!("--mesh expects triangles, quads or greedy\n\n{HELP}");
                    std::process::exit(2);
                }
            },
            "--fps" => match it
                .next()
                .and_then(|v| v.parse::<u32>().ok())
                .filter(|v| (30..=360).contains(v))
            {
                Some(v) => fps = v,
                None => {
                    eprintln!("--fps expects a number from 30 to 360 (60 or 144)\n\n{HELP}");
                    std::process::exit(2);
                }
            },
            "--mouse-sens" => match it
                .next()
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|v| (0.05..=10.0).contains(v))
            {
                Some(v) => sens = v,
                None => {
                    eprintln!("--mouse-sens expects a number from 0.05 to 10\n\n{HELP}");
                    std::process::exit(2);
                }
            },
            "--gpu" => gpu = true,
            "--cpu" => gpu = false,
            "--vram" => match it
                .next()
                .and_then(|v| v.parse::<u64>().ok())
                .filter(|v| *v >= 16)
            {
                Some(v) => vram = v,
                None => {
                    eprintln!("--vram expects a number of megabytes (at least 16)\n\n{HELP}");
                    std::process::exit(2);
                }
            },
            other => {
                eprintln!("unknown option '{other}'\n\n{HELP}");
                std::process::exit(2);
            }
        }
    }
    let mut app = cstlo_vexlo::air::AirApp::new(cstlo_air::world::world());
    app.aa = aa;
    app.fps = fps;
    app.game.world.mouse_sens *= sens;
    app.gpu = gpu;
    app.vram_mb = vram;
    app.game.aa_adaptive = !uniform;
    if let Some(m) = mesh {
        app.game.mesh = m;
    }
    if std::env::var("CSTLO_SOUND").is_ok_and(|v| v == "0") {
        mute = true;
    }
    let dir = cstlo_vexlo::audio::sounds_dir(sounds);
    app.sound = cstlo_vexlo::audio::Sound::open(dir.as_deref());
    app.sound.muted = mute;
    vexlo::shell::run(cstlo_vexlo::air::config(), app);
}
