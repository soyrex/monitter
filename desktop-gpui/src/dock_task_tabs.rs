//! The subset of a publication that affects chat tabs, independent of the
//! global revision, message bodies, task ordering and activity timestamps.
use monitter_lib::model::Snapshot;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct TaskTab {
    pub(crate) title: String,
    pub(crate) working: bool,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct TaskTabs(Arc<HashMap<String, TaskTab>>);

impl TaskTabs {
    pub(crate) fn prepare(snapshot: &Value, previous: Option<&Self>) -> Self {
        let rows = snapshot["tasks"].as_array().map(Vec::as_slice).unwrap_or_default();
        let tab = |row: &Value| row["status"] == "running";
        if let Some(previous) = previous.filter(|previous| {
            rows.len() == previous.0.len()
                && rows.iter().all(|row| {
                    row["id"].as_str().and_then(|id| previous.0.get(id)).is_some_and(|old| {
                        row["title"].as_str().unwrap_or_default() == old.title && tab(row) == old.working
                    })
                })
        }) {
            return previous.clone();
        }
        Self(Arc::new(rows.iter().filter_map(|row| {
            let id = row["id"].as_str()?;
            Some((id.to_owned(), TaskTab {
                title: row["title"].as_str().unwrap_or_default().to_owned(),
                working: tab(row),
            }))
        }).collect()))
    }

    pub(crate) fn prepare_typed(snapshot: &Snapshot, previous: Option<&Self>) -> Self {
        let internal_agents: HashSet<&str> = snapshot
            .agents
            .iter()
            .filter(|agent| agent.internal)
            .map(|agent| agent.id.as_str())
            .collect();
        if let Some(previous) = previous.filter(|previous| {
            let mut count = 0usize;
            for task in &snapshot.tasks {
                if internal_agents.contains(task.agent_id.as_str()) {
                    continue;
                }
                count += 1;
                let matched = previous.0.get(&task.id).is_some_and(|old| {
                    task.title == old.title && (task.status == "running") == old.working
                });
                if !matched {
                    return false;
                }
            }
            count == previous.0.len()
        }) {
            return previous.clone();
        }
        Self(Arc::new(
            snapshot
                .tasks
                .iter()
                .filter(|task| !internal_agents.contains(task.agent_id.as_str()))
                .map(|task| {
                    (
                        task.id.clone(),
                        TaskTab {
                            title: task.title.clone(),
                            working: task.status == "running",
                        },
                    )
                })
                .collect(),
        ))
    }

    pub(crate) fn same_publication(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn changed_tab(&self, pane_id: &str, previous: Option<&Self>) -> Option<&TaskTab> {
        let task_id = pane_id.strip_prefix("chat:")?;
        let next = self.0.get(task_id)?;
        (previous.and_then(|previous| previous.0.get(task_id)) != Some(next)).then_some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ignores_activity_reordering_and_statuses_with_the_same_indicator() {
        let a = TaskTabs::prepare(&json!({"tasks":[
            {"id":"a", "title":"A", "status":"running", "updatedAt":1},
            {"id":"b", "title":"B", "status":"idle"}
        ]}), None);
        let b = TaskTabs::prepare(&json!({"tasks":[
            {"id":"b", "title":"B", "status":"completed"},
            {"id":"a", "title":"A", "status":"running", "updatedAt":2}
        ], "messages":[{"text":"streamed"}]}), Some(&a));
        assert!(a.same_publication(&b));
    }

    #[test]
    fn typed_task_tabs_reuse_publication_across_activity_ticks_and_hide_internal_tasks() {
        let mut snapshot = monitter_lib::model::default_snapshot();
        snapshot.agents = serde_json::from_value(json!([
            {"id":"a","name":"Visible","description":"","instructions":"","provider":"codex","model":"m","hostId":"h","cwd":"/w","color":"#fff","sandbox":"read-only"},
            {"id":"admin","name":"Admin","description":"","instructions":"","provider":"codex","model":"m","hostId":"h","cwd":"/w","color":"#fff","sandbox":"read-only","internal":true}
        ])).unwrap();
        snapshot.tasks = serde_json::from_value(json!([
            {"id":"t1","agentId":"a","title":"A","status":"running","createdAt":0,"updatedAt":1,"hostId":"h","cwd":"/w","provider":"codex","model":"m","sandbox":"read-only"},
            {"id":"t-hidden","agentId":"admin","title":"Hidden","status":"running","createdAt":0,"updatedAt":1,"hostId":"h","cwd":"/w","provider":"codex","model":"m","sandbox":"read-only"}
        ])).unwrap();
        let first = TaskTabs::prepare_typed(&snapshot, None);
        assert!(first.changed_tab("chat:t1", None).is_some());
        assert!(first.changed_tab("chat:t-hidden", None).is_none());
        snapshot.tasks[0].updated_at = 999;
        let second = TaskTabs::prepare_typed(&snapshot, Some(&first));
        assert!(first.same_publication(&second));
        snapshot.tasks[0].status = "completed".into();
        let third = TaskTabs::prepare_typed(&snapshot, Some(&second));
        assert!(!second.same_publication(&third));
        assert_eq!(
            third.changed_tab("chat:t1", Some(&second)),
            Some(&TaskTab {
                title: "A".into(),
                working: false,
            })
        );
    }

    #[test]
    fn updates_only_matching_chat_tabs_in_each_workspace_even_after_skipped_publications() {
        let a = TaskTabs::prepare(&json!({"tasks":[
            {"id":"a", "title":"A", "status":"running"}, {"id":"b", "title":"B"}, {"id":"gone", "title":"Gone"}
        ]}), None);
        let b = TaskTabs::prepare(&json!({"tasks":[
            {"id":"a", "title":"Renamed", "status":"running"}, {"id":"b", "title":"B"}
        ]}), Some(&a));
        let c = TaskTabs::prepare(&json!({"tasks":[
            {"id":"a", "title":"Renamed", "status":"completed"}, {"id":"b", "title":"B"}
        ]}), Some(&b));
        assert!(!b.same_publication(&c));
        assert_eq!(c.changed_tab("chat:a", Some(&a)), Some(&TaskTab {
            title: "Renamed".into(), working: false,
        }));
        assert_eq!(c.changed_tab("chat:b", Some(&a)), None);
        assert_eq!(c.changed_tab("chat:gone", Some(&a)), None); // removal is handled separately
        assert_eq!(c.changed_tab("terminal:a", None), None);
        assert!(c.changed_tab("chat:b", None).is_some()); // new dock
    }

    #[test]
    #[ignore = "manual timing comparison; run with an optimized test binary"]
    fn publication_tab_cpu_benchmark() {
        use std::{hint::black_box, time::Instant};
        for count in [100, 1_000] {
            let tasks: Vec<_> = (0..count).map(|id| json!({
                "id": format!("task-{id}"), "title": format!("Chat number {id}"),
                "status": if id == 0 { "running" } else { "idle" },
                "agentId":"codex", "hostId":"local", "cwd":"/tmp/workspace", "queue":[],
                "createdAt":1, "updatedAt":2,
            })).collect();
            let mut older = json!({"tasks":tasks});
            let mut newer = older.clone();
            older["tasks"][0]["updatedAt"] = json!(1);
            newer["tasks"][0]["updatedAt"] = json!(3);
            let tabs = TaskTabs::prepare(&older, None);
            let mut baseline = Vec::new();
            let mut worker = Vec::new();
            let mut foreground = Vec::new();
            for i in 0..520 {
                let start = Instant::now();
                // Release path: compare titles during commit, then scan and
                // clone the task rows again on the next workspace render.
                // Count CPU bookkeeping only, not GPUI entity updates.
                let previous: HashMap<_, _> = older["tasks"].as_array().unwrap().iter()
                    .filter_map(|row| Some((row["id"].as_str()?, row["title"].as_str()?))).collect();
                for row in newer["tasks"].as_array().unwrap() {
                    let id = row["id"].as_str().unwrap_or_default();
                    black_box((format!("chat:{id}"), row["status"] == "running"));
                    let title = row["title"].as_str().unwrap_or_default();
                    if previous.get(id).copied() != Some(title) {
                        black_box((format!("chat:{id}"), title.to_owned()));
                    }
                }
                for row in newer["tasks"].as_array().unwrap().clone() {
                    let id = row["id"].as_str().unwrap_or_default();
                    black_box((format!("chat:{id}"), row["status"] == "running"));
                    black_box((format!("chat:{id}"), row["title"].as_str().unwrap_or_default().to_owned()));
                }
                let old_time = start.elapsed().as_nanos();
                let start = Instant::now();
                let new_tabs = TaskTabs::prepare(black_box(&newer), Some(black_box(&tabs)));
                let worker_time = start.elapsed().as_nanos();
                let start = Instant::now();
                black_box(black_box(&tabs).same_publication(black_box(&new_tabs)));
                black_box(black_box(&tabs).same_publication(black_box(&new_tabs)));
                let foreground_time = start.elapsed().as_nanos();
                if i >= 20 {
                    baseline.push(old_time); worker.push(worker_time); foreground.push(foreground_time);
                }
            }
            let p95 = |mut samples: Vec<u128>| { samples.sort_unstable(); samples[474] as f64 / 1000. };
            println!("tasks={count} samples=500 baseline_us={:.2} worker_us={:.2} foreground_us={:.3}",
                p95(baseline), p95(worker), p95(foreground));
        }
    }

}
