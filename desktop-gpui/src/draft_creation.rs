//! Native, draft-first chat creation surface.
//!
//! The pane owns only transient UI state. It never calls `create_task` or
//! `send_message`; pressing Send emits a submission for the shell to execute.
//! The caller should retain this entity across service failures and call
//! `set_error` so the user's selections and message remain in place.
//!
//! The message area is the core chat composer: the same composer surface,
//! editor typography, Enter/send preference, attachment entity and the same
//! model/effort and access-permission popups as a saved chat. Bound to a
//! draft, those popups only change this form's local selection; attachments
//! are registered for the draft's agent/project destination and travel with
//! the first message.
use crate::chat::attachments::{
    AttachmentDestination, AttachmentEvent, AttachmentScope, ChatAttachments,
    valid_attachment_refs,
};
use crate::composer_footer::{self as footer, ModelPopupHost, composer_surface};
use crate::design::{self, ui_scaled_px as px};
use gpui_kit::{
    assets::IconName,
    component::popover::Popover,
    component::{ActiveTheme as _, Disableable, Icon, Sizable, WindowExt as _},
    component::{
        button::*,
        input::{Input, InputEvent, InputState, TextareaState},
    },
    prelude::*,
    *,
};
use monitter_lib::experimental_desktop::{DesktopService, NativeAttachmentDraft};
use serde_json::{Value, json};
use std::{collections::HashMap, rc::Rc};

const MAX_DRAFT_MESSAGE_BYTES: usize = 32 * 1024;
const MAX_DRAFT_TEXT_FIELD_BYTES: usize = 8 * 1024;
const MAX_DRAFT_ID_BYTES: usize = 256;
const MAX_DRAFT_MODEL_CACHES: usize = 64;
const MAX_DRAFT_STATE_BYTES: usize = 128 * 1024;
pub(crate) const MAX_DRAFT_ATTACHMENTS: usize = 32;
/// Below this pane width (design px) the agent/project pickers stack.
const NARROW_DRAFT_WIDTH: f32 = 460.;
/// Below this width the footer collapses the access label to its icon.
const COMPACT_FOOTER_WIDTH: f32 = 520.;
const CUSTOM_FOLDER_ATTACHMENTS: &str = "Attachments are stored in this agent's default folder. Choose a project or clear the custom working folder to attach files.";

fn field(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}
fn picker_matches(label: &str, query: &str) -> bool {
    label.to_lowercase().contains(&query.to_lowercase())
}
fn rows(snapshot: &Value, key: &str) -> Vec<Value> {
    let values = snapshot
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if key == "agents" {
        values
            .into_iter()
            .filter(|agent| agent.get("internal").and_then(Value::as_bool) != Some(true))
            .collect()
    } else {
        values
    }
}
fn suggested_cwd(snapshot: &Value, agent_id: &str, project_id: &str) -> String {
    let agent = rows(snapshot, "agents")
        .into_iter()
        .find(|agent| field(agent, "id") == agent_id);
    let host_id = agent
        .as_ref()
        .map(|agent| field(agent, "hostId"))
        .unwrap_or_default();
    let workspace = rows(snapshot, "projects")
        .into_iter()
        .find(|project| field(project, "id") == project_id)
        .and_then(|project| project.get("workspaces").and_then(Value::as_array).cloned())
        .unwrap_or_default()
        .into_iter()
        .find(|workspace| field(workspace, "hostId") == host_id);
    workspace
        .map(|workspace| field(&workspace, "cwd"))
        .filter(|cwd| !cwd.is_empty())
        .or_else(|| {
            agent
                .as_ref()
                .map(|agent| field(agent, "cwd"))
                .filter(|cwd| !cwd.is_empty())
        })
        .or_else(|| {
            rows(snapshot, "hosts")
                .into_iter()
                .find(|host| field(host, "id") == host_id)
                .map(|host| field(&host, "defaultCwd"))
        })
        .unwrap_or_default()
}

fn agent_permission_inputs(agent: &Value) -> (String, Value) {
    (
        agent["provider"].as_str().unwrap_or("opencode").to_owned(),
        agent.get("acp").cloned().unwrap_or(Value::Null),
    )
}

/// Map a requested sandbox onto what this agent's harness and the backend
/// accept, mirroring the composer's permission capability table.
fn effective_sandbox(agent: &Value, requested: &str) -> String {
    let (provider, acp) = agent_permission_inputs(agent);
    let (read_only, auto_edits, full_access) = footer::permission_choices(&provider, &acp);
    let accepted = |level: &str| match level {
        "read-only" => read_only,
        "auto-approve-edits" => auto_edits,
        _ => full_access,
    };
    let preferred = footer::permission_level(&provider, &acp, requested);
    let level = [preferred, "auto-approve-edits", "full-access", "read-only"]
        .into_iter()
        .find(|level| accepted(*level))
        .unwrap_or("auto-approve-edits");
    footer::stored_permission_for(&provider, level)
}

/// A complete first-turn request. `task_input` follows `create_task`'s
/// `input` contract; `text` is sent to `send_message` only after task creation
/// succeeds. The parent is responsible for ordering those two calls.
#[derive(Clone, Debug)]
pub struct DraftSubmission {
    pub task_input: Value,
    pub text: String,
    /// Set after create_task succeeded but send_message failed. Retries must
    /// reuse this task ID and must never create a second task.
    pub task_id: Option<String>,
    /// Registered attachment IDs for the first message. They stay staged in
    /// the draft until the parent acknowledges a successful send.
    pub attachment_ids: Vec<String>,
}

#[derive(Clone, Debug)]
pub enum DraftCreationEvent {
    /// Form data changed through a user edit or selection. The owner may
    /// debounce a local-only autosave from this signal.
    Changed,
    Send(DraftSubmission),
    Close,
}

impl EventEmitter<DraftCreationEvent> for DraftCreationPane {}

/// Serializable owner-facing snapshot of one unsent chat form. Persistence is
/// intentionally owned by the workspace shell, not this widget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftFormState {
    pub agent_id: String,
    pub project_id: String,
    pub parent_task_id: Option<String>,
    pub title: String,
    pub cwd: String,
    pub message: String,
    pub sandbox: String,
    pub selected_model: String,
    pub selected_effort: Option<String>,
    pub selected_fast_mode: Option<bool>,
    pub model_drafts: HashMap<String, DraftModelSelection>,
    pub created_task_id: Option<String>,
    /// Staged attachment references: registered IDs, display metadata and the
    /// captured host/folder only — never paths, bytes or previews.
    pub attachments: Option<NativeAttachmentDraft>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftModelSelection {
    pub model: String,
    pub effort: Option<String>,
    pub fast_mode: Option<bool>,
}

pub struct DraftCreationPane {
    service: DesktopService,
    snapshot: Rc<Value>,
    agent_id: String,
    project_id: String,
    parent_task_id: Option<String>,
    sandbox: String,
    error: Option<String>,
    events: Vec<DraftCreationEvent>,
    busy: bool,
    created_task_id: Option<String>,
    catalog_key: Option<String>,
    catalog_loading_key: Option<String>,
    catalog_error: Option<String>,
    catalog: Option<Value>,
    selected_model: String,
    selected_effort: Option<String>,
    selected_fast_mode: Option<bool>,
    model_drafts: HashMap<String, (String, Option<String>, Option<bool>)>,
    agent_search: Entity<InputState>,
    project_search: Entity<InputState>,
    picker_open: Option<&'static str>,
    options_open: bool,
    native_session: Entity<InputState>,
    title: Entity<InputState>,
    cwd: Entity<InputState>,
    message: Entity<TextareaState>,
    /// Pane-wide focus, like a chat pane's: the dock tracks it, so focus on
    /// any draft control keeps the pane active. Direct focus goes to `message`.
    focus: FocusHandle,
    attachments: Entity<ChatAttachments>,
    model_menu_open: bool,
    model_menu_open_generation: u64,
    /// Last measured pane width in design pixels; 0 until the first layout.
    pane_width_design: f32,
    chat_family: SharedString,
    typography: Option<String>,
    _input_subscriptions: Vec<Subscription>,
}

impl Focusable for DraftCreationPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn validate_draft_state(state: &DraftFormState, snapshot: &Value) -> Result<(), String> {
    let check_len = |name: &str, value: &str, max: usize| {
        if value.len() > max {
            Err(format!(
                "Saved chat draft {name} exceeds its {max}-byte limit."
            ))
        } else {
            Ok(())
        }
    };

    check_len("agent ID", &state.agent_id, MAX_DRAFT_ID_BYTES)?;
    check_len("project ID", &state.project_id, MAX_DRAFT_ID_BYTES)?;
    check_len("title", &state.title, MAX_DRAFT_TEXT_FIELD_BYTES)?;
    check_len("working folder", &state.cwd, MAX_DRAFT_TEXT_FIELD_BYTES)?;
    check_len("message", &state.message, MAX_DRAFT_MESSAGE_BYTES)?;
    check_len("access mode", &state.sandbox, MAX_DRAFT_ID_BYTES)?;
    check_len("model ID", &state.selected_model, MAX_DRAFT_ID_BYTES)?;
    if let Some(id) = &state.parent_task_id {
        check_len("parent task ID", id, MAX_DRAFT_ID_BYTES)?;
    }
    if let Some(id) = &state.created_task_id {
        check_len("created task ID", id, MAX_DRAFT_ID_BYTES)?;
        if id.is_empty() {
            return Err("Saved chat draft has an empty created task ID.".into());
        }
    }
    if let Some(effort) = &state.selected_effort {
        check_len("reasoning effort", effort, MAX_DRAFT_ID_BYTES)?;
    }
    if state.model_drafts.len() > MAX_DRAFT_MODEL_CACHES {
        return Err("Saved chat draft has too many model selections.".into());
    }
    let attachment_bytes = validate_attachment_refs(state.attachments.as_ref())?;

    let agents = rows(snapshot, "agents");
    let projects = rows(snapshot, "projects");
    if !state.agent_id.is_empty()
        && !agents
            .iter()
            .any(|agent| field(agent, "id") == state.agent_id)
    {
        return Err("Saved chat draft agent is no longer available.".into());
    }
    if !state.project_id.is_empty()
        && !projects
            .iter()
            .any(|project| field(project, "id") == state.project_id)
    {
        return Err("Saved chat draft project is no longer available.".into());
    }
    if let Some(parent_id) = &state.parent_task_id {
        if !snapshot["tasks"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|task| field(task, "id") == *parent_id)
        {
            return Err("Saved chat draft parent is no longer available.".into());
        }
    }
    if let Some(created_id) = &state.created_task_id {
        let task = rows(snapshot, "tasks")
            .into_iter()
            .find(|task| field(task, "id") == *created_id)
            .ok_or_else(|| "Saved chat draft task is no longer available.".to_owned())?;
        if !created_task_matches_draft(&task, state, snapshot) {
            return Err(
                "Saved chat draft task no longer matches its agent, project, or working folder."
                    .into(),
            );
        }
    }

