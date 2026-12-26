//! Authenticated interface-only theme MCP operations. Never exposes native layout/drafts.
use crate::Service;
use serde_json::{json, Map, Value};

pub(crate) const TOOLS: &[&str] = &[
    "interface_theme_list", "interface_theme_get", "interface_theme_capture",
    "interface_theme_update", "interface_theme_save", "interface_theme_apply",
    "interface_theme_rename", "interface_theme_duplicate", "interface_theme_delete",
    "interface_theme_disable", "interface_theme_revert",
];
pub(crate) fn is_read(tool: &str) -> bool {
    matches!(tool, "interface_theme_list" | "interface_theme_get")
}
fn text<'a>(args: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    args.get(key).and_then(Value::as_str).ok_or_else(|| format!("{key} is required."))
}
pub(crate) fn validate_args(tool: &str, value: &Value) -> Result<(), String> {
    let args = value.as_object().ok_or("Theme arguments must be an object.")?;
    let (allowed, required): (&[&str], &[&str]) = match tool {
        "interface_theme_list" => (&[], &[]),
        "interface_theme_get" => (&["theme_id"], &[]),
        "interface_theme_update" => (&["patch", "expected_revision"], &["patch", "expected_revision"]),
        "interface_theme_capture" => (&["name", "expected_revision"], &["name", "expected_revision"]),
        "interface_theme_save" => (&["name", "theme_id", "expected_revision"], &["name", "expected_revision"]),
        "interface_theme_apply" | "interface_theme_delete" => (&["theme_id", "expected_revision"], &["theme_id", "expected_revision"]),
        "interface_theme_rename" | "interface_theme_duplicate" => (&["theme_id", "name", "expected_revision"], &["theme_id", "name", "expected_revision"]),
        "interface_theme_disable" | "interface_theme_revert" => (&["expected_revision"], &["expected_revision"]),
        _ => return Err("Unknown theme operation.".into()),
    };
    if args.keys().any(|key| !allowed.contains(&key.as_str())) || required.iter().any(|key| !args.contains_key(*key)) {
        return Err("Unknown or missing theme argument.".into());
    }
    for key in ["theme_id", "expected_revision"] {
        if let Some(value) = args.get(key) {
            if !value.as_str().is_some_and(|s| (key == "expected_revision" && s == "0") || uuid::Uuid::parse_str(s).is_ok()) {
                return Err(format!("{key} must be a valid theme ID or preference revision."));
            }
        }
    }
    if let Some(value) = args.get("name") {
        if !value.as_str().is_some_and(|s| !s.trim().is_empty() && s == s.trim() && s.chars().count() <= 80 && !s.chars().any(char::is_control)) {
            return Err("Theme name must be 1–80 characters without surrounding whitespace or control characters.".into());
        }
    }
    if let Some(patch) = args.get("patch") {
        if !patch.as_object().is_some_and(|p| !p.is_empty()) || patch.to_string().len() > 64 * 1024 {
            return Err("Theme patch must be a nonempty object at most 64 KiB.".into());
        }
    }
    Ok(())
}

pub(crate) fn tools() -> Vec<Value> {
    TOOLS.iter().map(|name| {
        let mut properties = Map::new();
        let mut required = Vec::new();
        let description = match *name {
            "interface_theme_list" => "List named custom themes and the active draft name. Returns the revision required for writes; no private profile data.",
            "interface_theme_get" => "Read the active custom document (or factory template), or one saved theme by ID, and the complete editable schema. Stored colours are exact RGB; live frame verification is separate.",
            "interface_theme_capture" => "Capture the running native GUI appearance into an active custom theme draft with a name. Requires a compatible GUI; inspect any capture warning. Does not save a named library entry until interface_theme_save.",
            "interface_theme_update" => "Deep-merge a validated partial patch into the active theme draft, or a factory template if none is active. Arrays replace whole arrays; null removes an optional settings, appearance, device or surfaceBlend area override. Required document fields reject null. Activates live native overrides without changing base preferences. Read schema first.",
            "interface_theme_save" => "Save the active custom theme under a name. Omit theme_id to create a new entry; supply an existing ID to explicitly replace it. Names must be unique. Does not capture base appearance; capture first if needed.",
            "interface_theme_apply" => "Activate a saved custom theme by ID. Explicit custom colours take precedence over automatic colour sources. Base preferences remain intact.",
            "interface_theme_rename" => "Rename a saved theme by ID, preserving its colours and visual preferences. Does not alter the active draft.",
            "interface_theme_duplicate" => "Duplicate a saved theme under a new unique name and ID. Does not activate it.",
            "interface_theme_delete" => "Delete a saved theme by ID. The independent active draft is retained; disable it explicitly to return to base preferences.",
            "interface_theme_disable" => "Disable custom theme overrides and return to existing base preferences. Retains saved themes and the previous draft for revert.",
            _ => "Swap the active custom theme draft with the previous draft for one-step undo. May restore base appearance when the previous draft was disabled.",
        };
        if !is_read(name) {
            properties.insert("expected_revision".into(), json!({"type":"string","minLength":1,"description":"Latest revision from theme get/list/write; stale writes are rejected."}));
            required.push("expected_revision");
        }
        if matches!(*name, "interface_theme_get" | "interface_theme_save" | "interface_theme_apply" | "interface_theme_rename" | "interface_theme_duplicate" | "interface_theme_delete") {
            properties.insert("theme_id".into(), json!({"type":"string","format":"uuid"}));
            if !matches!(*name, "interface_theme_get" | "interface_theme_save") { required.push("theme_id"); }
        }
        if matches!(*name, "interface_theme_capture" | "interface_theme_save" | "interface_theme_rename" | "interface_theme_duplicate") {
            properties.insert("name".into(), json!({"type":"string","minLength":1,"maxLength":80}));
            required.push("name");
        }
        if *name == "interface_theme_update" {
            properties.insert("patch".into(), json!({"type":"object","minProperties":1,"description":"Partial ThemeDocument; obtain field schema with interface_theme_get."}));
            required.push("patch");
        }
        json!({"name":name,"description":description,"inputSchema":{"type":"object","additionalProperties":false,"properties":properties,"required":required},"annotations":{"readOnlyHint":is_read(name),"destructiveHint":*name == "interface_theme_delete"}})
    }).collect()
}

