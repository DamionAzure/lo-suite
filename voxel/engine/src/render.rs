//! The CPU renderer. Cubes are stamped back to front into an RGBA buffer, and every pixel remembers which voxel is in
//! front there. A click is then a lookup ([`Canvas::pick_at`]), not a ray walked through the world.
//!
//! Drawing order is a painter's sort on the cube centre's `x + y + z`. That is exact for the isometric camera and for
//! voxels on a grid that do not overlap. For rotated cubes (physics bodies) it is an approximation: each cube is
//! drawn as an upright sprite at its projected centre. The GPU renderer draws the true shapes.
use std::sync::Arc;
use crate::math::{Mat3, Vec3};
use crate::world::{Cell, Material, Voxels};

/// Which voxel a pixel shows: your object index, and the cell inside that object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pick {
    pub object: u32,
    pub cell: Cell,
}

/// Where a world point lands on the canvas. x runs down and to the right, z down and to the left, y up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Iso {
    /// Canvas position of the world origin.
    pub origin: (f32, f32),
    /// Pixels per block along (x - z), then along (x + z).
    pub step: (f32, f32),
    /// Pixels per block of height.
    pub rise: f32,
}

impl Iso {
    /// The pixel at which the point `p` is drawn: where to put a particle or the end of a line.
    pub fn dot(&self, p: Vec3) -> (i32, i32) {
        let (x, y) = self.project([p[0] - 0.5, p[1] - 0.5, p[2] - 0.5]);
        (x + 4, y + 4)
    }

    pub fn project(&self, p: Vec3) -> (i32, i32) {
        let sx = self.origin.0 + ((p[0] - p[2]) * self.step.0).round();
        let sy = self.origin.1 + ((p[0] + p[2]) * self.step.1 - p[1] * self.rise).round();
        (sx as i32, sy as i32)
    }
}

/// An RGBA picture plus a pick map of the same size.
pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
    picks: Vec<Option<Pick>>,
    /// For each pixel, x + y + z of what it shows: larger is nearer. Liquid is drawn against this.
    depth: Vec<f32>,
}

impl Canvas {
    pub fn new(width: usize, height: usize) -> Self {
        let mut canvas = Self { width, height, rgba: vec![0; width * height * 4], picks: vec![None; width * height], depth: vec![f32::NEG_INFINITY; width * height] };
        canvas.clear([0, 0, 0]);
        canvas
    }

    /// Builds a canvas from finished pixels (used by the GPU renderer).
    #[cfg_attr(not(feature = "gpu"), allow(dead_code))]
    pub(crate) fn from_parts(width: usize, height: usize, rgba: Vec<u8>, picks: Vec<Option<Pick>>, depth: Vec<f32>) -> Self {
        Self { width, height, rgba, picks, depth }
    }

    /// Fills the canvas with `bg` and forgets every pick.
    pub fn clear(&mut self, bg: [u8; 3]) {
        for px in self.rgba.chunks_exact_mut(4) {
            px.copy_from_slice(&[bg[0], bg[1], bg[2], 255]);
        }
        self.picks.fill(None);
        self.depth.fill(f32::NEG_INFINITY);
    }

    /// The voxel shown at pixel (x, y), or `None` for background or out of range.
    pub fn pick_at(&self, x: usize, y: usize) -> Option<Pick> {
        if x >= self.width || y >= self.height { return None; }
        self.picks[y * self.width + x]
    }

