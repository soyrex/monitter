//! Reconcile externally edited native appearance without restoring workspace state.
use super::*;

fn reconcile(current: &NativePreferences, mut incoming: NativePreferences) -> Option<NativePreferences> {
    if current.revision == incoming.revision { return None; }
    // The tile theme belongs to the separate local workspace store. A revision
    // may only be acknowledged if all other stored data is the same: accepting
    // a revision while retaining stale data would let the next save erase it.
    incoming.data.appearance.tile_theme = current.data.appearance.tile_theme;
    let mut old = serde_json::to_value(&current.data).ok()?;
    let mut new = serde_json::to_value(&incoming.data).ok()?;
    old.as_object_mut()?.remove("appearance");
    new.as_object_mut()?.remove("appearance");
    if old != new { return None; }
    Some(incoming)
}

// Merge only an appearance-only external edit. If both writers changed the
// same field differently, retain the normal conflict error instead of guessing.
fn merge_conflict(base: &NativePreferences, local: &NativePreferences, remote: NativePreferences) -> Option<NativePreferences> {
    let remote = reconcile(base, remote)?;
    let base_appearance = serde_json::to_value(&base.data.appearance).ok()?;
    let local_appearance = serde_json::to_value(&local.data.appearance).ok()?;
    let remote_appearance = serde_json::to_value(&remote.data.appearance).ok()?;
    let mut merged = local_appearance.clone();
    for (key, new_value) in remote_appearance.as_object()? {
        let old = &base_appearance[key];
        let own = &local_appearance[key];
        if own != old && new_value != old && own != new_value { return None; }
        if own == old { merged[key] = new_value.clone(); }
    }
    let mut result = local.clone();
    result.revision = remote.revision;
    result.data.appearance = serde_json::from_value(merged).ok()?;
    Some(result)
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct PresentedTheme {
    pub revision: String,
    pub active: Option<monitter_lib::custom_themes::ThemeDocument>,
}
impl PresentedTheme {
    fn from_preferences(preferences: &NativePreferences) -> Self {
        Self { revision: preferences.revision.clone(), active: preferences.data.appearance.custom_themes.active.clone() }
    }
    fn can_capture(&self, preferences: &NativePreferences) -> bool {
        self.revision == preferences.revision && self.active == preferences.data.appearance.custom_themes.active
    }
}

impl Desktop {
    pub(super) fn base_shared_settings(&self) -> Value {
        self.native_state.snapshot().and_then(|snapshot| serde_json::to_value(&snapshot.settings).ok()).unwrap_or_else(|| self.snapshot["settings"].clone())
    }

    pub(super) fn refresh_custom_theme(&mut self, cx: &mut Context<Self>) {
        let Some(preferences) = self.preferences.as_ref() else { return };
        self.install_presented_theme(PresentedTheme::from_preferences(preferences), cx);
    }

    fn install_presented_theme(&mut self, next: PresentedTheme, cx: &mut Context<Self>) {
        self.theme_observation_generation = self.theme_observation_generation.wrapping_add(1);
        let changed = self.presented_theme.as_ref().is_none_or(|current| current.active != next.active);
        self.presented_theme = Some(next.clone());
        if !changed { return; }
        custom_theme_live::set(next.active.as_ref());
        custom_theme_render::install(next.active.as_ref(), &next.revision, cx);
        if self.native_state.snapshot().is_some() {
            self.queue_native_publication(PublicationChanges::default(), cx);
        }
        for view in std::iter::once(&mut self.window).chain(self.parked_window_views.values_mut()).chain(self.workspace_view_cache.values_mut()) {
            view.applied_style = None;
            view.dock.update(cx, |dock, cx| { dock.refresh_activity(cx); cx.notify(); });
            for pane in view.terminal_panes.values() { pane.update(cx, |_, cx| cx.notify()); }
        }
        native_motion::refresh_overlay(cx);
        self.invalidate_surface_blends(cx);
    }

    fn theme_poll_is_current(&self, generation: u64, revision: &str, observation_generation: u64) -> bool {
        !self.closing && !self.preferences_busy && self.preferences_generation == generation
            && self.preferences.as_ref().is_some_and(|p| p.revision == revision)
            && self.theme_observation_generation == observation_generation
    }

    pub(super) fn capture_presentation(&self) -> Result<&PresentedTheme, String> {
        let preferences = self.preferences.as_ref().ok_or("Native appearance is not loaded yet.")?;
        let presented = self.presented_theme.as_ref().ok_or("Theme presentation is not loaded yet.")?;
        if !presented.can_capture(preferences) {
            return Err("GUI appearance is stale; resolve or save local preference changes before capturing.".into());
        }
        Ok(presented)
    }

    pub(super) fn recover_appearance_save_conflict(&mut self, cx: &mut Context<Self>) {
        let (Some(service), Some(base)) = (self.service.clone(), self.preferences_saved_baseline.clone()) else { return };
        self.preferences_busy = true;
        let worker = cx.background_executor().spawn(async move { service.load_native_preferences() });
        cx.spawn(async move |view, cx| {
            let remote = worker.await;
            let _ = view.update(cx, |view, cx| {
                view.preferences_busy = false;
                let (Ok(remote), Some(local)) = (remote, view.preferences.as_ref()) else { return };
                if local.revision != base.revision { return; }
                let Some(merged) = merge_conflict(&base, local, remote.clone()) else { return };
                if !view.appearance_controls_can_refresh(&local.data.appearance, cx) { return; }
                view.native_theme_preset = if merged.data.appearance.warm_paper { "reference" } else { "monitter" }.into();
                let mut baseline = remote;
                baseline.data.appearance.tile_theme = merged.data.appearance.tile_theme;
                view.preferences_saved_baseline = Some(baseline);
                view.preferences = Some(merged);
                view.refresh_custom_theme(cx);
                view.preferences_blocked = false;
                view.preferences_error = None;
                view.refresh_appearance_controls();
                view.invalidate_surface_blends(cx);
                view.queue_preferences_save(cx);
            });
        }).detach();
    }

    pub(super) fn start_interface_settings_refresh(&mut self, cx: &mut Context<Self>) {
        if self.interface_settings_refresh.is_some() || cfg!(test) { return; }
        let wake = subscribe_backend_changes();
        self.interface_settings_refresh = Some(cx.spawn(async move |view, cx| {
            let mut scheduler = RefreshScheduler::default();
            let mut last_check = std::time::Instant::now()
                .checked_sub(WAKE_COALESCE_INTERVAL)
                .unwrap_or_else(std::time::Instant::now);
            let mut last_unavailable_ipc: Option<std::time::Instant> = None;
            loop {
                let wait = scheduler.next_wait();
                let recv = std::pin::pin!(wake.recv());
                let timer = std::pin::pin!(cx.background_executor().timer(wait));
                match futures::future::select(recv, timer).await {
                    futures::future::Either::Left((Ok(()), _)) => {
                        let since_last = last_check.elapsed();
                        if since_last < WAKE_COALESCE_INTERVAL {
                            cx.background_executor()
                                .timer(WAKE_COALESCE_INTERVAL - since_last)
                                .await;
                        }
                        while wake.try_recv().is_ok() {}
                    }
                    futures::future::Either::Left((Err(_), _)) => break,
                    futures::future::Either::Right(((), _)) => {}
                }
                last_check = std::time::Instant::now();
                let attempt = view.update(cx, |view, _| {
                    if view.closing || view.startup_pending { return None; }
                    Some((
                        view.service.clone()?,
                        view.preferences_generation,
                        view.preferences.as_ref()?.revision.clone(),
                        view.theme_observation_generation,
                    ))
                });
                let (service, generation, revision, observation_generation) = match attempt {
                    Ok(Some(value)) => value,
                    Ok(None) => continue,
                    Err(_) => break,
                };
                let check_revision = revision.clone();
                let scheduler_snapshot = scheduler.clone();
                let unavailable_throttled = last_unavailable_ipc
                    .is_some_and(|at| at.elapsed() < DEFERRED_RECONCILE_INTERVAL);
                let worker = cx.background_executor().spawn(async move {
                    let dir = monitter_lib::experimental_desktop::profile_dir().ok();
                    let stat_before_load = stat_preferences_file(dir.as_deref());
                    if stat_before_load == PrefsStat::Unavailable && unavailable_throttled {
                        return Ok(None);
                    }
                    if !scheduler_snapshot.should_fetch(&check_revision, &stat_before_load) {
                        return Ok(None);
                    }
                    service
                        .load_native_preferences()
                        .map(|incoming| Some((stat_before_load, incoming)))
                });
                let (stat_before_load, incoming) = match worker.await {
                    Ok(Some(value)) => value,
                    Ok(None) | Err(_) => continue,
                };
                if stat_before_load == PrefsStat::Unavailable {
                    last_unavailable_ipc = Some(std::time::Instant::now());
                }
                let outcome = view.update(cx, |view, cx| {
                    // Publish only the theme data independently; never adopt the
                    // remote revision, drafts or unrelated profile state here.
                    // Reject a read raced by a newer GUI theme installation.
                    if !view.theme_poll_is_current(generation, &revision, observation_generation) {
                        return None;
                    }
                    let loaded_revision = incoming.revision.clone();
                    view.install_presented_theme(PresentedTheme::from_preferences(&incoming), cx);
                    let can_reconcile = !(view.preferences_busy
                        || view.preferences_dirty
                        || view.preferences_blocked
                        || view.window.preferences_restore
                        || view.window.preferences_restoring
                        || view.preferences_generation != generation
                        || view.preferences.as_ref().is_none_or(|p| p.revision != revision));
                    if can_reconcile {
                        if let Some(current) = view.preferences.as_ref() {
                            if let Some(reconciled) = reconcile(current, incoming) {
                                // A partially typed accent is an unsaved appearance draft. Defer
                                // the whole reconciliation until it is committed or discarded.
                                let old_appearance = current.data.appearance.clone();
                                if view.appearance_controls_can_refresh(&old_appearance, cx) {
                                    view.native_theme_preset = if reconciled.data.appearance.warm_paper {
                                        "reference"
                                    } else {
                                        "monitter"
                                    }
                                    .into();
                                    view.preferences_saved_baseline = Some(reconciled.clone());
                                    view.preferences = Some(reconciled);
                                    view.refresh_custom_theme(cx);
                                    view.refresh_appearance_controls();
                                    view.invalidate_surface_blends(cx);
                                }
                            }
                        }
                    }
                    Some((
                        loaded_revision,
                        view.preferences.as_ref().map(|p| p.revision.clone()),
                    ))
                });
                match outcome {
                    Ok(Some((loaded_revision, Some(gui_revision_after)))) => {
                        scheduler.record_checked(
                            stat_before_load,
                            &loaded_revision,
                            &gui_revision_after,
                        );
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        }));
    }
}

const PREFERENCES_FILE: &str = "native-ui.json";
const WAKE_COALESCE_INTERVAL: std::time::Duration = std::time::Duration::from_millis(200);
const DEFERRED_RECONCILE_INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);
const IDLE_SAFETY_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60);

static BACKEND_CHANGE_WAITERS: std::sync::Mutex<Vec<async_channel::Sender<()>>> =
    std::sync::Mutex::new(Vec::new());

pub(super) fn notify_backend_changed() {
    if let Ok(mut waiters) = BACKEND_CHANGE_WAITERS.lock() {
        waiters.retain(|sender| match sender.try_send(()) {
            Ok(()) | Err(async_channel::TrySendError::Full(_)) => true,
            Err(async_channel::TrySendError::Closed(_)) => false,
        });
    }
}

fn subscribe_backend_changes() -> async_channel::Receiver<()> {
    let (sender, receiver) = async_channel::bounded(1);
    if let Ok(mut waiters) = BACKEND_CHANGE_WAITERS.lock() {
        waiters.push(sender);
    }
    receiver
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PrefsFileStamp {
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
    len: u64,
    #[cfg(unix)]
    mtime_sec: i64,
    #[cfg(unix)]
    mtime_nsec: i64,
    #[cfg(unix)]
    ctime_sec: i64,
    #[cfg(unix)]
    ctime_nsec: i64,
    #[cfg(not(unix))]
    modified: Option<std::time::SystemTime>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PrefsStat {
    Present(PrefsFileStamp),
    Missing,
    Unavailable,
}

fn stat_preferences_file(dir: Option<&std::path::Path>) -> PrefsStat {
    let Some(dir) = dir else { return PrefsStat::Unavailable; };
    let path = dir.join(PREFERENCES_FILE);
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                PrefsStat::Present(PrefsFileStamp {
                    dev: meta.dev(),
                    ino: meta.ino(),
                    len: meta.len(),
                    mtime_sec: meta.mtime(),
                    mtime_nsec: meta.mtime_nsec(),
                    ctime_sec: meta.ctime(),
                    ctime_nsec: meta.ctime_nsec(),
                })
            }
            #[cfg(not(unix))]
            {
                PrefsStat::Present(PrefsFileStamp {
                    len: meta.len(),
                    modified: meta.modified().ok(),
                })
            }
        }
        Ok(_) => PrefsStat::Unavailable,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => PrefsStat::Missing,
        Err(_) => PrefsStat::Unavailable,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RefreshScheduler {
    clean_state: Option<(String, PrefsStat)>,
    deferred_reconcile: bool,
}

impl RefreshScheduler {
    fn next_wait(&self) -> std::time::Duration {
        if self.deferred_reconcile {
            DEFERRED_RECONCILE_INTERVAL
        } else {
            IDLE_SAFETY_INTERVAL
        }
    }

    fn should_fetch(&self, gui_revision: &str, stat: &PrefsStat) -> bool {
        if self.deferred_reconcile {
            return true;
        }
        match stat {
            PrefsStat::Present(_) => {
                self.clean_state.as_ref() != Some(&(gui_revision.to_owned(), stat.clone()))
            }
            PrefsStat::Missing => {
                !(gui_revision == "0"
                    && self.clean_state.as_ref() == Some(&("0".to_owned(), PrefsStat::Missing)))
            }
            PrefsStat::Unavailable => true,
        }
    }

    fn record_checked(
        &mut self,
        stat_before_load: PrefsStat,
        loaded_revision: &str,
        gui_revision_after: &str,
    ) {
        if loaded_revision == gui_revision_after {
            self.deferred_reconcile = false;
            match stat_before_load {
                PrefsStat::Present(_) | PrefsStat::Missing => {
                    self.clean_state = Some((gui_revision_after.to_owned(), stat_before_load));
                }
                PrefsStat::Unavailable => {
                    self.clean_state = None;
                }
            }
        } else {
            // External preferences differ from GUI state (e.g. unsaved local draft
            // or non-appearance changes). Retry until reconciled or resolved.
            self.deferred_reconcile = true;
            self.clean_state = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DEFERRED_RECONCILE_INTERVAL, IDLE_SAFETY_INTERVAL, PrefsStat, PresentedTheme,
        RefreshScheduler, merge_conflict, reconcile, stat_preferences_file,
    };
    use monitter_lib::experimental_desktop::NativePreferences;
    #[test]
    fn accepts_appearance_change_preserving_local_tile_theme() {
        let current = NativePreferences::default();
        let mut incoming = current.clone();
        incoming.revision = "next".into();
        incoming.data.appearance.border_opacity = 42;
        let result = reconcile(&current, incoming).unwrap();
        assert_eq!(result.data.appearance.border_opacity, 42);
        assert_eq!(result.data.appearance.tile_theme, current.data.appearance.tile_theme);
    }
    #[test]
    fn refuses_to_acknowledge_changed_nonappearance_data() {
        let current = NativePreferences::default();
        let mut incoming = current.clone();
        incoming.revision = "next".into();
        incoming.data.drafts.insert("task".into(), "external draft".into());
        assert!(reconcile(&current, incoming).is_none());
    }
    #[test]
    fn conflict_merge_preserves_independent_local_and_remote_appearance_edits() {
        let base = NativePreferences::default();
        let mut local = base.clone();
        local.data.appearance.contrast = 8;
        let mut remote = base.clone();
        remote.revision = "next".into();
        remote.data.appearance.border_opacity = 50;
        let result = merge_conflict(&base, &local, remote).unwrap();
        assert_eq!(result.data.appearance.contrast, 8);
        assert_eq!(result.data.appearance.border_opacity, 50);
    }
    #[test]
    fn appearance_sync_preserves_unsaved_local_draft() {
        let base = NativePreferences::default();
        let mut local = base.clone();
        local.data.drafts.insert("task".into(), "typing".into());
        let mut remote = base.clone();
        remote.revision = "next".into();
        remote.data.appearance.border_opacity = 42;
        let result = merge_conflict(&base, &local, remote).unwrap();
        assert_eq!(result.data.drafts.get("task").map(String::as_str), Some("typing"));
        assert_eq!(result.data.appearance.border_opacity, 42);
    }
    #[test]
    fn conflict_merge_rejects_competing_edits_to_same_field() {
        let base = NativePreferences::default();
        let mut local = base.clone();
        local.data.appearance.contrast = 8;
        let mut remote = base.clone();
        remote.revision = "next".into();
        remote.data.appearance.contrast = 9;
        assert!(merge_conflict(&base, &local, remote).is_none());
    }

    #[test]
    fn custom_theme_presentation_preserves_drafts_and_revision() {
        let mut local = NativePreferences::default();
        local.data.drafts.insert("task".into(), "local typing".into());
        let mut remote = local.clone();
        remote.revision = "new-remote".into();
        remote.data.drafts.insert("task".into(), "remote draft".into());
        remote.data.appearance.custom_themes.active = Some(monitter_lib::custom_themes::ThemeDocument::default());
        let shown = PresentedTheme::from_preferences(&remote);
        assert_ne!(shown.revision, local.revision);
        assert!(shown.active.is_some());
        assert_eq!(local.data.drafts["task"], "local typing");
        assert!(!shown.can_capture(&local));
        remote.data.appearance.custom_themes.active = None;
        let disabled = PresentedTheme::from_preferences(&remote);
        assert!(disabled.active.is_none());
        assert!(disabled.can_capture(&remote));
    }

    #[gpui_kit::test]
    fn observed_theme_installs_with_dirty_blocked_preferences_and_restores_base(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{AppContext as _, IntoElement, ParentElement as _, Render, Styled as _, div};
        use gpui_kit::component::Root;
        use serde_json::json;
        struct Holder(gpui_kit::Entity<super::Desktop>);
        impl Render for Holder {
            fn render(&mut self, _: &mut gpui_kit::Window, _: &mut gpui_kit::Context<Self>) -> impl IntoElement {
                div().size_full()
            }
        }
        cx.update(|cx| { gpui_kit::init(cx); crate::native_motion::initialize(cx); });
        let mut desktop_entity = None;
        let (_, visual) = cx.add_window_view(|window, cx| {
            let desktop = cx.new(|cx| {
                let mut desktop = super::Desktop::new(window, cx);
                let mut local = NativePreferences::default();
                local.revision = "local-revision".into();
                local.data.drafts.insert("task".into(), "local draft".into());
                desktop.preferences = Some(local);
                desktop.preferences_dirty = true;
                desktop.preferences_blocked = true;
                desktop.preferences_busy = false;
                desktop
            });
            desktop_entity = Some(desktop.clone());
            Root::new(cx.new(|_| Holder(desktop)), window, cx)
        });
        let desktop = desktop_entity.unwrap();
        visual.update(|_, cx| desktop.update(cx, |desktop, cx| {
            let base_opacity = crate::pane_border_opacity::get();
            let generation = desktop.preferences_generation;
            let observation = desktop.theme_observation_generation;
            assert!(desktop.theme_poll_is_current(generation, "local-revision", observation));
            desktop.preferences_generation += 1;
            assert!(!desktop.theme_poll_is_current(generation, "local-revision", observation));
            desktop.preferences_generation = generation;
            assert!(!desktop.theme_poll_is_current(generation, "stale-revision", observation));
            desktop.preferences_busy = true;
            assert!(!desktop.theme_poll_is_current(generation, "local-revision", observation));
            desktop.preferences_busy = false;
            let mut remote = desktop.preferences.as_ref().unwrap().clone();
            remote.revision = "remote-revision".into();
            remote.data.drafts.insert("task".into(), "remote draft".into());
            let mut theme = monitter_lib::custom_themes::ThemeDocument::default();
            theme.light.ui.paper = "#123456".into();
            theme.dark.ui.paper = "#abcdef".into();
            theme.settings.insert("chatFontSize".into(), json!(21));
            theme.appearance.insert("interfaceScale".into(), json!(150));
            theme.device.insert("activePaneBorderOpacity".into(), json!(37));
            remote.data.appearance.custom_themes.active = Some(theme);
            desktop.install_presented_theme(PresentedTheme::from_preferences(&remote), cx);
            assert!(!desktop.theme_poll_is_current(generation, "local-revision", observation));
            assert_eq!(crate::custom_theme_render::palette(false).unwrap().paper, 0x123456);
            assert_eq!(crate::custom_theme_render::palette(true).unwrap().paper, 0xabcdef);
            assert_eq!(crate::custom_theme_live::presentation_snapshot(json!({"settings":{"chatFontSize":13}}))["settings"]["chatFontSize"], 21);
            assert_eq!(crate::custom_theme_live::effective_appearance(&desktop.preferences.as_ref().unwrap().data.appearance).interface_scale, 150);
            assert_eq!(crate::pane_border_opacity::get(), 37);
            assert!(desktop.capture_presentation().is_err());
            let local = desktop.preferences.as_ref().unwrap();
            assert_eq!(local.revision, "local-revision");
            assert_eq!(local.data.drafts["task"], "local draft");
            assert!(desktop.preferences_dirty && desktop.preferences_blocked);
            remote.revision = "remote-disabled".into();
            remote.data.appearance.custom_themes.active = None;
            desktop.install_presented_theme(PresentedTheme::from_preferences(&remote), cx);
            assert!(crate::custom_theme_render::palette(false).is_none());
            assert!(crate::custom_theme_render::palette(true).is_none());
            assert_eq!(crate::custom_theme_live::presentation_snapshot(json!({"settings":{"chatFontSize":13}}))["settings"]["chatFontSize"], 13);
            assert_eq!(crate::custom_theme_live::effective_appearance(&desktop.preferences.as_ref().unwrap().data.appearance).interface_scale, 125);
            assert_eq!(crate::pane_border_opacity::get(), base_opacity);
            assert_eq!(desktop.preferences.as_ref().unwrap().revision, "local-revision");
            assert_eq!(desktop.preferences.as_ref().unwrap().data.drafts["task"], "local draft");
        }));
    }

    #[::core::prelude::v1::test]
    fn refresh_scheduler_skips_unchanged_file_and_retries_deferred_reconciliation() {
        let dir = std::env::temp_dir().join(format!(
            "monitter-prefs-sched-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut scheduler = RefreshScheduler::default();
        assert_eq!(scheduler.next_wait(), IDLE_SAFETY_INTERVAL);

        // Missing file on default revision "0" fetches once, then stays idle.
        let missing = stat_preferences_file(Some(&dir));
        assert_eq!(missing, PrefsStat::Missing);
        assert!(scheduler.should_fetch("0", &missing));
        scheduler.record_checked(missing.clone(), "0", "0");
        assert!(!scheduler.should_fetch("0", &missing));
        assert_eq!(scheduler.next_wait(), IDLE_SAFETY_INTERVAL);

        // Creating native-ui.json invalidates the Missing clean state.
        let prefs_path = dir.join(super::PREFERENCES_FILE);
        std::fs::write(&prefs_path, b"{\"revision\":\"r1\"}").unwrap();
        let first_stat = stat_preferences_file(Some(&dir));
        assert!(matches!(first_stat, PrefsStat::Present(_)));
        assert!(scheduler.should_fetch("0", &first_stat));

        // After reconciling to r1, unchanged disk stat skips IPC completely.
        scheduler.record_checked(first_stat.clone(), "r1", "r1");
        assert!(!scheduler.should_fetch("r1", &first_stat));
        assert_eq!(scheduler.next_wait(), IDLE_SAFETY_INTERVAL);

        // Atomic rename to r2 invalidates clean state.
        let tmp_path = dir.join(".native-ui.next.tmp");
        std::fs::write(&tmp_path, b"{\"revision\":\"r2\",\"changed\":true}").unwrap();
        std::fs::rename(&tmp_path, &prefs_path).unwrap();
        let second_stat = stat_preferences_file(Some(&dir));
        assert_ne!(first_stat, second_stat);
        assert!(scheduler.should_fetch("r1", &second_stat));

        // Deferred reconciliation (loaded r2 while GUI kept r1) switches to short retry cadence.
        scheduler.record_checked(second_stat.clone(), "r2", "r1");
        assert_eq!(scheduler.next_wait(), DEFERRED_RECONCILE_INTERVAL);
        assert!(scheduler.should_fetch("r1", &second_stat));

        // Once GUI catches up to r2, cadence returns to idle safety interval and skips IPC.
        scheduler.record_checked(second_stat.clone(), "r2", "r2");
        assert_eq!(scheduler.next_wait(), IDLE_SAFETY_INTERVAL);
        assert!(!scheduler.should_fetch("r2", &second_stat));

        // Unavailable stat never suppresses fetches.
        assert!(scheduler.should_fetch("r2", &PrefsStat::Unavailable));
        std::fs::remove_dir_all(dir).unwrap();
    }

}
