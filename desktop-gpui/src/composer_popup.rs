//! Anchored rich popovers for the composer permission and model controls.
use super::*;
use std::{cell::RefCell, rc::Rc};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Selectable as _, ThemeStyled as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState},
    popover::Popover,
    slider::SliderState,
    v_flex,
};

fn popup_px(value: f32) -> gpui_kit::Pixels {
    design::ui_scaled_px(value)
}

fn effort_slider_state(levels: &[Value], selected_index: usize) -> Option<SliderState> {
    if levels.len() < 2 {
        return None;
    }
    let max_index = (levels.len() - 1) as f32;
    Some(
        SliderState::new()
            .max(max_index)
            .min(0.)
            .step(1.)
            .default_value(selected_index.min(levels.len() - 1) as f32),
    )
}

const MODEL_POPUP_NAME_WIDTH: f32 = 136.;
const MODEL_POPUP_MIN_NAME_WIDTH: f32 = 96.;
const MODEL_POPUP_CELL_WIDTH: f32 = 60.;
const MODEL_POPUP_MIN_CELL_WIDTH: f32 = 30.;

/// Name-column and effort-matrix widths (design px) for a model popup that
/// must fit `available` design px. The rest of the popup (Fast rail, toolbar
/// buttons, padding) is a fixed 250 - name width.
fn fitted_model_popup_columns(column_count: usize, available: f32) -> (f32, f32) {
    let cells = column_count.clamp(2, 5) as f32;
    let fixed = 250. - MODEL_POPUP_NAME_WIDTH;
    let mut deficit = (fixed + MODEL_POPUP_NAME_WIDTH + cells * MODEL_POPUP_CELL_WIDTH - available).max(0.);
    let name_cut = deficit.min(MODEL_POPUP_NAME_WIDTH - MODEL_POPUP_MIN_NAME_WIDTH);
    deficit -= name_cut;
    let cell = (MODEL_POPUP_CELL_WIDTH - deficit / cells).max(MODEL_POPUP_MIN_CELL_WIDTH);
    (MODEL_POPUP_NAME_WIDTH - name_cut, cells * cell)
}

fn model_note(
    text: impl Into<String>,
    font_ratio: f32,
    cx: &Context<ModelPopupState>,
) -> AnyElement {
    let text = text.into();
    div()
        .w_full()
        .min_w_0()
        .whitespace_normal()
        .py(popup_px(design::space::TIGHT))
        .font_family(cx.theme().font_family.clone())
        .text_size(popup_px(11. * font_ratio))
        .line_height(popup_px(15. * font_ratio))
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

fn permission_choice_icon(level: &str) -> &'static [u8] {
    match level {
        "read-only" => icon_assets::Eye.1,
        "auto-approve-edits" => icon_assets::Pencil.1,
        _ => icon_assets::ShieldCheck.1,
    }
}

/// Owner of an access-permission choice. A saved chat queues a task write;
/// an unsent draft only updates its local form. The popup never writes itself.
#[derive(Clone)]
pub(crate) struct PermissionPopupHost {
    apply: Rc<dyn Fn(String, String, &mut App)>,
    preview: Option<Rc<dyn Fn(String, &mut App)>>,
}
impl PermissionPopupHost {
    /// `apply(level, stored_sandbox, cx)` runs once when a changed choice is
    /// committed by closing the popup.
    pub(crate) fn new(apply: impl Fn(String, String, &mut App) + 'static) -> Self {
        Self { apply: Rc::new(apply), preview: None }
    }
}

#[derive(Clone, PartialEq)]
struct PermissionChoice {
    level: String,
    supported: bool,
    stored: String,
}

#[derive(Clone, PartialEq)]
struct PermissionPickerProps {
    task_id: String,
    provider: String,
    acp: Value,
    selected: String,
    choices: Vec<PermissionChoice>,
    disabled: bool,
    applies_next: bool,
    hint: String,
    harness_label: String,
    font_ratio: f32,
}

struct PermissionPopupState {
    draft: Option<String>,
    props: PermissionPickerProps,
    host: PermissionPopupHost,
    hovered_level: Option<String>,
    focus: FocusHandle,
}

impl PermissionPopupState {
    fn new(
        props: PermissionPickerProps,
        host: PermissionPopupHost,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = Self {
            draft: None,
            props,
            host,
            hovered_level: None,
            focus: cx.focus_handle(),
        };
        state.focus.focus(window, cx);
        state
    }

    fn set_props(
        &mut self,
        props: PermissionPickerProps,
        host: PermissionPopupHost,
        cx: &mut Context<Self>,
    ) {
        self.host = host;
        if self.props != props {
            self.props = props;
            self.hovered_level = None;
            cx.notify();
        }
    }

    fn enabled_choices(&self) -> Vec<&PermissionChoice> {
        self.props
            .choices
            .iter()
            .filter(|choice| choice.supported)
            .collect()
    }

    fn choose(&mut self, level: String, cx: &mut Context<Self>) {
        let Some(choice) = self
            .props
            .choices
            .iter()
            .find(|choice| choice.level == level && choice.supported)
            .cloned()
        else {
            return;
        };
        if self.props.disabled {
            return;
        }
        self.draft = Some(choice.level.clone());
        self.hovered_level = None;
        if let Some(preview) = self.host.preview.clone() {
            preview(choice.level, cx);
        }
        cx.notify();
    }

    fn apply_draft(&mut self, cx: &mut Context<Self>) {
        let Some(level) = self.draft.take() else { return; };
        if level == self.props.selected || self.props.disabled { return; }
        let Some(choice) = self.props.choices.iter()
            .find(|choice| choice.level == level && choice.supported).cloned() else { return; };
        if self.props.task_id == "permission-picker-preview" {
            self.props.selected = level;
            return;
        }
        if !permission_supported(&self.props.provider, &self.props.acp, &choice.level)
            || !backend_accepts_sandbox(&self.props.provider, &choice.stored)
        {
            return;
        }
        let apply = self.host.apply.clone();
        let app: &mut App = cx;
        apply(choice.level, choice.stored, app);
    }

    fn navigate(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        if key == "escape" {
            self.hovered_level = None;
            cx.notify();
            return false;
        }
        if self.props.disabled {
            return false;
        }
        if key == "enter" {
            if let Some(level) = self.hovered_level.clone() {
                self.choose(level, cx);
            }
            return false;
        }
        if !matches!(key, "left" | "right" | "up" | "down") {
            return false;
        }
        let choices = self.enabled_choices();
        if choices.is_empty() {
            return true;
        }
        let current = self
            .hovered_level
            .as_deref()
            .unwrap_or(self.draft.as_deref().unwrap_or(self.props.selected.as_str()));
        let current = choices
            .iter()
            .position(|choice| choice.level == current)
            .unwrap_or(0);
        let next = match key {
            "left" | "up" => current.saturating_sub(1),
            _ => (current + 1).min(choices.len() - 1),
        };
        self.hovered_level = Some(choices[next].level.clone());
        cx.notify();
        true
    }
}

impl Render for PermissionPopupState {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut props = self.props.clone();
        if let Some(draft) = &self.draft { props.selected = draft.clone(); }
        let selected_level = props.selected.clone();
        let caption_level = self
            .hovered_level
            .clone()
            .unwrap_or_else(|| selected_level.clone());
        let caption_choice = props
            .choices
            .iter()
            .find(|choice| choice.level == caption_level)
            .or_else(|| props.choices.first());
        let surface = cx.theme().popover;
        let track = cx.theme().muted;
        let edge = cx.theme().border;
        let divider = cx.theme().menu_divider();
        let secondary = cx.theme().muted_foreground;
        let font_ratio = props.font_ratio;
        let popup_state = cx.entity();
        let risk_color = |level: &str| match level {
            "read-only" => crate::custom_theme_render::ui(crate::custom_theme_render::dark(), "success").or_else(|| crate::design::monarchy_colors().map(|theme| theme.green)).unwrap_or(0x38d39f),
            "auto-approve-edits" => crate::custom_theme_render::ui(crate::custom_theme_render::dark(), "warning").or_else(|| crate::design::monarchy_colors().map(|theme| theme.yellow)).unwrap_or(0xf4a340),
            _ => crate::custom_theme_render::ui(crate::custom_theme_render::dark(), "magenta").or_else(|| crate::design::monarchy_colors().map(|theme| theme.magenta)).unwrap_or(0xd85be8),
        };
        let compact = window.viewport_size().width < popup_px(430.);
        let panel_width = if compact { 280. } else { 360. };
        let count = props.choices.len().max(1);
        let rail_width = panel_width - 36.;
        let stop_width = rail_width / count as f32;
        let stop_x = |index: usize| 14. + index as f32 * (rail_width - 28.) / (count - 1).max(1) as f32;
        let selected_index = props
            .choices
            .iter()
            .position(|choice| choice.level == selected_level)
            .unwrap_or(0);
        let hover_index = self
            .hovered_level
            .as_ref()
            .and_then(|level| props.choices.iter().position(|choice| &choice.level == level));

        let stops = props.choices.iter().enumerate().map(|(index, choice)| {
            let active = choice.level == selected_level;
            let ghost = self.hovered_level.as_deref() == Some(choice.level.as_str()) && !active;
            let state = popup_state.clone();
            let hover_state = popup_state.clone();
            let level = choice.level.clone();
            let hover_level = choice.level.clone();
            let label = permission_label(&choice.level).to_owned();
            let label_for_accessibility = label.clone();
            let color = rgb(risk_color(&choice.level));
            let icon_size = popup_px(12.);
            v_flex().relative().w(popup_px(stop_width)).items_center()
                .child(h_flex().w_full().h(popup_px(22.)).gap_x(popup_px(4.))
                    .when(index == 0, |row| row.justify_start())
                    .when(index == count - 1, |row| row.justify_end())
                    .when(index > 0 && index < count - 1, |row| row.justify_center())
                    .text_color(if active || ghost { color.into() } else { secondary })
                    .child(Icon::default().data(permission_choice_icon(&choice.level)).with_size(icon_size))
                    .when(!compact, |row| row.child(div().text_size(popup_px(9. * font_ratio)).whitespace_nowrap().child(label))))
                .child(
                    Button::new(SharedString::from(format!("permission-stop-{}", choice.level)))
                        .ghost()
                        .compact()
                        .p_0()
                        .absolute()
                        .top_0()
                        .w(popup_px(stop_width))
                        .h(popup_px(56.))
                        .role(Role::RadioButton)
                        .selected(false).custom(ButtonCustomVariant::new(cx).color(rgba(0x00000000).into()).hover(rgba(0x00000000).into()).active(rgba(0x00000000).into()))
                        .disabled(props.disabled || !choice.supported)
                        .accessibility_label(format!("{} access", label_for_accessibility))
                        .on_click(move |_, _, cx| {
                            state.update(cx, |state, cx| state.choose(level.clone(), cx));
                        })
                        .on_hover(move |hovered, _, cx| {
                            let _ = hover_state.update(cx, |state, cx| {
                                let next = (*hovered).then(|| hover_level.clone());
                                if state.hovered_level != next {
                                    state.hovered_level = next;
                                    cx.notify();
                                }
                            });
                        }),
                )
                .into_any_element()
        });

