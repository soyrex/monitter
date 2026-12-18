//! Presentation shared by the Preferences dialog and its embedded editors.
//! All colours follow the selected theme; these helpers never save settings.
use crate::design::{self, Palette, ui_scaled_px as px};
use gpui_kit::{
    component::input::{Input, InputState, Textarea, TextareaState},
    prelude::*,
    *,
};

use gpui_kit::component::{
    Selectable as _,
    button::{Button, ButtonVariants},
    switch::Switch,
};

pub(crate) const FIELD_HEIGHT: f32 = 36.;
pub(crate) const FIELD_GAP: f32 = 18.;
#[cfg(test)]
pub(crate) const CONTROL_RADIUS: f32 = design::radius::CONTROL;
pub(crate) const CARD_RADIUS: f32 = 12.;

/// Keep named custom themes authoritative while using the board geometry by default.
pub(crate) fn control_radius(palette: Palette) -> Pixels {
    px(crate::custom_theme_render::control_radius(palette.dark))
}
pub(crate) fn card_radius(palette: Palette) -> Pixels {
    design::radius_override().unwrap_or_else(|| {
        px(
            crate::custom_theme_render::number(palette.dark, "style", "cardRadius")
                .unwrap_or(CARD_RADIUS),
        )
    })
}

/// The design's point sizes track the user's interface typography preference.
pub(crate) fn font(size: f32) -> Pixels {
    super::settings_text_size(size / 14.)
}

pub(crate) fn body() -> Pixels {
    font(14.)
}
pub(crate) fn caption() -> Pixels {
    font(12.)
}

pub(crate) fn selection(palette: Palette) -> Rgba {
    design::surface_color(design::mix_rgb(
        palette.paper,
        palette.accent,
        if palette.dark { 0.21 } else { 0.14 },
    ))
}

pub(crate) fn switch(id: impl Into<ElementId>) -> Switch {
    Switch::new(id)
        .flex_shrink_0()
        .min_h(px(24.))
        .flex()
        .items_center()
}

pub(crate) fn segment_track(palette: Palette) -> Div {
    div()
        .min_w_0()
        .max_w_full()
        .flex()
        .flex_wrap()
        .gap(px(3.))
        .p(px(3.))
        .rounded(control_radius(palette) + px(3.))
        .bg(design::surface_color(palette.fill(1)))
}

pub(crate) fn segments(label: &'static str, palette: Palette) -> Stateful<Div> {
    segment_track(palette)
        .id(SharedString::from(format!("preferences-options-{label}")))
        .role(Role::RadioGroup)
        .aria_label(label)
}

/// The well stays the same size when the selection changes. The active option
/// has both a contrasting surface and a stronger weight, independent of hue.
pub(crate) fn segment(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    palette: Palette,
) -> Button {
    let label = label.into();
    button(id)
        .ghost()
        .compact()
        .role(Role::RadioButton)
        .accessibility_label(label.clone())
        .selected(selected)
        .toggled(selected)
        .flex_grow_1()
        .flex_shrink_0()
        .min_h(control_height(30., 13.))
        .px(px(10.))
        .py(px(4.))
        .rounded(control_radius(palette))
        .border_1()
        .border_color(if selected {
            rgb(palette.glow())
        } else {
            rgba(0)
        })
        .bg(if selected && palette.dark {
            selection(palette)
        } else if selected {
            design::surface_color(palette.panel)
        } else {
            rgba(0)
        })
        .child(
            div()
                .min_w_0()
                .max_w_full()
                .whitespace_normal()
                .text_color(rgb(if selected {
                    palette.ink
                } else {
                    secondary(palette)
                }))
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_size(font(13.))
                .child(label),
        )
}

pub(crate) fn secondary(palette: Palette) -> u32 {
    design::mix_rgb(palette.muted, palette.ink, 0.22)
}

/// Decide from the editor's measured content, including the configured type size.
/// Both editors use the same breakpoint rather than the surrounding window size.
pub(crate) fn master_detail_compact(width_design: f32) -> bool {
    let type_ratio = (font(13.) / px(13.)).max(1.);
    width_design < 680. * type_ratio
}

/// One third of the usable row; the other two thirds belong to the editor.
pub(crate) fn master_detail_index_width(width_design: f32) -> Pixels {
    px((width_design - 16.).max(0.) / 3.)
}

