//! Device-local Omarchy theme; never modifies the desktop configuration.
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemeColors {
    pub dark: bool,
    pub background: u32, pub dark_background: u32, pub darker_background: u32,
    pub lighter_background: u32, pub foreground: u32, pub muted: u32,
    pub selection: u32, pub accent: u32, pub focus: u32,
    pub red: u32, pub yellow: u32, pub green: u32, pub blue: u32,
    pub cyan: u32, pub magenta: u32, pub ansi: [u32; 16],
}
impl ThemeColors {
    /// Omarchy's muted color is also a border color and can be much too dim
    /// for small labels. Preserve it for decoration/ANSI; adjust only UI text.
    pub fn secondary_foreground(self) -> u32 {
        let backgrounds = [self.background, self.dark_background,
            self.darker_background, self.lighter_background].map(relative_luminance);
        let contrast = |color| {
            let text = relative_luminance(color);
            backgrounds.into_iter().map(|bg| (text.max(bg) + 0.05) / (text.min(bg) + 0.05))
                .fold(f64::INFINITY, f64::min)
        };
        if contrast(self.muted) >= 4.5 { return self.muted; }
        let target = if contrast(self.foreground) >= 4.5 { self.foreground }
            else if contrast(0xffffff) > contrast(0x000000) { 0xffffff } else { 0x000000 };
        if contrast(target) < 4.5 { return target; }
        let blend = |amount: u32| {
            let channel = |shift: u32| (((self.muted >> shift) & 255) * (100 - amount)
                + ((target >> shift) & 255) * amount) / 100;
            channel(16) << 16 | channel(8) << 8 | channel(0)
        };
        let (mut low, mut high) = (0, 100);
        while low + 1 < high {
            let mid = (low + high) / 2;
            if contrast(blend(mid)) >= 4.5 { high = mid; } else { low = mid; }
        }
        blend(high)
    }
}

fn relative_luminance(color: u32) -> f64 {
    let channel = |shift: u32| {
        let value = ((color >> shift) & 255) as f64 / 255.;
        if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Snapshot { pub colors: Option<ThemeColors>, pub focus: Option<u32> }
fn snapshot() -> &'static Mutex<Snapshot> {
    static STATE: OnceLock<Mutex<Snapshot>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(Snapshot::default()))
}
pub fn current() -> Option<ThemeColors> { snapshot().lock().ok().and_then(|s| s.colors) }
pub fn active_border() -> Option<u32> { snapshot().lock().ok().and_then(|s| s.focus) }

fn preference() -> &'static Mutex<bool> {
    static ENABLED: OnceLock<Mutex<bool>> = OnceLock::new();
    ENABLED.get_or_init(|| Mutex::new(monitter_lib::experimental_desktop::profile_dir().ok()
        .and_then(|dir| std::fs::read(dir.join("omarchy-theme.json")).ok())
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|value| value["enabled"].as_bool()).unwrap_or(false)))
}
pub fn enabled() -> bool { preference().lock().map(|value| *value).unwrap_or(false) }
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    let mut current = preference().lock().map_err(|_| "Omarchy theme preferences unavailable".to_string())?;
    let dir = monitter_lib::experimental_desktop::profile_dir().map_err(|e| e.to_string())?;
    let temp = dir.join(format!(".omarchy-theme.json.{}.tmp", std::process::id()));
    let mut value = std::fs::read(dir.join("omarchy-theme.json")).ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .filter(serde_json::Value::is_object).unwrap_or_else(|| serde_json::json!({}));
    value["enabled"] = serde_json::json!(enabled);
    std::fs::write(&temp, serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    std::fs::rename(temp, dir.join("omarchy-theme.json")).map_err(|e| e.to_string())?;
    *current = enabled;
    Ok(())
}

/// Stat candidate palettes before reopening so unchanged polls skip reading and parsing.
#[cfg(target_os = "linux")]
pub fn refresh() -> Snapshot {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let state = xdg_root("XDG_STATE_HOME", home.as_deref(), ".local/state");
    let config = xdg_root("XDG_CONFIG_HOME", home.as_deref(), ".config");
    let next = match cache().lock() {
        Ok(mut cache) => cache.refresh(state.as_deref(), config.as_deref()),
        Err(_) => read_palettes(state.as_deref(), config.as_deref()),
    };
    if let Ok(mut current) = snapshot().lock() { *current = next; }
    next
}

#[cfg(target_os = "linux")]
fn cache() -> &'static Mutex<PaletteCache> {
    static CACHE: OnceLock<Mutex<PaletteCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(PaletteCache::default()))
}

