//! Native preferences and real task-scoped harness model catalogs.
use crate::workspace_windows::DesktopContextExt as _;
use super::*;
#[path = "lan_settings.rs"]
mod lan_settings;
use gpui_kit::component::{
    ActiveTheme as _, Selectable as _, IndexPath, Theme, ThemeMode,
    select::{Select, SelectState, SelectEvent},
    color_picker::{ColorPickerState, ColorPickerEvent},
    slider::{Slider, SliderEvent, SliderState},
};
use monitter_lib::experimental_desktop::{NativeAppearance, NativeTileTheme};
use std::collections::HashSet;
use gpui_kit::{ScrollAnchor, ScrollHandle};
#[path = "native_appearance.rs"]
pub(super) mod native_appearance;
#[path = "settings_appearance.rs"]
mod settings_appearance;
#[path = "settings_general.rs"]
mod settings_general;
#[path = "settings_services.rs"]
mod settings_services;
#[path = "settings_frame.rs"]
mod settings_frame;
#[path = "settings_navigation.rs"]
mod settings_navigation;
#[path = "settings_shell.rs"]
mod settings_shell;
#[path = "settings_design.rs"]
pub(crate) mod settings_design;
#[path = "settings_work_history.rs"]
mod settings_work_history;
#[path = "settings_search.rs"]
mod settings_search;

static SETTINGS_FONT_BITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(14_f32.to_bits());
/// Settings use the interface font size, independent of the workspace's 16px rem grid.
pub(crate) fn settings_text_size(ratio: f32) -> Pixels {
    gpui_kit::px(f32::from_bits(SETTINGS_FONT_BITS.load(std::sync::atomic::Ordering::Relaxed)) * ratio)
}
pub(super) fn settings_hint(text: impl Into<SharedString>, palette: Palette) -> Div {
    settings_design::hint(text, palette)
}
pub(super) fn settings_card(title: &str, description: &str, palette: Palette) -> Div {
    settings_design::card(title, description, palette)
}
pub(super) fn settings_toggle(label: &str, detail: &str, _: bool, palette: Palette) -> Div {
    settings_design::row(label, detail, palette)
}

const TYPOGRAPHY: [(&str, &str, &str, &str, u64); 3] = [
    (
        "interfaceFont",
        "interfaceFontSize",
        "interfaceFontWeight",
        "Interface",
        14,
    ),
    ("chatFont", "chatFontSize", "chatFontWeight", "Chat", 13),
    (
        "terminalFont",
        "terminalFontSize",
        "terminalFontWeight",
        "Terminal",
        14,
    ),
];
struct NativeFontControls {
    family: Entity<SelectState<Vec<settings_appearance::FontChoice>>>,
    size: Entity<InputState>,
    weight: Entity<SliderState>,
}
fn font_weight_slider(value: f32) -> SliderState {
    // Set the upper bound first: setters immediately clamp against the current range.
    SliderState::new().max(700.).min(300.).step(100.).default_value(value)
}
struct NativeAppearanceControls {
    light: Entity<SelectState<Vec<settings_appearance::PaletteChoice>>>,
    dark: Entity<SelectState<Vec<settings_appearance::PaletteChoice>>>,
    accent_picker: Entity<ColorPickerState>,
    accent: Entity<InputState>,
    contrast: Entity<SliderState>,
    tint: Entity<SliderState>,
    border_opacity: Entity<SliderState>,
    interface_scale: Entity<SliderState>,
}
impl NativeAppearanceControls {
    fn new(appearance: &NativeAppearance, window: &mut Window, cx: &mut Context<Desktop>) -> Self {
        let light_choices = settings_appearance::palette_choices(false);
        let dark_choices = settings_appearance::palette_choices(true);
        let selected = |id: &str| {
            light_choices.iter().position(|choice| choice.label.as_ref() == native_appearance::preset_label(id)).map(IndexPath::new)
        };
        let light_selected = selected(&appearance.light_palette);
        let dark_selected = selected(&appearance.dark_palette);
        let accent = appearance.custom_accent.as_deref().and_then(native_appearance::parse_accent).unwrap_or(0x00a8e8);
        Self {
            light: cx.new(|cx| SelectState::new(light_choices, light_selected, window, cx)),
            dark: cx.new(|cx| SelectState::new(dark_choices, dark_selected, window, cx)),
            accent_picker: cx.new(|cx| ColorPickerState::new(window, cx).default_value(rgb(accent))),
            accent: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(appearance.custom_accent.clone().unwrap_or_default())
                    .placeholder("Use preset accent")
            }),
            contrast: cx.new(|_| {
                SliderState::new()
                    .min(0.)
                    .max(100.)
                    .step(1.)
                    .default_value(appearance.contrast as f32)
            }),
            tint: cx.new(|_| {
                SliderState::new()
                    .min(0.)
                    .max(50.)
                    .step(1.)
                    .default_value(appearance.surface_tint as f32)
            }),
            border_opacity: cx.new(|_| {
                SliderState::new()
                    .min(0.)
                    .max(100.)
                    .step(1.)
                    .default_value(appearance.border_opacity as f32)
            }),
            interface_scale: cx.new(|_| {
                SliderState::new()
                    .min(80.)
                    .max(200.)
                    .step(5.)
                    .default_value(
                        design::normalize_interface_scale(appearance.interface_scale) as f32,
                    )
            }),
        }
    }
}
fn font_number(value: &str, min: f64, max: f64, label: &str) -> Result<f64, String> {
    let number = value
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("Enter a numeric {label}."))?;
    if !number.is_finite() || !(min..=max).contains(&number) {
        return Err(format!("{label} must be between {min} and {max}."));
    }
    Ok(number)
}
pub(super) fn blend_line(paper: u32, line: u32, opacity: u16) -> u32 {
    let alpha = opacity.min(100) as u32;
    let component = |shift: u32| {
        let background = (paper >> shift) & 0xff;
        let foreground = (line >> shift) & 0xff;
        (foreground * alpha + background * (100 - alpha) + 50) / 100
    };
    (component(16) << 16) | (component(8) << 8) | component(0)
}
pub(super) struct SearchCardPresentation {
    target: Option<&'static str>,
    anchor: Option<ScrollAnchor>,
}
impl SearchCardPresentation {
    pub(super) fn new(desktop: &Desktop) -> Self {
        Self {
            target: desktop.native_settings.as_ref().and_then(|state| state.search_target).map(settings_search::card_title),
            anchor: desktop.native_settings.as_ref().map(|state| state.target_anchor.clone()),
        }
    }
    pub(super) fn card(&self, title: &str, description: &str, palette: Palette) -> Stateful<Div> {
        settings_card(title, description, palette)
            .id(SharedString::from(format!("preferences-setting-card-{title}")))
            .when(self.target == Some(title), |card| card.border_color(rgb(palette.accent)).anchor_scroll(self.anchor.clone()))
    }
}
pub(super) struct NativeSettings {
    category: String,
    shared_settings_baseline: Value,
    saved_feedback: Option<(String, std::time::Instant)>,
    pending_shared_save: Option<String>,
    pending_private_save: Option<(String, Value)>,
    search: Entity<InputState>,
    browsing: bool,
    previous_search: Option<(String, usize)>,
    search_selected: usize,
    search_results: Vec<&'static settings_search::Entry>,
    search_target: Option<&'static str>,
    navigation_scroll: ScrollHandle,
    page_scroll: ScrollHandle,
    search_scroll: ScrollHandle,
    target_anchor: ScrollAnchor,
    appearance_advanced: bool,
    lan: Option<Entity<lan_settings::LanSettingsPane>>,
    services: Option<Entity<settings_services::ServicePreferencesPane>>,
    work_history: Option<Entity<settings_work_history::WorkHistoryPane>>,
    service_revision: Option<String>,
    user_name: Entity<InputState>,
    accent: Entity<InputState>,
    fonts: Vec<NativeFontControls>,
    chat_line_height: Entity<SliderState>,
    terminal_line_height: Entity<SliderState>,
    window_transparency: Entity<SliderState>,
    wallpaper_strength: Entity<SliderState>,
    wallpaper_strength_baseline: u16,
    pane_opacity_baseline: u16,
    control_radius: Entity<SliderState>,
    control_radius_baseline: u16,
    interface_density: Entity<SliderState>,
    active_pane_border_width: Entity<SliderState>,
    active_pane_border_opacity: Entity<SliderState>,
    inactive_pane_opacity: Entity<SliderState>,
    activity_animation_extent: Entity<SliderState>,
    _slider_subscriptions: Vec<Subscription>,
    board_guidance: Entity<TextareaState>,
    appearance: Option<NativeAppearanceControls>,
    catalogs: HashMap<String, Value>,
    choices: HashMap<String, Value>,
    loading: HashSet<String>,
    errors: HashMap<String, String>,
}
impl Desktop {
    pub(super) fn appearance_controls_can_refresh(&self, old: &NativeAppearance, cx: &App) -> bool {
        std::iter::once(&self.window).chain(self.parked_window_views.values()).chain(self.workspace_view_cache.values()).all(|view| {
            view.native_settings.as_ref().and_then(|settings| settings.appearance.as_ref()).is_none_or(|controls| {
                controls.accent.read(cx).value().trim() == old.custom_accent.as_deref().unwrap_or("")
            })
        })
    }

    pub(super) fn refresh_appearance_controls(&mut self) {
        for view in std::iter::once(&mut self.window).chain(self.parked_window_views.values_mut()).chain(self.workspace_view_cache.values_mut()) {
            view.applied_style = None;
            if let Some(settings) = &mut view.native_settings { settings.appearance = None; }
        }
    }
}

