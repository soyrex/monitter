//! Compact lower-sidebar provider-usage ring + clock widget for the native
//! desktop.
//!
//! This module is the GPUI port of the current Svelte sidebar-statistics
//! block. It mirrors two production components from `monitter`:
//!
//! - [`UsageRings.svelte`](../../src/lib/components/UsageRings.svelte) —
//!   rendered in `iconOnly` / `expanded` / `showHeader={false}` mode so the
//!   rings live at the right of the workspace bar; their shared quota cache
//!   also feeds the retained sidebar resource footer.
//! - [`SidebarClock.svelte`](../../src/lib/components/SidebarClock.svelte) —
//!   rendered with `expanded={true}` / `panel={true}` so the analog face and
//!   the CPU / RAM sparklines stay visible without a toggle header.
//!
//! The full route-surface usage view lives in `usage.rs`. This widget
//! reproduces only the read-only compact projection the lower sidebar shows,
//! without the task context lists, provider balances and process tables.
//!
//! ## Integration contract (frozen — parent wires the module)
//!
//! The companion change in `main.rs` is responsible for declaring
//! `mod sidebar_usage;` and instantiating one `Entity<SidebarUsageWidget>`,
//! then forwarding three signals:
//!
//! - `set_snapshot(&self.snapshot, self.revision.as_deref(), cx)` — called
//!   whenever the global desktop revision changes. **The parent passes its
//!   authoritative revision; the widget never reads `snapshot["revision"]`
//!   as a stand-in** because the parent owns that field separately. The
//!   snapshot payload (settings, theme, accent, `usageOverview`) is
//!   always ingested so the next render reflects the latest state, even
//!   when the revision is `None`. Revision changes alone never launch
//!   backend requests; quota refresh is cache-expiry or explicit-action
//!   driven, while metrics uses its own polling tick. A backward-compat
//!   `set_snapshot_from_value(&snapshot, cx)` is also exposed for callers
//!   that still want to read `snapshot["revision"]`.
//! - Process metrics (`get_process_metrics`, 2 s) and quota refreshes
//!   (`get_usage_overview`, 65 s) run through a single `App`-global
//!   `SharedUsagePoller` per backend instance rather than once per cached
//!   workspace. Polling pauses automatically when no widget is visible or
//!   recently rendered and resumes immediately on reveal. Local totals
//!   include the backend process tree plus the independent GUI. CPU
//!   percentages use total machine capacity (all online logical CPUs); the
//!   backend retains cumulative CPU time in milliseconds.
//! - `build_widget(Some(palette), window, cx) -> AnyElement` (also
//!   reachable via the `Render::render(...)` trait impl, which passes
//!   `None` and falls back to `design::palette(...)`) — produces the
//!   lower sidebar statistics row. The parent drops the returned
//!   element into the sidebar-footer slot above the brand actions.
//!   **Pass the composed native palette** (the value
//!   `Desktop::apply_native_theme` returns) so source fidelity holds
//!   against the rest of the shell.
//!
//! ## Threading safety
//!
//! - Every backend call goes through [`start_quota_worker`] or
//!   [`start_metrics_worker`], each backed by a single lazily spawned,
//!   persistent named `std::thread` with an explicit 8 MiB stack
//!   (`monitter-sidebar-usage` / `monitter-sidebar-metrics`) and a bounded
//!   channel, returning a `futures::channel::oneshot` receiver. The actual
//!   `service.invoke(...)` call runs on that worker thread, **never** on
//!   the GPUI GCD executor thread, with zero per-tick thread creation churn.
//! - Results are delivered back on the foreground thread via `cx.spawn`
//!   into `SharedUsagePoller` and fanned out only to currently visible
//!   widgets, so public fields are only updated inside `Entity::update`
//!   closures on the main thread.
//! - Render-time state projection ([`project_sidebar_usage_map`]) is a
//!   pure function over the cached snapshot. It does no I/O.
//! - The `busy` flags prevent re-entrant requests when a worker is already
//!   in flight; the parent may call `refresh_quota` again at any time and
//!   it will short-circuit while a worker is running.
//!
//! ## Source-fidelity gaps
//!
//! - **Ring geometry and provider artwork**: outer `r=15.5`, inner `r=11.5`,
//!   `viewBox=0 0 40 40`, and `pathLength=100` match the Svelte template.
//!   The center uses the same bundled provider SVG artwork exposed by
//!   `branding::provider_for_ink`; rings are cached GPUI SVG images.
//! - **Clock hands**: identical `viewBox=0 0 60 60` and rotate-around-centre
//!   semantics as the Svelte clock. Per-second motion is driven by the
//!   parent's `tick_clock`, never by setTimeout inside GPUI.
//! - **Sparklines**: identical `viewBox=0 0 58 18` and
//!   `preserveAspectRatio="none"` semantics. Polyline points are computed
//!   from the same history window (30 samples) as the Svelte clock.
//! - **State enums**: status values are an exact mirror of the
//!   `UsageRingStatus` union (`ready | loading | stale | error |
//!   unavailable`). The compact renderer treats `unavailable` providers
//!   as `—` rather than the Svelte full-row collapse, because the GPUI
//!   footer is short and folding rows mid-widget would clip the brand
//!   actions; this is documented as a deliberate divergence in the
//!   `render_rings_row` method.
//! - **Anchored usage menu**: clicking a provider ring opens a native
//!   dropdown anchored directly beneath that ring. The data shown is the
//!   same `windows` / `balances` / `accountLabel` set the legacy modal
//!   exposed, without interrupting the workspace with a centred dialog.
//! - **No `Browser` wrapper**: rendering goes through the native GPUI
//!   image stack. There is no `<img>` to an HTTP URL, no `WebView`, and no
//!   scripted host. The widget holds no `serde_json::Value` strings in
//!   the DOM beyond what the existing `usage.rs` already feeds to the
//!   native view.
//!
//! ## Settings that gate the widget
//!
//! - `self.snapshot["settings"]["accent"]` — accent override applied to
//!   the ring track and the active ring stroke when the projection is in
//!   `loading` or `unavailable` state.
//! - `self.snapshot["settings"]["theme"]` — `"light"` or `"dark"`, picked
//!   up by [`design::palette`] to drive every token in this widget.
//! - `self.snapshot["usageOverview"]` — the latest cached overview
//!   payload, fed straight into [`project_sidebar_usage_map`]. When it is
//!   absent the widget renders the explicit `"unavailable"` placeholder
//!   rather than fabricating a row.
//! - `self.snapshot["revision"]` — debounce key for [`set_snapshot`].
//!
//! # Tests
//!
//! Pure mapping functions are unit-tested against the real backend payload
//! shape (see [`tests`]). No integration tests are required: the worker
//! pattern is identical to `usage::start_usage_overview_worker`, which is
//! exercised by the existing route-surface pane; behaviour not exercised
//! by the unit tests is exercised by the parent integration in main.rs.
#![forbid(unsafe_code)]

use gpui_kit::component::tooltip::ManagedTooltipExt as _;
use crate::design::ui_scaled_px as px;
use gpui_kit::prelude::FluentBuilder as _;

use chrono;
use futures::{
    FutureExt as _, StreamExt as _,
    channel::{mpsc, oneshot},
};
use gpui_kit::{
    Image, ImageFormat,
    assets::__private as icons_assets,
    component::{
        Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        popover::Popover,
        tooltip::Tooltip,
    },
    *,
};
use monitter_lib::experimental_desktop::{DesktopService, NativeTileTheme};
use serde_json::{Value, json};
use std::{
    cell::Cell,
    collections::{HashMap, VecDeque},
    rc::Rc,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

const WORKER_STACK: usize = 8 * 1024 * 1024;
const WORKER_QUEUE_CAPACITY: usize = 4;
const CLOCK_TICK_INTERVAL: Duration = Duration::from_secs(1);
const METRICS_POLL_INTERVAL: Duration = Duration::from_secs(2);
/// Pause polling for a widget automatically if none of its surfaces have
/// rendered within this window (e.g. parked in `workspace_view_cache` or
/// collapsed sidebar).
const RENDER_FRESHNESS_WINDOW: Duration = Duration::from_secs(5);
/// Header rings only re-render when quota changes or refreshes (~65 s), so
/// give rings-only visibility a window slightly longer than one refresh cycle.
const RINGS_RENDER_FRESHNESS_WINDOW: Duration = Duration::from_secs(75);

/// Mirrors the Svelte `radius = 15.5`.
const RING_OUTER_RADIUS: f32 = 15.5;
/// Mirrors the Svelte `r = "11.5"` weekly ring.
const RING_INNER_RADIUS: f32 = 11.5;
const RING_VIEWBOX: f32 = 40.0;

const SPARK_HEIGHT: f32 = 18.0;
/// Matches the `historyLimit = 30` in `SidebarClock.svelte`.
const SPARK_HISTORY: usize = 30;
const METRICS_HISTORY: usize = 30;
const QUOTA_REFRESH_INTERVAL_MS: i64 = 65_000;
const RING_IMAGE_CACHE_LIMIT: usize = 128;
const PROVIDER_RING_COUNT: usize = 5;
const RING_MAX_DIAMETER: f32 = 64.0;
// Layout is expressed in design pixels; keep each arrow at least 24 logical
// pixels even when the interface scale is below 100%.
fn account_arrow_width() -> f32 {
    24.0_f32.max(24.0 / (crate::design::interface_scale() as f32 / 100.0))
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct RingRowLayout {
    diameter: f32,
    gap: f32,
    edge_padding: f32,
}

/// Keep five provider rings on one line. Rings grow until the 64 design-pixel
/// cap; additional width is distributed across the four inter-ring gaps so
/// the strip stays centered with fixed edge breathing room.
fn provider_ring_layout(sidebar_width: f32, has_codex_account_arrows: bool) -> RingRowLayout {
    let width = if sidebar_width.is_finite() {
        sidebar_width.max(1.0)
    } else {
        1.0
    };
    let edge_padding = crate::design::space::TIGHT;
    let base_gap = crate::design::space::TIGHT;
    let arrows = if has_codex_account_arrows {
        2.0 * account_arrow_width()
    } else {
        0.0
    };
    let gaps_width = base_gap * (PROVIDER_RING_COUNT - 1) as f32;
    let diameter = ((width - edge_padding * 2.0 - arrows - gaps_width)
        / PROVIDER_RING_COUNT as f32)
        .clamp(1.0, RING_MAX_DIAMETER);
    let gap = if diameter >= RING_MAX_DIAMETER {
        ((width
            - edge_padding * 2.0
            - arrows
            - RING_MAX_DIAMETER * PROVIDER_RING_COUNT as f32)
            / (PROVIDER_RING_COUNT - 1) as f32)
            .max(base_gap)
    } else {
        base_gap
    };
    RingRowLayout {
        diameter,
        gap,
        edge_padding,
    }
}

// ---------------------------------------------------------------------------
// Domain types
// ---------------------------------------------------------------------------

/// Provider identifiers the lower sidebar can surface. Mirrors the
/// `UsageRingProvider` union in `UsageRings.svelte` and the typed key the
/// Svelte projection keeps stable across hot reloads.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum SidebarUsageProvider {
    #[default]
    Codex,
    Claude,
    Gemini,
    MiniMax,
    OpencodeGo,
}

impl SidebarUsageProvider {
    pub const ALL: [Self; 5] = [
        Self::Codex,
        Self::Claude,
        Self::Gemini,
        Self::MiniMax,
        Self::OpencodeGo,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude",
            Self::Gemini => "Gemini",
            Self::MiniMax => "MiniMax",
            Self::OpencodeGo => "OpenCode Go",
        }
    }

    /// The single-letter / two-letter mark rendered inside the icon-only
    /// ring when no numeric value is available. Mirrors the Svelte
    /// `provider.mark` table.
    pub fn mark(self) -> &'static str {
        match self {
            Self::Codex => "C",
            Self::Claude => "Cl",
            Self::Gemini => "G",
            Self::MiniMax => "M",
            Self::OpencodeGo => "Go",
        }
    }

    /// Canonical id string used by the typed contract — matches the
    /// `UsageRingProvider` union and the `UsageProvider` strings the
    /// backend publishes inside `SubscriptionUsageSource`.
    pub fn id(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Gemini => "gemini",
            Self::MiniMax => "minimax",
            Self::OpencodeGo => "opencode-go",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "codex" => Some(Self::Codex),
            "claude" => Some(Self::Claude),
            "gemini" => Some(Self::Gemini),
            "minimax" | "mmx" => Some(Self::MiniMax),
            "opencode-go" => Some(Self::OpencodeGo),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SidebarUsageStatus {
    Ready,
    Loading,
    Stale,
    Error,
    #[default]
    Unavailable,
}

impl SidebarUsageStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Loading => "loading",
            Self::Stale => "stale",
            Self::Error => "error",
            Self::Unavailable => "unavailable",
        }
    }

    fn from_str(value: &str) -> Self {
        match value {
            "ready" => Self::Ready,
            "loading" => Self::Loading,
            "stale" => Self::Stale,
            "error" => Self::Error,
            _ => Self::Unavailable,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SidebarUsageWindow {
    pub label: String,
    pub used_percent: Option<f64>,
    pub unlimited: bool,
    pub resets_at: Option<i64>,
    pub reset_label: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SidebarUsageAccount {
    pub key: String,
    pub label: String,
    pub status: SidebarUsageStatus,
    pub active: Option<SidebarUsageWindow>,
    pub weekly: Option<SidebarUsageWindow>,
    pub message: Option<String>,
    pub updated_at: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct SidebarUsageRing {
    pub provider: SidebarUsageProvider,
    pub status: SidebarUsageStatus,
    pub active: Option<SidebarUsageWindow>,
    pub weekly: Option<SidebarUsageWindow>,
    pub message: Option<String>,
    pub updated_at: Option<i64>,
    pub account_label: Option<String>,
    pub accounts: Vec<SidebarUsageAccount>,
}

impl SidebarUsageRing {
    /// True when the ring has a numeric value the icon-only ring can show.
    /// Mirrors `showValue` in the Svelte component so the percent text is
    /// never fabricated when the provider omitted it.
    pub fn shows_value(&self) -> bool {
        if self.status != SidebarUsageStatus::Ready && self.status != SidebarUsageStatus::Stale {
            return false;
        }
        match &self.active {
            Some(window) => window.unlimited || window.used_percent.is_some(),
            None => false,
        }
    }
}

pub type SidebarUsageMap = HashMap<SidebarUsageProvider, SidebarUsageRing>;

// ---------------------------------------------------------------------------
// Backend workers — persistent named threads, never on the GPUI GCD thread.
// ---------------------------------------------------------------------------

struct QuotaJob {
    service: DesktopService,
    policy: &'static str,
    reply: oneshot::Sender<Result<Value, String>>,
}

struct MetricsJob {
    service: DesktopService,
    reply: oneshot::Sender<Result<Value, String>>,
}

struct PersistentWorker<J: Send + 'static> {
    name: &'static str,
    sender: Mutex<Option<std::sync::mpsc::SyncSender<J>>>,
    run: fn(J),
}

impl<J: Send + 'static> PersistentWorker<J> {
    const fn new(name: &'static str, run: fn(J)) -> Self {
        Self {
            name,
            sender: Mutex::new(None),
            run,
        }
    }

    fn submit(&self, job: J) -> Result<(), String> {
        let mut guard = self
            .sender
            .lock()
            .map_err(|_| format!("{} worker lock poisoned", self.name))?;
        if let Some(tx) = guard.as_ref() {
            match tx.try_send(job) {
                Ok(()) => return Ok(()),
                Err(std::sync::mpsc::TrySendError::Full(_)) => {
                    return Err(format!("{} worker queue is full", self.name));
                }
                Err(std::sync::mpsc::TrySendError::Disconnected(returned)) => {
                    *guard = None;
                    return self.spawn_and_send(&mut guard, returned);
                }
            }
        }
        self.spawn_and_send(&mut guard, job)
    }

    fn spawn_and_send(
        &self,
        guard: &mut Option<std::sync::mpsc::SyncSender<J>>,
        job: J,
    ) -> Result<(), String> {
        let (tx, rx) = std::sync::mpsc::sync_channel::<J>(WORKER_QUEUE_CAPACITY);
        let run = self.run;
        std::thread::Builder::new()
            .name(self.name.into())
            .stack_size(WORKER_STACK)
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    run(job);
                }
            })
            .map_err(|error| format!("Could not start {} worker: {error}", self.name))?;
        tx.try_send(job)
            .map_err(|_| format!("Could not enqueue job on {} worker", self.name))?;
        *guard = Some(tx);
        Ok(())
    }
}

fn run_quota_job(job: QuotaJob) {
    let _ = job
        .reply
        .send(job.service.invoke("get_usage_overview", json!({"policy": job.policy})));
}

fn run_metrics_job(job: MetricsJob) {
    let _ = job.reply.send(
        job.service
            .invoke("get_process_metrics", json!({}))
            .and_then(crate::gui_process_metrics::include_gui),
    );
}

