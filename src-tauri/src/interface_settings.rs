//! Narrow agent-facing interface settings, with one atomic storage domain per update.
use crate::Service;
use serde_json::{json, Map, Value};

const SETTINGS: &[&str] = &["terminalFontSize", "chatFontSize", "interfaceFontSize", "interfaceFontWeight", "chatFontWeight", "terminalFontWeight", "chatLineHeight", "terminalLineHeight", "terminalFont", "chatFont", "interfaceFont", "windowSurface", "windowTransparency", "accent", "theme", "interfaceScale", "showToolActivity", "showReasoningSummaries", "tintUserMessages", "compressToolCalls", "sendWithEnter", "sidebarView", "showActivePaneBorder", "activePaneBorderWidth", "dimInactivePanes", "inactivePaneOpacity", "focusFollowsMouse", "shortcutMode", "showTabCloseButtons", "autoHideTabs", "tabStyle", "interfaceDensity", "activityAnimation", "activityAnimationExtent"];
const APPEARANCE: &[&str] = &["warmPaper", "lightPalette", "darkPalette", "customAccent", "contrast", "surfaceTint", "borderOpacity", "interfaceScale"];

fn selected(value: Value, keys: &[&str]) -> Value {
    let mut out = Map::new();
    if let Some(object) = value.as_object() { for key in keys { if let Some(v) = object.get(*key) { out.insert((*key).into(), v.clone()); } } }
    Value::Object(out)
}
fn revision(value: &Value) -> String { value.to_string() }

