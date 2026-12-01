//! Persistent, opt-in pairing, relay and direct transport. All RPCs enter the
//! same scoped gateway as loopback requests.
use crate::{
    external_mcp_limits::{ClientPermit, Limits},
    external_mcp_pairing::{PairingRequests, PeerEvidence},
    external_mcp_private_file as private_file,
    external_mcp_remote::{self as remote, RelayServer, RemoteSession},
    external_mcp_store::{
        ExternalMcpAuditEntry, ExternalMcpAuthThrottle, ExternalMcpSettings, ThrottledAuth,
    },
    pairing_crypto::{bytes_to_base64url, random_bytes, PairingIdentity},
    Service,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    io::{ErrorKind, Read, Write},
    net::{IpAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc, Mutex, Weak,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket};

const TICK: Duration = Duration::from_millis(150);
const HEARTBEAT: Duration = Duration::from_secs(10);
const DEFAULT_VERSION: &str = "2025-06-18";

#[derive(Default)]
pub(crate) struct ModeC {
    runtime: Mutex<Option<Runtime>>,
    startup_error: Mutex<Option<String>>,
}

struct Runtime {
    options: Options,
    server: Arc<Server>,
    listener: Option<JoinHandle<()>>,
    relay: Option<JoinHandle<()>>,
}

#[derive(PartialEq, Eq)]
struct Options {
    relay: String,
    port: u16,
}

struct Server {
    service: Weak<Service>,
    identity: PairingIdentity,
    path: PathBuf,
    running: Arc<AtomicBool>,
    pairings: PairingRequests,
    limits: Limits,
    throttle: ExternalMcpAuthThrottle,
    epoch: Instant,
    direct_connections: AtomicUsize,
    active_waits: Arc<AtomicUsize>,
    rotate: AtomicBool,
    status: Mutex<Status>,
}

#[derive(Default)]
struct Status {
    pin: Option<String>,
    relay_online: bool,
    direct_error: Option<String>,
    direct_ipv6: bool,
    relay_error: Option<String>,
    connected: std::collections::HashMap<String, usize>,
}

impl ModeC {
    pub(crate) fn reconcile(&self, service: &Arc<Service>) -> Result<(), String> {
        let result = self.reconcile_inner(service);
        if let Ok(mut status) = self.startup_error.lock() {
            *status = result.as_ref().err().cloned();
        }
        result
    }

    fn reconcile_inner(&self, service: &Arc<Service>) -> Result<(), String> {
        let mut runtime = self
            .runtime
            .lock()
            .map_err(|_| "Remote transport lock failed.")?;
        let settings = service.external_mcp_store.projection()?.settings;
        let options = Options {
            relay: settings.relay_url,
            port: settings.direct_ws_port,
        };
        if settings.enabled
            && settings.relay_rendezvous_enabled
            && runtime
                .as_ref()
                .is_some_and(|current| current.options == options)
        {
            return Ok(());
        }
        if let Some(previous) = runtime.take() {
            previous.stop();
        }
        if !settings.enabled || !settings.relay_rendezvous_enabled {
            return Ok(());
        }
        let path = service.external_mcp_store.rendezvous_path();
        let identity = Registry::load(&path)?;
        let server = Arc::new(Server {
            service: Arc::downgrade(service),
            identity: identity.identity.clone(),
            path,
            running: Arc::new(AtomicBool::new(true)),
            pairings: PairingRequests::default(),
            limits: Limits::default(),
            throttle: ExternalMcpAuthThrottle::default(),
            epoch: Instant::now(),
            direct_connections: AtomicUsize::new(0),
            active_waits: Arc::new(AtomicUsize::new(0)),
            rotate: AtomicBool::new(false),
            status: Mutex::new(Status::default()),
        });
        let is_fixture = options.relay.starts_with("ws://");
        let listener = if options.port == 0 {
            None
        } else {
            match direct_listeners(options.port, is_fixture) {
                Ok(listeners) => {
                    server
                        .status
                        .lock()
                        .map_err(|_| "Remote status unavailable.")?
                        .direct_ipv6 = listeners
                        .iter()
                        .any(|listener| listener.local_addr().is_ok_and(|addr| addr.is_ipv6()));
                    let server = server.clone();
                    Some(
                        thread::Builder::new()
                            .name("external-mcp-direct".into())
                            .spawn(move || accept_connections(server, listeners))
                            .map_err(|_| "Cannot start direct listener.")?,
                    )
                }
                Err(error) => {
                    server
                        .status
                        .lock()
                        .map_err(|_| "Remote status unavailable.")?
                        .direct_error = Some(error);
                    None
                }
            }
        };
        let mut runtime_state = Runtime {
            options,
            server: server.clone(),
            listener,
            relay: None,
        };
        let relay = runtime_state.options.relay.clone();
        match thread::Builder::new()
            .name("external-mcp-relay".into())
            .spawn(move || relay_loop(server, &relay, identity))
        {
            Ok(worker) => runtime_state.relay = Some(worker),
            Err(_) => {
                runtime_state.stop();
                return Err("Cannot start relay transport.".into());
            }
        }
        *runtime = Some(runtime_state);
        Ok(())
    }

    pub(crate) fn stop(&self) {
        if let Ok(mut runtime) = self.runtime.lock() {
            if let Some(previous) = runtime.take() {
                previous.stop();
            }
        }
    }

    pub(crate) fn augment_config(
        &self,
        service: &Arc<Service>,
        value: &mut Value,
    ) -> Result<(), String> {
        let settings = service.external_mcp_store.projection()?.settings;
        let runtime = self
            .runtime
            .lock()
            .map_err(|_| "Remote transport lock failed.")?;
        if let Some(runtime) = runtime.as_ref() {
            let state = runtime
                .server
                .status
                .lock()
                .map_err(|_| "Remote status unavailable.")?;
            value["remote"] = json!({
                "pin":state.pin,
                "relayConnected":state.relay_online,
                "relayError":state.relay_error,
                "directError":state.direct_error,
                "directUrls":if state.direct_error.is_none() { direct_urls(&settings, state.direct_ipv6) } else { Vec::new() },
                "pending":runtime.server.pairings.list(crate::model::now())?,
                "connectedClientIds":state.connected.keys().collect::<Vec<_>>(),
            });
        }
        if runtime.is_none() {
            if let Some(error) = self
                .startup_error
                .lock()
                .map_err(|_| "Remote status unavailable.")?
                .as_ref()
            {
                value["remote"] = json!({"relayError":error});
            }
        }
        Ok(())
    }

    pub(crate) fn command(&self, service: &Arc<Service>, args: Value) -> Result<Value, String> {
        let store = &service.external_mcp_store;
        let now = crate::model::now();
        let required = |field: &str| {
            args[field]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("{field} is required."))
        };
        let command = required("command")?;
        if command == "revokeDevice" {
            let key = required("publicKey")?;
            let client_id = required("clientId")?;
            let config = store.projection()?;
            let client = config
                .clients
                .into_iter()
                .find(|c| c.id == client_id && c.grant.public_key.as_deref() == Some(key))
                .ok_or("Paired device unavailable.")?;
            let mut grant = client.grant;
            grant.public_key = None;
            store.update_client(required("expectedRevision")?, &client.id, grant, now)?;
            service.external_mcp_wait.notify();
        } else {
            let server = self
                .runtime
                .lock()
                .map_err(|_| "Remote transport lock failed.")?
                .as_ref()
                .map(|runtime| runtime.server.clone())
                .ok_or("Remote rendezvous is disabled.")?;
            match command {
                "rotatePin" => server.rotate.store(true, Ordering::Release),
                "approvePending" => {
                    server.pairings.approve(
                        store,
                        required("id")?,
                        required("verification")?,
                        required("expectedRevision")?,
                        now,
                    )?;
                }
                "rejectPending" => server.pairings.reject(required("id")?)?,
                _ => return Err("Unknown relay command.".into()),
            }
        }
        let mut config =
            serde_json::to_value(store.projection()?).map_err(|_| "Invalid configuration.")?;
        self.augment_config(service, &mut config)?;
        Ok(config)
    }
}

