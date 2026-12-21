//! Exercise the actual desktop overview mount and retained navigation without provider IO.
use crate::design::ui_scaled_px as px;
use crate::{Desktop, chat, design, docking};
use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AppContext as _, Context, Entity, Focusable as _, IntoElement, Render, TestAppContext,
    VisualTestContext, Window, size,
};
use monitter_lib::experimental_desktop::{DesktopService, NativePreferences, NativeTileTheme};
use serde_json::json;
use std::rc::Rc;

struct Harness(Entity<Desktop>);
impl Render for Harness {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.0.update(cx, |desktop, cx| {
            desktop.render(window, cx).into_any_element()
        })
    }
}

fn fixture<'a>(
    cx: &'a mut TestAppContext,
    theme: &str,
    tile: NativeTileTheme,
    font: u32,
) -> (Entity<Desktop>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::surface_blend::initialize_for_ui_fixture();
        crate::native_motion::initialize_for_ui_fixture(cx);
    });
    let mut retained = None;
    let (_, visual) = cx.add_window_view(|window, cx| {
        let desktop = cx.new(|cx| {
            let mut desktop = Desktop::new(window, cx);
            desktop.preferences = Some(NativePreferences::default());
            desktop.preferences.as_mut().unwrap().data.appearance.tile_theme = tile;
            desktop.preferences_busy = false;
            desktop.window.preferences_restore = false;
            desktop.window.preferences_restoring = false;
            desktop.window.preferences_restore_suppressed = false;
            desktop.startup_pending = false;
            desktop.workspace_window_restore_pending = false;
            desktop.snapshot = Rc::new(json!({
                "settings":{"theme":theme,"interfaceFontSize":font,"interfaceDensity":"normal",
                    "nativeTileTheme":if tile == NativeTileTheme::Tern {"tern"} else {"monitter"}},
                "tasks":[{"id":"overview-task","title":"Review native activity","agentId":"overview-agent","projectId":"overview-project","status":"running","updatedAt":chrono::Utc::now().timestamp_millis(),"queue":[]}],
                "agents":[{"id":"overview-agent","name":"Codex","provider":"codex"}],
                "projects":[{"id":"overview-project","name":"Monitter","color":"#7c5cbf","icon":"rocket"}],
                "messages":[],"events":[],"approvalRequests":[],"queuedMessages":[],"hosts":[],"channels":[]
            }));
            desktop
        });
        retained = Some(desktop.clone());
        gpui_kit::component::Root::new(cx.new(|_| Harness(desktop)), window, cx)
    });
    (retained.unwrap(), visual)
}

fn draw(visual: &mut VisualTestContext) {
    visual.run_until_parked();
    visual.update(|window, cx| window.draw(cx).clear(cx));
}

#[gpui_kit::test]
fn activity_delegated_cards_follow_their_parent_in_both_themes(cx: &mut TestAppContext) {
    for theme in ["light", "dark"] {
        let (desktop, visual) = fixture(cx, theme, NativeTileTheme::Monitter, 14);
        visual.simulate_resize(size(px(1800.), px(1100.)));
        visual.update(|window, cx| {
            cx.set_reduce_motion(true);
            desktop.update(cx, |desktop, cx| {
                let mut snapshot = (*desktop.snapshot).clone();
                let now = chrono::Utc::now().timestamp_millis();
                for id in ["delegate-one", "delegate-two", "nested-delegate"] {
                    snapshot["tasks"].as_array_mut().unwrap().push(json!({
                        "id":id,"title":id,"agentId":"overview-agent","projectId":null,
                        "status":"running","updatedAt":now,"queue":[]
                    }));
                }
                snapshot["collaborations"] = json!([
                    {"id":"one","kind":"delegation","fromTaskId":"overview-task","toTaskId":"delegate-one"},
                    {"id":"two","kind":"delegation","fromTaskId":"overview-task","toTaskId":"delegate-two"},
                    {"id":"nested","kind":"delegation","fromTaskId":"delegate-one","toTaskId":"nested-delegate"}
                ]);
                desktop.snapshot = Rc::new(snapshot);
                desktop.toggle_activity_overview(window, cx);
            });
        });
        draw(visual);
        let hub = visual.debug_bounds("activity-hub-overview-project").expect("parent project");
        assert!(visual.debug_bounds("activity-hub-").is_none(), "delegations do not create a No project hub");
        let parent = visual.debug_bounds("activity-card-overview-task").unwrap();
        let child_selectors = ["activity-card-delegate-one", "activity-card-delegate-two", "activity-card-nested-delegate"];
        let children = child_selectors.map(|selector|
            visual.debug_bounds(selector).expect("delegated card is mounted"));
        let cards = [parent, children[0], children[1], children[2]];
        for (index, card) in cards.iter().enumerate() {
            for other in cards.iter().skip(index + 1) {
                assert!(card.right() <= other.left() || other.right() <= card.left()
                    || card.bottom() <= other.top() || other.bottom() <= card.top(),
                    "parent and descendants must not overlap: {card:?} / {other:?}");
            }
        }
        let start = parent.center();
        let end = gpui_kit::point(start.x + px(42.), start.y + px(24.));
        visual.simulate_mouse_down(start, gpui_kit::MouseButton::Left, Default::default());
        visual.simulate_mouse_move(end, Some(gpui_kit::MouseButton::Left), Default::default());
        draw(visual);
        let moved_parent = visual.debug_bounds("activity-card-overview-task").unwrap();
        assert!(moved_parent.left() > parent.left(), "drag actually moves the parent");
        for (selector, before) in child_selectors.into_iter().zip(children) {
            let after = visual.debug_bounds(selector).unwrap();
            assert!(((after.left() - before.left()) - (moved_parent.left() - parent.left())).abs() < px(1.),
                "descendants move with their parent instead of orbiting the project independently");
        }
        assert_eq!(visual.debug_bounds("activity-hub-overview-project").unwrap(), hub,
            "dragging a parent leaves the project hub fixed");
        visual.simulate_mouse_up(end, gpui_kit::MouseButton::Left, Default::default());
        visual.update(|window, _| window.remove_window());
    }
}

