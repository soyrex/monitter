//! One explicit same-owner link. The launcher owns the SSH process and its
//! private Unix socket. A normal client never selects a peer implicitly.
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
    let Some(value) = std::env::var_os(ENV) else {
        return Ok(None);
    };
    let peer: Peer = serde_json::from_str(value.to_str().ok_or("Invalid desktop link.")?)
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
