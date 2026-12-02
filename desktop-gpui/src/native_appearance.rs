//! Pure native appearance palette math mirrored from the Svelte app-theme helpers.
use super::design::{self, Palette};

pub const PRESETS: &[(&str, &str)] = &[
    ("monitter", "Monitter"),
    ("catppuccin", "Catppuccin"),
    ("dracula", "Dracula"),
    ("gruvbox", "Gruvbox"),
    ("nord", "Nord"),
    ("one", "One"),
    ("solarized", "Solarized"),
    ("tokyo-night", "Tokyo Night"),
    ("wombat", "Wombat"),
    ("xterm", "XTerm"),
];

pub fn preset_label(id: &str) -> &'static str {
    PRESETS
        .iter()
        .find(|(candidate, _)| *candidate == id)
        .map_or("Monitter", |(_, label)| label)
}

pub fn preset_id(label: &str) -> &'static str {
    PRESETS
        .iter()
        .find(|(_, candidate)| *candidate == label)
        .map_or("monitter", |(id, _)| id)
}

pub fn parse_accent(value: &str) -> Option<u32> {
    let value = value.trim();
    let digits = value.strip_prefix('#')?;
    (digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(digits, 16).ok())
        .flatten()
}

fn mix(background: u32, accent: u32, amount: f64) -> u32 {
    let amount = amount.clamp(0.0, 1.0);
    let mut result = 0;
    for shift in [16, 8, 0] {
        let from = ((background >> shift) & 0xff) as f64;
        let to = ((accent >> shift) & 0xff) as f64;
        result |= ((from * (1.0 - amount) + to * amount).round() as u32) << shift;
    }
    result
}

/// Increase separation between text and surfaces while retaining the palette hue.
pub(crate) fn with_contrast(mut palette: Palette, contrast: u16) -> Palette {
    let dark = palette.dark;
    let contrast = f64::from(contrast.min(100)) / 100.0;
    let background = if dark { 0x000000 } else { 0xffffff };
    let foreground = if dark { 0xffffff } else { 0x000000 };
    if contrast > 0.0 {
        for color in [
            &mut palette.paper,
            &mut palette.sidebar,
            &mut palette.card,
            &mut palette.soft,
            &mut palette.code,
        ] {
            *color = mix(*color, background, contrast * 0.65);
        }
        palette.panel = palette.card;
        palette.line = mix(palette.line, foreground, contrast * 0.35);
        palette.ink = mix(palette.ink, foreground, contrast * 0.55);
        palette.muted = mix(palette.muted, foreground, contrast * 0.5);
    }
    palette
}

/// Match `applyThemeContrast` followed by AppSurface's effective surface tint.
pub fn palette(
    preset: &str,
    dark: bool,
    accent_override: Option<&str>,
    contrast: u16,
    tint: u16,
) -> Palette {
    let mut palette = design::PRESETS
        .iter()
        .find(|(id, _, _)| *id == preset)
        .map(|(_, light, dark_palette)| if dark { *dark_palette } else { *light })
        .unwrap_or_else(|| {
            let (_, light, dark_palette) = design::PRESETS[0];
            if dark { dark_palette } else { light }
        });
    palette.dark = dark;
    palette = with_contrast(palette, contrast);
    let accent = accent_override
        .and_then(parse_accent)
        .unwrap_or(palette.accent);
    let tint = f64::from(tint.min(50)) / 100.0 * if dark { 1.0 } else { 0.5 };
    for color in [
        &mut palette.paper,
        &mut palette.sidebar,
        &mut palette.card,
        &mut palette.line,
        &mut palette.soft,
        &mut palette.code,
    ] {
        *color = mix(*color, accent, tint);
    }
    palette.panel = palette.card;
    palette.accent = accent;
    palette
}

