//! Pure projection for the new-tab existing-chat picker.
//!
//! This intentionally indexes only task metadata. Message bodies, transcripts,
//! and other private conversation contents are not part of picker search.

use monitter_lib::model::{Snapshot, Task};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionEntry {
    pub id: String,
    pub title: String,
    pub agent_name: String,
    pub project_name: String,
    /// Lowercase title/agent/project/model/cwd metadata for local filtering.
    pub search_text: String,
    pub updated_at: i64,
    pub status: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PickerGroups {
    pub running: Vec<SessionEntry>,
    pub recent: Vec<SessionEntry>,
}

impl PickerGroups {
    /// Classify each matching chat once. These windows count local calendar
    /// dates (including today), not fixed 24-hour periods across DST changes.
    pub fn sections(&self, today: chrono::NaiveDate, query: &str) -> Vec<(&'static str, Vec<&SessionEntry>)> {
        let searching = !query.trim().is_empty();
        let mut sections = ["Running", "Active Today", "Last 3 Days", "Last Week", "Older Matches"]
            .map(|heading| (heading, Vec::new()));
        for entry in self.running.iter().chain(&self.recent).filter(|e| matches_query(e, query)) {
            let index = if entry.status == "running" {
                0
            } else {
                let age = (entry.updated_at > 0).then(|| chrono::DateTime::from_timestamp_millis(entry.updated_at))
                    .flatten().map(|dt| (today - dt.with_timezone(&chrono::Local).date_naive()).num_days());
                match age {
                    Some(..=0) => 1,
                    Some(1..=2) => 2,
                    Some(3..=6) => 3,
                    _ if searching => 4,
                    _ => continue,
                }
            };
            sections[index].1.push(entry);
        }
        sections.into_iter().filter(|(_, entries)| !entries.is_empty()).collect()
    }
}

fn activity_time(task: &Value) -> i64 {
    ["updatedAt", "createdAt"].into_iter()
        .find_map(|key| task[key].as_i64().filter(|&t| t > 0)).unwrap_or_default()
}

fn typed_activity_time(task: &Task) -> i64 {
    if task.updated_at > 0 {
        task.updated_at
    } else if task.created_at > 0 {
        task.created_at
    } else {
        0
    }
}

/// Build running and recent picker groups directly from a typed `Snapshot`
/// without JSON indexing. Internal-agent tasks are excluded just like in
/// published UI snapshots.
pub fn build_entries_from_snapshot(snapshot: &Snapshot, query: &str) -> PickerGroups {
    let internal_agents: HashSet<&str> = snapshot
        .agents
        .iter()
        .filter(|agent| agent.internal)
        .map(|agent| agent.id.as_str())
        .collect();
    let agent_names: HashMap<&str, &str> = snapshot
        .agents
        .iter()
        .filter_map(|agent| Some((nonempty(&agent.id)?, nonempty(&agent.name)?)))
        .collect();
    let project_names: HashMap<&str, &str> = snapshot
        .projects
        .iter()
        .filter_map(|project| Some((nonempty(&project.id)?, nonempty(&project.name)?)))
        .collect();
    let mut groups = PickerGroups::default();
    let mut latest: HashMap<&str, &Task> = HashMap::new();
    for task in &snapshot.tasks {
        if internal_agents.contains(task.agent_id.as_str()) {
            continue;
        }
        let Some(id) = nonempty(&task.id) else {
            continue;
        };
        let slot = latest.entry(id).or_insert(task);
        if typed_activity_time(task) >= typed_activity_time(slot) {
            *slot = task;
        }
    }
    for (id, task) in latest {
        if task.archived {
            continue;
        }
        let title = nonempty(&task.title).unwrap_or("Untitled chat").to_owned();
        let agent_name = agent_names
            .get(task.agent_id.as_str())
            .copied()
            .or_else(|| task.archived_agent_name.as_deref().and_then(nonempty))
            .unwrap_or("Agent")
            .to_owned();
        let project_name = task
            .project_id
            .as_deref()
            .and_then(|project_id| project_names.get(project_id).copied())
            .unwrap_or_default()
            .to_owned();
        let search_text = format!(
            "{title}\n{agent_name}\n{project_name}\n{}\n{}",
            task.model, task.cwd
        )
        .to_lowercase();
        let entry = SessionEntry {
            id: id.to_owned(),
            title,
            agent_name,
            project_name,
            search_text,
            updated_at: typed_activity_time(task),
            status: task.status.clone(),
        };
        if entry.status == "running" {
            groups.running.push(entry);
        } else {
            groups.recent.push(entry);
        }
    }

    groups.running.retain(|entry| matches_query(entry, query));
    groups.recent.retain(|entry| matches_query(entry, query));
    groups.running.sort_by(session_order);
    groups.recent.sort_by(session_order);
    groups
}

/// Build running and recent picker groups from the current task, agent, and
/// project snapshots. Search is applied before returning either group, so an
/// old session remains discoverable regardless of any UI display limit.
pub fn build_entries(
    tasks: &[Value],
    agents: &[Value],
    projects: &[Value],
    query: &str,
) -> PickerGroups {
    let agent_names: HashMap<&str, &str> = agents
        .iter()
        .filter_map(|agent| {
            let id = nonempty(agent.get("id")?.as_str()?)?;
            let name = nonempty(agent.get("name")?.as_str()?)?;
            Some((id, name))
        })
        .collect();
    let project_names: HashMap<&str, &str> = projects
        .iter()
        .filter_map(|project| {
            let id = nonempty(project.get("id")?.as_str()?)?;
            let name = nonempty(project.get("name")?.as_str()?)?;
            Some((id, name))
        })
        .collect();
    let mut groups = PickerGroups::default();
    // Snapshots normally contain one row per ID. Resolve repeated rows before
    // filtering (including archives), so stale copies cannot reappear in search.
    let mut latest = HashMap::new();
    for task in tasks {
        let Some(id) = task["id"].as_str().and_then(nonempty) else { continue };
        let slot = latest.entry(id).or_insert(task);
        if activity_time(task) >= activity_time(slot) { *slot = task; }
    }
    for (id, task) in latest {
        if task["archived"].as_bool() == Some(true) { continue; }
        let title = task
            .get("title")
            .and_then(Value::as_str)
            .and_then(nonempty)
            .unwrap_or("Untitled chat")
            .to_owned();
        let agent_name = task
            .get("agentId")
            .and_then(Value::as_str)
            .and_then(|agent_id| agent_names.get(agent_id).copied())
            .or_else(|| {
                task.get("archivedAgentName")
                    .and_then(Value::as_str)
                    .and_then(nonempty)
            })
            .unwrap_or("Agent")
            .to_owned();
        let project_name = task
            .get("projectId")
            .and_then(Value::as_str)
            .and_then(|project_id| project_names.get(project_id).copied())
            .unwrap_or_default()
            .to_owned();
        let model = task
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let cwd = task.get("cwd").and_then(Value::as_str).unwrap_or_default();
        let search_text =
            format!("{title}\n{agent_name}\n{project_name}\n{model}\n{cwd}").to_lowercase();

        let status = task
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let entry = SessionEntry {
            id: id.to_owned(),
            title,
            agent_name,
            project_name,
            search_text,
            updated_at: activity_time(task),
            status,
        };
        if entry.status == "running" {
            groups.running.push(entry);
        } else {
            groups.recent.push(entry);
        }
    }

    groups.running.retain(|entry| matches_query(entry, query));
    groups.recent.retain(|entry| matches_query(entry, query));
    groups.running.sort_by(session_order);
    groups.recent.sort_by(session_order);
    groups
}

/// Match all whitespace-separated query terms against the entry's precomputed
/// lowercase metadata. This lets the UI filter entries as the user types
/// without retaining full task payloads.
pub fn matches_query(entry: &SessionEntry, query: &str) -> bool {
    query
        .split_whitespace()
        .map(str::to_lowercase)
        .all(|term| entry.search_text.contains(&term))
}

fn nonempty(value: &str) -> Option<&str> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then_some(trimmed)
}

