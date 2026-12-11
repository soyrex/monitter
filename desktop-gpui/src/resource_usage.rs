//! Window-local resource inspector. Its lifetime and subscriptions end with the dialog.
use super::{SidebarUsageWidget, format_memory, sparkline_at_height};
use crate::design::{FONT_MONO, Palette, ui_scaled_px as px};
use crate::gui_process_metrics::cpu_capacity;
use gpui_kit::{
    assets::{__private as icons_assets, IconName},
    component::{
        Disableable, Icon, Sizable, WindowExt,
        button::*,
        input::{Input, InputEvent, InputState},
        tooltip::{ManagedTooltipExt as _, Tooltip},
    },
    prelude::*,
    *,
};
use std::{collections::HashSet, rc::Rc};

#[path = "resource_model.rs"]
mod model;
use model::{Key, Report, Row, Sort};

pub(crate) fn open(source: Entity<SidebarUsageWidget>, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let view = cx.new(|cx| ResourceDialog::new(source, window, cx));
    // Choose the initial size once so sampling and filtering never move controls.
    let rows = view.read(cx).report.rows.len().clamp(4, 7);
    let preferred_height = 325. + 35. * rows as f32;
    window.open_dialog(cx, move |dialog, window, _| {
        let height = window.viewport_size().height;
        let h = px(preferred_height).min((height - px(60.)).max(px(0.)));
        let view = view.clone();
        dialog
            .width(px(760.))
            .h(h)
            .margin_top((height - h) / 2.)
            .keyboard(true)
            .overlay_closable(true)
            .close_button(false)
            .p_0()
            .content(move |content, _, _| content.min_h_0().child(view.clone()))
    });
}

struct ResourceDialog {
    source: Entity<SidebarUsageWidget>,
    revision: (i64, Option<String>, Option<Palette>),
    report: Rc<Report>,
    paused: bool,
    grouped: bool,
    expanded: HashSet<Key>,
    sort: Sort,
    descending: bool,
    search: Entity<InputState>,
    scroll: UniformListScrollHandle,
    _subscriptions: [Subscription; 2],
}

impl ResourceDialog {
    fn new(
        source: Entity<SidebarUsageWidget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Name or PID"));
        let changes = cx.subscribe(&search, |view: &mut Self, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                view.reset_scroll(cx);
            }
        });
        let samples = cx.observe(&source, |view: &mut Self, source, cx| {
            if !view.paused && view.revision != source.read(cx).resource_revision() {
                view.refresh(cx);
            }
        });
        let data = source.read(cx);
        Self {
            revision: data.resource_revision(),
            report: Rc::new(Report::from_samples(&data.metrics_history)),
            source,
            paused: false,
            grouped: true,
            expanded: HashSet::from([(0, 0)]),
            sort: Sort::Cpu,
            descending: true,
            search,
            scroll: UniformListScrollHandle::default(),
            _subscriptions: [changes, samples],
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let data = self.source.read(cx);
        let revision = data.resource_revision();
        if self.revision.0 != revision.0 {
            self.report = Rc::new(Report::from_samples(&data.metrics_history));
            self.expanded
                .retain(|key| *key == (0, 0) || self.report.rows.iter().any(|r| r.key == *key));
        }
        self.revision = revision;
        cx.notify();
    }

    fn reset_scroll(&mut self, cx: &mut Context<Self>) {
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn sort_button(
        &self,
        sort: Sort,
        label: &'static str,
        width: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let selected = self.sort == sort;
        let arrow = if self.descending {
            IconName::ChevronDown
        } else {
            IconName::ChevronUp
        };
        let action = if selected && self.descending {
            "lowest first"
        } else {
            "highest first"
        };
        Button::new(label)
            .compact()
            .ghost()
            .p_0()
            .w(px(width))
            .accessibility_label(format!("Sort by {label}, {action}"))
            .tooltip(format!("Sort by {label}, {action}"))
            .child(
                div()
                    .w_full()
                    .flex()
                    .justify_end()
                    .items_center()
                    .gap(px(5.))
                    .text_size(px(12.))
                    .text_color(rgb(if selected { p.ink } else { p.muted }))
                    .when(selected, |el| el.child(Icon::new(arrow).with_size(px(13.))))
                    .child(label),
            )
            .on_click(cx.listener(move |view, _, _, cx| {
                view.descending = view.sort != sort || !view.descending;
                view.sort = sort;
                view.reset_scroll(cx);
            }))
            .into_any_element()
    }
}

fn cpu_text(value: f64) -> String {
    if value > 0. && value < 0.05 {
        "<0.1%".into()
    } else {
        format!("{value:.1}%")
    }
}

