//! One retained native chat entity per real backend task. No route singleton.
use super::*;
use crate::design::{radius, space, ui_scaled_px as px};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui_kit::Animation;
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable, Size, WindowExt as _};
use std::{sync::Arc, time::Duration};
#[path = "agent_exchange.rs"]
pub(crate) mod agent_exchange;
#[path = "chat_attachments.rs"]
pub(crate) mod attachments;
#[path = "chat_copy_feedback.rs"]
mod copy_feedback;
#[path = "local_feedback.rs"]
pub(crate) mod feedback;
#[path = "message_attachments.rs"]
mod message_attachments;
#[path = "message_presentation.rs"]
mod message_presentation;
#[cfg(all(test, feature = "visual-export", feature = "performance-profiling"))]
#[path = "message_presentation_tests.rs"]
mod message_presentation_tests;
#[path = "quota_resume.rs"]
mod quota_resume;
#[path = "system_divider.rs"]
mod system_divider;
use attachments::{AttachmentScope, ChatAttachments};
// The cached composer has no private draft baseline. First hydration must
// preserve an unseen saved draft as well as text entered while connecting.
// Do not truncate: persistence validation can report an oversized recovery.
pub(crate) fn merge_startup_draft(saved: &str, local: &str) -> String {
    if saved.is_empty() {
        local.to_owned()
    } else if local.is_empty() || saved == local {
        saved.to_owned()
    } else {
        format!("{saved}\n\n{local}")
    }
}
#[path = "run_activity.rs"]
pub(crate) mod run_activity;
use super::transcript::TimelineRow;
#[path = "composer_autohide_preference.rs"]
pub(crate) mod composer_autohide_preference;
#[path = "composer_buttons_preference.rs"]
pub(crate) mod composer_buttons_preference;
#[path = "chat_keyboard_scroll.rs"]
mod keyboard_scroll;
#[path = "chat_minimap.rs"]
mod minimap;
#[path = "transcript_minimap_preference.rs"]
pub(crate) mod minimap_preference;
#[path = "chat_transcript_view.rs"]
mod transcript_view;
#[path = "chat_watcher.rs"]
mod watcher;
pub(crate) use watcher::WatchViewport;
#[path = "chat_working_logo.rs"]
pub(crate) mod working_logo;
use transcript_view::{TranscriptGeometry, TranscriptPreparationKey, TranscriptViewport};
#[path = "chat_slash.rs"]
mod chat_slash;
#[path = "composer_format.rs"]
mod composer_format;
#[path = "connection_recovery.rs"]
pub(crate) mod connection_recovery;
#[path = "task_activity.rs"]
pub(crate) mod task_activity;
#[path = "chat_message_helpers.rs"]
pub(crate) mod chat_message_helpers;
pub(crate) use chat_message_helpers::*;

#[cfg(all(test, feature = "visual-export"))]
#[path = "composer_ack_tests.rs"]
mod composer_ack_tests;
#[cfg(all(test, feature = "visual-export", feature = "performance-profiling"))]
#[path = "user_question_tests.rs"]
mod user_question_tests;

#[cfg(all(test, feature = "visual-export"))]
#[path = "secondary_sidebar_restore_tests.rs"]
mod secondary_sidebar_restore_tests;

#[cfg(all(test, feature = "visual-export", feature = "performance-profiling"))]
#[path = "chat_link_tests.rs"]
mod chat_link_tests;
#[cfg(all(test, feature = "visual-export", feature = "performance-profiling"))]
#[path = "chat_scroll_chrome_tests.rs"]
mod chat_scroll_chrome_tests;

#[cfg(all(test, feature = "visual-export", feature = "performance-profiling"))]
#[path = "approval_modal_tests.rs"]
mod approval_modal_tests;
#[cfg(test)]
#[path = "chat_column_fixture_tests.rs"]
mod chat_column_fixture_tests;
#[cfg(all(test, feature = "visual-export", feature = "performance-profiling"))]
#[path = "chat_header_tests.rs"]
mod chat_header_tests;
#[cfg(all(test, feature = "visual-export", feature = "performance-profiling"))]
#[path = "chat_width_reflow_tests.rs"]
mod chat_width_reflow_tests;

#[cfg(any(test, feature = "performance-profiling"))]
static TRANSCRIPT_PREPARATIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
#[cfg(any(test, feature = "performance-profiling"))]
static TRANSCRIPT_PREPARED_ROWS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
#[cfg(any(test, feature = "performance-profiling"))]
static CHAT_CHROME_RENDERS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
#[cfg(any(test, feature = "performance-profiling"))]
static DETAIL_BODY_RENDERS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Parent chrome and inline detail bodies, independently of history preparation.
#[cfg(any(test, feature = "performance-profiling"))]
pub(crate) fn chrome_render_counts() -> (u64, u64) {
    use std::sync::atomic::Ordering::Relaxed;
    (
        CHAT_CHROME_RENDERS.load(Relaxed),
        DETAIL_BODY_RENDERS.load(Relaxed),
    )
}

/// Numeric diagnostics only; no draft, message, task or provider data.
#[cfg(any(test, feature = "performance-profiling"))]
pub(crate) fn transcript_preparation_counts() -> (u64, u64) {
    use std::sync::atomic::Ordering::Relaxed;
    (
        TRANSCRIPT_PREPARATIONS.load(Relaxed),
        TRANSCRIPT_PREPARED_ROWS.load(Relaxed),
    )
}

#[cfg(feature = "performance-profiling")]
pub(crate) fn transcript_preparation_reason_counts() -> Vec<(&'static str, u64)> {
    transcript_view::preparation_reason_counts()
}

/// Order: top-left, top-right, bottom-left, bottom-right. Joined edges
/// always stay square; the message tail uses the override only when set.
fn message_bubble_corners(
    joins_previous: bool,
    joins_next: bool,
    user: bool,
    card: Pixels,
    tail: Pixels,
) -> [Pixels; 4] {
    let square = gpui_kit::px(0.);
    let top = if joins_previous { square } else { card };
    let (left, right) = if joins_next {
        (square, square)
    } else if user {
        (card, tail)
    } else {
        (tail, card)
    };
    [top, top, left, right]
}

fn mix_rgb(base: u32, color: u32, amount: f32) -> u32 {
    let channel = |shift: u32| {
        let base = ((base >> shift) & 0xffu32) as f32;
        let color = ((color >> shift) & 0xffu32) as f32;
        (base * (1.0 - amount) + color * amount).round() as u32
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

/// Keep all chat-pane content on the same centered design-width column.
/// The header and the transcript viewport remain pane-wide; only their
/// content rows use this shared alignment boundary.
fn transcript_column(content: impl IntoElement) -> gpui_kit::AnyElement {
    div()
        .w_full()
        .min_w_0()
        // Only reserve overview breathing room when the minimap is enabled.
        .px(px(if minimap_preference::enabled() {
            5.
        } else {
            0.
        }))
        .flex()
        .justify_center()
        .child(
            div()
                .w_full()
                .max_w(px(design::CHAT_MAX_WIDTH))
                .min_w_0()
                .child(content),
        )
        .into_any_element()
}

/// Agent messages and activity marks keep equal gutters within the reading column.
fn agent_transcript_column(content: impl IntoElement) -> gpui_kit::AnyElement {
    transcript_column(div().w_full().min_w_0().px(px(10.)).child(content))
}


thread_local! {
    static AGENT_AVATAR_CACHE: std::cell::RefCell<(
        std::collections::HashMap<(u64, usize), Option<Arc<Image>>>,
        std::collections::VecDeque<(u64, usize)>,
    )> = std::cell::RefCell::new((std::collections::HashMap::new(), std::collections::VecDeque::new()));
}

pub(crate) fn agent_avatar(agent: &Value) -> Option<Arc<Image>> {
    let data = agent["avatar"].as_str()?;
    if data.len() > 3 * 1024 * 1024 {
        return None;
    }
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    data.hash(&mut hasher);
    let key = (hasher.finish(), data.len());
    if let Some(cached) = AGENT_AVATAR_CACHE.with(|cache| cache.borrow().0.get(&key).cloned()) {
        return cached;
    }
    let image = (|| {
        let (prefix, encoded) = data.split_once(',')?;
        let format = if prefix.eq_ignore_ascii_case("data:image/png;base64") {
            ImageFormat::Png
        } else if prefix.eq_ignore_ascii_case("data:image/jpeg;base64") {
            ImageFormat::Jpeg
        } else if prefix.eq_ignore_ascii_case("data:image/webp;base64") {
            ImageFormat::Webp
        } else {
            return None;
        };
        let bytes = STANDARD.decode(encoded).ok()?;
        let valid = match format {
            ImageFormat::Png => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            ImageFormat::Jpeg => bytes.starts_with(&[0xff, 0xd8, 0xff]),
            ImageFormat::Webp => {
                bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP"
            }
            _ => false,
        };
        valid.then(|| Arc::new(Image::from_bytes(format, bytes)))
    })();
    cache_avatar(key, image.clone());
    image
}

fn cache_avatar(key: (u64, usize), image: Option<Arc<Image>>) {
    const MAX_CACHED_AVATARS: usize = 32;
    AGENT_AVATAR_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        cache.0.insert(key, image);
        cache.1.retain(|existing| *existing != key);
        cache.1.push_back(key);
        while cache.1.len() > MAX_CACHED_AVATARS {
            if let Some(oldest) = cache.1.pop_front() {
                cache.0.remove(&oldest);
            }
        }
    });
}

/// Inter-block rhythm follows the same density ratio as composer spacing.
/// Normal doubles the former fixed 10-design-pixel transcript separator.
fn transcript_block_gap(settings: &Value) -> f32 {
    match field(settings, "interfaceDensity").as_str() {
        "tight" => space::INSET,
        "spacious" => space::SECTION * 2.,
        _ => space::SECTION,
    }
}

fn date_separator(label: &str, palette: design::Palette) -> gpui_kit::AnyElement {
    div()
        .w_full()
        .my_1()
        .flex()
        .items_center()
        .gap_2()
        .child(div().h(px(1.)).flex_1().bg(rgb(palette.line)))
        .child(
            div()
                .text_size(px(10.))
                .font_family(design::FONT_MONO)
                .text_color(rgb(palette.muted))
                .child(label.to_uppercase()),
        )
        .child(div().h(px(1.)).flex_1().bg(rgb(palette.line)))
        .into_any_element()
}

fn approval_history_label(
    approval: &transcript::ApprovalRow,
    is_input: bool,
    decision: &str,
) -> String {
    let summary = approval.summary.trim();
    let normalized_summary: String = summary
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    let structured = serde_json::from_str::<Value>(summary).is_ok()
        || (summary.starts_with('{') && summary.ends_with('}'))
        || [
            "agentthreadid",
            "receiverthreadids",
            "connectorpermissionmetadata",
            "permissionmetadata",
        ]
        .iter()
        .any(|field| normalized_summary.contains(field));
    let subject = if structured {
        String::new()
    } else {
        let candidate = if summary.is_empty() {
            approval.tool.trim()
        } else {
            summary
        };
        candidate
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(100)
            .collect::<String>()
            .trim_end()
            .trim_end_matches(['?', '。'])
            .to_owned()
    };
    let subject = subject.strip_prefix("allow ").unwrap_or(&subject).trim();
    let label = match approval.status.as_str() {
        "approved" if is_input => "Submitted input",
        "approved" if approval.rule_id.is_some() => "Approved by saved rule",
        "approved" if decision == "approve_session" => "Approved for this session",
        "approved" if decision == "approve_always" => "Always approved",
        "approved" => "Approved",
        "denied" => "Denied",
        "expired" => "Approval expired",
        _ => "Approval unavailable",
    };
    if subject.is_empty() {
        label.to_owned()
    } else {
        format!("{label} for {subject}")
    }
}

pub(crate) fn open_markdown_link(owner: Option<WeakEntity<ChatPane>>, link: &str, cx: &mut App) {
    if let Some(owner) = owner {
        let link = link.to_owned();
        // Links live in retained child views. Dispatch after their event has
        // finished so updating an ancestor cannot silently lose the click.
        cx.defer(move |cx| {
            if owner
                .update(cx, |pane, cx| {
                    cx.emit(ChatEvent::OpenBrowser {
                        url: link.clone(),
                        task_id: pane.task_id(),
                    })
                })
                .is_err()
            {
                cx.open_url(&link);
            }
        });
        return;
    }
    cx.open_url(link);
}

const FINAL_ANSWER_GREEN: u32 = 0x4f9d69;
/// Finished plain-text replies keep their retained body only while they are the
/// newest few; older ones fall back to the ordinary transcript markdown path.
const MAX_RETAINED_FINISHED_STREAMS: usize = 4;
/// Upper bound on minimap hover-preview attachment snapshot entities.
const MAX_PREVIEW_ATTACHMENT_ROWS: usize = 16;

#[derive(Clone)]
pub enum ChatEvent {
    OpenBrowser {
        url: String,
        task_id: String,
    },
    Refresh,
    Archived(String),
    DraftChanged {
        task_id: String,
        text: String,
    },
    AttachmentDraftChanged {
        task_id: String,
        state: monitter_lib::experimental_desktop::NativeAttachmentDraft,
    },
    HistoryPage {
        task_id: String,
        page: Result<TaskMessagesPage, String>,
    },
    SnapshotUpdated(Value),
    Settings(String),
    Git(String),
    OpenTask(String),
    DelegateTask(String),
    Terminal {
        task_id: String,
        command: Option<String>,
    },
    Focused(String),
    SecondarySidebarChanged {
        task_id: String,
        state: NativeChatPanePreferences,
    },
}
struct DeferredChatPublication {
    task_id: String,
    snapshot: Rc<Value>,
    revision: Option<String>,
    records: std::sync::Arc<Vec<Value>>,
    child_transcripts: monitter_gpui_desktop::native_publication::PreparedChildTranscripts,
    context_unchanged: bool,
    history: Option<Vec<Value>>,
    history_source: Option<Arc<monitter_gpui_desktop::native_publication::PublicationIndex>>,
    body_patches: Option<Vec<Value>>,
    history_dirty: bool,
    reset: bool,
    boundary: Option<Option<String>>,
}
#[cfg(all(test, feature = "performance-profiling"))]
#[path = "hidden_publication_tests.rs"]
mod hidden_publication_tests;

