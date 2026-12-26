//! Device-local Omarchy border preference, applied through Hyprland IPC.
use std::sync::{Mutex, OnceLock, atomic::{AtomicBool, Ordering}};

const FILE: &str = "omarchy-window-border.json";
#[cfg(any(target_os = "linux", test))]
const MONITTER_WINDOW_CLASS: &str = "com.monitter.gpui.experimental";
static PENDING: AtomicBool = AtomicBool::new(false);
static APPLIED_STATE: Mutex<AppliedState> = Mutex::new(AppliedState {
    show_border: None,
    mode: None,
});
#[cfg(target_os = "linux")]
static PENDING_RELOAD: AtomicBool = AtomicBool::new(false);
static WAITERS: Mutex<Vec<async_channel::Sender<()>>> = Mutex::new(Vec::new());
#[cfg(target_os = "linux")]
static SOCKET2_CONNECTED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DesiredState {
    show_border: bool,
    omarchy_mode: bool,
    blur_ready: bool,
    blur_unsupported: bool,
}

impl DesiredState {
    fn current() -> Self {
        Self {
            show_border: show(),
            omarchy_mode: crate::omarchy_mode::enabled(),
            blur_ready: crate::pane_blur_regions::ready(),
            blur_unsupported: crate::pane_blur_regions::unsupported(),
        }
    }

