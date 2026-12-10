//! Gizmos: immediate-mode debug drawing, in the spirit of Bevy's. Collect lines, boxes, circles, spheres, arrows
//! and axes each frame, then draw them over the picture with `Renderer::render_with_gizmos`. Lines are hidden by
//! solid things in front of them unless `xray` is on.

use crate::math::*;
use crate::physics::Walker;
use crate::scene::*;

#[derive(Clone, Copy, Debug)]
pub struct GizmoLine {
    pub a: Vec3,
    pub b: Vec3,
    /// sRGB-ish, 0..1 per channel.
    pub color: [f32; 3],
}

#[derive(Clone, Debug, Default)]
pub struct Gizmos {
    pub lines: Vec<GizmoLine>,
    /// Draw through solid surfaces instead of being hidden by them.
    pub xray: bool,
}

pub const RED: [f32; 3] = [1.0, 0.25, 0.2];
pub const GREEN: [f32; 3] = [0.3, 0.95, 0.3];
pub const BLUE: [f32; 3] = [0.3, 0.5, 1.0];
pub const YELLOW: [f32; 3] = [1.0, 0.9, 0.2];
pub const CYAN: [f32; 3] = [0.2, 0.95, 0.95];
pub const WHITE: [f32; 3] = [1.0, 1.0, 1.0];

impl Gizmos {
    pub fn new() -> Gizmos {
        Gizmos::default()
    }
    /// Forget everything drawn so far (call at the start of each frame).
    pub fn clear(&mut self) {
        self.lines.clear();
    }
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub fn line(&mut self, a: Vec3, b: Vec3, color: [f32; 3]) {
        self.lines.push(GizmoLine { a, b, color });
    }
    /// A line from `origin` along `dir` (its length is how long the line is).
    pub fn ray(&mut self, origin: Vec3, dir: Vec3, color: [f32; 3]) {
        self.line(origin, origin + dir, color);
    }
    /// A line with a small arrowhead at `to`.
    pub fn arrow(&mut self, from: Vec3, to: Vec3, color: [f32; 3]) {
        self.line(from, to, color);
        let d = to - from;
        let len = d.len();
        if len < 1e-6 {
            return;
        }
        let dir = d / len;
        let helper = if dir.y.abs() > 0.9 { Vec3::X } else { Vec3::Y };
        let side = dir.cross(helper).norm();
        let up = dir.cross(side);
        let head = len * 0.2;
        for s in [side, -side, up, -up] {
            self.line(to, to - dir * head + s * head * 0.4, color);
        }
    }
    /// Red, green and blue lines for the x, y and z axes of a transform.
    pub fn axes(&mut self, m: &Mat4, length: f32) {
        let o = m.point(Vec3::ZERO);
        self.line(o, m.point(Vec3::X * length), RED);
        self.line(o, m.point(Vec3::Y * length), GREEN);
        self.line(o, m.point(Vec3::Z * length), BLUE);
    }
    /// A small three-way cross marking a point.
    pub fn cross(&mut self, p: Vec3, size: f32, color: [f32; 3]) {
        for a in [Vec3::X, Vec3::Y, Vec3::Z] {
            self.line(p - a * size, p + a * size, color);
        }
    }
    /// A box with sides parallel to the axes.
    pub fn aabb(&mut self, lo: Vec3, hi: Vec3, color: [f32; 3]) {
        let c = |x: bool, y: bool, z: bool| v3(if x { hi.x } else { lo.x }, if y { hi.y } else { lo.y }, if z { hi.z } else { lo.z });
        self.box_corners([c(false, false, false), c(true, false, false), c(true, false, true), c(false, false, true), c(false, true, false), c(true, true, false), c(true, true, true), c(false, true, true)], color);
    }
    /// A box from its 8 corners: the bottom four in order, then the top four above them in the same order.
    pub fn box_corners(&mut self, c: [Vec3; 8], color: [f32; 3]) {
        for i in 0..4 {
            self.line(c[i], c[(i + 1) % 4], color);
            self.line(c[4 + i], c[4 + (i + 1) % 4], color);
            self.line(c[i], c[4 + i], color);
        }
    }
    /// A circle around `centre`, in the plane whose normal is `normal`.
    pub fn circle(&mut self, centre: Vec3, normal: Vec3, radius: f32, color: [f32; 3]) {
        let n = normal.norm();
        let helper = if n.y.abs() > 0.9 { Vec3::X } else { Vec3::Y };
        let u = n.cross(helper).norm();
        let v = n.cross(u);
        let steps = 32;
        let at = |i: usize| {
            let a = i as f32 / steps as f32 * std::f32::consts::TAU;
            centre + (u * a.cos() + v * a.sin()) * radius
        };
        for i in 0..steps {
            self.line(at(i), at(i + 1), color);
        }
    }
    /// A sphere drawn as three great circles.
    pub fn sphere(&mut self, centre: Vec3, radius: f32, color: [f32; 3]) {
        for n in [Vec3::X, Vec3::Y, Vec3::Z] {
            self.circle(centre, n, radius, color);
        }
    }
    /// A flat grid on the XZ plane at `centre`'s height, `cells` squares each way, `spacing` metres apart.
    pub fn grid(&mut self, centre: Vec3, cells: usize, spacing: f32, color: [f32; 3]) {
        let half = cells as f32 * spacing * 0.5;
        for i in 0..=cells {
            let o = -half + i as f32 * spacing;
            self.line(centre + v3(o, 0.0, -half), centre + v3(o, 0.0, half), color);
            self.line(centre + v3(-half, 0.0, o), centre + v3(half, 0.0, o), color);
        }
    }

