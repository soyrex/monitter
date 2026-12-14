//! The publisher dials only the operator-configured primary endpoint. Custom
//! domains are routing metadata, never credential recipients or proxy targets.
use super::{snapshot, Address, Revision, Site};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    fs,
    io::ErrorKind,
    net::{Shutdown, TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tungstenite::{client::IntoClientRequest, protocol::WebSocketConfig, Message};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Config {
    pub host: String,
    pub token: String,
    pub secure: bool,
}
impl Config {
    pub fn disabled() -> Self {
        Self {
            host: "s.monitter.com".into(),
            token: String::new(),
            secure: true,
        }
    }

    pub fn load(root: &Path) -> Result<Self, String> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Settings {
            #[serde(default = "default_url")]
            relay: String,
            token: String,
        }
        fn default_url() -> String {
            "https://s.monitter.com".into()
        }
        let path = root.join("relay.json");
        let file = match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::disabled()),
            Ok(meta) if meta.is_file() && meta.len() < 4096 => meta,
            _ => return Err("Expected a small private sites/relay.json file.".into()),
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if file.permissions().mode() & 0o077 != 0 {
                return Err("Protect sites/relay.json with chmod 600.".into());
            }
        }
        let Settings { relay, token } =
            serde_json::from_slice(&fs::read(path).map_err(|_| "Cannot read sites/relay.json.")?)
                .map_err(|_| "Invalid sites/relay.json. Supply a relay origin and token.")?;
        let url = url::Url::parse(&relay).map_err(|_| "Invalid Sites relay origin.")?;
        let secure = url.scheme() == "https";
        if (!secure && !(url.scheme() == "http" && url.host_str() == Some("127.0.0.1")))
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.path() != "/"
            || token.len() < 16
            || token.len() > 512
            || !token.bytes().all(|c| c.is_ascii_graphic())
        {
            return Err(
                "Use an HTTPS relay origin and a private token (16–512 ASCII characters).".into(),
            );
        }
        let host = url[url::Position::BeforeHost..url::Position::AfterPort].to_owned();
        Ok(Self {
            host,
            token,
            secure,
        })
    }
    pub fn configured(&self) -> bool {
        !self.token.is_empty()
    }
    pub fn public_scheme(&self, hostname: &str) -> &'static str {
        if self.secure || hostname != self.host {
            "https"
        } else {
            "http"
        }
    }
}

#[derive(Default)]
struct Connection {
    stopped: AtomicBool,
    socket: Mutex<Option<TcpStream>>,
    status: Mutex<String>,
}
impl Connection {
    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
    fn set(&self, msg: &str) {
        if let Ok(mut status) = self.status.lock() {
            *status = msg.into()
        }
    }
}

pub(super) struct Publisher {
    conn: Arc<Connection>,
    revision: String,
    address: Address,
    config: Config,
}

impl Publisher {
    pub fn matches(&self, site: &Site, config: &Config) -> bool {
        site.live.as_ref().is_some_and(|r| r.id == self.revision)
            && self.address == site.address
            && config == &self.config
    }
    pub fn status(&self) -> String {
        self.conn
            .status
            .lock()
            .map(|s| s.clone())
            .unwrap_or_else(|_| "Disconnected".into())
    }
    pub fn start(
        dir: PathBuf,
        rev: Revision,
        address: Address,
        config: Config,
        key: String,
    ) -> Self {
        let conn = Arc::new(Connection::default());
        conn.set("Connecting");
        let publisher = Self {
            conn: conn.clone(),
            revision: rev.id.clone(),
            address: address.clone(),
            config: config.clone(),
        };
        let result = thread::Builder::new()
            .name("sites-publisher".into())
            .spawn(move || {
                let mut retries = 0;
                while !conn.stopped() && !address.expired() {
                    let result = serve(&conn, &config, &address, &key, &dir, &rev, &mut retries);
                    if let Ok(mut socket) = conn.socket.lock() {
                        socket.take();
                    }
                    if let Err(msg) = result {
                        conn.set(msg)
                    }
                    if conn.stopped() || address.expired() {
                        break;
                    }
                    retries = (retries + 1).min(6);
                    for _ in 0..(1 << retries) * 4 {
                        if conn.stopped() || address.expired() {
                            break;
                        }
                        thread::sleep(Duration::from_millis(250));
                    }
                }
            });
        if result.is_err() {
            publisher.conn.set("Cannot start publisher");
        }
        publisher
    }
}
impl Drop for Publisher {
    fn drop(&mut self) {
        self.conn.stopped.store(true, Ordering::Release);
        if let Ok(mut slot) = self.conn.socket.lock() {
            if let Some(s) = slot.take() {
                let _ = s.shutdown(Shutdown::Both);
            }
        }
    }
}

fn file_response(dir: &Path, rev: &Revision, id: &str, path: &str) -> Value {
    if let Some(file) = rev.files.iter().find(|f| f.path == path) {
        if let Ok(data) = snapshot::read(dir, file) {
            return json!({"type":"file","status":200,"id":id,"data":STANDARD.encode(data),"mime":file.mime});
        }
    }
    json!({"type":"file","status":404,"id":id})
}

