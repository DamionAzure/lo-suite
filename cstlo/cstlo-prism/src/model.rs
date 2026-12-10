//! Loading 3D models from files: **glTF 2.0** (`.glb` and `.gltf`, the format Blender, Sketchfab and most tools
//! export) and **Wavefront OBJ** with its `.mtl` materials.
//!
//! What is read: meshes with their node hierarchy (every transform is baked into the vertices, so a model is a
//! list of parts), normals, UVs, vertex colours, base colour, base colour textures (PNG, embedded or beside the
//! file), emissive, double-sided, alpha cut-out, and rough or smooth surfaces as a highlight. normal maps, skeleton skins
//! (4 joints per vertex) and animation clips (translate, rotate, scale; step, linear and cubic-spline; see `anim`).
//! What is not: morph targets, Draco/meshopt-compressed meshes (refused with a message),
//! progressive JPEG textures (drawn in the plain colour, with a warning), and metal/roughness maps. Things that were skipped are
//! listed in `Model::warnings` instead of failing the load.

use crate::anim::{Channel, Clip, Interp, Rig, RigNode, Skin, Target};
use crate::math::*;
use crate::mesh::Mesh;
use crate::scene::{Material, Node, Scene};
use crate::texture::Texture;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Part {
    pub name: String,
    pub mesh: Mesh,
    /// Index into `Model::materials`.
    pub material: usize,
    /// Set when the part bends with a skeleton. Then `mesh` is the rest pose and `skin.bind` the mesh as authored.
    pub skin: Option<Skin>,
    /// The glTF node this part hangs on (so animation can move it rigidly), and the transform baked into `mesh`.
    pub node: Option<usize>,
    pub rest_world: Mat4,
}

impl Part {
    pub fn new(name: &str, mesh: Mesh, material: usize) -> Part {
        Part { name: name.into(), mesh, material, skin: None, node: None, rest_world: Mat4::IDENTITY }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Model {
    pub name: String,
    pub parts: Vec<Part>,
    pub materials: Vec<Material>,
    /// The node tree and the animation clips (empty for OBJ and for files without animation); see `anim`.
    pub rig: Rig,
    pub clips: Vec<Clip>,
    /// Features of the file that were skipped.
    pub warnings: Vec<String>,
}

impl Model {
    /// Load by file extension: `.glb`, `.gltf` or `.obj`.
    pub fn load(path: &Path) -> Result<Model, String> {
        let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("model").to_string();
        let read_err = |e: std::io::Error| format!("{}: {e}", path.display());
        let mut m = match ext.as_str() {
            "glb" => Model::from_glb(&std::fs::read(path).map_err(read_err)?, Some(&dir))?,
            "gltf" => Model::from_gltf(&std::fs::read_to_string(path).map_err(read_err)?, None, Some(&dir))?,
            "obj" => Model::from_obj(&std::fs::read_to_string(path).map_err(read_err)?, Some(&dir))?,
            other => return Err(format!("don't know how to load '.{other}' models (use .glb, .gltf or .obj)")),
        };
        m.name = name;
        Ok(m)
    }

    /// The box around everything, as (min, max).
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let mut lo = v3(f32::MAX, f32::MAX, f32::MAX);
        let mut hi = v3(f32::MIN, f32::MIN, f32::MIN);
        let mut any = false;
        for p in &self.parts {
            if p.mesh.vertices.is_empty() {
                continue;
            }
            let (a, b) = p.mesh.bounds();
            lo = v3(lo.x.min(a.x), lo.y.min(a.y), lo.z.min(a.z));
            hi = v3(hi.x.max(b.x), hi.y.max(b.y), hi.z.max(b.z));
            any = true;
        }
        if any { (lo, hi) } else { (Vec3::ZERO, Vec3::ZERO) }
    }

    pub fn triangle_count(&self) -> usize {
        self.parts.iter().map(|p| p.mesh.triangle_count()).sum()
    }

    // ---------------------------------------------------------------- glTF

    /// A binary glTF (`.glb`). `dir` is where external files (textures) are looked for.
    pub fn from_glb(bytes: &[u8], dir: Option<&Path>) -> Result<Model, String> {
        if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
            return Err("not a GLB file (missing the 'glTF' header)".into());
        }
        let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        if version != 2 {
            return Err(format!("GLB version {version} is not supported (only 2)"));
        }
        let total = (u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize).min(bytes.len());
        let (mut json, mut bin) = (None, None);
        let mut p = 12;
        while p + 8 <= total {
            let len = u32::from_le_bytes(bytes[p..p + 4].try_into().unwrap()) as usize;
            let kind = u32::from_le_bytes(bytes[p + 4..p + 8].try_into().unwrap());
            let end = p + 8 + len;
            if end > total {
                return Err("a GLB chunk runs past the end of the file".into());
            }
            match kind {
                0x4E4F534A if json.is_none() => json = Some(&bytes[p + 8..end]),
                0x004E4942 if bin.is_none() => bin = Some(bytes[p + 8..end].to_vec()),
                _ => {}
            }
            p = end;
        }
        let json = std::str::from_utf8(json.ok_or("the GLB has no JSON chunk")?).map_err(|_| "the GLB's JSON is not valid text".to_string())?;
        Model::from_gltf(json, bin, dir)
    }

    /// glTF JSON text. `glb_bin` is the binary chunk of a `.glb`; otherwise buffers come from `data:` URIs or
    /// files under `dir`.
    pub fn from_gltf(json_text: &str, glb_bin: Option<Vec<u8>>, dir: Option<&Path>) -> Result<Model, String> {
        let j = Json::parse(json_text)?;
        if let Some(v) = j.get("asset").and_then(|a| a.get("version")).and_then(Json::str) {
            if !v.starts_with('2') {
                return Err(format!("glTF version {v} is not supported (only 2.x)"));
            }
        }
        for e in j.get("extensionsRequired").map(Json::arr).unwrap_or(&[]) {
            if let Some(name @ ("KHR_draco_mesh_compression" | "EXT_meshopt_compression")) = e.str() {
                return Err(format!("this model needs {name}; re-export it without compression"));
            }
        }
        let mut warnings = vec![];
        let mut bufs = vec![];
        for (i, b) in j.get("buffers").map(Json::arr).unwrap_or(&[]).iter().enumerate() {
            match b.get("uri").and_then(Json::str) {
                Some(uri) => bufs.push(resolve_uri(dir, uri).map_err(|e| format!("buffer {i}: {e}"))?),
                None if i == 0 && glb_bin.is_some() => bufs.push(glb_bin.clone().unwrap()),
                None => return Err(format!("buffer {i} has no data")),
            }
        }
        let mut doc = Doc { j, bufs, dir, skins: vec![] };
        doc.skins = doc.parse_skins(&mut warnings)?;
        let mut model = Model::default();
        // materials first, so parts can point at them
        let mut images: HashMap<usize, Option<Arc<Texture>>> = HashMap::new();
        for (i, m) in doc.j.get("materials").map(Json::arr).unwrap_or(&[]).iter().enumerate() {
            model.materials.push(doc.material(m, i, &mut images, &mut warnings));
        }
        let default_mat = model.materials.len();
        model.materials.push(Material::default());
        // the scene tree
        let nodes = doc.j.get("nodes").map(Json::arr).unwrap_or(&[]);
        let scene_idx = doc.j.get("scene").and_then(Json::num).unwrap_or(0.0) as usize;
        let roots: Vec<usize> = match doc.j.get("scenes").and_then(|s| s.at(scene_idx)).and_then(|s| s.get("nodes")) {
            Some(r) => r.arr().iter().filter_map(|x| x.num()).map(|x| x as usize).collect(),
            None => {
                let mut child = vec![false; nodes.len()];
                for n in nodes {
                    for c in n.get("children").map(Json::arr).unwrap_or(&[]) {
                        if let Some(c) = c.num() {
                            if (c as usize) < child.len() {
                                child[c as usize] = true;
                            }
                        }
                    }
                }
                (0..nodes.len()).filter(|i| !child[*i]).collect()
            }
        };
        let mut budget = 20_000usize;
        for r in roots {
            doc.visit(r, &Mat4::IDENTITY, 0, &mut model.parts, default_mat, &mut warnings, &mut budget)?;
        }
        if model.parts.is_empty() {
            return Err("the file has no triangle meshes".into());
        }
        model.rig = doc.rig();
        model.clips = doc.clips(&mut warnings);
        // skinned parts show their rest pose until an `Animator` moves them
        let rest = model.rig.rest_pose();
        for p in &mut model.parts {
            if let Some(skin) = &p.skin {
                p.mesh = skin.posed(&model.rig, &rest);
            }
        }
        model.warnings = warnings;
        model.add_missing_tangents();
        Ok(model)
    }