    let mut total_bytes = state.agent_id.len()
        + state.project_id.len()
        + state.parent_task_id.as_deref().unwrap_or_default().len()
        + state.title.len()
        + state.cwd.len()
        + state.message.len()
        + state.sandbox.len()
        + state.selected_model.len()
        + state.selected_effort.as_deref().unwrap_or_default().len()
        + state.created_task_id.as_deref().unwrap_or_default().len()
        + attachment_bytes;
    for (key, selection) in &state.model_drafts {
        check_len("model selection key", key, MAX_DRAFT_ID_BYTES * 2 + 1)?;
        check_len("cached model ID", &selection.model, MAX_DRAFT_ID_BYTES)?;
        if let Some(effort) = &selection.effort {
            check_len("cached reasoning effort", effort, MAX_DRAFT_ID_BYTES)?;
        }
        let known_identity = agents.iter().any(|agent| {
            let agent_id = field(agent, "id");
            key.strip_prefix(&format!("{agent_id}:"))
                .is_some_and(|project_id| {
                    project_id.is_empty()
                        || projects
                            .iter()
                            .any(|project| field(project, "id") == project_id)
                })
        });
        if !known_identity {
            return Err(
                "Saved chat draft contains a model selection for an unknown agent/project.".into(),
            );
        }
        total_bytes += key.len()
            + selection.model.len()
            + selection.effort.as_deref().unwrap_or_default().len();
    }
    if total_bytes > MAX_DRAFT_STATE_BYTES {
        return Err("Saved chat draft exceeds its total size limit.".into());
    }
    Ok(())
}

/// Bound and validate saved attachment references. Returns their byte size.
pub(crate) fn validate_attachment_refs(
    attachments: Option<&NativeAttachmentDraft>,
) -> Result<usize, String> {
    let Some(attachments) = attachments else {
        return Ok(0);
    };
    if attachments.attachments.len() > MAX_DRAFT_ATTACHMENTS {
        return Err(format!(
            "Saved chat draft has more than {MAX_DRAFT_ATTACHMENTS} attachments."
        ));
    }
    if attachments.host_id.len() > MAX_DRAFT_ID_BYTES
        || attachments.cwd.len() > MAX_DRAFT_TEXT_FIELD_BYTES
        || attachments.host_id.is_empty()
        || attachments.cwd.is_empty()
    {
        return Err("Saved chat draft attachment destination is invalid.".into());
    }
    if !valid_attachment_refs(&attachments.attachments) {
        return Err("Saved chat draft attachment references are invalid.".into());
    }
    Ok(attachments.host_id.len()
        + attachments.cwd.len()
        + attachments
            .attachments
            .iter()
            .map(|item| item.id.len() + item.name.len() + item.mime_type.len() + 8)
            .sum::<usize>())
}

fn created_task_matches_draft(task: &Value, state: &DraftFormState, snapshot: &Value) -> bool {
    if field(task, "agentId") != state.agent_id {
        return false;
    }
    let task_project = task
        .get("projectId")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if task_project != state.project_id {
        return false;
    }
    let expected_cwd = if !state.project_id.is_empty() {
        suggested_cwd(snapshot, &state.agent_id, &state.project_id)
    } else if !state.cwd.trim().is_empty() {
        state.cwd.trim().to_owned()
    } else {
        suggested_cwd(snapshot, &state.agent_id, "")
    };
    field(task, "cwd") == expected_cwd
}