pub(crate) fn schema() -> Value {
    let mut settings = Map::new();
    for key in SETTINGS {
        let spec = match *key {
            "terminalFontSize"|"chatFontSize"|"interfaceFontSize" => json!({"type":"integer","minimum":8,"maximum":32,"description":"Font size in pixels."}),
            "interfaceFontWeight"|"chatFontWeight"|"terminalFontWeight" => json!({"type":"integer","enum":[300,400,500,600,700],"description":"Font weight."}),
            "chatLineHeight"|"terminalLineHeight" => json!({"type":"number","minimum":1.0,"maximum":2.5,"description":"Line-height multiplier."}),
            "interfaceFont"|"chatFont"|"terminalFont" => json!({"type":"string","maxLength":256,"description":"Font family; empty selects the app default. .SystemUIFont selects the system UI font where supported."}),
            "windowSurface" => json!({"type":"string","enum":["opaque","translucent","glass"],"description":"Window surface style."}),
            "windowTransparency" => json!({"type":"integer","minimum":0,"maximum":100,"description":"Window transparency percentage; requires translucent or glass windowSurface to take effect."}),
            "accent" => json!({"type":"string","minLength":1,"maxLength":256,"description":"Legacy/shared accent colour. GPUI uses native appearance customAccent and palettes."}),
            "theme" => json!({"type":"string","enum":["light","dark","system"],"description":"Colour mode."}),
            "interfaceScale" => json!({"type":"integer","minimum":80,"maximum":200,"description":"Legacy/shared interface scale percentage; GPUI uses appearance.interfaceScale."}),
            "activePaneBorderWidth" => json!({"type":"integer","minimum":1,"maximum":8,"description":"Active pane border width in pixels."}),
            "inactivePaneOpacity" => json!({"type":"number","minimum":0.1,"maximum":0.9,"description":"Inactive pane opacity."}),
            "sidebarView" => json!({"type":"string","enum":["standard","activity","projects"],"description":"Sidebar view."}),
            "shortcutMode" => json!({"type":"string","enum":["standard","vim"],"description":"Keyboard shortcut mode."}),
            "tabStyle" => json!({"type":"string","enum":["classic","modern"],"description":"Tab appearance."}),
            "interfaceDensity" => json!({"type":"string","enum":["tight","normal","spacious"],"description":"Interface density."}),
            "activityAnimation" => json!({"type":"string","enum":["sparkles","liquid","grid","matrix"],"description":"Activity animation."}),
            "activityAnimationExtent" => json!({"type":"integer","minimum":20,"maximum":90,"default":20,"description":"Vertical share of the pane that the working animation occupies, in percent."}),
            _ => json!({"type":"boolean","description":format!("Interface preference: {key}.")}),
        };
        settings.insert((*key).into(), spec);
    }
    let palettes = json!(["monitter","catppuccin","dracula","gruvbox","nord","one","solarized","tokyo-night","wombat","xterm"]);
    let appearance = json!({
        "warmPaper":{"type":"boolean","default":false,"description":"Use the native reference appearance."},
        "lightPalette":{"type":"string","enum":palettes,"default":"monitter","description":"Light palette."},
        "darkPalette":{"type":"string","enum":palettes,"default":"monitter","description":"Dark palette."},
        "customAccent":{"type":["string","null"],"pattern":"^#[0-9a-fA-F]{6}$","default":null,"description":"Optional custom accent."},
        "contrast":{"type":"integer","minimum":0,"maximum":100,"default":0,"description":"Contrast percentage."},
        "surfaceTint":{"type":"integer","minimum":0,"maximum":50,"default":5,"description":"Surface tint percentage."},
        "borderOpacity":{"type":"integer","minimum":0,"maximum":100,"default":100,"description":"Border and divider opacity percentage."},
        "interfaceScale":{"type":"integer","minimum":80,"maximum":200,"multipleOf":5,"default":125,"description":"Native interface scale percentage."}
    });
    // Use the canonical factory snapshot for defaults, not the user's current settings.
    let defaults = serde_json::to_value(crate::model::default_snapshot().settings).unwrap_or(Value::Null);
    for (key, spec) in &mut settings { if let Some(value) = defaults.get(key.as_str()) { spec["default"] = value.clone(); } }
    json!({"settings":{"type":"object","additionalProperties":false,"properties":settings},"appearance":{"type":"object","additionalProperties":false,"properties":appearance},"device":{"type":"object","additionalProperties":false,"minProperties":1,"maxProperties":1,"description":"One property per update; requires a running native GUI. Read back before retrying an unknown outcome.","properties":{
        "workspaceTabAccent":{"type":"boolean","default":false,"description":"Use workspace accent on tabs."},"activePaneBorderOpacity":{"type":"integer","minimum":0,"maximum":100,"default":100,"description":"Active pane border opacity percentage."},
        "accentSource":{"type":"string","enum":["manual","highlight","mood","omarchy"],"default":"highlight","description":"Accent source."},"accentStrength":{"type":"integer","minimum":0,"maximum":100,"default":70,"description":"Wallpaper accent strength percentage."},
        "followOmarchyTheme":{"type":"boolean","default":false,"description":"Follow Omarchy theme."},"omarchyMode":{"type":"boolean","default":false,"description":"Use Omarchy mode where supported."},
        "motion":{"type":"string","enum":["system","subtle","on","off"],"default":"system","description":"Animation preference."},
        "composerButtonsDisabled":{"type":"boolean","default":false,"description":"Hide composer buttons."},"composerAutoHide":{"type":"boolean","default":false,"description":"Auto-hide composer."},"transcriptMinimap":{"type":"boolean","default":false,"description":"Show transcript minimap."},
        "terminalTheme":{"type":"string","enum":["monitter","catppuccin-mocha","dracula","gruvbox-dark","molokai","nord","one-dark","solarized-dark","wombat","xterm"],"default":"monitter","description":"Native terminal palette."},
        "surfaceBlend":{"type":"object","minProperties":1,"maxProperties":1,"additionalProperties":false,"description":"Set exactly one surface area blend mode.","properties":{
            "workspace":{"enum":["normal","screen","multiply"]},"sidebar":{"enum":["normal","screen","multiply"]},"pane":{"enum":["normal","screen","multiply"]},"bubbles":{"enum":["normal","screen","multiply"]},"composer":{"enum":["normal","screen","multiply"]},"separators":{"enum":["normal","screen","multiply"]}}}
    }}})
}

