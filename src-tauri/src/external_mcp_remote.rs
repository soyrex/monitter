//! Network admission for the opt-in external MCP direct transport.
//! This filter is not authentication: every admitted peer must still complete
//! the pinned encrypted handshake and present a valid scoped grant.
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Accept only the address classes specified for direct MCP connections.
/// IPv4-mapped IPv6 is evaluated as IPv4 to prevent bypassing the filter.
pub(crate) fn allowed_direct_peer(ip: IpAddr) -> bool {
    fn v4(ip: Ipv4Addr) -> bool {
        let octets = ip.octets();
        ip.is_private() || ip.is_loopback()
            || (octets[0] == 100 && (64..=127).contains(&octets[1]))
    }
    match ip {
        IpAddr::V4(ip) => v4(ip),
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(ip) => v4(ip),
            None => ip == Ipv6Addr::LOCALHOST || (ip.segments()[0] & 0xfe00) == 0xfc00,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn admits_only_specified_network_classes() {
        for ip in ["127.0.0.1", "10.1.2.3", "172.16.0.1", "172.31.255.255", "192.168.1.1", "100.64.0.0", "100.127.255.255", "::1", "fc00::1", "fdff::1", "::ffff:10.1.2.3"] {
            assert!(allowed_direct_peer(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["0.0.0.0", "8.8.8.8", "172.15.255.255", "172.32.0.0", "100.63.255.255", "100.128.0.0", "169.254.1.1", "::", "fe80::1", "2001:4860::1", "::ffff:8.8.8.8"] {
            assert!(!allowed_direct_peer(ip.parse().unwrap()), "{ip}");
        }
    }
}

// Transport-independent encrypted RPC session. The socket owner is responsible
// for source admission, frame limits, timeouts and closing on any error.
// `authenticate` must bind the proof to BOTH the pinned key and scoped grant;
// `dispatch` must recheck current grant status and scope on every invocation.
use crate::pairing_crypto::{CryptoSession, PairingIdentity};
use serde_json::{json, Value};

const MAX_RPC_BYTES: usize = 1024 * 1024;
const MAX_REQUEST_BYTES: usize = 256 * 1024;
const MAX_FRAME_BYTES: usize = 2 * 1024 * 1024;

pub(crate) const DEFAULT_RELAY: &str = "wss://monitter-opaque-relay.soyrex.workers.dev/relay";

pub(crate) fn socket_config() -> tungstenite::protocol::WebSocketConfig {
    tungstenite::protocol::WebSocketConfig::default()
        .max_message_size(Some(MAX_FRAME_BYTES))
        .max_frame_size(Some(MAX_FRAME_BYTES))
}

pub(crate) fn direct_endpoint(raw: &str) -> Result<(url::Url, std::net::SocketAddr), String> {
    use std::net::{IpAddr, SocketAddr};
    let url = url::Url::parse(raw).map_err(|_| "Invalid direct URL.")?;
    let ip = match url.host() {
        Some(url::Host::Ipv4(ip)) => IpAddr::V4(ip),
        Some(url::Host::Ipv6(ip)) => IpAddr::V6(ip),
        _ => return Err("Direct URL requires a literal IP address.".into()),
    };
    if url.scheme() != "ws" || !allowed_direct_peer(ip) || !clean_url(&url, "/mcp/direct") {
        return Err("Invalid direct URL.".into());
    }
    let address = SocketAddr::new(ip, url.port().ok_or("Direct port required.")?);
    Ok((url, address))
}

fn clean_url(url: &url::Url, path: &str) -> bool {
    url.path() == path && url.query().is_none() && url.fragment().is_none()
        && url.username().is_empty() && url.password().is_none()
}

fn relay_endpoint(raw: &str) -> Result<url::Url, String> {
    let url = url::Url::parse(raw).map_err(|_| "Invalid relay URL.")?;
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if !clean_url(&url, "/relay") || !(url.scheme() == "wss" || url.scheme() == "ws" && local) {
        return Err("Invalid relay URL.".into());
    }
    Ok(url)
}

pub(crate) type RelaySocket = tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<std::net::TcpStream>>;

pub(crate) fn connect_relay(raw: &str, room: &str, role: &str) -> Result<RelaySocket, String> {
    use std::{net::{TcpStream, ToSocketAddrs}, time::{Duration, Instant}};
    let mut url = relay_endpoint(raw)?;
    url.query_pairs_mut().append_pair("room", room).append_pair("role", role);
    let host = url.host_str().ok_or("Invalid relay host.")?.trim_matches(['[', ']']);
    let port = url.port_or_known_default().ok_or("Invalid relay port.")?;
    let deadline = Instant::now() + Duration::from_secs(5);
    let resolved = (host, port).to_socket_addrs().map_err(|_| "Relay lookup failed.")?;
    let stream = resolved.take(8).find_map(|address| {
        let remaining = deadline.checked_duration_since(Instant::now())?;
        TcpStream::connect_timeout(&address, remaining).ok()
    }).ok_or("Relay connection failed.")?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).map_err(|_| "Relay socket unavailable.")?;
    stream.set_write_timeout(Some(Duration::from_secs(5))).map_err(|_| "Relay socket unavailable.")?;
    let _ = rustls::crypto::ring::default_provider().install_default();
    tungstenite::client_tls_with_config(url.as_str(), stream, Some(socket_config()), None)
        .map(|(socket, _)| socket).map_err(|_| "Relay handshake failed.".into())
}

pub(crate) fn relay_tcp(socket: &RelaySocket) -> Result<&std::net::TcpStream, String> {
    match socket.get_ref() {
        tungstenite::stream::MaybeTlsStream::Plain(stream) => Ok(stream),
        tungstenite::stream::MaybeTlsStream::Rustls(stream) => Ok(&stream.sock),
        _ => Err("Unsupported relay TLS backend.".into()),
    }
}

pub(crate) struct RemoteSession {
    crypto: CryptoSession,
    grant: Option<String>,
    failed: bool,
    pairing_id: Option<String>,
}

impl RemoteSession {
    pub(crate) fn new(identity: &PairingIdentity) -> Result<Self, String> {
        Ok(Self { crypto: CryptoSession::new(identity)?, grant: None, failed: false, pairing_id: None })
    }
    pub(crate) fn hello(&mut self) -> Result<Value, String> { self.crypto.hello() }
    pub(crate) fn peer_public_key(&self) -> Option<&str> { self.crypto.peer_public_key() }
    pub(crate) fn verification(&self) -> Option<&str> { self.crypto.verification() }
    pub(crate) fn authenticated(&self) -> bool { self.grant.is_some() }

    pub(crate) fn rpc_response(&mut self, response: &Value) -> Result<Value, String> {
        if self.failed || self.grant.is_none() { return Err("Authentication required.".into()); }
        if serde_json::to_vec(response).map_err(|_| "Invalid JSON.")?.len() > MAX_RPC_BYTES {
            return self.crypto.encrypt(&json!({"type":"rpc-result","response":{
                "jsonrpc":"2.0","id":response["id"],"error":{"code":-32603,"message":"Response exceeds limit"}
            }}));
        }
        self.crypto.encrypt(&json!({"type":"rpc-result","response":response}))
    }

    /// Candidate hints must only be emitted after pinned grant authentication.
    pub(crate) fn candidates_update(&mut self, candidates: &Value) -> Result<Value, String> {
        if self.failed || self.grant.is_none() { return Err("Authentication required.".into()); }
        if !candidates.is_object() || serde_json::to_vec(candidates).map_err(|_| "Invalid candidates.")?.len() > 8192 {
            return Err("Invalid candidates.".into());
        }
        self.crypto.encrypt(&json!({"type":"candidates_update","candidates":candidates}))
    }

    /// The first encrypted frame must be an auth proof. Never return its contents.
    /// Any error poisons the session so an invalid request cannot be retried.
    pub(crate) fn receive<A, D>(&mut self, frame: &Value, authenticate: &mut A, dispatch: &mut D) -> Result<Option<Value>, String>
    where A: FnMut(&str, &str, &str) -> Result<String, String> + ?Sized,
          D: FnMut(&str, &Value) -> Result<Option<Value>, String> + ?Sized,
    {
        if self.failed { return Err("Remote session closed.".into()); }
        let result = self.receive_inner(frame, authenticate, dispatch);
        if result.is_err() { self.failed = true; self.grant = None; }
        result
    }
    fn receive_inner<A, D>(&mut self, frame: &Value, authenticate: &mut A, dispatch: &mut D) -> Result<Option<Value>, String>
    where A: FnMut(&str, &str, &str) -> Result<String, String> + ?Sized,
          D: FnMut(&str, &Value) -> Result<Option<Value>, String> + ?Sized,
    {
        if frame.get("type").and_then(Value::as_str) == Some("hello") {
            if self.grant.is_some() { return Err("Unexpected handshake.".into()); }
            return self.crypto.receive_hello(frame);
        }
        let payload = self.crypto.decrypt(frame)?;
        if self.grant.is_none() {
            if serde_json::to_vec(&payload).map_err(|_| "Invalid JSON.")?.len() > 2048 {
                return Err("Remote proof too large.".into());
            }
            let key = self.crypto.peer_public_key().ok_or("Handshake required.")?;
            let id = payload.get("clientId").and_then(Value::as_str).filter(|v| !v.is_empty() && v.len() <= 128).ok_or("Invalid grant.")?;
            if payload["type"] == "pair" && self.pairing_id.is_none() {
                let pending_id = authenticate(key, id, "")?;
                self.pairing_id = Some(id.to_owned());
                return self.crypto.encrypt(&json!({"type":"pairing_pending","id":pending_id})).map(Some);
            }
            if payload["type"] != "auth" || self.pairing_id.as_deref().is_some_and(|paired| paired != id) {
                return Err("Authentication required.".into());
            }
            let token = payload.get("token").and_then(Value::as_str).filter(|v| v.starts_with("mnt_ext_") && v.len() <= 512).ok_or("Invalid proof.")?;
            self.grant = Some(authenticate(key, id, token)?);
            return self.crypto.encrypt(&json!({"type":"authenticated"})).map(Some);
        }
        if payload.get("type").and_then(Value::as_str) != Some("rpc") { return Err("Invalid remote frame.".into()); }
        let request = payload.get("request").ok_or("Missing RPC request.")?;
        if serde_json::to_vec(request).map_err(|_| "Invalid JSON.")?.len() > MAX_REQUEST_BYTES {
            return Err("Remote request too large.".into());
        }
        let Some(response) = dispatch(self.grant.as_deref().ok_or("Authentication required.")?, request)? else { return Ok(None); };
        self.rpc_response(&response).map(Some)
    }
}

#[cfg(test)]
mod encrypted_tests {
    use super::*;
    use crate::pairing_crypto::{base64url_to_bytes, bytes_to_base64url, pairing_commitment, random_bytes, SecureChannel};

    fn paired() -> (RemoteSession, SecureChannel, String) {
        let server_identity = PairingIdentity::generate().unwrap();
        let client_identity = PairingIdentity::generate().unwrap();
        let client_public = client_identity.public_key_bytes();
        let client_key = client_identity.public_key().unwrap();
        let client_nonce: [u8;16] = random_bytes().unwrap();
        let mut server = RemoteSession::new(&server_identity).unwrap();
        let server_commit = server.hello().unwrap();
        let mut deny = |_: &str, _: &str, _: &str| -> Result<String, String> { Err("denied".into()) };
        let mut no_dispatch = |_: &str, _: &Value| -> Result<Option<Value>, String> { panic!("unexpected dispatch") };
        let client_commit = json!({"type":"hello","phase":"commit","nonce":bytes_to_base64url(&pairing_commitment("mobile", &client_public, &client_nonce).unwrap())});
        let reveal = server.receive(&client_commit, &mut deny, &mut no_dispatch).unwrap().unwrap();
        let server_nonce = base64url_to_bytes(reveal["nonce"].as_str().unwrap()).unwrap();
        let server_public = base64url_to_bytes(reveal["publicKey"].as_str().unwrap()).unwrap();
        assert_eq!(server_commit["nonce"], bytes_to_base64url(&pairing_commitment("desktop", &server_public, &server_nonce).unwrap()));
        let client_reveal = json!({"type":"hello","phase":"reveal","nonce":bytes_to_base64url(&client_nonce),"publicKey":client_key});
        assert!(server.receive(&client_reveal, &mut deny, &mut no_dispatch).unwrap().is_none());
        let mut secret = client_identity.derive_secret(&server_public).unwrap();
        let channel = SecureChannel::new(&secret, &server_nonce, &client_nonce, false, 2).unwrap();
        secret.fill(0);
        (server, channel, client_key)
    }

    #[test]
    fn authenticates_pinned_key_and_exchanges_encrypted_rpc() {
        let (mut server, mut client, key) = paired();
        let mut authenticate = |actual: &str, id: &str, token: &str| {
            assert_eq!((actual,id,token), (key.as_str(), "grant", "mnt_ext_fixture"));
            Ok("grant".to_string())
        };
        let mut dispatch = |grant: &str, request: &Value| { assert_eq!(grant,"grant"); Ok(Some(request.clone())) };
        let auth = client.seal(&json!({"type":"auth","clientId":"grant","token":"mnt_ext_fixture"})).unwrap();
        let reply = server.receive(&auth, &mut authenticate, &mut dispatch).unwrap().unwrap();
        assert_eq!(client.open(&reply).unwrap()["type"], "authenticated");
        let update = server.candidates_update(&json!({"sshHint":"example-private-host"})).unwrap();
        assert!(!update.to_string().contains("example-private-host"));
        assert_eq!(client.open(&update).unwrap()["candidates"]["sshHint"], "example-private-host");
        let request = client.seal(&json!({"type":"rpc","request":{"jsonrpc":"2.0","id":1,"method":"ping"}})).unwrap();
        let reply = server.receive(&request, &mut authenticate, &mut dispatch).unwrap().unwrap();
        assert_eq!(client.open(&reply).unwrap()["response"]["method"], "ping");
        let notification = client.seal(&json!({"type":"rpc","request":{"method":"notifications/initialized"}})).unwrap();
        let mut no_response = |_: &str, _: &Value| Ok(None);
        assert!(server.receive(&notification, &mut authenticate, &mut no_response).unwrap().is_none());
        assert!(server.receive(&request, &mut authenticate, &mut dispatch).is_err());
        assert!(server.receive(&request, &mut authenticate, &mut dispatch).is_err());
    }

    #[test]
    fn rejected_grant_poisoned_session() {
        let (mut server, mut client, _) = paired();
        let frame = client.seal(&json!({"type":"auth","clientId":"grant","token":"mnt_ext_fixture"})).unwrap();
        let mut auth = |_: &str, _: &str, _: &str| -> Result<String, String> { Err("denied".into()) };
        let mut dispatch = |_: &str, _: &Value| -> Result<Option<Value>, String> { panic!("unexpected dispatch") };
        assert!(server.receive(&frame, &mut auth, &mut dispatch).is_err());
        assert!(server.receive(&frame, &mut auth, &mut dispatch).is_err());
    }
    #[test]
    fn refuses_rpc_before_authentication() {
        let (mut server, mut client, _) = paired();
        let frame = client.seal(&json!({"type":"rpc","request":{}})).unwrap();
        let mut auth = |_: &str, _: &str, _: &str| -> Result<String, String> { panic!("unexpected auth") };
        let mut dispatch = |_: &str, _: &Value| -> Result<Option<Value>, String> { panic!("unexpected dispatch") };
        assert!(server.receive(&frame, &mut auth, &mut dispatch).is_err());
    }
}

/// Serve a single already-accepted direct connection. The caller owns listener
/// opt-in, concurrency limits, shutdown, grant validation and audit accounting.
/// No network bind or outbound connection occurs here.
pub(crate) fn serve_direct<A, D>(stream: std::net::TcpStream, identity: &PairingIdentity, authenticate: A, dispatch: D) -> Result<(), String>
where A: FnMut(&str, &str, &str) -> Result<String, String>,
      D: FnMut(&str, &Value) -> Result<Option<Value>, String>,
{
    serve_direct_with_observer(stream, identity, |_| Ok(()), authenticate, dispatch)
}
/// Observer runs before every message. Once the handshake completes it can
/// retain peer evidence for a pairing auth callback without trusting payloads.
pub(crate) fn serve_direct_with_observer<O, A, D>(stream: std::net::TcpStream, identity: &PairingIdentity, mut observe: O, mut authenticate: A, mut dispatch: D) -> Result<(), String>
where O: FnMut(&RemoteSession) -> Result<(), String>,
      A: FnMut(&str, &str, &str) -> Result<String, String>,
      D: FnMut(&str, &Value) -> Result<Option<Value>, String>,
{
    use std::time::Duration;
    use tungstenite::Message;
    let mut socket = accept_direct(stream)?;
    let mut session = RemoteSession::new(identity)?;
    let handshake_deadline = std::time::Instant::now() + Duration::from_secs(10);
    socket.send(Message::Text(session.hello()?.to_string().into())).map_err(|_| "Connection closed.")?;
    loop {
        if session.grant.is_none() {
            let remaining = handshake_deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() { return Err("Handshake deadline expired.".into()); }
            socket.get_mut().set_read_timeout(Some(remaining)).map_err(|e| e.to_string())?;
        } else {
            socket.get_mut().set_read_timeout(Some(Duration::from_secs(60))).map_err(|e| e.to_string())?;
        }
        match socket.read() {
            Ok(Message::Text(text)) => {
                let frame: Value = serde_json::from_str(&text).map_err(|_| "Invalid frame.")?;
                observe(&session)?;
                let reply = session.receive(&frame, &mut authenticate, &mut dispatch)?;
                observe(&session)?;
                if let Some(reply) = reply {
                    socket.send(Message::Text(reply.to_string().into())).map_err(|_| "Connection closed.")?;
                }
            }
            Ok(Message::Ping(_)) | Ok(Message::Pong(_)) => {}
            Ok(Message::Close(_)) => { let _ = socket.close(None); return Ok(()); },
            _ => return Err("Connection closed or invalid frame.".into()),
        }
    }
}

pub(crate) fn accept_direct(stream: std::net::TcpStream) -> Result<tungstenite::WebSocket<std::net::TcpStream>, String> {
    use std::time::Duration;
    let peer = stream.peer_addr().map_err(|_| "Peer unavailable.")?;
    if !allowed_direct_peer(peer.ip()) { return Err("Direct peer address rejected.".into()); }
    stream.set_read_timeout(Some(Duration::from_secs(10))).map_err(|e| e.to_string())?;
    stream.set_write_timeout(Some(Duration::from_secs(10))).map_err(|e| e.to_string())?;
    let callback = |request: &tungstenite::handshake::server::Request, response: tungstenite::handshake::server::Response| {
        if request.uri().path() != "/mcp/direct" || request.uri().query().is_some() || request.headers().contains_key("origin") {
            return Err(tungstenite::http::Response::builder().status(403).body(Some("Forbidden".into())).unwrap());
        }
        Ok(response)
    };
    tungstenite::accept_hdr_with_config(stream, callback, Some(socket_config())).map_err(|_| "WebSocket handshake failed.".into())
}

/// Client counterpart to CryptoSession's existing desktop-role handshake.
/// A pinned server public key is mandatory before any credentials are sent.
pub(crate) struct RemoteClient {
    identity: PairingIdentity,
    expected_server: String,
    nonce: [u8; 16],
    peer_commitment: Option<Vec<u8>>,
    channel: Option<crate::pairing_crypto::SecureChannel>,
    verification: Option<String>,
    failed: bool,
}
impl RemoteClient {
    pub(crate) fn new(identity: PairingIdentity, expected_server: String) -> Result<Self, String> {
        if expected_server.is_empty() || expected_server.len() > 128 { return Err("Pinned server identity required.".into()); }
        Ok(Self { identity, expected_server, nonce: crate::pairing_crypto::random_bytes()?, peer_commitment: None, channel: None, verification: None, failed: false })
    }
    pub(crate) fn verification(&self) -> Option<&str> { self.verification.as_deref() }
    pub(crate) fn accept_commitment(&mut self, frame: &Value) -> Result<Value, String> {
        use crate::pairing_crypto::{base64url_to_bytes, bytes_to_base64url, pairing_commitment};
        if self.failed || self.peer_commitment.is_some() || frame["type"] != "hello" || frame["phase"] != "commit" { self.failed = true; return Err("Unexpected server commitment.".into()); }
        let encoded = frame["nonce"].as_str().filter(|v| v.len() <= 64).ok_or("Invalid commitment.")?;
        let commitment = base64url_to_bytes(encoded)?;
        if commitment.len() != 32 { self.failed = true; return Err("Invalid commitment.".into()); }
        self.peer_commitment = Some(commitment);
        Ok(json!({"type":"hello","phase":"commit","nonce":bytes_to_base64url(&pairing_commitment("mobile", &self.identity.public_key_bytes(), &self.nonce)?)}))
    }
    pub(crate) fn accept_reveal(&mut self, frame: &Value) -> Result<Value, String> {
        let result = self.accept_reveal_inner(frame);
        if result.is_err() { self.failed = true; self.channel = None; }
        result
    }
    fn accept_reveal_inner(&mut self, frame: &Value) -> Result<Value, String> {
        use crate::pairing_crypto::{base64url_to_bytes, bytes_to_base64url, pairing_commitment, SecureChannel};
        if self.failed || self.channel.is_some() || frame["type"] != "hello" || frame["phase"] != "reveal" { return Err("Unexpected server reveal.".into()); }
        let public = frame["publicKey"].as_str().filter(|v| *v == self.expected_server).ok_or("Server identity does not match pin.")?;
        let public_bytes = base64url_to_bytes(public)?;
        let nonce = base64url_to_bytes(frame["nonce"].as_str().filter(|v| v.len() <= 64).ok_or("Invalid nonce.")?)?;
        let commitment = self.peer_commitment.take().ok_or("Missing commitment.")?;
        if nonce.len() != 16 || pairing_commitment("desktop", &public_bytes, &nonce)?.as_slice() != commitment.as_slice() { return Err("Server commitment mismatch.".into()); }
        let mut secret = self.identity.derive_secret(&public_bytes)?;
        let verification = crate::pairing_crypto::verification_code(&public_bytes, &self.identity.public_key_bytes(), &nonce, &self.nonce, &secret);
        let channel = SecureChannel::new(&secret, &nonce, &self.nonce, false, 2);
        secret.fill(0);
        self.verification = Some(verification?);
        self.channel = Some(channel?);
        Ok(json!({"type":"hello","phase":"reveal","nonce":bytes_to_base64url(&self.nonce),"publicKey":self.identity.public_key()?}))
    }
    pub(crate) fn seal(&mut self, payload: &Value) -> Result<Value, String> {
        if self.failed { return Err("Remote session closed.".into()); }
        if serde_json::to_vec(payload).map_err(|_| "Invalid JSON.")?.len() > MAX_RPC_BYTES { return Err("Remote frame too large.".into()); }
        self.channel.as_mut().ok_or("Handshake incomplete.")?.seal(payload)
    }
    pub(crate) fn open(&mut self, frame: &Value) -> Result<Value, String> {
        if self.failed { return Err("Remote session closed.".into()); }
        let result = self.channel.as_mut().ok_or("Handshake incomplete.")?.open(frame);
        if result.is_err() { self.failed = true; self.channel = None; }
        result
    }
}

#[cfg(test)]
mod loopback_tests {
    use super::*;
    use tungstenite::{client, Message};
    fn read(socket: &mut tungstenite::WebSocket<std::net::TcpStream>) -> Value {
        match socket.read().unwrap() { Message::Text(text) => serde_json::from_str(&text).unwrap(), other => panic!("unexpected {other:?}") }
    }
    fn send(socket: &mut tungstenite::WebSocket<std::net::TcpStream>, value: Value) { socket.send(Message::Text(value.to_string().into())).unwrap(); }
    #[test]
    fn direct_websocket_exchange_with_pinned_crypto() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server_id = PairingIdentity::generate().unwrap();
        let pin = server_id.public_key().unwrap();
        let client_id = PairingIdentity::generate().unwrap();
        let expected_client = client_id.public_key().unwrap();
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            serve_direct(stream, &server_id,
                |key, id, token| if key == expected_client && id == "fixture" && token == "mnt_ext_fixture" { Ok("fixture".to_owned()) } else { Err("denied".into()) },
                |_, req| Ok(Some(req.clone())))
        });
        let stream = std::net::TcpStream::connect(addr).unwrap();
        stream.set_read_timeout(Some(std::time::Duration::from_secs(3))).unwrap();
        let (socket, _) = client(format!("ws://{addr}/mcp/direct"), stream).unwrap();
        let mut client = DirectClient::authenticate(socket, client_id, pin, "fixture", "mnt_ext_fixture").unwrap();
        let response = client.call(&json!({"method":"ping"})).unwrap();
        assert_eq!(response["method"], "ping");
        client.socket.close(None).unwrap();
        assert!(handle.join().unwrap().is_ok());
    }
    #[test]
    fn rejects_wrong_server_pin() {
        let id = PairingIdentity::generate().unwrap();
        let mut server = RemoteSession::new(&id).unwrap();
        let mut client = RemoteClient::new(PairingIdentity::generate().unwrap(), PairingIdentity::generate().unwrap().public_key().unwrap()).unwrap();
        let commit = client.accept_commitment(&server.hello().unwrap()).unwrap();
        let mut auth = |_: &str, _: &str, _: &str| -> Result<String,String> { panic!() };
        let mut dispatch = |_: &str, _: &Value| -> Result<Option<Value>,String> { panic!() };
        let reveal = server.receive(&commit, &mut auth, &mut dispatch).unwrap().unwrap();
        assert!(client.accept_reveal(&reveal).is_err());
        assert!(client.seal(&json!({"token":"mnt_ext_fixture"})).is_err());
    }
}

