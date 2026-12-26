//! Versioned, bounded same-user Unix IPC. No TCP endpoint or LAN grants.
use super::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const VERSION: u32 = 1;
const MAX_FRAME: usize = 32 * 1024 * 1024;
const MAX_CONNECTIONS: usize = 32;
pub(super) const UNKNOWN_PRIVATE_NATIVE_METHOD: &str =
    "Unknown private native method. Server shutdown is available only in the menu-bar server.";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NativeUiChangesArgs {
    revision: Option<String>,
    message_task_ids: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Hello {
    version: u32,
    profile: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    peer: Option<desktop_peer::Peer>,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Welcome {
    version: u32,
    instance_id: String,
    pid: u32,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    id: String,
    method: String,
    args: Value,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Response {
    id: String,
    result: Value,
    error: Option<String>,
}
struct TypedResponse<T> {
    id: String,
    /// `None` when the wire `"result"` field was JSON `null`; `Some(value)` otherwise.
    result: Option<T>,
    error: Option<String>,
}
const TYPED_RESPONSE_FIELDS: &[&str] = &["id", "result", "error"];
enum TypedResponseField {
    Id,
    Result,
    Error,
}
struct TypedResponseFieldVisitor;
impl<'de> serde::de::Visitor<'de> for TypedResponseFieldVisitor {
    type Value = TypedResponseField;
    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str("`id`, `result`, or `error`")
    }
    fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<TypedResponseField, E> {
        match value {
            "id" => Ok(TypedResponseField::Id),
            "result" => Ok(TypedResponseField::Result),
            "error" => Ok(TypedResponseField::Error),
            _ => Err(serde::de::Error::unknown_field(
                value,
                TYPED_RESPONSE_FIELDS,
            )),
        }
    }
}
impl<'de> Deserialize<'de> for TypedResponseField {
    fn deserialize<D: serde::de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_identifier(TypedResponseFieldVisitor)
    }
}
struct TypedResponseVisitor<T>(std::marker::PhantomData<T>);
impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for TypedResponseVisitor<T> {
    type Value = TypedResponse<T>;
    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str("struct TypedResponse")
    }
    fn visit_map<V: serde::de::MapAccess<'de>>(
        self,
        mut map: V,
    ) -> Result<TypedResponse<T>, V::Error> {
        let mut id: Option<String> = None;
        let mut result: Option<Option<T>> = None;
        let mut error: Option<Option<String>> = None;
        while let Some(key) = map.next_key::<TypedResponseField>()? {
            match key {
                TypedResponseField::Id => {
                    if id.is_some() {
                        return Err(serde::de::Error::duplicate_field("id"));
                    }
                    id = Some(map.next_value()?);
                }
                TypedResponseField::Result => {
                    if result.is_some() {
                        return Err(serde::de::Error::duplicate_field("result"));
                    }
                    result = Some(map.next_value()?);
                }
                TypedResponseField::Error => {
                    if error.is_some() {
                        return Err(serde::de::Error::duplicate_field("error"));
                    }
                    error = Some(map.next_value()?);
                }
            }
        }
        let id = id.ok_or_else(|| serde::de::Error::missing_field("id"))?;
        let result = result.ok_or_else(|| serde::de::Error::missing_field("result"))?;
        Ok(TypedResponse {
            id,
            result,
            error: error.flatten(),
        })
    }
}
impl<'de, T: Deserialize<'de>> Deserialize<'de> for TypedResponse<T> {
    fn deserialize<D: serde::de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_struct(
            "TypedResponse",
            TYPED_RESPONSE_FIELDS,
            TypedResponseVisitor(std::marker::PhantomData),
        )
    }
}
#[derive(Debug, PartialEq, Eq)]
enum DecodedResponse<T> {
    Ok(T),
    /// Valid framed server error (`id` matched, `result` was `null`).
    /// Connection framing is intact and safe to return to the pool.
    BackendError(String),
    /// Protocol or type mismatch. Connection must not be returned to the pool.
    ProtocolError(String),
}
fn decode_typed_response<T: DeserializeOwned>(
    response: TypedResponse<T>,
    id: &str,
) -> DecodedResponse<T> {
    if response.id != id {
        return DecodedResponse::ProtocolError(
            "Private IPC response identifier mismatch; refresh state before retrying a mutation."
                .into(),
        );
    }
    match response.error {
        None => match response.result {
            Some(value) => DecodedResponse::Ok(value),
            // Wire `"result": null` succeeds only for types accepting JSON null
            // (such as `()`, `Option<_>`, or `Value`), with zero DOM allocation.
            None => match serde_json::from_value(Value::Null) {
                Ok(value) => DecodedResponse::Ok(value),
                Err(_) => DecodedResponse::ProtocolError("Invalid private IPC result.".into()),
            },
        },
        Some(error) if response.result.is_none() => DecodedResponse::BackendError(error),
        Some(_) => DecodedResponse::ProtocolError("Invalid private IPC response.".into()),
    }
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Event {
    instance_id: String,
    changed: bool,
}

fn write_frame(writer: &mut impl std::io::Write, value: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec(value).map_err(|_| "Cannot encode private IPC frame.")?;
    if bytes.is_empty() || bytes.len() > MAX_FRAME {
        return Err("Private IPC frame exceeds the 32 MiB limit.".into());
    }
    writer.write_all(&(bytes.len() as u32).to_be_bytes()).map_err(|_| "Private IPC connection lost; delivery may be ambiguous. Refresh state before retrying a mutation.")?;
    writer.write_all(&bytes).map_err(|_| "Private IPC connection lost; delivery may be ambiguous. Refresh state before retrying a mutation.".into())
}
fn read_frame<T: DeserializeOwned>(reader: &mut impl std::io::Read) -> Result<T, String> {
    let mut size = [0u8; 4];
    reader.read_exact(&mut size).map_err(|_| "Private IPC connection lost; delivery may be ambiguous. Refresh state before retrying a mutation.")?;
    let size = u32::from_be_bytes(size) as usize;
    if size == 0 || size > MAX_FRAME {
        return Err("Invalid private IPC frame size.".into());
    }
    let mut bytes = vec![0u8; size];
    reader.read_exact(&mut bytes).map_err(|_| "Private IPC response incomplete; delivery may be ambiguous. Refresh state before retrying a mutation.")?;
    serde_json::from_slice(&bytes).map_err(|_| "Invalid private IPC frame.".into())
}

#[cfg(unix)]
mod unix {
    use super::*;
    use crate::listener_wake::ListenerWake;
    use std::{
        fs::{File, OpenOptions},
        io::ErrorKind,
        os::{
            fd::AsRawFd,
            unix::{
                fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
                net::{UnixListener, UnixStream},
            },
        },
        path::Path,
        sync::{Mutex, Condvar},
        thread,
        time::{Duration, Instant},
    };

    // async-channel has no timed blocking receive. Poll its receive future with
    // a thread waker so changes wake immediately and shutdown is checked at
    // least every 250 ms without a polling sleep.
    fn wait_for_change(changes: &async_channel::Receiver<()>, timeout: Duration) -> Option<Result<(), async_channel::RecvError>> {
        use std::{future::Future, sync::Arc, task::{Context, Poll, Wake, Waker}};
        struct ThreadWake(thread::Thread);
        impl Wake for ThreadWake {
            fn wake(self: Arc<Self>) { self.0.unpark(); }
            fn wake_by_ref(self: &Arc<Self>) { self.0.unpark(); }
        }
        let waker = Waker::from(Arc::new(ThreadWake(thread::current())));
        let mut context = Context::from_waker(&waker);
        let mut receive = std::pin::pin!(changes.recv());
        let deadline = Instant::now() + timeout;
        loop {
            match receive.as_mut().poll(&mut context) {
                Poll::Ready(result) => return Some(result),
                Poll::Pending => {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() { return None; }
                    thread::park_timeout(remaining);
                }
            }
        }
    }

    fn owner_metadata(path: &Path, directory: bool) -> Result<std::fs::Metadata, String> {
        let metadata =
            std::fs::symlink_metadata(path).map_err(|_| "Private IPC path is unavailable.")?;
        if metadata.file_type().is_symlink()
            || (directory && !metadata.is_dir())
            || metadata.uid() != unsafe { libc::geteuid() }
        {
            return Err(
                "Private IPC path must be owned by the current user and cannot be a link.".into(),
            );
        }
        if metadata.mode() & 0o077 != 0 {
            return Err("Private IPC path permissions must exclude other users.".into());
        }
        Ok(metadata)
    }
    fn secure_profile(profile: &Path, create: bool) -> Result<PathBuf, String> {
        super::super::validate_profile(profile)?;
        if create && !profile.exists() {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(profile)
                .map_err(|_| "Cannot create experimental profile.")?;
            std::fs::set_permissions(profile, std::fs::Permissions::from_mode(0o700))
                .map_err(|_| "Cannot protect experimental profile.")?;
        }
        // Existing profile permissions are tightened without changing file contents.
        if create {
            let meta = std::fs::symlink_metadata(profile)
                .map_err(|_| "Experimental profile unavailable.")?;
            if meta.uid() != unsafe { libc::geteuid() } || meta.file_type().is_symlink() {
                return Err("Experimental profile has invalid ownership.".into());
            }
            std::fs::set_permissions(profile, std::fs::Permissions::from_mode(0o700))
                .map_err(|_| "Cannot protect experimental profile.")?;
        }
        owner_metadata(profile, true)?;
        std::fs::canonicalize(profile)
            .map_err(|_| "Cannot resolve experimental profile real path.".into())
    }
    fn socket_directory(profile: &Path) -> Result<PathBuf, String> {
        use sha2::{Digest, Sha256};
        use std::os::unix::ffi::OsStrExt;
        let digest = Sha256::digest(profile.as_os_str().as_bytes());
        let profile_key = digest[..8]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let root = std::fs::canonicalize("/tmp").map_err(|_| "Cannot resolve private IPC root.")?;
        Ok(root.join(format!("monitter-gpui-{}-{profile_key}", unsafe {
            libc::geteuid()
        })))
    }
    fn socket_path(profile: &Path, create: bool) -> Result<PathBuf, String> {
        // macOS sockaddr_un paths are capped at 104 bytes. A short private tmp
        // directory is derived from the canonical profile (not user input).
        let dir = socket_directory(profile)?;
        if create {
            match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
                Ok(()) => std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
                    .map_err(|_| "Cannot protect private IPC directory.")?,
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(_) => return Err("Cannot create private IPC directory.".into()),
            }
        }
        owner_metadata(&dir, true)?;
        let canonical =
            std::fs::canonicalize(&dir).map_err(|_| "Cannot resolve private IPC directory.")?;
        if canonical != dir {
            return Err("Private IPC directory cannot contain linked path components.".into());
        }
        Ok(dir.join("backend.sock"))
    }
    pub(crate) fn server_availability(profile: &Path) -> Result<BackendAvailability, String> {
        super::super::validate_profile(profile)?;
        match std::fs::symlink_metadata(profile) {
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(BackendAvailability::Absent);
            }
            Err(_) => return Err("Cannot inspect experimental profile for startup.".into()),
            Ok(_) => {}
        }
        let profile = secure_profile(profile, false)?;
        // Inspect absence separately from security errors: only a missing
        // private directory or endpoint is a reason to start a backend.
        let directory = socket_directory(&profile)?;
        match std::fs::symlink_metadata(&directory) {
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(BackendAvailability::Absent);
            }
            Err(_) => return Err("Cannot inspect private IPC directory for startup.".into()),
            Ok(_) => {}
        }
        let socket = socket_path(&profile, false)?;
        match std::fs::symlink_metadata(&socket) {
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(BackendAvailability::Absent);
            }
            Err(_) => return Err("Cannot inspect private IPC endpoint for startup.".into()),
            Ok(_) => {}
        }
        let metadata = owner_metadata(&socket, false)?;
        if !metadata.file_type().is_socket() {
            return Err("Private IPC endpoint is not a socket.".into());
        }
        match UnixStream::connect(&socket) {
            Ok(stream) => { authenticate(&stream)?; Ok(BackendAvailability::Present) },
            Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => Ok(BackendAvailability::Absent),
            Err(_) => Err("Private IPC endpoint connection failed; backend startup was not authorized by absence.".into()),
        }
    }
    fn authenticate(stream: &UnixStream) -> Result<(), String> {
        #[cfg(any(target_os = "macos", target_os = "freebsd", target_os = "openbsd"))]
        {
            let mut uid = 0;
            let mut gid = 0;
            if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } != 0
                || uid != unsafe { libc::geteuid() }
            {
                return Err("Private IPC peer is not the current user.".into());
            }
        }
        #[cfg(target_os = "linux")]
        {
            let mut credentials: libc::ucred = unsafe { std::mem::zeroed() };
            let mut size = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
            if unsafe {
                libc::getsockopt(
                    stream.as_raw_fd(),
                    libc::SOL_SOCKET,
                    libc::SO_PEERCRED,
                    &mut credentials as *mut _ as *mut libc::c_void,
                    &mut size,
                )
            } != 0
                || credentials.uid != unsafe { libc::geteuid() }
            {
                return Err("Private IPC peer is not the current user.".into());
            }
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "linux"
        )))]
        return Err("Same-user private IPC is unsupported on this platform.".into());
        Ok(())
    }
    struct Lease(File);
    impl Lease {
        fn acquire(profile: &Path) -> Result<Self, String> {
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
                .open(profile.join("gpui-backend.lock"))
                .map_err(|_| "Cannot open experimental server lease.")?;
            let meta = file
                .metadata()
                .map_err(|_| "Cannot inspect experimental server lease.")?;
            if !meta.is_file()
                || meta.uid() != unsafe { libc::geteuid() }
                || meta.mode() & 0o077 != 0
                || meta.nlink() != 1
            {
                return Err("Experimental server lease must be a private regular file.".into());
            }
            if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
                return Err(
                    "The experimental backend server is already running or starting.".into(),
                );
            }
            Ok(Self(file))
        }
    }
    impl Drop for Lease {
        fn drop(&mut self) {
            unsafe {
                libc::flock(self.0.as_raw_fd(), libc::LOCK_UN);
            }
        }
    }

    // Tickets are allocated before dispatch. An evicted/expired ticket can only
    // fail: execution never allocates a replacement, so no tombstones are needed.
    const REPLAY_TTL: Duration = Duration::from_secs(600);
    const REPLAY_LIMIT: usize = 64;
    // Match MAX_FRAME so valid 20 MiB raw (~26.7 MiB base64) attachments fit
    // through reserve_replay without failing below the documented attachment cap.
    const REPLAY_ARGS_LIMIT: usize = MAX_FRAME;
    const REPLAY_RESPONSE_LIMIT: usize = 256 * 1024;
    type ReplayResult = Result<Value, String>;
    enum ReplayStatus { Reserved(Value), Running, Complete(ReplayResult) }
    struct ReplayEntry {
        created: Instant,
        method: String,
        bytes: usize,
        status: Mutex<ReplayStatus>,
        changed: Condvar,
    }
    #[derive(Default)]
    struct ReplayReceipts(Mutex<std::collections::HashMap<String, Arc<ReplayEntry>>>);
    impl ReplayReceipts {
        fn reserve(&self, method: String, args: Value) -> Result<String, String> {
            if matches!(method.as_str(), "reserve_replay" | "execute_replay" | "subscribe_changes") {
                return Err("Invalid private IPC replay target.".into());
            }
            let bytes = serde_json::to_vec(&args).map_err(|_| "Invalid private IPC replay arguments.")?.len() + method.len();
            let mut entries = self.0.lock().map_err(|_| "Private IPC replay receipts unavailable.")?;
            entries.retain(|_, entry| entry.created.elapsed() < REPLAY_TTL ||
                matches!(*entry.status.lock().unwrap_or_else(|e| e.into_inner()), ReplayStatus::Running));
            if bytes > REPLAY_ARGS_LIMIT { return Err("Private IPC replay arguments exceed capacity; no command was dispatched.".into()); }
            while entries.len() >= REPLAY_LIMIT || entries.values().map(|entry| entry.bytes).sum::<usize>() + bytes > REPLAY_ARGS_LIMIT {
                let oldest = entries.iter().filter(|(_, entry)|
                    !matches!(*entry.status.lock().unwrap_or_else(|e| e.into_inner()), ReplayStatus::Running))
                    .min_by_key(|(_, entry)| entry.created).map(|(ticket, _)| ticket.clone());
                match oldest {
                    Some(ticket) => { entries.remove(&ticket); }
                    None => return Err("Private IPC replay capacity is temporarily full; no command was dispatched.".into()),
                }
            }
            let ticket = uuid::Uuid::new_v4().to_string();
            entries.insert(ticket.clone(), Arc::new(ReplayEntry { created: Instant::now(), method, bytes,
                status: Mutex::new(ReplayStatus::Reserved(args)), changed: Condvar::new() }));
            Ok(ticket)
        }
        fn execute(&self, ticket: &str, dispatch: impl FnOnce(&str, Value) -> ReplayResult) -> ReplayResult {
            let entries = self.0.lock().map_err(|_| "Private IPC replay receipts unavailable.")?;
            let entry = entries.get(ticket).cloned().ok_or("Private IPC replay receipt expired or backend changed. Refresh state before retrying.")?;
            let mut status = entry.status.lock().map_err(|_| "Private IPC replay receipt unavailable.")?;
            // Mark Reserved -> Running while still holding the table lock, so
            // capacity eviction cannot race the transition into execution.
            let owned_args = match &mut *status {
                ReplayStatus::Reserved(args) => {
                    if entry.created.elapsed() >= REPLAY_TTL { return Err("Private IPC replay reservation expired; no command was dispatched.".into()); }
                    Some(std::mem::take(args))
                }
                _ => None,
            };
            if owned_args.is_some() { *status = ReplayStatus::Running; }
            drop(entries);
            if let Some(args) = owned_args {
                drop(status);
                struct RunningGuard {
                    entry: Arc<ReplayEntry>,
                    completed: bool,
                }
                impl Drop for RunningGuard {
                    fn drop(&mut self) {
                        if !self.completed {
                            *self.entry.status.lock().unwrap_or_else(|e| e.into_inner()) =
                                ReplayStatus::Complete(Err(
                                    "Private IPC command failed unexpectedly. Refresh state before retrying.".into(),
                                ));
                            self.entry.changed.notify_all();
                        }
                    }
                }
                let mut guard = RunningGuard { entry: entry.clone(), completed: false };
                // Move sensitive inputs out of the receipt; completed receipts
                // retain only the result, never a second copy of arguments.
                let result = dispatch(&entry.method, args);
                let cached = if serde_json::to_vec(&result).map_or(true, |v| v.len() > REPLAY_RESPONSE_LIMIT) {
                    Err("Private IPC command completed but its replay receipt is too large. Refresh state before retrying.".into())
                } else { result.clone() };
                *entry.status.lock().unwrap_or_else(|e| e.into_inner()) = ReplayStatus::Complete(cached);
                guard.completed = true;
                entry.changed.notify_all();
                return result;
            }
            let deadline = Instant::now() + Duration::from_secs(360);
            loop {
                match &*status {
                    ReplayStatus::Complete(result) => return result.clone(),
                    ReplayStatus::Running => {
                        let remaining = deadline.saturating_duration_since(Instant::now());
                        let (next, timeout) = entry.changed.wait_timeout(status, remaining)
                            .map_err(|_| "Private IPC replay receipt unavailable.")?;
                        status = next;
                        if timeout.timed_out() { return Err("Private IPC command remains in flight. Refresh state before retrying.".into()); }
                    }
                    ReplayStatus::Reserved(_) => unreachable!("reservation claimed under table lock"),
                }
            }
        }
    }

    const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
    const KEEPALIVE_IDLE_TIMEOUT: Duration = Duration::from_secs(60);
    const CLIENT_POOL_MAX: usize = 4;
    const CLIENT_POOL_MAX_IDLE: Duration = Duration::from_secs(45);

    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct RequestRef<'a> {
        id: &'a str,
        method: &'a str,
        args: &'a Value,
    }

    fn read_optional_frame<T: DeserializeOwned>(
        reader: &mut impl std::io::Read,
    ) -> Result<Option<T>, String> {
        let mut size = [0u8; 4];
        let mut read = 0;
        while read < size.len() {
            match reader.read(&mut size[read..]) {
                Ok(0) if read == 0 => return Ok(None),
                Ok(0) => {
                    return Err(
                        "Private IPC connection lost; delivery may be ambiguous. Refresh state before retrying a mutation."
                            .into(),
                    );
                }
                Ok(n) => read += n,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(_) => {
                    return Err(
                        "Private IPC connection lost; delivery may be ambiguous. Refresh state before retrying a mutation."
                            .into(),
                    );
                }
            }
        }
        let size = u32::from_be_bytes(size) as usize;
        if size == 0 || size > MAX_FRAME {
            return Err("Invalid private IPC frame size.".into());
        }
        let mut bytes = vec![0u8; size];
        reader.read_exact(&mut bytes).map_err(|_| {
            "Private IPC response incomplete; delivery may be ambiguous. Refresh state before retrying a mutation."
        })?;
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| "Invalid private IPC frame.".into())
    }

    fn copy_frame(
        reader: &mut impl std::io::Read,
        writer: &mut impl std::io::Write,
    ) -> Result<(), String> {
        use std::io::Read as _;
        let mut header = [0u8; 4];
        reader.read_exact(&mut header).map_err(|e| e.to_string())?;
        let size = u32::from_be_bytes(header) as usize;
        if size == 0 || size > MAX_FRAME {
            return Err("Invalid private IPC frame size.".into());
        }
        writer.write_all(&header).map_err(|e| e.to_string())?;
        let mut limited = reader.by_ref().take(size as u64);
        let copied = std::io::copy(&mut limited, writer).map_err(|e| e.to_string())?;
        if copied != size as u64 {
            return Err("Incomplete private IPC frame.".into());
        }
        Ok(())
    }

    /// Broadcast wake for idle keep-alive workers: shutting down the write half
    /// makes the read half permanently poll-ready for every worker thread at once
    /// without periodic wakeup timers.
    struct PeerShutdownWake {
        owner: UnixStream,
    }
    impl PeerShutdownWake {
        fn pair() -> std::io::Result<(Self, UnixStream)> {
            let (owner, worker) = UnixStream::pair()?;
            Ok((Self { owner }, worker))
        }
        fn stop(&self) {
            let _ = self.owner.shutdown(std::net::Shutdown::Write);
        }
    }

    enum KeepAliveWait {
        Ready,
        IdleOrStopping,
    }

    fn wait_for_next_request(
        stream: &UnixStream,
        shutdown_wait: &UnixStream,
        stopping: &AtomicBool,
        timeout: Duration,
    ) -> Result<KeepAliveWait, String> {
        let deadline = Instant::now() + timeout;
        loop {
            if stopping.load(Ordering::Acquire) {
                return Ok(KeepAliveWait::IdleOrStopping);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(KeepAliveWait::IdleOrStopping);
            }
            let timeout_ms = remaining.as_millis().min(i32::MAX as u128) as libc::c_int;
            let mut fds = [
                libc::pollfd {
                    fd: shutdown_wait.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: stream.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            let ready =
                unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout_ms) };
            if ready < 0 {
                if std::io::Error::last_os_error().kind() == ErrorKind::Interrupted {
                    continue;
                }
                return Err("Private IPC keep-alive wait failed.".into());
            }
            if ready == 0 {
                return Ok(KeepAliveWait::IdleOrStopping);
            }
            if fds[0].revents != 0 || stopping.load(Ordering::Acquire) {
                return Ok(KeepAliveWait::IdleOrStopping);
            }
            if fds[1].revents != 0 {
                return Ok(KeepAliveWait::Ready);
            }
        }
    }

    fn wait_for_relay_activity(
        client: &UnixStream,
        owner: &UnixStream,
        shutdown_wait: &UnixStream,
        stopping: &AtomicBool,
        timeout: Duration,
    ) -> Result<KeepAliveWait, String> {
        let deadline = Instant::now() + timeout;
        loop {
            if stopping.load(Ordering::Acquire) {
                return Ok(KeepAliveWait::IdleOrStopping);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(KeepAliveWait::IdleOrStopping);
            }
            let timeout_ms = remaining.as_millis().min(i32::MAX as u128) as libc::c_int;
            let mut fds = [
                libc::pollfd {
                    fd: shutdown_wait.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: owner.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: client.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            let ready =
                unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout_ms) };
            if ready < 0 {
                if std::io::Error::last_os_error().kind() == ErrorKind::Interrupted {
                    continue;
                }
                return Err("Private IPC relay wait failed.".into());
            }
            if ready == 0 {
                return Ok(KeepAliveWait::IdleOrStopping);
            }
            if fds[0].revents != 0 || stopping.load(Ordering::Acquire) {
                return Ok(KeepAliveWait::IdleOrStopping);
            }
            // If upstream owner closed (idle timeout, restart, or legacy one-shot
            // server) or sent unexpected bytes while idle, close the relay cleanly.
            if fds[1].revents != 0 {
                return Ok(KeepAliveWait::IdleOrStopping);
            }
            if fds[2].revents != 0 {
                return Ok(KeepAliveWait::Ready);
            }
        }
    }

    fn socket_looks_alive(stream: &UnixStream) -> bool {
        let mut fd = libc::pollfd {
            fd: stream.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        loop {
            let ready = unsafe { libc::poll(&mut fd, 1, 0) };
            if ready < 0 {
                if std::io::Error::last_os_error().kind() == ErrorKind::Interrupted {
                    continue;
                }
                return false;
            }
            // An idle request-response socket must have neither peer EOF/HUP/ERR
            // nor unsolicited unread bytes.
            return ready == 0;
        }
    }

    fn is_stale_socket_error(kind: ErrorKind) -> bool {
        matches!(
            kind,
            ErrorKind::UnexpectedEof
                | ErrorKind::BrokenPipe
                | ErrorKind::ConnectionReset
                | ErrorKind::ConnectionAborted
                | ErrorKind::NotConnected
        )
    }

    struct ServerState {
        backend: BackendService,
        replay: ReplayReceipts,
        profile: PathBuf,
        instance: String,
        stopping: AtomicBool,
        shutdown_wait: UnixStream,
        connections: Arc<AtomicUsize>,
        #[cfg(test)]
        accepted_connections: AtomicUsize,
        // Remains held by connection workers until they have finished. The
        // backend's existing database lease independently protects SQLite.
        _lease: Lease,
    }
    pub struct DesktopServer {
        state: Arc<ServerState>,
        socket: PathBuf,
        accept: Mutex<Option<thread::JoinHandle<()>>>,
        wake: ListenerWake,
        peer_wake: PeerShutdownWake,
    }
    impl DesktopServer {
        pub fn start() -> Result<Self, String> {
            let profile = secure_profile(&super::super::local_profile_dir()?, true)?;
            let lease = Lease::acquire(&profile)?;
            // Acquire the server lease before any service/database startup.
            let backend = BackendService::open()?;
            Self::bind(profile, lease, backend)
        }
        fn bind(profile: PathBuf, lease: Lease, backend: BackendService) -> Result<Self, String> {
            let socket = socket_path(&profile, true)?;
            if let Ok(metadata) = std::fs::symlink_metadata(&socket) {
                owner_metadata(&socket, false)?;
                if !metadata.file_type().is_socket() {
                    return Err("Private IPC endpoint is not a socket.".into());
                }
                // Only the exclusive lease holder may retire a stale endpoint.
                std::fs::remove_file(&socket)
                    .map_err(|_| "Cannot retire stale private IPC socket.")?;
            }
            let listener = UnixListener::bind(&socket)
                .map_err(|_| "Cannot bind experimental backend IPC socket.")?;
            std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600))
                .map_err(|_| "Cannot protect private IPC socket.")?;
            listener
                .set_nonblocking(true)
                .map_err(|_| "Cannot configure private IPC socket.")?;
            let (wake, wait) = ListenerWake::pair()
                .map_err(|e| format!("Cannot create private IPC shutdown wake: {e}"))?;
            let (peer_wake, shutdown_wait) = PeerShutdownWake::pair()
                .map_err(|e| format!("Cannot create private IPC peer wake: {e}"))?;
            let state = Arc::new(ServerState {
                backend,
                replay: ReplayReceipts::default(),
                profile,
                instance: uuid::Uuid::new_v4().to_string(),
                stopping: AtomicBool::new(false),
                shutdown_wait,
                connections: Arc::new(AtomicUsize::new(0)),
                #[cfg(test)]
                accepted_connections: AtomicUsize::new(0),
                _lease: lease,
            });
            state.backend.start_external_mcp_remote();
            let worker = Arc::clone(&state);
            let accept = thread::Builder::new()
                .name("gpui-backend-ipc".into())
                .spawn(move || {
                    while !worker.stopping.load(Ordering::Acquire) {
                        match listener.accept() {
                            Ok((stream, _)) => {
                                if worker.connections.fetch_add(1, Ordering::AcqRel)
                                    >= MAX_CONNECTIONS
                                {
                                    worker.connections.fetch_sub(1, Ordering::AcqRel);
                                    continue;
                                }
                                #[cfg(test)]
                                worker.accepted_connections.fetch_add(1, Ordering::AcqRel);
                                let peer = Arc::clone(&worker);
                                let connections = Arc::clone(&worker.connections);
                                let result = thread::Builder::new()
                                    .name("gpui-backend-peer".into())
                                    // Match existing native backend workers: usage/
                                    // calendar/provider paths need a full Rust stack.
                                    .stack_size(8 * 1024 * 1024)
                                    .spawn(move || {
                                        let result = serve(stream, &peer);
                                        #[cfg(test)]
                                        if let Err(error) = &result {
                                            eprintln!("Private IPC peer ended: {error}");
                                        }
                                        #[cfg(not(test))]
                                        let _ = result;
                                        // Publish retirement only after releasing all
                                        // authoritative service/database ownership.
                                        drop(peer);
                                        connections.fetch_sub(1, Ordering::AcqRel);
                                    });
                                if result.is_err() {
                                    worker.connections.fetch_sub(1, Ordering::AcqRel);
                                }
                            }
                            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                                if !matches!(wait.ready(&listener), Ok(true)) { break; }
                            }
                            Err(_) => break,
                        }
                    }
                })
                .map_err(|_| "Cannot start private IPC worker.")?;
            Ok(Self {
                state,
                socket,
                accept: Mutex::new(Some(accept)),
                wake,
                peer_wake,
            })
        }
        pub fn prepare_replacement(&self) -> Result<(), String> { self.state.backend.prepare_replacement() }
        pub fn begin_restart(&self, mode: crate::server_restart::RestartMode) -> Result<crate::server_restart::RestartStatus, String> { self.state.backend.begin_restart(mode) }
        pub fn poll_restart(&self) -> Result<Option<crate::server_restart::RestartStatus>, String> { self.state.backend.poll_restart() }
        pub fn cancel_restart(&self) -> Result<(), String> { self.state.backend.cancel_restart() }
        pub fn active_agents(&self) -> Result<Vec<crate::server_restart::RestartAgent>, String> { self.state.backend.restart_active_agents() }
        pub fn instance_id(&self) -> &str {
            &self.state.instance
        }
        /// Server/menu-bar action only. No IPC method exposes this capability.
        pub fn shutdown(&self) {
            if self.state.stopping.swap(true, Ordering::AcqRel) {
                return;
            }
            self.wake.stop();
            self.peer_wake.stop();
            self.state.backend.shutdown();
            if let Ok(mut join) = self.accept.lock() {
                if let Some(join) = join.take() {
                    let _ = join.join();
                }
            }
            let _ = std::fs::remove_file(&self.socket);
        }
    }
    impl Drop for DesktopServer {
        fn drop(&mut self) {
            self.shutdown();
        }
    }

    // Terminate the local handshake before opening one SSH-forwarded Unix
    // connection. Send a *plain* hello downstream, so links never recurse.
    // The owner supplies the instance fence, subscription and replay tickets.
    fn relay(
        mut client: UnixStream,
        peer: desktop_peer::Peer,
        stopping: &AtomicBool,
        shutdown_wait: &UnixStream,
    ) -> Result<(), String> {
        peer.validate()?;
        let dir = peer.socket.parent().ok_or("Missing desktop link directory.")?;
        owner_metadata(dir, true)?;
        if dir.canonicalize().map_err(|e| e.to_string())? != dir {
            return Err("Linked socket directory must be canonical.".into());
        }
        let socket_meta = owner_metadata(&peer.socket, false)?;
        if !socket_meta.file_type().is_socket() {
            return Err("Private IPC endpoint is not a socket.".into());
        }
        let owner_socket_id = (socket_meta.dev(), socket_meta.ino());
        let (mut owner, welcome) = connect_socket_typed(&peer.profile, &peer.socket)
            .map_err(|error| error.message)?;
        write_frame(&mut client, &welcome)?;
        loop {
            match wait_for_relay_activity(
                &client,
                &owner,
                shutdown_wait,
                stopping,
                KEEPALIVE_IDLE_TIMEOUT,
            )? {
                KeepAliveWait::IdleOrStopping => return Ok(()),
                KeepAliveWait::Ready => {}
            }
            client
                .set_read_timeout(Some(HANDSHAKE_TIMEOUT))
                .map_err(|_| "Cannot configure private IPC peer.")?;
            let Some(request) = read_optional_frame::<Request>(&mut client)? else {
                return Ok(());
            };
            // Re-verify the forwarded socket still exists with the same owner,
            // permissions and inode before reusing the upstream connection.
            let current_meta = owner_metadata(&peer.socket, false)?;
            if !current_meta.file_type().is_socket()
                || (current_meta.dev(), current_meta.ino()) != owner_socket_id
            {
                return Err("Linked desktop endpoint changed or is unavailable.".into());
            }
            let subscription = request.method == "subscribe_changes";
            owner
                .set_read_timeout(Some(Duration::from_secs(if subscription { 5 } else { 360 })))
                .map_err(|e| e.to_string())?;
            write_frame(&mut owner, &request)?;
            if subscription {
                // Heartbeats bound shutdown latency even when no data changes.
                let response: Response = read_frame(&mut owner)?;
                write_frame(&mut client, &response)?;
                while response.error.is_none() && !stopping.load(Ordering::Acquire) {
                    let event: Event = read_frame(&mut owner)?;
                    write_frame(&mut client, &event)?;
                }
                return Ok(());
            }
            // One framed response. Preserve the owner's framing and avoid
            // buffering a second copy of large transcript responses.
            copy_frame(&mut owner, &mut client)?;
        }
    }

    // A worker can only be offered over owner IPC by a trusted desktop.
    // The control connection is its lease. Do not persist a transient route
    // or change an existing task or resident process when the link changes.
    fn link_host(mut stream: UnixStream, state: &ServerState, request: Request) -> Result<(), String> {
        use crate::runner::linked_host;
        use std::io::Read;
        let mut lease = None;
        let result = (|| -> Result<Value, String> {
            let machine: String = arg(&request.args, "machine")?;
            let account: String = arg(&request.args, "account")?;
            let service = &state.backend.0.service;
            let data = service.committed_data()?;
            let mut candidates = data.snapshot.hosts.iter()
                .filter(|host| linked_host::matches(host, &machine, &account));
            let host = candidates.next().ok_or("No matching SSH host for this machine and user on port 22.")?;
            if candidates.next().is_some() {
                return Err("Multiple SSH host records match this machine and user.".into());
            }
            let owner_port = service.collaboration.lock().map_err(|_| "Collaboration unavailable.")?
                .as_ref().map(|broker| crate::runner::broker_port(broker.endpoint())).transpose()?;
            if request.method == "linked_host_info" {
                return Ok(serde_json::json!({"hostId":host.id, "brokerPort":owner_port}));
            }
            if request.args["hostId"] != host.id || request.args["instanceId"] != state.instance {
                return Err("The owner or execution host changed during setup.".into());
            }
            let name: String = arg(&request.args, "socketName")?;
            let key = name.strip_prefix("exec-").and_then(|s| s.strip_suffix(".sock"))
                .ok_or("Invalid linked socket.")?;
            if key.len() != 24 || !key.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err("Invalid linked socket.".into());
            }
            let socket = socket_directory(&state.profile)?.join(name);
            if !owner_metadata(&socket, false)?.file_type().is_socket() {
                return Err("Missing private linked socket.".into());
            }
            lease = Some(linked_host::register(host.clone(), socket, owner_port,
                optional(&request.args, "workerPort")?)?);
            Ok(Value::Null)
        })();
        let response = match result {
            Ok(result) => Response { id: request.id, result, error: None },
            Err(error) => Response { id: request.id, result: Value::Null, error: Some(error) },
        };
        write_frame(&mut stream, &response)?;
        if let Some(_lease) = lease {
            stream.set_read_timeout(Some(Duration::from_secs(2))).map_err(|e| e.to_string())?;
            while !state.stopping.load(Ordering::Acquire) {
                match stream.read(&mut [0]) {
                    Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock | ErrorKind::Interrupted) => continue,
                    _ => break,
                }
            }
        }
        Ok(())
    }

    fn serve(stream: UnixStream, state: &Arc<ServerState>) -> Result<(), String> {
        serve_with_idle_timeout(stream, state, KEEPALIVE_IDLE_TIMEOUT)
    }

    fn serve_with_idle_timeout(
        mut stream: UnixStream,
        state: &Arc<ServerState>,
        idle_timeout: Duration,
    ) -> Result<(), String> {
        // BSD/macOS accepts inherit listener O_NONBLOCK. Restore blocking I/O
        // before framed reads: a normal gap between hello and request must not
        // become WouldBlock and disconnect a healthy client.
        stream
            .set_nonblocking(false)
            .map_err(|_| "Cannot configure blocking private IPC peer.")?;
        authenticate(&stream)?;
        stream
            .set_read_timeout(Some(HANDSHAKE_TIMEOUT))
            .map_err(|_| "Cannot configure private IPC peer.")?;
        stream
            .set_write_timeout(Some(HANDSHAKE_TIMEOUT))
            .map_err(|_| "Cannot configure private IPC peer.")?;
        let Some(hello) = read_optional_frame::<Hello>(&mut stream)? else {
            // Transport-only probes (e.g. server_availability) close cleanly before Hello.
            return Ok(());
        };
        if hello.version != VERSION || hello.profile != state.profile.to_string_lossy() {
            return Err("Incompatible private IPC handshake.".into());
        }
        if let Some(peer) = hello.peer {
            if state.stopping.load(Ordering::Acquire) {
                return Err("Local server is shutting down.".into());
            }
            return relay(stream, peer, &state.stopping, &state.shutdown_wait);
        }
        write_frame(
            &mut stream,
            &Welcome {
                version: VERSION,
                instance_id: state.instance.clone(),
                pid: std::process::id(),
            },
        )?;
        loop {
            match wait_for_next_request(
                &stream,
                &state.shutdown_wait,
                &state.stopping,
                idle_timeout,
            )? {
                KeepAliveWait::IdleOrStopping => return Ok(()),
                KeepAliveWait::Ready => {}
            }
            // Bound mid-frame stalls once a request starts arriving.
            stream
                .set_read_timeout(Some(HANDSHAKE_TIMEOUT))
                .map_err(|_| "Cannot configure private IPC peer.")?;
            let Some(request) = read_optional_frame::<Request>(&mut stream)
                .map_err(|error| format!("Private IPC request decode failed: {error}"))?
            else {
                // Clean EOF between requests (including single-request v1 clients
                // or Client::connect probes that close after Welcome).
                return Ok(());
            };
            if uuid::Uuid::parse_str(&request.id).is_err() {
                return Err("Invalid private IPC request identifier.".into());
            }
            if state.stopping.load(Ordering::Acquire) {
                return Err("Experimental server is shutting down.".into());
            }
            if matches!(request.method.as_str(), "linked_host_info" | "bind_linked_host") {
                return link_host(stream, state, request);
            }
            if request.method == "subscribe_changes" {
                let changes = state.backend.subscribe_changes()?;
                write_frame(
                    &mut stream,
                    &Response {
                        id: request.id,
                        result: Value::Null,
                        error: None,
                    },
                )?;
                // Mandatory initial wake closes the connect/subscribe race. Consumers
                // resolve any revision gap through the existing full snapshot path.
                write_frame(
                    &mut stream,
                    &Event {
                        instance_id: state.instance.clone(),
                        changed: true,
                    },
                )?;
                let mut heartbeat = Instant::now();
                while !state.stopping.load(Ordering::Acquire) {
                    let remaining = Duration::from_secs(2).saturating_sub(heartbeat.elapsed());
                    let changed = match wait_for_change(&changes, remaining.min(Duration::from_millis(250))) {
                        Some(Ok(())) => {
                            // One wake represents the current state, so coalesce queued wakes.
                            while changes.try_recv().is_ok() {}
                            true
                        }
                        Some(Err(_)) => break,
                        None => false,
                    };
                    if state.stopping.load(Ordering::Acquire) { break; }
                    if changed || heartbeat.elapsed() >= Duration::from_secs(2) {
                        write_frame(
                            &mut stream,
                            &Event {
                                instance_id: state.instance.clone(),
                                changed,
                            },
                        )?;
                        heartbeat = Instant::now();
                    }
                }
                return Ok(());
            }
            let result = match request.method.as_str() {
                "reserve_replay" => (|| {
                    let method = arg::<String>(&request.args, "method")?;
                    let args = arg::<Value>(&request.args, "args")?;
                    state.replay.reserve(method, args).map(Value::String)
                })(),
                "execute_replay" => (|| {
                    let ticket = arg::<String>(&request.args, "ticket")?;
                    state.replay.execute(&ticket, |method, args| dispatch(&state.backend, method, args))
                })(),
                _ => dispatch(&state.backend, &request.method, request.args),
            };
            let response = match result {
                Ok(result) => Response {
                    id: request.id,
                    result,
                    error: None,
                },
                Err(error) => Response {
                    id: request.id,
                    result: Value::Null,
                    error: Some(error),
                },
            };
            write_frame(&mut stream, &response)
                .map_err(|error| format!("Private IPC response write failed: {error}"))?;
        }
    }

    #[derive(Debug)]
    struct ClientFailure { message: String, transient: bool, dispatched: bool }
    impl ClientFailure {
        fn permanent(message: impl Into<String>) -> Self { Self { message: message.into(), transient: false, dispatched: false } }
        fn io(error: std::io::Error, dispatched: bool) -> Self {
            let transient = matches!(error.kind(), ErrorKind::UnexpectedEof | ErrorKind::BrokenPipe | ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::ConnectionRefused | ErrorKind::NotConnected | ErrorKind::TimedOut | ErrorKind::WouldBlock | ErrorKind::Interrupted);
            Self { message: if dispatched { "Private IPC connection lost; delivery may be ambiguous. Refresh state before retrying a mutation." } else { "Private IPC connection unavailable. Reconnect and try again." }.into(), transient, dispatched }
        }
    }
    fn client_write(stream: &mut UnixStream, value: &impl Serialize, dispatched: bool) -> Result<(), ClientFailure> {
        let bytes = serde_json::to_vec(value).map_err(|_| ClientFailure::permanent("Cannot encode private IPC frame."))?;
        if bytes.is_empty() || bytes.len() > MAX_FRAME { return Err(ClientFailure::permanent("Private IPC frame exceeds the 32 MiB limit.")); }
        use std::io::Write as _;
        stream.write_all(&(bytes.len() as u32).to_be_bytes()).map_err(|e| ClientFailure::io(e, dispatched))?;
        stream.write_all(&bytes).map_err(|e| ClientFailure::io(e, dispatched))
    }
    fn client_read<T: DeserializeOwned>(stream: &mut UnixStream, dispatched: bool) -> Result<T, ClientFailure> {
        use std::io::Read as _;
        let mut size = [0; 4];
        stream.read_exact(&mut size).map_err(|e| ClientFailure::io(e, dispatched))?;
        let size = u32::from_be_bytes(size) as usize;
        if size == 0 || size > MAX_FRAME { return Err(ClientFailure::permanent("Invalid private IPC frame size.")); }
        let mut bytes = vec![0; size];
        stream.read_exact(&mut bytes).map_err(|e| ClientFailure::io(e, dispatched))?;
        serde_json::from_slice(&bytes).map_err(|_| ClientFailure::permanent("Invalid private IPC frame."))
    }
    fn retry_client<T>(read_only: bool, mut attempt: impl FnMut() -> Result<T, ClientFailure>, mut delay: impl FnMut(Duration)) -> Result<T, String> {
        for index in 0..3 {
            match attempt() {
                Ok(value) => return Ok(value),
                Err(error) => {
                    if !error.transient || (error.dispatched && !read_only) { return Err(error.message); }
                    if index == 2 { return Err("Private IPC is temporarily unavailable after 3 attempts. Refresh or reconnect, then try again.".into()); }
                    delay(Duration::from_millis(if index == 0 { 150 } else { 450 }));
                }
            }
        }
        unreachable!()
    }
    fn read_only_request(method: &str, args: &Value) -> bool {
        match method {
            "workspace_revision" | "workspace_load" | "workspace_layouts" | "read_voice_receipt" | "read_browser_open_requests" | "read_ui_changes" | "read_native_ui_changes" | "read_native_ui_changes_v2" | "confirm_native_command" | "read_idle_runtime_status" | "read_task_messages" | "read_channel_messages" | "read_attachment_file" | "read_ssh_preview" | "load_native_preferences" | "read_lan_status" | "get_agent_extension_assignments" | "subscribe_changes" => true,
            "invoke" | "pairing_host_invoke" => matches!(args["command"].as_str(), Some("get_task_captured_events" | "read_admin_activity" | "get_snapshot" | "get_ui_snapshot" | "get_ui_delta" | "get_process_metrics" | "get_task_messages" | "get_channel_messages" | "get_task_events" | "get_task_event_detail" | "get_usage_overview" | "get_task_goal" | "get_task_slash_commands" | "get_subagent_transcript" | "get_task_git_status" | "get_task_git_diff" | "list_terminals" | "read_terminal" | "get_command_capabilities")),
            _ => false,
        }
    }

    struct PooledSocket {
        stream: UnixStream,
        last_used: Instant,
        peer_socket_id: Option<(u64, u64)>,
    }
    struct ClientState {
        profile: PathBuf,
        socket: PathBuf,
        peer: Option<desktop_peer::Peer>,
        preferences: Option<NativePreferenceStore>,
        instance: String,
        disconnected: AtomicBool,
        pool: Mutex<Vec<PooledSocket>>,
    }
    fn current_peer_socket_id(peer: Option<&desktop_peer::Peer>) -> Option<Option<(u64, u64)>> {
        match peer {
            None => Some(None),
            Some(link) => owner_metadata(&link.socket, false)
                .ok()
                .filter(|meta| meta.file_type().is_socket())
                .map(|meta| Some((meta.dev(), meta.ino()))),
        }
    }
    #[derive(Clone)]
    pub(crate) struct Client(Arc<ClientState>);
    impl Client {
        #[cfg(feature = "gpui-ui-fixtures")]
        pub(crate) fn disconnected_for_ui_fixture() -> Self {
            Self(Arc::new(ClientState {
                profile: PathBuf::new(),
                socket: PathBuf::new(),
                peer: None,
                preferences: None,
                instance: "synthetic-ui-fixture".into(),
                disconnected: AtomicBool::new(true),
                pool: Mutex::new(Vec::new()),
            }))
        }
        pub(crate) fn connect(profile: &Path) -> Result<Self, String> {
            Self::connect_to(profile, desktop_peer::configured()?)
        }
        fn connect_to(profile: &Path, peer: Option<desktop_peer::Peer>) -> Result<Self, String> {
            let profile = secure_profile(profile, false)?;
            let socket = socket_path(&profile, false)?;
            let (stream, welcome) = retry_client(true, || connect_via(&profile, &socket, peer.clone()), thread::sleep)?;
            let peer_socket_id = current_peer_socket_id(peer.as_ref()).flatten();
            let preferences = match &peer {
                Some(link) => Some(NativePreferenceStore::new(secure_profile(&link.cache(&profile), true)?)),
                None => None,
            };
            Ok(Self(Arc::new(ClientState {
                profile,
                socket,
                peer,
                preferences,
                instance: welcome.instance_id,
                disconnected: AtomicBool::new(false),
                pool: Mutex::new(vec![PooledSocket {
                    stream,
                    last_used: Instant::now(),
                    peer_socket_id,
                }]),
            })))
        }
        pub(crate) fn instance_id(&self) -> &str {
            &self.0.instance
        }
        pub(crate) fn disconnect(&self) {
            self.0.disconnected.store(true, Ordering::Release);
            self.clear_pool();
        }
        fn clear_pool(&self) {
            let drained = {
                let mut pool = self.0.pool.lock().unwrap_or_else(|e| e.into_inner());
                std::mem::take(&mut *pool)
            };
            drop(drained);
        }
        #[cfg(test)]
        fn pool_len(&self) -> usize {
            self.0.pool.lock().unwrap_or_else(|e| e.into_inner()).len()
        }
        fn take_pooled(&self) -> Option<PooledSocket> {
            if self.0.disconnected.load(Ordering::Acquire) {
                return None;
            }
            let expected_peer_id = match current_peer_socket_id(self.0.peer.as_ref()) {
                Some(id) => id,
                None => {
                    self.clear_pool();
                    return None;
                }
            };
            loop {
                let (candidate, discarded) = {
                    let mut pool = self.0.pool.lock().unwrap_or_else(|e| e.into_inner());
                    let mut discarded = Vec::new();
                    let mut chosen = None;
                    while let Some(entry) = pool.pop() {
                        if entry.last_used.elapsed() >= CLIENT_POOL_MAX_IDLE
                            || entry.peer_socket_id != expected_peer_id
                        {
                            discarded.push(entry);
                            continue;
                        }
                        chosen = Some(entry);
                        break;
                    }
                    (chosen, discarded)
                };
                drop(discarded);
                let candidate = candidate?;
                if socket_looks_alive(&candidate.stream) {
                    return Some(candidate);
                }
                drop(candidate);
            }
        }
        fn return_pooled(&self, mut pooled: PooledSocket) {
            if self.0.disconnected.load(Ordering::Acquire) {
                return;
            }
            pooled.last_used = Instant::now();
            let mut discarded = Vec::new();
            {
                let mut pool = self.0.pool.lock().unwrap_or_else(|e| e.into_inner());
                if self.0.disconnected.load(Ordering::Acquire) {
                    discarded.push(pooled);
                } else {
                    let mut index = 0;
                    while index < pool.len() {
                        if pool[index].last_used.elapsed() >= CLIENT_POOL_MAX_IDLE {
                            discarded.push(pool.remove(index));
                        } else {
                            index += 1;
                        }
                    }
                    if pool.len() >= CLIENT_POOL_MAX {
                        discarded.push(pool.remove(0));
                    }
                    pool.push(pooled);
                }
            }
            drop(discarded);
        }
        fn connect_fresh_pooled(&self) -> Result<PooledSocket, ClientFailure> {
            if self.0.disconnected.load(Ordering::Acquire) {
                return Err(ClientFailure::permanent("The experimental GUI client is disconnected."));
            }
            let (stream, welcome) = connect_via(&self.0.profile, &self.0.socket, self.0.peer.clone())?;
            if welcome.instance_id != self.0.instance {
                self.clear_pool();
                return Err(ClientFailure::permanent("Experimental backend was restarted. Reconnect and refresh state before issuing commands."));
            }
            let peer_socket_id = current_peer_socket_id(self.0.peer.as_ref()).flatten();
            Ok(PooledSocket {
                stream,
                last_used: Instant::now(),
                peer_socket_id,
            })
        }
        fn socket_typed(&self) -> Result<UnixStream, ClientFailure> {
            self.connect_fresh_pooled().map(|pooled| pooled.stream)
        }
        fn call_attempt<T: DeserializeOwned>(
            &self,
            id: &str,
            method: &str,
            args: &Value,
            allow_pool: bool,
        ) -> Result<T, ClientFailure> {
            if allow_pool {
                if let Some(mut pooled) = self.take_pooled() {
                    match send_typed_request(&mut pooled.stream, id, method, args, true) {
                        SocketRequestResult::Ok(value) => {
                            self.return_pooled(pooled);
                            return Ok(value);
                        }
                        SocketRequestResult::BackendError(message) => {
                            self.return_pooled(pooled);
                            return Err(ClientFailure::permanent(message));
                        }
                        SocketRequestResult::StalePooled(_) => {
                            // Peer closed this idle pooled socket (idle timeout,
                            // legacy one-shot server, or restart). Discard it and
                            // fall through once to a fresh connection without
                            // consuming a retry attempt or sleeping.
                            drop(pooled);
                        }
                        SocketRequestResult::Failure(error) => {
                            drop(pooled);
                            return Err(error);
                        }
                    }
                }
            }
            let mut fresh = self.connect_fresh_pooled()?;
            match send_typed_request(&mut fresh.stream, id, method, args, false) {
                SocketRequestResult::Ok(value) => {
                    if allow_pool {
                        self.return_pooled(fresh);
                    }
                    Ok(value)
                }
                SocketRequestResult::BackendError(message) => {
                    if allow_pool {
                        self.return_pooled(fresh);
                    }
                    Err(ClientFailure::permanent(message))
                }
                SocketRequestResult::StalePooled(error) | SocketRequestResult::Failure(error) => {
                    drop(fresh);
                    Err(error)
                }
            }
        }
        pub(crate) fn call<T: DeserializeOwned>(
            &self,
            method: &str,
            args: Value,
        ) -> Result<T, String> {
            let id = uuid::Uuid::new_v4().to_string();
            if self.0.disconnected.load(Ordering::Acquire) {
                return Err("The experimental GUI client is disconnected.".into());
            }
            if let Some(local) = &self.0.preferences {
                // A second device should not consume the owner's pending UI
                // requests or replace their drafts, appearance or browser tabs.
                match method {
                    // The picker returns a path on this device. Read it here
                    // before sending the selected bytes to the task owner.
                    "read_attachment_file" => return Self::connect_to(&self.0.profile, None)?.call(method, args),
                    "load_native_preferences" => return serde_json::from_value(encode(local.load()?)?).map_err(|e| e.to_string()),
                    "save_native_preferences_receipt" => {
                        let saved = local.save(&arg::<String>(&args, "expectedRevision")?, arg(&args, "data")?)?;
                        return serde_json::from_value(encode(NativePreferenceReceipt { revision: saved.revision })?).map_err(|e| e.to_string());
                    }
                    "device_preferences_pending" | "read_browser_open_requests" =>
                        return serde_json::from_value(serde_json::json!([])).map_err(|e| e.to_string()),
                    "publish_report_theme" => return serde_json::from_value(Value::Null).map_err(|e| e.to_string()),
                    _ => {}
                }
            }
            let read_only = read_only_request(method, &args);
            if !read_only {
                // Reserving cannot execute the target. Older v1 servers reject
                // this method before dispatch; retain their conservative policy.
                let reserve_args = serde_json::json!({"method": method, "args": &args});
                let reservation: Result<String, String> = retry_client(
                    true,
                    || self.call_attempt(&id, "reserve_replay", &reserve_args, true),
                    thread::sleep,
                );
                match reservation {
                    Ok(ticket) => {
                        let execute_args = serde_json::json!({"ticket": ticket});
                        return retry_client(
                            true,
                            || self.call_attempt(&id, "execute_replay", &execute_args, true),
                            thread::sleep,
                        );
                    }
                    Err(error) if error == UNKNOWN_PRIVATE_NATIVE_METHOD => {},
                    Err(error) => return Err(error),
                }
            }
            // Only read-only calls use the connection pool here; the legacy
            // non-replayable mutation fallback always uses a fresh connection
            // so dispatched-mutation ambiguity is never masked by stale sockets.
            retry_client(
                read_only,
                || self.call_attempt(&id, method, &args, read_only),
                thread::sleep,
            )
        }
        #[cfg(test)]
        fn socket(&self) -> Result<UnixStream, String> {
            self.socket_typed().map_err(|e| e.message)
        }

        fn subscription_socket(&self) -> Result<UnixStream, String> {
            let socket = retry_client(true, || {
                let mut socket = self.socket_typed()?;
                let id = uuid::Uuid::new_v4().to_string();
                request_on_socket_typed::<()>(&mut socket, &id, "subscribe_changes", Value::Null)?;
                Ok(socket)
            }, thread::sleep)?;
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .map_err(|_| "Cannot configure private IPC subscription.")?;
            Ok(socket)
        }

        fn next_subscription_event(&self, socket: &mut UnixStream) -> Result<Event, String> {
            for attempt in 0..3 {
                match client_read::<Event>(socket, false) {
                    Ok(event) => return Ok(event),
                    Err(error) if error.transient && attempt < 2 => {
                        *socket = self.subscription_socket()?;
                    }
                    Err(error) => return Err(error.message),
                }
            }
            unreachable!()
        }

        pub(crate) fn subscribe(&self) -> Result<async_channel::Receiver<()>, String> {
            let mut socket = self.subscription_socket()?;
            let (sender, receiver) = async_channel::bounded(1);
            let client = Arc::downgrade(&self.0);
            thread::Builder::new()
                .name("gpui-client-changes".into())
                .spawn(move || {
                    let mut reconnect_backoff = 1;
                    loop {
                        let Some(client) = client.upgrade() else {
                            break;
                        };
                        if client.disconnected.load(Ordering::Acquire) || sender.is_closed() {
                            break;
                        }
                        // Reopen the read-only feed quietly. Its initial wake
                        // catches the GUI up through existing revision logic.
                        let event = match Client(client.clone()).next_subscription_event(&mut socket) {
                            Ok(event) => event,
                            Err(error) => {
                                if reconnect_backoff == 1 { let _ = sender.try_send(()); }
                                if !matches!(error.as_str(),
                                    "Private IPC connection unavailable. Reconnect and try again."
                                    | "Private IPC is temporarily unavailable after 3 attempts. Refresh or reconnect, then try again.") { break; }
                                // Keep the one existing feed worker asleep during
                                // a longer outage instead of abandoning updates.
                                thread::sleep(Duration::from_secs(reconnect_backoff));
                                reconnect_backoff = (reconnect_backoff * 2).min(16);
                                continue;
                            }
                        };
                        reconnect_backoff = 1;
                        if event.instance_id != client.instance {
                            break;
                        }
                        if event.changed {
                            let _ = sender.try_send(());
                        }
                    }
                    // Disconnection is visible as a closed feed; clients must obtain
                    // a fresh facade/snapshot, and never replay pending mutations.
                })
                .map_err(|_| "Cannot start private IPC subscription.")?;
            Ok(receiver)
        }
    }

    enum SocketRequestResult<T> {
        Ok(T),
        BackendError(String),
        StalePooled(ClientFailure),
        Failure(ClientFailure),
    }

    fn client_write_classified(
        stream: &mut UnixStream,
        value: &impl Serialize,
        dispatched: bool,
        from_pool: bool,
    ) -> Result<(), SocketRequestResult<()>> {
        let bytes = serde_json::to_vec(value)
            .map_err(|_| SocketRequestResult::Failure(ClientFailure::permanent("Cannot encode private IPC frame.")))?;
        if bytes.is_empty() || bytes.len() > MAX_FRAME {
            return Err(SocketRequestResult::Failure(ClientFailure::permanent(
                "Private IPC frame exceeds the 32 MiB limit.",
            )));
        }
        use std::io::Write as _;
        let classify = |error: std::io::Error| {
            let kind = error.kind();
            let failure = ClientFailure::io(error, dispatched);
            if from_pool && is_stale_socket_error(kind) {
                SocketRequestResult::StalePooled(failure)
            } else {
                SocketRequestResult::Failure(failure)
            }
        };
        stream
            .write_all(&(bytes.len() as u32).to_be_bytes())
            .map_err(classify)?;
        stream.write_all(&bytes).map_err(classify)
    }

    fn client_read_classified<T: DeserializeOwned>(
        stream: &mut UnixStream,
        dispatched: bool,
        from_pool: bool,
    ) -> Result<T, SocketRequestResult<T>> {
        use std::io::Read as _;
        let mut size = [0; 4];
        stream.read_exact(&mut size).map_err(|error| {
            let kind = error.kind();
            let failure = ClientFailure::io(error, dispatched);
            if from_pool && is_stale_socket_error(kind) {
                SocketRequestResult::StalePooled(failure)
            } else {
                SocketRequestResult::Failure(failure)
            }
        })?;
        let size = u32::from_be_bytes(size) as usize;
        if size == 0 || size > MAX_FRAME {
            return Err(SocketRequestResult::Failure(ClientFailure::permanent(
                "Invalid private IPC frame size.",
            )));
        }
        let mut bytes = vec![0; size];
        // Once a valid frame header arrived, the socket was not stale-idle.
        stream
            .read_exact(&mut bytes)
            .map_err(|error| SocketRequestResult::Failure(ClientFailure::io(error, dispatched)))?;
        serde_json::from_slice(&bytes).map_err(|_| {
            SocketRequestResult::Failure(ClientFailure::permanent("Invalid private IPC frame."))
        })
    }

    fn send_typed_request<T: DeserializeOwned>(
        socket: &mut UnixStream,
        id: &str,
        method: &str,
        args: &Value,
        from_pool: bool,
    ) -> SocketRequestResult<T> {
        if method != "subscribe_changes"
            && socket
                .set_read_timeout(Some(Duration::from_secs(360)))
                .is_err()
        {
            return SocketRequestResult::Failure(ClientFailure::permanent(
                "Cannot configure private IPC response.",
            ));
        }
        let request = RequestRef { id, method, args };
        if let Err(error) = client_write_classified(socket, &request, true, from_pool) {
            return match error {
                SocketRequestResult::StalePooled(failure) => {
                    SocketRequestResult::StalePooled(failure)
                }
                SocketRequestResult::Failure(failure) => SocketRequestResult::Failure(failure),
                SocketRequestResult::Ok(()) | SocketRequestResult::BackendError(_) => {
                    unreachable!("write never yields a response")
                }
            };
        }
        let wire: TypedResponse<T> = match client_read_classified(socket, true, from_pool) {
            Ok(frame) => frame,
            Err(error) => {
                return match error {
                    SocketRequestResult::StalePooled(failure) => {
                        SocketRequestResult::StalePooled(failure)
                    }
                    SocketRequestResult::Failure(failure) => SocketRequestResult::Failure(failure),
                    SocketRequestResult::Ok(_) | SocketRequestResult::BackendError(_) => {
                        unreachable!("read failure never yields a response")
                    }
                };
            }
        };
        match decode_typed_response(wire, id) {
            DecodedResponse::Ok(value) => SocketRequestResult::Ok(value),
            DecodedResponse::BackendError(message) => SocketRequestResult::BackendError(message),
            DecodedResponse::ProtocolError(message) => {
                SocketRequestResult::Failure(ClientFailure::permanent(message))
            }
        }
    }

    #[cfg(test)]
    fn request_on_socket<T: DeserializeOwned>(
        socket: &mut UnixStream,
        id: &str,
        method: &str,
        args: Value,
    ) -> Result<T, String> {
        // Install the long owner-action budget before sending: a fast server may
        // reply and close before a post-write socket option can be applied.
        // No automatic replay, including on timeout/partial response.
        socket
            .set_read_timeout(Some(Duration::from_secs(360)))
            .map_err(|_| "Cannot configure private IPC response.")?;
        write_frame(
            socket,
            &RequestRef {
                id,
                method,
                args: &args,
            },
        )?;
        match decode_typed_response(read_frame::<TypedResponse<T>>(socket)?, id) {
            DecodedResponse::Ok(value) => Ok(value),
            DecodedResponse::BackendError(error) | DecodedResponse::ProtocolError(error) => {
                Err(error)
            }
        }
    }
    fn request_on_socket_typed<T: DeserializeOwned>(
        socket: &mut UnixStream,
        id: &str,
        method: &str,
        args: Value,
    ) -> Result<T, ClientFailure> {
        match send_typed_request(socket, id, method, &args, false) {
            SocketRequestResult::Ok(value) => Ok(value),
            SocketRequestResult::BackendError(message) => Err(ClientFailure::permanent(message)),
            SocketRequestResult::StalePooled(error) | SocketRequestResult::Failure(error) => {
                Err(error)
            }
        }
    }
    #[cfg(test)]
    fn connect_socket(profile: &Path, socket: &Path) -> Result<(UnixStream, Welcome), String> {
        connect_socket_typed(profile, socket).map_err(|e| e.message)
    }
    fn connect_socket_typed(profile: &Path, socket: &Path) -> Result<(UnixStream, Welcome), ClientFailure> {
        connect_via(profile, socket, None)
    }
    fn connect_via(profile: &Path, socket: &Path, peer: Option<desktop_peer::Peer>) -> Result<(UnixStream, Welcome), ClientFailure> {
        let metadata = owner_metadata(socket, false).map_err(ClientFailure::permanent)?;
        if !metadata.file_type().is_socket() {
            return Err(ClientFailure::permanent("Private IPC endpoint is not a socket."));
        }
        let mut stream = UnixStream::connect(socket).map_err(|e| ClientFailure::io(e, false))?;
        authenticate(&stream).map_err(ClientFailure::permanent)?;
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .map_err(|_| ClientFailure::permanent("Cannot configure private IPC connection."))?;
        stream
            .set_write_timeout(Some(Duration::from_secs(10)))
            .map_err(|_| ClientFailure::permanent("Cannot configure private IPC connection."))?;
        client_write(
            &mut stream,
            &Hello {
                version: VERSION,
                profile: profile.to_string_lossy().into_owned(),
                peer,
            },
            false,
        )?;
        let welcome: Welcome = client_read(&mut stream, false)?;
        if welcome.version != VERSION
            || uuid::Uuid::parse_str(&welcome.instance_id).is_err()
            || welcome.pid == 0
        {
            return Err(ClientFailure::permanent("Incompatible experimental backend version/identity."));
        }
        Ok((stream, welcome))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use serde_json::json;

        #[test]
        fn change_wait_handles_timeout_wakeup_and_disconnect() {
            let (sender, receiver) = async_channel::bounded(1);
            assert!(wait_for_change(&receiver, Duration::ZERO).is_none());
            let worker = thread::spawn(move || {
                thread::sleep(Duration::from_millis(10));
                sender.send_blocking(()).unwrap();
            });
            assert!(matches!(wait_for_change(&receiver, Duration::from_secs(1)), Some(Ok(()))));
            worker.join().unwrap();
            assert!(matches!(wait_for_change(&receiver, Duration::from_secs(1)), Some(Err(_))));
        }

        #[test]
        fn pairing_workspace_reads_compact_feed_and_recovers_without_replay_receipts() {
            let root = std::env::temp_dir().join(format!("gpui-pairing-workspace-{}", uuid::Uuid::new_v4()));
            let profile = secure_profile(&root.join(APP_ID), true).unwrap();
            let path = socket_path(&profile, true).unwrap();
            let listener = UnixListener::bind(&path).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
            let server_profile = profile.clone();
            let worker = thread::spawn(move || {
                let instance = uuid::Uuid::new_v4().to_string();
                let mut snapshot = crate::model::default_snapshot();
                snapshot.settings.user_name = "x".repeat(REPLAY_RESPONSE_LIMIT + 1);
                let result = json!({"revision":"fixture:1","snapshot":snapshot,"delta":null});
                let expected = ["read_native_ui_changes_v2", "read_native_ui_changes_v2",
                    "read_native_ui_changes", "read_native_ui_changes", "read_native_ui_changes",
                    "read_native_ui_changes", "pairing_host_invoke"];
                // The first connection establishes the facade's backend identity.
                for index in 0..=expected.len() {
                    let (mut peer, _) = listener.accept().unwrap();
                    peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                    let hello: Hello = read_frame(&mut peer).unwrap();
                    assert_eq!(hello.profile, server_profile.to_string_lossy());
                    write_frame(&mut peer, &Welcome { version: VERSION,
                        instance_id: instance.clone(), pid: std::process::id() }).unwrap();
                    if index == 0 { continue; }
                    let request: Request = read_frame(&mut peer).unwrap();
                    assert_eq!(request.method, expected[index - 1]);
                    if request.method == "pairing_host_invoke" {
                        assert_eq!(request.args["command"], "get_task_messages");
                    } else {
                        assert_eq!(request.args["messageTaskIds"], json!([]));
                    }
                    // Lose a response larger than the replay receipt budget.
                    // Recovery must repeat the read, never reserve/execute it.
                    if index == 1 { continue; }
                    write_frame(&mut peer, &Response { id: request.id,
                        result: result.clone(), error: None }).unwrap();
                }
            });
            let client = Client::connect(&profile).unwrap();
            let invoke = |command: &str, args: Value|
                pairing_host_invoke_with(command, args, |method, args| client.call(method, args));
            let delta = invoke("get_ui_delta", json!({"metadataPatch":true})).unwrap();
            assert!(serde_json::to_vec(&delta).unwrap().len() > REPLAY_RESPONSE_LIMIT);
            assert_eq!(delta["revision"], "fixture:1");
            let legacy_delta = invoke("get_ui_delta", json!({})).unwrap();
            assert_eq!(delta, legacy_delta);
            let snapshot = invoke("get_snapshot", json!({})).unwrap();
            assert_eq!(snapshot, delta["snapshot"]);
            let changed = invoke("get_ui_snapshot", json!({"revision":"fixture:0"})).unwrap();
            assert_eq!(changed["snapshot"], snapshot);
            let unchanged = invoke("get_ui_snapshot", json!({"revision":"fixture:1"})).unwrap();
            assert!(unchanged["snapshot"].is_null());
            invoke("get_task_messages", json!({"taskId":"fixture"})).unwrap();
            worker.join().unwrap();
            drop(client);
            std::fs::remove_file(&path).unwrap();
            std::fs::remove_dir(path.parent().unwrap()).unwrap();
            std::fs::remove_dir_all(root).unwrap();
        }
        #[test]
        fn pairing_workspace_forwarded_reads_never_become_mutation_receipts() {
            for command in ["get_snapshot", "get_ui_snapshot", "get_ui_delta", "get_task_messages",
                "get_channel_messages", "get_command_capabilities"] {
                assert!(read_only_request("pairing_host_invoke", &json!({"command":command})));
            }
            for command in ["send_message", "send_message_fast", "invoke_ui_mutation", "cancel_task",
                "resume_task", "rename_task", "unknown", "get_unknown"] {
                assert!(!read_only_request("pairing_host_invoke", &json!({"command":command})));
            }
        }
        #[test]
        fn ipc_retry_client_ticket_drop_semantic_error_and_legacy_fallback() {
            for mode in ["drop", "semantic", "legacy"] {
                let root = std::env::temp_dir().join(format!("gpui-ipc-client-fixture-{}", uuid::Uuid::new_v4()));
                let profile = secure_profile(&root.join(APP_ID), true).unwrap();
                let path = socket_path(&profile, true).unwrap();
                let listener = UnixListener::bind(&path).unwrap();
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
                let server_profile = profile.clone();
                let worker = thread::spawn(move || {
                    let instance = uuid::Uuid::new_v4().to_string();
                    let receipts = ReplayReceipts::default();
                    let mut executions = 0;
                    let mut execute_id = None;
                    let connections = if mode == "drop" { 4 } else { 3 };
                    for index in 0..connections {
                        let (mut peer, _) = listener.accept().unwrap();
                        peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                        let hello: Hello = read_frame(&mut peer).unwrap();
                        assert_eq!(hello.profile, server_profile.to_string_lossy());
                        write_frame(&mut peer, &Welcome { version: VERSION, instance_id: instance.clone(), pid: std::process::id() }).unwrap();
                        if index == 0 { continue; } // Client::connect handshake.
                        let request: Request = read_frame(&mut peer).unwrap();
                        let result = match request.method.as_str() {
                            "reserve_replay" if mode == "legacy" => Err(UNKNOWN_PRIVATE_NATIVE_METHOD.into()),
                            "reserve_replay" => {
                                let method = arg::<String>(&request.args, "method").unwrap();
                                let args = arg::<Value>(&request.args, "args").unwrap();
                                receipts.reserve(method, args).map(Value::String)
                            }
                            "execute_replay" => {
                                if let Some(id) = &execute_id { assert_eq!(id, &request.id); }
                                else { execute_id = Some(request.id.clone()); }
                                receipts.execute(request.args["ticket"].as_str().unwrap(), |method, args| {
                                    assert_eq!(method, "invoke"); assert_eq!(args["command"], "fixture_mutation");
                                    executions += 1;
                                    if mode == "semantic" { Err("Private IPC connection lost inside a backend validation error".into()) }
                                    else { Ok(json!(42)) }
                                })
                            }
                            "invoke" if mode == "legacy" => { executions += 1; Ok(json!(42)) }
                            other => panic!("unexpected fixture method: {other}"),
                        };
                        if mode == "drop" && index == 2 { continue; } // Committed, acknowledgement lost.
                        let (result, error) = match result { Ok(value) => (value, None), Err(error) => (Value::Null, Some(error)) };
                        write_frame(&mut peer, &Response { id: request.id, result, error }).unwrap();
                    }
                    assert_eq!(executions, 1);
                });
                let client = Client::connect(&profile).unwrap();
                let result: Result<Value, String> = client.call("invoke", json!({"command":"fixture_mutation","args":{}}));
                if mode == "semantic" { assert_eq!(result.unwrap_err(), "Private IPC connection lost inside a backend validation error"); }
                else { assert_eq!(result.unwrap(), json!(42)); }
                worker.join().unwrap();
                drop(client); std::fs::remove_file(&path).unwrap();
                std::fs::remove_dir(path.parent().unwrap()).unwrap();
                std::fs::remove_dir_all(root).unwrap();
            }
        }
        #[test]
        fn replay_receipt_survives_dropped_response_and_coalesces_concurrent_execute() {
            let receipts = Arc::new(ReplayReceipts::default());
            let ticket = receipts.reserve("fixture_mutation".into(), json!({"value": 42})).unwrap();
            let calls = Arc::new(AtomicUsize::new(0));
            let (started_tx, started_rx) = std::sync::mpsc::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            let first_receipts = receipts.clone(); let first_ticket = ticket.clone(); let first_calls = calls.clone();
            let (client, mut peer) = UnixStream::pair().unwrap();
            let first = thread::spawn(move || {
                let result = first_receipts.execute(&first_ticket, |method, args| {
                    assert_eq!(method, "fixture_mutation"); assert_eq!(args["value"], 42);
                    first_calls.fetch_add(1, Ordering::SeqCst);
                    started_tx.send(()).unwrap(); release_rx.recv().unwrap(); Ok(json!(42))
                });
                // The mutation completes after the original socket disappears.
                assert!(write_frame(&mut peer, &Response { id: "fixture".into(), result: result.unwrap(), error: None }).is_err());
            });
            started_rx.recv().unwrap(); drop(client);
            let entry = receipts.0.lock().unwrap().get(&ticket).unwrap().clone();
            let duplicate_receipts = receipts.clone(); let duplicate_ticket = ticket.clone();
            let duplicate = thread::spawn(move || duplicate_receipts.execute(&duplicate_ticket,
                |_, _| panic!("concurrent replay must not dispatch")));
            // Table + first executor + observer + duplicate executor. Wait for
            // duplicate lookup while the first dispatch is still held, rather
            // than relying on scheduler timing or sleeping.
            let deadline = Instant::now() + Duration::from_secs(5);
            while Arc::strong_count(&entry) < 4 {
                assert!(Instant::now() < deadline, "duplicate did not enter execution");
                thread::yield_now();
            }
            release_tx.send(()).unwrap(); first.join().unwrap();
            assert_eq!(duplicate.join().unwrap().unwrap(), json!(42));
            assert_eq!(receipts.execute(&ticket, |_, _| panic!("completed replay must not dispatch")).unwrap(), json!(42));
            assert_eq!(calls.load(Ordering::SeqCst), 1);
        }
        #[test]
        fn replay_missing_expired_evicted_and_large_receipts_never_dispatch_again() {
            let receipts = ReplayReceipts::default();
            let ticket = receipts.reserve("fixture".into(), Value::Null).unwrap();
            receipts.execute(&ticket, |_, _| Ok(json!(42))).unwrap();
            for _ in 0..REPLAY_LIMIT { receipts.reserve("fixture".into(), Value::Null).unwrap(); }
            assert!(receipts.execute(&ticket, |_, _| panic!("eviction must deny execution")).is_err());
            assert!(ReplayReceipts::default().execute(&ticket, |_, _| panic!("restart must deny execution")).is_err());
            let ticket = receipts.reserve("fixture".into(), Value::Null).unwrap();
            { let mut entries = receipts.0.lock().unwrap();
              Arc::get_mut(entries.get_mut(&ticket).unwrap()).unwrap().created = Instant::now() - REPLAY_TTL; }
            assert!(receipts.execute(&ticket, |_, _| panic!("expired reservation must not execute")).is_err());
            let ticket = receipts.reserve("fixture".into(), Value::Null).unwrap();
            let large = json!("x".repeat(REPLAY_RESPONSE_LIMIT));
            assert_eq!(receipts.execute(&ticket, |_, _| Ok(large.clone())).unwrap(), large);
            assert!(receipts.execute(&ticket, |_, _| panic!("large receipt must not execute again")).is_err());
            let ticket = receipts.reserve("fixture".into(), Value::Null).unwrap();
            assert_eq!(receipts.execute(&ticket, |_, _| Err("semantic validation error".into())).unwrap_err(), "semantic validation error");
            assert_eq!(receipts.execute(&ticket, |_, _| panic!("semantic failure must be cached")).unwrap_err(), "semantic validation error");
            assert!(receipts.reserve("execute_replay".into(), Value::Null).is_err());
            assert!(receipts.0.lock().unwrap().len() <= REPLAY_LIMIT);
        }
        #[test]
        fn replay_panic_completes_receipt_and_does_not_leak_running_slot() {
            let receipts = ReplayReceipts::default();
            let ticket = receipts.reserve("fixture".into(), Value::Null).unwrap();
            let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = receipts.execute(&ticket, |_, _| panic!("boom"));
            }));
            assert!(panicked.is_err());
            // Re-executing must immediately return the completed failure rather than
            // blocking for 360s on a leaked ReplayStatus::Running entry.
            let retry = receipts.execute(&ticket, |_, _| panic!("must not dispatch again"));
            assert!(retry.is_err());
            // And the completed entry must be evictable once capacity fills.
            for _ in 0..REPLAY_LIMIT {
                receipts.reserve("fixture".into(), Value::Null).unwrap();
            }
            assert!(receipts.0.lock().unwrap().len() <= REPLAY_LIMIT);
        }
        #[test]
        fn ipc_retry_policy_is_bounded_and_never_replays_ambiguous_mutations() {
            for (read_only, dispatched, semantic, expected) in [(true,false,false,3),(false,false,false,3),(true,true,false,3),(false,true,false,1),(true,false,true,1)] {
                let mut calls = 0;
                let mut delays = Vec::new();
                let result: Result<(), String> = retry_client(read_only, || { calls += 1; Err(ClientFailure { message: "fixture".into(), transient: !semantic, dispatched }) }, |d| delays.push(d));
                assert!(result.is_err());
                assert_eq!(calls, expected);
                if expected == 3 { assert_eq!(delays, vec![Duration::from_millis(150),Duration::from_millis(450)]); }
            }
            let mut calls = 0;
            assert_eq!(retry_client(true, || { calls += 1; if calls == 3 { Ok(42) } else { Err(ClientFailure::io(std::io::Error::from(ErrorKind::ConnectionReset), false)) } }, |_| {}).unwrap(), 42);
            assert_eq!(calls, 3);
        }
        #[test]
        fn ipc_retry_read_response_loss_reopens_peer_but_mutation_does_not() {
            for read_only in [false, true] {
                let mut calls = 0;
                let result: Result<Value,String> = retry_client(read_only, || {
                    calls += 1;
                    let (mut client, mut peer) = UnixStream::pair().unwrap();
                    let id = uuid::Uuid::new_v4().to_string();
                    let reply_id = id.clone();
                    let reply = calls == 3;
                    let worker = thread::spawn(move || {
                        let _: Request = read_frame(&mut peer).unwrap();
                        if reply { write_frame(&mut peer, &Response { id: reply_id, result: json!(42), error: None }).unwrap(); }
                    });
                    let result = request_on_socket_typed(&mut client, &id, "fixture", Value::Null);
                    worker.join().unwrap();
                    result
                }, |_| {});
                assert_eq!(calls, if read_only {3} else {1});
                assert_eq!(result.is_ok(), read_only);
            }
            assert!(!read_only_request("invoke", &json!({"command":"autoname"})));
            assert!(read_only_request("read_native_ui_changes", &json!({"revision":null,"messageTaskIds":[]})));
            assert!(!read_only_request("invoke", &json!({"command":"rename_task"})));
            assert!(read_only_request("invoke", &json!({"command":"get_task_goal"})));
            assert!(read_only_request("invoke", &json!({"command":"read_admin_activity"})));
        }
        #[test]
        fn codex_observation_ipc_invoke_is_classified_as_read_only() {
            assert!(read_only_request("invoke", &json!({"command":"get_task_captured_events", "args":{"taskId":"fixture"}})));
            // The facade uses invoke's envelope, never a private direct method.
            assert!(!read_only_request("get_task_captured_events", &json!({"taskId":"fixture"})));
        }

        #[test]
        fn ipc_retry_backend_errors_are_not_transport_failures() {
            let mut calls = 0;
            let result: Result<Value, String> = retry_client(true, || {
                calls += 1;
                let (mut client, mut peer) = UnixStream::pair().unwrap();
                let id = uuid::Uuid::new_v4().to_string();
                let worker = thread::spawn(move || {
                    let request: Request = read_frame(&mut peer).unwrap();
                    write_frame(&mut peer, &Response { id: request.id, result: Value::Null,
                        error: Some("Private IPC connection lost inside a backend validation error".into()) }).unwrap();
                });
                let result = request_on_socket_typed(&mut client, &id, "read_ui_changes", Value::Null);
                worker.join().unwrap();
                result
            }, |_| panic!("Backend errors must never wait for retry"));
            assert!(result.is_err());
            assert_eq!(calls, 1);
            for command in ["send_message", "rename_task", "autoname", "write_terminal", "unknown"] {
                assert!(!read_only_request("invoke", &json!({"command": command})));
            }
            assert!(!read_only_request("write_terminal_input", &Value::Null));
        }
        #[test]
        fn browser_open_private_ipc_nondestructive_and_not_invoke() {
            let (root, server) = fixture(); let client = Client::connect(&server.state.profile).unwrap();
            let first: Value = client.call("read_browser_open_requests", json!({})).unwrap(); assert_eq!(first, json!([]));
            let second: Value = client.call("read_browser_open_requests", json!({})).unwrap(); assert_eq!(first, second);
            assert!(read_only_request("read_browser_open_requests", &json!({}))); assert!(!read_only_request("ack_browser_open_request", &json!({"id":"x"})));
            let ack: Result<Value, _> = client.call("ack_browser_open_request", json!({"id":"x"})); assert!(ack.is_err());
            for command in ["browser_open","read_browser_open_requests","ack_browser_open_request","read_ssh_preview"] { let result: Result<Value, _> = client.call("invoke", json!({"command":command,"args":{}})); assert!(result.is_err()); }
            drop(client); retire(root, server);
        }
        #[test]
        fn report_styles_private_publication_is_validated_and_not_public_invoke() {
            let (root, server) = fixture();
            let client = Client::connect(&server.state.profile).unwrap();
            assert!(server.state.backend.0.service.get_report_styles().unwrap_err().contains("not published"));
            let mut theme = crate::report_styles::tests::theme();
            let published: Result<(), _> = client.call("publish_report_theme", json!({"theme":theme}));
            published.unwrap();
            assert_eq!(server.state.backend.0.service.get_report_styles().unwrap()["theme"], json!(theme));
            theme.accent = 0x1000000;
            let invalid: Result<(), _> = client.call("publish_report_theme", json!({"theme":theme})); assert!(invalid.is_err());
            let extra: Result<(), _> = client.call("publish_report_theme", json!({"theme":crate::report_styles::tests::theme(), "caller":"spoof"})); assert!(extra.is_err());
            for command in ["publish_report_theme", "get_report_styles"] {
                let result: Result<Value, _> = client.call("invoke", json!({"command":command,"args":{}})); assert!(result.is_err());
                assert!(server.state.backend.0.service.lan_invoke(command, json!({})).is_err());
            }
            assert!(!read_only_request("publish_report_theme", &json!({})));
            drop(client); retire(root, server);
        }
        fn fixture() -> (PathBuf, DesktopServer) {
            let root = std::env::temp_dir().join(format!("gpui-ipc-test-{}", uuid::Uuid::new_v4()));
            let profile = secure_profile(&root.join(APP_ID), true).unwrap();
            let lease = Lease::acquire(&profile).unwrap();
            let backend = BackendService(Arc::new(Session {
                lan_control: Mutex::new(()),
                service: Service::open(None, profile.clone()).unwrap(),
            }));
            (root, DesktopServer::bind(profile, lease, backend).unwrap())
        }
        fn retire(root: PathBuf, server: DesktopServer) {
            server.shutdown();
            let deadline = Instant::now() + Duration::from_secs(3);
            while server.state.connections.load(Ordering::Acquire) != 0 && Instant::now() < deadline
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(
                server.state.connections.load(Ordering::Acquire),
                0,
                "fixture peer workers must retire before removing live SQLite files"
            );
            drop(server);
            std::fs::remove_dir_all(root).unwrap();
        }

        #[cfg(target_os = "linux")]
        #[test]
        #[ignore = "requires local OpenSSH tools and Python 3"]
        fn shared_desktop_opens_over_ssh() {
            if let Ok(expected) = std::env::var("MONITTER_TEST_OWNER_INSTANCE") {
                assert_eq!(shared_desktop_host(), Some("peer"));
                let service = DesktopService::connect().unwrap();
                assert_eq!(service.server_instance_id(), expected);
                let mut agent = service.read_ui_changes(None).unwrap().snapshot.unwrap().agents[0].clone();
                agent.name = "Linked over SSH".into();
                service.enable_workspace_commands();
                service.invoke("save_agent", json!({"agent": agent})).unwrap();
                let (rev, current, _, _) = workspace_store::load().unwrap();
                assert!(current.is_none());
                let id = uuid::Uuid::new_v4().to_string();
                let set = NativeWorkspaceSet {
                    active_id: id.clone(),
                    items: vec![NativeWorkspace {
                        id, name: "Shared".into(), icon: "folder".into(),
                        color: "#123456".into(), url: None, layout: None,
                    }],
                };
                workspace_store::save(rev, &set, NativeTileTheme::Tern, true).unwrap();
                assert_eq!(workspace_store::revision().unwrap(), 1);
                assert_eq!(workspace_store::load().unwrap().1, Some(set));
                return;
            }
            let (local_root, local) = fixture();
            let (owner_root, owner) = fixture();
            let service = &owner.state.backend.0.service;
            service.initialize_collaboration().unwrap();
            let identity = std::process::Command::new("python3")
                .args(["-I", "-c", "import socket,pwd,os;print(socket.gethostname());print(pwd.getpwuid(os.geteuid()).pw_name)"])
                .output().unwrap();
            let mut host = crate::model::default_snapshot().hosts.remove(0);
            let identity = String::from_utf8(identity.stdout).unwrap();
            let mut lines = identity.lines();
            host.kind = "ssh".into();
            host.address = lines.next().unwrap().into();
            host.user = lines.next().unwrap().into();
            host.port = 22;
            service.mutate(None, |snapshot| {
                snapshot.hosts.push(host.clone());
                Ok(())
            }).unwrap();
            let mut launcher = std::process::Command::new("python3")
                .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/../scripts/test-monitter-share.py"))
                .arg(&owner.state.profile)
                .arg(std::env::current_exe().unwrap())
                .args(["--ignored", "--exact", "experimental_desktop::ipc::unix::tests::shared_desktop_opens_over_ssh"])
                .env("MONITTER_GPUI_PROFILE_DIR", &local.state.profile)
                .env("MONITTER_TEST_OWNER_INSTANCE", owner.instance_id())
                .spawn().unwrap();
            use crate::runner::linked_host;
            use std::io::Write;
            let deadline = Instant::now() + Duration::from_secs(15);
            let route = loop {
                if let Some(route) = linked_host::codex(&host) {
                    break route;
                }
                assert!(launcher.try_wait().unwrap().is_none() && Instant::now() < deadline, "Missing execution link");
                thread::sleep(Duration::from_millis(25));
            };
            let broker = service.collaboration.lock().unwrap().as_ref().unwrap().endpoint().to_owned();
            let config = json!({"endpoint":route.endpoint(&broker).unwrap(),"token":"transport-test"}).to_string();
            let cwd = owner_root.to_str().unwrap();
            for provider in ["codex", "hermes-acp"] {
                let mut child = route.command(provider, cwd).spawn().unwrap();
                let mut stdin = child.stdin.take().unwrap();
                if provider == "codex" {
                    write!(stdin,"MONITTER/CODEX-APP-SERVER/1 {}\n{}",config.len(),config).unwrap();
                }
                writeln!(stdin, "ping").unwrap();
                let output = child.wait_with_output().unwrap();
                let diagnostics = String::from_utf8(output.stderr).unwrap();
                assert!(output.status.success(), "{provider}: {diagnostics}");
                let stdout = String::from_utf8(output.stdout).unwrap();
                assert_eq!(stdout.lines().last(), Some(cwd));
                if provider == "codex" {
                    assert!(diagnostics.starts_with("__MONITTER_APP_SERVER_CWD__"));
                } else {
                    assert!(stdout.contains("_monitter/acp_transport_ready"));
                }
            }
            std::fs::write(owner_root.join("probed"), b"").unwrap();
            let status = launcher.wait().unwrap();
            let deadline = Instant::now() + Duration::from_secs(3);
            while linked_host::codex(&host).is_some() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(20));
            }
            assert!(linked_host::codex(&host).is_none());
            let direct = Client::connect(&owner.state.profile).unwrap();
            let state: UiDeltaResponse = direct.call("read_ui_changes", json!({"revision": null})).unwrap();
            let name = state.snapshot.unwrap().agents[0].name.clone();
            let rev = direct.call::<i64>("workspace_revision", Value::Null).unwrap();
            let local_layout = local.state.profile.join("named-workspaces.sqlite3").exists();
            retire(local_root, local);
            retire(owner_root, owner);
            assert!(status.success());
            assert_eq!(name, "Linked over SSH");
            assert_eq!(rev, 1);
            assert!(!local_layout);
        }

        // A hard link exercises the same Unix socket transport as an SSH
        // forward, with two real services and no dependence on user SSH keys.
        #[test]
        fn shared_desktop_routes_agents_feed_layouts_and_mutations_only_to_owner() {
            let (local_root, local) = fixture();
            let (owner_root, owner) = fixture();
            let socket = local.state.profile.join("owner.sock");
            std::fs::hard_link(&owner.socket, &socket).unwrap();
            let link = desktop_peer::Peer {
                socket: socket.clone(),
                profile: owner.state.profile.clone(),
                host: "omar".into(),
            };
            let direct = Client::connect(&owner.state.profile).unwrap();
            let home = Client::connect(&local.state.profile).unwrap();
            let remote = Client::connect_to(&local.state.profile, Some(link.clone())).unwrap();
            assert_eq!(remote.instance_id(), direct.instance_id());
            assert_ne!(remote.instance_id(), home.instance_id());
            let snapshot = |client: &Client| {
                client
                    .call::<UiDeltaResponse>("read_ui_changes", json!({"revision":null}))
                    .unwrap()
                    .snapshot
                    .unwrap()
            };
            let mut agent = snapshot(&direct).agents[0].clone();
            assert_eq!(snapshot(&remote).agents[0].id, agent.id);
            let mut feed = remote.subscription_socket().unwrap();
            assert!(remote.next_subscription_event(&mut feed).unwrap().changed);
            agent.name = "Shared agent".into();
            direct
                .call::<Value>(
                    "invoke",
                    json!({"command":"save_agent","args":{"agent":agent}}),
                )
                .unwrap();
            assert!(remote.next_subscription_event(&mut feed).unwrap().changed);
            assert_eq!(snapshot(&remote).agents[0].name, agent.name);
            agent.description = "Edited on Razer".into();
            remote
                .call::<Value>(
                    "invoke",
                    json!({"command":"save_agent","args":{"agent":agent}}),
                )
                .unwrap();
            assert_eq!(snapshot(&direct).agents[0].description, agent.description);
            let task = remote.call::<Value>("invoke", json!({"command":"create_task","args":{"input":{"agentId":agent.id,"title":"Shared chat"}}})).unwrap();
            let id = task["id"].as_str().unwrap();
            assert!(snapshot(&direct).tasks.iter().any(|t| t.id == id));
            assert!(!snapshot(&home).tasks.iter().any(|t| t.id == id));
            let workspace_id = uuid::Uuid::new_v4().to_string();
            let layout = json!({"version":1,"center":{"panel_name":"MonitterNativePane","children":[],"info":{"panel":{"id":id}}}});
            let set = json!({"activeId":workspace_id,"items":[{"id":workspace_id,"name":"Dev","icon":"code","color":"#41C968","layout":layout}]});
            let save = json!({"revision":0, "set":set, "theme":NativeTileTheme::Tern, "autoSizePanes":true});
            assert_eq!(
                direct.call::<i64>("workspace_save", save.clone()).unwrap(),
                1
            );
            let loaded = remote.call::<Value>("workspace_load", Value::Null).unwrap();
            assert_eq!(loaded[0], 1);
            assert_eq!(loaded[1]["items"][0]["layout"], layout);
            assert!(remote
                .call::<i64>("workspace_save", save.clone())
                .unwrap_err()
                .contains("changed"));
            let mut rename = save;
            rename["revision"] = json!(1);
            rename["set"]["items"][0]["name"] = json!("Renamed");
            assert_eq!(remote.call::<i64>("workspace_save", rename).unwrap(), 2);
            assert_eq!(
                direct
                    .call::<i64>("workspace_revision", Value::Null)
                    .unwrap(),
                2
            );
            assert_eq!(
                home.call::<i64>("workspace_revision", Value::Null).unwrap(),
                0
            );
            let saved = remote
                .call::<Value>(
                    "workspace_capture",
                    json!({"workspaceId":workspace_id,"label":"First","layout":layout}),
                )
                .unwrap();
            let layouts = direct
                .call::<Value>("workspace_layouts", json!({"workspaceId":workspace_id}))
                .unwrap();
            assert_eq!(layouts["layouts"][0]["id"], saved["id"]);
            let mut prefs: NativePreferences =
                remote.call("load_native_preferences", Value::Null).unwrap();
            prefs.data.drafts.insert(id.into(), "private".into());
            remote
                .call::<NativePreferenceReceipt>(
                    "save_native_preferences_receipt",
                    json!({"expectedRevision":prefs.revision,"data":prefs.data}),
                )
                .unwrap();
            assert_eq!(
                remote
                    .call::<NativePreferences>("load_native_preferences", Value::Null)
                    .unwrap()
                    .data
                    .drafts[id],
                "private"
            );
            for other in [&direct, &home] {
                assert!(other
                    .call::<NativePreferences>("load_native_preferences", Value::Null)
                    .unwrap()
                    .data
                    .drafts
                    .is_empty());
            }
            drop(feed);
            std::fs::remove_file(&socket).unwrap();
            assert!(remote
                .call::<Value>(
                    "invoke",
                    json!({"command":"save_agent","args":{"agent":agent}})
                )
                .is_err());
            assert!(snapshot(&home).agents.iter().all(|a| a.id != agent.id));
            std::fs::hard_link(&owner.socket, &socket).unwrap();
            assert_eq!(snapshot(&remote).agents[0].description, agent.description);
            drop(remote);
            retire(local_root, local);
            retire(owner_root, owner);
        }

        #[test]
        fn shared_desktop_rejects_bad_endpoints_and_public_forward_directories() {
            let (root, server) = fixture();
            let dir = root.join("public");
            std::fs::create_dir(&dir).unwrap();
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
            let mut peer = desktop_peer::Peer {
                socket: dir.join("owner.sock"),
                profile: server.state.profile.clone(),
                host: "omar".into(),
            };
            std::fs::hard_link(&server.socket, &peer.socket).unwrap();
            let (left, _right) = UnixStream::pair().unwrap();
            assert!(relay(left, peer.clone(), &server.state.stopping, &server.state.shutdown_wait)
                .unwrap_err()
                .contains("permissions"));
            peer.socket = "relative/owner.sock".into();
            assert!(peer.validate().is_err());
            peer.socket = dir.join("owner.sock");
            peer.profile = "/wrong".into();
            assert!(peer.validate().is_err());
            retire(root, server);
        }

        #[test]
        fn ipc_retry_change_feed_reopens_after_drop_and_wakes_for_catchup() {
            let (root, server) = fixture();
            let client = Client::connect(&server.state.profile).unwrap();
            let mut socket = client.subscription_socket().unwrap();
            assert!(client.next_subscription_event(&mut socket).unwrap().changed);
            socket.shutdown(std::net::Shutdown::Both).unwrap();
            let recovered = client.next_subscription_event(&mut socket).unwrap();
            assert!(recovered.changed, "resubscription must trigger snapshot catchup");
            assert_eq!(recovered.instance_id, client.instance_id());
            drop(socket);
            client.disconnect();
            drop(client);
            retire(root, server);
        }

        #[test]
        fn idle_runtime_diagnostics_are_read_only_and_private() {
            let (root, server) = fixture();
            let client = Client::connect(&server.state.profile).unwrap();
            let before: Value = client.call("read_ui_changes", json!({"revision":null})).unwrap();
            let status: Value = client.call("read_idle_runtime_status", Value::Null).unwrap();
            assert_eq!(status["idleTimeoutMs"], crate::runtime_gc::IDLE_RUNTIME_TIMEOUT.as_millis() as u64);
            assert_eq!(status["runtimes"], json!([]));
            let after: Value = client.call("read_ui_changes", json!({"revision":null})).unwrap();
            assert_eq!(before, after, "diagnostics must not mutate task/history state");
            let command_result: Result<Value, _> = client.call("invoke", json!({"command":"read_idle_runtime_status", "args":{}}));
            assert!(command_result.is_err(), "private diagnostics must not become a compatibility command");
            drop(client);
            retire(root, server);
        }
        #[test]
        fn client_reads_framed_response_when_peer_closes_immediately() {
            let (mut client, mut peer) = UnixStream::pair().unwrap();
            let responder = thread::spawn(move || {
                let request: Request = read_frame(&mut peer).unwrap();
                write_frame(
                    &mut peer,
                    &Response {
                        id: request.id,
                        result: json!({"accepted":true}),
                        error: None,
                    },
                )
                .unwrap();
                // Dropping the peer immediately after the frame models a fast
                // one-shot server response. The reply must remain readable.
            });

            let result: Value =
                request_on_socket(&mut client, "immediate-response", "fixture", Value::Null)
                    .unwrap();
            assert_eq!(result, json!({"accepted":true}));
            responder.join().unwrap();
        }
        #[test]
        fn startup_probe_distinguishes_absence_from_live_or_unsafe_endpoints() {
            let (root, server) = fixture();
            let profile = root.join(APP_ID);
            assert_eq!(
                server_availability(&profile).unwrap(),
                BackendAvailability::Present
            );
            let directory = server.socket.parent().unwrap();
            std::fs::set_permissions(directory, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert!(server_availability(&profile).is_err());
            std::fs::set_permissions(directory, std::fs::Permissions::from_mode(0o700)).unwrap();
            server.shutdown();
            assert_eq!(
                server_availability(&profile).unwrap(),
                BackendAvailability::Absent
            );
            retire(root, server);
        }
        #[test]
        fn request_can_arrive_after_a_normal_gap_following_handshake() {
            let (root, server) = fixture();
            let (mut socket, _) = connect_socket(&server.state.profile, &server.socket).unwrap();
            std::thread::sleep(Duration::from_millis(100));
            let id = uuid::Uuid::new_v4().to_string();
            write_frame(
                &mut socket,
                &Request {
                    id: id.clone(),
                    method: "read_ui_changes".into(),
                    args: serde_json::json!({"revision":null}),
                },
            )
            .unwrap();
            let state: UiDeltaResponse =
                decode_response(read_frame(&mut socket).unwrap(), &id).unwrap();
            assert!(state.snapshot.is_some());
            drop(socket);
            retire(root, server);
        }
        #[test]
        fn client_disconnect_and_reconnection_preserve_authority_and_preferences() {
            let (root, server) = fixture();
            let profile = root.join(APP_ID);
            let first = Client::connect(&profile).unwrap();
            let instance = first.instance_id().to_owned();
            let before: UiDeltaResponse = first
                .call("read_ui_changes", json!({"revision":null}))
                .unwrap();
            let agent = before.snapshot.unwrap().agents[0].id.clone();
            let created: Value = first.call("invoke", json!({"command":"create_task","args":{"input":{"agentId":agent,"title":"IPC reconnect fixture"}}})).unwrap();
            let prefs: NativePreferences =
                first.call("load_native_preferences", Value::Null).unwrap();
            let mut data = prefs.data;
            data.drafts.insert(
                created["id"].as_str().unwrap().to_owned(),
                "preserved draft".into(),
            );
            let saved: NativePreferences = first
                .call(
                    "save_native_preferences",
                    json!({"expectedRevision":prefs.revision,"data":data}),
                )
                .unwrap();
            let feed = first.subscribe().unwrap();
            first.disconnect();
            drop(first);
            let second = Client::connect(&profile).unwrap();
            assert_eq!(instance, second.instance_id());
            let after: UiDeltaResponse = second
                .call("read_ui_changes", json!({"revision":null}))
                .unwrap();
            assert!(after
                .snapshot
                .unwrap()
                .tasks
                .iter()
                .any(|task| task.id == created["id"].as_str().unwrap()));
            let restored: NativePreferences =
                second.call("load_native_preferences", Value::Null).unwrap();
            assert_eq!(restored.revision, saved.revision);
            assert_eq!(restored.data.drafts, saved.data.drafts);
            assert!(Lease::acquire(&server.state.profile).is_err());
            assert!(second.call::<Value>("shutdown", Value::Null).is_err());
            drop(feed);
            drop(second);
            retire(root, server);
        }
        #[test]
        fn lost_mutation_response_is_not_replayed_and_does_not_stop_server() {
            let (root, server) = fixture();
            let profile = root.join(APP_ID);
            let client = Client::connect(&profile).unwrap();
            let before: UiDeltaResponse = client
                .call("read_ui_changes", serde_json::json!({"revision":null}))
                .unwrap();
            let agent = before.snapshot.unwrap().agents[0].id.clone();
            let mut socket = client.socket().unwrap();
            write_frame(&mut socket, &Request {
                id: uuid::Uuid::new_v4().to_string(), method: "invoke".into(),
                args: serde_json::json!({"command":"create_task","args":{"input":{"agentId":agent,"title":"Ambiguous delivery fixture"}}}),
            }).unwrap();
            // Simulate a GUI exit after request delivery, before it can receive
            // the result. A new client reads committed state rather than replay.
            drop(socket);
            drop(client);
            let recovered = Client::connect(&profile).unwrap();
            let mut count = 0;
            for _ in 0..100 {
                let state: UiDeltaResponse = recovered
                    .call("read_ui_changes", serde_json::json!({"revision":null}))
                    .unwrap();
                count = state
                    .snapshot
                    .unwrap()
                    .tasks
                    .iter()
                    .filter(|task| task.title == "Ambiguous delivery fixture")
                    .count();
                if count != 0 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(count, 1);
            assert_eq!(recovered.instance_id(), server.instance_id());
            drop(recovered);
            retire(root, server);
        }

        #[test]
        fn handshake_rejects_wrong_profile_and_protocol_before_dispatch() {
            let (root, server) = fixture();
            for hello in [
                Hello {
                    peer: None,
                    version: VERSION + 1,
                    profile: server.state.profile.to_string_lossy().into_owned(),
                },
                Hello {
                    peer: None,
                    version: VERSION,
                    profile: "com.monitter.desktop".into(),
                },
            ] {
                let mut socket = UnixStream::connect(&server.socket).unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(1)))
                    .unwrap();
                write_frame(&mut socket, &hello).unwrap();
                assert!(read_frame::<Welcome>(&mut socket).is_err());
            }
            retire(root, server);
        }
        #[test]
        fn linked_or_public_ipc_directories_are_rejected() {
            let (root, server) = fixture();
            let directory = server.socket.parent().unwrap();
            std::fs::set_permissions(directory, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert!(Client::connect(&root.join(APP_ID)).is_err());
            std::fs::set_permissions(directory, std::fs::Permissions::from_mode(0o700)).unwrap();
            retire(root, server);
        }

        #[test]
        fn pooled_client_reuses_keepalive_connection_across_reads_and_mutations() {
            let (root, server) = fixture();
            let client = Client::connect(&server.state.profile).unwrap();
            assert_eq!(client.pool_len(), 1);
            assert_eq!(client.call::<i64>("workspace_revision", Value::Null).unwrap(), 0);
            let _: NativePreferences = client.call("load_native_preferences", Value::Null).unwrap();
            // Mutation exercises both reserve_replay and execute_replay over the same pooled socket.
            let mut theme = crate::report_styles::tests::theme();
            client
                .call::<()>("publish_report_theme", json!({"theme": theme}))
                .unwrap();
            // Semantic backend error keeps the framing healthy and socket reusable.
            theme.accent = 0x1000000;
            assert!(client
                .call::<()>("publish_report_theme", json!({"theme": theme}))
                .is_err());
            let _: Value = client.call("read_idle_runtime_status", Value::Null).unwrap();
            assert_eq!(
                server.state.accepted_connections.load(Ordering::Acquire),
                1,
                "reads, replay mutations, and post-error calls should reuse one keep-alive connection"
            );
            assert_eq!(client.pool_len(), 1);
            client.disconnect();
            assert_eq!(client.pool_len(), 0);
            assert_eq!(
                client.call::<i64>("workspace_revision", Value::Null).unwrap_err(),
                "The experimental GUI client is disconnected."
            );
            drop(client);
            retire(root, server);
        }

        #[test]
        fn pooled_client_recovers_transparently_from_stale_idle_socket() {
            let root = std::env::temp_dir().join(format!("gpui-ipc-stale-{}", uuid::Uuid::new_v4()));
            let profile = secure_profile(&root.join(APP_ID), true).unwrap();
            let path = socket_path(&profile, true).unwrap();
            let listener = UnixListener::bind(&path).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
            let server_profile = profile.clone();
            let (closed_tx, closed_rx) = std::sync::mpsc::channel();
            let worker = thread::spawn(move || {
                let instance = uuid::Uuid::new_v4().to_string();
                // Connection 0 handles one RPC and closes (simulating idle expiry).
                {
                    let (mut peer, _) = listener.accept().unwrap();
                    peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                    let hello: Hello = read_frame(&mut peer).unwrap();
                    assert_eq!(hello.profile, server_profile.to_string_lossy());
                    write_frame(
                        &mut peer,
                        &Welcome {
                            version: VERSION,
                            instance_id: instance.clone(),
                            pid: std::process::id(),
                        },
                    )
                    .unwrap();
                    let req: Request = read_frame(&mut peer).unwrap();
                    assert_eq!(req.method, "workspace_revision");
                    write_frame(
                        &mut peer,
                        &Response {
                            id: req.id,
                            result: json!(1),
                            error: None,
                        },
                    )
                    .unwrap();
                }
                closed_tx.send(()).unwrap();
                // Connection 1 stays open and serves two consecutive RPCs.
                let (mut peer, _) = listener.accept().unwrap();
                peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let hello: Hello = read_frame(&mut peer).unwrap();
                assert_eq!(hello.profile, server_profile.to_string_lossy());
                write_frame(
                    &mut peer,
                    &Welcome {
                        version: VERSION,
                        instance_id: instance,
                        pid: std::process::id(),
                    },
                )
                .unwrap();
                for value in [2_i64, 3_i64] {
                    let req: Request = read_frame(&mut peer).unwrap();
                    assert_eq!(req.method, "workspace_revision");
                    write_frame(
                        &mut peer,
                        &Response {
                            id: req.id,
                            result: json!(value),
                            error: None,
                        },
                    )
                    .unwrap();
                }
                assert!(read_optional_frame::<Request>(&mut peer).unwrap().is_none());
            });
            let client = Client::connect(&profile).unwrap();
            assert_eq!(client.call::<i64>("workspace_revision", Value::Null).unwrap(), 1);
            closed_rx.recv().unwrap();
            let started = Instant::now();
            assert_eq!(client.call::<i64>("workspace_revision", Value::Null).unwrap(), 2);
            assert!(
                started.elapsed() < Duration::from_millis(120),
                "stale pooled socket recovery must not incur retry_client backoff"
            );
            assert_eq!(client.call::<i64>("workspace_revision", Value::Null).unwrap(), 3);
            assert_eq!(client.pool_len(), 1);
            drop(client);
            worker.join().unwrap();
            std::fs::remove_file(&path).unwrap();
            std::fs::remove_dir(path.parent().unwrap()).unwrap();
            std::fs::remove_dir_all(root).unwrap();
        }

        #[test]
        fn send_typed_request_classifies_stale_pooled_eof_distinct_from_fresh_or_partial_failure() {
            // Pooled socket closed before response header -> StalePooled.
            {
                let (mut client, mut peer) = UnixStream::pair().unwrap();
                let id = uuid::Uuid::new_v4().to_string();
                let worker = thread::spawn(move || {
                    let _: Request = read_frame(&mut peer).unwrap();
                });
                let outcome =
                    send_typed_request::<i64>(&mut client, &id, "workspace_revision", &Value::Null, true);
                worker.join().unwrap();
                assert!(matches!(outcome, SocketRequestResult::StalePooled(_)));
            }
            // Fresh socket closed before response header -> Failure(transient=true, dispatched=true).
            {
                let (mut client, mut peer) = UnixStream::pair().unwrap();
                let id = uuid::Uuid::new_v4().to_string();
                let worker = thread::spawn(move || {
                    let _: Request = read_frame(&mut peer).unwrap();
                });
                let outcome = send_typed_request::<i64>(
                    &mut client,
                    &id,
                    "workspace_revision",
                    &Value::Null,
                    false,
                );
                worker.join().unwrap();
                assert!(matches!(
                    outcome,
                    SocketRequestResult::Failure(ClientFailure {
                        transient: true,
                        dispatched: true,
                        ..
                    })
                ));
            }
            // Pooled socket closed mid-body after a valid length header -> Failure (not StalePooled).
            {
                use std::io::Write as _;
                let (mut client, mut peer) = UnixStream::pair().unwrap();
                let id = uuid::Uuid::new_v4().to_string();
                let worker = thread::spawn(move || {
                    let _: Request = read_frame(&mut peer).unwrap();
                    peer.write_all(&20u32.to_be_bytes()).unwrap();
                    peer.write_all(b"{\"id\":").unwrap();
                });
                let outcome =
                    send_typed_request::<i64>(&mut client, &id, "workspace_revision", &Value::Null, true);
                worker.join().unwrap();
                assert!(matches!(
                    outcome,
                    SocketRequestResult::Failure(ClientFailure {
                        transient: true,
                        dispatched: true,
                        ..
                    })
                ));
            }
        }

        #[test]
        fn keepalive_server_retires_idle_connection_after_timeout_and_on_shutdown() {
            let (root, server) = fixture();
            // Part 1: idle timeout retires a keep-alive connection cleanly after serving multiple RPCs.
            let (mut client_stream, server_stream) = UnixStream::pair().unwrap();
            let state = Arc::clone(&server.state);
            let worker = thread::spawn(move || {
                serve_with_idle_timeout(server_stream, &state, Duration::from_millis(50))
            });
            write_frame(
                &mut client_stream,
                &Hello {
                    version: VERSION,
                    profile: server.state.profile.to_string_lossy().into_owned(),
                    peer: None,
                },
            )
            .unwrap();
            let welcome: Welcome = read_frame(&mut client_stream).unwrap();
            assert_eq!(welcome.instance_id, server.instance_id());
            for _ in 0..2 {
                let id = uuid::Uuid::new_v4().to_string();
                let rev: i64 =
                    request_on_socket(&mut client_stream, &id, "workspace_revision", Value::Null)
                        .unwrap();
                assert_eq!(rev, 0);
            }
            // Leave client_stream open and idle; server worker must exit cleanly after 50ms.
            assert!(worker.join().unwrap().is_ok());
            assert!(read_optional_frame::<Response>(&mut client_stream).unwrap().is_none());
            drop(client_stream);

            // Part 2: server shutdown immediately wakes idle keep-alive workers even while a client stays open.
            let client = Client::connect(&server.state.profile).unwrap();
            assert_eq!(client.call::<i64>("workspace_revision", Value::Null).unwrap(), 0);
            assert_eq!(client.pool_len(), 1);
            assert_eq!(server.state.connections.load(Ordering::Acquire), 1);
            retire(root, server);
            drop(client);
        }

        #[test]
        fn client_pool_is_bounded_and_disconnect_closes_pooled_sockets() {
            let root = std::env::temp_dir().join(format!("gpui-ipc-pool-cap-{}", uuid::Uuid::new_v4()));
            let profile = secure_profile(&root.join(APP_ID), true).unwrap();
            let path = socket_path(&profile, true).unwrap();
            let listener = UnixListener::bind(&path).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
            let total = CLIENT_POOL_MAX + 2;
            let barrier = Arc::new(std::sync::Barrier::new(total));
            let server_profile = profile.clone();
            let server_barrier = Arc::clone(&barrier);
            let server_thread = thread::spawn(move || {
                let instance = uuid::Uuid::new_v4().to_string();
                let mut peers = Vec::with_capacity(total);
                for _ in 0..total {
                    let (mut peer, _) = listener.accept().unwrap();
                    let expected_profile = server_profile.clone();
                    let peer_instance = instance.clone();
                    let peer_barrier = Arc::clone(&server_barrier);
                    peers.push(thread::spawn(move || {
                        peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                        let hello: Hello = read_frame(&mut peer).unwrap();
                        assert_eq!(hello.profile, expected_profile.to_string_lossy());
                        write_frame(
                            &mut peer,
                            &Welcome {
                                version: VERSION,
                                instance_id: peer_instance,
                                pid: std::process::id(),
                            },
                        )
                        .unwrap();
                        while let Some(req) = read_optional_frame::<Request>(&mut peer).unwrap() {
                            peer_barrier.wait();
                            write_frame(
                                &mut peer,
                                &Response {
                                    id: req.id,
                                    result: json!(1),
                                    error: None,
                                },
                            )
                            .unwrap();
                        }
                    }));
                }
                for peer in peers {
                    peer.join().unwrap();
                }
            });
            let client = Client::connect(&profile).unwrap();
            let callers: Vec<_> = (0..total)
                .map(|_| {
                    let c = client.clone();
                    thread::spawn(move || c.call::<i64>("workspace_revision", Value::Null).unwrap())
                })
                .collect();
            for caller in callers {
                assert_eq!(caller.join().unwrap(), 1);
            }
            assert_eq!(client.pool_len(), CLIENT_POOL_MAX);
            client.disconnect();
            assert_eq!(client.pool_len(), 0);
            drop(client);
            server_thread.join().unwrap();
            std::fs::remove_file(&path).unwrap();
            std::fs::remove_dir(path.parent().unwrap()).unwrap();
            std::fs::remove_dir_all(root).unwrap();
        }
    }
}

