//! A text format for scenes: describe what is in the world and `load` builds it, instead of writing `add_*` calls.
//!
//! One statement per line, `key=value` options, `#` starts a comment, quotes keep spaces in paths. Vectors are
//! `x,y,z` with no spaces; colours are `r,g,b` from 0 to 1; angles are degrees; relative file names are looked up
//! beside the scene file.
//!
//! ```text
//! camera pos=0,1.7,8 look=0,1,0 fov=70
//! sky zenith=0.2,0.4,0.85 horizon=0.75,0.85,0.95 sun=0.5,0.45,0.4
//! ambient 0.35,0.35,0.42
//! fog color=0.7,0.8,0.9 start=30 end=100
//! shadows on distance=50
//! light sun dir=-0.4,-0.8,-0.3 color=1,0.95,0.85
//! light point pos=2,2.5,3 color=1,0.6,0.3 range=9
//!
//! material stone color=0.8,0.8,0.8 texture=bricks shininess=20
//! mesh floor plane 40 40
//! node ground mesh=floor material=stone solid
//! model hero file=hero.glb at=3,0,0 height=1.8 clip=run
//! sprite keeper file=keeper.png at=-2,0,0 height=1.7
//! water level=-1 size=120 tint=0.05,0.3,0.4 alpha=0.55 waves=calm
//! terrain land cols=129 rows=129 cell=1 seed=7 amplitude=6 wavelength=40
//! ```
//!
//! Statements: `camera`, `sky`, `ambient`, `fog`, `shadows`, `light sun|point`, `material`, `mesh`, `node`, `model`,
//! `sprite`, `water`, `terrain`. Mistakes (an unknown word, a bad number, a missing file, a name that was never
//! defined) are reported with the line they are on.

use crate::anim::Animator;
use crate::math::*;
use crate::mesh::Mesh;
use crate::model::Model;
use crate::scene::*;
use crate::terrain::Terrain;
use crate::texture::Texture;
use crate::water::Waves;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// What a scene file builds.
pub struct LoadedScene {
    pub scene: Scene,
    /// One per model that came with animation clips; call `update` on each every frame.
    pub animators: Vec<Animator>,
    /// Every file the scene read (for hot reloading).
    pub deps: Vec<PathBuf>,
    /// Things that were skipped but not wrong enough to stop (e.g. a model feature that is not supported).
    pub warnings: Vec<String>,
    /// Node indices by the name given in the file.
    pub nodes: HashMap<String, usize>,
}

/// Read and build a scene file. The file's own path is in `deps` too.
pub fn load(path: &Path) -> Result<LoadedScene, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut l = parse(&text, path.parent()).map_err(|e| format!("{}: {e}", path.display()))?;
    l.deps.push(path.to_path_buf());
    Ok(l)
}

/// Build a scene from text. `base` is where relative file names are looked up.
pub fn parse(text: &str, base: Option<&Path>) -> Result<LoadedScene, String> {
    let mut b = Builder { scene: Scene::default(), base: base.map(Path::to_path_buf), meshes: HashMap::new(), materials: HashMap::new(), nodes: HashMap::new(), animators: vec![], deps: vec![], warnings: vec![], default_material: None };
    for (i, raw) in text.lines().enumerate() {
        let tokens = tokenize(raw).map_err(|e| format!("line {}: {e}", i + 1))?;
        let Some((kw, rest)) = tokens.split_first() else { continue };
        let args = Args::new(rest);
        b.statement(kw, args).map_err(|e| format!("line {}: {e}", i + 1))?;
    }
    Ok(LoadedScene { scene: b.scene, animators: b.animators, deps: b.deps, warnings: b.warnings, nodes: b.nodes })
}