/// The registry invitation deliberately contains no direct addresses or SSH hints.
/// Validate the relay URL before calling this with a URL chosen by an owner.
pub(crate) fn private_invitation(relay_url: &str, room: &str, identity: &PairingIdentity) -> Result<Value, String> {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    let url = url::Url::parse(relay_url).map_err(|_| "Invalid relay URL.")?;
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]" | "::1"));
    if url.path() != "/relay" || url.query().is_some() || url.fragment().is_some() || !url.username().is_empty() || url.password().is_some() || !(url.scheme() == "wss" || url.scheme() == "ws" && local) {
        return Err("Relay requires wss or loopback ws.".into());
    }
    let bytes = URL_SAFE_NO_PAD.decode(room).map_err(|_| "Invalid relay room.")?;
    if bytes.len() != 18 || URL_SAFE_NO_PAD.encode(bytes) != room { return Err("Invalid relay room.".into()); }
    Ok(json!({"version":2,"relayUrl":relay_url,"room":room,"publicKey":identity.public_key()?}))
}

/// Protocol state for a connected RelayRoom socket. The caller owns socket I/O,
/// TLS, heartbeat scheduling, deadlines, and a fresh state after peer departure.
/// Only `hello` and encrypted `secure` messages cross the relay after join.
pub(crate) struct RelayServer {
    session: RemoteSession,
    joined: bool,
    peer: bool,
    failed: bool,
}
impl RelayServer {
    pub(crate) fn new(identity: &PairingIdentity) -> Result<Self, String> {
        Ok(Self { session: RemoteSession::new(identity)?, joined: false, peer: false, failed: false })
    }
    pub(crate) fn after_departure(identity: &PairingIdentity) -> Result<Self, String> {
        let mut room = Self::new(identity)?;
        room.joined = true;
        Ok(room)
    }
    pub(crate) fn session(&self) -> &RemoteSession { &self.session }
    pub(crate) fn session_mut(&mut self) -> &mut RemoteSession { &mut self.session }
    pub(crate) fn join(room: &str) -> Value {
        json!({"type":"join","room":room,"role":"desktop","capabilities":["relay-heartbeat-v1"]})
    }
    pub(crate) fn on_frame<A, D>(&mut self, frame: &Value, authenticate: &mut A, dispatch: &mut D) -> Result<Option<Value>, String>
    where A: FnMut(&str, &str, &str) -> Result<String, String> + ?Sized,
          D: FnMut(&str, &Value) -> Result<Option<Value>, String> + ?Sized,
    {
        if self.failed { return Err("Relay session closed.".into()); }
        let result = self.on_frame_inner(frame, authenticate, dispatch);
        if result.is_err() { self.failed = true; }
        result
    }
    fn on_frame_inner<A, D>(&mut self, frame: &Value, authenticate: &mut A, dispatch: &mut D) -> Result<Option<Value>, String>
    where A: FnMut(&str, &str, &str) -> Result<String, String> + ?Sized,
          D: FnMut(&str, &Value) -> Result<Option<Value>, String> + ?Sized,
    {
        match frame.get("type").and_then(Value::as_str) {
            Some("joined") if !self.joined => { self.joined = true; Ok(None) },
            Some("peer") if self.joined && !self.peer => { self.peer = true; self.session.hello().map(Some) },
            Some("pong") if self.joined => Ok(None),
            Some("peer_left") => Err("Relay peer departed; discard this session.".into()),
            Some("hello" | "secure") if self.joined && self.peer => self.session.receive(frame, authenticate, dispatch),
            _ => Err("Unexpected relay frame.".into()),
        }
    }
}

