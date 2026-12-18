//! Owner project editor and coordination board, backed by the existing service.
use crate::design::ui_scaled_px as px;
use crate::settings::settings_design as ui;
use gpui_kit::{
    component::{
        Disableable, Selectable,
        button::*,
        checkbox::Checkbox,
        input::{InputState, TextareaState},
        select::{Select, SelectEvent, SelectItem, SelectState},
        IndexPath,
    },
    prelude::*,
    *,
};
use monitter_lib::experimental_desktop::{
    DesktopService, ProjectOrchestratorAction, ProjectOrchestratorInput,
};
use serde_json::{Value, json};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
static REQUEST: AtomicU64 = AtomicU64::new(0);
fn text(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_owned()
}
fn items(v: &Value, k: &str) -> Vec<Value> {
    v[k].as_array().cloned().unwrap_or_default()
}

fn worktree_task_metadata(snapshot: &Value) -> Vec<Value> {
    items(snapshot, "tasks")
        .into_iter()
        .filter(|task| task["agentWorktree"].is_object())
        .map(|task| {
            json!({
                "id": task["id"], "projectId": task["projectId"],
                "title": task["title"], "status": task["status"],
                "agentWorktree": task["agentWorktree"]
            })
        })
        .collect()
}

fn workspace_metadata_changed(previous: &Value, snapshot: &Value) -> bool {
    previous["agents"] != snapshot["agents"]
        || previous["projects"] != snapshot["projects"]
        || worktree_task_metadata(previous) != worktree_task_metadata(snapshot)
        || items(previous, "tasks")
            .iter()
            .filter(|t| !text(t, "id").is_empty())
            .map(|t| (text(t, "id"), text(t, "status"), t["archived"].clone()))
            .collect::<Vec<_>>()
            != items(snapshot, "tasks")
                .iter()
                .filter(|t| !text(t, "id").is_empty())
                .map(|t| (text(t, "id"), text(t, "status"), t["archived"].clone()))
                .collect::<Vec<_>>()
        || previous["hosts"] != snapshot["hosts"]
        || previous["projectBoardMessages"] != snapshot["projectBoardMessages"]
        || previous["settings"]["projectBoardEnabled"]
            != snapshot["settings"]["projectBoardEnabled"]
}

#[derive(Clone, PartialEq)]
struct ProjectChoice {
    id: SharedString,
    name: SharedString,
}
impl SelectItem for ProjectChoice {
    type Value = SharedString;
    fn title(&self) -> SharedString { self.name.clone() }
    fn value(&self) -> &SharedString { &self.id }
}
fn project_choices(snapshot: &Value) -> Vec<ProjectChoice> {
    items(snapshot, "projects").iter().map(|p| ProjectChoice {
        id: text(p, "id").into(), name: text(p, "name").into(),
    }).collect()
}

pub enum WorkspaceEvent {
    OpenTask(String),
}

impl EventEmitter<WorkspaceEvent> for WorkspacePane {}

