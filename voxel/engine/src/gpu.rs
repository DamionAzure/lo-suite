//! GPU renderer (wgpu). It takes the same input as the CPU renderer (a [`Scene`] and an [`Iso`]) and gives the same
//! output (a [`Canvas`]), so the two can be swapped. Cubes are real triangles in a depth buffer, so rotated and
//! overlapping objects are correct. A second colour target holds each pixel's pick index, read back with the colours.
//!
//! The projection is the CPU renderer's: a world point lands on the same pixel either way, so picks agree (apart from
//! the CPU sprite's edges, which are a little rounder).
//!
//! Enable with the `gpu` feature. On a machine with no GPU adapter, [`GpuRenderer::new`] returns an error.
use crate::math::{Vec3, add, mul, sub};
use crate::render::{Canvas, Iso, Pick, Scene};
use std::sync::mpsc;

const SHADER: &str = r#"
struct Globals {
    view: mat4x4<f32>,
};
@group(0) @binding(0) var<uniform> globals: Globals;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) id: u32,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec3<f32>,
    @location(1) shade: f32,
    @location(2) @interpolate(flat) id: u32,
};

fn face_shade(n: vec3<f32>) -> f32 {
    // Same light as the CPU renderer: top full, the two faces toward the camera darker, the rest darkest.
    if (n.y > 0.5) { return 1.0; }
    if (n.z > 0.5) { return 0.72; }
    if (n.x > 0.5) { return 0.52; }
    return 0.4;
}

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var o: VsOut;
    o.clip = globals.view * vec4<f32>(v.pos, 1.0);
    o.color = v.color;
    o.shade = face_shade(v.normal);
    o.id = v.id;
    return o;
}

struct FsOut {
    @location(0) color: vec4<f32>,
    @location(1) id: u32,
};

@fragment
fn fs_main(i: VsOut) -> FsOut {
    var o: FsOut;
    o.color = vec4<f32>(i.color * i.shade, 1.0);
    o.id = i.id;
    return o;
}
"#;

/// Bytes per vertex: position, normal, colour (three f32 each) and the pick index (one u32).
const VERTEX_BYTES: usize = 40;
const ATTRIBUTES: [wgpu::VertexAttribute; 4] = [
    wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 },
    wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 12, shader_location: 1 },
    wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 24, shader_location: 2 },
    wgpu::VertexAttribute { format: wgpu::VertexFormat::Uint32, offset: 36, shader_location: 3 },
];

/// The CPU renderer's 8 by 8 sprite hangs down and right of the projected point, so its middle is this many pixels from
/// the true centre of the cube. The GPU draws real geometry shifted by the same amount so both pictures line up.
const SPRITE_OFFSET: f32 = 4.0;

/// Depth per block of x + y + z. Nearer means a larger sum, as in the CPU painter's order.
const DEPTH_PER_SUM: f32 = 1.0 / 4096.0;

/// The six faces of a unit cube: outward normal, and four corners (counter-clockwise seen from outside).
const FACES: [([f32; 3], [[f32; 3]; 4]); 6] = [
    ([1.0, 0.0, 0.0], [[1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [1.0, 1.0, 1.0], [1.0, 0.0, 1.0]]),
    ([-1.0, 0.0, 0.0], [[0.0, 0.0, 1.0], [0.0, 1.0, 1.0], [0.0, 1.0, 0.0], [0.0, 0.0, 0.0]]),
    ([0.0, 1.0, 0.0], [[0.0, 1.0, 0.0], [0.0, 1.0, 1.0], [1.0, 1.0, 1.0], [1.0, 1.0, 0.0]]),
    ([0.0, -1.0, 0.0], [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0], [0.0, 0.0, 1.0]]),
    ([0.0, 0.0, 1.0], [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0]]),
    ([0.0, 0.0, -1.0], [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0], [1.0, 0.0, 0.0]]),
];

/// A GPU renderer. It owns a device and a pipeline, so make one and reuse it for every frame.
pub struct GpuRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
}