impl DraftCreationPane {
    /// Move the retained form's callback ownership before its first frame in a
    /// different host. Values, selections, undo history and submission state
    /// stay in the existing entities; the same helper supports moving back.
    pub(crate) fn rehost_to_window(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let id = cx.entity_id();
        cx.rehost_entity_window(id, window).map_err(|error| error.to_string())?;
        for input in [&self.agent_search, &self.project_search, &self.native_session, &self.title, &self.cwd] {
            input.update(cx, |input, cx| input.rehost_to_window(window, cx))?;
        }
        self.message.update(cx, |input, cx| input.rehost_to_window(window, cx))?;
        cx.rehost_entity_window(self.attachments.entity_id(), window)
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    pub fn new(
        service: DesktopService,
        snapshot: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_global::<crate::chat::composer_buttons_preference::Selection>(|_, cx| cx.notify()).detach();
        let agents = rows(&snapshot, "agents");
        let agent_id = agents
            .first()
            .map(|agent| field(agent, "id"))
            .unwrap_or_default();
        let agent = agents.iter().find(|agent| field(agent, "id") == agent_id);
        let sandbox = agent
            .map(|agent| field(agent, "sandbox"))
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "read-only".into());
        let cwd = cx.new(|cx| InputState::new(window, cx).placeholder("Working folder"));
        cwd.update(cx, |input, cx| {
            input.set_value(suggested_cwd(&snapshot, &agent_id, ""), window, cx)
        });
        let agent_search = cx.new(|cx| InputState::new(window, cx).placeholder("Search agents…"));
        let project_search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search projects…"));
        let native_session =
            cx.new(|cx| InputState::new(window, cx).placeholder("Resume an idle native session"));
        let agent_search_changes =
            cx.subscribe(&agent_search, |_, _, _: &InputEvent, cx| cx.notify());
        let project_search_changes =
            cx.subscribe(&project_search, |_, _, _: &InputEvent, cx| cx.notify());
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("Optional task title"));
        let message = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 12)
                .placeholder("Describe what you want to work on…")
        });
        let title_changes = cx.subscribe(&title, |pane, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                pane.emit_changed(cx);
            }
        });
        let cwd_changes = cx.subscribe(&cwd, |pane, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                pane.sync_attachment_target(cx);
                pane.emit_changed(cx);
            }
        });
        // Enter/secondary-Enter are handled by the root capture action, with
        // the same send-with-Enter preference as a chat composer.
        let message_changes = cx.subscribe(&message, |pane, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                pane.emit_changed(cx);
            }
        });
        let attachments = cx.new(|_| {
            ChatAttachments::for_destination(
                service.clone(),
                AttachmentDestination::Draft {
                    agent_id: agent_id.clone(),
                    project_id: None,
                },
                AttachmentScope {
                    host_id: String::new(),
                    cwd: String::new(),
                },
            )
        });
        let attachment_changes =
            cx.subscribe(&attachments, |pane, _, _: &AttachmentEvent, cx| {
                pane.emit_changed(cx);
                cx.notify();
            });
        let focus = cx.focus_handle();
        let focus_forward = cx.on_focus(&focus, window, |pane, window, cx| {
            pane.message.read(cx).focus_handle(cx).focus(window, cx)
        });
        let mut pane = Self {
            service,
            snapshot: Rc::new(snapshot),
            agent_id,
            project_id: String::new(),
            parent_task_id: None,
            sandbox,
            error: None,
            events: Vec::new(),
            busy: false,
            created_task_id: None,
            catalog_key: None,
            catalog_loading_key: None,
            catalog_error: None,
            catalog: None,
            selected_model: String::new(),
            selected_effort: None,
            selected_fast_mode: None,
            model_drafts: HashMap::new(),
            agent_search,
            project_search,
            native_session,
            picker_open: None,
            options_open: false,
            title,
            cwd,
            message,
            focus,
            attachments,
            model_menu_open: false,
            model_menu_open_generation: 0,
            pane_width_design: 0.,
            chat_family: SharedString::from(design::FONT_SANS),
            typography: None,
            _input_subscriptions: vec![
                title_changes,
                cwd_changes,
                message_changes,
                agent_search_changes,
                project_search_changes,
                attachment_changes,
                focus_forward,
            ],
        };
        pane.sync_attachment_target(cx);
        pane
    }

    fn emit_changed(&mut self, cx: &mut Context<Self>) {
        let event = DraftCreationEvent::Changed;
        self.events.push(event.clone());
        cx.emit(event);
    }

    fn emit_changed_if(&mut self, changed: bool, cx: &mut Context<Self>) {
        if changed {
            self.emit_changed(cx);
        }
    }

    /// Initialize this new form from the exact route context. A parent chat
    /// supplies its agent/project when explicit route values are absent.
    pub fn initialize_context(
        &mut self,
        agent_id: Option<&str>,
        project_id: Option<&str>,
        parent_task_id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.busy || self.created_task_id.is_some() {
            return Err("This draft has already started submission.".into());
        }

        let parent = parent_task_id
            .map(|id| {
                rows(&self.snapshot, "tasks")
                    .into_iter()
                    .find(|task| field(task, "id") == id)
                    .ok_or_else(|| "The parent chat is no longer available.".to_owned())
            })
            .transpose()?;
        let requested_agent_id = agent_id
            .or_else(|| {
                parent
                    .as_ref()
                    .map(|task| task["agentId"].as_str().unwrap_or_default())
            })
            .filter(|id| !id.is_empty())
            .map(str::to_owned);
        if let Some(id) = requested_agent_id.as_deref() {
            if !rows(&self.snapshot, "agents")
                .iter()
                .any(|agent| field(agent, "id") == id)
            {
                return Err("The selected agent is no longer available.".into());
            }
        }
        let next_agent_id = requested_agent_id
            .or_else(|| {
                rows(&self.snapshot, "agents")
                    .first()
                    .map(|agent| field(agent, "id"))
            })
            .unwrap_or_default();
        let selected_agent = rows(&self.snapshot, "agents")
            .into_iter()
            .find(|agent| field(agent, "id") == next_agent_id);
        let next_project_id = project_id
            .or_else(|| parent.as_ref().and_then(|task| task["projectId"].as_str()))
            .unwrap_or_default()
            .to_owned();
        if !next_project_id.is_empty()
            && !rows(&self.snapshot, "projects")
                .iter()
                .any(|project| field(project, "id") == next_project_id)
        {
            return Err("The selected project is no longer available.".into());
        }

        self.save_model_draft();
        self.agent_id = next_agent_id;
        self.project_id = next_project_id;
        self.parent_task_id = parent_task_id.map(str::to_owned);
        self.sandbox = selected_agent
            .as_ref()
            .map(|agent| field(agent, "sandbox"))
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "read-only".into());
        let cwd = suggested_cwd(&self.snapshot, &self.agent_id, &self.project_id);
        self.cwd
            .update(cx, |input, cx| input.set_value(cwd, window, cx));
        self.reset_model_context();
        self.error = None;
        self.sync_attachment_target(cx);
        cx.notify();
        Ok(())
    }

    /// Capture all user-authored form values for the pane owner to persist.
    /// Oversize state fails visibly rather than being truncated.
    pub fn export_state(&self, cx: &App) -> Result<DraftFormState, String> {
        let model_drafts = self
            .model_drafts
            .iter()
            .map(|(key, (model, effort, fast_mode))| {
                (
                    key.clone(),
                    DraftModelSelection {
                        model: model.clone(),
                        effort: effort.clone(),
                        fast_mode: *fast_mode,
                    },
                )
            })
            .collect();
        let state = DraftFormState {
            agent_id: self.agent_id.clone(),
            project_id: self.project_id.clone(),
            parent_task_id: self.parent_task_id.clone(),
            title: self.title.read(cx).value().to_string(),
            cwd: self.cwd.read(cx).value().to_string(),
            message: self.message.read(cx).value().to_string(),
            sandbox: self.sandbox.clone(),
            selected_model: self.selected_model.clone(),
            selected_effort: self.selected_effort.clone(),
            selected_fast_mode: self.selected_fast_mode,
            model_drafts,
            created_task_id: self.created_task_id.clone(),
            attachments: self.attachment_refs(cx),
        };
        validate_draft_state(&state, &self.snapshot)?;
        Ok(state)
    }

    fn attachment_refs(&self, cx: &App) -> Option<NativeAttachmentDraft> {
        Some(self.attachments.read(cx).persistence_snapshot())
            .filter(|refs| !refs.attachments.is_empty())
    }

    /// Restore only a complete, bounded state whose agent/project/parent
    /// identities still exist in the current authoritative snapshot.
    pub fn restore_state(
        &mut self,
        state: DraftFormState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        validate_draft_state(&state, &self.snapshot)?;
        if self.busy {
            return Err("Cannot restore a draft while submission is in progress.".into());
        }

        self.agent_id = state.agent_id;
        self.project_id = state.project_id;
        self.parent_task_id = state.parent_task_id;
        self.sandbox = state.sandbox;
        self.selected_model = state.selected_model;
        self.selected_effort = state.selected_effort;
        self.selected_fast_mode = state.selected_fast_mode;
        self.model_drafts = state
            .model_drafts
            .into_iter()
            .map(|(key, selection)| {
                (
                    key,
                    (selection.model, selection.effort, selection.fast_mode),
                )
            })
            .collect();
        self.created_task_id = state.created_task_id;
        self.title
            .update(cx, |input, cx| input.set_value(state.title, window, cx));
        self.cwd
            .update(cx, |input, cx| input.set_value(state.cwd, window, cx));
        self.message
            .update(cx, |input, cx| input.set_value(state.message, window, cx));
        self.catalog = None;
        self.catalog_key = None;
        self.catalog_loading_key = None;
        self.catalog_error = None;
        self.error = None;
        // Restore staged references only into the identical destination.
        self.sync_attachment_target(cx);
        let restored = self.attachments.update(cx, |attachments, cx| {
            attachments.replace_draft_refs(state.attachments.as_ref(), cx)
        });
        if let Err(error) = restored {
            self.error = Some(error);
        }
        cx.notify();
        Ok(())
    }

    /// Replace available agents and projects after a service snapshot update.
    /// Existing selections are retained while still present.
    pub fn set_snapshot(&mut self, snapshot: Rc<Value>, cx: &mut Context<Self>) {
        let changed = ["agents", "projects", "hosts", "settings", "nativeSessions"]
            .iter().any(|key| self.snapshot[*key] != snapshot[*key])
            || [self.created_task_id.as_ref(), self.parent_task_id.as_ref()].into_iter().flatten().any(|id| {
                let task = |value: &Value| value["tasks"].as_array().into_iter().flatten()
                    .find(|task| task["id"].as_str() == Some(id)).cloned();
                task(&self.snapshot) != task(&snapshot)
            });
        self.snapshot = snapshot;
        if !changed { return; }
        if let Some(created_id) = self.created_task_id.clone() {
            if let Some(task) = rows(&self.snapshot, "tasks")
                .into_iter()
                .find(|task| field(task, "id") == created_id)
            {
                let matches = self
                    .current_draft_state(cx)
                    .is_ok_and(|state| created_task_matches_draft(&task, &state, &self.snapshot));
                if !matches {
                    self.created_task_id = None;
                    self.error = Some(
                        "The created chat does not match this draft. Retry was disabled.".into(),
                    );
                }
            }
        }
        if !rows(&self.snapshot, "agents")
            .iter()
            .any(|agent| field(agent, "id") == self.agent_id)
        {
            self.agent_id = rows(&self.snapshot, "agents")
                .first()
                .map(|agent| field(agent, "id"))
                .unwrap_or_default();
        }
        if !self.project_id.is_empty()
            && !rows(&self.snapshot, "projects")
                .iter()
                .any(|project| field(project, "id") == self.project_id)
        {
            self.project_id.clear();
        }
        self.sync_attachment_target(cx);
        cx.notify();
    }

    /// Select an agent from a sidebar shortcut and refresh the model catalog.
    pub fn select_agent(&mut self, agent_id: String, window: &mut Window, cx: &mut Context<Self>) {
        if !rows(&self.snapshot, "agents")
            .iter()
            .any(|agent| field(agent, "id") == agent_id)
        {
            return;
        }
        let changed = self.agent_id != agent_id;
        if !changed {
            return;
        }
        self.save_model_draft();
        self.agent_id = agent_id;
        self.reset_model_context();
        self.sandbox = self
            .selected_agent()
            .map(|agent| field(&agent, "sandbox"))
            .unwrap_or_default();
        let cwd = suggested_cwd(&self.snapshot, &self.agent_id, &self.project_id);
        self.cwd
            .update(cx, |input, cx| input.set_value(cwd, window, cx));
        self.sync_attachment_target(cx);
        self.error = None;
        self.emit_changed(cx);
        cx.notify();
    }

    /// Link an unsent child draft without creating a task or starting a run.
    /// Existing draft text is never silently reassigned to another parent.
    pub fn set_parent_task(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.busy || self.created_task_id.is_some() {
            return Err("Finish the existing draft before delegating another task.".into());
        }
        if self.parent_task_id.as_deref() != Some(id)
            && !self.message.read(cx).value().trim().is_empty()
        {
            return Err("Your existing unsent draft is preserved. Send or clear it before opening a delegated task.".into());
        }
        let parent = rows(&self.snapshot, "tasks")
            .into_iter()
            .find(|task| field(task, "id") == id)
            .ok_or_else(|| "The parent chat is no longer available.".to_owned())?;
        let changed = self.parent_task_id.as_deref() != Some(id)
            || self.project_id != field(&parent, "projectId")
            || self.cwd.read(cx).value().as_ref() != field(&parent, "cwd");
        self.parent_task_id = Some(id.to_owned());
        self.project_id = field(&parent, "projectId");
        let cwd = field(&parent, "cwd");
        self.cwd
            .update(cx, |input, cx| input.set_value(cwd, window, cx));
        self.sync_attachment_target(cx);
        self.emit_changed_if(changed, cx);
        cx.notify();
        Ok(())
    }

    /// A model selection belongs to one agent/project, never the prior harness.
    /// Reset before any asynchronous catalog read so immediate sends are safe.
    fn reset_model_context(&mut self) {
        let selection = self.model_drafts.get(&self.catalog_identity()).cloned()
            .unwrap_or_else(|| (
                self.selected_agent().map(|agent| field(&agent, "model")).unwrap_or_default(),
                None,
                None,
            ));
        (self.selected_model, self.selected_effort, self.selected_fast_mode) = selection;
        self.catalog = None;
        self.catalog_key = None;
        // Invalidates any response still in flight for the previous agent.
        self.catalog_loading_key = None;
        self.catalog_error = None;
        self.model_menu_open = false;
    }

    fn save_model_draft(&mut self) {
        self.model_drafts.insert(
            self.catalog_identity(),
            (
                self.selected_model.clone(),
                self.selected_effort.clone(),
                self.selected_fast_mode,
            ),
        );
    }

    /// Drain events emitted since the previous call.
    pub fn take_events(&mut self) -> Vec<DraftCreationEvent> {
        std::mem::take(&mut self.events)
    }

    /// Clear or display the result of the parent's create/send operation.
    /// On error, all editor and selection state remains untouched.
    pub fn set_error(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        self.error = error;
        cx.notify();
    }

    /// Lock the form while the parent creates/sends the first turn. The local
    /// guard also prevents a second click before the parent receives the event.
    pub fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.busy = busy;
        cx.notify();
    }

    /// Retain a task created before a failed first message so a retry sends to
    /// that task instead of creating another durable task.
    pub fn set_created_task_id(&mut self, task_id: Option<String>, cx: &mut Context<Self>) {
        let requested = task_id;
        let accepted = requested.clone().filter(|id| {
            id.len() <= MAX_DRAFT_ID_BYTES
                && !id.is_empty()
                && rows(&self.snapshot, "tasks")
                    .into_iter()
                    .find(|task| field(task, "id") == *id)
                    .map_or(true, |task| {
                        self.current_draft_state(cx).is_ok_and(|state| {
                            created_task_matches_draft(&task, &state, &self.snapshot)
                        })
                    })
        });
        let rejected = requested.is_some() && accepted.is_none();
        if self.created_task_id == accepted {
            if rejected {
                self.error =
                    Some("The created chat does not match this draft. Retry was disabled.".into());
                cx.notify();
            }
            return;
        }
        self.created_task_id = accepted;
        if rejected {
            self.error =
                Some("The created chat does not match this draft. Retry was disabled.".into());
        }
        self.sync_attachment_target(cx);
        self.emit_changed(cx);
        cx.notify();
    }

    /// Drop references the parent confirmed were sent with the first message.
    pub fn acknowledge_sent_attachments(&mut self, ids: &[String], cx: &mut Context<Self>) {
        self.attachments
            .update(cx, |attachments, cx| attachments.acknowledge(ids, cx));
    }

    /// The backend destination for staged attachments. Once the task exists,
    /// retries register against it; before that the backend derives the
    /// host/folder from the agent and project. A custom working folder has no
    /// pre-creation destination, so attaching is disabled with a reason.
    fn attachment_target(
        &self,
        cx: &App,
    ) -> (AttachmentDestination, AttachmentScope, Option<String>) {
        if let Some(task) = self.created_task_id.as_ref().and_then(|id| {
            rows(&self.snapshot, "tasks")
                .into_iter()
                .find(|task| field(task, "id") == *id)
        }) {
            return (
                AttachmentDestination::Task(field(&task, "id")),
                AttachmentScope {
                    host_id: field(&task, "hostId"),
                    cwd: field(&task, "cwd"),
                },
                None,
            );
        }
        let destination = AttachmentDestination::Draft {
            agent_id: self.agent_id.clone(),
            project_id: (!self.project_id.is_empty()).then(|| self.project_id.clone()),
        };
        let Some(agent) = self.selected_agent() else {
            return (
                destination,
                AttachmentScope {
                    host_id: String::new(),
                    cwd: String::new(),
                },
                None,
            );
        };
        let host_id = field(&agent, "hostId");
        let derived = suggested_cwd(&self.snapshot, &self.agent_id, &self.project_id);
        if self.project_id.is_empty() {
            let custom = self.cwd.read(cx).value().trim().to_owned();
            if !custom.is_empty() && custom != derived {
                return (
                    destination,
                    AttachmentScope { host_id, cwd: custom },
                    Some(CUSTOM_FOLDER_ATTACHMENTS.into()),
                );
            }
        }
        (destination, AttachmentScope { host_id, cwd: derived }, None)
    }

    fn sync_attachment_target(&mut self, cx: &mut Context<Self>) {
        let (destination, scope, unavailable) = self.attachment_target(cx);
        self.attachments.update(cx, |attachments, cx| {
            attachments.set_destination(destination, scope, unavailable, cx)
        });
    }

    fn current_draft_state(&self, cx: &App) -> Result<DraftFormState, String> {
        let model_drafts = self
            .model_drafts
            .iter()
            .map(|(key, (model, effort, fast_mode))| {
                (
                    key.clone(),
                    DraftModelSelection {
                        model: model.clone(),
                        effort: effort.clone(),
                        fast_mode: *fast_mode,
                    },
                )
            })
            .collect();
        Ok(DraftFormState {
            agent_id: self.agent_id.clone(),
            project_id: self.project_id.clone(),
            parent_task_id: self.parent_task_id.clone(),
            title: self.title.read(cx).value().to_string(),
            cwd: self.cwd.read(cx).value().to_string(),
            message: self.message.read(cx).value().to_string(),
            sandbox: self.sandbox.clone(),
            selected_model: self.selected_model.clone(),
            selected_effort: self.selected_effort.clone(),
            selected_fast_mode: self.selected_fast_mode,
            model_drafts,
            created_task_id: None,
            attachments: self.attachment_refs(cx),
        })
    }

    fn selected_agent(&self) -> Option<Value> {
        rows(&self.snapshot, "agents")
            .into_iter()
            .find(|agent| field(agent, "id") == self.agent_id)
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(agent) = self.selected_agent() else {
            self.error = Some("Choose an available agent before sending.".into());
            cx.notify();
            return;
        };
        let text = self.message.read(cx).value().to_string();
        if self.attachments.read(cx).has_draft() && self.attachments.read(cx).pending() {
            self.error = Some("Wait for attachments to finish before sending.".into());
            cx.notify();
            return;
        }
        let attachment_ids = self.attachments.read(cx).ids();
        if text.trim().is_empty() && attachment_ids.is_empty() {
            self.error = Some("Write a message before sending.".into());
            cx.notify();
            return;
        }
        let project_id = (!self.project_id.is_empty()).then(|| self.project_id.clone());
        if self.parent_task_id.as_ref().is_some_and(|id| {
            !rows(&self.snapshot, "tasks")
                .iter()
                .any(|task| field(task, "id") == *id)
        }) {
            self.error = Some(
                "The parent chat is no longer available. Remove the parent link before sending."
                    .into(),
            );
            cx.notify();
            return;
        }
        let cwd = self.cwd.read(cx).value().to_string();
        let title = self.title.read(cx).value().to_string();
        let (chosen_model, selected_effort, selected_fast_mode) = self
            .model_drafts
            .get(&self.catalog_identity())
            .cloned()
            .unwrap_or_else(|| {
                (
                    self.selected_model.clone(),
                    self.selected_effort.clone(),
                    self.selected_fast_mode,
                )
            });
        let model_settings = (!chosen_model.is_empty() || selected_effort.is_some() || selected_fast_mode.is_some()).then(
            || json!({"model": chosen_model, "reasoningEffort": selected_effort, "fastMode": selected_fast_mode}),
        );
        let sandbox = if self.sandbox.is_empty() {
            field(&agent, "sandbox")
        } else {
            self.sandbox.clone()
        };
        let sandbox = effective_sandbox(&agent, &sandbox);
        let working_directory = if project_id.is_some() || cwd.trim().is_empty() {
            Value::Null
        } else {
            json!(cwd.trim())
        };
        let task_input = json!({
            "agentId": self.agent_id,
            "title": if title.trim().is_empty() { "New chat" } else { title.trim() },
            "projectId": project_id,
            "cwd": working_directory,
            "sandbox": sandbox,
            "modelSettings": model_settings,
            "nativeSessionId": if self.native_session.read(cx).value().trim().is_empty() { Value::Null } else { json!(self.native_session.read(cx).value().trim()) },
            "parentTaskId": self.parent_task_id,
            "channelId": Value::Null
        });
        self.error = None;
        let event = DraftCreationEvent::Send(DraftSubmission {
            task_input,
            text,
            task_id: self.created_task_id.clone(),
            attachment_ids,
        });
        self.busy = true;
        self.events.push(event.clone());
        cx.emit(event);
        cx.notify();
    }

    fn catalog_identity(&self) -> String {
        format!("{}:{}", self.agent_id, self.project_id)
    }

    /// Apply a choice from the shared model popup to this draft only. The
    /// choice is validated against the draft's own catalog; no task is written.
    pub(crate) fn apply_model_settings(&mut self, next: Value, cx: &mut Context<Self>) {
        if self.busy || self.created_task_id.is_some() {
            return;
        }
        let Some(next) = footer::validated_model_settings(next, self.catalog.as_ref()) else {
            return;
        };
        let selection = (
            next["model"].as_str().unwrap_or_default().to_owned(),
            next["reasoningEffort"].as_str().map(str::to_owned),
            next["fastMode"].as_bool(),
        );
        if selection
            == (
                self.selected_model.clone(),
                self.selected_effort.clone(),
                self.selected_fast_mode,
            )
        {
            return;
        }
        (self.selected_model, self.selected_effort, self.selected_fast_mode) = selection;
        self.save_model_draft();
        self.emit_changed(cx);
        cx.notify();
    }

    /// Apply a stored sandbox from the shared access popup to this draft only.
    pub(crate) fn set_sandbox(&mut self, sandbox: String, cx: &mut Context<Self>) {
        if self.busy || self.created_task_id.is_some() || self.sandbox == sandbox {
            return;
        }
        self.sandbox = sandbox;
        self.emit_changed(cx);
        cx.notify();
    }

    fn set_model_picker_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.model_menu_open == open {
            return;
        }
        self.model_menu_open = open;
        if open {
            self.model_menu_open_generation = self.model_menu_open_generation.wrapping_add(1);
            self.request_catalog_refresh(true, cx);
        }
        cx.notify();
    }

    fn model_settings(&self) -> Value {
        json!({
            "model": self.selected_model,
            "reasoningEffort": self.selected_effort,
            "fastMode": self.selected_fast_mode,
        })
    }

    fn model_host(cx: &Context<Self>) -> ModelPopupHost {
        let apply = cx.weak_entity();
        let close = apply.clone();
        let refresh = apply.clone();
        ModelPopupHost::new(
            move |next, cx| {
                let _ = apply.update(cx, |pane, cx| pane.apply_model_settings(next, cx));
            },
            move |cx| {
                let _ = close.update(cx, |pane, cx| pane.set_model_picker_open(false, cx));
            },
            move |cx| {
                let _ = refresh.update(cx, |pane, cx| pane.request_catalog_refresh(true, cx));
            },
        )
    }

    fn request_catalog(&mut self, cx: &mut Context<Self>) {
        self.request_catalog_refresh(false, cx);
    }

    fn request_catalog_refresh(&mut self, force: bool, cx: &mut Context<Self>) {
        // Like the chat footer, defer authority reads until the service is
        // ready; a later render requests the catalog once it is.
        if !self.service.workspace_commands_ready() {
            return;
        }
        let Some(agent) = self.selected_agent() else {
            return;
        };
        let key = self.catalog_identity();
        if (!force && self.catalog_key.as_deref() == Some(&key))
            || self.catalog_loading_key.as_deref() == Some(&key)
        {
            return;
        }
        let had_draft = force || self.model_drafts.contains_key(&key);
        if !force {
            if let Some((model, effort, fast)) = self.model_drafts.get(&key).cloned() {
                self.selected_model = model;
                self.selected_effort = effort;
                self.selected_fast_mode = fast;
            }
        }
        let target = json!({"agentId":self.agent_id,"projectId":if self.project_id.is_empty(){Value::Null}else{json!(self.project_id)},"codexHome":agent.get("codexHome").cloned().unwrap_or(Value::Null),"refresh":force});
        let service = self.service.clone();
        self.catalog_loading_key = Some(key.clone());
        self.catalog_error = None;
        if !force { self.catalog = None; }
        let task = cx
            .background_executor()
            .spawn(async move { service.invoke("get_model_catalog", json!({"target":target})) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |view, cx| {
                if view.catalog_identity() != key || view.catalog_loading_key.as_deref() != Some(&key) {
                    return;
                }
                view.catalog_loading_key = None;
                match result {
                    Ok(catalog) => {
                        view.catalog_key = Some(key.clone());
                        if !had_draft {
                            view.selected_model = catalog
                                .get("current")
                                .and_then(|v| v.get("model"))
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_owned();
                            view.selected_effort = catalog
                                .get("current")
                                .and_then(|v| v.get("reasoningEffort"))
                                .and_then(Value::as_str)
                                .map(str::to_owned);
                            view.selected_fast_mode = catalog
                                .get("current")
                                .and_then(|v| v.get("fastMode"))
                                .and_then(Value::as_bool);
                            view.model_drafts.insert(
                                key.clone(),
                                (
                                    view.selected_model.clone(),
                                    view.selected_effort.clone(),
                                    view.selected_fast_mode,
                                ),
                            );
                        }
                        view.catalog = Some(catalog);
                    }
                    Err(error) => {
                        // Remember the failed identity: renders must not
                        // re-request it in a loop. Opening the model popup
                        // or its refresh button retries explicitly.
                        view.catalog_key = Some(key.clone());
                        view.catalog_error = Some(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl DraftCreationPane {
    fn browse_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose working folder".into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Ok(Some(paths))) = prompt.await {
                if let Some(path) = paths.first() {
                    let path = path.to_string_lossy().to_string();
                    let _ = view.update_in(cx, |pane, window, cx| {
                        if !pane.busy && pane.created_task_id.is_none() {
                            pane.cwd
                                .update(cx, |input, cx| input.set_value(path, window, cx));
                            pane.sync_attachment_target(cx);
                            pane.emit_changed(cx);
                        }
                    });
                }
            }
        })
        .detach();
    }

    fn palette(&self, window: &Window) -> design::Palette {
        design::palette(&self.snapshot["settings"], window.appearance())
    }

    fn font_ratio(&self) -> f32 {
        self.snapshot["settings"]["interfaceFontSize"]
            .as_f64()
            .unwrap_or(14.)
            .clamp(8., 32.) as f32
            / 14.
    }

    /// Resolve the chat body family once per settings/font-catalog revision,
    /// matching the chat composer's typography.
    fn composer_typography(&mut self, cx: &App) -> (SharedString, f32, FontWeight, f32) {
        let (requested, size, weight, line_height) =
            composer_surface::typography(&self.snapshot["settings"]);
        let signature = format!(
            "{requested}:{}",
            monitter_gpui_desktop::fonts::catalog_revision(cx)
        );
        if self.typography.as_ref() != Some(&signature) {
            self.chat_family =
                monitter_gpui_desktop::fonts::resolve_family(&requested, design::FONT_SANS, cx);
            self.typography = Some(signature);
        }
        (self.chat_family.clone(), size, weight, line_height)
    }

    fn quiet_button(
        id: impl Into<ElementId>,
        palette: design::Palette,
        cx: &App,
    ) -> Button {
        Button::new(id)
            .small()
            .compact()
            .rounded(design::control_radius())
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(rgba(0x00000000).into())
                    .foreground(rgb(palette.muted).into())
                    .hover(design::surface_color(palette.soft).into())
                    .active(design::surface_color(palette.soft).into()),
            )
    }

    fn field_label(text: &'static str, palette: design::Palette, ratio: f32) -> Div {
        div()
            .text_size(px(11. * ratio))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(palette.muted))
            .child(text)
    }

    fn picker_trigger(
        &self,
        kind: &'static str,
        label: String,
        palette: design::Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = cx.entity();
        let opener = owner.clone();
        let ratio = self.font_ratio();
        let trigger = Button::new(SharedString::from(format!("draft-{kind}-trigger")))
            .w_full()
            .min_w_0()
            .h(px(design::COMPOSER_CONTROL_SIZE))
            .px(px(design::space::INSET))
            .rounded(design::control_radius())
            .border_1()
            .border_color(design::composer_border_color(palette))
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(design::surface_color(palette.card).into())
                    .foreground(rgb(palette.ink).into())
                    .hover(design::surface_color(palette.soft).into())
                    .active(design::surface_color(palette.soft).into()),
            )
            .accessibility_label(format!(
                "{}: {label}",
                if kind == "agent" { "Agent" } else { "Project" }
            ))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(design::space::TIGHT))
                    .child(
                        Icon::new(if kind == "agent" { IconName::Bot } else { IconName::Folder })
                            .with_size(px(design::ICON_SIZE_SM))
                            .text_color(rgb(palette.muted)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.5 * ratio))
                            .child(label),
                    )
                    .child(
                        Icon::new(IconName::ChevronDown)
                            .with_size(px(design::ICON_SIZE_XS))
                            .text_color(rgb(palette.muted)),
                    ),
            )
            .disabled(self.busy || self.created_task_id.is_some());
        let search_focus = if kind == "agent" {
            self.agent_search.read(cx).focus_handle(cx)
        } else {
            self.project_search.read(cx).focus_handle(cx)
        };
        Popover::new(SharedString::from(format!("draft-{kind}-picker")))
            .anchor(Anchor::TopLeft)
            .overlay_closable(true)
            .track_focus(&search_focus)
            .open(self.picker_open == Some(kind))
            .on_open_change(move |open, window, cx| {
                opener.update(cx, |pane, cx| {
                    pane.picker_open = if *open { Some(kind) } else { None };
                    if *open {
                        let input = if kind == "agent" {
                            &pane.agent_search
                        } else {
                            &pane.project_search
                        };
                        input.read(cx).focus_handle(cx).focus(window, cx);
                    }
                    cx.notify();
                })
            })
            .trigger(trigger)
            .content(move |_, window, cx| {
                owner.update(cx, |pane, cx| pane.render_picker(kind, palette, window, cx))
            })
            .into_any_element()
    }

    fn select_project(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.save_model_draft();
        self.project_id = id;
        self.reset_model_context();
        self.picker_open = None;
        self.message.read(cx).focus_handle(cx).focus(window, cx);
        let cwd = suggested_cwd(&self.snapshot, &self.agent_id, &self.project_id);
        self.cwd
            .update(cx, |input, cx| input.set_value(cwd, window, cx));
        self.sync_attachment_target(cx);
        self.emit_changed(cx);
        cx.notify();
    }

    fn render_picker(
        &mut self,
        kind: &'static str,
        palette: design::Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let search = if kind == "agent" {
            self.agent_search.clone()
        } else {
            self.project_search.clone()
        };
        let query = search.read(cx).value().to_string();
        let ratio = self.font_ratio();
        // Never wider than the window, so narrow panes and windows stay usable.
        let width = (window.viewport_size().width - px(24.)).min(px(300.)).max(px(160.));
        let row = |id: SharedString, label: String, selected: bool, cx: &App| {
            Self::quiet_button(id, palette, cx)
                .w_full()
                .justify_start()
                .px(px(design::space::INSET))
                .py(px(6.))
                .h_auto()
                .when(selected, |button| button.bg(design::surface_color(palette.soft)))
                .accessibility_label(label.clone())
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(design::space::TIGHT))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12. * ratio))
                                .text_color(rgb(palette.ink))
                                .child(label),
                        )
                        .when(selected, |content| {
                            content.child(
                                Icon::new(IconName::Check)
                                    .with_size(px(design::ICON_SIZE_XS))
                                    .text_color(rgb(palette.accent)),
                            )
                        }),
                )
        };
        let mut list = div()
            .id("draft-picker-options")
            .w_full()
            .max_h(px(300.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(2.));
        if kind == "project" {
            list = list.child(
                row(
                    "draft-no-project".into(),
                    "No project".into(),
                    self.project_id.is_empty(),
                    cx,
                )
                .on_click(cx.listener(|pane, _, window, cx| {
                    pane.select_project(String::new(), window, cx)
                })),
            );
        }
        for item in rows(
            &self.snapshot,
            if kind == "agent" { "agents" } else { "projects" },
        ) {
            let id = field(&item, "id");
            let label = field(&item, "name");
            if !picker_matches(&label, &query) {
                continue;
            }
            let selected = if kind == "agent" {
                self.agent_id == id
            } else {
                self.project_id == id
            };
            list = list.child(
                row(
                    SharedString::from(format!("draft-picker-{kind}-{id}")),
                    label,
                    selected,
                    cx,
                )
                .on_click(cx.listener(move |pane, _, window, cx| {
                    if kind == "agent" {
                        pane.select_agent(id.clone(), window, cx);
                        pane.picker_open = Some("project");
                        pane.project_search
                            .read(cx)
                            .focus_handle(cx)
                            .focus(window, cx);
                    } else {
                        pane.select_project(id.clone(), window, cx);
                    }
                })),
            );
        }
        div()
            .w(width)
            .flex()
            .flex_col()
            .gap(px(design::space::TIGHT))
            .p(px(design::space::TIGHT + 3.))
            .font_family(cx.theme().font_family.clone())
            .child(Input::new(&search).small())
            .child(list)
            .into_any_element()
    }

    fn update_pane_width(&mut self, width_design: f32, cx: &mut Context<Self>) {
        if width_design.is_finite()
            && width_design > 0.
            && (self.pane_width_design - width_design).abs() >= 1.
        {
            self.pane_width_design = width_design;
            cx.notify();
        }
    }

    /// Horizontal padding (design px) for the measured pane width.
    fn horizontal_padding(width: f32) -> f32 {
        if width <= 0. || width >= 720. {
            design::space::PAGE
        } else if width >= NARROW_DRAFT_WIDTH {
            design::space::SECTION
        } else {
            design::space::INSET
        }
    }

    fn render_controls(
        &mut self,
        palette: design::Palette,
        content_width: Option<f32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ratio = self.font_ratio();
        let locked = self.busy || self.created_task_id.is_some();
        let agent = self.selected_agent();
        let (provider, acp) = agent
            .as_ref()
            .map(agent_permission_inputs)
            .unwrap_or_else(|| ("opencode".into(), Value::Null));
        let selected = footer::permission_level(&provider, &acp, &self.sandbox);
        let compact = content_width.is_some_and(|width| width < COMPACT_FOOTER_WIDTH);
        let label_width = footer::permission_trigger_width(selected, ratio, window, cx);
        let label_fits = content_width.is_none_or(|width| {
            px(width) >= label_width + px(160. + 2. * design::space::INSET)
        });
        let access = footer::permission_trigger(
            selected,
            &provider,
            &acp,
            false,
            label_fits.then_some(label_width),
            ratio,
            palette,
            if locked {
                "Permissions are fixed once the chat has been created."
            } else {
                "Permissions for the new chat."
            },
            locked || agent.is_none(),
            cx,
        );
        let owner = cx.weak_entity();
        let access = footer::draft_permissions_menu(
            cx.entity_id(),
            &provider,
            &acp,
            &self.sandbox,
            locked,
            ratio,
            move |stored, cx| {
                let _ = owner.update(cx, |pane, cx| pane.set_sandbox(stored, cx));
            },
            access,
        );
        let routing = agent
            .as_ref()
            .and_then(|agent| agent["jevRouting"].as_str())
            .unwrap_or("inherit");
        let routing = if routing == "inherit" {
            self.snapshot["settings"]["systemOneRouting"]
                .as_str()
                .unwrap_or("off")
        } else {
            routing
        };
        let settings = self.model_settings();
        let trigger_state = footer::model_trigger_state(self.catalog.as_ref(), &settings);
        let loading = self.catalog_loading_key.as_deref() == Some(&self.catalog_identity());
        let model = footer::model_trigger(
            &trigger_state,
            routing != "off",
            loading,
            compact,
            ratio,
            palette,
            if locked {
                "The model is fixed once the chat has been created."
            } else {
                "Choose a model and reasoning effort."
            },
            locked || agent.is_none(),
            cx,
        );
        let opener = cx.weak_entity();
        let model = footer::draft_model_menu(
            footer::DraftModelMenu {
                owner: cx.entity_id(),
                open: self.model_menu_open,
                open_generation: self.model_menu_open_generation,
                font_ratio: ratio,
                catalog: self.catalog.clone(),
                settings,
                loading,
                error: self.catalog_error.clone(),
                disabled: locked,
                provider: Some(provider.clone()),
            },
            Self::model_host(cx),
            move |open, cx| {
                let _ = opener.update(cx, |pane, cx| pane.set_model_picker_open(open, cx));
            },
            model,
        );
        let mut row = div()
            .id("draft-composer-controls")
            .debug_selector(|| "draft-composer-controls".into())
            .w_full()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(design::space::TIGHT))
            .px(px(design::space::TIGHT))
            .pt(px(design::space::TIGHT))
            .font_family(cx.theme().font_family.clone())
            .text_size(px(10. * ratio))
            .text_color(rgb(palette.muted))
            .child(div().flex_shrink_0().child(access));
        if let Some(error) = self.catalog_error.as_ref() {
            row = row.child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_color(rgb(palette.err()))
                    .child(format!("Models unavailable: {error}")),
            );
        }
        row.child(div().min_w_0().max_w_full().child(model))
            .into_any_element()
    }
}

