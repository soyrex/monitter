//! Owner-verified enrollment and a stdio transport cascade for a saved pairing.
use crate::{
    external_mcp_private_file as private_file,
    external_mcp_remote::{self as remote, RelayClient, RelaySocket, RemoteClient},
    pairing_crypto::PairingIdentity,
    ssh,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{self, BufRead, ErrorKind, Read, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket};

type Error = Box<dyn std::error::Error>;
const TICK: Duration = Duration::from_millis(150);
const HEARTBEAT: Duration = Duration::from_secs(10);
const REPROBE: Duration = Duration::from_secs(15);

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Enrollment {
    client_id: String,
    relay: String,
    room: String,
    server: String,
    identity: PairingIdentity,
    verified: bool,
    #[serde(default)]
    candidates: Candidates,
}

#[derive(Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
struct Candidates {
    direct_ws_urls: Vec<String>,
    ssh_hint: Option<String>,
    ssh_port: Option<u16>,
}

fn client_id() -> Result<String, Error> {
    let id = std::env::var("MONITTER_MCP_CLIENT_ID")
        .map_err(|_| "MONITTER_MCP_CLIENT_ID is required.")?;
    if id.len() > 128
        || id.is_empty()
        || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err("Invalid MCP client ID.".into());
    }
    Ok(id)
}

fn state_path(id: &str) -> Result<PathBuf, Error> {
    if let Some(path) = std::env::var_os("MONITTER_MCP_STATE") {
        let path = PathBuf::from(path);
        if !path.is_absolute() {
            return Err("MONITTER_MCP_STATE must be an absolute path.".into());
        }
        return Ok(path);
    }
    let base = if let Some(path) = std::env::var_os("XDG_CONFIG_HOME").filter(|p| !p.is_empty()) {
        PathBuf::from(path)
    } else {
        PathBuf::from(std::env::var_os("HOME").ok_or("Home directory unavailable.")?)
            .join(".config")
    };
    Ok(base.join("monitter-mcp").join(format!("{id}.json")))
}

pub(super) fn pair(pin: &str, token: &str) -> Result<(), Error> {
    let id = client_id()?;
    let path = state_path(&id)?;
    let relay =
        std::env::var("MONITTER_MCP_RELAY_URL").unwrap_or_else(|_| remote::DEFAULT_RELAY.into());
    let invitation = remote::claim_private_invitation(&relay, pin)?;
    let room = invitation["room"]
        .as_str()
        .ok_or("Pairing room missing.")?
        .to_owned();
    let server = invitation["publicKey"]
        .as_str()
        .ok_or("Pairing key missing.")?
        .to_owned();
    let mut enrollment = match private_file::read::<Enrollment>(&path)? {
        Some(saved) if saved.client_id == id && saved.relay == relay
            && saved.room == room && saved.server == server => saved,
        Some(_) => return Err("Pairing identity changed. Choose a different MONITTER_MCP_STATE after checking with the owner.".into()),
        None => Enrollment {
            client_id: id, relay, room, server, identity: PairingIdentity::generate()?,
            verified: false, candidates: Candidates::default(),
        },
    };
    private_file::write(&path, &enrollment)?;
    let mut relay = Relay::open(&enrollment)?;
    if !enrollment.verified {
        let verification = relay
            .crypto
            .verification()
            .ok_or("Pairing verification unavailable.")?
            .to_owned();
        relay.send(&json!({"type":"pair","clientId":enrollment.client_id}))?;
        let pending = relay.expect("pairing_pending", Duration::from_secs(10))?;
        eprintln!("Monitter verification code: {verification}");
        eprintln!("In Monitter, refresh External MCP settings, compare this code with pairing {}, and approve it.", pending["id"].as_str().unwrap_or(""));
        eprintln!("Enter the six-digit code shown in Monitter after approval:");

        let (confirmation, answer) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let mut line = String::new();
            let value = io::stdin()
                .lock()
                .take(32)
                .read_line(&mut line)
                .map(|_| line);
            let _ = confirmation.send(value);
        });
        let deadline = Instant::now() + Duration::from_secs(115);
        let confirmed = loop {
            if let Ok(value) = answer.try_recv() {
                break value?;
            }
            if Instant::now() >= deadline {
                return Err("Pairing confirmation expired.".into());
            }
            relay.poll()?;
        };
        if confirmed.trim() != verification {
            return Err("Verification codes do not match.".into());
        }
    }
    relay.authenticate(&enrollment.client_id, token)?;
    if !enrollment.verified {
        enrollment.verified = true;
        private_file::write(&path, &enrollment)?;
    }
    if let Ok(frame) = relay.expect("candidates_update", Duration::from_secs(3)) {
        update_candidates(&path, &mut enrollment, &frame)?;
    }
    eprintln!("Paired. Start monitter-mcp --remote with the same client ID and token.");
    Ok(())
}

