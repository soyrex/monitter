//! Persistent native companion rail for the existing SubagentPane entity.
//!
//! The owner retains the pane and owns visibility/resizing. This renderer only
//! supplies the rail frame and forwards close to the owner.
use crate::{
    collaboration::SubagentPane,
    design::{self, Palette},
};
use gpui_kit::{
    assets::__private as icon_assets,
    component::{ActiveTheme, Icon, Sizable, button::*, tooltip::{ManagedTooltipExt as _, Tooltip}},
    prelude::*,
    *,
};
use serde_json::Value;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetailTab {
    Details,
    Timeline,
    Events,
    Approvals,
    Subagents,
}

impl DetailTab {
    pub(crate) fn index(self) -> usize {
        match self {
            Self::Details => 0,
            Self::Timeline => 1,
            Self::Events => 2,
            Self::Approvals => 3,
            Self::Subagents => 4,
        }
    }

    fn icon(self) -> &'static [u8] {
        match self {
            Self::Details => icon_assets::FileText.1,
            Self::Timeline => icon_assets::Activity.1,
            Self::Events => icon_assets::List.1,
            Self::Approvals => icon_assets::Shield.1,
            Self::Subagents => icon_assets::Bot.1,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Details => "Details",
            Self::Timeline => "Timeline",
            Self::Events => "Events",
            Self::Approvals => "Approvals",
            Self::Subagents => "Subagents",
        }
    }
}

