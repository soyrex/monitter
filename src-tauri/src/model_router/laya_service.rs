//! Lazy, loopback-only Laya service. Never downloads models or replaces an external server.
use std::{
    fs::{self, OpenOptions},
    net::{SocketAddr, TcpStream},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Condvar, Mutex, MutexGuard, OnceLock},
    time::{Duration, Instant},
};

// Test-only handles used by the fake child and the fake environment.
#[cfg(test)]
use std::sync::{atomic::{AtomicUsize, Ordering}, Arc};

/// A spawned Laya service owned by Monitter. Only this handle may ever be stopped.
struct OwnedService {
    child: ManagedChild,
    last_used: Instant,
}

/// How long a spawned service may stay idle before the reaper stops it.
const IDLE_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// How often the reaper inspects the owned child.
const REAP_INTERVAL: Duration = Duration::from_secs(30);
/// How long startup waits for the service to answer a health check.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(60);
/// How often startup re-checks the service while waiting.
const POLL_INTERVAL: Duration = Duration::from_millis(250);

/// Exit status of the owned child, kept as text so fakes need no real `ExitStatus`.
#[derive(Clone, Debug)]
struct ExitStatusLike(String);

impl std::fmt::Display for ExitStatusLike {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A child handle that never touches a real process.
#[cfg(test)]
struct FakeChild {
    exit_code: Option<i32>,
    kills: Arc<AtomicUsize>,
}

#[cfg(test)]
impl FakeChild {
    fn try_wait(&mut self) -> Option<ExitStatusLike> {
        self.exit_code.map(|code| ExitStatusLike(format!("exit status: {code}")))
    }

    fn kill_and_wait(&mut self) {
        self.kills.fetch_add(1, Ordering::SeqCst);
    }
}

/// A child handle that can be polled and stopped without blocking the coordinator lock.
enum ManagedChild {
    Real(Child),
    #[cfg(test)]
    Fake(FakeChild),
}

impl ManagedChild {
    /// Poll the child without blocking. `Ok(None)` means it is still running.
    fn try_wait(&mut self) -> Result<Option<ExitStatusLike>, String> {
        match self {
            ManagedChild::Real(child) => child
                .try_wait()
                .map(|status| status.map(|status| ExitStatusLike(status.to_string())))
                .map_err(|error| error.to_string()),
            #[cfg(test)]
            ManagedChild::Fake(fake) => Ok(fake.try_wait()),
        }
    }

    /// Stop the child and reap it. Always called outside the coordinator lock.
    fn kill_and_wait(&mut self) {
        match self {
            ManagedChild::Real(child) => {
                let _ = child.kill();
                let _ = child.wait();
            }
            #[cfg(test)]
            ManagedChild::Fake(fake) => fake.kill_and_wait(),
        }
    }
}

/// The environment-dependent operations the coordinator needs. Fakes implement this
/// trait so startup can be exercised without real processes or the loopback port.
trait ServiceEnv: Send + Sync {
    /// True when something is already listening on the loopback port.
    fn is_listening(&self) -> bool;
    /// Ask the listening service which model it serves.
    fn check_health(&self) -> Result<String, String>;
    /// Start the user's installed CLI, returning the child and its log directory.
    fn spawn(&self, api_key: Option<&str>) -> Result<(ManagedChild, PathBuf), String>;
}

/// The production environment: the user's installed Laya CLI on the loopback port.
struct RealEnv;

impl ServiceEnv for RealEnv {
    fn is_listening(&self) -> bool {
        listening()
    }

    fn check_health(&self) -> Result<String, String> {
        health_model()
    }

