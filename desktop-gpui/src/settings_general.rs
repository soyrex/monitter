//! Profile, keyboard, conversation and board controls, including GUI-local presentation choices.
use super::*;
use crate::settings::settings_design as ui;
use crate::workspace_windows::DesktopContextExt as _;


fn stack() -> Div { ui::stack() }

fn toggle(
    desktop: &Desktop,
    cx: &mut Context<Desktop>,
    palette: Palette,
    label: &str,
    detail: &str,
    key: &'static str,
    enabled: bool,
) -> Div {
    settings_toggle(label, detail, enabled, palette).child(
        ui::switch(SharedString::from(format!("settings-{key}")))
            .checked(enabled)
            .disabled(desktop.busy)
            .accessibility_label(label.to_owned())
            .on_change(cx.listener(move |view, enabled, _, cx| {
                view.patch_settings(json!({(key):*enabled}), cx);
            })),
    )
}

fn choices(
    desktop: &Desktop,
    cx: &mut Context<Desktop>,
    palette: Palette,
    key: &'static str,
    label: &'static str,
    current: &str,
    options: &[(&'static str, &'static str)],
) -> gpui_kit::Stateful<Div> {
    ui::segment_track(palette)
        .id(SharedString::from(format!("settings-segmented-{key}")))
        .role(Role::RadioGroup)
        .aria_label(label)
        .children(options.iter().map(|(value, text)| {
            let value = *value;
            ui::segment(SharedString::from(format!("settings-{key}-{value}")), *text, current == value, palette)
                .disabled(desktop.busy)
                .on_click(
                    cx.listener(move |view, _, _, cx| {
                        view.patch_settings(json!({(key):value}), cx)
                    }),
                )
        }))
}

fn send_with_enter(desktop: &Desktop, cx: &mut Context<Desktop>, palette: Palette) -> Div {
    let enabled = desktop.snapshot["settings"]["sendWithEnter"] == true;
    let hint = if enabled {
        "Enter sends. Shift+Enter adds a new line."
    } else if cfg!(target_os = "macos") {
        "Enter adds a new line. ⌘ Enter sends."
    } else {
        "Enter adds a new line. Ctrl+Enter sends."
    };
    toggle(desktop, cx, palette, "Enter to send", hint, "sendWithEnter", enabled)
}

fn mouse_focus(desktop: &Desktop, cx: &mut Context<Desktop>, palette: Palette) -> Div {
    toggle(desktop, cx, palette, "Focus follows mouse", "Activate a pane when the pointer enters it.",
        "focusFollowsMouse", desktop.snapshot["settings"]["focusFollowsMouse"] == true)
}

pub(super) fn render_profile(
    desktop: &mut Desktop,
    _window: &mut Window,
    cx: &mut Context<Desktop>,
    palette: Palette,
) -> AnyElement {
    let Some(state) = desktop.native_settings.as_ref() else {
        return settings_hint("Preferences are loading…", palette).into_any_element();
    };
    let profile = SearchCardPresentation::new(desktop)
        .card("Your name", "How agents address you in new chats. Press Enter or leave the field to save.", palette)
        .child(ui::input(&state.user_name, palette).aria_label("Your name").disabled(desktop.busy));
    let quick = ui::card("Quick settings", "Changes apply immediately.", palette)
        .child(send_with_enter(desktop, cx, palette))
        .child(ui::divider(palette))
        .child(mouse_focus(desktop, cx, palette));
    let mut links = ui::card("Shortcuts", "", palette).gap(px(6.));
    for (category, target, title) in [
        ("appearance", "Appearance mode", "Change light or dark mode"),
        ("interface", "Interface scale", "Resize the interface"),
        ("typography", "Font size", "Adjust fonts and text size"),
        ("behaviour", "Keyboard shortcuts", "Choose keyboard shortcuts"),
        ("agents", "Agents & hosts", "Set up an agent or SSH host"),
        ("security", "Session lock", "Manage your lock PIN"),
    ] {
        let destination = settings_navigation::category(category);
        links = links.child(
            ui::button(SharedString::from(format!("preferences-jump-{category}")))
                .ghost().w_full().justify_start().py(px(9.)).px(px(6.))
                .accessibility_label(title)
                .child(div().w_full().min_w_0().flex().gap(px(12.)).items_center()
                    .debug_selector(move || format!("preferences-jump-{category}"))
                    .child(gpui_kit::component::Icon::new(destination.icon.clone()).size(px(17.)))
                    .child(div().flex_1().min_w_0().text_size(ui::body()).whitespace_normal().child(title))
                    .child(gpui_kit::component::Icon::new(gpui_kit::assets::IconName::ChevronRight).size(px(14.))))
                .on_click(cx.workspace_listener(move |view, _, window, cx| {
                    view.open_setting(category, target, window, cx);
                })),
        );
    }
    ui::columns(stack().child(profile).child(quick), links).into_any_element()
}

