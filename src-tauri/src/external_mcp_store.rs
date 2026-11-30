//! Owner-local external MCP grants. Never expose the persisted representation to clients.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};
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
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientProjection {
    #[serde(flatten)]
    pub fields: serde_json::Map<String, serde_json::Value>,
}
impl ExternalMcpClient {
    pub fn projection(&self) -> ClientProjection {
        let mut fields = serde_json::to_value(self)
            .expect("client serializes")
            .as_object()
            .unwrap()
            .clone();
        fields.remove("tokenHash");
        ClientProjection { fields }
    }
}
fn digest(token: &str) -> String {
    format!("{:x}", Sha256::digest(token.as_bytes()))
}
fn equal_hash(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes().zip(b.bytes()).fold(0u8, |v, (a, b)| v | (a ^ b)) == 0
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
    pub fn projection(&self) -> Result<(ExternalMcpSettings, Vec<ClientProjection>), String> {
        let state = self.state.lock().map_err(|e| e.to_string())?;
        Ok((
            state.settings.clone(),
            state
                .clients
                .iter()
                .map(ExternalMcpClient::projection)
                .collect(),
        ))
    }
    /// The closure must not perform external side effects. Changes become visible only after durable save.
    pub fn update<F>(&self, expected: &str, f: F) -> Result<(), String>
    where
        F: FnOnce(&mut ExternalMcpConfig) -> Result<(), String>,
    {
        let mut state = self.state.lock().map_err(|e| e.to_string())?;
        if state.settings.revision != expected {
            return Err("revision conflict".into());
        }
        let mut next = state.clone();
        f(&mut next)?;
        next.settings.revision = Uuid::new_v4().to_string();
        self.persist(&next)?;
        *state = next;
        Ok(())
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
