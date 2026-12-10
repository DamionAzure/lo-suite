//! Skeletal animation: a node **rig**, animation **clips**, **skins** that bend a mesh with the joints, and an
//! **`Animator`** that plays clips on a model placed in a scene.
//!
//! Everything is posed on the CPU: each frame the animator works out the joint matrices and rewrites the vertices
//! of the animated meshes in the scene (positions, normals, tangents). Up to four joints influence a vertex.
//! Nodes that are animated without a skin (a door swinging, a wheel turning) move rigidly with their node.

use crate::math::*;
use crate::mesh::Mesh;
use crate::model::Model;
use crate::scene::Scene;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct RigNode {
    pub name: String,
    pub parent: Option<usize>,
    pub t: Vec3,
    pub r: Quat,
    pub s: Vec3,
}

/// The node tree of a model (glTF node order) with each node's rest transform.
#[derive(Clone, Debug, Default)]
pub struct Rig {
    pub nodes: Vec<RigNode>,
}

/// A local transform for every rig node.
#[derive(Clone, Debug, Default)]
pub struct Pose {
    pub t: Vec<Vec3>,
    pub r: Vec<Quat>,
    pub s: Vec<Vec3>,
}

impl Pose {
    /// Move this pose toward `other` by `k` (0 = unchanged, 1 = `other`).
    pub fn blend(&mut self, other: &Pose, k: f32) {
        for i in 0..self.t.len().min(other.t.len()) {
            self.t[i] = self.t[i].lerp(other.t[i], k);
            self.s[i] = self.s[i].lerp(other.s[i], k);
            self.r[i] = self.r[i].slerp(other.r[i], k);
        }
    }
}

impl Rig {
    pub fn rest_pose(&self) -> Pose {
        Pose { t: self.nodes.iter().map(|n| n.t).collect(), r: self.nodes.iter().map(|n| n.r).collect(), s: self.nodes.iter().map(|n| n.s).collect() }
    }

    /// Model-space matrix of every node under `pose`.
    pub fn world_matrices(&self, pose: &Pose) -> Vec<Mat4> {
        let mut memo: Vec<Option<Mat4>> = vec![None; self.nodes.len()];
        for i in 0..self.nodes.len() {
            self.world_of(i, pose, &mut memo, 0);
        }
        memo.into_iter().map(|m| m.unwrap_or(Mat4::IDENTITY)).collect()
    }

    fn world_of(&self, i: usize, pose: &Pose, memo: &mut Vec<Option<Mat4>>, depth: usize) -> Mat4 {
        if let Some(m) = memo[i] {
            return m;
        }
        let local = Mat4::trs(pose.t[i], pose.r[i], pose.s[i]);
        let m = match self.nodes[i].parent {
            Some(p) if p < self.nodes.len() && p != i && depth < 64 => self.world_of(p, pose, memo, depth + 1) * local,
            _ => local,
        };
        memo[i] = Some(m);
        m
    }

