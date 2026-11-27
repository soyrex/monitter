//! Protocol fixtures only; never launches a real Claude session.
use crate::{model::CreateTaskInput, runner::RunControl, *};
use serde_json::json;
use std::{
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};

struct Fixture {
    service: Arc<Service>,
    task: String,
    control: Arc<RunControl>,
    frames: mpsc::Receiver<String>,
}
impl Fixture {
    fn new() -> Self {
        let service = Service::open(
            None,
            std::env::temp_dir().join(format!("monitter-claude-steer-{}", id())),
        )
        .unwrap();
        let agent = service.snapshot().unwrap().agents[0].id.clone();
        let task = service
            .create_task(CreateTaskInput {
                agent_id: agent,
                title: "claude steer fixture".into(),
                native_session_id: None,
                parent_task_id: None,
                channel_id: None,
                project_id: None,
                cwd: None,
                model_settings: None,
                sandbox: None,
            })
            .unwrap()
            .id;
        service
            .mutate_data(None, |data| {
                let task = data
                    .snapshot
                    .tasks
                    .iter_mut()
                    .find(|t| t.id == task)
                    .unwrap();
                task.provider = "claude".into();
                task.status = "running".into();
                task.sandbox = "harness-configured".into();
                Ok(())
            })
            .unwrap();
        let mut child = Command::new("/bin/cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let control = RunControl::new(false);
        control.begin_run().unwrap();
        control.install(child, stdin).unwrap();
        control.mark_resident();
        service
            .runs
            .lock()
            .unwrap()
            .tasks
            .insert(task.clone(), control.clone());
        let (tx, frames) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                if tx.send(line.unwrap()).is_err() {
                    break;
                }
            }
        });
        Self {
            service,
            task,
            control,
            frames,
        }
    }
    fn steer(&self, text: &str) {
        self.service
            .accept_send_inner(
                self.task.clone(),
                text.into(),
                vec![],
                None,
                Some("steer"),
                None,
                None,
            )
            .unwrap();
        let frame: serde_json::Value =
            serde_json::from_str(&self.frames.recv_timeout(Duration::from_secs(2)).unwrap())
                .unwrap();
        assert_eq!(
            frame.pointer("/message/content").and_then(|v| v.as_str()),
            Some(text)
        );
    }
    fn replay(&self, text: &str) {
        self.service.claude_steer_replay(&self.task, &self.control, &json!({"type":"user", "isReplay":true, "message":{"content":[{"type":"text","text":text}]}}));
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.control.terminate_owned();
    }
}

#[test]
fn claude_steered_at_tool_boundary_stays_in_same_run() {
    let f = Fixture::new();
    let run = f.control.current_run_id().unwrap();
    f.steer("change course");
    f.replay("change course");
    assert_eq!(f.control.current_run_id().unwrap(), run);
    assert!(f.service.snapshot().unwrap().queued_messages.is_empty());
    assert_eq!(
        f.service
            .snapshot()
            .unwrap()
            .messages
            .iter()
            .filter(|m| m.text == "change course")
            .count(),
        1
    );
    f.service.claude_steer_result(&f.task, &f.control, false);
    assert_eq!(
        f.service
            .snapshot()
            .unwrap()
            .tasks
            .iter()
            .find(|t| t.id == f.task)
            .unwrap()
            .status,
        "completed"
    );
}

#[test]
fn claude_result_before_replay_adopts_exactly_one_turn_without_resend() {
    let f = Fixture::new();
    let first = f.control.current_run_id().unwrap();
    f.steer("next turn");
    f.service.claude_steer_result(&f.task, &f.control, false);
    let second = f.control.current_run_id().unwrap();
    assert_ne!(first, second);
    assert!(f.control.is_active());
    f.replay("next turn");
    assert_eq!(f.control.current_run_id().unwrap(), second);
    assert!(f.frames.recv_timeout(Duration::from_millis(100)).is_err());
    assert_eq!(
        f.service
            .snapshot()
            .unwrap()
            .messages
            .iter()
            .filter(|m| m.text == "next turn")
            .count(),
        1
    );
    f.service.claude_steer_result(&f.task, &f.control, false);
    assert_eq!(f.control.current_run_id().unwrap(), second);
    assert!(f.control.is_idle());
}