fn memory_text(bytes: f64) -> String {
    if bytes > 0. && bytes < 1048576. {
        format!("{:.0} KB", bytes / 1024.)
    } else {
        format_memory(bytes / 1048576.)
    }
}

fn chart(history: &[f64], color: u32, p: Palette) -> impl IntoElement {
    let values = history.to_vec();
    let ceiling = values.iter().copied().fold(1., f64::max) * 1.1;
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let origin = bounds.origin + point(px(3.), px(3.));
            let width = bounds.size.width - px(6.);
            let height = bounds.size.height - px(6.);
            if width <= px(0.) || height <= px(0.) {
                return;
            }
            let mut guides = PathBuilder::stroke(gpui_kit::px(1.));
            for fraction in [0., 0.5, 1.] {
                let y = origin.y + height * fraction;
                guides.move_to(point(origin.x, y));
                guides.line_to(point(origin.x + width, y));
            }
            if let Ok(path) = guides.build() {
                window.paint_path(path, rgb(p.muted).opacity(0.16));
            }
            let mut area = PathBuilder::fill();
            let mut line = PathBuilder::stroke(px(1.6));
            let bottom = origin.y + height;
            let mut last = None;
            for (i, &v) in values.iter().enumerate() {
                let fraction = if values.len() == 1 {
                    1.
                } else {
                    i as f32 / (values.len() - 1) as f32
                };
                let pos = point(
                    origin.x + width * fraction,
                    bottom - height * (v / ceiling) as f32,
                );
                if i == 0 {
                    line.move_to(pos);
                    area.move_to(point(pos.x, bottom));
                } else {
                    line.line_to(pos);
                }
                area.line_to(pos);
                last = Some(pos);
            }
            if let Some(pos) = last {
                if values.len() > 1 {
                    area.line_to(point(pos.x, bottom));
                    area.close();
                    if let Ok(path) = area.build() {
                        window.paint_path(path, rgb(color).opacity(0.12));
                    }
                    if let Ok(path) = line.build() {
                        window.paint_path(path, rgb(color));
                    }
                }
                window.paint_quad(
                    fill(
                        Bounds::new(pos - point(px(3.), px(3.)), size(px(6.), px(6.))),
                        rgb(color),
                    )
                    .corner_radii(px(3.)),
                );
            }
        },
    )
    .w_full()
    .h(px(54.))
}

fn summary(metric: Sort, report: &Report, p: Palette, compact: bool, narrow: bool) -> Div {
    let (label, current, history, format, color): (_, _, _, fn(f64) -> String, _) = match metric {
        Sort::Cpu => ("CPU", report.cpu, &report.cpu_history, cpu_text, p.accent),
        Sort::Memory => (
            "Memory",
            report.memory_history.last().copied(),
            &report.memory_history,
            memory_text,
            p.ok(),
        ),
    };
    let peak = history.iter().copied().reduce(f64::max);
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(5.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(12.))
                .text_color(rgb(p.muted))
                .child(div().size(px(8.)).rounded_full().bg(rgb(color)))
                .child(label)
                .when_some(
                    current.filter(|_| narrow && metric == Sort::Cpu),
                    |el, cpu| {
                        el.child(div().ml_auto().text_size(px(10.)).child(format!(
                            "{:.2} / {} cores",
                            model::core_equivalent(cpu, cpu_capacity()),
                            cpu_capacity()
                        )))
                    },
                )
                .when_some(peak.filter(|_| !narrow), |el, v| {
                    el.child(div().ml_auto().child(format!("Peak {}", format(v))))
                }),
        )
        .child(
            div()
                .flex()
                .gap(px(10.))
                .items_center()
                .child(
                    div()
                        .text_size(px(if narrow { 18. } else { 23. }))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(current.map(format).unwrap_or_else(|| "—".into())),
                )
                .when_some(
                    current.filter(|_| metric == Sort::Cpu && !narrow),
                    |el, cpu| {
                        let cores = model::core_equivalent(cpu, cpu_capacity());
                        el.child(
                            div()
                                .text_color(rgb(p.muted))
                                .child(format!("{cores:.2} / {} cores", cpu_capacity())),
                        )
                    },
                ),
        )
        .when(!compact, |el| el.child(chart(history, color, p)))
}

#[derive(Clone, Copy)]
struct Columns {
    pid: bool,
    trend: bool,
    cpu: f32,
    memory: f32,
    inset: f32,
}