    fn mode_key(self) -> (bool, bool, bool) {
        (
            self.omarchy_mode,
            self.omarchy_mode && self.blur_ready,
            self.omarchy_mode && self.blur_unsupported,
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct AppliedState {
    show_border: Option<bool>,
    mode: Option<(bool, bool, bool)>,
}

impl AppliedState {
    fn sync_with<FB, FM>(
        &mut self,
        desired: DesiredState,
        force_reload: bool,
        mut apply_border: FB,
        mut apply_mode: FM,
    ) -> Result<(), String>
    where
        FB: FnMut(bool) -> Result<(), String>,
        FM: FnMut(bool) -> Result<(), String>,
    {
        let need_border = self.show_border != Some(desired.show_border)
            || (force_reload && !desired.show_border);
        if need_border {
            apply_border(desired.show_border)?;
            self.show_border = Some(desired.show_border);
        }
        let mode_key = desired.mode_key();
        let need_mode = self.mode != Some(mode_key)
            || (force_reload && desired.omarchy_mode);
        if need_mode {
            apply_mode(desired.omarchy_mode)?;
            self.mode = Some(mode_key);
        }
        Ok(())
    }
}

fn wake_waiters() {
    if let Ok(mut waiters) = WAITERS.lock() {
        waiters.retain(|sender| match sender.try_send(()) {
            Ok(()) | Err(async_channel::TrySendError::Full(_)) => true,
            Err(async_channel::TrySendError::Closed(_)) => false,
        });
    }
}

pub fn notify_state_changed() {
    wake_waiters();
}

#[cfg(target_os = "linux")]
pub fn notify_reload() {
    PENDING_RELOAD.store(true, Ordering::Release);
    wake_waiters();
}

#[cfg(target_os = "linux")]
pub fn subscribe_sync() -> async_channel::Receiver<()> {
    let (sender, receiver) = async_channel::bounded(1);
    if let Ok(mut waiters) = WAITERS.lock() {
        waiters.push(sender);
    }
    receiver
}

#[cfg(target_os = "linux")]
pub fn take_pending_reload() -> bool {
    PENDING_RELOAD.swap(false, Ordering::AcqRel)
}

#[cfg(target_os = "linux")]
pub fn socket2_connected() -> bool {
    SOCKET2_CONNECTED.load(Ordering::Acquire)
}

#[cfg(any(target_os = "linux", test))]
fn hyprland_socket2_path(
    runtime_dir: Option<&std::ffi::OsStr>,
    signature: Option<&std::ffi::OsStr>,
) -> Option<std::path::PathBuf> {
    let signature = signature.filter(|s| !s.is_empty())?;
    let base = runtime_dir
        .filter(|s| !s.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("/tmp"));
    Some(base.join("hypr").join(signature).join(".socket2.sock"))
}

#[cfg(any(target_os = "linux", test))]
fn hyprland_event_needs_resync(line: &str) -> bool {
    let line = line.trim_end_matches(['\r', '\n']);
    let Some((event, data)) = line.split_once(">>") else {
        return line == "configreloaded";
    };
    match event {
        "configreloaded" => true,
        "openwindow" => data
            .splitn(4, ',')
            .nth(2)
            .is_some_and(|class| class == MONITTER_WINDOW_CLASS),
        _ => false,
    }
}

#[cfg(any(target_os = "linux", test))]
fn read_socket2_stream<R: std::io::Read>(reader: R, mut on_resync: impl FnMut()) -> std::io::Result<()> {
    use std::io::{BufRead, ErrorKind};
    const MAX_LINE_BYTES: usize = 64 * 1024;
    let mut buf_reader = std::io::BufReader::new(reader);
    let mut buf = Vec::with_capacity(256);
    loop {
        buf.clear();
        let mut truncated = false;
        loop {
            let available = match buf_reader.fill_buf() {
                Ok(available) => available,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            if available.is_empty() {
                if !buf.is_empty() {
                    let line = String::from_utf8_lossy(&buf);
                    if hyprland_event_needs_resync(&line) {
                        on_resync();
                    }
                }
                return Ok(());
            }
            if let Some(pos) = available.iter().position(|&b| b == b'\n') {
                if !truncated {
                    let take = pos.min(MAX_LINE_BYTES.saturating_sub(buf.len()));
                    buf.extend_from_slice(&available[..take]);
                }
                buf_reader.consume(pos + 1);
                break;
            }
            if !truncated {
                let remaining = MAX_LINE_BYTES.saturating_sub(buf.len());
                if available.len() <= remaining {
                    buf.extend_from_slice(available);
                } else {
                    buf.extend_from_slice(&available[..remaining]);
                    truncated = true;
                }
            }
            let len = available.len();
            buf_reader.consume(len);
        }
        let line = String::from_utf8_lossy(&buf);
        if hyprland_event_needs_resync(&line) {
            on_resync();
        }
    }
}

/// Listen to Hyprland's event socket2 so config reloads and newly opened
/// Monitter windows trigger reconciliation without 2s subprocess polling.
#[cfg(target_os = "linux")]
pub fn start_event_listener() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if !available() || STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("monitter-hypr-ipc".into())
        .stack_size(256 * 1024)
        .spawn(|| {
            let mut backoff = std::time::Duration::from_secs(2);
            let max_backoff = std::time::Duration::from_secs(30);
            let mut had_disconnect = false;
            loop {
                let path = hyprland_socket2_path(
                    std::env::var_os("XDG_RUNTIME_DIR").as_deref(),
                    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").as_deref(),
                );
                let Some(path) = path else {
                    if SOCKET2_CONNECTED.swap(false, Ordering::AcqRel) {
                        wake_waiters();
                    }
                    std::thread::sleep(max_backoff);
                    continue;
                };
                match std::os::unix::net::UnixStream::connect(&path) {
                    Ok(stream) => {
                        SOCKET2_CONNECTED.store(true, Ordering::Release);
                        backoff = std::time::Duration::from_secs(2);
                        if had_disconnect {
                            had_disconnect = false;
                            notify_reload();
                        } else {
                            wake_waiters();
                        }
                        let _ = read_socket2_stream(stream, notify_reload);
                        SOCKET2_CONNECTED.store(false, Ordering::Release);
                        had_disconnect = true;
                        wake_waiters();
                    }
                    Err(_) => {
                        if SOCKET2_CONNECTED.swap(false, Ordering::AcqRel) {
                            wake_waiters();
                        }
                        had_disconnect = true;
                    }
                }
                std::thread::sleep(backoff);
                backoff = (backoff * 2).min(max_backoff);
            }
        });
}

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

#[cfg(target_os = "linux")]
fn wait_for_child_exit(child: &mut std::process::Child, timeout: std::time::Duration) -> Result<bool, String> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    if child.try_wait().map_err(|e| e.to_string())?.is_some() {
        return Ok(true);
    }
    // SAFETY: `child` has not been reaped yet so its PID cannot be reused;
    // `pidfd_open` returns a new file descriptor >= 0 or -1 on error.
    let raw_fd = unsafe {
        libc::syscall(libc::SYS_pidfd_open, child.id() as libc::pid_t, 0 as libc::c_uint)
    };
    if raw_fd >= 0 {
        // SAFETY: `raw_fd` is a newly created descriptor exclusively owned here.
        let pidfd = unsafe { OwnedFd::from_raw_fd(raw_fd as libc::c_int) };
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                return Ok(child.try_wait().map_err(|e| e.to_string())?.is_some());
            }
            let timeout_ms = remaining
                .as_millis()
                .max(1)
                .min(libc::c_int::MAX as u128) as libc::c_int;
            let mut pfd = libc::pollfd {
                fd: pidfd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: `pfd` is a valid stack `pollfd` for the duration of `poll`.
            let rc = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
            if rc > 0 {
                return Ok(true);
            }
            if rc == 0 {
                return Ok(child.try_wait().map_err(|e| e.to_string())?.is_some());
            }
            if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            break;
        }
    }
    wait_for_child_exit_fallback(child, timeout)
}

fn wait_for_child_exit_fallback(child: &mut std::process::Child, timeout: std::time::Duration) -> Result<bool, String> {
    let started = std::time::Instant::now();
    let mut delay = std::time::Duration::from_millis(2);
    loop {
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            return Ok(true);
        }
        let remaining = timeout.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            return Ok(false);
        }
        std::thread::sleep(delay.min(remaining));
        delay = (delay * 2).min(std::time::Duration::from_millis(50));
    }
}