    /// The picture as a binary PPM file, for screenshots.
    pub fn to_ppm(&self) -> Vec<u8> {
        let mut out = format!("P6 {} {} 255\n", self.width, self.height).into_bytes();
        out.extend(self.rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]));
        out
    }

    /// A line two pixels thick, drawn over whatever is there (ropes, sparks). It does not change picks.
    pub fn line(&mut self, from: (i32, i32), to: (i32, i32), color: [u8; 3]) {
        let steps = (to.0 - from.0).abs().max((to.1 - from.1).abs()).max(1);
        for t in 0..=steps {
            let x = from.0 + (to.0 - from.0) * t / steps;
            let y = from.1 + (to.1 - from.1) * t / steps;
            for (px, py) in [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)] {
                if px >= 0 && py >= 0 && px < self.width as i32 && py < self.height as i32 {
                    let p = (py as usize * self.width + px as usize) * 4;
                    self.rgba[p..p + 3].copy_from_slice(&color);
                }
            }
        }
    }

    /// A sprite whose foot projects to `at`. The 4 pixel shift matches where the middle of a voxel is drawn.
    fn paint(&mut self, at: (i32, i32), placed: &Placed) {
        let size = placed.scale as i32;
        let left = at.0 + 4 - placed.sprite.width as i32 * size / 2;
        let top = at.1 + 4 - placed.sprite.height as i32 * size;
        for (x, y, color) in placed.sprite.solid() {
            for dy in 0..size {
                for dx in 0..size {
                    let (px, py) = (left + x as i32 * size + dx, top + y as i32 * size + dy);
                    if px < 0 || py < 0 || px >= self.width as i32 || py >= self.height as i32 { continue; }
                    let p = py as usize * self.width + px as usize;
                    self.rgba[p * 4..p * 4 + 3].copy_from_slice(&color);
                    self.picks[p] = placed.pick;
                    self.depth[p] = placed.foot[0] + placed.foot[1] + placed.foot[2] + SPRITE_LEAD;
                }
            }
        }
    }

    /// Blends `color` over every pixel that shows something, as far as `how_much(x, y, depth)` says.
    pub(crate) fn veil(&mut self, color: [u8; 3], how_much: impl Fn(usize, usize, f32) -> f32) {
        for p in 0..self.depth.len() {
            if !self.depth[p].is_finite() {
                continue;
            }
            let alpha = how_much(p % self.width, p / self.width, self.depth[p]).clamp(0.0, 1.0);
            for (i, &c) in color.iter().enumerate() {
                let under = self.rgba[p * 4 + i] as f32;
                self.rgba[p * 4 + i] = (under + (c as f32 - under) * alpha) as u8;
            }
        }
    }

    /// A see-through line one pixel wide, left out where what is already drawn is nearer.
    pub(crate) fn thread(&mut self, from: (i32, i32), to: (i32, i32), depth: f32, color: [u8; 3], alpha: f32) {
        let steps = (to.0 - from.0).abs().max((to.1 - from.1).abs()).max(1);
        for k in 0..=steps {
            let x = from.0 + (to.0 - from.0) * k / steps;
            let y = from.1 + (to.1 - from.1) * k / steps;
            if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
                continue;
            }
            let p = y as usize * self.width + x as usize;
            if self.depth[p] > depth {
                continue;
            }
            for (i, &c) in color.iter().enumerate() {
                let was = self.rgba[p * 4 + i] as f32;
                self.rgba[p * 4 + i] = (was + (c as f32 - was) * alpha.clamp(0.0, 1.0)) as u8;
            }
        }
    }

    /// A soft see-through disc, for smoke: thickest in the middle, hidden where something nearer is drawn.
    pub(crate) fn blot(&mut self, (cx, cy): (i32, i32), radius: f32, depth: f32, color: [u8; 3], alpha: f32) {
        let r = radius.ceil() as i32;
        for y in (cy - r).max(0)..=(cy + r).min(self.height as i32 - 1) {
            for x in (cx - r).max(0)..=(cx + r).min(self.width as i32 - 1) {
                let far = ((x - cx) * (x - cx) + (y - cy) * (y - cy)) as f32 / (radius * radius).max(1.0);
                let p = y as usize * self.width + x as usize;
                if far >= 1.0 || self.depth[p] > depth { continue; }
                let a = alpha * (1.0 - far * far);
                // Lit from above, so that a cloud of them has some shape.
                let lit = 1.0 - 0.22 * (y - cy) as f32 / radius.max(1.0);
                for (k, &to) in color.iter().enumerate() {
                    let from = self.rgba[p * 4 + k] as f32;
                    self.rgba[p * 4 + k] = (from + ((to as f32 * lit).min(255.0) - from) * a) as u8;
                }
            }
        }
    }

    /// A small see-through particle, 3 pixels square, left out where what is already drawn is nearer. `depth` is
    /// `x + y + z` of where it is in the world.
    pub fn speck(&mut self, (cx, cy): (i32, i32), depth: f32, color: [u8; 3], alpha: f32) {
        for (px, py) in (-1..=1).flat_map(|x| (-1..=1).map(move |y| (cx + x, cy + y))) {
            if px < 0 || py < 0 || px >= self.width as i32 || py >= self.height as i32 { continue; }
            let p = py as usize * self.width + px as usize;
            if self.depth[p] > depth { continue; }
            for (k, &to) in color.iter().enumerate() {
                let from = self.rgba[p * 4 + k] as f32;
                self.rgba[p * 4 + k] = (from + (to as f32 - from) * alpha) as u8;
            }
        }
    }

    /// One voxel: a block 8 pixels wide, lit on top and shaded on its two sides.
    fn stamp(&mut self, (sx, sy): (i32, i32), col: [u8; 3], pick: Option<Pick>, (depth, step): (f32, f32)) {
        for i in 0..8i32 {
            let half = if (2..6).contains(&i) { 2 } else { 1 };
            for j in 2 - half..2 + half + 4 {
                let (px, py) = (sx + i, sy + j);
                if px < 0 || py < 0 || px >= self.width as i32 || py >= self.height as i32 { continue; }
                let shade = if j < 2 + half { 1.0 } else if i < 4 { 0.72 } else { 0.52 };
                let p = py as usize * self.width + px as usize;
                for k in 0..3 { self.rgba[p * 4 + k] = (col[k] as f32 * shade) as u8; }
                self.picks[p] = pick;
                // On the lit top, pixels lower down the picture are nearer.
                self.depth[p] = if j < 2 + half { depth + (j as f32 - 1.5) / step } else { depth };
            }
        }
    }
}

