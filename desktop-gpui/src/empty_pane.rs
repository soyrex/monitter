//! Native landing actions for a new workspace pane.
//!
//! This view emits intent only. The workspace owner decides whether a chat,
//! terminal, or browser can be opened and replaces the empty pane when that
//! operation succeeds.

use crate::{design, design::ui_scaled_px as px};
use gpui_kit::{
    assets::IconName,
    component::{
        Disableable, Icon, Sizable as _,
        button::*,
        input::{Input, InputEvent, InputState},
    },
    prelude::*,
    *,
};
use monitter_gpui_desktop::session_picker::{PickerGroups, SessionEntry};
use serde_json::Value;

const DEFAULT_FONT_RATIO: f32 = 1.0;
const PICKER_ROW_HEIGHT: f32 = 48.;

// GPUI's ellipsis handles width, but explicit line breaks still create lines.
// Flatten only the displayed labels, leaving the searchable chat data intact.
fn picker_label(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Below this pane width (design pixels) four labelled cards no longer fit in
/// one row at the default 14px interface font, so the actions become a 2×2 grid.
const ACTION_GRID_BREAKPOINT: f32 = 520.;
/// Below this pane width the grid cards keep only their icons; the accessible
/// name and tooltip still carry the action label.
const ACTION_ICON_BREAKPOINT: f32 = 200.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActionLayout {
    /// One row of four icon-and-label cards.
    Row,
    /// Two rows of two cards, each with its icon above the label.
    Grid,
    /// Two rows of two icon-only cards.
    Icons,
}

fn action_layout(width_design: Option<f32>) -> ActionLayout {
    match width_design {
        Some(width) if width.is_finite() && width < ACTION_ICON_BREAKPOINT => ActionLayout::Icons,
        Some(width) if width.is_finite() && width < ACTION_GRID_BREAKPOINT => ActionLayout::Grid,
        _ => ActionLayout::Row,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmptyPaneAction {
    Chat,
    Terminal,
    Neovim,
    Browser,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmptyPaneEvent {
    Close,
    Action(EmptyPaneAction),
    OpenSession(String),
}
#[derive(Clone)]
enum PickerRow {
    Heading(&'static str),
    Session(SessionEntry),
}

impl EventEmitter<EmptyPaneEvent> for EmptyPane {}

pub struct EmptyPane {
    id: String,
    focus: FocusHandle,
    palette: Option<design::Palette>,
    interface_font_ratio: f32,
    busy: bool,
    browser_available: bool,
    query: Entity<InputState>,
    _query_change: Subscription,
    sessions: PickerGroups,
    rows: Vec<PickerRow>,
    rows_date: Option<chrono::NaiveDate>,
    selected: Option<String>,
    scroll: UniformListScrollHandle,
    /// Last measured pane width in design pixels; `None` until first paint.
    width_design: Option<f32>,
}

impl EmptyPane {
    /// Retained input callbacks also follow the landing pane to its new host,
    /// even when the pane is an inactive tab during the transfer.
    pub(crate) fn child_entity_ids(&self) -> Vec<EntityId> {
        vec![self.query.entity_id()]
    }

    pub fn new(id: impl Into<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search all unarchived chats…"));
        let query_change =
            cx.subscribe_in(&query, window, |pane, _, event, window, cx| match event {
                InputEvent::Change => pane.refilter(true, cx),
                InputEvent::PressEnter {
                    secondary: false,
                    shift: false,
                } => {
                    if !pane.query.update(cx, |input, cx| {
                        input.marked_text_range(window, cx).is_some()
                    }) {
                        pane.confirm(cx);
                    }
                }
                _ => {}
            });
        Self {
            id: id.into(),
            focus: cx.focus_handle(),
            palette: None,
            interface_font_ratio: DEFAULT_FONT_RATIO,
            busy: false,
            browser_available: false,
            query,
            _query_change: query_change,
            sessions: PickerGroups::default(),
            rows: vec![],
            rows_date: None,
            selected: None,
            scroll: UniformListScrollHandle::default(),
            width_design: None,
        }
    }
    pub fn set_sessions(&mut self, sessions: &PickerGroups, cx: &mut Context<Self>) {
        if &self.sessions != sessions {
            self.sessions = sessions.clone();
            self.refilter(false, cx);
        }
    }
    fn refilter(&mut self, reveal: bool, cx: &mut Context<Self>) {
        let query = self.query.read(cx).value().to_string();
        self.rows.clear();
        let today = chrono::Local::now().date_naive();
        self.rows_date = Some(today);
        for (label, entries) in self.sessions.sections(today, &query) {
            self.rows.push(PickerRow::Heading(label));
            self.rows.extend(entries.into_iter().cloned().map(PickerRow::Session));
        }
        if reveal || !self.rows.iter().any(|row| matches!(row, PickerRow::Session(entry) if Some(&entry.id) == self.selected.as_ref())) {
            self.selected = self.rows.iter().find_map(|row| match row { PickerRow::Session(entry) => Some(entry.id.clone()), _ => None });
        }
        if reveal {
            self.reveal_selection();
        }
        cx.notify();
    }
    fn reveal_selection(&self) {
        if let Some(index) = self.rows.iter().position(|row| matches!(row, PickerRow::Session(entry) if Some(&entry.id) == self.selected.as_ref())) {
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        }
    }
    fn confirm(&self, cx: &mut Context<Self>) {
        if !self.busy {
            if let Some(id) = &self.selected {
                cx.emit(EmptyPaneEvent::OpenSession(id.clone()));
            }
        }
    }
    fn move_selection(&mut self, forward: bool, cx: &mut Context<Self>) {
        let ids: Vec<_> = self
            .rows
            .iter()
            .filter_map(|row| match row {
                PickerRow::Session(entry) => Some(entry.id.clone()),
                _ => None,
            })
            .collect();
        if ids.is_empty() {
            return;
        }
        let current = ids
            .iter()
            .position(|id| Some(id) == self.selected.as_ref())
            .unwrap_or(0);
        let next = if forward {
            (current + 1) % ids.len()
        } else {
            (current + ids.len() - 1) % ids.len()
        };
        self.selected = Some(ids[next].clone());
        self.reveal_selection();
        cx.notify();
    }

    /// Update presentation and owner-provided action availability.
    pub fn set_presentation(
        &mut self,
        palette: design::Palette,
        interface_font_ratio: f32,
        busy: bool,
        browser_available: bool,
        cx: &mut Context<Self>,
    ) {
        let ratio = normalize_font_ratio(interface_font_ratio);
        if self.palette == Some(palette)
            && self.interface_font_ratio == ratio
            && self.busy == busy
            && self.browser_available == browser_available
        {
            return;
        }
        self.palette = Some(palette);
        self.interface_font_ratio = ratio;
        self.busy = busy;
        self.browser_available = browser_available;
        cx.notify();
    }
}

impl Focusable for EmptyPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for EmptyPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.rows_date != Some(chrono::Local::now().date_naive()) {
            self.refilter(false, cx);
        }
        let palette = self
            .palette
            .unwrap_or_else(|| design::palette(&Value::Null, window.appearance()));
        let font_size = px(14.0 * self.interface_font_ratio);
        let busy = self.busy;
        let browser_available = self.browser_available;
        let card_style = ButtonCustomVariant::new(cx)
            .color(crate::design::surface_color(palette.panel).into())
            .foreground(rgb(palette.muted).into())
            .hover(crate::design::surface_color(palette.soft).into())
            .active(crate::design::surface_color(palette.soft).into());
        let rows = if self.rows.is_empty() {
            vec![PickerRow::Heading(
                if self.query.read(cx).value().trim().is_empty() {
                    if self.sessions.recent.is_empty() { "No unarchived chats yet." }
                    else { "No activity in the last week. Search to find older chats." }
                } else {
                    "No matching chats."
                },
            )]
        } else {
            self.rows.clone()
        };
        let owner = cx.weak_entity();
        let selected = self.selected.clone();
        let list = uniform_list(
            SharedString::from(format!("{}-session-results", self.id)),
            rows.len(),
            move |range, _, _| {
                range
                    .map(|index| match &rows[index] {
                        PickerRow::Heading(label) => div()
                            .w_full()
                            .h(px(PICKER_ROW_HEIGHT))
                            .overflow_hidden()
                            .px_3()
                            .flex()
                            .items_center()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(11.))
                            .line_height(px(15.))
                            .text_color(rgb(palette.muted))
                            .child(*label)
                            .into_any_element(),
                        PickerRow::Session(entry) => {
                            let id = entry.id.clone();
                            let owner = owner.clone();
                            let title = picker_label(&entry.title);
                            let metadata = [entry.agent_name.as_str(), entry.project_name.as_str()]
                                .into_iter()
                                .map(picker_label)
                                .filter(|text| !text.is_empty())
                                .collect::<Vec<_>>()
                                .join(" · ");
                            div()
                                .id(SharedString::from(format!("existing-session-{id}")))
                                .w_full()
                                .role(Role::Button)
                                .aria_label(if metadata.is_empty() {
                                    format!("Open existing chat: {title}")
                                } else {
                                    format!("Open existing chat: {title} · {metadata}")
                                })
                                .h(px(PICKER_ROW_HEIGHT))
                                .overflow_hidden()
                                .px_3()
                                .flex()
                                .items_center()
                                .gap_2()
                                .rounded_md()
                                .when(selected.as_ref() == Some(&entry.id), |row| {
                                    row.bg(design::surface_color(palette.soft))
                                })
                                .hover(|row| row.bg(design::surface_color(palette.soft)))
                                .cursor_pointer()
                                .text_color(rgb(palette.ink))
                                .child(div().size(px(6.)).flex_shrink_0().rounded_full().bg(rgb(
                                    if entry.status == "running" {
                                        palette.accent
                                    } else {
                                        palette.muted
                                    },
                                )))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.))
                                        .child(
                                            div()
                                                .debug_selector(|| format!("empty-pane-title-{id}"))
                                                .w_full()
                                                .truncate()
                                                .text_size(px(13.))
                                                .line_height(px(17.))
                                                .child(title),
                                        )
                                        .when(!metadata.is_empty(), |column| {
                                            column.child(
                                                div()
                                                    .debug_selector(|| format!("empty-pane-meta-{id}"))
                                                    .w_full()
                                                    .truncate()
                                                    .text_size(px(10.))
                                                    .line_height(px(14.))
                                                    .text_color(rgb(palette.muted))
                                                    .child(metadata),
                                            )
                                        }),
                                )
                                .when_some(
                                    crate::timestamps::local_datetime(entry.updated_at)
                                        .filter(|_| entry.updated_at > 0),
                                    |row, at| {
                                        row.child(
                                            div()
                                                .debug_selector({ let id = id.clone(); move || format!("empty-pane-date-{id}").into() })
                                                .w(px(56.))
                                                .flex_shrink_0()
                                                .text_right()
                                                .whitespace_nowrap()
                                                .text_size(px(10.))
                                                .line_height(px(14.))
                                                .text_color(rgb(palette.muted))
                                                .child(at.format("%b %-d").to_string()),
                                        )
                                    },
                                )
                                .on_click(move |_, _, cx| {
                                    let _ = owner.update(cx, |pane, cx| {
                                        pane.selected = Some(id.clone());
                                        pane.confirm(cx);
                                    });
                                })
                                .into_any_element()
                        }
                    })
                    .collect::<Vec<_>>()
            },
        )
        .debug_selector({ let id = self.id.clone(); move || format!("empty-pane-results-{id}").into() })
        .w_full()
        .flex_1()
        .min_h_0()
        .track_scroll(&self.scroll);
        let list = ScrollEdgeFade::new(
            list,
            self.scroll.0.borrow().base_handle.clone(),
            Axis::Vertical,
            gpui_kit::px(20.),
        );
        let layout = action_layout(self.width_design);
        let inset = if layout == ActionLayout::Row { 20.0 } else { 10.0 };
        let owner = cx.weak_entity();
        // Measure the pane itself, not the window: split panes are narrower.
        let measurement = canvas(
            move |bounds, window, cx| {
                let width = bounds.size.width / px(1.);
                let owner = owner.clone();
                window.defer(cx, move |_, cx| {
                    let _ = owner.update(cx, |pane, cx| {
                        if !width.is_finite() || width <= 0. { return; }
                        let changed = pane.width_design.is_none_or(|previous| {
                            action_layout(Some(previous)) != action_layout(Some(width))
                        });
                        pane.width_design = Some(width);
                        if changed { cx.notify(); }
                    });
                });
            },
            |_, _, _, _| (),
        )
        .absolute()
        .size_full();
        let cards: Vec<AnyElement> = [
            ("new-chat", "New chat", IconName::MessageSquare, busy, EmptyPaneAction::Chat),
            ("new-terminal", "Terminal", IconName::SquareTerminal, busy, EmptyPaneAction::Terminal),
            ("new-neovim", "Neovim", IconName::SquareTerminal, busy, EmptyPaneAction::Neovim),
            ("new-browser", "Browser", IconName::Globe, !browser_available, EmptyPaneAction::Browser),
        ]
        .into_iter()
        .map(|(suffix, label, icon, disabled, action)| {
            action_card(
                format!("{}-{suffix}", self.id),
                label,
                icon,
                disabled,
                palette,
                card_style,
                font_size,
                (action == EmptyPaneAction::Chat).then_some(&self.focus),
                layout,
                cx.listener(move |_, _, _, cx| {
                    cx.emit(EmptyPaneEvent::Action(action));
                }),
            )
        })
        .collect();
        let actions = if layout == ActionLayout::Row {
            div()
                .w_full()
                .flex()
                .flex_shrink_0()
                .gap(px(10.0))
                .children(cards)
        } else {
            let mut cards = cards.into_iter();
            let mut grid = div().w_full().flex().flex_col().flex_shrink_0().gap(px(10.0));
            for _ in 0..2 {
                grid = grid.child(
                    div()
                        .w_full()
                        .flex()
                        .gap(px(10.0))
                        .children(cards.by_ref().take(2)),
                );
            }
            grid
        };
        let picker = div()
            .w_full()
            .flex_1()
            .min_h_0()
            .mt(px(inset))
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(palette.muted))
                    .child("Open an existing chat"),
            )
            .child(
                div().w_full().flex_shrink_0().child(
                    Input::new(&self.query)
                        .aria_label("Search all unarchived chats")
                        .disabled(busy)),
            )
            .child(list);

        // The unpadded wrapper lets the canvas measure the whole pane width.
        div().size_full().min_size_0().relative().child(measurement).child(div()
            .id(SharedString::from(format!("native-empty-pane-{}", self.id)))
            .debug_selector({ let id = self.id.clone(); move || format!("native-empty-pane-{id}").into() })
            .size_full()
            .min_size_0()
            .overflow_hidden()
            .bg(rgba(if palette.dark { 0x0000001a } else { 0xffffff1a }))
            .flex()
            .flex_col()
            .items_center()
            .p(px(inset))
            .relative()
            .pt(px(36.))
            .child(Button::new("empty-pane-close").icon(IconName::X).small().ghost()
                .absolute().top(px(4.)).right(px(4.))
                .tooltip("Close new tab pane").accessibility_label("Close new tab pane")
                .debug_selector(|| "empty-pane-close".into())
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(EmptyPaneEvent::Close);
                })))
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|pane, event: &KeyDownEvent, window, cx| {
                let modifiers = event.keystroke.modifiers;
                if modifiers.control || modifiers.platform || modifiers.alt || modifiers.shift {
                    return;
                }
                if pane.query.update(cx, |input, cx| {
                    input.marked_text_range(window, cx).is_some()
                }) {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "up" | "down" => {
                        pane.move_selection(event.keystroke.key == "down", cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(actions)
                    .child(picker),
            ))
    }
}

