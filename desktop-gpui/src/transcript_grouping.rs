//! Pure semantic projection over a chronological native transcript.
//!
//! The native renderer holds a flat [`TimelineRow`] sequence in `transcript.rs`.
//! This module re-derives a grouped view — message / activity / reasoning-group /
//! tool-group / process-group / approval — that mirrors the Svelte
//! `ConversationActivityItem` shape. Group identity uses the **first retained
//! event id**, which keeps virtual-list keys stable across live updates,
//! pagination, and journal resets.
//!
//! The projection never invents activity or model cost facts: blank reasoning
//! (no `reasoningSummary`) is filtered out, transport-artifact activities are
//! dropped, and approval rows are emitted only when the request is resolved.
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

use super::TimelineRow;

/// User-cancellation title used by the native cancellation path. Kept here so
/// the projection can short-circuit stale status titles without recomputing the
/// public surface each render.
pub const CANCELLATION_EVENT_TITLE: &str = "You cancelled this run.";

fn field(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn field_opt<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn as_record(value: &Value) -> Option<&serde_json::Map<String, Value>> {
    value.as_object()
}

trait EventTitle {
    fn title(&self) -> Option<&str>;
}
impl EventTitle for Value {
    fn title(&self) -> Option<&str> {
        self.get("title").and_then(Value::as_str)
    }
}

fn parse_detail(detail: &str) -> Option<Value> {
    ParsedDetail::parse(detail).into_value()
}

#[cfg(test)]
thread_local! {
    static DETAIL_PARSES: std::cell::Cell<usize> = std::cell::Cell::new(0);
}

/// One decode of an event `detail` string.
#[derive(Debug, Default)]
struct ParsedDetail {
    /// The trimmed detail string was empty.
    blank: bool,
    /// Single-layer decode, as used by reasoning summaries.
    first: Option<Value>,
    /// Decode of the transport layers; only set when `first` is a JSON string.
    unboxed: Option<Value>,
}

impl ParsedDetail {
    fn parse(detail: &str) -> Self {
        #[cfg(test)]
        DETAIL_PARSES.with(|count| count.set(count.get() + 1));
        let trimmed = detail.trim();
        if trimmed.is_empty() {
            return Self { blank: true, ..Self::default() };
        }
        let first = serde_json::from_str::<Value>(trimmed).ok();
        // Some harness adapters retain the provider payload as a JSON string
        // inside the event JSON. Unwrap up to 2 transport layers so the
        // projection can recognise the activity type.
        let unboxed = match &first {
            Some(Value::String(boxed)) => unbox_detail(boxed, 2),
            _ => None,
        };
        Self { blank: false, first, unboxed }
    }

    fn from_value(value: Value) -> Self {
        Self { blank: false, first: Some(value), unboxed: None }
    }

    /// The payload after transport layers have been removed.
    fn value(&self) -> Option<&Value> {
        match &self.first {
            Some(Value::String(_)) => self.unboxed.as_ref(),
            other => other.as_ref(),
        }
    }

    fn into_value(self) -> Option<Value> {
        match self.first {
            Some(Value::String(_)) => self.unboxed,
            other => other,
        }
    }
}

fn unbox_detail(boxed: &str, layers: usize) -> Option<Value> {
    let mut current = boxed.trim().to_owned();
    for _ in 0..layers {
        if current.is_empty() {
            return None;
        }
        match serde_json::from_str::<Value>(&current) {
            Ok(Value::String(next)) => current = next.trim().to_owned(),
            Ok(value) => return Some(value),
            Err(_) => return None,
        }
    }
    None
}

/// Per-projection-pass memo so every event `detail` is decoded at most once.
/// Each entry retains its event `Rc`, so a keyed address cannot be reused by
/// another allocation (or mutated in place) while the cache is alive.
#[derive(Default)]
struct DetailCache {
    entries: RefCell<HashMap<*const Value, (Rc<Value>, Rc<ParsedDetail>)>>,
}

impl DetailCache {
    fn get(&self, event: &Rc<Value>) -> Rc<ParsedDetail> {
        let key = Rc::as_ptr(event);
        if let Some((_, parsed)) = self.entries.borrow().get(&key) {
            return parsed.clone();
        }
        let detail = field_opt(event, "detail").unwrap_or_default();
        let parsed = Rc::new(ParsedDetail::parse(detail));
        self.insert(event, parsed.clone());
        parsed
    }

    fn insert(&self, event: &Rc<Value>, parsed: Rc<ParsedDetail>) {
        self.entries
            .borrow_mut()
            .insert(Rc::as_ptr(event), (event.clone(), parsed));
    }

    /// Carry a decode over to a rewritten row whose `detail` is unchanged.
    fn alias(&self, source: &Rc<Value>, target: &Rc<Value>) {
        let parsed = self.get(source);
        self.insert(target, parsed);
    }

    fn is_context_compaction(&self, event: &Rc<Value>) -> bool {
        has_compaction_title(event) || is_compaction_detail(self.get(event).value())
    }

    fn compaction_id(&self, event: &Rc<Value>) -> Option<String> {
        context_compaction_id_with_detail(event, self.get(event).value())
    }

    fn compaction_turn(&self, event: &Rc<Value>) -> Option<String> {
        context_compaction_turn_with_detail(self.get(event).value())
    }

    fn compaction_phase(&self, event: &Rc<Value>) -> Option<String> {
        context_compaction_phase_with_detail(self.get(event).value())
    }

    fn acp_update(&self, event: &Rc<Value>) -> Option<Value> {
        acp_update_with_detail(self.get(event).value())
    }

    fn tool_identity(&self, event: &Rc<Value>) -> String {
        tool_identity_with_detail(event, self.get(event).value())
    }
}

/// Native collaboration items are kept distinct from Monitter-routed delegations.
/// Both `collabAgentToolCall` and `subAgentActivity` are recognised by Codex.
#[derive(Clone, Debug, PartialEq)]
pub struct NativeSubagentActivity {
    pub kind: &'static str,
    pub id: String,
    pub action: String,
    pub phase: String,
    pub agent_path: Option<String>,
    pub agent_thread_id: Option<String>,
    pub receiver_thread_ids: Vec<String>,
    pub prompt: Option<String>,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
}

fn native_subagent_activity(
    event: &Rc<Value>,
    details: &DetailCache,
) -> Option<NativeSubagentActivity> {
    let kind = field(event, "kind");
    if kind != "tool" && kind != "subagent" {
        return None;
    }
    let detail = details.get(event);
    let parsed = detail.value()?;
    let record = as_record(parsed)?;
    let activity = match record.get("activity").and_then(as_record) {
        Some(activity) => Value::Object(activity.clone()),
        None => parsed.clone(),
    };
    let activity_record = match as_record(&activity) {
        Some(record) => record,
        None => return None,
    };
    let kind = match activity_record.get("type").and_then(Value::as_str) {
        Some("collabAgentToolCall") => "collabAgentToolCall",
        Some("subAgentActivity") => "subAgentActivity",
        Some(_) => {
            if activity_record.contains_key("agentThreadId")
                || activity_record.contains_key("agent_thread_id")
            {
                "subAgentActivity"
            } else {
                return None;
            }
        }
        None => return None,
    };
    let id = field(&activity, "id");
    let id = if id.is_empty() {
        field(event, "id")
    } else {
        id
    };
    let action = field(&activity, "tool");
    let action = if action.is_empty() {
        field(&activity, "kind")
    } else {
        action
    };
    let phase = field(&activity, "status");
    let agent_path = field_opt(&activity, "agentPath").map(str::to_owned);
    let agent_thread_id = field_opt(&activity, "agentThreadId")
        .or_else(|| field_opt(&activity, "agent_thread_id"))
        .map(str::to_owned);
    let receivers = activity_record
        .get("receiverThreadIds")
        .or_else(|| activity_record.get("receiver_thread_ids"));
    let receiver_thread_ids = match receivers.and_then(Value::as_array) {
        Some(values) => values
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        None => Vec::new(),
    };
    let prompt = field_opt(&activity, "prompt")
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let model = field_opt(&activity, "model")
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let reasoning_effort = field_opt(&activity, "reasoningEffort")
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    Some(NativeSubagentActivity {
        kind,
        id,
        action,
        phase,
        agent_path,
        agent_thread_id,
        receiver_thread_ids,
        prompt,
        model,
        reasoning_effort,
    })
}

fn acp_update(event: &Value) -> Option<Value> {
    acp_update_with_detail(parse_detail(&field(event, "detail")).as_ref())
}

fn acp_update_with_detail(parsed: Option<&Value>) -> Option<Value> {
    let record = as_record(parsed?)?;
    let update = record.get("update")?.clone();
    let update_record = as_record(&update)?;
    let session_update = update_record
        .get("sessionUpdate")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if matches!(session_update, "tool_call" | "tool_call_update" | "plan") {
        Some(update)
    } else {
        None
    }
}

fn tool_identity(event: &Value) -> String {
    tool_identity_with_detail(event, parse_detail(&field(event, "detail")).as_ref())
}

fn tool_identity_with_detail(event: &Value, parsed: Option<&Value>) -> String {
    if let Some(update) = acp_update_with_detail(parsed) {
        if let Some(record) = as_record(&update) {
            let session_update = record
                .get("sessionUpdate")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if session_update == "plan" {
                return "plan".to_owned();
            }
            let acp_kind = record
                .get("kind")
                .and_then(Value::as_str)
                .map(normalize_tool_label);
            if let Some(kind) = acp_kind {
                return kind;
            }
            if let Some(title) = record
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                return title.to_lowercase();
            }
            return "tool".to_owned();
        }
    }
    let title = normalize_tool_label(event.title().unwrap_or_default());
    let title_lower = title.trim().to_lowercase();
    let specific = !matches!(
        title_lower.as_str(),
        "tool activity" | "acp tool activity" | "tool result" | "tool" | "tool_result" | ""
    );
    if let Some(detail) = parsed {
        if let Some(record) = as_record(detail) {
            if let Some(kind) = record.get("type").and_then(Value::as_str) {
                let kind = normalize_tool_label(kind);
                if matches!(
                    kind.as_str(),
                    "command_execution" | "web_search" | "file_change"
                ) {
                    return kind;
                }
            }
            if specific {
                return title_lower;
            }
            if let Some(tool) = record.get("tool").and_then(Value::as_str) {
                let tool = tool.trim();
                if !tool.is_empty() {
                    return normalize_tool_label(tool);
                }
            }
        }
    } else if specific {
        return title_lower;
    }
    if specific {
        title_lower
    } else {
        format!("event:{}", field(event, "id"))
    }
}

fn normalize_tool_label(value: &str) -> String {
    let trimmed = value.trim().to_lowercase();
    let collapsed = trimmed.replace(['-', '_', ' '], "");
    match collapsed.as_str() {
        "websearch" => "web_search".to_owned(),
        "commandexecution" | "runcommand" => "command_execution".to_owned(),
        "filechange" => "file_change".to_owned(),
        _ => trimmed,
    }
}

/// A family is the connector or tool namespace preceding the method. Two tool
/// calls share a family when their identity and provider stay constant; family
/// survives transient thinking rows in the same turn.
fn tool_family(identity: &str) -> String {
    if let Some(captures) = connector_capture(identity) {
        return captures;
    }
    if let Some((family, _)) = identity.split_once(['.', '/']).and_then(|(family, rest)| {
        if !rest.is_empty() {
            Some((family, rest))
        } else {
            None
        }
    }) {
        return family.to_owned();
    }
    identity.to_owned()
}

fn connector_capture(identity: &str) -> Option<String> {
    let stripped = identity.strip_prefix("mcp__").unwrap_or(identity);
    let mut parts = stripped.split("__");
    let first = parts.next()?;
    if first.is_empty() {
        return None;
    }
    let second = parts.next()?;
    if second.is_empty() {
        return None;
    }
    Some(first.to_owned())
}