        // Reserve the same viewport for every notch, including unsupported choices.
        let caption = caption_choice.map(|choice| {
            let preview = self.hovered_level.is_some();
            let color = rgb(risk_color(&choice.level));
            v_flex()
                .id("permission-preview-caption")
                .w_full()
                .h(popup_px(28. + 76. * font_ratio))
                .flex_shrink_0()
                .overflow_y_scroll()
                .p(popup_px(12.))
                .rounded(popup_px(9.))
                .border_1()
                .border_color(edge)
                .bg(track.opacity(0.62))
                .gap_y(popup_px(4.))
                .child(
                    h_flex()
                        .items_center()
                        .gap_x(popup_px(6.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color)
                        .child(
                            Icon::default()
                                .data(permission_choice_icon(&choice.level))
                                .with_size(popup_px(13.)),
                        )
                        .child(permission_label(&choice.level))
                        .when(preview, |row| {
                            row.child(
                                div()
                                    .ml_auto()
                                    .px(popup_px(6.))
                                    .rounded(popup_px(3.))
                                    .bg(cx.theme().muted)
                                    .text_size(popup_px(10. * font_ratio))
                                    .text_color(secondary)
                                    .child("Preview"),
                            )
                        }),
                )
                .child(
                    div()
                        .text_size(popup_px(11. * font_ratio))
                        .line_height(popup_px(15. * font_ratio))
                        .text_color(secondary)
                        .child(if choice.supported {
                            permission_description(&choice.level)
                        } else {
                            "Not supported by this task's harness."
                        }),
                )
                .into_any_element()
        });

        v_flex()
            .id("composer-permission-picker")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|state, event: &KeyDownEvent, _, cx| {
                if state.navigate(&event.keystroke.key, cx) {
                    cx.stop_propagation();
                }
            }))
            .debug_selector(|| "composer-permission-picker".into())
            .w(popup_px(panel_width))
            .overflow_hidden()
            .popover_style(cx)
            .bg(surface)
            .border_color(edge)
            .rounded(popup_px(14.))
            .font_family(cx.theme().font_family.clone())
            .text_size(popup_px(12. * font_ratio))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .px(popup_px(18.))
                    .py(popup_px(13.))
                    .border_b_1()
                    .border_color(divider)
                    .child(
                        v_flex()
                            .gap_y(popup_px(2.))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(popup_px(13. * font_ratio))
                                    .child("Access permissions"),
                            )
                            .child(
                                div()
                                    .text_size(popup_px(10. * font_ratio))
                                    .text_color(secondary)
                                    .child(if props.applies_next {
                                        "Applies to the next turn"
                                    } else {
                                        "Applies to this chat"
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .px(popup_px(7.))
                            .py(popup_px(3.))
                            .rounded(popup_px(4.))
                            .bg(track)
                            .text_size(popup_px(10. * font_ratio))
                            .text_color(secondary)
                            .child(props.harness_label),
                    ),
            )
            .child(
                v_flex()
                    .px(popup_px(18.))
                    .pt(popup_px(12.))
                    .gap_y(popup_px(10.))
                    .child(
                        div()
                            .relative()
                            .w(popup_px(rail_width))
                            .h(popup_px(60.))
                            .child(h_flex().absolute().top_0().left_0().w_full().children(stops))
                            .child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .top(popup_px(30.))
                                    .w(popup_px(rail_width))
                                    .h(popup_px(24.))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(edge)
                                    .bg(track)
                                    .when(true, |rail| {
                                        rail.child(
                                            div()
                                                .absolute()
                                                .left(popup_px(6.))
                                                .top(popup_px(5.))
                                                .w(popup_px(stop_x(selected_index) - 6.))
                                                .h(popup_px(12.))
                                                .rounded_full()
                                                .overflow_hidden().flex().children((0..=selected_index).map(|i| div().flex_shrink_0().w(popup_px((stop_x(selected_index) - 6.) / (selected_index + 1) as f32)).h_full().bg(rgb(risk_color(&props.choices[i].level)).opacity(0.58)))),
                                        )
                                    })
                                    .when_some(hover_index.filter(|index| *index != selected_index), |rail, index| {
                                        rail.child(
                                            div()
                                                .absolute()
                                                .left(popup_px(6.))
                                                .top(popup_px(5.))
                                                .w(popup_px(stop_x(index) - 6.))
                                                .h(popup_px(12.))
                                                .rounded_full()
                                                .border_1()
                                                .border_dashed()
                                                .border_color(rgb(risk_color(&props.choices[index].level)).opacity(0.65)),
                                        )
                                    }),
                            )
                            .children(props.choices.iter().enumerate().map(|(index, choice)| {
                                let active = index == selected_index;
                                let ghost = hover_index == Some(index) && !active;
                                let color = rgb(risk_color(&choice.level));
                                let diameter = if !choice.supported { 16. } else if active || ghost { 28. } else { 4. };
                                div()
                                    .absolute()
                                    .left(popup_px(stop_x(index) - diameter / 2.))
                                    .top(popup_px(42. - diameter / 2.))
                                    .w(popup_px(diameter))
                                    .h(popup_px(diameter))
                                    .rounded_full()
                                    .when(active || ghost, |knob| knob.border_2())
                                    .border_color(if active || ghost { color.into() } else { secondary.opacity(0.38) })
                                    .bg(if active { rgb(crate::custom_theme_render::ui(crate::custom_theme_render::dark(), "ink").unwrap_or(0xf3f7fa)).into() } else if ghost { track.opacity(0.35) } else { secondary.opacity(0.46).into() })
                                    .when(!choice.supported, |dot| dot.bg(surface).rounded_none().text_color(secondary).child("–"))
                                    .into_any_element()
                            })),
                    )
                    .when_some(caption, |content, caption| content.child(caption)),
            )
            .child(
                h_flex()
                    .w_full()
                    .mt(popup_px(12.))
                    .px(popup_px(18.))
                    .py(popup_px(10.))
                    .border_t_1()
                    .border_color(divider)
                    .text_size(popup_px(10. * font_ratio))
                    .text_color(secondary)
                    .child(props.hint),
            )
    }
}

#[cfg(feature = "visual-export")]
pub(crate) fn permission_picker_preview(window: &mut Window, cx: &mut App) -> AnyView {
    let task_id = "permission-picker-preview".to_owned();
    let pane = PermissionPopupHost::new(|_, _, _| {});
    cx.new(|cx| {
        PermissionPopupState::new(
            PermissionPickerProps {
                task_id,
                provider: "codex".to_owned(),
                acp: Value::Null,
                selected: "auto-approve-edits".to_owned(),
                choices: ["read-only", "auto-approve-edits", "full-access"]
                    .into_iter()
                    .map(|level| PermissionChoice {
                        level: level.to_owned(),
                        supported: true,
                        stored: stored_permission("codex", level),
                    })
                    .collect(),
                disabled: false,
                applies_next: false,
                hint: "Codex supports all three levels.".to_owned(),
                harness_label: "Codex".to_owned(),
                font_ratio: 1.,
            },
            pane,
            window,
            cx,
        )
    })
    .into()
}

fn permission_props(
    key: String,
    provider: String,
    acp: Value,
    sandbox: &str,
    disabled: bool,
    applies_next: bool,
    subject: &str,
    font_ratio: f32,
) -> PermissionPickerProps {
    let selected = normalized_permission(&provider, &acp, sandbox).to_owned();
    let backend_limits_choices = ["read-only", "auto-approve-edits", "full-access"]
        .into_iter()
        .any(|level| {
            permission_supported(&provider, &acp, level)
                && !backend_accepts_sandbox(&provider, &stored_permission(&provider, level))
        });
    let hint = if backend_limits_choices {
        format!("Some permission levels are not supported by this {subject}'s current harness.")
    } else {
        permission_hint(&provider, &acp).to_owned()
    };
    let choices = ["read-only", "auto-approve-edits", "full-access"]
        .into_iter()
        .map(|level| {
            let stored = stored_permission(&provider, level);
            PermissionChoice {
                level: level.to_owned(),
                supported: permission_supported(&provider, &acp, level)
                    && backend_accepts_sandbox(&provider, &stored),
                stored,
            }
        })
        .collect::<Vec<_>>();
    PermissionPickerProps {
        task_id: key,
        harness_label: if provider == "codex" {
            "Codex".to_owned()
        } else {
            provider.clone()
        },
        provider,
        acp,
        selected,
        choices,
        disabled,
        applies_next,
        hint,
        font_ratio,
    }
}

fn permission_popover(
    props: PermissionPickerProps,
    host: PermissionPopupHost,
    owner: EntityId,
    is_open: Option<bool>,
    on_open_change: impl Fn(bool, &mut App) + 'static,
    trigger: Button,
) -> AnyElement {
    let state_key = format!("composer-permission-picker-{owner}-{}", props.task_id);
    let panel_slot: Rc<RefCell<Option<Entity<PermissionPopupState>>>> =
        Rc::new(RefCell::new(None));
    Popover::new(SharedString::from(format!(
        "composer-permission-picker-popover-{owner}"
    )))
    .appearance(false)
    .trigger(trigger)
    .anchor(Anchor::BottomLeft)
    .when_some(is_open, |popover, open| popover.open(open))
    .on_open_change({
        let panel_slot = panel_slot.clone();
        move |open, _, cx| {
            if !*open {
                if let Some(panel) = panel_slot.borrow().clone() {
                    panel.update(cx, |state, cx| state.apply_draft(cx));
                }
            }
            on_open_change(*open, cx);
        }
    })
    .overlay_closable(true)
    .content(move |_, window, cx| {
        let props = props.clone();
        let host = host.clone();
        let factory_props = props.clone();
        let factory_host = host.clone();
        let panel = window.use_keyed_state(
            SharedString::from(state_key.clone()),
            cx,
            move |window, panel_cx| {
                PermissionPopupState::new(factory_props, factory_host, window, panel_cx)
            },
        );
        *panel_slot.borrow_mut() = Some(panel.clone());
        panel.update(cx, |state, panel_cx| state.set_props(props, host, panel_cx));
        panel
    })
    .into_any_element()
}

/// The core access-permission popup for an unsent draft. Choices follow the
/// selected agent's harness capabilities and the backend sandbox contract;
/// `apply(stored_sandbox, cx)` only updates the draft's local form.
pub(crate) fn draft_permissions_menu(
    owner: EntityId,
    provider: &str,
    acp: &Value,
    sandbox: &str,
    disabled: bool,
    font_ratio: f32,
    apply: impl Fn(String, &mut App) + 'static,
    trigger: Button,
) -> AnyElement {
    let props = permission_props(
        format!("draft:{owner}"),
        provider.to_owned(),
        acp.clone(),
        sandbox,
        disabled,
        false,
        "agent",
        font_ratio,
    );
    permission_popover(
        props,
        PermissionPopupHost::new(move |_, stored, cx| apply(stored, cx)),
        owner,
        None,
        |_, _| {},
        trigger,
    )
}

pub(super) fn permissions_menu(
    pane: &ComposerFooterPane,
    trigger: Button,
    _palette: design::Palette,
    _window: &mut Window,
    cx: &mut Context<ComposerFooterPane>,
) -> AnyElement {
    let Some(task) = pane.selected_task() else {
        return trigger.into_any_element();
    };
    let font_ratio = interface_font_ratio(&pane.snapshot);
    let provider = task
        .get("provider")
        .and_then(Value::as_str)
        .unwrap_or("opencode")
        .to_owned();
    let acp = task
        .get("acp")
        .filter(|v| !v.is_null())
        .cloned()
        .or_else(|| {
            pane.selected_agent(&task)
                .and_then(|agent| agent.get("acp").cloned())
        })
        .unwrap_or(Value::Null);
    let sandbox = pane
        .model_save
        .sandbox
        .as_ref()
        .unwrap_or(&task)
        .get("sandbox")
        .and_then(Value::as_str)
        .unwrap_or("harness-configured");
    let disabled = pane.disabled();
    let applies_next =
        task.get("status").and_then(Value::as_str) == Some("running") && provider == "codex";
    let props = permission_props(
        pane.task_id.clone(),
        provider,
        acp,
        sandbox,
        disabled,
        applies_next,
        "task",
        font_ratio,
    );
    let entity = cx.entity();
    let host = {
        let entity = entity.clone();
        let task_id = pane.task_id.clone();
        let preview_entity = entity.clone();
        let preview_task_id = task_id.clone();
        let mut host = PermissionPopupHost::new(move |_level, stored, cx| {
            entity.update(cx, |pane, cx| {
                if pane.selected_task().is_some() && pane.task_id == task_id && !pane.disabled() {
                    pane.save_sandbox(stored, cx);
                }
            });
        });
        host.preview = Some(Rc::new(move |level, cx| {
            preview_entity.update(cx, |pane, cx| {
                if pane.task_id == preview_task_id {
                    pane.permission_display_draft = Some((preview_task_id.clone(), level));
                    cx.notify();
                }
            });
        }));
        host
    };
    let task_id = pane.task_id.clone();
    permission_popover(
        props,
        host,
        entity.entity_id(),
        Some(pane.permissions_menu_open),
        move |open, cx| {
            entity.update(cx, |pane, cx| {
                if pane.task_id == task_id {
                    pane.set_permissions_picker_open(open, cx);
                }
            });
        },
        trigger,
    )
}

