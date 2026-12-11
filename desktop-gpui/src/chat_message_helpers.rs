//! Pure message/composer helpers extracted from `chat.rs`.
use std::rc::Rc;

use gpui_kit::SharedString;
use serde_json::Value;

use super::chat_slash;
use crate::field;
use crate::transcript;

pub(crate) fn split_operator_message(text: &str) -> (Option<String>, String) {
    let content = text
        .strip_prefix("[Two human operators are collaborating")
        .and_then(|rest| {
            rest.find('\n')
                .filter(|end| rest[..*end].ends_with(']'))
                .map(|end| &rest[end + 1..])
        })
        .unwrap_or(text);
    let Some(rest) = content.strip_prefix("@(") else {
        return (None, content.to_owned());
    };
    let Some(end) = rest.find("):") else {
        return (None, content.to_owned());
    };
    let name = rest[..end].trim();
    if name.is_empty() || name.chars().count() > 48 || name.contains(['(', ')', '\n']) {
        return (None, content.to_owned());
    }
    let tail = rest[end + 2..]
        .strip_prefix(' ')
        .unwrap_or(&rest[end + 2..]);
    (Some(name.to_owned()), tail.to_owned())
}

// Only adjacent ordinary messages with a known matching sender and valid nearby
// timestamps form a visual run. The projection includes non-message boundaries.
pub(crate) fn ordinary_message_run_pair(
    a: &transcript::ConversationItem,
    b: &transcript::ConversationItem,
    default_agent: &str,
    primary_user: &str,
) -> bool {
    let (transcript::ConversationItem::Message(a), transcript::ConversationItem::Message(b)) =
        (a, b)
    else {
        return false;
    };
    let sender = |m: &Value| -> Option<(String, String)> {
        let role = field(m, "role");
        if m["externalMcpSenderName"].is_string() || !field(m, "collaborationId").is_empty() || field(m, "phase") == "orchestrator_cycle" {
            return None;
        }
        match role.as_str() {
            "user" if field(m, "senderAgentId").is_empty() => Some((
                role,
                split_operator_message(&field(m, "text"))
                    .0
                    .unwrap_or_else(|| primary_user.to_owned()),
            )),
            "assistant" => {
                let id = field(m, "senderAgentId");
                let id = if id.is_empty() {
                    default_agent.to_owned()
                } else {
                    id
                };
                (!id.is_empty()).then_some((role, id))
            }
            _ => None,
        }
    };
    let (Some(sa), Some(sb), Some(at), Some(bt)) = (
        sender(a),
        sender(b),
        a["createdAt"].as_i64(),
        b["createdAt"].as_i64(),
    ) else {
        return false;
    };
    sa == sb && at > 0 && bt >= at && bt.saturating_sub(at) <= 120_000
}

/// Resolve reply content when clicked, after any transcript reset or stream update.
pub(crate) fn composer_enter_sends(send_with_enter: bool, secondary: bool, shift: bool) -> bool {
    !shift && (send_with_enter || secondary)
}

/// Only plain Enter can submit a typed slash command. Keep ordinary and
/// modified key handling independent of the full composer value.
pub(crate) fn typed_submit_for_key(
    key: &str,
    shift: bool,
    alt: bool,
    control: bool,
    platform: bool,
    input: impl FnOnce() -> SharedString,
) -> bool {
    if key != "enter" || shift || alt || control || platform {
        return false;
    }
    let input = input();
    chat_slash::typed_submit_before_menu(&input)
}

