//! Durable, ownership-checked boundary for local and SSH Codex app-server transports.
use crate::{
    model::*,
    runner::{Parsed, RunControl},
    *,
};
use serde_json::{json, Value};
use std::sync::{atomic::Ordering, Arc, Weak};

impl Service {
    /// Replace a dead ACP stdio owner without releasing this task's saved
    /// native-session claim.  The old reader may still be unwinding, so this
    /// is deliberately compare-and-swap by `Arc` identity: its Drop handler
    /// must never remove the replacement from the registry.
    pub(crate) fn replace_acp_transport(
        &self,
        task_id: &str,
        old: &Arc<RunControl>,
    ) -> Result<Arc<RunControl>, String> {
        if self.stopping.load(Ordering::Acquire) || old.is_cancelled() {
            return Err("ACP transport recovery was stopped.".into());
        }
        let _writer = self.state_writes.lock()
            .map_err(|_| "Monitter state writer lock failed.".to_string())?;
        // Match cancellation's data -> runs ordering so it cannot cancel the
        // old owner between validation and the replacement CAS.
        let data = self
            .data
            .lock()
            .map_err(|_| "Monitter state lock failed.".to_string())?;
        let task = data
            .snapshot
            .tasks
            .iter()
            .find(|task| task.id == task_id)
            .cloned()
            .ok_or("Task was not found.")?;
        let host = data
            .task_hosts
            .get(task_id)
            .cloned()
            .ok_or("Task host was not found.")?;
        if task.provider != "acp" || task.archived {
            return Err("ACP transport recovery is no longer available for this chat.".into());
        }
        if task.native_session_id.is_none() {
            return Err("ACP transport closed before a saved session was established; send a new message to start a fresh chat.".into());
        }
        let mut runs = self
            .runs
            .lock()
            .map_err(|_| "Monitter run registry lock failed.".to_string())?;
        if self.stopping.load(Ordering::Acquire) || old.is_cancelled() {
            return Err("ACP transport recovery was stopped.".into());
        }
        if !runs
            .tasks
            .get(task_id)
            .is_some_and(|current| Arc::ptr_eq(current, old))
        {
            return Err("ACP transport was already replaced or stopped.".into());
        }
        let replacement = RunControl::new(host.kind == "ssh");
        // Publish a recoverable resident owner atomically with the registry
        // replacement. A fresh send then waits for its bounded session-load
        // handshake instead of attempting a competing reserve_run.  The
        // handshake is an active operation even though its preceding durable
        // prompt was interrupted; this also lets Stop fence this exact owner.
        replacement.begin_run()?;
        replacement.mark_acp_transport();
        replacement.mark_resident();
        runs.tasks.insert(task_id.into(), replacement.clone());
        // Keep the exact task-owned native session reservation.  A recovery
        // never changes session identity or opens a replacement session.
        if let Some(native) = task.native_session_id.as_deref() {
            runs.native_sessions
                .insert(native_session_key(&task, &host, native), task_id.into());
        }
        Ok(replacement)
    }

    fn app_server_mutate<R>(
        &self,
        task_id: &str,
        control: &Arc<RunControl>,
        turn_id: Option<&str>,
        f: impl FnOnce(&mut ServiceData, &mut RunRegistry) -> Result<R, String>,
    ) -> Result<R, String> {
        self.mutate_data(Some(task_id.into()), |data| {
            let mut runs = self.runs.lock().map_err(|_| "Run registry unavailable")?;
            if control.is_cancelled()
                || control.is_planned_retirement()
                || turn_id.is_some_and(|turn| !control.matches_app_server_turn(turn))
                || !runs
                    .tasks
                    .get(task_id)
                    .is_some_and(|current| Arc::ptr_eq(current, control))
                || !data
                    .snapshot
                    .tasks
                    .iter()
                    .any(|task| task.id == task_id && task.status == "running")
            {
                return Err("Resident transport no longer owns this chat.".into());
            }
            f(data, &mut runs)
        })
    }

    /// Adopt a fresh provider-driven continuation on this resident writer only.
    /// This does not enqueue/send a user message or change native goal state.
    pub(crate) fn adopt_app_server_continuation(
        &self,
        task_id: &str,
        control: &Arc<RunControl>,
        thread_id: &str,
        turn_id: &str,
    ) -> Result<(), String> {
        self.mutate_data(Some(task_id.into()), |data| {
            let runs = self.runs.lock().map_err(|_| "Run registry unavailable")?;
            let task = data
                .snapshot
                .tasks
                .iter_mut()
                .find(|task| task.id == task_id)
                .ok_or("Task not found")?;
            if task.provider != "codex"
                || task.archived
                || task.status != "completed"
                || task.native_session_id.as_deref() != Some(thread_id)
                || !runs
                    .tasks
                    .get(task_id)
                    .is_some_and(|owner| Arc::ptr_eq(owner, control))
            {
                return Err("Native continuation no longer owns this chat.".into());
            }
            control.adopt_native_continuation(thread_id, turn_id)?;
            task.status = "running".into();
            task.updated_at = now();
            data.snapshot.events.push(Arc::new(RunEvent {
                id: id(),
                task_id: task_id.into(),
                kind: "status".into(),
                title: "turn.started".into(),
                detail: "Native provider continuation".into(),
                created_at: now(),
            }));
            Ok(())
        })
    }