#[gpui_kit::test]
fn activity_overview_keeps_sidebar_toggle_and_hides_split_controls_at_supported_fonts(
    cx: &mut TestAppContext,
) {
    for (theme, tile, font) in [
        ("light", NativeTileTheme::Monitter, 14),
        ("dark", NativeTileTheme::Tern, 32),
    ] {
        let (desktop, visual) = fixture(cx, theme, tile, font);
        draw(visual);
        let toggle = visual
            .debug_bounds("activity-overview-toggle")
            .expect("icon in workspace bar");
        visual.simulate_click(toggle.center(), Default::default());
        draw(visual);
        desktop.read_with(visual, |desktop, _| {
            assert!(desktop.window.activity_overview_open)
        });
        assert!(visual.debug_bounds("activity-overview-pane").is_some());
        for width in [540., 1500.] {
            visual.simulate_resize(size(px(width), px(960.)));
            draw(visual);
            let overview = visual
                .debug_bounds("activity-overview")
                .expect("overview mounted");
            let tabs = visual
                .debug_bounds("named-workspace-tabs")
                .expect("workspace tabs retained");
            let card = visual
                .debug_bounds("activity-card-overview-task")
                .expect("real task card mounted");
            let header = visual
                .debug_bounds("activity-header")
                .expect("native toolbar");
            let footer = visual
                .debug_bounds("activity-footer")
                .expect("native legend");
            let scroll = visual
                .debug_bounds("activity-overview-scroll")
                .expect("scrollable graph");
            assert!(
                overview.top() >= tabs.bottom(),
                "overview begins below workspace bar"
            );
            assert!(
                header.left() >= overview.left() && header.right() <= overview.right(),
                "toolbar fits desktop width"
            );
            assert!(
                footer.left() >= overview.left() && footer.right() <= overview.right(),
                "legend fits desktop width"
            );
            assert!(
                scroll.top() >= header.bottom() && scroll.bottom() <= footer.top(),
                "graph scroll remains between toolbar and legend"
            );
            assert!(
                card.size.width >= px(190.) && card.size.height >= px(99.),
                "real card geometry is retained inside scrollable graph"
            );
            for selector in [
                "activity-card-title-overview-task",
                "activity-card-footer-overview-task",
            ] {
                let row = visual
                    .debug_bounds(selector)
                    .expect("compact card text row");
                assert!(
                    row.top() >= card.top() && row.bottom() <= card.bottom(),
                    "card text must remain inside compact geometry at supported fonts"
                );
                assert!(row.size.height > px(0.), "card text cannot collapse");
            }
            assert!(visual.debug_bounds("native-preferences-sidebar").is_some(), "sidebar remains mounted");
            assert!(visual.debug_bounds("cycle-main-sidebar").is_some(), "sidebar toggle remains available");
            assert!(visual.debug_bounds("split-workspace-vertical").is_none(), "vertical split is hidden in Activity");
            assert!(visual.debug_bounds("split-workspace-horizontal").is_none(), "horizontal split is hidden in Activity");
            let pane = visual
                .debug_bounds("activity-overview-pane")
                .expect("rounded activity pane");
            let sidebar_bounds = visual
                .debug_bounds("native-preferences-sidebar")
                .expect("sidebar remains mounted");
            assert!(
                pane.left() > sidebar_bounds.right() && pane.right() < px(width),
                "pane has a workspace gutter"
            );
            assert!(
                overview.left() >= pane.left() && overview.right() <= pane.right(),
                "overview fits its pane"
            );
            assert!(visual.debug_bounds("activity-project-icon").is_some(), "project icon is mounted");
            assert!(visual.debug_bounds("activity-project-spinner").is_some(), "working project has a spinner");
            assert!(visual.debug_bounds("activity-card-spinner-overview-task").is_some(), "working agent has a spinner");
        }
        let sidebar_toggle = visual.debug_bounds("cycle-main-sidebar").expect("sidebar toggle in workspace bar");
        let sidebar_hidden = desktop.read_with(visual, |desktop, _| desktop.window.sidebar_hidden);
        if !sidebar_hidden {
            visual.simulate_click(sidebar_toggle.center(), Default::default());
            draw(visual);
            desktop.read_with(visual, |desktop, _| assert!(desktop.window.sidebar_hidden));
        }
        let sidebar_toggle = visual.debug_bounds("cycle-main-sidebar").expect("toggle remains available while hidden");
        visual.simulate_click(sidebar_toggle.center(), Default::default());
        draw(visual);
        desktop.read_with(visual, |desktop, _| {
            assert!(!desktop.window.sidebar_hidden, "sidebar toggle reopens it in Activity");
            assert!(desktop.window.activity_overview_open, "sidebar toggle leaves Activity open");
        });
        visual.simulate_keystrokes("escape");
        draw(visual);
        desktop.read_with(visual, |desktop, _| {
            assert!(!desktop.window.activity_overview_open)
        });
        visual.update(|window, cx| {
            desktop.update(cx, |desktop, cx| {
                let overview = desktop
                    .window
                    .activity_overview
                    .as_ref()
                    .unwrap()
                    .entity_id();
                let dock = desktop.window.dock.entity_id();
                desktop.close_activity_overview(window, cx);
                desktop.toggle_activity_overview(window, cx);
                assert_eq!(
                    desktop
                        .window
                        .activity_overview
                        .as_ref()
                        .unwrap()
                        .entity_id(),
                    overview
                );
                assert_eq!(
                    desktop.window.dock.entity_id(),
                    dock,
                    "toggle retains workspace and pane state"
                );
            })
        });
        // Theme globals are app-scoped: retire this fixture before opening
        // the next window with a different stored appearance.
        visual.update(|window, _| window.remove_window());
    }
    design::set_tile_theme(NativeTileTheme::Monitter);
}

