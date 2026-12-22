//! Native hosts for retained workspace views. The Desktop controller remains
//! the single backend subscriber and preference writer.
use crate::workspace_window_state::{WindowId as WorkspaceWindowId, WorkspaceWindowState};
use crate::*;
use std::ops::{Deref, DerefMut};

pub(super) const DEFAULT_MAX_CACHED_WORKSPACES: usize = 3;
const MAX_CACHED_WORKSPACES_LIMIT: usize = 24;

/// Non-owning identity token for an `Rc<Value>` snapshot.
///
/// Holding a `Weak<Value>` drops the snapshot's heap payload as soon as the
/// last strong `Rc` is dropped, while keeping the `RcBox` header allocated so
/// no freshly allocated `Rc<Value>` can reuse the same pointer address (and
/// `Rc::make_mut` is guaranteed to move/clone into a new allocation).
#[derive(Clone)]
pub(super) struct SnapshotToken(std::rc::Weak<Value>);

impl SnapshotToken {
    pub(super) fn from_rc(snapshot: &Rc<Value>) -> Self {
        Self(Rc::downgrade(snapshot))
    }

    pub(super) fn matches(&self, snapshot: &Rc<Value>) -> bool {
        self.0.as_ptr() == Rc::as_ptr(snapshot)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct DockEmptyPresentationSync {
    pub(super) dock_id: EntityId,
    pub(super) layout_generation: u64,
    pub(super) palette: design::Palette,
    pub(super) font_ratio_bits: u32,
    pub(super) busy: bool,
    pub(super) ready: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DockEmptySessionsSync {
    pub(super) dock_id: EntityId,
    pub(super) layout_generation: u64,
    pub(super) sessions_generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ActivityOverviewSyncPlan {
    pub(super) sync_snapshot: bool,
    pub(super) sync_visible: bool,
}

#[derive(Clone)]
pub(super) struct ActivityOverviewSync {
    overview_id: EntityId,
    snapshot: SnapshotToken,
    palette: design::Palette,
    visible: bool,
}

impl ActivityOverviewSync {
    pub(super) fn plan(
        previous: Option<&Self>,
        overview_id: EntityId,
        snapshot: &Rc<Value>,
        palette: design::Palette,
        visible: bool,
    ) -> ActivityOverviewSyncPlan {
        let Some(prev) = previous else {
            return ActivityOverviewSyncPlan {
                sync_snapshot: true,
                sync_visible: true,
            };
        };
        if prev.overview_id != overview_id {
            return ActivityOverviewSyncPlan {
                sync_snapshot: true,
                sync_visible: true,
            };
        }
        let snapshot_changed = !prev.snapshot.matches(snapshot);
        let palette_changed = prev.palette != palette;
        let visible_changed = prev.visible != visible;
        ActivityOverviewSyncPlan {
            sync_snapshot: snapshot_changed || palette_changed,
            // While visible, a new snapshot may add collaboration links that
            // need `set_visible(true, window, cx)` to start the viewing clock.
            sync_visible: visible_changed || (visible && snapshot_changed),
        }
    }

    pub(super) fn new(
        overview_id: EntityId,
        snapshot: &Rc<Value>,
        palette: design::Palette,
        visible: bool,
    ) -> Self {
        Self {
            overview_id,
            snapshot: SnapshotToken::from_rc(snapshot),
            palette,
            visible,
        }
    }
}

#[derive(Clone)]
pub(super) struct NeovimThemeSync {
    snapshot: SnapshotToken,
    palette: design::Palette,
    session_ids: Vec<EntityId>,
}

impl NeovimThemeSync {
    pub(super) fn matches(
        &self,
        snapshot: &Rc<Value>,
        palette: design::Palette,
        session_ids: impl ExactSizeIterator<Item = EntityId>,
    ) -> bool {
        if self.palette != palette
            || self.session_ids.len() != session_ids.len()
            || !self.snapshot.matches(snapshot)
        {
            return false;
        }
        for id in session_ids {
            if self.session_ids.binary_search(&id).is_err() {
                return false;
            }
        }
        true
    }

    pub(super) fn from_ids(
        snapshot: &Rc<Value>,
        palette: design::Palette,
        session_ids: impl IntoIterator<Item = EntityId>,
    ) -> Self {
        let mut session_ids: Vec<EntityId> = session_ids.into_iter().collect();
        session_ids.sort_unstable();
        Self {
            snapshot: SnapshotToken::from_rc(snapshot),
            palette,
            session_ids,
        }
    }
}

pub(super) struct DesktopWindowView {
    pub(super) active_workspace_id: Option<String>,
    native_host: gpui::WindowId,
    layout_dirty: bool,
    retained_focus: Option<FocusHandle>,
    pub(super) transcript_preload: Option<VecDeque<Entity<chat::ChatPane>>>,
    pub(super) transcript_preload_deferred: bool,
    pub(super) removed_pane_ids: Vec<String>,
    pub(super) projection_revision: Option<String>,
    pub(super) pending_detach_workspace: Option<String>,
    pub(super) pending_pane_focus: Option<(String, String)>,
    pending_workspace_transfer: Option<(String, WorkspaceWindowId, Option<String>)>,
    pub(super) dock: Entity<docking::DockWorkspace>,
    pub(super) dock_layout_generation: u64,
    pub(super) dock_empty_presentation_sync: Option<DockEmptyPresentationSync>,
    pub(super) dock_empty_sessions_sync: Option<DockEmptySessionsSync>,
    pub(super) palette: Option<Entity<command_palette::CommandPalette>>,
    pub(super) palette_subscription: Option<Subscription>,
    pub(super) palette_terminal_sessions: Vec<Value>,
    pub(super) palette_terminals_loading: bool,
    pub(super) _layout_subscription: Subscription,
    pub(super) _activation_subscription: Option<Subscription>,
    pub(super) sidebar_resize: Entity<ResizableState>,
    pub(super) _sidebar_resize_subscription: Subscription,
    pub(super) sidebar_width_touched: bool,
    pub(super) sidebar_collapsed: bool,
    pub(super) sidebar_hidden: bool,
    pub(super) sidebar_expanded_width: f32,
    pub(super) sidebar_motion: layout_motion::WidthMotion,
    pub(super) sidebar_motion_frame_pending: bool,
    pub(super) sidebar_motion_compact: bool,
    pub(super) sidebar_focus: FocusHandle,
    pub(super) sidebar_toggle_focus: FocusHandle,
    pub(super) activity_overview: Option<Entity<activity_overview::ActivityOverview>>,
    pub(super) activity_overview_subscription: Option<Subscription>,
    pub(super) activity_overview_open: bool,
    pub(super) activity_overview_sync: Option<ActivityOverviewSync>,
    pub(super) activity_grid: Option<activity_grid::ActivityGrid>,
    pub(super) dashboard: Option<Entity<agent_dashboard::Dashboard>>,
    pub(super) activity_overview_previous_focus: Option<FocusHandle>,
    pub(super) preferences_open: bool,
    pub(super) preferences_focus: FocusHandle,
    pub(super) preferences_previous_focus: Option<FocusHandle>,
    pub(super) sidebar_scale: u16,
    pub(super) sidebar_view: SidebarView,
    pub(super) sidebar_tabs_motion: RefCell<crate::sidebar_tabs_motion::SidebarTabsMotion>,
    pub(super) workspace_switch: Option<String>,
    pub(super) pending_sidebar_task: Option<String>,
    pub(super) pending_notification_read: Option<String>,
    pub(super) sidebar_task_navigation_scheduled: bool,
    pub(super) pending_workspace_removal: Option<String>,
    pub(super) workspace_editor: Option<workspace_tabs::WorkspaceEditor>,
    pub(super) route_touched: bool,
    pub(super) preferences_restore: bool,
    pub(super) preferences_restore_suppressed: bool,
    pub(super) preferences_restoring: bool,
    pub(super) preferences_restore_generation: u64,
    pub(super) sidebar_resize_suppressed: bool,
    pub(super) sidebar_resize_generation: u64,
    pub(super) dock_current: Option<String>,
    pub(super) lock_previous_focus: Option<FocusHandle>,
    pub(super) selected: Option<String>,
    pub(super) sidebar: Sidebar,
    pub(super) filter: Option<String>,
    pub(super) error: Option<String>,
    pub(super) busy: bool,
    pub(super) empty_terminal_pending: bool,
    pub(super) pending_empty_session: Option<(String, String)>,
    pub(super) pending_draft_chats: BTreeMap<String, String>,
    pub(super) native_settings: Option<settings::NativeSettings>,
    pub(super) draft_creation: Option<Entity<draft_creation::DraftCreationPane>>,
    pub(super) draft_creation_open: bool,
    pub(super) applied_style: Option<String>,
    pub(super) applied_window_surface: Option<String>,
    pub(super) workspace: Option<Entity<WorkspacePane>>,
    pub(super) ideas: Option<Entity<ideas::IdeasPane>>,
    pub(super) ideas_subscription: Option<Subscription>,
    pub(super) archives: Option<Entity<archives::ArchivedChatsPane>>,
    pub(super) archives_subscription: Option<Subscription>,
    pub(super) archives_revision: Option<String>,
    pub(super) mail: Option<Entity<MailPane>>,
    pub(super) mail_context_task: Option<String>,
    pub(super) collapsed_agents: HashSet<String>,
    pub(super) channels: Option<Entity<ChannelPane>>,
    pub(super) channels_revision: Option<String>,
    pub(super) channel_subscription: Option<Subscription>,
    pub(super) channel_cursors: HashMap<String, Option<String>>,
    pub(super) terminal: Option<Entity<terminal::TerminalPane>>,
    pub(super) terminal_context: Option<(Option<String>, Option<String>)>,
    pub(super) terminal_panes: HashMap<String, Entity<terminal::TerminalPane>>,
    pub(super) neovim_sessions: HashMap<String, Entity<neovim::NeovimSession>>,
    pub(super) neovim_theme_sync: Option<NeovimThemeSync>,
    pub(super) neovim_panes: HashMap<String, Entity<neovim::NeovimPane>>,
    pub(super) neovim_layouts: HashMap<String, Value>,
    pub(super) neovim_origins: HashMap<String, String>,
    pub(super) neovim_focus_windows: HashMap<String, i64>,
    pub(super) neovim_pending: bool,
    pub(super) usage: Option<Entity<usage::UsagePane>>,
    pub(super) usage_revision: Option<String>,
    pub(super) sidebar_usage: Option<Entity<sidebar_usage::SidebarUsageWidget>>,
    pub(super) workspace_usage_rings: Option<Entity<sidebar_usage::WorkspaceUsageRings>>,
    pub(super) workspace_resource_graph: Option<Entity<sidebar_usage::WorkspaceResourceGraph>>,
    pub(super) workspace_clock: Option<Entity<sidebar_usage::WorkspaceClock>>,
    pub(super) notification_bell: Option<Entity<notifications::NotificationBell>>,
    pub(super) notification_subscription: Option<Subscription>,
    pub(super) admin_activity: Option<Entity<admin_activity::AdminActivity>>,
    pub(super) admin_activity_subscription: Option<Subscription>,
    pub(super) sidebar_usage_snapshot: Option<Rc<Value>>,
    pub(super) sidebar_usage_revision: Option<String>,
    pub(super) schedules: Option<Entity<schedules::SchedulePane>>,
    pub(super) sites: Option<Entity<sites::SitesPane>>,
    pub(super) sites_context: Option<(Option<String>, Option<String>)>,
    pub(super) schedules_revision: Option<String>,
    pub(super) agent_editor: Option<Entity<agents::AgentHostPane>>,
    pub(super) agent_editor_revision: Option<String>,
    pub(super) subagents: Option<Entity<collaboration::SubagentPane>>,
    pub(super) subagents_context: Option<(Option<String>, Option<String>)>,
    pub(super) git: Option<Entity<git::GitPane>>,
    pub(super) git_panes: HashMap<String, Entity<git::GitPane>>,
    pub(super) git_panes_revision: Option<String>,
    pub(super) git_context: Option<(Option<String>, Option<String>)>,
}
impl Deref for Desktop {
    type Target = DesktopWindowView;
    fn deref(&self) -> &Self::Target {
        &self.window
    }
}
impl DerefMut for Desktop {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.window
    }
}

// The controller outlives its original native window. Hosts retain only weak
// references, so the application owns this one strong reference without a cycle.
pub(super) struct DesktopControllerOwner {
    pub(super) _desktop: Entity<Desktop>,
}
impl Global for DesktopControllerOwner {}

pub(super) struct WorkspaceHost {
    pub(super) handle: AnyWindowHandle,
    pub(super) root: Option<Entity<WorkspaceWindowRoot>>,
}
pub(super) struct WorkspaceWindowRoot {
    desktop: WeakEntity<Desktop>,
    ready: Rc<std::cell::Cell<bool>>,
    _desktop_observer: Subscription,
    _host_observers: Vec<Subscription>,
}

/// A workspace-scoped async continuation follows the workspace when its native
/// host changes. The service operation itself remains independent of windows.
pub(super) struct WorkspaceWeakDesktop {
    desktop: WeakEntity<Desktop>,
    workspace_id: Option<String>,
    fallback_window: WorkspaceWindowId,
}
impl WorkspaceWeakDesktop {
    pub(super) fn update_in<R>(
        &self,
        cx: &mut AsyncWindowContext,
        update: impl FnOnce(&mut Desktop, &mut Window, &mut Context<Desktop>) -> R,
    ) -> anyhow::Result<R> {
        let handle = self
            .desktop
            .read_with(cx, |desktop, _| {
                let id = self
                    .workspace_id
                    .as_deref()
                    .and_then(|id| {
                        desktop
                            .workspace_window_assignments
                            .window_for_workspace(id)
                    })
                    .unwrap_or(&self.fallback_window);
                desktop.window_hosts.get(id).map(|host| host.handle)
            })?
            .ok_or_else(|| anyhow::anyhow!("Workspace window is unavailable"))?;
        handle.update(cx, |_, window, cx| {
            self.desktop.update(cx, |desktop, cx| {
                desktop.with_workspace_window(window, cx, |desktop, window, cx| {
                    desktop.with_retained_workspace(
                        self.workspace_id.as_deref(),
                        window,
                        cx,
                        update,
                    )
                })
            })?
        })?
    }
}
impl Render for WorkspaceWindowRoot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Opening a native window draws it synchronously while its caller may
        // still lease Desktop. Ownership and the retained view are committed
        // before the deferred readiness notification mounts its content.
        if !self.ready.get() {
            return div().size_full().into_any_element();
        }
        self.desktop
            .update(cx, |desktop, cx| {
                desktop.with_workspace_window(window, cx, |desktop, window, cx| {
                    desktop.render(window, cx).into_any_element()
                })
            })
            .unwrap_or_else(|_| {
                div()
                    .size_full()
                    .child("Workspace unavailable")
                    .into_any_element()
            })
    }
}

pub(super) trait DesktopContextExt {
    fn workspace_listener<E: ?Sized + 'static>(
        &self,
        listener: impl Fn(&mut Desktop, &E, &mut Window, &mut Context<Desktop>) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static;
    fn subscribe_workspace<Emitter, Event>(
        &mut self,
        emitter: &Entity<Emitter>,
        window: &Window,
        on_event: impl FnMut(&mut Desktop, &Entity<Emitter>, &Event, &mut Window, &mut Context<Desktop>)
        + 'static,
    ) -> Subscription
    where
        Emitter: EventEmitter<Event>,
        Event: 'static;
}
impl DesktopContextExt for Context<'_, Desktop> {
    fn workspace_listener<E: ?Sized + 'static>(
        &self,
        listener: impl Fn(&mut Desktop, &E, &mut Window, &mut Context<Desktop>) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        self.listener(move |desktop, event, window, cx| {
            desktop.with_workspace_window(window, cx, |desktop, window, cx| {
                listener(desktop, event, window, cx)
            });
        })
    }
    fn subscribe_workspace<Emitter, Event>(
        &mut self,
        emitter: &Entity<Emitter>,
        window: &Window,
        mut on_event: impl FnMut(
            &mut Desktop,
            &Entity<Emitter>,
            &Event,
            &mut Window,
            &mut Context<Desktop>,
        ) + 'static,
    ) -> Subscription
    where
        Emitter: EventEmitter<Event>,
        Event: 'static,
    {
        self.subscribe_in_emitter_window(
            emitter,
            window,
            move |desktop, emitter, event, window, cx| {
                desktop.with_workspace_window(window, cx, |desktop, window, cx| {
                    let owner = desktop.workspace_for_emitter(emitter.entity_id(), cx);
                    let _ = desktop.with_retained_workspace(
                        owner.as_deref(),
                        window,
                        cx,
                        |desktop, window, cx| on_event(desktop, emitter, event, window, cx),
                    );
                });
            },
        )
    }
}
impl Desktop {
    pub(super) fn max_cached_workspaces() -> usize {
        Self::parse_max_cached_workspaces(
            std::env::var("MONITTER_GPUI_MAX_CACHED_WORKSPACES").ok().as_deref(),
        )
    }

