//! Loopback-only, stateless Streamable HTTP transport for collaboration MCP.
use crate::{collaboration_mcp, jev_decisions_mcp, mail_mcp};
#[cfg(unix)]
use crate::listener_wake::ListenerWake;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use uuid::Uuid;
const MAX_BODY: usize = 128 * 1024;
const MAX_RESPONSE_BODY: usize = 512 * 1024;
const MAX_HEADER: usize = 16 * 1024;
const MAX_CONCURRENT: usize = 16;
const IO_TIMEOUT: Duration = Duration::from_secs(5);
const REQUEST_DEADLINE: Duration = Duration::from_secs(20);
const MAX_BATCH: usize = 32;
pub type Handler = dyn Fn(&str, &str, Value) -> Result<Value, String> + Send + Sync + 'static;
pub type GuidanceProvider = dyn Fn(&str) -> String + Send + Sync + 'static;
#[derive(Clone, PartialEq, Eq)]
pub struct SessionGrant {
    pub endpoint: String,
    pub token: String,
    /// Tools advertised to this bearer grant. The service still authorizes each call.
    pub enabled_tools: Vec<String>,
}
#[derive(Clone)]
struct GrantIdentity {
    task: String,
    enabled_tools: Vec<String>,
}
pub struct Broker {
    endpoint: String,
    grants: Arc<Mutex<HashMap<String, GrantIdentity>>>,
    running: Arc<AtomicBool>,
    listener: Option<JoinHandle<()>>,
    #[cfg(unix)]
    wake: ListenerWake,
}
#[derive(Clone, Copy)]
enum Catalogue {
    Collaboration,
    JevDecisions,
    Mail,
}
impl Broker {
    pub fn start(handler: Arc<Handler>) -> Result<Self, String> {
        Self::start_with_guidance(handler, Arc::new(|_| collaboration_mcp::BOARD_INSTRUCTIONS.to_string()))
    }
    pub(crate) fn start_with_guidance(handler: Arc<Handler>, guidance: Arc<GuidanceProvider>) -> Result<Self, String> {
        Self::start_with_catalogue(handler, Catalogue::Collaboration, Some(guidance))
    }
    pub(crate) fn start_jev_decisions(handler: Arc<Handler>) -> Result<Self, String> {
        Self::start_with_catalogue(handler, Catalogue::JevDecisions, None)
    }
    pub(crate) fn start_mail(handler: Arc<Handler>) -> Result<Self, String> {
        Self::start_with_catalogue(handler, Catalogue::Mail, None)
    }
    fn start_with_catalogue(handler: Arc<Handler>, catalogue: Catalogue, guidance: Option<Arc<GuidanceProvider>>) -> Result<Self, String> {
        let socket = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("Could not bind loopback MCP broker: {e}"))?;
        socket
            .set_nonblocking(true)
            .map_err(|e| format!("Could not configure loopback MCP broker: {e}"))?;
        let endpoint = format!(
            "http://{}/mcp",
            socket.local_addr().map_err(|e| e.to_string())?
        );
        let grants = Arc::new(Mutex::new(HashMap::new()));
        let running = Arc::new(AtomicBool::new(true));
        let active = Arc::new(AtomicUsize::new(0));
        let inflight = Arc::new(Mutex::new(HashMap::<(String, String), Arc<AtomicBool>>::new()));
        let g = grants.clone();
        let r = running.clone();
        let a = active.clone();
        let guidance = guidance.unwrap_or_else(|| Arc::new(|_| String::new()));
        #[cfg(unix)]
        let (wake, wait) = ListenerWake::pair()
            .map_err(|e| format!("Could not create loopback MCP shutdown wake: {e}"))?;
        let listener = thread::Builder::new()
            .name("monitter-collaboration-mcp".into())
            .spawn(move || {
                while r.load(Ordering::Acquire) {
                    match socket.accept() {
                        Ok((stream, _)) => {
                            if stream.set_nonblocking(false).is_err() {
                                let _ = stream.shutdown(Shutdown::Both);
                                continue;
                            }
                            if !acquire(&a) {
                                let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
                                let _ = write_response(
                                    stream,
                                    429,
                                    Some(json!({"error":"Broker is busy."})),
                                );
                                continue;
                            }
                            let grants = g.clone();
                            let handler = handler.clone();
                            let guidance = guidance.clone();
                            let active = a.clone();
                            let inflight = inflight.clone();
                            thread::spawn(move || {
                                serve(stream, grants, inflight, handler, guidance, catalogue);
                                active.fetch_sub(1, Ordering::Release);
                            });
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            #[cfg(unix)]
                            if !matches!(wait.ready(&socket), Ok(true)) { break; }
                            #[cfg(not(unix))]
                            thread::sleep(Duration::from_millis(10));
                        }
                        Err(_) => break,
                    }
                }
            })
            .map_err(|e| format!("Could not start loopback MCP broker: {e}"))?;
        Ok(Self {
            endpoint,
            grants,
            running,
            listener: Some(listener),
            #[cfg(unix)]
            wake,
        })
    }

    pub(crate) fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub fn session(&self, task: &str, enabled_tools: Vec<String>) -> SessionGrant {
        let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        if let Ok(mut g) = self.grants.lock() {
            g.insert(token.clone(), GrantIdentity { task: task.into(), enabled_tools: enabled_tools.clone() });
        }
        SessionGrant {
            endpoint: self.endpoint.clone(),
            token,
            enabled_tools,
        }
    }
    pub fn revoke(&self, token: &str) {
        if let Ok(mut g) = self.grants.lock() {
            g.remove(token);
        }
    }
}
impl Drop for Broker {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
        #[cfg(unix)]
        self.wake.stop();
        if let Ok(mut g) = self.grants.lock() {
            g.clear()
        }
        if let Some(h) = self.listener.take() {
            let _ = h.join();
        }
    }
}
fn acquire(a: &AtomicUsize) -> bool {
    let mut n = a.load(Ordering::Acquire);
    loop {
        if n >= MAX_CONCURRENT {
            return false;
        }
        match a.compare_exchange_weak(n, n + 1, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return true,
            Err(v) => n = v,
        }
    }
}
struct Request {
    method: String,
    token: String,
    body: Vec<u8>,
    protocol_version: Option<String>,
}
fn serve(
    mut s: TcpStream,
    grants: Arc<Mutex<HashMap<String, GrantIdentity>>>,
    inflight: Arc<Mutex<HashMap<(String, String), Arc<AtomicBool>>>>,
    handler: Arc<Handler>,
    guidance: Arc<GuidanceProvider>,
    catalogue: Catalogue,
) {
    let _ = s.set_read_timeout(Some(IO_TIMEOUT));
    let _ = s.set_write_timeout(Some(IO_TIMEOUT));
    let req = match read_request(&mut s) {
        Ok(v) => v,
        Err((st, msg)) => {
            let _ = write_response(s, st, Some(json!({"error":msg})));
            return;
        }
    };
    let Some(grant) = grants.lock().ok().and_then(|g| g.get(&req.token).cloned()) else {
        let _ = write_response(
            s,
            401,
            Some(json!({"error":"Invalid or revoked collaboration grant."})),
        );
        return;
    };
    let task = grant.task;
    if req.method == "GET" {
        let _ = write_response(
            s,
            405,
            Some(json!({"error":"This server does not offer an SSE stream."})),
        );
        return;
    }
    let supports_version = |version: &str| match catalogue {
        Catalogue::Collaboration => collaboration_mcp::supported_protocol_version(version),
        Catalogue::JevDecisions => jev_decisions_mcp::supported_protocol_version(version),
        Catalogue::Mail => mail_mcp::supported_protocol_version(version),
    };
    if req.protocol_version.as_deref().is_some_and(|version| !supports_version(version)) {
        let _ = write_response(
            s,
            400,
            Some(json!({"error":"Unsupported MCP protocol version."})),
        );
        return;
    }
    let parsed: Value = match serde_json::from_slice(&req.body) {
        Ok(v) => v,
        Err(_) => {
            let _ = write_response(
                s,
                400,
                Some(
                    json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error."}}),
                ),
            );
            return;
        }
    };
    let out = if let Some(batch) = parsed.as_array() {
        if req.protocol_version.as_deref().unwrap_or("2025-03-26") != "2025-03-26"
            || batch.is_empty()
            || batch.len() > MAX_BATCH
        {
            Some(
                json!({"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"Invalid Request."}}),
            )
        } else {
            let replies: Vec<Value> = batch.iter().filter_map(|v| match catalogue {
                Catalogue::Collaboration => {
                    let board_guidance = if v.get("method").and_then(Value::as_str) == Some("initialize") { guidance(&task) } else { String::new() };
                    dispatch_grant(v.clone(), &task, &grant.enabled_tools, &*handler, &board_guidance, &req.token, &grants, &inflight)
                }
                Catalogue::JevDecisions => jev_decisions_mcp::dispatch(&task, &*handler, v.clone()),
                Catalogue::Mail => mail_mcp::dispatch(&task, &*handler, v.clone()),
            }).collect();
            if replies.is_empty() {
                None
            } else {
                Some(Value::Array(replies))
            }
        }
    } else {
        match catalogue {
            Catalogue::Collaboration => {
                let board_guidance = if parsed.get("method").and_then(Value::as_str) == Some("initialize") { guidance(&task) } else { String::new() };
                dispatch_grant(parsed, &task, &grant.enabled_tools, &*handler, &board_guidance, &req.token, &grants, &inflight)
            }
            Catalogue::JevDecisions => jev_decisions_mcp::dispatch(&task, &*handler, parsed),
            Catalogue::Mail => mail_mcp::dispatch(&task, &*handler, parsed),
        }
    };
    let _ = write_response(s, if out.is_some() { 200 } else { 202 }, out);
}

type InflightChains = Mutex<HashMap<(String, String), Arc<AtomicBool>>>;

// Dropping the registration also removes it during unwinding from a handler.
struct ChainRegistration<'a> {
    inflight: &'a InflightChains,
    key: (String, String),
    cancelled: Arc<AtomicBool>,
}
impl Drop for ChainRegistration<'_> {
    fn drop(&mut self) {
        if let Ok(mut active) = self.inflight.lock() { active.remove(&self.key); }
    }
}
fn supported_request_id(id: &Value) -> bool {
    id.is_string() || id.is_i64() || id.is_u64()
}