#[gpui_kit::test]
fn activity_overview_card_opens_live_watch_panel_without_workspace_navigation(
    cx: &mut TestAppContext,
) {
    let (desktop, visual) = fixture(cx, "light", NativeTileTheme::Monitter, 14);
    let mut retained_chat = None;
    let mut other_chat = None;
    visual.update(|window, cx| {
        desktop.update(cx, |desktop, cx| {
            let mut snapshot = (*desktop.snapshot).clone();
            snapshot["tasks"].as_array_mut().unwrap().push(json!({
                "id":"overview-task-two","title":"Review second agent",
                "agentId":"overview-agent-two","projectId":"overview-project",
                "status":"running","updatedAt":chrono::Utc::now().timestamp_millis(),
                "queue":[]
            }));
            snapshot["agents"].as_array_mut().unwrap().push(json!({
                "id":"overview-agent-two","name":"Claude","provider":"claude"
            }));
            desktop.snapshot = Rc::new(snapshot);
            let pane = cx.new(|cx| {
                chat::ChatPane::performance_fixture(
                    "overview-task".into(),
                    desktop.snapshot.clone(),
                    window,
                    cx,
                )
            });
            desktop
                .chat_panes
                .borrow_mut()
                .insert("overview-task".into(), pane.clone());
            retained_chat = Some(pane.clone());
            let second = cx.new(|cx| {
                chat::ChatPane::performance_fixture(
                    "overview-task-two".into(),
                    desktop.snapshot.clone(),
                    window,
                    cx,
                )
            });
            desktop.chat_panes.borrow_mut().insert("overview-task-two".into(), second.clone());
            other_chat = Some(second);
            desktop.window.dock.update(cx, |dock, cx| {
                dock.add(
                    docking::PaneSpec {
                        id: "chat:overview-task".into(),
                        title: "Existing chat".into(),
                        content: pane.clone().into(),
                        focus: pane.focus_handle(cx),
                        lifecycle: None,
                        closable: true,
                    },
                    gpui_kit::component::dock::DockPlacement::Center,
                    None,
                    window,
                    cx,
                )
                .unwrap();
            });
            desktop.toggle_activity_overview(window, cx);
        })
    });
    draw(visual);
    let selected = desktop.read_with(visual, |desktop, _| desktop.window.selected.clone());
    let pane = retained_chat.unwrap();
    let second = other_chat.unwrap();
    for iteration in 0..2 {
        let card = visual.debug_bounds("activity-card-overview-task").unwrap();
        visual.simulate_click(card.center(), Default::default());
        draw(visual);
        assert!(visual.debug_bounds("activity-agent-panel").is_some());
        assert!(visual.debug_bounds("chat-watcher").is_some());
        let panel = visual.debug_bounds("activity-agent-panel").unwrap();
        assert!(panel.size.width <= px(460.) && panel.size.height > px(440.), "docked panel bounds: {panel:?}");
        visual.simulate_resize(size(px(540.), px(700.)));
        draw(visual);
        let narrow_panel = visual.debug_bounds("activity-agent-panel").expect("panel remains mounted at narrow width");
        let narrow_overview = visual.debug_bounds("activity-overview").unwrap();
        assert!(narrow_panel.left() >= narrow_overview.left() && narrow_panel.right() <= narrow_overview.right(),
            "narrow panel stays inside Activity: {narrow_panel:?} / {narrow_overview:?}");
        visual.simulate_resize(size(px(1160.), px(780.)));
        draw(visual);
        assert!(visual.debug_bounds("watcher-now").unwrap().size.height <= px(78.), "panel status stays within its original height");
        assert!(visual.debug_bounds("watcher-agents").is_none(), "empty subagent section is omitted");
        if iteration == 0 {
            assert!(visual.debug_bounds("activity-watch-active-glow").is_some());
            assert!(visual.debug_bounds("activity-watch-sparkles").is_some());
        }
        desktop.read_with(visual, |desktop, cx| {
            assert!(desktop.window.activity_overview_open);
            assert_eq!(desktop.window.selected, selected);
            assert_eq!(
                desktop.chat_panes.borrow()["overview-task"].entity_id(),
                pane.entity_id()
            );
            assert!(
                !pane.read(cx).watcher_is_open(),
                "panel must preserve docked Chat mode"
            );
            assert!(pane.read(cx).user_questions_in_watch());
            assert!(
                pane.read(cx).wants_history_publication(),
                "panel keeps live history subscribed"
            );
            assert!(!pane.read(cx).can_trim_hidden_history());
        });
        // Watch now embeds the steer composer directly in the panel.
        let steer = visual.debug_bounds("watcher-interject-composer").expect("Watch steer composer");
        let panel = visual.debug_bounds("activity-agent-panel").unwrap();
        assert!(steer.left() >= panel.left() && steer.right() <= panel.right());
        assert!(steer.top() >= panel.top() && steer.bottom() <= panel.bottom());
        visual.update(|_, cx| {
            pane.update(cx, |pane, cx| {
                let mut next = (*pane.snapshot).clone();
                next["tasks"][0]["status"] = json!("completed");
                next["events"] = json!([{"taskId":"overview-task","title":"Panel live update","createdAt":chrono::Utc::now().timestamp_millis()}]);
                pane.sync(Rc::new(next), Some("panel-live-update".into()), cx);
            });
        });
        draw(visual);
        assert!(
            visual.debug_bounds("watcher-latest-update").is_some(),
            "retained Watch remains mounted after publication"
        );
        assert!(visual.debug_bounds("activity-watch-active-glow").is_none(), "completed task stops pulsing");
        assert!(visual.debug_bounds("activity-watch-sparkles").is_none(), "completed task drops its animation field");
        // The embedded composer leaves the panel dismissible by keyboard or pointer.
        if iteration == 0 {
            visual.simulate_keystrokes("escape");
        } else {
            let close = visual.debug_bounds("activity-agent-panel-close").unwrap();
            visual.simulate_click(close.center(), Default::default());
        }
        draw(visual);
        assert!(visual.debug_bounds("activity-agent-panel").is_none());
        assert!(visual.debug_bounds("activity-card-overview-task").is_some());
        desktop.read_with(visual, |desktop, cx| {
            assert!(desktop.window.activity_overview_open);
            assert_eq!(desktop.window.selected, selected);
            assert!(
                !pane.read(cx).user_questions_in_watch(),
                "close cleans up panel mode"
            );
        });
    }
    let first = visual.debug_bounds("activity-card-overview-task").unwrap();
    visual.simulate_click(first.center(), Default::default());
    draw(visual);
    assert!(pane.read_with(visual, |pane, _| pane.user_questions_in_watch()));
    let next = visual.debug_bounds("activity-card-overview-task-two").unwrap();
    let panel = visual.debug_bounds("activity-agent-panel").unwrap();
    assert!(next.center().x < panel.left(), "second card stays accessible beside panel: {next:?} / {panel:?}");
    visual.simulate_click(next.center(), Default::default());
    draw(visual);
    assert!(visual.debug_bounds("activity-agent-panel").is_some());
    assert!(second.read_with(visual, |pane, _| pane.user_questions_in_watch()));
    assert!(!pane.read_with(visual, |pane, _| pane.user_questions_in_watch()),
        "switching cards releases the previous Watch view");
    desktop.read_with(visual, |desktop, _| assert_eq!(desktop.window.selected, selected));
    visual.update(|window, cx| {
        desktop.update(cx, |desktop, cx| {
            desktop.open_activity_overview_task("overview-task".into(), window, cx);
        });
    });
    draw(visual);
    visual.update(|window, cx| {
        desktop.update(cx, |desktop, cx| desktop.close_activity_overview(window, cx));
    });
    draw(visual);
    pane.read_with(visual, |pane, _| {
        assert!(
            !pane.user_questions_in_watch(),
            "programmatic dismissal must release Watch polling and modal state"
        )
    });
    second.read_with(visual, |pane, _| {
        assert!(!pane.user_questions_in_watch(), "switch target also releases on overview close")
    });
}

