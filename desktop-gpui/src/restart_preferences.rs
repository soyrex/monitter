//! Reconcile concurrent GUI writers only during a coordinated close.
use monitter_gpui_desktop::workspace_store;
use monitter_lib::experimental_desktop::{DesktopService, NativePreferenceData, NativePreferences, NativeWorkspaceSet};

pub fn stale(error: &str) -> bool {
    error.starts_with("Workspaces changed in another window.")
        || error.starts_with("Native preferences changed;")
}

/// Keep the winning layouts current. Preserve divergent arrangements as
/// restorable saved layouts instead of overwriting another process's work.
pub fn preserve_layouts(local: &NativeWorkspaceSet) -> Result<(), String> {
    let (_, current, _, _) = workspace_store::load()?;
    let current = current.ok_or("Cannot recover layouts without a saved workspace.")?;
    for item in &local.items {
        let Some(layout) = &item.layout else { continue };
        let latest = current.items.iter().find(|other| other.id == item.id)
            .ok_or("A workspace was removed during restart. Resolve it before quitting.")?;
        if latest.layout.as_ref() == Some(layout) { continue; }
        let existing = workspace_store::load_saved_layouts(&item.id)?;
        if existing.iter().any(|entry| &entry.layout == layout) { continue; }
        let label = format!("Recovered on restart {}", &uuid::Uuid::new_v4().to_string()[..8]);
        workspace_store::capture_saved_layout(&item.id, &label, layout)?;
    }
    Ok(())
}

fn merge_map<T: Clone + PartialEq>(
    base: &std::collections::BTreeMap<String, T>,
    local: &std::collections::BTreeMap<String, T>,
    remote: &mut std::collections::BTreeMap<String, T>,
) -> Result<(), String> {
    for id in base.keys().chain(local.keys()) {
        let old = base.get(id);
        let new = local.get(id);
        if new == old || remote.get(id) == new { continue; }
        if remote.get(id) != old {
            return Err("Both windows edited the same chat. Resolve the conflict before restarting.".into());
        }
        if let Some(value) = new {
            remote.insert(id.clone(), value.clone());
        } else {
            remote.remove(id);
        }
    }
    Ok(())
}

pub fn save(
    service: &DesktopService,
    base: &NativePreferences,
    local: &NativePreferenceData,
) -> Result<NativePreferences, String> {
    for _ in 0..3 {
        let mut current = service.load_native_preferences()?;
        let remote = &mut current.data;
        // The layout is already durable in the local workspace store. Never
        // replace a newer snapshot with a stale window's copy of that snapshot.
        merge_map(&base.data.drafts, &local.drafts, &mut remote.drafts)?;
        merge_map(&base.data.attachment_drafts, &local.attachment_drafts, &mut remote.attachment_drafts)?;
        merge_map(&base.data.chat_panes, &local.chat_panes, &mut remote.chat_panes)?;
        if local.browser_metadata != base.data.browser_metadata {
            if remote.browser_metadata != base.data.browser_metadata && remote.browser_metadata != local.browser_metadata {
                return Err("Browser tabs changed in both windows. Resolve before restarting.".into());
            }
            remote.browser_metadata = local.browser_metadata.clone();
        }
        if remote.activity_grouping == base.data.activity_grouping {
            remote.activity_grouping = local.activity_grouping.clone();
        }
        let mut appearance = serde_json::to_value(&remote.appearance).map_err(|e| e.to_string())?;
        let old = serde_json::to_value(&base.data.appearance).map_err(|e| e.to_string())?;
        let edited = serde_json::to_value(&local.appearance).map_err(|e| e.to_string())?;
        for key in old.as_object().into_iter().flat_map(|m| m.keys()).chain(edited.as_object().into_iter().flat_map(|m| m.keys())) {
            if old[key] != edited[key] && appearance[key] == old[key] {
                if let Some(value) = edited.get(key) {
                    appearance[key] = value.clone();
                } else if let Some(map) = appearance.as_object_mut() {
                    map.remove(key);
                }
            }
        }
        remote.appearance = serde_json::from_value(appearance).map_err(|e| e.to_string())?;
        match service.save_native_preferences(&current.revision, current.data) {
            Err(error) if stale(&error) => continue,
            result => return result,
        }
    }
    Err("Preferences kept changing during restart. Retry after the other window finishes saving.".into())
}
