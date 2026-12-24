use super::*;
use crate::{
    overlay::{Image, Overlay},
    scene3d::{SceneFrame, SceneQuality, SceneVertex, Sky},
};
use ratatui::{
    Terminal,
    backend::TestBackend,
    layout::Rect,
    style::{Modifier, Style},
    widgets::{Block, Paragraph},
};

const FONT: &[u8] = crate::demo::REGULAR;
const LOOK: Look = Look { bg: Color::Rgb(10, 20, 30), fg: Color::White, transparent: false };

fn draw(cols: u16, rows: u16, size: (u32, u32), look: Look, ui: impl Fn(&mut ratatui::Frame)) -> Canvas {
    let mut term = Terminal::new(TestBackend::new(cols, rows)).unwrap();
    term.draw(|f| ui(f)).unwrap();
    let shared = Shared::new();
    let mut r = CpuRenderer::new(crate::demo::REGULAR, None);
    r.render(term.backend().buffer(), &shared, size, look, 0.0).clone()
}

#[test]
fn an_empty_grid_is_the_background_colour_or_clear_in_a_see_through_window() {
    let c = draw(4, 2, (41, 19), LOOK, |_| {});
    assert!(c.pixels.iter().all(|p| *p == 0xFF0A_141E), "{:08x}", c.pixels[0]);
    let c = draw(4, 2, (41, 19), Look { transparent: true, ..LOOK }, |f| {
        f.render_widget(Block::new().style(Style::new().bg(Color::Rgb(200, 0, 0))), Rect::new(0, 0, 1, 1));
    });
    assert_eq!(c.pixel(2, 2), [200, 0, 0, 255], "a cell with a colour stays solid");
    assert_eq!(c.pixel(30, 15), [0, 0, 0, 0], "a Reset cell is see-through");
}

#[test]
fn text_has_ink_in_its_own_cells_and_colours_follow_the_style() {
    let c = draw(6, 1, (60, 20), LOOK, |f| {
        f.render_widget(Paragraph::new("W").style(Style::new().fg(Color::Rgb(0, 255, 0))), Rect::new(0, 0, 1, 1));
        f.render_widget(Paragraph::new("W").style(Style::new().fg(Color::Yellow).add_modifier(Modifier::REVERSED)), Rect::new(3, 0, 1, 1));
    });
    let inked = |x0: u32, x1: u32, f: &dyn Fn([u8; 4]) -> bool| (0..20).flat_map(|y| (x0..x1).map(move |x| (x, y))).filter(|&(x, y)| f(c.pixel(x, y))).count();
    assert!(inked(0, 10, &|p| p[1] > 200 && p[0] < 60) > 8, "green ink in the first cell");
    assert_eq!(inked(12, 28, &|p| p != [10, 20, 30, 255]), 0, "nothing between");
    assert!(inked(30, 40, &|p| p == [255, 255, 0, 255]) > 100, "reversed: the cell is filled with the foreground colour");
}

#[test]
fn box_lines_join_from_cell_to_cell_and_blocks_fill_their_share() {
    let c = draw(4, 3, (40, 60), LOOK, |f| {
        f.render_widget(Block::bordered(), Rect::new(0, 0, 4, 3));
    });
    let white = |x: u32, y: u32| c.pixel(x, y) == [255, 255, 255, 255];
    // the top edge is unbroken from the first cell's middle to the last cell's middle, the left edge likewise
    assert!((6..34).all(|x| white(x, 9) || white(x, 10)), "top edge");
    assert!((10..50).all(|y| white(4, y) || white(5, y)), "left edge");
    let c = draw(2, 1, (16, 16), LOOK, |f| {
        f.render_widget(Paragraph::new("▄█"), Rect::new(0, 0, 2, 1));
    });
    assert_eq!(c.pixel(3, 3), [10, 20, 30, 255], "lower half block leaves the top");
    assert_eq!(c.pixel(3, 12), [255, 255, 255, 255]);
    assert_eq!(c.pixel(12, 3), [255, 255, 255, 255]);
}

