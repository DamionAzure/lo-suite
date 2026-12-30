//! The companion's picture composited over a pretend desktop, in several moods and tricks, and then the same for
//! each model file or sprite pet named:
//! `cargo run --release -p cstlo-vexlo --example companion_shots -- out.ppm [model.glb | pet-folder | pet.json ...]`
use cstlo::render::Framebuffer;
use cstlo_prism::Renderer;
use cstlo_vexlo::{companion::*, model_pet::ModelPet, sprite_pet::SpritePet, tricks::Trick};
use std::io::Write;

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "companion.ppm".into());
    let (pw, ph) = (165usize, 195usize);
    let moods: Vec<(&str, Box<dyn Fn(&mut Pet)>)> = vec![
        ("idle", Box::new(|_| {})),
        ("walking", Box::new(|p| p.state = State::Walk(1.0))),
        ("hop", Box::new(|p| p.poke())),
        ("carried", Box::new(|p| p.state = State::Held)),
        ("asleep", Box::new(|p| p.state = State::Sleep)),
        ("sitting", Box::new(|p| p.do_trick(Trick::Sit))),
        ("spinning", Box::new(|p| p.trick = Some((Trick::Spin, Trick::Spin.seconds() * 0.7)))),
        ("dancing", Box::new(|p| p.do_trick(Trick::Dance))),
    ];
    enum Worn {
        Model(Box<ModelPet>),
        Sprites(Box<SpritePet>),
    }
    let mut models: Vec<Worn> = std::env::args()
        .skip(2)
        .filter_map(|f| {
            let path = std::path::Path::new(&f);
            let worn = if SpritePet::is_one(path) { SpritePet::load(path).map(|p| Worn::Sprites(Box::new(p))) } else { ModelPet::load(path).map(|m| Worn::Model(Box::new(m))) };
            worn.map_err(|e| eprintln!("{e}")).ok()
        })
        .collect();
    let rows = 1 + models.len();
    let (w, h) = (pw * moods.len() + 40, ph * rows + 40);
    let mut desk = vec![[0u8; 3]; w * h];
    for y in 0..h {
        for x in 0..w {
            // a pretend desktop: blue gradient, a window with a title bar and some text-like stripes
            let t = y as f32 / h as f32;
            let mut c = [(40.0 + 60.0 * t) as u8, (70.0 + 70.0 * t) as u8, (130.0 + 60.0 * t) as u8];
            if (30..w - 30).contains(&x) && (20..h - 20).contains(&y) {
                c = if y < 40 { [60, 60, 70] } else { [235, 235, 238] };
                if y > 60 && (y / 14) % 2 == 0 && x < 260 {
                    c = [190, 190, 200];
                }
            }
            desk[y * w + x] = c;
        }
    }
    let mut r = Renderer { supersample: 2, ..Default::default() };
    let (mut b, mut wh) = (Framebuffer::new(pw, ph), Framebuffer::new(pw, ph));
    for row in 0..rows {
        for (i, (_, set)) in moods.iter().enumerate() {
            let mut p = Pet::new(1, (220.0, 270.0));
            p.age = 1.3;
            set(&mut p);
            let rgba = match row.checked_sub(1) {
                Some(m) => match &mut models[m] {
                    Worn::Model(m) => render_model_rgba(m, &p, &mut r, &mut b, &mut wh),
                    Worn::Sprites(s) => render_sprite_rgba(s, &p, (pw, ph)),
                },
                None => render_rgba(&p, &mut r, &mut b, &mut wh),
            };
            for y in 0..ph {
                for x in 0..pw {
                    let px = &rgba[(y * pw + x) * 4..][..4];
                    let a = px[3] as f32 / 255.0;
                    let d = &mut desk[(y + 20 + row * ph) * w + x + 20 + i * pw];
                    for k in 0..3 {
                        d[k] = (px[k] as f32 * a + d[k] as f32 * (1.0 - a)).round() as u8;
                    }
                }
            }
        }
    }
    let mut f = std::fs::File::create(&out).unwrap();
    write!(f, "P6\n{w} {h}\n255\n").unwrap();
    for c in desk {
        f.write_all(&c).unwrap();
    }
    println!("wrote {out}");
}