#[cfg(test)]
fn decode_response<T: DeserializeOwned>(response: Response, id: &str) -> Result<T, String> {
    if response.id != id {
        return Err(
            "Private IPC response identifier mismatch; refresh state before retrying a mutation."
                .into(),
        );
    }
    match response.error {
        None => serde_json::from_value(response.result)
            .map_err(|_| "Invalid private IPC result.".into()),
        Some(error) if response.result.is_null() => Err(error),
        Some(_) => Err("Invalid private IPC response.".into()),
    }
}
pub(super) fn dispatch(backend: &BackendService, method: &str, args: Value) -> Result<Value, String> {
    match method {
        "begin_voice_session" => encode(backend.begin_voice_session(arg(&args, "taskId")?, arg(&args, "clientId")?)?),
        "end_voice_session" => { backend.end_voice_session(&arg(&args, "lease")?)?; Ok(Value::Null) },
        "admit_voice_utterance" => encode(backend.admit_voice_utterance(arg(&args, "input")?)?),
        "renew_voice_session" => { backend.renew_voice_session(&arg(&args, "lease")?)?; Ok(Value::Null) },
        "read_voice_receipt" => encode(backend.read_voice_receipt(&arg::<String>(&args, "taskId")?, &arg::<String>(&args, "clientId")?, &arg::<String>(&args, "utteranceId")?)?),
        "save_project_ideas" => encode(backend.save_project_ideas(
            &arg::<String>(&args, "projectId")?, arg(&args, "ideas")?, arg(&args, "expectedRevision")?,
        )?),
        "invoke" => {
            let command = arg::<String>(&args, "command")?;
            let command_args = arg::<Value>(&args, "args")?;
            let result = backend.invoke(&command, command_args.clone())?;
            if command == "autoname" {
                if let Some(task_id) = command_args["target"]["taskId"].as_str() {
                    let title = result["tasks"]
                        .as_array()
                        .and_then(|tasks| tasks.iter().find(|task| task["id"].as_str() == Some(task_id)))
                        .and_then(|task| task["title"].as_str())
                        .ok_or("Auto-name completed but the renamed chat was not returned.")?;
                    return Ok(Value::String(title.to_owned()));
                }
            }
            Ok(result)
        }
        "read_ui_changes" => encode(backend.read_ui_changes(optional::<String>(&args, "revision")?.as_deref())?),
        "read_native_ui_changes" | "read_native_ui_changes_v2" => {
            let args: NativeUiChangesArgs = serde_json::from_value(args)
                .map_err(|_| "Invalid native UI change arguments.")?;
            encode(if method == "read_native_ui_changes_v2" {
                backend.read_native_ui_changes_v2(args.revision.as_deref(), &args.message_task_ids)?
            } else {
                backend.read_native_ui_changes(args.revision.as_deref(), &args.message_task_ids)?
            })
        },
        "work_log_owner" => backend.work_log_owner(&arg::<String>(&args,"operation")?,arg(&args,"args")?),
        "publish_report_theme" => {
            if !args.as_object().is_some_and(|object| object.len() == 1 && object.contains_key("theme")) { return Err("Invalid report theme publication arguments.".into()); }
            backend.publish_report_theme(&arg::<crate::report_styles::ReportTheme>(&args, "theme")?)?; Ok(Value::Null) },
        "read_browser_open_requests" => encode(backend.read_browser_open_requests()?),
        "read_ssh_preview" => encode(backend.read_ssh_preview(&arg::<String>(&args, "taskId")?,
            &arg::<String>(&args, "hostId")?, &arg::<String>(&args, "path")?)?),
        "ack_browser_open_request" => { backend.ack_browser_open_request(&arg::<String>(&args, "id")?)?; Ok(Value::Null) },
        "read_idle_runtime_status" => backend.read_idle_runtime_status(),
        "confirm_native_command" => encode(backend.confirm_native_command(&arg::<String>(&args, "command")?, &arg::<Value>(&args, "args")?, &arg::<Value>(&args, "before")?)?),
        "read_task_messages" => encode(backend.read_task_messages(&arg::<String>(&args, "taskId")?, optional::<String>(&args, "beforeId")?.as_deref(), optional(&args, "limit")?)?),
        "read_channel_messages" => encode(backend.read_channel_messages(&arg::<String>(&args, "channelId")?, optional::<String>(&args, "beforeId")?.as_deref(), optional(&args, "limit")?)?),
        "read_attachment_file" => encode(backend.read_attachment_file(&arg::<String>(&args, "sourcePath")?)?),
        "store_selected_attachment" => encode(backend.store_selected_attachment(&arg::<String>(&args, "taskId")?, &arg::<String>(&args, "expectedHostId")?, &arg::<String>(&args, "expectedCwd")?, arg(&args, "file")?, optional(&args, "previewDataUrl")?)?),
        "store_selected_draft_attachment" => encode(backend.store_selected_draft_attachment(&arg::<String>(&args, "agentId")?, optional::<String>(&args, "projectId")?.as_deref(), &arg::<String>(&args, "expectedHostId")?, &arg::<String>(&args, "expectedCwd")?, arg(&args, "file")?, optional(&args, "previewDataUrl")?)?),
        "write_terminal_input" => { backend.write_terminal_input(&arg::<String>(&args, "id")?, &arg::<Vec<u8>>(&args, "bytes")?)?; Ok(Value::Null) },
        "device_preferences_pending" => encode(backend.device_preferences_pending()?),
        "device_preferences_claim" => encode(backend.device_preferences_claim(&arg::<String>(&args, "id")?)?),
        "device_preferences_complete" => { backend.device_preferences_complete(&arg::<String>(&args, "id")?, arg(&args, "value")?, arg(&args, "error")?)?; Ok(Value::Null) },
        method if method.starts_with("workspace_") => {
            backend.ensure_running()?;
            workspace_store::dispatch(&backend.0.service.native_preferences.dir, method, args)
        }
        "load_native_preferences" => encode(backend.load_native_preferences()?),
        "import_project_history" => encode(backend.import_project_history(arg(&args, "input")?)?),
        "validate_project_history" => { backend.validate_project_history(arg(&args, "input")?)?; Ok(Value::Null) },
        "save_native_preferences" => encode(backend.save_native_preferences(&arg::<String>(&args, "expectedRevision")?, arg(&args, "data")?)?),
        "save_native_preferences_receipt" => {
            let saved = backend.save_native_preferences(
                &arg::<String>(&args, "expectedRevision")?, arg(&args, "data")?,
            )?;
            encode(NativePreferenceReceipt { revision: saved.revision })
        }
        "get_project_orchestrator" => encode(backend.get_project_orchestrator(arg(&args, "projectId")?)?),
        "configure_project_orchestrator" => encode(backend.configure_project_orchestrator(arg(&args, "input")?)?),
        "control_project_orchestrator" => encode(backend.control_project_orchestrator(arg(&args, "projectId")?, arg(&args, "action")?)?),
        "sites" => encode(backend.sites(arg(&args, "input")?)?),
        "save_schedule" => encode(backend.save_schedule(arg(&args, "input")?)?),
        "schedule_action" => encode(backend.schedule_action(arg(&args, "id")?, arg(&args, "action")?)?),
        "pairing_host_invoke" => backend.pairing_host_invoke(
            &arg::<String>(&args, "command")?, arg(&args, "args")?,
        ),
        "read_lan_status" => encode(backend.read_lan_status()?),
        "set_lan_access_code" => encode(backend.set_lan_access_code(arg(&args, "code")?)?),
        "start_lan" => encode(backend.start_lan()?),
        "stop_lan" => encode(backend.stop_lan()?),
        "get_agent_extension_assignments" => encode(backend.get_agent_extension_assignments(&arg::<String>(&args, "agentId")?)?),
        "set_agent_extension_assignment" => encode(backend.set_agent_extension_assignment(&arg::<String>(&args, "agentId")?, &arg::<String>(&args, "entryId")?, arg(&args, "kind")?, arg(&args, "assigned")?, &arg::<String>(&args, "expectedRevision")?)?),
        _ => Err(UNKNOWN_PRIVATE_NATIVE_METHOD.into()),
    }
}

