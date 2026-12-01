//! Real retained history reflows its visible rows without preparing history again.
use super::{ChatPane, transcript_preparation_counts};
use crate::design;
use ::core::prelude::v1::test;
use gpui_kit::{AppContext as _, FollowMode, ListOffset, TestAppContext, VisualTestContext, size};
use serde_json::json;
use std::rc::Rc;

fn draw(visual: &mut VisualTestContext) {
    visual.run_until_parked();
    visual.update(|window, cx| window.draw(cx).clear(cx));
}

#[gpui_kit::test]
fn ten_thousand_rows_reflow_without_preparation_and_keep_the_scroll_anchor(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::surface_blend::initialize_for_ui_fixture();
        crate::native_motion::initialize_for_ui_fixture(cx);
    });
    let snapshot = Rc::new(json!({
        "settings":{"theme":"dark", "interfaceScale":100, "interfaceFontSize":14},
        "tasks":[{"id":"reflow-task", "agentId":"fixture-agent", "title":"Reflow fixture",
            "provider":"codex", "status":"idle", "queue":[], "hostId":"fixture-host", "cwd":""}],
        "agents":[{"id":"fixture-agent", "name":"Fixture agent", "provider":"codex"}],
        "messages":(0..10_000).map(|index| json!({
            "id":if index == 9_002 { "width-probe".into() } else { format!("row-{index}") },
            "taskId":"reflow-task", "role":"user", "createdAt":index + 1,
            "text":if index == 9_002 {
                "Responsive markdown keeps its logical anchor while the pane changes width. ".repeat(6)
            } else { format!("Short history row {index}") },
        })).collect::<Vec<_>>(),
        "events":[], "approvalRequests":[], "sharing":{}, "hosts":[], "channels":[],
    }));
    let (pane, visual) = cx.add_window_view(move |window, cx| {
        ChatPane::performance_fixture("reflow-task".into(), snapshot, window, cx)
    });
    visual.simulate_resize(size(gpui_kit::px(600.), gpui_kit::px(1_100.)));
    draw(visual);
    draw(visual);
    visual.update(|_, cx| {
        pane.update(cx, |pane, cx| {
            let list = &pane.transcripts["reflow-task"].list;
            list.set_follow_mode(FollowMode::Normal);
            list.scroll_to(ListOffset {
                item_ix: 9_000,
                offset_in_item: gpui_kit::px(0.),
            });
            // A programmatic ListState scroll must invalidate its retained
            // entity, like the real scroll handler; notifying only the pane
            // intentionally leaves the clean cached transcript sibling intact.
            pane.invalidate_transcript_list(cx);
        });
    });
    draw(visual);
    let baseline = transcript_preparation_counts();
    let anchor = visual.read(|cx| {
        pane.read(cx).transcripts["reflow-task"]
            .list
            .logical_scroll_top()
            .item_ix
    });
    let original_height = visual
        .debug_bounds("message-body-width-probe")
        .expect("visible probe")
        .size
        .height;
    let mut prior_width = visual
        .debug_bounds("message-bubble-width-probe")
        .unwrap()
        .size
        .width;
    for width in [540., 470., 450., 400., 360.] {
        visual.simulate_resize(size(gpui_kit::px(width), gpui_kit::px(1_100.)));
        draw(visual);
        draw(visual);
        assert_eq!(
            transcript_preparation_counts(),
            baseline,
            "width-only reflow must not visit the 10,000 retained messages"
        );
        let bubble = visual
            .debug_bounds("message-bubble-width-probe")
            .expect("probe remains visible");
        visual.read(|cx| {
            let pane = pane.read(cx);
            assert!(pane.compact_detail);
            let geometry = pane.transcript_geometry.get();
            let expected = design::ui_scaled_px(geometry.attachment_width());
            assert!(
                (bubble.size.width - expected).as_f32().abs() < 1.5,
                "visible bubble must use current geometry, including the 420px threshold"
            );
            assert_eq!(
                pane.transcripts["reflow-task"]
                    .list
                    .logical_scroll_top()
                    .item_ix,
                anchor
            );
            assert!(!pane.transcripts["reflow-task"].list.is_following_tail());
        });
        assert_ne!(
            bubble.size.width, prior_width,
            "visible geometry must change during reflow"
        );
        prior_width = bubble.size.width;
    }
    let narrow_height = visual
        .debug_bounds("message-body-width-probe")
        .unwrap()
        .size
        .height;
    assert!(
        narrow_height > original_height,
        "Markdown must wrap at the new visible width"
    );
}