impl Drop for ModeC {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Runtime {
    fn stop(self) {
        self.server.running.store(false, Ordering::Release);
        if let Some(service) = self.server.service.upgrade() {
            service.external_mcp_wait.notify();
        }
        for worker in [self.listener, self.relay].into_iter().flatten() {
            if worker.thread().id() != thread::current().id() {
                let _ = worker.join();
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Locator {
    management_token: String,
    pin: Option<String>,
}

impl Locator {
    fn new() -> Result<Self, String> {
        Ok(Self {
            management_token: bytes_to_base64url(&random_bytes::<32>()?),
            pin: None,
        })
    }
}

#[derive(Serialize, Deserialize)]
struct Registry {
    identity: PairingIdentity,
    room: String,
    locator: Locator,
    retired: Option<Locator>,
}

impl Registry {
    fn load(path: &Path) -> Result<Self, String> {
        if let Some(saved) = private_file::read(path)? {
            return Ok(saved);
        }
        let fresh = Self {
            identity: PairingIdentity::generate()?,
            room: bytes_to_base64url(&random_bytes::<18>()?),
            locator: Locator::new()?,
            retired: None,
        };
        private_file::write(path, &fresh)?;
        Ok(fresh)
    }

    fn refresh(&mut self, server: &Server, relay: &str) -> Result<(), String> {
        if server.rotate.load(Ordering::Acquire) && self.retired.is_none() {
            let next = Locator::new()?;
            self.retired = Some(std::mem::replace(&mut self.locator, next));
            private_file::write(&server.path, self)?;
            server.rotate.store(false, Ordering::Release);
        }
        // POST is idempotent by management token. It also recovers a locator
        // whose response was lost or whose inactivity lease expired.
        let pin = remote::register_private_invitation(
            relay,
            &self.room,
            &self.identity,
            &self.locator.management_token,
            None,
        )?;
        self.locator.pin = Some(pin.clone());
        private_file::write(&server.path, self)?;
        server
            .status
            .lock()
            .map_err(|_| "Remote status unavailable.")?
            .pin = Some(pin);
        if let Some(retired) = &self.retired {
            if !server.running.load(Ordering::Acquire) {
                return Ok(());
            }
            if let Some(pin) = &retired.pin {
                remote::revoke_private_invitation(relay, pin, &retired.management_token)?;
            }
            self.retired = None;
            private_file::write(&server.path, self)?;
        }
        Ok(())
    }
}

fn relay_loop(server: Arc<Server>, relay: &str, mut registry: Registry) {
    while server.running.load(Ordering::Acquire) {
        let result = registry.refresh(&server, relay).and_then(|_| {
            if !server.running.load(Ordering::Acquire) {
                return Ok(());
            }
            let mut socket = remote::connect_relay(relay, &registry.room, "desktop")?;
            remote::relay_tcp(&socket)?
                .set_read_timeout(Some(TICK))
                .map_err(|_| "Relay unavailable.")?;
            send_json(&mut socket, RelayServer::join(&registry.room))?;
            if let Ok(mut state) = server.status.lock() {
                state.relay_error = None;
            }
            let mut room = RelayServer::new(&server.identity)?;
            let mut connection = Connection::new(&server, "relay", "cloudflare_e2ee_relay");
            let mut heartbeat = Instant::now();
            let mut renew = Instant::now();
            let mut candidates = None;
            let connected = (|| {
                while server.running.load(Ordering::Acquire) {
                    if heartbeat.elapsed() >= HEARTBEAT {
                        send_json(&mut socket, json!({"type":"ping"}))?;
                        heartbeat = Instant::now();
                    }
                    if server.rotate.load(Ordering::Acquire)
                        || renew.elapsed() >= Duration::from_secs(3600)
                    {
                        let refreshed = registry.refresh(&server, relay);
                        if let Ok(mut state) = server.status.lock() {
                            state.relay_error = refreshed.err();
                        }
                        renew = Instant::now();
                    }
                    if let Frame::Json(frame) = read_json(&mut socket)? {
                        if frame["type"] == "joined" {
                            server
                                .status
                                .lock()
                                .map_err(|_| "Remote status unavailable.")?
                                .relay_online = true;
                        }
                        if frame["type"] == "peer_left" {
                            // RelayRoom keeps the desktop socket after its peer leaves.
                            // Reset keys while keeping the joined desktop role.
                            connection = Connection::new(&server, "relay", "cloudflare_e2ee_relay");
                            room = RelayServer::after_departure(&server.identity)?;
                            candidates = None;
                            continue;
                        }
                        let pending = evidence(room.session());
                        let reply = connection.receive(pending, |auth, dispatch| {
                            room.on_frame(&frame, auth, dispatch)
                        })?;
                        if let Some(reply) = reply {
                            send_json(&mut socket, reply)?;
                        }
                    }
                    let session = room.session_mut();
                    connection.ensure_current()?;
                    connection.drain(session, &mut socket)?;
                    if session.authenticated()
                        && candidates
                            .as_ref()
                            .is_none_or(|(_, at): &(Value, Instant)| at.elapsed() >= HEARTBEAT)
                    {
                        let current = server.candidates()?;
                        if candidates
                            .as_ref()
                            .is_none_or(|(previous, _)| previous != &current)
                        {
                            send_json(&mut socket, session.candidates_update(&current)?)?;
                        }
                        candidates = Some((current, Instant::now()));
                    }
                }
                Ok(())
            })();
            let _ = socket.close(None);
            connected
        });
        if let Ok(mut state) = server.status.lock() {
            state.relay_online = false;
            if let Err(error) = result {
                state.relay_error = Some(error);
            }
        }
        for _ in 0..20 {
            if !server.running.load(Ordering::Acquire) {
                break;
            }
            thread::sleep(TICK);
        }
    }
}

fn direct_listeners(port: u16, fixture: bool) -> Result<Vec<TcpListener>, String> {
    use socket2::{Domain, Protocol, Socket, Type};
    let address = if fixture { "127.0.0.1" } else { "0.0.0.0" };
    let v4 = TcpListener::bind((address, port))
        .map_err(|e| format!("Direct listener on port {port}: {e}"))?;
    v4.set_nonblocking(true).map_err(|e| e.to_string())?;
    let mut listeners = vec![v4];
    if !fixture {
        let ipv6 = (|| -> std::io::Result<TcpListener> {
            let socket = Socket::new(Domain::IPV6, Type::STREAM, Some(Protocol::TCP))?;
            socket.set_only_v6(true)?;
            socket.bind(&std::net::SocketAddr::from(([0; 8], port)).into())?;
            socket.listen(32)?;
            socket.set_nonblocking(true)?;
            Ok(socket.into())
        })();
        if let Ok(listener) = ipv6 {
            listeners.push(listener);
        }
    }
    Ok(listeners)
}

fn accept_connections(server: Arc<Server>, listeners: Vec<TcpListener>) {
    while server.running.load(Ordering::Acquire) {
        for listener in &listeners {
            let Ok((stream, peer)) = listener.accept() else {
                continue;
            };
            if !remote::allowed_direct_peer(peer.ip()) {
                continue;
            }
            let count = server.direct_connections.fetch_add(1, Ordering::AcqRel);
            if count >= 32 {
                server.direct_connections.fetch_sub(1, Ordering::AcqRel);
                continue;
            }
            let worker = server.clone();
            if thread::Builder::new()
                .name("external-mcp-direct-peer".into())
                .spawn(move || {
                    let _ = serve_direct(&worker, stream, peer.ip());
                    worker.direct_connections.fetch_sub(1, Ordering::AcqRel);
                })
                .is_err()
            {
                server.direct_connections.fetch_sub(1, Ordering::AcqRel);
            }
        }
        thread::sleep(TICK);
    }
}

fn serve_direct(server: &Server, stream: TcpStream, ip: IpAddr) -> Result<(), String> {
    let mut socket = remote::accept_direct(stream)?;
    socket
        .get_ref()
        .set_read_timeout(Some(TICK))
        .map_err(|_| "Direct socket unavailable.")?;
    let transport = match ip {
        IpAddr::V4(ip) if ip.octets()[0] == 100 && (64..=127).contains(&ip.octets()[1]) => {
            "direct_tailscale_ws"
        }
        IpAddr::V6(ip) if ip.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0] => "direct_tailscale_ws",
        _ => "direct_lan_ws",
    };
    let mut connection = Connection::new(server, &ip.to_string(), transport);
    let mut session = RemoteSession::new(&server.identity)?;
    send_json(&mut socket, session.hello()?)?;
    let mut last_frame = Instant::now();
    let result = (|| {
        while server.running.load(Ordering::Acquire) {
            if last_frame.elapsed()
                >= Duration::from_secs(if session.authenticated() { 90 } else { 10 })
            {
                break;
            }
            match read_json(&mut socket)? {
                Frame::Json(frame) => {
                    last_frame = Instant::now();
                    let pending = evidence(&session);
                    if let Some(reply) = connection.receive(pending, |auth, dispatch| {
                        session.receive(&frame, auth, dispatch)
                    })? {
                        send_json(&mut socket, reply)?;
                    }
                }
                Frame::Ping => {
                    last_frame = Instant::now();
                }
                Frame::None => {}
            }
            connection.ensure_current()?;
            connection.drain(&mut session, &mut socket)?;
        }
        Ok(())
    })();
    let _ = socket.close(None);
    result
}

fn direct_urls(settings: &ExternalMcpSettings, ipv6: bool) -> Vec<String> {
    if settings.direct_ws_port == 0 {
        return Vec::new();
    }
    let addresses = if settings.relay_url.starts_with("ws://") {
        vec![IpAddr::from([127, 0, 0, 1])]
    } else {
        crate::lan::lan_addresses()
    };
    addresses
        .into_iter()
        .filter(|ip| (ipv6 || ip.is_ipv4()) && remote::allowed_direct_peer(*ip))
        .take(16)
        .map(|ip| {
            format!(
                "ws://{}/mcp/direct",
                std::net::SocketAddr::new(ip, settings.direct_ws_port)
            )
        })
        .collect()
}

impl Server {
    fn candidates(&self) -> Result<Value, String> {
        let service = self.service.upgrade().ok_or("Server stopped.")?;
        let settings = service.external_mcp_store.projection()?.settings;
        let (direct, ipv6) = {
            let state = self
                .status
                .lock()
                .map_err(|_| "Remote status unavailable.")?;
            (state.direct_error.is_none(), state.direct_ipv6)
        };
        Ok(json!({
            "directWsUrls":if direct { direct_urls(&settings, ipv6) } else { Vec::new() },
            "sshHint":if settings.direct_ws_port == 0 { None } else { settings.ssh_hint.as_ref() },
            "sshPort":settings.port,
        }))
    }
}

fn evidence(session: &RemoteSession) -> Option<PeerEvidence> {
    PeerEvidence::from_session(session).ok()
}

type AuthFn<'a> = dyn FnMut(&str, &str, &str) -> Result<String, String> + 'a;
type DispatchFn<'a> = dyn FnMut(&str, &Value) -> Result<Option<Value>, String> + 'a;

struct WaitPermit(Arc<AtomicUsize>);

impl Drop for WaitPermit {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

struct Credential {
    key: String,
    id: String,
    token: String,
    _permit: ClientPermit,
}

struct Connection<'a> {
    server: &'a Server,
    peer: String,
    transport: &'static str,
    credential: Option<Arc<Credential>>,
    pending: Option<String>,
    gone: Arc<AtomicBool>,
    version: String,
    result_tx: mpsc::Sender<Option<Value>>,
    result_rx: mpsc::Receiver<Option<Value>>,
    outstanding: usize,
}

impl<'a> Connection<'a> {
    fn new(server: &'a Server, peer: &str, transport: &'static str) -> Self {
        let (result_tx, result_rx) = mpsc::channel();
        Self {
            server,
            peer: peer.to_owned(),
            transport,
            credential: None,
            pending: None,
            gone: Arc::new(AtomicBool::new(false)),
            version: DEFAULT_VERSION.into(),
            result_tx,
            result_rx,
            outstanding: 0,
        }
    }

    fn receive(
        &mut self,
        evidence: Option<PeerEvidence>,
        process: impl FnOnce(&mut AuthFn<'_>, &mut DispatchFn<'_>) -> Result<Option<Value>, String>,
    ) -> Result<Option<Value>, String> {
        let server = self.server;
        let service = server.service.upgrade().ok_or("Server stopped.")?;
        let store = &service.external_mcp_store;
        let settings = store.projection()?.settings;
        if !settings.enabled || !settings.relay_rendezvous_enabled || settings.paused_all {
            return Err("Remote gateway unavailable.".into());
        }
        let current = self.credential.clone();
        let result = process(
            &mut |key, id, token| {
                if token.is_empty() {
                    if self.transport != "cloudflare_e2ee_relay" {
                        return Err("Pair over the relay first.".into());
                    }
                    let evidence = evidence.as_ref().ok_or("Secure handshake required.")?;
                    let pairing =
                        server
                            .pairings
                            .begin(store, evidence, id, token, crate::model::now())?;
                    self.pending = Some(pairing.id.clone());
                    return Ok(pairing.id);
                }
                let rate_key = if self.transport == "cloudflare_e2ee_relay" {
                    key
                } else {
                    &self.peer
                };
                let now_ms = server.epoch.elapsed().as_millis() as u64;
                let grant = match server.throttle.attempt(rate_key, now_ms, || {
                    store.authenticate_remote(id, key, token, crate::model::now())
                })? {
                    ThrottledAuth::Allowed(grant) => grant,
                    _ => {
                        service.external_mcp_audit.append(&ExternalMcpAuditEntry {
                            ts: crate::model::now(),
                            client_id: None,
                            client_name: None,
                            transport: self.transport.into(),
                            tool: "authentication".into(),
                            project_id: None,
                            task_id: None,
                            request_id: None,
                            outcome: "failed_auth".into(),
                            duration_ms: 0,
                        })?;
                        return Err("Remote authentication rejected.".into());
                    }
                };
                let permit = server
                    .limits
                    .admit(id, grant.max_concurrent_tasks.unwrap_or(8))
                    .ok_or("Remote connection limit reached.")?;
                self.credential = Some(Arc::new(Credential {
                    key: key.to_owned(),
                    id: id.to_owned(),
                    token: token.to_owned(),
                    _permit: permit,
                }));
                let mut state = server
                    .status
                    .lock()
                    .map_err(|_| "Remote status unavailable.")?;
                *state.connected.entry(id.to_owned()).or_default() += 1;
                Ok(id.to_owned())
            },
            &mut |id, request| {
                let credential = current
                    .clone()
                    .filter(|c| c.id == id)
                    .ok_or("Remote grant unavailable.")?;
                let service = service.clone();
                let running = server.running.clone();
                let gone = self.gone.clone();
                let transport = self.transport;
                if request["method"] == "initialize" {
                    if let Some(version @ ("2025-03-26" | "2025-06-18")) = request
                        .pointer("/params/protocolVersion")
                        .and_then(Value::as_str)
                    {
                        self.version = version.to_owned();
                    }
                }
                let version = self.version.clone();
                let request = request.clone();
                let is_wait = request["method"] == "tools/call"
                    && request.pointer("/params/name") == Some(&json!("monitter_wait_for_task"));
                if is_wait && self.outstanding >= 16 {
                    return Ok(Some(rpc_error(
                        &request,
                        "Too many outstanding remote requests.",
                    )));
                }
                let dispatch = move || {
                    crate::external_mcp::handle_remote_authenticated(
                        &service,
                        &credential.id,
                        &credential.key,
                        &credential.token,
                        transport,
                        &version,
                        request.clone(),
                        gone,
                        running,
                    )
                    .unwrap_or_else(|_| {
                        request
                            .get("id")
                            .map(|_| rpc_error(&request, "Remote grant unavailable."))
                    })
                };
                if !is_wait {
                    return Ok(dispatch());
                }
                let active = server.active_waits.clone();
                if active.fetch_add(1, Ordering::AcqRel) >= 32 {
                    active.fetch_sub(1, Ordering::AcqRel);
                    return Err("Remote wait service is busy.".into());
                }
                let permit = WaitPermit(active);
                let result = self.result_tx.clone();
                thread::Builder::new()
                    .name("external-mcp-remote-wait".into())
                    .spawn(move || {
                        let _permit = permit;
                        let _ = result.send(dispatch());
                    })
                    .map_err(|_| "Remote wait unavailable.")?;
                self.outstanding += 1;
                Ok(None)
            },
        );
        result
    }

    fn ensure_current(&self) -> Result<(), String> {
        if let Some(credential) = &self.credential {
            let service = self.server.service.upgrade().ok_or("Server stopped.")?;
            service
                .external_mcp_store
                .authenticate_remote(
                    &credential.id,
                    &credential.key,
                    &credential.token,
                    crate::model::now(),
                )?
                .ok_or("Remote grant unavailable.")?;
        }
        Ok(())
    }

    fn drain<S: Read + Write>(
        &mut self,
        session: &mut RemoteSession,
        socket: &mut WebSocket<S>,
    ) -> Result<(), String> {
        while let Ok(response) = self.result_rx.try_recv() {
            self.outstanding = self.outstanding.saturating_sub(1);
            if let Some(response) = response {
                send_json(socket, session.rpc_response(&response)?)?;
            }
        }
        Ok(())
    }
}

impl Drop for Connection<'_> {
    fn drop(&mut self) {
        self.gone.store(true, Ordering::Release);
        if let Some(service) = self.server.service.upgrade() {
            service.external_mcp_wait.notify();
        }
        if let Some(id) = self.pending.as_deref() {
            let _ = self.server.pairings.reject(id);
        }
        if let (Some(credential), Ok(mut state)) = (&self.credential, self.server.status.lock()) {
            if let Some(count) = state.connected.get_mut(&credential.id) {
                *count -= 1;
                if *count == 0 {
                    state.connected.remove(&credential.id);
                }
            }
        }
    }
}

fn rpc_error(request: &Value, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":request["id"],"error":{"code":-32603,"message":message}})
}

enum Frame {
    None,
    Ping,
    Json(Value),
}

fn read_json<S: Read + Write>(socket: &mut WebSocket<S>) -> Result<Frame, String> {
    match socket.read() {
        Ok(Message::Text(text)) => serde_json::from_str(&text)
            .map(Frame::Json)
            .map_err(|_| "Invalid WebSocket frame.".into()),
        Ok(Message::Ping(_)) => {
            socket.flush().map_err(|_| "WebSocket disconnected.")?;
            Ok(Frame::Ping)
        }
        Ok(Message::Pong(_)) => Ok(Frame::None),
        Err(tungstenite::Error::Io(error))
            if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) =>
        {
            Ok(Frame::None)
        }
        _ => Err("WebSocket disconnected.".into()),
    }
}

fn send_json<S: Read + Write>(socket: &mut WebSocket<S>, frame: Value) -> Result<(), String> {
    socket
        .send(Message::Text(frame.to_string().into()))
        .map_err(|_| "WebSocket disconnected.".into())
}

#[cfg(test)]
#[path = "external_mcp_mode_c/tests.rs"]
mod tests;
