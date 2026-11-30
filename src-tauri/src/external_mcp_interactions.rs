//! External interaction resolution uses the native request and its live response
//! channel. External client flags permit receiving a delegation from the owner;
//! they do not turn untrusted prompt text into authority.
use crate::external_mcp_ops::visible_task;
use crate::external_mcp_store::ExternalMcpClient;
use crate::model::{ApprovalRequest, InteractionInput, RunEvent, Snapshot, id, now};
use crate::{ApprovalDecision, Service};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

pub(crate) const ANSWER: &str = "monitter_answer_question";
pub(crate) const RESOLVE: &str = "monitter_resolve_approval";
pub(crate) const OWNER_REVIEW_COMMAND: &str = "external_mcp_review_interactions";
pub(crate) const OWNER_COMMAND: &str = "external_mcp_set_interaction_grant";
const GRANT_LIFETIME_MS: i64 = 5 * 60 * 1000;
const MAX_GRANTS: usize = 128;
const UNAVAILABLE: &str = "Interaction not found or not permitted.";

#[derive(Default)]
pub(crate) struct InteractionGrants(Mutex<HashMap<(String, String), ExactGrant>>);

struct ExactGrant {
    revision: String,
    task_id: String,
    project_id: String,
    runtime_id: String,
    grant_id: String,
    resolution: Resolution,
    expires_at: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QuestionResponse {
    answers: BTreeMap<String, Answers>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answers {
    answers: Vec<String>,
}

#[derive(Clone, PartialEq, Eq)]
enum Resolution {
    Answer(Value),
    Approval(ApprovalDecision),
}

impl Resolution {
    fn parse(tool: &str, value: &Value) -> Result<Self, String> {
        match tool {
            ANSWER => {
                if value.to_string().len() > 64 * 1024 {
                    return Err("Input response is too large.".into());
                }
                let typed: QuestionResponse = serde_json::from_value(value.clone())
                    .map_err(|_| "Expected only question IDs and arrays of answers.")?;
                let answers: BTreeMap<_, _> = typed
                    .answers
                    .into_iter()
                    .map(|(id, row)| (id, json!({"answers": row.answers})))
                    .collect();
                Ok(Self::Answer(json!({"answers": answers})))
            }
            RESOLVE => {
                let decision = value.as_str().ok_or("A decision is required.")?;
                ApprovalDecision::from_stored(decision).map(Self::Approval)
            }
            _ => Err("Unsupported interaction operation.".into()),
        }
    }

    fn tool(&self) -> &'static str {
        match self {
            Self::Answer(_) => ANSWER,
            Self::Approval(_) => RESOLVE,
        }
    }

    fn allowed(&self, client: &ExternalMcpClient) -> bool {
        match self {
            Self::Answer(_) => client.can_answer_questions,
            Self::Approval(decision) => {
                client.can_resolve_approvals
                    && (*decision != ApprovalDecision::ApproveAlways
                        || client.allow_permanent_rules)
            }
        }
    }

    fn validate_request(&self, request: &ApprovalRequest) -> Result<(), String> {
        match self {
            Self::Answer(value) => {
                let input = visible_questions(request).ok_or(UNAVAILABLE)?;
                crate::app_server_service::validate_response(input, value)
            }
            Self::Approval(decision) if request.input.is_none() => {
                if (*decision == ApprovalDecision::ApproveAlways && !request.rememberable)
                    || (*decision == ApprovalDecision::ApproveSession
                        && request.session_scope.is_none())
                {
                    return Err("This interaction does not support the requested scope.".into());
                }
                Ok(())
            }
            _ => Err(UNAVAILABLE.into()),
        }
    }

    fn event_title(&self) -> &'static str {
        match self {
            Self::Answer(_) => "Question answered",
            Self::Approval(ApprovalDecision::ApproveOnce) => "Approved once",
            Self::Approval(ApprovalDecision::ApproveSession) => "Approved for this session",
            Self::Approval(ApprovalDecision::ApproveAlways) => {
                "Approved exact action and saved rule"
            }
            Self::Approval(ApprovalDecision::Deny) => "Approval denied",
        }
    }
}

fn visible_questions(request: &ApprovalRequest) -> Option<&InteractionInput> {
    request.input.as_ref().filter(|input| {
        input.kind == "questions"
            && input.schema.is_none()
            && input.url.is_none()
            && !input.questions.is_empty()
            && input.questions.iter().all(|q| !q.is_secret)
    })
}

/// One projection for discovery, resource reads and waits. Approval summaries
/// may be raw commands or provider tool input, so only a fixed summary leaves
/// the owner surface. Secret/opaque input exposes no prompt or request identity.
pub(crate) fn project_interaction(request: &ApprovalRequest) -> Value {
    if request.input.is_none() {
        return json!({
            "kind":"approval", "id":request.id, "taskId":request.task_id,
            "summary":"Harness tool approval", "createdAt":request.created_at,
            "requiresOwner":true, "requiresExactOwnerGrant":true,
        });
    }
    if let Some(input) = visible_questions(request) {
        return json!({
            "kind":"questions", "id":request.id, "taskId":request.task_id,
            "createdAt":request.created_at, "requiresOwner":true,
            "requiresExactOwnerGrant":true, "questions":input.questions,
        });
    }
    json!({"kind":"input", "taskId":request.task_id, "requiresOwner":true})
}