    fn parse_max_cached_workspaces(raw: Option<&str>) -> usize {
        raw.and_then(|value| value.trim().parse::<usize>().ok())
            .map(|value| value.min(MAX_CACHED_WORKSPACES_LIMIT))
            .unwrap_or(DEFAULT_MAX_CACHED_WORKSPACES)
    }

    fn touch_workspace_lru(&mut self, id: &str) {
        self.workspace_view_lru.retain(|entry| entry != id);
        self.workspace_view_lru.push_back(id.to_owned());
    }

    pub(super) fn set_sidebar_usage_visible(
        view: &DesktopWindowView,
        visible: bool,
        cx: &mut App,
    ) {
        if let Some(widget) = &view.sidebar_usage {
            widget.update(cx, |widget, cx| widget.set_visible(visible, cx));
        }
    }

    pub(super) fn take_cached_workspace(&mut self, id: &str) -> Option<DesktopWindowView> {
        self.workspace_view_lru.retain(|entry| entry != id);
        self.workspace_view_cache.remove(id)
    }

    fn insert_cached_workspace(
        &mut self,
        id: String,
        view: DesktopWindowView,
        cx: &mut Context<Self>,
    ) {
        Self::set_sidebar_usage_visible(&view, false, cx);
        self.touch_workspace_lru(&id);
        self.workspace_view_cache.insert(id, view);
    }

    fn sync_workspace_view_lru(&mut self) {
        self.workspace_view_lru
            .retain(|id| self.workspace_view_cache.contains_key(id));
        if self.workspace_view_lru.len() < self.workspace_view_cache.len() {
            let tracked: HashSet<&str> =
                self.workspace_view_lru.iter().map(String::as_str).collect();
            let mut untracked: Vec<String> = self
                .workspace_view_cache
                .keys()
                .filter(|id| !tracked.contains(id.as_str()))
                .cloned()
                .collect();
            untracked.sort();
            for id in untracked.into_iter().rev() {
                self.workspace_view_lru.push_front(id);
            }
        }
    }

    fn can_evict_cached_workspace(&self, id: &str) -> bool {
        if self.window.active_workspace_id.as_deref() == Some(id) {
            return false;
        }
        if self
            .parked_window_views
            .values()
            .any(|view| view.active_workspace_id.as_deref() == Some(id))
        {
            return false;
        }
        if self
            .pending_workspace_activation
            .values()
            .any(|target| target == id)
        {
            return false;
        }
        if self.workspace_interface_preload_active.as_deref() == Some(id) {
            return false;
        }
        // Keep the outgoing workspace cached while an uncached switch is restoring
        // so `fail_workspace_restore` can roll back without recreating it.
        if self.window.workspace_switch.is_some()
            && self
                .workspace_window_assignments
                .window(&self.current_workspace_window)
                .and_then(|host| host.active_workspace_id())
                == Some(id)
        {
            return false;
        }
        for (host_id, parked) in &self.parked_window_views {
            if parked.workspace_switch.is_some()
                && self
                    .workspace_window_assignments
                    .window(host_id)
                    .and_then(|host| host.active_workspace_id())
                    == Some(id)
            {
                return false;
            }
        }
        self.workspace_view_cache.get(id).is_some_and(|view| {
            !view.preferences_restore
                && !view.preferences_restoring
                && !view.preferences_restore_suppressed
                && view.workspace_switch.is_none()
        })
    }

    fn capture_cached_workspace_layout(
        &mut self,
        id: &str,
        cx: &App,
    ) -> Result<bool, String> {
        let captured = {
            let Some(view) = self.workspace_view_cache.get_mut(id) else {
                return Ok(false);
            };
            if !view.layout_dirty || view.preferences_restore || view.preferences_restoring {
                return Ok(false);
            }
            let Some(ws_id) = view.active_workspace_id.clone() else {
                view.layout_dirty = false;
                return Ok(false);
            };
            let mut layout = view.dock.read(cx).serialize(cx)?;
            crate::workspace_visibility::remember_focus(
                &mut layout,
                view.dock_current.as_deref(),
            );
            view.layout_dirty = false;
            (ws_id, layout)
        };
        let (ws_id, mut layout) = captured;
        let mut updated = false;
        if let Some(set) = &mut self.named_workspaces {
            if let Some(item) = set.items.iter_mut().find(|item| item.id == ws_id) {
                crate::workspace_visibility::preserve_focus_metadata(
                    &mut layout,
                    item.layout.as_ref(),
                );
                if item.layout.as_ref() != Some(&layout) {
                    item.layout = Some(layout);
                    self.workspaces_dirty = true;
                    updated = true;
                }
            }
        }
        Ok(updated)
    }

    pub(super) fn prune_orphaned_chat_panes(
        &mut self,
        candidate_pane_ids: &HashSet<String>,
        cx: &mut Context<Self>,
    ) {
        let candidate_tasks: Vec<(String, String)> = candidate_pane_ids
            .iter()
            .filter_map(|pane_id| {
                pane_id
                    .strip_prefix("chat:")
                    .map(|task_id| (pane_id.clone(), task_id.to_owned()))
            })
            .collect();
        if candidate_tasks.is_empty() {
            return;
        }
        let mut live_pane_ids = HashSet::new();
        for retained in std::iter::once(&self.window)
            .chain(self.parked_window_views.values())
            .chain(self.workspace_view_cache.values())
        {
            if let Ok(ids) = Self::active_layout_ids(retained, cx) {
                live_pane_ids.extend(ids);
            }
        }
        let mut trim_tasks = HashSet::new();
        for (pane_id, task_id) in candidate_tasks {
            if !live_pane_ids.contains(&pane_id) {
                let removed_pane = self.chat_panes.borrow_mut().remove(&task_id).is_some();
                let removed_sub = self.chat_subscriptions.remove(&task_id).is_some();
                if removed_pane || removed_sub {
                    trim_tasks.insert(task_id);
                }
            }
        }
        if !trim_tasks.is_empty() {
            self.queue_native_publication(
                PublicationChanges {
                    trim_tasks,
                    ..Default::default()
                },
                cx,
            );
        }
    }

    pub(super) fn remove_cached_workspace(&mut self, id: &str, cx: &mut Context<Self>) {
        self.workspace_interface_preload_prepared.remove(id);
        self.workspace_interface_preload_queue
            .retain(|queued| queued != id);
        let Some(removed) = self.take_cached_workspace(id) else {
            return;
        };
        let pane_ids = Self::active_layout_ids(&removed, cx).unwrap_or_default();
        drop(removed);
        self.prune_orphaned_chat_panes(&pane_ids, cx);
    }

    fn evict_cached_workspace(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let dirty_captured = match self.capture_cached_workspace_layout(id, cx) {
            Ok(updated) => updated,
            Err(error) => {
                self.preferences_error = Some(error);
                return false;
            }
        };
        let evicted_pane_ids = self
            .workspace_view_cache
            .get(id)
            .and_then(|view| Self::active_layout_ids(view, cx).ok())
            .unwrap_or_default();
        if !evicted_pane_ids.is_empty() {
            self.capture_native_drafts_for_panes(&evicted_pane_ids, cx);
        }
        let Some(evicted) = self.take_cached_workspace(id) else {
            return false;
        };
        self.workspace_interface_preload_prepared.remove(id);
        self.workspace_interface_preload_queue
            .retain(|queued| queued != id);
        drop(evicted);
        self.prune_orphaned_chat_panes(&evicted_pane_ids, cx);
        if dirty_captured {
            self.queue_preferences_save(cx);
        }
        true
    }

    pub(super) fn evict_excess_cached_workspaces(&mut self, cx: &mut Context<Self>) {
        self.evict_excess_cached_workspaces_with_limit(Self::max_cached_workspaces(), cx);
    }

    pub(super) fn evict_excess_cached_workspaces_with_limit(
        &mut self,
        max_cached: usize,
        cx: &mut Context<Self>,
    ) {
        self.sync_workspace_view_lru();
        let mut evicted_any = false;
        let mut skipped = HashSet::new();
        while self.workspace_view_cache.len() > max_cached {
            let Some(candidate) = self
                .workspace_view_lru
                .iter()
                .find(|id| !skipped.contains(id.as_str()) && self.can_evict_cached_workspace(id))
                .cloned()
            else {
                break;
            };
            if self.evict_cached_workspace(&candidate, cx) {
                evicted_any = true;
            } else {
                skipped.insert(candidate);
            }
        }
        if evicted_any {
            crate::linux_allocator::trim_heap();
        }
    }

    fn startup_preload_workspace_ids(
        ids: &[&str],
        active_id: Option<&str>,
        excluded: &HashSet<&str>,
        limit: usize,
    ) -> VecDeque<String> {
        if limit == 0 || ids.is_empty() {
            return VecDeque::new();
        }
        let active_index = active_id.and_then(|id| ids.iter().position(|item| *item == id));
        let mut ordered = Vec::with_capacity(ids.len());
        if let Some(index) = active_index {
            for distance in 1..ids.len() {
                if let Some(&id) = ids.get(index + distance) {
                    ordered.push(id);
                }
                if let Some(prev) = index.checked_sub(distance) {
                    if let Some(&id) = ids.get(prev) {
                        ordered.push(id);
                    }
                }
            }
        } else {
            ordered.extend(ids.iter().copied());
        }
        ordered
            .into_iter()
            .filter(|id| Some(*id) != active_id && !excluded.contains(*id))
            .take(limit)
            .map(str::to_owned)
            .collect()
    }

    // Overview UI belongs to the native host, rather than a parked workspace.
    fn carry_activity_overview_to(&mut self, next: &mut DesktopWindowView) {
        std::mem::swap(&mut next.activity_overview, &mut self.window.activity_overview);
        std::mem::swap(&mut next.activity_overview_subscription, &mut self.window.activity_overview_subscription);
        std::mem::swap(&mut next.activity_grid, &mut self.window.activity_grid);
        std::mem::swap(&mut next.dashboard, &mut self.window.dashboard);
        std::mem::swap(&mut next.activity_overview_open, &mut self.window.activity_overview_open);
        std::mem::swap(&mut next.activity_overview_sync, &mut self.window.activity_overview_sync);
        std::mem::swap(&mut next.activity_overview_previous_focus, &mut self.window.activity_overview_previous_focus);
    }

