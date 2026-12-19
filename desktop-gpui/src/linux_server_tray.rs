//! Optional Qt tray process. The backend remains the sole lifecycle authority.
use monitter_lib::experimental_desktop::{DesktopServer, RestartMode};
use std::{io::{BufRead, BufReader, Read, Write}, path::PathBuf, process::{Command, Stdio}, sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc}, time::{Duration, Instant}};

use crate::coordinated_restart::{self, RestartPlan};

#[derive(Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct State {
    #[serde(rename = "type")]
    kind: &'static str,
    status: String,
    active_agents: Vec<String>,
    restart_pending: bool,
    restart_retryable: bool,
    confirmation_id: Option<String>,
    busy: bool,
}

#[derive(serde::Deserialize)]
struct Event { action: String, #[serde(default)] confirmation_id: Option<String> }

enum ResultMessage {
    Begun(bool, Result<monitter_lib::experimental_desktop::RestartStatus, String>),
    Polled(Result<Option<monitter_lib::experimental_desktop::RestartStatus>, String>),
    Cancelled(Result<(), String>),
    GuiRestarted(Result<(), String>),
    Replacement(Result<(), (String, bool)>),
    Activity(Result<Vec<monitter_lib::experimental_desktop::RestartAgent>, String>),
    Quit(Result<(), String>),
}

fn plan(server: &DesktopServer, gui: &PathBuf) -> Result<RestartPlan, String> {
    let profile = monitter_lib::experimental_desktop::profile_dir()?;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let image = std::env::current_exe().map_err(|e| e.to_string())?;
    let bytes = image.as_os_str().as_bytes();
    let backend = PathBuf::from(std::ffi::OsString::from_vec(bytes.strip_suffix(b" (deleted)").unwrap_or(bytes).to_vec()));
    Ok(RestartPlan { old_pid: std::process::id(), old_instance: server.instance_id().to_string(),
        backend_executable: backend, gui_app: gui.clone(),
        receipt: profile.join("restart-unused.json"), profile })
}
fn open_gui(gui: &PathBuf) -> Result<(), String> {
    let mut child = Command::new(gui).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    std::thread::sleep(Duration::from_millis(250));
    if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
        return Err(format!("GUI exited immediately: {status}"));
    }
    std::thread::spawn(move || { let _ = child.wait(); });
    Ok(())
}
fn start_worker(tx: &mpsc::Sender<ResultMessage>, job: impl FnOnce() -> ResultMessage + Send + 'static) {
    let tx = tx.clone();
    std::thread::spawn(move || { let _ = tx.send(job()); });
}
fn bounded_labels(agents: &[monitter_lib::experimental_desktop::RestartAgent]) -> Vec<String> {
    let mut labels: Vec<String> = agents.iter().take(100).map(|a|
        format!("{} — {}", a.agent_name, a.title).chars().take(80).collect()).collect();
    if agents.len() > 100 { labels.push(format!("… and {} more", agents.len() - 100)); }
    labels
}
fn labels(status: &monitter_lib::experimental_desktop::RestartStatus) -> Vec<String> {
    bounded_labels(&status.active_agents)
}
fn apply_activity(state: &mut State, activity_valid: bool, agents: Vec<String>) -> bool {
    if !activity_valid || state.busy || state.restart_pending || state.confirmation_id.is_some() || state.active_agents == agents {
        return false;
    }
    state.active_agents = agents;
    true
}
fn serialize_state(state: &State) -> Result<String, serde_json::Error> {
    let mut bounded = state.clone();
    bounded.status = bounded.status.chars().take(1024).collect();
    bounded.active_agents = bounded.active_agents.iter().take(101)
        .map(|label| label.chars().take(80).collect()).collect();
    serde_json::to_string(&bounded)
}