fn arg_id<'a>(args: &'a Value, field: &str) -> Result<&'a str, String> {
    args.get(field)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control))
        .ok_or_else(|| format!("Missing or invalid {field}."))
}

fn task_project<'a>(
    snapshot: &'a Snapshot,
    client: &ExternalMcpClient,
    task_id: &str,
) -> Result<&'a str, String> {
    snapshot
        .tasks
        .iter()
        .find(|task| task.id == task_id && visible_task(snapshot, client, task))
        .and_then(|task| task.project_id.as_deref())
        .ok_or_else(|| UNAVAILABLE.into())
}

fn live_request<'a>(
    service: &Service,
    snapshot: &'a Snapshot,
    task_id: &str,
    interaction_id: &str,
) -> Result<(&'a ApprovalRequest, String), String> {
    let request = snapshot
        .approval_requests
        .iter()
        .find(|r| r.id == interaction_id && r.task_id == task_id && r.status == "pending")
        .ok_or(UNAVAILABLE)?;
    if !snapshot
        .tasks
        .iter()
        .any(|t| t.id == task_id && t.provider == request.provider && t.status == "running")
    {
        return Err(UNAVAILABLE.into());
    }
    service
        .validate_app_server_approval(request, snapshot)
        .map_err(|_| UNAVAILABLE.to_owned())?;
    // The normal owner path also supports legacy approvals without a live
    // ownership registration. Those cannot become external capabilities.
    let runs = service.runs.lock().map_err(|_| UNAVAILABLE)?;
    let owners = service
        .app_server_approvals
        .lock()
        .map_err(|_| UNAVAILABLE)?;
    let owner = owners
        .get(interaction_id)
        .and_then(std::sync::Weak::upgrade)
        .filter(|owner| owner.is_active() && !owner.is_cancelled())
        .filter(|owner| {
            runs.tasks
                .get(task_id)
                .is_some_and(|current| Arc::ptr_eq(owner, current))
        })
        .ok_or(UNAVAILABLE)?;
    Ok((request, owner.current_run_id()?))
}

pub(crate) fn request_id_digest(request_id: &str) -> String {
    format!("{:x}", Sha256::digest(request_id.as_bytes()))
}

pub(crate) fn is_resolution(tool: &str) -> bool {
    matches!(tool, ANSWER | RESOLVE)
}

enum Submitted<'a> {
    Value(Resolution),
    OwnerGrant(&'a str),
}

fn parse_call<'a>(
    tool: &str,
    args: &'a Value,
) -> Result<(&'a str, &'a str, Submitted<'a>), String> {
    let (id_key, value_key) = if tool == ANSWER {
        ("question_id", "response")
    } else {
        ("approval_id", "decision")
    };
    let allowed = ["task_id", id_key, value_key, "request_id", "grant_id"];
    if args
        .as_object()
        .is_none_or(|obj| obj.keys().any(|key| !allowed.contains(&key.as_str())))
    {
        return Err("Unsupported interaction arguments.".into());
    }
    arg_id(args, "request_id")?;
    let submitted = match (args.get(value_key), args.get("grant_id")) {
        (Some(value), None) => Submitted::Value(Resolution::parse(tool, value)?),
        (None, Some(_)) => Submitted::OwnerGrant(arg_id(args, "grant_id")?),
        _ => return Err("Supply either the resolution or its owner grant ID.".into()),
    };
    Ok((arg_id(args, "task_id")?, arg_id(args, id_key)?, submitted))
}

/// Replaying a receipt cannot deliver the staged answer or bypass today's scope.
pub(crate) fn authorize_replay(
    service: &Service,
    client: &ExternalMcpClient,
    tool: &str,
    args: &Value,
) -> Result<(), String> {
    let (task_id, _, submitted) = parse_call(tool, args)?;
    let allowed = match submitted {
        Submitted::Value(resolution) => resolution.allowed(client),
        Submitted::OwnerGrant(_) if tool == ANSWER => client.can_answer_questions,
        Submitted::OwnerGrant(_) => client.can_resolve_approvals,
    };
    if !allowed {
        return Err(UNAVAILABLE.into());
    }
    task_project(&service.committed_data()?.snapshot, client, task_id)?;
    Ok(())
}

/// Only the native negative decision is safe without knowing what an
/// affirmative response would authorize. The caller must verify a live channel.
fn standing_decline(client: &ExternalMcpClient, request: &ApprovalRequest) -> bool {
    client.can_resolve_approvals
        && request.input.is_none()
        && (client.can_decline_approvals
            || (client.can_decline_file_changes
                && request.provider == "codex"
                && request.session_scope.as_deref() == Some("file_changes")
                && request.tool == "File change"))
}

