//! Pixel-space overlay drawn on top of the Ratatui cell grid.
//!
//! Hooks into `ratatui-wgpu` through its `PostProcessor` trait: the default
//! processor blits the cell grid to the surface, then we draw alpha-blended
//! sprites (solid rects and text bitmaps) at arbitrary pixel positions/sizes.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use ab_glyph::{point, Font as _, FontRef, PxScale, ScaleFont as _};
use ratatui::layout::Rect;
use ratatui_wgpu::{
    shaders::DefaultPostProcessor,
    wgpu::{self, util::DeviceExt as _},
    PostProcessor,
};

const WGSL: &str = r#"
struct U {
    rect: vec4<f32>,
    tint: vec4<f32>,
    uv: vec4<f32>,
    screen: vec2<f32>,
    srgb: u32,
    radius: f32,
    ring: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) local: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VOut {
    let c = vec2<f32>(f32(i & 1u), f32((i >> 1u) & 1u));
    let px = u.rect.xy + c * u.rect.zw;
    let ndc = vec2<f32>(px.x / u.screen.x * 2.0 - 1.0, 1.0 - px.y / u.screen.y * 2.0);
    var o: VOut;
    o.pos = vec4<f32>(ndc, 0.0, 1.0);
    o.uv = u.uv.xy + c * u.uv.zw;
    o.local = c * u.rect.zw;
    return o;
}

@fragment
fn fs_main(in: VOut) -> @location(0) vec4<f32> {
    var c = textureSample(tex, samp, in.uv) * u.tint;
    if (u.radius > 0.0) {
        // signed distance to a rounded rectangle; one pixel of anti-aliasing at the edge
        let hs = u.rect.zw * 0.5;
        let r = min(u.radius, min(hs.x, hs.y));
        let q = abs(in.local - hs) - hs + vec2<f32>(r, r);
        let d = length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
        var cov = clamp(0.5 - d, 0.0, 1.0);
        if (u.ring.x > 0.0) {
            // a stroke: the outer shape minus the same shape shrunk by the stroke width
            cov = cov - clamp(0.5 - (d + u.ring.x), 0.0, 1.0);
        }
        c.a = c.a * cov;
    }
    var rgb = c.rgb;
    if (u.srgb == 1u) {
        rgb = pow(rgb, vec3<f32>(2.2));
    }
    return vec4<f32>(rgb, c.a);
}
"#;

/// CPU-side RGBA8 image (straight alpha).
#[derive(Clone)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Image {
    /// 1x1 white pixel: tint it to get a solid rectangle.
    pub fn white() -> Self {
        Self { width: 1, height: 1, rgba: vec![255; 4] }
    }

    /// Rasterize `text` at any pixel size. White glyphs, coverage in alpha.
    pub fn text(font_data: &[u8], text: &str, px: f32) -> Self {
        let font = FontRef::try_from_slice(font_data).expect("font");
        let scaled = font.as_scaled(PxScale::from(px));
        let ascent = scaled.ascent();
        let height = (ascent - scaled.descent()).ceil() as u32 + 2;

        let mut caret = 1.0_f32;
        let mut prev = None;
        let mut glyphs = Vec::new();
        for ch in text.chars() {
            let id = scaled.glyph_id(ch);
            if let Some(p) = prev {
                caret += scaled.kern(p, id);
            }
            glyphs.push(id.with_scale_and_position(scaled.scale(), point(caret, 1.0 + ascent)));
            caret += scaled.h_advance(id);
            prev = Some(id);
        }
        let width = caret.ceil() as u32 + 2;

        let mut rgba = vec![255u8; (width * height * 4) as usize];
        for px in rgba.chunks_exact_mut(4) {
            px[3] = 0;
        }
        for g in glyphs {
            if let Some(outlined) = font.outline_glyph(g) {
                let b = outlined.px_bounds();
                outlined.draw(|x, y, cov| {
                    let (x, y) = (x as i32 + b.min.x as i32, y as i32 + b.min.y as i32);
                    if x >= 0 && y >= 0 && (x as u32) < width && (y as u32) < height {
                        let i = ((y as u32 * width + x as u32) * 4 + 3) as usize;
                        rgba[i] = rgba[i].max((cov * 255.0) as u8);
                    }
                });
            }
        }
        Self { width, height, rgba }
    }
}