#[test]
fn sprites_blend_round_off_and_stay_inside_the_window() {
    let shared = Shared::new();
    let mut ov = Overlay::new(&shared, (8.0, 16.0), FONT);
    ov.fill((-10.0, -10.0), (30.0, 30.0), [1.0, 0.0, 0.0, 0.5]);
    ov.fill_rounded((40.0, 4.0), (20.0, 20.0), 10.0, [0.0, 1.0, 0.0, 1.0]);
    ov.stroke_rounded((64.0, 4.0), (20.0, 20.0), 2.0, 3.0, [0.0, 0.0, 1.0, 1.0]);
    ov.fill((90.0, 30.0), (500.0, 500.0), [1.0; 4]);
    ov.finish();
    let buffer = Buffer::empty(Rect::new(0, 0, 12, 2));
    let mut r = CpuRenderer::new(crate::demo::REGULAR, None);
    let c = r.render(&buffer, &shared, (96, 32), Look { transparent: true, ..LOOK }, 0.0);
    let p = c.pixel(5, 5);
    assert!(p[0].abs_diff(128) <= 1 && p[3].abs_diff(128) <= 1 && p[1] == 0, "half red over nothing, premultiplied: {p:?}");
    assert_eq!(c.pixel(50, 14), [0, 255, 0, 255], "middle of the disc");
    assert_eq!(c.pixel(40, 4)[3], 0, "its corner is cut off");
    assert_eq!(c.pixel(65, 14), [0, 0, 255, 255], "the ring");
    assert_eq!(c.pixel(74, 14)[3], 0, "the ring is hollow");
    assert_eq!(c.pixel(95, 31), [255, 255, 255, 255], "clipped at the window edge");
}

fn test_scene(w: u32, h: u32) -> SceneFrame {
    let v = |p: [f32; 3], c: [f32; 4]| SceneVertex { pos: p, r: 0.0, uv: [0.0; 2], color: c };
    let (red, blue) = ([1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]);
    let disc = |centre: [f32; 3], r: f32, c: [f32; 4]| [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(|uv| SceneVertex { pos: centre, r, uv, color: c });
    SceneFrame {
        size: (w, h),
        eye: [0.0, 0.0, 100.0],
        right: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        fwd: [0.0, 1.0, 0.0],
        focal: w as f32 / 2.0,
        center: (w as f32 / 2.0, h as f32 / 2.0),
        near: 0.6,
        sky: Sky { haze: [0.69, 0.8, 0.89], sky_top: [0.2, 0.43, 0.77], sea_deep: [0.08, 0.3, 0.5], sea_light: [0.17, 0.47, 0.67], far: 1500.0, sun: [0.3, 0.8, 0.5], time: 2.0 },
        // a red triangle, a blue one partly in front of it, and one that reaches behind the camera
        opaque: vec![
            v([-30.0, 60.0, 80.0], red), v([30.0, 60.0, 80.0], red), v([0.0, 60.0, 130.0], red),
            v([-5.0, 40.0, 85.0], blue), v([20.0, 40.0, 85.0], blue), v([10.0, 40.0, 100.0], blue),
            v([-20.0, -10.0, 70.0], red), v([-14.0, 50.0, 70.0], blue), v([-8.0, 50.0, 70.0], red),
        ],
        glass: disc([15.0, 30.0, 105.0], 6.0, [0.0, 1.0, 0.0, 0.5]).to_vec(),
        quality: SceneQuality { msaa: 1, supersample: 1 },
        vram_budget: 256 << 20,
    }
}

/// Mean difference per channel, and the share of pixels off by more than `limit` in some channel.
fn compare(a: &[u8], b: &[u8], limit: u8) -> (f64, f64) {
    assert_eq!(a.len(), b.len());
    let (mut sum, mut off) = (0u64, 0u64);
    for (p, q) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        sum += (0..3).map(|i| p[i].abs_diff(q[i]) as u64).sum::<u64>();
        off += u64::from((0..3).any(|i| p[i].abs_diff(q[i]) > limit));
    }
    let n = (a.len() / 4) as f64;
    (sum as f64 / (n * 3.0), off as f64 / n)
}