pub(crate) fn project_for_client(
    service: &Service,
    client: &ExternalMcpClient,
    request: &ApprovalRequest,
) -> Value {
    let mut row = project_interaction(request);
    if row["id"].is_null() {
        return row;
    }
    // The grant ID is only useful with this client's current authentication,
    // task and exact interaction. Its answer and decision stay on the server.
    let _ = service.external_mcp_store.with_active_client_revision(
        &client.id,
        now(),
        |current, revision| {
            if !current.matches_token_hash(&client.token_hash) {
                return Err(UNAVAILABLE.into());
            }
            let mut grants = service
                .external_mcp_interaction_grants
                .0
                .lock()
                .map_err(|_| "Interaction grant registry unavailable.")?;
            grants.retain(|_, grant| grant.revision == revision && grant.expires_at > now());
            let grant = grants
                .get(&(client.id.clone(), request.id.clone()))
                .filter(|grant| grant.task_id == request.task_id);
            if grant.is_none() && !standing_decline(current, request) {
                return Ok(());
            }
            let data = service.committed_data()?;
            let project_id = task_project(&data.snapshot, current, &request.task_id)?;
            let (live, runtime_id) =
                live_request(service, &data.snapshot, &request.task_id, &request.id)?;
            if let Some(grant) = grant {
                if grant.resolution.allowed(current)
                    && grant.project_id == project_id
                    && grant.runtime_id == runtime_id
                {
                    row["grantId"] = json!(grant.grant_id);
                    row["grantExpiresAt"] = json!(grant.expires_at);
                    row["requiresOwner"] = json!(false);
                }
            } else if standing_decline(current, live) {
                row["standingDecisions"] = json!(["deny"]);
                row["requiresOwner"] = json!(false);
            }
            Ok(())
        },
    );
    row
}

pub(crate) fn owner_review(service: &Service, args: Value) -> Result<Value, String> {
    let client_id = arg_id(&args, "clientId")?;
    service.external_mcp_store.with_active_client_revision(client_id, now(), |client, revision| {
        let data = service.committed_data()?;
        let grants = service.external_mcp_interaction_grants.0.lock()
            .map_err(|_| "Interaction grant registry unavailable.")?;
        let interactions: Vec<_> = data.snapshot.approval_requests.iter()
            .filter(|request| request.status == "pending")
            .filter_map(|request| {
                task_project(&data.snapshot, client, &request.task_id).ok()?;
                live_request(service, &data.snapshot, &request.task_id, &request.id).ok()?;
                let task = data.snapshot.tasks.iter().find(|task| task.id == request.task_id)?;
                let decisions: Vec<_> = [
                    ApprovalDecision::ApproveOnce,
                    ApprovalDecision::ApproveSession,
                    ApprovalDecision::ApproveAlways,
                    ApprovalDecision::Deny,
                ].into_iter().filter(|decision| {
                    let resolution = Resolution::Approval(*decision);
                    resolution.allowed(client) && resolution.validate_request(request).is_ok()
                }).map(ApprovalDecision::stored).collect();
                let questions = if client.can_answer_questions {
                    visible_questions(request).map(|input| &input.questions)
                } else {
                    None
                };
                if decisions.is_empty() && questions.is_none() {
                    return None;
                }
                // Keep review bounded. Large interactions remain on the owner chat surface.
                if request.detail.len() > 32 * 1024 || request.summary.len() > 4096 {
                    return None;
                }
                let expires_at = grants.get(&(client.id.clone(), request.id.clone()))
                    .filter(|grant| grant.revision == revision && grant.expires_at > now())
                    .map(|grant| grant.expires_at);
                Some(json!({
                    "id":request.id, "taskId":request.task_id, "taskTitle":task.title,
                    "summary":request.summary, "detail":request.detail,
                    "questions":questions, "decisions":decisions, "grantExpiresAt":expires_at
                }))
            }).take(20).collect();
        Ok(json!({"clientId":client.id,"clientName":client.name,"revision":revision,"interactions":interactions}))
    })
}

pub(crate) fn owner_grant(service: &Service, args: Value) -> Result<Value, String> {
    let client_id = arg_id(&args, "clientId")?;
    let task_id = arg_id(&args, "taskId")?;
    let interaction_id = arg_id(&args, "interactionId")?;
    let expected_revision = arg_id(&args, "expectedRevision")?;
    let resolution = args.get("resolution").ok_or("resolution is required.")?;
    service
        .external_mcp_store
        .with_active_client_revision(client_id, now(), |client, revision| {
            if revision != expected_revision {
                return Err("External MCP grants changed. Refresh before proceeding.".into());
            }
            let mut grants = service
                .external_mcp_interaction_grants
                .0
                .lock()
                .map_err(|_| "Interaction grant registry unavailable.")?;
            let key = (client_id.to_owned(), interaction_id.to_owned());
            if resolution.is_null() {
                if grants
                    .get(&key)
                    .is_some_and(|grant| grant.task_id == task_id)
                {
                    grants.remove(&key);
                }
                return Ok(json!({"granted":false}));
            }
            let tool = if resolution.is_string() {
                RESOLVE
            } else {
                ANSWER
            };
            let resolution = Resolution::parse(tool, resolution)?;
            let data = service.committed_data()?;
            let project_id = task_project(&data.snapshot, client, task_id)?;
            if !resolution.allowed(client) {
                return Err(UNAVAILABLE.into());
            }
            let (request, runtime_id) =
                live_request(service, &data.snapshot, task_id, interaction_id)?;
            resolution.validate_request(request)?;
            let timestamp = now();
            grants.retain(|_, grant| grant.expires_at > timestamp && grant.revision == revision);
            if grants.len() >= MAX_GRANTS && !grants.contains_key(&key) {
                return Err("Too many pending interaction grants.".into());
            }
            let expires_at = timestamp
                .saturating_add(GRANT_LIFETIME_MS)
                .min(client.expires_at.unwrap_or(i64::MAX));
            if expires_at <= timestamp {
                return Err(UNAVAILABLE.into());
            }
            grants.insert(
                key,
                ExactGrant {
                    revision: revision.into(),
                    task_id: task_id.into(),
                    project_id: project_id.into(),
                    runtime_id,
                    grant_id: id(),
                    resolution,
                    expires_at,
                },
            );
            Ok(json!({"granted":true,"expiresAt":expires_at}))
        })
}

