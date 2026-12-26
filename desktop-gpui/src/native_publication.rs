//! Background preparation and bounded publication bookkeeping. No GPUI access.
use crate::native_state::ChangeSet;
use monitter_lib::{
    history::{History, HistoryChange, HistoryDelta, HistoryRecord},
    model::{
        Channel, ChannelMessage, Message, Project, RunEvent, Snapshot, SubagentTranscriptEntry,
        Task,
    },
};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

/// Hold the previous source across consumer rebinding, then transfer its owned
/// JSON to a background destructor only when no consumer still references it.
/// Shared sources are never cloned or removed from their remaining owners.
pub fn take_unshared_snapshot(snapshot: Rc<Value>) -> Option<Value> {
    Rc::try_unwrap(snapshot).ok()
}

#[derive(Default, Clone)]
pub struct PublicationChanges {
    pub reset: bool,
    pub removed_tasks: HashSet<String>,
    pub reset_channels: HashSet<String>,
    pub message_tasks: HashSet<String>,
    pub trim_tasks: HashSet<String>,
    pub message_ids: HashSet<String>,
    pub removed_message_ids: HashSet<String>,
    pub changed_channels: HashSet<String>,
    /// Source ordering survives stale-worker coalescing and paused retries.
    pub reset_generation: Option<u64>,
    pub channel_reset_generations: HashMap<String, u64>,
    pub task_page_boundaries: HashMap<String, PageBoundary>,
    pub channel_page_boundaries: HashMap<String, PageBoundary>,
}
impl PublicationChanges {
    pub fn from_changes(reset: bool, changes: ChangeSet) -> Self {
        Self {
            reset,
            message_ids: changes.changed_message_ids.into_iter().collect(),
            removed_message_ids: changes.removed_message_ids.into_iter().collect(),
            changed_channels: changes.changed_channel_ids.into_iter().collect(),
            removed_tasks: changes.removed_task_ids.into_iter().collect(),
            reset_channels: changes.reset_channel_ids.into_iter().collect(),
            message_tasks: changes.changed_task_message_ids.into_iter().collect(),
            ..Default::default()
        }
    }
    pub fn merge(&mut self, other: Self) {
        self.message_ids.extend(other.message_ids);
        self.removed_message_ids.extend(other.removed_message_ids);
        self.changed_channels.extend(other.changed_channels);
        self.reset |= other.reset;
        self.removed_tasks.extend(other.removed_tasks);
        self.reset_channels.extend(other.reset_channels);
        self.message_tasks.extend(other.message_tasks);
        self.trim_tasks.extend(other.trim_tasks);
        self.reset_generation = self.reset_generation.max(other.reset_generation);
        for (id, generation) in other.channel_reset_generations {
            self.channel_reset_generations
                .entry(id)
                .and_modify(|old| *old = (*old).max(generation))
                .or_insert(generation);
        }
        fn newest(into: &mut HashMap<String, PageBoundary>, next: HashMap<String, PageBoundary>) {
            for (id, boundary) in next {
                if into
                    .get(&id)
                    .is_none_or(|old| old.generation < boundary.generation)
                {
                    into.insert(id, boundary);
                }
            }
        }
        newest(&mut self.task_page_boundaries, other.task_page_boundaries);
        newest(
            &mut self.channel_page_boundaries,
            other.channel_page_boundaries,
        );
    }
    pub fn task_boundary<'a>(
        &'a self,
        id: &str,
        revision: Option<&str>,
        snapshot: &Value,
    ) -> Option<&'a PageBoundary> {
        let boundary = self.task_page_boundaries.get(id)?;
        if !boundary.after_reset(revision, self.reset_generation)
            || !rows(snapshot, "tasks").any(|task| task["id"].as_str() == Some(id))
            || boundary.next_before_id.as_deref().is_some_and(|cursor| {
                !rows(snapshot, "messages")
                    .any(|row| task_id(row) == id && row["id"].as_str() == Some(cursor))
            })
        {
            return None;
        }
        Some(boundary)
    }
    pub fn task_boundary_index<'a>(
        &'a self,
        id: &str,
        revision: Option<&str>,
        snapshot: &Value,
        index: &PublicationIndex,
    ) -> Option<&'a PageBoundary> {
        let boundary = self.task_page_boundaries.get(id)?;
        if !boundary.after_reset(revision, self.reset_generation)
            || !rows(snapshot, "tasks").any(|task| task["id"].as_str() == Some(id))
            || boundary.next_before_id.as_deref().is_some_and(|cursor| {
                index
                    .messages
                    .get_by_id(cursor)
                    .ok()
                    .flatten()
                    .is_none_or(|row| row.task_id != id)
            })
        {
            return None;
        }
        Some(boundary)
    }
    pub fn channel_boundary<'a>(
        &'a self,
        id: &str,
        revision: Option<&str>,
        snapshot: &Value,
    ) -> Option<&'a PageBoundary> {
        let boundary = self.channel_page_boundaries.get(id)?;
        let reset = self
            .reset_generation
            .max(self.channel_reset_generations.get(id).copied());
        let channel = rows(snapshot, "channels").find(|row| row["id"].as_str() == Some(id))?;
        if !boundary.after_reset(revision, reset)
            || boundary.next_before_id.as_deref().is_some_and(|cursor| {
                !rows(channel, "messages").any(|row| row["id"].as_str() == Some(cursor))
            })
        {
            return None;
        }
        Some(boundary)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageBoundary {
    pub revision: String,
    pub next_before_id: Option<String>,
    generation: u64,
}
impl PageBoundary {
    pub fn new(revision: String, next_before_id: Option<String>) -> Self {
        Self {
            revision,
            next_before_id,
            generation: 0,
        }
    }
    fn after_reset(&self, revision: Option<&str>, reset: Option<u64>) -> bool {
        revision == Some(self.revision.as_str()) && self.generation > reset.unwrap_or(0)
    }
}
/// At most one preparation runs and one set of changes waits. Invalidation
/// includes cache mutations at the same backend revision (history and eviction).
#[derive(Default)]
pub struct PublicationQueue {
    pub generation: u64,
    pub busy: bool,
    pending: Option<PublicationChanges>,
    failed: bool,
}
impl PublicationQueue {
    pub fn enqueue(&mut self, mut changes: PublicationChanges) {
        self.generation = self.generation.wrapping_add(1);
        self.failed = false;
        if changes.reset && changes.reset_generation.is_none() {
            changes.reset_generation = Some(self.generation);
        }
        for id in &changes.reset_channels {
            changes
                .channel_reset_generations
                .entry(id.clone())
                .or_insert(self.generation);
        }
        for boundary in changes
            .task_page_boundaries
            .values_mut()
            .chain(changes.channel_page_boundaries.values_mut())
        {
            if boundary.generation == 0 {
                boundary.generation = self.generation;
            }
        }
        self.pending
            .get_or_insert_with(Default::default)
            .merge(changes);
    }
    pub fn start(&mut self) -> Option<(u64, PublicationChanges)> {
        if self.busy || self.failed {
            return None;
        }
        let changes = self.pending.take()?;
        self.busy = true;
        Some((self.generation, changes))
    }
    pub fn finish(&mut self, generation: u64, changes: PublicationChanges) -> bool {
        self.busy = false;
        if generation == self.generation {
            return true;
        }
        // The rejected result's removals/reset scopes must survive coalescing.
        self.pending
            .get_or_insert_with(Default::default)
            .merge(changes);
        false
    }
    /// Keep a failed publication dirty without starting another worker. A new
    /// change or an explicit successful refresh may resume it exactly once.
    pub fn fail(&mut self, changes: PublicationChanges) {
        self.pending
            .get_or_insert_with(Default::default)
            .merge(changes);
        self.failed = true;
    }
    pub fn resume_failed(&mut self) -> bool {
        if !self.failed {
            return false;
        }
        self.failed = false;
        true
    }
}
/// Retry only a local cache race, once. A newer backend revision is a semantic
/// stale-page boundary and may never be replayed into the replacement state.
pub fn rebase_history_once(
    requested_generation: u64,
    current_generation: u64,
    page_revision: Option<&str>,
    current_revision: Option<&str>,
    attempt: u8,
) -> bool {
    requested_generation != current_generation
        && attempt == 0
        && page_revision.is_some()
        && page_revision == current_revision
}
/// Rows stay shared between cache generations; only the published DOM copies them.
type SerializedRows = Arc<Vec<Arc<Value>>>;
/// Serialised top-level `Snapshot` fields, keyed by their JSON names.
type Sections = HashMap<&'static str, Arc<Value>>;
#[derive(Default)]
pub struct PublicationIndex {
    pub messages: History<Message>,
    /// The published `nativeMessageContext` object.
    message_context: Arc<Value>,
    /// Complete published JSON snapshot reused directly when every section and
    /// history payload is unchanged (e.g. streaming body-only updates).
    published_snapshot: Arc<Value>,
    /// Typed input of `sections`, with every History emptied. A section is
    /// reused only while its typed field compares equal.
    source: Option<Arc<Snapshot>>,
    sections: Sections,
    hidden_tasks: HashSet<String>,
    /// Build queue and opt-in state are footer inputs scoped to a project.
    /// Keeping them out of global metadata prevents one project's queue from
    /// invalidating every open chat pane.
    build_management: Arc<HashMap<String, Value>>,
    task_projects: HashMap<String, String>,
    task_activity: HashMap<String, i64>,
    task_statuses: Arc<HashMap<String, String>>,
    raw_events: History<Arc<RunEvent>>,
    serialized_events: SerializedRows,
    subagent_transcripts: HashMap<String, (History<SubagentTranscriptEntry>, SerializedRows)>,
    channel_messages: HashMap<String, (History<ChannelMessage>, SerializedRows)>,
}
impl PublicationIndex {
    pub fn picker_inputs_unchanged(&self, previous: &Self) -> bool {
        let inputs_unchanged = match (&self.source, &previous.source) {
            (Some(next), Some(old)) => {
                Arc::ptr_eq(next, old)
                    || (visible_tasks_equal(old, &previous.hidden_tasks, next, &self.hidden_tasks)
                        && old.agents == next.agents
                        && projects_equal(&old.projects, &next.projects))
            }
            (next, old) => next.is_none() && old.is_none(),
        };
        inputs_unchanged && self.task_activity == previous.task_activity
    }
    pub fn task_history(&self, id: &str) -> Vec<Value> {
        self.messages
            .scope_indices(id)
            .iter()
            .filter_map(|index| {
                self.messages
                    .get(*index)
                    .map(|row| serde_json::to_value(row).expect("message serializes"))
            })
            .collect()
    }