    /// Parts whose material has a normal map need tangent frames; work them out from the UVs where the file had none.
    fn add_missing_tangents(&mut self) {
        for p in &mut self.parts {
            if self.materials.get(p.material).is_some_and(|m| m.normal_map.is_some()) && !p.mesh.has_tangents() {
                p.mesh.compute_tangents();
            }
        }
    }

    // ---------------------------------------------------------------- OBJ

    /// Wavefront OBJ text; `dir` is where its `.mtl` files and their textures are looked for.
    pub fn from_obj(text: &str, dir: Option<&Path>) -> Result<Model, String> {
        let obj = Mesh::obj_groups(text)?;
        let mut model = Model::default();
        let mut names: HashMap<String, usize> = HashMap::new();
        if let Some(dir) = dir {
            for lib in &obj.mtllib {
                match resolve_uri(Some(dir), lib).and_then(|b| String::from_utf8(b).map_err(|_| "not text".to_string())) {
                    Ok(t) => parse_mtl(&t, dir, &mut model.materials, &mut names, &mut model.warnings),
                    Err(e) => model.warnings.push(format!("could not read {lib}: {e}")),
                }
            }
        }
        let default_mat = model.materials.len();
        model.materials.push(Material::default());
        for (mat, mesh) in obj.groups {
            let idx = mat.as_ref().and_then(|n| names.get(n)).copied().unwrap_or(default_mat);
            model.parts.push(Part::new(&mat.unwrap_or_else(|| "obj".into()), mesh, idx));
        }
        model.add_missing_tangents();
        Ok(model)
    }
}

impl Scene {
    /// Put a model in the scene, one node per part. With `height`, it is scaled to that tall and centred so its
    /// feet stand on `pos`; without, it keeps its own size and origin at `pos`. Returns the nodes (set `solid` on
    /// them to walk into it).
    pub fn add_model(&mut self, model: &Model, pos: Vec3, height: Option<f32>) -> Vec<usize> {
        let (lo, hi) = model.bounds();
        let (k, offset) = match height {
            Some(h) if hi.y - lo.y > 1e-6 => {
                let k = h / (hi.y - lo.y);
                (k, v3(-(lo.x + hi.x) * 0.5 * k, -lo.y * k, -(lo.z + hi.z) * 0.5 * k))
            }
            _ => (1.0, Vec3::ZERO),
        };
        let base = self.materials.len();
        self.materials.extend(model.materials.iter().cloned());
        let mut out = vec![];
        for p in &model.parts {
            let mi = self.add_mesh(p.mesh.clone());
            out.push(self.add_node(Node::new(&p.name, mi, base + p.material.min(model.materials.len().saturating_sub(1))).at(pos + offset).scaled(v3(k, k, k))));
        }
        out
    }
}

// -------------------------------------------------------------------- glTF internals

struct Doc<'a> {
    j: Json,
    bufs: Vec<Vec<u8>>,
    dir: Option<&'a Path>,
    skins: Vec<SkinDef>,
}

struct SkinDef {
    joints: Arc<Vec<usize>>,
    inverse_bind: Arc<Vec<Mat4>>,
}

struct Acc {
    ncomp: usize,
    count: usize,
    data: Vec<f64>,
}

fn warn(w: &mut Vec<String>, msg: &str) {
    if !w.iter().any(|x| x == msg) {
        w.push(msg.to_string());
    }
}

fn linear_to_srgb_ish(c: [f32; 3]) -> [f32; 3] {
    // the renderer treats colours as sRGB-like and lights in linear, so glTF's linear factors go through a square root
    c.map(|v| v.max(0.0).sqrt())
}