#[gpui_kit::test]
fn activity_hub_native_drag_moves_hub_and_settles_connected_card(cx: &mut TestAppContext) {
    let (desktop, visual) = fixture(cx, "light", NativeTileTheme::Monitter, 14);
    visual.update(|window, cx| {
        desktop.update(cx, |desktop, cx| {
            desktop.toggle_activity_overview(window, cx)
        })
    });
    draw(visual);
    let hub = visual
        .debug_bounds("activity-hub-overview-project")
        .unwrap();
    let card = visual.debug_bounds("activity-card-overview-task").unwrap();
    let start = hub.center();
    let end = gpui_kit::point(start.x + px(70.), start.y + px(50.));
    visual.simulate_mouse_down(start, gpui_kit::MouseButton::Left, Default::default());
    visual.simulate_mouse_move(end, Some(gpui_kit::MouseButton::Left), Default::default());
    visual.simulate_mouse_up(end, gpui_kit::MouseButton::Left, Default::default());
    draw(visual);
    let moved = visual
        .debug_bounds("activity-hub-overview-project")
        .unwrap();
    assert!(
        (f32::from(moved.left() - hub.left()) - f32::from(end.x - start.x)).abs() < 1.,
        "native hub drag: before={hub:?}, after={moved:?}, requested={:?}",
        end - start
    );
    for _ in 0..120 {
        visual
            .executor()
            .advance_clock(std::time::Duration::from_millis(16));
        draw(visual);
    }
    let followed = visual.debug_bounds("activity-card-overview-task").unwrap();
    let settled_hub = visual.debug_bounds("activity-hub-overview-project").unwrap();
    assert!(settled_hub.left() > moved.left() + px(10.), "released project carries momentum");
    assert!(settled_hub.left() < moved.left() + px(150.), "glide stays bounded");
    assert!((f32::from(followed.left() - card.left()) - f32::from(settled_hub.left() - hub.left())).abs() < 1.);
    assert!((f32::from(followed.top() - card.top()) - f32::from(settled_hub.top() - hub.top())).abs() < 1.);
}