static QUOTA_WORKER: PersistentWorker<QuotaJob> =
    PersistentWorker::new("monitter-sidebar-usage", run_quota_job);
static METRICS_WORKER: PersistentWorker<MetricsJob> =
    PersistentWorker::new("monitter-sidebar-metrics", run_metrics_job);

fn start_quota_worker(
    service: DesktopService,
    policy: &'static str,
) -> Result<oneshot::Receiver<Result<Value, String>>, String> {
    let (reply, receiver) = oneshot::channel();
    QUOTA_WORKER.submit(QuotaJob {
        service,
        policy,
        reply,
    })?;
    Ok(receiver)
}

fn start_metrics_worker(
    service: DesktopService,
) -> Result<oneshot::Receiver<Result<Value, String>>, String> {
    let (reply, receiver) = oneshot::channel();
    METRICS_WORKER.submit(MetricsJob { service, reply })?;
    Ok(receiver)
}

// ---------------------------------------------------------------------------
// Pure projection — exercised by the unit tests below.
// ---------------------------------------------------------------------------

fn json_get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.get(key)
}
fn json_text(value: &Value, key: &str) -> String {
    json_get(value, key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}
fn json_number(value: &Value, key: &str) -> Option<f64> {
    json_get(value, key)
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
}
fn json_int(value: &Value, key: &str) -> Option<i64> {
    json_get(value, key).and_then(Value::as_i64)
}
fn json_rows(value: &Value, key: &str) -> Vec<Value> {
    json_get(value, key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}
fn window_label_lower(window: &Value) -> String {
    format!(
        "{} {}",
        json_text(window, "key"),
        json_text(window, "label")
    )
    .to_lowercase()
}
fn is_weekly_label(label: &str) -> bool {
    label.contains("week") || label.contains("seven.day") || label.contains("secondary")
}
fn is_primary_label(label: &str) -> bool {
    label.contains("5.hour")
        || label.contains("five.hour")
        || label.contains("current.interval")
        || label.contains("primary")
}

/// Mirrors `window(source, weekly)` in `usage-ring-data.ts` exactly:
/// the weekly window is selected by `week|seven.day|secondary` keys; the
/// primary window is selected by `5.hour|five.hour|current.interval|primary`,
/// falling back to the first window that is not weekly when no primary
/// key matches.
fn select_window<'a>(windows: &'a [Value], weekly: bool) -> Option<&'a Value> {
    let mut fallback = None;
    for window in windows {
        let label = window_label_lower(window);
        if weekly {
            if is_weekly_label(&label) {
                return Some(window);
            }
        } else {
            if is_primary_label(&label) {
                return Some(window);
            }
            if !is_weekly_label(&label) && fallback.is_none() {
                fallback = Some(window);
            }
        }
    }
    fallback
}

fn window_to_sidebar(window: &Value, weekly: bool) -> SidebarUsageWindow {
    let raw_label = json_text(window, "label");
    let label = if weekly {
        "Week".into()
    } else {
        raw_label.clone()
    };
    SidebarUsageWindow {
        label,
        used_percent: json_number(window, "usedPercent"),
        unlimited: raw_label.to_lowercase().contains("unlimited"),
        resets_at: json_int(window, "resetsAt"),
        reset_label: None,
    }
}

fn status_for(
    source: Option<&Value>,
    loading: bool,
    request_error: &str,
    now: i64,
) -> SidebarUsageStatus {
    let Some(source) = source else {
        return if loading {
            SidebarUsageStatus::Loading
        } else if !request_error.is_empty() {
            SidebarUsageStatus::Error
        } else {
            SidebarUsageStatus::Unavailable
        };
    };
    let state = json_text(source, "state");
    let stale_after = json_int(source, "staleAfter");
    let is_stale = stale_after.map(|at| at < now).unwrap_or(false);
    match state.as_str() {
        "available" => {
            if is_stale {
                SidebarUsageStatus::Stale
            } else {
                SidebarUsageStatus::Ready
            }
        }
        "error" => SidebarUsageStatus::Error,
        _ => SidebarUsageStatus::Unavailable,
    }
}

fn ring_from_source(
    source: &Value,
    provider: SidebarUsageProvider,
    loading: bool,
    request_error: &str,
    now: i64,
) -> SidebarUsageRing {
    let status = status_for(Some(source), loading, request_error, now);
    let windows = json_rows(source, "windows");
    let active_window = select_window(&windows, false);
    let weekly_window = select_window(&windows, true);
    let active = active_window
        .map(|w| window_to_sidebar(w, false))
        .or_else(|| weekly_window.map(|w| window_to_sidebar(w, true)));
    let weekly = if active_window.is_some() {
        weekly_window.map(|w| window_to_sidebar(w, true))
    } else {
        // Weekly-only plans use that allowance as the primary ring, rather
        // than duplicating it as a second window.
        None
    };
    let raw_message = json_text(source, "error");
    let message = if !raw_message.is_empty() {
        Some(raw_message)
    } else if provider == SidebarUsageProvider::Claude
        && json_text(source, "state") == "unsupported"
    {
        Some("Claude does not expose an on-demand quota read.".into())
    } else {
        None
    };
    let account_label = {
        let raw = json_text(source, "accountLabel");
        if raw.is_empty() { None } else { Some(raw) }
    };
    SidebarUsageRing {
        provider,
        status,
        active,
        weekly,
        message,
        updated_at: json_int(source, "fetchedAt"),
        account_label,
        accounts: Vec::new(),
    }
}

fn provider_sources<'a>(overview: &'a Value, provider: SidebarUsageProvider) -> Vec<&'a Value> {
    let Some(subscriptions) = json_get(overview, "subscriptions").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out: Vec<&'a Value> = Vec::new();
    for source in subscriptions {
        let id = json_text(source, "provider");
        let source_name = json_text(source, "source");
        let matches = match provider {
            SidebarUsageProvider::Codex => id == "codex",
            SidebarUsageProvider::Claude => id == "claude",
            SidebarUsageProvider::Gemini => id == "gemini",
            SidebarUsageProvider::MiniMax => id == "minimax" || source_name.contains("mmx"),
            SidebarUsageProvider::OpencodeGo => id == "opencode-go",
        };
        if matches {
            out.push(source);
        }
    }
    out
}

fn account_key(source: &Value) -> String {
    let home = json_text(source, "codexHome");
    if !home.is_empty() {
        return home;
    }
    let provider = json_text(source, "provider");
    let host_id = json_text(source, "hostId");
    let source_name = json_text(source, "source");
    format!("{provider}:{host_id}:{source_name}")
}

fn account_label_for(source: &Value) -> String {
    let label = json_text(source, "accountLabel");
    let home = json_text(source, "codexHome");
    if !label.is_empty() {
        label
    } else if !home.is_empty() {
        home
    } else {
        "Default account".into()
    }
}

// Resolve the account once so the ring and its details use the same reading.
fn selected_ring(ring: &SidebarUsageRing, key: Option<&str>) -> SidebarUsageRing {
    let account = key
        .and_then(|key| ring.accounts.iter().find(|account| account.key == key))
        .or_else(|| ring.accounts.first());
    match account {
        Some(account) => SidebarUsageRing {
            provider: ring.provider,
            status: account.status,
            active: account.active.clone(),
            weekly: account.weekly.clone(),
            message: account.message.clone(),
            updated_at: account.updated_at,
            account_label: Some(account.label.clone()),
            accounts: ring.accounts.clone(),
        },
        None => ring.clone(),
    }
}

fn empty_overview() -> Value {
    let mut map = serde_json::Map::new();
    map.insert("subscriptions".into(), Value::Array(Vec::new()));
    map.insert("providerTotals".into(), Value::Array(Vec::new()));
    map.insert("recentRuns".into(), Value::Array(Vec::new()));
    Value::Object(map)
}

/// Project the backend payload into a per-provider ring map. This is the
/// only function that decides what numeric values the widget renders; every
/// null, missing key and state transition is mirrored from
/// `usage-ring-data.ts`. Loading and error states are projected when the
/// caller passes them through.
pub fn project_sidebar_usage_map(
    overview: Option<&Value>,
    loading: bool,
    request_error: &str,
    now: i64,
) -> SidebarUsageMap {
    let mut out = SidebarUsageMap::with_capacity(SidebarUsageProvider::ALL.len());
    let empty = empty_overview();
    let overview_value = overview.unwrap_or(&empty);
    for provider in SidebarUsageProvider::ALL {
        let sources = provider_sources(overview_value, provider);
        let mut ring = if let Some(primary) = sources.first() {
            ring_from_source(primary, provider, loading, request_error, now)
        } else {
            let status = status_for(None, loading, request_error, now);
            SidebarUsageRing {
                provider,
                status,
                ..Default::default()
            }
        };
        if sources.len() > 1 {
            ring.accounts = sources
                .iter()
                .map(|source| {
                    let r = ring_from_source(source, provider, loading, request_error, now);
                    SidebarUsageAccount {
                        key: account_key(source),
                        label: account_label_for(source),
                        status: r.status,
                        active: r.active,
                        weekly: r.weekly,
                        message: r.message,
                        updated_at: r.updated_at,
                    }
                })
                .collect();
        }
        out.insert(provider, ring);
    }
    out
}

/// The `now` range `(after, until]` over which no source changes staleness,
/// the only way wall-clock time affects `project_sidebar_usage_map`.
fn staleness_window(overview: Option<&Value>, now: i64) -> (Option<i64>, Option<i64>) {
    overview
        .and_then(|overview| overview.get("subscriptions"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|source| json_int(source, "staleAfter"))
        .fold(
            (None::<i64>, None::<i64>),
            |(after, until), deadline| {
                if deadline < now {
                    (after.max(Some(deadline)), until)
                } else {
                    (
                        after,
                        Some(until.map_or(deadline, |until| until.min(deadline))),
                    )
                }
            },
        )
}

/// The newer of the published and directly fetched usage overviews.
fn newer_overview<'a>(snapshot: &'a Value, fetched: Option<&'a Value>) -> Option<&'a Value> {
    let published = snapshot
        .get("usageOverview")
        .filter(|value| value.is_object());
    match (published, fetched) {
        (Some(published), Some(fetched)) => {
            if published["generatedAt"].as_i64().unwrap_or(0)
                >= fetched["generatedAt"].as_i64().unwrap_or(0)
            {
                Some(published)
            } else {
                Some(fetched)
            }
        }
        (published, fetched) => fetched.or(published),
    }
}

/// Retained ring projection plus the revisions the title-bar views watch, so a
/// clock tick does not repaint the rings and a metrics sample repaints neither.
#[derive(Default)]
struct RetainedUsage {
    map: Rc<SidebarUsageMap>,
    /// False once a projection input changed.
    current: bool,
    fresh_after: Option<i64>,
    fresh_until: Option<i64>,
    clock_second: i64,
    clock_revision: u64,
    rings_revision: u64,
    #[cfg(test)]
    projections: usize,
}

impl RetainedUsage {
    fn starting_at(now_ms: i64) -> Self {
        Self {
            clock_second: now_ms.div_euclid(1_000),
            ..Default::default()
        }
    }

    fn bump_rings(&mut self) {
        self.rings_revision = self.rings_revision.wrapping_add(1);
    }

    /// Palette or appearance settings changed: both header views are stale.
    fn repaint(&mut self) {
        self.clock_revision = self.clock_revision.wrapping_add(1);
        self.bump_rings();
    }

    /// A projection input changed.
    fn invalidate(&mut self) {
        self.current = false;
        self.bump_rings();
    }

    fn ensure_projected(
        &mut self,
        overview: Option<&Value>,
        loading: bool,
        request_error: &str,
        now: i64,
    ) {
        if self.current
            && self.fresh_after.is_none_or(|after| now > after)
            && self.fresh_until.is_none_or(|until| now <= until)
        {
            return;
        }
        let next = project_sidebar_usage_map(overview, loading, request_error, now);
        (self.fresh_after, self.fresh_until) = staleness_window(overview, now);
        self.current = true;
        #[cfg(test)]
        {
            self.projections += 1;
        }
        if *self.map != next {
            self.map = Rc::new(next);
            self.bump_rings();
        }
    }

    /// Returns true only when the displayed clock second changed.
    fn tick(
        &mut self,
        overview: Option<&Value>,
        loading: bool,
        request_error: &str,
        now: i64,
    ) -> bool {
        let second = now.div_euclid(1_000);
        if second == self.clock_second {
            return false;
        }
        self.clock_second = second;
        self.clock_revision = self.clock_revision.wrapping_add(1);
        self.ensure_projected(overview, loading, request_error, now);
        true
    }
}

// ---------------------------------------------------------------------------
// Color helpers — same interpolation as `usageColor` in UsageRings.svelte.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rgb(u8, u8, u8);

const RGB_GREEN: Rgb = Rgb(63, 157, 106);
const RGB_ORANGE: Rgb = Rgb(224, 133, 51);
const RGB_RED: Rgb = Rgb(205, 76, 76);

fn blend(from: Rgb, to: Rgb, amount: f32) -> Rgb {
    let progress = amount.clamp(0.0, 1.0);
    Rgb(
        (from.0 as f32 + (to.0 as f32 - from.0 as f32) * progress).round() as u8,
        (from.1 as f32 + (to.1 as f32 - from.1 as f32) * progress).round() as u8,
        (from.2 as f32 + (to.2 as f32 - from.2 as f32) * progress).round() as u8,
    )
}

fn remaining_percent(window: Option<&SidebarUsageWindow>) -> Option<f64> {
    let window = window?;
    let used = window.used_percent?;
    if window.unlimited || !used.is_finite() {
        return None;
    }
    Some((100.0 - used).clamp(0.0, 100.0))
}

fn usage_color(remaining: f64) -> Rgb {
    if remaining >= 40.0 {
        RGB_GREEN
    } else if remaining >= 10.0 {
        blend(RGB_ORANGE, RGB_GREEN, ((remaining - 10.0) / 30.0) as f32)
    } else {
        blend(RGB_RED, RGB_ORANGE, (remaining / 10.0) as f32)
    }
}

// ---------------------------------------------------------------------------
// SVG generation. Cached as Image so render can stay cheap.
// ---------------------------------------------------------------------------

fn svg_image(svg: String) -> Arc<Image> {
    Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum RingLayer {
    Outer,
    Weekly,
}

type RingImageKey = (RingLayer, i32, u8, u8, u8, bool);

struct RingCacheEntry {
    image: Arc<Image>,
    last_used: u64,
}

/// App-scoped LRU cache for ring SVGs. Evicted entries are dropped from the
/// GPU sprite atlas and `App::loading_assets` so evicted textures never leak.
#[derive(Default)]
struct RingImageCache {
    entries: HashMap<RingImageKey, RingCacheEntry>,
    access_clock: u64,
}
impl Global for RingImageCache {}

impl RingImageCache {
    fn get_or_insert(
        &mut self,
        key: RingImageKey,
        limit: usize,
        build: impl FnOnce() -> Arc<Image>,
    ) -> (Arc<Image>, Vec<Arc<Image>>) {
        self.access_clock = self.access_clock.wrapping_add(1);
        let stamp = self.access_clock;
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used = stamp;
            return (entry.image.clone(), Vec::new());
        }
        let image = build();
        self.entries.insert(
            key,
            RingCacheEntry {
                image: image.clone(),
                last_used: stamp,
            },
        );
        let mut evicted = Vec::new();
        while self.entries.len() > limit {
            let Some(oldest_key) = self
                .entries
                .iter()
                .filter(|(candidate, _)| **candidate != key)
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(candidate, _)| *candidate)
            else {
                break;
            };
            if let Some(removed) = self.entries.remove(&oldest_key) {
                evicted.push(removed.image);
            }
        }
        (image, evicted)
    }
}

fn ring_image_key(layer: RingLayer, remaining: f64, color: Rgb, dim: bool) -> RingImageKey {
    (
        layer,
        remaining.clamp(0.0, 100.0).round() as i32,
        color.0,
        color.1,
        color.2,
        dim,
    )
}

/// The TUI rounds the quota left after subtracting consumption. Both arcs
/// start at twelve o'clock and sweep clockwise through the remaining share.
fn build_ring_svg(layer: RingLayer, percent: i32, color: Rgb, dim: bool) -> Arc<Image> {
    let (radius, width) = match layer {
        RingLayer::Outer => (RING_OUTER_RADIUS, 3.5),
        RingLayer::Weekly => (RING_INNER_RADIUS, 2.5),
    };
    // GPUI's SVG renderer uses user units for dashes. A fixed length of 100
    // would give the smaller weekly ring a disproportionately long arc.
    let arc = if percent == 0 {
        String::new()
    } else {
        let dash = if percent == 100 {
            String::new()
        } else {
            let circumference = std::f32::consts::TAU * radius;
            let length = circumference * percent as f32 / 100.0;
            format!(r#" stroke-dasharray="{length} {circumference}""#)
        };
        let stroke = format!("#{:02x}{:02x}{:02x}", color.0, color.1, color.2);
        let opacity = if dim { 0.55 } else { 1.0 };
        format!(
            r#"<circle cx="20" cy="20" r="{radius}" stroke="{stroke}" stroke-opacity="{opacity}"{dash} transform="rotate(-90 20 20)"/>"#
        )
    };
    svg_image(format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="160" viewBox="0 0 {RING_VIEWBOX} {RING_VIEWBOX}" fill="none" stroke-width="{width}"><circle cx="20" cy="20" r="{radius}" stroke="#555" stroke-opacity="0.35"/>{arc}</svg>"##
    ))
}