/// A flat pixel-art picture that stands upright in the world and always faces the camera. It is only a picture:
/// whatever collides is still voxels.
#[derive(Debug)]
pub struct Sprite {
    pub width: usize,
    pub height: usize,
    pixels: Vec<Option<[u8; 3]>>,
}

impl Sprite {
    /// One string per row, top first. `color` turns a character into 0xRRGGBB, or `None` for see-through.
    pub fn from_art(rows: &[&str], color: impl Fn(char) -> Option<u32>) -> Self {
        let width = rows.iter().map(|r| r.chars().count()).max().unwrap_or(0);
        let mut pixels = vec![None; width * rows.len()];
        for (y, row) in rows.iter().enumerate() {
            for (x, ch) in row.chars().enumerate() {
                pixels[y * width + x] = color(ch).map(|c| [(c >> 16) as u8, (c >> 8) as u8, c as u8]);
            }
        }
        Self { width, height: rows.len(), pixels }
    }

    /// Every solid pixel as (x, y, colour), measured in art pixels from the top left.
    pub(crate) fn solid(&self) -> impl Iterator<Item = (usize, usize, [u8; 3])> + '_ {
        self.pixels.iter().enumerate().filter_map(|(i, c)| c.map(|c| (i % self.width, i / self.width, c)))
    }
}

/// One sprite in a scene: where its bottom middle stands, and how many canvas pixels each art pixel covers.
#[derive(Clone)]
pub struct Placed {
    pub foot: Vec3,
    pub sprite: Arc<Sprite>,
    pub scale: u32,
    pub pick: Option<Pick>,
}

/// How far in front of its foot a sprite is sorted by the CPU renderer, so the ground it stands on stays behind it.
const SPRITE_LEAD: f32 = 1.5;

const IDENTITY: Mat3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// One unit cube in the world: its centre, the directions of its three edges (unit length, the cube's own x, y and z
/// axes after rotation), its colour, and what it picks.
#[derive(Clone, Copy, Debug)]
pub struct Cube {
    pub center: Vec3,
    pub axes: Mat3,
    pub color: [u8; 3],
    pub pick: Option<Pick>,
}

/// Cubes waiting to be drawn. Build one per frame, then draw it with the CPU or GPU renderer.
#[derive(Default)]
pub struct Scene {
    cubes: Vec<Cube>,
    sprites: Vec<Placed>,
}

impl Scene {
    pub fn new() -> Self { Self::default() }

    /// An axis-aligned cube whose lowest corner is `pos`. Pass `None` for things that should not be pickable.
    pub fn add_cell(&mut self, pos: Vec3, color: [u8; 3], pick: Option<Pick>) {
        self.cubes.push(Cube { center: [pos[0] + 0.5, pos[1] + 0.5, pos[2] + 0.5], axes: IDENTITY, color, pick });
    }

    /// A cube with any orientation, centred on `center`.
    pub fn add_oriented(&mut self, center: Vec3, axes: Mat3, color: [u8; 3], pick: Option<Pick>) {
        self.cubes.push(Cube { center, axes, color, pick });
    }