#[cfg(feature = "experimental-gpui")]
pub(crate) fn dispatch(service: &Service, caller: &str, tool: &str, args: &Map<String, Value>) -> Result<Value, String> {
    use crate::custom_themes::ThemeDocument;
    validate_args(tool, &Value::Object(args.clone()))?;
    let preferences = service.native_preferences.load()?;
    let state = &preferences.data.appearance.custom_themes;
    if tool == "interface_theme_list" {
        return Ok(json!({"revision":preferences.revision,"activeName":state.active.as_ref().map(|d|&d.name),"themes":state.saved.iter().map(|s|json!({"id":s.id,"name":s.document.name,"createdAt":s.created_at,"updatedAt":s.updated_at})).collect::<Vec<_>>()}));
    }
    if tool == "interface_theme_get" {
        let (document, source) = if let Some(id) = args.get("theme_id").and_then(Value::as_str) {
            (state.saved.iter().find(|s|s.id == id).ok_or("Theme not found.")?.document.clone(), "saved")
        } else if let Some(document) = &state.active { (document.clone(), "active") }
        else { (ThemeDocument::default(), "factoryTemplate") };
        return Ok(json!({"revision":preferences.revision,"active":state.active.is_some(),"source":source,"document":document,"schema":crate::custom_themes::schema(),"application":"Native desktop only. Explicit custom colours override automatic colour sources. Visual settings are reversible overlays; disabling restores base preferences. Stored values do not prove a rendered frame."}));
    }
    let expected = text(args, "expected_revision")?;
    if expected != preferences.revision { return Err("Native preferences changed; reload before saving.".into()); }
    // Remember the precise turn which requested the GUI capture. Recheck it
    // after the asynchronous response, before writing any preferences.
    let capture_run = if tool == "interface_theme_capture" {
        let _writer = service.state_writes.lock().map_err(|_| "State writer unavailable.")?;
        service.require_interface_settings_caller(caller, true)?;
        let runs = service.runs.lock().map_err(|_| "Run registry unavailable.")?;
        let control = runs.tasks.get(caller).filter(|c| c.is_active() && !c.is_cancelled() && !c.is_planned_retirement()).ok_or("Theme capture requires an active runtime turn.")?;
        Some(control.current_run_id()?)
    } else { None };
    let mut capture_warning = Value::Null;
    let captured = if tool == "interface_theme_capture" {
        let result = service.device_request(caller, "theme_capture", json!({"name":text(args,"name")?}))?;
        if result.get("revision").and_then(Value::as_str) != Some(expected) {
            return Err("GUI appearance is stale; wait for native preference reconciliation and capture again.".into());
        }
        capture_warning = result.get("warning").cloned().unwrap_or(Value::Null);
        let mut document: ThemeDocument = serde_json::from_value(result.get("document").cloned().ok_or("GUI did not return a captured theme.")?).map_err(|e|e.to_string())?;
        document.name = text(args,"name")?.into();
        document.validate()?;
        Some(document)
    } else { None };
    // Capture may have waited for the GUI; fence task authority again before persisting.
    let _writer = service.state_writes.lock().map_err(|_| "State writer unavailable.")?;
    service.require_interface_settings_caller(caller, true)?;
    let runs = service.runs.lock().map_err(|_| "Run registry unavailable.")?;
    if let Some(run) = capture_run {
        let current = runs.tasks.get(caller).is_some_and(|c| c.is_active() && !c.is_cancelled() && !c.is_planned_retirement() && c.current_run_id().is_ok_and(|id| id == run));
        if !current { return Err("Theme capture caller runtime turn ended; no change was applied.".into()); }
    }
    let mut saved_id = None;
    let updated = service.native_preferences.update_custom_themes(expected, |state| {
        match tool {
            "interface_theme_capture" => { state.activate(captured.ok_or("Missing captured theme.")?)?; }
            "interface_theme_update" => state.update_active(args["patch"].as_object().ok_or("Invalid patch.")?)?,
            "interface_theme_save" => { saved_id = Some(state.save(text(args,"name")?,args.get("theme_id").and_then(Value::as_str))?); }
            "interface_theme_apply" => state.apply(text(args,"theme_id")?)?,
            "interface_theme_rename" => state.rename(text(args,"theme_id")?,text(args,"name")?)?,
            "interface_theme_duplicate" => { saved_id = Some(state.duplicate(text(args,"theme_id")?,text(args,"name")?)?); }
            "interface_theme_delete" => state.delete(text(args,"theme_id")?)?,
            "interface_theme_disable" => state.disable(),
            "interface_theme_revert" => state.restore_previous()?,
            _ => return Err("Unknown theme operation.".into()),
        }
        Ok(())
    })?;
    drop(runs);
    drop(_writer);
    service.notify_native_subscribers();
    Ok(json!({"revision":updated.revision,"themeId":saved_id,"active":updated.data.appearance.custom_themes.active,"saved":true,"warning":capture_warning,"application":"Stored atomically. A compatible native GUI reconciles the theme without restarting; this receipt is not rendered-frame verification."}))
}
#[cfg(not(feature = "experimental-gpui"))]
pub(crate) fn dispatch(_: &Service, _: &str, _: &str, _: &Map<String, Value>) -> Result<Value, String> {
    Err("Custom themes require the native desktop backend.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn custom_theme_tool_contract_is_strict() {
        let revision = uuid::Uuid::new_v4().to_string();
        assert!(validate_args("interface_theme_update",&json!({"patch":{"dark":{"ui":{"paper":"#123456"}}},"expected_revision":revision})).is_ok());
        assert!(validate_args("interface_theme_update",&json!({"patch":{"name":"test"}})).is_err());
        assert!(validate_args("interface_theme_get",&json!({"caller":"spoof"})).is_err());
        assert!(validate_args("interface_theme_delete",&json!({"theme_id":"../../profile","expected_revision":revision})).is_err());
        assert!(validate_args("interface_theme_capture",&json!({"name":"\n","expected_revision":revision})).is_err());
        assert!(validate_args("interface_theme_disable", &json!({"expected_revision":"0"})).is_ok());
        assert_eq!(tools().len(),TOOLS.len());
        for tool in tools() { assert!(TOOLS.contains(&tool["name"].as_str().unwrap())); }
    }
    #[cfg(feature = "experimental-gpui")]
    struct CaptureFixture {
        service: std::sync::Arc<Service>,
        task_id: String,
        control: std::sync::Arc<crate::runner::RunControl>,
        dir: std::path::PathBuf,
    }
    #[cfg(feature = "experimental-gpui")]
    impl CaptureFixture {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("theme-capture-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            let service = Service::open(None, dir.clone()).unwrap();
            let agent_id = service.snapshot().unwrap().agents.iter().find(|a| !a.internal).unwrap().id.clone();
            let task = service.create_task(crate::model::CreateTaskInput {
                agent_id, title: "Capture test".into(), native_session_id: None, parent_task_id: None,
                channel_id: None, project_id: None, cwd: None, model_settings: None, sandbox: Some("workspace-write".into()),
            }).unwrap();
            service.mutate(None, |snapshot| {
                snapshot.tasks.iter_mut().find(|t| t.id == task.id).unwrap().status = "running".into();
                Ok(())
            }).unwrap();
            let control = crate::runner::RunControl::new(false);
            control.begin_run().unwrap();
            service.runs.lock().unwrap().tasks.insert(task.id.clone(), control.clone());
            Self { service, task_id: task.id, control, dir }
        }
        fn capture(&self) -> (std::thread::JoinHandle<Result<Value, String>>, String, String) {
            let expected = self.service.native_preferences.load().unwrap().revision;
            let args = json!({"name":"Captured theme","expected_revision":expected});
            let service = self.service.clone();
            let task = self.task_id.clone();
            let handle = std::thread::spawn(move || dispatch(&service, &task, "interface_theme_capture", args.as_object().unwrap()));
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            let request = loop {
                let pending = self.service.device_preferences.pending().unwrap();
                if let Some(request) = pending.as_array().unwrap().first() { break request.clone(); }
                if handle.is_finished() { panic!("capture exited before GUI request: {:?}", handle.join().unwrap()); }
                assert!(std::time::Instant::now() < deadline, "capture request was not queued");
                std::thread::sleep(std::time::Duration::from_millis(5));
            };
            assert_eq!(request["operation"], "theme_capture");
            assert_eq!(request["patch"]["name"], "Captured theme");
            let id = request["id"].as_str().unwrap().to_string();
            assert!(self.service.claim_device_request(&id).unwrap());
            (handle, id, expected)
        }
        fn reply(&self, id: &str, revision: &str, doc: &crate::custom_themes::ThemeDocument) {
            self.service.device_preferences.complete(id, Ok(json!({"revision":revision,"document":doc,"warning":"fixture warning"}))).unwrap();
        }
    }
    #[cfg(feature = "experimental-gpui")]
    impl Drop for CaptureFixture {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); }
    }
    #[cfg(feature = "experimental-gpui")]
    #[test]
    fn custom_theme_capture_persists_the_exact_matching_gui_document() {
        let fixture = CaptureFixture::new();
        let (worker, request, expected) = fixture.capture();
        assert_eq!(expected, "0");
        let mut doc = crate::custom_themes::ThemeDocument::default();
        doc.name = "GUI provisional name".into();
        doc.light.ui.paper = "#13579b".into();
        doc.dark.terminal.ansi[3] = "#2468ac".into();
        doc.device.insert("motion".into(), json!("off"));
        fixture.reply(&request, &expected, &doc);
        let result = worker.join().unwrap().unwrap();
        doc.name = "Captured theme".into();
        assert_eq!(result["warning"], "fixture warning");
        assert_eq!(result["active"], serde_json::to_value(&doc).unwrap());
        let stored = fixture.service.native_preferences.load().unwrap();
        assert_eq!(stored.data.appearance.custom_themes.active, Some(doc));
        assert_ne!(stored.revision, expected);
    }
    #[cfg(feature = "experimental-gpui")]
    #[test]
    fn custom_theme_capture_rejects_stale_gui_revision_without_writing() {
        let fixture = CaptureFixture::new();
        let before = fixture.service.native_preferences.load().unwrap();
        let (worker, request, _) = fixture.capture();
        fixture.reply(&request, &uuid::Uuid::new_v4().to_string(), &crate::custom_themes::ThemeDocument::default());
        assert!(worker.join().unwrap().unwrap_err().contains("stale"));
        let after = fixture.service.native_preferences.load().unwrap();
        assert_eq!(after.revision, before.revision);
        assert!(after.data.appearance.custom_themes.active.is_none());
    }
    #[cfg(feature = "experimental-gpui")]
    #[test]
    fn custom_theme_capture_cannot_write_when_caller_run_ends_during_gui_wait() {
        let fixture = CaptureFixture::new();
        let before = fixture.service.native_preferences.load().unwrap();
        let (worker, request, expected) = fixture.capture();
        fixture.control.mark_idle();
        fixture.reply(&request, &expected, &crate::custom_themes::ThemeDocument::default());
        assert!(worker.join().unwrap().is_err());
        let after = fixture.service.native_preferences.load().unwrap();
        assert_eq!(after.revision, before.revision);
        assert!(after.data.appearance.custom_themes.active.is_none());
    }

    #[cfg(feature = "experimental-gpui")]
    #[test]
    fn custom_theme_capture_cannot_write_after_same_task_starts_a_new_run() {
        let fixture = CaptureFixture::new();
        let before = fixture.service.native_preferences.load().unwrap();
        let (worker, request, expected) = fixture.capture();
        fixture.control.mark_idle();
        fixture.control.begin_run().unwrap();
        fixture.reply(&request, &expected, &crate::custom_themes::ThemeDocument::default());
        assert!(worker.join().unwrap().is_err());
        let after = fixture.service.native_preferences.load().unwrap();
        assert_eq!(after.revision, before.revision);
        assert!(after.data.appearance.custom_themes.active.is_none());
    }

    #[cfg(feature = "experimental-gpui")]
    #[test]
    fn custom_theme_update_wakes_native_subscribers() {
        let fixture = CaptureFixture::new();
        let (tx, rx) = async_channel::bounded(1);
        fixture.service.native_subscribers.lock().unwrap().push(tx);
        let expected = fixture.service.native_preferences.load().unwrap().revision;
        let args = json!({"patch":{"dark":{"ui":{"paper":"#123456"}}},"expected_revision":expected});
        dispatch(&fixture.service, &fixture.task_id, "interface_theme_update", args.as_object().unwrap()).unwrap();
        assert!(rx.try_recv().is_ok(), "custom theme write must notify native subscribers");
    }

}