pub(crate) fn get(service: &Service, caller_task: &str, args: &Map<String, Value>) -> Result<Value, String> {
    if let Some(domain) = args.get("domain") {
        if domain.as_str() != Some("device") { return Err("Unknown interface settings domain.".into()); }
        #[cfg(feature = "experimental-gpui")]
        { return service.device_request(caller_task, "get", Value::Null); }
        #[cfg(not(feature = "experimental-gpui"))]
        { return Err("Native device preferences are unavailable on this backend.".into()); }
    }
    let settings = selected(serde_json::to_value(service.snapshot()?.settings).map_err(|e| e.to_string())?, SETTINGS);
    #[cfg(feature = "experimental-gpui")]
    let appearance = { let prefs = service.native_preferences.load()?; json!({"revision":prefs.revision,"values":selected(serde_json::to_value(prefs.data.appearance).map_err(|e| e.to_string())?, APPEARANCE)}) };
    #[cfg(not(feature = "experimental-gpui"))]
    let appearance = Value::Null;
    #[cfg(feature = "experimental-gpui")]
    let custom_theme = service.native_preferences.load()?.data.appearance.custom_themes.active.map(|d| json!({"name":d.name,"settingsOverrides":d.settings,"appearanceOverrides":d.appearance,"deviceOverrides":d.device}));
    #[cfg(not(feature = "experimental-gpui"))]
    let custom_theme: Option<Value> = None;
    Ok(json!({"settings":{"revision":revision(&settings),"values":settings},"appearance":appearance,"schema":schema(),"customTheme":custom_theme,"valueSource":"Shared settings and appearance values are stored base preferences. An active custom theme may override them; use interface_theme_get/update to inspect or edit the effective theme.","deviceRead":"Call interface_settings_get with domain=device for live device-local settings."}))
}

