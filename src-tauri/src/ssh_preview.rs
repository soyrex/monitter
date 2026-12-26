//! Private desktop preview transport. The task selects the SSH account. No caller
//! supplies an endpoint, executable, local destination or forwarding options.
use crate::{model::Host, runner, Service};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Component, Path, PathBuf},
    time::Duration,
};

const LIMIT: usize = 20 * 1024 * 1024;
const MAX_WIRE: usize = 28 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Preview {
    data: String,
    assets: BTreeMap<String, String>,
}

impl Service {
    pub(crate) fn read_ssh_preview(
        &self,
        task_id: &str,
        host_id: &str,
        path: &str,
    ) -> Result<Preview, String> {
        let (host, cwd) = {
            let state = self
                .data
                .lock()
                .map_err(|_| "Monitter state lock failed.")?;
            let task = state
                .snapshot
                .tasks
                .iter()
                .find(|t| t.id == task_id && t.host_id == host_id)
                .ok_or("The task or its execution host changed. Reopen the link.")?;
            let host = state
                .snapshot
                .hosts
                .iter()
                .find(|h| h.id == task.host_id && h.kind == "ssh")
                .ok_or("The SSH execution host is no longer available.")?;
            (host.clone(), task.cwd.clone())
        };
        fetch(&host, &cwd, path).map_err(|e| format!("{}: {e}", host.name))
    }
}

fn fetch(host: &Host, cwd: &str, path: &str) -> Result<Preview, String> {
    if host.kind != "ssh"
        || !(cwd.starts_with('/') || cwd == "~" || cwd.starts_with("~/"))
        || path.is_empty()
        || path.starts_with("//")
        || path.len() > 8192
        || path.chars().chain(cwd.chars()).any(char::is_control)
        || Path::new(path).file_name().is_none()
    {
        return Err("Invalid remote file path or workspace.".into());
    }
    let mut command = runner::ssh_command(host);
    runner::isolate_child(&mut command);
    runner::add_ssh_options(&mut command, host);
    command
        .args(["-T", "-o", "ClearAllForwardings=yes", "--"])
        .arg(runner::ssh_target(host)?)
        .arg(format!(
            "python3 -I -c {} {} {}",
            runner::posix_quote(include_str!("ssh_preview.py")),
            runner::posix_quote(cwd),
            runner::posix_quote(path)
        ));
    let output = crate::model_router::run_command_bounded(
        &mut command,
        Duration::from_secs(30),
        MAX_WIRE + 1,
        4096,
    )?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr);
        return Err(format!("SSH file transfer failed. {}", message.trim()));
    }
    if output.stdout.len() > MAX_WIRE {
        return Err("Remote preview is too large.".into());
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|_| "Invalid preview response from SSH host.".into())
}

impl Preview {
    // Never use a remote absolute path as a local path. Each transfer has a
    // separate private root, including two hosts with identical filenames.
    pub(crate) fn save(self, profile: &Path, path: &str) -> Result<PathBuf, String> {
        let name = Path::new(path)
            .file_name()
            .ok_or("Missing remote filename.")?;
        let root = profile.join(format!("ssh-preview-{}", crate::model::id()));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(&root)
            .map_err(|e| format!("Cannot create private preview folder: {e}"))?;
        let result = self.write_files(&root, Path::new(name));
        if result.is_err() {
            let _ = fs::remove_dir_all(&root);
        }
        result
    }

