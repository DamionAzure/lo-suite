//! The visible run of a rope or chain: a string of points that hangs, drapes over things, sways in the wind, floats
//! or sinks, and falls in two when it breaks. The pull between the two ends is solved in `physics`.
use crate::math::{Vec3, add, len, mul, scale, sub};
use crate::physics::{Physics, penetration};
use crate::render::{Canvas, Iso};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Link {
    pos: Vec3,
    prev: Vec3,
}

impl crate::physics::Rope {
    /// The points along it, as it hangs.
    pub(crate) fn points(&self) -> impl Iterator<Item = Vec3> + '_ { self.links.iter().map(|l| l.pos) }
}

const ITERATIONS: usize = 16;

#[cfg(test)]
impl crate::physics::Rope {
    pub(crate) fn middle(&self) -> Vec3 { self.links[self.links.len() / 2].pos }
}

impl Physics {
    pub(crate) fn hang_ropes(&mut self, dt: f32) {
        let wind = self.wind_now();
        for k in 0..self.ropes.len() {
            let Some(a) = self.spike_point(&self.ropes[k]) else { continue };
            let b = self.end_point(&self.ropes[k]);
            let (chain, broken, length) = (self.ropes[k].chain, self.ropes[k].broken, self.ropes[k].length);
            let n = (length.ceil() as usize).clamp(2, 48);
            let mut links = std::mem::take(&mut self.ropes[k].links);
            if links.len() != n + 1 {
                links = (0..=n)
                    .map(|i| {
                        let pos = add(a, scale(sub(b, a), i as f32 / n as f32));
                        Link { pos, prev: pos }
                    })
                    .collect();
            }
            // A rope is light: the wind takes it and water bears it up. A chain is heavy and does neither much.
            let (catch, lift) = if chain { (0.03, 0.1) } else { (0.9, 0.9) };
            for link in links.iter_mut() {
                let mut moved = scale(sub(link.pos, link.prev), 0.99);
                let mut pull = self.gravity;
                let wet = self.water.as_ref().and_then(|w| w.level(link.pos, &self.statics)).filter(|w| w.0 > link.pos[1]);
                if let Some((_, flow)) = wet {
                    pull = scale(pull, 1.0 - lift);
                    moved = add(scale(moved, 0.9), scale(flow, 0.1 * dt));
                } else if !self.sheltered(link.pos, wind) {
                    pull = add(pull, scale(sub(wind, scale(moved, 1.0 / dt)), catch * len(wind).min(1.0)));
                }
                link.prev = link.pos;
                link.pos = add(link.pos, add(moved, scale(pull, dt * dt)));
            }
            let seg = length / n as f32;
            for _ in 0..ITERATIONS {
                links[0].pos = a;
                links[n].pos = b;
                for i in 0..n {
                    if broken && i == n / 2 {
                        continue;
                    }
                    let d = sub(links[i + 1].pos, links[i].pos);
                    let far = len(d);
                    if far <= seg {
                        continue;
                    }
                    let (wa, wb) = (if i == 0 { 0.0 } else { 1.0 }, if i + 1 == n { 0.0 } else { 1.0 });
                    if wa + wb == 0.0 {
                        continue;
                    }
                    let fix = scale(d, (far - seg) / far / (wa + wb));
                    links[i].pos = add(links[i].pos, scale(fix, wa));
                    links[i + 1].pos = sub(links[i + 1].pos, scale(fix, wb));
                }
            }
            let mut resting = 0;
            for link in links[1..n].iter_mut() {
                let mut hit = penetration(&self.statics, link.pos);
                for body in &self.bodies {
                    if hit.is_some() || body.voxels.is_empty() || len(sub(link.pos, body.pos)) > body.reach() {
                        continue;
                    }
                    let axes = body.axes();
                    hit = penetration(&body.voxels, body.to_local(link.pos, &axes)).map(|(n, d)| (mul(&axes, n), d));
                }
                if let Some((normal, depth)) = hit {
                    link.pos = add(link.pos, scale(normal, depth));
                    link.prev = add(link.pos, scale(sub(link.prev, link.pos), 0.4));
                    resting += 1;
                }
            }
            self.ropes[k].suspended = 1.0 - resting as f32 / (n - 1) as f32;
            self.ropes[k].links = links;
        }
    }

    /// Draws every rope and chain over a finished picture. A taut rope is brighter than a slack one.
    pub fn draw_ropes(&self, iso: &Iso, canvas: &mut Canvas) {
        for rope in &self.ropes {
            for (i, pair) in rope.links.windows(2).enumerate() {
                if rope.broken && i == (rope.links.len() - 1) / 2 {
                    continue;
                }
                let color = match (rope.chain, rope.taut) {
                    (true, _) if i % 2 == 0 => [176, 182, 194],
                    (true, _) => [96, 100, 112],
                    (false, true) => [244, 218, 140],
                    (false, false) => [184, 152, 100],
                };
                canvas.line(iso.dot(pair[0].pos), iso.dot(pair[1].pos), color);
            }
        }
    }
}
