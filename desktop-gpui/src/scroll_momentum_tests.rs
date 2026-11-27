//! Native scroll integration without starting a backend or opening real windows.
use gpui_kit::{
    Context, IntoElement, ListAlignment, ListState, Render, Styled as _, TestAppContext,
    TouchPhase, Window, div, list, point, px,
};

struct Fixture(ListState);
impl Render for Fixture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        list(self.0.clone(), |_, _, _| {
            div().h(px(40.)).w_full().into_any_element()
        })
        .size_full()
    }
}

#[gpui_kit::test]
fn momentum_coasts_both_directions_away_from_list_boundaries(cx: &mut TestAppContext) {
    let state = ListState::new(200, ListAlignment::Bottom, px(8000.)).measure_all();
    let fixture_state = state.clone();
    let (_, visual) = cx.add_window_view(move |_, _| Fixture(fixture_state));
    visual.update(|window, _| window.activate_window());
    visual.run_until_parked();
    visual.update(|window, cx| window.draw(cx).clear(cx));
    for direction in [60., -60.] {
        state.scroll_to(gpui_kit::ListOffset {
            item_ix: 80,
            offset_in_item: px(0.),
        });
        visual.update(|window, cx| window.draw(cx).clear(cx));
        for (touch_phase, y) in [(TouchPhase::Started, direction), (TouchPhase::Moved, 0.), (TouchPhase::Ended, 0.)] {
            visual.simulate_event(gpui_kit::ScrollWheelEvent {
                position: point(px(100.), px(100.)),
                delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(y))),
                touch_phase,
                ..Default::default()
            });
        }
        for _ in 0..3 {
            let before = state.scroll_px_offset_for_scrollbar().y;
            visual.update(|window, cx| {
                window.simulate_next_frame(cx);
            });
            let after = state.scroll_px_offset_for_scrollbar().y;
            assert!(
                if direction > 0. {
                    after > before
                } else {
                    after < before
                },
                "no coast for direction {direction}: {before:?} -> {after:?}"
            );
            visual.update(|window, cx| window.draw(cx).clear(cx));
        }
    }
}

#[gpui_kit::test]
fn momentum_finger_hold_stops_without_movement_and_release_does_not_restart(
    cx: &mut TestAppContext,
) {
    let state = ListState::new(30, ListAlignment::Bottom, px(1200.)).measure_all();
    let fixture_state = state.clone();
    let (_, visual) = cx.add_window_view(move |_, _| Fixture(fixture_state));
    visual.update(|window, _| window.activate_window());
    visual.run_until_parked();
    visual.update(|window, cx| window.draw(cx).clear(cx));
    let event = |touch_phase, y| gpui_kit::ScrollWheelEvent {
        position: point(px(100.), px(100.)),
        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(y))),
        touch_phase,
        ..Default::default()
    };
    visual.simulate_event(event(TouchPhase::Started, 60.));
    visual.simulate_event(event(TouchPhase::Ended, 0.));
    let released = state.scroll_px_offset_for_scrollbar().y;
    visual.update(|window, cx| {
        window.simulate_next_frame(cx);
    });
    let moving = state.scroll_px_offset_for_scrollbar().y;
    assert!(
        moving > released,
        "the list must be coasting before contact"
    );
    // Wayland hold begin produces cancellation with no scroll delta.
    visual.simulate_event(event(TouchPhase::Cancelled, 0.));
    visual.update(|window, cx| {
        window.simulate_next_frame(cx);
    });
    assert_eq!(state.scroll_px_offset_for_scrollbar().y, moving);
    visual.simulate_event(event(TouchPhase::Ended, 0.));
    visual.update(|window, cx| {
        window.simulate_next_frame(cx);
    });
    assert_eq!(state.scroll_px_offset_for_scrollbar().y, moving);
    visual.update(|window, cx| assert_eq!(window.simulate_next_frame(cx), 0));
}

#[gpui_kit::test]
fn momentum_release_detaches_reader_and_jump_cancels_coast(cx: &mut TestAppContext) {
    let state = ListState::new(30, ListAlignment::Bottom, px(1200.)).measure_all();
    state.set_follow_mode(gpui_kit::FollowMode::Tail);
    let fixture_state = state.clone();
    let (_, visual) = cx.add_window_view(move |_, _| Fixture(fixture_state));
    visual.update(|window, _| window.activate_window());
    visual.run_until_parked();
    visual.update(|window, cx| window.draw(cx).clear(cx));
    let initial = state.scroll_px_offset_for_scrollbar().y;
    for (touch_phase, y) in [(TouchPhase::Started, 60.), (TouchPhase::Ended, 0.)] {
        visual.simulate_event(gpui_kit::ScrollWheelEvent {
            position: point(px(100.), px(100.)),
            delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(y))),
            touch_phase,
            ..Default::default()
        });
    }
    assert!(state.scroll_px_offset_for_scrollbar().y > initial);
    assert!(!state.is_following_tail());
    let released = state.scroll_px_offset_for_scrollbar().y;
    visual.update(|window, cx| {
        assert!(window.is_window_active());
        assert!(window.simulate_next_frame(cx) > 0);
    });
    assert!(state.scroll_px_offset_for_scrollbar().y > released);
    // A redraw creates new hitbox identifiers; coasting must survive it.
    let first_frame = state.scroll_px_offset_for_scrollbar().y;
    visual.update(|window, cx| window.draw(cx).clear(cx));
    visual.update(|window, cx| {
        window.simulate_next_frame(cx);
    });
    assert!(state.scroll_px_offset_for_scrollbar().y > first_frame);
    state.scroll_to_end();
    let expected = state.logical_scroll_top();
    visual.update(|window, cx| {
        window.simulate_next_frame(cx);
    });
    let actual = state.logical_scroll_top();
    assert_eq!(actual.item_ix, expected.item_ix);
    assert_eq!(actual.offset_in_item, expected.offset_in_item);
    visual.update(|window, cx| assert_eq!(window.simulate_next_frame(cx), 0));
}