    fn spawn(&self, api_key: Option<&str>) -> Result<(ManagedChild, PathBuf), String> {
        let home = std::env::var_os("HOME").map(PathBuf::from)
            .ok_or("Cannot locate the local Laya installation without HOME.")?;
        let root = home.join("code/laya.cpp");
        let cli = std::env::var_os("LAYA_CLI_PATH").map(PathBuf::from)
            .unwrap_or_else(|| root.join("build-coreml/bin/laya-cli"));
        let model = std::env::var_os("LAYA_MODEL_DIR").map(PathBuf::from)
            .unwrap_or_else(|| root.join("models/laya"));
        if !cli.is_absolute() || !cli.is_file() || !model.is_absolute() || !model.join("rl_agent_config.json").is_file() {
            return Err("Local Laya is not installed. Set absolute LAYA_CLI_PATH and LAYA_MODEL_DIR paths; Monitter does not download a binary or model.".into());
        }
        let backend = std::env::var("LAYA_RUNTIME_BACKEND")
            .unwrap_or_else(|_| if cfg!(all(target_os = "macos", target_arch = "aarch64")) { "coreml" } else { "cpu" }.into());
        if !matches!(backend.as_str(), "coreml" | "cpu" | "cuda" | "vulkan") {
            return Err("LAYA_RUNTIME_BACKEND must be coreml, cpu, cuda, or vulkan.".into());
        }
        let log_dir = home.join(".monitter/laya-service");
        fs::create_dir_all(&log_dir).map_err(|e| format!("Could not create Laya log directory: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&log_dir, fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
        }
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let log = options.open(log_dir.join("server.log")).map_err(|e| e.to_string())?;
        let error_log = log.try_clone().map_err(|e| e.to_string())?;
        let mut command = Command::new(&cli);
        command.arg(format!("--{backend}"))
            .args(["--server", "--host", "127.0.0.1", "--port", "8080", "--model"])
            .arg(&model).stdin(Stdio::null()).stdout(log).stderr(error_log);
        if let Some(key) = api_key {
            command.env("LAYA_API_KEY", key);
        } else {
            command.env_remove("LAYA_API_KEY");
        }
        let child = command.spawn().map_err(|e| format!("Could not start installed Laya: {e}"))?;
        Ok((ManagedChild::Real(child), log_dir))
    }
}

/// The coordinator state. The lock is never held across network I/O, sleeping,
/// spawning or killing a child.
struct StartState {
    /// The child Monitter started, if any.
    owned: Option<OwnedService>,
    /// True while a startup is in flight.
    starting: bool,
    /// Incremented for every claimed startup; identifies the current attempt.
    generation: u64,
    /// The result published by the most recent finished startup.
    last_result: Option<(u64, Result<String, String>)>,
}

/// Serializes startups, coalesces concurrent callers and reaps idle children.
struct ServiceCoordinator {
    state: Mutex<StartState>,
    ready: Condvar,
}

impl ServiceCoordinator {
    fn new() -> Self {
        ServiceCoordinator {
            state: Mutex::new(StartState {
                owned: None,
                starting: false,
                generation: 0,
                last_result: None,
            }),
            ready: Condvar::new(),
        }
    }

