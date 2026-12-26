//! Private client/server adapter for the experimental GPUI desktop.
//! The persistent server alone owns execution and storage; GUI handles only
//! connect over same-user local IPC. Mobile/LAN allowlists remain unchanged.
//! Calls can perform disk or process I/O and must run on a background worker.
pub use crate::browser_open::BrowserOpenRequest;
use crate::{Service, command_capabilities};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{path::PathBuf, sync::Arc};

pub const APP_ID: &str = "com.monitter.gpui.experimental";
pub use crate::attachments::Attachment;
pub use crate::attachments::ReadAttachmentFile;
pub use crate::scheduler::ScheduleInput;
pub use crate::project_orchestrator::{ProjectOrchestrator, ProjectOrchestratorInput, ProjectOrchestratorAction};

/// Small acknowledgement; the authoritative UI feed supplies schedule data.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeScheduleMutation {
    pub accepted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deleted_id: Option<String>,
}
pub use crate::server_restart::{RestartAgent, RestartMode, RestartStatus};
pub use crate::ui_sync::{
    ChannelMessageChange, ChannelMessagesPage, TaskMessagesPage, UiDelta, UiDeltaResponse, MetadataPatch,
};

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScheduleAction {
    Pause,
    Resume,
    RunNow,
    Delete,
}

/// Redacted private-owner assignment metadata; no configuration or credentials.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExtensionAssignmentKind {
    Server,
    Skill,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionAssignment {
    pub id: String,
    pub name: String,
    pub kind: ExtensionAssignmentKind,
    pub enabled: bool,
    pub assigned: bool,
    pub all_agents: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionAssignments {
    pub revision: String,
    pub entries: Vec<ExtensionAssignment>,
}
fn assignment_projection(
    config: &crate::extensions::ExtensionConfig,
    agent_id: &str,
) -> ExtensionAssignments {
    let entries = config
        .mcp_servers
        .iter()
        .map(|entry| ExtensionAssignment {
            id: entry.id.clone(),
            name: entry.name.clone(),
            kind: ExtensionAssignmentKind::Server,
            enabled: entry.enabled,
            assigned: entry.agent_ids.iter().any(|id| id == agent_id),
            all_agents: false,
        })
        .chain(config.skills.iter().map(|entry| ExtensionAssignment {
            id: entry.id.clone(),
            name: entry.name.clone(),
            kind: ExtensionAssignmentKind::Skill,
            enabled: entry.enabled,
            assigned: entry.all_agents || entry.agent_ids.iter().any(|id| id == agent_id),
            all_agents: entry.all_agents,
        }))
        .collect();
    ExtensionAssignments {
        revision: config.revision.clone().unwrap_or_default(),
        entries,
    }
}

const NATIVE_PREFERENCES_FILE: &str = "native-ui.json";
const MAX_NATIVE_PREFERENCE_BYTES: usize = 512 * 1024;
const MAX_NATIVE_BROWSER_TABS: usize = 64;
const MAX_NATIVE_BROWSER_URL_BYTES: usize = 8192;
const MAX_NATIVE_BROWSER_TITLE_BYTES: usize = 512;
const MAX_NATIVE_BROWSER_METADATA_BYTES: usize = 256 * 1024;
/// Native-only tile layout; independent of light/dark palettes and workspace settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NativeTileTheme {
    #[default]
    Monitter,
    Tern,
}

fn is_default_tile_theme(theme: &NativeTileTheme) -> bool { *theme == NativeTileTheme::Monitter }

/// Client-local presentation choice for the native Activity overview.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NativeActivityGrouping {
    #[default]
    Project,
    Workspace,
}

fn is_default_activity_grouping(grouping: &NativeActivityGrouping) -> bool {
    *grouping == NativeActivityGrouping::Project
}

