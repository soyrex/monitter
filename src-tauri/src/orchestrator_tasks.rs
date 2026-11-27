//! Orchestrator-only targeted `wake_task` and `archive_task`.
//!
//! Both operate on an existing chat in the caller's own project, reuse the
//! normal resume/restore/archive paths, and record a per-caller receipt keyed by
//! `request_id` so retries report the original outcome instead of repeating it.
use crate::{
    auto_archive::{apply, select, Selection},
    model::{id, now, RunEvent, Snapshot, Task},
    Service,
};
use serde_json::{json, Map, Value};
use std::{collections::HashSet, sync::Arc};

const MAX_MESSAGE_CHARS: usize = 2000;
const MAX_REASON_CHARS: usize = 240;
const WAKE_PREFIX: &str = "[Project orchestrator wake] ";

fn receipt_title(tool: &str) -> &'static str {
    if tool == "wake_task" { "Orchestrator wake receipt" } else { "Orchestrator archive receipt" }
}

pub(crate) fn validate_args(tool: &str, args: &Value) -> Result<(), String> {
    let args = args.as_object().ok_or("Tool arguments must be an object.")?;
    let allowed: &[&str] = match tool {
        "wake_task" => &["task_id", "message", "request_id", "restore_archived"],
        "archive_task" => &["task_id", "request_id", "reason"],
        _ => return Err("Unknown orchestrator task tool.".into()),
    };
    if args.keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err("Tool arguments include unsupported fields.".into());
    }
    let text = |key: &str, max: usize, required: bool| -> Result<(), String> {
        match args.get(key) {
            None if !required => Ok(()),
            Some(Value::String(value))
                if !value.trim().is_empty()
                    && value.chars().count() <= max
                    && !value.contains('\0') => Ok(()),
            _ => Err(format!("{key} must be a nonempty string of at most {max} characters.")),
        }
    };
    if !args.get("task_id").and_then(Value::as_str).is_some_and(|v| uuid::Uuid::parse_str(v).is_ok()) {
        return Err("task_id must be a UUID.".into());
    }
    text("request_id", 128, true)?;
    if args["request_id"].as_str().is_some_and(|v| v.chars().any(char::is_control)) {
        return Err("request_id must not contain control characters.".into());
    }
    if tool == "wake_task" {
        text("message", MAX_MESSAGE_CHARS, true)?;
        if args.get("restore_archived").is_some_and(|v| !v.is_boolean()) {
            return Err("restore_archived must be a boolean.".into());
        }
    } else {
        text("reason", MAX_REASON_CHARS, false)?;
    }
    Ok(())
}

/// Title given to chats the scheduler creates as a project's coordinator.
fn is_coordinator_titled(task: &Task, project: &str) -> bool {
    task.title == format!("Project coordinator ({project})")
}

/// Appended to wakes of a former coordinator chat: it is an ordinary chat now.
const PRIOR_COORDINATOR_NOTICE: &str = "\n\nNote: you are a former project coordinator chat and are no longer the project coordinator. This wake is for finishing and closing your own work plan (bookkeeping) only; do not delegate, wake, archive or coordinate other chats.";

/// Snapshot-only authorization: orchestrator caller, same project, not self,
/// ordinary (non-internal) target. Coordination authority follows the
/// project's *current* coordinator row only, so an archived/inactive prior
/// coordinator chat (a replaced row or a stale conversation) is an ordinary
/// target. Returns the target.
fn authorize(
    service: &Service,
    snapshot: &Snapshot,
    caller: &str,
    target_id: &str,
) -> Result<Task, String> {
    let caller_task = snapshot.tasks.iter().find(|t| t.id == caller).ok_or("Collaboration caller task was not found.")?;
    if !service.project_orchestrators.is_coordinator_task(caller)? {
        return Err("Only the project orchestrator chat can wake or archive other chats.".into());
    }
    if caller_task.sandbox == "read-only" {
        return Err("Read-only tasks cannot wake or archive chats.".into());
    }
    if caller == target_id {
        return Err("An orchestrator cannot target its own chat.".into());
    }
    let project = caller_task.project_id.as_deref().ok_or("The orchestrator chat is not in a project.")?;
    let target = snapshot.tasks.iter().find(|t| t.id == target_id).ok_or("Target task was not found.")?;
    if target.project_id.as_deref() != Some(project) {
        return Err("Target task is not in the orchestrator's project.".into());
    }
    if snapshot.agents.iter().any(|a| a.id == target.agent_id && a.internal) {
        return Err("Internal tasks cannot be targeted.".into());
    }
    if service.project_orchestrators.is_coordinator_task(target_id)? {
        return Err("A project's current coordinator chat cannot be targeted.".into());
    }
    Ok(target.clone())
}

fn find_receipt(snapshot: &Snapshot, caller: &str, tool: &str, request_id: &str) -> Option<Value> {
    snapshot.events.iter().rev().find_map(|event| {
        if event.task_id != caller || event.title != receipt_title(tool) { return None; }
        let value: Value = serde_json::from_str(&event.detail).ok()?;
        (value["requestId"] == request_id).then_some(value)
    })
}

/// Same request_id must carry the same request; otherwise it is a conflict.
fn replay(snapshot: &Snapshot, caller: &str, tool: &str, request_id: &str, fingerprint: &Value) -> Result<Option<Value>, String> {
    let Some(receipt) = find_receipt(snapshot, caller, tool, request_id) else { return Ok(None) };
    if receipt["fingerprint"] != *fingerprint {
        return Err("request_id was already used with different details.".into());
    }
    let mut outcome = receipt["outcome"].clone();
    outcome["replayed"] = json!(true);
    Ok(Some(outcome))
}

