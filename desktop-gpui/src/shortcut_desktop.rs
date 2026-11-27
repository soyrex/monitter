//! Native workspace shortcuts.  The global key bindings only name actions;
//! this module routes each action back through the retained Desktop entity so
//! tab, draft, and terminal lifecycle stays owned by the existing surface.
use gpui_kit::component::WindowExt as _;
use gpui_kit::*;

pub(super) fn workspace_shortcuts_blocked(
    dialog_open: bool,
    preferences_open: bool,
    palette_open: bool,
    closing: bool,
    command_bar_open: bool,
    draft_open: bool,
    composing_in_focused_composer: bool,
) -> bool {
    dialog_open
        || preferences_open
        || palette_open
        || closing
        || command_bar_open
        || draft_open
        || composing_in_focused_composer
}

pub(super) fn focused_input_is_composing(focused: bool, has_marked_text: bool) -> bool {
    focused && has_marked_text
}

impl crate::Desktop {
    /// Workspace shortcuts are suspended only while a retained chat composer
    /// currently owns focus and has marked text for an active IME composition.
    pub(super) fn focused_composer_is_composing(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        for pane in self.chat_panes.borrow().values() {
            let composer = pane.read(cx).composer.clone();
            let focused = composer.read(cx).focus_handle(cx).is_focused(window);
            let has_marked_text = focused
                && composer.update(cx, |input, cx| {
                    EntityInputHandler::marked_text_range(input, window, cx).is_some()
                });
            if focused_input_is_composing(focused, has_marked_text) {
                return true;
            }
        }
        false
    }
}

#[derive(gpui_kit::Action, Clone, PartialEq, Default, Debug)]
#[action(namespace = monitter_desktop)]
pub struct OpenTaskDraft;
#[derive(gpui_kit::Action, Clone, PartialEq, Default, Debug)]
#[action(namespace = monitter_desktop)]
pub struct OpenFocusedTerminal;
#[derive(gpui_kit::Action, Clone, PartialEq, Default, Debug)]
#[action(namespace = monitter_desktop)]
pub struct ToggleFocusedDetail;
#[derive(gpui_kit::Action, Clone, PartialEq, Default, Debug)]
#[action(namespace = monitter_desktop)]
pub struct ToggleWorkspaceSidebar;
#[derive(gpui_kit::Action, Clone, PartialEq, Default, Debug)]
#[action(namespace = monitter_desktop)]
pub struct ZoomFocusedPane;
#[derive(gpui_kit::Action, Clone, PartialEq, Default, Debug)]
#[action(namespace = monitter_desktop)]
pub struct RestorePaneLayout;
#[derive(gpui_kit::Action, Clone, PartialEq, Default, Debug)]
#[action(namespace = monitter_desktop)]
pub struct OpenPreferences;
#[derive(gpui_kit::Action, Clone, PartialEq, Default, Debug)]
#[action(namespace = monitter_desktop)]
pub struct OpenSwitcher;
#[derive(gpui_kit::Action, Clone, PartialEq, Default, Debug)]
#[action(namespace = monitter_desktop)]
pub struct OpenCommands;
#[derive(gpui_kit::Action, Clone, PartialEq, Default, Debug)]
#[action(namespace = monitter_desktop)]
pub struct TerminalOpenSwitcher;
#[derive(gpui_kit::Action, Clone, PartialEq, Default, Debug)]
#[action(namespace = monitter_desktop)]
pub struct TerminalOpenCommands;
#[derive(gpui_kit::Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = monitter_desktop, no_json)]
pub struct FocusAdjacentPane {
    pub direction: String,
}
#[cfg(target_os = "linux")]
#[derive(gpui_kit::Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = monitter_desktop, no_json)]
pub struct FocusPaneOrWindow {
    pub direction: String,
}

#[cfg(target_os = "linux")]
fn should_handoff_focus(has_pane: bool, moved: bool, blocked: bool) -> bool {
    has_pane && !moved && !blocked
}