fn ring_svg_cached(
    remaining: f64,
    weekly: bool,
    dim: bool,
    window: &mut Window,
    cx: &mut App,
) -> Arc<Image> {
    let layer = if weekly {
        RingLayer::Weekly
    } else {
        RingLayer::Outer
    };
    let color = usage_color(remaining);
    let key = ring_image_key(layer, remaining, color, dim);
    let (image, evicted) = cx
        .default_global::<RingImageCache>()
        .get_or_insert(key, RING_IMAGE_CACHE_LIMIT, || {
            build_ring_svg(layer, key.1, color, dim)
        });
    for stale in evicted {
        if let Some(render_image) = stale.clone().get_render_image(window, cx) {
            cx.drop_image(render_image, Some(window));
        }
        stale.remove_asset(cx);
    }
    image
}

#[cfg(test)]
fn ring_svg(remaining: f64, weekly: bool, dim: bool) -> Arc<Image> {
    let layer = if weekly {
        RingLayer::Weekly
    } else {
        RingLayer::Outer
    };
    let color = usage_color(remaining);
    let key = ring_image_key(layer, remaining, color, dim);
    build_ring_svg(layer, key.1, color, dim)
}

/// Paint changing history synchronously with the clock's frame. A fresh Image
/// ID on every refresh can cause asynchronous decode/cache churn and blank frames.
fn native_sparkline<I>(values: I, ceiling: f64, accent: u32) -> AnyElement
where
    I: IntoIterator<Item = f64>,
{
    sparkline_at_height(values, ceiling, accent, 14.)
}

fn sparkline_at_height<I>(values: I, ceiling: f64, accent: u32, height_px: f32) -> AnyElement
where
    I: IntoIterator<Item = f64>,
{
    let values: Vec<f64> = values.into_iter().collect();
    canvas(
        move |bounds, _, _| bounds,
        move |bounds, _, window, _| {
            let width = f32::from(bounds.size.width);
            let height = f32::from(bounds.size.height);
            let scale = height / SPARK_HEIGHT;
            let inset = scale;
            let p = |x: f32, y: f32| {
                point(
                    gpui_kit::px(f32::from(bounds.origin.x) + x),
                    gpui_kit::px(f32::from(bounds.origin.y) + y),
                )
            };
            let mut baseline = PathBuilder::stroke(gpui_kit::px(scale));
            baseline.move_to(p(inset, height - inset));
            baseline.line_to(p(width - inset, height - inset));
            if let Ok(path) = baseline.build() {
                window.paint_path(path, rgb(crate::custom_theme_render::ui(crate::custom_theme_render::dark(), "muted").unwrap_or(0x7f7f7f)).opacity(0.35));
            }
            if values.len() < 2 {
                return;
            }
            let ceiling = ceiling.max(1.0);
            let divisor = (values.len() - 1) as f32;
            let mut trace = PathBuilder::stroke(gpui_kit::px(1.6 * scale));
            for (index, value) in values.iter().enumerate() {
                let normalized = if value.is_finite() {
                    value.clamp(0.0, ceiling) / ceiling
                } else {
                    0.0
                };
                let x = inset + index as f32 / divisor * (width - 2.0 * inset);
                let y = inset + (1.0 - normalized as f32) * (height - 2.0 * inset);
                if index == 0 {
                    trace.move_to(p(x, y));
                } else {
                    trace.line_to(p(x, y));
                }
            }
            if let Ok(path) = trace.build() {
                window.paint_path(path, rgb(accent));
            }
        },
    )
    .w_full()
    .h(px(height_px))
    .into_any_element()
}

// ---------------------------------------------------------------------------
// Misc helpers
// ---------------------------------------------------------------------------

fn chrono_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or_default()
}

fn push_bounded(history: &mut VecDeque<f64>, value: f64, limit: usize) {
    if history.len() >= limit {
        history.pop_front();
    }
    history.push_back(value);
}

fn percent_text(percent: Option<f64>, unlimited: bool) -> String {
    if unlimited {
        return "∞".into();
    }
    match percent {
        Some(value) if value.is_finite() => format!("{}%", value.clamp(0.0, 100.0).round() as i64),
        _ => "—".into(),
    }
}

fn compact_percent_text(percent: Option<f64>, unlimited: bool) -> String {
    if unlimited {
        return "∞".into();
    }
    match percent {
        Some(value) if value.is_finite() => {
            let clamped = value.clamp(0.0, 100.0);
            format!("{}%", clamped.round() as i64)
        }
        _ => "—".into(),
    }
}

fn format_memory(mib: f64) -> String {
    if mib >= 1024.0 {
        format!("{:.1} GB", mib / 1024.0)
    } else {
        format!("{} MB", mib.round() as i64)
    }
}

fn compact_memory(mib: f64) -> String {
    if mib >= 1024.0 {
        format!("{:.1}G", mib / 1024.0)
    } else {
        format!("{}M", mib.round() as i64)
    }
}

fn format_cpu(percent: Option<f64>, compact: bool) -> String {
    let Some(value) = percent else {
        return "···".into();
    };
    if compact {
        format!("{}%", value.clamp(0.0, 100.0).round() as i64)
    } else if value >= 100.0 {
        format!("{}%", value.round() as i64)
    } else {
        format!("{:.1}%", value)
    }
}

fn metric_level_color(level: &str, palette: crate::design::Palette) -> u32 {
    match level {
        "low" => palette.ok(),
        "medium" => palette.warn(),
        "high" => crate::design::mix_rgb(palette.warn(), palette.err(), 0.5),
        "critical" => palette.err(),
        _ => DEFAULT_MUTED_TOKEN,
    }
}

fn level_for_cpu(value: Option<f64>) -> &'static str {
    let Some(value) = value else {
        return "unknown";
    };
    if value < 35.0 {
        "low"
    } else if value < 60.0 {
        "medium"
    } else if value < 85.0 {
        "high"
    } else {
        "critical"
    }
}

fn level_for_memory(value: Option<f64>) -> &'static str {
    let Some(value) = value else {
        return "unknown";
    };
    if value < 512.0 {
        "low"
    } else if value < 1024.0 {
        "medium"
    } else if value < 2048.0 {
        "high"
    } else {
        "critical"
    }
}

fn reset_summary(window: Option<&SidebarUsageWindow>, now: i64) -> String {
    let Some(window) = window else {
        return "reset unavailable".into();
    };
    let Some(at) = window.resets_at else {
        if let Some(label) = &window.reset_label {
            return format!("resets {}", strip_reset_prefix(label));
        }
        return "reset unavailable".into();
    };
    let diff_ms = at - now;
    let minutes = (diff_ms / 60_000) as i64;
    if diff_ms >= 60_000 {
        format!("resets in {}", compact_duration(minutes.max(1)))
    } else if diff_ms > 0 {
        "resets in less than a minute".into()
    } else if diff_ms > -60_000 {
        "resets now".into()
    } else {
        format!("reset overdue by {}", compact_duration((-minutes).max(1)))
    }
}

/// Mirrors the Svelte `resetLabel.replace(/^resets?(?:\s+in)?\s*/i, '')`
/// without pulling in the `regex` crate. Keeps the leading word + `in`
/// strip when present, otherwise returns the label verbatim.
fn strip_reset_prefix(label: &str) -> String {
    let trimmed = label.trim_start();
    let lowered = trimmed.to_ascii_lowercase();
    if !lowered.starts_with("reset") && !lowered.starts_with("resets") {
        return trimmed.to_owned();
    }
    let after_reset = if lowered.starts_with("resets") {
        &trimmed[6..]
    } else {
        &trimmed[5..]
    };
    let after_in = after_reset
        .trim_start()
        .strip_prefix("in")
        .map(str::trim_start)
        .unwrap_or(after_reset.trim_start());
    after_in.to_owned()
}

fn compact_duration(minutes: i64) -> String {
    let days = minutes / 1_440;
    let hours = (minutes % 1_440) / 60;
    let remaining = minutes % 60;
    [
        if days > 0 {
            format!("{days}d")
        } else {
            String::new()
        },
        if hours > 0 {
            format!("{hours}h")
        } else {
            String::new()
        },
        if remaining > 0 {
            format!("{remaining}m")
        } else {
            String::new()
        },
    ]
    .into_iter()
    .filter(|segment| !segment.is_empty())
    .collect::<Vec<_>>()
    .join(" ")
}

fn state_label(ring: &SidebarUsageRing) -> String {
    match ring.status {
        SidebarUsageStatus::Ready => {
            if ring.shows_value() {
                "Available".into()
            } else {
                "No allowance data".into()
            }
        }
        SidebarUsageStatus::Loading => "Loading".into(),
        SidebarUsageStatus::Stale => "Stale".into(),
        SidebarUsageStatus::Error => "Could not load".into(),
        SidebarUsageStatus::Unavailable => "Unavailable".into(),
    }
}

// ---------------------------------------------------------------------------
// Shared App-global poller — one poller per backend instance across all
// workspaces, gated by explicit visibility and render freshness.
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct SharedQuotaState {
    busy: bool,
    error: Option<String>,
    last_refresh_ms: Option<i64>,
    last_overview_generated_at: Option<i64>,
    overview: Option<Rc<Value>>,
    seq: u64,
}

#[derive(Clone)]
struct SharedMetricsState {
    busy: bool,
    error: Option<String>,
    metrics: Option<Rc<Value>>,
    previous_metrics: Option<Rc<Value>>,
    history: Rc<VecDeque<Value>>,
    cpu_percent: Option<f64>,
    cpu_history: VecDeque<f64>,
    memory_history: VecDeque<f64>,
    seq: u64,
}

impl Default for SharedMetricsState {
    fn default() -> Self {
        Self {
            busy: false,
            error: None,
            metrics: None,
            previous_metrics: None,
            history: Rc::new(VecDeque::with_capacity(METRICS_HISTORY)),
            cpu_percent: None,
            cpu_history: VecDeque::with_capacity(SPARK_HISTORY + 2),
            memory_history: VecDeque::with_capacity(SPARK_HISTORY + 2),
            seq: 0,
        }
    }
}

impl SharedMetricsState {
    fn ingest_sample(&mut self, sample: Value) {
        let now_ms = chrono_now_ms();
        let sampled_at = sample
            .get("sampledAt")
            .and_then(Value::as_i64)
            .unwrap_or(now_ms);
        let cpu_time_ms = sample
            .get("cpuTimeMs")
            .and_then(Value::as_f64)
            .unwrap_or_default();
        let resident_memory_bytes = sample
            .get("residentMemoryBytes")
            .and_then(Value::as_f64)
            .unwrap_or_default();
        if let Some(prev) = &self.previous_metrics {
            let prev_at = prev
                .get("sampledAt")
                .and_then(Value::as_i64)
                .unwrap_or(now_ms);
            let prev_cpu = prev
                .get("cpuTimeMs")
                .and_then(Value::as_f64)
                .unwrap_or_default();
            let elapsed = (sampled_at - prev_at).max(0) as f64;
            let cpu_elapsed = (cpu_time_ms - prev_cpu).max(0.0);
            if let Some(percent) = crate::gui_process_metrics::cpu_percent(cpu_elapsed, elapsed) {
                self.cpu_percent = Some(percent);
                push_bounded(&mut self.cpu_history, percent, SPARK_HISTORY);
            }
        }
        let sample_rc = Rc::new(sample.clone());
        self.previous_metrics = Some(sample_rc.clone());
        self.metrics = Some(sample_rc);
        let history = Rc::make_mut(&mut self.history);
        history.push_back(sample);
        while history.len() > METRICS_HISTORY {
            history.pop_front();
        }
        let memory_mib = resident_memory_bytes / (1024.0 * 1024.0);
        push_bounded(&mut self.memory_history, memory_mib, SPARK_HISTORY);
        self.error = None;
        self.seq = self.seq.wrapping_add(1);
    }
}

struct WidgetVisibilityState {
    explicit_visible: Cell<bool>,
    clock_rendered_at: Cell<Option<Instant>>,
    metrics_rendered_at: Cell<Option<Instant>>,
    rings_rendered_at: Cell<Option<Instant>>,
}

impl WidgetVisibilityState {
    fn new_visible(now: Instant) -> Self {
        Self {
            explicit_visible: Cell::new(true),
            clock_rendered_at: Cell::new(Some(now)),
            metrics_rendered_at: Cell::new(Some(now)),
            rings_rendered_at: Cell::new(Some(now)),
        }
    }

    fn set_explicit_visible(&self, visible: bool, now: Instant) -> bool {
        let previous = self.explicit_visible.replace(visible);
        if visible {
            self.clock_rendered_at.set(Some(now));
            self.metrics_rendered_at.set(Some(now));
            self.rings_rendered_at.set(Some(now));
        } else {
            self.clock_rendered_at.set(None);
            self.metrics_rendered_at.set(None);
            self.rings_rendered_at.set(None);
        }
        previous != visible
    }

    fn clock_active(&self, now: Instant) -> bool {
        self.explicit_visible.get()
            && self
                .clock_rendered_at
                .get()
                .is_some_and(|at| now.saturating_duration_since(at) <= RENDER_FRESHNESS_WINDOW)
    }

    fn metrics_active(&self, now: Instant) -> bool {
        self.explicit_visible.get()
            && self
                .metrics_rendered_at
                .get()
                .is_some_and(|at| now.saturating_duration_since(at) <= RENDER_FRESHNESS_WINDOW)
    }

    fn rings_active(&self, now: Instant) -> bool {
        self.explicit_visible.get()
            && (self.clock_active(now)
                || self.metrics_active(now)
                || self.rings_rendered_at.get().is_some_and(|at| {
                    now.saturating_duration_since(at) <= RINGS_RENDER_FRESHNESS_WINDOW
                }))
    }
}

#[derive(Default)]
struct SharedUsagePollers(HashMap<String, WeakEntity<SharedUsagePoller>>);
impl Global for SharedUsagePollers {}

struct RegisteredWidget {
    widget: WeakEntity<SidebarUsageWidget>,
    visibility: Rc<WidgetVisibilityState>,
}

struct SharedUsagePoller {
    service: DesktopService,
    widgets: HashMap<EntityId, RegisteredWidget>,
    quota: Rc<SharedQuotaState>,
    metrics: Rc<SharedMetricsState>,
    usage_request_generation: u64,
    metrics_request_generation: u64,
    last_metrics_poll_at: Option<Instant>,
    last_clock_tick_at: Option<Instant>,
    wake: mpsc::Sender<()>,
    _task: Task<()>,
}

