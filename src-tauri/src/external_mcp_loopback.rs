//! Loopback transport foundation. Not started until lifecycle, audit, scope and
//! end-to-end verification are integrated.
use crate::external_mcp_http::{parse_head_with, public_url_hosts, MAX_HEADER};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::time::{Duration, Instant};

const HEADER_DEADLINE: Duration = Duration::from_secs(10);
const REQUEST_DEADLINE: Duration = Duration::from_secs(20);
const MAX_RESPONSE: usize = 1024 * 1024;

fn tailscale_v4(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    a == 100 && (64..=127).contains(&b)
}

fn is_tailscale_peer(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => tailscale_v4(v4),
        IpAddr::V6(v6) => {
            v6.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0]
                || v6.to_ipv4_mapped().is_some_and(tailscale_v4)
        }
    }
}

pub(crate) fn discover_tailscale_ipv4() -> Option<Ipv4Addr> {
    #[cfg(unix)]
    unsafe {
        let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut head) == 0 {
            let mut found = None;
            let mut current = head;
            while !current.is_null() {
                let entry = &*current;
                if !entry.ifa_addr.is_null()
                    && (*entry.ifa_addr).sa_family as i32 == libc::AF_INET
                    && (entry.ifa_flags as i32 & libc::IFF_UP) != 0
                {
                    let address = &*(entry.ifa_addr as *const libc::sockaddr_in);
                    let ip = Ipv4Addr::from(address.sin_addr.s_addr.to_ne_bytes());
                    if tailscale_v4(ip) {
                        found = Some(ip);
                        break;
                    }
                }
                current = entry.ifa_next;
            }
            libc::freeifaddrs(head);
            return found;
        }
    }
    None
}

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
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn read_request(
    stream: &mut TcpStream,
    port: u16,
) -> Result<(String, Option<String>, &'static str, Value), (u16, &'static str)> {
    let (token, version, transport, _, body) = read_request_with(stream, port, &[], false)?;
    Ok((token, version, transport, body))
}

pub(crate) fn read_request_with(
    stream: &mut TcpStream,
    port: u16,
    extra_hosts: &[String],
    trusted_proxy: bool,
) -> Result<(String, Option<String>, &'static str, Option<String>, Value), (u16, &'static str)> {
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
    let parsed = parse_head_with(&head, port, extra_hosts, trusted_proxy)?;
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
    Ok((
        parsed.token,
        parsed.version,
        parsed.transport,
        parsed.forwarded_for,
        value,
    ))
}

pub(crate) fn write_response(
    stream: &mut TcpStream,
    status: u16,
    body: Option<Value>,
) -> std::io::Result<()> {
    write_response_with(stream, status, false, body)
}

pub(crate) fn write_response_with(
    stream: &mut TcpStream,
    status: u16,
    retry_after: bool,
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
    let retry = if status == 429 && retry_after {
        "Retry-After: 300\r\n"
    } else {
        ""
    };
    write!(stream, "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{retry}Connection: close\r\n\r\n", bytes.len())?;
    stream.write_all(&bytes)
}

