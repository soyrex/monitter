//! Use the compositor's stationary-finger gesture to stop kinetic scrolling.
use crate::linux::wayland::WaylandClientStatePtr;
use gpui::{PlatformInput, ScrollDelta, ScrollWheelEvent, TouchPhase, point, px};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, protocol::wl_pointer::WlPointer};
use wayland_protocols::wp::pointer_gestures::zv1::client::{
    zwp_pointer_gesture_hold_v1::{self, ZwpPointerGestureHoldV1},
    zwp_pointer_gestures_v1::ZwpPointerGesturesV1,
};

#[derive(Default)]
pub(crate) struct HoldGesture(Option<ZwpPointerGestureHoldV1>);

impl Drop for HoldGesture {
    fn drop(&mut self) {
        if let Some(gesture) = self.0.take() {
            gesture.destroy();
        }
    }
}

pub(crate) fn bind(
    manager: Option<&ZwpPointerGesturesV1>,
    pointer: &WlPointer,
    qh: &QueueHandle<WaylandClientStatePtr>,
) -> HoldGesture {
    HoldGesture(
        manager
            .filter(|manager| manager.version() >= 3)
            .map(|manager| manager.get_hold_gesture(pointer, qh, ())),
    )
}

impl Dispatch<ZwpPointerGestureHoldV1, ()> for WaylandClientStatePtr {
    fn event(
        this: &mut Self,
        _: &ZwpPointerGestureHoldV1,
        event: zwp_pointer_gesture_hold_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let zwp_pointer_gesture_hold_v1::Event::Begin { surface, .. } = event else {
            // Lifting or moving the fingers must not resume the old coast.
            return;
        };
        let client = this.get_client();
        let mut state = client.borrow_mut();
        state.scroll_gesture.cancel();
        let window = crate::fast::composition::wayland::get_input_window(&mut state, &surface.id());
        let input = PlatformInput::ScrollWheel(ScrollWheelEvent {
            position: state.mouse_location.unwrap_or_default(),
            delta: ScrollDelta::Pixels(point(px(0.), px(0.))),
            modifiers: state.modifiers,
            touch_phase: TouchPhase::Cancelled,
        });
        drop(state);
        if let Some(window) = window {
            window.handle_input(input);
        }
    }
}