/// One thing to draw: image `image` (index into `Shared::images`), at pixel
/// rect `rect = [x, y, w, h]`, multiplied by `tint` (rgba, 0..1).
#[derive(Clone, Copy)]
pub struct Sprite {
    pub image: usize,
    pub rect: [f32; 4],
    pub tint: [f32; 4],
    /// Part of the image to show, `[u, v, w, h]` in 0..1 (the whole image is `[0, 0, 1, 1]`).
    pub uv: [f32; 4],
    /// Corner radius in pixels (0 = square). The edge is anti-aliased.
    pub radius: f32,
    /// If above 0, draw only a stroke this many pixels wide, inside the rounded edge.
    pub ring: f32,
}

/// The whole image.
pub const FULL_UV: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

/// State shared between the app (writes sprites every frame) and the
/// post-processor (reads them while rendering).
pub struct Shared {
    images: Mutex<Vec<Image>>,
    /// (font ptr, px bits, text) -> (image index, width, height)
    text_cache: Mutex<HashMap<(usize, u32, String), (usize, u32, u32)>>,
    /// Pictures added by apps, by the key the app gave them (`None`: the app could not load it).
    pictures: Mutex<HashMap<String, Option<usize>>>,
    /// Image indices whose pixels changed since the last upload (see `stream`).
    dirty: Mutex<Vec<usize>>,
    sprites: Mutex<Vec<Sprite>>,
    hits: Mutex<Vec<Hit>>,
    /// The 3D scene to draw this frame (image index of its placeholder, the frame), see `Overlay::scene`.
    scene: Mutex<Option<(usize, crate::scene3d::SceneFrame)>>,
}

/// A clickable/touchable region in pixels, registered by `Overlay::hit`.
#[derive(Clone, Copy)]
pub struct Hit {
    pub id: u32,
    pub rect: [f32; 4],
}