fn normalize_font_ratio(ratio: f32) -> f32 {
    if ratio.is_finite() {
        ratio.clamp(8.0 / 14.0, 32.0 / 14.0)
    } else {
        DEFAULT_FONT_RATIO
    }
}

fn action_card(
    id: String,
    label: &'static str,
    icon: IconName,
    disabled: bool,
    palette: design::Palette,
    button_style: ButtonCustomVariant,
    font_size: Pixels,
    focus_handle: Option<&FocusHandle>,
    layout: ActionLayout,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let label_selector = format!("empty-pane-label-{id}");
    let group = SharedString::from(format!("empty-pane-card-{id}"));
    let selector = format!("empty-pane-action-{id}");
    Button::new(id)
        .debug_selector(move || selector.clone())
        .flex_1()
        .min_w_0()
        .group(group.clone())
        .h_auto()
        .p_0()
        .border_1()
        .border_color(rgb(palette.line))
        .bg(design::surface_color(palette.panel))
        .rounded(px(10.0))
        .group_hover(group.clone(), |style| {
            style
                .bg(crate::design::surface_color(palette.soft))
                .border_color(rgb(palette.accent))
                .text_color(rgb(palette.ink))
        })
        .text_size(font_size)
        .focus(|style| {
            style
                .bg(crate::design::surface_color(palette.soft))
                .border_color(rgb(palette.accent))
                .text_color(rgb(palette.ink))
        })
        .when_some(focus_handle, |button, focus| button.track_focus(focus))
        .custom(button_style)
        .accessibility_label(label)
        .when(layout == ActionLayout::Icons, |button| button.tooltip(label))
        .disabled(disabled)
        .on_click(on_click)
        .child(
            div()
                .w_full()
                .flex()
                .min_w_0()
                .items_center()
                .justify_center()
                .rounded(px(10.0))
                .map(|content| match layout {
                    ActionLayout::Row => content.py(px(14.0)).px(px(10.0)).gap(px(8.0)),
                    ActionLayout::Grid | ActionLayout::Icons => {
                        content.flex_col().py(px(10.0)).px(px(5.0)).gap(px(5.0))
                    }
                })
                .child(Icon::new(icon).size(px(22.0)).flex_shrink_0())
                .when(layout != ActionLayout::Icons, |content| {
                    content.child(
                        div()
                            .debug_selector(move || label_selector.clone())
                            .max_w_full()
                            .min_w_0()
                            .truncate()
                            .text_size(font_size)
                            .child(label),
                    )
                }),
        )
        .into_any_element()
}