#[gpui_kit::test]
fn activity_overview_retains_unseen_messages_before_first_open(cx: &mut TestAppContext) {
    let (desktop, visual) = fixture(cx, "dark", NativeTileTheme::Tern, 14);
    draw(visual);
    let retained = desktop.read_with(visual, |desktop, _| {
        assert!(!desktop.window.activity_overview_open);
        desktop.window.activity_overview.clone().expect("observe before first opening")
    });
    desktop.update(visual, |desktop, cx| {
        let snapshot = Rc::make_mut(&mut desktop.snapshot);
        snapshot["collaborations"] = json!([{
            "id":"received-while-hidden","kind":"message","status":"completed",
            "fromTaskId":"overview-task","toTaskId":"recipient",
            "createdAt":chrono::Utc::now().timestamp_millis()-600_000
        }]);
        cx.notify();
    });
    draw(visual);
    retained.read_with(visual, |overview, _| {
        assert_eq!(overview.communication_viewed_time("overview-task","recipient"),
            Some(std::time::Duration::ZERO), "unseen time must not expire before first opening");
    });
    desktop.update(visual, |desktop, cx| {
        assert_eq!(desktop.window.activity_overview.as_ref(), Some(&retained));
        cx.notify();
    });
    let toggle = visual.debug_bounds("activity-overview-toggle").unwrap();
    visual.simulate_click(toggle.center(), Default::default());
    draw(visual);
    desktop.read_with(visual, |desktop, _| {
        assert!(desktop.window.activity_overview_open);
        assert_eq!(desktop.window.activity_overview.as_ref(), Some(&retained));
    });
}

