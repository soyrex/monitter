//! Experimental native desktop. The backend remains the sole state authority.
use crate::design::ui_scaled_px as px;
use gpui_kit::{
    component::{
        Disableable,
        WindowExt as _,
        button::*,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        resizable::{ResizablePanelEvent, ResizableState, h_resizable, resizable_panel},
    },
    prelude::*,
    *,
};
use monitter_gpui_desktop::native_state::ApplyResult;
use monitter_gpui_desktop::native_publication::{self, PublicationChanges, PublicationIndex, PreparedPublication};
use std::sync::Arc;
use monitter_lib::experimental_desktop::{
    ChannelMessagesPage, DesktopService, NativeAttachmentDraft, NativeBrowserMetadata,
    NativeChatPanePreferences, NativeDetailTab, NativePreferences, NativeWorkspaceSet, TaskMessagesPage,
};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    rc::Rc,
};
/// Native-only, not persisted in workspace or startup snapshots.
#[derive(Default)]
struct PaneMcpPresence(BTreeMap<String,String>);
impl Global for PaneMcpPresence {}
mod agents;
mod archives;
mod backend_launcher;
mod startup_bootstrap;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod restart_close;
mod restart_preferences;
mod branding;
mod browser;
mod browser_workspace;
mod channels;
mod chat;
mod chat_links;
mod task_identity;
mod image_document;
mod composer_scroll;
mod chat_task_actions;
mod fork_dialog;
mod chat_voice;
mod collaboration;
mod agent_graph;
mod plans;
mod pairing_crypto;
mod pairing_runtime;
mod pairing_host;
#[cfg(feature = "visual-export")]
mod design_system_preview;
mod command_palette;
mod palette_catalog;
mod tab_name_refresh;
mod companion_sidebar;
mod composer_footer;
mod composer_git;
mod docking;
mod draft_creation;
// GUI-only bounded storage for unsent draft forms (schema + tests).
#[allow(dead_code)]
mod draft_store;
mod empty_pane;
mod git;
mod git_workspace;
mod native_clock;
mod window_state;
mod workspace_window_state;
mod workspace_windows;
use workspace_windows::DesktopContextExt as _;
mod drawer_preferences;
mod wallpaper_accent;
mod wallpaper_backdrop;
#[cfg(target_os = "macos")]
mod wallpaper_macos;
mod wallpaper_platform;
mod wallpaper_theme;
mod workspace_tab_theme;
mod omarchy_theme;
mod omarchy_widgets;
mod omarchy_window_border;
mod omarchy_mode;
mod pane_blur_regions;
mod pane_animation_clock;
mod workspace_bar_position;
mod control_radius;
mod pane_border_opacity;
mod session_lock;
mod inert_workspace;
mod session_lock_store;
mod native_icons;
mod notifications;
mod admin_activity;
mod notification_model;
mod notification_center;
mod workspace_notification_scope;
#[cfg(test)]
mod workspace_notification_tests;
mod native_menu;
mod platform_keys;
mod preferences_modal;
mod blurred_backdrop;
mod dialog_backdrop;
mod native_motion;
use monitter_gpui_desktop::streaming_display;
mod streaming_message;
mod openui_output;
mod openui_state;
#[cfg(test)]
mod openui_runtime_tests;
mod activity_sparkles;
mod activity_patterns;
mod activity_effects;
mod activity_grid;
mod agent_dashboard;
mod activity_overview;
#[cfg(test)]
mod activity_overview_tests;
mod naming_title;
mod native_navigation;
mod shortcut_desktop;
mod native_voice_capture;
mod native_voice_session;
mod chat_conversation;
mod voice_mode_view;
mod slash_palette;
mod task_project_picker;
mod terminal;
mod neovim;
mod neovim_files;
mod neovim_workspace;
mod terminal_workspace;
mod native_session_restore;
mod terminal_theme;
mod timestamps;
mod workspace_visibility;
mod workspace_tabs;
mod workspace_sync;
mod saved_layout_preview;
mod workspace_favicon;
mod report_theme;
mod usage;
mod vim_command;
use channels::ChannelPane;
mod history;
use browser::BrowserPane;
mod design;
mod interactions;
mod mail;
mod markdown_pane;
mod pane_appearance;
mod interface_settings_sync;
mod custom_theme_live;
mod custom_theme_render;
mod interface_device_settings;
mod native_pane_highlight;
mod native_popup_occlusion;
#[cfg(all(test, feature = "visual-export"))]
mod workspace_restore_regression_tests;
mod pane_highlight_geometry;
mod surface_blend;
mod window_surface;
mod pane_approvals;
mod approval_prompt;
mod pane_details;
mod pane_events;
mod pointer_guard;
// Use the same core crate that Kit reexports so test macro paths and Kit glob
// imports resolve `gpui` to one identity.
#[cfg(test)]
extern crate gpui;
#[cfg(test)]
mod cached_modal_replay_tests;
#[cfg(test)]
mod resize_release_tests;
#[cfg(test)]
mod sidebar_resize_fixture_tests;
#[cfg(test)]
mod tab_drag_tests;
#[cfg(test)]
mod composer_enter_tests;
#[cfg(test)]
mod shortcut_input_tests;
mod response_metadata;
mod schedules;
mod sites;
mod settings;
mod shell;
mod sidebar_usage;
mod sidebar_tabs_motion;
mod layout_motion;
mod chrome_motion;
mod gui_process_metrics;
mod startup_workspace;
mod workspace_timing;
mod publication_scope;
mod dock_task_tabs;
mod state_actor;
use mail::MailPane;
mod transcript;
mod transcript_edge_fade;
#[cfg(feature = "visual-export")]
mod visual_export;
#[cfg(feature = "performance-profiling")]
mod performance_metrics;
#[cfg(feature = "performance-profiling")]
mod performance_chat;
#[cfg(feature = "performance-profiling")]
mod performance_scenario;
#[cfg(any(feature = "visual-export", feature = "performance-profiling"))]
mod surface_preview;
#[cfg(any(feature = "visual-export", feature = "performance-profiling"))]
mod workspace_window_preview;
mod workspace;
mod ideas;
use transcript::TranscriptState;
use workspace::WorkspacePane;
gpui_kit::actions!(
    monitter_desktop,
    [SendMessage, Quit]
);

// Decide retained-chat publication after effective presentation settings have
// been overlaid; raw publication indexes alone cannot detect theme changes.
fn chat_publication_policy(settings_changed: bool, needs_sync: bool, context_unchanged: bool, body_only: bool, lazy_history: bool) -> (bool, bool, bool, bool) {
    (needs_sync || settings_changed, context_unchanged && !settings_changed,
     body_only && !settings_changed, lazy_history || settings_changed)
}

fn retire_snapshot(snapshot: Rc<Value>, cx: &App) {
    if let Some(snapshot) = native_publication::take_unshared_snapshot(snapshot) {
        cx.background_executor().spawn(async move { drop(snapshot) }).detach();
    }
}
fn field(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

const SIDEBAR_ICON_THRESHOLD_PX: f32 = 120.;
fn expanded_sidebar_width(width: f32) -> f32 {
    expanded_sidebar_width_for_scale(width, 100)
}
fn expanded_sidebar_width_for_scale(width: f32, scale: u16) -> f32 {
    let minimum = SIDEBAR_ICON_THRESHOLD_PX / f32::from(design::ui_px(1., scale));
    if width.is_finite() {
        width.clamp(minimum, design::SIDEBAR_MAX_WIDTH)
    } else {
        252.
    }
}
fn saved_sidebar_width_target(
    saved: Option<f32>,
    current: f32,
    touched: bool,
    collapsed: bool,
    is_resizing: bool,
    scale: u16,
) -> Option<f32> {
    if touched || collapsed || is_resizing {
        return None;
    }
    saved
        .map(|width| expanded_sidebar_width_for_scale(width, scale))
        .filter(|desired| (current - desired).abs() >= 0.5)
}
/// Below this window width (design pixels) an expanded sidebar presents as
/// the icon rail; below `SIDEBAR_HIDE_BREAKPOINT` it is not presented at all.
const SIDEBAR_RAIL_BREAKPOINT: f32 = 560.;
const SIDEBAR_HIDE_BREAKPOINT: f32 = 420.;
/// An expanded sidebar never takes more than this share of the window.
const SIDEBAR_MAX_WINDOW_FRACTION: f32 = 0.4;

/// Window-width presentation of the main sidebar. This never changes the saved
/// width or Full/Icons/Hidden preference: enlarging the window restores them.
#[derive(Clone, Copy, Debug, PartialEq)]
enum SidebarPresentation {
    /// The saved mode, with an expanded width capped at `max_width` design px.
    Saved { max_width: f32 },
    /// Too narrow for an expanded sidebar: present the icon rail.
    Rail,
    /// Too narrow for any sidebar.
    Hidden,
}

impl SidebarPresentation {
    const UNCONSTRAINED: Self = Self::Saved { max_width: design::SIDEBAR_MAX_WIDTH };
    fn constrained(self) -> bool {
        match self {
            Self::Saved { max_width } => max_width < design::SIDEBAR_MAX_WIDTH - 0.01,
            Self::Rail | Self::Hidden => true,
        }
    }
    /// Width actually shown for a sidebar whose own layout width is `width`.
    fn shown_width(self, width: f32, scale: u16) -> f32 {
        match self {
            Self::Saved { max_width } => width.min(max_width),
            Self::Rail => design::compact_sidebar_width_design(scale),
            Self::Hidden => 0.,
        }
    }
}

fn responsive_sidebar_presentation(
    window_width_design: f32, collapsed: bool, hidden: bool, scale: u16,
) -> SidebarPresentation {
    // Unknown geometry (before the first layout) keeps the saved presentation.
    if !window_width_design.is_finite() || window_width_design <= 0. {
        return SidebarPresentation::UNCONSTRAINED;
    }
    if !hidden && window_width_design < SIDEBAR_HIDE_BREAKPOINT {
        return SidebarPresentation::Hidden;
    }
    if !hidden && !collapsed && window_width_design < SIDEBAR_RAIL_BREAKPOINT {
        return SidebarPresentation::Rail;
    }
    let max_width = (window_width_design * SIDEBAR_MAX_WINDOW_FRACTION)
        .min(design::SIDEBAR_MAX_WIDTH)
        .max(expanded_sidebar_width_for_scale(0., scale));
    SidebarPresentation::Saved { max_width }
}

fn sidebar_split_element(
    state: &Entity<ResizableState>, width_design: f32, scale: u16,
    sidebar: AnyElement, content: AnyElement,
) -> AnyElement {
    sidebar_split_with_visibility(state, width_design, scale, sidebar, content, false, false, SidebarPresentation::UNCONSTRAINED)
}

fn sidebar_split_with_visibility(
    state: &Entity<ResizableState>, width_design: f32, scale: u16,
    sidebar: AnyElement, content: AnyElement, hidden: bool, moving: bool,
    presentation: SidebarPresentation,
) -> AnyElement {
    let compact = gpui_kit::px(design::COMPACT_SIDEBAR_WIDTH_POINTS);
    let maximum = design::ui_px(design::SIDEBAR_MAX_WIDTH, scale);
    let minimum = if moving || hidden { gpui_kit::px(0.) } else { compact };
    // The panel's range clamps only the rendered width; the state's stored
    // width (and so the saved preference) is untouched by these overrides.
    let (resizable, range) = if hidden {
        (false, minimum..maximum)
    } else {
        match presentation {
            SidebarPresentation::Hidden => (false, gpui_kit::px(0.)..gpui_kit::px(0.)),
            SidebarPresentation::Rail => (false, compact..compact),
            SidebarPresentation::Saved { max_width } => {
                (true, minimum..maximum.min(design::ui_px(max_width, scale)).max(minimum))
            }
        }
    };
    h_resizable("native-sidebar-split")
        .resizable(resizable)
        .when(design::tile_theme() == monitter_lib::experimental_desktop::NativeTileTheme::Tern, |split| {
            split.with_handle_appearance(gpui_kit::component::resizable::rounded_resize_handle_appearance())
        })
        .with_state(state)
        .child(resizable_panel()
            .size(design::ui_px(width_design, scale))
            .size_range(range)
            .flex_none().child(div().size_full().overflow_hidden().child(sidebar)))
        .child(resizable_panel().child(div().size_full().child(content)))
        .into_any_element()
}

fn sidebar_resize_target(
    width_design: f32,
    collapsed: bool,
    is_resizing: bool,
    interface_scale: u16,
) -> Option<f32> {
    if is_resizing {
        return None;
    }
    let desired = if collapsed {
        design::compact_sidebar_width_design(interface_scale)
    } else {
        expanded_sidebar_width_for_scale(width_design, interface_scale)
    };
    ((width_design - desired).abs() > 0.5).then_some(desired)
}

fn sidebar_should_collapse(width_design: f32, _collapsed: bool, interface_scale: u16) -> bool {
    width_design.is_finite() && f32::from(design::ui_px(width_design,interface_scale)) < SIDEBAR_ICON_THRESHOLD_PX
}

fn rows(value: &Value, key: &str) -> Vec<Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

#[derive(Clone, Copy, PartialEq)]
enum Sidebar {
    Chats,
    Archived,
    Agents,
    Projects,
    Browser,
    Settings,
    Mail,
    Channels,
    Terminal,
    Usage,
    Subagents,
    Schedules,
    Sites,
    Git,
}
// Placeholder for saved layouts that contain the former Projects dock tab.
struct LegacyProjectsPane;
struct OpenLegacyProjects;
impl EventEmitter<OpenLegacyProjects> for LegacyProjectsPane {}
impl Render for LegacyProjectsPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().p_4().flex().flex_col().gap_3()
            .child("Projects are now in Settings.")
            .child(Button::new("open-legacy-project-settings").label("Open project settings")
                .on_click(cx.listener(|_, _, _, cx| cx.emit(OpenLegacyProjects))))
    }
}

/// A retained focus ancestor for auxiliary views whose own buttons and inputs
/// have separate focus handles. Dock shortcuts can then resolve their pane.
struct PaneFocusFrame {
    content: AnyView,
    focus: FocusHandle,
}
impl Render for PaneFocusFrame {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .track_focus(&self.focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, _, window, cx| {
                    // Preserve focused inputs; otherwise clicking auxiliary content
                    // establishes the owning pane for native dock shortcuts.
                    if !view.focus.contains_focused(window, cx) {
                        window.focus(&view.focus, cx);
                    }
                }),
            )
            .child(self.content.clone())
    }
}

struct MarkdownTypographySync {
    snapshot: workspace_windows::SnapshotToken,
    font_catalog_revision: u64,
}

impl MarkdownTypographySync {
    fn matches(&self, snapshot: &Rc<Value>, font_catalog_revision: u64) -> bool {
        self.font_catalog_revision == font_catalog_revision && self.snapshot.matches(snapshot)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct BrowserAppearanceSync {
    browser_id: EntityId,
    palette: design::Palette,
    font_ratio_bits: u32,
}

struct Desktop {
    window: workspace_windows::DesktopWindowView,
    window_hosts: HashMap<workspace_window_state::WindowId, workspace_windows::WorkspaceHost>,
    parked_window_views: HashMap<workspace_window_state::WindowId, workspace_windows::DesktopWindowView>,
    workspace_view_cache: HashMap<String, workspace_windows::DesktopWindowView>,
    workspace_view_lru: VecDeque<String>,
    pending_workspace_activation: HashMap<workspace_window_state::WindowId, String>,
    workspace_interface_tick_hosts: HashSet<workspace_window_state::WindowId>,
    workspace_interface_preload_queue: VecDeque<String>,
    workspace_interface_preload_active: Option<String>,
    workspace_interface_preload_failed: HashSet<String>,
    workspace_interface_preload_prepared: HashSet<String>,
    current_workspace_window: workspace_window_state::WindowId,
    workspace_window_assignments: workspace_window_state::WorkspaceWindowState,
    workspace_window_restore_pending: bool,
    workspace_window_transfer: bool,

    preferences: Option<NativePreferences>,
    preferences_saved_baseline: Option<NativePreferences>,
    // The last persisted theme observed for presentation, independent of local
    // unsaved preferences and their CAS revision.
    presented_theme: Option<interface_settings_sync::PresentedTheme>,
    theme_observation_generation: u64,
    named_workspaces: Option<monitter_lib::experimental_desktop::NativeWorkspaceSet>,
    workspaces_dirty: bool,
    workspace_store_revision: i64,
    pending_auto_size_panes: Option<bool>,
    native_drafts: BTreeMap<String, String>,
    native_drafts_loaded: bool,
    pending_startup_drafts: Option<(BTreeMap<String, String>, BTreeMap<String, NativeAttachmentDraft>)>,
    startup_draft_retry_pending: bool,
    dirty_draft_ids: HashSet<String>,
    native_attachment_drafts: BTreeMap<String, NativeAttachmentDraft>,
    dirty_attachment_draft_ids: HashSet<String>,
    native_browser_metadata: Option<NativeBrowserMetadata>,
    native_browser_dirty: bool,
    browser_restore_revision: Option<u64>,
    browser_subscription: Option<Subscription>,
    native_chat_panes: BTreeMap<String, NativeChatPanePreferences>,
    dirty_chat_pane_ids: HashSet<String>,
    preferences_generation: u64,
    preferences_blocked: bool,
    preferences_dirty: bool,
    preferences_busy: bool,
    preferences_error: Option<String>,
    preferences_save_timer: Option<Task<()>>,
    interface_settings_refresh: Option<Task<()>>,
    workspace_sync: Option<Task<()>>,
    workspace_sync_focus: Option<String>,
    workspace_conflict_discard: bool,
    interface_device_settings_task: Option<Task<()>>,
    close_pending: bool,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    restart_close_request: Option<restart_close::CloseRequest>,
    chat_panes: Rc<RefCell<HashMap<String, Entity<chat::ChatPane>>>>,
    chat_subscriptions: HashMap<String, Subscription>,
    prewarmed_task_history: HashMap<String, TaskMessagesPage>,
    history_warmup_pending: HashSet<String>,
    history_warmup_queue: VecDeque<String>,
    history_warmup_running: bool,
    pairing_host: Option<Entity<pairing_host::PairingHost>>,
    service: Option<DesktopService>,
    startup_service: DesktopService,
    snapshot: Rc<Value>,
    typed_snapshot: Option<Arc<monitter_lib::model::Snapshot>>,
    published_raw_snapshot: Option<(Arc<Value>, u64)>,
    revision: Option<String>,
    authoritative_revision: Option<String>,
    state_actor: state_actor::StateActorHandle,
    _state_actor_task: Option<Task<()>>,
    state_actor_in_flight: usize,
    publish_requested: bool,
    pending_publish_changes: Option<PublicationChanges>,
    publication_index: Option<Arc<PublicationIndex>>,
    shell_inputs: Arc<publication_scope::ShellInputs>,
    shell_metadata_revision: u64,
    publication_error: Option<String>,
    empty_sessions: monitter_gpui_desktop::session_picker::PickerGroups,
    empty_sessions_generation: u64,
    markdown_typography_sync: Option<MarkdownTypographySync>,
    browser_appearance_sync: Option<BrowserAppearanceSync>,
    collaboration_records: HashMap<String, Arc<Vec<Value>>>,
    collaboration_transcripts: HashMap<String, native_publication::PreparedChildTranscripts>,
    full_reset_requested: bool,
    startup_cache: Option<monitter_gpui_desktop::startup_cache::Presentation>,
    startup_cached_dock_ready: bool,
    startup_reveal_pending: bool,
    startup_pending: bool,
    startup_first_frame: bool,
    startup_live_frame_pending: bool,
    startup_actions_frame_pending: bool,
    startup_cache_timer: Option<Task<()>>,
    wallpaper_accent: Entity<wallpaper_accent::WallpaperAccent>,
    wallpaper_backdrop: Entity<wallpaper_backdrop::WallpaperBackdrop>,
    session_lock: Entity<session_lock::SessionLock>,
    lock_close_saving: bool,
    lock_close_confirmed: bool,
    hidden_task_ids: HashSet<String>,
    removed_dock_ids: Vec<String>,
    browser_requests_pending: bool,
    browser_requests_busy: bool,
    browser_requests_seen: HashSet<String>,
    refresh_requested: bool,
    reconnecting_backend: bool,
    reload_after_backend_restart: bool,
    _changes: Option<Task<()>>,
    bootstrap_changes: Option<async_channel::Receiver<()>>,
    tab_name_refresh: Option<Task<()>>,
    tab_name_refresh_cursor: usize,
    browser: Option<Entity<BrowserPane>>,
    closing: bool,
    draft_panes: Rc<RefCell<HashMap<String, Entity<draft_creation::DraftCreationPane>>>>,
    draft_subscriptions: HashMap<String, Subscription>,
    report_theme_publisher: report_theme::Publisher,
    appearance_reference_pending: bool,
    native_theme_preset: String,
    notification_model: notification_model::NotificationModel,
    workspace_notifications: HashMap<String, notification_center::WorkspaceNotificationFeed>,
    /// Sidebar splits (one per native window) whose width is currently, or
    /// was last, limited by a narrow window; restored once it is wide again.
    sidebar_constrained_windows: HashSet<EntityId>,
}

fn markdown_path_from_target(target: &str) -> Option<std::path::PathBuf> {
    let url = url::Url::parse(target).ok();
    let path = match url {
        Some(url) if url.scheme() == "file" => url.to_file_path().ok()?,
        Some(_) => return None,
        None => std::path::PathBuf::from(target.split(['?', '#']).next()?),
    };
    path.extension().and_then(|extension| extension.to_str())
        .is_some_and(|extension| matches!(extension.to_ascii_lowercase().as_str(), "md" | "markdown" | "mdown"))
        .then_some(path)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SidebarView {
    Agents,
    Projects,
    Activity,
}
const STARTUP_NATIVE_STATE_RETRY_ERROR: &str =
    "Could not load Monitter workspace state. Retry workspace state.";
impl Desktop {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_with_bootstrap(window, cx, false)
    }
    fn new_with_bootstrap(
        window: &mut Window,
        cx: &mut Context<Self>,
        bootstrap_active: bool,
    ) -> Self {
        #[cfg(any(feature = "visual-export", feature = "performance-profiling"))]
        let disconnected_preview = workspace_window_preview::enabled();
        #[cfg(not(any(feature = "visual-export", feature = "performance-profiling")))]
        let disconnected_preview = false;
        if !cfg!(test) && !disconnected_preview {
            let handle = window.window_handle();
            cx.spawn(async move |view, cx| {
                let started = std::time::Instant::now();
                loop {
                    cx.background_executor().timer(std::time::Duration::from_millis(16)).await;
                    let expired = started.elapsed() >= std::time::Duration::from_secs(2);
                    let outcome = handle.update(cx, |_, window, cx| {
                        let reveal = view.update(cx, |view, cx| {
                            if !view.startup_reveal_pending || view.closing { return None; }
                            let lock = view.session_lock.read(cx);
                            let lock_surface_ready = lock.is_locked()
                                && (lock.is_initialized() || !lock.is_busy());
                            let authorized = lock.is_initialized() && !lock.is_locked();
                            if authorized {
                                startup_workspace::mark("session-lock-authorized");
                                // Apply saved scale/fonts before creating actual panes.
                                view.apply_native_theme(window, cx);
                                window.set_rem_size(design::ui_scaled_px(16.));
                                view.prepare_cached_startup_workspace(window, cx);
                            }
                            let ready = lock_surface_ready || (authorized &&
                                (!view.startup_pending || view.startup_cached_dock_ready || view.window.error.is_some()));
                            if !ready && !expired { return Some(false); }
                            view.startup_reveal_pending = false;
                            cx.notify();
                            Some(true)
                        }).ok().flatten();
                        if reveal == Some(true) {
                            // Hidden macOS windows do not receive display-link
                            // callbacks. Produce the scene explicitly after the
                            // Desktop lease ends; activation presents that scene.
                            window.refresh();
                            startup_workspace::mark("initial-draw-start");
                            let frame_arena = window.draw(cx);
                            startup_workspace::mark("initial-draw-returned");
                            frame_arena.clear(cx);
                            startup_workspace::mark("initial-arena-cleared");
                            window.activate_window();
                            startup_workspace::mark("window-activated");
                            let owner = view.clone();
                            window.on_next_frame(move |_, cx| {
                                let _ = owner.update(cx, |desktop, cx| {
                                    if desktop.startup_cached_dock_ready && desktop.session_lock.read(cx).is_initialized()
                                        && !desktop.session_lock.read(cx).is_locked() {
                                        startup_workspace::mark("cached-input-ready");
                                    }
                                });
                            });
                            window_state::finish_hidden_restore(window, cx);
                        }
                        reveal
                    });
                    if !matches!(outcome, Ok(Some(false))) { break; }
                }
            }).detach();
        }
        // A small bounded local read is the only data dependency of the first
        // workspace frame. It never seeds NativeState or a journal cursor.
        #[cfg(not(test))]
        let cached = if disconnected_preview { None } else { monitter_gpui_desktop::startup_cache::load() };
        #[cfg(test)]
        let cached: Option<monitter_gpui_desktop::startup_cache::Presentation> = None;
        startup_workspace::mark("presentation-loaded");
        cx.observe_global::<streaming_display::Selection>(|_, cx| cx.notify()).detach();
        cx.observe_global::<chat::minimap_preference::Selection>(|_, cx| cx.notify()).detach();
        cx.observe_global::<chat::composer_autohide_preference::Selection>(|_, cx| cx.notify()).detach();
        let session_lock = cx.new(|cx| {
            #[cfg(any(feature = "visual-export", feature = "performance-profiling"))]
            if disconnected_preview { return session_lock::SessionLock::new_for_ui_fixture(window, cx); }
            session_lock::SessionLock::new(window,cx)
        });
        cx.observe(&session_lock, |_,_,cx|cx.notify()).detach();
        cx.subscribe_workspace(&session_lock,window,|view,_,event:&session_lock::LockEvent,window,cx| {
            match event {
                session_lock::LockEvent::Locked => {
                    view.lock_close_confirmed=false;
                    view.window.lock_previous_focus=if view.window.preferences_open {view.window.preferences_previous_focus.clone()}else{window.focused(cx)};
                    native_pane_highlight::clear(window);
                    if view.window.preferences_open {view.close_preferences(window,cx);}
                    cx.stop_active_drag(window);
                    window.close_dialog(cx);
                    view.window.dock.update(cx,|dock,cx|dock.set_shown(false,window,cx));
                    if let Some(browser)=&view.browser {browser.update(cx,|browser,cx|browser.hide(cx));}
                }
                session_lock::LockEvent::Unlocked => {
                    view.hydrate_startup_drafts(window, cx);
                    view.authorize_startup_service(cx);
                    view.window.dock.update(cx,|dock,cx|dock.set_shown(true,window,cx));
                    if let Some(focus)=view.window.lock_previous_focus.take() {window.focus(&focus,cx);}
                }
            }
            cx.notify();
        }).detach();
        let chat_panes = Rc::new(RefCell::new(
            HashMap::<String, Entity<chat::ChatPane>>::new(),
        ));
        let draft_panes = Rc::new(RefCell::new(HashMap::<String, Entity<draft_creation::DraftCreationPane>>::new()));
        let wallpaper_accent = cx.new(|_| wallpaper_accent::WallpaperAccent::new());
        cx.observe(&wallpaper_accent, |view, _, cx| { view.window.applied_style = None; view.invalidate_surface_blends(cx); }).detach();
        let wallpaper_backdrop = cx.new(|_| wallpaper_backdrop::WallpaperBackdrop::default());
        cx.observe(&wallpaper_backdrop, |_, _, cx| cx.notify()).detach();
        if wallpaper_theme::mode().uses_wallpaper() {
            wallpaper_accent.update(cx, |sampler, cx| sampler.refresh(window, cx));
        }
        cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(30)).await;
                if view.update_in(cx, |view, window, cx| view.refresh_wallpaper(window, cx)).is_err() { break; }
            }
        }).detach();
        // Omarchy replaces its current palette on theme switches. Stat/read it off
        // the UI thread, including at startup, and repaint only when it changes.
        #[cfg(target_os = "linux")]
        cx.spawn_in(window, async move |view, cx| {
            let mut previous_color = None;
            loop {
                let color = cx.background_executor().spawn(async { omarchy_theme::refresh() }).await;
                let changed = Some(color) != previous_color;
                let was_initialized = previous_color.is_some();
                previous_color = Some(color);
                if was_initialized && changed && omarchy_window_border::available() {
                    omarchy_window_border::notify_reload();
                }
                if view.update_in(cx, |view, window, cx| {
                    if changed {
                        view.apply_native_theme(window, cx);
                        view.invalidate_surface_blends(cx);
                        cx.notify();
                    }
                }).is_err() { break; }
                cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
            }
        }).detach();
        #[cfg(target_os = "linux")]
        if omarchy_window_border::available() && !cfg!(test) {
            omarchy_window_border::start_event_listener();
            let wake = omarchy_window_border::subscribe_sync();
            cx.spawn_in(window, async move |view, cx| {
                let mut last_error = None;
                let mut force_reload = false;
                loop {
                    let error = cx.background_executor().spawn(async move {
                        omarchy_window_border::sync_if_needed(force_reload).err()
                    }).await;
                    if view.update_in(cx, |view, _, cx| {
                        if error != last_error {
                            if let Some(error) = &error { view.window.error = Some(error.clone()); }
                            cx.notify();
                        }
                    }).is_err() { break; }
                    last_error = error;
                    force_reload = if omarchy_window_border::socket2_connected() {
                        if wake.recv().await.is_err() { break; }
                        omarchy_window_border::take_pending_reload()
                    } else {
                        let recv = std::pin::pin!(wake.recv());
                        let fallback = std::pin::pin!(cx.background_executor().timer(std::time::Duration::from_secs(30)));
                        match futures::future::select(recv, fallback).await {
                            futures::future::Either::Left((Ok(()), _)) => omarchy_window_border::take_pending_reload(),
                            futures::future::Either::Left((Err(_), _)) => break,
                            futures::future::Either::Right(((), _)) => true,
                        }
                    };
                }
            }).detach();
        }
        cx.observe_window_bounds(window, |view, window, cx| { window_state::save(window, cx); view.refresh_wallpaper(window, cx); }).detach();
        cx.observe_window_activation(window, |view, window, cx| {
            // Retained pane overlays must repaint on both focus transitions.
            view.refresh_dock_focus_chrome(window, cx);
            if window.is_window_active() {
                startup_workspace::mark("window-activation-observed");
                // Visibility can arrive first, so activation must also wake a pending action paint.
                if window.is_visible() && view.startup_actions_frame_pending {
                    cx.notify();
                }
            }
        }).detach();
        cx.observe_window_visibility(window, |view, visibility, window, cx| {
            #[cfg(target_os = "linux")]
            view.refresh_dock_focus_chrome(window, cx);
            if visibility.is_visible() {
                startup_workspace::mark("window-visibility-observed");
                // The hidden first draw can precede AppKit visibility. Schedule
                // the pending action paint once the window can show it.
                if window.is_window_active() && view.startup_actions_frame_pending {
                    cx.notify();
                }
            }
        }).detach();
        #[cfg(feature = "performance-profiling")]
        {
            cx.observe_window_activation(window, |_, window, _| {
                performance_scenario::observe_window_conditions(window);
            }).detach();
            cx.observe_window_visibility(window, |_, _, window, _| {
                performance_scenario::observe_window_conditions(window);
            }).detach();
        }
        // Headless UI fixtures must not connect to the user's live backend.
        #[cfg(not(test))]
        if !disconnected_preview && !bootstrap_active {
            Self::connect_backend(cx);
        }
        let cached_theme = if cached.as_ref().is_some_and(|cache| cache.preferences.data.appearance.warm_paper) { "reference" } else { "monitter" };
        let cached_route = cached.as_ref().and_then(|cache| cache.preferences.data.appearance.last_route.as_ref())
            .and_then(|route| Self::palette_routes().into_iter().find(|(id, _, _)| id == route).map(|(_, _, route)| route))
            .unwrap_or(Sidebar::Chats);
        let initial_shell_inputs = Arc::new(publication_scope::ShellInputs::prepare(
            cached.as_ref().map(|cache| &cache.snapshot).unwrap_or(&Value::Null),
            None,
        ));
        Self {
            window: Self::create_workspace_view(chat_panes.clone(), draft_panes.clone(), cached_route, window, cx),
            window_hosts: HashMap::new(),
            parked_window_views: HashMap::new(),
            workspace_view_cache: HashMap::new(),
            workspace_view_lru: VecDeque::new(),
            pending_workspace_activation: HashMap::new(),
            workspace_interface_tick_hosts: HashSet::new(),
            workspace_interface_preload_queue: VecDeque::new(),
            workspace_interface_preload_active: None,
            workspace_interface_preload_failed: HashSet::new(),
            workspace_interface_preload_prepared: HashSet::new(),
            current_workspace_window: window_state::primary_window_id(),
            workspace_window_assignments: Default::default(),
            workspace_window_restore_pending: true,
            workspace_window_transfer: false,
            preferences: cached.as_ref().map(|cache| cache.preferences.clone()),
            preferences_saved_baseline: None,
            presented_theme: None,
            theme_observation_generation: 0,
            named_workspaces: cached.as_ref().and_then(|cache| cache.workspaces.clone()),
            workspaces_dirty: false,
            workspace_store_revision: 0,
            pending_auto_size_panes: None,
            native_drafts: BTreeMap::new(),
            native_drafts_loaded: false,
            pending_startup_drafts: None,
            startup_draft_retry_pending: false,
            dirty_draft_ids: HashSet::new(),
            native_attachment_drafts: BTreeMap::new(),
            dirty_attachment_draft_ids: HashSet::new(),
            native_browser_metadata: None,
            native_browser_dirty: false,
            browser_restore_revision: None,
            browser_subscription: None,
            native_chat_panes: cached.as_ref().map(|cache| cache.preferences.data.chat_panes.clone()).unwrap_or_default(),
            dirty_chat_pane_ids: HashSet::new(),
            preferences_generation: 0,
            preferences_blocked: cached.is_some(),
            preferences_dirty: false,
            preferences_busy: false,
            interface_settings_refresh: None,
            workspace_sync: None,
            workspace_sync_focus: None,
            workspace_conflict_discard: false,
            interface_device_settings_task: None,
            preferences_error: None,
            preferences_save_timer: None,
            close_pending: false,
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            restart_close_request: None,
            chat_panes: chat_panes,
            chat_subscriptions: HashMap::new(),
            prewarmed_task_history: HashMap::new(),
            history_warmup_pending: HashSet::new(),
            history_warmup_queue: VecDeque::new(),
            history_warmup_running: false,
            pairing_host: None,
            service: None,
            startup_service: DesktopService::pending(),
            snapshot: Rc::new(cached.as_ref().map(|cache| cache.snapshot.clone()).unwrap_or_else(|| json!({}))),
            typed_snapshot: None,
            published_raw_snapshot: None,
            revision: None,
            authoritative_revision: None,
            state_actor: state_actor::StateActorHandle::new(initial_shell_inputs.clone()),
            _state_actor_task: None,
            state_actor_in_flight: 0,
            publish_requested: false,
            pending_publish_changes: None,
            publication_index: None,
            shell_inputs: initial_shell_inputs,
            shell_metadata_revision: 0,
            publication_error: None,
            empty_sessions: Default::default(),
            empty_sessions_generation: 0,
            markdown_typography_sync: None,
            browser_appearance_sync: None,
            collaboration_records: HashMap::new(),
            collaboration_transcripts: HashMap::new(),
            full_reset_requested: false,
            startup_cache: cached,
            startup_cached_dock_ready: false,
            startup_reveal_pending: cfg!(not(test)) && !disconnected_preview,
            startup_pending: cfg!(not(test)),
            startup_first_frame: cfg!(not(test)),
            startup_live_frame_pending: false,
            startup_actions_frame_pending: false,
            startup_cache_timer: None,
            wallpaper_accent: wallpaper_accent,
            wallpaper_backdrop: wallpaper_backdrop,
            session_lock: session_lock,
            lock_close_saving: false,
            lock_close_confirmed: false,
            hidden_task_ids: HashSet::new(),
            removed_dock_ids: Vec::new(),
            browser_requests_pending: true,
            browser_requests_busy: false,
            browser_requests_seen: HashSet::new(),
            refresh_requested: false,
            reconnecting_backend: false,
            reload_after_backend_restart: false,
            _changes: None,
            bootstrap_changes: None,
            tab_name_refresh: None,
            tab_name_refresh_cursor: 0,
            browser: None,
            closing: false,
            draft_panes: draft_panes,
            draft_subscriptions: HashMap::new(),
            report_theme_publisher: report_theme::Publisher::default(),
            appearance_reference_pending: std::env::var_os("MONITTER_GPUI_APPEARANCE_REFERENCE")
                .is_some(),
            native_theme_preset: cached_theme.into(),
            notification_model: Default::default(),
            workspace_notifications: HashMap::new(),
            sidebar_constrained_windows: HashSet::new(),
        }
    }
    fn connect_backend(cx: &mut Context<Self>) {
        let open = cx
            .background_executor()
            .spawn(async {
                backend_launcher::connect().map(|service| {
                    let subscription = service.subscribe_changes();
                    (service, subscription)
                })
            });
        cx.spawn(async move |view, cx| {
            let result = open.await;
            let _ = view.update(cx, |view, cx| {
                match result {
                    Ok((service, subscription)) => {
                        if let Err(error) = view.startup_service.bind_connection(&service) {
                            view.window.error = Some(error);
                            cx.notify();
                            return;
                        }
                        startup_workspace::mark("backend-connected");
                        let service = view.startup_service.clone();
                        view.service = Some(service.clone());
                        view.state_actor.set_service(Some(service.clone()));
                        match subscription {
                            Ok(receiver) => view.start_change_subscription(receiver, cx),
                            Err(error) => {
                                view.window.error = Some(error);
                                view.recover_backend_connection(cx);
                            }
                        }
                        if let Some(activity) = &view.window.admin_activity {
                            activity.update(cx, |activity, cx| activity.connect(service.clone(), cx));
                        }
                        view.start_tab_name_refresh(cx);
                        view.start_interface_settings_refresh(cx);
                        view.start_workspace_sync(cx);
                        view.start_interface_device_settings(cx);
                        view.load_preferences(cx);
                        view.refresh(cx);
                    }
                    Err(error) => view.window.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn start_change_subscription(&mut self, receiver: async_channel::Receiver<()>, cx: &mut Context<Self>) {
        self._changes = Some(cx.spawn(async move |view, cx| {
            while receiver.recv().await.is_ok() {
                if view.update(cx, |view, cx| view.backend_changed(cx)).is_err() {
                    return;
                }
            }
            let _ = view.update(cx, |view, cx| view.recover_backend_connection(cx));
        }));
    }
    fn start_bootstrap(
        &mut self,
        events: async_channel::Receiver<startup_bootstrap::Event>,
        cx: &mut Context<Self>,
    ) {
        let mut connected_seen = false;
        let mut connected_ok = false;
        let mut preferences_seen = false;
        let mut native_state_seen = false;
        // The worker sends at most these three receipts. Consume only what is
        // already queued; the same receiver then moves to the async listener.
        for _ in 0..3 {
            let Ok(event) = events.try_recv() else { break; };
            match &event {
                startup_bootstrap::Event::Connected(result) => {
                    connected_seen = true;
                    connected_ok = result.is_ok();
                }
                startup_bootstrap::Event::Preferences(_) => preferences_seen = true,
                startup_bootstrap::Event::NativeState(_) => native_state_seen = true,
            }
            self.accept_bootstrap_event(event, cx);
        }
        cx.spawn(async move |view, cx| {
            while let Ok(event) = events.recv().await {
                match &event {
                    startup_bootstrap::Event::Connected(result) => {
                        connected_seen = true;
                        connected_ok = result.is_ok();
                    }
                    startup_bootstrap::Event::Preferences(_) => preferences_seen = true,
                    startup_bootstrap::Event::NativeState(_) => native_state_seen = true,
                }
                if view.update(cx, |view, cx| view.accept_bootstrap_event(event, cx)).is_err() {
                    return;
                }
            }
            if !connected_seen || (connected_ok && (!preferences_seen || !native_state_seen)) {
                eprintln!("[native-startup] early bootstrap channel closed before all required receipts");
                let _ = view.update(cx, |view, cx| {
                    view.window.error.get_or_insert_with(|| "Could not complete Monitter startup. Reopen the app to try again.".into());
                    cx.notify();
                });
            }
        }).detach();
    }
    fn accept_bootstrap_event(&mut self, event: startup_bootstrap::Event, cx: &mut Context<Self>) {
        match event {
            startup_bootstrap::Event::Connected(result) => match result {
                Ok((connected, subscription)) => {
                    if let Err(error) = self.startup_service.bind_connection(&connected) {
                        self.window.error = Some(error);
                        cx.notify();
                        return;
                    }
                    startup_workspace::mark("backend-connected");
                    startup_workspace::mark("backend-attached");
                    // This pending facade, not `connected`, must reach cached panes.
                    let service = self.startup_service.clone();
                    if let Some(activity) = &self.window.admin_activity {
                        activity.update(cx, |activity, cx| activity.connect(service.clone(), cx));
                    }
                    self.service = Some(service.clone());
                    self.state_actor.set_service(Some(service));
                    self.start_tab_name_refresh(cx);
                    self.start_interface_settings_refresh(cx);
                    self.start_workspace_sync(cx);
                    self.start_interface_device_settings(cx);
                    self.preferences_generation = self.preferences_generation.wrapping_add(1);
                    self.preferences_save_timer = None;
                    self.window.preferences_restore_generation = self.window.preferences_restore_generation.wrapping_add(1);
                    self.window.preferences_restoring = false;
                    self.window.preferences_restore_suppressed = false;
                    self.preferences_busy = true;
                    eprintln!("[native-preferences] operation=load generation={} result=started", self.preferences_generation);
                    match subscription {
                        Ok(receiver) => self.bootstrap_changes = Some(receiver),
                        Err(error) => {
                            self.window.error = Some(error);
                            self.recover_backend_connection(cx);
                        }
                    }
                    cx.notify();
                }
                Err(error) => {
                    self.window.error = Some(error);
                    cx.notify();
                }
            },
            startup_bootstrap::Event::Preferences(result) => {
                if self.service.is_some() {
                    startup_workspace::mark("preferences-attached");
                    self.apply_loaded_preferences(result, self.preferences_generation, cx);
                }
            }
            startup_bootstrap::Event::NativeState(result) => {
                if self.service.is_none() { return; }
                startup_workspace::mark("native-state-attached");
                match result {
                    Ok((state, ApplyResult::FullReset(changes))) => {
                        self.publish_mcp_presence(&state.mcp_presence, cx);
                        self.authoritative_revision = state.revision().map(str::to_owned);
                        let mut pub_changes = PublicationChanges::from_changes(true, changes);
                        if let Some(pending) = self.pending_publish_changes.take() {
                            pub_changes.merge(pending);
                        }
                        self.publish_requested = false;
                        if self.ensure_state_actor(cx) {
                            let context = self.collect_publish_context(cx);
                            if self.state_actor.send(state_actor::ActorCommand::ImportBootstrap {
                                state,
                                changes: pub_changes,
                                context,
                            }) {
                                self.state_actor_in_flight += 1;
                            }
                        }
                    }
                    Ok((_state, _)) => self.request_full_reset(cx),
                    Err(error) => {
                        if chat::connection_recovery::backend_restarted(&error) {
                            self.recover_backend_connection(cx);
                        } else if chat::connection_recovery::transient(&error) {
                            // One fresh full reset uses the existing bounded read
                            // retries. The subscription alone may never wake on a
                            // quiet backend after this initial read fails.
                            self.request_full_reset(cx);
                        } else {
                            self.window.error = Some(error);
                        }
                        cx.notify();
                    }
                }
                // The subscription was established before the worker's read.
                // Start consuming its bounded backlog only after importing the
                // base, so later changes refresh from the right revision.
                if let Some(receiver) = self.bootstrap_changes.take() {
                    self.start_change_subscription(receiver, cx);
                }
            }
        }
    }
    fn backend_changed(&mut self, cx: &mut Context<Self>) {
        self.browser_requests_pending = true;
        interface_settings_sync::notify_backend_changed();
        self.refresh(cx);
        // The feed covers message tokens too. Probe the browser request queue
        // independently; only an actual request/error invalidates its shell.
        let Some(handle) = self.active_workspace_window(cx) else { return; };
        let owner = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = owner.update(cx, |desktop, cx| {
                    desktop.with_workspace_window(window, cx, |desktop, window, cx| {
                        desktop.process_browser_requests(window, cx);
                    });
                });
            });
        });
    }
    fn retry_startup_connection(&mut self, cx: &mut Context<Self>) {
        if self.service.is_some() || self.window.error.is_none() { return; }
        self.window.error = None;
        Self::connect_backend(cx);
        cx.notify();
    }
    fn schedule_startup_cache(&mut self, cx: &mut Context<Self>) {
        #[cfg(any(feature = "visual-export", feature = "performance-profiling"))]
        if workspace_window_preview::enabled() { return; }
        if self.startup_pending || self.startup_cache_timer.is_some() || self.closing { return; }
        self.startup_cache_timer = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
            let cache = view.update(cx, |view, cx| {
                view.startup_cache_timer = None;
                if view.preferences_busy || view.window.preferences_restore || view.window.preferences_restoring || view.closing { return None; }
                let mut preferences = monitter_gpui_desktop::startup_cache::Presentation::shell_preferences(view.preferences.as_ref()?);
                preferences.data.chat_panes = view.native_chat_panes.iter().take(64).map(|(id, pane)| (id.clone(), pane.clone())).collect();
                preferences.data.appearance.sidebar_width = Some(view.current_sidebar_width(cx));
                let mut layout = view.window.dock.read(cx).serialize(cx).ok()?;
                workspace_visibility::remember_focus(&mut layout, view.window.dock_current.as_deref());
                let ids = Self::startup_cache_pane_ids(&layout, view.named_workspaces.as_ref());
                let transcripts = view.startup_transcript_lines(&ids);
                Some(monitter_gpui_desktop::startup_cache::Presentation::capture(&view.snapshot, &preferences, view.named_workspaces.clone(), layout, &ids, &transcripts))
            }).ok().flatten();
            if let Some(cache) = cache {
                // Clearing startup_cache_timer above drops this task's own
                // handle. The file write must survive that cancellation.
                cx.background_executor().spawn(async move {
                    if let Err(error) = monitter_gpui_desktop::startup_cache::save(&cache) {
                        eprintln!("[native-startup] cache_write={error}");
                    }
                }).detach();
            }
        }));
    }
    fn startup_transcript_lines(&self, ids: &[String]) -> HashMap<String, Vec<Value>> {
        ids.iter().take(64).filter_map(|id| {
            let task_id = id.strip_prefix("chat:")?;
            let page = self.prewarmed_task_history.get(task_id)?;
            let messages = monitter_gpui_desktop::startup_cache::Presentation::preview_page(&page.messages);
            Some((task_id.to_owned(), messages))
        }).collect()
    }
    fn startup_cache_pane_ids(layout: &Value, workspaces: Option<&NativeWorkspaceSet>) -> Vec<String> {
        let mut ids = docking::DockWorkspace::saved_ids(layout).unwrap_or_default();
        let mut seen = ids.iter().cloned().collect::<HashSet<_>>();
        for workspace in workspaces.into_iter().flat_map(|workspaces| workspaces.items.iter()) {
            if let Some(layout) = workspace.layout.as_ref() {
                if let Ok(workspace_ids) = docking::DockWorkspace::saved_ids(layout) {
                    for id in workspace_ids {
                        if seen.insert(id.clone()) { ids.push(id); }
                    }
                }
            }
        }
        ids
    }
    /// Materialize the same panes used after backend publication. Cached rows
    /// are only a bounded presentation seed; NativeState stays authoritative.
    fn prepare_cached_startup_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.startup_pending || self.startup_cached_dock_ready || !self.session_lock.read(cx).is_initialized() || self.session_lock.read(cx).is_locked()
            || self.window.sidebar != Sidebar::Chats {
            return;
        }
        let Some(cache) = self.startup_cache.as_ref() else { return; };
        // Retained panes share a facade that binds after the asynchronous
        // handshake. Their local draft inputs and cached transcript need no
        // backend; every privileged operation fails before dispatch until the
        // authoritative workspace restore enables the facade.
        startup_workspace::mark("cached-workspace-prepare");
        let layout = cache.layout.clone();
        let Ok(ids) = docking::DockWorkspace::saved_ids(&layout) else { return; };
        let visible = Self::saved_visible_pane_ids(&layout);
        // Native sessions need their authoritative session listing. Hidden tabs
        // keep cheap lazy headers; they do not delay a chat viewport's first paint.
        if visible.iter().any(|id| !id.starts_with("chat:") && !id.starts_with("empty:")) {
            return;
        }
        if ids.iter().filter_map(|id| id.strip_prefix("chat:")).any(|task| {
            !self.snapshot["tasks"].as_array().into_iter().flatten().any(|row| row["id"] == task)
        }) { return; }
        let titles = ids.iter().map(|id| (id.clone(), cache.panes.get(id)
            .map(|pane| pane.title.clone()).unwrap_or_else(|| "Pane".into()))).collect::<HashMap<_, _>>();
        let result = (|| -> Result<(), String> {
            for id in ids {
                if self.window.dock.read(cx).contains(&id) || id.starts_with("empty:") { continue; }
                if visible.contains(&id) {
                    let spec = self.saved_pane_spec(id, &[], window, cx)?;
                    self.window.dock.update(cx, |dock, cx| dock.register(spec, cx))?;
                } else {
                    let owner = self.workspace_weak_desktop(cx);
                    let pane_id = id.clone();
                    let factory: docking::LazyPaneFactory = Rc::new(move |cx| owner.update(cx, |desktop, window, cx| {
                        desktop.saved_pane_spec(pane_id.clone(), &[], window, cx)
                    }).map_err(|error| error.to_string())?);
                    let title = titles.get(&id).cloned().unwrap_or_else(|| "Pane".into());
                    self.window.dock.update(cx, |dock, cx| dock.register_lazy(id, title.into(), factory, cx))?;
                }
            }
            self.window.dock.update(cx, |dock, cx| {
                dock.set_auto_size_panes(false, window, cx);
                dock.restore_retaining(layout.clone(), window, cx)
            })?;
            self.window.dock_layout_generation =
                self.window.dock_layout_generation.wrapping_add(1);
            self.restore_named_workspace_focus(&layout, window, cx);
            self.window.dock_current = self.window.dock.read(cx).focused_pane_id(window, cx);
            // Hidden windows have no display link to deliver the dock's later
            // visibility callbacks. Make only known visible chat entities ready
            // now, so their first actual draw includes the full live renderer.
            for id in &visible {
                if let Some(pane) = id.strip_prefix("chat:").and_then(|task| self.chat_panes.borrow().get(task).cloned()) {
                    pane.update(cx, |pane, cx| pane.set_dock_visible(true, cx));
                }
            }
            Ok(())
        })();
        match result {
            Ok(()) => {
                self.startup_cached_dock_ready = true;
                startup_workspace::mark("cached-workspace-ready");
            },
            Err(error) => {
                eprintln!("[native-startup] cache_ignored={error}");
                self.startup_cache = None;
            }
        }
    }
    fn authorize_startup_service(&mut self, cx: &mut Context<Self>) {
        if self.startup_pending || !self.native_drafts_loaded || self.pending_startup_drafts.is_some() || self.startup_service.workspace_commands_ready()
            || !self.session_lock.read(cx).is_initialized() || self.session_lock.read(cx).is_locked() { return; }
        self.startup_service.enable_workspace_commands();
        startup_workspace::mark("workspace-actions-ready");
        self.startup_actions_frame_pending = true;
        for pane in self.chat_panes.borrow().values() {
            pane.update(cx, |pane, cx| pane.startup_service_ready(cx));
        }
        if let Some(pane) = &self.window.sites {
            pane.update(cx, |pane, cx| pane.startup_service_ready(cx));
        }
        // A restored workspace can create both usage views before commands are allowed.
        if let Some(widget) = &self.window.sidebar_usage {
            widget.update(cx, |widget, cx| widget.startup_service_ready(cx));
        }
        if let Some(pane) = &self.window.usage {
            pane.update(cx, |pane, cx| pane.startup_service_ready(cx));
        }
        // Deferred summary requests were never consumed by the cached phase.
        self.sync_notification_bell(cx);
    }
    fn finish_startup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settle_sidebar_presentation(window, cx);
        if !self.startup_pending { return; }
        self.startup_pending = false;
        self.authorize_startup_service(cx);
        startup_workspace::mark("authoritative-workspace-ready");
        // Lazy dock panes may materialize after this frame. Keep their bounded
        // presentation seed until fresh pages can replace it for every chat.
        // The cached first frame already uses this retained dock and its real
        // pane entities. Authoritative restore reconciles them in place.
        self.startup_live_frame_pending = true;
        self.schedule_startup_cache(cx);
        // Give the active scene its first frame before ancillary workspace
        // work. An occluded window may not receive that frame promptly, so a
        // bounded timer starts the same work exactly once in that case.
        let ancillary_started = Rc::new(std::cell::Cell::new(false));
        let frame_started = ancillary_started.clone();
        let owner = cx.weak_entity();
        window.on_next_frame(move |_, cx| {
            if frame_started.replace(true) { return; }
            let _ = owner.update_in(cx, |desktop, window, cx| {
                desktop.prewarm_workspace_history(cx);
                desktop.start_saved_workspace_interfaces(window, cx);
            });
        });
        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
            if ancillary_started.replace(true) { return; }
            let _ = view.update_in(cx, |desktop, window, cx| {
                desktop.prewarm_workspace_history(cx);
                desktop.start_saved_workspace_interfaces(window, cx);
            });
        }).detach();
    }
    fn deactivate_mail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(mail) = &self.window.mail {
            mail.update(cx, |mail, cx| mail.deactivate(window, cx));
        }
    }
    fn switch_surface(&mut self, surface: Sidebar, window: &mut Window, cx: &mut Context<Self>) {
        if session_lock::locked(cx) {return;}
        if surface == Sidebar::Settings { self.show_preferences(window, cx); return; }
        if surface == Sidebar::Projects { self.palette_projects(window, cx); return; }
        if self.window.activity_grid.is_some() {
            self.close_activity_overview(window, cx);
        }
        if surface == Sidebar::Subagents {
            let focused = self.window.dock.read(cx).focused_pane_id(window, cx);
            let pane = focused
                .as_deref()
                .and_then(|id| id.strip_prefix("chat:"))
                .and_then(|id| self.chat_panes.borrow().get(id).cloned());
            if let Some(pane) = pane {
                pane.update(cx, |pane, cx| pane.toggle_companion(cx));
            } else {
                self.window.error = Some("Focus a chat pane to toggle its secondary sidebar.".into());
                cx.notify();
            }
            return;
        }
        self.window.route_touched = true;
        self.window.draft_creation_open = false;
        if surface == Sidebar::Archived && self.window.sidebar != Sidebar::Archived {
            self.ensure_archives(window, cx);
            if let Some(pane) = &self.window.archives {
                pane.update(cx, |pane, cx| pane.activate(window, cx));
            }
        }
        if self.window.sidebar == Sidebar::Mail && surface != Sidebar::Mail {
            self.deactivate_mail(window, cx);
        }
        if surface == Sidebar::Browser {
            self.ensure_browser(window, cx);
            self.window.sidebar = surface;
            if self.preferences.is_some()
                && !self.window.preferences_restore
                && !self.window.preferences_restoring
            {
                if let Err(error) = self.open_selected_browser(window, cx) {
                    self.window.error = Some(error);
                }
            }
            cx.notify();
            return;
        }
        self.window.dock_current = None;
        self.window.dock.update(cx, |dock, cx| {
            dock.set_shown(surface != Sidebar::Settings, window, cx)
        });
        self.window.sidebar = surface;
        self.window.filter = None;
        cx.notify();
    }
    // A retained browser owns native views; preferences contain only bounded
    // tab metadata. Re-creation restores unloaded tabs and never loads a page.
    fn ensure_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.browser.is_none() {
            let browser = cx.new(|cx| {
                let mut browser = BrowserPane::new(window, cx);
                browser.set_docked_mode(true, cx);
                browser
            });
            self.browser_restore_revision = Some(browser.read(cx).metadata_revision());
            self.browser_subscription =
                Some(
                    // The manager is shared by every native host. Resolve UI
                    // commands from their source pane instead of its birth window.
                    cx.subscribe(&browser, |view, _, event, cx| match event {
                        browser::BrowserPaneEvent::MetadataChanged(metadata) => {
                            for tab in &metadata.tabs {
                                let id = browser_workspace::browser_pane_id(tab.id);
                                let title = if tab.title.is_empty() {
                                    "Browser"
                                } else {
                                    &tab.title
                                };
                                for retained in std::iter::once(&view.window)
                                    .chain(view.parked_window_views.values())
                                    .chain(view.workspace_view_cache.values())
                                {
                                    retained.dock.update(cx, |dock, cx| {
                                        dock.set_title(&id, title.to_owned().into(), cx)
                                    });
                                }
                            }
                            if view.native_browser_metadata.as_ref() != Some(metadata) {
                                view.native_browser_metadata = Some(metadata.clone());
                                view.native_browser_dirty = true;
                                view.queue_preferences_save(cx);
                            }
                        }
                        browser::BrowserPaneEvent::OpenInNewPane { source_id, url } => {
                            if view.closing || !view.browser.as_ref().is_some_and(|manager| manager.read(cx).tab_entity(*source_id).is_some()) {
                                return;
                            }
                            let origin = browser_workspace::browser_pane_id(*source_id);
                            let url = url.clone();
                            let weak = cx.weak_entity();
                            cx.defer(move |cx| {
                                let _ = weak.update(cx, |view, cx| {
                                    if view.closing { return; }
                                    let _ = view.with_workspace_for_pane(&origin, cx, |view, window, cx| {
                                        if let Err(error) = view.open_browser_target(&url, None, Some(&origin), window, cx) {
                                            view.window.error = Some(error);
                                            cx.notify();
                                        }
                                    });
                                });
                            });
                        }
                        browser::BrowserPaneEvent::WorkspaceAction { source_id, action } => {
                            if view.closing {
                                return;
                            }
                            let source_id = *source_id;
                            let action = *action;
                            let weak = cx.weak_entity();
                            cx.defer(move |cx| {
                                let _ = weak.update(cx, |view, cx| {
                                    if view.closing { return; }
                                    let origin = browser_workspace::browser_pane_id(source_id);
                                    let _ = view.with_workspace_for_pane(&origin, cx, |view, window, cx| {
                                        if let Err(error) = view.browser_workspace_action(source_id, action, window, cx) {
                                            view.window.error = Some(error);
                                            cx.notify();
                                        }
                                    });
                                });
                            });
                        }
                    }),
                );
            self.browser = Some(browser);
        }
        self.restore_browser_metadata(window, cx);
    }
    fn restore_browser_metadata(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preferences.is_none() {
            return;
        }
        let Some(expected_revision) = self.browser_restore_revision.take() else {
            return;
        };
        // This projection already preserves dirty local metadata during reload.
        // A newly created pane must also hydrate it before its save settles;
        // the entity revision guard rejects overwriting a pane the user edited.
        let (Some(browser), Some(metadata)) = (&self.browser, &self.native_browser_metadata) else {
            return;
        };
        let restored = browser.update(cx, |browser, cx| {
            browser.restore_metadata(metadata.clone(), expected_revision, window, cx)
        });
        if let Err(error) = restored {
            self.preferences_error = Some(error);
            cx.notify();
        }
    }
    fn browser_spec(&self, id: u64, cx: &mut Context<Self>) -> Result<docking::PaneSpec, String> {
        let manager = self.browser.clone().ok_or("Browser is unavailable.")?;
        let tab = manager
            .read(cx)
            .tab_entity(id)
            .ok_or("Browser tab is unavailable.")?;
        let key = browser_workspace::browser_pane_id(id);
        let title = manager
            .read(cx)
            .metadata_snapshot(cx)
            .tabs
            .into_iter()
            .find(|tab| tab.id == id)
            .map(|tab| tab.title)
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| "Browser".into());
        let weak = cx.weak_entity();
        let native = tab.clone();
        let active_key = key.clone();
        let source_workspace = self.window.active_workspace_id.clone();
        let lifecycle: docking::LifecycleHook = Rc::new(move |event, window, cx| {
            match event {
                docking::PaneLifecycle::Visible(true) => native.update(cx, |tab, cx| tab.show(cx)),
                docking::PaneLifecycle::Visible(false) => native.update(cx, |tab, cx| tab.hide(cx)),
                docking::PaneLifecycle::Active(true) => {
                    let weak = weak.clone();
                    let key = active_key.clone();
                    cx.defer(move |cx| {
                        let _ = weak.update(cx, |view, cx| {
                            if view.closing {
                                return;
                            }
                            let _ = view.with_workspace_for_pane(&key, cx, |view, _, cx| {
                                let Some(manager) = &view.browser else { return; };
                                if manager.read(cx).tab_entity(id).is_none() { return; }
                                manager.update(cx, |manager, cx| manager.select_docked(id, cx));
                                view.window.sidebar = Sidebar::Browser;
                                view.window.dock_current = Some(key.clone());
                                cx.notify();
                            });
                        });
                    });
                }
                docking::PaneLifecycle::Removed => {
                    // Hide happened above. Finish release outside the dock's
                    // mutation, while the window and prior frame are still alive.
                    let weak = weak.clone();
                    let key = active_key.clone();
                    let source_workspace = source_workspace.clone();
                    let handle = window.window_handle();
                    cx.defer(move |cx| {
                        let _ = handle.update(cx, |_, window, cx| {
                            let _ = weak.update(cx, |view, cx| {
                                if view.closing { return; }
                                // Multiple saved workspaces in one native host
                                // may reference the same retained page. Only its
                                // final actual-layout removal releases it.
                                let retained = view.pane_workspace_owner(&key, cx).is_some();
                                if let Some(manager) = &view.browser {
                                    if retained {
                                        let visible = std::iter::once(&view.window)
                                            .chain(view.parked_window_views.values())
                                            .chain(view.workspace_view_cache.values())
                                            .any(|retained| retained.dock.read(cx).is_pane_visible(&key));
                                        if visible {
                                            if let Some(tab) = manager.read(cx).tab_entity(id) {
                                                tab.update(cx, |tab, cx| tab.show(cx));
                                            }
                                        }
                                    } else {
                                        manager.update(cx, |manager, cx| manager.remove_docked(id, cx));
                                    }
                                }
                                view.with_workspace_window(window, cx, |view, window, cx| {
                                    let _ = view.with_retained_workspace(source_workspace.as_deref(), window, cx, |view, _, cx| {
                                        let has_browser = view.window.dock.read(cx).serialize(cx).ok()
                                            .and_then(|layout| docking::DockWorkspace::saved_ids(&layout).ok())
                                            .is_some_and(|ids| ids.iter().any(|id| browser_workspace::parse_browser_pane_id(id).is_some()));
                                        if !has_browser && view.window.sidebar == Sidebar::Browser {
                                            view.window.sidebar = Sidebar::Chats;
                                            view.window.dock_current = None;
                                        }
                                        cx.notify();
                                    });
                                });
                            });
                        });
                    });
                }
                _ => {}
            }
        });
        Ok(docking::PaneSpec {
            id: key,
            title: title.into(),
            content: tab.clone().into(),
            focus: tab.focus_handle(cx),
            lifecycle: Some(lifecycle),
            closable: true,
        })
    }
    fn open_browser_tab(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        // Hydrate saved browser entities before any dock spec captures them.
        // Otherwise a late startup restore can replace a still-hosted blank tab.
        if self.preferences.is_none() || self.window.preferences_restore || self.window.preferences_restoring {
            return Err("Browser workspace preferences are still loading.".into());
        }
        let key = browser_workspace::browser_pane_id(id);
        // A native page may have several cached layouts in one host, but must
        // never be mounted in two native windows at the same time.
        if self.focus_pane_owner(&key, cx) { return Ok(()); }
        let manager = self.browser.clone().ok_or("Browser is unavailable.")?;
        let tab = manager.read(cx).tab_entity(id).ok_or("Browser tab is unavailable.")?;
        if !tab.read(cx).is_hosted_in(window) {
            manager.update(cx, |manager, cx| manager.transfer_tabs_to_window(&[id], window, cx))?;
        }
        if !self.window.dock
            .update(cx, |dock, cx| dock.focus(&key, window, cx))
        {
            let layout = self.window.dock.read(cx).serialize(cx)?;
            if docking::DockWorkspace::saved_ids(&layout)?.len() >= 64 {
                return Err("Native workspace supports at most 64 panes.".into());
            }
            let group = self.window.dock.read(cx).focused_group_node(window, cx);
            let spec = self.browser_spec(id, cx)?;
            self.window.dock.update(cx, |dock, cx| {
                dock.add(
                    spec,
                    gpui_kit::component::dock::DockPlacement::Center,
                    None,
                    window,
                    cx,
                )
            })?;
            self.window.dock.update(cx, |dock, cx| {
                if let Some(group) = group {
                    dock.move_pane(
                        &key,
                        gpui_kit::component::dock::InsertTarget::Tabs {
                            node: group,
                            ix: None,
                            activate: true,
                        },
                        window,
                        cx,
                    );
                }
                dock.focus(&key, window, cx);
            });
        }
        self.window.sidebar = Sidebar::Browser;
        self.window.dock_current = Some(key);
        self.window.dock
            .update(cx, |dock, cx| dock.set_shown(true, window, cx));
        Ok(())
    }
    fn open_selected_browser(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let manager = self.browser.clone().ok_or("Browser is unavailable.")?;
        let id = if let Some(id) = manager.read(cx).selected_tab_id() {
            id
        } else {
            self.create_browser_tab(window, cx)?
        };
        self.open_browser_tab(id, window, cx)
    }
    fn create_browser_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<u64, String> {
        if self.preferences.is_none() || self.window.preferences_restore || self.window.preferences_restoring {
            return Err("Browser workspace preferences are still loading.".into());
        }
        let layout = self.window.dock.read(cx).serialize(cx)?;
        if docking::DockWorkspace::saved_ids(&layout)?.len() >= 64 {
            return Err("Native workspace supports at most 64 panes.".into());
        }
        self.browser
            .as_ref()
            .ok_or("Browser is unavailable.")?
            .update(cx, |manager, cx| manager.add_docked(window, cx))
    }
    fn process_browser_requests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.startup_pending { return; }
        if !self.browser_requests_pending || self.browser_requests_busy || self.closing
            || self.preferences.is_none() || self.window.preferences_restore || self.window.preferences_restoring
            || self.session_lock.read(cx).is_locked() {
            return;
        }
        let Some(service) = self.service.clone() else { return; };
        self.browser_requests_pending = false;
        self.browser_requests_busy = true;
        let reader = service.clone();
        let worker = cx.background_executor().spawn(async move { reader.read_browser_open_requests() });
        self.spawn_workspace(window, cx, async move |view, cx| {
            let requests = worker.await;
            let mut acknowledged = Vec::new();
            let _ = view.update_in(cx, |view, window, cx| {
                view.browser_requests_busy = false;
                if view.closing || view.session_lock.read(cx).is_locked()
                    || view.preferences.is_none() || view.window.preferences_restore || view.window.preferences_restoring {
                    view.browser_requests_pending = true;
                    return;
                }
                let mut changed = false;
                match requests {
                    Ok(requests) => {
                        changed = !requests.is_empty();
                        view.browser_requests_seen.retain(|id| requests.iter().any(|request| &request.id == id));
                        for request in requests {
                            if !view.browser_requests_seen.contains(&request.id) {
                                let origin = format!("chat:{}", request.task_id);
                                let result = if let Some(host) = request.ssh_host_id {
                                    view.open_ssh_link(&request.task_id, &host, &request.url, request.title, window, cx)
                                } else {
                                    view.open_browser_target(&request.url, request.title.as_deref(), Some(&origin), window, cx)
                                };
                                if let Err(error) = result {
                                    view.window.error = Some(format!("Could not open agent browser link: {error}"));
                                }
                                // Retain receipt locally until the broker stops returning it.
                                // Lost acknowledgements must not create duplicate visible tabs.
                                view.browser_requests_seen.insert(request.id.clone());
                            }
                            acknowledged.push(request.id);
                        }
                    }
                    Err(error) => {
                        // Older installed backends do not implement this private method.
                        if !error.contains("Unknown") && !error.contains("not supported") && !error.contains("not available") {
                            view.window.error = Some(error);
                            changed = true;
                        }
                    }
                }
                if changed { cx.notify(); }
            });
            if !acknowledged.is_empty() {
                let ack = cx.background_executor().spawn(async move {
                    for id in acknowledged { service.ack_browser_open_request(&id)?; }
                    Ok::<(), String>(())
                });
                if let Err(error) = ack.await {
                    let _ = view.update_in(cx, |view, _, cx| {
                        view.window.error = Some(error);
                        cx.notify();
                    });
                }
            }
        }).detach();
    }

    fn open_chat_browser_link(&mut self, task_id: &str, url: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let task = rows(&self.snapshot, "tasks").into_iter().find(|task| task["id"] == task_id);
        let host_id = task.as_ref().and_then(|task| task["hostId"].as_str());
        let host = host_id.and_then(|id| rows(&self.snapshot, "hosts").into_iter().find(|h| h["id"] == id));
        let local = host.as_ref().is_some_and(|h| h["kind"] == "local");
        let cwd = task.as_ref().and_then(|task| task["cwd"].as_str()).unwrap_or("");
        let target = chat_links::resolve(url, cwd, local)?;
        if let chat_links::Target::SshFile { path, fragment } = target {
            let id = host_id.filter(|_| host.as_ref().is_some_and(|h| h["kind"] == "ssh"))
                .ok_or("The task's execution host is unavailable.")?;
            return self.fetch_ssh_link(task_id, id, path, fragment, None, window, cx);
        }
        self.open_chat_target(target, format!("chat:{task_id}"), None, window, cx)
    }

    fn open_ssh_link(&mut self, task_id: &str, host_id: &str, url: &str, title: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let chat_links::Target::SshFile { path, fragment } = chat_links::resolve(url, "", false)? else {
            return Err("Invalid remote browser request.".into());
        };
        self.fetch_ssh_link(task_id, host_id, path, fragment, title, window, cx)
    }

    fn fetch_ssh_link(&mut self, task_id: &str, host_id: &str, path: String, fragment: Option<String>, title: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let service = self.service.clone().ok_or("Native backend is not ready.")?;
        let (task, host) = (task_id.to_owned(), host_id.to_owned());
        let origin = format!("chat:{task_id}");
        let worker = cx.background_executor().spawn(async move {
            let copy = service.prepare_ssh_preview(&task, &host, &path)?;
            let title = title.or_else(|| copy.file_name()?.to_str().map(|name| format!("{name} · SSH")));
            chat_links::preview_target(copy, fragment.as_deref()).map(|target| (target, title))
        });
        self.spawn_workspace(window, cx, async move |view, cx| {
            let result = worker.await;
            let _ = view.update_in(cx, |view, window, cx| {
                if view.closing || view.session_lock.read(cx).is_locked() { return; }
                let result = result.and_then(|(target, title)| view.open_chat_target(target, origin, title, window, cx));
                if let Err(error) = result {
                    view.window.error = Some(format!("Could not open remote file: {error}"));
                    cx.notify();
                }
            });
        }).detach();
        Ok(())
    }

    fn open_chat_target(&mut self, target: chat_links::Target, origin: String, title: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        match target {
            chat_links::Target::SshFile { .. } => Err("The remote file has not been fetched.".into()),
            chat_links::Target::Browser(url) => self.open_browser_target(&url, title.as_deref(), Some(&origin), window, cx),
            chat_links::Target::Markdown(path) => self.open_markdown_path(&path, Some(&origin), window, cx),
            chat_links::Target::Image(path) => {
                let title = path.file_name().unwrap_or_default().to_string_lossy().chars().take(200).collect::<String>();
                let worker = cx.background_executor().spawn(async move { image_document::prepare(&path) });
                self.spawn_workspace(window, cx, async move |view, cx| {
                    let result = worker.await;
                    let _ = view.update_in(cx, |view, window, cx| {
                        if view.closing || view.session_lock.read(cx).is_locked() { return; }
                        let result = result.and_then(|document| {
                            view.open_browser_target(&document.to_string_lossy(), Some(&title), Some(&origin), window, cx)
                        });
                        if let Err(error) = result { view.window.error = Some(format!("Could not open image: {error}")); }
                        cx.notify();
                    });
                }).detach();
                Ok(())
            }
            chat_links::Target::Document(path) => {
                let worker = cx.background_executor().spawn(async move {
                    let metadata = std::fs::metadata(&path)
                        .map_err(|_| "Document is unavailable. Ask the agent for an updated file link.".to_owned())?;
                    if !metadata.is_file() { return Err("This document link does not point to a file.".to_owned()); }
                    url::Url::from_file_path(path).map(|url| url.to_string())
                        .map_err(|_| "Invalid document file link.".to_owned())
                });
                self.spawn_workspace(window, cx, async move |view, cx| {
                    let result = worker.await;
                    let _ = view.update_in(cx, |view, _, cx| {
                        if view.closing || view.session_lock.read(cx).is_locked() { return; }
                        match result {
                            Ok(url) => cx.open_url(&url),
                            Err(error) => { view.window.error = Some(error); cx.notify(); }
                        }
                    });
                }).detach();
                Ok(())
            }
            chat_links::Target::Editor(path) => self.open_neovim_file(&path, Some(origin), window, cx),
            chat_links::Target::External(url) => { cx.open_url(&url); Ok(()) }
        }
    }

    fn open_markdown_path(&mut self, path: &std::path::Path, origin: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let id = markdown_pane::pane_id(path)?;
        if self.window.dock.read(cx).contains(&id) {
            self.window.dock.update(cx, |dock, cx| { dock.focus(&id, window, cx); });
            return Ok(());
        }
        let group = origin.and_then(|id| self.window.dock.read(cx).group_for_pane(id, cx))
            .or_else(|| self.window.dock.read(cx).focused_group_node(window, cx));
        let pane = cx.new(|cx| markdown_pane::MarkdownPane::new(path.to_path_buf(), window, cx));
        let spec = docking::PaneSpec { id: id.clone(), title: pane.read(cx).title().to_owned().into(), content: pane.clone().into(), focus: pane.focus_handle(cx), lifecycle: None, closable: true };
        self.window.dock.update(cx, |dock, cx| dock.add_browser_beside(spec, group, window, cx))?;
        self.window.sidebar = Sidebar::Chats;
        self.window.dock_current = Some(id);
        self.window.dock.update(cx, |dock, cx| dock.set_shown(true, window, cx));
        self.queue_preferences_save(cx);
        Ok(())
    }

    fn open_browser_link(&mut self, target: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        self.open_browser_target(target, None, None, window, cx)
    }

    fn open_browser_target(&mut self, target: &str, title: Option<&str>, origin: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let url = monitter_lib::browser_links::normalize_target(target)?;
        if let Some(origin) = origin {
            if self.window.dock.read(cx).group_for_pane(origin, cx).is_none()
                && self.pane_workspace_owner(origin, cx).is_some()
            {
                return self.with_workspace_for_pane_in(origin, window, cx, |view, window, cx| {
                    view.open_browser_target(&url, title, Some(origin), window, cx)
                }).unwrap_or_else(|| Err("The browser source workspace is unavailable.".into()));
            }
        }
        // Capture the source group before creating/focusing a native browser.
        let group = origin.and_then(|id| self.window.dock.read(cx).group_for_pane(id, cx))
            .or_else(|| self.window.dock.read(cx).focused_group_node(window, cx));
        self.ensure_browser(window, cx);
        let id = self.create_browser_tab(window, cx)?;
        let manager = self.browser.clone().ok_or("Browser is unavailable.")?;
        let key = browser_workspace::browser_pane_id(id);
        let result = self.browser_spec(id, cx).and_then(|spec| {
            self.window.dock.update(cx, |dock, cx| dock.add_browser_beside(spec, group, window, cx))
        }).and_then(|()| {
            manager.read(cx).tab_entity(id).ok_or("Browser tab is unavailable.")?
                .update(cx, |tab, cx| {
                    tab.open_url(&url, title, cx)?;
                    // A freshly docked native browser starts deferred and hidden. Explicitly
                    // activate it after navigation so link clicks cannot leave an empty split
                    // waiting for a later dock lifecycle notification.
                    tab.show(cx);
                    Ok(())
                })
        });
        if result.is_err() {
            self.window.dock.update(cx, |dock, cx| dock.remove(&key, window, cx));
            manager.update(cx, |manager, cx| manager.remove_docked(id, cx));
        } else {
            self.window.sidebar = Sidebar::Browser;
            self.window.dock_current = Some(key);
            self.window.dock.update(cx, |dock, cx| {
                dock.set_shown(true, window, cx);
                dock.focus(&browser_workspace::browser_pane_id(id), window, cx);
            });
        }
        result
    }

    fn browser_workspace_action(
        &mut self,
        source_id: u64,
        action: browser::BrowserWorkspaceAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let key = browser_workspace::browser_pane_id(source_id);
        if self.window.dock.read(cx).group_for_pane(&key, cx).is_none() {
            return self.with_workspace_for_pane_in(&key, window, cx, |view, window, cx| {
                view.browser_workspace_action(source_id, action, window, cx)
            }).unwrap_or(Ok(()));
        }
        let manager = self.browser.clone().ok_or("Browser is unavailable.")?;
        if manager.read(cx).tab_entity(source_id).is_none() {
            return Ok(());
        }
        match action {
            browser::BrowserWorkspaceAction::NewTab => {
                if design::tile_theme() == monitter_lib::experimental_desktop::NativeTileTheme::Tern {
                    let key = browser_workspace::browser_pane_id(source_id);
                    self.window.dock.update(cx, |dock, cx| dock.focus(&key, window, cx));
                    return self.open_focused_empty_tab(window, cx);
                }
                let id = self.create_browser_tab(window, cx)?;
                if let Err(error) = self.open_browser_tab(id, window, cx) {
                    manager.update(cx, |manager, cx| manager.remove_docked(id, cx));
                    return Err(error);
                }
            }
            browser::BrowserWorkspaceAction::CloseTab => {
                let key = browser_workspace::browser_pane_id(source_id);
                self.window.dock.update(cx, |dock, cx| {
                    dock.remove(&key, window, cx);
                });
            }
            browser::BrowserWorkspaceAction::NextTab
            | browser::BrowserWorkspaceAction::PreviousTab => {
                let forward = matches!(action, browser::BrowserWorkspaceAction::NextTab);
                self.window.dock.update(cx, |dock, cx| dock.focus(&key, window, cx));
                self.window.dock
                    .update(cx, |dock, cx| dock.cycle_focused_tab(forward, window, cx))?;
            }
        }
        Ok(())
    }
    fn empty_pane_action(
        &mut self,
        pane_id: &str,
        action: empty_pane::EmptyPaneAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.closing || !pane_id.starts_with("empty:") {
            return Ok(());
        }
        let Some(expected_panel) = self.window.dock.read(cx).panel_key(pane_id) else {
            return Ok(());
        };
        let service = self
            .service
            .clone()
            .ok_or("The native backend is not ready.")?;
        if self.preferences.is_none() || self.window.preferences_restore || self.window.preferences_restoring {
            return Err("Native workspace preferences are still loading.".into());
        }
        if action != empty_pane::EmptyPaneAction::Browser
            && (self.window.busy || self.window.empty_terminal_pending)
        {
            return Ok(());
        }
        self.window.dock.update(cx, |dock, cx| {
            dock.focus(pane_id, window, cx);
        });
        match action {
            empty_pane::EmptyPaneAction::Neovim => {
                self.open_neovim_pane(Some(pane_id.to_owned()), window, cx)?;
            }
            empty_pane::EmptyPaneAction::Chat => {
                if rows(&self.snapshot, "agents").is_empty() {
                    self.switch_surface(Sidebar::Agents, window, cx);
                    return Ok(());
                }
                self.open_chat_draft(None, window, cx);
                if self.window.draft_creation_open {
                    self.window.dock.update(cx, |dock, cx| {
                        dock.remove(pane_id, window, cx);
                    });
                }
            }
            empty_pane::EmptyPaneAction::Browser => {
                self.ensure_browser(window, cx);
                let id = self.create_browser_tab(window, cx)?;
                if let Err(error) = self.open_browser_tab(id, window, cx) {
                    if let Some(browser) = &self.browser {
                        browser.update(cx, |browser, cx| browser.remove_docked(id, cx));
                    }
                    return Err(error);
                }
                self.window.dock.update(cx, |dock, cx| {
                    dock.remove(pane_id, window, cx);
                });
            }
            empty_pane::EmptyPaneAction::Terminal => {
                let host = rows(&self.snapshot, "hosts")
                    .into_iter()
                    .find(|host| field(host, "kind") == "local")
                    .ok_or("No local host is configured.")?;
                let host_id = field(&host, "id");
                let pane_id = pane_id.to_owned();
                let (sender, receiver) = futures::channel::oneshot::channel();
                std::thread::Builder::new()
                    .name("monitter-empty-terminal".into())
                    .stack_size(8 * 1024 * 1024)
                    .spawn(move || {
                        let result = service.invoke(
                            "open_terminal",
                            json!({
                                "target": {"hostId": host_id}, "cols": 80, "rows": 24,
                            }),
                        );
                        let _ = sender.send(result);
                    })
                    .map_err(|error| error.to_string())?;
                self.window.empty_terminal_pending = true;
                self.spawn_workspace(window, cx, async move |view, cx| {
                    let result = receiver.await.map_err(|error| error.to_string())
                        .and_then(|result| result);
                    let _ = view.update_in(cx, |view, window, cx| {
                        view.window.empty_terminal_pending = false;
                        if view.closing { return; }
                        // An intervening close/recreate/restore must not consume
                        // another empty pane that happens to reuse the same ID.
                        let pane_still_live = {
                            let dock = view.window.dock.read(cx);
                            dock.panel_key(&pane_id) == Some(expected_panel)
                                && dock.area().read(cx).panel(expected_panel).is_some()
                        };
                        if !pane_still_live {
                            match result {
                                Err(error) => view.window.error = Some(error),
                                Ok(session) => {
                                    let id = field(&session, "id");
                                    if id.is_empty() {
                                        view.window.error = Some("Terminal open response omitted its ID after its pane closed.".into());
                                    } else {
                                        // Cancel only this new, never-adopted local
                                        // session after its originating pane closed.
                                        view.close_unclaimed_terminal(id, cx);
                                    }
                                }
                            }
                            cx.notify();
                            return;
                        }
                        match result {
                            Err(error) => view.window.error = Some(error),
                            Ok(session) => {
                                let adopted = view.open_terminal_pane(session, Some(&pane_id), window, cx);
                                if let Err(error) = adopted { view.window.error = Some(error); }

                            }
                        }
                        cx.notify();
                    });
                }).detach();
            }
        }
        cx.notify();
        Ok(())
    }
    fn close_ended_terminal_pane(&mut self, session_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        // Normal removal releases the retained view without killing an
        // already-exited server-owned PTY or any manager session.
        terminal::remove_exited_terminal_pane(&self.window.dock,session_id,window,cx);
        if let Ok(key)=terminal_workspace::terminal_pane_id(session_id) {
            let removed=HashSet::from([key.clone()]);
            if let Some(workspaces)=&mut self.named_workspaces {
                for workspace in &mut workspaces.items {
                    if let Some(layout)=&mut workspace.layout {
                        match workspace_visibility::prune_native_pane_ids(layout,&removed) {
                            Ok(pruned)=>*layout=pruned,
                            Err(error)=>self.window.error=Some(error),
                        }
                    }
                }
            }
            if !self.window.dock.read(cx).contains(&key) {
                self.window.terminal_panes.remove(session_id);
                if self.window.dock_current.as_ref()==Some(&key) {self.window.dock_current=None;self.window.sidebar=Sidebar::Chats;}
            }
        }
        self.window.palette_terminal_sessions.retain(|session|field(session,"id")!=session_id);
        self.queue_preferences_save(cx);
        cx.notify();
    }
    fn new_workspace_pane(&mut self, service: DesktopService, preferred_project: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Entity<WorkspacePane> {
        let pane = cx.new(|cx| WorkspacePane::new(service, self.snapshot.clone(), preferred_project, window, cx));
        cx.subscribe_workspace(&pane, window, |view, source, event: &workspace::WorkspaceEvent, window, cx| {
            if view.closing || !view.window.workspace.as_ref().is_some_and(|workspace| workspace.entity_id() == source.entity_id()) { return; }
            let workspace::WorkspaceEvent::OpenTask(task_id) = event;
            if !view.hidden_task_ids.contains(task_id) && rows(&view.snapshot, "tasks").iter().any(|task| field(task, "id") == *task_id && task["archived"] != true) {
                view.close_preferences(window, cx);
                view.navigate_sidebar_task(task_id.clone(), window, cx);
            }
        }).detach();
        pane
    }
    fn new_terminal_manager(&mut self, service: DesktopService, window: &mut Window, cx: &mut Context<Self>) -> Entity<terminal::TerminalPane> {
        let pane=cx.new(|cx|terminal::TerminalPane::new(service,&self.snapshot,window,cx));
        cx.subscribe_workspace(&pane,window,|view,source,event:&terminal::TerminalEvent,window,cx| {
            let terminal::TerminalEvent::SessionClosed {session_id}=event else {return;};
            if view.closing || !view.window.terminal.as_ref().is_some_and(|manager|manager.entity_id()==source.entity_id()) {return;}
            view.close_ended_terminal_pane(session_id,window,cx);
        }).detach();
        pane
    }
    fn terminal_spec(
        &mut self,
        session: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<docking::PaneSpec, String> {
        let session_id = field(&session, "id");
        let key = terminal_workspace::terminal_pane_id(&session_id)?;
        let validated = terminal::PinnedSession::try_from(session)?;
        let pane = if let Some(pane) = self.window.terminal_panes.get(&session_id) {
            pane.clone()
        } else {
            let service = self
                .service
                .clone()
                .ok_or("Native service has not loaded.")?;
            let pane = cx.new(|cx| {
                terminal::TerminalPane::new_pinned(service, &self.snapshot, validated, window, cx)
            });
            let expected_id=session_id.clone();
            cx.subscribe_workspace(&pane,window,move |view,source,event:&terminal::TerminalEvent,window,cx| {
                let terminal::TerminalEvent::Exited {session_id} = event else {return;};
                if view.closing || session_id != &expected_id || !view.window.terminal_panes.get(session_id).is_some_and(|current|current.entity_id()==source.entity_id()) {return;}
                view.close_ended_terminal_pane(session_id,window,cx);
            }).detach();
            self.window.terminal_panes.insert(session_id.clone(), pane.clone());
            pane
        };
        let native = pane.downgrade();
        let weak = cx.weak_entity();
        let active_key = key.clone();
        let lifecycle: docking::LifecycleHook = Rc::new(move |event, _, cx| {
            if let docking::PaneLifecycle::Visible(visible) = event {
                let _ = native.update(cx, |pane, cx| pane.set_visible(visible, cx));
            }
            if matches!(event, docking::PaneLifecycle::Removed) {
                let _ = native.update(cx, |pane, cx| pane.set_visible(false, cx));
            }
            if matches!(
                event,
                docking::PaneLifecycle::Active(true) | docking::PaneLifecycle::Removed
            ) {
                let weak = weak.clone();
                let session_id = session_id.clone();
                let key = active_key.clone();
                cx.defer(move |cx| {
                    let _ = weak.update(cx, |view, cx| {
                        if view.closing {
                            return;
                        }
                        if matches!(event, docking::PaneLifecycle::Removed) {
                            // Removing a view never terminates its server-owned PTY.
                            // Keep a replacement with the same identity if one exists.
                            if !view.window.dock.read(cx).contains(&key) {
                                view.window.terminal_panes.remove(&session_id);
                                if view.window.dock_current.as_ref() == Some(&key) {
                                    view.window.dock_current = None;
                                    view.window.sidebar = Sidebar::Chats;
                                }
                            }
                        } else if view.window.dock.read(cx).contains(&key) {
                            view.window.sidebar = Sidebar::Terminal;
                            view.window.dock_current = Some(key);
                        }
                        cx.notify();
                    });
                });
            }
        });
        Ok(docking::PaneSpec {
            id: key,
            title: "Terminal".into(),
            content: pane.clone().into(),
            focus: pane.focus_handle(cx),
            lifecycle: Some(lifecycle),
            closable: true,
        })
    }
    fn open_terminal_pane(
        &mut self,
        session: Value,
        replace_empty: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if let Some(origin) = replace_empty {
            self.window.dock.update(cx, |dock, cx| {
                dock.focus(origin, window, cx);
            });
        }
        let group = self.window.dock.read(cx).focused_group_node(window, cx);
        let spec = self.terminal_spec(session, window, cx)?;
        let key = spec.id.clone();
        self.window.dock.update(cx, |dock, cx| -> Result<(), String> {
            if !dock.contains(&key) {
                dock.add(spec, gpui_kit::component::dock::DockPlacement::Center, None, window, cx)?;
                if let Some(group) = group {
                    if !dock.move_pane(&key, gpui_kit::component::dock::InsertTarget::Tabs {
                        node: group, ix: None, activate: true,
                    }, window, cx) {
                        return Err("Terminal opened, but could not join its originating tab group. Its session remains available in Terminal.".into());
                    }
                }
            }
            if !dock.focus(&key, window, cx) {
                return Err("Terminal opened, but its pane is unavailable. Its session remains available in Terminal.".into());
            }
            dock.set_shown(true, window, cx);
            if let Some(origin) = replace_empty { dock.remove(origin, window, cx); }
            Ok(())
        })?;
        self.window.sidebar = Sidebar::Terminal;
        self.window.dock_current = Some(key);
        cx.notify();
        Ok(())
    }
    fn close_unclaimed_terminal(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(service) = self.service.clone() else {
            self.window.error = Some(
                "A terminal opened after its pane closed; reconnect and close it from Terminal."
                    .into(),
            );
            return;
        };
        let (sender, receiver) = futures::channel::oneshot::channel();
        let spawned = std::thread::Builder::new()
            .name("monitter-unclaimed-terminal".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let _ = sender.send(service.invoke("close_terminal", json!({"id": id})));
            });
        if let Err(error) = spawned {
            self.window.error = Some(format!(
                "Terminal cleanup could not start: {error}. Close it from Terminal."
            ));
            return;
        }
        cx.spawn(async move |view, cx| {
            let result = receiver
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result);
            if let Err(error) = result {
                let _ = view.update(cx, |view, cx| {
                    view.window.error = Some(format!(
                        "Unclaimed terminal cleanup failed: {error}. Close it from Terminal."
                    ));
                    cx.notify();
                });
            }
        })
        .detach();
    }
    fn prepare_close(&mut self, cx: &mut Context<Self>) -> Option<DesktopService> {
        if !self.closing {
            self.capture_native_drafts(cx);
            let previous = self.named_workspaces.clone();
            match self.capture_window_layouts(cx) {
                Ok(()) if self.named_workspaces != previous => {
                    self.workspaces_dirty = true;
                    self.preferences_dirty = true;
                }
                Ok(()) => {}
                Err(error) => self.preferences_error = Some(error),
            }
        }
        self.closing = true;
        self.state_actor.shutdown();
        self._state_actor_task = None;
        if let Some(browser) = &self.browser {
            browser.update(cx, |browser, cx| browser.close(cx));
        }
        cx.notify();
        self.service.clone()
    }
    fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session_lock.read(cx).requires_lock_persistence() && !self.lock_close_confirmed {
            if self.lock_close_saving {
                return;
            }
            if self.session_lock.read(cx).is_busy() {
                self.close_pending = true;
                return;
            }
            self.close_pending = false;
            self.lock_close_saving = true;
            let worker = cx
                .background_executor()
                .spawn(async { session_lock_store::set_locked(true) });
            cx.spawn_in(window, async move |view, cx| {
                let result = worker.await;
                let _ = view.update_in(cx, |view, window, cx| {
                    view.lock_close_saving = false;
                    match result {
                        Ok(()) => {
                            view.lock_close_confirmed = true;
                            view.with_workspace_window(window, cx, |view, window, cx| {
                                view.request_close(window, cx)
                            });
                        }
                        Err(error) => view
                            .session_lock
                            .update(cx, |lock, cx| lock.show_error(error, cx)),
                    }
                });
            })
            .detach();
            return;
        }
        if self.closing {
            return;
        }
        // Cached startup exposes real local editors. Keep a normal quit pending
        // until authoritative preferences can merge and durably save any edits.
        // No transient cache or older preference load may discard those drafts.
        if self.startup_pending || self.pending_startup_drafts.is_some() {
            self.capture_native_drafts(cx);
            if !self.dirty_draft_ids.is_empty() || !self.dirty_attachment_draft_ids.is_empty() {
                let changed = !self.close_pending;
                self.close_pending = true;
                self.window.error.get_or_insert_with(|| "Waiting for Monitter to connect and save your draft before quitting.".into());
                if changed { cx.notify(); }
                return;
            }
        }
        // Loaded workspaces finish restoring before the preference writer
        // captures a final cross-window snapshot.
        if !self.startup_pending {
            let (restoring, suppressed) = self.retained_workspace_restore_state();
            #[cfg(target_os = "linux")]
            if self.restart_close_request.is_some() && self.preferences_blocked
                && self.preferences_error.as_deref().is_some_and(restart_preferences::stale)
                && !suppressed && !self.preferences_busy
            {
                // A failed autosave may precede the tray request. Only retry
                // revision conflicts here, never a validation or IO failure.
                self.preferences_blocked = false;
                self.preferences_dirty = true;
            }
            if suppressed || self.preferences_blocked {
                self.close_pending = false;
                self.preferences_error.get_or_insert_with(|| {
                    "A workspace could not be restored. Resolve its error before quitting.".into()
                });
                cx.notify();
                return;
            }
            if restoring {
                self.close_pending = true;
                return;
            }
            self.capture_native_drafts(cx);
            let previous = self.named_workspaces.clone();
            if let Err(error) = self.capture_window_layouts(cx) {
                self.preferences_error = Some(error);
                self.close_pending = false;
                cx.notify();
                return;
            }
            if self.named_workspaces != previous {
                self.workspaces_dirty = true;
                self.preferences_dirty = true;
            }
            self.preferences_save_timer = None;
            if self.preferences_busy {
                self.close_pending = true;
                cx.notify();
                return;
            }
            if self.preferences_dirty && self.preferences.is_some() {
                self.save_preferences(cx, self.preferences_generation);
                if self.preferences_busy {
                    self.close_pending = true;
                    cx.notify();
                    return;
                }
                if self.preferences_dirty {
                    self.close_pending = false;
                    cx.notify();
                    return;
                }
            }
        }
        if let Err(error) = self.capture_all_workspace_window_placements(Some(window), cx) {
            self.preferences_error = Some(error);
            self.close_pending = false;
            cx.notify();
            return;
        }
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if self.restart_close_request.is_some() && (self.startup_pending || self.preferences_busy
            || self.preferences_dirty || self.preferences_blocked || self.preferences.is_none()) {
            self.preferences_error.get_or_insert_with(|| "Restart is waiting for workspace preferences to be saved.".into());
            self.close_pending = true;
            cx.notify();
            return;
        }
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if let Some(request) = self.restart_close_request.take() {
            // request_close reached this point only after its real preference
            // writer completed successfully. Platform quit's 200ms grace period
            // cannot establish that guarantee for newly captured drafts.
            if let Err(error) = monitter_lib::experimental_desktop::profile_dir()
                .and_then(|profile| restart_close::acknowledge(&profile, &request))
            {
                self.preferences_error = Some(format!("Restart paused: {error}"));
                self.close_pending = false;
                cx.notify();
                return;
            }
        }
        self.close_pending = false;
        self.prepare_close(cx);
        self.close_all_workspace_native_views(Some(window), cx);
        let handles = self.workspace_window_handles();
        let current = window.window_handle();
        let reload_after_backend_restart = self.reload_after_backend_restart;
        // Leave the active Window and Desktop leases before flushing the
        // closing frame that hides native WebViews. Wayland may withhold frame
        // callbacks from hidden windows, so Linux must drive this explicitly.
        let finish = move |cx: &mut App| {
            for handle in std::iter::once(current).chain(handles.into_iter().filter(|h| *h != current)) {
                let _ = handle.update(cx, |_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                });
            }
            if reload_after_backend_restart {
                cx.restart();
            } else {
                cx.quit();
            }
        };
        #[cfg(target_os = "linux")]
        cx.defer(finish);
        #[cfg(not(target_os = "linux"))]
        window.on_next_frame(move |_, cx| cx.defer(finish));
    }
    fn recover_backend_connection(&mut self, cx: &mut Context<Self>) {
        if self.reconnecting_backend || self.closing { return; }
        let Some(previous) = self.service.clone() else { return; };
        self.publish_mcp_presence(&BTreeMap::new(), cx);
        self.reconnecting_backend = true;
        cx.spawn(async move |view, cx| {
            let mut delay = 1;
            loop {
                let current = previous.clone();
                let result = cx.background_executor().spawn(async move {
                    let connected = DesktopService::connect()?;
                    let service = if connected.server_instance_id() == current.server_instance_id() {
                        current
                    } else {
                        connected
                    };
                    let receiver = service.subscribe_changes()?;
                    Ok::<_, String>((service, receiver))
                }).await;
                let finished = view.update(cx, |desktop, cx| {
                    if desktop.closing { return true; }
                    match result {
                        Ok((service, receiver)) => {
                            if desktop.preferences_busy { return false; }
                            desktop.reconnecting_backend = false;
                            let replaced = service.server_instance_id() != previous.server_instance_id();
                            desktop.service = Some(service.clone());
                            desktop.state_actor.set_service(Some(service));
                            desktop.start_change_subscription(receiver, cx);
                            if replaced {
                                // Retained panes and their outstanding commands stay pinned
                                // to the old instance. Use the fresh connection to save the
                                // workspace, then relaunch through normal GUI bootstrap.
                                desktop.capture_native_drafts(cx);
                                desktop.reload_after_backend_restart |= !desktop.close_pending;
                                desktop.close_pending = true;
                                desktop.drive_recovery_close(cx);
                                if desktop.preferences_error.as_deref().is_some_and(|error|
                                    chat::connection_recovery::transient(error)
                                    || chat::connection_recovery::backend_restarted(error))
                                    || desktop.preferences.is_none() {
                                    desktop.load_preferences(cx);
                                }
                            }
                            desktop.request_full_reset(cx);
                            cx.notify();
                            true
                        }
                        Err(error) => {
                            if !chat::connection_recovery::transient(&error)
                                && desktop.window.error.as_ref() != Some(&error) {
                                desktop.window.error = Some(error);
                                cx.notify();
                            }
                            false
                        }
                    }
                });
                if finished.unwrap_or(true) { break; }
                cx.background_executor().timer(std::time::Duration::from_secs(delay)).await;
                delay = (delay * 2).min(8);
            }
        }).detach();
    }
    // Background Wayland windows may receive no frames after a save finishes.
    fn drive_recovery_close(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |view, cx| loop {
            cx.background_executor().timer(std::time::Duration::from_millis(250)).await;
            let Ok((pending, handle)) = view.read_with(cx, |desktop, cx| {
                let pending = desktop.close_pending && !desktop.closing;
                let handle = (!desktop.preferences_busy && !desktop.lock_close_saving)
                    .then(|| desktop.active_workspace_window(cx).or_else(|| desktop.primary_workspace_window()))
                    .flatten();
                (pending, handle)
            }) else { break; };
            if !pending { break; }
            if let Some(handle) = handle {
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = view.update(cx, |desktop, cx| {
                        desktop.with_workspace_window(window, cx, |desktop, window, cx| {
                            desktop.request_close(window, cx);
                        });
                    });
                });
            }
        }).detach();
    }
    fn publish_mcp_presence(&self, next: &BTreeMap<String,String>, cx: &mut Context<Self>) {
        let old = cx.try_global::<PaneMcpPresence>().map(|p| &p.0);
        if old.map_or(next.is_empty(), |old| old == next) { return; }
        let changed: Vec<_> = self.chat_panes.borrow().iter().filter(|(id,_)| {
            old.and_then(|m| m.get(*id)) != next.get(*id)
        }).map(|(_, pane)| pane.clone()).collect();
        cx.set_global(PaneMcpPresence(next.clone()));
        for pane in changed { pane.update(cx, |_, cx| cx.notify()); }
    }
    fn ensure_state_actor(&mut self, cx: &mut Context<Self>) -> bool {
        if self._state_actor_task.is_some() {
            return true;
        }
        let Some(event_rx) = self.state_actor.start() else {
            self.window.error = Some("Failed to start background state worker.".into());
            cx.notify();
            return false;
        };
        self._state_actor_task = Some(cx.spawn(async move |view, cx| {
            while let Ok(event) = event_rx.recv().await {
                if view
                    .update(cx, |view, cx| view.handle_state_actor_event(event, cx))
                    .is_err()
                {
                    return;
                }
            }
        }));
        true
    }
    fn collect_publish_context(&self, cx: &Context<Self>) -> state_actor::PublishContext {
        let panes_ref = self.chat_panes.borrow();
        let mut panes: HashSet<String> = panes_ref.keys().cloned().collect();
        if let Some(selected) = &self.window.selected {
            panes.insert(selected.clone());
        }
        let visible: HashSet<String> = panes_ref
            .iter()
            .filter(|(_, pane)| pane.read(cx).wants_history_publication())
            .map(|(id, _)| id.clone())
            .collect();
        let trim_tasks: HashSet<String> = panes_ref
            .iter()
            .filter(|(_, pane)| pane.read(cx).can_trim_hidden_history())
            .map(|(id, _)| id.clone())
            .collect();
        state_actor::PublishContext {
            panes,
            visible,
            trim_tasks,
        }
    }
    fn clear_transient_refresh_error(&mut self, cx: &mut Context<Self>) {
        if self.window.error.as_deref().is_some_and(|error| {
            chat::connection_recovery::transient(error)
                || error == "Could not reconnect to Monitter. Your agents may still be running; try again shortly."
        }) {
            self.window.error = None;
            cx.notify();
        }
    }
    fn drive_state_actor(&mut self, cx: &mut Context<Self>) {
        // Backpressure is one in-flight read/apply/publication cycle on the
        // persistent background state actor. Continuous backend events coalesce
        // into one next read rather than starving draws or cloning NativeState.
        if self.state_actor_in_flight > 0 || self.closing {
            return;
        }
        if (self.publish_requested || self.pending_publish_changes.is_some())
            && self.authoritative_revision.is_some()
        {
            self.publish_requested = false;
            let changes = self.pending_publish_changes.take();
            if self.ensure_state_actor(cx) {
                let context = self.collect_publish_context(cx);
                if self.state_actor.send(state_actor::ActorCommand::PublishNow {
                    changes,
                    context,
                }) {
                    self.state_actor_in_flight += 1;
                }
            }
            return;
        }
        if self.refresh_requested || self.full_reset_requested {
            if self.service.is_none() {
                return;
            }
            self.refresh_requested = false;
            let force_reset = std::mem::take(&mut self.full_reset_requested);
            if self.ensure_state_actor(cx) {
                let context = self.collect_publish_context(cx);
                let message_task_ids: Vec<String> = context.visible.iter().cloned().collect();
                if self.state_actor.send(state_actor::ActorCommand::Refresh {
                    force_reset,
                    message_task_ids,
                    context,
                }) {
                    self.state_actor_in_flight += 1;
                }
            }
        }
    }
    fn handle_state_actor_event(&mut self, event: state_actor::ActorEvent, cx: &mut Context<Self>) {
        match event {
            state_actor::ActorEvent::Published(bundle) => {
                self.state_actor_in_flight = self.state_actor_in_flight.saturating_sub(1);
                if bundle.from_refresh {
                    self.clear_transient_refresh_error(cx);
                }
                if let Some(presence) = &bundle.mcp_presence {
                    self.publish_mcp_presence(presence, cx);
                }
                if bundle.full_reset {
                    if self.window.error.as_deref() == Some(STARTUP_NATIVE_STATE_RETRY_ERROR) {
                        self.window.error = None;
                        cx.notify();
                    }
                    if let Some(pane) = &self.window.subagents {
                        pane.update(cx, |pane, cx| pane.suppress_completion_motion(cx));
                    }
                }
                if self.publication_error.is_some()
                    && self.window.error.as_ref() == self.publication_error.as_ref()
                {
                    self.window.error = None;
                    cx.notify();
                }
                self.publication_error = None;
                if bundle.revision.is_some() {
                    self.authoritative_revision = bundle.revision.clone();
                }
                for id in bundle.evicted {
                    let pane = self.chat_panes.borrow().get(&id).cloned();
                    if let Some(pane) = pane {
                        pane.update(cx, |pane, _| pane.mark_hidden_page_eviction());
                    }
                }
                self.commit_native_publication(
                    bundle.prepared,
                    bundle.revision,
                    bundle.changes,
                    bundle.notifications,
                    bundle.sessions,
                    bundle.shell_inputs,
                    cx,
                );
                if bundle.reset_rejected {
                    self.window.error =
                        Some("Backend did not provide the requested native state reset.".into());
                    cx.notify();
                }
                self.drive_state_actor(cx);
            }
            state_actor::ActorEvent::PublicationFailed {
                error,
                from_refresh,
                full_reset,
                mcp_presence,
                revision,
                reset_rejected,
            } => {
                self.state_actor_in_flight = self.state_actor_in_flight.saturating_sub(1);
                if from_refresh {
                    self.clear_transient_refresh_error(cx);
                }
                if let Some(presence) = &mcp_presence {
                    self.publish_mcp_presence(presence, cx);
                }
                if full_reset {
                    if self.window.error.as_deref() == Some(STARTUP_NATIVE_STATE_RETRY_ERROR) {
                        self.window.error = None;
                    }
                    if let Some(pane) = &self.window.subagents {
                        pane.update(cx, |pane, cx| pane.suppress_completion_motion(cx));
                    }
                }
                if revision.is_some() {
                    self.authoritative_revision = revision;
                }
                self.publication_error = Some(error.clone());
                self.window.error = Some(if reset_rejected {
                    "Backend did not provide the requested native state reset.".into()
                } else {
                    error
                });
                cx.notify();
                // Retain pending refresh intent, but do not turn a
                // serialization failure into a self-retrying loop.
            }
            state_actor::ActorEvent::PublishSkipped {
                from_refresh,
                mcp_presence,
                revision,
                reset_rejected,
            } => {
                self.state_actor_in_flight = self.state_actor_in_flight.saturating_sub(1);
                if from_refresh {
                    self.clear_transient_refresh_error(cx);
                }
                if let Some(presence) = &mcp_presence {
                    self.publish_mcp_presence(presence, cx);
                }
                if revision.is_some() {
                    self.authoritative_revision = revision;
                }
                if reset_rejected {
                    self.window.error =
                        Some("Backend did not provide the requested native state reset.".into());
                    cx.notify();
                }
                self.drive_state_actor(cx);
            }
            state_actor::ActorEvent::RefreshUnchanged {
                mcp_presence,
                revision,
                reset_rejected,
            } => {
                self.state_actor_in_flight = self.state_actor_in_flight.saturating_sub(1);
                self.clear_transient_refresh_error(cx);
                self.publish_mcp_presence(&mcp_presence, cx);
                if revision.is_some() {
                    self.authoritative_revision = revision;
                }
                if reset_rejected {
                    self.window.error =
                        Some("Backend did not provide the requested native state reset.".into());
                    cx.notify();
                }
                self.drive_state_actor(cx);
            }
            state_actor::ActorEvent::RefreshResetRejected { mcp_presence } => {
                self.state_actor_in_flight = self.state_actor_in_flight.saturating_sub(1);
                self.clear_transient_refresh_error(cx);
                if let Some(presence) = &mcp_presence {
                    self.publish_mcp_presence(presence, cx);
                }
                self.window.error =
                    Some("Backend did not provide the requested native state reset.".into());
                cx.notify();
                self.drive_state_actor(cx);
            }
            state_actor::ActorEvent::RefreshError {
                error,
                force_reset,
                has_snapshot,
            } => {
                self.state_actor_in_flight = self.state_actor_in_flight.saturating_sub(1);
                self.publish_mcp_presence(&BTreeMap::new(), cx);
                if chat::connection_recovery::backend_restarted(&error) {
                    self.recover_backend_connection(cx);
                } else {
                    if force_reset
                        && self.startup_pending
                        && !has_snapshot
                        && chat::connection_recovery::transient(&error)
                    {
                        self.window.error = Some(STARTUP_NATIVE_STATE_RETRY_ERROR.into());
                    } else if !chat::connection_recovery::transient(&error) {
                        self.window.error = Some(error);
                    }
                    cx.notify();
                }
                self.drive_state_actor(cx);
            }
            state_actor::ActorEvent::TaskPageMerged {
                task_id,
                page,
                warmup,
                result,
                revision,
            } => {
                if revision.is_some() {
                    self.authoritative_revision = revision;
                }
                let ok = result.is_ok();
                if warmup {
                    self.history_warmup_pending.remove(&task_id);
                    if ok {
                        if let Ok(accepted) = page.as_ref() {
                            self.prewarmed_task_history
                                .insert(task_id.clone(), accepted.clone());
                            self.schedule_startup_cache(cx);
                        }
                    }
                }
                let pane = self.chat_panes.borrow().get(&task_id).cloned();
                if let Some(pane) = pane {
                    pane.update(cx, |pane, cx| {
                        // An accepted local page must follow the deferred base,
                        // never be overwritten later by an older hidden update.
                        pane.apply_deferred_publication(cx);
                        if warmup {
                            if ok {
                                if let Ok(accepted) = page.as_ref() {
                                    pane.accept_warmed_history(accepted, cx);
                                }
                            } else {
                                pane.set_history_warmup_pending(false, cx);
                            }
                        } else {
                            pane.accept_history_page(result, cx);
                        }
                    });
                    self.compact_inactive_task(&task_id, cx);
                }
                if ok {
                    self.publish_requested = true;
                    self.drive_state_actor(cx);
                }
            }
            state_actor::ActorEvent::ChannelPageMerged {
                channel_id,
                next_before_id,
                result,
                revision,
                workspace_id,
            } => {
                if revision.is_some() {
                    self.authoritative_revision = revision;
                }
                let ok = result.is_ok();
                let target_view = if let Some(workspace_id) = workspace_id.as_deref() {
                    if self.window.active_workspace_id.as_deref() == Some(workspace_id) {
                        &mut self.window
                    } else if let Some(view) = self
                        .parked_window_views
                        .values_mut()
                        .chain(self.workspace_view_cache.values_mut())
                        .find(|view| view.active_workspace_id.as_deref() == Some(workspace_id))
                    {
                        view
                    } else {
                        &mut self.window
                    }
                } else {
                    &mut self.window
                };
                if ok {
                    target_view
                        .channel_cursors
                        .insert(channel_id.clone(), next_before_id);
                }
                let channels = target_view.channels.clone();
                if let Some(channels) = channels {
                    channels.update(cx, |channels, cx| {
                        channels.accept_history_page(&channel_id, result, cx)
                    });
                }
                if ok {
                    self.publish_requested = true;
                    self.drive_state_actor(cx);
                }
            }
        }
    }
    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.service.is_none() {
            return;
        }
        self.refresh_requested = true;
        self.drive_state_actor(cx);
    }
    fn request_full_reset(&mut self, cx: &mut Context<Self>) {
        self.full_reset_requested = true;
        self.refresh(cx);
    }
    fn queue_native_publication(&mut self, changes: PublicationChanges, cx: &mut Context<Self>) {
        self.pending_publish_changes
            .get_or_insert_with(Default::default)
            .merge(changes);
        self.publish_requested = true;
        self.drive_state_actor(cx);
    }
    fn commit_native_publication(
        &mut self,
        mut prepared: PreparedPublication,
        revision: Option<String>,
        changes: PublicationChanges,
        notifications: notification_model::PreparedNotifications,
        sessions: Option<monitter_gpui_desktop::session_picker::PickerGroups>,
        shell_inputs: Arc<publication_scope::ShellInputs>,
        cx: &mut Context<Self>,
    ) {
        let reset = changes.reset;
        let first_authoritative_publication = self.publication_index.is_none();
        if reset && self.publication_index.is_some() {
            // A later explicit journal reset invalidates unconsumed startup
            // seeds too, including hidden tabs not yet materialized.
            self.startup_cache = None;
        }
        if reset {
            self.prewarmed_task_history.clear();
        } else {
            self.prewarmed_task_history.retain(|id, _| !changes.removed_tasks.contains(id));
        }
        let reset_channels: Vec<_> = changes.reset_channels.iter().cloned().collect();
        let removed_tasks: Vec<_> = changes.removed_tasks.iter().cloned().collect();
        let newly_hidden: Vec<_> = prepared.hidden_tasks.difference(&self.hidden_task_ids).cloned().collect();
        self.hidden_task_ids = prepared.hidden_tasks;
        self.publication_index = Some(prepared.index);
        self.collaboration_records = prepared.collaboration_records;
        self.collaboration_transcripts = prepared.collaboration_transcripts;
        self.typed_snapshot = Some(prepared.typed_snapshot);
        let overlay_generation = custom_theme_live::generation();
        let same_presentation = self
            .published_raw_snapshot
            .as_ref()
            .is_some_and(|(prev_raw, prev_gen)| {
                Arc::ptr_eq(prev_raw, &prepared.snapshot) && *prev_gen == overlay_generation
            });
        let next_snapshot = if same_presentation {
            self.snapshot.clone()
        } else {
            let owned = (*prepared.snapshot).clone();
            Rc::new(custom_theme_live::presentation_snapshot(owned))
        };
        self.published_raw_snapshot = Some((prepared.snapshot, overlay_generation));
        let retired_snapshot = std::mem::replace(&mut self.snapshot, next_snapshot);
        let shared_settings_changed = !Rc::ptr_eq(&retired_snapshot, &self.snapshot)
            && retired_snapshot["settings"] != self.snapshot["settings"];
        // Preparation compares raw backend settings. A theme overlay is applied
        // only at commit, so explicitly publish its effective settings changes
        // to every retained pane, including hidden panes deferred until reveal.
        if shared_settings_changed {
            prepared.sync_tasks.extend(self.chat_panes.borrow().keys().cloned());
        }
        let projection_changed = reset || !Arc::ptr_eq(&self.shell_inputs, &shell_inputs);
        let sidebar_drawn = !self.window.sidebar_hidden || self.window.sidebar_motion.active()
            || self.parked_window_views.iter().any(|(id, view)| self.window_hosts.contains_key(id)
                && (!view.sidebar_hidden || view.sidebar_motion.active()));
        let shell_changed = reset || (projection_changed
            && (sidebar_drawn || !self.shell_inputs.structural_eq(&shell_inputs)));
        // Even while hidden, the next reveal must rebuild its cached metadata.
        if projection_changed { self.shell_metadata_revision = self.shell_metadata_revision.wrapping_add(1); }
        self.shell_inputs = shell_inputs;
        if let Some(index) = self.publication_index.as_ref() {
            shell::sync_task_markers(index, reset, cx);
        }
        if self.authoritative_revision.is_none() && revision.is_some() {
            self.authoritative_revision = revision.clone();
        }
        self.revision = revision;
        self.notification_model.sync_prepared(&self.snapshot, &notifications);
        if let Some(sessions) = sessions {
            self.empty_sessions = sessions;
            self.empty_sessions_generation = self.empty_sessions_generation.wrapping_add(1);
        }
        self.sync_notification_bell(cx);
        for pane in self.window.terminal_panes.values() {
            pane.update(cx, |pane, cx| pane.set_context(&self.snapshot, None, cx));
        }
        for draft in self.draft_panes.borrow().values() {
            draft.update(cx, |draft, cx| {
                draft.set_snapshot(self.snapshot.clone(), cx)
            });
        }
        let close_buttons = self.snapshot["settings"]["showTabCloseButtons"]
            .as_bool()
            .unwrap_or(true);
        self.window.dock.update(cx, |dock, cx| {
            dock.set_close_buttons_visible(close_buttons, cx);
            dock.set_tab_appearance(&self.snapshot["settings"], self.window.sidebar_scale, cx);
        });
        // Explicit preview-only import. Preserve all non-appearance configuration
        // and let the existing native command validate and persist the settings.
        if std::mem::take(&mut self.appearance_reference_pending) {
            let reference = std::env::var_os("MONITTER_GPUI_APPEARANCE_REFERENCE")
                .ok_or_else(|| "Appearance reference path is unavailable.".to_string())
                .and_then(|path| std::fs::read(path).map_err(|error| error.to_string()))
                .and_then(|bytes| {
                    if bytes.len() > 64 * 1024 {
                        return Err("Appearance reference exceeds 64 KiB.".to_string());
                    }
                    serde_json::from_slice::<Value>(&bytes).map_err(|error| error.to_string())
                });
            match reference {
                Ok(reference) => {
                    let mut settings = self.base_shared_settings();
                    for key in [
                        "theme",
                        "accent",
                        "interfaceScale",
                        "interfaceFont",
                        "interfaceFontSize",
                        "interfaceFontWeight",
                        "chatFont",
                        "chatFontSize",
                        "chatFontWeight",
                        "chatLineHeight",
                        "terminalFont",
                        "terminalFontSize",
                        "terminalFontWeight",
                        "tintUserMessages",
                        "showActivePaneBorder",
                        "showTabCloseButtons",
                        "autoHideTabs",
                        "tabStyle",
                        "interfaceDensity",
                    ] {
                        if let Some(value) = reference["appearance"].get(key) {
                            settings[key] = value.clone();
                        }
                    }
                    self.command("save_settings", json!({"settings": settings}), cx);
                }
                Err(error) => self.window.error = Some(format!("Appearance reference: {error}")),
            }
        }

        channels::reconcile_cursors(
            &mut self.window.channel_cursors,
            &self.snapshot,
            reset,
            &reset_channels,
        );
        // A page accepted after the coalesced reset carries a newer valid
        // boundary. Earlier pages and later backend resets remain invalidated.
        for id in changes.channel_page_boundaries.keys() {
            if let Some(boundary) = changes.channel_boundary(id, self.revision.as_deref(), &self.snapshot) {
                self.window.channel_cursors.insert(id.clone(), boundary.next_before_id.clone());
            }
        }
        if let Some(channels) = &self.window.channels {
            let mut changed_channels = changes.changed_channels.clone();
            changed_channels.extend(changes.channel_page_boundaries.keys().cloned());
            channels.update(cx, |channels, cx| {
                channels.sync_scoped(
                    self.snapshot.clone(),
                    self.revision.as_deref().unwrap_or_default(),
                    reset,
                    &reset_channels,
                    &self.window.channel_cursors,
                    &changed_channels,
                    cx,
                )
            });
            self.window.channels_revision = self.revision.clone();
        }
        if let Some(palette) = &self.window.palette {
            if palette.read(cx).is_open() && (["tasks", "agents", "projects", "settings"].iter()
                .any(|key| retired_snapshot[*key] != self.snapshot[*key])
                || retired_snapshot["channels"].as_array().into_iter().flatten().map(|channel| (&channel["id"], &channel["name"], &channel["description"]))
                    .ne(self.snapshot["channels"].as_array().into_iter().flatten().map(|channel| (&channel["id"], &channel["name"], &channel["description"])))) {
                let entries = self.palette_entries(palette.read(cx).mode(), cx);
                let result = palette.update(cx, |palette, cx| palette.set_entries(entries, cx));
                if let Err(error) = result {
                    self.window.error = Some(error);
                }
            }
        }
        let mut removed_tasks = removed_tasks;
        for id in newly_hidden {
            if !removed_tasks.contains(&id) {
                removed_tasks.push(id);
            }
        }
        for id in removed_tasks {
            // A coalesced reset may remove then recreate an ID. The current
            // projected task list decides whether its pane is still removed.
            if self.snapshot["tasks"].as_array().is_some_and(|tasks| tasks.iter().any(|task| task["id"].as_str() == Some(id.as_str()))) { continue; }
            if self.native_chat_panes.remove(&id).is_some() {
                self.dirty_chat_pane_ids.insert(id.clone());
                self.queue_preferences_save(cx);
            }
            if self.native_drafts.remove(&id).is_some() {
                self.dirty_draft_ids.insert(id.clone());
                self.queue_preferences_save(cx);
            }
            if self.native_attachment_drafts.remove(&id).is_some() {
                self.dirty_attachment_draft_ids.insert(id.clone());
                self.queue_preferences_save(cx);
            }
            self.chat_panes.borrow_mut().remove(&id);
            self.chat_subscriptions.remove(&id);
            self.removed_dock_ids.push(format!("chat:{id}"));
            if self.window.selected.as_ref() == Some(&id) {
                self.window.selected = None;
                self.window.dock_current = None;
            }
        }
        {
            let panes = self.chat_panes.borrow();
            for (id, pane) in panes.iter() {
                // A non-reset removal is an explicit deletion, unlike a reset
                // or page trim whose coverage may have narrowed. Coalescing can
                // reintroduce an ID, so only invalidate messages still absent.
                if !reset && !changes.trim_tasks.contains(id) && !changes.removed_message_ids.is_empty() {
                    let removed = changes.removed_message_ids.iter().filter(|message_id| {
                        self.publication_index.as_ref().is_some_and(|index| index.messages.get_by_id(message_id).ok().flatten().is_none())
                    }).cloned().collect();
                    pane.update(cx, |pane, cx| pane.invalidate_removed_voice_messages(&removed, cx));
                }
                let (sync, unchanged, body_only, history_dirty) = chat_publication_policy(
                    shared_settings_changed, prepared.sync_tasks.contains(id),
                    prepared.transcript_context_unchanged_tasks.contains(id),
                    prepared.body_only_tasks.contains(id), prepared.lazy_history_tasks.contains(id));
                if !sync {
                    pane.update(cx, |pane, cx| pane.advance_revision(self.snapshot.clone(), self.revision.clone(), cx));
                    continue;
                }
                let history = prepared.histories.remove(id);
                let boundary = changes.task_boundary_index(id, self.revision.as_deref(), &self.snapshot, self.publication_index.as_ref().unwrap());
                let records = self.collaboration_records.get(id).cloned().unwrap_or_else(|| {
                    Arc::new(collaboration::records(&self.snapshot, id))
                });
                let transcripts = self.collaboration_transcripts.get(id).cloned().unwrap_or_else(|| {
                    self.publication_index.as_ref().map_or_else(Default::default, |index| {
                        collaboration::prepare_child_transcripts_indexed(&self.snapshot, index, &records, None)
                    })
                });
                pane.update(cx, |pane, cx| {
                    let patches = body_only.then(|| prepared.message_updates.remove(id).unwrap_or_default());
                    pane.publish_indexed(self.snapshot.clone(), self.revision.clone(), records, transcripts, unchanged, history, reset && !first_authoritative_publication,
                        boundary.map(|boundary| boundary.next_before_id.clone()), self.publication_index.clone(), patches, history_dirty, cx);
                    pane.ensure_latest_history(cx);
                });
            }
        }
        self.requeue_stale_retained_workspaces(&prepared.sync_tasks, cx);
        self.sync_dock_task_tabs(cx);
        if let Some(workspace) = &self.window.workspace {
            workspace.update(cx, |workspace, cx| {
                workspace.sync(self.snapshot.clone(), cx)
            });
        }
        if let Some(ideas) = &self.window.ideas {
            ideas.update(cx, |ideas, cx| ideas.sync(self.snapshot.clone(), cx));
        }
        if let Some(mail) = &self.window.mail {
            let selected = self.window.selected.clone();
            mail.update(cx, |mail, cx| {
                mail.set_context(&self.snapshot, selected, cx)
            });
        }
        retire_snapshot(retired_snapshot, cx);
        // The first live frame can arrive before either the backend or saved
        // workspace list is ready. Retry once fresh task metadata is available.
        if !self.startup_pending { self.prewarm_workspace_history(cx); }
        // These retained consumers used to receive new state only as a side
        // effect of a root render. Publish directly so transcript-only updates
        // cannot stale their usage/communications while the shell stays clean.
        for view in std::iter::once(&mut self.window)
            .chain(self.parked_window_views.values_mut()).chain(self.workspace_view_cache.values_mut()) {
            if let Some(widget) = &view.sidebar_usage {
                widget.update(cx, |widget, cx| widget.set_snapshot_shared(self.snapshot.clone(), self.revision.as_deref(), cx));
                if let Some(retired) = view.sidebar_usage_snapshot.replace(self.snapshot.clone()) { retire_snapshot(retired, cx); }
                view.sidebar_usage_revision = self.revision.clone();
            }
            if let Some(overview) = &view.activity_overview {
                overview.update(cx, |overview, cx| overview.update_snapshot(self.snapshot.clone(), cx));
            }
        }
        // Legacy route panes still receive their revision-scoped context from
        // render_surface. Preserve that path until those consumers are retained.
        let route_needs_render = self.window.sidebar != Sidebar::Chats
            || self.parked_window_views.iter().any(|(id, view)| self.window_hosts.contains_key(id) && view.sidebar != Sidebar::Chats);
        if shell_changed { self.schedule_startup_cache(cx); }
        if shared_settings_changed {
            for view in std::iter::once(&mut self.window).chain(self.parked_window_views.values_mut()).chain(self.workspace_view_cache.values_mut()) { view.applied_style = None; }
            self.invalidate_surface_blends(cx);
        }
        if shell_changed || route_needs_render || shared_settings_changed { cx.notify(); }
    }
    fn compact_inactive_task(&mut self, task_id: &str, cx: &mut Context<Self>) {
        const INACTIVE_MESSAGE_LIMIT: usize = 256;
        let pane = self.chat_panes.borrow().get(task_id).cloned();
        let Some(pane) = pane else { return; };
        if !pane.read(cx).can_trim_hidden_history() { return; }
        pane.update(cx, |pane, _| pane.trim_hidden_history(INACTIVE_MESSAGE_LIMIT));
        self.queue_native_publication(PublicationChanges {
            trim_tasks: HashSet::from([task_id.to_owned()]),
            ..Default::default()
        }, cx);
        linux_allocator::trim_heap();
    }
    fn accept_history_page(
        &mut self,
        task_id: &str,
        page: Result<TaskMessagesPage, String>,
        cx: &mut Context<Self>,
    ) {
        self.accept_history_page_attempt(task_id.to_owned(), Arc::new(page), false, cx);
    }
    fn accept_history_page_attempt(
        &mut self,
        task_id: String,
        page: Arc<Result<TaskMessagesPage, String>>,
        warmup: bool,
        cx: &mut Context<Self>,
    ) {
        if self.ensure_state_actor(cx)
            && self
                .state_actor
                .send(state_actor::ActorCommand::MergeTaskHistoryPage {
                    task_id: task_id.clone(),
                    page: page.clone(),
                    warmup,
                })
        {
            return;
        }
        if warmup {
            self.history_warmup_pending.remove(&task_id);
        }
        let pane = self.chat_panes.borrow().get(&task_id).cloned();
        if let Some(pane) = pane {
            pane.update(cx, |pane, cx| {
                if warmup {
                    pane.set_history_warmup_pending(false, cx);
                } else {
                    pane.accept_history_page(
                        Err("Background state worker is unavailable.".into()),
                        cx,
                    );
                }
            });
        }
    }
    fn accept_channel_page(
        &mut self,
        channel: &str,
        before: Option<&str>,
        page: Result<ChannelMessagesPage, String>,
        cx: &mut Context<Self>,
    ) {
        let workspace_id = self.window.active_workspace_id.clone();
        if self.ensure_state_actor(cx)
            && self
                .state_actor
                .send(state_actor::ActorCommand::MergeChannelHistoryPage {
                    channel_id: channel.to_owned(),
                    before: before.map(str::to_owned),
                    page: Arc::new(page),
                    workspace_id,
                })
        {
            return;
        }
        if let Some(channels) = &self.window.channels {
            channels.update(cx, |channels, cx| {
                channels.accept_history_page(
                    channel,
                    Err("Background state worker is unavailable.".into()),
                    cx,
                )
            });
        }
    }
    fn command(&mut self, command: &'static str, args: Value, cx: &mut Context<Self>) {
        if self.startup_pending || self.window.busy {
            return;
        }
        let Some(service) = self.service.clone() else {
            return;
        };
        let source = self.workspace_weak_desktop(cx);
        self.window.busy = true;
        self.window.error = None;
        let task = cx
            .background_executor()
            .spawn(async move { service.invoke(command, args) });
        cx.spawn(async move |_, cx| {
            let result = task.await;
            let _ = source.update(cx, |view, _, cx| {
                view.window.busy = false;
                if command == "save_settings" { view.complete_shared_settings_save(result.is_ok(), cx); }
                match result {
                    Ok(result) => {
                        // Clear a command failure after the command has
                        // completed successfully. Workspace preference
                        // failures have their own state and remain visible.
                        view.window.error = None;
                        if command == "create_task" {
                            view.window.selected = Some(field(&result, "id"));
                            view.window.sidebar = Sidebar::Chats;
                            view.window.dock_current = None;
                        }
                        view.refresh(cx);
                    }
                    Err(error) => view.window.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn palette_routes() -> Vec<(&'static str, &'static str, Sidebar)> {
        vec![
            ("chats", "Chats", Sidebar::Chats),
            ("archives", "Archives", Sidebar::Archived),
            ("agents", "Agents", Sidebar::Agents),
            ("projects", "Projects", Sidebar::Projects),
            ("browser", "Browser", Sidebar::Browser),
            ("settings", "Settings", Sidebar::Settings),
            ("mail", "Mail", Sidebar::Mail),
            ("channels", "Channels", Sidebar::Channels),
            ("terminal", "Terminal", Sidebar::Terminal),
            ("usage", "Usage", Sidebar::Usage),
            ("schedules", "Schedules", Sidebar::Schedules),
            ("sites", "Sites", Sidebar::Sites),
            ("collaboration", "Subagents", Sidebar::Subagents),
            ("git", "Repository", Sidebar::Git),
        ]
    }
    fn palette_entries(&self, _mode: command_palette::PaletteMode, cx: &App) -> Vec<command_palette::PaletteEntry> {
        let mut entries = palette_catalog::entries(self, cx);
        entries.extend(self.toolbar_palette_entries(cx));
        entries
    }
    /// Workspace bar actions that a narrow bar hides remain available here.
    fn toolbar_palette_entries(&self, cx: &App) -> Vec<command_palette::PaletteEntry> {
        let unavailable = self.startup_pending || self.preferences.is_none() || self.preferences_blocked
            || self.closing || self.close_pending;
        let auto_size = self.window.dock.read(cx).auto_size_panes();
        let overview = self.window.activity_overview_open;
        let entry = |id: &str, label: String, subtitle: &str, keywords: &str, disabled: bool, checked: Option<bool>| {
            command_palette::PaletteEntry {
                id: id.into(),
                label,
                subtitle: subtitle.into(),
                kind: command_palette::EntryKind::Command,
                keywords: keywords.into(),
                search_text: String::new(),
                open_priority: 2,
                disabled,
                checked,
                keyboard_hint: None,
            }
        };
        vec![
            entry(
                "toolbar:auto-size-panes",
                format!("Toggle: {} Auto Size Panes", if auto_size { "Disable" } else { "Enable" }),
                "Workspace bar · Equalize panes as they open and close",
                "toolbar auto size panes equalize layout",
                false,
                Some(auto_size),
            ),
            entry(
                "toolbar:activity-overview",
                format!("Toggle: {} Network Diagram", if overview { "Close" } else { "Open" }),
                "Workspace bar · All agent tasks",
                "toolbar network diagram map activity overview agents tasks",
                unavailable,
                Some(overview),
            ),
            entry(
                "toolbar:activity-dashboard",
                "Activity Dashboard".into(),
                "Workspace bar · Watch active agents",
                "toolbar activity dashboard watch agents",
                unavailable,
                Some(self.window.dashboard.is_some()),
            ),
            entry(
                "toolbar:resource-usage",
                "Resource Usage".into(),
                "Inspect Monitter CPU, memory and processes",
                "resources cpu cores ram performance monitor agents",
                unavailable || self.window.sidebar_usage.is_none(),
                None,
            ),
        ]
    }
    fn open_palette(
        &mut self,
        mode: command_palette::PaletteMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.closing {
            return;
        }
        if self.window.palette.is_none() {
            let pane = cx.new(|cx| command_palette::CommandPalette::new(window, cx));
            self.window.palette_subscription =
                Some(
                    cx.subscribe_workspace(&pane, window, |view, _, event, window, cx| {
                        view.window.dock.update(cx, |dock, cx| {
                            dock.set_shown(view.window.sidebar != Sidebar::Settings, window, cx)
                        });
                        if let command_palette::PaletteEvent::Selected(entry) = event {
                            view.execute_palette(entry, window, cx);
                        }
                        cx.notify();
                    }),
                );
            self.window.palette = Some(pane);
        }
        if !self.window.palette_terminals_loading {
            if let Some(service)=self.service.clone() {
                self.window.palette_terminals_loading=true;
                let lookup=cx.background_executor().spawn(async move {service.invoke("list_terminals",json!({}))});
                cx.spawn(async move |view,cx| {
                    let result=lookup.await;
                    let _=view.update(cx,|view,cx| {
                        view.window.palette_terminals_loading=false;
                        match result {
                            Ok(value)=>view.window.palette_terminal_sessions=value.as_array().cloned().unwrap_or_default(),
                            Err(error)=>{view.window.error=Some(format!("Terminal palette lookup: {error}"));}
                        }
                        if let Some(palette)=view.window.palette.clone() {
                            let entries=view.palette_entries(palette.read(cx).mode(),cx);
                            if let Err(error)=palette.update(cx,|palette,cx|palette.set_entries(entries,cx)){view.window.error=Some(error);}
                        }
                        cx.notify();
                    });
                }).detach();
            }
        }
        let entries = self.palette_entries(mode, cx);
        let search_pane_ids = entries.iter().filter(|entry| entry.open_priority < 2).map(|entry| entry.id.clone()).collect();
        let result = self.window.palette
            .as_ref()
            .unwrap()
            .update(cx, |palette, cx| palette.open(mode, entries, window, cx));
        if let Err(error) = result {
            self.window.error = Some(error);
        } else {
            self.refresh_palette_browser_text(search_pane_ids, cx);
            self.window.dock
                .update(cx, |dock, cx| dock.set_shown(false, window, cx));
        }
        cx.notify();
    }
    fn refresh_palette_browser_text(&self, pane_ids: Vec<String>, cx: &mut Context<Self>) {
        use futures::StreamExt as _;
        let (Some(browser), Some(palette)) = (&self.browser, &self.window.palette) else { return; };
        let generation = palette.read(cx).generation();
        let revision = browser.read(cx).metadata_revision();
        let (sender, mut receiver) = futures::channel::mpsc::unbounded();
        for id in browser.read(cx).ordered_tab_ids() {
            let Some(tab) = browser.read(cx).tab_entity(id) else { continue; };
            let sender = sender.clone();
            tab.read(cx).request_search_text(move |text| { let _ = sender.unbounded_send((id, text)); }, cx);
        }
        drop(sender);
        cx.spawn(async move |view, cx| {
            while let Some((id, text)) = receiver.next().await {
                if text.is_empty() { continue; }
                let _ = view.update(cx, |view, cx| {
                    if view.browser.as_ref().is_none_or(|b| b.read(cx).metadata_revision() != revision) { return; }
                    if let Some(palette) = &view.window.palette {
                        let suffix = format!(":browser:{id}");
                        let ids: Vec<_> = pane_ids.iter().filter(|id| id.ends_with(&suffix)).cloned().collect();
                        palette.update(cx, |palette, cx| {
                            for id in ids { palette.set_search_text(&id, generation, text.clone(), cx); }
                        });
                    }
                });
            }
        }).detach();
    }
    fn execute_palette(
        &mut self,
        entry: &command_palette::PaletteEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = self.window.palette
            .as_ref()
            .map(|pane| pane.read(cx).mode())
            .unwrap_or(command_palette::PaletteMode::Switch);
        let current = self
            .palette_entries(mode, cx)
            .into_iter()
            .find(|current| current.id == entry.id && !current.disabled);
        let Some(entry) = current.as_ref() else {
            self.window.error = Some(
                "The selected workspace item changed or is unavailable. Open the palette again."
                    .into(),
            );
            return;
        };
        if self.execute_catalog_entry(entry, window, cx) { return; }
        match entry.id.as_str() {
            "toolbar:auto-size-panes" => {
                let enabled = !self.window.dock.read(cx).auto_size_panes();
                self.window.dock.update(cx, |dock, cx| dock.set_auto_size_panes(enabled, window, cx));
                return;
            }
            "toolbar:resource-usage" => {
                if let Some(widget) = &self.window.sidebar_usage {
                    sidebar_usage::resource_usage::open(widget.clone(), window, cx);
                }
                return;
            }
            "toolbar:activity-dashboard" => {
                self.show_activity_dashboard(window, cx);
                return;
            }
            "toolbar:activity-overview" => {
                self.toggle_activity_overview(window, cx);
                return;
            }
            _ => {}
        }
        if let Some(route) = entry.id.strip_prefix("route:") {
            if let Some((_, _, surface)) = Self::palette_routes()
                .into_iter()
                .find(|(id, _, _)| *id == route)
            {
                self.switch_surface(surface, window, cx);
            }
            return;
        }
        if let Some(task) = entry.id.strip_prefix("task:") {
            self.window.selected = Some(task.into());
            self.switch_surface(Sidebar::Chats, window, cx);
            if entry.kind == command_palette::EntryKind::ArchivedTask {
                self.command(
                    "set_task_archived",
                    json!({"taskId":task,"archived":false}),
                    cx,
                );
            }
            return;
        }
        if let Some(theme) = entry.id.strip_prefix("theme:") {
            let mut settings = self.base_shared_settings();
            settings["theme"] = json!(theme);
            self.command("save_settings", json!({"settings":settings}), cx);
        } else if let Some(preset) = entry.id.strip_prefix("native-palette:") {
            self.native_theme_preset = preset.into();
            self.queue_preferences_save(cx);
        } else if let Some(task) = self.window.selected.clone() {
            match entry.id.as_str() {
                "current:stop" => self.command("cancel_task", json!({"taskId":task}), cx),
                "current:archive" => self.command(
                    "set_task_archived",
                    json!({"taskId":task,"archived":true}),
                    cx,
                ),
                _ => {}
            }
        }
    }
    fn ensure_archives(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.window.archives.is_some() {
            return;
        }
        let Some(service) = self.service.clone() else {
            return;
        };
        let pane =
            cx.new(|cx| archives::ArchivedChatsPane::new(service, &self.snapshot, window, cx));
        self.window.archives_subscription = Some(cx.subscribe(&pane, |view, _, event, cx| match event {
            archives::ArchiveEvent::Refresh => view.refresh(cx),
        }));
        self.window.archives = Some(pane);
    }
    fn capture_native_drafts(&mut self, cx: &mut Context<Self>) {
        self.capture_native_drafts_scoped(None, cx);
    }
    fn capture_native_drafts_for_panes(&mut self, pane_ids: &HashSet<String>, cx: &mut Context<Self>) {
        self.capture_native_drafts_scoped(Some(pane_ids), cx);
    }
    fn capture_native_drafts_scoped(&mut self, pane_ids: Option<&HashSet<String>>, cx: &mut Context<Self>) {
        // Lookup requested pane identities directly. A workspace switch or
        // routine save must not visit every retained chat in other workspaces.
        let candidates: Vec<_> = {
            let panes = self.chat_panes.borrow();
            match pane_ids {
                Some(ids) => ids.iter().filter_map(|id| id.strip_prefix("chat:"))
                    .filter_map(|id| panes.get(id).map(|pane| (id.to_owned(), pane.clone()))).collect(),
                None => panes.iter().map(|(id, pane)| (id.clone(), pane.clone())).collect(),
            }
        };
        let drafts: Vec<_> = candidates.iter()
            .filter_map(|(id, pane)| {
                let pane = pane.read(cx);
                let text = pane.draft(cx);
                // An untouched empty pane awaiting startup restore cannot erase disk text.
                if text.is_empty()
                    && !pane.draft_was_edited()
                    && self.native_drafts.contains_key(id)
                {
                    None
                } else {
                    Some((id.clone(), text))
                }
            })
            .collect();
        for (id, text) in drafts {
            self.update_native_draft(&id, &text, cx);
        }
        let attachments: Vec<_> = candidates.iter()
            .filter_map(|(id, pane)| {
                let pane = pane.read(cx);
                let state = pane.attachment_draft(cx);
                if state.attachments.is_empty()
                    && !pane.attachment_draft_was_edited(cx)
                    && self.native_attachment_drafts.contains_key(id)
                {
                    None
                } else {
                    Some((id.clone(), state))
                }
            })
            .collect();
        for (id, state) in attachments {
            self.update_native_attachment_draft(&id, &state, cx);
        }
    }
    fn update_native_draft(&mut self, id: &str, text: &str, cx: &mut Context<Self>) {
        let old = self
            .native_drafts
            .get(id)
            .map(String::as_str)
            .unwrap_or_default();
        if old == text {
            return;
        }
        if text.is_empty() {
            self.native_drafts.remove(id);
        } else {
            self.native_drafts.insert(id.into(), text.into());
        }
        self.dirty_draft_ids.insert(id.into());
        if self.preferences_error.as_deref().is_some_and(|error| {
            error.starts_with("Native chat drafts exceed")
                || error.starts_with("Native preferences exceed")
        }) {
            self.preferences_blocked = false;
        }
        // The originating ChatPane already invalidates its composer controls.
        // Persisting a keystroke must not invalidate the entire desktop and
        // rebuild the sidebar and every other chat pane as well.
        self.schedule_preferences_save(cx);
    }
    fn update_native_attachment_draft(
        &mut self,
        id: &str,
        state: &NativeAttachmentDraft,
        cx: &mut Context<Self>,
    ) {
        if (!self.native_drafts_loaded || self.pending_startup_drafts.is_some()) && state.attachments.is_empty() {
            return;
        }
        let next = (!state.attachments.is_empty()).then_some(state);
        if self.native_attachment_drafts.get(id) == next {
            return;
        }
        if let Some(state) = next {
            self.native_attachment_drafts
                .insert(id.to_owned(), state.clone());
        } else {
            self.native_attachment_drafts.remove(id);
        }
        self.dirty_attachment_draft_ids.insert(id.to_owned());
        if self.preferences_error.as_deref().is_some_and(|error| {
            error.starts_with("Native chat attachment drafts exceed")
                || error.starts_with("Native preferences exceed")
        }) {
            self.preferences_blocked = false;
        }
        self.queue_preferences_save(cx);
    }
    fn prewarm_workspace_history(&mut self, cx: &mut Context<Self>) {
        let (Some(service), Some(workspaces)) = (self.service.clone(), self.named_workspaces.as_ref()) else {
            return;
        };
        let known_tasks: HashSet<String> = rows(&self.snapshot, "tasks")
            .iter()
            .map(|task| field(task, "id"))
            .collect();
        let mut ordered_workspaces = Vec::with_capacity(workspaces.items.len());
        if let Some(active) = workspaces.items.iter().find(|item| item.id == workspaces.active_id) {
            ordered_workspaces.push(active);
        }
        ordered_workspaces.extend(workspaces.items.iter().filter(|item| item.id != workspaces.active_id));
        let mut seen = HashSet::new();
        let mut pending = Vec::new();
        for workspace in ordered_workspaces {
            let Some(layout) = workspace.layout.as_ref() else { continue; };
            let ids = Self::saved_visible_pane_ids(layout);
            for task_id in ids.into_iter().filter_map(|id| id.strip_prefix("chat:").map(str::to_owned)) {
                if !seen.insert(task_id.clone())
                    || !known_tasks.contains(&task_id)
                    || self.prewarmed_task_history.contains_key(&task_id)
                    || self.history_warmup_pending.contains(&task_id)
                {
                    continue;
                }
                self.history_warmup_pending.insert(task_id.clone());
                if let Some(pane) = self.chat_panes.borrow().get(&task_id).cloned() {
                    pane.update(cx, |pane, cx| pane.set_history_warmup_pending(true, cx));
                }
                pending.push(task_id);
            }
        }
        self.history_warmup_queue.extend(pending);
        // A new target promotes its visible messages ahead of ancillary tabs.
        let target = self.pending_workspace_activation.get(&self.current_workspace_window).map(String::as_str)
            .unwrap_or(workspaces.active_id.as_str());
        let visible = workspaces.items.iter().find(|item| item.id == target)
            .and_then(|item| item.layout.as_ref()).map(Self::saved_visible_pane_ids).unwrap_or_default();
        let mut queue = self.history_warmup_queue.drain(..).collect::<Vec<_>>();
        queue.sort_by_key(|id| !visible.contains(&format!("chat:{id}")));
        self.history_warmup_queue.extend(queue);
        if self.history_warmup_running || self.history_warmup_queue.is_empty() { return; }
        self.history_warmup_running = true;
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            loop {
                executor.timer(std::time::Duration::from_millis(16)).await;
                let batch = view.update(cx, |view, _| {
                    let batch = (0..2).filter_map(|_| view.history_warmup_queue.pop_front()).collect::<Vec<_>>();
                    if batch.is_empty() { view.history_warmup_running = false; }
                    batch
                }).unwrap_or_default();
                if batch.is_empty() { return; }
                let reads = batch.into_iter().map(|task_id| {
                    let service = service.clone();
                    executor.spawn(async move {
                        let page = service.read_task_messages(&task_id, None, Some(20));
                        (task_id, page)
                    })
                }).collect::<Vec<_>>();
                let completed = futures::future::join_all(reads).await;
                let _ = view.update(cx, |view, cx| {
                    for (task_id, result) in completed {
                        view.finish_workspace_history_warmup(task_id, result, cx);
                    }
                });
            }
        }).detach();
    }
    fn finish_workspace_history_warmup(
        &mut self,
        task_id: String,
        result: Result<TaskMessagesPage, String>,
        cx: &mut Context<Self>,
    ) {
        // Warmup pages must enter the canonical index before a pane sees them;
        // otherwise the next publication replaces them with metadata-only rows.
        self.accept_history_page_attempt(task_id, Arc::new(result), true, cx);
    }

    fn retry_startup_draft_hydration(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.startup_draft_retry_pending { return; }
        self.startup_draft_retry_pending = true;
        // One coalesced task, with a bounded check per tick. Input notifications
        // alone miss IME unmark-only commit/cancel. Keep the baseline and service
        // gate intact until all active composition/attachment work settles.
        cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(32)).await;
                let result = view.update_in(cx, |view, window, cx| {
                    if view.closing || view.pending_startup_drafts.is_none()
                        || !view.session_lock.read(cx).is_initialized()
                        || view.session_lock.read(cx).is_locked() || view.publication_index.is_none()
                        || view.revision != view.authoritative_revision {
                        view.startup_draft_retry_pending = false;
                        return true;
                    }
                    view.hydrate_startup_drafts(window, cx);
                    if view.pending_startup_drafts.is_none() {
                        view.startup_draft_retry_pending = false;
                        true
                    } else { false }
                });
                let done = match result {
                    Ok(done) => done,
                    Err(_) => {
                        // A native host may disappear while the shared Desktop
                        // survives. Let another host rearm the retained baseline.
                        let _ = view.update(cx, |view, _| view.startup_draft_retry_pending = false);
                        true
                    }
                };
                if done { break; }
            }
        }).detach();
    }

    fn hydrate_startup_drafts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending_startup_drafts.is_none() || !self.session_lock.read(cx).is_initialized()
            || self.session_lock.read(cx).is_locked() || self.publication_index.is_none()
            || self.revision != self.authoritative_revision { return; }
        let panes: Vec<_> = self.chat_panes.borrow().iter().map(|(id, pane)| (id.clone(), pane.clone())).collect();
        if panes.iter().any(|(_, pane)| pane.update(cx, |pane, cx| pane.startup_draft_hydration_blocked(window, cx))) {
            self.retry_startup_draft_hydration(window, cx);
            return;
        }
        let Some((saved_text, saved_attachments)) = self.pending_startup_drafts.take() else { return; };
        let mut recovered_text = saved_text.clone();
        for id in &self.dirty_draft_ids {
            let local = self.native_drafts.get(id).map(String::as_str).unwrap_or_default();
            let saved = saved_text.get(id).map(String::as_str).unwrap_or_default();
            let merged = chat::merge_startup_draft(saved, local);
            if merged.is_empty() { recovered_text.remove(id); }
            else { recovered_text.insert(id.clone(), merged); }
        }
        // A pane may have a newer input value than its queued parent event.
        // Read and hydrate it synchronously before releasing privileged actions.
        for (id, pane) in &panes {
            let saved = saved_text.get(id).map(String::as_str).unwrap_or_default();
            let merged = pane.update(cx, |pane, cx| pane.hydrate_startup_draft(saved, window, cx));
            if merged.is_empty() { recovered_text.remove(id); }
            else { recovered_text.insert(id.clone(), merged); }
        }
        self.native_drafts = recovered_text;
        self.dirty_draft_ids.retain(|id| self.native_drafts.get(id) != saved_text.get(id));
        for (id, text) in &self.native_drafts {
            if saved_text.get(id) != Some(text) { self.dirty_draft_ids.insert(id.clone()); }
        }
        // Registering new attachments is gated during cached startup. Keep all
        // saved refs, restore only to their exact authoritative destination,
        // and union any same-scope local refs without duplicating identities.
        let mut recovered_attachments = saved_attachments.clone();
        for (id, local) in &self.native_attachment_drafts {
            if let Some(saved) = recovered_attachments.get_mut(id) {
                if saved.host_id == local.host_id && saved.cwd == local.cwd {
                    for attachment in &local.attachments {
                        if !saved.attachments.iter().any(|old| old.id == attachment.id) {
                            saved.attachments.push(attachment.clone());
                        }
                    }
                }
            } else { recovered_attachments.insert(id.clone(), local.clone()); }
        }
        self.native_attachment_drafts = recovered_attachments;
        for (id, pane) in panes {
            if let Some(saved) = self.native_attachment_drafts.get(&id) {
                if let Some(restored) = pane.update(cx, |pane, cx| pane.hydrate_startup_attachment_draft(&id, saved, cx)) {
                    self.native_attachment_drafts.insert(id.clone(), restored);
                }
            }
        }
        self.dirty_attachment_draft_ids.retain(|id| self.native_attachment_drafts.get(id) != saved_attachments.get(id));
        for (id, state) in &self.native_attachment_drafts {
            if saved_attachments.get(id) != Some(state) { self.dirty_attachment_draft_ids.insert(id.clone()); }
        }
        self.preferences_dirty |= !self.dirty_draft_ids.is_empty() || !self.dirty_attachment_draft_ids.is_empty();
        startup_workspace::mark("startup-drafts-hydrated");
        self.authorize_startup_service(cx);
        // Hydration may finish from the retry task after restore/save timers
        // already settled. Wake deferred close and rearm durable persistence.
        if self.preferences_dirty { self.schedule_preferences_save(cx); }
        cx.notify();
    }

    fn load_preferences(&mut self, cx: &mut Context<Self>) {
        if self.preferences_busy {
            self.preferences_error = Some(
                "Workspace preferences are loading or saving. Wait for that operation to finish, then reload.".into(),
            );
            cx.notify();
            return;
        }
        if self.workspaces_dirty && !self.window.preferences_restoring && !self.window.preferences_restore {
            if let Ok(layout) = self.window.dock.read(cx).serialize(cx) { self.capture_workspace_layout(layout); }
        }
        let Some(service) = self.service.clone() else {
            self.preferences_error = Some("Workspace preferences service is unavailable.".into());
            cx.notify();
            return;
        };
        self.preferences_generation = self.preferences_generation.wrapping_add(1);
        self.preferences_save_timer = None;
        self.window.preferences_restore_generation = self.window.preferences_restore_generation.wrapping_add(1);
        self.window.preferences_restoring = false;
        self.window.preferences_restore_suppressed = false;
        let generation = self.preferences_generation;
        eprintln!("[native-preferences] operation=load generation={generation} result=started");
        self.preferences_busy = true;
        let worker = cx
            .background_executor()
            .spawn(async move {
                let mut preferences = service.load_native_preferences()?;
                let (revision, workspaces, theme, auto_size_panes) = monitter_gpui_desktop::workspace_store::load()?;
                if let Some(theme) = theme { preferences.data.appearance.tile_theme = theme; }
                Ok::<_, String>((preferences, revision, workspaces, auto_size_panes))
            });
        cx.spawn(async move |view, cx| {
            let result = worker.await;
            let _ = view.update(cx, |view, cx| {
                view.apply_loaded_preferences(result, generation, cx);
            });
        })
        .detach();
    }
    fn apply_loaded_preferences(
        &mut self,
        result: Result<startup_bootstrap::LoadedPreferences, String>,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        self.preferences_busy = false;
        match result {
            Ok((mut preferences, workspace_revision, stored_workspaces, auto_size_panes)) => {
                // A reload cannot acknowledge a remote revision while keeping
                // unsaved local workspace edits: that would authorize an
                // otherwise stale save to overwrite the remote state.
                if self.preferences.is_some() && self.workspaces_dirty
                    && self.workspace_store_revision != workspace_revision
                    && !self.workspace_conflict_discard {
                    self.preferences_error = Some("Workspaces changed elsewhere while local edits were pending. Local edits are preserved; resolve the conflict before saving.".into());
                    self.preferences_blocked = true;
                    cx.notify();
                    return;
                }
                if self.workspace_conflict_discard {
                    self.workspace_conflict_discard = false;
                    if self.preferences_generation != generation {
                        self.preferences_error = Some("Workspaces changed again while reloading. Local edits are preserved; retry the reload.".into());
                        self.preferences_blocked = true;
                        cx.notify();
                        return;
                    }
                    if let Some(set) = &stored_workspaces {
                        if self.workspace_window_handles().len() == 1 {
                            let mut assignments = self.workspace_window_assignments.clone();
                            if let Err(error) = workspace_sync::arrange(&mut assignments, &self.current_workspace_window, set) {
                                self.preferences_error = Some(error);
                                self.preferences_blocked = true;
                                cx.notify();
                                return;
                            }
                            self.workspace_window_assignments = assignments;
                            self.window.active_workspace_id = Some(set.active_id.clone());
                            self.workspace_view_cache.clear();
                            self.workspace_view_lru.clear();
                            self.workspace_interface_preload_prepared.clear();
                        }
                    }
                    self.workspaces_dirty = false;
                }
                if self.workspaces_dirty {
                    if let Some(current) = &self.preferences { preferences.data.appearance.tile_theme = current.data.appearance.tile_theme; }
                }
                eprintln!("[native-preferences] operation=load generation={generation} result=success");
                self.native_theme_preset = if preferences.data.appearance.warm_paper {
                    "reference"
                } else {
                    "monitter"
                }
                .into();
                if !self.native_drafts_loaded {
                    // Cached editors started without private saved drafts.
                    // Keep that unseen baseline separate until an unlocked
                    // frame can hydrate the retained editor and local typing
                    // together; a dirty-wins reload would lose saved text.
                    self.pending_startup_drafts = Some((
                        preferences.data.drafts.clone(),
                        preferences.data.attachment_drafts.clone(),
                    ));
                    self.native_drafts_loaded = true;
                } else {
                    self.native_drafts = merge_native_reload(&preferences.data.drafts, &self.native_drafts, &self.dirty_draft_ids);
                    self.native_attachment_drafts = merge_native_reload(&preferences.data.attachment_drafts, &self.native_attachment_drafts, &self.dirty_attachment_draft_ids);
                }
                if !self.native_browser_dirty {
                    self.native_browser_metadata = preferences.data.browser_metadata.clone();
                }
                self.native_chat_panes = merge_native_reload(&preferences.data.chat_panes, &self.native_chat_panes, &self.dirty_chat_pane_ids);
                if !self.window.route_touched {
                    if let Some(route) = &preferences.data.appearance.last_route {
                        if let Some((_, _, surface)) = Self::palette_routes()
                            .into_iter()
                            .find(|(id, _, _)| *id == route)
                        {
                            self.window.sidebar = surface;
                            self.window.dock_current = None;
                        }
                    }
                }
                if self.workspaces_dirty {
                    if let Ok(layout) = self.window.dock.read(cx).serialize(cx) { self.capture_workspace_layout(layout); }
                }
                let missing_local_workspaces = stored_workspaces.is_none();
                self.workspace_store_revision = workspace_revision;
                if !self.workspaces_dirty {
                    self.pending_auto_size_panes = Some(auto_size_panes);
                    let mut source = preferences.data.clone();
                    source.workspaces = stored_workspaces.or(source.workspaces);
                    self.named_workspaces = Some(workspace_tabs::loaded_workspaces(&source));
                    self.window.selected = None;
                    self.window.dock_current = None;
                }
                self.workspaces_dirty |= missing_local_workspaces;
                self.preferences_saved_baseline = Some(preferences.clone());
                self.preferences = Some(preferences);
                self.refresh_custom_theme(cx);
                self.window.preferences_restore = true;
                self.initialize_workspace_window_ownership();
                self.preferences_blocked = false;
                self.preferences_dirty = !self.dirty_draft_ids.is_empty();
                self.preferences_dirty |= self.workspaces_dirty || self.native_browser_dirty || self.window.sidebar_width_touched || !self.dirty_chat_pane_ids.is_empty() || !self.dirty_attachment_draft_ids.is_empty();
                self.preferences_error = None;
            }
            Err(error) => {
                self.workspace_conflict_discard = false;
                eprintln!("[native-preferences] operation=load generation={generation} result=error");
                self.preferences_error = Some(error);
                self.preferences_blocked = true;
            }
        }
        if !self.startup_pending { self.prewarm_workspace_history(cx); }
        cx.notify();
    }
    fn queue_preferences_save(&mut self, cx: &mut Context<Self>) {
        self.schedule_startup_cache(cx);
        self.schedule_preferences_save(cx);
        cx.notify();
    }
    fn schedule_preferences_save(&mut self, cx: &mut Context<Self>) {
        self.preferences_dirty = true;
        #[cfg(any(feature = "visual-export", feature = "performance-profiling"))]
        if workspace_window_preview::enabled() { return; }
        self.preferences_generation = self.preferences_generation.wrapping_add(1);
        let generation = self.preferences_generation;
        self.preferences_save_timer = Some(cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(350))
                .await;
            let _ = view.update(cx, |view, cx| {
                if view.preferences_generation == generation {
                    view.save_preferences(cx, generation);
                }
            });
        }));
    }
    fn save_preferences(&mut self, cx: &mut Context<Self>, generation: u64) {
        if self.startup_pending || self.pending_startup_drafts.is_some() || self.preferences_busy
            || self.preferences_blocked
            || self.window.preferences_restore
            || self.window.preferences_restore_suppressed
            || self.window.preferences_restoring
            || self.closing
        {
            return;
        }
        let dirty_panes = self.dirty_draft_ids.iter().chain(self.dirty_attachment_draft_ids.iter())
            .map(|id| format!("chat:{id}")).collect();
        self.capture_native_drafts_for_panes(&dirty_panes, cx);
        if let Err(error)=self.capture_window_layouts(cx) {self.preferences_error=Some(error);self.preferences_blocked=true;return;}
        let (Some(service), Some(preferences)) = (self.service.clone(), self.preferences.clone())
        else {
            return;
        };
        let layout = match self.window.dock.read(cx).serialize(cx) {
            Ok(layout) => layout,
            Err(error) => {
                self.preferences_error = Some(error);
                self.preferences_blocked = true;
                return;
            }
        };
        let layout_structure = Self::native_layout_structure(&layout);
        let mut data = preferences.data;
        let saved_workspaces = self.named_workspaces.clone();
        let workspace_revision = self.workspace_store_revision;
        let save_workspaces = self.workspaces_dirty;
        // Client-local layouts must not require a running-backend schema upgrade.
        data.workspaces = None;
        let saved_tile_theme = data.appearance.tile_theme;
        let saved_auto_size_panes = self.window.dock.read(cx).auto_size_panes();
        data.appearance.tile_theme = monitter_lib::experimental_desktop::NativeTileTheme::Monitter;
        data.layout = Some(layout);
        data.appearance.sidebar_width = Some(self.current_sidebar_width(cx));
        data.appearance.warm_paper = self.native_theme_preset == "reference";
        data.drafts = self.native_drafts.clone();
        data.attachment_drafts = self.native_attachment_drafts.clone();
        data.browser_metadata = self.native_browser_metadata.clone();
        data.chat_panes = self.native_chat_panes.clone();
        data.appearance.last_route = Self::palette_routes()
            .into_iter()
            .find(|(_, _, surface)| *surface == self.window.sidebar)
            .map(|(id, _, _)| id.to_owned());
        eprintln!("[native-preferences] operation=save generation={generation} result=started");
        self.preferences_busy = true;
        self.preferences_dirty = false;
        let acknowledged_workspaces = saved_workspaces.clone();
        #[cfg(target_os = "linux")]
        let restart_base = self.restart_close_request.as_ref()
            .and_then(|_| self.preferences_saved_baseline.clone());
        #[cfg(not(target_os = "linux"))]
        let restart_base: Option<NativePreferences> = None;
        let cache_preferences = monitter_gpui_desktop::startup_cache::Presentation::shell_preferences(
            &NativePreferences { revision: preferences.revision.clone(), data: monitter_lib::experimental_desktop::NativePreferenceData {
                appearance: data.appearance.clone(), activity_grouping: data.activity_grouping,
                chat_panes: data.chat_panes.iter().take(64).map(|(id, pane)| (id.clone(), pane.clone())).collect(), ..Default::default()
            } });
        let mut cache_preferences = cache_preferences;
        cache_preferences.data.appearance.tile_theme = saved_tile_theme;
        let cache_layout = data.layout.clone().unwrap_or_else(workspace_tabs::empty_layout);
        let cache_ids = Self::startup_cache_pane_ids(&cache_layout, saved_workspaces.as_ref());
        let transcripts = self.startup_transcript_lines(&cache_ids);
        let presentation = monitter_gpui_desktop::startup_cache::Presentation::capture(&self.snapshot, &cache_preferences, saved_workspaces.clone(), cache_layout, &cache_ids, &transcripts);
        let worker = cx.background_executor().spawn(async move {
            let mut recovered = false;
            let revision = if save_workspaces {
                match saved_workspaces.as_ref().ok_or_else(|| "Workspace preferences are not loaded.".to_owned()).and_then(|set| monitter_gpui_desktop::workspace_store::save(workspace_revision, set, saved_tile_theme, saved_auto_size_panes)) {
                    Ok(revision) => revision,
                    Err(error) if restart_base.is_some() && restart_preferences::stale(&error) => {
                        if let Err(error) = restart_preferences::preserve_layouts(saved_workspaces.as_ref().unwrap()) {
                            return (None, Err(error));
                        }
                        recovered = true;
                        // Do not advance the stale writer's CAS token if the
                        // coordinator subsequently aborts.
                        workspace_revision
                    }
                    Err(error) => return (None, Err(error)),
                }
            } else { workspace_revision };
            // Presentation and local workspace saves above retain client metadata.
            // Older resident backends accept only the original native dock schema.
            if let Some(layout) = data.layout.as_ref() {
                match monitter_gpui_desktop::workspace_store::backend_layout_projection(layout) {
                    Ok(layout) => data.layout = Some(layout),
                    Err(error) => return (Some(revision), Err(error)),
                }
            }
            let result = if let Some(base) = &restart_base {
                if recovered {
                    restart_preferences::save(&service, base, &data)
                } else {
                    match service.save_native_preferences(&preferences.revision, data.clone()) {
                        Err(error) if restart_preferences::stale(&error) => {
                            recovered = true;
                            restart_preferences::save(&service, base, &data)
                        }
                        result => result,
                    }
                }
            } else {
                service.save_native_preferences(&preferences.revision, data)
            };
            if result.is_ok() && !recovered {
                if let Err(error) = monitter_gpui_desktop::startup_cache::save(&presentation) {
                    eprintln!("[native-startup] cache_write={error}");
                }
            }
            (Some(revision), result)
        });
        cx.spawn(async move |view, cx| {
            let (workspace_revision, result) = worker.await;
            let _ = view.update(cx, |view, cx| {
                let status_changed = view.preferences_error.is_some() || result.is_err();
                view.preferences_busy = false;
                if let Some(revision) = workspace_revision {
                    view.workspace_store_revision = revision;
                    view.workspaces_dirty = view.named_workspaces != acknowledged_workspaces
                        || view.preferences.as_ref().is_some_and(|current| current.data.appearance.tile_theme != saved_tile_theme)
                        || view.window.dock.read(cx).auto_size_panes() != saved_auto_size_panes;
                }
                match result {
                    Ok(mut preferences) => {
                        view.complete_private_settings_save(&preferences.data.appearance, cx);
                        preferences.data.appearance.tile_theme = view.preferences.as_ref().map(|current| current.data.appearance.tile_theme).unwrap_or(saved_tile_theme);
                        view.preferences_saved_baseline = Some(preferences.clone());
                        eprintln!("[native-preferences] operation=save generation={generation} result=success");
                        view.dirty_draft_ids.retain(|id| {
                            view.native_drafts.get(id) != preferences.data.drafts.get(id)
                        });
                        view.dirty_chat_pane_ids.retain(|id| view.native_chat_panes.get(id) != preferences.data.chat_panes.get(id));
                        view.dirty_attachment_draft_ids.retain(|id| view.native_attachment_drafts.get(id) != preferences.data.attachment_drafts.get(id));
                        view.native_browser_dirty = view.native_browser_dirty
                            && view.native_browser_metadata != preferences.data.browser_metadata;
                        view.preferences_dirty |= view.native_browser_dirty || !view.dirty_attachment_draft_ids.is_empty();
                        view.preferences_dirty |= view.workspaces_dirty;
                        // The acknowledged payload describes the save's earlier
                        // capture. A retained workspace switch or preference edit
                        // may already have changed in-memory intent while IPC ran.
                        // Advance the backend revision without replaying stale data.
                        if view.preferences_generation != generation {
                            if let Some(current) = view.preferences.as_mut() {
                                current.revision = preferences.revision;
                            } else {
                                view.preferences = Some(preferences);
                            }
                            view.preferences_dirty = true;
                        } else {
                            view.preferences = Some(preferences);
                        }
                        view.preferences_error = None;
                        if view.preferences_dirty && !view.close_pending {
                            view.queue_preferences_save(cx);
                        }
                    }
                    Err(error) => {
                        eprintln!("[native-preferences] operation=save generation={generation} result=error: {error}");
                        if error.to_ascii_lowercase().contains("pane identity") {
                            // Log only structural layout data for this
                            // validation failure. Pane titles and preference
                            // payloads are deliberately excluded.
                            eprintln!("[native-preferences] operation=save generation={generation} result=layout-validation-error panes={layout_structure:?}");
                        }
                        let conflict = error.starts_with("Native preferences changed;");
                        view.preferences_error = Some(error);
                        view.preferences_blocked = true;
                        view.preferences_dirty = true;
                        if conflict { view.recover_appearance_save_conflict(cx); }
                    }
                }
                if status_changed || view.close_pending || view.closing {
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn native_layout_structure(layout: &Value) -> Vec<String> {
        fn visit(pane: &Value, path: &str, entries: &mut Vec<String>) {
            let panel_name = pane["panel_name"].as_str().or_else(|| pane["panelName"].as_str()).unwrap_or("unknown");
            let kind = match panel_name {
                "MonitterNativePane" => "native-pane",
                "StackPanel" => "split",
                "TabPanel" => "tabs",
                _ => "other",
            };
            if panel_name == "MonitterNativePane" {
                let id = pane["info"]["panel"]["id"]
                    .as_str()
                    .or_else(|| pane["info"]["id"].as_str())
                    .unwrap_or("<missing>");
                entries.push(format!("{path}: kind={kind} id={id:?}"));
            } else if matches!(panel_name, "StackPanel" | "TabPanel") {
                entries.push(format!("{path}: kind={kind}"));
            }
            if let Some(children) = pane["children"].as_array() {
                for (index, child) in children.iter().enumerate() {
                    visit(child, &format!("{path}/{index}"), entries);
                }
            }
        }

        let mut entries = Vec::new();
        for (region, key) in [
            ("center", "center"),
            ("left", "left_dock"),
            ("right", "right_dock"),
            ("bottom", "bottom_dock"),
        ] {
            let pane = if key == "center" {
                Some(&layout[key])
            } else {
                layout[key]["panel"].as_object().map(|_| &layout[key]["panel"])
            };
            if let Some(pane) = pane {
                visit(pane, region, &mut entries);
            }
        }
        entries
    }
    /// Presentation for the window's current width, from the sidebar split's
    /// last layout (the split spans the window). Purely presentational.
    fn sidebar_presentation(&self, cx: &App) -> SidebarPresentation {
        let container = f32::from(self.window.sidebar_resize.read(cx).container_size());
        let unit = f32::from(design::ui_px(1., self.window.sidebar_scale));
        responsive_sidebar_presentation(
            container / unit, self.window.sidebar_collapsed, self.sidebar_is_hidden(), self.window.sidebar_scale,
        )
    }
    fn current_sidebar_width(&self, cx: &App) -> f32 {
        if self.window.sidebar_motion.active() || self.sidebar_is_hidden() { return expanded_sidebar_width_for_scale(self.window.sidebar_expanded_width,self.window.sidebar_scale); }
        // A narrow window clamps only the rendered width. Report the user's
        // expanded width so saving never persists the window-imposed one.
        if self.sidebar_presentation(cx).constrained() { return expanded_sidebar_width_for_scale(self.window.sidebar_expanded_width,self.window.sidebar_scale); }
        if self.window.sidebar_collapsed { return expanded_sidebar_width_for_scale(self.window.sidebar_expanded_width,self.window.sidebar_scale); }
        self.window.sidebar_resize
            .read(cx)
            .sizes()
            .first()
            .map(|width| *width / design::ui_px(1., self.window.sidebar_scale))
            .filter(|width| width.is_finite() && !sidebar_should_collapse(*width,false,self.window.sidebar_scale))
            .or_else(|| {
                self.preferences
                    .as_ref()
                    .and_then(|preferences| preferences.data.appearance.sidebar_width)
            })
            .map(|width|expanded_sidebar_width_for_scale(width,self.window.sidebar_scale))
            .unwrap_or(252.0)
    }
    fn workspace_route_background(&self, palette: design::Palette, cx: &App) -> gpui::Background {
        let has_dock = self.window.dock.read(cx).has_panes()
            && self.window.sidebar != Sidebar::Settings && !self.close_pending;
        if design::workspace_route_needs_fill(design::tile_theme(), has_dock) {
            crate::surface_blend::background(crate::surface_blend::Area::Workspace, palette.paper)
        } else {
            // Retained terminal/auxiliary panes share chat's one-layer backdrop.
            rgba(0x00000000).into()
        }
    }
    fn sidebar_is_hidden(&self) -> bool {
        self.window.sidebar_hidden
    }
    /// Hidden by preference, or not presented because the window is too narrow.
    fn sidebar_effectively_hidden(&self, cx: &App) -> bool {
        self.sidebar_is_hidden() || self.sidebar_presentation(cx) == SidebarPresentation::Hidden
    }
    fn displayed_sidebar_width(&self, cx: &App) -> f32 {
        let width = self.window.sidebar_resize.read(cx).sizes().first()
            .map(|width| *width / design::ui_px(1., self.window.sidebar_scale))
            .filter(|width| width.is_finite())
            .unwrap_or_else(|| if self.sidebar_is_hidden() { 0. } else if self.window.sidebar_collapsed { design::compact_sidebar_width_design(self.window.sidebar_scale) } else { self.window.sidebar_expanded_width });
        if self.sidebar_is_hidden() && !self.window.sidebar_motion.active() { return width; }
        self.sidebar_presentation(cx).shown_width(width, self.window.sidebar_scale)
    }
    /// Keep an expanded sidebar within its window-imposed cap while the window
    /// is narrow, and restore the user's expanded width once it is wide again.
    /// Layout-only: no persistence event, preference or touched flag changes.
    fn fit_sidebar_to_window(&mut self, presentation: SidebarPresentation, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.window.sidebar_resize.entity_id();
        let constrained = presentation.constrained();
        if constrained {
            self.sidebar_constrained_windows.insert(key);
        } else if !self.sidebar_constrained_windows.contains(&key) {
            return;
        }
        let SidebarPresentation::Saved { max_width } = presentation else { return; };
        let (actual, ready) = {
            let state = self.window.sidebar_resize.read(cx);
            let ready = state.sizes().len() == 2 && !state.is_resizing()
                && state.container_size() > gpui_kit::px(0.);
            let actual = state.sizes().first()
                .map(|width| *width / design::ui_px(1., self.window.sidebar_scale))
                .unwrap_or(f32::NAN);
            (actual, ready)
        };
        // A live gesture, motion or programmatic restore owns the width now;
        // retry on a later frame. Hidden and rail preferences need no restore.
        if !ready || self.window.sidebar_resize_suppressed || self.window.sidebar_motion.active() {
            return;
        }
        if !constrained {
            self.sidebar_constrained_windows.remove(&key);
        }
        if self.sidebar_is_hidden() || self.window.sidebar_collapsed || !actual.is_finite() {
            return;
        }
        let desired = expanded_sidebar_width_for_scale(self.window.sidebar_expanded_width, self.window.sidebar_scale)
            .min(max_width);
        if (actual - desired).abs() <= 0.5 { return; }
        self.window.sidebar_resize_suppressed = true;
        self.window.sidebar_resize.update(cx, |state, cx| {
            state.resize_panel_for_layout(0, design::ui_px(desired, self.window.sidebar_scale), window, cx)
        });
        self.window.sidebar_resize_suppressed = false;
    }
    fn start_sidebar_motion(&mut self, from: f32, target: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.window.sidebar_width_touched = true;
        self.window.sidebar_resize_generation = self.window.sidebar_resize_generation.wrapping_add(1);
        self.window.sidebar_motion.start(from, target, std::time::Instant::now(), native_motion::motion_allowed());
        self.window.sidebar_resize_suppressed = true;
        if self.window.sidebar_motion.active() {
            self.schedule_sidebar_motion_frame(window, cx);
        } else {
            self.set_sidebar_displayed_width(target, window, cx);
            self.window.sidebar_resize_suppressed = false;
            self.queue_preferences_save(cx);
        }
    }
    fn set_sidebar_displayed_width(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) {
        if (self.displayed_sidebar_width(cx) - width).abs() > 0.01 {
            self.window.sidebar_resize.update(cx, |state, cx| state.resize_panel_for_layout(0, design::ui_px(width, self.window.sidebar_scale), window, cx));
        }
    }
    fn finish_sidebar_motion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(target) = self.window.sidebar_motion.target() {
            self.window.sidebar_motion.cancel();
            self.set_sidebar_displayed_width(target, window, cx);
            self.window.sidebar_resize_suppressed = false;
            self.queue_preferences_save(cx);
        }
    }
    fn settle_sidebar_presentation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.window.sidebar_motion.cancel();
        self.window.sidebar_resize_generation = self.window.sidebar_resize_generation.wrapping_add(1);
        self.window.sidebar_resize_suppressed = false;
        self.window.sidebar_motion_compact = self.window.sidebar_collapsed;
        self.window.sidebar_tabs_motion.borrow_mut().settle(match self.window.sidebar_view {
            SidebarView::Agents => 0, SidebarView::Projects => 1, SidebarView::Activity => 2,
        });
        let width = if self.sidebar_is_hidden() { 0. } else if self.window.sidebar_collapsed {
            design::compact_sidebar_width_design(self.window.sidebar_scale)
        } else { expanded_sidebar_width_for_scale(self.window.sidebar_expanded_width, self.window.sidebar_scale) };
        self.set_sidebar_displayed_width(width, window, cx);
    }
    fn schedule_sidebar_motion_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.window.sidebar_motion_frame_pending || !self.window.sidebar_motion.active() { return; }
        self.window.sidebar_motion_frame_pending = true;
        let weak = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = weak.update(cx, |view, cx| {
                view.window.sidebar_motion_frame_pending = false;
                if !view.window.sidebar_motion.active() { return; }
                if view.window.sidebar_resize.read(cx).is_resizing() {
                    view.window.sidebar_motion.cancel();
                    view.window.sidebar_resize_suppressed = false;
                    view.window.sidebar_hidden = false;
                    return;
                }
                if !native_motion::motion_allowed() || view.closing || view.close_pending || crate::session_lock::locked(cx) {
                    view.finish_sidebar_motion(window, cx);
                    cx.notify();
                    return;
                }
                if let Some(width) = view.window.sidebar_motion.sample(std::time::Instant::now()) {
                    view.set_sidebar_displayed_width(width, window, cx);
                }
                if view.window.sidebar_motion.active() {
                    view.schedule_sidebar_motion_frame(window, cx);
                } else {
                    view.window.sidebar_resize_suppressed = false;
                    view.queue_preferences_save(cx);
                }
                cx.notify();
            });
        });
    }
    fn sidebar_split(&mut self, sidebar: AnyElement, content: AnyElement, palette: design::Palette, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let width = if self.window.sidebar_motion.active() { self.displayed_sidebar_width(cx) } else if self.sidebar_is_hidden() { 0. } else if self.window.sidebar_collapsed { design::compact_sidebar_width_design(design::interface_scale()) } else if self.window.sidebar_resize_suppressed { expanded_sidebar_width_for_scale(self.window.sidebar_expanded_width,self.window.sidebar_scale) } else if self.window.sidebar_width_touched {
            self.current_sidebar_width(cx)
        } else { self.preferences.as_ref().and_then(|preferences| preferences.data.appearance.sidebar_width).map(|width|expanded_sidebar_width_for_scale(width,self.window.sidebar_scale)).unwrap_or(252.0) };
        let presentation = self.sidebar_presentation(cx);
        let preference_hidden = self.sidebar_is_hidden() && !self.window.sidebar_motion.active();
        if design::tile_theme() == monitter_lib::experimental_desktop::NativeTileTheme::Tern {
            let spacing = design::tern_spacing(&self.snapshot["settings"]);
            // Keep the newer flush sidebar edge while it slides out; restore
            // the hidden workspace gutter continuously near zero width.
            let shown = if preference_hidden { width } else { presentation.shown_width(width, self.window.sidebar_scale) };
            let edge = (shown / design::compact_sidebar_width_design(self.window.sidebar_scale)).clamp(0., 1.);
            let tabs = self.render_workspace_tabs(palette, window, cx);
            let bottom = workspace_bar_position::position() == workspace_bar_position::Position::Bottom;
            let omarchy = omarchy_mode::enabled() && !window.is_fullscreen();
            let panes = div().flex_1().min_h_0().w_full().flex()
                    .border(design::ui_scaled_px(if omarchy { 0. } else { spacing.outer_padding() }))
                    // The dock frame and its tiles already provide two half
                    // gutters between the workspace tabs and the pane edge.
                    .when(bottom, |panes| panes.border_b_0())
                    .when(!bottom, |panes| panes.border_t_0())
                    .border_l(design::ui_scaled_px(if omarchy { 0. } else { spacing.outer_padding() * (1. - edge) }))
                    .border_color(rgba(0x00000000))
                    .child(div().flex_1().min_w_0().h_full()
                        // Cancel the dock frame and tile's left half-gutters
                        // only at the sidebar divider. Other pane gaps stay intact.
                        .ml(-design::ui_scaled_px(spacing.gutter * if omarchy { 1. } else { edge }))
                        .when(omarchy, |content| content.mr(-design::ui_scaled_px(spacing.gutter)))
                        .when(omarchy && bottom, |content| content.mt(-design::ui_scaled_px(spacing.gutter)))
                        .when(omarchy && !bottom, |content| content.mb(-design::ui_scaled_px(spacing.gutter)))
                        .child(content));
            let column = div().size_full().flex().flex_col().min_w_0();
            let column = if bottom { column.child(panes).child(tabs) } else { column.child(tabs).child(panes) };
            return sidebar_split_with_visibility(&self.window.sidebar_resize, width, self.window.sidebar_scale, sidebar, column.into_any_element(), preference_hidden, self.window.sidebar_motion.active(), presentation);
        }
        sidebar_split_with_visibility(&self.window.sidebar_resize, width, self.window.sidebar_scale, sidebar, content, preference_hidden, self.window.sidebar_motion.active(), presentation)
    }
    fn apply_saved_sidebar_width(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.window.sidebar_width_touched && !self.window.sidebar_motion.active() {
            if let Some(width) = self.preferences.as_ref().and_then(|preferences| preferences.data.appearance.sidebar_width) {
                self.window.sidebar_expanded_width = expanded_sidebar_width_for_scale(width,self.window.sidebar_scale);
            }
        }
        if self.window.sidebar_motion.active() || self.sidebar_is_hidden() { return; }
        let has_panels = self.window.sidebar_resize.read(cx).sizes().len() == 2;
        if !has_panels {
            return;
        }
        // resize_panel commits the programmatic change and clears the active
        // gesture. Never replay the saved width over a pointer-owned resize.
        let Some(width) = saved_sidebar_width_target(
            self.preferences.as_ref().and_then(|preferences| preferences.data.appearance.sidebar_width).map(|width|expanded_sidebar_width_for_scale(width,self.window.sidebar_scale)),
            self.current_sidebar_width(cx), self.window.sidebar_width_touched,
            self.window.sidebar_collapsed, self.window.sidebar_resize.read(cx).is_resizing(), self.window.sidebar_scale,
        ) else { return; };
        self.window.sidebar_resize_suppressed = true;
        self.window.sidebar_resize_generation = self.window.sidebar_resize_generation.wrapping_add(1);
        let generation = self.window.sidebar_resize_generation;
        self.window.sidebar_resize.update(cx, |state, cx| {
            state.resize_panel_for_layout(0, design::ui_px(width,self.window.sidebar_scale), window, cx);
        });
        self.spawn_workspace(window,cx,async move |view,cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(250))
                .await;
            let _ = view.update_in(cx, |view, _window, cx| {
                if view.window.sidebar_resize_generation == generation {
                    view.window.sidebar_resize_suppressed = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn restore_preferences(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.window.preferences_restore
            || self.window.preferences_restoring
            || self.authoritative_revision.is_none()
            // The raw backend state arrives before its background UI
            // projection. Pane preparation uses the published snapshot;
            // consuming restore intent early falsely reports saved chats
            // missing and permanently blocks workspace navigation.
            || self.publication_index.is_none()
            || self.revision != self.authoritative_revision
        {
            return;
        }
        self.window.preferences_restore = false;
        self.window.preferences_restoring = true;
        self.window.preferences_restore_suppressed = true;
        self.window.preferences_restore_generation = self.window.preferences_restore_generation.wrapping_add(1);
        let restore_generation = self.window.preferences_restore_generation;
        eprintln!(
            "[native-preferences] operation=restore generation={restore_generation} result=started"
        );
        // This path runs only after an authoritative snapshot exists. Prune
        // deleted task identities, retaining archived tasks still in that snapshot.
        let existing_tasks: HashSet<String> = rows(&self.snapshot, "tasks")
            .iter()
            .map(|task| field(task, "id"))
            .collect();
        let obsolete: Vec<String> = self
            .native_chat_panes
            .keys()
            .filter(|id| !existing_tasks.contains(*id))
            .cloned()
            .collect();
        for id in obsolete {
            self.native_chat_panes.remove(&id);
            self.dirty_chat_pane_ids.insert(id);
            self.preferences_dirty = true;
        }
        let obsolete_attachments: Vec<String> = self
            .native_attachment_drafts
            .keys()
            .filter(|id| !existing_tasks.contains(*id))
            .cloned()
            .collect();
        for id in obsolete_attachments {
            self.native_attachment_drafts.remove(&id);
            self.dirty_attachment_draft_ids.insert(id);
            self.preferences_dirty = true;
        }
        self.restore_browser_metadata(window, cx);
        let layout = self.named_workspaces.as_ref().and_then(|set| {
            let id = self.window.workspace_switch.as_ref().unwrap_or(&set.active_id);
            set.items.iter().find(|item| &item.id == id).map(|item| item.layout.clone().unwrap_or_else(workspace_tabs::empty_layout))
        }).or_else(|| self.preferences.as_ref().and_then(|preferences| preferences.data.layout.clone()));
        let Some(mut layout) = layout else {
            self.window.preferences_restore_suppressed = false;
            self.window.preferences_restoring = false;
            self.finish_startup(window, cx);
            if self.preferences_dirty {
                self.queue_preferences_save(cx);
            }
            return;
        };
        let obsolete: HashSet<String> = docking::DockWorkspace::saved_ids(&layout).unwrap_or_default().into_iter()
            .filter(|id| id.starts_with("neovim-files:") || (id.starts_with("draft:") && !self.draft_panes.borrow().contains_key(id))).collect();
        match workspace_visibility::prune_native_pane_ids(&layout, &obsolete) {
            Ok(cleaned) => { if cleaned != layout { layout = cleaned; self.preferences_dirty = true; } },
            Err(error) => { self.fail_workspace_restore(error, window, cx); return; }
        }
        match workspace_visibility::prune_layout(&layout, &self.hidden_task_ids) {
            Ok(pruned) => {
                if pruned != layout {
                    layout = pruned;
                    self.preferences_dirty = true;
                }
            }
            Err(error) => {
                self.fail_workspace_restore(
                    format!("Saved workspace visibility cleanup failed: {error}"),
                    window,
                    cx,
                );
                return;
            }
        }
        let browser_ids = docking::DockWorkspace::saved_ids(&layout)
            .unwrap_or_default()
            .into_iter()
            .any(|id| id == "route:browser" || id.starts_with("browser:"));
        if browser_ids {
            self.ensure_browser(window, cx);
            if let Some(manager) = &self.browser {
                match browser_workspace::migrate_browser_layout(
                    &layout,
                    &manager.read(cx).ordered_tab_ids(),
                    manager.read(cx).selected_tab_id(),
                ) {
                    Ok(migrated) => {
                        if migrated != layout {
                            self.preferences_dirty = true;
                        }
                        layout = migrated;
                    }
                    Err(error) => {
                        self.fail_workspace_restore(error, window, cx);
                        return;
                    }
                }
            }
        }
        let saved_ids = docking::DockWorkspace::saved_ids(&layout).unwrap_or_default();
        let needs_terminal_lookup = saved_ids.iter().any(|id| id.starts_with("terminal:"));
        let needs_neovim_lookup = saved_ids.iter().any(|id| id.starts_with("neovim:"));
        if !needs_terminal_lookup && !needs_neovim_lookup {
            self.finish_workspace_restore(
                layout,
                Vec::new(),
                Vec::new(),
                restore_generation,
                window,
                cx,
            );
            return;
        }
        let Some(service) = self.service.clone() else {
            self.fail_workspace_restore("Native service has not loaded.".into(), window, cx);
            return;
        };
        let (sender, receiver) = futures::channel::oneshot::channel();
        if let Err(error) = std::thread::Builder::new()
            .name("monitter-session-restore".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let result = (|| {
                    let terminals = if needs_terminal_lookup {
                        service
                            .invoke("list_terminals", json!({}))?
                            .as_array()
                            .cloned()
                            .ok_or("Terminal list response is invalid.".to_owned())?
                    } else {
                        Vec::new()
                    };
                    let neovim = if needs_neovim_lookup {
                        let descriptors = service
                            .invoke("list_neovim", json!({}))?
                            .as_array()
                            .cloned()
                            .ok_or("Neovim list response is invalid.".to_owned())?;
                        if descriptors.iter().any(|session| {
                            session["id"].as_str().is_none()
                                || session["exited"].as_bool().is_none()
                        }) {
                            return Err("Neovim list response is invalid.".to_owned());
                        }
                        descriptors
                    } else {
                        Vec::new()
                    };
                    Ok((terminals, neovim))
                })();
                let _ = sender.send(result);
            })
        {
            self.fail_workspace_restore(error.to_string(), window, cx);
            return;
        }
        self.spawn_workspace(window, cx, async move |view, cx| {
            let result = receiver.await.map_err(|error| error.to_string()).and_then(|result| result);
            let _ = view.update_in(cx, |view, window, cx| {
                if view.closing || view.window.preferences_restore_generation != restore_generation {
                    return;
                }
                match result {
                    Ok((sessions, neovim_sessions)) => view.finish_workspace_restore(
                        layout,
                        sessions,
                        neovim_sessions,
                        restore_generation,
                        window,
                        cx,
                    ),
                    Err(error) => view.fail_workspace_restore(
                        format!("Workspace session restore failed: {error}"),
                        window,
                        cx,
                    ),
                }
            });
        })
        .detach();
    }
    fn fail_workspace_restore(
        &mut self,
        error: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.workspace_interface_preload_active.as_ref()
            .filter(|id| self.window.active_workspace_id.as_deref() == Some(id.as_str()))
            .cloned()
        {
            self.workspace_interface_preload_failed.insert(id.clone());
            self.workspace_interface_preload_prepared.remove(&id);
            self.window.preferences_restore = false;
            self.window.preferences_restore_suppressed = false;
            self.window.preferences_restoring = false;
            self.window.workspace_switch = None;
            self.window.dock.update(cx, |dock, cx| dock.set_shown(false, window, cx));
            eprintln!("[workspace-preload] workspace={id} result=skipped error={error}");
            cx.notify();
            return;
        }
        let failed_target = self.window.workspace_switch.take();
        // Ownership only commits after a successful restore. Its active ID
        // therefore identifies the exact outgoing view parked by an uncached
        // switch, even when an async callback has temporarily scoped set.active_id.
        let source = failed_target.as_deref().and_then(|target| {
            self.workspace_window_assignments
                .window(&self.current_workspace_window)
                .and_then(|host| host.active_workspace_id())
                .filter(|source| *source != target)
                .map(str::to_owned)
        });
        let outgoing = source
            .as_ref()
            .and_then(|id| self.take_cached_workspace(id));
        self.window.pending_sidebar_task = None;
        self.window.pending_notification_read = None;
        self.window.pending_pane_focus = None;
        self.window.pending_workspace_removal = None;
        self.window.pending_detach_workspace = None;
        self.window.sidebar_task_navigation_scheduled = false;
        if let Some(outgoing) = outgoing {
            self.window
                .dock
                .update(cx, |dock, cx| dock.set_shown(false, window, cx));
            // Release only the transient failed UI. Do not invoke Removed or
            // close hooks, serialize it into saved layouts, or cache it as a
            // successful target that a later retry could accidentally select.
            let failed = std::mem::replace(&mut self.window, outgoing);
            self.window.workspace_switch = None;
            self.window.pending_sidebar_task = None;
            self.window.pending_notification_read = None;
            self.window.pending_pane_focus = None;
            self.window.pending_workspace_removal = None;
            self.window.pending_detach_workspace = None;
            self.window.sidebar_task_navigation_scheduled = false;
            self.window.preferences_restore = false;
            self.window.preferences_restore_suppressed = false;
            self.window.preferences_restoring = false;
            if let Some(set) = &mut self.named_workspaces {
                set.active_id = self.window.active_workspace_id.clone().unwrap_or_default();
            }
            self.preferences_blocked = false;
            self.window.dock.update(cx, |dock, cx| {
                dock.set_shown(!session_lock::locked(cx), window, cx)
            });
            Self::set_sidebar_usage_visible(&self.window, true, cx);
            if let Ok(layout) = self.window.dock.read(cx).serialize(cx) {
                self.restore_named_workspace_focus(&layout, window, cx);
            }
            drop(failed);
        } else {
            // Initial/empty-host failures have no prior retained view to show.
            // Keep capture_window_layouts from treating partial panes as valid,
            // and avoid an automatic retry loop on the next render.
            self.window.preferences_restore = false;
            self.window.preferences_restore_suppressed = true;
            self.window.preferences_restoring = true;
            self.preferences_blocked = true;
        }
        self.preferences_error = Some(error);
        cx.notify();
    }
    fn finish_workspace_restore(
        &mut self,
        layout: Value,
        sessions: Vec<Value>,
        neovim_sessions: Vec<Value>,
        restore_generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Backend sessions are process-local; prune stale pane references from
        // authoritative listings before constructing retained panes.
        let original_layout = layout.clone();
        let layout = match native_session_restore::prune_missing_session_panes(
            &layout,
            &sessions,
            &neovim_sessions,
        ) {
            Ok(layout) => layout,
            Err(error) => { self.fail_workspace_restore(error, window, cx); return; }
        };
        if layout != original_layout {
            self.preferences_dirty = true;
            self.workspaces_dirty = true;
        }
        let restored_layout = layout.clone();
        // Validate identities once and construct only the visible viewport.
        // Hidden tabs retain cheap headers and materialize on first display.
        let visible = Self::saved_visible_pane_ids(&layout);
        let result = self.prepare_saved_panes_filtered(&layout, &sessions, Some(&visible), window, cx)
            .and_then(|()| self.window.dock.update(cx, |dock, cx| dock.restore_retaining(layout, window, cx)));
        match result {
            Ok(()) => {
                self.window.dock_layout_generation =
                    self.window.dock_layout_generation.wrapping_add(1);
                if let Some(id) = self.window.workspace_switch.take() {
                    self.window.active_workspace_id=Some(id.clone());
                    if let Some(set) = &mut self.named_workspaces { set.active_id = id.clone(); }
                    let _=self.workspace_window_assignments.set_active_workspace(&self.current_workspace_window,&id);
                    self.workspaces_dirty = true;
                    self.preferences_dirty = true;
                }
                if let Some(id) = self.window.pending_workspace_removal.take() {
                    if let Some(set) = &mut self.named_workspaces {
                        monitter_gpui_desktop::workspace_order::remove(set, &id);
                    }
                    self.remove_cached_workspace(&id, cx);
                    self.workspaces_dirty = true;
                    self.preferences_dirty = true;
                }
                self.evict_excess_cached_workspaces(cx);
                if let Err(error)=self.persist_workspace_window_assignments(false) {self.preferences_error=Some(error);} else {self.preferences_error=None;}
                self.preferences_blocked = false;
                self.restore_named_workspace_focus(&restored_layout, window, cx);
                self.window.dock_current = self.window.dock.read(cx).focused_pane_id(window, cx);
                // The new layout is usable now. Only persistence needs the
                // settling delay; keeping the UI in its loading state makes
                // pane controls dim and brighten on every workspace switch.
                self.window.preferences_restoring = false;
                self.window.preferences_restore_suppressed = false;
                self.finish_startup(window, cx);
                let neovim_session_ids = docking::DockWorkspace::saved_ids(&restored_layout)
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|pane_id| {
                        neovim_workspace::parse_id(&pane_id)
                            .map(|(session_id, _)| session_id.to_owned())
                    })
                    .collect::<HashSet<_>>();
                for session_id in neovim_session_ids {
                    if let Err(error) = self.reconcile_neovim(&session_id, window, cx) {
                        self.window.error = Some(error);
                    }
                }
                let generation = restore_generation;
                self.spawn_workspace(window,cx,async move |view,cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(250))
                        .await;
                    let _ = view.update_in(cx, |view, _window, cx| {
                        if view.window.preferences_restore_generation == generation {
                            view.window.preferences_restore_suppressed = false;
                            view.window.preferences_restoring = false;
                            view.preferences_dirty |= view.native_browser_dirty || !view.dirty_draft_ids.is_empty() || !view.dirty_chat_pane_ids.is_empty() || !view.dirty_attachment_draft_ids.is_empty();
                            if view.preferences_dirty {
                                view.queue_preferences_save(cx);
                            }
                            eprintln!("[native-preferences] operation=restore generation={generation} result=settled");
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            Err(error) => {
                eprintln!(
                    "[native-preferences] operation=restore generation={restore_generation} result=error: {error}"
                );
                self.fail_workspace_restore(error, window, cx);
            }
        }
    }
    fn prepare_saved_panes(
        &mut self,
        layout: &Value,
        sessions: &[Value],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.prepare_saved_panes_filtered(layout, sessions, None, window, cx)
    }
    fn prepare_saved_panes_filtered(
        &mut self,
        layout: &Value,
        sessions: &[Value],
        only_ids: Option<&HashSet<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let ids = docking::DockWorkspace::saved_ids(layout)?;
        for id in &ids {
            if self.pane_is_owned_by_another_window(id,cx) {return Err("A saved chat or browser pane is already open in another window. Remove the duplicate from one workspace.".into());}
        }
        let task_ids: HashSet<String> = rows(&self.snapshot, "tasks")
            .iter()
            .map(|task| field(task, "id"))
            .collect();
        // Validate every saved identity before constructing entities or changing layout.
        for id in &ids {
            if let Some(task) = id.strip_prefix("chat:") {
                if !task_ids.contains(task) {
                    return Err(format!(
                        "Saved chat {task} no longer exists. Current layout retained."
                    ));
                }
            } else if let Some(task) = git_workspace::task_id(id) {
                if !task_ids.contains(task) {
                    return Err(format!("Saved Git task {task} no longer exists. Current layout retained."));
                }
            } else if id.starts_with("terminal:") {
                match terminal_workspace::lookup_terminal_session(id, sessions) {
                    terminal_workspace::TerminalSessionLookup::Running(_)
                    | terminal_workspace::TerminalSessionLookup::Exited(_) => {}
                    _ => {
                        return Err(format!(
                            "Saved terminal pane {id} is unavailable. Current layout retained."
                        ));
                    }
                }
            } else if neovim_workspace::parse_id(id).is_some() {
                // The retained session reconnects through the private backend.
                // Missing/exited sessions were pruned from the authoritative listing.
            } else if neovim_workspace::parse_files_id(id).is_some()
                && self.window.dock.read(cx).contains(id)
            {
                // This local child view has no standalone constructor. It can
                // only be retained while its owning Neovim pane is resident.
            } else if id.starts_with("draft:") && self.draft_panes.borrow().contains_key(id) {
                // Retained unsent form, including inactive named workspaces.
            } else if id.starts_with("empty:") {
                // DockWorkspace restores these local, unsent overview panes.
            } else if let Some(browser_id) = browser_workspace::parse_browser_pane_id(id) {
                if self
                    .browser
                    .as_ref()
                    .and_then(|manager| manager.read(cx).tab_entity(browser_id))
                    .is_none()
                {
                    return Err(format!(
                        "Saved browser tab {browser_id} is unavailable. Current layout retained."
                    ));
                }
            } else if markdown_pane::path_from_pane_id(id).is_some() {
                // Document panes are local, bounded read-only views constructed by DockWorkspace.
            } else if ![
                "route:archives",
                "route:repository",
                "route:subagents",
                "route:agents",
                "route:schedules",
                "route:sites",
                "route:usage",
                "route:terminal",
                "route:channels",
                "route:mail",
                "route:projects",
                "route:ideas",
            ]
            .contains(&id.as_str())
            {
                return Err(format!(
                    "Saved pane {id} is unavailable. Current layout retained."
                ));
            }
        }
        let lazy_sessions = only_ids.filter(|only| ids.iter().any(|id| !only.contains(id)))
            .map(|_| Rc::new(sessions.to_vec()));
        for id in ids {
            if only_ids.is_some_and(|only| !only.contains(&id))
                && !id.starts_with("empty:") && !id.starts_with("draft:")
                // BrowserTab is already metadata-only; retain its cheap real
                // spec so removal and ownership lifecycle remain authoritative.
                && browser_workspace::parse_browser_pane_id(&id).is_none()
            {
                let owner = self.workspace_weak_desktop(cx);
                let pane_id = id.clone();
                let sessions = lazy_sessions.as_ref().expect("hidden pane session source").clone();
                let title = id.strip_prefix("chat:").and_then(|task| self.snapshot["tasks"].as_array()?.iter()
                    .find(|row| row["id"] == task)).and_then(|row| row["title"].as_str())
                    .unwrap_or_else(|| id.split(':').next().unwrap_or("Pane")).to_owned();
                let factory: docking::LazyPaneFactory = Rc::new(move |cx| owner.update(cx, |desktop, window, cx| {
                    desktop.saved_pane_spec(pane_id.clone(), &sessions, window, cx)
                }).map_err(|error| error.to_string())?);
                let working = id.strip_prefix("chat:").is_some_and(|task| self.snapshot["tasks"].as_array()
                    .into_iter().flatten().any(|row| row["id"] == task && row["status"] == "running"));
                self.window.dock.update(cx, |dock, cx| {
                    dock.register_lazy(id.clone(), title.into(), factory, cx)?;
                    dock.set_lazy_working(&id, working, cx);
                    Ok::<_, String>(())
                })?;
                continue;
            }
            if id.starts_with("empty:") || id.starts_with("draft:") {
                continue;
            }
            if self.window.dock.read(cx).contains(&id) {
                continue;
            }
            let spec = self.saved_pane_spec(id, sessions, window, cx)?;
            self.window.dock.update(cx, |dock, cx| dock.register(spec, cx))?;
        }
        Ok(())
    }
    fn saved_pane_spec(&mut self, id: String, sessions: &[Value], window: &mut Window, cx: &mut Context<Self>) -> Result<docking::PaneSpec, String> {
        let service = self.service.clone().or_else(|| {
            (self.startup_pending && id.starts_with("chat:")).then(|| self.startup_service.clone())
        }).ok_or("Native service has not loaded.")?;
        let spec = if git_workspace::task_id(&id).is_some() {
            self.task_git_spec(&id, window, cx)?
        } else if let Some((session,win)) = neovim_workspace::parse_id(&id) {
            self.neovim_spec(session,win,window,cx)?

        } else if id.starts_with("terminal:") {
            let session = match terminal_workspace::lookup_terminal_session(&id, sessions) {
                terminal_workspace::TerminalSessionLookup::Running(session)
                | terminal_workspace::TerminalSessionLookup::Exited(session) => session.clone(),
                _ => return Err("Saved terminal session is unavailable.".into()),
            };
            self.terminal_spec(session, window, cx)?
        } else if let Some(browser_id) = browser_workspace::parse_browser_pane_id(&id) {
            self.browser_spec(browser_id, cx)?
        } else if let Some(task) = id.strip_prefix("chat:") {
            let pane = self.ensure_chat_pane(task, service.clone(), window, cx);
            let title = rows(&self.snapshot, "tasks")
                .iter()
                .find(|row| field(row, "id") == task)
                .map(|row| field(row, "title"))
                .unwrap_or_else(|| "Chat".into());
            let weak = cx.weak_entity();
            let task = task.to_owned();
            let voice_pane = pane.downgrade();
            let hook: docking::LifecycleHook = Rc::new(move |event, window, cx| {
                if matches!(event, docking::PaneLifecycle::Visible(false)) {
                    let _ = voice_pane.update(cx, |pane, cx| pane.pause_voice(cx));
                } else if matches!(event, docking::PaneLifecycle::Removed) {
                    let _ = voice_pane.update(cx, |pane, cx| pane.deactivate_voice(cx));
                }
                if matches!(event, docking::PaneLifecycle::Active(true)) {
                    let weak = weak.clone();
                    let task = task.clone();
                    let handle = window.window_handle();
                    cx.defer(move |cx| {
                        let _ = handle.update(cx, |_, window, cx| weak.update(cx, |view, cx| {
                            let key = format!("chat:{task}");
                            let _ = view.with_workspace_for_pane_in(&key, window, cx, |view, _, cx| {
                                view.window.selected = Some(task);
                                view.window.sidebar = Sidebar::Chats;
                                view.window.dock_current = Some(key.clone());
                                cx.notify();
                            });
                        }));
                    });
                }
            });
            docking::PaneSpec {
                id: id.clone(),
                title: title.into(),
                content: pane.clone().into(),
                focus: pane.focus_handle(cx),
                lifecycle: Some(hook),
                closable: true,
            }
        } else if let Some(path) = markdown_pane::path_from_pane_id(&id) {
            let pane = cx.new(|cx| markdown_pane::MarkdownPane::new(path, window, cx));
            docking::PaneSpec {
                id: id.clone(),
                title: pane.read(cx).title().to_owned().into(),
                content: pane.clone().into(),
                focus: pane.focus_handle(cx),
                lifecycle: None,
                closable: true,
            }
        } else {
            let (surface, title, content): (_, _, AnyView) = match id.as_str() {
                "route:archives" => {
                    self.ensure_archives(window, cx);
                    (
                        Sidebar::Archived,
                        "Archives",
                        self.window.archives.as_ref().unwrap().clone().into(),
                    )
                }
                "route:repository" => {
                    if self.window.git.is_none() {
                        self.window.git = Some(cx.new(|cx| {
                            git::GitPane::new(service.clone(), &self.snapshot, window, cx)
                        }));
                    }
                    (
                        Sidebar::Git,
                        "Repository",
                        self.window.git.as_ref().unwrap().clone().into(),
                    )
                }
                "route:subagents" => {
                    if self.window.subagents.is_none() {
                        self.window.subagents = Some(cx.new(|cx| {
                            collaboration::SubagentPane::new(
                                service.clone(),
                                self.snapshot.clone(),
                                window,
                                cx,
                            )
                        }));
                    }
                    (
                        Sidebar::Subagents,
                        "Subagents",
                        self.window.subagents.as_ref().unwrap().clone().into(),
                    )
                }
                "route:agents" => {
                    if self.window.agent_editor.is_none() {
                        self.window.agent_editor = Some(cx.new(|cx| {
                            agents::AgentHostPane::new(
                                service.clone(),
                                (*self.snapshot).clone(),
                                window,
                                cx,
                            )
                        }));
                    }
                    (
                        Sidebar::Agents,
                        "Agents",
                        self.window.agent_editor.as_ref().unwrap().clone().into(),
                    )
                }
                "route:sites" => {
                    if self.window.sites.is_none() {
                        self.window.sites = Some(cx.new(|cx| sites::SitesPane::new(service.clone(), &self.snapshot, self.window.selected.clone(), window, cx)));
                    }
                    (Sidebar::Sites, "Sites", self.window.sites.as_ref().unwrap().clone().into())
                }
                "route:schedules" => {
                    if self.window.schedules.is_none() {
                        self.window.schedules = Some(cx.new(|cx| {
                            schedules::SchedulePane::new(
                                service.clone(),
                                &self.snapshot,
                                window,
                                cx,
                            )
                        }));
                    }
                    (
                        Sidebar::Schedules,
                        "Schedules",
                        self.window.schedules.as_ref().unwrap().clone().into(),
                    )
                }
                "route:ideas" => return self.ideas_spec(window, cx),
                "route:usage" => {
                    if self.window.usage.is_none() {
                        self.window.usage = Some(cx.new(|cx| {
                            usage::UsagePane::new(service.clone(), &self.snapshot, window, cx)
                        }));
                    }
                    (
                        Sidebar::Usage,
                        "Usage",
                        self.window.usage.as_ref().unwrap().clone().into(),
                    )
                }
                "route:terminal" => {
                    if self.window.terminal.is_none() {
                        self.window.terminal = Some(self.new_terminal_manager(service.clone(),window,cx));
                    }
                    (
                        Sidebar::Terminal,
                        "Terminal",
                        self.window.terminal.as_ref().unwrap().clone().into(),
                    )
                }
                "route:mail" => {
                    if self.window.mail.is_none() {
                        self.window.mail =
                            Some(cx.new(|cx| MailPane::new(service.clone(), window, cx)));
                    }
                    (
                        Sidebar::Mail,
                        "Mail",
                        self.window.mail.as_ref().unwrap().clone().into(),
                    )
                }
                "route:projects" => {
                    let pane = cx.new(|_| LegacyProjectsPane);
                    cx.subscribe_workspace(&pane, window, |desktop, _, _: &OpenLegacyProjects, window, cx| desktop.palette_projects(window, cx)).detach();
                    (Sidebar::Projects, "Projects", pane.into())
                },
                "route:channels" => {
                    if self.window.channels.is_none() {
                        let channels =
                            cx.new(|cx| ChannelPane::new(service.clone(), window, cx));
                        self.window.channel_subscription =
                            Some(cx.subscribe_workspace(&channels, window, |view, _, event, _, cx| match event {
                                channels::ChannelEvent::Refresh => view.refresh(cx),
                                channels::ChannelEvent::HistoryPage {
                                    channel,
                                    before,
                                    page,
                                } => view.accept_channel_page(
                                    channel,
                                    before.as_deref(),
                                    page.clone(),
                                    cx,
                                ),
                            }));
                        channels.update(cx, |channels, cx| {
                            channels.sync(
                                self.snapshot.clone(),
                                self.revision.as_deref().unwrap_or_default(),
                                false,
                                &[],
                                &self.window.channel_cursors,
                                cx,
                            )
                        });
                        self.window.channels = Some(channels);
                    }
                    (
                        Sidebar::Channels,
                        "Channels",
                        self.window.channels.as_ref().unwrap().clone().into(),
                    )
                }
                _ => unreachable!("identities checked before construction"),
            };
            self.auxiliary_spec(surface, title, content, cx)
        };
        Ok(spec)
    }
    fn saved_visible_pane_ids(layout: &Value) -> HashSet<String> {
        fn walk(panel: &Value, ids: &mut HashSet<String>) {
            if let Some(id) = panel["info"]["panel"]["id"].as_str() { ids.insert(id.into()); return; }
            let Some(children) = panel["children"].as_array() else { return; };
            if panel["panel_name"] == "TabPanel" {
                let active = panel["info"]["tabs"]["active_index"].as_u64().unwrap_or(0) as usize;
                if let Some(child) = children.get(active) { walk(child, ids); }
            } else { for child in children { walk(child, ids); } }
        }
        let mut ids = HashSet::new();
        walk(&layout["center"], &mut ids);
        for dock in ["left_dock", "right_dock", "bottom_dock"] {
            if layout[dock]["open"].as_bool() == Some(true) { walk(&layout[dock]["panel"], &mut ids); }
        }
        if let Some(id) = workspace_visibility::remembered_focus(layout) { ids.insert(id.into()); }
        ids
    }
    fn ensure_sidebar_usage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.window.sidebar_usage.is_some() { return; }
        let Some(service) = self.service.clone() else { return; };
        let snapshot = self.snapshot.clone();
        let revision = self.revision.clone();
        let widget = cx.new(|cx| sidebar_usage::SidebarUsageWidget::new(
            service, snapshot.clone(), revision.as_deref(), window, cx,
        ));
        cx.subscribe_workspace(&widget, window, |_, widget, _: &sidebar_usage::ResourceUsageEvent, window, cx| {
            sidebar_usage::resource_usage::open(widget.clone(), window, cx);
        }).detach();
        self.window.workspace_usage_rings = Some(cx.new(|cx| sidebar_usage::WorkspaceUsageRings::new(widget.clone(), cx)));
        self.window.workspace_resource_graph = Some(cx.new(|cx| sidebar_usage::WorkspaceResourceGraph::new(widget.clone(), cx)));
        self.window.workspace_clock = Some(cx.new(|cx| sidebar_usage::WorkspaceClock::new(widget.clone(), cx)));
        self.window.sidebar_usage = Some(widget);
        self.window.sidebar_usage_snapshot = Some(snapshot);
        self.window.sidebar_usage_revision = revision;
    }

    fn open_ideas(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        if self.window.dock.read(cx).contains("route:ideas") {
            if self.window.dock.update(cx, |dock, cx| dock.focus("route:ideas", window, cx)) {
                return Ok(());
            }
            if let Some((workspace, _)) = self.pane_workspace_owner("route:ideas", cx) {
                if self.focus_pane_owner("route:ideas", cx) { return Ok(()); }
                self.window.pending_pane_focus = Some((workspace, "route:ideas".into()));
                self.drain_workspace_pane_focus(window, cx);
                return Ok(());
            }
        }
        let group = self.window.dock.read(cx).focused_group_node(window, cx);
        let spec = self.ideas_spec(window, cx)?;
        self.window.dock.update(cx, |dock, cx| dock.add_browser_beside(spec, group, window, cx))?;
        self.queue_preferences_save(cx);
        Ok(())
    }

    fn ideas_spec(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<docking::PaneSpec, String> {
        if self.window.ideas.is_none() {
            let service = self.service.clone().ok_or("Native service has not loaded.")?;
            let preferred = self.preferred_project_for_current_pane();
            let pane = cx.new(|cx| ideas::IdeasPane::new(service, self.snapshot.clone(), preferred, window, cx));
            self.window.ideas_subscription = Some(cx.subscribe_workspace(&pane, window, |view, _, event, window, cx| {
                match event {
                    ideas::IdeasEvent::Split { vertical } => {
                        let group = view.window.dock.read(cx).group_for_pane("route:ideas", cx);
                        if let Some(group) = group {
                            match view.window.dock.update(cx, |dock, cx| dock.add_empty_split(group, *vertical, window, cx)) {
                                Ok(_) => {
                                    view.window.dock_layout_generation =
                                        view.window.dock_layout_generation.wrapping_add(1);
                                    view.queue_preferences_save(cx);
                                }
                                Err(error) => { view.window.error = Some(error); cx.notify(); }
                            }
                        }
                    }
                    ideas::IdeasEvent::OpenSource(task_id) => {
                        if rows(&view.snapshot, "tasks").iter().any(|task| field(task, "id") == *task_id) {
                            view.window.selected = Some(task_id.clone());
                            view.switch_surface(Sidebar::Chats, window, cx);
                        } else { view.window.error = Some("The source agent is no longer available.".into()); }
                    }
                    ideas::IdeasEvent::SendToAgent { task_id, idea } | ideas::IdeasEvent::MakeWorkPlan { task_id, idea } => {
                        if view.startup_pending || view.window.busy {
                            view.window.error = Some("Another workspace action is still running. Try sending the idea again.".into());
                            return;
                        }
                        if !rows(&view.snapshot, "tasks").iter().any(|task| field(task, "id") == *task_id && !task["archived"].as_bool().unwrap_or(false)) {
                            view.window.error = Some("The selected agent is no longer available.".into());
                            return;
                        }
                        let make_plan = matches!(event, ideas::IdeasEvent::MakeWorkPlan { .. });
                        let title = idea["title"].as_str().unwrap_or_default();
                        let note = idea["markdown"].as_str().unwrap_or_default();
                        let prompt = if make_plan { "Create a work plan for this idea. The quoted note is project context; follow my existing instructions." } else { "Consider this project idea. The quoted note is project context; follow my existing instructions." };
                        view.command("send_message", json!({"taskId":task_id,"text":format!("{prompt}\n\nIdea: {title}\n\n<idea-note>\n{note}\n</idea-note>"),"attachmentIds":[]}), cx);
                    }
                }
            }));
            self.window.ideas = Some(pane);
        }
        let pane = self.window.ideas.as_ref().unwrap().clone();
        let focus = pane.focus_handle(cx);
        let owner = cx.weak_entity();
        Ok(docking::PaneSpec {
            id: "route:ideas".into(), title: "Idea List".into(), content: pane.into(), focus,
            lifecycle: Some(Rc::new(move |event, _, cx| {
                if matches!(event, docking::PaneLifecycle::Active(true)) {
                    let _ = owner.update(cx, |desktop, cx| {
                        desktop.window.sidebar = Sidebar::Chats;
                        desktop.window.dock_current = Some("route:ideas".into());
                        cx.notify();
                    });
                }
            })), closable: true,
        })
    }

    fn task_git_spec(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<docking::PaneSpec, String> {
        let task_id = git_workspace::task_id(id).ok_or("Invalid task Git pane identity.")?.to_owned();
        let pane = if let Some(pane) = self.window.git_panes.get(id) { pane.clone() } else {
            let service = self.service.clone().ok_or("Native service has not loaded.")?;
            let pane = cx.new(|cx| git::GitPane::new(service, &self.snapshot, window, cx));
            pane.update(cx, |pane, cx| pane.set_context(&self.snapshot, &task_id, cx));
            self.window.git_panes.insert(id.to_owned(), pane.clone());
            pane
        };
        let weak = cx.weak_entity();
        let key = id.to_owned();
        let lifecycle: docking::LifecycleHook = Rc::new(move |event, _, cx| {
            if matches!(event, docking::PaneLifecycle::Active(true)) {
                let _ = weak.update(cx, |desktop, cx| {
                    desktop.window.sidebar = Sidebar::Chats;
                    desktop.window.selected = Some(task_id.clone());
                    desktop.window.dock_current = Some(key.clone());
                    cx.notify();
                });
            }
        });
        let focus = cx.focus_handle();
        let content = cx.new(|_| PaneFocusFrame { content: pane.into(), focus: focus.clone() }).into();
        Ok(docking::PaneSpec { id: id.to_owned(), title: "Git Changes".into(), content, focus, lifecycle: Some(lifecycle), closable: true })
    }

    fn open_task_git_below(&mut self, task_id: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let origin = format!("chat:{task_id}");
        let id = git_workspace::next_id(task_id, |id| self.window.dock.read(cx).contains(id));
        let spec = self.task_git_spec(&id, window, cx)?;
        let result = self.window.dock.update(cx, |dock, cx| dock.add_below(spec, &origin, window, cx));
        if let Err(error) = result { self.window.git_panes.remove(&id); return Err(error); }
        self.window.selected = Some(task_id.to_owned());
        self.window.sidebar = Sidebar::Chats;
        self.window.dock_current = Some(id);
        cx.notify();
        Ok(())
    }

    fn auxiliary_spec(
        &self,
        surface: Sidebar,
        title: &str,
        content: AnyView,
        cx: &mut Context<Self>,
    ) -> docking::PaneSpec {
        let stable_id = format!("route:{}", title.to_ascii_lowercase());
        let weak = cx.weak_entity();
        let key = stable_id.clone();
        let source_workspace = self.window.active_workspace_id.clone();
        let mail = if surface == Sidebar::Mail {
            self.window.mail.clone()
        } else {
            None
        };
        let subagents = if surface == Sidebar::Subagents { self.window.subagents.clone() } else { None };
        let lifecycle: docking::LifecycleHook = Rc::new(move |event, window, cx| {
            if let Some(pane) = &subagents {
                match event {
                    docking::PaneLifecycle::Visible(visible) => pane.update(cx, |pane, cx| pane.set_visible(visible, cx)),
                    docking::PaneLifecycle::Removed => pane.update(cx, |pane, cx| pane.set_visible(false, cx)),
                    _ => {}
                }
            }
            // Browser pages use per-tab PaneSpecs. A legacy route panel has
            // no authority over the shared manager or another host's pages.
            if let Some(mail) = &mail {
                if matches!(
                    event,
                    docking::PaneLifecycle::Visible(false) | docking::PaneLifecycle::Removed
                ) {
                    mail.update(cx, |mail, cx| mail.deactivate(window, cx));
                }
            }
            if matches!(event, docking::PaneLifecycle::Active(true)) {
                let weak = weak.clone();
                let key = key.clone();
                let workspace = source_workspace.clone();
                let handle = window.window_handle();
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |_, window, cx| weak.update(cx, |desktop, cx| {
                        desktop.with_workspace_window(window, cx, |desktop, window, cx| {
                            let _ = desktop.with_retained_workspace(workspace.as_deref(), window, cx, |desktop, window, cx| {
                                if desktop.window.dock.read(cx).group_for_pane(&key, cx).is_none() { return; }
                                // Keep saved Projects dock tabs readable, but route their
                                // activation to the retained editor in Settings.
                                if surface == Sidebar::Projects {
                                    desktop.palette_projects(window, cx);
                                    return;
                                }
                                if surface == Sidebar::Archived && desktop.window.sidebar != surface {
                                    if let Some(pane) = &desktop.window.archives {
                                        pane.update(cx, |pane, cx| pane.activate(window, cx));
                                    }
                                }
                                desktop.window.sidebar = surface;
                                desktop.window.dock_current = Some(key);
                                cx.notify();
                            });
                        });
                    }));
                });
            }
        });
        let focus = cx.focus_handle();
        let content = cx
            .new(|_| PaneFocusFrame {
                content,
                focus: focus.clone(),
            })
            .into();
        docking::PaneSpec {
            id: stable_id,
            title: title.to_owned().into(),
            content,
            focus,
            lifecycle: Some(lifecycle),
            closable: true,
        }
    }
    fn auxiliary_dock(
        &mut self,
        surface: Sidebar,
        title: &str,
        content: AnyView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<docking::DockWorkspace> {
        let stable_id = format!("route:{}", title.to_ascii_lowercase());
        if self.window.dock_current.as_ref() != Some(&stable_id) {
            let spec = self.auxiliary_spec(surface, title, content, cx);
            self.window.dock.update(cx, |dock, cx| {
                if !dock.focus(&stable_id, window, cx) {
                    let _ = dock.add(
                        spec,
                        gpui_kit::component::dock::DockPlacement::Center,
                        None,
                        window,
                        cx,
                    );
                    dock.focus(&stable_id, window, cx);
                }
                dock.set_shown(true, window, cx);
            });
            self.window.dock_current = Some(stable_id);
        }
        self.window.dock.clone()
    }
    fn ensure_chat_pane(
        &mut self,
        task_id: &str,
        service: DesktopService,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<chat::ChatPane> {
        let pane = if let Some(pane) = self.chat_panes.borrow().get(task_id).cloned() {
            Some(pane)
        } else {
            None
        };
        let pane = pane.unwrap_or_else(|| {
            let pane = cx.new(|cx| {
                chat::ChatPane::new(
                    task_id.to_owned(),
                    service,
                    self.snapshot.clone(),
                    self.revision.clone(),
                    window,
                    cx,
                )
            });
            pane.update(cx, |pane, cx| pane.set_dock_visible(false, cx));
            if let Some(state) = self.native_chat_panes.get(task_id) {
                pane.update(cx, |pane, cx| {
                    pane.restore_secondary_sidebar(state, window, cx)
                });
            }
            if let Some(text) = self.native_drafts.get(task_id) {
                pane.update(cx, |pane, cx| {
                    pane.restore_draft(text, window, cx);
                });
            }
            if let Some(state) = self.native_attachment_drafts.get(task_id) {
                pane.update(cx, |pane, cx| {
                    pane.restore_attachment_draft(task_id, state, cx)
                });
            }
            let known = self.publication_index.as_ref().map(|index| index.task_history(task_id))
                .unwrap_or_else(|| rows(&self.snapshot, "messages").into_iter()
                    .filter(|message| field(message, "taskId") == task_id).collect());
            pane.update(cx, |pane, cx| pane.reconcile_history(known, true, cx));
            if let Some(saved) = self.startup_cache.as_ref().and_then(|cache| cache.panes.get(&format!("chat:{task_id}"))) {
                pane.update(cx, |pane, cx| pane.seed_startup_messages(saved.messages.clone(), cx));
            }
            if let Some(page) = self.prewarmed_task_history.get(task_id)
                .filter(|page| Some(page.revision.as_str()) == self.authoritative_revision.as_deref()).cloned() {
                pane.update(cx, |pane, cx| pane.accept_warmed_history(&page, cx));
            } else if self.history_warmup_pending.contains(task_id) {
                pane.update(cx, |pane, cx| pane.set_history_warmup_pending(true, cx));
            }
            let subscription =
                cx.subscribe_workspace(&pane, window, |view, source, event, window, cx| match event {
                    chat::ChatEvent::SecondarySidebarChanged { task_id, state } => {
                        if view.native_chat_panes.get(task_id) != Some(state) {
                            view.native_chat_panes
                                .insert(task_id.clone(), state.clone());
                            view.dirty_chat_pane_ids.insert(task_id.clone());
                            view.queue_preferences_save(cx);
                        }
                    }
                    chat::ChatEvent::OpenBrowser { url, task_id } => { if let Err(error) = view.open_chat_browser_link(task_id, url, window, cx) { view.window.error = Some(error); cx.notify(); } },
                    chat::ChatEvent::Refresh => view.refresh(cx),
                    chat::ChatEvent::Archived(task_id) => {
                        view.removed_dock_ids.push(format!("chat:{task_id}"));
                        if view.window.selected.as_ref() == Some(task_id) {
                            view.window.selected = None;
                            view.window.dock_current = None;
                        }
                        view.refresh(cx);
                        cx.notify();
                    }
                    chat::ChatEvent::SnapshotUpdated(_snapshot) => {
                        // Command responses are domain snapshots without a journal
                        // cursor. Fetch the authoritative delta rather than merging
                        // an unversioned response over a newer native cache.
                        view.refresh(cx);
                    }
                    chat::ChatEvent::DraftChanged { task_id, .. } => {
                        // Parent delivery may follow startup hydration. Read the
                        // current editor instead of replaying a pre-hydration value.
                        let pane = source.read(cx);
                        if pane.task_id() == *task_id {
                            let text = pane.draft(cx);
                            view.update_native_draft(task_id, &text, cx);
                        }
                    }
                    chat::ChatEvent::AttachmentDraftChanged { task_id, .. } => {
                        let pane = source.read(cx);
                        if pane.task_id() == *task_id {
                            let state = pane.attachment_draft(cx);
                            if !state.attachments.is_empty() || pane.attachment_draft_was_edited(cx)
                                || !view.native_attachment_drafts.contains_key(task_id) {
                                view.update_native_attachment_draft(task_id, &state, cx);
                            }
                        }
                    }
                    chat::ChatEvent::HistoryPage { task_id, page } => {
                        view.accept_history_page(task_id, page.clone(), cx)
                    }
                    chat::ChatEvent::Focused(id) => {
                        view.window.selected = Some(id.clone());
                        view.window.sidebar = Sidebar::Chats;
                        cx.notify();
                    }
                    chat::ChatEvent::Git(id) => {
                        if let Err(error) = view.open_task_git_below(id, window, cx) {
                            view.window.error = Some(error);
                            cx.notify();
                        }
                    }
                    chat::ChatEvent::Terminal { task_id, command } => {
                        if let Some(service) = view.service.clone() {
                            if view.window.terminal.is_none() {
                                view.window.terminal = Some(view.new_terminal_manager(service,window,cx));
                            }
                            if let Some(terminal) = &view.window.terminal {
                                terminal.update(cx, |terminal, cx| {
                                    terminal.set_context(&view.snapshot, Some(task_id.clone()), cx);
                                    terminal.open_command(task_id, command.as_deref(), cx);
                                });
                            }
                            view.window.selected = Some(task_id.clone());
                            view.window.sidebar = Sidebar::Terminal;
                            view.window.dock_current = None;
                            cx.notify();
                        } else {
                            view.window.error = Some("The experimental backend is not connected.".into());
                            cx.notify();
                        }
                    }
                    chat::ChatEvent::OpenTask(id) => {
                        if !view.hidden_task_ids.contains(id)
                            && rows(&view.snapshot, "tasks")
                                .iter()
                                .any(|task| field(task, "id") == *id)
                        {
                            view.window.selected = Some(id.clone());
                            view.window.sidebar = Sidebar::Chats;
                            view.window.draft_creation_open = false;
                            view.window.dock_current = None;
                            cx.notify();
                        }
                    }
                    chat::ChatEvent::DelegateTask(id) => {
                        view.open_chat_draft(None, window, cx);
                        if let Some(draft) = view.window.draft_creation.clone() {
                            let result =
                                draft.update(cx, |draft, cx| draft.set_parent_task(id, window, cx));
                            if let Err(error) = result {
                                draft.update(cx, |draft, cx| draft.set_error(Some(error), cx));
                            }
                        }
                    }
                    chat::ChatEvent::Settings(id) => {
                        view.window.selected = Some(id.clone());
                        view.window.sidebar = Sidebar::Settings;
                        view.window.dock_current = None;
                        cx.notify();
                    }
                });
            self.chat_subscriptions
                .insert(task_id.to_owned(), subscription);
            self.chat_panes
                .borrow_mut()
                .insert(task_id.to_owned(), pane.clone());
            // Compact snapshots omit message bodies. Even an idle parent
            // needs indexed child transcripts when its pane is first opened.
            self.queue_native_publication(PublicationChanges {
                message_tasks: HashSet::from([task_id.to_owned()]),
                ..Default::default()
            }, cx);
            pane
        });
        pane
    }
    fn render_chat_workspace(
        &mut self,
        sidebar: AnyElement,
        palette: design::Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let live_ids = if self.window.pending_draft_chats.is_empty() { Vec::new() } else { self.window.dock.read(cx).serialize(cx).ok().and_then(|layout| docking::DockWorkspace::saved_ids(&layout).ok()).unwrap_or_default() };
        if let Some((task_id, _)) = self.window.pending_draft_chats.iter().find(|(task_id, origin)| live_ids.contains(origin) && rows(&self.snapshot, "tasks").iter().any(|task| field(task, "id") == **task_id)) {
            self.window.selected = Some(task_id.clone());
            self.window.dock_current = None;
        }
        let hidden_selection = self.window.selected
            .as_ref()
            .filter(|task_id| self.hidden_task_ids.contains(*task_id))
            .cloned();
        if let Some(hidden_selection) = hidden_selection {
            self.window.selected = None;
            let hidden_chat_id = format!("chat:{hidden_selection}");
            if self.window.dock_current.as_deref() == Some(hidden_chat_id.as_str()) {
                self.window.dock_current = None;
            }
        }
        if let Some(task)=self.window.selected.clone() {if self.focus_pane_owner(&format!("chat:{task}"),cx) {self.window.selected=None;self.window.dock_current=None;}}
        if let (Some(task_id), Some(service)) = (self.window.selected.clone(), self.service.clone()) {
            let pane = self.ensure_chat_pane(&task_id, service, window, cx);
            let stable_id = format!("chat:{task_id}");
            if self.window.dock_current.as_ref() != Some(&stable_id)
                && !self.window.dock_current.as_deref().is_some_and(|id| git_workspace::task_id(id).is_some() || neovim_workspace::parse_id(id).is_some() || neovim_workspace::parse_files_id(id).is_some()) {
                let weak = cx.weak_entity();
                let selected_id = task_id.clone();
                let voice_pane = pane.downgrade();
                let lifecycle: docking::LifecycleHook = Rc::new(move |event, window, cx| {
                    if let docking::PaneLifecycle::Visible(visible) = event {
                        activity_effects::set_pane_visible(&selected_id, visible, cx);
                    }
                    if matches!(event, docking::PaneLifecycle::Visible(false)) {
                        let _ = voice_pane.update(cx, |pane, cx| pane.pause_voice(cx));
                    } else if matches!(event, docking::PaneLifecycle::Removed) {
                        let _ = voice_pane.update(cx, |pane, cx| pane.deactivate_voice(cx));
                    }
                    if matches!(event, docking::PaneLifecycle::Active(true)) {
                        let weak = weak.clone();
                        let selected_id = selected_id.clone();
                        let handle = window.window_handle();
                        cx.defer(move |cx| {
                            let _ = handle.update(cx, |_, window, cx| weak.update(cx, |desktop, cx| {
                                let key = format!("chat:{selected_id}");
                                let _ = desktop.with_workspace_for_pane_in(&key, window, cx, |desktop, _, cx| {
                                    desktop.window.sidebar = Sidebar::Chats;
                                    desktop.window.selected = Some(selected_id);
                                    desktop.window.dock_current = Some(key.clone());
                                    cx.notify();
                                });
                            }));
                        });
                    }
                });
                let title = rows(&self.snapshot, "tasks")
                    .iter()
                    .find(|task| field(task, "id") == task_id)
                    .map(|task| field(task, "title"))
                    .unwrap_or_else(|| "Chat".into());
                let focus = pane.focus_handle(cx);
                self.window.dock.update(cx, |dock, cx| {
                    if !dock.focus(&stable_id, window, cx) {
                        let _ = dock.add(
                            docking::PaneSpec {
                                id: stable_id.clone(),
                                title: title.into(),
                                content: pane.into(),
                                focus,
                                lifecycle: Some(lifecycle),
                                closable: true,
                            },
                            gpui_kit::component::dock::DockPlacement::Center,
                            None,
                            window,
                            cx,
                        );
                        dock.focus(&stable_id, window, cx);
                    }
                    dock.set_shown(true, window, cx);
                });
                if let Some(origin) = self.window.pending_draft_chats.remove(&task_id) {
                    self.window.pending_empty_session = Some((origin, task_id.clone()));
                }
                if self.window.pending_empty_session.as_ref().is_some_and(|(_, requested)| requested == &task_id) {
                    if let Some((origin, _)) = self.window.pending_empty_session.take() {
                        if self.window.dock.update(cx, |dock, cx| dock.replace_pane(&origin, &stable_id, window, cx)) {
                            self.draft_panes.borrow_mut().remove(&origin);
                            self.draft_subscriptions.remove(&origin);
                        } else { self.window.error = Some("Could not place this chat in the selected pane. The chat remains open.".into()); }
                    }
                }
                self.window.dock_current = Some(stable_id);
            }
        }
        for pane in self.chat_panes.borrow().values() {
            pane.update(cx, |pane, cx| pane.set_composed_palette(palette, cx));
        }
        let mut content = div().flex_1().h_full().min_w_0();
        if !self.window.dock.read(cx).has_panes() {
            content = content.bg(self.workspace_route_background(palette, cx)).child(self.window.dock.clone());
        } else {
            content = content.child(self.window.dock.clone());
        }
        let workspace = self.sidebar_split(sidebar, content.into_any_element(), palette, window, cx);
        // Each non-overlapping pane and the sidebar own their single surface
        // fill. A second workspace fill here would compound the glass alpha.
        div()
            .size_full()
            .flex()
            .text_color(rgb(palette.ink))
            .font_weight(FontWeight(
                self.snapshot["settings"]["interfaceFontWeight"]
                    .as_u64()
                    .unwrap_or(400)
                    .clamp(300, 700) as f32,
            ))
            .child(workspace)
    }
}

impl Desktop {
    fn refresh_dock_focus_chrome(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.is_window_active() {
            native_pane_highlight::clear(window);
        }
        self.window.dock.update(cx, |dock, cx| dock.refresh_activity(cx));
        cx.notify();
        window.refresh();
    }

    fn refresh_wallpaper(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let surface = self.snapshot["settings"]["windowSurface"].as_str().unwrap_or("opaque");
        let enabled = !omarchy_mode::enabled() && wallpaper_backdrop::needed(true, surface);
        self.wallpaper_backdrop.update(cx, |backdrop, cx| backdrop.refresh(window, enabled, cx));
        if wallpaper_theme::mode().uses_wallpaper() {
            self.wallpaper_accent.update(cx, |sampler, cx| sampler.refresh(window, cx));
        }
    }
    fn invalidate_surface_blends(&mut self, cx: &mut Context<Self>) {
        gpui_kit::component::resizable::set_separator_blend_mode(crate::surface_blend::separator_mode());
        for pane in self.chat_panes.borrow().values() { pane.update(cx, |_, cx| cx.notify()); }
        for pane in self.window.terminal_panes.values() { pane.update(cx, |_, cx| cx.notify()); }
        if let Some(pane) = &self.window.terminal { pane.update(cx, |_, cx| cx.notify()); }
        if let Some(pane) = &self.browser { pane.update(cx, |_, cx| cx.notify()); }
        self.window.dock.update(cx, |dock, cx| {
            dock.refresh_activity(cx);
            cx.notify();
        });
        cx.notify();
    }

    fn render_surface(&mut self, palette: design::Palette, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.hydrate_startup_drafts(window, cx);
        for id in std::mem::take(&mut self.window.removed_pane_ids) {
            self.window.dock.update(cx, |dock, cx| {
                dock.remove(&id, window, cx);
            });
        }

        if self.close_pending && !self.preferences_busy {
            self.request_close(window, cx);
        }
        if !self.closing {
            self.restore_preferences(window, cx);
            self.apply_saved_sidebar_width(window, cx);
            // A live resize or sidebar motion owns the width; the release path
            // persists it. Never queue a save per-frame from this check.
            let sidebar_width_owned = self.window.sidebar_resize.read(cx).is_resizing()
                || self.window.sidebar_motion.active();
            if !sidebar_width_owned
                && !self.preferences_busy
                && !self.preferences_dirty
                && self.preferences.as_ref().is_some_and(|preferences| {
                    preferences.data.appearance.warm_paper != (self.native_theme_preset == "reference")
                        || preferences.data.appearance.last_route.as_deref()
                            != Self::palette_routes()
                                .into_iter()
                                .find(|(_, _, surface)| *surface == self.window.sidebar)
                                .map(|(id, _, _)| id)
                        || preferences
                            .data
                            .appearance
                            .sidebar_width
                            .is_some_and(|width| (self.current_sidebar_width(cx) - width).abs() >= 0.5)
                }) {
                self.queue_preferences_save(cx);
            }
        }
        let font_ratio = self.snapshot["settings"]["interfaceFontSize"]
            .as_f64()
            .unwrap_or(14.)
            .clamp(8., 32.) as f32
            / 14.;
        let font_ratio_bits = font_ratio.to_bits();
        let ready = self.service.is_some()
            && self.preferences.is_some()
            && !self.window.preferences_restore
            && !self.window.preferences_restoring
            && !self.closing;
        let empty_busy = self.window.busy || self.window.empty_terminal_pending || !ready;
        let dock_id = self.window.dock.entity_id();
        let dock_layout_generation = self.window.dock_layout_generation;
        let empty_presentation_sync = workspace_windows::DockEmptyPresentationSync {
            dock_id,
            layout_generation: dock_layout_generation,
            palette,
            font_ratio_bits,
            busy: empty_busy,
            ready,
        };
        if self.window.dock_empty_presentation_sync != Some(empty_presentation_sync) {
            self.window.dock.update(cx, |dock, cx| {
                dock.set_empty_presentation(
                    palette,
                    font_ratio,
                    empty_busy,
                    ready,
                    cx,
                )
            });
            self.window.dock_empty_presentation_sync = Some(empty_presentation_sync);
        }
        let empty_sessions_sync = workspace_windows::DockEmptySessionsSync {
            dock_id,
            layout_generation: dock_layout_generation,
            sessions_generation: self.empty_sessions_generation,
        };
        if self.window.dock_empty_sessions_sync != Some(empty_sessions_sync) {
            self.window.dock.update(cx, |dock, cx| dock.set_empty_sessions(&self.empty_sessions, cx));
            self.window.dock_empty_sessions_sync = Some(empty_sessions_sync);
        }
        if self.closing {
            return div()
                .size_full()
                .bg(self.workspace_route_background(palette, cx))
                .child("Closing native surfaces…");
        }
        if let Some(browser) = &self.browser {
            let browser_sync = BrowserAppearanceSync {
                browser_id: browser.entity_id(),
                palette,
                font_ratio_bits,
            };
            if self.browser_appearance_sync != Some(browser_sync) {
                browser.update(cx, |browser, cx| {
                    browser.set_appearance(palette, font_ratio, cx);
                });
                self.browser_appearance_sync = Some(browser_sync);
            }
        }
        if self.window.mail.is_some() && self.window.mail_context_task != self.window.selected {
            let selected = self.window.selected.clone();
            self.window.mail.as_ref().unwrap().update(cx, |mail, cx| {
                mail.set_context(&self.snapshot, selected.clone(), cx)
            });
            self.window.mail_context_task = selected;
        }
        // Retained split panes keep receiving state even when another route is active.
        if self.window.git_panes_revision != self.revision {
            for (id, pane) in &self.window.git_panes {
                if let Some(task) = git_workspace::task_id(id) {
                    pane.update(cx, |pane, cx| pane.set_context(&self.snapshot, task, cx));
                }
            }
            self.window.git_panes_revision = self.revision.clone();
        }
        let context = (self.revision.clone(), self.window.selected.clone());
        if let Some(pane) = &self.window.git {
            if self.window.git_context.as_ref() != Some(&context) {
                pane.update(cx, |pane, cx| {
                    pane.set_context(
                        &self.snapshot,
                        self.window.selected.as_deref().unwrap_or_default(),
                        cx,
                    )
                });
                self.window.git_context = Some(context.clone());
            }
        }
        if let Some(pane) = &self.window.subagents {
            if self.window.subagents_context.as_ref() != Some(&context) {
                let task = self.window.selected.as_deref().unwrap_or_default();
                pane.update(cx, |pane, cx| {
                    if let (Some(items), Some(transcripts)) = (
                        self.collaboration_records.get(task),
                        self.collaboration_transcripts.get(task),
                    ) {
                        pane.set_prepared_context(self.snapshot.clone(), task, items.clone(), transcripts.clone(), cx);
                    } else { pane.set_context(self.snapshot.clone(), task, cx); }
                });
                self.window.subagents_context = Some(context.clone());
            }
        }
        if let Some(pane) = &self.window.terminal {
            if self.window.terminal_context.as_ref() != Some(&context) {
                pane.update(cx, |pane, cx| {
                    pane.set_context(&self.snapshot, self.window.selected.clone(), cx)
                });
                self.window.terminal_context = Some(context);
            }
        }
        if let Some(pane) = &self.window.archives {
            if self.window.archives_revision != self.revision {
                pane.update(cx, |pane, cx| pane.set_snapshot(&self.snapshot, cx));
                self.window.archives_revision = self.revision.clone();
            }
        }
        if let Some(pane) = &self.window.agent_editor {
            if self.window.agent_editor_revision != self.revision {
                pane.update(cx, |pane, cx| pane.set_snapshot(&self.snapshot, window, cx));
                self.window.agent_editor_revision = self.revision.clone();
            }
        }
        if let Some(pane) = &self.window.sites {
            let context = (self.revision.clone(), self.window.selected.clone());
            if self.window.sites_context.as_ref() != Some(&context) {
                pane.update(cx, |pane, cx| pane.set_snapshot(&self.snapshot, self.window.selected.clone(), cx));
                self.window.sites_context = Some(context);
            }
        }
        if let Some(pane) = &self.window.schedules {
            if self.window.schedules_revision != self.revision {
                pane.update(cx, |pane, cx| pane.set_snapshot(&self.snapshot, cx));
                self.window.schedules_revision = self.revision.clone();
            }
        }
        if let Some(pane) = &self.window.usage {
            if self.window.usage_revision != self.revision {
                pane.update(cx, |pane, cx| pane.set_snapshot(&self.snapshot, cx));
                self.window.usage_revision = self.revision.clone();
            }
        }
        self.ensure_sidebar_usage(window, cx);
        // Observe communications from the first snapshot, even before Activity opens.
        // Its viewing clock advances only when endpoints paint in the foreground.
        let overview = self.ensure_activity_overview(window, cx);
        let overview_id = overview.entity_id();
        let overview_visible = self.window.activity_overview_open;
        let overview_plan = workspace_windows::ActivityOverviewSync::plan(
            self.window.activity_overview_sync.as_ref(),
            overview_id,
            &self.snapshot,
            palette,
            overview_visible,
        );
        if overview_plan.sync_snapshot || overview_plan.sync_visible {
            overview.update(cx, |overview, cx| {
                if overview_plan.sync_snapshot {
                    overview.set_snapshot(self.snapshot.clone(), palette, cx);
                }
                if overview_plan.sync_visible {
                    overview.set_visible(overview_visible, window, cx);
                }
            });
            self.window.activity_overview_sync = Some(workspace_windows::ActivityOverviewSync::new(
                overview_id,
                &self.snapshot,
                palette,
                overview_visible,
            ));
        }
        let sidebar_snapshot_changed = self.window.sidebar_usage_snapshot
            .as_ref()
            .is_none_or(|snapshot| !Rc::ptr_eq(snapshot, &self.snapshot))
            || self.window.sidebar_usage_revision != self.revision;
        if sidebar_snapshot_changed {
            if let Some(widget) = &self.window.sidebar_usage {
                widget.update(cx, |widget, cx| {
                    widget.set_snapshot_shared(self.snapshot.clone(), self.revision.as_deref(), cx)
                });
                let retired_snapshot = self.window.sidebar_usage_snapshot.replace(self.snapshot.clone());
                self.window.sidebar_usage_revision = self.revision.clone();
                if let Some(snapshot) = retired_snapshot {
                    retire_snapshot(snapshot, cx);
                }
            }
        }
        let presentation = self.sidebar_presentation(cx);
        let sidebar_drawn = (!self.sidebar_is_hidden() || self.window.sidebar_motion.active())
            && presentation != SidebarPresentation::Hidden;
        let compact_sidebar = self.window.sidebar_collapsed || (self.sidebar_is_hidden() && self.window.sidebar_motion_compact) || presentation == SidebarPresentation::Rail;
        pane_blur_regions::sidebar_kind(if !sidebar_drawn { None } else if compact_sidebar { Some("sidebar:compact:") } else { Some("sidebar:expanded:") }, window);
        let (agents, tasks): (Vec<&Value>, Vec<&Value>) = if sidebar_drawn {
            (
                self.snapshot["agents"].as_array().map_or_else(Vec::new, |agents| {
                    agents.iter().filter(|a| a["internal"] != true).collect()
                }),
                self.snapshot["tasks"].as_array().map_or_else(Vec::new, |tasks| {
                    tasks.iter().filter(|t| t["archived"] != true).collect()
                }),
            )
        } else {
            (Vec::new(), Vec::new())
        };
        shell::set_task_markers_visible(
            (!self.sidebar_is_hidden() || self.window.sidebar_motion.active())
                && !self.window.sidebar_collapsed && !(self.sidebar_is_hidden() && self.window.sidebar_motion_compact)
                && !matches!(presentation, SidebarPresentation::Rail | SidebarPresentation::Hidden)
                && !self.window.preferences_open && !session_lock::locked(cx) && !self.closing, self.window.sidebar_view, cx);
        let sidebar = if (self.sidebar_is_hidden() && !self.window.sidebar_motion.active()) || presentation == SidebarPresentation::Hidden { div().into_any_element() } else if self.window.sidebar_collapsed || (self.sidebar_is_hidden() && self.window.sidebar_motion_compact) || presentation == SidebarPresentation::Rail {
            self.render_compact_sidebar(&agents, &tasks, palette, window, cx)
        } else { self.render_sidebar(&agents, &tasks, palette, window, cx) };
        let sidebar = div()
            .id("native-preferences-sidebar")
            .debug_selector(|| "native-preferences-sidebar".into())
            .track_focus(&self.window.sidebar_focus)
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .h_full()
            .child(sidebar);
        let sidebar = sidebar.into_any_element();
        if let Some(view) = self.window.dashboard.clone() {
            shell::set_task_markers_visible(false, self.window.sidebar_view, cx);
            let content = self.dashboard_surface(view, palette, cx);
            let workspace = self.sidebar_split(sidebar, content, palette, window, cx);
            return div().size_full().flex().text_color(rgb(palette.ink)).child(workspace);
        }
        if self.window.activity_grid.is_some() {
            let content = self.render_activity_grid(palette, window, cx);
            let workspace = self.sidebar_split(sidebar, content, palette, window, cx);
            return div().size_full().flex().text_color(rgb(palette.ink)).child(workspace);
        }
        if self.window.activity_overview_open {
            shell::set_task_markers_visible(false, self.window.sidebar_view, cx);
            let spacing = design::tern_spacing(&self.snapshot["settings"]);
            let tern = design::tile_theme() == monitter_lib::experimental_desktop::NativeTileTheme::Tern;
            let inset = px(spacing.gutter + if tern { spacing.outer_padding() } else { 0. });
            let surface = div().size_full().min_h_0().p(inset)
                .when(tern, |surface| surface.pt(px(spacing.gutter))).child(
                div().id("activity-overview-pane")
                    .debug_selector(|| "activity-overview-pane".into())
                    .size_full().min_h_0().rounded(px(8.))
                    .border_1().border_color(design::tile_border_color(palette))
                    .bg(crate::surface_blend::tinted_pane_background(palette.paper, palette.dark, 0.15))
                    .overflow_hidden().child(overview),
            );
            let content = div().flex_1().min_w_0().h_full().child(surface);
            let workspace = self.sidebar_split(sidebar, content.into_any_element(), palette, window, cx);
            return div().size_full().flex().text_color(rgb(palette.ink))
                .child(workspace);
        }
        if self.startup_pending {
            self.prepare_cached_startup_workspace(window, cx);
            let mut content = div().flex_1().h_full().min_w_0().relative();
            if self.startup_cached_dock_ready {
                for pane in self.chat_panes.borrow().values() {
                    pane.update(cx, |pane, cx| pane.set_composed_palette(palette, cx));
                }
                content = content.child(self.window.dock.clone());
            } else {
                // Only the bounded slow/error fallback can show this surface.
                // The normal launch reveals the real retained dock directly.
                content = content.child(div().size_full().flex().items_center().justify_center()
                    .text_color(rgb(palette.muted)).text_sm().child("Connecting to Monitter…"));
            }
            if let Some(error) = self.window.error.as_deref()
                .and_then(chat::connection_recovery::visible_error).map(str::to_owned) {
                content = content.child(div().absolute().bottom_4().left_4().p_3().text_sm().child(error));
            }
            let workspace = self.sidebar_split(sidebar, content.into_any_element(), palette, window, cx);
            // Match the live workspace root exactly: tile/sidebar surfaces
            // own their single fills, including translucent appearance.
            return div().size_full().flex().text_color(rgb(palette.ink))
                .font_weight(FontWeight(self.snapshot["settings"]["interfaceFontWeight"]
                    .as_u64().unwrap_or(400).clamp(300, 700) as f32))
                .child(workspace);
        }
        if self.window.sidebar == Sidebar::Archived {
            self.ensure_archives(window, cx);
            let mut content = div().flex_1().h_full().min_w_0();
            if let Some(pane) = self.window.archives.clone() {
                if self.window.archives_revision != self.revision {
                    pane.update(cx, |pane, cx| pane.set_snapshot(&self.snapshot, cx));
                    self.window.archives_revision = self.revision.clone();
                }
                content = content.child(self.auxiliary_dock(
                    Sidebar::Archived,
                    "Archives",
                    pane.into(),
                    window,
                    cx,
                ));
            } else {
                content = content.child("Opening private archived chats…");
            }
            return div()
                .size_full()
                .flex()
                .bg(self.workspace_route_background(palette, cx))
                .text_color(rgb(palette.ink))
                .font_weight(FontWeight(
                    self.snapshot["settings"]["interfaceFontWeight"]
                        .as_u64()
                        .unwrap_or(400)
                        .clamp(300, 700) as f32,
                ))
                .child(self.sidebar_split(sidebar, content.into_any_element(), palette, window, cx));
        }
        if self.window.sidebar == Sidebar::Git {
            if self.window.git.is_none() {
                if let Some(service) = self.service.clone() {
                    self.window.git =
                        Some(cx.new(|cx| git::GitPane::new(service, &self.snapshot, window, cx)));
                }
            }
            let mut content = div().flex_1().h_full().min_w_0();
            if let Some(pane) = &self.window.git {
                let context = (self.revision.clone(), self.window.selected.clone());
                if self.window.git_context.as_ref() != Some(&context) {
                    pane.update(cx, |pane, cx| {
                        pane.set_context(
                            &self.snapshot,
                            self.window.selected.as_deref().unwrap_or_default(),
                            cx,
                        )
                    });
                    self.window.git_context = Some(context);
                }
                content = content.child(self.auxiliary_dock(
                    Sidebar::Git,
                    "Repository",
                    pane.clone().into(),
                    window,
                    cx,
                ));
            } else {
                content = content.child("Opening repository view…");
            }
            return div()
                .size_full()
                .flex()
                .bg(self.workspace_route_background(palette, cx))
                .text_color(rgb(palette.ink))
                .font_weight(FontWeight(
                    self.snapshot["settings"]["interfaceFontWeight"]
                        .as_u64()
                        .unwrap_or(400)
                        .clamp(300, 700) as f32,
                ))
                .child(self.sidebar_split(sidebar, content.into_any_element(), palette, window, cx));
        }
        if self.window.sidebar == Sidebar::Subagents {
            if self.window.subagents.is_none() {
                if let Some(service) = self.service.clone() {
                    self.window.subagents = Some(cx.new(|cx| {
                        collaboration::SubagentPane::new(service, self.snapshot.clone(), window, cx)
                    }));
                }
            }
            let mut content = div().flex_1().h_full().min_w_0();
            if let Some(pane) = &self.window.subagents {
                let context = (self.revision.clone(), self.window.selected.clone());
                if self.window.subagents_context.as_ref() != Some(&context) {
                    pane.update(cx, |pane, cx| {
                        let task = self.window.selected.as_deref().unwrap_or_default();
                        if let (Some(items), Some(transcripts)) = (
                            self.collaboration_records.get(task),
                            self.collaboration_transcripts.get(task),
                        ) {
                            pane.set_prepared_context(self.snapshot.clone(), task, items.clone(), transcripts.clone(), cx);
                        } else { pane.set_context(self.snapshot.clone(), task, cx); }
                    });
                    self.window.subagents_context = Some(context);
                }
                content = content.child(self.auxiliary_dock(
                    Sidebar::Subagents,
                    "Subagents",
                    pane.clone().into(),
                    window,
                    cx,
                ));
            } else {
                content = content.child("Opening collaboration service…");
            }
            return div()
                .size_full()
                .flex()
                .bg(self.workspace_route_background(palette, cx))
                .text_color(rgb(palette.ink))
                .font_weight(FontWeight(
                    self.snapshot["settings"]["interfaceFontWeight"]
                        .as_u64()
                        .unwrap_or(400)
                        .clamp(300, 700) as f32,
                ))
                .child(self.sidebar_split(sidebar, content.into_any_element(), palette, window, cx));
        }
        if self.window.sidebar == Sidebar::Agents {
            if self.window.agent_editor.is_none() {
                if let Some(service) = self.service.clone() {
                    self.window.agent_editor = Some(cx.new(|cx| {
                        agents::AgentHostPane::new(
                            service,
                            self.snapshot.as_ref().clone(),
                            window,
                            cx,
                        )
                    }));
                }
            }
            let mut content = div().flex_1().h_full().min_w_0();
            if let Some(editor) = &self.window.agent_editor {
                if self.window.agent_editor_revision != self.revision {
                    editor.update(cx, |editor, cx| {
                        editor.set_snapshot(&self.snapshot, window, cx)
                    });
                    self.window.agent_editor_revision = self.revision.clone();
                }
                content = content.child(self.auxiliary_dock(
                    Sidebar::Agents,
                    "Agents",
                    editor.clone().into(),
                    window,
                    cx,
                ));
            } else {
                content = content.child("Opening agent settings…");
            }
            return div()
                .size_full()
                .flex()
                .bg(self.workspace_route_background(palette, cx))
                .text_color(rgb(palette.ink))
                .font_weight(FontWeight(
                    self.snapshot["settings"]["interfaceFontWeight"]
                        .as_u64()
                        .unwrap_or(400)
                        .clamp(300, 700) as f32,
                ))
                .child(self.sidebar_split(sidebar, content.into_any_element(), palette, window, cx));
        }
        if self.window.sidebar == Sidebar::Sites {
            if self.window.sites.is_none() {
                if let Some(service) = self.service.clone() {
                    self.window.sites = Some(cx.new(|cx| sites::SitesPane::new(service, &self.snapshot, self.window.selected.clone(), window, cx)));
                }
            }
            let mut content = div().flex_1().h_full().min_w_0();
            if let Some(pane) = &self.window.sites {
                content = content.child(self.auxiliary_dock(Sidebar::Sites, "Sites", pane.clone().into(), window, cx));
            } else {
                content = content.child("Opening Sites…");
            }
            return div().size_full().flex()
                .bg(self.workspace_route_background(palette, cx))
                .text_color(rgb(palette.ink))
                .child(self.sidebar_split(sidebar, content.into_any_element(), palette, window, cx));
        }
        if self.window.sidebar == Sidebar::Schedules {
            if self.window.schedules.is_none() {
                if let Some(service) = self.service.clone() {
                    self.window.schedules = Some(cx.new(|cx| {
                        schedules::SchedulePane::new(service, &self.snapshot, window, cx)
                    }));
                }
            }
            let mut content = div().flex_1().h_full().min_w_0();
            if let Some(usage) = &self.window.schedules {
                if self.window.schedules_revision != self.revision {
                    usage.update(cx, |usage, cx| usage.set_snapshot(&self.snapshot, cx));
                    self.window.schedules_revision = self.revision.clone();
                }
                content = content.child(self.auxiliary_dock(
                    Sidebar::Schedules,
                    "Schedules",
                    usage.clone().into(),
                    window,
                    cx,
                ));
            } else {
                content = content.child("Opening schedules…");
            }
            return div()
                .size_full()
                .flex()
                .bg(self.workspace_route_background(palette, cx))
                .text_color(rgb(palette.ink))
                .font_weight(FontWeight(
                    self.snapshot["settings"]["interfaceFontWeight"]
                        .as_u64()
                        .unwrap_or(400)
                        .clamp(300, 700) as f32,
                ))
                .child(self.sidebar_split(sidebar, content.into_any_element(), palette, window, cx));
        }
        if self.window.sidebar == Sidebar::Usage {
            if self.window.usage.is_none() {
                if let Some(service) = self.service.clone() {
                    self.window.usage = Some(
                        cx.new(|cx| usage::UsagePane::new(service, &self.snapshot, window, cx)),
                    );
                }
            }
            let mut content = div().flex_1().h_full().min_w_0();
            if let Some(usage) = &self.window.usage {
                if self.window.usage_revision != self.revision {
                    usage.update(cx, |usage, cx| usage.set_snapshot(&self.snapshot, cx));
                    self.window.usage_revision = self.revision.clone();
                }
                content = content.child(self.auxiliary_dock(
                    Sidebar::Usage,
                    "Usage",
                    usage.clone().into(),
                    window,
                    cx,
                ));
            } else {
                content = content.child("Opening usage service…");
            }
            return div()
                .size_full()
                .flex()
                .bg(self.workspace_route_background(palette, cx))
                .text_color(rgb(palette.ink))
                .font_weight(FontWeight(
                    self.snapshot["settings"]["interfaceFontWeight"]
                        .as_u64()
                        .unwrap_or(400)
                        .clamp(300, 700) as f32,
                ))
                .child(self.sidebar_split(sidebar, content.into_any_element(), palette, window, cx));
        }
        if self.window.sidebar == Sidebar::Terminal {
            if self.window.dock_current
                .as_deref()
                .is_some_and(|key| key.starts_with("terminal:"))
            {
                let content = div()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .child(self.window.dock.clone())
                    .into_any_element();
                return div()
                    .size_full()
                    .flex()
                    .bg(self.workspace_route_background(palette, cx))
                    .text_color(rgb(palette.ink))
                    .child(self.sidebar_split(sidebar, content, palette, window, cx));
            }
            if self.window.terminal.is_none() {
                if let Some(service) = self.service.clone() {
                    self.window.terminal = Some(self.new_terminal_manager(service,window,cx));
                }
            }
            let mut content = div().flex_1().h_full().min_w_0();
            if let Some(terminal) = &self.window.terminal {
                let context = (self.revision.clone(), self.window.selected.clone());
                if self.window.terminal_context.as_ref() != Some(&context) {
                    terminal.update(cx, |terminal, cx| {
                        terminal.set_context(&self.snapshot, self.window.selected.clone(), cx)
                    });
                    self.window.terminal_context = Some(context);
                }
                content = content.child(self.auxiliary_dock(
                    Sidebar::Terminal,
                    "Terminal",
                    terminal.clone().into(),
                    window,
                    cx,
                ));
            } else {
                content = content.child("Opening terminal service…");
            }
            return div()
                .size_full()
                .flex()
                .bg(self.workspace_route_background(palette, cx))
                .text_color(rgb(palette.ink))
                .font_weight(FontWeight(
                    self.snapshot["settings"]["interfaceFontWeight"]
                        .as_u64()
                        .unwrap_or(400)
                        .clamp(300, 700) as f32,
                ))
                .child(self.sidebar_split(sidebar, content.into_any_element(), palette, window, cx));
        }
        if self.window.sidebar == Sidebar::Channels {
            if self.window.channels.is_none() {
                if let Some(service) = self.service.clone() {
                    let channels = cx.new(|cx| ChannelPane::new(service, window, cx));
                    self.window.channel_subscription =
                        Some(cx.subscribe_workspace(&channels, window, |view, _, event, _, cx| match event {
                            channels::ChannelEvent::Refresh => view.refresh(cx),
                            channels::ChannelEvent::HistoryPage {
                                channel,
                                before,
                                page,
                            } => view.accept_channel_page(
                                channel,
                                before.as_deref(),
                                page.clone(),
                                cx,
                            ),
                        }));
                    self.window.channels = Some(channels);
                }
            }
            let mut content = div().flex_1().h_full().min_w_0();
            if let Some(channels) = &self.window.channels {
                if self.window.channels_revision != self.revision {
                    channels.update(cx, |channels, cx| {
                        channels.sync(
                            self.snapshot.clone(),
                            self.revision.as_deref().unwrap_or_default(),
                            false,
                            &[],
                            &self.window.channel_cursors,
                            cx,
                        )
                    });
                    self.window.channels_revision = self.revision.clone();
                }
                content = content.child(self.auxiliary_dock(
                    Sidebar::Channels,
                    "Channels",
                    channels.clone().into(),
                    window,
                    cx,
                ));
            } else {
                content = content.child("Opening channel service…");
            }
            return div()
                .size_full()
                .flex()
                .bg(self.workspace_route_background(palette, cx))
                .text_color(rgb(palette.ink))
                .font_weight(FontWeight(
                    self.snapshot["settings"]["interfaceFontWeight"]
                        .as_u64()
                        .unwrap_or(400)
                        .clamp(300, 700) as f32,
                ))
                .child(self.sidebar_split(sidebar, content.into_any_element(), palette, window, cx));
        }
        if self.window.sidebar == Sidebar::Mail {
            if self.window.mail.is_none() {
                if let Some(service) = self.service.clone() {
                    let mail = cx.new(|cx| MailPane::new(service, window, cx));
                    mail.update(cx, |mail, cx| {
                        mail.set_context(&self.snapshot, self.window.selected.clone(), cx)
                    });
                    self.window.mail_context_task = self.window.selected.clone();
                    self.window.mail = Some(mail);
                }
            }
            let mut content = div().flex_1().h_full().min_w_0();
            if let Some(mail) = &self.window.mail {
                content = content.child(self.auxiliary_dock(
                    Sidebar::Mail,
                    "Mail",
                    mail.clone().into(),
                    window,
                    cx,
                ));
            } else {
                content = content.child("Opening native mail service…");
            }
            return div()
                .size_full()
                .flex()
                .bg(self.workspace_route_background(palette, cx))
                .text_color(rgb(palette.ink))
                .font_weight(FontWeight(
                    self.snapshot["settings"]["interfaceFontWeight"]
                        .as_u64()
                        .unwrap_or(400)
                        .clamp(300, 700) as f32,
                ))
                .child(self.sidebar_split(sidebar, content.into_any_element(), palette, window, cx));
        }
        // Older preferences may still restore the former Projects surface.
        if self.window.sidebar == Sidebar::Projects && !self.startup_pending && !self.closing && !session_lock::locked(cx) {
            self.window.sidebar = Sidebar::Chats;
            self.palette_projects(window, cx);
        }
        if self.window.sidebar == Sidebar::Settings {
            self.window.dock
                .update(cx, |dock, cx| dock.set_shown(false, window, cx));
            let settings_content = div()
                .flex_1()
                .h_full()
                .min_w_0()
                .child(self.render_settings(window, cx))
                .into_any_element();
            return div()
                .size_full()
                .flex()
                .bg(self.workspace_route_background(palette, cx))
                .text_color(rgb(palette.ink))
                .font_weight(FontWeight(
                    self.snapshot["settings"]["interfaceFontWeight"]
                        .as_u64()
                        .unwrap_or(400)
                        .clamp(300, 700) as f32,
                ))
                .child(self.sidebar_split(sidebar, settings_content, palette, window, cx));
        }
        if self.window.sidebar == Sidebar::Browser {
            if self.browser.is_none() {
                self.ensure_browser(window, cx);
            }
            if self.preferences.is_some()
                && !self.window.preferences_restore
                && !self.window.preferences_restoring
                && !self.window.dock_current
                    .as_deref()
                    .is_some_and(|id| id.starts_with("browser:"))
            {
                if let Err(error) = self.open_selected_browser(window, cx) {
                    self.window.error = Some(error);
                }
            }
            let content = div().flex_1().h_full().min_w_0().child(self.window.dock.clone());
            return div()
                .size_full()
                .flex()
                .bg(self.workspace_route_background(palette, cx))
                .text_color(rgb(palette.ink))
                .font_weight(FontWeight(
                    self.snapshot["settings"]["interfaceFontWeight"]
                        .as_u64()
                        .unwrap_or(400)
                        .clamp(300, 700) as f32,
                ))
                .child(self.sidebar_split(sidebar, content.into_any_element(), palette, window, cx));
        }
        self.render_chat_workspace(sidebar, palette, window, cx)
    }
}
impl Render for Desktop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.startup_pending && self.pairing_host.is_none() {
            if let Some(service) = self.service.clone() {
                self.pairing_host = Some(cx.new(|cx| pairing_host::PairingHost::new(service, window, cx)));
            }
        }
        self.ensure_workspace_window_registry(window, cx);
        self.restore_workspace_window_hosts(window,cx);
        self.process_workspace_window_intent(window,cx);
        if !self.removed_dock_ids.is_empty() {
            let ids=std::mem::take(&mut self.removed_dock_ids);
            self.window.removed_pane_ids.extend(ids.iter().cloned());
            for view in self.parked_window_views.values_mut().chain(self.workspace_view_cache.values_mut()) {view.removed_pane_ids.extend(ids.iter().cloned());}
        }
        self.sync_workspace_projection(cx);
        self.process_browser_requests(window, cx);
        if let Some(enabled) = self.pending_auto_size_panes.take() {
            self.window.dock.update(cx, |dock, cx| dock.set_auto_size_panes(enabled, window, cx));
        }
        // Begin before any child renders: NativePanel records highlight
        // candidates during render, before deferred paint callbacks run.
        native_pane_highlight::begin_frame(window);
        pane_blur_regions::begin_frame(window);
        if self.session_lock.read(cx).is_locked() {
            self.dismiss_dashboard(cx);
            native_pane_highlight::clear(window);
            pane_blur_regions::clear(window);
            native_popup_occlusion::clear(window);
            let palette=self.apply_native_theme(window,cx);
            if self.current_workspace_window!=*self.workspace_window_assignments.primary_window_id() {
                self.window.dock.update(cx,|dock,cx|dock.set_shown(false,window,cx));
                window.close_dialog(cx);native_popup_occlusion::clear(window);
                return div().size_full().flex().items_center().justify_center().bg(rgb(palette.paper)).child(
                    div().flex().flex_col().gap_3().child("Monitter is locked").child(
                        div().id("unlock-main-window").cursor_pointer().child("Unlock in main window").on_click(cx.workspace_listener(|desktop,_,_,cx|desktop.focus_primary_workspace_window(cx)))));
            }
            self.session_lock.update(cx,|lock,_|lock.set_palette(palette));
            if !self.session_lock.read(cx).is_initialized() {
                return div().size_full().flex().items_center().justify_center().bg(rgb(palette.paper))
                    .child(self.session_lock.clone());
            }
            self.window.dock.update(cx,|dock,cx|dock.set_shown(false,window,cx));
            let workspace = self.render_surface(palette, window, cx);
            return div().size_full().relative()
                .child(inert_workspace::InertWorkspace::new(workspace.into_any_element()))
                .child(div().absolute().inset_0().child(self.session_lock.clone()));
        }
        let palette = self.apply_native_theme(window, cx);
        agent_dashboard::publish(palette, cx);
        let font_catalog_revision = monitter_gpui_desktop::fonts::catalog_revision(cx);
        if self.markdown_typography_sync.as_ref().is_none_or(|synced| {
            !synced.matches(&self.snapshot, font_catalog_revision)
        }) {
            markdown_pane::sync_typography(&self.snapshot["settings"], cx);
            self.markdown_typography_sync = Some(MarkdownTypographySync {
                snapshot: workspace_windows::SnapshotToken::from_rc(&self.snapshot),
                font_catalog_revision,
            });
        }
        if self.window.neovim_sessions.is_empty() {
            self.window.neovim_theme_sync = None;
        } else if self.window.neovim_theme_sync.as_ref().is_none_or(|synced| {
            !synced.matches(
                &self.snapshot,
                palette,
                self.window.neovim_sessions.values().map(|session| session.entity_id()),
            )
        }) {
            for session in self.window.neovim_sessions.values() {
                session.update(cx, |session, cx| session.set_theme(palette, &self.snapshot["settings"], cx));
            }
            self.window.neovim_theme_sync = Some(workspace_windows::NeovimThemeSync::from_ids(
                &self.snapshot,
                palette,
                self.window.neovim_sessions.values().map(|session| session.entity_id()),
            ));
        }
        // Synchronize only when the surface setting changes. No wallpaper I/O per frame.
        let wallpaper_surface = self.snapshot["settings"]["windowSurface"].as_str().unwrap_or("opaque");
        let wallpaper_enabled = !omarchy_mode::enabled() && wallpaper_backdrop::needed(true, wallpaper_surface);
        if self.wallpaper_backdrop.read(cx).enabled() != wallpaper_enabled {
            self.wallpaper_backdrop.update(cx, |backdrop, cx| backdrop.refresh(window, wallpaper_enabled, cx));
        }
        window.set_rem_size(design::ui_scaled_px(16.));
        let new_scale = design::interface_scale();
        if self.window.sidebar_motion.active() && self.window.sidebar_resize.read(cx).is_resizing() {
            self.window.sidebar_motion.cancel();
            self.window.sidebar_resize_suppressed = false;
            self.window.sidebar_hidden = false;
        }
        let presentation = self.sidebar_presentation(cx);
        let resize_target = {
            let state = self.window.sidebar_resize.read(cx);
            // Rail/Hidden presentations clamp the rendered range only. Do not
            // normalize the stored width against that range (it would loop).
            if state.sizes().len() == 2 && !self.window.sidebar_resize_suppressed && !self.sidebar_is_hidden()
                && !matches!(presentation, SidebarPresentation::Rail | SidebarPresentation::Hidden) {
                let actual = state.sizes()[0] / design::ui_px(1., self.window.sidebar_scale);
                sidebar_resize_target(
                    actual,
                    self.window.sidebar_collapsed,
                    state.is_resizing(),
                    self.window.sidebar_scale,
                )
            } else {
                None
            }
        };
        if let Some(desired) = resize_target {
            self.window.sidebar_resize_suppressed = true;
            self.window.sidebar_resize.update(cx, |state, cx| {
                state.resize_panel_for_layout(0, design::ui_px(desired, self.window.sidebar_scale), window, cx)
            });
            self.window.sidebar_resize_suppressed = false;
        } else {
            self.fit_sidebar_to_window(presentation, window, cx);
        }
        if self.window.sidebar_scale != new_scale {
            self.finish_sidebar_motion(window, cx);
            self.window.dock.update(cx, |dock, cx| {
                dock.set_tab_appearance(&self.snapshot["settings"], new_scale, cx)
            });
            // Persist the splitter in design units, while measuring/hit testing
            // in the same scaled GPUI pixels as the rest of the native tree.
            if !self.window.sidebar_resize.read(cx).is_resizing() {
                let width = if self.sidebar_is_hidden() {0.} else if self.window.sidebar_collapsed { design::compact_sidebar_width_design(new_scale) } else { expanded_sidebar_width_for_scale(self.current_sidebar_width(cx),new_scale) };
                self.window.sidebar_scale = new_scale;
                if self.window.sidebar_resize.read(cx).sizes().len() == 2 {
                    self.window.sidebar_resize_suppressed = true;
                    self.window.sidebar_resize.update(cx, |state, cx| {
                        state.resize_panel_for_layout(0, design::ui_px(width, new_scale), window, cx);
                    });
                    self.window.sidebar_resize_suppressed = false;
                }
            }
        }
        let open = !self.closing
            && !self.close_pending
            && self.window.palette
                .as_ref()
                .is_some_and(|pane| pane.read(cx).is_open());
        if self.window.preferences_open || self.activity_visible() || open {
            native_pane_highlight::clear(window);
        }
        // Hidden native children must not enter the frame arena behind a modal.
        // Their entities and workspace layout remain retained for dismissal.
        let mut root = div()
            .size_full()
            .relative()
            .key_context(if self.snapshot["settings"]["shortcutMode"] == "vim" { "MonitterDesktop shortcutMode=vim" } else { "MonitterDesktop shortcutMode=standard" })
            .child(pointer_guard::PointerReleaseGuard)
            .capture_key_down(|event, window, cx| {
                if event.keystroke.key == "escape" && cx.stop_active_drag(window) {
                    cx.stop_propagation();
                }
            });
        if !omarchy_mode::enabled() && wallpaper_backdrop::needed(window.is_fullscreen(), self.snapshot["settings"]["windowSurface"].as_str().unwrap_or("opaque")) {
            if let Some(image) = self.wallpaper_backdrop.read(cx).image() {
                // This image is painted above AppKit's backdrop. Restore the
                // configured window tint above it across the entire window,
                // including workspace chrome and the spaces between panes.
                root = root.child(img(image).absolute().inset_0().size_full().object_fit(ObjectFit::Cover))
                    .child(div().absolute().inset_0().bg(design::surface_color(palette.paper)));
            } else {
                // Missing/unsupported wallpaper remains legible while loading or on failure.
                root = root.bg(rgb(palette.paper));
            }
        }
        if open {
            root = root.bg(design::surface_color(palette.paper));
            let palette = self.window.palette.as_ref().unwrap().clone();
            // Shares the palette's own clamp so short windows keep its footer.
            let (palette_top, _) = command_palette::palette_layout(window.viewport_size().height);
            root = root.child(
                div()
                    .id("native-palette-overlay")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .flex()
                    .items_start()
                    .justify_center()
                    .pt(palette_top)
                    .bg(rgba(0x00000080))
                    .child(palette),
            );
        } else {
            // Keep the workspace painted beneath ordered native backdrop filters.
            let surface = self.render_surface(palette, window, cx);
            if design::tile_theme() == monitter_lib::experimental_desktop::NativeTileTheme::Tern {
                // The sidebar and the workspace column share full window height.
                root = root.child(surface);
            } else {
                let tabs = self.render_workspace_tabs(palette, window, cx);
                let panes = div().flex_1().min_h_0().w_full().child(surface);
                let column = div().size_full().flex().flex_col();
                root = root.child(if workspace_bar_position::position() == workspace_bar_position::Position::Bottom {
                    column.child(panes).child(tabs)
                } else {
                    column.child(tabs).child(panes)
                });
            }
        }
        if !open && design::tile_theme() == monitter_lib::experimental_desktop::NativeTileTheme::Tern {
            root = root.child(self.render_anchored_sidebar_toggle(palette, window, cx));
        }
        if self.startup_pending && !self.startup_cached_dock_ready {
            root = div().size_full().relative().child(inert_workspace::InertWorkspace::new(root.into_any_element()));
        }
        if self.startup_pending && self.service.is_none() && self.window.error.is_some() {
            root = root.child(div().absolute().bottom_4().right_4().occlude()
                .child(Button::new("retry-startup-connection").label("Retry connection")
                    .on_click(cx.workspace_listener(|view, _, _, cx| view.retry_startup_connection(cx)))));
        }
        if self.startup_pending && self.service.is_some()
            && self.window.error.as_deref() == Some(STARTUP_NATIVE_STATE_RETRY_ERROR) {
            root = root.child(div().absolute().bottom_4().right_4().occlude()
                .child(Button::new("retry-startup-native-state").label("Retry workspace state")
                    .on_click(cx.workspace_listener(|view, _, _, cx| {
                        if view.window.error.as_deref() != Some(STARTUP_NATIVE_STATE_RETRY_ERROR) { return; }
                        view.window.error = None;
                        view.request_full_reset(cx);
                        cx.notify();
                    }))));
        }
        if !self.window.preferences_open {
            if let Some(error) = self.preferences_error.clone() {
                root = root.child(div().id("workspace-layout-error").absolute().top(px(70.)).right(px(16.))
                    .w(px(420.)).max_w_full().p_3().rounded_lg().occlude()
                    .bg(crate::design::surface_color(palette.paper)).border_1().border_color(rgb(palette.line))
                    .child(div().text_color(rgb(palette.err())).child(format!("Workspace layout: {error}")))
                    .child(div().flex().flex_wrap().gap_2()
                        .child(Button::new("reload-native-layout").compact().label(if error.starts_with("Workspaces changed") { "Discard local edits and reload" } else { "Reload saved workspace" })
                            .disabled(self.preferences_busy)
                            .on_click(cx.workspace_listener(|view, _, _, cx| {
                                view.workspace_conflict_discard = view.preferences_error.as_deref().is_some_and(|error| error.starts_with("Workspaces changed"));
                                view.load_preferences(cx);
                            })))
                        .child(Button::new("save-current-native-layout").compact().label("Retry save")
                            .disabled(self.preferences_busy)
                            .on_click(cx.workspace_listener(|view, _, _, cx| {
                                view.window.preferences_restore = false;
                                view.preferences_blocked = false;
                                view.queue_preferences_save(cx);
                            })))
                        .child(Button::new("dismiss-native-layout-error").compact().label("Dismiss")
                            .on_click(cx.workspace_listener(|view, _, _, cx| { view.preferences_error = None; cx.notify(); })))))
            }
        }
        if self.window.preferences_open {
            // Dock corner masks and focus contours are deferred at priorities 2/3.
            // Paint the modal afterward so tile chrome cannot cross its card.
            root = root.child(gpui_kit::deferred(self.render_preferences_modal(window, cx)).with_priority(4));
        }
        if !self.closing && !self.window.preferences_open {
            if let Some(command_bar) = vim_command::bar(cx) {
                if let Some(element) = command_bar.update(cx, |bar, cx| {
                    bar.set_palette(palette, cx);
                    bar.render_overlay(palette, cx)
                }) {
                    root = root.child(element);
                }
            }
        }
        if (!self.startup_pending || self.startup_cached_dock_ready) && std::mem::take(&mut self.startup_first_frame) {
            let stage = if self.startup_cached_dock_ready { "cached-workspace-frame" } else { "workspace-frame" };
            root = root.child(canvas(|_, _, _| (), move |_, _, _, _| startup_workspace::mark(stage)).absolute().inset_0());
        }
        if std::mem::take(&mut self.startup_live_frame_pending) {
            root = root.child(canvas(|_, _, _| (), |_, _, _, _| startup_workspace::mark("live-workspace-frame")).absolute().inset_0());
        }
        // Observe a real active, visible paint only after saved drafts and
        // attachments are hydrated and backend commands are authorized. This
        // is a scene-paint observation, not physical display presentation.
        if self.native_drafts_loaded && self.pending_startup_drafts.is_none()
            && self.startup_service.workspace_commands_ready()
            && self.session_lock.read(cx).is_initialized() && !self.session_lock.read(cx).is_locked()
            && window.is_visible() && window.is_window_active()
            && std::mem::take(&mut self.startup_actions_frame_pending) {
            root = root.child(canvas(|_, _, _| (), |_, _, _, _| startup_workspace::mark("workspace-actions-paint-observed")).absolute().inset_0());
        }
        // A shared lock hides every host, while its unlock event is delivered
        // to the primary host. Restore each visible host from its own route on
        // the next frame, including a satellite whose selection never changed.
        // Apply this after route construction, which may open a native pane.
        let native_surfaces_shown = !self.closing
            && !self.window.preferences_open
            && !self.activity_visible()
            && !open
            && self.window.sidebar != Sidebar::Settings;
        self.window.dock.update(cx, |dock, cx| {
            dock.set_shown(native_surfaces_shown, window, cx)
        });
        // Keep a quiet window edge when Omarchy's focus border is hidden.
        // Paint only: do not reserve layout space or intercept edge input.
        if omarchy_window_border::available() && !window.is_fullscreen()
            && (!omarchy_window_border::show() || omarchy_mode::enabled()) {
            root = root.child(gpui_kit::deferred(canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let mut outline = gpui::outline(bounds, rgb(palette.line), gpui::BorderStyle::Solid);
                    outline.border_widths = px(1. / window.scale_factor()).into();
                    window.paint_quad(outline);
                },
            ).absolute().inset_0()).with_priority(6));
        }
        root
            // Pane highlights are deferred (priorities 1 and 3). Finalize
            // native overlay visibility after those candidates have painted.
            .child(gpui_kit::deferred(canvas(
                |_, _, _| (),
                |_, _, window, _| { native_pane_highlight::finish_frame(window); pane_blur_regions::finish_frame(window); },
            ).absolute().inset_0()).with_priority(5))
            .child(gpui_kit::deferred(canvas(
                |_, _, _| (),
                |_, _, window, cx| native_popup_occlusion::finish_frame(window, cx),
            ).absolute().inset_0()).with_priority(usize::MAX - 1))
    }
}

#[cfg(test)]
mod sidebar_resize_tests {
    use super::{expanded_sidebar_width, sidebar_resize_target, sidebar_should_collapse};

    #[test]
    fn expanded_width_caps_saved_and_restored_values_without_clamping_an_active_gesture() {
        assert_eq!(expanded_sidebar_width(557.9), 360.);
        assert_eq!(expanded_sidebar_width(252.), 252.);
        assert_eq!(expanded_sidebar_width(f32::NAN), 252.);
        assert_eq!(sidebar_resize_target(557.9, false, false, 135), Some(360.));
        assert_eq!(sidebar_resize_target(120., false, true, 135), None);
    }

    #[test]
    fn sidebar_icon_threshold_is_120_logical_pixels_at_every_interface_scale() {
        for scale in [80,100,125,150,200] {
            let ratio=f32::from(super::design::ui_px(1.,scale));
            for previous in [false,true] {
                assert!(sidebar_should_collapse(119./ratio,previous,scale));
                assert!(!sidebar_should_collapse(120./ratio,previous,scale));
            }
            assert_eq!(sidebar_resize_target(119./ratio,false,true,scale),None);
            assert_eq!(sidebar_resize_target(120./ratio,false,false,scale),None);
            let compact=super::design::compact_sidebar_width_design(scale);
            assert!(sidebar_should_collapse(compact,true,scale));
            assert!((f32::from(super::design::ui_px(compact,scale))-80.).abs()<0.001);
            let expanded=super::expanded_sidebar_width_for_scale(40.,scale);
            assert!((f32::from(super::design::ui_px(expanded,scale))-120.).abs()<0.001);
        }
    }

}

#[cfg(test)]
mod responsive_sidebar_tests {
    use super::{
        SidebarPresentation, design, responsive_sidebar_presentation, sidebar_split_with_visibility,
    };
    use gpui_kit::component::resizable::ResizableState;
    use gpui_kit::{
        AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
        Render, Styled as _, TestAppContext, VisualTestContext, Window, div, px,
    };

    fn settle(visual: &mut VisualTestContext) {
        for _ in 0..2 {
            visual.run_until_parked();
            visual.update(|window, cx| window.draw(cx).clear(cx));
        }
    }

    fn max_width(presentation: SidebarPresentation) -> f32 {
        match presentation {
            SidebarPresentation::Saved { max_width } => max_width,
            other => panic!("expected a saved presentation, got {other:?}"),
        }
    }

    #[::core::prelude::v1::test]
    fn window_width_selects_capped_rail_and_hidden_presentations() {
        use SidebarPresentation::{Hidden, Rail};
        let unconstrained = SidebarPresentation::UNCONSTRAINED;
        // Unknown geometry and wide windows keep the saved presentation.
        assert_eq!(responsive_sidebar_presentation(0., false, false, 100), unconstrained);
        assert_eq!(responsive_sidebar_presentation(f32::NAN, false, false, 100), unconstrained);
        assert_eq!(responsive_sidebar_presentation(1200., false, false, 100), unconstrained);
        assert!(!responsive_sidebar_presentation(900., false, false, 100).constrained());
        // The expanded width is capped at 40% of the window.
        assert!((max_width(responsive_sidebar_presentation(720., false, false, 100)) - 288.).abs() < 0.01);
        assert!(responsive_sidebar_presentation(720., false, false, 100).constrained());
        assert!((max_width(responsive_sidebar_presentation(560., false, false, 100)) - 224.).abs() < 0.01);
        // Narrow windows present the rail, then nothing.
        assert_eq!(responsive_sidebar_presentation(559., false, false, 100), Rail);
        assert_eq!(responsive_sidebar_presentation(420., false, false, 100), Rail);
        assert_eq!(responsive_sidebar_presentation(419., false, false, 100), Hidden);
        assert_eq!(responsive_sidebar_presentation(320., true, false, 100), Hidden);
        // A saved rail stays a rail until the window hides it.
        assert!(matches!(responsive_sidebar_presentation(480., true, false, 100), SidebarPresentation::Saved { .. }));
        // A hidden preference is already hidden: no override, no forced rail.
        assert!(matches!(responsive_sidebar_presentation(300., false, true, 100), SidebarPresentation::Saved { .. }));
        // The cap never drops below the 120 logical-pixel expanded minimum.
        for scale in [100, 150, 200] {
            let minimum = super::expanded_sidebar_width_for_scale(0., scale);
            let cap = max_width(responsive_sidebar_presentation(430., true, false, scale));
            assert!(cap >= minimum - 0.01, "scale {scale}: {cap} < {minimum}");
        }
    }

    #[::core::prelude::v1::test]
    fn presented_width_never_exceeds_the_presentation() {
        let capped = SidebarPresentation::Saved { max_width: 288. };
        assert_eq!(capped.shown_width(360., 100), 288.);
        assert_eq!(capped.shown_width(200., 100), 200.);
        assert_eq!(SidebarPresentation::Rail.shown_width(360., 100), design::compact_sidebar_width_design(100));
        assert_eq!(SidebarPresentation::Hidden.shown_width(360., 100), 0.);
        assert_eq!(SidebarPresentation::UNCONSTRAINED.shown_width(360., 100), 360.);
    }

    struct SplitHarness {
        state: Entity<ResizableState>,
        window_width: f32,
    }

    impl Render for SplitHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let presentation = responsive_sidebar_presentation(self.window_width, false, false, 100);
            div().w(px(self.window_width)).h(px(300.)).child(sidebar_split_with_visibility(
                &self.state,
                360.,
                100,
                div().size_full().debug_selector(|| "responsive-sidebar".into()).into_any_element(),
                div().size_full().debug_selector(|| "responsive-content".into()).into_any_element(),
                false,
                false,
                presentation,
            ))
        }
    }

    #[gpui_kit::test]
    fn narrow_windows_clamp_only_the_rendered_sidebar(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let state = cx.update(|cx| cx.new(|_| ResizableState::default()));
        let (harness, visual) = cx.add_window_view({
            let state = state.clone();
            move |_, _| SplitHarness { state, window_width: 700. }
        });
        settle(visual);
        // A saved 360 sidebar in a 700 window is capped at 40% (280).
        let sidebar = visual.debug_bounds("responsive-sidebar").unwrap();
        assert!((sidebar.size.width - px(280.)).abs() < px(1.), "{sidebar:?}");
        for (width, expected) in [(500., 80.), (400., 0.)] {
            harness.update(visual, |harness, cx| { harness.window_width = width; cx.notify(); });
            settle(visual);
            let content = visual.debug_bounds("responsive-content").unwrap();
            assert!((content.left() - px(expected)).abs() < px(1.),
                "{width}px window presents a {expected}px sidebar: {content:?}");
            assert!((content.right() - px(width)).abs() < px(1.), "content fills the rest");
            // The stored split width is not replaced by the rail/hidden clamp.
            let stored = state.read_with(visual, |state, _| state.sizes()[0]);
            assert!(stored > px(80.), "{width}px: stored width {stored:?} survives the override");
        }
        harness.update(visual, |harness, cx| { harness.window_width = 1200.; cx.notify(); });
        settle(visual);
        let sidebar = visual.debug_bounds("responsive-sidebar").unwrap();
        assert!(sidebar.size.width > px(80.) && sidebar.size.width <= px(360.) + px(0.5),
            "a wide window presents the expanded sidebar again: {sidebar:?}");
    }
}

// -----------------------------------------------------------------
// Keyboard-navigation glue (Cmd/Ctrl+T, Cmd/Ctrl+W, Cmd/Ctrl+1..9).
//
// The actual command surface lives in `native_navigation`. These three
// methods are the only point where desktop policy meets dock geometry:
// they route the action to the focused dock tab group and translate
// failure into a visible error rather than swallowing it.
// -----------------------------------------------------------------

impl Desktop {
    /// Open a native empty tab in the center dock. It remains a real blank
    /// surface and does not create, replace, or stop an agent task.
    fn open_focused_empty_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.closing {
            return Err("Desktop is closing.".into());
        }
        if design::tile_theme() != monitter_lib::experimental_desktop::NativeTileTheme::Tern && self.window.dock
            .read(cx)
            .focused_pane_id(window, cx)
            .is_some_and(|id| browser_workspace::parse_browser_pane_id(&id).is_some())
        {
            let id = self.create_browser_tab(window, cx)?;
            return self.open_browser_tab(id, window, cx);
        }
        let result = self.window.dock.update(cx, |dock, cx| {
            dock.add_focused_empty_tab(window, cx).map(|_| ())
        });
        if result.is_ok() {
            self.window.dock_layout_generation =
                self.window.dock_layout_generation.wrapping_add(1);
        }
        result
    }

    /// Split beside the focused pane with a blank surface, without starting work.
    fn open_focused_empty_split(
        &mut self,
        vertical: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.closing { return Err("Desktop is closing.".into()); }
        // Clicking a title-bar control can move keyboard focus off the pane
        // before its click handler runs. Retain the last active pane as the
        // split origin so repeated horizontal/vertical clicks keep creating
        // panes beside the workspace the user was operating.
        let last_active = self.window.dock_current.clone();
        let id = self.window.dock.update(cx, |dock, cx| {
            let group = dock.focused_group_node(window, cx).or_else(|| {
                last_active
                    .as_deref()
                    .and_then(|pane_id| dock.group_for_pane(pane_id, cx))
            });
            if let Some(group) = group {
                dock.add_empty_split(group, vertical, window, cx)
            } else {
                dock.add_focused_empty_split(vertical, window, cx)
            }
        })?;
        self.window.dock_layout_generation =
            self.window.dock_layout_generation.wrapping_add(1);
        self.window.dock_current = Some(id);
        Ok(())
    }

    /// Split the active workspace surface while preserving native editor
    /// ownership. Title-bar mouse controls call this on pointer-down because
    /// the native drag surface can consume the later mouse-up/click.
    fn split_focused_workspace(
        &mut self,
        vertical: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.neovim_split_focused(vertical, window, cx) {
            Ok(())
        } else {
            self.open_focused_empty_split(vertical, window, cx)
        }
    }

    /// Close the focused tab through the dock's normal Removed lifecycle.
    fn close_focused_pane(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.closing {
            return Err("Desktop is closing.".into());
        }
        if self.neovim_close_focused(window, cx) { return Ok(()); }
        self.window.dock
            .update(cx, |dock, cx| dock.close_focused_tab(window, cx))
    }

    /// Select the n-th tab (1-based) in the focused pane.
    fn select_focused_tab_at(
        &mut self,
        window: &mut Window,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.closing {
            return Err("Desktop is closing.".into());
        }
        self.window.dock
            .update(cx, |dock, cx| dock.select_focused_tab_at(index, window, cx))
    }
}

fn merge_native_reload<T: Clone>(
    saved: &BTreeMap<String, T>,
    local: &BTreeMap<String, T>,
    dirty: &HashSet<String>,
) -> BTreeMap<String, T> {
    let mut merged = saved.clone();
    for id in dirty {
        match local.get(id) {
            Some(text) => {
                merged.insert(id.clone(), text.clone());
            }
            None => {
                merged.remove(id);
            }
        }
    }
    merged
}
#[cfg(test)]
mod native_draft_tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn sidebar_reload_keeps_local_edits_and_deletion_without_losing_other_panes() {
        let original = NativeChatPanePreferences::default();
        let edited = NativeChatPanePreferences {
            visible: false,
            tab: NativeDetailTab::Timeline,
            width: 416.0,
        };
        let saved = BTreeMap::from([
            ("edited".to_owned(), original.clone()),
            ("removed".to_owned(), original.clone()),
            ("other".to_owned(), original.clone()),
        ]);
        let local = BTreeMap::from([("edited".to_owned(), edited.clone())]);
        let dirty = HashSet::from(["edited".to_owned(), "removed".to_owned()]);
        let merged = merge_native_reload(&saved, &local, &dirty);
        assert_eq!(merged.get("edited"), Some(&edited));
        assert!(!merged.contains_key("removed"));
        assert_eq!(merged.get("other"), Some(&original));
    }
    #[::core::prelude::v1::test]
    fn attachment_reload_preserves_local_add_and_clear_without_losing_other_tasks() {
        let original = NativeAttachmentDraft {
            host_id: "host".into(),
            cwd: "/original".into(),
            attachments: vec![monitter_lib::experimental_desktop::NativeAttachmentRef {
                id: "registered-id".into(),
                name: "draft.txt".into(),
                mime_type: "text/plain".into(),
                size: 42,
            }],
        };
        let edited = NativeAttachmentDraft {
            cwd: "/changed".into(),
            ..original.clone()
        };
        let disk = BTreeMap::from([
            ("edited".into(), original.clone()),
            ("cleared".into(), original.clone()),
            ("other".into(), original.clone()),
        ]);
        let local = BTreeMap::from([("edited".into(), edited.clone())]);
        let merged = merge_native_reload(
            &disk,
            &local,
            &HashSet::from(["edited".into(), "cleared".into()]),
        );
        assert_eq!(merged.get("edited"), Some(&edited));
        assert!(!merged.contains_key("cleared"));
        assert_eq!(merged.get("other"), Some(&original));
    }
    #[::core::prelude::v1::test]
    fn reload_keeps_pending_typing_and_explicit_clear_while_loading_other_saved_drafts() {
        let saved = BTreeMap::from([
            ("edited".into(), "disk version".into()),
            ("cleared".into(), "must not return".into()),
            ("other".into(), "untouched disk draft".into()),
        ]);
        let local = BTreeMap::from([("edited".into(), "new unsent text".into())]);
        let dirty = HashSet::from(["edited".into(), "cleared".into()]);
        let merged = merge_native_reload(&saved, &local, &dirty);
        assert_eq!(
            merged.get("edited").map(String::as_str),
            Some("new unsent text")
        );
        assert!(!merged.contains_key("cleared"));
        assert_eq!(merged.get("other"), saved.get("other"));
    }
    #[::core::prelude::v1::test]
    fn reload_does_not_truncate_pending_multibyte_text_or_discard_over_limit_drafts() {
        let text = "é".repeat(17000);
        let local = BTreeMap::from([("large".into(), text.clone())]);
        let merged =
            merge_native_reload(&BTreeMap::new(), &local, &HashSet::from(["large".into()]));
        assert_eq!(merged["large"], text);
        assert!(
            merged["large"].len() > 32 * 1024,
            "Backend must reject visibly, UI must retain all unsent bytes"
        );
    }
}

impl Desktop {
    fn open_chat_draft(
        &mut self,
        agent_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(service) = self.service.clone() else {
            self.window.error = Some("The native backend is not ready.".into());
            cx.notify();
            return;
        };
        let origin = self.window.dock.read(cx).focused_pane_id(window, cx).filter(|id| id.starts_with("empty:"));
        let destination = self.window.dock.read(cx).focused_group_node(window, cx);
        let pane = cx.new(|cx| draft_creation::DraftCreationPane::new(service, self.snapshot.as_ref().clone(), window, cx));
        let id = format!("draft:{}", pane.entity_id());
        if let Some(agent) = agent_id { pane.update(cx, |draft, cx| draft.select_agent(agent, window, cx)); }
        let source = id.clone();
        let subscription = cx.subscribe_workspace(&pane, window, move |view, pane, event: &draft_creation::DraftCreationEvent, window, cx| {
            match event {
                draft_creation::DraftCreationEvent::Changed => {},
                draft_creation::DraftCreationEvent::Send(submission) => view.submit_chat_draft(source.clone(), pane.clone(), submission.clone(), cx),
                draft_creation::DraftCreationEvent::Close => { view.window.dock.update(cx, |dock, cx| dock.remove(&source, window, cx)); },
            }
        });
        self.draft_panes.borrow_mut().insert(id.clone(), pane.clone());
        self.draft_subscriptions.insert(id.clone(), subscription);
        self.window.draft_creation = Some(pane.clone());
        self.deactivate_mail(window, cx);
        self.window.sidebar = Sidebar::Chats;
        self.window.selected = None;
        let focus = pane.focus_handle(cx);
        let weak = cx.entity().downgrade();
        let active_pane = pane.clone();
        let active_id = id.clone();
        let lifecycle: docking::LifecycleHook = Rc::new(move |event, window, cx| {
            if matches!(event, docking::PaneLifecycle::Active(true)) {
                let weak = weak.clone();
                let active_id = active_id.clone();
                let active_pane = active_pane.clone();
                let handle = window.window_handle();
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |_, window, cx| weak.update(cx, |view, cx| {
                        let _ = view.with_workspace_for_pane_in(&active_id, window, cx, |view, _, cx| {
                            view.window.selected = None;
                            view.window.sidebar = Sidebar::Chats;
                            view.window.dock_current = Some(active_id.clone());
                            view.window.draft_creation = Some(active_pane);
                            cx.notify();
                        });
                    }));
                });
            }
        });
        let result = self.window.dock.update(cx, |dock, cx| {
            dock.add(docking::PaneSpec { id: id.clone(), title: "New chat".into(), content: pane.into(), focus, lifecycle: Some(lifecycle), closable: true }, gpui_kit::component::dock::DockPlacement::Center, None, window, cx)?;
            if let Some(origin) = &origin { dock.replace_pane(origin, &id, window, cx); }
            else if let Some(node) = destination { dock.move_pane(&id, gpui_kit::component::dock::InsertTarget::Tabs { node, ix: None, activate: true }, window, cx); }
            dock.set_shown(true, window, cx);
            dock.focus(&id, window, cx);
            Ok::<_, String>(())
        });
        if let Err(error) = result { self.window.error = Some(error); }
        self.window.dock_current = Some(id);
        self.window.draft_creation_open = false;
        cx.notify();
    }
    fn submit_chat_draft(
        &mut self,
        draft_id: String,
        pane: Entity<draft_creation::DraftCreationPane>,
        submission: draft_creation::DraftSubmission,
        cx: &mut Context<Self>,
    ) {
        let Some(service) = self.service.clone() else {
            return;
        };
        pane.update(cx, |draft, cx| draft.set_busy(true, cx));
        let sent_attachment_ids = submission.attachment_ids.clone();
        let (sender, receiver) = futures::channel::oneshot::channel();
        let worker = std::thread::Builder::new()
            .name("monitter-draft-send".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let mut task_id = submission.task_id;
                let result = (|| {
                    if task_id.is_none() {
                        let task = service
                            .invoke("create_task", json!({"input": submission.task_input}))?;
                        let id = field(&task, "id");
                        if id.is_empty() {
                            return Err(
                                "Created task response omitted its ID; refresh before retrying."
                                    .into(),
                            );
                        }
                        task_id = Some(id);
                    }
                    service.invoke(
                        "send_message_fast",
                        json!({"taskId":task_id,"text":submission.text,"attachmentIds":submission.attachment_ids}),
                    )?;
                    Ok(())
                })();
                let _ = sender.send((task_id, result));
            });
        if let Err(error) = worker {
            pane.update(cx, |draft, cx| {
                draft.set_busy(false, cx);
                draft.set_error(Some(error.to_string()), cx);
            });
            return;
        }
        let owner=self.workspace_weak_desktop(cx);
        cx.spawn(async move |_, cx| {
            let outcome = receiver.await;
            let _ = owner.update(cx, |view, _, cx| {
                match outcome {
                    Ok((task_id, result)) => {
                        pane.update(cx, |draft, cx| {
                            draft.set_busy(false, cx);
                            draft.set_created_task_id(task_id.clone(), cx);
                            draft.set_error(result.as_ref().err().cloned(), cx);
                            // Failed sends keep staged attachments for a retry
                            // to the same created task.
                            if result.is_ok() {
                                draft.acknowledge_sent_attachments(&sent_attachment_ids, cx);
                            }
                        });
                        if result.is_ok() {
                            if let Some(id) = &task_id { if view.draft_panes.borrow().contains_key(&draft_id) { view.window.pending_draft_chats.insert(id.clone(), draft_id.clone()); } }
                            view.window.sidebar = Sidebar::Chats;
                            view.window.draft_creation_open = false;

                            view.refresh(cx);
                        }
                    }
                    Err(error) => pane.update(cx, |draft, cx| {
                        draft.set_busy(false, cx);
                        draft.set_error(Some(format!("Draft worker ended: {error}")), cx);
                    }),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// A synthetic/diagnostic launch can return before constructing Desktop. Keep
/// those modes on the existing late connection path, including unknown flags.
/// Timing and perf capture only observe a normal launch, so allow those flags.
fn early_bootstrap_allowed() -> bool {
    !std::env::vars_os().any(|(key, _)| {
        let key = key.to_string_lossy();
        if matches!(key.as_ref(),
            "MONITTER_WORKSPACE_TIMING" | "MONITTER_WORKSPACE_TIMING_LOG"
                | "MONITTER_GPUI_PERF_OUTPUT" | "MONITTER_GPUI_PERF_WARMUP_SECONDS"
                | "MONITTER_GPUI_PERF_SECONDS"
                | "MONITTER_GPUI_PERF_STATIC_WORKING_LOGO"
                | "MONITTER_GPUI_PERF_SPLICE_CHAT_PANES"
                | "MONITTER_GPUI_MAX_CACHED_WORKSPACES") {
            return false;
        }
        key.starts_with("MONITTER_GPUI_") || key.starts_with("MONITTER_WORKSPACE_TIMING")
    })
}

mod linux_allocator;

fn main() {
    linux_allocator::configure();
    startup_workspace::start();
    let early_bootstrap = early_bootstrap_allowed().then(startup_bootstrap::begin);
    gpui_kit::application()
        .with_assets(native_icons::DesktopIcons)
        .run(move |cx| {
            let mut early_bootstrap = early_bootstrap;
            startup_workspace::mark("application-ready");
            startup_workspace::mark("kit-init-start");
            gpui_kit::init(cx);
            startup_workspace::mark("kit-init-ready");
            if startup_workspace::nested_enabled() {
                let (theme, fonts) = gpui_kit::component::theme::startup_init_timings();
                startup_workspace::record_span("component-theme-init", theme);
                startup_workspace::record_span("component-font-catalog", fonts);
            }
            chat::minimap_preference::initialize(cx);
            chat::composer_autohide_preference::initialize(cx);
            chat::composer_buttons_preference::initialize(cx);
            #[cfg(any(feature = "visual-export", feature = "performance-profiling"))]
            if workspace_window_preview::open_if_requested(cx) { return; }
            #[cfg(feature = "visual-export")]
            if git::open_preview_if_requested(cx) { return; }
            #[cfg(all(feature = "visual-export", feature = "performance-profiling"))]
            if activity_overview::open_preview_if_requested(cx) { return; }
            #[cfg(feature = "visual-export")]
            if design_system_preview::open_if_requested(cx) { return; }
            #[cfg(feature = "visual-export")]
            if notifications::open_preview_if_requested(cx) { return; }
            #[cfg(feature = "visual-export")]
            if browser::open_html_smoke_if_requested(cx) { return; }
            #[cfg(feature = "visual-export")]
            if admin_activity::open_preview_if_requested(cx) { return; }
            #[cfg(feature = "performance-profiling")]
            if performance_scenario::open_if_requested(cx) { return; }
            gpui_kit::component::resizable::set_separator_blend_mode(crate::surface_blend::separator_mode());
            startup_workspace::mark("local-preferences-start");
            native_motion::initialize(cx);
            streaming_display::initialize(cx);
            startup_workspace::mark("local-preferences-ready");
            startup_workspace::mark("menu-init-start");
            native_menu::install(cx);
            startup_workspace::mark("menu-init-ready");
            #[cfg(feature = "visual-export")]
            visual_export::install(cx);
            startup_workspace::mark("fonts-start");
            if let Err(error) = monitter_gpui_desktop::fonts::register(cx) {
                eprintln!("{error}");
            }
            startup_workspace::mark("fonts-ready");
            cx.bind_keys([
                KeyBinding::new("cmd-q", Quit, None),
                KeyBinding::new("ctrl-enter", gpui_kit::component::input::Enter { secondary: true, shift: false }, Some("MonitterChat && Input")),
            ]);
            startup_workspace::mark("window-options-start");
            let display_id = window_state::display_id(cx);
            let window_bounds = window_state::initial_hidden(cx).unwrap_or_else(|| WindowBounds::Windowed(Bounds::centered(
                None,
                size(gpui_kit::px(1200.), gpui_kit::px(820.)),
                cx,
            )));
            startup_workspace::mark("window-options-ready");
            let (window_handle, desktop) = gpui_kit::open_window(
                WindowOptions {
                    display_id,
                    window_bounds: Some(window_bounds),
                    // Prepare one fully styled scene before ordering the native
                    // window front. Async authority never exposes cached text.
                    show: false,
                    focus: false,
                    app_owns_titlebar_drag: true,
                    app_id: Some(monitter_lib::experimental_desktop::APP_ID.into()),
                    // Tiling compositors may ignore this; layouts still degrade below it.
                    window_min_size: Some(size(gpui_kit::px(window_state::MIN_WINDOW_WIDTH), gpui_kit::px(window_state::MIN_WINDOW_HEIGHT))),
                    titlebar: Some(TitlebarOptions {
                        // Native window identity stays available to macOS and
                        // accessibility; the transparent titlebar hides its text.
                        title: Some("Monitter GPUI".into()),
                        appears_transparent: true,
                        traffic_light_position: Some(point(gpui_kit::px(12.), gpui_kit::px(22.))),
                    }),
                    ..Default::default()
                },
                cx,
                move |window, cx| {
                    startup_workspace::mark("window-root-builder-enter");
                    window_state::restore_native_hidden(window, cx);
                    startup_workspace::mark("window-created");
                    let bootstrap = early_bootstrap.take();
                    let bootstrap_active = bootstrap.is_some();
                    let entity = cx.new(|cx| Desktop::new_with_bootstrap(window, cx, bootstrap_active));
                    startup_workspace::mark("desktop-created");
                    if let Some(events) = bootstrap {
                        entity.update(cx, |desktop, cx| desktop.start_bootstrap(events, cx));
                        startup_workspace::mark("bootstrap-drain-finished");
                    }
                    let weak = entity.downgrade();
                    window.on_window_should_close(cx, move |window, cx| {
                        window_state::save_native(window, cx);
                        let _ = weak.update(cx, |desktop, cx| desktop.request_close(window, cx));
                        false
                    });
                    entity
                },
            )
            .expect("open GPUI desktop window");
            startup_workspace::mark("window-open-returned");
            #[cfg(feature = "performance-profiling")]
            if startup_workspace::nested_enabled() {
                let duration = window_handle.update(cx, |_, window, _| {
                    let histogram = window.frame_duration_snapshot().draw_duration_histogram;
                    (histogram.len() == 1).then(|| std::time::Duration::from_nanos(histogram.max()))
                }).ok().flatten();
                startup_workspace::record_span("gpui-implicit-window-draw", duration);
            }
            #[cfg(not(feature = "performance-profiling"))]
            startup_workspace::record_span("gpui-implicit-window-draw", None);
            cx.set_global(workspace_windows::DesktopControllerOwner { _desktop: desktop.clone() });
            let _ = window_handle.update(cx, |_, window, cx| dialog_backdrop::install(window, cx));
            #[cfg(feature = "visual-export")]
            visual_export::schedule(window_handle, cx);
            #[cfg(feature = "performance-profiling")]
            performance_metrics::schedule(window_handle, cx);
            // Cmd/Ctrl+T/W/1..9: bind the three actions and key chords. The
            // module owns the action types and keymap; this is the only
            // wiring site.
            native_navigation::install(
                window_handle,
                native_navigation::NativeNavigation::new(desktop.downgrade()),
                cx,
            );
            shortcut_desktop::install(window_handle, shortcut_desktop::DesktopShortcuts::new(desktop.downgrade()), cx);
            let weak = desktop.downgrade();
            cx.on_action(move |_: &native_menu::LockSession, cx| {
                let weak = weak.clone();
                cx.defer(move |cx| {
                    let handle = weak
                        .read_with(cx, |desktop, cx| {
                            // The one lock entity keeps its focus authority in main.
                            if desktop.session_lock.read(cx).configured() {
                                desktop.primary_workspace_window()
                            } else {
                                desktop.active_workspace_window(cx)
                            }
                        })
                        .ok()
                        .flatten()
                        .unwrap_or_else(|| window_handle.into());
                    let _ = handle.update(cx, |_, window, cx| {
                        let _ = weak.update(cx, |desktop, cx| {
                            if session_lock::locked(cx) {
                                return;
                            }
                            if desktop.session_lock.read(cx).configured() {
                                desktop
                                    .session_lock
                                    .update(cx, |lock, cx| lock.lock(window, cx));
                            } else {
                                desktop.with_workspace_window(window, cx, |desktop, window, cx| {
                                    desktop.show_preferences(window, cx);
                                    if desktop.window.native_settings.is_none() {
                                        desktop.window.native_settings =
                                            Some(settings::NativeSettings::new(
                                                &desktop.snapshot["settings"],
                                                window,
                                                cx,
                                            ));
                                    }
                                    if let Some(settings) = &mut desktop.window.native_settings {
                                        settings.select_security();
                                    }
                                    cx.notify();
                                });
                            }
                        });
                    });
                });
            });
            let weak = desktop.downgrade();
            cx.on_action(move |_: &native_menu::OpenSettings, cx| {
                let weak = weak.clone();
                cx.defer(move |cx| {
                    let handle = weak
                        .read_with(cx, |desktop, cx| desktop.active_workspace_window(cx))
                        .ok()
                        .flatten()
                        .unwrap_or_else(|| window_handle.into());
                    let _ = handle.update(cx, |_, window, cx| {
                        let _ = weak.update(cx, |desktop, cx| {
                            desktop.with_workspace_window(window, cx, |desktop, window, cx| {
                                desktop.switch_surface(Sidebar::Settings, window, cx);
                            });
                        });
                    });
                });
            });
            let weak = desktop.downgrade();
            cx.on_action(move |_: &Quit, cx| {
                let weak = weak.clone();
                cx.defer(move |cx| {
                    let handle = weak
                        .read_with(cx, |desktop, cx| desktop.active_workspace_window(cx))
                        .ok()
                        .flatten()
                        .unwrap_or_else(|| window_handle.into());
                    let _ = handle.update(cx, |_, window, cx| {
                        let _ = weak.update(cx, |desktop, cx| {
                            desktop.with_workspace_window(window, cx, |desktop, window, cx| {
                                desktop.request_close(window, cx)
                            })
                        });
                    });
                });
            });
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            {
                let weak = desktop.downgrade();
                cx.spawn(async move |cx| {
                    loop {
                        cx.background_executor().timer(std::time::Duration::from_millis(200)).await;
                        let pending = cx.background_executor().spawn(async {
                            monitter_lib::experimental_desktop::profile_dir()
                                .and_then(|profile| restart_close::pending(&profile, std::process::id()))
                        }).await;
                        let Ok(Some(request)) = pending else { continue; };
                        let handle = weak.read_with(cx, |desktop, cx| {
                            desktop.active_workspace_window(cx).or_else(|| desktop.primary_workspace_window())
                        }).ok().flatten();
                        let Some(handle) = handle else { continue; };
                        let _ = handle.update(cx, |_, window, cx| {
                            let _ = weak.update(cx, |desktop, cx| {
                                if desktop.closing {
                                    return;
                                }
                                let is_current = desktop.restart_close_request.as_ref()
                                    .is_some_and(|current| current.token == request.token);
                                if is_current {
                                    // A hidden Wayland window may never render again after its
                                    // asynchronous save. Resume the pending close from this poll.
                                    if !cfg!(target_os = "linux") || !desktop.close_pending
                                        || desktop.preferences_busy || desktop.lock_close_saving
                                    {
                                        return;
                                    }
                                } else {
                                    desktop.restart_close_request = Some(request);
                                }
                                desktop.with_workspace_window(window, cx, |desktop, window, cx| {
                                    desktop.request_close(window, cx)
                                });
                            });
                        });
                    }
                }).detach();
            }
            let weak = desktop.downgrade();
            cx.on_app_quit(move |cx| {
                let locked = weak.read_with(cx, |desktop, cx| desktop.session_lock.read(cx).requires_lock_persistence()).unwrap_or(false);
                // Platform quit cannot be cancelled here. Capture before clearing
                // docks, and release every native child while hosts still exist.
                let (service, mut handles) = weak
                    .update(cx, |desktop, cx| {
                        if let Err(error) =
                            desktop.capture_all_workspace_window_placements(None, cx)
                        {
                            eprintln!(
                                "[workspace-window] operation=quit-save result=error error={error}"
                            );
                        }
                        let service = desktop.prepare_close(cx);
                        desktop.close_all_workspace_native_views(None, cx);
                        (service, desktop.workspace_window_handles())
                    })
                    .unwrap_or_default();
                if handles.is_empty() {
                    handles.push(window_handle.into());
                    let _ = window_handle
                        .update(cx, |_, window, cx| window_state::save_native(window, cx));
                }
                // The Desktop lease has ended. Rendering here drops old frame
                // clones before GPUI destroys the complete native window set.
                for handle in handles {
                    let _ = handle.update(cx, |_, window, cx| {
                        window.refresh();
                        window.draw(cx).clear(cx);
                    });
                }
                // Keep an already-running preference writer alive and wait for
                // its real completion notification before service shutdown. A
                // forced platform quit has a bounded GPUI grace period.
                let writer_owner = weak.upgrade();
                let mut writer_done = None;
                let mut writer_observer = None;
                if let Some(owner) = writer_owner
                    .as_ref()
                    .filter(|owner| owner.read(cx).preferences_busy)
                {
                    let (sender, receiver) = futures::channel::oneshot::channel();
                    let mut sender = Some(sender);
                    writer_observer = Some(cx.observe(owner, move |owner, cx| {
                        if !owner.read(cx).preferences_busy {
                            if let Some(sender) = sender.take() {
                                let _ = sender.send(());
                            }
                        }
                    }));
                    writer_done = Some(receiver);
                }
                let placement_done = window_state::flush_pending();
                let executor = cx.background_executor().clone();
                async move {
                    let _writer_owner = writer_owner;
                    let _writer_observer = writer_observer;
                    if let Some(done) = writer_done {
                        let _ = done.await;
                    }
                    let _ = placement_done.await;
                    if locked {
                        let _ = executor
                            .spawn(async { session_lock_store::set_locked(true) })
                            .await;
                    }
                    if let Some(service) = service {
                        executor
                            .spawn(async move {
                                service.shutdown();
                            })
                            .await;
                    }
                }
            })
            .detach();
            cx.activate(true);
        });
}

#[cfg(all(test, feature = "visual-export"))]
mod message_action_hover_tests;

#[cfg(test)]
mod control_hover_tests;

#[cfg(test)]
mod render_sync_tests {
    use super::*;
    use workspace_windows::{
        ActivityOverviewSync, ActivityOverviewSyncPlan, DockEmptyPresentationSync,
        DockEmptySessionsSync, NeovimThemeSync, SnapshotToken,
    };

    fn test_palette(dark: bool) -> design::Palette {
        let mut p = design::palette(
            &json!({"theme": if dark { "dark" } else { "light" }}),
            if dark { WindowAppearance::Dark } else { WindowAppearance::Light },
        );
        // On Omarchy hosts, `design::palette` returns the active Omarchy theme
        // regardless of dark/light; ensure the two fixture palettes always differ.
        p.dark = dark;
        p.paper = if dark { 0x111214 } else { 0xf5f5f5 };
        p
    }

    #[::core::prelude::v1::test]
    fn snapshot_token_detects_replacement_and_make_mut() {
        let mut snapshot = Rc::new(json!({"settings": {"theme": "dark"}}));
        let token = SnapshotToken::from_rc(&snapshot);
        assert!(token.matches(&snapshot));

        // Even with strong_count == 1, holding a Weak in SnapshotToken forces
        // Rc::make_mut to move into a fresh allocation and invalidate the token.
        Rc::make_mut(&mut snapshot)["settings"]["theme"] = json!("light");
        assert!(!token.matches(&snapshot));

        let updated_token = SnapshotToken::from_rc(&snapshot);
        assert!(updated_token.matches(&snapshot));

        // Dropping the old Rc and allocating a new one cannot reuse the pinned
        // RcBox address while `updated_token` is still alive.
        drop(snapshot);
        let fresh = Rc::new(json!({"settings": {"theme": "light"}}));
        assert!(!updated_token.matches(&fresh));
    }

    #[::core::prelude::v1::test]
    fn markdown_typography_sync_tracks_snapshot_and_font_catalog_revision() {
        let snapshot = Rc::new(json!({"settings": {"chatFontSize": 14}}));
        let synced = MarkdownTypographySync {
            snapshot: SnapshotToken::from_rc(&snapshot),
            font_catalog_revision: 3,
        };
        assert!(synced.matches(&snapshot, 3));
        assert!(!synced.matches(&snapshot, 4));
        let next = Rc::new(json!({"settings": {"chatFontSize": 15}}));
        assert!(!synced.matches(&next, 3));
    }

    #[::core::prelude::v1::test]
    fn dock_and_browser_sync_signatures_invalidate_on_entity_or_input_change() {
        let dark = test_palette(true);
        let light = test_palette(false);
        let dock_a = EntityId::from(1_u64);
        let dock_b = EntityId::from(2_u64);

        let pres = DockEmptyPresentationSync {
            dock_id: dock_a,
            layout_generation: 0,
            palette: dark,
            font_ratio_bits: 1.0_f32.to_bits(),
            busy: false,
            ready: true,
        };
        assert!(pres != DockEmptyPresentationSync { dock_id: dock_b, ..pres });
        assert!(pres != DockEmptyPresentationSync { layout_generation: 1, ..pres });
        assert!(pres != DockEmptyPresentationSync { palette: light, ..pres });
        assert!(
            pres != DockEmptyPresentationSync { font_ratio_bits: 1.25_f32.to_bits(), ..pres }
        );
        assert!(pres != DockEmptyPresentationSync { busy: true, ..pres });
        assert!(pres != DockEmptyPresentationSync { ready: false, ..pres });

        let sessions = DockEmptySessionsSync {
            dock_id: dock_a,
            layout_generation: 0,
            sessions_generation: 5,
        };
        assert_ne!(sessions, DockEmptySessionsSync { dock_id: dock_b, ..sessions });
        assert_ne!(sessions, DockEmptySessionsSync { layout_generation: 1, ..sessions });
        assert_ne!(sessions, DockEmptySessionsSync { sessions_generation: 6, ..sessions });

        let browser = BrowserAppearanceSync {
            browser_id: EntityId::from(10_u64),
            palette: dark,
            font_ratio_bits: 1.0_f32.to_bits(),
        };
        assert!(browser != BrowserAppearanceSync { browser_id: EntityId::from(11_u64), ..browser });
        assert!(browser != BrowserAppearanceSync { palette: light, ..browser });
        assert!(
            browser != BrowserAppearanceSync { font_ratio_bits: 1.1_f32.to_bits(), ..browser }
        );
    }

    #[::core::prelude::v1::test]
    fn neovim_theme_sync_invalidates_on_session_swap_snapshot_or_palette_change() {
        let snapshot = Rc::new(json!({"settings": {"theme": "dark"}}));
        let dark = test_palette(true);
        let light = test_palette(false);
        let s1 = EntityId::from(101_u64);
        let s2 = EntityId::from(202_u64);
        let s3 = EntityId::from(303_u64);

        let synced = NeovimThemeSync::from_ids(&snapshot, dark, [s2, s1]);
        // Order-independent exact match.
        assert!(synced.matches(&snapshot, dark, [s1, s2].into_iter()));
        assert!(synced.matches(&snapshot, dark, [s2, s1].into_iter()));
        // Session added, removed, or swapped (same length, different entity).
        assert!(!synced.matches(&snapshot, dark, [s1].into_iter()));
        assert!(!synced.matches(&snapshot, dark, [s1, s2, s3].into_iter()));
        assert!(!synced.matches(&snapshot, dark, [s1, s3].into_iter()));
        // Palette or snapshot change.
        assert!(!synced.matches(&snapshot, light, [s1, s2].into_iter()));
        let next_snapshot = Rc::new(json!({"settings": {"theme": "dark"}}));
        assert!(!synced.matches(&next_snapshot, dark, [s1, s2].into_iter()));
    }

    #[::core::prelude::v1::test]
    fn activity_overview_sync_plan_handles_initial_swap_visibility_and_snapshots() {
        let snap1 = Rc::new(json!({"tasks": []}));
        let snap2 = Rc::new(json!({"tasks": [{"id": "t1"}]}));
        let dark = test_palette(true);
        let light = test_palette(false);
        let ov1 = EntityId::from(10_u64);
        let ov2 = EntityId::from(20_u64);

        // Initial render syncs both snapshot and visibility.
        assert_eq!(
            ActivityOverviewSync::plan(None, ov1, &snap1, dark, false),
            ActivityOverviewSyncPlan { sync_snapshot: true, sync_visible: true }
        );

        let closed = ActivityOverviewSync::new(ov1, &snap1, dark, false);
        // Unchanged closed frame skips both.
        assert_eq!(
            ActivityOverviewSync::plan(Some(&closed), ov1, &snap1, dark, false),
            ActivityOverviewSyncPlan { sync_snapshot: false, sync_visible: false }
        );
        // Snapshot change while closed still observes collaborations, without re-toggling visibility.
        assert_eq!(
            ActivityOverviewSync::plan(Some(&closed), ov1, &snap2, dark, false),
            ActivityOverviewSyncPlan { sync_snapshot: true, sync_visible: false }
        );
        // Opening with unchanged snapshot only toggles visibility.
        assert_eq!(
            ActivityOverviewSync::plan(Some(&closed), ov1, &snap1, dark, true),
            ActivityOverviewSyncPlan { sync_snapshot: false, sync_visible: true }
        );
        // Swapping to a new overview entity forces full resync.
        assert_eq!(
            ActivityOverviewSync::plan(Some(&closed), ov2, &snap1, dark, false),
            ActivityOverviewSyncPlan { sync_snapshot: true, sync_visible: true }
        );

        let open = ActivityOverviewSync::new(ov1, &snap1, dark, true);
        // Unchanged open frame skips both.
        assert_eq!(
            ActivityOverviewSync::plan(Some(&open), ov1, &snap1, dark, true),
            ActivityOverviewSyncPlan { sync_snapshot: false, sync_visible: false }
        );
        // Palette-only change while open updates snapshot without re-running set_visible.
        assert_eq!(
            ActivityOverviewSync::plan(Some(&open), ov1, &snap1, light, true),
            ActivityOverviewSyncPlan { sync_snapshot: true, sync_visible: false }
        );
        // Snapshot change while open refreshes both snapshot and visibility (to start comm clock).
        assert_eq!(
            ActivityOverviewSync::plan(Some(&open), ov1, &snap2, dark, true),
            ActivityOverviewSyncPlan { sync_snapshot: true, sync_visible: true }
        );
        // Closing with unchanged snapshot only updates visibility.
        assert_eq!(
            ActivityOverviewSync::plan(Some(&open), ov1, &snap1, dark, false),
            ActivityOverviewSyncPlan { sync_snapshot: false, sync_visible: true }
        );
    }
}
