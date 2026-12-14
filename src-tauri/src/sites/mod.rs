//! Owner-managed immutable publications. The public relay never receives a filesystem path.
mod preview;
mod publisher;
mod snapshot;

use crate::{
    model::{id, now},
    Service,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};

#[derive(Clone, Serialize, Deserialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum SitesAction {
    List,
    Stage {
        task_id: String,
        path: String,
        title: String,
        site_id: Option<String>,
    },
    Publish {
        site_id: String,
        revision: String,
        slug: String,
        hostname: String,
        password: String,
        expires_at: u64,
    },
    Preview {
        site_id: String,
        revision: String,
    },
    Rollback {
        site_id: String,
        revision: String,
    },
    Unpublish {
        site_id: String,
    },
    Remove {
        site_id: String,
    },
    Pause {
        paused: bool,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SiteFile {
    pub path: String,
    pub bytes: u64,
    pub mime: String,
    pub sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteView {
    pub id: String,
    pub task_id: String,
    pub title: String,
    pub path: String,
    pub revision: String,
    pub files: Vec<SiteFile>,
    pub published: Option<String>,
    pub previous: Option<String>,
    pub url: Option<String>,
    pub slug: String,
    pub hostname: String,
    pub expires_at: u64,
    pub protected: bool,
    pub status: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SitesState {
    pub sites: Vec<SiteView>,
    pub paused: bool,
    pub default_host: String,
    pub publisher_id: String,
    pub preview_url: Option<String>,
    pub configured: bool,
    pub configuration_error: Option<String>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Revision {
    id: String,
    files: Vec<SiteFile>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Address {
    hostname: String,
    slug: String,
    verifier: String,
    expires_at: u64,
}

impl Address {
    fn expired(&self) -> bool {
        self.expires_at != 0 && self.expires_at <= now() as u64
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Site {
    id: String,
    task_id: String,
    title: String,
    path: String,
    draft: Revision,
    live: Option<Revision>,
    previous: Option<Revision>,
    address: Address,
}

#[derive(Clone, Serialize, Deserialize)]
struct Library {
    key: String,
    paused: bool,
    sites: Vec<Site>,
}

fn key() -> String {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut bytes = [0; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .expect("OS randomness unavailable");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn password_verifier(password: &str) -> Result<String, String> {
    use ring::{
        pbkdf2,
        rand::{SecureRandom, SystemRandom},
    };
    if password.len() < 8 || password.len() > 128 || password.chars().any(char::is_control) {
        return Err("Use a site password of 8–128 bytes without control characters.".into());
    }
    let mut encoded = [0u8; 48];
    let (salt, digest) = encoded.split_at_mut(16);
    SystemRandom::new()
        .fill(salt)
        .map_err(|_| "Cannot generate site salt.")?;
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        std::num::NonZeroU32::new(100_000).unwrap(),
        salt,
        password.as_bytes(),
        digest,
    );
    Ok(STANDARD.encode(encoded))
}

fn valid_hostname(host: &str) -> bool {
    host.len() <= 253
        && host.contains('.')
        && host
            .rsplit('.')
            .next()
            .is_some_and(|s| s.bytes().any(|b| b.is_ascii_alphabetic()))
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        })
}

fn validate_address(slug: &str, hostname: &str, relay: &publisher::Config) -> Result<(), String> {
    if !(3..=63).contains(&slug.len())
        || slug.starts_with('-')
        || !slug
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
    {
        return Err(
            "Use 3–63 lowercase letters, numbers or hyphens, beginning with a letter or number."
                .into(),
        );
    }
    if hostname != relay.host && !valid_hostname(hostname) {
        return Err(
            "Enter a hostname such as share.example.com without a scheme, port or path.".into(),
        );
    }
    Ok(())
}

impl Library {
    fn save(&self, root: &Path) -> Result<(), String> {
        let tmp = root.join(format!("{}.tmp", id()));
        let mut options = fs::OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let result = (|| -> std::io::Result<()> {
            let mut file = options.open(&tmp)?;
            serde_json::to_writer(&mut file, self)?;
            file.flush()?;
            file.sync_all()?;
            fs::rename(&tmp, root.join("library.json"))
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result.map_err(|_| {
            "Could not save your Sites library. Check disk space and permissions.".into()
        })
    }

    fn load(root: &Path) -> Result<Self, String> {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        if let Err(e) = builder.create(root) {
            if e.kind() != std::io::ErrorKind::AlreadyExists {
                return Err("Cannot create the Sites library.".into());
            }
        }
        let meta = fs::symlink_metadata(root).map_err(|_| "Cannot inspect Sites directory.")?;
        if !meta.is_dir() {
            return Err("Unsafe Sites directory.".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o077 != 0 {
                return Err("Sites directory must be private (0700).".into());
            }
        }
        match fs::read(root.join("library.json")) {
            Ok(bytes) => {
                let data: Self = serde_json::from_slice(&bytes)
                    .map_err(|_| "Cannot read existing Sites library.")?;
                if !data
                    .sites
                    .iter()
                    .flat_map(Site::versions)
                    .all(|rev| uuid::Uuid::parse_str(&rev.id).is_ok())
                {
                    return Err("Invalid Sites revision.".into());
                }
                Ok(data)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let library = Self {
                    key: key(),
                    paused: false,
                    sites: vec![],
                };
                library.save(root)?;
                Ok(library)
            }
            Err(_) => Err("Cannot open existing Sites library.".into()),
        }
    }

    fn site(&mut self, site_id: &str) -> Result<&mut Site, String> {
        self.sites
            .iter_mut()
            .find(|s| s.id == site_id)
            .ok_or_else(|| "Site not found. Refresh and try again.".into())
    }
}

impl Site {
    fn versions(&self) -> impl Iterator<Item = &Revision> {
        std::iter::once(&self.draft)
            .chain(self.live.iter())
            .chain(self.previous.iter())
    }

    fn view(&self, manager: &Manager, config: &publisher::Config) -> SiteView {
        let addr = &self.address;
        let status = if self.live.is_none() {
            "Draft".to_owned()
        } else if addr.expired() {
            "Expired".into()
        } else if manager.library.paused {
            "Paused".into()
        } else if !config.configured() {
            "Relay setup required".into()
        } else {
            manager
                .publishers
                .get(&self.id)
                .map(|p| p.status())
                .unwrap_or_else(|| "Disconnected".into())
        };
        SiteView {
            id: self.id.clone(),
            task_id: self.task_id.clone(),
            title: self.title.clone(),
            path: self.path.clone(),
            revision: self.draft.id.clone(),
            files: self.draft.files.clone(),
            published: self.live.as_ref().map(|v| v.id.clone()),
            previous: self.previous.as_ref().map(|v| v.id.clone()),
            url: self.live.as_ref().map(|_| {
                format!(
                    "{}://{}/{}/",
                    config.public_scheme(&addr.hostname),
                    addr.hostname,
                    addr.slug
                )
            }),
            slug: addr.slug.clone(),
            hostname: addr.hostname.clone(),
            protected: !addr.verifier.is_empty(),
            expires_at: addr.expires_at,
            status,
        }
    }
}

struct Manager {
    library: Library,
    publishers: HashMap<String, publisher::Publisher>,
    previews: HashMap<String, preview::Preview>,
}

impl Manager {
    fn reconcile(&mut self, root: &Path, config: &publisher::Config) {
        let library = &self.library;
        let enabled = !library.paused && config.configured();
        self.publishers.retain(|site_id, p| {
            enabled
                && library
                    .sites
                    .iter()
                    .any(|s| s.id == *site_id && !s.address.expired() && p.matches(s, config))
        });
        self.previews.retain(|site_id, p| {
            p.active()
                && library
                    .sites
                    .iter()
                    .any(|s| s.id == *site_id && s.draft.id == p.revision)
        });
        if !enabled {
            return;
        }
        for site in &library.sites {
            if let Some(rev) = site.live.as_ref().filter(|_| !site.address.expired()) {
                self.publishers.entry(site.id.clone()).or_insert_with(|| {
                    publisher::Publisher::start(
                        root.join(&rev.id),
                        rev.clone(),
                        site.address.clone(),
                        config.clone(),
                        library.key.clone(),
                    )
                });
            }
        }
    }

    fn state(&self, config: &publisher::Config, preview_url: Option<String>) -> SitesState {
        SitesState {
            paused: self.library.paused,
            default_host: config.host.clone(),
            publisher_id: format!("{:x}", Sha256::digest(self.library.key.as_bytes())),
            preview_url,
            configured: config.configured(),
            configuration_error: None,
            sites: self
                .library
                .sites
                .iter()
                .map(|s| s.view(self, config))
                .collect(),
        }
    }

    fn apply(
        &mut self,
        root: &Path,
        config: &publisher::Config,
        action: SitesAction,
        task_root: Option<&Path>,
    ) -> Result<SitesState, String> {
        use SitesAction::*;
        let mut next = self.library.clone();
        let mut created = None;
        match action {
            List => {
                self.reconcile(root, config);
                return Ok(self.state(config, None));
            }
            Stage {
                task_id,
                path,
                title,
                site_id,
            } => {
                if path.is_empty()
                    || path.len() > 2048
                    || path.chars().any(char::is_control)
                    || title.len() > 240
                    || title.chars().any(char::is_control)
                {
                    return Err("Check the site path and title.".into());
                }
                if let Some(existing) = site_id.as_deref() {
                    if next.site(existing)?.task_id != task_id {
                        return Err("A site can only be updated by its original task.".into());
                    }
                } else if next.sites.len() >= 32 {
                    return Err("Remove a site before adding another (32 maximum).".into());
                }
                let task_root = task_root.ok_or("Select a local task to prepare a site.")?;
                let revision = id();
                let dest = root.join(&revision);
                fs::create_dir(&dest).map_err(|_| "Cannot create the Sites snapshot directory.")?;
                let files = match snapshot::stage(task_root, &path, &dest) {
                    Ok(f) => f,
                    Err(e) => {
                        let _ = fs::remove_dir_all(&dest);
                        return Err(e);
                    }
                };
                created = Some(dest);
                let draft = Revision {
                    id: revision,
                    files,
                };
                let title = if title.trim().is_empty() {
                    Path::new(&path)
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                } else {
                    title.trim().to_owned()
                };
                let mut site = if let Some(existing) = site_id {
                    next.sites
                        .remove(next.sites.iter().position(|s| s.id == existing).unwrap())
                } else {
                    Site {
                        id: id(),
                        task_id,
                        title: String::new(),
                        path: String::new(),
                        draft: draft.clone(),
                        live: None,
                        previous: None,
                        address: Address::default(),
                    }
                };
                site.draft = draft;
                site.title = title;
                site.path = path;
                next.sites.insert(0, site);
            }
            Publish {
                site_id,
                revision,
                slug,
                hostname,
                password,
                expires_at,
            } => {
                if !config.configured() {
                    return Err(
                        "Set up the Sites relay before publishing. See docs/SITES.md.".into(),
                    );
                }
                if next.paused {
                    return Err("Resume Sites before publishing.".into());
                }
                let site = next.site(&site_id)?;
                if site.draft.id != revision {
                    return Err(
                        "This draft has changed. Review the latest files before publishing.".into(),
                    );
                }
                if expires_at != 0
                    && (expires_at <= now() as u64 || expires_at > 8_640_000_000_000_000)
                {
                    return Err("Choose an expiry in the future.".into());
                }
                let slug = match slug.trim() {
                    "" if site.address.slug.is_empty() => id().replace('-', ""),
                    "" => site.address.slug.clone(),
                    s => s.to_owned(),
                };
                let hostname = if hostname.trim().is_empty() {
                    config.host.clone()
                } else {
                    hostname.trim().to_ascii_lowercase()
                };
                validate_address(&slug, &hostname, config)?;
                let verifier = if password.is_empty() {
                    site.address.verifier.clone()
                } else {
                    password_verifier(&password)?
                };
                site.address = Address {
                    hostname: hostname.clone(),
                    slug: slug.clone(),
                    verifier,
                    expires_at,
                };
                if site.live.as_ref() != Some(&site.draft) {
                    site.previous = site.live.replace(site.draft.clone());
                }
                if next.sites.iter().any(|s| {
                    s.id != site_id && s.address.hostname == hostname && s.address.slug == slug
                }) {
                    return Err("That address already belongs to another site.".into());
                }
            }
            Preview { site_id, revision } => {
                let site = next.site(&site_id)?;
                if site.draft.id != revision {
                    return Err("Refresh the draft before previewing.".into());
                }
                let preview = preview::Preview::start(root.join(&revision), site.draft.clone())?;
                let url = preview.url.clone();
                self.previews.insert(site_id, preview);
                return Ok(self.state(config, Some(url)));
            }
            Rollback { site_id, revision } => {
                let site = next.site(&site_id)?;
                if site.previous.as_ref().map(|r| &r.id) != Some(&revision) || site.live.is_none() {
                    return Err("That rollback is no longer available.".into());
                }
                std::mem::swap(&mut site.live, &mut site.previous);
            }
            Unpublish { site_id } => {
                let site = next.site(&site_id)?;
                site.live = None;
                site.previous = None;
            }
            Remove { site_id } => {
                if next.site(&site_id)?.live.is_some() {
                    return Err("Unpublish this site before deleting it.".into());
                }
                next.sites.retain(|s| s.id != site_id);
            }
            Pause { paused } => next.paused = paused,
        }
        if let Err(e) = next.save(root) {
            if let Some(dir) = created {
                let _ = fs::remove_dir_all(dir);
            }
            return Err(e);
        }
        let old = std::mem::replace(&mut self.library, next);
        self.reconcile(root, config);
        for rev in old.sites.iter().flat_map(Site::versions) {
            if !self
                .library
                .sites
                .iter()
                .flat_map(Site::versions)
                .any(|r| r.id == rev.id)
            {
                let _ = fs::remove_dir_all(root.join(&rev.id));
            }
        }
        Ok(self.state(config, None))
    }
}

pub(crate) struct Sites {
    root: PathBuf,
    manager: Mutex<Option<Manager>>,
}

impl Sites {
    pub(crate) fn new(profile: &Path) -> Self {
        Self {
            root: profile.join("sites"),
            manager: Mutex::new(None),
        }
    }
    pub(crate) fn resume(&self) {
        // A disabled or unreadable Sites library must not block desktop startup.
        if self.root.join("library.json").exists() {
            let _ = self.run(SitesAction::List, None, None);
        }
    }
    pub(crate) fn stop(&self) {
        if let Ok(mut m) = self.manager.lock() {
            m.take();
        }
    }
    fn run(
        &self,
        action: SitesAction,
        task_root: Option<&Path>,
        caller: Option<&str>,
    ) -> Result<SitesState, String> {
        let mut guard = self
            .manager
            .lock()
            .map_err(|_| "Sites service unavailable.")?;
        if guard.is_none() {
            *guard = Some(Manager {
                library: Library::load(&self.root)?,
                publishers: HashMap::new(),
                previews: HashMap::new(),
            });
        }
        let manager = guard.as_mut().unwrap();
        if let Some(task) = caller {
            let target = match &action {
                SitesAction::Stage {
                    task_id, site_id, ..
                } if task_id == task => site_id.as_ref(),
                SitesAction::Preview { site_id, .. } => Some(site_id),
                _ => return Err("Only the desktop owner can manage published sites.".into()),
            };
            if let Some(site_id) = target {
                if manager.library.site(site_id)?.task_id != task {
                    return Err("Site belongs to another task.".into());
                }
            }
        }
        // An unreadable credential must never prevent revocation or keep an
        // old publisher running after the owner has removed access.
        let (config, configuration_error) = match publisher::Config::load(&self.root) {
            Ok(config) => (config, None),
            Err(error) => (publisher::Config::disabled(), Some(error)),
        };
        if !config.configured() {
            manager.publishers.clear();
            if matches!(
                action,
                SitesAction::Publish { .. } | SitesAction::Pause { paused: false }
            ) {
                if let Some(error) = configuration_error.as_ref() {
                    return Err(error.clone());
                }
            }
        }
        let mut state = manager.apply(&self.root, &config, action, task_root)?;
        state.configuration_error = configuration_error;
        Ok(state)
    }
}

impl Service {
    fn sites_task_root(&self, task_id: &str) -> Result<PathBuf, String> {
        let data = self.data.lock().map_err(|_| "Cannot read tasks.")?;
        let task = data
            .snapshot
            .tasks
            .iter()
            .find(|t| t.id == task_id)
            .ok_or("Select an existing local task.")?;
        if !data
            .snapshot
            .hosts
            .iter()
            .any(|h| h.id == task.host_id && h.kind == "local")
        {
            return Err("Sites requires a local task.".into());
        }
        let path = PathBuf::from(&task.cwd);
        if !path.is_absolute() {
            return Err("The task needs an absolute local working directory.".into());
        }
        Ok(path)
    }
    pub(crate) fn sites_action(
        &self,
        action: SitesAction,
        caller: Option<&str>,
    ) -> Result<SitesState, String> {
        if self.stopping.load(std::sync::atomic::Ordering::Acquire) {
            return Err("Server is stopping.".into());
        }
        let root = match &action {
            SitesAction::Stage { task_id, .. } => Some(self.sites_task_root(task_id)?),
            _ => None,
        };
        self.sites.run(action, root.as_deref(), caller)
    }

    pub(crate) fn site_tool(
        &self,
        caller: &str,
        tool: &str,
        args: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<serde_json::Value, String> {
        use serde_json::json;
        self.require_collaboration_caller(caller)?;
        self.sites_task_root(caller)?;
        let string = |key: &str| {
            args.get(key)
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
                .ok_or_else(|| format!("Missing {key}."))
        };
        let action = match tool {
            "site_create" | "site_update" => SitesAction::Stage {
                task_id: caller.to_owned(),
                path: string("path")?,
                title: string("title")?,
                site_id: if tool == "site_update" {
                    Some(string("site_id")?)
                } else {
                    None
                },
            },
            "site_preview" => SitesAction::Preview {
                site_id: string("site_id")?,
                revision: string("revision")?,
            },
            _ => return Err("Unknown site tool.".into()),
        };
        let result = self.sites_action(action, Some(caller))?;
        if let Some(url) = result.preview_url {
            return Ok(json!({"previewUrl":url,"localOnly":true}));
        }
        let site = result.sites.first().ok_or("Missing staged site.")?;
        // Never expose other sites, live links, domain credentials or file contents via MCP.
        Ok(
            json!({"siteId":site.id,"revision":site.revision,"files":site.files.len(),"status":"draft","review":"Open Sites on the desktop to review and publish."}),
        )
    }
}

#[cfg(all(test, unix))]
mod tests;
