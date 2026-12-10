ratatui-wgpu 0.6.0 as published (MIT), with two additions so a Vexlo window can be see-through:

* `Builder::with_alpha_mode(wgpu::CompositeAlphaMode)`: the surface is configured with this alpha mode instead of the
  adapter's first choice, which is usually `Opaque`.
* `Builder::with_transparent_background(bool)`: cells whose background is `Color::Reset` are written as zero
  (transparent black, which is right for a premultiplied surface) instead of the default background colour.

Changed files: src/backend/builder.rs, src/backend/wgpu_backend.rs. The golden test images were removed to keep the
copy small (so its own tests are not included).
