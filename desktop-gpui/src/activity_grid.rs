//! A window-local view of active tasks. It never writes a dock layout or a pane's saved mode.
use crate::{
    Desktop, activity_overview,
    design::{self, ui_scaled_px as px},
    session_lock,
    workspace_tabs::ActivityWatchModal,
    workspace_windows::DesktopContextExt as _,
};
use gpui_kit::{
    assets::IconName,
    component::{ActiveTheme as _, Icon, Sizable, button::*},
    prelude::*,
    *,
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

pub(crate) type OpenChat = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub(super) struct ActivityGrid {
    focus: FocusHandle,
    width: Pixels,
    pub(super) scroll: ScrollHandle,
    order: Vec<String>,
    panels: HashMap<String, Entity<ActivityWatchModal>>,
}

struct Task {
    id: String,
    title: String,
    context: String,
    color: u32,
}

fn active_tasks(snapshot: &Value, hidden: &HashSet<String>, accent: u32) -> Vec<Task> {
    let index = |key: &str| {
        snapshot[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| Some((row["id"].as_str()?, row)))
            .collect::<HashMap<_, _>>()
    };
    let agents = index("agents");
    let projects = index("projects");
    let mut seen = HashSet::new();
    snapshot["tasks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|task| {
            let id = task["id"].as_str()?;
            if id.is_empty()
                || hidden.contains(id)
                || task["archived"] == true
                || !activity_overview::active(task["status"].as_str()?)
            {
                return None;
            }
            let agent = task["agentId"].as_str().and_then(|id| agents.get(id));
            if agent.is_some_and(|agent| agent["internal"] == true) || !seen.insert(id) {
                return None;
            }
            let project = task["projectId"].as_str().and_then(|id| projects.get(id));
            let name = agent
                .and_then(|a| a["name"].as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("Agent");
            let context = match project.and_then(|p| p["name"].as_str()).filter(|s| !s.is_empty()) {
                Some(project) => format!("{name} · {project}"),
                None => name.to_owned(),
            };
            let color = project
                .and_then(|p| p["color"].as_str())
                .map_or(accent, |color| design::parse_color(color, accent));
            Some(Task {
                id: id.into(),
                title: task["title"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("Untitled chat")
                    .into(),
                context,
                color,
            })
        })
        .collect()
}

// Prefer one row, then balance rows (e.g. four tasks at three-wide fit better 2 × 2).
fn columns(count: usize, width: f32, gap: f32) -> usize {
    let capacity = (((width + gap) / (360. + gap)).floor() as usize).max(1);
    count.div_ceil(count.div_ceil(capacity).max(1)).max(1)
}

impl Desktop {
    pub(super) fn activity_visible(&self) -> bool {
        self.window.activity_overview_open || self.window.activity_grid.is_some()
    }

    pub(super) fn show_activity_dashboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.window.activity_grid.is_some() && self.window.dashboard.is_none() && !session_lock::locked(cx) {
            self.close_activity_overview(window, cx);
        }
        if self.window.activity_grid.is_some()
            || session_lock::locked(cx)
            || !self.workspace_controls_available()
        {
            return;
        }
        self.close_activity_overview(window, cx);
        self.window.activity_overview_previous_focus = window.focused(cx);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.window.activity_grid = Some(ActivityGrid {
            focus,
            width: window.viewport_size().width,
            scroll: ScrollHandle::new(),
            order: Vec::new(),
            panels: HashMap::new(),
        });
        self.start_dashboard(window, cx);
        cx.notify();
    }

    pub(super) fn activity_tab(
        &self,
        width: Pixels,
        height: Pixels,
        icon: Pixels,
        palette: design::Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let active = self.window.activity_grid.is_some();
        let accent = rgb(palette.accent);
        let chrome = crate::chrome_motion::selection_chrome(
            "workspace-activity-selection".into(),
            active,
            accent,
            px(4.),
            window,
            cx,
        );
        let focus = window
            .use_keyed_state("workspace-activity-focus", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        div()
            .id("workspace-activity")
            .debug_selector(|| "workspace-activity".into())
            .role(Role::Tab)
            .aria_label("Activity dashboard · Watch active agents")
            .aria_selected(active)
            .relative()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .w(width)
            .h(height)
            .rounded(px(4.))
            .cursor_pointer()
            .border_1()
            .border_color(accent.opacity(0.))
            .track_focus(&focus)
            .tab_index(0)
            .focus(|style| style.border_color(accent))
            .hover(|style| style.bg(accent.opacity(0.10)))
            .child(div().absolute().inset_0().child(chrome))
            .child(
                Icon::new(IconName::Activity)
                    .with_size(icon)
                    .text_color(if active { accent } else { rgb(palette.muted) }),
            )
            .tooltip(|window, cx| {
                gpui_kit::component::tooltip::Tooltip::new("Activity dashboard · Watch active agents").build(window, cx)
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.workspace_listener(|desktop, _, window, cx| desktop.show_activity_dashboard(window, cx)))
            .on_key_down(
                cx.workspace_listener(|desktop, event: &KeyDownEvent, window, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        desktop.show_activity_dashboard(window, cx);
                        cx.stop_propagation();
                    }
                }),
            )
    }

    pub(super) fn render_activity_grid(
        &mut self,
        palette: design::Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut tasks = active_tasks(&self.snapshot, &self.hidden_task_ids, palette.accent);
        let grid = self.window.activity_grid.as_mut().expect("active grid");
        // Preserve the order of surviving runs even if the source is sorted by recent activity.
        let positions: HashMap<_, _> = grid.order.iter().enumerate().map(|(i, id)| (id, i)).collect();
        tasks.sort_by_key(|task| positions.get(&task.id).copied().unwrap_or(usize::MAX));
        grid.order = tasks.iter().map(|t| t.id.clone()).collect();
        let mut previous = std::mem::take(&mut grid.panels);
        let mut panels = HashMap::with_capacity(tasks.len());
        let width = grid.width;
        let spacing = design::tern_spacing(&self.snapshot["settings"]);
        let gap = spacing.gutter;
        let cols = columns(tasks.len(), width / px(1.), gap);
        let rows = tasks.len().div_ceil(cols);
        let owner = cx.weak_entity();
        let mut surface = div()
            .id("activity-grid")
            .debug_selector(|| "activity-grid".into())
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&grid.scroll)
            .track_focus(&grid.focus)
            .on_key_down(
                cx.workspace_listener(|desktop, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        desktop.close_activity_overview(window, cx);
                        cx.stop_propagation();
                    }
                }),
            )
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let measured = bounds.size.width;
                        if measured > px(0.) && (measured - width).abs() >= px(1.) {
                            window.defer(cx, move |window, cx| {
                                let _ = owner.update(cx, |desktop, cx| {
                                    desktop.with_workspace_window(window, cx, |desktop, _, cx| {
                                        if let Some(grid) = &mut desktop.window.activity_grid {
                                            grid.width = measured;
                                            cx.notify();
                                        }
                                    })
                                });
                            });
                        }
                    },
                    |_, _, _, _| (),
                )
                .absolute()
                .size_full(),
            );
        if rows == 0 {
            surface = surface.child(
                div()
                    .debug_selector(|| "activity-grid-empty".into())
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(10.))
                    .text_color(rgb(palette.muted))
                    .child(Icon::new(IconName::Activity).with_size(px(26.)))
                    .child(
                        div()
                            .text_color(rgb(palette.ink))
                            .font_weight(FontWeight::MEDIUM)
                            .child("No active agents"),
                    )
                    .child(
                        div()
                            .text_sm().text_center().px(px(12.))
                            .child("Running chats will appear here in Watch mode."),
                    ),
            );
        } else {
            let mut tiles = div()
                .size_full()
                .grid()
                .grid_cols(cols as u16)
                .grid_rows(rows as u16)
                .gap(px(gap))
                .min_h(px(rows as f32 * (350. + gap) - gap));
            for task in tasks {
                let id = task.id;
                let target = id.clone();
                let open: OpenChat = Rc::new(cx.workspace_listener(move |desktop, _, window, cx| {
                    desktop.navigate_sidebar_task(target.clone(), window, cx);
                }));
                let panel = previous
                    .remove(&id)
                    .or_else(|| self.activity_watch(&id, Some(open.clone()), window, cx));
                if let Some(watch) = &panel {
                    panels.insert(id.clone(), watch.clone());
                }
                let header = div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .flex_shrink_0()
                    .gap(px(10.))
                    .px(px(12.))
                    .py(px(8.))
                    .border_b_1()
                    .border_color(rgb(palette.line))
                    .child(
                        div()
                            .flex_shrink_0()
                            .size(px(8.))
                            .rounded_full()
                            .bg(rgb(task.color)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(task.title.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(cx.theme().font_size * 0.85)
                                    .text_color(rgb(palette.muted))
                                    .child(task.context.clone()),
                            ),
                    )
                    .child(
                        Button::new("open-chat")
                            .ghost()
                            .compact()
                            .flex_shrink_0()
                            .debug_selector({
                                let id = id.clone();
                                move || format!("activity-grid-open-{id}")
                            })
                            .icon(IconName::ArrowUpRight)
                            .accessibility_label(format!("Open chat for {}", task.title))
                            .tooltip(format!("Open chat · {}", task.title))
                            .on_click(move |event, window, cx| open(event, window, cx)),
                    );
                tiles = tiles.child(
                    div()
                        .id(SharedString::from(format!("activity-tile-{id}")))
                        .debug_selector(move || format!("activity-tile-{id}"))
                        .min_w_0()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(design::tile_border_color(palette))
                        .bg(crate::surface_blend::tinted_pane_background(
                            palette.paper,
                            palette.dark,
                            0.15,
                        ))
                        .child(header)
                        .child(
                            div().flex_1().min_h_0().min_w_0().child(match panel {
                                Some(watch) => watch.into_any_element(),
                                None => div()
                                    .p(px(12.))
                                    .text_color(rgb(palette.muted))
                                    .child("Waiting for the desktop service…")
                                    .into_any_element(),
                            }),
                        ),
                );
            }
            surface = surface.child(tiles);
        }
        self.window.activity_grid.as_mut().expect("active grid").panels = panels;
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .p(px(gap))
            .child(surface)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{active_tasks, columns};
    use serde_json::json;
    use std::collections::HashSet;

    #[test]
    fn activity_grid_filters_and_deduplicates_per_task_across_projects() {
        let data = json!({
            "tasks": [
                {"id":"a","agentId":"one","status":"running","projectId":"p"},
                {"id":"b","agentId":"one","status":"starting"},
                {"id":"a","status":"running"},
                {"id":"private","agentId":"internal","status":"running"},
                {"id":"archived","archived":true,"status":"running"},
                {"id":"hidden","status":"running"},
                {"id":"done","status":"completed"},
                {"id":"","status":"running"}
            ],
            "agents":[{"id":"one","name":"One"},{"id":"internal","internal":true}],
            "projects":[{"id":"p","name":"Alpha"}]
        });
        let tasks = active_tasks(&data, &HashSet::from(["hidden".into()]), 0);
        assert_eq!(
            tasks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert_eq!(tasks[0].context, "One · Alpha");
        assert_eq!(tasks[1].context, "One");
    }

    #[test]
    fn activity_grid_balances_rows_and_keeps_columns_readable() {
        assert_eq!(columns(1, 1500., 10.), 1);
        assert_eq!(columns(2, 730., 10.), 2);
        assert_eq!(columns(2, 729., 10.), 1);
        assert_eq!(columns(3, 1200., 10.), 3);
        assert_eq!(columns(4, 1200., 10.), 2);
        assert_eq!(columns(20, 320., 10.), 1);
    }
}