fn interface_font_ratio(snapshot: &Value) -> f32 {
    snapshot["settings"]["interfaceFontSize"]
        .as_f64()
        .unwrap_or(14.)
        .clamp(8., 32.) as f32
        / 14.
}

/// Owner of a model/effort/fast-mode choice. A saved chat queues a task model
/// write; an unsent draft only updates its local selection.
#[derive(Clone)]
pub(crate) struct ModelPopupHost {
    apply: Rc<dyn Fn(Value, &mut App)>,
    close: Rc<dyn Fn(&mut App)>,
    refresh: Rc<dyn Fn(&mut App)>,
}
impl ModelPopupHost {
    /// `apply` receives settings already validated against the popup catalog
    /// (`{"model","reasoningEffort","fastMode"}`); `close` marks the owner's
    /// menu closed; `refresh` asks the owner to re-read its catalog.
    pub(crate) fn new(
        apply: impl Fn(Value, &mut App) + 'static,
        close: impl Fn(&mut App) + 'static,
        refresh: impl Fn(&mut App) + 'static,
    ) -> Self {
        Self {
            apply: Rc::new(apply),
            close: Rc::new(close),
            refresh: Rc::new(refresh),
        }
    }
    /// Commit settings through this owner exactly as a closing popup does.
    pub(crate) fn apply(&self, next: Value, cx: &mut App) {
        (self.apply)(next, cx)
    }
}

/// Validate a popup choice against the catalog the owner loaded. Empty model
/// means harness defaults. Unsupported effort combinations are rejected and
/// fast mode is cleared for models that cannot use it.
pub(crate) fn validated_model_settings(mut next: Value, catalog: Option<&Value>) -> Option<Value> {
    if next["model"].as_str() == Some("") {
        return Some(next);
    }
    let model = catalog
        .and_then(|catalog| catalog["models"].as_array())
        .and_then(|models| models.iter().find(|model| model["id"] == next["model"]))?;
    let levels = model["reasoningEfforts"].as_array();
    let supported = if let Some(levels) = levels.filter(|levels| !levels.is_empty()) {
        levels.iter().any(|level| level["id"] == next["reasoningEffort"])
    } else {
        next["reasoningEffort"].is_null()
    };
    if !supported {
        return None;
    }
    if model["supportsFast"].as_bool() != Some(true) {
        next["fastMode"] = Value::Null;
    }
    Some(next)
}

#[derive(Clone, PartialEq)]
struct ModelPickerProps {
    task_id: String,
    harness_label: String,
    applies_label: String,
    open_generation: u64,
    font_ratio: f32,
    saving: bool,
    save_error: Option<String>,
    catalog: Option<Value>,
    settings: Value,
    loading: bool,
    error: Option<String>,
    disabled: bool,
}

struct ModelPopupState {
    draft: Option<Value>,
    props: ModelPickerProps,
    host: ModelPopupHost,
    search: Entity<InputState>,
    search_observation: Option<gpui_kit::Subscription>,
    hovered_choice: Option<(String, String)>,
    focus: FocusHandle,
    drag: Option<PickerDrag>,
    search_visible: bool,
    model_scroll: ScrollHandle,
}

struct PickerDrag {
    model: Option<String>,
    origin: f32,
    start: f32,
    value: f32,
    stops: Vec<(f32, String)>,
}

impl ModelPopupState {
    fn new(
        props: ModelPickerProps,
        host: ModelPopupHost,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Find a model…"));
        let mut state = Self {
            draft: None,
            props,
            host,
            search,
            search_observation: None,
            hovered_choice: None,
            focus: cx.focus_handle(),
            drag: None,
            search_visible: false,
            model_scroll: ScrollHandle::new(),
        };
        state.search_observation = Some(cx.observe(&state.search, |_, _, cx| cx.notify()));
        state.focus.focus(window, cx);
        state
    }

    fn set_props(
        &mut self,
        props: ModelPickerProps,
        host: ModelPopupHost,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.host = host;
        if self.props == props {
            return;
        }
        let hide_search = self.props.catalog != props.catalog
            && props
                .catalog
                .as_ref()
                .and_then(|catalog| catalog["models"].as_array())
                .is_some_and(|_| model_choices(props.catalog.as_ref()).len() <= 10);
        if self.props.open_generation != props.open_generation {
            self.drag = None;
            self.search_visible = false;
            self.model_scroll.set_offset(gpui_kit::point(px(0.), px(0.)));
            self.draft = None;
            self.hovered_choice = None;
        }
        if hide_search || self.props.open_generation != props.open_generation {
            self.search_visible = false;
            self.search
                .update(cx, |search, cx| search.set_value("", window, cx));
        }
        self.props = props;
        cx.notify();
    }

    fn models(&self) -> Vec<Value> { model_choices(self.props.catalog.as_ref()) }

    fn selected_model(&self) -> Option<Value> {
        let selected = self.settings().get("model")?.as_str()?;
        self.models()
            .into_iter()
            .find(|model| model.get("id").and_then(Value::as_str) == Some(selected)
                || model.get("_thinkingModel").and_then(Value::as_str) == Some(selected)
                || variant_effort(model, &self.settings()["model"]).is_some())
    }

    fn selected_effort_id(&self, levels: &[Value]) -> String {
        let selected_model = self.selected_model();
        if let Some(effort) = selected_model.as_ref().and_then(|m| variant_effort(m, &self.settings()["model"])) { return effort.to_owned(); }
        if let Some(model) = selected_model.as_ref().filter(|model| model["_thinkingModel"].is_string()) {
            return if model["_thinkingModel"] == self.settings()["model"] { "thinking" } else { "normal" }.to_owned();
        }
        self.settings()
            .get("reasoningEffort")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| {
                selected_model
                    .as_ref()
                    .and_then(|model| model.get("defaultEffort").and_then(Value::as_str))
                    .map(str::to_owned)
            })
            .or_else(|| {
                levels
                    .first()
                    .and_then(|level| level.get("id").and_then(Value::as_str))
                    .map(str::to_owned)
            })
            .unwrap_or_default()
    }

    fn settings(&self) -> &Value {
        self.draft.as_ref().unwrap_or(&self.props.settings)
    }

    fn choose_model_effort(&mut self, model_id: String, effort_id: String, cx: &mut Context<Self>) {
        if self.props.disabled { return; }
        let Some(model) = self.models().into_iter().find(|model| model["id"].as_str() == Some(&model_id)) else { return; };
        if !model["reasoningEfforts"].as_array().is_some_and(|levels|
            levels.iter().any(|level| level["id"].as_str() == Some(&effort_id))) { return; }
        let fast = if model["supportsFast"].as_bool() == Some(true) { self.settings()["fastMode"].clone() } else { Value::Null };
        let variant = model["reasoningEfforts"].as_array().and_then(|levels| levels.iter().find(|level| level["id"] == effort_id)).and_then(|level| if fast_selected(self.settings()) { level["fastVariantId"].as_str().or(level["variantId"].as_str()) } else { level["variantId"].as_str() });
        self.draft = Some(if let Some(variant) = variant {
            json!({"model":variant,"reasoningEffort":null,"fastMode":null})
        } else if model["_thinkingModel"].is_string() {
            json!({"model":if effort_id == "thinking" { model["_thinkingModel"].as_str().unwrap_or(&model_id) } else { &model_id },"reasoningEffort":null,"fastMode":fast})
        } else { json!({"model":model_id,"reasoningEffort":effort_id,"fastMode":fast}) });
        self.hovered_choice = None;
        cx.notify();
    }

    fn choose_model_without_effort(&mut self, model_id: String, cx: &mut Context<Self>) {
        if self.props.disabled { return; }
        let Some(model) = self.models().into_iter().find(|model| model["id"].as_str() == Some(&model_id)) else { return; };
        if model["reasoningEfforts"].as_array().is_some_and(|levels| !levels.is_empty()) { return; }
        let fast = if model["supportsFast"].as_bool() == Some(true) { self.settings()["fastMode"].clone() } else { Value::Null };
        self.draft = Some(json!({"model":model_id,"reasoningEffort":null,"fastMode":fast}));
        self.hovered_choice = None;
        cx.notify();
    }

    fn save_fast_mode(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.props.disabled || !self.selected_model().is_some_and(|model| model["supportsFast"].as_bool() == Some(true)) { return; }
        let mut next = self.settings().clone();
        let model = self.selected_model().unwrap();
        if let Some(levels) = model["reasoningEfforts"].as_array().filter(|levels| levels.iter().any(|l| l["fastVariantId"].is_string())) {
            let effort = self.selected_effort_id(levels);
            let Some(level) = levels.iter().find(|l| l["id"] == effort) else { return; };
            next["model"] = level[if enabled { "fastVariantId" } else { "variantId" }].clone();
            next["reasoningEffort"] = Value::Null;
            next["fastMode"] = Value::Null;
        } else {
            next["fastMode"] = json!(enabled);
        }
        self.draft = Some(next);
        cx.notify();
    }

    fn apply_draft(&mut self, cx: &mut Context<Self>) {
        let Some(next) = self.draft.take() else { return; };
        if self.props.disabled || next == self.props.settings { return; }
        if self.props.task_id == "model-picker-preview" {
            self.props.settings = next;
            return;
        }
        let apply = self.host.apply.clone();
        let app: &mut App = cx;
        apply(next, app);
    }

    fn navigate(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        if key == "escape" { self.hovered_choice = None; self.close(cx); return true; }
        if self.props.disabled { return false; }
        if key == "enter" {
            if let Some((model, effort)) = self.hovered_choice.take() {
                if effort.is_empty() { self.choose_model_without_effort(model, cx); }
                else { self.choose_model_effort(model, effort, cx); }
            }
            self.close(cx); return true;
        }
        if key == "f" {
            self.save_fast_mode(!fast_selected(self.settings()), cx);
            return true;
        }
        if !matches!(key, "left" | "right" | "up" | "down") { return false; }
        let choices = self.models();
        let search_available = choices.len() > 10;
        let query = if search_available { self.search.read(cx).value().to_lowercase() } else { String::new() };
        let models: Vec<_> = self.models().into_iter().filter(|model| query.is_empty()
            || ["id", "name", "description", "note"].iter().any(|field| model[*field].as_str().unwrap_or_default().to_lowercase().contains(&query))).collect();
        if models.is_empty() { return true; }
        let selected = self.hovered_choice.clone().unwrap_or_else(|| {
            let model = self.selected_model();
            let levels = model.as_ref().and_then(|model| model["reasoningEfforts"].as_array()).cloned().unwrap_or_default();
            (model.as_ref().and_then(|model| model["id"].as_str()).unwrap_or_default().to_owned(),
             self.selected_effort_id(&levels))
        });
        let mut row = models.iter().position(|model| model["id"].as_str() == Some(&selected.0)).unwrap_or(0);
        if key == "up" { row = row.saturating_sub(1); }
        if key == "down" { row = (row + 1).min(models.len() - 1); }
        let model = &models[row];
        let levels = model["reasoningEfforts"].as_array().cloned().unwrap_or_default();
        let mut column = levels.iter().position(|level| level["id"].as_str() == Some(&selected.1))
            .or_else(|| levels.iter().position(|level| level["id"] == model["defaultEffort"]))
            .unwrap_or(0);
        if key == "left" { column = column.saturating_sub(1); }
        if key == "right" { column = (column + 1).min(levels.len().saturating_sub(1)); }
        self.hovered_choice = Some((model["id"].as_str().unwrap_or_default().to_owned(),
            levels.get(column).and_then(|level| level["id"].as_str()).unwrap_or_default().to_owned()));
        cx.notify(); true
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.finish_drag(cx);
        self.apply_draft(cx);
        let close = self.host.close.clone();
        let app: &mut App = cx;
        close(app);
    }

    fn move_drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.as_mut() else { return; };
        let pointer = if drag.model.is_some() { event.position.x.as_f32() } else { event.position.y.as_f32() };
        let min = drag.stops.first().map(|stop| stop.0).unwrap_or(0.);
        let max = drag.stops.last().map(|stop| stop.0).unwrap_or(min);
        drag.value = (drag.start + (pointer - drag.origin) / popup_px(1.).as_f32()).clamp(min, max);
        cx.notify();
    }

    fn finish_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else { return; };
        let Some((_, choice)) = drag.stops.iter().min_by(|a, b| (a.0 - drag.value).abs().total_cmp(&(b.0 - drag.value).abs())) else { return; };
        if let Some(model) = drag.model {
            self.choose_model_effort(model, choice.clone(), cx);
        } else {
            let moved = (drag.value - drag.start).abs() > 3.;
            self.save_fast_mode(if moved { choice == "on" } else { !fast_selected(self.settings()) }, cx);
        }
        cx.notify();
    }
}