#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Debug, PartialEq, Eq)]
struct FileStamp {
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
    len: u64,
    #[cfg(unix)]
    mtime_sec: i64,
    #[cfg(unix)]
    mtime_nsec: i64,
    #[cfg(unix)]
    ctime_sec: i64,
    #[cfg(unix)]
    ctime_nsec: i64,
    #[cfg(not(unix))]
    modified: Option<std::time::SystemTime>,
}

#[cfg(any(target_os = "linux", test))]
fn file_stamp(path: &std::path::Path) -> Option<FileStamp> {
    // `metadata` follows symlinks so retargeting `omarchy/current/theme` changes `(dev, ino)`.
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() { return None; }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(FileStamp {
            dev: meta.dev(),
            ino: meta.ino(),
            len: meta.len(),
            mtime_sec: meta.mtime(),
            mtime_nsec: meta.mtime_nsec(),
            ctime_sec: meta.ctime(),
            ctime_nsec: meta.ctime_nsec(),
        })
    }
    #[cfg(not(unix))]
    {
        Some(FileStamp { len: meta.len(), modified: meta.modified().ok() })
    }
}

#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Debug, PartialEq, Eq)]
struct CacheKey {
    state_root: Option<std::path::PathBuf>,
    config_root: Option<std::path::PathBuf>,
    state_stamp: Option<FileStamp>,
    config_stamp: Option<FileStamp>,
}

#[cfg(any(target_os = "linux", test))]
#[derive(Default)]
struct PaletteCache {
    key: Option<CacheKey>,
    snapshot: Snapshot,
    #[cfg(test)]
    reads: usize,
}

#[cfg(any(target_os = "linux", test))]
impl PaletteCache {
    fn refresh(&mut self, state: Option<&std::path::Path>, config: Option<&std::path::Path>) -> Snapshot {
        let state_stamp = state.and_then(|root| file_stamp(&root.join("omarchy/current/theme/colors.toml")));
        let config_stamp = config.and_then(|root| file_stamp(&root.join("omarchy/current/theme/colors.toml")));
        if self.key.as_ref().is_some_and(|key| {
            key.state_root.as_deref() == state
                && key.config_root.as_deref() == config
                && key.state_stamp == state_stamp
                && key.config_stamp == config_stamp
        }) {
            return self.snapshot;
        }
        #[cfg(test)]
        { self.reads += 1; }
        let next = read_palettes(state, config);
        self.key = Some(CacheKey {
            state_root: state.map(std::path::Path::to_path_buf),
            config_root: config.map(std::path::Path::to_path_buf),
            state_stamp,
            config_stamp,
        });
        self.snapshot = next;
        next
    }
}

#[cfg(target_os = "linux")]
fn xdg_root(variable: &str, home: Option<&std::path::Path>, fallback: &str) -> Option<std::path::PathBuf> {
    std::env::var_os(variable)
        .filter(|value| std::path::Path::new(value).is_absolute())
        .map(std::path::PathBuf::from)
        .or_else(|| home.filter(|path| path.is_absolute()).map(|path| path.join(fallback)))
}

#[cfg(any(target_os = "linux", test))]
fn read_palettes(state: Option<&std::path::Path>, config: Option<&std::path::Path>) -> Snapshot {
    use std::io::Read;
    const MAX_PALETTE_BYTES: u64 = 256 * 1024;
    [state, config].into_iter().flatten().find_map(|root| {
        let path = root.join("omarchy/current/theme/colors.toml");
        if !std::fs::metadata(&path).ok()?.is_file() { return None; }
        let file = std::fs::File::open(path).ok()?;
        if !file.metadata().ok()?.is_file() { return None; }
        let mut bytes = Vec::new();
        file.take(MAX_PALETTE_BYTES + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() as u64 > MAX_PALETTE_BYTES { return None; }
        let snapshot = parse_palette(std::str::from_utf8(&bytes).ok()?);
        (snapshot.focus.is_some() || snapshot.colors.is_some()).then_some(snapshot)
    }).unwrap_or_default()
}

// A Hyprland gradient consists of whitespace-separated literal colors and an
// optional angle. Use its first valid color and discard any alpha component.
#[cfg(any(target_os = "linux", test))]
fn literal_color(token: &str) -> Option<u32> {
    let hex = if let Some(hex) = token.strip_prefix('#') {
        (hex.len() == 6).then_some(hex)?
    } else if let Some(hex) = token.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        (hex.len() == 6).then_some(hex)?
    } else if let Some(hex) = token.strip_prefix("rgba(").and_then(|s| s.strip_suffix(')')) {
        if hex.len() != 8 || !hex.bytes().all(|c| c.is_ascii_hexdigit()) { return None; }
        &hex[..6]
    } else {
        return None;
    };
    if !hex.bytes().all(|c| c.is_ascii_hexdigit()) { return None; }
    u32::from_str_radix(hex, 16).ok()
}