impl Render for DraftCreationPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.request_catalog(cx);
        let palette = self.palette(window);
        let ratio = self.font_ratio();
        self.attachments.update(cx, |attachments, cx| {
            attachments.set_appearance(palette, ratio, cx)
        });
        let width = self.pane_width_design;
        let narrow = width > 0. && width < NARROW_DRAFT_WIDTH;
        let pad_x = Self::horizontal_padding(width);
        let pad_y = if narrow { design::space::GROUP } else { design::space::PAGE };
        let content_width =
            (width > 0.).then(|| (width - pad_x * 2.).min(design::CHAT_MAX_WIDTH).max(0.));
        let locked = self.busy || self.created_task_id.is_some();
        let agent_name = self
            .selected_agent()
            .map(|a| field(&a, "name"))
            .unwrap_or_else(|| "Choose an agent".into());
        let project_name = rows(&self.snapshot, "projects")
            .iter()
            .find(|p| field(p, "id") == self.project_id)
            .map(|p| field(p, "name"))
            .unwrap_or_else(|| "No project".into());
        let agent_choices = self.picker_trigger("agent", agent_name, palette, cx);
        let project_choices = self.picker_trigger("project", project_name, palette, cx);
        let measurement_owner = cx.weak_entity();
        let measurement = canvas(
            move |bounds, window, cx| {
                let width_design = bounds.size.width / px(1.);
                let owner = measurement_owner.clone();
                window.defer(cx, move |_, cx| {
                    let _ = owner.update(cx, |pane, cx| pane.update_pane_width(width_design, cx));
                });
            },
            |_, _, _, _| (),
        )
        .absolute()
        .size_full();
        let attachments = self.attachments.clone();
        let drop_attachments = self.attachments.clone();
        let root = div()
            .id("native-chat-draft")
            .debug_selector(|| "native-chat-draft".into())
            .key_context("MonitterChat")
            .track_focus(&self.focus)
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .overflow_x_hidden()
            .px(px(pad_x))
            .py(px(pad_y))
            .font_family(cx.theme().font_family.clone())
            .text_size(px(13. * ratio))
            .text_color(rgb(palette.ink))
            .can_drop(move |value, _, cx| {
                value.is::<ExternalPaths>() && drop_attachments.read(cx).can_choose()
            })
            .on_drop(cx.listener(|pane, paths: &ExternalPaths, _, cx| {
                if !pane.busy {
                    pane.attachments.update(cx, |attachments, cx| {
                        attachments.attach_paths(paths.paths().to_vec(), cx)
                    });
                }
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(
                |pane, action: &gpui_kit::component::input::Enter, window, cx| {
                    if !action.shift
                        && !window.has_active_dialog(cx)
                        && pane.message.read(cx).focus_handle(cx).is_focused(window)
                        && crate::chat::composer_enter_sends(
                            pane.snapshot["settings"]["sendWithEnter"]
                                .as_bool()
                                .unwrap_or(false),
                            action.secondary,
                            action.shift,
                        )
                    {
                        pane.send(cx);
                        cx.stop_propagation();
                    }
                },
            ))
            .child(measurement);

        let header = div()
            .flex()
            .flex_col()
            .gap(px(design::space::TIGHT))
            .min_w_0()
            .child(
                div()
                    .text_size(px(11. * ratio))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(palette.accent))
                    .child("NEW CHAT"),
            )
            .child(
                div()
                    .text_size(px(if narrow { 19. } else { 24. } * ratio))
                    .line_height(relative(1.25))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(palette.ink))
                    .whitespace_normal()
                    .child("What would you like to work on?"),
            )
            .child(
                div()
                    .text_size(px(12.5 * ratio))
                    .text_color(rgb(palette.muted))
                    .whitespace_normal()
                    .child("Ask a question, explore a project, or describe a change. Your agent starts when you send."),
            );
        let picker = |label: &'static str, trigger: AnyElement| {
            div()
                .flex_1()
                .min_w_0()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(design::space::TIGHT))
                .child(Self::field_label(label, palette, ratio))
                .child(trigger)
        };
        let pickers = div()
            .debug_selector(|| "draft-pickers".into())
            .w_full()
            .min_w_0()
            .flex()
            .when(narrow, |row| row.flex_col())
            .gap(px(if narrow { design::space::INSET } else { design::space::GROUP }))
            .child(picker("Agent", agent_choices))
            .child(picker("Project", project_choices));
        let mut content = div()
            .debug_selector(|| "draft-content".into())
            .w_full()
            .min_w_0()
            .max_w(px(design::CHAT_MAX_WIDTH))
            .flex()
            .flex_shrink_0()
            .flex_col()
            .gap(px(if narrow { design::space::INSET } else { design::space::GROUP }))
            .child(header)
            .child(pickers);
        if let Some(parent_id) = self.parent_task_id.clone() {
            let title = rows(&self.snapshot, "tasks")
                .iter()
                .find(|task| field(task, "id") == parent_id)
                .map(|task| field(task, "title"))
                .unwrap_or_else(|| "Unavailable parent chat".into());
            content = content.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(design::space::TIGHT))
                    .px(px(design::space::INSET))
                    .py(px(design::space::TIGHT))
                    .rounded(design::control_radius())
                    .border_1()
                    .border_color(rgb(palette.line))
                    .bg(design::surface_color(palette.soft))
                    .child(
                        Icon::new(IconName::GitFork)
                            .with_size(px(design::ICON_SIZE_SM))
                            .text_color(rgb(palette.muted)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12. * ratio))
                            .child(format!("Delegated from: {title}")),
                    )
                    .child(
                        Self::quiet_button("draft-remove-parent", palette, cx)
                            .icon(Icon::new(IconName::X))
                            .label("Remove link")
                            .accessibility_label("Remove parent link")
                            .disabled(locked)
                            .on_click(cx.listener(|pane, _, _, cx| {
                                pane.parent_task_id = None;
                                pane.emit_changed(cx);
                                cx.notify();
                            })),
                    ),
            );
        }
        if self.project_id.is_empty() {
            let local_host = self.selected_agent().is_some_and(|agent| {
                rows(&self.snapshot, "hosts").iter().any(|host| {
                    field(host, "id") == field(&agent, "hostId") && field(host, "kind") == "local"
                })
            });
            content = content.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(design::space::TIGHT))
                    .child(Self::field_label("Working folder", palette, ratio))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(design::space::TIGHT))
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&self.cwd)
                                        .small()
                                        .text_size(px(12.5 * ratio))
                                        .disabled(locked),
                                ),
                            )
                            .when(local_host, |row| {
                                row.child(
                                    Self::quiet_button("draft-browse-folder", palette, cx)
                                        .flex_shrink_0()
                                        .icon(Icon::new(IconName::Folder))
                                        .when(!narrow, |button| button.label("Browse…"))
                                        .accessibility_label("Browse working folder")
                                        .tooltip("Browse working folder")
                                        .disabled(locked)
                                        .on_click(cx.listener(|pane, _, window, cx| {
                                            pane.browse_folder(window, cx)
                                        })),
                                )
                            }),
                    ),
            );
        }

        // Core composer surface: same frame, editor, attachment strip and
        // controls as a chat pane's composer.
        let (family, size, weight, line_height) = self.composer_typography(cx);
        let focused = self.message.read(cx).focus_handle(cx).is_focused(window);
        let composer_color = composer_surface::color(palette, self.busy, focused);
        let attachments_pending = self.attachments.read(cx).pending();
        let paste_target = self.attachments.clone();
        let busy = self.busy;
        let composer = composer_surface::frame(
            div()
                .debug_selector(|| "draft-composer".into())
                .w_full()
                .min_w_0()
                .relative(),
            palette,
            composer_color,
        )
        .child(attachments)
        .child(
            composer_surface::input_row()
                .w_full()
                .when(!crate::chat::composer_buttons_preference::enabled(), |row| row.child(
                    composer_surface::attach_button(
                        "draft-choose-attachments",
                        attachments_pending && self.attachments.read(cx).has_draft(),
                        busy || !self.attachments.read(cx).can_choose(),
                    )
                    .on_click(cx.listener(|pane, _, _, cx| {
                        pane.attachments
                            .update(cx, |attachments, cx| attachments.choose(cx))
                    })),
                ))
                .child(
                    composer_surface::editor(&self.message, family, weight, size, line_height, busy)
                        .on_paste(move |item, _, cx| {
                            !busy
                                && paste_target
                                    .update(cx, |attachments, cx| attachments.paste(item, cx))
                        }),
                )
                .when(!crate::chat::composer_buttons_preference::enabled(), |row| row.child(
                    composer_surface::send_button(
                        "draft-send",
                        palette,
                        busy,
                        busy
                            || self.selected_agent().is_none()
                            || (attachments_pending && self.attachments.read(cx).has_draft()),
                    )
                    .on_click(cx.listener(|pane, _, _, cx| pane.send(cx))),
                )),
        );
        let controls = self.render_controls(palette, content_width, window, cx);
        let mut composer_group = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .child(composer)
            .child(controls);
        if let Some(reason) = self.attachments.read(cx).unavailable_reason() {
            composer_group = composer_group.child(
                div()
                    .px(px(design::space::TIGHT))
                    .pt(px(design::space::TIGHT))
                    .text_size(px(11. * ratio))
                    .text_color(rgb(palette.muted))
                    .whitespace_normal()
                    .child(reason.to_owned()),
            );
        }
        content = content.child(composer_group);

        let mut suggestions = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_wrap()
            .gap(px(design::space::TIGHT));
        for (id, label, message) in [
            (
                "review",
                "Review this project",
                "Review this project and suggest the next concrete step.",
            ),
            (
                "investigate",
                "Investigate an issue",
                "Investigate the current issue and report what you find.",
            ),
            (
                "plan",
                "Plan work",
                "Plan the implementation before making changes.",
            ),
        ] {
            suggestions = suggestions.child(
                Self::quiet_button(SharedString::from(format!("draft-suggestion-{id}")), palette, cx)
                    .border_1()
                    .border_color(rgb(palette.line))
                    .px(px(design::space::INSET))
                    .text_size(px(11.5 * ratio))
                    .label(label)
                    .disabled(busy)
                    .on_click(cx.listener(move |pane, _, window, cx| {
                        pane.message
                            .update(cx, |input, cx| input.set_value(message, window, cx));
                        pane.message.read(cx).focus_handle(cx).focus(window, cx);
                    })),
            );
        }
        content = content.child(suggestions).child(
            Self::quiet_button("draft-options", palette, cx)
                .icon(Icon::new(if self.options_open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                }))
                .label("Chat options")
                .text_size(px(11.5 * ratio))
                .on_click(cx.listener(|pane, _, _, cx| {
                    pane.options_open = !pane.options_open;
                    cx.notify();
                })),
        );
        if self.options_open {
            content = content.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(design::space::TIGHT))
                    .child(Self::field_label("Task title · optional", palette, ratio))
                    .child(Input::new(&self.title).small().disabled(locked))
                    .child(Self::field_label(
                        "Existing native session ID · optional",
                        palette,
                        ratio,
                    ))
                    .child(Input::new(&self.native_session).small().disabled(locked)),
            );
        }
        if let Some(error) = &self.error {
            content = content.child(
                div()
                    .w_full()
                    .whitespace_normal()
                    .text_size(px(12. * ratio))
                    .text_color(rgb(palette.err()))
                    .child(error.clone()),
            );
        }
        root.child(content)
    }
}