    pub(crate) fn app_server_message(
        &self,
        task_id: &str,
        control: &Arc<RunControl>,
        turn_id: &str,
        item_id: &str,
        text: &str,
        phase: Option<&str>,
        complete: bool,
        response_metadata: Option<AssistantResponseMetadata>,
    ) -> Result<(), String> {
        if text.len() > 2 * 1024 * 1024 || item_id.len() > 512 {
            return Err("Resident transport reply exceeds the supported size.".into());
        }
        let phase = phase
            .filter(|value| matches!(*value, "commentary" | "final_answer"))
            .map(str::to_owned);
        // The resident Monitter Admin lane must never persist prompt text or
        // replies into the snapshot. Route the streamed assistant text into
        // the process-local broker and return without touching `messages`,
        // `events`, `channels`, or any other durable record. Both streaming
        // deltas and completed items are buffered; the broker finalises the
        // accumulated text when the owner terminates the turn.
        if self.is_internal_admin_task(task_id) {
            // Do not let a late frame from an old resident owner leak into
            // the broker after a cold wake. It remains transcript-invisible,
            // but has the same ownership/turn fence as ordinary messages.
            self.app_server_mutate(task_id, control, Some(turn_id), |_, _| Ok(()))?;
            self.admin_turn_broker
                .capture_app_server_item_owned(task_id, control, item_id, text);
            return Ok(());
        }
        self.app_server_mutate(task_id, control, Some(turn_id), |data, _| {
            // Keep provider identifiers runtime-only. Persist normal local UUIDs,
            // including in messages projected to shared visitors.
            let message_id = {
                let mut ids = self
                    .app_server_message_ids
                    .lock()
                    .map_err(|_| "Message identities unavailable")?;
                let key = (task_id.into(), turn_id.into(), item_id.into());
                if !ids.contains_key(&key)
                    && ids.keys().filter(|(task, _, _)| task == task_id).count() >= 1024
                {
                    return Err("Too many message items in one Codex turn.".into());
                }
                ids.entry(key).or_insert_with(id).clone()
            };
            // A Mona ACP turn can explicitly finish an assistant message before
            // its enclosing `session/prompt` result arrives. Keep ordinary late
            // chunks idempotent, but allow that authoritative result to attach
            // its model/usage/Jev metadata to the already-complete message.
            if response_metadata.is_none()
                && data
                    .snapshot
                    .messages
                    .get_by_id(&message_id).map_err(|error| error.to_string())?
                    .is_some_and(|m| m.stream_status.as_deref() == Some("complete"))
            {
                return Ok(());
            }
            let images = if complete {
                self.pending_codex_images
                    .lock()
                    .map_err(|_| "Image state unavailable")?
                    .get(task_id)
                    .cloned()
                    .unwrap_or_default()
            } else {
                vec![]
            };
            let existing = data.snapshot.messages.index_of_id(&message_id).map_err(|error| error.to_string())?;
            let message = if let Some(index) = existing {
                let mut message = data.snapshot.messages.get_mut_tracked(index).ok_or("Message index is missing")?;
                message.text = text.into();
                if phase.is_some() {
                    message.phase.clone_from(&phase);
                }
                message.stream_status =
                    Some(if complete { "complete" } else { "streaming" }.into());
                if complete && !images.is_empty() {
                    message.attachments = images;
                }
                if complete && response_metadata.is_some() {
                    message.response_metadata.clone_from(&response_metadata);
                }
                message.clone()
            } else {
                let message = Message {
                    id: message_id,
                    task_id: task_id.into(),
                    role: "assistant".into(),
                    text: text.into(),
                    created_at: now(),
                    external_mcp_sender_name: None,
                    sender_agent_id: None,
                    collaboration_id: None,
                    attachments: images,
                    phase,
                    response_metadata: if complete { response_metadata } else { None },
                    stream_status: Some(if complete { "complete" } else { "streaming" }.into()),
                };
                data.snapshot.messages.push(message.clone());
                message
            };
            let task = data
                .snapshot
                .tasks
                .iter_mut()
                .find(|task| task.id == task_id)
                .ok_or("Task not found")?;
            task.updated_at = now();
            if complete && !data.blocked_channel_deliveries.contains(task_id) {
                if let Some(channel) = data.snapshot.channels.iter_mut().find(|channel| {
                    Some(&channel.id) == task.channel_id.as_ref()
                        && channel.agent_ids.contains(&task.agent_id)
                }) {
                    if channel.messages.index_of_id(&message.id).map_err(|error| error.to_string())?.is_none() {
                        channel.messages.push(ChannelMessage {
                            id: message.id,
                            role: "assistant".into(),
                            agent_id: Some(task.agent_id.clone()),
                            text: message.text,
                            created_at: message.created_at,
                            task_id: Some(task_id.into()),
                            attachments: Vec::new(),
                        });
                    }
                }
            }
            Ok(())
        })?;
        if complete {
            self.pending_codex_images
                .lock()
                .map_err(|_| "Image state unavailable")?
                .remove(task_id);
        }
        Ok(())
    }

    /// Attach ACP output to its actual message item, not a task-wide image queue.
    pub(crate) fn acp_message_image(
        &self,
        task_id: &str,
        control: &Arc<RunControl>,
        turn_id: &str,
        item_id: &str,
        data_base64: &str,
    ) -> Result<(), String> {
        let mut image = attachments::generated_image(data_base64)?;
        image.path = "Generated by ACP agent".into();
        self.app_server_mutate(task_id, control, Some(turn_id), |data, _| {
            let ids = self
                .app_server_message_ids
                .lock()
                .map_err(|_| "Message identities unavailable")?;
            let id = ids
                .get(&(task_id.into(), turn_id.into(), item_id.into()))
                .ok_or("ACP image message is missing")?;
            let mut message = data
                .snapshot
                .messages
                .get_by_id_mut(id).map_err(|error| error.to_string())?
                .ok_or("ACP image message is missing")?;
            if message.attachments.len() >= 4 {
                return Err("Too many images in one ACP message.".into());
            }
            message.attachments.push(image);
            Ok(())
        })
    }

    pub(crate) fn capture_codex_observation(
        &self, task_id: &str, control: &Arc<RunControl>, turn_id: &str,
        fact: crate::codex_app_server::CodexObservation,
    ) -> Result<(), String> {
        if self.is_internal_admin_task(task_id) { return Ok(()); }
        let detail = serde_json::to_string(&fact).map_err(|error| error.to_string())?;
        self.app_server_mutate(task_id, control, Some(turn_id), |data, _| {
            // Exact normalized source facts deduplicate retransmissions while
            // preserving distinct status/exit outcomes for the same item.
            if data.snapshot.events.iter().rev().any(|event| event.task_id == task_id
                && event.kind == "codexObservation" && event.detail.as_ref() == detail) { return Ok(()); }
            // The durable primary key also deduplicates items after a long
            // turn has pushed the original observation out of the live tail.
            use sha2::{Digest, Sha256};
            let mut digest = Sha256::new();
            for part in ["monitter/codex/observation/v1", task_id, detail.as_str()] {
                digest.update((part.len() as u64).to_be_bytes());
                digest.update(part.as_bytes());
            }
            let mut bytes = [0; 16];
            bytes.copy_from_slice(&digest.finalize()[..16]);
            let event_id = uuid::Builder::from_custom_bytes(bytes).into_uuid().to_string();
            if data.snapshot.events.has_omitted_rows && self.store.event_by_id(&event_id)?.is_some() {
                return Ok(());
            }
            let title = fact.event_type.clone();
            data.snapshot.events.push(Arc::new(RunEvent { id: event_id, task_id: task_id.into(),
                kind: "codexObservation".into(), title, detail: detail.into(), created_at: now() }));
            Ok(())
        })
    }

