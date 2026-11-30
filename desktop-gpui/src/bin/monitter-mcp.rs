//! Local stdio-to-HTTP adapter for the external MCP gateway.
//! Remote transports deliberately fail closed until their authenticated implementation exists.
use std::io::{self, BufRead, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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

fn run() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args_os().len() != 1 {
        return Err("remote and command-line options are not yet supported".into());
    }
    let url = endpoint(
        &std::env::var("MONITTER_MCP_URL").unwrap_or_else(|_| "http://127.0.0.1:19439/mcp".into()),
    )?;
    let token =
        std::env::var("MONITTER_MCP_TOKEN").map_err(|_| "MONITTER_MCP_TOKEN is required")?;
    if !token.starts_with("mnt_ext_") || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("invalid MCP token format".into());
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
        let initialize = value.get("method").and_then(|v| v.as_str()) == Some("initialize");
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
            let result = (|| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
                let response = client.post(url).bearer_auth(token).header("content-type", "application/json").body(line).send()?.error_for_status()?;
                let mut body = Vec::new();
                response.take((MAX_RESPONSE + 1) as u64).read_to_end(&mut body)?;
                if body.len() > MAX_RESPONSE { return Err("response exceeds limit".into()); }
                Ok(body)
            })();
            if let Some(id) = id {
                let body = match result {
                    Ok(body) if serde_json::from_slice::<serde_json::Value>(&body).ok().is_some_and(|v| v.get("id") == Some(&id)) => serde_json::to_vec(&serde_json::from_slice::<serde_json::Value>(&body).unwrap()).unwrap(),
                    _ => serde_json::to_vec(&serde_json::json!({"jsonrpc":"2.0","id":id,"error":{"code":-32603,"message":"External MCP transport failed"}})).unwrap(),
                };
                if let Ok(mut out) = stdout.lock() { let _ = out.write_all(&body); let _ = out.write_all(b"\n"); let _ = out.flush(); }
            }
        }));
        if initialize {
            if let Some(worker) = workers.pop() {
                let _ = worker.join();
            }
        }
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
    use super::endpoint;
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