#[cfg(test)]
mod relay_tests {
    use super::*;
    #[test]
    fn registry_invitation_excludes_private_candidates() {
        let id = PairingIdentity::generate().unwrap();
        let invite = private_invitation("wss://relay.example/relay", "AAAAAAAAAAAAAAAAAAAAAAAA", &id).unwrap();
        assert!(invite.get("directUrls").is_none());
        assert!(invite.get("sshHint").is_none());
        assert!(private_invitation("ws://relay.example/relay", "AAAAAAAAAAAAAAAAAAAAAAAA", &id).is_err());
        assert!(private_invitation("wss://relay.example/relay?x=1", "AAAAAAAAAAAAAAAAAAAAAAAA", &id).is_err());
    }
    #[test]
    fn relay_forwards_only_encrypted_rpc() {
        let server_id = PairingIdentity::generate().unwrap();
        let pin = server_id.public_key().unwrap();
        let client_id = PairingIdentity::generate().unwrap();
        let key = client_id.public_key().unwrap();
        let mut server = RelayServer::new(&server_id).unwrap();
        let mut client = RemoteClient::new(client_id, pin).unwrap();
        let mut auth = |actual: &str, id: &str, token: &str| {
            if actual == key && id == "grant" && token == "mnt_ext_fixture" { Ok("grant".to_owned()) } else { Err("denied".into()) }
        };
        let mut dispatch = |_: &str, request: &Value| Ok(Some(request.clone()));
        server.on_frame(&json!({"type":"joined"}), &mut auth, &mut dispatch).unwrap();
        let hello = server.on_frame(&json!({"type":"peer"}), &mut auth, &mut dispatch).unwrap().unwrap();
        let commit = client.accept_commitment(&hello).unwrap();
        let reveal = server.on_frame(&commit, &mut auth, &mut dispatch).unwrap().unwrap();
        let reveal = client.accept_reveal(&reveal).unwrap();
        server.on_frame(&reveal, &mut auth, &mut dispatch).unwrap();
        assert_eq!(client.verification(), server.session.verification());
        assert_eq!(server.session.peer_public_key(), Some(key.as_str()));
        let proof = client.seal(&json!({"type":"auth","clientId":"grant","token":"mnt_ext_fixture"})).unwrap();
        assert_eq!(proof["type"], "secure");
        assert!(!proof.to_string().contains("mnt_ext_fixture"));
        let reply = server.on_frame(&proof, &mut auth, &mut dispatch).unwrap().unwrap();
        assert_eq!(client.open(&reply).unwrap()["type"], "authenticated");
        let frame = client.seal(&json!({"type":"rpc","request":{"method":"ping"}})).unwrap();
        let reply = server.on_frame(&frame, &mut auth, &mut dispatch).unwrap().unwrap();
        assert_eq!(client.open(&reply).unwrap()["response"]["method"], "ping");
    }
    #[test]
    fn relay_requires_join_and_fresh_session_after_peer_departure() {
        let id = PairingIdentity::generate().unwrap();
        let mut server = RelayServer::new(&id).unwrap();
        let mut auth = |_: &str, _: &str, _: &str| -> Result<String,String> { panic!() };
        let mut dispatch = |_: &str, _: &Value| -> Result<Option<Value>,String> { panic!() };
        assert!(server.on_frame(&json!({"type":"peer"}), &mut auth, &mut dispatch).is_err());
        server = RelayServer::new(&id).unwrap();
        server.on_frame(&json!({"type":"joined"}), &mut auth, &mut dispatch).unwrap();
        assert_eq!(server.on_frame(&json!({"type":"peer"}), &mut auth, &mut dispatch).unwrap().unwrap()["type"], "hello");
        assert!(server.on_frame(&json!({"type":"peer_left"}), &mut auth, &mut dispatch).is_err());
    }
}


