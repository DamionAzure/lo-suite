//! The scene: a camera, meshes and materials, nodes that place them (with parents), lights, sky and fog.
use crate::math::*;
use crate::mesh::Mesh;
use crate::texture::Texture;
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub pos: Vec3,
    /// Turn about +Y (positive turns left), then pitch about the camera's right (positive looks up).
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    /// Vertical field of view in radians.
    pub fov: f32,
    pub near: f32,
    pub far: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Camera { pos: Vec3::ZERO, yaw: 0.0, pitch: 0.0, roll: 0.0, fov: 70f32.to_radians(), near: 0.1, far: 200.0 }
    }
}

impl Camera {
    pub fn rotation(&self) -> Quat {
        Quat::euler(self.yaw, self.pitch, self.roll)
    }
    pub fn forward(&self) -> Vec3 {
        self.rotation().rotate(-Vec3::Z)
    }
    pub fn right(&self) -> Vec3 {
        self.rotation().rotate(Vec3::X)
    }
    pub fn up(&self) -> Vec3 {
        self.rotation().rotate(Vec3::Y)
    }
    /// World to camera space.
    pub fn view(&self) -> Mat4 {
        Mat4::from_quat(self.rotation().conj()) * Mat4::translation(-self.pos)
    }
    pub fn projection(&self, aspect: f32) -> Mat4 {
        Mat4::perspective(self.fov, aspect, self.near, self.far)
    }
    /// Turn to face `target` (keeps roll).
    pub fn look_at(&mut self, target: Vec3) {
        let d = (target - self.pos).norm();
        self.yaw = (-d.x).atan2(-d.z);
        self.pitch = d.y.clamp(-1.0, 1.0).asin();
    }
    /// The direction of the ray through a pixel (`x`, `y` in 0..1 from the top left).
    pub fn ray(&self, x: f32, y: f32, aspect: f32) -> Vec3 {
        let t = (self.fov * 0.5).tan();
        let (sx, sy) = ((x * 2.0 - 1.0) * t * aspect, (1.0 - y * 2.0) * t);
        self.rotation().rotate(v3(sx, sy, -1.0)).norm()
    }
}

#[derive(Clone, Debug)]
pub struct Material {
    pub color: [f32; 3],
    pub texture: Option<Arc<Texture>>,
    /// Added after lighting (glowing things).
    pub emissive: [f32; 3],
    /// Ignore lights and draw the plain colour.
    pub unlit: bool,
    pub double_sided: bool,
    /// Blinn-Phong highlight power (0 = none) and strength.
    pub shininess: f32,
    pub specular: f32,
    /// Texels with alpha below this are not drawn (fences, leaves, pixel-art holes).
    pub alpha_cut: f32,
    /// Opacity: 1 is solid, less is see-through (drawn after solid things, far to near, blending with what is behind).
    pub alpha: f32,
    /// See-through surfaces turn more solid when seen at a glancing angle (water, glass).
    pub fresnel: bool,
    /// A tangent-space normal map (needs tangents on the mesh: `Mesh::compute_tangents`) and how strongly it bends
    /// the surface (1 = as drawn, 0 = flat). Green up, as glTF and OpenGL expect.
    pub normal_map: Option<Arc<Texture>>,
    pub normal_scale: f32,
}

impl Default for Material {
    fn default() -> Self {
        Material { color: [0.8; 3], texture: None, emissive: [0.0; 3], unlit: false, double_sided: false, shininess: 0.0, specular: 0.0, alpha_cut: 0.5, alpha: 1.0, fresnel: false, normal_map: None, normal_scale: 1.0 }
    }
}