pub(crate) fn update(service: &Service, caller_task: &str, args: &Map<String, Value>) -> Result<Value, String> {
    let domain = args.get("domain").and_then(Value::as_str).ok_or("domain is required.")?;
    let patch = args.get("patch").and_then(Value::as_object).filter(|p| !p.is_empty()).ok_or("patch must be a non-empty object.")?;
    let expected = args.get("expected_revision").map(|v| v.as_str().ok_or("expected_revision must be a string.")).transpose()?;
    if domain == "device" {
        if expected.is_some() { return Err("Device updates do not support expected_revision; read current values immediately before updating.".into()); }
        validate_device_patch(patch)?;
        #[cfg(feature = "experimental-gpui")]
        { return service.device_request(caller_task, "update", Value::Object(patch.clone())); }
        #[cfg(not(feature = "experimental-gpui"))]
        { return Err("Native device preferences are unavailable on this backend.".into()); }
    }
    let allowed = match domain { "settings" => SETTINGS, "appearance" => APPEARANCE, _ => return Err("Unknown interface settings domain.".into()) };
    if patch.keys().any(|key| !allowed.contains(&key.as_str())) { return Err("Unknown or non-interface setting in patch.".into()); }
    for key in ["interfaceFont", "chatFont", "terminalFont", "accent"] {
        if let Some(value) = patch.get(key) {
            let text = value.as_str().ok_or("Font and accent values must be strings.")?;
            if text.len() > 256 || text.chars().any(char::is_control) { return Err("Font or accent value is invalid.".into()); }
        }
    }
    match domain {
        "settings" => {
            let result = service.mutate(None, |snapshot| {
                let mut all = serde_json::to_value(&snapshot.settings).map_err(|e| e.to_string())?;
                let current = selected(all.clone(), SETTINGS);
                if expected.is_some_and(|expected| expected != revision(&current)) { return Err("Interface settings changed; reload before saving.".into()); }
                let object = all.as_object_mut().ok_or("Invalid settings.")?;
                for (key, value) in patch { object.insert(key.clone(), value.clone()); }
                let updated = serde_json::from_value(all).map_err(|e| format!("Invalid setting: {e}"))?;
                crate::validate_settings(&updated)?;
                snapshot.settings = updated;
                Ok(selected(serde_json::to_value(&snapshot.settings).map_err(|e| e.to_string())?, SETTINGS))
            })?;
            let warning = result.get("shortcutMode").and_then(Value::as_str).and_then(|mode| service.apply_shortcut_mode(mode).err());
            Ok(json!({"domain":"settings","revision":revision(&result),"values":result,"warning":warning}))
        }
        "appearance" => {
            #[cfg(feature = "experimental-gpui")]
            {
                let prefs = service.native_preferences.update_appearance(expected, patch)?;
                service.notify_native_subscribers();
                Ok(json!({"domain":"appearance","revision":prefs.revision,"values":selected(serde_json::to_value(prefs.data.appearance).map_err(|e| e.to_string())?, APPEARANCE)}))
            }
            #[cfg(not(feature = "experimental-gpui"))]
            { Err("Native appearance is unavailable on this backend.".into()) }
        }
        _ => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (std::sync::Arc<Service>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("interface-settings-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        (Service::open(None, dir.clone()).unwrap(), dir)
    }
    fn call(service: &Service, value: Value) -> Result<Value, String> { update(service, "fixture", value.as_object().unwrap()) }
    #[test]
    fn settings_validate_before_write_preserve_private_fields_and_reject_stale_revision() {
        let (service, dir) = fixture();
        let before = get(&service, "fixture", &Map::new()).unwrap();
        let private = service.snapshot().unwrap().settings.user_name;
        assert!(call(&service, json!({"domain":"settings","patch":{"chatFontSize":18,"interfaceFontSize":99}})).is_err());
        assert!(call(&service, json!({"domain":"settings","patch":{"userName":"exposed"}})).is_err());
        assert!(call(&service, json!({"domain":"settings","patch":{"unknown":true}})).is_err());
        assert_eq!(before["settings"], get(&service, "fixture", &Map::new()).unwrap()["settings"]);
        let saved = call(&service, json!({"domain":"settings","patch":{"chatFontSize":18},"expected_revision":before["settings"]["revision"]})).unwrap();
        assert_eq!(saved["values"]["chatFontSize"], 18);
        assert_eq!(service.snapshot().unwrap().settings.user_name, private);
        assert!(call(&service, json!({"domain":"settings","patch":{"chatFontSize":19},"expected_revision":before["settings"]["revision"]})).is_err());
        drop(service); let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn discovery_has_defaults_ranges_and_no_private_values() {
        let (service, dir) = fixture(); let result = get(&service, "fixture", &Map::new()).unwrap();
        assert!(result["settings"]["values"].get("userName").is_none());
        assert_eq!(result["schema"]["settings"]["properties"]["interfaceFontSize"]["minimum"], 8);
        assert_eq!(result["schema"]["appearance"]["properties"]["borderOpacity"]["default"], 100);
        drop(service); let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn device_patch_rejects_multiple_unknown_and_invalid_values() {
        for patch in [json!({"motion":"full"}), json!({"surfaceBlend":{"pane":"screen","sidebar":"normal"}}), json!({"accentStrength":101}), json!({"followOmarchyTheme":true,"omarchyMode":true}), json!({"security":true})] {
            assert!(validate_device_patch(patch.as_object().unwrap()).is_err());
        }
        assert!(validate_device_patch(json!({"surfaceBlend":{"pane":"screen"}}).as_object().unwrap()).is_ok());
    }
    #[cfg(feature = "experimental-gpui")]
    #[test]
    fn device_queue_requires_claim_and_excludes_expired_requests() {
        let queue = DeviceQueue::default();
        let (tx, rx) = std::sync::mpsc::channel();
        queue.0.lock().unwrap().push(DeviceRequest { id:"one".into(), caller_task:"fixture".into(), caller_run:"run".into(), operation:"get".into(), patch:Value::Null, deadline:std::time::Instant::now()+std::time::Duration::from_secs(5), claimed:false, reply:tx });
        assert!(queue.complete("one", Ok(json!({}))).is_err());
        assert_eq!(queue.pending().unwrap().as_array().unwrap().len(), 1);
        assert!(queue.claim("one").unwrap());
        assert!(!queue.claim("one").unwrap());
        queue.complete("one", Ok(json!({"motion":"system"}))).unwrap();
        assert_eq!(rx.recv().unwrap().unwrap()["motion"], "system");
        let (tx, _rx) = std::sync::mpsc::channel();
        queue.0.lock().unwrap().push(DeviceRequest { id:"expired".into(), caller_task:"fixture".into(), caller_run:"run".into(), operation:"update".into(), patch:json!({}), deadline:std::time::Instant::now(), claimed:false, reply:tx });
        assert!(!queue.claim("expired").unwrap());
        assert!(queue.pending().unwrap().as_array().unwrap().is_empty());
    }
    #[cfg(feature = "experimental-gpui")]
    #[test]
    fn stopped_or_missing_task_cannot_claim_pending_device_write() {
        let (service, dir) = fixture();
        let (tx, rx) = std::sync::mpsc::channel();
        service.device_preferences.0.lock().unwrap().push(DeviceRequest {
            id:"denied".into(), caller_task:"stopped-or-missing".into(), caller_run:"run".into(), operation:"update".into(), patch:json!({"motion":"off"}), deadline:std::time::Instant::now()+std::time::Duration::from_secs(5), claimed:false, reply:tx,
        });
        assert!(!service.claim_device_request("denied").unwrap());
        assert!(rx.recv().unwrap().is_err());
        assert!(service.device_preferences.pending().unwrap().as_array().unwrap().is_empty());
        drop(service); let _ = std::fs::remove_dir_all(dir);
    }
    #[cfg(feature = "experimental-gpui")]
    #[test]
    fn prior_turn_cannot_claim_after_same_task_restarts() {
        let (service, dir) = fixture();
        let agent_id = service.snapshot().unwrap().agents.iter().find(|a| !a.internal).unwrap().id.clone();
        let task = service.create_task(crate::model::CreateTaskInput { agent_id, title:"Device test".into(), native_session_id:None, parent_task_id:None, channel_id:None, project_id:None, cwd:None, model_settings:None, sandbox:None }).unwrap();
        service.mutate(None, |snapshot| { snapshot.tasks.iter_mut().find(|t| t.id == task.id).unwrap().status = "running".into(); Ok(()) }).unwrap();
        let control = crate::runner::RunControl::new(false);
        control.begin_run().unwrap();
        let prior_run = control.current_run_id().unwrap();
        service.runs.lock().unwrap().tasks.insert(task.id.clone(), control.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        service.device_preferences.0.lock().unwrap().push(DeviceRequest { id:"old".into(), caller_task:task.id.clone(), caller_run:prior_run.clone(), operation:"update".into(), patch:json!({"motion":"off"}), deadline:std::time::Instant::now()+std::time::Duration::from_secs(5), claimed:false, reply:tx });
        control.mark_idle(); control.begin_run().unwrap();
        assert_ne!(prior_run, control.current_run_id().unwrap());
        assert!(!service.claim_device_request("old").unwrap());
        assert!(rx.recv().unwrap().is_err());
        drop(service); let _ = std::fs::remove_dir_all(dir);
    }
    #[cfg(feature = "experimental-gpui")]
    #[test]
    fn native_patch_is_atomic_and_shares_revision_with_gui() {
        let (service, dir) = fixture();
        let before = service.native_preferences.load().unwrap();
        assert!(call(&service, json!({"domain":"appearance","patch":{"borderOpacity":20,"contrast":101}})).is_err());
        assert!(call(&service, json!({"domain":"appearance","patch":{"lastRoute":"mail"}})).is_err());
        assert_eq!(before.revision, service.native_preferences.load().unwrap().revision);
        let saved = call(&service, json!({"domain":"appearance","patch":{"borderOpacity":20},"expected_revision":before.revision})).unwrap();
        assert_eq!(saved["values"]["borderOpacity"], 20);
        assert!(service.native_preferences.save(&before.revision, before.data).is_err());
        assert!(call(&service, json!({"domain":"appearance","patch":{"borderOpacity":30},"expected_revision":before.revision})).is_err());
        drop(service); let _ = std::fs::remove_dir_all(dir);
    }
    #[cfg(feature = "experimental-gpui")]
    #[test]
    fn appearance_update_wakes_native_subscribers() {
        let (service, dir) = fixture();
        let (tx, rx) = async_channel::bounded(1);
        service.native_subscribers.lock().unwrap().push(tx);
        let before = service.native_preferences.load().unwrap();
        let saved = call(&service, json!({"domain":"appearance","patch":{"borderOpacity":35},"expected_revision":before.revision})).unwrap();
        assert_eq!(saved["values"]["borderOpacity"], 35);
        assert!(rx.try_recv().is_ok(), "appearance update must notify native subscribers");
        drop(service); let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(feature = "experimental-gpui")]
pub(crate) struct DeviceRequest {
    id: String,
    caller_task: String,
    caller_run: String,
    operation: String,
    patch: Value,
    deadline: std::time::Instant,
    claimed: bool,
    reply: std::sync::mpsc::Sender<Result<Value, String>>,
}
#[cfg(feature = "experimental-gpui")]
#[derive(Default)]
pub(crate) struct DeviceQueue(std::sync::Mutex<Vec<DeviceRequest>>);
#[cfg(feature = "experimental-gpui")]
impl DeviceQueue {
    fn request(&self, caller_task: &str, caller_run: &str, operation: &str, patch: Value) -> Result<Value, String> {
        let (tx, rx) = std::sync::mpsc::channel();
        let id = uuid::Uuid::new_v4().to_string();
        {
            let mut queue = self.0.lock().map_err(|_| "Device preference queue unavailable.")?;
            if queue.len() >= 16 { return Err("Device preference queue is full.".into()); }
            queue.push(DeviceRequest { id: id.clone(), caller_task: caller_task.into(), caller_run: caller_run.into(), operation: operation.into(), patch, deadline: std::time::Instant::now() + std::time::Duration::from_secs(10), claimed: false, reply: tx });
        }
        match rx.recv_timeout(std::time::Duration::from_secs(10)) {
            Ok(result) => result,
            Err(_) => {
                let mut queue = self.0.lock().map_err(|_| "Device preference queue unavailable.")?;
                let claimed = queue.iter().find(|r| r.id == id).is_some_and(|r| r.claimed);
                queue.retain(|r| r.id != id);
                Err(if claimed { "Device request timed out after being claimed; its outcome is unknown. Read device settings before retrying." } else { "Device request timed out before the GUI claimed it; no change was applied." }.into())
            }
        }
    }
    pub(crate) fn pending(&self) -> Result<Value, String> {
        let queue = self.0.lock().map_err(|_| "Device preference queue unavailable.")?;
        Ok(json!(queue.iter().filter(|r| !r.claimed && r.deadline > std::time::Instant::now()).map(|r| json!({"id":r.id,"operation":r.operation,"patch":r.patch})).collect::<Vec<_>>()))
    }
    pub(crate) fn caller_for_claim(&self, id: &str) -> Result<Option<(String, String, bool)>, String> {
        let queue = self.0.lock().map_err(|_| "Device preference queue unavailable.")?;
        Ok(queue.iter().find(|r| r.id == id && !r.claimed && r.deadline > std::time::Instant::now()).map(|r| (r.caller_task.clone(), r.caller_run.clone(), r.operation == "update")))
    }
    pub(crate) fn reject(&self, id: &str) -> Result<(), String> {
        let mut queue = self.0.lock().map_err(|_| "Device preference queue unavailable.")?;
        if let Some(pos) = queue.iter().position(|r| r.id == id && !r.claimed) {
            let request = queue.remove(pos);
            let _ = request.reply.send(Err("Device request caller is no longer authorized.".into()));
        }
        Ok(())
    }
    pub(crate) fn claim(&self, id: &str) -> Result<bool, String> {
        let mut queue = self.0.lock().map_err(|_| "Device preference queue unavailable.")?;
        if let Some(r) = queue.iter_mut().find(|r| r.id == id && !r.claimed && r.deadline > std::time::Instant::now()) { r.claimed = true; return Ok(true); }
        Ok(false)
    }
    pub(crate) fn complete(&self, id: &str, result: Result<Value, String>) -> Result<(), String> {
        let mut queue = self.0.lock().map_err(|_| "Device preference queue unavailable.")?;
        let position = queue.iter().position(|r| r.id == id && r.claimed).ok_or("Device request expired or was not claimed.")?;
        let request = queue.remove(position);
        request.reply.send(result).map_err(|_| "Device request caller expired.".to_string())
    }
}

#[cfg(feature = "experimental-gpui")]
impl Service {
    pub(crate) fn device_request(&self, caller: &str, operation: &str, patch: Value) -> Result<Value, String> {
        let run = {
            let _writer = self.state_writes.lock().map_err(|_| "State writer unavailable.")?;
            self.require_interface_settings_caller(caller, operation == "update")?;
            let runs = self.runs.lock().map_err(|_| "Run registry unavailable.")?;
            let control = runs.tasks.get(caller).filter(|control| control.is_active() && !control.is_cancelled() && !control.is_planned_retirement()).ok_or("Device settings require an active runtime turn.")?;
            control.current_run_id()?
        };
        self.device_preferences.request(caller, &run, operation, patch)
    }
    pub(crate) fn claim_device_request(&self, id: &str) -> Result<bool, String> {
        let Some((caller, caller_run, writing)) = self.device_preferences.caller_for_claim(id)? else { return Ok(false); };
        // Match roster's state writer -> state -> runs lock order. No queue
        // lock is held while acquiring these locks. Claim fences the turn as
        // well as task status and permission, including reused resident runs.
        let _writer = self.state_writes.lock().map_err(|_| "State writer unavailable.")?;
        let data = self.data.lock().map_err(|_| "Monitter state lock failed.")?;
        let authorized = data.snapshot.tasks.iter().find(|task| task.id == caller && task.status == "running")
            .is_some_and(|task| (!writing || task.sandbox != "read-only") && data.snapshot.agents.iter().any(|agent| agent.id == task.agent_id && !agent.internal));
        let runs = self.runs.lock().map_err(|_| "Run registry unavailable.")?;
        let current = runs.tasks.get(&caller).is_some_and(|control| control.is_active() && !control.is_cancelled() && !control.is_planned_retirement() && control.current_run_id().is_ok_and(|id| id == caller_run));
        if !authorized || !current { self.device_preferences.reject(id)?; return Ok(false); }
        self.device_preferences.claim(id)
    }
}

fn validate_device_patch(patch: &Map<String, Value>) -> Result<(), String> {
    if patch.len() != 1 { return Err("Device updates require exactly one property per request.".into()); }
    let (key, value) = patch.iter().next().unwrap();
    let valid = match key.as_str() {
        "workspaceTabAccent" | "followOmarchyTheme" | "omarchyMode" | "composerButtonsDisabled" | "composerAutoHide" | "transcriptMinimap" => value.is_boolean(),
        "activePaneBorderOpacity" | "accentStrength" => value.as_u64().is_some_and(|v| v <= 100),
        "accentSource" => value.as_str().is_some_and(|v| ["manual","highlight","mood","omarchy"].contains(&v)),
        "motion" => value.as_str().is_some_and(|v| ["system","subtle","on","off"].contains(&v)),
        "terminalTheme" => value.as_str().is_some_and(|v| ["monitter","catppuccin-mocha","dracula","gruvbox-dark","molokai","nord","one-dark","solarized-dark","wombat","xterm"].contains(&v)),
        "surfaceBlend" => value.as_object().is_some_and(|areas| areas.len() == 1 && areas.iter().all(|(area, mode)| ["workspace","sidebar","pane","bubbles","composer","separators"].contains(&area.as_str()) && mode.as_str().is_some_and(|mode| ["normal","screen","multiply"].contains(&mode)))),
        _ => false,
    };
    if valid { Ok(()) } else { Err("Unknown or invalid device interface setting.".into()) }
}
