//! Render the real WGPU pipelines and read their RGBA output back from the GPU.
use gpui_kit::{
    AtlasKey, Bounds, ContentMask, DevicePixels, FontId, GlyphId, MonochromeSprite,
    PlatformHeadlessRenderer as _, Quad, RenderGlyphParams, Scene, point, px, size,
};
use gpui_wgpu::WgpuHeadlessRenderer;
use std::borrow::Cow;

#[gpui_kit::test]
fn alpha_fade_gpu_composes_with_rounded_overflow(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{Context, IntoElement, ParentElement as _, Render, Styled as _, Window};
    struct Fixture;
    impl Render for Fixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            gpui_kit::div()
                .size(px(64.))
                .rounded(px(16.))
                .overflow_hidden()
                .child(crate::transcript_edge_fade::TranscriptEdgeFade::new(
                    gpui_kit::div().size(px(64.)).bg(gpui_kit::red()),
                    px(16.),
                    px(16.),
                ))
        }
    }
    let (_, visual) = cx.add_window_view(|_, _| Fixture);
    visual.simulate_resize(size(px(64.), px(64.)));
    visual.run_until_parked();
    let mut renderer = WgpuHeadlessRenderer::new_transparent().unwrap();
    visual.update(|window, cx| {
        window.draw(cx).clear(cx);
        let scale = window.scale_factor();
        let side = (64. * scale) as i32;
        let pixels = renderer
            .render_scene_to_image(
                window.painted_scene(),
                size(DevicePixels(side), DevicePixels(side)),
            )
            .unwrap();
        let alpha = |x: f32, y: f32| pixels.get_pixel((x * scale) as u32, (y * scale) as u32).0[3];
        assert!(alpha(1., 1.) < 5, "rounded corner must remain clipped");
        assert!(alpha(32., 0.) < 20, "top edge must fade");
        assert!(alpha(32., 32.) > 240, "middle must remain opaque");
        assert!(
            (90..180).contains(&alpha(8., 8.)),
            "interior ramp must not be applied twice"
        );
    });
}

#[gpui_kit::test]
fn alpha_fade_gpu_retained_list_stays_anchored_across_scroll_frames(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{
        Context, IntoElement, ListAlignment, ListOffset, ListState, Render, Styled as _, Window,
    };
    struct ListFixture(ListState);
    impl Render for ListFixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            crate::transcript_edge_fade::TranscriptEdgeFade::for_list(
                gpui_kit::list(self.0.clone(), |_, _, _| {
                    gpui_kit::div()
                        .h(px(24.))
                        .w_full()
                        .bg(gpui_kit::red())
                        .into_any_element()
                })
                .w(px(64.))
                .h(px(64.))
                .bg(gpui_kit::red()),
                self.0.clone(),
                px(16.),
            )
        }
    }
    let list = ListState::new(100, ListAlignment::Top, px(100.)).measure_all();
    let state = list.clone();
    let (fixture, visual) = cx.add_window_view(move |_, _| ListFixture(state));
    visual.simulate_resize(size(px(64.), px(64.)));
    visual.run_until_parked();
    let mut renderer = WgpuHeadlessRenderer::new_transparent().unwrap();
    for row in [5, 6, 20, 0] {
        list.scroll_to(ListOffset {
            item_ix: row,
            offset_in_item: px(0.),
        });
        visual.update(|_, cx| fixture.update(cx, |_, cx| cx.notify()));
        visual.run_until_parked();
        visual.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(
                window.painted_scene().layers.frames.is_empty(),
                "viewport fades must bypass baked scroll tiles"
            );
            let side = (64. * window.scale_factor()) as u32;
            let pixels = renderer
                .render_scene_to_image(
                    window.painted_scene(),
                    size(DevicePixels(side as i32), DevicePixels(side as i32)),
                )
                .unwrap();
            let top = pixels.get_pixel(side / 2, 0).0[3];
            let middle = pixels.get_pixel(side / 2, side / 2).0[3];
            let bottom = pixels.get_pixel(side / 2, side - 1).0[3];
            assert!(middle > 240, "row {row} middle alpha {middle}");
            assert!(bottom < 20, "row {row} bottom alpha {bottom}");
            if row == 0 {
                assert!(top > 240, "top must stay opaque at the start: {top}");
            } else {
                assert!(top < 20, "row {row} top alpha {top}");
            }
        });
    }
}

