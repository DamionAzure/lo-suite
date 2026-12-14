//! A line-up of the companion's kinds, colours and accessories over a pretend desktop:
//! `cargo run --release -p cstlo-vexlo --example companion_looks -- looks.ppm`
use cstlo::render::Framebuffer;
use cstlo_prism::Renderer;
use cstlo_vexlo::{
    companion::{Pet, render_rgba},
    pet_look::{Accessory, Colour, Look, Species},
};
use std::io::Write;

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "looks.ppm".into());
    let mut r = Renderer { supersample: 2, ..Default::default() };
    let (pw, ph) = (165usize, 195usize);
    let (mut b, mut w) = (Framebuffer::new(pw, ph), Framebuffer::new(pw, ph));
    let rows: Vec<Vec<Look>> = vec![
        Species::ALL.iter().enumerate().map(|(i, s)| Look { species: *s, colour: Colour::ALL[(i * 2) % 6], accessory: Accessory::Nothing }).collect(),
        Accessory::ALL.iter().map(|a| Look { species: Species::Cat, colour: Colour::Mint, accessory: *a }).collect(),
        Accessory::ALL.iter().enumerate().map(|(i, a)| Look { species: Species::ALL[(i + 2) % 5], colour: Colour::ALL[(i + 3) % 6], accessory: *a }).collect(),
    ];
    let (cols, gap) = (5usize, 10usize);
    let (w_all, h_all) = (cols * pw + (cols + 1) * gap, rows.len() * ph + (rows.len() + 1) * gap);
    let mut px = vec![[0u8; 3]; w_all * h_all];
    for y in 0..h_all {
        for x in 0..w_all {
            let t = y as f32 / h_all as f32;
            px[y * w_all + x] = [(40.0 + 60.0 * t) as u8, (70.0 + 70.0 * t) as u8, (120.0 + 70.0 * t) as u8];
        }
    }
    for (ri, row) in rows.iter().enumerate() {
        for (ci, look) in row.iter().enumerate() {
            let mut p = Pet::new(1, (220.0, 270.0));
            p.look = *look;
            let img = render_rgba(&p, &mut r, &mut b, &mut w);
            let (ox, oy) = (gap + ci * (pw + gap), gap + ri * (ph + gap));
            for y in 0..ph {
                for x in 0..pw {
                    let s = &img[(y * pw + x) * 4..][..4];
                    let a = s[3] as f32 / 255.0;
                    let d = &mut px[(oy + y) * w_all + ox + x];
                    for k in 0..3 {
                        d[k] = (d[k] as f32 * (1.0 - a) + s[k] as f32 * a) as u8;
                    }
                }
            }
        }
    }
    let mut f = std::fs::File::create(&out).unwrap();
    write!(f, "P6\n{w_all} {h_all}\n255\n").unwrap();
    for p in px {
        f.write_all(&p).unwrap();
    }
    println!("wrote {out}");
}
