//! Small worker-built inputs consumed by the desktop shell. Transcript bodies
//! and activity payloads publish directly to their retained child entities.
use crate::dock_task_tabs::TaskTabs;
use monitter_lib::model::{
    Agent, ApprovalRequest, Channel, DecisionBackendSelection, Host, JevRoutingMode, Project,
    QuotaResumePolicy, Settings, Snapshot, Task,
};
use serde_json::Value;
use std::collections::HashSet;
use std::sync::Arc;

const STALE_TASK_AGE_MS: i64 = 4 * 60 * 60 * 1000;

fn float_bits(value: f64) -> u64 {
    if value == 0.0 {
        0.0_f64.to_bits()
    } else {
        value.to_bits()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ScalarValue {
    Null,
    Bool(bool),
    Int(i64),
    Uint(u64),
    FloatBits(u64),
    Str(String),
}

impl ScalarValue {
    fn from_json(value: &Value) -> Self {
        match value {
            Value::Null => Self::Null,
            Value::Bool(b) => Self::Bool(*b),
            Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    Self::Int(i)
                } else if let Some(u) = n.as_u64() {
                    Self::Uint(u)
                } else {
                    Self::FloatBits(float_bits(n.as_f64().unwrap_or(0.0)))
                }
            }
            Value::String(s) => Self::Str(s.clone()),
            Value::Array(_) | Value::Object(_) => Self::Null,
        }
    }

    fn matches(&self, value: &Value) -> bool {
        match (self, value) {
            (Self::Null, Value::Null) => true,
            (Self::Bool(a), Value::Bool(b)) => a == b,
            (Self::Int(a), Value::Number(n)) => n.as_i64() == Some(*a),
            (Self::Uint(a), Value::Number(n)) => n.as_i64().is_none() && n.as_u64() == Some(*a),
            (Self::FloatBits(bits), Value::Number(n)) => {
                n.as_i64().is_none()
                    && n.as_u64().is_none()
                    && n.as_f64().is_some_and(|f| float_bits(f) == *bits)
            }
            (Self::Str(a), Value::String(b)) => a == b,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum SettingsValue {
    #[default]
    Null,
    Bool(bool),
    Int(i64),
    Uint(u64),
    FloatBits(u64),
    Str(String),
    Array(Vec<SettingsValue>),
    Object(Vec<(String, SettingsValue)>),
}

impl SettingsValue {
    fn from_json(value: &Value) -> Self {
        match value {
            Value::Null => Self::Null,
            Value::Bool(b) => Self::Bool(*b),
            Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    Self::Int(i)
                } else if let Some(u) = n.as_u64() {
                    Self::Uint(u)
                } else {
                    Self::FloatBits(float_bits(n.as_f64().unwrap_or(0.0)))
                }
            }
            Value::String(s) => Self::Str(s.clone()),
            Value::Array(items) => Self::Array(items.iter().map(Self::from_json).collect()),
            Value::Object(map) => {
                let mut entries: Vec<(String, SettingsValue)> = map
                    .iter()
                    .map(|(k, v)| (k.clone(), Self::from_json(v)))
                    .collect();
                if !entries.windows(2).all(|pair| pair[0].0 <= pair[1].0) {
                    entries.sort_by(|a, b| a.0.cmp(&b.0));
                }
                Self::Object(entries)
            }
        }
    }

    fn matches(&self, value: &Value) -> bool {
        match (self, value) {
            (Self::Null, Value::Null) => true,
            (Self::Bool(a), Value::Bool(b)) => a == b,
            (Self::Int(a), Value::Number(n)) => n.as_i64() == Some(*a),
            (Self::Uint(a), Value::Number(n)) => n.as_i64().is_none() && n.as_u64() == Some(*a),
            (Self::FloatBits(bits), Value::Number(n)) => {
                n.as_i64().is_none()
                    && n.as_u64().is_none()
                    && n.as_f64().is_some_and(|f| float_bits(f) == *bits)
            }
            (Self::Str(a), Value::String(b)) => a == b,
            (Self::Array(a), Value::Array(b)) => {
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(lhs, rhs)| lhs.matches(rhs))
            }
            (Self::Object(a), Value::Object(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .all(|(ak, av)| b.get(ak).is_some_and(|bv| av.matches(bv)))
            }
            _ => false,
        }
    }
}

fn is_shell_field(key: &str, value: &Value, is_tasks: bool) -> bool {
    // Prompts and document bodies never participate in shell rendering.
    // Task activity timestamps are represented by exact display buckets and
    // relative order below, since raw updatedAt advances on every token flush.
    !matches!(
        key,
        "prompt" | "systemPrompt" | "instructions" | "text" | "description"
    ) && !(is_tasks && matches!(key, "updatedAt" | "lastActivityAt"))
        && !value.is_object()
        && !value.is_array()
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ShellRow {
    fields: Vec<(String, ScalarValue)>,
}

impl ShellRow {
    fn from_json(row: &Value, is_tasks: bool) -> Self {
        let mut fields: Vec<(String, ScalarValue)> = row
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(key, value)| is_shell_field(key, value, is_tasks))
            .map(|(key, value)| (key.clone(), ScalarValue::from_json(value)))
            .collect();
        if !fields.windows(2).all(|pair| pair[0].0 <= pair[1].0) {
            fields.sort_by(|a, b| a.0.cmp(&b.0));
        }
        Self { fields }
    }

    fn matches(&self, row: &Value, is_tasks: bool) -> bool {
        let Some(object) = row.as_object() else {
            return self.fields.is_empty();
        };
        let mut filtered = object
            .iter()
            .filter(|(key, value)| is_shell_field(key, value, is_tasks));
        let mut count = 0usize;
        while let Some((key, value)) = filtered.next() {
            count += 1;
            let matched = self
                .fields
                .get(count - 1)
                .is_some_and(|(k, v)| k == key && v.matches(value));
            if !matched {
                let total = count + filtered.count();
                return total == self.fields.len()
                    && self.fields.iter().all(|(k, v)| {
                        object
                            .get(k)
                            .is_some_and(|val| is_shell_field(k, val, is_tasks) && v.matches(val))
                    });
            }
        }
        count == self.fields.len()
    }
}

fn collection_from_json(value: &Value, is_tasks: bool) -> Vec<ShellRow> {
    value
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|row| ShellRow::from_json(row, is_tasks))
        .collect()
}