#[test]
fn alpha_fade_shader_variants_and_public_record_layouts_validate() {
    let base =
        include_str!("../vendor/gpui-fast/crates/gpui_wgpu/src/fast/alpha_fade/shaders.wgsl");
    let storage = include_str!("../vendor/gpui-fast/crates/gpui_wgpu/src/shaders_storage.wgsl");
    let webgl =
        include_str!("../vendor/gpui-fast/crates/gpui_wgpu/src/fast/alpha_fade/shaders_webgl.wgsl");
    let subpixel = include_str!(
        "../vendor/gpui-fast/crates/gpui_wgpu/src/fast/alpha_fade/shaders_subpixel.wgsl"
    );
    for (name, source) in [
        ("storage", format!("{base}\n{storage}")),
        ("webgl", format!("{base}\n{webgl}")),
        (
            "subpixel",
            format!("enable dual_source_blending;\n{base}\n{storage}\n{subpixel}"),
        ),
    ] {
        let module = naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        for (ty, expected) in [
            (
                "ContentMask",
                std::mem::size_of::<ContentMask<gpui_kit::ScaledPixels>>(),
            ),
            ("Quad", std::mem::size_of::<Quad>()),
            ("MonochromeSprite", std::mem::size_of::<MonochromeSprite>()),
            (
                "PolychromeSprite",
                std::mem::size_of::<gpui_kit::PolychromeSprite>(),
            ),
            ("Shadow", std::mem::size_of::<gpui_kit::Shadow>()),
            ("Underline", std::mem::size_of::<gpui_kit::Underline>()),
        ] {
            let (_, value) = module
                .types
                .iter()
                .find(|(_, value)| value.name.as_deref() == Some(ty))
                .unwrap();
            let naga::TypeInner::Struct { span, .. } = value.inner else {
                panic!("not a struct: {ty}")
            };
            assert_eq!(span as usize, expected, "{name} {ty} GPU/Rust ABI mismatch");
        }
    }
}

#[test]
fn alpha_fade_gpu_paths_images_and_underlines_have_real_alpha() {
    use gpui_kit::{ImageId, Path, PolychromeSprite, RenderImageParams, ScaledPixels, Underline};
    for kind in ["path", "image", "underline"] {
        let mut renderer = WgpuHeadlessRenderer::new_transparent().unwrap();
        let mut scene = Scene::default();
        match kind {
            "path" => {
                let mut path = Path::new(point(px(0.), px(0.)));
                for (x, y) in [(64., 0.), (64., 64.), (0., 64.), (0., 0.)] {
                    path.line_to(point(px(x), px(y)));
                }
                path.color = gpui_kit::red().into();
                path.content_mask = ContentMask::vertical_fade_edges(
                    Bounds::new(point(px(0.), px(0.)), size(px(64.), px(64.))),
                    px(16.),
                    px(16.),
                );
                scene.insert_primitive(path.scale(1.));
            }
            "image" => {
                let tile = renderer
                    .sprite_atlas()
                    .get_or_insert_with(
                        AtlasKey::Image(RenderImageParams {
                            image_id: ImageId(9999),
                            frame_index: 0,
                        }),
                        &mut || {
                            Ok(Some((
                                size(DevicePixels(8), DevicePixels(8)),
                                Cow::Owned([255, 0, 0, 255].repeat(64)),
                            )))
                        },
                    )
                    .unwrap()
                    .unwrap();
                scene.insert_primitive(PolychromeSprite {
                    order: 0,
                    pad: 0,
                    grayscale: false.into(),
                    opacity: 1.,
                    bounds: mask().bounds,
                    content_mask: mask(),
                    corner_radii: Default::default(),
                    tile,
                    transformation: Default::default(),
                    transformed_bounds: mask().bounds,
                });
            }
            _ => scene.insert_primitive(Underline {
                order: 0,
                pad: 0,
                bounds: mask().bounds,
                content_mask: mask(),
                color: gpui_kit::red(),
                thickness: ScaledPixels(64.),
                wavy: false.into(),
            }),
        }
        scene.finish();
        let pixels = renderer
            .render_scene_to_image(&scene, size(DevicePixels(64), DevicePixels(64)))
            .unwrap();
        let top = pixels.get_pixel(32, 0).0[3];
        let center = pixels.get_pixel(32, 32).0[3];
        let bottom = pixels.get_pixel(32, 63).0[3];
        assert!(
            top < 20 && bottom < 20 && center > 240,
            "{kind} alpha: {top}, {center}, {bottom}"
        );
    }
}