    fn workspace_for_emitter(&self, entity: EntityId, cx: &App) -> Option<String> {
        std::iter::once(&self.window)
            .chain(self.parked_window_views.values())
            .chain(self.workspace_view_cache.values())
            .find(|view| {
                view.dock.entity_id() == entity
                    || view.dock.read(cx).retained_entity_ids(cx).contains(&entity)
                    || view.sidebar_resize.entity_id() == entity
                    || view
                        .workspace
                        .as_ref()
                        .is_some_and(|pane| pane.entity_id() == entity)
                    || view
                        .channels
                        .as_ref()
                        .is_some_and(|pane| pane.entity_id() == entity)
                    || view
                        .terminal
                        .as_ref()
                        .is_some_and(|pane| pane.entity_id() == entity)
            })
            .and_then(|view| view.active_workspace_id.clone())
    }
    pub(super) fn capture_window_layouts(&mut self, cx: &App) -> Result<(), String> {
        let mut layouts = Vec::new();
        let mut capture = |view: &mut DesktopWindowView| -> Result<(), String> {
            if !view.preferences_restore && !view.preferences_restoring {
                if let Some(id) = &view.active_workspace_id {
                    let mut layout = view.dock.read(cx).serialize(cx)?;
                    crate::workspace_visibility::remember_focus(
                        &mut layout,
                        view.dock_current.as_deref(),
                    );
                    layouts.push((id.clone(), layout));
                    view.layout_dirty = false;
                }
            }
            Ok(())
        };
        capture(&mut self.window)?;
        for view in self.parked_window_views.values_mut() {
            capture(view)?;
        }
        for view in self.workspace_view_cache.values_mut().filter(|view| view.layout_dirty) {
            capture(view)?;
        }
        if let Some(set) = &mut self.named_workspaces {
            for (id, mut layout) in layouts {
                if let Some(item) = set.items.iter_mut().find(|item| item.id == id) {
                    crate::workspace_visibility::preserve_focus_metadata(
                        &mut layout,
                        item.layout.as_ref(),
                    );
                    if item.layout.as_ref() != Some(&layout) {
                        item.layout = Some(layout);
                        self.workspaces_dirty = true;
                    }
                }
            }
        }
        Ok(())
    }
    fn capture_outgoing_workspace_layout(&mut self, cx: &App) -> Result<(), String> {
        if self.window.preferences_restore || self.window.preferences_restoring { return Ok(()); }
        let Some(id) = self.window.active_workspace_id.clone() else { return Ok(()); };
        let mut layout = self.window.dock.read(cx).serialize(cx)?;
        crate::workspace_visibility::remember_focus(&mut layout, self.window.dock_current.as_deref());
        if let Some(item) = self.named_workspaces.as_mut().and_then(|set| set.items.iter_mut().find(|item| item.id == id)) {
            crate::workspace_visibility::preserve_focus_metadata(&mut layout, item.layout.as_ref());
            if item.layout.as_ref() != Some(&layout) {
                item.layout = Some(layout);
                self.workspaces_dirty = true;
            }
        }
        self.window.layout_dirty = false;
        Ok(())
    }
    pub(super) fn reconcile_workspace_window_assignments(&mut self) -> Result<(), String> {
        let Some(set) = &self.named_workspaces else {
            return Ok(());
        };
        self.workspace_window_assignments.reconcile(
            &set.items
                .iter()
                .map(|item| item.id.clone())
                .collect::<Vec<_>>(),
        )
    }
    pub(super) fn persist_workspace_window_assignments(
        &mut self,
        flush: bool,
    ) -> Result<(), String> {
        self.reconcile_workspace_window_assignments()?;
        window_state::save_workspace_windows(&self.workspace_window_assignments, flush)
    }
    fn active_layout_ids(view: &DesktopWindowView, cx: &App) -> Result<HashSet<String>, String> {
        Ok(view.dock.read(cx).layout_pane_ids(cx))
    }
    fn preflight_workspace_view(
        &self,
        view: &DesktopWindowView,
        target: &WorkspaceWindowId,
        cx: &App,
    ) -> Result<(), String> {
        let ids = Self::active_layout_ids(view, cx)?;
        for (id, other) in &self.parked_window_views {
            if id == target {
                continue;
            }
            let other_ids = Self::active_layout_ids(other, cx)?;
            if ids.intersection(&other_ids).any(|id| {
                id.starts_with("chat:") || id.starts_with("browser:") || id.starts_with("draft:")
            }) {
                return Err("This workspace shares a live pane with another window. Close that duplicate pane before moving the workspace.".into());
            }
        }
        Ok(())
    }
    fn rehost_workspace_view(
        view: &mut DesktopWindowView,
        browser: Option<&Entity<BrowserPane>>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<(), String> {
        let destination = window.window_handle().window_id();
        // Hiding a retained workspace does not change its native owner. Keep
        // focus, transcript caches, children and queued frame probes intact.
        if view.native_host == destination { return Ok(()); }
        let ids = view.dock.read(cx).retained_browser_ids();
        if let Some(browser) = browser {
            browser.read(cx).preflight_tab_transfer(&ids, window, cx)?;
        } else if !ids.is_empty() {
            return Err("The browser manager is unavailable; the workspace was not moved.".into());
        }
        if let Some(browser) = browser {
            browser.update(cx, |browser, cx| {
                browser.transfer_tabs_to_window(&ids, window, cx)
            })?;
        }
        view.dock
            .update(cx, |dock, cx| dock.rehost_to_window(window, cx))?;
        for (_, content) in view.dock.read(cx).retained_content_views(cx) {
            if let Ok(pane) = content.clone().downcast::<chat::ChatPane>() {
                pane.update(cx, |pane, cx| pane.rehost_to_window(window, cx))?;
            } else if let Ok(pane) = content
                .clone()
                .downcast::<draft_creation::DraftCreationPane>()
            {
                pane.update(cx, |pane, cx| pane.rehost_to_window(window, cx))?;
            } else if let Ok(pane) = content.clone().downcast::<neovim::NeovimPane>() {
                pane.update(cx, |pane, cx| pane.rehost_to_window(window, cx))?;
            } else if let Ok(pane) = content.downcast::<terminal::TerminalPane>() {
                pane.update(cx, |pane, cx| pane.rehost_to_window(window, cx))?;
            }
        }
        cx.rehost_entity_window(view.sidebar_resize.entity_id(), window)
            .map_err(|error| error.to_string())?;
        macro_rules! pin_optional {($($field:ident),* $(,)?)=>{$(if let Some(entity)=&view.$field {
            cx.rehost_entity_window(entity.entity_id(),window).map_err(|error|error.to_string())?;
        })*}}
        pin_optional!(
            palette,
            draft_creation,
            workspace,
            archives,
            mail,
            channels,
            terminal,
            usage,
            sidebar_usage,
            workspace_usage_rings,
            workspace_resource_graph,
            workspace_clock,
            notification_bell,
            admin_activity,
            schedules,
            agent_editor,
            subagents,
            git
        );
        for entity in view.neovim_sessions.values() {
            cx.rehost_entity_window(entity.entity_id(), window)
                .map_err(|error| error.to_string())?;
        }
        if let Some(settings) = &mut view.native_settings {
            settings.rehost_to_window(window, cx)?;
        }
        view._activation_subscription.take();
        view.applied_style = None;
        view.applied_window_surface = None;
        view.sidebar_motion.cancel();
        view.sidebar_motion_frame_pending = false;
        view.dock.update(cx, |dock, cx| {
            dock.set_shown(!session_lock::locked(cx), window, cx)
        });
        view.native_host = destination;
        Ok(())
    }
    fn create_workspace_host(
        &mut self,
        id: &WorkspaceWindowId,
        placement_id: &WorkspaceWindowId,
        cx: &mut Context<Self>,
    ) -> Result<AnyWindowHandle, String> {
        if let Some(host) = self.window_hosts.get(id) {
            return Ok(host.handle);
        }
        let weak = cx.weak_entity();
        let host_id = id.clone();
        let placement_id = placement_id.clone();
        let ready = Rc::new(std::cell::Cell::new(false));
        let initial_ready = ready.clone();
        let (handle, root) = gpui_kit::open_window(
            WindowOptions {
                display_id: window_state::display_id_for(&placement_id, cx),
                window_bounds: Some(window_state::initial_for(&placement_id, cx).unwrap_or_else(
                    || {
                        WindowBounds::Windowed(Bounds::centered(
                            None,
                            size(gpui_kit::px(1000.), gpui_kit::px(760.)),
                            cx,
                        ))
                    },
                )),
                focus: false,
                app_owns_titlebar_drag: true,
                app_id: Some(monitter_lib::experimental_desktop::APP_ID.into()),
                window_min_size: Some(size(
                    gpui_kit::px(window_state::MIN_WINDOW_WIDTH),
                    gpui_kit::px(window_state::MIN_WINDOW_HEIGHT),
                )),
                titlebar: Some(TitlebarOptions {
                    title: Some("Monitter".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(gpui_kit::px(12.), gpui_kit::px(22.))),
                }),
                ..Default::default()
            },
            cx,
            move |window, cx| {
                window_state::restore_native_for(&placement_id, window, cx);
                let close_weak = weak.clone();
                let close_id = host_id.clone();
                let close_ready = initial_ready.clone();
                window.on_window_should_close(cx, move |window, cx| {
                    if !close_ready.get() {
                        return false;
                    }
                    close_weak
                        .update(cx, |desktop, cx| {
                            desktop.request_workspace_window_close(&close_id, window, cx)
                        })
                        .unwrap_or(true)
                });
                cx.new(|cx| {
                    let desktop = weak
                        .upgrade()
                        .expect("Desktop remains retained while opening a workspace host");
                    let observer = cx.observe(&desktop, |_, _, cx| cx.notify());
                    let bounds_id = host_id.clone();
                    let bounds_weak = weak.clone();
                    let bounds_ready = initial_ready.clone();
                    let bounds = cx.observe_window_bounds(window, move |_, window, cx| {
                        if !bounds_ready.get() {
                            return;
                        }
                        window_state::save_for(&bounds_id, window, cx);
                        let _ = bounds_weak.update(cx, |desktop, cx| {
                            desktop.with_workspace_window(window, cx, |desktop, window, cx| {
                                desktop.refresh_wallpaper(window, cx)
                            })
                        });
                    });
                    let activation_weak = weak.clone();
                    let activation_ready = initial_ready.clone();
                    let activation = cx.observe_window_activation(window, move |_, window, cx| {
                        if !activation_ready.get() {
                            return;
                        }
                        let _ = activation_weak.update(cx, |desktop, cx| {
                            desktop.with_workspace_window(window, cx, |desktop, window, cx| {
                                desktop.refresh_dock_focus_chrome(window, cx);
                                if window.is_window_active() {
                                    desktop.refresh_wallpaper(window, cx);
                                } else {
                                    if !cx.has_platform_owned_drag() {
                                        cx.stop_active_drag(window);
                                    }
                                }
                            })
                        });
                    });
                    #[cfg(target_os = "linux")]
                    let visibility = {
                        let weak = weak.clone();
                        let ready = initial_ready.clone();
                        cx.observe_window_visibility(window, move |_, _, window, cx| {
                            if ready.get() {
                                let _ = weak.update(cx, |desktop, cx| {
                                    desktop.with_workspace_window(window, cx, |desktop, window, cx| {
                                        desktop.refresh_dock_focus_chrome(window, cx);
                                    });
                                });
                            }
                        })
                    };
                    WorkspaceWindowRoot {
                        desktop: weak,
                        ready: initial_ready,
                        _desktop_observer: observer,
                        _host_observers: vec![bounds, activation,
                            #[cfg(target_os = "linux")]
                            visibility,
                        ],
                    }
                })
            },
        )
        .map_err(|error| format!("Cannot open workspace window: {error}"))?;
        // Kit installs its component window state after the content constructor
        // returns. Dialog and popup configuration must use that initialized
        // state, just as it does in the primary window.
        let native: AnyWindowHandle = handle.into();
        native
            .update(cx, |_, window, cx| dialog_backdrop::install(window, cx))
            .map_err(|error| format!("Cannot configure workspace window: {error}"))?;
        let pending_root = root.downgrade();
        self.window_hosts.insert(
            id.clone(),
            WorkspaceHost {
                handle: native,
                root: Some(root),
            },
        );
        cx.defer(move |cx| {
            let _ = pending_root.update(cx, |_, cx| {
                ready.set(true);
                cx.notify();
            });
        });
        Ok(native)
    }
    pub(super) fn request_detach_workspace(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.workspace_ready()
            || self.window.preferences_open
            || self.workspace_window_transfer
            || session_lock::locked(cx)
        {
            return;
        }
        if self.window.active_workspace_id.as_deref() != Some(&id) {
            self.window.pending_detach_workspace = Some(id.clone());
            self.switch_named_workspace(id, window, cx);
            return;
        }
        if let Err(error) = self.detach_active_workspace(window, cx) {
            self.window.error = Some(error);
            cx.notify();
        }
    }
    fn detach_active_workspace(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let id = self
            .window
            .active_workspace_id
            .clone()
            .ok_or("Choose a workspace to move.")?;
        self.reconcile_workspace_window_assignments()?;
        let mut assignments = self.workspace_window_assignments.clone();
        let destination = assignments.detach_workspace(&id)?;
        self.capture_native_drafts(cx);
        self.capture_window_layouts(cx)?;
        self.window
            .dock
            .update(cx, |dock, cx| dock.retain_displayed_panels(cx))?;
        self.preflight_workspace_view(&self.window, &destination, cx)?;
        let handle = self.create_workspace_host(&destination, &destination, cx)?;
        match self.transfer_current_workspace(&destination, assignments, window, cx) {
            Ok(()) => {
                let _ = handle.update(cx, |_, window, _| window.activate_window());
                Ok(())
            }
            Err(error) => {
                self.window_hosts.remove(&destination);
                let _ = handle.update(cx, |_, window, _| { crate::pane_blur_regions::remove(window); window.remove_window(); });
                Err(error)
            }
        }
    }
    fn transfer_current_workspace(
        &mut self,
        target: &WorkspaceWindowId,
        assignments: WorkspaceWindowState,
        source_window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if target == &self.current_workspace_window {
            return Ok(());
        }
        let workspace_id = self
            .window
            .active_workspace_id
            .clone()
            .ok_or("No workspace is selected.")?;
        let handle = self
            .window_hosts
            .get(target)
            .ok_or("The destination window is unavailable.")?
            .handle;
        if self
            .parked_window_views
            .get(target)
            .is_some_and(|view| view.preferences_open)
        {
            return Err(
                "Close Preferences in the destination window before moving a workspace.".into(),
            );
        }
        self.validate_workspace_assignments(&assignments, cx)?;
        self.capture_native_drafts(cx);
        self.capture_window_layouts(cx)?;
        self.window
            .dock
            .update(cx, |dock, cx| dock.retain_displayed_panels(cx))?;
        if let Some(previous) = self.parked_window_views.get(target) {
            previous
                .dock
                .update(cx, |dock, cx| dock.retain_displayed_panels(cx))?;
        }
        let browser = self.browser.clone();
        let browser_ids = self.window.dock.read(cx).retained_browser_ids();
        handle
            .update(cx, |_, window, cx| {
                if let Some(browser) = &browser {
                    browser
                        .read(cx)
                        .preflight_tab_transfer(&browser_ids, window, cx)
                } else if browser_ids.is_empty() {
                    Ok(())
                } else {
                    Err("The browser manager is unavailable.".into())
                }
            })
            .map_err(|error| error.to_string())??;
        let next = assignments
            .window(&self.current_workspace_window)
            .and_then(|window| window.active_workspace_id())
            .map(str::to_owned);
        if let Some(replacement) = next
            .as_ref()
            .and_then(|id| self.workspace_view_cache.get(id))
        {
            if let Some(browser) = &browser {
                browser.read(cx).preflight_tab_transfer(
                    &replacement.dock.read(cx).retained_browser_ids(),
                    source_window,
                    cx,
                )?;
            }
        }
        let mut replacement = next
            .as_ref()
            .and_then(|id| self.take_cached_workspace(id));
        let needs_restore = replacement.is_none() && next.is_some();
        let mut replacement = replacement.take().unwrap_or_else(|| {
            Self::create_workspace_view(
                self.chat_panes.clone(),
                self.draft_panes.clone(),
                Sidebar::Chats,
                source_window,
                cx,
            )
        });
        replacement.active_workspace_id = next.clone();
        self.workspace_window_transfer = true;
        self.window
            .dock
            .update(cx, |dock, cx| dock.set_shown(false, source_window, cx));
        self.carry_activity_overview_to(&mut replacement);
        let mut incoming = std::mem::replace(&mut self.window, replacement);
        let moved = handle
            .update(cx, |_, window, cx| {
                Self::rehost_workspace_view(&mut incoming, browser.as_ref(), window, cx)
            })
            .map_err(|error| error.to_string())
            .and_then(|result| result);
        if let Err(error) = moved {
            let rollback =
                Self::rehost_workspace_view(&mut incoming, browser.as_ref(), source_window, cx);
            self.carry_activity_overview_to(&mut incoming);
            let replacement = std::mem::replace(&mut self.window, incoming);
            if !needs_restore {
                if let Some(id) = next {
                    self.insert_cached_workspace(id, replacement, cx);
                }
            }
            self.workspace_window_transfer = false;
            return Err(match rollback {
                Ok(()) => error,
                Err(rollback) => format!(
                    "{error}. Returning the workspace to its source also failed: {rollback}"
                ),
            });
        }
        // No fallible operation below this point may remove the destination.
        // Both live views remain retained after the ownership commit.
        if let Some(mut previous) = self.parked_window_views.remove(target) {
            incoming.activity_overview = previous.activity_overview.take();
            incoming.activity_overview_subscription = previous.activity_overview_subscription.take();
            incoming.activity_grid = previous.activity_grid.take();
            incoming.dashboard = previous.dashboard.take();
            incoming.activity_overview_open = std::mem::take(&mut previous.activity_overview_open);
            incoming.activity_overview_sync = previous.activity_overview_sync.take();
            incoming.activity_overview_previous_focus = previous.activity_overview_previous_focus.take();
            let _ = handle.update(cx, |_, window, cx| {
                previous
                    .dock
                    .update(cx, |dock, cx| dock.set_shown(false, window, cx))
            });
            if let Some(old_id) = previous.active_workspace_id.clone() {
                self.insert_cached_workspace(old_id, previous, cx);
            }
        }
        self.parked_window_views.insert(target.clone(), incoming);
        self.workspace_window_assignments = assignments;
        if let Some(set) = &mut self.named_workspaces {
            set.active_id = next.clone().unwrap_or_default();
        }
        self.workspace_window_transfer = false;
        if let Some(next) = next {
            if needs_restore {
                self.window.workspace_switch = Some(next);
                self.window.preferences_restore = true;
                self.restore_preferences(source_window, cx);
            } else {
                if let Err(error) =
                    Self::rehost_workspace_view(&mut self.window, browser.as_ref(), source_window, cx)
                {
                    self.window.error = Some(error);
                }
                Self::set_sidebar_usage_visible(&self.window, true, cx);
            }
        }
        self.evict_excess_cached_workspaces(cx);
        self.workspaces_dirty = true;
        if let Err(error) = self.persist_workspace_window_assignments(false) {
            self.preferences_error = Some(error);
        }
        self.queue_preferences_save(cx);
        cx.notify();
        eprintln!("[workspace-window] operation=transfer workspace={workspace_id} result=success");
        if self.window.active_workspace_id.is_none() {
            let source = self.current_workspace_window.clone();
            let target = target.clone();
            let handle = source_window.window_handle();
            let weak = cx.weak_entity();
            cx.defer(move |cx| {
                // A close action can already have removed this host. Recheck
                // after dispatch; no failed or cancelled drag reaches here.
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = weak.update(cx, |desktop, cx| {
                        if desktop.window_hosts.contains_key(&source) {
                            desktop.retire_empty_workspace_host(&source, &target, window, cx);
                        }
                    });
                });
            });
        }
        Ok(())
    }
    fn retire_empty_workspace_host(
        &mut self,
        source: &WorkspaceWindowId,
        target: &WorkspaceWindowId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let empty = if &self.current_workspace_window == source {
            self.window.active_workspace_id.is_none()
        } else {
            self.parked_window_views.get(source).is_some_and(|view| view.active_workspace_id.is_none())
        };
        if !empty || self.closing {
            return;
        }
        let Some(handle) = self.window_hosts.get(target).map(|host| host.handle) else {
            return;
        };
        let mut assignments = self.workspace_window_assignments.clone();
        if assignments.retire_empty_window(source, target).is_err() {
            return;
        }
        if source == self.workspace_window_assignments.primary_window_id() {
            let lock = self.session_lock.clone();
            let controller = cx.entity_id();
            let result = handle.update(cx, |_, destination, cx| {
                lock.update(cx, |lock, cx| lock.rehost_to_window(destination, cx))?;
                cx.rehost_entity_window(controller, destination).map_err(|error| error.to_string())
            }).map_err(|error| error.to_string()).and_then(|result| result);
            if let Err(error) = result {
                self.preferences_error = Some(error);
                cx.notify();
                return;
            }
        }
        if &self.current_workspace_window == source {
            let Some(view) = self.parked_window_views.remove(target) else { return; };
            self.window = view;
            self.current_workspace_window = target.clone();
        }
        self.workspace_window_assignments = assignments;
        self.parked_window_views.remove(source);
        self.window_hosts.remove(source);
        if let Some(set) = &mut self.named_workspaces {
            set.active_id = self.window.active_workspace_id.clone().unwrap_or_default();
        }
        vim_command::forget_window(window.window_handle().window_id(), cx);
        if let Err(error) = self.persist_workspace_window_assignments(false) {
            self.preferences_error = Some(error);
        }
        crate::pane_blur_regions::remove(window);
        window.remove_window();
        cx.notify();
    }
    fn validate_workspace_assignments(
        &self,
        assignments: &WorkspaceWindowState,
        cx: &App,
    ) -> Result<(), String> {
        let Some(set) = &self.named_workspaces else {
            return Err("Workspace preferences are not loaded.".into());
        };
        let mut live = HashMap::<String, WorkspaceWindowId>::new();
        for item in &set.items {
            let Some(host) = assignments.window_for_workspace(&item.id) else {
                continue;
            };
            let ids = if self.window.active_workspace_id.as_deref() == Some(&item.id) {
                self.window.dock.read(cx).layout_pane_ids(cx)
            } else if let Some(view) = self
                .parked_window_views
                .values()
                .chain(self.workspace_view_cache.values())
                .find(|view| view.active_workspace_id.as_deref() == Some(&item.id))
            {
                view.dock.read(cx).layout_pane_ids(cx)
            } else {
                item.layout.as_ref().map(docking::DockWorkspace::saved_ids)
                    .transpose()?.unwrap_or_default().into_iter().collect()
            };
            for id in ids {
                if !(id.starts_with("chat:")
                    || id.starts_with("browser:")
                    || id.starts_with("draft:"))
                {
                    continue;
                }
                if live.get(&id).is_some_and(|other| other != host) {
                    return Err("A chat or browser pane is included in workspaces on different windows. Remove the duplicate pane from one workspace before moving it.".into());
                }
                live.insert(id, host.clone());
            }
        }
        Ok(())
    }
    pub(super) fn focus_workspace_owner(&self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(host) = self.workspace_window_assignments.window_for_workspace(id) else {
            return false;
        };
        if host == &self.current_workspace_window {
            return false;
        }
        if let Some(handle) = self.window_hosts.get(host).map(|host| host.handle) {
            let weak = cx.weak_entity();
            let id = id.to_owned();
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = weak.update(cx, |desktop, cx| {
                        desktop.with_workspace_window(window, cx, |desktop, window, cx| {
                            desktop.switch_named_workspace(id, window, cx);
                            window.activate_window();
                        })
                    });
                });
            });
        }
        true
    }
    pub(super) fn activate_retained_workspace(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<bool, String> {
        if !self.workspace_view_cache.contains_key(id) {
            return Ok(false);
        }
        let content_ready = self.retained_workspace_content_ready(id, window, cx);
        if self.workspace_view_cache.get(id).is_some_and(|view|
            view.preferences_restore || view.preferences_restoring || view.preferences_restore_suppressed
        ) || (!content_ready
            && !self.workspace_view_cache.get(id).is_some_and(|view|
                view.transcript_preload_deferred && view.transcript_preload.as_ref().is_some_and(VecDeque::is_empty))) {
            return Ok(false);
        }
        let outgoing_ids = self.window.dock.read(cx).layout_pane_ids(cx);
        self.capture_native_drafts_for_panes(&outgoing_ids, cx);
        self.capture_outgoing_workspace_layout(cx)?;
        self.validate_workspace_assignments(&self.workspace_window_assignments, cx)?;
        self.window
            .dock
            .update(cx, |dock, cx| dock.retain_displayed_panels(cx))?;
        let mut next = self
            .take_cached_workspace(id)
            .expect("Retained workspace was checked");
        next.transcript_preload_deferred = !content_ready;
        let browser = self.browser.clone();
        // A pointer selection already focused the workspace tab during mouse
        // down. Only preserve an input focus that still belongs to the dock;
        // otherwise the target's remembered pane supplies its native focus.
        self.window.retained_focus = self.window.dock.read(cx).focused_pane_id(window, cx)
            .and_then(|_| window.focused(cx));
        self.window
            .dock
            .update(cx, |dock, cx| dock.set_shown(false, window, cx));
        if let Err(error) = Self::rehost_workspace_view(&mut next, browser.as_ref(), window, cx) {
            self.insert_cached_workspace(id.to_owned(), next, cx);
            self.window.dock.update(cx, |dock, cx| {
                dock.set_shown(!session_lock::locked(cx), window, cx)
            });
            return Err(error);
        }
        next.pending_workspace_transfer = self.window.pending_workspace_transfer.take();
        next.pending_detach_workspace = self.window.pending_detach_workspace.take();
        next.pending_sidebar_task = self.window.pending_sidebar_task.take();
        next.pending_notification_read = self.window.pending_notification_read.take();
        next.sidebar_task_navigation_scheduled =
            std::mem::take(&mut self.window.sidebar_task_navigation_scheduled);
        let removal = self.window.pending_workspace_removal.take();
        self.carry_activity_overview_to(&mut next);
        let old = std::mem::replace(&mut self.window, next);
        if let Some(id) = old.active_workspace_id.clone() {
            // This outgoing view was already presented. A later selection can
            // mount its retained content without repeating cold preparation.
            self.insert_cached_workspace(id.clone(), old, cx);
            if self.retained_workspace_content_ready(&id, window, cx) {
                self.workspace_interface_preload_prepared.insert(id.clone());
            } else {
                self.workspace_interface_preload_prepared.remove(&id);
            }
        }
        if let Some(set) = &mut self.named_workspaces {
            if let Some(removal) = &removal {
                monitter_gpui_desktop::workspace_order::remove(set, removal);
            }
            set.active_id = id.to_owned();
            // The selected workspace is shared even if neither dock changed.
            self.workspaces_dirty = true;
        }
        if let Some(removal) = removal {
            self.remove_cached_workspace(&removal, cx);
        }
        self.reconcile_workspace_window_assignments()?;
        self.workspace_window_assignments
            .set_active_workspace(&self.current_workspace_window, id)?;
        self.evict_excess_cached_workspaces(cx);
        self.window
            .dock
            .update(cx, |dock, cx| dock.set_shown(true, window, cx));
        Self::set_sidebar_usage_visible(&self.window, true, cx);
        if self.window.pending_sidebar_task.is_none() {
            if let Some(focus) = &self.window.retained_focus {
                window.focus(focus, cx);
            } else if let Some(id) = self.window.dock_current.clone() {
                self.window.dock.update(cx, |dock, cx| { dock.focus(&id, window, cx); });
            }
        }
        crate::workspace_timing::shell_ready(window, cx);
        if !self.window.transcript_preload_deferred {
            crate::workspace_timing::content_ready(window, cx);
        }
        if self.window.transcript_preload_deferred || crate::workspace_timing::enabled() {
            let visible = self.window.dock.read(cx).visible_pane_ids(cx);
            if self.window.transcript_preload_deferred {
                self.window.dock.update(cx, |dock, _| dock.await_visible_content(visible.clone()));
            }
            crate::workspace_timing::mount(window, self.window.dock.entity_id(), visible, cx);
        }
        if let Err(error) = self.persist_workspace_window_assignments(false) {
            self.preferences_error = Some(error);
        }
        self.queue_preferences_save(cx);
        cx.notify();
        Ok(true)
    }

    pub(super) fn retained_workspace_content_ready(&self, id: &str, window: &Window, cx: &App) -> bool {
        let Some(view) = self.workspace_view_cache.get(id) else { return false; };
        if view.preferences_restore || view.preferences_restoring || view.preferences_restore_suppressed { return false; }
        // Non-chat panes are fully constructed by shell restore. Transcript
        // preparation is a separate stage only for visible chat contents.
        let visible = view.dock.read(cx).visible_pane_ids(cx);
        view.dock.read(cx).retained_content_views(cx).into_iter()
            .filter(|(pane_id, _)| visible.contains(pane_id))
            .all(|(_, content)| match content.downcast::<chat::ChatPane>() {
                Ok(chat) => chat.read(cx).transcript_viewport_ready(window, cx),
                Err(_) => true,
            })
    }

    /// Hidden publications can stale a prepared transcript after idle preload
    /// has finished. Requeue only affected visible chats before the user clicks
    /// their workspace, using the existing bounded per-frame preparation path.
    pub(super) fn requeue_stale_retained_workspaces(
        &mut self,
        changed_tasks: &HashSet<String>,
        cx: &mut Context<Self>,
    ) {
        if changed_tasks.is_empty() { return; }
        let stale = self.workspace_view_cache.iter().filter_map(|(id, view)| {
            let dock = view.dock.read(cx);
            let visible = dock.visible_pane_ids(cx);
            dock.retained_content_views(cx).into_iter().any(|(pane_id, content)| {
                visible.contains(&pane_id)
                    && pane_id.strip_prefix("chat:").is_some_and(|task| changed_tasks.contains(task))
                    && content.downcast::<chat::ChatPane>().is_ok_and(|pane|
                        pane.read(cx).retained_transcript_inputs_stale())
            }).then(|| id.clone())
        }).collect::<Vec<_>>();
        let mut hosts = HashSet::new();
        for id in stale {
            self.workspace_interface_preload_prepared.remove(&id);
            if let Some(view) = self.workspace_view_cache.get_mut(&id) {
                view.transcript_preload = None;
                view.transcript_preload_deferred = false;
            }
            if self.workspace_interface_preload_active.as_deref() != Some(id.as_str())
                && !self.workspace_interface_preload_queue.contains(&id)
            {
                self.workspace_interface_preload_queue.push_back(id.clone());
            }
            if let Some(host) = self.workspace_window_assignments.window_for_workspace(&id) {
                hosts.insert(host.clone());
            }
        }
        for host in hosts {
            self.schedule_workspace_interface_host(&host, cx);
        }
    }

    pub(super) fn trace_retained_workspace_readiness(&self, id: &str, window: &Window, cx: &App) {
        let Some(view) = self.workspace_view_cache.get(id) else {
            crate::workspace_timing::readiness("view_absent", 0);
            return;
        };
        if view.preferences_restore || view.preferences_restoring || view.preferences_restore_suppressed {
            crate::workspace_timing::readiness("preferences_pending", 0);
            return;
        }
        let visible = view.dock.read(cx).visible_pane_ids(cx);
        for (pane_id, content) in view.dock.read(cx).retained_content_views(cx) {
            if !visible.contains(&pane_id) { continue; }
            if let Ok(chat) = content.downcast::<chat::ChatPane>() {
                let (reason, rows) = chat.read(cx).transcript_viewport_readiness_diagnostic(window, cx);
                if reason != "ready" { crate::workspace_timing::readiness(reason, rows); }
            }
        }
    }

    pub(super) fn start_saved_workspace_interfaces(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.workspace_interface_preload_queue.is_empty()
            || self.workspace_interface_preload_active.is_some()
            || self.startup_pending
        {
            return;
        }
        let preload_limit = Self::max_cached_workspaces().min(2);
        if preload_limit == 0 {
            return;
        }
        let Some(set) = self.named_workspaces.as_ref() else { return; };
        let active_id = self.window.active_workspace_id.as_deref();
        let parked_active: HashSet<&str> = self
            .parked_window_views
            .values()
            .filter_map(|view| view.active_workspace_id.as_deref())
            .collect();
        let ids: Vec<&str> = set.items.iter().map(|item| item.id.as_str()).collect();
        self.workspace_interface_preload_queue =
            Self::startup_preload_workspace_ids(&ids, active_id, &parked_active, preload_limit);
        if !self.workspace_interface_preload_queue.is_empty() {
            self.schedule_saved_workspace_interface_tick(window, cx);
        }
    }

    pub(super) fn prioritize_workspace_interface(&mut self, target: &str) {
        let Some(active) = self.workspace_interface_preload_active.clone().filter(|id| id != target) else { return; };
        // Suspend an ancillary session lookup without waiting for its IPC. Its
        // captured generation makes the eventual callback harmless; the saved
        // restore intent resumes after the requested viewport is ready.
        if let Some(view) = self.workspace_view_cache.get_mut(&active) {
            if view.preferences_restore || view.preferences_restoring {
                view.preferences_restore_generation = view.preferences_restore_generation.wrapping_add(1);
                view.preferences_restore = true;
                view.preferences_restoring = false;
                view.preferences_restore_suppressed = false;
            }
            // Resume idle transcript preparation after the requested switch.
            self.workspace_interface_preload_queue.push_back(active);
        }
        self.workspace_interface_preload_active = None;
    }

    pub(super) fn schedule_saved_workspace_interface_tick(
        &mut self,
        window: &Window,
        cx: &Context<Self>,
    ) {
        let host = self.current_workspace_window.clone();
        if !self.workspace_interface_tick_hosts.insert(host.clone()) { return; }
        let tick_started = Rc::new(std::cell::Cell::new(false));
        let frame_started = tick_started.clone();
        let weak = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            if frame_started.replace(true) { return; }
            let _ = weak.update(cx, |desktop, cx| {
                desktop.workspace_interface_tick_hosts.remove(&host);
                desktop.with_workspace_window(window, cx, |desktop, window, cx| {
                    desktop.advance_saved_workspace_interface_preload(window, cx)
                });
            });
        });
        // A retained window can be occluded while its workspace is requested.
        // Keep its bounded preparation queue moving without requiring a paint.
        self.spawn_workspace_host(window, cx, async move |view, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(32)).await;
            if tick_started.replace(true) { return; }
            let _ = view.update_in(cx, |desktop, window, cx| {
                desktop.workspace_interface_tick_hosts.remove(&desktop.current_workspace_window);
                desktop.advance_saved_workspace_interface_preload(window, cx);
            });
        }).detach();
    }

    fn schedule_workspace_interface_host(&self, host: &WorkspaceWindowId, cx: &mut Context<Self>) {
        let Some(handle) = self.window_hosts.get(host).map(|host| host.handle) else { return; };
        let weak = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = weak.update(cx, |desktop, cx| {
                    desktop.with_workspace_window(window, cx, |desktop, window, cx| {
                        desktop.schedule_saved_workspace_interface_tick(window, cx)
                    });
                });
            });
        });
    }

    fn advance_saved_workspace_interface_preload(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Construction and native transcript resources belong to the assigned
        // host. A global warmup queue can be advanced by any window's frame.
        if !self.pending_workspace_activation.contains_key(&self.current_workspace_window) {
            let target = self.workspace_interface_preload_active.as_ref()
                .or_else(|| self.workspace_interface_preload_queue.front());
            if let Some(host) = target.and_then(|id| self.workspace_window_assignments.window_for_workspace(id))
                .filter(|host| *host != &self.current_workspace_window).cloned()
            {
                self.schedule_workspace_interface_host(&host, cx);
                return;
            }
        }
        if self.window.workspace_switch.is_some()
            || self.window.preferences_restore
            || self.window.preferences_restoring
        {
            self.schedule_saved_workspace_interface_tick(window, cx);
            return;
        }
        for id in std::mem::take(&mut self.workspace_interface_preload_failed) {
            self.remove_cached_workspace(&id, cx);
            if self.pending_workspace_activation.get(&self.current_workspace_window) == Some(&id) {
                crate::workspace_timing::failed(window, cx);
            }
            if self.pending_workspace_activation.values().any(|target| target == &id) {
                self.pending_workspace_activation.retain(|_, target| target.as_str() != id.as_str());
                self.preferences_error = Some("Workspace preparation failed. Select it again to retry.".into());
            }
            if self.workspace_interface_preload_active.as_deref() == Some(id.as_str()) {
                self.workspace_interface_preload_active = None;
            }
        }
        if let Some(id) = self.pending_workspace_activation.get(&self.current_workspace_window).cloned() {
            if self.focus_workspace_owner(&id, cx) {
                self.pending_workspace_activation.remove(&self.current_workspace_window);
                crate::workspace_timing::cancel(window, cx);
                return;
            }
            if !self.workspace_selection_ready() {
                if !self.closing && !self.preferences_blocked {
                    self.schedule_saved_workspace_interface_tick(window, cx);
                }
                return;
            }
            let waiting_for_history = self.workspace_view_cache.get(&id)
                .and_then(|view| view.transcript_preload.as_ref())
                .is_some_and(|queue| !queue.is_empty() && queue.iter().all(|pane| pane.read(cx).history_warmup_pending));
            if waiting_for_history {
                // An explicit selection must not wait for background history
                // IPC before showing an already restored native workspace.
                // Its visible panes will own content readiness after mounting.
                if let Some(view) = self.workspace_view_cache.get_mut(&id) {
                    view.transcript_preload_deferred = true;
                    if let Some(queue) = view.transcript_preload.as_mut() {
                        queue.clear();
                    }
                }
            }
            self.prioritize_workspace_interface(&id);
            if self.workspace_interface_preload_active.as_deref() != Some(id.as_str())
                && !self.workspace_interface_preload_prepared.contains(&id)
            {
                self.workspace_interface_preload_queue.retain(|queued| queued != &id);
                self.workspace_interface_preload_queue.push_front(id.clone());
            }
            let ready = self.workspace_view_cache.get(&id).is_some_and(|view|
                !view.preferences_restore && !view.preferences_restoring && !view.preferences_restore_suppressed);
            if ready {
                crate::workspace_timing::shell_ready(window, cx);
                match self.activate_retained_workspace(&id, window, cx) {
                    Ok(true) => {
                        self.pending_workspace_activation.remove(&self.current_workspace_window);
                        if self.workspace_interface_preload_active.as_deref() == Some(id.as_str()) {
                            self.workspace_interface_preload_active = None;
                        }
                        self.workspace_interface_preload_queue.retain(|queued| queued != &id);
                        self.schedule_saved_workspace_interface_tick(window, cx);
                        return;
                    },
                    Err(error) => { self.preferences_error = Some(error); self.pending_workspace_activation.remove(&self.current_workspace_window); crate::workspace_timing::failed(window, cx); },
                    Ok(false) => {},
                }
            }
        }
        if let Some(id) = self.workspace_interface_preload_active.clone() {
            if let Some(host) = self.workspace_window_assignments.window_for_workspace(&id)
                .filter(|host| *host != &self.current_workspace_window).cloned()
            {
                self.schedule_workspace_interface_host(&host, cx);
                return;
            }
            let browser = self.browser.clone();
            if let Some(view) = self.workspace_view_cache.get_mut(&id) {
                if view.native_host != window.window_handle().window_id() {
                    if let Err(error) = Self::rehost_workspace_view(view, browser.as_ref(), window, cx) {
                        self.preferences_error = Some(error);
                        self.workspace_interface_preload_failed.insert(id);
                        self.schedule_saved_workspace_interface_tick(window, cx);
                        return;
                    }
                    view.dock.update(cx, |dock, cx| dock.set_shown(false, window, cx));
                }
            }
            // Projection and native-state revisions can differ when the first
            // restore is attempted. Retry the retained intent after publication.
            if self.workspace_view_cache.get(&id).is_some_and(|view| view.preferences_restore && !view.preferences_restoring) {
                let _ = self.with_retained_workspace(Some(&id), window, cx, |desktop, window, cx| {
                    desktop.restore_preferences(window, cx);
                });
            }
            let Some(view) = self.workspace_view_cache.get(&id) else {
                self.workspace_interface_preload_active = None;
                self.schedule_saved_workspace_interface_tick(window, cx);
                return;
            };
            if view.preferences_restore || view.preferences_restoring || view.preferences_restore_suppressed {
                self.schedule_saved_workspace_interface_tick(window, cx);
                return;
            }
            // Shell readiness and visible transcript grouping are distinct.
            // Prepare one bounded page per frame without rendering a hidden
            // pane or constructing its transcript row entities.
            if !self.workspace_interface_preload_prepared.contains(&id) {
                let visible = self.workspace_view_cache.get(&id).unwrap().dock.read(cx).visible_pane_ids(cx);
                let view = self.workspace_view_cache.get_mut(&id).unwrap();
                let queue = view.transcript_preload.get_or_insert_with(|| {
                    view.dock.read(cx).retained_content_views(cx).into_iter()
                        .filter(|(pane_id, _)| visible.contains(pane_id))
                        .filter_map(|(_, content)| content.downcast::<chat::ChatPane>().ok())
                        .collect()
                });
                // A slow history request in one split must not stop another
                // visible split from preparing its retained renderer.
                if let Some(index) = queue.iter().position(|pane| !pane.read(cx).history_warmup_pending) {
                    let pane = queue.remove(index).expect("Preparation index was checked");
                    if !pane.update(cx, |pane, cx| pane.prepare_visible_transcript(window, cx)) {
                        // Large retained histories and a failed idle history
                        // lookup must remain selectable. Their first visible
                        // render owns preparation; do not claim content ready.
                        view.transcript_preload_deferred = true;
                    }
                    self.schedule_saved_workspace_interface_tick(window, cx);
                    return;
                }
                if !queue.is_empty() {
                    self.workspace_interface_preload_active = None;
                    self.workspace_interface_preload_queue.retain(|queued| queued != &id);
                    self.workspace_interface_preload_queue.push_back(id);
                    self.schedule_saved_workspace_interface_tick(window, cx);
                    return;
                }
                if !view.transcript_preload_deferred {
                    self.workspace_interface_preload_prepared.insert(id.clone());
                }
                if self.pending_workspace_activation.get(&self.current_workspace_window) == Some(&id) {
                    match self.activate_retained_workspace(&id, window, cx) {
                        Ok(true) => {
                            self.pending_workspace_activation.remove(&self.current_workspace_window);
                            self.workspace_interface_preload_active = None;
                            self.workspace_interface_preload_queue.retain(|queued| queued != &id);
                            self.schedule_saved_workspace_interface_tick(window, cx);
                            return;
                        },
                        Err(error) => {
                            self.preferences_error = Some(error);
                            self.pending_workspace_activation.remove(&self.current_workspace_window);
                            crate::workspace_timing::failed(window, cx);
                        },
                        Ok(false) => {},
                    }
                }
            }
            self.workspace_interface_preload_active = None;
        }
        while let Some(id) = self.workspace_interface_preload_queue.pop_front() {
            if self.window.active_workspace_id.as_deref() == Some(id.as_str()) { continue; }
            if let Some(host) = self.workspace_window_assignments.window_for_workspace(&id)
                .filter(|host| *host != &self.current_workspace_window).cloned()
            {
                self.workspace_interface_preload_queue.push_front(id);
                self.schedule_workspace_interface_host(&host, cx);
                return;
            }
            if self.workspace_view_cache.contains_key(&id) {
                if self.pending_workspace_activation.values().any(|target| target == &id) {
                    self.touch_workspace_lru(&id);
                }
                if !self.workspace_interface_preload_prepared.contains(&id) {
                    self.workspace_interface_preload_active = Some(id.clone());
                    if self.workspace_view_cache.get(&id).is_some_and(|view| view.preferences_restore) {
                        let _ = self.with_retained_workspace(Some(&id), window, cx, |desktop, window, cx| desktop.restore_preferences(window, cx));
                    }
                    self.schedule_saved_workspace_interface_tick(window, cx);
                    return;
                }
                continue;
            }
            let requested = self
                .pending_workspace_activation
                .values()
                .any(|target| target == &id);
            if !requested && self.workspace_view_cache.len() >= Self::max_cached_workspaces() {
                continue;
            }
            let mut view = Self::create_workspace_view(
                self.chat_panes.clone(),
                self.draft_panes.clone(),
                Sidebar::Chats,
                window,
                cx,
            );
            view.active_workspace_id = Some(id.clone());
            view.preferences_restore = true;
            self.insert_cached_workspace(id.clone(), view, cx);
            self.workspace_interface_preload_active = Some(id.clone());
            self.evict_excess_cached_workspaces(cx);
            let result = self.with_retained_workspace(Some(&id), window, cx, |desktop, window, cx| {
                desktop.restore_preferences(window, cx);
            });
            if result.is_err() {
                self.remove_cached_workspace(&id, cx);
                self.workspace_interface_preload_active = None;
                continue;
            }
            self.schedule_saved_workspace_interface_tick(window, cx);
            return;
        }
        cx.notify();
    }
    pub(super) fn request_reattach_workspace(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.workspace_ready()
            || self.window.preferences_open
            || self.workspace_window_transfer
            || session_lock::locked(cx)
        {
            return;
        }
        if self.window.active_workspace_id.as_deref() != Some(&id) {
            self.window.pending_detach_workspace = Some(format!("return:{id}"));
            self.switch_named_workspace(id, window, cx);
            return;
        }
        let mut assignments = self.workspace_window_assignments.clone();
        let primary = self.workspace_window_assignments.primary_window_id().clone();
        let result = assignments
            .reattach_workspace(&id)
            .and_then(|_| self.transfer_current_workspace(&primary, assignments, window, cx));
        match result {
            Ok(()) => self.focus_primary_workspace_window(cx),
            Err(error) => self.window.error = Some(error),
        }
        cx.notify();
    }
    fn install_workspace_vim_bar(window: &mut Window, cx: &mut Context<Self>) {
        if vim_command::bar_for(window, cx).is_some() {
            return;
        }
        let bar = vim_command::VimCommandBar::new(window, cx);
        cx.subscribe_workspace(&bar, window, |desktop, _, event, window, cx| {
            if let vim_command::VimCommandBarEvent::Run(command) = event {
                desktop.run_vim_command(command.clone(), window, cx);
            }
        })
        .detach();
    }
    fn request_workspace_window_close(
        &mut self,
        id: &WorkspaceWindowId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.closing {
            window_state::save_native_for(id, window, cx);
            return true;
        }
        if id == self.workspace_window_assignments.primary_window_id() {
            self.with_workspace_window(window, cx, |desktop, window, cx| desktop.request_close(window, cx));
            return false;
        }
        if session_lock::locked(cx) {
            self.focus_primary_workspace_window(cx);
            return false;
        }
        let id = id.clone();
        self.with_workspace_window(window, cx, |desktop, window, cx| {
            if desktop.workspace_window_transfer || !desktop.workspace_ready() {
                return;
            }
            let primary = desktop.workspace_window_assignments.primary_window_id().clone();
            let Some(main) = desktop.window_hosts.get(&primary).map(|host| host.handle) else {
                return;
            };
            let mut assignments = desktop.workspace_window_assignments.clone();
            let owned = match assignments.close_window(&id) {
                Ok(owned) => owned,
                Err(error) => {
                    desktop.window.error = Some(error);
                    return;
                }
            };
            if let Some(active) = desktop.window.active_workspace_id.clone() {
                let _ = assignments.set_active_workspace(&primary, &active);
            }
            let browser = desktop.browser.clone();
            // Every inactive workspace must leave the closing native parent too.
            let mut moved = Vec::new();
            for workspace in &owned {
                let Some(mut view) = desktop.workspace_view_cache.remove(workspace) else {
                    continue;
                };
                let result = main
                    .update(cx, |_, target, cx| {
                        Self::rehost_workspace_view(&mut view, browser.as_ref(), target, cx)
                    })
                    .map_err(|error| error.to_string())
                    .and_then(|result| result);
                if let Err(error) = result {
                    for workspace in &moved {
                        if let Some(view) = desktop.workspace_view_cache.get_mut(workspace) {
                            let _ = Self::rehost_workspace_view(view, browser.as_ref(), window, cx);
                        }
                    }
                    let _ = Self::rehost_workspace_view(&mut view, browser.as_ref(), window, cx);
                    desktop.workspace_view_cache.insert(workspace.clone(), view);
                    desktop.window.error = Some(error);
                    cx.notify();
                    return;
                }
                // Inactive pages remain hidden until their workspace is selected.
                let _ = main.update(cx, |_, target, cx| {
                    view.dock
                        .update(cx, |dock, cx| dock.set_shown(false, target, cx))
                });
                desktop.workspace_view_cache.insert(workspace.clone(), view);
                moved.push(workspace.clone());
            }
            let result = if desktop.window.active_workspace_id.is_some() {
                desktop.transfer_current_workspace(&primary, assignments.clone(), window, cx)
            } else {
                desktop.workspace_window_assignments = assignments;
                Ok(())
            };
            match result {
                Ok(()) => {
                    window_state::save_native_for(&id, window, cx);
                    desktop.window_hosts.remove(&id);
                    desktop.parked_window_views.remove(&id);
                    vim_command::forget_window(window.window_handle().window_id(), cx);
                    if let Err(error) = desktop.persist_workspace_window_assignments(false) {
                        desktop.preferences_error = Some(error);
                    }
                    crate::pane_blur_regions::remove(window);
                    window.remove_window();
                    desktop.focus_primary_workspace_window(cx);
                }
                Err(error) => {
                    for workspace in moved {
                        if let Some(view) = desktop.workspace_view_cache.get_mut(&workspace) {
                            let _ = Self::rehost_workspace_view(view, browser.as_ref(), window, cx);
                        }
                    }
                    desktop.window.error = Some(error);
                    cx.notify();
                }
            }
        });
        false
    }
    pub(super) fn process_workspace_window_intent(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.workspace_ready() {
            return;
        }
        if self.window.pending_pane_focus.is_some() {
            self.drain_workspace_pane_focus(window, cx);
            return;
        }
        if let Some((id, target, before)) = self.window.pending_workspace_transfer.take() {
            self.request_workspace_transfer(id, target, before, window, cx);
            return;
        }
        let Some(intent) = self.window.pending_detach_workspace.take() else {
            return;
        };
        if let Some(id) = intent.strip_prefix("return:") {
            self.request_reattach_workspace(id.to_owned(), window, cx);
        } else {
            self.request_detach_workspace(intent, window, cx);
        }
    }
    pub(super) fn queue_workspace_tab_drop(
        &mut self,
        id: String,
        before: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let target = self.current_workspace_window.clone();
        let source = self
            .workspace_window_assignments
            .window_for_workspace(&id)
            .cloned();
        if source.as_ref() == Some(&target) {
            if let Some(before) = before {
                self.reorder_named_workspace(&id, &before, cx);
            }
            return;
        }
        let Some(source) = source else {
            return;
        };
        let Some(handle) = self.window_hosts.get(&source).map(|host| host.handle) else {
            return;
        };
        let weak = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = weak.update(cx, |desktop, cx| {
                    desktop.with_workspace_window(window, cx, |desktop, window, cx| {
                        desktop.request_workspace_transfer(id, target, before, window, cx)
                    })
                });
            });
        });
    }
    fn request_workspace_transfer(
        &mut self,
        id: String,
        target: WorkspaceWindowId,
        before: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.workspace_ready()
            || self.window.preferences_open
            || self.workspace_window_transfer
            || session_lock::locked(cx)
        {
            return;
        }
        if self.window.active_workspace_id.as_deref() != Some(&id) {
            self.window.pending_workspace_transfer = Some((id.clone(), target, before));
            self.switch_named_workspace(id, window, cx);
            return;
        }
        let mut assignments = self.workspace_window_assignments.clone();
        if let Err(error) = assignments.ensure_window(&target) {
            self.window.error = Some(error);
            return;
        }
        let index = before
            .as_deref()
            .and_then(|id| {
                assignments
                    .window(&target)?
                    .workspace_ids()
                    .iter()
                    .position(|item| item == id)
            })
            .unwrap_or(usize::MAX);
        let result = assignments
            .transfer_workspace(&id, &target, index)
            .and_then(|_| self.transfer_current_workspace(&target, assignments, window, cx));
        if let Err(error) = result {
            self.window.error = Some(error);
        } else if let Some(handle) = self.window_hosts.get(&target).map(|host| host.handle) {
            let _ = handle.update(cx, |_, window, _| window.activate_window());
        }
        cx.notify();
    }
    pub(super) fn workspace_tab_drag_completed(
        &mut self,
        id: &str,
        completion: &DragCompletion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(feature = "performance-profiling")]
        if crate::workspace_window_preview::enabled() {
            eprintln!("[workspace-preview] drag-complete workspace={id} result={completion:?} source={:?}", window.global_bounds());
        }
        if !matches!(completion.outcome, DragCompletionOutcome::Released)
            || session_lock::locked(cx)
        {
            return;
        }
        let Some(position) = completion.screen_position else {
            return;
        };
        if window
            .global_bounds()
            .is_none_or(|bounds| bounds.contains(&position))
        {
            return;
        }
        let source = window.window_handle();
        let mut inside = false;
        for handle in self
            .window_hosts
            .values()
            .map(|host| host.handle)
            .filter(|handle| *handle != source)
            .collect::<Vec<_>>()
        {
            inside |= handle
                .update(cx, |_, window, _| {
                    window
                        .global_bounds()
                        .is_none_or(|bounds| bounds.contains(&position))
                })
                .unwrap_or(true);
        }
        if !inside {
            self.request_detach_workspace(id.to_owned(), window, cx);
        }
    }
    pub(super) fn pane_is_owned_by_another_window(&self, id: &str, cx: &App) -> bool {
        (id.starts_with("chat:") || id.starts_with("browser:") || id.starts_with("draft:"))
            && self
                .pane_workspace_owner(id, cx)
                .is_some_and(|(_, host)| host != self.current_workspace_window)
    }
    pub(super) fn sync_dock_task_tabs(&self, cx: &mut Context<Self>) {
        let tabs = &self.shell_inputs.task_tabs;
        if self.window.dock.read(cx).task_tabs_changed(tabs) {
            self.window.dock.update(cx, |dock, cx| dock.sync_task_tabs(tabs, cx));
        }
    }
    pub(super) fn sync_workspace_projection(&mut self, cx: &mut Context<Self>) {
        // Tab metadata can advance independently of the workspace's broader
        // projection, including on reveal of a previously parked dock.
        self.sync_dock_task_tabs(cx);
        if self.window.projection_revision == self.revision {
            return;
        }
        self.window.projection_revision = self.revision.clone();
        let snapshot = self.snapshot.clone();
        self.window.dock.update(cx, |dock, cx| {
            dock.set_close_buttons_visible(
                snapshot["settings"]["showTabCloseButtons"]
                    .as_bool()
                    .unwrap_or(true),
                cx,
            );
            dock.set_tab_appearance(&snapshot["settings"], self.window.sidebar_scale, cx);
        });
        for pane in self.window.terminal_panes.values() {
            pane.update(cx, |pane, cx| pane.set_context(&snapshot, None, cx));
        }
        if let Some(workspace) = &self.window.workspace {
            workspace.update(cx, |workspace, cx| workspace.sync(snapshot.clone(), cx));
        }
        if let Some(ideas) = &self.window.ideas {
            ideas.update(cx, |ideas, cx| ideas.sync(snapshot.clone(), cx));
        }
        if let Some(mail) = &self.window.mail {
            mail.update(cx, |mail, cx| {
                mail.set_context(&snapshot, self.window.selected.clone(), cx)
            });
        }
        if let Some(channels) = &self.window.channels {
            channels::reconcile_cursors(&mut self.window.channel_cursors, &snapshot, true, &[]);
            channels.update(cx, |channels, cx| {
                channels.sync_scoped(
                    snapshot,
                    self.revision.as_deref().unwrap_or_default(),
                    true,
                    &[],
                    &self.window.channel_cursors,
                    &HashSet::new(),
                    cx,
                )
            });
            self.window.channels_revision = self.revision.clone();
        }
    }
    pub(super) fn primary_workspace_window(&self) -> Option<AnyWindowHandle> {
        self.window_hosts.get(self.workspace_window_assignments.primary_window_id()).map(|host| host.handle)
    }
    pub(super) fn focus_primary_workspace_window(&self, cx: &mut App) {
        if let Some(host) = self.window_hosts.get(self.workspace_window_assignments.primary_window_id()) {
            let _ = host
                .handle
                .update(cx, |_, window, _| window.activate_window());
        }
    }
    pub(super) fn spawn_workspace<F, R>(&self, window: &Window, cx: &Context<Self>, f: F) -> Task<R>
    where
        R: 'static,
        F: AsyncFnOnce(WorkspaceWeakDesktop, &mut AsyncWindowContext) -> R + 'static,
    {
        let view = WorkspaceWeakDesktop {
            desktop: cx.weak_entity(),
            workspace_id: self.window.active_workspace_id.clone(),
            fallback_window: self.current_workspace_window.clone(),
        };
        window.spawn(cx, async move |cx| f(view, cx).await)
    }
    /// Navigation waits belong to the native host. A workspace switch replaces
    /// its current view, whereas service completions follow a retained workspace.
    pub(super) fn spawn_workspace_host<F, R>(
        &self,
        window: &Window,
        cx: &Context<Self>,
        f: F,
    ) -> Task<R>
    where
        R: 'static,
        F: AsyncFnOnce(WorkspaceWeakDesktop, &mut AsyncWindowContext) -> R + 'static,
    {
        let view = WorkspaceWeakDesktop {
            desktop: cx.weak_entity(),
            workspace_id: None,
            fallback_window: self.current_workspace_window.clone(),
        };
        window.spawn(cx, async move |cx| f(view, cx).await)
    }
    pub(super) fn with_retained_workspace<R>(
        &mut self,
        id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> R,
    ) -> anyhow::Result<R> {
        let Some(id) = id else {
            return Ok(f(self, window, cx));
        };
        if self.window.active_workspace_id.as_deref() == Some(id) {
            return Ok(f(self, window, cx));
        }
        let next = self
            .workspace_view_cache
            .remove(id)
            .ok_or_else(|| anyhow::anyhow!("Workspace is no longer retained"))?;
        let focus = window.focused(cx);
        let previous = std::mem::replace(&mut self.window, next);
        if let Some(set) = &mut self.named_workspaces {
            set.active_id = id.to_owned();
        }
        let result = f(self, window, cx);
        self.window
            .dock
            .update(cx, |dock, cx| dock.set_shown(false, window, cx));
        let next = std::mem::replace(&mut self.window, previous);
        self.workspace_view_cache.insert(id.to_owned(), next);
        if let Some(set) = &mut self.named_workspaces {
            set.active_id = self.window.active_workspace_id.clone().unwrap_or_default();
        }
        self.window.dock.update(cx, |dock, cx| {
            dock.set_shown(!session_lock::locked(cx), window, cx)
        });
        if let Some(focus) = focus {
            window.focus(&focus, cx);
        }
        Ok(result)
    }
    pub(super) fn prepare_uncached_workspace(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.workspace_interface_preload_active.as_deref() == Some(id) {
            self.workspace_interface_preload_failed.remove(id);
            self.workspace_interface_preload_active = None;
            self.remove_cached_workspace(id, cx);
        }
        self.capture_window_layouts(cx)?;
        self.window
            .dock
            .update(cx, |dock, cx| dock.retain_displayed_panels(cx))?;
        let mut next = Self::create_workspace_view(
            self.chat_panes.clone(),
            self.draft_panes.clone(),
            Sidebar::Chats,
            window,
            cx,
        );
        next.active_workspace_id = Some(id.to_owned());
        next.pending_workspace_transfer = self.window.pending_workspace_transfer.take();
        next.pending_detach_workspace = self.window.pending_detach_workspace.take();
        next.pending_workspace_removal = self.window.pending_workspace_removal.take();
        next.pending_sidebar_task = self.window.pending_sidebar_task.take();
        next.pending_notification_read = self.window.pending_notification_read.take();
        next.sidebar_task_navigation_scheduled =
            std::mem::take(&mut self.window.sidebar_task_navigation_scheduled);
        self.window
            .dock
            .update(cx, |dock, cx| dock.set_shown(false, window, cx));
        self.carry_activity_overview_to(&mut next);
        let old = std::mem::replace(&mut self.window, next);
        if let Some(id) = old.active_workspace_id.clone() {
            self.insert_cached_workspace(id, old, cx);
        }
        Ok(())
    }
    pub(super) fn remove_last_host_workspace(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.capture_native_drafts(cx);
        let mut next = Self::create_workspace_view(
            self.chat_panes.clone(),
            self.draft_panes.clone(),
            Sidebar::Chats,
            window,
            cx,
        );
        self.window
            .dock
            .update(cx, |dock, cx| dock.set_shown(false, window, cx));
        self.carry_activity_overview_to(&mut next);
        let old = std::mem::replace(&mut self.window, next);
        Self::set_sidebar_usage_visible(&old, false, cx);
        let old_pane_ids = Self::active_layout_ids(&old, cx).unwrap_or_default();
        // Removing a workspace does not terminate its backend sessions.
        drop(old);
        self.remove_cached_workspace(id, cx);
        self.prune_orphaned_chat_panes(&old_pane_ids, cx);
        if let Some(set) = &mut self.named_workspaces {
            monitter_gpui_desktop::workspace_order::remove(set, id);
            set.active_id = String::new();
        }
        self.persist_workspace_window_assignments(false)?;
        self.workspaces_dirty = true;
        self.queue_preferences_save(cx);
        Ok(())
    }
    pub(super) fn pane_workspace_owner(
        &self,
        pane_id: &str,
        cx: &App,
    ) -> Option<(String, WorkspaceWindowId)> {
        let views = std::iter::once(&self.window)
            .chain(self.parked_window_views.values())
            .chain(self.workspace_view_cache.values());
        for view in views {
            let Some(workspace) = &view.active_workspace_id else {
                continue;
            };
            if Self::active_layout_ids(view, cx)
                .ok()
                .is_some_and(|ids| ids.contains(pane_id))
            {
                if let Some(host) = self
                    .workspace_window_assignments
                    .window_for_workspace(workspace)
                {
                    return Some((workspace.clone(), host.clone()));
                }
            }
        }
        None
    }
    pub(super) fn with_workspace_for_pane<R>(
        &mut self,
        pane_id: &str,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> R,
    ) -> Option<R> {
        let (workspace, host) = self.pane_workspace_owner(pane_id, cx)?;
        let handle = self.window_hosts.get(&host)?.handle;
        cx.update_window_context(handle, |window, cx| {
            self.with_workspace_window(window, cx, |desktop, window, cx| {
                desktop.with_retained_workspace(Some(&workspace), window, cx, f)
            })
        })
        .ok()?
        .ok()
    }
    pub(super) fn with_workspace_for_pane_in<R>(
        &mut self,
        pane_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> R,
    ) -> Option<R> {
        let (workspace, host) = self.pane_workspace_owner(pane_id, cx)?;
        let handle = self.window_hosts.get(&host)?.handle;
        if handle == window.window_handle() {
            self.with_workspace_window(window, cx, |desktop, window, cx| {
                desktop.with_retained_workspace(Some(&workspace), window, cx, f)
            })
            .ok()
        } else {
            self.with_workspace_for_pane(pane_id, cx, f)
        }
    }
    pub(super) fn focus_pane_owner(&mut self, pane_id: &str, cx: &mut Context<Self>) -> bool {
        let Some((workspace, host)) = self.pane_workspace_owner(pane_id, cx) else {
            return false;
        };
        if host == self.current_workspace_window {
            return false;
        }
        if let Some(handle) = self.window_hosts.get(&host).map(|host| host.handle) {
            let _ = cx.update_window_context(handle, |window, cx| {
                self.with_workspace_window(window, cx, |desktop, window, cx| {
                    desktop.window.pending_pane_focus = Some((workspace, pane_id.to_owned()));
                    desktop.drain_workspace_pane_focus(window, cx);
                    window.activate_window();
                    cx.notify();
                })
            });
        }
        true
    }
    pub(super) fn drain_workspace_pane_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.workspace_ready() || self.window.preferences_open || session_lock::locked(cx) {
            return;
        }
        let Some((workspace, pane_id)) = self.window.pending_pane_focus.take() else {
            return;
        };
        if self
            .workspace_window_assignments
            .window_for_workspace(&workspace)
            != Some(&self.current_workspace_window)
        {
            return;
        }
        if self.window.active_workspace_id.as_deref() != Some(&workspace) {
            self.switch_named_workspace(workspace.clone(), window, cx);
            if self.window.active_workspace_id.as_deref() != Some(&workspace)
                || !self.workspace_ready()
            {
                self.window.pending_pane_focus = Some((workspace, pane_id));
                return;
            }
        }
        if self
            .window
            .dock
            .update(cx, |dock, cx| dock.reveal_and_focus(&pane_id, window, cx))
        {
            self.window.dock_current = Some(pane_id.clone());
            if let Some(id) = pane_id.strip_prefix("chat:") {
                self.window.selected = Some(id.to_owned());
                self.window.sidebar = Sidebar::Chats;
            } else if pane_id.starts_with("browser:") {
                self.window.sidebar = Sidebar::Browser;
            }
        }
        cx.notify();
    }
    pub(super) fn with_workspace_window<R>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> R,
    ) -> R {
        let id = self
            .window_hosts
            .iter()
            .find(|(_, host)| host.handle == window.window_handle())
            .map(|(id, _)| id.clone())
            .unwrap_or_else(|| self.current_workspace_window.clone());
        if id == self.current_workspace_window {
            return f(self, window, cx);
        }
        let Some(destination) = self.parked_window_views.remove(&id) else {
            return f(self, window, cx);
        };
        let previous_id = std::mem::replace(&mut self.current_workspace_window, id.clone());
        let previous = std::mem::replace(&mut self.window, destination);
        self.parked_window_views
            .insert(previous_id.clone(), previous);
        if let Some(set) = &mut self.named_workspaces {
            set.active_id = self.window.active_workspace_id.clone().unwrap_or_default();
        }
        let result = f(self, window, cx);
        let previous = self
            .parked_window_views
            .remove(&previous_id)
            .expect("The calling workspace host remains retained during dispatch");
        let destination = std::mem::replace(&mut self.window, previous);
        self.current_workspace_window = previous_id;
        if self.window_hosts.contains_key(&id) {
            self.parked_window_views.insert(id, destination);
        }
        if let Some(set) = &mut self.named_workspaces {
            set.active_id = self.window.active_workspace_id.clone().unwrap_or_default();
        }
        result
    }
    pub(super) fn active_workspace_window(&self, cx: &App) -> Option<AnyWindowHandle> {
        cx.active_window().and_then(|active| {
            self.window_hosts.values().find(|host| host.handle == active).map(|host| host.handle)
        }).or_else(|| self.primary_workspace_window())
    }
    pub(super) fn ensure_workspace_window_registry(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        Self::install_workspace_vim_bar(window, cx);
        if self.window_hosts.is_empty() {
            self.window_hosts.insert(
                self.current_workspace_window.clone(),
                WorkspaceHost {
                    handle: window.window_handle(),
                    root: None,
                },
            );
            let entity = cx.entity_id();
            let _ = cx.rehost_entity_window(entity, window);
        }
        if self.workspace_window_restore_pending && self.window.active_workspace_id.is_none() {
            self.window.active_workspace_id = self
                .named_workspaces
                .as_ref()
                .map(|set| set.active_id.clone())
                .filter(|id| !id.is_empty());
        }
    }
    pub(super) fn initialize_workspace_window_ownership(&mut self) {
        if !self.workspace_window_restore_pending {
            return;
        }
        let Some(set) = &self.named_workspaces else {
            return;
        };
        let ids = set
            .items
            .iter()
            .map(|item| item.id.clone())
            .collect::<Vec<_>>();
        #[cfg(not(test))]
        let saved = window_state::load_workspace_windows();
        #[cfg(test)]
        let saved: Option<WorkspaceWindowState> = None;
        self.workspace_window_assignments = saved.unwrap_or_default();
        if let Err(error) = self.workspace_window_assignments.reconcile(&ids) {
            self.preferences_error = Some(error);
            self.workspace_window_assignments = WorkspaceWindowState::new(&ids).unwrap_or_default();
        }
        // The terminal may have changed order and selection while GPUI was
        // closed. Keep detached hosts' assignments device-local.
        if self.workspace_window_assignments.windows().len() == 1 {
            let primary = self.workspace_window_assignments.primary_window_id().clone();
            if let Err(error) = workspace_sync::arrange(
                &mut self.workspace_window_assignments, &primary, set,
            ) {
                self.preferences_error = Some(error);
            }
        }
        let active = self
            .workspace_window_assignments
            .window(self.workspace_window_assignments.primary_window_id())
            .and_then(|host| host.active_workspace_id())
            .map(str::to_owned);
        // The first native host restores the saved primary, even if the
        // original main window was retired after its last tab moved.
        let primary = self.workspace_window_assignments.primary_window_id().clone();
        if self.current_workspace_window != primary {
            if let Some(host) = self.window_hosts.remove(&self.current_workspace_window) {
                self.window_hosts.insert(primary.clone(), host);
            }
            self.current_workspace_window = primary;
        }
        self.window.active_workspace_id = active.clone();
        self.window.workspace_switch = active.clone();
        self.window.preferences_restore = active.is_some();
        if let Some(set) = &mut self.named_workspaces {
            set.active_id = active.unwrap_or_default();
        }
    }
    pub(super) fn restore_workspace_window_hosts(
        &mut self,
        source: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.workspace_window_restore_pending
            || self.preferences.is_none()
            || self.named_workspaces.is_none()
            || self.publication_index.is_none()
        {
            return;
        }
        self.workspace_window_restore_pending = false;
        if let Err(error) =
            self.validate_workspace_assignments(&self.workspace_window_assignments, cx)
        {
            self.preferences_error = Some(error);
            let ids = self
                .named_workspaces
                .as_ref()
                .unwrap()
                .items
                .iter()
                .map(|item| item.id.clone())
                .collect::<Vec<_>>();
            self.workspace_window_assignments = WorkspaceWindowState::new(&ids).unwrap_or_default();
            if let Some(host) = self.window_hosts.remove(&self.current_workspace_window) {
                self.window_hosts.insert(WorkspaceWindowId::main(), host);
            }
            self.current_workspace_window = WorkspaceWindowId::main();
            let active = self
                .workspace_window_assignments
                .window(self.workspace_window_assignments.primary_window_id())
                .and_then(|host| host.active_workspace_id())
                .map(str::to_owned);
            self.window.active_workspace_id = active.clone();
            self.window.workspace_switch = active;
            self.window.preferences_restore = true;
            return;
        }
        let hosts = self
            .workspace_window_assignments
            .windows()
            .iter()
            .filter(|host| host.window_id() != self.workspace_window_assignments.primary_window_id())
            .cloned()
            .collect::<Vec<_>>();
        for host in hosts {
            let id = host.window_id().clone();
            let handle = match self.create_workspace_host(&id, &id, cx) {
                Ok(handle) => handle,
                Err(error) => {
                    self.preferences_error = Some(error);
                    let _ = self.workspace_window_assignments.close_window(&id);
                    continue;
                }
            };
            let mut view = Self::create_workspace_view(
                self.chat_panes.clone(),
                self.draft_panes.clone(),
                Sidebar::Chats,
                source,
                cx,
            );
            view.active_workspace_id = host.active_workspace_id().map(str::to_owned);
            view.workspace_switch = view.active_workspace_id.clone();
            view.preferences_restore = view.active_workspace_id.is_some();
            let browser = self.browser.clone();
            let _ = handle.update(cx, |_, window, cx| {
                Self::rehost_workspace_view(&mut view, browser.as_ref(), window, cx)
            });
            self.parked_window_views.insert(id, view);
        }
        cx.notify();
    }
    pub(super) fn create_workspace_view(
        chat_panes: Rc<RefCell<HashMap<String, Entity<chat::ChatPane>>>>,
        draft_panes: Rc<RefCell<HashMap<String, Entity<draft_creation::DraftCreationPane>>>>,
        route: Sidebar,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> DesktopWindowView {
        let retained_drafts = draft_panes.clone();
        let retained = chat_panes.clone();
        let factory: docking::PaneFactory = Rc::new(move |id, _, cx| {
            if id.starts_with("draft:") {
                let pane = retained_drafts.borrow().get(id)?.clone();
                return Some(docking::PaneSpec {
                    id: id.into(),
                    title: "New chat".into(),
                    content: pane.clone().into(),
                    focus: pane.focus_handle(cx),
                    lifecycle: None,
                    closable: true,
                });
            }
            let task_id = id.strip_prefix("chat:")?;
            let pane = retained.borrow().get(task_id)?.clone();
            Some(docking::PaneSpec {
                id: id.into(),
                title: "Chat".into(),
                content: pane.clone().into(),
                focus: pane.focus_handle(cx),
                lifecycle: None,
                closable: true,
            })
        });
        let dock =
            cx.new(|cx| docking::DockWorkspace::new("monitter-workspace", factory, window, cx));
        let layout_subscription =
            cx.subscribe_workspace(&dock, window, |view, source_dock, event, window, cx| {
                if let docking::WorkspaceEvent::VisibilityChanged { id, visible } = event {
                    if let Some(task_id) = id.strip_prefix("chat:") {
                        let pane = view.chat_panes.borrow().get(task_id).cloned();
                        if let Some(pane) = pane {
                            pane.update(cx, |pane, cx| {
                                pane.set_dock_visible(*visible, cx);
                                if *visible {
                                    pane.ensure_latest_history(cx);
                                }
                            });
                        }
                        if !visible {
                            view.compact_inactive_task(task_id, cx);
                        }
                    }
                }
                if let docking::WorkspaceEvent::Removed { id } = event {
                    view.window.git_panes.remove(id);
                    view.release_removed_neovim_pane(id, cx);
                    if browser_workspace::parse_browser_pane_id(id).is_some() {
                        let removed = HashSet::from([id.clone()]);
                        if let Some(set) = &mut view.named_workspaces {
                            for workspace in &mut set.items {
                                if let Some(layout) = &mut workspace.layout {
                                    match workspace_visibility::prune_native_pane_ids(
                                        layout, &removed,
                                    ) {
                                        Ok(cleaned) if cleaned != *layout => {
                                            *layout = cleaned;
                                            view.workspaces_dirty = true;
                                        }
                                        Err(error) => view.preferences_error = Some(error),
                                        _ => {}
                                    }
                                }
                            }
                        }
                        if view.workspaces_dirty {
                            view.queue_preferences_save(cx);
                        }
                    }
                    if id.starts_with("draft:") {
                        view.draft_panes.borrow_mut().remove(id);
                        view.draft_subscriptions.remove(id);
                        if view.window.dock_current.as_deref() == Some(id.as_str()) {
                            view.window.draft_creation = None;
                            view.window.dock_current = None;
                        }
                    }
                    if let Some(task_id) = id.strip_prefix("chat:") {
                        // A cached workspace can still mount this same retained
                        // chat. Release the global entity/history only after the
                        // final actual layout reference disappears.
                        let retained = std::iter::once(&view.window)
                            .chain(view.parked_window_views.values())
                            .chain(view.workspace_view_cache.values())
                            .any(|retained| {
                                Self::active_layout_ids(retained, cx)
                                    .ok()
                                    .is_some_and(|ids| ids.contains(id))
                            });
                        if !retained {
                            view.chat_panes.borrow_mut().remove(task_id);
                            view.chat_subscriptions.remove(task_id);
                            view.queue_native_publication(
                                PublicationChanges {
                                    trim_tasks: HashSet::from([task_id.to_owned()]),
                                    ..Default::default()
                                },
                                cx,
                            );
                        }
                        for retained in std::iter::once(&mut view.window)
                            .chain(view.parked_window_views.values_mut())
                            .chain(view.workspace_view_cache.values_mut())
                        {
                            if retained.dock.entity_id() == source_dock.entity_id()
                                && retained.selected.as_deref() == Some(task_id)
                                && retained.dock_current.as_deref() == Some(id.as_str())
                            {
                                retained.selected = None;
                                retained.dock_current = None;
                            }
                        }
                    }
                }
                if let docking::WorkspaceEvent::EmptyClose { pane_id } = event {
                    if view
                        .window
                        .dock
                        .update(cx, |dock, cx| dock.close_empty(pane_id, window, cx))
                    {
                        view.queue_preferences_save(cx);
                    }
                    return;
                }
                if let docking::WorkspaceEvent::EmptyAction { pane_id, action } = event {
                    if let Err(error) = view.empty_pane_action(pane_id, *action, window, cx) {
                        view.window.error = Some(error);
                        cx.notify();
                    }
                    return;
                }
                if let docking::WorkspaceEvent::EmptyWorkspaceAction(action) = event {
                    if view.closing
                        || view.window.busy
                        || view.window.empty_terminal_pending
                        || view.service.is_none()
                        || view.preferences.is_none()
                        || view.window.preferences_restore
                        || view.window.preferences_restoring
                    {
                        return;
                    }
                    let result = view
                        .window
                        .dock
                        .update(cx, |dock, cx| dock.add_focused_empty_tab(window, cx))
                        .and_then(|id| {
                            view.window.dock_layout_generation =
                                view.window.dock_layout_generation.wrapping_add(1);
                            view.empty_pane_action(&id, *action, window, cx)
                        });
                    if let Err(error) = result {
                        view.window.error = Some(error);
                        cx.notify();
                    }
                    return;
                }
                if let docking::WorkspaceEvent::EmptySession { pane_id, task_id } = event {
                    let valid = rows(&view.snapshot, "tasks")
                        .iter()
                        .any(|task| field(task, "id") == *task_id && task["archived"] != true);
                    if valid
                        && !view.closing
                        && !view.window.busy
                        && view.service.is_some()
                        && view.window.dock.read(cx).panel_key(pane_id).is_some()
                    {
                        view.window.pending_empty_session =
                            Some((pane_id.clone(), task_id.clone()));
                        view.window.selected = Some(task_id.clone());
                        view.window.sidebar = Sidebar::Chats;
                        view.window.draft_creation_open = false;
                        view.window.dock_current = None;
                        cx.notify();
                    }
                    return;
                }
                if matches!(event, docking::WorkspaceEvent::ContentReady) {
                    view.window.transcript_preload_deferred = false;
                    if let Some(id) = view.window.active_workspace_id.clone() {
                        view.workspace_interface_preload_prepared.insert(id);
                    }
                    return;
                }
                if matches!(event, docking::WorkspaceEvent::LayoutChanged) {
                    view.window.dock_layout_generation =
                        view.window.dock_layout_generation.wrapping_add(1);
                    if !view.closing
                        && view.preferences.is_some()
                        && !view.window.preferences_restore
                        && !view.window.preferences_restore_suppressed
                    {
                        view.window.layout_dirty = true;
                        view.workspaces_dirty = true;
                        view.queue_preferences_save(cx);
                    }
                }
                if let docking::WorkspaceEvent::AutoSizePanesChanged(_) = event {
                    cx.notify();
                    if !view.closing
                        && view.preferences.is_some()
                        && !view.window.preferences_restore_suppressed
                    {
                        view.workspaces_dirty = true;
                        view.queue_preferences_save(cx);
                    }
                }
            });
        Self::install_workspace_vim_bar(window, cx);
        let activation_subscription = cx.observe_window_activation(window, |view, window, cx| {
            view.with_workspace_window(window, cx, |view, window, cx| {
                view.refresh_dock_focus_chrome(window, cx);
                if window.is_window_active() {
                    view.refresh_wallpaper(window, cx);
                }
                if !window.is_window_active() {
                    if !cx.has_platform_owned_drag() {
                        cx.stop_active_drag(window);
                    }
                }
            })
        });
        let sidebar_resize = cx.new(|_| ResizableState::default());
        let sidebar_resize_subscription =
            cx.subscribe_workspace(&sidebar_resize, window, |view, state, event, _, cx| {
                if matches!(event, ResizablePanelEvent::Resized) {
                    if let Some(width) = state.read(cx).sizes().first() {
                        let width = *width / design::ui_px(1., view.window.sidebar_scale);
                        // A narrow window forces the rail or hides the sidebar; that
                        // layout-imposed width is not a user resize and must never
                        // replace the saved width or collapse preference.
                        let window_imposed = match view.sidebar_presentation(cx) {
                            crate::SidebarPresentation::Rail | crate::SidebarPresentation::Hidden => true,
                            // Sitting on the window's cap is the clamp, not a chosen width.
                            crate::SidebarPresentation::Saved { max_width } => {
                                max_width < design::SIDEBAR_MAX_WIDTH - 0.01 && width >= max_width - 0.5
                            }
                        };
                        if width.is_finite()
                            && !window_imposed
                            && !view.window.sidebar_resize_suppressed
                            && !view.sidebar_is_hidden()
                            && !view.window.preferences_restore_suppressed
                        {
                            view.window.sidebar_width_touched = true;
                            let collapse = sidebar_should_collapse(
                                width,
                                view.window.sidebar_collapsed,
                                view.window.sidebar_scale,
                            );
                            if collapse != view.window.sidebar_collapsed {
                                if collapse {
                                    view.window.sidebar_expanded_width =
                                        expanded_sidebar_width_for_scale(
                                            view.window.sidebar_expanded_width,
                                            view.window.sidebar_scale,
                                        );
                                }
                                view.window.sidebar_collapsed = collapse;
                            }
                            // Drag takeover can clear a Hidden target without
                            // changing the collapse flag. Commit the resolved
                            // visible mode on release even when that flag agrees.
                            preferences_modal::save_sidebar_collapse(collapse);
                            if !collapse {
                                view.window.sidebar_expanded_width =
                                    expanded_sidebar_width_for_scale(
                                        width,
                                        view.window.sidebar_scale,
                                    );
                            }
                            view.queue_preferences_save(cx);
                        }
                    }
                }
            });

        DesktopWindowView {
            active_workspace_id: None,
            native_host: window.window_handle().window_id(),
            layout_dirty: true,
            retained_focus: None,
            transcript_preload: None,
            transcript_preload_deferred: false,
            removed_pane_ids: Vec::new(),
            projection_revision: None,
            pending_detach_workspace: None,
            pending_workspace_transfer: None,
            pending_pane_focus: None,
            dock: dock,
            dock_layout_generation: 0,
            dock_empty_presentation_sync: None,
            dock_empty_sessions_sync: None,
            palette: None,
            palette_subscription: None,
            palette_terminal_sessions: vec![],
            palette_terminals_loading: false,
            _layout_subscription: layout_subscription,
            _activation_subscription: Some(activation_subscription),
            sidebar_resize: sidebar_resize,
            _sidebar_resize_subscription: sidebar_resize_subscription,
            sidebar_width_touched: false,
            sidebar_collapsed: preferences_modal::load_sidebar_collapse(),
            sidebar_hidden: preferences_modal::load_sidebar_hidden(),
            sidebar_expanded_width: 252.,
            sidebar_motion: Default::default(),
            sidebar_motion_frame_pending: false,
            sidebar_motion_compact: false,
            sidebar_focus: cx.focus_handle(),
            sidebar_toggle_focus: cx.focus_handle(),
            activity_overview: None,
            activity_overview_subscription: None,
            activity_overview_open: false,
            activity_overview_sync: None,
            activity_grid: None,
            dashboard: None,
            activity_overview_previous_focus: None,
            preferences_open: false,
            preferences_focus: cx.focus_handle(),
            preferences_previous_focus: None,
            sidebar_scale: design::INTERFACE_SCALE_DEFAULT,
            sidebar_view: SidebarView::Activity,
            sidebar_tabs_motion: Default::default(),
            workspace_switch: None,
            pending_sidebar_task: None,
            pending_notification_read: None,
            sidebar_task_navigation_scheduled: false,
            pending_workspace_removal: None,
            workspace_editor: None,
            route_touched: false,
            preferences_restore: false,
            preferences_restore_suppressed: false,
            preferences_restoring: false,
            preferences_restore_generation: 0,
            sidebar_resize_suppressed: false,
            sidebar_resize_generation: 0,
            dock_current: None,
            lock_previous_focus: None,
            selected: None,
            sidebar: route,
            filter: None,
            error: None,
            busy: false,
            empty_terminal_pending: false,
            pending_empty_session: None,
            pending_draft_chats: BTreeMap::new(),
            native_settings: None,
            draft_creation: None,
            draft_creation_open: false,
            applied_style: None,
            applied_window_surface: None,
            workspace: None,
            ideas: None,
            ideas_subscription: None,
            archives: None,
            archives_subscription: None,
            archives_revision: None,
            mail: None,
            mail_context_task: None,
            collapsed_agents: HashSet::new(),
            channels: None,
            channels_revision: None,
            channel_subscription: None,
            channel_cursors: HashMap::new(),
            terminal: None,
            terminal_context: None,
            terminal_panes: HashMap::new(),
            neovim_sessions: HashMap::new(),
            neovim_theme_sync: None,
            neovim_panes: HashMap::new(),
            neovim_layouts: HashMap::new(),
            neovim_origins: HashMap::new(),
            neovim_focus_windows: HashMap::new(),
            neovim_pending: false,
            usage: None,
            usage_revision: None,
            sidebar_usage: None,
            workspace_usage_rings: None,
            workspace_resource_graph: None,
            workspace_clock: None,
            notification_bell: None,
            notification_subscription: None,
            admin_activity: None,
            admin_activity_subscription: None,
            sidebar_usage_snapshot: None,
            sidebar_usage_revision: None,
            schedules: None,
            sites: None,
            sites_context: None,
            schedules_revision: None,
            agent_editor: None,
            agent_editor_revision: None,
            subagents: None,
            subagents_context: None,
            git: None,
            git_panes: HashMap::new(),
            git_panes_revision: None,
            git_context: None,
        }
    }
}

