//! Loopback transport foundation. Not started until lifecycle, audit, scope and
//! end-to-end verification are integrated.
use crate::external_mcp_http::{parse_head, MAX_HEADER};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

const HEADER_DEADLINE: Duration = Duration::from_secs(10);
const REQUEST_DEADLINE: Duration = Duration::from_secs(20);
const MAX_RESPONSE: usize = 1024 * 1024;

fn read_until(
    stream: &mut TcpStream,
    dest: &mut [u8],
    deadline: Instant,
) -> Result<usize, (u16, &'static str)> {
    let remaining = deadline
        .checked_duration_since(Instant::now())
        .ok_or((408, "Request timed out"))?;
    stream
        .set_read_timeout(Some(remaining))
        .map_err(|_| (400, "Read error"))?;
    stream.read(dest).map_err(|e| match e.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => (408, "Request timed out"),
        _ => (400, "Read error"),
    })
}

/// Reads exactly one request. No authentication token or request content is logged.
pub(crate) fn read_request(
    stream: &mut TcpStream,
    port: u16,
) -> Result<(String, Option<String>, &'static str, Value), (u16, &'static str)> {
    let started = Instant::now();
    let mut head = Vec::new();
    let mut one = [0u8; 1];
    loop {
        if head.len() >= MAX_HEADER {
            return Err((413, "Headers are too large"));
        }
        if read_until(stream, &mut one, started + HEADER_DEADLINE)? == 0 {
            return Err((400, "Incomplete headers"));
        }
        head.push(one[0]);
        if head.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let parsed = parse_head(&head, port)?;
    let mut body = vec![0u8; parsed.length];
    let mut pos = 0;
    while pos < body.len() {
        let count = read_until(stream, &mut body[pos..], started + REQUEST_DEADLINE)?;
        if count == 0 {
            return Err((400, "Incomplete body"));
        }
        pos += count;
    }
    let value = serde_json::from_slice(&body).map_err(|_| (400, "Invalid JSON"))?;
    Ok((parsed.token, parsed.version, parsed.transport, value))
}

pub(crate) fn write_response(
    stream: &mut TcpStream,
    status: u16,
    body: Option<Value>,
) -> std::io::Result<()> {
    let mut bytes = body.map(|value| {
        let serialized = serde_json::to_vec(&value).unwrap_or_default();
        if serialized.len() <= MAX_RESPONSE { return serialized; }
        let id = value.get("id").cloned().unwrap_or(Value::Null);
        serde_json::to_vec(&json!({"jsonrpc":"2.0","id":id,"error":{"code":-32603,"message":"Response exceeds limit"}})).unwrap_or_default()
    }).unwrap_or_default();
    if bytes.len() > MAX_RESPONSE {
        bytes.clear();
    }
    let reason = match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        411 => "Length Required",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        429 => "Too Many Requests",
        503 => "Service Unavailable",
        _ => "Error",
    };
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let retry = if status == 429 {
        "Retry-After: 300\r\n"
    } else {
        ""
    };
    write!(stream, "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{retry}Connection: close\r\n\r\n", bytes.len())?;
    stream.write_all(&bytes)
}

