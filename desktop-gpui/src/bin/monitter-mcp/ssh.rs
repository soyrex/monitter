//! A private local OpenSSH forward. The protected socket prevents a same-host
//! port race from redirecting the HTTP bearer before gateway authentication.
use reqwest::blocking::Client;
use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

pub(super) fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 128
        && host
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._@-".contains(&c))
        && host.split('@').count() <= 2
        && host
            .split('@')
            .all(|part| !part.is_empty() && !part.starts_with('-'))
}

#[derive(Default)]
pub(super) struct Policy {
    pub all: bool,
    pub hosts: Vec<String>,
}

impl Policy {
    pub fn allow(&mut self, list: &str) -> Result<(), &'static str> {
        let hosts = list.split(',').map(str::trim);
        for host in hosts {
            if !valid_host(host) {
                return Err("Invalid SSH allowlist.");
            }
            self.hosts.push(host.to_owned());
        }
        Ok(())
    }

    pub fn permits(&self, host: &str) -> bool {
        valid_host(host) && (self.all || self.hosts.iter().any(|allowed| host == allowed))
    }
}

pub(super) struct Tunnel {
    child: Child,
    directory: PathBuf,
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

#[cfg(unix)]
fn create_private_directory() -> std::io::Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    let random = crate::pairing_crypto::random_bytes::<18>().map_err(std::io::Error::other)?;
    let name = format!(
        "monitter-mcp-{}",
        crate::pairing_crypto::bytes_to_base64url(&random)
    );
    // A short path also fits sockaddr_un on macOS.
    let directory = Path::new("/tmp").join(name);
    std::fs::DirBuilder::new().mode(0o700).create(&directory)?;
    Ok(directory)
}

#[cfg(unix)]
pub(super) fn open(
    host: &str,
    port: u16,
    token: &str,
) -> Result<(Client, Tunnel), Box<dyn std::error::Error>> {
    use std::os::unix::fs::FileTypeExt;
    if !valid_host(host) || port == 0 {
        return Err("Invalid SSH target.".into());
    }
    let directory = create_private_directory()?;
    let socket = directory.join("mcp");
    let forward = format!("{}:127.0.0.1:{port}", socket.display());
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
            "-o",
            "ForwardAgent=no",
            "-o",
            "PermitLocalCommand=no",
            "-o",
            "ControlMaster=no",
            "-o",
            "ControlPath=none",
            "-L",
            &forward,
            "--",
            host,
        ])
        .env_remove("MONITTER_MCP_TOKEN")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let child = match child {
        Ok(child) => child,
        Err(error) => {
            let _ = std::fs::remove_dir(&directory);
            return Err(error.into());
        }
    };
    let mut tunnel = Tunnel { child, directory };
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        if tunnel.child.try_wait()?.is_some() {
            return Err("SSH forward failed.".into());
        }
        if socket
            .symlink_metadata()
            .is_ok_and(|metadata| metadata.file_type().is_socket())
        {
            break;
        }
        if Instant::now() >= deadline {
            return Err("SSH forward timed out.".into());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let url = super::endpoint(&format!("http://127.0.0.1:{port}/mcp"))?;
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        "monitter-mcp-transport",
        reqwest::header::HeaderValue::from_static("ssh_tunnel"),
    );
    let probe = super::http_builder(Duration::from_secs(3))
        .default_headers(headers.clone())
        .unix_socket(socket.clone())
        .build()?;
    super::probe_http(&probe, &url, token)?;
    let client = super::http_builder(Duration::from_secs(75))
        .default_headers(headers)
        .unix_socket(socket)
        .build()?;
    Ok((client, tunnel))
}

#[cfg(not(unix))]
pub(super) fn open(
    _: &str,
    _: u16,
    _: &str,
) -> Result<(Client, Tunnel), Box<dyn std::error::Error>> {
    Err("Private OpenSSH forwarding is available on Unix hosts.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_allowlists_match_complete_valid_hosts() {
        let mut policy = Policy::default();
        assert!(!policy.permits("alex@desktop"));
        assert!(policy.allow("alex@desktop, mira").is_ok());
        assert!(policy.permits("alex@desktop") && policy.permits("mira"));
        assert!(!policy.permits("root@desktop") && !policy.permits("mira.example"));
        policy.all = true;
        assert!(!policy.permits("user@-oProxyCommand") && !policy.permits("user@a;b"));
        assert!(!policy.permits(&"a".repeat(129)));
    }
}