    /// The box around a node's mesh, turned and scaled with the node.
    pub fn node_bounds(&mut self, scene: &Scene, node: usize, color: [f32; 3]) {
        let Some(n) = scene.nodes.get(node) else { return };
        let Some(mesh) = scene.meshes.get(n.mesh) else { return };
        if mesh.vertices.is_empty() {
            return;
        }
        let (lo, hi) = mesh.bounds();
        let m = scene.world_matrix(node);
        let c = |x: bool, y: bool, z: bool| m.point(v3(if x { hi.x } else { lo.x }, if y { hi.y } else { lo.y }, if z { hi.z } else { lo.z }));
        self.box_corners([c(false, false, false), c(true, false, false), c(true, false, true), c(false, false, true), c(false, true, false), c(true, true, false), c(true, true, true), c(false, true, true)], color);
    }
    /// Boxes around every visible node (`only_solid`: just the ones walkers collide with).
    pub fn all_bounds(&mut self, scene: &Scene, only_solid: bool) {
        for i in 0..scene.nodes.len() {
            if scene.is_visible(i) && (!only_solid || scene.nodes[i].solid) {
                self.node_bounds(scene, i, if scene.nodes[i].solid { GREEN } else { CYAN });
            }
        }
    }
    /// Where the lights are: a cross and a ring for the reach of each point light, an arrow for the sun.
    pub fn lights(&mut self, scene: &Scene) {
        for l in &scene.lights {
            match *l {
                Light::Point { pos, color, range } => {
                    self.cross(pos, 0.25, color.map(|c| c.max(0.3)));
                    self.circle(pos, Vec3::Y, range, color.map(|c| c.max(0.3) * 0.7));
                }
                Light::Directional { dir, color } => {
                    let from = scene.camera.pos + scene.camera.forward() * 4.0 - dir.norm() * 3.0;
                    self.arrow(from, from + dir.norm() * 3.0, color.map(|c| c.max(0.3)));
                }
            }
        }
    }
    /// The three spheres a `Walker` collides with.
    pub fn walker(&mut self, w: &Walker) {
        for (c, r) in w.collision_spheres() {
            self.sphere(c, r, YELLOW);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_make_the_lines_they_should() {
        let mut g = Gizmos::new();
        g.aabb(Vec3::ZERO, v3(1.0, 2.0, 3.0), WHITE);
        assert_eq!(g.lines.len(), 12);
        // every box edge is along one axis and the right length
        let lens: Vec<f32> = g.lines.iter().map(|l| (l.b - l.a).len()).collect();
        assert_eq!(lens.iter().filter(|l| (**l - 1.0).abs() < 1e-5).count(), 4);
        assert_eq!(lens.iter().filter(|l| (**l - 2.0).abs() < 1e-5).count(), 4);
        assert_eq!(lens.iter().filter(|l| (**l - 3.0).abs() < 1e-5).count(), 4);
        g.clear();
        assert!(g.is_empty());
        g.circle(v3(1.0, 1.0, 1.0), Vec3::Y, 2.0, RED);
        assert_eq!(g.lines.len(), 32);
        assert!(g.lines.iter().all(|l| (l.a - v3(1.0, 1.0, 1.0)).len() > 1.999 && (l.a.y - 1.0).abs() < 1e-5), "on the circle, in the plane");
        g.clear();
        g.sphere(Vec3::ZERO, 1.5, RED);
        assert!(g.lines.iter().all(|l| (l.a.len() - 1.5).abs() < 1e-4 && (l.b.len() - 1.5).abs() < 1e-4));
        g.clear();
        g.grid(Vec3::ZERO, 4, 1.0, WHITE);
        assert_eq!(g.lines.len(), 10);
        g.clear();
        g.arrow(Vec3::ZERO, v3(0.0, 5.0, 0.0), RED);
        assert_eq!(g.lines.len(), 5);
        g.clear();
        g.arrow(Vec3::ZERO, Vec3::ZERO, RED);
        assert_eq!(g.lines.len(), 1, "a zero-length arrow is just a point, with no head and no NaNs");
        g.clear();
        g.axes(&Mat4::translation(v3(1.0, 0.0, 0.0)), 2.0);
        assert_eq!(g.lines[0].b, v3(3.0, 0.0, 0.0));
    }

    #[test]
    fn node_bounds_follow_the_node() {
        let mut s = Scene::default();
        let m = s.add_mesh(crate::mesh::Mesh::cuboid(2.0, 2.0, 2.0));
        let mat = s.add_material(Material::default());
        let n = s.add_node(Node::new("b", m, mat).at(v3(10.0, 0.0, 0.0)).scaled(v3(2.0, 1.0, 1.0)));
        let mut g = Gizmos::new();
        g.node_bounds(&s, n, GREEN);
        assert_eq!(g.lines.len(), 12);
        let xs: Vec<f32> = g.lines.iter().flat_map(|l| [l.a.x, l.b.x]).collect();
        let (lo, hi) = (xs.iter().cloned().fold(f32::MAX, f32::min), xs.iter().cloned().fold(f32::MIN, f32::max));
        assert!((lo - 8.0).abs() < 1e-4 && (hi - 12.0).abs() < 1e-4, "{lo}..{hi}");
        g.clear();
        g.node_bounds(&s, 99, GREEN);
        assert!(g.is_empty());
        s.nodes[n].solid = true;
        g.all_bounds(&s, true);
        assert_eq!(g.lines.len(), 12);
        s.nodes[n].solid = false;
        g.clear();
        g.all_bounds(&s, true);
        assert!(g.is_empty());
    }

    #[test]
    fn lights_and_walkers_have_gizmos() {
        let mut s = Scene::default();
        s.lights.push(Light::Point { pos: Vec3::ZERO, color: [1.0; 3], range: 3.0 });
        s.lights.push(Light::Directional { dir: v3(0.0, -1.0, 0.0), color: [1.0; 3] });
        let mut g = Gizmos::new();
        g.lights(&s);
        assert_eq!(g.lines.len(), 3 + 32 + 5);
        g.clear();
        g.walker(&Walker::new(Vec3::ZERO));
        assert_eq!(g.lines.len(), 3 * 3 * 32);
    }
}