    /// Lock the state briefly. A poisoned lock is recovered, never fatal: a panicking
    /// startup must not wedge the service for every later caller.
    fn lock_state(&self) -> MutexGuard<'_, StartState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Reuse an existing Laya server or start the user's installed CLI, waiting at most 60s.
    /// Returns the actual served model, since Laya rejects arbitrary model aliases.
    fn ensure_running_with(
        &self,
        env: &dyn ServiceEnv,
        api_key: Option<&str>,
    ) -> Result<String, String> {
        // STEP A: fast check under the lock. Wait for an in-flight startup, then reap
        // an owned child that already exited.
        let mut seen_gen = {
            let mut state = self.lock_state();
            if state.starting {
                let wait_gen = state.generation;
                while state.starting && state.generation == wait_gen {
                    state = self.ready.wait(state).unwrap_or_else(|poisoned| poisoned.into_inner());
                    if let Some((generation, result)) = state.last_result.clone() {
                        if generation == wait_gen {
                            return result;
                        }
                    }
                }
            }
            if let Some(owned) = state.owned.as_mut() {
                let status = owned.child.try_wait()?;
                if status.is_some() {
                    state.owned = None;
                } else {
                    owned.last_used = Instant::now();
                }
            }
            state.generation
        };

        // STEP B: outside the lock. An external listener is never killed and never
        // replaced; a failed health check is reported as-is.
        if env.is_listening() {
            return match env.check_health() {
                Ok(model) => {
                    let mut state = self.lock_state();
                    if let Some(owned) = state.owned.as_mut() {
                        owned.last_used = Instant::now();
                    }
                    drop(state);
                    Ok(model)
                }
                Err(error) => Err(error),
            };
        }

        // STEP C: claim the startup under the lock.
        let (mut guard, orphaned) = loop {
            let mut state = self.lock_state();
            while state.starting {
                let wait_gen = state.generation;
                state = self.ready.wait(state).unwrap_or_else(|poisoned| poisoned.into_inner());
                if let Some((generation, result)) = state.last_result.clone() {
                    if generation == wait_gen {
                        return result;
                    }
                }
            }
            if state.generation != seen_gen {
                // Another starter finished between Step B and Step C: re-check the
                // listener before claiming a new startup.
                seen_gen = state.generation;
                drop(state);
                if env.is_listening() {
                    return match env.check_health() {
                        Ok(model) => {
                            let mut state = self.lock_state();
                            if let Some(owned) = state.owned.as_mut() {
                                owned.last_used = Instant::now();
                            }
                            drop(state);
                            Ok(model)
                        }
                        Err(error) => Err(error),
                    };
                }
                continue;
            }
            state.starting = true;
            state.generation += 1;
            let my_gen = state.generation;
            let orphaned = state.owned.take();
            drop(state);
            break (StartGuard::new(self, my_gen), orphaned);
        };

        // STEP D: outside the lock. Stop a stale owned process before replacing it.
        if let Some(mut orphaned) = orphaned {
            orphaned.child.kill_and_wait();
        }
        let (child, log_dir) = match env.spawn(api_key) {
            Ok(spawned) => spawned,
            Err(error) => {
                guard.finish(Err(error.clone()));
                return Err(error);
            }
        };
        {
            let mut state = self.lock_state();
            state.owned = Some(OwnedService { child, last_used: Instant::now() });
        }

        // STEP E: poll for readiness. The lock is only held for short state reads.
        let started = Instant::now();
        while started.elapsed() < STARTUP_TIMEOUT {
            let mut exited = None;
            let mut lost = false;
            let mut failure = None;
            {
                let mut state = self.lock_state();
                if let Some(owned) = state.owned.as_mut() {
                    match owned.child.try_wait() {
                        Ok(status) => exited = status,
                        Err(error) => failure = Some(error),
                    }
                } else {
                    lost = true;
                }
                if exited.is_some() {
                    state.owned = None;
                }
            }
            if let Some(error) = failure {
                guard.finish(Err(error.clone()));
                return Err(error);
            }
            if lost {
                let error = "Local Laya startup lost its process handle.".to_string();
                guard.finish(Err(error.clone()));
                return Err(error);
            }
            if let Some(status) = exited {
                let error = format!(
                    "Local Laya exited ({status}); see {}.",
                    log_dir.join("server.log").display()
                );
                guard.finish(Err(error.clone()));
                return Err(error);
            }
            if env.is_listening() {
                if let Ok(model) = env.check_health() {
                    {
                        let mut state = self.lock_state();
                        if let Some(owned) = state.owned.as_mut() {
                            owned.last_used = Instant::now();
                        }
                    }
                    guard.finish(Ok(model.clone()));
                    return Ok(model);
                }
            }
            std::thread::sleep(POLL_INTERVAL);
        }

        // STEP F: the service never became ready. Stop it outside the lock.
        let timed_out = {
            let mut state = self.lock_state();
            state.owned.take()
        };
        if let Some(mut owned) = timed_out {
            owned.child.kill_and_wait();
        }
        let error = format!(
            "Local Laya did not become ready within 60 seconds; see {}.",
            log_dir.join("server.log").display()
        );
        guard.finish(Err(error.clone()));
        Err(error)
    }

    /// True while a startup is in flight.
    #[cfg_attr(not(test), allow(dead_code))]
    fn is_starting(&self) -> bool {
        self.lock_state().starting
    }