/// Read only quoted top-level literals, never theme Lua or commands.
#[cfg(any(target_os = "linux", test))]
fn parse_palette(text: &str) -> Snapshot {
    let mut values = std::collections::HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') { break; }
        let Some((key, value)) = line.split_once('=') else { continue; };
        let value = value.trim();
        let Some(quote) = value.chars().next() else { continue; };
        if quote != '"' && quote != '\'' { continue; }
        let Some(end) = value[1..].find(quote).map(|index| index + 1) else { continue; };
        let trailing = value[end + 1..].trim();
        if !trailing.is_empty() && !trailing.starts_with('#') { continue; }
        values.insert(key.trim(), &value[1..end]);
    }
    let color = |key: &str| values.get(key).and_then(|value| literal_color(value));
    let focus = values.get("hyprland_active_border")
        .and_then(|value| value.split_whitespace().find_map(literal_color))
        .or_else(|| color("active_border_color")).or_else(|| color("accent"));
    let colors = (|| {
        let background = color("background")?;
        let foreground = color("foreground")?;
        let accent = color("accent")?;
        let dark = match values.get("mode").copied() {
            Some("dark") => true,
            Some("light") => false,
            _ => ((background >> 16 & 255_u32) * 299 + (background >> 8 & 255_u32) * 587 + (background & 255_u32) * 114) < 128_000,
        };
        let blend = |a: u32, b: u32, amount: u32| -> u32 {
            let channel = |shift: u32| (((a >> shift) & 255_u32) * (100 - amount) + ((b >> shift) & 255_u32) * amount) / 100;
            channel(16) << 16 | channel(8) << 8 | channel(0)
        };
        let black = 0x000000;
        let white = 0xffffff;
        let dark_background = color("dark_background").unwrap_or(blend(background, black, 8));
        let darker_background = color("darker_background").unwrap_or(blend(background, black, 16));
        let lighter_background = color("lighter_background").unwrap_or(blend(background, white, 8));
        let muted = color("muted").or_else(|| color("dark_foreground")).unwrap_or(blend(foreground, background, 45));
        let selection = color("selection").unwrap_or(blend(background, accent, 25));
        let red = color("red").unwrap_or(0xe06c75);
        let yellow = color("yellow").unwrap_or(0xe5c07b);
        let green = color("green").unwrap_or(0x98c379);
        let blue = color("blue").unwrap_or(accent);
        let cyan = color("cyan").unwrap_or(0x56b6c2);
        let magenta = color("magenta").unwrap_or(0xc678dd);
        let ansi = [color("black").unwrap_or(darker_background), red, green, yellow, blue, magenta, cyan,
            color("white").unwrap_or(foreground), color("bright_black").unwrap_or(muted),
            color("bright_red").unwrap_or(red), color("bright_green").unwrap_or(green),
            color("bright_yellow").unwrap_or(yellow), color("bright_blue").unwrap_or(blue),
            color("bright_magenta").unwrap_or(magenta), color("bright_cyan").unwrap_or(cyan),
            color("bright_white").or_else(|| color("bright_foreground")).unwrap_or(foreground)];
        Some(ThemeColors { dark, background, dark_background, darker_background, lighter_background,
            foreground, muted, selection, accent, focus: focus.unwrap_or(accent), red, yellow, green,
            blue, cyan, magenta, ansi })
    })();
    Snapshot { colors, focus }
}

#[cfg(test)]
fn palette_border(text: &str) -> Option<u32> { parse_palette(text).focus }

#[cfg(test)]
mod tests {
    use super::{palette_border, read_palettes};