pub(super) fn render_security(
    desktop: &mut Desktop,
    window: &mut Window,
    cx: &mut Context<Desktop>,
    palette: Palette,
) -> AnyElement {
    if desktop.current_workspace_window != *desktop.workspace_window_assignments.primary_window_id() {
        return stack().child(settings_card("Session lock", "Manage the shared session lock in the main window.", palette)
            .child(ui::button("session-lock-main-window").label("Open in Main Window")
                .on_click(cx.workspace_listener(|desktop, _, window, cx| {
                    desktop.close_preferences(window, cx);
                    let Some(handle)=desktop.window_hosts.get(desktop.workspace_window_assignments.primary_window_id()).map(|host|host.handle) else{return;};
                    let weak=cx.weak_entity();
                    cx.defer(move|cx| {let _=handle.update(cx,|_,window,cx| {let _=weak.update(cx,|desktop,cx| {
                        desktop.with_workspace_window(window,cx,|desktop,window,cx| {
                            desktop.show_preferences(window,cx);
                            if desktop.window.native_settings.is_none() {
                                desktop.window.native_settings=Some(crate::settings::NativeSettings::new(&desktop.snapshot["settings"],window,cx));
                            }
                            if let Some(settings)=&mut desktop.window.native_settings {settings.select_security();}
                            window.activate_window();cx.notify();
                        });
                    });});});
                })))).into_any_element();
    }
    let lock = desktop.session_lock.update(cx, |lock, cx| {
        lock.set_palette(palette);
        lock.render_settings(window, cx)
    });
    stack().child(lock).into_any_element()
}

// Keep the former entry point available while the parent migrates category routing.
pub(super) fn render_general(
    desktop: &mut Desktop,
    window: &mut Window,
    cx: &mut Context<Desktop>,
    palette: Palette,
) -> AnyElement {
    render_profile(desktop, window, cx, palette)
}

