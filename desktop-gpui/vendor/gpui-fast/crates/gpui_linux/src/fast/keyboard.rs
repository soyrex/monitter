//! A compositor can attach a seat before it supplies an XKB keymap.
//! Modifier events carry absolute masks. Keep only the latest mask and
//! never replay an unmapped key press into a potentially different window.
use wayland_client::protocol::wl_keyboard::Event;
use xkbcommon::xkb;

#[derive(Default)]
pub(crate) struct Pending(Option<[u32; 4]>);

pub(crate) fn defer(pending: &mut Pending, event: &Event) -> bool {
    match event {
        Event::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => {
            pending.0 = Some([*mods_depressed, *mods_latched, *mods_locked, *group]);
            true
        }
        Event::Key { .. } => true,
        _ => false,
    }
}

pub(crate) fn initialize(
    pending: &mut Pending,
    keymap: &xkb::Keymap,
    modifiers: impl FnOnce(&xkb::State) -> gpui::Modifiers,
    capslock: impl FnOnce(&xkb::State) -> gpui::Capslock,
) -> (Option<xkb::State>, gpui::Modifiers, gpui::Capslock) {
    let mut state = xkb::State::new(keymap);
    if let Some([depressed, latched, locked, group]) = pending.0.take() {
        state.update_mask(depressed, latched, locked, 0, 0, group);
    }
    let keys = modifiers(&state);
    let caps = capslock(&state);
    (Some(state), keys, caps)
}
