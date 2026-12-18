//! Display provenance without changing the role sent to the harness.
use crate::design::{self, Palette};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Origin {
    User,
    Assistant,
    Peer,
    System,
}

pub(super) fn origin(message: &Value) -> Origin {
    let nonempty = |key: &str| message[key].as_str().is_some_and(|s| !s.is_empty());
    match message["role"].as_str() {
        Some("system") => Origin::System,
        Some("user") if nonempty("senderAgentId") || nonempty("collaborationId") => Origin::Peer,
        Some("user") => Origin::User,
        _ => Origin::Assistant,
    }
}

/// New chats store the profile produced by model::agent_instructions as
/// ordinary system text. Recognize its identity line, never just the first
/// visible row (which may be a notice at a paginated history boundary).
pub(super) fn is_system_prompt(message: &Value) -> bool {
    message["role"] == "system"
        && ["senderAgentId", "collaborationId", "externalMcpSenderName"]
            .iter()
            .all(|key| message[*key].as_str().unwrap_or_default().is_empty())
        && !message["attachments"].as_array().is_some_and(|a| !a.is_empty())
        && message["text"].as_str().is_some_and(|text| {
            text.starts_with("You are acting as ")
                && text.contains(". You are an agent running inside the Monitter harness.")
        })
}

pub(super) fn session_start_label(task: &Value, message: &Value) -> String {
    [task, message]
        .into_iter()
        .find_map(|row| row["createdAt"].as_i64().and_then(crate::timestamps::local_datetime))
        .map(|start| start.format("Session started at: %-I:%M %P on: %d/%m/%Y.").to_string())
        .unwrap_or_else(|| "Session start time unavailable".into())
}

pub(super) fn peer_label(_message: &Value, name: Option<&str>) -> String {
    let name = name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Peer agent");
    // These stored messages are delivered into this chat, including replies
    // represented as system messages on the calling task.
    format!("← {name}")
}

pub(super) fn grey(rgb: u32) -> u32 {
    let level = (((rgb >> 16) & 255) * 299 + ((rgb >> 8) & 255) * 587 + (rgb & 255) * 114) / 1000;
    level * 0x010101
}

pub(super) struct NeutralColours {
    pub background: u32,
    pub border: u32,
    pub ink: u32,
    pub muted: u32,
}
pub(super) fn neutral_colours(palette: Palette) -> NeutralColours {
    NeutralColours {
        background: super::mix_rgb(grey(palette.panel), grey(palette.ink), 0.04),
        border: super::mix_rgb(grey(palette.line), grey(palette.ink), 0.12),
        ink: grey(palette.ink),
        muted: grey(palette.muted),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[::core::prelude::v1::test]
    fn system_prompt_shows_local_session_start_with_message_fallback() {
        use chrono::{Local, TimeZone};
        let at = Local.with_ymd_and_hms(2026, 12, 18, 15, 7, 0).single().unwrap();
        let created = json!({"createdAt": at.timestamp_millis()});
        let expected = "Session started at: 3:07 pm on: 18/12/2026.";
        assert_eq!(session_start_label(&created, &json!({"createdAt": 1})), expected);
        assert_eq!(session_start_label(&Value::Null, &created), expected);
        assert_eq!(
            session_start_label(&json!({"createdAt": i64::MAX}), &Value::Null),
            "Session start time unavailable"
        );
    }

    #[::core::prelude::v1::test]
    fn only_generated_system_prompts_are_collapsible() {
        let prompt = "You are acting as Codex. You are an agent running inside the Monitter harness. Your user is Alex.";
        let message = json!({"role":"system","text":prompt,"attachments":[]});
        assert!(is_system_prompt(&message));
        for (key, value) in [
            ("role", json!("user")),
            ("role", json!("assistant")),
            ("text", json!("The owning agent was removed.")),
            ("text", json!("Context Cleared")),
            ("senderAgentId", json!("peer")),
            ("collaborationId", json!("exchange")),
            ("attachments", json!([{"id":"file"}])),
        ] {
            let mut other = message.clone();
            other[key] = value;
            assert!(!is_system_prompt(&other), "{key}");
        }
    }

    #[::core::prelude::v1::test]
    fn message_presentation_uses_metadata_even_for_same_agent_profile() {
        let message = json!({"role":"user","senderAgentId":"codex","collaborationId":"delivery","text":"Hello"});
        assert_eq!(origin(&message), Origin::Peer);
        assert_eq!(peer_label(&message, Some("Codex")), "← Codex");
        assert_eq!(
            origin(&json!({"role":"user","collaborationId":"delivery"})),
            Origin::Peer
        );
        assert_eq!(peer_label(&message, None), "← Peer agent");
    }
    #[::core::prelude::v1::test]
    fn message_presentation_keeps_copied_agent_context_distinct_from_user() {
        let copied = json!({"role":"user","senderAgentId":"original","collaborationId":null});
        assert_eq!(origin(&copied), Origin::Peer);
        assert_eq!(peer_label(&copied, Some("Codex")), "← Codex");
        assert_eq!(
            origin(&json!({"role":"user","text":"Peer context from Codex:\nI typed this"})),
            Origin::User
        );
        assert_eq!(
            origin(&json!({"role":"user","text":"@(Alex): Hello"})),
            Origin::User
        );
    }
    #[::core::prelude::v1::test]
    fn message_presentation_system_results_remain_system_cards() {
        assert_eq!(
            origin(&json!({"role":"system","senderAgentId":"a","collaborationId":"c"})),
            Origin::System
        );
        assert_eq!(
            origin(&json!({"role":"assistant","senderAgentId":"a"})),
            Origin::Assistant
        );
    }
    #[::core::prelude::v1::test]
    fn message_presentation_colours_are_achromatic_in_light_and_dark_themes() {
        for appearance in [
            gpui_kit::WindowAppearance::Light,
            gpui_kit::WindowAppearance::Dark,
        ] {
            let palette = design::palette(&json!({"accent":"#ff0000"}), appearance);
            let colours = neutral_colours(palette);
            for colour in [
                colours.background,
                colours.border,
                colours.ink,
                colours.muted,
            ] {
                assert_eq!((colour >> 16) & 255, colour & 255);
                assert_eq!((colour >> 8) & 255, colour & 255);
            }
            assert_ne!(colours.background, colours.ink);
        }
    }
}
