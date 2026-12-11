use super::*;
use crate::model::{CreateTaskInput, QueuedMessage, WorkPlan, WorkPlanItem};
use std::{fs, path::PathBuf, time::Duration};

struct Fx {
    service: Arc<Service>,
    root: PathBuf,
    agent_id: String,
}
impl Drop for Fx {
    fn drop(&mut self) {
        self.service.cleanup();
        let _ = fs::remove_dir_all(&self.root);
    }
}

const PROJECT: &str = "11111111-1111-4111-8111-111111111111";

fn fx(name: &str) -> Fx {
    let root = std::env::temp_dir().join(format!("monitter-orch-tasks-{name}-{}", id()));
    fs::create_dir_all(&root).unwrap();
    let service = Service::open(None, root.clone()).unwrap();
    let agent_id = service.snapshot().unwrap().agents[0].id.clone();
    Fx { service, root, agent_id }
}

fn chat(f: &Fx, title: &str, project: Option<&str>, session: Option<&str>) -> String {
    let task = f.service.create_task(CreateTaskInput {
        agent_id: f.agent_id.clone(), title: title.into(),
        native_session_id: session.map(str::to_owned), parent_task_id: None, channel_id: None,
        project_id: None, cwd: None, model_settings: None, sandbox: None,
    }).unwrap();
    f.service.mutate(None, |s| {
        let t = s.tasks.iter_mut().find(|t| t.id == task.id).unwrap();
        t.project_id = project.map(str::to_owned);
        t.status = "idle".into();
        Ok(())
    }).unwrap();
    task.id
}

fn orchestrator(f: &Fx) -> String {
    let caller = chat(f, "Orchestrator", Some(PROJECT), None);
    f.service.mutate(None, |s| {
        let t = s.tasks.iter_mut().find(|t| t.id == caller).unwrap();
        t.status = "running".into();
        t.sandbox = "workspace-write".into();
        Ok(())
    }).unwrap();
    let row: crate::project_orchestrator::ProjectOrchestrator = serde_json::from_value(json!({
        "projectId": PROJECT, "agentId": f.agent_id, "modelId": null, "mandate": "m",
        "intervalSeconds": 60, "maxCycles": 2, "enabled": true, "taskId": caller,
        "cyclesUsed": 0, "lastRunAt": null, "lastError": null, "pending": false
    })).unwrap();
    f.service.project_orchestrators.rows.lock().unwrap().push(row);
    caller
}

fn args(task: &str, request: &str) -> Map<String, Value> {
    json!({"task_id": task, "request_id": request}).as_object().unwrap().clone()
}
fn wake_args(task: &str, request: &str, restore: bool) -> Map<String, Value> {
    let mut a = args(task, request);
    a.insert("message".into(), json!("Please finish and close your plan."));
    a.insert("restore_archived".into(), json!(restore));
    a
}
fn state(f: &Fx, id: &str) -> Task {
    f.service.snapshot().unwrap().tasks.into_iter().find(|t| t.id == id).unwrap()
}
fn plan(f: &Fx, task: &str, status: &str, item: &str) {
    f.service.mutate(None, |s| {
        s.work_plans.push(WorkPlan {
            id: id(), task_id: task.into(), request_id: id(), title: "p".into(), status: status.into(),
            items: vec![WorkPlanItem { id: "i".into(), title: "i".into(), status: item.into(), note: None, updated_at: 1 }],
            summary: None, created_at: 1, updated_at: 1, closed_at: None,
        });
        Ok(())
    }).unwrap();
}

fn fake_codex(f: &Fx) -> (PathBuf, PathBuf) {
    let prompt = f.root.join("prompt");
    let script = f.root.join("fake-codex");
    fs::write(&script, r##"#!/usr/bin/env node
const fs = require('node:fs');
const path = require('node:path');
const readline = require('node:readline');
const directory = path.dirname(process.argv[1]);
const send = value => process.stdout.write(JSON.stringify(value) + '\n');
readline.createInterface({ input: process.stdin }).on('line', line => {
  const request = JSON.parse(line);
  if (request.method === 'initialize') send({ id: request.id, result: {} });
  if (request.method === 'thread/resume') {
    if (request.params.threadId !== 'native-session') process.exit(2);
    send({ id: request.id, result: { thread: { id: 'native-session' } } });
  }
  if (request.method === 'turn/start') {
    fs.appendFileSync(path.join(directory, 'prompt'), request.params.input[0].text + '\n---\n');
    send({ id: request.id, result: { turn: { id: 't' } } });
    send({ method: 'item/completed', params: { threadId: 'native-session', turnId: 't', item: { id: 'reply', type: 'agentMessage', text: 'plan closed' } } });
    send({ method: 'turn/completed', params: { threadId: 'native-session', turn: { id: 't', status: 'completed' } } });
  }
});
"##).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
    }
    (prompt, script)
}