fn is_shell_activity(event: &Value) -> bool {
    let identity = tool_identity(event);
    if matches!(
        identity.as_str(),
        "command_execution"
            | "bash"
            | "shell"
            | "shell_command"
            | "exec_command"
            | "functions.exec_command"
    ) {
        return true;
    }
    let title = field(event, "title");
    let trimmed = title.trim();
    if let Some(rest) = trimmed
        .strip_prefix('/')
        .and_then(|rest| rest.split_whitespace().next())
    {
        let leaf = rest.rsplit('/').next().unwrap_or(rest);
        let lower = leaf.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "bash" | "zsh" | "fish" | "ksh" | "dash" | "sh"
        ) {
            return true;
        }
    }
    let lower = trimmed.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "bash" | "zsh" | "fish" | "ksh" | "dash" | "sh"
    ) || lower.starts_with("bash ")
        || lower.starts_with("zsh ")
        || lower.starts_with("fish ")
        || lower.starts_with("ksh ")
        || lower.starts_with("dash ")
        || lower.starts_with("sh ")
}

fn normalize_compaction_label(value: &str) -> String {
    value
        .chars()
        .filter(|ch| !ch.is_whitespace() && *ch != '_' && *ch != '-')
        .flat_map(|ch| ch.to_lowercase())
        .collect()
}

fn context_compaction_id(event: &Value) -> Option<String> {
    context_compaction_id_with_detail(event, parse_detail(&field(event, "detail")).as_ref())
}

fn context_compaction_id_with_detail(event: &Value, detail: Option<&Value>) -> Option<String> {
    let type_label = detail
        .and_then(|value| as_record(value).and_then(|record| record.get("type")))
        .and_then(Value::as_str)
        .map(normalize_compaction_label)
        .unwrap_or_else(|| normalize_compaction_label(&field(event, "title")));
    if type_label != "contextcompaction" {
        return None;
    }
    let id = detail
        .and_then(|value| as_record(value))
        .and_then(|record| record.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())?;
    Some(id.to_owned())
}

fn context_compaction_turn(event: &Value) -> Option<String> {
    context_compaction_turn_with_detail(parse_detail(&field(event, "detail")).as_ref())
}

fn context_compaction_turn_with_detail(detail: Option<&Value>) -> Option<String> {
    detail
        .and_then(|detail| detail["monitterTurnId"].as_str().map(str::to_owned))
        .filter(|turn| !turn.trim().is_empty())
}

fn context_compaction_phase(event: &Value) -> Option<String> {
    context_compaction_phase_with_detail(parse_detail(&field(event, "detail")).as_ref())
}

fn context_compaction_phase_with_detail(detail: Option<&Value>) -> Option<String> {
    detail.and_then(|detail| detail["monitterPhase"].as_str().map(str::to_owned))
}

/// Person and peer user inputs may start/steer a run. Local system notices
/// and finished local answers are conservative boundaries too: the UI has no
/// authoritative active-turn DTO. Peer result/output notices do not start turns.
pub(crate) fn context_compaction_boundary_at(message: &Value) -> Option<i64> {
    let local = field(message, "senderAgentId").is_empty()
        && field(message, "collaborationId").is_empty();
    (field(message, "role") == "user"
        || (local && field(message, "role") == "system")
        || (local && field(message, "role") == "assistant"
            && field(message, "phase") == "final_answer"
            && field(message, "streamStatus") != "streaming"))
        .then(|| message["createdAt"].as_i64()).flatten()
}

pub(crate) fn is_context_compaction(event: &Value) -> bool {
    has_compaction_title(event)
        || is_compaction_detail(parse_detail(&field(event, "detail")).as_ref())
}

fn has_compaction_title(event: &Value) -> bool {
    normalize_compaction_label(&field(event, "title")) == "contextcompaction"
}

fn is_compaction_detail(detail: Option<&Value>) -> bool {
    detail
        .and_then(|value| as_record(value))
        .and_then(|record| record.get("type"))
        .and_then(Value::as_str)
        .map(normalize_compaction_label)
        .map(|label| label == "contextcompaction")
        .unwrap_or(false)
}

/// Explicit provider lifecycle, independent of a task later becoming idle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ContextCompaction {
    pub active: bool,
    pub completed: bool,
    pub duration_ms: Option<i64>,
}

pub(crate) fn context_compaction(events: &[Value], running: bool) -> Option<ContextCompaction> {
    let first = events.first()?;
    if !events.iter().all(is_context_compaction) { return None; }
    let identity = context_compaction_id(first);
    let same_identity = identity.is_some() && events.iter().all(|event|
        field(event, "taskId") == field(first, "taskId")
            && context_compaction_id(event) == identity
            && context_compaction_turn(event) == context_compaction_turn(first));
    let phase = context_compaction_phase;
    let completed = events.iter().any(|event| phase(event).as_deref() == Some("completed"));
    let started = events.iter().any(|event| phase(event).as_deref() == Some("started"));
    let start = events.iter().filter(|event| phase(event).as_deref() == Some("started"))
        .filter_map(|event| event["createdAt"].as_i64()).min();
    // Repeated start/completion notifications do not inflate elapsed time.
    // An inverted pair cannot establish a duration.
    let end = start.and_then(|start| events.iter()
        .filter(|event| phase(event).as_deref() == Some("completed"))
        .filter_map(|event| event["createdAt"].as_i64())
        .filter(|end| *end >= start).min());
    Some(ContextCompaction {
        active: running && same_identity && started && !completed,
        completed,
        duration_ms: if same_identity { start.zip(end).map(|(start, end)| end - start) } else { None },
    })
}

/// Historical unmatched starts must not animate after later conversation input
/// (including peer delivery) or a completed final answer. Missing scope is neutral.
pub(crate) fn context_compaction_running(
    running: bool,
    events: &[Rc<Value>],
    latest_input_at: Option<i64>,
) -> bool {
    running && (!events.iter().any(|event| is_context_compaction(event))
        || latest_input_at.is_some_and(|input_at| events.first()
            .and_then(|event| event["createdAt"].as_i64())
            .is_some_and(|event_at| event_at > input_at)))
}

/// Displayable summary text for a reasoning event. Reasoning summaries may be
/// delivered as plain text or as a JSON object containing a `summary`/`text`/
/// block. Returns an empty string when no text is recoverable.
pub(crate) fn reasoning_summary(event: &Value) -> String {
    let trimmed = field(event, "detail").trim().to_owned();
    if trimmed.is_empty() {
        return String::new();
    }
    // Structured reasoning with no text is a Thinking marker, not a raw
    // payload disclosure. This follows the Tauri reasoningSummary contract.
    match serde_json::from_str::<Value>(&trimmed) {
        Ok(value) => extract_text(&value, 0),
        Err(_) => trimmed,
    }
}

fn extract_text(value: &Value, depth: usize) -> String {
    if depth > 8 {
        return String::new();
    }
    match value {
        Value::String(text) => text.trim().to_owned(),
        Value::Array(items) => items
            .iter()
            .map(|item| extract_text(item, depth + 1))
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n"),
        Value::Object(record) => {
            let summary = record
                .get("summary")
                .map(|raw| extract_text(raw, depth + 1))
                .unwrap_or_default();
            if !summary.is_empty() {
                return summary;
            }
            let text = record
                .get("text")
                .map(|raw| extract_text(raw, depth + 1))
                .unwrap_or_default();
            if !text.is_empty() {
                return text;
            }
            record
                .get("content")
                .map(|raw| extract_text(raw, depth + 1))
                .unwrap_or_default()
        }
        _ => String::new(),
    }
}

/// Cached equivalent of `reasoning_summary(event).is_empty()` for reasoning rows.
fn is_blank_reasoning(event: &Rc<Value>, details: &DetailCache) -> bool {
    if field(event, "kind") != "reasoning" {
        return false;
    }
    let parsed = details.get(event);
    parsed.blank
        || parsed
            .first
            .as_ref()
            .is_some_and(|value| extract_text(value, 0).is_empty())
}

/// Codex app-server lifecycle echoes for conversation items are not tool work.
/// Their completed counterparts are persisted as ordinary bubbles by the
/// adapter; only a structured native item type is safe to hide here.
fn is_native_message_transport_artifact(event: &Rc<Value>, details: &DetailCache) -> bool {
    if field(event, "kind") != "tool" {
        return false;
    }
    let parsed = details.get(event);
    let detail_type = parsed
        .value()
        .and_then(|value| as_record(value))
        .and_then(|record| record.get("type"))
        .and_then(Value::as_str)
        .map(str::to_lowercase);
    matches!(
        detail_type.as_deref(),
        Some("usermessage") | Some("agentmessage")
    )
}

pub(crate) fn is_cancellation_title(title: &str) -> bool {
    title == CANCELLATION_EVENT_TITLE || title.starts_with("Run cancelled via External MCP (")
}

fn is_cancellation_event(event: &Value) -> bool {
    field(event, "kind") == "status" && is_cancellation_title(&field(event, "title"))
}

/// Match the events AppSurface exposes to its conversation grouping. Status,
/// usage and other accounting telemetry belongs in the diagnostic timeline,
/// never in the visible tool count or process tree. Keep the user-facing
/// cancellation marker, which has its own transcript presentation.
fn is_displayable_conversation_activity(event: &Value) -> bool {
    matches!(
        field(event, "kind").as_str(),
        "tool" | "reasoning" | "collaboration" | "subagent"
    ) || is_cancellation_event(event)
}

/// Approval rows passed into the projection. Only non-pending requests are
/// shown as inline history; pending approvals live in the request list.
#[derive(Clone, Debug, PartialEq)]
pub struct ApprovalRow {
    pub id: String,
    pub task_id: String,
    pub status: String,
    pub created_at: i64,
    pub resolved_at: Option<i64>,
    pub rule_id: Option<String>,
    pub summary: String,
    pub tool: String,
}

impl ApprovalRow {
    pub fn at(&self) -> i64 {
        self.resolved_at.unwrap_or(self.created_at)
    }
}

/// The semantic view the parent will eventually render. The discriminated union
/// preserves the structural contract of the Svelte `ConversationActivityItem`.
#[derive(Clone, Debug, PartialEq)]
pub enum ConversationItem {
    Message(Rc<Value>),
    Activity(Rc<Value>),
    Approval(ApprovalRow),
    ExchangeGroup { members: Vec<ConversationItem>, peer_key: String, exchange_count: usize },
    ReasoningGroup(Vec<Rc<Value>>),
    ToolGroup(Vec<Rc<Value>>),
    ProcessGroup {
        values: Vec<Rc<Value>>,
        approvals: Vec<ApprovalRow>,
        groups: Vec<NestedGroup>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum NestedGroup {
    Reasoning(Vec<Rc<Value>>),
    Tool(Vec<Rc<Value>>),
}

#[derive(Clone, Debug, Default)]
struct ActivityToolProjection {
    key: Option<String>,
    failed: bool,
    excluded: bool,
}

thread_local! {
    // Timeline rows are immutable Rc<Value>s. A weak pointer paired with its
    // allocation address gives each content revision a stable cache key while
    // preventing stale hits after deletion and allocator address reuse.
    static ACTIVITY_TOOL_PROJECTIONS: RefCell<HashMap<usize, (Weak<Value>, ActivityToolProjection)>> = RefCell::new(HashMap::new());
    static ACTIVITY_TOOL_COUNTS: RefCell<HashMap<Vec<usize>, (Vec<Weak<Value>>, (usize, usize))>> = RefCell::new(HashMap::new());
}

const MAX_ACTIVITY_TOOL_PROJECTIONS: usize = 4096;
const MAX_ACTIVITY_TOOL_COUNT_REVISIONS: usize = 1024;
const MAX_ACTIVITY_TOOL_COUNT_ROWS: usize = 8192;

fn activity_tool_projection(row: &Rc<Value>) -> ActivityToolProjection {
    let address = Rc::as_ptr(row) as usize;
    if let Some(projection) = ACTIVITY_TOOL_PROJECTIONS.with(|cache| {
        cache.borrow().get(&address).and_then(|(cached, projection)| {
            cached.upgrade().filter(|cached| Rc::ptr_eq(cached, row)).map(|_| projection.clone())
        })
    }) {
        return projection;
    }

    let kind = field(row, "kind");
    let projection = if matches!(kind.as_str(), "tool" | "subagent") {
        let detail = parse_detail(&field(row, "detail"));
        let compaction = normalize_compaction_label(&field(row, "title")) == "contextcompaction"
            || detail.as_ref()
                .and_then(as_record)
                .and_then(|record| record.get("type"))
                .and_then(Value::as_str)
                .is_some_and(|label| normalize_compaction_label(label) == "contextcompaction");
        ActivityToolProjection {
            excluded: compaction,
            failed: detail.as_ref().is_some_and(|detail| {
                detail["update"]["status"].as_str().or_else(|| detail["status"].as_str()) == Some("failed")
            }),
            key: detail.as_ref()
                .and_then(|detail| detail["toolCallId"].as_str().or_else(|| detail["item"]["id"].as_str()).or_else(|| detail["id"].as_str()))
                .map(str::to_owned)
                .or_else(|| Some(field(row, "id"))),
        }
    } else {
        ActivityToolProjection { excluded: true, ..ActivityToolProjection::default() }
    };
    ACTIVITY_TOOL_PROJECTIONS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= MAX_ACTIVITY_TOOL_PROJECTIONS {
            cache.retain(|_, (cached, _)| cached.strong_count() > 0);
            while cache.len() >= MAX_ACTIVITY_TOOL_PROJECTIONS {
                let Some(oldest) = cache.keys().next().copied() else { break; };
                cache.remove(&oldest);
            }
        }
        cache.insert(address, (Rc::downgrade(row), projection.clone()));
    });
    projection
}

