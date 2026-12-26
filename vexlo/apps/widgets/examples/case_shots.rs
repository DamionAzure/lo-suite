//! Writes the jewel case in a few poses to one PPM picture: `... --example case_shots -- out.ppm`
use std::io::Write;
use widgets_vexlo::case::{CaseBody, Motion};

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "case.ppm".into());
    let (w, h) = (340usize, 226usize);
    let shut = Motion::default();
    let poses: [(usize, bool, Motion); 8] = [
        (0, false, shut),
        (0, false, Motion { open: 0.5, ..shut }),
        (0, false, Motion { open: 1.0, spin: 0.7, ..shut }),
        (0, false, Motion { flip: 1.0, ..shut }),
        (1, false, shut),
        (2, false, shut),
        (3, false, shut),
        (3, true, Motion { open: 1.0, spin: 2.0, ..shut }),
    ];
    let mut sheet = vec![0u8; w * 2 * h * 4 * 3];
    for (n, (track, thick, motion)) in poses.into_iter().enumerate() {
        let mut body = CaseBody::new(cstlo_audio::Music::silent());
        (body.loaded, body.thick, body.motion) = (track, thick, motion);
        let rgba = body.picture().expect("the case draws").to_vec();
        for y in 0..h {
            for x in 0..w {
                let p = &rgba[(y * w + x) * 4..][..4];
                let c = if p[3] == 0 { [40, 42, 54] } else { [p[0], p[1], p[2]] };
                let at = (((n / 2) * h + y) * w * 2 + (n % 2) * w + x) * 3;
                sheet[at..at + 3].copy_from_slice(&c);
            }
        }
    }
    let mut f = std::fs::File::create(&out).expect("create the picture");
    write!(f, "P6\n{} {}\n255\n", w * 2, h * 4).unwrap();
    f.write_all(&sheet).unwrap();
}