/// Client-side RelayRoom framing. Credentials remain with the caller and may be
/// sealed only after the pinned-server handshake and any owner approval.
pub(crate) struct RelayClient {
    crypto: RemoteClient,
    joined: bool,
    peer: bool,
    failed: bool,
}
impl RelayClient {
    pub(crate) fn new(identity: PairingIdentity, server_pin: String) -> Result<Self, String> {
        Ok(Self { crypto: RemoteClient::new(identity, server_pin)?, joined: false, peer: false, failed: false })
    }
    pub(crate) fn join(room: &str) -> Value {
        json!({"type":"join","room":room,"role":"mobile","capabilities":["relay-heartbeat-v1"]})
    }
    pub(crate) fn on_frame(&mut self, frame: &Value) -> Result<Option<Value>, String> {
        if self.failed { return Err("Relay session closed.".into()); }
        let result = match frame.get("type").and_then(Value::as_str) {
            Some("joined") if !self.joined => { self.joined = true; Ok(None) },
            Some("peer") if self.joined && !self.peer => { self.peer = true; Ok(None) },
            Some("pong") if self.joined => Ok(None),
            Some("hello") if self.joined && self.peer && frame["phase"] == "commit" => self.crypto.accept_commitment(frame).map(Some),
            Some("hello") if self.joined && self.peer && frame["phase"] == "reveal" => self.crypto.accept_reveal(frame).map(Some),
            Some("secure") if self.joined && self.peer => self.crypto.open(frame).map(Some),
            Some("peer_left") => Err("Relay peer departed; discard this session.".into()),
            _ => Err("Unexpected relay frame.".into()),
        };
        if result.is_err() { self.failed = true; }
        result
    }
    pub(crate) fn seal(&mut self, payload: &Value) -> Result<Value, String> {
        if self.failed { return Err("Relay session closed.".into()); }
        self.crypto.seal(payload)
    }
    pub(crate) fn verification(&self) -> Option<&str> { self.crypto.verification() }
}