fn serve(
    conn: &Connection,
    config: &Config,
    address: &Address,
    key: &str,
    dir: &Path,
    rev: &Revision,
    retries: &mut usize,
) -> Result<(), &'static str> {
    const OFFLINE: &str = "Relay offline · retrying";
    const INVALID: &str = "Invalid relay response";
    let scheme = if config.secure { "wss" } else { "ws" };
    let url = url::Url::parse(&format!(
        "{scheme}://{}/_sites/{}",
        config.host, address.slug
    ))
    .map_err(|_| INVALID)?;
    let mut request = url.as_str().into_client_request().map_err(|_| INVALID)?;
    let headers = request.headers_mut();
    for (name, value) in [
        ("authorization", format!("Bearer {}", config.token)),
        ("x-site-key", key.into()),
        ("x-site-expires", address.expires_at.to_string()),
    ] {
        headers.insert(name, value.parse().map_err(|_| INVALID)?);
    }
    if address.hostname != config.host {
        headers.insert(
            "x-site-host",
            address.hostname.parse().map_err(|_| INVALID)?,
        );
    }
    if !address.verifier.is_empty() {
        headers.insert(
            "x-site-password",
            address.verifier.parse().map_err(|_| INVALID)?,
        );
    }
    let addrs = (
        url.host_str().ok_or(INVALID)?,
        url.port_or_known_default().ok_or(INVALID)?,
    )
        .to_socket_addrs()
        .map_err(|_| OFFLINE)?;
    let mut opened = None;
    for addr in addrs.take(6) {
        if conn.stopped() {
            return Ok(());
        }
        if let Ok(s) = TcpStream::connect_timeout(&addr, Duration::from_secs(5)) {
            opened = Some(s);
            break;
        }
    }
    let stream = opened.ok_or(OFFLINE)?;
    stream
        .set_read_timeout(Some(Duration::from_secs(8)))
        .map_err(|_| OFFLINE)?;
    stream
        .set_write_timeout(Some(Duration::from_secs(8)))
        .map_err(|_| OFFLINE)?;
    {
        let mut slot = conn.socket.lock().map_err(|_| OFFLINE)?;
        if conn.stopped() || address.expired() {
            return Ok(());
        }
        *slot = Some(stream.try_clone().map_err(|_| OFFLINE)?);
    }
    let _ = rustls::crypto::ring::default_provider().install_default();
    let limits = WebSocketConfig::default()
        .max_message_size(Some(8192))
        .max_frame_size(Some(8192));
    // No HTTP redirects. Replaying a handshake elsewhere would leak credentials.
    let (mut socket, _) = tungstenite::client_tls_with_config(request, stream, Some(limits), None)
        .map_err(|error| match error {
            tungstenite::HandshakeError::Failure(tungstenite::Error::Http(response)) => {
                match response.status().as_u16() {
                    401 => "Relay token rejected",
                    403 => "Address belongs to another publisher",
                    404 => "Register this hostname with the relay",
                    _ => OFFLINE,
                }
            }
            _ => OFFLINE,
        })?;
    if let Some(s) = conn.socket.lock().map_err(|_| OFFLINE)?.as_ref() {
        s.set_read_timeout(Some(Duration::from_secs(1)))
            .map_err(|_| OFFLINE)?;
    }
    let mut ready = false;
    let mut last_pong = Instant::now();
    let mut last_ping = Instant::now();
    while !conn.stopped() && !address.expired() {
        if last_pong.elapsed() > Duration::from_secs(if ready { 42 } else { 10 }) {
            return Err(OFFLINE);
        }
        if last_ping.elapsed() >= Duration::from_secs(15) {
            socket
                .send(Message::text(r#"{"type":"ping"}"#))
                .map_err(|_| OFFLINE)?;
            last_ping = Instant::now();
        }
        let message = match socket.read() {
            Ok(Message::Text(text)) => text,
            Ok(Message::Close(_)) => return Err(OFFLINE),
            Ok(Message::Ping(_) | Message::Pong(_)) => continue,
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) =>
            {
                continue
            }
            _ => return Err(OFFLINE),
        };
        let frame: Value = serde_json::from_str(&message).map_err(|_| INVALID)?;
        match frame["type"].as_str() {
            Some("ready") if !ready => {
                ready = true;
                *retries = 0;
                conn.set("Published");
                last_pong = Instant::now();
            }
            Some("pong") if ready => last_pong = Instant::now(),
            Some("get") if ready => {
                let request_id = frame["id"]
                    .as_str()
                    .filter(|s| s.len() <= 128)
                    .ok_or(INVALID)?;
                let path = frame["path"]
                    .as_str()
                    .filter(|s| s.len() <= 1024)
                    .ok_or(INVALID)?;
                if conn.stopped() || address.expired() {
                    break;
                }
                let reply = file_response(dir, rev, request_id, path);
                if conn.stopped() || address.expired() {
                    break;
                }
                socket
                    .send(Message::text(reply.to_string()))
                    .map_err(|_| OFFLINE)?;
            }
            _ => return Err(INVALID),
        }
    }
    let _ = socket.close(None);
    Ok(())
}
