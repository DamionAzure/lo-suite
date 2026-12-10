/// A plain 8-bit RGB colour.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const BLACK: Rgb = Rgb(0, 0, 0);
    pub const GOLD: Rgb = Rgb(214, 168, 48);

    /// Multiply brightness by `f` (1.0 = unchanged). Used for distance shading.
    /// Blend toward `o`: `t = 0` is `self`, `t = 1` is `o`.
    #[inline]
    pub fn lerp(self, o: Rgb, t: f32) -> Rgb {
        let t = t.clamp(0.0, 1.0);
        let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t + 0.5) as u8;
        Rgb(mix(self.0, o.0), mix(self.1, o.1), mix(self.2, o.2))
    }

    pub fn scale(self, f: f32) -> Rgb {
        let f = f.max(0.0);
        Rgb(ch(self.0, f), ch(self.1, f), ch(self.2, f))
    }
}

fn ch(c: u8, f: f32) -> u8 {
    (c as f32 * f).min(255.0) as u8
}
