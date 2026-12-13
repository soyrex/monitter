//! Pane-local, read-only overview of authoritative work already in progress.
use super::*;
use gpui_kit::base::Selectable as _;

fn watcher_mode_button(
    id: &'static str,
    label: &'static str,
    enabled: bool,
    palette: design::Palette,
    ratio: f32,
    window: &mut Window,
    cx: &mut App,
) -> Button {
    let hover = gpui_kit::component::hover_motion::HoverMotion::new(
        SharedString::from(format!("{id}-ink")),
        enabled,
        window,
        cx,
    );
    let primary = cx.theme().primary;
    let foreground = hover.color("foreground", rgb(palette.ink).into(), primary, window, cx);
    let glow = hover.color(
        "glow",
        primary.opacity(0.),
        primary.opacity(0.32),
        window,
        cx,
    );
    Button::new(id)
        .disabled(!enabled)
        .compact()
        .xsmall()
        .custom(gpui_kit::component::button::ButtonCustomVariant::new(cx).foreground(foreground))
        .h_auto()
        .px(px(12.))
        .py(px(5.))
        .rounded_full()
        .text_size(px(11. * ratio))
        .line_height(px(16. * ratio))
        .icon(Icon::new(IconName::MessageSquare).shadow(vec![
            gpui_kit::BoxShadow::new(px(0.), px(0.), glow).blur_radius(px(5.)),
        ]))
        .label(label)
        .on_hover(move |hovered, _, cx| hover.on_hover(*hovered, cx))
}

// Build state comes from the queue, not the agent's narrative or task status.
// Include combined requests, but never attribute another project's build to this pane.
fn watcher_running_build<'a>(snapshot: &'a Value, task_id: &str) -> Option<&'a Value> {
    let project =
        values(snapshot, "tasks").find(|task| task["id"] == task_id)?["projectId"].as_str()?;
    values(snapshot, "buildRuns").find(|run| {
        run["status"] == "running"
            && run["projectId"] == project
            && (run["ownerTaskId"] == task_id
                || values(snapshot, "buildRequests").any(|request| {
                    request["taskId"] == task_id
                        && request["projectId"] == project
                        && run["requestIds"]
                            .as_array()
                            .is_some_and(|ids| ids.contains(&request["id"]))
                }))
    })
}

fn watcher_pending_build<'a>(snapshot: &'a Value, task_id: &str) -> Option<&'a Value> {
    let project =
        values(snapshot, "tasks").find(|task| task["id"] == task_id)?["projectId"].as_str()?;
    values(snapshot, "buildRequests")
        .filter(|request| {
            request["taskId"] == task_id
                && request["projectId"] == project
                && matches!(request["status"].as_str(), Some("ready" | "planned"))
        })
        .max_by_key(|request| {
            (
                request["status"] == "ready",
                request["createdAt"].as_i64().unwrap_or(0),
            )
        })
}

// A task can be visible in a dock and an Activity view in different windows.
// Presentation belongs to this render, while modal tokens control live publication.
#[derive(Clone, Default)]
pub(crate) struct WatchViewport {
    width: Rc<std::cell::Cell<Pixels>>,
    scroll: ScrollHandle,
}

pub(super) enum WatchSurface {
    Dock,
    Activity(WatchViewport, Option<crate::activity_grid::OpenChat>),
}

#[derive(Default)]
pub(super) struct WatcherState {
    pub enabled: bool,
    pub(super) modal_open: bool,
    modal_generation: u64,
    modal_sparkles: Option<Entity<crate::activity_sparkles::SparkleField>>,
    modal_tokens: std::collections::BTreeSet<u64>,
    pub(super) interject_open: bool,
    pub(super) composer_hidden: bool,
    interjection: Option<InterjectionExchange>,
    viewport: WatchViewport,
    finished_expanded: bool,
    activity_observer: Option<Subscription>,
    finished_plan_expanded: bool,
    completed_detail: Option<CompletedWatchDetail>,
    completed_reply_id: Option<String>,
    pub(super) transitioning: bool,
    pub(super) fade_in: bool,
    pub(super) transition_serial: u64,
    transition_task: Option<Task<()>>,
    cached_projection: Option<CachedWatcherProjection>,
}

/// Inputs of the last overview projection. Sources are held weakly so the cache
/// never retains a superseded publication, while a live weak pointer prevents
/// its address from being reused or mutated in place.
struct CachedWatcherProjection {
    snapshot: std::rc::Weak<Value>,
    task_id: String,
    messages: Option<std::rc::Weak<im::Vector<Rc<Value>>>>,
    records: std::sync::Weak<Vec<Value>>,
    projection: Rc<WatcherProjection>,
}

impl CachedWatcherProjection {
    fn matches(
        &self,
        snapshot: &Rc<Value>,
        task_id: &str,
        records: &std::sync::Arc<Vec<Value>>,
        messages: Option<&Rc<im::Vector<Rc<Value>>>>,
    ) -> bool {
        self.task_id == task_id
            && self
                .snapshot
                .upgrade()
                .is_some_and(|cached| Rc::ptr_eq(&cached, snapshot))
            && self
                .records
                .upgrade()
                .is_some_and(|cached| std::sync::Arc::ptr_eq(&cached, records))
            && match (&self.messages, messages) {
                (None, None) => true,
                (Some(cached), Some(messages)) => cached
                    .upgrade()
                    .is_some_and(|cached| Rc::ptr_eq(&cached, messages)),
                _ => false,
            }
    }

    /// An active task's age follows the wall clock, not any cached input.
    fn refresh_duration(&mut self, snapshot: &Value) {
        if !active(&self.projection.status) {
            return;
        }
        let task_id = self.task_id.as_str();
        let duration = values(snapshot, "tasks")
            .find(|task| task["id"] == task_id)
            .map(task_duration)
            .unwrap_or_default();
        if self.projection.duration != duration {
            Rc::make_mut(&mut self.projection).duration = duration;
        }
    }
}

impl WatcherState {
    fn projection(
        &mut self,
        snapshot: &Rc<Value>,
        task_id: &str,
        records: &std::sync::Arc<Vec<Value>>,
        messages: Option<&Rc<im::Vector<Rc<Value>>>>,
    ) -> Rc<WatcherProjection> {
        if let Some(cached) = self
            .cached_projection
            .as_mut()
            .filter(|cached| cached.matches(snapshot, task_id, records, messages))
        {
            cached.refresh_duration(snapshot);
            return cached.projection.clone();
        }
        let projection = Rc::new(match messages {
            Some(messages) => WatcherProjection::new(snapshot, task_id, records, &**messages),
            None => WatcherProjection::new(snapshot, task_id, records, &[]),
        });
        self.cached_projection = Some(CachedWatcherProjection {
            snapshot: Rc::downgrade(snapshot),
            task_id: task_id.to_owned(),
            messages: messages.map(Rc::downgrade),
            records: std::sync::Arc::downgrade(records),
            projection: projection.clone(),
        });
        projection
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CompletedWatchDetail {
    Plan,
    Goal,
    Activity,
}

#[derive(Clone, Debug)]
struct InterjectionExchange {
    text: String,
    wire_text: String,
    known_message_ids: Vec<String>,
    assistant_baseline: Vec<(String, String, String)>,
    known_queue_ids: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
struct InterjectionProjection {
    status: String,
    response_id: Option<String>,
    response_text: Option<String>,
}

impl InterjectionExchange {
    fn capture<'a>(
        text: String,
        wire_text: String,
        snapshot: &Value,
        messages: impl IntoIterator<Item = &'a Rc<Value>> + Copy,
    ) -> Self {
        Self {
            text,
            wire_text,
            known_message_ids: messages
                .into_iter()
                .map(|message| field(message, "id"))
                .collect(),
            assistant_baseline: messages
                .into_iter()
                .filter(|message| field(message, "role") == "assistant")
                .map(|message| {
                    (
                        field(message, "id"),
                        field(message, "text"),
                        field(message, "streamStatus"),
                    )
                })
                .collect(),
            known_queue_ids: values(snapshot, "queuedMessages")
                .map(|message| field(message, "id"))
                .collect(),
        }
    }

    fn project<'a, M>(
        &self,
        snapshot: &Value,
        task_id: &str,
        messages: M,
    ) -> InterjectionProjection
    where
        M: IntoIterator<Item = &'a Rc<Value>> + Copy,
        M::IntoIter: DoubleEndedIterator,
    {
        let queued = values(snapshot, "queuedMessages")
            .filter(|message| {
                message["taskId"] == task_id
                    && field(message, "text") == self.wire_text
                    && !self.known_queue_ids.contains(&field(message, "id"))
            })
            .last();
        let acknowledged = messages.into_iter().any(|message| {
            field(message, "role") == "user"
                && field(message, "senderAgentId").is_empty()
                && field(message, "text") == self.wire_text
                && !self.known_message_ids.contains(&field(message, "id"))
        });
        let response = acknowledged
            .then(|| {
                messages.into_iter().rev().find(|message| {
                    if field(message, "role") != "assistant" {
                        return false;
                    }
                    let id = field(message, "id");
                    let text = field(message, "text");
                    let stream_status = field(message, "streamStatus");
                    self.assistant_baseline.iter().all(|baseline| {
                        baseline.0 != id || baseline.1 != text || baseline.2 != stream_status
                    })
                })
            })
            .flatten();
        let (response_id, response_text) = response
            .map(|message| (Some(field(message, "id")), Some(field(message, "text"))))
            .unwrap_or_default();
        let status = if let Some(message) = response {
            if field(message, "streamStatus") == "streaming" {
                "Receiving reply…".into()
            } else {
                "Reply received".into()
            }
        } else if acknowledged {
            "Steered · waiting for reply…".into()
        } else if let Some(queued) = queued {
            match field(queued, "status").as_str() {
                "sending" if field(queued, "origin") == "steering" => {
                    "Steering into the current turn…".into()
                }
                "queued" => "Steer unavailable · queued for the next turn".into(),
                "error" => queued["error"]
                    .as_str()
                    .filter(|error| !error.trim().is_empty())
                    .unwrap_or("The steer could not be sent.")
                    .to_owned(),
                _ => "Sending steer…".into(),
            }
        } else {
            "Sending steer…".into()
        };
        InterjectionProjection {
            status,
            response_id,
            response_text,
        }
    }
}

fn values<'a>(snapshot: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    snapshot[key].as_array().into_iter().flatten()
}
fn at(value: &Value, key: &str) -> i64 {
    value[key].as_i64().unwrap_or_default()
}
fn active(status: &str) -> bool {
    matches!(
        status,
        "running" | "queued" | "pending" | "starting" | "in_progress"
    )
}
fn status_label(status: &str) -> &str {
    match status {
        "running" | "in_progress" => "Running",
        "completed" | "succeeded" => "Completed",
        "error" | "failed" => "Failed",
        "interrupted" | "cancelled" => "Stopped",
        "queued" | "pending" | "starting" => "Queued",
        "blocked" => "Blocked",
        "idle" => "Idle",
        _ => "Unknown",
    }
}
fn mix_rgb(base: u32, color: u32, amount: f32) -> u32 {
    let channel = |shift: u32| {
        let base = ((base >> shift) & 0xff) as f32;
        let color = ((color >> shift) & 0xff) as f32;
        (base * (1. - amount) + color * amount).round() as u32
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}
fn event_time(event: &Value) -> String {
    crate::timestamps::local_datetime(at(event, "createdAt"))
        .map(|time| time.format("%H:%M:%S").to_string())
        .unwrap_or_default()
}

fn watcher_activity_icon(kind: &str) -> IconName {
    match kind.to_ascii_lowercase().as_str() {
        "tool" => IconName::Wrench,
        "computer" | "computer_image" => IconName::Monitor,
        "usage" => IconName::Activity,
        "reasoning" | "jevdecision" => IconName::Brain,
        "subagent" => IconName::Bot,
        "output" => IconName::FileText,
        "agent_progress" | "message" | "collaboration" => IconName::MessageSquare,
        "mail" => IconName::Mail,
        "goal" => IconName::Goal,
        "error" | "warning" => IconName::TriangleAlert,
        "status" => IconName::CircleDot,
        "schedule" => IconName::Clock,
        _ => IconName::Activity,
    }
}

fn compact_activity_text(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() > 180 {
        format!("{}…", text.chars().take(179).collect::<String>())
    } else {
        text
    }
}

fn detail_text(value: &Value, keys: &[&str], depth: usize) -> Option<String> {
    if depth > 6 {
        return None;
    }
    match value {
        Value::String(text) => {
            let text = text.trim();
            if text.is_empty() {
                return None;
            }
            if text.len() <= 256 * 1024
                && (text.starts_with('{') || text.starts_with('['))
                && let Ok(nested) = serde_json::from_str::<Value>(text)
            {
                return detail_text(&nested, keys, depth + 1);
            }
            Some(compact_activity_text(text))
        }
        Value::Array(values) => values
            .iter()
            .find_map(|value| detail_text(value, keys, depth + 1)),
        Value::Object(object) => keys
            .iter()
            .filter_map(|key| object.get(*key))
            .find_map(|value| detail_text(value, keys, depth + 1))
            .or_else(|| {
                [
                    "detail",
                    "payload",
                    "activity",
                    "update",
                    "input",
                    "arguments",
                    "search_query",
                    "image_query",
                    "open",
                    "find",
                    "questions",
                    "result",
                    "output",
                    "data",
                    "item",
                ]
                .iter()
                .filter_map(|key| object.get(*key))
                .find_map(|value| detail_text(value, keys, depth + 1))
            }),
        _ => None,
    }
}

fn watcher_event_detail(event: &Value) -> Value {
    let parsed = super::run_activity::parsed_event_detail(event);
    if parsed.is_null() {
        let raw = field(event, "detail");
        if raw.trim().is_empty() {
            Value::Null
        } else {
            Value::String(raw)
        }
    } else {
        parsed
    }
}

fn number_at(value: &Value, pointers: &[&str]) -> Option<f64> {
    pointers
        .iter()
        .filter_map(|pointer| value.pointer(pointer))
        .find_map(Value::as_f64)
        .filter(|value| value.is_finite() && *value >= 0.)
}

fn grouped_integer(value: f64) -> String {
    let digits = format!("{:.0}", value);
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(character);
    }
    grouped
}