#[test]
fn validation_bounds_and_rejects_unknown_fields() {
    let ok = json!({"task_id": PROJECT, "message": "m", "request_id": "r"});
    assert!(validate_args("wake_task", &ok).is_ok());
    for bad in [
        json!({"task_id": "nope", "message": "m", "request_id": "r"}),
        json!({"task_id": PROJECT, "message": " ", "request_id": "r"}),
        json!({"task_id": PROJECT, "message": "x".repeat(2001), "request_id": "r"}),
        json!({"task_id": PROJECT, "message": "m", "request_id": "r", "extra": 1}),
        json!({"task_id": PROJECT, "message": "m", "request_id": "r", "restore_archived": "yes"}),
    ] {
        assert!(validate_args("wake_task", &bad).is_err(), "{bad}");
    }
    assert!(validate_args("archive_task", &json!({"task_id": PROJECT, "request_id": "r", "reason": "done"})).is_ok());
    assert!(validate_args("archive_task", &json!({"task_id": PROJECT, "request_id": "r", "message": "x"})).is_err());
}

#[test]
fn permissions_scope_to_orchestrator_same_project_and_not_self() {
    let f = fx("perms");
    let caller = orchestrator(&f);
    let plain = chat(&f, "Plain", Some(PROJECT), Some("s"));
    let target = chat(&f, "Target", Some(PROJECT), Some("s"));
    let foreign = chat(&f, "Foreign", Some("22222222-2222-4222-8222-222222222222"), Some("s"));
    let unscoped = chat(&f, "Unscoped", None, Some("s"));
    // Ordinary chats are not orchestrators.
    let denied = f.service.archive_task_protocol(&plain, &args(&target, "r1")).unwrap_err();
    assert!(denied.contains("Only the project orchestrator"), "{denied}");
    assert!(f.service.wake_task_protocol(&plain, &wake_args(&target, "r1", false)).is_err());
    for other in [&foreign, &unscoped] {
        assert!(f.service.archive_task_protocol(&caller, &args(other, "r2")).unwrap_err().contains("project"));
        assert!(f.service.wake_task_protocol(&caller, &wake_args(other, "r2", false)).unwrap_err().contains("project"));
    }
    assert!(f.service.archive_task_protocol(&caller, &args(&caller, "r3")).unwrap_err().contains("own chat"));
    assert!(f.service.wake_task_protocol(&caller, &wake_args(&caller, "r3", false)).unwrap_err().contains("own chat"));
    // Read-only orchestrators cannot mutate.
    f.service.mutate(None, |s| { s.tasks.iter_mut().find(|t| t.id == caller).unwrap().sandbox = "read-only".into(); Ok(()) }).unwrap();
    assert!(f.service.archive_task_protocol(&caller, &args(&target, "r4")).unwrap_err().contains("Read-only"));
    assert!(!state(&f, &target).archived);
}

#[test]
fn archive_refuses_active_and_unresolved_then_is_idempotent_and_reversible() {
    let f = fx("archive");
    let caller = orchestrator(&f);
    let running = chat(&f, "Running", Some(PROJECT), Some("s"));
    f.service.mutate(None, |s| { s.tasks.iter_mut().find(|t| t.id == running).unwrap().status = "running".into(); Ok(()) }).unwrap();
    assert!(f.service.archive_task_protocol(&caller, &args(&running, "a1")).unwrap_err().contains("active"));

    let planned = chat(&f, "Planned", Some(PROJECT), Some("s"));
    plan(&f, &planned, "active", "pending");
    assert!(f.service.archive_task_protocol(&caller, &args(&planned, "a2")).unwrap_err().contains("work plan"));
    assert!(!state(&f, &planned).archived);

    let queued = chat(&f, "Queued", Some(PROJECT), Some("s"));
    f.service.mutate(None, |s| {
        s.queued_messages.push(QueuedMessage {
            id: id(), task_id: queued.clone(), text: "q".into(), attachment_ids: vec![], status: "queued".into(),
            error: None, created_at: 1, channel_id: None, external_mcp_sender_name: None, sender_agent_id: None, origin: None,
            external_mcp_client_id: None,
        });
        Ok(())
    }).unwrap();
    assert!(f.service.archive_task_protocol(&caller, &args(&queued, "a3")).unwrap_err().contains("protected"));

    let done = chat(&f, "Done", Some(PROJECT), Some("s"));
    plan(&f, &done, "closed", "completed");
    let first = f.service.archive_task_protocol(&caller, &args(&done, "a4")).unwrap();
    assert_eq!(first["status"], "archived");
    assert_eq!(first["changed"], true);
    assert!(state(&f, &done).archived);
    // Exact retry replays; changed details with the same id conflict.
    let retry = f.service.archive_task_protocol(&caller, &args(&done, "a4")).unwrap();
    assert_eq!(retry["replayed"], true);
    assert_eq!(retry["status"], "archived");
    let mut changed = args(&done, "a4");
    changed.insert("reason".into(), json!("other"));
    assert!(f.service.archive_task_protocol(&caller, &changed).unwrap_err().contains("request_id"));
    // A new request on an archived chat is an accurate no-op.
    let again = f.service.archive_task_protocol(&caller, &args(&done, "a5")).unwrap();
    assert_eq!(again["status"], "already_archived");
    assert_eq!(again["changed"], false);
    // Reversible with the existing restore path; history untouched.
    f.service.set_task_archived(&done, false).unwrap();
    assert!(!state(&f, &done).archived);
    assert!(f.service.snapshot().unwrap().events.iter().any(|e| e.task_id == done && e.title == "Chat archived by project orchestrator"));
}