#[cfg(test)]
mod state_tests {
    use super::{DraftFormState, DraftModelSelection, validate_draft_state};
    use serde_json::{Value, json};
    use std::collections::HashMap;

    fn snapshot() -> Value {
        json!({
            "agents": [{"id":"agent-a"}],
            "projects": [{"id":"project-a"}],
            "tasks": [{"id":"parent-a"}]
        })
    }

    fn state() -> DraftFormState {
        DraftFormState {
            agent_id: "agent-a".into(),
            project_id: "project-a".into(),
            parent_task_id: Some("parent-a".into()),
            title: "Title".into(),
            cwd: "/tmp/work".into(),
            message: "unsent prompt".into(),
            sandbox: "workspace-write".into(),
            selected_model: "model-a".into(),
            selected_effort: Some("medium".into()),
            selected_fast_mode: Some(true),
            model_drafts: HashMap::from([(
                "agent-a:project-a".into(),
                DraftModelSelection {
                    model: "model-a".into(),
                    effort: Some("medium".into()),
                    fast_mode: Some(true),
                },
            )]),
            created_task_id: None,
            attachments: None,
        }
    }

    #[::core::prelude::v1::test]
    fn bounded_state_keeps_full_form_and_agent_project_model_cache() {
        let original = state();
        validate_draft_state(&original, &snapshot()).unwrap();
        let roundtrip = original.clone();
        assert_eq!(roundtrip, original);
        assert_eq!(roundtrip.message, "unsent prompt");
        assert_eq!(
            roundtrip.model_drafts["agent-a:project-a"].fast_mode,
            Some(true)
        );
    }