    #[test]
    fn secondary_text_has_contrast_on_all_surfaces_in_dark_and_light_themes() {
        // Tokyo Night's muted border color, as used by the current Omarchy theme,
        // plus a light palette with similarly faint muted text.
        for text in [
            "background='#1a1b26'\ndark_background='#13141c'\ndarker_background='#0e0e14'\nlighter_background='#24283b'\nforeground='#a9b1d6'\nmuted='#414868'\naccent='#7aa2f7'",
            "background='#fafafa'\ndark_background='#f0f0f0'\ndarker_background='#e0e0e0'\nlighter_background='#ffffff'\nforeground='#222222'\nmuted='#cccccc'\naccent='#2468ac'",
        ] {
            let c = super::parse_palette(text).colors.unwrap();
            let secondary = c.secondary_foreground();
            assert_ne!(secondary, c.muted);
            assert_ne!(secondary, c.foreground, "retain a secondary hierarchy");
            for bg in [c.background, c.dark_background, c.darker_background, c.lighter_background] {
                let (a, b) = (super::relative_luminance(secondary), super::relative_luminance(bg));
                assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5, "{secondary:06x} on {bg:06x}");
            }
            let mut readable = c;
            readable.muted = c.foreground;
            assert_eq!(readable.secondary_foreground(), c.foreground);
            // Even a malformed foreground must not keep secondary text faint.
            let mut faint = c;
            faint.foreground = c.background;
            let text = super::relative_luminance(faint.secondary_foreground());
            let bg = super::relative_luminance(c.lighter_background);
            assert!((text.max(bg) + 0.05) / (text.min(bg) + 0.05) >= 4.5);
        }
    }

    #[test]
    fn reads_palette_and_border_precedence() {
        assert_eq!(palette_border("mode = \"dark\"\naccent = \"#faa968\""), Some(0xfaa968));
        assert_eq!(palette_border("accent='#aabbcc'\nactive_border_color = \"#102030\" # focus"), Some(0x102030));
        assert_eq!(palette_border("accent='#aabbcc'\nactive_border_color='#102030'\nhyprland_active_border='rgba(8a8588ee) rgba(e2dddcee) 45deg'"), Some(0x8a8588));
        assert_eq!(palette_border("hyprland_active_border='bad rgb(26a269) rgba(2ec27eee)'"), Some(0x26a269));
    }

    #[test]
    fn malformed_or_missing_palette_uses_fallback() {
        for text in ["", "accent = \"#abc\"", "accent=\"#aabbcc\"; run()", "accent=\"#zzzzzz\"", "[other]\naccent=\"#ffffff\""] {
            assert_eq!(palette_border(text), None, "{text}");
        }
        assert_eq!(palette_border("accent=\"#abcdef\"\nhyprland_active_border='rgba(123456zz)'"), Some(0xabcdef));
        assert_eq!(palette_border("accent=\"#abcdef\"\nactive_border_color = \"bad\""), Some(0xabcdef));
    }

    #[test]
    fn state_precedes_legacy_config_and_oversized_files_are_skipped() {
        let root = std::env::temp_dir().join(format!("monitter-theme-{}-{:?}", std::process::id(), std::thread::current().id()));
        let state = root.join("state");
        let config = root.join("config");
        for path in [&state, &config] { std::fs::create_dir_all(path.join("omarchy/current/theme")).unwrap(); }
        let palette = |root: &std::path::Path| root.join("omarchy/current/theme/colors.toml");
        std::fs::write(palette(&config), "accent='#112233'").unwrap();
        assert_eq!(read_palettes(Some(&state), Some(&config)).focus, Some(0x112233));
        std::fs::write(palette(&state), "hyprland_active_border='rgb(aabbcc)'").unwrap();
        assert_eq!(read_palettes(Some(&state), Some(&config)).focus, Some(0xaabbcc));
        std::fs::write(palette(&state), vec![b' '; 256 * 1024 + 1]).unwrap();
        assert_eq!(read_palettes(Some(&state), Some(&config)).focus, Some(0x112233));
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn full_theme_maps_colors_and_infers_mode() {
        let dark = super::parse_palette("background='#101010'\nforeground='#eeeeee'\naccent='#2468ac'\nred='#aabbcc'\nbright_red='#fedcba'\nhyprland_active_border='rgba(112233ee)'");
        let colors = dark.colors.unwrap();
        assert!(colors.dark);
        assert_eq!((colors.background, colors.foreground, colors.accent, colors.focus), (0x101010, 0xeeeeee, 0x2468ac, 0x112233));
        assert_eq!((colors.ansi[1], colors.ansi[9]), (0xaabbcc, 0xfedcba));
        let light = super::parse_palette("background='#fefefe'\nforeground='#111111'\naccent='#2468ac'\nselection='#abcdef'").colors.unwrap();
        assert!(!light.dark);
        assert_eq!(light.selection, 0xabcdef);
        assert_ne!(dark, super::parse_palette("background='#202020'\nforeground='#eeeeee'\naccent='#2468ac'\nred='#aabbcc'\nbright_red='#fedcba'\nhyprland_active_border='rgba(112233ee)'"));
        assert!(super::parse_palette("background='#111111'\naccent='#112233'\nforeground='invalid'").colors.is_none());
    }

    #[test]
    fn reads_replaced_file_on_each_poll() {
        let root = std::env::temp_dir().join(format!("monitter-theme-replace-{}-{:?}", std::process::id(), std::thread::current().id()));
        let dir = root.join("omarchy/current/theme");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("colors.toml");
        let next = dir.join("next.toml");
        std::fs::write(&path, "background='#111111'\nforeground='#eeeeee'\naccent='#123456'").unwrap();
        let before = read_palettes(Some(&root), None);
        std::fs::write(&next, "background='#222222'\nforeground='#eeeeee'\naccent='#123456'").unwrap();
        std::fs::rename(next, path).unwrap();
        let after = read_palettes(Some(&root), None);
        assert_ne!(before, after);
        assert_eq!(before.focus, after.focus);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cache_skips_unchanged_polls_and_tracks_atomic_replace_and_precedence() {
        let root = std::env::temp_dir().join(format!("monitter-theme-cache-{}-{:?}", std::process::id(), std::thread::current().id()));
        let state = root.join("state");
        let config = root.join("config");
        for path in [&state, &config] { std::fs::create_dir_all(path.join("omarchy/current/theme")).unwrap(); }
        let palette = |base: &std::path::Path| base.join("omarchy/current/theme/colors.toml");
        let mut cache = super::PaletteCache::default();

        std::fs::write(palette(&config), "accent='#112233'").unwrap();
        assert_eq!(cache.refresh(Some(&state), Some(&config)).focus, Some(0x112233));
        assert_eq!(cache.reads, 1);
        assert_eq!(cache.refresh(Some(&state), Some(&config)).focus, Some(0x112233));
        assert_eq!(cache.reads, 1, "unchanged stat must skip file read/parse");

        // State appearing overrides config.
        std::fs::write(palette(&state), "accent='#445566'").unwrap();
        assert_eq!(cache.refresh(Some(&state), Some(&config)).focus, Some(0x445566));
        assert_eq!(cache.reads, 2);
        assert_eq!(cache.refresh(Some(&state), Some(&config)).focus, Some(0x445566));
        assert_eq!(cache.reads, 2);

        // Atomic rename replaces inode and invalidates cache.
        let next = state.join("omarchy/current/theme/next.toml");
        std::fs::write(&next, "accent='#778899'").unwrap();
        std::fs::rename(&next, palette(&state)).unwrap();
        assert_eq!(cache.refresh(Some(&state), Some(&config)).focus, Some(0x778899));
        assert_eq!(cache.reads, 3);

        // Removing state falls back to config.
        std::fs::remove_file(palette(&state)).unwrap();
        assert_eq!(cache.refresh(Some(&state), Some(&config)).focus, Some(0x112233));
        assert_eq!(cache.reads, 4);
        assert_eq!(cache.refresh(Some(&state), Some(&config)).focus, Some(0x112233));
        assert_eq!(cache.reads, 4);

        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn cache_detects_atomic_symlink_theme_switch() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("monitter-theme-symlink-{}-{:?}", std::process::id(), std::thread::current().id()));
        let themes = root.join("themes");
        let theme_a = themes.join("theme-a");
        let theme_b = themes.join("theme-b");
        let current_dir = root.join("config/omarchy/current");
        for dir in [&theme_a, &theme_b, &current_dir] { std::fs::create_dir_all(dir).unwrap(); }
        std::fs::write(theme_a.join("colors.toml"), "background='#111111'\nforeground='#eeeeee'\naccent='#aa1122'").unwrap();
        std::fs::write(theme_b.join("colors.toml"), "background='#222222'\nforeground='#eeeeee'\naccent='#33bb44'").unwrap();

        let link = current_dir.join("theme");
        symlink(&theme_a, &link).unwrap();

        let config = root.join("config");
        let mut cache = super::PaletteCache::default();
        let first = cache.refresh(None, Some(&config));
        assert_eq!(first.focus, Some(0xaa1122));
        assert_eq!(cache.reads, 1);
        assert_eq!(cache.refresh(None, Some(&config)), first);
        assert_eq!(cache.reads, 1);

        // Atomically retarget symlink `omarchy/current/theme` -> `theme-b`.
        let tmp_link = current_dir.join(".theme.next");
        symlink(&theme_b, &tmp_link).unwrap();
        std::fs::rename(&tmp_link, &link).unwrap();

        let second = cache.refresh(None, Some(&config));
        assert_eq!(second.focus, Some(0x33bb44));
        assert_eq!(cache.reads, 2);
        assert_eq!(cache.refresh(None, Some(&config)), second);
        assert_eq!(cache.reads, 2);

        std::fs::remove_dir_all(root).unwrap();
    }

}
