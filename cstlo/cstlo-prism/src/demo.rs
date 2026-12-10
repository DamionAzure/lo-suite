//! A ready-made scene to look at and walk around: a hall with a brick floor, pillars, a ramp, shapes and torches.
use crate::math::*;
use crate::mesh::Mesh;
use crate::scene::*;
use crate::texture::Texture;

/// Build a pixel-art picture from text rows: each character picks a palette index through `key`
/// (`'.'` or an unknown character is see-through).
pub fn art_from_rows(name: &str, rows: &[&str], key: &[(char, u8)]) -> cstlo::art::SpriteArt {
    let w = rows.iter().map(|r| r.chars().count()).max().unwrap_or(1);
    let mut art = cstlo::art::SpriteArt::new(name, w, rows.len());
    for (y, r) in rows.iter().enumerate() {
        for (x, ch) in r.chars().enumerate() {
            art.frames[0].px[y * w + x] = key.iter().find(|k| k.0 == ch).map(|k| k.1);
        }
    }
    art
}

/// A little lantern keeper, 10 by 16 pixels.
pub fn keeper() -> cstlo::art::SpriteArt {
    art_from_rows("keeper", &[
        "...1111...", "..111111..", "..1ffff1..", "..f0ff0f..", "..ffffff..", "...ffff...", "..bbbbbb..", ".bbbbbbbb.",
        ".bbbbbbbb.", "f.bbbbbb.f", "f.bbyybb.f", "..bbbbbb..", "..bbbbbb..", "..dd..dd..", "..dd..dd..", ".kkk..kkk.",
    ], &[('1', 4), ('f', 15), ('0', 0), ('b', 12), ('y', 7), ('d', 1), ('k', 0)])
}

/// A green slime, 12 by 8 pixels.
pub fn slime() -> cstlo::art::SpriteArt {
    art_from_rows("slime", &[
        "....gggg....", "..gggggggg..", ".ggGggggGgg.", ".gggggggggg.", "ggg0gggg0ggg", "gggggggggggg", "gggggggggggg", ".gggggggggg.",
    ], &[('g', 9), ('G', 10), ('0', 0)])
}