fn sync_shared_slider(slider: &Entity<SliderState>, baseline: &mut Value, settings: &Value, key: &str, default: f64, factor: f64, window: &mut Window, cx: &mut Context<Desktop>) {
    if baseline[key] == settings[key] { return; }
    let prior = (baseline[key].as_f64().unwrap_or(default) * factor) as f32;
    let next = (settings[key].as_f64().unwrap_or(default) * factor) as f32;
    let value = slider.read(cx).value().end();
    if (value - prior).abs() < 0.001 || (value - next).abs() < 0.001 {
        slider.update(cx, |slider, cx| slider.set_value(next, window, cx));
        baseline[key] = settings[key].clone();
    }
}

impl NativeSettings {
    /// Carry retained form controls with their workspace. Composite widgets
    /// repair private input hosts when rendered; explicitly pin their roots
    /// now so emitted settings events resolve the owning workspace beforehand.
    pub(super) fn rehost_to_window(&mut self, window: &mut Window, cx: &mut App) -> Result<(), String> {
        let mut ids = vec![
            self.chat_line_height.entity_id(), self.terminal_line_height.entity_id(),
            self.window_transparency.entity_id(), self.wallpaper_strength.entity_id(),
            self.interface_density.entity_id(), self.active_pane_border_width.entity_id(),
            self.inactive_pane_opacity.entity_id(), self.active_pane_border_opacity.entity_id(),
            self.activity_animation_extent.entity_id(), self.control_radius.entity_id(),
        ];
        for font in &self.fonts { ids.extend([font.family.entity_id(), font.weight.entity_id()]); }
        ids.extend(self.lan.iter().map(Entity::entity_id));
        ids.extend(self.services.iter().map(Entity::entity_id));
        ids.extend(self.work_history.iter().map(Entity::entity_id));
        if let Some(appearance) = &self.appearance {
            ids.extend([
                appearance.light.entity_id(), appearance.dark.entity_id(), appearance.accent_picker.entity_id(),
                appearance.contrast.entity_id(), appearance.tint.entity_id(),
                appearance.border_opacity.entity_id(), appearance.interface_scale.entity_id(),
            ]);
        }
        for id in ids { cx.rehost_entity_window(id, window).map_err(|error| error.to_string())?; }
        for input in [&self.search, &self.user_name, &self.accent].into_iter().chain(self.fonts.iter().map(|font| &font.size)) {
            input.update(cx, |input, cx| input.rehost_to_window(window, cx))?;
        }
        self.board_guidance.update(cx, |input, cx| input.rehost_to_window(window, cx))?;
        if let Some(pane) = &self.work_history {
            pane.update(cx, |pane, cx| pane.rehost_to_window(window, cx))?;
        }
        if let Some(appearance) = &self.appearance {
            appearance.accent.update(cx, |input, cx| input.rehost_to_window(window, cx))?;
        }
        Ok(())
    }

    // Synchronize individual controls only when they still match their last
    // published value. An in-progress edit remains owned by the user.
    fn sync_shared_appearance(&mut self, settings: &Value, window: &mut Window, cx: &mut Context<Desktop>) {
        let old = self.shared_settings_baseline.clone();
        for ((family_key, size_key, weight_key, _, default_size), controls) in TYPOGRAPHY.iter().zip(&self.fonts) {
            let fallback = if *family_key == "terminalFont" { "IBM Plex Mono" } else { "IBM Plex Sans" };
            let family = |data: &Value| { let value = field(data, family_key); if value.is_empty() { fallback.to_owned() } else { value } };
            if old[*family_key] != settings[*family_key] {
                let selected = controls.family.read(cx).selected_value().map(|value| value.to_string()).unwrap_or_default();
                if selected == family(&old) || selected == family(settings) {
                    let value: SharedString = family(settings).into();
                    controls.family.update(cx, |state, cx| state.set_selected_value(&value, window, cx));
                    self.shared_settings_baseline[*family_key] = settings[*family_key].clone();
                }
            }
            if old[*size_key] != settings[*size_key] {
                let prior = old[*size_key].as_u64().unwrap_or(*default_size).to_string();
                let next = settings[*size_key].as_u64().unwrap_or(*default_size).to_string();
                let value = controls.size.read(cx).value().to_string();
                if value == prior || value == next {
                    controls.size.update(cx, |input, cx| input.set_value(next, window, cx));
                    self.shared_settings_baseline[*size_key] = settings[*size_key].clone();
                }
            }
            sync_shared_slider(&controls.weight, &mut self.shared_settings_baseline, settings, weight_key, 400., 1., window, cx);
        }
        for (slider, key, default, factor) in [
            (&self.chat_line_height, "chatLineHeight", 1.65, 1.),
            (&self.terminal_line_height, "terminalLineHeight", 1., 1.),
            (&self.window_transparency, "windowTransparency", 18., 1.),
            (&self.active_pane_border_width, "activePaneBorderWidth", 1., 1.),
            (&self.inactive_pane_opacity, "inactivePaneOpacity", 0.6, 100.),
            (&self.activity_animation_extent, "activityAnimationExtent", 20., 1.),
        ] { sync_shared_slider(slider, &mut self.shared_settings_baseline, settings, key, default, factor, window, cx); }
        if old["interfaceDensity"] != settings["interfaceDensity"] {
            let density = |v: &Value| match v.as_str() { Some("tight") => 0., Some("spacious") => 2., _ => 1. };
            let prior = density(&old["interfaceDensity"]);
            let next = density(&settings["interfaceDensity"]);
            let value = self.interface_density.read(cx).value().end();
            if value == prior || value == next {
                self.interface_density.update(cx, |slider, cx| slider.set_value(next, window, cx));
                self.shared_settings_baseline["interfaceDensity"] = settings["interfaceDensity"].clone();
            }
        }
    }

    fn guidance_changed(&self, settings: &Value, cx: &App) -> bool {
        self.board_guidance.read(cx).value().as_str() != field(settings, "boardGuidanceText")
    }

    pub(super) fn select_category(&mut self, category: &str) {
        let destination = settings_navigation::category(category);
        self.category = destination.id.into();
        self.browsing = false;
        self.previous_search = None;
        self.search_target = None;
        self.page_scroll.set_offset(Default::default());
        self.reveal_category();
    }