#[test]
fn the_cpu_scene_matches_the_gpu_scene() {
    let Some((device, queue, name)) = crate::scene3d::headless_gpu() else {
        eprintln!("no GPU adapter: skipping");
        return;
    };
    let frame = test_scene(192, 128);
    let gpu = crate::scene3d::SceneRenderer::new(&device).render_to_rgba(&queue, &frame);
    let cpu = render_scene(&frame);
    let (mean, off) = compare(&gpu, &cpu.rgba, 24);
    println!("[{name}] scene: mean difference {mean:.2}, {:.2}% of pixels differ noticeably", off * 100.0);
    assert!(mean < 2.0 && off < 0.02, "[{name}] mean {mean}, off {off}");
}

/// The same sprites through the GPU overlay pipeline and through the CPU canvas.
#[test]
fn the_cpu_overlay_matches_the_gpu_overlay() {
    use crate::overlay::OverlayProcessor;
    use ratatui_wgpu::{PostProcessor, wgpu};
    let Some((device, queue, name)) = crate::scene3d::headless_gpu() else {
        eprintln!("no GPU adapter: skipping");
        return;
    };
    let (w, h) = (256u32, 128u32);
    let picture = || {
        let rgba = (0..8u32 * 8).flat_map(|i| [(i % 8 * 32) as u8, (i / 8 * 32) as u8, 128, if i % 3 == 0 { 100 } else { 255 }]).collect();
        Some(Image { width: 8, height: 8, rgba })
    };
    let build = |shared: &Shared| {
        let mut ov = Overlay::new(shared, (8.0, 16.0), FONT);
        ov.fill((4.0, 4.0), (100.0, 60.0), [0.2, 0.4, 0.8, 0.7]);
        ov.fill_rounded((30.5, 20.25), (90.0, 50.0), 14.0, [0.9, 0.3, 0.1, 0.9]);
        ov.stroke_rounded((130.0, 10.0), (80.0, 80.0), 40.0, 4.0, [0.3, 1.0, 0.4, 1.0]);
        ov.picture("p", picture, (10.0, 70.0), (50.0, 50.0), [1.0, 1.0, 1.0, 0.9]);
        ov.label((70.0, 90.0), "Hello, CPU 123", 24.0, [1.0, 0.95, 0.8, 1.0]);
        ov.finish();
    };

    let tex = |usage| device.create_texture(&wgpu::TextureDescriptor { label: None, size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::Rgba8Unorm, usage, view_formats: &[] });
    let text = tex(wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST);
    let surface = tex(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
    let (text_view, surface_view) = (text.create_view(&Default::default()), surface.create_view(&Default::default()));
    // the "cell grid" behind the sprites: a flat colour
    let back: Vec<u8> = (0..w * h).flat_map(|_| [10u8, 20, 30, 255]).collect();
    queue.write_texture(text.as_image_copy(), &back, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) }, wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 });
    let config = wgpu::SurfaceConfiguration { usage: wgpu::TextureUsages::RENDER_ATTACHMENT, format: wgpu::TextureFormat::Rgba8Unorm, width: w, height: h, present_mode: wgpu::PresentMode::Fifo, desired_maximum_frame_latency: 2, alpha_mode: wgpu::CompositeAlphaMode::Auto, view_formats: vec![], color_space: Default::default() };
    let shared = Shared::new();
    let mut proc = <OverlayProcessor as PostProcessor>::compile(&device, &text_view, &config, shared.clone());
    build(&shared);
    let mut enc = device.create_command_encoder(&Default::default());
    proc.process(&mut enc, &queue, &text_view, &config, &surface_view);
    let row = (w * 4).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (row * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    enc.copy_texture_to_buffer(surface.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } }, wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 });
    queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let data = buf.slice(..).get_mapped_range().expect("mapped");
    let gpu: Vec<u8> = (0..h).flat_map(|y| data[(y * row) as usize..(y * row + w * 4) as usize].to_vec()).collect();

    let shared = Shared::new();
    build(&shared);
    let mut r = CpuRenderer::new(crate::demo::REGULAR, None);
    let cpu = r.render(&Buffer::empty(Rect::new(0, 0, 32, 8)), &shared, (w, h), LOOK, 0.0).to_rgba();
    let (mean, off) = compare(&gpu, &cpu, 24);
    println!("[{name}] overlay: mean difference {mean:.2}, {:.2}% of pixels differ noticeably", off * 100.0);
    assert!(mean < 1.5 && off < 0.01, "[{name}] mean {mean}, off {off}");
}