#[cfg(target_os = "linux")]
fn handoff_focus(direction: &str) -> Result<(), String> {
    // Only these fixed dispatcher expressions are accepted. The PID is generated
    // locally and the guard runs in Hyprland alongside the focus operation.
    let dispatch = match direction {
        "left" => "hl.dispatch(hl.dsp.focus({direction='l'}))",
        "right" => "hl.dispatch(hl.dsp.focus({direction='r'}))",
        "up" => "hl.dispatch(hl.dsp.focus({direction='u'}))",
        "down" => "hl.dispatch(hl.dsp.focus({direction='d'}))",
        _ => return Err("Invalid window focus direction".into()),
    };
    let expression = format!(
        "local w=hl.get_active_window(); if w and w.pid == {} then {} end",
        std::process::id(), dispatch,
    );
    let output = std::process::Command::new("hyprctl")
        .args(["eval", &expression])
        .output()
        .map_err(|error| format!("Could not run hyprctl: {error}"))?;
    if !output.status.success() {
        return Err(format!("hyprctl failed ({}): {}", output.status, String::from_utf8_lossy(&output.stderr).trim()));
    }
    Ok(())
}

#[derive(gpui_kit::Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = monitter_desktop, no_json)]
pub struct MoveFocusedTab {
    pub direction: String,
}
#[derive(gpui_kit::Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = monitter_desktop, no_json)]
pub struct SwitchNamedWorkspace {
    pub direction: i8,
}

#[derive(gpui_kit::Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = monitter_desktop, no_json)]
pub struct SelectNamedWorkspace {
    pub index: usize,
}

/// Installed after gpui-kit so these global actions win over input selection.
pub(super) fn pane_and_workspace_bindings() -> Vec<KeyBinding> {
    let mut bindings = Vec::new();
    for direction in ["left", "right", "up", "down"] {
        bindings.extend(crate::platform_keys::with_super(
            &format!("cmd-ctrl-{direction}"),
            MoveFocusedTab {
                direction: direction.into(),
            },
            None,
        ));
    }
    for (key, direction) in [
        ("cmd-shift-left", -1),
        ("cmd-shift-up", -1),
        ("cmd-[", -1),
        ("cmd-shift-right", 1),
        ("cmd-shift-down", 1),
        ("cmd-]", 1),
    ] {
        bindings.extend(crate::platform_keys::with_super(
            key,
            SwitchNamedWorkspace { direction },
            None,
        ));
    }
    for index in 1..=9 {
        bindings.extend(crate::platform_keys::with_super(
            &format!("cmd-{index}"),
            SelectNamedWorkspace { index },
            None,
        ));
    }
    bindings.extend([
        crate::platform_keys::with_super("cmd-ctrl-f", crate::native_menu::Fullscreen, None),
        crate::platform_keys::with_super("cmd-enter", crate::native_menu::Fullscreen, None),
    ].into_iter().flatten());
    // On Omarchy, plain Super+arrows mirror compositor focus navigation inside
    // the workspace. Ctrl+Up/Down retain Linux zoom/restore; macOS is unchanged.
    #[cfg(target_os = "linux")]
    for direction in ["left", "right", "up", "down"] {
        bindings.push(KeyBinding::new(
            &format!("cmd-{direction}"),
            FocusPaneOrWindow { direction: direction.into() },
            None,
        ));
    }
    bindings
}

#[derive(gpui_kit::Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = monitter_desktop, no_json)]
pub struct FocusRelativeTab {
    pub direction: i8,
}
#[derive(gpui_kit::Action, Clone, PartialEq, Default, Debug)]
#[action(namespace = monitter_desktop)]
pub struct EqualizeWorkspace;
#[derive(gpui_kit::Action, Clone, PartialEq, Default, Debug)]
#[action(namespace = monitter_desktop)]
pub struct ScaleUp;
#[derive(gpui_kit::Action, Clone, PartialEq, Default, Debug)]
#[action(namespace = monitter_desktop)]
pub struct ScaleDown;
#[derive(gpui_kit::Action, Clone, PartialEq, Default, Debug)]
#[action(namespace = monitter_desktop)]
pub struct ScaleReset;
#[derive(gpui_kit::Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = monitter_desktop, no_json)]
pub struct VimFocusDirection {
    pub direction: String,
}
#[derive(gpui_kit::Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = monitter_desktop, no_json)]
pub struct VimWorkspaceShortcut {
    pub operation: String,
}