    pub fn task_status(&self, id: &str) -> Option<&str> {
        self.task_statuses.get(id).map(String::as_str)
    }
    /// Tiny worker-prepared projection; reuse identifies body-only publications.
    pub fn task_statuses(&self) -> Arc<HashMap<String, String>> {
        self.task_statuses.clone()
    }
}
pub type PreparedChildTranscripts = Arc<HashMap<String, Arc<Vec<Value>>>>;
pub struct PreparedPublication {
    pub snapshot: Arc<Value>,
    pub typed_snapshot: Arc<Snapshot>,
    pub hidden_tasks: HashSet<String>,
    pub index: Arc<PublicationIndex>,
    pub sync_tasks: HashSet<String>,
    /// Own message changes still require row/body validation by the pane. This
    /// only proves its non-message transcript context is unchanged, allowing
    /// source identity to advance without invalidating retained preparation.
    pub transcript_context_unchanged_tasks: HashSet<String>,
    pub histories: HashMap<String, Vec<Value>>,
    pub message_updates: HashMap<String, Vec<Value>>,
    pub body_only_tasks: HashSet<String>,
    pub lazy_history_tasks: HashSet<String>,
    pub collaboration_records: HashMap<String, Arc<Vec<Value>>>,
    pub collaboration_transcripts: HashMap<String, PreparedChildTranscripts>,
}
fn rows<'a>(snapshot: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    snapshot[key].as_array().into_iter().flatten()
}
fn channel_metadata_equal(a: &Channel, b: &Channel) -> bool {
    let Channel {
        id,
        name,
        description,
        agent_ids,
        messages: _,
        agent_conversation_enabled,
        agent_conversation_turn_limit,
        agent_conversation_turns_used,
        agent_conversation_paused,
    } = a;
    *id == b.id
        && *name == b.name
        && *description == b.description
        && *agent_ids == b.agent_ids
        && *agent_conversation_enabled == b.agent_conversation_enabled
        && *agent_conversation_turn_limit == b.agent_conversation_turn_limit
        && *agent_conversation_turns_used == b.agent_conversation_turns_used
        && *agent_conversation_paused == b.agent_conversation_paused
}
fn channels_metadata_equal(a: &[Channel], b: &[Channel]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(lhs, rhs)| channel_metadata_equal(lhs, rhs))
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ChannelMetadataView<'a> {
    id: &'a str,
    name: &'a str,
    description: &'a str,
    agent_ids: &'a [String],
    messages: [(); 0],
    agent_conversation_enabled: bool,
    agent_conversation_turn_limit: u32,
    agent_conversation_turns_used: u32,
    agent_conversation_paused: bool,
}
fn serialize_channels_metadata(channels: &[Channel]) -> Result<Value, String> {
    let views: Vec<ChannelMetadataView<'_>> = channels
        .iter()
        .map(|channel| {
            let Channel {
                id,
                name,
                description,
                agent_ids,
                messages: _,
                agent_conversation_enabled,
                agent_conversation_turn_limit,
                agent_conversation_turns_used,
                agent_conversation_paused,
            } = channel;
            ChannelMetadataView {
                id: id.as_str(),
                name: name.as_str(),
                description: description.as_str(),
                agent_ids: agent_ids.as_slice(),
                messages: [],
                agent_conversation_enabled: *agent_conversation_enabled,
                agent_conversation_turn_limit: *agent_conversation_turn_limit,
                agent_conversation_turns_used: *agent_conversation_turns_used,
                agent_conversation_paused: *agent_conversation_paused,
            }
        })
        .collect();
    serde_json::to_value(views).map_err(|e| e.to_string())
}
/// Build a metadata-only copy of `Snapshot` with all history collections
/// emptied so `PublicationIndex::source` never pins historical payloads.
/// Only invoked when at least one metadata section actually changed.
fn strip_histories(source: &Snapshot) -> Snapshot {
    let Snapshot {
        hosts,
        agents,
        tasks,
        messages: _,
        mail_batches,
        work_plans,
        build_requests,
        build_runs,
        events: _,
        channels,
        project_board_messages,
        projects,
        settings,
        collaborations,
        subagent_sessions,
        subagent_transcripts: _,
        queued_messages,
        approval_requests,
        approval_rules,
        schedules,
        chat_archive_rules,
        schedule_runs,
        pending_throwaway_task_ids,
    } = source;
    Snapshot {
        hosts: hosts.clone(),
        agents: agents.clone(),
        tasks: tasks.clone(),
        messages: History::default(),
        mail_batches: mail_batches.clone(),
        work_plans: work_plans.clone(),
        build_requests: build_requests.clone(),
        build_runs: build_runs.clone(),
        events: History::default(),
        channels: channels
            .iter()
            .map(|channel| {
                let Channel {
                    id,
                    name,
                    description,
                    agent_ids,
                    messages: _,
                    agent_conversation_enabled,
                    agent_conversation_turn_limit,
                    agent_conversation_turns_used,
                    agent_conversation_paused,
                } = channel;
                Channel {
                    id: id.clone(),
                    name: name.clone(),
                    description: description.clone(),
                    agent_ids: agent_ids.clone(),
                    messages: History::default(),
                    agent_conversation_enabled: *agent_conversation_enabled,
                    agent_conversation_turn_limit: *agent_conversation_turn_limit,
                    agent_conversation_turns_used: *agent_conversation_turns_used,
                    agent_conversation_paused: *agent_conversation_paused,
                }
            })
            .collect(),
        project_board_messages: project_board_messages.clone(),
        projects: projects.clone(),
        settings: settings.clone(),
        collaborations: collaborations.clone(),
        subagent_sessions: subagent_sessions.clone(),
        subagent_transcripts: HashMap::new(),
        queued_messages: queued_messages.clone(),
        approval_requests: approval_requests.clone(),
        approval_rules: approval_rules.clone(),
        schedules: schedules.clone(),
        chat_archive_rules: chat_archive_rules.clone(),
        schedule_runs: schedule_runs.clone(),
        pending_throwaway_task_ids: pending_throwaway_task_ids.clone(),
    }
}
/// Serialise metadata sections field by field without cloning their JSON trees,
/// reusing each field whose typed value is unchanged. The flag reports that
/// every metadata section was reused.
fn serialize_sections(
    source: &Snapshot,
    previous: Option<(&Snapshot, &Sections)>,
) -> Result<(Sections, bool), String> {
    let mut sections = Sections::new();
    let mut all_reused = true;
    let empty_array = |key: &'static str| -> Arc<Value> {
        previous
            .and_then(|(_, cache)| cache.get(key))
            .cloned()
            .unwrap_or_else(|| Arc::new(Value::Array(Vec::new())))
    };
    let empty_object = |key: &'static str| -> Arc<Value> {
        previous
            .and_then(|(_, cache)| cache.get(key))
            .cloned()
            .unwrap_or_else(|| Arc::new(Value::Object(serde_json::Map::new())))
    };
    // Exhaustive: a new Snapshot field fails to compile until listed.
    let Snapshot {
        hosts,
        agents,
        tasks,
        messages: _,
        mail_batches,
        work_plans,
        build_requests,
        build_runs,
        events: _,
        channels,
        project_board_messages,
        projects,
        settings,
        collaborations,
        subagent_sessions,
        subagent_transcripts: _,
        queued_messages,
        approval_requests,
        approval_rules,
        schedules,
        chat_archive_rules,
        schedule_runs,
        pending_throwaway_task_ids,
    } = source;
    macro_rules! plain_sections {
        ($($field:ident => $key:literal,)+) => {{
            $(
                let cached = previous
                    .filter(|(old, _)| old.$field == *$field)
                    .and_then(|(_, cache)| cache.get($key))
                    .cloned();
                let section = match cached {
                    Some(section) => section,
                    None => {
                        all_reused = false;
                        Arc::new(serde_json::to_value($field).map_err(|e| e.to_string())?)
                    }
                };
                sections.insert($key, section);
            )+
        }};
    }
    plain_sections! {
        hosts => "hosts",
        agents => "agents",
        tasks => "tasks",
        mail_batches => "mailBatches",
        work_plans => "workPlans",
        build_requests => "buildRequests",
        build_runs => "buildRuns",
        project_board_messages => "projectBoardMessages",
        projects => "projects",
        settings => "settings",
        collaborations => "collaborations",
        subagent_sessions => "subagentSessions",
        queued_messages => "queuedMessages",
        approval_requests => "approvalRequests",
        approval_rules => "approvalRules",
        schedules => "schedules",
        chat_archive_rules => "chatArchiveRules",
        schedule_runs => "scheduleRuns",
        pending_throwaway_task_ids => "pendingThrowawayTaskIds",
    }
    // Channels compare and serialize metadata only; channel message histories
    // stay in their own per-channel cache so message traffic never invalidates
    // global metadata.
    let cached_channels = previous
        .filter(|(old, _)| channels_metadata_equal(&old.channels, channels))
        .and_then(|(_, cache)| cache.get("channels"))
        .cloned();
    let channels_section = match cached_channels {
        Some(section) => section,
        None => {
            all_reused = false;
            Arc::new(serialize_channels_metadata(channels)?)
        }
    };
    sections.insert("channels", channels_section);
    // History placeholders keep the section key set complete without
    // serializing or invalidating on history changes.
    sections.insert("messages", empty_array("messages"));
    sections.insert("events", empty_array("events"));
    sections.insert("subagentTranscripts", empty_object("subagentTranscripts"));
    Ok((sections, all_reused))
}
/// `updatedAt` is tracked separately as task activity.
fn visible_tasks_equal(
    old: &Snapshot,
    old_hidden: &HashSet<String>,
    next: &Snapshot,
    next_hidden: &HashSet<String>,
) -> bool {
    fn visible<'a>(
        tasks: &'a [Task],
        hidden: &'a HashSet<String>,
    ) -> impl Iterator<Item = &'a Task> {
        tasks.iter().filter(move |task| !hidden.contains(&task.id))
    }
    let mut old = visible(&old.tasks, old_hidden);
    let mut next = visible(&next.tasks, next_hidden);
    loop {
        match (old.next(), next.next()) {
            (None, None) => return true,
            (Some(old), Some(next)) if old == next => {}
            (Some(old), Some(next)) if old.updated_at != next.updated_at => {
                let mut old = old.clone();
                old.updated_at = next.updated_at;
                if old != *next {
                    return false;
                }
            }
            _ => return false,
        }
    }
}
/// Build management opt-in is a project-scoped input, not global metadata.
fn projects_equal(old: &[Project], next: &[Project]) -> bool {
    old.len() == next.len()
        && old.iter().zip(next).all(|(old, next)| {
            old == next || {
                let mut old = old.clone();
                old.build_management_enabled = next.build_management_enabled;
                old == *next
            }
        })
}
#[derive(Default)]
struct MetadataChanges {
    /// Any metadata that a full pane sync observes.
    any: bool,
    /// Metadata read by transcript preparation (not channels or projects).
    transcript: bool,
    settings: bool,
}
/// Histories are tracked by their own caches and build queues per project, so
/// neither participates here.
fn metadata_changes(
    previous: Option<&PublicationIndex>,
    next: &Snapshot,
    next_hidden: &HashSet<String>,
) -> MetadataChanges {
    let Some((previous, old)) =
        previous.and_then(|index| Some((index, index.source.as_deref()?)))
    else {
        return MetadataChanges {
            any: true,
            transcript: true,
            settings: true,
        };
    };
    // Exhaustive: a new Snapshot field must be classified.
    let Snapshot {
        hosts,
        agents,
        tasks: _,
        messages: _,
        mail_batches,
        work_plans,
        build_requests: _,
        build_runs: _,
        events: _,
        channels,
        project_board_messages,
        projects,
        settings,
        collaborations,
        subagent_sessions,
        subagent_transcripts: _,
        queued_messages,
        approval_requests,
        approval_rules,
        schedules,
        chat_archive_rules,
        schedule_runs,
        pending_throwaway_task_ids,
    } = next;
    let settings = old.settings != *settings;
    let transcript = settings
        || !visible_tasks_equal(old, &previous.hidden_tasks, next, next_hidden)
        || old.hosts != *hosts
        || old.agents != *agents
        || old.mail_batches != *mail_batches
        || old.work_plans != *work_plans
        || old.project_board_messages != *project_board_messages
        || old.collaborations != *collaborations
        || old.subagent_sessions != *subagent_sessions
        || old.queued_messages != *queued_messages
        || old.approval_requests != *approval_requests
        || old.approval_rules != *approval_rules
        || old.schedules != *schedules
        || old.chat_archive_rules != *chat_archive_rules
        || old.schedule_runs != *schedule_runs
        || old.pending_throwaway_task_ids != *pending_throwaway_task_ids;
    MetadataChanges {
        any: transcript
            || !channels_metadata_equal(&old.channels, channels)
            || !projects_equal(&old.projects, projects),
        transcript,
        settings,
    }
}
fn dom_array(rows: &[Arc<Value>]) -> Value {
    Value::Array(rows.iter().map(|row| (**row).clone()).collect())
}
fn serialize_row<T: Serialize>(row: &T) -> Result<Arc<Value>, String> {
    serde_json::to_value(row)
        .map(Arc::new)
        .map_err(|e| e.to_string())
}
fn task_id(row: &Value) -> &str {
    row["taskId"].as_str().unwrap_or_default()
}
enum EventChangeScope {
    None,
    Tasks(HashSet<String>),
    All,
}
fn task_events_equal(
    old: &History<Arc<RunEvent>>,
    next: &History<Arc<RunEvent>>,
    task_id: &str,
) -> bool {
    let old_idx = old.scope_indices(task_id);
    let next_idx = next.scope_indices(task_id);
    if old_idx.len() != next_idx.len() {
        return false;
    }
    old_idx
        .iter()
        .zip(next_idx.iter())
        .all(|(&a, &b)| match (old.get(a), next.get(b)) {
            (Some(lhs), Some(rhs)) => Arc::ptr_eq(lhs, rhs) || lhs == rhs,
            (None, None) => true,
            _ => false,
        })
}
fn prepare_events(
    raw_events: &History<Arc<RunEvent>>,
    previous: Option<&PublicationIndex>,
) -> Result<(SerializedRows, EventChangeScope), String> {
    let Some(old) = previous.filter(|old| old.raw_events.len() == old.serialized_events.len())
    else {
        let mut out = Vec::with_capacity(raw_events.len());
        for event in raw_events.iter() {
            out.push(serialize_row(event)?);
        }
        return Ok((Arc::new(out), EventChangeScope::All));
    };
    match raw_events.delta_since(&old.raw_events) {
        HistoryDelta::Incremental { changes, .. } if changes.is_empty() => {
            Ok((old.serialized_events.clone(), EventChangeScope::None))
        }
        HistoryDelta::Incremental { changes, .. } => {
            let mut kept_len = old.raw_events.len().min(raw_events.len());
            for change in &changes {
                if let HistoryChange::TruncateFrom { new_len } = *change {
                    kept_len = kept_len.min(new_len);
                }
            }
            let mut updated = HashSet::new();
            for change in &changes {
                if let HistoryChange::Update { index } = *change {
                    if index < kept_len {
                        updated.insert(index);
                    }
                }
            }
            let mut touched_tasks = HashSet::new();
            for &index in &updated {
                if let Some(ev) = old.raw_events.get(index) {
                    touched_tasks.insert(ev.task_id.clone());
                }
                if let Some(ev) = raw_events.get(index) {
                    touched_tasks.insert(ev.task_id.clone());
                }
            }
            for index in kept_len..old.raw_events.len() {
                if let Some(ev) = old.raw_events.get(index) {
                    touched_tasks.insert(ev.task_id.clone());
                }
            }
            for index in kept_len..raw_events.len() {
                if let Some(ev) = raw_events.get(index) {
                    touched_tasks.insert(ev.task_id.clone());
                }
            }
            let mut out = Vec::with_capacity(raw_events.len());
            for index in 0..kept_len {
                if !updated.contains(&index) {
                    out.push(old.serialized_events[index].clone());
                } else {
                    out.push(serialize_row(&raw_events[index])?);
                }
            }
            for index in kept_len..raw_events.len() {
                out.push(serialize_row(&raw_events[index])?);
            }
            Ok((Arc::new(out), EventChangeScope::Tasks(touched_tasks)))
        }
        HistoryDelta::Full => {
            if raw_events.len() == old.raw_events.len()
                && raw_events
                    .iter()
                    .zip(old.raw_events.iter())
                    .all(|(a, b)| Arc::ptr_eq(a, b) || a == b)
            {
                return Ok((old.serialized_events.clone(), EventChangeScope::None));
            }
            let mut out = Vec::with_capacity(raw_events.len());
            for event in raw_events.iter() {
                let reused = old
                    .raw_events
                    .index_of_id(&event.id)
                    .ok()
                    .flatten()
                    .filter(|&old_idx| {
                        old.raw_events
                            .get(old_idx)
                            .is_some_and(|prev| Arc::ptr_eq(prev, event) || prev == event)
                    })
                    .and_then(|old_idx| old.serialized_events.get(old_idx))
                    .cloned();
                match reused {
                    Some(cached) => out.push(cached),
                    None => out.push(serialize_row(event)?),
                }
            }
            Ok((Arc::new(out), EventChangeScope::All))
        }
    }
}
fn serialize_history_cached<T>(
    current: &History<T>,
    previous: Option<&(History<T>, SerializedRows)>,
) -> Result<(SerializedRows, bool), String>
where
    T: HistoryRecord + Serialize + PartialEq,
{
    let Some((old_history, old_serialized)) =
        previous.filter(|(old_history, old_serialized)| old_history.len() == old_serialized.len())
    else {
        let mut out = Vec::with_capacity(current.len());
        for item in current.iter() {
            out.push(serialize_row(item)?);
        }
        return Ok((Arc::new(out), false));
    };
    match current.delta_since(old_history) {
        HistoryDelta::Incremental { changes, .. } if changes.is_empty() => {
            Ok((old_serialized.clone(), true))
        }
        HistoryDelta::Incremental { changes, .. } => {
            if current == old_history {
                return Ok((old_serialized.clone(), true));
            }
            let mut kept_len = old_history.len().min(current.len());
            for change in &changes {
                if let HistoryChange::TruncateFrom { new_len } = *change {
                    kept_len = kept_len.min(new_len);
                }
            }
            let mut updated = HashSet::new();
            for change in &changes {
                if let HistoryChange::Update { index } = *change {
                    if index < kept_len {
                        updated.insert(index);
                    }
                }
            }
            let mut out = Vec::with_capacity(current.len());
            for index in 0..kept_len {
                if !updated.contains(&index) {
                    out.push(old_serialized[index].clone());
                } else {
                    out.push(serialize_row(&current[index])?);
                }
            }
            for index in kept_len..current.len() {
                out.push(serialize_row(&current[index])?);
            }
            Ok((Arc::new(out), false))
        }
        HistoryDelta::Full => {
            if current == old_history {
                return Ok((old_serialized.clone(), true));
            }
            let mut out = Vec::with_capacity(current.len());
            for item in current.iter() {
                let reused = old_history
                    .index_of_id(item.id())
                    .ok()
                    .flatten()
                    .filter(|&old_idx| old_history.get(old_idx) == Some(item))
                    .and_then(|old_idx| old_serialized.get(old_idx))
                    .cloned();
                match reused {
                    Some(cached) => out.push(cached),
                    None => out.push(serialize_row(item)?),
                }
            }
            Ok((Arc::new(out), false))
        }
    }
}
/// Conservative metadata dependencies retain correctness for cross-task fork
/// discovery, palettes, tracked labels, approvals, and nested collaborations.
/// Histories/events are scoped, avoiding unrelated transcript reconciliation.
pub fn prepare(
    snapshot: Snapshot,
    panes: HashSet<String>,
    changes: &PublicationChanges,
    previous: Option<Arc<PublicationIndex>>,
) -> Result<PreparedPublication, String> {
    prepare_shared(Arc::new(snapshot), panes, changes, previous)
}
/// Same as [`prepare`], sharing an existing `Arc<Snapshot>` with zero deep copy.
pub fn prepare_shared(
    snapshot: Arc<Snapshot>,
    panes: HashSet<String>,
    changes: &PublicationChanges,
    previous: Option<Arc<PublicationIndex>>,
) -> Result<PreparedPublication, String> {
    let visible = panes.clone();
    prepare_visible_shared(snapshot, panes, visible, changes, previous)
}
/// Hidden panes retain source/revision proofs without preparing their full JSON
/// history. The caller refreshes marked scopes from the current typed index on
/// reveal, so coalesced resets, removals and page merges cannot resurrect rows.
pub fn prepare_visible(
    snapshot: Snapshot,
    panes: HashSet<String>,
    visible: HashSet<String>,
    changes: &PublicationChanges,
    previous: Option<Arc<PublicationIndex>>,
) -> Result<PreparedPublication, String> {
    prepare_visible_shared(Arc::new(snapshot), panes, visible, changes, previous)
}
/// Share an existing `Arc<Snapshot>` without cloning `Snapshot` on the hot path,
/// and reuse the complete published `Arc<Value>` with zero section clones when
/// every metadata section and history payload is unchanged.
pub fn prepare_visible_shared(
    snapshot: Arc<Snapshot>,
    panes: HashSet<String>,
    visible: HashSet<String>,
    changes: &PublicationChanges,
    previous: Option<Arc<PublicationIndex>>,
) -> Result<PreparedPublication, String> {
    let messages = snapshot.messages.clone();
    let raw_events = snapshot.events.clone();
    let mut message_updates: HashMap<String, Vec<Value>> = HashMap::new();
    let mut body_only_tasks = changes.message_tasks.clone();
    if changes.reset
        || !changes.removed_message_ids.is_empty()
        || !changes.task_page_boundaries.is_empty()
    {
        body_only_tasks.clear();
    }
    // A hidden pane's trim intent must not disable an unrelated active stream.
    // Its own scope remains conservative even if no rows needed eviction.
    body_only_tasks.retain(|id| !changes.trim_tasks.contains(id));
    for id in &changes.message_ids {
        let Some(next) = messages.get_by_id(id).ok().flatten() else {
            continue;
        };
        let safe = previous
            .as_ref()
            .and_then(|index| index.messages.get_by_id(id).ok().flatten())
            .is_some_and(|old| {
                // Compare all non-body fields without cloning historical text.
                old.id == next.id
                    && old.task_id == next.task_id
                    && old.created_at == next.created_at
                    && old.role == "assistant"
                    && next.role == "assistant"
                    && old.stream_status.as_deref() == Some("streaming")
                    && old.stream_status == next.stream_status
                    && old.phase == next.phase
                    && old.response_metadata == next.response_metadata
                    && old.sender_agent_id == next.sender_agent_id
                    && old.collaboration_id == next.collaboration_id
                    && old.attachments == next.attachments
                    && !old.text.trim().is_empty()
                    && !next.text.trim().is_empty()
            });
        if !safe {
            body_only_tasks.remove(&next.task_id);
        }
        message_updates
            .entry(next.task_id.clone())
            .or_default()
            .push(serde_json::to_value(next).map_err(|e| e.to_string())?);
    }
    body_only_tasks.retain(|id| message_updates.contains_key(id));
    let context_tasks: HashSet<String> = if previous.is_none() || changes.reset {
        messages.scope_ids().into_iter().collect()
    } else {
        changes
            .message_tasks
            .iter()
            .filter(|id| !body_only_tasks.contains(*id))
            .cloned()
            .collect()
    };
    let (message_context, message_context_reused) = if let Some(old) =
        previous.as_ref().filter(|old| {
            !changes.reset
                && context_tasks.is_empty()
                && !changes
                    .removed_tasks
                    .iter()
                    .any(|id| old.message_context.get(id).is_some())
                && old.message_context.is_object()
        }) {
        (old.message_context.clone(), true)
    } else {
        let mut next = previous
            .as_ref()
            .filter(|_| !changes.reset)
            .and_then(|index| index.message_context.as_object().cloned())
            .unwrap_or_default();
        for id in context_tasks {
            let mut user = None;
            let mut cleared = None;
            let mut reported_model: Option<(i64, String)> = None;
            for index in messages.scope_indices(&id).iter() {
                if let Some(row) = messages.get(*index) {
                    if row.role == "assistant" {
                        if let Some(response) = row
                            .response_metadata
                            .as_ref()
                            .filter(|response| !response.model.trim().is_empty())
                        {
                            if reported_model
                                .as_ref()
                                .is_none_or(|(time, _)| *time <= row.created_at)
                            {
                                reported_model = Some((row.created_at, response.model.clone()));
                            }
                        }
                    }
                    if row.role == "user" {
                        user = Some(user.map_or(row.created_at, |old: i64| old.max(row.created_at)));
                    }
                    if row.role == "system" && row.text == "Context Cleared" {
                        cleared =
                            Some(cleared.map_or(row.created_at, |old: i64| old.max(row.created_at)));
                    }
                }
            }
            next.insert(
                id,
                serde_json::json!({"latestUserAt": user, "contextClearedAt": cleared, "latestReportedModel": reported_model.map(|(_, model)| model)}),
            );
        }
        for id in &changes.removed_tasks {
            next.remove(id);
        }
        (Arc::new(Value::Object(next)), false)
    };
    let (sections, sections_reused) = serialize_sections(
        &snapshot,
        previous
            .as_ref()
            .and_then(|old| Some((old.source.as_deref()?, &old.sections))),
    )?;
    let internal_agents: HashSet<&str> = snapshot
        .agents
        .iter()
        .filter(|agent| agent.internal)
        .map(|agent| agent.id.as_str())
        .collect();
    let (hidden_tasks, task_projects, task_activity, task_statuses) =
        if let Some(old) = previous.as_ref().filter(|_| sections_reused) {
            (
                old.hidden_tasks.clone(),
                old.task_projects.clone(),
                old.task_activity.clone(),
                old.task_statuses.clone(),
            )
        } else {
            let mut hidden_tasks = HashSet::new();
            let mut task_projects = HashMap::new();
            // Stream flushes advance Task.updatedAt about every 100 ms. That marker
            // affects the task's footer and its collaboration ancestors, but cannot
            // invalidate unrelated panes. Keep every other metadata field conservative.
            let mut task_activity = HashMap::new();
            let mut task_statuses = HashMap::new();
            for task in &snapshot.tasks {
                if internal_agents.contains(task.agent_id.as_str()) {
                    hidden_tasks.insert(task.id.clone());
                    continue;
                }
                if let Some(project_id) = &task.project_id {
                    task_projects.insert(task.id.clone(), project_id.clone());
                }
                task_statuses.insert(task.id.clone(), task.status.clone());
                task_activity.insert(task.id.clone(), task.updated_at);
            }
            let task_statuses = previous
                .as_ref()
                .filter(|index| index.task_statuses.as_ref() == &task_statuses)
                .map(|index| index.task_statuses.clone())
                .unwrap_or_else(|| Arc::new(task_statuses));
            (hidden_tasks, task_projects, task_activity, task_statuses)
        };
    let build_management = previous
        .as_ref()
        .filter(|old| {
            old.source.as_ref().is_some_and(|old| {
                old.projects == snapshot.projects
                    && old.build_requests == snapshot.build_requests
                    && old.build_runs == snapshot.build_runs
            })
        })
        .map(|old| old.build_management.clone())
        .unwrap_or_else(|| {
            let mut build_management: HashMap<String, Value> = HashMap::new();
            for project in sections["projects"].as_array().into_iter().flatten() {
                if let Some(id) = project["id"].as_str() {
                    build_management.entry(id.to_owned()).or_default()["enabled"] =
                        project["buildManagementEnabled"].clone();
                }
            }
            for key in ["buildRequests", "buildRuns"] {
                for row in sections[key].as_array().into_iter().flatten() {
                    if let Some(project_id) = row["projectId"].as_str() {
                        let project = build_management.entry(project_id.to_owned()).or_default();
                        if !project[key].is_array() {
                            project[key] = Value::Array(Vec::new());
                        }
                        project[key]
                            .as_array_mut()
                            .expect("initialized as array")
                            .push(row.clone());
                    }
                }
            }
            Arc::new(build_management)
        });
    let mut channel_messages_unchanged = previous
        .as_ref()
        .is_some_and(|old| old.channel_messages.len() == snapshot.channels.len());
    let mut next_channel_messages = HashMap::with_capacity(snapshot.channels.len());
    let mut channel_serialized_order = Vec::with_capacity(snapshot.channels.len());
    for channel in &snapshot.channels {
        let prev_entry = previous
            .as_ref()
            .and_then(|old| old.channel_messages.get(&channel.id));
        let (serialized, unchanged) = serialize_history_cached(&channel.messages, prev_entry)?;
        if !unchanged {
            channel_messages_unchanged = false;
        }
        channel_serialized_order.push(serialized.clone());
        next_channel_messages.insert(channel.id.clone(), (channel.messages.clone(), serialized));
    }
    let mut subagent_transcripts_changed = previous
        .as_ref()
        .is_none_or(|old| old.subagent_transcripts.len() != snapshot.subagent_transcripts.len());
    let mut next_subagent_transcripts =
        HashMap::with_capacity(snapshot.subagent_transcripts.len());
    for (id, history) in &snapshot.subagent_transcripts {
        let prev_entry = previous
            .as_ref()
            .and_then(|old| old.subagent_transcripts.get(id));
        let (serialized, unchanged) = serialize_history_cached(history, prev_entry)?;
        if !unchanged {
            subagent_transcripts_changed = true;
        }
        next_subagent_transcripts.insert(id.clone(), (history.clone(), serialized));
    }
    let (serialized_events, event_change_scope) = prepare_events(&raw_events, previous.as_deref())?;
    let full_snapshot_reused = sections_reused
        && message_context_reused
        && channel_messages_unchanged
        && !subagent_transcripts_changed
        && matches!(event_change_scope, EventChangeScope::None)
        && previous
            .as_ref()
            .is_some_and(|old| old.published_snapshot.is_object());
    let published_snapshot: Arc<Value> = if full_snapshot_reused {
        previous.as_ref().unwrap().published_snapshot.clone()
    } else {
        let mut object = serde_json::Map::with_capacity(sections.len() + 1);
        for (&key, section) in &sections {
            if matches!(key, "events" | "subagentTranscripts") {
                continue;
            }
            object.insert(key.to_owned(), (**section).clone());
        }
        object.insert("nativeMessageContext".into(), (*message_context).clone());
        if !internal_agents.is_empty() {
            if let Some(tasks) = object.get_mut("tasks").and_then(Value::as_array_mut) {
                tasks.retain(|row| {
                    !row["agentId"]
                        .as_str()
                        .is_some_and(|id| internal_agents.contains(id))
                });
            }
        }
        if let Some(channels) = object.get_mut("channels").and_then(Value::as_array_mut) {
            for (channel_val, serialized) in channels.iter_mut().zip(&channel_serialized_order) {
                if let Some(channel_obj) = channel_val.as_object_mut() {
                    channel_obj.insert("messages".into(), dom_array(serialized));
                }
            }
        }
        let mut subagent_map = serde_json::Map::with_capacity(next_subagent_transcripts.len());
        for (id, (_, serialized)) in &next_subagent_transcripts {
            subagent_map.insert(id.clone(), dom_array(serialized));
        }
        object.insert("subagentTranscripts".into(), Value::Object(subagent_map));
        object.insert("events".into(), dom_array(&serialized_events));
        Arc::new(Value::Object(object))
    };
    let dependencies: HashMap<String, HashSet<String>> = panes
        .iter()
        .map(|id| {
            let mut tasks = HashSet::from([id.clone()]);
            loop {
                let next: Vec<_> = snapshot
                    .collaborations
                    .iter()
                    .filter(|row| tasks.contains(&row.from_task_id))
                    .map(|row| row.to_task_id.as_str())
                    .filter(|child| !child.is_empty() && !tasks.contains(*child))
                    .map(str::to_owned)
                    .collect();
                if next.is_empty() {
                    break;
                }
                tasks.extend(next);
            }
            (id.clone(), tasks)
        })
        .collect();
    let metadata = metadata_changes(previous.as_deref(), &snapshot, &hidden_tasks);
    let metadata_changed = subagent_transcripts_changed || metadata.any;
    // Full pane sync still observes channels/projects. If transcript
    // preparation gains dependencies on either, include them in this check.
    let transcript_metadata_changed = subagent_transcripts_changed || metadata.transcript;
    let settings_changed = metadata.settings;
    let source = previous
        .as_ref()
        .filter(|_| sections_reused)
        .and_then(|old| old.source.clone())
        .unwrap_or_else(|| Arc::new(strip_histories(&snapshot)));
    let task_events_changed = |task_id: &str| -> bool {
        let Some(old) = previous.as_deref() else {
            return true;
        };
        match &event_change_scope {
            EventChangeScope::None => false,
            EventChangeScope::Tasks(touched) => {
                touched.contains(task_id)
                    && !task_events_equal(&old.raw_events, &raw_events, task_id)
            }
            EventChangeScope::All => !task_events_equal(&old.raw_events, &raw_events, task_id),
        }
    };
    let mut sync_tasks = HashSet::new();
    let mut transcript_context_unchanged_tasks = HashSet::new();
    let mut history_tasks = HashSet::new();
    for id in &panes {
        let events_changed = task_events_changed(id);
        let messages_changed = changes.message_tasks.contains(id);
        let build_management_changed = previous.as_ref().is_some_and(|old| {
            let project_id = task_projects.get(id).or_else(|| old.task_projects.get(id));
            project_id.is_some_and(|project_id| {
                old.build_management.get(project_id) != build_management.get(project_id)
            })
        });
        let activity_changed = previous.as_ref().is_none_or(|old| {
            dependencies[id]
                .iter()
                .any(|task| old.task_activity.get(task) != task_activity.get(task))
        });
        // Nested collaboration histories affect ancestor sidebars, even when
        // no child pane is open. The cycle-safe closure retains those inputs.
        let child_changed = dependencies[id].iter().any(|child| {
            child != id
                && (changes.message_tasks.contains(child) || task_events_changed(child))
        });
        let descendant_activity_changed = previous.as_ref().is_none_or(|old| {
            dependencies[id].iter().any(|child| {
                child != id && old.task_activity.get(child) != task_activity.get(child)
            })
        });
        if !changes.reset
            && !transcript_metadata_changed
            && !events_changed
            && !child_changed
            && !descendant_activity_changed
        {
            // The owner's updatedAt drives its footer, not transcript rows.
            // Descendant timestamps drive retained collaboration records and
            // therefore remain a conservative context invalidation.
            transcript_context_unchanged_tasks.insert(id.clone());
        }
        if changes.reset
            || metadata_changed
            || activity_changed
            || events_changed
            || messages_changed
            || child_changed
            || build_management_changed
        {
            sync_tasks.insert(id.clone());
        }
        if changes.reset
            || settings_changed
            || events_changed
            || (messages_changed && !body_only_tasks.contains(id))
        {
            history_tasks.insert(id.clone());
        }
    }
    let lazy_history_tasks = history_tasks
        .iter()
        .chain(changes.message_tasks.iter())
        .filter(|id| panes.contains(*id) && !visible.contains(*id))
        .cloned()
        .collect();
    history_tasks.retain(|id| visible.contains(id));
    let mut histories: HashMap<String, Vec<Value>> = history_tasks
        .iter()
        .map(|id| (id.clone(), Vec::new()))
        .collect();
    for (id, history) in &mut histories {
        for index in messages.scope_indices(id).iter() {
            if let Some(row) = messages.get(*index) {
                history.push(serde_json::to_value(row).map_err(|e| e.to_string())?);
            }
        }
    }
    let index_hidden_tasks = hidden_tasks.clone();
    Ok(PreparedPublication {
        snapshot: published_snapshot.clone(),
        typed_snapshot: snapshot,
        message_updates,
        body_only_tasks,
        lazy_history_tasks,
        hidden_tasks,
        index: Arc::new(PublicationIndex {
            messages,
            message_context,
            published_snapshot,
            source: Some(source),
            sections,
            hidden_tasks: index_hidden_tasks,
            build_management,
            task_projects,
            task_activity,
            task_statuses,
            raw_events,
            serialized_events,
            subagent_transcripts: next_subagent_transcripts,
            channel_messages: next_channel_messages,
        }),
        sync_tasks,
        transcript_context_unchanged_tasks,
        histories,
        collaboration_records: HashMap::new(),
        collaboration_transcripts: HashMap::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use monitter_lib::model::{Message, default_snapshot};
    fn message(id: &str, task: &str) -> Message {
        serde_json::from_value(serde_json::json!({"id":id,"taskId":task,"role":"assistant","text":"body","createdAt":0})).unwrap()
    }
    #[test]
    fn hidden_trim_preserves_unrelated_sparse_body_publication() {
        let mut snapshot = default_snapshot();
        let mut stream = message("active-stream", "active");
        stream.stream_status = Some("streaming".into());
        snapshot.messages = vec![
            stream,
            message("old-hidden", "hidden"),
            message("latest-hidden", "hidden"),
        ]
        .into();
        let panes = HashSet::from(["active".into(), "hidden".into()]);
        let initial = prepare(
            snapshot.clone(),
            panes.clone(),
            &PublicationChanges {
                reset: true,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        snapshot
            .messages
            .update_by_id("active-stream", |row| row.text.push_str(" update"))
            .unwrap();
        // Model an actual hidden eviction as well as its trim intent.
        snapshot.messages.retain(|row| row.id != "old-hidden");
        let next = prepare(
            snapshot,
            panes,
            &PublicationChanges {
                message_tasks: HashSet::from(["active".into(), "hidden".into()]),
                message_ids: HashSet::from(["active-stream".into()]),
                trim_tasks: HashSet::from(["hidden".into()]),
                ..Default::default()
            },
            Some(initial.index),
        )
        .unwrap();
        assert!(next.body_only_tasks.contains("active"));
        assert!(!next.body_only_tasks.contains("hidden"));
        assert!(!next.histories.contains_key("active"));
        assert_eq!(next.histories["hidden"].len(), 1);
        assert_eq!(next.message_updates["active"].len(), 1);
    }
    #[test]
    fn hidden_history_is_materialized_only_from_latest_index_on_reveal() {
        let mut snapshot = default_snapshot();
        snapshot.messages = vec![message("old", "a"), message("visible", "b")].into();
        let panes = HashSet::from(["a".into(), "b".into()]);
        let visible = HashSet::from(["b".into()]);
        let first = prepare_visible(
            snapshot.clone(),
            panes.clone(),
            visible.clone(),
            &PublicationChanges {
                reset: true,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        assert!(!first.histories.contains_key("a"));
        assert!(first.lazy_history_tasks.contains("a"));
        assert_eq!(first.histories["b"].len(), 1);
        snapshot.messages.retain(|row| row.id != "old");
        snapshot.messages.push(message("latest", "a"));
        let next = prepare_visible(
            snapshot,
            panes,
            visible,
            &PublicationChanges {
                message_tasks: HashSet::from(["a".into()]),
                message_ids: HashSet::from(["latest".into()]),
                removed_message_ids: HashSet::from(["old".into()]),
                ..Default::default()
            },
            Some(first.index),
        )
        .unwrap();
        assert!(!next.histories.contains_key("a"));
        assert!(next.lazy_history_tasks.contains("a"));
        assert_eq!(next.index.task_history("a")[0]["id"], "latest");
    }
    #[test]
    fn indexed_stream_publication_serializes_only_changed_body() {
        let mut snapshot = default_snapshot();
        snapshot.messages = (0..1000)
            .map(|n| {
                let mut row = message(&format!("m{n}"), "a");
                row.stream_status = Some("streaming".into());
                row
            })
            .collect();
        let panes = HashSet::from(["a".into()]);
        let initial = prepare(
            snapshot.clone(),
            panes.clone(),
            &PublicationChanges {
                reset: true,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        snapshot
            .messages
            .update_by_id("m500", |row| row.text.push_str(" new"))
            .unwrap();
        let next = prepare(
            snapshot,
            panes,
            &PublicationChanges {
                message_tasks: HashSet::from(["a".into()]),
                message_ids: HashSet::from(["m500".into()]),
                ..Default::default()
            },
            Some(initial.index),
        )
        .unwrap();
        assert!(next.snapshot["messages"].as_array().unwrap().is_empty());
        assert!(next.histories.is_empty());
        assert_eq!(next.message_updates["a"].len(), 1);
        assert!(next.body_only_tasks.contains("a"));
        assert_eq!(next.index.task_history("a").len(), 1000);
    }
    #[test]
    fn task_status_projection_reuses_body_only_index_and_tracks_success_and_removal() {
        let mut snapshot = default_snapshot();
        snapshot.tasks = vec![
            serde_json::from_value(serde_json::json!({
                "id":"task","agentId":"a","title":"task","status":"running",
                "createdAt":0,"updatedAt":0,"hostId":"h","cwd":"",
                "provider":"codex","model":"default","sandbox":"read-only"
            }))
            .unwrap(),
        ];
        let first = prepare(
            snapshot.clone(),
            HashSet::new(),
            &PublicationChanges::default(),
            None,
        )
        .unwrap();
        assert_eq!(first.index.task_status("task"), Some("running"));
        snapshot.tasks[0].updated_at = 100;
        let streamed = prepare(
            snapshot.clone(),
            HashSet::new(),
            &PublicationChanges::default(),
            Some(first.index.clone()),
        )
        .unwrap();
        assert!(Arc::ptr_eq(
            &first.index.task_statuses(),
            &streamed.index.task_statuses()
        ));
        let mut task = serde_json::to_value(&snapshot.tasks[0]).unwrap();
        task["status"] = serde_json::json!("completed");
        snapshot.tasks[0] = serde_json::from_value(task).unwrap();
        let completed = prepare(
            snapshot.clone(),
            HashSet::new(),
            &PublicationChanges::default(),
            Some(streamed.index.clone()),
        )
        .unwrap();
        assert_eq!(completed.index.task_status("task"), Some("completed"));
        assert!(!Arc::ptr_eq(
            &streamed.index.task_statuses(),
            &completed.index.task_statuses()
        ));
        snapshot.tasks.clear();
        let removed = prepare(
            snapshot,
            HashSet::new(),
            &PublicationChanges::default(),
            Some(completed.index),
        )
        .unwrap();
        assert_eq!(removed.index.task_status("task"), None);
    }
    #[test]
    fn newer_same_revision_history_invalidates_preparation_and_retains_reset() {
        let mut queue = PublicationQueue::default();
        queue.enqueue(PublicationChanges {
            reset: true,
            removed_tasks: HashSet::from(["deleted".into()]),
            ..Default::default()
        });
        let (old, changes) = queue.start().unwrap();
        queue.enqueue(PublicationChanges {
            message_tasks: HashSet::from(["history".into()]),
            ..Default::default()
        });
        assert!(queue.start().is_none());
        assert!(!queue.finish(old, changes));
        let (latest, changes) = queue.start().unwrap();
        assert!(changes.reset);
        assert!(changes.removed_tasks.contains("deleted"));
        assert!(changes.message_tasks.contains("history"));
        assert!(queue.finish(latest, changes));
        assert!(queue.start().is_none());
    }
    #[test]
    fn unrelated_history_does_not_refresh_inactive_pane() {
        let mut snapshot = default_snapshot();
        snapshot.messages = vec![message("a1", "a"), message("b1", "b")].into();
        let panes = HashSet::from(["a".into(), "b".into()]);
        let initial = prepare(
            snapshot.clone(),
            panes.clone(),
            &PublicationChanges {
                reset: true,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        snapshot.messages.push(message("a2", "a"));
        let next = prepare(
            snapshot,
            panes,
            &PublicationChanges {
                message_tasks: HashSet::from(["a".into()]),
                ..Default::default()
            },
            Some(initial.index),
        )
        .unwrap();
        assert_eq!(next.sync_tasks, HashSet::from(["a".into()]));
        assert_eq!(
            next.histories.keys().cloned().collect::<HashSet<_>>(),
            HashSet::from(["a".into()])
        );
        assert_eq!(next.histories["a"].len(), 2);
    }
    #[test]
    fn build_queue_and_project_opt_in_refresh_only_panes_in_that_project() {
        let mut snapshot = default_snapshot();
        let mut value = serde_json::to_value(&snapshot).unwrap();
        value["tasks"] = serde_json::json!([
            {"id":"a","agentId":"agent","projectId":"p1","title":"a","status":"idle","createdAt":0,"updatedAt":0,"hostId":"host","cwd":"/p1","provider":"codex","model":"default","sandbox":"read-only"},
            {"id":"b","agentId":"agent","projectId":"p2","title":"b","status":"idle","createdAt":0,"updatedAt":0,"hostId":"host","cwd":"/p2","provider":"codex","model":"default","sandbox":"read-only"}
        ]);
        value["projects"] = serde_json::json!([
            {"id":"p1","name":"Project 1","description":"","buildManagementEnabled":true},
            {"id":"p2","name":"Project 2","description":"","buildManagementEnabled":false}
        ]);
        value["buildRequests"] = serde_json::json!([]);
        value["buildRuns"] = serde_json::json!([]);
        snapshot = serde_json::from_value(value).unwrap();
        let panes = HashSet::from(["a".into(), "b".into()]);
        let initial = prepare(
            snapshot.clone(),
            panes.clone(),
            &PublicationChanges::default(),
            None,
        )
        .unwrap();

        let mut value = serde_json::to_value(&snapshot).unwrap();
        value["buildRequests"] = serde_json::json!([
            {"id":"request-1","projectId":"p1","taskId":"a","agentId":"agent","hostId":"host","requestId":"r1","title":"Build","command":"cargo build","cwd":"/p1","targetKey":"debug","status":"ready","buildRunId":null,"createdAt":1,"updatedAt":1}
        ]);
        let queued: Snapshot = serde_json::from_value(value).unwrap();
        let next = prepare(
            queued,
            panes.clone(),
            &PublicationChanges::default(),
            Some(initial.index),
        )
        .unwrap();
        assert_eq!(next.sync_tasks, HashSet::from(["a".into()]));
        assert_eq!(next.transcript_context_unchanged_tasks, panes);

        let mut value = serde_json::to_value(&snapshot).unwrap();
        value["projects"][0]["buildManagementEnabled"] = serde_json::json!(false);
        let opted_out: Snapshot = serde_json::from_value(value).unwrap();
        let toggled = prepare(
            opted_out,
            panes,
            &PublicationChanges::default(),
            Some(next.index),
        )
        .unwrap();
        assert_eq!(toggled.sync_tasks, HashSet::from(["a".into()]));
    }
    #[test]
    fn streaming_task_activity_refreshes_its_pane_and_ancestors_only() {
        let mut snapshot = default_snapshot();
        snapshot.tasks = ["parent", "child", "unrelated"]
            .into_iter()
            .map(|id| {
                serde_json::from_value(serde_json::json!({
                    "id":id,"agentId":"a","title":id,"status":"running",
                    "createdAt":0,"updatedAt":0,"hostId":"h","cwd":"",
                    "provider":"codex","model":"default","sandbox":"read-only"
                }))
                .unwrap()
            })
            .collect();
        snapshot.collaborations = serde_json::from_value(serde_json::json!([
            {"id":"c1","kind":"delegation","fromAgentId":"a","fromTaskId":"parent","toTaskId":"child","toAgentId":"a","requestId":"r","text":"child","status":"running","createdAt":0,"updatedAt":0}
        ])).unwrap();
        let panes = HashSet::from(["parent".into(), "child".into(), "unrelated".into()]);
        let initial = prepare(
            snapshot.clone(),
            panes.clone(),
            &PublicationChanges::default(),
            None,
        )
        .unwrap();
        snapshot.tasks[1].updated_at = 100;
        let activity = prepare(
            snapshot.clone(),
            panes.clone(),
            &PublicationChanges::default(),
            Some(initial.index),
        )
        .unwrap();
        assert_eq!(
            activity.sync_tasks,
            HashSet::from(["parent".into(), "child".into()])
        );
        assert!(activity.histories.is_empty());
        assert_eq!(activity.snapshot["tasks"][1]["updatedAt"], 100);
        assert!(
            activity
                .transcript_context_unchanged_tasks
                .contains("child")
        );
        assert!(
            !activity
                .transcript_context_unchanged_tasks
                .contains("parent")
        );
        // Titles remain conservative because cross-task links can show them.
        snapshot.tasks[1].title = "renamed child".into();
        let renamed = prepare(
            snapshot,
            panes.clone(),
            &PublicationChanges::default(),
            Some(activity.index),
        )
        .unwrap();
        assert_eq!(renamed.sync_tasks, panes);
        assert!(renamed.transcript_context_unchanged_tasks.is_empty());
    }
    #[test]
    fn message_removal_reconciles_empty_authoritative_history() {
        let mut snapshot = default_snapshot();
        snapshot.messages = vec![message("gone", "a")].into();
        let panes = HashSet::from(["a".into()]);
        let initial = prepare(
            snapshot.clone(),
            panes.clone(),
            &PublicationChanges {
                reset: true,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        snapshot.messages.clear();
        let next = prepare(
            snapshot,
            panes,
            &PublicationChanges {
                message_tasks: HashSet::from(["a".into()]),
                ..Default::default()
            },
            Some(initial.index),
        )
        .unwrap();
        assert_eq!(next.histories["a"].len(), 0);
        assert!(next.sync_tasks.contains("a"));
    }
    #[test]
    fn nested_collaboration_output_refreshes_ancestor_without_reconciling_its_history() {
        let mut snapshot = default_snapshot();
        snapshot.collaborations = serde_json::from_value(serde_json::json!([
            {"id":"c1","kind":"delegation","fromAgentId":"a","fromTaskId":"parent","toTaskId":"child","toAgentId":"a","requestId":"r1","text":"first","status":"running","createdAt":0,"updatedAt":0},
            {"id":"c2","kind":"delegation","fromAgentId":"a","fromTaskId":"child","toTaskId":"grandchild","toAgentId":"a","requestId":"r2","text":"next","status":"running","createdAt":0,"updatedAt":0},
            {"id":"c3","kind":"delegation","fromAgentId":"a","fromTaskId":"grandchild","toTaskId":"parent","toAgentId":"a","requestId":"r3","text":"cycle","status":"running","createdAt":0,"updatedAt":0}
        ])).unwrap();
        let panes = HashSet::from(["parent".into(), "unrelated".into()]);
        let first = prepare(
            snapshot.clone(),
            panes.clone(),
            &PublicationChanges {
                reset: true,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        snapshot.messages.push(message("output", "grandchild"));
        let next = prepare(
            snapshot,
            panes,
            &PublicationChanges {
                message_tasks: HashSet::from(["grandchild".into()]),
                ..Default::default()
            },
            Some(first.index),
        )
        .unwrap();
        assert_eq!(next.sync_tasks, HashSet::from(["parent".into()]));
        assert!(next.histories.is_empty());
        assert!(!next.transcript_context_unchanged_tasks.contains("parent"));
    }
    #[test]
    fn own_message_changes_reuse_context_but_reset_metadata_and_events_do_not() {
        let mut snapshot = default_snapshot();
        snapshot.messages = vec![message("stream", "a")].into();
        let panes = HashSet::from(["a".into()]);
        let first = prepare(
            snapshot.clone(),
            panes.clone(),
            &PublicationChanges::default(),
            None,
        )
        .unwrap();
        assert!(first.transcript_context_unchanged_tasks.is_empty());
        snapshot
            .messages
            .update_by_id("stream", |message| message.text = "new body".into())
            .unwrap();
        let changes = PublicationChanges {
            message_tasks: panes.clone(),
            ..Default::default()
        };
        let streamed =
            prepare(snapshot.clone(), panes.clone(), &changes, Some(first.index)).unwrap();
        assert_eq!(streamed.transcript_context_unchanged_tasks, panes);
        assert_eq!(streamed.histories["a"][0]["text"], "new body");
        let reset = prepare(
            snapshot.clone(),
            panes.clone(),
            &PublicationChanges {
                reset: true,
                ..Default::default()
            },
            Some(streamed.index.clone()),
        )
        .unwrap();
        assert!(reset.transcript_context_unchanged_tasks.is_empty());
        let mut settings_changed = serde_json::to_value(snapshot.clone()).unwrap();
        settings_changed["settings"]["chatFontSize"] = serde_json::json!(27);
        let settings_changed = prepare(
            serde_json::from_value(settings_changed).unwrap(),
            panes.clone(),
            &changes,
            Some(streamed.index.clone()),
        )
        .unwrap();
        assert!(
            settings_changed
                .transcript_context_unchanged_tasks
                .is_empty()
        );
        snapshot.events = serde_json::from_value(serde_json::json!([{"id":"event","taskId":"a","kind":"status","title":"status changed","detail":"detail","createdAt":0}])).unwrap();
        let event_changed = prepare(snapshot, panes, &changes, Some(streamed.index)).unwrap();
        assert!(event_changed.transcript_context_unchanged_tasks.is_empty());
    }
    #[test]
    fn retiring_snapshot_keeps_json_until_consumers_rebind_without_cloning() {
        let retired = Rc::new(serde_json::json!({"messages":[{"text":"retained body"}]}));
        let weak = Rc::downgrade(&retired);
        let mut pane = retired.clone();
        let mut sidebar = retired.clone();
        let next = Rc::new(serde_json::json!({"messages":[]}));
        pane = next.clone();
        assert!(weak.upgrade().is_some());
        // A remaining sidebar owner prevents transfer. Its separately held
        // retirement reference protects the eventual final consumer release.
        assert!(take_unshared_snapshot(retired).is_none());
        let sidebar_retired = std::mem::replace(&mut sidebar, next);
        assert!(Rc::ptr_eq(&pane, &sidebar));
        let owned = take_unshared_snapshot(sidebar_retired).unwrap();
        assert!(weak.upgrade().is_none());
        assert_eq!(owned["messages"][0]["text"], "retained body");
        // `owned` now contains the original payload and is Send, so production
        // can destroy it on its background executor after this UI transfer.
        std::thread::spawn(move || drop(owned)).join().unwrap();
    }
    #[test]
    fn local_history_race_rebases_once_but_reset_revision_never_replays() {
        assert!(rebase_history_once(
            4,
            5,
            Some("epoch:7"),
            Some("epoch:7"),
            0
        ));
        assert!(!rebase_history_once(
            4,
            5,
            Some("epoch:7"),
            Some("epoch:7"),
            1
        ));
        assert!(!rebase_history_once(
            4,
            5,
            Some("epoch:7"),
            Some("epoch:8"),
            0
        ));
        assert!(!rebase_history_once(
            4,
            5,
            Some("epoch:7"),
            Some("reset:0"),
            0
        ));
        assert!(!rebase_history_once(
            4,
            4,
            Some("epoch:7"),
            Some("epoch:7"),
            0
        ));
    }
    #[test]
    fn rebased_history_candidate_preserves_another_tasks_same_revision_page() {
        use crate::native_state::{ApplyResult, NativeState};
        use monitter_lib::experimental_desktop::{TaskMessagesPage, UiDeltaResponse};
        let mut snapshot = default_snapshot();
        for id in ["a", "b"] {
            snapshot.tasks.push(serde_json::from_value(serde_json::json!({
                "id":id,"agentId":"agent","title":id,"status":"idle","createdAt":0,"updatedAt":0,
                "hostId":"host","cwd":"/tmp","provider":"codex","model":"test","sandbox":"read-only"
            })).unwrap());
        }
        let mut current = NativeState::default();
        assert!(matches!(
            current.apply(UiDeltaResponse {
                mcp_presence: Default::default(),
                revision: "epoch:7".into(),
                snapshot: Some(snapshot),
                delta: None
            }),
            ApplyResult::FullReset(_)
        ));
        let a_page = TaskMessagesPage {
            revision: "epoch:7".into(),
            messages: vec![message("older-a", "a")],
            next_before_id: None,
        };
        let mut stale_candidate = current.clone();
        stale_candidate
            .merge_task_page("a", a_page.clone())
            .unwrap();
        current
            .merge_task_page(
                "b",
                TaskMessagesPage {
                    revision: "epoch:7".into(),
                    messages: vec![message("older-b", "b")],
                    next_before_id: None,
                },
            )
            .unwrap();
        assert!(rebase_history_once(
            3,
            4,
            Some(&a_page.revision),
            current.revision(),
            0
        ));
        // Retry starts from the latest cache; the first worker's candidate is
        // never installed and cannot erase B's already accepted older page.
        let mut rebased_candidate = current.clone();
        rebased_candidate.merge_task_page("a", a_page).unwrap();
        let ids: HashSet<_> = rebased_candidate
            .snapshot()
            .unwrap()
            .messages
            .iter()
            .map(|row| row.id.as_str())
            .collect();
        assert_eq!(ids, HashSet::from(["older-a", "older-b"]));
        assert!(
            !stale_candidate
                .snapshot()
                .unwrap()
                .messages
                .iter()
                .any(|row| row.id == "older-b")
        );
    }
    fn boundary_snapshot() -> Value {
        serde_json::json!({"tasks":[{"id":"t"}], "messages":[{"id":"older","taskId":"t"}], "channels":[{"id":"c","messages":[{"id":"channel-older"}]}]})
    }
    fn accepted_boundaries() -> PublicationChanges {
        PublicationChanges {
            message_tasks: HashSet::from(["t".into()]),
            task_page_boundaries: HashMap::from([(
                "t".into(),
                PageBoundary::new("epoch:7".into(), Some("older".into())),
            )]),
            channel_page_boundaries: HashMap::from([(
                "c".into(),
                PageBoundary::new("epoch:7".into(), None),
            )]),
            ..Default::default()
        }
    }
    #[test]
    fn page_after_pending_reset_keeps_more_and_complete_boundaries_at_current_revision() {
        let mut queue = PublicationQueue::default();
        queue.enqueue(PublicationChanges {
            reset: true,
            reset_channels: HashSet::from(["c".into()]),
            ..Default::default()
        });
        let (old_generation, reset) = queue.start().unwrap();
        queue.enqueue(accepted_boundaries());
        assert!(!queue.finish(old_generation, reset));
        let (_, changes) = queue.start().unwrap();
        let snapshot = boundary_snapshot();
        assert!(changes.reset);
        assert_eq!(
            changes
                .task_boundary("t", Some("epoch:7"), &snapshot)
                .unwrap()
                .next_before_id
                .as_deref(),
            Some("older")
        );
        assert_eq!(
            changes
                .channel_boundary("c", Some("epoch:7"), &snapshot)
                .unwrap()
                .next_before_id,
            None
        );
        // A new epoch can never reuse the accepted old-epoch boundary.
        assert!(
            changes
                .task_boundary("t", Some("reset:0"), &snapshot)
                .is_none()
        );
        assert!(
            changes
                .channel_boundary("c", Some("reset:0"), &snapshot)
                .is_none()
        );
    }
    #[test]
    fn reset_after_page_does_not_resurrect_boundary_even_at_same_backend_revision() {
        let mut queue = PublicationQueue::default();
        queue.enqueue(accepted_boundaries());
        let (old_generation, page) = queue.start().unwrap();
        queue.enqueue(PublicationChanges {
            reset: true,
            ..Default::default()
        });
        assert!(!queue.finish(old_generation, page));
        let (_, changes) = queue.start().unwrap();
        let snapshot = boundary_snapshot();
        assert!(
            changes
                .task_boundary("t", Some("epoch:7"), &snapshot)
                .is_none()
        );
        assert!(
            changes
                .channel_boundary("c", Some("epoch:7"), &snapshot)
                .is_none()
        );
    }
    #[test]
    fn scoped_channel_reset_and_deleted_cursor_invalidate_only_current_boundary_scope() {
        let mut queue = PublicationQueue::default();
        queue.enqueue(accepted_boundaries());
        queue.enqueue(PublicationChanges {
            reset_channels: HashSet::from(["c".into()]),
            ..Default::default()
        });
        let (_, changes) = queue.start().unwrap();
        let mut snapshot = boundary_snapshot();
        assert!(
            changes
                .channel_boundary("c", Some("epoch:7"), &snapshot)
                .is_none()
        );
        assert!(
            changes
                .task_boundary("t", Some("epoch:7"), &snapshot)
                .is_some()
        );
        snapshot["messages"] = serde_json::json!([]);
        assert!(
            changes
                .task_boundary("t", Some("epoch:7"), &snapshot)
                .is_none()
        );
        snapshot["tasks"] = serde_json::json!([]);
        assert!(
            changes
                .task_boundary("t", Some("epoch:7"), &snapshot)
                .is_none()
        );
    }
    #[test]
    fn coalesced_old_worker_cannot_replace_newest_accepted_boundary() {
        let mut queue = PublicationQueue::default();
        queue.enqueue(accepted_boundaries());
        let (old_generation, old_page) = queue.start().unwrap();
        let mut newest = accepted_boundaries();
        newest
            .task_page_boundaries
            .insert("t".into(), PageBoundary::new("epoch:7".into(), None));
        queue.enqueue(newest);
        assert!(!queue.finish(old_generation, old_page));
        let (_, changes) = queue.start().unwrap();
        assert_eq!(
            changes
                .task_boundary("t", Some("epoch:7"), &boundary_snapshot())
                .unwrap()
                .next_before_id,
            None
        );
    }
    #[test]
    fn failed_preparation_stays_dirty_until_unchanged_refresh_or_new_source_change() {
        use crate::native_state::{ApplyResult, NativeState};
        use monitter_lib::experimental_desktop::UiDeltaResponse;
        let mut native = NativeState::default();
        let ApplyResult::FullReset(changes) = native.apply(UiDeltaResponse {
            mcp_presence: Default::default(),
            revision: "epoch:7".into(),
            snapshot: Some(default_snapshot()),
            delta: None,
        }) else {
            panic!("reset expected");
        };
        let mut queue = PublicationQueue::default();
        let mut reset_changes = PublicationChanges::from_changes(true, changes);
        reset_changes.removed_tasks.insert("deleted-task".into());
        reset_changes.reset_channels.insert("c".into());
        queue.enqueue(reset_changes);
        let (generation, changes) = queue.start().unwrap();
        assert!(queue.finish(generation, changes.clone()));
        queue.fail(changes);
        assert!(queue.start().is_none());
        assert!(queue.start().is_none()); // No completion-driven retry loop.
        assert_eq!(
            native.apply(UiDeltaResponse {
                mcp_presence: Default::default(),
                revision: "epoch:7".into(),
                snapshot: None,
                delta: None
            }),
            ApplyResult::Unchanged
        );
        assert!(queue.resume_failed());
        assert!(!queue.resume_failed());
        let (retry_generation, retry) = queue.start().unwrap();
        assert_eq!(retry_generation, generation);
        assert!(retry.reset);
        assert_eq!(retry.reset_generation, Some(generation));
        assert!(retry.removed_tasks.contains("deleted-task"));
        assert!(retry.reset_channels.contains("c"));
        assert!(queue.finish(retry_generation, retry.clone()));
        queue.fail(retry);
        assert!(queue.start().is_none());
        // A genuinely new source change also resumes the same retained reset.
        queue.enqueue(PublicationChanges {
            message_tasks: HashSet::from(["new-output".into()]),
            ..Default::default()
        });
        let (new_generation, changed) = queue.start().unwrap();
        assert!(new_generation > generation);
        assert!(changed.reset);
        assert!(changed.message_tasks.contains("new-output"));
    }
    #[test]
    fn channel_messages_do_not_leak_into_metadata_and_reuse_cached_serialization() {
        use monitter_lib::model::{Channel, ChannelMessage};
        let mut snapshot = default_snapshot();
        snapshot.channels.push(Channel {
            id: "chan-1".into(),
            name: "General".into(),
            description: String::new(),
            agent_ids: vec![],
            messages: vec![ChannelMessage {
                id: "cm-1".into(),
                role: "assistant".into(),
                agent_id: None,
                text: "first channel message".into(),
                created_at: 10,
                task_id: None,
                attachments: Vec::new(),
            }]
            .into(),
            agent_conversation_enabled: false,
            agent_conversation_turn_limit: 6,
            agent_conversation_turns_used: 0,
            agent_conversation_paused: false,
        });
        let panes = HashSet::from(["task-a".into()]);
        let first = prepare(
            snapshot.clone(),
            panes.clone(),
            &PublicationChanges {
                reset: true,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        assert!(first.index.source.as_ref().unwrap().channels[0].messages.is_empty());
        assert_eq!(
            first.snapshot["channels"][0]["messages"][0]["text"],
            "first channel message"
        );
        // Unchanged channel messages reuse both metadata and serialized messages Arcs.
        let unchanged = prepare(
            snapshot.clone(),
            panes.clone(),
            &PublicationChanges::default(),
            Some(first.index.clone()),
        )
        .unwrap();
        assert!(Arc::ptr_eq(
            first.index.source.as_ref().unwrap(),
            unchanged.index.source.as_ref().unwrap()
        ));
        assert!(Arc::ptr_eq(
            &first.index.channel_messages["chan-1"].1,
            &unchanged.index.channel_messages["chan-1"].1,
        ));
        assert!(unchanged.sync_tasks.is_empty());
        // Appending a channel message updates snapshot["channels"][0]["messages"]
        // without mutating metadata or invalidating unrelated chat panes.
        snapshot.channels[0].messages.push(ChannelMessage {
            id: "cm-2".into(),
            role: "user".into(),
            agent_id: None,
            text: "second channel message".into(),
            created_at: 20,
            task_id: None,
            attachments: Vec::new(),
        });
        let updated = prepare(
            snapshot,
            panes,
            &PublicationChanges {
                changed_channels: HashSet::from(["chan-1".into()]),
                ..Default::default()
            },
            Some(unchanged.index.clone()),
        )
        .unwrap();
        assert!(updated.index.source.as_ref().unwrap().channels[0].messages.is_empty());
        assert!(Arc::ptr_eq(
            unchanged.index.source.as_ref().unwrap(),
            updated.index.source.as_ref().unwrap()
        ));
        assert!(updated.sync_tasks.is_empty());
        assert_eq!(updated.snapshot["channels"][0]["messages"].as_array().unwrap().len(), 2);
        assert_eq!(
            updated.snapshot["channels"][0]["messages"][1]["text"],
            "second channel message"
        );
    }
    #[test]
    fn cached_events_reuse_when_unchanged_and_reflect_updates_immediately() {
        let mut snapshot = default_snapshot();
        snapshot.events.push(Arc::new(RunEvent {
            id: "e1".into(),
            task_id: "a".into(),
            kind: "tool".into(),
            title: "Read".into(),
            detail: Arc::<str>::from("file.rs"),
            created_at: 10,
        }));
        let panes = HashSet::from(["a".into(), "b".into()]);
        let first = prepare(
            snapshot.clone(),
            panes.clone(),
            &PublicationChanges {
                reset: true,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        assert_eq!(first.snapshot["events"].as_array().unwrap().len(), 1);
        assert_eq!(first.snapshot["events"][0]["title"], "Read");
        // Unchanged events reuse the serialized Arc without re-serializing.
        let second = prepare(
            snapshot.clone(),
            panes.clone(),
            &PublicationChanges::default(),
            Some(first.index.clone()),
        )
        .unwrap();
        assert!(Arc::ptr_eq(
            &first.index.serialized_events,
            &second.index.serialized_events
        ));
        assert!(second.sync_tasks.is_empty());
        assert_eq!(second.transcript_context_unchanged_tasks, panes);
        // Appending an event for task "a" updates snapshot["events"] and invalidates
        // only task "a", leaving task "b" unchanged.
        snapshot.events.push(Arc::new(RunEvent {
            id: "e2".into(),
            task_id: "a".into(),
            kind: "tool".into(),
            title: "Edit".into(),
            detail: Arc::<str>::from("file.rs"),
            created_at: 20,
        }));
        let third = prepare(
            snapshot.clone(),
            panes.clone(),
            &PublicationChanges::default(),
            Some(second.index.clone()),
        )
        .unwrap();
        assert!(!Arc::ptr_eq(
            &second.index.serialized_events,
            &third.index.serialized_events
        ));
        assert_eq!(third.snapshot["events"].as_array().unwrap().len(), 2);
        assert_eq!(third.snapshot["events"][1]["title"], "Edit");
        assert_eq!(third.sync_tasks, HashSet::from(["a".into()]));
        assert!(!third.transcript_context_unchanged_tasks.contains("a"));
        assert!(third.transcript_context_unchanged_tasks.contains("b"));
        // Replacing an event in place also updates snapshot["events"] immediately.
        snapshot
            .events
            .update_by_id("e2", |row| {
                *row = Arc::new(RunEvent {
                    id: "e2".into(),
                    task_id: "a".into(),
                    kind: "tool".into(),
                    title: "Edit Complete".into(),
                    detail: Arc::<str>::from("file.rs"),
                    created_at: 20,
                });
            })
            .unwrap();
        let fourth = prepare(
            snapshot,
            panes,
            &PublicationChanges::default(),
            Some(third.index),
        )
        .unwrap();
        assert_eq!(fourth.snapshot["events"][1]["title"], "Edit Complete");
        assert_eq!(fourth.sync_tasks, HashSet::from(["a".into()]));
        assert!(fourth.transcript_context_unchanged_tasks.contains("b"));
    }
    #[test]
    fn subagent_transcripts_reuse_cache_when_unchanged_and_invalidate_on_change() {
        let mut snapshot = default_snapshot();
        snapshot.subagent_transcripts.insert(
            "sub-1".into(),
            vec![SubagentTranscriptEntry {
                id: "entry-1".into(),
                role: "assistant".into(),
                text: "working".into(),
                created_at: 10,
            }]
            .into(),
        );
        let panes = HashSet::from(["a".into()]);
        let first = prepare(
            snapshot.clone(),
            panes.clone(),
            &PublicationChanges {
                reset: true,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        assert!(first.index.source.as_ref().unwrap().subagent_transcripts.is_empty());
        assert_eq!(
            first.snapshot["subagentTranscripts"]["sub-1"][0]["text"],
            "working"
        );
        let unchanged = prepare(
            snapshot.clone(),
            panes.clone(),
            &PublicationChanges::default(),
            Some(first.index.clone()),
        )
        .unwrap();
        assert!(Arc::ptr_eq(
            &first.index.subagent_transcripts["sub-1"].1,
            &unchanged.index.subagent_transcripts["sub-1"].1
        ));
        assert!(unchanged.sync_tasks.is_empty());
        assert!(unchanged.transcript_context_unchanged_tasks.contains("a"));
        snapshot
            .subagent_transcripts
            .get_mut("sub-1")
            .unwrap()
            .push(SubagentTranscriptEntry {
                id: "entry-2".into(),
                role: "assistant".into(),
                text: "done".into(),
                created_at: 20,
            });
        let updated = prepare(
            snapshot,
            panes,
            &PublicationChanges::default(),
            Some(unchanged.index),
        )
        .unwrap();
        assert_eq!(
            updated.snapshot["subagentTranscripts"]["sub-1"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            updated.snapshot["subagentTranscripts"]["sub-1"][1]["text"],
            "done"
        );
        assert!(updated.sync_tasks.contains("a"));
        assert!(updated.transcript_context_unchanged_tasks.is_empty());
    }
    fn equivalence_snapshot() -> Snapshot {
        let mut value = serde_json::to_value(default_snapshot()).unwrap();
        value["tasks"] = serde_json::json!([
            {"id":"a","agentId":"agent","projectId":"p","title":"a","status":"running","createdAt":0,"updatedAt":0,"hostId":"host","cwd":"/p","provider":"codex","model":"default","sandbox":"read-only"}
        ]);
        value["projects"] = serde_json::json!([
            {"id":"p","name":"Project","description":"","buildManagementEnabled":true}
        ]);
        value["buildRequests"] = serde_json::json!([
            {"id":"request","projectId":"p","taskId":"a","agentId":"agent","hostId":"host","requestId":"r","title":"Build","command":"make","cwd":"/p","targetKey":"debug","status":"ready","buildRunId":null,"createdAt":1,"updatedAt":1}
        ]);
        let mut snapshot: Snapshot = serde_json::from_value(value).unwrap();
        snapshot.messages = vec![message("m1", "a")].into();
        snapshot.events.push(Arc::new(RunEvent {
            id: "e1".into(),
            task_id: "a".into(),
            kind: "tool".into(),
            title: "Read".into(),
            detail: Arc::<str>::from("file.rs"),
            created_at: 10,
        }));
        snapshot.subagent_transcripts.insert(
            "sub".into(),
            vec![SubagentTranscriptEntry {
                id: "entry-1".into(),
                role: "assistant".into(),
                text: "working".into(),
                created_at: 10,
            }]
            .into(),
        );
        snapshot
    }
    #[test]
    fn incremental_publication_equals_cold_publication_after_each_change() {
        let mut snapshot = equivalence_snapshot();
        let panes = HashSet::from(["a".into()]);
        let mut previous = prepare(
            snapshot.clone(),
            panes.clone(),
            &PublicationChanges::default(),
            None,
        )
        .unwrap()
        .index;
        let steps: [(&str, fn(&mut Snapshot)); 8] = [
            ("event append", |s| {
                s.events.push(Arc::new(RunEvent {
                    id: "e2".into(),
                    task_id: "a".into(),
                    kind: "tool".into(),
                    title: "Edit".into(),
                    detail: Arc::<str>::from("file.rs"),
                    created_at: 20,
                }));
            }),
            ("event replace", |s| {
                s.events
                    .update_by_id("e2", |row| {
                        let mut next = (**row).clone();
                        next.title = "Edited".into();
                        *row = Arc::new(next);
                    })
                    .unwrap();
            }),
            ("message", |s| {
                s.messages
                    .update_by_id("m1", |row| row.text.push_str(" more"))
                    .unwrap();
                s.messages.push(message("m2", "a"));
            }),
            ("task", |s| {
                s.tasks[0].title = "renamed".into();
                s.tasks[0].updated_at = 5;
            }),
            ("transcript", |s| {
                s.subagent_transcripts
                    .get_mut("sub")
                    .unwrap()
                    .push(SubagentTranscriptEntry {
                        id: "entry-2".into(),
                        role: "assistant".into(),
                        text: "done".into(),
                        created_at: 20,
                    });
            }),
            ("settings", |s| s.settings.chat_line_height += 0.5),
            ("project opt-in", |s| {
                s.projects[0].build_management_enabled = false;
            }),
            ("no change", |_| {}),
        ];
        for (name, apply) in steps {
            apply(&mut snapshot);
            let changes = PublicationChanges {
                message_tasks: if name == "message" {
                    panes.clone()
                } else {
                    HashSet::new()
                },
                ..Default::default()
            };
            let next = prepare(snapshot.clone(), panes.clone(), &changes, Some(previous)).unwrap();
            let cold = prepare(
                snapshot.clone(),
                panes.clone(),
                &PublicationChanges {
                    reset: true,
                    ..Default::default()
                },
                None,
            )
            .unwrap();
            assert_eq!(next.snapshot, cold.snapshot, "{name}");
            assert_eq!(
                next.index.build_management, cold.index.build_management,
                "{name}"
            );
            assert_eq!(next.index.task_activity, cold.index.task_activity, "{name}");
            assert_eq!(next.index.task_statuses, cold.index.task_statuses, "{name}");
            // The published shape is the plain serialisation of the snapshot,
            // apart from the pane-owned messages and the added context.
            let mut plain = serde_json::to_value(&snapshot).unwrap();
            plain["messages"] = serde_json::json!([]);
            plain["nativeMessageContext"] = next.snapshot["nativeMessageContext"].clone();
            assert_eq!(*next.snapshot, plain, "{name}");
            previous = next.index;
        }
    }
    #[test]
    fn streaming_body_only_update_reuses_published_snapshot_and_shares_typed_arc() {
        let mut snapshot = equivalence_snapshot();
        snapshot.messages = vec![{
            let mut row = message("stream-1", "a");
            row.stream_status = Some("streaming".into());
            row
        }]
        .into();
        let panes = HashSet::from(["a".into()]);
        let first_arc = Arc::new(snapshot.clone());
        let first = prepare_shared(
            first_arc.clone(),
            panes.clone(),
            &PublicationChanges {
                reset: true,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        assert!(Arc::ptr_eq(&first_arc, &first.typed_snapshot));

        snapshot
            .messages
            .update_by_id("stream-1", |row| row.text.push_str(" chunk"))
            .unwrap();
        let second_arc = Arc::new(snapshot);
        let second = prepare_shared(
            second_arc.clone(),
            panes,
            &PublicationChanges {
                message_tasks: HashSet::from(["a".into()]),
                message_ids: HashSet::from(["stream-1".into()]),
                ..Default::default()
            },
            Some(first.index.clone()),
        )
        .unwrap();
        assert!(Arc::ptr_eq(&second_arc, &second.typed_snapshot));
        assert!(second.body_only_tasks.contains("a"));
        assert!(Arc::ptr_eq(&first.snapshot, &second.snapshot));
        assert!(Arc::ptr_eq(
            first.index.source.as_ref().unwrap(),
            second.index.source.as_ref().unwrap()
        ));
    }
    #[test]
    fn unchanged_sections_and_rows_are_not_reserialized() {
        let mut snapshot = equivalence_snapshot();
        let first = prepare(
            snapshot.clone(),
            HashSet::new(),
            &PublicationChanges::default(),
            None,
        )
        .unwrap();
        snapshot.tasks[0].updated_at = 100;
        snapshot.events.push(Arc::new(RunEvent {
            id: "e2".into(),
            task_id: "a".into(),
            kind: "tool".into(),
            title: "Edit".into(),
            detail: Arc::<str>::from("file.rs"),
            created_at: 20,
        }));
        let next = prepare(
            snapshot,
            HashSet::new(),
            &PublicationChanges::default(),
            Some(first.index.clone()),
        )
        .unwrap();
        for (key, section) in &first.index.sections {
            // `events` here is the emptied placeholder; rows have their own cache.
            assert_eq!(
                Arc::ptr_eq(section, &next.index.sections[key]),
                *key != "tasks",
                "{key}"
            );
        }
        assert!(Arc::ptr_eq(
            &first.index.serialized_events[0],
            &next.index.serialized_events[0]
        ));
        assert!(Arc::ptr_eq(
            &first.index.build_management,
            &next.index.build_management
        ));
        assert!(Arc::ptr_eq(
            &first.index.message_context,
            &next.index.message_context
        ));
        assert_eq!(next.snapshot["tasks"][0]["updatedAt"], 100);
    }
}
