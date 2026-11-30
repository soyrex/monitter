//! Local stdio-to-HTTP adapter for the external MCP gateway.
//! Direct and relay transports fail closed until their authenticated implementation exists.
use std::io::{self, BufRead, Read, Write};
use std::net::TcpListener;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use std::time::Instant;

const MAX_REQUEST: usize = 256 * 1024;
const MAX_RESPONSE: usize = 1024 * 1024;

fn endpoint(raw: &str) -> Result<url::Url, &'static str> {
    let url = url::Url::parse(raw).map_err(|_| "invalid MCP URL")?;
    if url.scheme() != "http"
        || !matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
        || url.port().is_none()
        || url.path() != "/mcp"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("MCP URL must be an explicit loopback HTTP /mcp endpoint");
    }
    let mut url = url;
    if url.host_str() == Some("localhost") {
        url.set_host(Some("127.0.0.1"))
            .map_err(|_| "invalid loopback host")?;
    }
    Ok(url)
}

fn valid_ssh_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 128
        && !host.starts_with('-')
        && host
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._@-".contains(&c))
        && host.matches('@').count() <= 1
        && !host.starts_with('@')
        && !host.ends_with('@')
}

struct Tunnel(Child);
impl Drop for Tunnel {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start_ssh(host: &str, token: &str) -> Result<(url::Url, Tunnel), Box<dyn std::error::Error>> {
    if !valid_ssh_host(host) {
        return Err("invalid SSH host".into());
    }
    let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    let forward = format!("127.0.0.1:{port}:127.0.0.1:19439");
    let child = Command::new("ssh")
        .args([
            "-N",
            "-T",
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "ExitOnForwardFailure=yes",
            "-o",
            "ConnectTimeout=5",
            "-L",
            &forward,
            "--",
            host,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let mut tunnel = Tunnel(child);
    let url = endpoint(&format!("http://127.0.0.1:{port}/mcp"))?;
    let probe = reqwest::blocking::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(2))
        .build()?;
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if tunnel.0.try_wait()?.is_some() {
            return Err("SSH tunnel exited before authentication".into());
        }
        let reply = probe.post(url.clone()).bearer_auth(token).json(&serde_json::json!({"jsonrpc":"2.0","id":"monitter-ssh-probe","method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"monitter-mcp","version":"1"}}})).send();
        if let Ok(reply) = reply {
            if reply.status().is_success() {
                let mut body = Vec::new();
                reply
                    .take((MAX_RESPONSE + 1) as u64)
                    .read_to_end(&mut body)?;
                if body.len() <= MAX_RESPONSE {
                    if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&body) {
                        if value["id"] == "monitter-ssh-probe"
                            && value["result"]["serverInfo"]["name"] == "monitter-external-mcp"
                        {
                            return Ok((url, tunnel));
                        }
                    }
                }
            }
            return Err("SSH tunnel authentication probe failed".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("SSH tunnel timed out".into())
}

fn forward(
    client: &reqwest::blocking::Client,
    url: url::Url,
    token: &str,
    line: Vec<u8>,
    protocol: Option<&str>,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let mut request = client
        .post(url)
        .bearer_auth(token)
        .header("content-type", "application/json");
    if let Some(protocol) = protocol {
        request = request.header("MCP-Protocol-Version", protocol);
    }
    let response = request.body(line).send()?.error_for_status()?;
    let mut body = Vec::new();
    response
        .take((MAX_RESPONSE + 1) as u64)
        .read_to_end(&mut body)?;
    if body.len() > MAX_RESPONSE {
        return Err("response exceeds limit".into());
    }
    Ok(body)
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut args = std::env::args().skip(1);
    let mut ssh_host = None;
    let ssh_env = std::env::var("MONITTER_MCP_ALLOW_SSH").unwrap_or_default();
    let mut allow_ssh = ssh_env == "1";
    let mut ssh_allow = if ssh_env.is_empty() || ssh_env == "1" {
        None
    } else {
        Some(ssh_env)
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--allow-ssh" => allow_ssh = true,
            "--ssh-allow" if ssh_allow.is_none() => {
                ssh_allow = Some(args.next().ok_or("--ssh-allow requires a host list")?)
            }
            "--ssh" if ssh_host.is_none() => {
                ssh_host = Some(args.next().ok_or("--ssh requires a host")?)
            }
            _ => return Err("unsupported or duplicate option".into()),
        }
    }
    if let Some(host) = &ssh_host {
        let listed = if let Some(list) = &ssh_allow {
            let hosts: Vec<_> = list.split(',').collect();
            if hosts.iter().any(|h| !valid_ssh_host(h)) {
                return Err("invalid SSH allowlist".into());
            }
            hosts.contains(&host.as_str())
        } else {
            false
        };
        if !valid_ssh_host(host) || (!allow_ssh && !listed) {
            return Err("SSH host is invalid or not explicitly allowed".into());
        }
    }
    let url = endpoint(
        &std::env::var("MONITTER_MCP_URL").unwrap_or_else(|_| "http://127.0.0.1:19439/mcp".into()),
    )?;
    let token =
        std::env::var("MONITTER_MCP_TOKEN").map_err(|_| "MONITTER_MCP_TOKEN is required")?;
    if !token.starts_with("mnt_ext_") || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("invalid MCP token format".into());
    }
    // Fail closed: the local-forward port cannot yet be bound atomically by
    // this process and transferred to ssh. A competing local listener could
    // receive the bearer token during the authentication probe.
    if ssh_host.is_some() {
        return Err(
            "SSH transport is unavailable pending local port ownership verification".into(),
        );
    }
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(75))
        .build()?;
    let stdout = Arc::new(Mutex::new(io::stdout()));
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let mut workers = Vec::new();
    let mut protocol: Option<String> = None;
    loop {
        let mut line = Vec::new();
        let count = input
            .by_ref()
            .take((MAX_REQUEST + 2) as u64)
            .read_until(b'\n', &mut line)?;
        if count == 0 {
            break;
        }
        if line.len() > MAX_REQUEST || !line.ends_with(b"\n") {
            return Err("stdio request exceeds limit or lacks newline".into());
        }
        let value: serde_json::Value = serde_json::from_slice(&line)?;
        let id = value.get("id").cloned();
        let method = value.get("method").and_then(|v| v.as_str());
        if method == Some("initialize") {
            if protocol.is_some() || id.is_none() {
                return Err("invalid repeated initialize".into());
            }
            let body = forward(&client, url.clone(), &token, line, None)?;
            let reply: serde_json::Value = serde_json::from_slice(&body)?;
            if reply.get("id") != id.as_ref() {
                return Err("invalid initialize response id".into());
            }
            let version = reply
                .pointer("/result/protocolVersion")
                .and_then(|v| v.as_str())
                .ok_or("initialize did not negotiate a protocol")?;
            if !matches!(version, "2025-03-26" | "2025-06-18") {
                return Err("unsupported negotiated protocol".into());
            }
            protocol = Some(version.to_owned());
            let mut out = stdout.lock().map_err(|_| "stdout lock failed")?;
            serde_json::to_writer(&mut *out, &reply)?;
            out.write_all(b"\n")?;
            out.flush()?;
            continue;
        }
        let Some(version) = protocol.clone() else {
            return Err("initialize required before requests".into());
        };
        if method == Some("notifications/initialized") {
            forward(&client, url.clone(), &token, line, Some(&version))?;
            continue;
        }
        // Bound the number of concurrent long polls and preserve cancellation handling.
        workers.retain(|worker: &std::thread::JoinHandle<()>| !worker.is_finished());
        if workers.len() >= 32 {
            return Err("too many concurrent stdio requests".into());
        }
        let client = client.clone();
        let url = url.clone();
        let token = token.clone();
        let stdout = stdout.clone();
        workers.push(std::thread::spawn(move || {
            let result = forward(&client, url, &token, line, Some(&version));
            if let Some(id) = id {
                let body = match result {
                    Ok(body) if serde_json::from_slice::<serde_json::Value>(&body).ok().is_some_and(|v| v.get("id") == Some(&id)) => serde_json::to_vec(&serde_json::from_slice::<serde_json::Value>(&body).unwrap()).unwrap(),
                    _ => serde_json::to_vec(&serde_json::json!({"jsonrpc":"2.0","id":id,"error":{"code":-32603,"message":"External MCP transport failed"}})).unwrap(),
                };
                if let Ok(mut out) = stdout.lock() { let _ = out.write_all(&body); let _ = out.write_all(b"\n"); let _ = out.flush(); }
            }
        }));
    }
    for worker in workers {
        let _ = worker.join();
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("monitter-mcp: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::{endpoint, forward, valid_ssh_host};
    #[test]
    fn forwards_json_and_bearer_to_loopback_fixture() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                .unwrap();
            let mut input = Vec::new();
            let mut chunk = [0; 1024];
            while !input.windows(4).any(|window| window == b"\r\n\r\n") {
                let count = stream.read(&mut chunk).unwrap();
                assert!(count > 0 && input.len() + count <= 8192);
                input.extend_from_slice(&chunk[..count]);
            }
            let request = String::from_utf8_lossy(&input);
            assert!(request.starts_with("POST /mcp HTTP/1.1"));
            assert!(
                request
                    .to_ascii_lowercase()
                    .contains("authorization: bearer mnt_ext_fixture")
            );
            assert!(
                request
                    .to_ascii_lowercase()
                    .contains("mcp-protocol-version: 2025-06-18")
            );
            let body = r#"{"jsonrpc":"2.0","id":1,"result":{}}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
        });
        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .build()
            .unwrap();
        let url = endpoint(&format!("http://127.0.0.1:{port}/mcp")).unwrap();
        let body = forward(
            &client,
            url,
            "mnt_ext_fixture",
            b"{}".to_vec(),
            Some("2025-06-18"),
        )
        .unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap()["id"],
            1
        );
        server.join().unwrap();
    }

    #[test]
    fn rejects_unsafe_ssh_hosts() {
        for host in [
            "",
            "-oProxyCommand=x",
            "a b",
            "a:22",
            "a;id",
            "a/dir",
            "a$HOME",
            "a`id`",
            "@host",
            "a@",
            "a@b@c",
        ] {
            assert!(!valid_ssh_host(host), "{host}");
        }
        for host in ["alex@desktop.tailnet", "desktop-1"] {
            assert!(valid_ssh_host(host));
        }
    }
    #[test]
    fn only_explicit_loopback_http_is_accepted() {
        assert!(endpoint("http://127.0.0.1:19439/mcp").is_ok());
        assert!(endpoint("http://localhost:19439/mcp").is_ok());
        for url in [
            "http://localhost.evil:19439/mcp",
            "http://127.0.0.2:19439/mcp",
            "https://localhost:19439/mcp",
            "http://localhost:19439/mcp?x=1",
            "http://a@localhost:19439/mcp",
        ] {
            assert!(endpoint(url).is_err());
        }
    }
}
