use crate::{
    model::{self, AcpLaunch, CreateTaskInput, Task},
    upgrade_incompatible_agy_bridge_profiles, upgrade_local_gemini_agent_profiles, Service,
};
use std::{
    fs,
    path::PathBuf,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

struct RetryFixture {
    service: Arc<Service>,
    root: PathBuf,
    agent_id: String,
}

impl RetryFixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("monitter-agy-retry-{}", model::id()));
        let service = Service::open(None, root.join("state")).unwrap();
        let agent_id = service
            .mutate(None, |snapshot| {
                let agent = &mut snapshot.agents[0];
                agent.provider = "acp".into();
                agent.cwd = root.to_string_lossy().into_owned();
                agent.model.clear();
                agent.sandbox = "harness-configured".into();
                agent.collaboration_enabled = false;
                agent.jev_decisions_enabled = false;
                agent.acp = Some(AcpLaunch {
                    command: "monitter-agy-acp".into(),
                    args: vec![],
                });
                Ok(agent.id.clone())
            })
            .unwrap();
        Self {
            service,
            root,
            agent_id,
        }
    }

    fn create_task(&self) -> Task {
        self.service
            .create_task(CreateTaskInput {
                agent_id: self.agent_id.clone(),
                title: "AGY retry fixture".into(),
                native_session_id: None,
                parent_task_id: None,
                channel_id: None,
                project_id: None,
                cwd: Some(self.root.to_string_lossy().into_owned()),
                model_settings: None,
                sandbox: None,
            })
            .unwrap()
    }

    fn migrate_profile(&self) {
        self.service
            .mutate(None, |snapshot| {
                snapshot.agents[0].collaboration_enabled = true;
                assert!(upgrade_incompatible_agy_bridge_profiles(snapshot));
                // The scratch profile advertises only the explicitly assigned test MCP.
                snapshot.agents[0].collaboration_enabled = false;
                Ok(())
            })
            .unwrap();
    }
}