/// No mail/browser bodies, credentials, harness config or workspace snapshots.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeAppearance {
    #[serde(default, skip_serializing_if = "crate::custom_themes::CustomThemeState::is_empty")]
    pub custom_themes: crate::custom_themes::CustomThemeState,
    #[serde(default, skip_serializing_if = "is_default_tile_theme")]
    pub tile_theme: NativeTileTheme,
    #[serde(default)]
    pub sidebar_width: Option<f32>,
    #[serde(default)]
    pub warm_paper: bool,
    #[serde(default)]
    pub last_route: Option<String>,
    #[serde(default = "default_light_palette")]
    pub light_palette: String,
    #[serde(default = "default_dark_palette")]
    pub dark_palette: String,
    #[serde(default)]
    pub custom_accent: Option<String>,
    #[serde(default)]
    pub contrast: u16,
    #[serde(default = "default_surface_tint")]
    pub surface_tint: u16,
    #[serde(default = "default_border_opacity")]
    pub border_opacity: u16,
    #[serde(default = "default_interface_scale")]
    pub interface_scale: u16,
}
fn default_light_palette() -> String {
    "monitter".into()
}
fn default_dark_palette() -> String {
    "monitter".into()
}
fn default_surface_tint() -> u16 {
    5
}
fn default_border_opacity() -> u16 {
    100
}
fn default_interface_scale() -> u16 {
    125
}
impl Default for NativeAppearance {
    fn default() -> Self {
        Self {
            custom_themes: crate::custom_themes::CustomThemeState::default(),
            tile_theme: NativeTileTheme::default(),
            sidebar_width: None,
            warm_paper: false,
            last_route: None,
            light_palette: default_light_palette(),
            dark_palette: default_dark_palette(),
            custom_accent: None,
            contrast: 0,
            surface_tint: default_surface_tint(),
            border_opacity: default_border_opacity(),
            interface_scale: default_interface_scale(),
        }
    }
}
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativePreferenceData {
    /// GPUI DockAreaState schema; validation admits identity/layout fields only.
    #[serde(default)]
    pub layout: Option<Value>,
    /// Named owner-local layouts; domain tasks and sessions remain global.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspaces: Option<NativeWorkspaceSet>,
    #[serde(default)]
    pub appearance: NativeAppearance,
    /// How the read-only Activity overview groups chats. Execution and task
    /// ownership remain authoritative in the backend snapshot.
    #[serde(default, skip_serializing_if = "is_default_activity_grouping")]
    pub activity_grouping: NativeActivityGrouping,
    /// Explicitly saved chat composer drafts, keyed by task UUID. Never filled
    /// from message bodies, mail details, browser state or credential fields.
    #[serde(default)]
    pub drafts: std::collections::BTreeMap<String, String>,
    /// Per-task native chat sidebar state. Empty maps are omitted so older
    /// preference readers continue to accept the serialized payload.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub chat_panes: std::collections::BTreeMap<String, NativeChatPanePreferences>,
    /// Task-keyed unsent attachment references. This is local composer
    /// association metadata, not backend ownership authorization. Values hold
    /// display metadata and captured destination only, never paths, bytes, or
    /// previews.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub attachment_drafts: std::collections::BTreeMap<String, NativeAttachmentDraft>,
    /// Optional, bounded safe UI metadata for the isolated native browser.
    /// Never includes page bodies, cookies, browser history, or credentials.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser_metadata: Option<NativeBrowserMetadata>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeWorkspace {
    pub id: String,
    pub name: String,
    pub color: String,
    pub icon: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default)]
    pub layout: Option<Value>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeWorkspaceSet {
    pub active_id: String,
    pub items: Vec<NativeWorkspace>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeBrowserMetadata {
    pub tabs: Vec<NativeBrowserTab>,
    pub selected_id: Option<u64>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeBrowserTab {
    pub id: u64,
    pub requested_url: String,
    pub actual_url: Option<String>,
    pub title: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeAttachmentDraft {
    pub host_id: String,
    pub cwd: String,
    #[serde(default)]
    pub attachments: Vec<NativeAttachmentRef>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeAttachmentRef {
    pub id: String,
    pub name: String,
    pub mime_type: String,
    pub size: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeChatPanePreferences {
    pub visible: bool,
    pub tab: NativeDetailTab,
    /// Width in design pixels.
    pub width: f32,
}
impl Default for NativeChatPanePreferences {
    fn default() -> Self {
        Self {
            visible: true,
            tab: NativeDetailTab::Details,
            width: 292.0,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NativeDetailTab {
    Details,
    Timeline,
    Events,
    Approvals,
    Subagents,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativePreferences {
    pub revision: String,
    pub data: NativePreferenceData,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct NativePreferenceReceipt {
    revision: String,
}
impl Default for NativePreferences {
    fn default() -> Self {
        Self {
            revision: "0".into(),
            data: NativePreferenceData::default(),
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PreferenceLayout {
    version: Option<usize>,
    center: PreferencePane,
    left_dock: Option<PreferenceDock>,
    right_dock: Option<PreferenceDock>,
    bottom_dock: Option<PreferenceDock>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PreferenceDock {
    panel: PreferencePane,
    placement: String,
    size: f32,
    open: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PreferencePane {
    panel_name: String,
    children: Vec<PreferencePane>,
    info: PreferencePaneInfo,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
enum PreferencePaneInfo {
    #[serde(rename = "stack")]
    Stack { sizes: Vec<f32>, axis: usize },
    #[serde(rename = "tabs")]
    Tabs { active_index: usize },
    #[serde(rename = "panel")]
    Panel(PreferencePaneIdentity),
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PreferencePaneIdentity {
    id: String,
}
fn validate_native_data(data: &NativePreferenceData) -> Result<(), String> {
    const PALETTES: &[&str] = &[
        "monitter",
        "catppuccin",
        "dracula",
        "gruvbox",
        "nord",
        "one",
        "solarized",
        "tokyo-night",
        "wombat",
        "xterm",
    ];
    let appearance = &data.appearance;
    appearance.custom_themes.validate()?;
    if !PALETTES.contains(&appearance.light_palette.as_str())
        || !PALETTES.contains(&appearance.dark_palette.as_str())
        || appearance.contrast > 100
        || appearance.surface_tint > 50
        || appearance.border_opacity > 100
        || !(80..=200).contains(&appearance.interface_scale)
        || appearance.interface_scale % 5 != 0
        || appearance.custom_accent.as_ref().is_some_and(|accent| {
            accent.len() != 7
                || !accent.starts_with('#')
                || !accent[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
        })
    {
        return Err("Invalid native appearance preference.".into());
    }
    if data
        .appearance
        .sidebar_width
        .is_some_and(|width| !width.is_finite() || !(60.0..=1000.0).contains(&width))
    {
        return Err("Invalid native sidebar width.".into());
    }
    if data.appearance.last_route.as_deref().is_some_and(|route| {
        ![
            "chats",
            "agents",
            "projects",
            "browser",
            "settings",
            "mail",
            "channels",
            "terminal",
            "usage",
            "collaboration",
            "schedules",
            "sites",
            "git",
            "archives",
        ]
        .contains(&route)
    }) {
        return Err("Invalid native route.".into());
    }
    if data.drafts.len() > 64
        || data
            .drafts
            .iter()
            .any(|(id, text)| uuid::Uuid::parse_str(id).is_err() || text.len() > 32 * 1024)
    {
        return Err("Native chat drafts exceed their limits or have invalid task IDs.".into());
    }
    if data.chat_panes.len() > 512
        || data.chat_panes.iter().any(|(id, pane)| {
            uuid::Uuid::parse_str(id).is_err()
                || !pane.width.is_finite()
                || !(260.0..=1600.0).contains(&pane.width)
        })
    {
        return Err("Native chat pane preferences exceed their limits or are invalid.".into());
    }
    let mut owned_attachment_ids = std::collections::HashSet::new();
    if data.attachment_drafts.len() > 64
        || data.attachment_drafts.iter().any(|(task_id, draft)| {
            uuid::Uuid::parse_str(task_id).is_err()
                || uuid::Uuid::parse_str(&draft.host_id).is_err()
                || draft.cwd.is_empty()
                || draft.cwd.len() > 4096
                || draft.cwd.contains('\0')
                || draft.attachments.iter().any(|attachment| {
                    let safe_name = !attachment.name.is_empty()
                        && attachment.name.len() <= 120
                        && attachment.name != "."
                        && attachment.name != ".."
                        && attachment.name.chars().all(|c| {
                            c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ' ')
                        });
                    uuid::Uuid::parse_str(&attachment.id).is_err()
                        || !owned_attachment_ids.insert(attachment.id.as_str())
                        || !safe_name
                        || attachment.mime_type.len() > 256
                        || attachment.mime_type.chars().any(char::is_control)
                        || attachment.size > crate::attachments::MAX_BYTES as u64
                })
        })
    {
        return Err(
            "Native chat attachment drafts exceed their limits or have invalid task/scope metadata."
                .into(),
        );
    }
    if let Some(metadata) = &data.browser_metadata {
        let mut ids = std::collections::HashSet::with_capacity(
            metadata.tabs.len().min(MAX_NATIVE_BROWSER_TABS),
        );
        let selection_is_valid = match (metadata.tabs.is_empty(), metadata.selected_id) {
            (true, None) => true,
            (false, Some(selected_id)) => metadata.tabs.iter().any(|tab| tab.id == selected_id),
            _ => false,
        };
        let mut total_bytes = 0usize;
        if metadata.tabs.len() > MAX_NATIVE_BROWSER_TABS
            || !selection_is_valid
            || metadata.tabs.iter().any(|tab| {
                if tab.id == 0 || !ids.insert(tab.id) {
                    return true;
                }
                if tab.title.len() > MAX_NATIVE_BROWSER_TITLE_BYTES
                    || tab.title.chars().any(char::is_control)
                    || tab.requested_url.len() > MAX_NATIVE_BROWSER_URL_BYTES
                    || tab
                        .actual_url
                        .as_ref()
                        .is_some_and(|url| url.len() > MAX_NATIVE_BROWSER_URL_BYTES)
                    || validate_native_browser_url(&tab.requested_url).is_err()
                    || tab
                        .actual_url
                        .as_deref()
                        .is_some_and(|url| validate_native_browser_url(url).is_err())
                {
                    return true;
                }
                total_bytes = total_bytes
                    .checked_add(tab.requested_url.len())
                    .and_then(|size| {
                        size.checked_add(tab.actual_url.as_ref().map_or(0, String::len))
                    })
                    .and_then(|size| size.checked_add(tab.title.len()))
                    .unwrap_or(usize::MAX);
                total_bytes > MAX_NATIVE_BROWSER_METADATA_BYTES
            })
        {
            return Err("Native browser metadata exceeds its limits or is invalid.".into());
        }
    }
    if let Some(workspaces) = &data.workspaces { validate_native_workspace_set(workspaces)?; }
    if let Some(layout) = &data.layout {
        validate_native_layout(layout)?;
    }
    Ok(())
}

/// Validate client-local workspace metadata and layouts without changing backend state.
pub fn validate_native_workspace_set(workspaces: &NativeWorkspaceSet) -> Result<(), String> {
        let mut ids = std::collections::HashSet::new();
        if workspaces.items.is_empty() || workspaces.items.len() > 24 {
            return Err("Native workspaces must contain between 1 and 24 items.".into());
        }
        for workspace in &workspaces.items {
            let id = uuid::Uuid::parse_str(&workspace.id)
                .map_err(|_| "Invalid native workspace ID.")?;
            if !ids.insert(id)
                || workspace.name.trim().is_empty()
                || workspace.name.chars().count() > 80
                || workspace.name.chars().any(char::is_control)
                || workspace.color.len() != 7
                || !workspace.color.starts_with('#')
                || !workspace.color[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
                || !valid_native_workspace_icon(&workspace.icon)
            {
                return Err("Invalid native workspace metadata or duplicate ID.".into());
            }
            if let Some(url) = &workspace.url {
                validate_native_workspace_url(url)?;
            }
            if let Some(layout) = &workspace.layout {
                validate_native_layout(layout)?;
            }
        }
        if !workspaces.items.iter().any(|item| item.id == workspaces.active_id) {
            return Err("Native active workspace does not exist.".into());
        }
    Ok(())
}

/// Explicit bundled catalogue keys only; never file paths or arbitrary asset URLs.
pub fn valid_native_workspace_icon(value: &str) -> bool {
    ["folder", "code", "terminal", "globe", "sparkles"].contains(&value)
        || value.strip_prefix("lucide:").is_some_and(|key|
            include_str!("workspace_icons.txt").lines().any(|name| name == key))
}

/// Workspace URLs are presentation metadata; they never grant browser authority.
pub fn validate_native_workspace_url(value: &str) -> Result<(), String> {
    let valid = value.len() <= 8192 && !value.chars().any(char::is_control)
        && url::Url::parse(value).is_ok_and(|url| matches!(url.scheme(), "http" | "https")
            && url.host_str().is_some() && url.username().is_empty() && url.password().is_none());
    if valid { Ok(()) } else { Err("Enter an HTTP(S) website URL without credentials.".into()) }
}

fn validate_native_layout(layout: &Value) -> Result<(), String> {
    let layout: PreferenceLayout =
        serde_json::from_value(layout.clone()).map_err(|_| "Invalid native layout schema.")?;
    if layout.version != Some(1) {
        return Err("Unsupported native layout version.".into());
    }
    let mut count = 0;
    let mut ids = std::collections::HashSet::new();
    validate_preference_pane(&layout.center, 0, &mut count, &mut ids)?;
    for dock in [layout.left_dock, layout.right_dock, layout.bottom_dock]
        .into_iter()
        .flatten()
    {
        if !["left", "right", "bottom"].contains(&dock.placement.as_str())
            || !dock.size.is_finite()
            || !(0.0..=100000.0).contains(&dock.size)
        {
            return Err("Invalid native dock placement/size.".into());
        }
        let _ = dock.open;
        validate_preference_pane(&dock.panel, 0, &mut count, &mut ids)?;
    }
    Ok(())
}

fn validate_native_browser_url(value: &str) -> Result<(), String> {
    crate::browser_links::validate_saved_url(value)
}

fn validate_preference_pane(
    pane: &PreferencePane,
    depth: usize,
    count: &mut usize,
    ids: &mut std::collections::HashSet<String>,
) -> Result<(), String> {
    *count += 1;
    if depth > 32 || *count > 256 {
        return Err("Native layout exceeds its limits.".into());
    }
    match &pane.info {
        PreferencePaneInfo::Panel(identity) => {
            if pane.panel_name != "MonitterNativePane"
                || !pane.children.is_empty()
                || identity.id.is_empty()
                || identity.id.len() > 128
                || !identity
                    .id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_:./".contains(&byte))
                || !ids.insert(identity.id.clone())
            {
                return Err("Invalid/duplicate native pane identity.".into());
            }
        }
        PreferencePaneInfo::Stack { sizes, axis } => {
            if pane.panel_name != "StackPanel"
                || *axis > 1
                || sizes.len() > 64
                || sizes
                    .iter()
                    .any(|size| !size.is_finite() || !(0.0..=100000.0).contains(size))
            {
                return Err("Invalid native split layout.".into());
            }
        }
        PreferencePaneInfo::Tabs { active_index } => {
            if pane.panel_name != "TabPanel" || *active_index > 64 {
                return Err("Invalid native tab layout.".into());
            }
        }
    }
    for child in &pane.children {
        validate_preference_pane(child, depth + 1, count, ids)?;
    }
    Ok(())
}
pub(crate) struct NativePreferenceStore {
    dir: PathBuf,
    writes: std::sync::Mutex<()>,
}
impl NativePreferenceStore {
    pub(crate) fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            writes: std::sync::Mutex::new(()),
        }
    }
    pub(crate) fn load(&self) -> Result<NativePreferences, String> {
        let _guard = self
            .writes
            .lock()
            .map_err(|_| "Native preference lock failed.")?;
        native_preferences_read(&self.dir)
    }
    pub(crate) fn update_custom_themes(&self, expected_revision: &str, mutate: impl FnOnce(&mut crate::custom_themes::CustomThemeState) -> Result<(), String>) -> Result<NativePreferences, String> {
        let _guard = self.writes.lock().map_err(|_| "Native preference lock failed.")?;
        let mut next = native_preferences_read(&self.dir)?;
        if expected_revision != next.revision { return Err("Native preferences changed; reload before saving.".into()); }
        mutate(&mut next.data.appearance.custom_themes)?;
        validate_native_data(&next.data)?;
        next.revision = uuid::Uuid::new_v4().to_string();
        let bytes = serde_json::to_vec(&next).map_err(|e| e.to_string())?;
        if bytes.len() > MAX_NATIVE_PREFERENCE_BYTES { return Err("Native preferences exceed 512 KiB.".into()); }
        native_preferences_write(&self.dir, &bytes)?;
        Ok(next)
    }
    pub(crate) fn update_appearance(&self, revision: Option<&str>, patch: &serde_json::Map<String, Value>) -> Result<NativePreferences, String> {
        let _guard = self.writes.lock().map_err(|_| "Native preference lock failed.")?;
        let mut next = native_preferences_read(&self.dir)?;
        if revision.is_some_and(|revision| revision != next.revision) {
            return Err("Native preferences changed; reload before saving.".into());
        }
        let mut appearance = serde_json::to_value(&next.data.appearance).map_err(|e| e.to_string())?;
        let object = appearance.as_object_mut().ok_or("Invalid native appearance.")?;
        for (key, value) in patch { object.insert(key.clone(), value.clone()); }
        next.data.appearance = serde_json::from_value(appearance).map_err(|e| e.to_string())?;
        validate_native_data(&next.data)?;
        next.revision = uuid::Uuid::new_v4().to_string();
        let bytes = serde_json::to_vec(&next).map_err(|e| e.to_string())?;
        if bytes.len() > MAX_NATIVE_PREFERENCE_BYTES { return Err("Native preferences exceed 512 KiB.".into()); }
        native_preferences_write(&self.dir, &bytes)?;
        Ok(next)
    }
    pub(crate) fn save(
        &self,
        revision: &str,
        data: NativePreferenceData,
    ) -> Result<NativePreferences, String> {
        let _guard = self
            .writes
            .lock()
            .map_err(|_| "Native preference lock failed.")?;
        validate_native_data(&data)?;
        let previous = native_preferences_read(&self.dir)?;
        if previous.revision != revision {
            return Err(
                "Native preferences changed; reload before saving. Draft was not overwritten."
                    .into(),
            );
        }
        let next = NativePreferences {
            revision: uuid::Uuid::new_v4().to_string(),
            data,
        };
        let bytes = serde_json::to_vec(&next).map_err(|error| error.to_string())?;
        if bytes.len() > MAX_NATIVE_PREFERENCE_BYTES {
            return Err("Native preferences exceed 512 KiB.".into());
        }
        native_preferences_write(&self.dir, &bytes)?;
        Ok(next)
    }
}
#[cfg(unix)]
fn preference_directory(dir: &std::path::Path) -> Result<std::fs::File, String> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    // O_NOFOLLOW anchors the profile directory itself; subsequent operations
    // use openat/renameat against this retained FD, avoiding path-swap races.
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(dir)
        .map_err(|error| error.to_string())?;
    file.set_permissions(std::fs::Permissions::from_mode(0o700))
        .map_err(|error| error.to_string())?;
    Ok(file)
}
#[cfg(unix)]
fn preference_open(
    dir: &std::fs::File,
    name: &std::ffi::CStr,
    flags: i32,
) -> std::io::Result<std::fs::File> {
    use std::os::fd::{AsRawFd, FromRawFd};
    // SAFETY: live directory FD, nul-terminated name, newly owned resulting FD.
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            name.as_ptr(),
            flags | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            0o600,
        )
    };
    if fd < 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(unsafe { std::fs::File::from_raw_fd(fd) })
    }
}
#[cfg(unix)]
fn native_preferences_read(dir: &std::path::Path) -> Result<NativePreferences, String> {
    use std::io::Read;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let directory = preference_directory(dir)?;
    let name = std::ffi::CString::new(NATIVE_PREFERENCES_FILE).unwrap();
    let file = match preference_open(&directory, &name, libc::O_RDONLY | libc::O_NONBLOCK) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(NativePreferences::default());
        }
        Err(error) => return Err(error.to_string()),
    };
    let metadata = file.metadata().map_err(|error| error.to_string())?;
    if !metadata.is_file()
        || metadata.nlink() != 1
        || metadata.len() > MAX_NATIVE_PREFERENCE_BYTES as u64
    {
        return Err("Unsafe or oversized native preferences file.".into());
    }
    file.set_permissions(std::fs::Permissions::from_mode(0o600))
        .map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_NATIVE_PREFERENCE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > MAX_NATIVE_PREFERENCE_BYTES {
        return Err("Native preferences exceed 512 KiB.".into());
    }
    let prefs: NativePreferences =
        serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    if uuid::Uuid::parse_str(&prefs.revision).is_err() {
        return Err("Invalid native preference revision.".into());
    }
    validate_native_data(&prefs.data)?;
    Ok(prefs)
}
#[cfg(unix)]
fn native_preferences_write(dir: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    use std::os::fd::AsRawFd;
    let directory = preference_directory(dir)?;
    let temp = std::ffi::CString::new(format!(".native-ui-{}.tmp", uuid::Uuid::new_v4())).unwrap();
    let destination = std::ffi::CString::new(NATIVE_PREFERENCES_FILE).unwrap();
    let result = (|| {
        let mut file = preference_open(
            &directory,
            &temp,
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
        )
        .map_err(|error| error.to_string())?;
        file.write_all(bytes)
            .and_then(|_| file.sync_all())
            .map_err(|error| error.to_string())?;
        // SAFETY: same retained directory and valid nul-terminated basenames.
        if unsafe {
            libc::renameat(
                directory.as_raw_fd(),
                temp.as_ptr(),
                directory.as_raw_fd(),
                destination.as_ptr(),
            )
        } != 0
        {
            return Err(std::io::Error::last_os_error().to_string());
        }
        directory.sync_all().map_err(|error| error.to_string())
    })();
    if result.is_err() {
        unsafe { libc::unlinkat(directory.as_raw_fd(), temp.as_ptr(), 0) };
    }
    result
}
#[cfg(not(unix))]
fn native_preferences_read(_: &std::path::Path) -> Result<NativePreferences, String> {
    Err("Native preferences require the supported Unix desktop.".into())
}
#[cfg(not(unix))]
fn native_preferences_write(_: &std::path::Path, _: &[u8]) -> Result<(), String> {
    Err("Native preferences require the supported Unix desktop.".into())
}

const LOCAL: &[&str] = &[
    "set_quota_resume",
    "change_task_provider",
    "get_task_captured_events",
    "summarize_notification", "summarize_archived_task", "summarize_orchestrator_cycle", "rename_all", "read_admin_activity",
    "read_project_build_queue", "recover_project_build",
    "get_command_capabilities",
    "merge_task_worktree",
    "list_system_fonts",
    "choose_local_folder",
    "plan_jev_route",
    "record_jev_route",
    "plan_jev_command",
    "mail_get_config",
    "mail_configure_gmail",
    "mail_start_connect",
    "mail_connect_status",
    "mail_cancel_connect",
    "mail_set_account_agents",
    "mail_disconnect",
    "refresh_mail_inbox",
    "request_mail_detail",
    "get_mail_detail",
    "summarize_mail_thread",
    // Owner-local settings. These are advertised only on the authenticated
    // GPUI IPC path; they are intentionally not added to Service::lan_invoke.
    "get_extension_config",
    "save_extension_config",
    "list_environment_secrets",
    "set_environment_secret",
    "delete_environment_secret",
];

/// Owner-only runtime status. The access code never enters a Snapshot or LAN command.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeLanStatus {
    pub running: bool,
    pub info: crate::lan::Info,
}

fn lan_asset_roots(
    profile: &std::path::Path,
    executable: &std::path::Path,
) -> Result<Vec<PathBuf>, String> {
    validate_profile(profile)?;
    let mut candidates = vec![profile.join("lan-web")];
    if let Some(macos) = executable
        .parent()
        .filter(|p| p.file_name().is_some_and(|name| name == "MacOS"))
    {
        if let Some(contents) = macos
            .parent()
            .filter(|p| p.file_name().is_some_and(|name| name == "Contents"))
        {
            candidates.push(contents.join("Resources/lan-web"));
        }
    }
    let mut roots = Vec::new();
    for candidate in candidates {
        let Ok(metadata) = std::fs::symlink_metadata(&candidate) else {
            continue;
        };
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err("LAN assets must be a real directory, not a link.".into());
        }
        let entry = candidate.join("index.html");
        let Ok(metadata) = std::fs::symlink_metadata(&entry) else {
            continue;
        };
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err("LAN entry page must be a real file, not a link.".into());
        }
        roots.push(candidate);
    }
    if roots.is_empty() {
        return Err("Remote-client assets are missing. Publish lan-web into the experimental profile or package Resources/lan-web before starting LAN access.".into());
    }
    Ok(roots)
}

struct Session {
    lan_control: std::sync::Mutex<()>,
    service: Arc<Service>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.service.cleanup();
    }
}

/// Cloneable handle to exactly one isolated service; clones do not reopen data.
#[derive(Clone)]
struct BackendService(Arc<Session>);

impl BackendService {
    pub fn begin_voice_session(&self, task_id: String, client_id: String) -> Result<crate::voice_session::VoiceLease, String> { self.ensure_running()?; self.0.service.begin_voice_session(task_id, client_id) }
    pub fn end_voice_session(&self, lease: &crate::voice_session::VoiceLease) -> Result<(), String> { self.ensure_running()?; self.0.service.end_voice_session(lease) }
    pub fn admit_voice_utterance(&self, input: crate::voice_admission::VoiceUtterance) -> Result<crate::voice_admission::VoiceReceipt, String> { self.ensure_running()?; self.0.service.admit_voice_utterance(input) }
    pub fn renew_voice_session(&self, lease: &crate::voice_session::VoiceLease) -> Result<(), String> { self.ensure_running()?; self.0.service.renew_voice_session(lease) }
    pub fn read_voice_receipt(&self, task_id: &str, client_id: &str, id: &str) -> Result<Option<crate::voice_admission::VoiceReceipt>, String> { self.ensure_running()?; self.0.service.read_voice_receipt(task_id, client_id, id) }
    /// Owner-native picker input only. Never exposed through LAN/mobile dispatch.
    /// Call off the UI thread for a path explicitly selected by the user.
    pub fn read_attachment_file(&self, source_path: &str) -> Result<ReadAttachmentFile, String> {
        self.ensure_running()?;
        crate::attachments::read_attachment_file(source_path)
    }

    /// Capture/check the picker destination under the same state lock used to
    /// resolve storage. Later task moves cannot redirect this file transfer.
    pub fn store_selected_attachment(
        &self,
        task_id: &str,
        expected_host_id: &str,
        expected_cwd: &str,
        file: ReadAttachmentFile,
        preview_data_url: Option<String>,
    ) -> Result<Attachment, String> {
        self.ensure_running()?;
        self.0.service.store_attachment_checked(
            crate::attachments::AttachmentTarget {
                task_id: Some(task_id.to_owned()),
                agent_id: None,
                project_id: None,
            },
            file.filename,
            file.mime_type,
            file.data_base64,
            preview_data_url,
            None,
            Some((expected_host_id, expected_cwd)),
        )
    }

    /// Unsent native draft variant of `store_selected_attachment`. The backend
    /// derives the destination from the agent and optional project, exactly as
    /// `store_attachment`'s draft target does, then checks it against the
    /// destination the picker captured. Owner-native private IPC only.
    pub fn store_selected_draft_attachment(
        &self,
        agent_id: &str,
        project_id: Option<&str>,
        expected_host_id: &str,
        expected_cwd: &str,
        file: ReadAttachmentFile,
        preview_data_url: Option<String>,
    ) -> Result<Attachment, String> {
        self.ensure_running()?;
        self.0.service.store_attachment_checked(
            crate::attachments::AttachmentTarget {
                task_id: None,
                agent_id: Some(agent_id.to_owned()),
                project_id: project_id.map(str::to_owned),
            },
            file.filename,
            file.mime_type,
            file.data_base64,
            preview_data_url,
            None,
            Some((expected_host_id, expected_cwd)),
        )
    }

    /// Explicit owner-native listener controls; never dispatched via LAN/relay.
    /// All three methods can perform I/O and belong on a background worker.
    /// Approved pairing host forwarding; intentionally excludes native-only commands
    /// and preserves LAN snapshot mutation results for remote clients.
    pub fn pairing_host_invoke(&self, command: &str, args: Value) -> Result<Value, String> {
        self.ensure_running()?;
        self.0.service.lan_invoke(command, args)
    }
    pub fn read_lan_status(&self) -> Result<NativeLanStatus, String> {
        let _control = self
            .0
            .lan_control
            .lock()
            .map_err(|_| "LAN control lock failed.")?;
        self.lan_status_locked()
    }
    fn lan_status_locked(&self) -> Result<NativeLanStatus, String> {
        let running = self
            .0
            .service
            .lan
            .lock()
            .map_err(|_| "LAN server lock failed.")?
            .is_some();
        let mut info = self.0.service.lan_info();
        info.access_code_required = true;
        if !running && info.error.as_deref() == Some("LAN server is unavailable.") {
            info.error = None;
        }
        Ok(NativeLanStatus { running, info })
    }
    /// Owner-only: save a chosen code and update authentication without restarting agents or listeners.
    pub fn set_lan_access_code(&self, code: String) -> Result<NativeLanStatus, String> {
        crate::lan::validate_access_code(&code)?;
        let _control = self.0.lan_control.lock().map_err(|_| "LAN control lock failed.")?;
        let path = self.0.service.native_preferences.dir.join("lan-access-code");
        {
            let mut slot = self.0.service.lan.lock().map_err(|_| "LAN server lock failed.")?;
            if let Some(server) = slot.as_mut() {
                server.set_access_code(&path, &code)?;
            } else {
                crate::lan::save_access_code(&path, &code)?;
            }
        }
        self.lan_status_locked()
    }
    pub fn start_lan(&self) -> Result<NativeLanStatus, String> {
        let _control = self
            .0
            .lan_control
            .lock()
            .map_err(|_| "LAN control lock failed.")?;
        if self
            .0
            .service
            .stopping
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return Err("The experimental desktop is shutting down.".into());
        }
        let mut slot = self
            .0
            .service
            .lan
            .lock()
            .map_err(|_| "LAN server lock failed.")?;
        if slot.is_none() {
            let result = (|| {
                let executable = std::env::current_exe().map_err(|e| e.to_string())?;
                let roots = lan_asset_roots(&self.0.service.native_preferences.dir, &executable)?;
                crate::lan::Server::start_authenticated(
                    Arc::clone(&self.0.service),
                    roots,
                    self.0.service.native_preferences.dir.join("lan-tls.json"),
                )
            })();
            match result {
                Ok(server) => {
                    if self
                        .0
                        .service
                        .stopping
                        .load(std::sync::atomic::Ordering::Acquire)
                    {
                        drop(server);
                        return Err("The experimental desktop is shutting down.".into());
                    }
                    *slot = Some(server);
                    *self
                        .0
                        .service
                        .lan_error
                        .lock()
                        .map_err(|_| "LAN status lock failed.")? = None;
                }
                Err(error) => {
                    *self
                        .0
                        .service
                        .lan_error
                        .lock()
                        .map_err(|_| "LAN status lock failed.")? = Some(error.clone());
                    return Err(error);
                }
            }
        }
        drop(slot);
        self.lan_status_locked()
    }
    pub fn stop_lan(&self) -> Result<NativeLanStatus, String> {
        let _control = self
            .0
            .lan_control
            .lock()
            .map_err(|_| "LAN control lock failed.")?;
        self.0
            .service
            .lan
            .lock()
            .map_err(|_| "LAN server lock failed.")?
            .take();
        *self
            .0
            .service
            .lan_error
            .lock()
            .map_err(|_| "LAN status lock failed.")? = None;
        self.lan_status_locked()
    }

    /// Open a fixed experimental profile. There is deliberately no arbitrary
    /// data-directory argument. History imports use the separately bounded,
    /// owner-local record method, never open another profile through Service.
    pub fn open() -> Result<Self, String> {
        {
            let dir = local_profile_dir()?;
            validate_profile(&dir)?;
            let service = Service::open(None, dir)?;
            if let Err(error) = service.initialize_collaboration() {
                service.cleanup();
                return Err(error);
            }
            if let Err(error) = service.recover_restart() {
                service.cleanup();
                return Err(error);
            }
            service.dispatch_startup_queues();
            service.start_idle_collector();
            service.start_scheduler();
            service.sites.resume();
            let backend = Self(Arc::new(Session {
                lan_control: std::sync::Mutex::new(()),
                service,
            }));
            // Serve browsers on LAN and Tailscale whenever the backend starts.
            // start_lan retains errors for the owner UI; web startup failure must
            // not prevent local agents or private desktop IPC from starting.
            let _ = backend.start_lan();
            Ok(backend)
        }
    }

    pub fn device_preferences_pending(&self) -> Result<Value, String> { self.ensure_running()?; self.0.service.device_preferences.pending() }
    pub fn device_preferences_claim(&self, id: &str) -> Result<bool, String> {
        self.ensure_running()?;
        self.0.service.claim_device_request(id)
    }
    pub fn device_preferences_complete(&self, id: &str, value: Option<Value>, error: Option<String>) -> Result<(), String> {
        self.ensure_running()?;
        let result = match (value, error) { (Some(value), None) => Ok(value), (None, Some(error)) if !error.is_empty() && error.len() <= 4096 => Err(error), _ => return Err("Supply exactly one result value or error.".into()) };
        self.0.service.device_preferences.complete(id, result)
    }
    /// Private native layout/preferences only. Run these filesystem calls off UI.
    pub fn load_native_preferences(&self) -> Result<NativePreferences, String> {
        self.ensure_running()?;
        self.0.service.native_preferences.load()
    }
    pub(crate) fn import_project_history(
        &self,
        input: crate::gpui_history_import::GpuiHistoryImport,
    ) -> Result<crate::gpui_history_import::GpuiHistoryImportReport, String> {
        self.ensure_running()?;
        self.0.service.import_gpui_history(input)
    }
    pub(crate) fn validate_project_history(
        &self,
        input: crate::gpui_history_import::GpuiHistoryImport,
    ) -> Result<(), String> {
        self.ensure_running()?;
        self.0.service.validate_gpui_history(input)
    }
    pub fn save_native_preferences(
        &self,
        expected_revision: &str,
        data: NativePreferenceData,
    ) -> Result<NativePreferences, String> {
        if self
            .0
            .service
            .stopping
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return Err("The experimental desktop is shutting down.".into());
        }
        let saved = self.0.service.native_preferences.save(expected_revision, data)?;
        self.0.service.notify_native_subscribers();
        Ok(saved)
    }
    pub(crate) fn prepare_replacement(&self) -> Result<(), String> { self.0.service.prepare_replacement() }
    pub(crate) fn begin_restart(&self, mode: crate::server_restart::RestartMode) -> Result<crate::server_restart::RestartStatus, String> { self.0.service.begin_restart(mode) }
    pub(crate) fn poll_restart(&self) -> Result<Option<crate::server_restart::RestartStatus>, String> { self.0.service.poll_restart() }
    pub(crate) fn cancel_restart(&self) -> Result<(), String> { self.0.service.cancel_restart() }
    pub(crate) fn restart_active_agents(&self) -> Result<Vec<crate::server_restart::RestartAgent>, String> { self.0.service.restart_active_agents() }
    pub(crate) fn start_external_mcp_remote(&self) {
        let service = &self.0.service;
        let _ = service.external_mcp_local.reconcile(service);
        let _ = service.external_mcp_mode_c.reconcile(service);
    }

    pub fn shutdown(&self) {
        self.0.service.cleanup();
    }

    pub fn get_project_orchestrator(&self, project_id: String) -> Result<Option<ProjectOrchestrator>, String> {
        self.0.service.project_orchestrator_get(&project_id)
    }
    pub fn configure_project_orchestrator(&self, input: ProjectOrchestratorInput) -> Result<ProjectOrchestrator, String> {
        self.0.service.project_orchestrator_configure(input)
    }
    pub fn control_project_orchestrator(&self, project_id: String, action: ProjectOrchestratorAction) -> Result<ProjectOrchestrator, String> {
        self.0.service.project_orchestrator_control(&project_id, action)
    }
    pub(crate) fn sites(&self, action: crate::sites::SitesAction) -> Result<crate::sites::SitesState, String> {
        self.ensure_running()?;
        self.0.service.sites_action(action, None)
    }

    pub fn save_schedule(&self, input: ScheduleInput) -> Result<NativeScheduleMutation, String> {
        self.ensure_running()?;
        let saved_id = self.0.service.save_schedule_native(input)?;
        Ok(NativeScheduleMutation { accepted: true, saved_id: Some(saved_id), deleted_id: None })
    }

    pub fn schedule_action(
        &self,
        id: String,
        action: ScheduleAction,
    ) -> Result<NativeScheduleMutation, String> {
        self.ensure_running()?;
        let deleted = matches!(action, ScheduleAction::Delete);
        let receipt_id = id.clone();
        match action {
            ScheduleAction::Pause => self.0.service.set_schedule_enabled(id, false),
            ScheduleAction::Resume => self.0.service.set_schedule_enabled(id, true),
            ScheduleAction::RunNow => self.0.service.run_schedule_now(id),
            ScheduleAction::Delete => self.0.service.delete_schedule(id),
        }?;
        Ok(NativeScheduleMutation {
            accepted: true,
            saved_id: (!deleted).then(|| receipt_id.clone()),
            deleted_id: deleted.then_some(receipt_id),
        })
    }

    fn ensure_running(&self) -> Result<(), String> {
        if self
            .0
            .service
            .stopping
            .load(std::sync::atomic::Ordering::Acquire)
        {
            Err("The experimental desktop is shutting down.".into())
        } else {
            Ok(())
        }
    }

    /// Typed native state transfer; no JSON serialization or renderer IPC hop.
    /// The journal and committed revision remain owned by the existing service.
    pub fn read_ui_changes(&self, revision: Option<&str>) -> Result<UiDeltaResponse, String> {
        self.ensure_running()?;
        self.0.service.ui_delta(revision)
    }

    /// Private native save acknowledgement. Authoritative records arrive on the
    /// retained UI change feed; never return the complete workspace history.
    pub fn save_project_ideas(&self, project_id: &str, ideas: Vec<crate::model::ProjectIdea>, expected_revision: u64) -> Result<u64, String> {
        self.ensure_running()?;
        self.0.service.save_project_ideas_ack(project_id, ideas, expected_revision)
    }

    /// Private native projection; scope controls reset tails and delta previews,
    /// while journal revisions and authoritative history remain shared.
    pub fn read_native_ui_changes(
        &self,
        revision: Option<&str>,
        message_task_ids: &[String],
    ) -> Result<UiDeltaResponse, String> {
        self.ensure_running()?;
        let mut response = self.0.service.native_ui_delta(revision, message_task_ids)?;
        response.mcp_presence = self.0.service.mcp_pane_labels()?;
        Ok(response)
    }

    pub fn read_native_ui_changes_v2(&self, revision: Option<&str>, message_task_ids: &[String]) -> Result<UiDeltaResponse, String> {
        self.ensure_running()?;
        let mut response = self.0.service.native_ui_delta_patched(revision, message_task_ids)?;
        response.mcp_presence = self.0.service.mcp_pane_labels()?;
        Ok(response)
    }

    /// Read-only local diagnostics for the persistent server's idle collector.
    /// Deliberately not part of the shared/mobile command allowlist.
    pub fn publish_report_theme(&self, theme: &crate::report_styles::ReportTheme) -> Result<(), String> { self.ensure_running()?; self.0.service.publish_report_theme(theme) }
    pub fn work_log_owner(&self,operation:&str,args:Value)->Result<Value,String>{self.ensure_running()?;self.0.service.work_log_owner(operation,args)}
    pub fn read_browser_open_requests(&self) -> Result<Vec<BrowserOpenRequest>, String> { self.ensure_running()?; self.0.service.read_browser_open_requests() }
    fn read_ssh_preview(&self, task_id: &str, host_id: &str, path: &str) -> Result<crate::ssh_preview::Preview, String> {
        self.ensure_running()?;
        self.0.service.read_ssh_preview(task_id, host_id, path)
    }
    pub fn ack_browser_open_request(&self, id: &str) -> Result<(), String> { self.ensure_running()?; self.0.service.ack_browser_open_request(id) }
    pub fn read_idle_runtime_status(&self) -> Result<Value, String> {
        self.ensure_running()?;
        self.0.service.idle_runtime_status()
    }

    /// Confirm only the affected queue item, approval or task. Never transfer
    /// workspace metadata or replay a mutation after an ambiguous response.
    pub fn confirm_native_command(&self, command: &str, args: &Value, before: &Value) -> Result<bool, String> {
        self.ensure_running()?;
        let data = self.0.service.committed_data()?;
        let snapshot = &data.snapshot;
        let text = |key: &str| args[key].as_str().unwrap_or_default();
        Ok(match command {
            "send_message" => snapshot.queued_messages.iter().filter(|row| {
                row.task_id == text("taskId") && row.text == text("text")
                    && row.sender_agent_id.is_none()
                    && serde_json::json!(row.attachment_ids) == args.get("attachmentIds").cloned().unwrap_or_else(|| serde_json::json!([]))
                    && before["recoveryStartedAt"].as_i64().is_none_or(|started| row.created_at >= started)
                    && !before["queuedMessages"].as_array().into_iter().flatten().any(|old| old["id"].as_str() == Some(row.id.as_str()))
            }).take(2).count() == 1,
            "edit_queued_message" => snapshot.queued_messages.iter().any(|row| row.id == text("id") && row.text == text("text")),
            "resolve_input" | "resolve_approval" | "resolve_mcp_approval" => snapshot.approval_requests.iter().any(|row| {
                row.id == text("approvalId") && matches!(row.status.as_str(), "approved" | "denied")
                    && if command == "resolve_input" { row.response.as_ref() == args.get("response") }
                    else { row.decision.as_deref() == args["decision"].as_str() }
            }),
            "cancel_task" => snapshot.tasks.iter().any(|row| row.id == text("taskId") && matches!(row.status.as_str(), "interrupted" | "idle" | "completed")),
            _ => false,
        })
    }

    pub fn read_task_messages(
        &self,
        task_id: &str,
        before_id: Option<&str>,
        limit: Option<u32>,
    ) -> Result<TaskMessagesPage, String> {
        self.ensure_running()?;
        self.0.service.task_messages(task_id, before_id, limit)
    }

    pub fn read_channel_messages(
        &self,
        channel_id: &str,
        before_id: Option<&str>,
        limit: Option<u32>,
    ) -> Result<ChannelMessagesPage, String> {
        self.ensure_running()?;
        self.0
            .service
            .channel_messages(channel_id, before_id, limit)
    }

    /// Wake a native view after committed state changes. A single pending wake
    /// coalesces bursts; the revisioned snapshot remains authoritative.
    pub fn subscribe_changes(&self) -> Result<async_channel::Receiver<()>, String> {
        self.ensure_running()?;
        let (sender, receiver) = async_channel::bounded(1);
        self.0
            .service
            .native_subscribers
            .lock()
            .map_err(|_| "Native state subscription lock failed.")?
            .push(sender);
        Ok(receiver)
    }

    /// Native PTY input is binary (for example legacy terminal mouse reports).
    /// This typed in-process path preserves the existing session lookup, input
    /// size limit and exited-session checks without widening the LAN protocol.
    pub fn write_terminal_input(&self, id: &str, bytes: &[u8]) -> Result<(), String> {
        if self
            .0
            .service
            .stopping
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return Err("The experimental desktop is shutting down.".into());
        }
        self.0.service.terminal(id)?.write(bytes)
    }

    /// Private owner-only typed metadata. The renderer never receives secrets.
    pub fn get_agent_extension_assignments(
        &self,
        agent_id: &str,
    ) -> Result<ExtensionAssignments, String> {
        if self
            .0
            .service
            .stopping
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return Err("The experimental desktop is shutting down.".into());
        }
        if !self.0.service.eligible_agent_ids()?.contains(agent_id) {
            return Err("Choose a saved non-internal agent.".into());
        }
        let config = self.0.service.extension_config()?;
        Ok(assignment_projection(&config, agent_id))
    }
    /// Modify only one membership, keeping private configuration entirely native.
    /// Existing normalization, stale-write checks and grant revocation still apply.
    pub fn set_agent_extension_assignment(
        &self,
        agent_id: &str,
        entry_id: &str,
        kind: ExtensionAssignmentKind,
        assigned: bool,
        expected_revision: &str,
    ) -> Result<ExtensionAssignments, String> {
        if self
            .0
            .service
            .stopping
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return Err("The experimental desktop is shutting down.".into());
        }
        if !self.0.service.eligible_agent_ids()?.contains(agent_id) {
            return Err("Choose a saved non-internal agent.".into());
        }
        let mut config = self.0.service.extension_config()?;
        if config.revision.as_deref() != Some(expected_revision) {
            return Err("Extension assignments changed. Refresh before editing.".into());
        }
        let ids = match kind {
            ExtensionAssignmentKind::Server => {
                &mut config
                    .mcp_servers
                    .iter_mut()
                    .find(|entry| entry.id == entry_id)
                    .ok_or("Extension server no longer exists.")?
                    .agent_ids
            }
            ExtensionAssignmentKind::Skill => {
                let entry = config
                    .skills
                    .iter_mut()
                    .find(|entry| entry.id == entry_id)
                    .ok_or("Managed skill no longer exists.")?;
                if entry.all_agents {
                    return Err("This skill applies to all agents; change its global scope in extension settings.".into());
                }
                &mut entry.agent_ids
            }
        };
        ids.retain(|id| id != agent_id);
        if assigned {
            ids.push(agent_id.to_owned());
        }
        let saved = self.0.service.save_extension_config(config)?;
        Ok(assignment_projection(&saved, agent_id))
    }

    pub fn invoke(&self, command: &str, args: Value) -> Result<Value, String> {
        if self
            .0
            .service
            .stopping
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return Err("The experimental desktop is shutting down.".into());
        }
        let service = &self.0.service;
        match command {
            // Private native projection only. Older servers ignore the optional argument.
            "get_usage_overview" if args["footerTaskId"].is_string() => {
                let mut view = encode(service.usage_overview(Some("cache-only"))?)?;
                view["sessionCost"] = service.footer_session_cost(args["footerTaskId"].as_str().unwrap())
                    .unwrap_or(Value::Null);
                Ok(view)
            }
            crate::external_mcp_interactions::OWNER_REVIEW_COMMAND => {
                crate::external_mcp_interactions::owner_review(service, args)
            }
            crate::external_mcp_interactions::OWNER_COMMAND => {
                crate::external_mcp_interactions::owner_grant(service, args)
            }
            "external_mcp_read_audit" => {
                let limit = args["limit"].as_u64().unwrap_or(50).min(500) as usize;
                encode(service.external_mcp_audit.read_recent(limit)?)
            }
            "external_mcp_relay_command" => service.external_mcp_mode_c.command(service, args),
            name if crate::external_mcp_owner::COMMANDS.contains(&name) => {
                if matches!(name, "external_mcp_create_client" | "external_mcp_update_client") {
                    crate::external_mcp_owner::validate_selection(&service.external_mcp_store, &service.committed_data()?.snapshot, name, &args)?;
                }
                let mut result = crate::external_mcp_owner::invoke(&service.external_mcp_store, name, args, crate::model::now())?;
                if name == "external_mcp_save_settings" {
                    let local = service.external_mcp_local.reconcile(service);
                    let remote = service.external_mcp_mode_c.reconcile(service);
                    local?;
                    remote?;
                }
                if name != "external_mcp_get_config" {
                    service.external_mcp_wait.notify();
                }
                let config = if result.get("config").is_some() { &mut result["config"] } else { &mut result };
                service.external_mcp_mode_c.augment_config(service, config)?;
                service.external_mcp_local.augment_config(config);
                Ok(result)
            }
            "set_quota_resume" => {
                service.set_quota_resume(
                    args["taskId"].as_str().ok_or("taskId is required.")?,
                    args["pauseId"].as_str().ok_or("pauseId is required.")?,
                    args["enabled"].as_bool().ok_or("enabled is required.")?,
                )?;
                Ok(serde_json::json!({"accepted": true}))
            }
            "change_task_provider" => serde_json::to_value(service.change_task_provider(
                args["taskId"].as_str().ok_or("taskId is required.")?,
                args["agentId"].as_str().ok_or("agentId is required.")?,
            )?).map_err(|e| e.to_string()),
            "list_terminals" => {
                let sessions = service.list_terminals()?;
                let mut rows = Vec::with_capacity(sessions.len());
                for session in sessions {
                    let shell = session.launch_shell.clone();
                    let mut row = encode(session)?;
                    if let (Some(shell), Some(object)) = (shell, row.as_object_mut()) {
                        object.insert("launchShell".into(), Value::String(shell));
                    }
                    rows.push(row);
                }
                Ok(Value::Array(rows))
            }
            name if crate::neovim::COMMANDS.contains(&name) => crate::neovim::invoke(name, args),
            "get_command_capabilities" => {
                let mut capabilities = command_capabilities("lan")?;
                capabilities
                    .commands
                    .extend(LOCAL.iter().map(|name| name.to_string()));
                capabilities.commands.extend(crate::neovim::COMMANDS.iter().map(|name| name.to_string()));
                capabilities.commands.extend(crate::external_mcp_owner::COMMANDS.iter().map(|name| name.to_string()));
                capabilities.commands.push("external_mcp_read_audit".to_owned());
                capabilities.commands.push(crate::external_mcp_interactions::OWNER_COMMAND.to_owned());
                capabilities.commands.push(crate::external_mcp_interactions::OWNER_REVIEW_COMMAND.to_owned());
                capabilities.commands.push("external_mcp_relay_command".to_owned());
                capabilities.commands.sort();
                capabilities.commands.dedup();
                encode(capabilities)
            }
            "get_task_captured_events" => encode(service.task_captured_events(
                &arg::<String>(&args, "taskId")?,
                args.get("before").filter(|value| !value.is_null()).cloned().map(serde_json::from_value).transpose().map_err(|_| "Invalid before.")?,
                args.get("limit").filter(|value| !value.is_null()).cloned().map(serde_json::from_value).transpose().map_err(|_| "Invalid limit.")?,
            )?),
            "read_admin_activity" => service.read_admin_activity(),
            "rename_all" => {
                service.rename_all(arg(&args, "targets")?)?;
                Ok(serde_json::json!({"accepted": true}))
            }
            "summarize_notification" => service.summarize_notification(&arg::<String>(&args, "taskId")?, &arg::<String>(&args, "messageId")?),
            "summarize_archived_task" => service.summarize_archived_task(&arg::<String>(&args, "taskId")?),
            "summarize_orchestrator_cycle" => service.summarize_orchestrator_cycle(&arg::<String>(&args, "taskId")?, &arg::<String>(&args, "messageId")?),
            "read_project_build_queue" => service.read_project_build_queue(&arg::<String>(&args, "projectId")?),
            "merge_task_worktree" => {
                service.merge_task_worktree(&arg::<String>(&args, "taskId")?)?;
                Ok(serde_json::json!({"accepted": true}))
            }
            "recover_project_build" => service.recover_project_build(&arg::<String>(&args, "buildRunId")?, arg(&args, "processStopped")?, &arg::<String>(&args, "summary")?),
            "get_extension_config" => encode(service.extension_config()?),
            "save_extension_config" => encode(service.save_extension_config(arg(&args, "config")?)?),
            "list_environment_secrets" => encode(service.environment_secrets()?),
            "set_environment_secret" => encode(service.set_environment_secret(
                arg(&args, "revision")?,
                arg(&args, "name")?,
                arg(&args, "value")?,
                arg(&args, "description")?,
            )?),
            "delete_environment_secret" => encode(service.delete_environment_secret(
                arg(&args, "revision")?,
                arg(&args, "name")?,
            )?),
            "mail_get_config" => encode(service.mail.config()?),
            "mail_configure_gmail" => encode(service.mail.configure_gmail(
                arg(&args, "revision")?,
                arg(&args, "clientId")?,
                optional(&args, "clientSecret")?,
            )?),
            "mail_start_connect" => {
                let start = service.mail.start_connect()?;
                // The callback/token handling remains in MailService. Opening
                // its generated Google URL is an explicit local UI action.
                let opened = open_external_url(&start.authorization_url);
                if opened.is_err() {
                    let _ = service.mail.cancel_connect(&start.attempt_id);
                    return Err(
                        "Could not open the system browser for Gmail sign-in. Try again.".into(),
                    );
                }
                encode(start)
            }
            "mail_connect_status" => encode(
                service
                    .mail
                    .connect_status(&arg::<String>(&args, "attemptId")?)?,
            ),
            "mail_cancel_connect" => {
                service
                    .mail
                    .cancel_connect(&arg::<String>(&args, "attemptId")?)?;
                Ok(Value::Null)
            }
            "mail_set_account_agents" => encode(service.set_mail_account_agents(
                arg(&args, "revision")?,
                arg(&args, "accountId")?,
                arg(&args, "agentIds")?,
            )?),
            "mail_disconnect" => encode(
                service
                    .mail
                    .disconnect(arg(&args, "revision")?, arg(&args, "accountId")?)?,
            ),
            "refresh_mail_inbox" => service.refresh_mail_inbox(
                arg(&args, "taskId")?,
                arg(&args, "accountId")?,
                arg(&args, "query")?,
            ),
            "request_mail_detail" => {
                encode(service.request_mail_detail(arg(&args, "taskId")?, arg(&args, "mailId")?)?)
            }
            "get_mail_detail" => encode(service.get_mail_detail(
                &arg::<String>(&args, "taskId")?,
                &arg::<String>(&args, "mailId")?,
            )?),
            "summarize_mail_thread" => encode(service.summarize_mail_thread(
                &arg::<String>(&args, "taskId")?,
                &arg::<String>(&args, "mailId")?,
            )?),
            "list_system_fonts" => encode(crate::load_system_font_families()),
            "choose_local_folder" => encode(crate::choose_local_folder_blocking(
                optional::<String>(&args, "initial")?.unwrap_or_default(),
            )?),
            "plan_jev_route" => encode(service.plan_jev_route(
                &arg::<String>(&args, "agentId")?,
                &arg::<String>(&args, "prompt")?,
            )?),
            "record_jev_route" => {
                service.record_jev_route(
                    &arg::<String>(&args, "taskId")?,
                    &arg::<String>(&args, "traceId")?,
                )?;
                Ok(Value::Null)
            }
            "plan_jev_command" => encode(service.plan_jev_command(
                &arg::<String>(&args, "query")?,
                &arg::<Vec<crate::model_router::JevCommandCandidate>>(&args, "candidates")?,
            )?),
            // Reuse portable domain operations with native mutation receipts.
            // This does not add any command to the remote surface.
            _ => service.native_invoke(command, args),
        }
    }
}