impl Shared {
    /// Image 0 is always the white pixel.
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            images: Mutex::new(vec![Image::white()]),
            text_cache: Mutex::new(HashMap::new()),
            pictures: Mutex::new(HashMap::new()),
            dirty: Mutex::new(Vec::new()),
            sprites: Mutex::new(Vec::new()),
            hits: Mutex::new(Vec::new()),
            scene: Mutex::new(None),
        })
    }

    /// Rasterize text once and reuse it on later frames.
    /// Known limitation: every distinct (text, size) stays cached (CPU and
    /// GPU), so endlessly changing strings (e.g. a ticking counter) will grow
    /// memory until eviction is added.
    fn text_image(&self, font: &[u8], text: &str, px: f32) -> (usize, u32, u32) {
        let key = (font.as_ptr() as usize, px.to_bits(), text.to_string());
        let mut cache = self.text_cache.lock().unwrap();
        if let Some(v) = cache.get(&key) {
            return *v;
        }
        let img = Image::text(font, text, px);
        let (w, h) = (img.width, img.height);
        let mut images = self.images.lock().unwrap();
        images.push(img);
        let v = (images.len() - 1, w, h);
        cache.insert(key, v);
        v
    }

    /// The image index for `key`, loading it with `load` the first time (a failed load is remembered).
    pub fn picture(&self, key: &str, load: impl FnOnce() -> Option<Image>) -> Option<usize> {
        let mut pics = self.pictures.lock().unwrap();
        if let Some(v) = pics.get(key) {
            return *v;
        }
        let idx = load().map(|img| {
            let mut images = self.images.lock().unwrap();
            images.push(img);
            images.len() - 1
        });
        pics.insert(key.to_string(), idx);
        idx
    }

    /// An image whose pixels change every frame (a game view, a video). The first call under `key`
    /// adds it; later calls with the same size overwrite it in place on the GPU. A size change
    /// allocates a new image (the old one stays), so keep the size steady.
    pub fn stream(&self, key: &str, img: Image) -> usize {
        let mut pics = self.pictures.lock().unwrap();
        let mut images = self.images.lock().unwrap();
        if let Some(Some(i)) = pics.get(key).copied() {
            if images[i].width == img.width && images[i].height == img.height {
                images[i] = img;
                self.dirty.lock().unwrap().push(i);
                return i;
            }
        }
        images.push(img);
        let i = images.len() - 1;
        pics.insert(key.to_string(), Some(i));
        i
    }

    /// A copy of image `index` (as used by [`Sprite::image`]). For headless renderers and tests.
    pub fn image(&self, index: usize) -> Option<Image> {
        self.images.lock().unwrap().get(index).cloned()
    }

    /// The 3D scene queued by `Overlay::scene` this frame, if any (the window shell takes it itself; this is for
    /// headless renderers and tests).
    pub fn take_scene(&self) -> Option<crate::scene3d::SceneFrame> {
        self.scene.lock().unwrap().take().map(|(_, f)| f)
    }

    /// The queued scene with the sprite image it belongs in (for the CPU renderer).
    pub(crate) fn take_scene_placed(&self) -> Option<(usize, crate::scene3d::SceneFrame)> {
        self.scene.lock().unwrap().take()
    }

    /// The finished frame's sprites and the images they use, without copying any pixels.
    pub(crate) fn with_drawing(&self, draw: impl FnOnce(&[Sprite], &[Image])) {
        let sprites = self.sprites.lock().unwrap();
        let images = self.images.lock().unwrap();
        // nothing reads `dirty` but the GPU uploader; keep it from piling up
        self.dirty.lock().unwrap().clear();
        draw(&sprites, &images);
    }

    pub fn set_sprites(&self, sprites: Vec<Sprite>) {
        *self.sprites.lock().unwrap() = sprites;
    }

    fn set_frame(&self, sprites: Vec<Sprite>, hits: Vec<Hit>) {
        *self.sprites.lock().unwrap() = sprites;
        *self.hits.lock().unwrap() = hits;
    }

    /// A copy of the sprites drawn in the most recently finished frame (in draw order).
    pub fn sprites(&self) -> Vec<Sprite> {
        self.sprites.lock().unwrap().clone()
    }

    /// Topmost hit region containing the pixel position (regions registered
    /// later in the frame win), from the most recently finished frame.
    pub fn hit_test(&self, pos: (f32, f32)) -> Option<u32> {
        self.hits.lock().unwrap().iter().rev().find_map(|h| {
            let [x, y, w, hgt] = h.rect;
            (pos.0 >= x && pos.0 < x + w && pos.1 >= y && pos.1 < y + hgt).then_some(h.id)
        })
    }
}

/// Immediate-mode builder for one frame of overlay content. Positions are
/// anchored to Ratatui `Rect`s with fractional-cell offsets, so the overlay
/// follows your layout (and window resizes) automatically.
pub struct Overlay<'a> {
    shared: &'a Shared,
    cell: (f32, f32),
    font: &'a [u8],
    sprites: Vec<Sprite>,
    hits: Vec<Hit>,
}

impl<'a> Overlay<'a> {
    /// `cell` is the size of one terminal cell in pixels; `font` is the
    /// default font for `label`.
    pub fn new(shared: &'a Shared, cell: (f32, f32), font: &'a [u8]) -> Self {
        Self { shared, cell, font, sprites: Vec::new(), hits: Vec::new() }
    }

    /// Pixel position of `area`'s top-left corner, shifted by a fractional
    /// number of cells (e.g. `(0.5, 0.5)` = half a cell right and down).
    pub fn px(&self, area: Rect, offset_cells: (f32, f32)) -> (f32, f32) {
        (
            (area.x as f32 + offset_cells.0) * self.cell.0,
            (area.y as f32 + offset_cells.1) * self.cell.1,
        )
    }

