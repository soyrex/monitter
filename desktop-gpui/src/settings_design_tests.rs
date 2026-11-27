use super::*;
use ::core::prelude::v1::test;
use gpui_kit::{
    AppContext as _, TestAppContext, VisualTestContext,
    component::button::*,
    component::input::InputState,
    component::{IndexPath, select::{Select, SelectState}},
    size,
};
use serde_json::json;

struct FieldHarness {
    input: Entity<InputState>,
    select: Entity<SelectState<Vec<SharedString>>>,
    theme: &'static str,
}

impl Render for FieldHarness {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = crate::design::palette(&json!({"theme": self.theme}), window.appearance());
        let mut control = input(&self.input, palette);
        assert_eq!(control.style().text.line_height, Some(relative(1.25).into()));
        assert_eq!(
            control.style().corner_radii.top_left,
            Some(gpui_kit::AbsoluteLength::Pixels(px(CONTROL_RADIUS))),
        );
        let mut card = card(
            "Shared field",
            "Card and field copy remain readable in both themes.",
            palette,
        );
        assert_eq!(
            card.style().corner_radii.top_left,
            Some(gpui_kit::AbsoluteLength::Pixels(px(CARD_RADIUS))),
        );
        let mut label = label("Project name", palette);
        assert_eq!(
            label.style().text.font_size,
            Some(gpui_kit::AbsoluteLength::Pixels(font(12.))),
        );
        let mut hint = hint("Used to identify this workspace in the project list.", palette);
        assert_eq!(
            hint.style().text.font_size,
            Some(gpui_kit::AbsoluteLength::Pixels(font(12.))),
        );
        let segment_height = control_height(28., 12.);
        assert!(control.style().size.height.is_some());
        assert!(segment_height >= font(12.) * 1.25 + crate::design::ui_scaled_px(8.));
        let select = Select::new(&self.select)
            .h(control_height(FIELD_HEIGHT, 13.))
            .line_height(relative(1.25))
            .px(px(12.))
            .py(px(8.))
            .rounded(control_radius(palette))
            .bg(crate::design::surface_color(palette.fill(1)))
            .border_color(rgb(palette.hairline(1)))
            .text_size(font(13.))
            .accessibility_label("Sample selection");
        div().size_full().p(px(12.)).bg(rgb(palette.paper)).child(
            stack().child(
                card
                    .child(
                        field(
                            "Project name",
                            "Used to identify this workspace in the project list.",
                            div()
                                .debug_selector(|| "settings-design-input".into())
                                .child(control),
                            palette,
                        )
                        .debug_selector(|| "settings-design-field".into()),
                    )
                    .child(
                        div()
                            .debug_selector(|| "settings-design-segment".into())
                            .child(
                                Button::new("settings-design-segment-button")
                                    .compact()
                                    .h_auto().min_h(segment_height).max_w_full()
                                    .text_size(font(12.))
                                    .child(div().min_w_0().max_w_full().whitespace_normal()
                                        .text_size(font(12.)).child("Standard choice")),
                            ),
                    )
                    .child(
                        div()
                            .debug_selector(|| "settings-design-select".into())
                            .child(select),
                    )
                    .child(div().debug_selector(|| "settings-design-action".into())
                        .child(button("settings-design-action-button").label("Save"))),
            ),
        )
    }
}