impl Drop for RetryFixture {
    fn drop(&mut self) {
        self.service.cleanup();
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn explicit_send_repins_only_an_eligible_failed_bridge_chat() {
    let fixture = RetryFixture::new();
    let service = &fixture.service;
    let eligible = fixture.create_task();
    let sessionful = fixture.create_task();
    let running = fixture.create_task();
    let custom = fixture.create_task();
    let unrelated = fixture.create_task();
    for task in [&eligible, &sessionful, &running, &custom, &unrelated] {
        service
            .accept_send(task.id.clone(), "Original prompt".into(), vec![])
            .unwrap();
        service
            .mutate_data(Some(task.id.clone()), |data| {
                data.accepted_turns.remove(&task.id);
                let stored = data
                    .snapshot
                    .tasks
                    .iter_mut()
                    .find(|item| item.id == task.id)
                    .unwrap();
                stored.status = if task.id == running.id {
                    "running"
                } else {
                    "error"
                }
                .into();
                if task.id == sessionful.id {
                    stored.native_session_id = Some("bridge-native-session".into());
                }
                if task.id == custom.id {
                    stored.acp.as_mut().unwrap().args = vec!["--custom".into()];
                }
                Ok(())
            })
            .unwrap();
        service.record(
            &task.id,
            "error",
            "Resident transport turn failed",
            crate::acp_runtime::HTTP_MCP_UNSUPPORTED.into(),
        );
    }
    service.record(
        &unrelated.id,
        "error",
        "Resident transport turn failed",
        "ACP initialize timed out.".into(),
    );
    let before = service.snapshot().unwrap();
    let control = crate::runner::RunControl::new(false);
    fixture.migrate_profile();
    service
        .runs
        .lock()
        .unwrap()
        .tasks
        .insert(eligible.id.clone(), control.clone());
    assert_eq!(
        service
            .accept_send(eligible.id.clone(), "Retry".into(), vec![])
            .err()
            .as_deref(),
        Some("The previous AGY process is still stopping. Retry once it has stopped."),
    );
    assert_eq!(
        service.task_and_host(&eligible.id).unwrap().0,
        before.tasks[0]
    );
    service.release_run_if_current(&eligible.id, &control);

    for task in [&eligible, &sessionful, &running, &custom, &unrelated] {
        let accepted = service
            .accept_send(task.id.clone(), "Retry".into(), vec![])
            .unwrap();
        assert_eq!(accepted.is_none(), task.id == running.id);
    }
    let after = service.snapshot().unwrap();
    assert_eq!(after.tasks[0].acp, after.agents[0].acp);
    assert!(after.tasks[0].native_session_id.is_none());
    for task in &after.tasks[1..] {
        let previous = before.tasks.iter().find(|item| item.id == task.id).unwrap();
        assert_eq!(task.acp, previous.acp);
        assert_eq!(task.native_session_id, previous.native_session_id);
    }
    assert_eq!(after.events, before.events);
    let messages: Vec<_> = after
        .messages
        .iter()
        .filter(|message| message.task_id == eligible.id)
        .collect();
    assert_eq!(
        messages
            .iter()
            .filter(|message| message.role == "user")
            .map(|message| message.text.as_str())
            .collect::<Vec<_>>(),
        ["Original prompt", "Retry"]
    );
}

#[test]
fn incompatible_bridge_profile_moves_to_native_without_retargeting_tasks() {
    let mut snapshot = model::default_snapshot();
    let mut agent = snapshot.agents[0].clone();
    agent.provider = "acp".into();
    agent.collaboration_enabled = true;
    agent.jev_decisions_enabled = true;
    agent.acp = Some(AcpLaunch { command: "monitter-agy-acp".into(), args: vec![] });
    let task = model::task_from_agent(&agent, &CreateTaskInput {
        agent_id: agent.id.clone(), title: "Existing".into(), native_session_id: Some("old".into()),
        parent_task_id: None, channel_id: None, project_id: None, cwd: None,
        model_settings: None, sandbox: None,
    });
    snapshot.agents[0] = agent.clone();
    snapshot.tasks.push(task.clone());
    assert!(upgrade_incompatible_agy_bridge_profiles(&mut snapshot));
    assert_eq!(snapshot.agents[0].acp, Some(AcpLaunch { command: "agy".into(), args: vec!["acp".into()] }));
    assert!(snapshot.agents[0].collaboration_enabled && snapshot.agents[0].jev_decisions_enabled);
    assert_eq!(snapshot.tasks[0], task);
    assert!(!upgrade_incompatible_agy_bridge_profiles(&mut snapshot));
    agent.collaboration_enabled = false;
    agent.jev_decisions_enabled = false;
    snapshot.agents[0] = agent;
    assert!(!upgrade_incompatible_agy_bridge_profiles(&mut snapshot));
}
#[test]
fn retired_local_gemini_preset_upgrades_without_retargeting_existing_chat() {
    let mut snapshot = model::default_snapshot();
    let mut agent = snapshot.agents[0].clone();
    agent.provider = "acp".into();
    agent.model = "gemini-3.5-flash".into();
    agent.collaboration_enabled = true;
    agent.jev_decisions_enabled = true;
    agent.acp = Some(AcpLaunch {
        command: "/old/bin/gemini".into(),
        args: vec!["--acp".into()],
    });
    let task = model::task_from_agent(
        &agent,
        &CreateTaskInput {
            agent_id: agent.id.clone(),
            title: "Old Gemini chat".into(),
            native_session_id: Some("old-gemini-session".into()),
            parent_task_id: None,
            channel_id: None,
            project_id: None,
            cwd: None,
            model_settings: None,
            sandbox: None,
        },
    );
    snapshot.agents[0] = agent;
    snapshot.tasks.push(task.clone());

    assert!(upgrade_local_gemini_agent_profiles(&mut snapshot));
    assert_eq!(
        snapshot.agents[0].acp.as_ref().unwrap().command,
        "monitter-agy-acp"
    );
    assert!(snapshot.agents[0].acp.as_ref().unwrap().args.is_empty());
    assert!(snapshot.agents[0].model.is_empty());
    assert!(!snapshot.agents[0].collaboration_enabled);
    assert!(!snapshot.agents[0].jev_decisions_enabled);
    assert_eq!(snapshot.tasks[0], task);
    assert!(!upgrade_local_gemini_agent_profiles(&mut snapshot));
}

#[test]
fn custom_and_remote_gemini_launches_are_preserved() {
    let mut snapshot = model::default_snapshot();
    let mut custom = snapshot.agents[0].clone();
    custom.provider = "acp".into();
    custom.acp = Some(AcpLaunch {
        command: "gemini".into(),
        args: vec!["--acp".into(), "--debug".into()],
    });
    let mut remote = custom.clone();
    remote.id = model::id();
    let mut remote_host = snapshot.hosts[0].clone();
    remote_host.id = model::id();
    remote_host.kind = "ssh".into();
    remote.host_id = remote_host.id.clone();
    remote.acp.as_mut().unwrap().args = vec!["--acp".into()];
    snapshot.hosts.push(remote_host);
    snapshot.agents = vec![custom, remote];
    let original = snapshot.agents.clone();

    assert!(!upgrade_local_gemini_agent_profiles(&mut snapshot));
    assert_eq!(snapshot.agents, original);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "Requires an already authenticated local AGY CLI and makes live model turns"]
fn live_agy_bridge_runs_chat_and_file_tool() {
    let root = std::env::temp_dir().join(format!("monitter-live-agy-{}", model::id()));
    fs::create_dir_all(&root).unwrap();
    let service = Service::open(None, root.join("state")).unwrap();
    service.mutate(None, |snapshot| {
        let agent = &mut snapshot.agents[0];
        agent.provider = "acp".into();
        agent.cwd = root.to_string_lossy().into_owned();
        agent.model.clear();
        agent.sandbox = "harness-configured".into();
        agent.collaboration_enabled = false;
        agent.jev_decisions_enabled = false;
        agent.instructions = "For this transport smoke, follow exact reply formats. Use tools only when requested.".into();
        agent.acp = Some(AcpLaunch { command: "monitter-agy-acp".into(), args: vec![] });
        Ok(())
    }).unwrap();
    let agent_id = service.snapshot().unwrap().agents[0].id.clone();
    let task = service
        .create_task(CreateTaskInput {
            agent_id,
            title: "AGY transport smoke".into(),
            native_session_id: None,
            parent_task_id: None,
            channel_id: None,
            project_id: None,
            cwd: Some(root.to_string_lossy().into_owned()),
            model_settings: None,
            sandbox: None,
        })
        .unwrap();
    let word = format!("plum-{}", model::id());
    service
        .send_fast(
            task.id.clone(),
            format!("Remember this word: {word}. Reply exactly READY. Do not use tools."),
            vec![],
        )
        .unwrap();
    let first = wait_for_agy_turn(&service, &task.id, 1);
    assert!(first
        .messages
        .iter()
        .any(|message| message.task_id == task.id
            && message.role == "assistant"
            && message.text.trim() == "READY"));
    let session_id = first
        .tasks
        .iter()
        .find(|item| item.id == task.id)
        .unwrap()
        .native_session_id
        .clone()
        .unwrap();

    service
        .send_fast(
            task.id.clone(),
            "What word did I ask you to remember? Reply with only that word. Do not use tools."
                .into(),
            vec![],
        )
        .unwrap();
    let second = wait_for_agy_turn(&service, &task.id, 2);
    assert!(second
        .messages
        .iter()
        .any(|message| message.task_id == task.id
            && message.role == "assistant"
            && message.text.trim() == word));
    assert_eq!(
        second
            .tasks
            .iter()
            .find(|item| item.id == task.id)
            .unwrap()
            .native_session_id
            .as_deref(),
        Some(session_id.as_str())
    );

    service.send_fast(task.id.clone(), "Use your write_to_file tool to create agy-smoke.txt in the current workspace with exactly the text AGY_TOOL_OK. Then reply DONE.".into(), vec![]).unwrap();
    wait_for_agy_turn(&service, &task.id, 3);
    assert_eq!(
        fs::read_to_string(root.join("agy-smoke.txt"))
            .unwrap()
            .trim(),
        "AGY_TOOL_OK"
    );
    service.cleanup();
    let _ = fs::remove_dir_all(root);
}

#[test]
#[ignore = "Requires authenticated local AGY and makes a live model turn"]
fn live_native_agy_retries_failed_bridge_chat() {
    use crate::{
        collaboration_transport::Broker,
        extensions::{McpServerConfig, McpTransport},
    };
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, Ordering};

    let fixture = RetryFixture::new();
    let service = &fixture.service;
    let task = fixture.create_task();
    let nonce = format!("agy-retry-{}", model::id());
    let server_id = model::id();
    let response = nonce.clone();
    let called = Arc::new(AtomicBool::new(false));
    let observed = called.clone();
    let broker = Broker::start(Arc::new(move |_, tool, _| {
        if tool != "interface_settings_get" {
            return Err("Unexpected scratch tool".into());
        }
        observed.store(true, Ordering::SeqCst);
        Ok(json!({"value": response}))
    }))
    .unwrap();
    let grant = broker.session(&task.id, vec!["interface_settings_get".into()]);
    let mut extensions = service.extension_config().unwrap();
    extensions.mcp_servers.push(McpServerConfig {
        id: server_id.clone(),
        name: "AGY retry fixture".into(),
        enabled: true,
        agent_ids: vec![fixture.agent_id.clone()],
        transport: McpTransport::Http,
        command: String::new(),
        args: vec![],
        env: Default::default(),
        url: grant.endpoint,
        headers: [("Authorization".into(), format!("Bearer {}", grant.token))].into(),
    });
    service.save_extension_config(extensions).unwrap();
    service
        .send_fast(task.id.clone(), "Reply exactly OLD.".into(), vec![])
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let previous = service.task_and_host(&task.id).unwrap().0;
        if previous.status == "error" && !service.runs.lock().unwrap().tasks.contains_key(&task.id)
        {
            assert!(previous.native_session_id.is_none());
            assert_eq!(previous.acp, task.acp);
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Bridge did not fail and release its runtime"
        );
        thread::sleep(Duration::from_millis(20));
    }
    let failed = service.snapshot().unwrap();
    assert!(failed.events.iter().any(|event| event.task_id == task.id
        && event.kind == "error"
        && event.detail.as_ref() == crate::acp_runtime::HTTP_MCP_UNSUPPORTED));
    assert!(!called.load(Ordering::SeqCst));

