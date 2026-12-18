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
                // Consume deep links once so manual switches keep their selection.
                let target = self.window.native_settings.as_mut().and_then(|state| state.search_target.take());
                if let Some(editor) = &self.window.agent_editor {
                    match target {
                        Some("SSH hosts") => editor.update(cx, |editor, cx| editor.show_hosts(cx)),
                        Some("Agents & hosts") => editor.update(cx, |editor, cx| editor.show_agents(cx)),
                        _ => {}
                    }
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
        if category == "approvals" {
            let tools = settings_general::render_tool_approvals(self, cx, palette);
            body = settings_design::columns(body, tools).into_any_element();
        }
        if category == "providers" {
            let catalog = self.render_model_catalog_content(palette, cx);
            body = settings_design::columns(body, catalog).into_any_element();
        }
        if category == "collaboration" {
            let boards = settings_general::render_boards(self, cx, palette);
            body = settings_design::columns(body, boards).into_any_element();
        }
        if matches!(category.as_str(), "providers" | "accounts" | "collaboration") {
            body = div().w_full().min_w_0().flex().flex_col().gap(design::ui_scaled_px(16.))
                .child(div().flex().items_center().justify_between().flex_wrap().gap(design::ui_scaled_px(8.))
                    .child(settings_hint("Change these assignments in Agents & hosts.", palette))
                    .child(settings_design::button("preferences-open-agents").compact().label("Configure agents")
                        .on_click(cx.workspace_listener(|view, _, _, cx| {
                            if let Some(state) = &mut view.window.native_settings {
                                state.select_category("agents");
                                state.search_target = Some("Agents & hosts");
                            }
                            cx.notify();
                        }))))
                .child(body).into_any_element();
        }
        let status = if self.preferences_busy {
            "Saving…"
        } else if self.window.busy {
            "Saving…"
        } else if self.window.native_settings.as_ref().is_some_and(|state|
            state.saved_feedback.as_ref().is_some_and(|(saved_category, at)| saved_category == &category && at.elapsed() < std::time::Duration::from_millis(1200))) {
            "Saved"
        } else {
            ""
        };
        self.preferences_frame(body, palette, status, window, cx)
    }

}