pub(super) fn initialize(id: &Value, version: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"initialize","params":{
        "protocolVersion":version,"capabilities":{},"clientInfo":{"name":"monitter-mcp","version":"1"}
    }})
}

struct Relay {
    socket: RelaySocket,
    crypto: RelayClient,
    last_ping: Instant,
}

impl Relay {
    fn open(saved: &Enrollment) -> Result<Self, Error> {
        let socket = remote::connect_relay(&saved.relay, &saved.room, "mobile")?;
        remote::relay_tcp(&socket)?.set_read_timeout(Some(TICK))?;
        let mut relay = Self {
            socket,
            crypto: RelayClient::new(saved.identity.clone(), saved.server.clone())?,
            last_ping: Instant::now(),
        };
        send_json(&mut relay.socket, RelayClient::join(&saved.room))?;
        let deadline = Instant::now() + Duration::from_secs(10);
        while relay.crypto.verification().is_none() {
            if Instant::now() >= deadline {
                return Err("Relay peer unavailable.".into());
            }
            relay.poll()?;
        }
        Ok(relay)
    }

    fn authenticate(&mut self, id: &str, token: &str) -> Result<(), Error> {
        self.send(&json!({"type":"auth","clientId":id,"token":token}))?;
        self.expect("authenticated", Duration::from_secs(5))?;
        Ok(())
    }

    fn expect(&mut self, kind: &str, timeout: Duration) -> Result<Value, Error> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if let Some(frame) = self.poll()? {
                if frame["type"] == kind {
                    return Ok(frame);
                }
                return Err("Unexpected relay response.".into());
            }
        }
        Err("Relay response timed out.".into())
    }

    fn send(&mut self, payload: &Value) -> Result<(), Error> {
        send_json(&mut self.socket, self.crypto.seal(payload)?)
    }

    fn poll(&mut self) -> Result<Option<Value>, Error> {
        if self.last_ping.elapsed() >= HEARTBEAT {
            send_json(&mut self.socket, json!({"type":"ping"}))?;
            self.last_ping = Instant::now();
        }
        let Some(frame) = read_json(&mut self.socket)? else {
            return Ok(None);
        };
        let response = self.crypto.on_frame(&frame)?;
        if frame["type"] == "hello" {
            if let Some(response) = response {
                send_json(&mut self.socket, response)?;
            }
            return Ok(None);
        }
        Ok(response)
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        let _ = self.socket.close(None);
    }
}

struct Direct {
    socket: WebSocket<TcpStream>,
    crypto: RemoteClient,
    last_ping: Instant,
}

impl Direct {
    fn open(raw: &str, saved: &Enrollment, token: &str) -> Result<Self, Error> {
        let (endpoint, address) = remote::direct_endpoint(raw)?;
        let stream = TcpStream::connect_timeout(&address, Duration::from_millis(450))?;
        stream.set_read_timeout(Some(Duration::from_secs(1)))?;
        stream.set_write_timeout(Some(Duration::from_secs(1)))?;
        let (mut socket, _) = tungstenite::client::client_with_config(
            endpoint.as_str(),
            stream,
            Some(remote::socket_config()),
        )?;
        let mut crypto = RemoteClient::new(saved.identity.clone(), saved.server.clone())?;
        let commitment = read_json(&mut socket)?.ok_or("Direct server commitment unavailable.")?;
        send_json(&mut socket, crypto.accept_commitment(&commitment)?)?;
        let reveal = read_json(&mut socket)?.ok_or("Direct server reveal unavailable.")?;
        send_json(&mut socket, crypto.accept_reveal(&reveal)?)?;
        send_json(
            &mut socket,
            crypto.seal(&json!({"type":"auth","clientId":saved.client_id,"token":token}))?,
        )?;
        let reply = read_json(&mut socket)?.ok_or("Direct authentication unavailable.")?;
        if crypto.open(&reply)?["type"] != "authenticated" {
            return Err("Direct authentication denied.".into());
        }
        socket.get_ref().set_read_timeout(Some(TICK))?;
        Ok(Self {
            socket,
            crypto,
            last_ping: Instant::now(),
        })
    }