/// Fit the configured text while retaining the board's minimum control geometry.
/// Native controls use a 1.25 line height; standard fields use 8px vertical
/// padding per side, while compact controls use 4px per side. Include the
/// native one-pixel border on each edge so large text never loses its baseline.
pub(crate) fn control_height(minimum: f32, text_point_size: f32) -> Pixels {
    let vertical_padding = if minimum >= FIELD_HEIGHT { 16. } else { 8. };
    px(minimum).max(font(text_point_size) * 1.25 + px(vertical_padding) + gpui_kit::px(2.))
}

/// A preferences action follows the configured interface text size.
pub(crate) fn button(id: impl Into<ElementId>) -> gpui_kit::component::button::Button {
    gpui_kit::component::button::Button::new(id)
        .secondary()
        .h_auto()
        .min_h(control_height(32., 13.))
        .max_w_full()
        .text_size(font(13.))
}

pub(crate) fn stack() -> Div {
    div().w_full().min_w_0().flex().flex_col().gap(px(16.))
}

/// Two independent stacks share one page scroll. Flex wrapping uses the actual
/// space after the sidebar and padding, without rebuilding controls on resize.
pub(crate) fn columns(first: impl IntoElement, second: impl IntoElement) -> Div {
    let basis = px(360.).max(body() * 26.);
    let column = || div().min_w_0().flex_1().flex_basis(basis);
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_start()
        .gap(px(16.))
        .child(column().child(first))
        .child(column().child(second))
}

pub(crate) fn hint(text: impl Into<SharedString>, palette: Palette) -> Div {
    div()
        .min_w_0()
        .whitespace_normal()
        .text_size(caption())
        .line_height(relative(1.45))
        .text_color(rgb(secondary(palette)))
        .child(text.into())
}

pub(crate) fn label(text: impl Into<SharedString>, palette: Palette) -> Div {
    div()
        .min_w_0()
        .text_size(font(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(palette.ink))
        .child(text.into())
}

pub(crate) fn card(title: &str, description: &str, palette: Palette) -> Div {
    let selector = format!("settings-card-{title}");
    div()
        .debug_selector(move || selector)
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(14.))
        .p(px(18.))
        .text_size(body())
        .rounded(card_radius(palette))
        .border_1()
        .border_color(rgb(palette.hairline(0)))
        .bg(design::surface_color(palette.panel))
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_size(font(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(palette.ink))
                        .child(title.to_owned()),
                )
                .when(!description.is_empty(), |header| {
                    header.child(hint(description.to_owned(), palette))
                }),
        )
}

pub(crate) fn divider(palette: Palette) -> Div {
    div()
        .w_full()
        .h(px(1.))
        .flex_shrink_0()
        .bg(rgb(palette.hairline(0)))
}

/// Short values live to the right of their title; callers append the control.
pub(crate) fn row(title: &str, detail: &str, palette: Palette) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .py(px(3.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex_basis(px(144.))
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .text_size(body())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(palette.ink))
                        .child(title.to_owned()),
                )
                .when(!detail.is_empty(), |copy| {
                    copy.child(hint(detail.to_owned(), palette))
                }),
        )
}

/// Full-width or multiline fields use a label above and one message below.
pub(crate) fn field(title: &str, detail: &str, control: impl IntoElement, palette: Palette) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(label(title.to_owned(), palette))
        .child(div().w_full().min_w_0().text_size(font(13.)).child(control))
        .when(!detail.is_empty(), |field| {
            field.child(hint(detail.to_owned(), palette))
        })
}

pub(crate) fn input(state: &Entity<InputState>, palette: Palette) -> Input {
    let mut input = Input::new(state)
        .w_full()
        .text_size(font(13.))
        .line_height(relative(1.25))
        .px(px(12.))
        .py(px(8.))
        .rounded(control_radius(palette))
        .bg(design::surface_color(palette.fill(1)))
        .border_color(rgb(palette.hairline(1)));
    // Input::h is a multiline-only API. Set the Styled refinement so native
    // single-line controls receive the same 36px field geometry.
    input.style().size.height = Some(control_height(FIELD_HEIGHT, 13.).into());
    input
}

pub(crate) fn textarea(state: &Entity<TextareaState>, palette: Palette) -> Textarea {
    Textarea::new(state)
        .w_full()
        .text_size(font(13.))
        .line_height(relative(1.5))
        .rounded(control_radius(palette))
        .bg(design::surface_color(palette.fill(1)))
        .border_color(rgb(palette.hairline(1)))
}

pub(crate) fn error(message: impl Into<SharedString>, palette: Palette) -> Div {
    div()
        .w_full()
        .min_w_0()
        .whitespace_normal()
        .text_size(caption())
        .text_color(rgb(palette.err()))
        .child(message.into())
}

#[cfg(all(test, feature = "visual-export"))]
#[path = "settings_design_tests.rs"]
mod tests;