pub(super) fn render_behavior(
    desktop: &mut Desktop,
    cx: &mut Context<Desktop>,
    palette: Palette,
) -> AnyElement {
    let presentation = SearchCardPresentation::new(desktop);
    let settings_card = |title: &str, description: &str, palette: Palette| presentation.card(title, description, palette);
    let settings = desktop.snapshot["settings"].clone();
    let shortcut = field(&settings, "shortcutMode");
    let shortcut = if shortcut.is_empty() {
        "standard"
    } else {
        &shortcut
    };
    let keyboard = settings_card("Keyboard shortcuts", "Choose how workspace commands and pane navigation behave.", palette)
        .child(ui::row("Pane navigation shortcuts", "", palette).flex_wrap()
            .child(choices(desktop, cx, palette, "shortcutMode", "Pane navigation shortcuts", shortcut,
                &[("standard", "Standard"), ("vim", "Standard + Vim alternates")])))
        .child(settings_hint(if cfg!(target_os = "macos") { "Use Command (⌘) and Option (⌥) on macOS." } else if cfg!(target_os = "linux") { "On Omarchy, Super follows macOS Command and Alt follows Option when the Monitter shortcut router is installed. Existing Ctrl shortcuts remain available." } else { "Use Ctrl and Alt on this platform." }, palette))
        .children({
            let command = if cfg!(target_os = "macos") { "⌘" } else if cfg!(target_os = "linux") { "Super" } else { "Ctrl" };
            let option = if cfg!(target_os = "macos") { "⌥" } else { "Alt" };
            let mut rows = vec![
                (if cfg!(target_os = "macos") { "⌘+Ctrl+arrow".to_owned() } else { "Super+Ctrl+arrow".to_owned() }, "Move the focused pane"),
                (if cfg!(target_os = "macos") { "⌘+Ctrl+F / ⌘+Enter".to_owned() } else { "Super+Ctrl+F / Super+Enter (also Ctrl+Enter)".to_owned() }, "Toggle fullscreen"),
                (format!("{command}+1–9"), "Select workspace by tab position"),
                (format!("{command}+Shift+arrow / {command}+[ / {command}+]"), "Previous / next workspace"),
                (format!("{command}+{option}+Up / Down"), "Focus the pane above or below"),
            ];
            if cfg!(target_os = "linux") {
                rows.insert(0, ("Super+arrows".to_owned(), "Focus the adjacent pane in any direction"));
                rows.insert(1, ("Ctrl+Up / Ctrl+Down".to_owned(), "Zoom pane / restore layout"));
            }
            if shortcut == "vim" {
                rows.insert(0, ("Ctrl+W, then arrow or h/j/k/l".to_owned(), "Focus any Monitter pane"));
                rows.insert(1, ("Ctrl+W, then s / v".to_owned(), "Split the current pane"));
            }
            rows.insert(0, (format!("{command}+W"), "Close the current tab"));
            rows.into_iter().map(|(keys, action)| div().w_full().min_w_0().flex().items_center()
                .flex_wrap().justify_between().gap(px(8.))
                .child(div().flex_1().flex_basis(px(190.)).min_w_0().whitespace_normal()
                    .text_size(ui::font(13.)).child(action))
                .child(div().max_w_full().whitespace_normal().px(px(8.)).py(px(4.))
                    .text_size(ui::caption()).font_weight(FontWeight::MEDIUM)
                    .rounded(ui::control_radius(palette)).border_1().border_color(rgb(palette.hairline(1)))
                    .bg(design::surface_color(palette.fill(0))).child(keys)))
        })
        .child(settings_hint("Vim alternates reserve Ctrl+W as a pane-command prefix across the workspace. Native Neovim keeps Ctrl+W for editing in insert, command-line and terminal modes. Standard shortcuts remain available.", palette));
    let focus = settings_card(
        "Workspace focus",
        "Set how split panes respond as you move through them.",
        palette,
    )
    .child(mouse_focus(desktop, cx, palette));

    ui::columns(keyboard, focus).into_any_element()
}