    /// Every voxel of `voxels`. `place` gives the lowest corner of each cell in the world, so a bending or moving
    /// object can move each voxel by itself. `color` gives the colour of a cell with its material.
    pub fn add_voxels(
        &mut self,
        object: u32,
        voxels: &Voxels,
        place: impl Fn(Cell) -> Vec3,
        color: impl Fn(Cell, Material) -> [u8; 3],
    ) {
        for (&cell, &m) in voxels {
            self.add_cell(place(cell), color(cell, m), Some(Pick { object, cell }));
        }
    }

    /// Stands `sprite` with its bottom middle at `foot`.
    pub fn add_sprite(&mut self, foot: Vec3, sprite: Arc<Sprite>, scale: u32, pick: Option<Pick>) {
        self.sprites.push(Placed { foot, sprite, scale: scale.max(1), pick });
    }

    pub fn cubes(&self) -> &[Cube] { &self.cubes }

    pub fn sprites(&self) -> &[Placed] { &self.sprites }

    /// Draws everything, far to near, onto `canvas`. The scene is not consumed, so it can be drawn again.
    pub fn draw(&self, iso: &Iso, canvas: &mut Canvas) {
        let depth = |p: Vec3| p[0] + p[1] + p[2];
        let cubes = self.cubes.iter().map(|c| (depth(c.center), Ok(c)));
        let sprites = self.sprites.iter().map(|p| (depth(p.foot) + SPRITE_LEAD, Err(p)));
        let mut order: Vec<(f32, Result<&Cube, &Placed>)> = cubes.chain(sprites).collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, item) in order {
            match item {
                Ok(cube) => {
                    let at = iso.project([cube.center[0] - 0.5, cube.center[1] - 0.5, cube.center[2] - 0.5]);
                    canvas.stamp(at, cube.color, cube.pick, (depth(cube.center) + 0.5, iso.step.1));
                }
                Err(placed) => canvas.paint(iso.project(placed.foot), placed),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAM: Iso = Iso { origin: (206.0, 66.0), step: (4.0, 2.0), rise: 4.0 };

    #[test]
    fn projection_matches_the_axes() {
        assert_eq!(CAM.project([0.0, 0.0, 0.0]), (206, 66));
        assert_eq!(CAM.project([1.0, 0.0, 0.0]), (210, 68));
        assert_eq!(CAM.project([0.0, 1.0, 0.0]), (206, 62));
    }

    #[test]
    fn nearer_voxel_covers_the_farther_one() {
        // (1, 1, 1) lands on exactly the same pixels as (0, 0, 0), and its sum is larger, so it is nearer.
        let mut scene = Scene::new();
        scene.add_cell([0.0, 0.0, 0.0], [255, 0, 0], Some(Pick { object: 0, cell: (0, 0, 0) }));
        scene.add_cell([1.0, 1.0, 1.0], [0, 0, 255], Some(Pick { object: 1, cell: (1, 1, 1) }));
        let mut canvas = Canvas::new(420, 260);
        canvas.clear([0, 0, 0]);
        scene.draw(&CAM, &mut canvas);
        let (px, py) = (210, 68); // the lit top-middle pixel of the block
        let p = (py * 420 + px) * 4;
        assert_eq!(&canvas.rgba[p..p + 3], &[0, 0, 255]);
        assert_eq!(canvas.pick_at(px, py), Some(Pick { object: 1, cell: (1, 1, 1) }));
    }

    #[test]
    fn background_has_no_pick() {
        let canvas = Canvas::new(10, 10);
        assert_eq!(canvas.pick_at(3, 3), None);
        assert_eq!(canvas.pick_at(99, 99), None);
    }

    #[test]
    fn a_sprite_stands_on_its_foot_and_can_be_picked() {
        let art = Arc::new(Sprite::from_art(&["#.", "##"], |c| (c == '#').then_some(0xff0000)));
        let pick = Some(Pick { object: 7, cell: (0, 0, 0) });
        let mut scene = Scene::new();
        scene.add_cell([0.0, -1.0, 0.0], [0, 255, 0], None); // the ground under it
        scene.add_sprite([0.5, 0.0, 0.5], art, 4, pick);
        let mut canvas = Canvas::new(420, 260);
        scene.draw(&CAM, &mut canvas);
        let (x, y) = CAM.project([0.5, 0.0, 0.5]);
        let (x, y) = ((x + 4) as usize, (y + 4) as usize);
        assert_eq!(canvas.pick_at(x - 2, y - 2), pick); // bottom left of the art
        assert_eq!(canvas.pick_at(x - 2, y - 6), pick); // top left
        assert_ne!(canvas.pick_at(x + 2, y - 6), pick); // the see-through corner
    }
}
