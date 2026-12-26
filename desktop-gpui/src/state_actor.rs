//! Single persistent background state actor owning `NativeState`,
//! `PublicationIndex`, and worker-side publication projections.
//!
//! All IPC delta reads, `NativeState` mutations (delta apply, full reset,
//! task/channel history page merges, hidden-pane trimming), and publication
//! preparation run sequentially on this single thread so the UI thread never
//! clones `NativeState` or `Snapshot` and same-revision history page merges
//! serialize cleanly in-place without local cache races.
use crate::{
    chat::connection_recovery,
    collaboration,
    notification_model::{self, NotificationProjection, PreparedNotifications},
    publication_scope::ShellInputs,
};
use monitter_gpui_desktop::{
    native_publication::{
        self, PageBoundary, PreparedChildTranscripts, PreparedPublication, PublicationChanges,
        PublicationIndex, PublicationQueue,
    },
    native_state::{ApplyResult, NativeState},
    session_picker::{self, PickerGroups},
};
use monitter_lib::experimental_desktop::{
    ChannelMessagesPage, DesktopService, TaskMessagesPage, UiDeltaResponse,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

const INACTIVE_MESSAGE_LIMIT: usize = 256;
const DEFAULT_RETRY_DELAYS_MS: [u64; 2] = [150, 450];

pub(crate) trait StateSource: Send + 'static {
    fn read_native_ui_changes(
        &self,
        revision: Option<&str>,
        message_task_ids: &[String],
    ) -> Result<UiDeltaResponse, String>;
}

impl StateSource for DesktopService {
    fn read_native_ui_changes(
        &self,
        revision: Option<&str>,
        message_task_ids: &[String],
    ) -> Result<UiDeltaResponse, String> {
        DesktopService::read_native_ui_changes(self, revision, message_task_ids)
    }
}

#[derive(Default, Clone, Debug)]
pub(crate) struct PublishContext {
    pub(crate) panes: HashSet<String>,
    pub(crate) visible: HashSet<String>,
    pub(crate) trim_tasks: HashSet<String>,
}

pub(crate) enum ActorCommand<S = DesktopService> {
    SetService(Option<S>),
    ImportBootstrap {
        state: NativeState,
        changes: PublicationChanges,
        context: PublishContext,
    },
    Refresh {
        force_reset: bool,
        message_task_ids: Vec<String>,
        context: PublishContext,
    },
    PublishNow {
        changes: Option<PublicationChanges>,
        context: PublishContext,
    },
    MergeTaskHistoryPage {
        task_id: String,
        page: Arc<Result<TaskMessagesPage, String>>,
        warmup: bool,
    },
    MergeChannelHistoryPage {
        channel_id: String,
        before: Option<String>,
        page: Arc<Result<ChannelMessagesPage, String>>,
        workspace_id: Option<String>,
    },
    Shutdown,
}

pub(crate) struct PublishedBundle {
    pub(crate) prepared: PreparedPublication,
    pub(crate) revision: Option<String>,
    pub(crate) changes: PublicationChanges,
    pub(crate) evicted: Vec<String>,
    pub(crate) notifications: PreparedNotifications,
    pub(crate) sessions: Option<PickerGroups>,
    pub(crate) shell_inputs: Arc<ShellInputs>,
    pub(crate) from_refresh: bool,
    pub(crate) full_reset: bool,
    pub(crate) mcp_presence: Option<BTreeMap<String, String>>,
    pub(crate) reset_rejected: bool,
}

pub(crate) enum ActorEvent {
    Published(PublishedBundle),
    PublicationFailed {
        error: String,
        from_refresh: bool,
        full_reset: bool,
        mcp_presence: Option<BTreeMap<String, String>>,
        revision: Option<String>,
        reset_rejected: bool,
    },
    PublishSkipped {
        from_refresh: bool,
        mcp_presence: Option<BTreeMap<String, String>>,
        revision: Option<String>,
        reset_rejected: bool,
    },
    RefreshUnchanged {
        mcp_presence: BTreeMap<String, String>,
        revision: Option<String>,
        reset_rejected: bool,
    },
    RefreshResetRejected {
        mcp_presence: Option<BTreeMap<String, String>>,
    },
    RefreshError {
        error: String,
        force_reset: bool,
        has_snapshot: bool,
    },
    TaskPageMerged {
        task_id: String,
        page: Arc<Result<TaskMessagesPage, String>>,
        warmup: bool,
        result: Result<Value, String>,
        revision: Option<String>,
    },
    ChannelPageMerged {
        channel_id: String,
        next_before_id: Option<String>,
        result: Result<Value, String>,
        revision: Option<String>,
        workspace_id: Option<String>,
    },
}