#[cfg(unix)]
pub(crate) use unix::server_availability;
#[cfg(not(unix))]
pub(crate) fn server_availability(_: &std::path::Path) -> Result<BackendAvailability, String> {
    Err("Experimental backend IPC currently supports macOS/Unix only.".into())
}

#[cfg(unix)]
pub(crate) use unix::Client;
#[cfg(unix)]
pub use unix::DesktopServer;

#[cfg(not(unix))]
pub struct DesktopServer;
#[cfg(not(unix))]
impl DesktopServer {
    pub fn start() -> Result<Self, String> {
        Err("Experimental backend IPC currently supports macOS/Unix only.".into())
    }
    pub fn shutdown(&self) {}
    pub fn instance_id(&self) -> &str {
        ""
    }
}
#[cfg(not(unix))]
#[derive(Clone)]
pub(crate) struct Client;
#[cfg(not(unix))]
impl Client {
    #[cfg(feature = "gpui-ui-fixtures")]
    pub(crate) fn disconnected_for_ui_fixture() -> Self {
        Self
    }
    pub(crate) fn connect(_: &std::path::Path) -> Result<Self, String> {
        Err("Experimental backend IPC currently supports macOS/Unix only.".into())
    }
    pub(crate) fn instance_id(&self) -> &str {
        ""
    }
    pub(crate) fn disconnect(&self) {}
    pub(crate) fn call<T: DeserializeOwned>(&self, _: &str, _: Value) -> Result<T, String> {
        Err("Experimental backend IPC is unsupported.".into())
    }
    pub(crate) fn subscribe(&self) -> Result<async_channel::Receiver<()>, String> {
        Err("Experimental backend IPC is unsupported.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_ui_changes_args_require_typed_scope_and_reject_unknown_fields() {
        let args: NativeUiChangesArgs = serde_json::from_value(serde_json::json!({"revision":null,"messageTaskIds":["task"]})).unwrap();
        assert!(args.revision.is_none());
        assert_eq!(args.message_task_ids, vec!["task"]);
        for invalid in [
            serde_json::json!({"revision":null}),
            serde_json::json!({"revision":null,"messageTaskIds":null}),
            serde_json::json!({"revision":42,"messageTaskIds":[]}),
            serde_json::json!({"messageTaskIds":[42]}),
            serde_json::json!({"messageTaskIds":[],"unexpected":true}),
        ] {
            assert!(serde_json::from_value::<NativeUiChangesArgs>(invalid).is_err());
        }
    }
    #[cfg(all(unix, feature = "gpui-ui-fixtures"))]
    #[test]
    fn ui_fixture_client_rejects_reads_writes_and_subscriptions_without_a_profile() {
        let client = Client::disconnected_for_ui_fixture();
        assert_eq!(client.instance_id(), "synthetic-ui-fixture");
        for method in ["read_ui_changes", "invoke"] {
            let error = client.call::<Value>(method, serde_json::json!({})).unwrap_err();
            assert_eq!(error, "The experimental GUI client is disconnected.");
        }
        let error = client.subscribe().unwrap_err();
        assert_eq!(error, "The experimental GUI client is disconnected.");
    }
    #[test]
    fn successful_void_responses_survive_json_null_roundtrip() {
        let mut wire = Vec::new();
        write_frame(
            &mut wire,
            &Response {
                id: "void".into(),
                result: Value::Null,
                error: None,
            },
        )
        .unwrap();
        let response: Response = read_frame(&mut &wire[..]).unwrap();
        decode_response::<()>(response, "void").unwrap();
    }
    #[test]
    fn rejects_oversized_and_truncated_frames_and_mismatched_responses() {
        let oversized = (MAX_FRAME as u32 + 1).to_be_bytes();
        assert!(read_frame::<Value>(&mut &oversized[..]).is_err());
        assert!(read_frame::<Value>(&mut &[0, 0, 0, 2, b'{'][..]).is_err());
        assert!(decode_response::<Value>(
            Response {
                id: "other".into(),
                result: Value::Null,
                error: None
            },
            "expected"
        )
        .is_err());
        assert!(decode_response::<Value>(
            Response {
                id: "expected".into(),
                result: serde_json::json!({"unexpected":true}),
                error: Some("contradiction".into())
            },
            "expected"
        )
        .is_err());
    }

    #[test]
    fn typed_response_decodes_ok_err_unit_option_value_and_rejects_malformed() {
        #[derive(Debug, PartialEq, Eq, Deserialize)]
        struct Sample {
            count: u32,
            label: String,
        }
        fn frame_json(raw: &str) -> Vec<u8> {
            let bytes = raw.as_bytes();
            let mut framed = Vec::with_capacity(4 + bytes.len());
            framed.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
            framed.extend_from_slice(bytes);
            framed
        }
        fn decode_wire<T: DeserializeOwned>(raw: &str, id: &str) -> Result<DecodedResponse<T>, String> {
            let framed = frame_json(raw);
            let typed: TypedResponse<T> = read_frame(&mut &framed[..])?;
            Ok(decode_typed_response(typed, id))
        }

        // Direct typed struct decoding (zero intermediate serde_json::Value).
        assert_eq!(
            decode_wire::<Sample>(
                r#"{"id":"1","result":{"count":7,"label":"ok"},"error":null}"#,
                "1"
            )
            .unwrap(),
            DecodedResponse::Ok(Sample {
                count: 7,
                label: "ok".into()
            })
        );
        // Unit `()` and `Option<_>` and `Value` with JSON null result.
        assert_eq!(
            decode_wire::<()>(r#"{"id":"v","result":null,"error":null}"#, "v").unwrap(),
            DecodedResponse::Ok(())
        );
        assert_eq!(
            decode_wire::<Option<String>>(r#"{"id":"o1","result":null,"error":null}"#, "o1")
                .unwrap(),
            DecodedResponse::Ok(None)
        );
        assert_eq!(
            decode_wire::<Option<String>>(r#"{"id":"o2","result":"hi","error":null}"#, "o2")
                .unwrap(),
            DecodedResponse::Ok(Some("hi".into()))
        );
        assert_eq!(
            decode_wire::<Value>(r#"{"id":"j1","result":null,"error":null}"#, "j1").unwrap(),
            DecodedResponse::Ok(Value::Null)
        );
        assert_eq!(
            decode_wire::<Value>(r#"{"id":"j2","result":{"k":1},"error":null}"#, "j2").unwrap(),
            DecodedResponse::Ok(serde_json::json!({"k": 1}))
        );
        // Backend errors with result: null work for every T regardless of JSON key order.
        for raw in [
            r#"{"id":"e","result":null,"error":"boom"}"#,
            r#"{"id":"e","error":"boom","result":null}"#,
        ] {
            assert_eq!(
                decode_wire::<Sample>(raw, "e").unwrap(),
                DecodedResponse::BackendError("boom".into())
            );
            assert_eq!(
                decode_wire::<()>(raw, "e").unwrap(),
                DecodedResponse::BackendError("boom".into())
            );
            assert_eq!(
                decode_wire::<Option<String>>(raw, "e").unwrap(),
                DecodedResponse::BackendError("boom".into())
            );
            assert_eq!(
                decode_wire::<Value>(raw, "e").unwrap(),
                DecodedResponse::BackendError("boom".into())
            );
        }
        // Protocol errors: mismatched ID, contradictory error+result, null for non-nullable T.
        assert!(matches!(
            decode_wire::<Value>(r#"{"id":"other","result":null,"error":null}"#, "expected")
                .unwrap(),
            DecodedResponse::ProtocolError(_)
        ));
        assert!(matches!(
            decode_wire::<Value>(
                r#"{"id":"expected","result":{"unexpected":true},"error":"contradiction"}"#,
                "expected"
            )
            .unwrap(),
            DecodedResponse::ProtocolError(_)
        ));
        assert!(matches!(
            decode_wire::<Sample>(r#"{"id":"expected","result":null,"error":null}"#, "expected")
                .unwrap(),
            DecodedResponse::ProtocolError(_)
        ));
        // Malformed envelopes (missing required fields, unknown fields, duplicate fields) fail frame decode.
        for malformed in [
            r#"{"id":"1","error":null}"#,
            r#"{"result":null,"error":null}"#,
            r#"{"id":"1","result":null,"error":null,"extra":1}"#,
            r#"{"id":"1","id":"2","result":null,"error":null}"#,
        ] {
            assert!(decode_wire::<Value>(malformed, "1").is_err(), "{malformed}");
        }
    }
}