fn dispatch_grant(message: Value, task: &str, enabled_tools: &[String], handler: &Handler, guidance: &str,
    token: &str, grants: &Mutex<HashMap<String, GrantIdentity>>,
    inflight: &InflightChains) -> Option<Value> {
    let method = match message.get("method").and_then(Value::as_str) {
        Some("tools/call") => Some("tools/call"),
        Some("tools/list") => Some("tools/list"),
        Some("initialize") => Some("initialize"),
        Some("notifications/cancelled") => Some("notifications/cancelled"),
        Some("resources/list") => Some("resources/list"),
        Some("resources/read") => Some("resources/read"),
        _ => None,
    };
    if method == Some("notifications/cancelled") && message.get("jsonrpc").and_then(Value::as_str) == Some("2.0") && message.get("id").is_none() {
        if let Some(id) = message.pointer("/params/requestId").filter(|id| supported_request_id(id)) {
            let key = (token.to_owned(), id.to_string());
            if let Ok(active) = inflight.lock() {
                if let Some(cancelled) = active.get(&key) { cancelled.store(true, Ordering::Release); }
            }
        }
        return None;
    }
    if method == Some("tools/call") {
        let name = message.pointer("/params/name").and_then(Value::as_str);
        if name.is_none_or(|name| !enabled_tools.iter().any(|enabled| enabled == name)) {
            if message.get("jsonrpc").and_then(Value::as_str) == Some("2.0") && message.get("id").is_none() {
                return None;
            }
            let id = message.get("id").cloned().unwrap_or(Value::Null);
            return Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32602,"message":"Tool is not enabled for this grant."}}));
        }
    }
    if matches!(method, Some("resources/list" | "resources/read"))
        && !enabled_tools.iter().any(|name| name == "get_report_styles")
    {
        if message.get("jsonrpc").and_then(Value::as_str) == Some("2.0") && message.get("id").is_none() {
            return None;
        }
        let id = message.get("id").cloned().unwrap_or(Value::Null);
        return Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32602,"message":"Resource access is not enabled for this grant."}}));
    }
    let chain = method == Some("tools/call") && message.pointer("/params/name").and_then(Value::as_str) == Some("run_tool_chain");
    let mut response = if chain {
        let Some(id) = message.get("id") else { return None };
        if !supported_request_id(id) {
            return Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32600,"message":"A chain requires a string or integer request id."}}));
        }
        let key = (token.to_owned(), id.to_string());
        let cancelled = Arc::new(AtomicBool::new(false));
        {
            let Ok(mut active) = inflight.lock() else {
                return Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32603,"message":"Could not register request."}}));
            };
            if active.contains_key(&key) {
                return Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32600,"message":"Request id is already in use."}}));
            }
            active.insert(key.clone(), cancelled.clone());
        }
        let registration = ChainRegistration { inflight, key, cancelled };
        let authorized = |name: &str| {
            !registration.cancelled.load(Ordering::Acquire) && grants.lock().ok().is_some_and(|g| {
                g.get(token).is_some_and(|grant| grant.task == task
                    && grant.enabled_tools.iter().any(|tool| tool == name)
                    && grant.enabled_tools.iter().any(|tool| tool == "run_tool_chain"))
            })
        };
        collaboration_mcp::dispatch_with_guidance(task, handler, message, guidance, &authorized)?
    } else {
        collaboration_mcp::dispatch_with_guidance(task, handler, message, guidance, &|_| false)?
    };
    if method == Some("initialize")
        && !enabled_tools.iter().any(|name| name == "get_report_styles")
    {
        if let Some(result) = response.pointer_mut("/result") {
            if let Some(capabilities) = result.get_mut("capabilities").and_then(Value::as_object_mut) {
                capabilities.remove("resources");
            }
            if let Some(instructions) = result.get_mut("instructions") {
                *instructions = Value::String("Use interface_settings_get to inspect current values and the returned schema. Change interface settings only when requested by the user. For settings or appearance, pass the latest expected_revision to interface_settings_update; device updates change one property per call and require a running native GUI. Use interface_theme_get/list for custom theme schemas/revisions; capture, update and save a named theme only when requested. Theme writes require expected_revision. Disable restores base appearance; revert restores the previous draft.".into());
            }
        }
    }
    if method == Some("tools/list") {
        if let Some(tools) = response.pointer_mut("/result/tools").and_then(Value::as_array_mut) {
            tools.retain(|tool| tool.get("name").and_then(Value::as_str).is_some_and(|name| enabled_tools.iter().any(|enabled| enabled == name)));
        }
    }
    Some(response)
}
fn read_request(s: &mut TcpStream) -> Result<Request, (u16, String)> {
    let mut input = Vec::new();
    let mut chunk = [0; 4096];
    let at = Instant::now();
    let end = loop {
        if input.len() > MAX_HEADER {
            return Err((413, "Headers are too large.".into()));
        }
        let n = read_deadline(s, &mut chunk, at)?;
        if n == 0 {
            return Err((400, "Request ended before headers.".into()));
        }
        input.extend_from_slice(&chunk[..n]);
        if let Some(i) = input.windows(4).position(|v| v == b"\r\n\r\n") {
            if i + 4 > MAX_HEADER {
                return Err((413, "Headers are too large.".into()));
            }
            break i + 4;
        }
    };
    let header =
        std::str::from_utf8(&input[..end]).map_err(|_| (400, "Headers must be UTF-8.".into()))?;
    let mut lines = header.split("\r\n");
    let method = match lines.next() {
        Some("POST /mcp HTTP/1.1") => "POST",
        Some("GET /mcp HTTP/1.1") => "GET",
        _ => return Err((404, "MCP endpoint is /mcp.".into())),
    }
    .to_owned();
    let (mut length, mut token, mut authorization_seen) = (None, None, false);
    let mut origin_seen = false;
    let (mut host, mut content_type, mut accept, mut protocol_version) = (None, None, None, None);
    for line in lines {
        if line.is_empty() {
            break;
        }
        let (name, value) = line
            .split_once(':')
            .ok_or((400, "Malformed header.".into()))?;
        let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
        match name.as_str() {
            "content-length" => {
                if length.is_some() {
                    return Err((400, "Ambiguous content length.".into()));
                }
                let n = value
                    .parse::<usize>()
                    .map_err(|_| (400, "Invalid content length.".into()))?;
                if n > MAX_BODY {
                    return Err((413, "Request body is too large.".into()));
                }
                length = Some(n)
            }
            "authorization" => {
                if authorization_seen {
                    return Err((400, "Ambiguous authorization.".into()));
                }
                authorization_seen = true;
                token = value
                    .strip_prefix("Bearer ")
                    .filter(|v| !v.is_empty())
                    .map(str::to_owned)
            }
            "host" => {
                if host.replace(value.to_owned()).is_some() {
                    return Err((400, "Ambiguous host.".into()));
                }
            }
            "content-type" => {
                if content_type.replace(value.to_ascii_lowercase()).is_some() {
                    return Err((400, "Ambiguous content type.".into()));
                }
            }
            "accept" => {
                if accept.replace(value.to_ascii_lowercase()).is_some() {
                    return Err((400, "Ambiguous accept header.".into()));
                }
            }
            "mcp-protocol-version" => {
                if protocol_version.replace(value.to_owned()).is_some() {
                    return Err((400, "Ambiguous MCP protocol version.".into()));
                }
            }
            "transfer-encoding" => return Err((400, "Chunked requests are not supported.".into())),
            "origin" => {
                if origin_seen || !origin_ok(value) {
                    return Err((403, "Browser origin is not allowed.".into()));
                }
                origin_seen = true;
            }
            _ => {}
        }
    }
    if !host.as_deref().is_some_and(loopback_host) {
        return Err((400, "Host must be loopback.".into()));
    }
    if method == "POST" {
        if !content_type.as_deref().is_some_and(|value| {
            value
                .split(';')
                .next()
                .is_some_and(|kind| kind.trim() == "application/json")
        }) {
            return Err((415, "Content-Type must be application/json.".into()));
        }
        let accept = accept.unwrap_or_default();
        if !accepts(&accept, "application/json") || !accepts(&accept, "text/event-stream") {
            return Err((
                406,
                "Accept must include application/json and text/event-stream.".into(),
            ));
        }
    }
    let token = token.ok_or((401, "Bearer authorization is required.".into()))?;
    let expected = if method == "POST" {
        length.ok_or((411, "Content-Length is required.".into()))?
    } else {
        length.unwrap_or(0)
    };
    let mut body = input[end..].to_vec();
    while body.len() < expected {
        let n = read_deadline(s, &mut chunk, at)?;
        if n == 0 {
            return Err((400, "Request ended before body.".into()));
        }
        body.extend_from_slice(&chunk[..n]);
    }
    if body.len() != expected {
        return Err((400, "Ambiguous request body.".into()));
    }
    Ok(Request {
        method,
        token,
        body,
        protocol_version,
    })
}
fn loopback_host(value: &str) -> bool {
    value == "localhost"
        || value == "127.0.0.1"
        || value.strip_prefix("localhost:").is_some_and(valid_port)
        || value.strip_prefix("127.0.0.1:").is_some_and(valid_port)
}
fn valid_port(value: &str) -> bool {
    value.parse::<u16>().is_ok_and(|port| port != 0)
}
fn origin_ok(v: &str) -> bool {
    let Some((scheme, authority)) = v.split_once("://") else {
        return false;
    };
    if !matches!(scheme, "http" | "https") || authority.contains(['/', '?', '#', '@']) {
        return false;
    }
    loopback_host(authority)
}
fn accepts(value: &str, expected: &str) -> bool {
    value.split(',').any(|part| {
        part.split(';')
            .next()
            .is_some_and(|kind| kind.trim() == expected)
    })
}
fn read_deadline(s: &mut TcpStream, b: &mut [u8], at: Instant) -> Result<usize, (u16, String)> {
    let left = REQUEST_DEADLINE
        .checked_sub(at.elapsed())
        .ok_or((408, "Request timed out.".into()))?;
    s.set_read_timeout(Some(left.min(IO_TIMEOUT)))
        .map_err(|_| (400, "Could not configure request timeout.".into()))?;
    s.read(b).map_err(|e| match e.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => {
            (408, "Request timed out.".into())
        }
        _ => (400, "Could not read request.".into()),
    })
}
// Keep overflow errors inside the JSON-RPC envelope so clients can associate
// the error with their request instead of failing to deserialize the transport.
fn encode_response(body: &Value) -> Vec<u8> {
    let bytes = serde_json::to_vec(body).expect("JSON values are serializable");
    if bytes.len() <= MAX_RESPONSE_BODY {
        return bytes;
    }
    let error = |reply: &Value| json!({"jsonrpc": "2.0",
        "id": reply.get("id").cloned().unwrap_or(Value::Null),
        "error": {"code": -32603, "message": "Monitter broker response exceeded 512 KiB."}});
    let fallback = match body.as_array() {
        Some(replies) => Value::Array(replies.iter().map(error).collect()),
        None => error(body),
    };
    serde_json::to_vec(&fallback).expect("JSON-RPC errors are serializable")
}