#[cfg(all(test, feature = "visual-export"))]
#[path = "workspace_window_tests.rs"]
mod tests;

impl WorkspaceWeakDesktop {
    /// App-scoped work follows its captured workspace even while that view is cached.
    pub(super) fn update<C: AppContext, R>(
        &self,
        cx: &mut C,
        update: impl FnOnce(&mut Desktop, &mut Window, &mut Context<Desktop>) -> R,
    ) -> anyhow::Result<R> {
        self.desktop.update(cx, |desktop, cx| {
            let id = self
                .workspace_id
                .as_deref()
                .and_then(|id| {
                    desktop
                        .workspace_window_assignments
                        .window_for_workspace(id)
                })
                .unwrap_or(&self.fallback_window);
            let handle = desktop
                .window_hosts
                .get(id)
                .map(|host| host.handle)
                .ok_or_else(|| anyhow::anyhow!("Workspace window is unavailable"))?;
            cx.update_window_context(handle, |window, cx| {
                desktop.with_workspace_window(window, cx, |desktop, window, cx| {
                    desktop.with_retained_workspace(
                        self.workspace_id.as_deref(),
                        window,
                        cx,
                        update,
                    )
                })
            })?
        })?
    }
}

impl Desktop {
    pub(super) fn workspace_weak_desktop(&self, cx: &Context<Self>) -> WorkspaceWeakDesktop {
        WorkspaceWeakDesktop {
            desktop: cx.weak_entity(),
            workspace_id: self.window.active_workspace_id.clone(),
            fallback_window: self.current_workspace_window.clone(),
        }
    }
    pub(super) fn retained_workspace_restore_state(&self) -> (bool, bool) {
        let views = std::iter::once(&self.window)
            .chain(self.parked_window_views.values())
            .chain(self.workspace_view_cache.values());
        views.fold((false, false), |(pending, suppressed), view| {
            (
                pending || view.preferences_restore || view.preferences_restoring,
                suppressed || view.preferences_restore_suppressed,
            )
        })
    }
    pub(super) fn workspace_window_handles(&self) -> Vec<AnyWindowHandle> {
        let mut hosts = self.window_hosts.iter().collect::<Vec<_>>();
        hosts.sort_by(|(a, _), (b, _)| a.as_str().cmp(b.as_str()));
        hosts.into_iter().map(|(_, host)| host.handle).collect()
    }
    /// Save keyed placements before flushing the common ownership/placement writer.
    pub(super) fn capture_all_workspace_window_placements(
        &mut self,
        current: Option<&Window>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let hosts = self
            .window_hosts
            .iter()
            .map(|(id, host)| (id.clone(), host.handle))
            .collect::<Vec<_>>();
        if hosts.is_empty() {
            if let Some(window) = current {
                window_state::save_native_for(&WorkspaceWindowId::main(), window, cx);
            }
        }
        for (id, handle) in hosts {
            if let Some(window) = current.filter(|window| window.window_handle() == handle) {
                window_state::save_native_for(&id, window, cx);
            } else {
                cx.update_window_context(handle, |window, cx| {
                    window_state::save_native_for(&id, window, cx)
                })
                .map_err(|error| error.to_string())?;
            }
        }
        self.persist_workspace_window_assignments(true)
    }
    fn close_workspace_view_for_quit(
        view: &mut DesktopWindowView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(view) = view.dashboard.take() {
            view.update(cx, |page, cx| page.close(cx));
        }
        if let Some(mail) = &view.mail {
            mail.update(cx, |mail, cx| mail.deactivate(window, cx));
        }
        view.dock.update(cx, |dock, cx| dock.close_all(window, cx));
    }
    fn close_workspace_host_views_for_quit(
        &mut self,
        id: &WorkspaceWindowId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if id == &self.current_workspace_window {
            Self::close_workspace_view_for_quit(&mut self.window, window, cx);
        } else if let Some(view) = self.parked_window_views.get_mut(id) {
            Self::close_workspace_view_for_quit(view, window, cx);
        }
        let cached = self
            .workspace_view_cache
            .keys()
            .filter(|workspace| {
                self.workspace_window_assignments
                    .window_for_workspace(workspace)
                    .unwrap_or(self.workspace_window_assignments.primary_window_id())
                    == id
            })
            .cloned()
            .collect::<Vec<_>>();
        for workspace in cached {
            if let Some(view) = self.workspace_view_cache.get_mut(&workspace) {
                Self::close_workspace_view_for_quit(view, window, cx);
            }
        }
    }
    /// This only releases native surfaces during actual global quit. It never
    /// runs when an individual detached window returns workspaces to main.
    pub(super) fn close_all_workspace_native_views(
        &mut self,
        mut current: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let hosts = self
            .window_hosts
            .iter()
            .map(|(id, host)| (id.clone(), host.handle))
            .collect::<Vec<_>>();
        if hosts.is_empty() {
            if let Some(window) = current.as_deref_mut() {
                let id = self.current_workspace_window.clone();
                self.close_workspace_host_views_for_quit(&id, window, cx);
            }
        }
        for (id, handle) in hosts {
            if let Some(window) = current
                .as_deref_mut()
                .filter(|window| window.window_handle() == handle)
            {
                self.close_workspace_host_views_for_quit(&id, window, cx);
            } else if let Err(error) = cx.update_window_context(handle, |window, cx| {
                self.close_workspace_host_views_for_quit(&id, window, cx);
            }) {
                eprintln!("[workspace-window] operation=quit-close result=error error={error}");
            }
        }
    }
}

