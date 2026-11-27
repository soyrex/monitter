use gpui_kit::{
    Bounds, ContentMask, Corners, DevicePixels, PlatformHeadlessRenderer as _, Quad, ScaledPixels,
    Scene, point, size,
};
use gpui_wgpu::WgpuHeadlessRenderer;

fn bounds(x: f32, y: f32, w: f32, h: f32) -> Bounds<ScaledPixels> {
    Bounds::new(
        point(ScaledPixels(x), ScaledPixels(y)),
        size(ScaledPixels(w), ScaledPixels(h)),
    )
}
fn square(b: Bounds<ScaledPixels>, color: gpui_kit::Hsla) -> Quad {
    Quad {
        bounds: b,
        content_mask: ContentMask {
            bounds: bounds(0., 0., 96., 64.),
            ..Default::default()
        },
        background: color.into(),
        ..Default::default()
    }
}
fn image(blur: f32, variant: bool) -> image::RgbaImage {
    let mut scene = Scene::default();
    for x in 0..24 {
        let color = if (x + i32::from(variant)) % 2 == 0 {
            gpui_kit::white()
        } else {
            gpui_kit::black()
        };
        scene.insert_primitive(square(bounds(x as f32 * 4., 0., 4., 64.), color));
    }
    let mut panel = square(bounds(16., 8., 64., 48.), gpui_kit::white().opacity(0.8));
    panel.background = panel.background.backdrop_blur(blur);
    panel.corner_radii = Corners {
        top_left: ScaledPixels(12.),
        top_right: ScaledPixels(12.),
        bottom_right: ScaledPixels(12.),
        bottom_left: ScaledPixels(12.),
    };
    scene.insert_primitive(panel);
    scene.insert_primitive(square(bounds(45., 25., 6., 6.), gpui_kit::red()));
    scene.finish();
    let mut renderer = WgpuHeadlessRenderer::new().expect("GPU available");
    renderer
        .render_scene_to_image(&scene, size(DevicePixels(96), DevicePixels(64)))
        .unwrap()
}

#[test]
fn backdrop_blur_gpu_filters_backdrop_and_preserves_rounded_edges_and_foreground() {
    let sharp = image(0., false);
    let blurred = image(20., false);
    let sample = |img: &image::RgbaImage, x, y| img.get_pixel(x, y).0;
    assert_eq!(
        sample(&sharp, 4, 20),
        sample(&blurred, 4, 20),
        "outside the panel is unchanged"
    );
    assert_eq!(
        sample(&sharp, 16, 8),
        sample(&blurred, 16, 8),
        "outside rounded corner is unchanged"
    );
    assert_eq!(
        sample(&sharp, 48, 28),
        sample(&blurred, 48, 28),
        "foreground remains sharp"
    );
    let difference = (sample(&sharp, 32, 20)[0] as i32 - sample(&blurred, 32, 20)[0] as i32).abs();
    assert!(
        difference > 8,
        "backdrop is actually filtered: {difference}"
    );
    let scrolled = image(20., true);
    assert_ne!(
        sample(&blurred, 4, 20),
        sample(&scrolled, 4, 20),
        "new underlying frame is rendered"
    );
}

#[test]
fn backdrop_blur_wgsl_is_valid() {
    let source = format!(
        "{}\nfn fast_clip_coverage(_p: vec2<f32>) -> f32 {{ return 1.0; }}",
        include_str!("../vendor/gpui-fast/crates/gpui_wgpu/src/fast/backdrop_blur.wgsl")
    );
    let module = naga::front::wgsl::parse_str(&source)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .unwrap();
}

#[test]
fn backdrop_blur_gpu_updates_when_backdrop_changes_and_target_resizes() {
    let mut renderer = WgpuHeadlessRenderer::new().unwrap();
    let render = |renderer: &mut WgpuHeadlessRenderer, color, radius, width| {
        let mut scene = Scene::default();
        scene.insert_primitive(square(bounds(0., 0., width as f32, 64.), color));
        let mut panel = square(bounds(16., 8., 48., 48.), gpui_kit::white().opacity(0.8));
        panel.background = panel.background.backdrop_blur(radius);
        scene.insert_primitive(panel);
        scene.finish();
        renderer
            .render_scene_to_image(&scene, size(DevicePixels(width), DevicePixels(64)))
            .unwrap()
            .get_pixel(32, 32)
            .0
    };
    let red = render(&mut renderer, gpui_kit::red(), 20., 96);
    let blue = render(&mut renderer, gpui_kit::blue(), 20., 96);
    assert!(
        red[0] > blue[0] && blue[2] > red[2],
        "blur must sample the latest backdrop: {red:?}, {blue:?}"
    );
    let _ = render(&mut renderer, gpui_kit::red(), 0., 96);
    let resized = render(&mut renderer, gpui_kit::blue(), 20., 80);
    assert_eq!(
        resized, blue,
        "cached blur resources must be recreated after resize"
    );
}

#[gpui_kit::test]
fn backdrop_blur_gpu_respects_nested_rounded_overflow(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{
        Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div, px,
    };
    struct Fixture;
    impl Render for Fixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let mut root = div().relative().size(px(64.)).bg(gpui_kit::black());
            for x in (0..64).step_by(8) {
                root = root.child(
                    div()
                        .absolute()
                        .left(px(x as f32))
                        .top(px(0.))
                        .w(px(4.))
                        .h(px(64.))
                        .bg(gpui_kit::white()),
                );
            }
            root.child(
                div()
                    .absolute()
                    .size(px(64.))
                    .rounded(px(16.))
                    .overflow_hidden()
                    .child(
                        div()
                            .size(px(64.))
                            .bg(gpui_kit::Background::from(gpui_kit::white().opacity(0.8))
                                .backdrop_blur(20.)),
                    ),
            )
        }
    }
    let (_, visual) = cx.add_window_view(|_, _| Fixture);
    visual.simulate_resize(size(px(64.), px(64.)));
    visual.run_until_parked();
    let mut renderer = WgpuHeadlessRenderer::new().unwrap();
    visual.update(|window, cx| {
        window.draw(cx).clear(cx);
        let scale = window.scale_factor();
        let side = (64. * scale) as i32;
        let img = renderer
            .render_scene_to_image(
                window.painted_scene(),
                size(DevicePixels(side), DevicePixels(side)),
            )
            .unwrap();
        let at = |x: f32, y: f32| img.get_pixel((x * scale) as u32, (y * scale) as u32).0;
        assert!(
            at(1., 1.)[0] > 245,
            "white stripe outside rounded group must stay white: {:?}",
            at(1., 1.)
        );
        assert!(
            at(32., 32.)[0] < 245,
            "inside group must show filtered stripes: {:?}",
            at(32., 32.)
        );
    });
}