#[path = "desktop_peer.rs"]
mod desktop_peer;
#[path = "workspace_order.rs"]
pub mod workspace_order;
#[path = "workspace_store.rs"]
pub mod workspace_store;
#[path = "experimental_desktop_ipc.rs"]
mod ipc;
pub use ipc::DesktopServer;

pub fn shared_desktop_host() -> Option<&'static str> {
    static HOST: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    HOST.get_or_init(|| desktop_peer::configured().ok().flatten().map(|peer| peer.host)).as_deref()
}

pub fn sharing_desktop() -> bool {
    !matches!(desktop_peer::configured(), Ok(None))
}

/// A linked GUI has its own startup cache, drafts and device preferences.
/// The local server's socket and database still use the original profile.
pub fn profile_dir() -> Result<PathBuf, String> {
    let local = local_profile_dir()?;
    Ok(match desktop_peer::configured()? {
        Some(peer) => peer.cache(&local),
        None => local,
    })
}

fn local_profile_dir() -> Result<PathBuf, String> {
    if let Some(value) = std::env::var_os("MONITTER_GPUI_PROFILE_DIR") {
        let path = PathBuf::from(value);
        if path.as_os_str().is_empty() || !path.is_absolute() {
            return Err("MONITTER_GPUI_PROFILE_DIR must be a nonempty absolute directory.".into());
        }
        return Ok(path);
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME").ok_or("Cannot resolve home directory.")?;
        Ok(PathBuf::from(home)
            .join("Library/Application Support")
            .join(APP_ID))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let base = match std::env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
            Some(path) if path.is_absolute() => path,
            _ => PathBuf::from(std::env::var_os("HOME").ok_or("Cannot resolve home directory.")?)
                .join(".local/share"),
        };
        Ok(base.join(APP_ID))
    }
}

