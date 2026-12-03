//! Resolved custom theme state shared by retained native renderers.
use std::cell::RefCell;
use gpui_kit::{App, Global};
use gpui_kit::component::ActiveTheme;
use monitter_lib::custom_themes::ThemeDocument;
use serde_json::Value;

#[derive(Default)]
struct State { document: Option<Value>, revision: String, dark: bool, generation: u64 }
thread_local! { static STATE: RefCell<State> = RefCell::new(State::default()); }

/// Changes whenever an installed theme or its active variant changes.
#[derive(Clone, Copy)]
pub struct Selection(pub u64);
impl Global for Selection {}

/// Install the authoritative document, and wake retained views on changes.
pub fn install(document: Option<&ThemeDocument>, revision: &str, cx: &mut App) -> bool {
    let document = document.and_then(|value| serde_json::to_value(value).ok());
    let generation = STATE.with(|state| {
        let mut state = state.borrow_mut();
        if state.document == document && state.revision == revision { return None; }
        state.document = document;
        state.revision = revision.to_owned();
        state.generation = state.generation.wrapping_add(1);
        Some(state.generation)
    });
    if let Some(generation) = generation {
        cx.set_global(Selection(generation));
        cx.refresh_windows();
        true
    } else { false }
}

pub fn set_dark(dark: bool, cx: &mut App) {
    let generation = STATE.with(|state| {
        let mut state = state.borrow_mut();
        if state.dark == dark { return None; }
        state.dark = dark;
        if state.document.is_none() { return None; }
        state.generation = state.generation.wrapping_add(1);
        Some(state.generation)
    });
    if let Some(generation) = generation { cx.set_global(Selection(generation)); }
}

pub fn active() -> bool { STATE.with(|state| state.borrow().document.is_some()) }
pub fn dark() -> bool { STATE.with(|state| state.borrow().dark) }

fn lookup(dark: bool, section: &str, field: &str, index: Option<usize>) -> Option<Value> {
    STATE.with(|state| {
        let state = state.borrow();
        let value = &state.document.as_ref()?[if dark { "dark" } else { "light" }][section][field];
        Some(match index { Some(index) => value.get(index)?, None => value }.clone())
    })
}
pub fn color(dark: bool, section: &str, field: &str, index: Option<usize>) -> Option<u32> {
    let value = lookup(dark, section, field, index)?;
    let hex = value.as_str()?.strip_prefix('#')?;
    if hex.len() != 6 { return None; }
    u32::from_str_radix(hex, 16).ok()
}
pub fn number(dark: bool, section: &str, field: &str) -> Option<f32> {
    lookup(dark, section, field, None)?.as_f64().map(|x| x as f32)
}
pub fn ui(dark: bool, field: &str) -> Option<u32> { color(dark, "ui", field, None) }
pub fn control_radius(dark: bool) -> f32 {
    crate::control_radius::get().map(f32::from)
        .or_else(|| number(dark, "style", "controlRadius"))
        .unwrap_or(crate::design::radius::CONTROL)
}

/// Apply the shared control radii after selecting a variant.
pub fn apply_radii(theme: &mut gpui_kit::component::Theme, dark: bool, scale: u16) {
    theme.control_radius_override = crate::control_radius::get()
        .map(|radius| crate::design::ui_px(f32::from(radius), scale));
    theme.radius = crate::design::ui_px(control_radius(dark), scale);
    theme.radius_lg = crate::design::ui_px(number(dark, "style", "cardRadius").unwrap_or(crate::design::radius::CARD), scale);
}
pub fn palette(dark: bool) -> Option<crate::design::Palette> {
    let c = |name| ui(dark, name);
    let panel = c("panel")?;
    Some(crate::design::Palette { dark, paper: c("paper")?, sidebar: c("sidebar")?, panel,
        card: panel, ink: c("ink")?, muted: c("muted")?, line: c("line")?,
        soft: c("soft")?, code: c("code")?, accent: c("accent")? })
}

