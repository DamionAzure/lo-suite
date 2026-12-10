//! Headless check of the overlay pass: renders to a texture and dumps raw RGBA.
//! Usage: cargo run --example overlay_test -- out.rgba
use vexlo::overlay::{Overlay, OverlayProcessor, Shared};
use ratatui::layout::Rect;
use ratatui_wgpu::{wgpu, PostProcessor};

const W: u32 = 640;
const H: u32 = 360;
static FONT: &[u8] = include_bytes!("../assets/CascadiaMono-Regular.ttf");

fn main() {
    let out = std::env::args().nth(1).expect("output path");
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::all(),
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        force_fallback_adapter: false,
        ..Default::default()
    }))
    .expect("no adapter");
    eprintln!("adapter: {:?}", adapter.get_info());
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .expect("device");

    let format = wgpu::TextureFormat::Rgba8Unorm;
    let size = wgpu::Extent3d { width: W, height: H, depth_or_array_layers: 1 };
    let mk = |usage| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    };
    let text_tex = mk(wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT);
    let target = mk(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
    let text_view = text_tex.create_view(&Default::default());
    let target_view = target.create_view(&Default::default());
    let cfg = wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format,
        width: W,
        height: H,
        present_mode: wgpu::PresentMode::Fifo,
        desired_maximum_frame_latency: 2,
        alpha_mode: wgpu::CompositeAlphaMode::Auto,
        view_formats: vec![],
        color_space: wgpu::SurfaceColorSpace::Auto,
    };

    // Stand-in for a Ratatui layout rect (cells), 12x22 px per cell.
    let shared = Shared::new();
    let area = Rect { x: 8, y: 3, width: 40, height: 12 };
    let mut ov = Overlay::new(&shared, (12.0, 22.0), FONT);
    let cyan = [0.35, 0.9, 1.0, 0.95];
    let o = ov.px(area, (0.5, 0.5)); // half a cell off the grid
    let (w, h) = ov.cells(30.0, 7.0);
    ov.fill(o, (w, h), [0.04, 0.05, 0.10, 0.58]);
    ov.frame(o, (w, h), 2.0, cyan);
    let (_, th) = ov.label((o.0 + 16.0, o.1 + 12.0), "Overlay layer", 36.0, [1.0; 4]);
    ov.label((o.0 + 16.0, o.1 + 18.0 + th), "14px text · alpha 0.58 · +0.5 cell", 14.0, [0.8, 0.9, 1.0, 0.9]);
    // Pill at the area's bottom-right, to check Rect anchoring.
    let (pw, ph) = ov.cells(16.0, 2.0);
    let pill = ov.px(area, (area.width as f32 - 16.5, area.height as f32 - 2.5));
    ov.fill(pill, (pw, ph), [0.05, 0.05, 0.10, 0.6]);
    ov.label((pill.0 + 10.0, pill.1 + 8.0), "bottom-right", 18.0, [1.0; 4]);
    ov.finish();

    let mut proc = OverlayProcessor::compile(&device, &text_view, &cfg, shared);

    let mut enc = device.create_command_encoder(&Default::default());
    {
        let _clear = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &text_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.1, g: 0.5, b: 0.45, a: 1.0 }),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            ..Default::default()
        });
    }
    proc.process(&mut enc, &queue, &text_view, &cfg, &target_view);

    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (W * 4 * H) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &target,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(W * 4),
                rows_per_image: Some(H),
            },
        },
        size,
    );
    queue.submit([enc.finish()]);

    let (tx, rx) = std::sync::mpsc::channel();
    buf.slice(..).map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
    device
        .poll(wgpu::PollType::Wait { submission_index: None, timeout: None })
        .unwrap();
    rx.recv().unwrap().unwrap();
    let view = buf.slice(..).get_mapped_range().unwrap();
    std::fs::write(&out, &*view).unwrap();
    eprintln!("wrote {out}");
}