    /// Convert a size in (fractional) cells to pixels.
    pub fn cells(&self, w: f32, h: f32) -> (f32, f32) {
        (w * self.cell.0, h * self.cell.1)
    }

    /// An image stretched to `size` pixels at `origin`. `key` names it (a file path, say): `load` runs
    /// only the first time. `tint` multiplies the pixels (white = unchanged). False if it could not load.
    /// Draw a streamed image (see `Shared::stream`) stretched to `size` pixels at `origin`.
    pub fn stream(&mut self, key: &str, img: Image, origin: (f32, f32), size: (f32, f32), tint: [f32; 4]) {
        let image = self.shared.stream(key, img);
        self.sprites.push(Sprite { image, rect: [origin.0, origin.1, size.0, size.1], tint, uv: FULL_UV, radius: 0.0, ring: 0.0 });
    }

    pub fn picture(&mut self, key: &str, load: impl FnOnce() -> Option<Image>, origin: (f32, f32), size: (f32, f32), tint: [f32; 4]) -> bool {
        let Some(image) = self.shared.picture(key, load) else { return false };
        self.sprites.push(Sprite { image, rect: [origin.0, origin.1, size.0, size.1], tint, uv: FULL_UV, radius: 0.0, ring: 0.0 });
        true
    }

    /// Filled rectangle. `color` is straight-alpha RGBA, 0..1.
    pub fn fill(&mut self, origin: (f32, f32), size: (f32, f32), color: [f32; 4]) {
        self.sprites.push(Sprite {
            image: 0,
            rect: [origin.0, origin.1, size.0, size.1],
            tint: color,
            uv: FULL_UV,
            radius: 0.0,
            ring: 0.0,
        });
    }

    /// A filled rectangle with rounded, anti-aliased corners (`radius` in pixels).
    pub fn fill_rounded(&mut self, origin: (f32, f32), size: (f32, f32), radius: f32, color: [f32; 4]) {
        self.sprites.push(Sprite { image: 0, rect: [origin.0, origin.1, size.0, size.1], tint: color, uv: FULL_UV, radius, ring: 0.0 });
    }

    /// A rounded outline `width` pixels thick, drawn inside `origin`/`size`.
    pub fn stroke_rounded(&mut self, origin: (f32, f32), size: (f32, f32), radius: f32, width: f32, color: [f32; 4]) {
        self.sprites.push(Sprite { image: 0, rect: [origin.0, origin.1, size.0, size.1], tint: color, uv: FULL_UV, radius, ring: width });
    }

    /// Rectangle outline drawn inside `origin`/`size`.
    pub fn frame(&mut self, origin: (f32, f32), size: (f32, f32), thickness: f32, color: [f32; 4]) {
        let (x, y) = origin;
        let (w, h) = size;
        let t = thickness;
        self.fill((x, y), (w, t), color);
        self.fill((x, y + h - t), (w, t), color);
        self.fill((x, y + t), (t, h - 2.0 * t), color);
        self.fill((x + w - t, y + t), (t, h - 2.0 * t), color);
    }

    /// Size in pixels that `label` would draw `text` at (rasterizes and caches it).
    pub fn text_size(&self, text: &str, px: f32) -> (f32, f32) {
        let (_, w, h) = self.shared.text_image(self.font, text, px);
        (w as f32, h as f32)
    }

    /// Text at any pixel size. Returns the drawn size in pixels.
    pub fn label(&mut self, origin: (f32, f32), text: &str, px: f32, color: [f32; 4]) -> (f32, f32) {
        let (image, w, h) = self.shared.text_image(self.font, text, px);
        self.sprites.push(Sprite {
            image,
            rect: [origin.0, origin.1, w as f32, h as f32],
            tint: color,
            uv: FULL_UV,
            radius: 0.0,
            ring: 0.0,
        });
        (w as f32, h as f32)
    }