    /// One reaper pass. Never holds the lock while killing or waiting, and never
    /// touches an owned child while a startup is in flight.
    fn reap_idle(&self, idle_timeout: Duration) -> bool {
        let mut state = self.lock_state();
        if state.starting {
            return false;
        }
        let mut exited = false;
        let mut expired = false;
        if let Some(owned) = state.owned.as_mut() {
            exited = matches!(owned.child.try_wait(), Ok(Some(_)));
            expired = owned.last_used.elapsed() >= idle_timeout;
        }
        let taken = if exited || expired { state.owned.take() } else { None };
        drop(state);
        if let Some(mut owned) = taken {
            if !exited {
                owned.child.kill_and_wait();
            }
            return true;
        }
        false
    }
}

/// Publishes the outcome of a startup and always clears the in-flight flag, even when
/// a panic unwinds through the startup path.
struct StartGuard<'a> {
    coordinator: &'a ServiceCoordinator,
    generation: u64,
    result: Option<Result<String, String>>,
}

impl<'a> StartGuard<'a> {
    fn new(coordinator: &'a ServiceCoordinator, generation: u64) -> Self {
        StartGuard { coordinator, generation, result: None }
    }

    /// Record the startup result and wake every waiter.
    fn finish(&mut self, result: Result<String, String>) {
        self.result = Some(result.clone());
        let mut state = self.coordinator.lock_state();
        state.starting = false;
        state.last_result = Some((self.generation, result));
        self.coordinator.ready.notify_all();
    }
}

impl Drop for StartGuard<'_> {
    fn drop(&mut self) {
        if self.result.is_some() {
            return;
        }
        let mut state = self.coordinator.lock_state();
        state.starting = false;
        state.last_result = Some((
            self.generation,
            Err("Local Laya startup failed unexpectedly.".to_string()),
        ));
        self.coordinator.ready.notify_all();
    }
}

static SERVICE: OnceLock<ServiceCoordinator> = OnceLock::new();

fn service() -> &'static ServiceCoordinator {
    SERVICE.get_or_init(|| {
        // Only the Child handle we created can be stopped. External listeners are never killed.
        std::thread::spawn(|| loop {
            std::thread::sleep(REAP_INTERVAL);
            if let Some(coordinator) = SERVICE.get() {
                coordinator.reap_idle(IDLE_TIMEOUT);
            }
        });
        ServiceCoordinator::new()
    })
}

fn listening() -> bool {
    let address = SocketAddr::from(([127, 0, 0, 1], 8080));
    TcpStream::connect_timeout(&address, Duration::from_millis(200)).is_ok()
}

fn health_model() -> Result<String, String> {
    let output = Command::new("curl")
        .args([
            "-q", "--noproxy", "*", "--proto", "=http", "--fail", "--silent",
            "--connect-timeout", "1", "--max-time", "2", "--max-filesize", "65536",
            "http://127.0.0.1:8080/health",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|error| format!("Could not check local Laya readiness: {error}"))?;
    if !output.status.success() {
        return Err("Local Laya health check failed.".into());
    }
    let body: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|_| "Port 8080 did not return Laya health JSON.")?;
    let model = body.get("model").and_then(|value| value.as_str()).unwrap_or_default();
    if body.get("status").and_then(|value| value.as_str()) != Some("ok")
        || !matches!(body.get("variant").and_then(|v| v.as_str()), Some("english" | "multilingual" | "typed-decisions"))
        || body.get("backend").and_then(|value| value.as_str()).is_none()
        || model.is_empty()
    {
        return Err("Port 8080 is occupied by a service without a valid Laya health response.".into());
    }
    Ok(model.to_owned())
}