fn check_field_layout(visual: &mut VisualTestContext, width: f32, scale: u16) {
    visual.simulate_resize(size(gpui_kit::px(width), gpui_kit::px(560.)));
    visual.update(|window, cx| window.draw(cx).clear(cx));

    let card = visual
        .debug_bounds("settings-card-Shared field")
        .expect("shared card renders");
    let field = visual
        .debug_bounds("settings-design-field")
        .expect("shared field renders");
    let input = visual
        .debug_bounds("settings-design-input")
        .expect("single-line input renders");
    let segment = visual
        .debug_bounds("settings-design-segment")
        .expect("compact segment button renders");
    let select = visual
        .debug_bounds("settings-design-select")
        .expect("closed native select renders its selected value");
    let action = visual.debug_bounds("settings-design-action").expect("action button renders");
    assert!(action.size.height >= font(13.) * 1.25 + crate::design::ui_px(8., scale));
    assert!(action.left() >= card.left() && action.right() <= card.right());
    let input_content_height = font(13.) * 1.25 + crate::design::ui_px(16., scale);
    let segment_content_height = font(12.) * 1.25 + crate::design::ui_px(8., scale);
    let select_content_height = font(13.) * 1.25 + crate::design::ui_px(16., scale) + gpui_kit::px(2.);
    assert!(input.size.height >= crate::design::ui_px(FIELD_HEIGHT, scale));
    assert!(input.size.height >= input_content_height,
        "input clips native text line height or standard vertical padding");
    assert!(segment.size.height >= crate::design::ui_px(28., scale));
    assert!(segment.size.height >= segment_content_height,
        "segment clips native text line height or compact vertical padding");
    assert!(select.size.height >= crate::design::ui_px(FIELD_HEIGHT, scale));
    assert!(select.size.height + gpui_kit::px(1.) >= select_content_height,
        "closed select clips its selected value, native line height, padding, or border");
    assert!(input.size.width > px(0.));
    let outer_padding = crate::design::ui_px(12., scale);
    // Native layout snaps fractional scale tokens to the device pixel grid.
    let snap = gpui_kit::px(1.);
    assert!(card.size.width <= gpui_kit::px(width) - outer_padding * 2. + snap,
        "viewport={width}, scale={scale}, type={:?}, card={card:?}, field={field:?}, input={input:?}", font(13.));
    assert!(card.left() >= gpui_kit::px(0.) && card.right() <= gpui_kit::px(width));
    assert!(card.size.height > field.size.height);
    assert!(card.left() <= field.left() && card.right() >= field.right());
    assert!(card.top() <= field.top() && card.bottom() >= field.bottom());
    assert!(field.left() <= input.left() && field.right() >= input.right());
    assert!(field.top() <= input.top() && field.bottom() >= input.bottom());
    assert!(field.size.height > input.size.height + crate::design::ui_px(12., scale),
        "label, spacing and hint contribute to field height");
    assert!(card.left() >= outer_padding - snap && card.right() <= gpui_kit::px(width) - outer_padding + snap);
    assert!(segment.left() >= card.left() && segment.right() <= card.right());
    assert!(segment.top() >= card.top() && segment.bottom() <= card.bottom());
    assert!(select.left() >= card.left() && select.right() <= card.right());
    assert!(select.top() >= card.top() && select.bottom() <= card.bottom());
}

struct TypographyScaleGuard {
    font_bits: u32,
    interface_scale: u16,
}

impl TypographyScaleGuard {
    fn new() -> Self {
        Self {
            font_bits: super::super::SETTINGS_FONT_BITS.load(std::sync::atomic::Ordering::Relaxed),
            interface_scale: crate::design::interface_scale(),
        }
    }

    fn set(&self, font_size: f32, interface_scale: u16) {
        super::super::SETTINGS_FONT_BITS
            .store(f32::from(crate::design::ui_px(font_size, interface_scale)).to_bits(), std::sync::atomic::Ordering::Relaxed);
        crate::design::set_interface_scale(interface_scale);
    }
}

impl Drop for TypographyScaleGuard {
    fn drop(&mut self) {
        super::super::SETTINGS_FONT_BITS
            .store(self.font_bits, std::sync::atomic::Ordering::Relaxed);
        crate::design::set_interface_scale(self.interface_scale);
    }
}

