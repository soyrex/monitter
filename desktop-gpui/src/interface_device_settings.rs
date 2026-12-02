//! Fixed, owner-IPC interface controls. No script execution or caller paths.
use super::*;
use crate::chat::{composer_buttons_preference, composer_autohide_preference, minimap_preference as transcript_minimap_preference};

fn values() -> Value {
    let blend: serde_json::Map<String, Value> = surface_blend::Area::ALL.into_iter()
        .map(|area| (area.id().into(), json!(surface_blend::current(area).id()))).collect();
    json!({
        "workspaceTabAccent": workspace_tab_theme::enabled(),
        "activePaneBorderOpacity": pane_border_opacity::get(),
        "accentSource": wallpaper_theme::mode().id(),
        "accentStrength": wallpaper_theme::strength(),
        "followOmarchyTheme": omarchy_theme::enabled(),
        "omarchyMode": omarchy_mode::enabled(),
        "motion": native_motion::current().id(),
        "composerButtonsDisabled": composer_buttons_preference::enabled(),
        "composerAutoHide": composer_autohide_preference::enabled(),
        "transcriptMinimap": transcript_minimap_preference::enabled(),
        "surfaceBlend": blend,
        "terminalTheme": terminal_theme::current().id
    })
}

fn save_sync(key: &str, value: &Value) -> Result<(), String> {
    let boolean = || value.as_bool().ok_or_else(|| "Expected a boolean.".to_owned());
    let percent = || value.as_u64().filter(|v| *v <= 100).map(|v| v as u16).ok_or_else(|| "Expected a percentage from 0 to 100.".to_owned());
    match key {
        "workspaceTabAccent" => workspace_tab_theme::set_enabled(boolean()?),
        "activePaneBorderOpacity" => pane_border_opacity::save(percent()?),
        "accentStrength" => wallpaper_theme::set_strength(percent()?),
        "accentSource" => {
            let mode = wallpaper_theme::Mode::ALL.into_iter().find(|mode| Some(mode.id()) == value.as_str()).ok_or("Invalid accent source.")?;
            if mode == wallpaper_theme::Mode::Omarchy && !cfg!(target_os = "linux") { return Err("Omarchy accent source requires Linux.".into()); }
            wallpaper_theme::set_mode(mode)
        }
        "followOmarchyTheme" => {
            if !cfg!(target_os = "linux") { return Err("Following Omarchy requires Linux.".into()); }
            omarchy_theme::set_enabled(boolean()?)
        }
        "omarchyMode" => omarchy_mode::set_enabled(boolean()?),
        "surfaceBlend" => {
            let areas = value.as_object().filter(|areas| areas.len() == 1).ok_or("Specify one surface area.")?;
            let (area, mode) = areas.iter().next().ok_or("Specify one surface area.")?;
            let area = surface_blend::Area::ALL.into_iter().find(|a| a.id() == area).ok_or("Invalid surface area.")?;
            let mode = surface_blend::Mode::ALL.into_iter().find(|m| Some(m.id()) == mode.as_str()).ok_or("Invalid blend mode.")?;
            surface_blend::set(area, mode)
        }
        _ => Err("Unknown synchronous device setting.".into()),
    }
}

fn save(patch: Value, cx: &mut App) -> Task<Result<(), String>> {
    let Some(object) = patch.as_object().filter(|p| p.len() == 1) else {
        return Task::ready(Err("Specify exactly one device setting.".into()));
    };
    let (key, value) = object.iter().next().unwrap();
    match key.as_str() {
        "composerButtonsDisabled" | "composerAutoHide" | "transcriptMinimap" => {
            let Some(value) = value.as_bool() else { return Task::ready(Err("Expected a boolean.".into())); };
            match key.as_str() {
                "composerButtonsDisabled" => composer_buttons_preference::set_confirmed(value, cx),
                "composerAutoHide" => composer_autohide_preference::set_confirmed(value, cx),
                _ => transcript_minimap_preference::set_confirmed(value, cx),
            }
        }
        "motion" => match value.as_str().and_then(native_motion::MotionPreference::parse) {
            Some(mode) => native_motion::set_preference_confirmed(mode, cx),
            None => Task::ready(Err("Invalid motion preference.".into())),
        },
        "terminalTheme" => match value.as_str() {
            Some(id) => terminal_theme::choose_confirmed(id, cx),
            None => Task::ready(Err("Expected a terminal theme ID.".into())),
        },
        _ => {
            let key = key.clone(); let value = value.clone();
            cx.background_executor().spawn(async move { save_sync(&key, &value) })
        }
    }
}