#[derive(Clone)]
pub struct DesktopShortcuts {
    weak: WeakEntity<crate::Desktop>,
}

impl DesktopShortcuts {
    pub fn new(weak: WeakEntity<crate::Desktop>) -> Self {
        Self { weak }
    }

    fn dispatch(
        &self,
        window_handle: &AnyWindowHandle,
        cx: &mut App,
        action: impl FnOnce(&mut crate::Desktop, &mut Window, &mut Context<crate::Desktop>) + 'static,
    ) {
        let weak = self.weak.clone();
        let handle = self
            .weak
            .read_with(cx, |desktop, cx| desktop.active_workspace_window(cx))
            .ok()
            .flatten()
            .unwrap_or_else(|| window_handle.clone());
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_root, window, cx| {
                let _ = weak.update(cx, |desktop, cx| {
                    desktop.with_workspace_window(window, cx, |desktop, window, cx| {
                        // Global actions can dispatch without an interactive root.
                        // Wait for authoritative workspace reconciliation first.
                        if desktop.startup_pending {
                            return;
                        }
                        // A sheet/preferences dialog owns its keyboard. In particular,
                        // don't let workspace shortcuts mutate the hidden dock below it.
                        if workspace_shortcuts_blocked(
                            window.has_active_dialog(cx),
                            desktop.preferences_open || crate::session_lock::locked(cx),
                            desktop
                                .palette
                                .as_ref()
                                .is_some_and(|palette| palette.read(cx).is_open()),
                            desktop.closing,
                            crate::vim_command::bar_for(window, cx)
                                .is_some_and(|bar| bar.read(cx).is_open()),
                            desktop.draft_creation_open,
                            desktop.focused_composer_is_composing(window, cx),
                        ) {
                            return;
                        }
                        action(desktop, window, cx);
                        cx.notify();
                    });
                });
            });
        });
    }
}

