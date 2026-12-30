//! Woodcut: chop a tree, rope the log, drag it to the saw. The game rules are in `yard.rs`; drawing and picking come
//! from `voxel-engine`.
use ratatui::{Frame, crossterm::event::{KeyCode, KeyEvent}, style::Color};
use vexlo::{app::{App, Config}, demo::{BOLD, REGULAR}, input::UiEvent, overlay::{Image, Overlay}};
#[cfg(feature = "gpu")]
use voxel_engine::gpu::GpuRenderer;
use voxel_engine::render::{Canvas, Iso, Pick, Scene};
mod yard;
use yard::*;

const W: usize = 420;
const H: usize = 260;
/// The camera: centred across the picture, with the far corner of the ground near the top.
const CAMERA: Iso = Iso { origin: (206.0, 66.0), step: (4.0, 2.0), rise: 4.0 };

/// Hit-region id of the picture; clicks on it chop.
const PICTURE: u32 = 1;
const SKY: [u8; 3] = [18, 22, 30];

struct Chop {
    yard: Yard,
    canvas: Canvas,
    window: (f32, f32),
    clock: f32,
    /// Set by `--gpu`; otherwise the CPU renderer draws.
    #[cfg(feature = "gpu")]
    gpu: Option<GpuRenderer>,
}

/// Where a voxel of a falling trunk is now, given how far the fall has got.
fn fallen(c: Cell, f: &Fall) -> [f32; 3] {
    let p = (c.0 as f32, c.1 as f32, c.2 as f32);
    let a = f.angles[f.frame.min(f.angles.len() - 1)];
    let (dx, dz) = (f.dir.0 as f32, f.dir.1 as f32);
    let pivot = (21.5 + dx * 2.0, f.cut as f32, 21.5 + dz * 2.0);
    let out = (p.0 - pivot.0) * dx + (p.2 - pivot.2) * dz;
    let up = p.1 - pivot.1;
    let turned = out * a.cos() + up * a.sin();
    // The hinge sinks to the ground as the trunk goes over.
    [p.0 + (turned - out) * dx, (pivot.1 * a.cos() + up * a.cos() - out * a.sin()).max(0.0), p.2 + (turned - out) * dz]
}

fn tint(c: Cell, m: u8) -> [u8; 3] {
    let grain = if (c.0 * 3 + c.1 * 5 + c.2 * 7) % 4 == 0 { 14 } else { 0 };
    match m {
        BARK => [112 - grain, 76 - grain, 46],
        LEAF => [62, 138 - grain, 58],
        _ => [204 - grain, 164 - grain, 104],
    }
}

impl Chop {
    /// Everything in the yard as cubes, ready for either renderer.
    fn scene(&self) -> Scene {
        let mut scene = Scene::new();
        for x in 0..48 {
            for z in 0..48 {
                let saw = (x - SAW.0).abs() < 8 && (z - SAW.1).abs() < 8;
                let col = if saw { [120, 92, 62] } else if (x / 4 + z / 4) % 2 == 0 { [70, 112, 54] } else { [64, 104, 50] };
                scene.add_cell([x as f32, -1.0, z as f32], col, None);
            }
        }
        for (i, o) in self.yard.objs.iter().enumerate() {
            let fall = self.yard.fall.as_ref().filter(|f| f.obj == i);
            scene.add_voxels(i as u32, &o.cells, |c| match fall {
                Some(f) => fallen(c, f),
                None => [c.0 as f32, c.1 as f32, c.2 as f32],
            }, tint);
        }
        let cart = self.yard.cart;
        for x in -6..7 {
            for z in -3..4 {
                scene.add_cell([(cart.0 + x) as f32, 2.0, (cart.1 + z) as f32], [150, 104, 60], None);
                if x.abs() == 4 && z.abs() == 3 {
                    for y in 0..2 { scene.add_cell([(cart.0 + x) as f32, y as f32, (cart.1 + z) as f32], [60, 48, 44], None); }
                }
            }
        }
        for y in 0..5 { scene.add_cell([(SAW.0 - 8) as f32, y as f32, (SAW.1 - 6) as f32], [190, 196, 204], None); }
        let you = self.yard.you;
        for y in 0..7 {
            for x in 0..2 {
                for z in 0..2 {
                    let col = if y > 4 { [224, 168, 128] } else if y > 1 { [184, 64, 56] } else { [52, 62, 92] };
                    scene.add_cell([(you.0 + x) as f32, y as f32, (you.1 + z) as f32], col, None);
                }
            }
        }
        scene
    }