impl ConversationItem {
    /// Leaves retain source identity while their list index belongs to the run.
    pub fn leaves(&self) -> Vec<&ConversationItem> {
        match self { Self::ExchangeGroup {members,..} => members.iter().flat_map(Self::leaves).collect(), _=>vec![self] }
    }
    pub fn contains_source(&self, key: &str) -> bool {
        self.leaves().iter().any(|row| {
            row.stable_key() == key || match row {
                Self::ToolGroup(values) | Self::ReasoningGroup(values) | Self::ProcessGroup { values, .. } =>
                    values.iter().any(|row| key == format!("activity:{}", field(row,"id"))),
                _ => false,
            }
        })
    }
    pub fn exchange_disclosure_key(&self) -> String {
        match self {
            Self::Message(row) => field(row,"id"),
            Self::Activity(row) => format!("event:{}",field(row,"id")),
            _ => self.stable_key(),
        }
    }
    pub fn activity_tool_keys(&self) -> HashSet<String> {
        self.activity_tool_keys_matching(false)
    }
    pub fn activity_failed_tool_keys(&self) -> HashSet<String> {
        self.activity_tool_keys_matching(true)
    }
    fn activity_tool_keys_matching(&self, failed_only: bool) -> HashSet<String> {
        let values = match self {
            Self::ToolGroup(values) | Self::ReasoningGroup(values) | Self::ProcessGroup { values, .. } => values,
            _ => return HashSet::new(),
        };
        values.iter().filter_map(|row| {
            let projection = activity_tool_projection(row);
            (!projection.excluded && (!failed_only || projection.failed))
                .then_some(projection.key)
                .flatten()
        }).collect()
    }
    /// Counts unique tool-call keys across a peer exchange in one pass. Parsed
    /// event data is memoized by immutable Rc content revision, so appends and
    /// replacements naturally get fresh projections while unchanged rows reuse
    /// their cached key and failure state.
    pub fn activity_tool_counts(items: &[ConversationItem]) -> (usize, usize) {
        let mut rows: Vec<&Rc<Value>> = Vec::new();
        for item in items {
            if let Self::ToolGroup(values) | Self::ReasoningGroup(values) | Self::ProcessGroup { values, .. } = item {
                rows.extend(values);
            }
        }
        let revision: Vec<usize> = rows.iter().map(|row| Rc::as_ptr(row) as usize).collect();
        if let Some(counts) = ACTIVITY_TOOL_COUNTS.with(|cache| {
            cache.borrow().get(&revision).and_then(|(cached_rows, counts)| {
                (cached_rows.len() == rows.len() && cached_rows.iter().zip(&rows).all(|(cached, row)| {
                    cached.upgrade().is_some_and(|cached| Rc::ptr_eq(&cached, row))
                })).then_some(*counts)
            })
        }) {
            return counts;
        }

        let mut tools = HashMap::<String, bool>::new();
        for row in &rows {
            let projection = activity_tool_projection(row);
            if !projection.excluded {
                if let Some(key) = projection.key {
                    tools.entry(key).and_modify(|failed| *failed |= projection.failed).or_insert(projection.failed);
                }
            }
        }
        let failed = tools.values().filter(|failed| **failed).count();
        let counts = (tools.len(), failed);
        if rows.len() <= MAX_ACTIVITY_TOOL_COUNT_ROWS {
            ACTIVITY_TOOL_COUNTS.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.len() >= MAX_ACTIVITY_TOOL_COUNT_REVISIONS
                || cache.values().map(|(cached_rows, _)| cached_rows.len()).sum::<usize>().saturating_add(rows.len()) > MAX_ACTIVITY_TOOL_COUNT_ROWS
            {
                cache.retain(|_, (cached_rows, _)| cached_rows.iter().all(|row| row.strong_count() > 0));
            }
            while cache.len() >= MAX_ACTIVITY_TOOL_COUNT_REVISIONS
                || cache.values().map(|(cached_rows, _)| cached_rows.len()).sum::<usize>().saturating_add(rows.len()) > MAX_ACTIVITY_TOOL_COUNT_ROWS
            {
                let Some(old_revision) = cache.keys().next().cloned() else { break; };
                cache.remove(&old_revision);
            }
            cache.insert(revision, (rows.iter().map(|row| Rc::downgrade(row)).collect(), counts));
            });
        }
        counts
    }
    pub fn at(&self) -> i64 {
        match self {
            Self::Message(value) | Self::Activity(value) => {
                value["createdAt"].as_i64().unwrap_or(0)
            }
            Self::Approval(row) => row.at(),
            Self::ExchangeGroup { members, .. } => members.first().map(Self::at).unwrap_or(0),
            Self::ReasoningGroup(values)
            | Self::ToolGroup(values)
            | Self::ProcessGroup { values, .. } => values
                .first()
                .and_then(|value| value["createdAt"].as_i64())
                .unwrap_or(0),
        }
    }
    /// Stable virtual-list identity. The first retained event/message id never
    /// shifts under append, pagination, or reset; it survives `before_id` and
    /// scroll anchor restarts.
    pub fn stable_key(&self) -> String {
        match self {
            Self::Message(value) => format!("message:{}", field(value, "id")),
            Self::Activity(value) => format!("activity:{}", field(value, "id")),
            Self::Approval(row) => format!("approval:{}", row.id),
            Self::ExchangeGroup { members, .. } => members.first().map(Self::stable_key).unwrap_or_default(),
            Self::ReasoningGroup(values) => {
                format!("reasoning-group:{}", first_id(values))
            }
            Self::ToolGroup(values) => format!("tool-group:{}", first_id(values)),
            Self::ProcessGroup { values, .. } => {
                format!("process-group:{}", first_id(values))
            }
        }
    }
    /// Number of underlying rows this item spans. Used by the parent to keep
    /// held rows, page merges, and jump anchors aligned with the projection.
    pub fn row_count(&self) -> usize {
        match self {
            Self::Message(_) | Self::Activity(_) | Self::Approval(_) => 1,
            Self::ExchangeGroup { members, .. } => members.iter().map(Self::row_count).sum(),
            Self::ReasoningGroup(values)
            | Self::ToolGroup(values)
            | Self::ProcessGroup { values, .. } => values.len(),
        }
    }
}

fn first_id(values: &[Rc<Value>]) -> String {
    values
        .first()
        .map(|value| field(value, "id"))
        .unwrap_or_default()
}

/// Coalesce native subagent start/completion envelopes that share an item id.
fn coalesce_native_subagent(events: Vec<Rc<Value>>, details: &DetailCache) -> Vec<Rc<Value>> {
    let mut result: Vec<Rc<Value>> = Vec::with_capacity(events.len());
    let mut positions: HashMap<String, usize> = HashMap::new();
    for event in events {
        let activity = match native_subagent_activity(&event, details) {
            Some(activity) => activity,
            None => {
                result.push(event);
                continue;
            }
        };
        let key = format!(
            "{}:{}:{}",
            field(&event, "taskId"),
            activity.kind,
            activity.id
        );
        match positions.get(&key).copied() {
            Some(index) => {
                if let Some(existing) = result.get_mut(index) {
                    let prior_at = existing["createdAt"].as_i64().unwrap_or(0);
                    let prior_id = existing["id"].clone();
                    let source = event.clone();
                    let mut next = event;
                    if let Some(map) = Rc::make_mut(&mut next).as_object_mut() {
                        map.insert("id".to_owned(), prior_id);
                        let replacement_at = if prior_at != 0 {
                            prior_at
                        } else {
                            map.get("createdAt").and_then(Value::as_i64).unwrap_or(0)
                        };
                        map.insert("createdAt".to_owned(), Value::Number(replacement_at.into()));
                    }
                    details.alias(&source, &next);
                    *existing = next;
                }
            }
            None => {
                positions.insert(key, result.len());
                result.push(event);
            }
        }
    }
    result
}

fn acp_tool_call_id(update: &Value) -> Option<String> {
    let record = as_record(update)?;
    if record.get("sessionUpdate").and_then(Value::as_str) == Some("plan") {
        return Some("plan".to_owned());
    }
    let id = record.get("toolCallId").and_then(Value::as_str)?;
    let id = id.trim();
    if id.is_empty() {
        None
    } else {
        Some(id.to_owned())
    }
}

/// Sorted user/system message times per task; these delimit ACP tool identity.
fn index_message_boundaries(messages: &[Rc<Value>]) -> HashMap<String, Vec<i64>> {
    let mut boundaries: HashMap<String, Vec<i64>> = HashMap::new();
    for message in messages
        .iter()
        .filter(|message| matches!(field(message, "role").as_str(), "user" | "system"))
    {
        boundaries
            .entry(field(message, "taskId"))
            .or_default()
            .push(message["createdAt"].as_i64().unwrap_or(0));
    }
    for times in boundaries.values_mut() {
        times.sort_unstable();
    }
    boundaries
}

/// Latest boundary at or before `event_at`, or `-1` when there is none.
fn boundary_for_event(
    boundaries: &HashMap<String, Vec<i64>>,
    task_id: &str,
    event_at: i64,
) -> i64 {
    boundaries
        .get(task_id)
        .and_then(|times| {
            let index = times.partition_point(|&at| at <= event_at);
            index.checked_sub(1).map(|last| times[last].max(-1))
        })
        .unwrap_or(-1)
}