#[gpui_kit::test]
fn activity_grid_mounts_live_watch_panes_and_restores_workspace(cx: &mut TestAppContext) {
    let (desktop, visual) = fixture(cx, "dark", NativeTileTheme::Monitter, 14);
    visual.update(|window, cx| {
        cx.set_reduce_motion(true);
        desktop.update(cx, |desktop, cx| {
            let mut snapshot = (*desktop.snapshot).clone();
            for id in ["second", "third", "fourth"] {
                snapshot["tasks"].as_array_mut().unwrap().push(json!({
                    "id":id, "title":id, "agentId":"overview-agent", "queue":[],
                    "status":if id == "second" { "running" } else { "idle" }
                }));
            }
            desktop.snapshot = Rc::new(snapshot);
            for id in ["overview-task", "second", "third", "fourth"] {
                let pane = cx.new(|cx| chat::ChatPane::performance_fixture(
                    id.into(), desktop.snapshot.clone(), window, cx,
                ));
                pane.update(cx, |pane, cx| pane.set_dock_visible(false, cx));
                desktop.chat_panes.borrow_mut().insert(id.into(), pane);
            }
        });
    });
    let dock = desktop.read_with(visual, |desktop, _| desktop.window.dock.entity_id());
    visual.simulate_resize(size(px(1500.), px(960.)));
    draw(visual);
    let tab = visual.debug_bounds("workspace-activity").expect("Activity tab");
    let divider = visual.debug_bounds("activity-grid-divider").unwrap();
    let tabs = visual.debug_bounds("named-workspace-tabs").unwrap();
    assert!(tab.right() < divider.left() && divider.right() < tabs.left());
    visual.simulate_click(tab.center(), Default::default());
    draw(visual);
    draw(visual);
    let first = visual.debug_bounds("activity-tile-overview-task").unwrap();
    let second = visual.debug_bounds("activity-tile-second").unwrap();
    assert!(first.right() < second.left() && first.top() == second.top(), "{first:?} {second:?}");
    assert!(visual.debug_bounds("activity-tile-third").is_none());
    assert!(visual.debug_bounds("chat-watcher").is_some());
    assert!(visual.debug_bounds("chat-mode-chat").is_none());
    // A dock-hidden pane still receives every publication while its Watch tile is mounted.
    let live = desktop.read_with(visual, |desktop, _| desktop.chat_panes.borrow()["second"].clone());
    for sequence in 1..=2 {
        live.update(visual, |pane, cx| {
            let history = vec![json!({
                "id":"live", "taskId":"second", "role":"assistant", "status":"streaming",
                "text":format!("Update {sequence}"), "createdAt":1
            })];
            pane.publish_prepared(pane.snapshot.clone(), Some(sequence.to_string()),
                Default::default(), Default::default(), false, Some(history), false, None, cx);
            assert_eq!(pane.transcripts["second"].messages[0]["text"], format!("Update {sequence}"));
        });
    }
    desktop.read_with(visual, |desktop, cx| {
        for id in ["overview-task", "second"] {
            let panes = desktop.chat_panes.borrow();
            let pane = panes[id].read(cx);
            assert!(pane.user_questions_in_watch() && pane.wants_history_publication());
            assert!(!pane.persisted_watch_mode());
        }
    });
    let update = |visual: &mut VisualTestContext, running: &[&str]| {
        visual.update(|_, cx| desktop.update(cx, |desktop, cx| {
            let mut snapshot = (*desktop.snapshot).clone();
            let tasks = snapshot["tasks"].as_array_mut().unwrap();
            tasks.reverse();
            for task in tasks {
                task["status"] = if running.contains(&task["id"].as_str().unwrap()) {
                    json!("running")
                } else { json!("completed") };
            }
            desktop.snapshot = Rc::new(snapshot);
            for pane in desktop.chat_panes.borrow().values() {
                pane.update(cx, |pane, cx| pane.publish_prepared(
                    desktop.snapshot.clone(), None, Default::default(), Default::default(),
                    false, None, false, None, cx,
                ));
            }
            cx.notify();
        }));
        draw(visual);
        draw(visual);
    };
    update(visual, &["overview-task", "second", "third", "fourth"]);
    let first = visual.debug_bounds("activity-tile-overview-task").unwrap();
    let fourth = visual.debug_bounds("activity-tile-fourth").unwrap();
    assert!(first.bottom() < fourth.top(), "{first:?} {fourth:?}");
    assert!(fourth.bottom() <= visual.debug_bounds("activity-grid").unwrap().bottom() + px(1.));
    visual.simulate_resize(size(px(680.), px(820.)));
    draw(visual);
    draw(visual);
    let first = visual.debug_bounds("activity-tile-overview-task").unwrap();
    let second = visual.debug_bounds("activity-tile-second").unwrap();
    assert!(first.bottom() < second.top() && first.left() == second.left(), "{first:?} {second:?}");
    assert!(first.size.height >= px(349.));
    let compact_tab = visual.debug_bounds("workspace-activity").unwrap();
    let controls = visual.debug_bounds("workspace-bar-right-controls").unwrap();
    let metrics = visual.debug_bounds("workspace-resource-graph").unwrap();
    let inline = metrics.right() <= compact_tab.left() && compact_tab.right() <= controls.left();
    let stacked = compact_tab.top() >= controls.bottom().max(metrics.bottom());
    assert!(inline || stacked, "Activity tab must not overlap the toolbar controls");
    assert!(compact_tab.bottom() <= first.top());

    let scroll = desktop.read_with(visual, |desktop, _| {
        desktop.window.activity_grid.as_ref().unwrap().scroll.clone()
    });
    assert!(scroll.max_offset().y > px(0.), "overflowing rows must be reachable");
    scroll.scroll_to_bottom();
    visual.update(|window, _| window.refresh());
    draw(visual);
    let last = visual.debug_bounds("activity-tile-third").unwrap();
    let bounds = visual.debug_bounds("activity-grid").unwrap();
    assert!(last.bottom() <= bounds.bottom() + px(1.) && last.top() >= bounds.top(),
        "final tile fits after scrolling: {last:?}, {bounds:?}");
    update(visual, &[]);
    assert!(visual.debug_bounds("activity-grid-empty").is_some());
    assert!(visual.debug_bounds("chat-watcher").is_none());
    update(visual, &["second"]);
    assert!(visual.debug_bounds("activity-tile-second").is_some());
    visual.simulate_keystrokes("escape");
    draw(visual);
    desktop.read_with(visual, |desktop, cx| {
        assert!(!desktop.activity_visible());
        assert_eq!(desktop.window.dock.entity_id(), dock);
        for pane in desktop.chat_panes.borrow().values() {
            assert!(!pane.read(cx).user_questions_in_watch());
            assert!(!pane.read(cx).persisted_watch_mode());
        }
    });
}