    #[::core::prelude::v1::test]
    fn restore_validation_rejects_unknown_agent_project_and_parent() {
        let mut invalid = state();
        invalid.agent_id = "deleted-agent".into();
        assert!(validate_draft_state(&invalid, &snapshot()).is_err());

        let mut invalid = state();
        invalid.project_id = "deleted-project".into();
        assert!(validate_draft_state(&invalid, &snapshot()).is_err());

        let mut invalid = state();
        invalid.parent_task_id = Some("deleted-parent".into());
        assert!(validate_draft_state(&invalid, &snapshot()).is_err());
    }

    #[::core::prelude::v1::test]
    fn restore_validation_refuses_oversize_or_unknown_model_cache() {
        let mut invalid = state();
        invalid.message = "x".repeat(32 * 1024 + 1);
        assert!(validate_draft_state(&invalid, &snapshot()).is_err());

        let mut invalid = state();
        invalid.model_drafts.insert(
            "missing-agent:project-a".into(),
            DraftModelSelection {
                model: "model-b".into(),
                effort: None,
                fast_mode: None,
            },
        );
        assert!(validate_draft_state(&invalid, &snapshot()).is_err());
    }

    #[::core::prelude::v1::test]
    fn saved_attachment_refs_are_bounded_metadata_only() {
        use monitter_lib::experimental_desktop::{NativeAttachmentDraft, NativeAttachmentRef};
        let mut with_refs = state();
        with_refs.attachments = Some(NativeAttachmentDraft {
            host_id: "local".into(),
            cwd: "/tmp/work".into(),
            attachments: vec![NativeAttachmentRef {
                id: "attachment-a".into(),
                name: "notes.txt".into(),
                mime_type: "text/plain".into(),
                size: 5,
            }],
        });
        validate_draft_state(&with_refs, &snapshot()).unwrap();
        let mut invalid = with_refs.clone();
        invalid.attachments.as_mut().unwrap().attachments[0].name = "a/b".into();
        assert!(validate_draft_state(&invalid, &snapshot()).is_err());
        let mut invalid = with_refs.clone();
        invalid.attachments.as_mut().unwrap().cwd.clear();
        assert!(validate_draft_state(&invalid, &snapshot()).is_err());
        let mut invalid = with_refs;
        let template = invalid.attachments.as_ref().unwrap().attachments[0].clone();
        invalid.attachments.as_mut().unwrap().attachments = (0..=super::MAX_DRAFT_ATTACHMENTS)
            .map(|index| NativeAttachmentRef { id: format!("id-{index}"), ..template.clone() })
            .collect();
        assert!(validate_draft_state(&invalid, &snapshot()).is_err());
    }

