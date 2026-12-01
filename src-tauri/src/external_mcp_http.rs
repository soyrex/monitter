//! Strict HTTP request-head validation for the external loopback gateway.
//! This module does not bind or accept connections.

pub(crate) const MAX_HEADER: usize = 16 * 1024;
pub(crate) const MAX_BODY: usize = 256 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RequestHead {
    pub token: String,
    pub length: usize,
    pub version: Option<String>,
    pub transport: &'static str,
    pub forwarded_for: Option<String>,
}

pub(crate) fn public_url_hosts(url: &str) -> Vec<String> {
    let Ok(parsed) = url::Url::parse(url.trim()) else {
        return Vec::new();
    };
    let Some(host) = parsed.host_str() else {
        return Vec::new();
    };
    let host = host.to_ascii_lowercase();
    let mut hosts = Vec::new();
    match parsed.port() {
        Some(port) => {
            hosts.push(format!("{host}:{port}"));
            if port == 443 {
                hosts.push(host);
            }
        }
        None => {
            hosts.push(format!("{host}:443"));
            hosts.push(host);
        }
    }
    hosts
}

/// Accept only a complete header with no body bytes. The caller reads it under
/// a separate deadline and checks body length while reading under its deadline.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn parse_head(bytes: &[u8], port: u16) -> Result<RequestHead, (u16, &'static str)> {
    parse_head_with(bytes, port, &[], false)
}

