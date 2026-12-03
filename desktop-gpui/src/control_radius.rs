//! Device-local override for the desktop control corner radius.
use std::io::Write;
use std::sync::{Mutex, OnceLock};

const FILE: &str = "control-radius.json";
pub const MAX: u16 = 10;

#[derive(Default, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Preference {
    control_radius: Option<u16>,
}

fn state() -> &'static Mutex<Option<u16>> {
    static STATE: OnceLock<Mutex<Option<u16>>> = OnceLock::new();
    STATE.get_or_init(|| {
        let saved = monitter_lib::experimental_desktop::profile_dir()
            .ok()
            .and_then(|dir| std::fs::read(dir.join(FILE)).ok())
            .and_then(|bytes| serde_json::from_slice::<Preference>(&bytes).ok())
            .and_then(|preference| preference.control_radius)
            .filter(|radius| *radius <= MAX);
        Mutex::new(saved)
    })
}

pub fn get() -> Option<u16> {
    state().lock().ok().and_then(|value| *value)
}

pub fn save(radius: Option<u16>) -> Result<(), String> {
    if radius.is_some_and(|value| value > MAX) {
        return Err("Control corner radius must be between 0 and 10 px.".into());
    }
    let mut stored = state().lock().map_err(|error| error.to_string())?;
    if *stored == radius {
        return Ok(());
    }

    let dir = monitter_lib::experimental_desktop::profile_dir()?;
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let temporary = dir.join(format!(".{FILE}.{}.tmp", std::process::id()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|error| error.to_string())?;
    let result = (|| {
        serde_json::to_writer(
            &mut file,
            &Preference {
                control_radius: radius,
            },
        )
        .map_err(|error| error.to_string())?;
        writeln!(file).map_err(|error| error.to_string())?;
        file.sync_all().map_err(|error| error.to_string())?;
        std::fs::rename(&temporary, dir.join(FILE)).map_err(|error| error.to_string())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temporary);
    }
    result?;
    *stored = radius;
    Ok(())
}