pub(super) fn variant_effort<'a>(model: &'a Value, selected: &Value) -> Option<&'a str> {
    model["reasoningEfforts"].as_array()?.iter().find(|level|
        level["variantId"].is_string() && (level["variantId"] == *selected || (level["fastVariantId"].is_string() && level["fastVariantId"] == *selected))
    )?["id"].as_str()
}

pub(super) fn fast_selected(settings: &Value) -> bool {
    settings["fastMode"].as_bool() == Some(true)
        || settings["model"].as_str().is_some_and(|id| id.starts_with("freehand-acp/fast/"))
}

fn freehand_variant(model: &Value) -> Option<(&str, &str, bool)> {
    let default = match model["description"].as_str()? {
        "Freehand effort" => false,
        "Freehand default effort" => true,
        _ => return None,
    };
    let (effort, base) = model["id"].as_str()?.strip_prefix("freehand-acp/effort/")?.split_once('/')?;
    Some((base, effort, default))
}

pub(super) fn model_choices(catalog: Option<&Value>) -> Vec<Value> {
        let models = catalog
            .and_then(|catalog| catalog.get("models"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut variants = std::collections::HashMap::<&str, Vec<(&Value, &str, bool)>>::new();
        let base_ids: std::collections::HashSet<_> = models.iter().filter_map(|m| m["id"].as_str()).collect();
        for variant in &models {
            if let Some((base, effort, default)) = freehand_variant(variant) {
                variants.entry(base).or_default().push((variant, effort, default));
            }
        }
        let fast_variants: std::collections::HashMap<_, _> = models.iter().filter_map(|m| {
            if m["description"] != "Freehand fast effort" { return None; }
            let key = m["id"].as_str()?.strip_prefix("freehand-acp/fast/")?.split_once('/')?;
            Some((key, &m["id"]))
        }).collect();
        let mut result = Vec::new();
        for model in &models {
            if model["description"] == "Freehand fast effort" && model["id"].as_str().is_some_and(|id| id.starts_with("freehand-acp/fast/")) { continue; }
            if freehand_variant(model).is_some_and(|(base, _, _)| base_ids.contains(base)) { continue; }
            if let Some(levels) = model["id"].as_str().and_then(|id| variants.get(id)) {
                let mut row = model.clone();
                row["reasoningEfforts"] = json!(levels.iter().map(|(variant, effort, _)|
                    json!({"id":effort,"name":effort,"variantId":variant["id"],"fastVariantId":fast_variants.get(&(*effort, model["id"].as_str().unwrap_or_default()))})).collect::<Vec<_>>());
                row["supportsFast"] = json!(row["reasoningEfforts"].as_array().is_some_and(|levels| levels.iter().all(|l| l["fastVariantId"].is_string())));
                if let Some((_, effort, _)) = levels.iter().find(|(_, _, default)| *default) {
                    row["defaultEffort"] = json!(effort);
                }
                result.push(row);
                continue;
            }
            let Some(id) = model["id"].as_str() else { result.push(model.clone()); continue; };
            let lower = id.to_ascii_lowercase();
            if lower.contains("minimax") && lower.contains("m3") && (lower.ends_with(":v:thinking") || lower.ends_with("-thinking")) {
                let base = if lower.ends_with(":v:thinking") { &lower[..lower.len() - "thinking".len()] } else { &lower[..lower.len() - "-thinking".len()] };
                if models.iter().any(|candidate| candidate["id"].as_str().is_some_and(|v| v.to_ascii_lowercase() == base) && candidate["reasoningEfforts"].as_array().is_none_or(|v| v.is_empty())) { continue; }
            }
            let thinking = if lower.ends_with(":v:") { format!("{lower}thinking") } else { format!("{lower}-thinking") };
            if lower.contains("minimax") && lower.contains("m3") && model["reasoningEfforts"].as_array().is_none_or(|v| v.is_empty()) {
                if let Some(variant) = models.iter().find(|candidate| candidate["id"].as_str().is_some_and(|v| v.to_ascii_lowercase() == thinking) && candidate["reasoningEfforts"].as_array().is_none_or(|v| v.is_empty())) {
                    let mut grouped = model.clone();
                    grouped["_thinkingModel"] = variant["id"].clone();
                    grouped["reasoningEfforts"] = json!([{ "id":"normal", "name":"Normal" }, { "id":"thinking", "name":"Thinking" }]);
                    grouped["defaultEffort"] = json!("normal");
                    result.push(grouped);
                    continue;
                }
            }
            result.push(model.clone());
        }
        // Owner-written specialty notes ride along with the catalog response;
        // they never replace the provider description.
        let notes: Vec<(String, String)> = catalog
            .and_then(|catalog| catalog["curation"]["entries"].as_array())
            .map(|entries| entries.iter().filter_map(|entry| {
                let note = entry["note"].as_str()?.trim();
                (!note.is_empty()).then(|| (entry["modelId"].as_str().unwrap_or_default().to_owned(), note.to_owned()))
            }).collect())
            .unwrap_or_default();
        if !notes.is_empty() {
            for model in &mut result {
                let id = model["id"].as_str().unwrap_or_default().to_owned();
                let thinking = model["_thinkingModel"].as_str().unwrap_or_default().to_owned();
                if let Some((_, note)) = notes.iter().find(|(note_id, _)| *note_id == id || (!thinking.is_empty() && *note_id == thinking)) {
                    model["note"] = json!(note);
                }
            }
        }
        result
    }


impl Render for ModelPopupState {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut props = self.props.clone();
        props.settings = self.settings().clone();
        let selected_model = self.selected_model();
        let selected_id = selected_model.as_ref().and_then(|model| model["id"].as_str()).unwrap_or_else(|| props.settings["model"].as_str().unwrap_or_default()).to_owned();
        let selected_efforts = selected_model.as_ref().and_then(|model| model["reasoningEfforts"].as_array()).cloned().unwrap_or_default();
        let effort_id = self.selected_effort_id(&selected_efforts);
        let selected_effort = selected_efforts.iter().find(|level| level["id"].as_str() == Some(&effort_id));
        let hovered_choice = self.hovered_choice.clone();
        let caption_model_id = hovered_choice.as_ref().map(|choice| choice.0.as_str()).unwrap_or(&selected_id);
        let caption_effort_id = hovered_choice.as_ref().map(|choice| choice.1.as_str()).unwrap_or(&effort_id);
        let caption_model = self.models().into_iter().find(|model| model["id"].as_str() == Some(caption_model_id));
        let caption_effort = caption_model.as_ref().and_then(|model| model["reasoningEfforts"].as_array()).and_then(|efforts| efforts.iter().find(|effort| effort["id"].as_str() == Some(caption_effort_id)));
        let search_available = self.models().len() > 10;
        let search_shown = search_available && self.search_visible;
        let has_description = caption_model.as_ref().is_some_and(|model| ["description", "note"].iter().any(|key| model[*key].as_str().is_some_and(|text| !text.trim().is_empty())));
        let query = if search_available { self.search.read(cx).value().to_lowercase() } else { String::new() };
        let models = self.models().into_iter().filter(|model| {
            ["name", "id", "description", "note"].into_iter().any(|key| model[key].as_str().unwrap_or_default().to_lowercase().contains(&query))
        }).collect::<Vec<_>>();
        let surface = cx.theme().popover;
        let track = cx.theme().muted;
        let edge = cx.theme().border;
        let divider = cx.theme().menu_divider();
        let secondary = cx.theme().muted_foreground;
        let foreground = cx.theme().popover_foreground;
        // The popup is clamped to the window height below; shorten the
        // absolutely placed Fast rail by the same amount so it never runs
        // into the caption in short windows.
        let popup_unit = popup_px(1.) / px(1.);
        let popup_full_height = 110. + if has_description { 70. } else { 0. }
            + models.len().clamp(2, 7) as f32 * 30. + if search_shown { 46. } else { 0. };
        let popup_available_height = (window.viewport_size().height / px(1.) / popup_unit - 64.).max(1.);
        let popup_height_deficit = (popup_full_height - popup_available_height).max(0.);
        let fast_rail_height = (models.len().min(7) as f32 * 30. - 52. - popup_height_deficit).max(48.);
        let font_ratio = props.font_ratio;
        let popup_state = cx.entity();
        let harness_label = props.harness_label.clone();
        let mut columns = self.models()
            .iter()
            .flat_map(|model| {
                model
                    .get("reasoningEfforts")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
            })
            .filter_map(|level| level.get("id").and_then(Value::as_str).map(str::to_owned))
            .collect::<Vec<_>>();
        columns.sort_by_key(|id| (match id.as_str() {
            "normal" | "minimal" => 0,
            "low" => 0,
            "medium" => 1,
            "thinking" | "high" => 2,
            "xhigh" | "extra-high" | "extra_high" => 3,
            "pro" | "max" | "ultra" => 4,
            _ => 5,
        }, id.clone()));
        columns.dedup();
        // Fit narrow windows: shrink the name column first, then the effort
        // cells, before the popup can exceed the viewport width.
        let popup_available_width = (window.viewport_size().width / px(1.) / popup_unit - 16.).max(1.);
        let (name_width, matrix_width) = fitted_model_popup_columns(columns.len(), popup_available_width);
        let name_shrink = MODEL_POPUP_NAME_WIDTH - name_width;
        let cell_width = matrix_width / columns.len().max(1) as f32;
        let effort_color = |index: usize| [
            crate::custom_theme_render::ui(crate::custom_theme_render::dark(), "success").unwrap_or(0x38d39f),
            crate::custom_theme_render::ui(crate::custom_theme_render::dark(), "warning").unwrap_or(0xe3d147),
            crate::custom_theme_render::ui(crate::custom_theme_render::dark(), "warning").unwrap_or(0xf4a340),
            crate::custom_theme_render::ui(crate::custom_theme_render::dark(), "error").unwrap_or(0xef5a68),
            crate::custom_theme_render::ui(crate::custom_theme_render::dark(), "magenta").unwrap_or(0xd85be8),
        ][match columns.get(index).map(String::as_str).unwrap_or("low") {
            "normal" | "minimal" | "low" => 0, "medium" => 1, "thinking" | "high" => 2,
            "xhigh" | "extra-high" | "extra_high" => 3, "pro" | "max" | "ultra" => 4, _ => index.min(4),
        }];
        let headers = columns.iter().enumerate().map(|(index, id)| {
                let label = models
                    .iter()
                    .flat_map(|model| {
                        model
                            .get("reasoningEfforts")
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten()
                    })
                    .find(|level| level.get("id").and_then(Value::as_str) == Some(id.as_str()))
                    .and_then(|level| level.get("name").and_then(Value::as_str))
                    .unwrap_or(id);
                v_flex().w(popup_px(cell_width))
                    .items_center()
                    .gap_y(popup_px(2.))
                    .child(
                        div()
                            .w(popup_px(12.))
                            .h(popup_px(1.))
                            .bg(rgb(effort_color(index))),
                    )
                    .child(
                        div()
                            .max_w_full()
                            .truncate()
                            .text_size(popup_px(8. * font_ratio))
                            .when(id == caption_effort_id, |label| label.font_weight(FontWeight::SEMIBOLD))
                            .text_color(if id == caption_effort_id { foreground } else { secondary })
                            .child(label.to_owned()),
                    )
            });
        let mut content = v_flex()
            .id("composer-model-picker")
            .on_mouse_move(cx.listener(|state, event, _, cx| state.move_drag(event, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|state, _, _, cx| state.finish_drag(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|state, _, _, cx| state.finish_drag(cx)))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|state, event: &KeyDownEvent, _, cx| {
                if state.navigate(&event.keystroke.key, cx) { cx.stop_propagation(); }
            }))
            .debug_selector(|| "composer-model-picker".into())
            .w(popup_px(250. - name_shrink + matrix_width))
            .h(popup_px(110. + if has_description { 70. } else { 0. } + models.len().clamp(2, 7) as f32 * 30. + if search_shown { 46. } else { 0. })
                .min((window.viewport_size().height - popup_px(64.)).max(popup_px(1.))))
            .flex_shrink_0()
            .relative()
            .overflow_hidden()
            .popover_style(cx).bg(surface).border_color(edge)
            .rounded(popup_px(16.))
            .font_family(cx.theme().font_family.clone())
            .text_size(popup_px(12. * font_ratio))
            .child(
                h_flex()
                    .debug_selector(|| "model-picker-toolbar".into())
                    .w_full()
                    .flex_shrink_0()
                    .items_center()
                    .px(popup_px(22.))
                    .h(popup_px(60.))
                    .border_b_1()
                    .border_color(divider)
                    .child(
                        v_flex()
                            .w(popup_px(114. - name_shrink))
                            .flex_shrink_0()
                            .min_w_0()
                            .gap_y(popup_px(3.))
                            .child(div().font_weight(FontWeight::SEMIBOLD)
                                .text_size(popup_px(14. * font_ratio)).child("Model"))
                            .child(div().text_size(popup_px(10. * font_ratio))
                                .text_color(secondary).child(harness_label)),
                    )
                    .child(h_flex().w(popup_px(matrix_width)).flex_shrink_0().children(headers))
                    .child(
                        Button::new("model-picker-refresh")
                            .ml_auto()
                            .compact()
                            .ghost()
                            .icon(Icon::new(IconName::RefreshCw))
                            .accessibility_label("Refresh models")
                            .disabled(props.loading || props.disabled)
                            .on_click({
                                let refresh = self.host.refresh.clone();
                                move |_, _, cx| refresh(cx)
                            }),
                    )
                    .child(
                        div().debug_selector(|| "model-picker-close-control".into()).child(
                        Button::new("model-picker-close")
                            .compact()
                            .ghost()
                            .icon(Icon::new(IconName::X))
                            .accessibility_label("Close model picker")
                            .on_click({
                                let popup_state = popup_state.clone();
                                move |_, _, cx| {
                                    popup_state.update(cx, |state, cx| state.close(cx));
                                }
                            })),
                    ),
            );

        if props.disabled && !props.saving {
            content = content.child(model_note(
                "Model settings are unavailable for this chat.",
                font_ratio,
                cx,
            ));
        } else if props.loading && props.catalog.is_none() {
            content = content.child(model_note("Reading harness models…", font_ratio, cx));
        }
        if props.saving {
            content = content.child(model_note(
                format!(
                    "Model change queued · {}",
                    props.settings["model"]
                        .as_str()
                        .filter(|model| !model.is_empty())
                        .unwrap_or("Harness default")
                ),
                font_ratio,
                cx,
            ));
        }
        if let Some(error) = props.save_error.as_ref() {
            content = content.child(model_note(
                format!("Could not save model settings: {error}"),
                font_ratio,
                cx,
            ));
        }
        if let Some(error) = props.error.as_ref() {
            content = content.child(model_note(
                format!("Could not load models: {error}"),
                font_ratio,
                cx,
            ));
        }
        if let Some(warning) = props
            .catalog
            .as_ref()
            .and_then(|catalog| catalog.get("warning"))
            .and_then(Value::as_str)
            .filter(|warning| !warning.is_empty())
        {
            content = content.child(model_note(warning.to_owned(), font_ratio, cx));
        }

        if search_shown {
            content = content.child(
                div()
                    .px(popup_px(22.))
                    .pt(popup_px(10.))
                    .flex_shrink_0()
                    .debug_selector(|| "model-picker-search".into())
                    .child(
                        Input::new(&self.search)
                            .text_size(popup_px(12. * font_ratio))
                            .aria_label("Find a model"),
                    ),
            );
        }
        let drag_model = self.drag.as_ref().and_then(|drag| drag.model.as_deref());
        let drag_value = self.drag.as_ref().map(|drag| drag.value);
        let model_rows = models.iter().cloned().map(|model| {
            let id = model
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let name = model
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or(&id)
                .to_owned();
            // The owner's specialty note sits beside the model name; the
            // caption below always shows it in full.
            let name = match model.get("note").and_then(Value::as_str).filter(|note| !note.trim().is_empty()) {
                Some(note) => format!("{name} · {note}"),
                None => name,
            };
            let chosen = selected_id == id;
            let supported = model
                .get("reasoningEfforts")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let row_selector = format!("model-choice-{id}");
            let supported_columns = supported.iter().filter_map(|level| {
                let id = level["id"].as_str()?;
                columns.iter().position(|column| column == id)
            }).collect::<Vec<_>>();
            let first_column = supported_columns.iter().copied().min().unwrap_or(0);
            let last_column = supported_columns.iter().copied().max().unwrap_or(0);
            let selected_index = columns.iter().position(|column| column == &effort_id).unwrap_or(first_column);
            let hover_column = hovered_choice.as_ref().filter(|choice| choice.0 == id).and_then(|choice| columns.iter().position(|column| *column == choice.1));
            let rail_width = popup_px(((last_column.saturating_sub(first_column) + 1) as f32) * cell_width);
            let dragging = drag_model == Some(id.as_str());
            let stops: Vec<_> = supported_columns.iter().map(|column| ((*column as f32 + 0.5) * cell_width, columns[*column].clone())).collect();
            let target = if dragging { drag_value.unwrap_or(0.) } else { (selected_index as f32 + 0.5) * cell_width };
            let thumb_x = gpui_kit::base::spring(SharedString::from(format!("model-thumb-{id}")), target,
                cx.theme().motion_tokens().spring_control.with_damping(0.72), window, cx);
            let dots = (0..columns.len()).map(|column_index| {
                let level = supported.iter().find(|level| level["id"].as_str() == Some(columns[column_index].as_str()));
                let Some(level) = level else {
                    return div().w(popup_px(cell_width)).h(popup_px(28.)).flex().items_center().justify_center()
                        .bg(surface).text_color(secondary).child("–").into_any_element();
                };
                let level_id = level["id"].as_str().unwrap_or_default().to_owned();
                let level_name = level["name"].as_str().unwrap_or(&level_id).to_owned();
                let active = chosen && effort_id == level_id;
                let ghost = hovered_choice.as_ref().is_some_and(|choice| choice.0 == id && choice.1 == level_id) && !active;
                let default_ring = !active && model["defaultEffort"].as_str() == Some(level_id.as_str());
                let cell_model = id.clone();
                let popup_state = popup_state.clone();
                let hover_state = popup_state.clone();
                let hover_model = id.clone();
                let hover_effort = level_id.clone();
                let drag_stops = stops.clone();
                Button::new(SharedString::from(format!("model-effort-{id}-{level_id}"))).ghost().compact()
                    .w(popup_px(cell_width)).h(popup_px(28.)).role(Role::RadioButton).selected(false).disabled(props.disabled)
                    .accessibility_label(format!("{name}, {level_name}")).tooltip(format!("{name} · {level_name}"))
                    .child(div().w(popup_px(if ghost { 20. } else if default_ring { 8. } else { 5. })).h(popup_px(if ghost { 20. } else if default_ring { 8. } else { 5. })).rounded_full()
                        .when(active || ghost || default_ring, |dot| dot.border_2()).border_color(if active || ghost { rgb(effort_color(column_index)).into() } else { secondary.opacity(0.5) }).bg(if active { rgb(crate::custom_theme_render::ui(crate::custom_theme_render::dark(), "ink").unwrap_or(0xf3f7fa)).into() } else if ghost { cx.theme().muted.opacity(0.2) } else if default_ring { track } else { secondary.opacity(0.65).into() }))
                    .on_mouse_down(MouseButton::Left, move |event, _, cx| popup_state.update(cx, |state, cx| {
                        if state.props.disabled { return; }
                        let value = (column_index as f32 + 0.5) * cell_width;
                        state.drag = Some(PickerDrag { model: Some(cell_model.clone()), origin: event.position.x.as_f32(), start: value, value, stops: drag_stops.clone() });
                        state.hovered_choice = None;
                        cx.notify(); cx.stop_propagation();
                    }))
                    .on_hover(move |hovered, _, cx| { let _ = hover_state.update(cx, |state, cx| { let next = (*hovered).then(|| (hover_model.clone(), hover_effort.clone())); if state.hovered_choice != next { state.hovered_choice = next; cx.notify(); } }); })
                    .into_any_element()
            });
            let model_name = if supported.is_empty() {
                let state = popup_state.clone(); let model_id = id.clone();
                Button::new(SharedString::from(format!("model-no-effort-{id}"))).ghost().compact().label(name.clone()).disabled(props.disabled)
                    .accessibility_label(format!("{name}, default effort")).tooltip(format!("{name} · harness-selected effort"))
                    .on_click(move |_, _, cx| state.update(cx, |state, cx| state.choose_model_without_effort(model_id.clone(), cx))).into_any_element()
            } else { div().min_w_0().truncate().font_weight(if chosen { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM }).text_color(foreground).child(name.clone()).into_any_element() };
            let effort_controls = if supported.is_empty() || columns.is_empty() {
                div().w(popup_px(matrix_width)).h(popup_px(28.)).flex().items_center().text_color(secondary).child("Default effort").into_any_element()
            } else {
                div().relative().w(popup_px(matrix_width)).h(popup_px(28.))
                    .child(div().absolute().left(popup_px(first_column as f32 * cell_width)).top(popup_px(13.)).w(rail_width).h(popup_px(1.)).overflow_hidden().bg(secondary.opacity(0.18))
                            .when(chosen, |rail| rail.child(div().absolute().left(popup_px(6.)).top(popup_px(0.)).h(popup_px(1.)).w(popup_px((selected_index.saturating_sub(first_column) as f32 + 0.5) * cell_width - 6.)).rounded_full().overflow_hidden().flex().children((first_column..=selected_index).map(|cost| div().w(popup_px(cell_width)).flex_shrink_0().h_full().bg(rgb(effort_color(cost)).opacity(0.62)))))))
                    .when(hover_column.is_some() && !chosen, |area| area.child(
                        div().absolute().left(popup_px(first_column as f32 * cell_width + 6.))
                            .top(popup_px(13.)).h(popup_px(1.))
                            .w(popup_px((hover_column.unwrap_or(first_column).saturating_sub(first_column) as f32 + 0.5) * cell_width - 6.))
                            .rounded_full().border_1().border_dashed()
                            .border_color(rgb(effort_color(hover_column.unwrap_or(first_column))).opacity(0.6))))
                    .child(div().size_full().flex().children(dots))
                    .when(chosen || dragging, |area| area.child(div().absolute().left(popup_px(thumb_x - 10.)).top(popup_px(4.)).size(popup_px(20.)).rounded_full().border_2().border_color(rgb(effort_color(selected_index))).bg(rgb(crate::custom_theme_render::ui(crate::custom_theme_render::dark(), "ink").unwrap_or(0xf3f7fa)))))
                    .into_any_element()
            };
            h_flex()
                .w_full()
                .flex_shrink_0()
                .debug_selector(move || row_selector.clone())
                .h(popup_px(30.))
                .items_center()
                .child(
                    div().w(popup_px(name_width)).flex_shrink_0().pl(popup_px(22.))
                        .min_w_0()
                        .child(model_name),
                )
                .child(effort_controls)
                .into_any_element()
        }).collect::<Vec<_>>();

        if props.catalog.is_some() && self.models().is_empty() {
            content = content.child(model_note(
                "This harness does not provide a model catalog. The existing model is unchanged."
                    .to_owned(),
                font_ratio,
                cx,
            ));
        } else if !self.models().is_empty() && models.is_empty() {
            content = content.child(model_note("No models match this search.", font_ratio, cx));
        } else if !models.is_empty() {
            content = content
                .child(
                    div()
                        .id("model-picker-model-list")
                        .track_scroll(&self.model_scroll)
                        .on_scroll_wheel(cx.listener(|state, event: &ScrollWheelEvent, _, cx| {
                            if state.models().len() > 10 && !state.search_visible && state.model_scroll.offset().y >= px(-1.) && event.delta.pixel_delta(px(20.)).y > px(2.) {
                                state.search_visible = true; cx.notify();
                            }
                        }))
                        .debug_selector(|| "model-picker-model-list".into())
                        .role(Role::RadioGroup)
                        .aria_label("Model and thinking level")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap_y(popup_px(0.))
                        .children(model_rows),
                );
        }

        let supports_fast = selected_model
            .as_ref()
            .and_then(|model| model.get("supportsFast"))
            .and_then(Value::as_bool)
            == Some(true);
        {
            let fast_description = selected_model
                .as_ref()
                .and_then(|model| model.get("fastDescription"))
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
                .unwrap_or("Faster responses with increased usage.")
                .to_owned();
            let popup_state = popup_state.clone();
            let fast_on = fast_selected(&props.settings);
            let travel = (fast_rail_height - 40.).max(0.);
            let target = self.drag.as_ref().filter(|drag| drag.model.is_none()).map(|drag| drag.value)
                .unwrap_or(if fast_on { 0. } else { travel });
            let thumb_y = gpui_kit::base::spring("fast-toggle-thumb", target,
                cx.theme().motion_tokens().spring_control.with_damping(0.72), window, cx);
            let fast_button = v_flex().debug_selector(|| "model-picker-fast".into()).w(popup_px(50.)).gap_y(popup_px(6.)).items_center()
                .opacity(if supports_fast { 1. } else { 0.4 })
                .child(div().text_size(popup_px(9. * font_ratio)).text_color(secondary).child("FAST"))
                .child(div().id("fast-mode-drag").w(popup_px(50.)).h(popup_px(fast_rail_height))
                    .relative().rounded_full().border_1().border_color(edge).bg(track)
                    .aria_label("Fast mode: drag up to enable, down to disable")
                    .on_mouse_down(MouseButton::Left, move |event, _, cx| popup_state.update(cx, |state, cx| {
                        if state.props.disabled || !supports_fast { return; }
                        state.drag = Some(PickerDrag { model: None, origin: event.position.y.as_f32(), start: target, value: target,
                            stops: vec![(0., "on".into()), (travel, "off".into())] });
                        cx.notify(); cx.stop_propagation();
                    }))
                    .child(div().absolute().top(popup_px(18.)).bottom(popup_px(18.)).left(popup_px(24.)).w(popup_px(1.)).bg(edge.opacity(0.3)))
                    .child(div().absolute().left(popup_px(7.)).top(popup_px(3. + thumb_y)).size(popup_px(34.))
                        .rounded_full().border_2().border_color(edge).bg(if fast_on { rgb(crate::custom_theme_render::ui(crate::custom_theme_render::dark(), "cyan").or_else(|| crate::design::monarchy_colors().map(|theme| theme.cyan)).unwrap_or(0x32c8ff)).into() } else { secondary })
                        .flex().items_center().justify_center().text_color(track)
                        .child(Icon::default().data(icon_assets::Zap.1).with_size(popup_px(15.)))));
            content = content.child(h_flex().absolute().right(popup_px(20.)).top(popup_px(if search_shown { 110. } else { 64. })).mb(popup_px(16.)).child(fast_button));
        }

        if let Some(model) = caption_model.as_ref().filter(|_| has_description) {
            let model_name = model.get("name").and_then(Value::as_str).unwrap_or("Model");
            let effort_name = caption_effort
                .and_then(|level| level.get("name"))
                .and_then(Value::as_str)
                .unwrap_or(caption_effort_id);
            let specialty = model.get("note").and_then(Value::as_str).filter(|note| !note.trim().is_empty()).map(|note| format!("Specialty: {note}."));
            let description = [
                specialty.as_deref(),
                model.get("description").and_then(Value::as_str),
                caption_effort.and_then(|level| level.get("description")).and_then(Value::as_str),
            ].into_iter().flatten().filter(|text| !text.is_empty()).collect::<Vec<_>>().join(" ");
            // A fixed viewport keeps the matrix and popup anchored as preview text changes.
            content = content.child(v_flex().id("model-preview-caption").mx(popup_px(22.)).mb(popup_px(10.)).w_auto().h(popup_px(20. + 48. * font_ratio)).flex_shrink_0().overflow_y_scroll().px(popup_px(12.)).pt(popup_px(8.)).pb(popup_px(16.)).text_size(popup_px(10. * font_ratio))
                    .rounded(popup_px(10.))
                    .bg(track.opacity(0.65))
                    .border_1()
                    .border_color(edge)
                    .gap_y(popup_px(2.))
                    .child(h_flex().gap_x(popup_px(6.)).font_weight(FontWeight::SEMIBOLD).child(model_name.to_owned()).child("·").child(div().text_color(foreground).child(effort_name.to_owned())).when(fast_selected(&props.settings), |row| row.child(div().px(popup_px(6.)).rounded(popup_px(3.)).bg(rgb(crate::custom_theme_render::ui(crate::custom_theme_render::dark(), "cyan").or_else(|| crate::design::monarchy_colors().map(|theme| theme.cyan)).unwrap_or(0x32c8ff)).opacity(0.15)).text_color(rgb(crate::custom_theme_render::ui(crate::custom_theme_render::dark(), "cyan").or_else(|| crate::design::monarchy_colors().map(|theme| theme.cyan)).unwrap_or(0x32c8ff))).child("Fast"))).when(hovered_choice.is_some(), |row| row.child(div().ml_auto().px(popup_px(6.)).rounded(popup_px(3.)).bg(cx.theme().muted).text_size(popup_px(10. * font_ratio)).child("Preview"))))
                    .when(!description.is_empty(), |this| {
                        this.child(
                            div()
                                .text_color(secondary)
                                .text_size(popup_px(9. * font_ratio)).line_height(popup_px(13. * font_ratio))
                                .child(description.clone()),
                        )
                    }));
        }

        {
            let popup_state = popup_state.clone();
            content = content.child(
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px(popup_px(22.))
                    .py(popup_px(12.))
                    .justify_between()
                    .border_t_1()
                    .border_color(divider)
                    .pt(popup_px(8.))
                    .child(
                        Button::new("model-picker-reset-defaults")
                            .flex_shrink_0()
                            .compact()
                            .text()
                            .text_size(popup_px(11. * font_ratio))
                            .icon(Icon::new(IconName::RefreshCw)).label("Use harness defaults")
                            .disabled(props.disabled)
                            .accessibility_label("Use harness defaults")
                            .on_click(move |_, _, cx| {
                                popup_state.update(cx, |state, cx| {
                                    if !state.props.disabled {
                                        state.draft = Some(json!({"model":"","reasoningEffort":null,"fastMode":null}));
                                        state.hovered_choice = None;
                                        cx.notify();
                                    }
                                });
                            }),
                    )
                    .child(
                        div()
                            .text_size(popup_px(11. * font_ratio))
                            .text_color(secondary)
                            .child(props.applies_label.clone()),
                    ),
            );
        }
        content
    }
}

#[cfg(feature = "visual-export")]
pub(crate) fn model_picker_preview(window: &mut Window, cx: &mut App) -> AnyView {
    let task_id = "model-picker-preview".to_owned();
    let catalog = json!({
        "current":{"model":"gpt-6-sol"},
        "models":[
            {"id":"gpt-6-astra","name":"GPT 6 Astra","description":"Advanced reasoning for complex tasks.","supportsFast":true,"fastDescription":"Fast responses with increased usage.","reasoningEfforts":[{"id":"low","name":"Low","description":"Fast reasoning for straightforward tasks."},{"id":"medium","name":"Medium","description":"Balanced reasoning depth and speed."},{"id":"high","name":"High","description":"Greater reasoning depth for complex problems."},{"id":"xhigh","name":"Extra high","description":"Longer reasoning for demanding work."},{"id":"pro","name":"Pro","description":"Maximum reasoning depth."}]},
            {"id":"gpt-6-sol","name":"GPT 6 Sol","description":"Previous generation workhorse model.","defaultEffort":"high","supportsFast":true,"reasoningEfforts":[{"id":"low","name":"Low","description":"Fast reasoning for straightforward tasks."},{"id":"medium","name":"Medium","description":"Balanced reasoning depth and speed."},{"id":"high","name":"High","description":"Greater reasoning depth for complex problems."},{"id":"xhigh","name":"Extra high","description":"Longer reasoning for demanding work."}]},
            {"id":"gpt-6-luna","name":"GPT 6 Luna","description":"Fast and affordable for easier tasks.","supportsFast":true,"reasoningEfforts":[{"id":"low","name":"Low","description":"Fast reasoning for straightforward tasks."},{"id":"medium","name":"Medium","description":"Balanced depth and speed."},{"id":"high","name":"High","description":"Greater reasoning depth for complex problems."}]},
            {"id":"gpt-5.6-sol","name":"GPT 5.6 Sol","description":"Previous generation workhorse model.","supportsFast":false,"reasoningEfforts":[{"id":"low","name":"Low","description":"Fast reasoning for straightforward tasks."},{"id":"medium","name":"Medium","description":"Balanced reasoning depth and speed."},{"id":"high","name":"High","description":"Greater reasoning depth for complex problems."},{"id":"xhigh","name":"Extra high","description":"Longer reasoning for demanding work."}]}
        ]
    });
    let pane = ModelPopupHost::new(|_, _| {}, |_| {}, |_| {});
    cx.new(|cx| ModelPopupState::new(ModelPickerProps {
        task_id, harness_label: "Codex harness".to_owned(), applies_label: "Applies to the next turn".to_owned(), open_generation: 0, font_ratio: 1., saving: false, save_error: None, catalog: Some(catalog),
        settings: json!({"model":"gpt-6-sol","reasoningEffort":"high","fastMode":false}), loading: false, error: None, disabled: false,
    }, pane, window, cx)).into()
}

pub(super) fn model_menu(
    pane: &ComposerFooterPane,
    trigger: Button,
    _palette: design::Palette,
    _window: &mut Window,
    cx: &mut Context<ComposerFooterPane>,
) -> AnyElement {
    let Some(task) = pane.selected_task() else {
        return trigger.into_any_element();
    };
    let task_id = pane.task_id.clone();
    let props = ModelPickerProps {
        task_id: pane.task_id.clone(),
        harness_label: task["provider"]
            .as_str()
            .map(|provider| {
                format!("{} harness", if provider == "codex" { "Codex" } else { provider })
            })
            .unwrap_or_else(|| "Harness".to_owned()),
        applies_label: "Applies to the next turn".to_owned(),
        open_generation: pane.model_menu_open_generation,
        font_ratio: interface_font_ratio(&pane.snapshot),
        saving: pane.model_save.desired.is_some(),
        save_error: pane
            .model_save
            .error
            .clone()
            .or_else(|| pane.save_error.clone()),
        catalog: pane.catalog.clone(),
        settings: pane.selected_settings(&task),
        loading: pane.catalog_loading,
        error: pane.catalog_error.clone(),
        disabled: pane.model_disabled(),
    };
    let is_open = pane.model_menu_open;
    let entity = cx.entity();
    let host = {
        let apply_pane = entity.clone();
        let apply_task = task_id.clone();
        let close_pane = entity.clone();
        let close_task = task_id.clone();
        let refresh_pane = entity.clone();
        let refresh_task = task_id.clone();
        ModelPopupHost::new(
            move |next, cx| {
                apply_pane.update(cx, |pane, cx| {
                    if pane.task_id != apply_task || pane.model_disabled() { return; }
                    let Some(task) = pane.selected_task() else { return; };
                    let Some(next) = validated_model_settings(next, pane.catalog.as_ref()) else { return; };
                    if pane.selected_settings(&task) != next { pane.save_model(next, cx); }
                });
            },
            move |cx| {
                close_pane.update(cx, |pane, cx| {
                    if pane.task_id == close_task {
                        pane.model_menu_open = false;
                        cx.notify();
                    }
                });
            },
            move |cx| {
                refresh_pane.update(cx, |pane, cx| {
                    if pane.task_id == refresh_task {
                        pane.refresh_catalog(true, cx);
                    }
                });
            },
        )
    };
    let on_open_change = {
        let entity = entity.clone();
        move |open: bool, cx: &mut App| {
            let _ = entity.update(cx, |pane, cx| {
                if pane.task_id == task_id { pane.set_model_picker_open(open, cx); }
            });
        }
    };
    model_popover(props, host, entity.entity_id(), is_open, on_open_change, trigger)
}

fn model_popover(
    props: ModelPickerProps,
    host: ModelPopupHost,
    owner: EntityId,
    is_open: bool,
    on_open_change: impl Fn(bool, &mut App) + 'static,
    trigger: Button,
) -> AnyElement {
    let state_key = format!("composer-model-selection-panel-{owner}-{}", props.task_id);
    let panel_slot: Rc<RefCell<Option<Entity<ModelPopupState>>>> =
        Rc::new(RefCell::new(None));
    Popover::new(SharedString::from(format!(
        "composer-model-selection-popover-{owner}"
    )))
    .appearance(false)
    .trigger(trigger)
    .anchor(Anchor::BottomRight)
    .open(is_open)
    .on_open_change({
        let panel_slot = panel_slot.clone();
        move |open, _, cx| {
            if !*open {
                if let Some(panel) = panel_slot.borrow().clone() {
                    panel.update(cx, |state, cx| state.apply_draft(cx));
                }
            }
            on_open_change(*open, cx);
        }
    })
    .overlay_closable(true)
    .content(move |_, window, cx| {
        let props = props.clone();
        let host = host.clone();
        let factory_props = props.clone();
        let factory_host = host.clone();
        let panel = window.use_keyed_state(
            SharedString::from(state_key.clone()),
            cx,
            move |window, panel_cx| {
                ModelPopupState::new(factory_props, factory_host, window, panel_cx)
            },
        );
        *panel_slot.borrow_mut() = Some(panel.clone());
        panel.update(cx, |state, panel_cx| {
            state.set_props(props, host, window, panel_cx)
        });
        panel
    })
    .into_any_element()
}

/// Inputs for the core model/effort/fast-mode popup on an unsent draft.
pub(crate) struct DraftModelMenu {
    pub owner: EntityId,
    pub open: bool,
    pub open_generation: u64,
    pub font_ratio: f32,
    pub catalog: Option<Value>,
    /// `{"model","reasoningEffort","fastMode"}` of the draft's local selection.
    pub settings: Value,
    pub loading: bool,
    pub error: Option<String>,
    pub disabled: bool,
    pub provider: Option<String>,
}

/// The same retained popup as a chat composer, bound to a draft. The host's
/// `apply` changes only the draft's local selection; no task is written.
pub(crate) fn draft_model_menu(
    menu: DraftModelMenu,
    host: ModelPopupHost,
    on_open_change: impl Fn(bool, &mut App) + 'static,
    trigger: Button,
) -> AnyElement {
    let props = ModelPickerProps {
        task_id: format!("draft:{}", menu.owner),
        harness_label: menu
            .provider
            .as_deref()
            .map(|provider| {
                format!("{} harness", if provider == "codex" { "Codex" } else { provider })
            })
            .unwrap_or_else(|| "Harness".to_owned()),
        applies_label: "Applies when you send".to_owned(),
        open_generation: menu.open_generation,
        font_ratio: menu.font_ratio,
        saving: false,
        save_error: None,
        catalog: menu.catalog,
        settings: model_save_queue::normalized(&menu.settings),
        loading: menu.loading,
        error: menu.error,
        disabled: menu.disabled,
    };
    model_popover(props, host, menu.owner, menu.open, on_open_change, trigger)
}

#[cfg(test)]
mod effort_slider_tests {
    use super::{effort_slider_state, fitted_model_popup_columns, interface_font_ratio, permission_choice_icon};
    use ::core::prelude::v1::test;

    #[test]
    fn permission_choices_use_distinct_native_svg_icons() {
        let read = permission_choice_icon("read-only");
        let edit = permission_choice_icon("auto-approve-edits");
        let full = permission_choice_icon("full-access");
        assert_ne!(read, edit);
        assert_ne!(edit, full);
        assert_ne!(read, full);
        for icon in [read, edit, full] {
            assert!(std::str::from_utf8(icon).unwrap().contains("<svg"));
        }
    }

    #[test]
    fn menu_font_tracks_interface_settings_with_default_and_bounds() {
        assert_eq!(interface_font_ratio(&serde_json::json!({})), 1.);
        assert_eq!(
            interface_font_ratio(&serde_json::json!({"settings":{"interfaceFontSize":21}})),
            1.5
        );
        assert_eq!(
            interface_font_ratio(&serde_json::json!({"settings":{"interfaceFontSize":100}})),
            32. / 14.
        );
        assert_eq!(
            interface_font_ratio(&serde_json::json!({"settings":{"interfaceFontSize":1}})),
            8. / 14.
        );
    }
    use gpui_kit::component::slider::SliderValue;
    use serde_json::json;

    #[test]
    fn model_popup_columns_fit_narrow_windows() {
        // Wide windows keep the designed widths.
        assert_eq!(fitted_model_popup_columns(5, 1000.), (136., 300.));
        assert_eq!(fitted_model_popup_columns(1, 1000.), (136., 120.));
        // A 480px window at 125% scale leaves 368 design px: the name column
        // shrinks first, then the cells, and the popup fits exactly.
        let (name, matrix) = fitted_model_popup_columns(5, 368.);
        assert_eq!(name, 96.);
        assert!((250. - (136. - name) + matrix - 368.).abs() < 0.01);
        // Cells never collapse below the clickable minimum.
        assert_eq!(fitted_model_popup_columns(5, 100.), (96., 150.));
    }

    #[test]
    fn zero_or_one_effort_level_has_no_degenerate_slider() {
        assert!(effort_slider_state(&[], 0).is_none());
        assert!(effort_slider_state(&[json!({"id":"low"})], 0).is_none());
    }

    #[test]
    fn multiple_effort_levels_map_to_ordered_integer_indices() {
        let levels = [
            json!({"id":"low"}),
            json!({"id":"mid"}),
            json!({"id":"high"}),
        ];
        let state = effort_slider_state(&levels, 1).expect("multiple levels have a slider");

        assert_eq!(state.min_value(), 0.);
        assert_eq!(state.max_value(), 2.);
        assert_eq!(state.value(), SliderValue::Single(1.));
        assert_eq!(state.step_value(), 1.);
    }
}

#[cfg(all(test, feature = "visual-export"))]
mod native_model_popup_tests {
    use super::{ComposerFooterPane, model_menu, permissions_menu};
    use ::core::prelude::v1::test;
    use gpui::InteractiveElement as _;
    use gpui_kit::component::button::{Button, ButtonVariants as _};
    use gpui_kit::{
        AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
        TestAppContext, Window, div, px, size,
    };
    use monitter_lib::experimental_desktop::DesktopService;
    use serde_json::json;
    use std::rc::Rc;

    struct BottomComposer {
        pane: Entity<ComposerFooterPane>,
    }
    impl Render for BottomComposer {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let palette =
                crate::design::palette(&json!({"theme":"dark"}), gpui_kit::WindowAppearance::Dark);
            let menu = self.pane.update(cx, |pane, cx| {
                model_menu(
                    pane,
                    Button::new("fixture-model-trigger").label("Model"),
                    palette,
                    window,
                    cx,
                )
            });
            div()
                .size_full()
                .flex()
                .flex_col()
                .justify_end()
                .items_end()
                .p(px(16.))
                .child(
                    div()
                        .debug_selector(|| "bottom-composer-trigger".into())
                        .child(menu),
                )
        }
    }
    #[gpui_kit::test]
    fn model_popup_bottom_composer_retains_usable_viewport_and_search(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let pane_slot = std::rc::Rc::new(std::cell::RefCell::new(None));
        let slot = pane_slot.clone();
        let (_, visual) = cx.add_window_view(move |window, cx| {
            let pane = cx.new(|_| ComposerFooterPane {
                service: DesktopService::disconnected_for_ui_fixture(),
                snapshot: json!({"settings":{"interfaceFontSize":14},"tasks":[{"id":"popup-task","provider":"codex","status":"idle","archived":false,"model":"model-0"}],"agents":[]}).into(),
                task_id: "popup-task".into(), context_cleared_at: None,
                catalog: Some(json!({"current":{"model":"model-0"},"models":(0..12).map(|index| json!({"id":format!("model-{index}"),"name":format!("Model {index}"),"description":"A model supplied by the loaded catalog.","supportsFast":true,"reasoningEfforts":[{"id":"low","name":"Low","description":"Fast reasoning for straightforward tasks."},{"id":"medium","name":"Medium"},{"id":"high","name":"High","description":"More reasoning for difficult tasks."},{"id":"xhigh","name":"Extra high"},{"id":"max","name":"Max"}]})).collect::<Vec<_>>()})),
                usage_overview: None, session_cost: None, session_unit: Default::default(), catalog_loading: false, usage_loading: false, saving: false, model_save: Default::default(), model_save_queues: Default::default(), busy: false,
                catalog_error: None, usage_error: None, save_error: None, permission_display_draft: None, model_menu_open: false, permissions_menu_open: false, model_menu_open_generation: 0,
                catalog_generation: 0, usage_refresh: Default::default(), usage_clock: std::time::Instant::now(), save_generation: 0,
                observed_task_marker: None, composed_palette: None, available_width_design: None, retained_height: None,
            });
            *slot.borrow_mut() = Some(pane.clone());
            let harness = cx.new(|_| BottomComposer { pane });
            gpui_kit::component::Root::new(harness, window, cx)
        });
        visual.simulate_resize(size(px(1000.), px(800.)));
        visual.update(|window, cx| window.draw(cx).clear(cx));
        let trigger = visual.debug_bounds("bottom-composer-trigger").unwrap();
        assert!(trigger.top() > px(700.));
        visual.simulate_click(trigger.center(), Default::default());
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
        let panel = visual
            .debug_bounds("composer-model-picker")
            .expect("full retained popover opened");
        assert!(panel.size.height >= px(300.), "popup collapsed: {panel:?}");
        assert!(panel.top() >= px(0.) && panel.bottom() <= px(800.));
        assert_eq!(panel.size.width, super::popup_px(550.), "wide layout retains its original width");
        visual.simulate_resize(size(px(480.), px(800.)));
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
        let narrow = visual.debug_bounds("composer-model-picker").unwrap();
        let fast = visual.debug_bounds("model-picker-fast").unwrap();
        let toolbar = visual.debug_bounds("model-picker-toolbar").unwrap();
        let close = visual.debug_bounds("model-picker-close-control").unwrap();
        assert!(close.left() >= narrow.left() && close.right() <= narrow.right(), "{close:?}");
        assert!(narrow.left() >= px(0.) && narrow.right() <= px(480.), "{narrow:?}");
        assert!(fast.left() >= narrow.left() && fast.right() <= narrow.right(), "{fast:?}");
        assert_eq!(toolbar.size.width, narrow.size.width);
        visual.simulate_resize(size(px(1000.), px(800.)));
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
        assert!(
            visual.debug_bounds("model-picker-header").is_none(),
            "redundant title block removed"
        );
        let toolbar = visual
            .debug_bounds("model-picker-toolbar")
            .expect("model toolbar visible");
        assert!(toolbar.top() >= panel.top() && toolbar.bottom() <= panel.bottom());
        assert!(visual.debug_bounds("model-picker-search").is_none(), "search starts hidden");
        let list = visual.debug_bounds("model-picker-model-list").unwrap();
        visual.simulate_event(gpui_kit::ScrollWheelEvent {
            position: list.center(), delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(40.))), ..Default::default()
        });
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
        let search = visual.debug_bounds("model-picker-search").expect("pulling down reveals search");
        let panel = visual.debug_bounds("composer-model-picker").unwrap();
        let toolbar = visual.debug_bounds("model-picker-toolbar").unwrap();
        let list = visual
            .debug_bounds("model-picker-model-list")
            .expect("models visible");
        let first = visual
            .debug_bounds("model-choice-model-0")
            .expect("first model hitbox");
        assert!(
            search.size.height >= px(24.)
                && search.top() >= panel.top()
                && search.bottom() <= panel.bottom()
        );
        assert!(
            list.size.height > panel.size.height * 0.3 && list.bottom() <= panel.bottom(),
            "models should occupy most of the menu: list={list:?}, panel={panel:?}"
        );
        assert!(first.size.height >= px(28.) && first.bottom() <= list.bottom());
        let first_top = first.top();
        visual.simulate_event(gpui_kit::ScrollWheelEvent {
            position: list.center(),
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-180.))),
            ..Default::default()
        });
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
        let shifted = visual
            .debug_bounds("model-choice-model-0")
            .expect("retained first model");
        assert!(
            shifted.top() < first_top,
            "model list must scroll independently"
        );
        assert_eq!(
            visual.debug_bounds("model-picker-toolbar").unwrap(),
            toolbar,
            "scrolling model choices must keep controls in place"
        );
        visual.simulate_click(search.center(), Default::default());
        visual.simulate_input("Model 7");
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
        assert!(visual.debug_bounds("model-choice-model-0").is_none());
        assert!(visual.debug_bounds("model-choice-model-7").is_some());
        // Native close/reopen must start with all choices, while a refresh in
        // the same opening continues to preserve a usable search query.
        visual.simulate_click(gpui::point(px(10.), px(10.)), Default::default());
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
        let trigger = visual
            .debug_bounds("bottom-composer-trigger")
            .expect("trigger rendered");
        visual.simulate_click(trigger.center(), Default::default());
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
        for selector in [
            "model-choice-model-0",
            "model-choice-model-1",
            "model-choice-model-2",
            "model-choice-model-3",
            "model-choice-model-4",
            "model-choice-model-5",
            "model-choice-model-6",
            "model-choice-model-7",
        ] {
            assert!(
                visual.debug_bounds(selector).is_some(),
                "new opening resets search for {selector}"
            );
        }
        assert!(visual.debug_bounds("model-picker-search").is_none(), "reopening hides search");
        let list = visual.debug_bounds("model-picker-model-list").unwrap();
        visual.simulate_event(gpui_kit::ScrollWheelEvent {
            position: list.center(), delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(40.))), ..Default::default()
        });
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
        let search = visual.debug_bounds("model-picker-search").expect("search can be revealed again");
        visual.simulate_click(search.center(), Default::default());
        visual.simulate_input("Model 7");
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
        assert!(visual.debug_bounds("model-choice-model-0").is_none());
        visual.simulate_resize(size(px(650.), px(460.)));
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
        let small = visual.debug_bounds("composer-model-picker").unwrap();
        assert!(
            small.size.height > px(250.) && small.size.height <= px(396.),
            "{small:?}"
        );
        assert!(small.top() >= px(0.) && small.bottom() <= px(460.));
        let pane = pane_slot.borrow().clone().expect("fixture pane");
        let generation = pane.read_with(visual, |pane, _| pane.catalog_generation);
        assert_eq!(generation, 2, "each opening revalidates once");
        visual.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(
            pane.read_with(visual, |pane, _| pane.catalog_generation),
            generation,
            "ordinary renders cannot refetch the catalog"
        );
        pane.update(visual, |pane, cx| {
            pane.catalog = Some(json!({"current":{"model":"model-0"},"models":(0..3).map(|index|
                json!({"id":format!("model-{index}"),"name":format!("Model {index}"),"description":"Refreshed catalog."})).collect::<Vec<_>>()}));
            cx.notify();
        });
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
        assert!(
            visual.debug_bounds("model-picker-search").is_none(),
            "small catalogs hide search"
        );
        for selector in [
            "model-choice-model-0",
            "model-choice-model-1",
            "model-choice-model-2",
        ] {
            assert!(
                visual.debug_bounds(selector).is_some(),
                "hidden old search must not exclude refreshed {selector}"
            );
        }
        pane.read_with(visual, |pane, _| {
            assert_eq!(pane.snapshot["tasks"][0]["model"], "model-0");
            assert_eq!(
                pane.save_generation, 0,
                "refresh cannot save model settings"
            );
            assert!(!pane.saving);
        });
    }
    struct BottomPermissions {
        pane: Entity<ComposerFooterPane>,
    }
    impl Render for BottomPermissions {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let palette =
                crate::design::palette(&json!({"theme":"dark"}), gpui_kit::WindowAppearance::Dark);
            let menu = self.pane.update(cx, |pane, cx| {
                permissions_menu(
                    pane,
                    Button::new("fixture-permissions-trigger").label("Read only"),
                    palette,
                    window,
                    cx,
                )
            });
            div()
                .size_full()
                .flex()
                .flex_col()
                .justify_end()
                .items_end()
                .p(px(16.))
                .child(
                    div()
                        .debug_selector(|| "bottom-permissions-trigger".into())
                        .child(menu),
                )
        }
    }
    #[gpui_kit::test]
    fn permissions_popup_uses_single_level_track_without_writing_on_open(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let mut retained = None;
        let (_, visual) = cx.add_window_view(|window, cx| {
            let pane = cx.new(|_| ComposerFooterPane {
                service: DesktopService::disconnected_for_ui_fixture(),
                snapshot: json!({"settings":{"interfaceFontSize":14},"tasks":[{"id":"permission-task","provider":"codex","status":"running","archived":false,"sandbox":"read-only"}],"agents":[]}).into(),
                task_id: "permission-task".into(), context_cleared_at: None, catalog: None, usage_overview: None, session_cost: None, session_unit: Default::default(),
                catalog_loading: false, usage_loading: false, saving: false, model_save: Default::default(), model_save_queues: Default::default(), busy: false,
                catalog_error: None, usage_error: None, save_error: None, permission_display_draft: None, model_menu_open: false, permissions_menu_open: false, model_menu_open_generation: 0,
                catalog_generation: 0, usage_refresh: Default::default(), usage_clock: std::time::Instant::now(), save_generation: 0,
                observed_task_marker: None, composed_palette: None, available_width_design: None, retained_height: None,
            });
            retained = Some(pane.clone());
            let fixture = cx.new(|_| BottomPermissions { pane });
            gpui_kit::component::Root::new(fixture, window, cx)
        });
        visual.simulate_resize(size(px(1000.), px(800.)));
        visual.update(|window, cx| window.draw(cx).clear(cx));
        let trigger = visual.debug_bounds("bottom-permissions-trigger").unwrap();
        visual.simulate_click(trigger.center(), Default::default());
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
        let panel = visual
            .debug_bounds("composer-permission-picker")
            .expect("permission level track");
        assert!(
            (super::popup_px(280.)..=super::popup_px(370.)).contains(&panel.size.width),
            "permission picker width at the active interface scale: {panel:?}",
        );
        assert!(panel.top() >= px(0.) && panel.bottom() <= px(800.));
        visual.read(|cx| {
            let pane = retained.as_ref().unwrap().read(cx);
            assert_eq!(pane.snapshot["tasks"][0]["sandbox"], "read-only");
            assert!(
                !pane.saving && pane.save_generation == 0,
                "opening never sends permission writes"
            );
        });
    }
}