pub struct WorkspacePane {
    service: DesktopService,
    snapshot: Rc<Value>,
    selected: Option<String>,
    width_design: f32,
    project_select: Entity<SelectState<Vec<ProjectChoice>>>,
    project_choices: Vec<ProjectChoice>,
    _project_select_subscription: Subscription,
    name: Entity<InputState>,
    description: Entity<InputState>,
    guidance: Entity<TextareaState>,
    note: Entity<TextareaState>,
    folders: Vec<(String, String, Entity<InputState>)>,
    build_management_enabled: bool,
    agent_worktrees_enabled: bool,
    busy: bool,
    error: Option<String>,
    pending_note: Option<(String, String, String)>,
    posted_note: Option<(String, String)>,
    coordinator: Option<Value>,
    coordinator_loaded: bool,
    coordinator_populate: bool,
    coordinator_busy: bool,
    coordinator_error: Option<String>,
    coordinator_generation: u64,
    coordinator_agent: Option<String>,
    coordinator_model: Entity<InputState>,
    coordinator_mandate: Entity<TextareaState>,
    coordinator_interval: Entity<InputState>,
    coordinator_cycles: Entity<InputState>,
    ideas: Vec<Value>,
    ideas_revision: u64,
    selected_idea: Option<String>,
    idea_title: Entity<InputState>,
    idea_markdown: Entity<TextareaState>,
}
impl WorkspacePane {
    pub fn new(
        service: DesktopService,
        snapshot: Rc<Value>,
        preferred_project: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let folders = items(&snapshot, "hosts")
            .into_iter()
            .map(|h| {
                (
                    text(&h, "id"),
                    text(&h, "name"),
                    cx.new(|cx| {
                        InputState::new(window, cx).placeholder("Workspace folder (optional)")
                    }),
                )
            })
            .collect();
        let choices = project_choices(&snapshot);
        let project_select = cx.new(|cx| SelectState::new(choices.clone(), None, window, cx));
        let project_select_subscription = cx.subscribe_in(&project_select, window,
            |pane, _, event: &SelectEvent<Vec<ProjectChoice>>, window, cx| {
                if !pane.busy { if let SelectEvent::Confirm(Some(id)) = event {
                    if let Some(project) = items(&pane.snapshot, "projects").into_iter()
                        .find(|project| text(project, "id") == id.as_ref()) {
                        pane.select(project, window, cx);
                    }
                }}
            });
        let mut pane = Self {
            service,
            snapshot,
            selected: None,
            width_design: 0.,
            project_select,
            project_choices: choices,
            _project_select_subscription: project_select_subscription,
            name: cx.new(|cx| InputState::new(window, cx).placeholder("Project name")),
            description: cx.new(|cx| InputState::new(window, cx).placeholder("Description")),
            guidance: cx.new(|cx| {
                TextareaState::new(window, cx).placeholder("Optional project coordination guidance")
            }),
            note: cx
                .new(|cx| TextareaState::new(window, cx).placeholder("Post a coordination note…")),
            folders,
            build_management_enabled: false,
            agent_worktrees_enabled: false,
            busy: false,
            error: None,
            pending_note: None,
            posted_note: None,
            coordinator: None,
            coordinator_loaded: false,
            coordinator_populate: false,
            coordinator_busy: false,
            coordinator_error: None,
            coordinator_generation: 0,
            coordinator_agent: None,
            coordinator_model: cx
                .new(|cx| InputState::new(window, cx).placeholder("Use agent default")),
            coordinator_mandate: cx.new(|cx| {
                TextareaState::new(window, cx).placeholder(
                    "Describe the work this coordinator is authorized to plan and delegate",
                )
            }),
            coordinator_interval: cx
                .new(|cx| InputState::new(window, cx).placeholder("Seconds between cycles")),
            coordinator_cycles: cx
                .new(|cx| InputState::new(window, cx).placeholder("Maximum cycles (1–100)")),
            ideas: vec![],
            ideas_revision: 0,
            selected_idea: None,
            idea_title: cx.new(|cx| InputState::new(window, cx).placeholder("A concise idea")),
            idea_markdown: cx.new(|cx| {
                TextareaState::new(window, cx).placeholder("Optional full Markdown document…")
            }),
        };
        if let Some(id) = preferred_project {
            if let Some(project) = items(&pane.snapshot, "projects")
                .into_iter()
                .find(|project| text(project, "id") == id)
            {
                pane.select(project, window, cx);
            }
        }
        pane
    }
    pub fn sync(&mut self, snapshot: Rc<Value>, cx: &mut Context<Self>) {
        let changed = workspace_metadata_changed(&self.snapshot, &snapshot);
        self.snapshot = snapshot;
        if changed {
            cx.notify();
        }
    }
    pub(super) fn select(&mut self, project: Value, window: &mut Window, cx: &mut Context<Self>) {
        let id = text(&project, "id");
        if !id.is_empty() && self.selected.as_deref() == Some(id.as_str()) {
            return;
        }
        self.selected = (!id.is_empty()).then_some(id);
        let selected_index = self.selected.as_ref().and_then(|id| self.project_choices.iter().position(|choice| choice.id.as_ref() == id)).map(IndexPath::new);
        self.project_select.update(cx, |select, cx| select.set_selected_index(selected_index, window, cx));
        self.coordinator_generation = self.coordinator_generation.wrapping_add(1);
        self.coordinator = None;
        self.coordinator_loaded = false;
        self.coordinator_populate = false;
        self.coordinator_busy = false;
        self.coordinator_error = None;
        self.coordinator_agent = None;
        self.coordinator_model
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.coordinator_mandate
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.coordinator_interval
            .update(cx, |s, cx| s.set_value("300", window, cx));
        self.coordinator_cycles
            .update(cx, |s, cx| s.set_value("10", window, cx));
        self.poll_coordinator(cx);
        self.agent_worktrees_enabled = project["agentWorktreesEnabled"].as_bool().unwrap_or(false);
        self.build_management_enabled =
            project["buildManagementEnabled"].as_bool().unwrap_or(false);
        self.name
            .update(cx, |s, cx| s.set_value(text(&project, "name"), window, cx));
        self.description.update(cx, |s, cx| {
            s.set_value(text(&project, "description"), window, cx)
        });
        self.guidance.update(cx, |s, cx| {
            s.set_value(text(&project, "boardGuidanceText"), window, cx)
        });
        self.note.update(cx, |s, cx| s.set_value("", window, cx));
        for (id, _, input) in &self.folders {
            let cwd = items(&project, "workspaces")
                .iter()
                .find(|w| text(w, "hostId") == *id)
                .map(|w| text(w, "cwd"))
                .unwrap_or_default();
            input.update(cx, |s, cx| s.set_value(cwd, window, cx));
        }
        self.pending_note = None;
        self.error = None;
        self.ideas = items(&project, "ideas");
        self.ideas_revision = project["ideasRevision"].as_u64().unwrap_or(0);
        self.selected_idea = None;
        self.idea_title
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.idea_markdown
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }
    fn poll_coordinator(&mut self, cx: &mut Context<Self>) {
        let Some(project_id) = self.selected.clone() else {
            return;
        };
        let generation = self.coordinator_generation;
        let service = self.service.clone();
        cx.spawn(async move |view, cx| {
            loop {
                let service = service.clone();
                let id = project_id.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        service.get_project_orchestrator(id).and_then(|value| {
                            serde_json::to_value(value).map_err(|e| e.to_string())
                        })
                    })
                    .await;
                let keep_going = view
                    .update(cx, |pane, cx| {
                        pane.accept_coordinator_poll(&project_id, generation, result, cx)
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(5))
                    .await;
            }
        })
        .detach();
    }
    fn accept_coordinator_poll(
        &mut self,
        project_id: &str,
        generation: u64,
        result: Result<Value, String>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.coordinator_generation != generation || self.selected.as_deref() != Some(project_id)
        {
            return false;
        }
        if !self.coordinator_busy {
            match result {
                Ok(value) => {
                    if !self.coordinator_loaded {
                        self.coordinator_populate = true;
                        self.coordinator_error = None;
                    }
                    self.coordinator_loaded = true;
                    self.coordinator = (!value.is_null()).then_some(value);
                }
                Err(error) => self.coordinator_error = Some(error),
            }
            cx.notify();
        }
        true
    }
    fn coordinator_request(&mut self, action: Option<&'static str>, cx: &mut Context<Self>) {
        if self.coordinator_busy {
            return;
        }
        let Some(project_id) = self.selected.clone() else {
            return;
        };
        let input = if action.is_none() {
            let Some(agent_id) = self.coordinator_agent.clone() else {
                self.coordinator_error =
                    Some("Choose a collaboration-enabled coordinator agent.".into());
                cx.notify();
                return;
            };
            let mandate = self.coordinator_mandate.read(cx).value().to_string();
            let interval = self
                .coordinator_interval
                .read(cx)
                .value()
                .to_string()
                .parse::<u64>();
            let cycles = self
                .coordinator_cycles
                .read(cx)
                .value()
                .to_string()
                .parse::<u64>();
            if mandate.trim().is_empty()
                || !matches!(&interval, Ok(60..=86400))
                || !matches!(&cycles, Ok(1..=100))
            {
                self.coordinator_error = Some("Enter an authorized mandate, an interval from 60 to 86400 seconds, and 1 to 100 cycles.".into());
                cx.notify();
                return;
            }
            let model = self.coordinator_model.read(cx).value().to_string();
            Some(
                json!({"projectId": project_id, "agentId": agent_id, "modelId": if model.trim().is_empty() { None } else { Some(model.trim()) }, "mandate": mandate, "intervalSeconds": interval.unwrap(), "maxCycles": cycles.unwrap()}),
            )
        } else {
            None
        };
        self.coordinator_busy = true;
        self.coordinator_error = None;
        self.coordinator_generation = self.coordinator_generation.wrapping_add(1);
        let generation = self.coordinator_generation;
        let service = self.service.clone();
        let work = cx.background_executor().spawn(async move {
            let value = if let Some(input) = input {
                let input: ProjectOrchestratorInput =
                    serde_json::from_value(input).map_err(|e| e.to_string())?;
                service.configure_project_orchestrator(input)?
            } else {
                let action: ProjectOrchestratorAction =
                    serde_json::from_value(json!(action.unwrap())).map_err(|e| e.to_string())?;
                service.control_project_orchestrator(project_id, action)?
            };
            serde_json::to_value(value).map_err(|e| e.to_string())
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |pane, cx| {
                if pane.coordinator_generation != generation {
                    return;
                }
                pane.coordinator_busy = false;
                match result {
                    Ok(value) => {
                        pane.coordinator = Some(value);
                        pane.coordinator_loaded = true;
                    }
                    Err(error) => pane.coordinator_error = Some(error),
                }
                pane.poll_coordinator(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn sync_idea_editor(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.selected_idea.clone() {
            if let Some(idea) = self.ideas.iter_mut().find(|idea| text(idea, "id") == id) {
                idea["title"] = json!(self.idea_title.read(cx).value().to_string());
                idea["markdown"] = json!(self.idea_markdown.read(cx).value().to_string());
            }
        }
    }
    fn select_idea(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_idea_editor(cx);
        let idea = self
            .ideas
            .iter()
            .find(|idea| text(idea, "id") == id)
            .cloned()
            .unwrap_or(Value::Null);
        self.selected_idea = Some(id);
        self.idea_title
            .update(cx, |s, cx| s.set_value(text(&idea, "title"), window, cx));
        self.idea_markdown
            .update(cx, |s, cx| s.set_value(text(&idea, "markdown"), window, cx));
        cx.notify();
    }
    fn add_idea(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_idea_editor(cx);
        let id = format!("draft-{}", REQUEST.fetch_add(1, Ordering::Relaxed));
        self.ideas.push(
            json!({"id":id,"title":"Untitled idea","markdown":"","createdAt":0,"updatedAt":0}),
        );
        self.select_idea(id, window, cx);
    }
    fn save_ideas(&mut self, cx: &mut Context<Self>) {
        let Some(project_id) = self.selected.clone() else {
            return;
        };
        self.sync_idea_editor(cx);
        self.invoke("save_project_ideas", json!({"projectId":project_id,"ideas":self.ideas.clone(),"expectedRevision":self.ideas_revision}), cx);
    }
    fn invoke(&mut self, command: &'static str, args: Value, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        let service = self.service.clone();
        let work = cx.background_executor().spawn(async move {
            if command == "save_project_ideas" {
                let project_id = args["projectId"].as_str().ok_or("Missing project ID.")?;
                let ideas = serde_json::from_value(args["ideas"].clone())
                    .map_err(|error| error.to_string())?;
                let expected_revision = args["expectedRevision"]
                    .as_u64()
                    .ok_or("Missing ideas revision.")?;
                service
                    .save_project_ideas(project_id, ideas, expected_revision)
                    .map(|revision| json!({"revision": revision}))
            } else {
                service.invoke(command, args)
            }
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.busy = false;
                match result {
                    Ok(reply) => {
                        if command == "save_project" {
                            if let Some(id) = reply["savedId"].as_str() {
                                if view.selected.as_deref() != Some(id) {
                                    view.selected = Some(id.to_owned());
                                    view.coordinator_generation =
                                        view.coordinator_generation.wrapping_add(1);
                                    view.coordinator_loaded = false;
                                    view.poll_coordinator(cx);
                                }
                            }
                        }
                        if command == "save_project_ideas" {
                            if let Some(revision) = reply["revision"].as_u64() {
                                view.ideas_revision = revision;
                            }
                        }
                        if command == "post_project_board_note" {
                            view.posted_note =
                                view.pending_note.take().map(|(id, body, _)| (id, body));
                        }
                    }
                    Err(e) => view.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn save(&mut self, cx: &mut Context<Self>) {
        let mut project = items(&self.snapshot, "projects")
            .into_iter()
            .find(|p| Some(text(p, "id")) == self.selected)
            .unwrap_or(json!({"id":"","icon":"folder","color":"#7c8aff"}));
        project["name"] = json!(self.name.read(cx).value().to_string());
        project["description"] = json!(self.description.read(cx).value().to_string());
        project["buildManagementEnabled"] = json!(self.build_management_enabled);
        project["agentWorktreesEnabled"] = json!(self.agent_worktrees_enabled);
        let guidance = self.guidance.read(cx).value().to_string();
        project["boardGuidanceText"] = if guidance.trim().is_empty() {
            Value::Null
        } else {
            json!(guidance)
        };
        project["workspaces"] = json!(
            self.folders
                .iter()
                .filter_map(|(id, _, input)| {
                    let cwd = input.read(cx).value().to_string();
                    (!cwd.trim().is_empty()).then(|| json!({"hostId":id,"cwd":cwd}))
                })
                .collect::<Vec<_>>()
        );
        self.invoke("save_project", json!({"project":project}), cx);
    }
    fn post(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected.clone() else {
            return;
        };
        let note = self.note.read(cx).value().to_string();
        if note.trim().is_empty() {
            return;
        }
        // Preserve the request identity after an uncertain failure. Edits create
        // a new request; the backend enforces idempotence and note size limits.
        let request = match &self.pending_note {
            Some((project, body, key)) if project == &id && body == &note => key.clone(),
            _ => format!(
                "gpui-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis(),
                REQUEST.fetch_add(1, Ordering::Relaxed)
            ),
        };
        self.pending_note = Some((id.clone(), note.clone(), request.clone()));
        self.invoke(
            "post_project_board_note",
            json!({"projectId":id,"text":note,"requestId":request}),
            cx,
        );
    }
}
impl Render for WorkspacePane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = crate::design::palette(&self.snapshot["settings"], window.appearance());
        if let Some((id, body)) = self.posted_note.take() {
            if self.selected.as_ref() == Some(&id) && self.note.read(cx).value().as_ref() == body {
                self.note.update(cx, |s, cx| s.set_value("", window, cx));
            }
        }
        if self.coordinator_populate {
            self.coordinator_populate = false;
            if let Some(config) = &self.coordinator {
                self.coordinator_agent = config["agentId"].as_str().map(str::to_owned);
                self.coordinator_model
                    .update(cx, |s, cx| s.set_value(text(config, "modelId"), window, cx));
                self.coordinator_mandate
                    .update(cx, |s, cx| s.set_value(text(config, "mandate"), window, cx));
                self.coordinator_interval.update(cx, |s, cx| {
                    s.set_value(config["intervalSeconds"].to_string(), window, cx)
                });
                self.coordinator_cycles.update(cx, |s, cx| {
                    s.set_value(config["maxCycles"].to_string(), window, cx)
                });
            }
        }
        let choices = project_choices(&self.snapshot);
        if choices != self.project_choices {
            self.project_choices = choices.clone();
            let selected_index = self.selected.as_ref().and_then(|id| choices.iter().position(|choice| choice.id.as_ref() == id)).map(IndexPath::new);
            self.project_select.update(cx, |select, cx| {
                select.set_items(choices, window, cx);
                select.set_selected_index(selected_index, window, cx);
            });
        }
        // Settings content can be narrow even when the window itself is wide.
        let compact = ui::master_detail_compact(self.width_design);
        let owner = cx.weak_entity();
        let measurement = canvas(move |bounds, window, cx| {
            let width = bounds.size.width / px(1.);
            let owner = owner.clone();
            window.defer(cx, move |_, cx| {
                let _ = owner.update(cx, |pane, cx| {
                    if (pane.width_design - width).abs() > 1. {
                        pane.width_design = width;
                        cx.notify();
                    }
                });
            });
        }, |_, _, _, _| ()).absolute().size_full();
        let mut list = div()
            .debug_selector(|| "project-settings-list".into())
            .flex()
            .flex_col()
            .gap(px(8.))
            .w_full()
            .when(!compact, |list| list.w(ui::master_detail_index_width(self.width_design)).min_w_0().flex_shrink_0())
            .child(
                ui::button("new-project")
                    .label("New project")
                    .disabled(self.busy)
                    .on_click(cx.listener(|v, _, w, cx| v.select(json!({}), w, cx))),
            );
        if compact {
            list = list.child(div().debug_selector(|| "project-settings-select".into()).child(ui::field("Project", "", Select::new(&self.project_select)
                .h(ui::control_height(ui::FIELD_HEIGHT, 13.)).line_height(relative(1.25))
                .px(px(12.)).py(px(8.)).rounded(ui::control_radius(palette))
                .bg(crate::design::surface_color(palette.fill(1))).border_color(rgb(palette.hairline(1)))
                .text_size(ui::font(13.)).accessibility_label("Project")
                .placeholder("Select project").disabled(self.busy), palette)));
        } else { for p in items(&self.snapshot, "projects") {
            let name = text(&p, "name");
            let selected = self.selected.as_deref() == Some(text(&p, "id").as_str());
            list = list.child(
                ui::button(SharedString::from(format!("project-{}", text(&p, "id"))))
                    .w_full().justify_start().selected(selected)
                    .accessibility_label(name.clone())
                    .child(div().w_full().min_w_0().whitespace_normal().text_left().child(name))
                    .disabled(self.busy)
                    .on_click(cx.listener(move |v, _, w, cx| v.select(p.clone(), w, cx))),
            );
        }
        }
        let mut detail = ui::card("Project details", "", palette)
            .debug_selector(|| "project-settings-detail".into())
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(ui::FIELD_GAP))
            .child(ui::field(
                "Project name",
                "",
                ui::input(&self.name, palette).aria_label("Project name").disabled(self.busy),
                palette,
            ))
            .child(ui::field(
                "Description",
                "",
                ui::input(&self.description, palette).aria_label("Description").disabled(self.busy),
                palette,
            ));
        for (_, name, input) in &self.folders {
            detail = detail.child(ui::field(
                &format!("{name} folder"),
                "Optional workspace folder.",
                ui::input(input, palette).aria_label(format!("{name} folder")).disabled(self.busy),
                palette,
            ));
        }
        detail = detail
            .child(
                Checkbox::new("project-agent-worktrees")
                    .label("Use a separate worktree for each agent pane")
                    .checked(self.agent_worktrees_enabled)
                    .disabled(self.busy)
                    .on_change(cx.listener(|pane, checked, _, cx| {
                        pane.agent_worktrees_enabled = *checked;
                        cx.notify();
                    })),
            )
            .child(div().text_size(ui::caption()).text_color(rgb(ui::secondary(palette))).child("Applies to new local chats after saving. Each agent pane works on its own branch and worktree; existing chats keep their current folder."))
            .child(
                Checkbox::new("project-build-management")
                    .label("Enable build management")
                    .checked(self.build_management_enabled)
                    .disabled(self.busy)
                    .on_change(cx.listener(|pane, checked, _, cx| {
                        pane.build_management_enabled = *checked;
                        cx.notify();
                    })),
            )
            .child(div().text_size(ui::caption()).text_color(rgb(ui::secondary(palette))).child("Agents coordinate build requests, combine compatible ready changes and take turns using the build queue. They reuse useful artifacts and prune old builds and caches when disk space is low."))
            .child(ui::field("Board guidance", "", ui::textarea(&self.guidance, palette).aria_label("Board guidance").h(px(100.)).disabled(self.busy), palette))
            .child(
                div().flex().justify_end().child(ui::button("save-project")
                    .primary().label("Save project")
                    .disabled(self.busy)
                    .on_click(cx.listener(|v, _, _, cx| v.save(cx)))),
            );
        if self.selected.is_some() {
            let mut agents = div().flex().flex_wrap().gap_2();
            for agent in items(&self.snapshot, "agents").into_iter().filter(|a| {
                a["internal"] != true && a["collaborationEnabled"].as_bool().unwrap_or(true)
            }) {
                let id = text(&agent, "id");
                let name = text(&agent, "name");
                let selected = self.coordinator_agent.as_ref() == Some(&id);
                agents = agents.child(
                    ui::button(SharedString::from(format!("coordinator-agent-{id}")))
                        .label(if selected {
                            format!("✓ {name}")
                        } else {
                            name
                        })
                        .disabled(self.coordinator_busy || !self.coordinator_loaded)
                        .on_click(cx.listener(move |pane, _, _, cx| {
                            pane.coordinator_agent = Some(id.clone());
                            cx.notify();
                        })),
                );
            }
            let status = self.coordinator.as_ref();
            let enabled = status.and_then(|s| s["enabled"].as_bool()).unwrap_or(false);
            let state = if !self.coordinator_loaded {
                "Loading…"
            } else if status.is_none() {
                "Not configured"
            } else if status.is_some_and(|s| s["pending"] == true) {
                "Cycle pending"
            } else if enabled {
                "Watching"
            } else {
                "Paused"
            };
            detail = detail.child(div().mt_4().border_t_1().border_color(rgb(palette.line)).pt_3().text_size(ui::font(15.)).font_weight(FontWeight::SEMIBOLD).child("Project coordinator"))
                .child(div().text_size(ui::caption()).text_color(rgb(ui::secondary(palette))).child("Choose an existing agent to plan and delegate the work you authorize below. Saving pauses the coordinator; start it separately when ready. Pausing does not stop an active turn. Ideas remain suggestions."))
                .child(div().text_size(ui::caption()).text_color(rgb(ui::secondary(palette))).child(format!("Status: {state} · Cycles used: {}", status.and_then(|s| s["cyclesUsed"].as_u64()).unwrap_or(0))))
                .child(ui::label("Coordinator agent", palette))
                .child(agents)
                .child(ui::field("Model override (optional)", "", ui::input(&self.coordinator_model, palette).aria_label("Model override (optional)").disabled(self.coordinator_busy || !self.coordinator_loaded), palette))
                .child(ui::field("Authorized work", "", ui::textarea(&self.coordinator_mandate, palette).aria_label("Authorized work").h(px(100.)).disabled(self.coordinator_busy || !self.coordinator_loaded), palette))
                .child(ui::field("Interval in seconds (60–86400)", "", ui::input(&self.coordinator_interval, palette).aria_label("Interval in seconds (60–86400)").disabled(self.coordinator_busy || !self.coordinator_loaded), palette))
                .child(ui::field("Maximum cycles (1–100)", "", ui::input(&self.coordinator_cycles, palette).aria_label("Maximum cycles (1–100)").disabled(self.coordinator_busy || !self.coordinator_loaded), palette))
                .child(div().flex().flex_wrap().gap_2()
                    .child(ui::button("coordinator-save").label("Save paused").disabled(self.coordinator_busy || !self.coordinator_loaded).on_click(cx.listener(|pane, _, _, cx| pane.coordinator_request(None, cx))))
                    .child(ui::button("coordinator-start").label("Start").disabled(self.coordinator_busy || status.is_none() || enabled).on_click(cx.listener(|pane, _, _, cx| pane.coordinator_request(Some("start"), cx))))
                    .child(ui::button("coordinator-run-now").label("Run now").disabled(self.coordinator_busy || status.is_none()).on_click(cx.listener(|pane, _, _, cx| pane.coordinator_request(Some("runNow"), cx))))
                    .child(ui::button("coordinator-pause").label("Pause").disabled(self.coordinator_busy || status.is_none() || (!enabled && !status.is_some_and(|s| s["pending"] == true))).on_click(cx.listener(|pane, _, _, cx| pane.coordinator_request(Some("pause"), cx)))));
            if let Some(task_id) = status.and_then(|s| s["taskId"].as_str()) {
                let task_id = task_id.to_owned();
                let task = items(&self.snapshot, "tasks")
                    .into_iter()
                    .find(|task| text(task, "id") == task_id && task["archived"] != true);
                let available = task.is_some();
                if task.as_ref().is_some_and(|task| {
                    matches!(text(task, "status").as_str(), "running" | "queued")
                }) {
                    detail = detail.child(div().text_size(ui::caption()).text_color(rgb(ui::secondary(palette))).child("Coordinator turn is active."));
                }
                detail = detail.child(
                    ui::button("coordinator-conversation")
                        .label(if available {
                            "Open coordinator conversation"
                        } else {
                            "Coordinator conversation unavailable"
                        })
                        .disabled(!available)
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(WorkspaceEvent::OpenTask(task_id.clone()))
                        })),
                );
            }
            if let Some(error) = &self.coordinator_error {
                detail = detail.child(ui::error(error.clone(), palette));
            }
            if let Some(error) = status.and_then(|s| s["lastError"].as_str()) {
                detail = detail.child(ui::error(error.to_owned(), palette));
            }
        }
        if self.selected.is_some() {
            let mut ideas = div()
                .flex()
                .flex_col()
                .gap_1()
                .when(!compact, |list| list.w(px(220.)).flex_shrink_0())
                .when(compact, |list| list.w_full())
                .child(
                    ui::button("add-project-idea")
                        .label("Add idea")
                        .disabled(self.busy)
                        .on_click(cx.listener(|pane, _, window, cx| pane.add_idea(window, cx))),
                );
            for idea in self.ideas.clone() {
                let id = text(&idea, "id");
                let label = text(&idea, "title");
                ideas = ideas.child(
                    ui::button(SharedString::from(format!("project-idea-{id}")))
                        .label(if label.is_empty() {
                            "Untitled idea".into()
                        } else {
                            label
                        })
                        .disabled(self.busy)
                        .on_click(cx.listener(move |pane, _, window, cx| {
                            pane.select_idea(id.clone(), window, cx)
                        })),
                );
            }
            let editor = if self.selected_idea.is_some() {
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().text_size(ui::font(15.)).font_weight(FontWeight::SEMIBOLD).child("Idea details"))
                    .child(ui::field(
                        "Idea title",
                        "",
                        ui::input(&self.idea_title, palette).aria_label("Idea title").disabled(self.busy),
                        palette,
                    ))
                    .child(ui::field(
                        "Full Markdown document",
                        "",
                        ui::textarea(&self.idea_markdown, palette)
                            .aria_label("Full Markdown document")
                            .h(px(240.))
                            .disabled(self.busy),
                        palette,
                    ))
                    .child(
                        ui::button("save-project-ideas")
                            .label("Save Idea List")
                            .disabled(self.busy)
                            .on_click(cx.listener(|pane, _, _, cx| pane.save_ideas(cx))),
                    )
            } else {
                div()
                    .flex_1()
                    .p(px(crate::design::space::INSET))
                    .text_size(ui::caption())
                    .text_color(rgb(palette.muted))
                    .child("Select an idea or add a new one.")
            };
            detail = detail
                .child(
                    div()
                        .mt_4()
                        .border_t_1()
                        .border_color(rgb(palette.line))
                        .pt_3()
                        .text_size(ui::font(15.)).font_weight(FontWeight::SEMIBOLD)
                        .child("Idea List"),
                )
                .child(
                    div()
                        .flex()
                        .when(compact, |layout| layout.flex_col())
                        .gap_4()
                        .child(ideas)
                        .child(editor),
                );
        }
        if let Some(id) = &self.selected {
            let worktree_tasks: Vec<_> = items(&self.snapshot, "tasks")
                .into_iter()
                .filter(|task| text(task, "projectId") == *id && task["agentWorktree"].is_object())
                .collect();
            if !worktree_tasks.is_empty() {
                detail = detail
                    .child(div().mt_4().text_size(ui::font(15.)).font_weight(FontWeight::SEMIBOLD).child("Agent worktrees"))
                    .child(div().text_size(ui::caption()).text_color(rgb(ui::secondary(palette))).child("Commit changes first, then stop the agent before merging. Both worktrees must be clean. Merge brings committed changes into the project; conflicts are rejected without changing the project."));
                for task in worktree_tasks {
                    let task_id = text(&task, "id");
                    let running = matches!(text(&task, "status").as_str(), "running" | "queued");
                    detail =
                        detail.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .p_3()
                                .rounded_md()
                                .bg(crate::design::surface_color(palette.soft))
                                .child(text(&task, "title"))
                                .child(div().text_size(ui::caption()).text_color(rgb(ui::secondary(palette))).child(format!(
                                    "{} → {}",
                                    text(&task["agentWorktree"], "branch"),
                                    text(&task["agentWorktree"], "targetBranch")
                                )))
                                .child(
                                    ui::button(SharedString::from(format!(
                                        "merge-worktree-{task_id}"
                                    )))
                                    .label("Merge into project")
                                    .disabled(self.busy || running)
                                    .on_click(cx.listener(move |pane, _, _, cx| {
                                        pane.invoke(
                                            "merge_task_worktree",
                                            json!({"taskId": task_id}),
                                            cx,
                                        );
                                    })),
                                ),
                        );
                }
            }
            detail = detail.child(div().mt_4().text_size(ui::font(15.)).font_weight(FontWeight::SEMIBOLD).child("Coordination board"));
            if self.snapshot["settings"]["projectBoardEnabled"] == true {
                for note in items(&self.snapshot, "projectBoardMessages")
                    .into_iter()
                    .filter(|n| text(n, "projectId") == *id)
                {
                    detail = detail.child(
                        div()
                            .p_3()
                            .rounded_md()
                            .bg(crate::design::surface_color(palette.soft))
                            .child(format!(
                                "#{} · {}\n{}",
                                note["sequence"],
                                text(&note, "authorName"),
                                text(&note, "text")
                            )),
                    );
                }
                detail = detail
                    .child(ui::field(
                        "Coordination note",
                        "",
                        ui::textarea(&self.note, palette)
                            .aria_label("Coordination note")
                            .h(px(100.))
                            .disabled(self.busy),
                        palette,
                    ))
                    .child(
                        ui::button("post-note")
                            .label("Post note")
                            .disabled(self.busy)
                            .on_click(cx.listener(|v, _, _, cx| v.post(cx))),
                    );
            } else {
                detail = detail.child("Project boards are disabled in settings.");
            }
        }
        if let Some(error) = &self.error {
            detail = detail.child(ui::error(error.clone(), palette));
        }
        div()
            .id("project-workspace")
            .relative()
            .child(measurement)
            .debug_selector(|| "project-settings-editor".into())
            .w_full()
            .min_w_0()
            .flex()
            .when(compact, |layout| layout.flex_col())
            .gap_4()
            .child(list)
            .child(detail)
    }
}

