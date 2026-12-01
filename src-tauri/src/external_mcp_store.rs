//! Owner-local external MCP grants. Never expose the persisted representation to clients.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ExternalMcpPreset {
    ReadOnly,
    TaskRunner,
    Orchestrator,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ProjectScope {
    AllProjects,
    AllowList {
        project_ids: Vec<String>,
    },
    SelectedTasks {
        project_id: String,
        task_ids: Vec<String>,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalMcpClient {
    pub id: String,
    pub name: String,
    pub token_prefix: String,
    pub token_hash: String,
    pub public_key: Option<String>,
    pub enabled: bool,
    pub project_scope: ProjectScope,
    pub preset: ExternalMcpPreset,
    pub can_answer_questions: bool,
    pub can_resolve_approvals: bool,
    #[serde(default)]
    pub can_decline_file_changes: bool,
    #[serde(default)]
    pub can_decline_approvals: bool,
    pub allow_permanent_rules: bool,
    pub allowed_agent_ids: Option<Vec<String>>,
    pub allowed_sandboxes: Option<Vec<String>>,
    pub max_concurrent_tasks: Option<u32>,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_used_at: Option<i64>,
    pub last_transport: Option<String>,
    pub expires_at: Option<i64>,
}
impl ExternalMcpClient {
    pub(crate) fn matches_token_hash(&self, hash: &str) -> bool {
        equal_hash(&self.token_hash, hash)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalMcpSettings {
    pub enabled: bool,
    pub paused_all: bool,
    pub port: u16,
    pub direct_ws_port: u16,
    pub relay_rendezvous_enabled: bool,
    pub relay_url: String,
    pub ssh_hint: Option<String>,
    #[serde(default)]
    pub bind_tailscale_ip: bool,
    #[serde(default)]
    pub public_url: Option<String>,
    pub revision: String,
}
impl Default for ExternalMcpSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            paused_all: false,
            port: 19439,
            direct_ws_port: 0,
            relay_rendezvous_enabled: false,
            relay_url: "wss://monitter-opaque-relay.soyrex.workers.dev/relay".into(),
            ssh_hint: None,
            bind_tailscale_ip: false,
            public_url: None,
            revision: Uuid::new_v4().to_string(),
        }
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalMcpConfig {
    pub settings: ExternalMcpSettings,
    pub clients: Vec<ExternalMcpClient>,
    #[serde(default)]
    replay: Vec<ReplayRecord>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalMcpClientInput {
    pub name: String,
    pub public_key: Option<String>,
    pub enabled: bool,
    pub project_scope: ProjectScope,
    pub preset: ExternalMcpPreset,
    pub can_answer_questions: bool,
    pub can_resolve_approvals: bool,
    #[serde(default)]
    pub can_decline_file_changes: bool,
    #[serde(default)]
    pub can_decline_approvals: bool,
    pub allow_permanent_rules: bool,
    pub allowed_agent_ids: Option<Vec<String>>,
    pub allowed_sandboxes: Option<Vec<String>>,
    pub max_concurrent_tasks: Option<u32>,
    pub expires_at: Option<i64>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientProjection {
    pub id: String,
    pub token_prefix: String,
    #[serde(flatten)]
    pub grant: ExternalMcpClientInput,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_used_at: Option<i64>,
    pub last_transport: Option<String>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalMcpConfigProjection {
    pub settings: ExternalMcpSettings,
    pub clients: Vec<ClientProjection>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateExternalMcpClientResult {
    pub client_id: String,
    pub config: ExternalMcpConfigProjection,
    pub token: String,
}
impl ExternalMcpClient {
    pub fn projection(&self) -> ClientProjection {
        ClientProjection {
            id: self.id.clone(),
            token_prefix: self.token_prefix.clone(),
            grant: ExternalMcpClientInput {
                name: self.name.clone(),
                public_key: self.public_key.clone(),
                enabled: self.enabled,
                project_scope: self.project_scope.clone(),
                preset: self.preset,
                can_answer_questions: self.can_answer_questions,
                can_resolve_approvals: self.can_resolve_approvals,
                can_decline_file_changes: self.can_decline_file_changes,
                can_decline_approvals: self.can_decline_approvals,
                allow_permanent_rules: self.allow_permanent_rules,
                allowed_agent_ids: self.allowed_agent_ids.clone(),
                allowed_sandboxes: self.allowed_sandboxes.clone(),
                max_concurrent_tasks: self.max_concurrent_tasks,
                expires_at: self.expires_at,
            },
            created_at: self.created_at,
            updated_at: self.updated_at,
            last_used_at: self.last_used_at,
            last_transport: self.last_transport.clone(),
        }
    }
    fn apply(&mut self, input: ExternalMcpClientInput, now: i64) {
        self.name = input.name;
        self.public_key = input.public_key;
        self.enabled = input.enabled;
        self.project_scope = input.project_scope;
        self.preset = input.preset;
        self.can_answer_questions = input.can_answer_questions;
        self.can_resolve_approvals = input.can_resolve_approvals;
        self.can_decline_file_changes = input.can_decline_file_changes;
        self.can_decline_approvals = input.can_decline_approvals;
        self.allow_permanent_rules = input.allow_permanent_rules;
        self.allowed_agent_ids = input.allowed_agent_ids;
        self.allowed_sandboxes = input.allowed_sandboxes;
        self.max_concurrent_tasks = input.max_concurrent_tasks;
        self.expires_at = input.expires_at;
        self.updated_at = now;
    }
}
fn validate(input: &ExternalMcpClientInput) -> Result<(), String> {
    if let ProjectScope::SelectedTasks {
        project_id,
        task_ids,
    } = &input.project_scope
    {
        if project_id.trim().is_empty()
            || project_id.len() > 256
            || task_ids.is_empty()
            || task_ids.len() > 256
            || task_ids
                .iter()
                .any(|id| id.trim().is_empty() || id.len() > 256)
            || input.preset == ExternalMcpPreset::Orchestrator
            || input.can_answer_questions
            || input.can_resolve_approvals
            || input.can_decline_file_changes
            || input.allow_permanent_rules
        {
            return Err("Invalid selected tasks grant.".into());
        }
    }
    if input.name.trim().is_empty() || input.name.len() > 256 {
        return Err("invalid client name".into());
    }
    if input.allow_permanent_rules && !input.can_resolve_approvals {
        return Err("permanent rules require approval permission".into());
    }
    if (input.can_decline_file_changes || input.can_decline_approvals) && !input.can_resolve_approvals {
        return Err("Standing declines require approval permission".into());
    }
    if input.max_concurrent_tasks == Some(0) {
        return Err("max concurrent tasks must be positive".into());
    }
    Ok(())
}
fn digest(token: &str) -> String {
    format!("{:x}", Sha256::digest(token.as_bytes()))
}
fn equal_hash(a: &str, b: &str) -> bool {
    bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct ReplayRecord {
    client_id: String,
    tool: String,
    request_id: String,
    args_hash: String,
    created_at: i64,
    response: Option<serde_json::Value>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum ReplayDecision {
    Started,
    Pending,
    Replay(serde_json::Value),
    Conflict,
}
#[derive(Default)]
struct UsagePersistence {
    last_attempt: Option<Instant>,
    dirty: bool,
}

pub struct ExternalMcpStore {
    path: PathBuf,
    state: Mutex<ExternalMcpConfig>,
    usage: Mutex<UsagePersistence>,
}
impl ExternalMcpStore {
    pub fn open(profile: &Path) -> Result<Self, String> {
        let path = profile.join("external-mcp-clients.json");
        let state = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => ExternalMcpConfig::default(),
            Err(e) => return Err(e.to_string()),
        };
        Ok(Self {
            path,
            state: Mutex::new(state),
            usage: Mutex::new(UsagePersistence::default()),
        })
    }
    pub(crate) fn rendezvous_path(&self) -> PathBuf {
        self.path.with_file_name("external-mcp-rendezvous.json")
    }

    fn projected(state: &ExternalMcpConfig) -> ExternalMcpConfigProjection {
        ExternalMcpConfigProjection {
            settings: state.settings.clone(),
            clients: state
                .clients
                .iter()
                .map(ExternalMcpClient::projection)
                .collect(),
        }
    }
    pub fn projection(&self) -> Result<ExternalMcpConfigProjection, String> {
        let state = self.state.lock().map_err(|e| e.to_string())?;
        Ok(Self::projected(&state))
    }
    fn mutate<T>(
        &self,
        expected: Option<&str>,
        f: impl FnOnce(&mut ExternalMcpConfig) -> Result<T, String>,
    ) -> Result<(T, ExternalMcpConfigProjection), String> {
        let mut state = self.state.lock().map_err(|e| e.to_string())?;
        if expected.is_some_and(|e| e != state.settings.revision) {
            return Err("revision conflict".into());
        }
        let mut next = state.clone();
        let out = f(&mut next)?;
        if expected.is_some() {
            next.settings.revision = Uuid::new_v4().to_string();
        }
        if let Err(e) = self.persist(&next) {
            // Rename may have succeeded despite a later directory-sync error. Reload or fail closed.
            match fs::read(&self.path)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
            {
                Some(disk) => *state = disk,
                None => {
                    state.settings.enabled = false;
                    state.settings.paused_all = true;
                }
            }
            return Err(e);
        }
        *state = next;
        Ok((out, Self::projected(&state)))
    }
    pub fn save_settings(
        &self,
        expected: &str,
        mut settings: ExternalMcpSettings,
    ) -> Result<ExternalMcpConfigProjection, String> {
        if settings.port == 0 || settings.port == settings.direct_ws_port {
            return Err("invalid port".into());
        }
        self.mutate(Some(expected), |s| {
            settings.revision = s.settings.revision.clone();
            s.settings = settings;
            Ok(())
        })
        .map(|x| x.1)
    }
    pub fn create_client(
        &self,
        expected: &str,
        input: ExternalMcpClientInput,
        now: i64,
    ) -> Result<CreateExternalMcpClientResult, String> {
        validate(&input)?;
        let (token, hash, prefix) = Self::new_token();
        let (client_id, config) = self.mutate(Some(expected), |s| {
            let mut c = ExternalMcpClient {
                id: Uuid::new_v4().to_string(),
                name: String::new(),
                token_prefix: prefix,
                token_hash: hash,
                public_key: None,
                enabled: false,
                project_scope: ProjectScope::AllowList {
                    project_ids: vec![],
                },
                preset: ExternalMcpPreset::ReadOnly,
                can_answer_questions: false,
                can_resolve_approvals: false,
                can_decline_file_changes: false,
                can_decline_approvals: false,
                allow_permanent_rules: false,
                allowed_agent_ids: None,
                allowed_sandboxes: None,
                max_concurrent_tasks: None,
                created_at: now,
                updated_at: now,
                last_used_at: None,
                last_transport: None,
                expires_at: None,
            };
            c.apply(input, now);
            let id = c.id.clone();
            s.clients.push(c);
            Ok(id)
        })?;
        Ok(CreateExternalMcpClientResult { client_id, config, token })
    }
    pub fn update_client(
        &self,
        expected: &str,
        id: &str,
        input: ExternalMcpClientInput,
        now: i64,
    ) -> Result<ExternalMcpConfigProjection, String> {
        validate(&input)?;
        self.mutate(Some(expected), |s| {
            s.clients
                .iter_mut()
                .find(|c| c.id == id)
                .ok_or("client not found")?
                .apply(input, now);
            Ok(())
        })
        .map(|x| x.1)
    }
    pub fn rotate_token(
        &self,
        expected: &str,
        id: &str,
        now: i64,
    ) -> Result<CreateExternalMcpClientResult, String> {
        let (token, hash, prefix) = Self::new_token();
        let (_, config) = self.mutate(Some(expected), |s| {
            let c = s
                .clients
                .iter_mut()
                .find(|c| c.id == id)
                .ok_or("client not found")?;
            c.token_hash = hash;
            c.token_prefix = prefix;
            c.updated_at = now;
            Ok(())
        })?;
        Ok(CreateExternalMcpClientResult { client_id: id.to_owned(), config, token })
    }
    pub fn delete_client(
        &self,
        expected: &str,
        id: &str,
    ) -> Result<ExternalMcpConfigProjection, String> {
        self.mutate(Some(expected), |s| {
            let n = s.clients.len();
            s.clients.retain(|c| c.id != id);
            if n == s.clients.len() {
                return Err("client not found".into());
            }
            Ok(())
        })
        .map(|x| x.1)
    }
    /// A durable reservation is never automatically retried after an ambiguous crash.
    /// Callers must reconcile pending entries against their own transactional side effects.
    pub fn replay_begin(
        &self,
        client: &str,
        tool: &str,
        request: &str,
        args: &[u8],
        now: i64,
    ) -> Result<ReplayDecision, String> {
        if request.is_empty() || request.len() > 128 || client.is_empty() || tool.is_empty() {
            return Err("invalid replay key".into());
        }
        let hash = format!("{:x}", Sha256::digest(args));
        // Keep pending entries indefinitely: expiry must not repeat an uncertain side effect.
        self.mutate(None, |s| {
            s.replay
                .retain(|r| r.response.is_none() || now.saturating_sub(r.created_at) < 86_400_000);
            if let Some(r) = s
                .replay
                .iter()
                .find(|r| r.client_id == client && r.tool == tool && r.request_id == request)
            {
                return Ok(if r.args_hash != hash {
                    ReplayDecision::Conflict
                } else if let Some(v) = &r.response {
                    ReplayDecision::Replay(v.clone())
                } else {
                    ReplayDecision::Pending
                });
            }
            if s.replay.len() >= 2048 {
                if let Some((oldest_completed, _)) = s
                    .replay
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.response.is_some())
                    .min_by_key(|(_, r)| r.created_at)
                {
                    s.replay.swap_remove(oldest_completed);
                } else {
                    return Err("replay journal full".into());
                }
            }
            s.replay.push(ReplayRecord {
                client_id: client.into(),
                tool: tool.into(),
                request_id: request.into(),
                args_hash: hash,
                created_at: now,
                response: None,
            });
            Ok(ReplayDecision::Started)
        })
        .map(|x| x.0)
    }
    pub fn replay_complete(
        &self,
        client: &str,
        tool: &str,
        request: &str,
        args: &[u8],
        response: serde_json::Value,
    ) -> Result<(), String> {
        let hash = format!("{:x}", Sha256::digest(args));
        self.mutate(None, |s| {
            let r = s
                .replay
                .iter_mut()
                .find(|r| r.client_id == client && r.tool == tool && r.request_id == request)
                .ok_or("replay reservation not found")?;
            if r.args_hash != hash || r.response.is_some() {
                return Err("replay conflict".into());
            }
            r.response = Some(response);
            r.created_at = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_millis()
                .min(i64::MAX as u128) as i64;
            Ok(())
        })
        .map(|_| ())
    }
    fn persist(&self, state: &ExternalMcpConfig) -> Result<(), String> {
        let parent = self.path.parent().ok_or("missing profile directory")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let tmp = parent.join(format!(".external-mcp-{}.tmp", Uuid::new_v4()));
        let result = (|| -> Result<(), String> {
            let mut opts = OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            let mut file = opts.open(&tmp).map_err(|e| e.to_string())?;
            file.write_all(&serde_json::to_vec(state).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            file.sync_all().map_err(|e| e.to_string())?;
            fs::rename(&tmp, &self.path).map_err(|e| e.to_string())?;
            fs::File::open(parent)
                .and_then(|f| f.sync_all())
                .map_err(|e| e.to_string())?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result
    }
    /// Serializes a bounded admission transaction with grant updates and
    /// revocation. The closure must not re-enter this store, wait for user
    /// input, perform network I/O, or launch a process. It may persist the
    /// accepted operation while the grant is locked. Callers must take any
    /// admission/quota lock before this guard and use the same order on every
    /// path; a returned grant snapshot alone is not an admission fence.
    pub(crate) fn with_active_client<R>(
        &self,
        id: &str,
        now: i64,
        admit: impl FnOnce(&ExternalMcpClient) -> Result<R, String>,
    ) -> Result<R, String> {
        self.with_active_client_revision(id, now, |client, _| admit(client))
    }

    pub(crate) fn with_active_client_revision<R>(
        &self,
        id: &str,
        now: i64,
        admit: impl FnOnce(&ExternalMcpClient, &str) -> Result<R, String>,
    ) -> Result<R, String> {
        let state = self
            .state
            .lock()
            .map_err(|_| "External MCP grant lock failed.".to_string())?;
        if !state.settings.enabled || state.settings.paused_all {
            return Err("Client disabled or External MCP paused.".into());
        }
        let client = state
            .clients
            .iter()
            .find(|c| c.id == id && c.enabled && c.expires_at.map_or(true, |expiry| now < expiry))
            .ok_or("Client disabled or External MCP paused.")?;
        admit(client, &state.settings.revision)
    }

    /// Returns the current grant, never a previously captured authorization snapshot.
    pub fn revalidate_client(
        &self,
        id: &str,
        now: i64,
    ) -> Result<Option<ExternalMcpClient>, String> {
        let state = self.state.lock().map_err(|e| e.to_string())?;
        if !state.settings.enabled || state.settings.paused_all {
            return Ok(None);
        }
        Ok(state
            .clients
            .iter()
            .find(|c| c.id == id && c.enabled && c.expires_at.map_or(true, |exp| now < exp))
            .cloned())
    }
    pub fn authenticate(&self, token: &str, now: i64) -> Result<Option<ExternalMcpClient>, String> {
        match self.authenticate_detailed(token, now)? {
            ExternalMcpAuthResult::Allowed(client) => Ok(Some(client)),
            ExternalMcpAuthResult::Paused | ExternalMcpAuthResult::Denied => Ok(None),
        }
    }
    pub(crate) fn authenticate_detailed(
        &self,
        token: &str,
        now: i64,
    ) -> Result<ExternalMcpAuthResult, String> {
        let state = self.state.lock().map_err(|e| e.to_string())?;
        let hash = digest(token);
        let client = state
            .clients
            .iter()
            .find(|c| {
                equal_hash(&c.token_hash, &hash)
                    && c.enabled
                    && c.expires_at.map_or(true, |e| now < e)
            })
            .cloned();
        let Some(client) = client else {
            return Ok(ExternalMcpAuthResult::Denied);
        };
        if !state.settings.enabled || state.settings.paused_all {
            return Ok(ExternalMcpAuthResult::Paused);
        }
        Ok(ExternalMcpAuthResult::Allowed(client))
    }
    pub(crate) fn authenticate_remote(
        &self,
        id: &str,
        peer_key: &str,
        token: &str,
        now: i64,
    ) -> Result<Option<ExternalMcpClient>, String> {
        let state = self.state.lock().map_err(|_| "External MCP grant lock failed.")?;
        if !state.settings.enabled || !state.settings.relay_rendezvous_enabled || state.settings.paused_all {
            return Ok(None);
        }
        let hash = digest(token);
        Ok(state.clients.iter().find(|c| c.id == id
            && c.public_key.as_deref() == Some(peer_key)
            && equal_hash(&c.token_hash, &hash)
            && c.enabled && c.expires_at.is_none_or(|expiry| now < expiry)).cloned())
    }

    /// Usage metadata does not change the grant revision. Writes are debounced
    /// across the profile even when a client polls with many short requests.
    pub(crate) fn record_use(&self, id: &str, transport: &str, now: i64) -> Result<(), String> {
        let mut state = self.state.lock().map_err(|_| "External MCP grant lock failed.")?;
        let Some(client) = state.clients.iter_mut().find(|client| client.id == id) else {
            return Ok(());
        };
        if client.last_used_at.is_some_and(|previous| previous > now) {
            return Ok(());
        }
        client.last_used_at = Some(now);
        client.last_transport = Some(transport.to_owned());
        let mut usage = self.usage.lock().map_err(|_| "External MCP usage lock failed.")?;
        usage.dirty = true;
        if usage.last_attempt.is_none_or(|last| last.elapsed() >= Duration::from_secs(30)) {
            self.persist_usage(&state, &mut usage)?;
        }
        Ok(())
    }

    pub(crate) fn flush_usage(&self) -> Result<(), String> {
        let state = self.state.lock().map_err(|_| "External MCP grant lock failed.")?;
        let mut usage = self.usage.lock().map_err(|_| "External MCP usage lock failed.")?;
        self.persist_usage(&state, &mut usage)
    }

    fn persist_usage(&self, state: &ExternalMcpConfig, usage: &mut UsagePersistence) -> Result<(), String> {
        if usage.dirty {
            usage.last_attempt = Some(Instant::now());
            self.persist(state)?;
            usage.dirty = false;
        }
        Ok(())
    }

    /// Generate a fresh bearer; only the hash and a short prefix belong in the store.
    pub fn new_token() -> (String, String, String) {
        let token = format!(
            "mnt_ext_{}{}",
            Uuid::new_v4().simple(),
            Uuid::new_v4().simple()
        );
        let hash = digest(&token);
        let prefix = token[..14].to_string();
        (token, hash, prefix)
    }
}

/// One instance per listener/service. The peer key must be transport-derived, never a
/// client-supplied header. Time is monotonic milliseconds supplied by the caller.
#[derive(Default)]
pub struct ExternalMcpAuthThrottle {
    peers: Mutex<HashMap<String, AuthFailures>>,
}
struct AuthFailures {
    count: u8,
    blocked_until: u64,
    last_seen: u64,
}
#[derive(Debug)]
pub(crate) enum ExternalMcpAuthResult {
    Allowed(ExternalMcpClient),
    Paused,
    Denied,
}
#[derive(Debug)]
pub enum ThrottledAuth {
    Allowed(ExternalMcpClient),
    Invalid,
    Throttled { retry_after_seconds: u64 },
}
#[derive(Debug)]
pub(crate) enum ThrottledAuthDetailed {
    Allowed(ExternalMcpClient),
    Paused,
    Invalid,
    Throttled { retry_after_seconds: u64 },
}
impl ExternalMcpAuthThrottle {
    pub fn attempt(
        &self,
        peer: &str,
        now_ms: u64,
        authenticate: impl FnOnce() -> Result<Option<ExternalMcpClient>, String>,
    ) -> Result<ThrottledAuth, String> {
        let detailed = self.attempt_detailed(peer, now_ms, || match authenticate()? {
            Some(c) => Ok(ExternalMcpAuthResult::Allowed(c)),
            None => Ok(ExternalMcpAuthResult::Denied),
        })?;
        Ok(match detailed {
            ThrottledAuthDetailed::Allowed(c) => ThrottledAuth::Allowed(c),
            ThrottledAuthDetailed::Invalid | ThrottledAuthDetailed::Paused => {
                ThrottledAuth::Invalid
            }
            ThrottledAuthDetailed::Throttled {
                retry_after_seconds,
            } => ThrottledAuth::Throttled {
                retry_after_seconds,
            },
        })
    }

    pub(crate) fn attempt_detailed(
        &self,
        peer: &str,
        now_ms: u64,
        authenticate: impl FnOnce() -> Result<ExternalMcpAuthResult, String>,
    ) -> Result<ThrottledAuthDetailed, String> {
        let mut peers = self.peers.lock().map_err(|e| e.to_string())?;
        peers.retain(|_, v| {
            v.blocked_until > now_ms || now_ms.saturating_sub(v.last_seen) < 300_000
        });
        if let Some(f) = peers.get(peer) {
            if f.blocked_until > now_ms {
                return Ok(ThrottledAuthDetailed::Throttled {
                    retry_after_seconds: (f.blocked_until - now_ms).saturating_add(999) / 1000,
                });
            }
        }
        if !peers.contains_key(peer) && peers.len() >= 4096 {
            return Ok(ThrottledAuthDetailed::Throttled {
                retry_after_seconds: 300,
            });
        }
        match authenticate()? {
            ExternalMcpAuthResult::Allowed(c) => {
                peers.remove(peer);
                Ok(ThrottledAuthDetailed::Allowed(c))
            }
            ExternalMcpAuthResult::Paused => Ok(ThrottledAuthDetailed::Paused),
            ExternalMcpAuthResult::Denied => {
                let f = peers.entry(peer.to_owned()).or_insert(AuthFailures {
                    count: 0,
                    blocked_until: 0,
                    last_seen: now_ms,
                });
                if f.blocked_until != 0 && f.blocked_until <= now_ms {
                    f.count = 0;
                    f.blocked_until = 0;
                }
                f.last_seen = now_ms;
                f.count = f.count.saturating_add(1);
                if f.count >= 5 {
                    f.blocked_until = now_ms.saturating_add(300_000);
                    Ok(ThrottledAuthDetailed::Throttled {
                        retry_after_seconds: 300,
                    })
                } else {
                    Ok(ThrottledAuthDetailed::Invalid)
                }
            }
        }
    }
}

/// Metadata only: callers must never populate these fields with credentials, prompts or transcripts.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalMcpAuditEntry {
    pub ts: i64,
    pub client_id: Option<String>,
    pub client_name: Option<String>,
    pub transport: String,
    pub tool: String,
    pub project_id: Option<String>,
    pub task_id: Option<String>,
    pub request_id: Option<String>,
    pub outcome: String,
    pub duration_ms: u64,
}
pub struct ExternalMcpAudit {
    profile: PathBuf,
    lock: Mutex<()>,
}
impl ExternalMcpAudit {
    pub fn new(profile: &Path) -> Self {
        Self {
            profile: profile.to_owned(),
            lock: Mutex::new(()),
        }
    }
    pub fn append(&self, entry: &ExternalMcpAuditEntry) -> Result<(), String> {
        let _guard = self.lock.lock().map_err(|e| e.to_string())?;
        let mut bytes = serde_json::to_vec(entry).map_err(|e| e.to_string())?;
        if bytes.len() > 8192 {
            return Err("audit entry too large".into());
        }
        bytes.push(b'\n');
        fs::create_dir_all(&self.profile).map_err(|e| e.to_string())?;
        let path = self.profile.join("external-mcp-audit.jsonl");
        let rotated = self.profile.join("external-mcp-audit.1.jsonl");
        let size = match fs::metadata(&path) {
            Ok(m) => m.len(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
            Err(e) => return Err(e.to_string()),
        };
        if size.saturating_add(bytes.len() as u64) > 5 * 1024 * 1024 {
            fs::rename(&path, &rotated).map_err(|e| e.to_string())?;
        }
        let mut opts = OpenOptions::new();
        opts.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(path).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o600))
                .map_err(|e| e.to_string())?;
        }
        file.write_all(&bytes)
            .and_then(|_| file.sync_all())
            .map_err(|e| e.to_string())?;
        fs::File::open(&self.profile)
            .and_then(|dir| dir.sync_all())
            .map_err(|e| e.to_string())
    }
    pub fn read_recent(&self, limit: usize) -> Result<Vec<ExternalMcpAuditEntry>, String> {
        let _guard = self.lock.lock().map_err(|e| e.to_string())?;
        let mut entries = Vec::new();
        for name in ["external-mcp-audit.1.jsonl", "external-mcp-audit.jsonl"] {
            let path = self.profile.join(name);
            let data = match fs::read(path) {
                Ok(v) => v,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.to_string()),
            };
            if data.len() > 5 * 1024 * 1024 {
                return Err("audit log exceeds size bound".into());
            }
            for line in data.split(|b| *b == b'\n').filter(|s| !s.is_empty()) {
                entries.push(serde_json::from_slice(line).map_err(|e| e.to_string())?);
            }
        }
        let start = entries.len().saturating_sub(limit.min(500));
        Ok(entries.drain(start..).rev().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    fn fixture() -> (PathBuf, Arc<ExternalMcpStore>) {
        let path = std::env::temp_dir().join(format!("monitter-ext-store-test-{}", Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        let store = Arc::new(ExternalMcpStore::open(&path).unwrap());
        (path, store)
    }
    fn input() -> ExternalMcpClientInput {
        ExternalMcpClientInput {
            name: "test".into(),
            public_key: None,
            enabled: true,
            project_scope: ProjectScope::AllowList {
                project_ids: vec!["p".into()],
            },
            preset: ExternalMcpPreset::ReadOnly,
            can_answer_questions: false,
            can_resolve_approvals: false,
            can_decline_file_changes: false,
            can_decline_approvals: false,
            allow_permanent_rules: false,
            allowed_agent_ids: None,
            allowed_sandboxes: None,
            max_concurrent_tasks: Some(8),
            expires_at: None,
        }
    }
    #[test]
    fn usage_is_visible_before_flush_and_keeps_grant_revision() {
        let (path, store) = fixture();
        let current = store.projection().unwrap();
        let created = store.create_client(&current.settings.revision, input(), 10).unwrap();
        store.record_use(&created.client_id, "Cloudflare E2EE", 20).unwrap();
        store.record_use(&created.client_id, "Direct LAN", 21).unwrap();
        store.record_use(&created.client_id, "Loopback", 19).unwrap();
        let latest = store.projection().unwrap();
        assert_eq!(latest.settings.revision, created.config.settings.revision);
        assert_eq!(latest.clients[0].last_transport.as_deref(), Some("Direct LAN"));
        let before_flush = ExternalMcpStore::open(&path).unwrap();
        assert_eq!(before_flush.projection().unwrap().clients[0].last_used_at, Some(20));
        store.flush_usage().unwrap();
        let reopened = ExternalMcpStore::open(&path).unwrap();
        assert_eq!(reopened.projection().unwrap().clients[0].last_used_at, Some(21));
        drop(store);
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn lifecycle_persistence_and_revocation() {
        let (path, store) = fixture();
        let initial = store.projection().unwrap();
        let created = store
            .create_client(&initial.settings.revision, input(), 10)
            .unwrap();
        let serialized = serde_json::to_string(&created.config).unwrap();
        assert!(!serialized.contains(&created.token));
        assert!(!serialized.contains("tokenHash"));
        assert!(
            !String::from_utf8(fs::read(path.join("external-mcp-clients.json")).unwrap())
                .unwrap()
                .contains(&created.token)
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(path.join("external-mcp-clients.json"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
        let mut settings = created.config.settings.clone();
        settings.enabled = true;
        let config = store
            .save_settings(&settings.revision, settings.clone())
            .unwrap();
        assert!(store.authenticate(&created.token, 11).unwrap().is_some());
        assert!(store
            .save_settings(&settings.revision, settings.clone())
            .is_err());
        let id = config.clients[0].id.clone();
        let rotated = store
            .rotate_token(&config.settings.revision, &id, 12)
            .unwrap();
        assert!(store.authenticate(&created.token, 12).unwrap().is_none());
        assert!(store.authenticate(&rotated.token, 12).unwrap().is_some());
        let reopened = ExternalMcpStore::open(&path).unwrap();
        assert!(reopened.authenticate(&rotated.token, 12).unwrap().is_some());
        let mut paused = rotated.config.settings.clone();
        paused.paused_all = true;
        let config = store
            .save_settings(&paused.revision, paused.clone())
            .unwrap();
        assert!(store.authenticate(&rotated.token, 12).unwrap().is_none());
        let config = store.delete_client(&config.settings.revision, &id).unwrap();
        assert!(config.clients.is_empty());
        fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn replay_survives_restart_and_serializes_claims() {
        let (path, store) = fixture();
        let mut threads = vec![];
        for _ in 0..8 {
            let s = store.clone();
            threads.push(std::thread::spawn(move || {
                s.replay_begin("c", "tool", "key", b"args", 0).unwrap()
            }));
        }
        let decisions: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
        assert_eq!(
            decisions
                .iter()
                .filter(|d| **d == ReplayDecision::Started)
                .count(),
            1
        );
        drop(store);
        let store = ExternalMcpStore::open(&path).unwrap();
        assert_eq!(
            store
                .replay_begin("c", "tool", "key", b"args", 100_000_000)
                .unwrap(),
            ReplayDecision::Pending
        );
        assert_eq!(
            store.replay_begin("c", "tool", "key", b"other", 1).unwrap(),
            ReplayDecision::Conflict
        );
        store
            .replay_complete("c", "tool", "key", b"args", serde_json::json!({"ok":true}))
            .unwrap();
        drop(store);
        let store = ExternalMcpStore::open(&path).unwrap();
        assert_eq!(
            store.replay_begin("c", "tool", "key", b"args", 1).unwrap(),
            ReplayDecision::Replay(serde_json::json!({"ok":true}))
        );
        fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn competing_revision_has_one_winner() {
        let (path, store) = fixture();
        let revision = store.projection().unwrap().settings.revision;
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let s = store.clone();
                let r = revision.clone();
                std::thread::spawn(move || s.create_client(&r, input(), 0).is_ok())
            })
            .collect();
        assert_eq!(
            handles
                .into_iter()
                .map(|h| h.join().unwrap())
                .filter(|ok| *ok)
                .count(),
            1
        );
        fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn current_grant_revocation_and_expiration() {
        let (path, store) = fixture();
        let revision = store.projection().unwrap().settings.revision;
        let created = store.create_client(&revision, input(), 1).unwrap();
        let id = created.config.clients[0].id.clone();
        let mut settings = created.config.settings.clone();
        settings.enabled = true;
        let config = store
            .save_settings(&settings.revision, settings.clone())
            .unwrap();
        assert!(store.revalidate_client(&id, 2).unwrap().is_some());
        let mut grant = input();
        grant.expires_at = Some(4);
        let config = store
            .update_client(&config.settings.revision, &id, grant, 3)
            .unwrap();
        assert!(store.revalidate_client(&id, 4).unwrap().is_none());
        let mut paused = config.settings;
        paused.paused_all = true;
        store
            .save_settings(&paused.revision, paused.clone())
            .unwrap();
        assert!(store.revalidate_client(&id, 3).unwrap().is_none());
        fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn admission_serializes_with_revocation() {
        use std::{
            sync::{mpsc, Arc},
            thread,
            time::Duration,
        };
        let (path, store) = fixture();
        let store = Arc::new(store);
        let revision = store.projection().unwrap().settings.revision;
        let created = store.create_client(&revision, input(), 1).unwrap();
        let id = created.config.clients[0].id.clone();
        let mut settings = created.config.settings;
        settings.enabled = true;
        let config = store
            .save_settings(&settings.revision, settings.clone())
            .unwrap();
        let revision = config.settings.revision;
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let admission_store = Arc::clone(&store);
        let admission_id = id.clone();
        let admission = thread::spawn(move || {
            admission_store.with_active_client(&admission_id, 2, |_| {
                entered_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                Ok(())
            })
        });
        entered_rx.recv().unwrap();
        let revoke_store = Arc::clone(&store);
        let revoke_id = id.clone();
        let revoke = thread::spawn(move || {
            let result = revoke_store.delete_client(&revision, &revoke_id);
            done_tx.send(()).unwrap();
            result
        });
        assert!(done_rx.recv_timeout(Duration::from_millis(100)).is_err());
        release_tx.send(()).unwrap();
        admission.join().unwrap().unwrap();
        revoke.join().unwrap().unwrap();
        assert!(store.with_active_client(&id, 3, |_| Ok(())).is_err());
        fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn throttle_blocks_fifth_failure_and_expires() {
        let throttle = ExternalMcpAuthThrottle::default();
        for _ in 0..4 {
            assert!(matches!(
                throttle.attempt("peer", 0, || Ok(None)).unwrap(),
                ThrottledAuth::Invalid
            ));
        }
        assert!(matches!(
            throttle.attempt("peer", 0, || Ok(None)).unwrap(),
            ThrottledAuth::Throttled {
                retry_after_seconds: 300
            }
        ));
        assert!(matches!(
            throttle
                .attempt("peer", 10, || panic!("auth must not run while blocked"))
                .unwrap(),
            ThrottledAuth::Throttled { .. }
        ));
        assert!(matches!(
            throttle.attempt("peer", 300_000, || Ok(None)).unwrap(),
            ThrottledAuth::Invalid
        ));
        assert!(matches!(
            throttle.attempt("another", 0, || Ok(None)).unwrap(),
            ThrottledAuth::Invalid
        ));
    }
    #[test]
    fn audit_is_private_bounded_rotated_and_ordered() {
        let (path, _) = fixture();
        let audit = ExternalMcpAudit::new(&path);
        let mut e = ExternalMcpAuditEntry {
            ts: 1,
            client_id: None,
            client_name: None,
            transport: "loopback_http".into(),
            tool: "ping".into(),
            project_id: None,
            task_id: None,
            request_id: None,
            outcome: "ok".into(),
            duration_ms: 1,
        };
        audit.append(&e).unwrap();
        e.ts = 2;
        audit.append(&e).unwrap();
        assert_eq!(audit.read_recent(1).unwrap()[0].ts, 2);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(path.join("external-mcp-audit.jsonl"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
        // Force rollover without filling disk with records; rollover itself does not parse prior bytes.
        let file = OpenOptions::new()
            .write(true)
            .open(path.join("external-mcp-audit.jsonl"))
            .unwrap();
        file.set_len(5 * 1024 * 1024).unwrap();
        e.ts = 3;
        audit.append(&e).unwrap();
        assert!(path.join("external-mcp-audit.1.jsonl").exists());
        assert!(
            fs::metadata(path.join("external-mcp-audit.jsonl"))
                .unwrap()
                .len()
                < 8192
        );
        e.tool = "x".repeat(9000);
        assert!(audit.append(&e).is_err());
        fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn replay_evicts_oldest_completed_at_capacity_and_auth_reports_paused() {
        let (path, store) = fixture();
        let config = store.projection().unwrap();
        let mut settings = config.settings;
        settings.enabled = true;
        let saved = store.save_settings(&settings.revision.clone(), settings).unwrap();
        let input = ExternalMcpClientInput {
            name: "ring".into(),
            public_key: None,
            enabled: true,
            project_scope: ProjectScope::AllProjects,
            preset: ExternalMcpPreset::TaskRunner,
            can_answer_questions: false,
            can_resolve_approvals: false,
            can_decline_file_changes: false,
            can_decline_approvals: false,
            allow_permanent_rules: false,
            allowed_agent_ids: None,
            allowed_sandboxes: None,
            max_concurrent_tasks: Some(4),
            expires_at: None,
        };
        let created = store.create_client(&saved.settings.revision, input, 1).unwrap();
        let client_id = created.config.clients[0].id.clone();
        for idx in 0..2048i64 {
            let req = format!("r-{idx}");
            assert!(matches!(
                store.replay_begin(&client_id, "monitter_send_task_message", &req, b"{}", idx + 10).unwrap(),
                ReplayDecision::Started
            ));
            store.replay_complete(&client_id, "monitter_send_task_message", &req, b"{}", serde_json::json!({"ok": idx})).unwrap();
        }
        assert!(matches!(
            store.replay_begin(&client_id, "monitter_send_task_message", "r-2048", b"{}", 3000).unwrap(),
            ReplayDecision::Started
        ));
        let mut settings = created.config.settings;
        settings.paused_all = true;
        store.save_settings(&settings.revision.clone(), settings).unwrap();
        assert!(matches!(
            store.authenticate_detailed(&created.token, 3000).unwrap(),
            ExternalMcpAuthResult::Paused
        ));
        assert!(matches!(
            store.authenticate_detailed("mnt_ext_wrong", 3000).unwrap(),
            ExternalMcpAuthResult::Denied
        ));
        fs::remove_dir_all(path).unwrap();
    }
}