pub(crate) struct StateActorHandle<S: StateSource = DesktopService> {
    cmd_tx: Option<async_channel::Sender<ActorCommand<S>>>,
    initial_shell_inputs: Arc<ShellInputs>,
    retry_delays_ms: [u64; 2],
    pending_service: Option<Option<S>>,
}

impl<S: StateSource> StateActorHandle<S> {
    pub(crate) fn new(initial_shell_inputs: Arc<ShellInputs>) -> Self {
        Self::with_retry_delays(initial_shell_inputs, DEFAULT_RETRY_DELAYS_MS)
    }

    fn with_retry_delays(
        initial_shell_inputs: Arc<ShellInputs>,
        retry_delays_ms: [u64; 2],
    ) -> Self {
        Self {
            cmd_tx: None,
            initial_shell_inputs,
            retry_delays_ms,
            pending_service: None,
        }
    }

    /// Lazily spawn the single persistent background actor thread on first use.
    /// Returns `Some(event_rx)` the first time it starts, or `None` if already running.
    pub(crate) fn start(&mut self) -> Option<async_channel::Receiver<ActorEvent>> {
        if self.cmd_tx.is_some() {
            return None;
        }
        let (cmd_tx, cmd_rx) = async_channel::unbounded();
        let (event_tx, event_rx) = async_channel::unbounded();
        let actor = StateActor {
            service: self.pending_service.take().flatten(),
            native_state: NativeState::default(),
            publication_queue: PublicationQueue::default(),
            publication_index: None,
            collaboration_records: HashMap::new(),
            collaboration_transcripts: HashMap::new(),
            notification_projection: None,
            shell_inputs: self.initial_shell_inputs.clone(),
            retry_delays_ms: self.retry_delays_ms,
        };
        let spawned = std::thread::Builder::new()
            .name("monitter-state-actor".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || actor.run(cmd_rx, event_tx));
        if let Err(error) = spawned {
            eprintln!("[native-state-actor] failed to spawn worker thread: {error}");
            return None;
        }
        self.cmd_tx = Some(cmd_tx);
        Some(event_rx)
    }

    pub(crate) fn set_service(&mut self, service: Option<S>) {
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send_blocking(ActorCommand::SetService(service));
        } else {
            self.pending_service = Some(service);
        }
    }

    pub(crate) fn send(&self, cmd: ActorCommand<S>) -> bool {
        self.cmd_tx
            .as_ref()
            .is_some_and(|tx| tx.send_blocking(cmd).is_ok())
    }

    pub(crate) fn shutdown(&mut self) {
        if let Some(tx) = self.cmd_tx.take() {
            let _ = tx.send_blocking(ActorCommand::Shutdown);
        }
    }
}

impl<S: StateSource> Drop for StateActorHandle<S> {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct StateActor<S> {
    service: Option<S>,
    native_state: NativeState,
    publication_queue: PublicationQueue,
    publication_index: Option<Arc<PublicationIndex>>,
    collaboration_records: HashMap<String, Arc<Vec<Value>>>,
    collaboration_transcripts: HashMap<String, PreparedChildTranscripts>,
    notification_projection: Option<Arc<NotificationProjection>>,
    shell_inputs: Arc<ShellInputs>,
    retry_delays_ms: [u64; 2],
}

impl<S: StateSource> StateActor<S> {
    fn run(
        mut self,
        cmd_rx: async_channel::Receiver<ActorCommand<S>>,
        event_tx: async_channel::Sender<ActorEvent>,
    ) {
        while let Ok(cmd) = cmd_rx.recv_blocking() {
            match cmd {
                ActorCommand::Shutdown => break,
                ActorCommand::SetService(service) => {
                    self.service = service;
                }
                other => {
                    let event = self.handle_command(other);
                    if event_tx.send_blocking(event).is_err() {
                        break;
                    }
                }
            }
        }
    }

