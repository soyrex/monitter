//! One explicit same-owner link. The launcher owns the SSH process and its
//! private Unix socket. Pin the choice at startup, including across reconnects.
use super::*;

pub(super) const ENV: &str = "MONITTER_DESKTOP_PEER";

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Peer {
    pub socket: PathBuf,
    pub profile: PathBuf,
    pub host: String,
}

pub(super) fn configured() -> Result<Option<Peer>, String> {
    static CHOICE: std::sync::OnceLock<Result<Option<Peer>, String>> = std::sync::OnceLock::new();
    CHOICE.get_or_init(load).clone()
}

fn load() -> Result<Option<Peer>, String> {
    let value = match std::env::var(ENV) {
        Ok(value) => value,
        Err(std::env::VarError::NotUnicode(_)) => return Err("Invalid desktop link.".into()),
        Err(std::env::VarError::NotPresent) => {
            #[cfg(not(unix))]
            return Ok(None);
            #[cfg(unix)]
            {
                use std::io::Read;
                use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
                let local = super::local_profile_dir()?;
                super::validate_profile(&local)?;
                let file = match std::fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                    .open(local.join("linked-desktop.json"))
                {
                    Ok(file) => file,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                    Err(_) => return Err("Cannot read the desktop link.".into()),
                };
                let metadata = file.metadata().map_err(|e| e.to_string())?;
                if !metadata.is_file()
                    || metadata.uid() != unsafe { libc::geteuid() }
                    || metadata.mode() & 0o077 != 0
                    || metadata.len() > 8192
                {
                    return Err("Expected a private desktop link.".into());
                }
                let mut value = String::new();
                file.take(8193)
                    .read_to_string(&mut value)
                    .map_err(|e| e.to_string())?;
                value
            }
        }
    };
    let peer: Peer = serde_json::from_str(&value)
        .map_err(|_| "Invalid desktop link. Relaunch with monitter-share.")?;
    peer.validate()?;
    Ok(Some(peer))
}

impl Peer {
    pub fn validate(&self) -> Result<(), String> {
        if !self.profile.is_absolute()
            || self.profile.file_name().and_then(|v| v.to_str()) != Some(APP_ID)
            || !self.socket.is_absolute()
            || self.socket.file_name().and_then(|v| v.to_str()) != Some("owner.sock")
            || self.host.is_empty()
            || self.host.len() > 255
            || self.host.chars().any(char::is_control)
        {
            return Err("Invalid shared desktop endpoint.".into());
        }
        Ok(())
    }

    pub fn cache(&self, local: &std::path::Path) -> PathBuf {
        use sha2::{Digest, Sha256};
        let key = Sha256::digest(format!("{}\0{}", self.host, self.profile.display()).as_bytes());
        local
            .join("linked-desktops")
            .join(format!("{key:x}"))
            .join(APP_ID)
    }
}