/// Collapse old lifecycle echoes without rewriting the diagnostic journal.
fn coalesce_acp_activity(
    events: Vec<Rc<Value>>,
    messages: &[Rc<Value>],
    details: &DetailCache,
) -> Vec<Rc<Value>> {
    let mut result: Vec<Rc<Value>> = Vec::with_capacity(events.len());
    let mut positions: HashMap<String, usize> = HashMap::new();
    let boundaries = index_message_boundaries(messages);
    for event in events {
        let update = match details.acp_update(&event) {
            Some(update) => update,
            None => {
                result.push(event);
                continue;
            }
        };
        let call_id = match acp_tool_call_id(&update) {
            Some(id) => id,
            None => {
                result.push(event);
                continue;
            }
        };
        let session_id = details
            .get(&event)
            .value()
            .and_then(|value| as_record(value))
            .and_then(|record| record.get("sessionId"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let task_id = field(&event, "taskId");
        let event_at = event["createdAt"].as_i64().unwrap_or(0);
        let boundary = boundary_for_event(&boundaries, &task_id, event_at);
        let is_plan = call_id == "plan";
        let key = format!(
            "{}|{}|{}|{}|{}",
            task_id,
            session_id,
            boundary,
            if is_plan { "plan" } else { "tool" },
            call_id
        );
        match positions.get(&key).copied() {
            Some(index) => {
                let update_record = as_record(&update).cloned().unwrap_or_default();
                let prior_at = result
                    .get(index)
                    .and_then(|value| value["createdAt"].as_i64())
                    .unwrap_or(0);
                let prior_title = result
                    .get(index)
                    .map(|value| field(value, "title"))
                    .unwrap_or_default();
                let prior_update_record = result
                    .get(index)
                    .and_then(|value| details.acp_update(value))
                    .and_then(|value| as_record(&value).cloned())
                    .unwrap_or_default();
                let mut merged = serde_json::Map::new();
                for (key, value) in prior_update_record {
                    if !value.is_null() {
                        merged.insert(key, value);
                    }
                }
                for (key, value) in update_record {
                    if !value.is_null() {
                        merged.insert(key, value);
                    }
                }
                let title = merged
                    .get("title")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or(prior_title);
                let envelope_object = details
                    .get(&event)
                    .value()
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                let mut envelope_value = Value::Object(envelope_object);
                if let Some(map) = envelope_value.as_object_mut() {
                    map.insert("update".to_owned(), Value::Object(merged));
                }
                let detail = envelope_value.to_string();
                let mut replacement = event.clone();
                if let Some(map) = Rc::make_mut(&mut replacement).as_object_mut() {
                    if prior_at != 0 {
                        map.insert("createdAt".to_owned(), Value::Number(prior_at.into()));
                    }
                    map.insert("title".to_owned(), Value::String(title));
                    map.insert("detail".to_owned(), Value::String(detail));
                    // The merged payload is already decoded; never re-parse it.
                    details.insert(
                        &replacement,
                        Rc::new(ParsedDetail::from_value(envelope_value)),
                    );
                }
                if let Some(slot) = result.get_mut(index) {
                    *slot = replacement;
                }
            }
            None => {
                positions.insert(key, result.len());
                result.push(event);
            }
        }
    }
    result
}

/// Build a flat, chronologically-sorted source list from the native timeline.
/// The grouped view is a pure projection of this list.
pub fn projection<'a>(
    rows: impl IntoIterator<Item = &'a TimelineRow>,
    approvals: &[ApprovalRow],
) -> Vec<ConversationItem> {
    projection_with_options(rows, approvals, true)
}

/// Project the transcript while optionally batching adjacent same-family tool
/// calls into one disclosure. Reasoning and mixed process grouping stay intact.
pub fn projection_with_options<'a>(
    rows: impl IntoIterator<Item = &'a TimelineRow>,
    approvals: &[ApprovalRow],
    compress_tools: bool,
) -> Vec<ConversationItem> {
    projection_with_append_guard(rows, approvals, compress_tools).0
}

/// Also reports a currently visible blank reasoning group. A later message
/// can remove it, potentially changing grouping anywhere in the projection.
pub(super) fn projection_with_append_guard<'a>(
    rows: impl IntoIterator<Item = &'a TimelineRow>,
    approvals: &[ApprovalRow],
    compress_tools: bool,
) -> (Vec<ConversationItem>, bool) {
    let mut messages: Vec<Rc<Value>> = Vec::new();
    let mut events: Vec<Rc<Value>> = Vec::new();
    for row in rows {
        match row {
            TimelineRow::Message(value) => messages.push(value.clone()),
            TimelineRow::Activity(value) => events.push(value.clone()),
        }
    }
    let details = DetailCache::default();
    // Keep the same user-facing kind filter as Tauri's AppSurface. In
    // particular, usage/context accounting must not become a visible tool
    // leaf or inflate process-tree counts. Preserve the cancellation marker.
    let events: Vec<Rc<Value>> = events
        .into_iter()
        .filter(|event| is_displayable_conversation_activity(event))
        .filter(|event| !is_native_message_transport_artifact(event, &details))
        .collect();
    let events = coalesce_acp_activity(
        coalesce_native_subagent(events, &details),
        &messages,
        &details,
    );
    let mut ordered: Vec<OrderedItem> =
        Vec::with_capacity(messages.len() + events.len() + approvals.len());
    for value in &messages {
        ordered.push(OrderedItem::Message(value.clone()));
    }
    for value in &events {
        ordered.push(OrderedItem::Activity(value.clone()));
    }
    for row in approvals {
        if row.status == "pending"
            || (row.status == "approved"
                && row.rule_id.as_ref().is_some_and(|id| !id.trim().is_empty()))
        {
            continue;
        }
        ordered.push(OrderedItem::Approval(row.clone()));
    }
    ordered.sort_by_key(OrderedItem::at);

    // A finished final answer is the visual end of that turn: keep any
    // immediately following reasoning from the same task above it without
    // rewriting history.
    let display_ordered = reorder_final_answer(ordered);

    let mut grouped: Vec<ConversationItem> = Vec::new();
    let mut compaction_positions: HashMap<(String, String, Option<String>, String), usize> = HashMap::new();
    let mut compaction_boundaries: HashMap<String, String> = HashMap::new();
    for item in display_ordered {
        if let OrderedItem::Message(message) = &item {
            if context_compaction_boundary_at(message).is_some() {
                compaction_boundaries.insert(field(message, "taskId"), field(message, "id"));
            }
        }
        match item {
            OrderedItem::Activity(value) if details.is_context_compaction(&value) => {
                let task_id = field(&value, "taskId");
                let key = details.compaction_id(&value).map(|id| (
                    task_id.clone(), id, details.compaction_turn(&value),
                    if details.compaction_turn(&value).is_some() { String::new() }
                    else { compaction_boundaries.get(&task_id).cloned().unwrap_or_default() },
                ));
                let existing = key.as_ref().and_then(|key| compaction_positions.get(key)).copied()
                    .filter(|index| {
                        // A new start after a completed legacy item is another
                        // lifecycle even if the provider reused its native ID.
                        details.compaction_turn(&value).is_some()
                            || details.compaction_phase(&value).as_deref() != Some("started")
                            || !matches!(&grouped[*index], ConversationItem::ToolGroup(values)
                                if values.iter().any(|event| details.compaction_phase(event).as_deref() == Some("completed")))
                    });
                if let Some(index) = existing {
                    if let Some(ConversationItem::ToolGroup(values)) = grouped.get_mut(index) {
                        values.push(value);
                    }
                } else {
                    if let Some(key) = key { compaction_positions.insert(key, grouped.len()); }
                    grouped.push(ConversationItem::ToolGroup(vec![value]));
                }
            }
            OrderedItem::Activity(value) if field(&value, "kind") == "reasoning" => {
                let previous = grouped.last();
                if let Some(ConversationItem::ReasoningGroup(values)) = previous {
                    if first_task(values) == field(&value, "taskId") {
                        let mut next = values.clone();
                        next.push(value);
                        if let Some(ConversationItem::ReasoningGroup(slot)) = grouped.last_mut() {
                            *slot = next;
                        }
                        continue;
                    }
                }
                grouped.push(ConversationItem::ReasoningGroup(vec![value]));
            }
            OrderedItem::Activity(value)
                if matches!(field(&value, "kind").as_str(), "tool" | "subagent") =>
            {
                let tool_value = value;
                let previous = grouped.last();
                let merge = compress_tools
                    && match previous {
                        Some(ConversationItem::ToolGroup(values)) => {
                            let last = values.last().cloned().unwrap_or_else(|| tool_value.clone());
                            let last_compaction = details.is_context_compaction(&last);
                            let current_compaction = details.is_context_compaction(&tool_value);
                            let last_id = details.compaction_id(&last);
                            let current_id = details.compaction_id(&tool_value);
                            let compaction = last_compaction || current_compaction;
                            let last_subagent = native_subagent_activity(&last, &details);
                            let current_subagent = native_subagent_activity(&tool_value, &details);
                            if last_subagent.is_some() || current_subagent.is_some() {
                                false
                            } else if compaction {
                                last_id.is_some() && last_id == current_id
                            } else {
                                let failed_last = details
                                    .acp_update(&last)
                                    .as_ref()
                                    .and_then(as_record)
                                    .is_some_and(|r| {
                                        r.get("status").and_then(Value::as_str) == Some("failed")
                                    });
                                let failed_now = details
                                    .acp_update(&tool_value)
                                    .as_ref()
                                    .and_then(as_record)
                                    .is_some_and(|r| {
                                        r.get("status").and_then(Value::as_str) == Some("failed")
                                    });
                                tool_family(&details.tool_identity(&last))
                                    == tool_family(&details.tool_identity(&tool_value))
                                    && failed_last == failed_now
                            }
                        }
                        _ => false,
                    };
                if merge {
                    if let Some(ConversationItem::ToolGroup(slot)) = grouped.last_mut() {
                        slot.push(tool_value);
                    }
                } else {
                    grouped.push(ConversationItem::ToolGroup(vec![tool_value]));
                }
            }
            OrderedItem::Activity(value) => {
                grouped.push(ConversationItem::Activity(value));
            }
            OrderedItem::Message(value) => {
                grouped.push(ConversationItem::Message(value));
            }
            OrderedItem::Approval(row) => {
                grouped.push(ConversationItem::Approval(row));
            }
        }
    }

    // Empty reasoning is a temporary waiting indicator, not transcript content.
    let latest_replacement_at = latest_replacement_at(&messages, &events, approvals, &details);
    let mut visible_blank_reasoning = false;
    let visible: Vec<ConversationItem> = grouped
        .into_iter()
        .filter(|item| match item {
            ConversationItem::ReasoningGroup(values) => {
                if values.iter().any(|value| !is_blank_reasoning(value, &details)) {
                    return true;
                }
                let visible = values.last().map_or(false, |value| {
                    let task_id = field(value, "taskId");
                    latest_replacement_at
                        .get(&task_id)
                        .copied()
                        .unwrap_or(i64::MIN)
                        < value["createdAt"].as_i64().unwrap_or(0)
                });
                visible_blank_reasoning |= visible;
                visible
            }
            _ => true,
        })
        .collect();

    (combine_process_groups(visible, compress_tools, &details), visible_blank_reasoning)
}

fn latest_replacement_at(
    messages: &[Rc<Value>],
    events: &[Rc<Value>],
    approvals: &[ApprovalRow],
    details: &DetailCache,
) -> HashMap<String, i64> {
    let mut latest: HashMap<String, i64> = HashMap::new();
    for message in messages {
        let text = field(message, "text");
        let attachments = message["attachments"]
            .as_array()
            .map(|values| !values.is_empty())
            .unwrap_or(false);
        if !text.trim().is_empty() || attachments {
            let task_id = field(message, "taskId");
            let at = message["createdAt"].as_i64().unwrap_or(0);
            let entry = latest.entry(task_id).or_insert(i64::MIN);
            if at > *entry {
                *entry = at;
            }
        }
    }
    for event in events {
        if is_native_message_transport_artifact(event, details)
            || is_blank_reasoning(event, details)
        {
            continue;
        }
        let task_id = field(event, "taskId");
        let at = event["createdAt"].as_i64().unwrap_or(0);
        let entry = latest.entry(task_id).or_insert(i64::MIN);
        if at > *entry {
            *entry = at;
        }
    }
    for row in approvals {
        if row.status == "pending" {
            continue;
        }
        let at = row.at();
        let entry = latest.entry(row.task_id.clone()).or_insert(i64::MIN);
        if at > *entry {
            *entry = at;
        }
    }
    latest
}

fn first_task(values: &[Rc<Value>]) -> String {
    values
        .first()
        .map(|value| field(value, "taskId"))
        .unwrap_or_default()
}

#[derive(Clone, Debug)]
enum OrderedItem {
    Message(Rc<Value>),
    Activity(Rc<Value>),
    Approval(ApprovalRow),
}