pub(super) fn render_conversation(
    desktop: &mut Desktop,
    cx: &mut Context<Desktop>,
    palette: Palette,
) -> AnyElement {
    let presentation = SearchCardPresentation::new(desktop);
    let settings_card = |title: &str, description: &str, palette: Palette| presentation.card(title, description, palette);
    let settings = desktop.snapshot["settings"].clone();
    let mut activity = settings_card(
        "Conversation activity",
        "Choose what appears alongside replies.",
        palette,
    );
    for (label, detail, key, enabled) in [
        (
            "Show tool activity",
            "View the tools an agent uses during a reply.",
            "showToolActivity",
            settings["showToolActivity"].as_bool().unwrap_or(true),
        ),
        (
            "Compress tool calls",
            "Combine calls of the same kind across thinking time within each turn. Open the summary to see every call.",
            "compressToolCalls",
            settings["compressToolCalls"] == true,
        ),
        (
            "Tint my messages",
            "Use the accent colour for your message bubbles.",
            "tintUserMessages",
            settings["tintUserMessages"] == true,
        ),
        (
            "Show reasoning summaries",
            "Show summaries when the agent provides them.",
            "showReasoningSummaries",
            settings["showReasoningSummaries"].as_bool().unwrap_or(true),
        ),
    ] {
        activity = activity.child(toggle(desktop, cx, palette, label, detail, key, enabled));
    }
    let minimap_enabled = crate::chat::minimap_preference::enabled();
    activity = activity.child(
        settings_toggle(
            "Transcript minimap",
            "Show message notches and previews beside the transcript. Off hides the scrollbar; scrolling still works.",
            minimap_enabled,
            palette,
        ).child(
            ui::switch("settings-transcript-minimap")
                .checked(minimap_enabled)
                .accessibility_label("Transcript minimap")
                .on_change(cx.listener(|_, enabled, _, cx| {
                    crate::chat::minimap_preference::set(*enabled, cx);
                    cx.notify();
                })),
        ),
    );
    if let Some(error) = cx.try_global::<crate::chat::minimap_preference::Selection>()
        .and_then(|selection| selection.error.as_deref()) {
        activity = activity.child(ui::error(error.to_owned(), palette));
    }
    let mut messages = settings_card("Messages", "", palette)
        .child(send_with_enter(desktop, cx, palette));
    messages = messages.child(settings_toggle(
        "Show composer buttons",
        "Show Send and Attach beside the message field. You can always drag files into a chat.",
        !crate::chat::composer_buttons_preference::enabled(), palette,
    ).child(ui::switch("settings-disable-composer-buttons")
        .checked(!crate::chat::composer_buttons_preference::enabled())
        .accessibility_label("Show composer buttons")
        .on_change(cx.listener(|_, enabled: &bool, _, cx| {
            crate::chat::composer_buttons_preference::set(!*enabled, cx);
            cx.refresh_windows();
            cx.notify();
        }))));
    if let Some(error) = cx.try_global::<crate::chat::composer_buttons_preference::Selection>()
        .and_then(|selection| selection.error.as_deref()) {
        messages = messages.child(ui::error(error.to_owned(), palette));
    }
    let composer_autohide = crate::chat::composer_autohide_preference::enabled();
    messages = messages.child(
        settings_toggle(
            "Auto-hide composer",
            "Hide the message field in inactive panes when the draft is empty.",
            composer_autohide,
            palette,
        ).child(
            ui::switch("settings-composer-autohide")
                .checked(composer_autohide)
                .accessibility_label("Auto-hide composer")
                .on_change(cx.listener(|_, enabled, _, cx| {
                    crate::chat::composer_autohide_preference::set(*enabled, cx);
                    cx.notify();
                })),
        ),
    );
    if let Some(error) = cx.try_global::<crate::chat::composer_autohide_preference::Selection>()
        .and_then(|selection| selection.error.as_deref()) {
        messages = messages.child(ui::error(error.to_owned(), palette));
    }
    let voice_engine = field(&settings, "voiceTranscriptionEngine");
    let voice = settings_card("Voice transcription", "Transcripts appear in your draft so you can edit them before sending.", palette)
        .child(ui::row("Transcription engine", "", palette).flex_wrap()
            .child(choices(desktop, cx, palette, "voiceTranscriptionEngine", "Voice transcription engine",
                if voice_engine.is_empty() { "whisper" } else { &voice_engine },
                &[("whisper", "Whisper (local)"), ("apple", "Apple on-device")])))
        .child(settings_hint("Whisper is the default. Apple on-device transcription requires macOS.", palette));
    let busy = settings_card("Busy agents", "When an agent is already working, queue your next message or steer the current turn. Agents without steering support always queue it.", palette)
        .child(choices(desktop, cx, palette, "busyMessageMode", "Messages to busy agents",
            if settings["busyMessageMode"] == "steer" { "steer" } else { "queue" },
            &[("queue", "Queue for next turn"), ("steer", "Steer current turn")]));
    let active_chat = desktop.window.selected.as_deref().and_then(|id| {
        settings_naming_target(&desktop.snapshot, id)
    });
    let manual_description = active_chat.as_ref().map_or_else(
        || "Select a chat pane before opening Settings.".to_owned(),
        |(_, title)| format!("Generate a title for “{title}” from its recent messages using Monitter Admin."),
    );
    let naming = settings_card("Pane naming", "", palette)
        .child(toggle(desktop, cx, palette, "Allow agents to rename their panes",
            "Agents can update their own chat title when the purpose of their work changes. Off leaves all existing titles in place.",
            "allowAgentPaneRenames", settings["allowAgentPaneRenames"] == true))
        .child(ui::row("Auto-name current chat", &manual_description, palette).flex_wrap()
            .child(ui::button("settings-autoname-current-chat").label("Auto-name now")
                .disabled(desktop.busy || active_chat.is_none())
                .on_click(cx.listener(move |view, _, _, cx| {
                    if let Some((id, _)) = &active_chat {
                        if view.window.selected.as_deref() == Some(id.as_str())
                            && settings_naming_target(&view.snapshot, id).is_some()
                        {
                            view.command("autoname", json!({"target":{"taskId":id}}), cx);
                        }
                    }
                }))));
    ui::columns(
        stack().child(messages).child(busy).child(voice).child(naming),
        stack().child(streaming_controls(&presentation, cx, palette)).child(activity),
    )
    .into_any_element()
}