#[cfg(test)]
mod tests {
    use super::{DesktopService, Rc, Value, WorkspacePane, workspace_metadata_changed};
    use gpui_kit::AppContext as _;
    use serde_json::json;
    struct ProjectsSettingsHarness {
        desktop: gpui_kit::Entity<crate::Desktop>,
    }
    impl gpui_kit::Render for ProjectsSettingsHarness {
        fn render(
            &mut self,
            window: &mut gpui_kit::Window,
            cx: &mut gpui_kit::Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            self.desktop.update(cx, |desktop, cx| {
                desktop.render_preferences_modal(window, cx)
            })
        }
    }
    #[gpui_kit::test]
    fn projects_settings_embeds_editor_and_retains_drafts(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{ParentElement as _, Styled as _};
        cx.update(gpui_kit::init);
        let mut desktop_entity = None;
        let (_, mut visual) = cx.add_window_view(|window, cx| {
            let desktop = cx.new(|cx| {
                let mut desktop = crate::Desktop::new(window, cx);
                desktop.service = Some(DesktopService::disconnected_for_ui_fixture());
                desktop.snapshot = Rc::new(json!({"settings":{"theme":"dark"},"projects":[],"hosts":[],"tasks":[{"id":"existing","title":"Existing coordinator","status":"completed"}],"agents":[]}));
                desktop.preferences = Some(crate::NativePreferences::default());
                desktop.switch_surface(crate::Sidebar::Projects, window, cx);
                desktop
            });
            desktop_entity = Some(desktop.clone());
            let harness = cx.new(|_| ProjectsSettingsHarness { desktop });
            gpui_kit::component::Root::new(harness, window, cx)
        });
        let desktop = desktop_entity.unwrap();
        for width in [1200., 700.] {
            visual.simulate_resize(gpui_kit::size(gpui_kit::px(width), gpui_kit::px(850.)));
            visual.update(|window, cx| window.draw(cx).clear(cx));
            let dialog = visual.debug_bounds("preferences-card").unwrap();
            let editor = visual.debug_bounds("project-settings-editor").unwrap();
            assert!(
                editor.left() >= dialog.left() && editor.right() <= dialog.right(),
                "project editor stays inside Settings at {width}"
            );
            visual.update(|window, cx| {
                desktop.update(cx, |desktop, cx| {
                    assert!(desktop.preferences_open);
                    let editor = desktop.workspace.clone().unwrap();
                    editor.update(cx, |editor, cx| {
                        editor.name.update(cx, |input, cx| {
                            input.set_value("Unsaved project", window, cx)
                        })
                    });
                    let identity = editor.entity_id();
                    desktop
                        .native_settings
                        .as_mut()
                        .unwrap()
                        .select_category("profile");
                    desktop.palette_projects(window, cx);
                    let retained = desktop.workspace.as_ref().unwrap();
                    assert_eq!(retained.entity_id(), identity);
                    assert_eq!(
                        retained.read(cx).name.read(cx).value().as_ref(),
                        "Unsaved project"
                    );
                })
            });
        }
        visual.update(|_, cx| {
            desktop.update(cx, |desktop, cx| {
                desktop.workspace.clone().unwrap().update(cx, |_, cx| {
                    cx.emit(super::WorkspaceEvent::OpenTask("existing".into()))
                });
            })
        });
        visual.run_until_parked();
        visual.read(|cx| {
            assert!(
                !desktop.read(cx).preferences_open,
                "opening a coordinator reveals its chat instead of leaving Settings over it"
            )
        });
    }
    #[gpui_kit::test]
    fn master_detail_project_selection_survives_resize(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{component::select::SelectEvent, px, size};
        cx.update(gpui_kit::init);
        let mut entity = None;
        let (_, mut visual) = cx.add_window_view(|window, cx| {
            let pane = cx.new(|cx| WorkspacePane::new(
                DesktopService::disconnected_for_ui_fixture(),
                Rc::new(json!({"settings":{},"projects":[
                    {"id":"first","name":"Same"}, {"id":"second","name":"Same"}
                ],"hosts":[],"tasks":[],"agents":[]})), None, window, cx));
            entity = Some(pane.clone());
            gpui_kit::component::Root::new(pane, window, cx)
        });
        let pane = entity.unwrap();
        visual.simulate_resize(size(px(1000.), px(850.)));
        visual.update(|window, cx| window.draw(cx).clear(cx));
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
        let root = visual.debug_bounds("project-settings-editor").unwrap();
        let list = visual.debug_bounds("project-settings-list").unwrap();
        let detail = visual.debug_bounds("project-settings-detail").unwrap();
        assert!(list.left() < detail.left());
        let expected = (root.size.width - crate::design::ui_scaled_px(16.)) / 3.;
        assert!((list.size.width - expected).abs() < px(2.));
        assert!(visual.debug_bounds("project-settings-select").is_none());

        visual.simulate_resize(size(px(500.), px(850.)));
        visual.update(|window, cx| window.draw(cx).clear(cx));
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
        assert!(visual.debug_bounds("project-settings-select").is_some());
        visual.update(|_, cx| {
            pane.update(cx, |pane, cx| {
                pane.project_select.update(cx, |_, cx| {
                    cx.emit(SelectEvent::Confirm(Some("second".into())));
                });
            });
        });
        visual.run_until_parked();
        visual.update(|window, cx| pane.update(cx, |pane, cx| {
            pane.name.update(cx, |input, cx| input.set_value("Unsaved draft", window, cx));
        }));
        visual.read(|cx| {
            assert_eq!(pane.read(cx).selected.as_deref(), Some("second"));
            assert_eq!(pane.read(cx).name.read(cx).value().as_ref(), "Unsaved draft");
        });
        visual.simulate_resize(size(px(1000.), px(850.)));
        visual.update(|window, cx| window.draw(cx).clear(cx));
        visual.run_until_parked();
        visual.read(|cx| {
            assert_eq!(pane.read(cx).selected.as_deref(), Some("second"));
            assert_eq!(pane.read(cx).name.read(cx).value().as_ref(), "Unsaved draft");
        });
    }