struct CommandAcceptance {
    command: &'static str,
    resolved_request: Option<String>,
    sent_attachments: Option<Vec<String>>,
    sent: Option<(String, String)>,
}
#[path = "stop_requests.rs"]
mod stop_requests;
fn command_wire_name(command: &'static str) -> &'static str {
    if command == "send_message" {
        "send_message_fast"
    } else {
        command
    }
}

struct ExpandedSystemPrompt {
    message_id: String,
    resume_tail: bool,
}

pub struct ChatPane {
    dock_group: Option<WeakEntity<gpui_kit::component::dock::TabGroup>>,
    #[cfg(feature = "performance-profiling")]
    performance_fixture: bool,
    pub(super) service: Option<DesktopService>,
    pub(super) snapshot: Rc<Value>,
    composed_palette: Option<design::Palette>,
    pub(super) revision: Option<String>,
    pub(super) selected: Option<String>,
    pub(super) composer: Entity<TextareaState>,
    composer_git: Entity<crate::composer_git::ComposerGitStrip>,
    _composer_git_change: Subscription,
    pub(super) composer_footer: Entity<crate::composer_footer::ComposerFooterPane>,
    composer_context_bar: Entity<crate::composer_footer::ComposerContextBar>,
    _composer_footer_change: Subscription,
    voice: Entity<crate::chat_voice::VoiceComposer>,
    _voice_change: Subscription,
    conversation: Entity<crate::chat_conversation::ChatConversation>,
    _conversation_change: Subscription,
    _details_change: Subscription,
    slash: Entity<crate::slash_palette::SlashPalette>,
    _slash_change: Subscription,
    slash_notice: Option<String>,
    slash_effect: Option<String>,
    project_picker: Entity<crate::task_project_picker::TaskProjectPicker>,
    _project_picker_change: Subscription,
    pub(super) error: Option<String>,
    pub(super) busy: bool,
    starting_turn: bool,
    watcher: watcher::WatcherState,
    stop_requests: stop_requests::StopRequests,
    activity_rows: HashMap<String, Entity<run_activity::RunActivityRow>>,
    activity_projection_source: Option<(Rc<im::Vector<transcript::ConversationItem>>, bool, bool)>,
    grouped_rows: HashMap<String, Entity<run_activity::RunActivityRow>>,
    message_attachment_rows: HashMap<String, Entity<message_attachments::MessageAttachments>>,
    message_action_focus: HashMap<String, FocusHandle>,
    copy_controls: HashMap<String, Entity<copy_feedback::CopyFeedback>>,
    cycle_summaries: HashMap<String, Option<Result<String, String>>>,
    #[cfg(test)]
    cycle_summary_requests: usize,
    streaming_bodies: HashMap<String, Entity<crate::streaming_message::StreamingMessage>>,
    streaming_bodies_initialized: bool,
    transcript_context_unchanged: bool,
    transcript_geometry: Rc<std::cell::Cell<TranscriptGeometry>>,
    deferred_publication: Option<DeferredChatPublication>,
    activity_refresh_pending: bool,
    #[cfg(test)]
    activity_context_refreshes: usize,
    #[cfg(test)]
    chrome_render_count: usize,
    pub(crate) decoration_bounds: crate::activity_sparkles::ChatDecorationBounds,
    task_actions: Option<Entity<crate::chat_task_actions::ChatTaskActionsPane>>,
    task_actions_subscription: Option<Subscription>,
    fork_dialog: Option<Entity<crate::fork_dialog::ForkDialogPane>>,
    fork_subscription: Option<Subscription>,
    pending_fork_open: Option<String>,
    pub(super) refreshing: bool,
    pub(super) clear_sent: Option<(String, String)>,
    pub(super) transcripts: HashMap<String, TranscriptState>,
    /// True after a current-revision latest page has been accepted, including
    /// an empty page that proves this task has no history yet.
    pub(super) latest_history_loaded: bool,
    /// Suppresses duplicate bootstrap reads while the page result is in flight.
    pub(super) latest_history_inflight: bool,
    /// IDs owned only by the bounded startup presentation, never NativeState.
    pub(super) startup_seed_ids: HashSet<String>,
    /// A workspace-wide background preload owns the current latest-history
    /// request for this pane. Visibility must not start a duplicate IPC read.
    pub(super) history_warmup_pending: bool,
    /// Full resets clear TranscriptState.loading, so keep request ownership
    /// separately until the corresponding HistoryPage event arrives.
    pub(super) history_page_inflight: bool,
    pub(super) dock_visible: bool,
    pub(super) answers: HashMap<(String, String), Entity<InputState>>,
    pub(super) form_choices: HashMap<(String, String), Value>,
    pub(super) question_choices: HashMap<(String, String), Vec<String>>,
    pub(super) resolved_user_questions: HashSet<String>,
    pub(super) user_question_focus_id: Option<String>,
    pub(super) user_question_focus: FocusHandle,
    #[cfg(test)]
    pub(super) user_question_commands: Vec<(&'static str, Value)>,
    pub(super) queue_edit: Option<String>,
    pub(super) queue_editor: Entity<TextareaState>,
    typography: Option<String>,
    transcript_block_spacing: Option<f32>,
    composer_scroll_distance: Pixels,
    scroll_event_generation: Rc<std::cell::Cell<u64>>,
    bottom_jump: Option<crate::composer_scroll::BottomJump>,
    bottom_button_exit: Option<crate::composer_scroll::BottomButtonExit>,
    chat_family: SharedString,
    focus: FocusHandle,
    voice_window_subscriptions: [Subscription; 2],
    #[cfg(all(test, feature = "visual-export"))]
    voice_ptt_release_count: usize,
    _queue_change: Subscription,
    _composer_change: Subscription,
    draft_touched: bool,
    attachments: Entity<ChatAttachments>,
    _attachment_change: Subscription,
    activity: Entity<task_activity::TaskActivityPane>,
    computer_bubble: Entity<task_activity::ComputerUseBubble>,
    pub(crate) working_bubble: Entity<task_activity::working_bubble::WorkingBubble>,
    _working_bubble_change: Subscription,
    _activity_change: Subscription,
    companion: Entity<crate::collaboration::SubagentPane>,
    agent_graph: Entity<crate::agent_graph::AgentGraph>,
    agent_graph_visible: bool,
    _companion_events: Subscription,
    _agent_graph_events: Subscription,
    companion_status_bar_available: bool,
    visor: Entity<crate::collaboration::SubagentVisor>,
    companion_visible: bool,
    companion_saved_visible: bool,
    companion_programmatic_resizes: usize,
    header_controls_hovered: bool,
    header_logo_hosted: Rc<std::cell::Cell<bool>>,
    header_provider_logo_content: Rc<std::cell::RefCell<working_logo::WorkingLogoContent>>,
    pub(crate) header_provider_logo: Entity<working_logo::WorkingLogo>,
    pane_width_design: f32,
    pane_height_design: f32,
    compact_detail: bool,
    detail_motion: crate::companion_sidebar::RailMotion,
    detail_motion_settle_pending: bool,
    detail_animation_frame: bool,
    detail_transcript_cache: Option<Entity<StableTranscriptList>>,
    transcript_viewport: Option<Entity<TranscriptViewport>>,
    transcript_preparation_key: Option<TranscriptPreparationKey>,
    detail_tab: crate::companion_sidebar::DetailTab,
    detail_tabs_motion: Rc<std::cell::RefCell<crate::sidebar_tabs_motion::SidebarTabsMotion>>,
    detail_focus: [FocusHandle; 5],
    details: Entity<crate::pane_details::PaneDetails>,
    events: Entity<crate::pane_events::PaneEvents>,
    _events_change: Subscription,
    approvals: Entity<crate::pane_approvals::PaneApprovals>,
    approval_popup_id: Option<String>,
    pub(super) interaction_request_id: Option<String>,
    pub(super) mcp_approval_supported: bool,
    pub(crate) approval_popup_open: bool,
    approval_focus: FocusHandle,
    pub(super) approval_details_expanded: bool,
    expanded_system_prompt: Rc<std::cell::RefCell<Option<ExpandedSystemPrompt>>>,
    response_details_expanded: Rc<std::cell::RefCell<HashSet<String>>>,
    peer_details_expanded: Rc<std::cell::RefCell<HashSet<String>>>,
    companion_context: (Option<String>, String),
    companion_width: f32,
    companion_scale: u16,
    companion_resize: Entity<ResizableState>,
    _companion_resize_change: Subscription,
    _companion_change: Subscription,
}
impl EventEmitter<ChatEvent> for ChatPane {}
impl Focusable for ChatPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl ChatPane {
    pub fn new(
        task_id: String,
        service: DesktopService,
        snapshot: Rc<Value>,
        revision: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_global::<composer_autohide_preference::Selection>(|_, cx| cx.notify())
            .detach();
        cx.observe_global::<composer_buttons_preference::Selection>(|_, cx| cx.notify())
            .detach();
        cx.observe_global::<minimap_preference::Selection>(|pane, cx| {
            let enabled = cx
                .try_global::<minimap_preference::Selection>()
                .is_some_and(|selection| selection.enabled);
            if pane
                .transcript_preparation_key
                .as_ref()
                .is_some_and(|key| key.minimap_enabled == enabled)
            {
                return;
            }
            pane.transcript_preparation_key = None;
            if !enabled {
                if let Some(viewport) = &pane.transcript_viewport {
                    viewport.update(cx, |view, cx| view.disable_minimap(cx));
                }
            }
            cx.notify();
        })
        .detach();
        // A GUI-only update can reconnect to an older resident backend.
        // Probe capabilities without interrupting any resident agent.
        if service.workspace_commands_ready() {
            Self::probe_approval_capabilities(service.clone(), cx);
        }
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 12)
                .placeholder("Message this agent…")
        });
        let slash = cx.new(|cx| {
            let mut palette = crate::slash_palette::SlashPalette::new(service.clone());
            palette.set_context(
                &snapshot,
                revision.as_deref().unwrap_or(""),
                task_id.clone(),
                cx,
            );
            palette
        });
        let slash_change =
            cx.subscribe_in(&slash, window, |pane, _, event, window, cx| match event {
                crate::slash_palette::SlashPaletteEvent::Selected { item, input } => {
                    pane.handle_slash(item.clone(), input.clone(), false, window, cx);
                }
                crate::slash_palette::SlashPaletteEvent::Submit { item, input } => {
                    pane.handle_slash(item.clone(), input.clone(), true, window, cx);
                }
            });
        let project_picker = cx.new(|_| {
            crate::task_project_picker::TaskProjectPicker::new(
                service.clone(),
                settings::palette(&snapshot["settings"], window.appearance()),
            )
        });
        let project_picker_change = cx.subscribe_in(
            &project_picker,
            window,
            |pane, _, event, window, cx| match event {
                crate::task_project_picker::TaskProjectPickerEvent::RefreshRequired { task_id } => {
                    pane.refresh(cx);
                    if pane.task_id() == *task_id {
                        window.close_dialog(cx);
                    }
                }
                crate::task_project_picker::TaskProjectPickerEvent::Dismissed { task_id } => {
                    if pane.task_id() == *task_id {
                        window.close_dialog(cx);
                    }
                }
            },
        );
        let voice = cx.new(|cx| crate::chat_voice::VoiceComposer::new(service.clone(), cx));
        voice.update(cx, |voice, cx| {
            voice.set_context(task_id.clone(), String::new(), cx)
        });
        let voice_change =
            cx.subscribe_in(&voice, window, |pane, _, event, window, cx| match event {
                crate::chat_voice::VoiceComposerEvent::StatusChanged => cx.notify(),
                crate::chat_voice::VoiceComposerEvent::TranscriptReady {
                    task_id,
                    draft,
                    text,
                } => {
                    if pane.task_id() != *task_id {
                        return;
                    }
                    let current = pane.composer.read(cx).value().to_string();
                    let composing = pane.composer.update(cx, |input, cx| {
                        EntityInputHandler::marked_text_range(input, window, cx).is_some()
                    });
                    if current != *draft || composing {
                        window.push_notification(
                            gpui_kit::component::notification::Notification::warning(
                                "Voice transcript was not inserted because the draft changed.",
                            ),
                            cx,
                        );
                        cx.notify();
                        return;
                    }
                    let inserted = if draft.is_empty() || draft.ends_with('\n') {
                        format!("{draft}{text}")
                    } else {
                        format!("{draft}\n{text}")
                    };
                    pane.composer.update(cx, |input, cx| {
                        input.set_value(inserted.clone(), window, cx)
                    });
                    pane.voice.update(cx, |voice, cx| {
                        voice.set_context(task_id.clone(), inserted.clone(), cx)
                    });
                    pane.slash
                        .update(cx, |slash, cx| slash.set_input(inserted.clone(), cx));
                    cx.emit(ChatEvent::DraftChanged {
                        task_id: task_id.clone(),
                        text: inserted,
                    });
                    cx.notify();
                }
            });
        let conversation = cx.new(|_| {
            crate::chat_conversation::ChatConversation::new(service.clone(), task_id.clone())
        });
        let conversation_change =
            cx.subscribe_in(&conversation, window, |pane, _, event, window, cx| {
                use crate::chat_conversation::ConversationEvent;
                match event {
                    ConversationEvent::Starting => {
                        pane.voice.update(cx, |voice, cx| voice.cancel(cx));
                        pane.restore_watch_mode(false, cx);
                        pane.slash.update(cx, |slash, cx| {
                            slash.handle_action(crate::slash_palette::PaletteAction::Dismiss, cx);
                        });
                        window.focus(&pane.focus, cx);
                    }
                    ConversationEvent::ShowComposer => {
                        window.focus(&pane.composer.read(cx).focus_handle(cx), cx);
                        cx.notify();
                    }
                    ConversationEvent::Changed => cx.notify(),
                    ConversationEvent::RefreshRequired => pane.refresh(cx),
                    ConversationEvent::UseDraft { task_id, text } => {
                        if pane.task_id() != *task_id {
                            return;
                        }
                        let current = pane.composer.read(cx).value().to_string();
                        let value = if current.trim().is_empty() {
                            text.clone()
                        } else {
                            format!("{current}\n{text}")
                        };
                        pane.composer
                            .update(cx, |input, cx| input.set_value(value.clone(), window, cx));
                        pane.slash
                            .update(cx, |slash, cx| slash.set_input(value.clone(), cx));
                        pane.voice.update(cx, |voice, cx| {
                            voice.set_context(task_id.clone(), value.clone(), cx)
                        });
                        cx.emit(ChatEvent::DraftChanged {
                            task_id: task_id.clone(),
                            text: value,
                        });
                        cx.notify();
                    }
                }
            });
        let composer_change = cx.subscribe(&composer, |pane, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let text = input.read(cx).value();
                let slash_was_open = pane.slash.read(cx).is_open();
                pane.slash
                    .update(cx, |slash, cx| slash.set_input(text.clone(), cx));
                let task_id = pane.task_id();
                pane.voice
                    .update(cx, |voice, cx| voice.set_context(task_id, text.clone(), cx));
                let chrome_changed = slash_was_open != pane.slash.read(cx).is_open()
                    || (!text.is_empty() && pane.slash_notice.is_some())
                    || pane.bottom_jump.is_some()
                    || pane.composer_scroll_distance != gpui_kit::px(0.);
                if !text.is_empty() {
                    pane.slash_notice = None;
                }
                pane.bottom_jump = None;
                pane.composer_scroll_distance = gpui_kit::px(0.);
                pane.draft_touched = true;
                cx.emit(ChatEvent::DraftChanged {
                    task_id: pane.task_id(),
                    text: text.to_string(),
                });
                // The editor and slash palette own their paint notifications.
                // Typing only rebuilds pane chrome when it actually changes.
                if chrome_changed {
                    cx.notify();
                }
            }
        });
        let queue_editor = cx.new(|cx| TextareaState::new(window, cx));
        let subscription = cx.subscribe(&queue_editor, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        // A newly opened pane must show the already-loaded cache immediately;
        // it may not receive another committed change for an idle conversation.
        let mut transcript = TranscriptState::default();
        transcript.reconcile(
            rows(&snapshot, "messages")
                .into_iter()
                .filter(|message| field(message, "taskId") == task_id)
                .collect(),
            true,
        );
        transcript.reconcile_activities(
            rows(&snapshot, "events")
                .into_iter()
                .filter(|event| {
                    field(event, "taskId") == task_id
                        && visible_chat_activity(event, &snapshot["settings"])
                })
                .collect(),
            true,
        );
        let known_messages = transcript.messages.iter().cloned().collect::<Vec<_>>();
        let transcripts = HashMap::from([(task_id.clone(), transcript)]);
        let scope = Self::attachment_scope(&snapshot, &task_id);
        let attachments = cx.new(|_| ChatAttachments::new(service.clone(), task_id.clone(), scope));
        let attachment_change = cx.subscribe(
            &attachments,
            |pane, _, _: &attachments::AttachmentEvent, cx| {
                let state = pane.attachments.read(cx).persistence_snapshot();
                cx.emit(ChatEvent::AttachmentDraftChanged {
                    task_id: pane.task_id(),
                    state,
                });
                cx.notify();
            },
        );
        let decoration_bounds = crate::activity_sparkles::ChatDecorationBounds::default();
        let working_palette = design::palette(&snapshot["settings"], window.appearance());
        let working_bubble = cx.new(|_| {
            task_activity::working_bubble::WorkingBubble::new(
                decoration_bounds.working_anchor.clone(),
                decoration_bounds.chat_column.clone(),
                working_palette,
            )
        });
        let working_bubble_change = cx.subscribe(
            &working_bubble,
            |view, _, _: &task_activity::working_bubble::WorkingBubbleEvent, cx| {
                if let Some(id) = view.selected.clone() {
                    view.command("cancel_task", json!({"taskId": id}), cx);
                }
            },
        );
        let header_provider_logo_content = Rc::new(std::cell::RefCell::new(
            working_logo::WorkingLogoContent::default(),
        ));
        let header_provider_logo = cx.new(|_| {
            working_logo::WorkingLogo::new(
                header_provider_logo_content.clone(),
                decoration_bounds.header_logo.clone(),
                decoration_bounds.header.clone(),
            )
        });
        let activity = cx.new(|cx| task_activity::TaskActivityPane::new(service.clone(), cx));
        activity.update(cx, |view, cx| view.set_context(&snapshot, &task_id, cx));
        let computer_bubble =
            cx.new(|cx| task_activity::ComputerUseBubble::new(activity.clone(), cx));
        let activity_change = cx.subscribe(
            &activity,
            |view, _, _: &task_activity::ActivityEvent, cx| view.refresh(cx),
        );
        let composer_git = cx.new(|cx| {
            crate::composer_git::ComposerGitStrip::new(
                service.clone(),
                &snapshot,
                revision.as_deref(),
                &task_id,
                window,
                cx,
            )
        });
        let composer_git_change = cx.subscribe(
            &composer_git,
            |_, _, event: &crate::composer_git::ComposerGitEvent, cx| match event {
                crate::composer_git::ComposerGitEvent::OpenGit { task_id } => {
                    cx.emit(ChatEvent::Git(task_id.clone()))
                }
            },
        );
        let composer_footer = cx.new(|cx| {
            crate::composer_footer::ComposerFooterPane::new(
                service.clone(),
                &snapshot,
                &task_id,
                window,
                cx,
            )
        });
        let composer_footer_change = cx.subscribe(
            &composer_footer,
            |_, _, event: &crate::composer_footer::ComposerFooterEvent, cx| match event {
                crate::composer_footer::ComposerFooterEvent::SnapshotUpdated {
                    snapshot, ..
                } => cx.emit(ChatEvent::SnapshotUpdated(snapshot.clone())),
            },
        );
        composer_footer.update(cx, |footer, cx| {
            footer.set_context_messages(known_messages, cx)
        });
        let composer_context_bar = cx.new(|cx| {
            crate::composer_footer::ComposerContextBar::new(
                composer_footer.clone(),
                working_palette,
                cx,
            )
        });
        let companion = cx.new(|cx| {
            crate::collaboration::SubagentPane::new(service.clone(), snapshot.clone(), window, cx)
        });
        companion.update(cx, |pane, cx| {
            pane.set_compact_header(true, cx);
            pane.set_context(snapshot.clone(), &task_id, cx);
        });
        // The child list and its visor occupy separate parts of this pane.
        // Child selection and asynchronous transcript reads invalidate both.
        let companion_status_bar_available = companion.read(cx).has_status_bar();
        let companion_change = cx.observe(&companion, |pane, companion, cx| {
            let available = companion.read(cx).has_status_bar();
            if pane.companion_status_bar_available != available {
                pane.companion_status_bar_available = available;
                cx.notify();
            } else if pane.agent_graph_visible || companion.read(cx).has_open_or_animating_drawer()
            {
                // A retained child's repaint alone does not invalidate the
                // enclosing NativePanel's cached chat layout. Reserve the
                // drawer's changing height on every open/close frame.
                cx.notify();
            }
        });
        let visor = cx.new(|cx| crate::collaboration::SubagentVisor::new(companion.clone(), cx));
        let agent_graph = cx.new(crate::agent_graph::AgentGraph::new);
        let companion_events =
            cx.subscribe_in(
                &companion,
                window,
                |pane, _, event, window, cx| match event {
                    crate::collaboration::SubagentPaneEvent::ShowGraph => {
                        if pane.agent_graph_visible {
                            pane.close_agent_graph(window, cx);
                            return;
                        }
                        pane.agent_graph_visible = true;
                        pane.companion.update(cx, |child, cx| {
                            child.dismiss_drawer(cx);
                        });
                        for body in pane.streaming_bodies.values() {
                            body.update(cx, |body, cx| body.set_visible(false, cx));
                        }
                        window.focus(&pane.focus, cx);
                        cx.notify();
                    }
                },
            );
        let agent_graph_events = cx.subscribe_in(
            &agent_graph,
            window,
            |pane, _, event, window, cx| match event {
                crate::agent_graph::AgentGraphEvent::BackToChat => {
                    pane.close_agent_graph(window, cx)
                }
            },
        );
        let details = cx.new(|cx| {
            crate::pane_details::PaneDetails::new(
                service.clone(),
                &snapshot,
                revision.as_deref(),
                &task_id,
                window,
                cx,
            )
        });
        let events = cx.new(|cx| {
            crate::pane_events::PaneEvents::new(service.clone(), snapshot.clone(), &task_id, cx)
        });
        let events_change = cx.observe(&events, |_, _, cx| cx.notify());
        let details_change = cx.subscribe(
            &details,
            |_, _, event: &crate::pane_details::PaneDetailsEvent, cx| match event {
                crate::pane_details::PaneDetailsEvent::OpenTask(id) => {
                    cx.emit(ChatEvent::OpenTask(id.clone()))
                }
                crate::pane_details::PaneDetailsEvent::DelegateTask(id) => {
                    cx.emit(ChatEvent::DelegateTask(id.clone()))
                }
            },
        );
        let approvals = cx.new(|cx| {
            crate::pane_approvals::PaneApprovals::new(
                service.clone(),
                &snapshot,
                task_id.clone(),
                window,
                cx,
            )
        });
        approvals.update(cx, |pane, cx| {
            pane.set_context(&snapshot, revision.as_deref(), task_id.clone(), cx)
        });
        let companion_resize = cx.new(|_| ResizableState::default());
        let companion_resize_change = cx.subscribe(&companion_resize, |pane, state, event, cx| {
            if matches!(event, ResizablePanelEvent::Resized) {
                if pane.companion_programmatic_resizes > 0 {
                    pane.companion_programmatic_resizes -= 1;
                    return;
                }
                if let Some(width) = state.read(cx).sizes().last() {
                    let width = *width / design::ui_px(1., pane.companion_scale);
                    if pane.pane_width_design >= COMPACT_DETAIL_BREAKPOINT
                        && width.is_finite()
                        && (260.0..=wide_detail_max_width(pane.pane_width_design)).contains(&width)
                    {
                        if (pane.companion_width - width).abs() >= 0.5 {
                            pane.companion_width = width;
                            pane.emit_secondary_sidebar_change(cx);
                            cx.notify();
                        }
                    }
                }
            }
        });
        let companion_context = (revision.clone(), task_id.clone());
        let weak_pane = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(65))
                    .await;
                let alive = weak_pane
                    .update(cx, |pane, cx| {
                        pane.composer_footer
                            .update(cx, |footer, cx| footer.tick_usage(cx));
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
        let focus = cx.focus_handle();
        let voice_window_subscriptions =
            Self::bind_voice_window_subscriptions(&focus, window, cx);
        Self {
            dock_group: None,
            #[cfg(feature = "performance-profiling")]
            performance_fixture: false,
            decoration_bounds,
            service: Some(service),
            snapshot,
            composed_palette: None,
            revision,
            selected: Some(task_id),
            composer,
            composer_git,
            _composer_git_change: composer_git_change,
            composer_footer,
            composer_context_bar,
            _composer_footer_change: composer_footer_change,
            voice,
            _voice_change: voice_change,
            conversation,
            _conversation_change: conversation_change,
            _details_change: details_change,
            slash,
            _slash_change: slash_change,
            slash_notice: None,
            slash_effect: None,
            project_picker,
            _project_picker_change: project_picker_change,
            error: None,
            busy: false,
            starting_turn: false,
            watcher: watcher::WatcherState::default(),
            stop_requests: Default::default(),
            activity_rows: HashMap::new(),
            activity_projection_source: None,
            grouped_rows: HashMap::new(),
            message_attachment_rows: HashMap::new(),
            message_action_focus: HashMap::new(),
            copy_controls: HashMap::new(),
            cycle_summaries: HashMap::new(),
            #[cfg(test)]
            cycle_summary_requests: 0,
            streaming_bodies: HashMap::new(),
            streaming_bodies_initialized: false,
            transcript_context_unchanged: false,
            transcript_geometry: Rc::new(std::cell::Cell::new(TranscriptGeometry::default())),
            deferred_publication: None,
            activity_refresh_pending: false,
            #[cfg(test)]
            activity_context_refreshes: 0,
            #[cfg(test)]
            chrome_render_count: 0,
            task_actions: None,
            task_actions_subscription: None,
            fork_dialog: None,
            fork_subscription: None,
            pending_fork_open: None,
            refreshing: false,
            clear_sent: None,
            transcripts,
            latest_history_loaded: false,
            latest_history_inflight: false,
            startup_seed_ids: HashSet::new(),
            history_warmup_pending: false,
            history_page_inflight: false,
            dock_visible: true,
            answers: HashMap::new(),
            form_choices: HashMap::new(),
            question_choices: HashMap::new(),
            resolved_user_questions: HashSet::new(),
            user_question_focus_id: None,
            user_question_focus: cx.focus_handle(),
            #[cfg(test)]
            user_question_commands: Vec::new(),
            queue_edit: None,
            queue_editor,
            typography: None,
            transcript_block_spacing: None,
            composer_scroll_distance: gpui_kit::px(0.),
            scroll_event_generation: Rc::new(std::cell::Cell::new(0)),
            bottom_jump: None,
            bottom_button_exit: None,
            chat_family: ".SystemUIFont".into(),
            focus,
            voice_window_subscriptions,
            #[cfg(all(test, feature = "visual-export"))]
            voice_ptt_release_count: 0,
            _queue_change: subscription,
            _composer_change: composer_change,
            draft_touched: false,
            attachments,
            _attachment_change: attachment_change,
            activity,
            computer_bubble,
            working_bubble,
            _working_bubble_change: working_bubble_change,
            _activity_change: activity_change,
            companion,
            agent_graph,
            agent_graph_visible: false,
            _companion_events: companion_events,
            _agent_graph_events: agent_graph_events,
            companion_status_bar_available,
            visor,
            companion_visible: true,
            companion_saved_visible: true,
            companion_programmatic_resizes: 0,
            header_controls_hovered: false,
            header_logo_hosted: Rc::new(std::cell::Cell::new(false)),
            header_provider_logo_content,
            header_provider_logo,
            pane_width_design: 0.0,
            pane_height_design: 0.0,
            compact_detail: false,
            detail_motion: Default::default(),
            detail_motion_settle_pending: true,
            detail_animation_frame: false,
            detail_transcript_cache: None,
            transcript_viewport: None,
            transcript_preparation_key: None,
            detail_tab: crate::companion_sidebar::DetailTab::Details,
            detail_tabs_motion: Default::default(),
            detail_focus: std::array::from_fn(|_| cx.focus_handle()),
            details,
            events,
            _events_change: events_change,
            approvals,
            approval_popup_id: None,
            interaction_request_id: None,
            mcp_approval_supported: false,
            approval_popup_open: false,
            approval_focus: cx.focus_handle(),
            approval_details_expanded: false,
            expanded_system_prompt: Rc::default(),
            response_details_expanded: Rc::new(std::cell::RefCell::new(HashSet::new())),
            peer_details_expanded: Rc::new(std::cell::RefCell::new(HashSet::new())),
            companion_context,
            companion_width: reference_detail_width(),
            companion_scale: design::interface_scale(),
            companion_resize,
            _companion_resize_change: companion_resize_change,
            _companion_change: companion_change,
        }
    }
    fn probe_approval_capabilities(service: DesktopService, cx: &mut Context<Self>) {
        let capability_service = service;
        let (capability_sender, capability_receiver) = futures::channel::oneshot::channel();
        let _ = std::thread::Builder::new()
            .name("monitter-approval-capabilities".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let supported = capability_service
                    .invoke("read_mcp_approval_support", json!({}))
                    .is_ok_and(|value| value["nativeScopes"] == true);
                let _ = capability_sender.send(supported);
            });
        cx.spawn(async move |pane, cx| {
            let supported = capability_receiver.await.unwrap_or(false);
            let _ = pane.update(cx, |pane, cx| {
                pane.mcp_approval_supported = supported;
                cx.notify();
            });
        })
        .detach();
    }
    /// A cached pane keeps the same composer, selection, and transcript while
    /// the shared facade becomes authoritative. No constructor or input reset.
    pub(crate) fn startup_service_ready(&mut self, cx: &mut Context<Self>) {
        let Some(service) = self
            .service
            .clone()
            .filter(DesktopService::workspace_commands_ready)
        else {
            return;
        };
        Self::probe_approval_capabilities(service, cx);
        self.attachments
            .update(cx, |attachments, cx| attachments.startup_service_ready(cx));
        self.composer_footer
            .update(cx, |footer, cx| footer.startup_service_ready(cx));
        self.composer_git
            .update(cx, |strip, cx| strip.startup_service_ready(cx));
        self.ensure_latest_history(cx);
        cx.notify();
    }
    #[cfg(feature = "performance-profiling")]
    pub(crate) fn performance_fixture(
        task_id: String,
        snapshot: Rc<Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut pane = Self::new(
            task_id.clone(),
            DesktopService::disconnected_for_ui_fixture(),
            snapshot,
            Some("synthetic-1".into()),
            window,
            cx,
        );
        pane.performance_fixture = true;
        // The detached child facade can never perform IPC, while the parent
        // does not expose send, microphone or filesystem actions at all.
        pane.service = None;
        pane.companion_visible = false;
        if let Some(state) = pane.transcripts.get_mut(&task_id) {
            state.boundary = transcript::HistoryBoundary::Complete;
        }
        pane
    }
    pub(super) fn is_performance_fixture(&self) -> bool {
        #[cfg(feature = "performance-profiling")]
        {
            self.performance_fixture
        }
        #[cfg(not(feature = "performance-profiling"))]
        {
            false
        }
    }
    #[cfg(feature = "performance-profiling")]
    pub(crate) fn advance_performance_stream(&mut self, text: &str, cx: &mut Context<Self>) {
        if !self.performance_fixture {
            return;
        }
        if let Some(body) = self.streaming_bodies.get("fixture-stream") {
            let message = json!({"id":"fixture-stream", "role":"assistant", "streamStatus":"streaming", "text":text});
            body.update(cx, |body, cx| {
                body.set_message(Rc::new(message), cx);
            });
        }
    }
    /// Keep native history requests current without invalidating an unchanged
    /// task context when another task publishes a backend revision.
    pub(super) fn advance_revision(
        &mut self,
        snapshot: Rc<Value>,
        revision: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(pending) = &mut self.deferred_publication {
            let retired = std::mem::replace(&mut pending.snapshot, snapshot.clone());
            crate::retire_snapshot(retired, cx);
            pending.revision = revision.clone();
        }
        if let Some(key) = &mut self.transcript_preparation_key {
            key.advance_unaffected_snapshot(&self.snapshot, &snapshot);
        }
        self.companion.update(cx, |pane, cx| {
            pane.advance_unaffected_snapshot(snapshot.clone(), cx)
        });
        self.details.update(cx, |pane, _| {
            pane.advance_unaffected_snapshot(snapshot.clone())
        });
        self.composer_footer.update(cx, |footer, _| {
            footer.advance_unaffected_snapshot(snapshot.clone())
        });
        self.slash.update(cx, |slash, _| {
            slash.advance_unaffected_snapshot(snapshot.clone(), revision.as_deref().unwrap_or(""))
        });
        self.snapshot = snapshot;
        self.revision = revision;
        let voice_task = self.task_id();
        let explicit_control =
            self.has_pending_user_question() || self.pending_tool_approval().is_some();
        self.conversation.update(cx, |voice, cx| {
            voice.set_context(&voice_task, explicit_control, cx)
        });
        if self
            .error
            .as_deref()
            .is_some_and(connection_recovery::transient)
        {
            self.error = None;
            cx.notify();
        }
    }
    pub fn show_approval_prompt(
        &mut self,
        approval_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.watcher.enabled {
            self.toggle_watcher(window, cx);
        }
        self.approval_popup_id = Some(approval_id);
        self.approval_details_expanded = false;
        self.approval_popup_open = true;
        window.focus(&self.approval_focus, cx);
        cx.notify();
    }
    pub(super) fn review_notification_request(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !rows(&self.snapshot, "approvalRequests")
            .iter()
            .any(|request| {
                field(request, "id") == id
                    && field(request, "taskId") == self.task_id()
                    && field(request, "status") == "pending"
            })
        {
            return;
        }
        if self.watcher.enabled {
            self.toggle_watcher(window, cx);
        }
        self.interaction_request_id = Some(id.clone());
        let ordinary = rows(&self.snapshot, "approvalRequests")
            .iter()
            .any(|request| {
                field(request, "id") == id
                    && (request["input"].is_null()
                        || !crate::approval_prompt::mcp_approval_choices(request).is_empty())
            });
        if ordinary {
            self.show_approval_prompt(id, window, cx);
        } else {
            self.approval_popup_open = false;
            cx.notify();
        }
    }
    fn pending_tool_approval(&self) -> Option<Value> {
        let task_id = self.selected.as_deref().unwrap_or_default();
        self.snapshot["approvalRequests"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| {
                r["taskId"].as_str().unwrap_or_default() == task_id
                    && r["status"].as_str() == Some("pending")
                    && (r["input"].is_null()
                        || !crate::approval_prompt::mcp_approval_choices(r).is_empty())
            })
            .min_by_key(|r| {
                (
                    self.approval_popup_id
                        .as_ref()
                        .is_none_or(|id| id != r["id"].as_str().unwrap_or_default()),
                    r["createdAt"].as_i64().unwrap_or_default(),
                )
            })
            .cloned()
    }
    fn attachment_scope(snapshot: &Value, task_id: &str) -> AttachmentScope {
        let task = snapshot["tasks"]
            .as_array()
            .and_then(|tasks| tasks.iter().find(|task| field(task, "id") == task_id));
        AttachmentScope {
            host_id: task.map(|task| field(task, "hostId")).unwrap_or_default(),
            cwd: task.map(|task| field(task, "cwd")).unwrap_or_default(),
        }
    }
    /// Assign retained children before mounting this pane in another native
    /// host. Hidden inputs can receive async paste/acceptance callbacks before
    /// their first destination frame, so a render-derived association is late.
    /// Reusing this method also supports returning the same pane to its host.
    pub(crate) fn rehost_to_window(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let mut ids = vec![
            cx.entity_id(),
            self.composer.entity_id(),
            self.queue_editor.entity_id(),
            self.composer_git.entity_id(),
            self.composer_footer.entity_id(),
            self.composer_context_bar.entity_id(),
            self.attachments.entity_id(),
            self.voice.entity_id(),
            self.conversation.entity_id(),
            self.slash.entity_id(),
            self.project_picker.entity_id(),
            self.activity.entity_id(),
            self.computer_bubble.entity_id(),
            self.working_bubble.entity_id(),
            self.header_provider_logo.entity_id(),
            self.companion.entity_id(),
            self.agent_graph.entity_id(),
            self.details.entity_id(),
            self.events.entity_id(),
            self.approvals.entity_id(),
            self.companion_resize.entity_id(),
        ];
        ids.extend(self.answers.values().map(Entity::entity_id));
        ids.extend(self.activity_rows.values().map(Entity::entity_id));
        ids.extend(self.grouped_rows.values().map(Entity::entity_id));
        ids.extend(self.message_attachment_rows.values().map(Entity::entity_id));
        ids.extend(self.copy_controls.values().map(Entity::entity_id));
        ids.extend(self.streaming_bodies.values().map(Entity::entity_id));
        ids.extend(self.task_actions.iter().map(Entity::entity_id));
        ids.extend(self.fork_dialog.iter().map(Entity::entity_id));
        ids.extend(self.detail_transcript_cache.iter().map(Entity::entity_id));
        ids.extend(self.transcript_viewport.iter().map(Entity::entity_id));
        for id in ids {
            cx.rehost_entity_window(id, window)
                .map_err(|error| error.to_string())?;
        }
        self.composer
            .update(cx, |input, cx| input.rehost_to_window(window, cx))?;
        self.queue_editor
            .update(cx, |input, cx| input.rehost_to_window(window, cx))?;
        for input in self.answers.values() {
            input.update(cx, |input, cx| input.rehost_to_window(window, cx))?;
        }
        if let Some(actions) = &self.task_actions {
            actions.update(cx, |actions, cx| actions.rehost_to_window(window, cx))?;
        }
        // Focus and window-activation listeners are native-window scoped,
        // unlike _in callbacks. Replacing the subscriptions removes the
        // source window's listeners and binds them to the destination window.
        self.voice_window_subscriptions =
            Self::bind_voice_window_subscriptions(&self.focus, window, cx);
        Ok(())
    }

    fn release_voice_push_to_talk(&mut self, cx: &mut Context<Self>) {
        #[cfg(all(test, feature = "visual-export"))]
        {
            self.voice_ptt_release_count += 1;
        }
        self.conversation
            .update(cx, |voice, cx| voice.push_to_talk(false, cx));
    }

    fn bind_voice_window_subscriptions(
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> [Subscription; 2] {
        [
            cx.on_focus_out(focus, window, |pane, _, _, cx| {
                pane.release_voice_push_to_talk(cx);
            }),
            cx.observe_window_activation(window, |pane, window, cx| {
                if !window.is_window_active() {
                    pane.release_voice_push_to_talk(cx);
                }
            }),
        ]
    }

    /// Persist acceptance even between native hosts. The retained editor is
    /// cleared in its current window, or on its next render if no host exists.
    fn stage_acknowledged_composer(
        &mut self,
        task_id: &str,
        sent: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.task_id() != task_id || self.composer.read(cx).value().as_ref() != sent {
            return false;
        }
        self.clear_sent = Some((task_id.to_owned(), sent.to_owned()));
        self.voice.update(cx, |voice, cx| {
            voice.set_context(task_id.to_owned(), String::new(), cx)
        });
        self.slash
            .update(cx, |slash, cx| slash.set_input(String::new(), cx));
        self.draft_touched = true;
        cx.emit(ChatEvent::DraftChanged {
            task_id: task_id.to_owned(),
            text: String::new(),
        });
        cx.notify();
        true
    }

    fn apply_acknowledged_composer_clear(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((task_id, sent)) = self.clear_sent.take() else {
            return false;
        };
        if self.task_id() != task_id || self.composer.read(cx).value().as_ref() != sent {
            return false;
        }
        self.composer
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
        true
    }

    /// Apply acceptance without requiring a ChatPane render; hidden editors
    /// still clear immediately whenever their current native host is available.
    #[cfg(all(test, feature = "visual-export"))]
    fn clear_acknowledged_composer(
        &mut self,
        task_id: &str,
        sent: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.stage_acknowledged_composer(task_id, sent, cx) {
            return false;
        }
        self.apply_acknowledged_composer_clear(window, cx)
    }
    /// Reads only the explicit unsent composer, never transcripts/attachments.
    pub fn draft(&self, cx: &App) -> String {
        let value = self.composer.read(cx).value().to_string();
        if self
            .clear_sent
            .as_ref()
            .is_some_and(|(task_id, sent)| *task_id == self.task_id() && *sent == value)
        {
            String::new()
        } else {
            value
        }
    }
    pub fn draft_was_edited(&self) -> bool {
        self.draft_touched
    }
    pub fn attachment_draft(
        &self,
        cx: &App,
    ) -> monitter_lib::experimental_desktop::NativeAttachmentDraft {
        self.attachments.read(cx).persistence_snapshot()
    }
    pub fn attachment_draft_was_edited(&self, cx: &App) -> bool {
        self.attachments.read(cx).touched()
    }
    pub fn restore_attachment_draft(
        &mut self,
        saved_task: &str,
        state: &monitter_lib::experimental_desktop::NativeAttachmentDraft,
        cx: &mut Context<Self>,
    ) -> bool {
        let current_task = self.task_id();
        let restored = self.attachments.update(cx, |attachments, cx| {
            attachments.restore_persistence_snapshot(&current_task, saved_task, state, cx)
        });
        if restored {
            cx.notify();
        }
        restored
    }
    /// Inspect composition without resetting the editor's marked text. An IME
    /// commit/cancel can unmark without emitting InputEvent::Change.
    pub fn startup_draft_hydration_blocked(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.attachments.read(cx).pending()
            || self.composer.update(cx, |input, cx| {
                EntityInputHandler::marked_text_range(input, window, cx).is_some()
            })
    }
    /// One-time unlocked hydration before startup commands are authorized.
    /// The caller has kept the unseen disk baseline separate from local edits.
    pub fn hydrate_startup_draft(
        &mut self,
        saved: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> String {
        let local = self.draft(cx);
        let merged = merge_startup_draft(saved, &local);
        if !saved.is_empty() && !local.is_empty() && saved != local {
            self.error = Some("Restored your saved draft before text entered during startup. Review the combined draft before sending.".into());
        }
        if merged != local {
            self.composer
                .update(cx, |input, cx| input.set_value(merged.clone(), window, cx));
            let task_id = self.task_id();
            self.voice.update(cx, |voice, cx| {
                voice.set_context(task_id, merged.clone(), cx)
            });
            self.slash
                .update(cx, |slash, cx| slash.set_input(merged.clone(), cx));
            cx.notify();
        }
        merged
    }
    pub fn hydrate_startup_attachment_draft(
        &mut self,
        saved_task: &str,
        state: &monitter_lib::experimental_desktop::NativeAttachmentDraft,
        cx: &mut Context<Self>,
    ) -> Option<monitter_lib::experimental_desktop::NativeAttachmentDraft> {
        let current_task = self.task_id();
        let restored = self.attachments.update(cx, |attachments, cx| {
            attachments.hydrate_startup_snapshot(&current_task, saved_task, state, cx)
        });
        if restored.is_some() {
            cx.notify();
        }
        restored
    }
    fn toggle_cycle_summary(&mut self, task_id: String, message_id: String, cx: &mut Context<Self>) {
        if matches!(self.cycle_summaries.get(&message_id), Some(None)) { return; }
        if self.cycle_summaries.remove(&message_id).is_some() {
            if let Some(state) = self.transcripts.get(&self.task_id()) {
                if let Some(index) = state.source_index(&format!("message:{}", message_id)) {
                    state.list.remeasure_items(index..index + 1);
                }
            }
            self.invalidate_transcript_list(cx);
            return;
        }
        let Some(service) = self.service.clone() else { return; };
        #[cfg(test)]
        { self.cycle_summary_requests += 1; }
        self.cycle_summaries.insert(message_id.clone(), None);
        if let Some(state) = self.transcripts.get(&self.task_id()) {
            if let Some(index) = state.source_index(&format!("message:{}", message_id)) {
                state.list.remeasure_items(index..index + 1);
            }
        }
        self.invalidate_transcript_list(cx);
        let request_id = message_id.clone();
        let worker = cx.background_executor().spawn(async move {
            service.invoke("summarize_orchestrator_cycle", json!({"taskId":task_id,"messageId":request_id}))
        });
        cx.spawn(async move |pane, cx| {
            let result = worker.await.and_then(|value| value["summary"].as_str().map(str::to_owned).ok_or_else(|| "Backend returned an invalid cycle summary.".to_owned()));
            let _ = pane.update(cx, |pane, cx| {
                if matches!(pane.cycle_summaries.get(&message_id), Some(None)) {
                    pane.cycle_summaries.insert(message_id.clone(), Some(result));
                    if let Some(state) = pane.transcripts.get(&pane.task_id()) {
                        if let Some(index) = state.source_index(&format!("message:{}", message_id)) {
                            state.list.remeasure_items(index..index + 1);
                        }
                    }
                    pane.invalidate_transcript_list(cx);
                }
            });
        }).detach();
    }
    /// Never replaces locally edited text and never triggers send/create.
    pub fn restore_draft(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.draft_touched || !self.composer.read(cx).value().is_empty() {
            return false;
        }
        self.composer
            .update(cx, |input, cx| input.set_value(text.to_owned(), window, cx));
        let task_id = self.task_id();
        self.voice.update(cx, |voice, cx| {
            voice.set_context(task_id, text.to_owned(), cx)
        });
        self.slash
            .update(cx, |slash, cx| slash.set_input(text.to_owned(), cx));
        cx.notify();
        true
    }
    /// Resolve text at activation time: retained streaming row closures may
    /// have been prepared before the latest canonical body arrived.
    fn copy_message_text(&self, task_id: &str, message_id: &str, cx: &mut App) -> bool {
        if self.task_id() != task_id {
            return false;
        }
        let Some(message) = self.transcripts.get(task_id).and_then(|state| {
            state
                .messages
                .iter()
                .find(|message| message["id"].as_str() == Some(message_id))
        }) else {
            return false;
        };
        let text = field(message, "text");
        let text = if message["role"] == "user" {
            split_operator_message(&text).1
        } else {
            text
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        true
    }
    pub(crate) fn is_working(&self) -> bool {
        self.starting_turn
            || self.snapshot["tasks"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|task| {
                    field(task, "id") == self.task_id() && field(task, "status") == "running"
                })
    }

    pub(super) fn user_questions_in_watch(&self) -> bool {
        self.watcher.enabled || self.watcher.modal_open
    }

    pub fn task_id(&self) -> String {
        self.selected.clone().unwrap_or_default()
    }
    /// A generated form can prepare ordinary editable text only. This trusted
    /// host-click path never calls send, resolves a tool or changes permissions.
    /// Append to current typing instead of overwriting a user's newer draft.
    pub(crate) fn prepare_openui_draft(
        &mut self,
        task_id: &str,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if task_id.is_empty()
            || self.task_id() != task_id
            || text.len() > 8192
            || text.trim().is_empty()
        {
            return false;
        }
        let previous = self.composer.read(cx).value().to_string();
        if previous.len().saturating_add(text.len()) > 64 * 1024 {
            return false;
        }
        let draft = if previous.trim().is_empty() {
            text.to_owned()
        } else {
            format!("{previous}\n\n{text}")
        };
        self.composer
            .update(cx, |input, cx| input.set_value(draft.clone(), window, cx));
        self.slash
            .update(cx, |slash, cx| slash.set_input(draft.clone(), cx));
        self.voice.update(cx, |voice, cx| {
            voice.set_context(task_id.to_owned(), draft.clone(), cx)
        });
        self.draft_touched = true;
        self.slash_notice = None;
        self.bottom_jump = None;
        self.composer_scroll_distance = gpui_kit::px(0.);
        cx.emit(ChatEvent::DraftChanged {
            task_id: task_id.to_owned(),
            text: draft,
        });
        self.composer.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
        true
    }
    /// A newly activated pane receives keyboard focus before its input finishes
    /// sliding in. Child controls keep their own focus when directly clicked.
    pub(super) fn focus_composer_on_activation(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.transcripts.get(&self.task_id()).is_some_and(|state| !state.list.is_following_tail()) {
            return;
        }
        if self.user_questions_in_watch() && self.watcher.composer_hidden {
            return;
        }
        if self.conversation.read(cx).presented() {
            return;
        }
        if !self.focus.is_focused(window)
            || self.busy
            || self.approval_popup_open
            || self.has_pending_user_question()
            || crate::preferences_modal::workspace_blocked(cx)
        {
            return;
        }
        let owner = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            let _ = owner.update(cx, |pane, cx| {
                if !(pane.user_questions_in_watch() && pane.watcher.composer_hidden)
                    && pane.transcripts.get(&pane.task_id()).is_none_or(|state| state.list.is_following_tail())
                    && pane.focus.is_focused(window)
                    && !pane.busy
                    && !pane.approval_popup_open
                    && !pane.has_pending_user_question()
                    && !crate::preferences_modal::workspace_blocked(cx)
                {
                    window.focus(&pane.composer.read(cx).focus_handle(cx), cx);
                    cx.notify();
                }
            });
        });
    }

    fn close_agent_graph(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.agent_graph_visible = false;
        for body in self.streaming_bodies.values() {
            body.update(cx, |body, cx| body.set_visible(self.dock_visible, cx));
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(crate) fn set_dock_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.dock_visible != visible {
            self.settle_secondary_sidebar_motion();
        }
        if visible && !self.dock_visible {
            self.apply_deferred_publication(cx);
            // Install sources while the reveal effect is still hidden. Normal
            // reconciliation (including completion) updates rows before render,
            // so existing body entities may otherwise still hold old text.
            if let Some(state) = self.transcripts.get(&self.task_id()) {
                for message in state.messages.iter() {
                    if let Some(body) = self.streaming_bodies.get(&field(message, "id")) {
                        body.update(cx, |body, cx| body.set_message(message.clone(), cx));
                    }
                }
            }
            // Bodies first created by the reveal render must also start from
            // their full current source instead of animating the hidden backlog.
            self.streaming_bodies_initialized = false;
        }
        self.dock_visible = visible;
        self.events.update(cx, |pane, cx| {
            pane.set_visible(
                visible
                    && self.companion_visible
                    && !self.agent_graph_visible
                    && self.detail_tab == crate::companion_sidebar::DetailTab::Events,
                cx,
            )
        });
        self.composer_git
            .update(cx, |strip, cx| strip.set_visible(visible, cx));
        self.attachments
            .update(cx, |view, cx| view.set_visible(visible, cx));
        self.companion.update(cx, |pane, cx| {
            pane.set_surface_visibility(
                visible
                    && self.companion_visible
                    && !self.compact_detail
                    && self.detail_tab == crate::companion_sidebar::DetailTab::Subagents,
                visible,
                cx,
            )
        });
        for control in self.copy_controls.values() {
            control.update(cx, |control, cx| control.set_visible(visible, cx));
        }
        for body in self.streaming_bodies.values() {
            body.update(cx, |body, cx| {
                body.set_visible(visible && !self.agent_graph_visible, cx)
            });
        }
    }
    /// Keep one latest prepared update while hidden. Backend collection and
    /// the shared canonical snapshot continue; no hidden list/body work runs.
    pub(super) fn publish_prepared(
        &mut self,
        snapshot: Rc<Value>,
        revision: Option<String>,
        records: Arc<Vec<Value>>,
        child_transcripts: monitter_gpui_desktop::native_publication::PreparedChildTranscripts,
        context_unchanged: bool,
        history: Option<Vec<Value>>,
        reset: bool,
        boundary: Option<Option<String>>,
        cx: &mut Context<Self>,
    ) {
        self.publish_indexed(
            snapshot,
            revision,
            records,
            child_transcripts,
            context_unchanged,
            history,
            reset,
            boundary,
            None,
            None,
            false,
            cx,
        );
    }
    pub(super) fn wants_history_publication(&self) -> bool {
        self.watcher.modal_open
            || self.dock_visible
            || self
                .transcripts
                .get(&self.task_id())
                .is_some_and(|state| state.loading)
    }
    pub(super) fn publish_indexed(
        &mut self,
        snapshot: Rc<Value>,
        revision: Option<String>,
        records: Arc<Vec<Value>>,
        child_transcripts: monitter_gpui_desktop::native_publication::PreparedChildTranscripts,
        context_unchanged: bool,
        history: Option<Vec<Value>>,
        reset: bool,
        boundary: Option<Option<String>>,
        history_source: Option<Arc<monitter_gpui_desktop::native_publication::PublicationIndex>>,
        body_patches: Option<Vec<Value>>,
        history_dirty: bool,
        cx: &mut Context<Self>,
    ) {
        // A full snapshot can replace the message coverage available to this
        // pane. Deltas preserve accepted pages; only a full reset requires a
        // fresh latest-page proof.
        if reset {
            self.latest_history_loaded = false;
        }
        let update = DeferredChatPublication {
            task_id: self.task_id(),
            snapshot,
            revision,
            records,
            child_transcripts,
            context_unchanged,
            history,
            reset,
            boundary,
            history_source,
            body_patches,
            history_dirty,
        };
        if self.dock_visible || self.watcher.modal_open {
            self.install_publication(update, cx);
            return;
        }
        // Rebind source owners without refreshing hidden children. A metadata
        // change must leave preparation invalidated through later body updates.
        if reset || !context_unchanged {
            self.transcript_preparation_key = None;
        } else if let Some(key) = &mut self.transcript_preparation_key {
            key.advance_unaffected_snapshot(&self.snapshot, &update.snapshot);
        }
        self.companion.update(cx, |pane, cx| {
            pane.advance_unaffected_snapshot(update.snapshot.clone(), cx)
        });
        let retired = std::mem::replace(&mut self.snapshot, update.snapshot.clone());
        crate::retire_snapshot(retired, cx);
        self.revision = update.revision.clone();
        self.slash.update(cx, |slash, _| {
            slash.advance_revision(self.revision.as_deref().unwrap_or(""))
        });
        self.activity_refresh_pending = false;
        self.transcript_context_unchanged = false;
        if self
            .deferred_publication
            .as_ref()
            .is_some_and(|pending| pending.task_id != update.task_id)
        {
            if let Some(retired) = self.deferred_publication.take() {
                crate::retire_snapshot(retired.snapshot, cx);
                cx.background_executor()
                    .spawn(async move { drop(retired.history) })
                    .detach();
            }
        }
        if let Some(pending) = &mut self.deferred_publication {
            let retired = std::mem::replace(&mut pending.snapshot, update.snapshot);
            crate::retire_snapshot(retired, cx);
            pending.revision = update.revision;
            pending.records = update.records;
            pending.child_transcripts = update.child_transcripts;
            pending.context_unchanged &= update.context_unchanged;
            pending.reset |= update.reset;
            // A later indexed patch supersedes any earlier materialized history.
            // Keeping both would let the older explicit history win on reveal.
            if update.history_source.is_some() {
                if (update.history_dirty || update.body_patches.is_some())
                    && update.history.is_none()
                {
                    if let Some(retired) = pending.history.take() {
                        cx.background_executor()
                            .spawn(async move { drop(retired) })
                            .detach();
                    }
                }
                pending.history_source = update.history_source;
            }
            pending.history_dirty |= update.history_dirty || update.body_patches.is_some();
            pending.body_patches = None;
            if update.reset {
                pending.boundary = None;
                if let Some(retired) = pending.history.take() {
                    cx.background_executor()
                        .spawn(async move { drop(retired) })
                        .detach();
                }
            }
            if update.boundary.is_some() {
                pending.boundary = update.boundary;
            }
            if let Some(history) = update.history {
                if let Some(retired) = pending.history.replace(history) {
                    cx.background_executor()
                        .spawn(async move { drop(retired) })
                        .detach();
                }
            }
        } else {
            self.deferred_publication = Some(update);
            // Invalidate the retained view once so its first revealed draw
            // executes the drain rather than replaying an older cached scene.
            // Subsequent hidden chunks only replace the pending payload.
            cx.notify();
        }
    }
    pub(super) fn apply_deferred_publication(&mut self, cx: &mut Context<Self>) {
        if let Some(update) = self.deferred_publication.take() {
            self.install_publication(update, cx);
        }
    }
    fn install_publication(&mut self, update: DeferredChatPublication, cx: &mut Context<Self>) {
        let DeferredChatPublication {
            task_id: source_task,
            snapshot,
            revision,
            records,
            child_transcripts,
            context_unchanged,
            history,
            reset,
            boundary,
            history_source,
            body_patches,
            history_dirty,
        } = update;
        let task_id = self.task_id();
        if source_task != task_id {
            crate::retire_snapshot(snapshot, cx);
            cx.background_executor()
                .spawn(async move { drop(history) })
                .detach();
            return;
        }
        // A hidden pane retains only the latest typed source, materializing once
        // on reveal. Explicit legacy/fixture publications retain their fallback.
        let history = history.or_else(|| {
            (reset || (history_dirty && body_patches.is_none())).then(|| {
                history_source
                    .as_ref()
                    .map(|index| index.task_history(&task_id))
                    .unwrap_or_else(|| {
                        snapshot["messages"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|row| row["taskId"].as_str() == Some(task_id.as_str()))
                            .cloned()
                            .collect()
                    })
            })
        });
        let boundary = boundary.filter(|before| {
            before.as_ref().is_none_or(|id| {
                if let Some(index) = &history_source {
                    index
                        .messages
                        .get_by_id(id)
                        .ok()
                        .flatten()
                        .is_some_and(|row| row.task_id == task_id)
                } else {
                    history
                        .as_ref()
                        .is_some_and(|rows| rows.iter().any(|row| row["id"].as_str() == Some(id)))
                        || snapshot["messages"].as_array().is_some_and(|rows| {
                            rows.iter().any(|row| {
                                row["id"].as_str() == Some(id)
                                    && row["taskId"].as_str() == Some(task_id.as_str())
                            })
                        })
                }
            })
        });
        if reset {
            self.companion
                .update(cx, |pane, cx| pane.suppress_completion_motion(cx));
        }
        self.sync_prepared(
            snapshot,
            revision,
            records,
            child_transcripts,
            context_unchanged,
            cx,
        );
        if let Some(history) = history {
            self.reconcile_history(history, reset, cx);
        } else if let Some(patches) = body_patches {
            if !self.reconcile_body_patches(&patches, cx) {
                if let Some(index) = history_source {
                    self.reconcile_history(index.task_history(&task_id), false, cx);
                }
            }
        }
        if let Some(boundary) = boundary {
            self.restore_history_boundary(boundary, cx);
        }
    }
    pub fn sync_prepared(
        &mut self,
        snapshot: Rc<Value>,
        revision: Option<String>,
        companion_records: std::sync::Arc<Vec<Value>>,
        companion_transcripts: monitter_gpui_desktop::native_publication::PreparedChildTranscripts,
        transcript_context_unchanged: bool,
        cx: &mut Context<Self>,
    ) {
        let previous = self.snapshot.clone();
        self.sync_with_companion(
            snapshot,
            revision,
            Some((companion_records, companion_transcripts)),
            transcript_context_unchanged,
            cx,
        );
        self.transcript_context_unchanged = transcript_context_unchanged;
        if transcript_context_unchanged {
            if let Some(key) = &mut self.transcript_preparation_key {
                key.advance_unaffected_snapshot(&previous, &self.snapshot);
            }
        }
    }
    pub fn sync(&mut self, snapshot: Rc<Value>, revision: Option<String>, cx: &mut Context<Self>) {
        self.transcript_context_unchanged = false;
        self.companion
            .update(cx, |pane, cx| pane.suppress_completion_motion(cx));
        self.sync_with_companion(snapshot, revision, None, false, cx);
    }
    fn refresh_activity_context(&mut self, cx: &mut Context<Self>) {
        self.activity_refresh_pending = false;
        #[cfg(test)]
        {
            self.activity_context_refreshes += 1;
        }
        self.activity.update(cx, |view, cx| {
            view.set_context(&self.snapshot, &self.task_id(), cx)
        });
    }
    fn defer_activity_refresh(&mut self, cx: &mut Context<Self>) {
        if self.activity_refresh_pending {
            return;
        }
        self.activity_refresh_pending = true;
        let owner = cx.weak_entity();
        // The publication installs history synchronously after context. Its
        // exact body-only proof may cancel this work; a sync-only caller must
        // still refresh activity from the latest authoritative snapshot.
        cx.defer(move |cx| {
            let _ = owner.update(cx, |pane, cx| {
                if pane.activity_refresh_pending {
                    pane.refresh_activity_context(cx);
                }
            });
        });
    }
    fn sync_with_companion(
        &mut self,
        snapshot: Rc<Value>,
        revision: Option<String>,
        companion_records: Option<(
            std::sync::Arc<Vec<Value>>,
            monitter_gpui_desktop::native_publication::PreparedChildTranscripts,
        )>,
        transcript_context_unchanged: bool,
        cx: &mut Context<Self>,
    ) {
        if self
            .error
            .as_deref()
            .is_some_and(connection_recovery::transient)
        {
            self.error = None;
        }
        self.slash.update(cx, |slash, cx| {
            slash.set_context_shared(
                snapshot.clone(),
                revision.as_deref().unwrap_or(""),
                self.task_id(),
                cx,
            )
        });
        let context = (revision.clone(), self.task_id());
        if self.companion_context != context || companion_records.is_some() {
            self.companion.update(cx, |pane, cx| {
                if let Some((items, transcripts)) = companion_records {
                    pane.set_prepared_context(snapshot.clone(), &context.1, items, transcripts, cx);
                } else {
                    pane.set_context(snapshot.clone(), &context.1, cx);
                }
            });
            self.details.update(cx, |pane, cx| {
                pane.set_context_shared(snapshot.clone(), revision.as_deref(), &context.1, cx)
            });
            self.events.update(cx, |pane, cx| {
                pane.set_context(snapshot.clone(), &context.1, cx)
            });
            self.approvals.update(cx, |pane, cx| {
                pane.set_context(&snapshot, revision.as_deref(), context.1.clone(), cx)
            });
            self.companion_context = context;
        }
        self.composer_git.update(cx, |strip, cx| {
            strip.set_context(
                &snapshot,
                revision.as_deref(),
                self.selected.as_deref().unwrap_or_default(),
                cx,
            )
        });
        self.composer_footer.update(cx, |footer, cx| {
            footer.set_snapshot_shared(
                snapshot.clone(),
                self.selected.as_deref().unwrap_or_default(),
                cx,
            )
        });
        let scope = Self::attachment_scope(&snapshot, &self.task_id());
        self.attachments
            .update(cx, |attachments, cx| attachments.set_scope(scope, cx));

        let pending: HashSet<_> = rows(&snapshot, "approvalRequests")
            .into_iter()
            .filter(|request| field(request, "status") == "pending")
            .map(|request| field(&request, "id"))
            .collect();
        self.answers.retain(|(id, _), _| pending.contains(id));
        self.form_choices.retain(|(id, _), _| pending.contains(id));
        self.question_choices
            .retain(|(id, _), _| pending.contains(id));
        self.resolved_user_questions
            .retain(|id| pending.contains(id));
        // A quota choice changes the final virtual row without editing its message.
        if !transcript_context_unchanged {
            let id = self.task_id();
            if quota_resume::pause(&self.snapshot, &id) != quota_resume::pause(&snapshot, &id)
                && let Some(state) = self.transcripts.get(&id)
            {
                let end = state.list.item_count();
                if end > 0 { state.list.remeasure_items(end - 1..end); }
            }
        }
        self.snapshot = snapshot;
        self.revision = revision;
        if transcript_context_unchanged {
            self.defer_activity_refresh(cx);
        } else {
            self.refresh_activity_context(cx);
        }
        // Open only after the canonical revisioned snapshot contains the fork.
        // A mutation response cannot replace a newer snapshot journal entry.
        if let Some(id) = self.pending_fork_open.as_ref()
            && rows(&self.snapshot, "tasks")
                .iter()
                .any(|task| field(task, "id") == *id)
        {
            let id = self.pending_fork_open.take().unwrap();
            cx.emit(ChatEvent::OpenTask(id));
        }
        if self.project_picker.read(cx).is_open() {
            let task_id = self.task_id();
            let palette = self.composed_palette.unwrap_or_else(|| {
                design::palette(&self.snapshot["settings"], WindowAppearance::Dark)
            });
            self.project_picker.update(cx, |picker, cx| {
                picker.set_context(&self.snapshot, task_id, palette, cx)
            });
        }
        self.refreshing = false;
        if !transcript_context_unchanged
            && let Some(transcript) = self.transcripts.get(&self.task_id())
        {
            let messages = transcript.messages.iter().cloned().collect::<Vec<_>>();
            self.composer_footer
                .update(cx, |footer, cx| footer.set_context_messages(messages, cx));
        }
        cx.notify();
    }
    pub(super) fn can_trim_hidden_history(&self) -> bool {
        !self.watcher.modal_open
            && !self.dock_visible
            && self
                .transcripts
                .get(&self.task_id())
                .is_some_and(TranscriptState::can_trim_inactive)
    }
    pub(super) fn mark_hidden_page_eviction(&mut self) {
        let task_id = self.task_id();
        if let Some(state) = self.transcripts.get_mut(&task_id) {
            state.boundary = transcript::HistoryBoundary::Unknown;
            state.history_top_reached = false;
        }
        self.detail_transcript_cache = None;
        self.transcript_viewport = None;
        self.transcript_preparation_key = None;
        self.companion_context = (None, String::new());
        self.activity_projection_source = None;
    }
    pub(super) fn trim_hidden_history(&mut self, keep: usize) {
        let task_id = self.task_id();
        if self
            .transcripts
            .get_mut(&task_id)
            .is_some_and(|state| state.trim_inactive_tail(keep))
        {
            // Retained render closures and disclosure/image entities must not
            // keep the evicted payloads alive while the pane stays hidden.
            self.detail_transcript_cache = None;
            self.transcript_viewport = None;
            self.transcript_preparation_key = None;
            self.companion_context = (None, String::new());
            self.activity_projection_source = None;
            self.prune_hidden_entities();
        }
    }
    fn prune_hidden_entities(&mut self) {
        let task_id = self.task_id();
        let state = &self.transcripts[&task_id];
        let event_ids = transcript::visible_projection_event_ids(state.projection.iter());
        let group_ids: HashSet<_> = state
            .projection
            .iter()
            .map(transcript::ConversationItem::stable_key)
            .collect();
        let message_ids: HashSet<_> = state
            .messages
            .iter()
            .map(|message| field(message, "id"))
            .collect();
        self.activity_rows.retain(|id, _| event_ids.contains(id));
        self.grouped_rows.retain(|id, _| group_ids.contains(id));
        self.message_attachment_rows
            .retain(|id, _| message_ids.contains(id));
        self.message_action_focus
            .retain(|id, _| message_ids.contains(id));
        self.copy_controls.retain(|id, _| message_ids.contains(id));
        self.streaming_bodies
            .retain(|id, _| message_ids.contains(id));
        self.cycle_summaries.retain(|id, _| message_ids.contains(id));
    }
    fn reconcile_body_patches(&mut self, patches: &[Value], cx: &mut Context<Self>) -> bool {
        self.conversation
            .update(cx, |voice, cx| voice.observe(patches, false, cx));
        if !std::mem::take(&mut self.transcript_context_unchanged) {
            return false;
        }
        let state = self.transcripts.entry(self.task_id()).or_default();
        if state.defer_stream_body_patches(patches) {
            for patch in patches {
                self.startup_seed_ids.remove(&field(patch, "id"));
            }
            self.activity_refresh_pending = false;
            return true;
        }
        let previous_rows = state.rows.clone();
        let Some((changed, indices)) = state
            .reconcile_stream_body_patches(patches, |id| self.streaming_bodies.contains_key(id))
        else {
            return false;
        };
        for patch in patches {
            self.startup_seed_ids.remove(&field(patch, "id"));
        }
        self.activity_refresh_pending = false;
        if let Some(key) = &mut self.transcript_preparation_key {
            key.advance_stream_rows(&previous_rows, &state.rows);
        }
        for message in changed {
            if let Some(control) = self.copy_controls.get(&field(&message, "id")) {
                control.update(cx, |control, cx| {
                    control.set_disabled(field(&message, "text").is_empty(), cx)
                });
            }
            self.streaming_bodies[&field(&message, "id")]
                .update(cx, |body, cx| body.set_message(message, cx));
        }
        let remeasure = !indices.is_empty();
        for index in indices {
            state.list.remeasure_items(index..index + 1);
        }
        if remeasure {
            self.invalidate_transcript_list(cx);
        }
        true
    }
    /// Authoritative cache integration: pass all known task messages, including
    /// loaded older pages. Never use this with a bounded compact snapshot tail.
    pub fn reconcile_history(
        &mut self,
        mut messages: Vec<Value>,
        reset: bool,
        cx: &mut Context<Self>,
    ) {
        self.conversation
            .update(cx, |voice, cx| voice.observe(&messages, reset, cx));
        if reset {
            // Explicit authoritative resets may remove data. Cached text must
            // never resurrect those IDs or survive into a new journal epoch.
            self.startup_seed_ids.clear();
        } else if !self.startup_seed_ids.is_empty() {
            // A metadata/stream publication has no coverage of the older page.
            // Retain only presentation-owned IDs until that page arrives;
            // canonical rows immediately replace the matching cached IDs.
            for message in &messages {
                self.startup_seed_ids.remove(&field(message, "id"));
            }
            if let Some(state) = self.transcripts.get(&self.task_id()) {
                messages.extend(
                    state
                        .messages
                        .iter()
                        .filter(|message| self.startup_seed_ids.contains(&field(message, "id")))
                        .map(|message| message.as_ref().clone()),
                );
            }
        }
        let task_id = self.task_id();
        let context_unchanged = std::mem::take(&mut self.transcript_context_unchanged);
        if context_unchanged && !reset {
            let state = self.transcripts.entry(task_id.clone()).or_default();
            let previous_rows = state.rows.clone();
            if let Some((changed, indices)) = state
                .reconcile_stream_bodies(&messages, |id| self.streaming_bodies.contains_key(id))
            {
                self.activity_refresh_pending = false;
                if let Some(key) = &mut self.transcript_preparation_key {
                    key.advance_stream_rows(&previous_rows, &state.rows);
                }
                for message in changed {
                    if let Some(control) = self.copy_controls.get(&field(&message, "id")) {
                        control.update(cx, |control, cx| {
                            control.set_disabled(field(&message, "text").is_empty(), cx)
                        });
                    }
                    self.streaming_bodies[&field(&message, "id")]
                        .update(cx, |body, cx| body.set_message(message, cx));
                }
                let remeasured = !indices.is_empty();
                for index in indices {
                    state.list.remeasure_items(index..index + 1);
                }
                if remeasured {
                    self.invalidate_transcript_list(cx);
                }
                // The publication already owns canonical payloads. Dropping its
                // duplicate full-history transport Vec is background work.
                cx.background_executor()
                    .spawn(async move {
                        drop(messages);
                    })
                    .detach();
                cx.notify();
                return;
            }
        }
        // Activity follows canonical current-turn facts even when the reader
        // holds an older transcript off-tail. Only a successful body proof can
        // omit this refresh; completion/new users/metadata/order all drain it.
        if self.activity_refresh_pending {
            self.refresh_activity_context(cx);
        }
        let events = rows(&self.snapshot, "events")
            .into_iter()
            .filter(|event| {
                field(event, "taskId") == task_id
                    && visible_chat_activity(event, &self.snapshot["settings"])
            })
            .collect();
        let state = self.transcripts.entry(task_id).or_default();
        state.reconcile(messages, reset);
        state.reconcile_activities(events, reset);
        let known_messages = state.messages.iter().cloned().collect::<Vec<_>>();
        self.composer_footer.update(cx, |footer, cx| {
            footer.set_context_messages(known_messages, cx)
        });
        if reset {
            if self.streaming_bodies.is_empty() {
                self.streaming_bodies_initialized = false;
            }
            self.activity_rows.clear();
            self.grouped_rows.clear();
            self.activity_projection_source = None;
        }
        if self.can_trim_hidden_history() {
            self.prune_hidden_entities();
        }
        cx.notify();
    }
    /// Restore only the root's revision/order-validated page boundary after
    /// a coalesced reset. This never merges payloads or changes the viewport.
    pub(super) fn restore_history_boundary(
        &mut self,
        next_before: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let state = self.transcripts.entry(self.task_id()).or_default();
        let unchanged = match (&state.boundary, next_before.as_deref()) {
            (transcript::HistoryBoundary::Complete, None) => true,
            (transcript::HistoryBoundary::More(old), Some(next)) => old == next,
            _ => false,
        };
        if unchanged {
            return;
        }
        state.boundary = next_before.map_or(
            transcript::HistoryBoundary::Complete,
            transcript::HistoryBoundary::More,
        );
        cx.notify();
    }
    pub(super) fn accept_history_page(
        &mut self,
        result: Result<Value, String>,
        cx: &mut Context<Self>,
    ) {
        let latest_request = self.latest_history_inflight;
        self.latest_history_inflight = false;
        self.history_page_inflight = false;
        let startup_ids = if latest_request && result.is_ok() {
            std::mem::take(&mut self.startup_seed_ids)
        } else {
            HashSet::new()
        };
        let state = self.transcripts.entry(self.task_id()).or_default();
        state.loading = false;
        match result {
            Ok(page) => {
                state.merge_startup_page(&page, &startup_ids);
                if latest_request {
                    self.latest_history_loaded = true;
                }
            }
            Err(error) => state.error = Some(error),
        }
        let known_messages = state.messages.iter().cloned().collect::<Vec<_>>();
        self.composer_footer.update(cx, |footer, cx| {
            footer.set_context_messages(known_messages, cx)
        });
        cx.notify();
    }
    fn apply_chat_typography(&mut self, cx: &App) -> (SharedString, f32, FontWeight, f32) {
        let preferences = &self.snapshot["settings"];
        let size = preferences["chatFontSize"]
            .as_f64()
            .unwrap_or(design::CHAT_FONT_SIZE as f64)
            .clamp(8.0, 32.0) as f32;
        let weight = preferences["chatFontWeight"]
            .as_f64()
            .unwrap_or(400.0)
            .clamp(300.0, 700.0) as f32;
        let height = preferences["chatLineHeight"]
            .as_f64()
            .unwrap_or(1.65)
            .clamp(1.0, 2.5) as f32;
        let requested = field(preferences, "chatFont");
        let signature = format!(
            "{requested}:{size}:{weight}:{height}:{}",
            design::interface_scale()
        );
        let signature = format!(
            "{signature}:{}",
            monitter_gpui_desktop::fonts::catalog_revision(cx)
        );
        if self.typography.as_ref() != Some(&signature) {
            self.chat_family =
                monitter_gpui_desktop::fonts::resolve_family(&requested, "IBM Plex Sans", cx);
            for state in self.transcripts.values() {
                state.list.remeasure();
            }
            self.typography = Some(signature);
        }
        (
            self.chat_family.clone(),
            size,
            FontWeight(weight),
            size * height,
        )
    }
    fn request_settings(&mut self, cx: &mut Context<Self>) {
        cx.emit(ChatEvent::Settings(self.task_id()));
    }
    fn open_message_fork(
        &mut self,
        source_task_id: String,
        through_message_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.task_id() != source_task_id || self.fork_dialog.is_some() {
            return;
        }
        // Recheck the live message, rather than relying on a captured row's status.
        let message = self.transcripts.get(&source_task_id).and_then(|state| {
            state
                .messages
                .iter()
                .find(|message| field(message, "id") == through_message_id)
        });
        if message.is_none_or(|message| {
            !["user", "assistant"].contains(&field(message, "role").as_str())
                || field(message, "streamStatus") == "streaming"
        }) {
            return;
        }
        let Some(service) = self.service.clone() else {
            return;
        };
        let snapshot = self.snapshot.clone();
        let palette = self
            .composed_palette
            .unwrap_or_else(|| design::palette(&snapshot["settings"], window.appearance()));
        let dialog = cx.new(|cx| {
            crate::fork_dialog::ForkDialogPane::new(
                service,
                snapshot,
                source_task_id,
                through_message_id,
                palette,
                window,
                cx,
            )
        });
        self.fork_subscription =
            Some(
                cx.subscribe_in(&dialog, window, |pane, _, event, window, cx| {
                    match event {
                        crate::fork_dialog::ForkDialogEvent::Created(task) => {
                            let id = field(task, "id");
                            if id.is_empty() {
                                pane.error =
                                    Some("The fork was created without a returned chat ID.".into());
                            } else {
                                pane.pending_fork_open = Some(id);
                                pane.refresh(cx);
                            }
                        }
                        crate::fork_dialog::ForkDialogEvent::ProviderChanged(_) => {
                            pane.refresh(cx);
                        }
                        crate::fork_dialog::ForkDialogEvent::Cancelled => {}
                    }
                    window.close_dialog(cx);
                    pane.fork_dialog = None;
                    pane.fork_subscription = None;
                    cx.notify();
                }),
            );
        self.fork_dialog = Some(dialog.clone());
        window.open_dialog(cx, move |modal, _, _| {
            let cancel = dialog.clone();
            modal
                .title("Fork chat")
                .width(px(480.))
                .overlay_closable(false)
                .close_button(false)
                .keyboard(true)
                .on_cancel(move |_, _, cx| {
                    cancel.update(cx, |pane, cx| pane.request_cancel(cx));
                    false
                })
                .child(dialog.clone())
        });
    }

    fn open_provider_switch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.fork_dialog.is_some() {
            return;
        }
        let Some(service) = self.service.clone() else {
            return;
        };
        let snapshot = self.snapshot.clone();
        let task_id = self.task_id();
        let palette = self
            .composed_palette
            .unwrap_or_else(|| design::palette(&snapshot["settings"], window.appearance()));
        let dialog = cx.new(|cx| {
            crate::fork_dialog::ForkDialogPane::new_provider_switch(
                service, snapshot, task_id, palette, window, cx,
            )
        });
        self.fork_subscription =
            Some(
                cx.subscribe_in(&dialog, window, |pane, _, event, window, cx| {
                    if let crate::fork_dialog::ForkDialogEvent::ProviderChanged(task) = event {
                        if field(task, "id") == pane.task_id() {
                            pane.refresh(cx);
                        } else {
                            pane.error =
                                Some("The provider change returned an unexpected chat ID.".into());
                        }
                    }
                    window.close_dialog(cx);
                    pane.fork_dialog = None;
                    pane.fork_subscription = None;
                    cx.notify();
                }),
            );
        self.fork_dialog = Some(dialog.clone());
        window.open_dialog(cx, move |modal, _, _| {
            let cancel = dialog.clone();
            modal
                .title("Change provider")
                .width(px(480.))
                .overlay_closable(false)
                .close_button(false)
                .keyboard(true)
                .on_cancel(move |_, _, cx| {
                    cancel.update(cx, |pane, cx| pane.request_cancel(cx));
                    false
                })
                .child(dialog.clone())
        });
    }

    fn open_task_action(&mut self, archive: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .task_actions
            .as_ref()
            .is_some_and(|pane| pane.read(cx).is_busy())
        {
            return;
        }
        let id = self.task_id();
        let Some(task) = rows(&self.snapshot, "tasks")
            .into_iter()
            .find(|task| field(task, "id") == id)
        else {
            return;
        };
        let Some(service) = self.service.clone() else {
            return;
        };
        let title = field(&task, "title");
        let palette = self
            .composed_palette
            .unwrap_or_else(|| design::palette(&self.snapshot["settings"], window.appearance()));
        let action = cx.new(|cx| {
            crate::chat_task_actions::ChatTaskActionsPane::new(
                service, id, &title, palette, window, cx,
            )
        });
        self.task_actions_subscription =
            Some(
                cx.subscribe_in(&action, window, move |pane, _, event, window, cx| {
                    use crate::chat_task_actions::ChatTaskActionsEvent;
                    match event {
                        ChatTaskActionsEvent::Failed { task_id, error } => {
                            if pane.task_id() == *task_id {
                                pane.error = Some(error.clone());
                            }
                            cx.notify();
                            return;
                        }
                        ChatTaskActionsEvent::Changed { task_id, archived } => {
                            if *archived {
                                cx.emit(ChatEvent::Archived(task_id.clone()));
                            } else {
                                cx.emit(ChatEvent::Refresh);
                            }
                        }
                        ChatTaskActionsEvent::Cancelled => {}
                    }
                    if !archive {
                        window.close_dialog(cx);
                    }
                    pane.task_actions = None;
                    pane.task_actions_subscription = None;
                    cx.notify();
                }),
            );
        self.task_actions = Some(action.clone());
        if archive {
            action.update(cx, |pane, cx| pane.archive(cx));
        } else {
            window.open_dialog(cx, move |dialog, _, _| {
                let cancel = action.clone();
                dialog
                    .title("Rename chat")
                    .width(px(460.))
                    .overlay_closable(false)
                    .close_button(false)
                    .on_cancel(move |_, _, cx| {
                        cancel.update(cx, |pane, cx| pane.request_cancel(cx));
                        false
                    })
                    .child(action.clone())
            });
            if let Some(action) = &self.task_actions {
                action.update(cx, |pane, cx| pane.focus_title(window, cx));
            }
        }
    }

    fn open_peer_workplan(&mut self, task_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let snapshot = self.snapshot.clone();
        let palette = self
            .composed_palette
            .unwrap_or_else(|| design::palette(&snapshot["settings"], window.appearance()));
        let font_ratio = snapshot["settings"]["interfaceFontSize"]
            .as_f64()
            .unwrap_or(14.)
            .clamp(8., 32.) as f32
            / 14.;
        let title = rows(&snapshot, "tasks")
            .into_iter()
            .find(|task| field(task, "id") == task_id)
            .map(|task| field(&task, "title"))
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| "Agent work plan".into());
        window.open_dialog(cx, move |modal, _, _| {
            modal
                .title(title.clone())
                .width(px(560.))
                .keyboard(true)
                .overlay_closable(true)
                .child(
                    div()
                        .id("peer-workplan-modal")
                        .debug_selector(|| "peer-workplan-modal".into())
                        .max_h(px(640.))
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(crate::plans::render_plan_popup(
                            &snapshot, &task_id, palette, font_ratio,
                        )),
                )
        });
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        cx.emit(ChatEvent::Refresh);
    }
    pub(super) fn command(&mut self, command: &'static str, args: Value, cx: &mut Context<Self>) {
        if self
            .service
            .as_ref()
            .is_some_and(|service| !service.workspace_commands_ready())
        {
            self.error = Some(
                "Monitter is still connecting. Your draft is kept until the workspace is ready."
                    .into(),
            );
            cx.notify();
            return;
        }
        if command == "cancel_task" {
            let task = field(&args, "taskId");
            if !task.is_empty() {
                self.stop_requests.request(task);
                self.drive_stop_requests(cx);
                cx.notify();
            }
            return;
        }
        self.dispatch_command(command, args, cx);
    }
    fn drive_stop_requests(&mut self, cx: &mut Context<Self>) {
        if self.service.is_none() {
            return;
        }
        if let Some(task) = self.stop_requests.next(self.busy) {
            self.dispatch_command("cancel_task", json!({"taskId":task}), cx);
        }
    }
    fn dispatch_command(&mut self, command: &'static str, args: Value, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(service) = self.service.clone() else {
            return;
        };
        let resolved_request = matches!(
            command,
            "resolve_input" | "resolve_approval" | "resolve_mcp_approval"
        )
        .then(|| field(&args, "approvalId"));
        self.busy = true;
        self.composer_footer
            .update(cx, |footer, cx| footer.set_busy(true, cx));
        self.starting_turn = command == "send_message";
        self.error = None;
        // Compare acknowledgement with the original draft, including // escapes.
        let sent = (command == "send_message").then(|| {
            (
                field(&args, "taskId"),
                self.composer.read(cx).value().to_string(),
            )
        });
        let sent_attachments = (command == "send_message").then(|| {
            args["attachmentIds"]
                .as_array()
                .map(|ids| {
                    ids.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        });
        // Keep only IDs needed to distinguish new acknowledgements. Retaining
        // another full snapshot/transcript for every command is unnecessary.
        let known_messages = self
            .transcripts
            .get(&field(&args, "taskId"))
            .map(|transcript| {
                transcript
                    .messages
                    .iter()
                    .map(|message| json!({"id":message["id"]}))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let before = json!({
            "messages": known_messages,
            "queuedMessages": self.snapshot["queuedMessages"].as_array().into_iter().flatten()
                .filter(|message| message["taskId"] == args["taskId"])
                .map(|message| json!({"id":message["id"]})).collect::<Vec<_>>(),
            "recoveryStartedAt": chrono::Utc::now().timestamp_millis(),
        });
        let recovery_executor = cx.background_executor().clone();
        // A blocking IPC wait must not consume a shared GPUI worker. Usage
        // reads from other retained panes may already be waiting on the
        // backend; approvals and sends still need their own path to complete.
        let (sender, receiver) = futures::channel::oneshot::channel();
        let command_service = service.clone();
        let command_args = args.clone();
        if let Err(error) = std::thread::Builder::new()
            .name("monitter-chat-command".into())
            .spawn(move || {
                let _ =
                    sender.send(command_service.invoke(command_wire_name(command), command_args));
            })
        {
            self.busy = false;
            self.starting_turn = false;
            self.composer_footer
                .update(cx, |footer, cx| footer.set_busy(false, cx));
            if command == "cancel_task" {
                self.stop_requests.complete();
            }
            self.error = Some(format!("Could not start chat command: {error}"));
            cx.notify();
            return;
        }
        let task = cx
            .background_executor()
            .spawn(async move {
                let result = receiver.await.unwrap_or_else(|_| {
                    Err("Chat command worker stopped before responding. Check the chat before retrying.".into())
                });
                if command == "cancel_task" && result.as_ref().err().is_some_and(|error| error == "Task is not running.") {
                    return Ok(json!({"stopped":true}));
                }
                let Err(error) = &result else { return result; };
                if !connection_recovery::transient(error) { return result; }
                // Read only: a lost response may follow a fully executed mutation.
                let mut connected = false;
                for delay in connection_recovery::READ_RETRY_DELAYS_MS {
                    if delay != 0 { recovery_executor.timer(Duration::from_millis(delay)).await; }
                    if command == "send_message" {
                        // A bounded task page is enough to confirm a delivered
                        // prompt without downloading the whole workspace.
                        let mut after = json!({"messages":[]});
                        if let Ok(page) = service.read_task_messages(&field(&args, "taskId"), None, Some(100)) {
                            connected = true;
                            after["messages"] = json!(page.messages);
                            if connection_recovery::confirmed(command, &args, &before, &after) {
                                return Ok(json!({"accepted":true}));
                            }
                        }
                    }
                    // The backend answers a scoped authority check with one
                    // boolean; no workspace or catalog is downloaded here.
                    if let Ok(confirmed) = service.confirm_native_command(command, &args, &before) {
                        connected = true;
                        if confirmed { return Ok(json!({"accepted":true})); }
                    }
                }
                Err(if connected {
                    "Reconnected, but could not confirm the change. Check the chat before trying again. Your draft is kept."
                } else {
                    connection_recovery::RECONNECT_EXHAUSTED
                }.into())
            });
        self.await_command_acceptance(
            task,
            CommandAcceptance {
                command,
                resolved_request,
                sent_attachments,
                sent,
            },
            cx,
        );
    }
    /// Finish domain state without a window first: a pane can be hidden or
    /// between native hosts while its backend accepts a command.
    fn await_command_acceptance(
        &mut self,
        task: gpui_kit::Task<Result<Value, String>>,
        acceptance: CommandAcceptance,
        cx: &mut Context<Self>,
    ) {
        let CommandAcceptance {
            command,
            resolved_request,
            sent_attachments,
            sent,
        } = acceptance;
        cx.spawn(async move |pane, cx| {
            let result = task.await;
            let _ = pane.update(cx, |pane, cx| {
                pane.busy = false;
                pane.composer_footer
                    .update(cx, |footer, cx| footer.set_busy(false, cx));
                pane.starting_turn = false;
                if command == "cancel_task" {
                    pane.stop_requests.complete();
                }
                match result {
                    Ok(_) => {
                        if let Some(id) = resolved_request {
                            pane.accept_user_question_response(&id, cx);
                            pane.answers.retain(|(request_id, _), _| request_id != &id);
                            pane.form_choices
                                .retain(|(request_id, _), _| request_id != &id);
                        }
                        if command == "edit_queued_message" {
                            pane.queue_edit = None;
                        }
                        if let Some(ids) = sent_attachments {
                            pane.attachments
                                .update(cx, |attachments, cx| attachments.acknowledge(&ids, cx));
                        }
                        if let Some((task_id, text)) = sent {
                            pane.stage_acknowledged_composer(&task_id, &text, cx);
                        }
                        pane.refresh(cx);
                    }
                    Err(error) => {
                        pane.error = Some(error);
                        pane.refresh(cx);
                    }
                }
                pane.drive_stop_requests(cx);
                cx.notify();
            });
            // Resolve at delivery, never capture the creation window. If the
            // pane is temporarily unhosted, clear_sent remains durable UI state
            // and the next host render clears only the still-matching input.
            let _ = cx.with_window(pane.entity_id(), |window, cx| {
                let _ = pane.update(cx, |pane, cx| {
                    pane.apply_acknowledged_composer_clear(window, cx)
                });
            });
        })
        .detach();
        cx.notify();
    }

    fn toggle_system_prompt(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(state) = self.transcripts.get(&self.task_id()) else {
            return;
        };
        let Some(row) = state
            .source_index(&format!("message:{id}"))
            .filter(|row| *row < state.list.item_count())
        else {
            return;
        };
        let previous = self.expanded_system_prompt.take();
        let following = state.list.is_following_tail();
        state.list.splice(row..row + 1, 1);
        if let Some(prompt) = previous.filter(|prompt| prompt.message_id == id) {
            // Release messages held while reading a long prompt. Leave an
            // existing history scroll position alone.
            if prompt.resume_tail {
                self.finish_bottom_jump(cx);
                return;
            }
        } else {
            self.expanded_system_prompt.replace(Some(ExpandedSystemPrompt {
                message_id: id.to_owned(),
                resume_tail: following,
            }));
            if following {
                // Start at the toggle even when the profile exceeds the viewport.
                state.list.set_follow_mode(FollowMode::Normal);
                state.list.scroll_to(gpui_kit::ListOffset {
                    item_ix: row,
                    offset_in_item: gpui_kit::px(0.),
                });
            }
        }
        self.invalidate_transcript_list(cx);
    }

    /// ListState carries geometry, not entity invalidation. Programmatic
    /// scroll/remeasure must invalidate its retained native render owner.
    pub(super) fn invalidate_transcript_list(&self, cx: &mut Context<Self>) {
        if let Some(list) = &self.detail_transcript_cache {
            list.update(cx, |_, cx| cx.notify());
        }
    }
    #[cfg(feature = "performance-profiling")]
    pub(crate) fn minimap_fixture_marker_jump(&mut self, row: usize, cx: &mut Context<Self>) {
        if let Some(viewport) = &self.transcript_viewport {
            viewport.update(cx, |view, cx| view.minimap_marker_jump(row, cx));
        }
    }
    #[cfg(feature = "performance-profiling")]
    pub(crate) fn minimap_fixture_scroll(&mut self, row: Option<usize>, cx: &mut Context<Self>) {
        let Some(row) = row else {
            self.finish_bottom_jump(cx);
            return;
        };
        self.bottom_jump = None;
        if let Some(state) = self.transcripts.get_mut(&self.task_id()) {
            state.list.set_follow_mode(FollowMode::Normal);
            state.list.scroll_to(gpui_kit::ListOffset {
                item_ix: row,
                offset_in_item: gpui_kit::px(0.),
            });
        }
        self.invalidate_transcript_list(cx);
        if let Some(viewport) = &self.transcript_viewport {
            viewport.update(cx, |view, cx| {
                view.cancel_minimap_jump();
                cx.notify();
            });
        }
        cx.notify();
    }
    fn finish_bottom_jump(&mut self, cx: &mut Context<Self>) {
        self.bottom_jump = None;
        self.composer_scroll_distance = gpui_kit::px(0.);
        if let Some(state) = self.transcripts.get_mut(&self.task_id()) {
            state.release_live();
            state.history_top_reached = false;
            state.list.set_follow_mode(FollowMode::Tail);
            state.list.scroll_to_end();
        }
        self.invalidate_transcript_list(cx);
        if let Some(viewport) = &self.transcript_viewport {
            viewport.update(cx, |view, cx| {
                view.cancel_minimap_jump();
                cx.notify();
            });
        }
        cx.notify();
    }
    fn back_to_bottom(&mut self, cx: &mut Context<Self>) {
        if !crate::native_motion::motion_allowed() {
            self.bottom_button_exit = None;
            self.finish_bottom_jump(cx);
            return;
        }
        if let Some(state) = self.transcripts.get_mut(&self.task_id()) {
            state.release_live();
            state.list.set_follow_mode(FollowMode::Normal);
        }
        let now = std::time::Instant::now();
        self.bottom_button_exit = Some(crate::composer_scroll::BottomButtonExit::new(now));
        self.bottom_jump = Some(crate::composer_scroll::BottomJump::new(now));
        cx.notify();
    }
    fn advance_bottom_jump(&mut self, now: std::time::Instant, cx: &mut Context<Self>) {
        let Some(jump) = &mut self.bottom_jump else {
            return;
        };
        let (ratio, done) = jump.step(now);
        if done {
            self.finish_bottom_jump(cx);
            return;
        }
        let height = self
            .decoration_bounds
            .working_anchor
            .get()
            .map(|bounds| bounds.size.height)
            .unwrap_or(px(180.));
        let hidden =
            crate::composer_scroll::composer_slide(self.composer_scroll_distance, height, false);
        if let Some(state) = self.transcripts.get_mut(&self.task_id()) {
            let distance = crate::composer_scroll::remaining_tail_distance(
                state.list.max_offset_for_scrollbar().y,
                state.list.scroll_px_offset_for_scrollbar().y,
                hidden,
            );
            let remaining = distance * ratio;
            state.list.scroll_by(distance - remaining);
            self.composer_scroll_distance = remaining;
        }
        self.invalidate_transcript_list(cx);
        cx.notify();
    }
    /// Programmatic editor writes emit no native change event. At the explicit
    /// send boundary, use the actual draft rather than a previous slash command.
    fn submit_current_slash_input(&mut self, cx: &mut Context<Self>) -> bool {
        let text = self.composer.read(cx).value().to_string();
        self.slash.update(cx, |slash, cx| {
            slash.sync_input(text, cx);
            slash.submit_typed_input(cx)
        })
    }
    fn send(&mut self, cx: &mut Context<Self>) {
        self.send_with_delivery_mode(None, true, cx);
    }
    pub(super) fn send_with_delivery_mode(
        &mut self,
        delivery_mode: Option<&str>,
        allow_slash_command: bool,
        cx: &mut Context<Self>,
    ) {
        if self.is_performance_fixture() {
            return;
        }
        if self
            .service
            .as_ref()
            .is_some_and(|service| !service.workspace_commands_ready())
        {
            self.error = Some(
                "Monitter is still connecting. Your draft is kept until the workspace is ready."
                    .into(),
            );
            cx.notify();
            return;
        }
        if self.busy || self.has_pending_user_question() {
            return;
        }
        self.voice.update(cx, |voice, cx| voice.cancel(cx));
        if allow_slash_command && self.submit_current_slash_input(cx) {
            return;
        }
        let id = self.task_id();
        let text = self.composer.read(cx).value().to_string();
        let attachment_ids = self.attachments.read(cx).ids();
        if self.attachments.read(cx).pending()
            || (text.trim().is_empty() && attachment_ids.is_empty())
        {
            return;
        }
        self.bottom_jump = None;
        self.composer_scroll_distance = gpui_kit::px(0.);
        if let Some(state) = self.transcripts.get_mut(&id) {
            state.list.set_follow_mode(FollowMode::Tail);
            state.release_live();
            state.list.scroll_to_end();
        }
        self.invalidate_transcript_list(cx);
        let mut args = json!({
            "taskId":id,
            "text":chat_slash::literal_prompt(&text),
            "attachmentIds":attachment_ids,
        });
        if let Some(delivery_mode) = delivery_mode {
            args["deliveryMode"] = json!(delivery_mode);
        }
        self.command("send_message", args, cx);
    }
}
impl ChatPane {
    fn update_pane_width(
        &mut self,
        width_design: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !width_design.is_finite() || width_design <= 0.0 {
            return;
        }
        let compact = width_design < COMPACT_DETAIL_BREAKPOINT;
        let scale = design::ui_scaled_px(1.).as_f32();
        let bottom_bar_changed =
            (self.pane_width_design * scale < 700.) != (width_design * scale < 700.);
        let changed = (self.pane_width_design - width_design).abs() >= 1.0
            || self.compact_detail != compact
            || bottom_bar_changed;
        if !changed {
            return;
        }
        if should_hide_detail_on_compact_entry(self.compact_detail, compact, self.companion_visible)
        {
            self.companion_visible = false;
        }
        let first_measurement = self.pane_width_design <= 0.0;
        let presentation_changed = self.compact_detail != compact;
        let restore_wide_width = !compact && (first_measurement || self.compact_detail);
        self.pane_width_design = width_design;
        self.compact_detail = compact;
        if first_measurement || presentation_changed {
            self.settle_secondary_sidebar_motion();
        }
        if restore_wide_width && self.companion_resize.read(cx).sizes().len() == 2 {
            let width = design::ui_px(
                self.companion_width
                    .clamp(260.0, wide_detail_max_width(width_design)),
                self.companion_scale,
            );
            self.companion_programmatic_resizes += 1;
            self.companion_resize
                .update(cx, |state, cx| state.resize_panel(1, width, window, cx));
        }
        cx.notify();
    }

    pub(super) fn secondary_sidebar_state(&self) -> NativeChatPanePreferences {
        use crate::companion_sidebar::DetailTab;
        NativeChatPanePreferences {
            visible: self.companion_saved_visible,
            width: self.companion_width,
            tab: match self.detail_tab {
                DetailTab::Details => NativeDetailTab::Details,
                DetailTab::Timeline => NativeDetailTab::Timeline,
                DetailTab::Events => NativeDetailTab::Events,
                DetailTab::Approvals => NativeDetailTab::Approvals,
                DetailTab::Subagents => NativeDetailTab::Subagents,
            },
        }
    }
    fn emit_secondary_sidebar_change(&self, cx: &mut Context<Self>) {
        cx.emit(ChatEvent::SecondarySidebarChanged {
            task_id: self.task_id(),
            state: self.secondary_sidebar_state(),
        });
    }
    pub(super) fn restore_secondary_sidebar(
        &mut self,
        saved: &NativeChatPanePreferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::companion_sidebar::DetailTab;
        self.companion_saved_visible = saved.visible;
        self.companion_visible = saved.visible && !self.compact_detail;
        self.companion_width = saved.width;
        self.detail_tab = match saved.tab {
            NativeDetailTab::Details => DetailTab::Details,
            NativeDetailTab::Timeline => DetailTab::Timeline,
            NativeDetailTab::Events => DetailTab::Events,
            NativeDetailTab::Approvals => DetailTab::Approvals,
            NativeDetailTab::Subagents => DetailTab::Subagents,
        };
        self.settle_secondary_sidebar_motion();
        if !self.compact_detail
            && self.pane_width_design > 0.0
            && self.companion_resize.read(cx).sizes().len() == 2
        {
            let width = design::ui_px(
                saved
                    .width
                    .min(wide_detail_max_width(self.pane_width_design)),
                self.companion_scale,
            );
            self.companion_programmatic_resizes += 1;
            self.companion_resize
                .update(cx, |state, cx| state.resize_panel(1, width, window, cx));
        }
        cx.notify();
    }

    fn settle_secondary_sidebar_motion(&mut self) {
        self.detail_motion
            .settle(self.companion_visible && self.pane_width_design > 0.0);
        // Native layout reports width after the first render. Keep that first
        // measured presentation settled too, rather than animating from zero.
        self.detail_motion_settle_pending = self.pane_width_design <= 0.0;
        self.detail_animation_frame = false;
        self.detail_tabs_motion
            .borrow_mut()
            .settle(self.detail_tab.index());
    }

    pub(super) fn toggle_companion(&mut self, cx: &mut Context<Self>) {
        self.companion_visible = !self.companion_visible;
        self.companion_saved_visible = self.companion_visible;
        self.emit_secondary_sidebar_change(cx);
        cx.notify();
    }

    pub(super) fn show_companion(&mut self, cx: &mut Context<Self>) {
        if !self.companion_visible {
            self.companion_visible = true;
            self.companion_saved_visible = true;
            self.emit_secondary_sidebar_change(cx);
            cx.notify();
        }
    }

    pub(super) fn set_composed_palette(
        &mut self,
        palette: design::Palette,
        cx: &mut Context<Self>,
    ) {
        if self.composed_palette != Some(palette) {
            self.composed_palette = Some(palette);
            cx.notify();
        }
    }

    pub(crate) fn deactivate_voice(&mut self, cx: &mut Context<Self>) {
        self.voice.update(cx, |voice, cx| voice.cancel(cx));
        self.conversation.update(cx, |voice, cx| voice.end(cx));
    }
    pub(crate) fn pause_voice(&mut self, cx: &mut Context<Self>) {
        self.voice.update(cx, |voice, cx| voice.cancel(cx));
        self.conversation.update(cx, |voice, cx| voice.pause(cx));
    }
    pub(crate) fn invalidate_removed_voice_messages(
        &mut self,
        removed: &HashSet<String>,
        cx: &mut Context<Self>,
    ) {
        self.conversation
            .update(cx, |voice, cx| voice.invalidate_removed(removed, cx));
    }
}

type StableRowRenderer =
    Rc<std::cell::RefCell<dyn FnMut(usize, &mut Window, &mut App, f32) -> AnyElement>>;
struct StableTranscriptList {
    state: ListState,
    rows: StableRowRenderer,
    minimap: Rc<Vec<minimap::Marker>>,
}
fn retain_transcript_list(
    retained: &mut Option<Entity<StableTranscriptList>>,
    state: ListState,
    rows: StableRowRenderer,
    minimap: Rc<Vec<minimap::Marker>>,
    cx: &mut App,
) {
    if let Some(cached) = retained.as_ref() {
        cached.update(cx, |list, cx| {
            list.state = state;
            list.rows = rows;
            list.minimap = minimap;
            cx.notify();
        });
    } else {
        *retained = Some(cx.new(|_| StableTranscriptList {
            state,
            rows,
            minimap,
        }));
    }
}
#[cfg(all(test, feature = "visual-export"))]
#[path = "chat_tree_click_tests.rs"]
mod tree_click_tests;
impl Render for StableTranscriptList {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows.clone();
        list(self.state.clone(), move |index, window, cx| {
            rows.borrow_mut()(index, window, cx, 1.)
        })
        .size_full()
    }
}

/// Every control below the composer shares its measured slide distance.
fn composer_scroll_stack(hidden: Pixels) -> Div {
    div()
        .relative()
        .w_full()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .mb(-hidden)
}

/// The floating jump control owns its pointer region, including its exit
/// animation when the child button is disabled. Do not click through it.
fn back_to_bottom_surface() -> Stateful<Div> {
    div()
        .id("chat-back-to-bottom-hit-surface")
        .debug_selector(|| "chat-back-to-bottom-hit-surface".into())
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

fn working_clearance_spacer(working: bool) -> impl IntoElement {
    div()
        .w_full()
        .h(px(if working { 48. } else { 0. }))
        .flex_shrink_0()
        .debug_selector(|| "working-clearance-spacer".into())
}

impl ChatPane {
    /// A hidden metadata publication may need to refresh controls on reveal
    /// without changing any input to the prepared transcript viewport.
    fn deferred_transcript_unchanged(&self) -> bool {
        self.deferred_publication.as_ref().is_none_or(|pending| {
            if pending.task_id != self.task_id()
                || !Rc::ptr_eq(&pending.snapshot, &self.snapshot)
                || !pending.context_unchanged
                || pending.reset
                || pending.history.is_some()
                || pending.history_dirty
                || pending.body_patches.is_some()
            {
                return false;
            }
            pending.boundary.as_ref().is_none_or(|next| {
                self.selected
                    .as_ref()
                    .and_then(|id| self.transcripts.get(id))
                    .is_some_and(|state| match (&state.boundary, next.as_deref()) {
                        (transcript::HistoryBoundary::Complete, None) => true,
                        (transcript::HistoryBoundary::More(old), Some(id)) => old == id,
                        _ => false,
                    })
            })
        })
    }
    /// Hidden transcript changes invalidate a previously prepared viewport.
    /// The owning workspace can requeue it before the next selection.
    pub(crate) fn retained_transcript_inputs_stale(&self) -> bool {
        self.transcript_viewport.is_some() && !self.deferred_transcript_unchanged()
    }
    /// A retained viewport is ready only when accepted history and its exact
    /// rendering inputs still match the prepared list.
    pub(crate) fn transcript_viewport_ready(&self, window: &Window, cx: &App) -> bool {
        if self.transcript_viewport.is_none() || !self.deferred_transcript_unchanged() {
            return false;
        }
        let history_ready = self
            .selected
            .as_ref()
            .and_then(|id| self.transcripts.get(id))
            .is_some_and(|state| self.latest_history_loaded || state.complete());
        let palette = self
            .composed_palette
            .unwrap_or_else(|| settings::palette(&self.snapshot["settings"], window.appearance()));
        history_ready
            && self.transcript_preparation_key.as_ref()
                == Some(&TranscriptPreparationKey::capture(
                    self,
                    palette,
                    cx.theme().font_family.clone(),
                    window.appearance(),
                ))
    }

    /// Content-free, opt-in switch diagnostics. The row count distinguishes a
    /// deliberately deferred large history from a stale retained viewport.
    pub(crate) fn transcript_viewport_readiness_diagnostic(
        &self,
        window: &Window,
        cx: &App,
    ) -> (&'static str, usize) {
        let state = self
            .selected
            .as_ref()
            .and_then(|id| self.transcripts.get(id));
        let row_count = state.map_or(0, |state| state.rows.len());
        if self.transcript_viewport.is_none() && row_count > 256 {
            return ("large_history_deferred", row_count);
        }
        if self.transcript_viewport.is_none() {
            return ("viewport_absent", row_count);
        }
        if !self.deferred_transcript_unchanged() {
            return ("deferred_publication", row_count);
        }
        let Some(state) = state else {
            return ("history_absent", row_count);
        };
        if !self.latest_history_loaded && !state.complete() {
            return ("history_pending", row_count);
        }
        if self.transcript_preparation_key.is_none() {
            return ("key_absent", row_count);
        }
        let palette = self
            .composed_palette
            .unwrap_or_else(|| settings::palette(&self.snapshot["settings"], window.appearance()));
        if self.transcript_preparation_key.as_ref()
            != Some(&TranscriptPreparationKey::capture(
                self,
                palette,
                cx.theme().font_family.clone(),
                window.appearance(),
            ))
        {
            return ("key_mismatch", row_count);
        }
        ("ready", row_count)
    }

    pub(crate) fn prepare_visible_transcript(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.transcript_viewport_ready(window, cx) {
            return true;
        }
        // Warm only a bounded initial page on a background workspace. A larger
        // retained history stays accessible and prepares on its real visible
        // render; the workspace records that case as deferred, never ready.
        const MAX_WARMUP_TIMELINE_ROWS: usize = 256;
        self.apply_deferred_publication(cx);
        let Some(state) = self
            .selected
            .as_ref()
            .and_then(|id| self.transcripts.get(id))
        else {
            return false;
        };
        if (!self.latest_history_loaded && !state.complete())
            || state.rows.len() > MAX_WARMUP_TIMELINE_ROWS
        {
            return false;
        }
        let palette = self
            .composed_palette
            .unwrap_or_else(|| settings::palette(&self.snapshot["settings"], window.appearance()));
        self.prepare_transcript_viewport(palette, window, cx);
        self.transcript_viewport_ready(window, cx)
    }

    fn prepare_transcript_viewport(
        &mut self,
        palette: design::Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let transcript_gap = transcript_block_gap(&self.snapshot["settings"]);
        let interface_font_ratio = self.snapshot["settings"]["interfaceFontSize"]
            .as_f64()
            .unwrap_or(14.)
            .clamp(8., 32.) as f32
            / 14.;
        let interface_family = cx.theme().font_family.clone();
        let (chat_family, chat_size, chat_weight, chat_line_height) =
            self.apply_chat_typography(cx);
        let render_snapshot = self.snapshot.clone();
        let agents = render_snapshot["agents"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let selected = render_snapshot["tasks"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|task| task["id"].as_str() == self.selected.as_deref());
        // Composer and decoration invalidations can render this ancestor. They
        // must not traverse, prune, regroup or replace the transcript renderer.
        let preparation_key = TranscriptPreparationKey::capture(
            self,
            palette,
            interface_family.clone(),
            window.appearance(),
        );
        if self.transcript_preparation_key.as_ref() != Some(&preparation_key)
            || self.transcript_viewport.is_none()
        {
            #[cfg(feature = "performance-profiling")]
            preparation_key.record_invalidation(
                self.transcript_preparation_key.as_ref(),
                self.transcript_viewport.is_none(),
            );
            #[cfg(any(test, feature = "performance-profiling"))]
            TRANSCRIPT_PREPARATIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let mut history_error = None;
            if let Some(task) = selected {
                let task_id = field(task, "id");
                let state = self.transcripts.entry(field(task, "id")).or_default();
                let approvals: Vec<_> = rows(&self.snapshot, "approvalRequests")
                    .into_iter()
                    .filter(|request| {
                        field(request, "taskId") == task_id
                            && (request["resolvedAt"].is_number()
                                || matches!(
                                    field(request, "status").as_str(),
                                    "approved" | "denied"
                                ))
                    })
                    .map(|request| transcript::ApprovalRow {
                        id: field(&request, "id"),
                        task_id: field(&request, "taskId"),
                        status: field(&request, "status"),
                        created_at: request["createdAt"].as_i64().unwrap_or(0),
                        resolved_at: request["resolvedAt"].as_i64(),
                        rule_id: request["ruleId"].as_str().map(str::to_owned),
                        summary: field(&request, "summary"),
                        tool: field(&request, "tool"),
                    })
                    .collect();
                state.set_compress_tools(
                    self.snapshot["settings"]["compressToolCalls"]
                        .as_bool()
                        .unwrap_or(false),
                );
                state.set_exchange_context(transcript::ExchangeContext::from_snapshot(
                    &self.snapshot,
                    &task_id,
                ));
                state.sync_projection(&approvals);
                let timeline_rows = state.projection.clone();
                let source_rows: Vec<_> = timeline_rows
                    .iter()
                    .enumerate()
                    .flat_map(|(index, item)| {
                        item.leaves().into_iter().map(move |leaf| (index, leaf))
                    })
                    .collect();
                let minimap_markers = if minimap_preference::enabled() {
                    Rc::new(minimap::prepare(timeline_rows.iter(), palette))
                } else {
                    Rc::default()
                };
                #[cfg(any(test, feature = "performance-profiling"))]
                TRANSCRIPT_PREPARED_ROWS.fetch_add(
                    timeline_rows.len() as u64,
                    std::sync::atomic::Ordering::Relaxed,
                );
                history_error = state
                    .error
                    .as_deref()
                    .and_then(connection_recovery::visible_error)
                    .map(str::to_owned);
                let history_top_reached = state.history_top_reached
                    && state.list.logical_scroll_top().item_ix == 0
                    && state.list.is_scrolled_to_end() == Some(false);
                let more_history = !state.complete();
                let history_loading = state.loading;
                let refreshing = self.refreshing;
                let user_name = field(&self.snapshot["settings"], "userName");
                let list_state = state.list.clone();
                let task_id = field(task, "id");
                let scroll_pane = cx.entity().downgrade();
                let scroll_task_id = task_id.clone();
                let scroll_event_generation = self.scroll_event_generation.clone();
                // Native user-scroll events replace the permanently visible pager row.
                // Defer before touching the list: its callback holds a RefCell borrow.
                list_state.set_scroll_handler(move |event, _, cx| {
                    if event.count == 0 {
                        return;
                    }
                    let near_top = event.is_scrolled && event.visible_range.start <= 2;
                    let at_bottom = !event.is_scrolled;
                    let reached_start = event.is_scrolled && event.visible_range.start == 0;
                    let generation = scroll_event_generation.get().wrapping_add(1);
                    scroll_event_generation.set(generation);
                    let latest_generation = scroll_event_generation.clone();
                    let pane = scroll_pane.clone();
                    let task_id = scroll_task_id.clone();
                    cx.defer(move |cx| {
                        let _ = pane.update(cx, |pane, cx| {
                            // Scroll callbacks are deferred because ListState still
                            // holds its internal borrow. Activity can update the
                            // transcript before this runs; never let an older
                            // at-bottom event reveal the composer after a newer
                            // user scroll has moved it away.
                            if latest_generation.get() != generation {
                                return;
                            }
                            if pane.selected.as_deref() != Some(task_id.as_str()) {
                                return;
                            }
                            if let Some(viewport) = &pane.transcript_viewport {
                                viewport.update(cx, |view, cx| {
                                    view.cancel_minimap_jump();
                                    view.repaint_scroll(cx);
                                });
                            }
                            let Some(state) = pane.transcripts.get_mut(&task_id) else {
                                return;
                            };
                            pane.bottom_jump = None;
                            // Viewport growth must not reattach tail-follow on its
                            // own. Only a user scroll reaching bottom or the jump
                            // button may resume it.
                            if !at_bottom {
                                state.list.set_follow_mode(FollowMode::Normal);
                            }
                            let height = pane
                                .decoration_bounds
                                .working_anchor
                                .get()
                                .map(|bounds| bounds.size.height)
                                .unwrap_or(px(180.));
                            let hidden = crate::composer_scroll::composer_slide(
                                pane.composer_scroll_distance,
                                height,
                                !crate::native_motion::motion_allowed(),
                            );
                            // If sliding the composer away would make the whole
                            // chat fit, the list would report "at bottom" on the
                            // next upward wheel tick and slide it straight back.
                            // Keep the composer in place for that short scroll,
                            // even when the first row grows to show its controls.
                            let max = state.list.max_offset_for_scrollbar().y;
                            let keep_visible = hidden == gpui_kit::px(0.)
                                && (state.history_top_reached
                                    || (max <= height && state.list.is_scrolled_to_end() == Some(false)));
                            let distance = if at_bottom || keep_visible {
                                gpui_kit::px(0.)
                            } else {
                                crate::composer_scroll::remaining_tail_distance(
                                    max,
                                    state.list.scroll_px_offset_for_scrollbar().y,
                                    hidden,
                                )
                            };
                            if pane.composer_scroll_distance != distance {
                                pane.composer_scroll_distance = distance;
                                cx.notify();
                            }
                            let at_start = reached_start
                                && state.list.logical_scroll_top().item_ix == 0
                                && state.list.is_scrolled_to_end() == Some(false);
                            if state.history_top_reached != at_start {
                                state.history_top_reached = at_start;
                                state.list.remeasure_items(0..1);
                                cx.notify();
                            }
                            if at_bottom && state.list.is_scrolled_to_end() != Some(false) {
                                if !state.list.is_following_tail() || state.has_pending_live() {
                                    state.release_live();
                                    state.list.set_follow_mode(FollowMode::Tail);
                                    state.list.scroll_to_end();
                                    cx.notify();
                                }
                            } else if near_top
                                && state.list.logical_scroll_top().item_ix <= 2
                                && state.list.is_scrolled_to_end() == Some(false)
                                && !state.loading
                                && !state.complete()
                                && state.error.is_none()
                            {
                                pane.load_earlier(cx);
                            }
                        });
                    });
                });
                let now_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|duration| duration.as_millis().min(i64::MAX as u128) as i64)
                    .unwrap_or_default();
                let mut previous_day = None;
                let date_breaks: HashMap<usize, String> = timeline_rows
                    .iter()
                    .enumerate()
                    .filter_map(|(index, item)| {
                        let at = item.at();
                        let day = crate::timestamps::local_datetime(at)?.date_naive();
                        if previous_day == Some(day) {
                            None
                        } else {
                            previous_day = Some(day);
                            Some((index, chat_date_label(at, now_ms)))
                        }
                    })
                    .collect();
                let task_snapshot = task.clone();
                let agents_snapshot = agents.to_vec();
                let visible_agent_ids: HashSet<String> = timeline_rows
                    .iter()
                    .flat_map(|item| item.leaves())
                    .filter_map(|item| match item {
                        transcript::ConversationItem::Message(message)
                            if field(message, "role") == "assistant" =>
                        {
                            let sender = field(message, "senderAgentId");
                            Some(if sender.is_empty() {
                                field(&task_snapshot, "agentId")
                            } else {
                                sender
                            })
                        }
                        _ => None,
                    })
                    .collect();
                let agent_images: HashMap<String, Arc<Image>> = agents_snapshot
                    .iter()
                    .filter(|agent| visible_agent_ids.contains(&field(agent, "id")))
                    .filter_map(|agent| {
                        agent_avatar(agent).map(|image| (field(agent, "id"), image))
                    })
                    .collect();
                let sharing_primary = field(&self.snapshot["sharing"]["primary"], "name");
                let input_request_ids: HashSet<String> = rows(&self.snapshot, "approvalRequests")
                    .into_iter()
                    .filter(|request| {
                        field(request, "taskId") == task_id
                            && request.get("input").is_some_and(|input| !input.is_null())
                    })
                    .map(|request| field(&request, "id"))
                    .collect();
                let approval_decisions: HashMap<String, String> =
                    rows(&self.snapshot, "approvalRequests")
                        .into_iter()
                        .filter(|request| field(request, "taskId") == task_id)
                        .map(|request| (field(&request, "id"), field(&request, "decision")))
                        .collect();
                let visible_ids = transcript::visible_projection_event_ids(timeline_rows.iter());
                self.activity_rows.retain(|id, _| visible_ids.contains(id));
                let visible_groups: HashSet<String> = timeline_rows
                    .iter()
                    .flat_map(|item| item.leaves())
                    .filter_map(|item| match item {
                        transcript::ConversationItem::ReasoningGroup(_) => Some(item.stable_key()),
                        transcript::ConversationItem::ToolGroup(_) => Some(item.stable_key()),
                        transcript::ConversationItem::ProcessGroup { .. } => {
                            Some(item.stable_key())
                        }
                        _ => None,
                    })
                    .collect();
                self.grouped_rows
                    .retain(|id, _| visible_groups.contains(id));
                let running = field(task, "status") == "running";
                let compressed = self.snapshot["settings"]["compressToolCalls"]
                    .as_bool()
                    .unwrap_or(false);
                let activity_changed = self.activity_projection_source.as_ref().is_none_or(
                    |(source, was_running, was_compressed)| {
                        !Rc::ptr_eq(source, &timeline_rows)
                            || *was_running != running
                            || *was_compressed != compressed
                    },
                );
                if activity_changed {
                    self.activity_projection_source =
                        Some((timeline_rows.clone(), running, compressed));
                }
                // Decorative clocks and composer input must not deep-clone every
                // retained process tree. Reconcile only committed projection changes.
                if let Some(service) = self.service.clone().filter(|_| activity_changed) {
                    let git_owner = cx.weak_entity();
                    let latest_input_at = timeline_rows
                        .iter()
                        .flat_map(|item| item.leaves())
                        .filter_map(|item| match item {
                            transcript::ConversationItem::Message(message)
                                if field(message, "taskId") == task_id =>
                            {
                                transcript::context_compaction_boundary_at(message)
                            }
                            _ => None,
                        })
                        .max();
                    for (index, item) in source_rows.iter().copied() {
                        let events: Vec<Rc<Value>> = match item {
                            transcript::ConversationItem::Activity(event) => vec![event.clone()],
                            transcript::ConversationItem::ReasoningGroup(events)
                            | transcript::ConversationItem::ToolGroup(events) => events.clone(),
                            transcript::ConversationItem::ProcessGroup { values, .. } => {
                                values.clone()
                            }
                            _ => vec![],
                        };
                        for event in &events {
                            let id = field(event, "id");
                            if let Some(row) = self.activity_rows.get(&id) {
                                row.update(cx, |row, cx| {
                                    row.set_list_item(list_state.clone(), index);
                                    row.set_git_owner(git_owner.clone());
                                    row.set_event(&task_id, event, cx);
                                });
                            } else {
                                let row = cx.new(|cx| {
                                    let mut row = run_activity::RunActivityRow::new(
                                        service.clone(),
                                        task_id.clone(),
                                        event,
                                        window,
                                        cx,
                                    );
                                    row.set_list_item(list_state.clone(), index);
                                    row.set_git_owner(git_owner.clone());
                                    row
                                });
                                self.activity_rows.insert(id, row);
                            }
                        }
                        let key = item.stable_key();
                        let group = match item {
                            transcript::ConversationItem::ReasoningGroup(events) => {
                                Some((events, run_activity::GroupMode::Reasoning))
                            }
                            transcript::ConversationItem::ToolGroup(events) => {
                                Some((events, run_activity::GroupMode::Tool))
                            }
                            transcript::ConversationItem::ProcessGroup { values, .. } => {
                                Some((values, run_activity::GroupMode::Process))
                            }
                            _ => None,
                        };
                        if let Some((events, mode)) = group {
                            let running = transcript::context_compaction_running(
                                field(task, "status") == "running",
                                events,
                                latest_input_at,
                            ) && latest_input_at.is_none_or(|boundary| {
                                events
                                    .iter()
                                    .filter_map(|event| event["createdAt"].as_i64())
                                    .max()
                                    .is_some_and(|at| at > boundary)
                            });
                            let entity = if let Some(entity) = self.grouped_rows.get(&key) {
                                entity.clone()
                            } else {
                                let entity = cx.new(|_| match mode {
                                    run_activity::GroupMode::Reasoning => {
                                        run_activity::RunActivityRow::for_reasoning(
                                            service.clone(),
                                            task_id.clone(),
                                            events.iter().map(|event| (**event).clone()).collect(),
                                            running,
                                        )
                                    }
                                    run_activity::GroupMode::Tool => {
                                        run_activity::RunActivityRow::for_tool(
                                            service.clone(),
                                            task_id.clone(),
                                            events.iter().map(|event| (**event).clone()).collect(),
                                            running,
                                            self.snapshot["settings"]["compressToolCalls"]
                                                .as_bool()
                                                .unwrap_or(false),
                                        )
                                    }
                                    _ => run_activity::RunActivityRow::for_process(
                                        service.clone(),
                                        task_id.clone(),
                                        events.iter().map(|event| (**event).clone()).collect(),
                                        vec![],
                                        running,
                                    ),
                                });
                                self.grouped_rows.insert(key.clone(), entity.clone());
                                entity
                            };
                            let children: Vec<_> = events
                                .iter()
                                .filter_map(|event| {
                                    let id = field(event, "id");
                                    self.activity_rows.get(&id).cloned().map(|row| (id, row))
                                })
                                .collect();
                            entity.update(cx, |row, cx| {
                            row.set_list_item(list_state.clone(), index);
                            row.set_git_owner(git_owner.clone());
                            row.set_group(&task_id, events.iter().map(|event| (**event).clone()).collect(), running, self.snapshot["settings"]["compressToolCalls"].as_bool().unwrap_or(false), cx);
                            row.set_detail_rows(children, cx);
                            if let transcript::ConversationItem::ProcessGroup { groups, approvals, .. } = item {
                                let branches = groups.iter().map(|group| match group {
                                    transcript::NestedGroup::Reasoning(events) => run_activity::ProcessBranch {
                                        mode: run_activity::GroupMode::Reasoning,
                                        events: events.iter().map(|event| (**event).clone()).collect(),
                                    },
                                    transcript::NestedGroup::Tool(events) => run_activity::ProcessBranch {
                                        mode: run_activity::GroupMode::Tool,
                                        events: events.iter().map(|event| (**event).clone()).collect(),
                                    },
                                }).collect();
                                let approvals = approvals.iter().map(|approval| json!({
                                    "id": approval.id,
                                    "status": approval.status,
                                    "ruleId": approval.rule_id,
                                    "createdAt": approval.at(),
                                    "displayLabel": approval_history_label(
                                        approval,
                                        input_request_ids.contains(&approval.id),
                                        approval_decisions.get(&approval.id).map(String::as_str).unwrap_or_default(),
                                    ),
                                })).collect();
                                row.set_process_tree(branches, approvals, cx);
                            } else if let transcript::ConversationItem::ToolGroup(events) = item {
                                row.set_process_tree(vec![run_activity::ProcessBranch {
                                    mode: run_activity::GroupMode::Tool,
                                    events: events.iter().map(|event| (**event).clone()).collect(),
                                }], vec![], cx);
                            }
                        });
                        }
                    }
                }
                let message_ids: HashSet<String> = source_rows
                    .iter()
                    .map(|&(_, item)| item)
                    .filter_map(|item| match item {
                        transcript::ConversationItem::Message(message)
                            if ["user", "assistant"].contains(&field(message, "role").as_str()) =>
                        {
                            Some(field(message, "id"))
                        }
                        _ => None,
                    })
                    .collect();
                self.response_details_expanded
                    .borrow_mut()
                    .retain(|id| message_ids.contains(id));
                let mut peer_details = self.peer_details_expanded.borrow_mut();
                if !peer_details.is_empty() {
                    let keys: HashSet<_> = source_rows
                        .iter()
                        .map(|&(_, item)| item.exchange_disclosure_key())
                        .filter(|key| peer_details.contains(key))
                        .collect();
                    peer_details.retain(|id| keys.contains(id));
                }
                drop(peer_details);
                self.message_action_focus
                    .retain(|id, _| message_ids.contains(id));
                self.copy_controls.retain(|id, _| message_ids.contains(id));
                self.cycle_summaries.retain(|id, _| message_ids.contains(id));
                let cycle_owner = cx.weak_entity();
                let cycle_summaries = self.cycle_summaries.clone();
                let copy_owner = cx.weak_entity();
                let copy_task = self.task_id();
                for (_, item) in source_rows.iter().copied() {
                    let transcript::ConversationItem::Message(message) = item else {
                        continue;
                    };
                    let id = field(message, "id");
                    let control = self.copy_controls.entry(id.clone()).or_insert_with(|| {
                        let owner = copy_owner.clone();
                        let task = copy_task.clone();
                        let message_id = id.clone();
                        cx.new(|_| {
                            copy_feedback::CopyFeedback::new(
                                id,
                                Rc::new(move |cx| {
                                    owner
                                        .update(cx, |pane, cx| {
                                            pane.copy_message_text(&task, &message_id, cx)
                                        })
                                        .unwrap_or(false)
                                }),
                            )
                        })
                    });
                    control.update(cx, |control, cx| {
                        control.set_disabled(field(message, "text").is_empty(), cx);
                        control.set_visible(self.dock_visible && !self.watcher.enabled, cx);
                    });
                }
                for id in &message_ids {
                    self.message_action_focus
                        .entry(id.clone())
                        .or_insert_with(|| cx.focus_handle());
                }
                let attachment_ids: HashSet<String> = timeline_rows
                    .iter()
                    .flat_map(|item| item.leaves())
                    .filter_map(|item| {
                        let transcript::ConversationItem::Message(message) = item else {
                            return None;
                        };
                        message["attachments"]
                            .as_array()
                            .filter(|items| !items.is_empty())
                            .map(|_| field(message, "id"))
                    })
                    .collect();
                self.message_attachment_rows
                    .retain(|id, _| attachment_ids.contains(id));
                if let Some(service) = self.service.clone() {
                    for (index, item) in source_rows.iter().copied() {
                        let transcript::ConversationItem::Message(message) = item else {
                            continue;
                        };
                        let Some(attachments) = message["attachments"]
                            .as_array()
                            .filter(|items| !items.is_empty())
                        else {
                            continue;
                        };
                        let entity = self
                            .message_attachment_rows
                            .entry(field(message, "id"))
                            .or_insert_with(|| {
                                cx.new(|cx| {
                                    message_attachments::MessageAttachments::new(
                                        service.clone(),
                                        attachments,
                                        cx,
                                    )
                                })
                            });
                        entity.update(cx, |row, cx| {
                            row.set_attachments(attachments, cx);
                            row.set_appearance(palette, cx);
                            row.set_list_item(list_state.clone(), index);
                        });
                    }
                }
                let browser_link_owner = cx.weak_entity();
                let message_attachment_rows = self.message_attachment_rows.clone();
                // Each live body owns its reveal timer. Character ticks invalidate
                // only its virtual row, never the full pane or backend snapshot.
                self.streaming_bodies
                    .retain(|id, _| message_ids.contains(id));
                let mut settled_streams: Vec<(usize, String)> = Vec::new();
                for (index, item) in source_rows.iter().copied() {
                    let transcript::ConversationItem::Message(message) = item else {
                        continue;
                    };
                    let id = field(message, "id");
                    if field(message, "role") != "assistant"
                        || (field(message, "streamStatus") != "streaming"
                            && !self.streaming_bodies.contains_key(&id)
                            && !crate::openui_output::has_output(message))
                    {
                        continue;
                    }
                    let id_key = id.clone();
                    let animate = self.streaming_bodies_initialized
                        && self.dock_visible
                        && !self.watcher.enabled;
                    let body = self.streaming_bodies.entry(id).or_insert_with(|| {
                        cx.new(|cx| {
                            crate::streaming_message::StreamingMessage::new(
                                message.clone(),
                                animate,
                                cx,
                            )
                        })
                    });
                    body.update(cx, |body, cx| {
                        body.set_link_owner(browser_link_owner.clone());
                        body.set_list_item(list_state.clone(), index);
                        body.set_visible(self.dock_visible && !self.watcher.enabled, cx);
                        body.set_message(message.clone(), cx);
                        body.set_palette(palette);
                    });
                    // OpenUI blocks are rendered by the retained body, so they
                    // never demote; plain finished prose can.
                    if field(message, "streamStatus") != "streaming"
                        && body.read(cx).is_settled()
                        && !crate::openui_output::has_output(message)
                    {
                        settled_streams.push((index, id_key));
                    }
                }
                // Finished plain-text bodies render identically through the
                // transcript's normal markdown path. Keep only the newest few
                // so a just-completed reply never swaps mid-view; release the
                // rest (TextViewState, parse tasks, source) instead of pinning
                // one retained entity per message ever streamed.
                if settled_streams.len() > MAX_RETAINED_FINISHED_STREAMS {
                    settled_streams.sort_by_key(|(index, _)| std::cmp::Reverse(*index));
                    for (_, id) in settled_streams.split_off(MAX_RETAINED_FINISHED_STREAMS) {
                        self.streaming_bodies.remove(&id);
                    }
                }
                self.streaming_bodies_initialized = true;
                let streaming_bodies = self.streaming_bodies.clone();
                let message_action_focus = self.message_action_focus.clone();
                let copy_controls = self.copy_controls.clone();
                let expanded_system_prompt = self.expanded_system_prompt.clone();
                let response_details_expanded = self.response_details_expanded.clone();
                let peer_details_expanded = self.peer_details_expanded.clone();
                let activities = self.activity_rows.clone();
                let grouped = self.grouped_rows.clone();
                let pane = cx.entity().downgrade();
                let message_settings = self.snapshot["settings"].clone();
                let message_appearance = window.appearance();
                let bubble_radius = preparation_key.bubble_radius;
                let transcript_geometry = self.transcript_geometry.clone();
                let interface_family = interface_family.clone();
                let exchange_tasks = rows(&self.snapshot, "tasks")
                    .iter()
                    .map(|task| field(task, "id"))
                    .collect::<std::collections::HashSet<_>>();
                let collaborations_snapshot: HashMap<String, Value> =
                    rows(&self.snapshot, "collaborations")
                        .iter()
                        .map(|item| (field(item, "id"), (*item).clone()))
                        .collect();
                let mut collaboration_steps: HashMap<String, Vec<(i64, String)>> = HashMap::new();
                for &(_, row) in &source_rows {
                    if let transcript::ConversationItem::Activity(step) = row {
                        if field(step, "kind") == "collaboration" {
                            if let Some(time) =
                                step["createdAt"].as_i64().filter(|time| *time > 0)
                            {
                                let detail = field(step, "detail");
                                if !detail.is_empty() {
                                    collaboration_steps
                                        .entry(detail)
                                        .or_default()
                                        .push((time, field(step, "title")));
                                }
                            }
                        }
                    }
                }
                drop(source_rows);
                let preview_attachment_rows: Rc<
                    std::cell::RefCell<
                        HashMap<(String, u32), Entity<message_attachments::MessageAttachments>>,
                    >,
                > = Rc::new(std::cell::RefCell::new(HashMap::new()));
                let row_renderer: StableRowRenderer = Rc::new(std::cell::RefCell::new(
                    move |index: usize, _: &mut Window, cx: &mut App, scale: f32| {
                        // Preview uses the same message tree, scaled in both pixel and rem units.
                        let px = |value: f32| design::ui_scaled_px(value * scale);
                        let preview = scale != 1.;
                        let Some(projected_row) = timeline_rows.get(index) else {
                            return div().into_any_element();
                        };
                        // Consecutive activity disclosures form one compact visual block.
                        // Keep normal density spacing around prose, approvals and dates.
                        let compact_activity = |item: &transcript::ConversationItem| match item {
                            transcript::ConversationItem::ExchangeGroup { .. }
                            | transcript::ConversationItem::ReasoningGroup(_)
                            | transcript::ConversationItem::ToolGroup(_)
                            | transcript::ConversationItem::ProcessGroup { .. } => true,
                            transcript::ConversationItem::Activity(event) => matches!(
                                event["kind"].as_str(),
                                Some("tool" | "reasoning" | "collaboration" | "subagent")
                            ),
                            transcript::ConversationItem::Message(message) => {
                                message_presentation::origin(message)
                                    == message_presentation::Origin::Peer
                                    || message["collaborationId"]
                                        .as_str()
                                        .is_some_and(|id| !id.is_empty())
                            }
                            _ => false,
                        };
                        let joins_previous = index > 0
                            && !date_breaks.contains_key(&index)
                            && timeline_rows.get(index - 1).is_some_and(|previous| {
                                ordinary_message_run_pair(
                                    previous,
                                    projected_row,
                                    &field(&task_snapshot, "agentId"),
                                    &sharing_primary,
                                )
                            });
                        let joins_next = !date_breaks.contains_key(&(index + 1))
                            && timeline_rows.get(index + 1).is_some_and(|next| {
                                ordinary_message_run_pair(
                                    projected_row,
                                    next,
                                    &field(&task_snapshot, "agentId"),
                                    &sharing_primary,
                                )
                            });
                        let transcript_gap = if joins_next {
                            2.
                        } else if compact_activity(projected_row)
                            && timeline_rows.get(index + 1).is_some_and(compact_activity)
                            && !date_breaks.contains_key(&(index + 1))
                        {
                            0.
                        } else {
                            transcript_gap
                        };
                        let render_item = |timeline_row: &transcript::ConversationItem,
                                           group_member: bool,
                                           cx: &mut App| {
                            (|| {
                                let geometry = transcript_geometry.get();
                                let bubble_width = geometry.bubble_fraction();
                                let date_break = date_breaks
                                    .get(&index)
                                    .filter(|_| !preview && !group_member)
                                    .cloned();
                                let message = match timeline_row {
                                    transcript::ConversationItem::ExchangeGroup { .. } => {
                                        return div().into_any_element();
                                    }
                                    transcript::ConversationItem::Activity(event) => {
                                        if field(event, "kind") == "collaboration" {
                                            let event_id = field(event, "id");
                                            let disclosure_id = format!("event:{event_id}");
                                            let collaboration = collaborations_snapshot
                                                .get(&field(event, "detail"));
                                            let task_id = field(&task_snapshot, "id");
                                            let outgoing = collaboration.is_some_and(|item| {
                                                field(item, "fromTaskId") == task_id
                                            });
                                            let is_reply = matches!(
                                                field(event, "title").as_str(),
                                                "Collaboration completed" | "Collaboration error"
                                            );
                                            let agent_id = collaboration
                                                .map(|item| {
                                                    field(
                                                        item,
                                                        if outgoing {
                                                            "toAgentId"
                                                        } else {
                                                            "fromAgentId"
                                                        },
                                                    )
                                                })
                                                .unwrap_or_default();
                                            let agent_name = agents_snapshot
                                                .iter()
                                                .find(|agent| field(agent, "id") == agent_id)
                                                .map(|agent| field(agent, "name"))
                                                .filter(|name| !name.is_empty())
                                                .unwrap_or_else(|| "Unknown peer".into());
                                            let expanded = peer_details_expanded
                                                .borrow()
                                                .contains(&disclosure_id);
                                            let toggle_pane = pane.clone();
                                            let toggle_id = disclosure_id.clone();
                                            let mut exchange = agent_exchange::project(
                                                collaboration,
                                                &task_id,
                                                "",
                                                Some(&agent_name),
                                                event["createdAt"].as_i64(),
                                            );
                                            if is_reply
                                                && exchange.direction
                                                    == agent_exchange::Direction::Outgoing
                                            {
                                                exchange.direction =
                                                    agent_exchange::Direction::Incoming;
                                            }
                                            exchange.status = field(event, "title");
                                            if let Some(steps) =
                                                collaboration_steps.get(&field(event, "detail"))
                                            {
                                                exchange.steps.extend(steps.iter().cloned());
                                            }
                                            let mut details = div()
                                                .w_full()
                                                .min_w_0()
                                                .flex()
                                                .flex_col()
                                                .gap(px(8.));
                                            if let Some(item) = collaboration {
                                                for (key, label) in [
                                                    ("text", "Asked"),
                                                    ("result", "Replied"),
                                                    ("error", "Error"),
                                                ] {
                                                    let value = field(item, key);
                                                    if !value.is_empty() {
                                                        details = details.child(
                                                            div()
                                                                .min_w_0()
                                                                .whitespace_normal()
                                                                .child(format!("{label}: {value}")),
                                                        );
                                                    }
                                                }
                                                let peer_task = field(
                                                    item,
                                                    if outgoing {
                                                        "toTaskId"
                                                    } else {
                                                        "fromTaskId"
                                                    },
                                                );
                                                if !peer_task.is_empty()
                                                    && exchange_tasks.contains(&peer_task)
                                                    && peer_task != task_id
                                                {
                                                    let open = pane.clone();
                                                    details = details.child(
                                                        Button::new(SharedString::from(format!(
                                                            "exchange-open-{event_id}"
                                                        )))
                                                        .ghost()
                                                        .compact()
                                                        .with_size(Size::XSmall)
                                                        .self_start()
                                                        .h(px(22.))
                                                        .px(px(5.))
                                                        .text_size(px(11.))
                                                        .font_weight(FontWeight::NORMAL)
                                                        .text_color(rgb(palette.muted))
                                                        .label("Open peer pane")
                                                        .on_click(move |_, _, cx| {
                                                            let _ = open.update(cx, |_, cx| {
                                                                cx.emit(ChatEvent::OpenTask(
                                                                    peer_task.clone(),
                                                                ))
                                                            });
                                                        }),
                                                    );
                                                }
                                            }
                                            if group_member {
                                                if let Some(record) = collaboration {
                                                    let endpoint = field(
                                                        record,
                                                        if outgoing {
                                                            "toTaskId"
                                                        } else {
                                                            "fromTaskId"
                                                        },
                                                    );
                                                    if !endpoint.is_empty() {
                                                        exchange.peer = format!(
                                                            "{} · task {}",
                                                            exchange.peer, endpoint
                                                        );
                                                    }
                                                }
                                                return agent_exchange::render_step(
                                                    exchange,
                                                    event_id.clone(),
                                                    palette,
                                                    details.into_any_element(),
                                                )
                                                .into_any_element();
                                            }
                                            let bubble = agent_exchange::render(
                                                exchange,
                                                event_id.clone(),
                                                format!("collaboration-toggle-{event_id}"),
                                                format!("collaboration-status-{event_id}"),
                                                expanded,
                                                palette,
                                                details.into_any_element(),
                                                move |_, _, cx| {
                                                    let _ = toggle_pane.update(cx, |pane, cx| {
                                                        let mut set =
                                                            pane.peer_details_expanded.borrow_mut();
                                                        if !set.remove(&toggle_id) {
                                                            set.insert(toggle_id.clone());
                                                        }
                                                        drop(set);
                                                        if let Some(state) =
                                                            pane.transcripts.get(&pane.task_id())
                                                        {
                                                            if let Some(row) = state
                                                                .source_index(&format!(
                                                                    "activity:{}",
                                                                    toggle_id
                                                                        .strip_prefix("event:")
                                                                        .unwrap_or(&toggle_id)
                                                                ))
                                                                .filter(|row| {
                                                                    *row < state.list.item_count()
                                                                })
                                                            {
                                                                state.list.splice(row..row + 1, 1);
                                                            }
                                                        }
                                                        pane.invalidate_transcript_list(cx);
                                                    });
                                                },
                                            )
                                            .debug_selector({
                                                let id = event_id.clone();
                                                move || format!("collaboration-event-{id}")
                                            });
                                            let mut wrapped = div().w_full().pb(if joins_next { gpui_kit::px(2. * scale) } else { px(transcript_gap) });
                                            if let Some(label) = date_break.as_deref() {
                                                wrapped =
                                                    wrapped.child(date_separator(label, palette));
                                            }
                                            return agent_transcript_column(wrapped.child(bubble));
                                        }
                                        let row = activities
                                            .get(&field(event, "id"))
                                            .map(|row| {
                                                div().w_full().child(row.clone()).into_any_element()
                                            })
                                            .unwrap_or_else(|| {
                                                div()
                                                    .child(field(event, "title"))
                                                    .into_any_element()
                                            });
                                        // List measures each top-level item as a root; keep
                                        // its trailing separator in the measured height so
                                        // the next virtualized entry starts after the gap.
                                        let mut wrapped = div().w_full().pb(if joins_next { gpui_kit::px(2. * scale) } else { px(transcript_gap) });
                                        if let Some(label) = date_break.as_deref() {
                                            wrapped = wrapped.child(date_separator(label, palette));
                                        }
                                        return if group_member {
                                            wrapped.child(row).into_any_element()
                                        } else {
                                            agent_transcript_column(wrapped.child(row))
                                        };
                                    }
                                    transcript::ConversationItem::ReasoningGroup(_)
                                    | transcript::ConversationItem::ToolGroup(_)
                                    | transcript::ConversationItem::ProcessGroup { .. } => {
                                        let row = grouped
                                            .get(&timeline_row.stable_key())
                                            .map(|row| {
                                                div().w_full().child(row.clone()).into_any_element()
                                            })
                                            .unwrap_or_else(|| div().into_any_element());
                                        let mut wrapped = div().w_full().pb(if joins_next { gpui_kit::px(2. * scale) } else { px(transcript_gap) });
                                        if let Some(label) = date_break.as_deref() {
                                            wrapped = wrapped.child(date_separator(label, palette));
                                        }
                                        return if group_member {
                                            wrapped.child(row).into_any_element()
                                        } else {
                                            agent_transcript_column(wrapped.child(row))
                                        };
                                    }
                                    transcript::ConversationItem::Approval(approval) => {
                                        let mut row = div()
                                            .w_full()
                                            .px_3()
                                            .py_2()
                                            .rounded_md()
                                            .bg(design::raised_surface_color(palette.panel))
                                            .border_1()
                                            .border_color(rgb(palette.line))
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(px(11.))
                                                    .text_color(rgb(palette.ink))
                                                    .child(approval_history_label(
                                                        approval,
                                                        input_request_ids.contains(&approval.id),
                                                        approval_decisions
                                                            .get(&approval.id)
                                                            .map(String::as_str)
                                                            .unwrap_or_default(),
                                                    )),
                                            );
                                        if let Some(timestamp) =
                                            crate::timestamps::local_datetime(approval.at())
                                        {
                                            row = row.child(
                                                div()
                                                    .text_size(px(10.))
                                                    .text_color(rgb(palette.muted))
                                                    .child(
                                                        timestamp.format("%-I:%M %P").to_string(),
                                                    ),
                                            );
                                        }
                                        let mut wrapped = div().w_full().pb(if joins_next { gpui_kit::px(2. * scale) } else { px(transcript_gap) });
                                        if let Some(label) = date_break.as_deref() {
                                            wrapped = wrapped.child(date_separator(label, palette));
                                        }
                                        return transcript_column(wrapped.child(row));
                                    }
                                    transcript::ConversationItem::Message(message) => message,
                                };
                                if field(message, "role") == "user" && field(message, "phase") == "orchestrator_cycle" {
                                    let message_id = field(message, "id");
                                    let task_id = field(&task_snapshot, "id");
                                    let owner = cycle_owner.clone();
                                    let summary = cycle_summaries.get(&message_id).cloned();
                                    let click_id = message_id.clone();
                                    let info_selector_id = message_id.clone();
                                    let selector_id = message_id.clone();
                                    let mut bubble = div().debug_selector(move || format!("orchestrator-cycle-{selector_id}"))
                                        .flex().flex_col().gap_1().px_3().py_2().rounded_md()
                                        .bg(rgb(palette.panel)).text_color(rgb(palette.muted)).text_size(px(12.))
                                        .child(div().flex().items_center().gap_2().when_some(message["externalMcpSenderName"].as_str(), |row, name| row.child(format!("🤖 Agent: {name}"))).child("Orchestrator cycle ran")
                                            .child(div().debug_selector(move || format!("orchestrator-cycle-info-{info_selector_id}"))
                                              .child(Button::new(SharedString::from(format!("cycle-info-{message_id}")))
                                                .icon(IconName::Info).ghost().compact()
                                                .accessibility_label("Summarize orchestrator cycle")
                                                .tooltip(if summary.is_some() { "Hide cycle summary" } else { "Summarize orchestrator cycle" })
                                                .on_click(move |_, _, cx| { let _ = owner.update(cx, |pane, cx| pane.toggle_cycle_summary(task_id.clone(), click_id.clone(), cx)); }))));
                                    if let Some(summary) = summary {
                                        let text = match summary { None => "Summarizing…".to_owned(), Some(Ok(text)) => text, Some(Err(error)) => format!("Could not summarize: {error}") };
                                        bubble = bubble.child(div().text_color(rgb(palette.ink)).child(text));
                                    }
                                    let mut wrapped = div().w_full().pb(if joins_next { gpui_kit::px(2. * scale) } else { px(transcript_gap) });
                                    if let Some(label) = date_break.as_deref() { wrapped = wrapped.child(date_separator(label, palette)); }
                                    return transcript_column(wrapped.child(bubble));
                                }
                                if let Some(divider) =
                                    system_divider::render(message, &message_settings, palette)
                                {
                                    let mut wrapper = div().w_full().pb(if joins_next { gpui_kit::px(2. * scale) } else { px(transcript_gap) });
                                    if let Some(label) = date_break.as_deref() {
                                        wrapper = wrapper.child(date_separator(label, palette));
                                    }
                                    return transcript_column(wrapper.child(divider));
                                }
                                let origin = message_presentation::origin(message);
                                let peer = origin == message_presentation::Origin::Peer;
                                let user = origin == message_presentation::Origin::User;
                                let system = origin == message_presentation::Origin::System;
                                let message_id = field(message, "id");
                                let prompt = system && message_presentation::is_system_prompt(message);
                                let prompt_expanded = prompt
                                    && expanded_system_prompt.borrow().as_ref()
                                        .is_some_and(|open| open.message_id == message_id);
                                let prompt_collapsed = prompt && !prompt_expanded;
                                let auxiliary = peer || system;
                                let peer_comm = peer
                                    || (system && !field(message, "collaborationId").is_empty());
                                let neutral = message_presentation::neutral_colours(palette);
                                let final_answer =
                                    !auxiliary && field(message, "phase") == "final_answer";
                                let message_agent_id = field(message, "senderAgentId");
                                let message_agent = if !message_agent_id.is_empty() {
                                    agents_snapshot
                                        .iter()
                                        .find(|agent| field(agent, "id") == message_agent_id)
                                } else if field(message, "role") == "assistant" {
                                    agents_snapshot.iter().find(|agent| {
                                        field(agent, "id") == field(&task_snapshot, "agentId")
                                    })
                                } else {
                                    None
                                };
                                let mcp_sender = message["externalMcpSenderName"].as_str().filter(|_| user);
                                let (operator_name, visible_text) = if user && mcp_sender.is_none() {
                                    split_operator_message(&field(message, "text"))
                                } else if prompt_collapsed {
                                    (None, String::new())
                                } else {
                                    (None, field(message, "text"))
                                };
                                let stream_presentation =
                                    message_stream_presentation(message, &visible_text);
                                let streaming_body = streaming_bodies
                                    .get(&field(message, "id"))
                                    .filter(|_| !preview)
                                    .cloned();
                                let participant_name = operator_name.as_deref().or_else(|| {
                                    (user && mcp_sender.is_none() && !sharing_primary.is_empty())
                                        .then_some(sharing_primary.as_str())
                                });
                                let participant_colour = participant_name.map(operator_colour);
                                let label = if let Some(name) = mcp_sender {
                                    format!("Agent: {name}")
                                } else if peer_comm {
                                    message_presentation::peer_label(
                                        message,
                                        message_agent.map(|agent| field(agent, "name")).as_deref(),
                                    )
                                } else if user {
                                    operator_name
                                        .clone()
                                        .filter(|name| !name.is_empty())
                                        .or_else(|| {
                                            (!sharing_primary.is_empty())
                                                .then(|| sharing_primary.clone())
                                        })
                                        .unwrap_or_else(|| {
                                            if user_name.is_empty() {
                                                "You".into()
                                            } else {
                                                user_name.clone()
                                            }
                                        })
                                } else if system {
                                    "System".into()
                                } else if let Some(agent) = message_agent {
                                    field(agent, "name")
                                } else if !message_agent_id.is_empty() {
                                    "Agent".into()
                                } else {
                                    let archived = field(&task_snapshot, "archivedAgentName");
                                    if archived.is_empty() {
                                        "Agent".into()
                                    } else {
                                        archived
                                    }
                                };
                                let timestamp = message["createdAt"].as_i64().unwrap_or(0);
                                let mut metadata = div()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .mb_1()
                                    .font_family(interface_family.clone())
                                    .text_size(px(11. * interface_font_ratio))
                                    .line_height(px(14.3 * interface_font_ratio))
                                    .font_weight(FontWeight::SEMIBOLD);
                                if mcp_sender.is_some() {
                                    metadata = metadata.child(Icon::new(IconName::Bot).size(px(17.)).text_color(rgb(palette.ink)));
                                } else if !joins_previous && user {
                                    if participant_name.is_some() {
                                        let fill = mix_rgb(
                                            palette.panel,
                                            participant_colour.unwrap_or(palette.accent),
                                            0.25,
                                        );
                                        metadata = metadata.child(
                                            div()
                                                .w(px(21.))
                                                .h(px(21.))
                                                .rounded_md()
                                                .bg(rgb(fill))
                                                .text_color(rgb(design::avatar_foreground(fill)))
                                                .text_size(px(10.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(
                                                    label
                                                        .chars()
                                                        .next()
                                                        .unwrap_or('?')
                                                        .to_uppercase()
                                                        .to_string(),
                                                ),
                                        );
                                    }
                                } else if let Some(agent) = message_agent.filter(|_| !auxiliary && !joins_previous && !user) {
                                    let avatar = agent_images.get(&field(agent, "id")).cloned();
                                    if let Some(avatar) = avatar {
                                        metadata = metadata
                                            .child(img(avatar).w(px(21.)).h(px(21.)).rounded_md());
                                    } else if field(agent, "provider").eq_ignore_ascii_case("mona")
                                        || field(agent, "model").eq_ignore_ascii_case("mona")
                                    {
                                        metadata = metadata.child(
                                            div()
                                                .w(px(21.))
                                                .h(px(21.))
                                                .rounded_md()
                                                .bg(rgb(palette.accent))
                                                .text_color(rgb(design::avatar_foreground(palette.accent)))
                                                .text_size(px(11.))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child("M"),
                                        );
                                    } else if let Some(mark) = branding::provider_for_ink(
                                        &field(agent, "provider"),
                                        &field(agent, "model"),
                                        palette.ink,
                                    ) {
                                        metadata = metadata
                                            .child(img(mark).w(px(21.)).h(px(21.)).rounded_md());
                                    } else {
                                        let provider = field(agent, "provider");
                                        let mark = provider
                                            .chars()
                                            .take(2)
                                            .collect::<String>()
                                            .to_uppercase();
                                        let fill = design::parse_color(
                                            &field(agent, "color"), palette.accent,
                                        );
                                        metadata = metadata.child(
                                            div()
                                                .w(px(21.))
                                                .h(px(21.))
                                                .rounded_md()
                                                .bg(rgb(fill))
                                                .text_color(rgb(design::avatar_foreground(fill)))
                                                .text_size(px(10.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(mark),
                                        );
                                    }
                                }
                                let origin_label = div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(11. * interface_font_ratio))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(if auxiliary {
                                        neutral.ink
                                    } else {
                                        palette.ink
                                    }))
                                    .child(label.clone());
                                #[cfg(test)]
                                let origin_label = {
                                    let id = field(message, "id");
                                    let label = label.clone();
                                    origin_label.debug_selector(move || {
                                        format!("message-origin-{id}-{label}")
                                    })
                                };
                                if prompt {
                                    let owner = pane.clone();
                                    let id = message_id.clone();
                                    let selector = format!("system-prompt-toggle-{id}");
                                    let action = if prompt_expanded {
                                        "Collapse system prompt"
                                    } else {
                                        "Expand system prompt"
                                    };
                                    let started = div()
                                        .flex_1()
                                        .min_w_0()
                                        .whitespace_normal()
                                        .font_family(chat_family.clone())
                                        .font_weight(chat_weight)
                                        .text_size(px(chat_size))
                                        .line_height(px(chat_size * 1.35))
                                        .child(message_presentation::session_start_label(&task_snapshot, message));
                                    #[cfg(test)]
                                    let started = {
                                        let id = id.clone();
                                        started.debug_selector(move || format!("session-start-{id}"))
                                    };
                                    metadata = metadata.mb_0().child(started).child(
                                        Button::new(SharedString::from(selector.clone()))
                                            .debug_selector(move || selector.clone())
                                            .ghost()
                                            .with_size(px(24.))
                                            .flex_shrink_0()
                                            .icon(IconName::Info)
                                            .accessibility_label(action)
                                            .tooltip(action)
                                            .on_click(move |_, _, cx| {
                                                let _ = owner.update(cx, |pane, cx| {
                                                    pane.toggle_system_prompt(&id, cx);
                                                });
                                            }),
                                    );
                                } else if !joins_previous {
                                    metadata = metadata.child(origin_label);
                                }
                                #[cfg(test)]
                                {
                                    let id = field(message, "id");
                                    metadata = metadata
                                        .debug_selector(move || format!("message-identity-{id}"));
                                }
                                let peer_expanded =
                                    peer_details_expanded.borrow().contains(&message_id);
                                let group: SharedString =
                                    format!("message-actions-{message_id}").into();
                                let mut continuation_actions = None;
                                if !preview && message_action_focus.contains_key(&message_id) {
                                    let reply_message = message_id.clone();
                                    let reply_author = label.clone();
                                    let reply_task = field(&task_snapshot, "id");
                                    let fork_task = reply_task.clone();
                                    let fork_message = message_id.clone();
                                    let reply_pane = pane.clone();
                                    let fork_pane = pane.clone();
                                    let actions = div()
                                        .id(SharedString::from(format!(
                                            "message-action-strip-{message_id}"
                                        )))
                                        .flex()
                                        .flex_shrink_0()
                                        .items_center()
                                        .gap(px(2.))
                                        .max_w(px(0.))
                                        .opacity(0.)
                                        .overflow_hidden()
                                        .group_hover(group.clone(), |style| {
                                            style.max_w(px(76.)).opacity(1.)
                                        })
                                        .children(copy_controls.get(&message_id).cloned())
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "reply-message-{message_id}"
                                            )))
                                            .ghost()
                                            .compact()
                                            .w(px(23.))
                                            .h(px(23.))
                                            .p_0()
                                            .icon(Icon::new(IconName::Reply).size(px(14.)))
                                            .disabled(visible_text.is_empty())
                                            .accessibility_label("Attach message to reply")
                                            .tooltip("Attach message to reply")
                                            .on_click(move |_, window, cx| {
                                                let _ = reply_pane.update(cx, |pane, cx| {
                                                    if pane.task_id() != reply_task {
                                                        return;
                                                    }
                                                    let Some((author, text)) = pane
                                                        .transcripts
                                                        .get(&reply_task)
                                                        .and_then(|state| {
                                                            current_reply_content(
                                                                state.messages.iter(),
                                                                &reply_message,
                                                                &reply_author,
                                                            )
                                                        })
                                                    else {
                                                        return;
                                                    };
                                                    pane.attachments.update(
                                                        cx,
                                                        |attachments, cx| {
                                                            attachments.attach_message_text(
                                                                &author, &text, cx,
                                                            );
                                                        },
                                                    );
                                                    pane.composer
                                                        .read(cx)
                                                        .focus_handle(cx)
                                                        .focus(window, cx);
                                                });
                                            }),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "fork-message-{message_id}"
                                            )))
                                            .ghost()
                                            .compact()
                                            .w(px(23.))
                                            .h(px(23.))
                                            .p_0()
                                            .icon(Icon::new(IconName::GitFork).size(px(13.)))
                                            .disabled(field(message, "streamStatus") == "streaming")
                                            .accessibility_label("Fork chat through this message")
                                            .tooltip("Fork chat through this message")
                                            .on_click(move |_, window, cx| {
                                                let _ = fork_pane.update(cx, |pane, cx| {
                                                    pane.open_message_fork(
                                                        fork_task.clone(),
                                                        fork_message.clone(),
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            }),
                                        );
                                    #[cfg(test)]
                                    let actions = {
                                        let id = message_id.clone();
                                        actions.debug_selector(move || format!("message-actions-{id}"))
                                    };
                                    if joins_previous {
                                        continuation_actions = Some(actions.absolute().top_0().right_0());
                                    } else {
                                        metadata = metadata.child(actions);
                                    }
                                }
                                if !prompt && !joins_previous && crate::timestamps::local_datetime(timestamp).is_some() {
                                    let timestamp_label = div()
                                            .ml_auto()
                                            .flex_shrink_0()
                                            .whitespace_nowrap()
                                            .font_family(design::FONT_MONO)
                                            .font_weight(FontWeight::NORMAL)
                                            .text_size(px(10. * interface_font_ratio))
                                            .line_height(px(13. * interface_font_ratio))
                                            .text_color(rgb(palette.muted))
                                            .child(chat_time_label(timestamp, now_ms));
                                    #[cfg(test)]
                                    let timestamp_label = {
                                        let id = message_id.clone();
                                        timestamp_label.debug_selector(move || format!("message-time-{id}"))
                                    };
                                    metadata = metadata.child(timestamp_label);
                                }
                                let (bubble_metadata, full_width_metadata) =
                                    if joins_previous {
                                        (None, None)
                                    } else if user || auxiliary || final_answer || joins_next {
                                        (Some(metadata), None)
                                    } else {
                                        (None, Some(metadata))
                                    };
                                // Joined assistant panels share the full reading width used by final answers.
                                let full_width = final_answer
                                    || auxiliary
                                    || (!user && (joins_previous || joins_next));
                                let mut bubble = div()
                                    .w(relative(if full_width {
                                        1.0
                                    } else {
                                        bubble_width
                                    }))
                                    .min_w_0()
                                    .max_w_full()
                                    .flex_shrink_1()
                                    .flex()
                                    .flex_col();
                                if auxiliary && !peer_comm {
                                    bubble = bubble.opacity(0.6).hover(|style| style.opacity(1.));
                                }
                                #[cfg(test)]
                                {
                                    let id = message_id.clone();
                                    bubble = bubble.debug_selector(move || {
                                        if peer {
                                            format!("peer-message-{id}")
                                        } else if system {
                                            format!("system-message-{id}")
                                        } else {
                                            format!("message-bubble-{id}")
                                        }
                                    });
                                }
                                let body_scale = if auxiliary && !prompt { 0.86 } else { 1. };
                                let mut body = div()
                                    .id(SharedString::from(format!("message-body-{message_id}")))
                                    .w_full()
                                    .min_w_0()
                                    .max_w_full()
                                    .flex_shrink_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(space::TIGHT))
                                    .text_color(rgb(if auxiliary {
                                        neutral.ink
                                    } else {
                                        palette.ink
                                    }))
                                    .font_family(if system && !prompt {
                                        interface_family.clone()
                                    } else {
                                        chat_family.clone()
                                    })
                                    .font_weight(if auxiliary && !prompt {
                                        FontWeight::NORMAL
                                    } else {
                                        chat_weight
                                    })
                                    .text_size(px(chat_size * body_scale))
                                    .line_height(px(chat_line_height * body_scale))
                                    .children(bubble_metadata.filter(|_| !peer_comm));
                                if !prompt_collapsed && (!peer_comm || peer_expanded || preview || group_member) {
                                    body =
                                        body.child(if let Some(streaming_body) = &streaming_body {
                                            streaming_body.clone().into_any_element()
                                        } else {
                                            gpui_kit::component::text::TextView::markdown(
                                                SharedString::from(format!(
                                                    "message-markdown-{}-{}",
                                                    field(message, "id"),
                                                    if preview { "preview" } else { "transcript" }
                                                )),
                                                stream_presentation.markdown_source,
                                            )
                                            .on_link_click({
                                                let owner = pane.clone();
                                                move |url, _, _, cx| {
                                                    open_markdown_link(
                                                        Some(owner.clone()),
                                                        url.as_str(),
                                                        cx,
                                                    )
                                                }
                                            })
                                            .selectable(true)
                                            .scrollable(false)
                                            .w_full()
                                            .min_w_0()
                                            .max_w_full()
                                            .into_any_element()
                                        });
                                }
                                #[cfg(test)]
                                {
                                    let id = message_id.clone();
                                    body =
                                        body.debug_selector(move || format!("message-body-{id}"));
                                }
                                if let Some(status_label) = stream_presentation
                                    .status_label
                                    .filter(|_| streaming_body.is_none())
                                {
                                    body = body.child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(rgb(palette.muted))
                                            .child(status_label),
                                    );
                                }
                                let bubble_radius = bubble_radius.map(|radius| radius * scale);
                                if !auxiliary && (user || final_answer || joins_previous || joins_next) {
                                    let [tl, tr, bl, br] = message_bubble_corners(
                                        joins_previous,
                                        joins_next,
                                        user,
                                        bubble_radius.unwrap_or_else(|| px(radius::CARD)),
                                        bubble_radius.unwrap_or_else(|| px(3.)),
                                    );
                                    bubble = bubble.rounded_tl(tl).rounded_tr(tr).rounded_bl(bl).rounded_br(br);
                                }
                                if auxiliary && !peer_comm {
                                    body = body
                                        .px(px(space::INSET))
                                        .py(px(if prompt_collapsed { 6. } else { space::INSET }));
                                    bubble = bubble
                                        .border(gpui_kit::px(scale))
                                        .border_color(design::surface_color(neutral.border));
                                    bubble = match bubble_radius {
                                        Some(radius) => bubble.rounded(radius),
                                        None => bubble.rounded_md(),
                                    };
                                    bubble = bubble
                                        .bg(crate::surface_blend::raised_background(
                                            crate::surface_blend::Area::Bubbles,
                                            neutral.background,
                                        ));
                                } else if user {
                                    let tinted = message_settings["tintUserMessages"].as_bool()
                                        == Some(true)
                                        || participant_name.is_some() || mcp_sender.is_some();
                                    let tint_colour = if mcp_sender.is_some() { design::MCP_SENDER_TINT } else { participant_colour.unwrap_or(palette.accent) };
                                    let user_border = if tinted {
                                        mix_rgb(palette.soft, tint_colour, 0.32)
                                    } else {
                                        mix_rgb(palette.soft, palette.ink, 0.14)
                                    };
                                    let user_background = if tinted {
                                        mix_rgb(palette.panel, tint_colour, 0.16)
                                    } else {
                                        palette.soft
                                    };
                                    body = body.p(px(space::INSET));
                                    bubble = bubble
                                        .border(gpui_kit::px(scale))
                                        .border_color(design::surface_color(user_border))
                                        .bg(crate::surface_blend::raised_background(
                                            crate::surface_blend::Area::Bubbles,
                                            user_background,
                                        ));
                                } else if final_answer {
                                    body = body.p(px(space::INSET));
                                    bubble = bubble
                                        .border(gpui_kit::px(scale))
                                        .border_color(design::surface_color(mix_rgb(
                                            palette.line,
                                            crate::custom_theme_render::ui(palette.dark, "success")
                                                .unwrap_or(FINAL_ANSWER_GREEN),
                                            0.18,
                                        )))
                                        .bg(crate::surface_blend::raised_background(
                                            crate::surface_blend::Area::Bubbles,
                                            mix_rgb(
                                                palette.panel,
                                                crate::custom_theme_render::ui(
                                                    palette.dark,
                                                    "success",
                                                )
                                                .unwrap_or(FINAL_ANSWER_GREEN),
                                                0.07,
                                            ),
                                        ));
                                }
                                if !auxiliary && !user && !final_answer && (joins_previous || joins_next) {
                                    body = body.p(px(space::INSET));
                                    bubble = bubble
                                        .border(gpui_kit::px(scale))
                                        .border_color(design::surface_color(palette.line))
                                        .bg(crate::surface_blend::raised_background(
                                            crate::surface_blend::Area::Bubbles,
                                            palette.panel,
                                        ));
                                }
                                let attachments = message_attachment_rows
                                    .get(&message_id)
                                    .filter(|_| {
                                        !peer_comm || peer_expanded || preview || group_member
                                    })
                                    .map(|attachments| {
                                        if preview {
                                            let snapshot =
                                                attachments.read(cx).preview_snapshot(scale);
                                            let key = (message_id.clone(), scale.to_bits());
                                            let mut cache = preview_attachment_rows.borrow_mut();
                                            if let Some(existing) = cache.get(&key) {
                                                existing.update(cx, |entity, _| *entity = snapshot);
                                                existing.clone()
                                            } else {
                                                // Hover previews can sweep a long history; bound
                                                // the retained snapshot entities.
                                                if cache.len() >= MAX_PREVIEW_ATTACHMENT_ROWS {
                                                    cache.clear();
                                                }
                                                let created = cx.new(|_| snapshot);
                                                cache.insert(key, created.clone());
                                                created
                                            }
                                        } else {
                                            attachments.clone()
                                        }
                                    });
                                if let Some(attachments) = attachments.as_ref() {
                                    use message_attachments::AttachmentLayout;
                                    attachments.update(cx, |attachments, _| {
                                        attachments.set_compact_images(!user && !system)
                                    });
                                    let width = geometry.attachment_width();
                                    let layout =
                                        geometry.attachment_layout(attachments.read(cx).layout());
                                    attachments.update(cx, |attachments, cx| {
                                        attachments.set_bubble_layout(width, layout, cx)
                                    });
                                    match layout {
                                        AttachmentLayout::PortraitLeft => {
                                            let (image_width, image_height) =
                                                attachments.read(cx).portrait_dimensions(width);
                                            bubble = bubble
                                                .flex_row()
                                                .items_stretch()
                                                .min_h(px(image_height))
                                                .overflow_hidden()
                                                .child(
                                                    div()
                                                        .relative()
                                                        .w(px(image_width))
                                                        .flex_shrink_0()
                                                        .overflow_hidden()
                                                        .child(
                                                            div()
                                                                .absolute()
                                                                .size_full()
                                                                .child(attachments.clone()),
                                                        ),
                                                )
                                                .child(body.w_auto().flex_1());
                                        }
                                        AttachmentLayout::LandscapeBottom => {
                                            bubble = bubble
                                                .overflow_hidden()
                                                .child(body)
                                                .child(attachments.clone());
                                        }
                                        AttachmentLayout::Cards => {
                                            let id = message_id.clone();
                                            bubble = bubble.child(
                                                body.child(
                                                    div()
                                                        .debug_selector(move || {
                                                            format!("message-attachment-cards-{id}")
                                                        })
                                                        .child(attachments.clone()),
                                                ),
                                            );
                                        }
                                    }
                                } else {
                                    bubble = bubble.child(body);
                                }
                                if peer_comm {
                                    let record = collaborations_snapshot
                                        .get(&field(message, "collaborationId"));
                                    let mut exchange = agent_exchange::project(
                                        record,
                                        &field(&task_snapshot, "id"),
                                        &message_agent_id,
                                        message_agent.map(|agent| field(agent, "name")).as_deref(),
                                        message["createdAt"].as_i64(),
                                    );
                                    // A message proves delivery, not the collaboration's current lifecycle.
                                    exchange.status = if system {
                                        "Reply received"
                                    } else {
                                        "Message received"
                                    }
                                    .into();
                                    // Stored peer messages are deliveries into this task, including replies.
                                    // Missing sender and record identity remain explicitly unknown.
                                    if !message_agent_id.is_empty()
                                        || record.is_some_and(|r| {
                                            r["toTaskId"] == task_snapshot["id"]
                                                || r["fromTaskId"] == task_snapshot["id"]
                                        })
                                    {
                                        exchange.direction = agent_exchange::Direction::Incoming;
                                    }
                                    if record.is_some() {
                                        if let Some(steps) = collaboration_steps
                                            .get(&field(message, "collaborationId"))
                                        {
                                            exchange.steps.extend(steps.iter().cloned());
                                        }
                                    }
                                    let toggle_pane = pane.clone();
                                    let toggle_id = message_id.clone();
                                    let mut details =
                                        div().w_full().min_w_0().flex().flex_col().gap(px(8.));
                                    if let Some(item) = record {
                                        for (key, label) in [
                                            ("text", "Asked"),
                                            ("result", "Replied"),
                                            ("error", "Error"),
                                        ] {
                                            let value = field(item, key);
                                            if !value.is_empty() {
                                                details = details.child(
                                                    div()
                                                        .min_w_0()
                                                        .whitespace_normal()
                                                        .child(format!("{label}: {value}")),
                                                );
                                            }
                                        }
                                        let current = field(&task_snapshot, "id");
                                        let peer_task = field(
                                            item,
                                            if field(item, "fromTaskId") == current {
                                                "toTaskId"
                                            } else {
                                                "fromTaskId"
                                            },
                                        );
                                        if !peer_task.is_empty()
                                            && peer_task != current
                                            && exchange_tasks.contains(&peer_task)
                                        {
                                            let open = pane.clone();
                                            details = details.child(
                                                Button::new(SharedString::from(format!(
                                                    "exchange-open-{message_id}"
                                                )))
                                                .ghost()
                                                .compact()
                                                .with_size(Size::XSmall)
                                                .self_start()
                                                .h(px(22.))
                                                .px(px(5.))
                                                .text_size(px(11.))
                                                .font_weight(FontWeight::NORMAL)
                                                .text_color(rgb(palette.muted))
                                                .label("Open peer pane")
                                                .on_click(move |_, _, cx| {
                                                    let _ = open.update(cx, |_, cx| {
                                                        cx.emit(ChatEvent::OpenTask(
                                                            peer_task.clone(),
                                                        ))
                                                    });
                                                }),
                                            );
                                        }
                                    }
                                    details = details.child(bubble);
                                    if group_member {
                                        let current = field(&task_snapshot, "id");
                                        let endpoint = record
                                            .map(|r| {
                                                field(
                                                    r,
                                                    if field(r, "fromTaskId") == current {
                                                        "toTaskId"
                                                    } else {
                                                        "fromTaskId"
                                                    },
                                                )
                                            })
                                            .filter(|s| !s.is_empty())
                                            .unwrap_or_else(|| field(message, "senderTaskId"));
                                        if !endpoint.is_empty() {
                                            exchange.peer =
                                                format!("{} · task {}", exchange.peer, endpoint);
                                        }
                                        return agent_exchange::render_step(
                                            exchange,
                                            message_id.clone(),
                                            palette,
                                            details.into_any_element(),
                                        )
                                        .into_any_element();
                                    }
                                    let exchange = agent_exchange::render(
                                        exchange,
                                        message_id.clone(),
                                        format!("peer-message-toggle-{message_id}"),
                                        format!("exchange-status-{message_id}"),
                                        peer_expanded || preview,
                                        palette,
                                        details.into_any_element(),
                                        move |_, _, cx| {
                                            let _ = toggle_pane.update(cx, |pane, cx| {
                                                let mut set =
                                                    pane.peer_details_expanded.borrow_mut();
                                                if !set.remove(&toggle_id) {
                                                    set.insert(toggle_id.clone());
                                                }
                                                drop(set);
                                                if let Some(state) =
                                                    pane.transcripts.get(&pane.task_id())
                                                {
                                                    if let Some(row) = state
                                                        .source_index(&format!(
                                                            "message:{toggle_id}"
                                                        ))
                                                        .filter(|row| {
                                                            *row < state.list.item_count()
                                                        })
                                                    {
                                                        state.list.splice(row..row + 1, 1);
                                                    }
                                                }
                                                pane.invalidate_transcript_list(cx);
                                            });
                                        },
                                    )
                                    .debug_selector({
                                        let id = message_id.clone();
                                        move || format!("peer-message-{id}")
                                    });
                                    let mut wrapped = div().w_full().pb(if joins_next { gpui_kit::px(2. * scale) } else { px(transcript_gap) });
                                    if let Some(label) = date_break.as_deref() {
                                        wrapped = wrapped.child(date_separator(label, palette));
                                    }
                                    return transcript_column(wrapped.child(exchange));
                                }
                                let mut row = div().w_full().min_w_0().flex();
                                if user {
                                    row = row.justify_end();
                                }
                                let mut wrapper = div()
                                    .w_full()
                                    .min_w_0()
                                    .max_w_full()
                                    .group(group)
                                    .pb(if joins_next { gpui_kit::px(2. * scale) } else { px(transcript_gap) });
                                if let Some(label) = date_break.as_deref() {
                                    wrapper = wrapper.child(date_separator(label, palette));
                                }
                                // Keep messages inside the same reading-width constraint as
                                // the composer and activity rows. Bubbles fill their share
                                // of that column, aligned to the speaker's side.
                                let mut response_metadata = None;
                                if !preview
                                    && field(message, "role") == "assistant"
                                    && message["responseMetadata"]
                                        .as_object()
                                        .is_some_and(|m| !m.is_empty())
                                {
                                    let toggle_pane = pane.clone();
                                    let toggle_id = message_id.clone();
                                    response_metadata = Some(crate::response_metadata::render(
                            &message["responseMetadata"], &message_id, &message_settings, message_appearance,
                            response_details_expanded.borrow().contains(&message_id),
                            move |_, cx| {
                                let _ = toggle_pane.update(cx, |pane, cx| {
                                    {
                                        let mut expanded = pane.response_details_expanded.borrow_mut();
                                        if !expanded.remove(&toggle_id) { expanded.insert(toggle_id.clone()); }
                                    }
                                    // Disclosure changes the virtual row height, too.
                                    if let Some(state) = pane.transcripts.get(&pane.task_id()) {
                                        let matches_id = |item: &transcript::ConversationItem| {
                                            matches!(item, transcript::ConversationItem::Message(message) if field(message, "id") == toggle_id)
                                        };
                                        let row = state.projection.get(index).filter(|item| matches_id(item))
                                            .map(|_| index)
                                            .or_else(|| state.projection.iter().position(matches_id));
                                        if let Some(row) = row.filter(|row| *row < state.list.item_count()) {
                                            state.list.splice(row..row + 1, 1);
                                        }
                                    }
                                    // The retained renderer reads the shared disclosure set.
                                    // Only this row needs to repaint; pane preparation stays cached.
                                    pane.invalidate_transcript_list(cx);
                                });
                            },
                        ));
                                }
                                if joins_previous || joins_next {
                                    bubble = bubble.children(response_metadata.take());
                                }
                                wrapper = wrapper
                                    .children(full_width_metadata)
                                    .child(row.child(bubble.relative().children(continuation_actions)))
                                    .children(response_metadata);
                                if !auxiliary && !user {
                                    agent_transcript_column(wrapper)
                                } else {
                                    transcript_column(wrapper)
                                }
                            })()
                        };
                        let rendered = if let transcript::ConversationItem::ExchangeGroup {
                            members,
                            exchange_count,
                            peer_key,
                        } = projected_row
                        {
                            let first = members.first().expect("nonempty exchange projection");
                            let disclosure = first.exchange_disclosure_key();
                            let disclosure_ids: Vec<_> = members
                                .iter()
                                .map(|member| member.exchange_disclosure_key())
                                .collect();
                            let expanded = disclosure_ids
                                .iter()
                                .any(|id| peer_details_expanded.borrow().contains(id))
                                || preview;
                            let terminal_icon = members
                                .last()
                                .and_then(|member| grouped.get(&member.stable_key()))
                                .and_then(|row| row.read(cx).header_icon_bounds());
                            let mut details =
                                agent_exchange::timeline_ending_at(&disclosure, terminal_icon);
                            let mut exchanges = Vec::new();
                            for member in members {
                                let (row, is_event) = match member {
                                    transcript::ConversationItem::Message(row) => (row, false),
                                    transcript::ConversationItem::Activity(row) => (row, true),
                                    _ => {
                                        if expanded {
                                            details = details.child(render_item(member, true, cx));
                                        }
                                        continue;
                                    }
                                };
                                let record = collaborations_snapshot.get(&field(
                                    row,
                                    if is_event {
                                        "detail"
                                    } else {
                                        "collaborationId"
                                    },
                                ));
                                let current = field(&task_snapshot, "id");
                                let outgoing = record
                                    .is_some_and(|record| field(record, "fromTaskId") == current);
                                let actor = if is_event {
                                    record
                                        .map(|record| {
                                            field(
                                                record,
                                                if outgoing { "toAgentId" } else { "fromAgentId" },
                                            )
                                        })
                                        .unwrap_or_default()
                                } else {
                                    agent_exchange::peer_agent_id(
                                        record,
                                        &current,
                                        &field(row, "senderAgentId"),
                                    )
                                };
                                let name = agents_snapshot
                                    .iter()
                                    .find(|agent| field(agent, "id") == actor)
                                    .map(|agent| field(agent, "name"));
                                let mut exchange = agent_exchange::project(
                                    record,
                                    &current,
                                    &actor,
                                    name.as_deref(),
                                    row["createdAt"].as_i64(),
                                );
                                if !is_event {
                                    exchange.direction = agent_exchange::Direction::Incoming;
                                } else if outgoing
                                    && matches!(
                                        field(row, "title").as_str(),
                                        "Collaboration completed" | "Collaboration error"
                                    )
                                {
                                    exchange.direction = agent_exchange::Direction::Incoming;
                                }
                                exchange.status = if is_event {
                                    field(row, "title")
                                } else if row["role"] == "system" {
                                    "Reply received".into()
                                } else {
                                    "Message received".into()
                                };
                                exchanges.push(exchange);
                                if expanded {
                                    details = details.child(render_item(member, true, cx));
                                }
                            }
                            let mut summary = agent_exchange::aggregate(&exchanges)
                                .expect("nonempty exchange group");
                            let activity = members.iter().any(|member| {
                                matches!(
                                    member,
                                    transcript::ConversationItem::ToolGroup(_)
                                        | transcript::ConversationItem::ReasoningGroup(_)
                                        | transcript::ConversationItem::ProcessGroup { .. }
                                )
                            });
                            if activity {
                                let (tools, failed) =
                                    transcript::ConversationItem::activity_tool_counts(members);
                                summary.peer = format!(
                                    "Agent activity · {tools} {} · {exchange_count} {}",
                                    if tools == 1 { "tool" } else { "tools" },
                                    if *exchange_count == 1 {
                                        "exchange"
                                    } else {
                                        "exchanges"
                                    }
                                );
                                if failed > 0 {
                                    summary.peer.push_str(&format!(" · {failed} failed"));
                                    summary.status = "failed".into();
                                }
                            } else if peer_key == "multiple-peers" {
                                summary.peer = format!("Agent exchanges · {exchange_count}");
                            }
                            let neutral_label = activity || peer_key == "multiple-peers";
                            let owner = pane.clone();
                            let key = first.stable_key();
                            let marker = agent_exchange::render_group(
                                summary,
                                if neutral_label { 0 } else { *exchange_count },
                                disclosure.clone(),
                                expanded,
                                palette,
                                details.into_any_element(),
                                move |_, _, cx| {
                                    let _ = owner.update(cx, |pane, cx| {
                                        let mut set = pane.peer_details_expanded.borrow_mut();
                                        if expanded {
                                            for id in &disclosure_ids {
                                                set.remove(id);
                                            }
                                        } else {
                                            set.insert(disclosure.clone());
                                        }
                                        drop(set);
                                        if let Some(state) = pane.transcripts.get(&pane.task_id()) {
                                            if let Some(index) = state.source_index(&key) {
                                                state.list.remeasure_items(index..index + 1);
                                            }
                                        }
                                        pane.invalidate_transcript_list(cx);
                                    });
                                },
                            );
                            let mut wrapped = div().w_full().pb(px(transcript_gap));
                            if let Some(label) = date_breaks.get(&index).filter(|_| !preview) {
                                wrapped = wrapped.child(date_separator(label, palette));
                            }
                            agent_transcript_column(wrapped.child(marker))
                        } else {
                            render_item(projected_row, false, cx)
                        };
                        let rendered = if !preview && index + 1 == timeline_rows.len()
                            && let Some(card) = quota_resume::render(&task_snapshot, pane.clone(), palette)
                        {
                            div().w_full().min_w_0().flex().flex_col().child(rendered).child(transcript_column(card)).into_any_element()
                        } else { rendered };
                        if !preview && index == 0 && history_top_reached {
                            let reload_pane = pane.clone();
                            let earlier_pane = pane.clone();
                            let controls = div()
                                .w_full()
                                .mb(px(transcript_gap))
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(space::TIGHT))
                                .when(more_history, |this| {
                                    this.child(
                                        Button::new("load-earlier-at-history-boundary")
                                            .compact()
                                            .text()
                                            .label(if history_loading {
                                                "Loading earlier messages…"
                                            } else {
                                                "Load earlier messages"
                                            })
                                            .disabled(history_loading)
                                            .on_click(move |_, _, cx| {
                                                let _ = earlier_pane
                                                    .update(cx, |pane, cx| pane.load_earlier(cx));
                                            }),
                                    )
                                })
                                .child(
                                    Button::new("reload-at-history-boundary")
                                        .compact()
                                        .text()
                                        .icon(IconName::RefreshCw)
                                        .label("Reload transcript")
                                        .accessibility_label("Reload transcript at history start")
                                        .tooltip(
                                            "Reload stored transcript; does not restart the agent",
                                        )
                                        .disabled(refreshing || history_loading)
                                        .on_click(move |_, _, cx| {
                                            let _ =
                                                reload_pane.update(cx, |pane, cx| pane.refresh(cx));
                                        }),
                                );
                            #[cfg(test)]
                            let controls =
                                controls.debug_selector(|| "chat-history-boundary-controls".into());
                            div()
                                .w_full()
                                .child(transcript_column(controls))
                                .child(rendered)
                                .into_any_element()
                        } else {
                            rendered
                        }
                    },
                ));
                retain_transcript_list(
                    &mut self.detail_transcript_cache,
                    list_state,
                    row_renderer,
                    minimap_markers,
                    cx,
                );
            } else {
                self.detail_transcript_cache = None;
            }
            let list = self.detail_transcript_cache.clone();
            if let Some(viewport) = self.transcript_viewport.as_ref() {
                viewport.update(cx, |viewport, cx| {
                    viewport.set_content(self.task_id(), list, history_error, palette, cx);
                });
            } else {
                let owner = cx.weak_entity();
                self.transcript_viewport = Some(cx.new(|_| {
                    TranscriptViewport::new(
                        owner,
                        self.task_id(),
                        list,
                        history_error,
                        palette,
                        self.transcript_geometry.clone(),
                    )
                }));
            }
            // Projection reconciliation can adjust the list boundary. Capture
            // after preparation so that its own bookkeeping does not force an
            // extra history walk on the next keystroke.
            self.transcript_preparation_key = Some(TranscriptPreparationKey::capture(
                self,
                palette,
                cx.theme().font_family.clone(),
                window.appearance(),
            ));
        }
    }
}

