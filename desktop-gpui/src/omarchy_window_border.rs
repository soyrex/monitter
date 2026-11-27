//! Device-local Omarchy border preference, applied through Hyprland IPC.
use std::sync::{Mutex, OnceLock, atomic::{AtomicBool, Ordering}};

const FILE: &str = "omarchy-window-border.json";
static OPERATION: Mutex<()> = Mutex::new(());
static APPLIED: AtomicBool = AtomicBool::new(false);
static PENDING: AtomicBool = AtomicBool::new(false);
static MODE_APPLIED: AtomicBool = AtomicBool::new(false);
static LAST_MODE: AtomicBool = AtomicBool::new(false);

pub fn available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| cfg!(target_os = "linux")
        && std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
        && std::env::var_os("OMARCHY_PATH").is_some())
}
fn preference() -> &'static Mutex<bool> {
    static STATE: OnceLock<Mutex<bool>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(
        monitter_lib::experimental_desktop::profile_dir().ok()
            .and_then(|dir| std::fs::read(dir.join(FILE)).ok())
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .and_then(|value| value["show"].as_bool()).unwrap_or(true)))
}
pub fn show() -> bool { preference().lock().map(|v| *v).unwrap_or(true) }
pub fn pending() -> bool { PENDING.load(Ordering::Relaxed) }
pub fn begin_change() -> bool { !PENDING.swap(true, Ordering::Relaxed) }
pub fn end_change() { PENDING.store(false, Ordering::Relaxed); }

/// Run on the background executor. Named rules are replaced, not accumulated;
/// disabling our rule restores the user's configured border rather than a guess.
fn apply(show: bool) -> Result<(), String> {
    let script = format!("local r=hl.window_rule({{name=\"monitter-outer-window-border\",match={{class=\"^com[.]monitter[.]gpui[.]experimental$\"}},border_size=0}}); r:set_enabled({})", !show);
    run_lua(&script)
}

fn apply_mode(enabled: bool) -> Result<(), String> {
    // Enable compositor blur only after nonempty pane masks are committed.
    // Hyprland 0.56's shader-blend path ignores protocol blur regions.
    let requested = enabled && crate::pane_blur_regions::ready();
    let mut query_error = None;
    let standard_path = if requested {
        match hyprctl(&["-j", "getoption", "render:use_shader_blur_blend"])
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).map_err(|e| e.to_string())) {
            Ok(value) => value["int"].as_i64() == Some(0),
            Err(error) => { query_error = Some(error); false }
        }
    } else { false };
    let no_blur = !requested || !standard_path;
    let script = format!("local r=hl.window_rule({{name=\"monitter-omarchy-surface\",match={{class=\"^com[.]monitter[.]gpui[.]experimental$\"}},no_blur={no_blur},no_shadow=true,border_size=0}}); r:set_enabled({enabled})");
    run_lua(&script)?;
    if let Some(error) = query_error { return Err(error); }
    if enabled && crate::pane_blur_regions::unsupported() {
        return Err("This compositor does not expose the pane blur-region protocol.".into());
    }
    if requested && !standard_path {
        return Err("Pane blur requires Hyprland's standard blur path (render:use_shader_blur_blend = false).".into());
    }
    Ok(())
}

fn run_lua(script: &str) -> Result<(), String> {
    hyprctl(&["eval", script]).map(|_| ())
}

fn hyprctl(args: &[&str]) -> Result<String, String> {
    use std::process::{Command, Stdio};
    let mut child = Command::new("hyprctl").args(args)
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|e| format!("Cannot update Omarchy window appearance: {e}"))?;
    let started = std::time::Instant::now();
    loop {
        if child.try_wait().map_err(|e| e.to_string())?.is_some() { break; }
        if started.elapsed() > std::time::Duration::from_secs(2) {
            let _ = child.kill(); let _ = child.wait();
            return Err("Hyprland did not respond to the window appearance change.".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!("Cannot update Omarchy window appearance: {}{}",
            String::from_utf8_lossy(&output.stdout).trim(), String::from_utf8_lossy(&output.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

pub fn set_show(value: bool) -> Result<(), String> {
    if !available() { return Err("Outer window border control requires Omarchy and Hyprland.".into()); }
    let _operation = OPERATION.lock().map_err(|_| "Window border preference is unavailable")?;
    let previous = show();
    apply(value)?;
    let result = (|| {
        let dir = monitter_lib::experimental_desktop::profile_dir().map_err(|e| e.to_string())?;
        let temp = dir.join(format!(".{FILE}.{}.tmp", std::process::id()));
        std::fs::write(&temp, format!("{{\"show\":{value}}}\n")).map_err(|e| e.to_string())?;
        std::fs::rename(temp, dir.join(FILE)).map_err(|e| e.to_string())
    })();
    if let Err(error) = result { let _ = apply(previous); return Err(error); }
    *preference().lock().map_err(|_| "Window border preference is unavailable")? = value;
    APPLIED.store(true, Ordering::Relaxed);
    Ok(())
}

/// Reconcile hidden borders after theme/config reloads and for new windows.
pub fn sync() -> Result<(), String> {
    let _operation = OPERATION.lock().map_err(|_| "Window border preference is unavailable")?;
    let shown = show();
    if !shown || !APPLIED.load(Ordering::Relaxed) {
        apply(shown)?;
        APPLIED.store(true, Ordering::Relaxed);
    }
    let mode = crate::omarchy_mode::enabled();
    if mode || !MODE_APPLIED.load(Ordering::Relaxed) || mode != LAST_MODE.load(Ordering::Relaxed) {
        apply_mode(mode)?;
        LAST_MODE.store(mode, Ordering::Relaxed);
        MODE_APPLIED.store(true, Ordering::Relaxed);
    }
    Ok(())
}
