//! Transient provider routes. A route is bound to the exact saved SSH host,
//! not its display name. No changes to task_hosts, sessions or persisted agents.
use crate::model::{AcpLaunch, Host};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};

#[derive(Clone)]
pub(crate) struct Route {
    host: Host,
    socket: PathBuf,
    owner_port: Option<u16>,
    worker_port: Option<u16>,
}

fn routes() -> &'static Mutex<HashMap<String, Route>> {
    static ROUTES: OnceLock<Mutex<HashMap<String, Route>>> = OnceLock::new();
    ROUTES.get_or_init(Default::default)
}

pub(crate) fn matches(host: &Host, machine: &str, user: &str) -> bool {
    host.kind == "ssh"
        && !machine.trim_end_matches('.').is_empty()
        && !user.is_empty()
        && matches!(host.port, 0 | 22)
        && host
            .address
            .trim()
            .trim_end_matches('.')
            .eq_ignore_ascii_case(machine.trim_end_matches('.'))
        && host.user.trim() == user
}

pub(crate) struct Lease(String, #[cfg(unix)] std::fs::Metadata);
impl Drop for Lease {
    fn drop(&mut self) {
        if let Ok(mut map) = routes().lock() {
            if let Some(route) = map.remove(&self.0) {
                #[cfg(unix)]
                if let Ok(meta) = route.socket.symlink_metadata() {
                    use std::os::unix::fs::{FileTypeExt, MetadataExt};
                    if meta.file_type().is_socket()
                        && meta.ino() == self.1.ino()
                        && meta.dev() == self.1.dev()
                    {
                        let _ = std::fs::remove_file(route.socket);
                    }
                }
            }
        }
    }
}

pub(crate) fn register(
    host: Host,
    socket: PathBuf,
    owner_port: Option<u16>,
    worker_port: Option<u16>,
) -> Result<Lease, String> {
    if owner_port.is_some() != worker_port.is_some() || worker_port == Some(0) {
        return Err("Invalid linked collaboration endpoint.".into());
    }
    let mut map = routes().lock().map_err(|_| "Linked hosts unavailable.")?;
    if map.contains_key(&host.id) {
        return Err("This execution host is already linked.".into());
    }
    #[cfg(unix)]
    let metadata = socket
        .symlink_metadata()
        .map_err(|_| "Missing linked socket.")?;
    let id = host.id.clone();
    map.insert(
        id.clone(),
        Route {
            host,
            socket,
            owner_port,
            worker_port,
        },
    );
    Ok(Lease(
        id,
        #[cfg(unix)]
        metadata,
    ))
}

fn lookup(host: &Host) -> Option<Route> {
    if host.kind != "ssh" {
        return None;
    }
    routes()
        .lock()
        .ok()?
        .get(&host.id)
        .filter(|route| {
            matches(host, &route.host.address, &route.host.user)
                && host.identity_file == route.host.identity_file
        })
        .cloned()
}

pub(crate) fn codex(host: &Host) -> Option<Route> {
    matches!(host.codex_path.trim(), "" | "codex")
        .then(|| lookup(host))
        .flatten()
}

pub(crate) fn acp(host: &Host, launch: &AcpLaunch) -> Option<Route> {
    (launch.command == "hermes" && launch.args == ["acp"])
        .then(|| lookup(host))
        .flatten()
}

impl Route {
    pub(crate) fn endpoint(&self, endpoint: &str) -> Result<String, String> {
        let port = super::broker_port(endpoint)?;
        if Some(port) != self.owner_port {
            return Err("Collaboration broker changed. Reconnect the execution host.".into());
        }
        let worker = self
            .worker_port
            .ok_or("Linked collaboration endpoint missing.")?;
        Ok(format!("http://127.0.0.1:{worker}/mcp"))
    }

    pub(crate) fn command(&self, provider: &str, cwd: &str) -> Command {
        let mut command = Command::new("python3");
        command
            .args(["-I", "-u", "-c", include_str!("linked_stdio.py")])
            .arg(&self.socket)
            .arg(provider)
            .arg(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        super::isolate_child(&mut command);
        command
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_registered_ssh_account_can_use_the_link() {
        let mut host = crate::model::default_snapshot().hosts.remove(0);
        host.address = "RAZER.".into();
        host.user = "alex".into();
        assert!(!matches(&host, "razer", "alex"));
        host.kind = "ssh".into();
        assert!(matches(&host, "razer", "alex"));
        assert!(!matches(&host, "razer.example.com", "alex"));
        assert!(!matches(&host, "razer", "other"));
        host.port = 2222;
        assert!(!matches(&host, "razer", "alex"));
        host.port = 22;
        assert!(matches(&host, "razer", "alex"));
        assert!(codex(&host).is_none());
        let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        #[cfg(unix)]
        let _listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let lease = register(host.clone(), path.clone(), Some(8345), Some(4321)).unwrap();
        assert!(register(host.clone(), path.clone(), None, None).is_err());
        let route = codex(&host).unwrap();
        assert_eq!(
            route.endpoint("http://127.0.0.1:8345/mcp").unwrap(),
            "http://127.0.0.1:4321/mcp"
        );
        assert!(route.endpoint("http://127.0.0.1:8346/mcp").is_err());
        let mut other = host.clone();
        other.name = "Renamed".into();
        assert!(codex(&other).is_some());
        other.user = "other".into();
        assert!(codex(&other).is_none());
        other = host.clone();
        other.codex_path = "/custom/codex".into();
        assert!(codex(&other).is_none());
        let mut launch = AcpLaunch {
            command: "hermes".into(),
            args: vec!["acp".into()],
        };
        assert!(acp(&host, &launch).is_some());
        launch.args.push("--other".into());
        assert!(acp(&host, &launch).is_none());
        drop(lease);
        assert!(codex(&host).is_none());
        assert!(!path.exists());
    }
}