#[cfg(test)]
mod relay_client_tests {
    use super::*;
    #[test]
    fn relay_client_and_server_interoperate_with_owner_sas() {
        let server_id = PairingIdentity::generate().unwrap();
        let client_id = PairingIdentity::generate().unwrap();
        let key = client_id.public_key().unwrap();
        let mut server = RelayServer::new(&server_id).unwrap();
        let mut client = RelayClient::new(client_id, server_id.public_key().unwrap()).unwrap();
        let mut authenticate = |public: &str, id: &str, token: &str| {
            if public == key && id == "grant" && token == "mnt_ext_fixture" { Ok("grant".to_owned()) } else { Err("denied".into()) }
        };
        let mut dispatch = |_: &str, req: &Value| Ok(Some(req.clone()));
        server.on_frame(&json!({"type":"joined"}), &mut authenticate, &mut dispatch).unwrap();
        client.on_frame(&json!({"type":"joined"})).unwrap();
        client.on_frame(&json!({"type":"peer"})).unwrap();
        let commit = server.on_frame(&json!({"type":"peer"}), &mut authenticate, &mut dispatch).unwrap().unwrap();
        let commit = client.on_frame(&commit).unwrap().unwrap();
        let reveal = server.on_frame(&commit, &mut authenticate, &mut dispatch).unwrap().unwrap();
        let reveal = client.on_frame(&reveal).unwrap().unwrap();
        server.on_frame(&reveal, &mut authenticate, &mut dispatch).unwrap();
        assert_eq!(server.session.verification(), client.verification());
        let proof = client.seal(&json!({"type":"auth","clientId":"grant","token":"mnt_ext_fixture"})).unwrap();
        let proof_ack = server.on_frame(&proof, &mut authenticate, &mut dispatch).unwrap().unwrap();
        assert_eq!(client.on_frame(&proof_ack).unwrap().unwrap()["type"], "authenticated");
        let rpc = client.seal(&json!({"type":"rpc","request":{"method":"ping"}})).unwrap();
        let result = server.on_frame(&rpc, &mut authenticate, &mut dispatch).unwrap().unwrap();
        assert_eq!(client.on_frame(&result).unwrap().unwrap()["response"]["method"], "ping");
        assert!(client.on_frame(&json!({"type":"peer_left"})).is_err());
        assert!(client.seal(&json!({})).is_err());
    }
}