    fn poll(&mut self) -> Result<Option<Value>, Error> {
        if self.last_ping.elapsed() >= HEARTBEAT {
            self.socket.send(Message::Ping(Vec::new().into()))?;
            self.last_ping = Instant::now();
        }
        read_json(&mut self.socket)?
            .map(|frame| self.crypto.open(&frame).map_err(Into::into))
            .transpose()
    }
}

impl Drop for Direct {
    fn drop(&mut self) {
        let _ = self.socket.close(None);
    }
}

enum Route {
    Http {
        client: reqwest::blocking::Client,
        url: url::Url,
        _tunnel: Option<ssh::Tunnel>,
    },
    Direct(Direct),
    Relay(Relay),
}

impl Route {
    fn send(
        &mut self,
        request: &Value,
        token: &str,
        version: Option<&str>,
        result_tx: &mpsc::Sender<(Value, Option<Value>)>,
    ) -> Result<(), Error> {
        let frame = json!({"type":"rpc","request":request});
        match self {
            Self::Relay(relay) => relay.send(&frame),
            Self::Direct(direct) => send_json(&mut direct.socket, direct.crypto.seal(&frame)?),
            Self::Http { client, url, .. } => {
                let client = client.clone();
                let url = url.clone();
                let token = token.to_owned();
                let version = version.map(str::to_owned);
                let bytes = serde_json::to_vec(request)?;
                let id = request.get("id").cloned();
                let tx = result_tx.clone();
                thread::Builder::new()
                    .name("monitter-mcp-http".into())
                    .spawn(move || {
                        let response =
                            super::forward(&client, url, &token, bytes, version.as_deref())
                                .ok()
                                .and_then(|response| {
                                    serde_json::from_slice::<Value>(&response).ok()
                                });
                        if let Some(id) = id {
                            let _ = tx.send((id, response));
                        }
                    })?;
                Ok(())
            }
        }
    }

    fn poll(&mut self) -> Result<Option<Value>, Error> {
        match self {
            Self::Relay(relay) => relay.poll(),
            Self::Direct(direct) => direct.poll(),
            Self::Http { .. } => {
                thread::sleep(TICK);
                Ok(None)
            }
        }
    }
}

struct Selection {
    saved: Enrollment,
    local: Option<url::Url>,
    path: PathBuf,
    token: String,
    ssh: ssh::Policy,
}

impl Selection {
    fn preferred(&self) -> Option<Route> {
        if let Some(url) = &self.local {
            if let Ok(probe) = super::http_builder(Duration::from_secs(1)).build() {
                if super::probe_http(&probe, url, &self.token).is_ok() {
                    if let Ok(client) = super::http_builder(Duration::from_secs(75)).build() {
                        return Some(Route::Http {
                            client,
                            url: url.clone(),
                            _tunnel: None,
                        });
                    }
                }
            }
        }
        let candidates = &self.saved.candidates;
        for url in candidates.direct_ws_urls.iter().take(8) {
            if let Ok(direct) = Direct::open(url, &self.saved, &self.token) {
                return Some(Route::Direct(direct));
            }
        }
        let host = candidates
            .ssh_hint
            .as_deref()
            .filter(|host| self.ssh.permits(host))?;
        let port = candidates
            .ssh_port
            .filter(|port| *port != 0)
            .unwrap_or(19439);
        let (client, tunnel) = ssh::open(host, port, &self.token).ok()?;
        let url = super::endpoint(&format!("http://127.0.0.1:{port}/mcp")).ok()?;
        Some(Route::Http {
            client,
            url,
            _tunnel: Some(tunnel),
        })
    }

    fn open(&mut self) -> Result<Route, Error> {
        if let Some(route) = self.preferred() {
            return Ok(route);
        }
        let mut relay = Relay::open(&self.saved)?;
        relay.authenticate(&self.saved.client_id, &self.token)?;
        if let Ok(frame) = relay.expect("candidates_update", Duration::from_secs(3)) {
            update_candidates(&self.path, &mut self.saved, &frame)?;
            if let Some(route) = self.preferred() {
                return Ok(route);
            }
        }
        Ok(Route::Relay(relay))
    }
}