fn session_order(left: &SessionEntry, right: &SessionEntry) -> std::cmp::Ordering {
    right
        .updated_at
        .cmp(&left.updated_at)
        .then_with(|| left.id.cmp(&right.id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn task(id: &str, status: &str, updated_at: i64) -> Value {
        json!({
            "id": id,
            "title": format!("Chat {id}"),
            "status": status,
            "updatedAt": updated_at,
        })
    }

    #[test]
    fn running_sessions_are_separate_and_newest_first() {
        let groups = build_entries(
            &[
                task("idle", "idle", 100),
                task("run-old", "running", 200),
                task("run-new", "running", 300),
            ],
            &[],
            &[],
            "",
        );
        assert_eq!(ids(&groups.running), ["run-new", "run-old"]);
        assert_eq!(ids(&groups.recent), ["idle"]);
    }

    #[test]
    fn archived_and_invalid_ids_are_excluded() {
        let groups = build_entries(
            &[
                task("visible", "idle", 1),
                json!({"id":"archived","archived":true,"status":"running"}),
                json!({"id":"","status":"idle"}),
                json!({"status":"idle"}),
            ],
            &[],
            &[],
            "",
        );
        assert!(groups.running.is_empty());
        assert_eq!(ids(&groups.recent), ["visible"]);
    }

    #[test]
    fn older_sessions_are_searched_without_a_recent_cap() {
        let mut tasks = (0..80)
            .map(|index| task(&format!("new-{index:02}"), "idle", 1000 - index))
            .collect::<Vec<_>>();
        tasks.push(
            json!({"id":"old","title":"Needle in the archive","status":"idle","updatedAt":1}),
        );
        let groups = build_entries(&tasks, &[], &[], "needle archive");
        assert_eq!(ids(&groups.recent), ["old"]);
    }

    #[test]
    fn all_terms_match_metadata_case_insensitively() {
        let groups = build_entries(
            &[
                json!({"id":"s","title":"Quarterly Review","status":"idle","updatedAt":1,"agentId":"a","projectId":"p","model":"Model-X","cwd":"/Users/alex/Work"}),
            ],
            &[json!({"id":"a","name":"Research Agent"})],
            &[json!({"id":"p","name":"Claims Portal"})],
            "  RESEARCH claims MODEL-X  ",
        );
        assert_eq!(groups.recent.len(), 1);
        assert_eq!(groups.recent[0].agent_name, "Research Agent");
        assert_eq!(groups.recent[0].project_name, "Claims Portal");
    }

    #[test]
    fn precomputed_entries_can_be_refiltered_without_task_payloads() {
        let groups = build_entries(
            &[
                json!({"id":"s","title":"Quarterly Review","status":"idle","updatedAt":1,"model":"Model-X","cwd":"/Users/alex/Work"}),
            ],
            &[],
            &[],
            "",
        );
        let entry = &groups.recent[0];
        assert!(matches_query(entry, "  MODEL-x work "));
        assert!(!matches_query(entry, "model missing"));
    }

    #[test]
    fn missing_agent_uses_archived_name_or_agent_fallback() {
        let groups = build_entries(
            &[
                json!({"id":"named","title":"","status":"idle","updatedAt":2,"archivedAgentName":"Former Agent"}),
                json!({"id":"missing","status":"idle","updatedAt":1}),
            ],
            &[],
            &[],
            "",
        );
        let named = groups
            .recent
            .iter()
            .find(|entry| entry.id == "named")
            .unwrap();
        assert_eq!(named.agent_name, "Former Agent");
        assert_eq!(named.title, "Untitled chat");
        assert_eq!(groups.recent[1].agent_name, "Agent");
    }

    #[test]
    fn timestamp_ties_use_stable_id_order() {
        let groups = build_entries(
            &[
                task("z", "idle", 10),
                task("a", "idle", 10),
                task("m", "idle", 10),
            ],
            &[],
            &[],
            "",
        );
        assert_eq!(ids(&groups.recent), ["a", "m", "z"]);
    }

    #[test]
    fn a_task_appears_in_only_one_group() {
        let groups = build_entries(&[task("same", "running", 5)], &[], &[], "");
        assert_eq!(groups.running.len(), 1);
        assert!(groups.recent.is_empty());
        assert_eq!(groups.running[0].id, "same");
    }

    #[test]
    fn local_calendar_windows_do_not_overlap_and_old_chats_remain_searchable() {
        use chrono::{Local, TimeZone};
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        let time = |days| Local.from_local_datetime(&(today - chrono::Duration::days(days))
            .and_hms_opt(23, 59, 59).unwrap()).single().unwrap().timestamp_millis();
        let tasks = [task("today", "idle", time(0)), task("yesterday", "idle", time(1)),
            task("two", "idle", time(2)), task("three", "idle", time(3)), task("six", "idle", time(6)),
            task("old", "idle", time(7)), task("running", "running", time(20)),
            task("today", "idle", time(5)), json!({"id":"created","title":"Chat created","createdAt":time(1)}),
            json!({"id":"unknown","title":"Chat unknown"})];
        let groups = build_entries(&tasks, &[], &[], "");
        let buckets = |q| groups.sections(today, q).into_iter().map(|(h, items)|
            (h, items.into_iter().map(|e| e.id.as_str()).collect::<Vec<_>>())).collect::<Vec<_>>();
        assert_eq!(buckets(" "), vec![("Running", vec!["running"]), ("Active Today", vec!["today"]),
            ("Last 3 Days", vec!["created", "yesterday", "two"]), ("Last Week", vec!["three", "six"])]);
        assert_eq!(buckets("CHAT").last().unwrap(), &("Older Matches", vec!["old", "unknown"]));
        assert_eq!(groups.sections(today.succ_opt().unwrap(), "today")[0].0, "Last 3 Days");
    }

    #[test]
    fn typed_snapshot_entries_match_json_entries_and_exclude_internal_tasks() {
        let mut snapshot = monitter_lib::model::default_snapshot();
        snapshot.agents = serde_json::from_value(json!([
            {"id":"a1","name":"Research Agent","description":"","instructions":"","provider":"codex","model":"m","hostId":"h","cwd":"/w","color":"#fff","sandbox":"read-only"},
            {"id":"admin","name":"Monitter Admin","description":"","instructions":"","provider":"codex","model":"m","hostId":"h","cwd":"/w","color":"#fff","sandbox":"read-only","internal":true}
        ])).unwrap();
        snapshot.projects = serde_json::from_value(json!([
            {"id":"p1","name":"Claims Portal","description":""}
        ])).unwrap();
        snapshot.tasks = serde_json::from_value(json!([
            {"id":"t1","agentId":"a1","projectId":"p1","title":"Quarterly Review","status":"running","createdAt":10,"updatedAt":20,"hostId":"h","cwd":"/Users/alex/Work","provider":"codex","model":"Model-X","sandbox":"read-only"},
            {"id":"t2","agentId":"gone","archivedAgentName":"Former Agent","title":"","status":"idle","createdAt":5,"updatedAt":0,"hostId":"h","cwd":"/tmp","provider":"codex","model":"m","sandbox":"read-only"},
            {"id":"t3","agentId":"a1","title":"Archived","status":"running","archived":true,"createdAt":1,"updatedAt":30,"hostId":"h","cwd":"/tmp","provider":"codex","model":"m","sandbox":"read-only"},
            {"id":"t-internal","agentId":"admin","title":"Internal","status":"running","createdAt":1,"updatedAt":40,"hostId":"h","cwd":"/tmp","provider":"codex","model":"m","sandbox":"read-only"}
        ])).unwrap();
        let typed = build_entries_from_snapshot(&snapshot, "");
        assert_eq!(ids(&typed.running), ["t1"]);
        assert_eq!(ids(&typed.recent), ["t2"]);
        assert_eq!(typed.running[0].agent_name, "Research Agent");
        assert_eq!(typed.running[0].project_name, "Claims Portal");
        assert_eq!(typed.recent[0].title, "Untitled chat");
        assert_eq!(typed.recent[0].agent_name, "Former Agent");
        assert_eq!(typed.recent[0].updated_at, 5);

        let mut json_snapshot = serde_json::to_value(&snapshot).unwrap();
        json_snapshot["tasks"]
            .as_array_mut()
            .unwrap()
            .retain(|row| row["agentId"] != "admin");
        let from_json = build_entries(
            json_snapshot["tasks"].as_array().unwrap(),
            json_snapshot["agents"].as_array().unwrap(),
            json_snapshot["projects"].as_array().unwrap(),
            "",
        );
        assert_eq!(typed, from_json);
        let filtered = build_entries_from_snapshot(&snapshot, "RESEARCH claims MODEL-X");
        assert_eq!(ids(&filtered.running), ["t1"]);
        assert!(filtered.recent.is_empty());
    }

    fn ids(entries: &[SessionEntry]) -> Vec<&str> {
        entries.iter().map(|entry| entry.id.as_str()).collect()
    }
}
