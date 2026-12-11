//! Regression coverage for the content cache and per-frame visibility probe
//! used by `NativePanel` in `docking.rs`.
use super::{NativePanel, PaintState, PaneSpec};
use gpui::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _,
    TestAppContext, Window, div,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

struct CountedContent {
    renders: Rc<Cell<usize>>,
}

impl Render for CountedContent {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        div().debug_selector(|| "counted-pane-content".into()).size_full()
            .underline().child("Counted pane content")
    }
}

struct NativePanelCacheHarness {
    panel: Entity<NativePanel>,
    renders: Rc<Cell<usize>>,
    hidden: bool,
    mounted: bool,
}

impl Render for NativePanelCacheHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        let body = div().size_full();
        if !self.mounted { return body; }
        let slot = div().size_full();
        let slot = if self.hidden { slot.hidden() } else { slot };
        body.child(slot.child(self.panel.clone()))
    }
}

/// A workspace redraw must replay cached pane content, while a notification
/// from that content invalidates the cache. The visibility canvas is outside
/// the cached subtree, so it must still mark the pane painted on each frame.
#[gpui::test]
fn native_panel_caches_content_but_repaints_visibility_each_frame(cx: &mut TestAppContext) {
    cx.update(|cx| gpui_kit::init(cx));

    let renders = Rc::new(Cell::new(0));
    let harness_renders = Rc::new(Cell::new(0));
    let paint = Rc::new(RefCell::new(PaintState {
        shown: true,
        ..Default::default()
    }));
    let content_entity = Rc::new(RefCell::new(None));
    let render_count = renders.clone();
    let paint_state = paint.clone();
    let retained_content = content_entity.clone();
    let retained_harness_renders = harness_renders.clone();
    let (harness, cx) = cx.add_window_view(move |_, cx| {
        let content = cx.new(|_| CountedContent {
            renders: render_count,
        });
        *retained_content.borrow_mut() = Some(content.clone());
        let focus = cx.focus_handle();
        let panel = cx.new(|_| NativePanel {
            spec: PaneSpec {
                id: "cache-test-pane".into(),
                title: "Cache test".into(),
                content: content.clone().into(),
                focus,
                lifecycle: None,
                closable: true,
            },
            lazy_factory: None,
            saved_watch_mode: None,
            active: false,
            paint: paint_state,
            removed: false,
            retaining_layout: Rc::new(Cell::new(false)),
            appearance: Rc::new(Cell::new(None)),
            auto_hide_tabs: Rc::new(Cell::new(false)),
            background: None, working: false, _activity_subscription: None, dock_group: None,
            working_glow: Default::default(),
        });
        NativePanelCacheHarness {
            panel,
            hidden: false,
            mounted: true,
            renders: retained_harness_renders,
        }
    });

    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let content_baseline = renders.get();
    assert!(content_baseline > 0, "initial frames render pane content");
    assert!(paint.borrow().painted.contains("cache-test-pane"));

    // An unrelated parent invalidation redraws NativePanel but should replay
    // its cached content. Clearing the probe first proves its canvas still ran.
    paint.borrow_mut().painted.clear();
    let parent_baseline = harness_renders.get();
    harness.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        harness_renders.get() > parent_baseline,
        "parent redraw occurred"
    );
    assert_eq!(
        renders.get(),
        content_baseline,
        "unrelated parent redraw reuses content"
    );
    assert!(
        paint.borrow().painted.contains("cache-test-pane"),
        "uncached visibility canvas marks the pane painted on the replayed frame"
    );

    // A content entity change must invalidate the cached subtree.
    let content = content_entity
        .borrow()
        .as_ref()
        .expect("test content entity retained")
        .clone();
    content.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(
        renders.get(),
        content_baseline + 1,
        "content notification refreshes cache"
    );

    // Paint observers belong to the current drawn range, including when the
    // panel is retained. A collapsed or unmounted panel must not replay one.
    for (hidden, mounted, expected_visible) in [
        (true, true, false),
        (false, true, true),
        (false, false, false),
        (false, true, true),
    ] {
        paint.borrow_mut().painted.clear();
        harness.update(cx, |harness, cx| {
            harness.hidden = hidden;
            harness.mounted = mounted;
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(paint.borrow().painted.contains("cache-test-pane"), expected_visible,
            "paint observation follows collapsed and mounted state");
        paint.borrow_mut().painted.clear();
        harness.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(paint.borrow().painted.contains("cache-test-pane"), expected_visible,
            "a later replay cannot resurrect a hidden or removed observation");
    }
}

struct ScrollingContent {
    list: gpui::ListState,
    renders: Rc<Cell<usize>>,
}
impl Render for ScrollingContent {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        gpui::list(self.list.clone(), |_, _, _| {
            div().h(gpui::px(60.)).w_full().into_any_element()
        })
        .w_full()
        .h_full()
    }
}