impl SharedUsagePoller {
    fn shared(service: DesktopService, cx: &mut App) -> Entity<Self> {
        if cx.try_global::<SharedUsagePollers>().is_none() {
            cx.set_global(SharedUsagePollers::default());
        }
        let key = service.server_instance_id().to_owned();
        if let Some(poller) = cx
            .global::<SharedUsagePollers>()
            .0
            .get(&key)
            .and_then(WeakEntity::upgrade)
        {
            return poller;
        }
        let entity = cx.new(|cx: &mut Context<Self>| {
            let (wake, mut wakes) = mpsc::channel(4);
            let task = cx.spawn(async move |poller, cx| {
                enum LoopAction {
                    Park,
                    Wait(Duration),
                    RunAndContinue {
                        clock_targets: Vec<WeakEntity<SidebarUsageWidget>>,
                    },
                }

                loop {
                    let Ok(action) = poller.update(cx, |poller, cx| {
                        let now = Instant::now();
                        let now_ms = chrono_now_ms();
                        poller.prune_dead_widgets();

                        let any_clock = poller.any_clock_active(now);
                        let any_metrics = poller.any_metrics_active(now);
                        let any_rings = poller.any_rings_active(now);
                        if !any_clock && !any_metrics && !any_rings {
                            return LoopAction::Park;
                        }

                        let commands_ready = poller.service.workspace_commands_ready();
                        let clock_due = any_clock
                            && poller.last_clock_tick_at.is_none_or(|at| {
                                now.saturating_duration_since(at) >= CLOCK_TICK_INTERVAL
                            });
                        let metrics_due = commands_ready
                            && any_metrics
                            && !poller.metrics.busy
                            && poller.last_metrics_poll_at.is_none_or(|at| {
                                now.saturating_duration_since(at) >= METRICS_POLL_INTERVAL
                            });
                        let quota_due = commands_ready
                            && any_rings
                            && !poller.quota.busy
                            && poller.quota.last_refresh_ms.is_none_or(|last| {
                                now_ms.saturating_sub(last) >= QUOTA_REFRESH_INTERVAL_MS
                            });

                        if clock_due || metrics_due || quota_due {
                            let mut clock_targets = Vec::new();
                            if clock_due {
                                poller.last_clock_tick_at = Some(now);
                                for entry in poller.widgets.values() {
                                    if entry.visibility.clock_active(now) {
                                        clock_targets.push(entry.widget.clone());
                                    }
                                }
                            }
                            if metrics_due {
                                poller.start_metrics_fetch(None, cx);
                            }
                            if quota_due {
                                poller.start_quota_fetch("if-stale", None, cx);
                            }
                            return LoopAction::RunAndContinue { clock_targets };
                        }

                        let mut wait: Option<Duration> = None;
                        let mut consider = |duration: Duration| {
                            wait = Some(match wait {
                                Some(current) => current.min(duration),
                                None => duration,
                            });
                        };
                        if any_clock {
                            let remaining = poller
                                .last_clock_tick_at
                                .map(|at| {
                                    CLOCK_TICK_INTERVAL
                                        .saturating_sub(now.saturating_duration_since(at))
                                })
                                .unwrap_or(CLOCK_TICK_INTERVAL);
                            consider(remaining);
                        }
                        if commands_ready && any_metrics && !poller.metrics.busy {
                            let remaining = poller
                                .last_metrics_poll_at
                                .map(|at| {
                                    METRICS_POLL_INTERVAL
                                        .saturating_sub(now.saturating_duration_since(at))
                                })
                                .unwrap_or(METRICS_POLL_INTERVAL);
                            consider(remaining);
                        }
                        if commands_ready && any_rings && !poller.quota.busy {
                            if let Some(last_ms) = poller.quota.last_refresh_ms {
                                let elapsed_ms = now_ms.saturating_sub(last_ms).max(0);
                                let rem_ms = QUOTA_REFRESH_INTERVAL_MS
                                    .saturating_sub(elapsed_ms)
                                    .max(1) as u64;
                                consider(Duration::from_millis(rem_ms));
                            }
                        }

                        match wait {
                            Some(duration) if !duration.is_zero() => LoopAction::Wait(duration),
                            Some(_) => LoopAction::Wait(Duration::from_millis(16)),
                            None => LoopAction::Park,
                        }
                    }) else {
                        break;
                    };

                    match action {
                        LoopAction::Park => {
                            if wakes.next().await.is_none() {
                                break;
                            }
                        }
                        LoopAction::Wait(duration) => {
                            let timer = cx.background_executor().timer(duration).fuse();
                            let wake = wakes.next().fuse();
                            futures::pin_mut!(timer, wake);
                            if let futures::future::Either::Left((signal, _)) =
                                futures::future::select(wake, timer).await
                            {
                                if signal.is_none() {
                                    break;
                                }
                            }
                        }
                        LoopAction::RunAndContinue { clock_targets } => {
                            for weak in clock_targets {
                                let _ = weak.update(cx, |widget, cx| {
                                    widget.apply_shared_clock_tick(cx);
                                });
                            }
                        }
                    }
                }
            });
            Self {
                service,
                widgets: HashMap::new(),
                quota: Rc::new(SharedQuotaState::default()),
                metrics: Rc::new(SharedMetricsState::default()),
                usage_request_generation: 0,
                metrics_request_generation: 0,
                last_metrics_poll_at: None,
                last_clock_tick_at: Some(Instant::now()),
                wake,
                _task: task,
            }
        });
        let pollers = &mut cx.global_mut::<SharedUsagePollers>().0;
        pollers.retain(|_, weak| weak.upgrade().is_some());
        pollers.insert(key, entity.downgrade());
        entity
    }

    fn register(
        &mut self,
        id: EntityId,
        widget: WeakEntity<SidebarUsageWidget>,
        visibility: Rc<WidgetVisibilityState>,
    ) {
        self.prune_dead_widgets();
        self.widgets
            .insert(id, RegisteredWidget { widget, visibility });
        let _ = self.wake.try_send(());
    }

    fn unregister(&mut self, id: EntityId) {
        if self.widgets.remove(&id).is_some() {
            let _ = self.wake.try_send(());
        }
    }

    fn prune_dead_widgets(&mut self) {
        self.widgets
            .retain(|_, entry| entry.widget.upgrade().is_some());
    }

    fn any_clock_active(&self, now: Instant) -> bool {
        self.widgets
            .values()
            .any(|entry| entry.visibility.clock_active(now))
    }

    fn any_metrics_active(&self, now: Instant) -> bool {
        self.widgets
            .values()
            .any(|entry| entry.visibility.metrics_active(now))
    }

    fn any_rings_active(&self, now: Instant) -> bool {
        self.widgets
            .values()
            .any(|entry| entry.visibility.rings_active(now))
    }

    fn start_quota_fetch(
        &mut self,
        policy: &'static str,
        requester: Option<EntityId>,
        cx: &mut Context<Self>,
    ) {
        if self.quota.busy || !self.service.workspace_commands_ready() {
            return;
        }
        self.usage_request_generation = self.usage_request_generation.wrapping_add(1);
        let request_generation = self.usage_request_generation;
        let quota = Rc::make_mut(&mut self.quota);
        quota.busy = true;
        quota.error = None;
        quota.seq = quota.seq.wrapping_add(1);
        let loading_snapshot = self.quota.clone();

        let now = Instant::now();
        self.prune_dead_widgets();
        let loading_targets = self
            .widgets
            .iter()
            .filter(|(id, entry)| {
                Some(**id) != requester && entry.visibility.rings_active(now)
            })
            .map(|(_, entry)| entry.widget.clone())
            .collect::<Vec<_>>();

        let service = self.service.clone();
        let receiver = start_quota_worker(service, policy);
        cx.spawn(async move |poller, cx| {
            for weak in loading_targets {
                let _ = weak.update(cx, |widget, cx| {
                    widget.apply_shared_quota(loading_snapshot.clone(), cx);
                });
            }
            let result = match receiver {
                Ok(receiver) => receiver.await.unwrap_or_else(|_| {
                    Err("Sidebar usage worker exited without returning a result.".into())
                }),
                Err(error) => Err(error),
            };
            let Ok((snapshot, targets)) = poller.update(cx, |poller, _| {
                if poller.usage_request_generation != request_generation {
                    return (poller.quota.clone(), Vec::new());
                }
                let quota = Rc::make_mut(&mut poller.quota);
                quota.busy = false;
                quota.last_refresh_ms = Some(chrono_now_ms());
                match result {
                    Ok(value) => {
                        quota.last_overview_generated_at =
                            value.get("generatedAt").and_then(Value::as_i64);
                        quota.overview = Some(Rc::new(value));
                        quota.error = None;
                    }
                    Err(error) => quota.error = Some(error),
                }
                quota.seq = quota.seq.wrapping_add(1);
                let _ = poller.wake.try_send(());
                let now = Instant::now();
                poller.prune_dead_widgets();
                let targets = poller
                    .widgets
                    .iter()
                    .filter(|(id, entry)| {
                        Some(**id) == requester || entry.visibility.rings_active(now)
                    })
                    .map(|(_, entry)| entry.widget.clone())
                    .collect::<Vec<_>>();
                (poller.quota.clone(), targets)
            }) else {
                return;
            };
            for weak in targets {
                let _ = weak.update(cx, |widget, cx| {
                    widget.apply_shared_quota(snapshot.clone(), cx);
                });
            }
        })
        .detach();
    }

    fn start_metrics_fetch(&mut self, requester: Option<EntityId>, cx: &mut Context<Self>) {
        if self.metrics.busy || !self.service.workspace_commands_ready() {
            return;
        }
        self.metrics_request_generation = self.metrics_request_generation.wrapping_add(1);
        let request_generation = self.metrics_request_generation;
        self.last_metrics_poll_at = Some(Instant::now());
        let metrics = Rc::make_mut(&mut self.metrics);
        metrics.busy = true;
        metrics.seq = metrics.seq.wrapping_add(1);

        let service = self.service.clone();
        let receiver = start_metrics_worker(service);
        cx.spawn(async move |poller, cx| {
            let result = match receiver {
                Ok(receiver) => receiver.await.unwrap_or_else(|_| {
                    Err("Sidebar metrics worker exited without returning a result.".into())
                }),
                Err(error) => Err(error),
            };
            let Ok((snapshot, targets)) = poller.update(cx, |poller, _| {
                if poller.metrics_request_generation != request_generation {
                    return (poller.metrics.clone(), Vec::new());
                }
                let metrics = Rc::make_mut(&mut poller.metrics);
                metrics.busy = false;
                match result {
                    Ok(value) => metrics.ingest_sample(value),
                    Err(error) => {
                        metrics.error = Some(error);
                        metrics.seq = metrics.seq.wrapping_add(1);
                    }
                }
                let _ = poller.wake.try_send(());
                let now = Instant::now();
                poller.prune_dead_widgets();
                let targets = poller
                    .widgets
                    .iter()
                    .filter(|(id, entry)| {
                        Some(**id) == requester || entry.visibility.metrics_active(now)
                    })
                    .map(|(_, entry)| entry.widget.clone())
                    .collect::<Vec<_>>();
                (poller.metrics.clone(), targets)
            }) else {
                return;
            };
            for weak in targets {
                let _ = weak.update(cx, |widget, cx| {
                    widget.apply_shared_metrics(snapshot.clone(), cx);
                });
            }
        })
        .detach();
    }
}

// ---------------------------------------------------------------------------
// Widget
// ---------------------------------------------------------------------------

/// Retained compact lower-sidebar widget. Created by the parent
/// (`Desktop::new`) and dropped into the sidebar-footer slot by
/// `render_sidebar`.
pub(crate) enum ResourceUsageEvent { Open }
impl EventEmitter<ResourceUsageEvent> for SidebarUsageWidget {}

pub struct SidebarUsageWidget {
    poller: Entity<SharedUsagePoller>,
    poller_wake: mpsc::Sender<()>,
    visibility: Rc<WidgetVisibilityState>,
    snapshot: Rc<Value>,
    revision: Option<String>,
    composed_palette: Option<crate::design::Palette>,
    tile_theme: NativeTileTheme,
    border_opacity: u16,
    sidebar_width: f32,
    retained: RetainedUsage,
    shared_quota: Rc<SharedQuotaState>,
    shared_metrics: Rc<SharedMetricsState>,
    metrics_history: Rc<VecDeque<Value>>,
    account_selection: HashMap<SidebarUsageProvider, String>,
    now_ms: i64,
    clock_pulse: u64,
    metrics_pulse: u64,
}

impl SidebarUsageWidget {
    /// Create the widget and attach it to the app-global [`SharedUsagePoller`]
    /// so quota and process-metrics polling are shared across all cached
    /// workspaces rather than duplicated per instance.
    pub fn new(
        service: DesktopService,
        snapshot: Rc<Value>,
        revision: Option<&str>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let now_ms = chrono_now_ms();
        let now = Instant::now();
        let visibility = Rc::new(WidgetVisibilityState::new_visible(now));
        let poller = SharedUsagePoller::shared(service, cx);
        let entity_id = cx.entity_id();
        let weak = cx.weak_entity();
        let (shared_quota, shared_metrics, poller_wake) = poller.update(cx, |poller, _| {
            poller.register(entity_id, weak, visibility.clone());
            (
                poller.quota.clone(),
                poller.metrics.clone(),
                poller.wake.clone(),
            )
        });
        cx.on_release(move |widget, cx| {
            widget.poller.update(cx, |poller, _| {
                poller.unregister(entity_id);
            });
        })
        .detach();
        let metrics_history = shared_metrics.history.clone();
        let mut widget = Self {
            poller,
            poller_wake,
            visibility,
            snapshot,
            revision: revision.map(str::to_owned),
            composed_palette: None,
            tile_theme: crate::design::tile_theme(),
            border_opacity: crate::design::border_opacity(),
            sidebar_width: 252.,
            retained: RetainedUsage::starting_at(now_ms),
            shared_quota,
            shared_metrics,
            metrics_history,
            account_selection: HashMap::new(),
            now_ms,
            clock_pulse: 0,
            metrics_pulse: 0,
        };
        widget.startup_service_ready(cx);
        widget
    }

    pub(super) fn startup_service_ready(&mut self, cx: &mut Context<Self>) {
        self.refresh_quota(cx);
        self.refresh_metrics(cx);
        let _ = self.poller_wake.try_send(());
    }

