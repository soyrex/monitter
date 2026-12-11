//! Native Claude stream-json steering. A write is provisional until replay or
//! a result boundary establishes which Monitter run owns the already sent frame.
use crate::{
    Message, RunEvent, Service, adapters, id, now, resolve_attachment_ids,
    runner::{PendingClaudeSteer, RunControl},
};
use serde_json::Value;
use std::sync::Arc;

impl Service {
    pub(crate) fn send_claude_steer(self: &Arc<Self>, task_id: &str, text: &str, queued_id: &str) {
        let control = self.resident_control(task_id).ok().flatten();
        let result = (|| {
            let control = control
                .as_ref()
                .ok_or("Claude has no resident running turn.")?;
            let mut pending = control
                .claude_pending_steers
                .lock()
                .map_err(|_| "Claude steer lock failed.")?;
            // Recheck after taking the same gate used by the result reader.
            if !control.is_active() || control.is_cancelled() {
                return Err("Claude has no resident running turn.".to_string());
            }
            let run_id = control.current_run_id()?;
            control.send_control(&adapters::claude::user_frame(text).to_string())?;
            pending.push_back(PendingClaudeSteer {
                queued_message_id: queued_id.into(),
                text: text.into(),
                run_id,
            });
            Ok(())
        })();
        if let Err(error) = result {
            self.restore_claude_steer(task_id, queued_id, &error);
            self.dispatch_queued(task_id);
        }
    }

    fn restore_claude_steer(&self, task_id: &str, queued_id: &str, reason: &str) {
        let _ = self.mutate(Some(task_id.into()), |state| {
            if let Some(row) = state
                .queued_messages
                .iter_mut()
                .find(|m| m.task_id == task_id && m.id == queued_id && m.status == "sending")
            {
                row.status = "queued".into();
                row.error = Some(reason.into());
                state.events.push(Arc::new(RunEvent {
                    id: id(),
                    task_id: task_id.into(),
                    kind: "status".into(),
                    title: "Claude could not steer; message queued".into(),
                    detail: reason.into(),
                    created_at: now(),
                }));
            }
            Ok(())
        });
    }

    pub(crate) fn restore_pending_claude_steers(&self, task_id: &str, control: &Arc<RunControl>) {
        if let Ok(mut pending) = control.claude_pending_steers.lock() {
            for entry in pending.drain(..) {
                self.restore_claude_steer(
                    task_id,
                    &entry.queued_message_id,
                    "Claude exited before the steered message was read",
                );
            }
        }
    }

    // Same durable acceptance boundary used by the other steer transports:
    // replace the sending row only after provider acknowledgement, with an
    // exact registry/run owner check before touching the transcript.
    fn accept_claude_steer(
        &self,
        task_id: &str,
        control: &Arc<RunControl>,
        entry: &PendingClaudeSteer,
        next_turn: bool,
    ) -> Result<(), String> {
        self.mutate_data(Some(task_id.into()), |data| {
            let runs = self.runs.lock().map_err(|_| "Run registry unavailable")?;
            if control.is_cancelled()
                || control.current_run_id()? != entry.run_id
                || !runs
                    .tasks
                    .get(task_id)
                    .is_some_and(|c| Arc::ptr_eq(c, control))
            {
                return Err("Claude steer no longer owns this run.".into());
            }
            let task = data
                .snapshot
                .tasks
                .iter()
                .find(|t| t.id == task_id && t.status == "running")
                .ok_or("Claude turn ended.")?;
            let ix = data
                .snapshot
                .queued_messages
                .iter()
                .position(|m| {
                    m.task_id == task_id && m.id == entry.queued_message_id && m.status == "sending"
                })
                .ok_or("Pending Claude steer is unavailable.")?;
            let queued = &data.snapshot.queued_messages[ix];
            let attachments = resolve_attachment_ids(
                &data.attachments,
                &task.host_id,
                &task.cwd,
                &queued.attachment_ids,
            )?;
            let queued = data.snapshot.queued_messages.remove(ix);
            if let Some(name) = &queued.external_mcp_sender_name {
                data.mcp_turn_senders.entry(task_id.to_owned()).or_default().insert(name.clone());
            }
            data.snapshot.messages.push(Message {
                id: queued.id,
                task_id: task_id.into(),
                role: "user".into(),
                text: queued.text,
                created_at: queued.created_at,
                attachments,
                external_mcp_sender_name: queued.external_mcp_sender_name,
                sender_agent_id: None,
                collaboration_id: None,
                stream_status: None,
                phase: None,
                response_metadata: None,
            });
            data.snapshot.events.push(Arc::new(RunEvent {
                id: id(),
                task_id: task_id.into(),
                kind: "status".into(),
                title: if next_turn {
                    "Follow-up delivered to next Claude turn"
                } else {
                    "Follow-up steered into active Claude turn"
                }
                .into(),
                detail: String::new().into(),
                created_at: now(),
            }));
            Ok(())
        })
    }

    pub(crate) fn claude_steer_replay(
        self: &Arc<Self>,
        task_id: &str,
        control: &Arc<RunControl>,
        value: &Value,
    ) {
        let Some(text) = adapters::claude::replay_text(value) else {
            return;
        };
        let Ok(mut pending) = control.claude_pending_steers.lock() else {
            return;
        };
        let Ok(mut promoted) = control.claude_promoted_echoes.lock() else {
            return;
        };
        if promoted.front() == Some(&text) {
            promoted.pop_front();
            return;
        }
        if let Some(entry) = pending.front().filter(|entry| entry.text == text) {
            if self
                .accept_claude_steer(task_id, control, entry, false)
                .is_ok()
            {
                pending.pop_front();
            }
        }
    }

    pub(crate) fn claude_steer_result(
        self: &Arc<Self>,
        task_id: &str,
        control: &Arc<RunControl>,
        failed: bool,
    ) {
        let Ok(mut pending) = control.claude_pending_steers.lock() else {
            return;
        };
        if let Some(entry) = pending.front().cloned() {
            self.mark_usage_final(task_id);
            if self
                .accept_claude_steer(task_id, control, &entry, true)
                .is_ok()
            {
                // The frame is already on stdin. Adopt it, never send it again.
                if let Ok((run_id, _)) = control.begin_run() {
                    pending.pop_front();
                    for entry in pending.iter_mut() {
                        entry.run_id = run_id.clone();
                    }
                    if let Ok(mut echoes) = control.claude_promoted_echoes.lock() {
                        echoes.push_back(entry.text);
                    }
                    self.work_log_register_run(task_id, control);
                }
            }
            return;
        }
        self.complete_resident_turn_outcome(task_id, control, failed);
        drop(pending);
        self.dispatch_queued(task_id);
    }
}