    /// Like [`label`](Self::label) but with an explicit font (bold or italic faces, a second family, ...).
    pub fn label_with(
        &mut self,
        font: &[u8],
        origin: (f32, f32),
        text: &str,
        px: f32,
        color: [f32; 4],
    ) -> (f32, f32) {
        let (image, w, h) = self.shared.text_image(font, text, px);
        self.sprites.push(Sprite {
            image,
            rect: [origin.0, origin.1, w as f32, h as f32],
            tint: color,
            uv: FULL_UV,
            radius: 0.0,
            ring: 0.0,
        });
        (w as f32, h as f32)
    }

    /// A 3D scene drawn by the GPU (see [`crate::scene3d`]) and shown stretched to `size` pixels at `origin`.
    /// `key` names it; keep the frame's `size` steady between frames.
    pub fn scene(&mut self, key: &str, frame: crate::scene3d::SceneFrame, origin: (f32, f32), size: (f32, f32)) {
        if let Some(image) = self.shared.picture(key, || Some(Image::white())) {
            self.sprites.push(Sprite { image, rect: [origin.0, origin.1, size.0, size.1], tint: [1.0; 4], uv: FULL_UV, radius: 0.0, ring: 0.0 });
            *self.shared.scene.lock().unwrap() = Some((image, frame));
        }
    }

    /// Register a pointer/touch region (pixels). Later regions sit on top.
    /// Query with `Shared::hit_test` or the `input::Pointer` helper.
    pub fn hit(&mut self, id: u32, origin: (f32, f32), size: (f32, f32)) {
        self.hits.push(Hit { id, rect: [origin.0, origin.1, size.0, size.1] });
    }

    /// How much has been drawn and registered so far, for [`shift_since`](Self::shift_since).
    pub fn mark(&self) -> (usize, usize) {
        (self.sprites.len(), self.hits.len())
    }

    /// Move everything drawn, and every region registered, since `mark` by `by` pixels.
    pub fn shift_since(&mut self, mark: (usize, usize), by: (f32, f32)) {
        for s in self.sprites.iter_mut().skip(mark.0) {
            s.rect[0] += by.0;
            s.rect[1] += by.1;
        }
        for h in self.hits.iter_mut().skip(mark.1) {
            h.rect[0] += by.0;
            h.rect[1] += by.1;
        }
    }

    /// Hand the frame (sprites + hit regions) to the renderer and input.
    pub fn finish(self) {
        self.shared.set_frame(self.sprites, self.hits);
    }
}

struct Slot {
    ubuf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    image: usize,
}

pub struct OverlayProcessor {
    inner: DefaultPostProcessor,
    shared: Arc<Shared>,
    device: wgpu::Device,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    gpu_images: Vec<wgpu::TextureView>,
    gpu_textures: Vec<wgpu::Texture>,
    slots: Vec<Slot>,
    scene: Option<crate::scene3d::SceneRenderer>,
    scene_generation: u32,
}

impl PostProcessor for OverlayProcessor {
    type UserData = Arc<Shared>;