impl OrderedItem {
    fn at(&self) -> i64 {
        match self {
            Self::Message(value) | Self::Activity(value) => {
                value["createdAt"].as_i64().unwrap_or(0)
            }
            Self::Approval(row) => row.at(),
        }
    }
}

fn reorder_final_answer(ordered: Vec<OrderedItem>) -> Vec<OrderedItem> {
    let mut result: Vec<OrderedItem> = Vec::with_capacity(ordered.len());
    let mut index = 0;
    while index < ordered.len() {
        let item = ordered[index].clone();
        let mut advance = true;
        if let OrderedItem::Message(value) = &item {
            if field(value, "role") == "assistant"
                && field(value, "phase") == "final_answer"
                && field(value, "streamStatus") != "streaming"
            {
                let task_id = field(value, "taskId");
                let mut next = index + 1;
                while next < ordered.len() {
                    match &ordered[next] {
                        OrderedItem::Activity(value)
                            if field(value, "kind") == "reasoning"
                                && field(value, "taskId") == task_id => {}
                        _ => break,
                    }
                    next += 1;
                }
                if next > index + 1 {
                    result.extend(ordered[index + 1..next].iter().cloned());
                    result.push(item.clone());
                    index = next;
                    advance = false;
                }
            }
        }
        if advance {
            result.push(item);
            index += 1;
        }
    }
    result
}

/// Combine adjacent reasoning/tool groups that share a task id into a single
/// process group. Approvals that match the leading task are folded into the
/// process group when they appear between its sub-groups.
fn combine_process_groups(
    items: Vec<ConversationItem>,
    compress_tools: bool,
    details: &DetailCache,
) -> Vec<ConversationItem> {
    let mut result: Vec<ConversationItem> = Vec::with_capacity(items.len());
    let mut pending: Option<ProcessBuilder> = None;
    for item in items {
        match item {
            ConversationItem::Approval(row) => {
                if let Some(builder) = pending.as_mut() {
                    let first_task = builder.task_id.clone();
                    if row.task_id == first_task {
                        builder.approvals.push(row);
                        continue;
                    }
                }
                flush(&mut pending, &mut result, compress_tools, details);
                result.push(ConversationItem::Approval(row));
            }
            ConversationItem::ReasoningGroup(values) => {
                let task_id = first_task(&values);
                match pending.as_mut() {
                    Some(builder) if builder.task_id == task_id => {
                        builder.groups.push(NestedGroup::Reasoning(values.clone()));
                        builder.values.extend(values);
                        continue;
                    }
                    _ => {}
                }
                flush(&mut pending, &mut result, compress_tools, details);
                pending = Some(ProcessBuilder::new(task_id));
                if let Some(builder) = pending.as_mut() {
                    builder.groups.push(NestedGroup::Reasoning(values.clone()));
                    builder.values.extend(values);
                }
            }
            ConversationItem::ToolGroup(values)
                if values.iter().any(|event| details.is_context_compaction(event)) =>
            {
                flush(&mut pending, &mut result, compress_tools, details);
                result.push(ConversationItem::ToolGroup(values));
            }
            ConversationItem::ToolGroup(values) => {
                let task_id = first_task(&values);
                if !pending
                    .as_ref()
                    .is_some_and(|builder| builder.task_id == task_id)
                {
                    flush(&mut pending, &mut result, compress_tools, details);
                    pending = Some(ProcessBuilder::new(task_id));
                }
                if let Some(builder) = pending.as_mut() {
                    builder.groups.push(NestedGroup::Tool(values.clone()));
                    builder.values.extend(values);
                }
            }
            other => {
                flush(&mut pending, &mut result, compress_tools, details);
                result.push(other);
            }
        }
    }
    flush(&mut pending, &mut result, compress_tools, details);
    result
}

fn flush(
    builder: &mut Option<ProcessBuilder>,
    sink: &mut Vec<ConversationItem>,
    compress_tools: bool,
    details: &DetailCache,
) {
    if let Some(builder) = builder.take() {
        let ProcessBuilder {
            values,
            approvals,
            groups,
            ..
        } = builder;
        let has_reasoning = values
            .iter()
            .any(|value| field(value, "kind") == "reasoning" && !is_blank_reasoning(value, details));
        let has_tools = values
            .iter()
            .any(|value| matches!(field(value, "kind").as_str(), "tool" | "subagent"));
        if has_reasoning && has_tools {
            sink.push(ConversationItem::ProcessGroup {
                values,
                approvals: if approvals.is_empty() {
                    Vec::new()
                } else {
                    approvals
                },
                groups,
            });
        } else if groups.len() > 1
            && (compress_tools || matches!(groups.first(), Some(NestedGroup::Reasoning(_))))
        {
            let start = sink.len();
            // Multiple adjacent same-type groups still warrant a single disclosure.
            if let Some(first) = groups.first() {
                match first {
                    NestedGroup::Reasoning(_) => {
                        sink.push(ConversationItem::ReasoningGroup(values));
                    }
                    NestedGroup::Tool(_) => {
                        sink.push(ConversationItem::ToolGroup(values));
                    }
                }
            }
            sink.extend(approvals.into_iter().map(ConversationItem::Approval));
            sink[start..].sort_by_key(ConversationItem::at);
        } else {
            let start = sink.len();
            for group in groups {
                match group {
                    NestedGroup::Reasoning(values) => {
                        sink.push(ConversationItem::ReasoningGroup(values));
                    }
                    NestedGroup::Tool(values) => {
                        sink.push(ConversationItem::ToolGroup(values));
                    }
                }
            }
            sink.extend(approvals.into_iter().map(ConversationItem::Approval));
            sink[start..].sort_by_key(ConversationItem::at);
        }
    }
}

struct ProcessBuilder {
    task_id: String,
    values: Vec<Rc<Value>>,
    approvals: Vec<ApprovalRow>,
    groups: Vec<NestedGroup>,
}

impl ProcessBuilder {
    fn new(task_id: String) -> Self {
        Self {
            task_id,
            values: Vec::new(),
            approvals: Vec::new(),
            groups: Vec::new(),
        }
    }
}

/// Test-only deterministic family used to compare nested projections across
/// runs. The hash mirrors the field selection the runtime uses to detect
/// family changes; this is a documentation aid and not part of the public
/// projection contract.
#[doc(hidden)]
pub fn family_signature(event: &Value) -> String {
    let identity = tool_identity(event);
    let failed = acp_update(event)
        .as_ref()
        .and_then(as_record)
        .and_then(|record| record.get("status"))
        .and_then(Value::as_str)
        .map(|status| status == "failed")
        .unwrap_or(false);
    let compaction = is_context_compaction(event);
    if compaction {
        let id = context_compaction_id(event).unwrap_or_default();
        format!("compaction:{id}:{failed}")
    } else {
        format!("{}:{}", tool_family(&identity), failed)
    }
}

/// Filter that mirrors `showThinkingFallback` in the Svelte reference. The
/// projection does not consult task status directly; the caller passes
/// `working`/`awaiting` facts in.
pub fn show_thinking_fallback(items: &[ConversationItem], working: bool, awaiting: bool) -> bool {
    if !working || awaiting {
        return false;
    }
    match items.last() {
        Some(ConversationItem::ReasoningGroup(_)) | Some(ConversationItem::ProcessGroup { .. }) => {
            false
        }
        Some(ConversationItem::Message(value)) => field(value, "role") != "assistant",
        _ => true,
    }
}

/// Active-output detector: returns true when the latest visible item is a
/// message or reasoning/tool group that still expects more output.
pub fn has_active_output(items: &[ConversationItem]) -> bool {
    match items.last() {
        Some(ConversationItem::Message(value)) => field(value, "role") == "assistant",
        Some(ConversationItem::ReasoningGroup(_))
        | Some(ConversationItem::ToolGroup(_))
        | Some(ConversationItem::ProcessGroup { .. }) => true,
        Some(ConversationItem::Activity(value)) => matches!(
            field(value, "kind").as_str(),
            "reasoning" | "tool" | "process"
        ),
        _ => false,
    }
}

/// True when the latest retained item matches a request boundary marker
/// (cancellation status, context cleared system message, fork boundary, or
/// settings change). Used by the editor to decide whether a held view should
/// fall back to the live cursor.
pub fn is_request_boundary(item: &ConversationItem) -> bool {
    match item {
        ConversationItem::Activity(value) => is_cancellation_event(value),
        ConversationItem::Message(value) => {
            let role = field(value, "role");
            let text = field(value, "text");
            let sender = field(value, "senderAgentId");
            let attachments = value["attachments"]
                .as_array()
                .map(|values| !values.is_empty())
                .unwrap_or(false);
            role == "system"
                && sender.is_empty()
                && !attachments
                && (is_cancellation_title(&text)
                    || text == "Context Cleared"
                    || text.starts_with("[Monitter fork] ")
                    || text.starts_with("[Monitter settings change] "))
        }
        _ => false,
    }
}

/// Helper used by `transcript.rs` to expose the projection at the call site.
/// Owns no state; the caller passes the existing flat rows in.
pub fn project<'a>(
    rows: impl IntoIterator<Item = &'a TimelineRow>,
    approvals: &[ApprovalRow],
) -> Vec<ConversationItem> {
    projection(rows, approvals)
}

/// Public options-aware counterpart to `project`; the legacy wrapper keeps
/// the historical compressed-tool projection for existing callers.
pub fn project_with_options<'a>(
    rows: impl IntoIterator<Item = &'a TimelineRow>,
    approvals: &[ApprovalRow],
    compress_tools: bool,
) -> Vec<ConversationItem> {
    projection_with_options(rows, approvals, compress_tools)
}