impl GpuRenderer {
    /// Opens the GPU (or a software one, such as Mesa lavapipe). Fails when there is no usable adapter.
    pub fn new() -> Result<Self, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .map_err(|e| format!("no GPU adapter: {e}"))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .map_err(|e| format!("no GPU device: {e}"))?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("voxel shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("voxel globals"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("voxel pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: VERTEX_BYTES as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &ATTRIBUTES,
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("voxel pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(vertex_layout)],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[
                    Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    }),
                    Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::R32Uint,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    }),
                ],
            }),
            multiview_mask: None,
            cache: None,
        });
        Ok(Self { device, queue, pipeline, layout })
    }

    /// Draws `scene` at `width` by `height` pixels with the camera `iso`, over the background colour `bg`.
    pub fn render(&self, scene: &Scene, iso: &Iso, bg: [u8; 3], width: usize, height: usize) -> Canvas {
        let (vertices, picks) = build_vertices(scene, iso);
        let device = &self.device;
        let (w, h) = (width as u32, height as u32);
        let extent = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };

        let globals_data = view_matrix(iso, width, height);
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("voxel globals"),
            size: 64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(&globals, 0, &floats_to_bytes(globals_data.iter().flatten().copied()));
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("voxel globals"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() }],
        });

        let vertex_bytes = vertices.len().max(VERTEX_BYTES) as u64;
        let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("voxel vertices"),
            size: vertex_bytes,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !vertices.is_empty() {
            self.queue.write_buffer(&vertex_buffer, 0, &vertices);
        }

        let target = |format, label| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        let color = target(wgpu::TextureFormat::Rgba8Unorm, "voxel colour");
        let ids = target(wgpu::TextureFormat::R32Uint, "voxel picks");
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("voxel depth"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color.create_view(&wgpu::TextureViewDescriptor::default());
        let id_view = ids.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());

        let row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize) as u64;
        let read_colour = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("voxel colour readback"),
            size: row * height as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let read_ids = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("voxel pick readback"),
            size: row * height as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let read_depth = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("voxel depth readback"),
            size: row * height as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("voxels") });
        {
            let clear = wgpu::Color {
                r: bg[0] as f64 / 255.0,
                g: bg[1] as f64 / 255.0,
                b: bg[2] as f64 / 255.0,
                a: 1.0,
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("voxel pass"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &color_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Store },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &id_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if !vertices.is_empty() {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &bind, &[]);
                pass.set_vertex_buffer(0, vertex_buffer.slice(..));
                pass.draw(0..(vertices.len() / VERTEX_BYTES) as u32, 0..1);
            }
        }
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &color, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo {
                buffer: &read_colour,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row as u32), rows_per_image: Some(h) },
            },
            extent,
        );
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &ids, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo {
                buffer: &read_ids,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row as u32), rows_per_image: Some(h) },
            },
            extent,
        );
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &depth, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::DepthOnly },
            wgpu::TexelCopyBufferInfo {
                buffer: &read_depth,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row as u32), rows_per_image: Some(h) },
            },
            extent,
        );
        self.queue.submit(Some(encoder.finish()));

        let rgba = read_rows(device, &read_colour, width, height, row as usize);
        let raw_ids = read_rows(device, &read_ids, width, height, row as usize);
        let pixel_picks: Vec<Option<Pick>> = raw_ids
            .chunks_exact(4)
            .map(|p| {
                let id = u32::from_le_bytes([p[0], p[1], p[2], p[3]]) as usize;
                picks.get(id).copied().flatten()
            })
            .collect();
        let depths = read_rows(device, &read_depth, width, height, row as usize)
            .chunks_exact(4)
            .map(|p| {
                let d = f32::from_le_bytes([p[0], p[1], p[2], p[3]]);
                if d >= 1.0 { f32::NEG_INFINITY } else { (0.5 - d) / DEPTH_PER_SUM }
            })
            .collect();
        Canvas::from_parts(width, height, rgba, pixel_picks, depths)
    }
}