/// Called while the authenticated client's grant is fenced against owner edits.
pub(crate) fn resolve(
    service: &Service,
    client: &ExternalMcpClient,
    revision: &str,
    tool: &str,
    args: &Value,
) -> Result<Value, String> {
    let (task_id, interaction_id, submitted) = parse_call(tool, args)?;
    let mut grants = service
        .external_mcp_interaction_grants
        .0
        .lock()
        .map_err(|_| "Interaction grant registry unavailable.")?;
    grants.retain(|_, grant| grant.revision == revision && grant.expires_at > now());
    let key = (client.id.clone(), interaction_id.to_owned());
    let current_grant = grants.get(&key).filter(|grant| grant.task_id == task_id);
    let (resolution, grant) = match submitted {
        Submitted::Value(resolution) => {
            let exact = current_grant.filter(|grant| grant.resolution == resolution);
            (resolution, exact)
        }
        Submitted::OwnerGrant(grant_id) => {
            let exact = current_grant
                .filter(|grant| grant.grant_id == grant_id && grant.resolution.tool() == tool)
                .ok_or("The selected owner grant expired or changed.")?;
            (exact.resolution.clone(), Some(exact))
        }
    };
    if !resolution.allowed(client) {
        return Err(UNAVAILABLE.into());
    }
    let title = resolution.event_title();
    let client_name: String = client
        .name
        .chars()
        .filter(|c| !c.is_control())
        .take(80)
        .collect();
    let request_id = request_id_digest(arg_id(args, "request_id")?);
    let authorize = |snapshot: &mut Snapshot, request: &ApprovalRequest| {
        let project_id = task_project(snapshot, client, task_id)?;
        let (_, runtime_id) = live_request(service, snapshot, task_id, interaction_id)?;
        if let Some(grant) = grant {
            if project_id != grant.project_id
                || runtime_id != grant.runtime_id
                || grant.expires_at <= now()
            {
                return Err(UNAVAILABLE.into());
            }
        } else if current_grant.is_some()
            || resolution != Resolution::Approval(ApprovalDecision::Deny)
            || !standing_decline(client, request)
        {
            return Err("An exact, unexpired owner grant is required for this interaction.".into());
        }
        resolution.validate_request(request)?;
        snapshot.events.push(Arc::new(RunEvent {
            id: id(),
            task_id: task_id.to_owned(),
            kind: "externalMcpInteractionResolved".into(),
            title: format!("{title} via External MCP ({client_name})"),
            detail: json!({
                "interactionId":interaction_id, "clientId":client.id,
                "clientName":client_name, "projectId":project_id, "tool":tool,
                "requestIdDigest":request_id
            })
            .to_string()
            .into(),
            created_at: now(),
        }));
        Ok(())
    };
    match &resolution {
        Resolution::Answer(value) => {
            service.resolve_input_request_with(interaction_id, value.clone(), authorize)?;
        }
        Resolution::Approval(decision) => {
            service.resolve_approval_request_with(interaction_id, *decision, authorize)?;
        }
    }
    grants.remove(&key);
    Ok(json!({
        "interactionId":interaction_id, "taskId":task_id, "resolved":true,
        "idempotent_replay":false
    }))
}

/// Add safe correlation and disposition to the transport audit. Only IDs from
/// successful authorized receipts may be treated as scope metadata.
pub(crate) fn audit_resolution(
    service: &Service,
    request: &Value,
    response: Option<&Value>,
    audit: &mut crate::external_mcp_store::ExternalMcpAuditEntry,
) {
    if let Some(args) = request.pointer("/params/arguments") {
        audit.request_id = arg_id(args, "request_id").ok().map(request_id_digest);
    }
    audit.outcome = "rejected".into();
    let Some(response) = response else { return };
    let legacy = response
        .pointer("/result/content/0/text")
        .and_then(Value::as_str)
        .and_then(|text| serde_json::from_str::<Value>(text).ok());
    let Some(receipt) = response
        .pointer("/result/structuredContent")
        .or(legacy.as_ref())
    else {
        return;
    };
    if receipt["resolved"] != true {
        return;
    }
    audit.outcome = if receipt["idempotent_replay"] == true {
        "replayed"
    } else {
        "resolved"
    }
    .into();
    if let Some(task_id) = receipt["taskId"].as_str() {
        audit.task_id = Some(task_id.to_owned());
        audit.project_id = service.committed_data().ok().and_then(|data| {
            data.snapshot
                .tasks
                .iter()
                .find(|task| task.id == task_id)?
                .project_id
                .clone()
        });
    }
}