    fn reveal_category(&self) {
        // The sidebar includes a heading before each group. Reveal deep links
        // and search destinations even when the previous category was offscreen.
        let mut group = "";
        let mut headers = 0;
        for (index, item) in settings_navigation::CATEGORIES.iter().enumerate() {
            if item.group != group {
                group = item.group;
                headers += 1;
            }
            if item.id == self.category {
                self.navigation_scroll.scroll_to_item(index + headers);
                break;
            }
        }
    }
    // The native Lock Session action calls this when no PIN is configured.
    pub(super) fn select_security(&mut self) { self.select_category("security"); }
    pub fn new(settings: &Value, window: &mut Window, cx: &mut Context<Desktop>) -> Self {
        let families = monitter_gpui_desktop::fonts::refresh(cx);
        let choices = settings_appearance::font_choices(families.iter().cloned().map(SharedString::from).collect());
        let fonts = TYPOGRAPHY
            .iter()
            .map(|(family_key, size_key, weight_key, _, default_size)| {
                let saved = field(settings, family_key);
                let fallback = if *family_key == "terminalFont" {
                    "IBM Plex Mono"
                } else {
                    "IBM Plex Sans"
                };
                let selected = choices
                    .iter()
                    .position(|family| {
                        family.label.as_ref() == if saved.is_empty() { fallback } else { &saved }
                    })
                    .map(IndexPath::new);
                NativeFontControls {
                    family: cx.new(|cx| {
                        SelectState::new(choices.clone(), selected, window, cx).searchable(true)
                    }),
                    size: cx.new(|cx| {
                        InputState::new(window, cx).default_value(
                            settings[*size_key]
                                .as_u64()
                                .unwrap_or(*default_size)
                                .to_string(),
                        )
                    }),
                    weight: cx.new(|_| {
                        font_weight_slider(settings[*weight_key].as_u64().unwrap_or(400) as f32)
                    }),
                }
            })
            .collect();
        let page_scroll = ScrollHandle::new();
        let target_anchor = ScrollAnchor::for_handle(page_scroll.clone());
        let mut state = Self {
            category: "profile".into(),
            shared_settings_baseline: settings.clone(),
            saved_feedback: None,
            pending_shared_save: None,
            pending_private_save: None,
            search: cx.new(|cx| InputState::new(window, cx).placeholder("Search preferences…")),
            browsing: false,
            previous_search: None,
            search_selected: 0,
            search_results: Vec::new(),
            search_target: None,
            navigation_scroll: ScrollHandle::new(),
            page_scroll,
            search_scroll: ScrollHandle::new(),
            target_anchor,
            appearance_advanced: false,
            lan: None,
            services: None,
            work_history: None,
            service_revision: None,
            fonts,
            chat_line_height: cx.new(|_| {
                SliderState::new()
                    .min(1.)
                    .max(2.5)
                    .step(0.05)
                    .default_value(settings["chatLineHeight"].as_f64().unwrap_or(1.65) as f32)
            }),
            terminal_line_height: cx.new(|_| {
                SliderState::new()
                    .min(1.)
                    .max(2.5)
                    .step(0.05)
                    .default_value(settings["terminalLineHeight"].as_f64().unwrap_or(1.) as f32)
            }),
            wallpaper_strength_baseline: wallpaper_theme::strength(),
            pane_opacity_baseline: crate::pane_border_opacity::get(),
            control_radius_baseline: configured_control_radius_slider_value(),
            control_radius: cx.new(|_| SliderState::new()
                .min(0.).max(f32::from(crate::control_radius::MAX)).step(1.)
                .default_value(f32::from(configured_control_radius_slider_value()))),
            active_pane_border_opacity: cx.new(|_| SliderState::new().min(0.).max(100.).step(1.).default_value(crate::pane_border_opacity::get() as f32)),
            wallpaper_strength: cx.new(|_| SliderState::new().min(0.).max(100.).step(1.).default_value(wallpaper_theme::strength() as f32)),
            window_transparency: cx.new(|_| {
                SliderState::new()
                    .min(0.)
                    .max(100.)
                    .step(1.)
                    .default_value(settings["windowTransparency"].as_u64().unwrap_or(18) as f32)
            }),
            interface_density: cx.new(|_| {
                SliderState::new().min(0.).max(2.).step(1.).default_value(
                    match field(settings, "interfaceDensity").as_str() {
                        "tight" => 0.,
                        "spacious" => 2.,
                        _ => 1.,
                    },
                )
            }),
            active_pane_border_width: cx.new(|_| {
                SliderState::new().min(1.).max(8.).step(1.).default_value(
                    settings["activePaneBorderWidth"].as_f64().unwrap_or(1.) as f32,
                )
            }),
            inactive_pane_opacity: cx.new(|_| {
                SliderState::new().min(10.).max(90.).step(5.).default_value(
                    (settings["inactivePaneOpacity"].as_f64().unwrap_or(0.6) * 100.) as f32,
                )
            }),
            activity_animation_extent: cx.new(|_| {
                SliderState::new()
                    .min(crate::native_motion::ActivityExtent::MIN as f32)
                    .max(crate::native_motion::ActivityExtent::MAX as f32)
                    .step(1.)
                    .default_value(
                        crate::native_motion::ActivityExtent::new(
                            settings["activityAnimationExtent"].as_i64(),
                        )
                        .percent() as f32,
                    )
            }),
            _slider_subscriptions: Vec::new(),
            board_guidance: {
                let area = cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .placeholder("Use project boards when work could affect coordination…")
                });
                area.update(cx, |area, cx| {
                    area.set_value(field(settings, "boardGuidanceText"), window, cx)
                });
                area
            },
            appearance: None,
            user_name: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(field(settings, "userName"))
                    .placeholder("Your name")
            }),
            accent: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(field(settings, "accent"))
                    .placeholder("#3978d4")
            }),
            catalogs: HashMap::new(),
            choices: HashMap::new(),
            loading: HashSet::new(),
            errors: HashMap::new(),
        };
        state._slider_subscriptions.push(cx.subscribe_workspace(&state.search, window, |view, input, event: &InputEvent, window, cx| {
            match event {
                InputEvent::Change => {
                    if let Some(state) = &mut view.native_settings {
                        let query = input.read(cx).value();
                        state.search_selected = 0;
                        if !query.trim().is_empty() {
                            state.browsing = false;
                            state.previous_search = None;
                            state.search_target = None;
                        }
                        state.search_results = settings_search::search(&query);
                        state.search_scroll.set_offset(Default::default());
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { secondary: false, shift: false } => view.open_preferences_search_result(window, cx),
                _ => {}
            }
        }));
        for slider in state
            .fonts
            .iter()
            .map(|row| &row.weight)
            .chain([&state.chat_line_height, &state.terminal_line_height])
        {
            state
                ._slider_subscriptions
                .push(cx.observe(slider, |_, _, cx| cx.notify()));
        }
        state._slider_subscriptions.push(cx.observe(&state.board_guidance, |_, _, cx| cx.notify()));
        state._slider_subscriptions.push(cx.subscribe_workspace(&state.user_name, window, |view, input, event: &InputEvent, _, cx| {
            if !matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) { return; }
            let name=input.read(cx).value().trim().to_owned();
            if name.chars().any(char::is_control) || name.chars().count()>80 {
                view.error=Some("Name must be at most 80 characters and contain no control characters.".into()); cx.notify(); return;
            }
            if field(&view.snapshot["settings"],"userName") != name { view.patch_settings(json!({"userName":name}),cx); }
        }));
        for row in &state.fonts {
            state._slider_subscriptions.push(cx.subscribe_workspace(&row.family, window, |view, _, _: &SelectEvent<Vec<settings_appearance::FontChoice>>, _, cx| view.save_typography(cx)));
            state._slider_subscriptions.push(cx.subscribe_workspace(&row.weight, window, |view, _, event: &SliderEvent, _, cx| {
                if matches!(event, SliderEvent::Release(_)) { view.save_typography(cx); } else { cx.notify(); }
            }));
            state._slider_subscriptions.push(cx.subscribe_workspace(&row.size, window, |view, _, event: &gpui_kit::component::input::InputEvent, _, cx| {
                if matches!(event, gpui_kit::component::input::InputEvent::Blur | gpui_kit::component::input::InputEvent::PressEnter { .. }) { view.save_typography(cx); }
            }));
        }
        for slider in [&state.chat_line_height, &state.terminal_line_height] {
            state._slider_subscriptions.push(cx.subscribe_workspace(slider, window, |view, _, event: &SliderEvent, _, cx| {
                if matches!(event, SliderEvent::Release(_)) { view.save_typography(cx); } else { cx.notify(); }
            }));
        }
        state._slider_subscriptions.push(cx.subscribe_workspace(
            &state.control_radius,
            window,
            |view, _, event: &SliderEvent, window, cx| {
                if let SliderEvent::Release(value) = event {
                    view.save_control_radius(Some(value.end().round() as u16), window, cx);
                } else {
                    cx.notify();
                }
            },
        ));
        state._slider_subscriptions.push(cx.subscribe_workspace(&state.active_pane_border_opacity, window, |view, _, event: &SliderEvent, window, cx| {
            let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
            let opacity = value.end().round() as u16;
            crate::pane_border_opacity::preview(opacity);
            if matches!(event, SliderEvent::Release(_)) {
                match crate::pane_border_opacity::save(opacity) {
                    Ok(()) => if let Some(state) = &mut view.native_settings { state.pane_opacity_baseline = opacity; },
                    Err(error) => view.error = Some(error),
                }
            }
            view.apply_native_theme(window, cx);
            cx.notify();
        }));
        state._slider_subscriptions.push(cx.subscribe_workspace(&state.wallpaper_strength, window, |view, _, event: &SliderEvent, _, cx| {
            if let SliderEvent::Release(value) = event {
                let strength = value.end().round() as u16;
                match wallpaper_theme::set_strength(strength) {
                    Ok(()) => if let Some(state) = &mut view.native_settings { state.wallpaper_strength_baseline = strength; },
                    Err(error) => view.error = Some(error),
                }
                view.applied_style = None;
                view.invalidate_surface_blends(cx);
            } else { cx.notify(); }
        }));
        state._slider_subscriptions.push(cx.subscribe_workspace(
            &state.window_transparency, window,
            |view, _, event: &SliderEvent, _, cx| {
                if let SliderEvent::Release(value) = event {
                    view.patch_settings(
                        json!({"windowTransparency": value.end().round() as u16}),
                        cx,
                    );
                } else {
                    cx.notify();
                }
            },
        ));
        state._slider_subscriptions.push(cx.subscribe_workspace(
            &state.interface_density, window,
            |view, _, event: &SliderEvent, _, cx| {
                if let SliderEvent::Release(value) = event {
                    let density =
                        ["tight", "normal", "spacious"][value.end().round().clamp(0., 2.) as usize];
                    view.patch_settings(json!({"interfaceDensity": density}), cx);
                } else {
                    cx.notify();
                }
            },
        ));
        state._slider_subscriptions.push(cx.subscribe_workspace(
            &state.active_pane_border_width, window,
            |view, _, event: &SliderEvent, _, cx| {
                if let SliderEvent::Release(value) = event {
                    view.patch_settings(
                        json!({"activePaneBorderWidth": value.end().round() as u8}),
                        cx,
                    );
                } else {
                    cx.notify();
                }
            },
        ));
        state._slider_subscriptions.push(cx.subscribe_workspace(
            &state.inactive_pane_opacity, window,
            |view, _, event: &SliderEvent, _, cx| {
                if let SliderEvent::Release(value) = event {
                    view.patch_settings(
                        json!({"inactivePaneOpacity": value.end().round() as f64 / 100.}),
                        cx,
                    );
                } else {
                    cx.notify();
                }
            },
        ));
        state._slider_subscriptions.push(cx.subscribe_workspace(
            &state.activity_animation_extent, window,
            |view, _, event: &SliderEvent, _, cx| {
                if let SliderEvent::Release(value) = event {
                    let extent = crate::native_motion::ActivityExtent::new(
                        Some(value.end().round() as i64),
                    )
                    .percent() as u16;
                    view.patch_settings(json!({"activityAnimationExtent": extent}), cx);
                } else {
                    cx.notify();
                }
            },
        ));
        state
    }
}

#[cfg(test)]
mod slider_range_tests {
    use super::font_weight_slider;
    use gpui_kit::component::slider::SliderValue;