    /// Explicitly pause or resume polling for this workspace's usage widget.
    /// Hidden workspaces also pause automatically once their surfaces stop
    /// rendering for longer than `RENDER_FRESHNESS_WINDOW`; calling
    /// `set_visible(false, cx)` pauses immediately without waiting.
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        let changed = self
            .visibility
            .set_explicit_visible(visible, Instant::now());
        if visible {
            self.now_ms = chrono_now_ms();
            if self.sync_from_poller(cx) {
                cx.notify();
            }
        }
        if changed {
            let _ = self.poller_wake.try_send(());
        }
    }

    fn sync_from_poller(&mut self, cx: &App) -> bool {
        let poller = self.poller.read(cx);
        let mut changed = false;
        if self.shared_quota.seq != poller.quota.seq {
            self.shared_quota = poller.quota.clone();
            self.retained.invalidate();
            changed = true;
        }
        if self.shared_metrics.seq != poller.metrics.seq {
            self.shared_metrics = poller.metrics.clone();
            self.metrics_history = self.shared_metrics.history.clone();
            changed = true;
        }
        changed
    }

    fn apply_shared_quota(&mut self, quota: Rc<SharedQuotaState>, cx: &mut Context<Self>) {
        if self.shared_quota.seq == quota.seq {
            return;
        }
        self.shared_quota = quota;
        self.retained.invalidate();
        cx.notify();
    }

    fn apply_shared_metrics(&mut self, metrics: Rc<SharedMetricsState>, cx: &mut Context<Self>) {
        if self.shared_metrics.seq == metrics.seq {
            return;
        }
        self.shared_metrics = metrics;
        self.metrics_history = self.shared_metrics.history.clone();
        self.metrics_pulse = self.metrics_pulse.wrapping_add(1);
        cx.notify();
    }

    fn apply_shared_clock_tick(&mut self, cx: &mut Context<Self>) {
        self.now_ms = chrono_now_ms();
        self.clock_pulse = self.clock_pulse.wrapping_add(1);
        if self.retained.tick(
            newer_overview(&self.snapshot, self.shared_quota.overview.as_deref()),
            self.shared_quota.busy,
            self.shared_quota.error.as_deref().unwrap_or(""),
            self.now_ms,
        ) {
            cx.notify();
        }
    }

    fn touch_clock_render(&mut self, _cx: &mut Context<Self>) {
        let now = Instant::now();
        let was_inactive = !self.visibility.clock_active(now);
        self.visibility.explicit_visible.set(true);
        self.visibility.clock_rendered_at.set(Some(now));
        self.now_ms = chrono_now_ms();
        if was_inactive {
            let _ = self.poller_wake.try_send(());
        }
    }

    fn touch_metrics_render(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let was_inactive = !self.visibility.metrics_active(now);
        self.visibility.explicit_visible.set(true);
        self.visibility.metrics_rendered_at.set(Some(now));
        self.sync_from_poller(cx);
        if was_inactive {
            let _ = self.poller_wake.try_send(());
        }
    }

    /// Retain the fully composed desktop palette so this widget can be
    /// embedded as its own GPUI entity instead of flattening its view into
    /// the parent's render tree. Palette, width and native tile theme are
    /// retained together so a live tile-theme change invalidates this entity
    /// even when its palette and width have not changed.
    pub fn set_composed_palette(
        &mut self,
        palette: crate::design::Palette,
        sidebar_width: f32,
        cx: &mut Context<Self>,
    ) {
        let sidebar_width = if sidebar_width.is_finite() { sidebar_width.max(1.) } else { self.sidebar_width };
        let tile_theme = crate::design::tile_theme();
        let border_opacity = crate::design::border_opacity();
        if self.composed_palette != Some(palette)
            || (self.sidebar_width - sidebar_width).abs() > 0.01
            || self.tile_theme != tile_theme
            || self.border_opacity != border_opacity
        {
            self.composed_palette = Some(palette);
            self.sidebar_width = sidebar_width;
            self.tile_theme = tile_theme;
            self.border_opacity = border_opacity;
            self.retained.repaint();
            cx.notify();
        }
    }

    /// Refresh the cached snapshot. The parent passes its authoritative
    /// revision (`Desktop::self.revision`); the snapshot's own `revision`
    /// key is **not** used as a fallback because the parent owns that
    /// field separately. The snapshot payload (settings, theme, accent,
    /// `usageOverview`) is always ingested so the next render reflects the
    /// latest state, even when the revision is missing. Quota refreshes are
    /// governed by the backend cache lifetime and explicit configuration
    /// refreshes, not by unrelated global revisions.
    pub fn set_snapshot(
        &mut self,
        snapshot: &Value,
        revision: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        self.set_snapshot_shared(Rc::new(snapshot.clone()), revision, cx);
    }

    /// Shared-snapshot form used by the parent desktop. Its published value
    /// is already reference-counted, so the retained widget need not clone
    /// large transcript-bearing state merely to track settings and usage.
    pub fn set_snapshot_shared(
        &mut self,
        snapshot: Rc<Value>,
        revision: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let next_revision = revision.map(str::to_owned);
        if Rc::ptr_eq(&self.snapshot, &snapshot) && self.revision == next_revision {
            return;
        }
        let overview_changed = self.snapshot.get("usageOverview") != snapshot.get("usageOverview");
        let settings_changed = self.snapshot.get("settings") != snapshot.get("settings");
        // Always ingest the latest payload — settings / theme / accent /
        // `usageOverview` must be visible to the very next render.
        self.snapshot = snapshot;
        // A missing revision ingests state without replacing the parent's last
        // one; the backend stays idle until it emits a real revision.
        if next_revision.is_some() {
            self.revision = next_revision;
        }
        if overview_changed {
            self.retained.invalidate();
        }
        if settings_changed {
            self.retained.repaint();
        }
        cx.notify();
    }

    /// Backward-compatible convenience for callers that still want to
    /// drive the widget from `snapshot["revision"]`. Prefer the
    /// revision-explicit overload — the parent owns the authoritative
    /// revision field and should pass it directly.
    pub fn set_snapshot_from_value(&mut self, snapshot: &Value, cx: &mut Context<Self>) {
        let revision = snapshot.get("revision").and_then(Value::as_str);
        self.set_snapshot(snapshot, revision, cx);
    }

    /// Refresh the clock and allowance staleness; also check quota-cache expiry.
    pub fn tick_clock(&mut self, cx: &mut Context<Self>) {
        self.now_ms = chrono_now_ms();
        self.clock_pulse = self.clock_pulse.wrapping_add(1);
        self.sync_from_poller(cx);
        if self
            .shared_quota
            .last_refresh_ms
            .is_some_and(|last| self.now_ms.saturating_sub(last) >= QUOTA_REFRESH_INTERVAL_MS)
        {
            self.refresh_quota(cx);
        }
        if self.retained.tick(
            newer_overview(&self.snapshot, self.shared_quota.overview.as_deref()),
            self.shared_quota.busy,
            self.shared_quota.error.as_deref().unwrap_or(""),
            self.now_ms,
        ) {
            cx.notify();
        }
    }

    fn ensure_projected_map(&mut self) {
        self.retained.ensure_projected(
            newer_overview(&self.snapshot, self.shared_quota.overview.as_deref()),
            self.shared_quota.busy,
            self.shared_quota.error.as_deref().unwrap_or(""),
            self.now_ms,
        );
    }

    /// Issue a metrics read through the shared poller, deduplicated by
    /// the poller's `metrics.busy` flag.
    pub fn tick_metrics(&mut self, cx: &mut Context<Self>) {
        self.metrics_pulse = self.metrics_pulse.wrapping_add(1);
        self.refresh_metrics(cx);
    }

    /// Explicit cache-aware quota refresh. The shared poller also runs this
    /// after the backend cache interval expires. Never called from `render`.
    pub fn refresh_quota(&mut self, cx: &mut Context<Self>) {
        self.request_quota("if-stale", cx);
    }

    fn request_quota(&mut self, policy: &'static str, cx: &mut Context<Self>) {
        let requester = cx.entity_id();
        self.poller.update(cx, |poller, cx| {
            poller.start_quota_fetch(policy, Some(requester), cx);
        });
        if self.sync_from_poller(cx) {
            cx.notify();
        }
    }

    fn refresh_metrics(&mut self, cx: &mut Context<Self>) {
        let requester = cx.entity_id();
        self.poller.update(cx, |poller, cx| {
            poller.start_metrics_fetch(Some(requester), cx);
        });
        if self.sync_from_poller(cx) {
            cx.notify();
        }
    }

    /// Re-issue a quota refresh with `policy=refresh`, ignoring cache. The
    /// parent can call this after a provider account/configuration change or
    /// from a user refresh affordance. Never invoked from render.
    pub fn refresh_quota_force(&mut self, cx: &mut Context<Self>) {
        self.request_quota("refresh", cx);
    }

    /// A collapsed Tern sidebar keeps all providers and resource readings
    /// visible, but stacks them instead of squeezing the expanded layout.
    fn compact_tern(&self) -> bool {
        crate::design::tile_theme() == NativeTileTheme::Tern
            && self.sidebar_width * crate::design::interface_scale() as f32 / 100. <= 100.
    }

    /// Public render entry. Produces the lower sidebar statistics row
    /// containing the rings strip, the clock face, the metrics summary and
    /// (when expanded) the retained per-provider detail panel.
    ///
    /// `palette` is the **fully resolved** palette the parent already
    /// composed — the same value `Desktop::apply_native_theme` returns
    /// (stored light/dark preset, custom accent, contrast, surface tint,
    /// `native_theme_preset` override). Passing the resolved palette
    /// keeps source fidelity with the rest of the native shell, which
    /// uses the composed palette, not the raw `design::palette(...)`
    /// preset. When the parent cannot supply one, it may pass `None`
    /// and the widget falls back to `design::palette(...)` so the
    /// widget remains usable in isolation.
    pub fn build_widget(
        &mut self,
        palette: Option<crate::design::Palette>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let now = Instant::now();
        let was_inactive =
            !self.visibility.clock_active(now) || !self.visibility.metrics_active(now);
        self.visibility.explicit_visible.set(true);
        self.visibility.clock_rendered_at.set(Some(now));
        self.visibility.metrics_rendered_at.set(Some(now));
        self.now_ms = chrono_now_ms();
        self.sync_from_poller(cx);
        if was_inactive {
            let _ = self.poller_wake.try_send(());
        }

        let palette = palette.unwrap_or_else(|| {
            crate::design::palette(&self.snapshot["settings"], window.appearance())
        });
        self.ensure_projected_map();
        // Use one diameter for the entire footer, including the clock's
        // exact four-pixel size increment, so resize/account changes agree.
        let account_controls = self.retained.map.get(&SidebarUsageProvider::Codex)
            .is_some_and(|ring| ring.accounts.len() > 1);
        let ring_layout = if self.compact_tern() {
            let scale = crate::design::interface_scale() as f32 / 100.;
            RingRowLayout { diameter: 24. / scale, gap: 4. / scale, edge_padding: 4. / scale }
        } else {
            provider_ring_layout(self.sidebar_width, account_controls)
        };

        let mut root = div()
            .id("sidebar-usage-stats")
            .w_full()
            .flex()
            .flex_col()
            .gap_0();
        root = if crate::design::tile_theme() == NativeTileTheme::Tern {
            root
                .min_w_0()
                .flex_shrink_0()
        } else {
            root.border_t_1().border_color(rgb(palette.line))
        };

        // Provider rings live in the workspace bar; resource readings stay here.
        root = root.child(self.render_clock_row(ring_layout.diameter + 4., palette, window, cx));
        if let Some(error) = &self.shared_quota.error {
            root = root.child(
                div()
                    .w_full()
                    .min_w_0()
                    .p(px(crate::design::space::INSET))
                    .whitespace_normal()
                    .text_size(px(10.))
                    .text_color(rgb(palette.err()))
                    .child(format!("Allowance refresh failed: {error}")),
            );
        }
        if let Some(error) = &self.shared_metrics.error {
            root = root.child(
                div()
                    .text_size(px(10.))
                    .text_color(rgb(palette.err()))
                    .child(format!("Metrics refresh failed: {error}")),
            );
        }
        // Quiet unused field warnings for fields that exist for future hooks
        // (`last_refresh_ms`, `last_overview_generated_at`, `clock_pulse`, `metrics_pulse`).
        let _ = (
            self.shared_quota.last_refresh_ms,
            self.shared_quota.last_overview_generated_at,
            self.clock_pulse,
            self.metrics_pulse,
        );
        root.into_any_element()
    }

    fn build_workspace_rings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let now = Instant::now();
        let was_inactive = !self.visibility.rings_active(now);
        self.visibility.explicit_visible.set(true);
        self.visibility.rings_rendered_at.set(Some(now));
        self.now_ms = chrono_now_ms();
        self.sync_from_poller(cx);
        if was_inactive {
            let _ = self.poller_wake.try_send(());
        }

        let palette = self.composed_palette.unwrap_or_else(|| {
            crate::design::palette(&self.snapshot["settings"], window.appearance())
        });
        self.ensure_projected_map();
        let map = self.retained.map.clone();
        let account_controls = map.get(&SidebarUsageProvider::Codex)
            .is_some_and(|ring| ring.accounts.len() > 1);
        let layout = RingRowLayout { diameter: 28., gap: 5., edge_padding: 0. };
        let width = SidebarUsageProvider::ALL.len() as f32 * layout.diameter
            + (SidebarUsageProvider::ALL.len() - 1) as f32 * layout.gap
            + if account_controls { 2.0 * account_arrow_width() } else { 0. };
        div().id("workspace-usage-rings").flex_shrink_0()
            .w(px(width))
            .child(self.render_rings_row(&map, layout, palette, true, window, cx))
            .into_any_element()
    }
    fn render_rings_row(
        &mut self,
        map: &SidebarUsageMap,
        layout: RingRowLayout,
        palette: crate::design::Palette,
        in_header: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Five providers share the available width, including the existing
        // Codex account arrows. SVG artwork supplies additional clear space
        // outside its strokes; token-sized gaps and edge padding keep it airy.
        let mut strip = div()
            .id("sidebar-usage-rings")
            .w_full()
            .py(px(if in_header { 0. } else { crate::design::space::INSET }))
            .flex()
            .flex_row()
            .gap(px(layout.gap))
            .items_center()
            .justify_center()
            .px(px(layout.edge_padding));
        if !in_header && self.compact_tern() {
            strip = strip.flex_col().py(gpui_kit::px(4.));
        }
        for provider in SidebarUsageProvider::ALL {
            let ring = map.get(&provider).cloned().unwrap_or_default();
            strip = strip.child(self.render_ring(provider, &ring, layout.diameter, palette, !in_header && self.compact_tern(), window, cx));
        }
        strip.into_any_element()
    }

    fn render_ring(
        &mut self,
        provider: SidebarUsageProvider,
        ring: &SidebarUsageRing,
        ring_size: f32,
        palette: crate::design::Palette,
        compact: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = selected_ring(ring, self.account_selection.get(&provider).map(String::as_str));
        let ring = &selected;
        let active = ring.active.as_ref();
        let weekly = ring.weekly.as_ref();
        let active_dim = matches!(
            ring.status,
            SidebarUsageStatus::Loading
                | SidebarUsageStatus::Unavailable
                | SidebarUsageStatus::Error
        );
        let active_image = ring_svg_cached(remaining_percent(active).unwrap_or(0.0), false, active_dim, window, cx);
        let weekly_image = remaining_percent(weekly)
            .map(|remaining| ring_svg_cached(remaining, true, active_dim, window, cx));

        // Match the production icon-only view: provider artwork is centered
        // inside the usage strokes rather than replacing it with a letter.
        let provider_icon = crate::branding::provider_for_ink(provider.id(), "", palette.ink);

        let wrapper_id = format!("sidebar-usage-ring-{}", provider.id());
        let click_id = format!("sidebar-usage-ring-click-{}", provider.id());

        let mut ring_container = div()
            .id(SharedString::from(format!(
                "sidebar-usage-ring-container-{}",
                provider.id()
            )))
            .flex()
            .flex_shrink_0()
            .flex_row()
            .items_center()
            .justify_center();
        if provider == SidebarUsageProvider::Codex && ring.accounts.len() > 1 {
            let previous_provider = provider;
            ring_container = ring_container.child(
                Button::new("sidebar-usage-account-previous")
                    .ghost()
                    .xsmall()
                    .compact()
                    .w(if compact { gpui_kit::px(24.) } else { px(account_arrow_width()) })
                    .h(if compact { gpui_kit::px(24.) } else { px(30.0_f32.max(account_arrow_width())) })
                    .flex_shrink_0()
                    .when(compact, |button| button.min_w_0())
                    .p_0()
                    .icon(
                        Icon::default()
                            .data(icons_assets::ChevronLeft.1)
                            .with_size(if compact { gpui_kit::px(10.) } else { px(13.) }),
                    )
                    .tooltip("Previous Codex account")
                    .accessibility_label("Previous Codex account")
                    .on_click(cx.listener(move |widget, _, _, cx| {
                        widget.cycle_account(previous_provider, -1, cx);
                    })),
            );
        }
        let menu_ring = ring.clone();
        let menu_provider = provider;
        let retry_owner = cx.weak_entity();
        let retry_busy = self.shared_quota.busy;
        let face_content = div()
            .w(px(ring_size))
            .h(px(ring_size))
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .child(div().absolute().inset_0().child(img(active_image).size_full()))
            .children(weekly_image.map(|image| {
                div().absolute().inset_0().child(img(image).size_full())
            }))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        provider_icon
                            .map(|icon| img(icon).w(px(ring_size * 28. / 72.)).h(px(ring_size * 28. / 72.)).into_any_element())
                            .unwrap_or_else(|| div().size_0().into_any_element()),
                    ),
            );
        let click_label = format!("Show {} usage details", provider.label());
        let ring_face = Button::new(SharedString::from(click_id))
            .ghost()
            .xsmall()
            .compact()
            .p_0()
            .min_w_0()
            .accessibility_label(click_label)
            .w(px(ring_size))
            .h(px(ring_size))
            .child(face_content);
        let menu_title = format!("{} usage", provider.label());
        ring_container = ring_container.child(
            Popover::new(SharedString::from(format!(
                "sidebar-usage-menu-{}",
                provider.id()
            )))
            .anchor(Anchor::TopCenter)
            .offset(px(6.))
            .overlay_closable(true)
            .trigger(ring_face)
            .header(menu_title, "Allowance and reset windows")
            .content(move |_, _, _| {
                let retry_owner = retry_owner.clone();
                let show_retry = quota_failure_without_windows(
                    menu_ring.status, menu_ring.active.is_some(), menu_ring.weekly.is_some(),
                );
                div()
                    .id(SharedString::from(format!(
                        "sidebar-usage-menu-content-{}",
                        menu_provider.id()
                    )))
                    .debug_selector(move || {
                        format!("sidebar-usage-menu-content-{}", menu_provider.id())
                    })
                    .w(px(320.))
                    .max_w(px(360.))
                    .max_h(px(520.))
                    .overflow_y_scroll()
                    .child(provider_usage_menu_content(
                        menu_provider,
                        &menu_ring,
                        None,
                        palette,
                    ))
                    .when(show_retry, |content| content.child(
                        div().px_3().pb_3().child(
                            Button::new("sidebar-usage-retry")
                                .label(if retry_busy { "Retrying…" } else { "Retry" })
                                .disabled(retry_busy)
                                .on_click(move |_, _, cx| {
                                    let _ = retry_owner.update(cx, |widget, cx| widget.refresh_quota_force(cx));
                                }),
                        ),
                    ))
            }),
        );
        if provider == SidebarUsageProvider::Codex && ring.accounts.len() > 1 {
            ring_container = ring_container.child(
                Button::new("sidebar-usage-account-next")
                    .ghost()
                    .xsmall()
                    .compact()
                    .w(if compact { gpui_kit::px(24.) } else { px(account_arrow_width()) })
                    .h(if compact { gpui_kit::px(24.) } else { px(30.0_f32.max(account_arrow_width())) })
                    .flex_shrink_0()
                    .when(compact, |button| button.min_w_0())
                    .p_0()
                    .icon(
                        Icon::default()
                            .data(icons_assets::ChevronRight.1)
                            .with_size(if compact { gpui_kit::px(10.) } else { px(13.) }),
                    )
                    .tooltip("Next Codex account")
                    .accessibility_label("Next Codex account")
                    .on_click(cx.listener(move |widget, _, _, cx| {
                        widget.cycle_account(provider, 1, cx);
                    })),
            );
        }
        let wrap = div()
            .id(SharedString::from(wrapper_id))
            .flex()
            .flex_col()
            .items_center()
            .gap_0()
            .child(ring_container);

        wrap.into_any_element()
    }

    fn render_clock_row(
        &self,
        clock_size: f32,
        palette: crate::design::Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cpu = self.shared_metrics.cpu_percent;
        let memory_mib = self
            .shared_metrics
            .metrics
            .as_deref()
            .and_then(|sample| sample.get("residentMemoryBytes"))
            .and_then(Value::as_f64)
            .map(|bytes| bytes / (1024.0 * 1024.0));
        let memory_text = memory_mib
            .map(format_memory)
            .unwrap_or_else(|| "···".into());
        let compact_memory_text = memory_mib
            .map(compact_memory)
            .unwrap_or_else(|| "···".into());
        let memory_ceiling = memory_history_ceiling(&self.shared_metrics.memory_history);
        let cpu_ceiling = 100.0_f64;
        let cpu_level = level_for_cpu(cpu);
        let memory_level = level_for_memory(memory_mib);
        let trace_color = |level| match level {
            "medium" | "high" | "critical" => metric_level_color(level, palette),
            _ => palette.accent,
        };
        let cpu_spark = native_sparkline(
            self.shared_metrics.cpu_history.iter().copied(),
            cpu_ceiling,
            trace_color(cpu_level),
        );
        let memory_spark = native_sparkline(
            self.shared_metrics.memory_history.iter().copied(),
            memory_ceiling,
            trace_color(memory_level),
        );

        let mut body = div()
            .id("sidebar-usage-clock-row")
            .w_full()
            .border_t_1()
            .border_color(rgb(palette.line))
            .p(px(crate::design::space::INSET))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(crate::design::space::TIGHT));
        if self.compact_tern() {
            body = body.flex_col().p(gpui_kit::px(4.)).gap(gpui_kit::px(4.));
        }
        body = body.child(crate::native_clock::clock_face(
            self.now_ms.max(0) as u64,
            palette,
            clock_size,
        ));
        body = body.child(
            div()
                .id("sidebar-clock-usage-separator")
                .debug_selector(|| "sidebar-clock-usage-separator".into())
                .flex_shrink_0()
                .bg(rgb(palette.line))
                .when(self.compact_tern(), |separator| {
                    separator.w_full().h(px(1.))
                })
                .when(!self.compact_tern(), |separator| {
                    separator.w(px(1.)).h(px(clock_size))
                }),
        );
        body = body.child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .when(self.compact_tern(), |metrics| metrics.w_full())
                .gap(px(6.))
                .child(self.render_metric_row(
                    "CPU",
                    cpu_level,
                    cpu,
                    format_cpu(cpu, false),
                    format_cpu(cpu, true),
                    cpu_spark,
                    palette,
                ))
                .child(self.render_metric_row(
                    "RAM",
                    memory_level,
                    memory_mib,
                    memory_text,
                    compact_memory_text,
                    memory_spark,
                    palette,
                )),
        );
        Button::new("sidebar-resource-usage")
            .ghost()
            .rounded(gpui_kit::component::button::ButtonRounded::None)
            .w_full()
            .p_0()
            .compact()
            .h_auto()
            .min_h(px(clock_size))
            .accessibility_label("Open app resource usage")
            .tooltip("GUI, backend and child processes")
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ResourceUsageEvent::Open)))
            .child(body)
            .into_any_element()
    }

    fn resource_revision(&self) -> (i64, Option<String>, Option<crate::design::Palette>) {
        (
            self.shared_metrics
                .history
                .back()
                .and_then(|sample| sample["sampledAt"].as_i64())
                .unwrap_or_default(),
            self.shared_metrics.error.clone(),
            self.composed_palette,
        )
    }

    pub(crate) fn resource_palette(&self, window: &Window) -> crate::design::Palette {
        self.composed_palette.unwrap_or_else(|| crate::settings::palette(&self.snapshot["settings"], window.appearance()))
    }

    fn render_metric_row(
        &self,
        label: &'static str,
        level: &'static str,
        _value: Option<f64>,
        full_text: String,
        compact_text: String,
        sparkline: AnyElement,
        palette: crate::design::Palette,
    ) -> AnyElement {
        let token = metric_level_color(level, palette);
        // Local samples include the independent GUI and the backend tree.
        // Explain the capacity scale without adding clutter to compact labels.
        let (tooltip, accessibility_label) = match label {
            "CPU" => (
                "Monitter CPU — GUI, backend and agents; 100% = all logical CPUs",
                "Monitter CPU as a percentage of total machine capacity",
            ),
            "RAM" => (
                "Monitter RAM — GUI, backend and agents",
                "Monitter RAM — GUI, backend and agents",
            ),
            _ => ("Monitter process metrics", "Monitter process metrics"),
        };
        if self.compact_tern() {
            return div()
                .id(format!("sidebar-usage-metric-{label}"))
                .aria_label(accessibility_label)
                .managed_tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .w_full()
                        .flex()
                        .justify_between()
                        .text_size(gpui_kit::px(8.))
                        .font_family(crate::design::FONT_MONO)
                        .child(div().text_color(rgb(DEFAULT_MUTED_TOKEN)).child(label))
                        .child(div().text_color(rgb(token)).child(compact_text)),
                )
                .child(
                    div()
                        .w_full()
                        .h(gpui_kit::px(14.))
                        .overflow_hidden()
                        .child(sparkline),
                )
                .into_any_element();
        }
        div()
            .id(format!("sidebar-usage-metric-{label}"))
            .aria_label(accessibility_label)
            .managed_tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .child(
                div()
                    .w(px(24.))
                    .text_size(px(10.))
                    .text_color(rgb(DEFAULT_MUTED_TOKEN))
                    .font_family(crate::design::FONT_MONO)
                    .child(label),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(14.))
                    .overflow_hidden()
                    .child(sparkline),
            )
            .child(
                div()
                    .w(px(38.))
                    .flex_shrink_0()
                    .text_size(px(10.))
                    .text_color(rgb(token))
                    .font_family(crate::design::FONT_MONO)
                    .child(if full_text == compact_text {
                        full_text
                    } else {
                        compact_text
                    }),
            )
            .into_any_element()
    }

    fn cycle_account(
        &mut self,
        provider: SidebarUsageProvider,
        delta: isize,
        cx: &mut Context<Self>,
    ) {
        self.ensure_projected_map();
        let Some(ring) = self.retained.map.get(&provider) else {
            return;
        };
        if ring.accounts.len() < 2 {
            return;
        }
        let current_key = self
            .account_selection
            .get(&provider)
            .or_else(|| ring.accounts.first().map(|account| &account.key));
        let current_index = current_key
            .and_then(|key| ring.accounts.iter().position(|account| &account.key == key))
            .unwrap_or(0) as isize;
        let account_count = ring.accounts.len() as isize;
        let next_index = (current_index + delta).rem_euclid(account_count) as usize;
        self.account_selection
            .insert(provider, ring.accounts[next_index].key.clone());
        self.retained.bump_rings();
        cx.notify();
    }

    /// Public access for tests and parent queries. Last projection seen by
    /// the renderer; never fabricated.
    pub fn current_map(&self) -> SidebarUsageMap {
        (*self.retained.map).clone()
    }

    /// Public access for tests and parent queries. Whether the metrics
    /// sample slot is filled.
    pub fn has_metrics(&self) -> bool {
        self.shared_metrics.metrics.is_some()
    }
}