    pub(crate) fn app_server_event(
        &self,
        task_id: &str,
        control: &Arc<RunControl>,
        turn_id: Option<&str>,
        parsed: Parsed,
    ) -> Result<(), String> {
        // The resident Monitter Admin lane is activity-invisible, but its
        // native session is durable state needed for a later cold wake.
        if self.is_internal_admin_task(task_id) {
            let native = parsed.native_session_id.as_deref();
            self.app_server_mutate(task_id, control, turn_id, |data, runs| {
                if let Some(native) = native {
                    let task = data
                        .snapshot
                        .tasks
                        .iter_mut()
                        .find(|task| task.id == task_id)
                        .ok_or("Task not found")?;
                    if task
                        .native_session_id
                        .as_deref()
                        .is_some_and(|old| old != native)
                    {
                        return Err(
                            "The resident transport changed this chat's native session ID.".into(),
                        );
                    }
                    task.native_session_id = Some(native.into());
                    let host = data.task_hosts.get(task_id).ok_or("Task host not found")?;
                    let key = native_session_key(task, host, native);
                    if runs
                        .native_sessions
                        .get(&key)
                        .is_some_and(|owner| owner != task_id)
                    {
                        return Err(
                            "This native Codex session already has another active Monitter writer."
                                .into(),
                        );
                    }
                    runs.native_sessions.insert(key, task_id.into());
                }
                Ok(())
            })?;
            return Ok(());
        }
        if let Some((kind, _, detail)) = parsed.event.as_ref() {
            if kind == "usage" {
                self.capture_usage(task_id, detail)?;
            }
        }
        let subagent_updates = parsed
            .event
            .as_ref()
            .filter(|(kind, _, _)| kind == "subagent" || kind == "claude_result")
            .and_then(|(_, _, detail)| serde_json::from_str(detail).ok())
            .map(|value: Value| {
                let mut updates = crate::runner::parse_codex_subagent_updates(&value, task_id);
                updates.extend(crate::runner::parse_acp_subagent_updates(&value, task_id));
                updates.extend(crate::runner::parse_claude_subagent_updates(&value, task_id));
                updates
            })
            .unwrap_or_default();
        let assignment_source = subagent_reconciliation::AssignmentSource::capture(task_id, control);
        let older_sibling_ids = self.app_server_mutate(task_id, control, turn_id, |data, runs| {
            let task = data
                .snapshot
                .tasks
                .iter_mut()
                .find(|task| task.id == task_id)
                .ok_or("Task not found")?;
            if let Some(native) = parsed.native_session_id {
                if task
                    .native_session_id
                    .as_ref()
                    .is_some_and(|existing| existing != &native)
                {
                    return Err(
                        "The resident transport changed this chat's native session ID.".into(),
                    );
                }
                let host = data.task_hosts.get(task_id).ok_or("Task host not found")?;
                let key = native_session_key(task, host, &native);
                if runs
                    .native_sessions
                    .get(&key)
                    .is_some_and(|owner| owner != task_id)
                {
                    return Err("Another chat owns this native session.".into());
                }
                runs.native_sessions.insert(key, task_id.into());
                task.native_session_id = Some(native);
            }
            let observed_at = now();
            let older_sibling_ids = if subagent_updates.is_empty() {
                Vec::new()
            } else {
                data.snapshot.subagent_sessions.iter()
                    .filter(|row| row.source == "codex" && row.parent_task_id == task_id
                        && !matches!(row.status.as_str(), "completed" | "error" | "interrupted"))
                    .map(|row| row.id.clone()).collect::<Vec<_>>()
            };
            let mut assigned = false;
            for update in subagent_updates {
                if parsed.event.as_ref().is_some_and(|(kind, _, _)| kind == "claude_result")
                    && !data.snapshot.subagent_sessions.iter().any(|row| row.id == update.id && row.parent_task_id == task_id) { continue; }
                assigned |= upsert_task_subagent_session(
                    &mut data.snapshot, update, observed_at,
                );
            }
            if let Some((kind, title, detail)) = parsed.event.filter(|(kind, _, _)| kind != "claude_result") {
                if kind == "computer_image" {
                    match attachments::generated_image(&detail) {
                        Ok(image) => {
                            let mut pending = self
                                .pending_codex_images
                                .lock()
                                .map_err(|_| "Image state unavailable")?;
                            let images = pending.entry(task_id.into()).or_default();
                            if images.len() >= 4 {
                                data.snapshot.events.push(Arc::new(RunEvent {
                                    id: id(),
                                    task_id: task_id.into(),
                                    kind: "warning".into(),
                                    title: "Codex image preview omitted".into(),
                                    detail: "Four image previews are already pending. The provider turn continues.".into(),
                                    created_at: now(),
                                }));
                            } else {
                                images.push(image);
                            }
                        }
                        Err(_) => {
                            // Keep the rejected image bytes out of durable
                            // events. Rendering limits and malformed previews
                            // are visible warnings; authority and write errors
                            // from this fenced mutation still propagate.
                            data.snapshot.events.push(Arc::new(RunEvent {
                                id: id(),
                                task_id: task_id.into(),
                                kind: "warning".into(),
                                title: "Codex image preview omitted".into(),
                                detail: "An image preview exceeded the inline limits or could not be decoded. The provider turn continues.".into(),
                                created_at: now(),
                            }));
                        }
                    }
                } else {
                    data.snapshot.events.push(Arc::new(RunEvent {
                        id: id(),
                        task_id: task_id.into(),
                        kind,
                        title,
                        detail: detail.into(),
                        created_at: now(),
                    }));
                }
            }
            Ok(if assigned { older_sibling_ids } else { Vec::new() })
        })?;
        if let Some(source) = assignment_source.as_ref() {
            self.queue_subagent_assignment_check(source, &older_sibling_ids);
        }
        Ok(())
    }