/// Client for an already-connected direct WebSocket. The caller selects the
/// endpoint and enforces connect/read/write deadlines; no socket is opened here.
pub(crate) struct DirectClient<S: std::io::Read + std::io::Write> {
    socket: tungstenite::WebSocket<S>,
    crypto: RemoteClient,
    candidates: Option<Value>,
    authenticated: bool,
}
impl<S: std::io::Read + std::io::Write> DirectClient<S> {
    fn read_json(&mut self) -> Result<Value, String> {
        use tungstenite::Message;
        loop {
            match self.socket.read() {
                Ok(Message::Text(text)) if text.len() <= 2 * 1024 * 1024 => return serde_json::from_str(&text).map_err(|_| "Invalid remote frame.".into()),
                Ok(Message::Ping(_)) | Ok(Message::Pong(_)) => {},
                _ => return Err("Remote connection closed or invalid frame.".into()),
            }
        }
    }
    fn send_json(&mut self, frame: &Value) -> Result<(), String> {
        self.socket.send(tungstenite::Message::Text(frame.to_string().into())).map_err(|_| "Remote connection closed.".into())
    }
    /// Complete cryptographic handshake and expose the SAS before owner approval.
    pub(crate) fn handshake(socket: tungstenite::WebSocket<S>, identity: PairingIdentity, server_pin: String) -> Result<Self, String> {
        let mut client = Self { socket, crypto: RemoteClient::new(identity, server_pin)?, candidates: None, authenticated: false };
        let hello = client.read_json()?;
        let commit = client.crypto.accept_commitment(&hello)?;
        client.send_json(&commit)?;
        let reveal = client.read_json()?;
        let reveal = client.crypto.accept_reveal(&reveal)?;
        client.send_json(&reveal)?;
        Ok(client)
    }
    pub(crate) fn verification(&self) -> Option<&str> { self.crypto.verification() }
    /// Caller must first verify the SAS with the owner for a newly claimed
    /// registry key, or use an already trusted persistent server pin.
    pub(crate) fn authenticate_proof(&mut self, client_id: &str, token: &str) -> Result<(), String> {
        if self.authenticated { return Err("Already authenticated.".into()); }
        let proof = self.crypto.seal(&json!({"type":"auth","clientId":client_id,"token":token}))?;
        self.send_json(&proof)?;
        let ack = self.read_json()?;
        if self.crypto.open(&ack)?["type"] != "authenticated" { return Err("Remote authentication rejected.".into()); }
        self.authenticated = true;
        Ok(())
    }
    /// For a previously owner-approved server identity.
    pub(crate) fn authenticate(socket: tungstenite::WebSocket<S>, identity: PairingIdentity, server_pin: String, client_id: &str, token: &str) -> Result<Self, String> {
        let mut client = Self::handshake(socket, identity, server_pin)?;
        client.authenticate_proof(client_id, token)?;
        Ok(client)
    }
    /// Call only for a request that expects a response; notifications use send.
    pub(crate) fn call(&mut self, request: &Value) -> Result<Value, String> {
        self.send(request)?;
        loop {
            let frame = self.read_json()?;
            let reply = self.crypto.open(&frame)?;
            match reply["type"].as_str() {
                Some("rpc-result") => return reply.get("response").cloned().ok_or("Missing RPC response.".into()),
                Some("candidates_update") => {
                    self.candidates = reply.get("candidates").filter(|c| c.is_object()).cloned();
                    if self.candidates.is_none() { return Err("Invalid remote candidates.".into()); }
                },
                _ => return Err("Unexpected remote response.".into()),
            }
        }
    }
    pub(crate) fn take_candidates(&mut self) -> Option<Value> { self.candidates.take() }
    pub(crate) fn send(&mut self, request: &Value) -> Result<(), String> {
        if !self.authenticated { return Err("Authentication required.".into()); }
        let frame = self.crypto.seal(&json!({"type":"rpc","request":request}))?;
        self.send_json(&frame)
    }
}