/// Serve one already-admitted connection. The caller owns connection limits,
/// authentication throttling, audit and lifecycle; this function is deliberately
/// not a listener and does not expose itself over a network.
pub(crate) fn serve_connection<F>(mut stream: TcpStream, port: u16, handler: F)
where
    F: FnOnce(&str, Option<&str>, &'static str, Value) -> Result<Option<Value>, (u16, &'static str)>,
{
    match read_request(&mut stream, port) {
        Ok((token, version, transport, request)) => match handler(&token, version.as_deref(), transport, request) {
            Ok(Some(response)) => {
                let _ = write_response(&mut stream, 200, Some(response));
            }
            Ok(None) => {
                let _ = write_response(&mut stream, 202, None);
            }
            Err((status, message)) => {
                let _ = write_response(&mut stream, status, Some(json!({"error":message})));
            }
        },
        Err((status, message)) => {
            let _ = write_response(&mut stream, status, Some(json!({"error":message})));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    #[test]
    fn authenticated_fixture_http_dispatch() {
        use crate::external_mcp_store::{ExternalMcpClientInput, ExternalMcpPreset, ProjectScope};
        let root = std::env::temp_dir().join(format!("external-mcp-http-{}", uuid::Uuid::new_v4()));
        let service = crate::Service::open(None, root.clone()).unwrap();
        let store = &service.external_mcp_store;
        let mut settings = store.projection().unwrap().settings;
        settings.enabled = true;
        let config = store
            .save_settings(&settings.revision.clone(), settings)
            .unwrap();
        let input = ExternalMcpClientInput {
            name: "fixture".into(),
            public_key: None,
            enabled: true,
            project_scope: ProjectScope::AllProjects,
            preset: ExternalMcpPreset::ReadOnly,
            can_answer_questions: false,
            can_resolve_approvals: false,
            can_decline_file_changes: false,
            can_decline_approvals: false,
            allow_permanent_rules: false,
            allowed_agent_ids: None,
            allowed_sandboxes: None,
            max_concurrent_tasks: Some(1),
            expires_at: None,
        };
        let client = store
            .create_client(&config.settings.revision, input, crate::model::now())
            .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let worker_service = service.clone();
        let worker = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            serve_connection(stream, addr.port(), |token, version, _, value| {
                crate::external_mcp::handle_authenticated(
                    &worker_service,
                    token,
                    version.unwrap_or("2025-03-26"),
                    value,
                )
                .map_err(|_| (401, "Authentication failed"))
            });
        });
        let mut socket = TcpStream::connect(addr).unwrap();
        let body = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"monitter_list_projects"}}).to_string();
        write!(socket, "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nAuthorization: Bearer {}\r\n\r\n{}", addr.port(), body.len(), client.token, body).unwrap();
        let mut response = String::new();
        socket.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 200"));
        let payload: Value =
            serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(payload["id"], 1);
        assert!(payload["result"]["content"].is_array());
        worker.join().unwrap();
        drop(service);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn gated_listener_accepts_authenticated_disposable_client() {
        use crate::external_mcp_store::{ExternalMcpClientInput, ExternalMcpPreset, ProjectScope};
        let root =
            std::env::temp_dir().join(format!("external-mcp-listener-{}", uuid::Uuid::new_v4()));
        let service = crate::Service::open(None, root.clone()).unwrap();
        let store = &service.external_mcp_store;
        let mut settings = store.projection().unwrap().settings;
        settings.enabled = true;
        let config = store
            .save_settings(&settings.revision.clone(), settings)
            .unwrap();
        let input = ExternalMcpClientInput {
            name: "fixture".into(),
            public_key: None,
            enabled: true,
            project_scope: ProjectScope::AllProjects,
            preset: ExternalMcpPreset::ReadOnly,
            can_answer_questions: false,
            can_resolve_approvals: false,
            can_decline_file_changes: false,
            can_decline_approvals: false,
            allow_permanent_rules: false,
            allowed_agent_ids: None,
            allowed_sandboxes: None,
            max_concurrent_tasks: Some(1),
            expires_at: None,
        };
        let client = store
            .create_client(&config.settings.revision, input, crate::model::now())
            .unwrap();
        let listener = LoopbackServer::start(&service, 0).unwrap();
        let mut socket = TcpStream::connect(("127.0.0.1", listener.port)).unwrap();
        let body = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"monitter_list_projects"}}).to_string();
        write!(socket, "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nAuthorization: Bearer {}\r\n\r\n{}", listener.port, body.len(), client.token, body).unwrap();
        let mut response = String::new();
        socket.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 200"));
        let payload: Value =
            serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(payload["id"], 1);
        assert!(payload["result"]["content"].is_array());
        drop(listener);
        drop(service);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    #[ignore = "requires a separately built monitter-mcp fixture binary"]
    fn stdio_bridge_to_authenticated_gateway_fixture() {
        use crate::external_mcp_store::{ExternalMcpClientInput, ExternalMcpPreset, ProjectScope};
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};
        let binary =
            std::env::var_os("MONITTER_MCP_FIXTURE_BIN").expect("fixture binary path required");
        let root =
            std::env::temp_dir().join(format!("external-mcp-stdio-{}", uuid::Uuid::new_v4()));
        let service = crate::Service::open(None, root.clone()).unwrap();
        let store = &service.external_mcp_store;
        let mut settings = store.projection().unwrap().settings;
        settings.enabled = true;
        let config = store
            .save_settings(&settings.revision.clone(), settings)
            .unwrap();
        let input = ExternalMcpClientInput {
            name: "fixture".into(),
            public_key: None,
            enabled: true,
            project_scope: ProjectScope::AllProjects,
            preset: ExternalMcpPreset::ReadOnly,
            can_answer_questions: false,
            can_resolve_approvals: false,
            can_decline_file_changes: false,
            can_decline_approvals: false,
            allow_permanent_rules: false,
            allowed_agent_ids: None,
            allowed_sandboxes: None,
            max_concurrent_tasks: Some(1),
            expires_at: None,
        };
        let client = store
            .create_client(&config.settings.revision, input, crate::model::now())
            .unwrap();
        let listener = LoopbackServer::start(&service, 0).unwrap();
        let mut child = Command::new(binary)
            .env(
                "MONITTER_MCP_URL",
                format!("http://127.0.0.1:{}/mcp", listener.port),
            )
            .env("MONITTER_MCP_TOKEN", &client.token)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        writeln!(input, "{}", json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}})).unwrap();
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        let init: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        writeln!(input, "{}", json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"monitter_list_projects"}})).unwrap();
        line.clear();
        output.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], 2);
        assert!(reply["result"]["structuredContent"].is_object());
        drop(input);
        assert!(child.wait().unwrap().success());
        drop(listener);
        drop(service);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn gated_listener_throttles_and_audits_failed_auth() {
        let root =
            std::env::temp_dir().join(format!("external-mcp-throttle-{}", uuid::Uuid::new_v4()));
        let service = crate::Service::open(None, root.clone()).unwrap();
        let mut settings = service.external_mcp_store.projection().unwrap().settings;
        settings.enabled = true;
        service
            .external_mcp_store
            .save_settings(&settings.revision.clone(), settings)
            .unwrap();
        let listener = LoopbackServer::start(&service, 0).unwrap();
        for attempt in 1..=5 {
            let mut socket = TcpStream::connect(("127.0.0.1", listener.port)).unwrap();
            let authorization = if attempt == 1 {
                ""
            } else {
                "Authorization: Bearer invalid\r\n"
            };
            write!(socket, "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: 2\r\n{}\r\n{{}}", listener.port, authorization).unwrap();
            let mut response = String::new();
            socket.read_to_string(&mut response).unwrap();
            if attempt < 5 {
                assert!(response.starts_with("HTTP/1.1 401"));
            } else {
                assert!(response.starts_with("HTTP/1.1 429"));
                assert!(response.contains("Retry-After: 300"));
            }
        }
        let audit = service.external_mcp_audit.read_recent(10).unwrap();
        assert_eq!(audit.len(), 5);
        assert!(audit.iter().all(|entry| entry.outcome == "failed_auth"));
        drop(listener);
        drop(service);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[cfg(unix)]
    #[test]
    fn long_poll_cancels_on_notification_disconnect_and_stop() {
        use crate::external_mcp_store::{ExternalMcpClientInput, ExternalMcpPreset, ProjectScope};
        let root =
            std::env::temp_dir().join(format!("external-mcp-wait-http-{}", uuid::Uuid::new_v4()));
        let service = crate::Service::open(None, root.clone()).unwrap();
        let agent = service.snapshot().unwrap().agents[0].id.clone();
        service.mutate(None, |s| {
            s.projects.push(serde_json::from_value(json!({"id":"p","name":"P","description":""})).unwrap());
            s.tasks.push(serde_json::from_value(json!({"id":"t","agentId":agent,"title":"T","nativeSessionId":null,"status":"running","createdAt":0,"updatedAt":0,"parentTaskId":null,"channelId":null,"hostId":"h","cwd":"/tmp","provider":"codex","model":"","sandbox":"read-only","projectId":"p"})).unwrap());
            Ok(())
        }).unwrap();
        let mut settings = service.external_mcp_store.projection().unwrap().settings;
        settings.enabled = true;
        let config = service
            .external_mcp_store
            .save_settings(&settings.revision.clone(), settings)
            .unwrap();
        let input = ExternalMcpClientInput {
            name: "fixture".into(),
            public_key: None,
            enabled: true,
            project_scope: ProjectScope::AllProjects,
            preset: ExternalMcpPreset::TaskRunner,
            can_answer_questions: false,
            can_resolve_approvals: false,
            can_decline_file_changes: false,
            can_decline_approvals: false,
            allow_permanent_rules: false,
            allowed_agent_ids: None,
            allowed_sandboxes: None,
            max_concurrent_tasks: Some(1),
            expires_at: None,
        };
        let client = service
            .external_mcp_store
            .create_client(&config.settings.revision, input, crate::model::now())
            .unwrap();
        let id = &client.config.clients[0].id;
        let listener = LoopbackServer::start(&service, 0).unwrap();
        let send = |body: Value| {
            let body = body.to_string();
            let mut socket = TcpStream::connect(("127.0.0.1", listener.port)).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            write!(socket, "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nAuthorization: Bearer {}\r\n\r\n{}", listener.port, body.len(), client.token, body).unwrap();
            socket
        };
        let wait = |id: &str| json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"monitter_wait_for_task","arguments":{"task_id":"t","timeout_seconds":60}}});
        let mut first = send(wait("w"));
        assert!(service.external_mcp_wait.wait_until_registered(id, "s:w"));
        let mut cancellation = send(
            json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":"w"}}),
        );
        let mut reply = String::new();
        cancellation.read_to_string(&mut reply).unwrap();
        assert!(reply.starts_with("HTTP/1.1 202"));
        reply.clear();
        first.read_to_string(&mut reply).unwrap();
        assert!(reply.starts_with("HTTP/1.1 200"));
        assert!(service.external_mcp_wait.wait_until_removed(id, "s:w"));
        let second = send(wait("d"));
        assert!(service.external_mcp_wait.wait_until_registered(id, "s:d"));
        drop(second);
        assert!(service.external_mcp_wait.wait_until_removed(id, "s:d"));
        let mut third = send(wait("stop"));
        assert!(service
            .external_mcp_wait
            .wait_until_registered(id, "s:stop"));
        drop(send);
        drop(listener);
        reply.clear();
        third.read_to_string(&mut reply).unwrap();
        assert!(reply.starts_with("HTTP/1.1 200"));
        assert!(service.external_mcp_wait.wait_until_removed(id, "s:stop"));
        drop(service);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn parses_disposable_loopback_request() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let writer = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(addr).unwrap();
            write!(stream, "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nAuthorization: Bearer test\r\n\r\n{{}}", addr.port()).unwrap();
        });
        let (mut stream, _) = listener.accept().unwrap();
        let (token, _, _, request) = read_request(&mut stream, addr.port()).unwrap();
        assert_eq!(token, "test");
        assert_eq!(request, json!({}));
        writer.join().unwrap();
    }
}