    /// Capture one entry of a native ACP subagent's inline transcript. Unlike
    /// Codex, an ACP subagent has no separately re-queryable thread, so this
    /// is the only durable record of its conversation; it is deliberately
    /// small (see `model::append_subagent_transcript_entry`).
    pub(crate) fn append_subagent_transcript_entry(
        &self,
        task_id: &str,
        control: &Arc<RunControl>,
        turn_id: Option<&str>,
        subagent_id: &str,
        role: &str,
        text: String,
    ) -> Result<(), String> {
        if text.trim().is_empty() {
            return Ok(());
        }
        self.app_server_mutate(task_id, control, turn_id, |data, _runs| {
            append_subagent_transcript_entry(
                &mut data.snapshot.subagent_transcripts,
                subagent_id,
                SubagentTranscriptEntry {
                    id: id(),
                    role: role.into(),
                    text,
                    created_at: now(),
                },
            );
            Ok(())
        })
    }

    /// A `turn/steer` acknowledgement makes the locally durable pending
    /// record a real user message in the active native turn. The record is
    /// intentionally retained until this confirmation: a rejection can still
    /// safely fall back to the ordinary FIFO queue.
    pub(crate) fn app_server_steer_accepted(
        self: &Arc<Self>,
        task_id: &str,
        control: &Arc<RunControl>,
        turn_id: &str,
        queued_message_id: &str,
    ) {
        let accepted = self.app_server_mutate(task_id, control, Some(turn_id), |data, _| {
            let message_index = data
                .snapshot
                .queued_messages
                .iter()
                .position(|message| {
                    message.id == queued_message_id
                        && message.task_id == task_id
                        && message.channel_id.is_none()
                        && message.status == "sending"
                })
                .ok_or("The pending steered message is no longer available.")?;
            let queued = data.snapshot.queued_messages.remove(message_index);
            let task = data
                .snapshot
                .tasks
                .iter()
                .find(|task| task.id == task_id)
                .cloned()
                .ok_or("Task not found")?;
            let attachments = resolve_attachment_ids(
                &data.attachments,
                &task.host_id,
                &task.cwd,
                &queued.attachment_ids,
            )?;
            let voice_linked = self.store.voice_queue_linked(task_id, &queued.id)?;
            if let Some(name) = &queued.external_mcp_sender_name {
                data.mcp_turn_senders.entry(task_id.to_owned()).or_default().insert(name.clone());
            }
            data.snapshot.messages.push(Message {
                id: if voice_linked || queued.external_mcp_client_id.is_some() { queued.id.clone() } else { id() },
                task_id: task_id.into(),
                role: "user".into(),
                text: queued.text,
                created_at: if voice_linked { now() } else { queued.created_at },
                external_mcp_sender_name: queued.external_mcp_sender_name,
                sender_agent_id: None,
                collaboration_id: None,
                attachments,
                phase: None,
                response_metadata: None,
                stream_status: None,
            });
            data.snapshot.events.push(Arc::new(RunEvent {
                id: id(),
                task_id: task_id.into(),
                kind: "status".into(),
                title: "Follow-up steered into active Codex turn".into(),
                detail: String::new().into(),
                created_at: now(),
            }));
            Ok(())
        });
        if let Err(error) = accepted {
            // Completion can race an acknowledgement. A message is only
            // considered steered after the durable mutation above succeeds.
            self.app_server_steer_rejected(task_id, control, queued_message_id, &error);
        }
    }

    /// Return an unconfirmed steer to the normal FIFO queue. This covers an
    /// unsupported active turn, an `expectedTurnId` race, and a transport that
    /// became unavailable before Monitter could persist acceptance.
    pub(crate) fn app_server_steer_rejected(
        self: &Arc<Self>,
        task_id: &str,
        control: &Arc<RunControl>,
        queued_message_id: &str,
        detail: &str,
    ) {
        let ready_to_dispatch = self
            .mutate_data(Some(task_id.into()), |data| {
                let runs = self.runs.lock().map_err(|_| "Run registry unavailable")?;
                if control.is_cancelled()
                    || !runs
                        .tasks
                        .get(task_id)
                        .is_some_and(|current| Arc::ptr_eq(current, control))
                {
                    return Ok(false);
                }
                let Some(message) = data.snapshot.queued_messages.iter_mut().find(|message| {
                    message.id == queued_message_id
                        && message.task_id == task_id
                        && message.status == "sending"
                }) else {
                    return Ok(false);
                };
                message.status = "queued".into();
                message.error = None;
                data.snapshot.events.push(Arc::new(RunEvent {
                    id: id(),
                    task_id: task_id.into(),
                    kind: "status".into(),
                    title: "Codex could not steer; message queued".into(),
                    detail: detail.into(),
                    created_at: now(),
                }));
                Ok(data
                    .snapshot
                    .tasks
                    .iter()
                    .find(|task| task.id == task_id)
                    .is_some_and(|task| task.status == "completed"))
            })
            .unwrap_or(false);
        if ready_to_dispatch {
            self.dispatch_queued(task_id);
        }
    }