enum HttpError {
    Plain(u16, &'static str, bool),
    Json(u16, Value),
}

/// Serve one already-admitted connection. The caller owns connection limits,
/// authentication throttling, audit and lifecycle; this function is deliberately
/// not a listener and does not expose itself over a network.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn serve_connection<F>(stream: TcpStream, port: u16, handler: F)
where
    F: FnOnce(&str, Option<&str>, &'static str, Value) -> Result<Option<Value>, (u16, &'static str)>,
{
    serve_connection_with(stream, port, &[], false, |token, version, transport, _, req| {
        handler(token, version, transport, req)
            .map_err(|(status, msg)| HttpError::Plain(status, msg, status == 429))
    });
}

fn serve_connection_with<F>(
    mut stream: TcpStream,
    port: u16,
    extra_hosts: &[String],
    trusted_proxy: bool,
    handler: F,
) where
    F: FnOnce(
        &str,
        Option<&str>,
        &'static str,
        Option<&str>,
        Value,
    ) -> Result<Option<Value>, HttpError>,
{
    match read_request_with(&mut stream, port, extra_hosts, trusted_proxy) {
        Ok((token, version, transport, forwarded_for, request)) => {
            match handler(&token, version.as_deref(), transport, forwarded_for.as_deref(), request) {
                Ok(Some(response)) => {
                    let _ = write_response_with(&mut stream, 200, false, Some(response));
                }
                Ok(None) => {
                    let _ = write_response_with(&mut stream, 202, false, None);
                }
                Err(HttpError::Plain(status, message, retry)) => {
                    let _ = write_response_with(
                        &mut stream,
                        status,
                        retry,
                        Some(json!({"error": message})),
                    );
                }
                Err(HttpError::Json(status, body)) => {
                    let _ = write_response_with(&mut stream, status, false, Some(body));
                }
            }
        }
        Err((status, message)) => {
            let _ = write_response_with(&mut stream, status, false, Some(json!({"error": message})));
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
    #[test]
    fn paused_all_returns_jsonrpc_32001_without_throttling_and_cancel_bypasses_concurrency_cap() {
        use crate::external_mcp_store::{ExternalMcpClientInput, ExternalMcpPreset, ProjectScope};
        let root = std::env::temp_dir().join(format!("external-mcp-p1-{}", uuid::Uuid::new_v4()));
        let service = crate::Service::open(None, root.clone()).unwrap();
        let agent = service.snapshot().unwrap().agents[0].id.clone();
        service
            .mutate(None, |s| {
                s.projects.push(
                    serde_json::from_value(json!({"id":"p","name":"P","description":""})).unwrap(),
                );
                s.tasks.push(
                    serde_json::from_value(json!({"id":"t","agentId":agent,"title":"T","nativeSessionId":null,"status":"running","createdAt":0,"updatedAt":0,"parentTaskId":null,"channelId":null,"hostId":"h","cwd":"/tmp","provider":"codex","model":"","sandbox":"read-only","projectId":"p"})).unwrap(),
                );
                Ok(())
            })
            .unwrap();
        let mut settings = service.external_mcp_store.projection().unwrap().settings;
        settings.enabled = true;
        settings.paused_all = true;
        let saved = service
            .external_mcp_store
            .save_settings(&settings.revision.clone(), settings)
            .unwrap();
        let input = ExternalMcpClientInput {
            name: "p1".into(),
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
        let created = service
            .external_mcp_store
            .create_client(&saved.settings.revision, input, 1)
            .unwrap();
        let client_id = created.config.clients[0].id.clone();
        let listener = LoopbackServer::start_with_proxy(
            &service,
            0,
            false,
            Some("https://mcp.example.com/mcp".into()),
        )
        .unwrap();
        let send = |host: &str, body: Value| {
            let body = body.to_string();
            let mut socket = TcpStream::connect(("127.0.0.1", listener.port)).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            write!(
                socket,
                "POST /mcp HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nAuthorization: Bearer {}\r\n\r\n{}",
                body.len(),
                created.token,
                body
            )
            .unwrap();
            socket
        };
        for idx in 0..6 {
            let mut resp = send(
                "mcp.example.com",
                json!({"jsonrpc":"2.0","id":idx,"method":"tools/list"}),
            );
            let mut text = String::new();
            resp.read_to_string(&mut text).unwrap();
            assert!(text.starts_with("HTTP/1.1 403"), "expected 403 paused, got: {text}");
            assert!(text.contains("-32001"), "expected -32001 paused code, got: {text}");
        }
        let mut unpaused = service.external_mcp_store.projection().unwrap().settings;
        unpaused.paused_all = false;
        service
            .external_mcp_store
            .save_settings(&unpaused.revision.clone(), unpaused)
            .unwrap();
        // Verify client was not throttled by paused_all requests.
        let mut ok_resp = send(
            "mcp.example.com",
            json!({"jsonrpc":"2.0","id":"list","method":"tools/list"}),
        );
        let mut ok_text = String::new();
        ok_resp.read_to_string(&mut ok_text).unwrap();
        assert!(ok_text.starts_with("HTTP/1.1 200"), "expected 200 after unpause: {ok_text}");

        // Fill max_concurrent_tasks=1 limit (2 permits) with 2 concurrent waits, then cancel one.
        let mut w1 = send(
            "mcp.example.com",
            json!({"jsonrpc":"2.0","id":"w1","method":"tools/call","params":{"name":"monitter_wait_for_task","arguments":{"task_id":"t","timeout_seconds":60}}}),
        );
        assert!(service.external_mcp_wait.wait_until_registered(&client_id, "s:w1"));
        let mut w2 = send(
            "mcp.example.com",
            json!({"jsonrpc":"2.0","id":"w2","method":"tools/call","params":{"name":"monitter_wait_for_task","arguments":{"task_id":"t","timeout_seconds":60}}}),
        );
        assert!(service.external_mcp_wait.wait_until_registered(&client_id, "s:w2"));
        let mut busy_resp = send(
            "mcp.example.com",
            json!({"jsonrpc":"2.0","id":"busy","method":"tools/list"}),
        );
        let mut busy_text = String::new();
        busy_resp.read_to_string(&mut busy_text).unwrap();
        assert!(busy_text.starts_with("HTTP/1.1 503"), "expected 503 at limit: {busy_text}");

        let mut cancel_resp = send(
            "mcp.example.com",
            json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":"w1"}}),
        );
        let mut cancel_text = String::new();
        cancel_resp.read_to_string(&mut cancel_text).unwrap();
        assert!(cancel_text.starts_with("HTTP/1.1 202"), "cancel must bypass limit: {cancel_text}");
        let mut w1_text = String::new();
        w1.read_to_string(&mut w1_text).unwrap();
        assert!(w1_text.starts_with("HTTP/1.1 200"), "cancelled wait must finish: {w1_text}");

        drop(listener);
        let mut w2_text = String::new();
        w2.read_to_string(&mut w2_text).unwrap();
        drop(service);
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// A not-yet-exposed loopback listener (with optional Tailscale reverse-proxy bind).
pub(crate) struct LoopbackServer {
    running: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    pub(crate) port: u16,
    pub(crate) bind_tailscale_ip: bool,
    pub(crate) tailscale_bind: Option<SocketAddr>,
    pub(crate) public_url: Option<String>,
    service: std::sync::Weak<crate::Service>,
}

struct AcceptParams {
    port: u16,
    extra_hosts: Vec<String>,
    trusted_proxy: bool,
    service: std::sync::Weak<crate::Service>,
    live: std::sync::Arc<std::sync::atomic::AtomicBool>,
    active: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    throttle: std::sync::Arc<crate::external_mcp_store::ExternalMcpAuthThrottle>,
    limits: crate::external_mcp_limits::Limits,
    origin: Instant,
}

fn arg_str(request: &Value, key: &str) -> Option<String> {
    request
        .pointer(&format!("/params/arguments/{key}"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn spawn_peer(
    stream: TcpStream,
    peer: SocketAddr,
    params: &AcceptParams,
) -> std::thread::JoinHandle<()> {
    use crate::external_mcp_store::{ExternalMcpAuditEntry, ThrottledAuthDetailed};
    use std::sync::atomic::Ordering;
    let port = params.port;
    let extra_hosts = params.extra_hosts.clone();
    let trusted_proxy = params.trusted_proxy;
    let weak = params.service.clone();
    let live = params.live.clone();
    let active = params.active.clone();
    let throttle = params.throttle.clone();
    let limits = params.limits.clone();
    let origin = params.origin;
    std::thread::spawn(move || {
        #[cfg(unix)]
        let watch_socket = stream.try_clone().ok();
        serve_connection_with(
            stream,
            port,
            &extra_hosts,
            trusted_proxy,
            |token, version, transport, forwarded_for, request| {
                if !live.load(Ordering::Acquire) {
                    return Err(HttpError::Plain(503, "Server stopping", false));
                }
                let svc = weak
                    .upgrade()
                    .ok_or(HttpError::Plain(503, "Server stopped", false))?;
                let now = crate::model::now();
                let ms = origin.elapsed().as_millis().min(u64::MAX as u128) as u64;
                let peer_ip = peer.ip().to_string();
                let rate_key = if trusted_proxy {
                    forwarded_for.unwrap_or(peer_ip.as_str())
                } else {
                    peer_ip.as_str()
                };
                let client = match throttle
                    .attempt_detailed(rate_key, ms, || {
                        svc.external_mcp_store.authenticate_detailed(token, now)
                    })
                    .map_err(|_| HttpError::Plain(503, "Authentication unavailable", false))?
                {
                    ThrottledAuthDetailed::Allowed(client) => client,
                    ThrottledAuthDetailed::Paused => {
                        let id = request.get("id").cloned().unwrap_or(Value::Null);
                        return Err(HttpError::Json(
                            403,
                            json!({"jsonrpc":"2.0","id":id,"error":{"code":-32001,"message":"External MCP is currently paused by the Monitter owner."}}),
                        ));
                    }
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
                            .map_err(|_| HttpError::Plain(503, "Audit unavailable", false))?;
                        return Err(match failure {
                            ThrottledAuthDetailed::Throttled { .. } => HttpError::Plain(
                                429,
                                "Authentication temporarily throttled",
                                true,
                            ),
                            _ => HttpError::Plain(401, "Authentication failed", false),
                        });
                    }
                };
                let is_cancel = request.get("method").and_then(Value::as_str)
                    == Some("notifications/cancelled");
                let _permit = if is_cancel {
                    None
                } else {
                    Some(
                        limits
                            .admit(&client.id, client.max_concurrent_tasks.unwrap_or(8))
                            .ok_or(HttpError::Plain(503, "Client busy", false))?,
                    )
                };
                let started = Instant::now();
                #[cfg(unix)]
                let (disconnect, _watch) = if request.get("method").and_then(Value::as_str)
                    == Some("tools/call")
                    && request.pointer("/params/name").and_then(Value::as_str)
                        == Some("monitter_wait_for_task")
                {
                    let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                    let flag = cancelled.clone();
                    let notify = weak.clone();
                    let socket = watch_socket
                        .ok_or(HttpError::Plain(503, "Disconnect monitoring unavailable", false))?;
                    let watcher = crate::external_mcp_disconnect::DisconnectWatch::start(
                        socket,
                        move || {
                            flag.store(true, Ordering::Release);
                            if let Some(svc) = notify.upgrade() {
                                svc.external_mcp_wait.notify();
                            }
                        },
                    )
                    .map_err(|_| HttpError::Plain(503, "Disconnect monitoring unavailable", false))?;
                    (Some(cancelled), Some(watcher))
                } else {
                    (None, None)
                };
                #[cfg(not(unix))]
                let disconnect = None;
                let tool = request
                    .pointer("/params/name")
                    .and_then(Value::as_str)
                    .filter(|name| crate::external_mcp::TOOLS.iter().any(|t| t.name == *name))
                    .unwrap_or("protocol");
                let outcome = crate::external_mcp::handle_authenticated_with_wait(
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
                    project_id: arg_str(&request, "project_id"),
                    task_id: arg_str(&request, "task_id"),
                    request_id: arg_str(&request, "request_id"),
                    outcome: match &outcome {
                        Ok(Some(response))
                            if response.get("error").is_some()
                                || response.pointer("/result/isError")
                                    == Some(&Value::Bool(true)) =>
                        {
                            "error"
                        }
                        Ok(_) => "handled",
                        Err(_) => "error",
                    }
                    .into(),
                    duration_ms: started.elapsed().as_millis().min(u64::MAX as u128) as u64,
                };
                if crate::external_mcp_interactions::is_resolution(tool) {
                    crate::external_mcp_interactions::audit_resolution(
                        &svc,
                        &request,
                        outcome.as_ref().ok().and_then(Option::as_ref),
                        &mut audit,
                    );
                }
                // Audit failure keeps the request from being reported as successful.
                svc.external_mcp_audit
                    .append(&audit)
                    .map_err(|_| HttpError::Plain(503, "Audit unavailable", false))?;
                outcome.map_err(|_| HttpError::Plain(401, "Client unavailable", false))
            },
        );
        active.fetch_sub(1, Ordering::AcqRel);
    })
}

impl LoopbackServer {
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn start(
        service: &std::sync::Arc<crate::Service>,
        port: u16,
    ) -> Result<Self, String> {
        Self::start_with_proxy(service, port, false, None)
    }

    pub(crate) fn start_with_proxy(
        service: &std::sync::Arc<crate::Service>,
        port: u16,
        bind_tailscale_ip: bool,
        public_url: Option<String>,
    ) -> Result<Self, String> {
        use crate::external_mcp_store::ExternalMcpAuthThrottle;
        use std::sync::{
            atomic::{AtomicBool, AtomicUsize, Ordering},
            Arc,
        };
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();

        let (tailscale_listener, tailscale_bind, tailscale_hosts) = if bind_tailscale_ip {
            let ts_ip = discover_tailscale_ipv4()
                .ok_or_else(|| "No active Tailscale interface (100.64.0.0/10) found.".to_owned())?;
            let ts_listener = TcpListener::bind((ts_ip, port)).map_err(|e| e.to_string())?;
            ts_listener.set_nonblocking(true).map_err(|e| e.to_string())?;
            let ts_addr = ts_listener.local_addr().map_err(|e| e.to_string())?;
            let mut hosts = vec![format!("{ts_ip}:{port}")];
            if let Some(url) = public_url.as_deref() {
                hosts.extend(public_url_hosts(url));
            }
            (Some(ts_listener), Some(ts_addr), hosts)
        } else {
            (None, None, Vec::new())
        };

        let loopback_hosts = public_url
            .as_deref()
            .map(public_url_hosts)
            .unwrap_or_default();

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
                let loopback_params = AcceptParams {
                    port,
                    extra_hosts: loopback_hosts,
                    trusted_proxy: false,
                    service: service.clone(),
                    live: live.clone(),
                    active: active.clone(),
                    throttle: throttle.clone(),
                    limits: limits.clone(),
                    origin,
                };
                let ts_params = AcceptParams {
                    port,
                    extra_hosts: tailscale_hosts,
                    trusted_proxy: true,
                    service,
                    live: live.clone(),
                    active: active.clone(),
                    throttle,
                    limits,
                    origin,
                };
                while live.load(Ordering::Acquire) {
                    let mut index = 0;
                    while index < children.len() {
                        if children[index].is_finished() {
                            let _ = children.swap_remove(index).join();
                        } else {
                            index += 1;
                        }
                    }
                    let mut accepted_any = false;
                    match listener.accept() {
                        Ok((mut stream, peer)) => {
                            accepted_any = true;
                            if active.fetch_add(1, Ordering::AcqRel) >= 32 {
                                active.fetch_sub(1, Ordering::AcqRel);
                                let _ = write_response_with(
                                    &mut stream,
                                    429,
                                    false,
                                    Some(json!({"error":"Server busy"})),
                                );
                            } else {
                                children.push(spawn_peer(stream, peer, &loopback_params));
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                        Err(_) => break,
                    }
                    if let Some(ts_listener) = &tailscale_listener {
                        match ts_listener.accept() {
                            Ok((mut stream, peer)) => {
                                accepted_any = true;
                                if !is_tailscale_peer(peer.ip()) {
                                    drop(stream);
                                } else if active.fetch_add(1, Ordering::AcqRel) >= 32 {
                                    active.fetch_sub(1, Ordering::AcqRel);
                                    let _ = write_response_with(
                                        &mut stream,
                                        429,
                                        false,
                                        Some(json!({"error":"Server busy"})),
                                    );
                                } else {
                                    children.push(spawn_peer(stream, peer, &ts_params));
                                }
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                            Err(_) => break,
                        }
                    }
                    if !accepted_any {
                        std::thread::sleep(Duration::from_millis(10));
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
            bind_tailscale_ip,
            tailscale_bind,
            public_url,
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