/// Maps the world onto clip space so that a point lands on the pixel [`Iso::project`] gives it.
fn view_matrix(iso: &Iso, width: usize, height: usize) -> [[f32; 4]; 4] {
    let (w, h) = (width as f32, height as f32);
    let (ox, oy) = (iso.origin.0 + SPRITE_OFFSET, iso.origin.1 + SPRITE_OFFSET);
    let (sx, sy) = iso.step;
    let r = iso.rise;
    let rows = [
        [2.0 * sx / w, 0.0, -2.0 * sx / w, 2.0 * ox / w - 1.0],
        [-2.0 * sy / h, 2.0 * r / h, -2.0 * sy / h, 1.0 - 2.0 * oy / h],
        [-DEPTH_PER_SUM, -DEPTH_PER_SUM, -DEPTH_PER_SUM, 0.5],
        [0.0, 0.0, 0.0, 1.0],
    ];
    // wgpu wants the matrix as columns.
    let mut cols = [[0.0f32; 4]; 4];
    for (row, values) in rows.iter().enumerate() {
        for (col, &v) in values.iter().enumerate() {
            cols[col][row] = v;
        }
    }
    cols
}

/// The vertex bytes for every cube, and the pick table: index 0 is "nothing", and cube `k` has index `k + 1`.
fn build_vertices(scene: &Scene, iso: &Iso) -> (Vec<u8>, Vec<Option<Pick>>) {
    let mut bytes = Vec::with_capacity(scene.cubes().len() * 36 * VERTEX_BYTES);
    let mut picks = vec![None];
    for cube in scene.cubes() {
        picks.push(cube.pick);
        let id = (picks.len() - 1) as u32;
        let colour = [cube.color[0] as f32 / 255.0, cube.color[1] as f32 / 255.0, cube.color[2] as f32 / 255.0];
        for (normal, quad) in FACES.iter() {
            let n: Vec3 = mul(&cube.axes, *normal);
            let corner = |q: [f32; 3]| -> Vec3 { add(cube.center, mul(&cube.axes, sub(q, [0.5; 3]))) };
            let [a, b, c, d] = quad.map(corner);
            for p in [a, b, c, a, c, d] {
                push_vertex(&mut bytes, p, n, colour, id);
            }
        }
    }
    // Each solid sprite pixel is a little upright square that keeps the foot's x + z, so it faces the camera.
    for placed in scene.sprites() {
        picks.push(placed.pick);
        let id = (picks.len() - 1) as u32;
        let size = placed.scale as f32;
        let left = -(placed.sprite.width as f32 * size) / 2.0;
        let top = placed.sprite.height as f32 * size;
        for (x, y, color) in placed.sprite.solid() {
            let colour = color.map(|c| c as f32 / 255.0);
            let at = |u: f32, v: f32| -> Vec3 {
                let across = (left + u * size) / (2.0 * iso.step.0);
                add(placed.foot, [across, (top - v * size) / iso.rise, -across])
            };
            let (x, y) = (x as f32, y as f32);
            let [a, b, c, d] = [at(x, y), at(x, y + 1.0), at(x + 1.0, y + 1.0), at(x + 1.0, y)];
            for p in [a, b, c, a, c, d] {
                push_vertex(&mut bytes, p, [0.0, 1.0, 0.0], colour, id); // an up normal means unshaded
            }
        }
    }
    (bytes, picks)
}

fn push_vertex(bytes: &mut Vec<u8>, p: Vec3, n: Vec3, colour: Vec3, id: u32) {
    for v in p.iter().chain(n.iter()).chain(colour.iter()) {
        bytes.extend_from_slice(&v.to_ne_bytes());
    }
    bytes.extend_from_slice(&id.to_ne_bytes());
}

fn floats_to_bytes(values: impl Iterator<Item = f32>) -> Vec<u8> {
    values.flat_map(|v| v.to_ne_bytes()).collect()
}