fn update_candidates(path: &Path, saved: &mut Enrollment, frame: &Value) -> Result<(), Error> {
    let mut candidates: Candidates = serde_json::from_value(frame["candidates"].clone())?;
    candidates
        .direct_ws_urls
        .retain(|url| remote::direct_endpoint(url).is_ok());
    candidates.direct_ws_urls.truncate(16);
    candidates.ssh_hint = candidates.ssh_hint.filter(|host| ssh::valid_host(host));
    if saved.candidates != candidates {
        saved.candidates = candidates;
        private_file::write(path, saved)?;
    }
    Ok(())
}

fn protocol_probe(route: &mut Route, token: &str, version: &str) -> Result<(), Error> {
    if matches!(route, Route::Http { .. }) {
        return Ok(());
    }
    let id = json!("monitter-remote-reconnect");
    let (tx, _) = mpsc::channel();
    route.send(&initialize(&id, version), token, None, &tx)?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Some(frame) = route.poll()? {
            if frame["type"] == "rpc-result" {
                super::verify_initialize(&frame["response"], &id)?;
                return Ok(());
            }
        }
    }
    Err("Remote protocol initialization failed.".into())
}

pub(super) fn run(url: url::Url, token: String, ssh: ssh::Policy) -> Result<(), Error> {
    let id = client_id()?;
    let path = state_path(&id)?;
    let saved: Enrollment =
        private_file::read(&path)?.ok_or("Pair this client with --pin first.")?;
    if !saved.verified || saved.client_id != id {
        return Err("Confirm pairing with --pin first.".into());
    }
    let mut selection = Selection {
        saved,
        path,
        token,
        ssh,
        local: std::env::var_os("MONITTER_MCP_URL").map(|_| url),
    };
    let (input_tx, input_rx) = mpsc::sync_channel(32);
    thread::spawn(move || {
        let mut input = io::stdin().lock();
        loop {
            let mut line = Vec::new();
            let result = read_request(&mut input, &mut line);
            if matches!(result, Ok(None)) {
                break;
            }
            let result = result.map_err(|error| error.to_string());
            let failed = result.is_err();
            if input_tx.send(result).is_err() || failed {
                break;
            }
        }
    });
    let (reply_tx, reply_rx) = mpsc::channel::<(Value, Option<Value>)>();
    let mut output = io::stdout().lock();
    let mut route = None;
    let mut pending = HashMap::<String, (Value, Instant)>::new();
    let mut version = None::<String>;
    let mut initialized = false;
    let mut reprobe = Instant::now();
    let mut eof = false;
    loop {
        while let Ok((id, reply)) = reply_rx.try_recv() {
            if pending.remove(&id.to_string()).is_none() {
                continue;
            }
            let reply = reply
                .filter(|reply| reply.get("id") == Some(&id))
                .unwrap_or_else(|| rpc_error(&id, "External MCP transport failed."));
            if !initialized {
                version = Some(super::verify_initialize(&reply, &id)?);
                initialized = true;
            }
            write_reply(&mut output, &reply)?;
        }
        let now = Instant::now();
        let mut timeout = Vec::new();
        pending.retain(|_, (id, deadline)| {
            if *deadline > now {
                true
            } else {
                timeout.push(id.clone());
                false
            }
        });
        for id in timeout {
            write_reply(
                &mut output,
                &rpc_error(&id, "External MCP request timed out."),
            )?;
        }
        if eof && pending.is_empty() {
            return Ok(());
        }

        if (initialized || pending.is_empty()) && !eof {
            match input_rx.try_recv() {
                Ok(Ok(Some(request))) => {
                    let id = request.get("id").cloned();
                    let is_initialize = request["method"] == "initialize";
                    if !initialized && !is_initialize
                        || is_initialize && (initialized || id.is_none())
                    {
                        return Err("Initialize must be the first request.".into());
                    }
                    if let Some(id) = &id {
                        if pending.len() >= 32 || pending.contains_key(&id.to_string()) {
                            write_reply(
                                &mut output,
                                &rpc_error(id, "Request limit reached or duplicate ID."),
                            )?;
                            continue;
                        }
                    }
                    if route.is_none() {
                        let opened = selection.open().and_then(|mut opened| {
                            if let Some(version) = version.as_deref() {
                                protocol_probe(&mut opened, &selection.token, version)?;
                            }
                            Ok(opened)
                        });
                        match opened {
                            Ok(opened) => route = Some(opened),
                            Err(error) if !initialized => return Err(error),
                            Err(_) => {
                                if let Some(id) = &id {
                                    write_reply(
                                        &mut output,
                                        &rpc_error(id, "External MCP transport unavailable."),
                                    )?;
                                }
                                continue;
                            }
                        }
                    }
                    let sent = route.as_mut().ok_or("Transport unavailable.")?.send(
                        &request,
                        &selection.token,
                        version.as_deref(),
                        &reply_tx,
                    );
                    if sent.is_err() {
                        if !initialized {
                            return Err("Remote initialize failed.".into());
                        }
                        if let Some(id) = &id {
                            write_reply(
                                &mut output,
                                &rpc_error(id, "External MCP transport failed."),
                            )?;
                        }
                        fail_pending(&mut pending, &mut output)?;
                        route = None;
                    } else if let Some(id) = id {
                        pending.insert(
                            id.to_string(),
                            (id, Instant::now() + Duration::from_secs(75)),
                        );
                    }
                }
                Ok(Err(error)) => return Err(error.into()),
                Ok(Ok(None)) | Err(mpsc::TryRecvError::Disconnected) => eof = true,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let Some(current) = route.as_mut() else {
            thread::sleep(TICK);
            continue;
        };
        match current.poll() {
            Ok(Some(frame)) if frame["type"] == "candidates_update" => {
                update_candidates(&selection.path, &mut selection.saved, &frame)?;
                reprobe = Instant::now() - REPROBE;
            }
            Ok(Some(frame)) if frame["type"] == "rpc-result" => {
                let response = &frame["response"];
                if let Some(id) = response.get("id") {
                    if pending.remove(&id.to_string()).is_some() {
                        if !initialized {
                            version = Some(super::verify_initialize(response, id)?);
                            initialized = true;
                        }
                        write_reply(&mut output, response)?;
                    }
                }
            }
            Err(_) => {
                if !initialized {
                    return Err("Remote initialize disconnected.".into());
                }
                // No blind replay of a request whose outcome was lost.
                fail_pending(&mut pending, &mut output)?;
                route = None;
            }
            _ => {}
        }
        if matches!(route, Some(Route::Relay(_)))
            && pending.is_empty()
            && initialized
            && reprobe.elapsed() >= REPROBE
        {
            reprobe = Instant::now();
            if let Some(mut preferred) = selection.preferred() {
                if protocol_probe(
                    &mut preferred,
                    &selection.token,
                    version.as_deref().unwrap_or("2025-06-18"),
                )
                .is_ok()
                {
                    route = Some(preferred);
                }
            }
        }
    }
}

fn fail_pending(
    pending: &mut HashMap<String, (Value, Instant)>,
    output: &mut impl Write,
) -> io::Result<()> {
    for (_, (id, _)) in pending.drain() {
        write_reply(
            output,
            &rpc_error(
                &id,
                "External MCP disconnected. Request outcome is unknown.",
            ),
        )?;
    }
    Ok(())
}

fn rpc_error(id: &Value, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32603,"message":message}})
}