fn watcher_usage_text(event: &Value) -> Option<String> {
    let detail = watcher_event_detail(event);
    let context_used = number_at(&detail, &["/usage/used", "/used"]);
    let context_size = number_at(&detail, &["/usage/size", "/size"]);
    if let Some(used) = context_used {
        if let Some(size) = context_size.filter(|size| *size > 0.) {
            return Some(format!(
                "{} / {} context ({:.0}%)",
                grouped_integer(used),
                grouped_integer(size),
                (used / size * 100.).clamp(0., 999.)
            ));
        }
        return Some(format!("{} context used", grouped_integer(used)));
    }
    let input = number_at(
        &detail,
        &[
            "/input_tokens",
            "/inputTokens",
            "/input",
            "/tokens/input",
            "/tokens/input_tokens",
            "/usage/input_tokens",
            "/usage/inputTokens",
        ],
    );
    let output = number_at(
        &detail,
        &[
            "/output_tokens",
            "/outputTokens",
            "/output",
            "/tokens/output",
            "/tokens/output_tokens",
            "/usage/output_tokens",
            "/usage/outputTokens",
        ],
    );
    let reasoning = number_at(
        &detail,
        &[
            "/reasoning_tokens",
            "/reasoningTokens",
            "/tokens/reasoning",
            "/tokens/reasoning_tokens",
            "/usage/reasoning_tokens",
        ],
    );
    let total = number_at(
        &detail,
        &[
            "/total_tokens",
            "/totalTokens",
            "/total",
            "/tokens/total",
            "/tokens/total_tokens",
            "/usage/total_tokens",
            "/usage/totalTokens",
        ],
    );
    let cost = number_at(
        &detail,
        &["/cost", "/cost_usd", "/total_cost_usd", "/usage/cost"],
    );
    let mut parts = Vec::new();
    if let Some(value) = input {
        parts.push(format!("{} input", grouped_integer(value)));
    }
    if let Some(value) = output {
        parts.push(format!("{} output", grouped_integer(value)));
    }
    if let Some(value) = reasoning.filter(|value| *value > 0.) {
        parts.push(format!("{} reasoning", grouped_integer(value)));
    }
    if parts.is_empty()
        && let Some(value) = total
    {
        parts.push(format!("{} tokens", grouped_integer(value)));
    }
    if let Some(value) = cost {
        let precision = if value >= 0.01 { 2 } else { 4 };
        parts.push(format!("${value:.precision$}"));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

fn watcher_decision_text(event: &Value) -> Option<String> {
    let detail = watcher_event_detail(event);
    let response = detail.get("response")?;
    let candidate = response.get("candidateId").and_then(Value::as_str);
    let outcome = response.get("outcome").and_then(Value::as_str);
    let reason = response.get("reason").and_then(Value::as_str);
    let confidence = response.get("confidence").and_then(Value::as_f64);
    let selection = outcome.map(str::to_owned).or_else(|| {
        candidate.map(|candidate| {
            detail
                .get("labels")
                .and_then(|labels| labels.get(candidate))
                .and_then(Value::as_str)
                .unwrap_or(candidate)
                .to_owned()
        })
    });
    let mut parts = vec!["System One".to_owned()];
    if candidate == Some("abstain") {
        parts.push("abstained".to_owned());
        if let Some(reason) = reason {
            parts.push(reason.to_owned());
        }
    } else if let Some(selection) = selection {
        parts.push(selection);
        if let Some(confidence) = confidence {
            parts.push(format!("{:.0}% confidence", confidence * 100.));
        }
    } else if let Some(reason) = reason {
        parts.push(reason.to_owned());
    } else {
        return None;
    }
    Some(compact_activity_text(&parts.join(" · ")))
}

fn friendly_tool_name(value: &str) -> String {
    let value = value.rsplit("__").next().unwrap_or(value);
    let words = value
        .replace(['_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut characters = words.chars();
    characters
        .next()
        .map(|first| first.to_uppercase().collect::<String>() + characters.as_str())
        .unwrap_or_default()
}

// Project nested multi-tool envelopes without exposing the transport JSON or
// evaluating Code Mode source. Raw, redacted diagnostics remain in Activity detail.
fn nested_tool_actions(value: &Value, depth: usize, actions: &mut Vec<String>) {
    if depth > 8 || actions.len() >= 8 {
        return;
    }
    match value {
        Value::String(text) if text.len() <= 256 * 1024 => {
            if let Ok(value) = serde_json::from_str::<Value>(text) {
                nested_tool_actions(&value, depth + 1, actions);
            } else if text.contains("tools.") {
                nested_tool_actions(&serde_json::json!({"code":text}), depth + 1, actions);
            }
        }
        Value::Array(values) => {
            for value in values {
                nested_tool_actions(value, depth + 1, actions);
            }
        }
        Value::Object(object) => {
            if let Some(name) = ["recipient_name", "tool_name", "name"]
                .iter()
                .find_map(|key| object.get(*key).and_then(Value::as_str))
                .filter(|name| name.contains('.') || name.contains("__") || name.contains('_'))
            {
                let detail = object
                    .get("parameters")
                    .or_else(|| object.get("arguments"))
                    .or_else(|| object.get("input"))
                    .cloned()
                    .unwrap_or(Value::Null);
                let event =
                    serde_json::json!({"kind":"tool", "title":name, "detail":detail.to_string()});
                let action = watcher_tool_text(&event);
                if !actions.contains(&action) {
                    actions.push(action);
                }
                return;
            }
            if let Some(code) = object.get("code").and_then(Value::as_str) {
                // Only inspect literal tool identifiers, never execute source or
                // pretend that its commands have completed successfully.
                for tail in code.split("tools.").skip(1) {
                    let name: String = tail
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                        .collect();
                    if !name.is_empty() {
                        let event = serde_json::json!({"kind":"tool", "title":name});
                        let action = super::run_activity::tool_intent(&event);
                        let action = if action == "Used a tool" {
                            friendly_tool_name(&name)
                        } else {
                            action
                        };
                        if !actions.contains(&action) && actions.len() < 8 {
                            actions.push(action);
                        }
                    }
                }
                if actions.is_empty() {
                    actions.push("Ran code".to_owned());
                }
                return;
            }
            for key in [
                "detail",
                "payload",
                "update",
                "input",
                "rawInput",
                "arguments",
                "tool_uses",
                "tool_calls",
                "toolUses",
                "toolCalls",
                "calls",
                "tools",
                "function",
                "content",
            ] {
                if let Some(value) = object.get(key) {
                    nested_tool_actions(value, depth + 1, actions);
                }
            }
        }
        _ => {}
    }
}

pub(super) fn voice_activity_text(snapshot: &Value, task_id: &str) -> Option<String> {
    let user_at = values(snapshot, "messages")
        .filter(|m| m["taskId"] == task_id && m["role"] == "user")
        .filter_map(|m| m["createdAt"].as_i64())
        .max()?;
    let event = values(snapshot, "events")
        .filter(|e| {
            e["taskId"] == task_id
                && e["kind"] == "tool"
                && e["createdAt"].as_i64().unwrap_or_default() >= user_at
        })
        .max_by_key(|e| e["createdAt"].as_i64().unwrap_or_default())?;
    Some(watcher_tool_text(event))
}

fn watcher_tool_text(event: &Value) -> String {
    let mut actions = Vec::new();
    nested_tool_actions(&watcher_event_detail(event), 0, &mut actions);
    if !actions.is_empty() {
        return compact_activity_text(&actions.join(" · "));
    }

    let title = compact_activity_text(&field(event, "title"));
    if matches!(title.as_str(), "functions.exec" | "exec") {
        return "Ran code".to_owned();
    }
    let intent = super::run_activity::tool_intent(event);
    let mut preview = super::run_activity::process_tool_preview(std::slice::from_ref(event))
        .unwrap_or_else(|| intent.clone());
    if preview == intent || preview == "Used a tool" {
        let detail = watcher_event_detail(event);
        if let Some(argument) = detail_text(
            &detail,
            &[
                "cmd",
                "command",
                "path",
                "file_path",
                "query",
                "q",
                "pattern",
                "url",
                "title",
                "question",
                "objective",
                "message",
                "prompt",
            ],
            0,
        ) {
            preview = argument;
        }
    }
    if preview != intent && preview != "Used a tool" {
        let text = match intent.as_str() {
            "Ran a command" => format!("Ran {preview}"),
            "Read a file" => format!("Read {preview}"),
            "Edited a file" => format!("Edited {preview}"),
            "Searched the web" | "Searched files" => format!("Searched for {preview}"),
            "Fetched a web page" => format!("Fetched {preview}"),
            "Listed files" => format!("Listed {preview}"),
            "Started an agent" => format!("Started agent: {preview}"),
            "Used a tool" => {
                let name = friendly_tool_name(&title);
                if name.is_empty() || name.eq_ignore_ascii_case("tool activity") {
                    preview
                } else {
                    format!("{name} · {preview}")
                }
            }
            _ => format!("{intent} · {preview}"),
        };
        return compact_activity_text(&text);
    }
    if intent != "Used a tool" {
        intent
    } else if !title.is_empty()
        && !matches!(
            title.to_ascii_lowercase().as_str(),
            "tool activity" | "sub-agent activity"
        )
    {
        title
    } else {
        intent
    }
}

fn watcher_activity_text(event: &Value) -> String {
    let kind = field(event, "kind");
    let title = compact_activity_text(&field(event, "title"));
    let detail = watcher_event_detail(event);
    let projected = match kind.to_ascii_lowercase().as_str() {
        "tool" | "subagent" => Some(watcher_tool_text(event)),
        "usage" => watcher_usage_text(event),
        "jevdecision" => watcher_decision_text(event),
        "reasoning" => detail_text(&detail, &["summary", "text", "thinking", "reasoning"], 0),
        "computer" | "computer_image" => {
            detail_text(&detail, &["summary", "context", "action", "url"], 0)
        }
        "output" => detail_text(&detail, &["text", "content", "summary"], 0),
        "error" | "warning" => detail_text(&detail, &["message", "error", "detail", "summary"], 0)
            .map(|detail| {
                if title.is_empty() || title.eq_ignore_ascii_case(&detail) {
                    detail
                } else {
                    format!("{title} · {detail}")
                }
            }),
        "goal" => detail_text(&detail, &["objective", "goal", "summary", "text"], 0),
        _ => None,
    };
    projected
        .filter(|text| !text.is_empty())
        .or_else(|| (!title.is_empty()).then_some(title))
        .unwrap_or_else(|| "Activity update".to_owned())
}

fn agent_duration(record: &Value) -> String {
    let started = at(record, "createdAt");
    let ended = if active(&field(record, "status")) {
        chrono::Utc::now().timestamp_millis()
    } else {
        at(record, "updatedAt").max(started)
    };
    let seconds = ended.saturating_sub(started).max(0) / 1_000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}
/// Task lifetime, explicitly labelled so an old chat is not a days-long turn.
fn task_duration(task: &Value) -> String {
    let started = at(task, "createdAt");
    if started <= 0 {
        return String::new();
    }
    let ended = if active(&field(task, "status")) {
        chrono::Utc::now().timestamp_millis()
    } else {
        at(task, "updatedAt").max(started)
    };
    let seconds = ended.saturating_sub(started).max(0) / 1_000;
    let elapsed = if seconds >= 86_400 {
        format!("{}d {}h", seconds / 86_400, seconds % 86_400 / 3_600)
    } else if seconds >= 3_600 {
        format!("{}h {}m", seconds / 3_600, seconds % 3_600 / 60)
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    };
    format!("Task age {elapsed}")
}

// Intrinsic heights are shared only among Watch panes in the same window.
// The measured child never receives the shared minimum, so shrinking content
// can shrink the row again instead of feeding the old height back into itself.
struct WatchCardMeasurement {
    window: gpui_kit::WindowId,
    owner: WeakEntity<ChatPane>,
    height: Pixels,
}
thread_local! {
    static WATCH_CARD_HEIGHTS: std::cell::RefCell<Vec<WatchCardMeasurement>> = const { std::cell::RefCell::new(Vec::new()) };
}
fn watcher_plan_height(window: &Window) -> Pixels {
    let id = window.window_handle().window_id();
    WATCH_CARD_HEIGHTS.with(|entries| {
        entries
            .borrow()
            .iter()
            .filter(|entry| entry.window == id)
            .map(|entry| entry.height)
            .fold(px(0.), Pixels::max)
    })
}
fn forget_watch_card(owner: &WeakEntity<ChatPane>, cx: &mut App) {
    WATCH_CARD_HEIGHTS.with(|entries| {
        let mut entries = entries.borrow_mut();
        entries.retain(|entry| &entry.owner != owner);
        for entry in entries.iter() {
            if let Some(pane) = entry.owner.upgrade() {
                cx.notify(pane.entity_id());
            }
        }
    });
}
fn measure_watch_card(
    owner: WeakEntity<ChatPane>,
    height: Pixels,
    window: &mut Window,
    cx: &mut App,
) {
    let id = window.window_handle().window_id();
    window.defer(cx, move |_, cx| {
        WATCH_CARD_HEIGHTS.with(|entries| {
            let mut entries = entries.borrow_mut();
            let before = entries
                .iter()
                .filter(|entry| entry.window == id)
                .map(|entry| entry.height)
                .fold(px(0.), Pixels::max);
            entries.retain(|entry| {
                entry
                    .owner
                    .upgrade()
                    .is_some_and(|pane| pane.read(cx).watcher.enabled)
            });
            if let Some(entry) = entries.iter_mut().find(|entry| entry.owner == owner) {
                entry.window = id;
                entry.height = height;
            } else if owner.upgrade().is_some() {
                entries.push(WatchCardMeasurement {
                    window: id,
                    owner,
                    height,
                });
            }
            let after = entries
                .iter()
                .filter(|entry| entry.window == id)
                .map(|entry| entry.height)
                .fold(px(0.), Pixels::max);
            if (after - before).abs() >= px(0.5) {
                for entry in entries.iter().filter(|entry| entry.window == id) {
                    if let Some(pane) = entry.owner.upgrade() {
                        cx.notify(pane.entity_id());
                    }
                }
            }
        });
    });
}

/// Only a settled local answer from the current turn belongs in completed Watch.
fn watcher_final_reply<'a>(
    status: &str,
    task_id: &str,
    latest_user_at: Option<i64>,
    messages: impl IntoIterator<Item = &'a Rc<Value>> + Copy,
) -> Option<Rc<Value>> {
    if !matches!(
        status,
        "idle" | "completed" | "succeeded" | "failed" | "error" | "blocked"
    ) {
        return None;
    }
    let scoped = |message: &Value| message["taskId"].as_str() == Some(task_id);
    let latest_user_at = latest_user_at
        .into_iter()
        .chain(
            messages
                .into_iter()
                .filter(|message| scoped(message) && message["role"] == "user")
                .map(|message| at(message, "createdAt")),
        )
        .max()?;
    let answer = messages
        .into_iter()
        .filter(|message| {
            scoped(message)
                && message["role"] == "assistant"
                && field(message, "senderAgentId").is_empty()
                && field(message, "collaborationId").is_empty()
                && matches!(field(message, "phase").as_str(), "" | "final_answer")
                && at(message, "createdAt") >= latest_user_at
        })
        .max_by_key(|message| at(message, "createdAt"))?;
    (field(answer, "streamStatus") != "streaming" && !field(answer, "text").trim().is_empty())
        .then(|| answer.clone())
}

/// One overview activity candidate. The greatest rank is the least recent row
/// (ties keep source order), so a bounded max-heap evicts it first.
struct RecentEvent<'a> {
    rank: (std::cmp::Reverse<i64>, usize),
    event: &'a Value,
}
impl PartialEq for RecentEvent<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.rank == other.rank
    }
}
impl Eq for RecentEvent<'_> {}
impl PartialOrd for RecentEvent<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for RecentEvent<'_> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.rank.cmp(&other.rank)
    }
}

#[derive(Clone, Debug)]
struct WatcherProjection {
    plan: Option<Value>,
    /// True only while this chat has a plan the agent is still working through.
    /// A finished plan never occupies the plan card; it stays a disclosure below
    /// the task summary so the surface keeps describing work in progress.
    plan_active: bool,
    finished_plan: Option<Value>,
    title: String,
    provider: String,
    model: String,
    duration: String,
    request: Option<String>,
    final_reply: Option<Rc<Value>>,
    completion_failed: bool,
    agents: Vec<Value>,
    running_agents: usize,
    status: String,
    progress: Option<String>,
    latest_tool: Option<String>,
    activity: Vec<Value>,
    attention: usize,
}