/// Reuse an existing Laya server or start the user's installed CLI, waiting at most 60s.
/// Returns the actual served model, since Laya rejects arbitrary model aliases.
pub(super) fn ensure_running(api_key: Option<&str>) -> Result<String, String> {
    service().ensure_running_with(&RealEnv, api_key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::{
            atomic::{AtomicBool, AtomicUsize, Ordering},
            mpsc, Arc,
        },
    };

    /// A one-shot latch that freezes a fake environment at a chosen point.
    struct Gate {
        flag: Mutex<bool>,
        signal: Condvar,
    }

    impl Gate {
        fn new() -> Self {
            Gate { flag: Mutex::new(false), signal: Condvar::new() }
        }

        fn wait(&self) {
            let mut flag = self.flag.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            while !*flag {
                flag = self.signal.wait(flag).unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        }

        fn release(&self) {
            let mut flag = self.flag.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            *flag = true;
            self.signal.notify_all();
        }
    }

    /// Shared fake environment state.
    struct FakeShared {
        spawn_count: AtomicUsize,
        listening: AtomicBool,
        health: Mutex<Result<String, String>>,
        health_gate: Mutex<Option<Arc<Gate>>>,
        spawn_gate: Mutex<Option<Arc<Gate>>>,
        health_entered: Mutex<Option<mpsc::Sender<()>>>,
        spawn_entered: Mutex<Option<mpsc::Sender<()>>>,
        spawn_error: Mutex<Option<String>>,
        spawn_panics: AtomicBool,
        kill_count: Arc<AtomicUsize>,
    }

    impl Default for FakeShared {
        fn default() -> Self {
            FakeShared {
                spawn_count: AtomicUsize::new(0),
                listening: AtomicBool::new(false),
                health: Mutex::new(Err("fake service not ready".to_string())),
                health_gate: Mutex::new(None),
                spawn_gate: Mutex::new(None),
                health_entered: Mutex::new(None),
                spawn_entered: Mutex::new(None),
                spawn_error: Mutex::new(None),
                spawn_panics: AtomicBool::new(false),
                kill_count: Arc::new(AtomicUsize::new(0)),
            }
        }
    }

    /// A fake environment: no real process, no real port.
    struct FakeEnv {
        shared: Arc<FakeShared>,
    }

    impl FakeEnv {
        fn new() -> Self {
            FakeEnv { shared: Arc::new(FakeShared::default()) }
        }

        fn set_listening(&self, value: bool) {
            self.shared.listening.store(value, Ordering::SeqCst);
        }

        fn set_health(&self, result: Result<String, String>) {
            let mut health = self.shared.health.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            *health = result;
        }

        fn set_health_gate(&self, gate: Arc<Gate>) {
            let mut slot = self.shared.health_gate.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            *slot = Some(gate);
        }

        fn set_spawn_gate(&self, gate: Arc<Gate>) {
            let mut slot = self.shared.spawn_gate.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            *slot = Some(gate);
        }

        fn set_health_entered(&self, sender: mpsc::Sender<()>) {
            let mut slot = self.shared.health_entered.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            *slot = Some(sender);
        }

        fn set_spawn_entered(&self, sender: mpsc::Sender<()>) {
            let mut slot = self.shared.spawn_entered.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            *slot = Some(sender);
        }

        fn set_spawn_error(&self, error: Option<String>) {
            let mut slot = self.shared.spawn_error.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            *slot = error;
        }

        fn set_spawn_panics(&self, value: bool) {
            self.shared.spawn_panics.store(value, Ordering::SeqCst);
        }

        fn spawn_count(&self) -> usize {
            self.shared.spawn_count.load(Ordering::SeqCst)
        }

        fn kill_count(&self) -> usize {
            self.shared.kill_count.load(Ordering::SeqCst)
        }
    }

    impl ServiceEnv for FakeEnv {
        fn is_listening(&self) -> bool {
            self.shared.listening.load(Ordering::SeqCst)
        }

        fn check_health(&self) -> Result<String, String> {
            let entered = self
                .shared
                .health_entered
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            if let Some(sender) = entered {
                let _ = sender.send(());
            }
            let gate = self
                .shared
                .health_gate
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            if let Some(gate) = gate {
                gate.wait();
            }
            self.shared.health.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
        }

        fn spawn(&self, _api_key: Option<&str>) -> Result<(ManagedChild, PathBuf), String> {
            self.shared.spawn_count.fetch_add(1, Ordering::SeqCst);
            let entered = self
                .shared
                .spawn_entered
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            if let Some(sender) = entered {
                let _ = sender.send(());
            }
            let gate = self
                .shared
                .spawn_gate
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            if let Some(gate) = gate {
                gate.wait();
            }
            if self.shared.spawn_panics.load(Ordering::SeqCst) {
                panic!("boom");
            }
            if let Some(error) = self
                .shared
                .spawn_error
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone()
            {
                return Err(error);
            }
            // The spawned service only starts listening once it is running.
            self.shared.listening.store(true, Ordering::SeqCst);
            let child = ManagedChild::Fake(FakeChild {
                exit_code: None,
                kills: Arc::clone(&self.shared.kill_count),
            });
            Ok((child, PathBuf::from("/tmp/monitter-fake-laya-service")))
        }
    }

    #[test]
    fn concurrent_callers_wait_on_condvar_and_coalesce_single_spawn() {
        let gate = Arc::new(Gate::new());
        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let env = Arc::new(FakeEnv::new());
        env.set_spawn_gate(Arc::clone(&gate));
        env.set_spawn_entered(entered_tx);
        env.set_health(Ok("served-model".to_string()));
        let coordinator = Arc::new(ServiceCoordinator::new());

        let first = {
            let coordinator = Arc::clone(&coordinator);
            let env = Arc::clone(&env);
            std::thread::spawn(move || coordinator.ensure_running_with(&*env, None))
        };
        // The starter is now inside the spawn call, with the gate still closed.
        entered_rx.recv_timeout(Duration::from_secs(5)).expect("starter entered spawn");

        let (done_tx, done_rx) = mpsc::channel::<Result<String, String>>();
        let second = {
            let coordinator = Arc::clone(&coordinator);
            let env = Arc::clone(&env);
            let done_tx = done_tx.clone();
            std::thread::spawn(move || {
                let result = coordinator.ensure_running_with(&*env, None);
                let _ = done_tx.send(result);
            })
        };
        // The second caller must wait on the condvar instead of starting its own service.
        std::thread::sleep(Duration::from_millis(100));
        assert!(done_rx.try_recv().is_err(), "the second caller returned before startup finished");
        assert!(!second.is_finished(), "the second caller returned before startup finished");
        assert!(coordinator.is_starting(), "the startup should still be in flight");

        gate.release();

        let first_result = first.join().expect("the starter finished");
        let second_result = done_rx.recv_timeout(Duration::from_secs(5)).expect("the waiter was woken");
        second.join().expect("the waiter thread finished");
        assert_eq!(first_result.unwrap(), "served-model");
        assert_eq!(second_result.unwrap(), "served-model");
        assert_eq!(env.spawn_count(), 1, "the callers must coalesce into one spawn");
    }

    #[test]
    fn state_reads_do_not_block_during_health_check_or_poll_sleep() {
        let health_gate = Arc::new(Gate::new());
        let (health_tx, health_rx) = mpsc::channel::<()>();
        let env = Arc::new(FakeEnv::new());
        env.set_health_gate(Arc::clone(&health_gate));
        env.set_health_entered(health_tx);
        env.set_health(Err("fake service not ready".to_string()));
        let coordinator = Arc::new(ServiceCoordinator::new());

        let starter = {
            let coordinator = Arc::clone(&coordinator);
            let env = Arc::clone(&env);
            std::thread::spawn(move || coordinator.ensure_running_with(&*env, None))
        };
        // The starter is now blocked inside the health check.
        health_rx.recv_timeout(Duration::from_secs(5)).expect("starter entered the health check");

        let started = Instant::now();
        assert!(coordinator.is_starting(), "the startup should still be in flight");
        assert!(started.elapsed() < Duration::from_secs(1), "is_starting blocked on the health check");

        let started = Instant::now();
        assert!(!coordinator.reap_idle(Duration::from_secs(600)), "the reaper must not reap during startup");
        assert!(started.elapsed() < Duration::from_secs(1), "reap_idle blocked on the health check");
        assert_eq!(env.kill_count(), 0, "the reaper killed the child during startup");

        // Release the health check: the poll loop now sleeps between attempts without
        // holding the lock.
        health_gate.release();
        let started = Instant::now();
        assert!(coordinator.is_starting(), "the startup should still be in flight");
        assert!(started.elapsed() < Duration::from_secs(1), "is_starting blocked during the poll sleep");

        // The next poll attempt only happens after the poll sleep.
        health_rx.recv_timeout(Duration::from_secs(5)).expect("the poll loop retried the health check");
        let started = Instant::now();
        assert!(coordinator.is_starting(), "the startup should still be in flight");
        assert!(started.elapsed() < Duration::from_secs(1), "is_starting blocked during the poll loop");

        env.set_health(Ok("served-model".to_string()));
        let result = starter.join().expect("the starter finished");
        assert_eq!(result.unwrap(), "served-model");
    }

    #[test]
    fn startup_failure_and_panic_clear_starting_and_wake_waiters() {
        // Case A: a failed spawn wakes the waiters with the same error.
        {
            let gate = Arc::new(Gate::new());
            let (entered_tx, entered_rx) = mpsc::channel::<()>();
            let env = Arc::new(FakeEnv::new());
            env.set_spawn_gate(Arc::clone(&gate));
            env.set_spawn_entered(entered_tx);
            env.set_spawn_error(Some("boom".to_string()));
            let coordinator = Arc::new(ServiceCoordinator::new());

            let first = {
                let coordinator = Arc::clone(&coordinator);
                let env = Arc::clone(&env);
                std::thread::spawn(move || coordinator.ensure_running_with(&*env, None))
            };
            entered_rx.recv_timeout(Duration::from_secs(5)).expect("starter entered spawn");

            let (done_tx, done_rx) = mpsc::channel::<Result<String, String>>();
            let second = {
                let coordinator = Arc::clone(&coordinator);
                let env = Arc::clone(&env);
                let done_tx = done_tx.clone();
                std::thread::spawn(move || {
                    // Join the in-flight startup before the gate is released.
                    while !coordinator.is_starting() {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    let result = coordinator.ensure_running_with(&*env, None);
                    let _ = done_tx.send(result);
                })
            };
            std::thread::sleep(Duration::from_millis(100));
            gate.release();

            let starter_result = first.join().expect("the starter finished");
            assert_eq!(starter_result.unwrap_err(), "boom");
            let waiter_result = done_rx.recv_timeout(Duration::from_secs(5)).expect("the waiter was woken");
            second.join().expect("the waiter thread finished");
            assert_eq!(waiter_result.unwrap_err(), "boom");
            assert!(!coordinator.is_starting(), "a failed startup must clear the starting flag");
            assert_eq!(env.spawn_count(), 1);
        }

        // Case B: a panicking spawn still clears the flag and wakes the waiters.
        {
            let gate = Arc::new(Gate::new());
            let (entered_tx, entered_rx) = mpsc::channel::<()>();
            let env = Arc::new(FakeEnv::new());
            env.set_spawn_gate(Arc::clone(&gate));
            env.set_spawn_entered(entered_tx);
            env.set_spawn_panics(true);
            let coordinator = Arc::new(ServiceCoordinator::new());

            let first = {
                let coordinator = Arc::clone(&coordinator);
                let env = Arc::clone(&env);
                std::thread::spawn(move || {
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        coordinator.ensure_running_with(&*env, None)
                    }))
                })
            };
            entered_rx.recv_timeout(Duration::from_secs(5)).expect("starter entered spawn");

            let (done_tx, done_rx) = mpsc::channel::<Result<String, String>>();
            let second = {
                let coordinator = Arc::clone(&coordinator);
                let env = Arc::clone(&env);
                let done_tx = done_tx.clone();
                std::thread::spawn(move || {
                    while !coordinator.is_starting() {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    let result = coordinator.ensure_running_with(&*env, None);
                    let _ = done_tx.send(result);
                })
            };
            std::thread::sleep(Duration::from_millis(100));
            gate.release();

            let caught = first.join().expect("the starter thread finished");
            assert!(caught.is_err(), "the spawn panic should unwind through the coordinator");
            let waiter_result = done_rx.recv_timeout(Duration::from_secs(5)).expect("the waiter was woken");
            second.join().expect("the waiter thread finished");
            assert_eq!(waiter_result.unwrap_err(), "Local Laya startup failed unexpectedly.");
            assert!(!coordinator.is_starting(), "a panicked startup must clear the starting flag");
        }
    }

    #[test]
    fn already_listening_returns_health_model_without_spawning() {
        let env = FakeEnv::new();
        env.set_listening(true);
        env.set_health(Ok("served-model".to_string()));
        let coordinator = ServiceCoordinator::new();
        let result = coordinator.ensure_running_with(&env, None);
        assert_eq!(result.unwrap(), "served-model");
        assert_eq!(env.spawn_count(), 0, "an external listener must never be replaced");
        assert!(!coordinator.is_starting());
    }
}
