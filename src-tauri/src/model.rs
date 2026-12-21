use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Arc};
use uuid::Uuid;

pub fn id() -> String {
    Uuid::new_v4().to_string()
}
pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Host {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub address: String,
    pub user: String,
    pub port: u16,
    pub identity_file: String,
    pub default_cwd: String,
    pub codex_path: String,
    #[serde(default)]
    pub claude_path: String,
    pub opencode_path: String,
    pub hermes_path: String,
}

/// An explicit ACP stdio launcher. Arguments deliberately remain an argv
/// vector: ACP agents are never launched through a shell.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AcpLaunch {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
}

/// Provider used by bounded System One inference. Never changes permissions.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum DecisionBackendKind {
    #[default]
    TypeSafe,
    Laya,
}

/// Agent override for the global System One provider.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum DecisionBackendSelection {
    #[default]
    Inherit,
    TypeSafe,
    Laya,
}
impl DecisionBackendSelection {
    pub fn resolve(self, global: DecisionBackendKind) -> DecisionBackendKind {
        match self {
            Self::Inherit => global,
            Self::TypeSafe => DecisionBackendKind::TypeSafe,
            Self::Laya => DecisionBackendKind::Laya,
        }
    }
}

/// A provider-advertised or Monitter-native composer command. Provider wire
/// payloads never cross this boundary: the renderer receives only bounded
/// display metadata and sends the selected command text back to the owner.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SlashCommand {
    /// Command name without its leading slash.
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_hint: Option<String>,
    /// `monitter`, `codex`, or `acp`.
    pub source: String,
    /// Provider icon key used by the owner UI.
    pub provider: String,
}

/// Result of owner-only slash command dispatch. Long provider output is
/// deliberately returned as text rather than inserted into durable model
/// history; commands that start a provider turn return `sent`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SlashCommandExecution {
    /// `sent`, `notice`, `openModel`, or `refreshGoal`.
    pub effect: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

pub fn valid_acp_launch(launch: &AcpLaunch) -> bool {
    // Keep launch data bounded before it reaches state.json or a process API.
    // NUL is rejected because it cannot be represented in an argv element.
    !launch.command.trim().is_empty()
        && launch.command.len() <= 4096
        && !launch.command.contains('\0')
        && launch.args.len() <= 128
        && launch
            .args
            .iter()
            .all(|arg| arg.len() <= 16 * 1024 && !arg.contains('\0'))
}
/// The intrinsic "internal" agent name. Exactly one saved agent may carry
/// `internal: true`; the bootstrap migration reuses this name and the
/// centralized save path rejects renames of the resident admin.
pub const INTERNAL_AGENT_NAME: &str = "Monitter Admin";

/// Per-harness opt-in for Jev task classification. This controls only model
/// selection advice; it never grants filesystem, shell, or approval authority.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum JevRoutingMode {
    #[default]
    Inherit,
    Off,
    Recommend,
    SafeAuto,
}

impl JevRoutingMode {
    pub fn resolve(self, global: Self) -> Self {
        match self {
            Self::Inherit => if global == Self::Inherit { Self::Off } else { global },
            explicit => explicit,
        }
    }
}

/// Optional model IDs an operator has explicitly mapped to Jev's abstract
/// tiers. Empty entries deliberately retain the harness's normal model.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct JevModelTiers {
    #[serde(default)]
    pub fast: String,
    #[serde(default)]
    pub balanced: String,
    #[serde(default)]
    pub strong: String,
    #[serde(default)]
    pub frontier: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub description: String,
    pub instructions: String,
    pub provider: String,
    pub model: String,
    pub host_id: String,
    pub cwd: String,
    /// Optional local Codex account home. `None` retains the process default
    /// for future chats; task creation snapshots that default for local Codex.
    #[serde(default)]
    pub codex_home: Option<String>,
    pub color: String,
    pub sandbox: String,
    #[serde(default)]
    pub avatar: Option<String>,
    #[serde(default)]
    pub expertise: Vec<String>,
    #[serde(default)]
    pub responsibilities: Vec<String>,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default = "default_collaboration_enabled")]
    pub collaboration_enabled: bool,
    /// Separate opt-in for requesting an ordinary host terminal through MCP.
    /// Every command still needs native approval; read-only tasks cannot use it.
    #[serde(default)]
    pub terminal_execution_enabled: bool,
    /// Omitted by legacy clients: preserve on edits and ask by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_resume_after_quota_exhaustions: Option<QuotaResumePolicy>,
    /// Explicitly opt-in per harness. Older saved agents remain off.
    #[serde(default)]
    pub jev_routing: JevRoutingMode,
    /// Operator-owned tier mapping; Jev cannot invent provider model IDs.
    #[serde(default)]
    pub jev_model_tiers: JevModelTiers,
    /// Attach the separate read-only Jev Decisions MCP service to new turns.
    /// Older persisted agents remain opted out.
    #[serde(default)]
    pub jev_decisions_enabled: bool,
    /// Provider override for routing and advisory decisions. Missing values inherit
    /// the global System One backend; persisted explicit selections are preserved.
    #[serde(default)]
    pub decision_backend: DecisionBackendSelection,
    /// ACP is intentionally an explicit launcher rather than a growing list
    /// of provider-specific executable fields. It is copied into new tasks.
    #[serde(default)]
    pub acp: Option<AcpLaunch>,
    /// Hidden resident admin agent. Exactly one agent may carry this flag;
    /// only the bootstrap migration creates it and the centralized save path
    /// rejects any other caller from setting it. Older saved agents default
    /// to `false` via `#[serde(default)]`.
    #[serde(default)]
    pub internal: bool,
    /// Per-agent model picker curation, scoped by provider/host/account and
    /// catalog model ID. `None` (older profiles and clients that omit it) keeps
    /// the full catalog and, on save, preserves any stored preferences.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_curation: Option<Vec<ModelCurationEntry>>,
}

/// One saved visibility/specialty preference. Absent entries mean enabled
/// with no note, so newly discovered models appear automatically.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModelCurationEntry {
    pub scope: String,
    pub model_id: String,
    #[serde(default = "default_curation_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub note: Option<String>,
}
fn default_curation_enabled() -> bool {
    true
}

pub const MAX_CURATION_NOTE_CHARS: usize = 120;
pub const MAX_CURATION_ENTRIES: usize = 2_000;

/// Normalise and bound an incoming curation list. Default (enabled, no note)
/// entries are dropped so profiles stay small and never go stale.
pub fn normalize_curation(entries: Vec<ModelCurationEntry>) -> Result<Vec<ModelCurationEntry>, String> {
    let mut out: Vec<ModelCurationEntry> = Vec::new();
    for mut entry in entries {
        entry.note = entry
            .note
            .map(|note| note.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|note| !note.is_empty());
        if entry.scope.trim().is_empty() || entry.model_id.trim().is_empty() || entry.scope.len() > 1_024 || entry.model_id.len() > 512 {
            return Err("Model curation entries need a bounded scope and model ID.".into());
        }
        if entry.note.as_ref().is_some_and(|note| note.chars().count() > MAX_CURATION_NOTE_CHARS) {
            return Err(format!("Model notes are limited to {MAX_CURATION_NOTE_CHARS} characters."));
        }
        if entry.enabled && entry.note.is_none() {
            continue;
        }
        if let Some(existing) = out.iter_mut().find(|e| e.scope == entry.scope && e.model_id == entry.model_id) {
            *existing = entry;
        } else {
            out.push(entry);
        }
    }
    if out.len() > MAX_CURATION_ENTRIES {
        return Err("Too many model curation entries.".into());
    }
    Ok(out)
}

/// Identity of the catalog an agent currently reads: provider, host and
/// account/launcher. Switching any of them isolates saved preferences.
pub fn curation_scope(agent: &Agent) -> String {
    let account = if agent.provider == "acp" {
        agent
            .acp
            .as_ref()
            .map(|launch| format!("{}\u{1f}{}", launch.command, launch.args.join("\u{1f}")))
            .unwrap_or_default()
    } else {
        agent.codex_home.clone().unwrap_or_default()
    };
    format!("{}|{}|{}", agent.provider, agent.host_id, account.trim())
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModelCurationItem {
    pub model_id: String,
    pub enabled: bool,
    pub note: Option<String>,
}

/// Curation outcome attached to a catalog response. `entries` always covers the
/// full discovered catalog so the editor can show hidden models.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModelCurationView {
    pub scope: String,
    pub entries: Vec<ModelCurationItem>,
    pub hidden_count: usize,
    /// Every discovered model is disabled; pickers only keep the active one.
    pub all_hidden: bool,
    /// The active/default model is hidden but kept visible so it is not lost.
    pub current_hidden: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CuratedModelCatalog {
    #[serde(flatten)]
    pub catalog: ModelCatalog,
    pub curation: Option<ModelCurationView>,
}

/// Apply agent preferences to a discovered catalog. Active selections are never
/// removed, preferences for models missing from the catalog are retained
/// inertly, and `include_hidden` returns the full list for the editor.
pub fn apply_model_curation(
    catalog: &mut ModelCatalog,
    prefs: &[ModelCurationEntry],
    scope: &str,
    include_hidden: bool,
) -> ModelCurationView {
    let find = |id: &str| prefs.iter().find(|e| e.scope == scope && e.model_id == id);
    let entries: Vec<ModelCurationItem> = catalog
        .models
        .iter()
        .map(|m| {
            let e = find(&m.id);
            ModelCurationItem {
                model_id: m.id.clone(),
                enabled: e.map(|e| e.enabled).unwrap_or(true),
                note: e.and_then(|e| e.note.clone()),
            }
        })
        .collect();
    let current = catalog.current.model.clone();
    let enabled_of = |id: &str| entries.iter().find(|e| e.model_id == id).map(|e| e.enabled).unwrap_or(true);
    let hidden_count = entries.iter().filter(|e| !e.enabled).count();
    let all_hidden = !entries.is_empty() && hidden_count == entries.len();
    let current_hidden = !current.is_empty()
        && catalog.models.iter().any(|m| m.id == current)
        && !enabled_of(&current);
    if !include_hidden {
        catalog
            .models
            .retain(|m| enabled_of(&m.id) || (!current.is_empty() && m.id == current));
        if all_hidden {
            let note = "All models are hidden for this agent in its editor; only the active selection is shown.";
            catalog.warning = Some(match catalog.warning.take() {
                Some(existing) if !existing.is_empty() => format!("{existing} {note}"),
                _ => note.to_string(),
            });
        }
    }
    ModelCurationView {
        scope: scope.to_string(),
        entries,
        hidden_count,
        all_hidden,
        current_hidden,
    }
}

/// The resident admin agent must never be visible as a normal chat, channel,
/// or collaboration target. Centralized helpers gate on this single flag.
pub fn is_internal_agent(agent: &Agent) -> bool {
    agent.internal
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub agent_id: String,
    pub title: String,
    pub native_session_id: Option<String>,
    pub status: String,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub pinned: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub parent_task_id: Option<String>,
    pub channel_id: Option<String>,
    pub host_id: String,
    pub cwd: String,
    pub provider: String,
    /// Immutable local Codex account-home snapshot. Legacy tasks without this
    /// field retain the process default when resumed.
    #[serde(default)]
    pub codex_home: Option<String>,
    pub model: String,
    #[serde(default)]
    pub model_settings: Option<ModelSettings>,
    pub sandbox: String,
    #[serde(default)]
    pub project_id: Option<String>,
    /// Pinned ACP launcher. Explicit recovery of a managed bridge failure
    /// before session creation may repin it; existing sessions retain it.
    #[serde(default)]
    pub acp: Option<AcpLaunch>,
    /// Display name of the agent that owned this task at the moment it was
    /// archived because the agent was removed. The task's `provider` and
    /// `model` already capture the LLM reference; this label keeps the
    /// archived chat readable after the agent record is gone. Null for tasks
    /// archived through the ordinary archive flow.
    #[serde(default)]
    pub archived_agent_name: Option<String>,
    #[serde(default)]
    pub agent_worktree: Option<crate::agent_worktree::AgentWorktree>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quota_resume: Option<Box<QuotaResume>>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QuotaResumePolicy {
    No,
    #[default]
    Ask,
    Always,
}

/// One interruption only. Neither prompt text nor a deadline comes from the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaResume {
    pub id: String,
    pub resets_at: Option<i64>,
    pub scheduled: bool,
    /// A native Codex quota failure on a pinned local account can wait for
    /// read-only confirmation, even when the error omits a reset time.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub verify_quota: bool,
    /// Require a matched blocked reading before accepting an allowed reading
    /// early (or without a provider ETA). Never infer this from percentages.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quota_was_blocked: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    /// Only live app-server replies use this field; older/provider messages remain unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_status: Option<String>,
    /// Codex distinguishes interim commentary from the turn's final answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    /// Authoritative, bounded completion data reported by an ACP harness.
    /// This is added only after the final assistant item for a completed turn;
    /// legacy snapshots deliberately deserialize without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response_metadata: Option<AssistantResponseMetadata>,
    pub id: String,
    pub task_id: String,
    pub role: String,
    pub text: String,
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_mcp_sender_name: Option<String>,
    #[serde(default)]
    pub sender_agent_id: Option<String>,
    #[serde(default)]
    pub collaboration_id: Option<String>,
    #[serde(default)]
    pub attachments: Vec<crate::attachments::Attachment>,
}

/// Durable, display-safe projection of an ACP prompt result. Provider result
/// payloads can include much more data than belongs in a transcript, so the
/// ACP runtime accepts only these explicitly bounded fields.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AssistantResponseMetadata {
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jev_rationale: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route_applied: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub application_error: Option<String>,
}

