#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct PodContentMask {
    bounds: [f32; 4],
    fade: [f32; 8],
}

#[cfg(all(not(target_family = "wasm"), any(test, feature = "test-support")))]
pub(crate) fn new_transparent() -> anyhow::Result<crate::wgpu_renderer::WgpuHeadlessRenderer> {
    let mut renderer = crate::wgpu_renderer::WgpuHeadlessRenderer::new()?;
    renderer.core = crate::wgpu_renderer::WgpuRendererCore::new(
        &renderer.context, renderer.core.atlas.clone(), renderer.core.target_format,
        wgpu::CompositeAlphaMode::PreMultiplied,
    );
    renderer.fast_transparent = true;
    Ok(renderer)
}

#[cfg(all(not(target_family = "wasm"), any(test, feature = "bench-support", feature = "test-support")))]
pub(crate) fn headless_clear(transparent: bool) -> wgpu::Color {
    if transparent { wgpu::Color::TRANSPARENT } else { wgpu::Color::BLACK }
}

#[cfg(any(target_os = "linux", target_os = "freebsd", target_arch = "wasm32"))]
pub(crate) const STORAGE_BUFFER_SHADERS: &str = concat!(
    include_str!("shaders.wgsl"),
    include_str!("../../shaders_storage.wgsl"),
);
#[cfg(not(any(target_os = "linux", target_os = "freebsd", target_arch = "wasm32")))]
pub(crate) const STORAGE_BUFFER_SHADERS: &str = concat!(
    include_str!("../../shaders.wgsl"),
    include_str!("../../shaders_storage.wgsl"),
);

#[cfg(any(target_os = "linux", target_os = "freebsd", target_arch = "wasm32"))]
pub(crate) const WEBGL_SHADERS: &str = concat!(
    include_str!("shaders.wgsl"),
    include_str!("shaders_webgl.wgsl"),
);
#[cfg(not(any(target_os = "linux", target_os = "freebsd", target_arch = "wasm32")))]
pub(crate) const WEBGL_SHADERS: &str = concat!(
    include_str!("../../shaders.wgsl"),
    include_str!("../../shaders_webgl.wgsl"),
);

#[cfg(any(target_os = "linux", target_os = "freebsd", target_arch = "wasm32"))]
pub(crate) const SUBPIXEL_SHADERS: &str = concat!(
    "enable dual_source_blending;\n",
    include_str!("shaders.wgsl"),
    include_str!("../../shaders_storage.wgsl"),
    include_str!("shaders_subpixel.wgsl"),
);
#[cfg(not(any(target_os = "linux", target_os = "freebsd", target_arch = "wasm32")))]
pub(crate) const SUBPIXEL_SHADERS: &str = concat!(
    "enable dual_source_blending;\n",
    include_str!("../../shaders.wgsl"),
    include_str!("../../shaders_storage.wgsl"),
    include_str!("../../shaders_subpixel.wgsl"),
);

#[cfg(test)]
pub(crate) fn check_record_sizes() {
    use gpui::{Quad, Shadow, Underline, MonochromeSprite, SubpixelSprite, PolychromeSprite};
    use crate::wgpu_renderer::{PathRasterizationVertex, PathSprite};

        assert_eq!(std::mem::size_of::<Quad>(), if cfg!(any(target_os = "linux", target_os = "freebsd", target_arch = "wasm32")) { 48 * 4 } else { 40 * 4 });
        assert_eq!(std::mem::size_of::<Shadow>(), if cfg!(any(target_os = "linux", target_os = "freebsd", target_arch = "wasm32")) { 36 * 4 } else { 28 * 4 });
        assert_eq!(std::mem::size_of::<PathRasterizationVertex>(), if cfg!(any(target_os = "linux", target_os = "freebsd", target_arch = "wasm32")) { 38 * 4 } else { 26 * 4 });
        assert_eq!(std::mem::size_of::<PathSprite>(), 4 * 4);
        assert_eq!(std::mem::size_of::<Underline>(), if cfg!(any(target_os = "linux", target_os = "freebsd", target_arch = "wasm32")) { 24 * 4 } else { 16 * 4 });
        assert_eq!(std::mem::size_of::<MonochromeSprite>(), if cfg!(any(target_os = "linux", target_os = "freebsd", target_arch = "wasm32")) { 36 * 4 } else { 28 * 4 });
        assert_eq!(std::mem::size_of::<SubpixelSprite>(), if cfg!(any(target_os = "linux", target_os = "freebsd", target_arch = "wasm32")) { 36 * 4 } else { 28 * 4 });
        assert_eq!(std::mem::size_of::<PolychromeSprite>(), if cfg!(any(target_os = "linux", target_os = "freebsd", target_arch = "wasm32")) { 42 * 4 } else { 34 * 4 });
        assert_eq!(std::mem::offset_of!(PolychromeSprite, transformation), if cfg!(any(target_os = "linux", target_os = "freebsd", target_arch = "wasm32")) { 128 } else { 96 });
        assert_eq!(std::mem::offset_of!(PolychromeSprite, transformed_bounds), if cfg!(any(target_os = "linux", target_os = "freebsd", target_arch = "wasm32")) { 152 } else { 120 });
    
}
