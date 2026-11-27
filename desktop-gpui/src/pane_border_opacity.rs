//! Device-local focus outline opacity, independent of structural dividers.
use std::sync::{Mutex, OnceLock, atomic::{AtomicU64, Ordering}};

static SAVE_LOCK: Mutex<()> = Mutex::new(());
static GENERATION: AtomicU64 = AtomicU64::new(0);

const FILE: &str = "pane-border-opacity.json";

fn state() -> &'static Mutex<u16> {
    static STATE: OnceLock<Mutex<u16>> = OnceLock::new();
    STATE.get_or_init(|| {
        let value = monitter_lib::experimental_desktop::profile_dir().ok()
            .and_then(|dir| std::fs::read(dir.join(FILE)).ok())
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .and_then(|value| value["opacity"].as_u64())
            .filter(|value| *value <= 100)
            .unwrap_or(100) as u16;
        Mutex::new(value)
    })
}

pub fn get() -> u16 {
    if let Some(value) = crate::custom_theme_live::device("activePaneBorderOpacity").and_then(|v| v.as_u64()).filter(|v| *v <= 100) { return value as u16; }
    state().lock().map(|value| *value).unwrap_or(100)
}

pub fn preview(opacity: u16) {
    if let Ok(mut value) = state().lock() {
        GENERATION.fetch_add(1, Ordering::SeqCst);
        *value = opacity.min(100);
    }
}

/// Commit only when the slider is released, avoiding disk writes during drag.
/// A newer preview or save supersedes this operation, including while I/O runs.
pub fn save(opacity: u16) -> Result<(), String> {
    let opacity = opacity.min(100);
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let _guard = SAVE_LOCK.lock().map_err(|_| "Pane border preference lock unavailable.".to_owned())?;
    if GENERATION.load(Ordering::SeqCst) != generation { return Err("Pane border opacity change was superseded.".into()); }
    let dir = monitter_lib::experimental_desktop::profile_dir().map_err(|e| e.to_string())?;
    let temporary = dir.join(format!(".{FILE}.{}.{generation}.tmp", std::process::id()));
    std::fs::write(&temporary, format!("{{\"opacity\":{opacity}}}\n")).map_err(|e| e.to_string())?;
    if GENERATION.load(Ordering::SeqCst) != generation {
        let _ = std::fs::remove_file(&temporary);
        return Err("Pane border opacity change was superseded.".into());
    }
    if let Err(error) = std::fs::rename(&temporary, dir.join(FILE)) {
        let _ = std::fs::remove_file(&temporary);
        return Err(error.to_string());
    }
    let mut value = state().lock().map_err(|_| "Pane border preference state unavailable.".to_owned())?;
    if GENERATION.load(Ordering::SeqCst) != generation { return Err("Pane border opacity change was superseded.".into()); }
    *value = opacity;
    Ok(())
}
