//! Window-local owner page. No browser metadata or sign-in code enters the dock.
use crate::{browser::BrowserTab, design::{self, ui_scaled_px as px}, session_lock, Desktop, workspace_windows::DesktopContextExt as _};
use gpui_kit::{component::{button::*, Sizable}, prelude::*, *};
use monitter_lib::experimental_desktop::DesktopService;

pub(super) struct Dashboard {
    tab: Option<Entity<BrowserTab>>,
    message: &'static str,
}

impl Dashboard {
    fn new(service: DesktopService, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let status = cx.background_executor().spawn(async move {
            service.read_lan_status().map(|status| status.running)
        });
        cx.spawn_in(window, async move |view, cx| {
            let running = status.await;
            let _ = view.update_in(cx, |view, window, cx| {
                if matches!(running, Ok(true)) && !session_lock::locked(cx) {
                    view.tab = Some(cx.new(|cx| BrowserTab::dashboard(window, cx)));
                } else {
                    view.message = "Check Settings → LAN access, then retry. Enable access only on a trusted network.";
                }
                cx.notify();
            });
        }).detach();
        Self { tab: None, message: "Connecting to Monitter…" }
    }

    pub(super) fn close(&mut self, cx: &mut App) {
        if let Some(tab) = self.tab.take() {
            tab.update(cx, |tab, cx| tab.close(cx));
        }
    }
}

impl Render for Dashboard {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let body = div().size_full().flex().flex_col();
        match &self.tab {
            Some(tab) => body.child(tab.clone()),
            None => body.p(px(18.)).child(self.message),
        }
    }
}

impl Desktop {
    pub(super) fn dismiss_dashboard(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = self.window.dashboard.take() {
            view.update(cx, |view, cx| view.close(cx));
        }
    }

    pub(super) fn start_dashboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_dashboard(cx);
        if let Some(service) = self.service.clone() {
            self.window.dashboard = Some(cx.new(|cx| Dashboard::new(service, window, cx)));
        }
        cx.notify();
    }

    pub(super) fn dashboard_surface(&self, view: Entity<Dashboard>, palette: design::Palette, cx: &mut Context<Self>) -> AnyElement {
        let legacy = if self.window.activity_grid.is_some() { "Watch" } else { "All tasks" };
        div().id("activity-dashboard").size_full().min_w_0().min_h_0().flex().flex_col()
            .bg(rgb(palette.paper))
            .child(div().flex().items_center().gap(px(6.)).px(px(8.)).py(px(4.)).flex_shrink_0()
                .child(div().flex_1().min_w_0().overflow_hidden().child("Activity"))
                .child(Button::new("activity-classic").ghost().compact().label(legacy)
                    .on_click(cx.workspace_listener(|desktop, _, _, cx| {
                        desktop.dismiss_dashboard(cx);
                        cx.notify();
                    })))
                .child(Button::new("dashboard-refresh").ghost().compact().label("Reload")
                    .on_click(cx.workspace_listener(|desktop, _, window, cx| desktop.start_dashboard(window, cx))))
                .when(view.read(cx).tab.is_some(), |bar| bar.child(
                    Button::new("dashboard-pop-out").compact().label("Pop out")
                        .tooltip("Open dashboard in a separate window")
                        .on_click(|_, _, cx| {
                            if !session_lock::locked(cx) { crate::browser::pop_out_dashboard(cx); }
                        })))
                .child(Button::new("dashboard-close").ghost().compact().label("Close")
                    .on_click(cx.workspace_listener(|desktop, _, window, cx| desktop.close_activity_overview(window, cx)))))
            .child(div().relative().flex_1().min_h_0().min_w_0().child(view))
            .into_any_element()
    }
}

// Publish only resolved display tokens. Never serialize the preferences or snapshot.
pub(super) fn publish(p: design::Palette, cx: &App) {
    type Appearance = (design::Palette, u16, bool, f32);
    thread_local! { static LAST: std::cell::Cell<Option<Appearance>> = const { std::cell::Cell::new(None) }; }
    let next = (p, design::interface_scale(), crate::native_motion::motion_allowed(),
        crate::custom_theme_render::control_radius(p.dark));
    if LAST.with(|last| last.replace(Some(next))) == Some(next) { return; }
    static VERSION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    use std::sync::atomic::Ordering;
    let version = VERSION.fetch_add(1, Ordering::SeqCst) + 1;
    cx.background_executor().spawn(async move {
        let Ok(profile) = monitter_lib::experimental_desktop::profile_dir() else { return };
        let root = profile.join("lan-web");
        if root.is_symlink() || !root.join("index.html").is_file() { return; }
        let hex = |v:u32| format!("#{v:06x}");
        let data = serde_json::json!({
            "dark":p.dark,"scale":next.1,"motion":next.2,"controlRadius":next.3,
            "palette":{"paper":hex(p.paper),"panel":hex(p.panel),"sidebar":hex(p.sidebar),
                "line":hex(p.line),"ink":hex(p.ink),"muted":hex(p.muted),"soft":hex(p.soft),
                "code":hex(p.code),"accent":hex(p.accent)}
        });
        let temp = root.join(format!(".appearance-{}",uuid::Uuid::new_v4()));
        if std::fs::write(&temp, data.to_string()).is_ok() {
            if VERSION.load(Ordering::SeqCst) != version || std::fs::rename(&temp,root.join("desktop-appearance.json")).is_err() {
                let _ = std::fs::remove_file(temp);
            }
        }
    }).detach();
}
