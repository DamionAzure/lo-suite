//! Where the time goes when a chunk arrives: `cargo run --release -p cstlo-prism --example stream_profile`
use cstlo_prism::*;
use std::time::Instant;

fn main() {
    let gen = Gen::new(2024, 4);
    let t = Instant::now();
    let keys: Vec<(i32, i32, i32)> = (-6..6).flat_map(|x| (-6..6).flat_map(move |z| (0..4).map(move |y| (x, y, z)))).collect();
    let chunks: Vec<_> = keys.iter().map(|&k| gen.fill(k)).collect();
    let fill = t.elapsed().as_secs_f64() / keys.len() as f64;
    let mut w = ChunkedWorld::new(2024, 4, 1.0);
    w.set_threads(0);
    for &k in &keys {
        w.request(k);
    }
    let t = Instant::now();
    let meshes: Vec<_> = keys.iter().filter(|&&k| w.meshable(k)).map(|&k| (k, w.mesh_chunk(k))).collect();
    let mesh = t.elapsed().as_secs_f64() / meshes.len() as f64;
    let mut scene = Scene::default();
    let mat = scene.add_material(Material::color(1.0, 1.0, 1.0));
    let mut grid = scene.collision_grid();
    let t = Instant::now();
    for (i, (_, m)) in meshes.iter().enumerate() {
        let mi = scene.add_mesh(m.clone());
        scene.add_node(Node::new("c", mi, mat).solid());
        grid.refresh_node(&scene, i);
    }
    let index = t.elapsed().as_secs_f64() / meshes.len() as f64;
    println!("per chunk: generate {:.0} us, mesh {:.0} us, collision index {:.0} us ({} chunks, {} meshed)", fill * 1e6, mesh * 1e6, index * 1e6, chunks.len(), meshes.len());
}