#[cfg(test)]
mod curation_note_tests {
    use super::model_choices;
    use serde_json::json;

    #[test]
    fn freehand_groups_advertised_levels_by_model_and_restores_selection() {
        let catalog = json!({"models":[{"id":"a/b","name":"A"},{"id":"other"},
            {"id":"freehand-acp/effort/low/a/b","description":"Freehand effort"},
            {"id":"freehand-acp/effort/max/a/b","description":"Freehand default effort"},
            {"id":"freehand-acp/fast/max/a/b","description":"Freehand fast effort"},
            {"id":"freehand-acp/fast/low/a/b","description":"Freehand fast effort"}]});
        let rows = model_choices(Some(&catalog));
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["defaultEffort"], "max");
        assert_eq!(rows[0]["supportsFast"], true);
        assert_eq!(super::variant_effort(&rows[0], &catalog["models"][4]["id"]), Some("max"));
        assert_eq!(rows[0]["reasoningEfforts"][0]["id"], "low");
        assert_eq!(super::variant_effort(&rows[0], &catalog["models"][3]["id"]), Some("max"));
        assert!(rows[1]["reasoningEfforts"].is_null());
    }

    #[::core::prelude::v1::test]
    fn notes_attach_to_matching_models_without_changing_descriptions() {
        let catalog = json!({
            "models":[{"id":"a","name":"A","description":"Provider text"},{"id":"b","name":"B","description":"Other"}],
            "curation":{"scope":"s","entries":[{"modelId":"a","enabled":true,"note":"Design concepting"},{"modelId":"b","enabled":true,"note":null},{"modelId":"gone","enabled":true,"note":"stale"}]}
        });
        let choices = model_choices(Some(&catalog));
        assert_eq!(choices[0]["note"], "Design concepting");
        assert_eq!(choices[0]["description"], "Provider text");
        assert!(choices[1].get("note").is_none() || choices[1]["note"].is_null());
        assert_eq!(choices.len(), 2);
    }
}
