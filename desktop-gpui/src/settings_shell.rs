//! Preferences navigation and content shell, following the Claude design boards.
use super::*;
use crate::workspace_windows::DesktopContextExt as _;

impl Desktop {
    pub(crate) fn render_preferences_content(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.window.native_settings.is_none() {
            self.window.native_settings =
                Some(NativeSettings::new(&self.snapshot["settings"], window, cx));
        }
        let shared_settings = self.snapshot["settings"].clone();
        let settings = self.window.native_settings.as_mut().unwrap();
        settings.sync_shared_appearance(&shared_settings, window, cx);
        settings.sync_device_sliders(window, cx);
        if self.window.native_settings
            .as_ref()
            .is_some_and(|state| state.lan.is_none())
        {
            if let Some(service) = self.service.clone() {
                let lan = cx.new(|cx| lan_settings::LanSettingsPane::new(service, window, cx));
                self.window.native_settings.as_mut().unwrap().lan = Some(lan);
            }
        }
        if self.window.native_settings
            .as_ref()
            .is_some_and(|state| state.services.is_none())
        {
            if let Some(service) = self.service.clone() {
                let snapshot = self.snapshot.as_ref().clone();
                let services = cx.new(|cx| {
                    settings_services::ServicePreferencesPane::new(service, &snapshot, window, cx)
                });
                self.window.native_settings.as_mut().unwrap().services = Some(services);
            }
        }
        if self.window.native_settings
            .as_ref()
            .is_some_and(|state| state.appearance.is_none())
        {
            if let Some(appearance) = self
                .preferences
                .as_ref()
                .map(|preferences| preferences.data.appearance.clone())
            {
                let controls = NativeAppearanceControls::new(&appearance, window, cx);
                let state = self.window.native_settings.as_mut().unwrap();
                for slider in [
                    &controls.contrast,
                    &controls.tint,
                    &controls.border_opacity,
                    &controls.interface_scale,
                ] {
                    state
                        ._slider_subscriptions
                        .push(cx.observe(slider, |_, _, cx| cx.notify()));
                }
                for select in [&controls.light, &controls.dark] {
                    state._slider_subscriptions.push(cx.subscribe_workspace(select, window, |view, _, _: &SelectEvent<Vec<settings_appearance::PaletteChoice>>, _, cx| view.save_native_appearance(cx)));
                }
                state._slider_subscriptions.push(cx.subscribe_workspace(
                    &controls.contrast,
                    window,
                    |view, _, event: &SliderEvent, _, cx| {
                        if let SliderEvent::Release(value) = event {
                            view.save_native_contrast(value.end().round() as u16, cx);
                        }
                    },
                ));
                for slider in [&controls.tint, &controls.border_opacity, &controls.interface_scale] {
                    state._slider_subscriptions.push(cx.subscribe_workspace(slider, window, |view, _, event: &SliderEvent, _, cx| {
                        if matches!(event, SliderEvent::Release(_)) { view.save_native_appearance(cx); } else { cx.notify(); }
                    }));
                }
                state._slider_subscriptions.push(cx.subscribe_workspace(&controls.accent_picker, window, |view, _, event: &ColorPickerEvent, window, cx| {
                    let ColorPickerEvent::Change(Some(color)) = event else { return };
                    let rgba: gpui_kit::Rgba = (*color).into();
                    let hex = format!("#{:06X}", u32::from(rgba) >> 8);
                    if let Some(native) = view.window.native_settings.as_ref().and_then(|s| s.appearance.as_ref()) {
                        native.accent.update(cx, |input, cx| input.set_value(hex, window, cx));
                    }
                    view.save_native_appearance(cx);
                }));
                state._slider_subscriptions.push(cx.subscribe_workspace(&controls.accent, window, |view, input, event: &gpui_kit::component::input::InputEvent, window, cx| {
                    let text=input.read(cx).value().to_string();
                    if let Some(color)=native_appearance::parse_accent(&text) {
                        if let Some(native)=view.window.native_settings.as_ref().and_then(|s|s.appearance.as_ref()) {
                            native.accent_picker.update(cx, |picker,cx| picker.set_value(rgb(color),window,cx));
                        }
                    }
                    if matches!(event,gpui_kit::component::input::InputEvent::Blur | gpui_kit::component::input::InputEvent::PressEnter { .. }) { view.save_native_appearance(cx); }
                }));
                state.appearance = Some(controls);
            }
        }
        let snapshot = self.snapshot.as_ref().clone();
        let revision = self.revision.clone();
        let service_pane = self.window.native_settings
            .as_ref()
            .and_then(|state| state.services.clone());
        let update_service_snapshot = self.window.native_settings
            .as_ref()
            .is_some_and(|state| state.service_revision != revision);
        if update_service_snapshot {
            if let Some(service_pane) = &service_pane {
                service_pane.update(cx, |pane, cx| pane.set_snapshot(&snapshot, cx));
            }
            if let Some(state) = &mut self.window.native_settings {
                state.service_revision = revision;
            }
        }
        let palette = self.apply_native_theme(window, cx);
        SETTINGS_FONT_BITS.store(f32::from(cx.theme().font_size).to_bits(), std::sync::atomic::Ordering::Relaxed);
        let category = self.window.native_settings.as_ref().unwrap().category.clone();
        let destination = settings_navigation::category(&category);
        let title = destination.label;
        // Owner-private history is loaded only when this dedicated category is opened.
        if category == "work-history" && self.window.native_settings.as_ref().is_some_and(|state| state.work_history.is_none()) {
            if let Some(service) = self.service.clone() {
                let pane = cx.new(|cx| settings_work_history::WorkHistoryPane::new(service, window, cx));
                self.window.native_settings.as_mut().unwrap().work_history = Some(pane);
            }
        }
        let mut body = match category.as_str() {
            "general" | "profile" => settings_general::render_profile(self, window, cx, palette),
            "security" => settings_general::render_security(self, window, cx, palette),
            "work-history" => {
                if let Some(pane) = self.window.native_settings.as_ref().and_then(|state| state.work_history.clone()) {
                    let presentation = SearchCardPresentation::new(self);
                    pane.update(cx, |pane, cx| pane.render(palette, window, cx, &presentation))
                } else {
                    div().child("Local Work History service is unavailable.").into_any_element()
                }
            }
            "behaviour" => settings_general::render_behavior(self, cx, palette),
            "conversation" => settings_general::render_conversation(self, cx, palette),
            "system-one" => settings_general::render_system_one(self, cx, palette),
            "appearance" | "interface" | "typography" | "terminal" => {
                settings_appearance::render(self, window, cx, palette, &category)
            }
            "projects" => {
                if self.window.workspace.is_none() {
                    if let Some(service) = self.service.clone() {
                        let preferred_project = self.preferred_project_for_current_pane();
                        self.window.workspace = Some(self.new_workspace_pane(service, preferred_project, window, cx));
                    }
                }
                if let Some(editor) = &self.window.workspace {
                    editor.update(cx, |editor, cx| editor.sync(self.snapshot.clone(), cx));
                    div().w_full().min_w_0().child(editor.clone()).into_any_element()
                } else {
                    div().child("Opening project settings…").into_any_element()
                }
            }
            "agents" => {
                if self.window.agent_editor.is_none() {
                    if let Some(service) = self.service.clone() {
                        self.window.agent_editor = Some(cx.new(|cx| {
                            agents::AgentHostPane::new(
                                service,
                                self.snapshot.as_ref().clone(),
                                window,
                                cx,
                            )
                        }));
                    }
                }
                if let Some(editor) = &self.window.agent_editor {
                    if self.window.agent_editor_revision != self.revision {
                        editor.update(cx, |editor, cx| {
                            editor.set_snapshot(&self.snapshot, window, cx)
                        });
                        self.window.agent_editor_revision = self.revision.clone();
                    }
                    editor.update(cx, |editor, _| editor.set_embedded(true));
                    div()
                        .w_full().min_w_0()
                        .child(editor.clone())
                        .into_any_element()
                } else {
                    div().child("Opening agent settings…").into_any_element()
                }
            }
            "pairing" => self.pairing_host.as_ref()
                .map(|host| {
                    host.update(cx, |host, cx| host.set_palette(palette, cx));
                    host.clone().into_any_element()
                })
                .unwrap_or_else(|| div().child("Pairing host is waiting for the desktop backend.").into_any_element()),
            "lan" => self.window.native_settings
                .as_ref()
                .and_then(|state| state.lan.clone())
                .map(|pane| {
                    pane.update(cx, |pane, cx| pane.set_palette(palette, cx));
                    pane.into_any_element()
                })
                .unwrap_or_else(|| {
                    div()
                        .child("LAN settings are unavailable.")
                        .into_any_element()
                }),
            "accounts" | "providers" | "extensions" | "secrets" | "mail" | "approvals"
            | "collaboration" => {
                if let Some(service_pane) = service_pane {
                    service_pane.update(cx, |pane, cx| {
                        pane.render_section(&category, palette, window, cx)
                    })
                } else {
                    div()
                        .child("Native settings service is unavailable.")
                        .into_any_element()
                }
            }
            _ => div()
                .child("Choose a settings category.")
                .into_any_element(),
        };
        if category == "providers" {
            let catalog = self.render_model_catalog_content(palette, cx);
            body = div()
                .flex()
                .flex_col()
                .gap(px(design::space::SECTION))
                .child(body)
                .child(catalog)
                .into_any_element();
        }
        if category == "collaboration" {
            let boards = settings_general::render_boards(self, cx, palette);
            body = div().w_full().flex().flex_col().gap(design::ui_scaled_px(16.))
                .child(body).child(boards).into_any_element();
        }
        if matches!(category.as_str(), "providers" | "accounts" | "collaboration") {
            body = div().w_full().min_w_0().flex().flex_col().gap(design::ui_scaled_px(16.))
                .child(div().flex().items_center().justify_between().flex_wrap().gap(design::ui_scaled_px(8.))
                    .child(settings_hint("Configure these choices for each agent.", palette))
                    .child(Button::new("preferences-open-agents").compact().label("Configure agents")
                        .on_click(cx.workspace_listener(|view, _, _, cx| {
                            if let Some(state) = &mut view.window.native_settings { state.select_category("agents"); }
                            cx.notify();
                        }))))
                .child(body).into_any_element();
        }
        let state = self.window.native_settings.as_ref().unwrap();
        let search = state.search.clone();
        let query = search.read(cx).value().to_string();
        let searching = !query.trim().is_empty();
        let results = state.search_results.clone();
        let search_selected = state.search_selected;
        let search_target = state.search_target;
        let page_scroll = state.page_scroll.clone();
        let search_scroll = state.search_scroll.clone();
        if searching {
            let mut list = div().id("preferences-search-results").max_h(window.viewport_size().height * 0.55).overflow_y_scroll().track_scroll(&search_scroll).debug_selector(|| "preferences-search-results".into()).flex().flex_col().gap(design::ui_scaled_px(6.));
            if results.is_empty() { list = list.child(settings_hint("No preferences found. Try a setting name or another keyword.", palette)); }
            for (index, entry) in results.iter().enumerate() {
                let entry = *entry;
                list = list.child(Button::new(SharedString::from(format!("preferences-search-result-{index}"))).ghost().selected(index == search_selected)
                    .w_full().h_auto().justify_start().py(design::ui_scaled_px(10.))
                    .accessibility_label(format!("{} — {}", entry.label, settings_navigation::category(entry.category).label))
                    .child(div().debug_selector(move || format!("preferences-search-result-{index}")).min_w_0().flex().flex_col().gap(design::ui_scaled_px(3.))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(entry.label))
                        .child(settings_hint(format!("{} · {}", settings_navigation::category(entry.category).label, entry.description), palette)))
                    .on_click(cx.workspace_listener(move |view, _, window, cx| {
                        if let Some(state) = &mut view.window.native_settings { state.search_selected = index; }
                        view.open_preferences_search_result(window, cx);
                    })));
            }
            body = list.into_any_element();
        }
        // At large interface scales, the icon rail also preserves room for forms.
        let compact = window.viewport_size().width * 0.9 < design::ui_scaled_px(740.);
        let mut rows = Vec::<AnyElement>::new();
        let mut previous_group = "";
        for item in settings_navigation::CATEGORIES {
            if item.group != previous_group {
                rows.push(div().mt(design::ui_scaled_px(if previous_group.is_empty() { 0. } else { 10. }))
                    .when(!compact, |this| this.px(design::ui_scaled_px(9.)).pb(design::ui_scaled_px(6.))
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_size(crate::settings::settings_design::font(11.)).font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(palette.muted)).child(item.group.to_uppercase()))
                    .when(compact && !previous_group.is_empty(), |this| this.border_t_1().border_color(rgb(palette.line)).pt(design::ui_scaled_px(8.)))
                    .into_any_element());
                previous_group = item.group;
            }
            let id = item.id;
            let selected = destination.id == id;
            rows.push(Button::new(SharedString::from(format!("settings-category-{id}"))).ghost()
                .selected(selected)
                .w_full().h_auto().compact().justify_start().py(design::ui_scaled_px(5.)).px(design::ui_scaled_px(8.))
                .rounded(design::ui_scaled_px(8.))
                .border_1().border_color(if selected { rgb(palette.hairline(1)) } else { rgba(0) })
                .bg(if selected { design::surface_color(palette.fill(1)) } else { rgba(0).into() })
                .text_color(rgb(palette.ink))
                .accessibility_label(item.label).tooltip(format!("{} — {}", item.label, item.description))
                .child(div().debug_selector(move || format!("settings-nav-{id}")).w_full().min_w_0().flex().items_center().gap(design::ui_scaled_px(9.))
                    .child(div().flex_shrink_0().size(design::ui_scaled_px(18.)).flex().items_center().justify_center()
                        .text_color(rgb(if selected { palette.accent } else { palette.muted }))
                        .child(gpui_kit::component::Icon::new(item.icon.clone()).size(design::ui_scaled_px(16.))))
                    .when(!compact, |this| this.child(div().flex_1().min_w_0().whitespace_normal()
                        .text_size(settings_text_size(0.86)).font_weight(if selected { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                        .child(item.label))))
                .on_click(cx.workspace_listener(move |view, _, window, cx| {
                    view.clear_preferences_search(window, cx);
                    if let Some(state) = &mut view.window.native_settings { state.select_category(id); state.search_target = None; }
                    view.window.error = None;
                    cx.notify();
                })).into_any_element());
        }
        let navigation = div().id("preferences-navigation").min_h_0().overflow_y_scroll()
            .w(design::ui_scaled_px(if compact { 58. } else { 224. })).flex_shrink_0().h_full()
            .flex().flex_col().gap(design::ui_scaled_px(2.)).py(design::ui_scaled_px(14.)).px(design::ui_scaled_px(if compact { 8. } else { 12. }))
            .border_r_1().border_color(rgb(palette.line)).bg(design::surface_color(palette.paper))
            .children(rows);
        let status = if self.preferences_busy {
            "Saving private preferences…"
        } else if self.window.busy {
            "Saving settings…"
        } else if self.window.native_settings.as_ref().is_some_and(|state|
            state.saved_feedback.as_ref().is_some_and(|(saved_category, at)| saved_category == &category && at.elapsed() < std::time::Duration::from_millis(1200))) {
            "Saved"
        } else {
            ""
        };
        div()
            .id("native-preferences-content")
            .size_full()
            .flex()
            .flex_col()
            .capture_key_down(cx.workspace_listener(|view, event: &KeyDownEvent, window, cx| {
                let Some(state) = &mut view.window.native_settings else { return; };
                if !state.search.read(cx).focus_handle(cx).contains_focused(window, cx) { return; }
                if state.search.update(cx, |input, cx| input.marked_text_range(window, cx).is_some()) { return; }
                let count = state.search_results.len();
                if count > 0 && matches!(event.keystroke.key.as_str(), "up" | "down") {
                    state.search_selected = if event.keystroke.key == "down" { (state.search_selected + 1) % count } else { (state.search_selected + count - 1) % count };
                    state.search_scroll.scroll_to_item(state.search_selected);
                    cx.stop_propagation(); cx.notify();
                }
            }))
            .bg(crate::design::surface_color(palette.paper))
            .font_family(cx.theme().font_family.clone()).text_size(crate::settings::settings_text_size(0.86)).text_color(rgb(palette.ink))
            .child(div().flex_shrink_0().p(design::ui_scaled_px(12.)).border_b_1().border_color(rgb(palette.line))
                .child(crate::settings::settings_design::input(&search, palette).cleanable(true).aria_label("Search preferences")))
            .child(div().flex_1().min_h_0().flex().flex_row().child(navigation)
            .child(
                div()
                    .id(SharedString::from(format!("native-preferences-page-scroll-{}", destination.id)))
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(design::space::SECTION))
                    .p(design::ui_scaled_px(if compact { 16. } else { 28. }))
                    .overflow_y_scroll().track_scroll(&page_scroll)
                    .child(div().w_full().flex_shrink_0().max_w(design::ui_scaled_px(if matches!(destination.id, "projects" | "agents") && !searching { 1000. } else { 760. })).mx_auto().flex().flex_col().gap(design::ui_scaled_px(8.))
                        .child(div().flex().items_center().flex_wrap().justify_between().gap(design::ui_scaled_px(8.))
                            .child(div().text_size(crate::settings::settings_design::font(20.)).font_weight(FontWeight::SEMIBOLD).child(if searching { "Search results" } else { title }))
                            .when(!status.is_empty(), |this| this.child(settings_hint(status, palette))))
                        .child(settings_hint(if searching { "Select a setting to open its category." } else { destination.description }, palette))
                        .when(!searching, |this| this.when_some(search_target, |this, target| this.child(settings_hint(format!("Selected setting: {target}"), palette)))))
                    .child(div().w_full().min_w_0().flex_shrink_0().max_w(design::ui_scaled_px(if matches!(destination.id, "projects" | "agents") && !searching { 1000. } else { 760. })).mx_auto().child(body))
                    .when_some(self.window.error.clone(), |this, error| {
                        this.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(design::space::TIGHT))
                                .child(div().flex_1().text_color(rgb(palette.err())).child(error))
                                .child(
                                    Button::new("dismiss-settings-error")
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
                        if category == "interface" {
                            self.preferences_error.clone()
                        } else {
                            None
                        },
                        |this, error| {
                            this.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(design::space::TIGHT))
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_color(rgb(palette.err()))
                                            .child(format!("Workspace layout: {error}")),
                                    )
                                    .child(
                                        Button::new("dismiss-layout-settings-error")
                                            .compact()
                                            .label("Dismiss")
                                            .on_click(cx.workspace_listener(|view, _, _, cx| {
                                                view.preferences_error = None;
                                                cx.notify();
                                            })),
                                    ),
                            )
                        },
                    ),
            )
            )
            .into_any_element()
    }

}