pub fn run(server: Arc<DesktopServer>, gui: PathBuf, shutdown: &AtomicBool) {
    let (event_tx, events) = mpsc::sync_channel::<Event>(32);
    let (state_tx, state_rx) = mpsc::sync_channel::<String>(1);
    let helper = std::env::current_exe().ok().map(|p| p.with_file_name("monitter-tray"));
    if let Some(helper) = helper {
        match Command::new(helper).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn() {
            Ok(mut child) => {
                let stdin = child.stdin.take().unwrap();
                let stdout = child.stdout.take().unwrap();
                std::thread::spawn(move || {
                    let mut stdin = stdin;
                    for line in state_rx { if writeln!(stdin, "{line}").is_err() { break; } }
                });
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stdout);
                    loop {
                        let mut line = Vec::new();
                        let count = match (&mut reader).take(4097).read_until(b'\n', &mut line) { Ok(n) => n, Err(_) => break };
                        if count == 0 || count > 4096 || !line.ends_with(b"\n") { break; }
                        if let Ok(event) = serde_json::from_slice(&line) { if event_tx.try_send(event).is_err() { break; } }
                    }
                    let _ = child.wait();
                });
            }
            Err(error) => eprintln!("Monitter tray unavailable; backend remains running: {error}"),
        }
    }
    let (tx, rx) = mpsc::channel();
    let mut state = State { kind: "state", status: "Backend running".into(), active_agents: vec![], restart_pending: false, restart_retryable: false, confirmation_id: None, busy: false };
    let mut confirmation_deadline = None;
    let mut next_poll = Instant::now();
    let mut next_activity = Instant::now();
    let mut polling = true;
    let mut activity_inflight = false;
    let mut activity_valid = false;
    let mut last_state = None;
    #[cfg(target_env = "gnu")]
    let mut last_trim = Instant::now();
    while !shutdown.load(Ordering::Relaxed) {
        #[cfg(target_env = "gnu")]
        if last_trim.elapsed() >= Duration::from_secs(60) {
            // SAFETY: malloc_trim is thread-safe and preserves live allocations.
            unsafe { libc::malloc_trim(0) };
            last_trim = Instant::now();
        }
        while let Ok(event) = events.try_recv() {
            // Any intervening user action makes the background snapshot stale.
            activity_valid = false;
            match event.action.as_str() {
                "open" if !state.busy => {
                    let result = plan(&server, &gui).and_then(|p| coordinated_restart::matching_gui_pids(&p)).and_then(|pids| {
                        if let Some(pid) = pids.first() {
                            let status = Command::new("hyprctl").args(["dispatch", "focuswindow", &format!("pid:{pid}")]).stdout(Stdio::null()).stderr(Stdio::null()).status().map_err(|e| e.to_string())?;
                            if status.success() { Ok(()) } else { Err("Could not focus existing Monitter window".into()) }
                        } else { open_gui(&gui) }
                    });
                    if let Err(e) = result { state.status = format!("Could not open Monitter: {e}"); }
                },
                "quit" if !state.busy && state.confirmation_id.is_none() => {
                    state.busy = true; state.status = "Saving and closing Monitter windows…".into();
                    let p = plan(&server, &gui);
                    start_worker(&tx, move || ResultMessage::Quit(p.and_then(|p| coordinated_restart::close_exact_gui(&p))));
                },
                "restart_gui" if !state.busy && !state.restart_pending => {
                    state.busy = true; state.status = "Saving and closing Monitter windows…".into();
                    let p = plan(&server, &gui); let gui = gui.clone();
                    start_worker(&tx, move || ResultMessage::GuiRestarted(p.and_then(|p| coordinated_restart::close_exact_gui(&p)).and_then(|_| open_gui(&gui))));
                }
                "restart_when_idle" | "request_restart_now" if !state.busy && !state.restart_pending => {
                    state.busy = true;
                    state.status = "Checking running agents…".into();
                    let owner = server.clone();
                    let immediate = event.action == "request_restart_now";
                    start_worker(&tx, move || ResultMessage::Begun(immediate, owner.begin_restart(RestartMode::Wait)));
                }
                "confirm_restart" | "decline_restart" if !state.busy && state.confirmation_id.is_some()
                    && state.confirmation_id == event.confirmation_id => {
                    state.confirmation_id = None;
                    confirmation_deadline = None;
                    state.busy = true;
                    let owner = server.clone();
                    if event.action == "confirm_restart" {
                        start_worker(&tx, move || ResultMessage::Begun(false, owner.begin_restart(RestartMode::Force)));
                    } else {
                        start_worker(&tx, move || ResultMessage::Cancelled(owner.cancel_restart()));
                    }
                }
                "retry_restart" if !state.busy && state.restart_pending && state.restart_retryable => {
                    state.restart_retryable = false;
                    state.status = "Retrying restart…".into();
                    polling = true;
                    next_poll = Instant::now();
                }
                "cancel_restart" if !state.busy && state.restart_pending => {
                    state.confirmation_id = None; confirmation_deadline = None;
                    state.busy = true; let owner = server.clone();
                    start_worker(&tx, move || ResultMessage::Cancelled(owner.cancel_restart()));
                }
                _ => {}
            }
        }
        while let Ok(result) = rx.try_recv() {
            let result = match result {
                ResultMessage::Activity(result) => {
                    activity_inflight = false;
                    let agents = match result {
                        Ok(agents) => bounded_labels(&agents),
                        Err(e) => vec![format!("Could not check running agents: {e}")],
                    };
                    apply_activity(&mut state, activity_valid, agents);
                    activity_valid = false;
                    continue;
                }
                result => result,
            };
            state.busy = false;
            match result {
                ResultMessage::Begun(true, Ok(status)) if !status.ready => {
                    state.restart_pending = true;
                    state.confirmation_id = Some(uuid::Uuid::new_v4().to_string());
                    confirmation_deadline = Some(Instant::now() + Duration::from_secs(120));
                    state.active_agents = labels(&status);
                    state.status = format!("{} active agents. Waiting for restart confirmation…", status.active_agents.len());
                    polling = false;
                }
                ResultMessage::Begun(_, Ok(status)) => { state.restart_pending = true; polling = true; state.active_agents = labels(&status); state.status = "Restart pending".into(); next_poll = Instant::now(); }
                ResultMessage::Polled(Ok(Some(status))) if status.ready => {
                    state.active_agents = labels(&status); state.busy = true; state.status = "Preparing agents and windows for restart…".into();
                    let owner = server.clone(); let p = plan(&server, &gui);
                    start_worker(&tx, move || ResultMessage::Replacement((|| {
                        let plan = p.map_err(|error| (error, true))?;
                        owner.prepare_replacement().map_err(|error| (error, true))?;
                        coordinated_restart::launch(plan)
                            .map_err(|error| (error, true))?
                            .wait_for_handoff()
                    })()));
                }
                ResultMessage::Polled(Ok(Some(status))) => { state.active_agents = labels(&status); state.status = format!("Waiting to restart — {} active agents", status.active_agents.len()); }
                ResultMessage::Polled(Ok(None)) | ResultMessage::Cancelled(Ok(())) => { state.restart_pending = false; state.restart_retryable = false; state.active_agents.clear(); state.status = "Backend running".into(); }
                ResultMessage::GuiRestarted(Ok(())) => state.status = "Backend running".into(),
                ResultMessage::Quit(Ok(())) => return,
                ResultMessage::Activity(_) => unreachable!(),
                ResultMessage::Replacement(Ok(())) => std::process::exit(0),
                ResultMessage::Replacement(Err((error, stopped))) => {
                    // Retry the original intent, especially a forced restart
                    // whose saved resume targets may already be stopped.
                    state.restart_retryable = stopped;
                    state.status = format!("Restart paused: {error}");
                    polling = false;
                }
                ResultMessage::Polled(Err(error)) => {
                    state.restart_retryable = true;
                    state.status = format!("Restart paused: {error}");
                    polling = false;
                }
                ResultMessage::Begun(_, Err(e)) => {
                    state.status = format!("Restart paused. Could not verify or prepare running agents: {e}");
                    polling = false;
                }
                ResultMessage::Cancelled(Err(e)) | ResultMessage::GuiRestarted(Err(e)) | ResultMessage::Quit(Err(e)) => { state.status = format!("Restart paused: {e}"); polling = false; }
            }
        }
        if confirmation_deadline.is_some_and(|deadline| Instant::now() >= deadline) && !state.busy {
            state.confirmation_id = None;
            confirmation_deadline = None;
            state.busy = true;
            let owner = server.clone();
            start_worker(&tx, move || ResultMessage::Cancelled(owner.cancel_restart()));
        }
        if state.restart_pending && polling && !state.busy && Instant::now() >= next_poll {
            state.busy = true; next_poll = Instant::now() + Duration::from_secs(2);
            let owner = server.clone(); start_worker(&tx, move || ResultMessage::Polled(owner.poll_restart()));
        }
        if !state.restart_pending && !state.busy && !activity_inflight && Instant::now() >= next_activity {
            activity_inflight = true; activity_valid = true; next_activity = Instant::now() + Duration::from_secs(5);
            let owner = server.clone(); start_worker(&tx, move || ResultMessage::Activity(owner.active_agents()));
        }
        // Avoid allocating JSON every 100 ms. Retry on backpressure.
        if last_state.as_ref() != Some(&state) {
            if let Ok(line) = serialize_state(&state) {
                if state_tx.try_send(line).is_ok() {
                    last_state = Some(state.clone());
                }
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn background_activity_preserves_user_operation_and_ignores_stale_results() {
        let mut state = State { kind: "state", status: "Closing".into(), active_agents: vec!["old".into()],
            restart_pending: false, restart_retryable: false, confirmation_id: None, busy: true };
        assert!(!apply_activity(&mut state, true, vec!["new".into()]));
        assert!(state.busy);
        assert_eq!(state.status, "Closing");
        state.busy = false;
        assert!(!apply_activity(&mut state, false, vec!["new".into()]));
        state.restart_pending = true;
        assert!(!apply_activity(&mut state, true, vec!["new".into()]));
        assert_eq!(state.active_agents, vec!["old"]);
    }
    #[test]
    fn unchanged_activity_does_not_change_serialized_state() {
        let mut state = State { kind: "state", status: "Backend running".into(), active_agents: vec!["agent".into()],
            restart_pending: false, restart_retryable: false, confirmation_id: None, busy: false };
        let before = serialize_state(&state).unwrap();
        assert!(!apply_activity(&mut state, true, vec!["agent".into()]));
        assert_eq!(serialize_state(&state).unwrap(), before);
        assert!(apply_activity(&mut state, true, vec!["other".into()]));
    }
    #[test]
    fn serialized_state_fits_helper_limit_for_escaped_input() {
        let state = State { kind: "state", status: "\u{1}".repeat(10000),
            active_agents: vec!["\u{1}".repeat(10000); 1000], restart_pending: true, restart_retryable: false, confirmation_id: None, busy: false };
        let line = serialize_state(&state).unwrap();
        assert!(line.len() < 64 * 1024);
        let parsed: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(parsed["activeAgents"].as_array().unwrap().len(), 101);
    }
}
