//! External execution authority. The grant lock precedes the state writer;
//! the writer checks scope and quota against the state it will commit.
use crate::external_mcp_store::{ExternalMcpClient, ExternalMcpPreset, ProjectScope};
use crate::model::{self, RunEvent, Snapshot, Task};
use crate::Service;
use std::sync::{atomic::Ordering, Arc};

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ExternalTaskSource {
    pub client_id: String,
    orchestrator: bool,
    lifecycle: bool,
    authenticated_hash: Option<String>,
    authenticated_key: Option<Option<String>>,
}

impl std::fmt::Debug for ExternalTaskSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExternalTaskSource")
            .field("client_id", &self.client_id)
            .field("orchestrator", &self.orchestrator)
            .finish_non_exhaustive()
    }
}

impl ExternalTaskSource {
    pub(crate) fn authenticated(
        client: &ExternalMcpClient,
        orchestrator: bool,
        lifecycle: bool,
    ) -> Self {
        Self {
            client_id: client.id.clone(),
            orchestrator,
            lifecycle,
            authenticated_hash: Some(client.token_hash.clone()),
            authenticated_key: Some(client.public_key.clone()),
        }
    }

    pub(crate) fn persisted(client_id: String, orchestrator: bool) -> Self {
        Self {
            client_id,
            orchestrator,
            lifecycle: false,
            authenticated_hash: None,
            authenticated_key: None,
        }
    }
}

pub(crate) fn project_allowed(client: &ExternalMcpClient, project_id: &str) -> bool {
    match &client.project_scope {
        ProjectScope::AllProjects => true,
        ProjectScope::AllowList { project_ids } => project_ids.iter().any(|id| id == project_id),
        ProjectScope::SelectedTasks {
            project_id: allowed,
            ..
        } => allowed == project_id,
    }
}

pub(crate) fn authorize_project(
    snapshot: &Snapshot,
    client: &ExternalMcpClient,
    project_id: &str,
) -> Result<(), String> {
    if client
        .expires_at
        .is_some_and(|expiry| model::now() >= expiry)
    {
        return Err("External MCP client expired before admission.".into());
    }
    if !project_allowed(client, project_id) || !snapshot.projects.iter().any(|p| p.id == project_id)
    {
        return Err("Project not found or not permitted.".into());
    }
    Ok(())
}

pub(crate) fn authorize_task<'a>(
    snapshot: &'a Snapshot,
    client: &ExternalMcpClient,
    task_id: &str,
) -> Result<&'a Task, String> {
    snapshot
        .tasks
        .iter()
        .find(|task| {
            task.id == task_id
                && match &client.project_scope {
                    ProjectScope::SelectedTasks { task_ids, .. } => task_ids.contains(&task.id),
                    _ => true,
                }
                && task
                    .project_id
                    .as_deref()
                    .is_some_and(|id| authorize_project(snapshot, client, id).is_ok())
                && snapshot
                    .agents
                    .iter()
                    .any(|a| a.id == task.agent_id && !a.internal)
        })
        .ok_or_else(|| "Task not found or not permitted.".into())
}

#[cfg(feature = "experimental-gpui")]
pub(crate) fn authorize_supervised_task<'a>(
    snapshot: &'a Snapshot,
    client: &ExternalMcpClient,
    task_id: &str,
) -> Result<&'a Task, String> {
    let task = authorize_task(snapshot, client, task_id)?;
    authorize_agent(snapshot, client, &task.agent_id, Some(&task.sandbox))
        .map_err(|_| "Task not found or not permitted.")?;
    Ok(task)
}

pub(crate) fn authorize_agent(
    snapshot: &Snapshot,
    client: &ExternalMcpClient,
    agent_id: &str,
    sandbox: Option<&str>,
) -> Result<(), String> {
    let agent = snapshot
        .agents
        .iter()
        .find(|a| a.id == agent_id && !a.internal)
        .ok_or("Agent not found or not permitted.")?;
    if client
        .allowed_agent_ids
        .as_ref()
        .is_some_and(|ids| !ids.iter().any(|id| id == agent_id))
    {
        return Err("Agent not found or not permitted.".into());
    }
    let sandbox = sandbox.unwrap_or(&agent.sandbox);
    if client
        .allowed_sandboxes
        .as_ref()
        .is_some_and(|modes| !modes.iter().any(|mode| mode == sandbox))
    {
        return Err("Sandbox is not permitted.".into());
    }
    Ok(())
}

pub(crate) fn authorize_quota(
    snapshot: &Snapshot,
    client: &ExternalMcpClient,
    exclude_task: Option<&str>,
) -> Result<(), String> {
    let cap = client.max_concurrent_tasks.unwrap_or(8) as usize;
    let running = snapshot
        .tasks
        .iter()
        .filter(|task| {
            task.status == "running"
                && Some(task.id.as_str()) != exclude_task
                && task.project_id.as_deref().is_some_and(|id| {
                    project_allowed(client, id)
                        && snapshot.projects.iter().any(|project| project.id == id)
                })
                && snapshot
                    .agents
                    .iter()
                    .any(|agent| agent.id == task.agent_id && !agent.internal)
        })
        .take(cap)
        .count();
    if running >= cap {
        return Err(
            "External MCP task concurrency limit reached; retry when an active task finishes."
                .into(),
        );
    }
    Ok(())
}

/// Display identity from the admitted grant, never from tool arguments or prompt text.
pub(crate) fn sender_name(client: &ExternalMcpClient) -> String {
    let name: String = client.name.chars().filter(|c| !c.is_control()).take(120).collect();
    let name = name.trim();
    if name.is_empty() { "MCP client".into() } else { name.into() }
}

