//! Typed native agent/host settings. Save/configure never starts a model turn.
//! Field map: AppSurface Agent/Host forms, AccessPicker, AcpAgentPicker and
//! AgentModelPicker. Native avatar selection uses bounded local reads; redacted managed-extension assignment uses typed owner-service methods.
use crate::design::ui_scaled_px as px;
use crate::settings::settings_design as ui;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui_kit::{
    component::{
        Disableable, Selectable,
        button::*,
        checkbox::Checkbox,
        input::{InputState, TextareaState},
        select::{Select, SelectEvent, SelectItem, SelectState},
    },
    prelude::*,
    *,
};
use monitter_lib::{
    experimental_desktop::{DesktopService, ExtensionAssignmentKind, ExtensionAssignments},
    model::{Agent, Host},
};
use serde_json::{Value, json};
use std::{collections::HashMap, io::Read, sync::Arc};
fn text(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_owned()
}
fn items(v: &Value, k: &str) -> Vec<Value> {
    v[k].as_array().cloned().unwrap_or_default()
}
fn lines(v: &Value, k: &str) -> String {
    items(v, k)
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join("\n")
}
fn literal_arguments(value: &str) -> Vec<String> {
    if value.is_empty() {
        vec![]
    } else {
        value
            .split('\n')
            .map(|line| line.trim_end_matches('\r').to_owned())
            .collect()
    }
}
// Switching harnesses starts from their default, never carries bypass access over.
fn select_agent_provider(agent: &mut Value, provider: &str) {
    agent["provider"] = json!(provider);
    agent["sandbox"] = json!(if provider == "codex" {
        "read-only"
    } else {
        "harness-configured"
    });
}
fn avatar_format(bytes: &[u8]) -> Result<(&'static str, ImageFormat), String> {
    if bytes.len() > 2 * 1024 * 1024 {
        return Err("Choose a PNG, JPEG or WebP image up to 2 MiB.".into());
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Ok(("image/png", ImageFormat::Png))
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Ok(("image/jpeg", ImageFormat::Jpeg))
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Ok(("image/webp", ImageFormat::Webp))
    } else {
        Err("Choose a PNG, JPEG or WebP image up to 2 MiB.".into())
    }
}
fn avatar_image(agent: &Value) -> Option<Arc<Image>> {
    let data = agent["avatar"].as_str()?;
    if data.len() > 3 * 1024 * 1024 {
        return None;
    }
    let (prefix, encoded) = data.split_once(",")?;
    if ![
        "data:image/png;base64",
        "data:image/jpeg;base64",
        "data:image/webp;base64",
    ]
    .iter()
    .any(|allowed| prefix.eq_ignore_ascii_case(allowed))
    {
        return None;
    }
    let bytes = STANDARD.decode(encoded).ok()?;
    let (_, format) = avatar_format(&bytes).ok()?;
    Some(Arc::new(Image::from_bytes(format, bytes)))
}
/// Saved visibility/note for one model under a catalog scope, read from the
/// draft's `modelCuration` list; absent means enabled with no note.
fn curation_lookup(agent: &Value, scope: &str, id: &str) -> Option<(bool, String)> {
    agent["modelCuration"].as_array()?.iter().find(|entry| {
        text(entry, "scope") == scope && text(entry, "modelId") == id
    }).map(|entry| (entry["enabled"].as_bool().unwrap_or(true), text(entry, "note")))
}
/// Update one draft preference, retaining every other scope's entries.
fn curation_update(agent: &mut Value, scope: &str, id: &str, enabled: Option<bool>, note: Option<String>) {
    let mut entries = agent["modelCuration"].as_array().cloned().unwrap_or_default();
    let position = entries.iter().position(|entry| text(entry, "scope") == scope && text(entry, "modelId") == id);
    let mut entry = position.map(|index| entries[index].clone()).unwrap_or_else(|| json!({"scope":scope,"modelId":id,"enabled":true,"note":null}));
    if let Some(enabled) = enabled { entry["enabled"] = json!(enabled); }
    if let Some(note) = note {
        let note = note.split_whitespace().collect::<Vec<_>>().join(" ");
        entry["note"] = if note.is_empty() { Value::Null } else { json!(note) };
    }
    match position { Some(index) => entries[index] = entry, None => entries.push(entry) }
    agent["modelCuration"] = Value::Array(entries);
}
const AGENT_FIELDS: &[(&str, &str)] = &[
    ("name", "Name"),
    ("description", "Description"),
    ("cwd", "Workspace folder"),
    ("model", "Model ID (empty uses harness default)"),
    ("color", "Identity color (#RRGGBB)"),
    ("codexHome", "Existing local Codex home (optional)"),
    ("acpCommand", "External launcher executable"),
    ("tierFast", "System One fast model"),
    ("tierBalanced", "System One balanced model"),
    ("tierStrong", "System One strong model"),
    ("tierFrontier", "System One frontier model"),
];
const AGENT_TEXT: &[(&str, &str)] = &[
    ("instructions", "Instructions"),
    ("expertise", "Expertise (one per line)"),
    ("responsibilities", "Responsibilities (one per line)"),
    ("skills", "Skills (one per line)"),
    (
        "acpArgs",
        "Launcher arguments (one literal argument per line)",
    ),
];
const HOST_FIELDS: &[(&str, &str)] = &[
    ("name", "Host name"),
    ("address", "SSH address / config alias"),
    ("user", "SSH user (empty preserves config)"),
    ("port", "SSH port (0 preserves config)"),
    ("identityFile", "Existing identity file path (optional)"),
    ("defaultCwd", "Default folder"),
    ("codexPath", "Codex executable path"),
    ("claudePath", "Claude executable path"),
    ("opencodePath", "OpenCode executable path"),
    ("hermesPath", "Hermes executable path"),
];
struct Form {
    inputs: HashMap<&'static str, Entity<InputState>>,
    areas: HashMap<&'static str, Entity<TextareaState>>,
}
impl Form {
    fn new(
        inputs: &'static [(&'static str, &'static str)],
        areas: &'static [(&'static str, &'static str)],
        window: &mut Window,
        cx: &mut Context<AgentHostPane>,
    ) -> Self {
        Self {
            inputs: inputs
                .iter()
                .map(|(key, _)| (*key, cx.new(|cx| InputState::new(window, cx))))
                .collect(),
            areas: areas
                .iter()
                .map(|(key, _)| (*key, cx.new(|cx| TextareaState::new(window, cx))))
                .collect(),
        }
    }
    fn read(&self, key: &str, cx: &App) -> String {
        if let Some(input) = self.inputs.get(key) {
            input.read(cx).value().to_string()
        } else {
            self.areas
                .get(key)
                .map(|area| area.read(cx).value().to_string())
                .unwrap_or_default()
        }
    }
    fn set(&self, key: &str, value: String, window: &mut Window, cx: &mut App) {
        if let Some(input) = self.inputs.get(key) {
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        } else if let Some(area) = self.areas.get(key) {
            area.update(cx, |area, cx| area.set_value(value, window, cx));
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Agents,
    Hosts,
}
#[derive(Clone, PartialEq)]
struct RecordChoice {
    id: SharedString,
    label: SharedString,
}
impl SelectItem for RecordChoice {
    type Value = SharedString;
    fn title(&self) -> SharedString { self.label.clone() }
    fn value(&self) -> &SharedString { &self.id }
}
enum Response {
    AgentDeleted(String),
    AgentSaved(Option<Value>),
    HostSaved(Option<Value>),
    Probe,
    Accounts,
    Discovery,
    Verification,
    Models(String),
}
pub struct AgentHostPane {
    service: DesktopService,
    snapshot: Value,
    embedded: bool,
    width_design: f32,
    mode: Mode,
    record_select: Entity<SelectState<Vec<RecordChoice>>>,
    record_choices: Vec<RecordChoice>,
    record_selection: String,
    agent: Value,
    host: Value,
    agent_form: Form,
    host_form: Form,
    pending_agent_save: Option<(String, Value, Option<Value>)>,
    pending_host_save: Option<(String, Value, Option<Value>)>,
    agent_drafts: HashMap<String, Value>,
    host_drafts: HashMap<String, Value>,
    busy: bool,
    removal: Option<String>,
    avatar_epoch: u64,
    avatar_preview: Option<Arc<Image>>,
    error: Option<String>,
    notice: Option<String>,
    probe: Option<Value>,
    accounts: Vec<Value>,
    candidates: Vec<Value>,
    verification: Option<Value>,
    assignments: Option<(String, ExtensionAssignments)>,
    catalog: Option<Value>,
    catalog_key: Option<String>,
    /// Specialty-note editors, one per discovered model of the loaded catalog.
    note_inputs: HashMap<String, Entity<InputState>>,
    note_scope: Option<String>,
    _changes: Vec<Subscription>,
}
impl AgentHostPane {
    pub fn set_embedded(&mut self, embedded: bool) {
        self.embedded = embedded;
    }

    pub fn new(
        service: DesktopService,
        snapshot: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let agent_form = Form::new(AGENT_FIELDS, AGENT_TEXT, window, cx);
        let host_form = Form::new(HOST_FIELDS, &[], window, cx);
        let mut changes = vec![];
        for input in agent_form.inputs.values().chain(host_form.inputs.values()) {
            changes.push(cx.observe(input, |_, _, cx| cx.notify()));
        }
        for area in agent_form.areas.values() {
            changes.push(cx.observe(area, |_, _, cx| cx.notify()));
        }
        let local = items(&snapshot, "hosts")
            .into_iter()
            .find(|host| text(host, "kind") == "local");
        let agent = json!({"id":"","name":"","description":"","instructions":"","provider":"codex","model":"","hostId":local.as_ref().map(|host|text(host,"id")).unwrap_or_default(),"cwd":local.as_ref().map(|host|text(host,"defaultCwd")).unwrap_or_default(),"color":"#3f9d6a","avatar":null,"expertise":[],"responsibilities":[],"skills":[],"collaborationEnabled":true,"terminalExecutionEnabled":false,"sandbox":"read-only","codexHome":null,"acp":null,"jevRouting":"inherit","jevDecisionsEnabled":false,"decisionBackend":"inherit","jevModelTiers":{"fast":"","balanced":"","strong":"","frontier":""}});
        let host = json!({"id":"","name":"","kind":"ssh","address":"","user":"","port":22,"identityFile":"","defaultCwd":"","codexPath":"","claudePath":"","opencodePath":"","hermesPath":""});
        let record_select = cx.new(|cx| SelectState::new(Vec::<RecordChoice>::new(), None, window, cx));
        changes.push(cx.subscribe_in(&record_select, window, |pane, _, event: &SelectEvent<Vec<RecordChoice>>, window, cx| {
            if pane.busy { return; }
            if let SelectEvent::Confirm(Some(id)) = event {
                if pane.mode == Mode::Agents { pane.select_agent(id.as_ref(), window, cx); }
                else { pane.select_host(id.as_ref(), window, cx); }
            }
        }));
        let mut pane = Self {
            service,
            snapshot,
            embedded: false,
            width_design: 0.,
            mode: Mode::Agents,
            record_select,
            record_choices: vec![],
            record_selection: String::new(),
            agent,
            host,
            agent_form,
            host_form,
            pending_agent_save: None,
            pending_host_save: None,
            agent_drafts: HashMap::new(),
            host_drafts: HashMap::new(),
            busy: false,
            removal: None,
            avatar_epoch: 0,
            avatar_preview: None,
            error: None,
            notice: None,
            probe: None,
            accounts: vec![],
            candidates: vec![],
            verification: None,
            assignments: None,
            catalog: None,
            catalog_key: None,
            note_inputs: HashMap::new(),
            note_scope: None,
            _changes: changes,
        };
        pane.bind_agent(window, cx);
        pane.bind_host(window, cx);
        pane
    }
    /// External sync preserves unsaved editor fields and per-record drafts.
    pub fn set_snapshot(&mut self, snapshot: &Value, window: &mut Window, cx: &mut Context<Self>) {
        self.snapshot = snapshot.clone();
        self.reconcile_saved_editors(window, cx);
        cx.notify();
    }
    /// Receipts can arrive after their feed update. Reconcile from the retained
    /// authoritative row too, but never adopt the unchanged pre-save row for an
    /// edited request, or replace fields the user edited after submitting.
    fn reconcile_saved_editors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((id, submitted, baseline)) = self.pending_agent_save.clone() {
            if let Some(saved) = items(&self.snapshot, "agents")
                .into_iter()
                .find(|row| text(row, "id") == id)
            {
                if baseline.as_ref() != Some(&saved) || saved == submitted {
                    if self.agent_value(cx) == submitted {
                        self.agent = saved;
                        self.bind_agent(window, cx);
                    }
                    if self.agent_drafts.get(&id) == Some(&submitted) {
                        self.agent_drafts.remove(&id);
                    }
                    self.pending_agent_save = None;
                }
            }
        }
        if let Some((id, submitted, baseline)) = self.pending_host_save.clone() {
            if let Some(saved) = items(&self.snapshot, "hosts")
                .into_iter()
                .find(|row| text(row, "id") == id)
            {
                if baseline.as_ref() != Some(&saved) || saved == submitted {
                    if self.host_value(cx).ok().as_ref() == Some(&submitted) {
                        self.host = saved;
                        self.bind_host(window, cx);
                    }
                    if self.host_drafts.get(&id) == Some(&submitted) {
                        self.host_drafts.remove(&id);
                    }
                    self.pending_host_save = None;
                }
            }
        }
    }
    fn bind_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.note_inputs.clear();
        self.note_scope = None;
        self.avatar_epoch = self.avatar_epoch.wrapping_add(1);
        self.avatar_preview = avatar_image(&self.agent);
        for (key, _) in AGENT_FIELDS {
            let value = match *key {
                "acpCommand" => text(&self.agent["acp"], "command"),
                "tierFast" => text(&self.agent["jevModelTiers"], "fast"),
                "tierBalanced" => text(&self.agent["jevModelTiers"], "balanced"),
                "tierStrong" => text(&self.agent["jevModelTiers"], "strong"),
                "tierFrontier" => text(&self.agent["jevModelTiers"], "frontier"),
                _ => text(&self.agent, key),
            };
            self.agent_form.set(key, value, window, cx);
        }
        for (key, _) in AGENT_TEXT {
            self.agent_form.set(
                key,
                match *key {
                    "instructions" => text(&self.agent, key),
                    "acpArgs" => lines(&self.agent["acp"], "args"),
                    _ => lines(&self.agent, key),
                },
                window,
                cx,
            );
        }
    }
    fn bind_host(&self, window: &mut Window, cx: &mut Context<Self>) {
        for (key, _) in HOST_FIELDS {
            self.host_form.set(
                key,
                if *key == "port" {
                    self.host["port"].as_u64().unwrap_or(22).to_string()
                } else {
                    text(&self.host, key)
                },
                window,
                cx,
            );
        }
    }
    fn agent_value(&self, cx: &App) -> Value {
        let mut value = self.agent.clone();
        for (key, _) in AGENT_FIELDS {
            if !key.starts_with("tier") && *key != "acpCommand" {
                value[*key] = json!(self.agent_form.read(key, cx));
            }
        }
        value["instructions"] = json!(self.agent_form.read("instructions", cx));
        for key in ["expertise", "responsibilities", "skills"] {
            value[key] = json!(
                self.agent_form
                    .read(key, cx)
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .collect::<Vec<_>>()
            );
        }
        let home = self.agent_form.read("codexHome", cx);
        value["codexHome"] = if home.trim().is_empty() {
            Value::Null
        } else {
            json!(home.trim())
        };
        let command = self.agent_form.read("acpCommand", cx);
        let args = self.agent_form.read("acpArgs", cx);
        value["acp"] = if command.trim().is_empty() {
            Value::Null
        } else {
            json!({"command":command.trim(),"args":literal_arguments(&args)})
        };
        if let Some(scope) = &self.note_scope {
            for (id, input) in &self.note_inputs {
                let note = input.read(cx).value().to_string();
                let saved = curation_lookup(&value, scope, id).map(|(_, note)| note).unwrap_or_default();
                if note.split_whitespace().collect::<Vec<_>>().join(" ") != saved {
                    curation_update(&mut value, scope, id, None, Some(note));
                }
            }
        }
        value["jevModelTiers"] = json!({"fast":self.agent_form.read("tierFast",cx),"balanced":self.agent_form.read("tierBalanced",cx),"strong":self.agent_form.read("tierStrong",cx),"frontier":self.agent_form.read("tierFrontier",cx)});
        value
    }
    fn host_value(&self, cx: &App) -> Result<Value, String> {
        let mut value = self.host.clone();
        for (key, _) in HOST_FIELDS {
            value[*key] = json!(self.host_form.read(key, cx));
        }
        value["port"] = json!(
            self.host_form
                .read("port", cx)
                .trim()
                .parse::<u16>()
                .map_err(|_| "SSH port must be an integer from 0 to 65535.")?
        );
        // Reuse the shared Rust model at the command boundary; the retained
        // native widgets own editing state rather than a generic JSON editor.
        serde_json::from_value::<Host>(value.clone())
            .map_err(|error| format!("Invalid host configuration: {error}"))?;
        Ok(value)
    }
    pub(super) fn select_agent(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = Mode::Agents;
        self.agent_drafts
            .insert(text(&self.agent, "id"), self.agent_value(cx));
        // A catalog and its note editors belong to the agent they were read for.
        self.catalog = None;
        self.catalog_key = None;
        if let Some(agent) = self.agent_drafts.get(id).cloned().or_else(|| {
            items(&self.snapshot, "agents")
                .into_iter()
                .find(|agent| text(agent, "id") == id)
        }) {
            self.agent = agent;
            self.catalog = None;
            self.catalog_key = None;
            self.verification = None;
            self.candidates.clear();
            self.bind_agent(window, cx);
        }
        self.removal = None;
        self.error = None;
        cx.notify();
    }
    pub(super) fn show_agents(&mut self, cx: &mut Context<Self>) {
        self.mode = Mode::Agents;
        cx.notify();
    }
    pub(super) fn show_hosts(&mut self, cx: &mut Context<Self>) {
        self.mode = Mode::Hosts;
        cx.notify();
    }
    fn select_host(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(host) = self.host_value(cx) {
            self.host_drafts.insert(text(&self.host, "id"), host);
        }
        if let Some(host) = self.host_drafts.get(id).cloned().or_else(|| {
            items(&self.snapshot, "hosts")
                .into_iter()
                .find(|host| text(host, "id") == id)
        }) {
            self.host = host;
            self.probe = None;
            self.bind_host(window, cx);
        }
        self.error = None;
        cx.notify();
    }
    fn invoke(
        &mut self,
        command: &'static str,
        args: Value,
        response: Response,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        self.notice = None;
        let service = self.service.clone();
        let task = cx
            .background_executor()
            .spawn(async move { service.invoke(command, args) });
        cx.spawn(async move |view,cx| {let result=task.await;let _=view.update(cx,|pane,cx| {
            pane.busy=false;
            match result {
                Err(error)=>pane.error=Some(error),
                Ok(value)=>match response {
                    Response::AgentDeleted(id)=>{pane.agent_drafts.remove(&id);pane.agent=Value::Null;pane.removal=None;pane.notice=Some("Agent removed using the selected chat handling policy.".into());}
                    Response::AgentSaved(baseline)=>{
                        let id=text(&value,"savedId");
                        if !id.is_empty() {
                            pane.agent_drafts.remove("");
                            pane.agent["id"]=json!(id);
                            pane.agent_drafts.insert(id.clone(),pane.agent.clone());
                            pane.pending_agent_save=Some((id,pane.agent.clone(),baseline));
                        }
                        pane.notice=Some("Agent saved. Existing chats keep their captured runtime configuration.".into());
                    }
                    Response::HostSaved(baseline)=>{
                        let id=text(&value,"savedId");
                        if !id.is_empty() {
                            pane.host_drafts.remove("");
                            pane.host["id"]=json!(id);
                            pane.host_drafts.insert(id.clone(),pane.host.clone());
                            pane.pending_host_save=Some((id,pane.host.clone(),baseline));
                        }
                        pane.notice=Some("Host saved. No credentials were read or copied.".into());
                    }
                    Response::Probe=>pane.probe=Some(value),Response::Accounts=>pane.accounts=value.as_array().cloned().unwrap_or_default(),
                    Response::Discovery=>pane.candidates=value.as_array().cloned().unwrap_or_default(),Response::Verification=>pane.verification=Some(value),
                    Response::Models(key)=>{pane.catalog_key=Some(key);pane.catalog=Some(value);}
                }
            };cx.notify();
        });}).detach();
        cx.notify();
    }
    fn extension_assignments(
        &mut self,
        change: Option<(String, ExtensionAssignmentKind, bool, String)>,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let id = text(&self.agent, "id");
        if id.is_empty() {
            return;
        }
        self.busy = true;
        self.error = None;
        let service = self.service.clone();
        let target = id.clone();
        let task = cx.background_executor().spawn(async move {
            match change {
                Some((entry, kind, assigned, revision)) => service
                    .set_agent_extension_assignment(&target, &entry, kind, assigned, &revision),
                None => service.get_agent_extension_assignments(&target),
            }
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |pane, cx| {
                pane.busy = false;
                if text(&pane.agent, "id") == id {
                    match result {
                        Ok(assignments) => pane.assignments = Some((id, assignments)),
                        Err(error) => pane.error = Some(error),
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn choose_avatar(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        let epoch = self.avatar_epoch;
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose a PNG, JPEG or WebP avatar (up to 2 MiB)".into()),
        });
        cx.spawn(async move |view, cx| {
            let result = match prompt.await {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        Some(
                            cx.background_executor()
                                .spawn(async move {
                                    let file = std::fs::File::open(path)
                                        .map_err(|error| error.to_string())?;
                                    let mut bytes = Vec::new();
                                    file.take(2 * 1024 * 1024 + 1)
                                        .read_to_end(&mut bytes)
                                        .map_err(|error| error.to_string())?;
                                    let (mime, format) = avatar_format(&bytes)?;
                                    let data =
                                        format!("data:{mime};base64,{}", STANDARD.encode(&bytes));
                                    Ok::<_, String>((
                                        data,
                                        Arc::new(Image::from_bytes(format, bytes)),
                                    ))
                                })
                                .await,
                        )
                    } else {
                        None
                    }
                }
                Ok(Ok(None)) => None,
                Ok(Err(error)) => Some(Err(error.to_string())),
                Err(error) => Some(Err(error.to_string())),
            };
            let _ = view.update(cx, |pane, cx| {
                pane.busy = false;
                if pane.avatar_epoch == epoch {
                    match result {
                        Some(Ok((data, image))) => {
                            pane.agent["avatar"] = json!(data);
                            pane.avatar_preview = Some(image);
                        }
                        Some(Err(error)) => pane.error = Some(error),
                        None => {}
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    /// Lazily create one note editor per discovered model of the loaded
    /// catalog. A new scope (provider/host/account switch) starts fresh editors.
    fn ensure_note_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let scope = self.catalog.as_ref().map(|c| text(&c["curation"], "scope")).filter(|s| !s.is_empty());
        if scope != self.note_scope {
            self.note_inputs.clear();
            self.note_scope = scope.clone();
        }
        let (Some(scope), Some(catalog)) = (scope, self.catalog.clone()) else { return };
        for entry in items(&catalog["curation"], "entries") {
            let id = text(&entry, "modelId");
            if self.note_inputs.contains_key(&id) { continue; }
            let note = curation_lookup(&self.agent, &scope, &id).map(|(_, n)| n).unwrap_or_else(|| text(&entry, "note"));
            let input = cx.new(|cx| InputState::new(window, cx));
            input.update(cx, |input, cx| input.set_value(note, window, cx));
            self._changes.push(cx.observe(&input, |_, _, cx| cx.notify()));
            self.note_inputs.insert(id, input);
        }
    }
    fn launch_key(value: &Value) -> String {
        json!({"provider":value["provider"],"hostId":value["hostId"],"cwd":value["cwd"],"codexHome":value["codexHome"],"acp":value["acp"]}).to_string()
    }
    fn persisted_runtime(&self, cx: &App) -> bool {
        let value = self.agent_value(cx);
        let id = text(&value, "id");
        !id.is_empty()
            && items(&self.snapshot, "agents").iter().any(|saved| {
                text(saved, "id") == id && Self::launch_key(saved) == Self::launch_key(&value)
            })
    }
    fn save_agent(&mut self, cx: &mut Context<Self>) {
        let mut value = self.agent_value(cx);
        let parsed = match serde_json::from_value::<Agent>(value.clone()) {
            Ok(agent) => agent,
            Err(error) => {
                self.error = Some(format!("Invalid agent configuration: {error}"));
                cx.notify();
                return;
            }
        };
        if parsed.name.trim().is_empty() {
            self.error = Some("An agent name is required.".into());
            cx.notify();
            return;
        }
        if value["provider"] == "acp" && value["acp"].is_null() {
            self.error = Some("Provide the external executable and literal argument rows.".into());
            cx.notify();
            return;
        }
        if value["internal"] == true {
            value["collaborationEnabled"] = json!(false);
        }
        self.agent = value.clone();
        self.invoke(
            "save_agent",
            json!({"agent":value}),
            Response::AgentSaved(
                items(&self.snapshot, "agents")
                    .into_iter()
                    .find(|row| text(row, "id") == text(&self.agent, "id")),
            ),
            cx,
        );
    }
    fn save_host(&mut self, cx: &mut Context<Self>) {
        match self.host_value(cx) {
            Ok(host) => {
                self.host = host.clone();
                self.invoke(
                    "save_host",
                    json!({"host":host}),
                    Response::HostSaved(
                        items(&self.snapshot, "hosts")
                            .into_iter()
                            .find(|row| text(row, "id") == text(&self.host, "id")),
                    ),
                    cx,
                );
            }
            Err(error) => {
                self.error = Some(error);
                cx.notify();
            }
        }
    }
}
impl Render for AgentHostPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.reconcile_saved_editors(window, cx);
        self.ensure_note_inputs(window, cx);
        let palette = crate::design::palette(&self.snapshot["settings"], window.appearance());
        let stacked = ui::master_detail_compact(self.width_design);
        let measurement_owner = cx.weak_entity();
        let measurement = canvas(
            move |bounds, window, cx| {
                let width = bounds.size.width / px(1.);
                let owner = measurement_owner.clone();
                window.defer(cx, move |_, cx| {
                    let _ = owner.update(cx, |pane, cx| {
                        if (pane.width_design - width).abs() > 1. {
                            pane.width_design = width;
                            cx.notify();
                        }
                    });
                });
            },
            |_, _, _, _| (),
        ).absolute().size_full();
        let mut nav = div()
            .id("agent-host-index")
            .debug_selector(|| "agent-host-index".into())
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .when(!self.embedded, |nav| nav.overflow_y_scroll())
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        ui::button("agents-mode")
                            .compact()
                            .label("Agents")
                            .selected(self.mode == Mode::Agents)
                            .disabled(self.busy)
                            .on_click(cx.listener(|pane, _, _, cx| {
                                pane.mode = Mode::Agents;
                                cx.notify();
                            })),
                    )
                    .child(
                        ui::button("hosts-mode")
                            .compact()
                            .label("Hosts")
                            .selected(self.mode == Mode::Hosts)
                            .disabled(self.busy)
                            .on_click(cx.listener(|pane, _, _, cx| {
                                pane.mode = Mode::Hosts;
                                cx.notify();
                            })),
                    ),
            );
        let records = items(
            &self.snapshot,
            if self.mode == Mode::Agents {
                "agents"
            } else {
                "hosts"
            },
        );
        let choices: Vec<RecordChoice> = records.iter().map(|record| RecordChoice {
            id: text(record, "id").into(),
            label: format!("{}{}", text(record, "name"), if record["internal"] == true { " · internal" } else { "" }).into(),
        }).collect();
        let selected = if self.mode == Mode::Agents { text(&self.agent, "id") } else { text(&self.host, "id") };
        // Refresh the retained native menu only when its data or identity changes.
        if self.record_choices != choices || self.record_selection != selected {
            self.record_choices = choices.clone();
            self.record_selection = selected.clone();
            self.record_select.update(cx, |state, cx| {
                state.set_items(choices.clone(), window, cx);
                state.set_selected_value(&SharedString::from(selected.clone()), window, cx);
            });
        }
        if stacked {
            nav = nav.child(div().debug_selector(|| "agent-host-record-select".into()).child(ui::field(
                if self.mode == Mode::Agents { "Agent" } else { "Host" }, "",
                Select::new(&self.record_select).w_full()
                    .h(ui::control_height(ui::FIELD_HEIGHT, 13.))
                    .line_height(relative(1.25)).px(px(12.)).py(px(8.))
                    .rounded(ui::control_radius(palette))
                    .bg(crate::design::surface_color(palette.fill(1)))
                    .border_color(rgb(palette.hairline(1))).text_size(ui::font(13.))
                    .placeholder(if self.mode == Mode::Agents { "New agent" } else { "New SSH host" })
                    .disabled(self.busy), palette)));
        } else {
            for record in records {
                let id = text(&record, "id");
                let mode = self.mode;
                let is_selected = id == selected;
                let label = format!("{}{}", text(&record, "name"),
                    if record["internal"] == true { " · internal" } else { "" });
                nav = nav.child(ui::button(SharedString::from(format!("record-{id}")))
                    .compact().w_full().justify_start().selected(is_selected)
                    .accessibility_label(label.clone())
                    .child(div().w_full().min_w_0().whitespace_nowrap().text_left().text_ellipsis().child(label))
                    .disabled(self.busy)
                    .on_click(cx.listener(move |pane, _, window, cx| {
                        if mode == Mode::Agents { pane.select_agent(&id, window, cx); }
                        else { pane.select_host(&id, window, cx); }
                    })));
            }
        }
        nav = if stacked {
            nav.w_full().flex_shrink_0()
        } else {
            nav.w(ui::master_detail_index_width(self.width_design)).min_w_0().flex_shrink_0()
                .when(!self.embedded, |nav| nav.h_full())
        };
        nav=nav.child(ui::button("new-record").label(if self.mode==Mode::Agents{"New agent"}else{"New SSH host"}).disabled(self.busy)
            .on_click(cx.listener(|pane,_,window,cx| {
                if pane.mode==Mode::Agents {
                    pane.agent_drafts.insert(text(&pane.agent,"id"),pane.agent_value(cx));
                    let local=items(&pane.snapshot,"hosts").into_iter().find(|host|text(host,"kind")=="local");
                    pane.agent=json!({"id":"","name":"","description":"","instructions":"","avatar":null,"provider":"codex","model":"","hostId":local.as_ref().map(|host|text(host,"id")).unwrap_or_default(),"cwd":"","color":"#3f9d6a","sandbox":"read-only","expertise":[],"responsibilities":[],"skills":[],"collaborationEnabled":true,"terminalExecutionEnabled":false,"codexHome":null,"acp":null,"jevRouting":"inherit","jevDecisionsEnabled":false,"decisionBackend":"inherit","jevModelTiers":{"fast":"","balanced":"","strong":"","frontier":""}});
                    pane.catalog=None;pane.removal=None;pane.bind_agent(window,cx);
                } else {
                    if let Ok(host)=pane.host_value(cx){pane.host_drafts.insert(text(&pane.host,"id"),host);}
                    pane.host=json!({"id":"","name":"","kind":"ssh","address":"","user":"","port":22,"identityFile":"","defaultCwd":"","codexPath":"","claudePath":"","opencodePath":"","hermesPath":""});pane.probe=None;pane.bind_host(window,cx);
                };pane.error=None;cx.notify();
            })));
        let mut form = ui::card(
            if self.mode == Mode::Agents {
                "Agent configuration"
            } else {
                "Host configuration"
            },
            "",
            palette,
        )
        .id("agent-host-form")
        .debug_selector(|| "agent-host-form".into())
        .flex_1()
        .min_h_0()
        .min_w_0()
        .when(!self.embedded, |form| form.overflow_y_scroll())
        .gap(px(ui::FIELD_GAP));
        if let Some(error) = &self.error {
            form = form.child(ui::error(error.clone(), palette));
        }
        if let Some(notice) = &self.notice {
            form = form.child(ui::hint(notice.clone(), palette));
        }
        if self.mode == Mode::Agents {
            if self.agent.is_null() {
                let palette =
                    crate::design::palette(&self.snapshot["settings"], window.appearance());
                let root = if self.embedded && stacked {
                    div().w_full().min_w_0().flex().flex_col().gap(px(16.))
                } else if self.embedded {
                    div().w_full().min_w_0().flex().gap(px(16.))
                } else if stacked {
                    div().size_full().flex().flex_col()
                } else {
                    div().size_full().flex()
                };
                return root.relative().child(measurement).child(nav).child(
                    form.child(
                        div()
                            .p(px(crate::design::space::INSET))
                            .text_size(ui::caption())
                            .text_color(rgb(palette.muted))
                            .child("Choose another agent or create a new agent."),
                    ),
                );
            }
            let draft = self.agent_value(cx);
            let internal = draft["internal"] == true;
            form = form.child(ui::hint("Use Save agent to apply changes to new chats. Existing sessions keep their settings.", palette))
                .child(ui::label("Harness", palette));
            let mut harnesses = ui::segments("Harness", palette).flex_shrink_0();
            let launcher = text(&draft["acp"], "command");
            let active = match draft["provider"].as_str().unwrap_or_default() {
                "acp" => match std::path::Path::new(&launcher).file_name().and_then(|name| name.to_str()) {
                    Some("opencode") => "opencode",
                    Some("hermes") => "hermes",
                    Some("omp") => "omp",
                    Some("freehand") if cfg!(target_os = "linux") => "freehand",
                    Some("mona-acp") => "mona",
                    Some("mcode") => "minimax",
                    Some("agy" | "monitter-agy-acp") => "gemini",
                    _ => "custom",
                },
                provider => provider,
            };
            for (key, provider, label, command, args) in [
                ("codex", "codex", "Codex", None, None),
                ("claude", "claude", "Claude Code", None, None),
                ("opencode", "acp", "OpenCode", Some("opencode"), Some("acp")),
                ("hermes", "acp", "Hermes Agent", Some("hermes"), Some("acp")),
                ("omp", "acp", "OMP (Oh My Pi)", Some("omp"), Some("acp")),
                #[cfg(target_os = "linux")]
                ("freehand", "acp", "Freehand", None, Some("acp")),
                ("mona", "acp", "Mona", Some("mona-acp"), Some("")),
                ("minimax", "acp", "MiniMax", Some("mcode"), Some("acp")),
                (
                    "gemini",
                    "acp",
                    "Gemini",
                    Some("agy"),
                    Some("acp"),
                ),
                (
                    "custom",
                    "acp",
                    "Custom external launcher",
                    Some(""),
                    Some(""),
                ),
            ] {
                harnesses = harnesses.child(
                    ui::segment(key, label, active == key, palette)
                        .disabled(self.busy || (key == "freehand" && !items(&self.snapshot, "hosts").iter().any(|host| host["id"] == draft["hostId"] && host["kind"] == "local")))
                        .on_click(cx.listener(move |pane, _, window, cx| {
                            let executable = if key == "freehand" {
                                let bundled = std::env::current_exe().ok().and_then(|exe| {
                                    Some(exe.parent()?.join("freehand-acp/freehand"))
                                });
                                let Some(path) = bundled.filter(|path| path.is_file()) else {
                                    pane.error = Some("The packaged Freehand launcher is missing.".into());
                                    cx.notify();
                                    return;
                                };
                                path.to_string_lossy().into_owned()
                            } else {
                                command.unwrap_or_default().into()
                            };
                            select_agent_provider(&mut pane.agent, provider);
                            pane.catalog = None;
                            pane.verification = None;
                            pane.candidates.clear();
                            pane.agent_form.set(
                                "acpCommand",
                                executable,
                                window,
                                cx,
                            );
                            pane.agent_form.set(
                                "acpArgs",
                                args.unwrap_or_default().into(),
                                window,
                                cx,
                            );
                            cx.notify();
                        })),
                );
            }
            form = form.child(harnesses);
            for (key, label) in AGENT_FIELDS {
                if *key == "acpCommand" && text(&draft, "provider") != "acp" {
                    continue;
                }
                if *key == "codexHome" && text(&draft, "provider") != "codex" {
                    continue;
                }
                if key.starts_with("tier") {
                    continue;
                }
                form = form.child(ui::field(
                    *label,
                    "",
                    ui::input(self.agent_form.inputs.get(key).unwrap(), palette)
                        .aria_label(*label)
                        .disabled(self.busy || (internal && *key == "name")),
                    palette,
                ));
            }
            form = form.child(ui::label("Saved target host", palette));
            let mut hosts = ui::segments("Saved target host", palette).flex_shrink_0();
            for host in items(&self.snapshot, "hosts") {
                let id = text(&host, "id");
                let label = format!("{} · {}", text(&host, "name"), text(&host, "kind"));
                hosts = hosts.child(
                    ui::segment(SharedString::from(format!("agent-host-{id}")), label, draft["hostId"] == id, palette)
                        .disabled(self.busy)
                        .on_click(cx.listener(move |pane, _, _, cx| {
                            pane.agent["hostId"] = json!(id);
                            pane.catalog = None;
                            pane.verification = None;
                            pane.candidates.clear();
                            cx.notify();
                        })),
                );
            }
            form = form.child(hosts).child(ui::divider(palette)).child(ui::label("Access for new chats", palette));
            let mut access = ui::segments("Access for new chats", palette).flex_shrink_0();
            let provider = text(&draft, "provider");
            let command = text(&draft["acp"], "command").to_lowercase();
            let hermes = provider == "hermes" || command.rsplit('/').next() == Some("hermes");
            let omp = provider == "acp" && command.rsplit(['/', '\\']).next() == Some("omp");
            let gemini = command.contains("gemini")
                || command.rsplit(['/', '\\']).next() == Some("agy")
                || command.contains("monitter-agy-acp")
                || command.contains("antigravity");
            let current = match text(&draft, "sandbox").as_str() {
                "read-only" => "read-only",
                "workspace-write" => "auto-approve-edits",
                "yolo" => "full-access",
                _ => {
                    if provider == "codex" {
                        "read-only"
                    } else {
                        "auto-approve-edits"
                    }
                }
            };
            let choices = crate::composer_footer::permission_choices(&provider, &draft["acp"]);
            for (level, label) in [
                ("read-only", "Read only"),
                (
                    "auto-approve-edits",
                    if provider == "codex" {
                        "Auto-approve edits"
                    } else {
                        "Harness configured"
                    },
                ),
                ("full-access", "Full access"),
            ] {
                let supported = match level {
                    "read-only" => choices.0,
                    "full-access" => choices.2,
                    _ => choices.1,
                };
                let text_label = if supported { label.to_owned() } else { format!("{label} · unavailable") };
                access = access.child(
                    ui::segment(level, text_label, current == level, palette)
                        .disabled(self.busy || !supported)
                        .on_click(cx.listener(move |pane, _, _, cx| {
                            let provider = text(&pane.agent, "provider");
                            pane.agent["sandbox"] = json!(
                                crate::composer_footer::stored_permission_for(&provider, level)
                            );
                            cx.notify();
                        })),
                );
            }
            form = form.child(access);
            if provider == "opencode" {
                form = form.child("OpenCode uses its configured permission policy; read-only and full-access modes are unavailable.");
            }
            if hermes {
                form=form.child("Hermes uses its configured permission policy; read-only and full-access modes are unavailable.");
            }
            if omp {
                form = form.child(
                    "OMP uses its configured tool approval policy. Configure approvals in OMP.",
                );
            }
            if gemini {
                form = form.child("Gemini's lowest supported permission level allows edits.");
            }
            form = form.child(ui::hint("The harness and backend enforce permissions. Routing never grants additional access.", palette));
            if !internal {
                let title = "Auto resume after quota exhaustions";
                let policy = draft["autoResumeAfterQuotaExhaustions"].as_str().unwrap_or("ask");
                let mut control = ui::segments(title, palette).flex_shrink_0();
                for (value, label) in [("no", "No"), ("ask", "Ask each time"), ("always", "Always")] {
                    control = control.child(
                        ui::segment(SharedString::from(format!("quota-policy-{value}")), label, policy == value, palette)
                            .disabled(self.busy)
                            .on_click(cx.listener(move |pane, _, _, cx| {
                                pane.agent["autoResumeAfterQuotaExhaustions"] = json!(value);
                                cx.notify();
                            })),
                    );
                }
                form = form.child(ui::divider(palette)).child(ui::label(title, palette))
                    .child(control)
                    .child(ui::hint("Applies to this agent’s existing and new chats. Monitter can send a continuation when the reported quota resets, even with the chat closed.", palette));
            }
            for (key, label) in [
                ("collaborationEnabled", "Allow collaboration"),
                ("terminalExecutionEnabled", "Allow native terminal requests"),
                ("jevDecisionsEnabled", "Enable System One decision tools"),
            ] {
                let enabled = draft[key] == true;
                form = form.child(ui::row(label, "", palette).child(
                    ui::switch(key)
                        .accessibility_label(label)
                        .checked(enabled)
                        .disabled(self.busy || (internal && key == "collaborationEnabled"))
                        .on_change(cx.listener(move |pane, value: &bool, _, cx| {
                            pane.agent[key] = json!(*value);
                            cx.notify();
                        })),
                ));
            }
            form = form.child(ui::divider(palette))
                .child(ui::label("System One", palette))
                .child(ui::hint("Use the global settings or override them for this agent. For local Laya authentication, set LAYA_API_KEY in Environment & secrets.", palette));
            for (key, title, options) in [
                ("decisionBackend", "Backend", &[("inherit", "Use global setting"), ("type_safe", "TypeSafe"), ("laya", "Local Laya")][..]),
                ("jevRouting", "Routing", &[("inherit", "Use global setting"), ("off", "Off"), ("recommend", "Recommend only"), ("safe_auto", "Safe auto-route")][..]),
            ] {
                let current = text(&draft, key);
                let mut control = ui::segments(title, palette).flex_shrink_0();
                for &(value, label) in options {
                    let selected = current == value || (current.is_empty() && value == "inherit");
                    control = control.child(
                        ui::segment(SharedString::from(format!("agent-{key}-{value}")), label, selected, palette)
                            .disabled(self.busy)
                            .on_click(cx.listener(move |pane, _, _, cx| {
                                pane.agent[key] = json!(value);
                                cx.notify();
                            })),
                    );
                }
                form = form.child(ui::label(title, palette)).child(control);
            }
            if draft["jevRouting"] != "off" {
                for (key, label) in AGENT_FIELDS.iter().filter(|(key, _)| key.starts_with("tier")) {
                    form = form.child(ui::field(*label, "",
                        ui::input(self.agent_form.inputs.get(key).unwrap(), palette)
                            .aria_label(*label).disabled(self.busy), palette));
                }
            }
            form = form.child(ui::divider(palette)).child(ui::label("Instructions and skills", palette));
            for (key, label) in AGENT_TEXT {
                if *key == "acpArgs" && text(&draft, "provider") != "acp" {
                    continue;
                }
                form = form.child(ui::field(
                    *label,
                    "",
                    ui::textarea(self.agent_form.areas.get(key).unwrap(), palette)
                        .aria_label(*label)
                        .h(px(if *key == "instructions" { 140. } else { 80. }))
                        .disabled(self.busy),
                    palette,
                ));
            }
            form = form.child(
                ui::button("choose-avatar")
                    .label("Choose avatar…")
                    .disabled(self.busy)
                    .on_click(cx.listener(|pane, _, _, cx| pane.choose_avatar(cx))),
            );
            if let Some(image) = self.avatar_preview.clone() {
                form = form.child(img(image).w(px(64.)).h(px(64.)));
            }
            if !draft["avatar"].is_null() {
                form = form.child("Avatar is saved with this profile.").child(
                    ui::button("remove-avatar")
                        .compact()
                        .label("Remove avatar")
                        .disabled(self.busy)
                        .on_click(cx.listener(|pane, _, _, cx| {
                            pane.agent["avatar"] = Value::Null;
                            pane.avatar_preview = None;
                            pane.avatar_epoch = pane.avatar_epoch.wrapping_add(1);
                            cx.notify();
                        })),
                );
            }
            if text(&draft, "provider") == "codex" {
                form = form.child(
                    ui::button("codex-accounts")
                        .label("List existing local Codex homes")
                        .disabled(self.busy)
                        .on_click(cx.listener(|pane, _, _, cx| {
                            pane.invoke("list_codex_accounts", json!({}), Response::Accounts, cx)
                        })),
                );
                for account in &self.accounts {
                    let home = text(account, "home");
                    form = form.child(
                        ui::button(SharedString::from(format!("account-{home}")))
                            .compact()
                            .label(format!("{} · {}", text(account, "label"), home))
                            .disabled(self.busy)
                            .on_click(cx.listener(move |pane, _, window, cx| {
                                pane.agent_form.set("codexHome", home.clone(), window, cx);
                                pane.catalog = None;
                                cx.notify();
                            })),
                    );
                }
            }
            if text(&draft, "provider") == "acp" {
                form=form.child("Arguments are literal argv rows, without shell quoting. Use existing sign-in/environment; do not put secrets in arguments.")
                    .child(ui::button("discover-acp").label("Discover installed compatible launchers").disabled(self.busy||text(&draft,"hostId").is_empty())
                        .on_click(cx.listener(|pane,_,_,cx|pane.invoke("discover_acp_agents",json!({"hostId":pane.agent["hostId"]}),Response::Discovery,cx))));
                for (index, candidate) in self.candidates.iter().enumerate() {
                    let launch = candidate["launch"].clone();
                    form = form.child(
                        ui::button(SharedString::from(format!("candidate-{index}")))
                            .label(format!(
                                "{} · {} · detected {}",
                                text(candidate, "name"),
                                text(candidate, "integration"),
                                candidate["detected"]
                            ))
                            .disabled(self.busy)
                            .on_click(cx.listener(move |pane, _, window, cx| {
                                pane.agent_form.set(
                                    "acpCommand",
                                    text(&launch, "command"),
                                    window,
                                    cx,
                                );
                                pane.agent_form
                                    .set("acpArgs", lines(&launch, "args"), window, cx);
                                pane.verification = None;
                                pane.catalog = None;
                                cx.notify();
                            })),
                    );
                }
                form=form.child(ui::button("verify-acp").label("Verify initialize handshake (no model turn)").disabled(self.busy||draft["acp"].is_null())
                    .on_click(cx.listener(|pane,_,_,cx|{let draft=pane.agent_value(cx);pane.invoke("verify_acp_agent",json!({"hostId":draft["hostId"],"launch":draft["acp"]}),Response::Verification,cx);})))
                    .child("Detection/handshake does not prove authentication or a working model turn.");
                if let Some(verified) = &self.verification {
                    form = form.child(format!(
                        "Protocol {} · {} {} · load {} · resume {}",
                        verified["protocolVersion"],
                        text(verified, "agentName"),
                        text(verified, "agentVersion"),
                        verified["loadSession"],
                        verified["resumeSession"]
                    ));
                }
            }
            let persisted = self.persisted_runtime(cx);
            form = form.child(
                ui::button("agent-models")
                    .label("Read saved harness model catalog")
                    .disabled(self.busy || !persisted)
                    .on_click(cx.listener(|pane, _, _, cx| {
                        let draft = pane.agent_value(cx);
                        let key = Self::launch_key(&draft);
                        pane.invoke(
                            "get_model_catalog",
                            json!({"target":{"agentId":draft["id"],"refresh":true,"includeHidden":true}}),
                            Response::Models(key),
                            cx,
                        );
                    })),
            );
            if !persisted {
                form = form.child(
                    "Save changed provider, host, folder, account or launcher settings before reading models.",
                );
            }
            if self.catalog_key.as_ref() == Some(&Self::launch_key(&draft)) {
                if let Some(catalog) = &self.catalog {
                    form = form.child(format!(
                        "Catalog source: {} · {}",
                        text(catalog, "source"),
                        text(catalog, "warning")
                    ));
                    let scope = text(&catalog["curation"], "scope");
                    let entries = items(&catalog["curation"], "entries");
                    if !scope.is_empty() {
                        let enabled_count = entries.iter().filter(|entry| {
                            curation_lookup(&draft, &scope, &text(entry, "modelId")).map(|(enabled, _)| enabled).unwrap_or(entry["enabled"] != false)
                        }).count();
                        form = form.child(format!(
                            "Pickers for this agent show the {enabled_count} of {} discovered models that are checked. Chats keep their active model even if it is hidden.",
                            entries.len()
                        ));
                        if enabled_count == 0 && !entries.is_empty() {
                            form = form.child("No model is checked: pickers will show only each chat's active model until you check one.");
                        }
                    }
                    for model in items(catalog, "models") {
                        let id = text(&model, "id");
                        let saved = entries.iter().find(|entry| text(entry, "modelId") == id);
                        let enabled = curation_lookup(&draft, &scope, &id).map(|(enabled, _)| enabled)
                            .unwrap_or_else(|| saved.map(|entry| entry["enabled"] != false).unwrap_or(true));
                        let is_default = text(&draft, "model") == id;
                        let mut row = div().flex().flex_col().gap(px(4.));
                        if !scope.is_empty() {
                            let (toggle_scope, toggle_id) = (scope.clone(), id.clone());
                            row = row.child(
                                Checkbox::new(SharedString::from(format!("agent-model-enabled-{id}")))
                                    .label(format!("Show {}", text(&model, "name")))
                                    .checked(enabled)
                                    .disabled(self.busy)
                                    .on_change(cx.listener(move |pane, value: &bool, _, cx| {
                                        curation_update(&mut pane.agent, &toggle_scope, &toggle_id, Some(*value), None);
                                        cx.notify();
                                    })),
                            );
                            if let Some(input) = self.note_inputs.get(&id) {
                                row = row.child(ui::field(
                                    "Specialty note (optional)",
                                    "",
                                    ui::input(input, palette).aria_label(format!("Specialty note for {}", text(&model, "name"))).disabled(self.busy),
                                    palette,
                                ));
                            }
                            if is_default && !enabled {
                                row = row.child("This is the agent's default model and is hidden; new chats still start on it.");
                            }
                        }
                        form = form.child(row.child(
                            ui::button(SharedString::from(format!("agent-model-{id}")))
                                .compact()
                                .label(format!(
                                    "Use as default · {} · {}",
                                    text(&model, "name"),
                                    text(&model, "description")
                                ))
                                .disabled(self.busy)
                                .on_click(cx.listener(move |pane, _, window, cx| {
                                    pane.agent_form.set("model", id.clone(), window, cx);
                                    cx.notify();
                                })),
                        ));
                    }
                }
            }
            let saved_id = text(&self.agent, "id");
            if !saved_id.is_empty() && !internal {
                form = form.child(
                    ui::button("refresh-assignments")
                        .label("Refresh extension assignments")
                        .disabled(self.busy)
                        .on_click(
                            cx.listener(|pane, _, _, cx| pane.extension_assignments(None, cx)),
                        ),
                );
                if let Some((agent_id, assignments)) = &self.assignments {
                    if agent_id == &saved_id {
                        if assignments.entries.is_empty() {
                            form = form.child(
                                "No managed extensions are configured in this isolated desktop.",
                            );
                        }
                        for entry in &assignments.entries {
                            let kind = entry.kind.clone();
                            let id = entry.id.clone();
                            let assigned = !entry.assigned;
                            let revision = assignments.revision.clone();
                            form =
                                form.child(
                                    ui::button(SharedString::from(format!(
                                        "extension-{:?}-{id}",
                                        kind
                                    )))
                                    .label(format!(
                                        "{} · {} · {}{}",
                                        entry.name,
                                        match kind {
                                            ExtensionAssignmentKind::Server => "Tool server",
                                            ExtensionAssignmentKind::Skill => "Managed skill",
                                        },
                                        if entry.all_agents {
                                            "All agents"
                                        } else if entry.assigned {
                                            "Assigned"
                                        } else {
                                            "Unassigned"
                                        },
                                        if entry.enabled {
                                            ""
                                        } else {
                                            " · globally disabled"
                                        }
                                    ))
                                    .disabled(self.busy || entry.all_agents)
                                    .on_click(cx.listener(move |pane, _, _, cx| {
                                        pane.extension_assignments(
                                            Some((
                                                id.clone(),
                                                kind.clone(),
                                                assigned,
                                                revision.clone(),
                                            )),
                                            cx,
                                        )
                                    })),
                                );
                        }
                        form=form.child("Assignment changes save immediately through the native owner service. Disabled extensions remain disabled; all-agent skills retain their global scope.");
                    }
                }
            }
            let id = text(&self.agent, "id");
            let mut footer = div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.));
            if !id.is_empty() && !internal {
                footer = footer.child(
                    ui::button("request-agent-removal")
                        .label("Remove agent…")
                        .disabled(self.busy)
                        .on_click(cx.listener(move |pane, _, _, cx| {
                            pane.removal = Some(id.clone());
                            cx.notify();
                        })),
                );
            } else {
                footer = footer.child(div());
            }
            footer = footer.child(
                ui::button("save-agent")
                    .primary()
                    .label(if self.busy {
                        "Working…"
                    } else {
                        "Save agent"
                    })
                    .disabled(self.busy)
                    .on_click(cx.listener(|pane, _, _, cx| pane.save_agent(cx))),
            );
            form = form.child(ui::divider(palette)).child(footer);
            if let Some(id) = self.removal.clone() {
                let count = items(&self.snapshot, "tasks")
                    .iter()
                    .filter(|task| text(task, "agentId") == id)
                    .count();
                let mut removal = div().p_3().border_1().rounded_md().flex().flex_col().gap_2().child(format!("Remove {}? This agent owns {count} chats.", text(&self.agent, "name")))
                    .child("Archive keeps chats readable under Archived chats. Permanent deletion removes chats, transcripts, queued follow-ups and verified native session files where possible. Permanent deletion cannot be undone.");
                for (handling, label) in [
                    ("archive", "Archive chats and remove agent"),
                    ("delete", "Permanently delete chats and agent"),
                ] {
                    let target = id.clone();
                    removal = removal.child(
                        ui::button(handling)
                            .label(label)
                            .disabled(self.busy)
                            .on_click(cx.listener(move |pane, _, _, cx| {
                                pane.invoke(
                                    "delete_agent",
                                    json!({"id":target,"chatHandling":handling}),
                                    Response::AgentDeleted(target.clone()),
                                    cx,
                                );
                            })),
                    );
                }
                removal = removal.child(
                    ui::button("cancel-agent-removal")
                        .label("Cancel")
                        .disabled(self.busy)
                        .on_click(cx.listener(|pane, _, _, cx| {
                            pane.removal = None;
                            cx.notify();
                        })),
                );
                form = form.child(removal);
            }
        } else {
            form=form.child(ui::hint("SSH uses your system credentials and checks host keys. Enter the path to your key, never its contents.", palette));
            let mut connection = ui::segments("Connection type", palette).flex_shrink_0();
            for (kind, label) in [("local", "Local"), ("ssh", "SSH")] {
                connection = connection.child(
                    ui::segment(kind, label, self.host["kind"] == kind, palette)
                        .disabled(self.busy)
                        .on_click(cx.listener(move |pane, _, _, cx| {
                            pane.host["kind"] = json!(kind);
                            pane.probe = None;
                            cx.notify();
                        })),
                );
            }
            form = form.child(ui::label("Connection type", palette)).child(connection);
            for (key, label) in HOST_FIELDS {
                if text(&self.host, "kind") == "local"
                    && ["address", "user", "port", "identityFile"].contains(key)
                {
                    continue;
                }
                form = form.child(ui::field(
                    *label,
                    "",
                    ui::input(self.host_form.inputs.get(key).unwrap(), palette).aria_label(*label).disabled(self.busy),
                    palette,
                ));
            }
            form = form.child(
                ui::button("probe-host")
                    .label("Test connection and check versions")
                    .disabled(self.busy)
                    .on_click(cx.listener(|pane, _, _, cx| match pane.host_value(cx) {
                        Ok(host) => {
                            pane.invoke("probe_host", json!({"host":host}), Response::Probe, cx)
                        }
                        Err(error) => {
                            pane.error = Some(error);
                            cx.notify();
                        }
                    })),
            );
            if let Some(probe) = &self.probe {
                form = form.child(format!(
                    "Probe ok: {} · {}",
                    probe["ok"],
                    text(probe, "message")
                ));
                if let Some(versions) = probe["versions"].as_object() {
                    for (provider, version) in versions {
                        form = form.child(format!(
                            "{}: {}",
                            provider,
                            version.as_str().unwrap_or_default()
                        ));
                    }
                }
            }
            form=form.child(div().flex().justify_end().child(ui::button("save-host").primary().label("Save host").disabled(self.busy).on_click(cx.listener(|pane,_,_,cx|pane.save_host(cx)))))
                .child("A probe/version reports what the host actually returns; it does not prove model authentication. Default local/referenced host deletion is not offered here.");
        }
        let root = if self.embedded && stacked {
            div().w_full().min_w_0().flex().flex_col().gap(px(16.))
        } else if self.embedded {
            div().w_full().min_w_0().flex().gap(px(16.))
        } else if stacked {
            div().size_full().flex().flex_col()
        } else {
            div().size_full().flex()
        };
        root.relative().child(measurement).child(nav)
            .child(if stacked || self.embedded { form } else { form.h_full() })
    }
}

#[cfg(test)]
mod tests {
    use super::{curation_lookup, curation_update, literal_arguments, select_agent_provider};
    use serde_json::json;

    #[::core::prelude::v1::test]
    fn curation_edits_are_scoped_and_keep_other_scopes() {
        let mut agent = json!({"id":"a"});
        assert!(curation_lookup(&agent, "s1", "m").is_none());
        curation_update(&mut agent, "s1", "m", Some(false), None);
        curation_update(&mut agent, "s1", "m", None, Some("  Design   work ".into()));
        curation_update(&mut agent, "s2", "m", None, Some("Review".into()));
        assert_eq!(curation_lookup(&agent, "s1", "m"), Some((false, "Design work".into())));
        assert_eq!(curation_lookup(&agent, "s2", "m"), Some((true, "Review".into())));
        curation_update(&mut agent, "s1", "m", Some(true), Some(String::new()));
        assert_eq!(curation_lookup(&agent, "s1", "m"), Some((true, String::new())));
        assert_eq!(agent["modelCuration"].as_array().unwrap().len(), 2);
    }

    #[::core::prelude::v1::test]
    fn provider_selection_resets_to_valid_default_without_carrying_bypass() {
        for previous in ["read-only", "workspace-write", "harness-configured", "yolo"] {
            for provider in ["codex", "claude", "opencode", "hermes", "acp"] {
                let mut agent = json!({"provider":"codex", "sandbox":previous});
                select_agent_provider(&mut agent, provider);
                let sandbox = agent["sandbox"].as_str().unwrap();
                assert!(monitter_lib::model::valid_sandbox_for_provider(
                    provider, sandbox
                ));
                assert_ne!(sandbox, "yolo");
                assert_eq!(agent["provider"], provider);
            }
        }
    }

    #[::core::prelude::v1::test]
    fn agent_access_choices_match_backend_for_opencode_and_acp_launchers() {
        for (provider, command) in [
            ("codex", ""),
            ("claude", ""),
            ("opencode", ""),
            ("hermes", ""),
            ("acp", "mcode"),
            ("acp", "hermes"),
            ("acp", "omp"),
            ("acp", "monitter-agy-acp"),
            ("acp", "custom"),
        ] {
            let choices =
                crate::composer_footer::permission_choices(provider, &json!({"command":command}));
            for (level, supported) in [
                ("read-only", choices.0),
                ("auto-approve-edits", choices.1),
                ("full-access", choices.2),
            ] {
                if supported {
                    let stored = crate::composer_footer::stored_permission_for(provider, level);
                    assert!(
                        monitter_lib::model::valid_sandbox_for_provider(provider, &stored),
                        "{provider}/{command}/{level}"
                    );
                }
            }
            if provider == "opencode" {
                assert_eq!(choices, (false, true, false));
            }
            if command == "mcode" {
                assert_eq!(choices, (false, true, true));
            }
            if provider != "codex" {
                assert!(!choices.0);
            }
        }
    }

    #[::core::prelude::v1::test]
    fn launcher_arguments_are_literal_rows_not_shell_words() {
        assert_eq!(
            literal_arguments("--path\nfolder with spaces\n$(do-not-execute)\n\"quoted\""),
            [
                "--path",
                "folder with spaces",
                "$(do-not-execute)",
                r#""quoted""#
            ]
        );
    }
    #[::core::prelude::v1::test]
    fn empty_launcher_and_explicit_empty_rows_remain_distinct() {
        assert!(literal_arguments("").is_empty());
        assert_eq!(
            literal_arguments("one\n\nlast\r\n"),
            ["one", "", "last", ""]
        );
    }
}

#[cfg(all(test, feature = "visual-export"))]
mod master_detail_tests {
    use super::*;
    use ::core::prelude::v1::test;
    use gpui_kit::{TestAppContext, VisualTestContext, size};

    fn draw(visual: &mut VisualTestContext) {
        visual.update(|window, cx| window.draw(cx).clear(cx));
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
    }

    #[gpui_kit::test]
    fn master_detail_measures_pane_and_preserves_identity_and_drafts(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let snapshot = json!({"settings":{"theme":"dark"},
            "agents":[{"id":"a","name":"Same","provider":"codex","sandbox":"read-only"},
                      {"id":"b","name":"Same","provider":"codex","sandbox":"read-only"}],
            "hosts":[{"id":"h","name":"Host","kind":"local"}]});
        let mut pane = None;
        let (_, visual) = cx.add_window_view(|window, cx| {
            let entity = cx.new(|cx| {
                let mut pane = AgentHostPane::new(DesktopService::disconnected_for_ui_fixture(), snapshot, window, cx);
                pane.set_embedded(true);
                pane
            });
            pane = Some(entity.clone());
            gpui_kit::component::Root::new(entity, window, cx)
        });
        let pane = pane.unwrap();
        visual.simulate_resize(size(gpui_kit::px(1000.), gpui_kit::px(700.)));
        draw(visual);
        let index = visual.debug_bounds("agent-host-index").expect("wide index");
        let form = visual.debug_bounds("agent-host-form").expect("wide form");
        assert!(index.right() <= form.left());
        assert!(visual.debug_bounds("agent-host-record-select").is_none());
        visual.update(|window, cx| pane.update(cx, |pane, cx| {
            pane.select_agent("a", window, cx);
            pane.agent_form.set("description", "Draft A".into(), window, cx);
        }));
        visual.simulate_resize(size(gpui_kit::px(400.), gpui_kit::px(700.)));
        draw(visual);
        let index = visual.debug_bounds("agent-host-index").expect("compact index");
        let form = visual.debug_bounds("agent-host-form").expect("compact form");
        assert!(index.bottom() <= form.top());
        assert!(visual.debug_bounds("agent-host-record-select").is_some());
        visual.update(|_, cx| {
            let select = pane.read(cx).record_select.clone();
            select.update(cx, |_, cx| cx.emit(SelectEvent::Confirm(Some(SharedString::from("b")))));
        });
        visual.run_until_parked();
        visual.update(|window, cx| pane.update(cx, |pane, cx| {
            assert_eq!(text(&pane.agent, "id"), "b");
            pane.select_agent("a", window, cx);
            assert_eq!(pane.agent_form.read("description", cx), "Draft A");
            pane.mode = Mode::Hosts;
            pane.select_host("h", window, cx);
            cx.notify();
        }));
        draw(visual);
        pane.read_with(visual, |pane, cx| {
            assert_eq!(pane.record_select.read(cx).selected_value().map(|id| id.as_ref()), Some("h"));
            assert_eq!(pane.agent_form.read("description", cx), "Draft A");
        });
    }
}