#[gpui::test]
fn cached_native_panel_scrolls_repeatedly_after_parent_replay(cx: &mut TestAppContext) {
    cx.update(|cx| gpui_kit::init(cx));
    let state = gpui::ListState::new(100, gpui::ListAlignment::Top, gpui::px(100.));
    let list = state.clone();
    let renders = Rc::new(Cell::new(0));
    let render_count = renders.clone();
    let (harness, cx) = cx.add_window_view(move |_, cx| {
        let content = cx.new(|_| ScrollingContent {
            list,
            renders: render_count,
        });
        let focus = cx.focus_handle();
        let panel = cx.new(|_| NativePanel {
            spec: PaneSpec {
                id: "chat:scroll-test".into(),
                title: "Scroll".into(),
                content: content.into(),
                focus,
                lifecycle: None,
                closable: true,
            },
            lazy_factory: None,
            saved_watch_mode: None,
            active: false,
            paint: Rc::new(RefCell::new(PaintState::default())),
            removed: false,
            retaining_layout: Rc::new(Cell::new(false)),
            appearance: Rc::new(Cell::new(None)),
            auto_hide_tabs: Rc::new(Cell::new(false)),
            background: None, working: false, _activity_subscription: None, dock_group: None,
            working_glow: Default::default(),
        });
        NativePanelCacheHarness {
            panel,
            hidden: false,
            mounted: true,
            renders: Rc::new(Cell::new(0)),
        }
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    harness.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let baseline = renders.get();
    for _ in 0..3 {
        let before = state.logical_scroll_top();
        cx.simulate_event(gpui::ScrollWheelEvent {
            position: gpui::point(gpui::px(100.), gpui::px(100.)),
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-120.))),
            ..Default::default()
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let after = state.logical_scroll_top();
        assert!(
            after.item_ix > before.item_ix || after.offset_in_item > before.offset_in_item,
            "each wheel moves the list"
        );
    }
    assert!(renders.get() > baseline, "wheel invalidates cached content");
}

struct NestedCachedParent {
    child: Entity<CountedContent>,
    renders: Rc<Cell<usize>>,
    width: f32,
    color: u32,
}
impl Render for NestedCachedParent {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        div().w(gpui::px(self.width)).h_full().text_color(gpui::rgb(self.color))
            .child(self.child.clone().cached(gpui::StyleRefinement::default().size_full()))
    }
}
struct NestedCacheHarness(Entity<NestedCachedParent>);
impl Render for NestedCacheHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone().cached(gpui::StyleRefinement::default().size_full()))
    }
}

