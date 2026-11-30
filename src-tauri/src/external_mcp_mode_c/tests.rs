//! Disposable PairingRegistry/RelayRoom exercised by the actual stdio binary.
use super::*;
use crate::external_mcp_store::{ExternalMcpClientInput, ExternalMcpPreset, ProjectScope};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
};

struct MockRelay {
    address: std::net::SocketAddr,
    running: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    state: Arc<Mutex<MockState>>,
}

#[derive(Default)]
struct MockState {
    registration: Option<Value>,
    peers: HashMap<String, mpsc::Sender<Value>>,
    opaque_frames: Vec<Value>,
}

impl MockRelay {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let running = Arc::new(AtomicBool::new(true));
        let state = Arc::new(Mutex::new(MockState::default()));
        let live = running.clone();
        let mock = state.clone();
        let thread = thread::spawn(move || {
            while live.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let live = live.clone();
                        let mock = mock.clone();
                        thread::spawn(move || {
                            let _ = mock_connection(stream, &mock, &live);
                        });
                    }
                    Err(error) if error.kind() == ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10))
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            address,
            running,
            thread: Some(thread),
            state,
        }
    }

    fn url(&self) -> String {
        format!("ws://{}/relay", self.address)
    }
}

impl Drop for MockRelay {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn mock_connection(
    mut stream: TcpStream,
    mock: &Arc<Mutex<MockState>>,
    running: &AtomicBool,
) -> Result<(), Box<dyn std::error::Error>> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut head = [0; 8192];
    let deadline = Instant::now() + Duration::from_secs(5);
    let websocket = loop {
        let size = stream.peek(&mut head)?;
        if let Some(position) = head[..size].windows(2).position(|bytes| bytes == b"\r\n") {
            break head[..position].starts_with(b"GET /relay?");
        }
        if size == 0 || Instant::now() >= deadline {
            return Err("Mock request closed.".into());
        }
        thread::sleep(Duration::from_millis(3));
    };
    if !websocket {
        let mut reader = BufReader::new(&mut stream);
        let mut request = String::new();
        reader.read_line(&mut request)?;
        let mut token = String::new();
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line)?;
            if line == "\r\n" {
                break;
            }
            let (key, value) = line.split_once(':').ok_or("Invalid mock header.")?;
            if key.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse()?;
            }
            if key.eq_ignore_ascii_case("authorization") {
                token = value
                    .trim()
                    .strip_prefix("Bearer ")
                    .unwrap_or_default()
                    .to_owned();
            }
        }
        let mut bytes = vec![0; length];
        reader.read_exact(&mut bytes)?;
        let mut mock = mock.lock().unwrap();
        let result = if request.starts_with("POST /pairing ") {
            let registration: Value = serde_json::from_slice(&bytes)?;
            assert_eq!(
                registration["invitation"]
                    .as_object()
                    .unwrap()
                    .keys()
                    .map(String::as_str)
                    .collect::<std::collections::BTreeSet<_>>(),
                ["publicKey", "relayUrl", "room", "version"].into(),
            );
            mock.registration = Some(registration["invitation"].clone());
            json!({"code":"123456789","persistent":true,"expiresAt":null,"revocationToken":token})
        } else if request.starts_with("GET /pairing/123456789 ") {
            json!({"invitation":mock.registration})
        } else {
            return Err("Unknown mock registry operation.".into());
        };
        let body = result.to_string();
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body)?;
        return Ok(());
    }
    let mut ws = tungstenite::accept(stream)?;
    let join = read_json(&mut ws)?.ok_or("Missing mock join.")?;
    let role = join["role"].as_str().ok_or("Missing mock role.")?;
    let other = match role {
        "desktop" => "mobile",
        "mobile" => "desktop",
        _ => return Err("Invalid mock role.".into()),
    };
    if join["type"] != "join" {
        return Err("Invalid mock join.".into());
    }
    ws.get_ref()
        .set_read_timeout(Some(Duration::from_millis(25)))?;
    let (tx, rx) = mpsc::channel();
    {
        let mut state = mock.lock().unwrap();
        if state.peers.contains_key(role) {
            return Err("Mock role already joined.".into());
        }
        tx.send(json!({"type":"joined"}))?;
        if let Some(peer) = state.peers.get(other) {
            peer.send(json!({"type":"peer"}))?;
            tx.send(json!({"type":"peer"}))?;
        }
        state.peers.insert(role.into(), tx);
    }
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        while running.load(Ordering::Acquire) {
            while let Ok(frame) = rx.try_recv() {
                send_json(&mut ws, frame)?;
            }
            let Some(frame) = read_json(&mut ws)? else {
                continue;
            };
            match frame["type"].as_str() {
                Some("ping") => send_json(&mut ws, json!({"type":"pong"}))?,
                Some("hello" | "secure") => {
                    let mut state = mock.lock().unwrap();
                    if let Some(peer) = state.peers.get(other) {
                        peer.send(frame.clone())?;
                    }
                    state.opaque_frames.push(frame);
                }
                _ => return Err("Unexpected cleartext relay frame.".into()),
            }
        }
        Ok(())
    })();
    let mut state = mock.lock().unwrap();
    state.peers.remove(role);
    if let Some(peer) = state.peers.get(other) {
        let _ = peer.send(json!({"type":"peer_left"}));
    }
    result
}

struct FixturePath(PathBuf);

impl Drop for FixturePath {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn eventually<T>(mut get: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(value) = get() {
            return value;
        }
        assert!(Instant::now() < deadline, "Fixture event timed out.");
        thread::sleep(Duration::from_millis(20));
    }
}