    fn compile(
        device: &wgpu::Device,
        text_view: &wgpu::TextureView,
        surface_config: &wgpu::SurfaceConfiguration,
        shared: Self::UserData,
    ) -> Self {
        let inner = DefaultPostProcessor::compile(device, text_view, surface_config, ());

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("overlay layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("overlay shader"),
            source: wgpu::ShaderSource::Wgsl(WGSL.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("overlay pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("overlay pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_config.format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        Self {
            inner,
            shared,
            device: device.clone(),
            pipeline,
            layout,
            sampler,
            gpu_images: Vec::new(),
            gpu_textures: Vec::new(),
            slots: Vec::new(),
            scene: None,
            scene_generation: u32::MAX,
        }
    }

    fn resize(
        &mut self,
        device: &wgpu::Device,
        text_view: &wgpu::TextureView,
        surface_config: &wgpu::SurfaceConfiguration,
    ) {
        self.inner.resize(device, text_view, surface_config);
    }

    fn process(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        text_view: &wgpu::TextureView,
        surface_config: &wgpu::SurfaceConfiguration,
        surface_view: &wgpu::TextureView,
    ) {
        // 1. The normal cell grid.
        self.inner.process(encoder, queue, text_view, surface_config, surface_view);

        // 2. Upload any images added since the last frame (compile() has no queue).
        {
            let images = self.shared.images.lock().unwrap();
            for img in images.iter().skip(self.gpu_images.len()) {
                let tex = self.device.create_texture_with_data(
                    queue,
                    &wgpu::TextureDescriptor {
                        label: Some("overlay image"),
                        size: wgpu::Extent3d {
                            width: img.width,
                            height: img.height,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                        view_formats: &[],
                    },
                    wgpu::util::TextureDataOrder::LayerMajor,
                    &img.rgba,
                );
                self.gpu_images.push(tex.create_view(&wgpu::TextureViewDescriptor::default()));
                self.gpu_textures.push(tex);
            }
            let dirty: Vec<usize> = std::mem::take(&mut *self.shared.dirty.lock().unwrap());
            for i in dirty {
                if let (Some(img), Some(tex)) = (images.get(i), self.gpu_textures.get(i)) {
                    queue.write_texture(
                        tex.as_image_copy(),
                        &img.rgba,
                        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(img.width * 4), rows_per_image: Some(img.height) },
                        wgpu::Extent3d { width: img.width, height: img.height, depth_or_array_layers: 1 },
                    );
                }
            }
        }

        // 2b. The GPU-drawn 3D scene, if the app sent one: render it, then show its texture through its sprite.
        if let Some((image, frame)) = self.shared.scene.lock().unwrap().take() {
            let renderer = self.scene.get_or_insert_with(|| crate::scene3d::SceneRenderer::new(&self.device));
            renderer.render(queue, encoder, &frame);
            if renderer.generation != self.scene_generation {
                if let (Some(view), Some(slot)) = (renderer.output(), self.gpu_images.get_mut(image)) {
                    *slot = view.clone();
                    self.scene_generation = renderer.generation;
                    self.slots.clear(); // the bind groups hold the old texture
                }
            }
        }

        // 3. Per-sprite uniforms + bind groups (built before the pass starts).
        let sprites: Vec<Sprite> = self.shared.sprites.lock().unwrap().clone();
        let srgb = u32::from(surface_config.format.is_srgb());
        for (i, s) in sprites.iter().enumerate() {
            if self.slots.len() <= i || self.slots[i].image != s.image {
                let ubuf = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("overlay uniforms"),
                    size: 80,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("overlay bind group"),
                    layout: &self.layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&self.gpu_images[s.image]),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                        },
                    ],
                });
                let slot = Slot { ubuf, bind_group, image: s.image };
                if self.slots.len() <= i {
                    self.slots.push(slot);
                } else {
                    self.slots[i] = slot;
                }
            }
            let vals: [f32; 20] = [
                s.rect[0], s.rect[1], s.rect[2], s.rect[3],
                s.tint[0], s.tint[1], s.tint[2], s.tint[3],
                s.uv[0], s.uv[1], s.uv[2], s.uv[3],
                surface_config.width as f32,
                surface_config.height as f32,
                f32::from_bits(srgb),
                s.radius,
                s.ring, 0.0, 0.0, 0.0,
            ];
            let bytes: Vec<u8> = vals.iter().flat_map(|v| v.to_ne_bytes()).collect();
            queue.write_buffer(&self.slots[i].ubuf, 0, &bytes);
        }

        // 4. Draw them over the grid (Load, don't clear).
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("overlay pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: surface_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        for slot in self.slots.iter().take(sprites.len()) {
            pass.set_bind_group(0, &slot.bind_group, &[]);
            pass.draw(0..4, 0..1);
        }
    }

    fn needs_update(&self) -> bool {
        true
    }
}

#[cfg(all(test, feature = "desktop"))]
mod scene_tests {
    use super::*;
    use crate::scene3d::{headless_gpu, Sky, SceneFrame, SceneQuality, SceneVertex};