/// A transport-only startup probe. Present means a same-user server accepted
/// a local connection; protocol compatibility must still be checked by connect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendAvailability {
    Absent,
    Present,
}

fn pairing_host_invoke_with(
    command: &str, args: Value,
    call: impl FnOnce(&str, Value) -> Result<Value, String>,
) -> Result<Value, String> {
    // Pairing starts with no transcript scope. Read metadata through the
    // same bounded reset/delta feed as the native workspace; the phone
    // fetches a chat's history through get_task_messages when it opens it.
    // Trimming after pairing_host_invoke is too late: the legacy snapshot
    // can already exceed the private IPC frame and replay receipt limits.
    match command {
        "get_ui_delta" => call(
            if args["metadataPatch"].as_bool() == Some(true) {
                "read_native_ui_changes_v2"
            } else {
                "read_native_ui_changes"
            },
            serde_json::json!({"revision": args.get("revision"), "messageTaskIds": []}),
        ),
        "get_snapshot" | "get_ui_snapshot" => {
            let state: UiDeltaResponse = serde_json::from_value(call("read_native_ui_changes",
                serde_json::json!({"revision": null, "messageTaskIds": []}))?)
                .map_err(|_| "Invalid paired workspace state response.")?;
            if command == "get_snapshot" {
                encode(state.snapshot.ok_or("Paired workspace reset did not return a snapshot.")?)
            } else {
                let unchanged = args["revision"].as_str() == Some(state.revision.as_str());
                Ok(serde_json::json!({"revision": state.revision,
                    "snapshot": if unchanged { None } else { state.snapshot }}))
            }
        }
        _ => call("pairing_host_invoke", serde_json::json!({"command":command,"args":args})),
    }
}