pub(crate) fn current_reply_content<'a>(
    messages: impl IntoIterator<Item = &'a Rc<Value>>,
    message_id: &str,
    fallback_author: &str,
) -> Option<(String, String)> {
    let message = messages
        .into_iter()
        .find(|message| field(message, "id") == message_id)?;
    let (operator, text) = match field(message, "role").as_str() {
        "user" => split_operator_message(&field(message, "text")),
        "assistant" => (None, field(message, "text")),
        _ => return None,
    };
    if text.trim().is_empty() {
        return None;
    }
    Some((operator.unwrap_or_else(|| fallback_author.to_owned()), text))
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct MessageStreamPresentation {
    pub(crate) markdown_source: String,
    pub(crate) status_label: Option<&'static str>,
}

pub(crate) fn message_stream_presentation(
    message: &Value,
    visible_text: &str,
) -> MessageStreamPresentation {
    let status = field(message, "streamStatus");
    let streaming = field(message, "role") == "assistant" && status == "streaming";
    MessageStreamPresentation {
        markdown_source: if streaming {
            // TextView is selectable but Markdown-backed. Escape punctuation so a
            // live partial answer stays literal until the backend marks it complete.
            crate::chat_links::normalize_streaming_document_citations(visible_text)
        } else {
            crate::chat_links::normalize_document_citations(visible_text)
        },
        status_label: match status.as_str() {
            "streaming" => Some("Receiving…"),
            "interrupted" => Some("Partial reply · interrupted"),
            _ => None,
        },
    }
}

#[cfg(test)]
mod message_stream_tests {
    use super::*;
    use serde_json::json;

    #[::core::prelude::v1::test]
    fn ordinary_message_run_respects_sender_time_and_intervening_rows() {
        let msg = |id: &str, role: &str, time: i64, text: &str, agent: &str| {
            transcript::ConversationItem::Message(Rc::new(json!({
                "id": id,
                "role": role,
                "createdAt": time,
                "text": text,
                "senderAgentId": agent
            })))
        };
        let a = msg("a", "user", 1_000, "@(Alex): one", "");
        let b = msg("b", "user", 121_000, "@(Alex): two", "");
        let c = msg("c", "user", 121_001, "@(Alex): three", "");
        assert!(ordinary_message_run_pair(&a, &b, "agent-a", "Alex"));
        assert!(ordinary_message_run_pair(&b, &c, "agent-a", "Alex"));
        assert!(!ordinary_message_run_pair(&a, &c, "agent-a", "Alex"));
        assert!(!ordinary_message_run_pair(
            &b,
            &msg("d", "user", 121_001, "@(Other): hi", ""),
            "agent-a",
            "Alex"
        ));
        assert!(!ordinary_message_run_pair(
            &b,
            &msg("d", "assistant", 121_001, "hi", ""),
            "agent-a",
            "Alex"
        ));
        assert!(!ordinary_message_run_pair(
            &b,
            &msg("d", "user", 0, "@(Alex): hi", ""),
            "agent-a",
            "Alex"
        ));
        let activity = transcript::ConversationItem::Activity(Rc::new(json!({"kind": "tool"})));
        assert!(!ordinary_message_run_pair(&b, &activity, "agent-a", "Alex"));
        assert!(!ordinary_message_run_pair(&activity, &c, "agent-a", "Alex"));
        let agent = msg("e", "assistant", 63_000, "one", "agent-a");
        assert!(ordinary_message_run_pair(
            &agent,
            &msg("f", "assistant", 64_000, "two", "agent-a"),
            "agent-a",
            "Alex"
        ));
        assert!(!ordinary_message_run_pair(
            &agent,
            &msg("f", "assistant", 64_000, "two", "agent-b"),
            "agent-a",
            "Alex"
        ));
    }

    #[::core::prelude::v1::test]
    fn ux_sweep_document_links_survive_live_and_restored_presentations() {
        let text = "Ready :codex-file-citation{path=\"docs/result.pdf\"}";
        for status in ["streaming", "completed", "interrupted"] {
            let message = json!({"role":"assistant", "streamStatus":status});
            let rendered = message_stream_presentation(&message, text);
            assert!(
                rendered
                    .markdown_source
                    .contains("[result\\.pdf](<./docs/result.pdf>)")
            );
            assert!(!rendered.markdown_source.contains("codex-file-citation"));
            assert_eq!(text, "Ready :codex-file-citation{path=\"docs/result.pdf\"}");
        }
    }

    #[::core::prelude::v1::test]
    fn composer_enter_matches_tauri_send_preference_and_shift() {
        for send in [false, true] {
            assert_eq!(composer_enter_sends(send, false, false), send);
            assert!(composer_enter_sends(send, true, false));
            assert!(!composer_enter_sends(send, false, true));
            assert!(!composer_enter_sends(send, true, true));
        }
    }

    #[::core::prelude::v1::test]
    fn typed_submit_reads_draft_only_for_unmodified_enter() {
        use std::cell::Cell;

        let read = Cell::new(false);
        let input = || {
            read.set(true);
            SharedString::from("/terminal")
        };
        assert!(!typed_submit_for_key(
            "a", false, false, false, false, input
        ));
        assert!(!read.get());

        for modifiers in [
            (true, false, false, false),
            (false, true, false, false),
            (false, false, true, false),
            (false, false, false, true),
        ] {
            let read = Cell::new(false);
            assert!(!typed_submit_for_key(
                "enter",
                modifiers.0,
                modifiers.1,
                modifiers.2,
                modifiers.3,
                || {
                    read.set(true);
                    SharedString::from("/terminal")
                },
            ));
            assert!(!read.get());
        }

        let read = Cell::new(false);
        assert!(typed_submit_for_key(
            "enter",
            false,
            false,
            false,
            false,
            || {
                read.set(true);
                SharedString::from("/terminal")
            },
        ));
        assert!(read.get());
    }

    #[::core::prelude::v1::test]
    fn chat_activity_visibility_matches_tauri_without_dropping_diagnostics() {
        let settings = json!({"showToolActivity":false,"showReasoningSummaries":false});
        assert!(!visible_chat_activity(
            &json!({"kind":"computer"}),
            &json!({})
        ));
        assert!(!visible_chat_activity(&json!({"kind":"tool"}), &settings));
        assert!(!visible_chat_activity(
            &json!({"kind":"reasoning"}),
            &settings
        ));
        assert!(visible_chat_activity(&json!({"kind":"tool"}), &json!({})));
        assert!(visible_chat_activity(
            &json!({"kind":"reasoning"}),
            &json!({})
        ));
        for kind in ["usage", "error", "goal"] {
            assert!(visible_chat_activity(&json!({"kind":kind}), &settings));
        }
    }

    #[::core::prelude::v1::test]
    fn reply_uses_current_text_and_rejects_deleted_or_non_message_rows() {
        let messages = vec![
            json!({"id":"a","role":"assistant","text":"Latest streamed answer"}),
            json!({"id":"u","role":"user","text":"@(Alex): Current question"}),
            json!({"id":"s","role":"system","text":"Internal record"}),
            json!({"id":"empty","role":"assistant","text":"  "}),
        ]
        .into_iter()
        .map(Rc::new)
        .collect::<Vec<_>>();
        assert_eq!(
            current_reply_content(&messages, "a", "Agent"),
            Some(("Agent".into(), "Latest streamed answer".into()))
        );
        assert_eq!(
            current_reply_content(&messages, "u", "You"),
            Some(("Alex".into(), "Current question".into()))
        );
        assert!(current_reply_content(&messages, "deleted", "Agent").is_none());
        assert!(current_reply_content(&[], "a", "Agent").is_none());
        assert!(current_reply_content(&messages, "s", "Agent").is_none());
        assert!(current_reply_content(&messages, "empty", "Agent").is_none());
    }

    #[::core::prelude::v1::test]
    fn streaming_assistant_text_is_literal_and_keeps_unicode_and_newlines() {
        let presentation = message_stream_presentation(
            &json!({"role":"assistant","streamStatus":"streaming"}),
            "# Hello *there*\n世界 🙂 `code`",
        );
        assert_eq!(
            presentation.markdown_source,
            "\\# Hello \\*there\\*\\\n世界 🙂 \\`code\\`"
        );
        assert_eq!(presentation.status_label, Some("Receiving…"));
    }

    #[::core::prelude::v1::test]
    fn complete_and_interrupted_messages_keep_markdown_source() {
        let complete = message_stream_presentation(
            &json!({"role":"assistant","streamStatus":"complete"}),
            "**Finished**",
        );
        assert_eq!(complete.markdown_source, "**Finished**");
        assert_eq!(complete.status_label, None);

        let interrupted = message_stream_presentation(
            &json!({"role":"assistant","streamStatus":"interrupted"}),
            "**Partial**",
        );
        assert_eq!(interrupted.markdown_source, "**Partial**");
        assert_eq!(
            interrupted.status_label,
            Some("Partial reply · interrupted")
        );
    }

    #[::core::prelude::v1::test]
    fn only_assistant_streaming_bodies_are_escaped() {
        let user = message_stream_presentation(
            &json!({"role":"user","streamStatus":"streaming"}),
            "*literal*",
        );
        assert_eq!(user.markdown_source, "*literal*");
        assert_eq!(user.status_label, Some("Receiving…"));
    }
}

pub(crate) fn chat_date_label(timestamp_ms: i64, now_ms: i64) -> String {
    let Some(timestamp) = crate::timestamps::local_datetime(timestamp_ms) else {
        return String::new();
    };
    let Some(now) = crate::timestamps::local_datetime(now_ms) else {
        return timestamp.format("%d/%m/%Y").to_string();
    };
    let distance = now
        .date_naive()
        .signed_duration_since(timestamp.date_naive())
        .num_days();
    match distance {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        2 => "2 days ago".into(),
        3..=6 => format!("Last {}", timestamp.format("%A")),
        _ => timestamp.format("%d/%m/%Y").to_string(),
    }
}

pub(crate) fn chat_time_label(timestamp_ms: i64, now_ms: i64) -> String {
    crate::timestamps::local_datetime(timestamp_ms)
        .map(|timestamp| {
            format!(
                "{} - {}",
                timestamp.format("%-I:%M %P"),
                chat_date_label(timestamp_ms, now_ms)
            )
        })
        .unwrap_or_default()
}

pub(crate) fn operator_colour(name: &str) -> u32 {
    let mut hash = 2_166_136_261u32;
    for character in name.trim().to_lowercase().chars() {
        hash = (hash ^ character as u32).wrapping_mul(16_777_619);
    }
    let hue = hash % 360;
    let c: f32 = (1.0_f32 - (2.0_f32 * 0.52_f32 - 1.0_f32).abs()) * 0.55_f32;
    let x: f32 = c * (1.0_f32 - ((hue as f32 / 60.0_f32) % 2.0_f32 - 1.0_f32).abs());
    let (r, g, b) = match hue / 60 {
        0 => (c, x, 0.),
        1 => (x, c, 0.),
        2 => (0., c, x),
        3 => (0., x, c),
        4 => (x, 0., c),
        _ => (c, 0., x),
    };
    let m: f32 = 0.52_f32 - c / 2.0_f32;
    let chan = |value: f32| ((value + m) * 255.0).round() as u32;
    (chan(r) << 16) | (chan(g) << 8) | chan(b)
}

pub(crate) fn visible_chat_activity(event: &Value, settings: &Value) -> bool {
    match event["kind"].as_str().unwrap_or_default() {
        "computer" | "codexObservation" => false,
        "tool" => settings["showToolActivity"].as_bool() != Some(false),
        "reasoning" => settings["showReasoningSummaries"].as_bool() != Some(false),
        _ => true,
    }
}