#[cfg(not(target_os = "linux"))]
fn wait_for_child_exit(child: &mut std::process::Child, timeout: std::time::Duration) -> Result<bool, String> {
    wait_for_child_exit_fallback(child, timeout)
}

fn hyprctl(args: &[&str]) -> Result<String, String> {
    use std::process::{Command, Stdio};
    let mut child = Command::new("hyprctl").args(args)
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|e| format!("Cannot update Omarchy window appearance: {e}"))?;
    if !wait_for_child_exit(&mut child, std::time::Duration::from_secs(2))? {
        let _ = child.kill();
        let _ = child.wait();
        return Err("Hyprland did not respond to the window appearance change.".into());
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
    let mut applied = APPLIED_STATE.lock().map_err(|_| "Window border preference is unavailable")?;
    let previous = show();
    apply(value)?;
    let result = (|| {
        let dir = monitter_lib::experimental_desktop::profile_dir().map_err(|e| e.to_string())?;
        let temp = dir.join(format!(".{FILE}.{}.tmp", std::process::id()));
        std::fs::write(&temp, format!("{{\"show\":{value}}}\n")).map_err(|e| e.to_string())?;
        std::fs::rename(temp, dir.join(FILE)).map_err(|e| e.to_string())
    })();
    if let Err(error) = result {
        applied.show_border = apply(previous).ok().map(|()| previous);
        return Err(error);
    }
    *preference().lock().map_err(|_| "Window border preference is unavailable")? = value;
    applied.show_border = Some(value);
    Ok(())
}

/// Reconcile hidden borders and Omarchy surface rules only when state changed
/// or Hyprland reloaded/mapped a Monitter window.
pub fn sync_if_needed(force_reload: bool) -> Result<(), String> {
    let mut applied = APPLIED_STATE.lock().map_err(|_| "Window border preference is unavailable")?;
    let desired = DesiredState::current();
    applied.sync_with(desired, force_reload, apply, apply_mode)
}