    #[::core::prelude::v1::test]
    fn restored_retry_id_must_match_authoritative_task_identity_and_folder() {
        let mut live_snapshot = snapshot();
        live_snapshot["agents"][0]["hostId"] = json!("host-a");
        live_snapshot["agents"][0]["cwd"] = json!("/agent-work");
        live_snapshot["projects"][0]["workspaces"] =
            json!([{"hostId":"host-a","cwd":"/project-work"}]);
        live_snapshot["tasks"].as_array_mut().unwrap().push(json!({
            "id":"created-a", "agentId":"agent-a", "projectId":"project-a", "cwd":"/project-work"
        }));
        let mut saved = state();
        saved.created_task_id = Some("created-a".into());
        validate_draft_state(&saved, &live_snapshot).unwrap();

        live_snapshot["tasks"][1]["agentId"] = json!("other-agent");
        assert!(validate_draft_state(&saved, &live_snapshot).is_err());
        live_snapshot["tasks"][1]["agentId"] = json!("agent-a");
        live_snapshot["tasks"][1]["cwd"] = json!("/wrong-folder");
        assert!(validate_draft_state(&saved, &live_snapshot).is_err());

        let stale = snapshot();
        saved.created_task_id = Some("missing-task".into());
        assert!(validate_draft_state(&saved, &stale).is_err());
    }
}

#[cfg(all(test, feature = "visual-export"))]
mod draft_composer_tests {
    use super::{DraftCreationEvent, DraftCreationPane};
    use gpui_kit::InteractiveElement as _;
    use gpui_kit::{
        AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
        TestAppContext, Window, div, px, size,
    };
    use monitter_lib::experimental_desktop::DesktopService;
    use serde_json::{Value, json};
    use std::rc::Rc;

    fn snapshot() -> Value {
        json!({
            "settings": {"interfaceFontSize": 14},
            "hosts": [{"id":"local","kind":"local","defaultCwd":"/home"}],
            "agents": [{"id":"agent-a","name":"Codex agent with a long display name","hostId":"local","cwd":"/work","provider":"codex","sandbox":"read-only"}],
            "projects": [{"id":"project-a","name":"Project with a deliberately long name","workspaces":[{"hostId":"local","cwd":"/work/project"}]}],
            "tasks": [{"id":"saved-task","agentId":"agent-a","projectId":null,"hostId":"local","cwd":"/work","modelSettings":{"model":"model-a","reasoningEffort":"low","fastMode":false}}]
        })
    }

    fn catalog() -> Value {
        json!({"current":{"model":"model-a"},"models":[
            {"id":"model-a","name":"Model A","supportsFast":true,"reasoningEfforts":[{"id":"low","name":"Low"},{"id":"high","name":"High"}]},
            {"id":"model-b","name":"Model B","reasoningEfforts":[]}
        ]})
    }

    fn sends(pane: &mut DraftCreationPane) -> Vec<super::DraftSubmission> {
        pane.take_events()
            .into_iter()
            .filter_map(|event| match event {
                DraftCreationEvent::Send(submission) => Some(submission),
                _ => None,
            })
            .collect()
    }

    #[gpui_kit::test]
    fn submission_carries_staged_attachment_ids_and_retry_keeps_them(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (pane, visual) = cx.add_window_view(|window, cx| {
            DraftCreationPane::new(DesktopService::disconnected_for_ui_fixture(), snapshot(), window, cx)
        });
        visual.update(|window, cx| {
            pane.update(cx, |pane, cx| {
                pane.message.update(cx, |input, cx| input.set_value("Summarise these", window, cx));
                pane.attachments.update(cx, |attachments, _| {
                    attachments.stage_registered_for_test("attachment-1", "notes.txt");
                    attachments.stage_registered_for_test("attachment-2", "log.txt");
                });
                pane.send(cx);
                let first = sends(pane);
                assert_eq!(first.len(), 1);
                assert_eq!(first[0].attachment_ids, ["attachment-1", "attachment-2"]);
                assert!(first[0].task_id.is_none());
                assert_eq!(first[0].task_input["agentId"], "agent-a");

                // create_task succeeded, send_message failed: the parent keeps
                // the created task; attachments remain staged for the retry.
                pane.set_busy(false, cx);
                let mut live = snapshot();
                live["tasks"].as_array_mut().unwrap().push(json!({
                    "id":"created-task","agentId":"agent-a","projectId":null,"hostId":"local","cwd":"/work"
                }));
                pane.set_snapshot(Rc::new(live), cx);
                pane.set_created_task_id(Some("created-task".into()), cx);
                pane.set_error(Some("send failed".into()), cx);
                assert_eq!(pane.attachments.read(cx).ids(), ["attachment-1", "attachment-2"]);
                pane.send(cx);
                let retry = sends(pane);
                assert_eq!(retry.len(), 1);
                assert_eq!(retry[0].task_id.as_deref(), Some("created-task"));
                assert_eq!(retry[0].attachment_ids, ["attachment-1", "attachment-2"]);

                // Saved form state carries references only.
                let state = pane.export_state(cx).unwrap();
                let refs = state.attachments.expect("attachment refs persisted");
                assert_eq!((refs.host_id.as_str(), refs.cwd.as_str()), ("local", "/work"));
                assert_eq!(refs.attachments.len(), 2);

                pane.acknowledge_sent_attachments(&retry[0].attachment_ids, cx);
                assert!(pane.attachments.read(cx).ids().is_empty());
            });
        });
    }

    #[gpui_kit::test]
    fn attachments_restore_into_same_destination_and_clear_on_custom_folder(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let (pane, visual) = cx.add_window_view(|window, cx| {
            DraftCreationPane::new(DesktopService::disconnected_for_ui_fixture(), snapshot(), window, cx)
        });
        visual.update(|window, cx| {
            pane.update(cx, |pane, cx| {
                pane.attachments.update(cx, |attachments, _| {
                    attachments.stage_registered_for_test("attachment-1", "notes.txt");
                });
                let saved = pane.export_state(cx).unwrap();
                let fresh_state = saved.clone();
                pane.restore_state(fresh_state, window, cx).unwrap();
                assert_eq!(pane.attachments.read(cx).ids(), ["attachment-1"]);
                assert!(pane.error.is_none());

                // A custom folder has no pre-creation backend destination.
                pane.cwd.update(cx, |input, cx| input.set_value("/elsewhere", window, cx));
                pane.sync_attachment_target(cx);
                assert!(pane.attachments.read(cx).ids().is_empty());
                assert!(pane.attachments.read(cx).unavailable_reason().is_some());
                assert!(!pane.attachments.read(cx).can_choose());

                // Restoring refs captured for another folder keeps the text and
                // reports why the files were not restored.
                let mut moved = saved;
                moved.attachments.as_mut().unwrap().cwd = "/other".into();
                pane.restore_state(moved, window, cx).unwrap();
                assert!(pane.attachments.read(cx).ids().is_empty());
                assert!(pane.error.as_deref().is_some_and(|error| error.contains("different")));
            });
        });
    }