fn status(service: &Arc<Service>) -> Value {
    let mut value = serde_json::to_value(service.external_mcp_store.projection().unwrap()).unwrap();
    service
        .external_mcp_mode_c
        .augment_config(service, &mut value)
        .unwrap();
    value
}

#[test]
#[ignore = "requires the packaged monitter-mcp executable in MONITTER_MCP_FIXTURE_BIN"]
fn packaged_mode_c_bridge_enrolls_uses_relay_then_upgrades_to_direct() {
    let executable = std::env::var_os("MONITTER_MCP_FIXTURE_BIN").expect("fixture bridge path");
    let mock = MockRelay::start();
    let root =
        FixturePath(std::env::temp_dir().join(format!("mode-c-fixture-{}", uuid::Uuid::new_v4())));
    let service = Service::open(None, root.0.clone()).unwrap();
    let mode = &service.external_mcp_mode_c;
    mode.reconcile(&service).unwrap();
    assert!(status(&service).get("remote").is_none());
    assert!(mock.state.lock().unwrap().registration.is_none());

    let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
    let store = &service.external_mcp_store;
    let mut settings = store.projection().unwrap().settings;
    settings.enabled = true;
    settings.relay_rendezvous_enabled = true;
    settings.relay_url = mock.url();
    settings.direct_ws_port = occupied.local_addr().unwrap().port();
    settings.ssh_hint = Some("private-ssh.example".into());
    let saved = store
        .save_settings(&settings.revision.clone(), settings)
        .unwrap();
    let client = store
        .create_client(
            &saved.settings.revision,
            ExternalMcpClientInput {
                name: "mode-c fixture".into(),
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
            },
            crate::model::now(),
        )
        .unwrap();

    mode.reconcile(&service).unwrap();
    eventually(|| (status(&service)["remote"]["relayConnected"] == true).then_some(()));
    assert!(status(&service)["remote"]["directError"].is_string());
    let command = || {
        let mut program = Command::new(&executable);
        program
            .env("MONITTER_MCP_CLIENT_ID", &client.client_id)
            .env("MONITTER_MCP_TOKEN", &client.token)
            .env("MONITTER_MCP_RELAY_URL", mock.url())
            .env("MONITTER_MCP_STATE", root.0.join("client.json"))
            .env_remove("MONITTER_MCP_URL")
            .env_remove("MONITTER_MCP_ALLOW_SSH")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        program
    };

    let mut pairing = Process(command().args(["--pin", "123456789"]).spawn().unwrap());
    let pending = eventually(|| {
        status(&service)["remote"]["pending"][0]
            .as_object()
            .cloned()
    });
    let verification = pending["verification"].as_str().unwrap();
    assert!(mode
        .command(
            &service,
            json!({"command":"approvePending","id":pending["id"],
        "verification":"invalid","expectedRevision":client.config.settings.revision})
        )
        .is_err());
    mode.command(
        &service,
        json!({"command":"approvePending","id":pending["id"],
        "verification":verification,"expectedRevision":client.config.settings.revision}),
    )
    .unwrap();
    writeln!(pairing.0.stdin.take().unwrap(), "{verification}").unwrap();
    assert!(eventually(|| pairing.0.try_wait().unwrap()).success());
    assert!(!std::fs::read_to_string(root.0.join("client.json"))
        .unwrap()
        .contains(&client.token));

    let roundtrip = || {
        let mut client = Process(command().arg("--remote").spawn().unwrap());
        let mut stdin = client.0.stdin.take().unwrap();
        writeln!(stdin, "{}", json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"fixture","version":"1"}}})).unwrap();
        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc":"2.0","method":"notifications/initialized"})
        )
        .unwrap();
        writeln!(stdin, "{}", json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"monitter_list_projects","arguments":{}}})).unwrap();
        drop(stdin);
        assert!(eventually(|| client.0.try_wait().unwrap()).success());
        let replies: Vec<Value> = BufReader::new(client.0.stdout.take().unwrap())
            .lines()
            .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
            .collect();
        assert_eq!(replies.len(), 2);
        assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(replies[1]["id"], 2);
        assert!(replies[1]["result"]["content"].is_array());
    };
    roundtrip();
    let latest = || {
        service
            .external_mcp_audit
            .read_recent(50)
            .unwrap()
            .into_iter()
            .find(|entry| entry.tool == "monitter_list_projects")
            .unwrap()
            .transport
    };
    assert_eq!(latest(), "cloudflare_e2ee_relay");

    let mut settings = store.projection().unwrap().settings;
    let next = TcpListener::bind("127.0.0.1:0").unwrap();
    settings.direct_ws_port = next.local_addr().unwrap().port();
    drop(next);
    store
        .save_settings(&settings.revision.clone(), settings.clone())
        .unwrap();
    mode.reconcile(&service).unwrap();
    eventually(|| (status(&service)["remote"]["relayConnected"] == true).then_some(()));
    roundtrip();
    assert_eq!(latest(), "direct_lan_ws");
    let frames = &mock.state.lock().unwrap().opaque_frames;
    for frame in frames {
        let text = frame.to_string();
        assert!(!text.contains(&client.token));
        assert!(!text.contains("private-ssh.example"));
        assert!(!text.contains("monitter_list_projects"));
    }
    // Explicitly stop transports so the fixture can release its private profile.
    mode.stop();
    assert!(TcpStream::connect(("127.0.0.1", settings.direct_ws_port)).is_err());
}