    fn handle_command(&mut self, cmd: ActorCommand<S>) -> ActorEvent {
        match cmd {
            ActorCommand::ImportBootstrap {
                state,
                changes,
                context,
            } => {
                let mcp_presence = state.mcp_presence.clone();
                self.native_state = state;
                self.publication_queue.enqueue(changes);
                self.run_publication(context, false, true, Some(mcp_presence), false)
            }
            ActorCommand::Refresh {
                force_reset,
                message_task_ids,
                context,
            } => self.handle_refresh(force_reset, &message_task_ids, context),
            ActorCommand::PublishNow { changes, context } => {
                if let Some(changes) = changes {
                    self.publication_queue.enqueue(changes);
                }
                self.run_publication(context, false, false, None, false)
            }
            ActorCommand::MergeTaskHistoryPage {
                task_id,
                page,
                warmup,
            } => self.handle_merge_task_page(task_id, page, warmup),
            ActorCommand::MergeChannelHistoryPage {
                channel_id,
                before,
                page,
                workspace_id,
            } => self.handle_merge_channel_page(channel_id, before, page, workspace_id),
            ActorCommand::SetService(_) | ActorCommand::Shutdown => unreachable!(),
        }
    }

    fn read_with_retries(
        &self,
        revision: Option<&str>,
        message_task_ids: &[String],
    ) -> Result<UiDeltaResponse, String> {
        let service = self
            .service
            .as_ref()
            .ok_or_else(|| "The experimental backend is not connected.".to_string())?;
        let mut result = service.read_native_ui_changes(revision, message_task_ids);
        for wait_ms in self.retry_delays_ms {
            if !result
                .as_ref()
                .err()
                .is_some_and(|error| connection_recovery::transient(error))
            {
                break;
            }
            if wait_ms > 0 {
                std::thread::sleep(Duration::from_millis(wait_ms));
            }
            result = service.read_native_ui_changes(revision, message_task_ids);
        }
        result
    }

    fn handle_refresh(
        &mut self,
        force_reset: bool,
        message_task_ids: &[String],
        context: PublishContext,
    ) -> ActorEvent {
        let revision = if force_reset {
            None
        } else {
            self.native_state.revision().map(str::to_owned)
        };
        let response = match self.read_with_retries(revision.as_deref(), message_task_ids) {
            Ok(response) => response,
            Err(error) => {
                return ActorEvent::RefreshError {
                    error,
                    force_reset,
                    has_snapshot: self.native_state.snapshot().is_some(),
                };
            }
        };
        // Reject a non-reset delta when an explicit full reset was requested
        // before mutating the owned cache.
        if force_reset && response.snapshot.is_none() && response.delta.is_some() {
            return ActorEvent::RefreshResetRejected {
                mcp_presence: Some(response.mcp_presence),
            };
        }
        match self.native_state.apply(response) {
            ApplyResult::Unchanged => {
                let mcp_presence = self.native_state.mcp_presence.clone();
                if self.publication_queue.resume_failed() {
                    self.run_publication(context, true, false, Some(mcp_presence), force_reset)
                } else {
                    ActorEvent::RefreshUnchanged {
                        mcp_presence,
                        revision: self.native_state.revision().map(str::to_owned),
                        reset_rejected: force_reset,
                    }
                }
            }
            ApplyResult::Gap => {
                if force_reset {
                    return ActorEvent::RefreshResetRejected { mcp_presence: None };
                }
                // Automatic bounded full-reset recovery on a delta gap.
                let retry_response = match self.read_with_retries(None, message_task_ids) {
                    Ok(response) => response,
                    Err(error) => {
                        return ActorEvent::RefreshError {
                            error,
                            force_reset: true,
                            has_snapshot: self.native_state.snapshot().is_some(),
                        };
                    }
                };
                if retry_response.snapshot.is_none() && retry_response.delta.is_some() {
                    return ActorEvent::RefreshResetRejected {
                        mcp_presence: Some(retry_response.mcp_presence),
                    };
                }
                match self.native_state.apply(retry_response) {
                    ApplyResult::FullReset(changes) => {
                        let mcp_presence = self.native_state.mcp_presence.clone();
                        self.publication_queue
                            .enqueue(PublicationChanges::from_changes(true, changes));
                        self.run_publication(context, true, true, Some(mcp_presence), false)
                    }
                    ApplyResult::Unchanged | ApplyResult::Delta(_) => {
                        ActorEvent::RefreshResetRejected {
                            mcp_presence: Some(self.native_state.mcp_presence.clone()),
                        }
                    }
                    ApplyResult::Gap => ActorEvent::RefreshResetRejected { mcp_presence: None },
                }
            }
            ApplyResult::FullReset(changes) => {
                let mcp_presence = self.native_state.mcp_presence.clone();
                self.publication_queue
                    .enqueue(PublicationChanges::from_changes(true, changes));
                self.run_publication(context, true, true, Some(mcp_presence), false)
            }
            ApplyResult::Delta(changes) => {
                let mcp_presence = self.native_state.mcp_presence.clone();
                self.publication_queue
                    .enqueue(PublicationChanges::from_changes(false, changes));
                self.run_publication(context, true, false, Some(mcp_presence), false)
            }
        }
    }