/// Cloneable GUI facade. Dropping/closing any GUI handle disconnects only;
/// execution and native preferences remain in the independent menu-bar server.
#[derive(Clone)]
pub struct DesktopService(DesktopClient, Arc<std::sync::atomic::AtomicBool>);

/// A GUI may construct retained local inputs before an IPC handshake completes.
/// Every clone binds to the same immutable server instance. No operation is
/// queued: an unavailable or unauthorized call fails before dispatch.
#[derive(Clone)]
struct DesktopClient(Arc<DesktopClientState>);
struct DesktopClientState {
    client: std::sync::OnceLock<ipc::Client>,
    workspace_ready: std::sync::atomic::AtomicBool,
}
impl DesktopClient {
    fn pending() -> Self {
        Self(Arc::new(DesktopClientState {
            client: std::sync::OnceLock::new(),
            workspace_ready: std::sync::atomic::AtomicBool::new(false),
        }))
    }
    fn connected(client: ipc::Client) -> Self {
        let facade = Self::pending();
        let _ = facade.0.client.set(client);
        facade.0.workspace_ready.store(true, std::sync::atomic::Ordering::Release);
        facade
    }
    fn instance_id(&self) -> &str {
        self.0.client.get().map(ipc::Client::instance_id).unwrap_or("")
    }
    fn disconnect(&self) {
        self.0.workspace_ready.store(false, std::sync::atomic::Ordering::Release);
        if let Some(client) = self.0.client.get() { client.disconnect(); }
    }
    fn call<T: DeserializeOwned>(&self, method: &str, args: Value) -> Result<T, String> {
        // Only bootstrap reads can run before authoritative state/preferences
        // reconcile the cached workspace. Only the two session listings may use `invoke`; every
        // mutation is denied, including calls from retained child entities.
        let bootstrap_session_listing = method == "invoke" && matches!(args["command"].as_str(), Some("list_terminals" | "list_neovim"));
        if !self.0.workspace_ready.load(std::sync::atomic::Ordering::Acquire)
            && !bootstrap_session_listing
            && !matches!(method, "read_ui_changes" | "read_native_ui_changes" | "read_native_ui_changes_v2"
                | "read_task_messages" | "read_channel_messages" | "load_native_preferences") {
            return Err("Monitter is still connecting. Try again when the workspace is ready.".into());
        }
        self.0.client.get().ok_or_else(|| "Monitter is still connecting. Try again when the workspace is ready.".to_owned())?.call(method, args)
    }
    fn subscribe(&self) -> Result<async_channel::Receiver<()>, String> {
        self.0.client.get().ok_or_else(|| "Monitter is still connecting.".to_owned())?.subscribe()
    }
}

fn native_ui_changes_or_legacy(
    unavailable: &std::sync::atomic::AtomicBool,
    native: impl FnOnce() -> Result<UiDeltaResponse, String>,
    legacy: impl FnOnce() -> Result<UiDeltaResponse, String>,
) -> Result<UiDeltaResponse, String> {
    use std::sync::atomic::Ordering;
    if unavailable.load(Ordering::Acquire) {
        return legacy();
    }
    match native() {
        Err(error) if error == ipc::UNKNOWN_PRIVATE_NATIVE_METHOD => {
            unavailable.store(true, Ordering::Release);
            legacy()
        },
        result => result,
    }
}

impl DesktopService {
    pub fn begin_voice_session(&self, task_id: &str, client_id: &str) -> Result<crate::voice_session::VoiceLease, String> { self.0.call("begin_voice_session", serde_json::json!({"taskId":task_id,"clientId":client_id})) }
    pub fn end_voice_session(&self, lease: &crate::voice_session::VoiceLease) -> Result<(), String> { self.0.call("end_voice_session", serde_json::json!({"lease":lease})) }
    pub fn admit_voice_utterance(&self, input: crate::voice_admission::VoiceUtterance) -> Result<crate::voice_admission::VoiceReceipt, String> { self.0.call("admit_voice_utterance", serde_json::json!({"input":input})) }
    pub fn renew_voice_session(&self, lease: &crate::voice_session::VoiceLease) -> Result<(), String> { self.0.call("renew_voice_session", serde_json::json!({"lease":lease})) }
    pub fn read_voice_receipt(&self, task_id: &str, client_id: &str, id: &str) -> Result<Option<crate::voice_admission::VoiceReceipt>, String> { self.0.call("read_voice_receipt", serde_json::json!({"taskId":task_id,"clientId":client_id,"utteranceId":id})) }

    /// No filesystem, socket, or process work. Safe for local workspace creation.
    pub fn pending() -> Self {
        Self(DesktopClient::pending(), Arc::new(std::sync::atomic::AtomicBool::new(false)))
    }
    /// Bind once after the background handshake. Never changes server identity
    /// and never replays a request made before connection.
    pub fn bind_connection(&self, connected: &Self) -> Result<(), String> {
        let client = connected.0.0.client.get().ok_or("Native service is not connected.")?.clone();
        self.0.0.client.set(client).map_err(|_| "Native service was already connected.".to_owned())
    }
    pub fn enable_workspace_commands(&self) {
        self.0.0.workspace_ready.store(true, std::sync::atomic::Ordering::Release);
    }
    pub fn workspace_commands_ready(&self) -> bool {
        self.0.0.workspace_ready.load(std::sync::atomic::Ordering::Acquire)
    }
    /// A permanently disconnected facade for explicitly enabled UI fixtures.
    /// It never resolves the user's profile or opens a backend connection.
    #[cfg(feature = "gpui-ui-fixtures")]
    pub fn disconnected_for_ui_fixture() -> Self {
        Self(DesktopClient::connected(ipc::Client::disconnected_for_ui_fixture()), Arc::new(std::sync::atomic::AtomicBool::new(false)))
    }
    pub fn open() -> Result<Self, String> {
        Self::connect()
    }
    pub fn connect() -> Result<Self, String> {
        // Client identity is fixed to the server instance. Reconnecting creates
        // a fresh capability cache; facade clones share this instance's result.
        ipc::Client::connect(&local_profile_dir()?).map(|client| Self(DesktopClient::connected(client), Arc::new(std::sync::atomic::AtomicBool::new(false))))
    }
    /// Only Absent permits the launcher to start a missing/stale backend.
    /// Permission, authentication, and live protocol failures remain visible.
    pub fn server_availability() -> Result<BackendAvailability, String> {
        let status = ipc::server_availability(&local_profile_dir()?)?;
        if sharing_desktop() && status == BackendAvailability::Absent {
            return Err("Start the local Monitter backend before opening a shared desktop.".into());
        }
        Ok(status)
    }
    pub fn server_instance_id(&self) -> &str {
        self.0.instance_id()
    }
    /// Compatibility with the old GUI cleanup call. This never stops runs.
    pub fn shutdown(&self) {
        self.0.disconnect();
    }
    pub fn invoke(&self, command: &str, args: Value) -> Result<Value, String> {
        self.0
            .call("invoke", serde_json::json!({"command":command,"args":args}))
    }
    pub fn save_project_ideas(&self, project_id: &str, ideas: Vec<crate::model::ProjectIdea>, expected_revision: u64) -> Result<u64, String> {
        self.0.call("save_project_ideas", serde_json::json!({"projectId":project_id,"ideas":ideas,"expectedRevision":expected_revision}))
    }
    pub fn read_ui_changes(&self, revision: Option<&str>) -> Result<UiDeltaResponse, String> {
        self.0
            .call("read_ui_changes", serde_json::json!({"revision":revision}))
    }
    /// Older persistent backends continue serving their legacy projection.
    /// Only their exact unknown-method response permits this compatibility path;
    /// authentication, transport and semantic errors remain visible.
    pub fn read_native_ui_changes(
        &self,
        revision: Option<&str>,
        message_task_ids: &[String],
    ) -> Result<UiDeltaResponse, String> {
        native_ui_changes_or_legacy(
            &self.1,
            || match self.0.call("read_native_ui_changes_v2", serde_json::json!({
                "revision": revision, "messageTaskIds": message_task_ids,
            })) {
                Err(error) if error == ipc::UNKNOWN_PRIVATE_NATIVE_METHOD => self.0.call("read_native_ui_changes", serde_json::json!({
                    "revision": revision, "messageTaskIds": message_task_ids,
                })),
                result => result,
            },
            || self.read_ui_changes(revision),
        )
    }
    pub fn confirm_native_command(&self, command: &str, args: &Value, before: &Value) -> Result<bool, String> {
        self.0.call("confirm_native_command", serde_json::json!({"command":command,"args":args,"before":{
            "queuedMessages": before["queuedMessages"], "recoveryStartedAt":before["recoveryStartedAt"],
        }}))
    }
    pub fn read_task_messages(
        &self,
        task_id: &str,
        before_id: Option<&str>,
        limit: Option<u32>,
    ) -> Result<TaskMessagesPage, String> {
        self.0.call(
            "read_task_messages",
            serde_json::json!({"taskId":task_id,"beforeId":before_id,"limit":limit}),
        )
    }
    pub fn read_channel_messages(
        &self,
        channel_id: &str,
        before_id: Option<&str>,
        limit: Option<u32>,
    ) -> Result<ChannelMessagesPage, String> {
        self.0.call(
            "read_channel_messages",
            serde_json::json!({"channelId":channel_id,"beforeId":before_id,"limit":limit}),
        )
    }
    pub fn publish_report_theme(&self, theme: &crate::report_styles::ReportTheme) -> Result<(), String> { self.0.call("publish_report_theme", serde_json::json!({"theme":theme})) }
    pub fn work_log_owner(&self,operation:&str,args:Value)->Result<Value,String>{self.0.call("work_log_owner",serde_json::json!({"operation":operation,"args":args}))}
    pub fn read_browser_open_requests(&self) -> Result<Vec<BrowserOpenRequest>, String> { self.0.call("read_browser_open_requests", serde_json::json!({})) }
    pub fn prepare_ssh_preview(&self, task_id: &str, host_id: &str, path: &str) -> Result<PathBuf, String> {
        let preview: crate::ssh_preview::Preview = self.0.call("read_ssh_preview",
            serde_json::json!({"taskId":task_id,"hostId":host_id,"path":path}))?;
        preview.save(&profile_dir()?, path)
    }
    pub fn ack_browser_open_request(&self, id: &str) -> Result<(), String> { self.0.call("ack_browser_open_request", serde_json::json!({"id":id})) }
    pub fn subscribe_changes(&self) -> Result<async_channel::Receiver<()>, String> {
        self.0.subscribe()
    }
    pub fn read_attachment_file(&self, source_path: &str) -> Result<ReadAttachmentFile, String> {
        self.0.call(
            "read_attachment_file",
            serde_json::json!({"sourcePath":source_path}),
        )
    }
    pub fn store_selected_attachment(
        &self,
        task_id: &str,
        expected_host_id: &str,
        expected_cwd: &str,
        file: ReadAttachmentFile,
        preview_data_url: Option<String>,
    ) -> Result<Attachment, String> {
        self.0.call("store_selected_attachment", serde_json::json!({"taskId":task_id,"expectedHostId":expected_host_id,"expectedCwd":expected_cwd,"file":file,"previewDataUrl":preview_data_url}))
    }
    pub fn store_selected_draft_attachment(
        &self,
        agent_id: &str,
        project_id: Option<&str>,
        expected_host_id: &str,
        expected_cwd: &str,
        file: ReadAttachmentFile,
        preview_data_url: Option<String>,
    ) -> Result<Attachment, String> {
        self.0.call("store_selected_draft_attachment", serde_json::json!({"agentId":agent_id,"projectId":project_id,"expectedHostId":expected_host_id,"expectedCwd":expected_cwd,"file":file,"previewDataUrl":preview_data_url}))
    }
    pub fn write_terminal_input(&self, id: &str, bytes: &[u8]) -> Result<(), String> {
        self.0.call(
            "write_terminal_input",
            serde_json::json!({"id":id,"bytes":bytes}),
        )
    }
    pub fn device_preferences_pending(&self) -> Result<Value, String> { self.0.call("device_preferences_pending", Value::Null) }
    pub fn device_preferences_claim(&self, id: &str) -> Result<bool, String> { self.0.call("device_preferences_claim", serde_json::json!({"id":id})) }
    pub fn device_preferences_complete(&self, id: &str, value: Option<Value>, error: Option<String>) -> Result<(), String> { self.0.call("device_preferences_complete", serde_json::json!({"id":id,"value":value,"error":error})) }
    pub fn load_native_preferences(&self) -> Result<NativePreferences, String> {
        self.0.call("load_native_preferences", Value::Null)
    }
    pub fn save_native_preferences(
        &self,
        expected_revision: &str,
        data: NativePreferenceData,
    ) -> Result<NativePreferences, String> {
        // The owner validates and persists these exact values without rewriting
        // them. Only its new CAS revision needs to cross the socket again.
        let args = serde_json::json!({"expectedRevision": expected_revision, "data": &data});
        match self.0.call::<NativePreferenceReceipt>("save_native_preferences_receipt", args.clone()) {
            Ok(receipt) => Ok(NativePreferences { revision: receipt.revision, data }),
            // An older owner rejects this method before executing a write.
            Err(error) if error == ipc::UNKNOWN_PRIVATE_NATIVE_METHOD =>
                self.0.call("save_native_preferences", args),
            Err(error) => Err(error),
        }
    }
    pub fn get_project_orchestrator(&self, project_id: String) -> Result<Option<ProjectOrchestrator>, String> {
        self.0.call("get_project_orchestrator", serde_json::json!({"projectId":project_id}))
    }
    pub fn configure_project_orchestrator(&self, input: ProjectOrchestratorInput) -> Result<ProjectOrchestrator, String> {
        self.0.call("configure_project_orchestrator", serde_json::json!({"input":input}))
    }
    pub fn control_project_orchestrator(&self, project_id: String, action: ProjectOrchestratorAction) -> Result<ProjectOrchestrator, String> {
        self.0.call("control_project_orchestrator", serde_json::json!({"projectId":project_id,"action":action}))
    }
    pub fn save_schedule(&self, input: ScheduleInput) -> Result<NativeScheduleMutation, String> {
        self.0
            .call("save_schedule", serde_json::json!({"input":input}))
    }
    pub fn schedule_action(
        &self,
        id: String,
        action: ScheduleAction,
    ) -> Result<NativeScheduleMutation, String> {
        self.0.call(
            "schedule_action",
            serde_json::json!({"id":id,"action":action}),
        )
    }
    pub fn sites(&self, action: crate::sites::SitesAction) -> Result<crate::sites::SitesState, String> {
        self.0.call("sites", serde_json::json!({"input":action}))
    }