impl Desktop {
    fn capture_custom_theme(&self, name: &str, cx: &App) -> Result<Value, String> {
        let preferences = self.preferences.as_ref().ok_or("Native appearance is not loaded yet.")?;
        let presented = self.capture_presentation()?;
        let appearance = custom_theme_live::effective_appearance(&preferences.data.appearance);
        let mut document = presented.active.clone().unwrap_or_default();
        document.name = name.to_owned();
        let palette = |dark: bool| {
            let mut result = if omarchy_theme::enabled() {
                settings::native_appearance::with_contrast(
                    settings::native_appearance::monarchy_palette(dark, omarchy_theme::current()),
                    appearance.contrast,
                )
            } else if self.native_theme_preset == "reference" {
                let mode = if dark { WindowAppearance::Dark } else { WindowAppearance::Light };
                settings::native_appearance::with_contrast(
                    design::palette_for(&json!({"theme": if dark { "dark" } else { "light" }}), mode, "reference"),
                    appearance.contrast,
                )
            } else {
                let preset = if dark { &appearance.dark_palette } else { &appearance.light_palette };
                let make = |accent: Option<&str>| settings::native_appearance::palette(
                    preset, dark, accent, appearance.contrast, appearance.surface_tint,
                );
                let base = make(appearance.custom_accent.as_deref());
                if wallpaper_theme::mode() == wallpaper_theme::Mode::Omarchy {
                    omarchy_theme::active_border().map(|color| make(Some(&format!("#{color:06x}")))).unwrap_or(base)
                } else if preset == "monitter" && wallpaper_theme::mode().uses_wallpaper() {
                    self.wallpaper_accent.read(cx).accents().map(|accents| {
                        let sampled = if wallpaper_theme::mode() == wallpaper_theme::Mode::Mood { accents.mood } else { accents.highlight };
                        let accent = format!("#{:06x}", wallpaper_theme::mix(base.accent, sampled, wallpaper_theme::strength()));
                        make(Some(&accent))
                    }).unwrap_or(base)
                } else { base }
            };
            // Omarchy's single system palette reports the host's mode even when
            // resolving the other variant. Preserve the requested variant identity.
            result.dark = dark;
            result
        };
        // An active document already contains both complete variants. Copy them
        // verbatim rather than resolving the currently selected system palette.
        if presented.active.is_none() {
            document.light = custom_theme_render::capture_variant(palette(false), cx);
            document.dark = custom_theme_render::capture_variant(palette(true), cx);
        }
        let schema = monitter_lib::custom_themes::schema();
        let visible = custom_theme_live::presentation_snapshot(json!({"settings":self.base_shared_settings()}));
        document.settings.clear();
        if let (Some(keys), Some(settings)) = (schema["properties"]["settings"]["properties"].as_object(), visible["settings"].as_object()) {
            for key in keys.keys() { if let Some(value) = settings.get(key) { document.settings.insert(key.clone(), value.clone()); } }
        }
        document.appearance.clear();
        document.appearance.insert("borderOpacity".into(), json!(appearance.border_opacity));
        document.appearance.insert("interfaceScale".into(), json!(appearance.interface_scale));
        let device = values();
        document.device.clear();
        for key in ["motion", "workspaceTabAccent", "activePaneBorderOpacity", "surfaceBlend"] {
            document.device.insert(key.into(), device[key].clone());
        }
        document.validate()?;
        Ok(json!({"document":document, "revision":presented.revision, "warning":"Inactive syntax colours are approximated, syntax scopes are grouped, and inactive Omarchy colours may differ."}))
    }

    pub(super) fn start_interface_device_settings(&mut self, cx: &mut Context<Self>) {
        if self.interface_device_settings_task.is_some() || cfg!(test) { return; }
        self.interface_device_settings_task = Some(cx.spawn(async move |view, cx| loop {
            cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
            let service = match view.update(cx, |view, _| if view.closing || view.startup_pending { None } else { view.service.clone() }) {
                Ok(Some(service)) => service, Ok(None) => continue, Err(_) => break,
            };
            let reader = service.clone();
            let Ok(pending) = cx.background_executor().spawn(async move { reader.device_preferences_pending() }).await else { continue };
            let Some(requests) = pending.as_array() else { continue };
            for request in requests {
                let Some(id) = request["id"].as_str().map(str::to_owned) else { continue };
                let claimant = service.clone(); let claim_id = id.clone();
                if !cx.background_executor().spawn(async move { claimant.device_preferences_claim(&claim_id) }).await.unwrap_or(false) { continue; }
                let result = if request["operation"] == "theme_capture" {
                    let name = request["patch"]["name"].as_str().or_else(|| request["name"].as_str()).unwrap_or("Captured theme");
                    match view.update(cx, |view, cx| view.capture_custom_theme(name, cx)) {
                        Ok(result) => result,
                        Err(_) => Err("The desktop closed before the theme could be captured.".into()),
                    }
                } else if request["operation"] == "get" {
                    Ok(json!({"domain":"device", "values":values(), "saved":false}))
                } else if request["operation"] == "update" {
                    match view.update(cx, |_, cx| save(request["patch"].clone(), cx)) {
                        Ok(task) => task.await.map(|()| json!({"domain":"device", "values":values(), "saved":true})),
                        Err(_) => Err("The desktop closed before the setting could be applied.".into()),
                    }
                } else { Err("Unknown interface operation.".into()) };
                // Always repaint: an optimistic setting can have applied in memory
                // even when persistence failed. The error is returned to the agent.
                if request["operation"] == "update" {
                    let _ = view.update(cx, |view, cx| {
                        for state in std::iter::once(&mut view.window).chain(view.parked_window_views.values_mut()).chain(view.workspace_view_cache.values_mut()) {
                            state.applied_style = None;
                            state.applied_window_surface = None;
                        }
                        view.window.applied_window_surface = None;
                        view.invalidate_surface_blends(cx);
                        cx.set_global(terminal_theme::Selection(terminal_theme::current().palette_index));
                        cx.refresh_windows();
                        if let Some(handle) = view.active_workspace_window(cx).or_else(|| view.primary_workspace_window()) {
                            let weak = cx.weak_entity();
                            cx.defer(move |cx| { let _ = handle.update(cx, |_, window, cx| {
                                let _ = weak.update(cx, |desktop, cx| desktop.with_workspace_window(window, cx, |desktop, window, cx| {
                                    desktop.apply_native_theme(window, cx);
                                    desktop.refresh_wallpaper(window, cx);
                                }));
                            }); });
                        }
                    });
                }
                let reporter = service.clone();
                let _ = cx.background_executor().spawn(async move {
                    match result {
                        Ok(value) => reporter.device_preferences_complete(&id, Some(value), None),
                        Err(error) => reporter.device_preferences_complete(&id, None, Some(error)),
                    }
                }).await;
            }
        }));
    }
}
