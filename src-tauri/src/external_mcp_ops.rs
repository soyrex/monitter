//! Narrow projections for external MCP. The caller must authenticate the current
//! grant on every call; a previously authenticated client is not a lease.
use crate::external_mcp_store::{ExternalMcpClient, ExternalMcpPreset, ProjectScope};
use crate::model::{Snapshot, Task};
use crate::Service;
use serde_json::{json, Value};

fn project_allowed(client: &ExternalMcpClient, id: &str) -> bool {
    match &client.project_scope {
        ProjectScope::AllProjects => true,
        ProjectScope::AllowList { project_ids } => project_ids.iter().any(|p| p == id),
    }
}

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

fn visible_task(snapshot: &Snapshot, client: &ExternalMcpClient, task: &Task) -> bool {
    task.project_id
        .as_deref()
        .is_some_and(|id| project(snapshot, client, id).is_ok())
        && snapshot
            .agents
            .iter()
            .any(|a| a.id == task.agent_id && !a.internal)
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
fn task_summary(task: &Task) -> Value {
    json!({"id":task.id,"title":task.title,"agentId":task.agent_id,"status":task.status,
        "archived":task.archived,"pinned":task.pinned,"cwd":task.cwd,
        "createdAt":task.created_at,"updatedAt":task.updated_at})
}
fn require_runner(client: &ExternalMcpClient) -> Result<(), String> {
    if client.preset == ExternalMcpPreset::ReadOnly {
        Err("Task runner capability required.".into())
    } else {
        Ok(())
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
    let snapshot = service.snapshot()?;
    match tool {
        "monitter_list_projects" => {
            let projects: Vec<_> = snapshot
                .projects
                .iter()
                .filter(|p| project_allowed(client, &p.id))
                .map(|p| json!({"id":p.id,"name":p.name,"boardGuidanceText":p.board_guidance_text}))
                .collect();
            Ok(json!({"projects":projects}))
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
            Ok(json!({"tasks":tasks.into_iter().take(n).map(task_summary).collect::<Vec<_>>() }))
        }
        "monitter_get_task" => {
            let id = required(args, "task_id")?;
            let task = snapshot
                .tasks
                .iter()
                .find(|t| t.id == id && visible_task(&snapshot, client, t))
                .ok_or("Task not found or not permitted.")?;
            Ok(json!({"task":task_summary(task)}))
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
            Ok(json!({"orchestrator": service.project_orchestrator_get(id)?}))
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
    fn limits_are_strict_and_bounded() {
        assert_eq!(limit(&json!({}), 30, 100).unwrap(), 30);
        assert!(limit(&json!({"limit":0}), 30, 100).is_err());
        assert!(limit(&json!({"limit":101}), 30, 100).is_err());
        assert!(limit(&json!({"limit":"1"}), 30, 100).is_err());
    }
}
