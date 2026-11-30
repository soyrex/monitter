//! Owner-local external MCP grants. Never expose the persisted representation to clients.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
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
    AllowList { project_ids: Vec<String> },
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
    pub revision: String,
}
impl Default for ExternalMcpSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            paused_all: false,
            port: 19439,
            direct_ws_port: 19440,
            relay_rendezvous_enabled: false,
            relay_url: "wss://monitter-opaque-relay.soyrex.workers.dev/relay".into(),
            ssh_hint: None,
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
        self.allow_permanent_rules = input.allow_permanent_rules;
        self.allowed_agent_ids = input.allowed_agent_ids;
        self.allowed_sandboxes = input.allowed_sandboxes;
        self.max_concurrent_tasks = input.max_concurrent_tasks;
        self.expires_at = input.expires_at;
        self.updated_at = now;
    }
}
fn validate(input: &ExternalMcpClientInput) -> Result<(), String> {
    if input.name.trim().is_empty() || input.name.len() > 256 {
        return Err("invalid client name".into());
    }
    if input.allow_permanent_rules && !input.can_resolve_approvals {
        return Err("permanent rules require approval permission".into());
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
pub struct ExternalMcpStore {
    path: PathBuf,
    state: Mutex<ExternalMcpConfig>,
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
        })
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
        if settings.port == 0 || settings.direct_ws_port == 0 {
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
        let (_, config) = self.mutate(Some(expected), |s| {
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
            s.clients.push(c);
            Ok(())
        })?;
        Ok(CreateExternalMcpClientResult { config, token })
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
        Ok(CreateExternalMcpClientResult { config, token })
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
                return Err("replay journal full".into());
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
    pub fn authenticate(&self, token: &str, now: i64) -> Result<Option<ExternalMcpClient>, String> {
        let state = self.state.lock().map_err(|e| e.to_string())?;
        if !state.settings.enabled || state.settings.paused_all {
            return Ok(None);
        }
        let hash = digest(token);
        Ok(state
            .clients
            .iter()
            .find(|c| {
                equal_hash(&c.token_hash, &hash)
                    && c.enabled
                    && c.expires_at.map_or(true, |e| now < e)
            })
            .cloned())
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
            allow_permanent_rules: false,
            allowed_agent_ids: None,
            allowed_sandboxes: None,
            max_concurrent_tasks: Some(8),
            expires_at: None,
        }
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
}
