//! Observe the shared workspace CAS row without blocking the UI thread.
use crate::*;
use rusqlite::{Connection, OpenFlags, OptionalExtension};

fn is_new_revision(known: i64, observed: i64) -> bool {
    observed > known
}

fn revision() -> Result<i64, String> {
    let path = monitter_lib::experimental_desktop::profile_dir()?.join("named-workspaces.sqlite3");
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .map_err(|error| error.to_string())?;
    db.busy_timeout(std::time::Duration::from_millis(250))
        .map_err(|error| error.to_string())?;
    db.query_row("SELECT revision FROM workspaces WHERE id=1", [], |row| {
        row.get(0)
    })
    .optional()
    .map(|revision| revision.unwrap_or(0))
    .map_err(|error| error.to_string())
}

pub(super) fn arrange(
    assignments: &mut crate::workspace_window_state::WorkspaceWindowState,
    host: &crate::workspace_window_state::WindowId,
    set: &monitter_lib::experimental_desktop::NativeWorkspaceSet,
) -> Result<(), String> {
    let ids: Vec<_> = set.items.iter().map(|item| item.id.clone()).collect();
    assignments.reconcile(&ids)?;
    for (index, id) in ids.iter().enumerate() {
        assignments.transfer_workspace(id, host, index)?;
    }
    assignments.set_active_workspace(host, &set.active_id)
}

impl Desktop {
    pub(super) fn start_workspace_sync(&mut self, cx: &mut Context<Self>) {
        if self.workspace_sync.is_some() || cfg!(test) {
            return;
        }
        self.workspace_sync = Some(cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(2))
                    .await;
                let known = match view.update(cx, |view, _| {
                    if view.closing || view.startup_pending || view.preferences.is_none() {
                        None
                    } else {
                        Some(view.workspace_store_revision)
                    }
                }) {
                    Ok(Some(known)) => known,
                    Ok(None) => continue,
                    Err(_) => break,
                };
                let worker = cx.background_executor().spawn(async move {
                    if !is_new_revision(known, revision()?) {
                        return Ok(None);
                    }
                    let (revision, set, _, _) = monitter_gpui_desktop::workspace_store::load()?;
                    Ok::<_, String>(set.map(|set| (revision, set)))
                });
                let Ok(Some((revision, incoming))) = worker.await else {
                    continue;
                };
                let _ = view.update(cx, |view, cx| {
                    // A save, a local change, or a switch after the read invalidates
                    // this snapshot. Never advance the CAS token in those cases.
                    if view.workspace_store_revision != known
                        || revision <= known
                        || view.closing
                        || view.startup_pending
                        || view.preferences_busy
                        || view.preferences_dirty
                        || view.workspaces_dirty
                        || view.preferences_blocked
                        || view.window.preferences_open
                        || view.window.workspace_editor.is_some()
                        || view.workspace_interface_preload_active.is_some()
                        || view.window.preferences_restore
                        || view.window.preferences_restoring
                        || view.window.preferences_restore_suppressed
                        || view.window.workspace_switch.is_some()
                        || view.workspace_window_transfer
                        || view.workspace_window_restore_pending
                        || session_lock::locked(cx)
                        || view.workspace_window_handles().len() != 1
                        || !view.pending_workspace_activation.is_empty()
                    {
                        return;
                    }
                    let mut assignments = view.workspace_window_assignments.clone();
                    if let Err(error) =
                        arrange(&mut assignments, &view.current_workspace_window, &incoming)
                    {
                        view.preferences_error = Some(error);
                        cx.notify();
                        return;
                    }
                    let previous = view.named_workspaces.as_ref();
                    let old_active = view.window.active_workspace_id.as_deref();
                    let old_layout = previous
                        .and_then(|set| {
                            set.items
                                .iter()
                                .find(|item| Some(item.id.as_str()) == old_active)
                        })
                        .and_then(|item| item.layout.as_ref());
                    let new_layout = incoming
                        .items
                        .iter()
                        .find(|item| item.id == incoming.active_id)
                        .and_then(|item| item.layout.as_ref());
                    let restore =
                        old_active != Some(incoming.active_id.as_str()) || old_layout != new_layout;
                    // Stale retained views must never replace a newly received layout.
                    view.workspace_view_cache.retain(|id, _| {
                        id != &incoming.active_id
                            && previous
                                .and_then(|set| set.items.iter().find(|item| &item.id == id))
                                .map(|item| &item.layout)
                                == incoming
                                    .items
                                    .iter()
                                    .find(|item| &item.id == id)
                                    .map(|item| &item.layout)
                    });
                    view.workspace_interface_preload_prepared
                        .retain(|id| view.workspace_view_cache.contains_key(id));
                    view.workspace_window_assignments = assignments;
                    view.window.active_workspace_id = Some(incoming.active_id.clone());
                    view.named_workspaces = Some(incoming);
                    view.workspace_store_revision = revision;
                    eprintln!(
                        "[workspace-sync] revision={revision} restore={restore} result=applied"
                    );
                    if restore {
                        view.workspace_sync_focus = view.window.dock_current.clone();
                        view.window.preferences_restore = true;
                        view.window.selected = None;
                        view.window.dock_current = None;
                    }
                    if let Err(error) = view.persist_workspace_window_assignments(false) {
                        view.preferences_error = Some(error);
                    }
                    cx.notify();
                });
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::is_new_revision;

    #[test]
    fn incoming_order_and_selection_replace_stale_single_window_state() {
        use crate::workspace_window_state::{WindowId, WorkspaceWindowState};
        use monitter_lib::experimental_desktop::{NativeWorkspace, NativeWorkspaceSet};
        let mut assignments =
            WorkspaceWindowState::new(&["a".into(), "b".into(), "old".into()]).unwrap();
        let host = WindowId::main();
        let set = NativeWorkspaceSet {
            active_id: "b".into(),
            items: ["b", "new", "a"]
                .into_iter()
                .map(|id| NativeWorkspace {
                    id: id.into(),
                    name: id.into(),
                    icon: "folder".into(),
                    color: "#111111".into(),
                    url: None,
                    layout: None,
                })
                .collect(),
        };
        super::arrange(&mut assignments, &host, &set).unwrap();
        let window = assignments.window(&host).unwrap();
        assert_eq!(window.workspace_ids(), &["b", "new", "a"]);
        assert_eq!(window.active_workspace_id(), Some("b"));
    }
    #[test]
    fn ignores_own_and_stale_observations() {
        assert!(!is_new_revision(7, 7));
        assert!(!is_new_revision(7, 6));
        assert!(is_new_revision(7, 8));
    }
}