/// Split a line into words; quotes group, `#` outside quotes starts a comment.
fn tokenize(line: &str) -> Result<Vec<String>, String> {
    let mut out = vec![];
    let (mut cur, mut in_q, mut has) = (String::new(), false, false);
    for c in line.chars() {
        match c {
            '"' => {
                in_q = !in_q;
                has = true;
            }
            '#' if !in_q => break,
            c if c.is_whitespace() && !in_q => {
                if has {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            c => {
                cur.push(c);
                has = true;
            }
        }
    }
    if in_q {
        return Err("a quote is never closed".into());
    }
    if has {
        out.push(cur);
    }
    Ok(out)
}

struct Args {
    pos: Vec<String>,
    kv: Vec<(String, String)>,
}

impl Args {
    fn new(tokens: &[String]) -> Args {
        let (mut pos, mut kv) = (vec![], vec![]);
        for t in tokens {
            match t.split_once('=') {
                Some((k, v)) if !k.is_empty() => kv.push((k.to_ascii_lowercase(), v.to_string())),
                _ => pos.push(t.clone()),
            }
        }
        Args { pos, kv }
    }
    fn take(&mut self, key: &str) -> Option<String> {
        let i = self.kv.iter().position(|(k, _)| k == key)?;
        Some(self.kv.remove(i).1)
    }
    fn flag(&mut self, name: &str) -> bool {
        match self.pos.iter().position(|p| p.eq_ignore_ascii_case(name)) {
            Some(i) => {
                self.pos.remove(i);
                true
            }
            None => false,
        }
    }
    fn word(&mut self) -> Option<String> {
        if self.pos.is_empty() { None } else { Some(self.pos.remove(0)) }
    }
    fn f32(&mut self, key: &str) -> Result<Option<f32>, String> {
        self.take(key).map(|v| num(key, &v)).transpose()
    }
    fn usize(&mut self, key: &str) -> Result<Option<usize>, String> {
        self.take(key).map(|v| v.parse::<usize>().map_err(|_| format!("`{key}` wants a whole number, got `{v}`"))).transpose()
    }
    fn vec3(&mut self, key: &str) -> Result<Option<Vec3>, String> {
        self.take(key).map(|v| list(key, &v, 3).map(|a| v3(a[0], a[1], a[2]))).transpose()
    }
    /// Three values, or one that is used for all three.
    fn rgb(&mut self, key: &str) -> Result<Option<[f32; 3]>, String> {
        self.take(key).map(|v| {
            let n = v.split(',').count();
            if n == 1 {
                num(key, &v).map(|x| [x; 3])
            } else {
                list(key, &v, 3).map(|a| [a[0], a[1], a[2]])
            }
        }).transpose()
    }
    fn on_off(&mut self) -> Result<bool, String> {
        match self.word().as_deref() {
            Some("on") | Some("true") | Some("yes") => Ok(true),
            Some("off") | Some("false") | Some("no") => Ok(false),
            other => Err(format!("expected `on` or `off`, got `{}`", other.unwrap_or("nothing"))),
        }
    }
    /// Remaining positional words as numbers.
    fn numbers(&mut self, what: &str) -> Result<Vec<f32>, String> {
        std::mem::take(&mut self.pos).iter().map(|p| num(what, p)).collect()
    }
    fn finish(self, what: &str) -> Result<(), String> {
        if let Some(p) = self.pos.first() {
            return Err(format!("`{what}`: I do not know what `{p}` means here"));
        }
        if let Some((k, _)) = self.kv.first() {
            return Err(format!("`{what}` has no option `{k}`"));
        }
        Ok(())
    }
}

fn num(key: &str, v: &str) -> Result<f32, String> {
    v.trim().parse::<f32>().ok().filter(|x| x.is_finite()).ok_or_else(|| format!("`{key}` wants a number, got `{v}`"))
}

fn list(key: &str, v: &str, n: usize) -> Result<Vec<f32>, String> {
    let parts: Vec<&str> = v.split(',').collect();
    if parts.len() != n {
        return Err(format!("`{key}` wants {n} numbers separated by commas (like 1,2,3), got `{v}`"));
    }
    parts.iter().map(|p| num(key, p)).collect()
}

struct Builder {
    scene: Scene,
    base: Option<PathBuf>,
    meshes: HashMap<String, usize>,
    materials: HashMap<String, usize>,
    nodes: HashMap<String, usize>,
    animators: Vec<Animator>,
    deps: Vec<PathBuf>,
    warnings: Vec<String>,
    default_material: Option<usize>,
}

impl Builder {
    fn path(&mut self, file: &str) -> PathBuf {
        let p = Path::new(file);
        let full = match (&self.base, p.is_relative()) {
            (Some(b), true) => b.join(p),
            _ => p.to_path_buf(),
        };
        self.deps.push(full.clone());
        full
    }

    fn read(&mut self, file: &str) -> Result<Vec<u8>, String> {
        let p = self.path(file);
        std::fs::read(&p).map_err(|e| format!("cannot read `{file}`: {e}"))
    }

    fn statement(&mut self, kw: &str, mut a: Args) -> Result<(), String> {
        match kw.to_ascii_lowercase().as_str() {
            "camera" => {
                let c = &mut self.scene.camera;
                if let Some(p) = a.vec3("pos")? {
                    c.pos = p;
                }
                if let Some(f) = a.f32("fov")? {
                    c.fov = f.to_radians();
                }
                if let Some(f) = a.f32("near")? {
                    c.near = f;
                }
                if let Some(f) = a.f32("far")? {
                    c.far = f;
                }
                if let Some(y) = a.f32("yaw")? {
                    c.yaw = y.to_radians();
                }
                if let Some(p) = a.f32("pitch")? {
                    c.pitch = p.to_radians();
                }
                if let Some(t) = a.vec3("look")? {
                    if (t - c.pos).len() < 1e-6 {
                        return Err("`look` is where the camera already is".into());
                    }
                    c.look_at(t);
                }
                a.finish("camera")
            }
            "sky" => {
                let mut s = self.scene.sky;
                if let Some(v) = a.rgb("zenith")? {
                    s.zenith = v;
                }
                if let Some(v) = a.rgb("horizon")? {
                    s.horizon = v;
                }
                if let Some(v) = a.rgb("ground")? {
                    s.ground = v;
                }
                if let Some(v) = a.vec3("sun")? {
                    s.sun = v;
                }
                self.scene.sky = s;
                a.finish("sky")
            }
            "ambient" => {
                let w = a.word();
                let vals: Vec<f32> = match &w {
                    Some(w) => w.split(',').map(|p| num("ambient", p)).collect::<Result<_, _>>()?,
                    None => return Err("`ambient` wants a colour, like `ambient 0.3,0.3,0.4`".into()),
                };
                self.scene.ambient = match vals.len() {
                    1 => [vals[0]; 3],
                    3 => [vals[0], vals[1], vals[2]],
                    _ => return Err("`ambient` wants 1 or 3 numbers".into()),
                };
                a.finish("ambient")
            }
            "fog" => {
                let mut f = Fog { color: [0.6, 0.65, 0.75], start: 20.0, end: 80.0 };
                if let Some(v) = a.rgb("color")? {
                    f.color = v;
                }
                if let Some(v) = a.f32("start")? {
                    f.start = v;
                }
                if let Some(v) = a.f32("end")? {
                    f.end = v;
                }
                if f.end <= f.start {
                    return Err("fog `end` must be farther than `start`".into());
                }
                self.scene.fog = Some(f);
                a.finish("fog")
            }
            "shadows" => {
                let on = a.on_off()?;
                let s = &mut self.scene.shadows;
                s.enabled = on;
                if let Some(v) = a.usize("size")? {
                    s.sun_size = v;
                }
                if let Some(v) = a.f32("distance")? {
                    s.distance = v;
                }
                if let Some(v) = a.usize("points")? {
                    s.point_lights = v;
                }
                if let Some(v) = a.usize("point_size")? {
                    s.point_size = v;
                }
                a.finish("shadows")
            }
            "light" => {
                let kind = a.word().ok_or("`light` wants `sun` or `point`")?;
                let k = a.f32("intensity")?.unwrap_or(1.0);
                let color = a.rgb("color")?.unwrap_or([1.0; 3]).map(|c| c * k);
                match kind.as_str() {
                    "sun" | "directional" => {
                        let dir = a.vec3("dir")?.ok_or("a sun needs `dir=x,y,z` (the way its light travels)")?;
                        if dir.len() < 1e-6 {
                            return Err("a sun's `dir` cannot be 0,0,0".into());
                        }
                        self.scene.lights.push(Light::Directional { dir, color });
                    }
                    "point" => {
                        let pos = a.vec3("pos")?.ok_or("a point light needs `pos=x,y,z`")?;
                        let range = a.f32("range")?.unwrap_or(10.0);
                        if range <= 0.0 {
                            return Err("a point light's `range` must be above 0".into());
                        }
                        self.scene.lights.push(Light::Point { pos, color, range });
                    }
                    other => return Err(format!("`light {other}`: expected `sun` or `point`")),
                }
                a.finish("light")
            }
            "material" => self.material(a),
            "mesh" => self.mesh(a),
            "node" => self.node(a),
            "model" => self.model(a),
            "sprite" => self.sprite(a),
            "water" => {
                let level = a.f32("level")?.ok_or("`water` needs `level=`")?;
                let size = a.f32("size")?.unwrap_or(100.0);
                let tint = a.rgb("tint")?.unwrap_or([0.05, 0.3, 0.42]);
                let alpha = a.f32("alpha")?.unwrap_or(0.55);
                let grid = a.usize("grid")?.unwrap_or(64);
                match a.take("waves").as_deref().unwrap_or("none") {
                    "none" => {
                        self.scene.add_water(level, size, tint, alpha);
                    }
                    "calm" => {
                        self.scene.add_water_waves(level, size, tint, alpha, Waves::calm(), grid);
                    }
                    "rough" => {
                        self.scene.add_water_waves(level, size, tint, alpha, Waves::rough(), grid);
                    }
                    other => return Err(format!("`waves` is `none`, `calm` or `rough`, not `{other}`")),
                }
                a.finish("water")
            }
            "terrain" => {
                let name = a.word().ok_or("`terrain` wants a name")?;
                let cols = a.usize("cols")?.unwrap_or(129);
                let rows = a.usize("rows")?.unwrap_or(129);
                if !(2..=1025).contains(&cols) || !(2..=1025).contains(&rows) {
                    return Err("terrain `cols` and `rows` are between 2 and 1025".into());
                }
                let cell = a.f32("cell")?.unwrap_or(1.0);
                let seed = a.usize("seed")?.unwrap_or(1) as u32;
                let amp = a.f32("amplitude")?.unwrap_or(6.0);
                let wave = a.f32("wavelength")?.unwrap_or(40.0);
                let clearing = a.f32("clearing")?.unwrap_or(6.0);
                let mat = match a.take("material") {
                    Some(m) => self.material_named(&m)?,
                    None => self.scene.add_material(Material::color(1.0, 1.0, 1.0)),
                };
                let at = a.vec3("at")?.unwrap_or(Vec3::ZERO);
                a.finish("terrain")?;
                let t = Terrain::hills(cols, rows, cell, seed, amp, wave, clearing);
                let mesh = self.scene.add_mesh(t.mesh());
                let n = self.scene.add_node(Node::new(&name, mesh, mat).at(at).solid());
                self.nodes.insert(name, n);
                Ok(())
            }
            other => Err(format!("I do not know the statement `{other}` (try camera, sky, ambient, fog, shadows, light, material, mesh, node, model, sprite, water or terrain)")),
        }
    }

    fn material_named(&mut self, name: &str) -> Result<usize, String> {
        self.materials.get(name).copied().ok_or_else(|| format!("there is no material called `{name}` (define it with `material {name} ...` first)"))
    }

    fn material(&mut self, mut a: Args) -> Result<(), String> {
        let name = a.word().ok_or("`material` wants a name")?;
        let mut m = Material::default();
        if let Some(c) = a.rgb("color")? {
            m.color = c;
        }
        let smooth = a.take("filter");
        if let Some(t) = a.take("texture") {
            let tex = match t.as_str() {
                "checker" => Texture::checker(8, 16, [225, 225, 225], [70, 70, 80]),
                "bricks" => Texture::bricks(32, [170, 80, 60], [110, 105, 100]),
                file => {
                    let mut t = Texture::from_image(&self.read(file)?).map_err(|e| format!("texture `{file}`: {e}"))?;
                    t.bilinear = Texture::default_smoothing(t.w, t.h);
                    t
                }
            };
            let mut tex = tex;
            match smooth.as_deref() {
                Some("nearest") => tex.bilinear = false,
                Some("linear") => tex.bilinear = true,
                Some(o) => return Err(format!("`filter` is `nearest` or `linear`, not `{o}`")),
                None => {}
            }
            m.texture = Some(std::sync::Arc::new(tex));
            if a.kv.iter().all(|(k, _)| k != "color") && m.color == [0.8; 3] {
                m.color = [1.0; 3];
            }
        } else if smooth.is_some() {
            return Err("`filter` only makes sense with a `texture`".into());
        }
        let scale = a.f32("normal_scale")?.unwrap_or(1.0);
        if let Some(n) = a.take("normal") {
            let tex = Texture::from_image(&self.read(&n)?).map_err(|e| format!("normal map `{n}`: {e}"))?;
            m = m.with_normal_map(tex, scale);
        } else if let Some(b) = a.take("bump") {
            let strength = a.f32("bump_strength")?.unwrap_or(2.0);
            let tex = Texture::from_image(&self.read(&b)?).map_err(|e| format!("bump map `{b}`: {e}"))?.bump_to_normal(strength);
            m = m.with_normal_map(tex, scale);
        }
        a.f32("bump_strength")?;
        if let Some(e) = a.rgb("emissive")? {
            m.emissive = e;
        }
        if let Some(v) = a.f32("shininess")? {
            m.shininess = v;
            m.specular = 0.5;
        }
        if let Some(v) = a.f32("specular")? {
            m.specular = v;
        }
        if let Some(v) = a.f32("alpha")? {
            m.alpha = v.clamp(0.0, 1.0);
        }
        if let Some(v) = a.f32("alpha_cut")? {
            m.alpha_cut = v;
        }
        if a.flag("glow") {
            m.unlit = true;
            if m.emissive == [0.0; 3] {
                m.emissive = m.color;
            }
        }
        m.unlit |= a.flag("unlit");
        m.double_sided |= a.flag("double_sided");
        m.fresnel |= a.flag("fresnel");
        a.finish("material")?;
        let id = self.scene.add_material(m);
        self.materials.insert(name, id);
        Ok(())
    }

    fn mesh(&mut self, mut a: Args) -> Result<(), String> {
        let name = a.word().ok_or("`mesh` wants a name")?;
        let mesh = if let Some(file) = a.take("file") {
            let text = String::from_utf8(self.read(&file)?).map_err(|_| format!("`{file}` is not text (only .obj meshes can be loaded here; use `model` for glTF)"))?;
            Mesh::from_obj(&text).map_err(|e| format!("`{file}`: {e}"))?
        } else {
            let shape = a.word().ok_or("`mesh` wants a shape (plane, cuboid, cube, sphere, cylinder, cone, ramp) or `file=`")?;
            let n = a.numbers(&shape)?;
            let need = |k: usize| -> Result<(), String> {
                if n.len() < k {
                    Err(format!("`{shape}` needs {k} numbers"))
                } else if n.iter().any(|x| *x <= 0.0) {
                    Err(format!("`{shape}`: sizes must be above 0"))
                } else {
                    Ok(())
                }
            };
            match shape.as_str() {
                "plane" => {
                    need(2)?;
                    Mesh::plane(n[0], n[1], n.get(2).map_or(1, |x| *x as usize).max(1), n.get(3).map_or(n.get(2).map_or(1, |x| *x as usize), |x| *x as usize).max(1))
                }
                "cuboid" | "box" => {
                    need(3)?;
                    Mesh::cuboid(n[0], n[1], n[2])
                }
                "cube" => {
                    need(1)?;
                    Mesh::cube(n[0])
                }
                "sphere" => {
                    need(1)?;
                    Mesh::sphere(n[0], n.get(1).map_or(24, |x| *x as usize).max(3), n.get(2).map_or(16, |x| *x as usize).max(2))
                }
                "cylinder" => {
                    need(2)?;
                    Mesh::cylinder(n[0], n[1], n.get(2).map_or(24, |x| *x as usize).max(3))
                }
                "cone" => {
                    need(2)?;
                    Mesh::cone(n[0], n[1], n.get(2).map_or(24, |x| *x as usize).max(3))
                }
                "ramp" => {
                    need(3)?;
                    Mesh::ramp(n[0], n[1], n[2])
                }
                other => return Err(format!("`{other}` is not a mesh shape I know (plane, cuboid, cube, sphere, cylinder, cone, ramp)")),
            }
        };
        let mesh = match a.f32("uv")? {
            Some(k) => mesh.uv_scaled(k, k),
            None => mesh,
        };
        a.finish("mesh")?;
        let id = self.scene.add_mesh(mesh);
        self.meshes.insert(name, id);
        Ok(())
    }

    fn default_material(&mut self) -> usize {
        *self.default_material.get_or_insert_with(|| self.scene.add_material(Material::default()))
    }

    fn node(&mut self, mut a: Args) -> Result<(), String> {
        let name = a.word().ok_or("`node` wants a name")?;
        let mesh_name = a.take("mesh").ok_or("a node needs `mesh=NAME`")?;
        let mesh = *self.meshes.get(&mesh_name).ok_or_else(|| format!("there is no mesh called `{mesh_name}` (define it with `mesh {mesh_name} ...` first)"))?;
        let material = match a.take("material") {
            Some(m) => self.material_named(&m)?,
            None => self.default_material(),
        };
        let mut n = Node::new(&name, mesh, material);
        if let Some(p) = a.vec3("at")? {
            n.pos = p;
        }
        if let Some(r) = a.vec3("rot")? {
            n.rot = Quat::axis_angle(Vec3::Y, r.y.to_radians()) * Quat::axis_angle(Vec3::X, r.x.to_radians()) * Quat::axis_angle(Vec3::Z, r.z.to_radians());
        }
        if let Some(s) = a.take("scale") {
            n.scale = if s.contains(',') { let l = list("scale", &s, 3)?; v3(l[0], l[1], l[2]) } else { let k = num("scale", &s)?; v3(k, k, k) };
        }
        if let Some(p) = a.take("parent") {
            n.parent = Some(*self.nodes.get(&p).ok_or_else(|| format!("there is no node called `{p}` to be the parent (it must come earlier in the file)"))?);
        }
        n.solid = a.flag("solid");
        n.visible = !a.flag("hidden");
        n.billboard = a.flag("billboard");
        n.casts_shadow = !a.flag("no_shadow");
        a.finish("node")?;
        // a normal map needs tangents on the mesh
        if self.scene.materials[material].normal_map.is_some() && !self.scene.meshes[mesh].has_tangents() {
            self.scene.meshes[mesh].compute_tangents();
        }
        let id = self.scene.add_node(n);
        self.nodes.insert(name, id);
        Ok(())
    }

    fn model(&mut self, mut a: Args) -> Result<(), String> {
        let name = a.word().ok_or("`model` wants a name")?;
        let file = a.take("file").ok_or("a model needs `file=` (.glb, .gltf or .obj)")?;
        let at = a.vec3("at")?.unwrap_or(Vec3::ZERO);
        let height = a.f32("height")?;
        let clip = a.take("clip");
        let speed = a.f32("speed")?;
        let looping = a.take("loop").map(|v| match v.as_str() {
            "true" | "yes" | "on" => Ok(true),
            "false" | "no" | "off" => Ok(false),
            o => Err(format!("`loop` is true or false, not `{o}`")),
        }).transpose()?;
        let solid = a.flag("solid");
        a.finish("model")?;
        let path = self.path(&file);
        let model = Model::load(&path).map_err(|e| format!("model `{file}`: {e}"))?;
        for w in &model.warnings {
            self.warnings.push(format!("{file}: {w}"));
        }
        let (nodes, mut anim) = self.scene.add_animated_model(&model, at, height);
        let moving = anim.nodes();
        for n in &nodes {
            self.scene.nodes[*n].solid = solid && !moving.contains(n);
        }
        if let Some(first) = nodes.first() {
            self.nodes.insert(name, *first);
        }
        if let Some(c) = clip {
            if !anim.play(&c, 0.0) {
                let names = anim.clip_names().join(", ");
                return Err(format!("`{file}` has no clip called `{c}` (it has: {})", if names.is_empty() { "none".into() } else { names }));
            }
        }
        if let Some(s) = speed {
            anim.speed = s;
        }
        if let Some(l) = looping {
            anim.looping = l;
        }
        if anim.clip_count() > 0 {
            self.animators.push(anim);
        }
        Ok(())
    }

    fn sprite(&mut self, mut a: Args) -> Result<(), String> {
        let name = a.word().ok_or("`sprite` wants a name")?;
        let file = a.take("file").ok_or("a sprite needs `file=` (a PNG sheet or .cspr)")?;
        let at = a.vec3("at")?.unwrap_or(Vec3::ZERO);
        let height = a.f32("height")?.unwrap_or(1.7);
        let frame = a.usize("frame")?.unwrap_or(0);
        let cell = a.take("cell").map(|c| list("cell", &c, 2)).transpose()?.map(|l| (l[0] as usize, l[1] as usize));
        a.finish("sprite")?;
        let path = self.path(&file);
        let art = cstlo::art::SpriteArt::from_path(&path, cell).map_err(|e| format!("sprite `{file}`: {}", e.msg))?;
        if frame >= art.frames.len().max(1) {
            return Err(format!("`{file}` has {} frame(s); there is no frame {frame}", art.frames.len()));
        }
        let n = self.scene.add_sprite(&art, frame, at, height);
        self.scene.nodes[n].name = name.clone();
        self.nodes.insert(name, n);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
# a small room
camera pos=0,1.7,8 look=0,1,0 fov=60
sky zenith=0.2,0.4,0.85 horizon=0.75,0.85,0.95 sun=0.5,0.45,0.4
ambient 0.3
fog color=0.7,0.8,0.9 start=30 end=100
shadows on distance=40 points=1
light sun dir=-0.4,-0.8,-0.3 color=1,0.95,0.85
light point pos=2,2.5,3 color=1,0.6,0.3 range=9 intensity=2

material stone color=0.8,0.8,0.8 texture=bricks shininess=20
material flame glow color=1,0.6,0.2
mesh floor plane 40 40
mesh crate cuboid 1 1 1
node ground mesh=floor material=stone solid
node box1 mesh=crate material=stone at=2,0.5,0 rot=0,45,0 scale=1.5 solid
node box2 mesh=crate material=stone parent=box1 at=0,1,0 no_shadow
node torch mesh=crate material=flame at=2,2.5,3 scale=0.1,0.2,0.1 hidden
"#;

    #[test]
    fn a_sample_scene_builds_everything_it_describes() {
        let l = parse(SAMPLE, None).expect("parses");
        let s = &l.scene;
        assert!((s.camera.fov - 60f32.to_radians()).abs() < 1e-6 && s.camera.pos == v3(0.0, 1.7, 8.0));
        assert!(s.camera.forward().z < -0.9, "looks toward the room");
        assert_eq!(s.ambient, [0.3; 3]);
        assert_eq!(s.fog.map(|f| (f.start, f.end)), Some((30.0, 100.0)));
        assert!(s.shadows.enabled && s.shadows.distance == 40.0 && s.shadows.point_lights == 1);
        assert_eq!(s.lights.len(), 2);
        match s.lights[1] {
            Light::Point { pos, color, range } => assert!(pos == v3(2.5 - 0.5, 2.5, 3.0) && (color[0] - 2.0).abs() < 1e-6 && range == 9.0),
            _ => panic!("second light is a point light"),
        }
        assert_eq!(s.nodes.len(), 4);
        assert_eq!(s.materials.len(), 2);
        assert!(s.materials[0].texture.is_some() && s.materials[0].shininess == 20.0);
        assert!(s.materials[1].unlit && s.materials[1].emissive == [1.0, 0.6, 0.2]);
        let box1 = l.nodes["box1"];
        assert!(s.nodes[box1].solid && s.nodes[box1].scale == v3(1.5, 1.5, 1.5));
        assert!((s.nodes[box1].rot.rotate(Vec3::X) - v3(45f32.to_radians().cos(), 0.0, -45f32.to_radians().sin())).len() < 1e-5, "turned 45 degrees about Y");
        assert_eq!(s.nodes[l.nodes["box2"]].parent, Some(box1));
        assert!(!s.nodes[l.nodes["box2"]].casts_shadow);
        assert!(!s.nodes[l.nodes["torch"]].visible);
        assert_eq!(s.nodes[l.nodes["torch"]].scale, v3(0.1, 0.2, 0.1));
        assert!(l.animators.is_empty() && l.warnings.is_empty());
    }

    fn err(text: &str) -> String {
        match parse(text, None) {
            Ok(_) => panic!("expected an error for: {text}"),
            Err(e) => e,
        }
    }

    #[test]
    fn mistakes_are_reported_with_their_line() {
        assert!(err("camera pos=0,0,0\nflibble 3").starts_with("line 2: I do not know the statement `flibble`"));
        assert!(err("ambient").contains("wants a colour"));
        assert!(err("light point pos=1,2 range=3").contains("wants 3 numbers"));
        assert!(err("light point pos=1,2,x").contains("wants a number, got `x`"));
        assert!(err("fog start=10 end=5").contains("must be farther"));
        assert!(err("node a mesh=nothing").contains("no mesh called `nothing`"));
        assert!(err("mesh m cube 1\nnode a mesh=m material=nope").contains("no material called `nope`"));
        assert!(err("mesh m cube 1\nnode a mesh=m parent=ghost").contains("no node called `ghost`"));
        assert!(err("mesh m dodecahedron 1").contains("not a mesh shape"));
        assert!(err("mesh m cuboid 1 2").contains("needs 3 numbers"));
        assert!(err("mesh m cube -1").contains("above 0"));
        assert!(err("material x colour=1,0,0").contains("no option `colour`"));
        assert!(err("material x wobbly").contains("do not know what `wobbly` means"));
        assert!(err("shadows maybe").contains("expected `on` or `off`"));
        assert!(err("water size=10").contains("needs `level=`"));
        assert!(err("water level=0 waves=huge").contains("`none`, `calm` or `rough`"));
        assert!(err("light moon").contains("expected `sun` or `point`"));
        assert!(err("light sun dir=0,0,0").contains("cannot be 0,0,0"));
        assert!(err("model m file=nofile.glb").contains("nofile.glb"));
        assert!(err("material x texture=missing.png").contains("cannot read `missing.png`"));
        assert!(err("sky sun=1,2").starts_with("line 1:"));
        assert!(err("camera pos=\"1,2,3").contains("quote is never closed"));
    }

    #[test]
    fn comments_blank_lines_and_quotes() {
        let l = parse("# only a comment\n\n   \nambient 0.1 # trailing\nmaterial \"my mat\" color=1,0,0 # x\nmesh m cube 1\nnode a mesh=m material=\"my mat\"\n", None).unwrap();
        assert_eq!(l.scene.ambient, [0.1; 3]);
        assert_eq!(l.scene.nodes.len(), 1);
        assert_eq!(tokenize("a=\"x y#z\" b").unwrap(), ["a=x y#z", "b"]);
        assert_eq!(tokenize("  ").unwrap(), Vec::<String>::new());
        assert!(parse("", None).unwrap().scene.nodes.is_empty());
    }

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("prism_scenefile_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn files_are_found_beside_the_scene_and_listed_as_dependencies() {
        let d = tmpdir("files");
        std::fs::write(d.join("tex.png"), cstlo::png::encode(2, 2, &[255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 9, 9, 9, 255])).unwrap();
        std::fs::write(d.join("n.png"), cstlo::png::encode(1, 1, &[128, 128, 255, 255])).unwrap();
        std::fs::write(d.join("tri.obj"), "v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nvn 0 0 1\nf 1/1/1 2/2/1 3/3/1\n").unwrap();
        std::fs::write(d.join("tentacle.glb"), crate::demo::sample_tentacle_glb()).unwrap();
        std::fs::write(d.join("keeper.png"), cstlo::png::encode(4, 8, &[200; 4 * 8 * 4])).unwrap();
        let text = "material wall texture=tex.png normal=n.png normal_scale=0.5\nmesh tri file=tri.obj\nnode t mesh=tri material=wall\nmodel octo file=tentacle.glb at=3,0,0 height=2 clip=sway speed=2\nsprite guard file=keeper.png at=1,0,1 height=1.8\n";
        std::fs::write(d.join("room.prs"), text).unwrap();
        let l = load(&d.join("room.prs")).expect("loads");
        let wall = &l.scene.materials[0];
        assert!(wall.texture.is_some() && wall.normal_map.is_some() && wall.normal_scale == 0.5);
        assert!(!wall.texture.as_ref().unwrap().bilinear, "a 2x2 picture is pixel art");
        assert!(l.scene.meshes[0].has_tangents(), "a normal-mapped mesh got its tangents");
        assert_eq!(l.animators.len(), 1);
        assert_eq!(l.animators[0].playing(), Some(1), "clip=sway picked the second clip");
        assert_eq!(l.animators[0].speed, 2.0);
        assert!(l.scene.nodes.iter().any(|n| n.name == "guard" && n.billboard));
        for f in ["tex.png", "n.png", "tri.obj", "tentacle.glb", "keeper.png", "room.prs"] {
            assert!(l.deps.contains(&d.join(f)), "{f} is a dependency");
        }
        // a clip that does not exist lists the ones that do
        let e = parse("model o file=tentacle.glb clip=dance", Some(&d)).err().unwrap();
        assert!(e.contains("no clip called `dance`") && e.contains("wave, sway"), "{e}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn water_terrain_and_defaults() {
        let l = parse("water level=-1 size=50 waves=calm grid=16\nterrain land cols=17 rows=17 cell=2 seed=3\nmesh m cube 1\nnode n mesh=m\n", None).unwrap();
        assert_eq!(l.scene.water_level, Some(-1.0));
        assert!(l.scene.waves.is_some() && l.scene.water_node.is_some());
        let land = l.nodes["land"];
        assert!(l.scene.nodes[land].solid);
        assert_eq!(l.scene.meshes[l.scene.nodes[land].mesh].vertices.len(), 17 * 17);
        assert_eq!(l.scene.materials[l.scene.nodes[l.nodes["n"]].material].color, [0.8; 3], "a node with no material gets the plain default");
        assert!(parse("terrain t cols=1", None).err().unwrap().contains("between 2 and 1025"));
        let flat = parse("water level=2", None).unwrap();
        assert!(flat.scene.waves.is_none());
    }

    #[test]
    fn the_example_scene_loads_and_renders() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/courtyard.prs");
        let mut l = load(&path).unwrap_or_else(|e| panic!("{e}"));
        assert!(l.scene.nodes.len() > 8 && l.scene.lights.len() >= 2);
        let mut fb = cstlo::render::Framebuffer::new(48, 27);
        l.scene.animate_water(0.5);
        crate::raster::Renderer { threads: 1, ..Default::default() }.render(&l.scene, &mut fb);
        let lit = (0..27).flat_map(|y| (0..48).map(move |x| (x, y))).filter(|&(x, y)| fb.get(x, y).0 > 20).count();
        assert!(lit > 200, "something is drawn ({lit} px)");
    }
}
