//! Projection of task notifications into a saved native workspace layout.

use crate::notifications::NotificationEntry;
use monitter_lib::experimental_desktop::NativeWorkspace;
use serde_json::Value;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

/// Return the task IDs represented by chat and git panes in this saved
/// workspace. Multiple panes for the same task collapse to one active owner.
fn parse_task_ids(layout: &Value) -> HashSet<String> {
    let Ok(pane_ids) = crate::docking::DockWorkspace::saved_ids(layout) else {
        return HashSet::new();
    };

    pane_ids
        .iter()
        .filter_map(|id| {
            id.strip_prefix("chat:")
                .or_else(|| crate::git_workspace::task_id(id))
        })
        .map(str::to_owned)
        .collect()
}

/// Task IDs per workspace, so rendering does not deserialize unchanged layouts.
/// Each result is retained with a copy of the layout it came from and reused
/// only while the two still compare equal. Layouts are replaced from many places
/// without a revision, so the content itself is the invalidation key.
#[derive(Default)]
struct LayoutTaskCache {
    workspaces: HashMap<String, (Value, Rc<HashSet<String>>)>,
    #[cfg(test)]
    parses: usize,
}

impl LayoutTaskCache {
    fn parse(&mut self, layout: &Value) -> Rc<HashSet<String>> {
        #[cfg(test)]
        {
            self.parses += 1;
        }
        Rc::new(parse_task_ids(layout))
    }

    fn workspace(&mut self, id: &str, layout: Option<&Value>) -> Rc<HashSet<String>> {
        let Some(layout) = layout else {
            self.workspaces.remove(id);
            return Rc::default();
        };
        if let Some((retained, task_ids)) = self.workspaces.get(id)
            && retained == layout
        {
            return task_ids.clone();
        }
        let task_ids = self.parse(layout);
        self.workspaces
            .insert(id.to_owned(), (layout.clone(), task_ids.clone()));
        task_ids
    }

    /// Refresh changed layouts and evict workspaces that no longer exist.
    fn sync(&mut self, items: &[NativeWorkspace]) {
        self.workspaces
            .retain(|id, _| items.iter().any(|item| &item.id == id));
        for item in items {
            self.workspace(&item.id, item.layout.as_ref());
        }
    }

    /// The result depends only on the layout, so any equal retained copy serves.
    /// A miss is not retained: without a workspace id it could not be evicted.
    fn layout(&mut self, layout: Option<&Value>) -> Rc<HashSet<String>> {
        let Some(layout) = layout else {
            return Rc::default();
        };
        if let Some((_, task_ids)) = self
            .workspaces
            .values()
            .find(|(retained, _)| retained == layout)
        {
            return task_ids.clone();
        }
        self.parse(layout)
    }
}

thread_local! {
    static CACHE: RefCell<LayoutTaskCache> = RefCell::default();
}

/// Pass every saved workspace, not one window's subset.
pub(super) fn sync_workspaces(items: &[NativeWorkspace]) {
    CACHE.with_borrow_mut(|cache| cache.sync(items));
}

pub(super) fn task_ids_for_workspace(id: &str, layout: Option<&Value>) -> Rc<HashSet<String>> {
    CACHE.with_borrow_mut(|cache| cache.workspace(id, layout))
}

fn task_ids_for_layout(layout: Option<&Value>) -> Rc<HashSet<String>> {
    CACHE.with_borrow_mut(|cache| cache.layout(layout))
}