#[gpui_kit::test]
fn network_diagram_and_activity_dashboard_have_separate_routes(cx: &mut TestAppContext) {
    let (desktop, visual) = fixture(cx, "light", NativeTileTheme::Monitter, 14);
    visual.simulate_resize(size(px(1680.), px(900.)));
    visual.update(|_, cx| {
        cx.set_reduce_motion(true);
        // A missing service skips dashboard creation and would mask a routing regression.
        desktop.update(cx, |desktop, _| {
            desktop.service = Some(DesktopService::pending());
        });
    });
    draw(visual);
    let click = |visual: &mut VisualTestContext, selector: &'static str| {
        let control = visual.debug_bounds(selector).unwrap_or_else(|| panic!("missing {selector}"));
        visual.simulate_click(control.center(), Default::default());
        draw(visual);
    };
    let assert_screen = |visual: &mut VisualTestContext, diagram: bool| {
        assert_eq!(visual.debug_bounds("activity-overview-pane").is_some(), diagram);
        assert_eq!(visual.debug_bounds("activity-hub-overview-project").is_some(), diagram);
        assert_eq!(visual.debug_bounds("activity-dashboard").is_some(), !diagram);
        assert!(visual.debug_bounds("activity-grid").is_none());
        desktop.read_with(visual, |desktop, _| {
            assert_eq!(desktop.window.activity_overview_open, diagram);
            assert_eq!(desktop.window.activity_grid.is_some(), !diagram);
            assert_eq!(desktop.window.dashboard.is_some(), !diagram);
        });
    };
    click(visual, "workspace-activity");
    assert_screen(visual, false);
    click(visual, "activity-overview-toggle");
    assert_screen(visual, true);
    click(visual, "workspace-activity");
    assert_screen(visual, false);
    for (id, diagram) in [("toolbar:activity-overview", true), ("toolbar:activity-dashboard", false)] {
        visual.update(|window, cx| {
            desktop.update(cx, |desktop, cx| {
                let entry = desktop.toolbar_palette_entries(cx).into_iter().find(|e| e.id == id).unwrap();
                assert_eq!(entry.checked, Some(false));
                desktop.execute_palette(&entry, window, cx);
            });
        });
        draw(visual);
        assert_screen(visual, diagram);
    }
    visual.update(|window, _| window.remove_window());
}