fn merge_rings(cached: SidebarUsageRing, next: SidebarUsageRing) -> SidebarUsageRing {
    SidebarUsageRing {
        provider: next.provider,
        status: merge_status(cached.status, next.status),
        active: next.active.or(cached.active),
        weekly: next.weekly.or(cached.weekly),
        message: next.message.or(cached.message),
        updated_at: next.updated_at.or(cached.updated_at),
        account_label: next.account_label.or(cached.account_label),
        accounts: if next.accounts.is_empty() {
            cached.accounts
        } else {
            next.accounts
        },
    }
}

fn quota_failure_without_windows(status: SidebarUsageStatus, has_active: bool, has_weekly: bool) -> bool {
    status == SidebarUsageStatus::Error && !has_active && !has_weekly
}

fn provider_usage_menu_content(
    provider: SidebarUsageProvider,
    ring: &SidebarUsageRing,
    account: Option<&SidebarUsageAccount>,
    palette: crate::design::Palette,
) -> AnyElement {
    // A selected account owns all displayed fields, including absent values.
    // Never combine its status with another account's allowance or timestamp.
    let selected = account.map(|account| SidebarUsageRing {
        provider,
        status: account.status,
        active: account.active.clone(),
        weekly: account.weekly.clone(),
        message: account.message.clone(),
        updated_at: account.updated_at,
        account_label: Some(account.label.clone()),
        accounts: Vec::new(),
    });
    let ring = selected.as_ref().unwrap_or(ring);
    let active = account
        .and_then(|account| account.active.as_ref())
        .or(ring.active.as_ref());
    let weekly = account
        .and_then(|account| account.weekly.as_ref())
        .or(ring.weekly.as_ref());
    let mut body = div()
        .id(format!("sidebar-usage-menu-details-{}", provider.id()))
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .text_color(rgb(palette.ink));
    body = body.child(
        div()
            .text_size(px(12.))
            .text_color(rgb(palette.muted))
            .child(format!("{} · {}", state_label(ring), provider.label())),
    );
    if let Some(label) = account
        .map(|account| account.label.as_str())
        .or(ring.account_label.as_deref())
    {
        body = body.child(format!("Account: {label}"));
    }
    for window in [active, weekly].into_iter().flatten() {
        let used = if window.unlimited {
            "Unlimited".to_owned()
        } else {
            window
                .used_percent
                .filter(|value| value.is_finite() && (0.0..=100.0).contains(value))
                .map(|value| format!("{value:.0}%"))
                .unwrap_or_else(|| "Not reported".into())
        };
        let remaining = if window.unlimited {
            "Unlimited".to_owned()
        } else {
            window
                .used_percent
                .filter(|value| value.is_finite() && (0.0..=100.0).contains(value))
                .map(|value| format!("{:.0}%", 100.0 - value))
                .unwrap_or_else(|| "Not reported".into())
        };
        let reset = window
            .resets_at
            .map(|stamp| {
                chrono::DateTime::<chrono::Utc>::from_timestamp_millis(stamp)
                    .map(|time| {
                        time.with_timezone(&chrono::Local)
                            .format("%Y-%m-%d %H:%M %Z")
                            .to_string()
                    })
                    .unwrap_or_else(|| "Not reported".into())
            })
            .or_else(|| {
                window
                    .reset_label
                    .as_deref()
                    .as_deref()
                    .map(strip_reset_prefix)
            })
            .unwrap_or_else(|| "Not reported".into());
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded_md()
                .bg(crate::design::surface_color(palette.soft))
                .child(div().text_size(px(14.)).child(window.label.clone()))
                .child(format!("Used: {used}"))
                .child(format!("Remaining: {remaining}"))
                .child(format!("Resets: {reset}")),
        );
    }
    if active.is_none() && weekly.is_none() {
        let message = if ring.status == SidebarUsageStatus::Error {
            "Quota is unavailable because the latest refresh failed. The remaining amount is unknown."
        } else {
            "No allowance windows reported."
        };
        body = body.child(
            div()
                .p(px(crate::design::space::INSET))
                .text_size(px(crate::design::SECONDARY_TEXT_SIZE))
                .text_color(rgb(palette.muted))
                .child(message),
        );
    }
    if let Some(message) = account
        .and_then(|account| account.message.as_ref())
        .or(ring.message.as_ref())
    {
        if !message.is_empty() && ring.status != SidebarUsageStatus::Error {
            body = body.child(message.clone());
        }
    }
    if let Some(updated_at) = account
        .and_then(|account| account.updated_at)
        .or(ring.updated_at)
    {
        let checked = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(updated_at)
            .map(|time| {
                time.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M %Z")
                    .to_string()
            })
            .unwrap_or_else(|| "Not reported".into());
        body = body.child(
            div()
                .text_size(px(11.))
                .text_color(rgb(palette.muted))
                .child(format!("Last checked: {checked}")),
        );
    } else {
        body = body.child(
            div()
                .text_size(px(11.))
                .text_color(rgb(palette.muted))
                .child("Last checked: Not reported"),
        );
    }
    body.into_any_element()
}

fn merge_status(cached: SidebarUsageStatus, next: SidebarUsageStatus) -> SidebarUsageStatus {
    // A cached `ready` projection survives a transient `loading` overlay
    // produced by an in-flight refresh so the widget does not flicker.
    if next == SidebarUsageStatus::Loading
        && cached != SidebarUsageStatus::Loading
        && cached != SidebarUsageStatus::Unavailable
    {
        return cached;
    }
    next
}

fn memory_history_ceiling(history: &VecDeque<f64>) -> f64 {
    history.iter().copied().fold(512.0_f64, f64::max).max(512.0) * 1.08
}

#[path = "resource_usage.rs"]
pub(crate) mod resource_usage;

/// A retained header view shares the sidebar's quota cache and click handlers.
/// Observing the source keeps account switches and background refreshes visible.
pub struct WorkspaceUsageRings {
    source: Entity<SidebarUsageWidget>,
    last_rings_revision: u64,
    _subscription: Subscription,
}
/// The title-bar clock is retained separately from the provider rings so the
/// shell can place it with navigation controls without duplicating polling.
/// A second view of the existing process sampler. Redraw only on a completed
/// sample, an availability transition, or a palette change; never poll in render.
#[derive(PartialEq)]
struct GraphRevision(Option<i64>, bool, Option<crate::design::Palette>);
impl GraphRevision {
    fn read(source: &SidebarUsageWidget) -> Self {
        Self(
            source
                .shared_metrics
                .history
                .back()
                .and_then(|m| m["sampledAt"].as_i64()),
            source.shared_metrics.error.is_some(),
            source.composed_palette,
        )
    }
}

pub struct WorkspaceResourceGraph {
    lines: bool,
    source: Entity<SidebarUsageWidget>,
    revision: GraphRevision,
    _subscription: Subscription,
}
impl WorkspaceResourceGraph {
    pub fn new(source: Entity<SidebarUsageWidget>, cx: &mut Context<Self>) -> Self {
        let revision = GraphRevision::read(source.read(cx));
        let subscription = cx.observe(&source, |graph: &mut Self, source, cx| {
            let next = GraphRevision::read(source.read(cx));
            if next != graph.revision {
                graph.revision = next;
                cx.notify();
            }
        });
        Self { source, lines: false, revision, _subscription: subscription }
    }
}
impl Render for WorkspaceResourceGraph {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.source.update(cx, |source, cx| {
            source.touch_metrics_render(cx);
        });
        let source = self.source.read(cx);
        let palette = source.resource_palette(window);
        let available = source.shared_metrics.error.is_none();
        let action = if self.lines { "Show bar graphs" } else { "Show line graphs" };
        let row = |label: &'static str, history: &VecDeque<f64>, ceiling: f64, color: u32| {
            const SAMPLES: usize = 10;
            let n = if available { history.len().min(SAMPLES) } else { 0 };
            let mut plot = div().w(px(39.)).h(px(10.)).flex().items_end().justify_end().gap(px(1.));
            let samples = history.iter().skip(history.len() - n).copied();
            if self.lines && n > 0 {
                // The first sample is a point, not yet a trend. Keep it at the
                // right edge and extend the trace leftward as history fills.
                let width = (4 * n - 1) as f32;
                let values = samples.chain((n == 1).then(|| history[history.len() - 1]));
                plot = plot.child(div().flex_shrink_0().w(px(width)).h(px(10.))
                    .child(sparkline_at_height(values, ceiling, color, 10.)));
            } else {
                for value in samples {
                    let height = if value > 0. { (10. * value / ceiling).clamp(1., 10.) } else { 0. };
                    plot = plot.child(div().w(px(3.)).h(px(height as f32)).bg(rgb(color)));
                }
            }
            let current = if n == 0 { "unavailable".to_owned() } else if label == "CPU" {
                format_cpu(history.back().copied(), false)
            } else { format_memory(history[history.len() - 1]) };
            let scale = if label == "CPU" { "100% = all logical CPUs".to_owned() }
                else { format!("chart ceiling {}", format_memory(ceiling)) };
            let hint = format!("Monitter {label}: {current} · GUI, backend and agents · {scale} · {action} · Right-click for resource usage");
            div().id(format!("topbar-{label}-plot")).aria_label(hint.clone())
                .managed_tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
                .flex().items_center().gap(px(3.)).h(px(12.))
                .child(div().w(px(22.)).text_size(px(9.)).text_color(rgb(palette.muted)).child(label))
                .child(plot.bg(rgb(palette.soft)).when(n == 0, |p| p.child(div().text_size(px(8.)).text_color(rgb(palette.muted)).child("—"))))
        };
        Button::new("workspace-resource-graph-toggle").ghost().compact().p_0()
            .flex_shrink_0().w(px(64.)).h(px(25.)).accessibility_label(format!("CPU and RAM usage. {action}"))
            .child(div().flex().flex_col().gap(px(1.))
                .child(row("CPU", &source.shared_metrics.cpu_history, 100., palette.accent))
                .child(row("RAM", &source.shared_metrics.memory_history, memory_history_ceiling(&source.shared_metrics.memory_history), palette.ok())))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, cx.listener(|graph, _, _, cx| {
                cx.stop_propagation();
                graph.source.update(cx, |_, cx| cx.emit(ResourceUsageEvent::Open));
            }))
            .on_click(cx.listener(|graph, _, _, cx| { graph.lines = !graph.lines; cx.notify(); }))
    }
}