pub fn hall() -> Scene {
    let mut s = Scene::default();
    s.sky = Sky { sun: v3(0.4, 0.5, 0.3), ..Default::default() };
    s.ambient = [0.35, 0.35, 0.42];
    s.fog = Some(Fog { color: [0.55, 0.62, 0.75], start: 18.0, end: 60.0 });
    s.shadows = crate::ShadowSettings::on();
    s.lights.push(Light::Directional { dir: v3(-0.4, -0.8, -0.3), color: [1.0, 0.95, 0.85] });

    // the same brick pattern in white and black is a height map: the mortar sinks into grooves that torchlight catches
    let bricks = Texture::bricks(32, [150, 80, 60], [90, 90, 90]);
    let heights = Texture::bricks(32, [255, 255, 255], [0, 0, 0]);
    let stone = s.add_material(Material::textured(bricks).with_normal_map(heights.bump_to_normal(1.3), 1.0));
    let tangents = |mut m: Mesh| {
        m.compute_tangents();
        m
    };
    let floor_mat = s.add_material(Material::textured(Texture::checker(32, 4, [170, 160, 140], [110, 100, 90])));
    let metal = s.add_material(Material::color(0.7, 0.75, 0.9).shiny(48.0, 0.9));
    let gold = s.add_material(Material::color(1.0, 0.75, 0.2).shiny(24.0, 0.7));
    let torch = s.add_material(Material::glow(1.0, 0.6, 0.2));

    let floor = s.add_mesh(Mesh::plane(40.0, 40.0, 1, 1).uv_scaled(10.0, 10.0));
    let wall = s.add_mesh(tangents(Mesh::cuboid(40.0, 6.0, 0.6).uv_scaled(8.0, 1.5)));
    let pillar = s.add_mesh(tangents(Mesh::cylinder(0.6, 6.0, 16).uv_scaled(2.0, 2.0)));
    let ramp = s.add_mesh(tangents(Mesh::ramp(4.0, 1.5, 6.0)));
    let ball = s.add_mesh(Mesh::sphere(0.8, 24, 16));
    let cube = s.add_mesh(Mesh::cube(1.2));
    let flame = s.add_mesh(Mesh::sphere(0.18, 8, 6));

    s.add_node(Node::new("floor", floor, floor_mat).solid());
    for (name, p, r) in [("wall_n", v3(0.0, 3.0, -20.0), 0.0), ("wall_s", v3(0.0, 3.0, 20.0), 0.0), ("wall_e", v3(20.0, 3.0, 0.0), 1.0), ("wall_w", v3(-20.0, 3.0, 0.0), 1.0)] {
        s.add_node(Node::new(name, wall, stone).at(p).rotated(Quat::axis_angle(Vec3::Y, r * std::f32::consts::FRAC_PI_2)).solid());
    }
    for i in 0..4 {
        let x = if i % 2 == 0 { -6.0 } else { 6.0 };
        let z = -4.0 - (i / 2) as f32 * 8.0;
        let pi = s.add_node(Node::new(&format!("pillar{i}"), pillar, stone).at(v3(x, 3.0, z)).solid());
        let _ = pi;
        s.add_node(Node::new(&format!("torch{i}"), flame, torch).at(v3(x * 0.9, 2.2, z + 0.9)));
        s.lights.push(Light::Point { pos: v3(x * 0.9, 2.2, z + 0.9), color: [1.0, 0.6, 0.3], range: 9.0 });
    }
    s.add_node(Node::new("ramp", ramp, stone).at(v3(10.0, 0.0, 6.0)).solid());
    s.add_node(Node::new("ball", ball, metal).at(v3(-3.0, 0.8, 3.0)).solid());
    // (decorative: collision is built once, so things that move are not solid)
    let c = s.add_node(Node::new("cube", cube, gold).at(v3(3.0, 1.2, 2.0)));
    s.add_node(Node::new("orbit", flame, torch).at(v3(1.6, 0.0, 0.0)).child_of(c));
    s.add_sprite(&keeper(), 0, v3(-1.5, 0.0, 6.0), 1.7);
    s.add_sprite(&slime(), 0, v3(2.0, 0.0, 8.0), 0.8);
    s.camera.pos = v3(0.0, 1.7, 12.0);
    s
}