#[test]
fn wake_refuses_unsuitable_targets() {
    let f = fx("wake-refusals");
    let caller = orchestrator(&f);
    let archived = chat(&f, "Archived", Some(PROJECT), Some("s"));
    f.service.set_task_archived(&archived, true).unwrap();
    let err = f.service.wake_task_protocol(&caller, &wake_args(&archived, "w1", false)).unwrap_err();
    assert!(err.contains("restore_archived"), "{err}");
    assert!(state(&f, &archived).archived, "refusal must not restore");

    let running = chat(&f, "Running", Some(PROJECT), Some("s"));
    f.service.mutate(None, |s| { s.tasks.iter_mut().find(|t| t.id == running).unwrap().status = "running".into(); Ok(()) }).unwrap();
    assert!(f.service.wake_task_protocol(&caller, &wake_args(&running, "w2", false)).unwrap_err().contains("active turn"));

    let sessionless = chat(&f, "No session", Some(PROJECT), None);
    assert!(f.service.wake_task_protocol(&caller, &wake_args(&sessionless, "w3", false)).unwrap_err().contains("native session"));
}

#[test]
fn wake_restores_archived_task_resumes_session_and_replays_retries() {
    let f = fx("wake-run");
    let caller = orchestrator(&f);
    let (prompt, script) = fake_codex(&f);
    let target = chat(&f, "Owner", Some(PROJECT), Some("native-session"));
    plan(&f, &target, "active", "in_progress");
    f.service.mutate_data(None, |d| { d.task_hosts.get_mut(&target).unwrap().codex_path = script.display().to_string(); Ok(()) }).unwrap();
    f.service.set_task_archived(&target, true).unwrap();

    let woken = f.service.wake_task_protocol(&caller, &wake_args(&target, "w9", true)).unwrap();
    assert_eq!((woken["status"].as_str(), woken["restored"].as_bool()), (Some("woken"), Some(true)));
    for _ in 0..100 {
        if state(&f, &target).status != "running" && prompt.exists() { break; }
        std::thread::sleep(Duration::from_millis(100));
    }
    let after = state(&f, &target);
    assert!(!after.archived);
    assert_eq!(after.native_session_id.as_deref(), Some("native-session"));
    assert_eq!(after.status, "completed");
    let sent = fs::read_to_string(&prompt).unwrap();
    assert!(sent.contains("[Project orchestrator wake] Please finish and close your plan."), "{sent}");
    // Plan ownership is untouched.
    assert!(f.service.snapshot().unwrap().work_plans.iter().any(|p| p.task_id == target && p.status == "active"));

    let turns = || fs::read_to_string(&prompt).unwrap().matches("---").count();
    assert_eq!(turns(), 1);
    let retry = f.service.wake_task_protocol(&caller, &wake_args(&target, "w9", true)).unwrap();
    assert_eq!(retry["replayed"], true);
    assert_eq!(retry["restored"], true);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(turns(), 1, "retry must not start another turn");
    assert!(f.service.wake_task_protocol(&caller, &wake_args(&target, "w9", false)).unwrap_err().contains("request_id"));
}