/// Copies `height` rows of `width` pixels out of a padded readback buffer.
fn read_rows(device: &wgpu::Device, buffer: &wgpu::Buffer, width: usize, height: usize, row: usize) -> Vec<u8> {
    let slice = buffer.slice(..);
    let (tx, rx) = mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = tx.send(result);
    });
    let _ = device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None });
    rx.recv().expect("GPU readback channel closed").expect("GPU readback failed");
    let data = slice.get_mapped_range().expect("GPU readback mapping failed");
    let mut out = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        out.extend_from_slice(&data[y * row..y * row + width * 4]);
    }
    drop(data);
    buffer.unmap();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::Scene;

    const CAM: Iso = Iso { origin: (206.0, 66.0), step: (4.0, 2.0), rise: 4.0 };

    #[test]
    fn gpu_and_cpu_agree_on_the_picked_voxel() {
        let renderer = match GpuRenderer::new() {
            Ok(r) => r,
            Err(e) => {
                eprintln!("skipping GPU test: {e}");
                return;
            }
        };
        let mut scene = Scene::new();
        // A column of three cubes, and a floor tile in front of it.
        for y in 0..3 {
            scene.add_cell([0.0, y as f32, 0.0], [200, 120, 60], Some(Pick { object: 0, cell: (0, y, 0) }));
        }
        scene.add_cell([1.0, -1.0, 1.0], [60, 110, 50], None);

        let (w, h) = (420, 260);
        let gpu = renderer.render(&scene, &CAM, [18, 22, 30], w, h);
        let mut cpu = Canvas::new(w, h);
        cpu.clear([18, 22, 30]);
        scene.draw(&CAM, &mut cpu);

        // The centre of the top cube's face: the same voxel on both renderers.
        let top = CAM.project([0.0, 2.0, 0.0]);
        let (x, y) = (top.0 as usize + 4, top.1 as usize + 1);
        assert_eq!(gpu.pick_at(x, y), Some(Pick { object: 0, cell: (0, 2, 0) }));
        assert_eq!(cpu.pick_at(x, y), Some(Pick { object: 0, cell: (0, 2, 0) }));

        // Over every pixel either of them marks, they name the same voxel nearly everywhere (edges differ a little).
        let (mut marked, mut same) = (0, 0);
        for y in 0..h {
            for x in 0..w {
                let (a, b) = (cpu.pick_at(x, y), gpu.pick_at(x, y));
                if a.is_some() || b.is_some() {
                    marked += 1;
                    same += (a == b) as u32;
                }
            }
        }
        eprintln!("CPU and GPU pick agreement: {same} of {marked} marked pixels");
        assert!(same * 100 >= marked * 75, "only {same} of {marked} pixels agree");

        // Background stays background on both.
        assert_eq!(gpu.pick_at(2, 2), None);
        assert_eq!(gpu.rgba[(2 * w + 2) * 4], 18);
    }

    #[test]
    fn gpu_draws_and_picks_a_sprite() {
        let Ok(gpu) = GpuRenderer::new() else { return };
        let iso = Iso { origin: (50.0, 50.0), step: (4.0, 2.0), rise: 4.0 };
        let art = std::sync::Arc::new(crate::render::Sprite::from_art(&["##", "##"], |_| Some(0xff0000)));
        let pick = Some(Pick { object: 3, cell: (0, 0, 0) });
        let mut scene = Scene::new();
        scene.add_sprite([0.0; 3], art, 4, pick);
        let canvas = gpu.render(&scene, &iso, [0, 0, 0], 100, 100);
        assert_eq!(canvas.pick_at(52, 50), pick);
        assert_eq!(&canvas.rgba[(50 * 100 + 52) * 4..][..3], &[255, 0, 0]);
    }

    #[test]
    fn particles_hide_behind_what_is_nearer_on_both_renderers() {
        let gpu = GpuRenderer::new().ok();
        let iso = Iso { origin: (50.0, 50.0), step: (4.0, 2.0), rise: 4.0 };
        let mut scene = Scene::new();
        scene.add_cell([0.0; 3], [200, 0, 0], None);
        let mut cpu = Canvas::new(100, 100);
        scene.draw(&iso, &mut cpu);
        for mut canvas in std::iter::once(cpu).chain(gpu.map(|g| g.render(&scene, &iso, [0, 0, 0], 100, 100))) {
            let at = iso.dot([0.5; 3]);
            let pixel = |c: &Canvas| c.rgba[(at.1 as usize * 100 + at.0 as usize) * 4 + 2];
            canvas.speck(at, -3.0, [0, 0, 255], 1.0); // behind the block
            assert_eq!(pixel(&canvas), 0);
            canvas.speck(at, 6.0, [0, 0, 255], 1.0); // in front of it
            assert_eq!(pixel(&canvas), 255);
        }
    }
}