#[cfg(test)]
mod layout_tests {
    use super::{ActionLayout, EmptyPane, PickerGroups, SessionEntry, action_layout};
    use gpui_kit::{AppContext as _, Bounds, Pixels, TestAppContext, px, size};

    #[::core::prelude::v1::test]
    fn picker_labels_keep_pasted_text_on_one_line() {
        assert_eq!(
            super::picker_label("Install mirroring.\r\n\nSend your agent\tthe setup…"),
            "Install mirroring. Send your agent the setup…"
        );
        assert_eq!(super::picker_label("  Project\u{2028}name "), "Project name");
    }

    #[::core::prelude::v1::test]
    fn action_layout_breakpoints_use_design_pixels() {
        assert_eq!(action_layout(None), ActionLayout::Row);
        assert_eq!(action_layout(Some(f32::NAN)), ActionLayout::Row);
        assert_eq!(action_layout(Some(640.)), ActionLayout::Row);
        assert_eq!(action_layout(Some(520.)), ActionLayout::Row);
        assert_eq!(action_layout(Some(519.)), ActionLayout::Grid);
        assert_eq!(action_layout(Some(240.)), ActionLayout::Grid);
        assert_eq!(action_layout(Some(199.)), ActionLayout::Icons);
        assert_eq!(action_layout(Some(0.)), ActionLayout::Icons);
    }