/// Frame a task-owned detail pane. The owner supplies real content and counts;
/// this renderer neither reads the backend nor owns visibility/task selection.
pub fn render_detail_frame<F>(
    pane_id: &str,
    active: DetailTab,
    subagent_count: Option<usize>,
    body: AnyElement,
    palette: Palette,
    overlay: bool,
    focus_handles: &[FocusHandle; 5],
    motion: Rc<std::cell::RefCell<crate::sidebar_tabs_motion::SidebarTabsMotion>>,
    window: &mut Window,
    cx: &mut App,
    on_select: F,
) -> AnyElement
where
    F: Fn(DetailTab, &mut Window, &mut App) + 'static,
{
    let tab_scroll = window.use_keyed_state(format!("{pane_id}-detail-tab-overflow"), cx,
        |_, _| ScrollHandle::new()).read(cx).clone();
    // Selection reveal waits until the strip has measured its scroll bounds.
    // Keep the last selection/width so ordinary pointer scrolling stays free.
    let revealed = window.use_keyed_state(format!("{pane_id}-detail-tab-selection"), cx,
        |_, _| Rc::new(std::cell::Cell::new(None::<(DetailTab, Pixels)>)))
        .read(cx).clone();
    let body_scroll = window.use_keyed_state(format!("{pane_id}-detail-body-overflow"), cx,
        |_, _| ScrollHandle::new()).read(cx).clone();
    let px = design::ui_scaled_px;
    let metrics = design::workspace_tab_metrics(cx.theme().font_size);
    let on_select = Rc::new(on_select);
    motion.borrow_mut().observe(active.index());
    let body = motion.borrow().body(pane_id, body, cx.reduce_motion(), active == DetailTab::Events);
    let wheel_select = on_select.clone();
    let reveal_scroll = tab_scroll.clone();
    let mut tabs = div()
        .on_children_prepainted(move |_, window, _| {
            let selection = (active, reveal_scroll.bounds().size.width);
            if revealed.get() == Some(selection) { return; }
            revealed.set(Some(selection));
            let scroll = reveal_scroll.clone();
            let revealed = revealed.clone();
            let owner = window.current_view();
            window.on_next_frame(move |_, cx| {
                // A newer selection/resize supersedes this pending reveal.
                if revealed.get() != Some(selection) { return; }
                scroll.scroll_to_item(active.index() + 1);
                cx.notify(owner);
            });
        })
        .id(SharedString::from(format!("{pane_id}-detail-tabs")))
        .role(Role::TabList)
        .tab_group()
        .aria_label("Task detail views")
        .flex_none()
        .flex()
        .items_center()
        .gap_0()
        .h(metrics.height + px(12.))
        .w_full()
        .min_w_0()
        .overflow_x_scroll()
        .track_scroll(&tab_scroll)
        .p(px(6.))
        .child(div().flex_1().min_w_0());
    let tab_order = [
        DetailTab::Details,
        DetailTab::Timeline,
        DetailTab::Events,
        DetailTab::Approvals,
        DetailTab::Subagents,
    ];
    for (index, tab) in tab_order.into_iter().enumerate() {
        let selected = active == tab;
        let select = on_select.clone();
        let key_select = on_select.clone();
        let click_focus = focus_handles[index].clone();
        let key_focus = (*focus_handles).clone();
        let tooltip = if tab == DetailTab::Subagents {
            subagent_count.map(|count| format!("{} · {count}", tab.label()))
                .unwrap_or_else(|| tab.label().to_owned())
        } else { tab.label().to_owned() };
        let entry = div()
            .id(SharedString::from(format!(
                "{pane_id}-detail-{}",
                tab.label()
            )))
            .role(Role::Tab)
            .aria_label(tab.label())
            .aria_selected(selected)
            .track_focus(&focus_handles[index])
            .tab_index(index as isize)
            .tab_stop(selected)
            // Use the main sidebar selector metrics so both glyphs and hit
            // targets follow the configured interface font and UI scale.
            .flex_none()
            .when(index > 0, |entry| entry.ml(px(4.)))
            .flex()
            .items_center()
            .justify_center()
            .w(metrics.height)
            .h(metrics.height)
            .text_size(cx.theme().font_size)
            .font_family(cx.theme().font_family.clone())
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(palette.accent).opacity(if selected { 0.65 } else { 0. }))
            .bg(rgb(palette.accent).opacity(if selected { 0.14 } else { 0. }))
            .text_color(rgb(if selected { palette.accent } else { palette.ink }))
            .cursor_pointer()
            .hover(move |style| style.bg(design::surface_color(palette.soft)))
            .focus_visible(move |style| style.border_color(rgb(palette.accent)))
            .managed_tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .child(
                Icon::default()
                    .data(tab.icon())
                    .with_size(metrics.icon_size),
            )
            .on_click(move |_, window, cx| {
                click_focus.focus(window, cx);
                select(tab, window, cx);
            })
            .on_key_down(move |event, window, cx| {
                let modifiers = &event.keystroke.modifiers;
                if modifiers.control || modifiers.platform || modifiers.alt || modifiers.shift {
                    return;
                }
                let next = match event.keystroke.key.as_str() {
                    "left" => (index + tab_order.len() - 1) % tab_order.len(),
                    "right" => (index + 1) % tab_order.len(),
                    "home" => 0,
                    "end" => tab_order.len() - 1,
                    _ => return,
                };
                key_focus[next].focus(window, cx);
                key_select(tab_order[next], window, cx);
                cx.stop_propagation();
            });
        #[cfg(any(test, feature = "visual-export"))]
        let entry = entry.debug_selector(move || format!("detail-tab-{}", tab.label()));
        tabs = tabs.child(entry);
    }
    // Flexible gutters center the group without making overflowing tabs
    // unreachable at larger interface font sizes.
    let tabs = tabs.child(div().flex_1().min_w_0());
    #[cfg(any(test, feature = "visual-export"))]
    let tabs = tabs.debug_selector(|| "detail-tab-strip".into());
    let panel = div()
        .id(SharedString::from(format!("{pane_id}-detail-frame")))
        .on_scroll_wheel(move |event: &ScrollWheelEvent, window, cx| {
            let delta = event.delta.pixel_delta(gpui_kit::px(20.));
            let next = motion.borrow_mut().wheel(delta.x.into(), delta.y.into(), tab_order.len(), std::time::Instant::now());
            if let Some(index) = next {
                cx.stop_propagation();
                wheel_select(tab_order[index], window, cx);
            }
        })
        .size_full()
        .min_w_0()
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(px(8.))
        .border_1()
        .border_color(rgb(palette.line).opacity(0.35))
        .border_blend_mode(0)
        .bg(Background::from(rgb(palette.panel).opacity(if overlay { 0.8 } else { 0.75 }))
            .backdrop_blur(20.))
        .text_color(rgb(palette.ink))
        .child(ScrollEdgeFade::new(tabs, tab_scroll, Axis::Horizontal, gpui_kit::px(20.)))
        .child(if active == DetailTab::Events {
            // The virtualized event list owns its scroll viewport.
            div().flex_1().min_h_0().min_w_0().flex().flex_col().overflow_hidden().child(body).into_any_element()
        } else { ScrollEdgeFade::new(
            div()
                .id(SharedString::from(format!("{pane_id}-detail-scroll")))
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_y_scroll()
                .track_scroll(&body_scroll)
                .py(px(crate::design::space::GROUP))
                .px(px(crate::design::space::GROUP))
                .child(body),
            body_scroll, Axis::Vertical, gpui_kit::px(20.),
        ).into_any_element() })
        .into_any_element();
    // Keep the rail inside its existing resizable slot, with an inset on every
    // edge. The rounded panel clips its fixed tabs and scrolling body together.
    div()
        .size_full()
        .min_w_0()
        .min_h_0()
        .p(px(12.))
        .child(panel)
        .into_any_element()
}

