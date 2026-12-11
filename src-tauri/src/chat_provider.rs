//! Owner-only transport changes retain the logical chat and its routing identity.
use crate::*;

pub(crate) const SWITCH_PREFIX: &str = "[Monitter provider change] ";

impl Service {
    pub(crate) fn change_task_provider(&self, task_id: &str, agent_id: &str) -> Result<Task, String> {
        let _selection = self.model_settings_save_lock.lock().map_err(|_| "Model settings lock failed.")?;
        let mut retiring = None;
        let result = self.mutate_data(Some(task_id.into()), |data| {
            let source = data.snapshot.tasks.iter().find(|t| t.id == task_id).cloned().ok_or("Chat was not found.")?;
            let target = data.snapshot.agents.iter().find(|a| a.id == agent_id && !a.internal).cloned().ok_or("Provider profile was not found.")?;
            if source.archived || source.status == "running" || data.accepted_turns.contains_key(task_id) {
                return Err("Wait for this chat to become idle before changing provider.".into());
            }
            if source.host_id != target.host_id { return Err("Choose a provider profile on the same host to preserve this chat's folder and connections.".into()); }
            if !known_provider(&target.provider) || !valid_sandbox_for_provider(&target.provider, &target.sandbox)
                || (target.provider == "acp" && !target.acp.as_ref().is_some_and(model::valid_acp_launch)) {
                return Err("The selected provider profile is invalid.".into());
            }
            if data.snapshot.agents.iter().any(|a| a.id == source.agent_id && a.internal) { return Err("Internal chats cannot change provider.".into()); }
            if data.snapshot.queued_messages.iter().any(|m| m.task_id == task_id && matches!(m.status.as_str(), "queued" | "sending"))
                || data.snapshot.approval_requests.iter().any(|r| r.task_id == task_id && r.status == "pending")
                || data.snapshot.subagent_sessions.iter().any(|s| s.parent_task_id == task_id && s.source != "collaboration" && !matches!(s.status.as_str(), "completed" | "error" | "interrupted")) {
                return Err("Resolve pending messages, approvals and native child sessions before changing provider.".into());
            }
            let host = data.task_hosts.get(task_id).cloned().ok_or("Chat host was not found.")?;
            let mut next = source.clone();
            next.provider = target.provider.clone();
            next.model = target.model.clone();
            next.model_settings = None;
            next.acp = if target.provider == "acp" { target.acp.clone() } else { None };
            next.codex_home = None;
            prepare_task_codex_home(&mut next, &target, &host)?;
            next.sandbox = if next.provider == "codex" { "read-only" } else { "harness-configured" }.into();
            if next.provider == source.provider && next.acp == source.acp && next.codex_home == source.codex_home && next.model == source.model { return Ok(source); }
            let recent = self.store.task_messages(task_id, None, Some(64), String::new())?.messages;
            let start = recent.iter().rposition(is_context_cleared_message).map_or(0, |i| i + 1);
            let messages = recent[start..].iter().filter(|m| matches!(m.role.as_str(), "user" | "assistant")).cloned().collect::<Vec<_>>();
            let logical = data.snapshot.agents.iter().find(|a| a.id == source.agent_id).ok_or("Chat profile was not found.")?;
            let context = format!("{}\n\n{}", agent_instructions(logical, &data.snapshot.settings.user_name), Self::handoff_brief(&source, &messages, None));
            let runs = self.runs.lock().map_err(|_| "Run registry unavailable.")?;
            if let Some(control) = runs.tasks.get(task_id) {
                let _ = control.refresh_runtime_process_baseline_while_idle();
                if !control.retirement_process_tree_is_safe() || !control.try_retire_idle(Instant::now(), Duration::ZERO) {
                    return Err("The previous provider session must be safely idle before switching.".into());
                }
                retiring = Some(control.clone());
            }
            next.native_session_id = None;
            next.updated_at = now();
            *data.snapshot.tasks.iter_mut().find(|t| t.id == task_id).unwrap() = next.clone();
            data.snapshot.messages.push(Message {
                id: id(), task_id: task_id.into(), role: "system".into(),
                text: format!("{SWITCH_PREFIX}{} → {}\n\n{context}", source.provider, next.provider), created_at: now(),
                external_mcp_sender_name: None,
                sender_agent_id: None, collaboration_id: None, stream_status: None, phase: None, response_metadata: None, attachments: vec![],
            });
            // The logical agent ID is intentionally stable: collaboration,
            // extensions, channels, coordinator assignment and links keep routing.
            Ok(next)
        });
        if let Some(control) = retiring {
            if result.is_err() {
                // Persistence failed: restore the fenced idle owner without
                // stopping the user's existing provider session.
                control.abort_retirement();
                return result;
            }
            control.retire_owned().map_err(|e| format!("The provider change was saved, but the previous session could not finish stopping: {e}"))?;
            self.release_retired_run(task_id, &control);
        }
        result
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn provider_switch_preserves_identity_history_and_links() {
        let dir = std::env::temp_dir().join(format!("provider-switch-{}", id()));
        let service = Service::open(None, dir.clone()).unwrap();
        let original = service.snapshot().unwrap().agents[0].clone();
        let task = service.create_task(CreateTaskInput { agent_id: original.id.clone(), title: "Keep me".into(), native_session_id: None, parent_task_id: None, channel_id: None, project_id: None, cwd: None, model_settings: None, sandbox: None }).unwrap();
        let mut target = original.clone(); target.id = id(); target.provider = "claude".into(); target.model = "".into(); target.codex_home = None; target.acp = None; target.sandbox = "harness-configured".into();
        service.mutate(None, |snapshot| {
            snapshot.agents.push(target.clone());
            snapshot.tasks.iter_mut().find(|t| t.id == task.id).unwrap().native_session_id = Some("old-session".into());
            snapshot.messages.push(Message { id: id(), task_id: task.id.clone(), role: "user".into(), text: "Retain this context".into(), created_at: now(), external_mcp_sender_name: None, sender_agent_id: None, collaboration_id: None, stream_status: None, phase: None, response_metadata: None, attachments: vec![] });
            Ok(())
        }).unwrap();
        let before = service.snapshot().unwrap();
        let changed = service.change_task_provider(&task.id, &target.id).unwrap();
        assert_eq!(changed.id, task.id); assert_eq!(changed.agent_id, task.agent_id);
        assert_eq!(changed.cwd, task.cwd); assert_eq!(changed.project_id, task.project_id);
        assert_eq!(changed.parent_task_id, task.parent_task_id); assert_eq!(changed.channel_id, task.channel_id);
        assert_eq!(changed.provider, "claude"); assert!(changed.native_session_id.is_none());
        let after = service.snapshot().unwrap();
        assert_eq!(before.tasks.len(), after.tasks.len());
        assert!(before.messages.iter().all(|m| after.messages.iter().any(|existing| existing == m)));
        assert_eq!(before.collaborations, after.collaborations);
        assert!(initial_task_instructions(&after, &task.id).unwrap().contains("Retain this context"));
        assert!(after.messages.iter().any(|m| m.task_id == task.id && m.text.starts_with(SWITCH_PREFIX)));
        assert!(service.lan_invoke("change_task_provider", serde_json::json!({"taskId":task.id,"agentId":target.id})).is_err());
        drop(service);
        let service = Service::open(None, dir.clone()).unwrap();
        let persisted = service.snapshot().unwrap();
        assert_eq!(persisted.tasks.iter().find(|t| t.id == task.id).unwrap().provider, "claude");
        assert!(initial_task_instructions(&persisted, &task.id).unwrap().contains("Retain this context"));
        service.mutate(None, |s| { s.tasks.iter_mut().find(|t| t.id == task.id).unwrap().native_session_id = Some("replacement".into()); Ok(()) }).unwrap();
        assert!(initial_task_instructions(&service.snapshot().unwrap(), &task.id).is_none());
        service.mutate(None, |s| { s.tasks.iter_mut().find(|t| t.id == task.id).unwrap().status = "running".into(); Ok(()) }).unwrap();
        assert!(service.change_task_provider(&task.id, &original.id).is_err());
        drop(service); let _ = std::fs::remove_dir_all(dir);
    }
}