pub(crate) fn actor_name(client: &ExternalMcpClient) -> String {
    format!(
        "External MCP ({})",
        sender_name(client)
    )
}

pub(crate) fn record_action(
    snapshot: &mut Snapshot,
    task_id: &str,
    client: &ExternalMcpClient,
    action: &str,
) {
    snapshot.events.push(Arc::new(RunEvent {
        id: model::id(),
        task_id: task_id.into(),
        kind: "external_mcp".into(),
        title: format!("{action} via {}", actor_name(client)),
        detail: serde_json::json!({"clientId": client.id})
            .to_string()
            .into(),
        created_at: model::now(),
    }));
}

impl Service {
    pub(crate) fn with_external_task_source<T>(
        &self,
        source: Option<&ExternalTaskSource>,
        admit: impl FnOnce(Option<&ExternalMcpClient>) -> Result<T, String>,
    ) -> Result<T, String> {
        let Some(source) = source else {
            return admit(None);
        };
        #[cfg(feature = "experimental-gpui")]
        return self.external_mcp_store.with_active_client(
            &source.client_id,
            model::now(),
            |client| {
                if source
                    .authenticated_hash
                    .as_deref()
                    .is_some_and(|hash| !client.matches_token_hash(hash))
                {
                    return Err("External MCP credential changed before admission.".into());
                }
                if source
                    .authenticated_key
                    .as_ref()
                    .is_some_and(|key| key != &client.public_key)
                {
                    return Err("External MCP device changed before admission.".into());
                }
                if matches!(&client.project_scope, ProjectScope::SelectedTasks { .. })
                    && (!source.lifecycle || client.preset != ExternalMcpPreset::TaskRunner)
                {
                    return Err("Selected tasks grant does not permit this operation.".into());
                }
                if client.preset == ExternalMcpPreset::ReadOnly
                    || (source.orchestrator && client.preset != ExternalMcpPreset::Orchestrator)
                {
                    return Err("External MCP capability no longer permits this operation.".into());
                }
                admit(Some(client))
            },
        );
        #[cfg(not(feature = "experimental-gpui"))]
        {
            let _ = source;
            Err("External MCP is unavailable.".into())
        }
    }

    pub(crate) fn check_external_restart(&self) -> Result<(), String> {
        if self.replacement_preparing.load(Ordering::Acquire)
            || self
                .restart_mode
                .lock()
                .map_err(|_| "Restart lock failed.")?
                .is_some()
        {
            return Err("Server restart is pending; new agent turns are paused.".into());
        }
        if self.stopping.load(Ordering::Acquire) {
            return Err("Monitter is shutting down.".into());
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "experimental-gpui"))]
mod tests {
    use super::*;
    use crate::external_mcp_store::{CreateExternalMcpClientResult, ExternalMcpClientInput};
    use serde_json::{json, Value};

    struct Fixture {
        service: Option<Arc<Service>>,
        root: std::path::PathBuf,
        agent_id: String,
        grant: CreateExternalMcpClientResult,
    }

    impl Fixture {
        fn new(preset: ExternalMcpPreset) -> Self {
            let root = std::env::temp_dir().join(format!("external-task-fixture-{}", model::id()));
            let service = Service::open(None, root.clone()).unwrap();
            let agent_id = service
                .mutate(None, |snapshot| {
                    for (id, name) in [("p", "Granted"), ("other", "Hidden")] {
                        snapshot.projects.push(
                            serde_json::from_value(json!({"id":id,"name":name,"description":""}))
                                .unwrap(),
                        );
                    }
                    let agent = snapshot
                        .agents
                        .iter_mut()
                        .find(|a| a.provider == "codex" && !a.internal)
                        .unwrap();
                    agent.cwd = root.to_string_lossy().into_owned();
                    agent.sandbox = "read-only".into();
                    agent.collaboration_enabled = true;
                    Ok(agent.id.clone())
                })
                .unwrap();
            let store = &service.external_mcp_store;
            let mut settings = store.projection().unwrap().settings;
            settings.enabled = true;
            let config = store
                .save_settings(&settings.revision.clone(), settings)
                .unwrap();
            let grant = store
                .create_client(
                    &config.settings.revision,
                    ExternalMcpClientInput {
                        name: "fixture".into(),
                        public_key: None,
                        enabled: true,
                        project_scope: ProjectScope::AllowList {
                            project_ids: vec!["p".into()],
                        },
                        preset,
                        can_answer_questions: false,
                        can_resolve_approvals: false,
                        can_decline_file_changes: false,
                        can_decline_approvals: false,
                        allow_permanent_rules: false,
                        allowed_agent_ids: Some(vec![agent_id.clone()]),
                        allowed_sandboxes: Some(vec!["read-only".into()]),
                        max_concurrent_tasks: Some(1),
                        expires_at: None,
                    },
                    model::now(),
                )
                .unwrap();
            Self {
                service: Some(service),
                root,
                agent_id,
                grant,
            }
        }

        fn service(&self) -> &Arc<Service> {
            self.service.as_ref().expect("fixture service is open")
        }

        fn reopen(&mut self) {
            if let Some(service) = self.service.take() {
                service.cleanup();
            }
            self.service = Some(Service::open(None, self.root.clone()).unwrap());
        }

        fn call(&self, tool: &str, args: Value) -> Value {
            let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":tool,"arguments":args}});
            crate::external_mcp::handle_authenticated(
                self.service(),
                &self.grant.token,
                "2025-06-18",
                request,
            )
            .unwrap()
            .unwrap()
        }