pub fn install(window_handle: AnyWindowHandle, shortcuts: DesktopShortcuts, cx: &mut App) {
    cx.on_action({
        let shortcuts = shortcuts.clone();
        move |_: &OpenTaskDraft, cx| {
            shortcuts.dispatch(&window_handle, cx, |desktop, window, cx| {
                desktop.open_chat_draft(None, window, cx);
            });
        }
    });
    cx.on_action({
        let shortcuts = shortcuts.clone();
        move |_: &OpenFocusedTerminal, cx| {
            shortcuts.dispatch(&window_handle, cx, |desktop, window, cx| {
                // Shift+Cmd+T is specifically the terminal command, even when
                // focus currently belongs to a browser tab. Do not route it
                // through Cmd+T's browser-aware new-tab policy.
                let result = desktop
                    .dock
                    .update(cx, |dock, cx| dock.add_focused_empty_tab(window, cx))
                    .and_then(|id| {
                        desktop.empty_pane_action(
                            &id,
                            crate::empty_pane::EmptyPaneAction::Terminal,
                            window,
                            cx,
                        )
                    });
                if let Err(error) = result {
                    desktop.error = Some(error);
                }
            });
        }
    });
    cx.on_action({
        let shortcuts = shortcuts.clone();
        move |_: &ToggleFocusedDetail, cx| {
            shortcuts.dispatch(&window_handle, cx, |desktop, window, cx| {
                desktop.switch_surface(crate::Sidebar::Subagents, window, cx);
            });
        }
    });
    cx.on_action({
        let shortcuts = shortcuts.clone();
        move |_: &ToggleWorkspaceSidebar, cx| {
            shortcuts.dispatch(&window_handle, cx, |desktop, window, cx| {
                desktop.toggle_sidebar(window, cx);
            });
        }
    });
    cx.on_action({
        let shortcuts = shortcuts.clone();
        move |_: &ZoomFocusedPane, cx| {
            shortcuts.dispatch(&window_handle, cx, |desktop, window, cx| {
                let group = desktop.dock.read(cx).focused_group_node(window, cx);
                if let Some(group) = group {
                    let area = desktop.dock.read(cx).area();
                    area.update(cx, |area, cx| {
                        area.set_zoomed_in(group, window, cx);
                    });
                } else {
                    desktop.error = Some("Focus a workspace pane before maximizing it.".into());
                }
            });
        }
    });
    cx.on_action({
        let shortcuts = shortcuts.clone();
        move |_: &RestorePaneLayout, cx| {
            shortcuts.dispatch(&window_handle, cx, |desktop, window, cx| {
                let area = desktop.dock.read(cx).area();
                area.update(cx, |area, cx| area.set_zoomed_out(window, cx));
            });
        }
    });
    cx.on_action({
        let shortcuts = shortcuts.clone();
        move |_: &OpenPreferences, cx| {
            shortcuts.dispatch(&window_handle, cx, |desktop, window, cx| {
                desktop.show_preferences(window, cx);
            });
        }
    });
    cx.on_action({
        let shortcuts = shortcuts.clone();
        move |_: &OpenSwitcher, cx| {
            shortcuts.dispatch(&window_handle, cx, |desktop, window, _cx| {
                desktop.open_palette(crate::command_palette::PaletteMode::Switch, window, _cx);
            });
        }
    });
    cx.on_action({
        let shortcuts = shortcuts.clone();
        move |_: &OpenCommands, cx| {
            shortcuts.dispatch(&window_handle, cx, |desktop, window, _cx| {
                desktop.open_palette(crate::command_palette::PaletteMode::Commands, window, _cx);
            });
        }
    });
    cx.on_action({
        let shortcuts = shortcuts.clone();
        move |_: &TerminalOpenSwitcher, cx| {
            shortcuts.dispatch(&window_handle, cx, |desktop, window, cx| {
                if desktop
                    .dock
                    .read(cx)
                    .focused_pane_id(window, cx)
                    .is_some_and(|id| id.starts_with("terminal:"))
                {
                    desktop.open_palette(crate::command_palette::PaletteMode::Switch, window, cx);
                }
            });
        }
    });
    cx.on_action({
        let shortcuts = shortcuts.clone();
        move |_: &TerminalOpenCommands, cx| {
            shortcuts.dispatch(&window_handle, cx, |desktop, window, cx| {
                if desktop
                    .dock
                    .read(cx)
                    .focused_pane_id(window, cx)
                    .is_some_and(|id| id.starts_with("terminal:"))
                {
                    desktop.open_palette(crate::command_palette::PaletteMode::Commands, window, cx);
                }
            });
        }
    });
    cx.on_action({
        let shortcuts = shortcuts.clone();
        move |action: &FocusAdjacentPane, cx| {
            let direction = action.direction.clone();
            shortcuts.dispatch(&window_handle, cx, move |desktop, window, cx| {
                desktop.dock.update(cx, |dock, cx| {
                    dock.focus_adjacent_pane(&direction, window, cx)
                });
            });
        }
    });
    #[cfg(target_os = "linux")]
    cx.on_action({
        let shortcuts = shortcuts.clone();
        move |action: &FocusPaneOrWindow, cx| {
            let direction = action.direction.clone();
            shortcuts.dispatch(&window_handle, cx, move |desktop, window, cx| {
                let (has_pane, moved) = desktop.dock.update(cx, |dock, cx| {
                    let has_pane = dock.focused_pane_id(window, cx).is_some();
                    let moved = has_pane && dock.focus_adjacent_pane(&direction, window, cx);
                    (has_pane, moved)
                });
                // dispatch() has already rejected dialogs, modals, and IME composition.
                if should_handoff_focus(has_pane, moved, false)
                    && std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
                {
                    let worker = cx.background_executor().spawn(async move { handoff_focus(&direction) });
                    cx.spawn(async move |view, cx| {
                        if let Err(error) = worker.await {
                            let _ = view.update(cx, |desktop, cx| {
                                desktop.error = Some(format!("Could not focus adjacent window: {error}"));
                                cx.notify();
                            });
                        }
                    }).detach();
                }
            });
        }
    });
    cx.on_action({
        let shortcuts = shortcuts.clone();
        move |action: &MoveFocusedTab, cx| {
            let direction = action.direction.clone();
            shortcuts.dispatch(&window_handle, cx, move |desktop, window, cx| {
                desktop.dock.update(cx, |dock, cx| {
                    dock.move_focused_tab(&direction, window, cx);
                });
            });
        }
    });
    cx.on_action({
        let shortcuts = shortcuts.clone();
        move |action: &SelectNamedWorkspace, cx| {
            let index = action.index;
            shortcuts.dispatch(&window_handle, cx, move |desktop, window, cx| {
                desktop.select_named_workspace(index, window, cx);
            });
        }
    });
    cx.on_action({
        let shortcuts = shortcuts.clone();
        move |action: &SwitchNamedWorkspace, cx| {
            let direction = action.direction;
            shortcuts.dispatch(&window_handle, cx, move |desktop, window, cx| {
                desktop.cycle_named_workspace(direction, window, cx);
            });
        }
    });
    cx.on_action({
        let shortcuts = shortcuts.clone();
        move |action: &FocusRelativeTab, cx| {
            let direction = action.direction;
            shortcuts.dispatch(&window_handle, cx, move |desktop, window, cx| {
                desktop.dock.update(cx, |dock, cx| {
                    dock.focus_relative_tab(direction, window, cx);
                });
            });
        }
    });
    cx.on_action({
        let shortcuts = shortcuts.clone();
        move |_: &EqualizeWorkspace, cx| {
            shortcuts.dispatch(&window_handle, cx, |desktop, window, cx| {
                desktop.dock.update(cx, |dock, cx| {
                    dock.equalize_workspace(window, cx);
                });
            });
        }
    });
    cx.on_action({
        let shortcuts = shortcuts.clone();
        move |action: &VimFocusDirection, cx| {
            let direction = action.direction.clone();
            shortcuts.dispatch(&window_handle, cx, move |desktop, window, cx| {
                desktop.dock.update(cx, |dock, cx| {
                    dock.focus_adjacent_pane(&direction, window, cx)
                });
            });
        }
    });
    {
        let shortcuts = shortcuts.clone();
        let scale_shortcuts = shortcuts.clone();
        cx.on_action(move |action: &VimWorkspaceShortcut, cx| {
            let operation = action.operation.clone();
            shortcuts.dispatch(&window_handle, cx, move |desktop, window, cx| {
                let result = match operation.as_str() {
                    "first" | "last" | "next" | "previous" => {
                        desktop.dock.update(cx, |dock, cx| {
                            dock.focus_relative_pane(&operation, window, cx)
                        })
                    }
                    "equalize" => desktop
                        .dock
                        .update(cx, |dock, cx| dock.equalize_workspace(window, cx)),
                    "resize-max-horizontal" => desktop.dock.update(cx, |dock, cx| {
                        dock.resize_focused_group("horizontal", None, true, window, cx)
                    }),
                    "resize-max-vertical" => desktop.dock.update(cx, |dock, cx| {
                        dock.resize_focused_group("vertical", None, true, window, cx)
                    }),
                    "resize-horizontal-plus" => desktop.dock.update(cx, |dock, cx| {
                        dock.resize_focused_group("horizontal", Some(10), false, window, cx)
                    }),
                    "resize-horizontal-minus" => desktop.dock.update(cx, |dock, cx| {
                        dock.resize_focused_group("horizontal", Some(-10), false, window, cx)
                    }),
                    "resize-vertical-plus" => desktop.dock.update(cx, |dock, cx| {
                        dock.resize_focused_group("vertical", Some(10), false, window, cx)
                    }),
                    "resize-vertical-minus" => desktop.dock.update(cx, |dock, cx| {
                        dock.resize_focused_group("vertical", Some(-10), false, window, cx)
                    }),
                    "left" | "right" | "up" | "down" => desktop.dock.update(cx, |dock, cx| {
                        dock.move_focused_group(&operation, window, cx)
                    }),
                    "split-down" | "split-right" | "split-up" | "split-left" => {
                        if desktop.neovim_split_focused(
                            matches!(operation.as_str(), "split-right" | "split-left"),
                            window,
                            cx,
                        ) {
                            true
                        } else {
                            desktop.dock.update(cx, |dock, cx| {
                                dock.split_focused_group(
                                    operation.trim_start_matches("split-"),
                                    None,
                                    window,
                                    cx,
                                )
                                .unwrap_or(false)
                            })
                        }
                    }
                    "close" => match desktop.close_focused_pane(window, cx) {
                        Ok(()) => true,
                        Err(error) => {
                            desktop.error = Some(error);
                            true
                        }
                    },
                    "only" => desktop
                        .dock
                        .update(cx, |dock, cx| dock.keep_focused_group(window, cx)),
                    "rotate" => desktop
                        .dock
                        .update(cx, |dock, cx| dock.rearrange_groups(None, 1, window, cx)),
                    "rotate-reverse" => desktop
                        .dock
                        .update(cx, |dock, cx| dock.rearrange_groups(None, -1, window, cx)),
                    "exchange" => desktop
                        .dock
                        .update(cx, |dock, cx| dock.rearrange_groups(None, 0, window, cx)),
                    _ => false,
                };
                if !result {
                    desktop.error = Some(format!(
                        "Vim workspace action '{operation}' is not available here."
                    ));
                }
            });
        });
        cx.on_action(move |_: &ScaleUp, cx| {
            scale_shortcuts.dispatch(&window_handle, cx, |desktop, _window, cx| {
                update_scale(desktop, 5, cx);
            });
        });
    }
    {
        let shortcuts = shortcuts.clone();
        cx.on_action(move |_: &ScaleDown, cx| {
            shortcuts.dispatch(&window_handle, cx, |desktop, _window, cx| {
                update_scale(desktop, -5, cx);
            });
        });
    }
    {
        let shortcuts = shortcuts.clone();
        cx.on_action(move |_: &ScaleReset, cx| {
            shortcuts.dispatch(&window_handle, cx, |desktop, _window, cx| {
                update_scale(desktop, 0, cx);
            });
        });
    }

    cx.bind_keys(pane_and_workspace_bindings());
    cx.bind_keys([
        crate::platform_keys::with_super("cmd-shift-c", OpenTaskDraft, None),
        crate::platform_keys::with_super("cmd-shift-t", OpenFocusedTerminal, None),
        crate::platform_keys::with_super("cmd-shift-b", ToggleFocusedDetail, None),
        crate::platform_keys::with_super("cmd-b", ToggleWorkspaceSidebar, None),
        vec![crate::platform_keys::new("cmd-up", ZoomFocusedPane, None)],
        vec![crate::platform_keys::new("cmd-down", RestorePaneLayout, None)],
        crate::platform_keys::with_super("cmd-,", OpenPreferences, None),
        crate::platform_keys::with_super("cmd-k", OpenSwitcher, None),
        crate::platform_keys::with_super("cmd-p", OpenCommands, None),
        crate::platform_keys::with_super("ctrl-shift-k", TerminalOpenSwitcher, None),
        crate::platform_keys::with_super("ctrl-shift-p", TerminalOpenCommands, None),
        crate::platform_keys::with_super("cmd-alt-left", FocusRelativeTab { direction: -1 }, None),
        crate::platform_keys::with_super("cmd-alt-right", FocusRelativeTab { direction: 1 }, None),
        crate::platform_keys::with_super(
            "cmd-alt-up",
            FocusAdjacentPane {
                direction: "up".into(),
            },
            None,
        ),
        crate::platform_keys::with_super(
            "cmd-alt-down",
            FocusAdjacentPane {
                direction: "down".into(),
            },
            None,
        ),
        crate::platform_keys::with_super("cmd-alt-=", EqualizeWorkspace, None),
        crate::platform_keys::with_super(
            "ctrl-w t",
            VimWorkspaceShortcut {
                operation: "first".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w b",
            VimWorkspaceShortcut {
                operation: "last".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w w",
            VimWorkspaceShortcut {
                operation: "next".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w W",
            VimWorkspaceShortcut {
                operation: "previous".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w H",
            VimWorkspaceShortcut {
                operation: "left".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w J",
            VimWorkspaceShortcut {
                operation: "down".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w K",
            VimWorkspaceShortcut {
                operation: "up".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w L",
            VimWorkspaceShortcut {
                operation: "right".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w s",
            VimWorkspaceShortcut {
                operation: "split-down".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w v",
            VimWorkspaceShortcut {
                operation: "split-right".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w c",
            VimWorkspaceShortcut {
                operation: "close".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w o",
            VimWorkspaceShortcut {
                operation: "only".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w r",
            VimWorkspaceShortcut {
                operation: "rotate".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w R",
            VimWorkspaceShortcut {
                operation: "rotate-reverse".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w x",
            VimWorkspaceShortcut {
                operation: "exchange".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w =",
            VimWorkspaceShortcut {
                operation: "equalize".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w _",
            VimWorkspaceShortcut {
                operation: "resize-max-vertical".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w |",
            VimWorkspaceShortcut {
                operation: "resize-max-horizontal".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w +",
            VimWorkspaceShortcut {
                operation: "resize-horizontal-plus".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w -",
            VimWorkspaceShortcut {
                operation: "resize-horizontal-minus".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w >",
            VimWorkspaceShortcut {
                operation: "resize-vertical-plus".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w <",
            VimWorkspaceShortcut {
                operation: "resize-vertical-minus".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super("cmd-0", ScaleReset, None),
        crate::platform_keys::with_super("cmd-=", ScaleUp, None),
        crate::platform_keys::with_super("cmd-shift-=", ScaleUp, None),
        crate::platform_keys::with_super("cmd--", ScaleDown, None),
        crate::platform_keys::with_super(
            "ctrl-w",
            NoAction {},
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w h",
            VimFocusDirection {
                direction: "left".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w j",
            VimFocusDirection {
                direction: "down".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w k",
            VimFocusDirection {
                direction: "up".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w l",
            VimFocusDirection {
                direction: "right".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w left",
            VimFocusDirection {
                direction: "left".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w down",
            VimFocusDirection {
                direction: "down".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w up",
            VimFocusDirection {
                direction: "up".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
        crate::platform_keys::with_super(
            "ctrl-w right",
            VimFocusDirection {
                direction: "right".into(),
            },
            Some(monitter_gpui_desktop::neovim_keys::PANE_ALTERNATES),
        ),
    ].into_iter().flatten());
}

impl crate::Desktop {
    pub(super) fn run_vim_command(
        &mut self,
        command: crate::vim_command::VimCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::vim_command::VimCommand as V;
        let result: Result<bool, String> = match command {
            V::NewChat => {
                self.open_chat_draft(None, window, cx);
                Ok(true)
            }
            V::SelectTab(target) => Ok(self.dock.update(cx, |dock, cx| {
                dock.select_focused_tab_target(&target, window, cx)
            })),
            V::CloseTab(target) => {
                let selected = target.map_or(true, |target| {
                    self.dock.update(cx, |dock, cx| {
                        dock.select_focused_tab_target(&target, window, cx)
                    })
                });
                if selected {
                    self.close_focused_pane(window, cx).map(|_| true)
                } else {
                    Ok(false)
                }
            }
            V::OnlyTabs => Ok(self
                .dock
                .update(cx, |dock, cx| dock.keep_focused_tab(window, cx))),
            V::MoveTab(target) => Ok(self.dock.update(cx, |dock, cx| {
                dock.move_focused_tab_order(&target, window, cx)
            })),
            V::Split { direction, size } => self.dock.update(cx, |dock, cx| {
                dock.split_focused_group(&direction, size, window, cx)
            }),
            V::Terminal => self
                .dock
                .update(cx, |dock, cx| dock.add_focused_empty_tab(window, cx))
                .and_then(|id| {
                    self.empty_pane_action(
                        &id,
                        crate::empty_pane::EmptyPaneAction::Terminal,
                        window,
                        cx,
                    )
                    .map(|_| true)
                }),
            V::ClosePane(target) => Ok(self
                .dock
                .update(cx, |dock, cx| dock.close_focused_group(target, window, cx))),
            V::OnlyPane => Ok(self
                .dock
                .update(cx, |dock, cx| dock.keep_focused_group(window, cx))),
            V::FocusPane(direction) => Ok(self.dock.update(cx, |dock, cx| {
                if matches!(direction.as_str(), "first" | "last" | "next" | "previous") {
                    dock.focus_relative_pane(&direction, window, cx)
                } else {
                    dock.focus_adjacent_pane(&direction, window, cx)
                }
            })),
            V::Rotate(direction) => Ok(self.dock.update(cx, |dock, cx| {
                dock.rearrange_groups(None, direction, window, cx)
            })),
            V::Exchange(target) => Ok(self
                .dock
                .update(cx, |dock, cx| dock.rearrange_groups(target, 0, window, cx))),
            V::MovePane(direction) => Ok(self.dock.update(cx, |dock, cx| {
                dock.move_focused_group(&direction, window, cx)
            })),
            V::Equalize => Ok(self
                .dock
                .update(cx, |dock, cx| dock.equalize_workspace(window, cx))),
            V::Resize {
                axis,
                amount,
                maximize,
            } => Ok(self.dock.update(cx, |dock, cx| {
                dock.resize_focused_group(&axis, amount, maximize, window, cx)
            })),
            V::Help => Ok(true),
        };
        match result {
            Err(error) => self.error = Some(error),
            Ok(false) => {
                self.error = Some(
                    "That Vim workspace command is unavailable in the current pane layout.".into(),
                )
            }
            Ok(true) => {}
        }
        cx.notify();
    }
}

fn update_scale(desktop: &mut crate::Desktop, delta: i16, cx: &mut Context<crate::Desktop>) {
    let current = crate::design::interface_scale();
    let target = if delta == 0 {
        125
    } else {
        (current as i32 + delta as i32).clamp(80, 200) as u16
    };
    if target == current {
        return;
    }
    let Some(preferences) = desktop.preferences.as_mut() else {
        desktop.error = Some("Workspace preferences are still loading.".into());
        cx.notify();
        return;
    };
    preferences.data.appearance.interface_scale = target;
    crate::design::set_interface_scale(target);
    desktop.queue_preferences_save(cx);
}

#[cfg(test)]
#[path = "shortcut_tests.rs"]
mod tests;

#[cfg(all(test, target_os = "linux"))]
mod window_focus_tests {
    use super::{handoff_focus, should_handoff_focus};

    #[test]
    fn handoff_only_at_a_focused_unblocked_pane_edge() {
        assert!(should_handoff_focus(true, false, false));
        assert!(!should_handoff_focus(true, true, false));
        assert!(!should_handoff_focus(false, false, false));
        assert!(!should_handoff_focus(true, false, true));
    }

    #[test]
    fn invalid_direction_never_invokes_compositor() {
        assert!(handoff_focus("left'); dangerous()").is_err());
    }
}