#[gpui::test]
fn nested_cache_rebuilds_skipped_child_and_respects_changes_and_explicit_refresh(cx: &mut TestAppContext) {
    cx.update(|cx| gpui_kit::init(cx));
    let parent_renders = Rc::new(Cell::new(0));
    let child_renders = Rc::new(Cell::new(0));
    let parent_slot = Rc::new(RefCell::new(None));
    let retained = parent_slot.clone();
    let parents = parent_renders.clone();
    let children = child_renders.clone();
    let (_, cx) = cx.add_window_view(move |_, cx| {
        let child = cx.new(|_| CountedContent { renders: children });
        let parent = cx.new(|_| NestedCachedParent { child, renders: parents, width: 180., color: 0x222222 });
        *retained.borrow_mut() = Some(parent.clone());
        NestedCacheHarness(parent)
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let parent = parent_slot.borrow().as_ref().unwrap().clone();
    let child = parent.update(cx, |parent, _| parent.child.clone());
    let initial_child = child_renders.get();
    let initial_parent = parent_renders.get();
    let initial_bounds = cx.debug_bounds("counted-pane-content").expect("child painted");
    parent.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(parent_renders.get() > initial_parent);
    // Fast rebases nested retained records when replaying their parent, so
    // frame-safe reuse no longer requires rendering the clean child again.
    assert_eq!(child_renders.get(), initial_child, "clean child reuses rebased frame ranges");
    assert_eq!(cx.debug_bounds("counted-pane-content"), Some(initial_bounds),
        "replayed child keeps its actual painted bounds");
    child.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let after_notify = child_renders.get();
    assert!(after_notify > initial_child, "child notification invalidates its cache");
    parent.update(cx, |parent, cx| { parent.width = 240.; cx.notify(); });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let after_bounds = child_renders.get();
    assert!(after_bounds > after_notify, "changed child bounds invalidate its cache");
    assert!(cx.debug_bounds("counted-pane-content").unwrap().size.width > initial_bounds.size.width,
        "painted child output uses the changed width");
    let inherited_before = cx.update(|window, _| window.painted_underlines()[0].color);
    parent.update(cx, |parent, cx| { parent.color = 0xff0000; cx.notify(); });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let after_text = child_renders.get();
    assert!(after_text > after_bounds, "inherited text style invalidates its cache");
    let inherited_after = cx.update(|window, _| window.painted_underlines()[0].color);
    assert_ne!(inherited_after, inherited_before, "painted child text inherits changed color");
    cx.update(|window, cx| { window.refresh(); window.draw(cx).clear(cx); });
    assert!(child_renders.get() > after_text, "explicit refresh invalidates clean descendants");
}

#[cfg(feature = "performance-profiling")]
#[gpui::test]
fn pane_background_hover_keeps_focus_cache_and_settles_without_callbacks(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::native_motion::initialize_for_ui_fixture(cx);
    });
    let renders = Rc::new(Cell::new(0));
    let capture = renders.clone();
    let (harness, visual) = cx.add_window_view(move |window, cx| {
        let content = cx.new(|_| CountedContent { renders: capture });
        let palette = crate::design::palette(&serde_json::Value::Null, window.appearance());
        let appearance = crate::pane_appearance::PaneAppearance::from_settings(
            &serde_json::json!({"dimInactivePanes":false,"focusFollowsMouse":false}), palette);
        let panel = cx.new(|cx| NativePanel {
            spec: PaneSpec { id: "chat:background-probe".into(), title: "Probe".into(),
                content: content.into(), focus: cx.focus_handle(), lifecycle: None, closable: true },
            lazy_factory: None, saved_watch_mode: None, active: false,
            paint: Rc::new(RefCell::new(PaintState { shown: true, ..Default::default() })),
            removed: false, retaining_layout: Rc::new(Cell::new(false)),
            appearance: Rc::new(Cell::new(Some(appearance))), auto_hide_tabs: Rc::new(Cell::new(false)),
            background: None, working: false, _activity_subscription: None, dock_group: None,
            working_glow: Default::default(),
        });
        NativePanelCacheHarness { panel, renders: Rc::new(Cell::new(0)), hidden: false, mounted: true }
    });
    visual.simulate_mouse_move(gpui::point(gpui::px(10000.), gpui::px(10000.)), None, gpui::Modifiers::default());
    visual.update(|window, cx| { window.draw(cx).clear(cx); window.simulate_next_frame(cx); });
    let before = renders.get();
    let original_focus = visual.update(|window, cx| window.focused(cx));
    visual.simulate_mouse_move(gpui::point(gpui::px(20.), gpui::px(20.)), None, gpui::Modifiers::default());
    visual.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert_eq!(window.focused(cx), original_focus, "hover emphasis must not focus a pane");
        assert!(window.simulate_next_frame(cx) >= 1, "painted background should request its finite transition");
    });
    for _ in 0..5 {
        visual.update(|window, cx| { window.draw(cx).clear(cx); window.simulate_next_frame(cx); });
        assert_eq!(renders.get(), before, "background frames must replay cached content");
    }
    let panel = harness.read_with(visual, |view, _| view.panel.clone());
    visual.update(|window, cx| {
        let focus = panel.read(cx).spec.focus.clone();
        window.focus(&focus, cx);
        panel.update(cx, |_, cx| cx.notify());
        window.draw(cx).clear(cx);
        assert!(focus.contains_focused(window, cx), "semantic focus should move immediately");
    });
    let after_focus = renders.get();
    for _ in 0..5 {
        visual.update(|window, cx| { window.draw(cx).clear(cx); window.simulate_next_frame(cx); });
        assert_eq!(renders.get(), after_focus, "background-only frames must replay the focused content cache");
    }
    visual.update(|window, cx| {
        cx.set_reduce_motion(true);
        window.draw(cx).clear(cx);
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
        assert_eq!(window.simulate_next_frame(cx), 0, "settled background has no remaining frame demand");
    });
}