#[gpui_kit::test]
fn activity_grid_exits_to_map_named_workspace_and_selected_chat(cx: &mut TestAppContext) {
    let (desktop, visual) = fixture(cx, "light", NativeTileTheme::Tern, 14);
    visual.update(|window, cx| {
        cx.set_reduce_motion(true);
        desktop.update(cx, |desktop, cx| {
            let mut set = crate::workspace_tabs::loaded_workspaces(&desktop.preferences.as_ref().unwrap().data);
            set.items[0].id = "original".into();
            set.active_id = "original".into();
            desktop.workspace_window_assignments =
                crate::workspace_window_state::WorkspaceWindowState::new(&[set.active_id.clone()]).unwrap();
            desktop.window.active_workspace_id = Some(set.active_id.clone());
            desktop.named_workspaces = Some(set);
            let pane = cx.new(|cx| chat::ChatPane::performance_fixture(
                "overview-task".into(), desktop.snapshot.clone(), window, cx,
            ));
            desktop.chat_panes.borrow_mut().insert("overview-task".into(), pane);
        });
    });
    let active = desktop.read_with(visual, |desktop, _| desktop.window.active_workspace_id.clone().unwrap());
    visual.simulate_resize(size(px(1680.), px(900.)));
    draw(visual);
    let click = |visual: &mut VisualTestContext, selector: &'static str| {
        let control = visual.debug_bounds(selector).unwrap_or_else(|| panic!("missing {selector}"));
        visual.simulate_click(control.center(), Default::default());
        draw(visual);
        draw(visual);
    };
    click(visual, "workspace-activity");
    assert!(visual.debug_bounds("activity-grid").is_some());
    click(visual, "activity-overview-toggle");
    assert!(visual.debug_bounds("activity-overview").is_some());
    assert!(visual.debug_bounds("activity-grid").is_none());
    click(visual, "workspace-activity");
    assert!(visual.debug_bounds("activity-overview").is_none());
    assert!(visual.debug_bounds("activity-grid").is_some());
    click(visual, "workspace-tab-original");
    desktop.read_with(visual, |desktop, _| {
        assert!(!desktop.activity_visible());
        assert_eq!(desktop.window.active_workspace_id.as_ref(), Some(&active));
    });
    click(visual, "workspace-activity");
    click(visual, "activity-grid-open-overview-task");
    desktop.read_with(visual, |desktop, _| {
        assert!(!desktop.activity_visible());
        assert_eq!(desktop.window.selected.as_deref(), Some("overview-task"));
    });
    visual.update(|window, _| window.remove_window());
    design::set_tile_theme(NativeTileTheme::Monitter);
}

#[gpui_kit::test]
fn sidebar_toggle_stays_fixed_while_toolbar_icons_follow_the_sidebar(cx: &mut TestAppContext) {
    for font in [14, 32] {
        let (desktop, visual) = fixture(cx, "dark", NativeTileTheme::Tern, font);
        visual.simulate_resize(size(px(1800.), px(960.)));
        visual.update(|_, cx| {
            desktop.update(cx, |view, cx| {
                view.window.sidebar_hidden = false;
                view.window.sidebar_collapsed = false;
                cx.notify();
            });
        });
        draw(visual);
        let toggle = visual.debug_bounds("cycle-main-sidebar").unwrap();
        let activity = visual.debug_bounds("activity-overview-toggle").unwrap();
        let inset = visual.update(|window, _| {
            if cfg!(target_os = "macos") && !window.is_fullscreen() { gpui_kit::px(72.) } else { px(0.) }
        });
        assert_eq!(toggle.left(), px(10.) + inset);
        assert!(toggle.top() >= px(0.) && toggle.top() <= px(10.));
        for hidden in [true, false] {
            visual.simulate_click(toggle.center(), Default::default());
            draw(visual);
            desktop.read_with(visual, |view, _| assert_eq!(view.window.sidebar_hidden, hidden));
            assert_eq!(visual.debug_bounds("cycle-main-sidebar").unwrap(), toggle);
            // Sidebar motion uses wall time, independent of the test executor's clock.
            visual.update(|window, cx| desktop.update(cx, |view, cx| {
                view.finish_sidebar_motion(window, cx);
                cx.notify();
            }));
            draw(visual);
            assert_eq!(visual.debug_bounds("cycle-main-sidebar").unwrap(), toggle);
            let current = visual.debug_bounds("activity-overview-toggle").unwrap();
            assert!(current.left() >= toggle.right(), "{current:?} overlaps {toggle:?}");
            if hidden {
                assert!(current.left() < activity.left(), "icons should move left when hidden: {activity:?} -> {current:?}");
                assert!((current.left() - toggle.right() - px(5.)).abs() <= px(1.), "{current:?} beside {toggle:?}");
            } else {
                assert_eq!(current.left(), activity.left());
            }
        }
        visual.update(|window, _| window.remove_window());
    }
    design::set_tile_theme(NativeTileTheme::Monitter);
}
