//! Small worker-built inputs consumed by the desktop shell. Transcript bodies
//! and activity payloads publish directly to their retained child entities.
use crate::dock_task_tabs::TaskTabs;
use serde_json::Value;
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
struct ShellMetadata {
    settings: SettingsValue,
    tasks: Vec<ShellRow>,
    agents: Vec<ShellRow>,
    projects: Vec<ShellRow>,
    hosts: Vec<ShellRow>,
    channels: Vec<ShellRow>,
    approvals: Vec<ApprovalRow>,
}

impl ShellMetadata {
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
        let metadata = if let Some(prev) = previous.filter(|prev| prev.metadata.matches(snapshot)) {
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

    pub(crate) fn prepare(snapshot: &Value, previous: Option<&Self>) -> Self {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
            .min(i64::MAX as u128) as i64;
        Self::prepare_at(snapshot, previous, now)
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
}