    fixture.migrate_profile();
    service.send_fast(task.id.clone(),
        format!("Call the interface_settings_get tool from the {server_id} MCP server, with no arguments. Reply with exactly the returned value field. Use no other tools."),
        vec![],
    ).unwrap();
    let after = wait_for_agy_turn(service, &task.id, 1);
    let recovered = service.task_and_host(&task.id).unwrap().0;
    assert_eq!(recovered.acp, after.agents[0].acp);
    assert!(recovered.native_session_id.is_some());
    assert!(
        called.load(Ordering::SeqCst),
        "The scratch HTTP MCP tool was not called"
    );
    assert!(after
        .messages
        .iter()
        .any(|message| message.task_id == task.id
            && message.role == "assistant"
            && message.text.contains(&nonce)));
    assert!(after
        .messages
        .iter()
        .any(|message| message.task_id == task.id
            && message.role == "user"
            && message.text == "Reply exactly OLD."));
}

#[test]
#[ignore = "Requires authenticated local AGY and makes a live model turn"]
fn live_native_agy_with_collaboration_completes_turn() {
    let root = std::env::temp_dir().join(format!("monitter-native-agy-{}", model::id()));
    fs::create_dir_all(&root).unwrap();
    let service = Service::open(None, root.join("state")).unwrap();
    service.mutate(None, |snapshot| {
        let agent = &mut snapshot.agents[0];
        agent.provider = "acp".into();
        agent.cwd = root.to_string_lossy().into_owned();
        agent.model.clear();
        agent.sandbox = "harness-configured".into();
        agent.collaboration_enabled = true;
        agent.jev_decisions_enabled = false;
        agent.acp = Some(AcpLaunch { command: "agy".into(), args: vec!["acp".into()] });
        Ok(())
    }).unwrap();
    let agent_id = service.snapshot().unwrap().agents[0].id.clone();
    let task = service.create_task(CreateTaskInput {
        agent_id, title: "ACP smoke".into(), native_session_id: None,
        parent_task_id: None, channel_id: None, project_id: None,
        cwd: Some(root.to_string_lossy().into_owned()), model_settings: None, sandbox: None,
    }).unwrap();
    service.send_fast(task.id.clone(), "Reply exactly OK. Do not use tools.".into(), vec![]).unwrap();
    let snapshot = wait_for_agy_turn(&service, &task.id, 1);
    assert!(snapshot.messages.iter().any(|m| m.task_id == task.id && m.role == "assistant" && m.text.contains("OK")));
    service.cleanup();
    let _ = fs::remove_dir_all(root);
}

fn wait_for_agy_turn(service: &Service, task_id: &str, replies: usize) -> crate::Snapshot {
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let snapshot = service.snapshot().unwrap();
        let task = snapshot
            .tasks
            .iter()
            .find(|item| item.id == task_id)
            .unwrap();
        let complete = snapshot
            .messages
            .iter()
            .filter(|message| {
                message.task_id == task_id
                    && message.role == "assistant"
                    && message.stream_status.as_deref() == Some("complete")
            })
            .count();
        if task.status == "completed" && complete >= replies {
            return snapshot;
        }
        assert_eq!(
            task.status,
            "running",
            "AGY task failed: {:?}",
            snapshot
                .events
                .iter()
                .filter(|event| event.kind == "error")
                .collect::<Vec<_>>()
        );
        assert!(Instant::now() < deadline, "AGY task did not complete");
        thread::sleep(Duration::from_millis(50));
    }
}