        fn ok(&self, tool: &str, args: Value) -> Value {
            let reply = self.call(tool, args);
            assert_eq!(reply["result"]["isError"], false, "{reply}");
            reply["result"]["structuredContent"].clone()
        }

        fn create_args(&self, request: &str) -> Value {
            json!({"project_id":"p","agent_id":self.agent_id,"title":"Fixture task","request_id":request})
        }

        fn create(&self, request: &str) -> String {
            self.ok("monitter_create_task", self.create_args(request))["task"]["id"]
                .as_str()
                .unwrap()
                .into()
        }

        fn client_id(&self) -> &str {
            &self.grant.config.clients[0].id
        }

        fn revoke(&self) {
            let store = &self.service().external_mcp_store;
            let revision = store.projection().unwrap().settings.revision;
            store.delete_client(&revision, self.client_id()).unwrap();
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            if let Some(service) = self.service.take() {
                service.cleanup();
            }
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    const RENAME: &str = "monitter_rename_task";

    fn rename_args(task: &str, request: &str) -> Value {
        json!({"task_id":task,"title":"  Review Δ  ","request_id":request})
    }

    #[test]
    fn rename_running_task_preserves_turn_and_replays_only_the_receipt() {
        let mut f = Fixture::new(ExternalMcpPreset::TaskRunner);
        let id = f.create("create");
        let mut expected = f
            .service()
            .mutate(None, |snapshot| {
                let task = snapshot.tasks.iter_mut().find(|t| t.id == id).unwrap();
                task.status = "running".into();
                task.native_session_id = Some("fixture-session".into());
                task.updated_at = 1;
                Ok(task.clone())
            })
            .unwrap();
        let before = f.service().snapshot().unwrap();
        let args = rename_args(&id, "rename");
        assert_eq!(
            f.ok(RENAME, args.clone()),
            json!({
                "task_id":id, "title":"Review Δ", "idempotent_replay":false
            })
        );
        let read = f.ok("monitter_get_task", json!({"task_id":id}));
        assert_eq!(read["task"]["title"], "Review Δ");
        assert_eq!(read["task"]["status"], "running");
        let after = f.service().snapshot().unwrap();
        let task = after.tasks.iter().find(|t| t.id == id).unwrap();
        assert!(task.updated_at > expected.updated_at);
        expected.updated_at = task.updated_at;
        expected.title = "Review Δ".into();
        assert_eq!(task, &expected);
        assert_eq!(after.messages, before.messages);
        assert_eq!(after.queued_messages, before.queued_messages);
        assert_eq!(after.events.len(), before.events.len() + 1);
        assert_eq!(
            after.events.last().unwrap().title,
            "Renamed task via External MCP (fixture)"
        );

        let mut conflict = args.clone();
        conflict["title"] = json!("Another title");
        assert_eq!(f.call(RENAME, conflict)["error"]["code"], -32602);
        f.service().rename_task(&id, "Newer owner title").unwrap();
        f.reopen();
        let revision = f.service().committed_data().unwrap().revision;
        assert_eq!(
            f.ok(RENAME, args),
            json!({
                "task_id":id, "title":"Review Δ", "idempotent_replay":true
            })
        );
        assert_eq!(f.service().committed_data().unwrap().revision, revision);
        assert_eq!(
            f.ok("monitter_get_task", json!({"task_id":id}))["task"]["title"],
            "Newer owner title"
        );
    }

    #[test]
    fn rename_requires_current_write_scope_on_admission_and_replay() {
        let f = Fixture::new(ExternalMcpPreset::TaskRunner);
        let id = f.create("selected");
        let hidden = f.create("hidden");
        let other = f.create("other");
        f.service()
            .mutate(None, |s| {
                let task = s.tasks.iter_mut().find(|t| t.id == other).unwrap();
                task.project_id = Some("other".into());
                task.title = "Private title".into();
                Ok(())
            })
            .unwrap();
        let store = &f.service().external_mcp_store;
        let update = |edit: &dyn Fn(&mut ExternalMcpClientInput)| {
            let config = store.projection().unwrap();
            let mut grant = config.clients[0].grant.clone();
            edit(&mut grant);
            store
                .update_client(&config.settings.revision, f.client_id(), grant, model::now())
                .unwrap();
        };
        let denied = |args| {
            let reply = f.call(RENAME, args);
            assert_eq!(reply["result"]["isError"], true, "{reply}");
            assert_eq!(
                reply["result"]["structuredContent"],
                json!({"error":"Task not found or not permitted."})
            );
            assert!(!reply.to_string().contains("Private title"));
            assert!(!reply.to_string().contains("Review Δ"));
        };
        denied(rename_args(&other, "other-project"));
        denied(rename_args("unknown", "unknown"));
        update(&|g| {
            g.project_scope = ProjectScope::SelectedTasks {
                project_id: "p".into(),
                task_ids: vec![id.clone()],
            }
        });
        denied(rename_args(&hidden, "unselected"));
        let args = rename_args(&id, "selected-rename");
        f.ok(RENAME, args.clone());
        assert_eq!(
            f.ok("monitter_get_task", json!({"task_id":id}))["task"]["title"],
            "Review Δ"
        );
        let revision = f.service().committed_data().unwrap().revision;
        update(&|g| g.allowed_sandboxes = Some(vec!["workspace-write".into()]));
        denied(args.clone());
        denied(rename_args(&id, "sandbox"));
        update(&|g| {
            g.allowed_sandboxes = None;
            g.allowed_agent_ids = Some(vec!["other-agent".into()]);
        });
        denied(args.clone());
        denied(rename_args(&id, "agent"));
        update(&|g| {
            g.allowed_agent_ids = None;
            g.project_scope = ProjectScope::SelectedTasks {
                project_id: "p".into(),
                task_ids: vec![hidden.clone()],
            };
        });
        denied(args);
        update(&|g| g.preset = ExternalMcpPreset::ReadOnly);
        let tools = crate::external_mcp::handle_authenticated(
            f.service(),
            &f.grant.token,
            "2025-06-18",
            json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
        )
        .unwrap()
        .unwrap();
        assert!(!tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == RENAME));
        let reply = f.call(RENAME, rename_args(&hidden, "read-only"));
        assert_eq!(reply["error"]["code"], -32602);
        assert_eq!(f.service().committed_data().unwrap().revision, revision);
        assert_eq!(
            f.ok("monitter_get_task", json!({"task_id":hidden}))["task"]["title"],
            "Fixture task"
        );
    }