impl Doc<'_> {
    fn accessor(&self, idx: usize) -> Result<Acc, String> {
        let a = self.j.get("accessors").and_then(|x| x.at(idx)).ok_or(format!("accessor {idx} does not exist"))?;
        let ct = a.get("componentType").and_then(Json::num).ok_or("an accessor has no componentType")? as u32;
        let csize = match ct {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            other => return Err(format!("unknown component type {other}")),
        };
        let ncomp = match a.get("type").and_then(Json::str) {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") | Some("MAT2") => 4,
            Some("MAT3") => 9,
            Some("MAT4") => 16,
            other => return Err(format!("unknown accessor type {other:?}")),
        };
        let count = a.get("count").and_then(Json::num).ok_or("an accessor has no count")? as usize;
        if count.saturating_mul(ncomp) > 1 << 27 {
            return Err("an accessor is absurdly large".into());
        }
        let normalized = a.get("normalized") == Some(&Json::Bool(true));
        let mut data = vec![0.0f64; count * ncomp];
        if let Some(bv) = a.get("bufferView").and_then(Json::num) {
            let v = self.j.get("bufferViews").and_then(|x| x.at(bv as usize)).ok_or(format!("bufferView {bv} does not exist"))?;
            let b = v.get("buffer").and_then(Json::num).ok_or("a bufferView has no buffer")? as usize;
            let buf = self.bufs.get(b).ok_or(format!("buffer {b} does not exist"))?;
            let v_off = v.get("byteOffset").and_then(Json::num).unwrap_or(0.0) as usize;
            let v_len = v.get("byteLength").and_then(Json::num).map(|x| x as usize).unwrap_or(buf.len().saturating_sub(v_off));
            let a_off = a.get("byteOffset").and_then(Json::num).unwrap_or(0.0) as usize;
            let esize = ncomp * csize;
            let stride = v.get("byteStride").and_then(Json::num).map(|s| s as usize).filter(|s| *s > 0).unwrap_or(esize);
            let limit = (v_off + v_len).min(buf.len());
            for i in 0..count {
                let o = v_off + a_off + i * stride;
                if o + esize > limit {
                    return Err("an accessor reads past the end of its data".into());
                }
                for k in 0..ncomp {
                    let p = o + k * csize;
                    let mut val = match ct {
                        5120 => buf[p] as i8 as f64,
                        5121 => buf[p] as f64,
                        5122 => i16::from_le_bytes([buf[p], buf[p + 1]]) as f64,
                        5123 => u16::from_le_bytes([buf[p], buf[p + 1]]) as f64,
                        5125 => u32::from_le_bytes([buf[p], buf[p + 1], buf[p + 2], buf[p + 3]]) as f64,
                        _ => f32::from_le_bytes([buf[p], buf[p + 1], buf[p + 2], buf[p + 3]]) as f64,
                    };
                    if normalized {
                        val = match ct {
                            5120 => (val / 127.0).max(-1.0),
                            5121 => val / 255.0,
                            5122 => (val / 32767.0).max(-1.0),
                            5123 => val / 65535.0,
                            _ => val,
                        };
                    }
                    data[i * ncomp + k] = val;
                }
            }
        }
        Ok(Acc { ncomp, count, data })
    }

    fn primitive(&self, prim: &Json, name: &str, warns: &mut Vec<String>) -> Result<Option<(Mesh, Option<(Vec<[u16; 4]>, Vec<[f32; 4]>)>)>, String> {
        let mode = prim.get("mode").and_then(Json::num).unwrap_or(4.0) as u32;
        if !matches!(mode, 4..=6) {
            warn(warns, "points and lines are not drawn");
            return Ok(None);
        }
        let attrs = prim.get("attributes").ok_or("a primitive has no attributes")?;
        let pos = self.accessor(attrs.get("POSITION").and_then(Json::num).ok_or(format!("mesh '{name}' has no POSITION"))? as usize)?;
        if pos.ncomp != 3 {
            return Err("POSITION must be VEC3".into());
        }
        let normal = attrs.get("NORMAL").and_then(Json::num).map(|i| self.accessor(i as usize)).transpose()?.filter(|a| a.ncomp == 3 && a.count == pos.count);
        let uv = attrs.get("TEXCOORD_0").and_then(Json::num).map(|i| self.accessor(i as usize)).transpose()?.filter(|a| a.ncomp == 2 && a.count == pos.count);
        let col = attrs.get("COLOR_0").and_then(Json::num).map(|i| self.accessor(i as usize)).transpose()?.filter(|a| (a.ncomp == 3 || a.ncomp == 4) && a.count == pos.count);
        let tangent = attrs.get("TANGENT").and_then(Json::num).map(|i| self.accessor(i as usize)).transpose()?.filter(|a| a.ncomp == 4 && a.count == pos.count);
        let mut weights = None;
        if let (Some(j), Some(w)) = (attrs.get("JOINTS_0").and_then(Json::num), attrs.get("WEIGHTS_0").and_then(Json::num)) {
            let (j, w) = (self.accessor(j as usize)?, self.accessor(w as usize)?);
            if j.ncomp == 4 && w.ncomp == 4 && j.count == pos.count && w.count == pos.count {
                let js = (0..pos.count).map(|i| [0, 1, 2, 3].map(|k| j.data[i * 4 + k] as u16)).collect::<Vec<_>>();
                let ws = (0..pos.count).map(|i| [0, 1, 2, 3].map(|k| w.data[i * 4 + k] as f32)).collect::<Vec<_>>();
                weights = Some((js, ws));
            }
        }
        if attrs.get("JOINTS_1").is_some() {
            warn(warns, "only 4 joints per vertex are used (JOINTS_1 is ignored)");
        }
        let mut m = Mesh::default();
        for i in 0..pos.count {
            let d = &pos.data[i * 3..i * 3 + 3];
            let mut v = crate::mesh::Vertex::new(v3(d[0] as f32, d[1] as f32, d[2] as f32), Vec3::Y, [0.0, 0.0]);
            if let Some(n) = &normal {
                let d = &n.data[i * 3..i * 3 + 3];
                v.normal = v3(d[0] as f32, d[1] as f32, d[2] as f32).norm();
            }
            if let Some(t) = &uv {
                v.uv = [t.data[i * 2] as f32, t.data[i * 2 + 1] as f32];
            }
            if let Some(t) = &tangent {
                let d = &t.data[i * 4..i * 4 + 4];
                v.tangent = [d[0] as f32, d[1] as f32, d[2] as f32, if d[3] < 0.0 { -1.0 } else { 1.0 }];
            }
            if let Some(c) = &col {
                let d = &c.data[i * c.ncomp..];
                v.color = linear_to_srgb_ish([d[0] as f32, d[1] as f32, d[2] as f32]);
            }
            m.vertices.push(v);
        }
        let idx: Vec<u32> = match prim.get("indices").and_then(Json::num) {
            Some(i) => self.accessor(i as usize)?.data.iter().map(|v| *v as u32).collect(),
            None => (0..pos.count as u32).collect(),
        };
        if let Some(bad) = idx.iter().find(|i| **i as usize >= pos.count) {
            return Err(format!("mesh '{name}' uses vertex {bad} but has only {}", pos.count));
        }
        match mode {
            4 => m.indices.extend(idx.chunks_exact(3).flatten()),
            5 => {
                for i in 0..idx.len().saturating_sub(2) {
                    if i % 2 == 0 {
                        m.indices.extend([idx[i], idx[i + 1], idx[i + 2]]);
                    } else {
                        m.indices.extend([idx[i + 1], idx[i], idx[i + 2]]);
                    }
                }
            }
            _ => {
                for i in 1..idx.len().saturating_sub(1) {
                    m.indices.extend([idx[0], idx[i], idx[i + 1]]);
                }
            }
        }
        if m.indices.is_empty() {
            return Ok(None);
        }
        if normal.is_none() {
            // glTF says a missing normal means flat shading: give every triangle its own vertices
            let mut flat = Mesh::default();
            let mut fw: Option<(Vec<[u16; 4]>, Vec<[f32; 4]>)> = weights.as_ref().map(|_| (vec![], vec![]));
            for t in m.indices.chunks_exact(3) {
                for &i in t {
                    flat.vertices.push(m.vertices[i as usize]);
                    flat.indices.push(flat.vertices.len() as u32 - 1);
                    if let (Some(f), Some(w)) = (fw.as_mut(), weights.as_ref()) {
                        f.0.push(w.0[i as usize]);
                        f.1.push(w.1[i as usize]);
                    }
                }
            }
            flat.recompute_normals();
            m = flat;
            weights = fw;
        }
        Ok(Some((m, weights)))
    }

    #[allow(clippy::too_many_arguments)]
    fn visit(&self, ni: usize, parent: &Mat4, depth: usize, out: &mut Vec<Part>, default_mat: usize, warns: &mut Vec<String>, budget: &mut usize) -> Result<(), String> {
        if depth > 64 {
            return Err("the node tree is too deep (a cycle?)".into());
        }
        let n = self.j.get("nodes").and_then(|x| x.at(ni)).ok_or(format!("node {ni} does not exist"))?;
        let world = *parent * node_matrix(n);
        let skin_def = n.get("skin").and_then(Json::num).and_then(|s| self.skins.get(s as usize));
        if let Some(mi) = n.get("mesh").and_then(Json::num) {
            let mesh = self.j.get("meshes").and_then(|x| x.at(mi as usize)).ok_or(format!("mesh {mi} does not exist"))?;
            let label = n.get("name").and_then(Json::str).or(mesh.get("name").and_then(Json::str)).unwrap_or("part").to_string();
            for prim in mesh.get("primitives").map(Json::arr).unwrap_or(&[]) {
                if *budget == 0 {
                    return Err("the model has too many parts".into());
                }
                if let Some((m, w)) = self.primitive(prim, &label, warns)? {
                    *budget -= 1;
                    let material = prim.get("material").and_then(Json::num).map(|x| x as usize).filter(|x| *x < default_mat).unwrap_or(default_mat);
                    match (skin_def, w) {
                        (Some(sd), Some((vj, vw))) => {
                            // a skinned mesh ignores its own node's transform: the joints place it
                            let mut part = Part::new(&label, Mesh::default(), material);
                            part.skin = Some(Skin { joints: sd.joints.clone(), inverse_bind: sd.inverse_bind.clone(), vertex_joints: vj, vertex_weights: vw, bind: m });
                            out.push(part);
                        }
                        _ => {
                            let mut part = Part::new(&label, m.transformed(&world), material);
                            part.node = Some(ni);
                            part.rest_world = world;
                            out.push(part);
                        }
                    }
                }
            }
        }
        for c in n.get("children").map(Json::arr).unwrap_or(&[]) {
            if let Some(c) = c.num() {
                self.visit(c as usize, &world, depth + 1, out, default_mat, warns, budget)?;
            }
        }
        Ok(())
    }

    fn parse_skins(&self, warns: &mut Vec<String>) -> Result<Vec<SkinDef>, String> {
        let nodes = self.j.get("nodes").map(Json::arr).unwrap_or(&[]).len();
        let mut out = vec![];
        for (si, s) in self.j.get("skins").map(Json::arr).unwrap_or(&[]).iter().enumerate() {
            let joints: Vec<usize> = s.get("joints").map(Json::arr).unwrap_or(&[]).iter().filter_map(Json::num).map(|x| x as usize).collect();
            if joints.iter().any(|j| *j >= nodes) {
                return Err(format!("skin {si} uses a joint that is not a node"));
            }
            let mut ibm = vec![Mat4::IDENTITY; joints.len()];
            if let Some(a) = s.get("inverseBindMatrices").and_then(Json::num) {
                let a = self.accessor(a as usize)?;
                if a.ncomp == 16 && a.count >= joints.len() {
                    for (k, m) in ibm.iter_mut().enumerate() {
                        for c in 0..4 {
                            for r in 0..4 {
                                m.m[r][c] = a.data[k * 16 + c * 4 + r] as f32;
                            }
                        }
                    }
                } else {
                    warn(warns, "a skin's inverse bind matrices are unusable; its joints are assumed to start at the origin");
                }
            }
            out.push(SkinDef { joints: Arc::new(joints), inverse_bind: Arc::new(ibm) });
        }
        Ok(out)
    }

    /// Every node with its rest transform and parent.
    fn rig(&self) -> Rig {
        let nodes = self.j.get("nodes").map(Json::arr).unwrap_or(&[]);
        let mut rig = Rig::default();
        for n in nodes {
            let (t, r, s) = if n.get("matrix").is_some() {
                node_matrix(n).decompose()
            } else {
                let vec = |key: &str, d: [f32; 3]| {
                    let a = n.get(key).map(Json::arr).unwrap_or(&[]);
                    let g = |k: usize| a.get(k).and_then(Json::num).map(|x| x as f32).unwrap_or(d[k]);
                    v3(g(0), g(1), g(2))
                };
                let r = n.get("rotation").map(Json::arr).unwrap_or(&[]);
                let q = if r.len() == 4 {
                    let g = |k: usize| r[k].num().unwrap_or(0.0) as f32;
                    Quat { x: g(0), y: g(1), z: g(2), w: g(3) }.norm()
                } else {
                    Quat::IDENTITY
                };
                (vec("translation", [0.0; 3]), q, vec("scale", [1.0; 3]))
            };
            rig.nodes.push(RigNode { name: n.get("name").and_then(Json::str).unwrap_or("").to_string(), parent: None, t, r, s });
        }
        for (i, n) in nodes.iter().enumerate() {
            for c in n.get("children").map(Json::arr).unwrap_or(&[]) {
                if let Some(c) = c.num().map(|c| c as usize).filter(|c| *c < nodes.len() && *c != i) {
                    if rig.nodes[c].parent.is_none() {
                        rig.nodes[c].parent = Some(i);
                    }
                }
            }
        }
        rig
    }

    fn clips(&self, warns: &mut Vec<String>) -> Vec<Clip> {
        let nnodes = self.j.get("nodes").map(Json::arr).unwrap_or(&[]).len();
        let mut out = vec![];
        for (ai, a) in self.j.get("animations").map(Json::arr).unwrap_or(&[]).iter().enumerate() {
            let samplers = a.get("samplers").map(Json::arr).unwrap_or(&[]);
            let mut clip = Clip { name: a.get("name").and_then(Json::str).map(str::to_string).unwrap_or_else(|| format!("clip{ai}")), duration: 0.0, channels: vec![] };
            for ch in a.get("channels").map(Json::arr).unwrap_or(&[]) {
                let target = ch.get("target");
                let node = target.and_then(|t| t.get("node")).and_then(Json::num).map(|n| n as usize);
                let path = match target.and_then(|t| t.get("path")).and_then(Json::str) {
                    Some("translation") => Target::Translation,
                    Some("rotation") => Target::Rotation,
                    Some("scale") => Target::Scale,
                    Some("weights") => {
                        warn(warns, "morph-target animation (weights) is not played");
                        continue;
                    }
                    _ => continue,
                };
                let Some(node) = node.filter(|n| *n < nnodes) else { continue };
                let Some(sampler) = ch.get("sampler").and_then(Json::num).and_then(|s| samplers.get(s as usize)) else { continue };
                let interp = match sampler.get("interpolation").and_then(Json::str) {
                    Some("STEP") => Interp::Step,
                    Some("CUBICSPLINE") => Interp::Cubic,
                    _ => Interp::Linear,
                };
                let (Some(i), Some(o)) = (sampler.get("input").and_then(Json::num), sampler.get("output").and_then(Json::num)) else { continue };
                let (Ok(times), Ok(vals)) = (self.accessor(i as usize), self.accessor(o as usize)) else {
                    warn(warns, "an animation channel could not be read and was skipped");
                    continue;
                };
                let want_comp = if path == Target::Rotation { 4 } else { 3 };
                let per_key = if interp == Interp::Cubic { 3 } else { 1 };
                let times_v: Vec<f32> = times.data.iter().map(|t| *t as f32).collect();
                if times.ncomp != 1 || vals.ncomp != want_comp || vals.count != times.count * per_key || times_v.is_empty() || times_v.windows(2).any(|w| w[1] < w[0]) {
                    warn(warns, "an animation channel is malformed and was skipped");
                    continue;
                }
                let values = (0..vals.count).map(|k| if want_comp == 4 { [0, 1, 2, 3].map(|c| vals.data[k * 4 + c] as f32) } else { [vals.data[k * 3] as f32, vals.data[k * 3 + 1] as f32, vals.data[k * 3 + 2] as f32, 0.0] }).collect();
                clip.duration = clip.duration.max(*times_v.last().unwrap());
                clip.channels.push(Channel { node, target: path, interp, times: times_v, values });
            }
            if !clip.channels.is_empty() {
                out.push(clip);
            }
        }
        out
    }

    /// The `magFilter` a texture's sampler asks for (9728 = nearest, 9729 = linear), if it names one.
    fn mag_filter(&self, texture: usize) -> Option<u32> {
        let s = self.j.get("textures").and_then(|x| x.at(texture))?.get("sampler").and_then(Json::num)?;
        self.j.get("samplers").and_then(|x| x.at(s as usize))?.get("magFilter").and_then(Json::num).map(|f| f as u32)
    }

    fn image(&self, idx: usize, mag: Option<u32>, warns: &mut Vec<String>) -> Option<Arc<Texture>> {
        let img = self.j.get("images").and_then(|x| x.at(idx))?;
        let bytes = if let Some(uri) = img.get("uri").and_then(Json::str) {
            resolve_uri(self.dir, uri)
        } else if let Some(bv) = img.get("bufferView").and_then(Json::num) {
            let v = self.j.get("bufferViews").and_then(|x| x.at(bv as usize));
            v.and_then(|v| {
                let b = self.bufs.get(v.get("buffer").and_then(Json::num)? as usize)?;
                let off = v.get("byteOffset").and_then(Json::num).unwrap_or(0.0) as usize;
                let len = v.get("byteLength").and_then(Json::num)? as usize;
                b.get(off..off + len).map(<[u8]>::to_vec)
            })
            .ok_or_else(|| "bad image bufferView".to_string())
        } else {
            Err("image has no data".into())
        };
        match bytes.and_then(|b| Texture::from_image(&b)) {
            Ok(mut t) => {
                // NEAREST stays crisp (pixel art from tools like Crocotile 3D); with no sampler, small pictures do too
                t.bilinear = match mag {
                    Some(9728) => false,
                    Some(_) => true,
                    None => Texture::default_smoothing(t.w, t.h),
                };
                Some(Arc::new(t))
            }
            Err(e) => {
                warn(warns, &format!("a texture could not be used ({e}); only PNG and baseline JPEG textures are supported, so it is drawn in its plain colour"));
                None
            }
        }
    }

    fn material(&self, m: &Json, _i: usize, images: &mut HashMap<usize, Option<Arc<Texture>>>, warns: &mut Vec<String>) -> Material {
        let mut mat = Material::default();
        let pbr = m.get("pbrMetallicRoughness");
        let factor = pbr.and_then(|p| p.get("baseColorFactor")).map(Json::arr).unwrap_or(&[]);
        let f = |k: usize| factor.get(k).and_then(Json::num).unwrap_or(1.0) as f32;
        mat.color = linear_to_srgb_ish([f(0), f(1), f(2)]);
        if let Some(t) = pbr.and_then(|p| p.get("baseColorTexture")).and_then(|t| t.get("index")).and_then(Json::num) {
            let src = self.j.get("textures").and_then(|x| x.at(t as usize)).and_then(|x| x.get("source")).and_then(Json::num);
            if let Some(src) = src.map(|s| s as usize) {
                let mag = self.mag_filter(t as usize);
                let tex = images.entry(src).or_insert_with(|| self.image(src, mag, warns)).clone();
                mat.texture = tex;
            }
        }
        if let Some(nt) = m.get("normalTexture") {
            let src = nt.get("index").and_then(Json::num).and_then(|t| self.j.get("textures").and_then(|x| x.at(t as usize))).and_then(|x| x.get("source")).and_then(Json::num);
            if let Some(src) = src.map(|s| s as usize) {
                let mag = nt.get("index").and_then(Json::num).and_then(|t| self.mag_filter(t as usize)).or(Some(9729));
                mat.normal_map = images.entry(src).or_insert_with(|| self.image(src, mag, warns)).clone();
                mat.normal_scale = nt.get("scale").and_then(Json::num).unwrap_or(1.0) as f32;
            }
        }
        let rough = pbr.and_then(|p| p.get("roughnessFactor")).and_then(Json::num).unwrap_or(1.0) as f32;
        if rough < 0.9 {
            mat.shininess = (1.0 - rough) * 80.0 + 8.0;
            mat.specular = 0.5 * (1.0 - rough) + 0.1;
        }
        if let Some(e) = m.get("emissiveFactor") {
            let e = e.arr();
            mat.emissive = [0, 1, 2].map(|k| e.get(k).and_then(Json::num).unwrap_or(0.0) as f32);
        }
        mat.double_sided = m.get("doubleSided") == Some(&Json::Bool(true));
        mat.alpha_cut = match m.get("alphaMode").and_then(Json::str) {
            Some("MASK") => m.get("alphaCutoff").and_then(Json::num).unwrap_or(0.5) as f32,
            Some("BLEND") if f(3) >= 0.999 && mat.texture.as_ref().is_some_and(|t| t.has_transparency()) => {
                // a picture with holes (a tileset, foliage) is cut out like a mask: no sorting trouble, crisp edges
                0.5
            }
            Some("BLEND") => {
                mat.alpha = f(3).clamp(0.0, 1.0);
                0.0
            }
            _ => 0.0,
        };
        if m.get("extensions").and_then(|e| e.get("KHR_materials_unlit")).is_some() {
            mat.unlit = true;
        }
        mat
    }
}