/// Monarchy uses Omarchy's palette with readable secondary text. Missing themes use the default
/// Monitter palette; saved custom palettes and adjustments are left intact.
pub fn monarchy_palette(dark: bool, colors: Option<crate::omarchy_theme::ThemeColors>) -> Palette {
    let Some(c) = colors else { return palette("monitter", dark, None, 0, 5); };
    Palette {
        dark: c.dark, paper: c.background, sidebar: c.dark_background,
        panel: c.lighter_background, card: c.lighter_background,
        ink: c.foreground, muted: c.secondary_foreground(),
        line: design::mix_rgb(c.background, c.foreground, 0.18),
        soft: c.selection, code: c.darker_background, accent: c.accent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn monitter_zero_adjustment_matches_source_palette() {
        let light = palette("monitter", false, None, 0, 0);
        assert_eq!(light.paper, 0xf7f7f7);
        assert_eq!(light.sidebar, 0xf0f0f0);
        assert_eq!(light.panel, 0xffffff);
        assert_eq!(light.line, 0xd8d8d8);
        assert_eq!(light.accent, 0x00a8f0);
        let dark = palette("monitter", true, None, 0, 0);
        assert_eq!(dark.paper, 0x151515);
        assert_eq!(dark.sidebar, 0x0f0f0f);
        assert_eq!(dark.panel, 0x202020);
    }

    #[::core::prelude::v1::test]
    fn tint_and_contrast_use_svelte_rgb_rounding() {
        let palette = palette("monitter", false, Some("#00A8F0"), 0, 5);
        assert_eq!(palette.paper, 0xf1f5f7);
        assert_eq!(palette.sidebar, 0xeaeeF0);
        let higher = super::mix(0x151515, 0x000000, 0.65);
        assert_eq!(higher, 0x070707);
    }

    #[::core::prelude::v1::test]
    fn contrast_preserves_default_and_separates_text_from_surfaces_in_both_modes() {
        for dark in [false, true] {
            let base = monarchy_palette(dark, None);
            assert!(with_contrast(base, 0) == base);
            let high = with_contrast(base, 100);
            let luminance = |color: u32| {
                let [_, r, g, b] = color.to_be_bytes();
                [r, g, b].into_iter().zip([0.2126, 0.7152, 0.0722]).map(|(channel, weight)| {
                    let channel = f64::from(channel) / 255.0;
                    weight * if channel <= 0.04045 { channel / 12.92 }
                        else { ((channel + 0.055) / 1.055).powf(2.4) }
                }).sum::<f64>()
            };
            let ratio = |a, b| {
                let (a, b) = (luminance(a), luminance(b));
                (a.max(b) + 0.05) / (a.min(b) + 0.05)
            };
            assert!(ratio(high.paper, high.ink) > ratio(base.paper, base.ink));
            assert!(ratio(high.card, high.muted) > ratio(base.card, base.muted));
            assert_eq!(high.accent, base.accent);
            assert!(high == with_contrast(base, u16::MAX));
        }
    }

    #[::core::prelude::v1::test]
    fn accent_accepts_only_exact_rgb_hex() {
        assert_eq!(parse_accent("#Ab10F0"), Some(0xab10f0));
        assert_eq!(parse_accent("#fff"), None);
        assert_eq!(parse_accent("red"), None);
        assert_eq!(parse_accent(" #00A8F0 "), Some(0x00a8f0));
    }
}

#[cfg(test)]
mod monarchy_tests {
    use super::*;
    #[test]
    fn monarchy_unavailable_matches_default_monitter_in_both_modes() {
        for dark in [false, true] {
            assert!(monarchy_palette(dark, None) == palette("monitter", dark, None, 0, 5));
        }
    }
    #[test]
    fn monarchy_preserves_palette_surfaces_and_uses_theme_mode() {
        let c = crate::omarchy_theme::ThemeColors {
            dark: false, background:0xfafafa, dark_background:0xf0f0f0,
            darker_background:0xe0e0e0, lighter_background:0xffffff, foreground:0x111111,
            muted:0x555555, selection:0xcccccc, accent:0x123456, focus:0x654321,
            red:0xaa0000,yellow:0xaaaa00,green:0x00aa00,blue:0x0000aa,
            cyan:0x00aaaa,magenta:0xaa00aa,ansi:[0;16],
        };
        let p=monarchy_palette(true,Some(c));
        assert!(!p.dark);
        assert_eq!((p.paper,p.sidebar,p.panel,p.card,p.code),(c.background,c.dark_background,c.lighter_background,c.lighter_background,c.darker_background));
        assert_eq!((p.ink,p.muted,p.soft,p.accent),(c.foreground,c.secondary_foreground(),c.selection,c.accent));
    }
}