    fn handle_merge_task_page(
        &mut self,
        task_id: String,
        page: Arc<Result<TaskMessagesPage, String>>,
        warmup: bool,
    ) -> ActorEvent {
        let result = page.as_ref().clone().and_then(|page_data| {
            let value = serde_json::to_value(&page_data).map_err(|error| error.to_string())?;
            let revision = page_data.revision.clone();
            let next_before_id = page_data.next_before_id.clone();
            let change_set = self.native_state.merge_task_page(&task_id, page_data)?;
            let mut changes = PublicationChanges::from_changes(false, change_set);
            changes
                .task_page_boundaries
                .insert(task_id.clone(), PageBoundary::new(revision, next_before_id));
            self.publication_queue.enqueue(changes);
            Ok(value)
        });
        ActorEvent::TaskPageMerged {
            task_id,
            page,
            warmup,
            result,
            revision: self.native_state.revision().map(str::to_owned),
        }
    }

    fn handle_merge_channel_page(
        &mut self,
        channel_id: String,
        before: Option<String>,
        page: Arc<Result<ChannelMessagesPage, String>>,
        workspace_id: Option<String>,
    ) -> ActorEvent {
        let mut accepted_next = None;
        let result = page.as_ref().clone().and_then(|page_data| {
            if page_data.next_before_id.is_some() && page_data.next_before_id == before {
                return Err(
                    "Channel history returned a non-advancing cursor; refresh before retrying."
                        .into(),
                );
            }
            let next = page_data.next_before_id.clone();
            let revision = page_data.revision.clone();
            let value = serde_json::to_value(&page_data).map_err(|error| error.to_string())?;
            let change_set = self
                .native_state
                .merge_channel_page(&channel_id, page_data)?;
            let mut changes = PublicationChanges::from_changes(false, change_set);
            changes
                .channel_page_boundaries
                .insert(channel_id.clone(), PageBoundary::new(revision, next.clone()));
            self.publication_queue.enqueue(changes);
            accepted_next = next;
            Ok(value)
        });
        ActorEvent::ChannelPageMerged {
            channel_id,
            next_before_id: accepted_next,
            result,
            revision: self.native_state.revision().map(str::to_owned),
            workspace_id,
        }
    }