    /// An ACP harness confirms an extension steer independently of the original
    /// `session/prompt` completion. Persist it only after that acknowledgement;
    /// otherwise the durable FIFO record remains available for fallback.
    pub(crate) fn acp_steer_accepted(
        self: &Arc<Self>,
        task_id: &str,
        control: &Arc<RunControl>,
        turn_id: &str,
        queued_message_id: &str,
    ) {
        let accepted = self.app_server_mutate(task_id, control, Some(turn_id), |data, _| {
            let message_index = data
                .snapshot
                .queued_messages
                .iter()
                .position(|message| {
                    message.id == queued_message_id
                        && message.task_id == task_id
                        && message.channel_id.is_none()
                        && message.status == "sending"
                })
                .ok_or("The pending ACP-steered message is no longer available.")?;
            let queued = data.snapshot.queued_messages.remove(message_index);
            let task = data
                .snapshot
                .tasks
                .iter()
                .find(|task| task.id == task_id)
                .cloned()
                .ok_or("Task not found")?;
            let attachments = resolve_attachment_ids(
                &data.attachments,
                &task.host_id,
                &task.cwd,
                &queued.attachment_ids,
            )?;
            if let Some(name) = &queued.external_mcp_sender_name {
                data.mcp_turn_senders.entry(task_id.to_owned()).or_default().insert(name.clone());
            }
            data.snapshot.messages.push(Message {
                id: if queued.external_mcp_client_id.is_some() { queued.id.clone() } else { id() },
                task_id: task_id.into(),
                role: "user".into(),
                text: queued.text,
                created_at: queued.created_at,
                external_mcp_sender_name: queued.external_mcp_sender_name,
                sender_agent_id: None,
                collaboration_id: None,
                attachments,
                phase: None,
                response_metadata: None,
                stream_status: None,
            });
            data.snapshot.events.push(Arc::new(RunEvent {
                id: id(),
                task_id: task_id.into(),
                kind: "status".into(),
                title: "Follow-up steered into active ACP turn".into(),
                detail: String::new().into(),
                created_at: now(),
            }));
            Ok(())
        });
        if let Err(error) = accepted {
            self.acp_steer_rejected(task_id, control, queued_message_id, &error);
        }
    }

    pub(crate) fn acp_steer_rejected(
        self: &Arc<Self>,
        task_id: &str,
        control: &Arc<RunControl>,
        queued_message_id: &str,
        detail: &str,
    ) {
        let ready_to_dispatch = self
            .mutate_data(Some(task_id.into()), |data| {
                let runs = self.runs.lock().map_err(|_| "Run registry unavailable")?;
                if control.is_cancelled()
                    || !runs
                        .tasks
                        .get(task_id)
                        .is_some_and(|current| Arc::ptr_eq(current, control))
                {
                    return Ok(false);
                }
                let Some(message) = data.snapshot.queued_messages.iter_mut().find(|message| {
                    message.id == queued_message_id
                        && message.task_id == task_id
                        && message.status == "sending"
                }) else {
                    return Ok(false);
                };
                message.status = "queued".into();
                message.error = None;
                data.snapshot.events.push(Arc::new(RunEvent {
                    id: id(),
                    task_id: task_id.into(),
                    kind: "status".into(),
                    title: "ACP harness could not steer; message queued".into(),
                    detail: detail.into(),
                    created_at: now(),
                }));
                Ok(data
                    .snapshot
                    .tasks
                    .iter()
                    .find(|task| task.id == task_id)
                    .is_some_and(|task| task.status == "completed"))
            })
            .unwrap_or(false);
        if ready_to_dispatch {
            self.dispatch_queued(task_id);
        }
    }

    pub(crate) fn complete_app_server_turn(
        self: &Arc<Self>,
        task_id: &str,
        control: &Arc<RunControl>,
        turn_id: Option<&str>,
        status: &str,
        error: Option<String>,
    ) -> bool {
        self.complete_app_server_turn_inner(task_id, control, turn_id, status, error, false, false)
    }

    pub(crate) fn complete_codex_quota_failure(
        self: &Arc<Self>,
        task_id: &str,
        control: &Arc<RunControl>,
        turn_id: &str,
        error: Option<String>,
    ) -> bool {
        self.complete_app_server_turn_inner(task_id, control, Some(turn_id), "error",
            Some(error.unwrap_or_else(|| "Codex usage limit reached.".into())), false, true)
    }

    pub(crate) fn fail_app_server_turn_and_retire(
        self: &Arc<Self>,
        task_id: &str,
        control: &Arc<RunControl>,
        turn_id: &str,
        error: String,
    ) -> bool {
        self.complete_app_server_turn_inner(
            task_id,
            control,
            Some(turn_id),
            "error",
            Some(error),
            true,
            false,
        )
    }