#[gpui_kit::test]
fn narrow_final_answer_stays_inside_transcript_and_wraps(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::surface_blend::initialize_for_ui_fixture();
        crate::native_motion::initialize_for_ui_fixture(cx);
    });
    let snapshot = Rc::new(json!({
        "settings":{"theme":"dark", "interfaceScale":100, "interfaceFontSize":14},
        "tasks":[{"id":"narrow-task", "agentId":"fixture-agent", "title":"Narrow fixture",
            "provider":"codex", "status":"idle", "queue":[], "hostId":"fixture-host", "cwd":""}],
        "agents":[{"id":"fixture-agent", "name":"Codex", "provider":"codex"}],
        "messages":[{"id":"narrow-final", "taskId":"narrow-task", "role":"assistant",
            "phase":"final_answer", "streamStatus":"complete", "createdAt":1,
            "text":"Rebuilt and installed Monitter. The release build succeeded, all 13 pane tests passed, and the installed app's signature matches the package."}],
        "events":[], "approvalRequests":[], "sharing":{}, "hosts":[], "channels":[],
    }));
    let (_, visual) = cx.add_window_view(move |window, cx| {
        ChatPane::performance_fixture("narrow-task".into(), snapshot, window, cx)
    });
    let mut wide_body_height = None;
    for width in [360., 185.] {
        visual.simulate_resize(size(gpui_kit::px(width), gpui_kit::px(700.)));
        draw(visual);
        draw(visual);
        let viewport = visual.debug_bounds("retained-transcript-viewport").unwrap();
        let bubble = visual.debug_bounds("message-bubble-narrow-final").unwrap();
        let body = visual.debug_bounds("message-body-narrow-final").unwrap();
        assert!(
            bubble.left() >= viewport.left() - gpui_kit::px(0.5),
            "{width}px bubble starts outside transcript: {bubble:?} / {viewport:?}"
        );
        assert!(
            bubble.right() <= viewport.right() + gpui_kit::px(0.5),
            "{width}px bubble extends outside transcript: {bubble:?} / {viewport:?}"
        );
        let left_margin = (bubble.left() - viewport.left()).as_f32();
        let right_margin = (viewport.right() - bubble.right()).as_f32();
        assert!(
            (left_margin - right_margin).abs() <= 1.5,
            "{width}px final answer has uneven margins: left {left_margin}px, right {right_margin}px"
        );
        assert!(
            body.right() <= bubble.right() + gpui_kit::px(0.5),
            "{width}px body extends outside bubble: {body:?} / {bubble:?}"
        );
        if let Some(wide_height) = wide_body_height {
            assert!(
                body.size.height > wide_height,
                "final-answer markdown must wrap in the narrow pane"
            );
        } else {
            wide_body_height = Some(body.size.height);
        }
    }
}

#[gpui_kit::test]
fn joined_assistant_panels_share_reading_width_on_resize(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::surface_blend::initialize_for_ui_fixture();
        crate::native_motion::initialize_for_ui_fixture(cx);
    });
    let snapshot = Rc::new(json!({
        "settings":{"theme":"dark", "interfaceScale":100, "interfaceFontSize":14},
        "tasks":[{"id":"joined-task", "agentId":"fixture-agent", "title":"Joined width fixture",
            "provider":"codex", "status":"idle", "queue":[], "hostId":"fixture-host", "cwd":""}],
        "agents":[{"id":"fixture-agent", "name":"Codex", "provider":"codex"}],
        "messages":[
            {"id":"joined-first", "taskId":"joined-task", "role":"assistant",
                "phase":"commentary", "createdAt":1, "text":"I’ll check the layout."},
            {"id":"joined-middle", "taskId":"joined-task", "role":"assistant",
                "phase":"commentary", "createdAt":2, "text":"The panels share a reading column."},
            {"id":"joined-final", "taskId":"joined-task", "role":"assistant",
                "phase":"final_answer", "createdAt":3, "text":"Both panel edges now line up."},
            {"id":"independent-commentary", "taskId":"joined-task", "role":"assistant",
                "phase":"commentary", "createdAt":180_000, "text":"A separate comment."},
            {"id":"independent-final", "taskId":"joined-task", "role":"assistant",
                "phase":"final_answer", "createdAt":360_000, "text":"A separate final answer."},
        ],
        "events":[], "approvalRequests":[], "sharing":{}, "hosts":[], "channels":[],
    }));
    let (pane, visual) = cx.add_window_view(move |window, cx| {
        ChatPane::performance_fixture("joined-task".into(), snapshot, window, cx)
    });

    let mut previous_width = None;
    for width in [1_100., 550., 360.] {
        visual.simulate_resize(size(gpui_kit::px(width), gpui_kit::px(850.)));
        draw(visual);
        draw(visual);
        let full = visual
            .debug_bounds("message-bubble-independent-final")
            .unwrap();
        for selector in [
            "message-bubble-joined-first",
            "message-bubble-joined-middle",
            "message-bubble-joined-final",
        ] {
            let joined = visual.debug_bounds(selector).unwrap();
            assert!(
                (joined.left() - full.left()).as_f32().abs() < 1.
                    && (joined.right() - full.right()).as_f32().abs() < 1.,
                "{selector} at {width}px must share both edges of the reading column: {joined:?} / {full:?}"
            );
        }
        let independent = visual
            .debug_bounds("message-bubble-independent-commentary")
            .unwrap();
        let fraction = visual.read(|cx| pane.read(cx).transcript_geometry.get().bubble_fraction());
        assert!(
            (independent.size.width - full.size.width * fraction).as_f32().abs() < 1.,
            "independent commentary must retain its responsive width at {width}px"
        );
        if let Some(previous_width) = previous_width {
            assert!(full.size.width < previous_width);
        }
        previous_width = Some(full.size.width);
    }
}
