//! GPU-drawn 3D scenes: the flight game's picture rendered by the graphics card instead of the CPU.
//!
//! An app describes one frame as a [`SceneFrame`]: a camera, the sky and sea colours, and lists of coloured
//! triangles (solid) and discs (translucent) in world space. [`SceneRenderer`] draws them into a texture:
//!
//! 1. one render pass at `supersample`x the view size with `msaa` samples per pixel, held in video memory:
//!    the sky and sea are shaded per pixel by a fragment shader, then the solid triangles (hardware depth
//!    test) and the translucent discs (depth tested, blended);
//! 2. a box-filter pass that averages the supersamples down to the view size.
//!
//! The result is an ordinary texture that [`Overlay::scene`](crate::overlay::Overlay::scene) puts on screen.
//! The maths of the sky, the camera and the depth test match the CPU renderer in `cstlo`, so the two
//! pictures agree (a test renders the same frame both ways).

use ratatui_wgpu::wgpu;

/// One vertex: a world-space point with its final colour. `r == 0` marks a triangle corner; a disc is two
/// triangles of corners (`uv` -1..1) around `pos`, camera-facing, with world radius `r`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SceneVertex {
    pub pos: [f32; 3],
    pub r: f32,
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

const VERTEX_BYTES: u64 = 40;

/// Sky and sea colours (0..1), in the same terms as the CPU renderer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sky {
    pub haze: [f32; 3],
    pub sky_top: [f32; 3],
    pub sea_deep: [f32; 3],
    pub sea_light: [f32; 3],
    /// Distance at which the sea fades fully into the haze.
    pub far: f32,
    pub sun: [f32; 3],
    pub time: f32,
}

/// How many samples to take per output pixel: `msaa` (1 or 4) hardware samples inside each of
/// `supersample` x `supersample` sub-pixels. Both live in video memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneQuality {
    pub msaa: u32,
    pub supersample: u32,
}

impl SceneQuality {
    pub const OFF: SceneQuality = SceneQuality { msaa: 1, supersample: 1 };

    /// The GPU quality for a supersampling factor `k` per axis (1 = off, 2 = x4, 4 = x16, 8 = x64, 16 = x256):
    /// 4x MSAA covers a factor of 2, and the rest is supersampling.
    pub fn for_factor(k: usize) -> SceneQuality {
        match k {
            0 | 1 => SceneQuality::OFF,
            2 => SceneQuality { msaa: 4, supersample: 1 },
            k => SceneQuality { msaa: 4, supersample: (k / 2) as u32 },
        }
    }

    /// Samples per output pixel.
    pub fn samples(self) -> u32 {
        self.msaa * self.supersample * self.supersample
    }

    /// Video memory the render targets of a `w` x `h` view take (multisampled colour and depth, the
    /// resolved big texture, the output).
    pub fn bytes(self, w: u32, h: u32) -> u64 {
        let big = (w as u64 * self.supersample as u64) * (h as u64 * self.supersample as u64);
        let ms = if self.msaa > 1 { big * self.msaa as u64 * 4 } else { 0 };
        ms + big * self.msaa as u64 * 4 + big * 4 + w as u64 * h as u64 * 4
    }

    /// The highest quality not above `self` that fits the GPU's largest texture (`max_dim`) and a video-memory
    /// budget in bytes.
    pub fn fit(self, w: u32, h: u32, max_dim: u32, budget: u64) -> SceneQuality {
        let mut q = self;
        while q.supersample > 1 && (w * q.supersample > max_dim || h * q.supersample > max_dim || q.bytes(w, h) > budget) {
            q.supersample -= 1;
        }
        if q.supersample == 1 && q.msaa > 1 && q.bytes(w, h) > budget {
            q.msaa = 1;
        }
        q
    }
}

/// Everything needed to draw one frame.
#[derive(Clone, Debug)]
pub struct SceneFrame {
    /// Output size in pixels (the 1x view).
    pub size: (u32, u32),
    pub eye: [f32; 3],
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub fwd: [f32; 3],
    /// Focal length in output pixels, and the pixel the camera looks through.
    pub focal: f32,
    pub center: (f32, f32),
    pub near: f32,
    pub sky: Sky,
    pub opaque: Vec<SceneVertex>,
    pub glass: Vec<SceneVertex>,
    pub quality: SceneQuality,
    /// Most video memory the render targets may take; the supersampling is lowered to fit.
    pub vram_budget: u64,
}