    pub fn pairing_host_invoke(&self, command: &str, args: Value) -> Result<Value, String> {
        pairing_host_invoke_with(command, args, |method, args| self.0.call(method, args))
    }
    pub fn read_lan_status(&self) -> Result<NativeLanStatus, String> {
        self.0.call("read_lan_status", Value::Null)
    }
    pub fn set_lan_access_code(&self, code: String) -> Result<NativeLanStatus, String> {
        self.0.call("set_lan_access_code", serde_json::json!({"code":code}))
    }
    pub fn start_lan(&self) -> Result<NativeLanStatus, String> {
        self.0.call("start_lan", Value::Null)
    }
    pub fn stop_lan(&self) -> Result<NativeLanStatus, String> {
        self.0.call("stop_lan", Value::Null)
    }
    pub fn get_agent_extension_assignments(
        &self,
        agent_id: &str,
    ) -> Result<ExtensionAssignments, String> {
        self.0.call(
            "get_agent_extension_assignments",
            serde_json::json!({"agentId":agent_id}),
        )
    }
    pub fn set_agent_extension_assignment(
        &self,
        agent_id: &str,
        entry_id: &str,
        kind: ExtensionAssignmentKind,
        assigned: bool,
        expected_revision: &str,
    ) -> Result<ExtensionAssignments, String> {
        self.0.call("set_agent_extension_assignment", serde_json::json!({"agentId":agent_id,"entryId":entry_id,"kind":kind,"assigned":assigned,"expectedRevision":expected_revision}))
    }
}

fn arg<T: DeserializeOwned>(args: &Value, name: &str) -> Result<T, String> {
    serde_json::from_value(
        args.get(name)
            .cloned()
            .ok_or_else(|| format!("Missing {name}."))?,
    )
    .map_err(|_| format!("Invalid {name}."))
}

fn optional<T: DeserializeOwned>(args: &Value, name: &str) -> Result<Option<T>, String> {
    args.get(name)
        .filter(|v| !v.is_null())
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|_| format!("Invalid {name}."))
}

fn encode(value: impl serde::Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|error| format!("Cannot encode desktop result: {error}"))
}

fn validate_profile(dir: &std::path::Path) -> Result<(), String> {
    if dir.file_name().and_then(|v| v.to_str()) != Some(APP_ID) {
        return Err("Only the isolated GPUI profile is allowed.".into());
    }
    if let Ok(metadata) = std::fs::symlink_metadata(dir) {
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err("The experimental profile must be a directory, not a symlink.".into());
        }
    }
    // A linked database or lock would defeat the separate profile identity.
    if dir.exists() {
        for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            if entry.file_type().map_err(|e| e.to_string())?.is_symlink() {
                return Err("The experimental profile cannot contain linked live data.".into());
            }
        }
    }
    Ok(())
}