    #[gpui_kit::test]
    fn empty_pane_actions_adapt_to_pane_width_and_results_fill_height(cx: &mut TestAppContext) {
        crate::design::set_interface_scale(100);
        cx.update(gpui_kit::init);
        let mut pane = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| EmptyPane::new("layout", window, cx));
            pane = Some(view.clone());
            gpui_kit::component::Root::new(view, window, cx)
        });
        let pane = pane.unwrap();
        let now = chrono::Local::now().timestamp_millis();
        let sessions = PickerGroups { running: vec![], recent: (0..30).map(|i| SessionEntry {
            id: format!("session-{i}"), title: if i == 0 { "A long chat title\n\nwith a pasted second paragraph that must truncate within its row".into() } else { "Chat".into() },
            agent_name: "Codex".into(), project_name: "Monitter\nDesktop".into(), search_text: "chat".into(),
            updated_at: now, status: "idle".into(),
        }).collect() };
        cx.update(|_, cx| pane.update(cx, |pane, cx| pane.set_sessions(&sessions, cx)));
        let selectors = [
            "empty-pane-action-layout-new-chat",
            "empty-pane-action-layout-new-terminal",
            "empty-pane-action-layout-new-neovim",
            "empty-pane-action-layout-new-browser",
        ];
        let close = |a: Pixels, b: Pixels| (a - b).abs() < px(1.);
        for (width, height, scale) in [
            (240., 400., 100), (320., 500., 100), (420., 560., 100), (640., 800., 100),
            (320., 500., 145), (640., 600., 200),
        ] {
            crate::design::set_interface_scale(scale);
            cx.simulate_resize(size(super::px(width), super::px(height)));
            // The first frame measures the pane; the second applies its layout.
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let root = cx.debug_bounds("native-empty-pane-layout").unwrap();
            let actions: Vec<Bounds<Pixels>> = selectors.into_iter()
                .map(|selector| cx.debug_bounds(selector)
                    .expect("action has native layout bounds")).collect();
            for action in &actions {
                assert!(action.left() >= root.left() && action.right() <= root.right(),
                    "{width}px: every action stays inside the pane");
                assert!(action.size.width > px(40.) && action.size.height > px(30.),
                    "{width}px: actions keep a usable hit target");
            }
            let grid = width < 520.;
            if grid {
                // Two rows of two equal cards.
                assert!(close(actions[0].top(), actions[1].top()));
                assert!(close(actions[2].top(), actions[3].top()));
                assert!(actions[2].top() > actions[0].bottom(), "{width}px: second row sits below the first");
                assert!(close(actions[0].left(), actions[2].left()));
                assert!(actions[0].right() < actions[1].left() && actions[2].right() < actions[3].left());
                assert!(close(actions[0].size.width, actions[1].size.width));
            } else {
                for pair in actions.windows(2) {
                    assert!(close(pair[0].top(), pair[1].top()));
                    assert!(pair[0].right() < pair[1].left());
                    assert!(close(pair[0].size.width, pair[1].size.width));
                }
            }
            // Labels stay inside their cards with room for the whole word.
            let labels = [
                "empty-pane-label-layout-new-chat",
                "empty-pane-label-layout-new-terminal",
                "empty-pane-label-layout-new-neovim",
                "empty-pane-label-layout-new-browser",
            ];
            for (selector, action) in labels.into_iter().zip(&actions) {
                let label = cx.debug_bounds(selector)
                    .expect("labelled cards render their label");
                assert!(label.left() >= action.left() && label.right() <= action.right());
                assert!(label.size.width > px(30.), "{width}px: label {selector} is not crushed");
            }
            let inset = if grid { super::px(10.) } else { super::px(20.) };
            let results = cx.debug_bounds("empty-pane-results-layout").unwrap();
            assert!((results.bottom() - (root.bottom() - inset)).abs() < px(1.));
            assert!(results.size.height > px(48.), "{width}px: results remain visible");
            let first_date = cx.debug_bounds("empty-pane-date-session-0").unwrap();
            let second_date = cx.debug_bounds("empty-pane-date-session-1").unwrap();
            assert!((first_date.right() - second_date.right()).abs() < px(1.));
            assert!(first_date.right() <= results.right());
            let title = cx.debug_bounds("empty-pane-title-session-0").unwrap();
            let meta = cx.debug_bounds("empty-pane-meta-session-0").unwrap();
            let next = cx.debug_bounds("empty-pane-title-session-1").unwrap();
            assert!(title.bottom() < meta.top() && meta.bottom() < next.top());
            assert!(title.right() < first_date.left() && meta.right() < first_date.left());
            assert!(close(title.left(), meta.left()) && close(title.left(), next.left()));
            assert!(close(next.top() - title.top(), super::px(super::PICKER_ROW_HEIGHT)));
            // The list remains a scroll surface instead of growing the whole pane.
            let offset = cx.update(|_, cx| pane.read(cx).scroll.0.borrow().base_handle.max_offset().y);
            assert!(offset > px(0.));
        }
        crate::design::set_interface_scale(crate::design::INTERFACE_SCALE_DEFAULT);
    }
}