const WGSL: &str = r#"
struct U {
    eye: vec4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
    fwd: vec4<f32>,
    proj: vec4<f32>,     // focal, cx, cy, supersample
    size: vec4<f32>,     // w, h, near, far plane
    haze: vec4<f32>,
    sky_top: vec4<f32>,
    sea_deep: vec4<f32>,
    sea_light: vec4<f32>,
    sun: vec4<f32>,      // xyz, time
    misc: vec4<f32>,     // sea fade distance
};
@group(0) @binding(0) var<uniform> u: U;

struct SOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) disc: f32,
};

@vertex
fn vs_scene(@location(0) p: vec3<f32>, @location(1) r: f32, @location(2) uv: vec2<f32>, @location(3) color: vec4<f32>) -> SOut {
    let rel = p - u.eye.xyz;
    var c = vec3<f32>(dot(rel, u.right.xyz), dot(rel, u.up.xyz), dot(rel, u.fwd.xyz));
    let f = u.proj.x;
    if (r > 0.0) {
        let rr = max(r, 0.8 * max(c.z, 0.0) / f);
        c.x = c.x + uv.x * rr;
        c.y = c.y + uv.y * rr;
    }
    let hw = u.size.x * 0.5;
    let hh = u.size.y * 0.5;
    let near = u.size.z;
    let farp = u.size.w;
    var o: SOut;
    o.pos = vec4<f32>(
        ((u.proj.y - hw) * c.z + c.x * f) / hw,
        ((hh - u.proj.z) * c.z + c.y * f) / hh,
        farp * (c.z - near) / (farp - near),
        c.z);
    o.color = color;
    o.uv = uv;
    o.disc = r;
    return o;
}

@fragment
fn fs_scene(in: SOut) -> @location(0) vec4<f32> {
    if (in.disc > 0.0 && length(in.uv) > 1.0) {
        discard;
    }
    return in.color;
}