fn write_response(mut s: TcpStream, status: u16, body: Option<Value>) -> std::io::Result<()> {
    let has_body = body.is_some();
    let bytes = body.map(|v| encode_response(&v)).unwrap_or_default();
    let reason = match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        406 => "Not Acceptable",
        408 => "Request Timeout",
        411 => "Length Required",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        429 => "Too Many Requests",
        _ => "Error",
    };
    let content_type = if has_body {
        "Content-Type: application/json\r\n"
    } else {
        ""
    };
    write!(s,"HTTP/1.1 {status} {reason}\r\n{content_type}Content-Length: {}\r\nConnection: close\r\n\r\n",bytes.len())?;
    s.write_all(&bytes)?;
    let _ = s.shutdown(Shutdown::Both);
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    fn addr(e: &str) -> &str {
        e.trim_start_matches("http://").trim_end_matches("/mcp")
    }
    fn raw(e: &str, r: &str) -> String {
        let mut s = TcpStream::connect(addr(e)).unwrap();
        s.write_all(r.as_bytes()).unwrap();
        let mut x = String::new();
        s.read_to_string(&mut x).unwrap();
        x
    }
    fn call(e: &str, t: &str, v: Value) -> String {
        let b = serde_json::to_vec(&v).unwrap();
        raw(e,&format!("POST /mcp HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {t}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nMCP-Protocol-Version: 2025-03-26\r\nContent-Length: {}\r\n\r\n{}",b.len(),String::from_utf8(b).unwrap()))
    }
    #[test]
    fn build_queue_reply_above_request_limit_is_preserved() {
        let payload = "x".repeat(MAX_BODY + 1024);
        let b = Broker::start(Arc::new(move |_, name, _| {
            assert_eq!(name, "build_queue_list");
            Ok(json!({"requests": [], "runs": [], "summary": payload}))
        })).unwrap();
        let g = b.session("x", crate::collaboration_mcp::tool_names().iter().map(|name| (*name).to_string()).collect());
        let response = call(&g.endpoint, &g.token, json!({"jsonrpc": "2.0",
            "id": "queue", "method": "tools/call",
            "params": {"name": "build_queue_list", "arguments": {}}}));
        let (headers, body) = response.split_once("\r\n\r\n").unwrap();
        assert!(headers.starts_with("HTTP/1.1 200"));
        let reply: Value = serde_json::from_str(body).unwrap();
        assert_eq!(reply["jsonrpc"], "2.0");
        assert_eq!(reply["id"], "queue");
        let result: Value = serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(result["summary"].as_str().unwrap().len(), MAX_BODY + 1024);
    }

    #[test]
    fn oversized_responses_keep_rpc_ids_for_single_and_batch_calls() {
        let response = json!({"jsonrpc": "2.0", "id": "large",
            "result": {"content": [{"type": "text", "text": "x".repeat(MAX_RESPONSE_BODY)}]}});
        let decode = |value: &Value| serde_json::from_slice::<Value>(&encode_response(value)).unwrap();
        let error = decode(&response);
        assert_eq!(error["jsonrpc"], "2.0");
        assert_eq!(error["id"], "large");
        assert_eq!(error["error"]["code"], -32603);
        assert!(error.get("result").is_none());
        let batch = decode(&json!([response, {"jsonrpc": "2.0", "id": 7, "result": {}}]));
        assert_eq!(batch[0]["id"], "large");
        assert_eq!(batch[1]["id"], 7);
        assert_eq!(batch[1]["error"]["code"], -32603);
    }

    #[test]
    fn auth_lifecycle_and_revoke() {
        let n = Arc::new(AtomicUsize::new(0));
        let seen = n.clone();
        let b = Broker::start(Arc::new(move |task, _, _| {
            seen.fetch_add(1, Ordering::SeqCst);
            Ok(json!({"task":task}))
        }))
        .unwrap();
        let g = b.session("caller", crate::collaboration_mcp::tool_names().iter().map(|name| (*name).to_string()).collect());
        assert!(call(
            &g.endpoint,
            "no",
            json!({"jsonrpc":"2.0","id":1,"method":"ping"})
        )
        .starts_with("HTTP/1.1 401"));
        assert!(call(
            &g.endpoint,
            &g.token,
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"test","version":"1"}}})
        )
        .contains("protocolVersion"));
        assert!(call(&g.endpoint,&g.token,json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_agents","arguments":{}}})).contains("caller"));
        b.revoke(&g.token);
        assert!(call(
            &g.endpoint,
            &g.token,
            json!({"jsonrpc":"2.0","id":3,"method":"ping"})
        )
        .starts_with("HTTP/1.1 401"));
    }

    #[test]
    fn interface_settings_grant_only_advertises_and_invokes_its_two_tools() {
        let b = Broker::start(Arc::new(|_, name, _| Ok(json!({"called":name})))).unwrap();
        let grant = b.session("settings-only", vec!["interface_settings_get".into(), "interface_settings_update".into()]);
        let listing = call(&grant.endpoint, &grant.token, json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}));
        let (_, body) = listing.split_once("\r\n\r\n").unwrap();
        let listed: Value = serde_json::from_str(body).unwrap();
        let names = listed.pointer("/result/tools").and_then(Value::as_array).unwrap().iter()
            .filter_map(|tool| tool.get("name").and_then(Value::as_str)).collect::<Vec<_>>();
        assert_eq!(names, ["interface_settings_get", "interface_settings_update"]);

        let allowed = call(&grant.endpoint, &grant.token, json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"interface_settings_get","arguments":{}}}));
        assert!(allowed.contains("interface_settings_get"));
        let denied = call(&grant.endpoint, &grant.token, json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"delegate_task","arguments":{}}}));
        assert!(denied.contains("Tool is not enabled for this grant."));
        let resources = call(&grant.endpoint, &grant.token, json!({"jsonrpc":"2.0","id":4,"method":"resources/list","params":{}}));
        assert!(resources.contains("Resource access is not enabled for this grant."));
    }
    #[test]
    fn origin_get_and_malformed() {
        let b = Broker::start(Arc::new(|_, _, _| Ok(json!({})))).unwrap();
        let g = b.session("x", crate::collaboration_mcp::tool_names().iter().map(|name| (*name).to_string()).collect());
        assert!(raw(&g.endpoint,"POST /mcp HTTP/1.1\r\nAuthorization: Bearer x\r\nOrigin: https://evil.example\r\nContent-Length: 2\r\n\r\n{}").starts_with("HTTP/1.1 403"));
        assert!(call(
            &g.endpoint,
            &g.token,
            json!({"jsonrpc":"2.0","method":"notifications/initialized"})
        )
        .starts_with("HTTP/1.1 202"));
        assert!(raw(
            &g.endpoint,
            &format!(
                "GET /mcp HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\n\r\n",
                g.token
            )
        )
        .starts_with("HTTP/1.1 405"));
    }

    #[test]
    fn validates_mcp_headers_and_preserves_tool_errors() {
        let b = Broker::start(Arc::new(|_, _, _| {
            Err("Choose a permitted recipient.".into())
        }))
        .unwrap();
        let g = b.session("x", crate::collaboration_mcp::tool_names().iter().map(|name| (*name).to_string()).collect());
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        assert!(raw(&g.endpoint, &format!("POST /mcp HTTP/1.1\r\nHost: example.test\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\n\r\n{body}", g.token, body.len())).starts_with("HTTP/1.1 400"));
        assert!(raw(&g.endpoint, &format!("POST /mcp HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Type: text/plain\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\n\r\n{body}", g.token, body.len())).starts_with("HTTP/1.1 415"));
        assert!(call(&g.endpoint, &g.token, json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_messages","arguments":{}}})).contains("Choose a permitted recipient."));
        assert!(raw(&g.endpoint, &format!("POST /mcp HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer one\r\nAuthorization: Bearer two\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: 2\r\n\r\n{{}}" )).starts_with("HTTP/1.1 400"));
        assert!(!origin_ok("http://localhost:123@evil.example"));
        assert!(!origin_ok("http://127.0.0.1:80/path"));
        assert!(!accepts(
            "xapplication/json, text/event-stream",
            "application/json"
        ));
    }

    #[test]
    fn rejects_ambiguous_or_oversized_http_input_before_dispatch() {
        let b = Broker::start(Arc::new(|_, _, _| Ok(json!({})))).unwrap();
        let g = b.session("x", crate::collaboration_mcp::tool_names().iter().map(|name| (*name).to_string()).collect());
        let headers = format!(
            "Host: localhost\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\n",
            g.token
        );
        assert!(raw(
            &g.endpoint,
            &format!("POST /mcp HTTP/1.1\r\n{headers}Content-Length: 131073\r\n\r\n")
        )
        .starts_with("HTTP/1.1 413"));
        assert!(raw(
            &g.endpoint,
            &format!(
                "POST /mcp HTTP/1.1\r\n{headers}Content-Length: 2\r\nContent-Length: 2\r\n\r\n{{}}"
            )
        )
        .starts_with("HTTP/1.1 400"));
        assert!(raw(
            &g.endpoint,
            &format!("POST /mcp HTTP/1.1\r\n{headers}Origin: http://localhost\r\nOrigin: http://localhost\r\nContent-Length: 2\r\n\r\n{{}}")
        )
        .starts_with("HTTP/1.1 403"));
    }

    #[test]
    fn version_and_batch_rules_are_explicit() {
        let b = Broker::start(Arc::new(|_, _, _| Ok(json!({})))).unwrap();
        let g = b.session("x", crate::collaboration_mcp::tool_names().iter().map(|name| (*name).to_string()).collect());
        let batch = r#"[{"jsonrpc":"2.0","id":1,"method":"ping"}]"#;
        let request = |version: &str| {
            raw(&g.endpoint, &format!(
                "POST /mcp HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nMCP-Protocol-Version: {version}\r\nContent-Length: {}\r\n\r\n{batch}",
                g.token, batch.len()
            ))
        };
        assert!(request("2025-03-26").starts_with("HTTP/1.1 200"));
        assert!(request("2025-06-18").starts_with("HTTP/1.1 200"));
        assert!(request("2025-06-18").contains("-32600"));
        assert!(request("2025-11-25").starts_with("HTTP/1.1 400"));
    }

    #[test]
    fn fragmented_json_request_is_read_to_completion() {
        let b = Broker::start(Arc::new(|_, _, _| Ok(json!({"ok":true})))).unwrap();
        let g = b.session("x", crate::collaboration_mcp::tool_names().iter().map(|name| (*name).to_string()).collect());
        let body = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}";
        let mut stream = TcpStream::connect(addr(&g.endpoint)).unwrap();
        write!(stream, "POST /mcp HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nMCP-Protocol-Version: 2025-06-18\r\nContent-Length: {}\r\n\r\n", g.token, body.len()).unwrap();
        stream.write_all(&body[..11]).unwrap();
        thread::sleep(Duration::from_millis(10));
        stream.write_all(&body[11..]).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    }

    fn chain_request(id: i32) -> Value {
        json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"run_tool_chain","arguments":{
            "steps":[{"tool":"list_agents","arguments":{}},{"tool":"project_roster_list","arguments":{}}],
            "output":{"names":{"step":0,"pointer":"/names"}}
        }}})
    }
    fn rpc_body(response: &str) -> Value {
        serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
    }
    #[test]
    fn tool_chain_scope_and_projection() {
        let b = Broker::start(Arc::new(|task, name, _| {
            assert_eq!(task, "caller");
            Ok(match name {
            "list_agents" => json!({"names":["Ada"],"secret":"hidden"}),
            _ => json!({"roster":[]}),
        }) })).unwrap();
        let limited = b.session("caller", vec!["run_tool_chain".into(), "list_agents".into()]);
        let names = |g: &SessionGrant| {
            let listing = rpc_body(&call(&g.endpoint, &g.token, json!({"jsonrpc":"2.0","id":9,"method":"tools/list"})));
            listing["result"]["tools"].as_array().unwrap().iter().filter_map(|v| v["name"].as_str().map(str::to_owned)).collect::<Vec<_>>()
        };
        assert!(names(&limited).contains(&"run_tool_chain".to_owned()));
        let restricted = b.session("caller", vec!["list_agents".into()]);
        assert!(!names(&restricted).contains(&"run_tool_chain".to_owned()));
        let denied = rpc_body(&call(&limited.endpoint, &limited.token, chain_request(1)));
        assert!(denied.get("error").is_some() || denied.pointer("/result/isError") == Some(&json!(true)));
        let full = b.session("caller", vec!["run_tool_chain".into(), "list_agents".into(), "project_roster_list".into()]);
        assert!(names(&full).contains(&"run_tool_chain".to_owned()));
        for invalid in [Value::Null, json!(1.5)] {
            let mut request = chain_request(3);
            request["id"] = invalid;
            assert_eq!(rpc_body(&call(&full.endpoint, &full.token, request))["error"]["code"], -32600);
        }
        let reply = rpc_body(&call(&full.endpoint, &full.token, chain_request(2)));
        let result: Value = serde_json::from_str(reply.pointer("/result/content/0/text").unwrap().as_str().unwrap()).unwrap();
        assert_eq!(result, json!({"names":["Ada"]}));
    }
    #[test]
    fn tool_chain_revocation_and_cancel_stop_before_next_step() {
        for cancel in [false, true] {
            let entered = Arc::new(AtomicBool::new(false));
            let release = Arc::new(AtomicBool::new(false));
            let calls = Arc::new(AtomicUsize::new(0));
            let (seen, gate, count) = (entered.clone(), release.clone(), calls.clone());
            let b = Broker::start(Arc::new(move |_, _, _| {
                count.fetch_add(1, Ordering::SeqCst);
                seen.store(true, Ordering::Release);
                while !gate.load(Ordering::Acquire) { thread::sleep(Duration::from_millis(1)); }
                Ok(json!({"names":["Ada"],"secret":"hidden"}))
            })).unwrap();
            let g = b.session("caller", vec!["run_tool_chain".into(), "list_agents".into(), "project_roster_list".into()]);
            let (endpoint, token) = (g.endpoint.clone(), g.token.clone());
            let request = thread::spawn(move || call(&endpoint, &token, chain_request(42)));
            let deadline = Instant::now() + Duration::from_secs(2);
            while !entered.load(Ordering::Acquire) { assert!(Instant::now() < deadline); thread::sleep(Duration::from_millis(1)); }
            if cancel {
                // Another grant cannot cancel this request, even with the same id.
                let other = b.session("other", vec!["run_tool_chain".into()]);
                assert!(call(&other.endpoint, &other.token, json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":42}})).starts_with("HTTP/1.1 202"));
                assert!(call(&g.endpoint, &g.token, json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":42}})).starts_with("HTTP/1.1 202"));
            } else { b.revoke(&g.token); }
            release.store(true, Ordering::Release);
            let response = request.join().unwrap();
            assert_eq!(calls.load(Ordering::SeqCst), 1);
            let reply = rpc_body(&response);
            assert!(reply.get("error").is_some() || reply.pointer("/result/isError") == Some(&json!(true)));
            assert!(!response.contains("Ada") && !response.contains("hidden"));
        }
    }
    #[test]
    fn tool_chain_cancel_is_scoped_to_original_grant() {
        let entered = Arc::new(AtomicBool::new(false));
        let release = Arc::new(AtomicBool::new(false));
        let (seen, gate) = (entered.clone(), release.clone());
        let b = Broker::start(Arc::new(move |task, _, _| {
            assert_eq!(task, "caller");
            seen.store(true, Ordering::Release);
            while !gate.load(Ordering::Acquire) { thread::sleep(Duration::from_millis(1)); }
            Ok(json!({"names":["Ada"]}))
        })).unwrap();
        let g = b.session("caller", vec!["run_tool_chain".into(), "list_agents".into(), "project_roster_list".into()]);
        let other = b.session("other", vec!["run_tool_chain".into()]);
        let (endpoint, token) = (g.endpoint.clone(), g.token.clone());
        let request = thread::spawn(move || call(&endpoint, &token, chain_request(42)));
        let deadline = Instant::now() + Duration::from_secs(2);
        while !entered.load(Ordering::Acquire) { assert!(Instant::now() < deadline); thread::sleep(Duration::from_millis(1)); }
        assert!(call(&other.endpoint, &other.token, json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":42}})).starts_with("HTTP/1.1 202"));
        release.store(true, Ordering::Release);
        let reply = rpc_body(&request.join().unwrap());
        let result: Value = serde_json::from_str(reply.pointer("/result/content/0/text").unwrap().as_str().unwrap()).unwrap();
        assert_eq!(result, json!({"names":["Ada"]}));
    }
    #[test]
    fn concurrency_is_bounded() {
        let entered = Arc::new(AtomicUsize::new(0));
        let release = Arc::new(AtomicBool::new(false));
        let seen = entered.clone();
        let gate = release.clone();
        let b = Broker::start(Arc::new(move |_, _, _| {
            seen.fetch_add(1, Ordering::SeqCst);
            while !gate.load(Ordering::Acquire) {
                thread::sleep(Duration::from_millis(1));
            }
            Ok(json!({}))
        }))
        .unwrap();
        let g = b.session("x", crate::collaboration_mcp::tool_names().iter().map(|name| (*name).to_string()).collect());
        let mut streams = Vec::new();
        for _ in 0..MAX_CONCURRENT {
            let mut stream = TcpStream::connect(addr(&g.endpoint)).unwrap();
            let body = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"list_messages\",\"arguments\":{}}}";
            write!(stream, "POST /mcp HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\n\r\n", g.token, body.len()).unwrap();
            stream.write_all(body).unwrap();
            streams.push(stream);
        }
        let deadline = Instant::now() + Duration::from_secs(1);
        while entered.load(Ordering::SeqCst) != MAX_CONCURRENT {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
        assert!(call(
            &g.endpoint,
            &g.token,
            json!({"jsonrpc":"2.0","id":9,"method":"ping"})
        )
        .starts_with("HTTP/1.1 429"));
        release.store(true, Ordering::Release);
        drop(streams);
    }
}
