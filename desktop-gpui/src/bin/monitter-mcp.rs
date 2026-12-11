//! Local stdio-to-HTTP adapter for the external MCP gateway.
//! Supports loopback HTTP and opt-in paired remote transports.
#[path = "../../../src-tauri/src/external_mcp_private_file.rs"]
mod external_mcp_private_file;
#[path = "../../../src-tauri/src/external_mcp_remote.rs"]
#[allow(dead_code)]
mod external_mcp_remote;
#[path = "../../../src-tauri/src/external_mcp_protocol.rs"]
mod protocol;
#[path = "monitter-mcp/mode_c.rs"]
mod mode_c;
#[path = "../pairing_crypto.rs"]
mod pairing_crypto;
#[path = "monitter-mcp/ssh.rs"]
mod ssh;

use std::io::{self, BufRead, Read, Write};
use std::net::TcpListener;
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

fn verify_initialize(
    reply: &serde_json::Value,
    id: &serde_json::Value,
) -> Result<String, &'static str> {
    if reply.get("id") != Some(id) {
        return Err("Invalid initialize response ID.");
    }
    let version = reply
        .pointer("/result/protocolVersion")
        .and_then(|v| v.as_str())
        .ok_or("Initialize did not negotiate a protocol.")?;
    if !matches!(version, "2025-03-26" | "2025-06-18") {
        return Err("Unsupported negotiated protocol.");
    }
    Ok(version.to_owned())
}

fn http_builder(timeout: Duration) -> reqwest::blocking::ClientBuilder {
    reqwest::blocking::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(3))
        .timeout(timeout)
}

fn probe_http(
    client: &reqwest::blocking::Client,
    url: &url::Url,
    token: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    use serde_json::{json, Value};
    let id = json!("monitter-transport-probe");
    let message = mode_c::initialize(&id, "2025-06-18");
    let result = forward(
        client,
        url.clone(),
        token,
        serde_json::to_vec(&message)?,
        None,
    )?;
    let result: Value = serde_json::from_slice(&result)?;
    verify_initialize(&result, &id)?;
    if result
        .pointer("/result/serverInfo/name")
        .and_then(Value::as_str)
        != Some("monitter-external-mcp")
    {
        return Err("Unexpected authenticated MCP server.".into());
    }
    Ok(())
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut args = std::env::args().skip(1);
    let mut ssh_host = None;
    let mut pin = None;
    let mut remote = false;
    let mut ssh = ssh::Policy::default();
    if let Ok(value) = std::env::var("MONITTER_MCP_ALLOW_SSH") {
        if value == "1" {
            ssh.all = true;
        } else if !value.is_empty() {
            ssh.allow(&value)?;
        }
    }
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--remote" => remote = true,
            "--pin" if pin.is_none() => {
                pin = Some(args.next().ok_or("--pin requires nine digits.")?)
            }
            "--allow-ssh" => ssh.all = true,
            "--ssh-allow" => ssh.allow(&args.next().ok_or("--ssh-allow requires a host list.")?)?,
            "--ssh" if ssh_host.is_none() => {
                ssh_host = Some(args.next().ok_or("--ssh requires a host.")?)
            }
            _ => return Err("Unsupported or duplicate option.".into()),
        }
    }
    let token =
        std::env::var("MONITTER_MCP_TOKEN").map_err(|_| "MONITTER_MCP_TOKEN is required.")?;
    if !token.starts_with("mnt_ext_")
        || !(9..=512).contains(&token.len())
        || !token.bytes().all(|b| b.is_ascii_graphic())
    {
        return Err("Invalid MCP token format.".into());
    }
    if let Some(pin) = pin {
        if ssh_host.is_some() {
            return Err("Pairing uses the secure relay.".into());
        }
        return mode_c::pair(&pin, &token);
    }
    let url = endpoint(
        &std::env::var("MONITTER_MCP_URL").unwrap_or_else(|_| "http://127.0.0.1:19439/mcp".into()),
    )?;
    if remote {
        if ssh_host.is_some() {
            return Err("Use --ssh-allow for automatic SSH routing.".into());
        }
        return mode_c::run(url, token, ssh);
    }
    let (client, _tunnel) = if let Some(host) = ssh_host {
        if !ssh.permits(&host) {
            return Err("SSH host must be explicitly allowed.".into());
        }
        let (client, tunnel) = ssh::open(&host, url.port().ok_or("SSH port required.")?, &token)?;
        (client, Some(tunnel))
    } else {
        (http_builder(Duration::from_secs(75)).build()?, None)
    };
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
        let mut value: serde_json::Value = serde_json::from_slice(&line)?;
        let id = value.get("id").cloned();
        let method = value.get("method").and_then(|v| v.as_str());
        if method == Some("initialize") {
            if protocol.is_some() || id.is_none() {
                return Err("invalid repeated initialize".into());
            }
            // Older deployed gateways require an exact revision in the initial offer.
            let requested = value.pointer("/params/protocolVersion").and_then(|v| v.as_str());
            let offer = requested.and_then(protocol::negotiate).ok_or("Missing protocol version")?;
            value["params"]["protocolVersion"] = offer.into();
            let body = forward(&client, url.clone(), &token, serde_json::to_vec(&value)?, None)?;
            let reply: serde_json::Value = serde_json::from_slice(&body)?;
            protocol = Some(verify_initialize(
                &reply,
                id.as_ref().ok_or("Initialize requires an ID.")?,
            )?);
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
    use super::{endpoint, forward};
    use crate::ssh::valid_host as valid_ssh_host;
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
            assert!(request
                .to_ascii_lowercase()
                .contains("authorization: bearer mnt_ext_fixture"));
            assert!(request
                .to_ascii_lowercase()
                .contains("mcp-protocol-version: 2025-06-18"));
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