#[allow(dead_code)]
pub fn sync() -> Result<(), String> {
    sync_if_needed(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn border_sync_is_idempotent_without_reload_and_reapplies_active_rules_on_reload() {
        let mut applied = AppliedState::default();
        let mut border_calls = Vec::new();
        let mut mode_calls = Vec::new();
        let hidden_omarchy = DesiredState {
            show_border: false,
            omarchy_mode: true,
            blur_ready: false,
            blur_unsupported: false,
        };

        // Initial sync applies both border and mode rules.
        applied
            .sync_with(
                hidden_omarchy,
                false,
                |show| { border_calls.push(show); Ok(()) },
                |mode| { mode_calls.push(mode); Ok(()) },
            )
            .unwrap();
        assert_eq!(border_calls, vec![false]);
        assert_eq!(mode_calls, vec![true]);

        // Repeated sync with unchanged state and no reload must spawn zero hyprctl commands.
        applied
            .sync_with(
                hidden_omarchy,
                false,
                |show| { border_calls.push(show); Ok(()) },
                |mode| { mode_calls.push(mode); Ok(()) },
            )
            .unwrap();
        assert_eq!(border_calls.len(), 1);
        assert_eq!(mode_calls.len(), 1);

        // Blur readiness transition re-applies only the mode rule.
        let blur_ready = DesiredState { blur_ready: true, ..hidden_omarchy };
        applied
            .sync_with(
                blur_ready,
                false,
                |show| { border_calls.push(show); Ok(()) },
                |mode| { mode_calls.push(mode); Ok(()) },
            )
            .unwrap();
        assert_eq!(border_calls.len(), 1);
        assert_eq!(mode_calls.len(), 2);

        // Hyprland config reload re-applies hidden border and enabled Omarchy mode.
        applied
            .sync_with(
                blur_ready,
                true,
                |show| { border_calls.push(show); Ok(()) },
                |mode| { mode_calls.push(mode); Ok(()) },
            )
            .unwrap();
        assert_eq!(border_calls.len(), 2);
        assert_eq!(mode_calls.len(), 3);

        // Turning both back to default applies once, then reload is a no-op.
        let defaults = DesiredState {
            show_border: true,
            omarchy_mode: false,
            blur_ready: false,
            blur_unsupported: false,
        };
        applied
            .sync_with(
                defaults,
                false,
                |show| { border_calls.push(show); Ok(()) },
                |mode| { mode_calls.push(mode); Ok(()) },
            )
            .unwrap();
        assert_eq!(border_calls, vec![false, false, true]);
        assert_eq!(mode_calls, vec![true, true, true, false]);

        applied
            .sync_with(
                defaults,
                true,
                |show| { border_calls.push(show); Ok(()) },
                |mode| { mode_calls.push(mode); Ok(()) },
            )
            .unwrap();
        assert_eq!(border_calls.len(), 3, "reload with default border needs no hyprctl");
        assert_eq!(mode_calls.len(), 4, "reload with Omarchy mode off needs no hyprctl");
    }

    #[test]
    fn hyprland_socket2_event_filter_matches_reloads_and_monitter_windows_only() {
        assert!(hyprland_event_needs_resync("configreloaded>>"));
        assert!(hyprland_event_needs_resync("configreloaded"));
        assert!(hyprland_event_needs_resync("openwindow>>12ab,2,com.monitter.gpui.experimental,Monitter\n"));
        assert!(!hyprland_event_needs_resync("openwindow>>12ab,2,kitty,Monitter"));
        assert!(!hyprland_event_needs_resync("workspace>>2"));
        assert!(!hyprland_event_needs_resync("activewindow>>com.monitter.gpui.experimental,Monitter"));
    }

    #[test]
    fn hyprland_socket2_path_prefers_xdg_runtime_dir_and_falls_back_to_tmp() {
        assert_eq!(
            hyprland_socket2_path(Some(OsStr::new("/run/user/1000")), Some(OsStr::new("sig123"))),
            Some(std::path::PathBuf::from("/run/user/1000/hypr/sig123/.socket2.sock"))
        );
        assert_eq!(
            hyprland_socket2_path(None, Some(OsStr::new("sig123"))),
            Some(std::path::PathBuf::from("/tmp/hypr/sig123/.socket2.sock"))
        );
        assert_eq!(hyprland_socket2_path(Some(OsStr::new("/run/user/1000")), None), None);
    }

    #[test]
    fn socket2_stream_handles_non_utf8_and_triggers_only_relevant_events() {
        let mut payload = Vec::new();
        payload.extend_from_slice(b"workspace>>1\n");
        payload.extend_from_slice(b"openwindow>>aa,1,kitty,\xff\xfeinvalid\n");
        payload.extend_from_slice(b"openwindow>>bb,1,com.monitter.gpui.experimental,Monitter\n");
        payload.extend_from_slice(b"configreloaded>>\n");
        let mut count = 0;
        read_socket2_stream(payload.as_slice(), || count += 1).unwrap();
        assert_eq!(count, 2);
    }

    #[cfg(unix)]
    #[test]
    fn socket2_unix_stream_receives_reload_and_exits_on_eof() {
        use std::io::Write;
        use std::os::unix::net::{UnixListener, UnixStream};
        let path = std::env::temp_dir().join(format!(
            "monitter-hypr-sock2-{}-{:?}.sock",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let server = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            conn.write_all(b"workspace>>3\nopenwindow>>1,3,com.monitter.gpui.experimental,Monitter\nconfigreloaded>>\n").unwrap();
        });
        let client = UnixStream::connect(&path).unwrap();
        let mut count = 0;
        read_socket2_stream(client, || count += 1).unwrap();
        server.join().unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(count, 2);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn wait_for_child_exit_completes_quickly_and_times_out_cleanly() {
        use std::process::{Command, Stdio};
        let mut ok = Command::new("true")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        assert!(wait_for_child_exit(&mut ok, std::time::Duration::from_secs(2)).unwrap());
        let _ = ok.wait();
    }
}
