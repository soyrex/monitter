//! Discover only the running local Tailscale node's existing network identity.
use std::{
    io::{ErrorKind, Read},
    net::IpAddr,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use serde::Deserialize;

const MAX_STATUS_BYTES: usize = 128 * 1024;
const TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Identity {
    pub dns_name: String,
    pub addresses: Vec<IpAddr>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Status {
    backend_state: String,
    #[serde(rename = "Self")]
    node: Option<Node>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Node {
    online: bool,
    #[serde(rename = "DNSName")]
    dns_name: String,
    #[serde(rename = "TailscaleIPs")]
    tailscale_ips: Vec<IpAddr>,
}

fn valid_name(name: &str) -> bool {
    name.len() <= 253
        && name.ends_with(".ts.net")
        && name.len() > ".ts.net".len()
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_alphanumeric)
                && label
                    .as_bytes()
                    .last()
                    .is_some_and(u8::is_ascii_alphanumeric)
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

fn tailscale_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, _, _] = ip.octets();
            a == 100 && (64..=127).contains(&b)
        }
        IpAddr::V6(ip) => ip.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

fn parse_status(bytes: &[u8], local_addresses: &[IpAddr]) -> Option<Identity> {
    let status: Status = serde_json::from_slice(bytes).ok()?;
    if status.backend_state != "Running" {
        return None;
    }
    let node = status.node?;
    if !node.online {
        return None;
    }
    let name = node.dns_name.strip_suffix('.').unwrap_or(&node.dns_name);
    if !valid_name(name) {
        return None;
    }
    let mut addresses = Vec::new();
    for ip in node.tailscale_ips {
        if tailscale_ip(ip) && local_addresses.contains(&ip) && !addresses.contains(&ip) {
            addresses.push(ip);
        }
    }
    if addresses.is_empty() {
        return None;
    }
    Some(Identity {
        dns_name: name.to_owned(),
        addresses,
    })
}

/// A missing CLI, stopped daemon, malformed response, or timeout is normal.
/// The caller supplies actual addresses from UP interfaces, not DNS answers.
#[cfg(unix)]
pub(super) fn discover(local_addresses: &[IpAddr]) -> Option<Identity> {
    use std::os::fd::AsRawFd;

    if !local_addresses.iter().copied().any(tailscale_ip) {
        return None;
    }
    let mut child = Command::new("tailscale")
        .args(["status", "--json", "--peers=false"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let result = (|| {
        let mut stdout = child.stdout.take()?;
        let fd = stdout.as_raw_fd();
        // Nonblocking reads ensure even a descendant retaining the pipe cannot
        // hold up startup after the deadline.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return None;
        }
        let deadline = Instant::now() + TIMEOUT;
        let mut data = Vec::new();
        let mut buf = [0_u8; 8192];
        let mut eof = false;
        let mut success = None;
        loop {
            loop {
                match stdout.read(&mut buf) {
                    Ok(0) => {
                        eof = true;
                        break;
                    }
                    Ok(n) => {
                        if data.len() + n > MAX_STATUS_BYTES {
                            return None;
                        }
                        data.extend_from_slice(&buf[..n]);
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(_) => return None,
                }
            }
            if success.is_none() {
                if let Some(status) = child.try_wait().ok()? {
                    success = Some(status.success());
                }
            }
            if eof && success.is_some() {
                return success
                    .filter(|v| *v)
                    .and_then(|_| parse_status(&data, local_addresses));
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    })();
    // try_wait reaps a completed child; killing an already reaped child is harmless.
    let _ = child.kill();
    let _ = child.wait();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn status(state: &str, online: bool, name: &str, ips: &[&str]) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({"BackendState":state,"Self":{"Online":online,"DNSName":name,"TailscaleIPs":ips}})).unwrap()
    }
    fn ip(value: &str) -> IpAddr {
        value.parse().unwrap()
    }
    #[test]
    fn accepts_only_self_addresses_present_on_local_interfaces() {
        let local = [ip("100.121.168.57"), ip("fd7a:115c:a1e0::2f2c:a83a")];
        let bytes = status(
            "Running",
            true,
            "omarchy.tail38b849.ts.net.",
            &[
                "100.121.168.57",
                "100.121.168.57",
                "fd7a:115c:a1e0::2f2c:a83a",
                "8.8.8.8",
            ],
        );
        assert_eq!(
            parse_status(&bytes, &local),
            Some(Identity {
                dns_name: "omarchy.tail38b849.ts.net".into(),
                addresses: local.to_vec()
            })
        );
    }
    #[test]
    fn rejects_invalid_names_and_untrusted_suffixes() {
        let local = [ip("100.121.168.57")];
        for name in [
            "ts.net",
            ".ts.net",
            "bad..ts.net",
            "-bad.ts.net",
            "bad-.ts.net",
            "Bad.ts.net",
            "bad.ts.net.evil",
            "evilts.net",
            "bad.ts.net..",
            "bad_thing.ts.net",
        ] {
            assert_eq!(
                parse_status(&status("Running", true, name, &["100.121.168.57"]), &local),
                None,
                "{name}"
            );
        }
        assert!(!valid_name(&format!("{}.ts.net", "a".repeat(64))));
    }
    #[test]
    fn rejects_offline_stale_nonlocal_and_non_tailscale_identity() {
        let local = [ip("100.121.168.57"), ip("192.168.1.3"), ip("fd00::1")];
        assert!(parse_status(
            &status("Stopped", true, "a.ts.net", &["100.121.168.57"]),
            &local
        )
        .is_none());
        assert!(parse_status(
            &status("Running", false, "a.ts.net", &["100.121.168.57"]),
            &local
        )
        .is_none());
        for addr in [
            "100.121.168.58",
            "192.168.1.3",
            "fd00::1",
            "100.128.0.1",
            "fd7a:115c:a1e1::1",
        ] {
            assert!(
                parse_status(&status("Running", true, "a.ts.net", &[addr]), &local).is_none(),
                "{addr}"
            );
        }
        assert!(parse_status(b"{}", &local).is_none());
    }
}

#[cfg(not(unix))]
pub(super) fn discover(_local_addresses: &[IpAddr]) -> Option<Identity> {
    None
}