    #[gpui_kit::test]
    fn draft_model_choice_updates_only_local_selection(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (pane, visual) = cx.add_window_view(|window, cx| {
            DraftCreationPane::new(DesktopService::disconnected_for_ui_fixture(), snapshot(), window, cx)
        });
        let before = snapshot();
        let host = visual.update(|_, cx| {
            pane.update(cx, |pane, cx| {
                pane.catalog = Some(catalog());
                pane.catalog_key = Some(pane.catalog_identity());
                pane.catalog_loading_key = None;
                pane.take_events();
                DraftCreationPane::model_host(cx)
            })
        });
        visual.update(|_, cx| {
            host.apply(json!({"model":"model-a","reasoningEffort":"high","fastMode":true}), cx);
            // Unsupported effort is rejected, like the task popup.
            host.apply(json!({"model":"model-b","reasoningEffort":"high","fastMode":null}), cx);
        });
        visual.update(|window, cx| {
            pane.update(cx, |pane, cx| {
                assert_eq!(pane.selected_model, "model-a");
                assert_eq!(pane.selected_effort.as_deref(), Some("high"));
                assert_eq!(pane.selected_fast_mode, Some(true));
                assert_eq!(
                    pane.model_drafts.get("agent-a:"),
                    Some(&("model-a".into(), Some("high".into()), Some(true)))
                );
                assert_eq!(
                    pane.snapshot["tasks"], before["tasks"],
                    "no task model settings change"
                );
                let events = pane.take_events();
                assert!(events.iter().all(|event| matches!(event, DraftCreationEvent::Changed)));
                assert!(!events.is_empty());

                pane.set_sandbox("yolo".into(), cx);
                assert_eq!(pane.sandbox, "yolo");
                pane.message.update(cx, |input, cx| input.set_value("hi", window, cx));
                pane.send(cx);
            });
        });
        visual.update(|_, cx| {
            pane.update(cx, |pane, _| {
                let sent = sends(pane);
                let settings = &sent[0].task_input["modelSettings"];
                assert_eq!(settings["model"], "model-a");
                assert_eq!(settings["reasoningEffort"], "high");
                assert_eq!(settings["fastMode"], true);
                assert_eq!(sent[0].task_input["sandbox"], "yolo");
            });
        });
    }

    #[gpui_kit::test]
    fn agent_switch_resets_model_before_catalog_and_restores_scoped_choice(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let mut initial = snapshot();
        initial["agents"].as_array_mut().unwrap().push(json!({
            "id":"minimax","name":"MiniMax","hostId":"local","cwd":"/work",
            "provider":"acp","acp":{"command":"mcode","args":["acp"]},
            "model":"minimax-default","sandbox":"harness-configured"
        }));
        let (pane, visual) = cx.add_window_view(|window, cx| {
            DraftCreationPane::new(DesktopService::disconnected_for_ui_fixture(), initial, window, cx)
        });
        visual.update(|window, cx| {
            pane.update(cx, |pane, cx| {
                pane.catalog = Some(catalog());
                pane.catalog_key = Some(pane.catalog_identity());
                pane.apply_model_settings(json!({"model":"model-a","reasoningEffort":"high","fastMode":true}), cx);
                pane.catalog_loading_key = Some(pane.catalog_identity());
                pane.catalog_error = Some("old provider failure".into());
                pane.model_menu_open = true;
                pane.message.update(cx, |input, cx| input.set_value("Keep this draft", window, cx));

                pane.select_agent("minimax".into(), window, cx);
                assert_eq!(pane.selected_model, "minimax-default");
                assert_eq!(pane.selected_effort, None);
                assert_eq!(pane.selected_fast_mode, None);
                assert!(pane.catalog.is_none());
                assert!(pane.catalog_key.is_none());
                assert!(pane.catalog_loading_key.is_none());
                assert!(pane.catalog_error.is_none());
                assert!(!pane.model_menu_open);
                assert_eq!(pane.message.read(cx).value().as_ref(), "Keep this draft");
                // A callback from the old model popup cannot restore its GPT choice.
                pane.apply_model_settings(json!({"model":"model-a","reasoningEffort":"high","fastMode":true}), cx);
                assert_eq!(pane.selected_model, "minimax-default");
                pane.send(cx);
                let sent = sends(pane);
                assert_eq!(sent.len(), 1);
                assert_eq!(sent[0].task_input["agentId"], "minimax");
                assert_eq!(sent[0].task_input["modelSettings"]["model"], "minimax-default");
                assert!(sent[0].task_input["modelSettings"]["reasoningEffort"].is_null());
                assert!(sent[0].task_input["modelSettings"]["fastMode"].is_null());
                pane.set_busy(false, cx);
                pane.select_agent("agent-a".into(), window, cx);
                assert_eq!(pane.selected_model, "model-a");
                assert_eq!(pane.selected_effort.as_deref(), Some("high"));
                assert_eq!(pane.selected_fast_mode, Some(true));
                // An agent without a configured model uses its harness default,
                // including when its catalog is unavailable at send time.
                let mut updated = (*pane.snapshot).clone();
                updated["agents"][1]["model"] = json!("");
                pane.snapshot = Rc::new(updated);
                pane.model_drafts.remove("minimax:");
                pane.select_agent("minimax".into(), window, cx);
                assert!(pane.selected_model.is_empty());
                pane.send(cx);
                let sent = sends(pane);
                assert_eq!(sent.len(), 1);
                assert!(sent[0].task_input["modelSettings"].is_null());
            });
        });
    }

    struct Narrow {
        pane: Entity<DraftCreationPane>,
        width: f32,
    }
    impl Render for Narrow {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .debug_selector(|| "draft-host".into())
                .w(px(self.width))
                .h(px(900.))
                .child(self.pane.clone())
        }
    }

    #[gpui_kit::test]
    fn narrow_pane_layout_stays_within_width(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let mut retained = None;
        let mut fixture = None;
        let (_, visual) = cx.add_window_view(|window, cx| {
            let pane = cx.new(|cx| {
                DraftCreationPane::new(DesktopService::disconnected_for_ui_fixture(), snapshot(), window, cx)
            });
            pane.update(cx, |pane, cx| {
                pane.parent_task_id = Some("saved-task".into());
                pane.options_open = true;
                pane.attachments.update(cx, |attachments, _| {
                    attachments.stage_registered_for_test("attachment-1", "a-long-attachment-name.txt");
                });
            });
            retained = Some(pane.clone());
            let host = cx.new(|_| Narrow { pane, width: 320. });
            fixture = Some(host.clone());
            gpui_kit::component::Root::new(host, window, cx)
        });
        let pane = retained.unwrap();
        let fixture = fixture.unwrap();
        visual.simulate_resize(size(px(1000.), px(900.)));
        for width in [320., 900.] {
            visual.update(|_, cx| {
                fixture.update(cx, |fixture, cx| {
                    fixture.width = width;
                    cx.notify();
                })
            });
            for _ in 0..3 {
                visual.update(|window, cx| window.draw(cx).clear(cx));
                visual.run_until_parked();
            }
            let host = visual.debug_bounds("draft-host").unwrap();
            let measured = pane.read_with(visual, |pane, _| pane.pane_width_design);
            assert!(measured > 0., "pane width measured");
            for selector in [
                "native-chat-draft",
                "draft-content",
                "draft-pickers",
                "draft-composer",
                "draft-composer-controls",
            ] {
                let bounds = visual
                    .debug_bounds(selector)
                    .unwrap_or_else(|| panic!("{selector} rendered at {width}"));
                assert!(
                    bounds.left() >= host.left() && bounds.right() <= host.right() + px(0.5),
                    "{selector} overflows {width}px host: {bounds:?} vs {host:?}"
                );
            }
            let pickers = visual.debug_bounds("draft-pickers").unwrap();
            let composer = visual.debug_bounds("draft-composer").unwrap();
            if width < 400. {
                assert!(
                    pickers.size.height > composer.size.height * 0.6
                        || pickers.size.height > px(80.),
                    "narrow pickers stack vertically: {pickers:?}"
                );
                assert!(
                    visual.debug_bounds("composer-permission-state-label").is_none(),
                    "narrow footer collapses the access label to its icon"
                );
            } else {
                assert!(pickers.size.height < px(80.), "wide pickers share a row: {pickers:?}");
            }
        }
    }
}

#[cfg(all(test, feature = "visual-export"))]
mod picker_focus_tests {
    use ::core::prelude::v1::test;
    use super::*;
    use gpui_kit::{TestAppContext, component::Root};

    struct PickerFixture(Entity<DraftCreationPane>);

    impl Render for PickerFixture {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let palette = design::palette(&Value::Null, window.appearance());
            let picker = self.0.update(cx, |pane, cx| {
                pane.picker_trigger("agent", "Agent".into(), palette, cx)
            });
            div().size_full().flex().child(div().debug_selector(|| "agent-trigger".into()).child(picker))
        }
    }

    #[gpui_kit::test]
    fn agent_picker_routes_typed_input_to_filter_and_escape_closes(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let mut pane = None;
        let (_, visual) = cx.add_window_view(|window, cx| {
            let draft = cx.new(|cx| DraftCreationPane::new(
                DesktopService::disconnected_for_ui_fixture(),
                json!({"agents":[{"id":"a","name":"Mariner"},{"id":"b","name":"Cobalt"}],"projects":[],"hosts":[]}),
                window, cx,
            ));
            pane = Some(draft.clone());
            let fixture = cx.new(|_| PickerFixture(draft));
            Root::new(fixture, window, cx)
        });
        let pane = pane.unwrap();
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
        let trigger = visual.debug_bounds("agent-trigger").unwrap();
        visual.simulate_click(trigger.center(), Default::default());
        visual.update(|window, cx| window.draw(cx).clear(cx));
        visual.update(|window, cx| {
            assert!(pane.read(cx).agent_search.read(cx).focus_handle(cx).is_focused(window));
        });
        visual.simulate_input("Mari");
        visual.update(|_, cx| {
            let query = pane.read(cx).agent_search.read(cx).value();
            assert_eq!(query, "Mari");
            assert!(picker_matches("Mariner", &query));
            assert!(!picker_matches("Cobalt", &query));
        });
        visual.simulate_keystrokes("escape");
        visual.update(|_, cx| assert_eq!(pane.read(cx).picker_open, None));
    }
}