fn collection_matches(rows: &[ShellRow], value: &Value, is_tasks: bool) -> bool {
    let incoming = value.as_array().map(Vec::as_slice).unwrap_or_default();
    rows.len() == incoming.len()
        && rows
            .iter()
            .zip(incoming.iter())
            .all(|(old, row)| old.matches(row, is_tasks))
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ApprovalRow {
    id: ScalarValue,
    task_id: ScalarValue,
    status: ScalarValue,
    has_input: bool,
}

impl ApprovalRow {
    fn from_json(request: &Value) -> Self {
        Self {
            id: ScalarValue::from_json(&request["id"]),
            task_id: ScalarValue::from_json(&request["taskId"]),
            status: ScalarValue::from_json(&request["status"]),
            has_input: !request["input"].is_null(),
        }
    }

    fn matches(&self, request: &Value) -> bool {
        self.id.matches(&request["id"])
            && self.task_id.matches(&request["taskId"])
            && self.status.matches(&request["status"])
            && self.has_input == !request["input"].is_null()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct JsonShellMetadata {
    settings: SettingsValue,
    tasks: Vec<ShellRow>,
    agents: Vec<ShellRow>,
    projects: Vec<ShellRow>,
    hosts: Vec<ShellRow>,
    channels: Vec<ShellRow>,
    approvals: Vec<ApprovalRow>,
}

impl JsonShellMetadata {
    fn from_json(snapshot: &Value) -> Self {
        // The sidebar approval block reads only identity, pending status and
        // whether this is an input form. Payload bodies remain child-owned.
        let approvals = snapshot["approvalRequests"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .map(ApprovalRow::from_json)
            .collect();
        Self {
            settings: SettingsValue::from_json(&snapshot["settings"]),
            tasks: collection_from_json(&snapshot["tasks"], true),
            agents: collection_from_json(&snapshot["agents"], false),
            projects: collection_from_json(&snapshot["projects"], false),
            hosts: collection_from_json(&snapshot["hosts"], false),
            channels: collection_from_json(&snapshot["channels"], false),
            approvals,
        }
    }

    fn matches(&self, snapshot: &Value) -> bool {
        let approvals = snapshot["approvalRequests"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        self.settings.matches(&snapshot["settings"])
            && collection_matches(&self.tasks, &snapshot["tasks"], true)
            && collection_matches(&self.agents, &snapshot["agents"], false)
            && collection_matches(&self.projects, &snapshot["projects"], false)
            && collection_matches(&self.hosts, &snapshot["hosts"], false)
            && collection_matches(&self.channels, &snapshot["channels"], false)
            && self.approvals.len() == approvals.len()
            && self
                .approvals
                .iter()
                .zip(approvals.iter())
                .all(|(old, request)| old.matches(request))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TypedTaskRow {
    id: String,
    agent_id: String,
    title: String,
    native_session_id: Option<String>,
    status: String,
    archived: bool,
    pinned: bool,
    created_at: i64,
    parent_task_id: Option<String>,
    channel_id: Option<String>,
    host_id: String,
    cwd: String,
    provider: String,
    codex_home: Option<String>,
    model: String,
    sandbox: String,
    project_id: Option<String>,
    archived_agent_name: Option<String>,
}

impl TypedTaskRow {
    fn from_task(task: &Task) -> Self {
        let Task {
            id,
            agent_id,
            title,
            native_session_id,
            status,
            archived,
            pinned,
            created_at,
            updated_at: _,
            parent_task_id,
            channel_id,
            host_id,
            cwd,
            provider,
            codex_home,
            model,
            model_settings: _,
            sandbox,
            project_id,
            acp: _,
            archived_agent_name,
            agent_worktree: _,
            quota_resume: _,
        } = task;
        Self {
            id: id.clone(),
            agent_id: agent_id.clone(),
            title: title.clone(),
            native_session_id: native_session_id.clone(),
            status: status.clone(),
            archived: *archived,
            pinned: *pinned,
            created_at: *created_at,
            parent_task_id: parent_task_id.clone(),
            channel_id: channel_id.clone(),
            host_id: host_id.clone(),
            cwd: cwd.clone(),
            provider: provider.clone(),
            codex_home: codex_home.clone(),
            model: model.clone(),
            sandbox: sandbox.clone(),
            project_id: project_id.clone(),
            archived_agent_name: archived_agent_name.clone(),
        }
    }

    fn matches(&self, task: &Task) -> bool {
        let Task {
            id,
            agent_id,
            title,
            native_session_id,
            status,
            archived,
            pinned,
            created_at,
            updated_at: _,
            parent_task_id,
            channel_id,
            host_id,
            cwd,
            provider,
            codex_home,
            model,
            model_settings: _,
            sandbox,
            project_id,
            acp: _,
            archived_agent_name,
            agent_worktree: _,
            quota_resume: _,
        } = task;
        self.id == *id
            && self.agent_id == *agent_id
            && self.title == *title
            && self.native_session_id == *native_session_id
            && self.status == *status
            && self.archived == *archived
            && self.pinned == *pinned
            && self.created_at == *created_at
            && self.parent_task_id == *parent_task_id
            && self.channel_id == *channel_id
            && self.host_id == *host_id
            && self.cwd == *cwd
            && self.provider == *provider
            && self.codex_home == *codex_home
            && self.model == *model
            && self.sandbox == *sandbox
            && self.project_id == *project_id
            && self.archived_agent_name == *archived_agent_name
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TypedAgentRow {
    id: String,
    name: String,
    provider: String,
    model: String,
    host_id: String,
    cwd: String,
    codex_home: Option<String>,
    color: String,
    sandbox: String,
    avatar: Option<String>,
    collaboration_enabled: bool,
    terminal_execution_enabled: bool,
    auto_resume_after_quota_exhaustions: Option<QuotaResumePolicy>,
    jev_routing: JevRoutingMode,
    jev_decisions_enabled: bool,
    decision_backend: DecisionBackendSelection,
    internal: bool,
}

impl TypedAgentRow {
    fn from_agent(agent: &Agent) -> Self {
        let Agent {
            id,
            name,
            description: _,
            instructions: _,
            provider,
            model,
            host_id,
            cwd,
            codex_home,
            color,
            sandbox,
            avatar,
            expertise: _,
            responsibilities: _,
            skills: _,
            collaboration_enabled,
            terminal_execution_enabled,
            auto_resume_after_quota_exhaustions,
            jev_routing,
            jev_model_tiers: _,
            jev_decisions_enabled,
            decision_backend,
            acp: _,
            internal,
            model_curation: _,
        } = agent;
        Self {
            id: id.clone(),
            name: name.clone(),
            provider: provider.clone(),
            model: model.clone(),
            host_id: host_id.clone(),
            cwd: cwd.clone(),
            codex_home: codex_home.clone(),
            color: color.clone(),
            sandbox: sandbox.clone(),
            avatar: avatar.clone(),
            collaboration_enabled: *collaboration_enabled,
            terminal_execution_enabled: *terminal_execution_enabled,
            auto_resume_after_quota_exhaustions: *auto_resume_after_quota_exhaustions,
            jev_routing: *jev_routing,
            jev_decisions_enabled: *jev_decisions_enabled,
            decision_backend: *decision_backend,
            internal: *internal,
        }
    }

    fn matches(&self, agent: &Agent) -> bool {
        let Agent {
            id,
            name,
            description: _,
            instructions: _,
            provider,
            model,
            host_id,
            cwd,
            codex_home,
            color,
            sandbox,
            avatar,
            expertise: _,
            responsibilities: _,
            skills: _,
            collaboration_enabled,
            terminal_execution_enabled,
            auto_resume_after_quota_exhaustions,
            jev_routing,
            jev_model_tiers: _,
            jev_decisions_enabled,
            decision_backend,
            acp: _,
            internal,
            model_curation: _,
        } = agent;
        self.id == *id
            && self.name == *name
            && self.provider == *provider
            && self.model == *model
            && self.host_id == *host_id
            && self.cwd == *cwd
            && self.codex_home == *codex_home
            && self.color == *color
            && self.sandbox == *sandbox
            && self.avatar == *avatar
            && self.collaboration_enabled == *collaboration_enabled
            && self.terminal_execution_enabled == *terminal_execution_enabled
            && self.auto_resume_after_quota_exhaustions == *auto_resume_after_quota_exhaustions
            && self.jev_routing == *jev_routing
            && self.jev_decisions_enabled == *jev_decisions_enabled
            && self.decision_backend == *decision_backend
            && self.internal == *internal
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TypedProjectRow {
    build_management_enabled: bool,
    agent_worktrees_enabled: bool,
    id: String,
    name: String,
    icon: String,
    color: String,
    board_guidance_text: Option<String>,
    ideas_revision: u64,
}

impl TypedProjectRow {
    fn from_project(project: &Project) -> Self {
        let Project {
            build_management_enabled,
            agent_worktrees_enabled,
            id,
            name,
            description: _,
            icon,
            color,
            workspaces: _,
            board_guidance_text,
            ideas: _,
            ideas_revision,
        } = project;
        Self {
            build_management_enabled: *build_management_enabled,
            agent_worktrees_enabled: *agent_worktrees_enabled,
            id: id.clone(),
            name: name.clone(),
            icon: icon.clone(),
            color: color.clone(),
            board_guidance_text: board_guidance_text.clone(),
            ideas_revision: *ideas_revision,
        }
    }

    fn matches(&self, project: &Project) -> bool {
        let Project {
            build_management_enabled,
            agent_worktrees_enabled,
            id,
            name,
            description: _,
            icon,
            color,
            workspaces: _,
            board_guidance_text,
            ideas: _,
            ideas_revision,
        } = project;
        self.build_management_enabled == *build_management_enabled
            && self.agent_worktrees_enabled == *agent_worktrees_enabled
            && self.id == *id
            && self.name == *name
            && self.icon == *icon
            && self.color == *color
            && self.board_guidance_text == *board_guidance_text
            && self.ideas_revision == *ideas_revision
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TypedChannelRow {
    id: String,
    name: String,
    agent_conversation_enabled: bool,
    agent_conversation_turn_limit: u32,
    agent_conversation_turns_used: u32,
    agent_conversation_paused: bool,
}

impl TypedChannelRow {
    fn from_channel(channel: &Channel) -> Self {
        let Channel {
            id,
            name,
            description: _,
            agent_ids: _,
            messages: _,
            agent_conversation_enabled,
            agent_conversation_turn_limit,
            agent_conversation_turns_used,
            agent_conversation_paused,
        } = channel;
        Self {
            id: id.clone(),
            name: name.clone(),
            agent_conversation_enabled: *agent_conversation_enabled,
            agent_conversation_turn_limit: *agent_conversation_turn_limit,
            agent_conversation_turns_used: *agent_conversation_turns_used,
            agent_conversation_paused: *agent_conversation_paused,
        }
    }

    fn matches(&self, channel: &Channel) -> bool {
        let Channel {
            id,
            name,
            description: _,
            agent_ids: _,
            messages: _,
            agent_conversation_enabled,
            agent_conversation_turn_limit,
            agent_conversation_turns_used,
            agent_conversation_paused,
        } = channel;
        self.id == *id
            && self.name == *name
            && self.agent_conversation_enabled == *agent_conversation_enabled
            && self.agent_conversation_turn_limit == *agent_conversation_turn_limit
            && self.agent_conversation_turns_used == *agent_conversation_turns_used
            && self.agent_conversation_paused == *agent_conversation_paused
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TypedApprovalRow {
    id: String,
    task_id: String,
    status: String,
    has_input: bool,
}

impl TypedApprovalRow {
    fn from_approval(request: &ApprovalRequest) -> Self {
        Self {
            id: request.id.clone(),
            task_id: request.task_id.clone(),
            status: request.status.clone(),
            has_input: request.input.is_some(),
        }
    }

    fn matches(&self, request: &ApprovalRequest) -> bool {
        self.id == request.id
            && self.task_id == request.task_id
            && self.status == request.status
            && self.has_input == request.input.is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TypedShellMetadata {
    settings: Settings,
    tasks: Vec<TypedTaskRow>,
    agents: Vec<TypedAgentRow>,
    projects: Vec<TypedProjectRow>,
    hosts: Vec<Host>,
    channels: Vec<TypedChannelRow>,
    approvals: Vec<TypedApprovalRow>,
}

impl TypedShellMetadata {
    fn from_snapshot(snapshot: &Snapshot, internal_agents: &HashSet<&str>) -> Self {
        Self {
            settings: snapshot.settings.clone(),
            tasks: snapshot
                .tasks
                .iter()
                .filter(|task| !internal_agents.contains(task.agent_id.as_str()))
                .map(TypedTaskRow::from_task)
                .collect(),
            agents: snapshot
                .agents
                .iter()
                .map(TypedAgentRow::from_agent)
                .collect(),
            projects: snapshot
                .projects
                .iter()
                .map(TypedProjectRow::from_project)
                .collect(),
            hosts: snapshot.hosts.clone(),
            channels: snapshot
                .channels
                .iter()
                .map(TypedChannelRow::from_channel)
                .collect(),
            approvals: snapshot
                .approval_requests
                .iter()
                .map(TypedApprovalRow::from_approval)
                .collect(),
        }
    }

    fn matches(&self, snapshot: &Snapshot, internal_agents: &HashSet<&str>) -> bool {
        if self.settings != snapshot.settings
            || self.agents.len() != snapshot.agents.len()
            || self.projects.len() != snapshot.projects.len()
            || self.hosts != snapshot.hosts
            || self.channels.len() != snapshot.channels.len()
            || self.approvals.len() != snapshot.approval_requests.len()
        {
            return false;
        }
        let mut visible_tasks = 0usize;
        for task in &snapshot.tasks {
            if internal_agents.contains(task.agent_id.as_str()) {
                continue;
            }
            if !self
                .tasks
                .get(visible_tasks)
                .is_some_and(|old| old.matches(task))
            {
                return false;
            }
            visible_tasks += 1;
        }
        visible_tasks == self.tasks.len()
            && self
                .agents
                .iter()
                .zip(snapshot.agents.iter())
                .all(|(old, agent)| old.matches(agent))
            && self
                .projects
                .iter()
                .zip(snapshot.projects.iter())
                .all(|(old, project)| old.matches(project))
            && self
                .channels
                .iter()
                .zip(snapshot.channels.iter())
                .all(|(old, channel)| old.matches(channel))
            && self
                .approvals
                .iter()
                .zip(snapshot.approval_requests.iter())
                .all(|(old, request)| old.matches(request))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ShellMetadata {
    Json(JsonShellMetadata),
    Typed(TypedShellMetadata),
}

impl Default for ShellMetadata {
    fn default() -> Self {
        Self::Json(JsonShellMetadata::default())
    }
}

impl ShellMetadata {
    fn from_json(snapshot: &Value) -> Self {
        Self::Json(JsonShellMetadata::from_json(snapshot))
    }

    fn matches_json(&self, snapshot: &Value) -> bool {
        match self {
            Self::Json(meta) => meta.matches(snapshot),
            Self::Typed(_) => false,
        }
    }

    fn from_typed(snapshot: &Snapshot, internal_agents: &HashSet<&str>) -> Self {
        Self::Typed(TypedShellMetadata::from_snapshot(snapshot, internal_agents))
    }

    fn matches_typed(&self, snapshot: &Snapshot, internal_agents: &HashSet<&str>) -> bool {
        match self {
            Self::Typed(meta) => meta.matches(snapshot, internal_agents),
            Self::Json(_) => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RelativeTimeBucket {
    Now,
    Minutes(i64),
    Hours(i64),
}

impl RelativeTimeBucket {
    fn from_age_ms(age: i64) -> Self {
        // Match shell::relative_task_time rounding, so continuous tokens
        // stay "now" without invalidating the root on every timestamp.
        let minutes = age.saturating_add(30_000) / 60_000;
        if minutes < 1 {
            Self::Now
        } else if minutes < 60 {
            Self::Minutes(minutes)
        } else {
            Self::Hours(minutes.saturating_add(30) / 60)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TaskActivityRow {
    id: ScalarValue,
    bucket: RelativeTimeBucket,
    stale: bool,
}

fn typed_task_activity_at(task: &Task) -> i64 {
    if task.updated_at > 0 {
        task.updated_at
    } else {
        task.created_at
    }
}

fn prepare_activity_typed(
    snapshot: &Snapshot,
    internal_agents: &HashSet<&str>,
    previous: Option<&Arc<Vec<TaskActivityRow>>>,
    now: i64,
) -> Arc<Vec<TaskActivityRow>> {
    let mut ordered: Vec<&Task> = snapshot
        .tasks
        .iter()
        .filter(|task| !internal_agents.contains(task.agent_id.as_str()) && !task.archived)
        .collect();
    ordered.sort_by_key(|task| std::cmp::Reverse(typed_task_activity_at(task)));
    if let Some(prev) = previous.filter(|prev| {
        prev.len() == ordered.len()
            && prev.iter().zip(ordered.iter()).all(|(old, task)| {
                let age = now.saturating_sub(typed_task_activity_at(task)).max(0);
                matches!(&old.id, ScalarValue::Str(id) if id == &task.id)
                    && old.bucket == RelativeTimeBucket::from_age_ms(age)
                    && old.stale == (age > STALE_TASK_AGE_MS)
            })
    }) {
        return prev.clone();
    }
    let rows = ordered
        .iter()
        .map(|task| {
            let age = now.saturating_sub(typed_task_activity_at(task)).max(0);
            TaskActivityRow {
                id: ScalarValue::Str(task.id.clone()),
                bucket: RelativeTimeBucket::from_age_ms(age),
                stale: age > STALE_TASK_AGE_MS,
            }
        })
        .collect();
    Arc::new(rows)
}

fn task_activity_at(task: &Value) -> i64 {
    task["updatedAt"]
        .as_i64()
        .filter(|at| *at > 0)
        .or_else(|| task["createdAt"].as_i64())
        .unwrap_or(0)
}

fn prepare_activity(
    snapshot: &Value,
    previous: Option<&Arc<Vec<TaskActivityRow>>>,
    now: i64,
) -> Arc<Vec<TaskActivityRow>> {
    let mut ordered: Vec<&Value> = snapshot["tasks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|task| task["archived"] != true && task["internal"] != true)
        .collect();
    ordered.sort_by_key(|task| std::cmp::Reverse(task_activity_at(task)));
    if let Some(prev) = previous.filter(|prev| {
        prev.len() == ordered.len()
            && prev.iter().zip(ordered.iter()).all(|(old, task)| {
                let age = now.saturating_sub(task_activity_at(task)).max(0);
                old.id.matches(&task["id"])
                    && old.bucket == RelativeTimeBucket::from_age_ms(age)
                    && old.stale == (age > STALE_TASK_AGE_MS)
            })
    }) {
        return prev.clone();
    }
    let rows = ordered
        .iter()
        .map(|task| {
            let age = now.saturating_sub(task_activity_at(task)).max(0);
            TaskActivityRow {
                id: ScalarValue::from_json(&task["id"]),
                bucket: RelativeTimeBucket::from_age_ms(age),
                stale: age > STALE_TASK_AGE_MS,
            }
        })
        .collect();
    Arc::new(rows)
}

#[derive(Clone, Default)]
pub(crate) struct ShellInputs {
    metadata: Arc<ShellMetadata>,
    activity: Arc<Vec<TaskActivityRow>>,
    pub(crate) task_tabs: TaskTabs,
}

impl std::fmt::Debug for ShellInputs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShellInputs")
            .field("metadata", &self.metadata)
            .field("activity", &self.activity)
            .finish_non_exhaustive()
    }
}

impl PartialEq for ShellInputs {
    fn eq(&self, other: &Self) -> bool {
        self.structural_eq(other)
            && (Arc::ptr_eq(&self.activity, &other.activity) || self.activity == other.activity)
            && (self.task_tabs.same_publication(&other.task_tabs)
                || self.task_tabs == other.task_tabs)
    }
}

impl Eq for ShellInputs {}

impl ShellInputs {
    pub(crate) fn structural_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.metadata, &other.metadata) || self.metadata == other.metadata
    }

    fn prepare_at(snapshot: &Value, previous: Option<&Self>, now: i64) -> Self {
        let metadata = if let Some(prev) = previous.filter(|prev| prev.metadata.matches_json(snapshot)) {
            prev.metadata.clone()
        } else {
            Arc::new(ShellMetadata::from_json(snapshot))
        };
        let activity = prepare_activity(snapshot, previous.map(|prev| &prev.activity), now);
        let task_tabs = TaskTabs::prepare(snapshot, previous.map(|previous| &previous.task_tabs));
        Self {
            metadata,
            activity,
            task_tabs,
        }
    }

    fn prepare_typed_at(snapshot: &Snapshot, previous: Option<&Self>, now: i64) -> Self {
        let internal_agents: HashSet<&str> = snapshot
            .agents
            .iter()
            .filter(|agent| agent.internal)
            .map(|agent| agent.id.as_str())
            .collect();
        let metadata = if let Some(prev) =
            previous.filter(|prev| prev.metadata.matches_typed(snapshot, &internal_agents))
        {
            prev.metadata.clone()
        } else {
            Arc::new(ShellMetadata::from_typed(snapshot, &internal_agents))
        };
        let activity = prepare_activity_typed(
            snapshot,
            &internal_agents,
            previous.map(|prev| &prev.activity),
            now,
        );
        let task_tabs =
            TaskTabs::prepare_typed(snapshot, previous.map(|previous| &previous.task_tabs));
        Self {
            metadata,
            activity,
            task_tabs,
        }
    }

    pub(crate) fn prepare(snapshot: &Value, previous: Option<&Self>) -> Self {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
            .min(i64::MAX as u128) as i64;
        Self::prepare_at(snapshot, previous, now)
    }

    pub(crate) fn prepare_typed(snapshot: &Snapshot, previous: Option<&Self>) -> Self {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
            .min(i64::MAX as u128) as i64;
        Self::prepare_typed_at(snapshot, previous, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn settings_can_change_without_invalidating_dock_tabs() {
        let mut snapshot = json!({
            "settings":{"theme":"dark"},
            "tasks":[{"id":"a", "title":"A", "status":"running"}]
        });
        let previous = ShellInputs::prepare(&snapshot, None);
        snapshot["settings"]["theme"] = json!("light");
        let next = ShellInputs::prepare(&snapshot, Some(&previous));
        assert!(!next.structural_eq(&previous));
        assert!(next.task_tabs.same_publication(&previous.task_tabs));
    }

    #[test]
    fn streaming_ticks_and_ignored_bodies_reuse_typed_shell_inputs() {
        let now = 1_700_000_000_000_i64;
        let mut snapshot = json!({
            "settings": {"theme": "dark", "nested": {"scale": 1.0}},
            "tasks": [{
                "id": "t1",
                "title": "Streaming",
                "status": "running",
                "updatedAt": now - 5_000,
                "lastActivityAt": now - 5_000,
                "prompt": "initial prompt",
                "metadata": {"ignored": true}
            }],
            "agents": [{"id": "a1", "name": "Codex", "systemPrompt": "old"}],
            "channels": [{"id": "c1", "name": "General", "description": "old", "messages": [{"id": "m1", "text": "a"}]}],
            "approvalRequests": [{"id": "r1", "taskId": "t1", "status": "pending", "input": {"q": "old"}}]
        });
        let previous = ShellInputs::prepare_at(&snapshot, None, now);
        // Advance timestamps within "now" bucket and mutate ignored body/nested fields.
        snapshot["tasks"][0]["updatedAt"] = json!(now - 1_000);
        snapshot["tasks"][0]["lastActivityAt"] = json!(now - 1_000);
        snapshot["tasks"][0]["prompt"] = json!("new prompt");
        snapshot["tasks"][0]["metadata"]["ignored"] = json!(false);
        snapshot["agents"][0]["systemPrompt"] = json!("new");
        snapshot["channels"][0]["description"] = json!("new");
        snapshot["channels"][0]["messages"] = json!([{"id": "m2", "text": "b"}]);
        snapshot["approvalRequests"][0]["input"] = json!({"q": "new"});
        let next = ShellInputs::prepare_at(&snapshot, Some(&previous), now);
        assert_eq!(next, previous);
        assert!(next.structural_eq(&previous));
        assert!(Arc::ptr_eq(&next.metadata, &previous.metadata));
        assert!(Arc::ptr_eq(&next.activity, &previous.activity));
        assert!(next.task_tabs.same_publication(&previous.task_tabs));
    }

    #[test]
    fn activity_bucket_and_order_changes_keep_structural_eq_while_invalidating_full_eq() {
        let now = 1_700_000_000_000_i64;
        let mut snapshot = json!({
            "settings": {"theme": "dark"},
            "tasks": [
                {"id": "t1", "title": "One", "status": "idle", "updatedAt": now - 10_000},
                {"id": "t2", "title": "Two", "status": "idle", "updatedAt": now - 120_000}
            ]
        });
        let previous = ShellInputs::prepare_at(&snapshot, None, now);
        // Crossing from "now" to "1m ago" changes activity without changing structure.
        let aged = ShellInputs::prepare_at(&snapshot, Some(&previous), now + 60_000);
        assert!(aged.structural_eq(&previous));
        assert_ne!(aged, previous);
        assert!(Arc::ptr_eq(&aged.metadata, &previous.metadata));
        assert!(!Arc::ptr_eq(&aged.activity, &previous.activity));
        // Reordering tasks by activity also keeps structural_eq true.
        snapshot["tasks"][1]["updatedAt"] = json!(now - 1_000);
        let reordered = ShellInputs::prepare_at(&snapshot, Some(&previous), now);
        assert!(reordered.structural_eq(&previous));
        assert_ne!(reordered, previous);
        // Toggling approval input presence or channel name breaks structural_eq.
        snapshot["approvalRequests"] = json!([{"id": "r1", "taskId": "t1", "status": "pending", "input": null}]);
        let with_approval = ShellInputs::prepare_at(&snapshot, Some(&reordered), now);
        assert!(!with_approval.structural_eq(&reordered));
        snapshot["approvalRequests"][0]["input"] = json!({"kind": "questions"});
        let with_input = ShellInputs::prepare_at(&snapshot, Some(&with_approval), now);
        assert!(!with_input.structural_eq(&with_approval));
    }

    #[test]
    fn typed_shell_inputs_reuse_allocations_on_streaming_ticks_and_ignored_fields() {
        let now = 1_700_000_000_000_i64;
        let mut snapshot = monitter_lib::model::default_snapshot();
        snapshot.agents = serde_json::from_value(json!([
            {"id":"a1","name":"Codex","description":"old","instructions":"old","provider":"codex","model":"m","hostId":"h","cwd":"/w","color":"#fff","sandbox":"read-only"},
            {"id":"admin","name":"Admin","description":"","instructions":"","provider":"codex","model":"m","hostId":"h","cwd":"/w","color":"#fff","sandbox":"read-only","internal":true}
        ])).unwrap();
        snapshot.tasks = serde_json::from_value(json!([
            {"id":"t1","agentId":"a1","title":"Streaming","status":"running","createdAt":now - 10_000,"updatedAt":now - 5_000,"hostId":"h","cwd":"/w","provider":"codex","model":"m","sandbox":"read-only"},
            {"id":"t-hidden","agentId":"admin","title":"Hidden","status":"running","createdAt":now - 10_000,"updatedAt":now - 5_000,"hostId":"h","cwd":"/w","provider":"codex","model":"m","sandbox":"read-only"}
        ])).unwrap();
        snapshot.channels = serde_json::from_value(json!([
            {"id":"c1","name":"General","description":"old","agentIds":[],"messages":[]}
        ])).unwrap();
        snapshot.approval_requests = serde_json::from_value(json!([
            {"id":"r1","taskId":"t1","provider":"codex","runId":"run1","tool":"bash","summary":"s","detail":"d","risk":"low","status":"pending","createdAt":1,"input":{"kind":"questions","questions":[]}}
        ])).unwrap();

        let previous = ShellInputs::prepare_typed_at(&snapshot, None, now);
        // Advance updated_at within the same relative bucket, mutate ignored
        // descriptions/instructions/channel messages, and mutate hidden task.
        snapshot.tasks[0].updated_at = now - 1_000;
        snapshot.tasks[1].title = "Hidden Changed".into();
        snapshot.agents[0].description = "new desc".into();
        snapshot.agents[0].instructions = "new instr".into();
        snapshot.channels[0].description = "new channel desc".into();
        snapshot.channels[0].messages.push(monitter_lib::model::ChannelMessage {
            id: "cm1".into(),
            role: "assistant".into(),
            agent_id: None,
            text: "hi".into(),
            created_at: 1,
            task_id: None,
            attachments: vec![],
        });
        let next = ShellInputs::prepare_typed_at(&snapshot, Some(&previous), now);
        assert_eq!(next, previous);
        assert!(next.structural_eq(&previous));
        assert!(Arc::ptr_eq(&next.metadata, &previous.metadata));
        assert!(Arc::ptr_eq(&next.activity, &previous.activity));
        assert!(next.task_tabs.same_publication(&previous.task_tabs));

        // Crossing into the 1m bucket changes activity without breaking structural_eq.
        let aged = ShellInputs::prepare_typed_at(&snapshot, Some(&next), now + 60_000);
        assert!(aged.structural_eq(&next));
        assert_ne!(aged, next);
        assert!(Arc::ptr_eq(&aged.metadata, &next.metadata));
        assert!(!Arc::ptr_eq(&aged.activity, &next.activity));

        // Toggling approval input presence breaks structural_eq.
        snapshot.approval_requests[0].input = None;
        let without_input = ShellInputs::prepare_typed_at(&snapshot, Some(&aged), now + 60_000);
        assert!(!without_input.structural_eq(&aged));
    }
}