    fn draw(&mut self) {
        let scene = self.scene();
        #[cfg(feature = "gpu")]
        if let Some(gpu) = &self.gpu {
            self.canvas = gpu.render(&scene, &CAMERA, SKY, W, H);
            return;
        }
        self.canvas.clear(SKY);
        scene.draw(&CAMERA, &mut self.canvas);
    }
}

impl App for Chop {
    fn tick(&mut self, dt: f32) {
        self.clock += dt.min(0.1);
        while self.clock >= 1.0 / 30.0 { self.clock -= 1.0 / 30.0; self.yard.tick(); }
    }

    fn ui(&mut self, frame: &mut Frame, ov: &mut Overlay, _t: f32) {
        let area = frame.area();
        let (w, h) = ov.cells(area.width as f32, area.height as f32);
        self.window = (w, h);
        self.draw();
        ov.stream("chop", Image { width: W as u32, height: H as u32, rgba: self.canvas.rgba.clone() }, (0.0, 0.0), (w, h), [1.0; 4]);
        ov.hit(PICTURE, (0.0, 0.0), (w, h));
        ov.label((16.0, 10.0), &format!("Woodwork level {} ({} planks)", self.yard.level(), self.yard.xp), 18.0, [1.0; 4]);
        ov.label((16.0, 34.0), &self.yard.note, 16.0, [1.0, 0.9, 0.6, 1.0]);
        ov.label((16.0, h - 30.0), "Click: chop   WASD: walk   E: rope / cart / saw   R: new tree", 15.0, [0.85; 4]);
    }

    fn event(&mut self, ev: UiEvent) {
        let UiEvent::Press { id: PICTURE, pos } = ev else { return };
        let (w, h) = self.window;
        if w <= 0.0 || h <= 0.0 { return; }
        // The canvas remembers which voxel is in front at every pixel: that is the first thing the click hits.
        let x = ((pos.0 / w * W as f32) as usize).min(W - 1);
        let y = ((pos.1 / h * H as f32) as usize).min(H - 1);
        if let Some(Pick { object, cell }) = self.canvas.pick_at(x, y) { self.yard.chop(object as usize, cell); }
    }

    fn key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('w') => self.yard.walk(-1, -1),
            KeyCode::Char('s') => self.yard.walk(1, 1),
            KeyCode::Char('a') => self.yard.walk(-1, 1),
            KeyCode::Char('d') => self.yard.walk(1, -1),
            KeyCode::Char('e') => self.yard.act(),
            KeyCode::Char('r') => self.yard = Yard::default(),
            _ => {}
        }
    }
}

fn main() {
    let mut args: Vec<String> = std::env::args().collect();
    let want_gpu = args.iter().any(|a| a == "--gpu");
    args.retain(|a| a != "--gpu");
    let mut app = Chop {
        yard: Yard::default(),
        canvas: Canvas::new(W, H),
        window: (0.0, 0.0),
        clock: 0.0,
        #[cfg(feature = "gpu")]
        gpu: None,
    };
    if want_gpu {
        #[cfg(feature = "gpu")]
        match GpuRenderer::new() {
            Ok(gpu) => app.gpu = Some(gpu),
            Err(e) => eprintln!("GPU renderer unavailable ({e}); using the CPU renderer"),
        }
        #[cfg(not(feature = "gpu"))]
        eprintln!("this build has no GPU renderer; rebuild with --features gpu");
    }
    // `-- --shot file.ppm` chops the tree down and saves one picture.
    if args.len() == 3 && args[1] == "--shot" {
        for _ in 0..12 {
            let next = app.yard.objs[0].cells.iter().filter(|&(c, &m)| m == BARK && c.1 == 2).map(|(&c, _)| c).max_by_key(|c| c.0);
            if app.yard.fall.is_none() && let Some(c) = next { app.yard.chop(0, c); }
        }
        for _ in 0..(if std::env::var("MID").is_ok() { 12 } else { 600 }) { app.yard.tick(); }
        app.draw();
        std::fs::write(&args[2], app.canvas.to_ppm()).expect("could not write the picture");
        return;
    }
    let config = Config { title: "Woodcut", regular: REGULAR, bold: Some(BOLD), font_px: 20, bg: Color::Black, fg: Color::White };
    vexlo::shell::run(config, app);
}
