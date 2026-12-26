//! Per-window compositor blur masks. A missing or empty mask is never ready.
use gpui_kit::{Bounds, Pixels, Window, px, point, size};
use std::{cell::RefCell, collections::HashMap, sync::atomic::{AtomicBool, Ordering}};

#[derive(Default)]
struct State {
    panes: HashMap<String, Bounds<Pixels>>,
    submitted: Vec<Bounds<Pixels>>,
    supported: bool,
    unsupported: bool,
}
thread_local! { static WINDOWS: RefCell<HashMap<u64, State>> = RefCell::new(HashMap::new()); }
static READY: AtomicBool = AtomicBool::new(false);
static UNSUPPORTED: AtomicBool = AtomicBool::new(false);
static LAST_NOTIFIED_READY: AtomicBool = AtomicBool::new(false);
static LAST_NOTIFIED_UNSUPPORTED: AtomicBool = AtomicBool::new(false);
fn key(window: &Window) -> u64 { window.window_handle().window_id().as_u64() }
fn update_ready(windows: &HashMap<u64, State>) {
    let next_ready = !windows.is_empty() && windows.values().all(|s| s.supported && !s.submitted.is_empty());
    let next_unsupported = windows.values().any(|s| s.unsupported);
    READY.store(next_ready, Ordering::Release);
    UNSUPPORTED.store(next_unsupported, Ordering::Release);
    let ready_changed = LAST_NOTIFIED_READY.swap(next_ready, Ordering::AcqRel) != next_ready;
    let unsupported_changed = LAST_NOTIFIED_UNSUPPORTED.swap(next_unsupported, Ordering::AcqRel) != next_unsupported;
    if ready_changed || unsupported_changed {
        crate::omarchy_window_border::notify_state_changed();
    }
}
pub(crate) fn ready() -> bool { READY.load(Ordering::Acquire) }
pub(crate) fn unsupported() -> bool { UNSUPPORTED.load(Ordering::Acquire) }
pub(crate) fn begin_frame(window: &Window) {
    if !crate::omarchy_mode::enabled() {
        WINDOWS.with(|windows| {
            let mut windows = windows.borrow_mut();
            if windows.remove(&key(window)).is_some() { window.set_background_blur_region(None); }
            update_ready(&windows);
        });
        return;
    }
    WINDOWS.with(|windows| { let mut windows = windows.borrow_mut(); windows.entry(key(window)).or_default(); update_ready(&windows); });
}
pub(crate) fn observe(id: &str, bounds: Bounds<Pixels>, window: &Window) {
    if !crate::omarchy_mode::enabled() { return; }
    WINDOWS.with(|windows| {
        if let Some(state) = windows.borrow_mut().get_mut(&key(window)) {
            if bounds.size.width > px(0.) && bounds.size.height > px(0.) && state.panes.get(id) != Some(&bounds) {
                state.panes.insert(id.to_owned(), bounds);
                state.supported = false;
                READY.store(false, Ordering::Release);
            }
        }
    });
}
pub(crate) fn remove_pane(id: &str, window: &Window) {
    WINDOWS.with(|windows| {
        let mut windows = windows.borrow_mut();
        if let Some(state) = windows.get_mut(&key(window)) { state.panes.remove(id); state.submitted.clear(); state.supported = false; }
        update_ready(&windows);
    });
}
pub(crate) fn sidebar_kind(kind: Option<&str>, window: &Window) {
    WINDOWS.with(|windows| {
        let mut windows = windows.borrow_mut();
        if let Some(state) = windows.get_mut(&key(window)) {
            let count = state.panes.len();
            let tern = crate::design::tile_theme() == monitter_lib::experimental_desktop::NativeTileTheme::Tern;
            state.panes.retain(|id, _| !id.starts_with("sidebar:") || (kind.is_some_and(|kind| id.starts_with(kind)) && (id.ends_with(":whole") != tern)));
            if state.panes.len() != count { state.supported = false; }
        }
        update_ready(&windows);
    });
}
pub(crate) fn retain(ids: &[String], window: &Window) {
    WINDOWS.with(|windows| {
        let mut windows = windows.borrow_mut();
        if let Some(state) = windows.get_mut(&key(window)) {
            let count = state.panes.len();
            state.panes.retain(|id, _| id.starts_with("sidebar:") || ids.contains(id));
            if state.panes.len() != count { state.supported = false; }
        }
        update_ready(&windows);
    });
}
pub(crate) fn clear(window: &Window) {
    WINDOWS.with(|windows| {
        let mut windows = windows.borrow_mut();
        if let Some(state) = windows.get_mut(&key(window)) { state.panes.clear(); state.submitted.clear(); state.supported = false; }
        update_ready(&windows);
    });
}
/// Remove a closing host so it cannot keep global blur readiness stale.
pub(crate) fn remove(window: &Window) {
    WINDOWS.with(|windows| { let mut windows = windows.borrow_mut(); windows.remove(&key(window)); update_ready(&windows); });
}
pub(crate) fn finish_frame(window: &Window) {
    if !crate::omarchy_mode::enabled() { return; }
    WINDOWS.with(|windows| {
        let mut windows = windows.borrow_mut();
        if let Some(state) = windows.get_mut(&key(window)) {
            let mut panes: Vec<_> = state.panes.iter().collect();
            panes.sort_by(|a, b| a.0.cmp(b.0));
            let mut rects = Vec::new();
            for (_, bounds) in panes {
                // Approximate the pane's resolved rounded corners as one-pixel rows.
                // Inset rather than overrun the painted surface at each corner.
                let radius = f32::from(crate::pane_appearance::tile_radius(crate::design::tile_theme()))
                    .min(f32::from(bounds.size.width) / 2.)
                    .min(f32::from(bounds.size.height) / 2.)
                    .max(0.);
                let x = f32::from(bounds.origin.x); let y = f32::from(bounds.origin.y);
                let w = f32::from(bounds.size.width); let h = f32::from(bounds.size.height);
                if radius < 1. { rects.push(*bounds); continue; }
                let steps = radius.ceil() as usize;
                for row in 0..steps {
                    let yy = row as f32;
                    let dy = (radius - yy).max(0.);
                    let inset = (radius - (radius * radius - dy * dy).max(0.).sqrt()).ceil();
                    if w > 2. * inset {
                        rects.push(Bounds { origin: point(px(x + inset), px(y + yy)), size: size(px(w - 2. * inset), px(1.)) });
                        rects.push(Bounds { origin: point(px(x + inset), px(y + h - yy - 1.)), size: size(px(w - 2. * inset), px(1.)) });
                    }
                }
                if h > 2. * radius { rects.push(Bounds { origin: point(px(x), px(y + radius)), size: size(px(w), px(h - 2. * radius)) }); }
            }
            if rects != state.submitted || !state.supported {
                // Empty masks are unsafe on Hyprland 0.56; publish readiness false.
                if !rects.is_empty() {
                    state.supported = window.set_background_blur_region(Some(&rects));
                    state.unsupported = !state.supported;
                } else { state.supported = false; }
                state.submitted = if state.supported { rects } else { Vec::new() };
            }
        }
        update_ready(&windows);
    });
}
