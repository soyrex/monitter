//! Map the complete Omarchy palette to component tokens.
use gpui_kit::{rgb, rgba};
use gpui_kit::component::Theme;
use crate::omarchy_theme::ThemeColors;

fn mix(a: u32, b: u32, amount: u32) -> u32 {
    let channel = |shift: u32| (((a >> shift) & 255_u32) * (100 - amount) + ((b >> shift) & 255_u32) * amount) / 100;
    channel(16) << 16 | channel(8) << 8 | channel(0)
}

fn luminance(color: u32) -> f64 {
    let channel = |shift: u32| {
        let x = ((color >> shift) & 255_u32) as f64 / 255.;
        if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

fn readable(background: u32) -> u32 {
    let l = luminance(background);
    if (l + 0.05) / 0.05 >= 1.05 / (l + 0.05) { 0x000000 } else { 0xffffff }
}

/// Apply last in Theme::update so component-specific tokens use this palette.
pub fn apply(theme: &mut Theme, c: ThemeColors) {
    let transparent_background = theme.colors.background.a == 0.;
    apply_colors(&mut theme.colors, c);
    apply_surface_alpha(&mut theme.colors, crate::design::surface_color(c.background).a);
    // Omarchy mode deliberately clears the root surface for transparent gaps.
    if transparent_background { theme.colors.background = rgba(0x00000000).into(); }
    // Replace legacy component tokens too; no built-in theme gradients should survive.
    theme.tokens = theme.colors.into();
    apply_highlight(theme, c);
}

/// Apply a custom theme to all component and syntax tokens, retaining its exact
/// text, border and category colors after the shared widget mapping.
pub fn apply_custom(theme: &mut Theme, c: ThemeColors, p: crate::design::Palette) {
    apply(theme, c);
    let dark = c.dark;
    {
        theme.colors.border = rgb(p.line).into();
        theme.colors.muted_foreground = rgb(p.muted).into();
        theme.colors.muted = crate::design::surface_color(p.soft).into();
        theme.colors.tab_foreground = rgb(p.muted).into();
        theme.colors.sidebar_border = rgb(p.line).into();
        theme.colors.table_row_border = rgb(p.line).into();
        theme.tokens = theme.colors.into();
    }
    let style = &mut std::sync::Arc::make_mut(&mut theme.highlight_theme).style;
    style.editor_line_number = Some(theme.colors.muted_foreground);
    style.editor_invisible = Some(theme.colors.muted_foreground);
    macro_rules! syntax { ($name:literal; $($field:ident),+ $(,)?) => {
        if let Some(color) = crate::custom_theme_render::color(dark, "syntax", $name, None) {
            let color: gpui_kit::Hsla = rgb(color).into();
            $(style.syntax.$field = serde_json::from_value(serde_json::json!({"color": color})).ok();)+
        }
    }; }
    syntax!("keyword"; keyword, preproc, operator, emphasis_strong);
    syntax!("string"; string, string_regex, text_literal, text_code_span);
    syntax!("type"; type_, constructor, enum_, tag, tag_doctype, attribute);
    syntax!("function"; function, link_text, link_uri, title, label);
    syntax!("number"; number, boolean, constant, variant, string_escape, string_special, string_special_symbol);
    syntax!("comment"; comment, comment_doc, hint, predictive);
    syntax!("special"; variable_special, punctuation_special);
    syntax!("text"; embedded, emphasis, primary, property, punctuation, punctuation_bracket,
        punctuation_delimiter, punctuation_list_marker, variable);
}

// HighlightTheme's status and style internals are private in native builds.
// Construct those typed values through their public serde representation.
fn apply_highlight(theme: &mut Theme, c: ThemeColors) {
    use gpui_kit::component::ThemeMode;
    let t = theme.colors;
    let highlight = std::sync::Arc::make_mut(&mut theme.highlight_theme);
    highlight.name = "Monarchy".to_owned();
    highlight.appearance = if c.dark { ThemeMode::Dark } else { ThemeMode::Light };
    let style = &mut highlight.style;
    style.editor_background = Some(t.background);
    style.editor_foreground = Some(t.foreground);
    style.editor_active_line = Some(t.selection);
    style.editor_line_number = Some(t.muted_foreground);
    style.editor_active_line_number = Some(t.foreground);
    style.editor_invisible = Some(t.muted_foreground);
    style.editor_gutter_background = Some(t.sidebar);
    let status = serde_json::json!({
        "error": t.red, "error.background": t.background.blend(t.red.alpha(0.2)), "error.border": t.red,
        "warning": t.yellow, "warning.background": t.background.blend(t.yellow.alpha(0.2)), "warning.border": t.yellow,
        "info": t.blue, "info.background": t.background.blend(t.blue.alpha(0.2)), "info.border": t.blue,
        "success": t.green, "success.background": t.background.blend(t.green.alpha(0.2)), "success.border": t.green,
        "hint": t.cyan, "hint.background": t.background.blend(t.cyan.alpha(0.2)), "hint.border": t.cyan,
    });
    if let Ok(status) = serde_json::from_value(status) { style.status = status; }
    macro_rules! syntax { ($color:expr; $($field:ident),+ $(,)?) => { $(
        style.syntax.$field = serde_json::from_value(serde_json::json!({"color": $color})).ok();
    )+ }; }
    syntax!(t.magenta; keyword, preproc, operator, emphasis_strong);
    syntax!(t.green; string, string_regex, text_literal, text_code_span);
    syntax!(t.cyan; type_, constructor, enum_, tag, tag_doctype, attribute);
    syntax!(t.blue; function, link_text, link_uri, title, label);
    syntax!(t.yellow; number, boolean, constant, variant, string_escape, string_special, string_special_symbol);
    syntax!(t.muted_foreground; comment, comment_doc, hint, predictive);
    syntax!(t.red; variable_special, punctuation_special);
    syntax!(t.foreground; embedded, emphasis, primary, property, punctuation, punctuation_bracket,
        punctuation_delimiter, punctuation_list_marker, variable);
}

// Only fills follow window transparency. Text, focus, borders and the input
// selection retain their intended opacity.
fn apply_surface_alpha(t: &mut gpui_kit::component::theme::ThemeColor, alpha: f32) {
    macro_rules! surfaces { ($($field:ident),* $(,)?) => { $(t.$field.a *= alpha;)* }; }
    surfaces!(
        accent, accordion, background, button, button_active, button_hover,
        button_danger, button_danger_active, button_danger_hover,
        button_info, button_info_active, button_info_hover,
        button_primary, button_primary_active, button_primary_hover,
        button_secondary, button_secondary_active, button_secondary_hover,
        button_success, button_success_active, button_success_hover,
        button_warning, button_warning_active, button_warning_hover,
        group_box, danger, danger_active, danger_hover, description_list_label,
        drop_target, info, info_active, info_hover, input, list, list_active, list_even,
        list_head, list_hover, muted, popover, primary, primary_active, primary_hover,
        progress_bar, scrollbar, scrollbar_thumb, scrollbar_thumb_hover, secondary,
        secondary_active, secondary_hover, sidebar, sidebar_accent, sidebar_primary,
        skeleton, slider_bar, slider_thumb, success, success_hover, success_active,
        switch, switch_thumb, tab, tab_active, tab_bar, tab_bar_segmented, table,
        table_active, table_even, table_head, table_foot, table_hover, title_bar,
        status_bar, warning, warning_active, warning_hover,
    );
}

fn apply_colors(t: &mut gpui_kit::component::theme::ThemeColor, c: ThemeColors) {
    t.accent = rgb(c.selection).into();
    t.accent_foreground = rgb(readable(c.selection)).into();
    t.accordion = rgb(c.dark_background).into();
    t.background = rgb(c.background).into();
    t.border = rgb(c.muted).into();
    t.button = rgb(c.lighter_background).into();
    t.button_active = rgb(mix(c.selection, c.accent, 20)).into();
    t.button_foreground = rgb(c.foreground).into();
    t.button_hover = rgb(c.selection).into();
    t.button_danger = rgb(c.red).into();
    t.button_danger_active = rgb(mix(c.red, readable(c.red) ^ 0xffffff, 16)).into();
    t.button_danger_foreground = rgb(readable(c.red)).into();
    t.button_danger_hover = rgb(mix(c.red, readable(c.red) ^ 0xffffff, 8)).into();
    t.button_info = rgb(c.blue).into();
    t.button_info_active = rgb(mix(c.blue, readable(c.blue) ^ 0xffffff, 16)).into();
    t.button_info_foreground = rgb(readable(c.blue)).into();
    t.button_info_hover = rgb(mix(c.blue, readable(c.blue) ^ 0xffffff, 8)).into();
    t.button_primary = rgb(c.accent).into();
    t.button_primary_active = rgb(mix(c.accent, readable(c.accent) ^ 0xffffff, 16)).into();
    t.button_primary_foreground = rgb(readable(c.accent)).into();
    t.button_primary_hover = rgb(mix(c.accent, readable(c.accent) ^ 0xffffff, 8)).into();
    t.button_secondary = rgb(c.lighter_background).into();
    t.button_secondary_active = rgb(mix(c.selection, c.accent, 20)).into();
    t.button_secondary_foreground = rgb(c.foreground).into();
    t.button_secondary_hover = rgb(c.selection).into();
    t.button_success = rgb(c.green).into();
    t.button_success_active = rgb(mix(c.green, readable(c.green) ^ 0xffffff, 16)).into();
    t.button_success_foreground = rgb(readable(c.green)).into();
    t.button_success_hover = rgb(mix(c.green, readable(c.green) ^ 0xffffff, 8)).into();
    t.button_warning = rgb(c.yellow).into();
    t.button_warning_active = rgb(mix(c.yellow, readable(c.yellow) ^ 0xffffff, 16)).into();
    t.button_warning_foreground = rgb(readable(c.yellow)).into();
    t.button_warning_hover = rgb(mix(c.yellow, readable(c.yellow) ^ 0xffffff, 8)).into();
    t.group_box = rgb(c.dark_background).into();
    t.group_box_foreground = rgb(c.foreground).into();
    t.caret = rgb(c.focus).into();
    t.chart_1 = rgb(c.blue).into();
    t.chart_2 = rgb(c.green).into();
    t.chart_3 = rgb(c.yellow).into();
    t.chart_4 = rgb(c.magenta).into();
    t.chart_5 = rgb(c.cyan).into();
    t.chart_bullish = rgb(c.green).into();
    t.chart_bearish = rgb(c.red).into();
    t.chart_grid = rgb(c.muted).into();
    t.danger = rgb(c.red).into();
    t.danger_active = rgb(mix(c.red, readable(c.red) ^ 0xffffff, 16)).into();
    t.danger_foreground = rgb(readable(c.red)).into();
    t.danger_hover = rgb(mix(c.red, readable(c.red) ^ 0xffffff, 8)).into();
    t.description_list_label = rgb(c.lighter_background).into();
    t.description_list_label_foreground = rgb(c.foreground).into();
    t.drag_border = rgb(c.focus).into();
    t.drop_target = rgb(c.selection).into();
    t.foreground = rgb(c.foreground).into();
    t.info = rgb(c.blue).into();
    t.info_active = rgb(mix(c.blue, readable(c.blue) ^ 0xffffff, 16)).into();
    t.info_foreground = rgb(readable(c.blue)).into();
    t.info_hover = rgb(mix(c.blue, readable(c.blue) ^ 0xffffff, 8)).into();
    t.input = rgb(c.lighter_background).into();
    t.link = rgb(c.accent).into();
    t.link_active = rgb(c.accent).into();
    t.link_hover = rgb(c.accent).into();
    t.list = rgb(c.background).into();
    t.list_active = rgb(c.selection).into();
    t.list_active_border = rgb(c.focus).into();
    t.list_even = rgb(c.lighter_background).into();
    t.list_head = rgb(c.dark_background).into();
    t.list_hover = rgb(c.selection).into();
    t.muted = rgb(c.lighter_background).into();
    t.muted_foreground = rgb(c.secondary_foreground()).into();
    t.popover = rgb(c.dark_background).into();
    t.popover_foreground = rgb(c.foreground).into();
    t.primary = rgb(c.accent).into();
    t.primary_active = rgb(mix(c.accent, readable(c.accent) ^ 0xffffff, 16)).into();
    t.primary_foreground = rgb(readable(c.accent)).into();
    t.primary_hover = rgb(mix(c.accent, readable(c.accent) ^ 0xffffff, 8)).into();
    t.progress_bar = rgb(c.lighter_background).into();
    t.ring = rgb(c.focus).into();
    t.scrollbar = rgb(c.lighter_background).into();
    t.scrollbar_thumb = rgb(c.muted).into();
    t.scrollbar_thumb_hover = rgb(c.foreground).into();
    t.secondary = rgb(c.lighter_background).into();
    t.secondary_active = rgb(mix(c.selection, c.accent, 20)).into();
    t.secondary_foreground = rgb(c.foreground).into();
    t.secondary_hover = rgb(c.selection).into();
    // This mapping runs after settings installs its selection token. Keep the
    // final token translucent too, retaining the tinted background under text.
    t.selection = crate::design::themed_text_selection_color(c.selection, c.dark).into();
    t.sidebar = rgb(c.dark_background).into();
    t.sidebar_accent = rgb(c.selection).into();
    t.sidebar_accent_foreground = rgb(readable(c.selection)).into();
    t.sidebar_border = rgb(c.muted).into();
    t.sidebar_foreground = rgb(c.foreground).into();
    t.sidebar_primary = rgb(c.accent).into();
    t.sidebar_primary_foreground = rgb(readable(c.accent)).into();
    t.skeleton = rgb(c.lighter_background).into();
    t.slider_bar = rgb(c.lighter_background).into();
    t.slider_thumb = rgb(c.accent).into();
    t.success = rgb(c.green).into();
    t.success_foreground = rgb(readable(c.green)).into();
    t.success_hover = rgb(mix(c.green, readable(c.green) ^ 0xffffff, 8)).into();
    t.success_active = rgb(mix(c.green, readable(c.green) ^ 0xffffff, 16)).into();
    t.switch = rgb(c.lighter_background).into();
    t.switch_thumb = rgb(c.foreground).into();
    t.tab = rgb(c.lighter_background).into();
    t.tab_active = rgb(c.selection).into();
    t.tab_active_foreground = rgb(readable(c.selection)).into();
    t.tab_bar = rgb(c.dark_background).into();
    t.tab_bar_segmented = rgb(c.darker_background).into();
    t.tab_foreground = rgb(c.foreground).into();
    t.table = rgb(c.background).into();
    t.table_active = rgb(c.selection).into();
    t.table_active_border = rgb(c.focus).into();
    t.table_even = rgb(c.lighter_background).into();
    t.table_head = rgb(c.dark_background).into();
    t.table_head_foreground = rgb(c.foreground).into();
    t.table_foot = rgb(c.dark_background).into();
    t.table_foot_foreground = rgb(c.foreground).into();
    t.table_hover = rgb(c.selection).into();
    t.table_row_border = rgb(c.muted).into();
    t.title_bar = rgb(c.dark_background).into();
    t.title_bar_border = rgb(c.muted).into();
    t.status_bar = rgb(c.dark_background).into();
    t.status_bar_border = rgb(c.muted).into();
    t.warning = rgb(c.yellow).into();
    t.warning_active = rgb(mix(c.yellow, readable(c.yellow) ^ 0xffffff, 16)).into();
    t.warning_hover = rgb(mix(c.yellow, readable(c.yellow) ^ 0xffffff, 8)).into();
    t.warning_foreground = rgb(readable(c.yellow)).into();
    t.overlay = rgba(0x00000080).into();
    t.window_border = rgb(c.muted).into();
    t.red = rgb(c.red).into();
    t.red_light = rgb(mix(c.red, c.foreground, 30)).into();
    t.green = rgb(c.green).into();
    t.green_light = rgb(mix(c.green, c.foreground, 30)).into();
    t.blue = rgb(c.blue).into();
    t.blue_light = rgb(mix(c.blue, c.foreground, 30)).into();
    t.yellow = rgb(c.yellow).into();
    t.yellow_light = rgb(mix(c.yellow, c.foreground, 30)).into();
    t.magenta = rgb(c.magenta).into();
    t.magenta_light = rgb(mix(c.magenta, c.foreground, 30)).into();
    t.cyan = rgb(c.cyan).into();
    t.cyan_light = rgb(mix(c.cyan, c.foreground, 30)).into();
}

#[cfg(test)]
mod tests {
    use super::{apply, apply_colors, apply_surface_alpha, luminance, mix, readable};
    use crate::omarchy_theme::ThemeColors;
    use gpui_kit::rgb;
    use gpui_kit::component::theme::ThemeColor;
    use gpui_kit::component::{Theme, ThemeMode};

    fn fixture() -> ThemeColors {
        ThemeColors { dark: true, background: 0x101112, dark_background: 0x08090a,
            darker_background: 0x040506, lighter_background: 0x202122, foreground: 0xf0f1f2,
            muted: 0x777777, selection: 0x303132, accent: 0x123456, focus: 0xabcdef,
            red: 0xe06c75, yellow: 0xe5c07b, green: 0x98c379, blue: 0x205ea6,
            cyan: 0x56b6c2, magenta: 0xc678dd, ansi: [0; 16] }
    }

    #[test]
    fn semantic_foregrounds_are_readable_on_theme_status_colors() {
        for color in [0xe06c75, 0xe5c07b, 0x98c379, 0x205ea6, 0x000000, 0xffffff] {
            let text = readable(color);
            let (high, low) = if text == 0 { (luminance(color), 0.) } else { (1., luminance(color)) };
            assert!((high + 0.05) / (low + 0.05) >= 4.5);
        }
        assert_eq!(mix(0x102030, 0x102030, 25), 0x102030);
    }
    #[test]
    fn surfaces_and_status_tokens_use_palette() {
        let c = fixture();
        let mut t = ThemeColor::default();
        apply_colors(&mut t, c);
        assert_eq!(t.background, rgb(c.background).into());
        assert_eq!(t.popover, rgb(c.dark_background).into());
        assert_eq!(t.input, rgb(c.lighter_background).into());
        assert_eq!(t.table_active, rgb(c.selection).into());
        assert_eq!(t.ring, rgb(c.focus).into());
        assert_eq!(t.muted_foreground, rgb(c.secondary_foreground()).into());
        assert_eq!(t.border, rgb(c.muted).into());
        assert_eq!(t.muted_foreground.a, 1.0);
        assert_eq!(t.button_danger, rgb(c.red).into());
        assert_eq!(t.button_success, rgb(c.green).into());
    }

    #[test]
    fn surface_alpha_preserves_text_and_focus() {
        let mut t = ThemeColor::default();
        t.background = rgb(0x112233).into();
        t.popover = rgb(0x223344).into();
        t.button_primary = rgb(0x334455).into();
        t.foreground = rgb(0xffffff).into();
        t.ring = rgb(0xaabbcc).into();
        t.selection = rgb(0x445566).into();
        apply_surface_alpha(&mut t, 0.6);
        assert_eq!(t.background.a, 0.6);
        assert_eq!(t.popover.a, 0.6);
        assert_eq!(t.button_primary.a, 0.6);
        assert_eq!(t.foreground.a, 1.0);
        assert_eq!(t.ring.a, 1.0);
        assert_eq!(t.selection.a, 1.0);
    }

    #[test]
    fn final_theme_mapping_preserves_translucent_text_selection() {
        // Exercise both final mapping paths, not only the palette resolver:
        // they run last and previously replaced its fill with an opaque one.
        for dark in [false, true] {
            let mut c = fixture();
            c.dark = dark;
            for custom in [false, true] {
                let mut theme = Theme::default();
                if custom {
                    let (_, light, dark_palette) = crate::design::PRESETS[0];
                    let p = if dark { dark_palette } else { light };
                    super::apply_custom(&mut theme, c, p);
                } else {
                    apply(&mut theme, c);
                }
                let expected = crate::design::themed_text_selection_color(c.selection, dark);
                assert_eq!(theme.colors.selection, expected.into());
                assert!(theme.colors.selection.a > 0. && theme.colors.selection.a < 0.5);
                assert_eq!(theme.semantic_tokens().colors.selection, theme.colors.selection);
                let before = theme.colors.selection;
                apply_surface_alpha(&mut theme.colors, 0.3);
                assert_eq!(theme.colors.selection, before);
            }
        }
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn highlight_theme_uses_palette_for_editor_syntax_and_status() {
        let c = fixture();
        let mut theme = Theme::default();
        apply(&mut theme, c);
        let highlight = &theme.highlight_theme;
        assert_eq!(highlight.name, "Monarchy");
        assert_eq!(highlight.appearance, ThemeMode::Dark);
        assert_eq!(highlight.style.editor_background, Some(theme.colors.background));
        assert_eq!(highlight.style.editor_foreground, Some(theme.colors.foreground));
        assert_eq!(highlight.style.syntax.style("keyword").unwrap().color, Some(theme.colors.magenta));
        assert_eq!(highlight.style.syntax.style("comment").unwrap().color, Some(theme.colors.muted_foreground));
        let status = serde_json::to_value(&highlight.style.status).unwrap();
        assert_eq!(status["error"], serde_json::to_value(theme.colors.red).unwrap());
        assert_eq!(status["error.border"], serde_json::to_value(theme.colors.red).unwrap());
        assert_ne!(status["error.background"], serde_json::Value::Null);
    }

    #[gpui::test]
    fn theme_change_reconciles_latest_monarchy_tokens(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::component::theme::init(cx);
            let dark = fixture();
            Theme::change(ThemeMode::Dark, None, cx);
            Theme::update(cx, |theme| apply(theme, dark));
            let mut light = fixture();
            light.dark = false;
            light.background = 0xfaf8ee;
            light.foreground = 0x121314;
            light.lighter_background = 0xe9e7dd;
            light.selection = 0xcecdc3;
            light.accent = 0x205ea6;
            Theme::change(ThemeMode::Light, None, cx);
            Theme::update(cx, |theme| apply(theme, light));
            let theme = Theme::global(cx);
            assert_eq!(theme.colors.secondary_foreground, rgb(light.foreground).into());
            assert_eq!(theme.tokens.secondary_foreground.color, theme.colors.secondary_foreground);
            assert_eq!(theme.colors.accent_foreground, rgb(readable(light.selection)).into());
            assert_eq!(theme.tokens.accent_foreground.color, theme.colors.accent_foreground);
            assert_eq!(theme.colors.primary, rgb(light.accent).into());
            assert_eq!(theme.tokens.primary.color, theme.colors.primary);
            assert_eq!(theme.colors.input, rgb(light.lighter_background).into());
            assert_eq!(theme.tokens.input.color, theme.colors.input);
        });
    }

}