fn node_matrix(n: &Json) -> Mat4 {
    if let Some(m) = n.get("matrix") {
        let a: Vec<f32> = m.arr().iter().filter_map(Json::num).map(|x| x as f32).collect();
        if a.len() == 16 {
            let mut r = Mat4::IDENTITY;
            for c in 0..4 {
                for row in 0..4 {
                    r.m[row][c] = a[c * 4 + row];
                }
            }
            return r;
        }
    }
    let vec = |key: &str, d: [f32; 3]| -> Vec3 {
        let a = n.get(key).map(Json::arr).unwrap_or(&[]);
        let g = |k: usize| a.get(k).and_then(Json::num).map(|x| x as f32).unwrap_or(d[k]);
        v3(g(0), g(1), g(2))
    };
    let r = n.get("rotation").map(Json::arr).unwrap_or(&[]);
    let q = if r.len() == 4 {
        let g = |k: usize| r[k].num().unwrap_or(0.0) as f32;
        Quat { x: g(0), y: g(1), z: g(2), w: g(3) }.norm()
    } else {
        Quat::IDENTITY
    };
    Mat4::trs(vec("translation", [0.0; 3]), q, vec("scale", [1.0; 3]))
}

/// Read a file next to the model: a relative path inside `dir` (no `..`, no absolute paths), or a `data:` URI.
fn resolve_uri(dir: Option<&Path>, uri: &str) -> Result<Vec<u8>, String> {
    if let Some(rest) = uri.strip_prefix("data:") {
        let (head, payload) = rest.split_once(',').ok_or("a data: URI without a comma")?;
        return if head.ends_with(";base64") { base64_decode(payload) } else { Ok(percent_decode(payload).into_bytes()) };
    }
    let dir = dir.ok_or_else(|| format!("'{uri}' is an external file, but this model was not loaded from a folder"))?;
    let rel = percent_decode(&uri.replace('\\', "/"));
    let rel = Path::new(&rel);
    if !rel.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)) {
        return Err(format!("'{uri}' points outside the model's folder"));
    }
    let full: PathBuf = dir.join(rel);
    std::fs::read(&full).map_err(|e| format!("{}: {e}", full.display()))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return Err("bad base64 data".into()),
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

