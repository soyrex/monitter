//! In-memory presentation overlays. Stored settings and device preferences remain authoritative.
use std::sync::{
    OnceLock, RwLock,
    atomic::{AtomicU64, Ordering},
};
use serde_json::{Map, Value};
use monitter_lib::experimental_desktop::NativeAppearance;

fn overlay() -> &'static RwLock<Value> {
    static OVERLAY: OnceLock<RwLock<Value>> = OnceLock::new();
    OVERLAY.get_or_init(|| RwLock::new(Value::Null))
}

static OVERLAY_GENERATION: AtomicU64 = AtomicU64::new(0);

pub(crate) fn generation() -> u64 {
    OVERLAY_GENERATION.load(Ordering::Acquire)
}

pub(crate) fn set(document: Option<&monitter_lib::custom_themes::ThemeDocument>) {
    if let Ok(mut state) = overlay().write() {
        *state = document.and_then(|doc| serde_json::to_value(doc).ok()).unwrap_or(Value::Null);
        OVERLAY_GENERATION.fetch_add(1, Ordering::AcqRel);
    }
}

fn get(section: &str, key: &str) -> Option<Value> {
    overlay().read().ok()?.get(section)?.get(key).cloned()
}
pub(crate) fn device(key: &str) -> Option<Value> { get("device", key) }

pub(crate) fn effective_appearance(base: &NativeAppearance) -> NativeAppearance {
    let Ok(mut result) = serde_json::to_value(base) else { return base.clone() };
    for key in ["warmPaper", "lightPalette", "darkPalette", "customAccent", "contrast", "surfaceTint", "borderOpacity", "interfaceScale"] {
        if let Some(value) = get("appearance", key) { result[key] = value; }
    }
    serde_json::from_value(result).unwrap_or_else(|_| base.clone())
}

const VISUAL_SETTINGS: &[&str] = &[
    "theme", "accent", "interfaceScale", "interfaceFont", "interfaceFontSize", "interfaceFontWeight",
    "chatFont", "chatFontSize", "chatFontWeight", "chatLineHeight", "terminalFont", "terminalFontSize",
    "terminalFontWeight", "terminalLineHeight", "windowSurface", "windowTransparency", "interfaceDensity",
    "tintUserMessages", "sidebarView", "showActivePaneBorder", "activePaneBorderWidth", "dimInactivePanes",
    "inactivePaneOpacity", "showTabCloseButtons", "autoHideTabs", "tabStyle", "activityAnimation", "activityAnimationExtent",
];
pub(crate) fn presentation_snapshot(mut snapshot: Value) -> Value {
    let Some(settings) = snapshot.get_mut("settings").and_then(Value::as_object_mut) else { return snapshot };
    apply_settings(settings, overlay().read().ok().as_deref().unwrap_or(&Value::Null));
    snapshot
}
fn apply_settings(settings: &mut Map<String, Value>, document: &Value) {
    for key in VISUAL_SETTINGS {
        if let Some(value) = document.get("settings").and_then(|s| s.get(*key)) {
            settings.insert((*key).to_owned(), value.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn settings_overlay_is_reversible_and_uses_latest_base() {
        let doc = json!({"settings":{"theme":"dark", "userName":"forbidden"}});
        let mut base = json!({"theme":"light", "userName":"Alex"}).as_object().unwrap().clone();
        let mut visible = base.clone();
        apply_settings(&mut visible, &doc);
        assert_eq!(visible["theme"], "dark");
        assert_eq!(visible["userName"], "Alex");
        base.insert("theme".into(), json!("system"));
        let mut refreshed = base.clone();
        apply_settings(&mut refreshed, &doc);
        assert_eq!(refreshed["theme"], "dark");
        apply_settings(&mut base, &Value::Null);
        assert_eq!(base["theme"], "system");
    }
}
