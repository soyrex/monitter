//! Presentation-only destinations. IDs remain stable for command-palette links.
use gpui_kit::assets::IconName;

pub(super) struct Category {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub group: &'static str,
    pub icon: IconName,
}

pub(super) const CATEGORIES: &[Category] = &[
    Category { id: "profile", label: "General", description: "Your profile and common settings.", group: "Workspace", icon: IconName::CircleUser },
    Category { id: "projects", label: "Projects", description: "Edit project details, folders, coordination and the Idea List.", group: "Workspace", icon: IconName::Folder },
    Category { id: "conversation", label: "Conversation", description: "Sending, composing and reading messages.", group: "Workspace", icon: IconName::MessageSquare },
    Category { id: "behaviour", label: "Keyboard & focus", description: "Pane shortcuts, Vim keys and mouse focus.", group: "Workspace", icon: IconName::Settings2 },
    Category { id: "appearance", label: "Appearance", description: "Theme, colours, contrast and window transparency.", group: "Display", icon: IconName::Palette },
    Category { id: "interface", label: "Layout & panes", description: "Scale, tabs, pane layout and animation.", group: "Display", icon: IconName::PanelsTopLeft },
    Category { id: "typography", label: "Fonts & text", description: "Fonts, line spacing and terminal colours.", group: "Display", icon: IconName::ALargeSmall },
    Category { id: "agents", label: "Agents & hosts", description: "Edit agents, permissions and SSH hosts.", group: "Agents & models", icon: IconName::Bot },
    Category { id: "providers", label: "Providers & models", description: "Check providers and choose models for individual chats.", group: "Agents & models", icon: IconName::Network },
    Category { id: "accounts", label: "Codex accounts", description: "Find local accounts and assign them in Agents & hosts.", group: "Agents & models", icon: IconName::User },
    Category { id: "system-one", label: "System One", description: "Choose the default backend and how tasks are routed.", group: "Agents & models", icon: IconName::Brain },
    Category { id: "collaboration", label: "Collaboration", description: "Delegation, project boards and guidance for agents.", group: "Agents & models", icon: IconName::Users },
    Category { id: "extensions", label: "MCP, skills & plugins", description: "Manage tools, servers and extensions for agents.", group: "Connections", icon: IconName::Blocks },
    Category { id: "mail", label: "Mail", description: "Connect Gmail accounts and choose which agents can use them.", group: "Connections", icon: IconName::Mail },
    Category { id: "pairing", label: "Pair a phone", description: "Connect an iPhone or browser and manage trusted devices.", group: "Connections", icon: IconName::Monitor },
    Category { id: "lan", label: "LAN access", description: "Connect from a browser on your LAN or Tailscale network.", group: "Connections", icon: IconName::Globe },
    Category { id: "security", label: "Session lock", description: "Lock this desktop with a PIN while agents keep running.", group: "Privacy & security", icon: IconName::ShieldCheck },
    Category { id: "approvals", label: "Approval rules", description: "Control tool approval prompts and revoke saved rules.", group: "Privacy & security", icon: IconName::BadgeCheck },
    Category { id: "secrets", label: "Environment & secrets", description: "Manage shared environment variables for local agents.", group: "Privacy & security", icon: IconName::KeyRound },
    Category { id: "work-history", label: "Work History", description: "Choose what to record, set retention limits and export or delete local history.", group: "Privacy & security", icon: IconName::Archive },
];

pub(super) fn category(id: &str) -> &'static Category {
    // Retain older links without exposing duplicate destinations in the menu.
    let canonical = match id { "general" => "profile", "terminal" => "typography", other => other };
    CATEGORIES.iter().find(|item| item.id == canonical).unwrap_or(&CATEGORIES[0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::AssetSource;
    #[test]
    fn projects_settings_is_a_visible_workspace_destination() {
        assert_eq!(category("projects").id, "projects");
        assert_eq!(category("projects").group, "Workspace");
        let path = category("projects").icon.path();
        assert!(CATEGORIES.iter().filter(|item| item.id != "projects").all(|item| item.icon.path() != path));
        assert!(crate::native_icons::DesktopIcons.load(&path).unwrap().is_some());
    }

    #[test]
    fn every_preferences_destination_has_a_bundled_distinct_icon() {
        let mut ids = std::collections::HashSet::new();
        let mut paths = std::collections::HashSet::new();
        for item in CATEGORIES {
            assert!(ids.insert(item.id), "duplicate destination {}", item.id);
            let path = item.icon.path();
            assert!(paths.insert(path.clone()), "duplicate icon for {}", item.id);
            let bytes = crate::native_icons::DesktopIcons.load(&path).unwrap()
                .unwrap_or_else(|| panic!("missing icon for {}: {path}", item.id));
            assert!(std::str::from_utf8(&bytes).unwrap().contains("<svg"));
        }
    }

    #[test]
    fn legacy_links_resolve_to_visible_destinations() {
        assert_eq!(category("general").id, "profile");
        assert_eq!(category("terminal").id, "typography");
        assert_eq!(category("interface").id, "interface");
        assert_eq!(category("behaviour").id, "behaviour");
        assert_eq!(category("unknown").id, "profile");
    }
}