/// Return notifications owned by tasks represented in this saved workspace.
/// Channel notifications stay in the global feed because they have no native
/// workspace association.
pub(super) fn entries_for_layout(
    entries: &[NotificationEntry],
    layout: Option<&Value>,
) -> Vec<NotificationEntry> {
    let task_ids = task_ids_for_layout(layout);

    entries
        .iter()
        .filter(|entry| entry.channel_id.is_none() && task_ids.contains(entry.task_id.as_str()))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notifications::{NotificationKind, NotificationTone};
    use gpui_kit::base::dock::{DockAreaState, PanelInfo, PanelState};
    use serde_json::json;

    fn pane(id: &str) -> PanelState {
        PanelState {
            panel_name: "MonitterNativePane".into(),
            children: vec![],
            info: PanelInfo::panel(json!({ "id": id })),
        }
    }

    fn layout(ids: &[&str]) -> Value {
        let center = PanelState {
            panel_name: "TabPanel".into(),
            children: ids.iter().map(|id| pane(id)).collect(),
            info: PanelInfo::tabs(0),
        };
        serde_json::to_value(DockAreaState {
            version: Some(1),
            center,
            left_dock: None,
            right_dock: None,
            bottom_dock: None,
        })
        .unwrap()
    }

    fn entry(id: &str, task_id: &str) -> NotificationEntry {
        NotificationEntry {
            id: id.into(),
            created_at: 1,
            task_id: task_id.into(),
            channel_id: None,
            origin: "Codex".into(),
            tone: NotificationTone::Info,
            title: id.into(),
            detail: String::new(),
            message_id: None,
            summary: None,
            kind: NotificationKind::Message,
        }
    }

    #[test]
    fn projects_chat_and_git_tasks_once_in_entry_order_including_approvals() {
        let mut approval = entry("approval", "git-task");
        approval.kind = NotificationKind::Approval {
            request: json!({ "id": "approval", "status": "pending" }),
        };
        let entries = vec![
            entry("chat-notice", "chat-task"),
            entry("git-notice", "git-task"),
            approval,
            entry("outside", "other-task"),
        ];

        let projected = entries_for_layout(
            &entries,
            Some(&layout(&[
                "chat:chat-task",
                "git:git-task:1",
                "git:git-task:2",
            ])),
        );

        assert_eq!(
            projected
                .iter()
                .map(|entry| entry.id.as_str())
                .collect::<Vec<_>>(),
            ["chat-notice", "git-notice", "approval"]
        );
        assert!(matches!(
            &projected[2].kind,
            NotificationKind::Approval { .. }
        ));
        assert_eq!(
            *task_ids_for_layout(Some(&layout(&[
                "chat:chat-task",
                "git:git-task:1",
                "git:git-task:2",
            ]))),
            HashSet::from(["chat-task".to_owned(), "git-task".to_owned()])
        );
    }

    #[test]
    fn missing_or_invalid_scopes_and_channel_entries_are_excluded() {
        let mut channel = entry("channel", "chat-task");
        channel.channel_id = Some("channel-id".into());
        let entries = vec![
            entry("task", "chat-task"),
            entry("unscoped", "other"),
            channel,
        ];

        assert!(entries_for_layout(&entries, None).is_empty());
        assert!(entries_for_layout(&entries, Some(&json!({ "version": 2 }))).is_empty());

        let projected = entries_for_layout(&entries, Some(&layout(&["route:terminal"])));
        assert!(projected.is_empty());

        let projected = entries_for_layout(&entries, Some(&layout(&["chat:chat-task"])));
        assert_eq!(
            projected
                .iter()
                .map(|entry| entry.id.as_str())
                .collect::<Vec<_>>(),
            ["task"]
        );
    }

    fn workspace(id: &str, layout: Option<Value>) -> NativeWorkspace {
        NativeWorkspace {
            id: id.into(),
            name: id.into(),
            color: String::new(),
            icon: String::new(),
            url: None,
            layout,
        }
    }

    fn ids(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn cache_hit_does_not_reparse_an_equal_layout() {
        let mut cache = LayoutTaskCache::default();
        let first = cache.workspace("one", Some(&layout(&["chat:a"])));
        let second = cache.workspace("one", Some(&layout(&["chat:a"])));
        cache.sync(&[workspace("one", Some(layout(&["chat:a"])))]);
        let by_layout = cache.layout(Some(&layout(&["chat:a"])));

        assert_eq!(cache.parses, 1);
        assert!(Rc::ptr_eq(&first, &second));
        assert!(Rc::ptr_eq(&first, &by_layout));
    }

    #[test]
    fn cache_reparses_a_changed_layout() {
        let mut cache = LayoutTaskCache::default();
        cache.workspace("one", Some(&layout(&["chat:a"])));

        assert_eq!(
            *cache.workspace("one", Some(&layout(&["chat:b"]))),
            ids(&["b"])
        );
        assert_eq!(cache.parses, 2);
        assert!(cache.workspace("one", None).is_empty());
        assert!(cache.workspaces.is_empty());
    }

    #[test]
    fn cache_keeps_workspaces_separate() {
        let mut cache = LayoutTaskCache::default();
        cache.sync(&[
            workspace("one", Some(layout(&["chat:a"]))),
            workspace("two", Some(layout(&["chat:b"]))),
        ]);

        assert_eq!(
            *cache.workspace("one", Some(&layout(&["chat:a"]))),
            ids(&["a"])
        );
        assert_eq!(
            *cache.workspace("two", Some(&layout(&["chat:b"]))),
            ids(&["b"])
        );
        assert_eq!(*cache.layout(Some(&layout(&["chat:b"]))), ids(&["b"]));
        assert_eq!(cache.parses, 2);
    }

    #[test]
    fn cache_evicts_removed_workspaces() {
        let mut cache = LayoutTaskCache::default();
        let one = workspace("one", Some(layout(&["chat:a"])));
        cache.sync(&[one.clone(), workspace("two", Some(layout(&["chat:b"])))]);
        cache.sync(&[one]);

        assert_eq!(cache.workspaces.keys().collect::<Vec<_>>(), ["one"]);
        assert_eq!(*cache.layout(Some(&layout(&["chat:c"]))), ids(&["c"]));
        assert_eq!(cache.workspaces.len(), 1);
    }

    #[test]
    fn cache_holds_an_empty_set_for_an_invalid_layout() {
        let mut cache = LayoutTaskCache::default();
        let invalid = json!({ "version": 2 });

        assert!(cache.workspace("one", Some(&invalid)).is_empty());
        assert!(cache.workspace("one", Some(&invalid)).is_empty());
        assert_eq!(cache.parses, 1);
    }
}