fn mask() -> ContentMask<gpui_kit::ScaledPixels> {
    ContentMask::vertical_fade_edges(
        Bounds::new(point(px(0.), px(0.)), size(px(64.), px(64.))),
        px(16.),
        px(16.),
    )
    .scale(1.)
}

fn quad(mask: ContentMask<gpui_kit::ScaledPixels>, color: gpui_kit::Hsla) -> Quad {
    Quad {
        bounds: mask.bounds,
        content_mask: mask,
        background: color.into(),
        ..Default::default()
    }
}

#[test]
fn alpha_fade_gpu_quad_is_transparent_at_both_edges_and_opaque_in_middle() {
    let mut renderer = WgpuHeadlessRenderer::new_transparent().expect("GPU available");
    let mut scene = Scene::default();
    scene.insert_primitive(quad(mask(), gpui_kit::red()));
    scene.finish();
    let pixels = renderer
        .render_scene_to_image(&scene, size(DevicePixels(64), DevicePixels(64)))
        .unwrap();
    let a = |y| pixels.get_pixel(32, y).0[3];
    assert!(
        a(0) < 20 && a(63) < 20,
        "edges must fade actual alpha: {}, {}",
        a(0),
        a(63)
    );
    assert!(a(8) > a(0) && a(8) < a(16));
    assert!(a(32) > 250);
}

#[test]
fn alpha_fade_gpu_nested_clip_keeps_the_viewport_ramp_anchored() {
    let mut renderer = WgpuHeadlessRenderer::new_transparent().unwrap();
    let clip = ContentMask::new(Bounds::new(point(px(0.), px(8.)), size(px(64.), px(48.))));
    let masked = clip.intersect(&ContentMask::vertical_fade_edges(
        Bounds::new(point(px(0.), px(0.)), size(px(64.), px(64.))),
        px(16.),
        px(16.),
    ));
    let mut scene = Scene::default();
    scene.insert_primitive(quad(masked.scale(1.), gpui_kit::red()));
    scene.finish();
    let pixels = renderer
        .render_scene_to_image(&scene, size(DevicePixels(64), DevicePixels(64)))
        .unwrap();
    assert_eq!(pixels.get_pixel(32, 7).0[3], 0);
    let edge = pixels.get_pixel(32, 8).0[3];
    assert!(
        (110..160).contains(&edge),
        "nested clip moved the fade anchor: {edge}"
    );
    assert_eq!(pixels.get_pixel(32, 56).0[3], 0);
}

#[test]
fn alpha_fade_gpu_glyph_blends_over_backdrop_without_a_colored_overlay() {
    let mut renderer = WgpuHeadlessRenderer::new_transparent().unwrap();
    let atlas = renderer.sprite_atlas();
    let tile = atlas
        .get_or_insert_with(
            AtlasKey::Glyph(RenderGlyphParams {
                font_id: FontId(9999),
                glyph_id: GlyphId(1),
                font_size: px(12.),
                subpixel_variant: point(0, 0),
                scale_factor: 1.,
                is_emoji: false,
                subpixel_rendering: false,
                dilation: 0,
            }),
            &mut || {
                Ok(Some((
                    size(DevicePixels(8), DevicePixels(8)),
                    Cow::Owned(vec![255; 64]),
                )))
            },
        )
        .unwrap()
        .unwrap();
    let mut scene = Scene::default();
    scene.insert_primitive(quad(ContentMask::new(mask().bounds), gpui_kit::blue()));
    scene.insert_primitive(MonochromeSprite {
        order: 0,
        pad: 0,
        bounds: mask().bounds,
        content_mask: mask(),
        color: gpui_kit::red(),
        tile,
        transformation: Default::default(),
    });
    scene.finish();
    let pixels = renderer
        .render_scene_to_image(&scene, size(DevicePixels(64), DevicePixels(64)))
        .unwrap();
    let edge = pixels.get_pixel(32, 0).0;
    let center = pixels.get_pixel(32, 32).0;
    assert!(
        edge[2] > 200 && edge[0] < 100,
        "fade must expose the blue backdrop: {edge:?}"
    );
    assert!(
        center[0] > 240 && center[2] < 20,
        "glyph interior should remain red: {center:?}"
    );
}