pub(crate) fn parse_head_with(
    bytes: &[u8],
    port: u16,
    extra_hosts: &[String],
    trusted_proxy: bool,
) -> Result<RequestHead, (u16, &'static str)> {
    if bytes.len() > MAX_HEADER {
        return Err((413, "Headers are too large"));
    }
    if !bytes.ends_with(b"\r\n\r\n") {
        return Err((400, "Incomplete headers"));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| (400, "Invalid headers"))?;
    let mut lines = text.split("\r\n");
    match lines.next() {
        Some("POST /mcp HTTP/1.1") => {}
        Some("GET /mcp HTTP/1.1") => {
            return Err((405, "This server does not offer an SSE stream."))
        }
        _ => return Err((404, "MCP endpoint is /mcp")),
    }
    let mut host = None;
    let mut length = None;
    let mut token = None;
    let mut version = None;
    let mut content_type = None;
    let mut ssh_hint = false;
    let mut forwarded_for = None;
    for line in lines {
        if line.is_empty() {
            break;
        }
        let (name, value) = line.split_once(':').ok_or((400, "Malformed header"))?;
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err((400, "Malformed header name"));
        }
        let value = value.trim();
        if value.bytes().any(|b| b.is_ascii_control()) {
            return Err((400, "Invalid header value"));
        }
        match name.to_ascii_lowercase().as_str() {
            "origin" => return Err((403, "Browser origin is not allowed")),
            "transfer-encoding" => return Err((400, "Transfer encoding is not supported")),
            "host" => {
                if host.replace(value.to_owned()).is_some() {
                    return Err((400, "Duplicate host"));
                }
            }
            "content-length" => {
                let n = value
                    .parse::<usize>()
                    .map_err(|_| (400, "Invalid content length"))?;
                if n > MAX_BODY {
                    return Err((413, "Request body is too large"));
                }
                if length.replace(n).is_some() {
                    return Err((400, "Duplicate content length"));
                }
            }
            "authorization" => {
                if token.is_some() {
                    return Err((400, "Duplicate authorization"));
                }
                token = Some(
                    value
                        .strip_prefix("Bearer ")
                        .filter(|v| !v.is_empty())
                        .unwrap_or("")
                        .to_owned(),
                );
            }
            "mcp-protocol-version" => {
                if version.is_some() {
                    return Err((400, "Duplicate protocol version"));
                }
                if !matches!(value, "2025-03-26" | "2025-06-18") {
                    return Err((400, "Unsupported protocol version"));
                }
                version = Some(value.to_owned());
            }
            // OpenSSH forwarding terminates at the same local HTTP listener.
            // This bridge-supplied label is audit metadata only.
            "monitter-mcp-transport" if value == "ssh_tunnel" => ssh_hint = true,
            "content-type" => {
                if content_type.replace(value.to_ascii_lowercase()).is_some() {
                    return Err((400, "Duplicate content type"));
                }
            }
            "x-forwarded-for" if trusted_proxy => {
                if let Some(ip) = value
                    .rsplit(',')
                    .map(str::trim)
                    .find_map(|part| part.parse::<std::net::IpAddr>().ok())
                {
                    forwarded_for = Some(ip.to_string());
                }
            }
            "x-real-ip" if trusted_proxy && forwarded_for.is_none() => {
                if let Ok(ip) = value.trim().parse::<std::net::IpAddr>() {
                    forwarded_for = Some(ip.to_string());
                }
            }
            _ => {}
        }
    }
    let host_value = host.as_deref().unwrap_or_default().to_ascii_lowercase();
    let local_ip_host = format!("127.0.0.1:{port}");
    let localhost_host = format!("localhost:{port}");
    let allowed_host = host_value == local_ip_host
        || host_value == localhost_host
        || extra_hosts.iter().any(|h| h.eq_ignore_ascii_case(&host_value));
    if !allowed_host {
        return Err((400, "Host must match listener"));
    }
    if !content_type
        .as_deref()
        .is_some_and(|v| v.split(';').next().map(str::trim) == Some("application/json"))
    {
        return Err((415, "Content-Type must be application/json"));
    }
    Ok(RequestHead {
        // Missing and malformed credentials reach the common authentication
        // path so they are throttled and audited like invalid bearer tokens.
        token: token.unwrap_or_default(),
        length: length.ok_or((411, "Content-Length is required"))?,
        version,
        transport: if trusted_proxy {
            "reverse_proxy_https"
        } else if ssh_hint {
            "ssh_tunnel"
        } else {
            "loopback_http"
        },
        forwarded_for,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn valid(extra: &str) -> String {
        format!("POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:19439\r\nContent-Type: application/json\r\nContent-Length: 2\r\nAuthorization: Bearer test\r\n{extra}\r\n")
    }
    #[test]
    fn accepts_only_loopback_and_explicit_length() {
        assert_eq!(
            parse_head(valid("").as_bytes(), 19439).unwrap().transport,
            "loopback_http"
        );
        assert_eq!(
            parse_head(
                valid("Monitter-MCP-Transport: ssh_tunnel\r\n").as_bytes(),
                19439
            )
            .unwrap()
            .transport,
            "ssh_tunnel"
        );
        assert!(parse_head(valid("Origin: http://localhost\r\n").as_bytes(), 19439).is_err());
        assert!(parse_head(valid("Transfer-Encoding: chunked\r\n").as_bytes(), 19439).is_err());
        assert!(parse_head(valid("Content-Length: 2\r\n").as_bytes(), 19439).is_err());
        assert!(parse_head(
            valid("")
                .replace("127.0.0.1:19439", "localhost:19440")
                .as_bytes(),
            19439
        )
        .is_err());
        let extra = public_url_hosts("https://mcp.example.com/mcp");
        let proxied = parse_head_with(
            valid("X-Forwarded-For: 198.51.100.1, 203.0.113.9\r\n")
                .replace("127.0.0.1:19439", "mcp.example.com")
                .as_bytes(),
            19439,
            &extra,
            true,
        )
        .unwrap();
        assert_eq!(proxied.transport, "reverse_proxy_https");
        assert_eq!(proxied.forwarded_for.as_deref(), Some("203.0.113.9"));
        let untrusted = parse_head_with(
            valid("X-Forwarded-For: 203.0.113.9\r\nContent-Type: application/json ; charset=utf-8\r\n")
                .replace("Content-Type: application/json\r\n", "")
                .as_bytes(),
            19439,
            &extra,
            false,
        )
        .unwrap();
        assert_eq!(untrusted.forwarded_for, None);
        assert!(parse_head_with(
            valid("Origin: https://evil.example\r\n")
                .replace("127.0.0.1:19439", "mcp.example.com")
                .as_bytes(),
            19439,
            &extra,
            true,
        )
        .is_err());
    }
}
