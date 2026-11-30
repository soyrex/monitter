//! Atomic storage for pairing identities and locators. Bearers are never saved here.
use serde::{de::DeserializeOwned, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Read, Write},
    path::Path,
};

const MAX_BYTES: u64 = 32 * 1024;

pub(crate) fn read<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("Cannot inspect pairing state.".into()),
    };
    if !metadata.is_file() || metadata.len() > MAX_BYTES {
        return Err("Invalid pairing state file.".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err("Pairing state file must be private (0600).".into());
        }
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|_| "Cannot read pairing state.")?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("Pairing state is too large.".into());
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|_| "Invalid pairing state.".into())
}

pub(crate) fn write(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let directory = path.parent().ok_or("Invalid pairing state path.")?;
    let bytes = serde_json::to_vec(value).map_err(|_| "Cannot encode pairing state.")?;
    if directory.as_os_str().is_empty() || bytes.len() as u64 > MAX_BYTES {
        return Err("Invalid pairing state location or size.".into());
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(directory)
            .map_err(|_| "Cannot create pairing state directory.")?;
        options.mode(0o600);
    }
    #[cfg(not(unix))]
    fs::create_dir_all(directory).map_err(|_| "Cannot create pairing state directory.")?;
    let suffix =
        crate::pairing_crypto::bytes_to_base64url(&crate::pairing_crypto::random_bytes::<18>()?);
    let temporary = directory.join(format!(".monitter-mcp-{suffix}.tmp"));
    let result = (|| -> std::io::Result<()> {
        let mut file = options.open(&temporary)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(&temporary, path)?;
        #[cfg(unix)]
        fs::File::open(directory)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
        return Err("Cannot save pairing state.".into());
    }
    Ok(())
}