/// Register a private invitation, or renew a saved locator. The caller must
/// persist a fresh random management token before the first attempt. This does
/// not enable a listener or grant access; a PIN is only a public locator.
pub(crate) fn register_private_invitation(relay: &str, room: &str, identity: &PairingIdentity, management_token: &str, saved_pin: Option<&str>) -> Result<String, String> {
    use std::io::Read;
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    let token_bytes = URL_SAFE_NO_PAD.decode(management_token).map_err(|_| "Invalid management token.")?;
    if token_bytes.len() != 32 || URL_SAFE_NO_PAD.encode(token_bytes) != management_token { return Err("Invalid management token.".into()); }
    if saved_pin.is_some_and(|p| p.len() != 9 || !p.bytes().all(|b| b.is_ascii_digit())) { return Err("Invalid pairing PIN.".into()); }
    let invitation = private_invitation(relay, room, identity)?;
    let mut endpoint = url::Url::parse(relay).map_err(|_| "Invalid relay URL.")?;
    let scheme = if endpoint.scheme() == "wss" { "https" } else { "http" };
    endpoint.set_scheme(scheme).map_err(|_| "Invalid registry URL.")?;
    endpoint.set_path(&saved_pin.map(|p| format!("/pairing/{p}")).unwrap_or_else(|| "/pairing".into()));
    let _ = rustls::crypto::ring::default_provider().install_default();
    let client = reqwest::blocking::Client::builder().no_proxy().connect_timeout(std::time::Duration::from_secs(8))
        .timeout(std::time::Duration::from_secs(15)).redirect(reqwest::redirect::Policy::none()).build().map_err(|_| "Registry client unavailable.")?;
    let request = if saved_pin.is_some() { client.put(endpoint).json(&json!({"invitation":invitation})) } else { client.post(endpoint).json(&json!({"invitation":invitation,"persistent":true})) };
    let response = request.bearer_auth(management_token).send().map_err(|_| "Pairing registry unavailable.")?;
    if !response.status().is_success() { return Err("Pairing registry rejected request.".into()); }
    let mut bytes = Vec::new();
    response.take(4097).read_to_end(&mut bytes).map_err(|_| "Invalid registry response.")?;
    if bytes.len() > 4096 { return Err("Registry response too large.".into()); }
    let body: Value = serde_json::from_slice(&bytes).map_err(|_| "Invalid registry response.")?;
    let code = body["code"].as_str().filter(|p| p.len() == 9 && p.bytes().all(|b| b.is_ascii_digit())).ok_or("Invalid pairing PIN.")?;
    if body["persistent"] != true || body.get("expiresAt") != Some(&Value::Null) || body["revocationToken"] != management_token || saved_pin.is_some_and(|p| p != code) {
        return Err("Registry did not confirm the saved pairing.".into());
    }
    Ok(code.to_owned())
}