    fn write_files(self, root: &Path, name: &Path) -> Result<PathBuf, String> {
        if self.assets.len() > 64 {
            return Err("Too many remote assets.".into());
        }
        let mut left = LIMIT;
        for (rel, encoded) in std::iter::once((name, &self.data))
            .chain(self.assets.iter().map(|(k, v)| (Path::new(k), v)))
        {
            if rel.as_os_str().is_empty()
                || rel.as_os_str().len() > 1024
                || !rel.components().all(|c| matches!(c, Component::Normal(_)))
            {
                return Err("Invalid remote asset path.".into());
            }
            let bytes = STANDARD
                .decode(encoded)
                .map_err(|_| "Invalid SSH preview data.")?;
            left = left
                .checked_sub(bytes.len())
                .ok_or("Remote preview exceeds 20 MiB.")?;
            let dest = root.join(rel);
            fs::create_dir_all(dest.parent().unwrap()).map_err(|e| e.to_string())?;
            let mut options = fs::OpenOptions::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o400);
            }
            options
                .write(true)
                .create_new(true)
                .open(dest)
                .and_then(|mut file| file.write_all(&bytes))
                .map_err(|e| format!("Cannot store remote preview: {e}"))?;
        }
        Ok(root.join(name))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    #[test]
    fn ssh_preview_transfers_from_selected_host_and_preserves_relative_assets() {
        let dir = std::env::temp_dir().join(crate::model::id());
        let cwd = dir.join("agent's workspace");
        fs::create_dir_all(cwd.join("assets")).unwrap();
        let host: Host = serde_json::from_value(serde_json::json!({
            "id":crate::model::id(),"name":"SSH test","kind":"ssh","address":"test.invalid",
            "user":"agent","port":2222,"identityFile":"","defaultCwd":"","codexPath":"",
            "opencodePath":"","hermesPath":""
        }))
        .unwrap();
        let shim = dir.join("ssh");
        fs::write(
            &shim,
            r#"#!/bin/sh
while [ "$1" != "--" ] && [ "$#" -gt 0 ]; do shift; done
[ "$2" = "agent@test.invalid" ] && [ "$#" = 3 ] || exit 1
exec /bin/sh -c "$3"
"#,
        )
        .unwrap();
        fs::set_permissions(&shim, fs::Permissions::from_mode(0o700)).unwrap();
        let _guard = runner::override_ssh_for_test(&host.id, &shim);
        let name = "report ' $(false).html";
        let html = r#"<img src="assets/my%20pic.png"><script src="../private.js"></script><link href="bad.css">"#;
        fs::write(cwd.join(name), html).unwrap();
        fs::write(cwd.join("assets/my pic.png"), [0, 255, 13]).unwrap();
        fs::write(dir.join("private.js"), "excluded").unwrap();
        symlink(dir.join("private.js"), cwd.join("bad.css")).unwrap();
        let read = |file: &str| fetch(&host, cwd.to_str().unwrap(), file);
        let preview = read(name).unwrap();
        assert_eq!(preview.assets.len(), 1);
        let local = preview.save(&dir, name).unwrap();
        assert_ne!(local, cwd.join(name));
        assert_eq!(fs::read_to_string(&local).unwrap(), html);
        assert_eq!(
            fs::read(local.parent().unwrap().join("assets/my pic.png")).unwrap(),
            [0, 255, 13]
        );
        assert!(read("bad.css").is_err());
        assert!(read("../private.js").is_err());
        let report = dir.join("temporary.html");
        fs::write(&report, "temporary").unwrap();
        let temporary = read(report.to_str().unwrap()).unwrap();
        assert_eq!(STANDARD.decode(temporary.data).unwrap(), b"temporary");
        let again = read(name).unwrap().save(&dir, name).unwrap();
        assert_ne!(again, local);
        assert!(read("missing.md").is_err());
        assert!(read("assets").is_err());
        assert!(read("/etc/passwd").is_err());
        fs::File::create(cwd.join("large"))
            .unwrap()
            .set_len(LIMIT as u64 + 1)
            .unwrap();
        assert!(read("large").is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn ssh_preview_rejects_untrusted_paths_and_cleans_failed_transfers() {
        let dir = std::env::temp_dir().join(crate::model::id());
        fs::create_dir(&dir).unwrap();
        for path in ["../escaped", "/absolute", "sub/../../bad", "file.html"] {
            let preview = Preview {
                data: String::new(),
                assets: BTreeMap::from([(path.into(), String::new())]),
            };
            assert!(preview.save(&dir, "/remote/file.html").is_err());
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        }
        fs::remove_dir(dir).unwrap();
    }
}
