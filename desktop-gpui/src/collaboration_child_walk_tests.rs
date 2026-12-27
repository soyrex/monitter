use super::{Child, ChildIndex, child_counts, field, records, rows_ref};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// The unindexed walk that rescanned every row for every visited parent, kept
/// as the reference for the indexed one. Each entry is (source row, parent).
fn scan_walk<'a>(snapshot: &'a Value, parent: &str) -> Vec<(&'a Value, String)> {
    let collaborations = rows_ref(snapshot, "collaborations");
    let collab_by_id: HashMap<String, &Value> = collaborations
        .iter()
        .filter(|item| field(item, "kind") == "delegation")
        .map(|item| (field(item, "id"), item))
        .collect();
    let mut result = Vec::new();
    let mut visited_parents = HashSet::from([parent.to_owned()]);
    let mut represented = HashSet::new();
    let mut visited_sessions = HashSet::new();
    let mut pending = vec![parent.to_owned()];
    while let Some(parent_id) = pending.pop() {
        for session in rows_ref(snapshot, "subagentSessions")
            .iter()
            .filter(|session| field(session, "parentTaskId") == parent_id)
        {
            let own_thread = rows_ref(snapshot, "tasks")
                .iter()
                .rev()
                .find(|task| {
                    task["id"] == parent_id.as_str() && task["nativeSessionId"].is_string()
                })
                .map(|task| field(task, "nativeSessionId"));
            if session["source"] == "codex"
                && !field(session, "agentThreadId").is_empty()
                && own_thread == Some(field(session, "agentThreadId"))
            {
                continue;
            }
            if !visited_sessions.insert(field(session, "id")) {
                continue;
            }
            let collaboration_id = field(session, "collaborationId");
            if !collaboration_id.is_empty() {
                represented.insert(collaboration_id.clone());
            }
            if let Some(child) = collab_by_id
                .get(&collaboration_id)
                .map(|c| field(c, "toTaskId"))
            {
                if !child.is_empty() && visited_parents.insert(child.clone()) {
                    pending.push(child);
                }
            }
            result.push((session, parent_id.clone()));
        }
        for collaboration in collaborations {
            if field(collaboration, "kind") != "delegation"
                || field(collaboration, "fromTaskId") != parent_id
                || represented.contains(&field(collaboration, "id"))
            {
                continue;
            }
            let child = field(collaboration, "toTaskId");
            if !child.is_empty() && visited_parents.insert(child.clone()) {
                pending.push(child);
            }
            represented.insert(field(collaboration, "id"));
            result.push((collaboration, parent_id.clone()));
        }
    }
    result
}

/// Small snapshots dense in edge cases: duplicate and missing ids, cycles,
/// nesting, the parent's own Codex thread, and non-delegation rows.
fn random_snapshot(state: &mut u64) -> Value {
    let mut r = |n: u64| {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state % n
    };
    let task = |i: u64| {
        if i == 0 {
            String::new()
        } else {
            format!("t{i}")
        }
    };
    let tasks: Vec<_> = (0..8)
        .map(|_| {
            let id = task(r(7));
            if r(4) == 0 {
                json!({"id": id})
            } else {
                json!({"id": id, "nativeSessionId": format!("th{}", r(4))})
            }
        })
        .collect();
    let sessions: Vec<_> = (0..r(12))
        .map(|_| {
            let mut row = json!({"parentTaskId": task(r(7)), "source": if r(2) == 0 { "codex" } else { "acp" }});
            if r(8) != 0 { row["id"] = json!(format!("s{}", r(10))); }
            if r(3) != 0 { row["agentThreadId"] = json!(format!("th{}", r(4))); }
            if r(2) != 0 { row["collaborationId"] = json!(format!("c{}", r(9))); }
            row
        })
        .collect();
    let collaborations: Vec<_> = (0..r(12))
        .map(|_| {
            let mut row = json!({"kind": if r(4) == 0 { "message" } else { "delegation" },
                "fromTaskId": task(r(7)), "toTaskId": task(r(7))});
            if r(8) != 0 {
                row["id"] = json!(format!("c{}", r(9)));
            }
            row
        })
        .collect();
    json!({"tasks": tasks, "subagentSessions": sessions, "collaborations": collaborations})
}

#[test]
fn indexed_walk_matches_the_scanning_walk() {
    let mut state = 0x9e37_79b9_7f4a_7c15;
    for _ in 0..3_000 {
        let snapshot = random_snapshot(&mut state);
        let index = ChildIndex::new(&snapshot);
        let counts = child_counts(&snapshot);
        for i in 0..7 {
            let parent = if i == 0 {
                String::new()
            } else {
                format!("t{i}")
            };
            let expected = scan_walk(&snapshot, &parent);
            let mut actual = Vec::new();
            index.walk(&parent, |child| match child {
                Child::Session(row, _) => actual.push((row, field(row, "parentTaskId"))),
                Child::Delegation(row, from) => actual.push((row, from.to_owned())),
            });
            assert_eq!(actual.len(), expected.len(), "{parent}: {snapshot}");
            for (a, e) in actual.iter().zip(&expected) {
                assert!(std::ptr::eq(a.0, e.0) && a.1 == e.1, "{parent}: {snapshot}");
            }
            let is_parent = !parent.is_empty()
                && (rows_ref(&snapshot, "subagentSessions")
                    .iter()
                    .any(|s| field(s, "parentTaskId") == parent)
                    || rows_ref(&snapshot, "collaborations").iter().any(|c| {
                        field(c, "kind") == "delegation" && field(c, "fromTaskId") == parent
                    }));
            assert_eq!(
                counts.get(&parent).copied(),
                is_parent.then_some(expected.len()),
                "{parent}: {snapshot}"
            );
            assert_eq!(records(&snapshot, &parent).len(), expected.len());
        }
    }
}

#[test]
fn child_counts_include_nested_work_and_skip_duplicates() {
    let snapshot = json!({
        "tasks": [{"id": "root", "nativeSessionId": "own"}],
        "subagentSessions": [
            {"id": "self", "parentTaskId": "root", "source": "codex", "agentThreadId": "own"},
            {"id": "a", "parentTaskId": "root", "collaborationId": "linked"},
            {"id": "a", "parentTaskId": "root"},
            {"id": "nested", "parentTaskId": "child"}
        ],
        "collaborations": [
            {"id": "linked", "kind": "delegation", "fromTaskId": "root", "toTaskId": "child"},
            {"id": "routed", "kind": "delegation", "fromTaskId": "child", "toTaskId": "root"},
            {"id": "note", "kind": "message", "fromTaskId": "root", "toTaskId": "other"}
        ]
    });
    assert_eq!(
        child_counts(&snapshot),
        HashMap::from([("root".to_owned(), 3), ("child".to_owned(), 3)])
    );
}
