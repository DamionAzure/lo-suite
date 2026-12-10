//! How much an edit costs in a block world: the local update against rebuilding everything.
//! `cargo run --release -p cstlo-prism --example bench_edit`
use cstlo_prism::*;
use std::time::Instant;

fn main() {
    let mut w = VoxelWorld::generate((8, 4, 8), 1.0, 2024);
    let mut scene = w.scene();
    let mut grid = scene.collision_grid();
    println!("world {:?} blocks, {} chunks, {} collision triangles", w.size(), w.chunk_count(), grid.live());
    let edits: Vec<(i32, i32, i32)> = (0..200).map(|i| (8 + (i * 7) % 48, 8 + (i * 5) % 16, 8 + (i * 11) % 48)).collect();
    let (mut local, mut full, mut chunks, mut changed) = (0.0f64, 0.0f64, 0usize, 0usize);
    for (n, &(x, y, z)) in edits.iter().enumerate() {
        let b = if n % 2 == 0 { Block::Air } else { Block::Stone };
        let t = Instant::now();
        if !w.set(x, y, z, b) {
            continue; // already that block: nothing to update
        }
        changed += 1;
        for id in w.take_dirty() {
            scene.meshes[id] = w.mesh_chunk(id);
            grid.refresh_node(&scene, id);
            chunks += 1;
        }
        local += t.elapsed().as_secs_f64();
        let t = Instant::now();
        let g = scene.collision_grid();
        full += t.elapsed().as_secs_f64();
        std::hint::black_box(g.len());
    }
    let n = changed as f64;
    println!("{changed} of {} edits changed a block", edits.len());
    println!("local edit (set + re-mesh + re-index): {:.3} ms each, {:.1} chunks touched on average", local / n * 1e3, chunks as f64 / n);
    println!("rebuilding the whole collision index instead: {:.3} ms each", full / n * 1e3);
}