/// A not-yet-exposed loopback listener. Owner lifecycle must not start this
/// until the complete security and protocol acceptance gates have passed.
pub(crate) struct LoopbackServer {
    running: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    pub(crate) port: u16,
    service: std::sync::Weak<crate::Service>,
}
impl LoopbackServer {
    pub(crate) fn start(
        service: &std::sync::Arc<crate::Service>,
        port: u16,
    ) -> Result<Self, String> {
        use crate::external_mcp_store::{
            ExternalMcpAuditEntry, ExternalMcpAuthThrottle, ThrottledAuth,
        };
        use std::sync::{
            atomic::{AtomicBool, AtomicUsize, Ordering},
            Arc,
        };
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port))
            .map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let running = Arc::new(AtomicBool::new(true));
        let live = running.clone();
        let active = Arc::new(AtomicUsize::new(0));
        let throttle = Arc::new(ExternalMcpAuthThrottle::default());
        let limits = crate::external_mcp_limits::Limits::default();
        let service = Arc::downgrade(service);
        let server_service = service.clone();
        let origin = Instant::now();
        let thread = std::thread::Builder::new()
            .name("external-mcp-loopback".into())
            .spawn(move || {
                let mut children: Vec<std::thread::JoinHandle<()>> = Vec::new();
                while live.load(Ordering::Acquire) {
                    let mut index = 0;
                    while index < children.len() {
                        if children[index].is_finished() {
                            let _ = children.swap_remove(index).join();
                        } else {
                            index += 1;
                        }
                    }
                    match listener.accept() {
                        Ok((mut stream, peer)) => {
                            if active.fetch_add(1, Ordering::AcqRel) >= 32 {
                                active.fetch_sub(1, Ordering::AcqRel);
                                let _ = write_response(
                                    &mut stream,
                                    429,
                                    Some(json!({"error":"Server busy"})),
                                );
                                continue;
                            }
                            let (weak, live, active, throttle, limits) = (
                                service.clone(),
                                live.clone(),
                                active.clone(),
                                throttle.clone(),
                                limits.clone(),
                            );
                            children.push(std::thread::spawn(move || {
                                #[cfg(unix)]
                                let watch_socket = stream.try_clone().ok();
                                serve_connection(stream, port, |token, version, transport, request| {
                                    if !live.load(Ordering::Acquire) {
                                        return Err((503, "Server stopping"));
                                    }
                                    let svc = weak.upgrade().ok_or((503, "Server stopped"))?;
                                    let now = crate::model::now();
                                    let ms =
                                        origin.elapsed().as_millis().min(u64::MAX as u128) as u64;
                                    let client = match throttle
                                        .attempt(&peer.ip().to_string(), ms, || {
                                            svc.external_mcp_store.authenticate(token, now)
                                        })
                                        .map_err(|_| (503, "Authentication unavailable"))?
                                    {
                                        ThrottledAuth::Allowed(client) => client,
                                        failure => {
                                            let audit = ExternalMcpAuditEntry {
                                                ts: now,
                                                client_id: None,
                                                client_name: None,
                                                transport: transport.into(),
                                                tool: "authentication".into(),
                                                project_id: None,
                                                task_id: None,
                                                request_id: None,
                                                outcome: "failed_auth".into(),
                                                duration_ms: 0,
                                            };
                                            svc.external_mcp_audit
                                                .append(&audit)
                                                .map_err(|_| (503, "Audit unavailable"))?;
                                            return Err(match failure {
                                                ThrottledAuth::Throttled { .. } => {
                                                    (429, "Authentication temporarily throttled")
                                                }
                                                _ => (401, "Authentication failed"),
                                            });
                                        }
                                    };
                                    let _permit = limits
                                        .admit(&client.id, client.max_concurrent_tasks.unwrap_or(8))
                                        .ok_or((503, "Client busy"))?;
                                    let started = Instant::now();
                                    #[cfg(unix)]
                                    let (disconnect, _watch) = if request
                                        .get("method")
                                        .and_then(Value::as_str)
                                        == Some("tools/call")
                                        && request.pointer("/params/name").and_then(Value::as_str)
                                            == Some("monitter_wait_for_task")
                                    {
                                        let cancelled = std::sync::Arc::new(
                                            std::sync::atomic::AtomicBool::new(false),
                                        );
                                        let flag = cancelled.clone();
                                        let notify = weak.clone();
                                        let socket = watch_socket
                                            .ok_or((503, "Disconnect monitoring unavailable"))?;
                                        let watcher =
                                            crate::external_mcp_disconnect::DisconnectWatch::start(
                                                socket,
                                                move || {
                                                    flag.store(true, Ordering::Release);
                                                    if let Some(svc) = notify.upgrade() {
                                                        svc.external_mcp_wait.notify();
                                                    }
                                                },
                                            )
                                            .map_err(
                                                |_| (503, "Disconnect monitoring unavailable"),
                                            )?;
                                        (Some(cancelled), Some(watcher))
                                    } else {
                                        (None, None)
                                    };
                                    #[cfg(not(unix))]
                                    let disconnect = None;
                                    let tool = request
                                        .pointer("/params/name")
                                        .and_then(Value::as_str)
                                        .filter(|name| {
                                            crate::external_mcp::TOOLS
                                                .iter()
                                                .any(|t| t.name == *name)
                                        })
                                        .unwrap_or("protocol");
                                    let outcome =
                                        crate::external_mcp::handle_authenticated_with_wait(
                                            &svc,
                                            token,
                                            transport,
                                            version.unwrap_or("2025-03-26"),
                                            request.clone(),
                                            cfg!(unix),
                                            disconnect,
                                            Some(live.clone()),
                                        );
                                    let mut audit = ExternalMcpAuditEntry {
                                        ts: now,
                                        client_id: Some(client.id),
                                        client_name: Some(client.name),
                                        transport: transport.into(),
                                        tool: tool.into(),
                                        project_id: None,
                                        task_id: None,
                                        request_id: None,
                                        outcome: match &outcome {
                                            Ok(Some(response))
                                                if response.get("error").is_some()
                                                    || response.pointer("/result/isError")
                                                        == Some(&Value::Bool(true)) => "error",
                                            Ok(_) => "handled",
                                            Err(_) => "error",
                                        }.into(),
                                        duration_ms: started
                                            .elapsed()
                                            .as_millis()
                                            .min(u64::MAX as u128)
                                            as u64,
                                    };
                                    if crate::external_mcp_interactions::is_resolution(tool) {
                                        crate::external_mcp_interactions::audit_resolution(
                                            &svc, &request, outcome.as_ref().ok().and_then(Option::as_ref),
                                            &mut audit,
                                        );
                                    }
                                    // Audit failure keeps the request from being reported as successful.
                                    svc.external_mcp_audit
                                        .append(&audit)
                                        .map_err(|_| (503, "Audit unavailable"))?;
                                    outcome.map_err(|_| (401, "Client unavailable"))
                                });
                                active.fetch_sub(1, Ordering::AcqRel);
                            }));
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(10))
                        }
                        Err(_) => break,
                    }
                }
                for child in children {
                    let _ = child.join();
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            running,
            thread: Some(thread),
            port,
            service: server_service,
        })
    }
}
impl Drop for LoopbackServer {
    fn drop(&mut self) {
        self.running
            .store(false, std::sync::atomic::Ordering::Release);
        if let Some(service) = self.service.upgrade() {
            service.external_mcp_wait.cancel_all();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