#[test]
fn claude_exit_or_cancel_returns_unread_steers_to_fifo_with_reason() {
    for cancel in [false, true] {
        let f = Fixture::new();
        f.steer("unread");
        if cancel {
            f.control.cancel();
        }
        f.service.restore_pending_claude_steers(&f.task, &f.control);
        let state = f.service.snapshot().unwrap();
        let queued = state
            .queued_messages
            .iter()
            .find(|m| m.text == "unread")
            .unwrap();
        assert_eq!(queued.status, "queued");
        assert_eq!(
            queued.error.as_deref(),
            Some("Claude exited before the steered message was read")
        );
        assert!(
            state
                .events
                .iter()
                .any(|e| e.detail.contains("Claude exited before"))
        );
        assert!(!f.control.has_pending_claude_steers());
    }
}

#[test]
fn claude_normal_replay_never_duplicates_messages_or_tool_results() {
    let f = Fixture::new();
    f.service
        .mutate(Some(f.task.clone()), |state| {
            state
                .tasks
                .iter_mut()
                .find(|t| t.id == f.task)
                .unwrap()
                .status = "completed".into();
            Ok(())
        })
        .unwrap();
    let accepted = f
        .service
        .accept_send_inner(
            f.task.clone(),
            "normal send".into(),
            vec![],
            None,
            None,
            None,
            None,
        )
        .unwrap();
    assert!(accepted.is_some());
    let before = f.service.snapshot().unwrap().messages.len();
    for content in [
        json!("normal send"),
        json!([{"type":"text","text":"normal send"}]),
        json!([{"type":"tool_result","content":"must be hidden"}]),
    ] {
        let event = json!({"type":"user", "isReplay":true, "message":{"content":content}});
        assert!(adapters::claude::parse_event(&event).is_empty());
        f.service.claude_steer_replay(&f.task, &f.control, &event);
    }
    assert_eq!(f.service.snapshot().unwrap().messages.len(), before);
    assert!(!adapters::claude::parse_event(&json!({"type":"user","message":{"content":[{"type":"tool_result","content":"real tool result"}]}})).is_empty());
}

#[test]
fn claude_multiple_identical_pending_frames_keep_fifo_and_echo_order() {
    let f = Fixture::new();
    f.steer("same");
    f.steer("same");
    f.service.claude_steer_result(&f.task, &f.control, false);
    let run = f.control.current_run_id().unwrap();
    assert_eq!(f.service.snapshot().unwrap().queued_messages.len(), 1);
    // A stale completed status must not allow automatic FIFO dispatch while
    // another already-written frame remains provisional.
    f.service.dispatch_queued(&f.task);
    f.replay("same");
    assert_eq!(f.service.snapshot().unwrap().queued_messages.len(), 1);
    f.replay("unrelated");
    assert_eq!(f.service.snapshot().unwrap().queued_messages.len(), 1);
    f.replay("same");
    assert!(f.service.snapshot().unwrap().queued_messages.is_empty());
    assert_eq!(f.control.current_run_id().unwrap(), run);
    assert!(f.frames.recv_timeout(Duration::from_millis(100)).is_err());
}

#[test]
fn claude_steer_without_resident_turn_returns_to_fifo() {
    let f = Fixture::new();
    f.control.retire_acp_transport();
    f.service
        .accept_send_inner(
            f.task.clone(),
            "no resident".into(),
            vec![],
            None,
            Some("steer"),
            None,
            None,
        )
        .unwrap();
    let state = f.service.snapshot().unwrap();
    let row = state
        .queued_messages
        .iter()
        .find(|m| m.text == "no resident")
        .unwrap();
    assert_eq!(row.status, "queued");
    assert!(row.error.as_deref().unwrap().contains("resident"));
    assert!(f.frames.recv_timeout(Duration::from_millis(100)).is_err());
}
