//! Shared chrome for Preferences in the modal and the legacy Settings route.
use super::settings_design as ui;
use super::*;
use gpui_kit::{
    assets::IconName,
    component::{
        Icon,
        scroll::{Scrollbar, ScrollbarMode},
    },
};

fn icon(name: IconName, color: u32) -> Div {
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .size(px(18.))
        .text_color(rgb(color))
        .child(Icon::new(name).size(px(16.)))
}

fn navigation_width(available: Pixels) -> (Pixels, bool) {
    // Don't sacrifice the form to a column of wrapped category labels.
    let width = px(232.).max(ui::font(13.) * 17.);
    if available < width + px(508.) {
        (px(56.), true)
    } else {
        (width, false)
    }
}

impl Desktop {
    pub(crate) fn focus_preferences_search(
        &self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = &event.keystroke;
        let find = if cfg!(target_os = "macos") {
            key.modifiers.platform
        } else {
            key.modifiers.control
        };
        if !find
            || key.modifiers.alt
            || key.modifiers.shift
            || key.key != "f"
            || window.has_active_dialog(cx)
        {
            return false;
        }
        let Some(state) = self.window.native_settings.as_ref() else {
            return false;
        };
        window.focus(&state.search.read(cx).focus_handle(cx), cx);
        cx.stop_propagation();
        true
    }

