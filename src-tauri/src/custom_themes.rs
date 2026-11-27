//! Owner-local, bounded custom theme documents and library operations.
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ThemeDocument {
    pub version: u32,
    pub name: String,
    pub light: ThemeVariant,
    pub dark: ThemeVariant,
    pub settings: Map<String, Value>,
    pub appearance: Map<String, Value>,
    pub device: Map<String, Value>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ThemeVariant {
    pub ui: ThemeUi,
    pub activity: ThemeActivity,
    pub syntax: ThemeSyntax,
    pub terminal: ThemeTerminal,
    pub style: ThemeStyle,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ThemeUi {
    pub paper: String,
    pub sidebar: String,
    pub panel: String,
    pub ink: String,
    pub muted: String,
    pub line: String,
    pub soft: String,
    pub code: String,
    pub accent: String,
    pub selection: String,
    pub success: String,
    pub warning: String,
    pub error: String,
    pub info: String,
    pub cyan: String,
    pub magenta: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ThemeActivity {
    pub fill: [String; 4],
    pub text: [String; 4],
    pub hairline: [String; 2],
    pub tint: String,
    pub glow: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ThemeSyntax {
    pub keyword: String,
    pub string: String,
    #[serde(rename = "type")]
    pub type_color: String,
    pub function: String,
    pub number: String,
    pub comment: String,
    pub special: String,
    pub text: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ThemeTerminal {
    pub background: String,
    pub foreground: String,
    pub cursor: String,
    pub selection: String,
    pub ansi: [String; 16],
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ThemeStyle {
    pub control_radius: f32,
    pub card_radius: f32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SavedTheme {
    pub id: String,
    pub document: ThemeDocument,
    pub created_at: i64,
    pub updated_at: i64,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CustomThemeState {
    pub active: Option<ThemeDocument>,
    pub saved: Vec<SavedTheme>,
    pub previous: Option<ThemeDocument>,
    /// Distinguishes a prior disabled state from an absent undo history.
    #[serde(default, skip_serializing_if = "is_false")]
    pub has_previous: bool,
}
fn is_false(value: &bool) -> bool {
    !value
}
impl CustomThemeState {
    pub fn is_empty(&self) -> bool {
        self.active.is_none()
            && self.saved.is_empty()
            && self.previous.is_none()
            && !self.has_previous
    }
}

fn color(s: &str) -> String {
    s.into()
}
/// Parse a validated RGB colour; return black for invalid input.
pub fn rgb(s: &str) -> u32 {
    if valid_color(s) {
        u32::from_str_radix(&s[1..], 16).unwrap_or(0)
    } else {
        0
    }
}
fn valid_color(s: &str) -> bool {
    s.len() == 7 && s.as_bytes()[0] == b'#' && s.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
}
fn variant(dark: bool) -> ThemeVariant {
    let (paper, sidebar, panel, ink, muted, line, soft, code) = if dark {
        (
            "#151515", "#0f0f0f", "#202020", "#eeeeee", "#a4a4a4", "#3d3d3d", "#272727", "#292929",
        )
    } else {
        (
            "#f7f7f7", "#f0f0f0", "#ffffff", "#252525", "#747474", "#d8d8d8", "#eeeeee", "#e8e8e8",
        )
    };
    let accent = "#00a8f0";
    let selection = if dark { "#264659" } else { "#cdebf9" };
    let ansi = [
        "#151515", "#e06c75", "#98c379", "#e5c07b", "#61afef", "#c678dd", "#56b6c2", "#dcdfe4",
        "#5c6370", "#ff7b86", "#b3dc94", "#f4d18a", "#80c5ff", "#dd98ed", "#70d0dc", "#ffffff",
    ]
    .map(color);
    ThemeVariant {
        ui: ThemeUi {
            paper: color(paper),
            sidebar: color(sidebar),
            panel: color(panel),
            ink: color(ink),
            muted: color(muted),
            line: color(line),
            soft: color(soft),
            code: color(code),
            accent: color(accent),
            selection: color(selection),
            success: color("#39a76a"),
            warning: color("#d49a22"),
            error: color("#dc5964"),
            info: color(accent),
            cyan: color("#32a9b8"),
            magenta: color("#b867c6"),
        },
        activity: ThemeActivity {
            fill: [soft, panel, code, sidebar].map(color),
            text: [ink, muted, accent, ink].map(color),
            hairline: [line, muted].map(color),
            tint: color(accent),
            glow: color(accent),
        },
        syntax: ThemeSyntax {
            keyword: color("#c678dd"),
            string: color("#98c379"),
            type_color: color("#e5c07b"),
            function: color("#61afef"),
            number: color("#d19a66"),
            comment: color(muted),
            special: color("#56b6c2"),
            text: color(ink),
        },
        terminal: ThemeTerminal {
            background: color(paper),
            foreground: color(ink),
            cursor: color(accent),
            selection: color(selection),
            ansi,
        },
        style: ThemeStyle {
            control_radius: 6.0,
            card_radius: 10.0,
        },
    }
}
impl Default for ThemeDocument {
    fn default() -> Self {
        Self {
            version: 1,
            name: "Custom theme".into(),
            light: variant(false),
            dark: variant(true),
            settings: Map::new(),
            appearance: Map::new(),
            device: Map::new(),
        }
    }
}
fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name == name.trim()
        && name.chars().count() <= 80
        && !name.chars().any(char::is_control)
}
fn validate_colors(value: &Value) -> bool {
    match value {
        Value::String(s) => valid_color(s),
        Value::Array(a) => a.iter().all(validate_colors),
        Value::Object(o) => o.values().all(validate_colors),
        _ => false,
    }
}
const SETTINGS: &[&str] = &[
    "terminalFontSize",
    "chatFontSize",
    "interfaceFontSize",
    "interfaceFontWeight",
    "chatFontWeight",
    "terminalFontWeight",
    "chatLineHeight",
    "terminalLineHeight",
    "terminalFont",
    "chatFont",
    "interfaceFont",
    "windowSurface",
    "windowTransparency",
    "theme",
    "interfaceScale",
    "tintUserMessages",
    "sidebarView",
    "showActivePaneBorder",
    "activePaneBorderWidth",
    "dimInactivePanes",
    "inactivePaneOpacity",
    "showTabCloseButtons",
    "autoHideTabs",
    "tabStyle",
    "interfaceDensity",
    "activityAnimation", "activityAnimationExtent",
];
impl ThemeDocument {
    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 || !valid_name(&self.name) {
            return Err("Invalid theme version or name.".into());
        }
        for v in [&self.light, &self.dark] {
            let val = serde_json::to_value(v).map_err(|e| e.to_string())?;
            for key in ["ui", "activity", "syntax", "terminal"] {
                if !validate_colors(&val[key]) {
                    return Err(format!("Invalid theme {key} colour; expected #RRGGBB."));
                }
            }
            if !v.style.control_radius.is_finite()
                || !v.style.card_radius.is_finite()
                || !(0.0..=40.0).contains(&v.style.control_radius)
                || !(0.0..=40.0).contains(&v.style.card_radius)
            {
                return Err("Theme radii must be between 0 and 40.".into());
            }
        }
        let mut settings = serde_json::to_value(crate::model::default_snapshot().settings)
            .map_err(|e| e.to_string())?;
        for (k, v) in &self.settings {
            if !SETTINGS.contains(&k.as_str()) {
                return Err(format!("Unsupported theme setting: {k}"));
            }
            if k.ends_with("Font")
                && (!v
                    .as_str()
                    .is_some_and(|s| s.len() <= 256 && !s.chars().any(char::is_control)))
            {
                return Err("Invalid font family.".into());
            }
            settings
                .as_object_mut()
                .unwrap()
                .insert(k.clone(), v.clone());
        }
        let settings =
            serde_json::from_value(settings).map_err(|e| format!("Invalid theme setting: {e}"))?;
        crate::validate_settings(&settings)?;
        for (k, v) in &self.appearance {
            let n = v.as_u64();
            let valid = match k.as_str() {
                "borderOpacity" => n.is_some_and(|n| n <= 100),
                "interfaceScale" => n.is_some_and(|n| (80..=200).contains(&n) && n % 5 == 0),
                _ => false,
            };
            if !valid {
                return Err(format!("Invalid theme appearance: {k}"));
            }
        }
        for (k, v) in &self.device {
            let valid = match k.as_str() {
                "workspaceTabAccent" => v.is_boolean(),
                "activePaneBorderOpacity" => v.as_u64().is_some_and(|n| n <= 100),
                "motion" => v
                    .as_str()
                    .is_some_and(|s| ["system", "subtle", "on", "off"].contains(&s)),
                "surfaceBlend" => v.as_object().is_some_and(|m| {
                    !m.is_empty()
                        && m.iter().all(|(a, x)| {
                            [
                                "workspace",
                                "sidebar",
                                "pane",
                                "bubbles",
                                "composer",
                                "separators",
                            ]
                            .contains(&a.as_str())
                                && x.as_str()
                                    .is_some_and(|s| ["normal", "screen", "multiply"].contains(&s))
                        })
                }),
                _ => false,
            };
            if !valid {
                return Err(format!("Invalid theme device property: {k}"));
            }
        }
        Ok(())
    }
}
fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64
}
impl CustomThemeState {
    pub fn validate(&self) -> Result<(), String> {
        if self.saved.len() > 32 {
            return Err("At most 32 saved themes are supported.".into());
        }
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        for d in [&self.active, &self.previous].into_iter().flatten() {
            d.validate()?;
        }
        for s in &self.saved {
            s.document.validate()?;
            if uuid::Uuid::parse_str(&s.id).is_err()
                || !ids.insert(&s.id)
                || !names.insert(s.document.name.to_lowercase())
                || s.created_at < 0
                || s.updated_at < s.created_at
            {
                return Err("Invalid or duplicate saved theme.".into());
            }
        }
        Ok(())
    }
    /// Activate a complete validated document and retain the prior state for undo.
    pub fn activate(&mut self, document: ThemeDocument) -> Result<(), String> {
        document.validate()?;
        self.previous = self.active.replace(document);
        self.has_previous = true;
        Ok(())
    }
    pub fn update_active(&mut self, patch: &Map<String, Value>) -> Result<(), String> {
        if patch.is_empty() {
            return Err("Theme patch is empty.".into());
        }
        let mut val = serde_json::to_value(self.active.clone().unwrap_or_default())
            .map_err(|e| e.to_string())?; // maps are open to supported keys; validate after merging.
        let mut required_patch = patch.clone();
        // Optional override maps are partial: null deletes a single override.
        for domain in ["settings", "appearance", "device"] {
            let Some(partial) = required_patch.remove(domain) else {
                continue;
            };
            let partial = partial
                .as_object()
                .ok_or("Override maps must be objects.")?;
            let target = val[domain].as_object_mut().ok_or("Invalid override map.")?;
            for (key, value) in partial {
                let allowed = match domain {
                    "settings" => SETTINGS.contains(&key.as_str()),
                    "appearance" => ["borderOpacity", "interfaceScale"].contains(&key.as_str()),
                    _ => [
                        "surfaceBlend",
                        "motion",
                        "workspaceTabAccent",
                        "activePaneBorderOpacity",
                    ]
                    .contains(&key.as_str()),
                };
                if !allowed {
                    return Err(format!("Unsupported theme override: {key}"));
                }
                if value.is_null() {
                    target.remove(key);
                    continue;
                }
                if domain == "device" && key == "surfaceBlend" {
                    let areas = value.as_object().ok_or("surfaceBlend must be an object.")?;
                    if areas.is_empty() {
                        return Err("surfaceBlend patch cannot be empty.".into());
                    }
                    let mut current = target
                        .get(key)
                        .and_then(Value::as_object)
                        .cloned()
                        .unwrap_or_default();
                    for (area, mode) in areas {
                        if ![
                            "workspace",
                            "sidebar",
                            "pane",
                            "bubbles",
                            "composer",
                            "separators",
                        ]
                        .contains(&area.as_str())
                        {
                            return Err("Unsupported surfaceBlend area.".into());
                        }
                        if mode.is_null() {
                            current.remove(area);
                        } else {
                            current.insert(area.clone(), mode.clone());
                        }
                    }
                    if current.is_empty() {
                        target.remove(key);
                    } else {
                        target.insert(key.clone(), Value::Object(current));
                    }
                } else {
                    target.insert(key.clone(), value.clone());
                }
            }
        }
        fn deep(t: &mut Value, p: &Value) -> Result<(), String> {
            if let (Some(a), Some(b)) = (t.as_object_mut(), p.as_object()) {
                for (k, v) in b {
                    if v.is_null() {
                        return Err("Null theme values are not supported.".into());
                    }
                    if let Some(x) = a.get_mut(k) {
                        deep(x, v)?
                    } else {
                        a.insert(k.clone(), v.clone());
                    }
                }
                Ok(())
            } else {
                if p.is_null() {
                    return Err("Null theme values are not supported.".into());
                }
                *t = p.clone();
                Ok(())
            }
        }
        deep(&mut val, &Value::Object(required_patch))?;
        let doc: ThemeDocument = serde_json::from_value(val).map_err(|e| e.to_string())?;
        self.activate(doc)
    }
    pub fn save(&mut self, name: &str, id: Option<&str>) -> Result<String, String> {
        if !valid_name(name) {
            return Err("Invalid theme name.".into());
        }
        if self.saved.iter().any(|s| {
            s.document.name.to_lowercase() == name.to_lowercase() && Some(s.id.as_str()) != id
        }) {
            return Err("A theme with that name already exists.".into());
        }
        let mut doc = self
            .active
            .clone()
            .ok_or("No active custom theme to save.")?;
        doc.name = name.into();
        doc.validate()?;
        let time = now();
        let saved_id = if let Some(id) = id {
            let s = self
                .saved
                .iter_mut()
                .find(|s| s.id == id)
                .ok_or("Theme not found.")?;
            s.document = doc.clone();
            s.updated_at = time.max(s.created_at);
            id.to_string()
        } else {
            if self.saved.len() >= 32 {
                return Err("Theme library is full.".into());
            }
            let id = uuid::Uuid::new_v4().to_string();
            self.saved.push(SavedTheme {
                id: id.clone(),
                document: doc.clone(),
                created_at: time,
                updated_at: time,
            });
            id
        };
        self.active = Some(doc);
        Ok(saved_id)
    }

    pub fn apply(&mut self, id: &str) -> Result<(), String> {
        let doc = self
            .saved
            .iter()
            .find(|s| s.id == id)
            .ok_or("Theme not found.")?
            .document
            .clone();
        self.activate(doc)
    }
    pub fn rename(&mut self, id: &str, name: &str) -> Result<(), String> {
        if !valid_name(name)
            || self
                .saved
                .iter()
                .any(|s| s.id != id && s.document.name.to_lowercase() == name.to_lowercase())
        {
            return Err("Invalid or duplicate theme name.".into());
        }
        let s = self
            .saved
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or("Theme not found.")?;
        s.document.name = name.into();
        s.updated_at = now().max(s.created_at);
        Ok(())
    }
    pub fn duplicate(&mut self, id: &str, name: &str) -> Result<String, String> {
        if !valid_name(name)
            || self
                .saved
                .iter()
                .any(|s| s.document.name.to_lowercase() == name.to_lowercase())
        {
            return Err("Invalid or duplicate theme name.".into());
        }
        if self.saved.len() >= 32 {
            return Err("Theme library is full.".into());
        }
        let mut doc = self
            .saved
            .iter()
            .find(|s| s.id == id)
            .ok_or("Theme not found.")?
            .document
            .clone();
        doc.name = name.into();
        let id = uuid::Uuid::new_v4().to_string();
        let time = now();
        self.saved.push(SavedTheme {
            id: id.clone(),
            document: doc,
            created_at: time,
            updated_at: time,
        });
        Ok(id)
    }
    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        let i = self
            .saved
            .iter()
            .position(|s| s.id == id)
            .ok_or("Theme not found.")?;
        self.saved.remove(i);
        Ok(())
    }
    pub fn disable(&mut self) {
        if self.active.is_some() {
            self.previous = self.active.take();
            self.has_previous = true;
        }
    }
    pub fn restore_previous(&mut self) -> Result<(), String> {
        // A legacy state with a previous document also has usable history.
        if !self.has_previous && self.previous.is_none() {
            return Err("No previous custom theme.".into());
        }
        std::mem::swap(&mut self.active, &mut self.previous);
        self.has_previous = true;
        Ok(())
    }
}

/// JSON Schema for the complete version-one document, including visual overrides.
pub fn schema() -> Value {
    fn variant_schema() -> Value {
        let color = json!({"type":"string","pattern":"^#[0-9a-fA-F]{6}$"});
        let object = |names: &[&str]| {
            let properties: Map<String, Value> =
                names.iter().map(|n| ((*n).into(), color.clone())).collect();
            json!({"type":"object","additionalProperties":false,"required":names,"properties":properties})
        };
        let array = |n| json!({"type":"array","minItems":n,"maxItems":n,"items":color.clone()});
        json!({"type":"object","additionalProperties":false,"required":["ui","activity","syntax","terminal","style"],"properties":{
          "ui":object(&["paper","sidebar","panel","ink","muted","line","soft","code","accent","selection","success","warning","error","info","cyan","magenta"]),
          "activity":{"type":"object","additionalProperties":false,"required":["fill","text","hairline","tint","glow"],"properties":{"fill":array(4),"text":array(4),"hairline":array(2),"tint":color.clone(),"glow":color.clone()}},
          "syntax":object(&["keyword","string","type","function","number","comment","special","text"]),
          "terminal":{"type":"object","additionalProperties":false,"required":["background","foreground","cursor","selection","ansi"],"properties":{"background":color.clone(),"foreground":color.clone(),"cursor":color.clone(),"selection":color.clone(),"ansi":array(16)}},
          "style":{"type":"object","additionalProperties":false,"required":["controlRadius","cardRadius"],"properties":{"controlRadius":{"type":"number","minimum":0,"maximum":40},"cardRadius":{"type":"number","minimum":0,"maximum":40}}}
        }})
    }
    let existing = crate::interface_settings::schema();
    let settings: Map<String, Value> = existing["settings"]["properties"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(k, _)| SETTINGS.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let appearance: Map<String, Value> = existing["appearance"]["properties"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(k, _)| ["borderOpacity", "interfaceScale"].contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let mut device: Map<String, Value> = existing["device"]["properties"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(k, _)| {
            [
                "surfaceBlend",
                "motion",
                "workspaceTabAccent",
                "activePaneBorderOpacity",
            ]
            .contains(&k.as_str())
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    device
        .get_mut("surfaceBlend")
        .unwrap()
        .as_object_mut()
        .unwrap()
        .insert("maxProperties".into(), json!(6));
    json!({"type":"object","additionalProperties":false,"required":["version","name","light","dark","settings","appearance","device"],"properties":{"version":{"const":1},"name":{"type":"string","minLength":1,"maxLength":80},"light":variant_schema(),"dark":variant_schema(),"settings":{"type":"object","additionalProperties":false,"properties":settings},"appearance":{"type":"object","additionalProperties":false,"properties":appearance},"device":{"type":"object","additionalProperties":false,"properties":device}}})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn document_round_trip_and_reject_invalid() {
        let doc = ThemeDocument::default();
        doc.validate().unwrap();
        let val = serde_json::to_value(&doc).unwrap();
        assert_eq!(doc, serde_json::from_value(val.clone()).unwrap());
        let mut invalid = val.clone();
        invalid["light"]["ui"]["paper"] = json!("#fff");
        assert!(serde_json::from_value::<ThemeDocument>(invalid)
            .unwrap()
            .validate()
            .is_err());
        let mut invalid = val.clone();
        invalid["light"]["terminal"]["ansi"] = json!(["#000000"]);
        assert!(serde_json::from_value::<ThemeDocument>(invalid).is_err());
        let mut invalid = val.clone();
        invalid["light"]["ui"]["unknown"] = json!("#000000");
        assert!(serde_json::from_value::<ThemeDocument>(invalid).is_err());
        let mut invalid = val;
        invalid["settings"]["sendWithEnter"] = json!(true);
        assert!(serde_json::from_value::<ThemeDocument>(invalid)
            .unwrap()
            .validate()
            .is_err());
    }
    #[test]
    fn library_edits_are_atomic_and_reversible() {
        let mut state = CustomThemeState::default();
        state
            .update_active(
                json!({"light":{"ui":{"paper":"#aabbcc"}}})
                    .as_object()
                    .unwrap(),
            )
            .unwrap();
        let before = state.clone();
        assert!(state
            .update_active(
                json!({"light":{"ui":{"paper":"#123"}}})
                    .as_object()
                    .unwrap()
            )
            .is_err());
        assert_eq!(state, before);
        let id = state.save("First", None).unwrap();
        assert!(state.save("first", None).is_err());
        let other = state.duplicate(&id, "Second").unwrap();
        assert!(state.rename(&other, "first").is_err());
        state
            .update_active(
                json!({"dark":{"ui":{"paper":"#010203"}}})
                    .as_object()
                    .unwrap(),
            )
            .unwrap();
        state.restore_previous().unwrap();
        assert_eq!(
            state.active.as_ref().unwrap().dark.ui.paper,
            ThemeDocument::default().dark.ui.paper
        );
        state.disable();
        assert!(state.active.is_none());
        state.restore_previous().unwrap();
        state.delete(&id).unwrap();
        state.validate().unwrap();
    }
    #[test]
    fn history_preserves_disabled_state_and_disable_is_idempotent() {
        let mut state = CustomThemeState::default();
        assert!(state.restore_previous().is_err());
        state
            .update_active(json!({"name":"My theme"}).as_object().unwrap())
            .unwrap();
        state.restore_previous().unwrap();
        assert!(state.active.is_none());
        state.restore_previous().unwrap();
        assert_eq!(state.active.as_ref().unwrap().name, "My theme");
        state.disable();
        let once = state.clone();
        state.disable();
        assert_eq!(state, once);
        let serialized = serde_json::to_value(&state).unwrap();
        let mut roundtrip: CustomThemeState = serde_json::from_value(serialized).unwrap();
        roundtrip.restore_previous().unwrap();
        assert_eq!(roundtrip.active.as_ref().unwrap().name, "My theme");
        // Older persisted states have no marker but may contain a previous document.
        let legacy = json!({"active":null,"saved":[],"previous":ThemeDocument::default()});
        let mut legacy: CustomThemeState = serde_json::from_value(legacy).unwrap();
        legacy.restore_previous().unwrap();
        assert!(legacy.active.is_some());
    }
    #[test]
    fn save_updates_active_name_and_unicode_names_are_unique() {
        let mut state = CustomThemeState::default();
        state
            .update_active(json!({"name":"Draft"}).as_object().unwrap())
            .unwrap();
        let id = state.save("Étoile", None).unwrap();
        assert_eq!(state.active.as_ref().unwrap().name, "Étoile");
        assert!(state.save("éTOILE", None).is_err());
        assert!(state.duplicate(&id, "étoile").is_err());
        state.save("Renamed", Some(&id)).unwrap();
        assert_eq!(state.active.as_ref().unwrap().name, "Renamed");
        assert_eq!(state.saved[0].document.name, "Renamed");
        state.validate().unwrap();
    }
    #[test]
    fn optional_overrides_can_be_removed_without_accepting_unknowns_or_required_nulls() {
        let mut state = CustomThemeState::default();
        state.update_active(json!({"settings":{"chatFontSize":17},"appearance":{"borderOpacity":60},"device":{"motion":"off","surfaceBlend":{"pane":"screen","sidebar":"multiply"}}}).as_object().unwrap()).unwrap();
        state.update_active(json!({"settings":{"chatFontSize":null},"appearance":{"borderOpacity":null},"device":{"motion":null,"surfaceBlend":{"pane":null}}}).as_object().unwrap()).unwrap();
        let d = state.active.as_ref().unwrap();
        assert!(!d.settings.contains_key("chatFontSize"));
        assert!(!d.appearance.contains_key("borderOpacity"));
        assert!(!d.device.contains_key("motion"));
        assert_eq!(d.device["surfaceBlend"], json!({"sidebar":"multiply"}));
        state
            .update_active(
                json!({"device":{"surfaceBlend":{"sidebar":null}}})
                    .as_object()
                    .unwrap(),
            )
            .unwrap();
        assert!(!state
            .active
            .as_ref()
            .unwrap()
            .device
            .contains_key("surfaceBlend"));
        for patch in [
            json!({"light":{"ui":{"paper":null}}}),
            json!({"settings":{"secret":null}}),
            json!({"device":{"surfaceBlend":{"unknown":null}}}),
            json!({"settings":null}),
        ] {
            let before = state.clone();
            assert!(state.update_active(patch.as_object().unwrap()).is_err());
            assert_eq!(state, before);
        }
    }
}
