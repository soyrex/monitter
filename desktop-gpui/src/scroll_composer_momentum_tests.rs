//! A composer reveal must not interrupt a captured transcript scroll gesture.
use gpui_kit::{
    Context, IntoElement, ListAlignment, ListOffset, ListState,
    ParentElement as _, Render, ScrollDelta, ScrollWheelEvent, Styled as _, TestAppContext,
    TouchPhase, VisualTestContext, Window, div, list, point, px, size,
};
use std::time::Duration;

struct Fixture {
    list: ListState,
    composer_hidden: bool,
}

impl Render for Fixture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let hidden = if self.composer_hidden {
            px(120.)
        } else {
            px(0.)
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div().flex_1().min_h_0().child(
                    list(self.list.clone(), |index, _, _| {
                        div()
                            .h(px(30. + (index % 5) as f32 * 7.))
                            .w_full()
                            .into_any_element()
                    })
                    .size_full(),
                ),
            )
            .child(div().h(px(120.)).flex_shrink_0().mb(-hidden))
    }
}

fn draw(visual: &mut VisualTestContext) {
    visual.run_until_parked();
    visual.update(|window, cx| window.draw(cx).clear(cx));
}

fn tick(visual: &mut VisualTestContext) {
    // Momentum uses std::time::Instant, rather than the test executor's clock.
    std::thread::sleep(Duration::from_millis(16));
    visual.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
}

fn later(a: ListOffset, b: ListOffset) -> bool {
    a.item_ix > b.item_ix || (a.item_ix == b.item_ix && a.offset_in_item > b.offset_in_item)
}

#[gpui_kit::test]
fn downward_momentum_survives_composer_revealing_over_pointer(cx: &mut TestAppContext) {
    cx.update(|cx| gpui_kit::init(cx));
    let state = ListState::new(200, ListAlignment::Bottom, px(800.)).measure_all();
    state.scroll_to(ListOffset {
        item_ix: 60,
        offset_in_item: px(0.),
    });
    let list_state = state.clone();
    let (fixture, visual) = cx.add_window_view(move |_, _| Fixture {
        list: list_state,
        composer_hidden: true,
    });
    visual.simulate_resize(size(px(600.), px(400.)));
    visual.update(|window, _| window.activate_window());
    draw(visual);

    let pointer = point(px(200.), px(350.));
    visual.simulate_event(gpui_kit::MouseMoveEvent {
        position: pointer,
        pressed_button: None,
        modifiers: Default::default(),
    });
    let event = |phase, delta| ScrollWheelEvent {
        position: pointer,
        delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
        touch_phase: phase,
        ..Default::default()
    };
    visual.simulate_event(event(TouchPhase::Started, -60.));
    draw(visual);
    visual.simulate_event(event(TouchPhase::Ended, 0.));
    let released = state.logical_scroll_top();
    tick(visual);
    let before_reveal = state.logical_scroll_top();
    assert!(
        later(before_reveal, released),
        "the release must start downward momentum"
    );

    visual.update(|_, cx| {
        fixture.update(cx, |fixture, cx| {
            fixture.composer_hidden = false;
            cx.notify();
        })
    });
    draw(visual);
    let after_reveal = state.logical_scroll_top();
    for _ in 0..3 {
        tick(visual);
    }
    let after_coast = state.logical_scroll_top();
    assert!(
        later(after_coast, after_reveal),
        "downward momentum stopped after the composer covered the pointer: {after_reveal:?} -> {after_coast:?}"
    );
    // Physical pointer movement out of the list still interrupts the gesture.
    visual.simulate_event(gpui_kit::MouseMoveEvent {
        position: point(pointer.x, pointer.y + px(5.)),
        pressed_button: None,
        modifiers: Default::default(),
    });
    tick(visual);
    let stopped = state.logical_scroll_top();
    assert_eq!(stopped.item_ix, after_coast.item_ix);
    assert_eq!(stopped.offset_in_item, after_coast.offset_in_item);
}