// -------------------------------------------------------------------- MTL

fn parse_mtl(text: &str, dir: &Path, mats: &mut Vec<Material>, names: &mut HashMap<String, usize>, warns: &mut Vec<String>) {
    let mut cur: Option<usize> = None;
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let Some(key) = it.next() else { continue };
        let rest: Vec<&str> = it.collect();
        let num = |k: usize| rest.get(k).and_then(|s| s.parse::<f32>().ok());
        if key == "newmtl" {
            let name = rest.join(" ");
            mats.push(Material::default());
            cur = Some(mats.len() - 1);
            names.insert(name, mats.len() - 1);
            continue;
        }
        let Some(m) = cur.map(|i| &mut mats[i]) else { continue };
        match key {
            "Kd" => {
                if let (Some(r), Some(g), Some(b)) = (num(0), num(1), num(2)) {
                    m.color = [r, g, b];
                }
            }
            "Ke" => {
                if let (Some(r), Some(g), Some(b)) = (num(0), num(1), num(2)) {
                    m.emissive = [r, g, b];
                }
            }
            "Ks" => {
                if let (Some(r), Some(g), Some(b)) = (num(0), num(1), num(2)) {
                    m.specular = ((r + g + b) / 3.0).min(1.0);
                }
            }
            "Ns" => {
                if let Some(n) = num(0) {
                    m.shininess = n.clamp(0.0, 128.0);
                }
            }
            "map_Bump" | "map_bump" | "bump" | "norm" | "map_Kn" => {
                // options such as `-bm 0.8` come before the file name
                if let Some(path) = rest.last() {
                    if let Some(k) = rest.iter().position(|t| *t == "-bm") {
                        if let Some(v) = rest.get(k + 1).and_then(|v| v.parse::<f32>().ok()) {
                            m.normal_scale = v;
                        }
                    }
                    match resolve_uri(Some(dir), &path.replace('\\', "/")).and_then(|b| Texture::from_image(&b)) {
                        Ok(mut t) => {
                            t.bilinear = true;
                            m.normal_map = Some(Arc::new(t));
                        }
                        Err(e) => warn(warns, &format!("normal map {path} could not be used ({e})")),
                    }
                }
            }
            "map_Kd" => {
                if let Some(path) = rest.last() {
                    let loaded = resolve_uri(Some(dir), path).and_then(|b| Texture::from_image(&b));
                    match loaded {
                        Ok(mut t) => {
                            t.bilinear = Texture::default_smoothing(t.w, t.h);
                            m.texture = Some(Arc::new(t));
                            m.color = [1.0; 3];
                        }
                        Err(e) => warn(warns, &format!("texture {path} could not be used ({e}); only PNG and baseline JPEG are supported")),
                    }
                }
            }
            _ => {}
        }
    }
    // specular strength only matters with a highlight power
    for m in mats.iter_mut() {
        if m.shininess <= 1.0 {
            m.shininess = 0.0;
        }
    }
}

// -------------------------------------------------------------------- JSON

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn parse(s: &str) -> Result<Json, String> {
        let mut p = JsonParser { b: s.as_bytes(), i: 0 };
        let v = p.value(0)?;
        p.ws();
        if p.i != p.b.len() {
            return Err(p.err("extra text after the JSON"));
        }
        Ok(v)
    }
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(o) => o.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn at(&self, i: usize) -> Option<&Json> {
        match self {
            Json::Arr(a) => a.get(i),
            _ => None,
        }
    }
    pub fn num(&self) -> Option<f64> {
        match self {
            Json::Num(n) => Some(*n),
            _ => None,
        }
    }
    pub fn str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
    /// The items of an array (empty for anything else).
    pub fn arr(&self) -> &[Json] {
        match self {
            Json::Arr(a) => a,
            _ => &[],
        }
    }
}

struct JsonParser<'a> {
    b: &'a [u8],
    i: usize,
}