/// Rolling hills with trees and rocks to walk over: a 161 by 161 point heightmap (about 51,000 triangles) with a
/// level clearing at the start. Returns the scene and its terrain, so you can place things with `height_at`.
pub fn hills() -> (Scene, crate::Terrain) {
    let terrain = crate::Terrain::hills(161, 161, 1.0, 21, 14.0, 55.0, 8.0);
    let mut s = Scene::default();
    s.sky = Sky { zenith: [0.2, 0.42, 0.85], horizon: [0.75, 0.85, 0.95], ground: [0.3, 0.3, 0.3], sun: v3(-0.5, 0.45, -0.4) };
    s.ambient = [0.42, 0.46, 0.55];
    s.fog = Some(Fog { color: [0.72, 0.82, 0.93], start: 35.0, end: 110.0 });
    s.shadows = crate::ShadowSettings::on();
    s.lights.push(Light::Directional { dir: v3(0.5, -0.45, 0.4), color: [1.0, 0.93, 0.8] });
    let ground_mat = s.add_material(Material::color(1.0, 1.0, 1.0));
    let ground = s.add_mesh(terrain.mesh());
    s.add_node(Node::new("terrain", ground, ground_mat).solid());

    let bark = s.add_material(Material::color(0.4, 0.28, 0.18));
    let leaf_a = s.add_material(Material::color(0.16, 0.42, 0.2));
    let leaf_b = s.add_material(Material::color(0.22, 0.52, 0.24));
    let stone = s.add_material(Material::color(0.5, 0.5, 0.52).shiny(16.0, 0.2));
    let trunk = s.add_mesh(Mesh::cylinder(0.22, 1.8, 10));
    let low = s.add_mesh(Mesh::cone(1.5, 2.6, 14));
    let high = s.add_mesh(Mesh::cone(1.0, 2.2, 14));
    let rock = s.add_mesh(Mesh::sphere(1.0, 12, 8));

    // scatter by a cheap hash so the same hills always get the same trees
    let mut seed = 0x2545_F491u32;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 8) as f32 / 16_777_216.0
    };
    let (lo, hi) = terrain.min_max();
    let (mut trees, mut rocks) = (0, 0);
    for _ in 0..900 {
        let (x, z) = (rnd() * 150.0 - 75.0, rnd() * 150.0 - 75.0);
        let (h, n) = (terrain.height_at(x, z), terrain.normal_at(x, z));
        let kind = rnd();
        if x * x + z * z < 100.0 || n.y < 0.88 || h > lo + (hi - lo) * 0.78 || h < lo + (hi - lo) * 0.2 {
            continue;
        }
        if kind < 0.8 && trees < 160 {
            let sc = 0.8 + rnd() * 0.7;
            let k = v3(sc, sc, sc);
            s.add_node(Node::new("trunk", trunk, bark).at(v3(x, h + 0.9 * sc, z)).scaled(k).solid());
            s.add_node(Node::new("pine", low, leaf_a).at(v3(x, h + 1.2 * sc, z)).scaled(k));
            s.add_node(Node::new("pine", high, leaf_b).at(v3(x, h + 2.9 * sc, z)).scaled(k));
            trees += 1;
        } else if rocks < 50 {
            let sc = 0.5 + rnd() * 1.1;
            s.add_node(Node::new("rock", rock, stone).at(v3(x, h + 0.2 * sc, z)).scaled(v3(sc * 1.3, sc * 0.8, sc)).rotated(Quat::axis_angle(Vec3::Y, rnd() * 6.28)).solid());
            rocks += 1;
        }
    }
    // lakes fill the valleys below the sand line (the clearing at the start stays well above them)
    let level = (lo + (hi - lo) * 0.17).min(-0.8);
    s.add_water_waves(level, 170.0, [0.05, 0.3, 0.42], 0.55, crate::water::Waves::calm(), 96);
    s.camera.pos = v3(0.0, 1.7, 0.0);
    (s, terrain)
}

/// Advance the animated bits (the cube spins and bobs) to time `t` seconds.
pub fn animate(s: &mut Scene, t: f32) {
    s.face_camera();
    if let Some(i) = s.find("cube") {
        s.nodes[i].rot = Quat::euler(t * 0.8, t * 0.5, 0.0);
        s.nodes[i].pos.y = 1.4 + (t * 1.5).sin() * 0.2;
    }
}