pub fn widget_colors(dark: bool) -> Option<crate::omarchy_theme::ThemeColors> {
    let p = palette(dark)?;
    let c = |name| ui(dark, name);
    let mut ansi = [0; 16];
    for (i, value) in ansi.iter_mut().enumerate() { *value = color(dark, "terminal", "ansi", Some(i))?; }
    Some(crate::omarchy_theme::ThemeColors {
        dark, background: p.paper, dark_background: p.sidebar, darker_background: p.code,
        lighter_background: p.panel, foreground: p.ink, muted: p.muted,
        selection: c("selection")?, accent: p.accent, focus: p.accent,
        red: c("error")?, yellow: c("warning")?, green: c("success")?, blue: c("info")?,
        cyan: c("cyan")?, magenta: c("magenta")?, ansi,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[gpui::test]
    fn complete_theme_routes_native_colors_and_restores_after_disable(cx: &mut gpui::TestAppContext) {
        use gpui_kit::{AppContext as _, rgb, WindowAppearance};
        use gpui_kit::component::{ActiveTheme, Theme, ThemeMode};

        cx.update(|cx| {
            gpui_kit::component::theme::init(cx);
            install(None, "baseline", cx);
            set_dark(false, cx);
            let prior_opacity = crate::design::border_opacity();
            crate::design::set_surface(&serde_json::json!({}));
            crate::design::set_border_opacity(50);
            Theme::change(ThemeMode::Light, None, cx);
            let baseline_background = cx.theme().colors.background;
            let baseline_terminal = crate::terminal::capture_theme_colors();

            let mut document = ThemeDocument::default();
            document.light.ui.paper = "#102030".into();
            document.light.ui.line = "#90a0b0".into();
            document.light.ui.success = "#123456".into();
            document.light.syntax.keyword = "#aabbcc".into();
            document.light.terminal.foreground = "#414243".into();
            document.light.terminal.ansi[1] = "#515253".into();
            document.light.style.control_radius = 17.;
            document.dark.ui.paper = "#211d19".into();
            document.dark.ui.success = "#778899".into();
            document.dark.syntax.keyword = "#fedcba".into();
            document.dark.terminal.foreground = "#646566".into();
            document.dark.terminal.ansi[1] = "#747576".into();
            document.dark.style.control_radius = 9.;
            assert!(document.validate().is_ok());
            assert!(install(Some(&document), "one", cx));

            let check = |dark: bool, cx: &mut gpui::App| {
                set_dark(dark, cx);
                let appearance = if dark { WindowAppearance::Dark } else { WindowAppearance::Light };
                let settings = serde_json::json!({"theme": if dark {"dark"} else {"light"}});
                let palette = crate::design::palette(&settings, appearance);
                let colors = widget_colors(dark).unwrap();
                Theme::change(if dark {ThemeMode::Dark} else {ThemeMode::Light}, None, cx);
                Theme::update(cx, |theme| {
                    crate::omarchy_widgets::apply_custom(theme, colors, palette);
                    apply_radii(theme, dark, 100);
                });
                let theme = cx.theme();
                let (paper, success, keyword, terminal_fg, ansi, radius) = if dark {
                    (0x211d19, 0x778899, 0xfedcba, "#646566", "#747576", 9.)
                } else {
                    (0x102030, 0x123456, 0xaabbcc, "#414243", "#515253", 17.)
                };
                assert_eq!(theme.colors.background, rgb(paper).into());
                assert_eq!(theme.colors.green, rgb(success).into());
                assert_eq!(theme.highlight_theme.style.syntax.style("keyword").unwrap().color, Some(rgb(keyword).into()));
                assert_eq!(theme.radius, crate::design::ui_px(radius, 100));
                let terminal = crate::terminal::capture_theme_colors();
                assert_eq!(terminal.foreground, terminal_fg);
                assert_eq!(terminal.ansi[1], ansi);
                if !dark {
                    // Fallback palette consumers and widget borders receive
                    // exactly one application of the configured opacity.
                    assert_eq!(palette.line, 0x506070);
                    assert_eq!(theme.colors.border, rgb(0x506070).into());
                }
            };
            check(false, cx);
            check(true, cx);

            assert!(install(None, "two", cx));
            set_dark(false, cx);
            Theme::change(ThemeMode::Light, None, cx);
            Theme::update(cx, |theme| apply_radii(theme, false, 100));
            assert!(!active());
            assert_eq!(cx.theme().colors.background, baseline_background);
            assert_eq!(crate::terminal::capture_theme_colors(), baseline_terminal);
            assert_ne!(cx.theme().highlight_theme.style.syntax.style("keyword").and_then(|style| style.color), Some(rgb(0xfedcba).into()));
            assert_eq!(cx.theme().radius, crate::design::ui_px(crate::design::radius::CONTROL, 100));
            crate::design::set_border_opacity(prior_opacity);
        });
    }

    #[test]
    fn exact_variant_colors_and_activity_are_not_derived_from_the_preset() {
        STATE.with(|s| s.borrow_mut().document = Some(serde_json::json!({
            "light": {"ui": {"paper":"#010203", "sidebar":"#111213", "panel":"#212223",
                "ink":"#313233", "muted":"#414243", "line":"#515253", "soft":"#616263",
                "code":"#717273", "accent":"#818283", "selection":"#919293", "success":"#a1a2a3"},
                "activity": {"fill":["#020304", "#030405", "#040506", "#050607"]}},
            "dark": {"ui": {"paper":"#abcdef"}}
        })));
        let p = palette(false).unwrap();
        assert_eq!((p.paper, p.panel, p.card, p.accent), (0x010203, 0x212223, 0x212223, 0x818283));
        assert_eq!(p.fill(1), 0x030405);
        assert_eq!(p.ok(), 0xa1a2a3);
        assert_eq!(ui(true, "paper"), Some(0xabcdef));
        STATE.with(|s| s.borrow_mut().document = None);
    }
}

/// Capture the resolved appearance as an editable complete variant. Built-in
/// syntax categories use the standard defaults where GPUI has no stable public
/// category-level export; an already-custom variant is copied exactly.
pub fn capture_variant(p: crate::design::Palette, cx: &App) -> monitter_lib::custom_themes::ThemeVariant {
    if let Some(variant) = STATE.with(|state| {
        let state = state.borrow();
        let variant = state.document.as_ref()?.get(if p.dark { "dark" } else { "light" })?;
        serde_json::from_value(variant.clone()).ok()
    }) { return variant; }
    let document = monitter_lib::custom_themes::ThemeDocument::default();
    let mut variant = if p.dark { document.dark } else { document.light };
    let hex = |value| format!("#{value:06x}");
    variant.ui.paper = hex(p.paper); variant.ui.sidebar = hex(p.sidebar); variant.ui.panel = hex(p.panel);
    variant.ui.ink = hex(p.ink); variant.ui.muted = hex(p.muted); variant.ui.line = hex(p.line);
    variant.ui.soft = hex(p.soft); variant.ui.code = hex(p.code); variant.ui.accent = hex(p.accent);
    // Match the existing translucent highlight as composited over paper.
    let selection = crate::design::text_selection_color(p);
    let rgba: u32 = selection.into();
    variant.ui.selection = hex(crate::design::mix_rgb(p.paper, rgba >> 8, selection.a));
    variant.ui.success = hex(p.ok()); variant.ui.warning = hex(p.warn()); variant.ui.error = hex(p.err());
    variant.activity.fill = std::array::from_fn(|i| hex(p.fill(i)));
    variant.activity.text = std::array::from_fn(|i| hex(p.text(i)));
    variant.activity.hairline = std::array::from_fn(|i| hex(p.hairline(i)));
    variant.activity.tint = hex(p.tint()); variant.activity.glow = hex(p.glow());
    if p.dark == dark() {
        let theme = cx.theme();
        let rgb_hex = |color: gpui_kit::Hsla| -> String {
            let rgba: gpui_kit::Rgba = color.into();
            let packed: u32 = rgba.into();
            hex(packed >> 8)
        };
        variant.ui.info = rgb_hex(theme.colors.blue);
        variant.ui.cyan = rgb_hex(theme.colors.cyan);
        variant.ui.magenta = rgb_hex(theme.colors.magenta);
        let syntax = &theme.highlight_theme.style.syntax;
        let syntax_color = |name: &str| syntax.style(name).and_then(|style| style.color).map(rgb_hex);
        if let Some(value) = syntax_color("keyword") { variant.syntax.keyword = value; }
        if let Some(value) = syntax_color("string") { variant.syntax.string = value; }
        if let Some(value) = syntax_color("type") { variant.syntax.type_color = value; }
        if let Some(value) = syntax_color("function") { variant.syntax.function = value; }
        if let Some(value) = syntax_color("number") { variant.syntax.number = value; }
        if let Some(value) = syntax_color("comment") { variant.syntax.comment = value; }
        if let Some(value) = syntax_color("variable.special") { variant.syntax.special = value; }
        if let Some(value) = syntax_color("primary") { variant.syntax.text = value; }
    }
    variant.terminal = crate::terminal::capture_theme_colors();
    variant.style.control_radius = crate::design::radius::CONTROL;
    variant.style.card_radius = crate::design::radius::CARD;
    variant
}