fn write_reply(output: &mut impl Write, reply: &Value) -> io::Result<()> {
    serde_json::to_writer(&mut *output, reply)?;
    output.write_all(b"\n")?;
    output.flush()
}

fn read_request(input: &mut impl BufRead, line: &mut Vec<u8>) -> Result<Option<Value>, Error> {
    let count = input
        .take((super::MAX_REQUEST + 2) as u64)
        .read_until(b'\n', line)?;
    if count == 0 {
        return Ok(None);
    }
    if line.len() > super::MAX_REQUEST || !line.ends_with(b"\n") {
        return Err("Stdio request exceeds limit or lacks newline.".into());
    }
    Ok(Some(serde_json::from_slice(line)?))
}

fn read_json<S: Read + Write>(socket: &mut WebSocket<S>) -> Result<Option<Value>, Error> {
    match socket.read() {
        Ok(Message::Text(text)) => Ok(Some(serde_json::from_str(&text)?)),
        Ok(Message::Ping(_)) => {
            socket.flush()?;
            Ok(None)
        }
        Ok(Message::Pong(_)) => Ok(None),
        Err(tungstenite::Error::Io(error))
            if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) =>
        {
            Ok(None)
        }
        _ => Err("WebSocket disconnected.".into()),
    }
}

fn send_json<S: Read + Write>(socket: &mut WebSocket<S>, frame: Value) -> Result<(), Error> {
    socket.send(Message::Text(frame.to_string().into()))?;
    Ok(())
}
