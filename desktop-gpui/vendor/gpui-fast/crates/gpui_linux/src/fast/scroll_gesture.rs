//! Wayland touchpad scroll phase tracking.

#[path = "scroll_gesture/tracker.rs"]
mod tracker;

use std::cell::RefMut;

use gpui::TouchPhase;
use wayland_backend::protocol::WEnum;
use wayland_client::protocol::wl_pointer::{self, AxisSource};

use crate::{linux::wayland::WaylandClientState, linux::wayland::window::WaylandWindowStatePtr};
use gpui::{Modifiers, Pixels, PlatformInput, Point, ScrollDelta, ScrollWheelEvent, point, px};
use tracker::Phase as GesturePhase;
pub(crate) use tracker::ScrollGesture;

fn phase(gesture_phase: GesturePhase) -> TouchPhase {
    match gesture_phase {
        GesturePhase::Started => TouchPhase::Started,
        GesturePhase::Moved => TouchPhase::Moved,
    }
}

fn event(
    position: Point<Pixels>,
    modifiers: Modifiers,
    delta: ScrollDelta,
    touch_phase: TouchPhase,
) -> PlatformInput {
    PlatformInput::ScrollWheel(ScrollWheelEvent {
        position,
        modifiers,
        delta,
        touch_phase,
    })
}

pub(crate) fn source_changed(mut state: RefMut<'_, WaylandClientState>, source: AxisSource) {
    let was_finger = state.axis_source == AxisSource::Finger;
    state.axis_source = source;
    if was_finger
        && source != AxisSource::Finger
        && ScrollGesture::cancel(&mut state.scroll_gesture)
    {
        if let Some(window) = state.mouse_focused_window.clone() {
            let input = event(
                state.mouse_location.unwrap_or_default(),
                state.modifiers,
                ScrollDelta::Pixels(point(px(0.0), px(0.0))),
                TouchPhase::Cancelled,
            );
            drop(state);
            window.handle_input(input);
        }
    }
}

pub(crate) fn axis_moved(state: &mut WaylandClientState, axis: wl_pointer::Axis) {
    if state.axis_source == AxisSource::Finger {
        ScrollGesture::axis_moved(
            &mut state.scroll_gesture,
            axis == wl_pointer::Axis::HorizontalScroll,
        );
    }
}

pub(crate) fn axis_stopped(state: &mut WaylandClientState, axis: WEnum<wl_pointer::Axis>) {
    if state.axis_source == AxisSource::Finger {
        if let WEnum::Value(axis) = axis {
            ScrollGesture::axis_stopped(
                &mut state.scroll_gesture,
                axis == wl_pointer::Axis::HorizontalScroll,
            );
            state.scroll_event_received = true;
        }
    }
}

pub(crate) fn cancel_on_leave(
    state: &mut WaylandClientState,
    window: Option<WaylandWindowStatePtr>,
) -> Option<(WaylandWindowStatePtr, PlatformInput)> {
    if !ScrollGesture::cancel(&mut state.scroll_gesture) {
        return None;
    }
    window.map(|window| {
        let input = event(
            state.mouse_location.unwrap_or_default(),
            state.modifiers,
            ScrollDelta::Pixels(point(px(0.0), px(0.0))),
            TouchPhase::Cancelled,
        );
        (window, input)
    })
}

pub(crate) fn dispatch_cancel(input: Option<(WaylandWindowStatePtr, PlatformInput)>) {
    if let Some((window, input)) = input {
        window.handle_input(input);
    }
}

pub(crate) fn frame(mut state: RefMut<'_, WaylandClientState>) {
    if !state.scroll_event_received {
        return;
    }
    state.scroll_event_received = false;
    let continuous = state.continuous_scroll_delta.take();
    let discrete = state.discrete_scroll_delta.take();
    let mut inputs = Vec::new();
    if let Some(continuous) = continuous {
        if let Some(window) = state.mouse_focused_window.clone() {
            let finger = state.axis_source == AxisSource::Finger;
            let gesture_phase = ScrollGesture::delta_phase(&mut state.scroll_gesture, finger);
            inputs.push((
                window,
                event(
                    state.mouse_location.unwrap_or_default(),
                    state.modifiers,
                    ScrollDelta::Pixels(continuous),
                    phase(gesture_phase),
                ),
            ));
        }
    } else if let Some(discrete) = discrete {
        if let Some(window) = state.mouse_focused_window.clone() {
            inputs.push((
                window,
                event(
                    state.mouse_location.unwrap_or_default(),
                    state.modifiers,
                    ScrollDelta::Lines(discrete),
                    TouchPhase::Moved,
                ),
            ));
        }
    }
    if ScrollGesture::finish_frame(&mut state.scroll_gesture) {
        if let Some(window) = state.mouse_focused_window.clone() {
            inputs.push((
                window,
                event(
                    state.mouse_location.unwrap_or_default(),
                    state.modifiers,
                    ScrollDelta::Pixels(point(px(0.0), px(0.0))),
                    TouchPhase::Ended,
                ),
            ));
        }
    }
    drop(state);
    for (window, input) in inputs {
        window.handle_input(input);
    }
}