    fn run_publication(
        &mut self,
        context: PublishContext,
        from_refresh: bool,
        full_reset: bool,
        mcp_presence: Option<BTreeMap<String, String>>,
        reset_rejected: bool,
    ) -> ActorEvent {
        let revision = self.native_state.revision().map(str::to_owned);
        if self.native_state.snapshot().is_none() {
            return ActorEvent::PublishSkipped {
                from_refresh,
                mcp_presence,
                revision,
                reset_rejected,
            };
        }
        let Some((generation, mut changes)) = self.publication_queue.start() else {
            return ActorEvent::PublishSkipped {
                from_refresh,
                mcp_presence,
                revision,
                reset_rejected,
            };
        };
        changes.trim_tasks.extend(context.trim_tasks);
        let mut worker_changes = changes.clone();
        let mut evicted = Vec::new();
        for id in &worker_changes.trim_tasks {
            if self
                .native_state
                .trim_task_messages(id, INACTIVE_MESSAGE_LIMIT)
            {
                worker_changes.message_tasks.insert(id.clone());
                evicted.push(id.clone());
            }
        }
        let snapshot_arc = self
            .native_state
            .snapshot_arc()
            .expect("checked snapshot is present");
        let panes_for_records = context.panes.clone();
        let previous = self.publication_index.clone();
        let result = native_publication::prepare_visible_shared(
            snapshot_arc,
            context.panes,
            context.visible,
            &worker_changes,
            previous.clone(),
        );
        let _ = self.publication_queue.finish(generation, changes.clone());
        match result {
            Ok(mut prepared) => {
                for id in &panes_for_records {
                    let unchanged = prepared.transcript_context_unchanged_tasks.contains(id);
                    let items = if (!unchanged && prepared.sync_tasks.contains(id))
                        || !self.collaboration_records.contains_key(id)
                    {
                        Arc::new(collaboration::records(&prepared.snapshot, id))
                    } else {
                        self.collaboration_records[id].clone()
                    };
                    let transcripts = if (!unchanged && prepared.sync_tasks.contains(id))
                        || !self.collaboration_transcripts.contains_key(id)
                    {
                        collaboration::prepare_child_transcripts_indexed(
                            &prepared.snapshot,
                            &prepared.index,
                            &items,
                            self.collaboration_transcripts.get(id),
                        )
                    } else {
                        self.collaboration_transcripts[id].clone()
                    };
                    prepared.collaboration_records.insert(id.clone(), items);
                    prepared
                        .collaboration_transcripts
                        .insert(id.clone(), transcripts);
                }
                let notifications = notification_model::prepare_notifications(
                    &prepared.snapshot,
                    &prepared.index,
                    &prepared.message_updates,
                    &worker_changes,
                    self.notification_projection.as_deref(),
                );
                let sessions = previous
                    .as_ref()
                    .is_none_or(|prev| !prepared.index.picker_inputs_unchanged(prev))
                    .then(|| {
                        session_picker::build_entries_from_snapshot(&prepared.typed_snapshot, "")
                    });
                let next_shell_inputs =
                    ShellInputs::prepare_typed(&prepared.typed_snapshot, Some(&self.shell_inputs));
                let shell_inputs = if *self.shell_inputs == next_shell_inputs {
                    self.shell_inputs.clone()
                } else {
                    Arc::new(next_shell_inputs)
                };
                self.publication_index = Some(prepared.index.clone());
                self.collaboration_records = prepared.collaboration_records.clone();
                self.collaboration_transcripts = prepared.collaboration_transcripts.clone();
                self.notification_projection = Some(notifications.projection.clone());
                self.shell_inputs = shell_inputs.clone();
                for id in &evicted {
                    // A page can be accepted while its pane is hidden;
                    // eviction makes its older boundary unknown again.
                    changes.task_page_boundaries.remove(id);
                }
                ActorEvent::Published(PublishedBundle {
                    prepared,
                    revision,
                    changes,
                    evicted,
                    notifications,
                    sessions,
                    shell_inputs,
                    from_refresh,
                    full_reset,
                    mcp_presence,
                    reset_rejected,
                })
            }
            Err(error) => {
                self.publication_queue.fail(changes);
                ActorEvent::PublicationFailed {
                    error,
                    from_refresh,
                    full_reset,
                    mcp_presence,
                    revision,
                    reset_rejected,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use monitter_lib::{
        experimental_desktop::UiDelta,
        model::{Message, Snapshot, default_snapshot},
    };
    use std::collections::VecDeque;
    use std::sync::Mutex;

    struct MockSource {
        responses: Arc<Mutex<VecDeque<Result<UiDeltaResponse, String>>>>,
        calls: Arc<Mutex<Vec<Option<String>>>>,
    }

    impl MockSource {
        fn new(responses: Vec<Result<UiDeltaResponse, String>>) -> (Self, Arc<Mutex<Vec<Option<String>>>>) {
            let calls = Arc::new(Mutex::new(Vec::new()));
            (
                Self {
                    responses: Arc::new(Mutex::new(responses.into())),
                    calls: calls.clone(),
                },
                calls,
            )
        }
    }

    impl StateSource for MockSource {
        fn read_native_ui_changes(
            &self,
            revision: Option<&str>,
            _message_task_ids: &[String],
        ) -> Result<UiDeltaResponse, String> {
            self.calls.lock().unwrap().push(revision.map(str::to_owned));
            self.responses
                .lock()
                .unwrap()
                .pop_front()
                .expect("unexpected extra read_native_ui_changes call")
        }
    }

    fn task_snapshot(task_ids: &[&str]) -> Snapshot {
        let mut snapshot = default_snapshot();
        for id in task_ids {
            snapshot.tasks.push(
                serde_json::from_value(serde_json::json!({
                    "id": id,
                    "agentId": "agent-1",
                    "title": format!("Task {id}"),
                    "status": "running",
                    "createdAt": 1,
                    "updatedAt": 10,
                    "hostId": "host-1",
                    "cwd": "/tmp",
                    "provider": "codex",
                    "model": "default",
                    "sandbox": "read-only"
                }))
                .unwrap(),
            );
        }
        snapshot
    }

    fn message(id: &str, task_id: &str, created_at: i64, text: &str, streaming: bool) -> Message {
        Message {
            id: id.into(),
            task_id: task_id.into(),
            role: "assistant".into(),
            text: text.into(),
            created_at,
            stream_status: streaming.then(|| "streaming".into()),
            phase: None,
            response_metadata: None,
            external_mcp_sender_name: None,
            sender_agent_id: None,
            collaboration_id: None,
            attachments: Vec::new(),
        }
    }

    fn empty_delta(base: &Snapshot, from_revision: &str) -> UiDelta {
        let mut metadata = base.clone();
        metadata.messages.clear();
        metadata.subagent_transcripts.clear();
        UiDelta {
            from_revision: from_revision.into(),
            metadata: Some(metadata),
            metadata_patch: None,
            messages: Vec::new(),
            removed_message_ids: Vec::new(),
            retained_channel_ids: Vec::new(),
            channel_message_changes: Vec::new(),
            retained_subagent_transcript_ids: Vec::new(),
        }
    }

    #[test]
    fn gap_recovery_automatically_resets_and_publishes_full_state() {
        let initial = task_snapshot(&["a"]);
        let mut reset_snapshot = task_snapshot(&["a", "b"]);
        reset_snapshot.messages = vec![message("m1", "a", 10, "hello", false)].into();
        let bad_delta = empty_delta(&initial, "wrong:0");
        let (source, calls) = MockSource::new(vec![
            Ok(UiDeltaResponse {
                mcp_presence: Default::default(),
                revision: "e:1".into(),
                snapshot: Some(initial),
                delta: None,
            }),
            Ok(UiDeltaResponse {
                mcp_presence: Default::default(),
                revision: "e:2".into(),
                snapshot: None,
                delta: Some(bad_delta),
            }),
            Ok(UiDeltaResponse {
                mcp_presence: Default::default(),
                revision: "e:3".into(),
                snapshot: Some(reset_snapshot),
                delta: None,
            }),
        ]);

        let mut handle = StateActorHandle::with_retry_delays(Default::default(), [0, 0]);
        handle.set_service(Some(source));
        let rx = handle.start().expect("actor starts");
        let ctx = PublishContext {
            panes: HashSet::from(["a".into()]),
            visible: HashSet::from(["a".into()]),
            trim_tasks: HashSet::new(),
        };

        assert!(handle.send(ActorCommand::Refresh {
            force_reset: false,
            message_task_ids: vec!["a".into()],
            context: ctx.clone(),
        }));
        let ActorEvent::Published(first) = rx.recv_blocking().unwrap() else {
            panic!("expected initial Published event");
        };
        assert!(first.full_reset);
        assert_eq!(first.revision.as_deref(), Some("e:1"));

        assert!(handle.send(ActorCommand::Refresh {
            force_reset: false,
            message_task_ids: vec!["a".into()],
            context: ctx,
        }));
        let ActorEvent::Published(recovered) = rx.recv_blocking().unwrap() else {
            panic!("expected gap recovery Published event");
        };
        assert!(recovered.full_reset);
        assert_eq!(recovered.revision.as_deref(), Some("e:3"));
        assert_eq!(recovered.prepared.typed_snapshot.tasks.len(), 2);
        assert_eq!(
            *calls.lock().unwrap(),
            vec![None, Some("e:1".into()), None]
        );
        handle.shutdown();
    }

    #[test]
    fn page_merge_ordering_preserves_back_to_back_same_revision_pages() {
        let mut initial_state = NativeState::default();
        let ApplyResult::FullReset(changes) = initial_state.apply(UiDeltaResponse {
            mcp_presence: Default::default(),
            revision: "e:7".into(),
            snapshot: Some(task_snapshot(&["a", "b"])),
            delta: None,
        }) else {
            panic!("expected FullReset");
        };
        let mut handle: StateActorHandle<MockSource> =
            StateActorHandle::with_retry_delays(Default::default(), [0, 0]);
        let rx = handle.start().expect("actor starts");
        let ctx = PublishContext {
            panes: HashSet::from(["a".into(), "b".into()]),
            visible: HashSet::from(["a".into(), "b".into()]),
            trim_tasks: HashSet::new(),
        };
        assert!(handle.send(ActorCommand::ImportBootstrap {
            state: initial_state,
            changes: PublicationChanges::from_changes(true, changes),
            context: ctx.clone(),
        }));
        assert!(matches!(rx.recv_blocking().unwrap(), ActorEvent::Published(_)));

        // Queue two same-revision history page merges back-to-back, then publish once.
        assert!(handle.send(ActorCommand::MergeTaskHistoryPage {
            task_id: "a".into(),
            page: Arc::new(Ok(TaskMessagesPage {
                revision: "e:7".into(),
                messages: vec![message("older-a", "a", 1, "from a", false)],
                next_before_id: Some("older-a".into()),
            })),
            warmup: false,
        }));
        assert!(handle.send(ActorCommand::MergeTaskHistoryPage {
            task_id: "b".into(),
            page: Arc::new(Ok(TaskMessagesPage {
                revision: "e:7".into(),
                messages: vec![message("older-b", "b", 2, "from b", false)],
                next_before_id: None,
            })),
            warmup: false,
        }));
        assert!(handle.send(ActorCommand::PublishNow {
            changes: None,
            context: ctx,
        }));

        let ActorEvent::TaskPageMerged {
            task_id: first_id,
            result: first_res,
            ..
        } = rx.recv_blocking().unwrap()
        else {
            panic!("expected first TaskPageMerged");
        };
        assert_eq!(first_id, "a");
        assert!(first_res.is_ok());

        let ActorEvent::TaskPageMerged {
            task_id: second_id,
            result: second_res,
            ..
        } = rx.recv_blocking().unwrap()
        else {
            panic!("expected second TaskPageMerged");
        };
        assert_eq!(second_id, "b");
        assert!(second_res.is_ok());

        let ActorEvent::Published(bundle) = rx.recv_blocking().unwrap() else {
            panic!("expected coalesced Published bundle");
        };
        assert!(bundle.prepared.index.messages.get_by_id("older-a").unwrap().is_some());
        assert!(bundle.prepared.index.messages.get_by_id("older-b").unwrap().is_some());
        assert_eq!(
            bundle.changes.task_page_boundaries["a"].next_before_id.as_deref(),
            Some("older-a")
        );
        assert_eq!(
            bundle.changes.task_page_boundaries["b"].next_before_id,
            None
        );
        handle.shutdown();
    }

    #[test]
    fn streaming_body_only_delta_reuses_published_snapshot_and_shell_inputs() {
        let mut base = task_snapshot(&["a"]);
        base.messages = vec![message("m1", "a", 10, "chunk 1", true)].into();
        let mut delta = empty_delta(&base, "e:1");
        delta.messages = vec![message("m1", "a", 10, "chunk 1 + chunk 2", true)];
        let (source, _) = MockSource::new(vec![
            Ok(UiDeltaResponse {
                mcp_presence: Default::default(),
                revision: "e:1".into(),
                snapshot: Some(base),
                delta: None,
            }),
            Ok(UiDeltaResponse {
                mcp_presence: Default::default(),
                revision: "e:2".into(),
                snapshot: None,
                delta: Some(delta),
            }),
        ]);
        let mut handle = StateActorHandle::with_retry_delays(Default::default(), [0, 0]);
        handle.set_service(Some(source));
        let rx = handle.start().expect("actor starts");
        let ctx = PublishContext {
            panes: HashSet::from(["a".into()]),
            visible: HashSet::from(["a".into()]),
            trim_tasks: HashSet::new(),
        };
        assert!(handle.send(ActorCommand::Refresh {
            force_reset: false,
            message_task_ids: vec!["a".into()],
            context: ctx.clone(),
        }));
        let ActorEvent::Published(first) = rx.recv_blocking().unwrap() else {
            panic!("expected first Published");
        };
        assert!(first.sessions.is_some());

        assert!(handle.send(ActorCommand::Refresh {
            force_reset: false,
            message_task_ids: vec!["a".into()],
            context: ctx,
        }));
        let ActorEvent::Published(second) = rx.recv_blocking().unwrap() else {
            panic!("expected second Published");
        };
        assert!(second.prepared.body_only_tasks.contains("a"));
        assert!(Arc::ptr_eq(&first.prepared.snapshot, &second.prepared.snapshot));
        assert!(Arc::ptr_eq(&first.shell_inputs, &second.shell_inputs));
        assert!(second.sessions.is_none());
        assert_eq!(
            second.prepared.message_updates["a"][0]["text"],
            "chunk 1 + chunk 2"
        );
        handle.shutdown();
    }

    #[test]
    fn hidden_trim_evicts_messages_and_clears_task_page_boundary() {
        let mut snap = task_snapshot(&["a"]);
        snap.messages = (0..260)
            .map(|i| message(&format!("m{i:03}"), "a", i, "body", false))
            .collect();
        let mut initial_state = NativeState::default();
        let ApplyResult::FullReset(changes) = initial_state.apply(UiDeltaResponse {
            mcp_presence: Default::default(),
            revision: "e:1".into(),
            snapshot: Some(snap),
            delta: None,
        }) else {
            panic!("expected FullReset");
        };
        let mut handle: StateActorHandle<MockSource> =
            StateActorHandle::with_retry_delays(Default::default(), [0, 0]);
        let rx = handle.start().expect("actor starts");
        assert!(handle.send(ActorCommand::ImportBootstrap {
            state: initial_state,
            changes: PublicationChanges::from_changes(true, changes),
            context: PublishContext {
                panes: HashSet::from(["a".into()]),
                visible: HashSet::from(["a".into()]),
                trim_tasks: HashSet::new(),
            },
        }));
        assert!(matches!(rx.recv_blocking().unwrap(), ActorEvent::Published(_)));

        assert!(handle.send(ActorCommand::MergeTaskHistoryPage {
            task_id: "a".into(),
            page: Arc::new(Ok(TaskMessagesPage {
                revision: "e:1".into(),
                messages: vec![message("older", "a", -1, "older", false)],
                next_before_id: Some("older".into()),
            })),
            warmup: false,
        }));
        assert!(matches!(
            rx.recv_blocking().unwrap(),
            ActorEvent::TaskPageMerged { result: Ok(_), .. }
        ));

        assert!(handle.send(ActorCommand::PublishNow {
            changes: None,
            context: PublishContext {
                panes: HashSet::from(["a".into()]),
                visible: HashSet::new(),
                trim_tasks: HashSet::from(["a".into()]),
            },
        }));
        let ActorEvent::Published(bundle) = rx.recv_blocking().unwrap() else {
            panic!("expected Published after trim");
        };
        assert_eq!(bundle.evicted, vec!["a".to_string()]);
        assert!(!bundle.changes.task_page_boundaries.contains_key("a"));
        assert_eq!(
            bundle.prepared.index.messages.scope_indices("a").len(),
            INACTIVE_MESSAGE_LIMIT
        );
        handle.shutdown();
    }

    #[test]
    fn transient_error_retries_and_unchanged_skips_publication() {
        let transient = "Private IPC connection unavailable. Reconnect and try again.".to_string();
        let (source, calls) = MockSource::new(vec![
            Err(transient.clone()),
            Err(transient),
            Ok(UiDeltaResponse {
                mcp_presence: BTreeMap::from([("a".into(), "mcp".into())]),
                revision: "e:1".into(),
                snapshot: Some(task_snapshot(&["a"])),
                delta: None,
            }),
            Ok(UiDeltaResponse {
                mcp_presence: BTreeMap::from([("a".into(), "mcp".into())]),
                revision: "e:1".into(),
                snapshot: None,
                delta: None,
            }),
        ]);
        let mut handle = StateActorHandle::with_retry_delays(Default::default(), [0, 0]);
        handle.set_service(Some(source));
        let rx = handle.start().expect("actor starts");
        assert!(handle.send(ActorCommand::Refresh {
            force_reset: false,
            message_task_ids: Vec::new(),
            context: PublishContext::default(),
        }));
        let ActorEvent::Published(first) = rx.recv_blocking().unwrap() else {
            panic!("expected Published after transient retries");
        };
        assert_eq!(first.revision.as_deref(), Some("e:1"));
        assert_eq!(first.mcp_presence.as_ref().unwrap().get("a").map(String::as_str), Some("mcp"));
        assert_eq!(calls.lock().unwrap().len(), 3);

        assert!(handle.send(ActorCommand::Refresh {
            force_reset: false,
            message_task_ids: Vec::new(),
            context: PublishContext::default(),
        }));
        let ActorEvent::RefreshUnchanged {
            revision,
            reset_rejected,
            ..
        } = rx.recv_blocking().unwrap()
        else {
            panic!("expected RefreshUnchanged");
        };
        assert_eq!(revision.as_deref(), Some("e:1"));
        assert!(!reset_rejected);
        handle.shutdown();
    }
}