fn open_external_url(url: &str) -> Result<(), String> {
    #[cfg(feature = "tauri-app")]
    {
        tauri_plugin_opener::open_url(url, None::<&str>).map_err(|e| e.to_string())
    }
    #[cfg(not(feature = "tauri-app"))]
    {
        use std::process::{Command, Stdio};
        #[cfg(target_os = "macos")]
        let mut command = {
            let mut cmd = Command::new("open");
            cmd.arg(url);
            cmd
        };
        #[cfg(target_os = "windows")]
        let mut command = {
            let mut cmd = Command::new("cmd");
            cmd.args(["/C", "start", "", url]);
            cmd
        };
        #[cfg(all(unix, not(target_os = "macos")))]
        let mut command = {
            let mut cmd = Command::new("xdg-open");
            cmd.arg(url);
            cmd
        };
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sites_route_survives_native_workspace_save_and_reload() {
        use super::{NativePreferenceData, NativePreferenceStore};
        let dir = std::env::temp_dir().join(format!("sites-route-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let store = NativePreferenceStore::new(dir.clone());
        let mut data = NativePreferenceData::default();
        data.appearance.last_route = Some("sites".into());
        store.save("0", data).unwrap();
        let saved = NativePreferenceStore::new(dir.clone()).load().unwrap();
        assert_eq!(saved.data.appearance.last_route.as_deref(), Some("sites"));
        let mut invalid = saved.data;
        invalid.appearance.last_route = Some("sites/unknown".into());
        assert!(store.save(&saved.revision, invalid).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn external_mcp_owner_settings_control_loopback_lifecycle() {
        use super::*;
        use serde_json::json;
        use std::net::{Ipv4Addr, TcpListener, TcpStream};
        let dir = std::env::temp_dir().join(format!("mcp-owner-lifecycle-{}", uuid::Uuid::new_v4()));
        let service = Service::open(None, dir.clone()).unwrap();
        let desktop = BackendService(Arc::new(Session { lan_control: std::sync::Mutex::new(()), service }));
        let reservation = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = reservation.local_addr().unwrap().port();
        drop(reservation);
        let config = desktop.invoke("external_mcp_get_config", json!({})).unwrap();
        let enabled = desktop.invoke("external_mcp_save_settings", json!({
            "expectedRevision": config["settings"]["revision"], "patch":{"enabled":true,"port":port}
        })).unwrap();
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok());
        desktop.invoke("external_mcp_save_settings", json!({
            "expectedRevision":enabled["settings"]["revision"], "patch":{"enabled":false}
        })).unwrap();
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());
        desktop.shutdown();
        drop(desktop);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn custom_theme_store_checks_revision_and_preserves_state() {
        let dir = std::env::temp_dir().join(format!("theme-store-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = super::NativePreferenceStore::new(dir.clone());
        let before = store.load().unwrap();
        let changed = store.update_custom_themes(&before.revision, |s| s.update_active(serde_json::json!({"light":{"ui":{"paper":"#123456"}}}).as_object().unwrap())).unwrap();
        assert_eq!(changed.data.appearance.border_opacity, before.data.appearance.border_opacity);
        assert!(store.update_custom_themes(&before.revision, |s| {s.disable(); Ok(())}).is_err());
        assert!(store.update_custom_themes(&changed.revision, |s| {s.active.as_mut().unwrap().light.ui.paper = "invalid".into(); Ok(())}).is_err());
        let read = store.load().unwrap();
        assert_eq!(read.revision, changed.revision);
        assert_eq!(read.data.appearance.custom_themes, changed.data.appearance.custom_themes);
        let _ = std::fs::remove_dir_all(dir);
    }
    use super::*;
    use serde_json::json;

    #[test]
    fn native_projection_falls_back_only_for_exact_legacy_unknown_method() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let unavailable = AtomicBool::new(false);
        let legacy = || Ok(UiDeltaResponse { mcp_presence: Default::default(), revision: "legacy:1".into(), snapshot: None, delta: None });
        let fallback = native_ui_changes_or_legacy(&unavailable, || Err(ipc::UNKNOWN_PRIVATE_NATIVE_METHOD.into()), legacy).unwrap();
        assert_eq!(fallback.revision, "legacy:1");
        assert!(unavailable.load(Ordering::Acquire));
        assert_eq!(native_ui_changes_or_legacy(&unavailable, || panic!("cached legacy instance must not probe again"), legacy).unwrap().revision, "legacy:1");
        for error in [
            "Private IPC authentication failed.",
            "Private IPC connection lost; delivery may be ambiguous.",
            "Invalid native UI change arguments.",
            "Unknown private native method.",
        ] {
            let available = AtomicBool::new(false);
            let result = native_ui_changes_or_legacy(&available, || Err(error.into()), || panic!("must not fall back"));
            assert_eq!(result.unwrap_err(), error);
            assert!(!available.load(Ordering::Acquire));
        }
        let fresh_instance = AtomicBool::new(false);
        let current = UiDeltaResponse { mcp_presence: Default::default(), revision: "native:2".into(), snapshot: None, delta: None };
        assert_eq!(native_ui_changes_or_legacy(&fresh_instance, || Ok(current), || panic!("must not fall back")).unwrap().revision, "native:2");
        assert!(!fresh_instance.load(Ordering::Acquire));
        assert_eq!(native_ui_changes_or_legacy(&fresh_instance, || Err(ipc::UNKNOWN_PRIVATE_NATIVE_METHOD.into()), || Err("legacy read failed".into())).unwrap_err(), "legacy read failed");
        assert!(fresh_instance.load(Ordering::Acquire));
    }

    #[test]
    fn lan_assets_require_isolated_profile_and_real_entry_file() {
        let root = std::env::temp_dir().join(format!("gpui-lan-assets-{}", uuid::Uuid::new_v4()));
        let profile = root.join(APP_ID);
        std::fs::create_dir_all(&profile).unwrap();
        assert!(lan_asset_roots(&profile, &root.join("binary")).is_err());
        let assets = profile.join("lan-web");
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(assets.join("index.html"), "fixture").unwrap();
        assert_eq!(
            lan_asset_roots(&profile, &root.join("binary")).unwrap(),
            vec![assets]
        );
        assert!(lan_asset_roots(&root.join("com.monitter.desktop"), &root.join("binary")).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn lan_assets_use_profile_before_packaged_resources_without_source_fallback() {
        let root = std::env::temp_dir().join(format!("gpui-lan-bundle-{}", uuid::Uuid::new_v4()));
        let profile = root.join(APP_ID);
        let live = profile.join("lan-web");
        let bundle = root.join("Monitter GPUI.app/Contents/Resources/lan-web");
        for assets in [&live, &bundle] {
            std::fs::create_dir_all(assets).unwrap();
            std::fs::write(assets.join("index.html"), "fixture").unwrap();
        }
        let executable = root.join("Monitter GPUI.app/Contents/MacOS/monitter-gpui-desktop");
        assert_eq!(
            lan_asset_roots(&profile, &executable).unwrap(),
            vec![live, bundle]
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn lan_assets_reject_symlinked_profile_assets_and_entry_page() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("gpui-lan-links-{}", uuid::Uuid::new_v4()));
        let profile = root.join(APP_ID);
        let outside = root.join("outside");
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("index.html"), "fixture").unwrap();
        symlink(&outside, profile.join("lan-web")).unwrap();
        assert!(lan_asset_roots(&profile, &root.join("binary")).is_err());
        std::fs::remove_file(profile.join("lan-web")).unwrap();
        std::fs::create_dir(profile.join("lan-web")).unwrap();
        symlink(
            outside.join("index.html"),
            profile.join("lan-web/index.html"),
        )
        .unwrap();
        assert!(lan_asset_roots(&profile, &root.join("binary")).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn native_ideas_save_ack_does_not_serialize_workspace_history() {
        let dir = std::env::temp_dir().join(format!("gpui-ideas-ack-{}", uuid::Uuid::new_v4()));
        let service = Service::open(None, dir.clone()).unwrap();
        service.mutate(None, |snapshot| {
            let mut project = snapshot.projects.first().cloned().unwrap_or_else(|| serde_json::from_value(json!({
                "id":"native-ideas", "name":"Ideas", "description":"", "icon":"folder", "color":"#123456", "workspaces":[]
            })).unwrap());
            project.id = "native-ideas".into(); project.ideas.clear(); project.ideas_revision = 0;
            snapshot.projects.push(project);
            snapshot.messages.push(serde_json::from_value(json!({"id":"large-history", "taskId":"history", "role":"assistant", "text":"x".repeat(33 * 1024 * 1024), "createdAt":1})).unwrap());
            Ok(())
        }).unwrap();
        let desktop = BackendService(Arc::new(Session {
            lan_control: std::sync::Mutex::new(()), service,
        }));
        let args = json!({"projectId":"native-ideas", "ideas":[{"id":"one", "title":"Manual capture", "markdown":"", "createdAt":0, "updatedAt":0}], "expectedRevision":0});
        // Exercise the exact private dispatcher used by the retained Ideas pane.
        let ack = ipc::dispatch(&desktop, "save_project_ideas", args.clone()).unwrap();
        assert_eq!(ack, json!(1));
        assert!(serde_json::to_vec(&ack).unwrap().len() < 32);
        assert!(ipc::dispatch(&desktop, "save_project_ideas", args).unwrap_err().contains("changed elsewhere"));
        let saved = desktop.0.service.snapshot().unwrap();
        let project = saved.projects.iter().find(|p| p.id == "native-ideas").unwrap();
        assert_eq!(project.ideas.len(), 1);
        assert_eq!(project.ideas[0].author_kind, "person");
        assert_eq!(project.ideas_revision, 1);
        assert!(saved.messages.iter().any(|m| m.id == "large-history" && m.text.len() > 32 * 1024 * 1024));
        drop(saved); desktop.shutdown(); drop(desktop);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn codex_observation_native_dispatch_is_owner_local_and_paginated() {
        let dir = std::env::temp_dir().join(format!("gpui-capture-dispatch-{}", uuid::Uuid::new_v4()));
        let service = Service::open(None, dir.clone()).unwrap();
        let desktop = BackendService(Arc::new(Session {
            lan_control: std::sync::Mutex::new(()), service,
        }));
        let snapshot = desktop.invoke("get_ui_snapshot", json!({})).unwrap();
        let created = desktop.invoke("create_task", json!({"input":{
            "agentId":snapshot["snapshot"]["agents"][0]["id"], "title":"Capture dispatcher fixture"
        }})).unwrap();
        let task_id = created["id"].as_str().unwrap();
        desktop.0.service.mutate_data(None, |data| {
            for (event_id, kind) in [("native-fact", "codexObservation"), ("ordinary-log", "log")] {
                data.snapshot.events.push(Arc::new(crate::model::RunEvent {
                    id: event_id.into(), task_id: task_id.into(), kind: kind.into(), title: "fixture".into(),
                    detail: "{}".into(), created_at: crate::model::now(),
                }));
            }
            Ok(())
        }).unwrap();
        let page = ipc::dispatch(&desktop, "invoke", json!({"command":"get_task_captured_events", "args":{"taskId":task_id,"limit":1}})).unwrap();
        assert_eq!(page["events"].as_array().unwrap().len(), 1);
        assert_eq!(page["events"][0]["id"], "native-fact");
        assert!(page["nextBefore"].is_null());
        let caps = desktop.invoke("get_command_capabilities", json!({})).unwrap();
        assert!(caps["commands"].as_array().unwrap().iter().any(|command| command == "get_task_captured_events"));
        let error = desktop.0.service.lan_invoke("get_task_captured_events", json!({"taskId":task_id})).unwrap_err();
        assert!(error.contains("not available"), "capture read escaped into LAN: {error}");
        assert!(desktop.invoke("get_task_captured_events", json!({"taskId":"missing"})).is_err());
        desktop.shutdown();
        drop(desktop);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn headless_service_uses_real_state_and_revision_contract() {
        let dir = std::env::temp_dir().join(format!("gpui-service-test-{}", uuid::Uuid::new_v4()));
        let service = Service::open(None, dir.clone()).unwrap();
        let desktop = BackendService(Arc::new(Session {
            lan_control: std::sync::Mutex::new(()),
            service,
        }));
        let attachment = dir.join("selected.txt");
        std::fs::write(&attachment, b"selected fixture").unwrap();
        let selected = desktop
            .read_attachment_file(attachment.to_str().unwrap())
            .unwrap();
        assert_eq!(selected.filename, "selected.txt");
        assert_eq!(selected.data_base64, "c2VsZWN0ZWQgZml4dHVyZQ==");
        assert!(desktop.read_attachment_file(dir.to_str().unwrap()).is_err());
        let changes = desktop.subscribe_changes().unwrap();
        assert!(changes.try_recv().is_err());
        let first = desktop.invoke("get_ui_snapshot", json!({})).unwrap();
        let typed_first = desktop.read_ui_changes(None).unwrap();
        assert_eq!(typed_first.revision, first["revision"].as_str().unwrap());
        assert!(typed_first.snapshot.is_some());
        let typed_unchanged = desktop
            .read_ui_changes(Some(&typed_first.revision))
            .unwrap();
        assert!(typed_unchanged.snapshot.is_none() && typed_unchanged.delta.is_none());
        let agent_id = first["snapshot"]["agents"][0]["id"].clone();
        let unchanged = desktop
            .invoke("get_ui_snapshot", json!({"revision": first["revision"]}))
            .unwrap();
        assert!(unchanged["snapshot"].is_null());
        let created = desktop
            .invoke(
                "create_task",
                json!({"input": {
                    "agentId": agent_id, "title": "Isolated service test"
                }}),
            )
            .unwrap();
        let next = desktop
            .invoke("get_ui_snapshot", json!({"revision": first["revision"]}))
            .unwrap();
        let rejected = desktop
            .store_selected_attachment(
                created["id"].as_str().unwrap(),
                "stale-host-id",
                "/stale-workspace",
                selected,
                None,
            )
            .unwrap_err();
        assert!(rejected.contains("attachment destination changed"));
        assert_ne!(first["revision"], next["revision"]);
        assert!(changes.try_recv().is_ok());
        assert!(changes.try_recv().is_err());
        assert!(
            next["snapshot"]["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .any(|task| task["id"] == created["id"])
        );
        // Creating a task may insert its system instructions, but never starts
        // a model turn. The history endpoint must expose the same stored data.
        let page = desktop
            .invoke(
                "get_task_messages",
                json!({"taskId": created["id"], "limit":100}),
            )
            .unwrap();
        let task_messages: Vec<_> = next["snapshot"]["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|message| message["taskId"] == created["id"])
            .cloned()
            .collect();
        assert_eq!(page["messages"], json!(task_messages));
        let typed_page = desktop
            .read_task_messages(created["id"].as_str().unwrap(), None, Some(100))
            .unwrap();
        assert_eq!(json!(typed_page.messages), page["messages"]);
        assert_eq!(typed_page.revision, page["revision"].as_str().unwrap());
        assert!(
            desktop
                .read_task_messages("missing-task", None, None)
                .is_err()
        );
        assert!(
            desktop
                .read_channel_messages("missing-channel", None, None)
                .is_err()
        );
        assert!(
            task_messages
                .iter()
                .all(|message| message["role"] == "system")
        );
        let capabilities = desktop
            .invoke("get_command_capabilities", json!({}))
            .unwrap();
        let commands = capabilities["commands"].as_array().unwrap();
        assert!(commands.iter().any(|command| command == "save_settings"));
        for command in ["read_admin_activity", "summarize_notification", "summarize_archived_task", "summarize_orchestrator_cycle", "get_extension_config", "save_extension_config", "list_environment_secrets", "set_environment_secret", "delete_environment_secret"] {
            assert!(commands.iter().any(|value| value == command), "owner capability missing: {command}");
            let error = desktop.0.service.lan_invoke(command, json!({})).unwrap_err();
            assert!(error.contains("not available"), "owner settings escaped into LAN: {command}: {error}");
        }
        for command in crate::external_mcp_owner::COMMANDS.iter().copied().chain(["external_mcp_read_audit", "external_mcp_relay_command", crate::external_mcp_interactions::OWNER_COMMAND, crate::external_mcp_interactions::OWNER_REVIEW_COMMAND]) {
            assert!(commands.iter().any(|value| value == command), "owner capability missing: {command}");
            assert!(desktop.0.service.lan_invoke(command, json!({})).is_err(), "owner command escaped into LAN: {command}");
        }
        assert!(!commands.iter().any(|command| command == "browser_open"));
        assert!(desktop.invoke("browser_open", json!({})).is_err());
        let settings = next["snapshot"]["settings"].clone();
        desktop
            .invoke("save_settings", json!({"settings": settings}))
            .unwrap();
        // Deletion/settings used to require a Tauri AppHandle. Exercise them
        // with real isolated storage but never start a harness or touch mail.
        assert!(
            desktop
                .invoke("delete_task", json!({"id":created["id"]}))
                .is_err()
        );
        desktop
            .invoke(
                "set_task_archived",
                json!({"taskId":created["id"],"archived":true}),
            )
            .unwrap();
        desktop
            .invoke("delete_task", json!({"id":created["id"]}))
            .unwrap();
        // Archive and deletion arrive as one wake; a fresh snapshot contains
        // both changes. Slow native consumers cannot accumulate an event backlog.
        assert!(changes.try_recv().is_ok());
        assert!(changes.try_recv().is_err());
        desktop.shutdown();
        assert!(
            desktop
                .read_attachment_file(attachment.to_str().unwrap())
                .is_err()
        );
        assert!(desktop.invoke("get_snapshot", json!({})).is_err());
        assert!(desktop.read_ui_changes(None).is_err());
        assert!(
            desktop
                .read_task_messages("missing-task", None, None)
                .is_err()
        );
        drop(desktop);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[cfg(unix)]
    #[test]
    fn native_preferences_are_private_bounded_and_revision_guarded() {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("gpui-preference-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let store = NativePreferenceStore::new(dir.clone());
        let empty = store.load().unwrap();
        assert_eq!(empty.revision, "0");
        let mut data = NativePreferenceData::default();
        data.appearance.sidebar_width = Some(252.0);
        data.drafts.insert(
            uuid::Uuid::new_v4().to_string(),
            "unsent composer draft".into(),
        );
        let pane_id = uuid::Uuid::new_v4().to_string();
        let pane_state = NativeChatPanePreferences {
            visible: false,
            tab: NativeDetailTab::Approvals,
            width: 416.0,
        };
        data.chat_panes.insert(pane_id.clone(), pane_state.clone());
        let attachment_task = uuid::Uuid::new_v4().to_string();
        let attachment_draft = NativeAttachmentDraft {
            host_id: uuid::Uuid::new_v4().to_string(),
            cwd: "/work/project".into(),
            attachments: vec![NativeAttachmentRef {
                id: uuid::Uuid::new_v4().to_string(),
                name: "notes.txt".into(),
                mime_type: "text/plain".into(),
                size: 128,
            }],
        };
        data.attachment_drafts
            .insert(attachment_task.clone(), attachment_draft.clone());
        let saved = store.save("0", data.clone()).unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded.revision, saved.revision);
        assert_eq!(loaded.data.chat_panes.get(&pane_id), Some(&pane_state));
        assert_eq!(
            loaded.data.attachment_drafts.get(&attachment_task),
            Some(&attachment_draft)
        );
        assert_eq!(loaded.data.drafts, data.drafts);
        assert!(store.save("0", data.clone()).is_err());
        assert_eq!(
            std::fs::metadata(dir.join(NATIVE_PREFERENCES_FILE))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert_eq!(
            std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        data.drafts
            .insert(uuid::Uuid::new_v4().to_string(), "x".repeat(32 * 1024 + 1));
        assert!(store.save(&saved.revision, data).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn native_appearance_defaults_and_bounds_are_backward_compatible() {
        let legacy: NativeAppearance = serde_json::from_value(json!({
            "sidebarWidth": 252.0,
            "warmPaper": true,
            "lastRoute": "chats"
        }))
        .unwrap();
        assert_eq!(legacy.light_palette, "monitter");
        assert_eq!(legacy.dark_palette, "monitter");
        assert_eq!(legacy.custom_accent, None);
        assert_eq!(legacy.contrast, 0);
        assert_eq!(legacy.surface_tint, 5);
        assert_eq!(legacy.border_opacity, 100);
        assert_eq!(legacy.interface_scale, 125);
        assert_eq!(legacy.tile_theme, NativeTileTheme::Monitter);
        validate_native_data(&NativePreferenceData::default()).unwrap();

        let mut data = NativePreferenceData::default();
        data.appearance.light_palette = "unknown".into();
        assert!(validate_native_data(&data).is_err());
        data.appearance.light_palette = "monitter".into();
        data.appearance.contrast = 101;
        assert!(validate_native_data(&data).is_err());
        data.appearance.contrast = 0;
        data.appearance.surface_tint = 51;
        assert!(validate_native_data(&data).is_err());
        data.appearance.surface_tint = 5;
        data.appearance.interface_scale = 126;
        assert!(validate_native_data(&data).is_err());
        data.appearance.interface_scale = 125;
        data.appearance.custom_accent = Some("blue".into());
        assert!(validate_native_data(&data).is_err());
    }
    #[test]
    fn native_tile_theme_is_strict_and_round_trips() {
        for (theme, value) in [
            (NativeTileTheme::Monitter, "monitter"),
            (NativeTileTheme::Tern, "tern"),
        ] {
            let mut data = NativePreferenceData::default();
            data.appearance.tile_theme = theme;
            validate_native_data(&data).unwrap();
            let serialized = serde_json::to_value(&data).unwrap();
            if theme == NativeTileTheme::Monitter {
                assert!(serialized["appearance"].get("tileTheme").is_none(), "Default appearance must remain compatible with older backends");
            } else { assert_eq!(serialized["appearance"]["tileTheme"], value); }
            let restored: NativePreferenceData = serde_json::from_value(serialized).unwrap();
            assert_eq!(restored.appearance.tile_theme, theme);
        }
        assert!(serde_json::from_value::<NativeAppearance>(json!({"tileTheme": "unknown"})).is_err());
        assert!(serde_json::from_value::<NativeAppearance>(json!({"tileTheme": "Tern"})).is_err());
    }
    #[test]
    fn native_activity_grouping_is_strict_backward_compatible_and_round_trips() {
        let legacy: NativePreferenceData = serde_json::from_value(json!({})).unwrap();
        assert_eq!(legacy.activity_grouping, NativeActivityGrouping::Project);
        assert!(
            serde_json::to_value(&legacy)
                .unwrap()
                .get("activityGrouping")
                .is_none(),
            "the default remains omitted for older preference readers"
        );

        let mut data = NativePreferenceData::default();
        data.activity_grouping = NativeActivityGrouping::Workspace;
        let serialized = serde_json::to_value(&data).unwrap();
        assert_eq!(serialized["activityGrouping"], "workspace");
        let restored: NativePreferenceData = serde_json::from_value(serialized).unwrap();
        assert_eq!(restored.activity_grouping, NativeActivityGrouping::Workspace);
        assert!(serde_json::from_value::<NativePreferenceData>(json!({
            "activityGrouping": "repository"
        }))
        .is_err());
    }
    #[test]
    fn native_browser_metadata_is_optional_strict_and_bounded() {
        let legacy: NativePreferenceData = serde_json::from_value(json!({})).unwrap();
        assert_eq!(legacy.browser_metadata, None);
        let serialized = serde_json::to_value(&legacy).unwrap();
        assert!(serialized.get("browserMetadata").is_none());
        validate_native_data(&legacy).unwrap();

        let metadata = NativeBrowserMetadata {
            tabs: vec![NativeBrowserTab {
                id: 1,
                requested_url: "https://example.com/start".into(),
                actual_url: Some("https://example.com/page".into()),
                title: "Example".into(),
            }],
            selected_id: Some(1),
        };
        let mut data = NativePreferenceData::default();
        data.browser_metadata = Some(metadata.clone());
        validate_native_data(&data).unwrap();
        let encoded = serde_json::to_value(&data).unwrap();
        assert_eq!(
            encoded["browserMetadata"]["tabs"][0]["requestedUrl"],
            "https://example.com/start"
        );
        assert_eq!(
            serde_json::from_value::<NativePreferenceData>(encoded)
                .unwrap()
                .browser_metadata,
            Some(metadata)
        );

        let empty_metadata = NativeBrowserMetadata::default();
        data.browser_metadata = Some(empty_metadata);
        validate_native_data(&data).unwrap();
        assert!(
            serde_json::from_value::<NativeBrowserMetadata>(json!({
                "tabs": [], "selectedId": null, "cookies": []
            }))
            .is_err()
        );
        assert!(
            serde_json::from_value::<NativeBrowserTab>(json!({
                "id": 1,
                "requestedUrl": "about:blank",
                "actualUrl": null,
                "title": "",
                "body": "must not persist"
            }))
            .is_err()
        );
    }

    #[test]
    fn native_browser_metadata_rejects_invalid_ids_selection_urls_and_bounds() {
        let tab = |id, requested_url: String, actual_url: Option<String>, title: String| {
            NativeBrowserTab {
                id,
                requested_url,
                actual_url,
                title,
            }
        };
        let valid = || NativeBrowserMetadata {
            tabs: vec![tab(1, "about:blank".into(), None, "".into())],
            selected_id: Some(1),
        };
        let mut data = NativePreferenceData::default();
        let mut metadata = valid();
        metadata.tabs[0].id = 0;
        data.browser_metadata = Some(metadata);
        assert!(validate_native_data(&data).is_err());

        let mut metadata = valid();
        let duplicate = metadata.tabs[0].clone();
        metadata.tabs.push(duplicate);
        data.browser_metadata = Some(metadata);
        assert!(validate_native_data(&data).is_err());

        let mut metadata = valid();
        metadata.selected_id = None;
        data.browser_metadata = Some(metadata);
        assert!(validate_native_data(&data).is_err());

        let mut metadata = valid();
        metadata.selected_id = Some(2);
        data.browser_metadata = Some(metadata);
        assert!(validate_native_data(&data).is_err());

        let mut metadata = NativeBrowserMetadata::default();
        metadata.selected_id = Some(1);
        data.browser_metadata = Some(metadata);
        assert!(validate_native_data(&data).is_err());

        for url in [
            "javascript:alert(1)".to_owned(),
            "about:blank#fragment".to_owned(),
            "https://user:secret@example.com/".to_owned(),
            format!(
                "https://example.com/{}",
                "x".repeat(MAX_NATIVE_BROWSER_URL_BYTES)
            ),
        ] {
            let mut metadata = valid();
            metadata.tabs[0].requested_url = url;
            data.browser_metadata = Some(metadata);
            assert!(validate_native_data(&data).is_err());
        }

        let mut metadata = valid();
        metadata.tabs[0].actual_url = Some("http://user@example.com".into());
        data.browser_metadata = Some(metadata);
        assert!(validate_native_data(&data).is_err());

        let mut metadata = valid();
        metadata.tabs[0].title = "x".repeat(MAX_NATIVE_BROWSER_TITLE_BYTES + 1);
        data.browser_metadata = Some(metadata);
        assert!(validate_native_data(&data).is_err());

        let mut metadata = valid();
        metadata.tabs[0].title = "bad\ntitle".into();
        data.browser_metadata = Some(metadata);
        assert!(validate_native_data(&data).is_err());

        let mut metadata = NativeBrowserMetadata {
            tabs: (1..=MAX_NATIVE_BROWSER_TABS as u64 + 1)
                .map(|id| tab(id, "about:blank".into(), None, String::new()))
                .collect(),
            selected_id: Some(1),
        };
        data.browser_metadata = Some(metadata.clone());
        assert!(validate_native_data(&data).is_err());
        metadata.tabs.truncate(MAX_NATIVE_BROWSER_TABS);
        metadata.selected_id = Some(1);
        data.browser_metadata = Some(metadata);
        validate_native_data(&data).unwrap();

        let url_prefix = "https://example.com/";
        let url = format!(
            "{url_prefix}{}",
            "x".repeat(MAX_NATIVE_BROWSER_URL_BYTES - url_prefix.len())
        );
        let metadata = NativeBrowserMetadata {
            tabs: (1..=33)
                .map(|id| tab(id, url.clone(), None, String::new()))
                .collect(),
            selected_id: Some(1),
        };
        data.browser_metadata = Some(metadata);
        assert!(validate_native_data(&data).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn native_browser_metadata_round_trips_through_cas_preferences() {
        let dir = std::env::temp_dir().join(format!(
            "gpui-browser-preference-test-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir(&dir).unwrap();
        let store = NativePreferenceStore::new(dir.clone());
        let mut data = NativePreferenceData::default();
        let metadata = NativeBrowserMetadata {
            tabs: vec![
                NativeBrowserTab {
                    id: 4,
                    requested_url: "https://example.com/requested".into(),
                    actual_url: Some("https://example.com/actual".into()),
                    title: "Example page".into(),
                },
                NativeBrowserTab {
                    id: 7,
                    requested_url: "about:blank".into(),
                    actual_url: None,
                    title: String::new(),
                },
            ],
            selected_id: Some(7),
        };
        data.browser_metadata = Some(metadata.clone());
        let saved = store.save("0", data).unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded.revision, saved.revision);
        assert_eq!(loaded.data.browser_metadata, Some(metadata));
        assert!(store.save("0", loaded.data).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn native_workspaces_are_bounded_and_legacy_compatible() {
        let legacy: NativePreferenceData = serde_json::from_value(json!({})).unwrap();
        assert!(legacy.workspaces.is_none());
        assert!(serde_json::to_value(&legacy).unwrap().get("workspaces").is_none());
        let id = uuid::Uuid::new_v4().to_string();
        let workspace = NativeWorkspace {
            id: id.clone(), name: "Development".into(), color: "#Aabb09".into(),
            icon: "code".into(),
            url: None, layout: Some(json!({"version":1,"center":{"panel_name":"MonitterNativePane","children":[],"info":{"panel":{"id":"chat:main"}}}})),
        };
        let mut data = NativePreferenceData::default();
        data.workspaces = Some(NativeWorkspaceSet { active_id: id, items: vec![workspace] });
        validate_native_data(&data).unwrap();
        let encoded = serde_json::to_value(&data).unwrap();
        assert!(encoded["workspaces"]["activeId"].is_string());
        let decoded: NativePreferenceData = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded.workspaces, data.workspaces);
        for mutation in 0..9 {
            let mut invalid = data.clone();
            let set = invalid.workspaces.as_mut().unwrap();
            match mutation {
                0 => set.active_id = uuid::Uuid::new_v4().to_string(),
                1 => set.items.push(set.items[0].clone()),
                2 => set.items[0].color = "#GG0000".into(),
                3 => set.items[0].icon = "unknown".into(),
                4 => set.items[0].layout = Some(json!({"version": 99})),
                5 => set.items[0].name = " ".into(),
                6 => set.items[0].name = "x".repeat(81),
                7 => set.items[0].id = "bad-id".into(),
                _ => set.items = (0..25).map(|_| {
                    let mut item = set.items[0].clone();
                    item.id = uuid::Uuid::new_v4().to_string(); item
                }).collect(),
            }
            assert!(validate_native_data(&invalid).is_err(), "mutation {mutation}");
        }
    }
    #[test]
    fn native_chat_pane_preferences_are_bounded_and_legacy_compatible() {
        let legacy: NativePreferenceData = serde_json::from_value(json!({})).unwrap();
        assert!(legacy.chat_panes.is_empty());
        assert!(
            serde_json::to_value(&legacy)
                .unwrap()
                .get("chatPanes")
                .is_none()
        );

        let task_id = uuid::Uuid::new_v4().to_string();
        let mut data = NativePreferenceData::default();
        data.chat_panes.insert(
            task_id.clone(),
            NativeChatPanePreferences {
                visible: true,
                tab: NativeDetailTab::Subagents,
                width: 420.5,
            },
        );
        validate_native_data(&data).unwrap();
        let encoded = serde_json::to_value(&data).unwrap();
        assert_eq!(encoded["chatPanes"][&task_id]["tab"], "subagents");
        assert_eq!(
            serde_json::from_value::<NativePreferenceData>(encoded)
                .unwrap()
                .chat_panes[&task_id]
                .tab,
            NativeDetailTab::Subagents
        );

        let mut invalid_id = NativePreferenceData::default();
        invalid_id.chat_panes.insert(
            "not-a-uuid".into(),
            NativeChatPanePreferences {
                visible: false,
                tab: NativeDetailTab::Details,
                width: 300.0,
            },
        );
        assert!(validate_native_data(&invalid_id).is_err());

        for width in [f32::NAN, f32::INFINITY, 259.99, 1600.01] {
            let mut invalid_width = NativePreferenceData::default();
            invalid_width.chat_panes.insert(
                uuid::Uuid::new_v4().to_string(),
                NativeChatPanePreferences {
                    visible: true,
                    tab: NativeDetailTab::Timeline,
                    width,
                },
            );
            assert!(validate_native_data(&invalid_width).is_err());
        }

        assert!(
            serde_json::from_value::<NativeChatPanePreferences>(json!({
                "visible": true, "tab": "timeline", "width": 360.0, "extra": 1
            }))
            .is_err()
        );
        assert!(
            serde_json::from_value::<NativeChatPanePreferences>(json!({
                "visible": true, "tab": "Timeline", "width": 360.0
            }))
            .is_err()
        );

        let mut too_many = NativePreferenceData::default();
        for _ in 0..513 {
            too_many.chat_panes.insert(
                uuid::Uuid::new_v4().to_string(),
                NativeChatPanePreferences {
                    visible: true,
                    tab: NativeDetailTab::Approvals,
                    width: 360.0,
                },
            );
        }
        assert!(validate_native_data(&too_many).is_err());
    }
    #[test]
    fn native_attachment_drafts_are_scoped_bounded_and_legacy_compatible() {
        let legacy: NativePreferenceData = serde_json::from_value(json!({})).unwrap();
        assert!(legacy.attachment_drafts.is_empty());
        assert!(
            serde_json::to_value(&legacy)
                .unwrap()
                .get("attachmentDrafts")
                .is_none()
        );

        let task_id = uuid::Uuid::new_v4().to_string();
        let host_id = uuid::Uuid::new_v4().to_string();
        let attachment = NativeAttachmentDraft {
            host_id: host_id.clone(),
            cwd: "/work/project".into(),
            attachments: vec![NativeAttachmentRef {
                id: uuid::Uuid::new_v4().to_string(),
                name: "report.pdf".into(),
                mime_type: "application/pdf".into(),
                size: crate::attachments::MAX_BYTES as u64,
            }],
        };
        let mut data = NativePreferenceData::default();
        data.attachment_drafts
            .insert(task_id.clone(), attachment.clone());
        validate_native_data(&data).unwrap();
        let encoded = serde_json::to_value(&data).unwrap();
        assert_eq!(encoded["attachmentDrafts"][&task_id]["hostId"], host_id);
        assert!(
            encoded["attachmentDrafts"][&task_id]["attachments"][0]
                .get("path")
                .is_none()
        );
        assert_eq!(
            serde_json::from_value::<NativePreferenceData>(encoded)
                .unwrap()
                .attachment_drafts[&task_id],
            attachment
        );
        assert!(
            serde_json::from_value::<NativeAttachmentRef>(json!({
                "id": uuid::Uuid::new_v4().to_string(),
                "name": "report.pdf",
                "mimeType": "application/pdf",
                "size": 1,
                "path": "/must/not/persist"
            }))
            .is_err()
        );

        let mut invalid = NativePreferenceData::default();
        invalid
            .attachment_drafts
            .insert("not-a-task-uuid".into(), attachment.clone());
        assert!(validate_native_data(&invalid).is_err());

        let mut invalid = NativePreferenceData::default();
        let mut wrong_host = attachment.clone();
        wrong_host.host_id = "not-a-host-uuid".into();
        invalid
            .attachment_drafts
            .insert(task_id.clone(), wrong_host);
        assert!(validate_native_data(&invalid).is_err());

        let mut invalid = NativePreferenceData::default();
        let mut duplicate = attachment.clone();
        duplicate.attachments.push(duplicate.attachments[0].clone());
        invalid.attachment_drafts.insert(task_id.clone(), duplicate);
        assert!(validate_native_data(&invalid).is_err());

        let mut invalid = NativePreferenceData::default();
        invalid
            .attachment_drafts
            .insert(task_id.clone(), attachment.clone());
        let other_task = uuid::Uuid::new_v4().to_string();
        invalid
            .attachment_drafts
            .insert(other_task, attachment.clone());
        assert!(validate_native_data(&invalid).is_err());

        let mut invalid = NativePreferenceData::default();
        let mut too_large = attachment;
        too_large.attachments[0].size += 1;
        invalid.attachment_drafts.insert(task_id, too_large);
        assert!(validate_native_data(&invalid).is_err());
    }
    #[test]
    fn native_layout_cannot_smuggle_private_configuration() {
        let mut data = NativePreferenceData::default();
        data.layout = Some(
            json!({"version":1,"center":{"panel_name":"MonitterNativePane","children":[],"info":{"panel":{"id":"browser","headers":{"Authorization":"never persist"}}}}}),
        );
        assert!(validate_native_data(&data).is_err());
        data.layout = Some(
            json!({"version":1,"center":{"panel_name":"StackPanel","children":[],"info":{"stack":{"sizes":[],"axis":0,"mailBody":"never persist"}}}}),
        );
        assert!(validate_native_data(&data).is_err());
        data.layout = Some(
            json!({"version":1,"center":{"panel_name":"StackPanel","children":[{"panel_name":"TabPanel","children":[{"panel_name":"MonitterNativePane","children":[],"info":{"panel":{"id":"chat:main"}}}],"info":{"tabs":{"active_index":0}}}],"info":{"stack":{"sizes":[252.0],"axis":0}}}}),
        );
        assert!(validate_native_data(&data).is_ok());
    }
    #[cfg(unix)]
    #[test]
    fn native_preferences_reject_links_without_touching_target() {
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!(
            "gpui-preference-link-test-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir(&dir).unwrap();
        let target = dir.join("target");
        std::fs::write(&target, b"preserve").unwrap();
        symlink(&target, dir.join(NATIVE_PREFERENCES_FILE)).unwrap();
        let store = NativePreferenceStore::new(dir.clone());
        assert!(store.load().is_err());
        assert!(store.save("0", NativePreferenceData::default()).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"preserve");
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn rejects_production_profile() {
        assert!(validate_profile(std::path::Path::new("/tmp/com.monitter.desktop")).is_err());
    }
    #[cfg(unix)]
    #[test]
    fn rejects_linked_profile() {
        let temp = std::env::temp_dir().join(format!("gpui-profile-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp).unwrap();
        let profile = temp.join(APP_ID);
        std::os::unix::fs::symlink(&temp, &profile).unwrap();
        assert!(validate_profile(&profile).is_err());
        std::fs::remove_file(profile).unwrap();
        std::fs::remove_dir(temp).unwrap();
    }
}

#[cfg(test)]
mod workspace_metadata_tests {
    use super::*;
    #[test]
    fn workspace_url_is_optional_and_restricted_to_safe_web_targets() {
        let old = serde_json::json!({"id":"a", "name":"Project", "color":"#38BFD2", "icon":"folder", "layout":null});
        let mut item: NativeWorkspace = serde_json::from_value(old).unwrap();
        assert_eq!(item.url, None);
        assert!(serde_json::to_value(&item).unwrap().get("url").is_none());
        item.url = Some("https://example.com/project".into());
        assert_eq!(serde_json::from_value::<NativeWorkspace>(serde_json::to_value(&item).unwrap()).unwrap(), item);
        assert!(validate_native_workspace_url("http://localhost:8080/project").is_ok());
        for url in ["", "about:blank", "file:///tmp/index.html", "https://user@example.com", "https://example.com/\n", "javascript:alert(1)"] {
            assert!(validate_native_workspace_url(url).is_err(), "{url}");
        }
    }
    #[test]
    fn workspace_icons_use_known_catalogue_keys_only() {
        for icon in ["folder", "sparkles", "lucide:rocket", "lucide:activity"] { assert!(valid_native_workspace_icon(icon), "{icon}"); }
        for icon in ["lucide:../etc/passwd", "icons/rocket.svg", "lucide:unknown-icon-name", "https://example.com/icon.svg"] { assert!(!valid_native_workspace_icon(icon), "{icon}"); }
    }
}