/// Render the Subagents companion rail around an already-retained pane.
///
/// The parent remains responsible for choosing the design-token width,
/// placing this in its resizable layout, retaining the entity, and deciding
/// what close means.
pub fn render_companion<F>(pane: Entity<SubagentPane>, palette: Palette, on_close: F) -> AnyElement
where
    F: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
{
    let px = design::ui_scaled_px;
    div()
        .id("native-companion-sidebar")
        .w_full()
        .h_full()
        .min_w_0()
        .flex_none()
        .flex()
        .flex_col()
        .overflow_hidden()
        .border_l_1()
        .border_color(if design::tile_theme() == monitter_lib::experimental_desktop::NativeTileTheme::Tern {
            design::tile_border_color(palette)
        } else { rgb(palette.line) })
        .border_blend_mode(if design::tile_theme() == monitter_lib::experimental_desktop::NativeTileTheme::Tern {
            0
        } else { crate::surface_blend::separator_mode() })
        .bg(crate::surface_blend::secondary_sidebar_background(palette.dark))
        .text_color(rgb(palette.ink))
        .child(
            div()
                .id("native-companion-header")
                .h(px(44.))
                .px(px(12.))
                .flex_none()
                .flex()
                .items_center()
                .justify_between()
                .border_b_1()
                .border_color(rgb(palette.line))
            .border_blend_mode(crate::surface_blend::separator_mode())
                .child(div().font_weight(FontWeight::MEDIUM).child("Subagents"))
                .child(
                    Button::new("native-companion-close")
                        .compact()
                        .text()
                        .accessibility_label("Close Subagents sidebar")
                        .icon(Icon::default().data(icon_assets::X.1).with_size(px(14.)))
                        .on_click(on_close),
                ),
        )
        .child(
            div()
                .id("native-companion-content")
                .flex_1()
                .min_h_0()
                .child(pane),
        )
        .into_any_element()
}

/// Entity-owned rail clock: unlike keyed element state, it survives cached
/// parent replay and interrupted open/close transitions.
pub(crate) struct RailMotion {
    from: f32,
    target: f32,
    started: std::time::Instant,
    duration: std::time::Duration,
}
impl Default for RailMotion {
    fn default() -> Self {
        Self { from: 0., target: 0., started: std::time::Instant::now(), duration: std::time::Duration::ZERO }
    }
}
impl RailMotion {
    /// Restoring layout or revealing a retained pane installs its final state.
    /// Keep subsequent explicit open/close changes eligible for interpolation.
    pub fn settle(&mut self, present: bool) {
        let target = if present { 1. } else { 0. };
        self.from = target;
        self.target = target;
        self.duration = std::time::Duration::ZERO;
    }

    pub fn running(&self) -> bool {
        !self.duration.is_zero() && self.started.elapsed() < self.duration
    }
    pub fn sample(&mut self, present: bool, reduced: bool) -> (f32, bool) {
        let now = std::time::Instant::now();
        let elapsed = now.saturating_duration_since(self.started);
        let t = if self.duration.is_zero() { 1. } else { (elapsed.as_secs_f32() / self.duration.as_secs_f32()).min(1.) };
        let mut progress = self.from + (self.target - self.from) * (1. - (1. - t).powi(3));
        let target = if present { 1. } else { 0. };
        if reduced {
            self.settle(present);
            return (target, false);
        }
        if self.target != target {
            self.from = progress; self.target = target; self.started = now;
            self.duration = std::time::Duration::from_millis(240).mul_f32((target - progress).abs());
        }
        let running = self.duration > std::time::Duration::ZERO && now.saturating_duration_since(self.started) < self.duration;
        if !running { progress = target; }
        (progress, running)
    }
}

#[cfg(test)]
mod motion_tests {
    use super::RailMotion;

    #[::core::prelude::v1::test]
    fn restored_rail_is_final_immediately_and_manual_toggle_still_animates() {
        let mut motion = RailMotion::default();
        motion.settle(true);
        assert_eq!(motion.sample(true, false), (1., false));
        assert!(!motion.running());
        assert_eq!(motion.sample(false, false), (1., true));
        motion.settle(false);
        assert_eq!(motion.sample(false, false), (0., false));
        assert!(!motion.running());
        assert_eq!(motion.sample(true, false), (0., true));
    }

    #[::core::prelude::v1::test]
    fn restore_cancels_an_in_flight_transition_in_both_directions() {
        let mut motion = RailMotion::default();
        assert!(motion.sample(true, false).1);
        motion.settle(true);
        assert_eq!(motion.sample(true, false), (1., false));
        assert!(motion.sample(false, false).1);
        motion.settle(false);
        assert_eq!(motion.sample(false, false), (0., false));
    }
}