/// Paint the production content/decorations hierarchy, so a second inherited
/// content opacity cannot quietly attenuate the working gradient again.
struct WorkingHighlightHarness {
    field: Entity<crate::activity_sparkles::SparkleField>,
    content_opacity: f32,
}
impl Render for WorkingHighlightHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        super::pane_content_layers(
            div().size_full().bg(gpui::rgb(0xff0000)).into_any_element(),
            [self.field.clone()], self.content_opacity,
        )
    }
}

#[gpui::test]
fn working_highlight_fades_only_ten_percent_independent_of_content_dimming(cx: &mut TestAppContext) {
    cx.update(|cx| gpui_kit::init(cx));
    for dark in [false, true] {
        let palette = crate::design::palette(&serde_json::json!({}), if dark {
            gpui::WindowAppearance::Dark
        } else { gpui::WindowAppearance::Light });
        let (harness, visual) = cx.add_window_view(|_, cx| {
            let field = cx.new(|_| {
                let mut field = crate::activity_sparkles::SparkleField::new(
                    "focus-highlight-test".into(), crate::activity_sparkles::SparkleLayout::Pane,
                    false, palette, false,
                );
                field.set_visible(true);
                field
            });
            WorkingHighlightHarness { field, content_opacity: 1. }
        });
        visual.run_until_parked();
        let field = harness.read_with(visual, |harness, _| harness.field.clone());
        let mut focused_alpha = 0.;
        for (active, content_opacity) in [(true, 1.), (false, 0.1), (false, 0.6), (false, 0.9), (true, 1.)] {
            field.update(visual, |field, cx| { field.set_active_pane(active); cx.notify(); });
            harness.update(visual, |harness, cx| { harness.content_opacity = content_opacity; cx.notify(); });
            visual.run_until_parked();
            let (gradient_alpha, content_alpha) = visual.update(|window, cx| {
                window.draw(cx).clear(cx);
                let quads = window.painted_quads();
                let gradient = quads.iter().find_map(|quad| {
                    let background = serde_json::to_value(quad.background).unwrap();
                    (background["tag"] == "LinearGradient").then(|| {
                        serde_json::from_value::<gpui::Rgba>(background["colors"][1]["color"].clone()).unwrap().a
                    })
                }).expect("working pane gradient painted");
                let content = quads.iter().find_map(|quad| {
                    let color = quad.background.as_solid()?;
                    let rgba = gpui::Rgba::from(color);
                    (rgba.r > 0.99 && rgba.g < 0.01 && rgba.b < 0.01).then_some(rgba.a)
                }).expect("content probe painted");
                (gradient, content)
            });
            assert!((content_alpha - content_opacity).abs() < 0.005, "content keeps configured dimming");
            if active {
                if focused_alpha == 0. { focused_alpha = gradient_alpha; }
                assert!((gradient_alpha - focused_alpha).abs() < 0.005, "focus restores full highlight");
            } else {
                assert!((gradient_alpha / focused_alpha - 0.9).abs() < 0.025,
                    "unfocused highlight stays at90 percent in both themes regardless of content opacity: {gradient_alpha}/{focused_alpha}");
            }
        }
    }
}