@vertex
fn vs_sky(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    return vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_sky(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let ss = u.proj.w;
    let f = u.proj.x;
    let ny = (u.proj.z - frag.y / ss) / f;
    let nx = (frag.x / ss - u.proj.y) / f;
    let ray = u.fwd.xyz + u.up.xyz * ny + u.right.xyz * nx;
    let len = length(ray);
    var col: vec3<f32>;
    if (ray.z >= 0.0) {
        let dz = ray.z / len;
        let idx = floor(min(dz * 255.0, 255.0));
        let t = pow(min(idx / 255.0 * 2.6, 1.0), 0.8);
        col = mix(u.haze.xyz, u.sky_top.xyz, t);
        let g = dot(ray, u.sun.xyz) / len;
        if (g > 0.9) {
            col = mix(col, vec3<f32>(255.0, 250.0, 220.0) / 255.0, min(pow((g - 0.9) * 10.0, 2.0), 1.0));
        }
    } else {
        let tt = max(u.eye.z, 0.0) / -ray.z;
        let dist = tt * len;
        if (dist >= u.misc.x) {
            col = u.haze.xyz;
        } else {
            let hx = u.eye.x + ray.x * tt;
            let hy = u.eye.y + ray.y * tt;
            var wv = 0.0;
            if (dist < 500.0) {
                let t = u.sun.w;
                wv = (sin(hx * 0.06 + t * 0.8) + sin(hy * 0.09 - t * 0.6) + sin(hx * 0.021 + hy * 0.017)) * 0.33;
            }
            let base = mix(u.sea_deep.xyz, u.sea_light.xyz, 0.5 + wv * 0.5);
            let fi = floor((dist / u.misc.x) * 255.0);
            col = mix(base, u.haze.xyz, pow(fi / 255.0, 0.7));
        }
    }
    return vec4<f32>(col, 1.0);
}

@group(1) @binding(0) var big: texture_2d<f32>;

@vertex
fn vs_down(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

@fragment
fn fs_down(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let ss = i32(u.proj.w);
    let base = vec2<i32>(i32(frag.x), i32(frag.y)) * ss;
    var sum = vec3<f32>(0.0, 0.0, 0.0);
    for (var sy = 0; sy < ss; sy = sy + 1) {
        for (var sx = 0; sx < ss; sx = sx + 1) {
            sum = sum + textureLoad(big, base + vec2<i32>(sx, sy), 0).rgb;
        }
    }
    return vec4<f32>(sum / f32(ss * ss), 1.0);
}
"#;

const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const FAR_PLANE: f32 = 20_000.0;

struct Targets {
    key: (u32, u32, SceneQuality),
    msaa_view: Option<wgpu::TextureView>,
    depth_view: wgpu::TextureView,
    big_view: wgpu::TextureView,
    big_bind: wgpu::BindGroup,
    out_tex: wgpu::Texture,
    out_view: wgpu::TextureView,
}

struct Pipelines {
    sky: wgpu::RenderPipeline,
    opaque: wgpu::RenderPipeline,
    glass: wgpu::RenderPipeline,
}

/// Draws [`SceneFrame`]s on the GPU.
pub struct SceneRenderer {
    device: wgpu::Device,
    ubuf: wgpu::Buffer,
    ubind: wgpu::BindGroup,
    big_layout: wgpu::BindGroupLayout,
    shader: wgpu::ShaderModule,
    pipe_layout: wgpu::PipelineLayout,
    /// Pipelines per sample count (1 or 4), built on first use.
    pipes: Vec<(u32, Pipelines)>,
    down: wgpu::RenderPipeline,
    vbuf: [(wgpu::Buffer, u64); 2],
    targets: Option<Targets>,
    /// Bumped whenever the output texture is replaced, so users of it can rebuild their bindings.
    pub generation: u32,
}

impl SceneRenderer {
    pub fn new(device: &wgpu::Device) -> SceneRenderer {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("scene3d shader"), source: wgpu::ShaderSource::Wgsl(WGSL.into()) });
        let ulayout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene3d uniforms"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let big_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene3d big"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                count: None,
            }],
        });
        let ubuf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("scene3d u"), size: 12 * 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let ubind = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("scene3d u"), layout: &ulayout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() }] });
        let pipe_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("scene3d layout"), bind_group_layouts: &[Some(&ulayout)], immediate_size: 0 });
        let down_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("scene3d down layout"), bind_group_layouts: &[Some(&ulayout), Some(&big_layout)], immediate_size: 0 });
        let down = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("scene3d down"),
            layout: Some(&down_layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_down"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_down"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: COLOR_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let mk = |label: &str| (device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: VERTEX_BYTES * 6, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }), VERTEX_BYTES * 6);
        SceneRenderer { device: device.clone(), ubuf, ubind, big_layout, shader, pipe_layout, pipes: vec![], down, vbuf: [mk("scene3d opaque"), mk("scene3d glass")], targets: None, generation: 0 }
    }

    fn pipelines(&mut self, samples: u32) -> usize {
        if let Some(i) = self.pipes.iter().position(|(s, _)| *s == samples) {
            return i;
        }
        let d = &self.device;
        let attrs = [
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32, offset: 12, shader_location: 1 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 16, shader_location: 2 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 24, shader_location: 3 },
        ];
        let vbls = [Some(wgpu::VertexBufferLayout { array_stride: VERTEX_BYTES, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attrs })];
        let ms = wgpu::MultisampleState { count: samples, mask: !0, alpha_to_coverage_enabled: false };
        let depth = |write: bool, cmp: wgpu::CompareFunction| {
            Some(wgpu::DepthStencilState { format: DEPTH_FORMAT, depth_write_enabled: Some(write), depth_compare: Some(cmp), stencil: Default::default(), bias: Default::default() })
        };
        let target = |blend: Option<wgpu::BlendState>| [Some(wgpu::ColorTargetState { format: COLOR_FORMAT, blend, write_mask: wgpu::ColorWrites::ALL })];
        let sky_t = target(None);
        let sky = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("scene3d sky"),
            layout: Some(&self.pipe_layout),
            vertex: wgpu::VertexState { module: &self.shader, entry_point: Some("vs_sky"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: depth(false, wgpu::CompareFunction::Always),
            multisample: ms,
            fragment: Some(wgpu::FragmentState { module: &self.shader, entry_point: Some("fs_sky"), compilation_options: Default::default(), targets: &sky_t }),
            multiview_mask: None,
            cache: None,
        });
        let tri = |label: &str, write: bool, cmp: wgpu::CompareFunction, blend: Option<wgpu::BlendState>| {
            let t = target(blend);
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&self.pipe_layout),
                vertex: wgpu::VertexState { module: &self.shader, entry_point: Some("vs_scene"), compilation_options: Default::default(), buffers: &vbls },
                primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
                depth_stencil: depth(write, cmp),
                multisample: ms,
                fragment: Some(wgpu::FragmentState { module: &self.shader, entry_point: Some("fs_scene"), compilation_options: Default::default(), targets: &t }),
                multiview_mask: None,
                cache: None,
            })
        };
        let opaque = tri("scene3d opaque", true, wgpu::CompareFunction::Less, None);
        let glass = tri("scene3d glass", false, wgpu::CompareFunction::LessEqual, Some(wgpu::BlendState::ALPHA_BLENDING));
        self.pipes.push((samples, Pipelines { sky, opaque, glass }));
        self.pipes.len() - 1
    }

    fn make_targets(&mut self, w: u32, h: u32, q: SceneQuality) {
        let d = &self.device;
        let (bw, bh) = (w * q.supersample, h * q.supersample);
        let tex = |label: &str, w: u32, h: u32, samples: u32, format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
            d.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let v = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor::default());
        let msaa_view = (q.msaa > 1).then(|| v(&tex("scene3d msaa", bw, bh, q.msaa, COLOR_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT)));
        let depth_view = v(&tex("scene3d depth", bw, bh, q.msaa, DEPTH_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT));
        let big = tex("scene3d big", bw, bh, 1, COLOR_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING);
        let big_view = v(&big);
        let big_bind = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("scene3d big"), layout: &self.big_layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&big_view) }] });
        let out_tex = tex("scene3d out", w, h, 1, COLOR_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC);
        let out_view = v(&out_tex);
        self.targets = Some(Targets { key: (w, h, q), msaa_view, depth_view, big_view, big_bind, out_tex, out_view });
        self.generation += 1;
    }

    /// The video memory the current render targets take, in bytes (0 before the first frame).
    pub fn vram_bytes(&self) -> u64 {
        self.targets.as_ref().map_or(0, |t| t.key.2.bytes(t.key.0, t.key.1))
    }

    /// The quality actually in use (after fitting the GPU's limits), and the output size.
    pub fn quality(&self) -> Option<SceneQuality> {
        self.targets.as_ref().map(|t| t.key.2)
    }

    /// The largest texture side this device supports.
    pub fn max_dimension(&self) -> u32 {
        self.device.limits().max_texture_dimension_2d
    }

    fn upload(&mut self, queue: &wgpu::Queue, which: usize, verts: &[SceneVertex]) {
        let need = verts.len() as u64 * VERTEX_BYTES;
        if need > self.vbuf[which].1 {
            let size = need.next_power_of_two();
            self.vbuf[which] = (self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("scene3d vertices"), size, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }), size);
        }
        if verts.is_empty() {
            return;
        }
        let mut bytes = Vec::with_capacity(need as usize);
        for v in verts {
            for f in v.pos.iter().chain([&v.r]).chain(v.uv.iter()).chain(v.color.iter()) {
                bytes.extend_from_slice(&f.to_ne_bytes());
            }
        }
        queue.write_buffer(&self.vbuf[which].0, 0, &bytes);
    }

    /// Record the drawing of `frame` into `encoder`; the picture is then in [`output`](Self::output).
    pub fn render(&mut self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, frame: &SceneFrame) {
        let (w, h) = (frame.size.0.max(1), frame.size.1.max(1));
        let mut q = frame.quality;
        q.msaa = if q.msaa >= 4 { 4 } else { 1 };
        q.supersample = q.supersample.max(1);
        let q = q.fit(w, h, self.max_dimension(), frame.vram_budget);
        if self.targets.as_ref().is_none_or(|t| t.key != (w, h, q)) {
            self.make_targets(w, h, q);
        }
        let pi = self.pipelines(q.msaa);
        let s = &frame.sky;
        let v4 = |a: [f32; 3], w: f32| [a[0], a[1], a[2], w];
        let vals: Vec<[f32; 4]> = vec![
            v4(frame.eye, 0.0),
            v4(frame.right, 0.0),
            v4(frame.up, 0.0),
            v4(frame.fwd, 0.0),
            [frame.focal, frame.center.0, frame.center.1, q.supersample as f32],
            [w as f32, h as f32, frame.near, FAR_PLANE],
            v4(s.haze, 0.0),
            v4(s.sky_top, 0.0),
            v4(s.sea_deep, 0.0),
            v4(s.sea_light, 0.0),
            v4(s.sun, s.time),
            [s.far, 0.0, 0.0, 0.0],
        ];
        let bytes: Vec<u8> = vals.iter().flatten().flat_map(|f| f.to_ne_bytes()).collect();
        queue.write_buffer(&self.ubuf, 0, &bytes);
        self.upload(queue, 0, &frame.opaque);
        self.upload(queue, 1, &frame.glass);

        let t = self.targets.as_ref().unwrap();
        let p = &self.pipes[pi].1;
        {
            let (view, resolve) = match &t.msaa_view {
                Some(m) => (m, Some(&t.big_view)),
                None => (&t.big_view, None),
            };
            let hz = s.haze;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene3d pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: resolve,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: hz[0] as f64, g: hz[1] as f64, b: hz[2] as f64, a: 1.0 }), store: wgpu::StoreOp::Store },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_bind_group(0, &self.ubind, &[]);
            pass.set_pipeline(&p.sky);
            pass.draw(0..3, 0..1);
            if !frame.opaque.is_empty() {
                pass.set_pipeline(&p.opaque);
                pass.set_vertex_buffer(0, self.vbuf[0].0.slice(..frame.opaque.len() as u64 * VERTEX_BYTES));
                pass.draw(0..frame.opaque.len() as u32, 0..1);
            }
            if !frame.glass.is_empty() {
                pass.set_pipeline(&p.glass);
                pass.set_vertex_buffer(0, self.vbuf[1].0.slice(..frame.glass.len() as u64 * VERTEX_BYTES));
                pass.draw(0..frame.glass.len() as u32, 0..1);
            }
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene3d downsample"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &t.out_view, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store }, depth_slice: None })],
                ..Default::default()
            });
            pass.set_pipeline(&self.down);
            pass.set_bind_group(0, &self.ubind, &[]);
            pass.set_bind_group(1, &t.big_bind, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// The finished picture (`frame.size`, display-encoded RGBA8).
    pub fn output(&self) -> Option<&wgpu::TextureView> {
        self.targets.as_ref().map(|t| &t.out_view)
    }

    /// Draw `frame` and read the result back to the CPU as RGBA8 rows (slow: for tests and screenshots).
    pub fn render_to_rgba(&mut self, queue: &wgpu::Queue, frame: &SceneFrame) -> Vec<u8> {
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("scene3d readback") });
        self.render(queue, &mut enc, frame);
        let t = self.targets.as_ref().unwrap();
        let (w, h) = (t.key.0, t.key.1);
        let row = (w * 4).div_ceil(256) * 256;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("scene3d readback"), size: (row * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        enc.copy_texture_to_buffer(
            t.out_tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let data = slice.get_mapped_range().expect("mapped range");
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            out.extend_from_slice(&data[y * row as usize..y * row as usize + (w * 4) as usize]);
        }
        out
    }
}

/// A GPU with no window, for tests, screenshots and servers (`None` if the machine has no usable adapter;
/// a software Vulkan such as llvmpipe counts). Also returns the adapter's name.
#[cfg(feature = "desktop")]
pub fn headless_gpu() -> Option<(wgpu::Device, wgpu::Queue, String)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, force_fallback_adapter: false, compatible_surface: None, ..Default::default() })).ok()?;
    let name = adapter.get_info().name;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { label: Some("headless"), ..Default::default() })).ok()?;
    Some((device, queue, name))
}