    #[::core::prelude::v1::test]
    fn master_detail_project_choices_keep_duplicate_names_distinct() {
        use gpui_kit::component::select::SelectItem as _;
        let choices = super::project_choices(&json!({"projects":[
            {"id":"first","name":"Same"}, {"id":"second","name":"Same"}
        ]}));
        assert_eq!(choices[0].title(), choices[1].title());
        assert_ne!(choices[0].value(), choices[1].value());
    }

    #[gpui_kit::test]
    fn coordinator_project_switch_fences_replies_and_keeps_draft_on_status_refresh(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let (_, visual) = cx.add_window_view(|window, cx| {
            let pane = cx.new(|cx| {
                WorkspacePane::new(
                    DesktopService::disconnected_for_ui_fixture(),
                    Rc::new(json!({"settings":{},"projects":[],"hosts":[]})),
                    None,
                    window,
                    cx,
                )
            });
            gpui_kit::component::Root::new(pane, window, cx)
        });
        visual.update(|window, cx| {
            let pane = cx.new(|cx| {
                WorkspacePane::new(
                    DesktopService::disconnected_for_ui_fixture(),
                    Rc::new(json!({"settings":{},"projects":[],"hosts":[]})),
                    None,
                    window,
                    cx,
                )
            });
            pane.update(cx, |pane, cx| {
                pane.select(json!({"id":"first","name":"First"}), window, cx);
                let first_generation = pane.coordinator_generation;
                assert!(pane.accept_coordinator_poll(
                    "first",
                    first_generation,
                    Ok(json!({"agentId":"a","mandate":"saved","cyclesUsed":1})),
                    cx
                ));
                pane.coordinator_populate = false;
                pane.coordinator_mandate
                    .update(cx, |input, cx| input.set_value("unsaved work", window, cx));
                assert!(pane.accept_coordinator_poll(
                    "first",
                    first_generation,
                    Ok(json!({"agentId":"a","mandate":"saved","cyclesUsed":2})),
                    cx
                ));
                assert_eq!(
                    pane.coordinator_mandate.read(cx).value().as_ref(),
                    "unsaved work"
                );
                assert!(
                    !pane.coordinator_populate,
                    "status refresh must not replace the draft"
                );
                pane.select(json!({"id":"second","name":"Second"}), window, cx);
                assert!(pane.coordinator.is_none());
                assert!(!pane.coordinator_loaded);
                assert_eq!(pane.coordinator_mandate.read(cx).value().as_ref(), "");
                assert!(!pane.accept_coordinator_poll(
                    "first",
                    first_generation,
                    Ok(json!({"agentId":"a","mandate":"stale"})),
                    cx
                ));
                assert!(
                    pane.coordinator.is_none(),
                    "a late first-project response must not populate the second project"
                );
            });
        });
    }
    #[::core::prelude::v1::test]
    fn worktree_notifications_follow_merge_controls_but_ignore_messages() {
        let previous = json!({"tasks":[{
            "id":"t", "projectId":"p", "title":"Agent", "status":"running",
            "agentWorktree":{"branch":"agent/t", "targetBranch":"main"}
        }]});
        let mut next = previous.clone();
        next["tasks"][0]["messages"] = json!([{"text":"streamed token"}]);
        assert!(!workspace_metadata_changed(&previous, &next));
        next["tasks"][0]["status"] = json!("completed");
        assert!(workspace_metadata_changed(&previous, &next));
        next = previous.clone();
        next["tasks"][0]["agentWorktree"] = Value::Null;
        assert!(workspace_metadata_changed(&previous, &next));
    }
    #[::core::prelude::v1::test]
    fn workspace_notifications_follow_project_board_and_host_metadata() {
        let previous = json!({"projects":[],"hosts":[],"projectBoardMessages":[],"settings":{"projectBoardEnabled":true},"tasks":[]});
        let mut next = previous.clone();
        next["tasks"] = json!([{"messages":[{"text":"token"}]}]);
        assert!(!workspace_metadata_changed(&previous, &next));
        for (key, value) in [
            ("projects", json!([{"id":"p","name":"Updated"}])),
            ("hosts", json!([{"id":"h","name":"Host"}])),
            (
                "projectBoardMessages",
                json!([{"projectId":"p","text":"Note"}]),
            ),
        ] {
            let mut changed = next.clone();
            changed[key] = value;
            assert!(workspace_metadata_changed(&previous, &changed));
        }
        next["settings"]["projectBoardEnabled"] = json!(false);
        assert!(workspace_metadata_changed(&previous, &next));
    }
}
