//! Bounded touchpad inertia for native virtualized lists on Linux.
use crate::elements::{ListOffset, ListState, StateInner};
use crate::{
    App, EntityId, HitboxId, Pixels, PlatformInput, Point, ScrollDelta, ScrollWheelEvent,
    TouchPhase, Window, point, px,
};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
    time::Instant,
};

mod physics;
#[derive(Default)]
pub(crate) struct Momentum {
    motion: physics::Momentum,
    hitbox: Option<HitboxId>,
}

// Hitbox identifiers change across redraws. Keep the current one with the list,
// including when a retained list reuses an earlier paint.
pub(crate) fn painted(state: &ListState, hitbox: HitboxId) {
    state.0.borrow_mut().fast_momentum.hitbox = Some(hitbox);
}
use physics::{MAX_DURATION, MIN_SPEED, step};

pub(crate) fn cancel(state: &Rc<RefCell<StateInner>>) {
    let mut state = state.borrow_mut();
    state.fast_momentum.motion.cancel();
}

#[derive(Default)]
pub(crate) struct WindowInput(u64);

pub(crate) fn note_input(state: &mut WindowInput, event: &PlatformInput) {
    if cfg!(target_os = "linux")
        && matches!(
            event,
            PlatformInput::KeyDown(_)
                | PlatformInput::MouseDown(_)
                | PlatformInput::MouseExited(_)
                | PlatformInput::ScrollWheel(_)
                | PlatformInput::Touch(_)
        )
    {
        state.0 = state.0.wrapping_add(1);
    }
}

pub(crate) fn input(
    state: &ListState,
    event: &ScrollWheelEvent,
    view: EntityId,
    hitbox: HitboxId,
    window: &mut Window,
    cx: &App,
) {
    if !cfg!(target_os = "linux") {
        return;
    }
    let now = Instant::now();
    let mut inner = state.0.borrow_mut();
    inner.fast_momentum.hitbox = Some(hitbox);
    let momentum = &mut inner.fast_momentum.motion;
    match (event.touch_phase, event.delta) {
        (TouchPhase::Started, ScrollDelta::Pixels(delta)) => momentum.start(delta.y.0, now),
        (TouchPhase::Moved, ScrollDelta::Pixels(delta)) => momentum.moved(delta.y.0, now),
        (TouchPhase::Ended, ScrollDelta::Pixels(_)) => {
            if let Some(velocity) = momentum.end(now, cx.reduce_motion()) {
                let generation = momentum.generation;
                drop(inner);
                schedule(
                    Rc::downgrade(&state.0),
                    generation,
                    velocity,
                    now,
                    now,
                    view,
                    window.fast_scroll_input.0,
                    window.mouse_position(),
                    None,
                    window,
                );
            }
        }
        _ => momentum.cancel(),
    }
}

fn same_offset(a: ListOffset, b: ListOffset) -> bool {
    a.item_ix == b.item_ix && a.offset_in_item == b.offset_in_item
}

fn schedule(
    state: Weak<RefCell<StateInner>>,
    generation: u64,
    velocity: f32,
    started: Instant,
    previous: Instant,
    view: EntityId,
    input_epoch: u64,
    pointer_position: Point<Pixels>,
    expected: Option<ListOffset>,
    window: &Window,
) {
    window.on_next_frame(move |window, cx: &mut App| {
        let Some(state) = state.upgrade() else { return };
        let now = Instant::now();
        let elapsed = now.duration_since(started).as_secs_f32();
        if window.fast_scroll_input.0 != input_epoch
            || state.borrow().fast_momentum.motion.generation != generation
        {
            return;
        }
        let hitbox = state.borrow().fast_momentum.hitbox;
        let target_present = hitbox.is_some_and(|id| {
            window
                .rendered_frame
                .hitboxes
                .iter()
                .any(|hitbox| hitbox.id == id)
        });
        // Layout can move the composer over a stationary pointer. Keep the
        // captured list until actual pointer movement leaves it, or it vanishes.
        let pointer_left = window.mouse_position() != pointer_position
            && hitbox.is_none_or(|hitbox| !hitbox.should_handle_scroll(window));
        if elapsed > MAX_DURATION
            || !window.is_visible()
            || !window.is_window_active()
            || cx.reduce_motion()
            || !target_present
            || pointer_left
        {
            cancel(&state);
            return;
        }
        let mut inner = state.borrow_mut();
        if inner.fast_momentum.motion.generation != generation {
            return;
        }
        let before = inner.logical_scroll_top();
        if expected.is_some_and(|offset| !same_offset(offset, before)) {
            return;
        }
        let Some(bounds) = inner.last_layout_bounds else {
            return;
        };
        let (distance, next_velocity) = step(
            velocity,
            now.duration_since(previous).as_secs_f32().min(0.05),
        );
        inner.scroll(
            &before,
            bounds.size.height,
            point(px(0.), px(distance)),
            view,
            window,
            cx,
        );
        let after = inner.logical_scroll_top();
        drop(inner);
        if !same_offset(before, after) && next_velocity.abs() >= MIN_SPEED {
            schedule(
                Rc::downgrade(&state),
                generation,
                next_velocity,
                started,
                now,
                view,
                input_epoch,
                window.mouse_position(),
                Some(after),
                window,
            );
        }
    });
}