/// Stable set of event ids already covered by the projection. Used by the
/// renderer to detach retained native entities on authoritative removal.
pub fn visible_event_ids<'a>(
    items: impl IntoIterator<Item = &'a ConversationItem>,
) -> HashSet<String> {
    let mut ids: HashSet<String> = HashSet::new();
    for item in items {
        match item {
            ConversationItem::Activity(value) => {
                ids.insert(field(value, "id"));
            }
            ConversationItem::Approval(_) => {}
            ConversationItem::Message(_) => {}
            ConversationItem::ExchangeGroup { members, .. } => ids.extend(visible_event_ids(members)),
            ConversationItem::ReasoningGroup(values)
            | ConversationItem::ToolGroup(values)
            | ConversationItem::ProcessGroup { values, .. } => {
                for value in values {
                    ids.insert(field(value, "id"));
                }
            }
        }
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event(
        id: &str,
        kind: &str,
        task_id: &str,
        created_at: i64,
        title: &str,
        detail: &str,
    ) -> Value {
        json!({
            "id": id,
            "kind": kind,
            "taskId": task_id,
            "createdAt": created_at,
            "title": title,
            "detail": detail,
        })
    }

    fn row_message(id: &str, created_at: i64, role: &str, task_id: &str) -> TimelineRow {
        TimelineRow::Message(Rc::new(json!({
            "id": id,
            "createdAt": created_at,
            "role": role,
            "taskId": task_id,
            "text": format!("{role} message"),
        })))
    }

    #[::core::prelude::v1::test]
    fn projection_shares_large_message_payload_with_source_row() {
        let message = Rc::new(
            json!({"id":"large", "role":"user", "taskId":"task", "createdAt":1, "text":"x".repeat(1024 * 1024)}),
        );
        let source = vec![TimelineRow::Message(message.clone())];
        let projection = project(&source, &[]);
        let ConversationItem::Message(projected) = &projection[0] else {
            panic!("expected message")
        };
        assert!(Rc::ptr_eq(&message, projected));
        let cloned = projection.clone();
        let ConversationItem::Message(cloned_message) = &cloned[0] else {
            panic!("expected message")
        };
        assert!(Rc::ptr_eq(&message, cloned_message));
    }

    fn row_event(value: Value) -> TimelineRow {
        TimelineRow::Activity(value.into())
    }

    #[::core::prelude::v1::test]
    fn reasoning_group_collapses_consecutive_same_task_reasoning_and_preserves_first_id() {
        let rows = vec![
            row_message("msg-1", 10, "user", "task-1"),
            row_event(event(
                "a",
                "reasoning",
                "task-1",
                20,
                "Thinking",
                "{\"summary\":\"one\"}",
            )),
            row_event(event(
                "b",
                "reasoning",
                "task-1",
                25,
                "Thinking",
                "{\"summary\":\"two\"}",
            )),
            row_event(event(
                "c",
                "reasoning",
                "task-1",
                30,
                "Thinking",
                "{\"summary\":\"three\"}",
            )),
        ];
        let items = projection(&rows, &[]);
        assert_eq!(items.len(), 2);
        match &items[1] {
            ConversationItem::ReasoningGroup(values) => {
                assert_eq!(
                    values.iter().map(|v| field(v, "id")).collect::<Vec<_>>(),
                    vec!["a", "b", "c"]
                );
            }
            other => panic!("expected reasoning-group, found {other:?}"),
        }
        assert_eq!(items[1].stable_key(), "reasoning-group:a");
        assert_eq!(items[1].row_count(), 3);
    }

    #[::core::prelude::v1::test]
    fn tool_group_keeps_consecutive_same_family_calls_and_separates_across_messages() {
        let rows = vec![
            row_event(event(
                "a",
                "tool",
                "task-1",
                10,
                "Read a file",
                "{\"kind\":\"read\"}",
            )),
            row_event(event(
                "b",
                "tool",
                "task-1",
                20,
                "Read a file",
                "{\"kind\":\"read\"}",
            )),
            row_message("m1", 25, "assistant", "task-1"),
            row_event(event(
                "c",
                "tool",
                "task-1",
                30,
                "Search files",
                "{\"kind\":\"grep\"}",
            )),
        ];
        let items = projection(&rows, &[]);
        assert_eq!(items.len(), 3);
        match &items[0] {
            ConversationItem::ToolGroup(values) => assert_eq!(values.len(), 2),
            other => panic!("expected tool-group, found {other:?}"),
        }
        assert_eq!(items[0].stable_key(), "tool-group:a");
        match &items[1] {
            ConversationItem::Message(value) => assert_eq!(field(value, "id"), "m1"),
            other => panic!("expected message, found {other:?}"),
        }
        match &items[2] {
            ConversationItem::ToolGroup(values) => {
                assert_eq!(
                    values.iter().map(|v| field(v, "id")).collect::<Vec<_>>(),
                    vec!["c"]
                );
                assert_eq!(items[2].stable_key(), "tool-group:c");
            }
            other => panic!("expected tool-group, found {other:?}"),
        }
    }

    #[::core::prelude::v1::test]
    fn tool_compression_option_controls_same_family_batching() {
        let rows = vec![
            row_event(event(
                "a",
                "tool",
                "task-1",
                10,
                "Read a file",
                "{\"kind\":\"read\"}",
            )),
            row_event(event(
                "b",
                "tool",
                "task-1",
                20,
                "Read another file",
                "{\"kind\":\"read\"}",
            )),
        ];

        let expanded = project_with_options(&rows, &[], false);
        assert_eq!(expanded.len(), 2);
        assert!(
            expanded.iter().all(
                |item| matches!(item, ConversationItem::ToolGroup(values) if values.len() == 1)
            )
        );
        assert_eq!(expanded[0].stable_key(), "tool-group:a");
        assert_eq!(expanded[1].stable_key(), "tool-group:b");

        let compressed = project_with_options(&rows, &[], true);
        assert_eq!(compressed.len(), 1);
        match &compressed[0] {
            ConversationItem::ToolGroup(values) => assert_eq!(values.len(), 2),
            other => panic!("expected compressed tool group, found {other:?}"),
        }
    }

    #[::core::prelude::v1::test]
    fn disabling_tool_compression_preserves_mixed_process_disclosure() {
        let rows = vec![
            row_event(event(
                "r",
                "reasoning",
                "task-1",
                10,
                "Thinking",
                "{\"summary\":\"Checking files\"}",
            )),
            row_event(event(
                "a",
                "tool",
                "task-1",
                20,
                "Read a file",
                "{\"kind\":\"read\"}",
            )),
            row_event(event(
                "b",
                "tool",
                "task-1",
                30,
                "Read another file",
                "{\"kind\":\"read\"}",
            )),
        ];

        let items = project_with_options(&rows, &[], false);
        assert_eq!(items.len(), 1);
        match &items[0] {
            ConversationItem::ProcessGroup { values, groups, .. } => {
                assert_eq!(values.len(), 3);
                assert_eq!(groups.len(), 3);
            }
            other => panic!("expected mixed process group, found {other:?}"),
        }
    }

    #[::core::prelude::v1::test]
    fn process_group_combines_reasoning_then_tools_under_same_task() {
        let rows = vec![
            row_event(event(
                "a",
                "reasoning",
                "task-1",
                10,
                "Thinking",
                "{\"summary\":\"one\"}",
            )),
            row_event(event(
                "b",
                "tool",
                "task-1",
                20,
                "Read a file",
                "{\"kind\":\"read\"}",
            )),
            row_event(event(
                "c",
                "reasoning",
                "task-1",
                25,
                "Thinking",
                "{\"summary\":\"two\"}",
            )),
            row_event(event(
                "d",
                "tool",
                "task-1",
                30,
                "Read a file",
                "{\"kind\":\"read\"}",
            )),
        ];
        let items = projection(&rows, &[]);
        assert_eq!(items.len(), 1);
        match &items[0] {
            ConversationItem::ProcessGroup {
                values,
                groups,
                approvals,
            } => {
                assert_eq!(values.len(), 4);
                assert_eq!(groups.len(), 4);
                assert!(approvals.is_empty());
            }
            other => panic!("expected process-group, found {other:?}"),
        }
        assert_eq!(items[0].stable_key(), "process-group:a");
    }

    #[::core::prelude::v1::test]
    fn different_tasks_open_separate_groups() {
        let rows = vec![
            row_event(event(
                "a",
                "reasoning",
                "task-1",
                10,
                "Thinking",
                "{\"summary\":\"one\"}",
            )),
            row_event(event(
                "b",
                "reasoning",
                "task-2",
                15,
                "Thinking",
                "{\"summary\":\"two\"}",
            )),
        ];
        let items = projection(&rows, &[]);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].stable_key(), "reasoning-group:a");
        assert_eq!(items[1].stable_key(), "reasoning-group:b");
    }

    #[::core::prelude::v1::test]
    fn blank_reasoning_is_filtered_after_a_visible_replacement() {
        let rows = vec![
            row_event(event("a", "reasoning", "task-1", 10, "Thinking", "")),
            row_message("m1", 20, "assistant", "task-1"),
        ];
        let items = projection(&rows, &[]);
        assert_eq!(items.len(), 1);
        match &items[0] {
            ConversationItem::Message(value) => assert_eq!(field(value, "id"), "m1"),
            other => panic!("expected message, found {other:?}"),
        }
    }

    #[::core::prelude::v1::test]
    fn trailing_blank_reasoning_stays_for_thinking_fallback() {
        let rows = vec![
            row_message("m1", 10, "user", "task-1"),
            row_event(event("a", "reasoning", "task-1", 20, "Thinking", "")),
        ];
        let items = projection(&rows, &[]);
        assert_eq!(items.len(), 2);
        assert!(matches!(items[1], ConversationItem::ReasoningGroup(_)));
        assert!(!show_thinking_fallback(&items, true, false));
    }

    #[::core::prelude::v1::test]
    fn structured_empty_reasoning_has_no_displayable_summary() {
        for detail in [
            r#"{"type":"reasoning","id":"r1","summary":[],"content":[]}"#,
            r#"{"summary":[{"text":" "}],"content":[]}"#,
            "null",
            "[]",
        ] {
            assert!(
                reasoning_summary(&event("r", "reasoning", "task-1", 10, "Thinking", detail))
                    .is_empty(),
                "{detail}"
            );
        }
        assert_eq!(
            reasoning_summary(&event(
                "r",
                "reasoning",
                "task-1",
                10,
                "Thinking",
                "  Plain reasoning  "
            )),
            "Plain reasoning"
        );
        assert_eq!(
            reasoning_summary(&event(
                "r",
                "reasoning",
                "task-1",
                10,
                "Thinking",
                r#"{"summary":[{"text":"First"},{"text":"Second"}],"content":[{"text":"Ignored"}]}"#
            )),
            "First\n\nSecond"
        );
    }

    #[::core::prelude::v1::test]
    fn empty_structured_reasoning_is_replaced_by_assistant_but_retained_while_trailing() {
        let reasoning = row_event(event(
            "r",
            "reasoning",
            "task-1",
            10,
            "Thinking",
            r#"{"type":"reasoning","summary":[],"content":[]}"#,
        ));
        let trailing = projection(
            &[row_message("u", 5, "user", "task-1"), reasoning.clone()],
            &[],
        );
        assert!(matches!(
            trailing.last(),
            Some(ConversationItem::ReasoningGroup(_))
        ));
        let completed = projection(
            &[reasoning, row_message("a", 20, "assistant", "task-1")],
            &[],
        );
        assert_eq!(completed.len(), 1);
        assert!(
            matches!(&completed[0], ConversationItem::Message(value) if field(value, "id") == "a")
        );
    }

    #[::core::prelude::v1::test]
    fn message_breaks_a_tool_group_and_starts_a_new_one() {
        let rows = vec![
            row_event(event(
                "a",
                "tool",
                "task-1",
                10,
                "Read",
                "{\"kind\":\"read\"}",
            )),
            row_message("m1", 15, "assistant", "task-1"),
            row_event(event(
                "b",
                "tool",
                "task-1",
                20,
                "Read",
                "{\"kind\":\"read\"}",
            )),
        ];
        let items = projection(&rows, &[]);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].stable_key(), "tool-group:a");
        assert!(matches!(items[1], ConversationItem::Message(_)));
        assert_eq!(items[2].stable_key(), "tool-group:b");
    }

    #[::core::prelude::v1::test]
    fn transport_artifacts_and_pending_approvals_are_dropped() {
        let rows = vec![
            row_event(event(
                "a",
                "tool",
                "task-1",
                10,
                "Lifecycle",
                "{\"type\":\"userMessage\"}",
            )),
            row_event(event(
                "b",
                "tool",
                "task-1",
                20,
                "Real tool",
                "{\"kind\":\"read\"}",
            )),
        ];
        let approvals = vec![ApprovalRow {
            id: "apr-1".to_owned(),
            task_id: "task-1".to_owned(),
            status: "pending".to_owned(),
            created_at: 25,
            resolved_at: None,
            rule_id: None,
            summary: "Run a command".to_owned(),
            tool: "command_execution".to_owned(),
        }];
        let items = projection(&rows, &approvals);
        assert_eq!(items.len(), 1);
        match &items[0] {
            ConversationItem::ToolGroup(values) => assert_eq!(field(&values[0], "id"), "b"),
            other => panic!("expected tool-group, found {other:?}"),
        }
    }

    #[::core::prelude::v1::test]
    fn usage_accounting_is_not_a_tool_step_but_cancellation_and_failed_tools_survive() {
        let mut failed = event(
            "tool-failed",
            "tool",
            "task-1",
            30,
            "Run command",
            r#"{"update":{"sessionUpdate":"tool_call_update","toolCallId":"call-1","status":"failed"}}"#,
        );
        failed["detail"] = serde_json::json!({
            "update": {
                "sessionUpdate": "tool_call_update",
                "toolCallId": "call-1",
                "status": "failed"
            }
        })
        .to_string()
        .into();
        let rows = vec![
            row_event(event(
                "usage",
                "usage",
                "task-1",
                20,
                "Context Usage Updated",
                "{}",
            )),
            row_event(failed),
            row_event(event(
                "cancel",
                "status",
                "task-1",
                40,
                CANCELLATION_EVENT_TITLE,
                "{}",
            )),
        ];
        let items = projection(&rows, &[]);
        assert_eq!(items.len(), 2, "usage telemetry must not become a row");
        assert!(matches!(&items[0], ConversationItem::ToolGroup(values)
            if values.len() == 1
                && field(&values[0], "id") == "tool-failed"
                && acp_update(&values[0]).as_ref().and_then(as_record)
                    .and_then(|record| record.get("status"))
                    .and_then(Value::as_str) == Some("failed")));
        assert!(matches!(&items[1], ConversationItem::Activity(value)
            if field(value, "id") == "cancel"));
    }

    #[::core::prelude::v1::test]
    fn resolved_approval_becomes_inline_history_in_chronological_order() {
        let rows = vec![row_event(event(
            "a",
            "tool",
            "task-1",
            10,
            "Read",
            "{\"kind\":\"read\"}",
        ))];
        let approvals = vec![ApprovalRow {
            id: "apr-1".to_owned(),
            task_id: "task-1".to_owned(),
            status: "approved".to_owned(),
            created_at: 5,
            resolved_at: Some(12),
            rule_id: None,
            summary: "Read a file".to_owned(),
            tool: "read".to_owned(),
        }];
        let items = projection(&rows, &approvals);
        assert_eq!(items.len(), 2);
        assert!(matches!(items[0], ConversationItem::ToolGroup(_)));
        assert!(matches!(items[1], ConversationItem::Approval(_)));
    }

    #[::core::prelude::v1::test]
    fn saved_rule_approvals_stay_out_of_chat_but_explicit_decisions_remain() {
        let saved = ApprovalRow {
            id: "saved".into(),
            task_id: "task-1".into(),
            status: "approved".into(),
            created_at: 5,
            resolved_at: Some(12),
            rule_id: Some("rule-1".into()),
            summary: "Read a file".into(),
            tool: "read".into(),
        };
        let explicit = ApprovalRow {
            id: "explicit".into(),
            rule_id: None,
            ..saved.clone()
        };
        let denied = ApprovalRow {
            id: "denied".into(),
            status: "denied".into(),
            ..saved.clone()
        };
        let items = projection(&[], &[saved, explicit, denied]);
        assert_eq!(items.len(), 2);
        assert!(
            items
                .iter()
                .all(|item| matches!(item, ConversationItem::Approval(row) if row.id != "saved"))
        );
    }

    #[::core::prelude::v1::test]
    fn live_update_appends_to_open_group_without_changing_first_id() {
        let mut rows = vec![
            row_event(event(
                "a",
                "reasoning",
                "task-1",
                10,
                "Thinking",
                "{\"summary\":\"one\"}",
            )),
            row_event(event(
                "b",
                "reasoning",
                "task-1",
                15,
                "Thinking",
                "{\"summary\":\"two\"}",
            )),
        ];
        let before = projection(&rows, &[]);
        assert_eq!(before.len(), 1);
        rows.push(row_event(event(
            "c",
            "reasoning",
            "task-1",
            18,
            "Thinking",
            "{\"summary\":\"three\"}",
        )));
        let after = projection(&rows, &[]);
        assert_eq!(after[0].stable_key(), before[0].stable_key());
        assert_eq!(after[0].row_count(), 3);
    }

    #[::core::prelude::v1::test]
    fn pagination_extends_first_id_when_older_rows_join_existing_projection() {
        let mut rows = vec![row_event(event(
            "newest",
            "reasoning",
            "task-1",
            30,
            "Thinking",
            "{\"summary\":\"latest\"}",
        ))];
        let after_first = projection(&rows, &[]);
        rows.insert(
            0,
            row_event(event(
                "older",
                "reasoning",
                "task-1",
                20,
                "Thinking",
                "{\"summary\":\"prior\"}",
            )),
        );
        rows.insert(
            0,
            row_event(event(
                "oldest",
                "reasoning",
                "task-1",
                10,
                "Thinking",
                "{\"summary\":\"first\"}",
            )),
        );
        let after_page = projection(&rows, &[]);
        // Pre-existing first id is preserved even when older rows precede it.
        assert_eq!(after_first[0].stable_key(), "reasoning-group:newest");
        assert_eq!(after_page[0].stable_key(), "reasoning-group:oldest");
        assert_eq!(after_page[0].row_count(), 3);
    }

    #[::core::prelude::v1::test]
    fn reconcile_reset_replaces_projection_with_only_retained_event_ids() {
        let rows = vec![
            row_event(event(
                "a",
                "reasoning",
                "task-1",
                10,
                "Thinking",
                "{\"summary\":\"one\"}",
            )),
            row_event(event(
                "b",
                "tool",
                "task-1",
                20,
                "Read",
                "{\"kind\":\"read\"}",
            )),
        ];
        let retained_ids = visible_event_ids(&projection(&rows, &[]));
        assert!(retained_ids.contains("a"));
        assert!(retained_ids.contains("b"));
        let reset_rows = vec![row_event(event(
            "c",
            "reasoning",
            "task-1",
            5,
            "Thinking",
            "{\"summary\":\"only\"}",
        ))];
        let reset_projection = projection(&reset_rows, &[]);
        let reset_ids = visible_event_ids(&reset_projection);
        assert_eq!(reset_ids.len(), 1);
        assert!(reset_ids.contains("c"));
        assert!(!reset_ids.contains("a"));
        assert!(!reset_ids.contains("b"));
    }

    #[::core::prelude::v1::test]
    fn compaction_lifecycle_keeps_started_and_completed_together() {
        let rows = vec![
            row_event(event(
                "start",
                "tool",
                "task-1",
                10,
                "Context Compaction",
                "{\"type\":\"contextCompaction\",\"id\":\"comp-1\",\"monitterPhase\":\"started\"}",
            )),
            row_event(event(
                "end",
                "tool",
                "task-1",
                20,
                "Context Compaction",
                "{\"type\":\"contextCompaction\",\"id\":\"comp-1\",\"monitterPhase\":\"completed\"}",
            )),
        ];
        let items = projection(&rows, &[]);
        assert_eq!(items.len(), 1);
        match &items[0] {
            ConversationItem::ToolGroup(values) => {
                assert_eq!(
                    values.iter().map(|v| field(v, "id")).collect::<Vec<_>>(),
                    vec!["start", "end"]
                );
            }
            other => panic!("expected tool-group, found {other:?}"),
        }
    }

    fn compaction_event(id: &str, native: &str, phase: Option<&str>, at: i64) -> Value {
        event(id, "tool", "task-1", at, "ContextCompaction",
            &json!({"type":"contextCompaction","id":native,"monitterPhase":phase}).to_string())
    }

    #[::core::prelude::v1::test]
    fn compaction_is_separate_from_tool_processes_in_both_compression_modes() {
        for compress in [true, false] {
            let rows = vec![
                row_event(event("reason", "reasoning", "task-1", 1, "Thinking", "Planning")),
                row_event(event("tool", "tool", "task-1", 2, "Read", "{\"kind\":\"read\"}")),
                row_event(compaction_event("start", "c1", Some("started"), 3)),
                row_event(compaction_event("end", "c1", Some("completed"), 4)),
                row_event(event("next", "tool", "task-1", 5, "Read", "{\"kind\":\"read\"}")),
            ];
            let items = projection_with_options(&rows, &[], compress);
            assert_eq!(items.len(), 3);
            assert!(matches!(&items[0], ConversationItem::ProcessGroup { .. }));
            assert!(matches!(&items[1], ConversationItem::ToolGroup(values) if values.len() == 2));
            assert!(items[1].activity_tool_keys().is_empty());
            assert_eq!(visible_event_ids(&items).len(), 5);
            assert_eq!(items[1].stable_key(), "tool-group:start");
        }
    }

    #[::core::prelude::v1::test]
    fn compaction_completion_matches_across_intervening_activity_with_stable_ids() {
        let rows = vec![
            row_event(compaction_event("start", "c1", Some("started"), 1_000)),
            row_event(event("tool", "tool", "task-1", 2_000, "Read", "{}")),
            row_event(compaction_event("end", "c1", Some("completed"), 4_000)),
        ];
        let items = projection_with_options(&rows, &[], false);
        assert_eq!(items.len(), 2);
        let ConversationItem::ToolGroup(values) = &items[0] else { panic!("compaction group"); };
        assert_eq!(values.iter().map(|event| field(event, "id")).collect::<Vec<_>>(), vec!["start", "end"]);
        let values: Vec<_> = values.iter().map(|event| (**event).clone()).collect();
        assert!(!context_compaction(&values, true).unwrap().active);
        assert_eq!(items[0].stable_key(), "tool-group:start");
        assert_eq!(visible_event_ids(&items).len(), 3);
    }

    #[::core::prelude::v1::test]
    fn compaction_lifecycle_handles_duplicates_and_out_of_order_notifications() {
        let start = compaction_event("s1", "c1", Some("started"), 1_000);
        assert_eq!(context_compaction(&[start.clone()], true), Some(ContextCompaction {
            active: true, completed: false, duration_ms: None,
        }));
        let end = compaction_event("e1", "c1", Some("completed"), 4_000);
        let duplicate_start = compaction_event("s2", "c1", Some("started"), 2_000);
        let duplicate_end = compaction_event("e2", "c1", Some("completed"), 5_000);
        assert_eq!(context_compaction(&[end.clone(), duplicate_start, start.clone(), duplicate_end], true), Some(ContextCompaction {
            active: false, completed: true, duration_ms: Some(3_000),
        }));
        let inverted_end = compaction_event("early", "c1", Some("completed"), 500);
        assert_eq!(context_compaction(&[inverted_end, start.clone()], true).unwrap().duration_ms, None);
        assert_eq!(context_compaction(&[end], false).unwrap(), ContextCompaction {
            active: false, completed: true, duration_ms: None,
        });
        assert_eq!(context_compaction(&[start], false).unwrap(), ContextCompaction {
            active: false, completed: false, duration_ms: None,
        });
        let legacy = compaction_event("legacy", "c1", None, 1_000);
        assert_eq!(context_compaction(&[legacy], true).unwrap(), ContextCompaction {
            active: false, completed: false, duration_ms: None,
        });
        let mismatch = compaction_event("other", "c2", Some("completed"), 4_000);
        assert_eq!(context_compaction(&[compaction_event("s", "c1", Some("started"), 1_000), mismatch], true).unwrap().duration_ms, None);
    }

    #[::core::prelude::v1::test]
    fn compaction_animation_requires_the_current_user_turn() {
        let events = vec![Rc::new(compaction_event("s", "c1", Some("started"), 1_000))];
        assert!(context_compaction_running(true, &events, Some(900)));
        assert!(!context_compaction_running(true, &events, Some(1_001)));
        assert!(!context_compaction_running(true, &events, None));
        assert!(!context_compaction_running(false, &events, Some(900)));
        let tool = vec![Rc::new(event("tool", "tool", "task-1", 1, "Read", "{}"))];
        assert!(context_compaction_running(true, &tool, Some(2_000)));
    }

    fn scoped_compaction(id: &str, phase: &str, at: i64, turn: &str) -> Value {
        let mut event = compaction_event(id, "reused-item", Some(phase), at);
        let mut detail = parse_detail(&field(&event, "detail")).unwrap();
        detail["monitterTurnId"] = json!(turn);
        event["detail"] = json!(detail.to_string());
        event
    }

    #[::core::prelude::v1::test]
    fn compaction_peer_input_starts_current_scope_and_retires_prior_peer_scope() {
        let peer = json!({"role":"user","senderAgentId":"peer","collaborationId":"delivery-1","createdAt":100});
        let old_start = vec![Rc::new(compaction_event("old", "native-1", Some("started"), 110))];
        assert_eq!(context_compaction_boundary_at(&peer), Some(100));
        assert!(context_compaction_running(true, &old_start, context_compaction_boundary_at(&peer)));
        let next_peer = json!({"role":"user","senderAgentId":"peer","collaborationId":"delivery-2","createdAt":200});
        assert!(!context_compaction_running(true, &old_start, context_compaction_boundary_at(&next_peer)));
        let current = vec![Rc::new(compaction_event("current", "native-2", Some("started"), 210))];
        assert!(context_compaction_running(true, &current, context_compaction_boundary_at(&next_peer)));
        assert!(!context_compaction_running(true, &old_start, Some(110)), "timestamp ties cannot prove ordering");
    }

    #[::core::prelude::v1::test]
    fn compaction_local_final_is_boundary_but_peer_output_is_not() {
        let local_final = json!({"role":"assistant","phase":"final_answer","streamStatus":"complete","createdAt":200});
        assert_eq!(context_compaction_boundary_at(&local_final), Some(200));
        let old_start = vec![Rc::new(compaction_event("old", "native", Some("started"), 110))];
        assert!(!context_compaction_running(true, &old_start, context_compaction_boundary_at(&local_final)));
        for role in ["assistant", "system"] {
            let output = json!({"role":role,"phase":"final_answer","streamStatus":"complete","senderAgentId":"peer","collaborationId":"delivery","createdAt":200});
            assert_eq!(context_compaction_boundary_at(&output), None);
        }
    }

    #[::core::prelude::v1::test]
    fn compaction_native_item_reuse_is_partitioned_by_provider_turn_or_legacy_input() {
        let scoped_rows = vec![
            row_event(scoped_compaction("old", "started", 10, "turn-1")),
            row_event(scoped_compaction("new", "completed", 20, "turn-2")),
        ];
        let items = projection(&scoped_rows, &[]);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].stable_key(), "tool-group:old");
        assert_eq!(items[1].stable_key(), "tool-group:new");
        let legacy_rows = vec![
            row_event(compaction_event("old", "reused", Some("started"), 10)),
            TimelineRow::Message(Rc::new(json!({"id":"next-input","taskId":"task-1","role":"user","senderAgentId":"peer","createdAt":15}))),
            row_event(compaction_event("new", "reused", Some("completed"), 20)),
        ];
        let items = projection(&legacy_rows, &[]);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].stable_key(), "tool-group:old");
        assert_eq!(items[2].stable_key(), "tool-group:new");
        let rows = vec![
            row_event(compaction_event("s1", "reused", Some("started"), 10)),
            row_event(compaction_event("e1", "reused", Some("completed"), 20)),
            row_event(compaction_event("s2", "reused", Some("started"), 30)),
        ];
        assert_eq!(projection(&rows, &[]).len(), 2, "a completed legacy lifecycle cannot swallow a new start");
    }

    #[::core::prelude::v1::test]
    fn compaction_scoped_lifecycle_pairs_across_person_or_peer_steering() {
        for sender in [Value::Null, json!("peer")] {
            let rows = vec![
                row_event(scoped_compaction("start", "started", 10, "turn-1")),
                TimelineRow::Message(Rc::new(json!({"id":"steering","taskId":"task-1","role":"user","senderAgentId":sender,"createdAt":15}))),
                row_event(scoped_compaction("end", "completed", 20, "turn-1")),
            ];
            let items = projection(&rows, &[]);
            assert_eq!(items.len(), 2);
            let ConversationItem::ToolGroup(values) = &items[0] else { panic!("compaction group"); };
            assert_eq!(values.len(), 2);
            let events: Vec<_> = values.iter().map(|event| (**event).clone()).collect();
            assert_eq!(context_compaction(&events, false).unwrap().duration_ms, Some(10));
        }
    }

    #[::core::prelude::v1::test]
    fn native_subagent_envelopes_share_one_group_entry() {
        let rows = vec![
            row_event(event(
                "a",
                "tool",
                "task-1",
                10,
                "Spawn",
                "{\"activity\":{\"type\":\"collabAgentToolCall\",\"id\":\"x\",\"tool\":\"spawnAgent\",\"status\":\"inProgress\"}}",
            )),
            row_event(event(
                "b",
                "tool",
                "task-1",
                20,
                "Spawn",
                "{\"activity\":{\"type\":\"collabAgentToolCall\",\"id\":\"x\",\"tool\":\"spawnAgent\",\"status\":\"completed\"}}",
            )),
        ];
        let items = projection(&rows, &[]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].stable_key(), "tool-group:a");
    }

    #[::core::prelude::v1::test]
    fn is_request_boundary_matches_known_markers() {
        let items = vec![
            ConversationItem::Activity(event(
                "a",
                "status",
                "task-1",
                10,
                CANCELLATION_EVENT_TITLE,
                "",
            ).into()),
            ConversationItem::Message(
                json!({"id":"m1","createdAt":20,"role":"system","taskId":"task-1","text":"Context Cleared"}).into(),
            ),
        ];
        assert!(is_request_boundary(&items[0]));
        assert!(is_request_boundary(&items[1]));
    }

    #[::core::prelude::v1::test]
    fn has_active_output_returns_true_for_trailing_reasoning_or_tool() {
        let items = vec![
            ConversationItem::Message(
                json!({"id":"m1","createdAt":10,"role":"user","taskId":"task-1","text":"hi"})
                    .into(),
            ),
            ConversationItem::ReasoningGroup(vec![
                event(
                    "a",
                    "reasoning",
                    "task-1",
                    15,
                    "Thinking",
                    "{\"summary\":\"x\"}",
                )
                .into(),
            ]),
        ];
        assert!(has_active_output(&items));
        let items = vec![ConversationItem::Message(
            json!({"id":"m1","createdAt":10,"role":"user","taskId":"task-1","text":"hi"}).into(),
        )];
        assert!(!has_active_output(&items));
    }

    #[::core::prelude::v1::test]
    fn tool_family_matches_across_spaces_and_underscores() {
        let a = tool_family(&tool_identity(&event(
            "a",
            "tool",
            "task-1",
            10,
            "Run command",
            "{\"kind\":\"command_execution\"}",
        )));
        let b = tool_family(&tool_identity(&event(
            "b",
            "tool",
            "task-1",
            20,
            "Run command",
            "{\"kind\":\"command_execution\"}",
        )));
        assert_eq!(a, b);
        assert_eq!(a, "command_execution");
    }

    #[::core::prelude::v1::test]
    fn connector_family_groups_mcp_namespaces() {
        let identity = tool_identity(&event(
            "c",
            "tool",
            "task-1",
            30,
            "Tool",
            "{\"tool\":\"mcp__gbrain__search_pages\"}",
        ));
        let family = tool_family(&identity);
        assert_eq!(family, "gbrain");
    }

    fn message_value(task_id: &str, role: &str, created_at: i64) -> Rc<Value> {
        Rc::new(json!({"taskId": task_id, "role": role, "createdAt": created_at}))
    }

    #[::core::prelude::v1::test]
    fn message_boundaries_binary_search_matches_latest_prior_input() {
        // Deliberately unsorted, with non-boundary roles and a second task.
        let messages = vec![
            message_value("task-1", "user", 300),
            message_value("task-2", "system", 150),
            message_value("task-1", "system", 100),
            message_value("task-1", "assistant", 250),
            message_value("task-1", "user", 200),
            message_value("task-3", "user", -20),
        ];
        let boundaries = index_message_boundaries(&messages);
        assert_eq!(boundaries["task-1"], vec![100, 200, 300]);
        assert_eq!(boundary_for_event(&boundaries, "task-1", 99), -1);
        assert_eq!(boundary_for_event(&boundaries, "task-1", 100), 100);
        assert_eq!(boundary_for_event(&boundaries, "task-1", 199), 100);
        assert_eq!(boundary_for_event(&boundaries, "task-1", 260), 200);
        assert_eq!(boundary_for_event(&boundaries, "task-1", 9_000), 300);
        assert_eq!(boundary_for_event(&boundaries, "task-2", 149), -1);
        assert_eq!(boundary_for_event(&boundaries, "task-2", 150), 150);
        assert_eq!(boundary_for_event(&boundaries, "missing", 500), -1);
        assert_eq!(boundary_for_event(&boundaries, "task-3", 0), -1);
    }

    fn acp_rows(encode: impl Fn(Value) -> String) -> Vec<TimelineRow> {
        let update = |id: &str, at: i64, kind: &str, body: Value| {
            let mut body = body;
            body["sessionUpdate"] = json!(kind);
            body["toolCallId"] = json!("call-1");
            row_event(event(
                id,
                "tool",
                "task-1",
                at,
                "ACP tool activity",
                &encode(json!({"sessionId": "session-1", "update": body})),
            ))
        };
        vec![
            row_message("m1", 5, "user", "task-1"),
            update("a", 10, "tool_call", json!({"title": "Read", "status": "pending"})),
            update("b", 11, "tool_call_update", json!({"status": "in_progress"})),
            update("c", 12, "tool_call_update", json!({"status": "completed"})),
            row_message("m2", 20, "user", "task-1"),
            update("d", 30, "tool_call", json!({"title": "Read again"})),
        ]
    }

    fn tool_rows(items: &[ConversationItem]) -> Vec<Rc<Value>> {
        items
            .iter()
            .filter_map(|item| match item {
                ConversationItem::ToolGroup(values) => Some(values.clone()),
                _ => None,
            })
            .flatten()
            .collect()
    }

    #[::core::prelude::v1::test]
    fn coalesced_acp_updates_respect_boundaries_and_ignore_transport_encoding() {
        let single = tool_rows(&projection(&acp_rows(|value| value.to_string()), &[]));
        let double = tool_rows(&projection(
            &acp_rows(|value| Value::String(value.to_string()).to_string()),
            &[],
        ));
        for rows in [&single, &double] {
            assert_eq!(
                rows.iter().map(|row| field(row, "id")).collect::<Vec<_>>(),
                vec!["c", "d"]
            );
            assert_eq!(rows[0]["createdAt"].as_i64(), Some(10));
            assert_eq!(field(&rows[0], "title"), "Read");
            let update = acp_update(&rows[0]).unwrap();
            assert_eq!(update["status"], "completed");
            assert_eq!(update["title"], "Read");
        }
        // The merged row is rebuilt from the decoded payload in both cases.
        assert_eq!(single[0], double[0]);
        assert_eq!(
            parse_detail(&field(&single[1], "detail")),
            parse_detail(&field(&double[1], "detail"))
        );
    }

    #[::core::prelude::v1::test]
    fn projection_decodes_each_event_detail_once() {
        let mut rows = acp_rows(|value| Value::String(value.to_string()).to_string());
        rows.push(row_event(event(
            "r",
            "reasoning",
            "task-1",
            40,
            "Thinking",
            r#"{"summary":"why"}"#,
        )));
        for (id, at, status) in [("s1", 50, "started"), ("s2", 51, "completed")] {
            rows.push(row_event(event(
                id,
                "subagent",
                "task-1",
                at,
                "Subagent",
                &json!({"type":"collabAgentToolCall","id":"native","status":status}).to_string(),
            )));
        }
        rows.push(row_event(compaction_event("x", "c1", Some("started"), 60)));
        let event_rows = rows
            .iter()
            .filter(|row| matches!(row, TimelineRow::Activity(_)))
            .count();
        DETAIL_PARSES.with(|count| count.set(0));
        let items = projection(&rows, &[]);
        assert!(!items.is_empty());
        assert_eq!(DETAIL_PARSES.with(|count| count.get()), event_rows);
    }

    #[::core::prelude::v1::test]
    fn detail_cache_reuses_a_decode_for_the_same_row() {
        let details = DetailCache::default();
        let row = Rc::new(event("a", "tool", "task-1", 1, "Read", r#"{"type":"x"}"#));
        let first = details.get(&row);
        assert!(Rc::ptr_eq(&first, &details.get(&row)));
        let mut rewritten = row.clone();
        Rc::make_mut(&mut rewritten)["createdAt"] = json!(2);
        assert!(!Rc::ptr_eq(&row, &rewritten));
        details.alias(&row, &rewritten);
        assert!(Rc::ptr_eq(&first, &details.get(&rewritten)));
    }
}