    /// The whole path a window takes: an app queues a 3D scene and a HUD sprite, the processor renders the scene
    /// on the GPU and composites everything onto the surface texture.
    #[test]
    fn the_processor_draws_the_scene_on_the_gpu_and_the_overlay_on_top() {
        let Some((device, queue, name)) = headless_gpu() else {
            eprintln!("no GPU adapter: skipping");
            return;
        };
        let (w, h) = (128u32, 96u32);
        let tex = |usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage,
                view_formats: &[],
            })
        };
        let text = tex(wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST);
        let surface = tex(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let (text_view, surface_view) = (text.create_view(&Default::default()), surface.create_view(&Default::default()));
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: wgpu::TextureFormat::Rgba8Unorm,
            width: w,
            height: h,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: vec![],
            color_space: Default::default(),
        };
        let shared = Shared::new();
        let mut proc = <OverlayProcessor as PostProcessor>::compile(&device, &text_view, &config, shared.clone());

        // eye 100 up looking north: sky above the horizon, sea below, a red wall triangle straight ahead
        let tri = |p: [f32; 3]| SceneVertex { pos: p, r: 0.0, uv: [0.0; 2], color: [1.0, 0.0, 0.0, 1.0] };
        let frame = SceneFrame {
            size: (w, h),
            eye: [0.0, 0.0, 100.0],
            right: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fwd: [0.0, 1.0, 0.0],
            focal: 64.0,
            center: (w as f32 / 2.0, h as f32 / 2.0),
            near: 0.6,
            sky: Sky { haze: [0.69, 0.8, 0.89], sky_top: [0.2, 0.43, 0.77], sea_deep: [0.08, 0.3, 0.5], sea_light: [0.17, 0.47, 0.67], far: 1500.0, sun: [0.4, 0.3, 0.8], time: 0.0 },
            opaque: vec![tri([-30.0, 50.0, 90.0]), tri([30.0, 50.0, 90.0]), tri([0.0, 50.0, 140.0])],
            glass: vec![],
            quality: SceneQuality { msaa: 4, supersample: 2 },
            vram_budget: 256 << 20,
        };
        // a few frames first: the second and later ones reuse the scene's texture and bindings
        for _ in 0..3 {
            let mut ov = Overlay::new(&shared, (8.0, 16.0), &[]);
            ov.scene("scene", frame.clone(), (0.0, 0.0), (w as f32, h as f32));
            ov.finish();
            let mut enc = device.create_command_encoder(&Default::default());
            proc.process(&mut enc, &queue, &text_view, &config, &surface_view);
            queue.submit([enc.finish()]);
        }
        let mut ov = Overlay::new(&shared, (8.0, 16.0), &[]);
        ov.scene("scene", frame, (0.0, 0.0), (w as f32, h as f32));
        ov.fill((100.0, 4.0), (20.0, 12.0), [0.0, 1.0, 0.0, 1.0]); // a HUD mark drawn over the scene
        ov.finish();

        let mut enc = device.create_command_encoder(&Default::default());
        proc.process(&mut enc, &queue, &text_view, &config, &surface_view);
        let row = (w * 4).div_ceil(256) * 256;
        let buf = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (row * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        enc.copy_texture_to_buffer(
            surface.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        queue.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let data = buf.slice(..).get_mapped_range().expect("mapped");
        let px = |x: u32, y: u32| -> [u8; 3] {
            let i = (y * row + x * 4) as usize;
            [data[i], data[i + 1], data[i + 2]]
        };
        let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(x, y)| (*x as i32 - y as i32).abs() <= 12);
        assert!(near(px(10, 5), [51, 110, 196]) || px(10, 5)[2] > 150, "[{name}] sky at the top: {:?}", px(10, 5));
        let sea = px(10, 90);
        assert!(sea[2] > sea[0] && sea[0] < 90, "[{name}] sea at the bottom: {sea:?}");
        assert!(near(px(64, 44), [255, 0, 0]), "[{name}] the red triangle ahead: {:?}", px(64, 44));
        assert!(near(px(110, 10), [0, 255, 0]), "[{name}] the overlay sprite on top: {:?}", px(110, 10));
        drop(data);
    }
}