pub struct WorkspaceClock {
    digital: bool,
    source: Entity<SidebarUsageWidget>,
    last_clock_revision: u64,
    _subscription: Subscription,
}
impl WorkspaceClock {
    pub fn new(source: Entity<SidebarUsageWidget>, cx: &mut Context<Self>) -> Self {
        let last_clock_revision = source.read(cx).retained.clock_revision;
        let subscription = cx.observe(&source, |view: &mut Self, source, cx| {
            let revision = source.read(cx).retained.clock_revision;
            if view.last_clock_revision != revision {
                view.last_clock_revision = revision;
                cx.notify();
            }
        });
        Self { source, digital: false, last_clock_revision, _subscription: subscription }
    }
}
impl Render for WorkspaceClock {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.source.update(cx, |source, cx| {
            source.touch_clock_render(cx);
        });
        let source = self.source.read(cx);
        let palette = source.resource_palette(window);
        let now_ms = source.now_ms;
        let (face, hint, label) = if self.digital {
            let local = chrono::DateTime::from_timestamp_millis(now_ms)
                .map(|utc| utc.with_timezone(&chrono::Local)).unwrap_or_else(chrono::Local::now);
            let time = local.format("%H:%M:%S").to_string();
            let date = local.format("%Y-%m-%d").to_string();
            let label = format!("{time}, {date}. Switch to analog clock");
            (crate::native_clock::digital_face(time, date, palette), "Switch to analog clock", label)
        } else {
            (crate::native_clock::clock_face(now_ms.max(0) as u64, palette, 28.),
                "Show digital time and date", "Analog clock. Show digital time and date".to_owned())
        };
        Button::new("workspace-clock-toggle").ghost().compact().p_0().flex_shrink_0()
            .w(px(if self.digital { 64. } else { 28. })).h(px(28.))
            .debug_selector({ let digital = self.digital; move || if digital { "workspace-digital-clock" } else { "workspace-analog-clock" }.into() })
            .accessibility_label(label).tooltip(hint).child(face)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|clock, _, _, cx| { clock.digital = !clock.digital; cx.notify(); }))
    }
}
impl WorkspaceUsageRings {
    pub fn new(source: Entity<SidebarUsageWidget>, cx: &mut Context<Self>) -> Self {
        let last_rings_revision = source.read(cx).retained.rings_revision;
        let subscription = cx.observe(&source, |view: &mut Self, source, cx| {
            let revision = source.read(cx).retained.rings_revision;
            if view.last_rings_revision != revision {
                view.last_rings_revision = revision;
                cx.notify();
            }
        });
        Self { source, last_rings_revision, _subscription: subscription }
    }
}
impl Render for WorkspaceUsageRings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.source.update(cx, |source, cx| source.build_workspace_rings(window, cx))
    }
}

impl Render for SidebarUsageWidget {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Prefer the parent-composed tokens (custom accent / contrast / tint /
        // stored preset); the fallback keeps the retained widget usable alone.
        self.build_widget(self.composed_palette, window, cx)
    }
}

// ---------------------------------------------------------------------------
// Constants for the metrics row token. Lives in `design` in the production
// modules; locally aliased so this module stays self-contained.
// ---------------------------------------------------------------------------

const DEFAULT_MUTED_TOKEN: u32 = 0xa4a4a4;