    pub(super) fn preferences_frame(
        &self,
        body: AnyElement,
        palette: Palette,
        status: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = self.window.native_settings.as_ref().unwrap();
        let destination = settings_navigation::category(&state.category);
        let search = &state.search;
        let searching = !search.read(cx).value().trim().is_empty();
        let modal = self.window.preferences_open;
        let width = if modal {
            (window.viewport_size().width * 0.9).min(px(1296.))
        } else {
            window.viewport_size().width
        };
        let (nav_width, compact) = navigation_width(width);
        let narrow = width < px(520.).max(ui::body() * 32.);
        let gutter = if compact { px(14.) } else { px(28.) };
        let content_width = px(
            if matches!(destination.id, "projects" | "agents") && !searching {
                1000.
            } else {
                760.
            },
        );

        let search_field = ui::input(search, palette)
            .cleanable(true)
            .prefix(icon(IconName::Search, palette.muted))
            .aria_label("Search preferences")
            .when(!narrow && !searching, |input| {
                input.suffix(
                    ui::hint(
                        if cfg!(target_os = "macos") {
                            "⌘ F"
                        } else {
                            "Ctrl F"
                        },
                        palette,
                    )
                    .px(px(5.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(rgb(palette.hairline(1))),
                )
            });
        let header = div()
            .debug_selector(|| "preferences-toolbar".into())
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .py(px(12.))
            .px(px(if compact { 12. } else { 20. }))
            .border_b_1()
            .border_color(rgb(palette.hairline(0)))
            .bg(design::surface_color(palette.panel))
            .when(!narrow, |header| {
                header.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .flex_shrink_0()
                        .child(icon(IconName::Settings, ui::secondary(palette)))
                        .child(
                            div()
                                .text_size(ui::font(16.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Preferences"),
                        ),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .max_w(px(400.))
                    .debug_selector(|| "preferences-find".into())
                    .child(search_field),
            )
            .when(modal, |header| {
                header.child(
                    ui::button("close-preferences")
                        .compact()
                        .px(px(14.))
                        .flex_shrink_0()
                        .border_1()
                        .border_color(rgb(palette.hairline(1)))
                        .label("Done")
                        .accessibility_label("Close preferences")
                        .on_click(cx.workspace_listener(|view, _, window, cx| {
                            view.close_preferences(window, cx)
                        })),
                )
            });

        let mut rows = Vec::<AnyElement>::new();
        let mut previous_group = "";
        for item in settings_navigation::CATEGORIES {
            if item.group != previous_group {
                rows.push(
                    div()
                        .flex_shrink_0()
                        .mt(px(if previous_group.is_empty() { 0. } else { 14. }))
                        .when(!compact, |row| {
                            row.px(px(10.))
                                .pb(px(5.))
                                .text_size(ui::caption())
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(ui::secondary(palette)))
                                .child(item.group)
                        })
                        .when(compact && !previous_group.is_empty(), |row| {
                            row.border_t_1()
                                .border_color(rgb(palette.hairline(1)))
                                .pt(px(6.))
                        })
                        .into_any_element(),
                );
                previous_group = item.group;
            }
            let id = item.id;
            let selected = !searching && destination.id == id;
            rows.push(
                ui::button(SharedString::from(format!("settings-category-{id}")))
                    .ghost()
                    .compact()
                    .selected(selected)
                    .toggled(selected)
                    .w_full()
                    .flex_shrink_0()
                    .justify_start()
                    .py(px(5.))
                    .px(px(9.))
                    .rounded(ui::control_radius(palette))
                    .when(selected, |row| row.bg(ui::selection(palette)))
                    .accessibility_label(item.label)
                    .tooltip(format!("{} — {}", item.label, item.description))
                    .child(
                        div()
                            .debug_selector(move || format!("settings-nav-{id}"))
                            .w_full()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .when(compact, |row| row.justify_center())
                            .child(icon(
                                item.icon.clone(),
                                if selected {
                                    palette.tint()
                                } else {
                                    ui::secondary(palette)
                                },
                            ))
                            .when(!compact, |row| {
                                row.child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .whitespace_normal()
                                        .text_size(ui::font(13.))
                                        .text_color(rgb(palette.ink))
                                        .font_weight(if selected {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .child(item.label),
                                )
                            }),
                    )
                    .on_click(cx.workspace_listener(move |view, _, window, cx| {
                        view.clear_preferences_search(window, cx);
                        if let Some(state) = &mut view.window.native_settings {
                            state.select_category(id);
                        }
                        view.window.error = None;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let navigation = div()
            .id("preferences-navigation")
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&state.navigation_scroll)
            .debug_selector(|| "preferences-navigation".into())
            .w(nav_width)
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(2.))
            .py(px(16.))
            .px(px(if compact { 7. } else { 10. }))
            .border_r_1()
            .border_color(rgb(palette.hairline(0)))
            .bg(design::surface_color(palette.fill(0)))
            .children(rows);

        let page_heading = div()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .max_w(content_width)
            .mx_auto()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .min_w_0()
                            .whitespace_normal()
                            .text_size(ui::font(21.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if searching {
                                "Search results"
                            } else {
                                destination.label
                            }),
                    )
                    .when(!status.is_empty(), |row| {
                        row.child(ui::hint(status.to_owned(), palette))
                    }),
            )
            .when(!searching, |heading| {
                heading.child(ui::hint(destination.description, palette).text_size(ui::font(13.)))
            })
            .when(searching && !state.search_results.is_empty(), |heading| {
                heading.child(ui::hint(
                    format!(
                        "{}  ·  ↑ ↓ to select, Enter to open",
                        match state.search_results.len() {
                            1 => "1 match".to_owned(),
                            n => format!("{n} matches"),
                        }
                    ),
                    palette,
                ))
            });
        let page = div()
            .id(SharedString::from(format!(
                "native-preferences-page-scroll-{}",
                destination.id
            )))
            .debug_selector(|| "preferences-page".into())
            .h_full()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(18.))
            .p(gutter)
            .overflow_y_scroll()
            .track_scroll(&state.page_scroll)
            .child(page_heading)
            .when_some(self.window.error.clone(), |page, error| {
                page.child(
                    div()
                        .w_full()
                        .max_w(content_width)
                        .mx_auto()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(ui::error(error, palette).flex_1())
                        .child(
                            ui::button("dismiss-settings-error")
                                .compact()
                                .label("Dismiss")
                                .on_click(cx.workspace_listener(|view, _, _, cx| {
                                    view.window.error = None;
                                    cx.notify();
                                })),
                        ),
                )
            })
            .when_some(
                self.preferences_error
                    .clone()
                    .filter(|_| destination.id == "interface"),
                |page, error| {
                    page.child(
                        div()
                            .w_full()
                            .max_w(content_width)
                            .mx_auto()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                ui::error(format!("Workspace layout: {error}"), palette).flex_1(),
                            )
                            .child(
                                ui::button("dismiss-layout-settings-error")
                                    .compact()
                                    .label("Dismiss")
                                    .on_click(cx.workspace_listener(|view, _, _, cx| {
                                        view.preferences_error = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                },
            )
            .child(if searching {
                self.preferences_results(state, palette, cx)
                    .max_w(content_width)
                    .mx_auto()
                    .into_any_element()
            } else {
                div()
                    .w_full()
                    .min_w_0()
                    .flex_shrink_0()
                    .max_w(content_width)
                    .mx_auto()
                    .child(body)
                    .into_any_element()
            });

        div()
            .id("native-preferences-content")
            .size_full()
            .flex()
            .flex_col()
            .capture_key_down(
                cx.workspace_listener(|view, event: &KeyDownEvent, window, cx| {
                    if !view.window.preferences_open
                        && view.focus_preferences_search(event, window, cx)
                    {
                        return;
                    }
                    let Some(state) = &mut view.window.native_settings else {
                        return;
                    };
                    let focus = state.search.read(cx).focus_handle(cx);
                    let key = &event.keystroke;
                    if window.has_active_dialog(cx) {
                        return;
                    }
                    if !focus.contains_focused(window, cx) {
                        return;
                    }
                    if state.search.update(cx, |input, cx| {
                        input.marked_text_range(window, cx).is_some()
                    }) {
                        return;
                    }
                    let count = state.search_results.len();
                    if count > 0 && matches!(key.key.as_str(), "up" | "down") {
                        state.search_selected = if key.key == "down" {
                            (state.search_selected + 1) % count
                        } else {
                            (state.search_selected + count - 1) % count
                        };
                        state.search_scroll.scroll_to_item(state.search_selected);
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            )
            .bg(design::surface_color(palette.paper))
            .font_family(cx.theme().font_family.clone())
            .text_size(ui::body())
            .text_color(rgb(palette.ink))
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(
                        div()
                            .relative()
                            .w(nav_width)
                            .h_full()
                            .flex_shrink_0()
                            .child(navigation)
                            .child(
                                Scrollbar::vertical(&state.navigation_scroll)
                                    .mode(ScrollbarMode::Hover),
                            ),
                    )
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(page)
                            .child(
                                Scrollbar::vertical(if searching {
                                    &state.search_scroll
                                } else {
                                    &state.page_scroll
                                })
                                .mode(ScrollbarMode::Hover),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn preferences_results(
        &self,
        state: &NativeSettings,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut list = div()
            .id("preferences-search-results")
            .min_h(px(64.))
            .flex_1()
            .w_full()
            .min_w_0()
            .overflow_y_scroll()
            .track_scroll(&state.search_scroll)
            .debug_selector(|| "preferences-search-results".into())
            .flex()
            .flex_col()
            .gap(px(4.));
        if state.search_results.is_empty() {
            return list.child(ui::card(
                "No matching settings",
                "Try a shorter search or browse the categories.",
                palette,
            ));
        }
        for (index, entry) in state.search_results.iter().copied().enumerate() {
            let category = settings_navigation::category(entry.category);
            let selected = index == state.search_selected;
            list = list.child(
                ui::button(SharedString::from(format!(
                    "preferences-search-result-{index}"
                )))
                .ghost()
                .selected(selected)
                .w_full()
                .flex_shrink_0()
                .justify_start()
                .py(px(10.))
                .px(px(12.))
                .rounded(ui::control_radius(palette))
                .when(selected, |row| row.bg(ui::selection(palette)))
                .accessibility_label(format!("{} — {}", entry.label, category.label))
                .child(
                    div()
                        .debug_selector(move || format!("preferences-search-result-{index}"))
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(icon(category.icon.clone(), palette.tint()))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(3.))
                                .child(
                                    div()
                                        .text_size(ui::body())
                                        .text_color(rgb(palette.ink))
                                        .whitespace_normal()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(entry.label),
                                )
                                .child(ui::hint(
                                    format!("{} · {}", category.label, entry.description),
                                    palette,
                                )),
                        )
                        .child(icon(IconName::ChevronRight, palette.muted)),
                )
                .on_click(cx.workspace_listener(move |view, _, window, cx| {
                    if let Some(state) = &mut view.window.native_settings {
                        state.search_selected = index;
                    }
                    view.open_preferences_search_result(window, cx);
                })),
            );
        }
        list
    }
}