    fn is_under(&self, mut i: usize, ancestor: usize) -> bool {
        for _ in 0..64 {
            if i == ancestor {
                return true;
            }
            match self.nodes[i].parent {
                Some(p) if p < self.nodes.len() => i = p,
                _ => return false,
            }
        }
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Translation,
    Rotation,
    Scale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interp {
    Step,
    Linear,
    /// glTF cubic spline: three values per key (in-tangent, value, out-tangent).
    Cubic,
}

#[derive(Clone, Debug)]
pub struct Channel {
    pub node: usize,
    pub target: Target,
    pub interp: Interp,
    pub times: Vec<f32>,
    pub values: Vec<[f32; 4]>,
}

impl Channel {
    pub fn sample(&self, t: f32) -> [f32; 4] {
        let n = self.times.len();
        let stride = if self.interp == Interp::Cubic { 3 } else { 1 };
        let off = stride / 3;
        let val = |k: usize| self.values.get(k * stride + off).copied().unwrap_or([0.0, 0.0, 0.0, 1.0]);
        if n == 0 {
            return [0.0, 0.0, 0.0, 1.0];
        }
        if n == 1 || t <= self.times[0] {
            return val(0);
        }
        if t >= self.times[n - 1] {
            return val(n - 1);
        }
        let i = (self.times.partition_point(|x| *x <= t) - 1).min(n - 2);
        let dt = self.times[i + 1] - self.times[i];
        let u = if dt > 1e-9 { (t - self.times[i]) / dt } else { 1.0 };
        match self.interp {
            Interp::Step => val(i),
            Interp::Linear => {
                let (a, b) = (val(i), val(i + 1));
                if self.target == Target::Rotation {
                    let q = Quat { x: a[0], y: a[1], z: a[2], w: a[3] }.slerp(Quat { x: b[0], y: b[1], z: b[2], w: b[3] }, u);
                    [q.x, q.y, q.z, q.w]
                } else {
                    [0, 1, 2, 3].map(|k| a[k] + (b[k] - a[k]) * u)
                }
            }
            Interp::Cubic => {
                let (v0, b0) = (self.values[i * 3 + 1], self.values[i * 3 + 2]);
                let (a1, v1) = (self.values[(i + 1) * 3], self.values[(i + 1) * 3 + 1]);
                let (u2, u3) = (u * u, u * u * u);
                [0, 1, 2, 3].map(|k| (2.0 * u3 - 3.0 * u2 + 1.0) * v0[k] + (u3 - 2.0 * u2 + u) * dt * b0[k] + (-2.0 * u3 + 3.0 * u2) * v1[k] + (u3 - u2) * dt * a1[k])
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Clip {
    pub name: String,
    pub duration: f32,
    pub channels: Vec<Channel>,
}

impl Clip {
    /// Write what this clip says about its nodes at `time` into `pose` (other nodes keep what they had).
    pub fn apply(&self, pose: &mut Pose, time: f32, looping: bool) {
        let t = if self.duration <= 0.0 {
            0.0
        } else if looping {
            time.rem_euclid(self.duration)
        } else {
            time.clamp(0.0, self.duration)
        };
        for c in &self.channels {
            if c.node >= pose.t.len() {
                continue;
            }
            let v = c.sample(t);
            match c.target {
                Target::Translation => pose.t[c.node] = v3(v[0], v[1], v[2]),
                Target::Scale => pose.s[c.node] = v3(v[0], v[1], v[2]),
                Target::Rotation => pose.r[c.node] = Quat { x: v[0], y: v[1], z: v[2], w: v[3] }.norm(),
            }
        }
    }
}

/// Skin data of one mesh: which nodes are its joints, how each joint's rest pose maps back to mesh space, and for
/// every vertex up to four joints with weights.
#[derive(Clone, Debug)]
pub struct Skin {
    /// Rig node of each joint.
    pub joints: Arc<Vec<usize>>,
    pub inverse_bind: Arc<Vec<Mat4>>,
    pub vertex_joints: Vec<[u16; 4]>,
    pub vertex_weights: Vec<[f32; 4]>,
    /// The mesh as authored (the bind pose); posing never changes it.
    pub bind: Mesh,
}

impl Skin {
    /// Bend a copy of the bind mesh with the joint world matrices of a pose.
    pub fn pose_into(&self, world: &[Mat4], out: &mut Mesh) {
        let mats: Vec<Mat4> = self.joints.iter().zip(self.inverse_bind.iter()).map(|(j, ib)| world.get(*j).copied().unwrap_or(Mat4::IDENTITY) * *ib).collect();
        out.indices.clone_from(&self.bind.indices);
        out.vertices.clone_from(&self.bind.vertices);
        for (i, v) in out.vertices.iter_mut().enumerate() {
            let (js, ws) = (self.vertex_joints[i], self.vertex_weights[i]);
            let total: f32 = (0..4).filter(|k| (js[*k] as usize) < mats.len()).map(|k| ws[k].max(0.0)).sum();
            if total < 1e-6 {
                continue;
            }
            let (b, mut p, mut n, mut t) = (self.bind.vertices[i], Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
            let tan = v3(b.tangent[0], b.tangent[1], b.tangent[2]);
            for k in 0..4 {
                let j = js[k] as usize;
                let w = ws[k].max(0.0) / total;
                if w <= 0.0 || j >= mats.len() {
                    continue;
                }
                p = p + mats[j].point(b.pos) * w;
                n = n + mats[j].dir(b.normal) * w;
                t = t + mats[j].dir(tan) * w;
            }
            v.pos = p;
            if n.len2() > 1e-12 {
                v.normal = n.norm();
            }
            if b.tangent != [0.0; 4] && t.len2() > 1e-12 {
                let t = t.norm();
                v.tangent = [t.x, t.y, t.z, b.tangent[3]];
            }
        }
    }

    /// The mesh posed by `pose` (used to bake the rest pose when a model loads).
    pub fn posed(&self, rig: &Rig, pose: &Pose) -> Mesh {
        let mut m = Mesh::default();
        self.pose_into(&rig.world_matrices(pose), &mut m);
        m
    }
}

struct AnimPart {
    mesh: usize,
    node: usize,
    base: Mesh,
    skin: Option<Skin>,
    /// Rigid parts: the node whose motion they follow, and the inverse of its rest transform.
    rig_node: Option<usize>,
    rest_inv: Mat4,
}

#[derive(Clone, Copy, Debug)]
struct Play {
    clip: usize,
    time: f32,
}

/// Plays a model's clips and keeps its scene meshes posed. Get one from `Scene::add_animated_model`, then call
/// `update(&mut scene, dt)` once per frame.
pub struct Animator {
    rig: Arc<Rig>,
    clips: Arc<Vec<Clip>>,
    parts: Vec<AnimPart>,
    cur: Option<Play>,
    fading: Option<(Play, f32, f32)>,
    pub speed: f32,
    pub looping: bool,
    /// True once a clip that does not loop has reached its end.
    pub finished: bool,
}

impl Animator {
    pub fn clip_names(&self) -> Vec<&str> {
        self.clips.iter().map(|c| c.name.as_str()).collect()
    }
    pub fn clip_count(&self) -> usize {
        self.clips.len()
    }
    pub fn clip_duration(&self, index: usize) -> f32 {
        self.clips.get(index).map_or(0.0, |c| c.duration)
    }
    /// Scene nodes whose meshes this animator rewrites (they deform, so do not mark them solid).
    pub fn nodes(&self) -> Vec<usize> {
        self.parts.iter().map(|p| p.node).collect()
    }
    /// Index of the clip now playing.
    pub fn playing(&self) -> Option<usize> {
        self.cur.map(|p| p.clip)
    }
    pub fn time(&self) -> f32 {
        self.cur.map_or(0.0, |p| p.time)
    }

    /// Start a clip by name, cross-fading from the current one over `fade` seconds. False when there is no such clip.
    pub fn play(&mut self, name: &str, fade: f32) -> bool {
        match self.clips.iter().position(|c| c.name == name) {
            Some(i) => self.play_index(i, fade),
            None => false,
        }
    }

    pub fn play_index(&mut self, index: usize, fade: f32) -> bool {
        if index >= self.clips.len() {
            return false;
        }
        self.fading = match self.cur {
            Some(prev) if fade > 0.0 => Some((prev, fade, fade)),
            _ => None,
        };
        self.cur = Some(Play { clip: index, time: 0.0 });
        self.finished = false;
        true
    }

    /// Stop playing; the meshes stay as last posed.
    pub fn stop(&mut self) {
        self.cur = None;
        self.fading = None;
    }

    /// Advance time by `dt` seconds and re-pose the meshes.
    pub fn update(&mut self, scene: &mut Scene, dt: f32) {
        let Some(mut cur) = self.cur else { return };
        let step = dt * self.speed;
        let dur = self.clips[cur.clip].duration;
        cur.time += step;
        if self.looping {
            if dur > 0.0 {
                cur.time = cur.time.rem_euclid(dur);
            }
        } else if cur.time >= dur {
            cur.time = dur;
            self.finished = true;
        }
        self.cur = Some(cur);
        if let Some((mut prev, left, total)) = self.fading {
            prev.time += step;
            let left = left - dt;
            self.fading = if left > 0.0 { Some((prev, left, total)) } else { None };
        }
        let pose = self.current_pose();
        self.apply(scene, &pose);
    }

    /// Pose the meshes at an exact time of one clip (no playback state involved).
    pub fn set_pose(&mut self, scene: &mut Scene, clip: usize, time: f32) {
        let mut pose = self.rig.rest_pose();
        if let Some(c) = self.clips.get(clip) {
            c.apply(&mut pose, time, self.looping);
        }
        self.apply(scene, &pose);
    }

    fn current_pose(&self) -> Pose {
        let mut pose = self.rig.rest_pose();
        if let Some(cur) = self.cur {
            self.clips[cur.clip].apply(&mut pose, cur.time, self.looping);
            if let Some((prev, left, total)) = self.fading {
                let mut old = self.rig.rest_pose();
                self.clips[prev.clip].apply(&mut old, prev.time, self.looping);
                // fade from the old clip to the new one
                old.blend(&pose, (1.0 - left / total.max(1e-6)).clamp(0.0, 1.0));
                pose = old;
            }
        }
        pose
    }

    fn apply(&mut self, scene: &mut Scene, pose: &Pose) {
        let world = self.rig.world_matrices(pose);
        for p in &self.parts {
            let Some(out) = scene.meshes.get_mut(p.mesh) else { continue };
            if let Some(skin) = &p.skin {
                skin.pose_into(&world, out);
            } else if let Some(n) = p.rig_node {
                let m = world[n] * p.rest_inv;
                let nm = m.normal_matrix();
                for (v, b) in out.vertices.iter_mut().zip(&p.base.vertices) {
                    v.pos = m.point(b.pos);
                    v.normal = nm.dir(b.normal).norm();
                    if b.tangent != [0.0; 4] {
                        let t = m.dir(v3(b.tangent[0], b.tangent[1], b.tangent[2])).norm();
                        v.tangent = [t.x, t.y, t.z, b.tangent[3]];
                    }
                }
            }
        }
    }
}

impl Scene {
    /// Like `add_model`, but returns an `Animator` for the model's skeleton and clips. The animator starts with the
    /// first clip playing on a loop, if there is one. Animated meshes are not solid (see `Animator::nodes`).
    pub fn add_animated_model(&mut self, model: &Model, pos: Vec3, height: Option<f32>) -> (Vec<usize>, Animator) {
        let nodes = self.add_model(model, pos, height);
        let rig = Arc::new(model.rig.clone());
        let clips = Arc::new(model.clips.clone());
        let mut animated = vec![false; rig.nodes.len()];
        for c in clips.iter() {
            for ch in &c.channels {
                if ch.node < animated.len() {
                    animated[ch.node] = true;
                }
            }
        }
        let moves = |n: usize| (0..animated.len()).any(|a| animated[a] && rig.is_under(n, a));
        let mut parts = vec![];
        for (p, &node) in model.parts.iter().zip(&nodes) {
            let mesh = self.nodes[node].mesh;
            if let Some(skin) = &p.skin {
                parts.push(AnimPart { mesh, node, base: Mesh::default(), skin: Some(skin.clone()), rig_node: None, rest_inv: Mat4::IDENTITY });
            } else if let Some(rn) = p.node.filter(|n| *n < rig.nodes.len() && moves(*n)) {
                parts.push(AnimPart { mesh, node, base: p.mesh.clone(), skin: None, rig_node: Some(rn), rest_inv: p.rest_world.inverse() });
            }
        }
        let mut a = Animator { rig, clips, parts, cur: None, fading: None, speed: 1.0, looping: true, finished: false };
        if a.clip_count() > 0 {
            a.play_index(0, 0.0);
        }
        (nodes, a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rig2() -> Rig {
        Rig {
            nodes: vec![
                RigNode { name: "a".into(), parent: None, t: Vec3::ZERO, r: Quat::IDENTITY, s: v3(1.0, 1.0, 1.0) },
                RigNode { name: "b".into(), parent: Some(0), t: v3(0.0, 1.0, 0.0), r: Quat::IDENTITY, s: v3(1.0, 1.0, 1.0) },
            ],
        }
    }

    fn chan(node: usize, target: Target, interp: Interp, times: &[f32], values: &[[f32; 4]]) -> Channel {
        Channel { node, target, interp, times: times.to_vec(), values: values.to_vec() }
    }

    #[test]
    fn linear_translation_interpolates_and_clamps_at_the_ends() {
        let c = chan(0, Target::Translation, Interp::Linear, &[0.0, 2.0], &[[0.0, 0.0, 0.0, 0.0], [4.0, 0.0, 0.0, 0.0]]);
        assert!((c.sample(1.0)[0] - 2.0).abs() < 1e-6);
        assert_eq!(c.sample(-1.0)[0], 0.0);
        assert_eq!(c.sample(9.0)[0], 4.0);
    }

    #[test]
    fn step_holds_the_earlier_key() {
        let c = chan(0, Target::Scale, Interp::Step, &[0.0, 1.0], &[[1.0, 1.0, 1.0, 0.0], [3.0, 3.0, 3.0, 0.0]]);
        assert_eq!(c.sample(0.99)[0], 1.0);
        assert_eq!(c.sample(1.0)[0], 3.0);
    }

    #[test]
    fn rotation_is_a_slerp() {
        let a = Quat::IDENTITY;
        let b = Quat::axis_angle(Vec3::Y, 1.0);
        let c = chan(0, Target::Rotation, Interp::Linear, &[0.0, 1.0], &[[a.x, a.y, a.z, a.w], [b.x, b.y, b.z, b.w]]);
        let h = c.sample(0.5);
        let q = Quat { x: h[0], y: h[1], z: h[2], w: h[3] };
        let want = Quat::axis_angle(Vec3::Y, 0.5);
        assert!((q.rotate(Vec3::X) - want.rotate(Vec3::X)).len() < 1e-4);
    }

    #[test]
    fn cubic_spline_passes_through_its_keys_and_follows_tangents() {
        // keys: (in, value, out) with zero tangents gives a smoothstep between 0 and 1
        let z = [0.0; 4];
        let c = chan(0, Target::Translation, Interp::Cubic, &[0.0, 1.0], &[z, z, z, z, [1.0, 0.0, 0.0, 0.0], z]);
        assert!((c.sample(0.0)[0]).abs() < 1e-6);
        assert!((c.sample(1.0)[0] - 1.0).abs() < 1e-6);
        assert!((c.sample(0.5)[0] - 0.5).abs() < 1e-6, "smoothstep midpoint");
        assert!(c.sample(0.1)[0] < 0.1, "eases in");
    }

    #[test]
    fn a_clip_loops_and_leaves_other_nodes_alone() {
        let clip = Clip { name: "m".into(), duration: 2.0, channels: vec![chan(0, Target::Translation, Interp::Linear, &[0.0, 2.0], &[[0.0; 4], [4.0, 0.0, 0.0, 0.0]])] };
        let rig = rig2();
        let mut pose = rig.rest_pose();
        clip.apply(&mut pose, 3.0, true); // 3 s of a 2 s loop is 1 s in
        assert!((pose.t[0].x - 2.0).abs() < 1e-5);
        assert_eq!(pose.t[1], v3(0.0, 1.0, 0.0));
        clip.apply(&mut pose, 3.0, false);
        assert!((pose.t[0].x - 4.0).abs() < 1e-5, "a one-shot clip stops at its end");
    }

    #[test]
    fn world_matrices_chain_parents_even_when_children_come_first() {
        let mut rig = rig2();
        rig.nodes.swap(0, 1); // child first
        rig.nodes[0].parent = Some(1);
        rig.nodes[1].parent = None;
        let mut pose = rig.rest_pose();
        pose.t[1] = v3(5.0, 0.0, 0.0);
        let w = rig.world_matrices(&pose);
        assert!((w[0].point(Vec3::ZERO) - v3(5.0, 1.0, 0.0)).len() < 1e-5);
    }

    #[test]
    fn a_cycle_in_the_rig_does_not_hang() {
        let mut rig = rig2();
        rig.nodes[0].parent = Some(1);
        let _ = rig.world_matrices(&rig.rest_pose());
    }

    #[test]
    fn matrix_inverse_and_decompose_round_trip() {
        let m = Mat4::trs(v3(1.0, 2.0, 3.0), Quat::axis_angle(v3(1.0, 1.0, 0.0), 0.9), v3(2.0, 3.0, 0.5));
        let i = m.inverse() * m;
        for r in 0..4 {
            for c in 0..4 {
                assert!((i.m[r][c] - Mat4::IDENTITY.m[r][c]).abs() < 1e-4, "{r},{c}");
            }
        }
        let (t, q, s) = m.decompose();
        let back = Mat4::trs(t, q, s);
        for r in 0..4 {
            for c in 0..4 {
                assert!((back.m[r][c] - m.m[r][c]).abs() < 1e-4);
            }
        }
        // each of the four quaternion branches
        for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
            let m = Mat4::from_quat(Quat::axis_angle(axis, 3.0));
            let (_, q, _) = m.decompose();
            assert!((q.rotate(Vec3::X + Vec3::Y * 2.0) - Quat::axis_angle(axis, 3.0).rotate(Vec3::X + Vec3::Y * 2.0)).len() < 1e-4);
        }
    }

    #[test]
    fn skinning_follows_the_joint_and_blends_between_two() {
        // two joints, one vertex fully on each, one split half and half
        let rig = rig2();
        let mut bind = Mesh::default();
        for y in [0.0f32, 1.0, 0.5] {
            bind.vertices.push(crate::mesh::Vertex::new(v3(0.0, y, 0.0), Vec3::Z, [0.0, 0.0]));
        }
        bind.indices = vec![0, 1, 2];
        let skin = Skin {
            joints: Arc::new(vec![0, 1]),
            inverse_bind: Arc::new(vec![Mat4::IDENTITY, Mat4::translation(v3(0.0, -1.0, 0.0))]),
            vertex_joints: vec![[0, 0, 0, 0], [1, 0, 0, 0], [0, 1, 0, 0]],
            vertex_weights: vec![[1.0, 0.0, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0], [0.5, 0.5, 0.0, 0.0]],
            bind,
        };
        // rest pose reproduces the bind mesh
        let rest = skin.posed(&rig, &rig.rest_pose());
        for (a, b) in rest.vertices.iter().zip(&skin.bind.vertices) {
            assert!((a.pos - b.pos).len() < 1e-5);
        }
        // move the root: everything moves; bend the child: only vertices that follow it change
        let mut pose = rig.rest_pose();
        pose.t[0] = v3(10.0, 0.0, 0.0);
        pose.r[1] = Quat::axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2);
        let m = skin.posed(&rig, &pose);
        assert!((m.vertices[0].pos - v3(10.0, 0.0, 0.0)).len() < 1e-5, "joint 0 vertex only translates");
        // child joint sits at (10,1,0) and turns +90 degrees about Z: its vertex at the joint stays there
        assert!((m.vertices[1].pos - v3(10.0, 1.0, 0.0)).len() < 1e-5);
        // the half-weight vertex is the average of "followed the root" and "followed the child"
        let a = v3(10.0, 0.5, 0.0);
        let b = v3(10.0, 1.0, 0.0) + Quat::axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2).rotate(v3(0.0, -0.5, 0.0));
        assert!((m.vertices[2].pos - (a + b) * 0.5).len() < 1e-5);
        // the normal turns with the bend (vertex 1 follows the child fully)
        let n = Quat::axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2).rotate(Vec3::Z);
        assert!((m.vertices[1].normal - n).len() < 1e-5);
    }

    #[test]
    fn a_vertex_with_no_valid_weights_keeps_its_bind_position() {
        let rig = rig2();
        let mut bind = Mesh::default();
        bind.vertices.push(crate::mesh::Vertex::new(v3(1.0, 2.0, 3.0), Vec3::Z, [0.0, 0.0]));
        let skin = Skin { joints: Arc::new(vec![0]), inverse_bind: Arc::new(vec![Mat4::IDENTITY]), vertex_joints: vec![[9, 0, 0, 0]], vertex_weights: vec![[1.0, 0.0, 0.0, 0.0]], bind };
        let mut pose = rig.rest_pose();
        pose.t[0] = v3(5.0, 5.0, 5.0);
        assert_eq!(skin.posed(&rig, &pose).vertices[0].pos, v3(1.0, 2.0, 3.0));
    }
}