/// Display provenance to the originating task-scoped ask_user caller, too.
pub(crate) fn answer_source(
    snapshot: &Snapshot,
    task_id: &str,
    interaction_id: &str,
) -> Option<Value> {
    snapshot
        .events
        .iter()
        .rev()
        .filter(|event| event.kind == "externalMcpInteractionResolved" && event.task_id == task_id)
        .filter_map(|event| serde_json::from_str::<Value>(&event.detail).ok())
        .find(|detail| detail["interactionId"] == interaction_id && detail["tool"] == ANSWER)
        .map(|detail| json!({"kind":"externalMcp","clientName":detail["clientName"]}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::external_mcp::handle_authenticated;
    use crate::external_mcp_store::{ExternalMcpClientInput, ExternalMcpPreset, ProjectScope};
    use crate::model::CreateTaskInput;
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    struct Fixture {
        service: Arc<Service>,
        root: PathBuf,
        task_id: String,
        control: Arc<crate::runner::RunControl>,
        client_id: String,
        token: String,
    }

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("external-mcp-interaction-{}", id()));
            let service = Service::open(None, root.clone()).unwrap();
            let agent_id = service
                .mutate(None, |snapshot| {
                    snapshot.projects.push(
                        serde_json::from_value(json!({"id":"p","name":"Fixture","description":""}))
                            .unwrap(),
                    );
                    let agent = &mut snapshot.agents[0];
                    agent.collaboration_enabled = true;
                    Ok(agent.id.clone())
                })
                .unwrap();
            let task = service
                .create_task(CreateTaskInput {
                    agent_id,
                    title: "Disposable interaction fixture".into(),
                    native_session_id: None,
                    parent_task_id: None,
                    channel_id: None,
                    project_id: Some("p".into()),
                    cwd: None,
                    model_settings: None,
                    sandbox: None,
                })
                .unwrap();
            service
                .mutate(None, |snapshot| {
                    let task = snapshot.tasks.iter_mut().find(|t| t.id == task.id).unwrap();
                    task.status = "running".into();
                    task.provider = "codex".into();
                    Ok(())
                })
                .unwrap();
            let control = service.reserve_run(&task.id).unwrap();
            let store = &service.external_mcp_store;
            let mut settings = store.projection().unwrap().settings;
            settings.enabled = true;
            let config = store
                .save_settings(&settings.revision.clone(), settings)
                .unwrap();
            let created = store
                .create_client(
                    &config.settings.revision,
                    ExternalMcpClientInput {
                        name: "simulated operator".into(),
                        public_key: None,
                        enabled: true,
                        project_scope: ProjectScope::AllowList {
                            project_ids: vec!["p".into()],
                        },
                        preset: ExternalMcpPreset::TaskRunner,
                        can_answer_questions: true,
                        can_resolve_approvals: true,
                        can_decline_file_changes: false,
                        can_decline_approvals: false,
                        allow_permanent_rules: false,
                        allowed_agent_ids: None,
                        allowed_sandboxes: None,
                        max_concurrent_tasks: Some(1),
                        expires_at: None,
                    },
                    now(),
                )
                .unwrap();
            let client_id = store
                .authenticate(&created.token, now())
                .unwrap()
                .unwrap()
                .id;
            Self {
                service,
                root,
                task_id: task.id,
                control,
                client_id,
                token: created.token,
            }
        }

        fn rpc(&self, name: &str, args: Value) -> Value {
            handle_authenticated(&self.service, &self.token, "2025-06-18",
                json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":name,"arguments":args}}),
            ).unwrap().unwrap()
        }

        fn rpc_over_loopback(&self, name: &str, args: Value) -> Value {
            use std::io::{Read, Write};
            use std::net::TcpStream;
            let listener =
                crate::external_mcp_loopback::LoopbackServer::start(&self.service, 0).unwrap();
            let body = json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":name,"arguments":args}}).to_string();
            let mut stream = TcpStream::connect(("127.0.0.1", listener.port)).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            write!(stream, "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nMCP-Protocol-Version: 2025-06-18\r\nAuthorization: Bearer {}\r\n\r\n{}",
                listener.port, body.len(), self.token, body).unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).unwrap();
            assert!(response.starts_with("HTTP/1.1 200"));
            serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
        }

        fn grant(&self, interaction_id: &str, resolution: Value) -> Result<Value, String> {
            let revision = self
                .service
                .external_mcp_store
                .projection()?
                .settings
                .revision;
            owner_grant(
                &self.service,
                json!({
                    "clientId":self.client_id, "taskId":self.task_id, "interactionId":interaction_id,
                    "expectedRevision":revision, "resolution":resolution,
                }),
            )
        }

        fn ask(&self, args: Value) -> Value {
            self.service
                .ask_user_with_wait(&self.task_id, args, Duration::ZERO)
                .unwrap()
        }

        fn wait(&self) -> Value {
            crate::external_mcp_ops::wait_for_task(
                &self.service,
                &self.client_id,
                "fixture-wait",
                &json!({"task_id":self.task_id}),
                Arc::new(AtomicBool::new(false)),
                Arc::new(AtomicBool::new(true)),
            )
            .unwrap()
        }

        fn remove(self) {
            let Self { service, root, .. } = self;
            drop(service);
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    fn question(secret: bool) -> Value {
        json!({"request_id":"fixture-question", "questions":[{
            "id":"choice","question":"Fixture question text",
            "isSecret":secret,"options":[{"label":"First"}]
        }]})
    }

    #[test]
    fn delegated_question_round_trips_to_the_live_caller_and_replays_once() {
        let fixture = Fixture::new();
        let question = question(false);
        let pending = fixture.ask(question.clone());
        let interaction = pending["approvalRequestId"].as_str().unwrap();
        let response = json!({"answers":{"choice":{"answers":["First"]}}});
        let mut call = json!({
            "question_id":interaction,"request_id":"fixture-response","task_id":fixture.task_id,
            "response":response
        });
        let wait = fixture.wait();
        assert_eq!(wait["outcome"], "needs_input");
        assert_eq!(wait["inputs"][0]["id"], interaction);
        assert_eq!(wait["inputs"][0]["questions"][0]["id"], "choice");
        assert!(fixture.rpc(ANSWER, call.clone())["result"]["isError"] == true);
        assert_eq!(fixture.ask(question.clone())["status"], "pending");

        fixture.grant(interaction, response.clone()).unwrap();
        call["request_id"] = json!("new-fixture-response");
        let result = fixture.rpc_over_loopback(ANSWER, call.clone());
        assert_eq!(
            result["result"]["structuredContent"]["resolved"], true,
            "{result}"
        );
        assert_eq!(
            result["result"]["structuredContent"]["idempotent_replay"],
            false
        );
        let result = fixture.rpc(ANSWER, call.clone());
        assert_eq!(
            result["result"]["structuredContent"]["idempotent_replay"],
            true
        );
        call["response"]["answers"]["choice"]["answers"] = json!(["Changed"]);
        assert_eq!(fixture.rpc(ANSWER, call)["error"]["code"], -32602);

        let answered = fixture.ask(question);
        assert_eq!(answered["response"], response);
        assert_eq!(
            answered["responseSource"]["clientName"],
            "simulated operator"
        );
        let snapshot = fixture.service.snapshot().unwrap();
        let events: Vec<_> = snapshot
            .events
            .iter()
            .filter(|e| e.kind == "externalMcpInteractionResolved")
            .collect();
        assert_eq!(events.len(), 1);
        assert!(
            events[0]
                .title
                .contains("External MCP (simulated operator)")
        );
        assert!(!events[0].detail.contains("First"));
        let audit = fixture.service.external_mcp_audit.read_recent(10).unwrap();
        assert_eq!(audit[0].outcome, "resolved");
        assert_eq!(audit[0].task_id.as_deref(), Some(fixture.task_id.as_str()));
        assert_eq!(audit[0].project_id.as_deref(), Some("p"));
        assert_eq!(
            audit[0].request_id.as_deref(),
            Some(request_id_digest("new-fixture-response").as_str())
        );
        assert!(!serde_json::to_string(&audit).unwrap().contains("First"));
        let journal =
            std::fs::read_to_string(fixture.root.join("external-mcp-clients.json")).unwrap();
        assert!(!journal.contains("First"));
        assert!(!journal.contains("new-fixture-response"));
        drop(snapshot);
        fixture.remove();
    }

    #[test]
    fn secret_input_is_redacted_and_owner_grants_expire_or_can_be_revoked() {
        let fixture = Fixture::new();
        let secret = fixture.ask(question(true));
        let secret_id = secret["approvalRequestId"].as_str().unwrap();
        let response = json!({"answers":{"choice":{"answers":["First"]}}});
        for projection in [
            fixture.rpc("monitter_list_pending_interactions", json!({})),
            fixture.rpc("monitter_get_task", json!({"task_id":fixture.task_id})),
            fixture.rpc("monitter_get_project_overview", json!({"project_id":"p"})),
            fixture.wait(),
        ] {
            let contents = projection.to_string();
            assert!(!contents.contains(secret_id));
            assert!(!contents.contains("Fixture question text"));
        }
        assert!(fixture.grant(secret_id, response.clone()).is_err());
        // Expire the simulated secret request through the native lifecycle.
        fixture.service.expire_approval_request(secret_id).unwrap();
        let mut next = question(false);
        next["request_id"] = json!("non-secret-fixture");
        let pending = fixture.ask(next.clone());
        let interaction = pending["approvalRequestId"].as_str().unwrap();
        fixture.grant(interaction, response.clone()).unwrap();
        fixture.grant(interaction, Value::Null).unwrap();
        let mut call = json!({"question_id":interaction,"request_id":"revoked","task_id":fixture.task_id,"response":response});
        assert_eq!(fixture.rpc(ANSWER, call.clone())["result"]["isError"], true);

        fixture.grant(interaction, response).unwrap();
        {
            let mut grants = fixture
                .service
                .external_mcp_interaction_grants
                .0
                .lock()
                .unwrap();
            grants
                .get_mut(&(fixture.client_id.clone(), interaction.into()))
                .unwrap()
                .expires_at = now();
        }
        call["request_id"] = json!("expired");
        assert_eq!(fixture.rpc(ANSWER, call.clone())["result"]["isError"], true);
        assert_eq!(fixture.ask(next)["status"], "pending");
        fixture.remove();
    }

    #[test]
    fn updated_client_grants_and_task_scope_fence_resolution() {
        let fixture = Fixture::new();
        let prompt = question(false);
        let pending = fixture.ask(prompt.clone());
        let interaction = pending["approvalRequestId"].as_str().unwrap();
        let response = json!({"answers":{"choice":{"answers":["First"]}}});
        fixture.grant(interaction, response.clone()).unwrap();
        let store = &fixture.service.external_mcp_store;
        let config = store.projection().unwrap();
        let mut grant = config.clients[0].grant.clone();
        grant.can_answer_questions = false;
        let config = store
            .update_client(
                &config.settings.revision,
                &fixture.client_id,
                grant.clone(),
                now(),
            )
            .unwrap();
        let mut call = json!({
            "question_id":interaction, "request_id":"no-elevation",
            "task_id":fixture.task_id,"response":response
        });
        assert_eq!(fixture.rpc(ANSWER, call.clone())["error"]["code"], -32602);
        grant.can_answer_questions = true;
        store
            .update_client(&config.settings.revision, &fixture.client_id, grant, now())
            .unwrap();
        call["request_id"] = json!("restored-elevation");
        assert_eq!(fixture.rpc(ANSWER, call.clone())["result"]["isError"], true);
        fixture.grant(interaction, response).unwrap();
        call["request_id"] = json!("different-task");
        call["task_id"] = json!("unrelated-task");
        assert_eq!(fixture.rpc(ANSWER, call.clone())["result"]["isError"], true);
        fixture
            .service
            .mutate(None, |snapshot| {
                snapshot
                    .tasks
                    .iter_mut()
                    .find(|t| t.id == fixture.task_id)
                    .unwrap()
                    .project_id = None;
                Ok(())
            })
            .unwrap();
        call["request_id"] = json!("personal-task");
        call["task_id"] = json!(fixture.task_id);
        assert_eq!(fixture.rpc(ANSWER, call)["result"]["isError"], true);
        assert_eq!(fixture.ask(prompt)["status"], "pending");
        fixture.remove();
    }

    #[test]
    fn approval_enforces_owner_grant_exact_decision_and_permanent_flag() {
        let fixture = Fixture::new();
        let turn = "disposable-turn";
        fixture.control.set_app_server_turn(turn.into());
        let request = fixture
            .service
            .create_app_server_approval(
                &fixture.control,
                turn,
                crate::CreateApprovalRequest {
                    task_id: fixture.task_id.clone(),
                    provider: "codex".into(),
                    run_id: "fixture-approval".into(),
                    tool: "Command execution".into(),
                    summary: "Private synthetic command arguments".into(),
                    detail: "Private synthetic command body".into(),
                    risk: "high".into(),
                    raw_input: Some(json!({"command":"printf 'disposable fixture'"})),
                },
                None,
            )
            .unwrap();
        let interaction = &request.id;
        assert!(request.rememberable);
        let wait = fixture.wait();
        assert_eq!(wait["outcome"], "needs_approval");
        assert_eq!(wait["approvals"][0]["id"], *interaction);
        assert!(!wait.to_string().contains("Private synthetic"));
        assert!(fixture.grant(interaction, json!("approve_always")).is_err());
        fixture.grant(interaction, json!("approve_once")).unwrap();
        let call = |decision, request_id| {
            json!({
                "approval_id":interaction,"task_id":fixture.task_id,"request_id":request_id,
                "decision":decision
            })
        };
        assert_eq!(
            fixture.rpc(RESOLVE, call("deny", "different-decision"))["result"]["isError"],
            true
        );
        assert_eq!(
            fixture.rpc(RESOLVE, call("approve_always", "permanent-rule"))["result"]["isError"],
            true
        );
        assert_eq!(
            fixture.rpc(RESOLVE, call("approve_once", "exact-decision"))["result"]["structuredContent"]
                ["resolved"],
            true
        );
        assert_eq!(
            fixture
                .service
                .wait_for_approval(interaction, || true)
                .unwrap(),
            ApprovalDecision::ApproveOnce,
        );
        assert!(
            fixture
                .service
                .snapshot()
                .unwrap()
                .approval_rules
                .is_empty()
        );
        fixture.remove();
    }
    #[test]
    fn owner_review_and_redemption_keep_the_staged_answer_private() {
        let f = Fixture::new();
        let question = question(false);
        let pending = f.ask(question.clone());
        let interaction = pending["approvalRequestId"].as_str().unwrap();
        let owner = owner_review(&f.service, json!({"clientId":f.client_id})).unwrap();
        assert_eq!(owner["interactions"][0]["id"], interaction);
        assert_eq!(
            owner["interactions"][0]["questions"][0]["question"],
            "Fixture question text"
        );

        let response = json!({"answers":{"choice":{"answers":["owner-created private marker"]}}});
        f.grant(interaction, response.clone()).unwrap();
        let waiting = f.wait();
        let first = waiting["inputs"][0]["grantId"].as_str().unwrap();
        assert!(!waiting.to_string().contains("owner-created private marker"));
        f.grant(interaction, Value::Null).unwrap();
        f.grant(interaction, response.clone()).unwrap();
        let second = f.wait();
        let second = second["inputs"][0]["grantId"].as_str().unwrap();
        assert_ne!(first, second);
        let call = |request_id, grant_id| {
            json!({
                "task_id":f.task_id, "question_id":interaction, "request_id":request_id, "grant_id":grant_id
            })
        };
        assert_eq!(f.rpc(ANSWER, call("old", first))["result"]["isError"], true);
        assert_eq!(f.ask(question.clone())["status"], "pending");
        let result = f.rpc_over_loopback(ANSWER, call("new", second));
        assert_eq!(
            result["result"]["structuredContent"]["resolved"], true,
            "{result}"
        );
        assert!(!result.to_string().contains("owner-created private marker"));
        assert_eq!(f.ask(question)["response"], response);
        assert_eq!(
            f.rpc(ANSWER, call("new", second))["result"]["structuredContent"]["idempotent_replay"],
            true
        );
        f.remove();
    }

    #[test]
    fn standing_file_decline_cannot_approve_or_decline_opaque_commands() {
        let f = Fixture::new();
        let turn = "fixture-turn";
        f.control.set_app_server_turn(turn.into());
        let approval = |tool: &str, run_id: &str| {
            f.service
                .create_app_server_approval(
                    &f.control,
                    turn,
                    crate::CreateApprovalRequest {
                        task_id: f.task_id.clone(),
                        provider: "codex".into(),
                        run_id: run_id.into(),
                        tool: tool.into(),
                        summary: "Fixture request".into(),
                        detail: String::new(),
                        risk: "medium".into(),
                        raw_input: None,
                    },
                    None,
                )
                .unwrap()
        };
        let file = approval("File change", "file");
        let command = approval("Command execution", "command");
        let call = |interaction: &str, request_id: &str, decision: &str| {
            json!({
                "task_id":f.task_id, "approval_id":interaction, "request_id":request_id, "decision":decision
            })
        };
        assert_eq!(
            f.rpc(RESOLVE, call(&file.id, "missing-opt-in", "deny"))["result"]["isError"],
            true
        );
        let store = &f.service.external_mcp_store;
        let config = store.projection().unwrap();
        let mut input = config.clients[0].grant.clone();
        input.can_decline_file_changes = true;
        store
            .update_client(&config.settings.revision, &f.client_id, input, now())
            .unwrap();
        assert_eq!(
            f.rpc(RESOLVE, call(&file.id, "positive", "approve_once"))["result"]["isError"],
            true
        );
        assert_eq!(
            f.rpc(RESOLVE, call(&command.id, "opaque", "deny"))["result"]["isError"],
            true
        );
        assert_eq!(
            f.rpc(RESOLVE, call(&file.id, "safe-decline", "deny"))["result"]["structuredContent"]["resolved"],
            true
        );
        assert_eq!(
            f.service.wait_for_approval(&file.id, || true).unwrap(),
            ApprovalDecision::Deny
        );
        assert_eq!(
            f.service
                .snapshot()
                .unwrap()
                .approval_requests
                .iter()
                .find(|row| row.id == command.id)
                .unwrap()
                .status,
            "pending"
        );
        f.remove();
    }
    #[test]
    fn standing_tool_decline_requires_live_ownership_and_preserves_exact_grants() {
        let f = Fixture::new();
        let config = f.service.external_mcp_store.projection().unwrap();
        let mut grant = config.clients[0].grant.clone();
        grant.can_decline_approvals = true;
        f.service
            .external_mcp_store
            .update_client(&config.settings.revision, &f.client_id, grant, now())
            .unwrap();

        let turn = "standing-decline-turn";
        f.control.set_app_server_turn(turn.into());
        let command = |run_id: &str| {
            f.service
                .create_app_server_approval(
                    &f.control,
                    turn,
                    crate::CreateApprovalRequest {
                        task_id: f.task_id.clone(),
                        provider: "codex".into(),
                        run_id: run_id.into(),
                        tool: "Command execution".into(),
                        summary: "An opaque action".into(),
                        detail: String::new(),
                        risk: "high".into(),
                        raw_input: None,
                    },
                    None,
                )
                .unwrap()
        };
        let call = |id: &str, decision: &str, request_id: &str| {
            f.rpc(RESOLVE, json!({
                "task_id":f.task_id, "approval_id":id, "request_id":request_id, "decision":decision
            }))
        };
        let pending = || f.rpc("monitter_list_pending_interactions", json!({}));
        let approval = command("regular");
        let projection = pending();
        let row = &projection["result"]["structuredContent"]["interactions"][0];
        assert_eq!(row["standingDecisions"], json!(["deny"]));
        assert_eq!(row["requiresOwner"], false);
        assert_eq!(
            call(&approval.id, "approve_once", "positive")["result"]["isError"],
            true
        );
        let unanswered = f.ask(question(false));
        let question_id = unanswered["approvalRequestId"].as_str().unwrap();
        let answer = f.rpc(
            ANSWER,
            json!({
                "task_id":f.task_id, "question_id":question_id, "request_id":"answer",
                "response":{"answers":{"choice":{"answers":["First"]}}}
            }),
        );
        assert_eq!(answer["result"]["isError"], true);
        assert_eq!(
            call(question_id, "deny", "not-an-approval")["result"]["isError"],
            true
        );
        assert_eq!(
            call(&approval.id, "deny", "negative")["result"]["structuredContent"]["resolved"],
            true
        );
        assert_eq!(
            f.service.wait_for_approval(&approval.id, || true).unwrap(),
            ApprovalDecision::Deny
        );

        let staged = command("owner-staged");
        f.grant(&staged.id, json!("approve_once")).unwrap();
        let projection = pending();
        let row = projection["result"]["structuredContent"]["interactions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == staged.id)
            .unwrap();
        assert!(row["grantId"].is_string());
        assert!(row["standingDecisions"].is_null());
        assert_eq!(
            call(&staged.id, "deny", "override")["result"]["isError"],
            true
        );

        let stale = command("ownership-removed");
        f.service
            .app_server_approvals
            .lock()
            .unwrap()
            .remove(&stale.id);
        let projection = pending();
        let row = projection["result"]["structuredContent"]["interactions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == stale.id)
            .unwrap();
        assert!(row["standingDecisions"].is_null());
        assert_eq!(row["requiresOwner"], true);
        assert_eq!(
            call(&stale.id, "deny", "stale")["result"]["isError"],
            true
        );
        f.remove();
    }
}