    #[test]
    fn rename_validates_arguments_before_writing() {
        let f = Fixture::new(ExternalMcpPreset::Orchestrator);
        let id = f.create("create");
        let revision = f.service().committed_data().unwrap().revision;
        let valid = rename_args(&id, "rename");
        for title in [
            json!(""),
            json!("   "),
            json!("a\nb"),
            json!("\tname"),
            json!("a\u{2028}b"),
            json!("x".repeat(241)),
            json!(null),
            json!(7),
        ] {
            let mut args = valid.clone();
            args["title"] = title;
            assert_eq!(f.call(RENAME, args)["error"]["code"], -32602);
        }
        for field in ["title", "request_id", "task_id"] {
            let mut args = valid.clone();
            args.as_object_mut().unwrap().remove(field);
            assert_eq!(f.call(RENAME, args)["error"]["code"], -32602);
        }
        for (field, value) in [
            ("request_id", json!("")),
            ("request_id", json!("x".repeat(129))),
            ("task_id", json!(" ")),
            ("prompt", json!("unexpected")),
        ] {
            let mut args = valid.clone();
            args[field] = value;
            assert_eq!(f.call(RENAME, args)["error"]["code"], -32602);
        }
        assert_eq!(f.service().committed_data().unwrap().revision, revision);
        let mut args = valid;
        args["title"] = json!("Δ".repeat(240));
        assert_eq!(f.ok(RENAME, args)["title"], "Δ".repeat(240));
    }