fn wait_idle(f: &Fx, task: &str, prompt: &PathBuf) {
    for _ in 0..100 {
        if state(f, task).status != "running" && prompt.exists() { break; }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Alex's motivating case: an archived, idle former coordinator chat (its row was
/// replaced) that still owns an active work plan.
fn prior_coordinator(f: &Fx, session: &str) -> String {
    let prior = chat(f, &format!("Project coordinator ({PROJECT})"), Some(PROJECT), Some(session));
    plan(f, &prior, "active", "in_progress");
    f.service.set_task_archived(&prior, true).unwrap();
    prior
}

#[test]
fn prior_coordinator_with_stale_plan_wakes_for_bookkeeping_without_authority_or_cycle() {
    let f = fx("prior-wake");
    let caller = orchestrator(&f);
    let (prompt, script) = fake_codex(&f);
    let prior = prior_coordinator(&f, "native-session");
    f.service.mutate_data(None, |d| { d.task_hosts.get_mut(&prior).unwrap().codex_path = script.display().to_string(); Ok(()) }).unwrap();
    assert!(!f.service.project_orchestrators.is_coordinator_task(&prior).unwrap());
    let cycles_before = serde_json::to_value(&*f.service.project_orchestrators.rows.lock().unwrap()).unwrap();

    // Already archived: archive is an accurate no-op, not an error.
    let noop = f.service.archive_task_protocol(&caller, &args(&prior, "p0")).unwrap();
    assert_eq!((noop["status"].as_str(), noop["changed"].as_bool()), (Some("already_archived"), Some(false)));
    // Without restore_archived the archived chat is not touched.
    assert!(f.service.wake_task_protocol(&caller, &wake_args(&prior, "p1", false)).unwrap_err().contains("restore_archived"));
    let woken = f.service.wake_task_protocol(&caller, &wake_args(&prior, "p2", true)).unwrap();
    assert_eq!((woken["status"].as_str(), woken["restored"].as_bool(), woken["priorCoordinator"].as_bool()), (Some("woken"), Some(true), Some(true)));
    wait_idle(&f, &prior, &prompt);
    let sent = fs::read_to_string(&prompt).unwrap();
    assert!(sent.contains("[Project orchestrator wake] Please finish"), "{sent}");
    assert!(sent.contains("no longer the project coordinator"), "{sent}");
    assert!(!sent.contains(crate::project_orchestrator::COORDINATOR_ROLE), "no inherited coordinator role");
    // No automatic cycle or row change; the plan is still the prior chat's.
    assert_eq!(serde_json::to_value(&*f.service.project_orchestrators.rows.lock().unwrap()).unwrap(), cycles_before);
    assert!(f.service.snapshot().unwrap().work_plans.iter().any(|p| p.task_id == prior && p.status == "active"));
    // No loop: the woken chat has no coordinator authority over anyone.
    let other = chat(&f, "Other", Some(PROJECT), Some("s"));
    assert!(f.service.wake_task_protocol(&prior, &wake_args(&other, "p3", false)).unwrap_err().contains("Only the project orchestrator"));
    assert!(f.service.archive_task_protocol(&prior, &args(&other, "p4")).unwrap_err().contains("Only the project orchestrator"));
    assert!(f.service.wake_task_protocol(&prior, &wake_args(&caller, "p5", false)).is_err());
}

#[test]
fn finished_prior_coordinator_archives_but_current_coordinator_stays_protected() {
    let f = fx("prior-archive");
    let caller = orchestrator(&f);
    let prior = chat(&f, &format!("Project coordinator ({PROJECT})"), Some(PROJECT), Some("s"));
    plan(&f, &prior, "closed", "completed");
    let done = f.service.archive_task_protocol(&caller, &args(&prior, "pa1")).unwrap();
    assert_eq!(done["status"], "archived");
    assert!(state(&f, &prior).archived);
    // A second current-coordinator row in the project is never a valid target.
    let current = chat(&f, "Second coordinator", Some(PROJECT), Some("s"));
    let row: crate::project_orchestrator::ProjectOrchestrator = serde_json::from_value(json!({
        "projectId": PROJECT, "agentId": f.agent_id, "modelId": null, "mandate": "m",
        "intervalSeconds": 60, "maxCycles": 2, "enabled": false, "taskId": current,
        "cyclesUsed": 0, "lastRunAt": null, "lastError": null, "pending": false
    })).unwrap();
    f.service.project_orchestrators.rows.lock().unwrap().push(row);
    assert!(f.service.archive_task_protocol(&caller, &args(&current, "pa2")).unwrap_err().contains("current coordinator"));
    assert!(f.service.wake_task_protocol(&caller, &wake_args(&current, "pa3", false)).unwrap_err().contains("current coordinator"));
    assert!(!state(&f, &current).archived);
}