#[cfg(test)]
mod registry_tests {
    use super::*;
    use std::io::{Read, Write};
    #[test]
    fn registers_only_public_invitation_against_loopback_fixture() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let token = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
            let mut bytes = Vec::new();
            let mut chunk = [0u8; 1024];
            loop {
                let n = stream.read(&mut chunk).unwrap();
                assert!(n > 0); bytes.extend_from_slice(&chunk[..n]);
                let Some(i) = bytes.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                let headers = String::from_utf8_lossy(&bytes[..i]);
                let length: usize = headers.lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length: ").map(|v|v.parse().unwrap())).unwrap();
                if bytes.len() < i + 4 + length { continue }
                assert!(headers.starts_with("POST /pairing HTTP/1.1"));
                let body: Value = serde_json::from_slice(&bytes[i+4..i+4+length]).unwrap();
                assert!(body["invitation"].get("directUrls").is_none());
                assert!(body["invitation"].get("sshHint").is_none());
                let response = json!({"code":"123456789","persistent":true,"expiresAt":null,"revocationToken":token}).to_string();
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", response.len(), response).unwrap();
                break;
            }
        });
        let id = PairingIdentity::generate().unwrap();
        let pin = register_private_invitation(&format!("ws://{address}/relay"), "AAAAAAAAAAAAAAAAAAAAAAAA", &id, token, None).unwrap();
        assert_eq!(pin, "123456789");
        handle.join().unwrap();
    }
}

pub(crate) fn revoke_private_invitation(relay: &str, pin: &str, token: &str) -> Result<(), String> {
    if pin.len() != 9 || !pin.bytes().all(|b| b.is_ascii_digit()) {
        return Err("Invalid pairing PIN.".into());
    }
    let mut endpoint = relay_endpoint(relay)?;
    let scheme = if endpoint.scheme() == "wss" { "https" } else { "http" };
    endpoint.set_scheme(scheme).map_err(|_| "Invalid registry URL.")?;
    endpoint.set_path(&format!("/pairing/{pin}"));
    let client = reqwest::blocking::Client::builder().no_proxy()
        .timeout(std::time::Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none()).build()
        .map_err(|_| "Registry client unavailable.")?;
    let response = client.delete(endpoint).bearer_auth(token).send()
        .map_err(|_| "Pairing registry unavailable.")?;
    if !response.status().is_success() && response.status() != reqwest::StatusCode::NOT_FOUND {
        return Err("Pairing registry rejected PIN revocation.".into());
    }
    Ok(())
}

/// A PIN lookup supplies a locator, not trust. The returned key must be verified
/// by the owner before the client sends a capability token or persists the pin.
pub(crate) fn claim_private_invitation(relay: &str, pin: &str) -> Result<Value, String> {
    use std::io::Read;
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    if pin.len() != 9 || !pin.bytes().all(|b| b.is_ascii_digit()) { return Err("Invalid pairing PIN.".into()); }
    let mut endpoint = relay_endpoint(relay)?;
    let scheme = if endpoint.scheme() == "wss" { "https" } else { "http" };
    endpoint.set_scheme(scheme).map_err(|_| "Invalid registry URL.")?;
    endpoint.set_path(&format!("/pairing/{pin}"));
    let _ = rustls::crypto::ring::default_provider().install_default();
    let client = reqwest::blocking::Client::builder().no_proxy().connect_timeout(std::time::Duration::from_secs(8)).timeout(std::time::Duration::from_secs(15)).redirect(reqwest::redirect::Policy::none()).build().map_err(|_| "Registry client unavailable.")?;
    let response = client.get(endpoint).send().map_err(|_| "Pairing registry unavailable.")?;
    if !response.status().is_success() { return Err("Pairing registry rejected request.".into()); }
    let mut bytes = Vec::new();
    response.take(4097).read_to_end(&mut bytes).map_err(|_| "Invalid registry response.")?;
    if bytes.len() > 4096 { return Err("Registry response too large.".into()); }
    let body: Value = serde_json::from_slice(&bytes).map_err(|_| "Invalid registry response.")?;
    let invitation = body.get("invitation").and_then(Value::as_object).ok_or("Invalid invitation.")?;
    if invitation.len() != 4 || invitation.get("version") != Some(&json!(2)) || invitation.get("relayUrl").and_then(Value::as_str) != Some(relay) { return Err("Invalid invitation.".into()) }
    let room = invitation.get("room").and_then(Value::as_str).ok_or("Invalid invitation.")?;
    let decoded = URL_SAFE_NO_PAD.decode(room).map_err(|_| "Invalid invitation.")?;
    if decoded.len() != 18 || URL_SAFE_NO_PAD.encode(decoded) != room { return Err("Invalid invitation.".into()) }
    let public = invitation.get("publicKey").and_then(Value::as_str).ok_or("Invalid invitation.")?;
    let key = URL_SAFE_NO_PAD.decode(public).map_err(|_| "Invalid invitation.")?;
    if key.len() != 65 || key[0] != 4 || p256::PublicKey::from_sec1_bytes(&key).is_err() || URL_SAFE_NO_PAD.encode(&key) != public { return Err("Invalid invitation.".into()) }
    Ok(Value::Object(invitation.clone()))
}

#[cfg(test)]
mod claim_tests {
    use super::*;
    use std::io::{Read, Write};
    #[test]
    fn claim_from_local_registry_returns_only_untrusted_locator() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let relay = format!("ws://{address}/relay");
        let identity = PairingIdentity::generate().unwrap();
        let invitation = private_invitation(&relay, "AAAAAAAAAAAAAAAAAAAAAAAA", &identity).unwrap();
        let expected = invitation.clone();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
            let mut bytes = Vec::new();
            let mut chunk = [0u8; 1024];
            while !bytes.windows(4).any(|window| window == b"\r\n\r\n") {
                let count = stream.read(&mut chunk).unwrap();
                assert!(count > 0 && bytes.len() + count <= 8192);
                bytes.extend_from_slice(&chunk[..count]);
            }
            assert!(String::from_utf8_lossy(&bytes).starts_with("GET /pairing/123456789 HTTP/1.1"));
            let body = json!({"invitation":invitation,"persistent":true,"expiresAt":null}).to_string();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
        });
        assert_eq!(claim_private_invitation(&relay, "123456789").unwrap(), expected);
        handle.join().unwrap();
    }
}