    fn complete_app_server_turn_inner(
        self: &Arc<Self>,
        task_id: &str,
        control: &Arc<RunControl>,
        turn_id: Option<&str>,
        status: &str,
        error: Option<String>,
        retire_transport: bool,
        codex_usage_limit: bool,
    ) -> bool {
        if retire_transport && turn_id.is_none() {
            return false;
        }
        if control.is_planned_retirement() {
            return false;
        }
        if status == "completed" {
            // The task is still running here: no next accepted turn can
            // dispatch until completion is saved below. Only infrastructure
            // from a transport that has never executed tools can be adopted.
            let _ = control.refresh_runtime_process_baseline_if_no_tool_work();
        }
        // The resident Monitter Admin lane keeps its owner and native writer
        // claim while idle. Its completion only updates durable task state
        // and resolves the process-local caller; GC releases the owner later.
        if self.is_internal_admin_task(task_id) {
            let normalized = if status == "completed" {
                "completed"
            } else if status == "interrupted" {
                "interrupted"
            } else {
                "error"
            };
            if self
                .app_server_mutate(task_id, control, turn_id, |data, _| {
                    if retire_transport
                        && !control.reserve_cancellation_for_app_server_turn(turn_id.unwrap())
                    {
                        return Err("Resident turn changed before transport retirement.".into());
                    }
                    let task = data
                        .snapshot
                        .tasks
                        .iter_mut()
                        .find(|task| task.id == task_id)
                        .ok_or("Task not found")?;
                    task.status = normalized.into();
                    task.updated_at = now();
                    control.clear_app_server_turn();
                    Ok(())
                })
                .is_err()
            {
                if retire_transport && control.is_cancelled() {
                    control.cancel();
                }
                return false;
            }
            if retire_transport {
                control.cancel();
            }
            self.app_server_message_ids
                .lock()
                .map(|mut ids| ids.retain(|(task, _, _), _| task != task_id))
                .ok();
            if normalized == "completed" {
                self.admin_turn_broker.complete_owned(task_id, control);
            } else {
                self.admin_turn_broker.cancel_with_error_owned(
                    task_id,
                    control,
                    error.unwrap_or_else(|| "Monitter Admin turn ended before replying.".into()),
                );
            }
            self.mark_runtime_idle_if_current(task_id, control);
            return true;
        }
        self.mark_usage_final(task_id);
        let result =
            self.app_server_mutate(task_id, control, turn_id, |data, _| {
                if retire_transport
                    && !control.reserve_cancellation_for_app_server_turn(turn_id.unwrap())
                {
                    return Err("Resident turn changed before transport retirement.".into());
                }
                let task = data
                    .snapshot
                    .tasks
                    .iter_mut()
                    .find(|task| task.id == task_id)
                    .ok_or("Task not found")?;
                task.status = if status == "completed" {
                    "completed"
                } else if status == "interrupted" {
                    "interrupted"
                } else {
                    "error"
                }
                .into();
                task.updated_at = now();
                let final_status = task.status.clone();
                Service::complete_collaborations(
                    &mut data.snapshot,
                    task_id,
                    &final_status,
                    error.as_deref(),
                );
                control.clear_app_server_turn();
                self.pending_codex_images
                    .lock()
                    .map_err(|_| "Image state unavailable")?
                    .remove(task_id);
                self.app_server_message_ids
                    .lock()
                    .map_err(|_| "Message identities unavailable")?
                    .retain(|(task, _, _), _| task != task_id);
                for message in data.snapshot.messages.iter_mut().filter(|m| {
                    m.task_id == task_id && m.stream_status.as_deref() == Some("streaming")
                }) {
                    message.stream_status = Some("interrupted".into());
                }
                let expired = expire_inputs(&mut data.snapshot, task_id);
                if let Some(detail) = error {
                    data.snapshot.events.push(Arc::new(RunEvent {
                        id: id(),
                        task_id: task_id.into(),
                        kind: "error".into(),
                        title: if codex_usage_limit { crate::quota_resume::CODEX_LIMIT_TITLE }
                            else { "Resident transport turn failed" }.into(),
                        detail: detail.into(),
                        created_at: now(),
                    }));
                }
                let routes = if status == "completed" {
                    match prepare_channel_mention_routes(data, task_id) {
                        Ok(routes) => routes,
                        Err(detail) => {
                            data.snapshot.events.push(Arc::new(RunEvent {
                                id: id(),
                                task_id: task_id.into(),
                                kind: "error".into(),
                                title: "Channel peer routing unavailable".into(),
                                detail: detail.into(),
                                created_at: now(),
                            }));
                            vec![]
                        }
                    }
                } else {
                    vec![]
                };
                Ok((expired, routes))
            });
        let Ok((expired, routes)) = result else {
            if retire_transport && control.is_cancelled() {
                control.cancel();
            }
            return false;
        };
        if retire_transport {
            control.cancel();
        }
        self.mark_runtime_idle_if_current(task_id, control);
        for request in expired {
            self.notify_approval_waiters(&request, Err("Codex turn ended.".into()));
            self.notify_input_waiter(&request, Err("Codex turn ended.".into()));
        }
        if status == "completed" {
            self.dispatch_queued(task_id);
            for (target, _) in routes {
                self.dispatch_queued(&target);
            }
        }
        true
    }

    pub(crate) fn create_app_server_approval(
        &self,
        control: &Arc<RunControl>,
        turn_id: &str,
        input: CreateApprovalRequest,
        interaction: Option<InteractionInput>,
    ) -> Result<ApprovalRequest, String> {
        let task_id = input.task_id.clone();
        let scope = self.approval_scope(&input)?;
        let session_scope = super::approval_session_scope(&input);
        self.app_server_mutate(&task_id, control, Some(turn_id), |data, _| {
            if let Some(existing) = data
                .snapshot
                .approval_requests
                .iter()
                .find(|r| r.task_id == task_id && r.run_id == input.run_id)
            {
                return Ok(existing.clone());
            }
            let request = ApprovalRequest {
                id: id(),
                task_id: task_id.clone(),
                provider: "codex".into(),
                run_id: input.run_id,
                tool: input.tool,
                summary: input.summary,
                detail: input.detail,
                risk: input.risk,
                status: "pending".into(),
                created_at: now(),
                resolved_at: None,
                decision: None,
                rememberable: scope.is_some() && interaction.is_none(),
                session_scope,
                rule_id: None,
                approval_scope: scope,
                input: interaction,
                response: None,
            };
            self.app_server_approvals
                .lock()
                .map_err(|_| "Approval ownership unavailable")?
                .insert(request.id.clone(), Arc::downgrade(control));
            data.snapshot.approval_requests.push(request.clone());
            Ok(request)
        })
    }

    /// Called while the durable state lock is held; mirrors data -> runs lock order.
    pub(crate) fn release_app_server_run(&self, task_id: &str, control: &Arc<RunControl>) {
        if let Ok(mut runs) = self.runs.lock() {
            if runs
                .tasks
                .get(task_id)
                .is_some_and(|current| Arc::ptr_eq(current, control))
            {
                // Revoke while still reserving the task so a new process cannot
                // acquire a grant that this old reader then revokes.
                self.revoke_collaboration_grant(task_id);
                runs.tasks.remove(task_id);
                runs.native_sessions.retain(|_, owner| owner != task_id);
                if let Ok(mut ids) = self.app_server_message_ids.lock() {
                    ids.retain(|(task, _, _), _| task != task_id);
                }
            }
        }
        if let Ok(mut owners) = self.app_server_approvals.lock() {
            owners.retain(|_, owner| {
                owner
                    .upgrade()
                    .is_some_and(|owner| !Arc::ptr_eq(&owner, control))
            });
        }
        if let Ok(mut grants) = self.session_approval_grants.lock() {
            grants.retain(|grant| {
                grant
                    .owner
                    .upgrade()
                    .is_some_and(|owner| !Arc::ptr_eq(&owner, control))
            });
        }
    }

    pub(crate) fn validate_app_server_approval(
        &self,
        request: &ApprovalRequest,
        snapshot: &Snapshot,
    ) -> Result<(), String> {
        self.validate_user_question_owner(request, snapshot)?;
        if !matches!(request.provider.as_str(), "codex" | "acp") {
            return Ok(());
        }
        let runs = self.runs.lock().map_err(|_| "Run registry unavailable")?;
        let owners = self
            .app_server_approvals
            .lock()
            .map_err(|_| "Approval ownership unavailable")?;
        let owner = owners
            .get(&request.id)
            .and_then(Weak::upgrade)
            .ok_or("This interactive request no longer has a live response channel.")?;
        if owner.is_cancelled()
            || !runs
                .tasks
                .get(&request.task_id)
                .is_some_and(|current| Arc::ptr_eq(current, &owner))
            || !snapshot
                .tasks
                .iter()
                .any(|task| task.id == request.task_id && task.status == "running")
        {
            return Err("This interactive request has expired.".into());
        }
        Ok(())
    }