fn settings_naming_target(snapshot: &Value, id: &str) -> Option<(String, String)> {
    let chat = snapshot["tasks"].as_array()?.iter().find(|task| task["id"] == id)?;
    Some((id.to_owned(), field(chat, "title")))
}

pub(super) fn render_boards(
    desktop: &mut Desktop,
    cx: &mut Context<Desktop>,
    palette: Palette,
) -> AnyElement {
    let presentation = SearchCardPresentation::new(desktop);
    let Some(state) = desktop.native_settings.as_ref() else {
        return settings_hint("Preferences are loading…", palette).into_any_element();
    };
    let settings = &desktop.snapshot["settings"];
    let guidance = state.board_guidance.clone();
    let value = guidance.read(cx).value();
    let length = value.chars().count();
    let dirty = state.guidance_changed(settings, cx);
    let boards = presentation.card("Project boards", "Each project can have a private board for agent coordination.", palette)
        .child(toggle(desktop, cx, palette, "Enable project boards",
            "Share recent notes with agents at the start of each turn. Turning boards off keeps your notes.",
            "projectBoardEnabled", settings["projectBoardEnabled"] == true))
        .child(ui::divider(palette))
        .child(ui::field("Default agent guidance",
            "A project can override this text. Leave it blank to use the built-in guidance. This text grants no permissions.",
            ui::textarea(&guidance, palette).aria_label("Default project-board guidance").h(px(150.)).disabled(desktop.busy), palette))
        .child(div().flex().flex_wrap().items_center().justify_between().gap(px(8.))
            .child(if length > 8000 {
                ui::error(format!("Remove {} characters to save.", length - 8000), palette)
            } else {
                ui::hint(format!("{length} / 8000{}", if dirty { " · Unsaved changes" } else { "" }), palette)
            })
            .child(ui::button("reset-board-guidance").ghost().compact().label("Use built-in guidance")
                .disabled(desktop.busy || value.is_empty())
                .on_click(cx.workspace_listener(|view, _, window, cx| {
                    if let Some(state) = &view.native_settings {
                        state.board_guidance.update(cx, |area, cx| area.set_value("", window, cx));
                    }
                }))))
        .when(dirty, |card| card.child(div().flex().justify_end().flex_wrap().gap(px(8.))
            .child(ui::button("discard-board-guidance").label("Discard").disabled(desktop.busy)
                .on_click(cx.workspace_listener(|view, _, window, cx| {
                    let persisted = field(&view.snapshot["settings"], "boardGuidanceText");
                    if let Some(state) = &view.native_settings {
                        state.board_guidance.update(cx, |area, cx| area.set_value(persisted, window, cx));
                    }
                })))
            .child(ui::button("save-board-guidance").primary().label("Save guidance").disabled(desktop.busy || length > 8000)
                .on_click(cx.workspace_listener(|view, _, _, cx| {
                    let Some(state) = &view.native_settings else { return; };
                    let text = state.board_guidance.read(cx).value().to_string();
                    if text.chars().count() > 8000 { return; }
                    view.patch_settings(json!({"boardGuidanceText":if text.trim().is_empty() {Value::Null} else {json!(text)}}), cx);
                })))));
    boards.into_any_element()
}

