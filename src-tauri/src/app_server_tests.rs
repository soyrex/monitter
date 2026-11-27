//! Focused tests for the app-server service boundary.  These tests are kept in
//! a separate module so the protocol fixture can be used without live Codex.

#[cfg(test)]
mod tests {
    use crate::{model::*, ApprovalDecision, CreateApprovalRequest, Parsed, Service};
    use serde_json::json;
    use std::{
        path::PathBuf,
        sync::Arc,
        thread,
        time::{Duration, Instant},
    };

    fn dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("monitter-app-server-{name}-{}", crate::id()))
    }

    struct FixtureCleanup {
        service: Option<Arc<Service>>,
        task_id: String,
        state_dir: PathBuf,
        executable: PathBuf,
    }

    impl Drop for FixtureCleanup {
        fn drop(&mut self) {
            if let Some(service) = self.service.take() {
                let control = service
                    .runs
                    .lock()
                    .ok()
                    .and_then(|runs| runs.tasks.get(&self.task_id).cloned());
                if let Some(control) = control {
                    control.terminate_owned();
                }
            }
            let _ = std::fs::remove_dir_all(&self.state_dir);
            let _ = std::fs::remove_file(&self.executable);
        }
    }

    fn running_task(service: &Arc<Service>, fixture: &str) -> Task {
        let agent = service.snapshot().unwrap().agents[0].id.clone();
        let task = service
            .create_task(CreateTaskInput {
                agent_id: agent,
                title: "fixture".into(),
                native_session_id: None,
                parent_task_id: None,
                channel_id: None,
                project_id: None,
                cwd: None,
                model_settings: None,
                sandbox: None,
            })
            .unwrap();
        service
            .mutate_data(None, |data| {
                data.task_hosts.get_mut(&task.id).unwrap().codex_path = fixture.into();
                data.snapshot
                    .tasks
                    .iter_mut()
                    .find(|item| item.id == task.id)
                    .unwrap()
                    .status = "running".into();
                Ok(())
            })
            .unwrap();
        task
    }

    fn wait_until(
        service: &Arc<Service>,
        task_id: &str,
        timeout: Duration,
        f: impl Fn(&Snapshot) -> bool,
    ) {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if f(&service.snapshot().unwrap()) {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("timed out waiting for app-server fixture state for {task_id}");
    }

    fn resolve_fixture_requests_with_timeout(
        service: &Arc<Service>,
        task_id: &str,
        timeout: Duration,
    ) {
        for _ in 0..3 {
            wait_until(service, task_id, timeout, |snapshot| {
                snapshot
                    .approval_requests
                    .iter()
                    .any(|request| request.task_id == task_id && request.status == "pending")
            });
            let pending = service
                .snapshot()
                .unwrap()
                .approval_requests
                .into_iter()
                .find(|request| request.task_id == task_id && request.status == "pending");
            let Some(request) = pending else { return };
            if request.input.is_some() {
                service
                    .resolve_input_request(
                        &request.id,
                        json!({"answers":{"confirm":{"answers":["yes"]}}}),
                    )
                    .unwrap();
            } else {
                service
                    .resolve_approval_request(&request.id, ApprovalDecision::ApproveOnce)
                    .unwrap();
            }
        }
    }

    fn resolve_fixture_requests(service: &Arc<Service>, task_id: &str) {
        resolve_fixture_requests_with_timeout(service, task_id, Duration::from_secs(5));
    }

    fn paced_fixture_wrapper(name: &str) -> PathBuf {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../scripts/fixtures/codex-app-server/mock.mjs");
        let executable = std::env::temp_dir().join(format!(
            "monitter-app-server-{name}-fixture-{}",
            crate::id()
        ));
        let script = format!(
            "#!/bin/sh\nunset MONITTER_FIXTURE_ERROR MONITTER_FIXTURE_VERIFY_MCP_HTTP MONITTER_FIXTURE_DELAY_THREAD_RESUME_MS MONITTER_FIXTURE_UNIQUE_IDS\nMONITTER_FIXTURE_DELTA_TICKS=2 MONITTER_FIXTURE_DELTA_INTERVAL_MS=0 exec /usr/bin/env node {}\n",
            crate::runner::posix_quote(&fixture.to_string_lossy())
        );
        std::fs::write(&executable, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        executable
    }

    #[test]
    fn app_server_flushes_dirty_deltas_before_waiting_for_approval() {
        let executable = paced_fixture_wrapper("flush-before-approval");
        let service = Service::open(None, dir("flush-before-approval")).unwrap();
        let task = running_task(&service, executable.to_str().unwrap());
        let _cleanup = FixtureCleanup {
            service: Some(service.clone()),
            task_id: task.id.clone(),
            state_dir: service.runtime_dir.clone(),
            executable,
        };

        service
            .launch(task.id.clone(), "flush buffered fixture deltas".into())
            .unwrap();
        wait_until(&service, &task.id, Duration::from_secs(5), |snapshot| {
            snapshot
                .approval_requests
                .iter()
                .any(|request| request.task_id == task.id && request.status == "pending")
        });

        let snapshot = service.cancel(&task.id).unwrap();
        let assistant = snapshot
            .messages
            .iter()
            .find(|message| message.task_id == task.id && message.role == "assistant")
            .expect("first delta must be durable before cancellation");
        assert_eq!(assistant.text, "fixture response fixture response 2");
        assert_eq!(assistant.stream_status.as_deref(), Some("interrupted"));
    }

    #[test]
    fn app_server_fixture_round_trip_persists_stream_and_interaction_records() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../scripts/fixtures/codex-app-server/mock.mjs");
        let executable =
            std::env::temp_dir().join(format!("monitter-app-server-fixture-{}", crate::id()));
        std::fs::copy(&root, &executable).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let service = Service::open(None, dir("round-trip")).unwrap();
        let task = running_task(&service, executable.to_str().unwrap());
        service
            .launch(task.id.clone(), "hello fixture".into())
            .unwrap();

        // Resolve each durable request as it arrives, preserving the same
        // service path used by the UI rather than writing to the child stdin.
        wait_until(&service, &task.id, Duration::from_secs(5), |snapshot| {
            snapshot
                .approval_requests
                .iter()
                .any(|request| request.task_id == task.id)
        });
        service
            .mutate(None, |snapshot| {
                snapshot.settings.busy_message_mode = "steer".into();
                Ok(())
            })
            .unwrap();
        service
            .send_fast(task.id.clone(), "steered fixture".into(), vec![])
            .unwrap();
        wait_until(&service, &task.id, Duration::from_secs(5), |snapshot| {
            snapshot.messages.iter().any(|message| {
                message.task_id == task.id
                    && message.role == "user"
                    && message.text == "steered fixture"
            })
        });
        let steering = service.snapshot().unwrap();
        assert!(steering
            .queued_messages
            .iter()
            .all(|message| message.task_id != task.id));
        assert!(steering
            .tasks
            .iter()
            .any(|item| item.id == task.id && item.status == "running"));
        resolve_fixture_requests(&service, &task.id);
        wait_until(&service, &task.id, Duration::from_secs(5), |snapshot| {
            snapshot
                .tasks
                .iter()
                .find(|item| item.id == task.id)
                .is_some_and(|item| item.status == "completed")
        });
        let snapshot = service.snapshot().unwrap();
        let native = snapshot
            .tasks
            .iter()
            .find(|item| item.id == task.id)
            .unwrap()
            .native_session_id
            .clone();
        assert_eq!(
            snapshot
                .messages
                .iter()
                .filter(|message| message.task_id == task.id && message.role == "assistant")
                .count(),
            1
        );
        assert!(snapshot
            .approval_requests
            .iter()
            .any(|request| request.input.is_some()));
        let control = service.resident_control(&task.id).unwrap().unwrap();
        service
            .send_fast(task.id.clone(), "second fixture".into(), vec![])
            .unwrap();
        resolve_fixture_requests(&service, &task.id);
        wait_until(&service, &task.id, Duration::from_secs(5), |snapshot| {
            snapshot
                .messages
                .iter()
                .filter(|message| message.task_id == task.id && message.role == "assistant")
                .count()
                == 2
        });
        wait_until(&service, &task.id, Duration::from_secs(5), |snapshot| {
            snapshot
                .tasks
                .iter()
                .find(|item| item.id == task.id)
                .is_some_and(|item| item.status == "completed")
        });
        let second = service.snapshot().unwrap();
        assert_eq!(
            second
                .tasks
                .iter()
                .find(|item| item.id == task.id)
                .unwrap()
                .native_session_id,
            native
        );
        assert_eq!(
            service
                .resident_control(&task.id)
                .unwrap()
                .map(|current| Arc::as_ptr(&current)),
            Some(Arc::as_ptr(&control))
        );
        control.terminate_owned();
        let _ = std::fs::remove_dir_all(service.runtime_dir.clone());
        let _ = std::fs::remove_file(executable);
    }

    #[test]
    fn app_server_fixture_http_mcp_survives_two_resident_turns() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../scripts/fixtures/codex-app-server/mock.mjs");
        let executable = std::env::temp_dir().join(format!(
            "monitter-app-server-http-mcp-fixture-{}",
            crate::id()
        ));
        let script = format!(
            "#!/bin/sh\nMONITTER_FIXTURE_VERIFY_MCP_HTTP=1 exec /usr/bin/env node {}\n",
            crate::runner::posix_quote(&root.to_string_lossy())
        );
        std::fs::write(&executable, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let service = Service::open(None, dir("http-mcp-two-turns")).unwrap();
        let task = running_task(&service, executable.to_str().unwrap());
        let _cleanup = FixtureCleanup {
            service: Some(service.clone()),
            task_id: task.id.clone(),
            state_dir: service.runtime_dir.clone(),
            executable: executable.clone(),
        };
        service
            .launch(task.id.clone(), "first HTTP MCP turn".into())
            .unwrap();
        resolve_fixture_requests(&service, &task.id);
        wait_until(&service, &task.id, Duration::from_secs(5), |snapshot| {
            snapshot
                .messages
                .iter()
                .filter(|message| message.task_id == task.id && message.role == "assistant")
                .count()
                == 1
        });
        service
            .send_fast(task.id.clone(), "second HTTP MCP turn".into(), vec![])
            .unwrap();
        resolve_fixture_requests(&service, &task.id);
        wait_until(&service, &task.id, Duration::from_secs(5), |snapshot| {
            snapshot
                .messages
                .iter()
                .filter(|message| message.task_id == task.id && message.role == "assistant")
                .count()
                == 2
        });
        let snapshot = service.snapshot().unwrap();
        assert!(snapshot
            .messages
            .iter()
            .any(|message| message.task_id == task.id && message.text == "fixture response"));
        service
            .resident_control(&task.id)
            .unwrap()
            .unwrap()
            .terminate_owned();
        wait_until(&service, &task.id, Duration::from_secs(5), |_| {
            !service
                .collaboration_grants
                .lock()
                .unwrap()
                .contains_key(&task.id)
        });
    }

    #[test]
    fn delegated_model_and_effort_reach_fixture_app_server_requests() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../scripts/fixtures/codex-app-server/mock.mjs");
        let executable = std::env::temp_dir().join(format!(
            "monitter-app-server-delegation-fixture-{}",
            crate::id()
        ));
        let request_log = std::env::temp_dir().join(format!(
            "monitter-app-server-delegation-requests-{}.jsonl",
            crate::id()
        ));
        let script = format!(
            "#!/bin/sh\n/usr/bin/tee -a {} | /usr/bin/env node {}\n",
            crate::runner::posix_quote(&request_log.to_string_lossy()),
            crate::runner::posix_quote(&fixture.to_string_lossy())
        );
        std::fs::write(&executable, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700))
                .unwrap();
        }

        let state_dir = dir("delegated-model-wire");
        let service = Service::open(None, state_dir.clone()).unwrap();
        let executable_text = executable.to_string_lossy().into_owned();
        service
            .mutate(None, |snapshot| {
                snapshot.hosts[0].codex_path = executable_text.clone();
                Ok(())
            })
            .unwrap();
        let root = running_task(&service, &executable_text);
        let mut recipient_agent = service
            .snapshot()
            .unwrap()
            .agents
            .into_iter()
            .find(|agent| agent.id == root.agent_id)
            .unwrap();
        recipient_agent.id.clear();
        recipient_agent.name = "Fixture reviewer".into();
        recipient_agent.model = "saved-default-model".into();
        recipient_agent.collaboration_enabled = true;
        service.save_agent(recipient_agent).unwrap();
        let recipient = service
            .snapshot()
            .unwrap()
            .agents
            .into_iter()
            .find(|agent| agent.name == "Fixture reviewer")
            .unwrap();

        let target = service.delegation_target(&root.id, &recipient.id).unwrap();
        let catalog_key = crate::model_catalog_key(
            &target.host,
            &target.agent.provider,
            &target.cwd,
            target.agent.codex_home.as_deref(),
            target.agent.acp.as_ref(),
        );
        service.model_catalogs.lock().unwrap().insert(
            catalog_key,
            (
                Instant::now(),
                ModelCatalog {
                    models: vec![CatalogModel {
                        id: "fixture-model".into(),
                        name: "Fixture model".into(),
                        description: "Local app-server test model".into(),
                        reasoning_efforts: vec![ReasoningEffortOption {
                            id: "low".into(),
                            description: "Low effort".into(),
                        }],
                        default_effort: Some("low".into()),
                        supports_fast: false,
                        fast_description: None,
                    }],
                    current: ModelCatalogCurrent {
                        model: "saved-default-model".into(),
                        reasoning_effort: None,
                        fast_mode: None,
                    },
                    source: "app-server fixture test".into(),
                    warning: None,
                },
            ),
        );

        let mut cleanup = FixtureCleanup {
            service: Some(service.clone()),
            task_id: root.id.clone(),
            state_dir: service.runtime_dir.clone(),
            executable: executable.clone(),
        };
        let queued = service
            .protocol(
                &root.id,
                "delegate_task",
                json!({
                    "to_agent_id": recipient.id,
                    "title": "Wire model selection",
                    "message": "Check the fixture request parameters.",
                    "request_id": "fixture-model-wire-1",
                    "model": "fixture-model",
                    "reasoning_effort": "low"
                }),
            )
            .unwrap();
        let child_id = queued["to_task_id"].as_str().unwrap().to_string();
        cleanup.task_id = child_id.clone();
        service.dispatch_collaborations();

        let timeout = Duration::from_secs(15);
        resolve_fixture_requests_with_timeout(&service, &child_id, timeout);
        wait_until(&service, &child_id, timeout, |snapshot| {
            snapshot
                .tasks
                .iter()
                .any(|task| task.id == child_id && task.status == "completed")
        });

        let requests = std::fs::read_to_string(&request_log).unwrap();
        let frames = requests
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .collect::<Vec<_>>();
        let thread_start = frames
            .iter()
            .find(|frame| frame["method"] == "thread/start")
            .expect("fixture received thread/start");
        assert_eq!(thread_start["params"]["model"], "fixture-model");
        let turn_start = frames
            .iter()
            .find(|frame| frame["method"] == "turn/start")
            .expect("fixture received turn/start");
        assert_eq!(turn_start["params"]["model"], "fixture-model");
        assert_eq!(turn_start["params"]["effort"], "low");
        drop(cleanup);
        let _ = std::fs::remove_file(request_log);
    }

    #[test]
    fn stale_app_server_turn_cannot_mutate_replacement_run() {
        let service = Service::open(None, dir("stale-turn")).unwrap();
        let task = running_task(&service, "/bin/echo");
        let stale = service.reserve_run(&task.id).unwrap();
        stale.set_app_server_thread("thread-1".into());
        stale.set_app_server_turn("turn-1".into());
        assert!(service
            .app_server_message(&task.id, &stale, "turn-1", "item-1", "live", None, false, None)
            .is_ok());
        stale.cancel();
        assert!(service
            .app_server_message(&task.id, &stale, "turn-1", "item-1", "stale", None, true, None)
            .is_err());
        let _ = std::fs::remove_dir_all(service.runtime_dir.clone());
    }

    #[test]
    fn ambiguous_reply_failure_retires_exact_current_turn() {
        let service = Service::open(None, dir("reply-retirement")).unwrap();
        let task = running_task(&service, "/bin/echo");
        let control = service.reserve_run(&task.id).unwrap();
        control.set_app_server_thread("thread-retire".into());
        control.set_app_server_turn("turn-current".into());

        let started = Instant::now();
        assert!(service.fail_app_server_turn_and_retire(
            &task.id,
            &control,
            "turn-current",
            "approval delivery is unknown".into(),
        ));
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(control.is_cancelled());
        assert_eq!(control.current_app_server_turn(), None);
        let snapshot = service.snapshot().unwrap();
        assert_eq!(
            snapshot
                .tasks
                .iter()
                .find(|item| item.id == task.id)
                .unwrap()
                .status,
            "error"
        );
        assert!(snapshot.events.iter().any(|event| {
            event.task_id == task.id
                && event.title == "Resident transport turn failed"
                && event.detail.as_ref() == "approval delivery is unknown"
        }));
        let _ = std::fs::remove_dir_all(service.runtime_dir.clone());
    }

    #[test]
    fn stale_turn_failure_leaves_newer_turn_running_and_uncancelled() {
        let service = Service::open(None, dir("stale-reply-retirement")).unwrap();
        let task = running_task(&service, "/bin/echo");
        let control = service.reserve_run(&task.id).unwrap();
        control.set_app_server_thread("thread-stale".into());
        control.set_app_server_turn("turn-old".into());
        control.set_app_server_turn("turn-new".into());

        assert!(!service.fail_app_server_turn_and_retire(
            &task.id,
            &control,
            "turn-old",
            "late approval delivery failure".into(),
        ));
        assert!(!control.is_cancelled());
        assert_eq!(control.current_app_server_turn().as_deref(), Some("turn-new"));
        let snapshot = service.snapshot().unwrap();
        assert_eq!(
            snapshot
                .tasks
                .iter()
                .find(|item| item.id == task.id)
                .unwrap()
                .status,
            "running"
        );
        assert!(!snapshot.events.iter().any(|event| {
            event.task_id == task.id && event.title == "Resident transport turn failed"
        }));
        let _ = std::fs::remove_dir_all(service.runtime_dir.clone());
    }

    #[test]
    fn replaced_run_cannot_retire_the_current_owner() {
        let service = Service::open(None, dir("replaced-reply-retirement")).unwrap();
        let task = running_task(&service, "/bin/echo");
        let stale = service.reserve_run(&task.id).unwrap();
        stale.set_app_server_thread("thread-shared".into());
        stale.set_app_server_turn("turn-shared".into());
        service.release_app_server_run(&task.id, &stale);
        let current = service.reserve_run(&task.id).unwrap();
        current.set_app_server_thread("thread-shared".into());
        current.set_app_server_turn("turn-shared".into());

        assert!(!service.fail_app_server_turn_and_retire(
            &task.id,
            &stale,
            "turn-shared",
            "replaced owner's failure".into(),
        ));
        assert!(!stale.is_cancelled());
        assert!(!current.is_cancelled());
        assert_eq!(current.current_app_server_turn().as_deref(), Some("turn-shared"));
        let snapshot = service.snapshot().unwrap();
        assert_eq!(
            snapshot
                .tasks
                .iter()
                .find(|item| item.id == task.id)
                .unwrap()
                .status,
            "running"
        );
        assert!(!snapshot.events.iter().any(|event| {
            event.task_id == task.id && event.title == "Resident transport turn failed"
        }));
        current.terminate_owned();
        let _ = std::fs::remove_dir_all(service.runtime_dir.clone());
    }

    #[test]
    fn unavailable_codex_steer_returns_the_message_to_fifo() {
        let service = Service::open(None, dir("steer-fallback")).unwrap();
        let task = running_task(&service, "/bin/echo");
        service
            .mutate(None, |snapshot| {
                snapshot.settings.busy_message_mode = "steer".into();
                Ok(())
            })
            .unwrap();

        assert!(service
            .accept_send(task.id.clone(), "wait for the next turn".into(), vec![])
            .unwrap()
            .is_none());
        let snapshot = service.snapshot().unwrap();
        let queued = snapshot
            .queued_messages
            .iter()
            .find(|message| message.task_id == task.id)
            .unwrap();
        assert_eq!(queued.status, "queued");
        assert!(snapshot.events.iter().any(|event| {
            event.task_id == task.id && event.title == "Codex could not steer; message queued"
        }));
        let _ = std::fs::remove_dir_all(service.runtime_dir.clone());
    }

    #[test]
    fn restart_resumes_saved_thread_once_with_required_http_collaboration() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../scripts/fixtures/codex-app-server/mock.mjs");
        let executable = std::env::temp_dir().join(format!(
            "monitter-app-server-restart-fixture-{}",
            crate::id()
        ));
        let script = format!(
            "#!/bin/sh\nMONITTER_FIXTURE_DELAY_THREAD_RESUME_MS=21000 exec /usr/bin/env node {}\n",
            crate::runner::posix_quote(&root.to_string_lossy())
        );
        std::fs::write(&executable, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let state_dir = dir("restart-resume");
        let service = Service::open(None, state_dir.clone()).unwrap();
        let agent_id = service.snapshot().unwrap().agents[0].id.clone();
        service
            .mutate(None, |snapshot| {
                snapshot.agents[0].collaboration_enabled = true;
                Ok(())
            })
            .unwrap();
        let task = service
            .create_task(CreateTaskInput {
                agent_id,
                title: "restart fixture".into(),
                native_session_id: None,
                parent_task_id: None,
                channel_id: None,
                project_id: None,
                cwd: None,
                model_settings: None,
                sandbox: None,
            })
            .unwrap();
        let mut cleanup = FixtureCleanup {
            service: Some(service.clone()),
            task_id: task.id.clone(),
            state_dir: state_dir.clone(),
            executable: executable.clone(),
        };
        service
            .mutate_data(None, |data| {
                data.task_hosts.get_mut(&task.id).unwrap().codex_path =
                    executable.to_string_lossy().into();
                Ok(())
            })
            .unwrap();
        service
            .send_fast(task.id.clone(), "first prompt".into(), vec![])
            .unwrap();
        resolve_fixture_requests(&service, &task.id);
        wait_until(&service, &task.id, Duration::from_secs(5), |snapshot| {
            snapshot
                .tasks
                .iter()
                .any(|item| item.id == task.id && item.status == "completed")
        });
        let first = service.snapshot().unwrap();
        let native = first
            .tasks
            .iter()
            .find(|item| item.id == task.id)
            .unwrap()
            .native_session_id
            .clone()
            .unwrap();
        assert_eq!(native, "00000000-0000-7000-8000-000000000001");
        assert_eq!(
            first
                .messages
                .iter()
                .filter(|item| item.task_id == task.id && item.role == "assistant")
                .count(),
            1
        );
        // The completed fixture task cannot be cancelled through the service
        // API. Stop only its owned runtime before exercising cold resume.
        if let Some(control) = service.runs.lock().unwrap().tasks.get(&task.id).cloned() {
            control.terminate_owned();
        }
        let stop_deadline = Instant::now() + Duration::from_secs(5);
        while service.runs.lock().unwrap().tasks.contains_key(&task.id) {
            assert!(
                Instant::now() < stop_deadline,
                "fixture process did not stop before restart"
            );
            thread::sleep(Duration::from_millis(20));
        }
        drop(service);
        cleanup.service = None;

        let reopened = Service::open(None, state_dir.clone()).unwrap();
        cleanup.service = Some(reopened.clone());
        reopened
            .send_fast(task.id.clone(), "second prompt".into(), vec![])
            .unwrap();
        resolve_fixture_requests_with_timeout(&reopened, &task.id, Duration::from_secs(35));
        wait_until(&reopened, &task.id, Duration::from_secs(35), |snapshot| {
            snapshot
                .messages
                .iter()
                .filter(|item| item.task_id == task.id && item.role == "assistant")
                .count()
                == 2
        });
        let resumed = reopened.snapshot().unwrap();
        let task_after = resumed
            .tasks
            .iter()
            .find(|item| item.id == task.id)
            .unwrap();
        assert_eq!(
            task_after.native_session_id.as_deref(),
            Some(native.as_str())
        );
        let user_prompts = resumed
            .messages
            .iter()
            .filter(|item| item.task_id == task.id && item.role == "user")
            .collect::<Vec<_>>();
        assert_eq!(
            user_prompts
                .iter()
                .filter(|item| item.text == "first prompt")
                .count(),
            1
        );
        assert_eq!(
            user_prompts
                .iter()
                .filter(|item| item.text == "second prompt")
                .count(),
            1
        );
        assert_eq!(user_prompts.len(), 2);
        let control = reopened.resident_control(&task.id).unwrap().unwrap();
        control.terminate_owned();
    }

    #[test]
    fn same_item_updates_stream_without_duplicate_message() {
        let service = Service::open(None, dir("dedupe")).unwrap();
        let task = running_task(&service, "/bin/echo");
        let control = service.reserve_run(&task.id).unwrap();
        control.set_app_server_thread("thread-2".into());
        control.set_app_server_turn("turn-2".into());
        service
            .app_server_message(
                &task.id,
                &control,
                "turn-2",
                "turn-2:item-2",
                "one",
                Some("final_answer"),
                false,
                None,
            )
            .unwrap();
        service
            .app_server_message(
                &task.id,
                &control,
                "turn-2",
                "turn-2:item-2",
                "one two",
                Some("final_answer"),
                false,
                None,
            )
            .unwrap();
        service
            .app_server_message(
                &task.id,
                &control,
                "turn-2",
                "turn-2:item-2",
                "one two",
                Some("final_answer"),
                true,
                None,
            )
            .unwrap();
        let messages = service
            .snapshot()
            .unwrap()
            .messages
            .into_iter()
            .filter(|m| m.task_id == task.id && m.role == "assistant")
            .collect::<Vec<_>>();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].text, "one two");
        assert_eq!(messages[0].stream_status.as_deref(), Some("complete"));
        assert_eq!(messages[0].phase.as_deref(), Some("final_answer"));
        let _ = std::fs::remove_dir_all(service.runtime_dir.clone());
    }

    #[test]
    fn cancellation_expires_pending_app_server_approval_and_blocks_response() {
        let service = Service::open(None, dir("cancel-approval")).unwrap();
        let task = running_task(&service, "/bin/echo");
        let control = service.reserve_run(&task.id).unwrap();
        control.set_app_server_thread("thread-3".into());
        control.set_app_server_turn("turn-3".into());
        let request = service
            .create_app_server_approval(
                &control,
                "turn-3",
                CreateApprovalRequest {
                    task_id: task.id.clone(),
                    provider: "codex".into(),
                    run_id: "rpc:3".into(),
                    tool: "Command execution".into(),
                    summary: "Run fixture".into(),
                    detail: "fixture".into(),
                    risk: "high".into(),
                    raw_input: None,
                },
                None,
            )
            .unwrap();
        service.cancel(&task.id).unwrap();
        assert!(service
            .resolve_approval_request(&request.id, ApprovalDecision::ApproveOnce)
            .is_err());
        assert_eq!(
            service.snapshot().unwrap().approval_requests[0].status,
            "expired"
        );
        let _ = std::fs::remove_dir_all(service.runtime_dir.clone());
    }

    #[test]
    fn subagent_ingestion_excludes_parent_root_on_both_native_paths() {
        for resident in [false, true] {
            let path = dir("subagent-root");
            let service = Service::open(None, path.clone()).unwrap();
            let task = running_task(&service, "/bin/echo");
            let control = service.reserve_run(&task.id).unwrap();
            control.set_app_server_thread("native-root".into());
            control.set_app_server_turn("parent-turn".into());
            let items = [
                json!({"type":"subAgentActivity","agentThreadId":"native-root","agentPath":"/root","kind":"interacted"}),
                // A path label alone must never hide a genuine child.
                json!({"type":"subAgentActivity","agentThreadId":"real-child","agentPath":"/root","kind":"started"}),
                json!({"type":"collabAgentToolCall","senderThreadId":"real-child","receiverThreadIds":["native-root","nested-child"],"agentsStates":{"native-root":{"status":"running"},"nested-child":{"status":"running"}}}),
            ];
            for (index, item) in items.into_iter().enumerate() {
                let parsed = Parsed {
                    native_session_id: (index == 0).then(|| "native-root".into()),
                    assistant: None,
                    event: Some(("subagent".into(), "Native activity".into(), item.to_string())),
                    failed: false,
                };
                if resident {
                    service.app_server_event(&task.id, &control, Some("parent-turn"), parsed).unwrap();
                } else {
                    service.apply_event(&task.id, parsed).unwrap();
                }
            }
            let snapshot = service.snapshot().unwrap();
            let mut ids = snapshot.subagent_sessions.iter().map(|row| row.id.as_str()).collect::<Vec<_>>();
            ids.sort_unstable();
            assert_eq!(ids, ["codex:nested-child", "codex:real-child"], "resident={resident}");
            assert_eq!(snapshot.events.iter().filter(|event| event.kind == "subagent").count(), 3);
            let parent = snapshot.tasks.iter().find(|row| row.id == task.id).unwrap();
            assert_eq!(parent.native_session_id.as_deref(), Some("native-root"));
            assert_eq!(parent.status, "running");
            service.cleanup();
            drop(service);
            std::fs::remove_dir_all(path).unwrap();
        }
    }

    #[test]
    fn subagent_assignment_checks_only_follow_new_durable_codex_children() {
        for resident in [false, true] {
            let path = dir("subagent-assignment");
            let service = Service::open(None, path.clone()).unwrap();
            let task = running_task(&service, "/bin/echo");
            let control = service.reserve_run(&task.id).unwrap();
            control.mark_resident();
            control.set_app_server_thread("native-root".into());
            control.set_app_server_turn("parent-turn".into());
            service.mutate(None, |snapshot| {
                snapshot.tasks.iter_mut().find(|row| row.id == task.id).unwrap()
                    .native_session_id = Some("native-root".into());
                for (thread, status) in [("old-child", "running"), ("finished-child", "completed")] {
                    let mut item = json!({"type":"collabAgentToolCall", "senderThreadId":"native-root",
                        "receiverThreadIds":[thread], "agentsStates":{}});
                    item["agentsStates"][thread] = json!({"status":status});
                    for update in crate::runner::parse_codex_subagent_updates(&item, &task.id) {
                        upsert_task_subagent_session(snapshot, update, now());
                    }
                }
                Ok(())
            }).unwrap();
            let ingest = |item: serde_json::Value| {
                let parsed = Parsed { native_session_id: None, assistant: None,
                    event: Some(("subagent".into(), "Native activity".into(), item.to_string())), failed: false };
                if resident {
                    service.app_server_event(&task.id, &control, Some("parent-turn"), parsed)
                } else {
                    service.apply_event(&task.id, parsed)
                }
            };
            // Root mentions, existing-row interactions and ACP rows do not wake Codex probes.
            for item in [
                json!({"type":"subAgentActivity","agentThreadId":"native-root","kind":"started"}),
                json!({"type":"subAgentActivity","agentThreadId":"old-child","kind":"interacted"}),
                json!({"sessionUpdate":"subagent_spawned","subagentSessionId":"acp-child"}),
            ] {
                ingest(item).unwrap();
                assert!(service.pending_subagent_assignment_check_ids().is_empty());
            }
            let assigned = json!({"type":"subAgentActivity","agentThreadId":"new-child","kind":"started"});
            ingest(assigned.clone()).unwrap();
            assert_eq!(service.pending_subagent_assignment_check_ids(), ["codex:old-child"]);
            // Replay must not enqueue the newly assigned child as its own older sibling.
            ingest(assigned).unwrap();
            assert_eq!(service.pending_subagent_assignment_check_ids(), ["codex:old-child"]);
            let snapshot = service.snapshot().unwrap();
            assert!(snapshot.subagent_sessions.iter().any(|row| row.id == "codex:new-child" && row.status == "running"));
            assert!(snapshot.subagent_sessions.iter().any(|row| row.id == "acp:acp-child"));
            drop(control);
            drop(service);
            std::fs::remove_dir_all(path).unwrap();
        }
    }

    #[test]
    fn subagent_assignment_persistence_failure_does_not_enqueue_or_publish() {
        for resident in [false, true] {
            let path = dir("subagent-assignment-failure");
            let service = Service::open(None, path.clone()).unwrap();
            let task = running_task(&service, "/bin/echo");
            let control = service.reserve_run(&task.id).unwrap();
            control.mark_resident();
            control.set_app_server_thread("native-root".into());
            control.set_app_server_turn("parent-turn".into());
            service.mutate(None, |snapshot| {
                snapshot.tasks.iter_mut().find(|row| row.id == task.id).unwrap()
                    .native_session_id = Some("native-root".into());
                let item = json!({"type":"subAgentActivity","agentThreadId":"old-child","kind":"started"});
                for update in crate::runner::parse_codex_subagent_updates(&item, &task.id) {
                    upsert_task_subagent_session(snapshot, update, now());
                }
                Ok(())
            }).unwrap();
            let connection = rusqlite::Connection::open(path.join("state.sqlite3")).unwrap();
            connection.execute_batch("CREATE TRIGGER assignment_fail BEFORE INSERT ON entities WHEN NEW.collection='events' BEGIN SELECT RAISE(ABORT,'assignment fixture failure'); END;").unwrap();
            let before = service.ui_snapshot(None).unwrap();
            let parsed = Parsed { native_session_id: None, assistant: None,
                event: Some(("subagent".into(), "Native activity".into(),
                    json!({"type":"subAgentActivity","agentThreadId":"new-child","kind":"started"}).to_string())), failed: false };
            let result = if resident {
                service.app_server_event(&task.id, &control, Some("parent-turn"), parsed)
            } else {
                service.apply_event(&task.id, parsed)
            };
            assert!(result.is_err());
            assert!(service.pending_subagent_assignment_check_ids().is_empty());
            let after = service.ui_snapshot(None).unwrap();
            assert_eq!(before.revision, after.revision);
            assert_eq!(before.snapshot, after.snapshot);
            assert!(!service.snapshot().unwrap().subagent_sessions.iter().any(|row| row.id == "codex:new-child"));
            drop(connection);
            drop(control);
            drop(service);
            std::fs::remove_dir_all(path).unwrap();
        }
    }

    #[test]
    fn denial_is_persisted_and_generated_image_is_attached_to_final_message() {
        let service = Service::open(None, dir("deny-image")).unwrap();
        let task = running_task(&service, "/bin/echo");
        let control = service.reserve_run(&task.id).unwrap();
        control.set_app_server_thread("thread-image".into());
        control.set_app_server_turn("turn-image".into());
        let request = service
            .create_app_server_approval(
                &control,
                "turn-image",
                CreateApprovalRequest {
                    task_id: task.id.clone(),
                    provider: "codex".into(),
                    run_id: "rpc:image".into(),
                    tool: "Command execution".into(),
                    summary: "Run fixture".into(),
                    detail: "fixture".into(),
                    risk: "high".into(),
                    raw_input: None,
                },
                None,
            )
            .unwrap();
        service
            .resolve_approval_request(&request.id, ApprovalDecision::Deny)
            .unwrap();
        assert_eq!(
            service.snapshot().unwrap().approval_requests[0].status,
            "denied"
        );
        service
            .app_server_event(
                &task.id,
                &control,
                Some("turn-image"),
                Parsed {
                    native_session_id: None,
                    assistant: None,
                    event: Some((
                        "computer_image".into(),
                        "MCP image result".into(),
                        "/9j/2Q==".into(),
                    )),
                    failed: false,
                },
            )
            .unwrap();
        service
            .app_server_message(
                &task.id,
                &control,
                "turn-image",
                "turn-image:item",
                "image reply",
                None,
                true,
                None,
            )
            .unwrap();
        let message = service
            .snapshot()
            .unwrap()
            .messages
            .into_iter()
            .find(|item| item.task_id == task.id && item.role == "assistant")
            .unwrap();
        assert_eq!(message.attachments.len(), 1);
        assert_eq!(message.attachments[0].mime_type, "image/jpeg");
        control.terminate_owned();
        let _ = std::fs::remove_dir_all(service.runtime_dir.clone());
    }

    #[cfg(unix)]
    #[test]
    fn claude_model_catalog_uses_launcher_and_invalidates_cache_on_path_change() {
        use std::os::unix::fs::PermissionsExt;

        let root = dir("claude-catalog");
        std::fs::create_dir_all(&root).unwrap();
        let fixture = |name: &str, model: &str| {
            let path = root.join(name);
            let response = json!({"type":"control_response","response":{
                "subtype":"success","request_id":"monitter-models-1",
                "response":{"models":[{"value":model,"displayName":model,"description":"fixture"}]}
            }});
            let script = format!(
                "#!/bin/sh\nread -r request || exit 1\nprintf 'run\\n' >> \"$0.count\"\nprintf '%s\\n' '{}'\n",
                response
            );
            std::fs::write(&path, script).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
            path
        };
        let first = fixture("first", "sonnet");
        let second = fixture("second", "opus");
        let service = Service::open(None, root.join("state")).unwrap();
        let mut host = service.snapshot().unwrap().hosts[0].clone();
        host.claude_path = first.to_string_lossy().into_owned();
        let cwd = root.to_str().unwrap();
        let catalog = service.model_catalog(&host, "claude", cwd, None, false).unwrap();
        assert_eq!(catalog.models[0].id, "sonnet");
        assert_eq!(catalog.models[0].reasoning_efforts.iter().map(|effort| effort.id.as_str()).collect::<Vec<_>>(), vec!["low", "medium", "high", "xhigh", "max"]);
        assert!(!catalog.models[0].supports_fast);
        service.model_catalog(&host, "claude", cwd, None, false).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("first.count")).unwrap().lines().count(), 1);
        service.model_catalog(&host, "claude", cwd, None, true).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("first.count")).unwrap().lines().count(), 2);
        host.claude_path = second.to_string_lossy().into_owned();
        let catalog = service.model_catalog(&host, "claude", cwd, None, false).unwrap();
        assert_eq!(catalog.models[0].id, "opus");
        assert_eq!(std::fs::read_to_string(root.join("second.count")).unwrap().lines().count(), 1);
        drop(service);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn model_catalog_cache_drops_entries_on_clear() {
        let service = Service::open(None, dir("clear-catalog")).unwrap();
        let host = service.snapshot().unwrap().hosts[0].clone();
        let key_a = crate::model_catalog_key(
            &host, "codex", "/tmp", Some("/tmp"), None,
        );
        let key_b = crate::model_catalog_key(
            &host, "opencode", "/tmp", None, None,
        );
        service
            .model_catalogs
            .lock()
            .unwrap()
            .insert(key_a, (Instant::now(), ModelCatalog {
                models: vec![],
                current: ModelCatalogCurrent { model: String::new(), reasoning_effort: None, fast_mode: None },
                source: "fixture".into(),
                warning: None,
            }));
        service
            .model_catalogs
            .lock()
            .unwrap()
            .insert(key_b, (Instant::now(), ModelCatalog {
                models: vec![],
                current: ModelCatalogCurrent { model: String::new(), reasoning_effort: None, fast_mode: None },
                source: "fixture".into(),
                warning: None,
            }));
        assert_eq!(service.model_catalogs.lock().unwrap().len(), 2);
        service.clear_model_catalog_cache().unwrap();
        assert!(
            service.model_catalogs.lock().unwrap().is_empty(),
            "clear_model_catalog_cache should drop every entry"
        );
    }

    #[test]
    fn codex_cli_version_probe_never_panics() {
        // The version probe is the cache-key suffix; it must be deterministic
        // for the same binary and the same default PATH lookup. An empty
        // return is acceptable when codex is not on PATH. We just assert
        // the function returns a String and does not panic.
        let version = crate::codex_cli_version("");
        let _ = version;
    }
}