fn record(service: &Service, caller: &str, tool: &str, request_id: &str, fingerprint: &Value, outcome: &Value) -> Result<(), String> {
    service.mutate(None, |snapshot| {
        snapshot.events.push(Arc::new(RunEvent {
            id: id(),
            task_id: caller.into(),
            kind: "status".into(),
            title: receipt_title(tool).into(),
            detail: json!({"requestId":request_id,"fingerprint":fingerprint,"outcome":outcome}).to_string().into(),
            created_at: now(),
        }));
        Ok(())
    })?;
    Ok(())
}

impl Service {
    pub(crate) fn wake_task_protocol(self: &Arc<Self>, caller: &str, args: &Map<String, Value>) -> Result<Value, String> {
        validate_args("wake_task", &Value::Object(args.clone()))?;
        let target_id = args["task_id"].as_str().unwrap().to_owned();
        let message = args["message"].as_str().unwrap().trim().to_owned();
        let request_id = args["request_id"].as_str().unwrap().to_owned();
        let restore = args.get("restore_archived").and_then(Value::as_bool).unwrap_or(false);
        let fingerprint = json!({"taskId":target_id,"message":message,"restoreArchived":restore});

        let target = {
            let data = self.committed_data()?;
            if let Some(done) = replay(&data.snapshot, caller, "wake_task", &request_id, &fingerprint)? {
                return Ok(done);
            }
            let target = authorize(self, &data.snapshot, caller, &target_id)?;
            if target.status == "running" {
                return Err("Target task already has an active turn; use send_message to add context.".into());
            }
            if target.archived && !restore {
                return Err("Target task is archived. Retry with restore_archived: true to restore and wake it.".into());
            }
            if target.native_session_id.is_none() {
                return Err("Target task has no native session to resume.".into());
            }
            target
        };
        let prior_coordinator = is_coordinator_titled(&target, target.project_id.as_deref().unwrap_or_default());
        let restored = target.archived;
        if restored {
            self.set_task_archived(&target_id, false)?;
        }
        // Same owned runner and session as a user resume; plan ownership stays
        // with the original task ID.
        let notice = if prior_coordinator { PRIOR_COORDINATOR_NOTICE } else { "" };
        let text = format!("{WAKE_PREFIX}{message}{notice}");
        if let Err(error) = self.resume_with_text(target_id.clone(), text) {
            return Err(if restored {
                format!("{error} (the task was restored from the archive; retrying with the same request_id is safe)")
            } else {
                error
            });
        }
        let outcome = json!({"status":"woken","taskId":target_id,"restored":restored,"priorCoordinator":prior_coordinator,"replayed":false});
        record(self, caller, "wake_task", &request_id, &fingerprint, &outcome)?;
        Ok(outcome)
    }

    pub(crate) fn archive_task_protocol(self: &Arc<Self>, caller: &str, args: &Map<String, Value>) -> Result<Value, String> {
        validate_args("archive_task", &Value::Object(args.clone()))?;
        let target_id = args["task_id"].as_str().unwrap().to_owned();
        let request_id = args["request_id"].as_str().unwrap().to_owned();
        let reason = args.get("reason").and_then(Value::as_str).map(|r| r.trim().to_owned());
        let fingerprint = json!({"taskId":target_id,"reason":reason});

        let outcome = self.mutate(None, |snapshot| {
            if let Some(done) = replay(snapshot, caller, "archive_task", &request_id, &fingerprint)? {
                return Ok(done);
            }
            let target = authorize(self, snapshot, caller, &target_id)?;
            let time = now();
            if target.archived {
                return Ok(json!({"status":"already_archived","taskId":target_id,"changed":false,"replayed":false}));
            }
            if target.status == "running" {
                return Err("Target task is active; it cannot be archived.".into());
            }
            // Unresolved work plans: refuse until the owner closes them.
            if snapshot.work_plans.iter().any(|p| p.task_id == target_id && p.status == "active") {
                return Err("Target task has an unresolved work plan; wake it to finish and close the plan first.".into());
            }
            let runs = self.runs.lock().map_err(|_| "Monitter run registry lock failed.")?;
            let residents: HashSet<&str> = runs.tasks.keys().map(String::as_str).collect();
            // Reuse the retention protections (queued/streaming/approvals/
            // collaborations/subagents/worktree changes) with age disabled.
            let selection = select(snapshot, &residents, Some((target.project_id.as_deref(), 1)), i64::MAX / 2);
            if !selection.matches.iter().any(|m| m.id == target_id) {
                let why = selection.skipped_tasks.iter().find(|(id, _)| *id == target_id).map(|(_, r)| *r).unwrap_or("not_eligible");
                return Err(format!("Target task is protected from archiving ({why})."));
            }
            let single = Selection {
                matches: selection.matches.into_iter().filter(|m| m.id == target_id).collect(),
                ..Selection::default()
            };
            let note = format!(
                "Archived by project orchestrator {caller}. Reason: {}. History preserved; chat can be restored.",
                reason.as_deref().unwrap_or("finished")
            );
            apply(snapshot, &single, time, Some(caller), Some(&note))?;
            let outcome = json!({"status":"archived","taskId":target_id,"changed":true,"replayed":false});
            snapshot.events.push(Arc::new(RunEvent {
                id: id(), task_id: caller.into(), kind: "status".into(),
                title: receipt_title("archive_task").into(),
                detail: json!({"requestId":request_id,"fingerprint":fingerprint,"outcome":outcome}).to_string().into(),
                created_at: time,
            }));
            Ok(outcome)
        })?;
        Ok(outcome)
    }
}

#[cfg(test)]
#[path = "orchestrator_tasks_tests.rs"]
mod tests;