/// A small skinned, animated model built in code, as a binary glTF: a 4 m tall tentacle with four joints and two
/// clips, "wave" (bends side to side and bobs) and "sway" (a slow lean). It exists so skeletal animation can be
/// tried, tested and shown without any outside file; load it with `Model::from_glb(&demo::sample_tentacle_glb(), None)`.
pub fn sample_tentacle_glb() -> Vec<u8> {
    const SIDES: usize = 8;
    const RINGS: usize = 9; // every half metre from y = 0 to 4
    let f32s = |v: &[f32]| -> Vec<u8> { v.iter().flat_map(|x| x.to_le_bytes()).collect() };
    let mut pos = vec![];
    let mut nor = vec![];
    let mut joints: Vec<u8> = vec![];
    let mut weights = vec![];
    for r in 0..RINGS {
        let y = r as f32 * 0.5;
        let radius = 0.28 - 0.04 * y; // tapers toward the tip
        let f = y.min(3.0);
        let j = (f.floor() as usize).min(2);
        let t = f - j as f32;
        for s in 0..SIDES {
            let a = s as f32 / SIDES as f32 * std::f32::consts::TAU;
            pos.extend([a.cos() * radius, y, a.sin() * radius]);
            nor.extend([a.cos(), 0.0, a.sin()]);
            joints.extend([j as u8, j as u8 + 1, 0, 0]);
            weights.extend([1.0 - t, t, 0.0, 0.0]);
        }
    }
    let mut idx: Vec<u16> = vec![];
    for r in 0..RINGS - 1 {
        for s in 0..SIDES {
            let (a, b) = ((r * SIDES + s) as u16, (r * SIDES + (s + 1) % SIDES) as u16);
            let (c, d) = (a + SIDES as u16, b + SIDES as u16);
            idx.extend([a, c, b, b, c, d]);
        }
    }
    // joint k sits at y = k; inverse bind matrices are column-major translations by -k
    let mut ibm = vec![];
    for k in 0..4 {
        let mut m = [0.0f32; 16];
        m[0] = 1.0;
        m[5] = 1.0;
        m[10] = 1.0;
        m[15] = 1.0;
        m[13] = -(k as f32);
        ibm.extend(m);
    }
    let quat = |deg: f32| {
        let h = deg.to_radians() * 0.5;
        [0.0, 0.0, h.sin(), h.cos()]
    };
    let wave_t = [0.0f32, 0.5, 1.0, 1.5, 2.0];
    let mut wave_rot = vec![];
    for (phase, amp) in [(0.0f32, 25.0f32), (0.7, 30.0), (1.4, 35.0)] {
        for k in 0..5 {
            wave_rot.extend(quat(amp * (k as f32 / 4.0 * std::f32::consts::TAU + phase).sin()));
        }
    }
    let bob = [0.0f32, 0.0, 0.0, 0.0, 0.15, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let sway_t = [0.0f32, 2.0, 4.0];
    let sway: Vec<f32> = [0.0, 12.0, 0.0].iter().flat_map(|d| quat(*d)).collect();

    let mut bin: Vec<u8> = vec![];
    let mut views = vec![];
    let mut accessors = vec![];
    let mut add = |bin: &mut Vec<u8>, data: &[u8], comp: u32, ty: &str, count: usize, norm: bool, target: Option<u32>| {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        views.push(format!(r#"{{"buffer":0,"byteOffset":{},"byteLength":{}{}}}"#, bin.len(), data.len(), target.map_or(String::new(), |t| format!(r#","target":{t}"#))));
        bin.extend_from_slice(data);
        accessors.push(format!(r#"{{"bufferView":{},"componentType":{comp},"count":{count},"type":"{ty}"{}}}"#, views.len() - 1, if norm { r#","normalized":false"# } else { "" }));
        accessors.len() - 1
    };
    let n = RINGS * SIDES;
    let a_pos = add(&mut bin, &f32s(&pos), 5126, "VEC3", n, false, Some(34962));
    let a_nor = add(&mut bin, &f32s(&nor), 5126, "VEC3", n, false, Some(34962));
    let a_joints = add(&mut bin, &joints, 5121, "VEC4", n, false, Some(34962));
    let a_weights = add(&mut bin, &f32s(&weights), 5126, "VEC4", n, false, Some(34962));
    let a_idx = add(&mut bin, &idx.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>(), 5123, "SCALAR", idx.len(), false, Some(34963));
    let a_ibm = add(&mut bin, &f32s(&ibm), 5126, "MAT4", 4, false, None);
    let a_wt = add(&mut bin, &f32s(&wave_t), 5126, "SCALAR", 5, false, None);
    let a_wr = [0, 1, 2].map(|j| add(&mut bin, &f32s(&wave_rot[j * 20..j * 20 + 20]), 5126, "VEC4", 5, false, None));
    let a_bob = add(&mut bin, &f32s(&bob), 5126, "VEC3", 5, false, None);
    let a_st = add(&mut bin, &f32s(&sway_t), 5126, "SCALAR", 3, false, None);
    let a_sr = add(&mut bin, &f32s(&sway), 5126, "VEC4", 3, false, None);
    let json = format!(
        r#"{{"asset":{{"version":"2.0","generator":"cstlo-prism demo"}},"scene":0,"scenes":[{{"nodes":[0,4]}}],
"nodes":[{{"name":"root","children":[1]}},{{"name":"mid","translation":[0,1,0],"children":[2]}},{{"name":"upper","translation":[0,1,0],"children":[3]}},{{"name":"tip","translation":[0,1,0]}},{{"name":"tentacle","mesh":0,"skin":0}}],
"skins":[{{"joints":[0,1,2,3],"inverseBindMatrices":{a_ibm}}}],
"materials":[{{"name":"flesh","pbrMetallicRoughness":{{"baseColorFactor":[0.55,0.14,0.3,1],"roughnessFactor":0.4}}}}],
"meshes":[{{"name":"tentacle","primitives":[{{"attributes":{{"POSITION":{a_pos},"NORMAL":{a_nor},"JOINTS_0":{a_joints},"WEIGHTS_0":{a_weights}}},"indices":{a_idx},"material":0}}]}}],
"animations":[
{{"name":"wave","samplers":[{{"input":{a_wt},"output":{},"interpolation":"LINEAR"}},{{"input":{a_wt},"output":{},"interpolation":"LINEAR"}},{{"input":{a_wt},"output":{},"interpolation":"LINEAR"}},{{"input":{a_wt},"output":{a_bob},"interpolation":"LINEAR"}}],
"channels":[{{"sampler":0,"target":{{"node":1,"path":"rotation"}}}},{{"sampler":1,"target":{{"node":2,"path":"rotation"}}}},{{"sampler":2,"target":{{"node":3,"path":"rotation"}}}},{{"sampler":3,"target":{{"node":0,"path":"translation"}}}}]}},
{{"name":"sway","samplers":[{{"input":{a_st},"output":{a_sr},"interpolation":"LINEAR"}}],"channels":[{{"sampler":0,"target":{{"node":1,"path":"rotation"}}}}]}}],
"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}]}}"#,
        a_wr[0],
        a_wr[1],
        a_wr[2],
        { while bin.len() % 4 != 0 { bin.push(0); } bin.len() },
        views.join(","),
        accessors.join(","),
    );
    let mut jb = json.into_bytes();
    while jb.len() % 4 != 0 {
        jb.push(b' ');
    }
    let total = 12 + 8 + jb.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend(b"glTF");
    out.extend(2u32.to_le_bytes());
    out.extend((total as u32).to_le_bytes());
    out.extend((jb.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(&jb);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(&bin);
    out
}

#[cfg(test)]
mod anim_tests {
    use super::*;
    use crate::model::Model;

    fn tentacle() -> Model {
        Model::from_glb(&sample_tentacle_glb(), None).expect("the sample loads")
    }

    #[test]
    fn the_sample_loads_with_a_skeleton_and_two_clips() {
        let m = tentacle();
        assert!(m.warnings.is_empty(), "{:?}", m.warnings);
        assert_eq!(m.rig.nodes.len(), 5);
        assert_eq!(m.rig.nodes[2].parent, Some(1));
        let names: Vec<_> = m.clips.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["wave", "sway"]);
        assert!((m.clips[0].duration - 2.0).abs() < 1e-6);
        assert_eq!(m.parts.len(), 1);
        let skin = m.parts[0].skin.as_ref().expect("skinned");
        assert_eq!(skin.joints.len(), 4);
        // the rest pose is the straight tentacle, 4 m tall
        let (lo, hi) = m.bounds();
        assert!(lo.y.abs() < 1e-4 && (hi.y - 4.0).abs() < 1e-4, "{lo:?} {hi:?}");
    }

    #[test]
    fn the_sample_faces_outward() {
        let m = tentacle();
        let mesh = &m.parts[0].mesh;
        for t in mesh.indices.chunks_exact(3) {
            let (a, b, c) = (mesh.vertices[t[0] as usize], mesh.vertices[t[1] as usize], mesh.vertices[t[2] as usize]);
            let n = (b.pos - a.pos).cross(c.pos - a.pos);
            assert!(n.dot(a.normal) > 0.0, "a triangle faces inward");
        }
    }

    #[test]
    fn playing_a_clip_bends_the_tentacle_and_the_tip_moves() {
        let m = tentacle();
        let mut scene = Scene::default();
        let (nodes, mut anim) = scene.add_animated_model(&m, v3(0.0, 0.0, 0.0), None);
        assert_eq!(anim.nodes(), nodes);
        let tip = |s: &Scene| s.meshes[s.nodes[nodes[0]].mesh].vertices.iter().map(|v| v.pos).fold(Vec3::ZERO, |a, p| if p.y > a.y { p } else { a });
        let rest_tip = tip(&scene);
        assert!((rest_tip.y - 4.0).abs() < 1e-3);
        anim.set_pose(&mut scene, 0, 0.5);
        let bent = tip(&scene);
        assert!(bent.x.abs() > 0.3 || bent.z.abs() > 0.3, "the tip swung sideways: {bent:?}");
        assert!(bent.y < 4.0, "bending shortens the reach");
        // the base ring rides the root, which the clip bobs up by 0.15 at t = 0.5
        let base = scene.meshes[scene.nodes[nodes[0]].mesh].vertices[0].pos;
        assert!((base.y - 0.15).abs() < 1e-3, "{base:?}");
        // the clip loops seamlessly: its last key equals its first
        anim.looping = false;
        anim.set_pose(&mut scene, 0, 0.0);
        let first = tip(&scene);
        anim.set_pose(&mut scene, 0, 2.0);
        assert!((tip(&scene) - first).len() < 1e-3);
    }

    #[test]
    fn update_advances_loops_and_crossfades() {
        let m = tentacle();
        let mut scene = Scene::default();
        let (nodes, mut anim) = scene.add_animated_model(&m, Vec3::ZERO, None);
        assert_eq!(anim.playing(), Some(0), "first clip starts on its own");
        let snapshot = |s: &Scene| s.meshes[s.nodes[nodes[0]].mesh].vertices.last().unwrap().pos;
        anim.update(&mut scene, 0.5);
        assert!((anim.time() - 0.5).abs() < 1e-6);
        let a = snapshot(&scene);
        anim.update(&mut scene, 1.75); // wraps past the 2 s end
        assert!((anim.time() - 0.25).abs() < 1e-5);
        assert!((snapshot(&scene) - a).len() > 1e-3);
        // crossfade to sway: halfway through the fade the pose sits between the two clips
        assert!(anim.play("sway", 1.0));
        assert!(!anim.play("nonexistent", 0.0));
        anim.update(&mut scene, 0.5);
        let mid = snapshot(&scene);
        anim.update(&mut scene, 0.6); // fade over
        let done = snapshot(&scene);
        assert!((mid - done).len() > 1e-3, "the blend differs from the finished pose");
        assert_eq!(anim.playing(), Some(1));
    }

    #[test]
    fn a_one_shot_clip_finishes() {
        let m = tentacle();
        let mut scene = Scene::default();
        let (_, mut anim) = scene.add_animated_model(&m, Vec3::ZERO, None);
        anim.looping = false;
        for _ in 0..50 {
            anim.update(&mut scene, 0.1);
        }
        assert!(anim.finished);
        assert!((anim.time() - anim.clip_duration(0)).abs() < 1e-6);
    }

    #[test]
    fn animated_models_keep_their_placement_and_height_scaling() {
        let m = tentacle();
        let mut scene = Scene::default();
        let (nodes, mut anim) = scene.add_animated_model(&m, v3(10.0, 0.0, 0.0), Some(2.0));
        anim.update(&mut scene, 0.3);
        let w = scene.world_matrix(nodes[0]);
        let top = scene.meshes[scene.nodes[nodes[0]].mesh].vertices.iter().map(|v| w.point(v.pos).y).fold(0.0f32, f32::max);
        assert!(top <= 2.0 + 1e-3 && top > 1.5, "scaled to about 2 m: {top}");
        let x = w.point(scene.meshes[scene.nodes[nodes[0]].mesh].vertices[0].pos).x;
        assert!((x - 10.0).abs() < 0.5, "stands where it was put");
    }

    #[test]
    fn a_rigid_animated_node_moves_without_a_skin() {
        // a glTF with one cube hanging on a node that a clip translates
        let bin: Vec<u8> = {
            let mut b = vec![];
            for v in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
                b.extend(v.iter().flat_map(|x| x.to_le_bytes()));
            }
            for t in [0.0f32, 1.0] {
                b.extend(t.to_le_bytes());
            }
            for v in [[0.0f32, 0.0, 0.0], [0.0, 0.0, 5.0]] {
                b.extend(v.iter().flat_map(|x| x.to_le_bytes()));
            }
            b
        };
        let b64 = {
            const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let mut o = String::new();
            for c in bin.chunks(3) {
                let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
                for k in 0..4 {
                    if k <= c.len() { o.push(T[(n >> (18 - 6 * k) & 63) as usize] as char) } else { o.push('=') }
                }
            }
            o
        };
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"name":"mover","mesh":0,"translation":[1,0,0]}}],
"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}],
"animations":[{{"name":"slide","samplers":[{{"input":1,"output":2,"interpolation":"LINEAR"}}],"channels":[{{"sampler":0,"target":{{"node":0,"path":"translation"}}}}]}}],
"buffers":[{{"byteLength":{},"uri":"data:application/octet-stream;base64,{b64}"}}],
"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":8}},{{"buffer":0,"byteOffset":44,"byteLength":24}}],
"accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}},{{"bufferView":1,"componentType":5126,"count":2,"type":"SCALAR"}},{{"bufferView":2,"componentType":5126,"count":2,"type":"VEC3"}}]}}"#,
            bin.len()
        );
        let m = Model::from_gltf(&json, None, None).unwrap();
        assert!(m.parts[0].skin.is_none() && m.parts[0].node == Some(0));
        assert_eq!(m.clips.len(), 1);
        let mut scene = Scene::default();
        let (nodes, mut anim) = scene.add_animated_model(&m, Vec3::ZERO, None);
        assert_eq!(anim.nodes(), nodes, "a node that a clip moves is animated");
        let x0 = scene.meshes[0].vertices[1].pos; // rest: baked with translation 1
        assert!((x0 - v3(2.0, 0.0, 0.0)).len() < 1e-5);
        anim.looping = false; // so that exactly the end time is the last key, not the loop's start
        anim.set_pose(&mut scene, 0, 1.0); // the clip says translation (0,0,5)
        assert!((scene.meshes[0].vertices[1].pos - v3(1.0, 0.0, 5.0)).len() < 1e-4, "{:?}", scene.meshes[0].vertices[1].pos);
    }

    #[test]
    fn a_static_model_gets_no_animated_parts() {
        let m = Model::from_obj("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n", None).unwrap();
        let mut scene = Scene::default();
        let (_, anim) = scene.add_animated_model(&m, Vec3::ZERO, None);
        assert_eq!(anim.clip_count(), 0);
        assert!(anim.nodes().is_empty());
        assert_eq!(anim.playing(), None);
    }

    #[test]
    fn broken_animation_data_is_skipped_not_fatal() {
        let glb = sample_tentacle_glb();
        // chop the "wave" bob channel's accessor count by editing the JSON text
        let bad = Model::from_gltf(
            &{
                let s = String::from_utf8_lossy(&glb[20..20 + u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize]).to_string();
                s.replace("\"node\":2,\"path\":\"rotation\"", "\"node\":99,\"path\":\"rotation\"")
            },
            Some(glb[20 + u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize + 8..].to_vec()),
            None,
        )
        .unwrap();
        assert_eq!(bad.clips[0].channels.len(), 3, "the channel aimed at a missing node is dropped");
    }
}