impl Render for ChatPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(feature = "performance-profiling")]
        crate::performance_chat::chat_render(window.window_handle().window_id(), cx.entity_id());
        #[cfg(any(test, feature = "performance-profiling"))]
        CHAT_CHROME_RENDERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        #[cfg(test)]
        {
            self.chrome_render_count += 1;
        }
        // Painting is the earliest authoritative reveal observation; the dock
        // visibility callback follows this draw. Install latest content now so
        // even the first revealed frame cannot display an old hidden snapshot.
        if !self.dock_visible {
            self.apply_deferred_publication(cx);
        }
        let button_flight = self
            .bottom_button_exit
            .as_ref()
            .map(|exit| exit.sample(std::time::Instant::now()));
        if button_flight.is_some_and(|(_, finished)| finished) {
            self.bottom_button_exit = None;
        }
        let button_flight = button_flight
            .filter(|(_, finished)| !finished)
            .map_or(0., |(progress, _)| progress);
        if self.bottom_jump.is_some() || self.bottom_button_exit.is_some() {
            let owner = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                let _ = owner.update(cx, |pane, cx| {
                    pane.advance_bottom_jump(std::time::Instant::now(), cx);
                    if pane.bottom_button_exit.is_some() {
                        cx.notify();
                    }
                });
            });
        }
        self.detail_animation_frame = false;
        let palette = self
            .composed_palette
            .unwrap_or_else(|| settings::palette(&self.snapshot["settings"], window.appearance()));
        let graph_progress = crate::collaboration::visor_slide(
            SharedString::from(format!("agent-map-pin-{:?}", cx.entity_id())),
            self.agent_graph_visible,
            1.,
            crate::native_motion::motion_allowed(),
            window,
            cx,
        );
        if self.agent_graph_visible {
            self.decoration_bounds.header_logo.set(None);
            if self
                .header_provider_logo_content
                .borrow_mut()
                .set_visible(false)
            {
                gpui_kit::App::notify(cx, self.header_provider_logo.entity_id());
            }
            self.events
                .update(cx, |pane, cx| pane.set_visible(false, cx));
            let bar = self.companion.update(cx, |pane, cx| {
                pane.render_graph_bar(
                    palette,
                    self.pane_height_design,
                    self.pane_width_design * design::ui_scaled_px(1.).as_f32(),
                    window,
                    cx,
                )
            });
            let pin_gap =
                (1. - graph_progress).clamp(0., 1.) * (self.pane_height_design - 240.).max(0.);
            let snapshot = self.snapshot.clone();
            let task_id = self.task_id();
            let items = self.companion.read(cx).records();
            self.companion
                .update(cx, |pane, cx| pane.set_surface_visibility(false, false, cx));
            self.agent_graph.update(cx, |graph, cx| {
                graph.set_context(snapshot, &task_id, items, palette, cx)
            });
            return div()
                .key_context("MonitterChat")
                .track_focus(&self.focus)
                .size_full()
                .relative()
                .flex()
                .flex_col()
                .on_key_down(cx.listener(|pane, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" && !window.has_active_dialog(cx) {
                        pane.close_agent_graph(window, cx);
                        cx.stop_propagation();
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|pane, _, _, cx| {
                        cx.emit(ChatEvent::Focused(pane.task_id()));
                    }),
                )
                .overflow_hidden()
                .child(div().h(px(pin_gap)).flex_shrink_0())
                .child(div().w_full().flex_shrink_0().child(bar))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_hidden()
                        .child(self.agent_graph.clone()),
                )
                .into_any_element();
        }
        let transcript_gap = transcript_block_gap(&self.snapshot["settings"]);
        if self.transcript_block_spacing != Some(transcript_gap) {
            // Separators belong to measured virtual rows. Density changes must
            // invalidate cached heights even when transcript content is equal.
            for state in self.transcripts.values() {
                state.list.remeasure();
            }
            self.transcript_block_spacing = Some(transcript_gap);
        }
        let interface_font_ratio = self.snapshot["settings"]["interfaceFontSize"]
            .as_f64()
            .unwrap_or(14.)
            .clamp(8., 32.) as f32
            / 14.;
        // Use the validated interface face, independently of the chat body font.
        let interface_family = cx.theme().font_family.clone();
        self.attachments.update(cx, |attachments, cx| {
            attachments.set_appearance(palette, interface_font_ratio, cx);
        });
        self.composer_git.update(cx, |strip, cx| {
            strip.set_composed_palette(palette, cx);
        });
        self.slash.update(cx, |slash, cx| {
            slash.set_composed_palette(Some(palette), cx)
        });
        let voice_engine = field(&self.snapshot["settings"], "voiceTranscriptionEngine");
        self.voice.update(cx, |voice, cx| {
            voice.set_engine(&voice_engine, cx);
        });
        let conversation_enabled =
            crate::chat_conversation::ChatConversation::enabled() && !self.is_performance_fixture();
        let conversation_active = self.conversation.read(cx).active();
        let conversation_presented = conversation_enabled && self.conversation.read(cx).presented();
        let conversation_composer =
            !conversation_presented || self.conversation.read(cx).composer_visible();
        let conversation_elsewhere = conversation_enabled
            && !conversation_active
            && crate::chat_conversation::ChatConversation::any_active_elsewhere(cx);
        if conversation_presented && self.composer.read(cx).focus_handle(cx).is_focused(window) {
            self.conversation
                .update(cx, |voice, cx| voice.push_to_talk(false, cx));
        }
        let voice_status = self.voice.read(cx).status();
        let voice_controls = self
            .voice
            .update(cx, |voice, cx| voice.render_controls(palette, window, cx));
        if let Some(effect) = self.slash_effect.take() {
            if effect == "openModel" {
                self.composer_footer.update(cx, |footer, cx| {
                    footer.open_model_picker(window, cx, Some(palette))
                });
            } else if effect == "refreshGoal" {
                self.activity
                    .update(cx, |activity, cx| activity.refresh(cx));
            }
        }
        let (chat_family, chat_size, chat_weight, chat_line_height) =
            self.apply_chat_typography(cx);
        let composer_chat_family = chat_family.clone();
        self.apply_acknowledged_composer_clear(window, cx);
        // Borrow chrome records from a shared snapshot; ancestor redraws do
        // not clone every task and agent just to find the selected task.
        let render_snapshot = self.snapshot.clone();
        let agents = render_snapshot["agents"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let tasks = render_snapshot["tasks"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let selected = tasks
            .iter()
            .find(|task| Some(field(task, "id")) == self.selected);
        let pending_approval = self.pending_tool_approval();
        let next_approval_id = pending_approval.as_ref().map(|r| field(r, "id"));
        if next_approval_id != self.approval_popup_id {
            self.approval_popup_open = next_approval_id.is_some();
            if self.approval_popup_open
                && !self.watcher.enabled
                && self.focus.contains_focused(window, cx)
            {
                let focus = self.approval_focus.clone();
                window.defer(cx, move |window, cx| window.focus(&focus, cx));
            }
            self.approval_details_expanded = false;
            self.approval_popup_id = next_approval_id;
        }
        crate::activity_effects::set_pane_obscured(
            &self.task_id(),
            self.approval_popup_open || conversation_presented,
            cx,
        );
        let header = self.render_chat_header(selected, &agents, palette, window, cx);
        let mut content = div()
            .relative()
            .flex_1()
            .flex()
            .flex_col()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child({
                let geometry = self.decoration_bounds.chat_column.clone();
                canvas(
                    move |bounds, _, _| geometry.set(Some(bounds)),
                    |_, _, _, _| (),
                )
                .absolute()
                .inset_0()
            });
        if let Some(error) = self
            .error
            .as_deref()
            .and_then(connection_recovery::visible_error)
        {
            content = content.child(transcript_column(
                div()
                    .px(px(8.))
                    .py(px(6.))
                    .font_family(interface_family.clone())
                    .font_weight(FontWeight::NORMAL)
                    .text_size(px(12. * interface_font_ratio))
                    .line_height(px(16. * interface_font_ratio))
                    .text_color(rgb(palette.err()))
                    .bg(design::raised_surface_color(design::mix_rgb(
                        palette.panel,
                        palette.err(),
                        0.12,
                    )))
                    .child(format!("Error: {error}")),
            ));
        }
        if self.service.is_none() && self.error.is_none() && !self.is_performance_fixture() {
            content = content.child(transcript_column(
                div().child("Opening isolated experimental backend…"),
            ));
        }
        self.prepare_transcript_viewport(palette, window, cx);
        self.streaming_bodies_initialized = true;
        let transcript = self
            .transcript_viewport
            .as_ref()
            .unwrap()
            .clone()
            .cached(StyleRefinement::default().flex_1().min_h_0());
        let task_running = selected.is_some_and(|task| field(task, "status") == "running");
        self.conversation.update(cx, |voice, cx| {
            voice.set_working(task_running || self.starting_turn, cx)
        });
        let conversation_stage = conversation_presented.then(|| {
            let agent = selected.and_then(|task| {
                agents
                    .iter()
                    .find(|agent| field(agent, "id") == field(task, "agentId"))
            });
            let name = agent
                .map(|agent| field(agent, "name"))
                .unwrap_or_else(|| "Assistant".into());
            let accent = agent
                .map(|agent| design::parse_color(&field(agent, "color"), palette.accent))
                .unwrap_or(palette.accent);
            let activity = watcher::voice_activity_text(&self.snapshot, &self.task_id());
            self.conversation.update(cx, |voice, cx| {
                voice.render_voice_pane(&name, accent, palette, activity, window, cx)
            })
        });
        let composer_working = task_running || self.starting_turn;
        let composer_active = crate::docking::pane_visual_active(&self.focus, window, cx)
            && !crate::preferences_modal::workspace_blocked(cx);
        if composer_active {
            self.focus_composer_on_activation(window, cx);
        }
        // Unsent text and staged files stay visible when focus moves elsewhere.
        let composer_has_draft =
            !self.draft(cx).is_empty() || self.attachments.read(cx).has_draft();
        let composer_autohide = composer_autohide_preference::enabled();
        let composer_input_visible = conversation_composer
            && (!composer_autohide
                || composer_active
                || composer_has_draft
                || conversation_presented);
        let composer_controls_visible = conversation_composer
            && (!composer_autohide || composer_active || conversation_presented);
        // Exit uses three times the standard 180 ms response, with a soft
        // elastic return. Entry retains the normal control spring.
        let composer_exit_spring =
            gpui_kit::base::Spring::new(Duration::from_millis(540)).with_damping(0.82);
        let composer_input_reveal = if crate::native_motion::motion_allowed() {
            gpui_kit::base::spring(
                "composer-input-visibility",
                if composer_input_visible { 1. } else { 0. },
                if composer_input_visible {
                    cx.theme().motion_tokens().spring_control
                } else {
                    composer_exit_spring
                },
                window,
                cx,
            )
            .clamp(0., 1.)
        } else {
            if composer_input_visible { 1. } else { 0. }
        };
        let composer_reveal = if crate::native_motion::motion_allowed() {
            gpui_kit::base::spring(
                "composer-pane-activation",
                if composer_controls_visible { 1. } else { 0. },
                if composer_controls_visible {
                    cx.theme().motion_tokens().spring_control
                } else {
                    composer_exit_spring
                },
                window,
                cx,
            )
            .clamp(0., 1.)
        } else {
            if composer_controls_visible { 1. } else { 0. }
        };
        let composer_input_height = self
            .decoration_bounds
            .composer
            .get()
            .map(|bounds| bounds.size.height)
            .unwrap_or(px(100.));
        let composer_color = crate::composer_footer::composer_surface::color(
            palette,
            composer_working,
            composer_active,
        );
        self.composer_git.update(cx, |strip, cx| {
            strip.set_working(composer_working, cx);
            strip.set_active(composer_active, cx);
        });
        let composer_bottom = match field(&self.snapshot["settings"], "interfaceDensity").as_str() {
            "tight" => space::TIGHT,
            "spacious" => space::SECTION,
            _ => space::INSET,
        };
        self.activity.update(cx, |activity, cx| {
            activity.set_appearance(palette, interface_font_ratio, composer_bottom, cx);
            activity.set_watch_mode(self.watcher.enabled || self.watcher.modal_open, cx);
        });
        let composer_height = self
            .decoration_bounds
            .working_anchor
            .get()
            .map(|bounds| bounds.size.height)
            .unwrap_or(px(180.));
        // Scroll hiding belongs to the reading position, independently of pane
        // activation and draft retention. Focus-follows-mouse must not reveal it.
        let composer_hidden = crate::composer_scroll::composer_slide(
            if conversation_presented {
                gpui_kit::px(0.)
            } else {
                self.composer_scroll_distance
            },
            composer_height,
            !crate::native_motion::motion_allowed(),
        );
        if minimap_preference::enabled() {
            if let Some(viewport) = &self.transcript_viewport {
                viewport.update(cx, |viewport, cx| {
                    viewport.set_composer_hidden(composer_hidden, cx)
                });
            }
        }
        let can_jump_to_bottom = self
            .transcripts
            .get(&self.task_id())
            .is_some_and(|state| {
                !state.list.is_following_tail()
                    && (state.has_pending_live() || !transcript_view::at_displayed_bottom(&state.list))
            });
        let attachments_for_paste = self.attachments.clone();
        let git_docked = self.composer_git.read(cx).has_visible_strip();
        let slash_menu = self.slash.clone();
        let slash_open = self.slash.read(cx).is_open();
        let rail_width = if self.companion_visible && !self.compact_detail {
            self.companion_resize
                .read(cx)
                .sizes()
                .last()
                .copied()
                .map(|width| width / design::ui_scaled_px(1.))
                .unwrap_or(self.companion_width)
        } else {
            0.
        };
        let footer_width = (self.pane_width_design > 0.).then_some(
            (self.pane_width_design - rail_width - composer_bottom * 2.)
                .min(design::CHAT_MAX_WIDTH)
                .max(0.),
        );
        self.composer_footer.update(cx, |footer, cx| {
            footer.set_appearance(palette, footer_width, cx)
        });
        self.composer_context_bar
            .update(cx, |bar, cx| bar.set_appearance(palette, cx));
        // Keep the companion controls and their open drawer in the same
        // measured stack as the composer, so transcript scrolling hides both.
        self.visor.update(cx, |visor, cx| {
            visor.set_appearance(
                palette,
                self.pane_height_design,
                self.pane_width_design * design::ui_scaled_px(1.).as_f32(),
                cx,
            )
        });
        let has_status_bar = self.companion.read(cx).has_status_bar();
        let footer_inline = !composer_input_visible
            && footer_width.is_some_and(|width| {
                self.composer_footer
                    .update(cx, |footer, cx| footer.fits_beside_watch(width, window, cx))
            });
        // A retained workplan alone must not leave controls on an idle,
        // inactive pane after its turn has finished.
        let mut watcher_toggle = (!self.watcher.enabled
            && !conversation_presented
            && (composer_active || composer_working)
            && self.watcher_has_active_work())
        // Anchor to the visible status controls, including an unfocused
        // working pane when composer auto-hide is off.
        .then(|| {
            self.render_watcher_toggle(
                palette,
                has_status_bar && composer_controls_visible,
                footer_inline,
                cx,
            )
        });
        // Build the shared surface once, before entering either layout. Besides
        // retaining one set of input listeners, this keeps its construction out
        // of Watch's large native layout frame.
        let mut user_question_form = Some(self.render_user_questions(window, cx));
        let user_question_open = self.has_pending_user_question();
        content = content
            // Anchor the alpha ramps to the viewport edges, flush with the
            // pane dock above and composer area below, rather than an inset list.
            .when(!conversation_presented, |content| content.child(crate::transcript_edge_fade::TranscriptEdgeFade::new(
                transcript,
                // Window viewport is already in native logical pixels; scale
                // only the fixed bottom design token, not the percentage ramp.
                window.viewport_size().height * 0.10,
                px(24.),
            )))
            .when_some(conversation_stage, |content, stage| content.child(stage))
            .child(agent_transcript_column(self.render_interactions(window, cx)))
            .when_some(self.slash_notice.clone(), |content, notice| {
                content.child(transcript_column(
                    div()
                        .px_3()
                        .text_size(px(11.))
                        .text_color(rgb(palette.muted))
                        .child(notice),
                ))
            })
            .when_some(voice_status, |content, status| {
                content.child(transcript_column(
                    div()
                        .px_3()
                        .text_size(px(11.))
                        .text_color(rgb(palette.muted))
                        .child(status),
                ))
            })
            // The working pill is anchored immediately above this composer
            // stack. Keep its clearance below queue/approval controls as well
            // as history so it cannot cover their action hitboxes.
            .when(!conversation_presented, |content| content.child(working_clearance_spacer(composer_working)))
            .when(user_question_open && !self.watcher.enabled, |content| {
                content.children(user_question_form.take().map(transcript_column))
            })
            .when(!user_question_open && conversation_composer, |content| content.child(
                composer_scroll_stack(composer_hidden)
                    .debug_selector(|| "normal-chat-composer".into())
                    .child({
                        let geometry = self.decoration_bounds.working_anchor.clone();
                        canvas(
                            move |bounds, _, _| geometry.set(Some(bounds)),
                            |_, _, _, _| (),
                        )
                        .absolute()
                        .inset_0()
                    })
                    .child(transcript_column(self.activity.clone()))
                    .child(
                        div()
                            .w_full()
                            .px(px(composer_bottom))
                            .flex_shrink_0()
                            .child(transcript_column(
                                div().w_full().child(self.composer_git.clone()),
                            )),
                    )
                    .child(
                        div()
                            .w_full()
                            .px(px(composer_bottom))
                            .mb(px(composer_bottom))
                            .flex_shrink_0()
                            .child(transcript_column(
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .flex_shrink_0()
                                    // The input's top border is the shared edge, even with a Git strip above.
                                    .when(slash_open, |column| column.child(
                                        div()
                                            .debug_selector(|| "slash-command-frame".into())
                                            .w_full()
                                            .flex_shrink_0()
                                            .border_1()
                                            .border_b_0()
                                            .border_color(design::composer_border_color(palette))
                                            .when(!git_docked, |frame| frame.rounded_t(design::control_radius()))
                                            .overflow_hidden()
                                            .child(slash_menu),
                                    ))
                                    .child(
                                        div().w_full().flex_shrink_0().overflow_hidden()
                                            .debug_selector(|| "composer-activation-viewport".into())
                                            .when(composer_input_reveal < 0.999, |this| this.h(composer_input_height * composer_input_reveal))
                                            .child(div()
                                            .relative()
                                            .top(px(12. * (1. - composer_input_reveal)))
                                            .opacity(composer_input_reveal)
                                            .w_full()
                                            .child({
                                                let geometry =
                                                    self.decoration_bounds.composer.clone();
                                                canvas(
                                                    move |bounds, _, _| geometry.set(Some(bounds)),
                                                    |_, _, _, _| (),
                                                )
                                                .absolute()
                                                .inset_0()
                                            })
                                            .map(|this| {
                                                crate::composer_footer::composer_surface::frame(
                                                    this,
                                                    palette,
                                                    composer_color,
                                                )
                                            })
                                            .when(git_docked || slash_open, |this| {
                                                this.rounded_tl(px(0.)).rounded_tr(px(0.))
                                            })
                                            .child(self.attachments.clone())
                                            .child(
                                                crate::composer_footer::composer_surface::input_row()
                                                    .when(!crate::chat::composer_buttons_preference::enabled(), |row| row.child(
                                                        crate::composer_footer::composer_surface::attach_button(
                                                            "choose-chat-attachments",
                                                            self.attachments.read(cx).pending(),
                                                            !self.attachments.read(cx).can_choose()
                                                                || self.is_performance_fixture(),
                                                        )
                                                        .on_click(cx.listener(|pane, _, _, cx| {
                                                            pane.attachments.update(
                                                                cx,
                                                                |attachments, cx| attachments.choose(cx),
                                                            )
                                                        })),
                                                    ))
                                                    .child(
                                                        crate::composer_footer::composer_surface::editor(
                                                            &self.composer,
                                                            composer_chat_family,
                                                            chat_weight,
                                                            chat_size,
                                                            chat_line_height,
                                                            selected.is_none() || self.busy,
                                                        )
                                                        .on_paste(move |item, _, cx| {
                                                            attachments_for_paste.update(
                                                                cx,
                                                                |attachments, cx| attachments.paste(item, cx),
                                                            )
                                                        }),
                                                    )
                                                    .when(
                                                        selected.is_some()
                                                            && !self.busy
                                                            && !self.is_performance_fixture(),
                                                        |row| row.when(!conversation_active, |row| row.child(voice_controls)),
                                                    )
                                                    .when(conversation_enabled, |row| row.child(
                                                        Button::new("enter-voice-mode")
                                                            .compact()
                                                            .w(px(design::COMPOSER_CONTROL_SIZE))
                                                            .h(px(design::COMPOSER_CONTROL_SIZE))
                                                            .bg(rgb(if conversation_active || conversation_elsewhere { design::mix_rgb(palette.card, palette.accent, 0.18) } else { palette.card }))
                                                            .text_color(rgb(if conversation_active || conversation_elsewhere { palette.accent } else { palette.muted }))
                                                            .icon(Icon::new(IconName::AudioLines))
                                                            .accessibility_label(if conversation_presented { "Return to voice controls" } else { "Start voice mode" })
                                                            .tooltip(if conversation_elsewhere { "Start voice here; pause the other pane" } else { "Voice mode" })
                                                            .disabled(selected.is_none() || self.busy)
                                                            .on_click(cx.listener(|pane, _, window, cx| {
                                                                pane.conversation.update(cx, |voice, cx| voice.start(cx));
                                                                window.focus(&pane.focus, cx);
                                                            })),
                                                    ))
                                                    .when(!crate::chat::composer_buttons_preference::enabled(), |row| row.child(
                                                        crate::composer_footer::composer_surface::send_button(
                                                            "send",
                                                            palette,
                                                            self.busy,
                                                            selected.is_none()
                                                                || self.busy
                                                                || self.attachments.read(cx).pending()
                                                                || self.is_performance_fixture(),
                                                        )
                                                        .on_click(cx.listener(|view, _, _, cx| view.send(cx))),
                                                    )),
                                            )
                                            .child(
                                                self.composer_context_bar.clone().cached(
                                                    StyleRefinement::default()
                                                        .absolute()
                                                        .bottom_0()
                                                        .left_0()
                                                        .right_0()
                                                        .h(px(3.)),
                                                ),
                                            ),
                                    ))
                                    .when(!footer_inline, |this| this.child(transcript_column(
                                        div().w_full().flex_shrink_0().child(
                                            self.composer_footer.clone().cached(
                                                self.composer_footer.read(cx).cached_style(),
                                            ),
                                        ),
                                    ))),
                            )),
                    )
                    .child(
                        div()
                            .id("composer-companion-controls")
                            .relative()
                            .w_full()
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .when(footer_inline, |controls| controls.child(
                                transcript_column(div().w_full().px(px(composer_bottom))
                                    .relative().h(px(40.)).flex().items_center()
                                    .child(div().w_full().min_w_0().relative()
                                        .child(self.composer_footer.clone().cached(self.composer_footer.read(cx).cached_style()))
                                        .with_animation("inactive-footer-settle", Animation::new(Duration::from_millis(180)),
                                            |footer, progress| footer.top(px(-10. * (1. - progress)))))
                                    .child(div().absolute().inset_0().flex().items_center().justify_center()
                                        .children(watcher_toggle.take())))
                            ))
                            .when(!footer_inline, |controls| controls.children(watcher_toggle.take()))
                            // The drawer changes intrinsic height when its buttons
                            // open it. A cached fixed-height wrapper keeps the old
                            // toolbar bounds and clips that expanded content.
                            .child(div().w_full().relative().overflow_hidden()
                                .opacity(composer_reveal)
                                .top(px(16. * (1. - composer_reveal)))
                                .when(composer_reveal < 0.999, |this| this.max_h(px(self.pane_height_design.max(0.) * composer_reveal)))
                                .child(self.visor.clone())),
                    ),
            ));
        let scale = design::interface_scale();
        if self.companion_scale != scale {
            self.companion_scale = scale;
            if self.companion_resize.read(cx).sizes().len() == 2 {
                let width = design::ui_px(self.companion_width, scale);
                self.companion_programmatic_resizes += 1;
                self.companion_resize.update(cx, |state, cx| {
                    state.resize_panel(1, width, window, cx);
                });
            }
        }
        // Notify this retained chat entity explicitly: a window redraw alone
        // can replay NativePanel's cached chat subtree without advancing layout.
        if self.detail_motion_settle_pending {
            self.settle_secondary_sidebar_motion();
        }
        let (detail_progress, detail_running) = self.detail_motion.sample(
            self.companion_visible && self.pane_width_design > 0.0,
            cx.reduce_motion(),
        );
        if detail_running {
            let owner = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                let _ = owner.update(cx, |pane, cx| {
                    pane.detail_animation_frame = true;
                    cx.notify();
                });
            });
        }
        let detail_mounted =
            self.pane_width_design > 0.0 && (self.companion_visible || detail_progress > 0.0);
        self.events.update(cx, |pane, cx| {
            pane.set_context(self.snapshot.clone(), &self.task_id(), cx);
            pane.set_visible(
                self.dock_visible
                    && detail_mounted
                    && self.companion_visible
                    && self.detail_tab == crate::companion_sidebar::DetailTab::Events,
                cx,
            );
        });
        self.companion.update(cx, |pane, cx| {
            pane.set_surface_visibility(
                self.dock_visible
                    && detail_mounted
                    && self.detail_tab == crate::companion_sidebar::DetailTab::Subagents,
                self.dock_visible,
                cx,
            )
        });
        self.working_bubble.update(cx, |bubble, cx| {
            bubble.set_context(
                (task_running || self.starting_turn)
                    && !self.approval_popup_open
                    && !conversation_presented
                    && !self.watcher.enabled
                    && !self.watcher.transitioning
                    && !(self.compact_detail && detail_mounted),
                !task_running && self.starting_turn,
                self.stop_requests.contains(&self.task_id()),
                palette,
                &self.snapshot,
                &self.task_id(),
                cx,
            );
        });
        let rail = detail_mounted.then(|| {
            #[cfg(any(test, feature = "performance-profiling"))]
            DETAIL_BODY_RENDERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.companion
                .update(cx, |pane, cx| pane.set_composed_palette(palette, cx));
            use crate::companion_sidebar::DetailTab;
            let body = match self.detail_tab {
                DetailTab::Details => {
                    let git_summary = self
                        .composer_git
                        .update(cx, |strip, cx| strip.render_detail_summary(palette, cx));
                    self.details.update(cx, |pane, cx| {
                        pane.render_details(palette, git_summary, window, cx)
                    })
                }
                DetailTab::Timeline => self
                    .details
                    .update(cx, |pane, cx| pane.render_timeline(palette, window, cx)),
                DetailTab::Events => self
                    .events
                    .update(cx, |pane, cx| pane.render_body(palette, window, cx)),
                DetailTab::Approvals => self
                    .approvals
                    .update(cx, |pane, cx| pane.render_body(palette, window, cx)),
                DetailTab::Subagents => self.companion.clone().into_any_element(),
            };
            let owner = cx.weak_entity();
            crate::companion_sidebar::render_detail_frame(
                &self.task_id(),
                self.detail_tab,
                Some(self.companion.read(cx).record_count()),
                body,
                palette,
                self.compact_detail,
                &self.detail_focus,
                self.detail_tabs_motion.clone(),
                window,
                cx,
                move |tab, _, cx| {
                    let _ = owner.update(cx, |pane, cx| {
                        if pane.detail_tab != tab {
                            pane.detail_tab = tab;
                            pane.emit_secondary_sidebar_change(cx);
                            cx.notify();
                        }
                    });
                },
            )
            .into_any_element()
        });
        if ((can_jump_to_bottom && self.bottom_jump.is_none()) || self.bottom_button_exit.is_some())
            && !(self.compact_detail && detail_mounted)
            && !conversation_presented
        {
            let hover = gpui_kit::component::hover_motion::HoverMotion::new(
                "chat-back-to-bottom-surface",
                self.bottom_button_exit.is_none(),
                window,
                cx,
            );
            let background = hover.background(
                "background",
                crate::surface_blend::floating_control_background(palette.panel, palette.dark),
                crate::surface_blend::floating_control_hover_background(
                    palette.panel,
                    palette.dark,
                ),
                window,
                cx,
            );
            let highlight: gpui_kit::Hsla = rgb(palette.accent).into();
            let foreground =
                hover.color("foreground", rgb(palette.ink).into(), highlight, window, cx);
            let border = hover.color("border", rgb(palette.line).into(), highlight, window, cx);
            let glow = hover.color(
                "glow",
                highlight.opacity(0.),
                highlight.opacity(0.28),
                window,
                cx,
            );
            let jump = back_to_bottom_surface()
                .size(px(36.))
                .rounded_full()
                .border_1()
                .border_color(border)
                .bg(background)
                .shadow(vec![
                    gpui_kit::BoxShadow::new(px(0.), px(3.), rgba(0x00000033).into())
                        .blur_radius(px(8.)),
                    gpui_kit::BoxShadow::new(px(0.), px(0.), glow)
                        .blur_radius(px(12.))
                        .spread_radius(px(1.)),
                ])
                .child(
                    Button::new("chat-back-to-bottom")
                        .custom(
                            gpui_kit::component::button::ButtonCustomVariant::new(cx)
                                .foreground(foreground),
                        )
                        .compact()
                        .size_full()
                        .p_0()
                        .rounded_full()
                        .disabled(self.bottom_button_exit.is_some())
                        .icon(Icon::new(IconName::ArrowDown).size(px(18.)))
                        .accessibility_label("Back to bottom")
                        .tooltip("Back to bottom")
                        .on_hover(cx.listener(move |_, hovered, _, cx| {
                            hover.on_hover(*hovered, cx);
                            cx.notify();
                        }))
                        .on_click(cx.listener(|pane, _, _, cx| {
                            cx.stop_propagation();
                            pane.back_to_bottom(cx);
                        })),
                )
                .into_any_element();
            content = content.child(
                task_activity::working_bubble::ComposerAnchor::new(
                    self.decoration_bounds.working_anchor.clone(),
                    self.decoration_bounds.chat_column.clone(),
                    jump,
                    px(if task_running || self.starting_turn {
                        46.
                    } else {
                        14.
                    }),
                )
                .fly_down(button_flight),
            );
        }
        if !self.approval_popup_open && !conversation_presented {
            content = content.child(self.computer_bubble.clone());
        }
        let mut approval_overlay = None;
        if let Some(request) =
            pending_approval.filter(|_| self.approval_popup_open && !self.watcher.enabled)
        {
            let approval_id = field(&request, "id");
            let owner = cx.weak_entity();
            let mcp_approval = !crate::approval_prompt::mcp_approval_choices(&request).is_empty();
            let native_mcp_supported = self.mcp_approval_supported;
            let decision = Rc::new(
                move |decision: &'static str, _: &mut Window, cx: &mut App| {
                    let _ = owner.update(cx, |pane, cx| {
                        if mcp_approval && !native_mcp_supported && decision == "approve_once" {
                            pane.command(
                                "resolve_input",
                                json!({"approvalId": approval_id, "response": {}}),
                                cx,
                            );
                        } else {
                            pane.command(
                                if mcp_approval && decision != "deny" {
                                    "resolve_mcp_approval"
                                } else {
                                    "resolve_approval"
                                },
                                json!({"approvalId": approval_id, "decision": decision}),
                                cx,
                            );
                        }
                    });
                },
            );
            let owner = cx.weak_entity();
            let toggle = Rc::new(move |_: &mut Window, cx: &mut App| {
                let _ = owner.update(cx, |pane, cx| {
                    pane.approval_details_expanded = !pane.approval_details_expanded;
                    cx.notify();
                });
            });
            let task = rows(&self.snapshot, "tasks")
                .into_iter()
                .find(|t| field(t, "id") == self.task_id())
                .unwrap_or(Value::Null);
            let prompt = crate::approval_prompt::render_approval_prompt(
                &request,
                &task,
                &self.snapshot,
                palette,
                cx.theme().font_family.clone(),
                cx.theme().font_size,
                self.busy,
                self.approval_details_expanded,
                self.mcp_approval_supported,
                decision,
                toggle,
                window,
                cx,
            );
            approval_overlay = Some(
                div()
                    .id("pane-approval-overlay")
                    .debug_selector(|| "pane-approval-overlay".into())
                    .absolute()
                    .inset_0()
                    .occlude()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(24.))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .bg(Background::from(rgba(if palette.dark {
                                0x00000055
                            } else {
                                0xffffff66
                            }))
                            .backdrop_blur(20.))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|pane, _, _, cx| {
                                    pane.approval_popup_open = false;
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("pane-approval-modal")
                            .debug_selector(|| "pane-approval-modal".into())
                            .role(Role::Dialog)
                            .aria_label("Approval needed")
                            .font_family(cx.theme().font_family.clone())
                            .text_size(cx.theme().font_size)
                            .track_focus(&self.approval_focus)
                            .relative()
                            .w_full()
                            .max_w(px(560.))
                            .max_h_full()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .rounded_lg()
                            .bg(design::modal_surface_color(palette.panel))
                            .shadow(vec![
                                BoxShadow::new(px(0.), px(18.), rgba(0x00000066).into())
                                    .blur_radius(px(48.)),
                            ])
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(prompt)
                            .children(
                                self.error
                                    .as_deref()
                                    .and_then(connection_recovery::visible_error)
                                    .map(|error| {
                                        div()
                                            .px(px(8.))
                                            .py(px(6.))
                                            .font_weight(FontWeight::NORMAL)
                                            .text_size(px(12. * interface_font_ratio))
                                            .line_height(px(16. * interface_font_ratio))
                                            .text_color(rgb(palette.err()))
                                            .child(error.to_owned())
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_shrink_0()
                                    .justify_end()
                                    .px(px(20.))
                                    .pb(px(12.))
                                    .pt(px(4.))
                                    .child(
                                        Button::new("approval-review-later")
                                            .compact()
                                            .text_size(px(11. * interface_font_ratio))
                                            .label("Review later")
                                            .on_click(cx.listener(|pane, _, _, cx| {
                                                pane.approval_popup_open = false;
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                    .into_any_element(),
            );
        }

        // A hidden, sliding or compact sidebar has no active resize indicator.
        self.decoration_bounds.sidebar_resize.set(None);
        let pane_content = if self.watcher.enabled {
            self.render_watcher(palette, user_question_form.take(), watcher::WatchSurface::Dock, window, cx)
        } else if self.compact_detail {
            let mut container = div()
                .relative()
                .flex_1()
                .flex()
                .flex_col()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .child(content.into_any_element());
            if let Some(rail) = rail {
                let owner = cx.weak_entity();
                container = container
                    .child(
                        div()
                            .id(SharedString::from(format!(
                                "chat-detail-backdrop-{}",
                                self.task_id()
                            )))
                            .role(Role::Button)
                            .aria_label("Dismiss this pane’s secondary sidebar")
                            .opacity(detail_progress)
                            .absolute()
                            .inset_0()
                            .occlude()
                            .bg(gpui_kit::Background::from(rgba(if palette.dark {
                                0x00000045
                            } else {
                                0xffffff45
                            })))
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                let _ = owner.update(cx, |pane, cx| {
                                    pane.companion_visible = false;
                                    pane.companion_saved_visible = false;
                                    pane.emit_secondary_sidebar_change(cx);
                                    cx.notify();
                                });
                                cx.stop_propagation();
                            }),
                    )
                    .child(
                        div()
                            .absolute()
                            .occlude()
                            .top(px(0.))
                            .right(design::ui_px(
                                -(1. - detail_progress)
                                    * compact_detail_width(
                                        self.pane_width_design,
                                        self.companion_width,
                                    ),
                                scale,
                            ))
                            .bottom(px(0.))
                            .w(design::ui_px(
                                compact_detail_width(self.pane_width_design, self.companion_width),
                                scale,
                            ))
                            .max_w_full()
                            .overflow_hidden()
                            .child(rail),
                    );
            }
            container.into_any_element()
        } else if let Some(rail) = rail {
            let resize_bounds = self.decoration_bounds.sidebar_resize.clone();
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(
                    h_resizable(SharedString::from(format!(
                        "chat-companion-{}",
                        self.task_id()
                    )))
                    .with_state(&self.companion_resize)
                    // This split starts below the header. Keep its hit area and
                    // let the pane overlay paint the full-height indicator.
                    .with_handle_appearance(Rc::new(move |handle, _, _| {
                        let engaged = detail_progress >= 1.
                            && handle.state() != gpui_kit::base::ResizeHandleState::Idle;
                        let resize_bounds = resize_bounds.clone();
                        Some(canvas(
                            move |bounds, _, _| resize_bounds.set(engaged.then_some(bounds)),
                            |_, _, _, _| (),
                        ).size_full().into_any_element())
                    }))
                    .child(
                        resizable_panel().size_range(px(0.)..Pixels::MAX).child(
                            div()
                                .size_full()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .min_h_0()
                                .overflow_hidden()
                                .child(content),
                        ),
                    )
                    .child(
                        resizable_panel()
                            .size(design::ui_px(self.companion_width, scale))
                            .size_range(
                                design::ui_px(260.0, scale)
                                    ..design::ui_px(
                                        wide_detail_max_width(self.pane_width_design),
                                        scale,
                                    ),
                            )
                            .flex_none()
                            .child(
                                div()
                                    .size_full()
                                    .min_w_0()
                                    .min_h_0()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .relative()
                                            .size_full()
                                            .left(design::ui_px(
                                                (1. - detail_progress) * self.companion_width,
                                                scale,
                                            ))
                                            .child(rail),
                                    ),
                            ),
                    ),
                )
                .into_any_element()
        } else {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .min_h_0()
                .min_w_0()
                .child(content.into_any_element())
                .into_any_element()
        };
        let pane_content = if self.watcher.transitioning && !cx.reduce_motion() {
            let fade_in = self.watcher.fade_in;
            let key = SharedString::from(format!(
                "chat-watch-transition-{}-{}",
                self.watcher.transition_serial,
                if fade_in { "in" } else { "out" }
            ));
            div()
                .size_full()
                .min_w_0()
                .min_h_0()
                .child(pane_content)
                .with_animation(
                    key,
                    Animation::new(Duration::from_millis(300)).with_max_fps(60.),
                    move |surface, progress| {
                        surface.opacity(if fade_in { progress } else { 1. - progress })
                    },
                )
                .into_any_element()
        } else {
            pane_content
        };
        let measurement_owner = cx.weak_entity();
        let measurement = canvas(
            move |bounds, window, cx| {
                if bounds.size.width > px(0.) {
                    let width_design = bounds.size.width / design::ui_px(1.0, scale);
                    let height_design = bounds.size.height / design::ui_px(1.0, scale);
                    let owner = measurement_owner.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = owner.update(cx, |pane, cx| {
                            if height_design.is_finite()
                                && height_design > 0.0
                                && (pane.pane_height_design - height_design).abs() >= 1.0
                            {
                                pane.pane_height_design = height_design;
                                cx.notify();
                            }
                            pane.update_pane_width(width_design, window, cx);
                        });
                    });
                }
            },
            |_, _, _, _| (),
        )
        .absolute()
        .size_full();
        let upper_workspace = div()
            .w_full()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child({
                let geometry = self.decoration_bounds.pane.clone();
                canvas(
                    move |bounds, _, _| geometry.set(Some(bounds)),
                    |_, _, _, _| (),
                )
                .absolute()
                .size_full()
            })
            .when(
                detail_mounted
                    && !self.compact_detail
                    && has_status_bar
                    && !self.watcher.enabled
                    && !conversation_presented,
                |workspace| {
                    let toolbar = self.companion.read(cx).status_bar_bounds.clone();
                    let column = self.decoration_bounds.chat_column.clone();
                    workspace.child(
                        div().absolute().inset_0().opacity(composer_reveal).child(
                            canvas(
                                |_, _, _| (),
                                move |pane_bounds, _, window, _| {
                                    let (Some(toolbar), Some(column)) =
                                        (toolbar.get(), column.get())
                                    else {
                                        return;
                                    };
                                    let visible =
                                        toolbar.intersect(&column).intersect(&pane_bounds);
                                    let width = pane_bounds.right() - toolbar.right();
                                    if visible.is_empty() || width <= gpui_kit::px(0.) {
                                        return;
                                    }
                                    // Continue only the exposed right-hand surface. The
                                    // existing bar paints the left side once, while its
                                    // controls and drawer keep their original width.
                                    let extension = Bounds::new(
                                        point(toolbar.right(), visible.top()),
                                        size(width, visible.size.height),
                                    );
                                    window.paint_quad(fill(
                                        extension,
                                        crate::surface_blend::background(
                                            crate::surface_blend::Area::Pane,
                                            palette.paper,
                                        ),
                                    ));
                                    if toolbar.top() >= visible.top()
                                        && toolbar.top() < visible.bottom()
                                    {
                                        window.paint_quad(fill(
                                            Bounds::new(
                                                point(extension.left(), toolbar.top()),
                                                size(width, gpui_kit::px(1.)),
                                            ),
                                            rgb(palette.line),
                                        ));
                                    }
                                },
                            )
                            .absolute()
                            .size_full(),
                        ),
                    )
                },
            )
            .child(header)
            .child(pane_content);
        div()
            .key_context("MonitterChat")
            .track_focus(&self.focus)
            .can_drop({
                let attachments = self.attachments.clone();
                move |value, _, cx| {
                    value.is::<gpui_kit::ExternalPaths>() && attachments.read(cx).can_choose()
                }
            })
            .on_drop(cx.listener(|pane, paths: &gpui_kit::ExternalPaths, _, cx| {
                pane.attachments.update(cx, |attachments, cx| {
                    attachments.attach_paths(paths.paths().to_vec(), cx);
                });
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(
                |pane, _: &gpui_kit::component::input::MoveUp, window, cx| {
                    if pane.handle_keyboard_scroll("up", &gpui_kit::Modifiers::default(), window, cx) {
                        cx.stop_propagation();
                        return;
                    }
                    if pane.composer_keyboard_available(window, cx)
                        && pane.slash.update(cx, |slash, cx| {
                            slash.handle_action(crate::slash_palette::PaletteAction::Previous, cx)
                        })
                    {
                        cx.stop_propagation();
                    }
                },
            ))
            .capture_action(cx.listener(
                |pane, _: &gpui_kit::component::input::MoveDown, window, cx| {
                    if pane.handle_keyboard_scroll("down", &gpui_kit::Modifiers::default(), window, cx) {
                        cx.stop_propagation();
                        return;
                    }
                    if pane.composer_keyboard_available(window, cx)
                        && pane.slash.update(cx, |slash, cx| {
                            slash.handle_action(crate::slash_palette::PaletteAction::Next, cx)
                        })
                    {
                        cx.stop_propagation();
                    }
                },
            ))
            .capture_action(cx.listener(
                |pane, _: &gpui_kit::component::input::MovePageUp, window, cx| {
                    if pane.handle_keyboard_scroll("pageup", &gpui_kit::Modifiers::default(), window, cx) {
                        cx.stop_propagation();
                    }
                },
            ))
            .capture_action(cx.listener(
                |pane, _: &gpui_kit::component::input::MovePageDown, window, cx| {
                    if pane.handle_keyboard_scroll("pagedown", &gpui_kit::Modifiers::default(), window, cx) {
                        cx.stop_propagation();
                    }
                },
            ))
            .capture_action(cx.listener(
                |pane, action: &gpui_kit::component::input::Enter, window, cx| {
                    if !action.shift
                        && !window.has_active_dialog(cx)
                        && pane.composer_keyboard_available(window, cx)
                    {
                        if pane.watcher.enabled || pane.watcher.modal_open {
                            pane.send_watcher_interjection(cx);
                            cx.stop_propagation();
                            return;
                        }
                        let text = pane.composer.read(cx).value().to_string();
                        let handled = pane.slash.update(cx, |slash, cx| {
                            let typed_submit = chat_slash::typed_submit_before_menu(&text);
                            slash.sync_input(text, cx);
                            if typed_submit {
                                slash.submit_typed_input(cx)
                            } else {
                                slash
                                    .handle_action(crate::slash_palette::PaletteAction::Confirm, cx)
                            }
                        });
                        if handled {
                            cx.stop_propagation();
                        } else if composer_enter_sends(
                            pane.snapshot["settings"]["sendWithEnter"]
                                .as_bool()
                                .unwrap_or(false),
                            action.secondary,
                            action.shift,
                        ) {
                            pane.send(cx);
                            cx.stop_propagation();
                        }
                    }
                },
            ))
            .capture_action(cx.listener(
                |pane, _: &gpui_kit::component::input::Escape, window, cx| {
                    if pane.composer_keyboard_available(window, cx)
                        && pane.slash.update(cx, |slash, cx| {
                            slash.handle_action(crate::slash_palette::PaletteAction::Dismiss, cx)
                        })
                    {
                        cx.stop_propagation();
                    }
                },
            ))
            .capture_key_down(cx.listener(|pane, event: &KeyDownEvent, window, cx| {
                if pane.approval_popup_open {
                    if event.keystroke.key == "escape" {
                        pane.approval_popup_open = false;
                        window.focus(&pane.focus, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }
                    return;
                }

                let voice_presented = pane.conversation.read(cx).presented();
                if voice_presented
                    && !window.has_active_dialog(cx)
                    && !pane.has_pending_user_question()
                    && !crate::preferences_modal::workspace_blocked(cx)
                {
                    if event.keystroke.key == "escape"
                        && !pane.slash.read(cx).is_open()
                        && !pane.composer.update(cx, |input, cx| {
                            EntityInputHandler::marked_text_range(input, window, cx).is_some()
                        })
                    {
                        pane.conversation.update(cx, |voice, cx| voice.end(cx));
                        window.focus(&pane.composer.read(cx).focus_handle(cx), cx);
                        cx.stop_propagation();
                        return;
                    }
                    let m = &event.keystroke.modifiers;
                    if event.keystroke.key == "space"
                        && !m.control
                        && !m.platform
                        && !m.alt
                        && !m.shift
                        && !pane.composer.read(cx).focus_handle(cx).is_focused(window)
                        && pane.conversation.read(cx).push_to_talk_enabled()
                    {
                        pane.conversation
                            .update(cx, |voice, cx| voice.push_to_talk(true, cx));
                        cx.stop_propagation();
                        return;
                    }
                }

                if pane.handle_picker_shortcut(event, window, cx)
                    || pane.handle_keyboard_scroll(&event.keystroke.key, &event.keystroke.modifiers, window, cx)
                {
                    cx.stop_propagation();
                    return;
                }

                if std::env::var_os("MONITTER_GPUI_TRACE_COMPOSER_KEYS").is_some()
                    && matches!(
                        event.keystroke.key.as_str(),
                        "up" | "down" | "escape" | "enter"
                    )
                {
                    eprintln!(
                        "[composer-key] key={} focused={} paletteOpen={}",
                        event.keystroke.key,
                        pane.composer.read(cx).focus_handle(cx).is_focused(window),
                        pane.slash.read(cx).is_open()
                    );
                }
                if matches!(
                    event.keystroke.key.as_str(),
                    "up" | "down" | "escape" | "enter"
                ) && !pane.watcher.enabled
                    && !pane.watcher.modal_open
                    && pane.composer.read(cx).focus_handle(cx).is_focused(window)
                    && !pane.composer.update(cx, |input, cx| {
                        EntityInputHandler::marked_text_range(input, window, cx).is_some()
                    })
                {
                    let m = &event.keystroke.modifiers;
                    let typed_submit = typed_submit_for_key(
                        &event.keystroke.key,
                        m.shift,
                        m.alt,
                        m.control,
                        m.platform,
                        || {
                            let text = pane.composer.read(cx).value();
                            pane.slash
                                .update(cx, |slash, cx| slash.sync_input(text.to_string(), cx));
                            text
                        },
                    );
                    let handled = pane.slash.update(cx, |slash, cx| {
                        if typed_submit {
                            slash.submit_typed_input(cx)
                        } else {
                            slash.handle_key(event, cx)
                        }
                    });
                    if handled {
                        cx.stop_propagation();
                    }
                }
            }))
            .capture_key_up(cx.listener(|pane, event: &KeyUpEvent, _, cx| {
                if event.keystroke.key == "space" {
                    pane.conversation
                        .update(cx, |voice, cx| voice.push_to_talk(false, cx));
                }
            }))
            .on_action(cx.listener(|pane, _: &SendMessage, window, cx| {
                if !window.has_active_dialog(cx) && pane.composer_keyboard_available(window, cx) {
                    if pane.watcher.enabled || pane.watcher.modal_open {
                        pane.send_watcher_interjection(cx);
                    } else {
                        pane.send(cx);
                    }
                }
            }))
            .on_key_down(cx.listener(|pane, event: &KeyDownEvent, window, cx| {
                if pane.handle_keyboard_scroll(&event.keystroke.key, &event.keystroke.modifiers, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if pane.focus.is_focused(window)
                    && !pane.busy
                    && !(pane.user_questions_in_watch() && pane.watcher.composer_hidden)
                    && !pane.conversation.read(cx).presented()
                    && !pane.has_pending_user_question()
                    && !pane.approval_popup_open
                    && !crate::preferences_modal::workspace_blocked(cx)
                    && !event.keystroke.modifiers.control
                    && !event.keystroke.modifiers.platform
                {
                    if let Some(text) = event
                        .keystroke
                        .key_char
                        .as_deref()
                        .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
                    {
                        let focus = pane.composer.read(cx).focus_handle(cx);
                        window.focus(&focus, cx);
                        pane.composer.update(cx, |input, cx| {
                            input.replace_text_in_range(None, text, window, cx)
                        });
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                }
                let modifiers = &event.keystroke.modifiers;
                if event.keystroke.key == "escape"
                    && pane.has_pending_user_question()
                    && pane.user_question_focus.contains_focused(window, cx)
                {
                    if let Some(id) = pane.interaction_request_id.clone() {
                        pane.cancel_user_question(&id, cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                if event.keystroke.key == "escape" && pane.watcher.interject_open {
                    pane.watcher.interject_open = false;
                    window.focus(&pane.focus, cx);
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if event.keystroke.key == "escape" && pane.watcher.enabled {
                    pane.toggle_watcher(window, cx);
                    cx.stop_propagation();
                    return;
                }
                if event.keystroke.key == "escape"
                    && !window.has_active_dialog(cx)
                    && pane
                        .companion
                        .update(cx, |child, cx| child.dismiss_drawer(cx))
                {
                    window.focus(&pane.focus, cx);
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if event.keystroke.key == "escape" && pane.approval_popup_open {
                    pane.approval_popup_open = false;
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }

                if event.keystroke.key == "escape"
                    && !modifiers.control
                    && !modifiers.platform
                    && !modifiers.alt
                    && !modifiers.shift
                    && pane.compact_detail
                    && pane.companion_visible
                    && !window.has_active_dialog(cx)
                {
                    pane.companion_visible = false;
                    pane.companion_saved_visible = false;
                    pane.emit_secondary_sidebar_change(cx);
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                // Child controls and the dismissals above get first use of Esc.
                // With no transient UI left to close, it toggles the pane mode.
                if event.keystroke.key == "escape"
                    && !modifiers.control
                    && !modifiers.platform
                    && !modifiers.alt
                    && !modifiers.shift
                    && !pane.watcher.modal_open
                    && !window.has_active_dialog(cx)
                    && !crate::preferences_modal::workspace_blocked(cx)
                    && !pane.composer.update(cx, |input, cx| {
                        EntityInputHandler::marked_text_range(input, window, cx).is_some()
                    })
                {
                    pane.toggle_watcher(window, cx);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|pane, _, _, cx| cx.emit(ChatEvent::Focused(pane.task_id()))),
            )
            .size_full()
            .relative()
            .flex()
            .flex_col()
            // The retained dock background paints the focus/hover surface.
            .when(self.dock_group.is_none(), |this| {
                this.bg(crate::surface_blend::tinted_pane_background(
                    palette.paper,
                    palette.dark,
                    0.15,
                ))
            })
            .text_color(rgb(palette.ink))
            .child(measurement)
            .child(upper_workspace)
            .children(approval_overlay)
            .into_any_element()
    }
}
// Comparison-only override; normal app launches retain Tauri's default.
// Per-pane saved width persistence remains owned by the UI layout work.
fn reference_detail_width() -> f32 {
    std::env::var("MONITTER_GPUI_REFERENCE_DETAIL_WIDTH")
        .ok()
        .and_then(|value| value.parse::<f32>().ok())
        .filter(|width| width.is_finite() && (260.0..=1600.0).contains(width))
        .unwrap_or(292.0)
}
const COMPACT_DETAIL_BREAKPOINT: f32 = 700.0;
const COMPACT_DETAIL_MIN_WIDTH: f32 = 260.0;
const COMPACT_DETAIL_GUTTER: f32 = 24.0;
const WIDE_DETAIL_GUTTER: f32 = 300.0;

fn should_hide_detail_on_compact_entry(was_compact: bool, is_compact: bool, visible: bool) -> bool {
    !was_compact && is_compact && visible
}

fn compact_detail_width(pane_width: f32, saved_width: f32) -> f32 {
    (pane_width - COMPACT_DETAIL_GUTTER)
        .max(0.0)
        .min(saved_width.max(COMPACT_DETAIL_MIN_WIDTH))
}

fn wide_detail_max_width(pane_width: f32) -> f32 {
    (pane_width - WIDE_DETAIL_GUTTER).clamp(260.0, 1600.0)
}

#[cfg(test)]
mod message_bubble_corner_tests {
    use super::message_bubble_corners;
    use gpui_kit::px;

    #[::core::prelude::v1::test]
    fn default_corners_preserve_directional_tails() {
        assert_eq!(
            message_bubble_corners(false, false, true, px(12.), px(3.)),
            [12., 12., 12., 3.].map(px),
        );
        assert_eq!(
            message_bubble_corners(false, false, false, px(12.), px(3.)),
            [12., 12., 3., 12.].map(px),
        );
    }

    #[::core::prelude::v1::test]
    fn override_rounds_only_exposed_corners_and_accepts_zero() {
        for user in [false, true] {
            for (prev, next, expected) in [
                (false, false, [7., 7., 7., 7.]),
                (false, true, [7., 7., 0., 0.]),
                (true, false, [0., 0., 7., 7.]),
                (true, true, [0., 0., 0., 0.]),
            ] {
                assert_eq!(
                    message_bubble_corners(prev, next, user, px(7.), px(7.)),
                    expected.map(px),
                );
                assert_eq!(
                    message_bubble_corners(prev, next, user, px(0.), px(0.)),
                    [px(0.); 4],
                );
            }
        }
    }
}

#[cfg(test)]
mod compact_detail_tests {
    use super::{
        COMPACT_DETAIL_BREAKPOINT, compact_detail_width, should_hide_detail_on_compact_entry,
        wide_detail_max_width,
    };

    #[::core::prelude::v1::test]
    fn pane_local_breakpoint_and_entry_transition_match_tauri_behavior() {
        assert_eq!(COMPACT_DETAIL_BREAKPOINT, 700.0);
        assert!(should_hide_detail_on_compact_entry(false, true, true));
        assert!(!should_hide_detail_on_compact_entry(false, true, false));
        assert!(!should_hide_detail_on_compact_entry(true, true, true));
        assert!(!should_hide_detail_on_compact_entry(true, false, true));
    }

    #[::core::prelude::v1::test]
    fn compact_overlay_uses_saved_width_with_minimum_and_pane_gutter() {
        assert_eq!(compact_detail_width(680.0, 200.0), 260.0);
        assert_eq!(compact_detail_width(680.0, 420.0), 420.0);
        assert_eq!(compact_detail_width(400.0, 500.0), 376.0);
        assert_eq!(compact_detail_width(20.0, 500.0), 0.0);
    }

    #[::core::prelude::v1::test]
    fn wide_detail_cap_reserves_conversation_space() {
        assert_eq!(wide_detail_max_width(1000.0), 700.0);
        assert_eq!(wide_detail_max_width(700.0), 400.0);
        assert_eq!(wide_detail_max_width(400.0), 260.0);
        assert_eq!(wide_detail_max_width(4000.0), 1600.0);
    }
}

impl ChatPane {
    pub(crate) fn set_dock_group(
        &mut self,
        group: Option<WeakEntity<gpui_kit::component::dock::TabGroup>>,
        cx: &mut Context<Self>,
    ) {
        self.dock_group = group;
        cx.notify();
    }

    pub(crate) fn set_header_controls_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.header_controls_hovered != hovered {
            self.header_controls_hovered = hovered;
            cx.notify();
        }
    }

    pub(crate) fn set_header_logo_hosted(&mut self, hosted: bool, cx: &mut Context<Self>) {
        if self.header_logo_hosted.replace(hosted) != hosted {
            if !hosted {
                self.decoration_bounds.header_logo.set(None);
            }
            cx.notify();
        }
    }

    /// Record that `NativePanel` is mounting `header_provider_logo` as a
    /// sibling overlay without mutating `ChatPane` during `NativePanel::render`.
    pub(crate) fn mark_header_logo_hosted(&self) {
        self.header_logo_hosted.set(true);
    }

    fn header_metrics(&self) -> (bool, f32, f32) {
        let tern_tiles =
            design::tile_theme() == monitter_lib::experimental_desktop::NativeTileTheme::Tern;
        let density = field(&self.snapshot["settings"], "interfaceDensity");
        let header_padding_y = match (tern_tiles, density.as_str()) {
            (true, "spacious") => 8.,
            (true, _) => 6.,
            (false, "tight") => space::TIGHT,
            (false, "spacious") => space::GROUP,
            _ => space::INSET,
        };
        let avatar_size = match (tern_tiles, density.as_str()) {
            (true, _) => 24.,
            (false, "tight") => 26.,
            (false, "spacious") => 34.,
            _ => 30.,
        };
        (tern_tiles, header_padding_y, avatar_size)
    }

    pub(crate) fn pane_header_height(&self) -> Pixels {
        let (_, header_padding_y, avatar_size) = self.header_metrics();
        px(avatar_size + 2. * header_padding_y)
    }
    pub(super) fn render_chat_header(
        &self,
        task: Option<&Value>,
        agents: &[Value],
        palette: design::Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let agent = task.and_then(|task| {
            agents
                .iter()
                .find(|agent| field(agent, "id") == field(task, "agentId"))
        });
        let title = task
            .map(|task| {
                crate::task_identity::title(
                    task,
                    self.snapshot["messages"].as_array().into_iter().flatten(),
                )
            })
            .unwrap_or_else(|| "Workspace".into());
        let title = if crate::activity_effects::is_naming(&self.task_id(), cx) {
            crate::naming_title::render(
                &self.task_id(),
                "header",
                title.into(),
                palette.accent,
                window,
                cx,
            )
        } else {
            div().child(title).into_any_element()
        };
        let name = agent
            .map(|agent| field(agent, "name"))
            .unwrap_or_else(|| "monitter".into());
        let color = agent
            .map(|agent| design::parse_color(&field(agent, "color"), palette.accent))
            .unwrap_or(palette.accent);
        let provider_icon = task.and_then(|task| {
            branding::provider_for_ink(&field(task, "provider"), &field(task, "model"), palette.ink)
        });
        let (tern_tiles, header_padding_y, avatar_size) = self.header_metrics();
        let hosted = self.header_logo_hosted.get();
        let logo_visible = provider_icon.is_some()
            && !self.watcher.enabled
            && (!hosted || !self.approval_popup_open);
        // Working motion belongs to the header in both layouts, never the dock tab.
        let animate_identity = logo_visible
            && self.is_working()
            && !self.approval_popup_open
            && !self.conversation.read(cx).presented()
            && !cx.reduce_motion()
            && crate::native_motion::motion_allowed();
        let logo_size = px(22. * avatar_size / 30.);
        if !logo_visible {
            self.decoration_bounds.header_logo.set(None);
        }
        #[cfg(feature = "performance-profiling")]
        let owner_pane = cx.entity_id();
        let logo_changed = {
            let mut content = self.header_provider_logo_content.borrow_mut();
            #[cfg(feature = "performance-profiling")]
            {
                content.set(
                    provider_icon.clone(),
                    logo_size,
                    animate_identity,
                    logo_visible,
                    hosted,
                    owner_pane,
                )
            }
            #[cfg(not(feature = "performance-profiling"))]
            {
                content.set(
                    provider_icon.clone(),
                    logo_size,
                    animate_identity,
                    logo_visible,
                    hosted,
                )
            }
        };
        if logo_changed {
            gpui_kit::App::notify(cx, self.header_provider_logo.entity_id());
        }
        let identity_mark = if provider_icon.is_some() {
            let logo_slot = if hosted {
                let geometry = self.decoration_bounds.header_logo.clone();
                let logo_id = self.header_provider_logo.entity_id();
                div()
                    .size(logo_size)
                    .flex_shrink_0()
                    .debug_selector(|| "chat-header-provider-logo-slot".into())
                    .child(
                        canvas(
                            move |bounds, _, cx| {
                                let previous = geometry.replace(Some(bounds));
                                if previous != Some(bounds) {
                                    cx.notify(logo_id);
                                }
                            },
                            |_, _, _, _| (),
                        )
                        .size_full(),
                    )
                    .into_any_element()
            } else {
                self.header_provider_logo
                    .clone()
                    .cached(StyleRefinement::default().size(logo_size).flex_shrink_0())
                    .into_any_element()
            };
            div()
                .size(px(avatar_size))
                .flex_shrink_0()
                .relative()
                .top(px(3.))
                .flex()
                .items_center()
                .justify_center()
                .child(logo_slot)
                .into_any_element()
        } else {
            div()
                .size(px(avatar_size))
                .flex_shrink_0()
                .rounded_md()
                .bg(rgb(color))
                .text_color(rgb(design::avatar_foreground(color)))
                .text_size(px(13.))
                .flex()
                .items_center()
                .justify_center()
                .child(name.chars().next().unwrap_or('m').to_string())
                .into_any_element()
        };
        let identity_mark = if let Some(group) = self.dock_group.clone() {
            use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
            let owner = cx.weak_entity();
            let task_id = self.task_id();
            let can_archive = task.is_some_and(|task| {
                field(task, "id") == task_id && field(task, "status") != "running"
            });
            Button::new("header-pane-menu")
                .compact()
                .ghost()
                .w(px(avatar_size))
                .h(px(avatar_size))
                .p_0()
                .rounded(px(4.))
                .child(identity_mark)
                .debug_selector(|| "chat-header-menu-trigger".into())
                .accessibility_label("Chat pane menu")
                .on_click(|_, _, cx| cx.stop_propagation())
                .tooltip("Pane menu")
                .dropdown_menu(move |menu, window, cx| {
                    let Some(group) = group.upgrade() else {
                        return menu;
                    };
                    // Read selection/zoom/close policy at opening time,
                    // even when this header came from the retained cache.
                    let context = group.read(cx).context(cx);
                    let rename_owner = owner.clone();
                    let archive_owner = owner.clone();
                    let provider_owner = owner.clone();
                    let rename_id = task_id.clone();
                    let archive_id = task_id.clone();
                    let provider_id = task_id.clone();
                    let menu = menu
                        .item(
                            PopupMenuItem::new("Rename chat…").on_click(move |_, window, cx| {
                                let _ = rename_owner.update(cx, |pane, cx| {
                                    if pane.task_id() == rename_id {
                                        pane.open_task_action(false, window, cx);
                                    }
                                });
                            }),
                        )
                        .item(
                            PopupMenuItem::new("Change provider…")
                                .disabled(!can_archive)
                                .on_click(move |_, window, cx| {
                                    let _ = provider_owner.update(cx, |pane, cx| {
                                        if pane.task_id() == provider_id {
                                            pane.open_provider_switch(window, cx);
                                        }
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new("Archive chat")
                                .disabled(!can_archive)
                                .on_click(move |_, window, cx| {
                                    let _ = archive_owner.update(cx, |pane, cx| {
                                        if pane.task_id() == archive_id {
                                            pane.open_task_action(true, window, cx);
                                        }
                                    });
                                }),
                        );
                    gpui_kit::component::dock::pane_menu(menu, &context, window, cx)
                })
                .anchor(Anchor::TopLeft)
                .into_any_element()
        } else {
            identity_mark
        };
        let identity = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(if tern_tiles { 8. } else { space::INSET }))
            .child(
                div().flex_1().min_w_0().flex().flex_col().child(
                    div()
                        .text_size(px(11.2))
                        .when(tern_tiles, |title| title.relative().top(px(2.)))
                        .font_weight(if tern_tiles {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::SEMIBOLD
                        })
                        .truncate()
                        .child(title),
                ),
            );
        let identity = if tern_tiles {
            if let Some(group) = self.dock_group.as_ref().and_then(|group| group.upgrade()) {
                gpui_kit::component::dock::pane_drag_region(
                    identity,
                    &group.read(cx).context(cx),
                    cx,
                )
                .into_any_element()
            } else {
                identity.into_any_element()
            }
        } else {
            identity.into_any_element()
        };
        use gpui_kit::component::tooltip::ManagedTooltipExt as _;
        let mcp_label = task.and_then(|t| t["id"].as_str())
            .and_then(|id| cx.try_global::<crate::PaneMcpPresence>()?.0.get(id)).cloned();
        let mut header = div()
            .id("chat-pane-header")
            .debug_selector(|| "chat-pane-header".into())
            // Keep avatar and row geometry aligned with the native density tokens.
            .h(px(avatar_size + 2. * header_padding_y))
            .flex_shrink_0()
            .relative()
            .overflow_hidden()
            .flex()
            .items_center()
            .gap(px(if tern_tiles { 8. } else { space::INSET }))
            // The identity control is square, so matching the row's vertical
            // inset keeps its visible mark equidistant from the top and left
            // pane borders.
            .pl(px(if tern_tiles {
                header_padding_y
            } else {
                space::GROUP
            }))
            .pr(px(if tern_tiles {
                (avatar_size + 2. * header_padding_y - 24.) / 2.
            } else {
                space::GROUP
            }))
            .child({
                let geometry = self.decoration_bounds.header.clone();
                canvas(
                    move |bounds, _, _| geometry.set(Some(bounds)),
                    |_, _, _, _| (),
                )
                .absolute()
                .size_full()
            })
            .when(
                !self.approval_popup_open && !self.conversation.read(cx).presented(),
                |header| {
                    header.children(crate::activity_effects::for_task_in_window(
                        &self.task_id(),
                        "header-wash",
                        crate::activity_sparkles::SparkleLayout::HeaderWash,
                        true,
                        window,
                        cx,
                    ))
                },
            )
            .when(self.watcher.enabled, |header| {
                header.child(
                    Button::new("chat-mode-chat")
                        .compact()
                        .ghost()
                        .w(px(avatar_size))
                        .h(px(avatar_size))
                        .text_color(rgb(palette.muted))
                        .icon(
                            Icon::default()
                                .data(gpui_kit::assets::__private::ArrowLeft.1)
                                .with_size(px(14.)),
                        )
                        .debug_selector(|| "chat-mode-chat".into())
                        .accessibility_label("Show chat")
                        .tooltip("Return this pane to Chat mode")
                        .on_click(
                            cx.listener(|pane, _, window, cx| pane.toggle_watcher(window, cx)),
                        ),
                )
            })
            .when(!self.watcher.enabled, |header| {
                header.child(identity_mark)
            })
            .when_some(mcp_label, |header, label| {
                header.child(div().id("mcp-presence").debug_selector(|| "chat-header-mcp-presence".into())
                    .flex_shrink_0().flex().items_center().justify_center().size(px(20.)).rounded_md()
                    .bg(rgb(design::mix_rgb(palette.panel, design::MCP_SENDER_TINT, 0.22)))
                    .role(gpui_kit::accesskit::Role::Label).aria_label(label.clone())
                    .child(Icon::new(IconName::Bot).size(px(14.)).text_color(rgb(palette.ink)))
                    .managed_tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(window, cx)))
            })
            .when(!self.watcher.enabled, |header| header.child(identity));

        if self.watcher.enabled {
            if let Some(group) = self.dock_group.as_ref().and_then(|group| group.upgrade()) {
                let context = group.read(cx).context(cx);
                header = header
                    .child(gpui_kit::component::dock::pane_drag_region(
                        div().flex_1().h_full(),
                        &context,
                        cx,
                    ))
                    .child(
                        div()
                            .id("watch-header-controls")
                            .debug_selector(|| "watch-header-controls".into())
                            .w(px(0.))
                            .max_w(px(0.))
                            .opacity(0.)
                            .overflow_hidden()
                            .when(self.header_controls_hovered, |style| {
                                style.w(px(24.)).max_w(px(24.)).opacity(1.)
                            })
                            .child(
                                gpui_kit::component::dock::pane_close_control(&context, cx)
                                    .w(px(24.))
                                    .h(px(24.))
                                    .p_0()
                                    .debug_selector(|| "watch-header-close".into()),
                            ),
                    );
            }
            return header.into_any_element();
        }
        let sidebar_toggle = Button::new("toggle-pane-secondary-sidebar")
            .debug_selector(|| "toggle-pane-secondary-sidebar".into())
            .compact()
            .text()
            .when(tern_tiles, |button| button.w(px(24.)).h(px(24.)).p_0())
            .icon(
                Icon::default()
                    .data(gpui_kit::assets::__private::PanelRight.1)
                    .with_size(px(16.)),
            )
            .accessibility_label(if self.companion_visible {
                "Hide this pane's secondary sidebar"
            } else {
                "Show this pane's secondary sidebar"
            })
            .on_click(cx.listener(|pane, _, _, cx| pane.toggle_companion(cx)));
        if let Some(group) = self
            .dock_group
            .as_ref()
            .and_then(|group| group.upgrade())
            .filter(|_| tern_tiles)
        {
            let context = group.read(cx).context(cx);
            // Equal insets around the close control, mirrored across the divider.
            let inset = px((avatar_size + 2. * header_padding_y - 24.) / 2.);
            let expanded_width = if self.pane_width_design >= 420. {
                91.
            } else {
                61.
            };
            header = header.child(
                div()
                    .id("chat-header-controls")
                    .debug_selector(|| "chat-header-controls".into())
                    .flex()
                    .items_center()
                    .gap(inset)
                    .w(px(0.))
                    .max_w(px(0.))
                    .opacity(0.)
                    .overflow_hidden()
                    .when(self.header_controls_hovered, move |style| {
                        style
                            .w(px(expanded_width))
                            .max_w(px(expanded_width))
                            .opacity(1.)
                    })
                    .when(self.pane_width_design >= 420., |controls| {
                        controls.children(
                            gpui_kit::component::dock::pane_zoom_control(&context, cx).map(
                                |button| {
                                    button
                                        .w(px(24.))
                                        .h(px(24.))
                                        .p_0()
                                        .debug_selector(|| "chat-header-zoom".into())
                                },
                            ),
                        )
                    })
                    .child(sidebar_toggle)
                    .child(
                        div()
                            .flex_shrink_0()
                            .w(px(1.))
                            .h(px(18.))
                            .bg(rgb(palette.ink).opacity(0.24)),
                    )
                    .child(
                        gpui_kit::component::dock::pane_close_control(&context, cx)
                            .w(px(24.))
                            .h(px(24.))
                            .p_0()
                            .debug_selector(|| "chat-header-close".into()),
                    ),
            );
        } else {
            header = header.child(
                div()
                    .id("chat-header-controls")
                    .debug_selector(|| "chat-header-controls".into())
                    .w(px(0.))
                    .max_w(px(0.))
                    .opacity(0.)
                    .overflow_hidden()
                    .when(self.header_controls_hovered, |style| {
                        style.w(px(40.)).max_w(px(40.)).opacity(1.)
                    })
                    .child(sidebar_toggle),
            );
        }
        header.into_any_element()
    }
}

#[cfg(all(test, feature = "visual-export"))]
mod voice_window_rehost_tests {
    use super::{ChatPane, DesktopService};
    use gpui_kit::{
        AppContext as _, Context, FocusHandle, InteractiveElement as _, IntoElement, Render,
        Styled as _, TestAppContext, VisualTestContext, Window, div,
    };
    use serde_json::json;
    use std::{cell::RefCell, rc::Rc};

    struct RehostVoiceRoot {
        focus: Option<FocusHandle>,
    }

    impl Render for RehostVoiceRoot {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let mut el = div().size_full();
            if let Some(focus) = &self.focus {
                el = el.track_focus(focus);
            }
            el
        }
    }

    #[gpui_kit::test]
    fn voice_window_subscriptions_rebind_on_rehost_to_window(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            #[cfg(feature = "performance-profiling")]
            {
                crate::surface_blend::initialize_for_ui_fixture();
                crate::native_motion::initialize_for_ui_fixture(cx);
            }
        });
        let pane_slot = Rc::new(RefCell::new(None));
        let root1_slot = Rc::new(RefCell::new(None));
        let win1 = cx.add_window({
            let pane_slot = pane_slot.clone();
            let root1_slot = root1_slot.clone();
            move |window, cx| {
                let snapshot = Rc::new(json!({
                    "settings":{"theme":"dark", "accent":"#6594db"},
                    "tasks":[{"id":"voice-rehost-task", "agentId":"voice-rehost-agent",
                        "title":"Voice rehost", "provider":"codex", "status":"idle",
                        "hostId":"voice-host", "cwd":"/synthetic/voice"}],
                    "agents":[{"id":"voice-rehost-agent", "name":"Synthetic agent", "provider":"codex"}],
                    "messages":[], "events":[], "approvalRequests":[], "queuedMessages":[],
                    "sharing":{}, "hosts":[], "channels":[],
                }));
                let pane = cx.new(|cx| {
                    let mut pane = ChatPane::new(
                        "voice-rehost-task".into(),
                        DesktopService::disconnected_for_ui_fixture(),
                        snapshot,
                        Some("synthetic-voice-rehost".into()),
                        window,
                        cx,
                    );
                    pane.service = None;
                    pane
                });
                let focus = pane.read(cx).focus.clone();
                *pane_slot.borrow_mut() = Some(pane);
                let root = cx.new(|_| RehostVoiceRoot { focus: Some(focus) });
                *root1_slot.borrow_mut() = Some(root.clone());
                gpui_kit::component::Root::new(root, window, cx)
            }
        });
        let pane = pane_slot.borrow().as_ref().expect("ChatPane created").clone();
        let root1 = root1_slot.borrow().as_ref().expect("root1 created").clone();
        let mut v1 = VisualTestContext::from_window(win1.into(), cx);
        v1.run_until_parked();

        // Source window focus-out (while active) & deactivation release push-to-talk before rehosting.
        v1.update(|window, _| window.activate_window());
        v1.run_until_parked();
        let before_win1_blur = pane.read_with(&v1, |p, _| p.voice_ptt_release_count);
        v1.update(|window, cx| {
            let focus = pane.read(cx).focus.clone();
            window.focus(&focus, cx);
            window.draw(cx).clear(cx);
            window.blur(cx);
            window.draw(cx).clear(cx);
        });
        v1.run_until_parked();
        let after_win1_blur = pane.read_with(&v1, |p, _| p.voice_ptt_release_count);
        assert!(
            after_win1_blur > before_win1_blur,
            "focusing out on active source window must release push-to-talk"
        );
        v1.deactivate_window();
        let after_win1_deactivate = pane.read_with(&v1, |p, _| p.voice_ptt_release_count);
        assert!(
            after_win1_deactivate > after_win1_blur,
            "deactivating source window must release push-to-talk"
        );

        // Rehost ChatPane to a second native window.
        let moved = pane.clone();
        let win2 = cx.add_window(move |window, cx| {
            moved
                .update(cx, |pane, cx| pane.rehost_to_window(window, cx))
                .unwrap();
            let focus = moved.read(cx).focus.clone();
            let root = cx.new(|_| RehostVoiceRoot { focus: Some(focus) });
            gpui_kit::component::Root::new(root, window, cx)
        });
        let mut v2 = VisualTestContext::from_window(win2.into(), cx);
        v2.run_until_parked();

        // Source window focus-out (while active) and deactivation must no longer fire after rehost.
        v2.deactivate_window();
        v1.update(|window, _| window.activate_window());
        v1.run_until_parked();
        let count_before_stale_win1 = pane.read_with(&v1, |p, _| p.voice_ptt_release_count);
        v1.update(|window, cx| {
            let focus = pane.read(cx).focus.clone();
            window.focus(&focus, cx);
            window.draw(cx).clear(cx);
            window.blur(cx);
            window.draw(cx).clear(cx);
        });
        v1.run_until_parked();
        v1.deactivate_window();
        assert_eq!(
            pane.read_with(&v1, |p, _| p.voice_ptt_release_count),
            count_before_stale_win1,
            "source window listeners must be dropped after rehost"
        );

        // Detach source root focus tracking and verify destination window listeners fire.
        v1.update(|window, cx| {
            root1.update(cx, |root, _| root.focus = None);
            window.draw(cx).clear(cx);
        });
        v2.update(|window, _| window.activate_window());
        v2.run_until_parked();
        let before_win2_blur = pane.read_with(&v2, |p, _| p.voice_ptt_release_count);
        v2.update(|window, cx| {
            let focus = pane.read(cx).focus.clone();
            window.focus(&focus, cx);
            window.draw(cx).clear(cx);
            window.blur(cx);
            window.draw(cx).clear(cx);
        });
        v2.run_until_parked();
        let after_win2_blur = pane.read_with(&v2, |p, _| p.voice_ptt_release_count);
        assert!(
            after_win2_blur > before_win2_blur,
            "destination window focus-out must release push-to-talk after rehost"
        );
        v2.deactivate_window();
        let after_win2_deactivate = pane.read_with(&v2, |p, _| p.voice_ptt_release_count);
        assert!(
            after_win2_deactivate > after_win2_blur,
            "destination window deactivation must release push-to-talk after rehost"
        );

        v1.update(|window, _| window.remove_window());
        v2.update(|window, _| window.remove_window());
    }
}
