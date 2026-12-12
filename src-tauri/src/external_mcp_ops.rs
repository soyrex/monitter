//! Narrow projections for external MCP. The caller must authenticate the current
//! grant on every call; a previously authenticated client is not a lease.
use crate::external_mcp_interactions::project_for_client;
use crate::external_mcp_store::{ExternalMcpClient, ExternalMcpPreset, ProjectScope};
use crate::external_mcp_tasks::{self, project_allowed, ExternalTaskSource};
use crate::model::{Snapshot, Task};
use crate::Service;
use serde_json::{json, Value};

fn project<'a>(
    snapshot: &'a Snapshot,
    client: &ExternalMcpClient,
    id: &str,
) -> Result<&'a crate::model::Project, String> {
    if !project_allowed(client, id) {
        return Err("Project not found or not permitted.".into());
    }
    snapshot
        .projects
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "Project not found or not permitted.".into())
}

pub(crate) fn visible_task(snapshot: &Snapshot, client: &ExternalMcpClient, task: &Task) -> bool {
    (match &client.project_scope {
        ProjectScope::SelectedTasks { task_ids, .. } => task_ids.contains(&task.id),
        _ => true,
    }) && task
        .project_id
        .as_deref()
        .is_some_and(|id| project(snapshot, client, id).is_ok())
        && snapshot
            .agents
            .iter()
            .any(|a| a.id == task.agent_id && !a.internal)
}

/// Project names and task membership come from the same committed revision.
fn active_tasks(snapshot: &Snapshot, client: &ExternalMcpClient) -> Value {
    use std::collections::{HashMap, HashSet};

    let projects: HashMap<_, _> = snapshot.projects.iter()
        .filter(|project| project_allowed(client, &project.id))
        .map(|project| (project.id.as_str(), project.name.as_str()))
        .collect();
    let agents: HashSet<_> = snapshot.agents.iter()
        .filter(|agent| !agent.internal)
        .map(|agent| agent.id.as_str())
        .collect();
    let selected: Option<HashSet<_>> = match &client.project_scope {
        ProjectScope::SelectedTasks { task_ids, .. } => Some(task_ids.iter().collect()),
        _ => None,
    };
    let mut names: Vec<_> = snapshot.tasks.iter()
        .filter(|task| !task.archived && task.status == "running")
        .filter(|task| agents.contains(task.agent_id.as_str()))
        .filter(|task| selected.as_ref().is_none_or(|ids| ids.contains(&task.id)))
        .filter_map(|task| {
            let project_name = projects.get(task.project_id.as_deref()?)?;
            Some((*project_name, task.title.as_str()))
        })
        .collect();
    names.sort_unstable();
    let tasks: Vec<_> = names.into_iter().map(|(project_name, task_name)| {
        json!({"task_name": task_name, "project_name": project_name})
    }).collect();
    json!({"tasks": tasks})
}

fn required<'a>(args: &'a Value, name: &str) -> Result<&'a str, String> {
    args.get(name)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Missing or invalid {name}."))
}
fn limit(args: &Value, default: usize, maximum: usize) -> Result<usize, String> {
    match args.get("limit") {
        None => Ok(default),
        Some(v) => v
            .as_u64()
            .filter(|n| *n > 0 && *n <= maximum as u64)
            .map(|n| n as usize)
            .ok_or_else(|| "Invalid limit.".into()),
    }
}
fn selected_task_summary(task: &Task) -> Value {
    json!({"id":task.id,"title":task.title,"status":task.status,"archived":task.archived})
}
fn task_summary(snapshot: &Snapshot, task: &Task) -> Value {
    let mut pending = snapshot
        .approval_requests
        .iter()
        .filter(|a| a.task_id == task.id && a.status == "pending");
    let has_input = pending
        .clone()
        .any(|a| a.input.as_ref().is_some_and(|i| i.kind == "questions"));
    let has_approval = pending.any(|a| a.input.as_ref().map_or(true, |i| i.kind != "questions"));
    json!({"id":task.id,"title":task.title,"agentId":task.agent_id,"status":task.status,
        "archived":task.archived,"pinned":task.pinned,"cwd":task.cwd,
        "createdAt":task.created_at,"updatedAt":task.updated_at, "hasPendingApproval":has_approval,"hasPendingInput":has_input})
}
fn follow_up(task_id: &str, message_id: &str) -> Value {
    json!({"task_id":task_id,"message_id":message_id,"check_after_s":600})
}

/// Replay the original admission IDs only while this delivery is still pending.
pub(super) fn pending_follow_up(snapshot: &Snapshot, hint: &Value) -> bool {
    let (Some(task_id), Some(message_id)) = (hint["task_id"].as_str(), hint["message_id"].as_str()) else {
        return false;
    };
    if let Some(row) = snapshot.queued_messages.iter().find(|row| row.task_id == task_id && row.id == message_id) {
        return matches!(row.status.as_str(), "queued" | "sending");
    }
    snapshot.tasks.iter().any(|task| task.id == task_id && task.status == "running")
        && snapshot.messages.iter().rev().find(|message| message.task_id == task_id && message.role == "user")
            .is_some_and(|message| message.id == message_id)
}

fn require_runner(client: &ExternalMcpClient) -> Result<(), String> {
    if client.preset == ExternalMcpPreset::ReadOnly {
        Err("Task runner capability required.".into())
    } else {
        Ok(())
    }
}

fn require_selected_runner(client: &ExternalMcpClient) -> Result<(), String> {
    if client.preset != ExternalMcpPreset::TaskRunner
        || !matches!(&client.project_scope, ProjectScope::SelectedTasks { .. })
    {
        return Err("A selected tasks Task Runner grant is required.".into());
    }
    Ok(())
}

pub(crate) const TASK_MUTATIONS: &[&str] = &[
    "monitter_create_task",
    "monitter_send_task_message",
    "monitter_cancel_task",
    "monitter_archive_task",
    "monitter_rename_task",
    "monitter_mark_build_ready",
    "monitter_orchestrator_configure",
    "monitter_orchestrator_control",
];

fn optional_string<'a>(args: &'a Value, name: &str) -> Result<Option<&'a str>, String> {
    args.get(name).map(|_| required(args, name)).transpose()
}