    #[test]
    #[ignore = "requires a separately built monitter-mcp fixture binary"]
    fn rename_via_stdio_bridge() {
        use std::io::{BufRead, BufReader, Write};
        use std::process::{Command, Stdio};
        let f = Fixture::new(ExternalMcpPreset::TaskRunner);
        let id = f.create("create");
        let server = crate::external_mcp_loopback::LoopbackServer::start(f.service(), 0).unwrap();
        let mut child = Command::new(std::env::var_os("MONITTER_MCP_FIXTURE_BIN").unwrap())
            .env(
                "MONITTER_MCP_URL",
                format!("http://127.0.0.1:{}/mcp", server.port),
            )
            .env("MONITTER_MCP_TOKEN", &f.grant.token)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap()).lines();
        // The bridge dispatches calls concurrently. Wait for each receipt before retry/readback.
        let mut rpc = |request: Value| {
            writeln!(input, "{request}").unwrap();
            let reply: Value = serde_json::from_str(&output.next().unwrap().unwrap()).unwrap();
            assert_eq!(reply["id"], request["id"]);
            reply["result"].clone()
        };
        let init = rpc(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}));
        assert_eq!(init["protocolVersion"], "2025-06-18");
        let mut call = |n: u32, tool: &str, args: Value| {
            let result = rpc(json!({"jsonrpc":"2.0","id":n,"method":"tools/call","params":{"name":tool,"arguments":args}}));
            assert_eq!(result["isError"], false, "{result}");
            result["structuredContent"].clone()
        };
        let args = rename_args(&id, "rename");
        assert_eq!(call(2, RENAME, args.clone())["idempotent_replay"], false);
        assert_eq!(call(3, RENAME, args)["idempotent_replay"], true);
        let read = call(4, "monitter_get_task", json!({"task_id":id}));
        assert_eq!(read["task"]["title"], "Review Δ");
        drop(input);
        assert!(child.wait().unwrap().success());
    }

    #[test]
    fn authenticated_active_task_discovery_respects_scope_and_is_read_only() {
        let f = Fixture::new(ExternalMcpPreset::TaskRunner);
        let seed = f.create("active-discovery-seed");
        f.service().mutate(None, |snapshot| {
            let template = snapshot.tasks.iter().find(|t| t.id == seed).unwrap().clone();
            snapshot.tasks.retain(|t| t.id != seed);
            let mut internal_agent = snapshot.agents.iter().find(|a| a.id == f.agent_id).unwrap().clone();
            internal_agent.id = "internal-discovery-agent".into();
            internal_agent.internal = true;
            snapshot.agents.push(internal_agent);
            for (id, project, title, status, archived, internal) in [
                ("z", "p", "Zebra", "running", false, false),
                ("a", "p", "Apple", "running", false, false),
                ("other-active", "other", "Beta", "running", false, false),
                ("completed", "p", "Completed", "completed", false, false),
                ("archived", "p", "Archived", "running", true, false),
                ("internal", "p", "Internal", "running", false, true),
            ] {
                let mut task = template.clone();
                task.id = id.into();
                task.project_id = Some(project.into());
                task.title = title.into();
                task.status = status.into();
                task.archived = archived;
                if internal { task.agent_id = "internal-discovery-agent".into(); }
                snapshot.tasks.push(task);
            }
            Ok(())
        }).unwrap();
        let store = &f.service().external_mcp_store;
        let set_scope = |scope| {
            let config = store.projection().unwrap();
            let mut grant = config.clients[0].grant.clone();
            grant.preset = ExternalMcpPreset::ReadOnly;
            grant.project_scope = scope;
            store.update_client(&config.settings.revision, f.client_id(), grant, model::now()).unwrap();
        };
        let list = || f.ok("monitter_list_active_tasks", json!({}));
        set_scope(ProjectScope::AllProjects);
        let before = serde_json::to_value(f.service().snapshot().unwrap()).unwrap();
        assert_eq!(list(), json!({"tasks":[
            {"task_name":"Apple", "project_name":"Granted"},
            {"task_name":"Zebra", "project_name":"Granted"},
            {"task_name":"Beta", "project_name":"Hidden"}
        ]}));
        assert_eq!(serde_json::to_value(f.service().snapshot().unwrap()).unwrap(), before);
        set_scope(ProjectScope::AllowList { project_ids: vec!["p".into()] });
        assert_eq!(list(), json!({"tasks":[
            {"task_name":"Apple", "project_name":"Granted"},
            {"task_name":"Zebra", "project_name":"Granted"}
        ]}));
        set_scope(ProjectScope::SelectedTasks { project_id: "p".into(), task_ids: vec!["z".into()] });
        assert_eq!(list(), json!({"tasks":[{"task_name":"Zebra", "project_name":"Granted"}]}));
        set_scope(ProjectScope::SelectedTasks { project_id: "p".into(), task_ids: vec!["completed".into()] });
        assert_eq!(list(), json!({"tasks":[]}));
    }

    #[test]
    fn selected_tasks_scope_restricts_discovery_mutation_and_replay() {
        let f = Fixture::new(ExternalMcpPreset::TaskRunner);
        let selected = f.create("selected-create");
        let hidden = f.create("hidden-create");
        let store = &f.service().external_mcp_store;
        let config = store.projection().unwrap();
        let mut grant = config.clients[0].grant.clone();
        grant.project_scope = ProjectScope::SelectedTasks {
            project_id: "p".into(),
            task_ids: vec![selected.clone()],
        };
        store
            .update_client(
                &config.settings.revision,
                f.client_id(),
                grant.clone(),
                model::now(),
            )
            .unwrap();
        let req = json!({"jsonrpc":"2.0","id":1,"method":"tools/list"});
        let tools = crate::external_mcp::handle_authenticated(
            f.service(),
            &f.grant.token,
            "2025-06-18",
            req,
        )
        .unwrap()
        .unwrap();
        let names: Vec<_> = tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(names.len(), 9);
        assert!(names.contains(&"monitter_rename_task"));
        assert!(names.contains(&"monitter_get_uptime"));
        assert!(names.contains(&"monitter_mark_build_ready"));
        assert!(!names.contains(&"monitter_create_task"));
        let list = f.ok("monitter_list_tasks", json!({"project_id":"p"}));
        assert_eq!(list["tasks"].as_array().unwrap().len(), 1);
        assert_eq!(list["tasks"][0]["id"], selected);
        assert!(list["tasks"][0].get("cwd").is_none());
        assert_eq!(
            f.call("monitter_get_task", json!({"task_id":hidden}))["result"]["isError"],
            true
        );
        f.service()
            .mutate(None, |snapshot| {
                snapshot
                    .projects
                    .iter_mut()
                    .find(|p| p.id == "p")
                    .unwrap()
                    .build_management_enabled = true;
                let task = snapshot
                    .tasks
                    .iter_mut()
                    .find(|t| t.id == selected)
                    .unwrap();
                task.status = "running".into();
                for (id, owner, status) in [
                    ("approved", &selected, "planned"),
                    ("claimed", &selected, "running"),
                    ("foreign", &hidden, "planned"),
                ] {
                    snapshot.build_requests.push(model::BuildRequest {
                        id: id.into(),
                        project_id: "p".into(),
                        task_id: owner.clone(),
                        agent_id: task.agent_id.clone(),
                        host_id: task.host_id.clone(),
                        request_id: id.into(),
                        title: "Fixture".into(),
                        command: "true".into(),
                        cwd: "/tmp".into(),
                        target_key: "fixture".into(),
                        status: status.into(),
                        build_run_id: None,
                        created_at: 1,
                        updated_at: 1,
                    });
                }
                Ok(())
            })
            .unwrap();
        let detail = f.ok("monitter_get_task", json!({"task_id":selected}));
        assert_eq!(
            detail["buildRequests"],
            json!([{"id":"approved","status":"planned"}])
        );
        let handoff = |id: &str| json!({"task_id":selected,"build_request_id":id,"request_id":id});
        for id in ["foreign", "claimed"] {
            assert_eq!(
                f.call("monitter_mark_build_ready", handoff(id))["result"]["isError"],
                true
            );
        }
        let approved = handoff("approved");
        let handed = f.ok("monitter_mark_build_ready", approved.clone());
        assert_eq!(handed["status"], "ready");
        assert_eq!(
            f.ok("monitter_mark_build_ready", approved.clone())["idempotent_replay"],
            true
        );
        assert_eq!(
            f.service()
                .snapshot()
                .unwrap()
                .build_requests
                .iter()
                .find(|r| r.id == "approved")
                .unwrap()
                .status,
            "ready"
        );
        f.service()
            .mutate(None, |snapshot| {
                snapshot
                    .tasks
                    .iter_mut()
                    .find(|t| t.id == selected)
                    .unwrap()
                    .status = "completed".into();
                Ok(())
            })
            .unwrap();
        let args = json!({"task_id":selected,"archived":true,"request_id":"archive"});
        f.ok("monitter_archive_task", args.clone());
        let config = store.projection().unwrap();
        grant.project_scope = ProjectScope::SelectedTasks {
            project_id: "p".into(),
            task_ids: vec![hidden],
        };
        store
            .update_client(
                &config.settings.revision,
                f.client_id(),
                grant,
                model::now(),
            )
            .unwrap();
        assert_eq!(
            f.call("monitter_mark_build_ready", approved)["result"]["isError"],
            true
        );
        assert_eq!(
            f.call("monitter_archive_task", args)["result"]["isError"],
            true
        );
    }

    #[test]
    fn external_mcp_task_replays_and_enforces_grant_and_restart() {
        let f = Fixture::new(ExternalMcpPreset::TaskRunner);
        let task = f.create("create");
        let replay = f.ok("monitter_create_task", f.create_args("create"));
        assert_eq!(replay["idempotent_replay"], true);
        assert_eq!(replay["task"]["id"], task);
        let mut changed = f.create_args("create");
        changed["title"] = json!("Changed");
        assert_eq!(
            f.call("monitter_create_task", changed)["error"]["code"],
            -32602
        );
        let mut out_of_scope = f.create_args("other");
        out_of_scope["project_id"] = json!("other");
        assert_eq!(
            f.call("monitter_create_task", out_of_scope)["result"]["isError"],
            true
        );
        let mut disallowed = f.create_args("sandbox");
        disallowed["sandbox"] = json!("workspace-write");
        assert_eq!(
            f.call("monitter_create_task", disallowed)["result"]["isError"],
            true
        );
        *f.service().restart_mode.lock().unwrap() = Some(crate::server_restart::RestartMode::Wait);
        let mut with_prompt = f.create_args("restart");
        with_prompt["prompt"] = json!("This must never reach a harness");
        let partial = f.ok("monitter_create_task", with_prompt.clone());
        assert_eq!(partial["task"]["status"], "idle");
        assert_eq!(
            partial["launch_error"],
            "Server restart is pending; new agent turns are paused."
        );
        assert_eq!(
            f.ok("monitter_create_task", with_prompt)["task"]["id"],
            partial["task"]["id"]
        );
        *f.service().restart_mode.lock().unwrap() = None;

        let archived = f.ok(
            "monitter_archive_task",
            json!({"task_id":task,"archived":true,"request_id":"archive"}),
        );
        assert_eq!(archived["archived"], true);
        assert_eq!(
            f.call(
                "monitter_send_task_message",
                json!({"task_id":task,"text":"blocked","request_id":"archived"})
            )["result"]["isError"],
            true
        );
        f.ok(
            "monitter_archive_task",
            json!({"task_id":task,"archived":false,"request_id":"restore"}),
        );
        f.service()
            .mutate(None, |snapshot| {
                snapshot
                    .tasks
                    .iter_mut()
                    .find(|row| row.id == task)
                    .unwrap()
                    .status = "running".into();
                Ok(())
            })
            .unwrap();
        assert_eq!(
            f.call("monitter_create_task", f.create_args("quota"))["result"]["isError"],
            true
        );
        let result = f.ok(
            "monitter_cancel_task",
            json!({"task_id":task,"request_id":"cancel"}),
        );
        assert_eq!(result["status"], "interrupted");
        assert_eq!(
            f.ok(
                "monitter_cancel_task",
                json!({"task_id":task,"request_id":"cancel"})
            )["idempotent_replay"],
            true
        );
        let data = f.service().committed_data().unwrap();
        assert_eq!(
            data.snapshot
                .events
                .iter()
                .filter(|event| event.title == "Task cancelled via External MCP (fixture)")
                .count(),
            1
        );
    }

    #[test]
    fn external_mcp_revocation_blocks_accepted_turn_at_launch_claim() {
        let f = Fixture::new(ExternalMcpPreset::TaskRunner);
        let task = f.create("create");
        let source = ExternalTaskSource::persisted(f.client_id().into(), false);
        let (turn, status, _) = f
            .service()
            .accept_send_with_source(
                task.clone(),
                "blocked before launch".into(),
                vec![],
                None,
                None,
                None,
                None,
                Some(source),
            )
            .unwrap();
        assert_eq!(status, "accepted");
        let page = f.service().snapshot().unwrap();
        let msg = page.messages.iter().find(|row| row.task_id == task && row.role == "user").unwrap();
        assert_eq!(msg.external_mcp_sender_name.as_deref(), Some("fixture"));
        assert_eq!(msg.text, "blocked before launch");
        // Freeze delivery before its run claim, revoke, and then let it proceed.
        let selection = f.service().model_settings_save_lock.lock().unwrap();
        let worker = f.service().clone();
        let worker_task = task.clone();
        let handle =
            std::thread::spawn(move || worker.deliver_accepted(worker_task, turn.unwrap()));
        f.revoke();
        drop(selection);
        handle.join().unwrap();
        assert!(!f.service().runs.lock().unwrap().tasks.contains_key(&task));
        let data = f.service().committed_data().unwrap();
        assert!(data
            .snapshot
            .events
            .iter()
            .any(|event| event.task_id == task
                && event.title == "Accepted message could not start"
                && event.detail.contains("Client disabled")));
    }

    #[test]
    fn external_mcp_rechecks_quota_after_an_owner_starts_another_task() {
        let f = Fixture::new(ExternalMcpPreset::TaskRunner);
        let task = f.create("target");
        let owner_task = f.create("owner-task");
        let source = ExternalTaskSource::persisted(f.client_id().into(), false);
        let (turn, _, _) = f
            .service()
            .accept_send_with_source(
                task.clone(),
                "blocked at quota".into(),
                vec![],
                None,
                None,
                None,
                None,
                Some(source),
            )
            .unwrap();
        f.service()
            .mutate(None, |snapshot| {
                snapshot
                    .tasks
                    .iter_mut()
                    .find(|task| task.id == owner_task)
                    .unwrap()
                    .status = "running".into();
                Ok(())
            })
            .unwrap();
        f.service().deliver_accepted(task.clone(), turn.unwrap());
        assert!(!f.service().runs.lock().unwrap().tasks.contains_key(&task));
        assert!(f
            .service()
            .snapshot()
            .unwrap()
            .events
            .iter()
            .any(|event| event.task_id == task
                && event.title == "Accepted message could not start"
                && event.detail.contains("concurrency limit")));
    }

    #[test]
    fn mcp_turn_badge_outlives_pulse_and_stops_with_its_turn() {
        let f = Fixture::new(ExternalMcpPreset::TaskRunner);
        let s = f.service();
        let task = f.create("owner");
        let other = f.create("other");
        let start = || s.accept_send_with_source(task.clone(), "start".into(), vec![], None, None, None, None,
            Some(ExternalTaskSource::persisted(f.client_id().into(),false))).unwrap();
        let (_,status,_) = start(); assert_eq!(status,"accepted");
        std::thread::sleep(std::time::Duration::from_secs(7));
        let labels = s.mcp_pane_labels().unwrap();
        assert_eq!(labels[&task],"Agent: fixture — turn running"); assert!(!labels.contains_key(&other));
        s.cancel_single_task(&task).unwrap(); assert!(!s.mcp_pane_labels().unwrap().contains_key(&task));
        let _ = start(); s.finish(&task,"completed",None); assert!(!s.mcp_pane_labels().unwrap().contains_key(&task));
        s.accept_send_with_source(task.clone(),"human".into(),vec![],None,None,None,None,None).unwrap();
        assert!(!s.mcp_pane_labels().unwrap().contains_key(&task));
    }

    #[test]
    fn mcp_presence_reads_sends_and_parallel_watches_are_task_scoped() {
        let f = Fixture::new(ExternalMcpPreset::TaskRunner);
        let task = f.create("create");
        let other = f.create("other");
        let s = f.service();
        let revision = s.committed_data().unwrap().revision;
        assert!(s.mcp_presence.labels().is_empty());
        assert_eq!(f.call("monitter_get_task_messages", json!({"task_id":"unavailable"}))["result"]["isError"], true);
        assert!(s.mcp_presence.labels().is_empty());
        f.ok("monitter_get_task_messages", json!({"task_id":task}));
        assert_eq!(s.mcp_presence.labels()[&task], "Agent: fixture — recently read this chat");
        let first = s.mcp_watch(&other, "Peer");
        let second = s.mcp_watch(&other, "Peer");
        drop(first);
        assert_eq!(s.mcp_presence.labels()[&other], "Agent: Peer — watching");
        drop(second);
        assert!(!s.mcp_presence.labels().contains_key(&other));
        assert_eq!(s.committed_data().unwrap().revision, revision);
        s.mutate(None, |snap| { snap.tasks.iter_mut().find(|t| t.id == task).unwrap().status = "running".into(); Ok(()) }).unwrap();
        f.ok("monitter_send_task_message", json!({"task_id":task,"text":"queued","delivery_mode":"queue","request_id":"send"}));
        assert_eq!(s.mcp_presence.labels()[&task], "Agent: fixture — sent a message");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        while !s.mcp_presence.labels().is_empty() && std::time::Instant::now() < deadline { std::thread::sleep(std::time::Duration::from_millis(50)); }
        assert!(s.mcp_presence.labels().is_empty());
    }

    #[test]
    fn external_mcp_queued_grant_survives_reopen_and_revoked_work_cannot_launch() {
        let mut f = Fixture::new(ExternalMcpPreset::TaskRunner);
        let task = f.create("create");
        f.service()
            .mutate(None, |snapshot| {
                snapshot
                    .tasks
                    .iter_mut()
                    .find(|row| row.id == task)
                    .unwrap()
                    .status = "running".into();
                Ok(())
            })
            .unwrap();
        let args = json!({"task_id":task,"text":"blocked after reopening","request_id":"queue","delivery_mode":"queue"});
        assert_eq!(
            f.ok("monitter_send_task_message", args.clone())["status"],
            "queued"
        );
        assert_eq!(
            f.ok("monitter_send_task_message", args)["idempotent_replay"],
            true
        );
        f.revoke();
        let client_id = f.client_id().to_owned();
        f.reopen();
        let reopened = f.service();
        assert_eq!(
            reopened.snapshot().unwrap().queued_messages[0]
                .external_mcp_client_id
                .as_deref(),
            Some(client_id.as_str())
        );
        assert_eq!(reopened.snapshot().unwrap().queued_messages[0].external_mcp_sender_name.as_deref(), Some("fixture"));
        reopened.dispatch_queued(&task);
        let snapshot = reopened.snapshot().unwrap();
        assert_eq!(snapshot.queued_messages[0].status, "error");
        assert!(snapshot.queued_messages[0]
            .error
            .as_deref()
            .unwrap()
            .contains("Client disabled"));
        assert!(!snapshot
            .messages
            .iter()
            .any(|row| row.role == "user" && row.task_id == task));
    }

    #[test]
    fn external_mcp_scheduled_coordinator_cannot_launder_a_revoked_grant() {
        let mut f = Fixture::new(ExternalMcpPreset::Orchestrator);
        f.ok("monitter_orchestrator_configure", json!({"project_id":"p","agent_id":f.agent_id,"mandate":"Fixture mandate","max_cycles":2,"request_id":"configure"}));
        let start = json!({"project_id":"p","action":"start","request_id":"start"});
        assert_eq!(
            f.ok("monitter_orchestrator_control", start.clone())["orchestrator"]["pending"],
            true
        );
        assert_eq!(
            f.ok("monitter_orchestrator_control", start)["idempotent_replay"],
            true
        );
        f.revoke();
        f.reopen();
        let reopened = f.service();
        reopened.project_orchestrator_tick();
        let row = reopened.project_orchestrator_get("p").unwrap().unwrap();
        assert!(!row.enabled);
        assert_eq!(row.cycles_used, 0);
        assert!(row.last_error.unwrap().contains("Client disabled"));
        assert!(row.task_id.is_none());
        assert!(reopened.snapshot().unwrap().tasks.is_empty());
    }

    #[test]
    fn external_mcp_run_now_completes_an_attributed_fixture_cycle() {
        use crate::external_mcp_interactions::{ANSWER, RESOLVE, owner_grant};
        use std::sync::atomic::AtomicBool;
        let f = Fixture::new(ExternalMcpPreset::Orchestrator);
        let store = &f.service().external_mcp_store;
        let current = store.projection().unwrap();
        let mut client_grant = current.clients[0].grant.clone();
        client_grant.can_answer_questions = true;
        client_grant.can_resolve_approvals = true;
        let config = store
            .update_client(
                &current.settings.revision,
                f.client_id(),
                client_grant,
                model::now(),
            )
            .unwrap();
        let revision = config.settings.revision;
        let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../scripts/fixtures/codex-app-server/mock.mjs");
        assert!(fixture.is_file());
        f.service()
            .mutate(None, |snapshot| {
                let agent = snapshot.agents.iter().find(|a| a.id == f.agent_id).unwrap();
                let host = snapshot
                    .hosts
                    .iter_mut()
                    .find(|host| host.id == agent.host_id)
                    .unwrap();
                host.codex_path = fixture.to_string_lossy().into_owned();
                Ok(())
            })
            .unwrap();
        let config = json!({"project_id":"p","agent_id":f.agent_id,"mandate":"Fixture mandate","max_cycles":1,"request_id":"configure"});
        let mut bad_cap = config.clone();
        bad_cap["max_cycles"] = json!(51);
        bad_cap["request_id"] = json!("bad-cap");
        assert_eq!(
            f.call("monitter_orchestrator_configure", bad_cap)["result"]["isError"],
            true
        );
        f.ok("monitter_orchestrator_configure", config);
        let now = json!({"project_id":"p","action":"run_now","request_id":"run"});
        let cycle = f.ok("monitter_orchestrator_control", now.clone());
        let task = cycle["orchestrator"]["taskId"].as_str().unwrap();
        assert_eq!(cycle["orchestrator"]["cyclesUsed"], 1);
        assert_eq!(
            f.ok("monitter_orchestrator_control", now)["idempotent_replay"],
            true
        );
        let wait = |operation_id| {
            let request = json!({"jsonrpc":"2.0","id":operation_id,"method":"tools/call","params":{
                "name":"monitter_wait_for_task","arguments":{"task_id":task,"timeout_seconds":5}
            }});
            let reply = crate::external_mcp::handle_authenticated_with_wait(
                f.service(),
                &f.grant.token,
                "loopback_http",
                "2025-06-18",
                request,
                true,
                Some(Arc::new(AtomicBool::new(false))),
                Some(Arc::new(AtomicBool::new(true))),
            )
            .unwrap()
            .unwrap();
            assert_eq!(reply["result"]["isError"], false, "{reply}");
            reply["result"]["structuredContent"].clone()
        };

        for (step, expected) in ["needs_approval", "needs_approval", "needs_input"]
            .into_iter()
            .enumerate()
        {
            let pending = wait(step);
            assert_eq!(pending["outcome"], expected, "{pending}");
            let (tool, interaction_id, decision) = if expected == "needs_input" {
                (
                    ANSWER,
                    pending["inputs"][0]["id"].as_str().unwrap(),
                    json!({"answers":{"confirm":{"answers":["yes"]}}}),
                )
            } else {
                (
                    RESOLVE,
                    pending["approvals"][0]["id"].as_str().unwrap(),
                    json!("approve_once"),
                )
            };
            owner_grant(
                f.service(),
                json!({
                    "clientId":f.client_id(), "taskId":task, "interactionId":interaction_id,
                    "expectedRevision":revision, "resolution":decision
                }),
            )
            .unwrap();
            let request_id = format!("fixture-resolution-{step}");
            let arguments = if tool == ANSWER {
                json!({"task_id":task,"question_id":interaction_id,"response":decision,"request_id":request_id})
            } else {
                json!({"task_id":task,"approval_id":interaction_id,"decision":decision,"request_id":request_id})
            };
            assert_eq!(f.ok(tool, arguments)["resolved"], true);
        }

        let completed = wait(3);
        assert_eq!(completed["outcome"], "completed", "{completed}");
        assert!(
            completed["latestAssistantMessage"]["text"]
                .as_str()
                .is_some_and(|text| text.contains("fixture response")),
            "{completed}"
        );
        let snapshot = f.service().snapshot().unwrap();
        assert!(snapshot.events.iter().any(|e| e.task_id == task
            && e.title == "Orchestrator cycle accepted via External MCP (fixture)"));
        let resolutions = snapshot
            .events
            .iter()
            .filter(|e| e.task_id == task && e.kind == "externalMcpInteractionResolved")
            .count();
        assert_eq!(resolutions, 3);
    }
}