impl JsonParser<'_> {
    fn err(&self, m: &str) -> String {
        format!("JSON error at byte {}: {m}", self.i)
    }
    fn ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }
    fn lit(&mut self, word: &str, v: Json) -> Result<Json, String> {
        if self.b[self.i..].starts_with(word.as_bytes()) {
            self.i += word.len();
            Ok(v)
        } else {
            Err(self.err("unexpected text"))
        }
    }
    fn value(&mut self, depth: usize) -> Result<Json, String> {
        if depth > 200 {
            return Err(self.err("nested too deeply"));
        }
        self.ws();
        match self.b.get(self.i) {
            None => Err(self.err("unexpected end")),
            Some(b'n') => self.lit("null", Json::Null),
            Some(b't') => self.lit("true", Json::Bool(true)),
            Some(b'f') => self.lit("false", Json::Bool(false)),
            Some(b'"') => Ok(Json::Str(self.string()?)),
            Some(b'[') => {
                self.i += 1;
                let mut v = vec![];
                self.ws();
                if self.b.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(Json::Arr(v));
                }
                loop {
                    v.push(self.value(depth + 1)?);
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(Json::Arr(v));
                        }
                        _ => return Err(self.err("expected ',' or ']'")),
                    }
                }
            }
            Some(b'{') => {
                self.i += 1;
                let mut v = vec![];
                self.ws();
                if self.b.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(Json::Obj(v));
                }
                loop {
                    self.ws();
                    if self.b.get(self.i) != Some(&b'"') {
                        return Err(self.err("expected a key"));
                    }
                    let k = self.string()?;
                    self.ws();
                    if self.b.get(self.i) != Some(&b':') {
                        return Err(self.err("expected ':'"));
                    }
                    self.i += 1;
                    v.push((k, self.value(depth + 1)?));
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(Json::Obj(v));
                        }
                        _ => return Err(self.err("expected ',' or '}'")),
                    }
                }
            }
            Some(_) => {
                let start = self.i;
                while self.i < self.b.len() && matches!(self.b[self.i], b'+' | b'-' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                    self.i += 1;
                }
                std::str::from_utf8(&self.b[start..self.i]).ok().and_then(|s| s.parse::<f64>().ok()).map(Json::Num).ok_or_else(|| self.err("expected a value"))
            }
        }
    }
    fn hex4(&mut self) -> Result<u32, String> {
        let s = self.b.get(self.i..self.i + 4).and_then(|s| std::str::from_utf8(s).ok()).and_then(|s| u32::from_str_radix(s, 16).ok());
        self.i += 4;
        s.ok_or_else(|| self.err("bad \\u escape"))
    }
    fn string(&mut self) -> Result<String, String> {
        self.i += 1; // opening quote
        let mut out: Vec<u8> = vec![];
        loop {
            let c = *self.b.get(self.i).ok_or_else(|| self.err("unterminated string"))?;
            self.i += 1;
            match c {
                b'"' => return Ok(String::from_utf8_lossy(&out).into_owned()),
                b'\\' => {
                    let e = *self.b.get(self.i).ok_or_else(|| self.err("unterminated escape"))?;
                    self.i += 1;
                    let ch = match e {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let mut cp = self.hex4()?;
                            if (0xD800..0xDC00).contains(&cp) && self.b[self.i..].starts_with(b"\\u") {
                                self.i += 2;
                                let lo = self.hex4()?;
                                cp = 0x10000 + ((cp - 0xD800) << 10) + (lo.wrapping_sub(0xDC00) & 0x3FF);
                            }
                            char::from_u32(cp).unwrap_or('\u{fffd}')
                        }
                        _ => return Err(self.err("bad escape")),
                    };
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
                _ => out.push(c),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raster::Renderer;
    use cstlo::render::Framebuffer;

    fn f32s(v: &[f32]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    /// A unit-ish quad in the XY plane, x and y from -1 to 1, facing +Z, with UVs; plus a 2x2 PNG after it.
    fn quad_bin() -> (Vec<u8>, usize, usize) {
        quad_bin_png(cstlo::png::encode(2, 2, &[255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255]))
    }

    fn quad_bin_png(png: Vec<u8>) -> (Vec<u8>, usize, usize) {
        let mut bin = f32s(&[-1.0, -1.0, 0.0, 1.0, -1.0, 0.0, 1.0, 1.0, 0.0, -1.0, 1.0, 0.0]); // 0..48 positions
        bin.extend(f32s(&[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0])); // 48..96 normals
        bin.extend(f32s(&[0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0])); // 96..128 uvs
        for i in [0u16, 1, 2, 0, 2, 3] {
            bin.extend(i.to_le_bytes());
        } // 128..140 indices
        let png_at = bin.len();
        let png_len = png.len();
        bin.extend(png);
        (bin, png_at, png_len)
    }

    fn quad_json(png_at: usize, png_len: usize, bin_len: usize, uri: Option<&str>) -> String {
        let buffer = match uri {
            Some(u) => format!(r#"{{"byteLength":{bin_len},"uri":"{u}"}}"#),
            None => format!(r#"{{"byteLength":{bin_len}}}"#),
        };
        format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],
            "nodes":[{{"name":"root","translation":[1,2,3],"scale":[2,2,2],"children":[1]}},{{"name":"panel","mesh":0,"translation":[1,0,0]}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2}},"indices":3,"material":0}}]}}],
            "materials":[{{"pbrMetallicRoughness":{{"baseColorFactor":[0.25,1,1,1],"baseColorTexture":{{"index":0}},"roughnessFactor":0.3}},"doubleSided":true}}],
            "textures":[{{"source":0}}],"images":[{{"bufferView":4,"mimeType":"image/png"}}],
            "buffers":[{buffer}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":48}},{{"buffer":0,"byteOffset":48,"byteLength":48}},{{"buffer":0,"byteOffset":96,"byteLength":32}},{{"buffer":0,"byteOffset":128,"byteLength":12}},{{"buffer":0,"byteOffset":{png_at},"byteLength":{png_len}}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3"}},{{"bufferView":1,"componentType":5126,"count":4,"type":"VEC3"}},{{"bufferView":2,"componentType":5126,"count":4,"type":"VEC2"}},{{"bufferView":3,"componentType":5123,"count":6,"type":"SCALAR"}}]}}"#
        )
    }

    fn glb(json: &str, bin: &[u8]) -> Vec<u8> {
        let mut j = json.as_bytes().to_vec();
        while j.len() % 4 != 0 {
            j.push(b' ');
        }
        let mut b = bin.to_vec();
        while b.len() % 4 != 0 {
            b.push(0);
        }
        let total = 12 + 8 + j.len() + 8 + b.len();
        let mut out = b"glTF".to_vec();
        out.extend(2u32.to_le_bytes());
        out.extend((total as u32).to_le_bytes());
        out.extend((j.len() as u32).to_le_bytes());
        out.extend(0x4E4F534Au32.to_le_bytes());
        out.extend(&j);
        out.extend((b.len() as u32).to_le_bytes());
        out.extend(0x004E4942u32.to_le_bytes());
        out.extend(&b);
        out
    }

    fn b64(data: &[u8]) -> String {
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::new();
        for c in data.chunks(3) {
            let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
            for k in 0..4 {
                if k <= c.len() {
                    s.push(T[(n >> (18 - 6 * k) & 63) as usize] as char);
                } else {
                    s.push('=');
                }
            }
        }
        s
    }

    #[test]
    fn json_parses_nesting_escapes_numbers_and_rejects_junk() {
        let j = Json::parse(r#" {"a":[1,-2.5e1,true,null,"x\né😀"],"b":{"c":"d"}} "#).unwrap();
        assert_eq!(j.get("a").unwrap().at(1).unwrap().num(), Some(-25.0));
        assert_eq!(j.get("a").unwrap().at(4).unwrap().str(), Some("x\né😀"));
        assert_eq!(j.get("b").and_then(|b| b.get("c")).and_then(Json::str), Some("d"));
        assert!(Json::parse("{").is_err() && Json::parse(r#"{"a":1} x"#).is_err() && Json::parse(r#"{"a" 1}"#).is_err());
        assert!(Json::parse(&"[".repeat(500)).is_err(), "deep nesting is refused, not a stack overflow");
    }

    #[test]
    fn base64_and_percent_decoding() {
        assert_eq!(base64_decode("aGVsbG8gd29ybGQ=").unwrap(), b"hello world");
        assert_eq!(base64_decode("aGk").unwrap(), b"hi");
        assert!(base64_decode("a$b").is_err());
        assert_eq!(percent_decode("my%20tex%2Epng"), "my tex.png");
        assert_eq!(percent_decode("100%"), "100%");
    }

    #[test]
    fn a_glb_loads_with_hierarchy_material_and_embedded_texture() {
        let (bin, at, len) = quad_bin();
        let m = Model::from_glb(&glb(&quad_json(at, len, bin.len(), None), &bin), None).unwrap();
        assert_eq!(m.parts.len(), 1);
        assert_eq!(m.triangle_count(), 2);
        let (lo, hi) = m.bounds();
        // child x -1..1 plus its own +1 = 0..2, then the parent scales by 2 and moves by (1, 2, 3)
        assert!((lo - v3(1.0, 0.0, 3.0)).len() < 1e-4 && (hi - v3(5.0, 4.0, 3.0)).len() < 1e-4, "{lo:?} {hi:?}");
        let mat = &m.materials[m.parts[0].material];
        assert!((mat.color[0] - 0.5).abs() < 1e-4 && mat.double_sided && mat.shininess > 10.0);
        assert_eq!(mat.texture.as_ref().map(|t| t.w), Some(2));
        assert!(m.warnings.is_empty(), "{:?}", m.warnings);
        // normals survive the scale (uniform): still +Z
        assert!((m.parts[0].mesh.vertices[0].normal - Vec3::Z).len() < 1e-4);
    }

    #[test]
    fn a_gltf_with_a_data_uri_buffer_loads_and_a_missing_file_is_reported() {
        let (bin, at, len) = quad_bin();
        let uri = format!("data:application/octet-stream;base64,{}", b64(&bin));
        let m = Model::from_gltf(&quad_json(at, len, bin.len(), Some(&uri)), None, None).unwrap();
        assert_eq!(m.triangle_count(), 2);
        let err = Model::from_gltf(&quad_json(at, len, bin.len(), Some("quad.bin")), None, None).unwrap_err();
        assert!(err.contains("external file"), "{err}");
        let err = Model::from_gltf(&quad_json(at, len, bin.len(), Some("../../etc/passwd")), None, Some(Path::new("/tmp"))).unwrap_err();
        assert!(err.contains("outside"), "{err}");
    }

    #[test]
    fn broken_files_fail_with_messages_not_panics() {
        assert!(Model::from_glb(b"not a glb at all, really", None).unwrap_err().contains("GLB"));
        let (bin, at, len) = quad_bin();
        let mut bad = quad_json(at, len, bin.len(), None).replace(r#""count":6"#, r#""count":60"#);
        assert!(Model::from_glb(&glb(&bad, &bin), None).unwrap_err().contains("past the end"));
        bad = quad_json(at, len, bin.len(), None).replace(r#""componentType":5123"#, r#""componentType":5121"#);
        // u8 indices read from u16 data: values 0,0,1,0,... are valid vertex numbers, so this loads (garbled but safe)
        assert!(Model::from_glb(&glb(&bad, &bin), None).is_ok());
        let comp = quad_json(at, len, bin.len(), None).replace(r#""version":"2.0""#, r#""version":"2.0"},"extensionsRequired":["KHR_draco_mesh_compression""#);
        assert!(Model::from_glb(&glb(&comp, &bin), None).is_err());
        // truncated file
        let g = glb(&quad_json(at, len, bin.len(), None), &bin);
        assert!(Model::from_glb(&g[..g.len() - 30], None).is_err());
    }

    #[test]
    fn missing_normals_become_flat_and_triangle_strips_and_fans_work() {
        let positions = f32s(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0]);
        // a quad as a strip is 0,1,3,2; as a fan 0,1,2,3
        let bin_for = |idx: [u16; 4]| {
            let mut b = positions.clone();
            for i in idx {
                b.extend(i.to_le_bytes());
            }
            b
        };
        let bin = bin_for([0, 1, 2, 3]);
        let j = |mode: u32| {
            format!(
                r#"{{"asset":{{"version":"2.0"}},"nodes":[{{"mesh":0}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1,"mode":{mode}}}]}}],
                "buffers":[{{"byteLength":{}}}],"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":48}},{{"buffer":0,"byteOffset":48,"byteLength":8}}],
                "accessors":[{{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3"}},{{"bufferView":1,"componentType":5123,"count":4,"type":"SCALAR"}}]}}"#,
                bin.len()
            )
        };
        for mode in [5, 6] {
            let bin = if mode == 5 { bin_for([0, 1, 3, 2]) } else { bin.clone() };
            let m = Model::from_glb(&glb(&j(mode), &bin), None).unwrap();
            assert_eq!(m.triangle_count(), 2, "mode {mode}");
            // a strip (0,1,2),(2,1,3) and a fan (0,1,2),(0,2,3) both face +Z here
            let mesh = &m.parts[0].mesh;
            for t in 0..2 {
                let [a, b, c] = mesh.tri(t);
                assert!((b - a).cross(c - a).z > 0.0, "mode {mode} triangle {t} faces the camera");
            }
            assert!((mesh.vertices[0].normal - Vec3::Z).len() < 1e-4, "flat normals computed");
        }
    }

    #[test]
    fn a_loaded_model_renders_and_add_model_fits_it_to_a_height() {
        let (bin, at, len) = quad_bin();
        let m = Model::from_glb(&glb(&quad_json(at, len, bin.len(), None), &bin), None).unwrap();
        let mut s = Scene::default();
        s.ambient = [1.0; 3];
        let nodes = s.add_model(&m, v3(0.0, 0.0, 0.0), Some(2.0));
        assert_eq!(nodes.len(), 1);
        let n = &s.nodes[nodes[0]];
        // 4 tall becomes 2 tall: scale 0.5, and the middle (x 3, z 3) is moved onto the spot, feet at y = 0
        assert!((n.scale.x - 0.5).abs() < 1e-5 && (n.pos - v3(-1.5, 0.0, -1.5)).len() < 1e-4, "{:?} {:?}", n.scale, n.pos);
        s.camera.pos = v3(0.0, 1.0, 4.0);
        let mut fb = Framebuffer::new(64, 64);
        Renderer { threads: 1, ..Default::default() }.render(&s, &mut fb);
        let c = fb.get(32, 32);
        assert!(c.0 > 40 || c.1 > 40 || c.2 > 40, "the model is on screen: {c:?}");
    }

    fn jpeg_fixture(name: &str) -> Vec<u8> {
        std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../cstlo/tests/data/jpeg").join(name)).unwrap()
    }

    /// The quad file with a different image in place of its PNG.
    fn quad_with_image(image: &[u8], mime: &str) -> Vec<u8> {
        let (mut bin, at, _) = quad_bin();
        bin.truncate(at);
        bin.extend_from_slice(image);
        let json = quad_json(at, image.len(), bin.len(), None).replace("image/png", mime);
        glb(&json, &bin)
    }

    #[test]
    fn jpeg_textures_load_and_progressive_ones_fall_back_with_a_warning() {
        let m = Model::from_glb(&quad_with_image(&jpeg_fixture("420.jpg"), "image/jpeg"), None).unwrap();
        let mat = &m.materials[m.parts[0].material];
        assert_eq!(mat.texture.as_ref().map(|t| (t.w, t.h)), Some((37, 23)), "{:?}", m.warnings);
        assert!(m.warnings.is_empty());
        let m = Model::from_glb(&quad_with_image(&jpeg_fixture("progressive.jpg"), "image/jpeg"), None).unwrap();
        assert!(m.materials[m.parts[0].material].texture.is_none());
        assert!(m.warnings.iter().any(|w| w.contains("progressive")), "{:?}", m.warnings);
    }

    #[test]
    fn gltf_normal_maps_load_with_their_strength_and_tangents_are_made_when_missing() {
        let (bin, at, len) = quad_bin();
        let with_map = quad_json(at, len, bin.len(), None).replace(r#""doubleSided":true}"#, r#""doubleSided":true,"normalTexture":{"index":0,"scale":0.5}}"#);
        let m = Model::from_glb(&glb(&with_map, &bin), None).unwrap();
        let mat = &m.materials[m.parts[0].material];
        assert!(mat.normal_map.is_some() && (mat.normal_scale - 0.5).abs() < 1e-6);
        assert!(m.parts[0].mesh.has_tangents(), "tangents were computed from the UVs");
        // the model's quad has UVs running right and down the wall, like an image, and it was scaled and moved
        let t = m.parts[0].mesh.vertices[0].tangent;
        assert!((v3(t[0], t[1], t[2]) - Vec3::X).len() < 1e-4 && t[3] == 1.0, "{t:?}");
        // without a normal map nothing is computed
        let plain = Model::from_glb(&glb(&quad_json(at, len, bin.len(), None), &bin), None).unwrap();
        assert!(!plain.parts[0].mesh.has_tangents());
        // a file's own TANGENT data is used as given
        let mut bin2 = bin.clone();
        let tan_at = bin2.len();
        for _ in 0..4 {
            bin2.extend(f32s(&[0.0, 1.0, 0.0, -1.0]));
        }
        // append the tangent data as one more view and accessor, and point TANGENT at it
        let j = with_map
            .replace(r#""TEXCOORD_0":2"#, r#""TEXCOORD_0":2,"TANGENT":4"#)
            .replace(r#""type":"SCALAR"}]"#, r#""type":"SCALAR"},{"bufferView":5,"componentType":5126,"count":4,"type":"VEC4"}]"#)
            .replace(&format!(r#""byteOffset":{at},"byteLength":{len}}}]"#), &format!(r#""byteOffset":{at},"byteLength":{len}}},{{"buffer":0,"byteOffset":{tan_at},"byteLength":64}}]"#))
            .replace(&format!(r#""byteLength":{}}}"#, bin.len()), &format!(r#""byteLength":{}}}"#, bin2.len()));
        let m = Model::from_glb(&glb(&j, &bin2), None).unwrap_or_else(|e| panic!("{e}\n{j}"));
        let t = m.parts[0].mesh.vertices[0].tangent;
        assert!(t[3] == -1.0 && t[1] > 0.99, "the file's tangent (0,1,0,-1) is kept, direction moved by the node transform: {t:?}");
    }

    #[test]
    fn obj_with_mtl_gets_parts_colours_and_textures() {
        let dir = std::env::temp_dir().join(format!("prism-obj-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("tex.png"), cstlo::png::encode(1, 1, &[10, 200, 30, 255])).unwrap();
        std::fs::write(dir.join("n.png"), cstlo::png::encode(1, 1, &[128, 128, 255, 255])).unwrap();
        std::fs::write(dir.join("a.mtl"), "newmtl red\nKd 1 0 0\nNs 50\nKs 0.5 0.5 0.5\nnewmtl skin\nKd 0.5 0.5 0.5\nmap_Kd tex.png\nmap_Bump -bm 0.7 n.png\n").unwrap();
        std::fs::write(
            dir.join("a.obj"),
            "mtllib a.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nv 1 1 0\nusemtl red\nf 1 2 3\nusemtl skin\nf 2 4 3\nusemtl ghost\nf 1 2 4\n",
        )
        .unwrap();
        let m = Model::load(&dir.join("a.obj")).unwrap();
        assert_eq!(m.parts.len(), 3);
        assert_eq!(m.name, "a");
        assert_eq!(m.materials[m.parts[0].material].color, [1.0, 0.0, 0.0]);
        assert!(m.materials[m.parts[0].material].shininess > 40.0);
        assert!(m.materials[m.parts[1].material].texture.is_some());
        let skin = &m.materials[m.parts[1].material];
        assert!(skin.normal_map.is_some() && (skin.normal_scale - 0.7).abs() < 1e-6, "map_Bump with -bm");
        assert!(m.parts[1].mesh.has_tangents() && !m.parts[0].mesh.has_tangents());
        assert_eq!(m.parts[2].material, m.materials.len() - 1, "an unknown material falls back to the plain default");
        assert!(Model::load(&dir.join("nope.fbx")).unwrap_err().contains("don't know how"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ------------------------------------------------------------ Crocotile 3D style pixel-art exports

    fn quad_with_png(png: Vec<u8>, patch: impl Fn(String) -> String) -> Model {
        let (bin, at, len) = quad_bin_png(png);
        let json = patch(quad_json(at, len, bin.len(), None));
        Model::from_glb(&glb(&json, &bin), None).unwrap()
    }

    #[test]
    fn a_nearest_sampler_keeps_textures_crisp_and_a_linear_one_smooths_them() {
        let png = || cstlo::png::encode(2, 2, &[255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255]);
        let crisp = quad_with_png(png(), |j| j.replace(r#""textures":[{"source":0}]"#, r#""textures":[{"source":0,"sampler":0}],"samplers":[{"magFilter":9728,"minFilter":9728}]"#));
        assert!(!crisp.materials[0].texture.as_ref().unwrap().bilinear, "NEAREST is honoured");
        let smooth = quad_with_png(png(), |j| j.replace(r#""textures":[{"source":0}]"#, r#""textures":[{"source":0,"sampler":0}],"samplers":[{"magFilter":9729}]"#));
        assert!(smooth.materials[0].texture.as_ref().unwrap().bilinear, "LINEAR is honoured");
        // no sampler at all: a tiny picture is taken to be pixel art
        let none = quad_with_png(png(), |j| j);
        assert!(!none.materials[0].texture.as_ref().unwrap().bilinear);
        assert!(Texture::default_smoothing(512, 512) && !Texture::default_smoothing(128, 64));
    }

    #[test]
    fn a_blend_material_with_holes_in_its_picture_becomes_a_cut_out() {
        let holey = cstlo::png::encode(2, 1, &[255, 0, 0, 255, 0, 0, 0, 0]);
        let m = quad_with_png(holey.clone(), |j| j.replace(r#""doubleSided":true"#, r#""doubleSided":true,"alphaMode":"BLEND""#).replace("[0.25,1,1,1]", "[1,1,1,1]"));
        assert_eq!(m.materials[0].alpha_cut, 0.5);
        assert_eq!(m.materials[0].alpha, 1.0);
        // a genuinely see-through factor stays blended
        let m = quad_with_png(holey, |j| j.replace(r#""doubleSided":true"#, r#""doubleSided":true,"alphaMode":"BLEND""#).replace("[0.25,1,1,1]", "[1,1,1,0.4]"));
        assert_eq!(m.materials[0].alpha_cut, 0.0);
        assert!((m.materials[0].alpha - 0.4).abs() < 1e-6);
        // an opaque picture under BLEND with alpha 1 is just opaque
        let solid = cstlo::png::encode(1, 1, &[10, 20, 30, 255]);
        let m = quad_with_png(solid, |j| j.replace(r#""doubleSided":true"#, r#""doubleSided":true,"alphaMode":"BLEND""#).replace("[0.25,1,1,1]", "[1,1,1,1]"));
        assert_eq!((m.materials[0].alpha_cut, m.materials[0].alpha), (0.0, 1.0));
    }

    #[test]
    fn a_mirrored_instance_still_faces_outward() {
        // Crocotile exports mirrored copies as negative scales
        let m = quad_with_png(cstlo::png::encode(1, 1, &[1, 2, 3, 255]), |j| j.replace(r#""scale":[2,2,2]"#, r#""scale":[-2,2,2]"#));
        let mesh = &m.parts[0].mesh;
        for t in mesh.indices.chunks_exact(3) {
            let (a, b, c) = (mesh.vertices[t[0] as usize], mesh.vertices[t[1] as usize], mesh.vertices[t[2] as usize]);
            let n = (b.pos - a.pos).cross(c.pos - a.pos);
            assert!(n.dot(a.normal) > 0.0, "the winding follows the mirror");
        }
    }
}