pub(crate) fn validate_task_mutation_scope(
    service: &Service,
    client: &ExternalMcpClient,
    tool: &str,
    args: &Value,
) -> Result<(), String> {
    require_runner(client)?;
    if tool == "monitter_mark_build_ready" {
        require_selected_runner(client)?;
    }
    if matches!(&client.project_scope, ProjectScope::SelectedTasks { .. })
        && (client.preset != ExternalMcpPreset::TaskRunner
            || !crate::external_mcp::selected_task_mutation(tool))
    {
        return Err("Selected tasks grant does not permit this operation.".into());
    }
    if tool.starts_with("monitter_orchestrator_")
        && client.preset != ExternalMcpPreset::Orchestrator
    {
        return Err("Orchestrator capability required.".into());
    }
    let data = service.committed_data()?;
    match tool {
        "monitter_create_task"
        | "monitter_orchestrator_configure"
        | "monitter_orchestrator_control" => external_mcp_tasks::authorize_project(
            &data.snapshot,
            client,
            required(args, "project_id")?,
        ),
        "monitter_rename_task" => external_mcp_tasks::authorize_supervised_task(
            &data.snapshot, client, required(args, "task_id")?,
        ).map(|_| ()),
        _ => external_mcp_tasks::authorize_task(&data.snapshot, client, required(args, "task_id")?)
            .map(|_| ()),
    }
}

pub(crate) fn dispatch_task_mutation(
    service: &std::sync::Arc<Service>,
    client: &ExternalMcpClient,
    tool: &str,
    args: &Value,
) -> Result<Value, String> {
    use crate::model::{CreateTaskInput, ModelSettings};
    use crate::project_orchestrator::{ProjectOrchestratorAction, ProjectOrchestratorInput};
    let source = ExternalTaskSource::authenticated(
        client,
        tool.starts_with("monitter_orchestrator_"),
        crate::external_mcp::selected_task_mutation(tool),
    );
    match tool {
        "monitter_create_task" => {
            let model = optional_string(args, "model")?;
            let reasoning_effort = optional_string(args, "reasoning_effort")?;
            if model.is_none() && reasoning_effort.is_some() {
                return Err("Choose a model before setting reasoning effort.".into());
            }
            let prompt = optional_string(args, "prompt")?;
            if prompt.is_some_and(|prompt| prompt.trim().is_empty()) {
                return Err("Message cannot be empty.".into());
            }
            let task = service.create_task_with_source(
                CreateTaskInput {
                    agent_id: required(args, "agent_id")?.into(),
                    title: required(args, "title")?.into(),
                    native_session_id: None,
                    parent_task_id: None,
                    channel_id: None,
                    project_id: Some(required(args, "project_id")?.into()),
                    cwd: optional_string(args, "cwd")?.map(str::to_owned),
                    model_settings: model.map(|model| ModelSettings {
                        model: model.into(),
                        reasoning_effort: reasoning_effort.map(str::to_owned),
                        fast_mode: None,
                    }),
                    sandbox: optional_string(args, "sandbox")?.map(str::to_owned),
                },
                Some(&source),
            )?;
            let mut result = json!({"idempotent_replay":false,"task":task_summary(&service.committed_data()?.snapshot, &task)});
            if let Some(prompt) = prompt {
                match service.accept_send_with_source(
                    task.id.clone(),
                    prompt.into(),
                    vec![],
                    None,
                    Some("queue"),
                    None,
                    None,
                    Some(source),
                ) {
                    Ok((accepted, _, message_id)) => {
                        result["task"]["status"] = json!("running");
                        result["follow_up"] = follow_up(&task.id, &message_id);
                        service.launch_accepted(task.id, accepted);
                    }
                    Err(error) => result["launch_error"] = json!(error),
                }
            }
            Ok(result)
        }
        "monitter_send_task_message" => {
            let task_id = required(args, "task_id")?;
            let mode = optional_string(args, "delivery_mode")?;
            if !matches!(mode, None | Some("queue" | "steer")) {
                return Err("delivery_mode must be queue or steer.".into());
            }
            let (accepted, status, message_id) = service.accept_send_with_source(
                task_id.into(),
                required(args, "text")?.into(),
                vec![],
                None,
                mode,
                None,
                None,
                Some(source),
            )?;
            let data = service.committed_data()?;
            if status == "queued" { service.mcp_pulse(task_id, &client.name, true); }
            let task_status = data
                .snapshot
                .tasks
                .iter()
                .find(|task| task.id == task_id)
                .map(|task| task.status.as_str())
                .ok_or("Task was not found.")?;
            let result =
                json!({"idempotent_replay":false,"status":status,"task_status":task_status,"follow_up":follow_up(task_id, &message_id)});
            service.launch_accepted(task_id.into(), accepted);
            Ok(result)
        }
        "monitter_rename_task" => {
            let task_id = required(args, "task_id")?;
            let title = required(args, "title")?.trim();
            service.with_external_task_source(Some(&source), |current| {
                let current = current.ok_or("External client required.")?;
                service.mutate(Some(task_id.into()), |snapshot| {
                    external_mcp_tasks::authorize_supervised_task(snapshot, current, task_id)?;
                    Service::update_task_title(snapshot, task_id, title)?;
                    external_mcp_tasks::record_action(snapshot, task_id, current, "Renamed task");
                    Ok(json!({"task_id":task_id,"title":title,"idempotent_replay":false}))
                })
            })
        }
        "monitter_mark_build_ready" => {
            let task_id = required(args, "task_id")?;
            let request_id = required(args, "build_request_id")?;
            service.with_external_task_source(Some(&source), |current| {
                let current = current.ok_or("External client required.")?;
                require_selected_runner(current)?;
                service.mutate(Some(task_id.into()), |snapshot| {
                    let task = external_mcp_tasks::authorize_task(snapshot, current, task_id)?;
                    if task.archived {
                        return Err("Archived tasks cannot hand off build requests.".into());
                    }
                    crate::build_queue::mark_external_build_ready(snapshot, task_id, request_id)?;
                    external_mcp_tasks::record_action(snapshot, task_id, current, "Marked build ready");
                    Ok(json!({"task_id":task_id,"build_request_id":request_id,"status":"ready","idempotent_replay":false}))
                })
            })
        }
        "monitter_cancel_task" | "monitter_archive_task" => {
            let task_id = required(args, "task_id")?;
            if tool == "monitter_cancel_task" {
                service.cancel_single_task_as(task_id, Some(&source))?;
                if !matches!(&client.project_scope, ProjectScope::SelectedTasks { .. }) {
                    service.cancel_collaboration_children_as(task_id, Some(&source));
                }
                Ok(json!({"idempotent_replay":false,"task_id":task_id,"status":"interrupted"}))
            } else {
                let archived = args
                    .get("archived")
                    .and_then(Value::as_bool)
                    .ok_or("archived is required.")?;
                service.set_task_archived_as(task_id, archived, Some(&source))?;
                Ok(json!({"idempotent_replay":false,"task_id":task_id,"archived":archived}))
            }
        }
        "monitter_orchestrator_configure" => {
            let mut input = args.clone();
            let props = input
                .as_object_mut()
                .ok_or("Arguments must be an object.")?;
            for (from, to) in [
                ("project_id", "projectId"),
                ("agent_id", "agentId"),
                ("interval_seconds", "intervalSeconds"),
                ("max_cycles", "maxCycles"),
                ("model_id", "modelId"),
            ] {
                if let Some(value) = props.remove(from) {
                    props.insert(to.into(), value);
                } else if let Some(value) = match from {
                    "max_cycles" => Some(json!(10)),
                    "interval_seconds" => Some(json!(300)),
                    _ => None,
                } {
                    props.insert(to.into(), value);
                }
            }
            let input: ProjectOrchestratorInput =
                serde_json::from_value(input).map_err(|_| "Invalid orchestrator configuration.")?;
            let row = service.project_orchestrator_configure_as(input, Some(&source))?;
            Ok(
                json!({"idempotent_replay":false,"orchestrator":row,"attribution":row.external_attribution()}),
            )
        }
        "monitter_orchestrator_control" => {
            let action = match required(args, "action")? {
                "start" => ProjectOrchestratorAction::Start,
                "run_now" => ProjectOrchestratorAction::RunNow,
                "pause" => ProjectOrchestratorAction::Pause,
                _ => return Err("Invalid orchestrator action.".into()),
            };
            let row = service.project_orchestrator_control_as(
                required(args, "project_id")?,
                action,
                Some(&source),
            )?;
            Ok(
                json!({"idempotent_replay":false,"orchestrator":row,"attribution":row.external_attribution()}),
            )
        }
        _ => Err("Task operation unavailable.".into()),
    }
}