// ---------------------------------------------------------------------------
// Tests — pure mapping functions over real backend payload shapes.
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn ring_row_stays_single_line_at_narrow_and_standard_sidebar_widths() {
        for (width, account_arrows) in [
            (100.0, true),
            (120.0, true),
            (252.0, false),
            (252.0, true),
        ] {
            let layout = provider_ring_layout(width, account_arrows);
            let occupied = layout.diameter * PROVIDER_RING_COUNT as f32
                + layout.gap * (PROVIDER_RING_COUNT - 1) as f32
                + layout.edge_padding * 2.0
                + if account_arrows { 2.0 * account_arrow_width() } else { 0.0 };
            assert!(
                layout.diameter >= 1.0 && layout.diameter <= RING_MAX_DIAMETER
            );
            assert_eq!(layout.gap, crate::design::space::TIGHT);
            assert!(
                occupied <= width + 0.01,
                "{occupied} exceeds {width}"
            );
        }
    }

    #[::core::prelude::v1::test]
    fn capped_rings_spread_extra_width_between_slots_and_keep_clock_increment() {
        let standard = provider_ring_layout(400.0, false);
        assert_eq!(standard.diameter, 64.0);
        assert!((standard.gap - 17.5).abs() < 0.01);
        assert_eq!(standard.diameter + 4.0, 68.0);

        let with_codex_arrows = provider_ring_layout(400.0, true);
        assert_eq!(with_codex_arrows.diameter, 64.0);
        // Two 24 px account controls leave 22 px for four gaps.
        assert_eq!(account_arrow_width(), 24.0);
        assert_eq!(with_codex_arrows.gap, 5.5);
        assert_eq!(with_codex_arrows.edge_padding, crate::design::space::TIGHT);
    }

    fn sample_overview() -> Value {
        let raw = r#"{
            "generatedAt": 1700000000000,
            "capturedSince": 1699999000000,
            "subscriptions": [
                {
                    "provider": "codex", "hostId": "host-a", "source": "codex-cli",
                    "accountLabel": "Alex", "codexHome": "/Users/alex/.codex",
                    "state": "available", "planType": "Plus", "fetchedAt": 1699999900000,
                    "staleAfter": 1700000500000,
                    "windows": [
                        { "key": "five_hour", "label": "5h", "usedPercent": 32.0, "resetsAt": 1700000400000 },
                        { "key": "weekly", "label": "Week", "usedPercent": 78.0, "resetsAt": 1700500000000 }
                    ],
                    "balances": [],
                    "error": null
                },
                {
                    "provider": "claude", "hostId": "host-a", "source": "anthropic-cli",
                    "state": "unsupported", "planType": null, "fetchedAt": 1699999900000,
                    "staleAfter": null,
                    "windows": [], "balances": [], "error": null
                },
                {
                    "provider": "minimax", "hostId": "host-a", "source": "mmx-cli",
                    "state": "available", "planType": null,
                    "fetchedAt": 1699999900000, "staleAfter": 1700000500000,
                    "windows": [
                        { "key": "current_interval", "label": "5h", "usedPercent": 12.0, "resetsAt": 1700000700000 }
                    ],
                    "balances": [], "error": null
                },
                {
                    "provider": "gemini", "hostId": "host-a", "source": "gemini-cli",
                    "state": "error", "planType": null, "fetchedAt": 1699999900000,
                    "staleAfter": null,
                    "windows": [], "balances": [], "error": "OAuth refresh failed"
                },
                {
                    "provider": "opencode-go", "hostId": "host-a", "source": "opencode-cli",
                    "state": "available", "planType": null, "fetchedAt": 1699999900000,
                    "staleAfter": 1700000500000,
                    "windows": [
                        { "key": "primary", "label": "Primary", "usedPercent": 65.0 }
                    ],
                    "balances": [], "error": null
                }
            ],
            "providerTotals": [], "recentRuns": []
        }"#;
        serde_json::from_str(raw).expect("sample overview should parse")
    }

    #[::core::prelude::v1::test]
    fn projection_keeps_every_provider_with_no_fabrication() {
        let overview = sample_overview();
        let map = project_sidebar_usage_map(Some(&overview), false, "", 1_700_000_000_000);
        for provider in SidebarUsageProvider::ALL {
            assert!(map.contains_key(&provider), "missing provider {provider:?}");
        }
        // Claude unsupported → status == unavailable + structured message
        let claude = map.get(&SidebarUsageProvider::Claude).unwrap();
        assert_eq!(claude.status, SidebarUsageStatus::Unavailable);
        assert_eq!(
            claude.message.as_deref(),
            Some("Claude does not expose an on-demand quota read.")
        );
        // Codex shows numeric value because used_percent is reported
        let codex = map.get(&SidebarUsageProvider::Codex).unwrap();
        assert_eq!(codex.status, SidebarUsageStatus::Ready);
        assert!(codex.active.is_some());
        assert!(codex.shows_value());
        // Gemini error → status = Error + message carried through
        let gemini = map.get(&SidebarUsageProvider::Gemini).unwrap();
        assert_eq!(gemini.status, SidebarUsageStatus::Error);
        assert_eq!(gemini.message.as_deref(), Some("OAuth refresh failed"));
        // MiniMax primary window
        let minimax = map.get(&SidebarUsageProvider::MiniMax).unwrap();
        assert_eq!(minimax.status, SidebarUsageStatus::Ready);
        assert!(minimax.active.is_some());
        // Opencode-go primary
        let opencode = map.get(&SidebarUsageProvider::OpencodeGo).unwrap();
        assert!(opencode.shows_value());
    }

    #[::core::prelude::v1::test]
    fn stale_status_transitions_when_stale_after_is_in_the_past() {
        let mut overview = sample_overview();
        overview["subscriptions"][0]["staleAfter"] = json!(1_699_999_000_000_i64);
        let map = project_sidebar_usage_map(Some(&overview), false, "", 1_700_000_000_000);
        let codex = map.get(&SidebarUsageProvider::Codex).unwrap();
        assert_eq!(codex.status, SidebarUsageStatus::Stale);
    }

    #[::core::prelude::v1::test]
    fn empty_overview_projects_explicit_unavailable_per_provider() {
        let map = project_sidebar_usage_map(None, false, "", 1_700_000_000_000);
        for provider in SidebarUsageProvider::ALL {
            let ring = map.get(&provider).unwrap();
            assert_eq!(ring.status, SidebarUsageStatus::Unavailable);
            assert!(ring.message.is_none());
            assert!(ring.active.is_none());
            assert!(ring.weekly.is_none());
        }
    }

    #[::core::prelude::v1::test]
    fn loading_state_overrides_unavailable_only() {
        let map = project_sidebar_usage_map(None, true, "", 1_700_000_000_000);
        for provider in SidebarUsageProvider::ALL {
            assert_eq!(
                map.get(&provider).unwrap().status,
                SidebarUsageStatus::Loading
            );
        }
    }

    #[::core::prelude::v1::test]
    fn request_error_without_loading_projects_error_state() {
        let map = project_sidebar_usage_map(None, false, "boom", 1_700_000_000_000);
        for provider in SidebarUsageProvider::ALL {
            assert_eq!(
                map.get(&provider).unwrap().status,
                SidebarUsageStatus::Error
            );
        }
    }

    #[::core::prelude::v1::test]
    fn shows_value_is_false_when_percent_missing() {
        let mut overview = sample_overview();
        overview["subscriptions"][0]["windows"] = json!([]);
        let map = project_sidebar_usage_map(Some(&overview), false, "", 1_700_000_000_000);
        let codex = map.get(&SidebarUsageProvider::Codex).unwrap();
        assert!(!codex.shows_value());
    }

    #[::core::prelude::v1::test]
    fn unlimited_window_shows_value_with_no_percent() {
        let raw = r#"{
            "generatedAt": 1700000000000,
            "capturedSince": 1699999000000,
            "subscriptions": [
                {
                    "provider": "codex", "hostId": "host-a", "source": "codex-cli",
                    "state": "available", "planType": null, "fetchedAt": 1699999900000,
                    "staleAfter": 1700000500000,
                    "windows": [
                        { "key": "five_hour", "label": "5h (Unlimited)", "usedPercent": null }
                    ],
                    "balances": [], "error": null
                }
            ],
            "providerTotals": [], "recentRuns": []
        }"#;
        let overview: Value = serde_json::from_str(raw).unwrap();
        let map = project_sidebar_usage_map(Some(&overview), false, "", 1_700_000_000_000);
        let codex = map.get(&SidebarUsageProvider::Codex).unwrap();
        assert!(codex.shows_value());
        assert_eq!(
            percent_text(codex.active.as_ref().and_then(|w| w.used_percent), true),
            "∞"
        );
    }

    #[::core::prelude::v1::test]
    fn multi_account_codex_emits_account_keys() {
        let raw = r#"{
            "generatedAt": 1700000000000,
            "capturedSince": 1699999000000,
            "subscriptions": [
                {
                    "provider": "codex", "hostId": "host-a", "source": "codex-cli",
                    "codexHome": "/Users/alex/.codex", "accountLabel": "Alex",
                    "state": "available", "planType": null, "fetchedAt": 1699999900000,
                    "staleAfter": 1700000500000,
                    "windows": [{ "key": "five_hour", "label": "5h", "usedPercent": 25.0 }],
                    "balances": [], "error": null
                },
                {
                    "provider": "codex", "hostId": "host-a", "source": "codex-cli",
                    "codexHome": "/Users/work/.codex", "accountLabel": "Work",
                    "state": "available", "planType": null, "fetchedAt": 1699999900000,
                    "staleAfter": 1700000500000,
                    "windows": [{ "key": "five_hour", "label": "5h", "usedPercent": 55.0 }],
                    "balances": [], "error": null
                }
            ],
            "providerTotals": [], "recentRuns": []
        }"#;
        let overview: Value = serde_json::from_str(raw).unwrap();
        let map = project_sidebar_usage_map(Some(&overview), false, "", 1_700_000_000_000);
        let codex = map.get(&SidebarUsageProvider::Codex).unwrap();
        assert_eq!(codex.accounts.len(), 2);
        assert_eq!(codex.accounts[0].label, "Alex");
        assert_eq!(codex.accounts[1].label, "Work");
        // Primary entry is the first source.
        assert_eq!(codex.account_label.as_deref(), Some("Alex"));
    }

    #[::core::prelude::v1::test]
    fn selected_account_reading_tracks_failure_and_recovery() {
        let mut overview = json!({"subscriptions": [
            {"provider":"codex", "codexHome":"first", "accountLabel":"First", "state":"available", "windows":[{"label":"5h", "usedPercent":25}]},
            {"provider":"codex", "codexHome":"second", "accountLabel":"Second", "state":"available", "windows":[{"label":"5h", "usedPercent":55}]}
        ]});
        let read = |overview: &Value| {
            let map = project_sidebar_usage_map(Some(overview), false, "", 0);
            selected_ring(&map[&SidebarUsageProvider::Codex], Some("second"))
        };
        let selected = read(&overview);
        assert_eq!(selected.account_label.as_deref(), Some("Second"));
        assert_eq!(selected.active.unwrap().used_percent, Some(55.0));

        overview["subscriptions"][1]["state"] = json!("error");
        overview["subscriptions"][1]["windows"] = json!([]);
        let failed = read(&overview);
        assert_eq!(failed.status, SidebarUsageStatus::Error);
        assert!(failed.active.is_none());
        assert_eq!(failed.account_label.as_deref(), Some("Second"));

        overview["subscriptions"][1]["state"] = json!("available");
        overview["subscriptions"][1]["windows"] = json!([{"label":"5h", "usedPercent":0}]);
        let recovered = read(&overview);
        assert_eq!(recovered.status, SidebarUsageStatus::Ready);
        assert_eq!(recovered.active.unwrap().used_percent, Some(0.0));
        let map = project_sidebar_usage_map(Some(&overview), false, "", 0);
        let fallback = selected_ring(&map[&SidebarUsageProvider::Codex], Some("removed"));
        assert_eq!(fallback.account_label.as_deref(), Some("First"));
    }

    #[::core::prelude::v1::test]
    fn minimax_source_matches_by_name_when_provider_id_is_mminsimax() {
        // Source-of-truth mismatch where the backend writes the source
        // name with the mmx prefix but the provider id is `mmx`. Mirror
        // the Svelte provider filter fallback.
        let raw = r#"{
            "generatedAt": 1700000000000,
            "capturedSince": 1699999000000,
            "subscriptions": [
                {
                    "provider": "mmx", "hostId": "host-a", "source": "mmx-cli",
                    "state": "available", "planType": null, "fetchedAt": 1699999900000,
                    "staleAfter": 1700000500000,
                    "windows": [{ "key": "primary", "label": "Primary", "usedPercent": 18.0 }],
                    "balances": [], "error": null
                }
            ],
            "providerTotals": [], "recentRuns": []
        }"#;
        let overview: Value = serde_json::from_str(raw).unwrap();
        let map = project_sidebar_usage_map(Some(&overview), false, "", 1_700_000_000_000);
        let minimax = map.get(&SidebarUsageProvider::MiniMax).unwrap();
        assert_eq!(minimax.status, SidebarUsageStatus::Ready);
        assert!(minimax.active.is_some());
    }

    #[::core::prelude::v1::test]
    fn weekly_window_is_only_picked_when_active_present() {
        let raw = r#"{
            "generatedAt": 1700000000000,
            "capturedSince": 1699999000000,
            "subscriptions": [
                {
                    "provider": "codex", "hostId": "host-a", "source": "codex-cli",
                    "state": "available", "planType": null, "fetchedAt": 1699999900000,
                    "staleAfter": 1700000500000,
                    "windows": [{ "key": "weekly", "label": "Week", "usedPercent": 88.0 }],
                    "balances": [], "error": null
                }
            ],
            "providerTotals": [], "recentRuns": []
        }"#;
        let overview: Value = serde_json::from_str(raw).unwrap();
        let map = project_sidebar_usage_map(Some(&overview), false, "", 1_700_000_000_000);
        let codex = map.get(&SidebarUsageProvider::Codex).unwrap();
        // Plans that expose only a weekly window still get a usable ring.
        assert!(codex.active.is_some());
        assert!(codex.weekly.is_none());
        assert!(codex.shows_value());
    }

    #[::core::prelude::v1::test]
    fn merge_rings_preserves_cached_active_window() {
        let cached = SidebarUsageRing {
            provider: SidebarUsageProvider::Codex,
            status: SidebarUsageStatus::Ready,
            active: Some(SidebarUsageWindow {
                label: "5h".into(),
                used_percent: Some(42.0),
                unlimited: false,
                resets_at: Some(1_700_000_500_000),
                reset_label: None,
            }),
            weekly: None,
            message: None,
            updated_at: Some(1_699_999_900_000),
            account_label: Some("Alex".into()),
            accounts: Vec::new(),
        };
        // Render-side projection before the worker has caught up.
        let next = SidebarUsageRing {
            provider: SidebarUsageProvider::Codex,
            status: SidebarUsageStatus::Loading,
            active: None,
            weekly: None,
            message: None,
            updated_at: None,
            account_label: None,
            accounts: Vec::new(),
        };
        let merged = merge_rings(cached.clone(), next);
        assert_eq!(merged.status, SidebarUsageStatus::Ready);
        assert!(merged.active.is_some());
        assert_eq!(merged.account_label.as_deref(), Some("Alex"));
    }

    #[::core::prelude::v1::test]
    fn percent_text_renders_unknown_as_em_dash() {
        assert_eq!(percent_text(None, false), "—");
        assert_eq!(percent_text(Some(f64::NAN), false), "—");
        assert_eq!(percent_text(Some(42.4), false), "42%");
        assert_eq!(percent_text(Some(42.4), true), "∞");
    }

    #[::core::prelude::v1::test]
    fn compact_duration_formats_days_hours_minutes() {
        assert_eq!(compact_duration(0), "");
        assert_eq!(compact_duration(60), "1h");
        assert_eq!(compact_duration(1), "1m");
        assert_eq!(compact_duration(1_440 + 2 * 60 + 3), "1d 2h 3m");
    }

    #[::core::prelude::v1::test]
    fn reset_summary_emits_relative_text() {
        let window = SidebarUsageWindow {
            label: "5h".into(),
            used_percent: Some(20.0),
            unlimited: false,
            resets_at: Some(1_700_000_300_000),
            reset_label: None,
        };
        let now = 1_700_000_000_000;
        let summary = reset_summary(Some(&window), now);
        assert!(
            summary.contains("resets in"),
            "unexpected summary: {summary}"
        );
    }

    #[::core::prelude::v1::test]
    fn reset_summary_handles_overdue_and_unavailable() {
        let window = SidebarUsageWindow {
            label: "5h".into(),
            used_percent: Some(20.0),
            unlimited: false,
            resets_at: Some(1_699_999_000_000),
            reset_label: None,
        };
        let now = 1_700_000_000_000;
        let summary = reset_summary(Some(&window), now);
        assert!(summary.contains("overdue"));

        assert_eq!(reset_summary(None, now), "reset unavailable");
    }

    #[::core::prelude::v1::test]
    fn missing_and_unlimited_quotas_do_not_display_a_full_ring() {
        let unlimited = SidebarUsageWindow {
            label: "5h (Unlimited)".into(),
            used_percent: None,
            unlimited: true,
            resets_at: None,
            reset_label: None,
        };
        assert_eq!(remaining_percent(Some(&unlimited)), None);
        assert_eq!(remaining_percent(None), None);
        let mut unknown = unlimited;
        unknown.unlimited = false;
        assert_eq!(remaining_percent(Some(&unknown)), None);
        unknown.used_percent = Some(f64::NAN);
        assert_eq!(remaining_percent(Some(&unknown)), None);
    }

    #[::core::prelude::v1::test]
    fn both_quota_rings_drain_from_full_to_empty() {
        let renderer = gpui_kit::SvgRenderer::new(Arc::new(()));
        for (weekly, radius) in [(false, RING_OUTER_RADIUS), (true, RING_INNER_RADIUS)] {
            for (used, left) in [
                (-1., 100.), (0., 100.), (24.5, 76.), (50., 50.),
                (75., 25.), (100., 0.), (101., 0.),
            ] {
                let window = window_to_sidebar(&json!({"usedPercent":used}), weekly);
                let remaining = remaining_percent(Some(&window)).unwrap();
                assert_eq!(remaining.round(), left);
                let svg = ring_svg(remaining, weekly, false);
                let image = renderer.render_single_frame(&svg.bytes, 1.0).unwrap();
                let pixels = image.as_bytes(0).unwrap();
                let width = image.size(0).width.0 as usize;
                let center = width as f32 / 2.0;
                let radius = radius * width as f32 / RING_VIEWBOX;
                // Sample halfway through each percent clockwise from twelve.
                // The colored stroke is opaque and the empty track is faint.
                for i in 0..100 {
                    let angle = (i as f32 + 0.5) * std::f32::consts::TAU / 100.;
                    let x = (center + radius * angle.sin()) as usize;
                    let y = (center - radius * angle.cos()) as usize;
                    let alpha = pixels[4 * (y * width + x) + 3];
                    assert_eq!(alpha > 180, f64::from(i) < left, "weekly={weekly}, used={used}, sample={i}");
                }
            }
        }
    }

    #[::core::prelude::v1::test]
    fn usage_color_classifies_remaining_buckets() {
        let high = SidebarUsageWindow {
            label: "5h".into(),
            used_percent: Some(20.0),
            unlimited: false,
            resets_at: None,
            reset_label: None,
        };
        let medium = SidebarUsageWindow {
            label: "5h".into(),
            used_percent: Some(70.0),
            unlimited: false,
            resets_at: None,
            reset_label: None,
        };
        let critical = SidebarUsageWindow {
            label: "5h".into(),
            used_percent: Some(95.0),
            unlimited: false,
            resets_at: None,
            reset_label: None,
        };
        let c_high = usage_color(remaining_percent(Some(&high)).unwrap());
        let c_medium = usage_color(remaining_percent(Some(&medium)).unwrap());
        let c_critical = usage_color(remaining_percent(Some(&critical)).unwrap());
        // Remaining bucket: green > 40%, blended into green from 10-40%,
        // blended into red below 10%.
        assert_eq!(c_high, RGB_GREEN);
        assert_ne!(c_medium, RGB_GREEN);
        assert!(c_critical.0 >= c_medium.0 || c_critical.0 < RGB_RED.0 + 5);
    }

    #[::core::prelude::v1::test]
    fn state_label_distinguishes_ready_without_data() {
        let empty = SidebarUsageRing {
            provider: SidebarUsageProvider::Codex,
            status: SidebarUsageStatus::Ready,
            ..Default::default()
        };
        assert_eq!(state_label(&empty), "No allowance data");
        let loaded = SidebarUsageRing {
            provider: SidebarUsageProvider::Codex,
            status: SidebarUsageStatus::Ready,
            active: Some(SidebarUsageWindow {
                label: "5h".into(),
                used_percent: Some(20.0),
                unlimited: false,
                resets_at: None,
                reset_label: None,
            }),
            ..Default::default()
        };
        assert_eq!(state_label(&loaded), "Available");
    }

    #[::core::prelude::v1::test]
    fn from_id_round_trip_for_every_provider() {
        for provider in SidebarUsageProvider::ALL {
            assert_eq!(SidebarUsageProvider::from_id(provider.id()), Some(provider));
        }
    }

    #[::core::prelude::v1::test]
    fn every_sidebar_ring_uses_a_bundled_provider_icon() {
        for provider in SidebarUsageProvider::ALL {
            assert!(
                crate::branding::provider_for_ink(provider.id(), "", 0xffffff).is_some(),
                "missing bundled icon for {}",
                provider.id()
            );
        }
    }

    fn allowance(used: f64, stale_after: i64) -> Value {
        json!({"subscriptions":[{"provider":"codex","hostId":"local","source":"app",
            "state":"available","staleAfter":stale_after,
            "windows":[{"key":"primary","label":"5h","usedPercent":used}]}]})
    }

    #[::core::prelude::v1::test]
    fn projected_usage_rebuilds_only_for_new_inputs_or_staleness_changes() {
        let overview = allowance(10.0, 120_000);
        let mut usage = RetainedUsage::starting_at(60_000);
        let status = |usage: &RetainedUsage| usage.map[&SidebarUsageProvider::Codex].status;
        usage.ensure_projected(Some(&overview), false, "", 60_000);
        let first = usage.map.clone();
        let revision = usage.rings_revision;
        for now in [60_000, 61_000, 119_999, 120_000] {
            usage.ensure_projected(Some(&overview), false, "", now);
        }
        assert_eq!(usage.projections, 1);
        assert_eq!(usage.rings_revision, revision);
        assert!(Rc::ptr_eq(&first, &usage.map));
        assert_eq!(status(&usage), SidebarUsageStatus::Ready);

        usage.ensure_projected(Some(&overview), false, "", 120_001);
        assert_eq!(status(&usage), SidebarUsageStatus::Stale);
        assert_eq!(usage.projections, 2);
        assert_ne!(usage.rings_revision, revision);
        usage.ensure_projected(Some(&overview), false, "", 600_000);
        assert_eq!(usage.projections, 2);
        // A wall clock stepping backwards is honoured too.
        usage.ensure_projected(Some(&overview), false, "", 60_000);
        assert_eq!(status(&usage), SidebarUsageStatus::Ready);
        assert_eq!(usage.projections, 3);

        for (next, loading, error, expected) in [
            (Some(allowance(50.0, 120_000)), false, "", SidebarUsageStatus::Ready),
            (None, true, "", SidebarUsageStatus::Loading),
            (None, false, "offline", SidebarUsageStatus::Error),
        ] {
            let (revision, projections) = (usage.rings_revision, usage.projections);
            usage.invalidate();
            usage.ensure_projected(next.as_ref(), loading, error, 60_000);
            assert_eq!(status(&usage), expected);
            assert_eq!(usage.projections, projections + 1);
            assert_ne!(usage.rings_revision, revision);
        }
    }

    #[::core::prelude::v1::test]
    fn clock_ticks_do_not_repaint_unchanged_usage_rings() {
        let overview = allowance(10.0, 62_500);
        let mut usage = RetainedUsage::starting_at(60_000);
        usage.ensure_projected(Some(&overview), false, "", 60_000);
        let (clock, rings) = (usage.clock_revision, usage.rings_revision);

        assert!(!usage.tick(Some(&overview), false, "", 60_999));
        assert_eq!((usage.clock_revision, usage.rings_revision), (clock, rings));
        assert!(usage.tick(Some(&overview), false, "", 61_000));
        assert_eq!((usage.clock_revision, usage.rings_revision), (clock + 1, rings));
        assert!(!usage.tick(Some(&overview), false, "", 61_500));
        assert_eq!(usage.projections, 1);

        // Crossing the allowance deadline changes the rings as well.
        assert!(usage.tick(Some(&overview), false, "", 63_000));
        assert_eq!(usage.clock_revision, clock + 2);
        assert_eq!(usage.rings_revision, rings + 1);

        // Account selection repaints rings; palette repaints both.
        usage.bump_rings();
        assert_eq!((usage.clock_revision, usage.rings_revision), (clock + 2, rings + 2));
        usage.repaint();
        assert_eq!((usage.clock_revision, usage.rings_revision), (clock + 3, rings + 3));
        // A quota change is visible to the observer before the next render.
        usage.invalidate();
        assert_eq!(usage.rings_revision, rings + 4);
    }

    #[::core::prelude::v1::test]
    fn ring_image_cache_evicts_least_recently_used_and_returns_evicted_images() {
        let mut cache = RingImageCache::default();
        let key_a = ring_image_key(RingLayer::Outer, 10.0, RGB_GREEN, false);
        let key_b = ring_image_key(RingLayer::Outer, 20.0, RGB_GREEN, false);
        let key_c = ring_image_key(RingLayer::Outer, 30.0, RGB_GREEN, false);

        let (img_a, evicted) = cache.get_or_insert(key_a, 2, || {
            build_ring_svg(RingLayer::Outer, key_a.1, RGB_GREEN, false)
        });
        assert!(evicted.is_empty());
        let (img_b, evicted) = cache.get_or_insert(key_b, 2, || {
            build_ring_svg(RingLayer::Outer, key_b.1, RGB_GREEN, false)
        });
        assert!(evicted.is_empty());

        // Touch A so B becomes least recently used.
        let (img_a_hit, evicted) = cache.get_or_insert(key_a, 2, || panic!("expected cache hit"));
        assert!(evicted.is_empty());
        assert!(Arc::ptr_eq(&img_a, &img_a_hit));

        // Inserting C should evict B and return it for GPU/asset cleanup.
        let (_img_c, evicted) = cache.get_or_insert(key_c, 2, || {
            build_ring_svg(RingLayer::Outer, key_c.1, RGB_GREEN, false)
        });
        assert_eq!(evicted.len(), 1);
        assert!(Arc::ptr_eq(&evicted[0], &img_b));
        assert_eq!(cache.entries.len(), 2);
        assert!(cache.entries.contains_key(&key_a));
        assert!(cache.entries.contains_key(&key_c));
        assert!(!cache.entries.contains_key(&key_b));
    }

    #[::core::prelude::v1::test]
    fn widget_visibility_pauses_after_freshness_window_and_on_explicit_hide() {
        let t0 = Instant::now();
        let vis = WidgetVisibilityState::new_visible(t0);
        assert!(vis.clock_active(t0));
        assert!(vis.metrics_active(t0));
        assert!(vis.rings_active(t0));

        // Collapsed sidebar: header clock keeps rendering, metrics stop rendering.
        let t_clock = t0 + Duration::from_secs(5);
        vis.clock_rendered_at.set(Some(t_clock));
        let t_check = t0 + Duration::from_secs(6);
        assert!(vis.clock_active(t_check));
        assert!(vis.rings_active(t_check));
        assert!(!vis.metrics_active(t_check));

        // Parked workspace: nothing renders beyond freshness windows.
        let t_idle = t0 + Duration::from_secs(12);
        assert!(!vis.clock_active(t_idle));
        assert!(!vis.metrics_active(t_idle));
        assert!(vis.rings_active(t_idle));
        let t_rings_idle = t0 + Duration::from_secs(80);
        assert!(!vis.rings_active(t_rings_idle));

        // Explicit hide pauses all polling immediately without waiting.
        assert!(vis.set_explicit_visible(false, t0));
        assert!(!vis.clock_active(t0));
        assert!(!vis.metrics_active(t0));
        assert!(!vis.rings_active(t0));
        assert!(vis.set_explicit_visible(true, t0));
        assert!(vis.clock_active(t0));
        assert!(vis.metrics_active(t0));
    }

    #[::core::prelude::v1::test]
    fn shared_metrics_state_ingests_samples_and_bounds_history() {
        let mut state = SharedMetricsState::default();
        state.error = Some("transient".into());
        for i in 0..(METRICS_HISTORY + 5) {
            state.ingest_sample(json!({
                "sampledAt": (i as i64) * 2_000,
                "cpuTimeMs": (i as f64) * 100.0,
                "residentMemoryBytes": 256.0 * 1024.0 * 1024.0
            }));
        }
        assert!(state.error.is_none());
        assert!(state.metrics.is_some());
        assert!(state.cpu_percent.is_some());
        assert_eq!(state.history.len(), METRICS_HISTORY);
        assert_eq!(state.cpu_history.len(), SPARK_HISTORY);
        assert_eq!(state.memory_history.len(), SPARK_HISTORY);
        assert_eq!(state.seq, (METRICS_HISTORY + 5) as u64);
    }
}

#[cfg(test)]
mod startup_tests {
    use super::*;
    use ::core::prelude::v1::test;

    #[gpui_kit::test]
    fn restored_sidebar_defers_usage_until_authorized(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::AppContext as _;
        let visual = cx.add_empty_window();
        visual.update(|window, cx| {
            let widget = cx.new(|cx| SidebarUsageWidget::new(
                DesktopService::pending(), Rc::new(json!({})), None, window, cx,
            ));
            widget.update(cx, |widget, cx| {
                widget.tick_metrics(cx);
                widget.refresh_quota_force(cx);
                let poller = widget.poller.read(cx);
                assert_eq!(poller.usage_request_generation, 0);
                assert_eq!(poller.metrics_request_generation, 0);
                assert!(widget.shared_quota.last_refresh_ms.is_none());
            });
        });
    }
}