impl Columns {
    fn row(&self) -> Div {
        div()
            .flex()
            .items_center()
            .w_full()
            .px(px(self.inset))
            .gap(px(5.))
    }
    fn number(&self, width: f32) -> Div {
        div()
            .flex_shrink_0()
            .w(px(width))
            .text_right()
            .font_family(FONT_MONO)
    }
    fn process(
        &self,
        row: &Row,
        depth: usize,
        expanded: bool,
        p: Palette,
        view: WeakEntity<ResourceDialog>,
    ) -> AnyElement {
        let group = !row.children.is_empty();
        let key = row.key;
        let mut label = if group {
            format!("{} · {} entries", row.name, row.children.len())
        } else {
            format!("{} · {}", row.name, row.detail)
        };
        if !row.command.is_empty() {
            label.push_str("\n");
            label.push_str(&row.command);
        }
        let icon = if row.agent {
            icons_assets::Bot.1
        } else if row.name == "Monitter desktop" {
            icons_assets::Monitor.1
        } else {
            icons_assets::Terminal.1
        };
        let name = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(5.))
            .pl(px(depth as f32 * 14.))
            .when(group, |el| {
                el.child(
                    Icon::new(if expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .with_size(px(14.)),
                )
            })
            .when(self.pid && !group, |el| {
                el.child(
                    Icon::default()
                        .data(icon)
                        .with_size(px(14.))
                        .text_color(rgb(p.muted)),
                )
            })
            .child(div().truncate().child(row.name.clone()));
        self.row()
            .id(format!("resource-{}-{}-{group}", key.0, key.1))
            .h(px(35.))
            .hover(move |el| el.bg(rgb(p.fill(1))))
            .managed_tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
            .when(group, |el| {
                el.cursor_pointer()
                    .font_weight(FontWeight::SEMIBOLD)
                    .on_click(move |_, _, cx| {
                        let _ = view.update(cx, |view, cx| {
                            if !view.expanded.remove(&key) {
                                view.expanded.insert(key);
                            }
                            cx.notify();
                        });
                    })
            })
            .child(name)
            .when(self.pid, |el| {
                el.child(self.number(65.).text_color(rgb(p.muted)).child(if group {
                    "—".into()
                } else {
                    key.0.to_string()
                }))
            })
            .child(
                self.number(self.cpu)
                    .child(row.cpu.map(cpu_text).unwrap_or_else(|| "—".into())),
            )
            .child(self.number(self.memory).child(memory_text(row.bytes)))
            .when(self.trend, |el| {
                el.child(div().w(px(115.)).pl(px(20.)).child(sparkline_at_height(
                    row.trend.iter().copied(),
                    row.trend.iter().copied().fold(1., f64::max),
                    p.accent,
                    16.,
                )))
            })
            .into_any_element()
    }
}

