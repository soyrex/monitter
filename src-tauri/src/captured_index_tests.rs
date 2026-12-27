use super::*;
use crate::{lan_sync, model::RunEvent, store::TestDatabase as Database};
use std::{path::PathBuf, sync::Arc};

/// The page query this index replaced.
fn old_page(
    c: &Connection,
    task: &str,
    before: Option<i64>,
    limit: Option<u32>,
) -> Result<(Vec<RunEvent>, Option<i64>), String> {
    let text = |e: rusqlite::Error| e.to_string();
    let count: i64 = c.query_row("SELECT count(*) FROM entities WHERE collection='events' AND task_id=?1 AND json_extract(payload, '$.kind')='codexObservation'", [task], |r| r.get(0)).map_err(text)?;
    let before = before.unwrap_or(count).clamp(0, count);
    let limit = limit
        .unwrap_or(60)
        .clamp(1, lan_sync::MAX_EVENT_PAGE as u32);
    if before == 0 {
        return Ok((Vec::new(), None));
    }
    let limit = i64::from(limit).min(before);
    let mut statement = c.prepare("SELECT payload FROM entities WHERE collection='events' AND task_id=?1 AND json_extract(payload, '$.kind')='codexObservation' AND position <= (SELECT position FROM entities WHERE collection='events' AND task_id=?1 AND json_extract(payload, '$.kind')='codexObservation' ORDER BY position LIMIT 1 OFFSET ?3) ORDER BY position DESC LIMIT ?2").map_err(text)?;
    let rows = statement
        .query_map(params![task, limit, before - 1], |r| r.get::<_, String>(0))
        .map_err(text)?;
    let (mut events, mut used) = (Vec::new(), 0);
    for row in rows {
        if used >= lan_sync::MAX_EVENT_PAGE_DETAIL_BYTES {
            break;
        }
        let event: RunEvent =
            serde_json::from_str(&row.map_err(text)?).map_err(|e| e.to_string())?;
        if event.detail.len() > lan_sync::MAX_EVENT_PAGE_DETAIL_BYTES - used {
            break;
        }
        used += event.detail.len();
        events.push(event);
    }
    let next = before - events.len() as i64;
    Ok((events, (next > 0).then_some(next)))
}

struct Fixture {
    directory: PathBuf,
    database: Database,
    raw: Connection,
}

