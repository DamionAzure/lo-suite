//! How long does walking on big terrain take? `cargo run --release -p cstlo-prism --example bench_walk`
use cstlo_prism::*;
use std::time::Instant;
fn main() {
    let t = Terrain::hills(129, 129, 1.0, 4, 8.0, 30.0, 6.0);
    let mut s = Scene::default();
    let mi = s.add_mesh(t.mesh());
    let mat = s.add_material(Material::default());
    s.add_node(Node::new("terrain", mi, mat).solid());
    let world = s.collision_grid();
    let mut w = Walker::new(v3(0.0, 2.0, 0.0));
    let t0 = Instant::now();
    let steps = 600;
    let mut on = 0;
    for i in 0..steps {
        w.step(&world, 1.0 / 120.0, v3(0.6, 0.0, 0.8 * ((i as f32) * 0.01).cos()), false);
        on += w.on_ground as usize;
    }
    let el = t0.elapsed();
    println!("{} triangles: {steps} steps in {:?} ({:.3} ms per step), on ground {on}/{steps}, ended at {:?}", t.mesh().triangle_count(), el, el.as_secs_f64() * 1000.0 / steps as f64, w.pos);
}