impl Material {
    pub fn color(r: f32, g: f32, b: f32) -> Material {
        Material { color: [r, g, b], ..Default::default() }
    }
    pub fn textured(t: Texture) -> Material {
        Material { color: [1.0; 3], texture: Some(Arc::new(t)), ..Default::default() }
    }
    pub fn glow(r: f32, g: f32, b: f32) -> Material {
        Material { color: [r, g, b], emissive: [r, g, b], unlit: true, ..Default::default() }
    }
    /// Water or glass: a tint you can see through, with sun glints and more reflection at glancing angles.
    pub fn water(r: f32, g: f32, b: f32, alpha: f32) -> Material {
        Material { color: [r, g, b], alpha, fresnel: true, double_sided: true, shininess: 96.0, specular: 1.0, ..Default::default() }
    }
    /// Add a normal map (its texels are the surface direction, not colours; it is used as is).
    pub fn with_normal_map(mut self, map: Texture, scale: f32) -> Material {
        let mut map = map;
        map.bilinear = true;
        self.normal_map = Some(Arc::new(map));
        self.normal_scale = scale;
        self
    }
    pub fn with_alpha(mut self, alpha: f32) -> Material {
        self.alpha = alpha;
        self
    }
    pub fn shiny(mut self, power: f32, strength: f32) -> Material {
        self.shininess = power;
        self.specular = strength;
        self
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Light {
    /// Parallel light travelling along `dir`.
    Directional { dir: Vec3, color: [f32; 3] },
    /// A point light that fades out at `range`.
    Point { pos: Vec3, color: [f32; 3], range: f32 },
}

#[derive(Clone, Copy, Debug)]
pub struct Sky {
    pub zenith: [f32; 3],
    pub horizon: [f32; 3],
    pub ground: [f32; 3],
    /// Direction towards the sun for the glow in the sky (zero for none).
    pub sun: Vec3,
}

impl Default for Sky {
    fn default() -> Self {
        Sky { zenith: [0.25, 0.45, 0.85], horizon: [0.8, 0.88, 0.95], ground: [0.3, 0.28, 0.25], sun: Vec3::ZERO }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Fog {
    pub color: [f32; 3],
    /// Distance where it starts and where it is total.
    pub start: f32,
    pub end: f32,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    pub mesh: usize,
    pub material: usize,
    pub pos: Vec3,
    pub rot: Quat,
    pub scale: Vec3,
    pub parent: Option<usize>,
    pub visible: bool,
    /// Walkers and ray casts hit it.
    pub solid: bool,
    /// Turn about Y each frame (see `Scene::face_camera`) to face the camera, like a pixel-art sprite.
    pub billboard: bool,
    /// Whether it blocks light when shadows are on (see `shadow`).
    pub casts_shadow: bool,
}

impl Node {
    pub fn new(name: &str, mesh: usize, material: usize) -> Node {
        Node { name: name.into(), mesh, material, pos: Vec3::ZERO, rot: Quat::IDENTITY, scale: v3(1.0, 1.0, 1.0), parent: None, visible: true, solid: false, billboard: false, casts_shadow: true }
    }
    pub fn at(mut self, p: Vec3) -> Node {
        self.pos = p;
        self
    }
    pub fn solid(mut self) -> Node {
        self.solid = true;
        self
    }
    /// Leave this node out of shadow maps.
    pub fn no_shadow(mut self) -> Node {
        self.casts_shadow = false;
        self
    }
    pub fn scaled(mut self, s: Vec3) -> Node {
        self.scale = s;
        self
    }
    pub fn rotated(mut self, q: Quat) -> Node {
        self.rot = q;
        self
    }
    pub fn child_of(mut self, p: usize) -> Node {
        self.parent = Some(p);
        self
    }
}

#[derive(Clone, Debug)]
pub struct Scene {
    pub camera: Camera,
    pub meshes: Vec<Mesh>,
    pub materials: Vec<Material>,
    pub nodes: Vec<Node>,
    pub lights: Vec<Light>,
    pub ambient: [f32; 3],
    pub sky: Sky,
    pub fog: Option<Fog>,
    /// Height of the water surface, set by `add_water` (bodies and the camera use it to wade, swim and tint the view).
    pub water_level: Option<f32>,
    /// Waves on the water (see `water`); `animate_water` moves the surface mesh to match.
    pub waves: Option<crate::water::Waves>,
    /// Time the water was last animated to, in seconds.
    pub wave_time: f32,
    pub water_node: Option<usize>,
    /// Shadow maps for the lights; off by default.
    pub shadows: crate::shadow::ShadowSettings,
}

impl Default for Scene {
    fn default() -> Self {
        Scene { camera: Camera::default(), meshes: vec![], materials: vec![], nodes: vec![], lights: vec![], ambient: [0.25; 3], sky: Sky::default(), fog: None, water_level: None, waves: None, wave_time: 0.0, water_node: None, shadows: Default::default() }
    }
}

impl Scene {
    pub fn add_mesh(&mut self, m: Mesh) -> usize {
        self.meshes.push(m);
        self.meshes.len() - 1
    }
    pub fn add_material(&mut self, m: Material) -> usize {
        self.materials.push(m);
        self.materials.len() - 1
    }
    pub fn add_node(&mut self, n: Node) -> usize {
        self.nodes.push(n);
        self.nodes.len() - 1
    }
    /// A flat sheet of water at height `level`, `size` metres across, centred on (x, z) = (0, 0). Pass the same
    /// level to `Walker::water` so bodies wade and swim in it. Returns the node.
    pub fn add_water(&mut self, level: f32, size: f32, tint: [f32; 3], alpha: f32) -> usize {
        let mesh = self.add_mesh(Mesh::plane(size, size, 1, 1));
        let mat = self.add_material(Material::water(tint[0], tint[1], tint[2], alpha));
        self.water_level = Some(level);
        self.add_node(Node::new("water", mesh, mat).at(v3(0.0, level, 0.0)))
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.name == name)
    }

    /// Add a pixel-art picture as an upright, see-through, camera-facing sprite standing at `pos` (its feet),
    /// `height` units tall. Returns the node index.
    pub fn add_sprite(&mut self, art: &cstlo::art::SpriteArt, frame: usize, pos: Vec3, height: f32) -> usize {
        let w = height * art.w as f32 / art.h.max(1) as f32;
        let mesh = self.add_mesh(Mesh::sprite_quad(w, height));
        let mat = self.add_material(Material { double_sided: true, unlit: false, ..Material::textured(Texture::from_art(art, frame)) });
        let mut n = Node::new(&art.name, mesh, mat).at(pos);
        n.billboard = true;
        self.add_node(n)
    }

    /// Turn every billboard node to face the camera (call once per frame before rendering).
    pub fn face_camera(&mut self) {
        let c = self.camera.pos;
        for i in 0..self.nodes.len() {
            if !self.nodes[i].billboard {
                continue;
            }
            let wp = self.world_matrix(i).point(Vec3::ZERO);
            let d = c - wp;
            if d.x * d.x + d.z * d.z > 1e-8 {
                self.nodes[i].rot = Quat::axis_angle(Vec3::Y, d.x.atan2(d.z));
            }
        }
    }

    /// The matrix that places a node in the world, through its chain of parents.
    pub fn world_matrix(&self, i: usize) -> Mat4 {
        let n = &self.nodes[i];
        let local = Mat4::trs(n.pos, n.rot, n.scale);
        match n.parent {
            Some(p) if p != i && p < self.nodes.len() => self.world_matrix(p) * local,
            _ => local,
        }
    }

    /// Whether a node and all its parents are visible.
    pub fn is_visible(&self, i: usize) -> bool {
        let n = &self.nodes[i];
        n.visible && n.parent.map_or(true, |p| p == i || p >= self.nodes.len() || self.is_visible(p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_camera_looks_down_minus_z_and_turns_left_with_positive_yaw() {
        let mut c = Camera::default();
        assert!((c.forward() - v3(0.0, 0.0, -1.0)).len() < 1e-5);
        c.yaw = std::f32::consts::FRAC_PI_2;
        assert!((c.forward() - v3(-1.0, 0.0, 0.0)).len() < 1e-5);
        c.yaw = 0.0;
        c.pitch = 0.5;
        assert!(c.forward().y > 0.4, "positive pitch looks up");
    }

    #[test]
    fn view_matrix_puts_the_camera_at_the_origin_and_the_target_ahead() {
        let mut c = Camera { pos: v3(3.0, 2.0, 5.0), ..Default::default() };
        c.look_at(v3(0.0, 0.0, 0.0));
        let v = c.view();
        assert!(v.point(c.pos).len() < 1e-4);
        let t = v.point(Vec3::ZERO);
        assert!(t.x.abs() < 1e-3 && t.y.abs() < 1e-3 && t.z < -1.0, "{t:?}");
    }

    #[test]
    fn rays_through_the_middle_follow_the_view_and_the_corners_spread_by_the_fov() {
        let c = Camera { yaw: 0.3, pitch: -0.2, ..Default::default() };
        assert!((c.ray(0.5, 0.5, 1.7) - c.forward()).len() < 1e-5);
        let top = Camera::default().ray(0.5, 0.0, 1.0);
        assert!((top.y.atan2(-top.z) - 35f32.to_radians()).abs() < 1e-4);
    }

    #[test]
    fn sprites_stand_on_their_feet_and_turn_to_face_the_camera() {
        let mut art = cstlo::art::SpriteArt::new("t", 2, 4);
        art.frames[0].px = vec![Some(1); 8];
        let mut s = Scene::default();
        let i = s.add_sprite(&art, 0, v3(3.0, 0.0, 0.0), 2.0);
        s.camera.pos = v3(3.0, 1.0, 10.0);
        s.face_camera();
        let m = s.world_matrix(i);
        let n = m.dir(Vec3::Z);
        assert!((n - Vec3::Z).len() < 1e-4, "faces +z towards the camera: {n:?}");
        s.camera.pos = v3(13.0, 1.0, 0.0);
        s.face_camera();
        let n = s.world_matrix(i).dir(Vec3::Z);
        assert!((n - Vec3::X).len() < 1e-4, "{n:?}");
        let top = s.world_matrix(i).point(v3(0.0, 2.0, 0.0));
        assert!((top - v3(3.0, 2.0, 0.0)).len() < 1e-4, "feet at the node origin, 2 tall");
    }

    #[test]
    fn children_follow_their_parents() {
        let mut s = Scene::default();
        let m = s.add_mesh(Mesh::cube(1.0));
        let mat = s.add_material(Material::default());
        let a = s.add_node(Node::new("a", m, mat).at(v3(10.0, 0.0, 0.0)).rotated(Quat::axis_angle(Vec3::Y, std::f32::consts::FRAC_PI_2)));
        let b = s.add_node(Node::new("b", m, mat).at(v3(0.0, 0.0, -2.0)).child_of(a));
        let p = s.world_matrix(b).point(Vec3::ZERO);
        assert!((p - v3(8.0, 0.0, 0.0)).len() < 1e-4, "{p:?}");
        s.nodes[a].visible = false;
        assert!(!s.is_visible(b));
        assert_eq!(s.find("b"), Some(b));
    }
}
