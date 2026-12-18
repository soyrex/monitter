//! Bounded, presentation-only index. Never reads a snapshot or user-entered values.
#[derive(Clone, Copy, Debug)]
pub(super) struct Entry {
    pub category: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub keywords: &'static str,
}
macro_rules! entries {
    ($(($category:literal, $label:literal, $description:literal, $keywords:literal)),* $(,)?) => {
        pub(super) const ENTRIES: &[Entry] = &[$(Entry { category: $category, label: $label, description: $description, keywords: $keywords }),*];
    };
}
entries![
    ("system-one", "System One backend", "Default backend for routing, classification and advisory decisions.", "SYS-1 Jev TypeSafe Laya local inference"),
    ("system-one", "System One routing", "Default task routing with per-agent overrides.", "SYS-1 routing recommend auto inherit"),
    ("profile", "Your name", "How agents address you in new chats.", "profile username display name personal identity"),
    ("appearance", "Appearance mode", "System, light or dark appearance.", "theme night mode follow system"),
    ("appearance", "Window transparency", "Primary window surface and background transparency.", "opaque glass blur material opacity trnsp window surface omarchy mode outer window border"),
    ("appearance", "App theme", "Choose light and dark palettes or Monarchy to inherit the full Omarchy theme.", "colours colors monarchy omarchy linux desktop inherit custom themes theme editor"),
    ("appearance", "Workspace accent", "Accent shared with connected workspace clients.", "colour color"),
    ("appearance", "Accent colour", "Custom palette accent and surface tint.", "color tint"),
    ("appearance", "Borders & dividers", "Adjust structural line opacity.", "border divider"),
    ("appearance", "Contrast", "Contrast between surfaces and text.", "readability"),
    ("appearance", "Control corner radius", "Corner radius for controls on this desktop.", "border radius corners rounded square"),
    ("appearance", "Use accent colour for workspace tabs", "Override individual workspace tab colours with the current accent.", "workspace tabs color colour override accent"),
    ("appearance", "Accent source", "Follow Omarchy, wallpaper highlight or wallpaper mood.", "background hyprland linux theme highlight wallpaper strength color colour"),
    ("appearance", "Native palette source", "Choose the native rendering palette source.", "reference warm paper"),
    ("appearance", "Surface blending", "Advanced blending of window areas.", "background transparency"),
    ("interface", "Tile layout", "Tabbed workspace or Default rounded tiles.", "layout style tabbed default"),
    ("interface", "Interface scale", "Resize text and controls for this desktop.", "zoom sizing"),
    ("interface", "Reduce motion", "Motion: System, Subtle, On or Off animations.", "animation accessibility"),
    ("interface", "Working animation", "Effect and height in active panes.", "activity animation sparkles liquid wave grid matrix height percent pane size extent patterns"),
    ("interface", "Interface density", "Height and spacing of tabs, sidebars and panes.", "tight normal spacious"),
    ("interface", "Auto Size Panes", "Keep split panes evenly sized when adding, moving, closing, or reordering panes; divider resizing turns this off.", "automatic balance rebalance split resize dividers sizing"),
    ("interface", "Workspace bar position", "Place the workspace bar at the top or bottom.", "tab bar move location"),
    ("interface", "Tabs", "Tab style, close buttons and auto hide tabs.", "tab strip close buttons auto hide classic modern"),
    ("interface", "Pane appearance", "Highlight active panes and dim inactive panes.", "opacity border outline thickness width pixels px highlight active dim inactive"),
    ("typography", "Font size", "Interface, chat and terminal font sizes.", "fonts text px bigger smaller increase decrease"),
    ("typography", "Font family & weight", "Choose interface, chat and terminal fonts.", "typography bold monospace"),
    ("typography", "Line height", "Spacing in chat messages and terminal output.", "text leading"),
    ("typography", "Terminal colour theme", "Native terminal colours.", "color palette"),
    ("behaviour", "Keyboard shortcuts", "Standard or Vim workspace navigation.", "shortcut mode keys"),
    ("behaviour", "Focus follows mouse", "Activate a pane when the pointer enters it.", "workspace focus"),
    ("conversation", "Allow agents to rename their panes", "Let agents rename their own chat when the work changes.", "pane naming title automatic"),
    ("conversation", "Auto-name current chat", "Generate a title for the selected chat on demand.", "pane naming title manual rename"),
    ("conversation", "Enter to send", "Choose whether Enter sends or starts a new line.", "messages keyboard shift return newline line break shortcut"),
    ("conversation", "Voice transcription", "Whisper or Apple on-device transcription engine.", "microphone recordings dictation"),
    ("conversation", "Messages to busy agents", "Queue a follow-up or steer the current turn.", "busy message followup steering queue"),
    ("conversation", "Streaming replies", "How replies appear as they arrive.", "stream animation typing speed cursor slow fast typewriter instant"),
    ("conversation", "Transcript minimap", "Show message notches and previews beside the transcript.", "scroll overview navigation notches markers scrollbar"),
    ("conversation", "Auto-hide composer", "Hide empty composers in inactive panes. Scroll hiding stays enabled.", "input message auto hide autohide inactive draft watch"),
    ("conversation", "Show composer buttons", "Show Send and Attach beside the message field.", "composer send attach attachment paperclip buttons enter drag drop keyboard hide disable"),
    ("conversation", "Show tool activity", "Collapsible harness activity blocks.", "tools"),
    ("conversation", "Compress tool calls", "Combine calls of the same kind.", "thinking activity"),
    ("conversation", "Tint my messages", "Accent colour for your message bubbles.", "color"),
    ("conversation", "Show reasoning summaries", "Summaries supplied by the harness.", "thinking"),
    ("projects", "Project settings", "Edit projects, host folders and coordination guidance.", "project name description directory workspace build worktree coordinator board ideas"),
    ("agents", "SSH hosts", "Add a remote host or edit its connection.", "address port key identity file executable versions probe"),
    ("agents", "Agents & hosts", "Choose a harness and set permissions for new chats.", "working directory permissions sandbox approval mode system prompt instructions model"),
    ("providers", "Providers & models", "Configured providers and available models.", "llm catalog reasoning effort model picker default provider refresh"),
    ("accounts", "Harness accounts", "Local harness accounts available to agents.", "authentication login codex"),
    ("collaboration", "Agent delegation", "Collaboration settings for agents.", "team"),
    ("collaboration", "Enable project boards", "Private coordination notes shown as channels.", "collaboration"),
    ("approvals", "Automatically approve Monitter tools", "Approve the built-in Monitter MCP tools without harness prompts in Codex and Claude.", "auto approve mcp tools approvals permissions codex claude"),
    ("collaboration", "Default agent guidance", "Default project-board guidance and instructions.", "coordination notes"),
    ("extensions", "MCP servers", "Tools and servers available to agents.", "plugins extensions command url import configuration json tools"),
    ("extensions", "Skills", "Import or edit agent instructions.", "mcp skills plugins markdown md"),
    ("extensions", "Plugins", "Check native plugin support and available alternatives.", "mcp skills extensions"),
    ("mail", "Mail accounts", "Connect mail accounts and assign them to agents.", "gmail oauth email google client id secret sign in read access"),
    ("work-history", "Work History collection", "Collect new agent work privately on this desktop.", "local private recording collector pause resume status health"),
    ("work-history", "Recorded work", "Filter and browse local work history.", "history project agent outcome date refresh"),
    ("work-history", "Retention & storage", "Set local history retention and storage limits.", "history days raw summary database quota"),
    ("work-history", "Export & delete", "Export JSON or CSV and delete selected local run history.", "history export json csv delete privacy"),
    ("security", "Session lock", "Protect the desktop with a PIN.", "password security idle unlock change pin passcode"),
    ("approvals", "Approval rules", "Review and revoke saved always-approve rules.", "permissions security"),
    ("secrets", "Environment & secrets", "Shared environment variables for local agents.", "env credentials api keys variables vault tokens"),
    ("pairing", "Pair a phone", "Pair an iPhone or secure browser using a fixed PIN and device approval.", "qr pin iphone mobile relay remote control remembered device"),
    ("lan", "LAN access", "Connect from a browser on your LAN or Tailscale network.", "wifi mobile pairing token tailscale tailnet vpn magicdns"),
];
pub(super) fn card_title(label: &'static str) -> &'static str {
    match label {
        "Retention & storage" => "Work History collection",
        "Window transparency" => "Primary window surface",
        "Use accent colour for workspace tabs" => "Accent source",
        "Workspace bar position" => "Tabs",
        "Surface blending" => "Advanced · Surface blending",
        "Reduce motion" => "Motion",
        "Font size" | "Font family & weight" => "Fonts",
        "Focus follows mouse" => "Workspace focus",
        "Auto-hide composer" | "Show composer buttons" | "Enter to send" => "Messages",
        "Allow agents to rename their panes" | "Auto-name current chat" => "Pane naming",
        "Messages to busy agents" => "Busy agents",
        "Show tool activity" | "Compress tool calls" | "Tint my messages" | "Show reasoning summaries" | "Transcript minimap" => "Conversation activity",
        "Enable project boards" | "Default agent guidance" => "Project boards",
        "Automatically approve Monitter tools" => "Monitter MCP approvals",
        other => other,
    }
}
pub(super) fn advanced(label: &str) -> bool {
    matches!(label, "Workspace accent" | "Wallpaper accent" | "Native palette source" | "Surface blending")
}

fn normalize(text: &str) -> String {
    text.chars().take(160).flat_map(char::to_lowercase).map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0]; row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let old = row[j + 1];
            row[j + 1] = (row[j] + 1).min(old + 1).min(diagonal + usize::from(ca != *cb));
            diagonal = old;
        }
    }
    row[b.len()]
}
fn subsequence_cost(needle: &str, haystack: &str) -> Option<usize> {
    let mut chars = needle.chars();
    let mut next = chars.next();
    let mut skipped = 0;
    for ch in haystack.chars() {
        if next == Some(ch) {
            next = chars.next();
            if next.is_none() { return Some(skipped); }
        } else {
            skipped += 1;
        }
    }
    next.is_none().then_some(skipped)
}
pub(super) fn search(query: &str) -> Vec<&'static Entry> {
    let query = normalize(query);
    if query.is_empty() { return vec![]; }
    let mut matches = Vec::new();
    for (index, entry) in ENTRIES.iter().enumerate() {
        let label = normalize(entry.label);
        // Bound each field independently so a long hint cannot hide keywords.
        let category = super::settings_navigation::category(entry.category);
        let text = [entry.label, entry.description, entry.keywords, category.label, card_title(entry.label)]
            .map(normalize).join(" ");
        let words: Vec<_> = text.split_whitespace().collect();
        // For equally close abbreviations prefer the shorter completion,
        // e.g. transcript over transcription. Keep exact matches ahead of both.
        let score = if label == query { Some((0, 0)) } else if label.contains(&query) { Some((10, 0)) }
        else if normalize(category.label) == query { Some((15, 0)) } else {
            query.split_whitespace().try_fold((20, 0), |(score, length), token| {
                let best = words.iter().filter_map(|word| {
                    if *word == token { Some((0, 0)) }
                    else if word.starts_with(token) { Some((2, 0)) }
                    else if token.len() >= 4 && token.chars().count().abs_diff(word.chars().count()) <= 2 && distance(token, word) <= if token.len() >= 8 { 2 } else { 1 } { Some((7, 0)) }
                    else if token.len() >= 3 { subsequence_cost(token, word).map(|gaps| (12 + gaps, word.chars().count())) }
                    else { None }
                }).min();
                best.map(|(cost, size)| (score + cost, length + size))
            })
        };
        if let Some(score) = score { matches.push((score, index, entry)); }
    }
    // A precise query shouldn't be padded with unrelated fuzzy hits.
    let prefix_limit = 20 + 2 * query.split_whitespace().count();
    if matches.iter().any(|((cost, _), _, _)| *cost <= prefix_limit) {
        matches.retain(|((cost, _), _, _)| *cost <= prefix_limit);
    }
    matches.sort_by_key(|(score, index, _)| (*score, *index));
    matches.into_iter().take(30).map(|(_, _, entry)| entry).collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn projects_settings_are_searchable() {
        for query in ["project settings", "project directory", "project worktree"] {
            assert_eq!(search(query)[0].category, "projects", "{query}");
        }
    }
    #[test] fn finds_controls_and_typos() {
        for (query, label) in [("font size", "Font size"), ("reduce motion", "Reduce motion"), ("transparncy", "Window transparency"), ("guidance", "Default agent guidance"), ("trnsp", "Window transparency")] {
            assert_eq!(search(query)[0].label, label, "{query}");
        }
    }
    #[test] fn ranking_and_empty_results() {
        assert_eq!(search("Tabs")[0].label, "Tabs");
        assert!(search("tabs").iter().all(|entry| entry.category != "work-history"));
        assert_eq!(search("ssh")[0].label, "SSH hosts");
        assert_eq!(search("plugins")[0].label, "Plugins");
        assert!(search(" ").is_empty());
        assert!(search("zzqx nonexistent").is_empty());
        assert_eq!(search("FONT-SIZE")[0].category, "typography");
        assert_eq!(search("layout panes")[0].category, "interface");
        assert_eq!(search("fonts text")[0].category, "typography");
        assert!(search(&"x".repeat(10000)).is_empty());
    }
    #[test] fn work_history_search_resolves_private_preferences_cards() {
        for query in ["work history", "retention", "export csv", "collector health"] {
            assert_eq!(search(query)[0].category, "work-history", "{query}");
        }
        assert_eq!(card_title("Retention & storage"), "Work History collection");
    }
    #[test] fn animation_extent_and_custom_themes_are_searchable() {
        assert_eq!(search("activity extent")[0].label, "Working animation");
        assert_eq!(search("custom themes")[0].label, "App theme");
        assert_eq!(card_title("Working animation"), "Working animation");
    }
    #[test] fn search_uses_visible_destinations_and_controls() {
        for entry in ENTRIES {
            assert_eq!(super::super::settings_navigation::category(entry.category).id, entry.category);
            assert_eq!(search(entry.label)[0].label, entry.label);
        }
        for (query, target) in [
            ("dim inactive", "Pane appearance"), ("auto hide composer", "Messages"),
            ("animation height", "Working animation"), ("auto approve", "Monitter MCP approvals"),
            ("line break", "Messages"), ("bigger fonts", "Fonts"),
        ] {
            assert_eq!(card_title(search(query)[0].label), target, "{query}");
        }
        assert_eq!(search("automatically approve")[0].category, "approvals");
    }
    #[test] fn index_covers_every_category() {
        for category in super::super::settings_navigation::CATEGORIES {
            assert!(ENTRIES.iter().any(|entry| entry.category == category.id), "{}", category.id);
        }
    }
    #[test] fn the_working_animation_height_is_searchable() {
        for query in ["working animation", "animation height", "animation extent", "liquid wave"] {
            let hits: Vec<&str> = search(query).iter().map(|entry| entry.label).collect();
            assert!(hits.contains(&"Working animation"), "{query} -> {hits:?}");
        }
    }
}