#[gpui_kit::test]
fn shared_field_and_card_fit_configured_typography_in_light_dark_and_narrow_layouts(
    cx: &mut TestAppContext,
) {
    assert_eq!(FIELD_HEIGHT, 36.);
    assert_eq!(CONTROL_RADIUS, 8.);
    assert_eq!(CARD_RADIUS, 12.);

    cx.update(|cx| gpui_kit::init(cx));
    let mut harness_entity = None;
    let (_, mut visual) = cx.add_window_view(|window, cx| {
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value("Agj 123 — input sample", window, cx);
            input
        });
        let select = cx.new(|cx| {
            SelectState::new(
                vec![SharedString::from("Sample")],
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        });
        let view = cx.new(|_| FieldHarness { input, select, theme: "dark" });
        harness_entity = Some(view.clone());
        gpui_kit::component::Root::new(view, window, cx)
    });

    let harness = harness_entity.expect("field harness exists");
    let globals = TypographyScaleGuard::new();
    for theme in ["dark", "light"] {
        for font_size in [8., 14., 24., 32.] {
            for scale in [80, 100, 125, 200] {
                globals.set(font_size, scale);
                visual.update(|_, cx| {
                    harness.update(cx, |view, cx| {
                        view.theme = theme;
                        cx.notify();
                    });
                });
                for width in [320., 720.] {
                    check_field_layout(&mut visual, width, scale);
                }
            }
        }
    }
}

struct PreferencesHarness {
    desktop: Entity<crate::Desktop>,
}

impl Render for PreferencesHarness {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.desktop
            .update(cx, |desktop, cx| desktop.render_preferences_content(window, cx))
    }
}

#[gpui_kit::test]
fn saved_feedback_tracks_successful_shared_and_matching_private_saves(cx: &mut TestAppContext) {
    cx.update(|cx| gpui_kit::init(cx));
    let mut desktop_entity = None;
    let (_, mut visual) = cx.add_window_view(|window, cx| {
        let desktop = cx.new(|cx| {
            let mut desktop = crate::Desktop::new(window, cx);
            desktop.snapshot = std::rc::Rc::new(json!({
                "settings":{"theme":"dark","userName":"Preview"},
                "agents":[],"projects":[],"tasks":[]
            }));
            desktop.preferences = Some(monitter_lib::experimental_desktop::NativePreferences::default());
            desktop.preferences_open = true;
            desktop
        });
        desktop_entity = Some(desktop.clone());
        let harness = cx.new(|_| PreferencesHarness { desktop });
        gpui_kit::component::Root::new(harness, window, cx)
    });
    let desktop = desktop_entity.expect("desktop fixture exists");
    visual.simulate_resize(size(px(900.), px(700.)));
    visual.update(|window, cx| window.draw(cx).clear(cx));

    visual.update(|_, cx| desktop.update(cx, |desktop, cx| {
        let settings = desktop.window.native_settings.as_mut().unwrap();
        settings.category = "appearance".into();
        settings.pending_shared_save = Some("appearance".into());
        desktop.complete_shared_settings_save(false, cx);
        assert!(desktop.window.native_settings.as_ref().unwrap().saved_feedback.is_none());

        desktop.window.native_settings.as_mut().unwrap().pending_shared_save =
            Some("appearance".into());
        desktop.complete_shared_settings_save(true, cx);
        assert_eq!(
            desktop.window.native_settings.as_ref().unwrap().saved_feedback.as_ref().map(|(category, _)| category.as_str()),
            Some("appearance"),
        );

        let appearance = desktop.preferences.as_ref().unwrap().data.appearance.clone();
        let mut stale_appearance = appearance.clone();
        stale_appearance.dark_palette = "stale-response".into();
        desktop.window.native_settings.as_mut().unwrap().saved_feedback = None;
        desktop.window.native_settings.as_mut().unwrap().pending_private_save =
            Some(("appearance".into(), serde_json::to_value(&appearance).unwrap()));
        desktop.complete_private_settings_save(&stale_appearance, cx);
        assert!(desktop.window.native_settings.as_ref().unwrap().saved_feedback.is_none());
        assert!(desktop.window.native_settings.as_ref().unwrap().pending_private_save.is_some());
        desktop.complete_private_settings_save(&appearance, cx);
        assert_eq!(
            desktop.window.native_settings.as_ref().unwrap().saved_feedback.as_ref().map(|(category, _)| category.as_str()),
            Some("appearance"),
        );
        assert!(desktop.window.native_settings.as_ref().unwrap().pending_private_save.is_none());
    }));
}