impl Render for ResourceDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.source.read(cx).resource_palette(window);
        let viewport = window.viewport_size();
        let narrow = viewport.width < px(520.);
        let compact = viewport.height < px(490.);
        let cols = Columns {
            pid: !narrow,
            trend: viewport.width >= px(670.),
            cpu: if narrow { 62. } else { 90. },
            memory: if narrow { 80. } else { 105. },
            inset: if narrow { 12. } else { 20. },
        };
        let report = self.report.clone();
        let search = self.search.read(cx).value().to_string();
        let filtering = !search.trim().is_empty();
        let visible = report.visible(
            &search,
            self.grouped,
            &self.expanded,
            self.sort,
            self.descending,
        );
        let (state, color) = if self.paused {
            ("Paused", p.warn())
        } else if self.revision.1.is_some() {
            ("Unavailable", p.err())
        } else if self.revision.0 == 0 {
            ("Waiting", p.muted)
        } else {
            ("Live", p.ok())
        };
        let header = cols
            .row()
            .h(px(52.))
            .flex_shrink_0()
            .when(!narrow, |el| {
                el.child(
                    Icon::new(IconName::Activity)
                        .with_size(px(18.))
                        .text_color(rgb(p.accent)),
                )
            })
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Resource usage"),
            )
            .child(div().ml_auto().size(px(7.)).rounded_full().bg(rgb(color)))
            .when(!narrow, |el| {
                el.child(div().mr(px(5.)).text_color(rgb(p.muted)).child(state))
            })
            .child(
                Button::new("pause-resources")
                    .ghost()
                    .small()
                    .label(if self.paused { "Resume" } else { "Pause" })
                    .tooltip(if self.paused {
                        "Show the latest sample"
                    } else {
                        "Freeze this view for inspection"
                    })
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.paused = !view.paused;
                        if view.paused {
                            cx.notify();
                        } else {
                            view.refresh(cx);
                        }
                    })),
            )
            .child(
                Button::new("close-resources")
                    .ghost()
                    .small()
                    .icon(IconName::X)
                    .accessibility_label("Close resource usage")
                    .tooltip("Close (Esc)")
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            );
        let totals = cols
            .row()
            .flex_shrink_0()
            .gap(px(20.))
            .pt(px(5.))
            .pb(px(15.))
            .child(summary(Sort::Cpu, &report, p, compact, narrow))
            .child(
                div()
                    .w(gpui_kit::px(1.))
                    .h(px(if compact { 40. } else { 100. }))
                    .bg(rgb(p.line)),
            )
            .child(summary(Sort::Memory, &report, p, compact, narrow));
        let count = if filtering {
            format!("{} of {}", visible.len(), report.count)
        } else {
            report.count.to_string()
        };
        let toolbar = cols
            .row()
            .flex_shrink_0()
            .h(px(54.))
            .gap(px(10.))
            .border_t_1()
            .border_color(rgb(p.line))
            .when(!narrow, |el| {
                el.child(div().font_weight(FontWeight::SEMIBOLD).child("Processes"))
                    .child(div().text_color(rgb(p.muted)).child(count))
            })
            .child(
                div()
                    .ml_auto()
                    .flex_1()
                    .min_w_0()
                    .when(!narrow, |el| el.max_w(px(235.)))
                    .child(
                        Input::new(&self.search)
                            .small()
                            .cleanable(true)
                            .prefix(Icon::new(IconName::Search).with_size(px(14.))),
                    ),
            )
            .when(report.rows.len() > report.count, |el| {
                el.child(
                    Button::new("resource-grouping")
                        .small()
                        .ghost()
                        .disabled(filtering)
                        .label(if self.grouped {
                            "Show all"
                        } else if narrow {
                            "Group"
                        } else {
                            "Group by agent"
                        })
                        .tooltip(if self.grouped {
                            "List processes individually"
                        } else {
                            "Group server and agent processes"
                        })
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.grouped = !view.grouped;
                            view.reset_scroll(cx);
                        })),
                )
            });
        let columns = cols
            .row()
            .flex_shrink_0()
            .h(px(30.))
            .text_color(rgb(p.muted))
            .bg(rgb(p.fill(0)))
            .child(div().flex_1().child("Name"))
            .when(cols.pid, |el| {
                el.child(div().w(px(65.)).text_right().child("PID"))
            })
            .child(self.sort_button(Sort::Cpu, "CPU", cols.cpu, p, cx))
            .child(self.sort_button(Sort::Memory, "Memory", cols.memory, p, cx))
            .when(cols.trend, |el| {
                el.child(div().w(px(115.)).text_right().child("Recent CPU"))
            });
        let stamp = chrono::DateTime::from_timestamp_millis(self.revision.0)
            .map(|t| {
                t.with_timezone(&chrono::Local)
                    .format("%H:%M:%S")
                    .to_string()
            })
            .unwrap_or_default();
        let footer = cols
            .row()
            .flex_shrink_0()
            .h(px(36.))
            .border_t_1()
            .border_color(rgb(p.line))
            .text_size(px(11.))
            .text_color(rgb(p.muted))
            .when(report.seconds > 0, |el| {
                el.child(format!("Last {}s", report.seconds))
            })
            .when(!narrow, |el| {
                el.child(format!(
                    "·  100% CPU = all {} logical cores",
                    cpu_capacity()
                ))
            })
            .when(self.revision.0 != 0, |el| {
                el.child(div().ml_auto().child(format!("Updated {stamp}")))
            });
        let view = cx.weak_entity();
        let expanded = self.expanded.clone();
        let body = if visible.is_empty() {
            let message = if filtering {
                "No matching processes"
            } else if self.revision.1.is_some() {
                "Resource data unavailable"
            } else if self.revision.0 == 0 {
                "Waiting for the first sample…"
            } else {
                "No processes reported"
            };
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(p.muted))
                .child(message)
                .into_any_element()
        } else {
            uniform_list("resource-processes", visible.len(), move |range, _, _| {
                range
                    .map(|pos| {
                        let (i, depth) = visible[pos];
                        let row = &report.rows[i];
                        cols.process(row, depth, expanded.contains(&row.key), p, view.clone())
                    })
                    .collect::<Vec<_>>()
            })
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .w_full()
            .into_any_element()
        };
        div()
            .id("resource-usage-dialog")
            .aria_label("Resource usage")
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .text_color(rgb(p.ink))
            .text_size(px(12.))
            .overflow_hidden()
            .child(header)
            .when_some(self.revision.1.clone(), |el, error| {
                el.child(
                    div()
                        .px(px(cols.inset))
                        .text_color(rgb(p.err()))
                        .truncate()
                        .child(error),
                )
            })
            .when(viewport.height >= px(345.), |el| el.child(totals))
            .child(toolbar)
            .child(columns)
            .child(body)
            .when(viewport.height >= px(400.), |el| el.child(footer))
    }
}