pub(super) fn render_tool_approvals(
    desktop: &Desktop,
    cx: &mut Context<Desktop>,
    palette: Palette,
) -> AnyElement {
    let approval = desktop.snapshot["settings"].get("autoApproveMonitterMcp").and_then(Value::as_bool);
    let enabled = approval == Some(true);
    SearchCardPresentation::new(desktop)
        .card("Monitter MCP approvals", "Changes take effect the next time the agent process starts.", palette)
        .child(settings_toggle("Automatically approve Monitter tools",
            "Let Codex and Claude use built-in Monitter tools without asking. Host terminal commands and skill installations still require approval.",
            enabled, palette)
            .child(ui::switch("settings-auto-approve-monitter-mcp")
                .checked(enabled)
                .disabled(desktop.busy || approval.is_none())
                .accessibility_label("Automatically approve Monitter tools")
                .on_change(cx.workspace_listener(|view, enabled, _, cx| {
                    view.patch_settings(json!({"autoApproveMonitterMcp":*enabled}), cx);
                }))))
        .when(approval.is_none(), |card| card.child(settings_hint("Update the Monitter backend to change this setting.", palette)))
        .into_any_element()
}

fn streaming_controls(presentation: &SearchCardPresentation, cx: &mut Context<Desktop>, palette: Palette) -> Stateful<Div> {
    let settings_card = |title: &str, description: &str, palette: Palette| presentation.card(title, description, palette);
    use crate::streaming_display::{self, Mode, Options, Selection};
    let selected = streaming_display::current(cx);
    let track = |id: &'static str| ui::segment_track(palette).id(id);
    let mut card = settings_card("Streaming replies",
        "Show replies as they arrive, or reveal text one character at a time with a cursor. Saved on this desktop; existing history appears immediately.", palette)
        .child(ui::row("Display", "", palette).flex_wrap().child(track("streaming-display-track")
            .role(Role::RadioGroup).aria_label("Streaming display")
            .children(Mode::ALL.map(|mode| {
                let active = selected.mode == mode;
                ui::segment(SharedString::from(format!("streaming-display-{}", mode.id())), mode.label(), active, palette)
                    .accessibility_label(format!("Streaming display: {}", mode.label()))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        streaming_display::set(Options { mode, ..streaming_display::current(cx) }, cx); cx.notify();
                    }))
            }))))
        .child(ui::row("Typing speed", "", palette).flex_wrap().child(track("streaming-speed-track")
            .role(Role::RadioGroup).aria_label("Typing speed")
            .children([(120, "Slow"), (600, "Normal"), (1800, "Fast")].map(|(speed, label)| {
                let active = selected.characters_per_second == speed;
                ui::segment(SharedString::from(format!("streaming-speed-{speed}")), label, active, palette)
                    .accessibility_label(format!("Typing speed: {label}"))
                    .disabled(selected.mode != Mode::Typing)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        streaming_display::set(Options { characters_per_second: speed, ..streaming_display::current(cx) }, cx); cx.notify();
                    }))
            }))));
    if let Some(error) = cx
        .try_global::<Selection>()
        .and_then(|selection| selection.error.as_ref())
    {
        card = card.child(ui::error(error.clone(), palette));
    }
    card
}


pub(super) fn render_system_one(
    desktop: &mut Desktop,
    cx: &mut Context<Desktop>,
    palette: Palette,
) -> AnyElement {
    let presentation = SearchCardPresentation::new(desktop);
    let settings = desktop.snapshot["settings"].clone();
    let backend = settings["systemOneBackend"].as_str().unwrap_or("type_safe");
    let routing = settings["systemOneRouting"].as_str().unwrap_or("off");
    ui::columns(
        presentation.card("System One backend", "Default backend for routing, classifications and advisory decisions. Agents can override this choice.", palette)
            .child(ui::row("Backend", "", palette).flex_wrap()
                .child(choices(desktop, cx, palette, "systemOneBackend", "System One backend", backend,
                    &[("type_safe", "TypeSafe"), ("laya", "Local Laya")])))
            .child(settings_hint("TypeSafe uses TYPESAFE_API_KEY from Environment & Secrets. Monitter starts the configured local Laya service on demand when its model is available.", palette)),
        presentation.card("System One routing", "Default routing for new tasks. Agents can inherit this setting or choose their own mode. Existing explicit agent settings are preserved.", palette)
            .child(ui::row("Routing", "", palette).flex_wrap()
                .child(choices(desktop, cx, palette, "systemOneRouting", "System One routing", routing,
                    &[("off", "Off"), ("recommend", "Recommend only"), ("safe_auto", "Safe auto-route")])))
            .child(settings_hint("Routing can recommend models or apply the agent's model tier mappings. It never changes permissions or approvals.", palette)),
    )
    .into_any_element()
}