    #[test]
    fn font_weight_range_is_configured_before_its_default_value() {
        let state = font_weight_slider(400.);

        assert_eq!(state.min_value(), 300.);
        assert_eq!(state.max_value(), 700.);
        assert_eq!(state.value(), SliderValue::Single(400.));
        assert_eq!(state.percentage().end, 0.25);
    }
}
pub(super) use super::design::{Palette, palette};
impl Desktop {
    pub(super) fn apply_native_theme(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Palette {
        let settings = &self.snapshot["settings"];
        design::set_surface(settings);
        let surface = settings["windowSurface"].as_str().unwrap_or("opaque");
        if self.window.applied_window_surface.as_deref() != Some(surface) {
            if crate::window_surface::apply(window, surface) {
                self.window.applied_window_surface = Some(surface.to_owned());
            }
        }
        let stored_appearance = self
            .preferences
            .as_ref()
            .map(|preferences| preferences.data.appearance.clone())
            .unwrap_or_default();
        let stored_appearance = crate::custom_theme_live::effective_appearance(&stored_appearance);
        design::set_theme_contrast(stored_appearance.contrast);
        let is_dark = design::palette(settings, window.appearance()).dark;
        crate::custom_theme_render::set_dark(is_dark, cx);
        let interface_scale = design::normalize_interface_scale(stored_appearance.interface_scale);
        design::set_interface_scale(interface_scale);
        design::set_tile_theme(stored_appearance.tile_theme);
        design::set_border_opacity(stored_appearance.border_opacity);
        let mut palette = if let Some(custom) = crate::custom_theme_render::palette(is_dark) {
            custom
        } else if crate::omarchy_theme::enabled() {
            native_appearance::with_contrast(
                native_appearance::monarchy_palette(is_dark, crate::omarchy_theme::current()),
                stored_appearance.contrast,
            )
        } else if self.native_theme_preset == "reference" {
            native_appearance::with_contrast(
                design::palette_for(settings, window.appearance(), "reference"),
                stored_appearance.contrast,
            )
        } else {
            let preset = if is_dark {
                &stored_appearance.dark_palette
            } else {
                &stored_appearance.light_palette
            };
            let base = native_appearance::palette(
                preset,
                is_dark,
                stored_appearance.custom_accent.as_deref(),
                stored_appearance.contrast,
                stored_appearance.surface_tint,
            );
            if wallpaper_theme::mode() == wallpaper_theme::Mode::Omarchy {
                if let Some(color) = crate::omarchy_theme::active_border() {
                    let accent = format!("#{color:06x}");
                    native_appearance::palette(preset, is_dark, Some(&accent), stored_appearance.contrast, stored_appearance.surface_tint)
                } else { base }
            } else if preset == "monitter" && wallpaper_theme::mode().uses_wallpaper() {
                if let Some(accents) = self.wallpaper_accent.read(cx).accents() {
                    let sampled = if wallpaper_theme::mode() == wallpaper_theme::Mode::Mood { accents.mood } else { accents.highlight };
                    let accent = format!("#{:06x}", wallpaper_theme::mix(base.accent, sampled, wallpaper_theme::strength()));
                    native_appearance::palette(preset, is_dark, Some(&accent), stored_appearance.contrast, stored_appearance.surface_tint)
                } else { base }
            } else { base }
        };
        crate::surface_blend::set_theme_dark(palette.dark);
        palette.line = blend_line(palette.paper, palette.line, stored_appearance.border_opacity);
        let signature = format!(
            "{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{:?}",
            palette.dark,
            palette.paper,
            palette.accent,
            field(settings, "interfaceFont"),
            settings["interfaceFontSize"],
            settings["chatFontSize"],
            stored_appearance.light_palette,
            stored_appearance.dark_palette,
            stored_appearance
                .custom_accent
                .as_deref()
                .unwrap_or_default(),
            stored_appearance.contrast,
            stored_appearance.surface_tint,
            stored_appearance.border_opacity,
            interface_scale,
            self.native_theme_preset,
            surface,
            settings["windowTransparency"],
            stored_appearance.tile_theme,
        );
        let signature = format!("{signature}:control-radius={:?}", crate::control_radius::get());
        let signature = format!("{signature}:custom={:?}", self.presented_theme.as_ref().map(|p| &p.revision));
        let signature = format!("{signature}:{}:omarchy={}:monarchy={}:{:?}", monitter_gpui_desktop::fonts::catalog_revision(cx), crate::omarchy_mode::enabled(), crate::omarchy_theme::enabled(), crate::omarchy_theme::current());
        if self.window.applied_style.as_ref() != Some(&signature) {
            Theme::change(
                if palette.dark {
                    ThemeMode::Dark
                } else {
                    ThemeMode::Light
                },
                None,
                cx,
            );
            let accent = field(settings, "accent");
            if let Some(color) = accent
                .strip_prefix('#')
                .filter(|color| color.len() == 6)
                .and_then(|color| u32::from_str_radix(color, 16).ok())
            {
                Theme::update(cx, |theme| {
                    theme.colors.primary = rgb(color).into();
                    theme.colors.primary_hover = rgb(color).into();
                    theme.colors.primary_active = rgb(color).into();
                });
            }
            let font = field(settings, "interfaceFont");
            let family = monitter_gpui_desktop::fonts::resolve_family(&font, "IBM Plex Sans", cx);
            let size = settings["interfaceFontSize"]
                .as_f64()
                .unwrap_or(design::INTERFACE_FONT_SIZE as f64)
                .clamp(8., 32.) as f32;
            Theme::update(cx, |theme| {
                theme.font_family = family.into();
                theme.font_size = design::ui_px(size, interface_scale);
                let composer_size = settings["chatFontSize"].as_f64()
                    .unwrap_or(design::CHAT_FONT_SIZE as f64).clamp(8., 32.) as f32;
                theme.tooltip_font_size = Some(px(composer_size - 1.));
                theme.mono_font_size = design::ui_px(13., interface_scale);
                // Text fields, selects, buttons and their native focus rings
                // share a control radius; larger cards share the card radius.
                crate::custom_theme_render::apply_radii(theme, is_dark, interface_scale);
                theme.colors.primary = rgb(palette.accent).into();
                theme.colors.primary_hover = rgb(palette.accent).into();
                theme.colors.primary_active = rgb(palette.accent).into();
                // GPUI's Root plugin paints this token across the entire window.
                // Clear it in Omarchy mode; individual panes own their fills.
                theme.colors.background = if crate::omarchy_mode::enabled() {
                    rgba(0x00000000).into()
                } else {
                    design::surface_color(palette.paper).into()
                };
                // Root uses the resolved token directly, including its background.
                // Set both representations even if the color was already clear.
                theme.tokens.background = theme.colors.background.into();
                theme.colors.foreground = rgb(palette.ink).into();
                // Shared by native Input/Textarea and selectable transcript TextViews.
                theme.colors.selection = design::text_selection_color(palette).into();
                theme.colors.border = rgb(palette.line).into();
                theme.colors.input = design::surface_color(palette.card).into();
                theme.colors.sidebar = design::surface_color(palette.sidebar).into();
                theme.colors.tab_bar = design::surface_color(palette.panel).into();
                theme.colors.tab_active = design::surface_color(palette.paper).into();
                theme.colors.tab_foreground = rgb(palette.muted).into();
                theme.colors.tab_active_foreground = rgb(palette.ink).into();
                theme.colors.muted = design::surface_color(palette.soft).into();
                theme.colors.muted_foreground = rgb(palette.muted).into();
                theme.colors.button = design::surface_color(palette.card).into();
                theme.colors.popover = design::menu_surface_color(palette).into();
                theme.colors.popover_foreground = rgb(palette.ink).into();
                theme.colors.accent = design::surface_color(palette.soft).into();
                theme.colors.accent_foreground = rgb(palette.ink).into();
                // Widget surfaces keep their existing hues, but use the same
                // window alpha as native cards. A deliberately clear spacer
                // remains clear rather than becoming a new stacked layer.
                let alpha = design::surface_color(palette.paper).a;
                for surface in [
                    &mut theme.colors.accordion,
                    &mut theme.colors.group_box,
                    &mut theme.colors.description_list_label,
                    &mut theme.colors.button_active,
                    &mut theme.colors.button_hover,
                    &mut theme.colors.button_danger,
                    &mut theme.colors.button_danger_active,
                    &mut theme.colors.button_danger_hover,
                    &mut theme.colors.button_info,
                    &mut theme.colors.button_info_active,
                    &mut theme.colors.button_info_hover,
                    &mut theme.colors.button_primary,
                    &mut theme.colors.button_primary_active,
                    &mut theme.colors.button_primary_hover,
                    &mut theme.colors.button_secondary,
                    &mut theme.colors.button_secondary_active,
                    &mut theme.colors.button_secondary_hover,
                    &mut theme.colors.button_success,
                    &mut theme.colors.button_success_active,
                    &mut theme.colors.button_success_hover,
                    &mut theme.colors.button_warning,
                    &mut theme.colors.button_warning_active,
                    &mut theme.colors.button_warning_hover,
                    &mut theme.colors.secondary,
                    &mut theme.colors.secondary_active,
                    &mut theme.colors.secondary_hover,
                    &mut theme.colors.list,
                    &mut theme.colors.list_active,
                    &mut theme.colors.list_even,
                    &mut theme.colors.list_head,
                    &mut theme.colors.list_hover,
                    &mut theme.colors.table,
                    &mut theme.colors.table_active,
                    &mut theme.colors.table_even,
                    &mut theme.colors.table_head,
                    &mut theme.colors.table_foot,
                    &mut theme.colors.table_hover,
                    &mut theme.colors.title_bar,
                    &mut theme.colors.status_bar,
                    &mut theme.colors.sidebar_accent,
                    &mut theme.colors.sidebar_primary,
                    &mut theme.colors.tab,
                    &mut theme.colors.tab_bar_segmented,
                ] {
                    if surface.a > 0. {
                        surface.a = alpha;
                    }
                }
                if let Some(colors) = crate::custom_theme_render::widget_colors(is_dark) {
                    crate::omarchy_widgets::apply_custom(theme, colors, palette);
                } else if let Some(mut colors) = design::monarchy_colors() {
                    if stored_appearance.contrast > 0 {
                        colors.background = palette.paper;
                        colors.dark_background = palette.sidebar;
                        colors.darker_background = palette.code;
                        colors.lighter_background = palette.card;
                        colors.foreground = palette.ink;
                        colors.muted = palette.muted;
                        colors.selection = palette.soft;
                    }
                    crate::omarchy_widgets::apply(theme, colors);
                }
            });
            self.window.dock.update(cx, |dock, cx| {
                dock.set_tab_appearance(settings, interface_scale, cx);
            });
            self.window.dock.update(cx, |dock, cx| dock.refresh_theme_contents(cx));
            self.window.applied_style = Some(signature);
        }
        self.window.dock.update(cx, |dock, cx| {
            dock.set_pane_appearance(settings, palette, cx)
        });
        let activity_changed = if let Some(typed) = &self.typed_snapshot {
            crate::activity_effects::sync_cached_typed(typed, settings, palette, cx)
        } else {
            crate::activity_effects::sync_cached(&self.snapshot, palette, cx)
        };
        if activity_changed {
            self.window.dock.update(cx, |dock, cx| dock.refresh_activity(cx));
        }
        // Embedded editors share the active interface type even before Preferences opens.
        SETTINGS_FONT_BITS.store(f32::from(cx.theme().font_size).to_bits(), std::sync::atomic::Ordering::Relaxed);
        self.publish_report_theme(palette, cx);
        palette
    }
    fn note_settings_saved(&mut self, category: String, cx: &mut Context<Self>) {
        let Some(state) = self.window.native_settings.as_mut() else { return; };
        let completed = std::time::Instant::now();
        state.saved_feedback = Some((category, completed));
        let source = self.workspace_weak_desktop(cx);
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(1200)).await;
            let _ = source.update(cx, |view, _, cx| {
                if let Some(state) = view.window.native_settings.as_mut() {
                    if state.saved_feedback.as_ref().is_some_and(|(_, at)| *at == completed) {
                        state.saved_feedback = None;
                        cx.notify();
                    }
                }
            });
        }).detach();
        cx.notify();
    }
    pub(super) fn note_settings_saved_current(&mut self, cx: &mut Context<Self>) {
        if let Some(category) = self.window.native_settings.as_ref().map(|state| state.category.clone()) {
            self.note_settings_saved(category, cx);
        }
    }
    pub(super) fn complete_shared_settings_save(&mut self, succeeded: bool, cx: &mut Context<Self>) {
        let category = self.window.native_settings.as_mut().and_then(|state| state.pending_shared_save.take());
        if succeeded {
            if let Some(category) = category { self.note_settings_saved(category, cx); }
        }
    }
    fn remember_private_settings_save(&mut self) {
        let appearance = self.preferences.as_ref().and_then(|preferences| serde_json::to_value(&preferences.data.appearance).ok());
        if let (Some(state), Some(appearance)) = (self.window.native_settings.as_mut(), appearance) {
            state.saved_feedback = None;
            state.pending_private_save = Some((state.category.clone(), appearance));
        }
    }
    pub(super) fn complete_private_settings_save(&mut self, saved: &NativeAppearance, cx: &mut Context<Self>) {
        let Ok(saved) = serde_json::to_value(saved) else { return; };
        let category = self.window.native_settings.as_mut().and_then(|state| {
            if state.pending_private_save.as_ref().is_some_and(|(_, expected)| *expected == saved) {
                state.pending_private_save.take().map(|(category, _)| category)
            } else { None }
        });
        if let Some(category) = category { self.note_settings_saved(category, cx); }
    }
    pub(super) fn patch_settings(&mut self, patch: Value, cx: &mut Context<Self>) {
        if self.startup_pending || self.window.busy || self.service.is_none() { return; }
        let mut settings = self.base_shared_settings();
        if !settings.is_object() {
            self.window.error = Some("Settings have not loaded yet.".into());
            cx.notify();
            return;
        }
        for (key, value) in patch.as_object().into_iter().flatten() {
            settings[key] = value.clone();
        }
        if let Some(state) = self.window.native_settings.as_mut() {
            state.saved_feedback = None;
            state.pending_shared_save = Some(state.category.clone());
        }
        self.command("save_settings", json!({"settings":settings}), cx);
    }
    fn save_typography(&mut self, cx: &mut Context<Self>) {
        let Some(state) = &self.window.native_settings else {
            return;
        };
        let result = (|| {
            let mut patch = serde_json::Map::new();
            for ((family_key, size_key, weight_key, _, _), controls) in
                TYPOGRAPHY.iter().zip(&state.fonts)
            {
                let family = controls
                    .family
                    .read(cx)
                    .selected_value()
                    .cloned()
                    .unwrap_or_default();
                let size = font_number(
                    controls.size.read(cx).value().as_ref(),
                    8.0,
                    32.0,
                    "Font size",
                )?;
                let weight = controls.weight.read(cx).value().end().round() as u64;
                if size.fract() != 0.0 {
                    return Err("Font size must be whole pixels; font weight must be 300, 400, 500, 600 or 700.".into());
                }
                patch.insert((*family_key).into(), json!(family.to_string()));
                patch.insert((*size_key).into(), json!(size as u64));
                patch.insert((*weight_key).into(), json!(weight));
            }
            patch.insert(
                "chatLineHeight".into(),
                json!((state.chat_line_height.read(cx).value().end() as f64 * 100.).round() / 100.),
            );
            patch.insert(
                "terminalLineHeight".into(),
                json!(
                    (state.terminal_line_height.read(cx).value().end() as f64 * 100.).round()
                        / 100.
                ),
            );
            Ok::<_, String>(Value::Object(patch))
        })();
        match result {
            Ok(patch) => self.patch_settings(patch, cx),
            Err(error) => {
                self.window.error = Some(error);
                cx.notify();
            }
        }
    }
    fn save_native_tile_theme(&mut self, theme: NativeTileTheme, cx: &mut Context<Self>) {
        if self.preferences_busy {
            return;
        }
        let Some(preferences) = self.preferences.as_mut() else {
            return;
        };
        if preferences.data.appearance.tile_theme == theme {
            return;
        }
        preferences.data.appearance.tile_theme = theme;
        self.workspaces_dirty = true;
        design::set_tile_theme(theme);
        self.remember_private_settings_save();
        self.window.applied_style = None;
        self.preferences_error = None;
        self.queue_preferences_save(cx);
        cx.notify();
    }
    fn save_control_radius(&mut self, radius: Option<u16>, window: &mut Window, cx: &mut Context<Self>) {
        match crate::control_radius::save(radius) {
            Ok(()) => {
                self.window.error = None;
                self.window.applied_style = None;
                self.apply_native_theme(window, cx);
                cx.refresh_windows();
            }
            Err(error) => self.window.error = Some(format!("Could not save control corner radius. {error}")),
        }
        if let Some(state) = self.window.native_settings.as_mut() {
            let value = configured_control_radius_slider_value();
            state.control_radius_baseline = value;
            state.control_radius.update(cx, |slider, cx| slider.set_value(f32::from(value), window, cx));
        }
        cx.notify();
    }

    fn save_native_contrast(&mut self, contrast: u16, cx: &mut Context<Self>) {
        if self.preferences_busy || crate::custom_theme_render::active() {
            return;
        }
        let Some(preferences) = self.preferences.as_mut() else { return };
        if preferences.data.appearance.contrast == contrast {
            return;
        }
        preferences.data.appearance.contrast = contrast;
        self.remember_private_settings_save();
        self.window.applied_style = None;
        self.preferences_error = None;
        self.queue_preferences_save(cx);
        cx.notify();
    }

    fn save_native_appearance(&mut self, cx: &mut Context<Self>) {
        if self.preferences_busy || self.preferences.is_none() {
            return;
        }
        let result: Result<(String, String, Option<String>, u16, u16, u16), String> = (|| {
            let controls = self.window.native_settings
                .as_ref()
                .and_then(|settings| settings.appearance.as_ref())
                .ok_or("Native appearance preferences are still loading.")?;
            let light = controls
                .light
                .read(cx)
                .selected_value()
                .cloned()
                .ok_or("Choose a light palette.")?;
            let dark = controls
                .dark
                .read(cx)
                .selected_value()
                .cloned()
                .ok_or("Choose a dark palette.")?;
            let accent = controls.accent.read(cx).value().to_string();
            let tint = controls.tint.read(cx).value().end().round() as u16;
            let border_opacity = controls.border_opacity.read(cx).value().end().round() as u16;
            let interface_scale = controls.interface_scale.read(cx).value().end().round() as u16;
            let accent = if accent.trim().is_empty() {
                None
            } else if native_appearance::parse_accent(&accent).is_some() {
                Some(format!(
                    "#{}",
                    accent.trim().trim_start_matches('#').to_ascii_uppercase()
                ))
            } else {
                return Err("Custom accent must be blank or a six-digit #RRGGBB value.".into());
            };
            Ok((
                native_appearance::preset_id(&light).to_owned(),
                native_appearance::preset_id(&dark).to_owned(),
                accent,
                tint,
                border_opacity,
                interface_scale,
            ))
        })(
        );
        let (light, dark, accent, tint, border_opacity, interface_scale) = match result {
            Ok(values) => values,
            Err(error) => {
                self.preferences_error = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        let preferences = self.preferences.as_mut().unwrap();
        preferences.data.appearance.light_palette = light;
        preferences.data.appearance.dark_palette = dark;
        preferences.data.appearance.custom_accent = accent;
        preferences.data.appearance.surface_tint = tint;
        preferences.data.appearance.border_opacity = border_opacity;
        preferences.data.appearance.interface_scale = interface_scale;
        preferences.data.appearance.warm_paper = self.native_theme_preset == "reference";
        self.remember_private_settings_save();
        self.window.applied_style = None;
        self.preferences_error = None;
        self.queue_preferences_save(cx);
        cx.notify();
    }
    fn load_model_catalog(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(id) = self.window.selected.clone() else {
            return;
        };
        let Some(service) = self.service.clone() else {
            return;
        };
        let Some(settings) = &mut self.window.native_settings else {
            return;
        };
        if !settings.loading.insert(id.clone()) {
            return;
        }
        settings.errors.remove(&id);
        let target = id.clone();
        let task = cx.background_executor().spawn(async move {
            service.invoke(
                "get_model_catalog",
                json!({"target":{"taskId":target,"refresh":true}}),
            )
        });
        self.spawn_workspace(window, cx, async move |view, cx| {
            let result = task.await;
            let _ = view.update_in(cx, |view, _, cx| {
                if let Some(settings) = &mut view.window.native_settings {
                    settings.loading.remove(&id);
                    match result {
                        Ok(catalog) => {
                            settings
                                .choices
                                .insert(id.clone(), catalog["current"].clone());
                            settings.catalogs.insert(id, catalog);
                        }
                        Err(error) => {
                            settings.errors.insert(id, error);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn render_model_catalog_content(
        &mut self,
        palette: Palette,
        cx: &mut Context<Desktop>,
    ) -> AnyElement {
        let Some(id) = self.window.selected.clone() else {
            return settings_design::card("Chat model", "Select a chat before opening Preferences to change its model.", palette)
                .into_any_element();
        };
        let state = self.window.native_settings.as_ref().unwrap();
        let loading = state.loading.contains(&id);
        let mut panel = settings_design::card("Chat model", "Load the models available for the selected chat. Choose a model, then apply it to this chat.", palette)
            .child(
                settings_design::button("load-models")
                    .label(if loading {
                        "Loading models…"
                    } else {
                        "Load available models"
                    })
                    .disabled(loading)
                    .on_click(cx.workspace_listener(|view, _, window, cx| view.load_model_catalog(window, cx))),
            );
        if let Some(error) = self.window.native_settings
            .as_ref()
            .and_then(|state| state.errors.get(&id))
        {
            panel = panel.child(
                div()
                    .text_color(rgb(palette.err()))
                    .child(format!("Catalog error: {error}")),
            );
        }
        if let Some(catalog) = self.window.native_settings
            .as_ref()
            .and_then(|state| state.catalogs.get(&id).cloned())
        {
            panel = panel.child(format!(
                "Source: {} · {}",
                field(&catalog, "source"),
                field(&catalog, "warning")
            ));
            let choice = self.window.native_settings
                .as_ref()
                .and_then(|state| state.choices.get(&id).cloned())
                .unwrap_or_else(|| catalog["current"].clone());
            let models = rows(&catalog, "models");
            if models.is_empty() {
                panel = panel.child("This harness reported no selectable models.");
            }
            for model in &models {
                let target = id.clone();
                let model_id = field(model, "id");
                let effort = model["defaultEffort"].clone();
                let selected = field(&choice, "model") == model_id;
                panel = panel.child(settings_design::button(SharedString::from(format!("model-{model_id}")))
                    .label(format!("{}{}{} · {}", if selected { "✓ " } else { "" }, field(model, "name"),
                        catalog["curation"]["entries"].as_array().and_then(|entries| entries.iter().find(|entry| field(entry, "modelId") == model_id))
                            .map(|entry| field(entry, "note")).filter(|note| !note.trim().is_empty()).map(|note| format!(" ({note})")).unwrap_or_default(),
                        field(model, "description")))
                    .on_click(cx.workspace_listener(move |view, _, _, cx| {
                        if let Some(state) = &mut view.window.native_settings {
                            state.choices.insert(target.clone(), json!({"model":model_id,"reasoningEffort":effort,"fastMode":null}));
                        }
                        cx.notify();
                    })));
            }
            if let Some(model) = models
                .iter()
                .find(|model| field(model, "id") == field(&choice, "model"))
            {
                for effort in rows(model, "reasoningEfforts") {
                    let target = id.clone();
                    let effort_id = field(&effort, "id");
                    let current = field(&choice, "reasoningEffort");
                    panel = panel.child(
                        settings_design::button(SharedString::from(format!("effort-{effort_id}")))
                            .label(format!(
                                "{}Effort: {} · {}",
                                if current == effort_id { "✓ " } else { "" },
                                effort_id,
                                field(&effort, "description")
                            ))
                            .on_click(cx.workspace_listener(move |view, _, _, cx| {
                                if let Some(choice) = view.window.native_settings
                                    .as_mut()
                                    .and_then(|state| state.choices.get_mut(&target))
                                {
                                    choice["reasoningEffort"] = json!(effort_id);
                                }
                                cx.notify();
                            })),
                    );
                }
                if model["supportsFast"] == true {
                    for fast in [false, true] {
                        let target = id.clone();
                        let selected = choice["fastMode"].as_bool() == Some(fast);
                        panel = panel.child(
                            settings_design::button(if fast { "fast-on" } else { "fast-off" })
                                .label(format!(
                                    "{}Fast mode {}",
                                    if selected { "✓ " } else { "" },
                                    if fast { "on" } else { "off" }
                                ))
                                .on_click(cx.workspace_listener(move |view, _, _, cx| {
                                    if let Some(choice) = view.window.native_settings
                                        .as_mut()
                                        .and_then(|state| state.choices.get_mut(&target))
                                    {
                                        choice["fastMode"] = json!(fast);
                                    }
                                    cx.notify();
                                })),
                        );
                    }
                }
            }
            panel = panel.child(
                settings_design::button("apply-task-model")
                    .primary()
                    .label("Apply to selected chat · next turn")
                    .disabled(self.window.busy || models.is_empty())
                    .on_click(cx.workspace_listener(move |view, _, _, cx| {
                        view.command(
                            "set_task_model_settings",
                            json!({"taskId":id,"settings":choice}),
                            cx,
                        )
                    })),
            );
        }
        panel.into_any_element()
    }

    pub(super) fn preferences_search_composing(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.window.native_settings.as_ref().is_some_and(|state| state.search.update(cx, |input, cx| input.marked_text_range(window, cx).is_some()))
    }
    pub(super) fn clear_preferences_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(state) = &mut self.window.native_settings else { return false; };
        if state.browsing {
            state.browsing = false;
            state.reveal_category();
            cx.notify();
            return true;
        }
        if state.search.read(cx).value().is_empty() { return false; }
        state.search.update(cx, |input, cx| input.set_value("", window, cx));
        state.search_selected = 0;
        state.search_results.clear();
        cx.notify();
        true
    }
    fn open_preferences_search_result(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preferences_search_composing(window, cx) { return; }
        let Some(state) = &mut self.window.native_settings else { return; };
        if state.search.read(cx).value().trim().is_empty() { return; }
        let Some(entry) = state.search_results.get(state.search_selected).copied() else { return; };
        let previous = (state.search.read(cx).value().to_string(), state.search_selected);
        state.search_results.clear();
        state.search.update(cx, |input, cx| input.set_value("", window, cx));
        self.open_setting(entry.category, entry.label, window, cx);
        if let Some(state) = &mut self.window.native_settings {
            state.previous_search = Some(previous);
        }
    }

    fn open_setting(&mut self, category: &'static str, label: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = &mut self.window.native_settings else { return; };
        state.select_category(category);
        if category == "appearance" && settings_search::advanced(label) {
            state.appearance_advanced = true;
        }
        state.search_target = Some(label);
        if category == "extensions" {
            if let Some(services) = &state.services {
                services.update(cx, |pane, cx| pane.open_extension_tab(label, cx));
            }
        }
        let anchor = state.target_anchor.clone();
        // Lay out the destination card before requesting its nested anchor.
        if label != "Agent delegation" && matches!(
            category,
            "profile" | "appearance" | "interface" | "typography" | "behaviour"
                | "conversation" | "collaboration" | "system-one" | "work-history"
        ) || label == "Automatically approve Monitter tools" {
            window.on_next_frame(move |window, cx| {
                anchor.scroll_to(window, cx);
                // ScrollAnchor changes the offset on the following frame without
                // invalidating the page. Repaint even when the window is idle.
                window.on_next_frame(|window, _| window.refresh());
            });
        }
        window.focus(&self.window.preferences_focus, cx);
        cx.notify();
    }
    pub(super) fn render_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_preferences_content(window, cx)
    }
}

#[cfg(all(test, feature = "visual-export"))]
mod modal_layout_tests {
    use super::*;
    use ::core::prelude::v1::test;
    use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext, size};
    struct SettingsHarness { desktop: Entity<Desktop> }
    impl Render for SettingsHarness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.desktop.update(cx, |desktop, cx| desktop.render_preferences_modal(window, cx))
        }
    }
    #[gpui_kit::test]
    fn preferences_search_is_local_and_preserves_drafts(cx: &mut TestAppContext) {
        cx.update(|cx| gpui_kit::init(cx));
        let mut desktop_entity = None;
        let (_, mut visual) = cx.add_window_view(|window, cx| {
            let desktop = cx.new(|cx| {
                let mut desktop = Desktop::new(window, cx);
                desktop.snapshot = Rc::new(json!({"settings":{"theme":"dark","userName":"Preview"},"agents":[],"projects":[],"tasks":[]}));
                desktop.preferences = Some(NativePreferences::default());
                desktop.preferences_open = true;
                desktop
            });
            desktop_entity = Some(desktop.clone());
            let harness = cx.new(|_| SettingsHarness { desktop });
            gpui_kit::component::Root::new(harness, window, cx)
        });
        let desktop = desktop_entity.unwrap();
        visual.simulate_resize(size(gpui_kit::px(1200.), gpui_kit::px(800.)));
        visual.update(|window, cx| window.draw(cx).clear(cx));
        visual.update(|window, cx| desktop.update(cx, |desktop, cx| {
            let state = desktop.native_settings.as_ref().unwrap();
            state.board_guidance.update(cx, |input, cx| input.set_value("Unsaved private draft", window, cx));
            window.focus(&desktop.window.preferences_focus, cx);
        }));
        visual.update(|window, cx| window.draw(cx).clear(cx));
        assert!(visual.debug_bounds("preferences-guidance-draft").is_some());
        visual.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-f" } else { "ctrl-f" });
        visual.simulate_input("transparncy");
        visual.update(|window, cx| window.draw(cx).clear(cx));
        let result = visual.debug_bounds("preferences-search-result-0").expect("typo has a visible result");
        visual.simulate_click(result.center(), Default::default());
        // Draw the destination and deliver the two callbacks that measure and
        // scroll to the nested card. Drawing alone skips the platform frame loop.
        visual.update(|window, cx| {
            window.draw(cx).clear(cx);
            for _ in 0..2 {
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
            }
        });
        let card = visual.debug_bounds("settings-card-Primary window surface").expect("target card renders");
        let page = visual.debug_bounds("preferences-page").unwrap();
        assert!(card.top() >= page.top() && card.top() + gpui_kit::px(48.) <= page.bottom(),
            "target heading scrolled into page: {card:?} in {page:?}");
        assert!(card.size.height > gpui_kit::px(150.), "target card contains its controls as well as the header");
        visual.read(|cx| {
            let desktop = desktop.read(cx);
            let state = desktop.native_settings.as_ref().unwrap();
            assert_eq!(state.category, "appearance");
            assert_eq!(state.search_target, Some("Window transparency"));
            assert_eq!(state.board_guidance.read(cx).value().as_str(), "Unsaved private draft");
            assert!(!desktop.busy && desktop.service.is_none());
        });
        visual.update(|window, cx| desktop.update(cx, |desktop, cx| {
            let state = desktop.native_settings.as_ref().unwrap();
            window.focus(&state.search.read(cx).focus_handle(cx), cx);
        }));
        visual.simulate_input("zzqx nonexistent");
        visual.update(|window, cx| window.draw(cx).clear(cx));
        assert!(visual.debug_bounds("preferences-search-results").is_some());
        assert!(visual.debug_bounds("preferences-search-result-0").is_none());
        visual.simulate_keystrokes("escape");
        visual.update(|window, cx| window.draw(cx).clear(cx));
        visual.read(|cx| {
            assert!(desktop.read(cx).preferences_open);
            assert!(desktop.read(cx).native_settings.as_ref().unwrap().search.read(cx).value().is_empty());
        });
        // Marked text belongs to the native input method, including Enter,
        // Escape and arrows; it must not choose a result or close Preferences.
        for key in ["down", "enter", "escape"] {
            visual.update(|window, cx| desktop.update(cx, |desktop, cx| {
                let state = desktop.native_settings.as_ref().unwrap();
                state.search.update(cx, |input, cx| {
                    input.set_value("", window, cx);
                    input.replace_and_mark_text_in_range(None, "font", Some(4..4), window, cx);
                });
            }));
            visual.update(|window, cx| window.draw(cx).clear(cx));
            visual.simulate_keystrokes(key);
            visual.update(|window, cx| desktop.update(cx, |desktop, cx| {
                assert!(desktop.preferences_open);
                let state = desktop.native_settings.as_ref().unwrap();
                assert_eq!(state.category, "appearance");
                assert_eq!(state.search_selected, 0);
                state.search.update(cx, |input, cx| { input.unmark_text(window, cx); input.set_value("", window, cx); });
            }));
        }
        visual.simulate_input("font size");
        visual.simulate_keystrokes("enter");
        visual.update(|window, cx| window.draw(cx).clear(cx));
        visual.read(|cx| assert_eq!(desktop.read(cx).native_settings.as_ref().unwrap().category, "typography"));
        visual.simulate_keystrokes("escape");
        visual.read(|cx| assert!(!desktop.read(cx).preferences_open));
    }

    #[gpui_kit::test]
    fn work_history_preferences_renders_private_owner_controls(cx: &mut TestAppContext) {
        cx.update(|cx| gpui_kit::init(cx));
        let mut desktop_entity = None;
        let (_, mut visual) = cx.add_window_view(|window, cx| {
            let desktop = cx.new(|cx| {
                let mut desktop = Desktop::new(window, cx);
                desktop.snapshot = Rc::new(json!({
                    "settings":{"theme":"dark","userName":"Preview"},
                    "agents":[],"projects":[],"tasks":[]
                }));
                desktop.preferences = Some(NativePreferences::default());
                desktop.preferences_open = true;
                desktop.service = Some(DesktopService::disconnected_for_ui_fixture());
                desktop
            });
            desktop_entity = Some(desktop.clone());
            let harness = cx.new(|_| SettingsHarness { desktop });
            gpui_kit::component::Root::new(harness, window, cx)
        });
        let desktop = desktop_entity.unwrap();
        visual.simulate_resize(size(gpui_kit::px(1200.), gpui_kit::px(800.)));
        visual.update(|_, cx| {
            desktop.update(cx, |desktop, _| {
                desktop
                    .window
                    .native_settings
                    .as_mut()
                    .unwrap()
                    .select_category("work-history");
            });
        });
        visual.update(|window, cx| window.draw(cx).clear(cx));
        assert!(visual.debug_bounds("settings-card-Work History collection").is_some());
        assert!(visual.debug_bounds("settings-card-Recorded work").is_some());
        assert!(visual.debug_bounds("settings-card-Export & delete").is_some());
        visual.read(|cx| {
            let desktop = desktop.read(cx);
            let settings = desktop.window.native_settings.as_ref().unwrap();
            assert_eq!(settings.category, "work-history");
            assert!(settings.work_history.is_some());
        });
    }

    fn preferences_window(cx: &mut TestAppContext) -> (Entity<Desktop>, &mut VisualTestContext) {
        cx.update(|cx| gpui_kit::init(cx));
        let mut desktop_entity = None;
        let (_, visual) = cx.add_window_view(|window, cx| {
            let desktop = cx.new(|cx| {
                let mut desktop = Desktop::new(window, cx);
                desktop.snapshot = Rc::new(json!({
                    "settings": {"theme":"dark", "userName":"Preview", "interfaceFontSize":14, "interfaceScale":100},
                    "agents":[], "projects":[], "tasks":[]
                }));
                desktop.preferences = Some(NativePreferences::default());
                desktop.preferences_open = true;
                desktop
            });
            desktop_entity = Some(desktop.clone());
            let harness = cx.new(|_| SettingsHarness { desktop });
            gpui_kit::component::Root::new(harness, window, cx)
        });
        (desktop_entity.unwrap(), visual)
    }

    #[gpui_kit::test]
    fn preferences_shortcuts_browse_and_return_preserve_context(cx: &mut TestAppContext) {
        let (desktop, visual) = preferences_window(cx);
        visual.simulate_resize(size(gpui_kit::px(1740.), gpui_kit::px(980.)));
        visual.update(|window, cx| window.draw(cx).clear(cx));
        let shortcut = visual.debug_bounds("preferences-jump-interface").unwrap();
        visual.simulate_click(shortcut.center(), Default::default());
        visual.update(|window, cx| window.draw(cx).clear(cx));
        visual.read(|cx| {
            let state = desktop.read(cx).native_settings.as_ref().unwrap();
            assert_eq!(state.category, "interface");
            assert_eq!(state.search_target, Some("Interface scale"));
            assert!(!state.appearance_advanced);
        });
        visual.simulate_resize(size(gpui_kit::px(680.), gpui_kit::px(760.)));
        visual.update(|window, cx| window.draw(cx).clear(cx));
        let browse = visual.debug_bounds("preferences-browse").unwrap();
        visual.simulate_click(browse.center(), Default::default());
        visual.update(|window, cx| window.draw(cx).clear(cx));
        assert!(visual.debug_bounds("settings-nav-profile").unwrap().size.width > gpui_kit::px(300.));
        visual.simulate_keystrokes("escape");
        visual.update(|window, cx| window.draw(cx).clear(cx));
        assert!(visual.debug_bounds("settings-card-Tile layout").is_some());
        visual.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-f" } else { "ctrl-f" });
        visual.simulate_input("font");
        visual.simulate_keystrokes("down");
        visual.simulate_keystrokes("enter");
        visual.update(|window, cx| window.draw(cx).clear(cx));
        let back = visual.debug_bounds("preferences-results-back").unwrap();
        visual.simulate_click(back.center(), Default::default());
        visual.update(|window, cx| window.draw(cx).clear(cx));
        assert!(visual.debug_bounds("preferences-search-result-1").is_some());
        visual.read(|cx| {
            let state = desktop.read(cx).native_settings.as_ref().unwrap();
            assert_eq!(state.search.read(cx).value().as_str(), "font");
            assert_eq!(state.search_selected, 1);
            assert!(!desktop.read(cx).busy);
        });
    }

    #[gpui_kit::test]
    fn preferences_columns_reflow_in_the_same_window(cx: &mut TestAppContext) {
        let (desktop, visual) = preferences_window(cx);
        visual.update(|window, cx| window.draw(cx).clear(cx));
        for (category, first, second) in [
            ("appearance", "settings-card-Appearance mode", "settings-card-Primary window surface"),
            ("interface", "settings-card-Tile layout", "settings-card-Interface scale"),
            ("typography", "settings-card-Fonts", "settings-card-Line height"),
            ("behaviour", "settings-card-Keyboard shortcuts", "settings-card-Workspace focus"),
            ("conversation", "settings-card-Messages", "settings-card-Streaming replies"),
            ("system-one", "settings-card-System One backend", "settings-card-System One routing"),
        ] {
            desktop.update(visual, |desktop, cx| {
                desktop.native_settings.as_mut().unwrap().select_category(category);
                cx.notify();
            });
            for width in [2400., 840., 2400.] {
                visual.simulate_resize(size(gpui_kit::px(width), gpui_kit::px(960.)));
                visual.update(|window, cx| window.draw(cx).clear(cx));
                let dialog = visual.debug_bounds("preferences-card").unwrap();
                let page = visual.debug_bounds("preferences-page").unwrap();
                let left = visual.debug_bounds(first).unwrap();
                let right = visual.debug_bounds(second).unwrap();
                let tolerance = gpui_kit::px(1.);
                assert_eq!(dialog.size.width, gpui_kit::px(width * 0.9));
                assert_eq!(dialog.center().x, gpui_kit::px(width / 2.));
                assert!(left.left() > page.left() && right.right() < page.right());
                assert!((left.size.width - right.size.width).abs() <= tolerance, "{category}");
                if width > 1000. {
                    assert!(left.right() < right.left(), "{category}: {left:?} {right:?}");
                    assert_eq!(left.top(), right.top(), "{category}");
                    assert!(right.right() - left.left() > page.size.width * 0.9);
                } else {
                    assert_eq!(left.left(), right.left(), "{category}");
                    assert!(left.bottom() < right.top(), "{category}: {left:?} {right:?}");
                }
            }
        }
    }

    #[gpui_kit::test]
    fn design_system_settings_modal_navigation_renders_rich_controls_and_stays_in_dialog(cx: &mut TestAppContext) {
        let (desktop, visual) = preferences_window(cx);
        visual.simulate_resize(size(gpui_kit::px(1200.),gpui_kit::px(800.)));
        visual.update(|window,cx| window.draw(cx).clear(cx));
        assert!(visual.debug_bounds("settings-card-Your name").is_some());
        let toolbar = visual.debug_bounds("preferences-toolbar").unwrap();
        let find = visual.debug_bounds("preferences-find").unwrap();
        let page = visual.debug_bounds("preferences-page").unwrap();
        let menu = visual.debug_bounds("preferences-navigation").unwrap();
        assert!(find.top() >= toolbar.top() && find.bottom() <= toolbar.bottom());
        assert!(find.size.width > gpui_kit::px(160.) && find.size.width < toolbar.size.width);
        assert!(toolbar.bottom() <= page.top() && page.top() == menu.top());
        assert!(menu.right() <= page.left());
        for (category,selector,card_selector) in [
            ("appearance","settings-nav-appearance","settings-card-Appearance mode"),
            ("interface","settings-nav-interface","settings-card-Tile layout"),
            ("typography","settings-nav-typography","settings-card-Fonts"),
            ("behaviour","settings-nav-behaviour","settings-card-Keyboard shortcuts"),
            ("conversation","settings-nav-conversation","settings-card-Messages"),
            ("collaboration","settings-nav-collaboration","settings-card-Project boards"),
            ("security","settings-nav-security","settings-card-Session lock"),
        ] {
            let mut button=visual.debug_bounds(selector).expect("category is present");
            if button.bottom() > gpui_kit::px(700.) {
                visual.simulate_event(gpui_kit::ScrollWheelEvent {
                    position: gpui_kit::point(button.center().x, gpui_kit::px(400.)),
                    delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-400.))),
                    modifiers: Default::default(), touch_phase: gpui_kit::TouchPhase::Moved,
                });
                visual.update(|window,cx| window.draw(cx).clear(cx));
                button=visual.debug_bounds(selector).expect("category remains present after scroll");
            }
            visual.simulate_click(button.center(),Default::default());
            visual.update(|window,cx| window.draw(cx).clear(cx));
            visual.read(|cx| {
                assert!(desktop.read(cx).preferences_open,"navigation keeps modal open");
                assert_eq!(desktop.read(cx).native_settings.as_ref().unwrap().category,category);
                assert!(!desktop.read(cx).busy,"navigation never writes settings");
                assert!(desktop.read(cx).service.is_none(),"fixture stays offline");
            });
            assert!(visual.debug_bounds(card_selector).is_some(),"category cards render");
        }
        // Compact navigation keeps every destination reachable, with form
        // content contained by the dialog instead of stretching the window.
        visual.simulate_resize(size(gpui_kit::px(700.),gpui_kit::px(700.)));
        visual.update(|window,cx| window.draw(cx).clear(cx));
        let dialog = visual.debug_bounds("preferences-card").unwrap();
        let find = visual.debug_bounds("preferences-find").unwrap();
        assert!(find.left() >= dialog.left() && find.right() <= dialog.right());
        for selector in [
            "settings-nav-profile", "settings-nav-appearance", "settings-nav-interface",
            "settings-nav-typography", "settings-nav-behaviour", "settings-nav-conversation",
            "settings-nav-agents", "settings-nav-providers", "settings-nav-accounts",
            "settings-nav-collaboration", "settings-nav-extensions", "settings-nav-mail",
            "settings-nav-security", "settings-nav-approvals", "settings-nav-secrets", "settings-nav-lan",
        ] {
            let nav = visual.debug_bounds(selector).unwrap();
            assert!(nav.size.width < gpui_kit::px(50.), "compact menu uses icons");
            assert!(nav.left() >= dialog.left() && nav.right() <= dialog.right());
        }
        desktop.update(visual, |desktop, cx| {
            desktop.native_settings.as_mut().unwrap().select_security();
            assert_eq!(desktop.native_settings.as_ref().unwrap().category, "security");
            cx.notify();
        });
        visual.simulate_resize(size(gpui_kit::px(1800.),gpui_kit::px(900.)));
        visual.update(|window,cx| window.draw(cx).clear(cx));
        let card=visual.debug_bounds("preferences-card").expect("modal card is present");
        assert_eq!(card.size.width,gpui_kit::px(1800.) * 0.9);
        assert_eq!(card.center().x,gpui_kit::px(900.));
        visual.simulate_click(gpui_kit::point(gpui_kit::px(20.),gpui_kit::px(450.)),Default::default());
        visual.read(|cx| assert!(!desktop.read(cx).preferences_open,"outside click dismisses the modal"));
    }
}

fn device_slider_update(baseline: u16, current: u16, incoming: u16) -> Option<u16> {
    (current == baseline && incoming != baseline).then_some(incoming)
}

fn configured_control_radius_slider_value() -> u16 {
    crate::control_radius::get().unwrap_or(design::radius::CONTROL as u16)
}

impl NativeSettings {
    fn sync_device_sliders(&mut self, window: &mut Window, cx: &mut Context<Desktop>) {
        let incoming = configured_control_radius_slider_value();
        let current = self.control_radius.read(cx).value().end().round() as u16;
        if let Some(value) = device_slider_update(self.control_radius_baseline, current, incoming) {
            self.control_radius.update(cx, |slider, cx| slider.set_value(f32::from(value), window, cx));
            self.control_radius_baseline = value;
        }
        let incoming = wallpaper_theme::strength();
        let current = self.wallpaper_strength.read(cx).value().end().round() as u16;
        if let Some(value) = device_slider_update(self.wallpaper_strength_baseline, current, incoming) {
            self.wallpaper_strength.update(cx, |slider, cx| slider.set_value(value as f32, window, cx));
            self.wallpaper_strength_baseline = value;
        }
        let incoming = crate::pane_border_opacity::get();
        let current = self.active_pane_border_opacity.read(cx).value().end().round() as u16;
        if let Some(value) = device_slider_update(self.pane_opacity_baseline, current, incoming) {
            self.active_pane_border_opacity.update(cx, |slider, cx| slider.set_value(value as f32, window, cx));
            self.pane_opacity_baseline = value;
        }
    }
}

#[cfg(test)]
mod interface_settings_device_slider_sync_tests {
    use super::device_slider_update;
    #[test]
    fn only_replaces_unchanged_sliders() {
        assert_eq!(device_slider_update(50, 50, 70), Some(70));
        assert_eq!(device_slider_update(50, 60, 70), None);
        assert_eq!(device_slider_update(50, 60, 60), None);
        assert_eq!(device_slider_update(50, 50, 50), None);
    }
}

#[cfg(test)]
mod custom_theme_border_tests {
    use super::blend_line;

    #[test]
    fn custom_line_and_border_opacity_compose_once() {
        let paper = 0x102030;
        let raw_line = 0x90a0b0;
        assert_eq!(blend_line(paper, raw_line, 0), paper);
        assert_eq!(blend_line(paper, raw_line, 50), 0x506070);
        assert_eq!(blend_line(paper, raw_line, 100), raw_line);
    }
}