#[cfg(test)]
mod cache_policy_tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn max_cached_workspaces_defaults_and_clamps_to_bounds() {
        assert_eq!(Desktop::parse_max_cached_workspaces(None), DEFAULT_MAX_CACHED_WORKSPACES);
        assert_eq!(Desktop::parse_max_cached_workspaces(Some("")), DEFAULT_MAX_CACHED_WORKSPACES);
        assert_eq!(Desktop::parse_max_cached_workspaces(Some("invalid")), DEFAULT_MAX_CACHED_WORKSPACES);
        assert_eq!(Desktop::parse_max_cached_workspaces(Some("-1")), DEFAULT_MAX_CACHED_WORKSPACES);
        assert_eq!(Desktop::parse_max_cached_workspaces(Some("0")), 0);
        assert_eq!(Desktop::parse_max_cached_workspaces(Some(" 5 ")), 5);
        assert_eq!(Desktop::parse_max_cached_workspaces(Some("99")), MAX_CACHED_WORKSPACES_LIMIT);
    }

    #[::core::prelude::v1::test]
    fn startup_preload_picks_adjacent_workspaces_within_budget() {
        let ids: Vec<String> = (0..24).map(|i| format!("ws-{i}")).collect();
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let excluded = HashSet::from(["ws-6"]);

        assert_eq!(
            Desktop::startup_preload_workspace_ids(&refs, Some("ws-5"), &excluded, 2),
            VecDeque::from(["ws-4".to_owned(), "ws-7".to_owned()])
        );
        assert_eq!(
            Desktop::startup_preload_workspace_ids(&refs, Some("ws-0"), &HashSet::new(), 2),
            VecDeque::from(["ws-1".to_owned(), "ws-2".to_owned()])
        );
        assert!(
            Desktop::startup_preload_workspace_ids(&refs, Some("ws-5"), &HashSet::new(), 0)
                .is_empty()
        );
    }
}
