//! Transactional SQLite persistence primitives.
//!
//! Store owns migration, legacy import, recovery, and publication policy. This
//! module only stores a fully materialized state as individually queryable rows.

use crate::history::{History, HistoryChange, HistoryDelta, HistoryRecord};
use crate::{attachments::StoredAttachment, model::*};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, params};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

const APPLICATION_ID: i64 = 0x4d4f4e54; // "MONT"
const SCHEMA_VERSION: i64 = 3;
const LEGACY_SCHEMA_VERSION: i64 = 1;

pub(crate) type StateRef<'a> = (
    &'a Snapshot,
    &'a HashMap<String, Host>,
    &'a HashMap<String, StoredAttachment>,
);

pub(crate) struct Database {
    connection: Mutex<Connection>,
    path: PathBuf,
    captured: Mutex<crate::captured_index::CapturedIndex>,
}

impl Database {
    /// Creates a fresh migration target. It refuses to touch an existing file.
    pub(crate) fn create(path: &Path) -> Result<Self, String> {
        match fs::symlink_metadata(path) {
            Ok(_) => {
                return Err(format!(
                    "Refusing to replace existing SQLite store {}.",
                    path.display()
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(format!(
                    "Cannot inspect SQLite store {}: {error}",
                    path.display()
                ));
            }
        }
        validate_sidecars(path)?;
        let parent = path
            .parent()
            .ok_or_else(|| "SQLite store path has no parent directory.".to_string())?;
        if !parent.is_dir() {
            return Err(format!(
                "SQLite parent directory does not exist: {}.",
                parent.display()
            ));
        }
        private_dir(parent)?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        options
            .open(path)
            .map_err(|e| format!("Cannot create SQLite store {}: {e}", path.display()))?;
        if let Err(error) = private_file(path) {
            let _ = fs::remove_file(path);
            return Err(error);
        }
        let sqlite_path = match canonical_sqlite_path(path) {
            Ok(path) => path,
            Err(error) => {
                let _ = fs::remove_file(path);
                return Err(error);
            }
        };
        if let Err(error) = validate_sidecars(&sqlite_path) {
            let _ = fs::remove_file(path);
            return Err(error);
        }

        let result = (|| {
            let connection = Connection::open_with_flags(&sqlite_path, read_write_nofollow_flags())
                .map_err(|e| format!("Cannot open new SQLite store: {e}"))?;
            configure_connection(&connection)?;
            initialize_schema(&connection)?;
            private_sidecars(&sqlite_path)?;
            Ok(Self {
                connection: Mutex::new(connection),
                path: sqlite_path.clone(),
                captured: Default::default(),
            })
        })();
        if result.is_err() {
            let _ = fs::remove_file(path);
        }
        result
    }

    /// Opens only a complete, known schema. No DDL or header writes occur
    /// until the existing database has passed validation.
    pub(crate) fn open(path: &Path) -> Result<Self, String> {
        let metadata = fs::symlink_metadata(path)
            .map_err(|e| format!("Cannot inspect SQLite store {}: {e}", path.display()))?;
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            return Err(format!(
                "SQLite store is not a regular file: {}.",
                path.display()
            ));
        }
        validate_sidecars(path)?;
        let sqlite_path = canonical_sqlite_path(path)?;
        validate_sidecars(&sqlite_path)?;
        let connection = Connection::open_with_flags(&sqlite_path, read_write_nofollow_flags())
            .map_err(|e| format!("Cannot open Monitter SQLite store: {e}"))?;
        connection
            .busy_timeout(Duration::from_secs(5))
            .map_err(|e| e.to_string())?;
        migrate_schema(&connection)?;
        validate_schema(&connection)?;
        configure_connection(&connection)?;
        private_file(&sqlite_path)?;
        private_sidecars(&sqlite_path)?;
        Ok(Self {
            connection: Mutex::new(connection),
            path: sqlite_path,
            captured: Default::default(),
        })
    }

    pub(crate) fn replace_all(
        &self,
        state: StateRef<'_>,
        usage: &[RunUsageSample],
        captured_since: Option<i64>,
    ) -> Result<(), String> {
        let mut connection = self.lock()?;
        let transaction = connection.transaction().map_err(|e| e.to_string())?;
        transaction
            .execute("DELETE FROM entities", [])
            .map_err(|e| e.to_string())?;
        transaction
            .execute("DELETE FROM usage_samples", [])
            .map_err(|e| e.to_string())?;
        write_state(&transaction, state)?;
        write_all_usage(&transaction, usage)?;
        set_capture_since(&transaction, captured_since)?;
        transaction
            .commit()
            .map_err(|e| format!("Cannot commit SQLite replacement: {e}"))?;
        private_sidecars(&self.path)
    }

    /// Commits the delta between two complete state views. It never writes an
    /// unchanged, retained row, and rolls back the entire delta on any error.
    pub(crate) fn apply_update(
        &self,
        before: StateRef<'_>,
        after: StateRef<'_>,
        usage_before: &[RunUsageSample],
        usage_after: &[RunUsageSample],
        captured_since: Option<i64>,
    ) -> Result<(), String> {
        let mut connection = self.lock()?;
        let transaction = connection.transaction().map_err(|e| e.to_string())?;
        diff_state(&transaction, before, after)?;
        diff_usage(&transaction, usage_before, usage_after)?;
        set_capture_since_if_changed(&transaction, captured_since)?;
        transaction
            .commit()
            .map_err(|e| format!("Cannot commit SQLite update: {e}"))?;
        private_sidecars(&self.path)
    }

    pub(crate) fn apply_update_history_usage(
        &self,
        before: StateRef<'_>,
        after: StateRef<'_>,
        usage_before: &History<RunUsageSample>,
        usage_after: &History<RunUsageSample>,
        captured_since: Option<i64>,
        work_records: &[crate::work_log::PendingRecord],
        removed_usage: &[RunUsageSample],
        voice: Option<&crate::VoiceAdmissionRecord>,
        archived_update: Option<&RunEvent>,
    ) -> Result<(), String> {
        let mut connection = self.lock()?;
        let transaction = connection
            .transaction()
            .map_err(|error| error.to_string())?;
        diff_state(&transaction, before, after)?;
        if let Some(event) = archived_update {
            let rows = transaction.execute(
                "UPDATE entities SET payload=?1 WHERE collection='events' AND id=?2 AND task_id=?3 AND created_at=?4",
                params![serde_json::to_string(event).map_err(|e|e.to_string())?,event.id,event.task_id,event.created_at])
                .map_err(|e| e.to_string())?;
            if rows != 1 { return Err("Missing archived tool event.".into()); }
        }
        if let Some(voice) = voice {
            transaction.execute("INSERT INTO entities(collection,id,position,task_id,created_at,payload) VALUES('voiceAdmissions',?1,0,?2,NULL,?3)", params![voice.id, voice.task_id, voice.payload]).map_err(|e| e.to_string())?;
        }
        if before.0.tasks.len() > after.0.tasks.len() {
            let remaining: HashSet<&str> = after.0.tasks.iter().map(|task| task.id.as_str()).collect();
            for task in &before.0.tasks {
                if !remaining.contains(task.id.as_str()) {
                    transaction.execute("DELETE FROM entities WHERE collection='voiceAdmissions' AND task_id=?1", [&task.id]).map_err(|e| e.to_string())?;
                }
            }
        }

        for sample in removed_usage { crate::work_log::outbox::usage(&transaction,sample)?; }
        diff_usage_history(&transaction, usage_before, usage_after)?;
        // While paused, lifecycle emits only a real task ending at the last
        // observed boundary. Deliver that semantic closure without enabling
        // general collection or usage capture outside this transaction.
        let saved_settings=crate::work_log::outbox::settings(&transaction)?;
        let forced_closure=!saved_settings.enabled && !work_records.is_empty();
        if forced_closure {
            let mut temporary=saved_settings.clone();temporary.enabled=true;
            crate::work_log::outbox::set_meta(&transaction,"settings",&serde_json::to_string(&temporary).map_err(|e|e.to_string())?)?;
        }
        crate::work_log::outbox::append(&transaction,work_records,false)?;
        if forced_closure {crate::work_log::outbox::set_meta(&transaction,"settings",&serde_json::to_string(&saved_settings).map_err(|e|e.to_string())?)?;}
        set_capture_since_if_changed(&transaction, captured_since)?;
        transaction
            .commit()
            .map_err(|error| format!("Cannot commit SQLite update: {error}"))?;
        private_sidecars(&self.path)
    }

    pub(crate) fn work_log_active_context(&self,run:&str)->Result<Option<crate::work_log::ContextRef>,String>{
        let c=self.lock()?;let raw:Option<String>=c.query_row("SELECT payload FROM work_log_context_active WHERE run_id=?1",[run],|r|r.get(0)).optional().map_err(|e|e.to_string())?;
        raw.map(|r|serde_json::from_str(&r).map_err(|_|"Work log context invalid.".into())).transpose()
    }
    pub(crate) fn work_log_segment_through(&self,reference:&crate::work_log::ContextRef)->Result<Option<String>,String>{
        let c=self.lock()?;let start=reference.segment_start_id.as_ref().map(|id|c.query_row("SELECT position FROM entities WHERE collection='messages' AND task_id=?1 AND id=?2",params![reference.task_id,id],|r|r.get::<_,i64>(0)).optional()).transpose().map_err(|e|e.to_string())?.flatten().unwrap_or(-1);
        c.query_row("SELECT id FROM entities WHERE collection='messages' AND task_id=?1 AND json_extract(payload,'$.role') IN ('user','assistant') AND position>=?2 AND position<coalesce((SELECT min(position) FROM entities WHERE collection='messages' AND task_id=?1 AND position>?2 AND json_extract(payload,'$.role')='system' AND json_extract(payload,'$.text')='Context Cleared'),9223372036854775807) ORDER BY position DESC LIMIT 1",params![reference.task_id,start],|r|r.get(0)).optional().map_err(|e|e.to_string())
    }
    pub(crate) fn work_log_context_anchors(&self,task:&str)->Result<(Option<String>,Option<String>),String>{
        let c=self.lock()?;
        let marker:Option<String>=c.query_row("SELECT id FROM entities WHERE collection='messages' AND task_id=?1 AND json_extract(payload,'$.role')='system' AND json_extract(payload,'$.text')='Context Cleared' ORDER BY position DESC LIMIT 1",[task],|r|r.get(0)).optional().map_err(|e|e.to_string())?;
        let first:Option<String>=c.query_row("SELECT id FROM entities WHERE collection='messages' AND task_id=?1 AND json_extract(payload,'$.role') IN ('user','assistant') ORDER BY position LIMIT 1",[task],|r|r.get(0)).optional().map_err(|e|e.to_string())?;
        let last:Option<String>=c.query_row("SELECT id FROM entities WHERE collection='messages' AND task_id=?1 AND json_extract(payload,'$.role') IN ('user','assistant') AND position>coalesce((SELECT max(position) FROM entities WHERE collection='messages' AND task_id=?1 AND json_extract(payload,'$.role')='system' AND json_extract(payload,'$.text')='Context Cleared'),-1) ORDER BY position DESC LIMIT 1",[task],|r|r.get(0)).optional().map_err(|e|e.to_string())?;
        Ok((marker.or(first),last))
    }
    /// The unindexed original, kept as the oracle for `Service::work_log_lineage_in`.
    #[cfg(test)]
    pub(crate) fn work_log_lineage(&self,task:&str)->Result<(Option<String>,Option<String>,Option<String>,Option<String>),String>{
        let c=self.lock()?;
        let raw:Option<String>=c.query_row("SELECT json_extract(payload,'$.detail') FROM entities WHERE collection='events' AND task_id=?1 AND json_extract(payload,'$.kind')='contextLineage' ORDER BY position DESC LIMIT 1",[task],|r|r.get(0)).optional().map_err(|e|e.to_string())?;
        let v:serde_json::Value=raw.and_then(|v|serde_json::from_str(&v).ok()).unwrap_or_default();
        let text=|k|v.get(k).and_then(|v|v.as_str()).map(str::to_owned);
        let root=text("lineageRootTaskId").unwrap_or_else(||task.into());
        Ok((text("kind"),text("sourceTaskId"),text("sourceThroughMessageId"),Some(root)))
    }
    pub(crate) fn work_log_stats(&self)->Result<(u64,u64,Option<String>),String>{let c=self.lock()?;let(n,b)=c.query_row("SELECT count(*),coalesce(sum(length(CAST(payload AS BLOB))),0) FROM work_log_outbox",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).map_err(|e|e.to_string())?;Ok((n as u64,b as u64,crate::work_log::outbox::meta(&c,"degraded")?.filter(|s|!s.is_empty())))}
    pub(crate) fn work_log_grants_json(&self)->Result<Option<String>,String>{crate::work_log::outbox::meta(&*self.lock()?,"grants")}
    pub(crate) fn work_log_set_grants_json(&self,value:&str)->Result<(),String>{crate::work_log::outbox::set_meta(&*self.lock()?,"grants",value)}
    pub(crate) fn work_log_settings(&self) -> Result<crate::work_log::CollectionSettings,String> {crate::work_log::outbox::settings(&*self.lock()?)}
    pub(crate) fn work_log_identity(&self) -> Result<(String,String),String> {let c=self.lock()?;Ok((crate::work_log::outbox::identity(&c,"installationId")?,crate::work_log::outbox::identity(&c,"profileId")?))}
    pub(crate) fn work_log_active(&self) -> Result<Vec<crate::work_log::WorkRun>,String> {crate::work_log::outbox::active(&*self.lock()?)}
    pub(crate) fn work_log_pending(&self,limit:usize) -> Result<Vec<crate::work_log::CommittedRecord>,String> {crate::work_log::outbox::pending(&*self.lock()?,limit)}
    pub(crate) fn work_log_acknowledge(&self,through:i64)->Result<(),String>{crate::work_log::outbox::acknowledge(&*self.lock()?,through)}
    pub(crate) fn work_log_append(&self,records:&[crate::work_log::PendingRecord])->Result<(),String>{
        let mut c=self.lock()?;let tx=c.transaction().map_err(|e|e.to_string())?;
        crate::work_log::outbox::append(&tx,records,false)?;
        tx.commit().map_err(|e|e.to_string())
    }
    pub(crate) fn work_log_configure(&self,settings:&crate::work_log::CollectionSettings)->Result<(),String>{
        self.work_log_configure_with_records(settings,&mut [])
    }
    /// Settings, observed pause endpoints and gap boundaries share one primary
    /// transaction. The caller holds the state-writer fence and publishes its
    /// cloned lifecycle only after this commit succeeds.
    pub(crate) fn work_log_configure_with_records(&self,settings:&crate::work_log::CollectionSettings,records:&mut [crate::work_log::PendingRecord])->Result<(),String>{
        settings.validate()?;
        let mut c=self.lock()?;
        let tx=c.transaction().map_err(|e|e.to_string())?;
        let old=crate::work_log::outbox::settings(&tx)?;
        let switching_off=old.enabled && !settings.enabled;
        let switching_on=!old.enabled && settings.enabled;
        let mut batch=records.to_vec();
        if switching_off {
            for record in &mut batch {
                if let crate::work_log::WorkRecord::Context(context)=&mut record.record {
                    // Only a reference with a known source anchor may capture
                    // an endpoint. A resumed segment awaiting its first new
                    // message must not absorb text written during the pause.
                    if context.availability==crate::work_log::ContextAvailability::Available {
                        let start=match context.segment_start_id.as_ref() {
                            Some(anchor)=>tx.query_row("SELECT position FROM entities WHERE collection='messages' AND task_id=?1 AND id=?2",params![context.task_id,anchor],|r|r.get::<_,i64>(0)).optional().map_err(|e|e.to_string())?.ok_or("Work log context anchor unavailable.")?,
                            None=>-1,
                        };
                        let end:Option<(String,i64)>=tx.query_row("SELECT id,length(CAST(json_extract(payload,'$.text') AS BLOB)) FROM entities WHERE collection='messages' AND task_id=?1 AND json_extract(payload,'$.role') IN ('user','assistant') AND position>=?2 AND position<coalesce((SELECT min(position) FROM entities WHERE collection='messages' AND task_id=?1 AND position>?2 AND json_extract(payload,'$.role')='system' AND json_extract(payload,'$.text')='Context Cleared'),9223372036854775807) ORDER BY position DESC LIMIT 1",params![context.task_id,start],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(|e|e.to_string())?;
                        if let Some((id,bytes))=end {
                            context.through_message_id=Some(id);
                            context.through_message_text_bytes=Some(bytes.max(0).min(u32::MAX as i64) as u32);
                        }
                    }
                }
            }
            let paused_at=batch.iter().find_map(|r|match &r.record {crate::work_log::WorkRecord::Run(run)=>Some(run.observed_at),_=>None}).unwrap_or_else(now);
            let gap=crate::work_log::CollectorGap{gap_id:id(),run_id:None,started_at:paused_at,ended_at:None,reason:"collectionPaused".into(),dropped:0};
            crate::work_log::outbox::set_meta(&tx,"pause_gap",&serde_json::to_string(&gap).map_err(|e|e.to_string())?)?;
            batch.push(crate::work_log::PendingRecord{source_key:format!("pause:{}:open",gap.gap_id),record:crate::work_log::WorkRecord::Gap(gap)});
            crate::work_log::outbox::append(&tx,&batch,false)?;
            for (original,updated) in records.iter_mut().zip(batch.iter()) { *original=updated.clone(); }
            crate::work_log::outbox::set_meta(&tx,"settings",&serde_json::to_string(settings).map_err(|e|e.to_string())?)?;
        } else if switching_on {
            crate::work_log::outbox::set_meta(&tx,"settings",&serde_json::to_string(settings).map_err(|e|e.to_string())?)?;
            if let Some(raw)=crate::work_log::outbox::meta(&tx,"pause_gap")? {
                let mut gap:crate::work_log::CollectorGap=serde_json::from_str(&raw).map_err(|_|"Invalid saved collection pause gap.")?;
                gap.ended_at=Some(batch.iter().find_map(|r|match &r.record {crate::work_log::WorkRecord::Event(event) if event.kind=="resume"=>Some(event.occurred_at),_=>None}).unwrap_or_else(now));
                batch.insert(0,crate::work_log::PendingRecord{source_key:format!("pause:{}:close",gap.gap_id),record:crate::work_log::WorkRecord::Gap(gap)});
                tx.execute("DELETE FROM work_log_meta WHERE key='pause_gap'",[]).map_err(|e|e.to_string())?;
            }
            crate::work_log::outbox::append(&tx,&batch,false)?;
        } else {
            crate::work_log::outbox::set_meta(&tx,"settings",&serde_json::to_string(settings).map_err(|e|e.to_string())?)?;
        }
        tx.commit().map_err(|e|e.to_string())
    }
    pub(crate) fn work_log_append_recovery(&self,records:&[crate::work_log::PendingRecord])->Result<(),String>{
        let mut c=self.lock()?;let tx=c.transaction().map_err(|e|e.to_string())?;
        let old=crate::work_log::outbox::settings(&tx)?;
        if !old.enabled { let mut temporary=old.clone();temporary.enabled=true;crate::work_log::outbox::set_meta(&tx,"settings",&serde_json::to_string(&temporary).map_err(|e|e.to_string())?)?; }
        crate::work_log::outbox::append(&tx,records,false)?;
        if !old.enabled {crate::work_log::outbox::set_meta(&tx,"settings",&serde_json::to_string(&old).map_err(|e|e.to_string())?)?;}
        tx.commit().map_err(|e|e.to_string())
    }
    pub(crate) fn work_log_report(&self,run:&crate::work_log::WorkRun,input:&crate::work_log::ReportInput)->Result<crate::work_log::ReportReceipt,String>{
        let mut c=self.lock()?;let tx=c.transaction().map_err(|e|e.to_string())?;
        let receipt=crate::work_log::outbox::report(&tx,run,input)?;
        tx.commit().map_err(|_|"Cannot commit work log report; reopen to reconcile durable state.".to_string())?;Ok(receipt)
    }

    pub(crate) fn read_resident_snapshot(&self) -> Result<(Snapshot, HashMap<String, Host>, HashMap<String, StoredAttachment>, Vec<RunUsageSample>, Option<i64>), String> {
        let mut state = self.read_snapshot_inner(true)?;
        crate::resident_history::evict(&mut state.0);
        Ok(state)
    }

    pub(crate) fn read_snapshot(&self) -> Result<(Snapshot, HashMap<String, Host>, HashMap<String, StoredAttachment>, Vec<RunUsageSample>, Option<i64>), String> {
        self.read_snapshot_inner(false)
    }

    fn read_snapshot_inner(
        &self,
        resident: bool,
    ) -> Result<
        (
            Snapshot,
            HashMap<String, Host>,
            HashMap<String, StoredAttachment>,
            Vec<RunUsageSample>,
            Option<i64>,
        ),
        String,
    > {
        let connection = self.lock()?;
        let settings = get_meta::<Settings>(&connection, "settings")?
            .ok_or_else(|| "SQLite state is missing settings.".to_string())?;
        let snapshot = Snapshot {
            hosts: read_vec(&connection, "hosts")?,
            agents: read_vec(&connection, "agents")?,
            tasks: read_vec(&connection, "tasks")?,
            messages: read_history(&connection, "messages", resident, |_| false)?,
            mail_batches: read_vec(&connection, "mail_batches")?,
            work_plans: read_vec(&connection, "work_plans")?,
            build_requests: read_vec(&connection, "build_requests")?,
            build_runs: read_vec(&connection, "build_runs")?,
            events: read_history(&connection, "events", resident, |event: &Arc<RunEvent>| crate::resident_history::pageable(event))?,
            channels: read_channels(&connection,resident)?,
            project_board_messages: read_vec(&connection, "project_board_messages")?,
            projects: read_vec(&connection, "projects")?,
            settings,
            collaborations: read_vec(&connection, "collaborations")?,
            subagent_sessions: read_vec(&connection, "subagent_sessions")?,
            subagent_transcripts: read_map(&connection, "subagent_transcripts")?,
            queued_messages: read_vec(&connection, "queued_messages")?,
            approval_requests: read_vec(&connection, "approval_requests")?,
            approval_rules: read_vec(&connection, "approval_rules")?,
            schedules: read_vec(&connection, "schedules")?,
            chat_archive_rules: get_meta(&connection, "chat_archive_rules")?.unwrap_or_default(),
            schedule_runs: read_vec(&connection, "schedule_runs")?,
            pending_throwaway_task_ids: get_meta(&connection, "pending_throwaway_task_ids")?
                .unwrap_or_default(),
        };
        let captured_since = get_meta::<Option<i64>>(&connection, "capture_since")?.flatten();
        Ok((
            snapshot,
            read_map(&connection, "task_hosts")?,
            read_map(&connection, "attachments")?,
            read_usage(&connection)?,
            captured_since,
        ))
    }


    pub(crate) fn message_page(&self, task_id:&str, before_id:Option<&str>, limit:Option<u32>, revision:String) -> Result<crate::ui_sync::TaskMessagesPage,String> {
        let connection=self.lock()?;
        let before=match before_id {
            Some(id)=>{
                let (scope,position):(String,i64)=connection.query_row("SELECT task_id,position FROM entities WHERE collection='messages' AND id=?1",[id],|row|Ok((row.get(0)?,row.get(1)?))).optional().map_err(|e|e.to_string())?.ok_or("This transcript cursor is no longer available. Refresh the conversation.")?;
                if scope!=task_id { return Err("Transcript cursor belongs to another task.".into()); }
                position
            },None=>i64::MAX,
        };
        let limit=limit.unwrap_or(64).clamp(1,crate::ui_sync::MAX_MESSAGE_PAGE as u32) as usize;
        let mut statement=connection.prepare("SELECT payload FROM entities WHERE collection='messages' AND task_id=?1 AND position<?2 ORDER BY position DESC LIMIT ?3").map_err(|e|e.to_string())?;
        let mut messages=statement.query_map(params![task_id,before,(limit+1) as i64],|row|row.get::<_,String>(0)).map_err(|e|e.to_string())?.map(|row|row.map_err(|e|e.to_string()).and_then(|text|serde_json::from_str::<Message>(&text).map_err(|e|e.to_string()))).collect::<Result<Vec<_>,_>>()?;
        let more=messages.len()>limit; messages.truncate(limit); messages.reverse();
        let next_before_id=if more { messages.first().map(|row|row.id.clone()) } else { None };
        Ok(crate::ui_sync::TaskMessagesPage{messages,next_before_id,revision})
    }

    pub(crate) fn channel_page(&self,channel_id:&str,before_id:Option<&str>,limit:Option<u32>,revision:String)->Result<crate::ui_sync::ChannelMessagesPage,String>{
        let connection=self.lock()?; let collection=channel_message_collection(channel_id);
        let before=match before_id {
            Some(id)=>connection.query_row("SELECT position FROM entities WHERE collection=?1 AND id=?2",params![collection,id],|row|row.get::<_,i64>(0)).optional().map_err(|e|e.to_string())?.ok_or("This channel cursor is no longer available. Refresh the channel.")?,
            None=>i64::MAX,
        };
        let limit=limit.unwrap_or(64).clamp(1,crate::ui_sync::MAX_MESSAGE_PAGE as u32) as usize;
        let mut statement=connection.prepare("SELECT payload FROM entities WHERE collection=?1 AND position<?2 ORDER BY position DESC LIMIT ?3").map_err(|e|e.to_string())?;
        let mut messages=statement.query_map(params![collection,before,(limit+1) as i64],|row|row.get::<_,String>(0)).map_err(|e|e.to_string())?.map(|row|row.map_err(|e|e.to_string()).and_then(|text|serde_json::from_str::<ChannelMessage>(&text).map_err(|e|e.to_string()))).collect::<Result<Vec<_>,_>>()?;
        let more=messages.len()>limit; messages.truncate(limit);messages.reverse();
        let next_before_id=if more {messages.first().map(|row|row.id.clone())}else{None};
        Ok(crate::ui_sync::ChannelMessagesPage{channel_id:channel_id.into(),messages,next_before_id,revision})
    }
    pub(crate) fn messages_through(&self, task_id:&str, through_id:&str) -> Result<Vec<Message>,String> {
        let connection=self.lock()?;
        let (scope,position):(String,i64)=connection.query_row("SELECT task_id,position FROM entities WHERE collection='messages' AND id=?1",[through_id],|row|Ok((row.get(0)?,row.get(1)?))).optional().map_err(|e|e.to_string())?.ok_or("Selected message was not found in this chat.")?;
        if scope!=task_id { return Err("Selected message belongs to another chat.".into()); }
        let mut statement=connection.prepare("SELECT payload FROM entities WHERE collection='messages' AND task_id=?1 AND position<=?2 AND json_extract(payload,'$.role') IN ('user','assistant') ORDER BY position LIMIT 2001").map_err(|e|e.to_string())?;
        let mut messages=Vec::new(); let mut bytes=0;
        for row in statement.query_map(params![task_id,position],|row|row.get::<_,String>(0)).map_err(|e|e.to_string())? {
            let message:Message=serde_json::from_str(&row.map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
            bytes+=message.text.len(); messages.push(message);
            if messages.len()>2000 || bytes>8*1024*1024 { return Err("This fork exceeds the 2,000-message or 8 MiB safety limit. Choose an earlier message.".into()); }
        }
        Ok(messages)
    }
    pub(crate) fn task_message(&self, task_id: &str, message_id: &str) -> Result<Message, String> {
        let connection = self.lock()?;
        let payload: String = connection.query_row(
            "SELECT payload FROM entities WHERE collection='messages' AND task_id=?1 AND id=?2",
            params![task_id, message_id], |row| row.get(0),
        ).map_err(|_| "Message was not found in this task.".to_string())?;
        serde_json::from_str(&payload).map_err(|e| e.to_string())
    }

    pub(crate) fn voice_queue_linked(&self, task_id: &str, row_id: &str) -> Result<bool, String> {
        let connection = self.lock()?;
        connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM entities WHERE collection='voiceAdmissions' AND task_id=?1 AND json_extract(payload, '$.rowId')=?2)",
            params![task_id, row_id], |row| row.get(0),
        ).map_err(|e| e.to_string())
    }

    pub(crate) fn voice_admission(&self, id: &str) -> Result<Option<(String, String, Option<(String, String, Option<i64>)>)>, String> {
        let connection = self.lock()?;
        let record: Option<(String, String)> = connection.query_row("SELECT task_id, payload FROM entities WHERE collection='voiceAdmissions' AND id=?1", [id], |row| Ok((row.get(0)?, row.get(1)?))).optional().map_err(|e| e.to_string())?;
        let Some((task_id, payload)) = record else { return Ok(None); };
        let receipt: serde_json::Value = serde_json::from_str(&payload).map_err(|_| "Invalid voice receipt.")?;
        let row_id = receipt["rowId"].as_str().ok_or("Invalid voice receipt.")?;
        let message: Option<String> = connection.query_row("SELECT payload FROM entities WHERE collection='messages' AND task_id=?1 AND id=?2", params![task_id, row_id], |row| row.get(0)).optional().map_err(|e| e.to_string())?;
        let delivery = if let Some(raw) = message {
            let message: Message = serde_json::from_str(&raw).map_err(|_| "Invalid voice message.")?;
            if message.role != "user" || message.sender_agent_id.is_some() { return Err("Invalid voice message identity.".into()); }
            Some(("delivered".into(), message.text, Some(message.created_at)))
        } else {
            let queued: Option<String> = connection.query_row("SELECT payload FROM entities WHERE collection='queued_messages' AND task_id=?1 AND id=?2", params![task_id, row_id], |row| row.get(0)).optional().map_err(|e| e.to_string())?;
            queued.map(|raw| {
                let row: QueuedMessage = serde_json::from_str(&raw).map_err(|_| "Invalid voice queue item.")?;
                let status = match row.status.as_str() {
                    "queued" => "queued",
                    "sending" if row.origin.as_deref() == Some("steering") => "steering",
                    "sending" => "queued",
                    _ => "interrupted",
                };
                Ok::<_, String>((status.into(), row.text, None))
            }).transpose()?
        };
        Ok(Some((task_id, payload, delivery)))
    }
    pub(crate) fn event_by_id(&self, id: &str) -> Result<Option<RunEvent>, String> {
        let connection = self.lock()?;
        let payload: Option<String> = connection.query_row(
            "SELECT payload FROM entities WHERE collection='events' AND id=?1",
            [id], |row| row.get(0)).optional().map_err(|e| e.to_string())?;
        payload.map(|text| serde_json::from_str(&text).map_err(|e| e.to_string())).transpose()
    }
    pub(crate) fn task_event(&self,task_id:&str,event_id:&str)->Result<RunEvent,String> {
        let connection=self.lock()?;
        let payload:String=connection.prepare("SELECT payload FROM entities WHERE collection='events' AND task_id=?1 AND id=?2").map_err(|e|e.to_string())?.query_row(params![task_id,event_id],|row|row.get(0)).optional().map_err(|e|e.to_string())?.ok_or("Task event was not found.")?;
        serde_json::from_str(&payload).map_err(|e|e.to_string())
    }
    pub(crate) fn event_page(&self,task_id:&str,before:Option<i64>,limit:Option<u32>)->Result<crate::lan_sync::TaskEventsPage,String> {
        let connection=self.lock()?;
        let count:i64=connection.prepare("SELECT count(*) FROM entities WHERE collection='events' AND task_id=?1").map_err(|e|e.to_string())?.query_row([task_id],|row|row.get(0)).map_err(|e|e.to_string())?;
        let before=before.unwrap_or(count).clamp(0,count);
        let limit=limit.unwrap_or(60).clamp(1,crate::lan_sync::MAX_EVENT_PAGE as u32);
        if before == 0 { return Ok(crate::lan_sync::TaskEventsPage { events: Vec::new(), next_before: None }); }
        let limit = i64::from(limit).min(before);
        let mut statement = connection.prepare(
            "SELECT payload FROM entities WHERE collection='events' AND task_id=?1 AND position <= (SELECT position FROM entities WHERE collection='events' AND task_id=?1 ORDER BY position LIMIT 1 OFFSET ?3) ORDER BY position DESC LIMIT ?2",
        ).map_err(|e| e.to_string())?;
        let rows = statement.query_map(params![task_id, limit, before-1], |row| row.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        let mut events = Vec::new();
        let mut used = 0;
        // Decode one durable body at a time; a page never retains all of its
        // potentially large source payloads before applying the byte budget.
        for row in rows.take(before as usize) {
            if used >= crate::lan_sync::MAX_EVENT_PAGE_DETAIL_BYTES { break; }
            let mut event: RunEvent = serde_json::from_str(&row.map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            let available = crate::lan_sync::MAX_EVENT_PAGE_DETAIL_BYTES - used;
            if event.detail.len() > available {
                let mut end = available;
                while !event.detail.is_char_boundary(end) { end -= 1; }
                event.detail = Arc::from(&event.detail[..end]);
            }
            used += event.detail.len();
            events.push(event);
        }
        let next = before - events.len() as i64;
        Ok(crate::lan_sync::TaskEventsPage { events, next_before: (next > 0).then_some(next) })
    }
    #[cfg(test)]
    pub(crate) fn captured_stamp(&self, task_id: &str) -> Option<(i64, i64)> {
        self.captured.lock().unwrap().stamp(task_id)
    }
    pub(crate) fn captured_event_page(&self,task_id:&str,before:Option<i64>,limit:Option<u32>)->Result<crate::lan_sync::TaskEventsPage,String> {
        let connection=self.lock()?;
        let mut index=self.captured.lock().map_err(|_| "Captured event index unavailable.".to_string())?;
        let positions=index.positions(&connection,task_id)?;
        let count=positions.len() as i64;
        let before=before.unwrap_or(count).clamp(0,count);
        let limit=limit.unwrap_or(60).clamp(1,crate::lan_sync::MAX_EVENT_PAGE as u32);
        if before == 0 { return Ok(crate::lan_sync::TaskEventsPage { events: Vec::new(), next_before: None }); }
        let limit = i64::from(limit).min(before);
        let mut statement = connection.prepare(
            "SELECT payload FROM entities INDEXED BY entities_collection_task_position WHERE collection='events' AND task_id=?1 AND position=?2",
        ).map_err(|e| e.to_string())?;
        let mut events = Vec::new();
        let mut used = 0;
        // Decode one durable body at a time; a page never retains all of its
        // potentially large source payloads before applying the byte budget.
        for &position in positions[(before-limit) as usize..before as usize].iter().rev() {
            if used >= crate::lan_sync::MAX_EVENT_PAGE_DETAIL_BYTES { break; }
            let row: String = statement.query_row(params![task_id, position], |row| row.get(0)).map_err(|e| e.to_string())?;
            let event: RunEvent = serde_json::from_str(&row).map_err(|e| e.to_string())?;
            let available = crate::lan_sync::MAX_EVENT_PAGE_DETAIL_BYTES - used;
            // A typed fact is indivisible. Leave this row for the next page
            // rather than returning invalid JSON or advancing past it.
            if event.detail.len() > available { break; }
            used += event.detail.len();
            events.push(event);
        }
        let next = before - events.len() as i64;
        Ok(crate::lan_sync::TaskEventsPage { events, next_before: (next > 0).then_some(next) })
    }
    pub(crate) fn integrity_check(&self) -> Result<(), String> {
        let connection = self.lock()?;
        let result: String = connection
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .map_err(|e| e.to_string())?;
        if result == "ok" {
            Ok(())
        } else {
            Err(format!("SQLite integrity check failed: {result}"))
        }
    }

    /// Durably folds the WAL into the database before a migration temp file is
    /// closed and atomically renamed by Store.
    pub(crate) fn checkpoint(&self) -> Result<(), String> {
        let connection = self.lock()?;
        let result: (i64, i64, i64) = connection
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .map_err(|e| format!("SQLite WAL checkpoint failed: {e}"))?;
        if result.0 != 0 {
            return Err(format!(
                "SQLite WAL checkpoint remained busy ({}).",
                result.0
            ));
        }
        private_sidecars(&self.path)
    }

    fn lock(&self) -> Result<MutexGuard<'_, Connection>, String> {
        self.connection
            .lock()
            .map_err(|_| "SQLite store lock failed.".to_string())
    }
}

fn read_write_nofollow_flags() -> OpenFlags {
    OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW
}

/// SQLite's no-follow flag also rejects a symlinked ancestor. macOS exposes
/// its standard temporary directory through `/var`, so canonicalize only the
/// existing parent and retain the un-resolved database basename for no-follow.
fn canonical_sqlite_path(path: &Path) -> Result<PathBuf, String> {
    let parent = path
        .parent()
        .ok_or_else(|| "SQLite store path has no parent directory.".to_string())?;
    let filename = path
        .file_name()
        .ok_or_else(|| "SQLite store path has no filename.".to_string())?;
    fs::canonicalize(parent)
        .map_err(|e| {
            format!(
                "Cannot resolve SQLite parent directory {}: {e}",
                parent.display()
            )
        })
        .map(|parent| parent.join(filename))
}

fn configure_connection(connection: &Connection) -> Result<(), String> {
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(|e| e.to_string())?;
    connection
        .execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON;")
        .map_err(|e| format!("Cannot configure SQLite store: {e}"))
}

fn initialize_schema(connection: &Connection) -> Result<(), String> {
    connection
        .execute_batch(&format!(
            "PRAGMA application_id={APPLICATION_ID};
             CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE entities (
                 collection TEXT NOT NULL,
                 id TEXT NOT NULL,
                 position INTEGER NOT NULL,
                 task_id TEXT,
                 created_at INTEGER,
                 payload TEXT NOT NULL,
                 PRIMARY KEY(collection, id)
             );
             CREATE INDEX entities_collection_position ON entities(collection, position);
             CREATE INDEX entities_task_created ON entities(collection, task_id, created_at DESC);
             CREATE INDEX entities_collection_task_position ON entities(collection, task_id, position);
             CREATE TABLE usage_samples (
                 sample_id TEXT PRIMARY KEY,
                 position INTEGER NOT NULL,
                 payload TEXT NOT NULL
             );
             CREATE INDEX usage_samples_position ON usage_samples(position);
             INSERT INTO meta(key, value) VALUES('schema_version', '{SCHEMA_VERSION}');"
        ))
        .map_err(|e| format!("Cannot initialise SQLite schema: {e}"))?;
    connection.execute_batch(crate::work_log::outbox::DDL).map_err(|e|e.to_string())
}

fn validate_schema(connection: &Connection) -> Result<(), String> {
    validate_schema_layout(connection)?;
    let version = read_schema_version(connection)?;
    if version != SCHEMA_VERSION {
        return Err(format!(
            "Unsupported Monitter SQLite schema version {version}."
        ));
    }
    Ok(())
}

fn validate_schema_layout(connection: &Connection) -> Result<(), String> {
    let application_id: i64 = connection
        .query_row("PRAGMA application_id", [], |row| row.get(0))
        .map_err(|e| e.to_string())?;
    if application_id != APPLICATION_ID {
        return Err("SQLite store has an unknown application identifier.".to_string());
    }
    for (table, columns) in [
        ("meta", &["key", "value"][..]),
        (
            "entities",
            &[
                "collection",
                "id",
                "position",
                "task_id",
                "created_at",
                "payload",
            ][..],
        ),
        ("usage_samples", &["sample_id", "position", "payload"][..]),
    ] {
        validate_columns(connection, table, columns)?;
    }
    for index in [
        "entities_collection_position",
        "entities_task_created",
        "usage_samples_position",
    ] {
        let exists: Option<String> = connection
            .query_row(
                "SELECT name FROM sqlite_master WHERE type='index' AND name=?1",
                [index],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if exists.is_none() {
            return Err(format!("SQLite store is missing required index {index}."));
        }
    }
    Ok(())
}

fn read_schema_version(connection: &Connection) -> Result<i64, String> {
    let version: String = connection
        .query_row(
            "SELECT value FROM meta WHERE key='schema_version'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "SQLite store is missing schema version.".to_string())?;
    version
        .parse()
        .map_err(|_| "SQLite store has an invalid schema version.".to_string())
}

/// Upgrade known older layouts only after validating their identity and shape.
/// The extraction and version change share one transaction so a malformed or
/// duplicate legacy transcript leaves the original database untouched.
fn migrate_schema(connection: &Connection) -> Result<(), String> {
    validate_schema_layout(connection)?;
    match read_schema_version(connection)? {
        SCHEMA_VERSION => {
            connection
                .execute(
                    "CREATE INDEX IF NOT EXISTS entities_collection_task_position ON entities(collection, task_id, position)",
                    [],
                )
                .map_err(|e| format!("Cannot ensure SQLite task-position index: {e}"))?;
            Ok(())
        }
        2 | LEGACY_SCHEMA_VERSION => {
            let transaction = connection
                .unchecked_transaction()
                .map_err(|error| error.to_string())?;
            if read_schema_version(&transaction)? == LEGACY_SCHEMA_VERSION { migrate_channels_v1_to_v2(&transaction)?; }
            transaction
                .execute(
                    "CREATE INDEX IF NOT EXISTS entities_collection_task_position ON entities(collection, task_id, position)",
                    [],
                )
                .map_err(|e| format!("Cannot ensure SQLite task-position index: {e}"))?;
            transaction.execute_batch(crate::work_log::outbox::DDL).map_err(|e|e.to_string())?;
            transaction
                .execute(
                    "UPDATE meta SET value=?1 WHERE key='schema_version'",
                    [SCHEMA_VERSION.to_string()],
                )
                .map_err(|error| error.to_string())?;
            transaction
                .commit()
                .map_err(|error| format!("Cannot commit SQLite schema migration: {error}"))
        }
        version => Err(format!(
            "Unsupported Monitter SQLite schema version {version}."
        )),
    }
}

fn migrate_channels_v1_to_v2(transaction: &Transaction<'_>) -> Result<(), String> {
    let preexisting: i64 = transaction
        .query_row(
            "SELECT COUNT(*) FROM entities WHERE collection GLOB 'channel_messages:*'",
            [],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    if preexisting != 0 {
        return Err("Legacy SQLite store already contains normalized channel rows.".to_string());
    }
    let legacy_channels = read_vec::<Channel>(transaction, "channels")?;
    for (position, channel) in legacy_channels.into_iter().enumerate() {
        write_history(
            transaction,
            &channel_message_collection(&channel.id),
            &channel.messages,
            channel_message_key,
        )?;
        let mut metadata = channel;
        metadata.messages = History::new();
        put(
            transaction,
            "channels",
            &metadata.id,
            position,
            None,
            None,
            &metadata,
        )?;
    }
    Ok(())
}

fn validate_columns(connection: &Connection, table: &str, required: &[&str]) -> Result<(), String> {
    let pragma = format!("PRAGMA table_info({table})");
    let mut statement = connection.prepare(&pragma).map_err(|e| e.to_string())?;
    let columns: HashSet<String> = statement
        .query_map([], |row| row.get(1))
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    if required.iter().all(|column| columns.contains(*column)) {
        Ok(())
    } else {
        Err(format!("SQLite store has an incomplete {table} table."))
    }
}

fn write_state(transaction: &Transaction<'_>, state: StateRef<'_>) -> Result<(), String> {
    let (snapshot, task_hosts, attachments) = state;
    write_vec(transaction, "hosts", &snapshot.hosts, plain_id)?;
    write_vec(transaction, "agents", &snapshot.agents, plain_id)?;
    write_vec(transaction, "tasks", &snapshot.tasks, plain_id)?;
    write_history(transaction, "messages", &snapshot.messages, message_key)?;
    write_vec(
        transaction,
        "mail_batches",
        &snapshot.mail_batches,
        mail_batch_key,
    )?;
    write_vec(transaction, "work_plans", &snapshot.work_plans, plain_id)?;
    write_vec(transaction, "build_requests", &snapshot.build_requests, plain_id)?;
    write_vec(transaction, "build_runs", &snapshot.build_runs, plain_id)?;
    write_history(transaction, "events", &snapshot.events, event_key)?;
    write_channels(transaction, &snapshot.channels)?;
    write_vec(
        transaction,
        "project_board_messages",
        &snapshot.project_board_messages,
        plain_id,
    )?;
    write_vec(transaction, "projects", &snapshot.projects, plain_id)?;
    write_vec(
        transaction,
        "collaborations",
        &snapshot.collaborations,
        plain_id,
    )?;
    write_vec(
        transaction,
        "subagent_sessions",
        &snapshot.subagent_sessions,
        plain_id,
    )?;
    write_map(
        transaction,
        "subagent_transcripts",
        &snapshot.subagent_transcripts,
    )?;
    write_vec(
        transaction,
        "queued_messages",
        &snapshot.queued_messages,
        queued_message_key,
    )?;
    write_vec(
        transaction,
        "approval_requests",
        &snapshot.approval_requests,
        approval_request_key,
    )?;
    write_vec(
        transaction,
        "approval_rules",
        &snapshot.approval_rules,
        plain_id,
    )?;
    write_vec(transaction, "schedules", &snapshot.schedules, plain_id)?;
    write_vec(
        transaction,
        "schedule_runs",
        &snapshot.schedule_runs,
        plain_id,
    )?;
    write_map(transaction, "task_hosts", task_hosts)?;
    write_map(transaction, "attachments", attachments)?;
    set_meta(transaction, "settings", &snapshot.settings)?;
    set_meta(transaction, "chat_archive_rules", &snapshot.chat_archive_rules)?;
    set_meta(
        transaction,
        "pending_throwaway_task_ids",
        &snapshot.pending_throwaway_task_ids,
    )
}

fn diff_state(
    transaction: &Transaction<'_>,
    before: StateRef<'_>,
    after: StateRef<'_>,
) -> Result<(), String> {
    let (before_snapshot, before_hosts, before_attachments) = before;
    let (after_snapshot, after_hosts, after_attachments) = after;
    diff_vec(
        transaction,
        "hosts",
        &before_snapshot.hosts,
        &after_snapshot.hosts,
        plain_id,
    )?;
    diff_vec(
        transaction,
        "agents",
        &before_snapshot.agents,
        &after_snapshot.agents,
        plain_id,
    )?;
    diff_vec(
        transaction,
        "tasks",
        &before_snapshot.tasks,
        &after_snapshot.tasks,
        plain_id,
    )?;
    diff_history(
        transaction,
        "messages",
        &before_snapshot.messages,
        &after_snapshot.messages,
        message_key,
    )?;
    diff_vec(
        transaction,
        "mail_batches",
        &before_snapshot.mail_batches,
        &after_snapshot.mail_batches,
        mail_batch_key,
    )?;
    diff_vec(
        transaction,
        "work_plans",
        &before_snapshot.work_plans,
        &after_snapshot.work_plans,
        plain_id,
    )?;
    diff_vec(transaction, "build_requests", &before_snapshot.build_requests, &after_snapshot.build_requests, plain_id)?;
    diff_vec(transaction, "build_runs", &before_snapshot.build_runs, &after_snapshot.build_runs, plain_id)?;
    if before_snapshot.events.has_omitted_rows {
        diff_resident_events(transaction, before_snapshot, after_snapshot)?;
    } else {
        diff_history(transaction, "events", &before_snapshot.events, &after_snapshot.events, event_key)?;
    }
    diff_channels(
        transaction,
        &before_snapshot.channels,
        &after_snapshot.channels,
    )?;
    diff_vec(
        transaction,
        "project_board_messages",
        &before_snapshot.project_board_messages,
        &after_snapshot.project_board_messages,
        plain_id,
    )?;
    diff_vec(
        transaction,
        "projects",
        &before_snapshot.projects,
        &after_snapshot.projects,
        plain_id,
    )?;
    diff_vec(
        transaction,
        "collaborations",
        &before_snapshot.collaborations,
        &after_snapshot.collaborations,
        plain_id,
    )?;
    diff_vec(
        transaction,
        "subagent_sessions",
        &before_snapshot.subagent_sessions,
        &after_snapshot.subagent_sessions,
        plain_id,
    )?;
    diff_map(
        transaction,
        "subagent_transcripts",
        &before_snapshot.subagent_transcripts,
        &after_snapshot.subagent_transcripts,
    )?;
    diff_vec(
        transaction,
        "queued_messages",
        &before_snapshot.queued_messages,
        &after_snapshot.queued_messages,
        queued_message_key,
    )?;
    diff_vec(
        transaction,
        "approval_requests",
        &before_snapshot.approval_requests,
        &after_snapshot.approval_requests,
        approval_request_key,
    )?;
    diff_vec(
        transaction,
        "approval_rules",
        &before_snapshot.approval_rules,
        &after_snapshot.approval_rules,
        plain_id,
    )?;
    diff_vec(
        transaction,
        "schedules",
        &before_snapshot.schedules,
        &after_snapshot.schedules,
        plain_id,
    )?;
    diff_vec(
        transaction,
        "schedule_runs",
        &before_snapshot.schedule_runs,
        &after_snapshot.schedule_runs,
        plain_id,
    )?;
    diff_map(transaction, "task_hosts", before_hosts, after_hosts)?;
    diff_map(
        transaction,
        "attachments",
        before_attachments,
        after_attachments,
    )?;
    if before_snapshot.chat_archive_rules != after_snapshot.chat_archive_rules {
        set_meta(transaction, "chat_archive_rules", &after_snapshot.chat_archive_rules)?;
    }
    if before_snapshot.settings != after_snapshot.settings {
        set_meta(transaction, "settings", &after_snapshot.settings)?;
    }
    if before_snapshot.pending_throwaway_task_ids != after_snapshot.pending_throwaway_task_ids {
        set_meta(
            transaction,
            "pending_throwaway_task_ids",
            &after_snapshot.pending_throwaway_task_ids,
        )?;
    }
    Ok(())
}

fn plain_id<T>(value: &T) -> (&str, Option<&str>, Option<i64>)
where
    T: HasId,
{
    (value.id(), None, None)
}

trait HasId {
    fn id(&self) -> &str;
}
impl<T: HasId> HasId for Arc<T> { fn id(&self)->&str { (**self).id() } }


macro_rules! has_id {
    ($($type:ty),+ $(,)?) => {
        $(
            impl HasId for $type {
                fn id(&self) -> &str {
                    &self.id
                }
            }
        )+
    };
}
has_id!(
    Host,
    Agent,
    Task,
    Message,
    MailBatch,
    WorkPlan,
    BuildRequest,
    BuildRun,
    RunEvent,
    Channel,
    ChannelMessage,
    ProjectBoardMessage,
    Project,
    Collaboration,
    SubagentSession,
    QueuedMessage,
    ApprovalRequest,
    ApprovalRule,
    Schedule,
    ScheduleRun
);

fn mail_batch_key(value: &MailBatch) -> (&str, Option<&str>, Option<i64>) {
    (
        &value.id,
        Some(value.task_id.as_str()),
        Some(value.created_at),
    )
}

fn message_key(value: &Message) -> (&str, Option<&str>, Option<i64>) {
    (
        &value.id,
        Some(value.task_id.as_str()),
        Some(value.created_at),
    )
}

fn channel_message_key(value: &ChannelMessage) -> (&str, Option<&str>, Option<i64>) {
    (&value.id, value.task_id.as_deref(), Some(value.created_at))
}

fn channel_message_collection(channel_id: &str) -> String {
    format!("channel_messages:{channel_id}")
}

fn channel_metadata(channel: &Channel) -> Channel {
    let mut metadata = channel.clone();
    metadata.messages = History::new();
    metadata
}

fn write_channels(transaction: &Transaction<'_>, channels: &[Channel]) -> Result<(), String> {
    let metadata = channels.iter().map(channel_metadata).collect::<Vec<_>>();
    write_vec(transaction, "channels", &metadata, plain_id)?;
    for channel in channels {
        write_history(
            transaction,
            &channel_message_collection(&channel.id),
            &channel.messages,
            channel_message_key,
        )?;
    }
    Ok(())
}

fn diff_channels(
    transaction: &Transaction<'_>,
    before: &[Channel],
    after: &[Channel],
) -> Result<(), String> {
    let before_metadata = before.iter().map(channel_metadata).collect::<Vec<_>>();
    let after_metadata = after.iter().map(channel_metadata).collect::<Vec<_>>();
    diff_vec(
        transaction,
        "channels",
        &before_metadata,
        &after_metadata,
        plain_id,
    )?;

    let before_by_id = before
        .iter()
        .map(|channel| (channel.id.as_str(), channel))
        .collect::<HashMap<_, _>>();
    let after_ids = after
        .iter()
        .map(|channel| channel.id.as_str())
        .collect::<HashSet<_>>();
    if after_ids.len() != after.len() {
        return Err("Duplicate channels id".to_string());
    }

    for channel in after {
        let collection = channel_message_collection(&channel.id);
        match before_by_id.get(channel.id.as_str()) {
            Some(previous) => diff_history(
                transaction,
                &collection,
                &previous.messages,
                &channel.messages,
                channel_message_key,
            )?,
            None => write_history(
                transaction,
                &collection,
                &channel.messages,
                channel_message_key,
            )?,
        }
    }
    for channel in before {
        if !after_ids.contains(channel.id.as_str()) {
            delete_collection(transaction, &channel_message_collection(&channel.id))?;
        }
    }
    Ok(())
}
fn event_key(value: &Arc<RunEvent>) -> (&str, Option<&str>, Option<i64>) {
    (
        &value.id,
        Some(value.task_id.as_str()),
        Some(value.created_at),
    )
}
fn queued_message_key(value: &QueuedMessage) -> (&str, Option<&str>, Option<i64>) {
    (
        &value.id,
        Some(value.task_id.as_str()),
        Some(value.created_at),
    )
}
fn approval_request_key(value: &ApprovalRequest) -> (&str, Option<&str>, Option<i64>) {
    (
        &value.id,
        Some(value.task_id.as_str()),
        Some(value.created_at),
    )
}

fn write_vec<T: Serialize>(
    transaction: &Transaction<'_>,
    collection: &str,
    values: &[T],
    key: impl Fn(&T) -> (&str, Option<&str>, Option<i64>),
) -> Result<(), String> {
    let mut statements = EntityStatements::new(transaction);
    let mut ids = HashSet::with_capacity(values.len());
    for (position, value) in values.iter().enumerate() {
        let (id, task_id, created_at) = key(value);
        if !ids.insert(id) {
            return Err(format!("Duplicate {collection} id {id}"));
        }
        statements.put(
            collection,
            id,
            position,
            task_id,
            created_at,
            value,
        )?;
    }
    Ok(())
}

fn write_history<T: HistoryRecord + Clone + Serialize>(
    transaction: &Transaction<'_>,
    collection: &str,
    values: &History<T>,
    key: impl Fn(&T) -> (&str, Option<&str>, Option<i64>),
) -> Result<(), String> {
    if values.has_cold_payloads() {
        return Err("Cannot replace durable history with a resident cache.".into());
    }
    let rows = values.iter().collect::<Vec<_>>();
    write_vec(transaction, collection, &rows, |value| key(*value))
}

/// A resident event window omits old diagnostics. Only complete task removal
/// deletes those rows. Appends go after the durable tail and updates stay at
/// their original position, regardless of the vector's current offsets.
fn diff_resident_events(tx: &Transaction<'_>, before: &Snapshot, after: &Snapshot) -> Result<(), String> {
    let old = &before.events;
    let new = &after.events;
    let current: HashSet<_> = after.tasks.iter().map(|t| t.id.as_str()).collect();
    let removed: HashSet<_> = before.tasks.iter()
        .filter(|t| !current.contains(t.id.as_str()))
        .map(|t| t.id.as_str()).collect();
    let mut touched = std::collections::BTreeSet::new();
    match new.delta_since(old) {
        HistoryDelta::Incremental { changes, .. } if removed.is_empty() => {
            for change in changes {
                match change {
                    HistoryChange::Append { index } | HistoryChange::Update { index } => {
                        if old.get(index).is_some_and(|row| row.id != new[index].id) {
                            return Err("Cannot change an ID in a partial event history.".into());
                        }
                        touched.insert(index);
                    }
                    HistoryChange::TruncateFrom { .. } => return Err("Cannot truncate a partial event history.".into()),
                }
            }
        }
        // Bulk imports and task deletion invalidate the incremental index.
        // Fail closed on any other structural edit instead of renumbering an
        // incomplete view over the top of retained SQLite rows.
        _ => {
            let mut retained = old.iter().filter(|event| !removed.contains(event.task_id.as_str()));
            for (index, event) in new.iter().enumerate() {
                if removed.contains(event.task_id.as_str()) {
                    return Err("Removed task still has resident events.".into());
                }
                if let Some(previous) = retained.next() {
                    if previous.id != event.id { return Err("Cannot reorder a partial event history.".into()); }
                    if previous == event { continue; }
                }
                touched.insert(index);
            }
            if retained.next().is_some() { return Err("Cannot truncate a partial event history.".into()); }
        }
    }
    for task in &removed {
        tx.execute("DELETE FROM entities WHERE collection='events' AND task_id=?1", [task])
            .map_err(|e| e.to_string())?;
    }
    if !removed.is_empty() {
        // Keep the contiguous order invariant for full reads and older clients.
        tx.execute("WITH ranked AS MATERIALIZED (
            SELECT rowid AS rid, row_number() OVER (ORDER BY position) - 1 AS pos
            FROM entities WHERE collection='events'
        ) UPDATE entities SET position=ranked.pos FROM ranked
          WHERE entities.rowid=ranked.rid AND entities.position<>ranked.pos", [])
            .map_err(|e| e.to_string())?;
    }
    if touched.is_empty() { return Ok(()); }
    let mut tail: i64 = tx.query_row("SELECT COALESCE(MAX(position),-1)+1 FROM entities WHERE collection='events'",
        [], |r| r.get(0)).map_err(|e| e.to_string())?;
    let mut statements = EntityStatements::new(tx);
    for index in touched {
        let value = &new[index];
        let (id, task, created) = event_key(value);
        if new.index_of_id(id).map_err(|e| e.to_string())? != Some(index) {
            return Err("Invalid resident event identity index".into());
        }
        if let Some(previous) = old.get_by_id(id).map_err(|e| e.to_string())? {
            if previous == value { continue; }
            let position: i64 = tx.query_row("SELECT position FROM entities WHERE collection='events' AND id=?1",
                [id], |r| r.get(0)).map_err(|e| e.to_string())?;
            statements.put_history("events", id, position as usize, task, created, value, new.payload_is_cold(id))?;
        } else {
            statements.insert_new("events", id, tail as usize, task, created, value)?;
            tail += 1;
        }
    }
    Ok(())
}

fn diff_history<T: HistoryRecord + Clone + Serialize + PartialEq>(
    transaction: &Transaction<'_>,
    collection: &str,
    before: &History<T>,
    after: &History<T>,
    key: impl Fn(&T) -> (&str, Option<&str>, Option<i64>),
) -> Result<(), String> {
    let mut statements = EntityStatements::new(transaction);
    if let HistoryDelta::Incremental { changes, .. } = after.delta_since(before) {
        let mut touched = std::collections::BTreeSet::new();
        let mut truncated = None::<usize>;
        for change in changes {
            match change {
                HistoryChange::Append { index } | HistoryChange::Update { index } => {
                    touched.insert(index);
                }
                HistoryChange::TruncateFrom { new_len } => {
                    truncated = Some(truncated.map_or(new_len, |old| old.min(new_len)));
                }
            }
        }
        // Identity-changing edits can collide with other row keys. They use
        // the complete differential path; normal streaming never changes IDs.
        let stable = touched
            .iter()
            .all(|index| match (before.get(*index), after.get(*index)) {
                (Some(old), Some(new)) => {
                    key(old).0 == key(new).0 || truncated.is_some_and(|start| *index >= start)
                }
                _ => true,
            });
        if stable {
            if let Some(start) = truncated {
                transaction
                    .prepare("DELETE FROM entities WHERE collection=?1 AND position>=?2")
                    .map_err(|error| error.to_string())?
                    .execute(params![collection, start as i64])
                    .map_err(|error| error.to_string())?;
            }
            for index in touched {
                let Some(value) = after.get(index) else {
                    continue;
                };
                let (id, task_id, created_at) = key(value);
                // Index lookup rejects appended duplicates without walking the
                // historical table. SQL remains the final atomic constraint.
                if after.index_of_id(id).map_err(|error| error.to_string())? != Some(index) {
                    return Err(format!("Invalid {collection} identity index"));
                }
                if index >= before.len() || truncated.is_some_and(|start| index >= start) {
                    statements.insert_new(
                        collection,
                        id,
                        index,
                        task_id,
                        created_at,
                        value,
                    )?;
                } else if before.get(index) != Some(value) {
                    statements.put_history(
                        collection,
                        id,
                        index,
                        task_id,
                        created_at,
                        value,
                        after.payload_is_cold(id),
                    )?;
                }
            }
            return Ok(());
        }
    }
    if after.has_cold_payloads() {
        return diff_cold_history(transaction, collection, before, after, key);
    }
    let old = before.iter().collect::<Vec<_>>();
    let new = after.iter().collect::<Vec<_>>();
    diff_vec(transaction, collection, &old, &new, |value| key(*value))
}

fn diff_vec<T: Serialize + PartialEq>(
    transaction: &Transaction<'_>,
    collection: &str,
    before: &[T],
    after: &[T],
    key: impl Fn(&T) -> (&str, Option<&str>, Option<i64>),
) -> Result<(), String> {
    let mut statements = EntityStatements::new(transaction);
    // The committed before view has unique IDs. Stable-order edits need no
    // temporary history index; SQLite validates appended IDs with strict INSERT.
    if after.len() >= before.len()
        && before
            .iter()
            .zip(after)
            .all(|(old, new)| key(old).0 == key(new).0)
    {
        for (position, (old, new)) in before.iter().zip(after).enumerate() {
            if old != new {
                let (id, task_id, created_at) = key(new);
                statements.put(
                    collection,
                    id,
                    position,
                    task_id,
                    created_at,
                    new,
                )?;
            }
        }
        for (offset, value) in after[before.len()..].iter().enumerate() {
            let (id, task_id, created_at) = key(value);
            statements.insert_new(
                collection,
                id,
                before.len() + offset,
                task_id,
                created_at,
                value,
            )?;
        }
        return Ok(());
    }
    let mut old = HashMap::with_capacity(before.len());
    for (position, value) in before.iter().enumerate() {
        let (id, ..) = key(value);
        if old.insert(id, (position, value)).is_some() {
            return Err(format!("Duplicate {collection} id {id}"));
        }
    }
    let mut seen = HashSet::with_capacity(after.len());
    for (position, value) in after.iter().enumerate() {
        let (id, task_id, created_at) = key(value);
        if !seen.insert(id) {
            return Err(format!("Duplicate {collection} id {id}"));
        }
        match old.get(id) {
            Some((old_position, old_value)) if *old_value == value && *old_position == position => {
            }
            Some((old_position, old_value)) if *old_value == value => {
                statements.update_position(collection, id, position)?
            }
            _ => statements.put(
                collection,
                id,
                position,
                task_id,
                created_at,
                value,
            )?,
        }
    }
    for id in old.keys() {
        if !seen.contains(*id) {
            statements.delete_entity(collection, id)?;
        }
    }
    Ok(())
}

struct EntityStatements<'conn> {
    transaction: &'conn Transaction<'conn>,
    put: Option<rusqlite::Statement<'conn>>,
    insert_new: Option<rusqlite::Statement<'conn>>,
    update_position: Option<rusqlite::Statement<'conn>>,
    delete_entity: Option<rusqlite::Statement<'conn>>,
    select_payload: Option<rusqlite::Statement<'conn>>,
}

impl<'conn> EntityStatements<'conn> {
    fn new(transaction: &'conn Transaction<'conn>) -> Self {
        Self { transaction, put: None, insert_new: None, update_position: None, delete_entity: None, select_payload: None }
    }

    fn put<T: Serialize>(&mut self, collection: &str, id: &str, position: usize,
        task_id: Option<&str>, created_at: Option<i64>, value: &T) -> Result<(), String> {
        let payload = serde_json::to_string(value).map_err(|e| e.to_string())?;
        if self.put.is_none() {
            self.put = Some(self.transaction.prepare("INSERT INTO entities(collection,id,position,task_id,created_at,payload) VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(collection,id) DO UPDATE SET position=excluded.position,task_id=excluded.task_id,created_at=excluded.created_at,payload=excluded.payload").map_err(|e| e.to_string())?);
        }
        self.put.as_mut().unwrap().execute(params![collection, id, position as i64, task_id, created_at, payload]).map_err(|e| e.to_string())?;
        Ok(())
    }

    fn insert_new<T: Serialize>(&mut self, collection: &str, id: &str, position: usize,
        task_id: Option<&str>, created_at: Option<i64>, value: &T) -> Result<(), String> {
        let payload = serde_json::to_string(value).map_err(|e| e.to_string())?;
        if self.insert_new.is_none() {
            self.insert_new = Some(self.transaction.prepare("INSERT INTO entities(collection,id,position,task_id,created_at,payload) VALUES(?1,?2,?3,?4,?5,?6)").map_err(|e| e.to_string())?);
        }
        self.insert_new.as_mut().unwrap().execute(params![collection, id, position as i64, task_id, created_at, payload]).map_err(|e| format!("Cannot append {collection} record to SQLite state: {e}"))?;
        Ok(())
    }

    fn update_position(&mut self, collection: &str, id: &str, position: usize) -> Result<(), String> {
        if self.update_position.is_none() {
            self.update_position = Some(self.transaction.prepare("UPDATE entities SET position=?1 WHERE collection=?2 AND id=?3").map_err(|e| e.to_string())?);
        }
        self.update_position.as_mut().unwrap().execute(params![position as i64, collection, id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    fn delete_entity(&mut self, collection: &str, id: &str) -> Result<(), String> {
        if self.delete_entity.is_none() {
            self.delete_entity = Some(self.transaction.prepare("DELETE FROM entities WHERE collection=?1 AND id=?2").map_err(|e| e.to_string())?);
        }
        self.delete_entity.as_mut().unwrap().execute(params![collection, id]).map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn put<T: Serialize>(transaction: &Transaction<'_>, collection: &str, id: &str,
    position: usize, task_id: Option<&str>, created_at: Option<i64>, value: &T) -> Result<(), String> {
    EntityStatements::new(transaction).put(collection, id, position, task_id, created_at, value)
}

fn delete_collection(transaction: &Transaction<'_>, collection: &str) -> Result<(), String> {
    transaction
        .prepare("DELETE FROM entities WHERE collection=?1")
        .map_err(|e| e.to_string())?
        .execute([collection])
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn write_map<T: Serialize>(
    transaction: &Transaction<'_>,
    collection: &str,
    values: &HashMap<String, T>,
) -> Result<(), String> {
    let mut statements = EntityStatements::new(transaction);
    for (id, value) in values {
        statements.put(collection, id, 0, None, None, value)?;
    }
    Ok(())
}
fn diff_map<T: Serialize + PartialEq>(
    transaction: &Transaction<'_>,
    collection: &str,
    before: &HashMap<String, T>,
    after: &HashMap<String, T>,
) -> Result<(), String> {
    let mut statements = EntityStatements::new(transaction);
    for (id, value) in after {
        if before.get(id) != Some(value) {
            statements.put(collection, id, 0, None, None, value)?;
        }
    }
    for id in before.keys() {
        if !after.contains_key(id) {
            statements.delete_entity(collection, id)?;
        }
    }
    Ok(())
}

/// Shell payloads must never erase durable bodies, even on reorder/delete fallback.
impl EntityStatements<'_> {
fn put_history<T: Serialize>(&mut self, collection: &str, id: &str,
    position: usize, task_id: Option<&str>, created_at: Option<i64>, value: &T, cold: bool) -> Result<(), String> {
    if !cold { return self.put(collection, id, position, task_id, created_at, value); }
    if self.select_payload.is_none() {
        self.select_payload = Some(self.transaction.prepare("SELECT payload FROM entities WHERE collection=?1 AND id=?2").map_err(|e|e.to_string())?);
    }
    let original: String = self.select_payload.as_mut().unwrap().query_row(params![collection,id], |row|row.get(0)).map_err(|e|format!("Cold history is missing its durable body: {e}"))?;
    let original: serde_json::Value = serde_json::from_str(&original).map_err(|e|e.to_string())?;
    let mut payload = serde_json::to_value(value).map_err(|e|e.to_string())?;
    let field = if collection == "events" { "detail" } else { "text" };
    payload[field] = original[field].clone();
    self.put(collection, id, position, task_id, created_at, &payload)
}
}

fn diff_cold_history<T: HistoryRecord + Clone + Serialize + PartialEq>(transaction: &Transaction<'_>, collection: &str,
    before: &History<T>, after: &History<T>, key: impl Fn(&T)->(&str,Option<&str>,Option<i64>)) -> Result<(),String> {
    let mut statements = EntityStatements::new(transaction);
    let old: HashMap<_,_> = before.iter().enumerate().map(|(index,row)|(row.id(),(index,row))).collect();
    let mut seen = HashSet::new();
    for (position,value) in after.iter().enumerate() {
        let (id,task_id,created_at)=key(value);
        if !seen.insert(id) { return Err(format!("Duplicate {collection} id {id}")); }
        match old.get(id) {
            Some((old_position,old_value)) if *old_value == value => {
                if *old_position != position { statements.update_position(collection,id,position)?; }
            }
            _ => statements.put_history(collection,id,position,task_id,created_at,value,after.payload_is_cold(id))?,
        }
    }
    for id in old.keys() { if !seen.contains(*id) { statements.delete_entity(collection,id)?; } }
    Ok(())
}
fn read_history<T: DeserializeOwned + HistoryRecord + HasId>(connection: &Connection, collection: &str, resident: bool, pageable: impl Fn(&T) -> bool) -> Result<History<T>,String> {
    if !resident { return Ok(read_vec(connection,collection)?.into_iter().collect()); }
    let (limit,field,protected) = if collection == "events" {
        (crate::resident_history::HOT_EVENTS,"detail","json_extract(payload,'$.kind')='jevDecision' OR (rank<=512 AND json_extract(payload,'$.kind') NOT IN ('log','output'))")
    } else {
        (crate::resident_history::HOT_MESSAGES,"text",if collection=="messages" { "json_extract(payload,'$.role') NOT IN ('user','assistant') OR json_extract(payload,'$.streamStatus')='streaming'" } else { "0" })
    };
    // SQLite strips cold payload strings before crossing into Rust; startup
    // never materializes historical bodies just to discard them again.
    let sql=format!("WITH ranked AS (SELECT id,position,ROW_NUMBER() OVER(PARTITION BY task_id ORDER BY position DESC) rank FROM entities WHERE collection=?1) SELECT ranked.id,ranked.position,CASE WHEN rank<=?2 OR ({protected}) THEN payload ELSE json_set(payload,'$.{field}','') END,NOT (rank<=?2 OR COALESCE(({protected}),0)),rank FROM ranked JOIN entities ON entities.collection=?1 AND entities.id=ranked.id ORDER BY ranked.position");
    let mut statement=connection.prepare(&sql).map_err(|e|e.to_string())?;
    let rows = statement.query_map(params![collection, limit as i64], |r| Ok((
        r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?,
        r.get::<_, bool>(3)?, r.get::<_, i64>(4)?,
    ))).map_err(|e| e.to_string())?;
    let mut values = Vec::new();
    let mut cold = Vec::new();
    let mut omitted = false;
    for (expected, row) in rows.enumerate() {
        let (id,position,payload,is_cold,rank)=row.map_err(|e|e.to_string())?;
        if position!=expected as i64 { return Err(format!("SQLite {collection} positions are malformed.")); }
        let value:T=serde_json::from_str(&payload).map_err(|e|e.to_string())?;
        if HistoryRecord::id(&value)!=id { return Err(format!("SQLite {collection} payload identity mismatch.")); }
        // Validate every row and position, including diagnostics omitted
        // from the resident indexes. Only the durable order is contiguous.
        if rank > crate::resident_history::EVENT_WINDOW as i64 && pageable(&value) {
            omitted = true;
            continue;
        }
        if is_cold { cold.push(values.len()); }
        values.push(value);
    }
    let mut history:History<T>=values.into_iter().collect();
    history.has_omitted_rows = omitted;
    for index in cold { history.evict_payload(index,history[index].clone()); }
    Ok(history)
}

fn read_vec<T: DeserializeOwned + HasId>(
    connection: &Connection,
    collection: &str,
) -> Result<Vec<T>, String> {
    let mut statement = connection
        .prepare("SELECT id,position,payload FROM entities WHERE collection=?1 ORDER BY position")
        .map_err(|e| e.to_string())?;
    let mut values = Vec::new();
    for row in statement
        .query_map([collection], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(|e| e.to_string())?
    {
        let (id, position, payload) = row.map_err(|e| e.to_string())?;
        if position != values.len() as i64 {
            return Err(format!("SQLite {collection} positions are malformed."));
        }
        let value: T = serde_json::from_str(&payload).map_err(|e| e.to_string())?;
        if value.id() != id {
            return Err(format!(
                "SQLite {collection} row ID does not match its payload."
            ));
        }
        values.push(value);
    }
    Ok(values)
}

fn read_channels(connection: &Connection, resident: bool) -> Result<Vec<Channel>, String> {
    let mut channels = read_vec::<Channel>(connection, "channels")?;
    let mut indices = HashMap::new();
    for (index, channel) in channels.iter().enumerate() {
        if !channel.messages.is_empty() {
            return Err(format!("SQLite channel {} has embedded messages in the normalized schema.", channel.id));
        }
        indices.insert(channel_message_collection(&channel.id), index);
    }
    // Rank only row identifiers for resident reads, then join the payloads;
    // a full read needs no window function or JSON transformation.
    let sql = if resident {
        "WITH ranked AS (SELECT collection,id,position,ROW_NUMBER() OVER (PARTITION BY collection,task_id ORDER BY position DESC) AS rank FROM entities WHERE collection GLOB 'channel_messages:*') SELECT ranked.collection,ranked.id,ranked.position,CASE WHEN rank>?1 THEN json_set(entities.payload,'$.text','') ELSE entities.payload END, rank>?1 FROM ranked JOIN entities ON entities.collection=ranked.collection AND entities.id=ranked.id ORDER BY ranked.collection,ranked.position"
    } else {
        "SELECT collection,id,position,payload,0 FROM entities WHERE collection GLOB 'channel_messages:*' ORDER BY collection,position"
    };
    let mut statement = connection.prepare(sql).map_err(|e| e.to_string())?;
    let arguments = resident.then_some(crate::resident_history::HOT_MESSAGES as i64);
    let rows = statement.query_map(rusqlite::params_from_iter(arguments), |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?, row.get::<_, String>(3)?, row.get::<_, bool>(4)?))
    }).map_err(|e| e.to_string())?;
    let mut values: Vec<Vec<ChannelMessage>> = (0..channels.len()).map(|_| Vec::new()).collect();
    let mut cold: Vec<Vec<usize>> = (0..channels.len()).map(|_| Vec::new()).collect();
    for row in rows {
        let (collection, id, position, payload, is_cold) = row.map_err(|e| e.to_string())?;
        let index = *indices.get(&collection).ok_or_else(|| format!("SQLite channel message collection {collection} has no channel metadata."))?;
        if position != values[index].len() as i64 { return Err(format!("SQLite {collection} positions are malformed.")); }
        let message: ChannelMessage = serde_json::from_str(&payload).map_err(|e| e.to_string())?;
        if message.id != id {
            return Err(if resident {
                format!("SQLite {collection} payload identity mismatch.")
            } else {
                format!("SQLite {collection} row ID does not match its payload.")
            });
        }
        if is_cold { cold[index].push(values[index].len()); }
        values[index].push(message);
    }
    for (index, (channel, messages)) in channels.iter_mut().zip(values).enumerate() {
        let mut history: History<ChannelMessage> = messages.into_iter().collect();
        for &position in &cold[index] { history.evict_payload(position, history[position].clone()); }
        channel.messages = history;
    }
    Ok(channels)
}

fn read_map<T: DeserializeOwned>(
    connection: &Connection,
    collection: &str,
) -> Result<HashMap<String, T>, String> {
    let mut statement = connection
        .prepare("SELECT id,payload FROM entities WHERE collection=?1")
        .map_err(|e| e.to_string())?;
    let mut values = HashMap::new();
    for row in statement
        .query_map([collection], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| e.to_string())?
    {
        let (id, payload) = row.map_err(|e| e.to_string())?;
        if values
            .insert(
                id,
                serde_json::from_str(&payload).map_err(|e| e.to_string())?,
            )
            .is_some()
        {
            return Err(format!("Duplicate {collection} id"));
        }
    }
    Ok(values)
}

fn set_meta<T: Serialize>(
    transaction: &Transaction<'_>,
    key: &str,
    value: &T,
) -> Result<(), String> {
    put(transaction, "meta", key, 0, None, None, value)
}

fn set_capture_since(
    transaction: &Transaction<'_>,
    captured_since: Option<i64>,
) -> Result<(), String> {
    set_meta(transaction, "capture_since", &captured_since)
}

fn set_capture_since_if_changed(
    transaction: &Transaction<'_>,
    captured_since: Option<i64>,
) -> Result<(), String> {
    let stored = transaction
        .query_row(
            "SELECT payload FROM entities WHERE collection='meta' AND id='capture_since'",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .map(|payload| serde_json::from_str::<Option<i64>>(&payload).map_err(|e| e.to_string()))
        .transpose()?;
    if stored != Some(captured_since) {
        set_capture_since(transaction, captured_since)?;
    }
    Ok(())
}
fn get_meta<T: DeserializeOwned>(connection: &Connection, key: &str) -> Result<Option<T>, String> {
    connection
        .query_row(
            "SELECT payload FROM entities WHERE collection='meta' AND id=?1",
            [key],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .map(|payload| serde_json::from_str(&payload).map_err(|e| e.to_string()))
        .transpose()
}

fn write_all_usage(transaction: &Transaction<'_>, usage: &[RunUsageSample]) -> Result<(), String> {
    validate_usage_ids(usage)?;
    for (position, sample) in usage.iter().enumerate() {
        put_usage(transaction, sample, position)?;
    }
    Ok(())
}
fn diff_usage_history(
    transaction: &Transaction<'_>,
    before: &History<RunUsageSample>,
    after: &History<RunUsageSample>,
) -> Result<(), String> {
    if let HistoryDelta::Incremental { changes, .. } = after.delta_since(before) {
        let mut touched = std::collections::BTreeSet::new();
        let mut truncate = None::<usize>;
        for change in changes {
            match change {
                HistoryChange::Append { index } | HistoryChange::Update { index } => {
                    touched.insert(index);
                }
                HistoryChange::TruncateFrom { new_len } => {
                    truncate = Some(truncate.map_or(new_len, |old| old.min(new_len)));
                }
            }
        }
        if touched
            .iter()
            .all(|index| match (before.get(*index), after.get(*index)) {
                (Some(old), Some(new)) => {
                    old.sample_id == new.sample_id || truncate.is_some_and(|start| *index >= start)
                }
                _ => true,
            })
        {
            if let Some(start) = truncate {
                transaction
                    .execute(
                        "DELETE FROM usage_samples WHERE position>=?1",
                        [start as i64],
                    )
                    .map_err(|error| error.to_string())?;
            }
            for index in touched {
                let Some(sample) = after.get(index) else {
                    continue;
                };
                if after
                    .index_of_id(&sample.sample_id)
                    .map_err(|error| error.to_string())?
                    != Some(index)
                {
                    return Err("Invalid usage identity index".into());
                }
                if before.get(index) != Some(sample) || truncate.is_some_and(|start| index >= start)
                {
                    put_usage(transaction, sample, index)?;
                }
            }
            return Ok(());
        }
    }
    diff_usage(
        transaction,
        &before.iter().cloned().collect::<Vec<_>>(),
        &after.iter().cloned().collect::<Vec<_>>(),
    )
}

fn diff_usage(
    transaction: &Transaction<'_>,
    before: &[RunUsageSample],
    after: &[RunUsageSample],
) -> Result<(), String> {
    let old = usage_index(before)?;
    let new = usage_index(after)?;
    for (position, sample) in after.iter().enumerate() {
        match old.get(sample.sample_id.as_str()) {
            Some((old_position, old_sample))
                if *old_sample == sample && *old_position == position => {}
            Some((_, old_sample)) if *old_sample == sample => {
                transaction
                    .execute(
                        "UPDATE usage_samples SET position=?1 WHERE sample_id=?2",
                        params![position as i64, sample.sample_id],
                    )
                    .map_err(|e| e.to_string())?;
            }
            _ => put_usage(transaction, sample, position)?,
        };
    }
    for id in old.keys() {
        if !new.contains_key(*id) {
            transaction
                .execute("DELETE FROM usage_samples WHERE sample_id=?1", [id])
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
fn usage_index<'a>(
    usage: &'a [RunUsageSample],
) -> Result<HashMap<&'a str, (usize, &'a RunUsageSample)>, String> {
    let mut values = HashMap::with_capacity(usage.len());
    for (position, sample) in usage.iter().enumerate() {
        if values
            .insert(sample.sample_id.as_str(), (position, sample))
            .is_some()
        {
            return Err(format!("Duplicate usage sample id {}", sample.sample_id));
        }
    }
    Ok(values)
}
fn validate_usage_ids(usage: &[RunUsageSample]) -> Result<(), String> {
    usage_index(usage).map(|_| ())
}
fn put_usage(
    transaction: &Transaction<'_>,
    sample: &RunUsageSample,
    position: usize,
) -> Result<(), String> {
    crate::work_log::outbox::usage(transaction,sample)?;
    transaction.execute("INSERT INTO usage_samples(sample_id,position,payload) VALUES(?1,?2,?3) ON CONFLICT(sample_id) DO UPDATE SET position=excluded.position,payload=excluded.payload", params![sample.sample_id, position as i64, serde_json::to_string(sample).map_err(|e| e.to_string())?]).map_err(|e| e.to_string())?;
    Ok(())
}
fn read_usage(connection: &Connection) -> Result<Vec<RunUsageSample>, String> {
    let mut statement = connection
        .prepare("SELECT sample_id,payload FROM usage_samples ORDER BY position")
        .map_err(|e| e.to_string())?;
    let mut samples = Vec::new();
    let mut ids = HashSet::new();
    for row in statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| e.to_string())?
    {
        let (id, payload) = row.map_err(|e| e.to_string())?;
        let sample: RunUsageSample = serde_json::from_str(&payload).map_err(|e| e.to_string())?;
        if sample.sample_id != id {
            return Err("SQLite usage sample ID does not match its payload.".to_string());
        }
        if !ids.insert(id) {
            return Err("SQLite contains duplicate usage sample IDs.".to_string());
        }
        samples.push(sample);
    }
    Ok(samples)
}

fn private_dir(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    }
    Ok(())
}
fn private_file(path: &Path) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|e| format!("Cannot inspect private SQLite file {}: {e}", path.display()))?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(format!(
            "SQLite file is not a regular file: {}.",
            path.display()
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    }
    Ok(())
}
fn private_sidecars(path: &Path) -> Result<(), String> {
    private_file(path)?;
    validate_sidecars(path)?;
    for suffix in ["-wal", "-shm"] {
        let sidecar = sidecar_path(path, suffix);
        if sidecar.exists() {
            private_file(&sidecar)?;
        }
    }
    Ok(())
}

fn sidecar_path(path: &Path, suffix: &str) -> PathBuf {
    let mut sidecar = path.as_os_str().to_os_string();
    sidecar.push(suffix);
    PathBuf::from(sidecar)
}

/// SQLite may open WAL and shared-memory paths before this module can chmod
/// them. Reject pre-existing links before opening the database at all.
fn validate_sidecars(path: &Path) -> Result<(), String> {
    for suffix in ["-wal", "-shm"] {
        let sidecar = sidecar_path(path, suffix);
        match fs::symlink_metadata(&sidecar) {
            Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => {}
            Ok(_) => {
                return Err(format!(
                    "SQLite sidecar is not a regular file: {}.",
                    sidecar.display()
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(format!(
                    "Cannot inspect SQLite sidecar {}: {error}",
                    sidecar.display()
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        env,
        time::{SystemTime, UNIX_EPOCH},
    };

    fn temp_path(name: &str) -> (PathBuf, PathBuf) {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = env::temp_dir().join(format!("monitter-sqlite-{name}-{unique}"));
        fs::create_dir(&directory).unwrap();
        let database = directory.join("state.sqlite3");
        (directory, database)
    }

    #[test]
    fn codex_observation_page_preserves_json_budget_and_cursor_after_append() {
        let (directory, path) = temp_path("capture-budget");
        let database = Database::create(&path).unwrap();
        let mut before = default_snapshot();
        for index in 0..2 {
            let mut item = (*event(&format!("capture-{index}"))).clone();
            item.kind = "codexObservation".into();
            item.detail = serde_json::json!({"padding":"x".repeat(70 * 1024)}).to_string().into();
            before.events.push(Arc::new(item));
        }
        database.replace_all(state(&before), &[], None).unwrap();
        let page = database.captured_event_page("task", None, Some(100)).unwrap();
        assert_eq!(page.events.len(), 1);
        assert_eq!(page.events[0].id, "capture-1");
        assert!(serde_json::from_str::<serde_json::Value>(&page.events[0].detail).is_ok());
        assert_eq!(page.next_before, Some(1));
        let mut after = before.clone();
        let mut appended = (*event("capture-new")).clone();
        appended.kind = "codexObservation".into();
        after.events.push(Arc::new(appended));
        database.apply_update(state(&before), state(&after), &[], &[], None).unwrap();
        let next = database.captured_event_page("task", page.next_before, Some(100)).unwrap();
        assert_eq!(next.events.len(), 1);
        assert_eq!(next.events[0].id, "capture-0");
        assert_eq!(next.next_before, None);
        assert!(serde_json::from_str::<serde_json::Value>(&next.events[0].detail).is_ok());
        drop(database);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn codex_observation_page_filters_before_pagination_and_survives_reopen() {
        let (directory, path) = temp_path("captured-events");
        let database = Database::create(&path).unwrap();
        let mut snapshot = default_snapshot();
        for index in 0..12 {
            let mut item = (*event(&format!("event-{index}"))).clone();
            if index == 2 || index == 8 { item.kind = "codexObservation".into(); }
            snapshot.events.push(Arc::new(item));
        }
        database.replace_all(state(&snapshot), &[], None).unwrap();
        drop(database);
        let database = Database::open(&path).unwrap();
        let first = database.captured_event_page("task", None, Some(1)).unwrap();
        assert_eq!(first.events.len(), 1);
        assert_eq!(first.events[0].id, "event-8");
        assert_eq!(first.next_before, Some(1));
        let second = database.captured_event_page("task", first.next_before, Some(1)).unwrap();
        assert_eq!(second.events[0].id, "event-2");
        assert_eq!(second.next_before, None);
        assert!(database.captured_event_page("missing", None, Some(100)).unwrap().events.is_empty());
        drop(database);
        fs::remove_dir_all(directory).unwrap();
    }

    fn event(id: &str) -> Arc<RunEvent> {
        Arc::new(RunEvent {
            id: id.into(),
            task_id: "task".into(),
            kind: "log".into(),
            title: id.into(),
            detail: Arc::from("detail"),
            created_at: 1,
        })
    }

    fn history_message(id: &str, task_id: &str, text: &str) -> Message {
        Message {
            id: id.into(),
            task_id: task_id.into(),
            role: "user".into(),
            text: text.into(),
            created_at: 1,
            external_mcp_sender_name: None,
            sender_agent_id: None,
            collaboration_id: None,
            stream_status: None,
            phase: None,
            response_metadata: None,
            attachments: vec![],
        }
    }

    fn history_event(id: &str, task_id: &str, detail: &str) -> Arc<RunEvent> {
        Arc::new(RunEvent {
            id: id.into(),
            task_id: task_id.into(),
            kind: "tool".into(),
            title: id.into(),
            detail: Arc::from(detail),
            created_at: 1,
        })
    }

    fn channel_message(id: &str, text: &str, created_at: i64) -> ChannelMessage {
        ChannelMessage {
            id: id.into(),
            role: "user".into(),
            agent_id: None,
            text: text.into(),
            created_at,
            task_id: Some("task-channel".into()),
            attachments: Vec::new(),
        }
    }

    fn channel(id: &str, messages: Vec<ChannelMessage>) -> Channel {
        Channel {
            id: id.into(),
            name: format!("Channel {id}"),
            description: String::new(),
            agent_ids: vec![],
            messages: messages.into(),
            agent_conversation_enabled: false,
            agent_conversation_turn_limit: 6,
            agent_conversation_turns_used: 0,
            agent_conversation_paused: false,
        }
    }

    fn usage(id: &str) -> RunUsageSample {
        RunUsageSample {
            codex_request_cost: None,
            sample_id: id.into(),
            run_id: "run".into(),
            task_id: "task".into(),
            provider: "codex".into(),
            configured_model: None,
            started_at: 1,
            observed_at: 2,
            final_sample: false,
            classification: "delta".into(),
            counter_epoch: None,
            provider_turn_id: None,
            tokens: UsageTokens::default(),
            cost_usd: None,
            duration_ms: None,
            api_duration_ms: None,
            provider_turns: None,
            context: None,
        }
    }

    fn state(snapshot: &Snapshot) -> StateRef<'_> {
        static EMPTY_HOSTS: std::sync::OnceLock<HashMap<String, Host>> = std::sync::OnceLock::new();
        static EMPTY_ATTACHMENTS: std::sync::OnceLock<HashMap<String, StoredAttachment>> =
            std::sync::OnceLock::new();
        (
            snapshot,
            EMPTY_HOSTS.get_or_init(HashMap::new),
            EMPTY_ATTACHMENTS.get_or_init(HashMap::new),
        )
    }

    #[test]
    fn grouped_channel_reads_preserve_scope_and_validate_rows() {
        let (directory, path) = temp_path("grouped-channels");
        let database = Database::create(&path).unwrap();
        let mut snapshot = default_snapshot();
        let mut messages: Vec<_> = (0..70).map(|i| channel_message(&format!("a-{i}"), &format!("body {i}"), i)).collect();
        // A different task in the same channel has its own hot window.
        messages[0].task_id = Some("another-task".into());
        snapshot.channels = vec![channel("a", messages), channel("empty", vec![]), channel("b", vec![channel_message("b-0", "other", 0)])].into();
        database.replace_all(state(&snapshot), &[], None).unwrap();
        let connection = database.lock().unwrap();
        let loaded = read_channels(&connection, true).unwrap();
        assert_eq!(loaded[1].messages.len(), 0);
        assert_eq!(loaded[0].messages[0].text, "body 0");
        assert!(loaded[0].messages.payload_is_cold("a-1"));
        assert_eq!(loaded[2].messages[0].text, "other");
        let full = read_channels(&connection, false).unwrap();
        assert_eq!(full[0].messages[1].text, "body 1");
        connection.execute("UPDATE entities SET position=999 WHERE collection='channel_messages:b'", []).unwrap();
        assert!(read_channels(&connection, true).unwrap_err().contains("positions are malformed"));
        connection.execute("UPDATE entities SET position=0 WHERE collection='channel_messages:b'", []).unwrap();
        let mismatched = serde_json::to_string(&channel_message("wrong-id", "other", 0)).unwrap();
        connection.execute("UPDATE entities SET payload=?1 WHERE collection='channel_messages:b'", [&mismatched]).unwrap();
        assert_eq!(read_channels(&connection, false).unwrap_err(), "SQLite channel_messages:b row ID does not match its payload.");
        connection.execute("UPDATE entities SET payload='{}' WHERE collection='channel_messages:b'", []).unwrap();
        assert!(read_channels(&connection, false).is_err());
        connection.execute("DELETE FROM entities WHERE collection='channel_messages:b'", []).unwrap();
        connection.execute("INSERT INTO entities(collection,id,position,payload) VALUES('channel_messages:orphan','x',0,'{}')", []).unwrap();
        assert!(read_channels(&connection, false).unwrap_err().contains("no channel metadata"));
        drop(connection);
        drop(database);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn event_pages_before_zero_are_empty() {
        let (directory, path) = temp_path("event-page-zero");
        let database = Database::create(&path).unwrap();
        let mut snapshot = default_snapshot();
        snapshot.events.push(history_event("e", "task-a", "detail"));
        database.replace_all(state(&snapshot), &[], None).unwrap();
        for before in [0, -1] {
            let page = database.event_page("task-a", Some(before), Some(10)).unwrap();
            assert!(page.events.is_empty());
            assert!(page.next_before.is_none());
            let page = database.captured_event_page("task-a", Some(before), Some(10)).unwrap();
            assert!(page.events.is_empty());
            assert!(page.next_before.is_none());
        }
        drop(database);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn resident_event_windows_preserve_durable_order_updates_and_task_deletion() {
        let (directory, path) = temp_path("event-windows");
        let database = Database::create(&path).unwrap();
        let mut snapshot = default_snapshot();
        for name in ["a", "b"] {
            let agent = &snapshot.agents[0];
            let mut task = task_from_agent(agent, &CreateTaskInput {
                agent_id: agent.id.clone(), title: name.into(), native_session_id: None,
                parent_task_id: None, channel_id: None, project_id: None, cwd: None,
                model_settings: None, sandbox: None,
            });
            task.id = name.into();
            snapshot.tasks.push(task);
        }
        let mut pinned = history_event("pinned", "a", "control");
        Arc::make_mut(&mut pinned).kind = "progress".into();
        snapshot.events.push(pinned);
        for index in 0..700 {
            for task in ["a", "b"] {
                snapshot.events.push(history_event(&format!("{task}-{index}"), task, "body"));
            }
        }
        database.replace_all(state(&snapshot), &[], None).unwrap();
        let (resident, ..) = database.read_resident_snapshot().unwrap();
        assert!(resident.events.has_omitted_rows);
        assert_eq!(resident.events.len(), 2 * crate::resident_history::EVENT_WINDOW + 1);
        assert_eq!(resident.events[0].id, "pinned");
        let mut after = resident.clone();
        after.events.update_by_id("a-200", |row| Arc::make_mut(row).title = "changed".into()).unwrap().unwrap();
        let large = "x".repeat(256 * 1024);
        after.events.push(history_event("large", "a", &large));
        database.apply_update(state(&resident), state(&after), &[], &[], None).unwrap();
        crate::resident_history::evict_after(&mut after, &resident);
        assert!(after.events.payload_is_cold("large"));
        assert!(after.events.last().unwrap().detail.len() < large.len());
        let mut deleted = after.clone();
        deleted.tasks.retain(|t| t.id != "b");
        deleted.events.retain(|e| e.task_id != "b");
        database.apply_update(state(&after), state(&deleted), &[], &[], None).unwrap();
        let (full, ..) = database.read_snapshot().unwrap();
        assert_eq!(full.events.len(), 702);
        assert_eq!(full.events[1].id, "a-0");
        assert_eq!(full.events[201].title, "changed");
        assert_eq!(full.events[201].detail.as_ref(), "body");
        assert_eq!(full.events[701].detail.as_ref(), large);
        assert_eq!(database.event_page("a", Some(2), Some(1)).unwrap().events[0].id, "a-0");
        assert!(database.event_page("b", None, None).unwrap().events.is_empty());
        drop(database);
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn resident_history_keeps_cold_bodies_in_sqlite_and_pages_them_on_demand() {
        let (directory, path) = temp_path("resident-history-pages");
        let database = Database::create(&path).unwrap();
        let mut snapshot = default_snapshot();
        snapshot.messages = (0..70)
            .map(|index| {
                history_message(
                    &format!("message-{index:03}"),
                    "task-a",
                    &format!("full message body {index}"),
                )
            })
            .collect();
        snapshot.events = (0..140)
            .map(|index| {
                history_event(
                    &format!("event-{index:03}"),
                    "task-a",
                    &format!("full event detail {index} {}", "x".repeat(3_000)),
                )
            })
            .collect();
        snapshot.channels = vec![channel(
            "channel-a",
            (0..70)
                .map(|index| {
                    channel_message(
                        &format!("channel-message-{index:03}"),
                        &format!("full channel body {index}"),
                        index,
                    )
                })
                .collect(),
        )]
        .into();
        database.replace_all(state(&snapshot), &[], None).unwrap();

        let (resident, ..) = database.read_resident_snapshot().unwrap();
        assert_eq!(resident.messages.len(), 70);
        assert!(resident.messages.payload_is_cold("message-000"));
        assert!(resident.messages[0].text.is_empty());
        assert_eq!(resident.messages[69].text, "full message body 69");
        assert_eq!(resident.events.len(), 140);
        assert!(resident.events.payload_is_cold("event-000"));
        assert!(resident.events[0].detail.len() < snapshot.events[0].detail.len());
        assert!(!resident.events.payload_is_cold("event-139"));
        assert_eq!(resident.channels[0].messages.len(), 70);
        assert!(resident.channels[0]
            .messages
            .payload_is_cold("channel-message-000"));
        assert!(resident.channels[0].messages[0].text.is_empty());
        assert_eq!(resident.channels[0].messages[69].text, "full channel body 69");

        let latest = database
            .message_page("task-a", None, Some(64), "r1".into())
            .unwrap();
        assert_eq!(latest.messages.first().unwrap().id, "message-006");
        assert_eq!(latest.messages.first().unwrap().text, "full message body 6");
        assert_eq!(latest.messages.last().unwrap().id, "message-069");
        assert_eq!(latest.next_before_id.as_deref(), Some("message-006"));
        let older = database
            .message_page("task-a", Some("message-006"), Some(64), "r1".into())
            .unwrap();
        assert_eq!(older.messages.len(), 6);
        assert_eq!(older.messages[0].id, "message-000");
        assert_eq!(older.messages[0].text, "full message body 0");
        assert!(database
            .message_page("task-b", Some("message-006"), Some(10), "r1".into())
            .is_err());

        let latest_channel = database
            .channel_page("channel-a", None, Some(64), "r1".into())
            .unwrap();
        assert_eq!(latest_channel.messages.first().unwrap().id, "channel-message-006");
        assert_eq!(latest_channel.messages.first().unwrap().text, "full channel body 6");
        let older_channel = database
            .channel_page("channel-a", Some("channel-message-006"), Some(64), "r1".into())
            .unwrap();
        assert_eq!(older_channel.messages.len(), 6);
        assert_eq!(older_channel.messages[0].text, "full channel body 0");

        let detail = database.task_event("task-a", "event-000").unwrap();
        assert!(detail.detail.starts_with("full event detail 0"));
        let first_chunk = crate::lan_sync::event_detail_chunk(
            &{
                let mut only_event = default_snapshot();
                only_event.events.push(Arc::new(detail.clone()));
                only_event
            },
            "task-a",
            "event-000",
            None,
            Some(1_024),
        )
        .unwrap();
        assert_eq!(first_chunk.chunk, detail.detail[..1_024]);
        assert!(first_chunk.next_offset.is_some());

        let mut cursor = None;
        let mut paged_ids = Vec::new();
        let mut first_page_ids = Vec::new();
        loop {
            let page = database.event_page("task-a", cursor, Some(100)).unwrap();
            let detail_bytes: usize = page.events.iter().map(|event| event.detail.len()).sum();
            assert!(detail_bytes <= crate::lan_sync::MAX_EVENT_PAGE_DETAIL_BYTES);
            if first_page_ids.is_empty() {
                assert_eq!(page.events.first().unwrap().id, "event-139");
                assert!(page.events.first().unwrap().detail.starts_with("full event detail 139"));
                first_page_ids.extend(page.events.iter().map(|event| event.id.clone()));
            }
            paged_ids.extend(page.events.into_iter().map(|event| event.id));
            let Some(next) = page.next_before else { break };
            assert!(cursor.map_or(true, |previous| next < previous));
            cursor = Some(next);
        }
        assert_eq!(paged_ids.len(), 140);
        assert_eq!(paged_ids.first().unwrap(), "event-139");
        assert_eq!(paged_ids.last().unwrap(), "event-000");
        for (ordinal, id) in paged_ids.iter().enumerate() {
            assert_eq!(id, &format!("event-{:03}", 139 - ordinal));
        }
        assert!(first_page_ids.len() < 100, "payload budget should split a page");
        drop(database);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn cold_history_reorder_metadata_edits_and_removals_preserve_durable_bodies() {
        let (directory, path) = temp_path("cold-history-diff");
        let database = Database::create(&path).unwrap();
        let mut before = default_snapshot();
        before.messages = (0..70)
            .map(|index| {
                history_message(
                    &format!("message-{index:03}"),
                    "task-a",
                    &format!("durable message {index}"),
                )
            })
            .collect();
        before.events = (0..140)
            .map(|index| {
                history_event(
                    &format!("event-{index:03}"),
                    "task-a",
                    &format!("durable event {index}"),
                )
            })
            .collect();
        before.channels = vec![channel(
            "channel-a",
            (0..70)
                .map(|index| {
                    channel_message(
                        &format!("channel-message-{index:03}"),
                        &format!("durable channel body {index}"),
                        index,
                    )
                })
                .collect(),
        )]
        .into();
        database.replace_all(state(&before), &[], None).unwrap();
        let (mut after, ..) = database.read_resident_snapshot().unwrap();

        // Force the cold-history fallback and exercise all three collections.
        after.messages.get_mut_tracked(0).unwrap().role = "system".into();
        let moved_message = after.messages.remove(1);
        after.messages.insert(8, moved_message);
        after.messages.remove(10);

        let mut changed_event = after.events.get_mut_tracked(0).unwrap();
        Arc::make_mut(&mut changed_event).title = "metadata edit survives".into();
        drop(changed_event);
        let moved_event = after.events.remove(1);
        after.events.insert(8, moved_event);
        after.events.remove(10);

        after.channels[0].messages.get_mut_tracked(0).unwrap().role = "system".into();
        let moved_channel_message = after.channels[0].messages.remove(1);
        after.channels[0].messages.insert(8, moved_channel_message);
        after.channels[0].messages.remove(10);

        database.apply_update(state(&before), state(&after), &[], &[], None).unwrap();
        let (loaded, ..) = database.read_snapshot().unwrap();
        assert_eq!(loaded.messages.len(), 69);
        assert_eq!(loaded.messages[0].role, "system");
        assert_eq!(loaded.messages[0].text, "durable message 0");
        assert_eq!(loaded.messages[8].id, "message-001");
        assert_eq!(loaded.messages[8].text, "durable message 1");
        assert!(!loaded.messages.iter().any(|message| message.id == "message-010"));

        assert_eq!(loaded.events.len(), 139);
        assert_eq!(loaded.events[0].title, "metadata edit survives");
        assert_eq!(loaded.events[0].detail.as_ref(), "durable event 0");
        assert_eq!(loaded.events[8].id, "event-001");
        assert_eq!(loaded.events[8].detail.as_ref(), "durable event 1");
        assert!(!loaded.events.iter().any(|event| event.id == "event-010"));

        assert_eq!(loaded.channels[0].messages.len(), 69);
        assert_eq!(loaded.channels[0].messages[0].role, "system");
        assert_eq!(loaded.channels[0].messages[0].text, "durable channel body 0");
        assert_eq!(loaded.channels[0].messages[8].id, "channel-message-001");
        assert_eq!(loaded.channels[0].messages[8].text, "durable channel body 1");
        assert!(!loaded.channels[0]
            .messages
            .iter()
            .any(|message| message.id == "channel-message-010"));
        drop(database);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn replacing_database_with_cold_resident_history_rolls_back() {
        let (directory, path) = temp_path("cold-history-replace");
        let database = Database::create(&path).unwrap();
        let mut original = default_snapshot();
        original.messages = (0..70)
            .map(|index| {
                history_message(
                    &format!("message-{index:03}"),
                    "task-a",
                    &format!("durable message {index}"),
                )
            })
            .collect();
        original.events = (0..140)
            .map(|index| {
                history_event(
                    &format!("event-{index:03}"),
                    "task-a",
                    &format!("durable event {index}"),
                )
            })
            .collect();
        original.channels = vec![channel(
            "channel-a",
            (0..70)
                .map(|index| {
                    channel_message(
                        &format!("channel-message-{index:03}"),
                        &format!("durable channel body {index}"),
                        index,
                    )
                })
                .collect(),
        )]
        .into();
        database.replace_all(state(&original), &[], None).unwrap();
        let (resident, ..) = database.read_resident_snapshot().unwrap();
        assert!(database.replace_all(state(&resident), &[], None).is_err());
        let (after_rejection, ..) = database.read_snapshot().unwrap();
        assert_eq!(after_rejection, original);
        drop(database);
        fs::remove_dir_all(directory).unwrap();
    }

    #[cfg(unix)]
    fn peak_rss_bytes() -> u64 {
        let mut usage = std::mem::MaybeUninit::<libc::rusage>::zeroed();
        let result = unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) };
        assert_eq!(result, 0, "getrusage failed");
        let usage = unsafe { usage.assume_init() };
        #[cfg(target_os = "macos")]
        let bytes = usage.ru_maxrss as u64;
        #[cfg(not(target_os = "macos"))]
        let bytes = (usage.ru_maxrss as u64).saturating_mul(1_024);
        bytes
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "opt-in benchmark; MONITTER_HISTORY_BENCHMARK_DB must point to a copied fixture database"]
    fn benchmark_history_loading_from_copied_fixture() {
        let path = env::var_os("MONITTER_HISTORY_BENCHMARK_DB")
            .expect("set MONITTER_HISTORY_BENCHMARK_DB to a copied fixture database");
        let mode = env::var("MODE").expect("set MODE=full or MODE=resident");
        assert!(matches!(mode.as_str(), "full" | "resident"), "MODE must be full or resident");
        let started = std::time::Instant::now();
        let database = Database::open(Path::new(&path)).unwrap();
        let (snapshot, ..) = match mode.as_str() {
            "full" => database.read_snapshot().unwrap(),
            "resident" => database.read_resident_snapshot().unwrap(),
            _ => unreachable!(),
        };
        let elapsed_ms = started.elapsed().as_millis();
        let message_count = snapshot.messages.len();
        let event_count = snapshot.events.len();
        let channel_message_count: usize = snapshot
            .channels
            .iter()
            .map(|channel| channel.messages.len())
            .sum();
        let body_bytes: usize = snapshot.messages.iter().map(|message| message.text.len()).sum::<usize>()
            + snapshot.events.iter().map(|event| event.detail.len()).sum::<usize>()
            + snapshot.channels.iter().flat_map(|channel| channel.messages.iter()).map(|message| message.text.len()).sum::<usize>();
        eprintln!(
            "history benchmark mode={mode} messages={message_count} events={event_count} channel_messages={channel_message_count} body_bytes={body_bytes} elapsed_ms={elapsed_ms} peak_rss_bytes={}",
            peak_rss_bytes(),
        );
        if let Some(hold_ms) = env::var_os("HOLD_MS") {
            let hold_ms: u64 = hold_ms.to_string_lossy().parse().expect("HOLD_MS must be an integer");
            assert!(hold_ms <= 60_000, "HOLD_MS must not exceed 60000");
            println!("history benchmark holding mode={mode} pid={} hold_ms={hold_ms}", std::process::id());
            use std::io::Write as _;
            std::io::stdout().flush().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(hold_ms));
        }
    }

    #[test]
    fn round_trip_and_noop_write_leave_rows_unchanged() {
        let (directory, path) = temp_path("roundtrip");
        let database = Database::create(&path).unwrap();
        let mut snapshot = default_snapshot();
        snapshot.events = vec![event("first")].into();
        let samples = vec![usage("one")];
        database
            .replace_all(state(&snapshot), &samples, Some(7))
            .unwrap();
        let changes_before = database.lock().unwrap().total_changes();
        database
            .apply_update(
                state(&snapshot),
                state(&snapshot),
                &samples,
                &samples,
                Some(7),
            )
            .unwrap();
        assert_eq!(database.lock().unwrap().total_changes(), changes_before);
        let (loaded, _, _, loaded_usage, captured) = database.read_snapshot().unwrap();
        assert_eq!(loaded, snapshot);
        assert_eq!(loaded_usage, samples);
        assert_eq!(captured, Some(7));
        drop(database);
        fs::remove_dir_all(directory).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_system_temp_directory_round_trip_preserves_nofollow_primary() {
        let (directory, path) = temp_path("macos-system-temp");
        let database = Database::create(&path).unwrap();
        let snapshot = default_snapshot();
        database.replace_all(state(&snapshot), &[], None).unwrap();
        drop(database);
        let reopened = Database::open(&path).unwrap();
        assert_eq!(reopened.read_snapshot().unwrap().0, snapshot);
        drop(reopened);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn small_update_only_changes_affected_rows_and_preserves_order() {
        let (directory, path) = temp_path("delta");
        let database = Database::create(&path).unwrap();
        let mut before = default_snapshot();
        before.events = vec![event("one"), event("two")].into();
        database.replace_all(state(&before), &[], None).unwrap();
        let mut after = before.clone();
        after.events = vec![event("two"), event("three")].into();
        let changes_before = database.lock().unwrap().total_changes();
        database
            .apply_update(state(&before), state(&after), &[], &[], None)
            .unwrap();
        let changed = database.lock().unwrap().total_changes() - changes_before;
        assert!(
            changed <= 3,
            "changed {changed} rows for one delete/reorder/append"
        );
        let (loaded, _, _, _, _) = database.read_snapshot().unwrap();
        assert_eq!(loaded.events, after.events);
        drop(database);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn channel_append_writes_only_new_message_row() {
        let (directory, path) = temp_path("channel-append");
        let database = Database::create(&path).unwrap();
        let mut before = default_snapshot();
        before.channels = vec![channel(
            "coordination",
            (0..80)
                .map(|index| channel_message(&format!("m{index}"), "existing", index))
                .collect(),
        )];
        database.replace_all(state(&before), &[], None).unwrap();

        let mut after = before.clone();
        after.channels[0]
            .messages
            .push(channel_message("m80", "new", 80));
        let changes_before = database.lock().unwrap().total_changes();
        database
            .apply_update(state(&before), state(&after), &[], &[], None)
            .unwrap();
        let changed = database.lock().unwrap().total_changes() - changes_before;
        assert_eq!(changed, 1, "append touched {changed} durable rows");
        assert_eq!(database.read_snapshot().unwrap().0, after);
        drop(database);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn channel_migration_preserves_messages_and_reopens() {
        let (directory, path) = temp_path("channel-migration");
        let database = Database::create(&path).unwrap();
        let mut legacy = default_snapshot();
        legacy.channels = vec![
            channel(
                "first",
                vec![
                    channel_message("a", "first body", 1),
                    channel_message("b", "second body", 2),
                ],
            ),
            channel("second", vec![channel_message("c", "third body", 3)]),
        ];
        database.replace_all(state(&legacy), &[], None).unwrap();

        // Recreate the v1 shape to exercise the same payload layout the old
        // application wrote: channel messages embedded in each channel row.
        {
            let connection = database.lock().unwrap();
            for (position, channel) in legacy.channels.iter().enumerate() {
                connection
                    .execute(
                        "UPDATE entities SET position=?1,payload=?2 WHERE collection='channels' AND id=?3",
                        params![position as i64, serde_json::to_string(channel).unwrap(), channel.id],
                    )
                    .unwrap();
                connection
                    .execute(
                        "DELETE FROM entities WHERE collection=?1",
                        [channel_message_collection(&channel.id)],
                    )
                    .unwrap();
            }
            connection
                .execute("UPDATE meta SET value='1' WHERE key='schema_version'", [])
                .unwrap();
        }
        drop(database);

        let migrated = Database::open(&path).unwrap();
        assert_eq!(migrated.read_snapshot().unwrap().0, legacy);
        let raw = migrated.lock().unwrap();
        let version: String = raw
            .query_row(
                "SELECT value FROM meta WHERE key='schema_version'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION.to_string());
        let metadata_payload: String = raw
            .query_row(
                "SELECT payload FROM entities WHERE collection='channels' AND id='first'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let metadata: Channel = serde_json::from_str(&metadata_payload).unwrap();
        assert!(metadata.messages.is_empty());
        drop(raw);
        drop(migrated);
        let reopened = Database::open(&path).unwrap();
        assert_eq!(reopened.read_snapshot().unwrap().0, legacy);
        drop(reopened);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn invalid_legacy_channel_messages_rollback_migration() {
        let (directory, path) = temp_path("channel-migration-rollback");
        let database = Database::create(&path).unwrap();
        let mut snapshot = default_snapshot();
        snapshot.channels = vec![channel(
            "legacy",
            vec![channel_message("same", "original", 1)],
        )];
        database.replace_all(state(&snapshot), &[], None).unwrap();
        {
            let connection = database.lock().unwrap();
            let duplicate_legacy = channel(
                "legacy",
                vec![
                    channel_message("same", "one", 1),
                    channel_message("same", "two", 2),
                ],
            );
            connection
                .execute(
                    "UPDATE entities SET payload=?1 WHERE collection='channels' AND id='legacy'",
                    [serde_json::to_string(&duplicate_legacy).unwrap()],
                )
                .unwrap();
            connection
                .execute(
                    "DELETE FROM entities WHERE collection=?1",
                    [channel_message_collection("legacy")],
                )
                .unwrap();
            connection
                .execute("UPDATE meta SET value='1' WHERE key='schema_version'", [])
                .unwrap();
        }
        drop(database);

        assert!(Database::open(&path).is_err());
        let raw = Connection::open(&path).unwrap();
        let version: String = raw
            .query_row(
                "SELECT value FROM meta WHERE key='schema_version'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(version, "1");
        let payload: String = raw
            .query_row(
                "SELECT payload FROM entities WHERE collection='channels' AND id='legacy'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Channel>(&payload).unwrap(),
            channel(
                "legacy",
                vec![
                    channel_message("same", "one", 1),
                    channel_message("same", "two", 2),
                ],
            )
        );
        drop(raw);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn legacy_channel_payload_identity_mismatch_rolls_back_migration() {
        let (directory, path) = temp_path("channel-identity-migration");
        let database = Database::create(&path).unwrap();
        let mut snapshot = default_snapshot();
        snapshot.channels = vec![
            channel("first", vec![channel_message("a", "A", 1)]),
            channel("second", vec![channel_message("b", "B", 2)]),
        ];
        database.replace_all(state(&snapshot), &[], None).unwrap();
        let forged_second = channel("first", vec![channel_message("b", "B", 2)]);
        {
            let connection = database.lock().unwrap();
            connection
                .execute(
                    "UPDATE entities SET payload=?1 WHERE collection='channels' AND id='second'",
                    [serde_json::to_string(&forged_second).unwrap()],
                )
                .unwrap();
            for channel_id in ["first", "second"] {
                connection
                    .execute(
                        "DELETE FROM entities WHERE collection=?1",
                        [channel_message_collection(channel_id)],
                    )
                    .unwrap();
            }
            connection
                .execute("UPDATE meta SET value='1' WHERE key='schema_version'", [])
                .unwrap();
        }
        drop(database);

        assert!(Database::open(&path).is_err());
        let raw = Connection::open(&path).unwrap();
        let version: String = raw
            .query_row(
                "SELECT value FROM meta WHERE key='schema_version'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(version, "1");
        let normalized_rows: i64 = raw
            .query_row(
                "SELECT COUNT(*) FROM entities WHERE collection GLOB 'channel_messages:*'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(normalized_rows, 0);
        let second_payload: String = raw
            .query_row(
                "SELECT payload FROM entities WHERE collection='channels' AND id='second'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Channel>(&second_payload).unwrap(),
            forged_second
        );
        drop(raw);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn normalized_channel_reads_reject_embedded_and_orphan_messages() {
        let (directory, path) = temp_path("channel-v2-corruption");
        let database = Database::create(&path).unwrap();
        let mut snapshot = default_snapshot();
        snapshot.channels = vec![channel(
            "embedded",
            vec![channel_message("inside", "legacy content", 1)],
        )];
        database.replace_all(state(&snapshot), &[], None).unwrap();
        {
            let connection = database.lock().unwrap();
            connection
                .execute(
                    "UPDATE entities SET payload=?1 WHERE collection='channels' AND id='embedded'",
                    [serde_json::to_string(&snapshot.channels[0]).unwrap()],
                )
                .unwrap();
        }
        assert!(database.read_snapshot().is_err());
        drop(database);
        fs::remove_dir_all(directory).unwrap();

        let (directory, path) = temp_path("channel-v2-orphan");
        let database = Database::create(&path).unwrap();
        database
            .replace_all(state(&default_snapshot()), &[], None)
            .unwrap();
        let orphan = channel_message("orphan", "no channel", 1);
        {
            let connection = database.lock().unwrap();
            connection
                .execute(
                    "INSERT INTO entities(collection,id,position,payload) VALUES(?1,?2,0,?3)",
                    params![
                        channel_message_collection("missing"),
                        orphan.id,
                        serde_json::to_string(&orphan).unwrap()
                    ],
                )
                .unwrap();
        }
        assert!(database.read_snapshot().is_err());
        drop(database);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn channel_point_edit_truncate_reorder_delete_and_recreate_are_durable() {
        let (directory, path) = temp_path("channel-edits");
        let database = Database::create(&path).unwrap();
        let mut before = default_snapshot();
        before.channels = vec![channel(
            "coordination",
            vec![
                channel_message("a", "A", 1),
                channel_message("b", "B", 2),
                channel_message("c", "C", 3),
            ],
        )];
        database.replace_all(state(&before), &[], None).unwrap();

        let mut edited = before.clone();
        edited.channels[0]
            .messages
            .update_by_id("b", |message| message.text = "edited B".into())
            .unwrap();
        database
            .apply_update(state(&before), state(&edited), &[], &[], None)
            .unwrap();
        assert_eq!(database.read_snapshot().unwrap().0, edited);

        let mut reordered = edited.clone();
        let moved = reordered.channels[0].messages.remove(0);
        reordered.channels[0].messages.insert(2, moved);
        database
            .apply_update(state(&edited), state(&reordered), &[], &[], None)
            .unwrap();
        assert_eq!(database.read_snapshot().unwrap().0, reordered);

        let mut truncated = reordered.clone();
        truncated.channels[0].messages.truncate(2);
        database
            .apply_update(state(&reordered), state(&truncated), &[], &[], None)
            .unwrap();
        assert_eq!(database.read_snapshot().unwrap().0, truncated);

        let mut duplicate = truncated.clone();
        duplicate.channels[0]
            .messages
            .push(channel_message("b", "duplicate", 4));
        assert!(
            database
                .apply_update(state(&truncated), state(&duplicate), &[], &[], None)
                .is_err()
        );
        assert_eq!(database.read_snapshot().unwrap().0, truncated);

        let mut deleted = truncated.clone();
        deleted.channels.clear();
        database
            .apply_update(state(&truncated), state(&deleted), &[], &[], None)
            .unwrap();
        assert_eq!(database.read_snapshot().unwrap().0, deleted);

        let mut recreated = deleted.clone();
        recreated.channels = vec![channel(
            "coordination",
            vec![channel_message("fresh", "fresh only", 5)],
        )];
        database
            .apply_update(state(&deleted), state(&recreated), &[], &[], None)
            .unwrap();
        assert_eq!(database.read_snapshot().unwrap().0, recreated);
        drop(database);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn duplicate_input_rolls_back_the_whole_transaction() {
        let (directory, path) = temp_path("duplicate");
        let database = Database::create(&path).unwrap();
        let mut before = default_snapshot();
        before.events = vec![event("one")].into();
        database.replace_all(state(&before), &[], None).unwrap();
        let mut invalid = before.clone();
        invalid.events.push(event("one"));
        assert!(
            database
                .apply_update(state(&before), state(&invalid), &[], &[], None)
                .is_err()
        );
        assert_eq!(database.read_snapshot().unwrap().0, before);
        drop(database);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn duplicate_id_rename_rolls_back_and_random_history_edits_match_durable_order() {
        let (directory, path) = temp_path("history-parity");
        let database = Database::create(&path).unwrap();
        let mut committed = default_snapshot();
        committed.events = vec![event("seed-a"), event("seed-b")].into();
        database.replace_all(state(&committed), &[], None).unwrap();

        let mut duplicate = committed.clone();
        duplicate
            .events
            .update_by_id("seed-b", |row| Arc::make_mut(row).id = "seed-a".into())
            .unwrap();
        assert!(
            database
                .apply_update(state(&committed), state(&duplicate), &[], &[], None)
                .is_err()
        );
        assert_eq!(database.read_snapshot().unwrap().0, committed);
        assert_eq!(committed.events[1].id, "seed-b");

        let mut random = 0x51_7a_5eed_u64;
        let mut unique = 0_u64;
        for step in 0..120 {
            let before = committed.clone();
            let immutable_before = before.clone();
            let mut candidate = before.clone();
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
            match (random >> 32) % 6 {
                0 | 1 => {
                    unique += 1;
                    candidate.events.push(event(&format!("append-{unique}")));
                }
                2 if !candidate.events.is_empty() => {
                    let index = random as usize % candidate.events.len();
                    let mut row = candidate.events.get_mut_tracked(index).unwrap();
                    Arc::make_mut(&mut *row).detail = Arc::from(format!("updated-at-{step}"));
                }
                3 if !candidate.events.is_empty() => {
                    let index = random as usize % candidate.events.len();
                    let mut row = candidate.events.get_mut_tracked(index).unwrap();
                    Arc::make_mut(&mut *row).id = format!("renamed-{step}");
                }
                4 if !candidate.events.is_empty() => {
                    let new_len = random as usize % (candidate.events.len() + 1);
                    candidate.events.truncate(new_len);
                }
                5 if candidate.events.len() > 1 => {
                    let from = random as usize % candidate.events.len();
                    let mut to = (random.rotate_left(13) as usize) % candidate.events.len();
                    let row = candidate.events.remove(from);
                    if to > candidate.events.len() {
                        to = candidate.events.len();
                    }
                    candidate.events.insert(to, row);
                }
                _ => {}
            }
            database
                .apply_update(state(&before), state(&candidate), &[], &[], None)
                .unwrap_or_else(|error| panic!("durability mismatch at step {step}: {error}"));
            assert_eq!(
                database.read_snapshot().unwrap().0,
                candidate,
                "step {step}"
            );
            assert_eq!(
                before, immutable_before,
                "candidate mutation changed prior snapshot at step {step}"
            );
            committed = candidate;
        }
        drop(database);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn usage_removal_and_reorder_are_durable() {
        let (directory, path) = temp_path("usage");
        let database = Database::create(&path).unwrap();
        let snapshot = default_snapshot();
        let before = vec![usage("one"), usage("two")];
        let after = vec![usage("two")];
        database
            .replace_all(state(&snapshot), &before, None)
            .unwrap();
        database
            .apply_update(state(&snapshot), state(&snapshot), &before, &after, None)
            .unwrap();
        assert_eq!(database.read_snapshot().unwrap().3, after);
        drop(database);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn bad_schema_and_payload_are_rejected_without_reinitializing() {
        let (directory, path) = temp_path("strict");
        let database = Database::create(&path).unwrap();
        let snapshot = default_snapshot();
        database.replace_all(state(&snapshot), &[], None).unwrap();
        let unsupported_version = (SCHEMA_VERSION + 1).to_string();
        {
            let connection = database.lock().unwrap();
            connection
                .execute(
                    "UPDATE meta SET value=?1 WHERE key='schema_version'",
                    [&unsupported_version],
                )
                .unwrap();
        }
        drop(database);
        assert!(Database::open(&path).is_err());
        let raw = Connection::open(&path).unwrap();
        let version: String = raw
            .query_row(
                "SELECT value FROM meta WHERE key='schema_version'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(version, unsupported_version);
        drop(raw);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn wrong_application_id_and_malformed_payload_fail_closed() {
        let (directory, path) = temp_path("corrupt");
        let database = Database::create(&path).unwrap();
        let snapshot = default_snapshot();
        database.replace_all(state(&snapshot), &[], None).unwrap();
        {
            let connection = database.lock().unwrap();
            connection
                .execute(
                    "UPDATE entities SET payload='not-json' WHERE collection='hosts'",
                    [],
                )
                .unwrap();
        }
        assert!(database.read_snapshot().is_err());
        drop(database);

        let raw = Connection::open(&path).unwrap();
        raw.execute_batch("PRAGMA application_id=1234;").unwrap();
        drop(raw);
        assert!(Database::open(&path).is_err());
        let raw = Connection::open(&path).unwrap();
        let application_id: i64 = raw
            .query_row("PRAGMA application_id", [], |row| row.get(0))
            .unwrap();
        assert_eq!(application_id, 1234);
        drop(raw);
        fs::remove_dir_all(directory).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn database_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let (directory, path) = temp_path("permissions");
        let database = Database::create(&path).unwrap();
        let snapshot = default_snapshot();
        database.replace_all(state(&snapshot), &[], None).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        for suffix in ["-wal", "-shm"] {
            let sidecar = sidecar_path(&path, suffix);
            if sidecar.exists() {
                assert_eq!(
                    fs::metadata(sidecar).unwrap().permissions().mode() & 0o777,
                    0o600
                );
            }
        }
        drop(database);
        fs::remove_dir_all(directory).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn create_and_open_reject_symlinked_sidecars() {
        use std::os::unix::fs::symlink;

        let (directory, path) = temp_path("sidecar-link");
        let target = directory.join("target");
        fs::write(&target, "not a database").unwrap();
        let primary_link = directory.join("primary-link.sqlite3");
        symlink(&target, &primary_link).unwrap();
        assert!(Database::create(&primary_link).is_err());
        assert!(Database::open(&primary_link).is_err());

        let sidecar = sidecar_path(&path, "-wal");
        symlink(&target, &sidecar).unwrap();
        assert!(Database::create(&path).is_err());
        assert!(!path.exists());
        fs::remove_file(&sidecar).unwrap();

        let database = Database::create(&path).unwrap();
        drop(database);
        let sidecar = sidecar_path(&path, "-shm");
        if sidecar.exists() {
            fs::remove_file(&sidecar).unwrap();
        }
        symlink(&target, &sidecar).unwrap();
        assert!(Database::open(&path).is_err());
        fs::remove_dir_all(directory).unwrap();
    }
    #[test]
    fn work_log_primary_v2_migration_backup_and_rollback_rehearsal() {
        use std::os::unix::fs::OpenOptionsExt;
        let (directory,path)=temp_path("work-log-migration");
        let database=Database::create(&path).unwrap();
        let mut before=crate::model::default_snapshot();
        before.messages.push(history_message("durable-message","fixture-task","preserved source body"));
        database.replace_all(state(&before),&[],None).unwrap();
        {let connection=database.lock().unwrap();assert_eq!(connection.query_row("PRAGMA synchronous",[],|r|r.get::<_,i64>(0)).unwrap(),2);assert_eq!(connection.query_row("PRAGMA journal_mode",[],|r|r.get::<_,String>(0)).unwrap(),"wal");}
        drop(database);
        let c=Connection::open(&path).unwrap();
        c.execute_batch("UPDATE meta SET value='2' WHERE key='schema_version'; DROP TABLE work_log_meta; DROP TABLE work_log_outbox; DROP TABLE work_log_active; DROP TABLE work_log_context_active; DROP TABLE work_log_loss; DROP TABLE work_log_receipts;").unwrap();
        let backup=directory.join("pre-migration.sqlite3");
        std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&backup).unwrap();
        c.execute("VACUUM INTO ?1",[backup.to_str().unwrap()]).unwrap();
        drop(c);
        let migrated=Database::open(&path).unwrap();assert_eq!(migrated.read_snapshot().unwrap().0,before);
        assert_eq!(read_schema_version(&migrated.lock().unwrap()).unwrap(),3);
        migrated.integrity_check().unwrap();drop(migrated);
        // A rollback copy remains a complete older schema; opening the upgraded
        // database with an older binary is deliberately not promised as safe.
        let c=Connection::open(&backup).unwrap();assert_eq!(read_schema_version(&c).unwrap(),2);
        assert_eq!(c.query_row("PRAGMA integrity_check",[],|r|r.get::<_,String>(0)).unwrap(),"ok");
        assert_eq!(c.query_row("SELECT json_extract(payload,'$.text') FROM entities WHERE collection='messages' AND id='durable-message'",[],|r|r.get::<_,String>(0)).unwrap(),"preserved source body");
        c.execute_batch("CREATE TRIGGER fail_work_log_migration BEFORE UPDATE ON meta WHEN NEW.key='schema_version' BEGIN SELECT RAISE(ABORT,'fixture migration failure'); END;").unwrap();drop(c);
        assert!(Database::open(&backup).is_err());
        let c=Connection::open(&backup).unwrap();assert_eq!(read_schema_version(&c).unwrap(),2);
        assert_eq!(c.query_row("SELECT count(*) FROM sqlite_master WHERE name='work_log_outbox'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        drop(c);fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn task_position_index_is_created_on_init_and_reopen() {
        let (directory, path) = temp_path("task-pos-index");
        let database = Database::create(&path).unwrap();
        let has_index = |db: &Database| -> bool {
            let conn = db.lock().unwrap();
            conn.query_row(
                "SELECT count(*) FROM sqlite_master WHERE type='index' AND name='entities_collection_task_position'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .unwrap()
                == 1
        };
        assert!(has_index(&database));
        {
            let conn = database.lock().unwrap();
            conn.execute("DROP INDEX entities_collection_task_position", [])
                .unwrap();
        }
        assert!(!has_index(&database));
        drop(database);
        let reopened = Database::open(&path).unwrap();
        assert!(has_index(&reopened));
        drop(reopened);
        fs::remove_dir_all(directory).unwrap();
    }

}