#[cfg(test)]
mod ux_sweep_tests {
    use ::core::prelude::v1::test;
    use super::*;
    use gpui_kit::component::Root;

    fn draw_revealed(visual: &mut VisualTestContext) {
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
        // A test window has no platform frame loop. Deliver the measured
        // strip's one-frame reveal exactly as the native frame callback does.
        visual.update(|window, cx| { window.simulate_next_frame(cx); });
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
    }

    struct TabsFixture {
        width: f32,
        active: DetailTab,
        focus: [FocusHandle; 5],
        motion: Rc<std::cell::RefCell<crate::sidebar_tabs_motion::SidebarTabsMotion>>,
    }
    impl Render for TabsFixture {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let palette = design::palette(&Value::Null, window.appearance());
            let owner = cx.entity().downgrade();
            let frame = render_detail_frame(
                "ux-sweep", self.active, Some(12),
                div().child("Bounded detail body").into_any_element(), palette,
                false, &self.focus, self.motion.clone(), window, cx,
                move |tab, _, cx| {
                    let _ = owner.update(cx, |view, cx| { view.active = tab; cx.notify(); });
                },
            );
            div().w(px(self.width)).h(px(300.)).child(frame)
        }
    }

    #[gpui_kit::test]
    fn ux_sweep_detail_icon_tabs_reveal_keyboard_selection(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let mut retained = None;
        let (_, visual) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| TabsFixture {
                width: 260., active: DetailTab::Subagents,
                focus: std::array::from_fn(|_| cx.focus_handle()),
                motion: Default::default(),
            });
            retained = Some(view.clone());
            Root::new(view, window, cx)
        });
        let view = retained.unwrap();
        for width in [260., 300., 420., 260.] {
            view.update(visual, |view, cx| { view.width = width; cx.notify(); });
            draw_revealed(visual);
            // A restored last tab must be visible before any input.
            let strip = visual.debug_bounds("detail-tab-strip").unwrap();
            let selected = visual.debug_bounds("detail-tab-Subagents").unwrap();
            assert!(selected.left() >= strip.left() && selected.right() <= strip.right(),
                "restored selection outside {width}px strip: {selected:?}, {strip:?}");
            let first = visual.debug_bounds("detail-tab-Details").unwrap();
            assert!(((first.left() + selected.right()) / 2. - strip.center().x).abs() < px(1.),
                "icon selectors should be centered at {width}px: first={first:?}, last={selected:?}, strip={strip:?}");
            for tab in [DetailTab::Details, DetailTab::Timeline, DetailTab::Events,
                DetailTab::Approvals, DetailTab::Subagents] {
                let selector = match tab {
                    DetailTab::Details => "detail-tab-Details",
                    DetailTab::Timeline => "detail-tab-Timeline",
                    DetailTab::Events => "detail-tab-Events",
                    DetailTab::Approvals => "detail-tab-Approvals",
                    DetailTab::Subagents => "detail-tab-Subagents",
                };
                let button = visual.debug_bounds(selector).unwrap();
                assert!(button.size.width > px(0.) && button.size.height > px(0.));
                assert!(button.left() >= strip.left() && button.right() <= strip.right(),
                    "{} selector outside {width}px strip", tab.label());
            }
            visual.update(|window, cx| {
                let focus = view.read(cx).focus[4].clone();
                focus.focus(window, cx);
            });
            visual.simulate_keystrokes("home");
            draw_revealed(visual);
            assert_eq!(view.read_with(visual, |view, _| view.active), DetailTab::Details);
            let first = visual.debug_bounds("detail-tab-Details").unwrap();
            assert!(first.left() >= strip.left() && first.right() <= strip.right());
            let timeline = visual.debug_bounds("detail-tab-Timeline").unwrap();
            visual.simulate_click(timeline.center(), Default::default());
            visual.run_until_parked();
            assert_eq!(view.read_with(visual, |view, _| view.active), DetailTab::Timeline);
            visual.simulate_keystrokes("right");
            visual.run_until_parked();
            assert_eq!(view.read_with(visual, |view, _| view.active), DetailTab::Events);
            visual.simulate_keystrokes("end");
            draw_revealed(visual);
            assert_eq!(view.read_with(visual, |view, _| view.active), DetailTab::Subagents);
            let last = visual.debug_bounds("detail-tab-Subagents").unwrap();
            assert!(last.left() >= strip.left() && last.right() <= strip.right());
        }
    }
}