    pub(crate) fn wait_for_input<F: Fn() -> bool>(
        &self,
        approval_id: &str,
        keep_waiting: F,
    ) -> Result<Value, String> {
        let (sender, receiver) = mpsc::channel();
        {
            let mut waiters = self
                .input_waiters
                .lock()
                .map_err(|_| "Input waiters unavailable")?;
            let data = self.data.lock().map_err(|_| "State unavailable")?;
            let request = data
                .snapshot
                .approval_requests
                .iter()
                .find(|r| r.id == approval_id)
                .ok_or("Input request not found")?;
            if request.status != "pending" {
                return request
                    .response
                    .clone()
                    .ok_or("Input request is no longer pending".into());
            }
            waiters.insert(approval_id.into(), sender);
        }
        let result = loop {
            if !keep_waiting() {
                break Err("Input request interrupted".into());
            }
            match receiver.recv_timeout(Duration::from_millis(250)) {
                Ok(result) => break result,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => break Err("Input channel closed".into()),
            }
        };
        self.input_waiters
            .lock()
            .ok()
            .map(|mut waiters| waiters.remove(approval_id));
        result
    }

    pub(crate) fn notify_input_waiter(&self, id: &str, result: Result<Value, String>) {
        if let Some(waiter) = self
            .input_waiters
            .lock()
            .ok()
            .and_then(|mut waiters| waiters.remove(id))
        {
            let _ = waiter.send(result);
        }
    }

    pub(crate) fn resolve_mcp_approval_request(
        &self,
        approval_id: &str,
        decision: &str,
    ) -> Result<Snapshot, String> {
        let response = match decision {
            "approve_once" => json!({}),
            "approve_session" => json!({"monitterMcpApprovalPersist":"session"}),
            "approve_always" => json!({"monitterMcpApprovalPersist":"always"}),
            _ => return Err("Unsupported MCP approval decision.".into()),
        };
        let snapshot = self.mutate(None, |snapshot| {
            let index = snapshot.approval_requests.iter().position(|request| request.id == approval_id)
                .ok_or("Input request not found")?;
            let request = &snapshot.approval_requests[index];
            if request.status != "pending" {
                return Err("Input request is no longer pending.".into());
            }
            self.validate_app_server_approval(request, snapshot)?;
            validate_mcp_approval(request, decision)?;
            let request = &mut snapshot.approval_requests[index];
            request.status = "approved".into();
            request.decision = Some(decision.into());
            request.response = Some(response.clone());
            request.resolved_at = Some(now());
            Ok(snapshot.clone())
        })?;
        self.notify_input_waiter(approval_id, Ok(response));
        Ok(snapshot)
    }

    pub(crate) fn resolve_input_request(
        &self,
        approval_id: &str,
        response: Value,
    ) -> Result<Snapshot, String> {
        self.resolve_input_request_with(approval_id, response, |_, _| Ok(()))
    }

    pub(crate) fn resolve_input_request_with(
        &self,
        approval_id: &str,
        response: Value,
        authorize: impl FnOnce(&mut Snapshot, &ApprovalRequest) -> Result<(), String>,
    ) -> Result<Snapshot, String> {
        if response.to_string().len() > 64 * 1024 {
            return Err("Input response is too large.".into());
        }
        let snapshot = self.mutate(None, |snapshot| {
            let index = snapshot
                .approval_requests
                .iter()
                .position(|r| r.id == approval_id)
                .ok_or("Input request not found")?;
            let request = &snapshot.approval_requests[index];
            if request.status != "pending" {
                return Err("Input request is no longer pending.".into());
            }
            self.validate_app_server_approval(request, snapshot)?;
            let input = request
                .input
                .as_ref()
                .ok_or("This request needs an approval decision, not input.")?;
            validate_response(input, &response)?;
            let request = request.clone();
            authorize(snapshot, &request)?;
            let request = &mut snapshot.approval_requests[index];
            request.status = "approved".into();
            request.decision = Some("approve_once".into());
            request.response = Some(response.clone());
            request.resolved_at = Some(now());
            Ok(snapshot.clone())
        })?;
        self.notify_input_waiter(approval_id, Ok(response));
        Ok(snapshot)
    }
}

pub(crate) fn expire_inputs(snapshot: &mut Snapshot, task_id: &str) -> Vec<String> {
    snapshot
        .approval_requests
        .iter_mut()
        .filter(|r| r.task_id == task_id && r.status == "pending")
        .map(|request| {
            request.status = "expired".into();
            request.resolved_at = Some(now());
            request.id.clone()
        })
        .collect()
}

fn validate_mcp_approval(request: &ApprovalRequest, decision: &str) -> Result<(), String> {
    if request.provider != "codex" || request.tool != "MCP elicitation"
        || !request.input.as_ref().is_some_and(|input| input.kind == "form") {
        return Err("This request is not a Codex MCP tool approval.".into());
    }
    let params: Value = serde_json::from_str(&request.detail)
        .map_err(|_| "Invalid MCP approval metadata.")?;
    if !crate::codex_app_server::mcp_tool_consent(&params)
        || request.input.as_ref().and_then(|input| input.schema.as_ref()) != params.get("requestedSchema")
    {
        return Err("This request is not a fieldless MCP tool approval.".into());
    }
    match decision {
        "approve_once" => Ok(()),
        "approve_session" | "approve_always" => {
            let scope = if decision == "approve_session" { "session" } else { "always" };
            if crate::codex_app_server::mcp_tool_consent_allows(&params, scope) {
                Ok(())
            } else {
                Err("The MCP server did not offer this approval scope.".into())
            }
        }
        _ => Err("Unsupported MCP approval decision.".into()),
    }
}