// `confidence` is parsed only from finite values in the inclusive 0..=1
// range before construction, and JSON snapshots cannot encode non-finite
// numbers. That preserves the `Message: Eq` snapshot contract.
impl Eq for AssistantResponseMetadata {}

/// Durable, body-free mail triage projection created only by Monitter's
/// grant-scoped MCP tool. Full message content is kept in a process-local
/// cache after an explicit user click and never enters `Snapshot`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MailBatch {
    pub id: String,
    pub message_id: String,
    pub task_id: String,
    pub source: String,
    pub account_label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_account_id: Option<String>,
    pub query_label: String,
    pub created_at: i64,
    /// Last successful projection update. Older snapshots deserialize this as
    /// zero and the UI falls back to `created_at`.
    #[serde(default)]
    pub updated_at: i64,
    /// Monotonically increasing within this task/account inbox. It also
    /// prevents a slower Jev response from overwriting a newer scheduled run.
    #[serde(default)]
    pub sync_count: u64,
    #[serde(default)]
    pub last_added: u32,
    #[serde(default)]
    pub last_updated: u32,
    #[serde(default)]
    pub last_moved_to_history: u32,
    pub classifier: MailClassifierTrace,
    pub items: Vec<MailCard>,
}

/// A task-scoped checklist maintained by the injected collaboration MCP.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkPlan {
    pub id: String,
    pub task_id: String,
    pub request_id: String,
    pub title: String,
    pub status: String,
    pub items: Vec<WorkPlanItem>,
    pub summary: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub closed_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkPlanItem {
    pub id: String,
    pub title: String,
    pub status: String,
    pub note: Option<String>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MailClassifierTrace {
    pub mode: String,
    pub provider: String,
    pub model: String,
    pub latency_ms: u64,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cost_microusd: Option<u64>,
    pub fallback_reason: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MailImportance {
    Critical,
    High,
    Normal,
    Low,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MailIntent {
    ActionRequest,
    DecisionNeeded,
    Information,
    Scheduling,
    Transactional,
    Newsletter,
    Personal,
    Other,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MailReplyState {
    Yes,
    No,
    Unclear,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MailOwner {
    Me,
    Sender,
    NamedRecipient,
    Shared,
    Unclear,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MailSuggestedAction {
    Reply,
    Review,
    Schedule,
    Delegate,
    Track,
    Archive,
    None,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MailCardState {
    #[default]
    Active,
    History,
}

/// Jev's confidence for each typed mail classification dimension.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MailClassificationMetrics {
    pub importance_confidence: u8,
    pub intent_confidence: u8,
    pub reply_confidence: u8,
    pub owner_confidence: u8,
    pub action_confidence: u8,
}

/// Noul yes-probabilities used only for the native inbox display gate.
/// These are probabilities, not Choice confidence values.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MailInboxFit {
    pub work_related: u8,
    pub requires_my_action: u8,
    pub excluded_bulk_or_automated: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MailCard {
    pub id: String,
    pub provider_message_id: String,
    pub provider_thread_id: Option<String>,
    pub from: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    pub received_at: i64,
    pub snippet: String,
    pub importance: MailImportance,
    pub importance_score: u8,
    pub intent: MailIntent,
    pub reply_required: MailReplyState,
    pub suggested_owner: MailOwner,
    pub suggested_action: MailSuggestedAction,
    /// Lowest Jev answer confidence across this card's typed dimensions.
    pub confidence: u8,
    /// Individual Jev confidences. Older persisted cards deserialize as zeroes.
    #[serde(default)]
    pub classification_metrics: MailClassificationMetrics,
    /// Absent on provisional, fallback, and older cards; none may pass the display gate.
    #[serde(default)]
    pub inbox_fit: Option<MailInboxFit>,
    pub rationale: String,
    /// Local inbox lifecycle only; this never changes Gmail state.
    #[serde(default)]
    pub state: MailCardState,
    #[serde(default)]
    pub first_seen_at: i64,
    #[serde(default)]
    pub last_seen_at: i64,
    #[serde(default)]
    pub is_new: bool,
}

/// A deliberately small, provider-neutral entry shown in the subagent visor.
/// Native Codex thread items are normalized at the backend boundary so the UI
/// never needs to understand the app-server protocol or expose raw rollouts.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SubagentTranscriptEntry {
    pub id: String,
    pub role: String,
    pub text: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Collaboration {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_selection: Option<DelegationModelSelection>,
    pub id: String,
    pub kind: String,
    pub from_agent_id: String,
    pub from_task_id: String,
    pub to_agent_id: String,
    pub to_task_id: String,
    pub text: String,
    pub request_id: String,
    pub status: String,
    pub result: Option<String>,
    pub error: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Persisted request intent and resolved selection; retries never rerun inference.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DelegationModelSelection {
    #[serde(default)]
    pub requested_title: Option<String>,
    pub requested_model: Option<String>,
    pub requested_effort: Option<String>,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub source: String,
    pub reason: String,
}

/// A compact, durable projection of either a native Codex sub-agent or a
/// Monitter-routed delegation.  It deliberately stores the latest useful
/// state separately from the diagnostic event journal, which may be compacted
/// for LAN clients.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SubagentSession {
    pub id: String,
    /// `codex` for native collaboration tools, `acp` for a native ACP
    /// `subagent_spawned` announcement (e.g. claude-agent-acp's Task tool),
    /// `collaboration` for a routed Monitter delegation.
    pub source: String,
    pub parent_task_id: String,
    #[serde(default)]
    pub parent_thread_id: Option<String>,
    #[serde(default)]
    pub collaboration_id: Option<String>,
    #[serde(default)]
    pub agent_path: Option<String>,
    #[serde(default)]
    pub agent_thread_id: Option<String>,
    #[serde(default)]
    pub prompt: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    pub status: String,
    #[serde(default)]
    pub result: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Provider-normalized delta used by both app-server and stream-json Codex
/// parsers.  Optional fields preserve facts learned from earlier events.
#[derive(Debug, Clone, Default)]
pub struct SubagentSessionUpdate {
    pub id: String,
    pub source: String,
    pub parent_task_id: String,
    pub parent_thread_id: Option<String>,
    pub collaboration_id: Option<String>,
    pub agent_path: Option<String>,
    pub agent_thread_id: Option<String>,
    pub prompt: Option<String>,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub status: Option<String>,
    pub result: Option<String>,
    pub error: Option<String>,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
}

fn terminal_subagent_status(status: &str) -> bool {
    matches!(status, "completed" | "error" | "interrupted")
}

fn subagent_status_rank(status: &str) -> u8 {
    if terminal_subagent_status(status) {
        2
    } else if status == "running" {
        1
    } else {
        0
    }
}

/// Native activity can mention the root itself (for example a peer interaction).
/// Only the owning task's exact native identity establishes that it is not a child.
fn is_codex_parent_thread(
    tasks: &[Task],
    source: &str,
    parent_task_id: &str,
    thread: Option<&str>,
) -> bool {
    source == "codex"
        && thread
            .filter(|id| !id.trim().is_empty())
            .is_some_and(|thread| {
                tasks.iter().any(|task| {
                    task.id == parent_task_id && task.native_session_id.as_deref() == Some(thread)
                })
            })
}

/// Report a newly recorded Codex child for a post-commit sibling sweep.
/// Replayed activity, other providers, and invalid root rows do not trigger work.
pub(crate) fn upsert_task_subagent_session(
    snapshot: &mut Snapshot,
    update: SubagentSessionUpdate,
    observed_at: i64,
) -> bool {
    if is_codex_parent_thread(
        &snapshot.tasks,
        &update.source,
        &update.parent_task_id,
        update.agent_thread_id.as_deref(),
    ) {
        return false;
    }
    let codex_child = update.source == "codex"
        && update
            .agent_thread_id
            .as_deref()
            .is_some_and(|id| !id.trim().is_empty());
    let previous_len = snapshot.subagent_sessions.len();
    upsert_subagent_session(&mut snapshot.subagent_sessions, update, observed_at);
    codex_child && snapshot.subagent_sessions.len() > previous_len
}

/// Repair only invalid normalized self-rows. Provider history and real children
/// remain intact; neither the task's status nor a path label proves completion.
pub(crate) fn prune_parent_subagent_sessions(snapshot: &mut Snapshot) {
    snapshot.subagent_sessions.retain(|session| {
        !is_codex_parent_thread(
            &snapshot.tasks,
            &session.source,
            &session.parent_task_id,
            session.agent_thread_id.as_deref(),
        )
    });
}

/// Upsert a native or routed sub-agent projection.  Terminal observations are
/// sticky so an out-of-order `interacted` notification cannot resurrect a
/// completed session.
pub fn upsert_subagent_session(
    sessions: &mut Vec<SubagentSession>,
    update: SubagentSessionUpdate,
    observed_at: i64,
) {
    if update.id.trim().is_empty() || update.parent_task_id.trim().is_empty() {
        return;
    }
    let status = update.status.unwrap_or_else(|| "queued".into());
    if let Some(existing) = sessions.iter_mut().find(|entry| entry.id == update.id) {
        let advances_status =
            subagent_status_rank(&status) >= subagent_status_rank(&existing.status);
        if advances_status {
            existing.status = status;
        }
        macro_rules! replace_if_some {
            ($field:ident) => {
                if update.$field.is_some() {
                    existing.$field = update.$field;
                }
            };
        }
        replace_if_some!(parent_thread_id);
        replace_if_some!(collaboration_id);
        replace_if_some!(agent_path);
        replace_if_some!(agent_thread_id);
        replace_if_some!(prompt);
        replace_if_some!(model);
        replace_if_some!(reasoning_effort);
        replace_if_some!(result);
        replace_if_some!(error);
        // Late interaction/metadata may enrich a terminal child, but cannot
        // move its terminal occurrence time forward and restart its stopwatch.
        if advances_status {
            existing.updated_at = update.updated_at.unwrap_or(observed_at);
        }
        return;
    }
    sessions.push(SubagentSession {
        id: update.id,
        source: update.source,
        parent_task_id: update.parent_task_id,
        parent_thread_id: update.parent_thread_id,
        collaboration_id: update.collaboration_id,
        agent_path: update.agent_path,
        agent_thread_id: update.agent_thread_id,
        prompt: update.prompt,
        model: update.model,
        reasoning_effort: update.reasoning_effort,
        status,
        result: update.result,
        error: update.error,
        created_at: update.created_at.unwrap_or(observed_at),
        updated_at: update.updated_at.unwrap_or(observed_at),
    });
}

/// Finalize children when the owning execution is interrupted or fails.
/// A completed Codex parent turn can still have independently running children;
/// their own native terminal observations remain authoritative on success.
pub fn finalize_subagent_sessions(
    sessions: &mut [SubagentSession],
    parent_task_id: &str,
    parent_status: &str,
    observed_at: i64,
) -> usize {
    let terminal = if parent_status == "completed" {
        "completed"
    } else {
        "interrupted"
    };
    let mut finalized = 0;
    for session in sessions.iter_mut().filter(|session| {
        session.source != "collaboration"
            && !(parent_status == "completed" && session.source == "codex")
            && session.parent_task_id == parent_task_id
            && !terminal_subagent_status(&session.status)
    }) {
        session.status = terminal.into();
        session.updated_at = observed_at;
        finalized += 1;
    }
    finalized
}

/// ACP subagents have no separately resumable thread to re-query on demand
/// (unlike Codex's `thread/read`), so their transcript is captured inline as
/// it streams and kept small; this bound matches the visor's "deliberately
/// small" projection rather than trying to be an exhaustive log.
const MAX_SUBAGENT_TRANSCRIPT_ENTRIES: usize = 200;

pub fn append_subagent_transcript_entry(
    transcripts: &mut std::collections::HashMap<
        String,
        crate::history::History<SubagentTranscriptEntry>,
    >,
    subagent_id: &str,
    entry: SubagentTranscriptEntry,
) {
    let entries = transcripts.entry(subagent_id.to_string()).or_default();
    entries.push(entry);
    if entries.len() > MAX_SUBAGENT_TRANSCRIPT_ENTRIES {
        let excess = entries.len() - MAX_SUBAGENT_TRANSCRIPT_ENTRIES;
        for _ in 0..excess {
            entries.remove(0);
        }
    }
}

pub fn default_collaboration_enabled() -> bool {
    true
}

pub fn agent_instructions(agent: &Agent, user_name: &str) -> String {
    let mut identity = format!(
        "You are acting as {}. You are an agent running inside the Monitter harness.",
        agent.name.trim()
    );
    if !user_name.trim().is_empty() {
        // Treat the display name as a quoted value, including embedded quotes.
        identity.push_str(&format!(
            " Your user is {}.",
            serde_json::json!(user_name.trim())
        ));
    }
    let mut parts = vec![crate::collaboration_mcp::PROGRESS_INSTRUCTIONS.to_string()];
    parts.push("Interface preferences can be read with interface_settings_get; inspect its returned schema before use. Change interface settings only when the user asks, using interface_settings_update with the current expected_revision for settings or appearance. Device-local updates require a running native GUI and accept one property per update; read back before retrying an uncertain result. Named custom themes use interface_theme_get/list to inspect schemas and revisions, interface_theme_capture to start from current appearance, interface_theme_update for live draft edits, and interface_theme_save/apply/rename/duplicate/delete for the library. interface_theme_disable restores base preferences; interface_theme_revert restores the previous draft. Theme writes require expected_revision and user authorization.".to_string());
    if agent.collaboration_enabled {
        parts.push(crate::collaboration_mcp::QUESTION_INSTRUCTIONS.to_string());
        parts.push(crate::collaboration_mcp::PANE_TITLE_INSTRUCTIONS.to_string());
        parts.push(crate::collaboration_mcp::OPENUI_INSTRUCTIONS.to_string());
    }
    if !agent.description.trim().is_empty() {
        parts.push(format!("Purpose: {}", agent.description.trim()));
    }
    for (name, entries) in [
        ("Expertise", &agent.expertise),
        ("Responsibilities", &agent.responsibilities),
        ("Skills", &agent.skills),
    ] {
        if !entries.is_empty() {
            parts.push(format!("{name}:\n- {}", entries.join("\n- ")));
        }
    }
    if !agent.instructions.trim().is_empty() {
        parts.push(agent.instructions.trim().into());
    }
    if parts.is_empty() {
        identity
    } else {
        format!(
            "{identity}\n\nAgent settings and instructions:\n\n{}",
            parts.join("\n\n")
        )
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RunEvent {
    pub id: String,
    pub task_id: String,
    pub kind: String,
    pub title: String,
    /// Diagnostic payloads are frequently copied when the service prepares a
    /// candidate snapshot. Share the immutable string across those clones;
    /// serde's `rc` support preserves the existing JSON string contract.
    pub detail: Arc<str>,
    pub created_at: i64,
}

#[cfg(test)]
mod run_event_tests {
    use super::{default_snapshot, RunEvent};
    use std::sync::Arc;

    #[test]
    fn detail_clone_shares_storage_and_keeps_json_string_shape() {
        let event = RunEvent {
            id: "event".into(),
            task_id: "task".into(),
            kind: "log".into(),
            title: "Diagnostic".into(),
            detail: Arc::<str>::from("payload"),
            created_at: 0,
        };
        let cloned = event.clone();
        assert!(Arc::ptr_eq(&event.detail, &cloned.detail));
        let json = serde_json::to_value(&event).expect("RunEvent should serialize");
        assert_eq!(json["detail"], "payload");
    }

    #[test]
    fn snapshot_clone_shares_event_records_and_keeps_event_json_shape() {
        let mut snapshot = default_snapshot();
        snapshot.events.push(Arc::new(RunEvent {
            id: "event".into(),
            task_id: "task".into(),
            kind: "log".into(),
            title: "Diagnostic".into(),
            detail: Arc::from("payload"),
            created_at: 0,
        }));
        let cloned = snapshot.clone();
        assert!(Arc::ptr_eq(&snapshot.events[0], &cloned.events[0]));
        let json = serde_json::to_value(&snapshot).unwrap();
        assert_eq!(json["events"][0]["detail"], "payload");
    }
}

/// Normalized, durable observation from one provider turn. `classification` is
/// either `delta` (add it once) or `cumulative` (newest snapshot wins).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RunUsageSample {
    pub sample_id: String,
    pub run_id: String,
    pub task_id: String,
    pub provider: String,
    pub configured_model: Option<String>,
    pub started_at: i64,
    pub observed_at: i64,
    pub final_sample: bool,
    pub classification: String,
    #[serde(default)]
    pub provider_turn_id: Option<String>,
    /// Authoritative adapter reset identity, when reported. Never inferred from a decrease.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counter_epoch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_request_cost: Option<crate::session_cost::CodexRequestCost>,
    pub tokens: UsageTokens,
    pub cost_usd: Option<f64>,
    pub duration_ms: Option<i64>,
    pub api_duration_ms: Option<i64>,
    pub provider_turns: Option<i64>,
    pub context: Option<UsageContext>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct UsageTokens {
    pub input: Option<i64>,
    pub output: Option<i64>,
    pub cache_read: Option<i64>,
    pub cache_write: Option<i64>,
    pub reasoning: Option<i64>,
    pub total: Option<i64>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UsageContext {
    pub used: i64,
    pub size: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RunUsageSummary {
    pub run_id: String,
    pub task_id: String,
    pub provider: String,
    pub configured_model: Option<String>,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    #[serde(rename = "final")]
    pub final_: bool,
    pub tokens: UsageTokens,
    pub cost_usd: Option<f64>,
    pub duration_ms: Option<i64>,
    pub api_duration_ms: Option<i64>,
    pub provider_turns: Option<i64>,
    pub context: Option<UsageContext>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RunUsageAggregate {
    pub provider: String,
    pub runs: i64,
    pub final_runs: i64,
    pub tokens: RequiredUsageTokens,
    pub cost_usd: Option<f64>,
    pub duration_ms: Option<i64>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct RequiredUsageTokens {
    pub input: i64,
    pub output: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub reasoning: i64,
    pub total: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AllowanceWindow {
    pub key: String,
    pub label: String,
    pub metric: String,
    pub used_percent: Option<f64>,
    pub used: Option<f64>,
    pub limit: Option<f64>,
    pub unit: String,
    pub resets_at: Option<i64>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AllowanceBalance {
    pub key: String,
    pub label: String,
    pub unit: String,
    pub remaining: Option<f64>,
    pub limit: Option<f64>,
    pub resets_at: Option<i64>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionUsageSource {
    pub provider: String,
    pub host_id: String,
    pub source: String,
    #[serde(default)]
    pub codex_home: Option<String>,
    #[serde(default)]
    pub account_label: Option<String>,
    pub state: String,
    pub plan_type: Option<String>,
    pub fetched_at: Option<i64>,
    pub stale_after: Option<i64>,
    pub last_attempt_at: i64,
    pub windows: Vec<AllowanceWindow>,
    pub balances: Vec<AllowanceBalance>,
    pub error: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UsageOverview {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_cost: Option<serde_json::Value>,
    pub generated_at: i64,
    pub captured_since: Option<i64>,
    pub subscriptions: Vec<SubscriptionUsageSource>,
    pub provider_totals: Vec<RunUsageAggregate>,
    pub recent_runs: Vec<RunUsageSummary>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChannelMessage {
    pub id: String,
    pub role: String,
    pub agent_id: Option<String>,
    pub text: String,
    pub created_at: i64,
    pub task_id: Option<String>,
    /// Older persisted rows have no attachments; empty is never serialized.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<crate::attachments::Attachment>,
}
/// Owner-visible project coordination note. Shared visitors receive a
/// separate projection that does not contain this collection.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectBoardMessage {
    pub id: String,
    pub project_id: String,
    pub task_id: Option<String>,
    pub agent_id: Option<String>,
    pub author_name: String,
    pub text: String,
    pub request_id: Option<String>,
    pub created_at: i64,
    pub sequence: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Channel {
    pub id: String,
    pub name: String,
    pub description: String,
    pub agent_ids: Vec<String>,
    pub messages: crate::history::History<ChannelMessage>,
    #[serde(default)]
    pub agent_conversation_enabled: bool,
    #[serde(default = "default_agent_conversation_turn_limit")]
    pub agent_conversation_turn_limit: u32,
    #[serde(default)]
    pub agent_conversation_turns_used: u32,
    #[serde(default)]
    pub agent_conversation_paused: bool,
}

pub fn default_agent_conversation_turn_limit() -> u32 {
    6
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QueuedMessage {
    pub id: String,
    pub task_id: String,
    pub channel_id: Option<String>,
    pub text: String,
    pub attachment_ids: Vec<String>,
    pub created_at: i64,
    pub status: String,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_mcp_sender_name: Option<String>,
    #[serde(default)]
    pub sender_agent_id: Option<String>,
    #[serde(default)]
    pub origin: Option<String>,
    /// The grant that admitted this follow-up, rechecked when it launches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) external_mcp_client_id: Option<String>,
}

/// A durable user decision requested by a harness tool. Runtime waiters are
/// intentionally kept outside the snapshot: a restarted app has no process
/// left that can safely resume an in-flight tool invocation.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalRequest {
    pub id: String,
    pub task_id: String,
    pub provider: String,
    pub run_id: String,
    pub tool: String,
    pub summary: String,
    pub detail: String,
    pub risk: String,
    pub status: String,
    pub created_at: i64,
    #[serde(default)]
    pub resolved_at: Option<i64>,
    #[serde(default)]
    pub decision: Option<String>,
    /// Whether this concrete tool action has enough stable, non-interaction
    /// input to be safely remembered.  Missing fields from older records are
    /// intentionally treated as false.
    #[serde(default)]
    pub rememberable: bool,
    /// A provider-normalized class of actions that can be approved for the
    /// lifetime of this live harness session. Session grants are runtime-only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_scope: Option<String>,
    #[serde(default)]
    pub rule_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) approval_scope: Option<crate::ApprovalScope>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<InteractionInput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response: Option<serde_json::Value>,
}

/// A user-owned, revocable exact-action approval.  The scope fingerprints are
/// persisted for matching, but the UI only needs the small descriptive fields.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalRule {
    pub id: String,
    pub agent_id: String,
    pub host_id: String,
    pub provider: String,
    pub cwd: String,
    pub tool: String,
    pub summary: String,
    pub detail: String,
    pub created_at: i64,
    #[serde(default)]
    pub last_used_at: Option<i64>,
    #[serde(default)]
    pub use_count: u64,
    /// Hash-like canonical scope data. Kept private to the app state and never
    /// treated as a provider permission grant. These are persisted (empty
    /// values are omitted and reload as empty) but stripped from UI/LAN
    /// snapshots by [`ApprovalRule::ui_projection`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub host_fingerprint: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub launcher_fingerprint: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub action_fingerprint: String,
    #[serde(default)]
    pub sandbox: String,
    /// Human-readable scope for UI clients. Derived by `ui_projection` when
    /// empty, so persisted rules need not carry it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub scope_description: String,
}

impl ApprovalRule {
    /// Short description of what this rule is scoped to, without fingerprints.
    pub fn describe_scope(&self) -> String {
        let mut parts = Vec::new();
        for part in [self.tool.as_str(), self.provider.as_str()] {
            if !part.is_empty() {
                parts.push(part.to_string());
            }
        }
        if !self.sandbox.is_empty() {
            parts.push(format!("{} sandbox", self.sandbox));
        }
        parts.join(" · ")
    }

    /// Projection safe to send to UI and LAN clients: private scope
    /// fingerprints are removed and `scope_description` is populated. The
    /// stored rule is untouched, so SQLite persistence keeps full matching data.
    pub fn ui_projection(&self) -> Self {
        let mut rule = self.clone();
        rule.host_fingerprint.clear();
        rule.launcher_fingerprint.clear();
        rule.action_fingerprint.clear();
        if rule.scope_description.is_empty() {
            rule.scope_description = rule.describe_scope();
        }
        rule
    }
}

impl ApprovalRequest {
    /// Projection safe to send to UI and LAN clients: drops the private
    /// durable approval scope (fingerprints). The stored request is untouched.
    pub fn ui_projection(&self) -> Self {
        let mut request = self.clone();
        request.approval_scope = None;
        request
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InteractionInput {
    pub kind: String,
    #[serde(default)]
    pub questions: Vec<InputQuestion>,
    #[serde(default)]
    pub schema: Option<serde_json::Value>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InputQuestion {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection_mode: Option<String>,
    pub id: String,
    pub header: String,
    pub question: String,
    #[serde(default)]
    pub is_secret: bool,
    #[serde(default)]
    pub options: Vec<InputOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InputOption {
    pub label: String,
    pub description: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// Global provider for System One routing, command advice, and decisions.
    #[serde(default)]
    pub system_one_backend: DecisionBackendKind,
    /// Global routing policy; inherit is treated as off for legacy input.
    #[serde(default = "default_system_one_routing")]
    pub system_one_routing: JevRoutingMode,
    /// Launch policy for built-in Monitter MCP tools in supported harnesses.
    #[serde(default = "default_auto_approve_monitter_mcp")]
    pub auto_approve_monitter_mcp: bool,
    /// Opt-in project coordination board. Off for existing installations.
    #[serde(default)]
    pub project_board_enabled: bool,
    /// Optional for older settings writers; absent is disabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_agent_pane_renames: Option<bool>,
    /// Optional default guidance supplied to agents about project-board coordination.
    #[serde(default)]
    pub board_guidance_text: Option<String>,
    #[serde(default)]
    pub user_name: String,
    #[serde(default = "default_terminal_font_size")]
    pub terminal_font_size: u8,
    #[serde(default = "default_chat_font_size")]
    pub chat_font_size: u8,
    #[serde(default = "default_interface_font_size")]
    pub interface_font_size: u8,
    #[serde(default = "default_font_weight")]
    pub interface_font_weight: u16,
    #[serde(default = "default_font_weight")]
    pub chat_font_weight: u16,
    #[serde(default = "default_font_weight")]
    pub terminal_font_weight: u16,
    #[serde(default = "default_chat_line_height")]
    pub chat_line_height: f64,
    #[serde(default = "default_terminal_line_height")]
    pub terminal_line_height: f64,
    #[serde(default)]
    pub terminal_font: String,
    #[serde(default)]
    pub chat_font: String,
    #[serde(default)]
    pub interface_font: String,
    #[serde(default = "default_window_surface")]
    pub window_surface: String,
    #[serde(default = "default_window_transparency")]
    pub window_transparency: u8,
    pub accent: String,
    pub theme: String,
    #[serde(default = "default_interface_scale")]
    pub interface_scale: u8,
    #[serde(default = "default_show_tool_activity")]
    pub show_tool_activity: bool,
    #[serde(default = "default_show_reasoning_summaries")]
    pub show_reasoning_summaries: bool,
    #[serde(default)]
    pub tint_user_messages: bool,
    #[serde(default)]
    pub compress_tool_calls: bool,
    #[serde(default)]
    pub send_with_enter: bool,
    #[serde(default = "default_sidebar_view")]
    pub sidebar_view: String,
    #[serde(default = "default_show_active_pane_border")]
    pub show_active_pane_border: bool,
    #[serde(default = "default_active_pane_border_width")]
    pub active_pane_border_width: u8,
    #[serde(default = "default_dim_inactive_panes")]
    pub dim_inactive_panes: bool,
    #[serde(default = "default_inactive_pane_opacity")]
    pub inactive_pane_opacity: f64,
    #[serde(default)]
    pub focus_follows_mouse: bool,
    #[serde(default = "default_busy_message_mode")]
    pub busy_message_mode: String,
    #[serde(default = "default_shortcut_mode")]
    pub shortcut_mode: String,
    #[serde(default = "default_show_tab_close_buttons")]
    pub show_tab_close_buttons: bool,
    #[serde(default)]
    pub auto_hide_tabs: bool,
    #[serde(default = "default_tab_style")]
    pub tab_style: String,
    #[serde(default = "default_interface_density")]
    pub interface_density: String,
    #[serde(default = "default_activity_animation")]
    pub activity_animation: String,
    /// Vertical share of the pane that the working animation occupies, in percent.
    #[serde(default = "default_activity_animation_extent")]
    pub activity_animation_extent: u8,
    /// Native macOS composer recognition engine. Remote owner voice stays on Whisper.
    #[serde(default = "default_voice_transcription_engine")]
    pub voice_transcription_engine: String,
}
fn default_system_one_routing() -> JevRoutingMode { JevRoutingMode::Off }

impl Eq for Settings {}
fn default_auto_approve_monitter_mcp() -> bool {
    true
}
fn default_terminal_font_size() -> u8 {
    14
}
pub fn default_shortcut_mode() -> String {
    "standard".into()
}
fn default_show_tab_close_buttons() -> bool {
    true
}
fn default_tab_style() -> String {
    "classic".into()
}
fn default_interface_density() -> String {
    "normal".into()
}
fn default_activity_animation() -> String {
    "sparkles".into()
}
fn default_activity_animation_extent() -> u8 {
    20
}
fn default_voice_transcription_engine() -> String {
    "whisper".into()
}
fn default_window_surface() -> String {
    "opaque".into()
}
fn default_window_transparency() -> u8 {
    18
}
fn default_chat_font_size() -> u8 {
    13
}
fn default_interface_font_size() -> u8 {
    14
}
fn default_font_weight() -> u16 {
    400
}
fn default_chat_line_height() -> f64 {
    1.65
}
fn default_terminal_line_height() -> f64 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectWorkspace {
    pub host_id: String,
    pub cwd: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ProjectIdeaStatus {
    #[default]
    Open,
    InPlan,
    Done,
    Dropped,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectIdeaActor {
    pub kind: String,
    pub id: Option<String>,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectIdeaEdit {
    pub edited_at: i64,
    pub edited_by: ProjectIdeaActor,
    pub title: String,
    pub markdown: String,
    pub status: ProjectIdeaStatus,
    #[serde(default)]
    pub tags: Vec<String>,
}

fn unknown_idea_author() -> String {
    "unknown".into()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectIdea {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub markdown: String,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(default = "unknown_idea_author")]
    pub author_kind: String,
    #[serde(default)]
    pub author_id: Option<String>,
    #[serde(default)]
    pub author_name: Option<String>,
    #[serde(default)]
    pub updated_by: Option<ProjectIdeaActor>,
    #[serde(default)]
    pub status: ProjectIdeaStatus,
    #[serde(default)]
    pub source_task_id: Option<String>,
    #[serde(default)]
    pub history: Vec<ProjectIdeaEdit>,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    #[serde(default)]
    pub build_management_enabled: bool,
    #[serde(default)]
    pub agent_worktrees_enabled: bool,
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(default = "default_project_icon")]
    pub icon: String,
    #[serde(default = "default_project_color")]
    pub color: String,
    #[serde(default)]
    pub workspaces: Vec<ProjectWorkspace>,
    /// Optional project-specific board guidance; empty values inherit Settings.
    #[serde(default)]
    pub board_guidance_text: Option<String>,
    #[serde(default)]
    pub ideas: Vec<ProjectIdea>,
    #[serde(default)]
    pub ideas_revision: u64,
}

fn default_project_icon() -> String {
    "folder".into()
}
fn default_project_color() -> String {
    "#3f9d6a".into()
}

fn default_interface_scale() -> u8 {
    125
}

fn default_show_tool_activity() -> bool {
    true
}

fn default_show_reasoning_summaries() -> bool {
    true
}

fn default_sidebar_view() -> String {
    "standard".into()
}
fn default_show_active_pane_border() -> bool {
    true
}
fn default_active_pane_border_width() -> u8 {
    1
}
fn default_dim_inactive_panes() -> bool {
    true
}
fn default_inactive_pane_opacity() -> f64 {
    0.6
}
fn default_busy_message_mode() -> String {
    "queue".into()
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub hosts: Vec<Host>,
    pub agents: Vec<Agent>,
    pub tasks: Vec<Task>,
    pub messages: crate::history::History<Message>,
    /// Body-free, owner-facing mail cards. Shared-visitor projection omits
    /// this field explicitly; full bodies are never stored here.
    #[serde(default)]
    pub mail_batches: Vec<MailBatch>,
    #[serde(default)]
    pub work_plans: Vec<WorkPlan>,
    #[serde(default)]
    pub build_requests: Vec<BuildRequest>,
    #[serde(default)]
    pub build_runs: Vec<BuildRun>,
    /// Event records are immutable after insertion. Sharing their allocation
    /// keeps a candidate Snapshot clone from duplicating every historical
    /// event on an ordinary streaming update; serde retains the same JSON
    /// array-of-event-records shape.
    pub events: crate::history::History<Arc<RunEvent>>,
    pub channels: Vec<Channel>,
    #[serde(default)]
    pub project_board_messages: Vec<ProjectBoardMessage>,
    #[serde(default)]
    pub projects: Vec<Project>,
    pub settings: Settings,
    #[serde(default)]
    pub collaborations: Vec<Collaboration>,
    /// Durable user-facing projection of native and routed sub-agent work.
    /// Missing in older state files means no sessions have been captured yet.
    #[serde(default)]
    pub subagent_sessions: Vec<SubagentSession>,
    /// Inline-captured transcript for sources with no re-queryable native
    /// thread (currently `acp`), keyed by `SubagentSession.id`. Codex and
    /// `collaboration` sessions never populate this; their transcript is
    /// fetched live or read from the child task's own messages.
    #[serde(default)]
    pub subagent_transcripts:
        std::collections::HashMap<String, crate::history::History<SubagentTranscriptEntry>>,
    #[serde(default)]
    pub queued_messages: Vec<QueuedMessage>,
    #[serde(default)]
    pub approval_requests: Vec<ApprovalRequest>,
    #[serde(default)]
    pub approval_rules: Vec<ApprovalRule>,
    /// In-process scheduled agent runs. See `CONTRACT.md` and
    /// `scheduler.rs` for the full property set. Empty in older
    /// state files; `#[serde(default)]` keeps the projection
    /// forward-compatible.
    #[serde(default)]
    pub schedules: Vec<Schedule>,
    /// Native age-based chat retention, absent in older snapshots.
    #[serde(default)]
    pub chat_archive_rules: Vec<crate::auto_archive::ChatArchiveRule>,
    #[serde(default)]
    pub schedule_runs: Vec<ScheduleRun>,
    /// Task IDs created by `throwaway` schedule fires. The scheduler
    /// cleanup pass uses this list to find finished throwaway tasks,
    /// write their Markdown report, and delete or archive them.
    /// Persisted so cleanup survives restarts; an empty list means
    /// no throwaway work is pending.
    #[serde(default)]
    pub pending_throwaway_task_ids: Vec<String>,
}

/// Three execution modes a schedule can pick. Each maps to a
/// different relationship between the schedule and the task it
/// produces.
///
/// - `PersistentThread` reuses one task per schedule; every fire
///   appends a user message into the same task. Conversation history
///   carries across fires.
/// - `NewThreadPerFire` creates a brand-new task for every fire and
///   leaves it as a standalone chat in the sidebar.
/// - `Throwaway` creates a task per fire, captures a Markdown report
///   under the task folder on success, then deletes the task. On
///   failure the task is auto-archived so it remains inspectable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleMode {
    PersistentThread,
    NewThreadPerFire,
    Throwaway,
}

impl ScheduleMode {
    pub fn stored(self) -> &'static str {
        match self {
            Self::PersistentThread => "persistent_thread",
            Self::NewThreadPerFire => "new_thread_per_fire",
            Self::Throwaway => "throwaway",
        }
    }

    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "persistent_thread" => Ok(Self::PersistentThread),
            "new_thread_per_fire" => Ok(Self::NewThreadPerFire),
            "throwaway" => Ok(Self::Throwaway),
            other => Err(format!(
                "Unknown schedule mode '{other}'. Use 'persistent_thread', 'new_thread_per_fire', or 'throwaway'."
            )),
        }
    }
}

/// Behaviour when a tick arrives while the previous fire is still
/// running. `persistent_thread` schedules default to `Queue`; the
/// other two modes force `Skip` because queuing makes no sense for
/// an ephemeral task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlapPolicy {
    /// Drop the tick and record a `missed: true` event in the run
    /// log.
    Skip,
    /// Queue a follow-up message in the existing task so the agent
    /// picks it up the moment it finishes. Only valid for
    /// `persistent_thread` schedules.
    Queue,
}

impl OverlapPolicy {
    pub fn stored(self) -> &'static str {
        match self {
            Self::Skip => "skip",
            Self::Queue => "queue",
        }
    }

    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "skip" => Ok(Self::Skip),
            "queue" => Ok(Self::Queue),
            other => Err(format!(
                "Unknown overlap policy '{other}'. Use 'skip' or 'queue'."
            )),
        }
    }
}

/// A persisted schedule row. Empty `id` means create; non-empty
/// means upsert. `next_fire_at_ms` is runtime-only and not persisted
/// — the scheduler loop recomputes it from `frequency` + `tz` after
/// every state recovery.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    pub id: String,
    pub title: String,
    /// Agent ID the schedule dispatches to. Must reference a
    /// non-internal agent from the same snapshot.
    pub agent_id: String,
    /// Prompt text sent to the agent on each fire. v1 has no token
    /// interpolation; the agent itself does the substitution.
    pub prompt: String,
    /// 5-field standard cron expression, e.g. `*/15 * * * *`.
    pub frequency: String,
    /// Timezone: `host` means use the OS local zone (`chrono::Local`);
    /// otherwise an IANA name like `Australia/Sydney`.
    pub tz: String,
    pub mode: ScheduleMode,
    /// Overlap behaviour. Forced to `Skip` for non-persistent modes
    /// at validation time.
    #[serde(default = "default_overlap_policy")]
    pub overlap_policy: OverlapPolicy,
    /// `None` disables auto-pause. A number pauses the schedule
    /// after that many consecutive failed runs. The counter resets
    /// on the first successful fire.
    #[serde(default)]
    pub max_consecutive_failures: Option<u32>,
    /// `enabled: false` is the user-visible "paused" state. The
    /// scheduler loop skips disabled schedules entirely.
    #[serde(default = "default_schedule_enabled")]
    pub enabled: bool,
    /// Bookkeeping surfaced in the run log. Not the next fire; the
    /// scheduler recomputes that from `frequency` + `tz` after every
    /// state recovery.
    #[serde(default)]
    pub last_fire_at_ms: Option<i64>,
    #[serde(default)]
    pub consecutive_failures: u32,
    pub created_at: i64,
    pub updated_at: i64,
}

fn default_overlap_policy() -> OverlapPolicy {
    OverlapPolicy::Queue
}

fn default_schedule_enabled() -> bool {
    true
}

/// A single fire of a schedule. Every fire produces exactly one row —
/// success, failure, skipped, or missed. Surfaced in the schedule
/// list and in the activity feed as `RunEvent.kind: "schedule"`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleRun {
    pub id: String,
    pub schedule_id: String,
    pub fired_at_ms: i64,
    pub mode: ScheduleMode,
    /// `None` if the dispatch was skipped (overlap) or missed (task
    /// could not be created). Otherwise the produced task id.
    pub task_id: Option<String>,
    pub status: ScheduleRunStatus,
    pub finished_at_ms: Option<i64>,
    /// Short, human-readable summary suitable for an activity row.
    pub summary: String,
    /// Optional error detail when `status` is `error`.
    #[serde(default)]
    pub error: Option<String>,
    /// `true` when the loop decided to fire but the previous fire
    /// was still running and the schedule's overlap policy is
    /// `skip`.
    #[serde(default)]
    pub skipped_overlap: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleRunStatus {
    /// Fire succeeded — message was sent, throwaway run wrote its
    /// report.
    Succeeded,
    /// Fire failed at dispatch or harness level.
    Error,
    /// Tick arrived while previous fire was still running and
    /// overlap policy is `skip`.
    Skipped,
    /// Schedule was disabled or deleted before the loop could pick
    /// up the tick.
    Missed,
}

impl ScheduleRunStatus {
    pub fn stored(self) -> &'static str {
        match self {
            Self::Succeeded => "succeeded",
            Self::Error => "error",
            Self::Skipped => "skipped",
            Self::Missed => "missed",
        }
    }

    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "succeeded" => Ok(Self::Succeeded),
            "error" => Ok(Self::Error),
            "skipped" => Ok(Self::Skipped),
            "missed" => Ok(Self::Missed),
            other => Err(format!("Unknown schedule run status '{other}'.")),
        }
    }
}

/// Rebuild or refresh routed delegation entries while opening legacy state or
/// after collaboration routing mutates its authoritative records. Native
/// sessions have no collaboration counterpart and are left untouched.
pub fn sync_collaboration_subagent_sessions(snapshot: &mut Snapshot) {
    let updates = snapshot
        .collaborations
        .iter()
        .filter(|item| item.kind == "delegation")
        .map(|item| SubagentSessionUpdate {
            id: format!("collaboration:{}", item.id),
            source: "collaboration".into(),
            parent_task_id: item.from_task_id.clone(),
            parent_thread_id: None,
            collaboration_id: Some(item.id.clone()),
            agent_path: None,
            agent_thread_id: None,
            prompt: Some(item.text.clone()),
            model: snapshot
                .tasks
                .iter()
                .find(|task| task.id == item.to_task_id)
                .and_then(|task| (!task.model.is_empty()).then(|| task.model.clone())),
            reasoning_effort: snapshot
                .tasks
                .iter()
                .find(|task| task.id == item.to_task_id)
                .and_then(|task| task.model_settings.as_ref())
                .and_then(|settings| settings.reasoning_effort.clone()),
            status: Some(item.status.clone()),
            result: item.result.clone(),
            error: item.error.clone(),
            created_at: Some(item.created_at),
            updated_at: Some(item.updated_at),
        })
        .collect::<Vec<_>>();
    for update in updates {
        upsert_subagent_session(&mut snapshot.subagent_sessions, update, now());
    }
}
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTaskInput {
    pub agent_id: String,
    pub title: String,
    pub native_session_id: Option<String>,
    pub parent_task_id: Option<String>,
    pub channel_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub model_settings: Option<ModelSettings>,
    #[serde(default)]
    pub sandbox: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffTaskInput {
    pub source_task_id: String,
    pub agent_id: String,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForkTaskInput {
    pub source_task_id: String,
    pub through_message_id: String,
    pub agent_id: String,
    #[serde(default)]
    pub model_settings: Option<ModelSettings>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModelSettings {
    pub model: String,
    pub reasoning_effort: Option<String>,
    pub fast_mode: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelCatalogTarget {
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub codex_home: Option<String>,
    /// Bypass the short-lived host catalog cache. This is useful after an
    /// operator changes provider authentication or the harness configuration.
    #[serde(default)]
    pub refresh: bool,
    /// Return the unfiltered catalog (agent editor). Curation metadata is
    /// always attached when the target resolves to an agent.
    #[serde(default)]
    pub include_hidden: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReasoningEffortOption {
    pub id: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogModel {
    pub id: String,
    pub name: String,
    pub description: String,
    pub reasoning_efforts: Vec<ReasoningEffortOption>,
    pub default_effort: Option<String>,
    pub supports_fast: bool,
    pub fast_description: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelCatalogCurrent {
    pub model: String,
    pub reasoning_effort: Option<String>,
    pub fast_mode: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelCatalog {
    pub models: Vec<CatalogModel>,
    pub current: ModelCatalogCurrent,
    pub source: String,
    pub warning: Option<String>,
}
#[derive(Debug, Clone, Serialize)]
pub struct ProbeResult {
    pub ok: bool,
    pub versions: HashMap<String, String>,
    pub message: String,
}
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmokeResult {
    pub ok: bool,
    pub task_id: String,
    pub native_session_id: Option<String>,
    pub final_status: String,
    pub output_count: usize,
    pub persisted: bool,
    pub last_assistant_text: Option<String>,
    pub message: String,
}

pub fn home() -> String {
    std::env::var("HOME").unwrap_or_else(|_| "/".into())
}
pub fn valid_sandbox(v: &str) -> bool {
    matches!(v, "read-only" | "workspace-write")
}

pub fn valid_sandbox_for_provider(provider: &str, sandbox: &str) -> bool {
    match provider {
        "codex" => valid_sandbox(sandbox) || sandbox == "yolo",
        "claude" => sandbox == "harness-configured" || sandbox == "yolo",
        "opencode" | "hermes" => sandbox == "harness-configured",
        "acp" => sandbox == "harness-configured" || sandbox == "yolo",
        _ => false,
    }
}

pub fn known_provider(provider: &str) -> bool {
    matches!(provider, "codex" | "claude" | "opencode" | "hermes" | "acp")
}

/// True when the provider carries per-turn model/sandbox overrides on the wire
/// so the next `turn/start` (or equivalent) reflects the latest task snapshot.
/// Currently only the Codex app-server does — other harnesses bake launch
/// flags into the resident process and need a restart to apply changes.
pub fn supports_live_model_change(provider: &str) -> bool {
    provider == "codex"
}

pub fn default_snapshot() -> Snapshot {
    let host_id = id();
    let agent_id = id();
    let cwd = home();
    Snapshot {
        hosts: vec![Host {
            id: host_id.clone(),
            name: "This Mac".into(),
            kind: "local".into(),
            address: "localhost".into(),
            user: String::new(),
            port: 0,
            identity_file: String::new(),
            default_cwd: cwd.clone(),
            codex_path: String::new(),
            claude_path: String::new(),
            opencode_path: String::new(),
            hermes_path: String::new(),
        }],
        agents: vec![Agent {
            id: agent_id,
            name: "Codex".into(),
            description: "Local Codex CLI".into(),
            instructions: String::new(),
            provider: "codex".into(),
            model: String::new(),
            host_id,
            cwd,
            codex_home: None,
            color: "#3f9d6a".into(),
            sandbox: "read-only".into(),
            avatar: None,
            expertise: vec![],
            responsibilities: vec![],
            skills: vec![],
            collaboration_enabled: true,
            terminal_execution_enabled: false,
            auto_resume_after_quota_exhaustions: None,
            jev_routing: JevRoutingMode::Inherit,
            jev_model_tiers: JevModelTiers::default(),
            jev_decisions_enabled: false,
            decision_backend: DecisionBackendSelection::default(),
            acp: None,
            internal: false,
            model_curation: None,
        }],
        tasks: vec![],
        messages: Default::default(),
        mail_batches: vec![],
        work_plans: vec![],
        build_requests: vec![],
        build_runs: vec![],
        events: Default::default(),
        channels: vec![],
        project_board_messages: vec![],
        projects: vec![],
        collaborations: vec![],
        subagent_sessions: vec![],
        subagent_transcripts: std::collections::HashMap::new(),
        queued_messages: vec![],
        approval_requests: vec![],
        approval_rules: vec![],
        schedules: vec![],
        chat_archive_rules: vec![],
        schedule_runs: vec![],
        pending_throwaway_task_ids: vec![],
        settings: Settings {
            system_one_backend: DecisionBackendKind::default(),
            system_one_routing: JevRoutingMode::Off,
            auto_approve_monitter_mcp: true,
            project_board_enabled: false,
            allow_agent_pane_renames: Some(false),
            board_guidance_text: None,
            user_name: String::new(),
            terminal_font_size: default_terminal_font_size(),
            chat_font_size: default_chat_font_size(),
            interface_font_size: default_interface_font_size(),
            interface_font_weight: default_font_weight(),
            chat_font_weight: default_font_weight(),
            terminal_font_weight: default_font_weight(),
            chat_line_height: default_chat_line_height(),
            terminal_line_height: default_terminal_line_height(),
            terminal_font: String::new(),
            chat_font: String::new(),
            interface_font: String::new(),
            window_surface: default_window_surface(),
            window_transparency: default_window_transparency(),
            accent: "#3f9d6a".into(),
            theme: "system".into(),
            interface_scale: default_interface_scale(),
            show_tool_activity: default_show_tool_activity(),
            show_reasoning_summaries: default_show_reasoning_summaries(),
            tint_user_messages: false,
            compress_tool_calls: false,
            send_with_enter: false,
            sidebar_view: default_sidebar_view(),
            show_active_pane_border: default_show_active_pane_border(),
            active_pane_border_width: default_active_pane_border_width(),
            dim_inactive_panes: default_dim_inactive_panes(),
            inactive_pane_opacity: default_inactive_pane_opacity(),
            focus_follows_mouse: false,
            busy_message_mode: default_busy_message_mode(),
            shortcut_mode: default_shortcut_mode(),
            show_tab_close_buttons: default_show_tab_close_buttons(),
            auto_hide_tabs: false,
            tab_style: default_tab_style(),
            interface_density: default_interface_density(),
            activity_animation: default_activity_animation(),
            activity_animation_extent: default_activity_animation_extent(),
            voice_transcription_engine: default_voice_transcription_engine(),
        },
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn monitter_mcp_auto_approval_defaults_on_and_preserves_opt_out() {
        let mut settings = serde_json::to_value(super::default_snapshot().settings).unwrap();
        assert_eq!(settings["autoApproveMonitterMcp"], true);
        settings
            .as_object_mut()
            .unwrap()
            .remove("autoApproveMonitterMcp");
        let migrated: super::Settings = serde_json::from_value(settings.clone()).unwrap();
        assert!(migrated.auto_approve_monitter_mcp);
        settings["autoApproveMonitterMcp"] = serde_json::json!(false);
        let disabled: super::Settings = serde_json::from_value(settings).unwrap();
        assert!(!disabled.auto_approve_monitter_mcp);
        assert_eq!(
            serde_json::to_value(disabled).unwrap()["autoApproveMonitterMcp"],
            false
        );
    }
    use super::*;

    #[test]
    fn acp_launch_requires_bounded_shell_free_argv_data() {
        assert!(valid_acp_launch(&AcpLaunch {
            command: "agent-acp".into(),
            args: vec!["--stdio".into()],
        }));
        assert!(!valid_acp_launch(&AcpLaunch {
            command: " ".into(),
            args: vec![],
        }));
        assert!(!valid_acp_launch(&AcpLaunch {
            command: "agent\0acp".into(),
            args: vec![],
        }));
    }

    #[test]
    fn old_settings_deserialize_with_appearance_defaults() {
        let settings: Settings =
            serde_json::from_str(r##"{"accent":"#3f9d6a","theme":"system"}"##).unwrap();

        assert!(settings.user_name.is_empty());
        assert_eq!(settings.board_guidance_text, None);
        assert_eq!(settings.voice_transcription_engine, "whisper");
        assert_eq!(settings.interface_scale, 125);
        assert_eq!(settings.window_surface, "opaque");
        assert_eq!(settings.chat_line_height, 1.65);
        assert_eq!(settings.terminal_line_height, 1.0);
        assert!(settings.show_tool_activity);
        assert!(settings.show_reasoning_summaries);
        assert!(!settings.send_with_enter);
        assert!(!settings.tint_user_messages);
        assert!(!settings.compress_tool_calls);
        assert_eq!(settings.sidebar_view, "standard");
        assert!(settings.show_active_pane_border);
        assert_eq!(settings.active_pane_border_width, 1);
        assert_eq!(settings.shortcut_mode, "standard");
        assert!(settings.show_tab_close_buttons);
        assert_eq!(settings.tab_style, "classic");
        assert_eq!(settings.interface_density, "normal");
        assert_eq!(settings.activity_animation, "sparkles");
        assert_eq!(settings.activity_animation_extent, 20);
    }

    #[test]
    fn settings_serialize_new_appearance_fields_in_camel_case() {
        let value = serde_json::to_value(default_snapshot().settings).unwrap();

        assert_eq!(value["userName"], "");
        assert_eq!(value["boardGuidanceText"], serde_json::Value::Null);
        assert_eq!(value["interfaceScale"], 125);
        assert_eq!(value["windowSurface"], "opaque");
        assert_eq!(value["chatLineHeight"], 1.65);
        assert_eq!(value["terminalLineHeight"], 1.0);
        assert_eq!(value["showToolActivity"], true);
        assert_eq!(value["showReasoningSummaries"], true);
        assert_eq!(value["sendWithEnter"], false);
        assert_eq!(value["tintUserMessages"], false);
        assert_eq!(value["compressToolCalls"], false);
        assert_eq!(value["sidebarView"], "standard");
        assert_eq!(value["showActivePaneBorder"], true);
        assert_eq!(value["activePaneBorderWidth"], 1);
        assert_eq!(value["shortcutMode"], "standard");
        assert_eq!(value["showTabCloseButtons"], true);
        assert_eq!(value["tabStyle"], "classic");
        assert_eq!(value["interfaceDensity"], "normal");
        assert_eq!(value["activityAnimation"], "sparkles");
    }

    #[test]
    fn profile_name_round_trips_and_is_quoted_without_guessing_a_default() {
        let mut snapshot = default_snapshot();
        snapshot.settings.user_name = "Álex \"Al\"".into();
        let value = serde_json::to_value(&snapshot.settings).unwrap();
        assert_eq!(value["userName"], "Álex \"Al\"");
        assert_eq!(
            serde_json::from_value::<Settings>(value).unwrap(),
            snapshot.settings
        );

        let agent = &mut snapshot.agents[0];
        agent.name = "Claudine".into();
        agent.description.clear();
        agent.expertise.clear();
        agent.responsibilities.clear();
        agent.skills.clear();
        agent.instructions.clear();
        let identity =
            "You are acting as Claudine. You are an agent running inside the Monitter harness.";
        assert!(agent_instructions(agent, "").starts_with(identity));
        assert!(
            agent_instructions(agent, "").contains(crate::collaboration_mcp::PROGRESS_INSTRUCTIONS)
        );
        assert!(agent_instructions(agent, "").contains("interface_settings_get"));
        assert!(agent_instructions(agent, "").contains("expected_revision"));
        assert!(agent_instructions(agent, "  ").starts_with(identity));
        assert!(agent_instructions(agent, &snapshot.settings.user_name)
            .starts_with(&format!("{identity} Your user is \"Álex \\\"Al\\\"\".")));
    }

    #[test]
    fn tab_style_round_trips_through_settings_json() {
        let mut settings = default_snapshot().settings;
        settings.tab_style = "modern".into();
        let serialized = serde_json::to_string(&settings).unwrap();
        assert!(serialized.contains("\"tabStyle\":\"modern\""));
        assert_eq!(
            serde_json::from_str::<Settings>(&serialized).unwrap(),
            settings
        );
    }

    #[test]
    fn interface_density_round_trips_through_settings_json() {
        let mut settings = default_snapshot().settings;
        settings.interface_density = "tight".into();
        let serialized = serde_json::to_string(&settings).unwrap();
        assert!(serialized.contains("\"interfaceDensity\":\"tight\""));
        assert_eq!(
            serde_json::from_str::<Settings>(&serialized).unwrap(),
            settings
        );
    }

    #[test]
    fn activity_animation_round_trips_through_settings_json() {
        let mut settings = default_snapshot().settings;
        settings.activity_animation = "matrix".into();
        let serialized = serde_json::to_string(&settings).unwrap();
        assert!(serialized.contains("\"activityAnimation\":\"matrix\""));
        assert_eq!(
            serde_json::from_str::<Settings>(&serialized).unwrap(),
            settings
        );
    }

    #[test]
    fn activity_animation_extent_round_trips_and_defaults_for_older_snapshots() {
        let mut settings = default_snapshot().settings;
        settings.activity_animation_extent = 65;
        let serialized = serde_json::to_string(&settings).unwrap();
        assert!(serialized.contains("\"activityAnimationExtent\":65"));
        assert_eq!(
            serde_json::from_str::<Settings>(&serialized).unwrap(),
            settings
        );

        let older: Settings =
            serde_json::from_str(r##"{"accent":"#3f9d6a","theme":"dark"}"##).unwrap();
        assert_eq!(older.activity_animation_extent, 20);
    }

    #[test]
    fn settings_round_trip_preserves_disabled_display_toggles() {
        let settings: Settings = serde_json::from_str(
            r##"{"accent":"#3f9d6a","theme":"dark","interfaceScale":125,"showToolActivity":false,"showReasoningSummaries":false,"sendWithEnter":true,"tintUserMessages":true,"compressToolCalls":true}"##,
        )
        .unwrap();

        let restored: Settings =
            serde_json::from_value(serde_json::to_value(&settings).unwrap()).unwrap();
        assert_eq!(restored, settings);
        assert!(!restored.show_tool_activity);
        assert!(!restored.show_reasoning_summaries);
        assert!(restored.send_with_enter);
        assert!(restored.tint_user_messages);
        assert!(restored.compress_tool_calls);
    }

    #[test]
    fn yolo_is_limited_to_providers_with_a_documented_bypass() {
        assert!(valid_sandbox_for_provider("codex", "yolo"));
        assert!(valid_sandbox_for_provider("claude", "yolo"));
        assert!(valid_sandbox_for_provider("acp", "yolo"));
        assert!(!valid_sandbox_for_provider("opencode", "yolo"));
        assert!(!valid_sandbox_for_provider("hermes", "yolo"));
    }

    #[test]
    fn old_agent_defaults_to_no_avatar_and_round_trips_data_url() {
        let mut agent: Agent = serde_json::from_value(serde_json::json!({
            "id":"a", "name":"Agent", "description":"", "instructions":"", "provider":"codex",
            "model":"", "hostId":"h", "cwd":"/tmp", "color":"#000", "sandbox":"read-only"
        }))
        .unwrap();
        assert_eq!(agent.avatar, None);
        agent.avatar = Some("data:image/png;base64,iVBORw0KGgo=".into());
        let value = serde_json::to_value(&agent).unwrap();
        assert_eq!(value["avatar"], "data:image/png;base64,iVBORw0KGgo=");
        assert_eq!(serde_json::from_value::<Agent>(value).unwrap(), agent);
    }
}
#[cfg(test)]
mod task_migration_tests {
    use super::*;
    #[test]
    fn old_task_defaults_to_unarchived() {
        let task: Task = serde_json::from_value(serde_json::json!({
            "id":"t", "agentId":"a", "title":"x", "nativeSessionId":null, "status":"idle", "createdAt":1, "updatedAt":1, "parentTaskId":null, "channelId":null, "hostId":"h", "cwd":"/tmp", "provider":"codex", "model":"", "sandbox":"read-only"
        })).unwrap();
        assert!(!task.archived);
        assert_eq!(task.project_id, None);
        assert_eq!(task.model_settings, None);
    }

    #[test]
    fn old_snapshot_defaults_projects_and_sidebar_view() {
        let snapshot: Snapshot = serde_json::from_value(serde_json::json!({
            "hosts": [], "agents": [], "tasks": [], "messages": [], "events": [], "channels": [],
            "settings": {"accent":"#3f9d6a", "theme":"system"}
        }))
        .unwrap();
        assert!(snapshot.projects.is_empty());
        assert_eq!(snapshot.settings.sidebar_view, "standard");
        assert!(snapshot.settings.show_active_pane_border);
        assert_eq!(snapshot.settings.active_pane_border_width, 1);
        assert!(snapshot.settings.dim_inactive_panes);
        assert_eq!(snapshot.settings.inactive_pane_opacity, 0.6);
        assert!(!snapshot.settings.focus_follows_mouse);
        assert!(snapshot.settings.terminal_font.is_empty());
        assert!(snapshot.settings.chat_font.is_empty());
        assert!(snapshot.settings.interface_font.is_empty());
        assert_eq!(snapshot.settings.terminal_font_size, 14);
        assert_eq!(snapshot.settings.chat_font_size, 13);
        assert_eq!(snapshot.settings.interface_font_size, 14);
        assert_eq!(snapshot.settings.interface_font_weight, 400);
        assert_eq!(snapshot.settings.chat_font_weight, 400);
        assert_eq!(snapshot.settings.terminal_font_weight, 400);
        assert!(snapshot.approval_requests.is_empty());
        assert!(snapshot.subagent_sessions.is_empty());
    }

    #[test]
    fn terminal_subagent_projection_is_not_resurrected_by_late_activity() {
        let mut sessions = vec![];
        let mut completed = SubagentSessionUpdate {
            id: "codex:child".into(),
            source: "codex".into(),
            parent_task_id: "parent".into(),
            status: Some("completed".into()),
            result: Some("done".into()),
            ..Default::default()
        };
        upsert_subagent_session(&mut sessions, completed.clone(), 10);
        completed.status = Some("running".into());
        completed.agent_path = Some("/root/child".into());
        completed.result = None;
        upsert_subagent_session(&mut sessions, completed, 11);
        assert_eq!(sessions[0].updated_at, 10);
        assert_eq!(sessions[0].status, "completed");
        assert_eq!(sessions[0].result.as_deref(), Some("done"));
        assert_eq!(sessions[0].agent_path.as_deref(), Some("/root/child"));

        let queued = SubagentSessionUpdate {
            id: "codex:child".into(),
            source: "codex".into(),
            parent_task_id: "parent".into(),
            status: Some("queued".into()),
            ..Default::default()
        };
        upsert_subagent_session(&mut sessions, queued, 12);
        assert_eq!(sessions[0].status, "completed");
        assert_eq!(sessions[0].updated_at, 10);
        upsert_subagent_session(
            &mut sessions,
            SubagentSessionUpdate {
                id: "codex:child".into(),
                source: "codex".into(),
                parent_task_id: "parent".into(),
                status: Some("error".into()),
                error: Some("Corrected terminal error".into()),
                updated_at: Some(9),
                ..Default::default()
            },
            13,
        );
        assert_eq!(sessions[0].status, "error");
        assert_eq!(sessions[0].updated_at, 9);
        assert_eq!(
            sessions[0].error.as_deref(),
            Some("Corrected terminal error")
        );
    }

    #[test]
    fn native_children_survive_parent_completion_but_follow_interruption() {
        let mut sessions = vec![
            SubagentSession {
                id: "codex:running".into(),
                source: "codex".into(),
                parent_task_id: "parent".into(),
                parent_thread_id: None,
                collaboration_id: None,
                agent_path: None,
                agent_thread_id: Some("running".into()),
                prompt: None,
                model: None,
                reasoning_effort: None,
                status: "running".into(),
                result: None,
                error: None,
                created_at: 1,
                updated_at: 1,
            },
            SubagentSession {
                id: "codex:done".into(),
                source: "codex".into(),
                parent_task_id: "parent".into(),
                parent_thread_id: None,
                collaboration_id: None,
                agent_path: None,
                agent_thread_id: Some("done".into()),
                prompt: None,
                model: None,
                reasoning_effort: None,
                status: "completed".into(),
                result: Some("kept".into()),
                error: None,
                created_at: 1,
                updated_at: 2,
            },
        ];

        assert_eq!(
            finalize_subagent_sessions(&mut sessions, "parent", "completed", 9),
            0
        );
        assert_eq!(sessions[0].status, "running");
        assert_eq!(sessions[0].updated_at, 1);
        assert_eq!(sessions[1].status, "completed");
        assert_eq!(sessions[1].result.as_deref(), Some("kept"));

        assert_eq!(
            finalize_subagent_sessions(&mut sessions, "parent", "interrupted", 10),
            1
        );
        assert_eq!(sessions[0].status, "interrupted");
        assert_eq!(sessions[0].updated_at, 10);
        assert_eq!(sessions[1].status, "completed");
        assert_eq!(sessions[1].result.as_deref(), Some("kept"));

        sessions.push(SubagentSession {
            id: "collaboration:still-live".into(),
            source: "collaboration".into(),
            parent_task_id: "parent".into(),
            parent_thread_id: None,
            collaboration_id: Some("still-live".into()),
            agent_path: None,
            agent_thread_id: None,
            prompt: None,
            model: None,
            reasoning_effort: None,
            status: "running".into(),
            result: None,
            error: None,
            created_at: 1,
            updated_at: 1,
        });
        assert_eq!(
            finalize_subagent_sessions(&mut sessions, "parent", "completed", 11),
            0
        );
        assert_eq!(sessions[2].status, "running");
    }

    #[test]
    fn routed_delegation_has_the_same_durable_session_projection() {
        let mut snapshot = default_snapshot();
        snapshot.collaborations.push(Collaboration {
            model_selection: None,
            id: "delegation-1".into(),
            kind: "delegation".into(),
            from_agent_id: "parent-agent".into(),
            from_task_id: "parent-task".into(),
            to_agent_id: "child-agent".into(),
            to_task_id: "child-task".into(),
            text: "inspect this".into(),
            request_id: "request-1".into(),
            status: "completed".into(),
            result: Some("finished".into()),
            error: None,
            created_at: 1,
            updated_at: 2,
        });
        sync_collaboration_subagent_sessions(&mut snapshot);
        let session = &snapshot.subagent_sessions[0];
        assert_eq!(session.id, "collaboration:delegation-1");
        assert_eq!(session.source, "collaboration");
        assert_eq!(session.parent_task_id, "parent-task");
        assert_eq!(session.result.as_deref(), Some("finished"));
        assert_eq!(
            serde_json::to_value(&snapshot).unwrap()["subagentSessions"][0]["collaborationId"],
            "delegation-1"
        );
    }

    #[test]
    fn legacy_agents_do_not_receive_host_terminal_authority() {
        let mut value = serde_json::to_value(&default_snapshot().agents[0]).unwrap();
        value
            .as_object_mut()
            .unwrap()
            .remove("terminalExecutionEnabled");
        let agent: Agent = serde_json::from_value(value).unwrap();
        assert!(!agent.terminal_execution_enabled);
        assert!(!default_snapshot().agents[0].terminal_execution_enabled);
    }

    #[test]
    fn approval_rule_persists_fingerprints_but_ui_projection_strips_them() {
        let rule = ApprovalRule {
            id: "r".into(),
            agent_id: "a".into(),
            host_id: "h".into(),
            provider: "codex".into(),
            cwd: "/w".into(),
            tool: "Shell".into(),
            summary: "s".into(),
            detail: "d".into(),
            created_at: 1,
            last_used_at: None,
            use_count: 0,
            host_fingerprint: "hf".into(),
            launcher_fingerprint: "lf".into(),
            action_fingerprint: "af".into(),
            sandbox: "workspace".into(),
            scope_description: String::new(),
        };
        let stored: ApprovalRule =
            serde_json::from_value(serde_json::to_value(&rule).unwrap()).unwrap();
        assert_eq!(stored, rule);
        let ui = serde_json::to_value(rule.ui_projection()).unwrap();
        assert!(ui.get("hostFingerprint").is_none());
        assert!(ui.get("launcherFingerprint").is_none());
        assert!(ui.get("actionFingerprint").is_none());
        assert_eq!(ui["scopeDescription"], "Shell · codex · workspace sandbox");
        assert_eq!(rule.host_fingerprint, "hf");
    }

    #[test]
    fn approval_request_ui_projection_drops_scope_and_old_channel_messages_load() {
        let mut request: ApprovalRequest = serde_json::from_value(serde_json::json!({
            "id":"a","taskId":"t","provider":"codex","runId":"r","tool":"x","summary":"x",
            "detail":"x","risk":"x","status":"pending","createdAt":0
        }))
        .unwrap();
        request.approval_scope = Some(crate::ApprovalScope {
            agent_id: "a".into(),
            host_id: "h".into(),
            provider: "codex".into(),
            cwd: "/w".into(),
            sandbox: "s".into(),
            host_fingerprint: "hf".into(),
            launcher_fingerprint: "lf".into(),
            action_fingerprint: "af".into(),
        });
        let restored: ApprovalRequest =
            serde_json::from_value(serde_json::to_value(&request).unwrap()).unwrap();
        assert_eq!(restored, request);
        assert!(request.ui_projection().approval_scope.is_none());
        let message: ChannelMessage = serde_json::from_value(serde_json::json!({
            "id":"m","role":"user","agentId":null,"text":"hi","createdAt":1,"taskId":null
        }))
        .unwrap();
        assert!(message.attachments.is_empty());
        assert!(serde_json::to_value(&message).unwrap().get("attachments").is_none());
    }

    #[test]
    fn old_messages_default_to_no_attachments() {
        let message: Message = serde_json::from_value(serde_json::json!({
            "id":"m", "taskId":"t", "role":"user", "text":"hello", "createdAt":1
        }))
        .unwrap();
        assert!(message.attachments.is_empty());
    }

    #[test]
    fn task_from_agent_uses_explicit_working_folder() {
        let snapshot = default_snapshot();
        let task = task_from_agent(
            &snapshot.agents[0],
            &CreateTaskInput {
                agent_id: snapshot.agents[0].id.clone(),
                title: "Task".into(),
                native_session_id: None,
                parent_task_id: None,
                channel_id: None,
                project_id: None,
                cwd: Some("/chosen/folder".into()),
                model_settings: None,
                sandbox: None,
            },
        );
        assert_eq!(task.cwd, "/chosen/folder");
    }

    #[test]
    fn legacy_agent_and_task_without_codex_home_deserialize() {
        let agent: Agent = serde_json::from_value(serde_json::json!({
            "id":"a", "name":"Codex", "description":"", "instructions":"",
            "provider":"codex", "model":"", "hostId":"h", "cwd":"/tmp",
            "color":"#000", "sandbox":"read-only"
        }))
        .unwrap();
        let task: Task = serde_json::from_value(serde_json::json!({
            "id":"t", "agentId":"a", "title":"Legacy", "nativeSessionId":null,
            "status":"idle", "createdAt":1, "updatedAt":1, "parentTaskId":null,
            "channelId":null, "hostId":"h", "cwd":"/tmp", "provider":"codex",
            "model":"", "sandbox":"read-only", "projectId":null
        }))
        .unwrap();
        assert_eq!(agent.codex_home, None);
        assert_eq!(agent.jev_routing, JevRoutingMode::Inherit);
        assert_eq!(agent.jev_model_tiers, JevModelTiers::default());
        assert!(!agent.jev_decisions_enabled);
        assert_eq!(agent.decision_backend, DecisionBackendSelection::Inherit);
        let mut opted_in = agent.clone();
        opted_in.jev_decisions_enabled = true;
        opted_in.decision_backend = DecisionBackendSelection::Laya;
        let value = serde_json::to_value(&opted_in).unwrap();
        assert_eq!(value["jevDecisionsEnabled"], true);
        assert_eq!(value["decisionBackend"], "laya");
        let restored = serde_json::from_value::<Agent>(value).unwrap();
        assert!(restored.jev_decisions_enabled);
        assert_eq!(restored.decision_backend, DecisionBackendSelection::Laya);
        assert_eq!(task.codex_home, None);
    }

    #[test]
    fn old_projects_default_to_folder_icon_and_accent_colour() {
        let project: Project =
            serde_json::from_str(r##"{"id":"p","name":"Project","description":""}"##).unwrap();
        assert_eq!(project.icon, "folder");
        assert_eq!(project.color, "#3f9d6a");
        assert_eq!(project.board_guidance_text, None);
        assert!(project.ideas.is_empty());
        assert_eq!(project.ideas_revision, 0);
    }

    #[test]
    fn projects_and_task_links_round_trip_in_camel_case() {
        let mut snapshot = default_snapshot();
        let project_id = "project-1".to_string();
        snapshot.projects.push(Project {
            build_management_enabled: false,
            agent_worktrees_enabled: false,
            id: project_id.clone(),
            name: "Project".into(),
            description: "Description".into(),
            icon: "folder".into(),
            color: "#3f9d6a".into(),
            workspaces: vec![ProjectWorkspace {
                host_id: snapshot.hosts[0].id.clone(),
                cwd: "/workspace".into(),
            }],
            board_guidance_text: Some("Coordinate through the board.".into()),
            ideas: vec![],
            ideas_revision: 0,
        });
        snapshot.tasks.push(task_from_agent(
            &snapshot.agents[0],
            &CreateTaskInput {
                agent_id: snapshot.agents[0].id.clone(),
                title: "Task".into(),
                native_session_id: None,
                parent_task_id: None,
                channel_id: None,
                project_id: Some(project_id),
                cwd: None,
                model_settings: None,
                sandbox: None,
            },
        ));
        let value = serde_json::to_value(&snapshot).unwrap();
        assert_eq!(
            value["projects"][0]["workspaces"][0]["hostId"],
            snapshot.hosts[0].id
        );
        assert_eq!(
            value["projects"][0]["boardGuidanceText"],
            "Coordinate through the board."
        );
        assert_eq!(value["tasks"][0]["projectId"], "project-1");
        let restored: Snapshot = serde_json::from_value(value).unwrap();
        assert_eq!(restored, snapshot);
    }

    #[test]
    fn legacy_messages_omit_response_metadata_and_new_values_use_camel_case() {
        let mut message: Message = serde_json::from_value(serde_json::json!({
            "id":"message", "taskId":"task", "role":"assistant", "text":"reply",
            "createdAt":1, "attachments":[]
        }))
        .unwrap();
        assert_eq!(message.response_metadata, None);
        message.response_metadata = Some(AssistantResponseMetadata {
            model: "mona".into(),
            input_tokens: 10,
            output_tokens: 5,
            jev_rationale: None,
            requested_model: None,
            requested_effort: None,
            confidence: None,
            route_applied: None,
            application_error: None,
        });
        let value = serde_json::to_value(message).unwrap();
        assert_eq!(value["responseMetadata"]["inputTokens"], 10);
        assert_eq!(value["responseMetadata"]["outputTokens"], 5);
    }
}

pub fn task_from_agent(agent: &Agent, input: &CreateTaskInput) -> Task {
    let time = now();
    Task {
        id: id(),
        agent_id: agent.id.clone(),
        title: input.title.trim().into(),
        native_session_id: input.native_session_id.clone(),
        status: "idle".into(),
        archived: false,
        pinned: false,
        created_at: time,
        updated_at: time,
        parent_task_id: input.parent_task_id.clone(),
        channel_id: input.channel_id.clone(),
        host_id: agent.host_id.clone(),
        cwd: input.cwd.clone().unwrap_or_else(|| agent.cwd.clone()),
        provider: agent.provider.clone(),
        codex_home: None,
        model: input
            .model_settings
            .as_ref()
            .map(|settings| settings.model.clone())
            .unwrap_or_else(|| agent.model.clone()),
        model_settings: input.model_settings.clone(),
        sandbox: input
            .sandbox
            .clone()
            .unwrap_or_else(|| agent.sandbox.clone()),
        project_id: input.project_id.clone(),
        acp: (agent.provider == "acp")
            .then(|| agent.acp.clone())
            .flatten(),
        quota_resume: None,
        archived_agent_name: None,
        agent_worktree: None,
    }
}

impl crate::history::HistoryRecord for Message {
    fn id(&self) -> &str {
        &self.id
    }
    fn scope_id(&self) -> Option<&str> {
        Some(&self.task_id)
    }
}
impl crate::history::HistoryRecord for RunEvent {
    fn id(&self) -> &str {
        &self.id
    }
    fn scope_id(&self) -> Option<&str> {
        Some(&self.task_id)
    }
}
impl crate::history::HistoryRecord for RunUsageSample {
    fn id(&self) -> &str {
        &self.sample_id
    }
    fn scope_id(&self) -> Option<&str> {
        Some(&self.task_id)
    }
}

impl crate::history::HistoryRecord for ChannelMessage {
    fn id(&self) -> &str {
        &self.id
    }
    fn scope_id(&self) -> Option<&str> {
        self.task_id.as_deref()
    }
}
impl crate::history::HistoryRecord for SubagentTranscriptEntry {
    fn id(&self) -> &str {
        &self.id
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BuildRequest {
    pub id: String,
    pub project_id: String,
    pub task_id: String,
    pub agent_id: String,
    pub host_id: String,
    pub request_id: String,
    pub title: String,
    pub command: String,
    pub cwd: String,
    pub target_key: String,
    pub status: String,
    pub build_run_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BuildRun {
    pub id: String,
    pub project_id: String,
    pub owner_task_id: String,
    pub host_id: String,
    pub request_ids: Vec<String>,
    pub command: String,
    pub cwd: String,
    pub target_key: String,
    pub status: String,
    pub summary: String,
    pub exit_code: Option<i32>,
    pub created_at: i64,
    pub updated_at: i64,
    pub lease_expires_at: i64,
}

#[cfg(test)]
mod model_curation_tests {
    use super::*;

    fn catalog(ids: &[&str], current: &str) -> ModelCatalog {
        ModelCatalog {
            models: ids
                .iter()
                .map(|id| CatalogModel {
                    id: id.to_string(),
                    name: id.to_string(),
                    description: format!("{id} description"),
                    reasoning_efforts: vec![],
                    default_effort: None,
                    supports_fast: false,
                    fast_description: None,
                })
                .collect(),
            current: ModelCatalogCurrent { model: current.into(), reasoning_effort: None, fast_mode: None },
            source: "test".into(),
            warning: None,
        }
    }
    fn pref(scope: &str, id: &str, enabled: bool, note: Option<&str>) -> ModelCurationEntry {
        ModelCurationEntry { scope: scope.into(), model_id: id.into(), enabled, note: note.map(str::to_string) }
    }
    fn ids(c: &ModelCatalog) -> Vec<&str> {
        c.models.iter().map(|m| m.id.as_str()).collect()
    }

    #[test]
    fn older_profiles_keep_the_full_catalog() {
        let mut c = catalog(&["a", "b"], "a");
        let view = apply_model_curation(&mut c, &[], "s", false);
        assert_eq!(ids(&c), ["a", "b"]);
        assert_eq!(view.hidden_count, 0);
        assert!(view.entries.iter().all(|e| e.enabled && e.note.is_none()));
    }

    #[test]
    fn two_agents_sharing_a_provider_keep_independent_choices() {
        let one = vec![pref("s", "b", false, None), pref("s", "a", true, Some("Design concepting"))];
        let two = vec![pref("s", "a", false, None), pref("s", "b", true, Some("Design implementation"))];
        let (mut c1, mut c2) = (catalog(&["a", "b"], ""), catalog(&["a", "b"], ""));
        let v1 = apply_model_curation(&mut c1, &one, "s", false);
        let v2 = apply_model_curation(&mut c2, &two, "s", false);
        assert_eq!(ids(&c1), ["a"]);
        assert_eq!(ids(&c2), ["b"]);
        assert_eq!(v1.entries[0].note.as_deref(), Some("Design concepting"));
        assert_eq!(v2.entries[1].note.as_deref(), Some("Design implementation"));
    }

    #[test]
    fn hidden_active_selection_is_preserved_and_flagged() {
        let mut c = catalog(&["a", "b"], "b");
        let view = apply_model_curation(&mut c, &[pref("s", "b", false, None)], "s", false);
        assert_eq!(ids(&c), ["a", "b"]);
        assert!(view.current_hidden && !view.all_hidden);
    }

    #[test]
    fn empty_enabled_list_keeps_only_active_and_warns() {
        let prefs = [pref("s", "a", false, None), pref("s", "b", false, None)];
        let mut c = catalog(&["a", "b"], "a");
        let view = apply_model_curation(&mut c, &prefs, "s", false);
        assert_eq!(ids(&c), ["a"]);
        assert!(view.all_hidden && c.warning.is_some());
        let mut none_selected = catalog(&["a", "b"], "");
        apply_model_curation(&mut none_selected, &prefs, "s", false);
        assert!(none_selected.models.is_empty());
    }

    #[test]
    fn include_hidden_returns_everything_for_the_editor() {
        let mut c = catalog(&["a", "b"], "a");
        let view = apply_model_curation(&mut c, &[pref("s", "b", false, None)], "s", true);
        assert_eq!(ids(&c), ["a", "b"]);
        assert!(!view.entries[1].enabled);
    }

    #[test]
    fn removed_models_keep_inert_preferences_and_reappear_intact() {
        let prefs = [pref("s", "b", true, Some("Review")), pref("s", "c", false, None)];
        let mut gone = catalog(&["a"], "");
        let view = apply_model_curation(&mut gone, &prefs, "s", false);
        assert_eq!(view.entries.len(), 1);
        let mut back = catalog(&["a", "b", "c"], "");
        let view = apply_model_curation(&mut back, &prefs, "s", false);
        assert_eq!(ids(&back), ["a", "b"]);
        assert_eq!(view.entries[1].note.as_deref(), Some("Review"));
    }

    #[test]
    fn provider_or_account_switch_is_isolated_by_scope() {
        let prefs = [pref("codex|h|/one", "a", false, Some("x"))];
        let mut c = catalog(&["a", "b"], "");
        let view = apply_model_curation(&mut c, &prefs, "codex|h|/two", false);
        assert_eq!(ids(&c), ["a", "b"]);
        assert!(view.entries[0].note.is_none());
        let mut a = default_snapshot().agents.remove(0);
        let before = curation_scope(&a);
        a.codex_home = Some("/two".into());
        assert_ne!(before, curation_scope(&a));
        a.provider = "claude".into();
        assert!(curation_scope(&a).starts_with("claude|"));
    }

    #[test]
    fn normalize_drops_defaults_trims_notes_and_bounds_length() {
        let out = normalize_curation(vec![
            pref("s", "a", true, Some("  ")),
            pref("s", "b", true, Some(" Design   work ")),
            pref("s", "b", false, Some("Later")),
        ])
        .unwrap();
        assert_eq!(out, vec![pref("s", "b", false, Some("Later"))]);
        let long = "x".repeat(MAX_CURATION_NOTE_CHARS + 1);
        assert!(normalize_curation(vec![pref("s", "a", true, Some(&long))]).is_err());
        assert!(normalize_curation(vec![pref("", "a", false, None)]).is_err());
    }
}
