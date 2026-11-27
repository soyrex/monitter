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
        self.interface_settings_refresh = Some(cx.spawn(async move |view, cx| loop {
            cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
            let attempt = view.update(cx, |view, _| {
                if view.closing || view.startup_pending { return None; }
                Some((view.service.clone()?, view.preferences_generation, view.preferences.as_ref()?.revision.clone(), view.theme_observation_generation))
            });
            let (service, generation, revision, observation_generation) = match attempt {
                Ok(Some(value)) => value, Ok(None) => continue, Err(_) => break,
            };
            let worker = cx.background_executor().spawn(async move { service.load_native_preferences() });
            let Ok(incoming) = worker.await else { continue };
            let _ = view.update(cx, |view, cx| {
                // Publish only the theme data independently; never adopt the
                // remote revision, drafts or unrelated profile state here.
                // Reject a read raced by a newer GUI theme installation.
                if !view.theme_poll_is_current(generation, &revision, observation_generation) { return; }
                view.install_presented_theme(PresentedTheme::from_preferences(&incoming), cx);
                if view.preferences_busy || view.preferences_dirty || view.preferences_blocked
                    || view.window.preferences_restore || view.window.preferences_restoring
                    || view.preferences_generation != generation
                    || view.preferences.as_ref().is_none_or(|p| p.revision != revision) { return; }
                let Some(current) = view.preferences.as_ref() else { return };
                let Some(incoming) = reconcile(current, incoming) else { return };
                // A partially typed accent is an unsaved appearance draft. Defer
                // the whole reconciliation until it is committed or discarded.
                let old_appearance = current.data.appearance.clone();
                if !view.appearance_controls_can_refresh(&old_appearance, cx) { return; }
                view.native_theme_preset = if incoming.data.appearance.warm_paper { "reference" } else { "monitter" }.into();
                view.preferences_saved_baseline = Some(incoming.clone());
                view.preferences = Some(incoming);
                view.refresh_custom_theme(cx);
                view.refresh_appearance_controls();
                view.invalidate_surface_blends(cx);
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::{merge_conflict, reconcile, PresentedTheme};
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

}
