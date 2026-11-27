//! Device-local placement of workspace tabs.
use crate::Desktop;
use gpui_kit::base::Selectable as _;
use gpui_kit::{component::button::*, prelude::*, *};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Position {
    Top,
    Bottom,
}
impl Position {
    fn id(self) -> &'static str {
        match self { Self::Top => "top", Self::Bottom => "bottom" }
    }
    fn label(self) -> &'static str {
        match self { Self::Top => "Top", Self::Bottom => "Bottom" }
    }
    fn parse(value: &str) -> Self {
        match value { "bottom" => Self::Bottom, _ => Self::Top }
    }
}
const FILE: &str = "workspace-bar-position.json";
fn preference() -> &'static Mutex<Position> {
    static STATE: OnceLock<Mutex<Position>> = OnceLock::new();
    STATE.get_or_init(|| {
        let position = monitter_lib::experimental_desktop::profile_dir().ok()
            .and_then(|dir| std::fs::read(dir.join(FILE)).ok())
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .and_then(|value| value["position"].as_str().map(Position::parse))
            .unwrap_or(Position::Top);
        Mutex::new(position)
    })
}
pub(crate) fn position() -> Position {
    preference().lock().map(|value| *value).unwrap_or(Position::Top)
}
fn set_position(position: Position) -> Result<(), String> {
    let mut current = preference().lock().map_err(|_| "Workspace bar preference is unavailable".to_owned())?;
    let dir = monitter_lib::experimental_desktop::profile_dir().map_err(|error| error.to_string())?;
    let temp = dir.join(format!(".{FILE}.{}.tmp", std::process::id()));
    let bytes = serde_json::to_vec_pretty(&serde_json::json!({"position": position.id()})).map_err(|error| error.to_string())?;
    std::fs::write(&temp, bytes).map_err(|error| error.to_string())?;
    std::fs::rename(temp, dir.join(FILE)).map_err(|error| error.to_string())?;
    *current = position;
    Ok(())
}
pub(crate) fn render_control(cx: &mut Context<Desktop>) -> Div {
    let selected = position();
    div().flex().flex_wrap().gap(px(crate::design::space::TIGHT)).children(
        [Position::Top, Position::Bottom].map(|choice| {
            Button::new(SharedString::from(format!("workspace-bar-position-{}", choice.id())))
                .selected(selected == choice)
                .label(if selected == choice { format!("✓ {}", choice.label()) } else { choice.label().to_owned() })
                .on_click(cx.listener(move |view, _, window, cx| {
                    if let Err(error) = set_position(choice) { view.window.error = Some(error); }
                    cx.notify();
                    window.refresh();
                }))
        })
    )
}
#[cfg(test)]
mod tests {
    use super::Position;
    #[test]
    fn invalid_or_missing_position_defaults_to_top() {
        assert_eq!(Position::parse("bottom"), Position::Bottom);
        assert_eq!(Position::parse("top"), Position::Top);
        assert_eq!(Position::parse("unknown"), Position::Top);
    }
}