impl Fixture {
    fn new() -> Self {
        let directory =
            std::env::temp_dir().join(format!("monitter-captured-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("state.sqlite3");
        let database = Database::create(&path).unwrap();
        let raw = Connection::open(&path).unwrap();
        Self {
            directory,
            database,
            raw,
        }
    }
    fn insert(&self, position: i64, task: &str, kind: &str, detail: &str) {
        let event = RunEvent {
            id: format!("e{position}"),
            task_id: task.into(),
            kind: kind.into(),
            title: "t".into(),
            detail: Arc::from(detail),
            created_at: 1,
        };
        self.raw.execute("INSERT INTO entities(collection,id,position,task_id,created_at,payload) VALUES('events',?1,?2,?3,1,?4)",
            params![event.id, position, task, serde_json::to_string(&event).unwrap()]).unwrap();
    }
    /// Every cursor and several limits, for tasks with many, few and no matches.
    fn compare(&self, step: &str) {
        for task in ["a", "b", "none", "missing"] {
            for limit in [None, Some(1), Some(7), Some(1000)] {
                for before in [
                    None,
                    Some(-1),
                    Some(0),
                    Some(1),
                    Some(2),
                    Some(59),
                    Some(60),
                    Some(61),
                    Some(10_000),
                ] {
                    let old = old_page(&self.raw, task, before, limit);
                    let new = self
                        .database
                        .captured_event_page(task, before, limit)
                        .map(|p| (p.events, p.next_before));
                    assert_eq!(
                        old.is_err(),
                        new.is_err(),
                        "{step} {task} {before:?} {limit:?}"
                    );
                    if let (Ok(old), Ok(new)) = (old, new) {
                        assert_eq!(old, new, "{step} {task} {before:?} {limit:?}");
                    }
                }
            }
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

#[test]
fn pages_match_the_full_scan_through_appends_edits_and_deletes() {
    let fixture = Fixture::new();
    fixture.compare("empty");
    for position in 0..200 {
        let kind = if position % 3 == 0 {
            "codexObservation"
        } else {
            "tool"
        };
        let detail = match position {
            30 => "not json {".into(),
            60 => "x".repeat(lan_sync::MAX_EVENT_PAGE_DETAIL_BYTES + 1),
            90 => "y".repeat(lan_sync::MAX_EVENT_PAGE_DETAIL_BYTES - 1),
            _ => "{\"kind\":\"codexObservation\"}".into(),
        };
        fixture.insert(
            position,
            if position % 5 == 0 { "b" } else { "a" },
            kind,
            &detail,
        );
    }
    fixture.insert(200, "none", "tool", "{}");
    fixture.compare("initial");
    fixture.insert(201, "a", "codexObservation", "{}");
    fixture.insert(202, "none", "tool", "{}");
    fixture.compare("append");
    fixture.raw.execute("UPDATE entities SET payload=json_set(payload,'$.kind','codexObservation') WHERE id='e1'", []).unwrap();
    fixture.compare("another connection re-kinds");
    fixture
        .raw
        .execute("DELETE FROM entities WHERE id='e3'", [])
        .unwrap();
    fixture.compare("another connection deletes");
    fixture
        .raw
        .execute("UPDATE entities SET payload='{' WHERE id='e6'", [])
        .unwrap();
    fixture.compare("malformed payload");
}

/// The application writes through the same connection that reads, where
/// `data_version` stays put and only the triggers notice.
#[test]
fn own_connection_edits_discard_remembered_positions() {
    let connection = Connection::open_in_memory().unwrap();
    connection.execute_batch("CREATE TABLE entities(collection TEXT, id TEXT, position INTEGER, task_id TEXT, payload TEXT);
        CREATE INDEX entities_collection_task_position ON entities(collection, task_id, position);").unwrap();
    for position in 0..20 {
        let kind = if position % 2 == 0 {
            "codexObservation"
        } else {
            "tool"
        };
        connection
            .execute(
                "INSERT INTO entities VALUES('events',?1,?1,'a',?2)",
                params![position, format!("{{\"kind\":\"{kind}\"}}")],
            )
            .unwrap();
    }
    let mut index = CapturedIndex::default();
    let mut check = |step: &str| {
        let expected: Vec<i64> = connection.prepare("SELECT position FROM entities WHERE collection='events' AND task_id='a' AND json_extract(payload,'$.kind')='codexObservation' ORDER BY position").unwrap()
            .query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        assert_eq!(
            index.positions(&connection, "a").unwrap(),
            expected,
            "{step}"
        );
        index.tasks[0].stamp
    };
    let first = check("initial");
    connection
        .execute(
            "INSERT INTO entities VALUES('events','n',20,'a','{\"kind\":\"codexObservation\"}')",
            [],
        )
        .unwrap();
    connection
        .execute(
            "UPDATE entities SET payload='{\"kind\":\"tool\",\"detail\":\"done\"}' WHERE id='3'",
            [],
        )
        .unwrap();
    assert_eq!(
        check("append and in-place update"),
        first,
        "ordinary streaming writes keep the index"
    );
    for (step, sql) in [
        (
            "re-kind to",
            "UPDATE entities SET payload='{\"kind\":\"codexObservation\"}' WHERE id='3'",
        ),
        (
            "re-kind from",
            "UPDATE entities SET payload='{\"kind\":\"tool\"}' WHERE id='4'",
        ),
        ("renumber", "UPDATE entities SET position=position+100"),
        ("move task", "UPDATE entities SET task_id='b' WHERE id='6'"),
        ("delete", "DELETE FROM entities WHERE id='8'"),
        ("delete all", "DELETE FROM entities"),
    ] {
        connection.execute(sql, []).unwrap();
        check(step);
    }
    connection.execute_batch("BEGIN; INSERT INTO entities VALUES('events','r',1,'a','{\"kind\":\"codexObservation\"}'); ROLLBACK;").unwrap();
    check("rollback");
}

#[test]
fn remembers_a_bounded_number_of_tasks() {
    let connection = Connection::open_in_memory().unwrap();
    connection.execute_batch("CREATE TABLE entities(collection TEXT, id TEXT, position INTEGER, task_id TEXT, payload TEXT);
        CREATE INDEX entities_collection_task_position ON entities(collection, task_id, position);").unwrap();
    let mut index = CapturedIndex::default();
    for task in 0..10 {
        index.positions(&connection, &task.to_string()).unwrap();
    }
    assert_eq!(index.tasks.len(), TASKS);
}

/// The point of the index: what a streaming turn commits must not discard it,
/// including once resident history starts evicting the task's old events.
#[test]
fn service_commits_during_a_turn_keep_the_index() {
    let profile = std::env::temp_dir().join(format!("monitter-captured-service-{}", uuid::Uuid::new_v4()));
    let service = crate::Service::open(None, profile.clone()).unwrap();
    let agent_id = service.snapshot().unwrap().agents[0].id.clone();
    let task = service.create_task(crate::CreateTaskInput { agent_id, title: "Captured".into(), native_session_id: None,
        parent_task_id: None, channel_id: None, project_id: None, cwd: None, model_settings: None, sandbox: None }).unwrap().id;
    let event = |id: String, kind: &str| Arc::new(RunEvent { id, task_id: task.clone(), kind: kind.into(), title: "t".into(), detail: Arc::from("{}"), created_at: 1 });
    let append = |from: usize, count: usize| {
        service.mutate(None, |s| {
            for i in from..from + count {
                s.events.push(event(format!("tool-{i}"), "tool"));
                s.events.push(event(format!("seen-{i}"), "codexObservation"));
            }
            Ok(())
        }).unwrap();
    };
    append(0, 1);
    assert_eq!(service.store.task_captured_events(&task, None, None).unwrap().events[0].id, "seen-0");
    let stamp = service.store.captured_stamp(&task);
    assert!(stamp.is_some());
    for turn in 0..5 {
        append(1 + turn * 200, 200);
        service.mutate(None, |s| {
            let mut updated = (*event("tool-0".into(), "tool")).clone();
            updated.detail = Arc::from(format!("{{\"turn\":{turn}}}"));
            if let Some(mut row) = s.events.get_by_id_mut("tool-0").map_err(|e| e.to_string())? {
                *row = Arc::new(updated);
            }
            Ok(())
        }).unwrap();
        let page = service.store.task_captured_events(&task, None, Some(1)).unwrap();
        assert_eq!(page.events[0].id, format!("seen-{}", (turn + 1) * 200));
        assert_eq!(page.next_before, Some((turn as i64 + 1) * 200));
        assert_eq!(service.store.captured_stamp(&task), stamp, "turn {turn}");
    }
    drop(service);
    let _ = std::fs::remove_dir_all(profile);
}