impl WatcherProjection {
    fn new<'a>(
        snapshot: &Value,
        task_id: &str,
        records: &[Value],
        messages: impl IntoIterator<Item = &'a Rc<Value>> + Copy,
    ) -> Self {
        let task = values(snapshot, "tasks")
            .find(|task| task["id"] == task_id)
            .cloned();
        let status = task
            .as_ref()
            .map(|task| field(task, "status"))
            .unwrap_or_default();
        let user_at = if snapshot.get("nativeMessageContext").is_some() {
            snapshot["nativeMessageContext"][task_id]["latestUserAt"].as_i64()
        } else {
            values(snapshot, "messages")
                .filter(|row| row["taskId"] == task_id && row["role"] == "user")
                .map(|row| at(row, "createdAt"))
                .max()
        };
        let plan = values(snapshot, "workPlans")
            .filter(|plan| plan["taskId"] == task_id)
            .max_by_key(|plan| {
                (
                    plan["status"] == "active",
                    at(plan, "updatedAt"),
                    at(plan, "createdAt"),
                )
            })
            .cloned();
        let plan_active = plan.as_ref().is_some_and(|plan| plan["status"] == "active");
        let finished_plan = values(snapshot, "workPlans")
            .filter(|plan| plan["taskId"] == task_id && plan["status"] != "active")
            .max_by_key(|plan| (at(plan, "updatedAt"), at(plan, "createdAt")))
            .cloned();
        // The summary describes what this chat is doing now, so it is the latest
        // request the owner sent. Delegated and steered peer traffic is not it.
        let request = messages
            .into_iter()
            .filter(|message| {
                field(message, "role") == "user"
                    && field(message, "senderAgentId").is_empty()
                    && !field(message, "text").trim().is_empty()
            })
            .max_by_key(|message| at(message, "createdAt"))
            .map(|message| {
                field(message, "text")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .filter(|text| !text.is_empty());
        // Keep the plan's team visible across turns, including results. Always
        // retain still-active children even if they started before this plan.
        let since = plan
            .as_ref()
            .map(|plan| at(plan, "createdAt"))
            .unwrap_or(user_at.unwrap_or_default());
        let mut agents: Vec<_> = records
            .iter()
            .filter(|record| {
                active(&field(record, "status"))
                    || at(record, "updatedAt").max(at(record, "createdAt")) >= since
            })
            .cloned()
            .collect();
        agents.sort_by_key(|record| {
            (
                !active(&field(record, "status")),
                at(record, "createdAt"),
                field(record, "id"),
            )
        });
        let running_agents = agents
            .iter()
            .filter(|record| active(&field(record, "status")))
            .count();
        let final_reply = watcher_final_reply(&status, task_id, user_at, messages);
        // Live Watch needs only eight rows. Retain more only when the user can
        // open the completed card's Activity detail.
        let activity_limit = if final_reply.is_some() { 200 } else { 8 };
        // (createdAt, title) of the latest event; later rows win ties.
        let mut progress: Option<(i64, Option<&str>)> = None;
        let mut latest_tool: Option<(i64, Option<&str>)> = None;
        let mut recent = std::collections::BinaryHeap::with_capacity(activity_limit);
        if let Some(start) = user_at {
            for (index, event) in values(snapshot, "events").enumerate() {
                if event["taskId"] != task_id {
                    continue;
                }
                let created_at = at(event, "createdAt");
                if created_at < start {
                    continue;
                }
                let latest = match event["kind"].as_str() {
                    Some("agent_progress") => Some(&mut progress),
                    Some("tool" | "computer") => Some(&mut latest_tool),
                    _ => None,
                };
                if let Some(latest) = latest
                    && latest.is_none_or(|(latest_at, _)| created_at >= latest_at)
                {
                    *latest = Some((created_at, event["title"].as_str()));
                }
                let candidate = RecentEvent {
                    rank: (std::cmp::Reverse(created_at), index),
                    event,
                };
                if recent.len() < activity_limit {
                    recent.push(candidate);
                } else if let Some(mut oldest) = recent.peek_mut()
                    && candidate < *oldest
                {
                    *oldest = candidate;
                }
            }
        }
        // Only the retained rows are cloned, newest first.
        let activity: Vec<Value> = recent
            .into_sorted_vec()
            .into_iter()
            .map(|recent| recent.event.clone())
            .collect();
        let shown_title = |latest: Option<(i64, Option<&str>)>| {
            latest
                .and_then(|(_, title)| title)
                .filter(|title| !title.trim().is_empty())
                .map(str::to_owned)
        };
        let progress = shown_title(progress);
        let latest_tool = shown_title(latest_tool);
        let last_turn_status = activity
            .iter()
            .find(|event| field(event, "kind") == "status")
            .map(|event| field(event, "title"));
        let completion_failed = matches!(status.as_str(), "failed" | "error" | "blocked")
            || last_turn_status.as_deref() == Some("turn.failed");
        let attention = values(snapshot, "approvalRequests")
            .filter(|request| request["taskId"] == task_id && request["status"] == "pending")
            .count();
        Self {
            plan,
            plan_active,
            finished_plan,
            title: task
                .as_ref()
                .map(|task| {
                    crate::task_identity::title(task, messages.into_iter().map(Rc::as_ref))
                })
                .unwrap_or_default(),
            provider: task
                .as_ref()
                .map(|task| field(task, "provider"))
                .unwrap_or_default(),
            model: task
                .as_ref()
                .map(|task| field(task, "model"))
                .unwrap_or_default(),
            duration: task.as_ref().map(task_duration).unwrap_or_default(),
            request,
            final_reply,
            completion_failed,
            agents,
            running_agents,
            status,
            progress,
            latest_tool,
            activity,
            attention,
        }
    }
}

impl ChatPane {
    pub(super) fn watcher_has_active_work(&self) -> bool {
        let task_id = self.task_id();
        values(&self.snapshot, "tasks")
            .any(|task| task["id"] == task_id && active(&field(task, "status")))
            || values(&self.snapshot, "workPlans")
                .any(|plan| plan["taskId"] == task_id && plan["status"] == "active")
    }
    pub(crate) fn begin_activity_watch_modal(&mut self, cx: &mut Context<Self>) -> u64 {
        // A retained chat may have accumulated updates while its dock was hidden.
        self.apply_deferred_publication(cx);
        self.watcher.modal_generation = self.watcher.modal_generation.wrapping_add(1);
        self.watcher
            .modal_tokens
            .insert(self.watcher.modal_generation);
        self.watcher.modal_open = true;
        self.activity
            .update(cx, |activity, cx| activity.set_watch_mode(true, cx));
        cx.notify();
        self.watcher.modal_generation
    }
    pub(crate) fn release_activity_watch_modal(&mut self, generation: u64, cx: &mut Context<Self>) {
        if !self.watcher.modal_tokens.remove(&generation) {
            return;
        }
        self.watcher.modal_open = !self.watcher.modal_tokens.is_empty();
        if !self.watcher.modal_open {
            self.watcher.interject_open = false;
            self.watcher.modal_sparkles = None;
        }
        self.activity.update(cx, |activity, cx| {
            activity.set_watch_mode(self.watcher.modal_open || self.watcher.enabled, cx)
        });
        cx.notify();
    }
    pub(crate) fn render_activity_watch_modal(
        &mut self,
        viewport: WatchViewport,
        open_chat: Option<crate::activity_grid::OpenChat>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = design::palette(&self.snapshot, window.appearance());
        let ratio = self.snapshot["settings"]["interfaceFontSize"]
            .as_f64()
            .unwrap_or(14.)
            .clamp(8., 32.) as f32
            / 14.;
        let inset = match field(&self.snapshot["settings"], "interfaceDensity").as_str() {
            "tight" => space::TIGHT,
            "spacious" => space::SECTION,
            _ => space::INSET,
        };
        self.activity.update(cx, |activity, cx| {
            activity.set_appearance(palette, ratio, inset, cx);
            activity.set_watch_mode(true, cx);
        });
        let form = self.render_user_questions(window, cx);
        let surface = WatchSurface::Activity(viewport, open_chat);
        self.render_watcher(palette, Some(form), surface, window, cx)
    }
    /// Overview navigation always opens Watch, including during an outgoing animation.
    pub(crate) fn open_watcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.conversation.read(cx).presented() {
            self.conversation.update(cx, |voice, cx| voice.end(cx));
        }
        if self.watcher.enabled && !self.watcher.transitioning {
            return;
        }
        self.watcher.transition_task = None;
        self.watcher.transition_serial = self.watcher.transition_serial.wrapping_add(1);
        self.watcher.transitioning = false;
        self.watcher.fade_in = false;
        self.watcher.enabled = true;
        window.focus(&self.focus, cx);
        self.slash.update(cx, |slash, cx| {
            slash.handle_action(crate::slash_palette::PaletteAction::Dismiss, cx);
        });
        cx.notify();
    }

    /// Save the requested mode during the outgoing half of a mode animation.
    pub(crate) fn persisted_watch_mode(&self) -> bool {
        if self.watcher.transitioning && !self.watcher.fade_in {
            !self.watcher.enabled
        } else {
            self.watcher.enabled
        }
    }

    /// Layout restoration settles both directions without changing keyboard focus.
    pub(crate) fn restore_watch_mode(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.watcher.transition_task = None;
        self.watcher.transition_serial = self.watcher.transition_serial.wrapping_add(1);
        self.watcher.transitioning = false;
        self.watcher.fade_in = false;
        self.watcher.enabled = enabled;
        self.watcher.interject_open = false;
        if !enabled {
            forget_watch_card(&cx.weak_entity(), cx);
        }
        self.activity.update(cx, |activity, cx| {
            activity.set_watch_mode(enabled || self.watcher.modal_open, cx);
        });
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn watcher_is_open(&self) -> bool {
        self.watcher.enabled
    }

    pub(super) fn toggle_watcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.conversation.read(cx).presented() {
            self.conversation.update(cx, |voice, cx| voice.end(cx));
            window.focus(&self.composer.read(cx).focus_handle(cx), cx);
            return;
        }
        if self.watcher.transitioning {
            return;
        }
        let target = !self.watcher.enabled;
        if !target {
            self.watcher.interject_open = false;
        }
        self.watcher.transitioning = true;
        self.watcher.fade_in = false;
        self.watcher.transition_serial = self.watcher.transition_serial.wrapping_add(1);
        if target {
            window.focus(&self.focus, cx);
            self.slash.update(cx, |slash, cx| {
                slash.handle_action(crate::slash_palette::PaletteAction::Dismiss, cx);
            });
        } else if self.pending_tool_approval().is_some() {
            self.approval_popup_open = true;
            window.focus(&self.approval_focus, cx);
        } else {
            window.focus(&self.composer.read(cx).focus_handle(cx), cx);
        }
        self.watcher.transition_task = Some(cx.spawn(async move |pane, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            if pane
                .update(cx, |pane, cx| {
                    pane.watcher.enabled = target;
                    if !target {
                        forget_watch_card(&cx.weak_entity(), cx);
                    }
                    pane.watcher.fade_in = true;
                    cx.notify();
                })
                .is_err()
            {
                return;
            }
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let _ = pane.update(cx, |pane, cx| {
                pane.watcher.transitioning = false;
                pane.watcher.fade_in = false;
                pane.watcher.transition_task = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn send_watcher_interjection(&mut self, cx: &mut Context<Self>) {
        if self.busy
            || self.has_pending_user_question()
            || self.is_performance_fixture()
            || self.attachments.read(cx).pending()
        {
            return;
        }
        let text = self.composer.read(cx).value().to_string();
        let attachment_ids = self.attachments.read(cx).ids();
        if text.trim().is_empty() && attachment_ids.is_empty() {
            return;
        }
        let wire_text = chat_slash::literal_prompt(&text);
        let empty = im::Vector::new();
        let messages = self
            .transcripts
            .get(&self.task_id())
            .map_or(&empty, |state| &*state.messages);
        self.watcher.interjection = Some(InterjectionExchange::capture(
            text,
            wire_text,
            &self.snapshot,
            messages,
        ));
        self.slash.update(cx, |slash, cx| {
            slash.handle_action(crate::slash_palette::PaletteAction::Dismiss, cx);
        });
        self.send_with_delivery_mode(Some("steer"), false, cx);
        cx.notify();
    }

    /// Read-only summary of the watched task, shown in the plan slot whenever
    /// this chat has no plan in progress. A finished plan stays reachable below
    /// it as a disclosure so nothing already delivered is hidden away.
    fn render_watcher_task_summary(
        &mut self,
        state: &WatcherProjection,
        palette: design::Palette,
        ratio: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = if state.title.trim().is_empty() {
            "Untitled task".to_owned()
        } else {
            state.title.clone()
        };
        let status = status_label(&state.status);
        let mut meta = vec![status.to_owned()];
        if !state.duration.is_empty() {
            meta.push(state.duration.clone());
        }
        if !state.provider.is_empty() {
            meta.push(state.provider.clone());
        }
        if !state.model.is_empty() {
            meta.push(state.model.clone());
        }
        let status_color = if matches!(state.status.as_str(), "error" | "failed" | "blocked") {
            palette.err()
        } else if active(&state.status) {
            palette.accent
        } else {
            palette.muted
        };
        let request = state
            .request
            .clone()
            .unwrap_or_else(|| "No request has been sent in this chat yet.".to_owned());
        let mut surface = div()
            .id("watcher-task-summary")
            .debug_selector(|| "watcher-task-summary".into())
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(16.))
            .text_color(rgb(palette.ink))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(design::SECONDARY_TEXT_SIZE * ratio))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(palette.muted))
                                    .child("CURRENT TASK"),
                            )
                            .child(
                                div()
                                    .text_size(px(14. * ratio))
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(title),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .px(px(7.))
                            .py(px(3.))
                            .rounded(px(4.))
                            .bg(design::surface_color(palette.card))
                            .child(div().size(px(5.)).rounded_full().bg(rgb(status_color)))
                            .child(
                                div()
                                    .text_size(px(design::SECONDARY_TEXT_SIZE * ratio))
                                    .text_color(rgb(palette.muted))
                                    .child(status.to_owned()),
                            ),
                    ),
            )
            .child(
                div()
                    .font_family(design::FONT_MONO)
                    .text_size(px(design::SECONDARY_TEXT_SIZE * ratio))
                    .text_color(rgb(palette.muted))
                    .truncate()
                    .child(meta.join(" · ")),
            )
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(
                        div()
                            .text_size(px(11. * ratio))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(palette.muted))
                            .child("CURRENT REQUEST"),
                    )
                    .child(
                        div()
                            .id("watcher-task-request")
                            .debug_selector(|| "watcher-task-request".into())
                            .min_w_0()
                            .whitespace_normal()
                            .line_clamp(5)
                            .text_size(px(12. * ratio))
                            .text_color(rgb(if state.request.is_some() {
                                palette.ink
                            } else {
                                palette.muted
                            }))
                            .child(request),
                    ),
            );
        if let Some(plan) = state.finished_plan.clone() {
            let expanded = self.watcher.finished_plan_expanded;
            let items = values(&plan, "items").count();
            let done = values(&plan, "items")
                .filter(|item| item["status"] == "completed")
                .count();
            let plan_title = field(&plan, "title");
            let heading = if plan_title.trim().is_empty() {
                "Last plan".to_owned()
            } else {
                format!("Last plan · {plan_title}")
            };
            surface = surface.child(
                div()
                    .id("watcher-last-plan")
                    .debug_selector(|| "watcher-last-plan".into())
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .pt(px(4.))
                    .border_t_1()
                    .border_color(rgb(palette.line))
                    .child(
                        Button::new("watcher-last-plan-toggle")
                            .compact()
                            .xsmall()
                            .ghost()
                            .justify_start()
                            .min_w(px(24.))
                            .h(px(24.))
                            .px(px(2.))
                            .icon(
                                Icon::new(if expanded {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                })
                                .size(px(10.)),
                            )
                            .label(format!("{heading} · {done}/{items} steps"))
                            .debug_selector(|| "watcher-last-plan-toggle".into())
                            .accessibility_label(if expanded {
                                "Hide the last finished work plan"
                            } else {
                                "Show the last finished work plan"
                            })
                            .on_click(cx.listener(|pane, _, _, cx| {
                                pane.watcher.finished_plan_expanded =
                                    !pane.watcher.finished_plan_expanded;
                                cx.notify();
                            })),
                    )
                    .when(expanded, |section| {
                        section.child(
                            div()
                                .id("watcher-last-plan-card")
                                .debug_selector(|| "watcher-last-plan-card".into())
                                .w_full()
                                .min_w_0()
                                .child(crate::plans::render_plan_card(&plan, palette, ratio, true)),
                        )
                    }),
            );
        }
        surface.into_any_element()
    }

    fn render_watcher_interject_menu(
        &mut self,
        palette: design::Palette,
        ratio: f32,
        width: Pixels,
        modal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.watcher.composer_hidden {
            self.decoration_bounds.composer.set(None);
            return div()
                .w_full()
                .flex()
                .justify_center()
                .flex_shrink_0()
                .child(
                    Button::new("watch-composer-show")
                        .ghost()
                        .compact()
                        .text_color(rgb(palette.muted))
                        .debug_selector(|| "watch-composer-show".into())
                        .icon(IconName::Keyboard)
                        .accessibility_label("Show composer")
                        .tooltip("Show composer")
                        .on_click(cx.listener(|pane, _, window, cx| {
                            pane.watcher.composer_hidden = false;
                            window.focus(&pane.composer.read(cx).focus_handle(cx), cx);
                            cx.notify();
                        })),
                )
                .into_any_element();
        }
        let active =
            modal || crate::docking::pane_visual_active(&self.focus, window, cx);
        if active {
            self.focus_composer_on_activation(window, cx);
        }
        let has_text = !self.draft(cx).is_empty();
        let visible = !super::composer_autohide_preference::enabled()
            || active
            || has_text
            || self.attachments.read(cx).has_draft();
        let reveal = if crate::native_motion::motion_allowed() {
            let policy = if visible {
                cx.theme()
                    .motion_tokens()
                    .spring_control
                    .with_travel(!has_text)
            } else {
                gpui_kit::base::Spring::new(Duration::from_millis(540)).with_damping(0.82)
            };
            gpui_kit::base::spring(
                "watch-composer-visibility",
                if visible { 1. } else { 0. },
                policy,
                window,
                cx,
            )
            .clamp(0., 1.)
        } else {
            if visible { 1. } else { 0. }
        };
        let input_height = self
            .decoration_bounds
            .composer
            .get()
            .map(|bounds| bounds.size.height)
            .unwrap_or(px(100.));
        self.composer_footer.update(cx, |footer, cx| {
            footer.set_appearance(palette, Some(width / px(1.)), cx)
        });
        self.composer_context_bar
            .update(cx, |bar, cx| bar.set_appearance(palette, cx));
        let (chat_family, chat_size, chat_weight, chat_line_height) =
            self.apply_chat_typography(cx);
        let attachments_for_paste = self.attachments.clone();
        let geometry = self.decoration_bounds.composer.clone();
        let task_id = self.task_id();
        let empty = im::Vector::new();
        let messages = self
            .transcripts
            .get(&task_id)
            .map_or(&empty, |state| &*state.messages);
        let exchange = self.watcher.interjection.clone();
        let projection = exchange
            .as_ref()
            .map(|exchange| exchange.project(&self.snapshot, &task_id, messages));
        let response = projection.as_ref().and_then(|projection| {
            projection
                .response_id
                .as_ref()
                .zip(projection.response_text.as_ref())
        });
        let response_body = response.map(|(id, text)| {
            self.streaming_bodies
                .get(id)
                .cloned()
                .map(IntoElement::into_any_element)
                .unwrap_or_else(|| {
                    gpui_kit::component::text::TextView::markdown(
                        SharedString::from(format!("watcher-interject-response-{id}")),
                        text.clone(),
                    )
                    .selectable(true)
                    .scrollable(false)
                    .w_full()
                    .min_w_0()
                    .max_w_full()
                    .into_any_element()
                })
        });
        let attachment_count = self.attachments.read(cx).ids().len();
        let draft_empty = self.composer.read(cx).value().trim().is_empty();
        let pending_attachment = self.attachments.read(cx).pending();
        let can_send = !self.busy
            && !pending_attachment
            && !self.has_pending_user_question()
            && !self.is_performance_fixture()
            && (!draft_empty || attachment_count > 0);
        let error = self.error.clone();
        let font_family = cx.theme().font_family.clone();
        let danger = cx.theme().danger;
        let surface = div()
            .relative()
            .id("watcher-interject-menu")
            .debug_selector(|| "watcher-interject-menu".into())
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .child(
                canvas(
                    move |bounds, _, _| geometry.set(Some(bounds)),
                    |_, _, _, _| (),
                )
                .absolute()
                .size_full(),
            )
            .font_family(font_family.clone())
            .text_color(rgb(palette.ink))
            .when_some(exchange, |surface, exchange| {
                surface.child(
                    div()
                        .id("watcher-interject-exchange")
                        .debug_selector(|| "watcher-interject-exchange".into())
                        .w_full()
                        .min_w_0()
                        .max_h(px(250.))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(9.))
                        .px(px(12.))
                        .py(px(11.))
                        .child(
                            div().w_full().min_w_0().flex().justify_end().child(
                                div()
                                    .debug_selector(|| "watcher-interject-request".into())
                                    .min_w_0()
                                    .flex_shrink_1()
                                    .max_w(px(310.))
                                    .px(px(10.))
                                    .py(px(8.))
                                    .rounded(px(10.))
                                    .bg(design::surface_color(mix_rgb(
                                        palette.panel,
                                        palette.accent,
                                        if palette.dark { 0.22 } else { 0.12 },
                                    )))
                                    .text_size(px(12. * ratio))
                                    .child(exchange.text),
                            ),
                        )
                        .child(
                            div().w_full().min_w_0().flex().justify_start().child(
                                div()
                                    .id("watcher-interject-reply")
                                    .debug_selector(|| "watcher-interject-reply".into())
                                    .min_w_0()
                                    .flex_shrink_1()
                                    .max_w(px(326.))
                                    .px(px(10.))
                                    .py(px(8.))
                                    .rounded(px(10.))
                                    .border_1()
                                    .border_color(rgb(palette.line))
                                    .bg(design::surface_color(palette.paper))
                                    .text_size(px(12. * ratio))
                                    .when_some(response_body, |bubble, body| bubble.child(body))
                                    .when(response.is_none(), |bubble| {
                                        bubble.child(
                                            div().text_color(rgb(palette.muted)).child(
                                                projection
                                                    .as_ref()
                                                    .map(|projection| projection.status.clone())
                                                    .unwrap_or_else(|| "Sending steer…".into()),
                                            ),
                                        )
                                    }),
                            ),
                        )
                        .when(response.is_some(), |exchange| {
                            exchange.child(
                                div()
                                    .pl(px(2.))
                                    .text_size(px(10. * ratio))
                                    .text_color(rgb(palette.muted))
                                    .child(
                                        projection
                                            .as_ref()
                                            .map(|projection| projection.status.clone())
                                            .unwrap_or_default(),
                                    ),
                            )
                        }),
                )
            })
            .when_some(error, |surface, error| {
                surface.child(
                    div()
                        .px(px(12.))
                        .pt(px(9.))
                        .text_size(px(10. * ratio))
                        .text_color(danger)
                        .child(error),
                )
            })
            .child(
                div()
                    .child(
                        div()
                            .id("watcher-interject-composer")
                            .debug_selector(|| "watcher-interject-composer".into())
                            .relative()
                            .flex()
                            .flex_col()
                            .p(px(design::space::INSET))
                            .rounded(design::control_radius())
                            .border_1()
                            .border_color(design::composer_border_color(palette))
                            .bg(crate::surface_blend::raised_background(
                                crate::surface_blend::Area::Composer,
                                palette.card,
                            ))
                            .child(self.attachments.clone())
                            .child(
                                div()
                                    .flex()
                                    .items_end()
                                    .gap(px(design::space::TIGHT))
                                    .when(!super::composer_buttons_preference::enabled(), |row| {
                                        row.child(
                                            Button::new("watcher-attach-files")
                                                .compact()
                                                .w(px(design::COMPOSER_CONTROL_SIZE))
                                                .h(px(design::COMPOSER_CONTROL_SIZE))
                                                .icon(Icon::new(IconName::Paperclip))
                                                .accessibility_label("Attach files")
                                                .tooltip("Attach files")
                                                .disabled(
                                                    !self.attachments.read(cx).can_choose()
                                                        || self.is_performance_fixture(),
                                                )
                                                .on_click(cx.listener(|pane, _, _, cx| {
                                                    pane.attachments
                                                        .update(cx, |attachments, cx| {
                                                            attachments.choose(cx)
                                                        })
                                                })),
                                        )
                                    })
                                    .child(
                                        Textarea::new(&self.composer)
                                            .on_paste(move |item, _, cx| {
                                                attachments_for_paste
                                                    .update(cx, |attachments, cx| {
                                                        attachments.paste(item, cx)
                                                    })
                                            })
                                            .small()
                                            .appearance(false)
                                            .bordered(false)
                                            .font_family(chat_family)
                                            .font_weight(chat_weight)
                                            .text_size(px(chat_size))
                                            .line_height(px(chat_line_height))
                                            .min_h(px(design::COMPOSER_CONTROL_SIZE))
                                            .max_h(px(108.))
                                            .flex_1()
                                            .disabled(self.busy),
                                    )
                                    .when(!super::composer_buttons_preference::enabled(), |row| {
                                        row.child(
                                            Button::new("watcher-interject-send")
                                                .debug_selector(|| "watcher-interject-send".into())
                                                .outline()
                                                .compact()
                                                .w(px(design::COMPOSER_CONTROL_SIZE))
                                                .h(px(design::COMPOSER_CONTROL_SIZE))
                                                .border_color(rgb(palette.accent))
                                                .text_color(rgb(palette.accent))
                                                .icon(Icon::new(if self.busy {
                                                    IconName::LoaderCircle
                                                } else {
                                                    IconName::CornerDownLeft
                                                }))
                                                .accessibility_label(if self.busy {
                                                    "Sending steer"
                                                } else {
                                                    "Send steer"
                                                })
                                                .tooltip("Send steer")
                                                .disabled(!can_send)
                                                .on_click(cx.listener(|pane, _, _, cx| {
                                                    pane.send_watcher_interjection(cx)
                                                })),
                                        )
                                    }),
                            )
                            .child(
                                self.composer_context_bar.clone().cached(
                                    StyleRefinement::default()
                                        .absolute()
                                        .bottom_0()
                                        .left_0()
                                        .right_0(),
                                ),
                            ),
                    )
                    .when(attachment_count > 0, |footer| {
                        footer.child(
                            div()
                                .pt(px(5.))
                                .text_size(px(10. * ratio))
                                .text_color(rgb(palette.muted))
                                .child(format!(
                                    "{attachment_count} attachment{} included",
                                    if attachment_count == 1 { "" } else { "s" }
                                )),
                        )
                    }),
            );
        div()
            .w_full()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .child(
                div().w_full().flex().justify_center().child(
                    Button::new("watch-composer-hide")
                        .ghost()
                        .compact()
                        .text_color(rgb(palette.muted))
                        .debug_selector(|| "watch-composer-hide".into())
                        .icon(IconName::ChevronDown)
                        .accessibility_label("Hide composer")
                        .tooltip("Hide composer without clearing your draft")
                        .on_click(cx.listener(|pane, _, window, cx| {
                            pane.watcher.composer_hidden = true;
                            pane.decoration_bounds.composer.set(None);
                            window.focus(&pane.focus, cx);
                            cx.notify();
                        })),
                ),
            )
            .child(
                div()
                    .w_full()
                    .overflow_hidden()
                    .when(reveal < 0.999, |view| view.h(input_height * reveal))
                    .child(
                        div()
                            .relative()
                            .top(px(12. * (1. - reveal)))
                            .opacity(reveal)
                            .child(surface),
                    ),
            )
            .child(
                self.composer_footer
                    .clone()
                    .cached(self.composer_footer.read(cx).cached_style()),
            )
            .into_any_element()
    }

    fn render_watcher_agent_row(
        &self,
        index: usize,
        record: &Value,
        palette: design::Palette,
        ratio: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = field(record, "id");
        let title = field(record, "title");
        let name = field(record, "agentName");
        let status = field(record, "status");
        let activity = field(record, "activity");
        let duration = agent_duration(record);
        let child_id = field(record, "taskId");
        let can_open = !child_id.is_empty()
            && values(&self.snapshot, "tasks").any(|task| task["id"] == child_id);
        let color = if active(&status) {
            palette.accent
        } else if matches!(status.as_str(), "error" | "failed" | "blocked") {
            crate::custom_theme_render::ui(crate::custom_theme_render::dark(), "error")
                .or_else(|| crate::design::monarchy_colors().map(|theme| theme.red))
                .unwrap_or(0xe2645a)
        } else {
            palette.muted
        };
        let mut row = div()
            .id(SharedString::from(format!("watcher-agent-{id}")))
            .debug_selector(move || format!("watcher-agent-row-{index}").into())
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .py(px(5.))
            .child(div().size(px(6.)).rounded_full().bg(rgb(color)))
            .child(
                div().min_w_0().max_w(relative(0.55)).child(
                    div()
                        .text_size(px(11. * ratio))
                        .font_weight(FontWeight::MEDIUM)
                        .truncate()
                        .child(if title.is_empty() {
                            name.clone()
                        } else {
                            title.clone()
                        }),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(design::SECONDARY_TEXT_SIZE * ratio))
                    .text_color(rgb(palette.muted))
                    .child(if activity.is_empty() {
                        status_label(&status).to_owned()
                    } else {
                        activity.clone()
                    }),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .font_family(design::FONT_MONO)
                    .text_size(px(design::SECONDARY_TEXT_SIZE * ratio))
                    .text_color(rgb(palette.muted))
                    .child(duration),
            );
        if can_open {
            let modal_task = child_id.clone();
            row = row.child(
                Button::new(SharedString::from(format!("watcher-open-{id}")))
                    .compact()
                    .xsmall()
                    .ghost()
                    .size(px(18.))
                    .p_0()
                    .icon(Icon::new(IconName::Info).size(px(11.)))
                    .accessibility_label(format!("Show work plan for {title}"))
                    .on_click(cx.listener(move |pane, _, window, cx| {
                        pane.open_peer_workplan(modal_task.clone(), window, cx);
                    })),
            );
        }
        row.into_any_element()
    }

    pub(super) fn render_watcher_toggle(
        &self,
        palette: design::Palette,
        has_status_bar: bool,
        inline: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let button = Button::new("chat-watcher-toggle")
            .compact()
            .xsmall()
            .ghost()
            .px(px(10.))
            .h(px(24.))
            .icon(
                Icon::default()
                    .data(gpui_kit::assets::__private::Eye.1)
                    .with_size(px(11.)),
            )
            .label("Watch")
            .debug_selector(|| "chat-watcher-toggle".into())
            .accessibility_label("Show workplan and subagents")
            .tooltip("Watch workplan, subagents and activity")
            .on_click(cx.listener(|pane, _, window, cx| {
                pane.toggle_watcher(window, cx);
            }));
        div()
            .id("chat-watch-mode-dock")
            .debug_selector(|| "chat-watch-mode-dock".into())
            // Preserve the original overlay on the status-bar rule. Only a
            // barless pane needs its own inset row to avoid clipping.
            .when(has_status_bar && !inline, |dock| {
                dock.absolute().top(px(-12.)).left_0().right_0().h(px(24.))
            })
            .when(!has_status_bar && !inline, |dock| {
                dock.w_full().h(px(40.)).flex_shrink_0()
            })
            .when(inline, |dock| dock.h(px(40.)).flex_shrink_0())
            .px(px(12.))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("chat-watch-mode-toggle")
                    .debug_selector(|| "chat-watch-mode-toggle".into())
                    .flex()
                    .items_center()
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(palette.line))
                    .bg(crate::surface_blend::floating_control_background(
                        palette.panel,
                        palette.dark,
                    ))
                    .child(button),
            )
            .with_animation(
                "watch-footer-fade-in",
                Animation::new(Duration::from_millis(250)).with_max_fps(60.),
                |dock, progress| dock.opacity(progress),
            )
            .into_any_element()
    }

    fn render_watcher_completed_card(
        &mut self,
        state: &WatcherProjection,
        palette: design::Palette,
        ratio: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let answer = state
            .final_reply
            .as_ref()
            .expect("completed Watch has a final reply");
        let failed = state.completion_failed;
        let outcome_color = if failed { palette.err() } else { palette.ok() };
        let plan = state.finished_plan.as_ref().or(state.plan.as_ref());
        let goal = self.activity.read(cx).watch_goal().cloned();
        let (family, size, weight, line_height) = self.apply_chat_typography(cx);
        let owner = cx.weak_entity();
        let mut links = div()
            .id("watcher-completed-links")
            .debug_selector(|| "watcher-completed-links".into())
            .w_full()
            .flex()
            .flex_wrap()
            .gap(px(8.));
        if plan.is_some() {
            links = links.child(
                Button::new("watcher-completed-plan-link")
                    .compact()
                    .xsmall()
                    .text()
                    .label("View work plan")
                    .debug_selector(|| "watcher-completed-plan-link".into())
                    .on_click(cx.listener(|pane, _, _, cx| {
                        pane.watcher.completed_detail = (pane.watcher.completed_detail
                            != Some(CompletedWatchDetail::Plan))
                        .then_some(CompletedWatchDetail::Plan);
                        cx.notify();
                    })),
            );
        }
        if goal.is_some() {
            links = links.child(
                Button::new("watcher-completed-goal-link")
                    .compact()
                    .xsmall()
                    .text()
                    .label("View goal")
                    .debug_selector(|| "watcher-completed-goal-link".into())
                    .on_click(cx.listener(|pane, _, _, cx| {
                        pane.watcher.completed_detail = (pane.watcher.completed_detail
                            != Some(CompletedWatchDetail::Goal))
                        .then_some(CompletedWatchDetail::Goal);
                        cx.notify();
                    })),
            );
        }
        if !state.activity.is_empty() {
            links = links.child(
                Button::new("watcher-completed-activity-link")
                    .compact()
                    .xsmall()
                    .text()
                    .label("View activity")
                    .debug_selector(|| "watcher-completed-activity-link".into())
                    .on_click(cx.listener(|pane, _, _, cx| {
                        pane.watcher.completed_detail = (pane.watcher.completed_detail
                            != Some(CompletedWatchDetail::Activity))
                        .then_some(CompletedWatchDetail::Activity);
                        cx.notify();
                    })),
            );
        }
        let detail: Option<AnyElement> = match self.watcher.completed_detail {
            Some(CompletedWatchDetail::Plan) => plan.map(|plan| {
                div()
                    .id("watcher-completed-plan")
                    .debug_selector(|| "watcher-completed-plan".into())
                    .w_full()
                    .min_w_0()
                    .child(crate::plans::render_plan_card(plan, palette, ratio, true))
                    .into_any_element()
            }),
            Some(CompletedWatchDetail::Goal) => goal.as_ref().map(|goal| {
                div()
                    .id("watcher-completed-goal")
                    .debug_selector(|| "watcher-completed-goal".into())
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        self.activity
                            .read(cx)
                            .render_watch_goal_pill(palette, ratio),
                    )
                    .child(
                        div()
                            .text_size(px(13. * ratio))
                            .text_color(rgb(palette.ink))
                            .child(field(goal, "objective")),
                    )
                    .into_any_element()
            }),
            Some(CompletedWatchDetail::Activity) if !state.activity.is_empty() => {
                let mut rows = div()
                    .id("watcher-completed-activity")
                    .debug_selector(|| "watcher-completed-activity".into())
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(9.));
                for event in &state.activity {
                    rows = rows.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .items_start()
                            .gap(px(8.))
                            .child(
                                div()
                                    .w(px(60. * ratio))
                                    .flex_shrink_0()
                                    .font_family(design::FONT_MONO)
                                    .text_size(px(design::SECONDARY_TEXT_SIZE * ratio))
                                    .text_color(rgb(palette.text(2)))
                                    .child(event_time(event)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12. * ratio))
                                    .text_color(rgb(palette.text(1)))
                                    .child(watcher_activity_text(event)),
                            ),
                    );
                }
                Some(rows.into_any_element())
            }
            _ => None,
        };
        div()
            .id("watcher-final-reply")
            .debug_selector(|| "watcher-final-reply".into())
            .w_full()
            .min_w_0()
            .max_w(px(design::CHAT_MAX_WIDTH))
            .p(px(20.))
            .rounded(px(16.))
            .border_1()
            .border_color(rgb(palette.line))
            .bg(design::surface_color(palette.panel))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .child(
                        div()
                            .id("watcher-completed-outcome")
                            .debug_selector(move || {
                                if failed {
                                    "watcher-completed-failed".into()
                                } else {
                                    "watcher-completed-success".into()
                                }
                            })
                            .size(px(56.))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(rgb(outcome_color).opacity(0.14))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(if failed { IconName::X } else { IconName::Check })
                                    .size(px(32.))
                                    .text_color(rgb(outcome_color)),
                            ),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .font_family(design::FONT_MONO)
                                    .text_size(px(11. * ratio))
                                    .text_color(rgb(palette.text(2)))
                                    .child("FINAL REPLY"),
                            )
                            .child(
                                div()
                                    .text_size(px(15. * ratio))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(outcome_color))
                                    .child(if failed {
                                        "Turn failed"
                                    } else {
                                        "Turn completed"
                                    }),
                            ),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .font_family(family)
                    .text_size(px(size))
                    .font_weight(weight)
                    .line_height(px(line_height))
                    .text_color(rgb(palette.ink))
                    .child(
                        gpui_kit::component::text::TextView::markdown(
                            SharedString::from(format!(
                                "watcher-final-{}-{}",
                                self.task_id(),
                                field(answer, "id")
                            )),
                            field(answer, "text"),
                        )
                        .selectable(true)
                        .scrollable(false)
                        .w_full()
                        .min_w_0()
                        .max_w_full()
                        .on_link_click(move |url, _, _, cx| {
                            open_markdown_link(Some(owner.clone()), url.as_str(), cx);
                        }),
                    ),
            )
            .when(
                plan.is_some() || goal.is_some() || !state.activity.is_empty(),
                |card| {
                    card.child(
                        div()
                            .w_full()
                            .pt(px(10.))
                            .border_t_1()
                            .border_color(rgb(palette.line))
                            .child(links),
                    )
                },
            )
            .when_some(detail, |card, detail| {
                card.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .pt(px(12.))
                        .border_t_1()
                        .border_color(rgb(palette.line))
                        .child(detail),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_watcher(
        &mut self,
        palette: design::Palette,
        user_question_form: Option<AnyElement>,
        surface: WatchSurface,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.watcher.activity_observer.is_none() {
            self.watcher.activity_observer =
                Some(cx.observe(&self.activity, |_, _, cx| cx.notify()));
        }
        let records = self.companion.read(cx).records();
        let task_id = self.task_id();
        let state = self.watcher.projection(
            &self.snapshot,
            &task_id,
            &records,
            self.transcripts
                .get(&task_id)
                .map(|transcript| &transcript.messages),
        );
        let completed_reply_id = state
            .final_reply
            .as_ref()
            .map(|reply| format!("{}:{}", field(reply, "id"), at(reply, "createdAt")));
        if self.watcher.completed_reply_id != completed_reply_id {
            self.watcher.completed_reply_id = completed_reply_id;
            self.watcher.completed_detail = None;
        }
        let ratio = self.snapshot["settings"]["interfaceFontSize"]
            .as_f64()
            .unwrap_or(14.)
            .clamp(8., 32.) as f32
            / 14.;
        // Use this pane's measured geometry, not the whole workspace window:
        // adjacent portrait panes must not inherit their window's landscape mode.
        // Keep at least ~300px per column after the outer insets and gutter.
        let (viewport, modal, open_chat) = match surface {
            WatchSurface::Dock => (self.watcher.viewport.clone(), false, None),
            WatchSurface::Activity(viewport, open_chat) => (viewport, true, open_chat),
        };
        let overview = modal && open_chat.is_none();
        let previous_width = viewport.width.get();
        let width = previous_width / design::ui_scaled_px(1.);
        let working = modal && state.status == "running";
        let motion = !cx.reduce_motion() && crate::native_motion::motion_allowed();
        let animation = crate::native_motion::ActivityAnimation::from_snapshot(
            self.snapshot["settings"]["activityAnimation"].as_str(),
        );
        let extent = crate::native_motion::ActivityExtent::new(
            self.snapshot["settings"]["activityAnimationExtent"].as_i64(),
        );
        // A modal owns its decoration: a hidden docked pane must not obscure it.
        if working {
            let sparkle_id = format!("activity-watch-{}", self.task_id());
            let field = self.watcher.modal_sparkles.get_or_insert_with(|| {
                cx.new(|_| {
                    crate::activity_sparkles::SparkleField::new(
                        sparkle_id.into(),
                        crate::activity_sparkles::SparkleLayout::Pane,
                        false,
                        palette,
                        motion,
                    )
                })
            });
            field.update(cx, |field, cx| {
                let changed = field.set_config(
                    crate::activity_sparkles::SparkleLayout::Pane,
                    false,
                    palette,
                    motion,
                );
                let animation_changed = field.set_animation(animation);
                let extent_changed = field.set_extent(extent);
                let visible = field.set_visible(true).is_some();
                if changed || animation_changed || extent_changed || visible {
                    cx.notify();
                }
            });
        } else if modal {
            self.watcher.modal_sparkles = None;
        }
        let modal_sparkles = self.watcher.modal_sparkles.clone().filter(|_| working);
        let two_columns = if modal {
            width >= 680.
        } else {
            width >= 720. && width > self.pane_height_design
        };
        let label = |text: String| {
            div()
                .min_w_0()
                .text_size(px(11. * ratio))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(palette.muted))
                .child(text)
        };
        let mut body = div()
            .id("watcher-body")
            .debug_selector(|| "watcher-body".into())
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(if modal { 12. } else { 20. }));
        if state.final_reply.is_some() {
            body = body.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .justify_center()
                    .child(self.render_watcher_completed_card(&state, palette, ratio, cx)),
            );
        }
        if let Some(error) = self
            .error
            .as_deref()
            .and_then(connection_recovery::visible_error)
        {
            body = body.child(
                div()
                    .text_size(px(12. * ratio))
                    .text_color(rgb(crate::custom_theme_render::ui(
                        crate::custom_theme_render::dark(),
                        "error",
                    )
                    .or_else(|| crate::design::monarchy_colors().map(|theme| theme.red))
                    .unwrap_or(0xe2645a)))
                    .child(format!("Connection: {error}")),
            );
        }
        let question_count = self.pending_user_questions().len();
        let permission_count = values(&self.snapshot, "approvalRequests")
            .filter(|request| {
                request["taskId"] == self.task_id()
                    && request["status"] == "pending"
                    && (request["input"].is_null()
                        || !crate::approval_prompt::mcp_approval_choices(request).is_empty())
            })
            .count();
        if question_count > 0 {
            body = body.children(user_question_form);
        }
        if permission_count > 0 {
            body = body.child(
                Button::new("watcher-attention")
                    .compact()
                    .small()
                    .w_full()
                    .child(format!(
                        "{} request{} need your attention · Review in chat",
                        permission_count,
                        if permission_count == 1 { "" } else { "s" }
                    ))
                    .debug_selector(|| "watcher-attention".into())
                    .accessibility_label("Review pending requests in chat")
                    .map(|button| match open_chat {
                        Some(open) => button.on_click(move |event, window, cx| open(event, window, cx)),
                        None => button.on_click(cx.listener(|pane, _, window, cx| pane.toggle_watcher(window, cx))),
                    }),
            );
        }
        if state.final_reply.is_none() {
            let build_pill_palette = design::palette(&Value::Null, WindowAppearance::Dark);
            let mut build_pill = None;
            let running_build = watcher_running_build(&self.snapshot, &self.task_id());
            if let Some(build) =
                running_build.or_else(|| watcher_pending_build(&self.snapshot, &self.task_id()))
            {
                let running = running_build.is_some();
                let stale = running
                    && build["leaseExpiresAt"].as_i64().is_some_and(|expires| {
                        expires
                            < std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_millis() as i64
                    });
                let title = if !running {
                    Some(field(build, "title"))
                } else {
                    values(&self.snapshot, "buildRequests")
                        .find(|request| {
                            request["taskId"] == self.task_id()
                                && request["projectId"] == build["projectId"]
                                && build["requestIds"]
                                    .as_array()
                                    .is_some_and(|ids| ids.contains(&request["id"]))
                        })
                        .map(|request| field(request, "title"))
                }
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| "Current build".into());
                let status = if stale {
                    "Build needs attention"
                } else if running {
                    "Building"
                } else if build["status"] == "ready" {
                    "Waiting for build claim"
                } else {
                    "Preparing build"
                };
                let mut indicator = div()
                    .id("watcher-build")
                    .debug_selector(|| "watcher-build".into())
                    .max_w_full()
                    .min_w_0()
                    .h(px(26. * ratio))
                    .px(px(10. * ratio))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(build_pill_palette.line))
                    .bg(crate::surface_blend::floating_control_background(
                        build_pill_palette.panel,
                        true,
                    ))
                    .text_size(px(11. * ratio))
                    .line_height(px(14. * ratio))
                    .text_color(rgb(palette.accent));
                if running && !stale && !cx.reduce_motion() {
                    indicator = indicator.child(
                        gpui_kit::component::spinner::Spinner::new()
                            .xsmall()
                            .color(rgb(palette.accent).into()),
                    );
                } else {
                    indicator = indicator.child(
                        Icon::new(if running {
                            IconName::LoaderCircle
                        } else {
                            IconName::Clock
                        })
                        .size(px(12.)),
                    );
                }
                build_pill = Some(
                    indicator.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(format!("{status} · {title}")),
                    ),
                );
            }
            let mut now = div()
                .id("watcher-now")
                .debug_selector(|| "watcher-now".into())
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(10.))
                .h(px(78.))
                .when(modal, |view| view.h_auto())
                .overflow_hidden();
            let live_line = div()
                .id("watcher-live-line")
                .debug_selector(|| "watcher-live-line".into())
                .w_full()
                .h(px(2.))
                .relative()
                .overflow_hidden()
                .rounded_full()
                .bg(rgb(if state.status == "running" {
                    palette.accent
                } else {
                    palette.line
                }));
            let live_line = if state.status == "running" && motion {
                live_line
                    .with_animation(
                        "watcher-live-line-slide",
                        Animation::new(Duration::from_millis(1800))
                            .repeat_synced()
                            .with_max_fps(30.),
                        move |line, progress| {
                            let clear = rgba(palette.accent << 8);
                            let bright = rgb(palette.accent);
                            line.bg(rgba((palette.accent << 8) | 0x28)).child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .h_full()
                                    .left(relative(progress * 1.6 - 0.6))
                                    .w(relative(0.6))
                                    .flex()
                                    .child(div().flex_1().h_full().bg(linear_gradient(
                                        90.,
                                        linear_color_stop(clear, 0.),
                                        linear_color_stop(bright, 1.),
                                    )))
                                    .child(div().flex_1().h_full().bg(linear_gradient(
                                        90.,
                                        linear_color_stop(bright, 0.),
                                        linear_color_stop(clear, 1.),
                                    ))),
                            )
                        },
                    )
                    .into_any_element()
            } else {
                live_line.into_any_element()
            };
            now = now.child(live_line).child(
                div()
                    .id("watcher-latest-update")
                    .debug_selector(|| "watcher-latest-update".into())
                    .min_w_0()
                    .text_size(px(14. * ratio))
                    .font_weight(FontWeight::MEDIUM)
                    .line_height(px(20. * ratio))
                    .line_clamp(3)
                    .child(state.progress.clone().unwrap_or_else(|| {
                        if state.status != "running" {
                            "No active update".into()
                        } else if state.plan_active {
                            "Working through the current plan".into()
                        } else {
                            "Working on the current request".into()
                        }
                    })),
            );
            let goal = self.activity.read(cx).watch_goal().cloned();
            let goal_pill = goal.as_ref().map(|_| {
                self.activity
                    .read(cx)
                    .render_watch_goal_pill(palette, ratio)
            });
            let plan_region: AnyElement = if state.plan_active {
                crate::plans::render_plan_popup_filling(
                    &self.snapshot,
                    &self.task_id(),
                    palette,
                    ratio,
                )
            } else {
                self.render_watcher_task_summary(&state, palette, ratio, cx)
            };
            body = body.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(now)
                    .when(goal.is_none(), |body| body.child(self.activity.clone())),
            );
            let plan = div()
                .id("watcher-plan")
                .debug_selector(|| "watcher-plan".into())
                .w_full()
                .min_w_0()
                .min_h(if modal {
                    px(0.)
                } else {
                    watcher_plan_height(window)
                })
                .flex_shrink_0()
                .rounded(px(12.))
                .border_1()
                .border_color(rgb(if state.plan_active {
                    mix_rgb(palette.panel, palette.accent, 0.45)
                } else {
                    palette.line
                }))
                .bg(design::surface_color(palette.panel))
                .shadow(vec![
                    gpui_kit::BoxShadow::new(
                        px(0.),
                        px(2.),
                        rgba(if palette.dark { 0x00000024 } else { 0x00000018 }).into(),
                    )
                    .blur_radius(px(8.)),
                ])
                .child({
                    let owner = cx.weak_entity();
                    div()
                        .relative()
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .when(build_pill.is_some(), |content| content.pt(px(6. * ratio)))
                        .child(plan_region)
                        .when(!modal, |content| {
                            content.child(
                                canvas(
                                    move |bounds, window, cx| {
                                        measure_watch_card(
                                            owner.clone(),
                                            bounds.size.height + px(2.),
                                            window,
                                            cx,
                                        );
                                    },
                                    |_, _, _, _| (),
                                )
                                .absolute()
                                .size_full(),
                            )
                        })
                });
            let plan: AnyElement = if working {
                let glow = div()
                    .id("activity-watch-active-glow")
                    .debug_selector(|| "activity-watch-active-glow".into())
                    .w_full()
                    .min_w_0()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(rgb(palette.accent).opacity(0.8))
                    .child(plan);
                if motion {
                    glow.with_animation(
                        "activity-watch-work-glow",
                        Animation::new(Duration::from_millis(2200))
                            .repeat_synced()
                            .with_max_fps(30.),
                        move |view, phase| {
                            let pulse = (phase * std::f32::consts::TAU).sin() * 0.5 + 0.5;
                            view.shadow(vec![
                                gpui_kit::BoxShadow::new(
                                    px(0.),
                                    px(0.),
                                    rgb(palette.accent).opacity(0.12 + pulse * 0.14).into(),
                                )
                                .blur_radius(px(10. + pulse * 8.)),
                            ])
                        },
                    )
                    .into_any_element()
                } else {
                    glow.into_any_element()
                }
            } else {
                plan.into_any_element()
            };
            let mut card_slot = div()
                .id("watcher-card-slot")
                .debug_selector(|| "watcher-card-slot".into())
                .relative()
                .w_full()
                .min_w_0()
                .child(plan);
            if let Some(build_pill) = build_pill {
                // Overlay the border without changing the shared card's measured width.
                card_slot = card_slot.child(
                    div()
                        .absolute()
                        .top(px(-13. * ratio))
                        .left(px(8.))
                        .right(px(8.))
                        .flex()
                        .justify_center()
                        .child(build_pill),
                );
            }
            if let Some(goal_pill) = goal_pill {
                // Match the build indicator's border-straddling treatment without
                // replacing the Work Plan card with a second goal interface.
                card_slot = card_slot.child(
                    div()
                        .absolute()
                        .bottom(px(-13. * ratio))
                        .left(px(8.))
                        .right(px(8.))
                        .flex()
                        .justify_center()
                        .child(goal_pill),
                );
            }
            let finished_agents = state
                .agents
                .iter()
                .filter(|record| !active(&field(record, "status")))
                .collect::<Vec<_>>();
            let active_agents = state
                .agents
                .iter()
                .filter(|record| active(&field(record, "status")))
                .collect::<Vec<_>>();
            let mut team = div()
                .id("watcher-agents")
                .debug_selector(|| "watcher-agents".into())
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(label("SUBAGENTS".into()))
                        .when(!state.agents.is_empty(), |heading| {
                            heading.child(
                                div()
                                    .font_family(design::FONT_MONO)
                                    .text_size(px(design::SECONDARY_TEXT_SIZE * ratio))
                                    .text_color(rgb(palette.muted))
                                    .child(format!(
                                        "{} running · {} done",
                                        state.running_agents,
                                        finished_agents.len()
                                    )),
                            )
                        }),
                );
            let mut agent_cards = div()
                .id("watcher-agent-cards")
                .debug_selector(|| "watcher-agent-cards".into())
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.));
            for (index, record) in active_agents.iter().enumerate() {
                agent_cards = agent_cards
                    .child(self.render_watcher_agent_row(index, record, palette, ratio, cx));
            }
            if !finished_agents.is_empty() {
                let expanded = self.watcher.finished_expanded;
                agent_cards = agent_cards.child(
                    Button::new("watcher-finished-agents")
                        .debug_selector(|| "watcher-finished-agents".into())
                        .compact()
                        .xsmall()
                        .text()
                        .justify_start()
                        .h(px(22.))
                        .p_0()
                        .opacity(0.5)
                        .label(format!("> {} finished", finished_agents.len()))
                        .accessibility_label(if expanded {
                            "Hide finished subagents"
                        } else {
                            "Show finished subagents"
                        })
                        .on_click(cx.listener(|pane, _, _, cx| {
                            pane.watcher.finished_expanded = !pane.watcher.finished_expanded;
                            cx.notify();
                        })),
                );
                if expanded {
                    for (offset, record) in finished_agents.iter().enumerate() {
                        agent_cards = agent_cards.child(self.render_watcher_agent_row(
                            active_agents.len() + offset,
                            record,
                            palette,
                            ratio,
                            cx,
                        ));
                    }
                }
            }
            team = team.child(agent_cards);
            let mut activity_feed = div()
                .id("watcher-activity")
                .debug_selector(|| "watcher-activity".into())
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(7.))
                .child(div().flex().items_center().child(label("ACTIVITY".into())));
            if state.activity.is_empty() {
                activity_feed = activity_feed.child(
                    div()
                        .text_size(px(12. * ratio))
                        .text_color(rgb(palette.muted))
                        .child("No activity recorded for this turn yet."),
                );
            }
            let terminal_font = field(&self.snapshot["settings"], "terminalFont");
            let terminal_font = if terminal_font.trim().is_empty() {
                "Menlo".to_owned()
            } else {
                terminal_font
            };
            for (index, event) in state.activity.iter().take(8).enumerate() {
                let kind = field(event, "kind");
                let description = watcher_activity_text(event);
                let icon_color = if matches!(kind.as_str(), "tool" | "computer" | "computer_image")
                {
                    palette.accent
                } else {
                    palette.muted
                };
                activity_feed = activity_feed.child(
                    div()
                        .id(("watcher-activity-row", index))
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .child(
                            div()
                                .id(("watcher-activity-meta", index))
                                .debug_selector(move || format!("watcher-activity-meta-{index}"))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .font_family(design::FONT_MONO)
                                .text_size(px(design::SECONDARY_TEXT_SIZE * ratio))
                                .line_height(px(16. * ratio))
                                .child(
                                    div()
                                        .debug_selector(move || {
                                            format!("watcher-activity-type-{index}")
                                        })
                                        .w(px(10. * ratio))
                                        .h(px(10. * ratio))
                                        .flex_shrink_0()
                                        .text_color(rgb(icon_color))
                                        .child(
                                            Icon::new(watcher_activity_icon(&kind))
                                                .size(px(9. * ratio)),
                                        ),
                                )
                                .child(
                                    div()
                                        .debug_selector(move || {
                                            format!("watcher-activity-time-{index}")
                                        })
                                        .whitespace_nowrap()
                                        .text_color(rgb(palette.muted))
                                        .child(event_time(event)),
                                ),
                        )
                        .child(
                            div()
                                .id(("watcher-activity-description", index))
                                .debug_selector(move || {
                                    format!("watcher-activity-description-{index}")
                                })
                                .flex_1()
                                .min_w_0()
                                .font_family(SharedString::from(terminal_font.clone()))
                                .text_size(px(design::SECONDARY_TEXT_SIZE * ratio))
                                .line_height(px(16. * ratio))
                                .text_color(rgb(palette.ink))
                                .truncate()
                                .child(description),
                        ),
                );
            }
            let secondary = div()
                .id("watcher-secondary")
                .debug_selector(|| "watcher-secondary".into())
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(if modal { 12. } else { 20. }))
                .when(!modal || !state.agents.is_empty(), |view| view.child(team))
                .child(activity_feed);
            body = body.child(
                div()
                    .id("watcher-columns")
                    .debug_selector(|| "watcher-columns".into())
                    .w_full()
                    .min_w_0()
                    .flex()
                    .gap(px(if modal { 16. } else { 20. }))
                    .when(!two_columns, |layout| layout.flex_col())
                    .child(div().flex_1().min_w_0().child(card_slot))
                    .child(secondary.flex_1()),
            );
        }
        let interject_width = (previous_width - px(24.))
            .max(px(0.))
            .min(px(design::CHAT_MAX_WIDTH));
        let chat_button = Button::new("chat-mode-chat")
            .compact()
            .ghost()
            .w(px(28. * ratio))
            .h(px(28. * ratio))
            .text_color(rgb(palette.muted))
            .icon(
                Icon::default()
                    .data(gpui_kit::assets::__private::ArrowLeft.1)
                    .with_size(px(14.)),
            )
            .debug_selector(|| "chat-mode-chat".into())
            .accessibility_label(if self.watcher.modal_open {
                "Close Watch and return to Activity"
            } else {
                "Show chat"
            })
            .tooltip(if self.watcher.modal_open {
                "Close this Watch view and return to Activity"
            } else {
                "Return to this task’s chat"
            })
            .on_click(cx.listener(|pane, _, window, cx| {
                if pane.watcher.modal_open {
                    window.close_dialog(cx);
                } else {
                    pane.toggle_watcher(window, cx);
                }
            }));
        let interject_dock = div()
            .id("watcher-interject-dock")
            .debug_selector(|| "watcher-interject-dock".into())
            .w_full()
            .flex_shrink_0()
            .px(px(12.))
            .pb(px(8.))
            .flex()
            .justify_center()
            .child(div().w_full().max_w(px(design::CHAT_MAX_WIDTH)).child(
                self.render_watcher_interject_menu(palette, ratio, interject_width, modal, window, cx),
            ));
        let layout_owner = cx.weak_entity();

        div()
            .id("chat-watcher")
            .debug_selector(|| "chat-watcher".into())
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .overflow_hidden()
            // The shared parent paints this surface once across header and body.
            .text_color(rgb(palette.ink))
            .font_family(cx.theme().font_family.clone())
            .when(!modal, |view| {
                view.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|pane, _, _, cx| cx.emit(ChatEvent::Focused(pane.task_id()))),
                )
            })
            .children(modal_sparkles.map(|field| {
                div()
                    .absolute()
                    .size_full()
                    .debug_selector(|| "activity-watch-sparkles".into())
                    .overflow_hidden()
                    .child(field)
            }))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let width = bounds.size.width;
                        if width > px(0.) && (width - previous_width).abs() >= px(1.) {
                            let owner = layout_owner.clone();
                            let measured = viewport.width.clone();
                            window.defer(cx, move |_, cx| {
                                let _ = owner.update(cx, |_, cx| {
                                    if (measured.get() - width).abs() >= px(1.) {
                                        measured.set(width);
                                        cx.notify();
                                    }
                                });
                            });
                        }
                    },
                    |_, _, _, _| (),
                )
                .absolute()
                .size_full(),
            )
            .child(crate::transcript_edge_fade::TranscriptEdgeFade::for_scroll(
                div()
                    .id("watcher-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .min_w_0()
                    .overflow_y_scroll()
                    .track_scroll(&viewport.scroll)
                    .child(
                        div()
                            .id("watcher-content")
                            .debug_selector(|| "watcher-content".into())
                            .w_full()
                            .flex()
                            .justify_center()
                            .px(px(if modal { 20. } else { 44. }))
                            .pt(px(if modal { 16. } else { 48. }))
                            .pb(px((16. * ratio + 32.).max(48.)))
                            .child(
                                div()
                                    .w_full()
                                    .max_w(px(if two_columns { 1200. } else { 760. }))
                                    .min_w_0()
                                    .child(body),
                            ),
                    ),
                viewport.scroll.clone(),
                px(24.),
            ))
            .child(interject_dock)
            .when(overview, |view| view.child(div().absolute().top(px(8.)).left(px(8.)).child(chat_button)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn watcher_final_reply_is_current_local_settled_answer() {
        let user = Rc::new(json!({"taskId":"t","role":"user","createdAt":20}));
        let answer = Rc::new(json!({"id":"answer","taskId":"t","role":"assistant",
            "createdAt":21,"phase":"final_answer","streamStatus":"complete","text":"**Done**"}));
        let mut messages = vec![user, answer.clone()];
        assert!(Rc::ptr_eq(
            &watcher_final_reply("idle", "t", None, &messages).unwrap(),
            &answer
        ));
        assert!(
            watcher_final_reply("failed", "t", None, &messages).is_some(),
            "an explicit failed turn can still deliver a final explanation"
        );
        for status in ["running", "queued", "pending", "starting", "interrupted"] {
            assert!(watcher_final_reply(status, "t", None, &messages).is_none());
        }
        for (key, value) in [
            ("taskId", json!("other")),
            ("senderAgentId", json!("peer")),
            ("collaborationId", json!("delivery")),
            ("phase", json!("commentary")),
            ("streamStatus", json!("streaming")),
            ("text", json!("  ")),
        ] {
            let mut invalid = (*answer).clone();
            invalid[key] = value;
            messages[1] = Rc::new(invalid);
            assert!(
                watcher_final_reply("idle", "t", None, &messages).is_none(),
                "{key}"
            );
        }
        messages[1] = answer;
        assert!(watcher_final_reply("idle", "t", Some(22), &messages).is_none());
        messages.push(Rc::new(json!({"taskId":"t","role":"user","createdAt":22})));
        assert!(watcher_final_reply("idle", "t", None, &messages).is_none());
    }

    #[::core::prelude::v1::test]
    fn watcher_final_reply_supports_providers_without_phase() {
        let messages = vec![Rc::new(json!({"taskId":"t","role":"assistant",
            "createdAt":11,"streamStatus":"complete","text":"Done"}))];
        assert!(watcher_final_reply("completed", "t", Some(10), &messages).is_some());
        assert!(watcher_final_reply("idle", "t", None, &messages).is_none());
    }

    #[::core::prelude::v1::test]
    fn watcher_build_indicator_tracks_owner_combined_requests_and_completion() {
        let mut snapshot = json!({"tasks":[{"id":"a","projectId":"p"},{"id":"b","projectId":"p"},{"id":"c","projectId":"q"}],
            "buildRequests":[{"id":"request","taskId":"b","projectId":"p"}],
            "buildRuns":[{"id":"build","ownerTaskId":"a","projectId":"p","status":"running","requestIds":["request"]}]});
        assert!(watcher_running_build(&snapshot, "a").is_some());
        assert!(watcher_running_build(&snapshot, "b").is_some());
        assert!(watcher_running_build(&snapshot, "c").is_none());
        assert!(watcher_running_build(&snapshot, "missing").is_none());
        snapshot["buildRequests"][0]["status"] = json!("planned");
        assert!(watcher_pending_build(&snapshot, "b").is_some());
        assert!(watcher_pending_build(&snapshot, "a").is_none());
        snapshot["buildRequests"][0]["status"] = json!("ready");
        assert_eq!(
            watcher_pending_build(&snapshot, "b").unwrap()["status"],
            "ready"
        );
        snapshot["buildRequests"][0]["status"] = json!("cancelled");
        assert!(watcher_pending_build(&snapshot, "b").is_none());
        snapshot["buildRuns"][0]["status"] = json!("succeeded");
        assert!(watcher_running_build(&snapshot, "a").is_none());
        snapshot["buildRuns"][0]["status"] = json!("running");
        snapshot["buildRuns"][0]["projectId"] = json!("q");
        assert!(watcher_running_build(&snapshot, "a").is_none());
        assert!(watcher_running_build(&snapshot, "b").is_none());
    }

    #[::core::prelude::v1::test]
    fn watcher_scopes_plan_team_and_activity_and_keeps_completion() {
        let mut snapshot = json!({"tasks":[{"id":"a","status":"running"}],
            "nativeMessageContext":{"a":{"latestUserAt":100}},
            "workPlans":[{"id":"old","taskId":"a","status":"closed","updatedAt":300,"createdAt":1},
                {"id":"current","taskId":"a","status":"active","updatedAt":150,"createdAt":90},
                {"id":"foreign","taskId":"b","status":"active","updatedAt":400}],
            "events":[{"taskId":"a","kind":"agent_progress","title":"Old update","createdAt":1},
                {"taskId":"a","kind":"agent_progress","title":"Checking tests","createdAt":120},
                {"taskId":"b","kind":"tool","title":"Unrelated tool","createdAt":200},
                {"taskId":"a","kind":"tool","title":"cargo test","createdAt":125}],
            "approvalRequests":[{"taskId":"a","status":"pending"},{"taskId":"b","status":"pending"}]});
        let records = vec![
            json!({"id":"stale","status":"completed","createdAt":1,"updatedAt":80}),
            json!({"id":"live","status":"running","createdAt":1}),
            json!({"id":"done","status":"completed","createdAt":92,"updatedAt":130}),
        ];
        let state = WatcherProjection::new(&snapshot, "a", &records, &[]);
        assert_eq!(state.plan.unwrap()["id"], "current");
        assert!(state.plan_active, "the active plan owns the plan card");
        assert_eq!(state.agents.len(), 2);
        assert_eq!(state.agents[0]["id"], "live");
        assert_eq!(state.running_agents, 1);
        assert_eq!(state.progress.as_deref(), Some("Checking tests"));
        assert_eq!(state.latest_tool.as_deref(), Some("cargo test"));
        assert_eq!(state.attention, 1);
        snapshot["tasks"][0]["status"] = json!("idle");
        snapshot["workPlans"][1]["status"] = json!("closed");
        snapshot["workPlans"][1]["updatedAt"] = json!(400);
        let state = WatcherProjection::new(&snapshot, "a", &records, &[]);
        assert_eq!(state.plan.unwrap()["id"], "current");
        assert_eq!(state.status, "idle");
        assert!(
            !state.plan_active,
            "a finished plan hands the card to the task summary"
        );
    }

    #[::core::prelude::v1::test]
    fn watcher_summary_replaces_the_plan_when_none_is_active() {
        let mut snapshot = json!({"tasks":[{"id":"a","title":"Ship the release","status":"idle",
                "provider":"codex","model":"gpt-5-codex","createdAt":1_000,"updatedAt":4_000}],
            "nativeMessageContext":{"a":{"latestUserAt":100}},
            "workPlans":[{"id":"older","taskId":"a","title":"Older plan","status":"closed",
                "createdAt":1,"updatedAt":300},
                {"id":"latest","taskId":"a","title":"Cutover plan","status":"closed",
                "createdAt":10,"updatedAt":900,"items":[
                    {"id":"one","status":"completed"},{"id":"two","status":"completed"},
                    {"id":"three","status":"pending"}]}],
            "events":[],"approvalRequests":[]});
        let messages = vec![
            Rc::new(
                json!({"id":"first","taskId":"a","role":"user","text":"Old request",
                "createdAt":10}),
            ),
            Rc::new(json!({"id":"second","taskId":"a","role":"user",
                "text":"Finish the cutover and ship the release notes","createdAt":40})),
            Rc::new(
                json!({"id":"peer","taskId":"a","role":"user","senderAgentId":"builder",
                "text":"Delegated note", "createdAt":60}),
            ),
            Rc::new(
                json!({"id":"answer","taskId":"a","role":"assistant","text":"Done",
                "createdAt":80}),
            ),
        ];
        let state = WatcherProjection::new(&snapshot, "a", &[], &messages);
        assert!(
            !state.plan_active,
            "a closed plan never occupies the plan card"
        );
        assert_eq!(
            state.finished_plan.clone().unwrap()["id"],
            "latest",
            "the most recently finished plan stays available"
        );
        assert_eq!(state.title, "Ship the release");
        assert_eq!(state.provider, "codex");
        assert_eq!(state.model, "gpt-5-codex");
        assert_eq!(state.duration, "Task age 0:03");
        assert_eq!(
            state.request.as_deref(),
            Some("Finish the cutover and ship the release notes"),
            "the summary reads the owner's latest request, not peer traffic"
        );

        // Republishing the plan as active hands the slot back to the plan card.
        snapshot["workPlans"][1]["status"] = json!("active");
        let active = WatcherProjection::new(&snapshot, "a", &[], &messages);
        assert!(active.plan_active);
        assert_eq!(
            active.finished_plan.unwrap()["id"],
            "older",
            "only non-active plans remain eligible as the last plan"
        );

        // No plan at all still summarises the task, and whitespace collapses.
        snapshot["workPlans"] = json!([]);
        let bare = WatcherProjection::new(&snapshot, "a", &[], &[]);
        assert!(!bare.plan_active);
        assert!(bare.finished_plan.is_none());
        assert!(
            bare.request.is_none(),
            "no request means no summary request"
        );
        let wrapped = WatcherProjection::new(
            &snapshot,
            "a",
            &[],
            &[Rc::new(
                json!({"id":"w","role":"user","text":"line one\n\n  line two  ",
                "createdAt":5}),
            )],
        );
        assert_eq!(wrapped.request.as_deref(), Some("line one line two"));
    }

    #[::core::prelude::v1::test]
    fn watcher_activity_time_includes_seconds() {
        let rendered = event_time(&json!({"createdAt": 1_700_000_000_000_i64}));
        assert_eq!(rendered.matches(':').count(), 2, "{rendered}");
    }

    #[::core::prelude::v1::test]
    fn ux_sweep_watch_nested_tool_envelopes_and_code_mode() {
        let nested = json!({"kind":"tool","title":"multi_tool_use.parallel","detail":json!({
            "arguments":json!({"tool_uses":[
                {"recipient_name":"functions.exec_command","parameters":{"cmd":"cargo test watcher"}},
                {"recipient_name":"functions.read_file","parameters":{"path":"README.md"}}
            ]}).to_string()
        }).to_string()});
        assert_eq!(
            watcher_activity_text(&nested),
            "Ran cargo test watcher · Read README.md"
        );
        let code = "const results = await Promise.all([tools.exec_command({cmd:'ls'}), tools.web__run({search_query: []})]);";
        let event = json!({"kind":"tool","title":"functions.exec","detail":json!({"arguments":code}).to_string()});
        let text = watcher_activity_text(&event);
        assert!(text.contains("Ran a command"), "{text}");
        assert!(!text.contains("const results"));
        assert!(!text.contains('{'));
        assert_eq!(
            watcher_event_detail(&event)["arguments"],
            code,
            "raw diagnostics remain available"
        );
        let opaque = json!({"kind":"tool","title":"functions.exec","detail":json!({"code":"text(42)"}).to_string()});
        assert_eq!(watcher_activity_text(&opaque), "Ran code");
    }

    #[::core::prelude::v1::test]
    fn ux_sweep_watch_task_identity_and_explicit_lifetime() {
        let task = json!({"id":"12345678-abcd","title":"New chat","status":"done","createdAt":1000,"updatedAt":172801000});
        assert_eq!(
            crate::task_identity::title(&task, std::iter::empty()),
            "New chat · 12345678"
        );
        let messages = vec![
            Rc::new(json!({"taskId":"other","role":"user","text":"Wrong task","createdAt":1})),
            Rc::new(
                json!({"taskId":"12345678-abcd","role":"user","senderAgentId":"peer","text":"Peer message","createdAt":2}),
            ),
            Rc::new(
                json!({"taskId":"12345678-abcd","role":"user","text":"Inspect the Watch panel","createdAt":3}),
            ),
            Rc::new(
                json!({"taskId":"12345678-abcd","role":"user","text":"Follow-up","createdAt":4}),
            ),
        ];
        assert_eq!(
            crate::task_identity::title(&task, messages.iter().map(Rc::as_ref)),
            "Inspect the Watch panel"
        );
        assert_eq!(task_duration(&task), "Task age 2d 0h");
        assert_eq!(task_duration(&json!({"status":"running"})), "");
    }

    #[::core::prelude::v1::test]
    fn watcher_activity_summaries_use_common_tool_arguments_and_accounting() {
        let command = json!({
            "kind":"tool", "title":"exec_command",
            "detail":json!({"arguments":json!({"cmd":"cargo test --lib watcher"}).to_string()}).to_string()
        });
        assert_eq!(
            watcher_activity_text(&command),
            "Ran cargo test --lib watcher"
        );

        let read = json!({
            "kind":"tool", "title":"read_file",
            "detail":json!({"path":"desktop-gpui/src/chat_watcher.rs"}).to_string()
        });
        assert_eq!(
            watcher_activity_text(&read),
            "Read desktop-gpui/src/chat_watcher.rs"
        );

        let search = json!({
            "kind":"tool", "title":"web_search",
            "detail":json!({"arguments":json!({"search_query":[{"q":"GPUI retained view docs"}]}).to_string()}).to_string()
        });
        assert_eq!(
            watcher_activity_text(&search),
            "Searched for GPUI retained view docs"
        );

        let plan = json!({
            "kind":"tool", "title":"mcp__monitter__work_plan_start",
            "detail":json!({"arguments":json!({"title":"Improve Watch event rows"}).to_string()}).to_string()
        });
        assert_eq!(
            watcher_activity_text(&plan),
            "Worked in monitter · Improve Watch event rows"
        );

        let build_claim = json!({
            "kind":"tool", "title":"build_claim",
            "detail":json!({"type":"mcpToolCall","server":"monitter","tool":"build_claim","arguments":{"request_ids":["request"]}}).to_string()
        });
        assert_eq!(
            watcher_activity_text(&build_claim),
            "Monitter · Build claim"
        );

        let usage = json!({
            "kind":"usage", "title":"Usage updated",
            "detail":json!({"tokens":{"input":1234,"output":56,"reasoning":7},"cost":0.0025}).to_string()
        });
        assert_eq!(
            watcher_activity_text(&usage),
            "1,234 input · 56 output · 7 reasoning · $0.0025"
        );

        let context = json!({
            "kind":"usage", "title":"Context usage updated",
            "detail":json!({"usage":{"used":159661,"size":258400}}).to_string()
        });
        assert_eq!(
            watcher_activity_text(&context),
            "159,661 / 258,400 context (62%)"
        );

        let decision = json!({
            "kind":"jevDecision", "title":"System One decision",
            "detail":json!({
                "labels":{"abstain":"Abstain","blue_square":"Blue square"},
                "response":{"candidateId":"blue_square","confidence":0.48,"status":"ok"}
            }).to_string()
        });
        assert_eq!(
            watcher_activity_text(&decision),
            "System One · Blue square · 48% confidence"
        );
    }

    #[::core::prelude::v1::test]
    fn watcher_activity_summaries_keep_reasoning_and_errors_to_one_bounded_line() {
        let reasoning = json!({
            "kind":"reasoning", "title":"Reasoning",
            "detail":json!({"summary":"Inspect the formatter\nthen update its focused tests"}).to_string()
        });
        assert_eq!(
            watcher_activity_text(&reasoning),
            "Inspect the formatter then update its focused tests"
        );

        let failure = json!({
            "kind":"error", "title":"Codex error",
            "detail":json!({"message":"Capacity temporarily unavailable"}).to_string()
        });
        assert_eq!(
            watcher_activity_text(&failure),
            "Codex error · Capacity temporarily unavailable"
        );

        let long = "word ".repeat(80);
        let output = json!({"kind":"output","title":"Assistant response","detail":long});
        let summary = watcher_activity_text(&output);
        assert!(!summary.contains('\n'));
        assert!(summary.chars().count() <= 180);
        assert!(summary.ends_with('…'));
    }

    #[::core::prelude::v1::test]
    fn watcher_interject_correlates_ack_with_new_or_updated_assistant_reply() {
        let baseline = vec![Rc::new(json!({
            "id":"assistant","taskId":"watch","role":"assistant",
            "text":"Working","streamStatus":"streaming"
        }))];
        let snapshot = json!({"queuedMessages":[]});
        let exchange = InterjectionExchange::capture(
            "Check the edge case".into(),
            "Check the edge case".into(),
            &snapshot,
            &baseline,
        );
        let sending = json!({"queuedMessages":[{
            "id":"steer","taskId":"watch","text":"Check the edge case",
            "status":"sending","origin":"steering"
        }]});
        assert_eq!(
            exchange.project(&sending, "watch", &baseline).status,
            "Steering into the current turn…"
        );

        let peer_only = vec![
            baseline[0].clone(),
            Rc::new(json!({
                "id":"peer","taskId":"watch","role":"user",
                "senderAgentId":"peer-agent","text":"Check the edge case"
            })),
        ];
        assert!(
            exchange
                .project(&json!({"queuedMessages":[]}), "watch", &peer_only)
                .response_id
                .is_none(),
            "a peer message with the same text is not the steer acknowledgement"
        );

        let replied = vec![
            Rc::new(json!({
                "id":"assistant","taskId":"watch","role":"assistant",
                "text":"Working\nI checked it.","streamStatus":"streaming"
            })),
            Rc::new(json!({
                "id":"accepted","taskId":"watch","role":"user",
                "text":"Check the edge case"
            })),
        ];
        let projection = exchange.project(&json!({"queuedMessages":[]}), "watch", &replied);
        assert_eq!(projection.response_id.as_deref(), Some("assistant"));
        assert_eq!(
            projection.response_text.as_deref(),
            Some("Working\nI checked it.")
        );
        assert_eq!(projection.status, "Receiving reply…");

        let fallback = json!({"queuedMessages":[{
            "id":"steer","taskId":"watch","text":"Check the edge case",
            "status":"queued","origin":"steering"
        }]});
        assert_eq!(
            exchange.project(&fallback, "watch", &baseline).status,
            "Steer unavailable · queued for the next turn"
        );
    }

    /// The historical selection: stable newest-first sort, then truncate.
    fn newest_ids(events: &[Value], limit: usize) -> Vec<String> {
        let mut rows = events
            .iter()
            .filter(|event| event["taskId"] == "a" && at(event, "createdAt") >= 100)
            .collect::<Vec<_>>();
        rows.sort_by_key(|event| std::cmp::Reverse(at(event, "createdAt")));
        rows.iter().take(limit).map(|event| field(event, "id")).collect()
    }

    fn ids(rows: &[Value]) -> Vec<String> {
        rows.iter().map(|row| field(row, "id")).collect()
    }

    fn scan_events(count: usize) -> Vec<Value> {
        let mut events = (0..count)
            .map(|index| {
                // Scrambled timestamps with many ties, some before the turn.
                json!({"id":format!("e{index}"),"taskId":"a","kind":"output",
                    "title":"Output","createdAt":90 + (index * 7 % 23) as i64})
            })
            .collect::<Vec<_>>();
        events.push(json!({"id":"foreign","taskId":"b","kind":"tool","title":"No","createdAt":999}));
        events
    }

    #[::core::prelude::v1::test]
    fn watcher_live_activity_keeps_the_newest_eight_in_stable_order() {
        let mut events = scan_events(40);
        events.extend([
            json!({"id":"p1","taskId":"a","kind":"agent_progress","title":"First","createdAt":500}),
            json!({"id":"p2","taskId":"a","kind":"agent_progress","title":"Second","createdAt":500}),
            json!({"id":"t1","taskId":"a","kind":"tool","title":"cargo test","createdAt":400}),
            json!({"id":"t2","taskId":"a","kind":"computer","title":"  ","createdAt":450}),
            json!({"id":"s","taskId":"a","kind":"status","title":"turn.failed","createdAt":600}),
        ]);
        let snapshot = json!({"tasks":[{"id":"a","status":"running"}],
            "nativeMessageContext":{"a":{"latestUserAt":100}},"events":events.clone()});
        let state = WatcherProjection::new(&snapshot, "a", &[], &[]);
        assert_eq!(state.activity.len(), 8);
        assert_eq!(ids(&state.activity), newest_ids(&events, 8));
        assert_eq!(&ids(&state.activity)[..3], ["s", "p1", "p2"]);
        assert_eq!(state.progress.as_deref(), Some("Second"));
        assert_eq!(
            state.latest_tool, None,
            "an untitled latest tool does not fall back to an older one"
        );
        assert!(state.completion_failed);

        let no_turn = json!({"tasks":[{"id":"a","status":"running"}],"events":events});
        let state = WatcherProjection::new(&no_turn, "a", &[], &[]);
        assert!(state.activity.is_empty());
        assert!(state.progress.is_none() && state.latest_tool.is_none());
    }

    #[::core::prelude::v1::test]
    fn watcher_completed_activity_keeps_the_newest_two_hundred() {
        let events = scan_events(400);
        let snapshot = json!({"tasks":[{"id":"a","status":"idle"}],
            "nativeMessageContext":{"a":{"latestUserAt":100}},"events":events.clone()});
        let messages = vec![Rc::new(json!({"id":"answer","taskId":"a","role":"assistant",
            "text":"Done","createdAt":120}))];
        let state = WatcherProjection::new(&snapshot, "a", &[], &messages);
        assert!(state.final_reply.is_some());
        assert_eq!(state.activity.len(), 200);
        assert_eq!(ids(&state.activity), newest_ids(&events, 200));
        assert!(!state.completion_failed);
    }

    #[::core::prelude::v1::test]
    fn watcher_projection_cache_follows_its_inputs() {
        let snapshot = Rc::new(json!({"tasks":[{"id":"a","status":"idle"},
            {"id":"b","status":"idle"}]}));
        let records = std::sync::Arc::new(vec![]);
        let mut messages: Rc<im::Vector<Rc<Value>>> = Rc::new(im::Vector::new());
        let mut watcher = WatcherState::default();
        let first = watcher.projection(&snapshot, "a", &records, Some(&messages));
        let hit = watcher.projection(&snapshot, "a", &records, Some(&messages));
        assert!(Rc::ptr_eq(&first, &hit));

        let task = watcher.projection(&snapshot, "b", &records, Some(&messages));
        assert!(!Rc::ptr_eq(&first, &task));

        let before = watcher.projection(&snapshot, "a", &records, Some(&messages));
        let next_snapshot = Rc::new(snapshot.as_ref().clone());
        let after = watcher.projection(&next_snapshot, "a", &records, Some(&messages));
        assert!(!Rc::ptr_eq(&before, &after));
        assert_eq!(
            Rc::strong_count(&next_snapshot),
            1,
            "the cache must not retain a publication"
        );

        // An in-place style edit moves away from the weakly held allocation.
        Rc::make_mut(&mut messages).push_back(Rc::new(json!({"id":"m","taskId":"a",
            "role":"user","text":"Next","createdAt":1})));
        let edited = watcher.projection(&next_snapshot, "a", &records, Some(&messages));
        assert!(!Rc::ptr_eq(&after, &edited));
        assert_eq!(edited.request.as_deref(), Some("Next"));

        let missing = watcher.projection(&next_snapshot, "a", &records, None);
        assert!(!Rc::ptr_eq(&edited, &missing));
        assert!(Rc::ptr_eq(
            &missing,
            &watcher.projection(&next_snapshot, "a", &records, None)
        ));

        let next_records = std::sync::Arc::new(vec![json!({"id":"child","status":"running"})]);
        let children = watcher.projection(&next_snapshot, "a", &next_records, None);
        assert!(!Rc::ptr_eq(&missing, &children));
        assert_eq!(children.running_agents, 1);
    }
}

#[cfg(all(test, feature = "visual-export", feature = "performance-profiling"))]
mod native_tests {
    use super::*;
    use core::prelude::v1::test;
    use gpui_kit::{TestAppContext, VisualTestContext};
    #[gpui_kit::test]
    fn watcher_pill_stays_on_status_rule_through_hover(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::surface_blend::initialize_for_ui_fixture();
            crate::native_motion::initialize_for_ui_fixture(cx);
        });
        design::set_interface_scale(125);
        let snapshot = Rc::new(json!({"settings":{"theme":"dark","interfaceFontSize":16},
            "tasks":[{"id":"watch","title":"Work","agentId":"agent","provider":"codex","status":"running","queue":[]}],
            "agents":[{"id":"agent","name":"Codex","provider":"codex"}],
            "workPlans":[{"id":"plan","taskId":"watch","title":"Work","status":"active","items":[]}],
            "subagentSessions":[],"messages":[],"events":[],"approvalRequests":[],"queuedMessages":[],"hosts":[],"channels":[]}));
        let mut retained = None;
        let (_, visual) = cx.add_window_view(|window, cx| {
            let pane =
                cx.new(|cx| ChatPane::performance_fixture("watch".into(), snapshot, window, cx));
            retained = Some(pane.clone());
            gpui_kit::component::Root::new(pane, window, cx)
        });
        let pane = retained.unwrap();
        visual.update(|window, _| window.activate_window());
        for width in [360., 700.] {
            for active in [true, false, true] {
                visual.update(|window, cx| {
                    if active {
                        pane.read(cx).focus.clone().focus(window, cx);
                    } else {
                        window.blur(cx);
                    }
                });
                visual.simulate_resize(size(gpui_kit::px(width), gpui_kit::px(800.)));
                draw(visual);
                draw(visual);
                let pill = visual
                    .debug_bounds("chat-watcher-toggle")
                    .expect("Watch pill");
                for position in [
                    pill.center(),
                    gpui_kit::point(gpui_kit::px(20.), gpui_kit::px(100.)),
                    pill.center(),
                ] {
                    visual.simulate_mouse_move(position, None, Default::default());
                    for _ in 0..20 {
                        visual.executor().advance_clock(Duration::from_millis(25));
                        visual.update(|window, cx| {
                            window.simulate_next_frame(cx);
                            window.draw(cx).clear(cx);
                        });
                        let pill = visual
                            .debug_bounds("chat-watcher-toggle")
                            .expect("Watch pill");
                        let bar = visual
                            .debug_bounds("pane-drawer-toolbar")
                            .expect("status bar");
                        assert!(
                            (pill.center().y - bar.top()).abs() <= gpui_kit::px(2.),
                            "Watch must straddle status rule on hover, active={active}: pill={pill:?}, bar={bar:?}"
                        );
                    }
                }
            }
        }
        design::set_interface_scale(100);
    }
    #[gpui_kit::test]
    fn watcher_interjection_bubbles_wrap_inside_narrow_panes(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::surface_blend::initialize_for_ui_fixture();
            crate::native_motion::initialize_for_ui_fixture(cx);
        });
        design::set_interface_scale(125);
        let snapshot = json!({"settings":{"theme":"dark","interfaceFontSize":16},
            "tasks":[{"id":"watch","title":"Work","status":"running","queue":[]}],
            "agents":[],"workPlans":[],"subagentSessions":[],"messages":[],
            "events":[],"approvalRequests":[],"queuedMessages":[],"hosts":[],"channels":[]});
        let (_, visual) = cx.add_window_view(|window, cx| {
            let pane = cx.new(|cx| ChatPane::performance_fixture(
                "watch".into(), Rc::new(snapshot.clone()), window, cx));
            pane.update(cx, |pane, cx| {
                pane.watcher.enabled = true;
                pane.watcher.interjection = Some(InterjectionExchange::capture(
                    "did you achieve this by running our script? or did you do it in pieces yourself?  I want an end 2 end dry run result i can stand behind.".into(),
                    "steer".into(), &snapshot, &[],
                ));
                pane.reconcile_history(vec![
                    json!({"id":"steer-user","taskId":"watch","role":"user","createdAt":10,"text":"steer"}),
                    json!({"id":"steer-reply","taskId":"watch","role":"assistant","createdAt":11,
                        "streamStatus":"complete","text":"The full dry run uses the existing script from start to finish. Every stage records its result so you can review the complete evidence and see exactly which checks passed before relying on the final outcome."}),
                ], true, cx);
            });
            gpui_kit::component::Root::new(pane, window, cx)
        });
        let mut wide_heights = None;
        for width in [700., 360., 320., 240., 185., 360.] {
            visual.simulate_resize(size(gpui_kit::px(width), gpui_kit::px(1000.)));
            draw(visual);
            draw(visual);
            let exchange = visual
                .debug_bounds("watcher-interject-exchange")
                .expect("exchange");
            let mut heights = Vec::new();
            for selector in ["watcher-interject-request", "watcher-interject-reply"] {
                let bubble = visual.debug_bounds(selector).expect("bubble");
                assert!(
                    bubble.left() >= exchange.left() && bubble.right() <= exchange.right(),
                    "{width}px bubble {selector} is clipped: {bubble:?} in {exchange:?}"
                );
                heights.push(bubble.size.height);
            }
            if width == 700. {
                wide_heights = Some(heights);
            } else if width == 240. {
                for (narrow, wide) in heights.iter().zip(wide_heights.as_ref().unwrap()) {
                    assert!(narrow > wide, "narrow bubbles must wrap onto more lines");
                }
            }
        }
        design::set_interface_scale(100);
    }
    #[gpui_kit::test]
    fn watcher_final_reply_toggle_stays_inside_without_status_bar(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::surface_blend::initialize_for_ui_fixture();
            crate::native_motion::initialize_for_ui_fixture(cx);
        });
        let snapshot = json!({"settings":{"theme":"dark","interfaceFontSize":14},
            "tasks":[{"id":"watch","title":"Work","status":"idle","queue":[]}],
            "agents":[],"workPlans":[],"subagentSessions":[],"messages":[],
            "events":[],"approvalRequests":[],"queuedMessages":[],"hosts":[],"channels":[]});
        let (_, visual) = cx.add_window_view(|window, cx| {
            let pane = cx.new(|cx| {
                ChatPane::performance_fixture("watch".into(), Rc::new(snapshot), window, cx)
            });
            gpui_kit::component::Root::new(pane, window, cx)
        });
        for width in [320., 800.] {
            visual.simulate_resize(size(px(width), px(600.)));
            draw(visual);
            draw(visual);
            assert!(visual.debug_bounds("pane-drawer-toolbar").is_none());
            let dock = visual
                .debug_bounds("chat-watch-mode-dock")
                .expect("independent Watch row");
            let pill = visual
                .debug_bounds("chat-watcher-toggle")
                .expect("visible Watch action");
            assert!(pill.top() >= dock.top() && pill.bottom() <= dock.bottom());
            assert!(dock.top() >= px(0.) && dock.bottom() <= px(600.));
        }
    }
    #[gpui_kit::test]
    fn watcher_completed_reply_replaces_live_sections_and_reveals_details_on_demand(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::surface_blend::initialize_for_ui_fixture();
            crate::native_motion::initialize_for_ui_fixture(cx);
        });
        let mut snapshot = json!({"settings":{"theme":"dark","interfaceFontSize":14},
            "tasks":[{"id":"watch","title":"Finish work","status":"idle","queue":[]}],
            "agents":[],"nativeMessageContext":{"watch":{"latestUserAt":10}},
            "workPlans":[{"id":"plan","taskId":"watch","title":"Delivery plan","status":"closed",
                "createdAt":10,"items":[{"id":"step","title":"Ship it","status":"completed"}]}],
            "subagentSessions":[],"messages":[
                {"id":"user","taskId":"watch","role":"user","createdAt":10,"text":"Finish work"},
                {"id":"answer","taskId":"watch","role":"assistant","createdAt":22,
                    "phase":"final_answer","streamStatus":"complete","text":"Finished the requested work."}],
            "events":[{"id":"tool","taskId":"watch","kind":"tool","title":"Verified the result","createdAt":15},
                {"id":"done","taskId":"watch","kind":"status","title":"turn.completed","createdAt":21}],
            "approvalRequests":[],"queuedMessages":[],"hosts":[],"channels":[]});
        let mut retained = None;
        let (_, visual) = cx.add_window_view(|window, cx| {
            let pane = cx.new(|cx| {
                ChatPane::performance_fixture("watch".into(), Rc::new(snapshot.clone()), window, cx)
            });
            pane.update(cx, |pane, cx| {
                pane.reconcile_history(snapshot["messages"].as_array().unwrap().clone(), true, cx);
                pane.watcher.enabled = true;
                pane.activity.update(cx, |activity, cx| {
                    activity.set_watch_goal_fixture(
                        Some(json!({"objective":"Complete the goal","status":"complete"})),
                        cx,
                    )
                });
            });
            retained = Some(pane.clone());
            gpui_kit::component::Root::new(pane, window, cx)
        });
        visual.simulate_resize(size(px(720.), px(900.)));
        draw(visual);
        draw(visual);
        assert!(visual.debug_bounds("watcher-final-reply").is_some());
        assert!(visual.debug_bounds("watcher-completed-success").is_some());
        visual.simulate_resize(size(px(320.), px(900.)));
        draw(visual);
        let card = visual
            .debug_bounds("watcher-final-reply")
            .expect("completed card in narrow pane");
        let outcome = visual
            .debug_bounds("watcher-completed-success")
            .expect("outcome icon");
        assert!(card.left() >= px(0.) && card.right() <= px(320.));
        assert!(outcome.left() >= card.left() && outcome.right() <= card.right());
        for hidden in [
            "watcher-now",
            "watcher-plan",
            "watcher-activity",
            "watcher-agents",
            "watcher-completed-plan",
            "watcher-completed-goal",
            "watcher-completed-activity",
        ] {
            assert!(
                visual.debug_bounds(hidden).is_none(),
                "{hidden} stays out of the completed surface"
            );
        }
        for (link, detail) in [
            ("watcher-completed-plan-link", "watcher-completed-plan"),
            ("watcher-completed-goal-link", "watcher-completed-goal"),
            (
                "watcher-completed-activity-link",
                "watcher-completed-activity",
            ),
        ] {
            let bounds = visual.debug_bounds(link).expect("completed detail link");
            visual.simulate_click(bounds.center(), Default::default());
            draw(visual);
            assert!(
                visual.debug_bounds(detail).is_some(),
                "{link} reveals {detail}"
            );
        }
        snapshot["tasks"][0]["status"] = json!("failed");
        snapshot["events"][1]["title"] = json!("turn.failed");
        retained.unwrap().update(visual, |pane, cx| {
            pane.sync(Rc::new(snapshot), Some("failed".into()), cx)
        });
        draw(visual);
        assert!(visual.debug_bounds("watcher-completed-failed").is_some());
        assert!(visual.debug_bounds("watcher-completed-success").is_none());
    }
    fn draw(visual: &mut VisualTestContext) {
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
    }
    #[gpui_kit::test]
    fn pane_mode_tracks_animation_target_and_restore_cancels_motion(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (_, visual) = cx.add_window_view(|window, cx| {
            let pane = cx.new(|cx| {
                ChatPane::performance_fixture(
                    "mode-fixture".into(),
                    Rc::new(json!({"settings":{},"tasks":[],"messages":[],"events":[]})),
                    window,
                    cx,
                )
            });
            pane.update(cx, |pane, cx| {
                for enabled in [false, true] {
                    pane.restore_watch_mode(enabled, cx);
                    pane.watcher.modal_open = true;
                    assert_eq!(
                        pane.persisted_watch_mode(),
                        enabled,
                        "modal state is not pane mode"
                    );
                    pane.watcher.modal_open = false;
                    pane.toggle_watcher(window, cx);
                    assert_eq!(pane.persisted_watch_mode(), !enabled);
                    pane.restore_watch_mode(enabled, cx);
                    assert_eq!(pane.persisted_watch_mode(), enabled);
                    assert!(!pane.watcher.transitioning);
                    assert!(pane.watcher.transition_task.is_none());
                }
            });
            gpui_kit::component::Root::new(pane, window, cx)
        });
        visual.run_until_parked();
    }

    #[gpui_kit::test]
    fn ux_sweep_watch_readable_activity_metadata_stays_bounded(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::surface_blend::initialize_for_ui_fixture();
            crate::native_motion::initialize_for_ui_fixture(cx);
        });
        for theme in ["light", "dark"] {
            for width in [320., 900.] {
                let snapshot = json!({"settings":{"theme":theme,"interfaceFontSize":14,"terminalFont":"Menlo"},
                    "tasks":[{"id":"watch","title":"Current task","agentId":"agent","provider":"codex","status":"running","updatedAt":40,"queue":[]}],
                    "agents":[{"id":"agent","name":"Codex","provider":"codex"}],
                    "nativeMessageContext":{"watch":{"latestUserAt":10}},
                    "messages":[],"subagentSessions":[],"workPlans":[],
                    "events":[{"id":"event","taskId":"watch","kind":"tool","title":"A long terminal activity description stays on one line beside the stacked metadata.\nEven multiline tool commands must truncate rather than expanding this activity row.","createdAt":20}],
                    "approvalRequests":[],"queuedMessages":[],"hosts":[],"channels":[]});
                let mut retained = None;
                let (_, visual) = cx.add_window_view(|window, cx| {
                    let pane = cx.new(|cx| {
                        let mut pane = ChatPane::performance_fixture("watch".into(), Rc::new(snapshot), window, cx);
                        pane.watcher.enabled = true;
                        pane
                    });
                    pane.update(cx, |pane, cx| pane.activity.update(cx, |view, cx| {
                        view.set_watch_goal_fixture(Some(json!({"status":"active","objective":"Goal objective","tokensUsed":124000,"tokenBudget":2000000,"createdAt":1,"updatedAt":30})), cx);
                    }));
                    retained = Some(pane.clone());
                    gpui_kit::component::Root::new(pane, window, cx)
                });
                let pane = retained.unwrap();
                visual.simulate_resize(size(gpui_kit::px(width), gpui_kit::px(1100.)));
                draw(visual);
                draw(visual);
                assert!(
                    visual.debug_bounds("watcher-goal").is_none(),
                    "the full goal interface is removed from Watch"
                );
                assert!(
                    visual.debug_bounds("watcher-task-summary").is_some(),
                    "the task/work-plan card stays mounted"
                );
                let slot = visual.debug_bounds("watcher-card-slot").unwrap();
                let pill = visual.debug_bounds("watcher-goal-pill").unwrap();
                assert!(
                    pill.top() < slot.bottom() && pill.bottom() > slot.bottom(),
                    "goal pill straddles the card's bottom border"
                );
                assert!(visual.debug_bounds("watcher-goal-usage").is_some());
                assert!(visual.debug_bounds("watcher-goal-status").is_some());
                assert!(visual.debug_bounds("watcher-card-previous").is_none());
                assert!(visual.debug_bounds("watcher-card-next").is_none());
                let kind = visual.debug_bounds("watcher-activity-type-0").unwrap();
                let time = visual.debug_bounds("watcher-activity-time-0").unwrap();
                let description = visual
                    .debug_bounds("watcher-activity-description-0")
                    .unwrap();
                assert!(
                    (time.center().y - kind.center().y).abs() <= px(1.),
                    "icon and timestamp share one line"
                );
                assert!(time.left() >= kind.right() && description.left() > time.right());
                assert!(
                    (description.center().y - time.center().y).abs() <= px(2.),
                    "description shares the activity line"
                );
                assert!(
                    description.right()
                        <= visual.debug_bounds("watcher-activity").unwrap().right() + px(1.)
                );
                assert!(
                    description.size.height >= px(15.) && description.size.height <= px(16.1),
                    "readable activity remains one bounded line: {description:?}"
                );
                assert!(
                    kind.size.height <= px(10.5)
                        && time.size.height >= px(15.)
                        && time.size.height <= px(16.1),
                    "timestamp uses the readable secondary text line"
                );
                pane.update(visual, |pane, cx| pane.activity.update(cx, |view, cx| {
                    view.set_watch_goal_fixture(Some(json!({"status":"paused","objective":"Goal objective","tokensUsed":125000,"tokenBudget":2000000,"createdAt":1,"updatedAt":50})), cx);
                }));
                draw(visual);
                draw(visual);
                assert!(
                    visual.debug_bounds("watcher-goal-pill").is_some(),
                    "paused goals remain a compact status pill"
                );
                assert!(
                    visual.debug_bounds("watcher-task-summary").is_some(),
                    "goal updates never replace the work card"
                );
                pane.update(visual, |pane, cx| {
                    pane.activity
                        .update(cx, |view, cx| view.set_watch_goal_fixture(None, cx))
                });
                draw(visual);
                draw(visual);
                assert!(visual.debug_bounds("watcher-goal-pill").is_none());
            }
        }
    }

    #[gpui_kit::test]
    fn watcher_columns_follow_pane_aspect_and_resize_without_losing_content(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::surface_blend::initialize_for_ui_fixture();
            crate::native_motion::initialize_for_ui_fixture(cx);
        });
        for theme in ["light", "dark"] {
            let snapshot = json!({"settings":{"theme":theme,"interfaceFontSize":14},
                "tasks":[{"id":"watch","title":"Responsive Watch","agentId":"agent","status":"running","queue":[]}],
                "agents":[{"id":"agent","name":"Codex","provider":"codex"}],
                "workPlans":[{"id":"plan","taskId":"watch","title":"Current plan","status":"active","createdAt":20,
                    "items":[{"id":"step","title":"Verify responsive layout","status":"in_progress"}]}],
                "subagentSessions":[{"id":"child","parentTaskId":"watch","title":"A long subagent title that still fits its column","status":"running","createdAt":20}],
                "events":[{"id":"event","taskId":"watch","kind":"tool","title":"Checking native geometry","createdAt":21}],
                "messages":[],"approvalRequests":[],"queuedMessages":[],"hosts":[],"channels":[]});
            let (_, visual) = cx.add_window_view(|window, cx| {
                let pane = cx.new(|cx| {
                    let mut pane = ChatPane::performance_fixture(
                        "watch".into(),
                        Rc::new(snapshot),
                        window,
                        cx,
                    );
                    pane.watcher.enabled = true;
                    pane
                });
                gpui_kit::component::Root::new(pane, window, cx)
            });
            for (width, height, landscape) in [
                (1200., 660., true),
                (660., 1000., false),
                (800., 800., false),
                (800., 600., true),
                (320., 600., false),
                (660., 400., false),
                (1200., 660., true),
            ] {
                visual.simulate_resize(size(px(width), px(height)));
                draw(visual);
                draw(visual);
                draw(visual);
                let root = visual.debug_bounds("chat-watcher").unwrap();
                let body = visual.debug_bounds("watcher-body").unwrap();
                let now = visual.debug_bounds("watcher-now").unwrap();
                let plan = visual.debug_bounds("watcher-plan").unwrap();
                let secondary = visual.debug_bounds("watcher-secondary").unwrap();
                let agents = visual.debug_bounds("watcher-agents").unwrap();
                let activity = visual.debug_bounds("watcher-activity").unwrap();
                assert!(
                    plan.top() >= now.bottom(),
                    "current update spans above both columns"
                );
                assert!(
                    activity.top() >= agents.bottom(),
                    "activity follows subagents"
                );
                if landscape {
                    assert!(
                        (plan.top() - secondary.top()).abs() <= px(1.),
                        "landscape aligns column tops: {plan:?}, {secondary:?}"
                    );
                    assert!(
                        secondary.left() >= plan.right() + px(19.),
                        "landscape columns do not overlap"
                    );
                    assert!(
                        (plan.size.width - secondary.size.width).abs() <= px(2.),
                        "columns share available width"
                    );
                    assert!(
                        body.size.width > px(700.),
                        "landscape uses the available width"
                    );
                } else {
                    assert!(
                        agents.top() >= plan.bottom() + px(19.),
                        "portrait and narrow layouts stack: {plan:?}, {agents:?}"
                    );
                    assert!(
                        (plan.size.width - body.size.width).abs() <= px(2.),
                        "stacked plan fills the body"
                    );
                }
                for bounds in [
                    now,
                    plan,
                    secondary,
                    agents,
                    activity,
                    visual.debug_bounds("watcher-agent-row-0").unwrap(),
                ] {
                    assert!(
                        bounds.left() >= body.left() - px(1.)
                            && bounds.right() <= body.right() + px(1.),
                        "content fits after resize: {bounds:?} in {body:?}"
                    );
                }
                let dock = visual.debug_bounds("watcher-interject-dock").unwrap();
                assert!(
                    (dock.center().x - root.center().x).abs() <= px(1.),
                    "controls stay centered"
                );
                assert!(
                    (root.bottom() - dock.bottom()).abs() <= px(1.),
                    "controls stay at the bottom"
                );
            }
        }
    }

    #[gpui_kit::test]
    fn watcher_build_indicator_mounts_and_clears_after_completion(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::surface_blend::initialize_for_ui_fixture();
            crate::native_motion::initialize_for_ui_fixture(cx);
        });
        for theme in ["light", "dark"] {
            let mut snapshot = json!({"settings":{"theme":theme},
            "tasks":[{"id":"watch","projectId":"p","title":"Build work","agentId":"agent","provider":"codex","status":"running","queue":[]}],
            "agents":[{"id":"agent","name":"Codex","provider":"codex"}],
            "buildRuns":[{"id":"build","projectId":"p","ownerTaskId":"watch","status":"running","requestIds":["r"],"leaseExpiresAt":i64::MAX}],
            "buildRequests":[{"id":"r","projectId":"p","taskId":"watch","title":"Compile desktop with a long descriptive build title that must fit a narrow pane"}],
            "workPlans":[],"subagentSessions":[],"messages":[],"events":[],"approvalRequests":[],"hosts":[],"channels":[]});
            let mut retained = None;
            let (_, visual) = cx.add_window_view(|window, cx| {
                let pane = cx.new(|cx| {
                    ChatPane::performance_fixture(
                        "watch".into(),
                        Rc::new(snapshot.clone()),
                        window,
                        cx,
                    )
                });
                pane.update(cx, |pane, _| pane.watcher.enabled = true);
                retained = Some(pane.clone());
                gpui_kit::component::Root::new(pane, window, cx)
            });
            visual.simulate_resize(size(gpui_kit::px(360.), gpui_kit::px(800.)));
            draw(visual);
            draw(visual);
            for width in [320., 900.] {
                visual.simulate_resize(size(px(width), px(800.)));
                draw(visual);
                draw(visual);
                let pill = visual
                    .debug_bounds("watcher-build")
                    .expect("running build pill");
                let card = visual.debug_bounds("watcher-plan").unwrap();
                let line = visual.debug_bounds("watcher-live-line").unwrap();
                assert!(
                    pill.top() > line.bottom(),
                    "build status follows animated progress"
                );
                assert!(
                    (pill.center().y - card.top()).abs() <= px(1.),
                    "pill straddles top border: {pill:?} {card:?}"
                );
                assert!(
                    (pill.center().x - card.center().x).abs() <= px(1.),
                    "pill is centered on card"
                );
                assert!(
                    pill.left() >= card.left() && pill.right() <= card.right(),
                    "long build title fits narrow card"
                );
                visual.update(|window, _| {
                let palette = design::palette(&Value::Null, WindowAppearance::Dark);
                let expected = pill.scale(window.scale_factor());
                let fill = crate::surface_blend::floating_control_background(palette.panel, true);
                let fill = fill.backdrop_blur(fill.backdrop_blur_radius() * window.scale_factor());
                let near = |a: gpui_kit::ScaledPixels, b: gpui_kit::ScaledPixels| (a.as_f32() - b.as_f32()).abs() < 0.6;
                assert!(window.painted_quads().iter().any(|quad| {
                    quad.background == fill
                        && near(quad.bounds.origin.x, expected.origin.x)
                        && near(quad.bounds.origin.y, expected.origin.y)
                        && near(quad.bounds.size.width, expected.size.width)
                        && near(quad.bounds.size.height, expected.size.height)
                }), "pill uses the same dark floating surface as Chat/Steer: expected {expected:?}, nearby {:?}",
                    window.painted_quads().iter().filter(|quad| (quad.bounds.origin.y.as_f32() - expected.origin.y.as_f32()).abs() < 5.)
                        .map(|quad| (quad.bounds, quad.background == fill, quad.background)).collect::<Vec<_>>());
            });
            }
            snapshot["buildRuns"][0]["status"] = json!("succeeded");
            let pane = retained.unwrap();
            pane.update(visual, |pane, cx| {
                pane.sync(Rc::new(snapshot.clone()), Some("active".into()), cx)
            });
            draw(visual);
            draw(visual);
            assert!(
                visual.debug_bounds("watcher-build").is_none(),
                "completed build removes spinner"
            );
            snapshot["buildRequests"][0]["status"] = json!("ready");
            pane.update(visual, |pane, cx| {
                pane.sync(Rc::new(snapshot.clone()), Some("active".into()), cx)
            });
            draw(visual);
            draw(visual);
            assert!(
                visual.debug_bounds("watcher-build").is_some(),
                "waiting request remains visible"
            );
            snapshot["buildRequests"][0]["status"] = json!("cancelled");
            pane.update(visual, |pane, cx| {
                pane.sync(Rc::new(snapshot), Some("active".into()), cx)
            });
            draw(visual);
            draw(visual);
            assert!(
                visual.debug_bounds("watcher-build").is_none(),
                "cancelled request clears"
            );
        }
    }

    struct WatchPair(Vec<Entity<ChatPane>>);
    impl Render for WatchPair {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().flex().children(
                self.0
                    .iter()
                    .map(|pane| div().flex_1().min_w_0().h_full().child(pane.clone())),
            )
        }
    }
    #[gpui_kit::test]
    fn watcher_short_card_matches_tallest_current_neighbour(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::surface_blend::initialize_for_ui_fixture();
            crate::native_motion::initialize_for_ui_fixture(cx);
        });
        let mut panes = Vec::new();
        let (_, visual) = cx.add_window_view(|window, cx| {
            for (task, count) in [("tall", 6), ("short", 1)] {
                let snapshot = json!({"settings":{"theme":"dark","interfaceFontSize":14},
                    "tasks":[{"id":task,"title":"Work","agentId":"agent","status":"running","queue":[]}],
                    "agents":[{"id":"agent","name":"Codex","provider":"codex"}],
                    "workPlans":[{"id":task,"taskId":task,"title":"Current plan","status":"active","createdAt":20,
                        "items":(0..count).map(|n| json!({"id":format!("step-{n}"),"title":"Work item","status":"pending"})).collect::<Vec<_>>() }],
                    "subagentSessions":[],"messages":[],"events":[],"approvalRequests":[],"queuedMessages":[],"hosts":[],"channels":[]});
                let pane = cx.new(|cx| {
                    let mut pane = ChatPane::performance_fixture(task.into(), Rc::new(snapshot), window, cx);
                    pane.watcher.enabled = true;
                    pane
                });
                panes.push(pane.clone());
            }
            let pair = cx.new(|_| WatchPair(panes.clone()));
            gpui_kit::component::Root::new(pair, window, cx)
        });
        visual.simulate_resize(size(px(1600.), px(1200.)));
        draw(visual);
        draw(visual);
        draw(visual);
        let shortest = visual.debug_bounds("watcher-plan").unwrap();
        let agents = visual.debug_bounds("watcher-agents").unwrap();
        assert!(
            agents.top() >= shortest.bottom(),
            "portrait split panes stay stacked inside a landscape workspace window"
        );
        visual.update(|window, _| {
            let id = window.window_handle().window_id();
            WATCH_CARD_HEIGHTS.with(|entries| {
                let entries = entries.borrow();
                let heights: Vec<_> = entries
                    .iter()
                    .filter(|entry| entry.window == id)
                    .map(|entry| entry.height)
                    .collect();
                assert_eq!(heights.len(), 2);
                let max = heights.iter().copied().fold(px(0.), Pixels::max);
                let min = heights.iter().copied().fold(max, Pixels::min);
                assert!(max > min + px(60.), "fixture has distinct natural heights");
                assert!(
                    (shortest.size.height - max).abs() < px(2.),
                    "short card shares tallest content height: {shortest:?}, {max:?}"
                );
            });
        });
    }
    #[gpui_kit::test]
    fn watcher_history_grows_the_card_and_moves_following_content(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::surface_blend::initialize_for_ui_fixture();
            crate::native_motion::initialize_for_ui_fixture(cx);
        });
        let snapshot = json!({"settings":{"theme":"dark","interfaceFontSize":14},
            "tasks":[{"id":"watch","title":"Work","agentId":"agent","status":"running","queue":[]}],
            "agents":[{"id":"agent","name":"Codex","provider":"codex"}],
            "workPlans":[
                {"id":"new","taskId":"watch","title":"Current","status":"active","createdAt":20,"items":[{"id":"a","title":"Current step","status":"pending"}]},
                {"id":"old","taskId":"watch","title":"Earlier work","status":"completed","createdAt":10,"items":[{"id":"b","title":"Earlier step","status":"completed"}]}],
            "subagentSessions":[],"messages":[],"events":[],"approvalRequests":[],"queuedMessages":[],"hosts":[],"channels":[]});
        let (_, visual) = cx.add_window_view(|window, cx| {
            let pane = cx.new(|cx| {
                let mut pane =
                    ChatPane::performance_fixture("watch".into(), Rc::new(snapshot), window, cx);
                pane.watcher.enabled = true;
                pane
            });
            gpui_kit::component::Root::new(pane, window, cx)
        });
        visual.simulate_resize(size(px(800.), px(1200.)));
        draw(visual);
        draw(visual);
        let before = visual.debug_bounds("watcher-plan").unwrap();
        let below = visual.debug_bounds("watcher-agents").unwrap();
        let toggle = visual.debug_bounds("work-plan-popup-history").unwrap();
        visual.simulate_click(toggle.center(), Default::default());
        draw(visual);
        draw(visual);
        let expanded = visual.debug_bounds("watcher-plan").unwrap();
        let moved = visual.debug_bounds("watcher-agents").unwrap();
        assert!(
            expanded.size.height > before.size.height + px(30.),
            "history expands card: {before:?} -> {expanded:?}"
        );
        assert!(
            moved.top() > below.top() + px(30.),
            "history pushes following content down"
        );
        let toggle = visual.debug_bounds("work-plan-popup-history").unwrap();
        visual.simulate_click(toggle.center(), Default::default());
        draw(visual);
        draw(visual);
        let collapsed = visual.debug_bounds("watcher-plan").unwrap();
        assert!(
            (collapsed.size.height - before.size.height).abs() < px(2.),
            "collapse restores intrinsic height"
        );
    }
    #[gpui_kit::test]
    fn watcher_interject_popover_keeps_the_watch_surface_and_retained_draft(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::surface_blend::initialize_for_ui_fixture();
            crate::native_motion::initialize_for_ui_fixture(cx);
        });
        for theme in ["light", "dark"] {
            let mut snapshot = json!({"settings":{"theme":theme,"interfaceFontSize":14},
                "tasks":[{"id":"watch","title":"Long workplan","agentId":"agent","provider":"codex","status":"running","queue":[]}],
                "agents":[{"id":"agent","name":"Codex","provider":"codex"}],
                "nativeMessageContext":{"watch":{"latestUserAt":10}},
                "workPlans":[{"id":"plan","taskId":"watch","title":"Ship the change","status":"active","createdAt":10,"updatedAt":10,
                    "items":(0..3).map(|i| json!({"id":format!("step-{i}"),"title":format!("Work item {i}"),"status":"pending"})).collect::<Vec<_>>() }],
                "subagentSessions":[
                    {"id":"child-1","parentTaskId":"watch","agentPath":"architecture","title":"Saved Layout Architecture","status":"running","createdAt":10,"updatedAt":10},
                    {"id":"child-2","parentTaskId":"watch","agentPath":"model","title":"Saved Layout Model","status":"running","createdAt":11,"updatedAt":11},
                    {"id":"child-3","parentTaskId":"watch","agentPath":"preview","title":"Saved Layout Preview","status":"running","createdAt":12,"updatedAt":12},
                    {"id":"child-4","parentTaskId":"watch","agentPath":"state","title":"Watcher State Map","status":"running","createdAt":13,"updatedAt":13}],
                "messages":[],"events":[{"id":"update","taskId":"watch","kind":"agent_progress","title":"Checking the implementation","createdAt":11}],
                "approvalRequests":[],"queuedMessages":[],"hosts":[],"channels":[]});
            let mut retained = None;
            let (_, visual) = cx.add_window_view(|window, cx| {
                let pane = cx.new(|cx| {
                    ChatPane::performance_fixture(
                        "watch".into(),
                        Rc::new(snapshot.clone()),
                        window,
                        cx,
                    )
                });
                pane.update(cx, |pane, cx| {
                    assert!(pane.restore_draft("Keep this draft", window, cx));
                });
                retained = Some(pane.clone());
                gpui_kit::component::Root::new(pane, window, cx)
            });
            let pane = retained.unwrap();
            for width in [320., 800.] {
                snapshot["tasks"][0]["status"] = json!("running");
                snapshot["workPlans"][0]["status"] = json!("active");
                snapshot["approvalRequests"] = json!([]);
                for session in snapshot["subagentSessions"].as_array_mut().unwrap() {
                    session["status"] = json!("running");
                }
                pane.update(visual, |pane, cx| {
                    pane.watcher.finished_expanded = false;
                    pane.sync(Rc::new(snapshot.clone()), Some("active".into()), cx)
                });
                visual.simulate_resize(size(gpui_kit::px(width), gpui_kit::px(600.)));
                draw(visual);
                let header = visual
                    .debug_bounds("chat-pane-header")
                    .expect("mode switch header remains mounted");
                let toggle = visual
                    .debug_bounds("chat-watcher-toggle")
                    .expect("single Watch action");
                let mode_dock = visual
                    .debug_bounds("chat-watch-mode-dock")
                    .expect("bottom mode dock");
                let status_bar = visual
                    .debug_bounds("pane-drawer-toolbar")
                    .expect("chat status bar");
                assert!(
                    (toggle.center().x - mode_dock.center().x).abs() <= gpui_kit::px(1.),
                    "Watch action stays centered in the bottom dock: {toggle:?} in {mode_dock:?}"
                );
                assert!(
                    (mode_dock.center().y - status_bar.top()).abs() <= gpui_kit::px(1.),
                    "Watch pill retains its original position centered on the status-bar top rule: pill={mode_dock:?}, bar={status_bar:?}"
                );
                assert!(
                    visual.debug_bounds("work-plan-menu-pill").is_none(),
                    "the status bar no longer duplicates the Work Plan surface"
                );
                assert!(
                    visual.debug_bounds("agent-map-pill").is_none(),
                    "the superseded Agent Map action is removed from the status bar"
                );
                assert!(
                    visual.debug_bounds("chat-mode-chat").is_none(),
                    "only the destination action is mounted"
                );
                visual.simulate_click(toggle.center(), Default::default());
                visual
                    .executor()
                    .advance_clock(std::time::Duration::from_millis(601));
                draw(visual);
                let root = visual
                    .debug_bounds("chat-watcher")
                    .expect("Watcher mounted");
                let chat = visual
                    .debug_bounds("chat-mode-chat")
                    .expect("single Chat action");
                assert!(
                    visual.debug_bounds("chat-watcher-toggle").is_none(),
                    "the Watch action is replaced instead of selected"
                );
                assert!(
                    (root.size.width - gpui_kit::px(width)).abs() <= gpui_kit::px(1.),
                    "Watcher owns the pane body"
                );
                assert!((root.bottom() - gpui_kit::px(600.)).abs() <= gpui_kit::px(1.));
                assert!(root.top() >= header.bottom() - gpui_kit::px(1.));
                visual.update(|window, _| {
                    let palette = design::palette(&snapshot["settings"], window.appearance());
                    let surface = gpui_kit::Bounds::new(
                        header.origin,
                        size(header.size.width, root.bottom() - header.top()),
                    )
                    .scale(window.scale_factor());
                    let muted_watch_surface = design::surface_color(mix_rgb(
                        palette.paper,
                        palette.panel,
                        if palette.dark { 0.28 } else { 0.55 },
                    ));
                    assert!(
                        !window.painted_quads().iter().any(|quad| {
                            quad.background == muted_watch_surface.into() && quad.bounds == surface
                        }),
                        "Watch must not mask the normal pane background and activity animation"
                    );
                });
                let interject_dock = visual
                    .debug_bounds("watcher-interject-dock")
                    .expect("steer composer remains at the bottom of Watch");
                assert!(
                    chat.left() < root.center().x && chat.top() < root.center().y,
                    "the back arrow sits at the top left"
                );
                assert!((interject_dock.bottom() - root.bottom()).abs() <= gpui_kit::px(1.));
                assert!(
                    interject_dock.left() >= root.left() && interject_dock.right() <= root.right()
                );
                assert!(visual.debug_bounds("watcher-interject-composer").is_some());
                let hide = visual
                    .debug_bounds("watch-composer-hide")
                    .expect("centered hide control");
                let composer = visual.debug_bounds("watcher-interject-composer").unwrap();
                assert!((hide.center().x - composer.center().x).abs() <= px(1.));
                assert!(hide.bottom() <= composer.top());
                pane.update_in(visual, |pane, window, cx| {
                    pane.composer
                        .update(cx, |input, cx| input.set_value("Hidden draft", window, cx));
                });
                draw(visual);
                draw(visual);
                let hide = visual.debug_bounds("watch-composer-hide").unwrap();
                visual.simulate_click(hide.center(), Default::default());
                draw(visual);
                draw(visual);
                pane.read_with(visual, |pane, _| {
                    assert!(pane.watcher.composer_hidden, "hide button activated")
                });
                assert!(visual.debug_bounds("watcher-interject-composer").is_none());
                assert!(visual.debug_bounds("watch-composer-hide").is_none());
                let show = visual
                    .debug_bounds("watch-composer-show")
                    .expect("only show icon remains");
                visual.simulate_keystrokes("x");
                pane.update_in(visual, |pane, window, cx| {
                    assert!(pane.watcher.composer_hidden);
                    assert!(!pane.composer_keyboard_available(window, cx));
                    assert_eq!(pane.composer.read(cx).value().as_ref(), "Hidden draft");
                });
                visual.simulate_click(show.center(), Default::default());
                draw(visual);
                draw(visual);
                assert!(visual.debug_bounds("watcher-interject-composer").is_some());
                pane.update_in(visual, |pane, window, cx| {
                    assert!(!pane.watcher.composer_hidden);
                    assert!(pane.composer_keyboard_available(window, cx));
                    assert_eq!(pane.composer.read(cx).value().as_ref(), "Hidden draft");
                    pane.composer.update(cx, |input, cx| {
                        input.set_value("Keep this draft", window, cx);
                        input.set_cursor_position(
                            gpui_kit::component::input::Position::new(0, 0),
                            window,
                            cx,
                        );
                    });
                });
                assert!(
                    visual.debug_bounds("send").is_none(),
                    "chat composer is hidden in Watch mode"
                );
                assert!(
                    visual.debug_bounds("working-plan-toggle").is_none(),
                    "plan access moved out of status pill"
                );
                assert!(visual.debug_bounds("watcher-now").is_some());
                let update = visual
                    .debug_bounds("watcher-latest-update")
                    .expect("the update remains visible without a heading");
                let line = visual
                    .debug_bounds("watcher-live-line")
                    .expect("the live line remains visible");
                let plan = visual
                    .debug_bounds("watcher-plan")
                    .expect("watch plan slot");
                assert!(
                    update.top() >= line.bottom() - gpui_kit::px(1.),
                    "the pulsing line leads the update: {line:?} before {update:?}"
                );
                assert!(
                    plan.top() >= line.bottom(),
                    "the reserved plan slot starts after the update: {plan:?} after {line:?}"
                );
                assert!(visual.debug_bounds("watcher-live-bar").is_none());
                assert!(visual.debug_bounds("watcher-agents").is_some());
                assert!(visual.debug_bounds("watcher-activity").is_some());
                let body = visual.debug_bounds("watcher-body").expect("inset body");
                assert!(
                    body.left() >= root.left() + gpui_kit::px(43.),
                    "Watch content keeps the added outer inset: {body:?} in {root:?}"
                );
                assert!(visual.debug_bounds("watcher-agent-cards").is_some());
                if width >= 800. {
                    let cards = [
                        visual
                            .debug_bounds("watcher-agent-row-0")
                            .expect("agent card"),
                        visual
                            .debug_bounds("watcher-agent-row-1")
                            .expect("agent card"),
                        visual
                            .debug_bounds("watcher-agent-row-2")
                            .expect("agent card"),
                        visual
                            .debug_bounds("watcher-agent-row-3")
                            .expect("agent card"),
                    ];
                    assert!(cards[1].top() >= cards[0].bottom());
                    assert!(cards[2].top() >= cards[1].bottom());
                    assert!(cards[3].top() >= cards[2].bottom());
                }
                visual.update(|window, cx| {
                    pane.update(cx, |pane, cx| {
                        assert!(pane.composer_keyboard_available(window, cx));
                    })
                });
                pane.read_with(visual, |pane, cx| {
                    assert_eq!(
                        pane.composer.read(cx).value().to_string(),
                        "Keep this draft"
                    )
                });
                // Completion arrives through the same sync path as a real native publication.
                snapshot["tasks"][0]["status"] = json!("idle");
                snapshot["workPlans"][0]["status"] = json!("closed");
                for session in snapshot["subagentSessions"].as_array_mut().unwrap() {
                    session["status"] = json!("completed");
                }
                pane.update(visual, |pane, cx| {
                    pane.sync(Rc::new(snapshot.clone()), Some("done".into()), cx)
                });
                draw(visual);
                pane.read_with(visual, |pane, cx| {
                    assert!(pane.watcher.enabled, "completion stays visible");
                    let messages: Vec<Rc<Value>> = pane
                        .transcripts
                        .get(&pane.task_id())
                        .map(|state| state.messages.iter().cloned().collect::<Vec<_>>())
                        .unwrap_or_default();
                    let state = WatcherProjection::new(
                        &pane.snapshot,
                        "watch",
                        &pane.companion.read(cx).records(),
                        &messages,
                    );
                    assert_eq!(state.status, "idle");
                    assert_eq!(state.plan.unwrap()["status"], "closed");
                    assert!(
                        !state.plan_active,
                        "a closed plan no longer occupies the plan card"
                    );
                    assert_eq!(state.finished_plan.unwrap()["id"], "plan");
                    assert_eq!(state.running_agents, 0);
                });
                let mut finished = visual
                    .debug_bounds("watcher-finished-agents")
                    .expect("completed agents are disclosed by a left-aligned link");
                if finished.bottom() > root.bottom() {
                    visual.simulate_event(gpui_kit::ScrollWheelEvent {
                        position: root.center(),
                        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
                            gpui_kit::px(0.),
                            gpui_kit::px(-600.),
                        )),
                        ..Default::default()
                    });
                    draw(visual);
                    finished = visual
                        .debug_bounds("watcher-finished-agents")
                        .expect("completed-agent disclosure stays mounted after scrolling");
                }
                visual.simulate_click(finished.center(), Default::default());
                draw(visual);
                let first_finished = visual
                    .debug_bounds("watcher-agent-row-0")
                    .or_else(|| {
                        visual.simulate_event(gpui_kit::ScrollWheelEvent {
                            position: finished.center(),
                            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
                                gpui_kit::px(0.),
                                gpui_kit::px(-600.),
                            )),
                            ..Default::default()
                        });
                        draw(visual);
                        visual.debug_bounds("watcher-agent-row-0")
                    })
                    .expect("finished agents render after their disclosure");
                assert!(
                    first_finished.top() >= finished.bottom() - gpui_kit::px(1.),
                    "finished rows stay below their disclosure: {first_finished:?} after {finished:?}"
                );
                let menu = visual
                    .debug_bounds("watcher-interject-menu")
                    .expect("embedded steer surface");
                let composer = visual
                    .debug_bounds("watcher-interject-composer")
                    .expect("steer composer");
                assert!(composer.left() >= menu.left() && composer.right() <= menu.right());
                visual.simulate_click(composer.center(), Default::default());
                draw(visual);
                visual.update(|window, cx| {
                    pane.update(cx, |pane, cx| {
                        let focus = pane.composer.read(cx).focus_handle(cx);
                        window.focus(&focus, cx);
                        assert!(pane.watcher.enabled);
                        assert!(pane.composer_keyboard_available(window, cx));
                    })
                });
                pane.read_with(visual, |pane, cx| {
                    assert_eq!(
                        pane.composer.read(cx).value().to_string(),
                        "Keep this draft"
                    )
                });
                // Composer height now includes the hide control; make this
                // keyboard assertion independent of the earlier click's caret.
                pane.update_in(visual, |pane, window, cx| {
                    pane.composer.update(cx, |input, cx| {
                        input.set_cursor_position(
                            gpui_kit::component::input::Position::new(0, 0),
                            window,
                            cx,
                        )
                    });
                });
                visual.simulate_keystrokes("space");
                draw(visual);
                assert!(
                    visual.debug_bounds("watcher-interject-menu").is_some(),
                    "Space is captured by the focused Steer composer instead of dismissing it"
                );
                pane.read_with(visual, |pane, cx| {
                    assert_eq!(
                        pane.composer.read(cx).value().to_string(),
                        " Keep this draft",
                        "Steer retains the typed space at the existing caret"
                    )
                });
                visual.simulate_keystrokes("backspace");
                visual.simulate_keystrokes("escape");
                draw(visual);
                visual
                    .executor()
                    .advance_clock(std::time::Duration::from_millis(601));
                draw(visual);
                assert!(
                    visual.debug_bounds("chat-watcher").is_none(),
                    "Escape returns to chat"
                );
                snapshot["approvalRequests"] = json!([{"id":"request","taskId":"watch","status":"pending","title":"Run tests","createdAt":20}]);
                visual.update(|window, cx| {
                    pane.update(cx, |pane, cx| {
                        pane.sync(Rc::new(snapshot.clone()), Some("request".into()), cx);
                        pane.toggle_watcher(window, cx);
                    })
                });
                visual
                    .executor()
                    .advance_clock(std::time::Duration::from_millis(601));
                draw(visual);
                assert!(
                    visual.debug_bounds("watcher-attention").is_some(),
                    "pending request stays visible"
                );
                visual.update(|window, cx| {
                    pane.update(cx, |pane, cx| {
                        pane.review_notification_request("request".into(), window, cx);
                        assert!(pane.approval_popup_open);
                    })
                });
                visual
                    .executor()
                    .advance_clock(std::time::Duration::from_millis(601));
                draw(visual);
                pane.read_with(visual, |pane, _| {
                    assert!(!pane.watcher.enabled, "notification must reveal request UI");
                });
                snapshot["approvalRequests"] = json!([]);
                pane.update(visual, |pane, cx| {
                    pane.sync(Rc::new(snapshot.clone()), Some("clear".into()), cx)
                });
                draw(visual);
            }
        }
    }

    #[gpui_kit::test]
    fn watcher_task_summary_stands_in_for_the_plan_when_none_is_active(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::surface_blend::initialize_for_ui_fixture();
            crate::native_motion::initialize_for_ui_fixture(cx);
        });
        for theme in ["light", "dark"] {
            let mut snapshot = json!({"settings":{"theme":theme,"interfaceFontSize":14},
                "tasks":[{"id":"watch","title":"Ship the release","agentId":"agent","provider":"codex",
                    "model":"gpt-5-codex","status":"running","createdAt":10,"updatedAt":20,"queue":[]}],
                "agents":[{"id":"agent","name":"Codex","provider":"codex"}],
                "nativeMessageContext":{"watch":{"latestUserAt":10}},
                "workPlans":[{"id":"plan","taskId":"watch","title":"Cutover plan","status":"closed",
                    "createdAt":10,"updatedAt":10,"items":[
                        {"id":"one","title":"Land the migration","status":"completed"},
                        {"id":"two","title":"Publish the release notes","status":"pending"}]}],
                "subagentSessions":[],
                "messages":[{"id":"request","taskId":"watch","role":"user",
                    "text":"Finish the cutover and ship the release notes","createdAt":12,
                    "streamStatus":"complete"}],
                "events":[{"id":"update","taskId":"watch","kind":"agent_progress",
                    "title":"Checking the implementation","createdAt":11}],
                "approvalRequests":[],"queuedMessages":[],"hosts":[],"channels":[]});
            let mut retained = None;
            let (_, visual) = cx.add_window_view(|window, cx| {
                let pane = cx.new(|cx| {
                    ChatPane::performance_fixture(
                        "watch".into(),
                        Rc::new(snapshot.clone()),
                        window,
                        cx,
                    )
                });
                pane.update(cx, |pane, cx| {
                    pane.reconcile_history(
                        snapshot["messages"].as_array().unwrap().clone(),
                        true,
                        cx,
                    )
                });
                retained = Some(pane.clone());
                gpui_kit::component::Root::new(pane, window, cx)
            });
            let pane = retained.unwrap();
            visual.simulate_resize(size(gpui_kit::px(900.), gpui_kit::px(1000.)));
            pane.update(visual, |pane, cx| {
                pane.sync(Rc::new(snapshot.clone()), Some("active".into()), cx)
            });
            draw(visual);
            let toggle = visual
                .debug_bounds("chat-watcher-toggle")
                .expect("header toggle");
            visual.simulate_click(toggle.center(), Default::default());
            visual
                .executor()
                .advance_clock(std::time::Duration::from_millis(601));
            draw(visual);

            let plan_slot = visual.debug_bounds("watcher-plan").expect("plan slot");
            let summary = visual
                .debug_bounds("watcher-task-summary")
                .expect("the task summary stands in for the plan card");
            assert!(
                summary.top() >= plan_slot.top() && summary.bottom() <= plan_slot.bottom(),
                "the summary occupies the plan slot: {summary:?} in {plan_slot:?}"
            );
            let request = visual
                .debug_bounds("watcher-task-request")
                .expect("the current request is summarised");
            let disclosure = visual
                .debug_bounds("watcher-last-plan-toggle")
                .expect("the finished plan stays reachable");
            assert!(
                disclosure.top() >= request.bottom() - gpui_kit::px(1.)
                    && disclosure.bottom() <= summary.bottom() + gpui_kit::px(1.),
                "the finished plan sits below the request and inside the summary: \
                 {disclosure:?} in {request:?} in {summary:?}"
            );
            assert!(
                visual.debug_bounds("watcher-last-plan-card").is_none(),
                "the finished plan starts collapsed"
            );

            visual.simulate_click(disclosure.center(), Default::default());
            draw(visual);
            let card = visual
                .debug_bounds("watcher-last-plan-card")
                .expect("the finished plan opens in place");
            assert!(
                card.top() >= disclosure.top(),
                "the opened plan renders below its disclosure: {card:?} in {disclosure:?}"
            );
            pane.read_with(visual, |pane, _| {
                assert!(pane.watcher.finished_plan_expanded);
                assert!(pane.watcher.enabled, "Watch stays mounted");
            });

            // Reopening the plan hands the slot back to the plan card.
            snapshot["workPlans"][0]["status"] = json!("active");
            pane.update(visual, |pane, cx| {
                pane.sync(Rc::new(snapshot.clone()), Some("reopened".into()), cx)
            });
            draw(visual);
            assert!(visual.debug_bounds("watcher-plan").is_some());
            assert!(
                visual.debug_bounds("watcher-task-summary").is_none(),
                "an active plan owns the card again"
            );
            assert!(visual.debug_bounds("watcher-last-plan-toggle").is_none());
            snapshot["workPlans"][0]["status"] = json!("closed");
            pane.update(visual, |pane, cx| {
                pane.sync(Rc::new(snapshot.clone()), Some("closed".into()), cx)
            });
            draw(visual);
            assert!(
                visual.debug_bounds("watcher-task-summary").is_some(),
                "closing the plan restores the summary"
            );
            assert!(
                visual.debug_bounds("watcher-last-plan-card").is_some(),
                "the disclosure keeps the state the watcher already reached"
            );
        }
    }
}