pub(crate) fn validate_response(input: &InteractionInput, response: &Value) -> Result<(), String> {
    match input.kind.as_str() {
        "questions" => {
            let answers = response
                .get("answers")
                .and_then(Value::as_object)
                .ok_or("Expected question answers")?;
            if answers.len() != input.questions.len() {
                return Err("Answer each question, without adding unknown questions.".into());
            }
            for question in &input.questions {
                let values = answers
                    .get(&question.id)
                    .and_then(|v| v.get("answers"))
                    .and_then(Value::as_array)
                    .ok_or("Missing question answer")?;
                if values.is_empty()
                    || values.len() > question.options.len() + 1
                    || (question.selection_mode.as_deref() != Some("multiple") && values.len() != 1)
                    || values.iter().any(|value| {
                        value
                            .as_str()
                            .is_none_or(|text| text.trim().is_empty() || text.len() > 16_384)
                    })
                {
                    return Err("Each answer must contain text.".into());
                }
                let mut seen = std::collections::HashSet::new();
                let mut other_count = 0;
                for value in values {
                    let text = value.as_str().ok_or("Each answer must contain text.")?;
                    if !seen.insert(text) {
                        return Err("Duplicate question answer selection.".into());
                    }
                    if !question.options.iter().any(|option| option.label == text) {
                        other_count += 1;
                    }
                }
                if other_count > 1 {
                    return Err("Provide at most one Other answer per question.".into());
                }
            }
            if input.schema.is_some() {
                crate::acp_protocol::elicitation_response(input, response)?;
            }
            Ok(())
        }
        "form" => validate_form(
            input.schema.as_ref().ok_or("Missing form schema")?,
            response,
        ),
        "url" if response == &Value::Bool(true) => Ok(()),
        _ => Err("Unsupported input response.".into()),
    }
}

/// MCP elicitation supports flat primitive forms. Reject unsupported schemas, never
/// pretend a free-text blob meets a schema the client does not understand.
fn validate_form(schema: &Value, value: &Value) -> Result<(), String> {
    let values = value.as_object().ok_or("Expected a form object")?;
    let properties = schema
        .get("properties")
        .and_then(Value::as_object)
        .ok_or("Unsupported form schema")?;
    if values.keys().any(|key| !properties.contains_key(key)) {
        return Err("Unknown form field.".into());
    }
    for name in schema
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if !values.contains_key(name) {
            return Err(format!("Missing required field: {name}"));
        }
    }
    for (name, value) in values {
        let field = &properties[name];
        let valid = match field.get("type").and_then(Value::as_str) {
            Some("string") => value.is_string(),
            Some("boolean") => value.is_boolean(),
            Some("integer") => value.is_i64() || value.is_u64(),
            Some("number") => value.is_number(),
            _ => false,
        };
        if !valid {
            return Err(format!("Invalid form field: {name}"));
        }
        if field
            .get("enum")
            .and_then(Value::as_array)
            .is_some_and(|options| !options.contains(value))
        {
            return Err(format!("Invalid choice: {name}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod mcp_approval_tests {
    use super::*;

    fn request() -> ApprovalRequest {
        let schema = json!({"type":"object","properties":{}});
        let params = json!({"mode":"form","serverName":"chrome-devtools","message":"Allow tool?",
            "requestedSchema":schema,"_meta":{"codex_approval_kind":"mcp_tool_call","persist":["session","always"]}});
        serde_json::from_value(json!({"id":"approval","taskId":"task","provider":"codex",
            "runId":"run","tool":"MCP elicitation","summary":"Allow tool?","detail":params.to_string(),
            "risk":"unknown","status":"pending","createdAt":0,
            "input":{"kind":"form","questions":[],"schema":schema,"url":null}})).unwrap()
    }

    #[test]
    fn input_request_multiple_accepts_all_options_plus_one_other_before_commit() {
        let input = InteractionInput {
            kind: "questions".into(),
            schema: None,
            url: None,
            questions: vec![crate::model::InputQuestion {
                id: "q".into(),
                header: String::new(),
                question: "Choose".into(),
                is_secret: false,
                selection_mode: Some("multiple".into()),
                options: (0..16)
                    .map(|n| crate::model::InputOption {
                        label: format!("Option {n}"),
                        description: String::new(),
                    })
                    .collect(),
            }],
        };
        let mut answers = (0..16).map(|n| format!("Option {n}")).collect::<Vec<_>>();
        answers.push("Custom".into());
        assert!(validate_response(&input, &json!({"answers":{"q":{"answers":answers}}})).is_ok());
        assert!(
            validate_response(
                &input,
                &json!({"answers":{"q":{"answers":["Custom one","Custom two"]}}})
            )
            .is_err()
        );
        assert!(
            validate_response(
                &input,
                &json!({"answers":{"q":{"answers":["Option 0","Option 0"]}}})
            )
            .is_err()
        );
    }

    #[test]
    fn mcp_approval_validates_scopes_and_form_identity() {
        let mut request = request();
        for decision in ["approve_once", "approve_session", "approve_always"] {
            assert!(validate_mcp_approval(&request, decision).is_ok());
        }
        assert!(validate_mcp_approval(&request, "deny").is_err());
        let mut params: Value = serde_json::from_str(&request.detail).unwrap();
        params["_meta"]["persist"] = json!("session");
        request.detail = params.to_string();
        assert!(validate_mcp_approval(&request, "approve_session").is_ok());
        assert!(validate_mcp_approval(&request, "approve_always").is_err());
        params["_meta"].as_object_mut().unwrap().remove("persist");
        request.detail = params.to_string();
        assert!(validate_mcp_approval(&request, "approve_once").is_ok());
        assert!(validate_mcp_approval(&request, "approve_session").is_err());
        request.input.as_mut().unwrap().schema = Some(json!({"type":"object","properties":{"value":{"type":"string"}}}));
        assert!(validate_mcp_approval(&request, "approve_once").is_err());
    }

    #[test]
    fn mcp_approval_envelope_cannot_be_submitted_as_form_data() {
        let request = request();
        let input = request.input.unwrap();
        assert!(validate_response(&input, &json!({})).is_ok());
        assert!(validate_response(&input, &json!({"monitterMcpApprovalPersist":"always"})).is_err());
    }
}
