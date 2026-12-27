//! Where each recently viewed task's `codexObservation` rows are, so the Events
//! pane's once-a-second poll only examines rows appended since the last one.
//! Without this, every poll parsed every event of the task, twice, while
//! holding the SQLite connection. Nothing here is persisted.
use rusqlite::{params, Connection, OptionalExtension};

/// Tasks remembered at once; one entry is eight bytes per observation.
const TASKS: usize = 4;

/// Connection-private triggers: appends need no tracking, but anything that
/// removes, moves or re-kinds an existing event discards what was remembered.
const WATCH: &str = "
CREATE TEMP TABLE IF NOT EXISTS captured_generation(n INTEGER NOT NULL);
INSERT INTO temp.captured_generation SELECT 0 WHERE NOT EXISTS (SELECT 1 FROM temp.captured_generation);
CREATE TEMP TRIGGER IF NOT EXISTS captured_delete AFTER DELETE ON main.entities
WHEN old.collection='events'
BEGIN UPDATE captured_generation SET n=n+1; END;
CREATE TEMP TRIGGER IF NOT EXISTS captured_update AFTER UPDATE ON main.entities
WHEN old.collection='events' OR new.collection='events'
BEGIN UPDATE captured_generation SET n=n+1
  WHERE old.position IS NOT new.position OR old.task_id IS NOT new.task_id
     OR old.collection IS NOT new.collection
     OR (instr(old.payload,'\"kind\":\"codexObservation\"')=0) IS NOT (instr(new.payload,'\"kind\":\"codexObservation\"')=0);
END;";

#[derive(Default)]
pub(crate) struct CapturedIndex {
    watching: bool,
    /// Most recently used last.
    tasks: Vec<Task>,
}

struct Task {
    id: String,
    /// Other connections' commits, and our own destructive edits.
    stamp: (i64, i64),
    /// Highest event position of this task already examined.
    through: i64,
    positions: Vec<i64>,
}

impl CapturedIndex {
    #[cfg(test)]
    pub(crate) fn stamp(&self, task_id: &str) -> Option<(i64, i64)> {
        self.tasks.iter().find(|task| task.id == task_id).map(|task| task.stamp)
    }

    /// Ascending positions of the task's observations, as of this connection.
    pub(crate) fn positions(
        &mut self,
        connection: &Connection,
        task_id: &str,
    ) -> Result<&[i64], String> {
        let error = |e: rusqlite::Error| e.to_string();
        if !self.watching {
            connection.execute_batch(WATCH).map_err(error)?;
            self.watching = true;
        }
        let stamp: (i64, i64) = connection
            .prepare("SELECT data_version, (SELECT n FROM temp.captured_generation) FROM pragma_data_version")
            .map_err(error)?
            .query_row([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(error)?;
        let mut task = match self.tasks.iter().position(|task| task.id == task_id) {
            Some(at) => self.tasks.remove(at),
            None => Task {
                id: task_id.into(),
                stamp,
                through: -1,
                positions: Vec::new(),
            },
        };
        if task.stamp != stamp {
            task = Task {
                id: task.id,
                stamp,
                through: -1,
                positions: Vec::new(),
            };
        }
        let last: Option<i64> = connection
            .prepare("SELECT position FROM entities INDEXED BY entities_collection_task_position WHERE collection='events' AND task_id=?1 ORDER BY position DESC LIMIT 1")
            .map_err(error)?
            .query_row([task_id], |row| row.get(0))
            .optional()
            .map_err(error)?;
        if let Some(last) = last.filter(|last| *last > task.through) {
            let mut statement = connection
                .prepare("SELECT position FROM entities INDEXED BY entities_collection_task_position WHERE collection='events' AND task_id=?1 AND position>?2 AND json_extract(payload,'$.kind')='codexObservation' ORDER BY position")
                .map_err(error)?;
            let found = statement
                .query_map(params![task_id, task.through], |row| row.get(0))
                .map_err(error)?
                .collect::<Result<Vec<i64>, _>>()
                .map_err(error)?;
            task.positions.extend(found);
            task.through = last;
        }
        if self.tasks.len() >= TASKS {
            self.tasks.remove(0);
        }
        self.tasks.push(task);
        Ok(&self.tasks[self.tasks.len() - 1].positions)
    }
}

#[cfg(test)]
#[path = "captured_index_tests.rs"]
mod tests;