/// Gateway entry point. Authentication and global pause are checked by the
/// gateway immediately before dispatch; unsupported operations fail closed.
pub(crate) fn external_mcp_dispatch(
    service: &std::sync::Arc<Service>,
    client: &ExternalMcpClient,
    tool: &str,
    args: Value,
) -> Result<Value, String> {
    dispatch_read(service.as_ref(), client, tool, &args)
}

/// Read-only operations only. Unsupported calls return an error rather than
/// accidentally falling through to a privileged service method.
pub(crate) fn dispatch_read(
    service: &Service,
    client: &ExternalMcpClient,
    tool: &str,
    args: &Value,
) -> Result<Value, String> {
    if !client.enabled || client.expires_at.is_some_and(|t| crate::model::now() >= t) {
        return Err("Client disabled or expired.".into());
    }
    if tool == "monitter_get_uptime" {
        return Ok(json!({"uptime_seconds": service.backend_started_at.elapsed().as_secs()}));
    }
    if tool == "monitter_list_active_tasks" {
        return Ok(active_tasks(&service.committed_data()?.snapshot, client));
    }
    let snapshot = service.snapshot()?;
    match tool {
        "monitter_list_projects" => {
            let projects: Vec<_> = snapshot
                .projects
                .iter()
                .filter(|p| project_allowed(client, &p.id))
                .map(|p| {
                    if matches!(&client.project_scope, ProjectScope::SelectedTasks { .. }) {
                        json!({"id":p.id,"name":p.name})
                    } else {
                        json!({"id":p.id,"name":p.name,"boardGuidanceText":p.board_guidance_text})
                    }
                })
                .collect();
            Ok(json!({"projects":projects}))
        }
        "monitter_get_project_overview" => {
            let id = required(args, "project_id")?;
            let p = project(&snapshot, client, id)?;
            let mut tasks: Vec<_> = snapshot
                .tasks
                .iter()
                .filter(|t| {
                    t.project_id.as_deref() == Some(id)
                        && !t.archived
                        && visible_task(&snapshot, client, t)
                })
                .collect();
            tasks.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
            let visible_ids: std::collections::HashSet<_> =
                tasks.iter().map(|t| t.id.as_str()).collect();
            let pending = snapshot.approval_requests.iter()
                .filter(|a| a.status == "pending" && visible_ids.contains(a.task_id.as_str()));
            let approvals: Vec<_> = pending.clone().filter(|a| a.input.is_none())
                .map(|a| project_for_client(service, client, a)).collect();
            let inputs: Vec<_> = pending.filter(|a| a.input.is_some())
                .map(|a| project_for_client(service, client, a)).collect();
            let plans: Vec<_> = snapshot
                .work_plans
                .iter()
                .filter(|p| visible_ids.contains(p.task_id.as_str()))
                .collect();
            let agents: Vec<_> = snapshot
                .agents
                .iter()
                .filter(|a| {
                    !a.internal
                        && client
                            .allowed_agent_ids
                            .as_ref()
                            .map_or(true, |ids| ids.contains(&a.id))
                })
                .map(|a| json!({"id":a.id,"name":a.name,"provider":a.provider,"model":a.model}))
                .collect();
            // Project coordination content belongs to TaskRunner capability.
            // ReadOnly overviews omit board, ideas, plans and build queue.
            let (board, ideas, work_plans, builds) = if client.preset == ExternalMcpPreset::ReadOnly
            {
                (json!(null), json!(null), json!(null), json!(null))
            } else {
                let notes: Vec<_> = snapshot
                    .project_board_messages
                    .iter()
                    .rev()
                    .filter(|m| {
                        m.project_id == id
                            && m.task_id
                                .as_ref()
                                .map_or(true, |tid| visible_ids.contains(tid.as_str()))
                    })
                    .take(10)
                    .collect();
                let summaries: Vec<_> = p.ideas.iter().map(|i| json!({"id":i.id,"title":i.title,"status":i.status,"updatedAt":i.updated_at})).collect();
                let requests: Vec<_> = snapshot
                    .build_requests
                    .iter()
                    .filter(|r| r.project_id == id && visible_ids.contains(r.task_id.as_str()))
                    .collect();
                let runs: Vec<_> = snapshot
                    .build_runs
                    .iter()
                    .filter(|r| {
                        r.project_id == id && visible_ids.contains(r.owner_task_id.as_str())
                    })
                    .collect();
                (
                    json!(notes),
                    json!(summaries),
                    json!(plans),
                    json!({"buildRequests":requests,"buildRuns":runs}),
                )
            };
            let selected: Vec<_> = tasks
                .iter()
                .filter(|t| t.status == "running")
                .chain(tasks.iter().filter(|t| t.status != "running").take(20))
                .map(|t| task_summary(&snapshot, t))
                .collect();
            Ok(
                json!({"project":{"id":p.id,"name":p.name,"boardGuidanceText":p.board_guidance_text}, "agents":agents,"tasks":selected,"pendingApprovals":approvals,"pendingInputs":inputs,"workPlans":work_plans,"recentBoardNotes":board,"ideasSummary":ideas,"buildQueue":builds,"orchestrator":service.project_orchestrator_get(id)?.map(|o| json!({"enabled":o.enabled,"pending":o.pending,"cyclesUsed":o.cycles_used,"maxCycles":o.max_cycles}))}),
            )
        }
        "monitter_list_agents" => {
            if let Some(id) = args.get("project_id") {
                project(&snapshot, client, id.as_str().ok_or("Invalid project_id.")?)?;
            }
            let agents: Vec<_> = snapshot.agents.iter().filter(|a| !a.internal && client.allowed_agent_ids.as_ref().map_or(true, |ids| ids.contains(&a.id)))
                .map(|a| json!({"id":a.id,"name":a.name,"provider":a.provider,"model":a.model,"hostId":a.host_id,"collaborationEnabled":a.collaboration_enabled})).collect();
            Ok(json!({"agents":agents}))
        }
        "monitter_list_tasks" => {
            let id = required(args, "project_id")?;
            project(&snapshot, client, id)?;
            let n = limit(args, 50, 100)?;
            let status = args
                .get("status")
                .map(|v| v.as_str().ok_or("Invalid status."))
                .transpose()?;
            let archived = args
                .get("include_archived")
                .map(|v| v.as_bool().ok_or("Invalid include_archived."))
                .transpose()?
                .unwrap_or(false);
            let mut tasks: Vec<_> = snapshot
                .tasks
                .iter()
                .filter(|t| {
                    t.project_id.as_deref() == Some(id)
                        && visible_task(&snapshot, client, t)
                        && (archived || !t.archived)
                        && status.map_or(true, |s| t.status == s)
                })
                .collect();
            tasks.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
            Ok(
                json!({"tasks":tasks.into_iter().take(n).map(|task| if matches!(&client.project_scope, ProjectScope::SelectedTasks { .. }) { selected_task_summary(task) } else { task_summary(&snapshot, task) }).collect::<Vec<_>>() }),
            )
        }
        "monitter_list_pending_interactions" => {
            let visible: std::collections::HashSet<_> = snapshot
                .tasks
                .iter()
                .filter(|t| visible_task(&snapshot, client, t))
                .map(|t| t.id.as_str())
                .collect();
            let mut interactions: Vec<_> = snapshot.approval_requests.iter()
                .filter(|a| a.status == "pending" && visible.contains(a.task_id.as_str()))
                .take(101).map(|a| project_for_client(service, client, a)).collect();
            let has_more = interactions.len() > 100;
            interactions.truncate(100);
            Ok(json!({"interactions":interactions, "hasMore":has_more}))
        }
        "monitter_get_task_messages" => {
            let id = required(args, "task_id")?;
            if !snapshot
                .tasks
                .iter()
                .any(|t| t.id == id && visible_task(&snapshot, client, t))
            {
                return Err("Task not found or not permitted.".into());
            }
            let n = limit(args, 30, 100)?;
            let before = args
                .get("before_id")
                .map(|v| v.as_str().ok_or("Invalid before_id."))
                .transpose()?;
            let page = service.task_messages(id, before, Some(n as u32))?;
            // The database lookup runs separately from the snapshot. Fail
            // closed if the task was removed, made internal, or moved out of
            // scope while the lookup was in progress.
            let current = service.snapshot()?;
            if !current
                .tasks
                .iter()
                .any(|t| t.id == id && visible_task(&current, client, t))
            {
                return Err("Task not found or not permitted.".into());
            }
            let messages: Vec<_> = page.messages.iter().map(|m| {
                let bounded: String = m.text.chars().take(1000).collect();
                json!({"id":m.id,"role":m.role,"text":bounded,"truncated":m.text.chars().count() > 1000,"createdAt":m.created_at})
            }).collect();
            Ok(
                json!({"messages":messages,"hasMore":page.next_before_id.is_some(),"nextBeforeId":page.next_before_id,"revision":page.revision}),
            )
        }
        "monitter_get_task" => {
            let id = required(args, "task_id")?;
            let task = snapshot
                .tasks
                .iter()
                .find(|t| t.id == id && visible_task(&snapshot, client, t))
                .ok_or("Task not found or not permitted.")?;
            if matches!(&client.project_scope, ProjectScope::SelectedTasks { .. }) {
                let mut result = json!({"task":selected_task_summary(task)});
                if !task.archived && client.preset == ExternalMcpPreset::TaskRunner {
                    result["buildRequests"] = json!(
                        crate::build_queue::eligible_external_requests(&snapshot, id)
                    );
                }
                return Ok(result);
            }
            let pending = snapshot
                .approval_requests
                .iter()
                .filter(|a| a.task_id == id && a.status == "pending");
            let approvals: Vec<_> = pending.clone().filter(|a| a.input.is_none())
                .map(|a| project_for_client(service, client, a)).collect();
            let inputs: Vec<_> = pending.filter(|a| a.input.is_some())
                .map(|a| project_for_client(service, client, a)).collect();
            let events: Vec<_> = snapshot
                .events
                .iter()
                .rev()
                .filter(|e| e.task_id == id)
                .take(20)
                .map(|e| json!({"id":e.id,"kind":e.kind,"title":e.title,"createdAt":e.created_at}))
                .collect();
            let attribution = snapshot
                .events
                .iter()
                .rev()
                .find(|event| event.task_id == id && event.kind == "external_mcp")
                .map(|event| json!({"title":event.title,"createdAt":event.created_at}));
            let queued: Vec<_> = snapshot
                .queued_messages
                .iter()
                .filter(|m| m.task_id == id && (m.status == "queued" || m.status == "sending"))
                .map(|m| json!({"id":m.id,"status":m.status,"createdAt":m.created_at}))
                .collect();
            let plan = if client.preset == ExternalMcpPreset::ReadOnly {
                json!(null)
            } else {
                json!(snapshot
                    .work_plans
                    .iter()
                    .filter(|p| p.task_id == id)
                    .max_by_key(|p| p.updated_at))
            };
            Ok(
                json!({"task":task_summary(&snapshot, task),"pendingApprovals":approvals,"pendingInputs":inputs,"recentEvents":events,"queuedMessages":queued,"workPlan":plan,"externalMcpAttribution":attribution}),
            )
        }
        "monitter_project_board_post" => {
            require_runner(client)?;
            let id = required(args, "project_id")?;
            let request = required(args, "request_id")?;
            let text = required(args, "text")?.trim();
            if request.len() > 128 || text.is_empty() || text.len() > 2000 {
                return Err("Invalid request_id or board note.".into());
            }
            // Namespace caller-supplied request IDs by client so two clients
            // cannot replay or overwrite each other's messages.
            use sha2::{Digest, Sha256};
            let key = format!(
                "ext:{:x}",
                Sha256::digest(format!("{}\0{}", client.id, request).as_bytes())
            );
            let author = format!(
                "External MCP ({})",
                client
                    .name
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(120)
                    .collect::<String>()
            );
            service.mutate_data(None, |data| {
                let state = &mut data.snapshot;
                project(state, client, id)?;
                if !state.settings.project_board_enabled {
                    return Err("Project board is disabled in Settings.".into());
                }
                if let Some(existing) = state
                    .project_board_messages
                    .iter()
                    .find(|m| m.request_id.as_deref() == Some(key.as_str()))
                {
                    if existing.project_id != id || existing.text != text {
                        return Err("Request ID already belongs to a different board note.".into());
                    }
                    return Ok(json!({"message":existing,"idempotent_replay":true}));
                }
                if state
                    .project_board_messages
                    .iter()
                    .filter(|m| m.project_id == id)
                    .count()
                    >= 2000
                {
                    return Err("Project board is full.".into());
                }
                let sequence = state
                    .project_board_messages
                    .iter()
                    .filter(|m| m.project_id == id)
                    .map(|m| m.sequence)
                    .max()
                    .unwrap_or(0)
                    .checked_add(1)
                    .ok_or("Project board sequence limit reached.")?;
                let message = crate::model::ProjectBoardMessage {
                    id: crate::model::id(),
                    project_id: id.into(),
                    task_id: None,
                    agent_id: None,
                    author_name: author,
                    text: text.into(),
                    request_id: Some(key),
                    created_at: crate::model::now(),
                    sequence,
                };
                state.project_board_messages.push(message.clone());
                Ok(json!({"message":message,"idempotent_replay":false}))
            })
        }
        "monitter_project_ideas_add" | "monitter_project_ideas_update" => {
            require_runner(client)?;
            let project_id = required(args, "project_id")?;
            if !project_allowed(client, project_id) {
                return Err("Project not found or not permitted.".into());
            }
            let adding = tool == "monitter_project_ideas_add";
            let idea_id = if adding {
                None
            } else {
                Some(required(args, "idea_id")?.to_owned())
            };
            let title = args
                .get("title")
                .map(|v| v.as_str().ok_or("Invalid title."))
                .transpose()?
                .map(str::to_owned);
            let body = args
                .get("body")
                .map(|v| v.as_str().ok_or("Invalid body."))
                .transpose()?
                .map(str::to_owned);
            if adding && (title.is_none() || body.is_none()) {
                return Err("title and body are required.".into());
            }
            let status = args
                .get("status")
                .map(|v| {
                    serde_json::from_value::<crate::model::ProjectIdeaStatus>(v.clone())
                        .map_err(|_| "Invalid status.")
                })
                .transpose()?;
            let expected = args
                .get("expected_updated_at")
                .map(|v| v.as_i64().ok_or("Invalid expected_updated_at."))
                .transpose()?;
            let actor = crate::model::ProjectIdeaActor {
                kind: "external_mcp".into(),
                id: Some(client.id.clone()),
                name: Some(format!(
                    "External MCP ({})",
                    client
                        .name
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(120)
                        .collect::<String>()
                )),
            };
            service.mutate_data(None, |data| {
                let project = data
                    .snapshot
                    .projects
                    .iter_mut()
                    .find(|p| p.id == project_id)
                    .ok_or("Project not found or not permitted.")?;
                let now = crate::model::now();
                let mut ideas = project.ideas.clone();
                let result = if let Some(id) = idea_id {
                    let idea = ideas
                        .iter_mut()
                        .find(|idea| idea.id == id)
                        .ok_or("Idea not found.")?;
                    if expected.is_some_and(|value| value != idea.updated_at) {
                        return Err("Idea changed; refresh before updating.".into());
                    }
                    let mut next = idea.clone();
                    if let Some(title) = title {
                        next.title = title;
                    }
                    if let Some(body) = body {
                        next.markdown = body;
                    }
                    if let Some(status) = status {
                        next.status = status;
                    }
                    if next.title != idea.title
                        || next.markdown != idea.markdown
                        || next.status != idea.status
                    {
                        next.history.push(crate::model::ProjectIdeaEdit {
                            edited_at: now,
                            edited_by: actor.clone(),
                            title: idea.title.clone(),
                            markdown: idea.markdown.clone(),
                            status: idea.status.clone(),
                            tags: idea.tags.clone(),
                        });
                        while next.history.len() > 8
                            || next
                                .history
                                .iter()
                                .map(|e| e.title.len() + e.markdown.len())
                                .sum::<usize>()
                                > 128 * 1024
                        {
                            next.history.remove(0);
                        }
                        next.updated_at = now.max(idea.updated_at.saturating_add(1));
                        next.updated_by = Some(actor.clone());
                    }
                    *idea = next.clone();
                    next
                } else {
                    let idea = crate::model::ProjectIdea {
                        id: crate::model::id(),
                        title: title.unwrap(),
                        markdown: body.unwrap(),
                        created_at: now,
                        updated_at: now,
                        author_kind: actor.kind.clone(),
                        author_id: actor.id.clone(),
                        author_name: actor.name.clone(),
                        updated_by: Some(actor.clone()),
                        status: status.unwrap_or_default(),
                        ..Default::default()
                    };
                    ideas.push(idea.clone());
                    idea
                };
                crate::project_ideas::validate_ideas(&ideas)?;
                project.ideas_revision = project
                    .ideas_revision
                    .checked_add(1)
                    .ok_or("Idea revision limit reached.")?;
                project.ideas = ideas;
                Ok(json!({"idea":result, "revision":project.ideas_revision}))
            })
        }
        "monitter_project_board_read" => {
            require_runner(client)?;
            let id = required(args, "project_id")?;
            project(&snapshot, client, id)?;
            let n = limit(args, 50, 50)?;
            let after = args
                .get("after_sequence")
                .map(|v| v.as_u64().ok_or("Invalid after_sequence."))
                .transpose()?
                .unwrap_or(0);
            let notes: Vec<_> = snapshot
                .project_board_messages
                .iter()
                .filter(|m| {
                    m.project_id == id
                        && m.sequence > after
                        && m.task_id.as_ref().map_or(true, |tid| {
                            snapshot
                                .tasks
                                .iter()
                                .any(|t| t.id == *tid && visible_task(&snapshot, client, t))
                        })
                })
                .take(n)
                .collect();
            Ok(json!({"notes":notes}))
        }
        "monitter_project_ideas_list" => {
            require_runner(client)?;
            let p = project(&snapshot, client, required(args, "project_id")?)?;
            let ideas: Vec<_> = p.ideas.iter().map(|i| json!({"id":i.id,"title":i.title,"status":i.status,"updatedAt":i.updated_at})).collect();
            Ok(json!({"ideas":ideas}))
        }
        "monitter_project_ideas_read" => {
            require_runner(client)?;
            let p = project(&snapshot, client, required(args, "project_id")?)?;
            let id = required(args, "idea_id")?;
            let idea = p
                .ideas
                .iter()
                .find(|i| i.id == id)
                .ok_or("Idea not found.")?;
            Ok(json!({"idea":idea}))
        }
        "monitter_orchestrator_get" => {
            if client.preset != ExternalMcpPreset::Orchestrator {
                return Err("Orchestrator capability required.".into());
            }
            let id = required(args, "project_id")?;
            project(&snapshot, client, id)?;
            let row = service.project_orchestrator_get(id)?;
            Ok(
                json!({"orchestrator":row,"attribution":row.as_ref().and_then(|row| row.external_attribution())}),
            )
        }
        "monitter_build_queue_list" => {
            require_runner(client)?;
            let id = required(args, "project_id")?;
            project(&snapshot, client, id)?;
            let requests: Vec<_> = snapshot
                .build_requests
                .iter()
                .filter(|r| {
                    r.project_id == id
                        && snapshot
                            .tasks
                            .iter()
                            .any(|t| t.id == r.task_id && visible_task(&snapshot, client, t))
                })
                .collect();
            let runs: Vec<_> = snapshot
                .build_runs
                .iter()
                .filter(|r| {
                    r.project_id == id
                        && snapshot
                            .tasks
                            .iter()
                            .any(|t| t.id == r.owner_task_id && visible_task(&snapshot, client, t))
                })
                .collect();
            Ok(json!({"buildRequests":requests, "buildRuns":runs}))
        }
        "monitter_work_plan_list" => {
            require_runner(client)?;
            let id = required(args, "project_id")?;
            project(&snapshot, client, id)?;
            let task_id = args
                .get("task_id")
                .map(|v| v.as_str().ok_or("Invalid task_id."))
                .transpose()?;
            if let Some(tid) = task_id {
                if !snapshot.tasks.iter().any(|t| {
                    t.id == tid
                        && t.project_id.as_deref() == Some(id)
                        && visible_task(&snapshot, client, t)
                }) {
                    return Err("Task not found or not permitted.".into());
                }
            }
            let plans: Vec<_> = snapshot
                .work_plans
                .iter()
                .filter(|p| {
                    task_id.map_or(true, |id| p.task_id == id)
                        && snapshot.tasks.iter().any(|t| {
                            t.id == p.task_id
                                && t.project_id.as_deref() == Some(id)
                                && visible_task(&snapshot, client, t)
                        })
                })
                .collect();
            Ok(json!({"workPlans":plans}))
        }
        _ => Err("Unsupported external MCP operation.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::external_mcp_store::{ExternalMcpClient, ExternalMcpPreset, ProjectScope};

    fn client(scope: ProjectScope) -> ExternalMcpClient {
        ExternalMcpClient {
            id: "client".into(),
            name: "test".into(),
            token_prefix: String::new(),
            token_hash: String::new(),
            public_key: None,
            enabled: true,
            project_scope: scope,
            preset: ExternalMcpPreset::ReadOnly,
            can_answer_questions: false,
            can_resolve_approvals: false,
            can_decline_file_changes: false,
            can_decline_approvals: false,
            allow_permanent_rules: false,
            allowed_agent_ids: None,
            allowed_sandboxes: None,
            max_concurrent_tasks: Some(8),
            created_at: 0,
            updated_at: 0,
            last_used_at: None,
            last_transport: None,
            expires_at: None,
        }
    }
    #[test]
    fn scope_and_capabilities_fail_closed() {
        let c = client(ProjectScope::AllowList {
            project_ids: vec!["allowed".into()],
        });
        assert!(project_allowed(&c, "allowed"));
        assert!(!project_allowed(&c, "other"));
        assert!(require_runner(&c).is_err());
        assert!(require_runner(&client(ProjectScope::AllProjects)).is_err());
    }
    #[test]
    fn personal_missing_and_internal_tasks_are_hidden() {
        let mut snapshot = crate::model::default_snapshot();
        let agent = snapshot.agents[0].id.clone();
        snapshot
            .projects
            .push(serde_json::from_value(json!({"id":"p", "name":"P", "description":""})).unwrap());
        let mut task: Task = serde_json::from_value(json!({"id":"t", "agentId":agent, "title":"T", "nativeSessionId":null, "status":"idle", "createdAt":0, "updatedAt":0, "parentTaskId":null, "channelId":null, "hostId":"h", "cwd":"/tmp", "provider":"codex", "model":"", "sandbox":"read-only", "projectId":"p"})).unwrap();
        let c = client(ProjectScope::AllProjects);
        assert!(visible_task(&snapshot, &c, &task));
        task.project_id = None;
        assert!(!visible_task(&snapshot, &c, &task));
        task.project_id = Some("missing".into());
        assert!(!visible_task(&snapshot, &c, &task));
        task.project_id = Some("p".into());
        snapshot.agents[0].internal = true;
        assert!(!visible_task(&snapshot, &c, &task));
    }
    #[test]
    fn readonly_overview_does_not_expose_coordination_content() {
        let dir =
            std::env::temp_dir().join(format!("monitter-ext-overview-{}", crate::model::id()));
        let service = Service::open(None, dir).unwrap();
        service
            .mutate(None, |s| {
                s.projects.push(
                    serde_json::from_value(json!({"id":"p", "name":"P", "description":""}))
                        .unwrap(),
                );
                Ok(())
            })
            .unwrap();
        let c = client(ProjectScope::AllowList {
            project_ids: vec!["p".into()],
        });
        let response = external_mcp_dispatch(
            &service,
            &c,
            "monitter_get_project_overview",
            json!({"project_id":"p"}),
        )
        .unwrap();
        assert!(response["recentBoardNotes"].is_null());
        assert!(response["ideasSummary"].is_null());
        assert!(response["workPlans"].is_null());
        assert!(response["buildQueue"].is_null());
        assert!(external_mcp_dispatch(
            &service,
            &c,
            "monitter_get_project_overview",
            json!({"project_id":"other"})
        )
        .is_err());
    }
    #[test]
    fn secret_input_is_not_exposed_by_overview() {
        let dir = std::env::temp_dir().join(format!("monitter-ext-secret-{}", crate::model::id()));
        let service = Service::open(None, dir).unwrap();
        let agent = service.snapshot().unwrap().agents[0].id.clone();
        service.mutate(None, |s| {
            s.projects.push(serde_json::from_value(json!({"id":"p","name":"P","description":""})).unwrap());
            s.tasks.push(serde_json::from_value(json!({"id":"t","agentId":agent,"title":"T","nativeSessionId":null,"status":"running","createdAt":0,"updatedAt":0,"parentTaskId":null,"channelId":null,"hostId":"h","cwd":"/tmp","provider":"codex","model":"","sandbox":"read-only","projectId":"p"})).unwrap());
            s.approval_requests.push(serde_json::from_value(json!({"id":"q","taskId":"t","provider":"codex","runId":"r","tool":"ask_user","summary":"private text","detail":"private text","risk":"low","status":"pending","createdAt":0,"input":{"kind":"questions","questions":[{"id":"q1","header":"private text","question":"private text","isSecret":true}]}})).unwrap());
            Ok(())
        }).unwrap();
        let c = client(ProjectScope::AllProjects);
        let result = external_mcp_dispatch(
            &service,
            &c,
            "monitter_get_project_overview",
            json!({"project_id":"p"}),
        )
        .unwrap();
        assert!(!result.to_string().contains("private text"));
        assert_eq!(result["pendingInputs"][0]["requiresOwner"], true);
        assert!(result["pendingInputs"][0]["questions"].is_null());
        let pending = external_mcp_dispatch(
            &service,
            &c,
            "monitter_list_pending_interactions",
            json!({}),
        )
        .unwrap();
        assert!(!pending.to_string().contains("private text"));
        assert_eq!(pending["interactions"][0]["requiresOwner"], true);
        assert!(external_mcp_dispatch(
            &service,
            &c,
            "monitter_answer_question",
            json!({"request_id":"q", "response":"secret"})
        )
        .is_err());
        assert!(external_mcp_dispatch(
            &service,
            &c,
            "monitter_resolve_approval",
            json!({"approval_id":"q", "decision":"approve_once"})
        )
        .is_err());
    }
    #[test]
    fn board_replay_is_durable_scoped_and_attributed() {
        let dir = std::env::temp_dir().join(format!("monitter-ext-ops-{}", crate::model::id()));
        let service = Service::open(None, dir).unwrap();
        service
            .mutate(None, |s| {
                s.settings.project_board_enabled = true;
                s.projects.push(
                    serde_json::from_value(json!({"id":"p", "name":"P", "description":""}))
                        .unwrap(),
                );
                Ok(())
            })
            .unwrap();
        let mut c = client(ProjectScope::AllowList {
            project_ids: vec!["p".into()],
        });
        c.preset = ExternalMcpPreset::TaskRunner;
        let args = json!({"project_id":"p", "request_id":"r", "text":"hello"});
        let first =
            external_mcp_dispatch(&service, &c, "monitter_project_board_post", args.clone())
                .unwrap();
        let replay =
            external_mcp_dispatch(&service, &c, "monitter_project_board_post", args).unwrap();
        assert_eq!(first["idempotent_replay"], false);
        assert_eq!(replay["idempotent_replay"], true);
        assert_eq!(replay["message"]["authorName"], "External MCP (test)");
        assert!(external_mcp_dispatch(
            &service,
            &c,
            "monitter_project_board_post",
            json!({"project_id":"p", "request_id":"r", "text":"changed"})
        )
        .is_err());
        assert!(external_mcp_dispatch(
            &service,
            &c,
            "monitter_project_board_post",
            json!({"project_id":"other", "request_id":"x", "text":"hello"})
        )
        .is_err());
    }
    #[test]
    fn limits_are_strict_and_bounded() {
        assert_eq!(limit(&json!({}), 30, 100).unwrap(), 30);
        assert!(limit(&json!({"limit":0}), 30, 100).is_err());
        assert!(limit(&json!({"limit":101}), 30, 100).is_err());
        assert!(limit(&json!({"limit":"1"}), 30, 100).is_err());
    }
}

/// Internal long-poll foundation. It is not advertised until transport
/// disconnect handling is also wired and tested.
pub(crate) fn wait_for_task(
    service: &std::sync::Arc<Service>,
    client_id: &str,
    request_id: &str,
    args: &Value,
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    transport_running: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<Value, String> {
    use std::sync::atomic::Ordering;
    use std::time::Duration;
    let task_id = required(args, "task_id")?;
    let timeout = match args.get("timeout_seconds") {
        Some(value) => value
            .as_u64()
            .ok_or("Invalid timeout_seconds.")?
            .clamp(5, 60),
        None => 30,
    };
    let watch = std::cell::OnceCell::new();
    let inspect = || -> Result<Option<Value>, String> {
        if service.stopping.load(Ordering::Acquire) || !transport_running.load(Ordering::Acquire) {
            return Err("Server stopping.".into());
        }
        let client = service
            .external_mcp_store
            .revalidate_client(client_id, crate::model::now())?
            .ok_or("Client disabled or External MCP paused.")?;
        require_runner(&client)?;
        let data = service.committed_data()?;
        let snapshot = &data.snapshot;
        let task = snapshot
            .tasks
            .iter()
            .find(|task| task.id == task_id && visible_task(snapshot, &client, task))
            .ok_or("Task not found or not permitted.")?;
        watch.get_or_init(|| service.mcp_watch(task_id, &client.name));
        let pending: Vec<_> = snapshot
            .approval_requests
            .iter()
            .filter(|a| a.task_id == task_id && a.status == "pending")
            .collect();
        let approvals: Vec<_> = pending
            .iter()
            .filter(|a| a.input.is_none())
            .map(|a| project_for_client(service, &client, a))
            .collect();
        if !approvals.is_empty() {
            return Ok(Some(
                json!({"outcome":"needs_approval","approvals":approvals,"revision":format!("{}:{}", service.revision_epoch, data.revision)}),
            ));
        }
        let inputs: Vec<_> = pending
            .iter()
            .filter(|a| a.input.is_some())
            .map(|a| project_for_client(service, &client, a))
            .collect();
        if !inputs.is_empty() {
            return Ok(Some(
                json!({"outcome":"needs_input","inputs":inputs,"revision":format!("{}:{}", service.revision_epoch, data.revision)}),
            ));
        }
        let queued = snapshot
            .queued_messages
            .iter()
            .filter(|m| m.task_id == task_id && matches!(m.status.as_str(), "queued" | "sending"))
            .count();
        if queued == 0 && matches!(task.status.as_str(), "completed" | "error" | "cancelled") {
            let status = task.status.clone();
            let updated_at = task.updated_at;
            let observed_revision = data.revision;
            let revision = format!("{}:{}", service.revision_epoch, data.revision);
            let last_error = snapshot
                .events
                .iter()
                .rev()
                .find(|e| e.task_id == task_id && e.kind == "error")
                .map(|e| json!({"id":e.id,"title":e.title,"createdAt":e.created_at}));
            drop(data);
            let page = service.task_messages(task_id, None, Some(100))?;
            let latest = page.messages.iter().rev().find(|m| m.role == "assistant").map(|m| json!({"id":m.id,"text":m.text.chars().take(1000).collect::<String>(),"truncated":m.text.chars().count() > 1000,"createdAt":m.created_at}));
            let current = service
                .external_mcp_store
                .revalidate_client(client_id, crate::model::now())?
                .ok_or("Client disabled or External MCP paused.")?;
            require_runner(&current)?;
            let fresh_data = service.committed_data()?;
            if fresh_data.revision != observed_revision {
                return Ok(None);
            }
            let fresh = &fresh_data.snapshot;
            let current_task = fresh
                .tasks
                .iter()
                .find(|t| t.id == task_id && visible_task(fresh, &current, t))
                .ok_or("Task not found or not permitted.")?;
            if current_task.status != status
                || current_task.updated_at != updated_at
                || fresh
                    .approval_requests
                    .iter()
                    .any(|a| a.task_id == task_id && a.status == "pending")
                || fresh.queued_messages.iter().any(|m| {
                    m.task_id == task_id && matches!(m.status.as_str(), "queued" | "sending")
                })
            {
                return Ok(None);
            }
            return Ok(Some(
                json!({"outcome":status,"revision":revision,"latestAssistantMessage":latest,"lastErrorEvent":last_error}),
            ));
        }
        Ok(None)
    };
    if let Some(result) = service.external_mcp_wait.wait_with_cancel(
        client_id,
        request_id,
        Duration::from_secs(timeout),
        cancelled,
        inspect,
    )? {
        return Ok(result);
    }
    let client = service
        .external_mcp_store
        .revalidate_client(client_id, crate::model::now())?
        .ok_or("Client disabled or External MCP paused.")?;
    require_runner(&client)?;
    let data = service.committed_data()?;
    let task = data
        .snapshot
        .tasks
        .iter()
        .find(|task| task.id == task_id && visible_task(&data.snapshot, &client, task))
        .ok_or("Task not found or not permitted.")?;
    let queued = data
        .snapshot
        .queued_messages
        .iter()
        .filter(|m| m.task_id == task_id && matches!(m.status.as_str(), "queued" | "sending"))
        .count();
    Ok(
        json!({"outcome":"timeout","taskStatus":task.status,"revision":format!("{}:{}", service.revision_epoch, data.revision),"queuedCount":queued}),
    )
}

#[cfg(test)]
mod wait_tests {
    use super::*;
    use crate::external_mcp_store::{ExternalMcpClientInput, ExternalMcpPreset, ProjectScope};
    #[test]
    fn scoped_wait_wakes_for_completion_and_rechecks_revocation() {
        let root = std::env::temp_dir().join(format!("external-mcp-wait-{}", uuid::Uuid::new_v4()));
        let service = Service::open(None, root.clone()).unwrap();
        let agent = service.snapshot().unwrap().agents[0].id.clone();
        service.mutate(None, |s| {
            s.projects.push(serde_json::from_value(json!({"id":"p","name":"P","description":""})).unwrap());
            s.tasks.push(serde_json::from_value(json!({"id":"t","agentId":agent,"title":"T","nativeSessionId":null,"status":"running","createdAt":0,"updatedAt":0,"parentTaskId":null,"channelId":null,"hostId":"h","cwd":"/tmp","provider":"codex","model":"","sandbox":"read-only","projectId":"p"})).unwrap());
            Ok(())
        }).unwrap();
        let mut settings = service.external_mcp_store.projection().unwrap().settings;
        settings.enabled = true;
        let config = service
            .external_mcp_store
            .save_settings(&settings.revision.clone(), settings)
            .unwrap();
        let input = ExternalMcpClientInput {
            name: "fixture".into(),
            public_key: None,
            enabled: true,
            project_scope: ProjectScope::AllProjects,
            preset: ExternalMcpPreset::TaskRunner,
            can_answer_questions: false,
            can_resolve_approvals: false,
            can_decline_file_changes: false,
            can_decline_approvals: false,
            allow_permanent_rules: false,
            allowed_agent_ids: None,
            allowed_sandboxes: None,
            max_concurrent_tasks: Some(1),
            expires_at: None,
        };
        let client = service
            .external_mcp_store
            .create_client(&config.settings.revision, input, crate::model::now())
            .unwrap();
        let id = client.config.clients[0].id.clone();
        let worker_service = service.clone();
        let worker_id = id.clone();
        let worker = std::thread::spawn(move || {
            wait_for_task(
                &worker_service,
                &worker_id,
                "request",
                &json!({"task_id":"t","timeout_seconds":5}),
                std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
            )
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while service.mcp_presence.labels().is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(service.mcp_presence.labels().get("t").map(String::as_str), Some("Agent: fixture — watching"));
        service
            .mutate(Some("t".into()), |s| {
                s.tasks.iter_mut().find(|t| t.id == "t").unwrap().status = "completed".into();
                Ok(())
            })
            .unwrap();
        assert_eq!(worker.join().unwrap().unwrap()["outcome"], "completed");
        assert!(service.mcp_presence.labels().is_empty());
        service
            .external_mcp_store
            .delete_client(&client.config.settings.revision, &id)
            .unwrap();
        assert!(wait_for_task(
            &service,
            &id,
            "revoked",
            &json!({"task_id":"t"}),
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true))
        )
        .is_err());
        drop(service);
        std::fs::remove_dir_all(root).unwrap();
    }
}
