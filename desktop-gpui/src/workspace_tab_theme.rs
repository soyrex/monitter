//! Device-local override for workspace tab colours; saved workspace colours stay intact.
use std::sync::{Mutex, OnceLock};
const FILE: &str = "workspace-tab-accent.json";
fn preference() -> &'static Mutex<bool> {
    static STATE: OnceLock<Mutex<bool>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(monitter_lib::experimental_desktop::profile_dir().ok()
        .and_then(|dir| std::fs::read(dir.join(FILE)).ok())
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|value| value["enabled"].as_bool()).unwrap_or(false)))
}
pub(crate) fn enabled() -> bool {
    if let Some(value) = crate::custom_theme_live::device("workspaceTabAccent").and_then(|v| v.as_bool()) { return value; }
    preference().lock().map(|v| *v).unwrap_or(false)
}
pub(crate) fn set_enabled(value: bool) -> Result<(), String> {
    let mut current = preference().lock().map_err(|_| "Workspace tab colour preference is unavailable".to_owned())?;
    let dir = monitter_lib::experimental_desktop::profile_dir().map_err(|e| e.to_string())?;
    let temp = dir.join(format!(".{FILE}.{}.tmp", std::process::id()));
    std::fs::write(&temp, format!("{{\"enabled\":{value}}}\n")).map_err(|e| e.to_string())?;
    std::fs::rename(temp, dir.join(FILE)).map_err(|e| e.to_string())?;
    *current = value;
    Ok(())
}
