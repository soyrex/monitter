//! Keep the live diagnostic window and release older transcript bodies.
//! SQLite owns cold bodies; paging/fork/detail reads materialize them on demand.
use crate::history::{HistoryChange, HistoryDelta};
use crate::model::Snapshot;
use std::collections::HashSet;
use std::sync::Arc;

pub(crate) const HOT_MESSAGES: usize = 64;
pub(crate) const HOT_EVENTS: usize = 128;
// ui_sync::compact_events searches the latest 512 positions per task.
// Amortize rebuilding the persistent indexes across a batch of appends.
pub(crate) const EVENT_WINDOW: usize = 512;
const PRUNE_BATCH: usize = 128;
const MAX_HOT_DETAIL_BYTES: usize = 128 * 1024;

/// Retain control records such as mutable decisions, restart errors, progress
/// and idempotency receipts even when the diagnostic window moves past them.
pub(crate) fn pageable(event: &crate::model::RunEvent) -> bool {
    matches!(
        event.kind.as_str(),
        "tool" | "codexObservation" | "log" | "output" | "reasoning" | "usage" | "subagent"
    )
}

pub(crate) fn evict(snapshot: &mut Snapshot) {
    evict_scopes(snapshot, None);
}

/// Normal commits only need to revisit tasks whose event tail changed.
/// Structural edits and startup still check all scopes.
pub(crate) fn evict_after(snapshot: &mut Snapshot, before: &Snapshot) {
    let HistoryDelta::Incremental { changes, .. } = snapshot.events.delta_since(&before.events)
    else {
        return evict(snapshot);
    };
    let mut scopes = HashSet::new();
    for change in changes {
        match change {
            HistoryChange::Append { index } | HistoryChange::Update { index } => {
                if let Some(event) = snapshot.events.get(index) {
                    scopes.insert(event.task_id.clone());
                }
            }
            HistoryChange::TruncateFrom { .. } => return evict(snapshot),
        }
    }
    evict_scopes(snapshot, Some(scopes));
}

fn evict_scopes(snapshot: &mut Snapshot, changed: Option<HashSet<String>>) {
    for scope in snapshot.messages.scope_ids() {
        let indices = snapshot.messages.scope_indices(&scope);
        for index in indices.iter().rev().skip(HOT_MESSAGES).copied() {
            let message = &snapshot.messages[index];
            if snapshot.messages.payload_is_cold(&message.id) {
                break;
            }
            // System context boundaries and streaming recovery remain readable.
            if !matches!(message.role.as_str(), "user" | "assistant")
                || message.stream_status.as_deref() == Some("streaming")
            {
                continue;
            }
            let mut shell = message.clone();
            shell.text.clear();
            snapshot.messages.evict_payload(index, shell);
        }
    }
    for channel in &mut snapshot.channels {
        for index in (0..channel.messages.len().saturating_sub(HOT_MESSAGES)).rev() {
            let message = &channel.messages[index];
            if channel.messages.payload_is_cold(&message.id) {
                break;
            }
            let mut shell = message.clone();
            shell.text.clear();
            channel.messages.evict_payload(index, shell);
        }
    }
    let mut discard = HashSet::new();
    let scopes = changed.unwrap_or_else(|| snapshot.events.scope_ids().into_iter().collect());
    for scope in scopes {
        let indices = snapshot.events.scope_indices(&scope);
        if indices.len() >= EVENT_WINDOW + PRUNE_BATCH {
            let older = || {
                indices
                    .iter()
                    .rev()
                    .skip(EVENT_WINDOW)
                    .copied()
                    .filter(|&i| pageable(&snapshot.events[i]))
            };
            if older().take(PRUNE_BATCH).count() == PRUNE_BATCH {
                discard.extend(older().map(|i| snapshot.events[i].id.clone()));
            }
        }
        // A single provider response may contain megabytes of diagnostic
        // text. Page those bodies immediately, even inside the hot tail.
        for &index in indices.iter().rev().take(HOT_EVENTS) {
            let event = &snapshot.events[index];
            if event.detail.len() > MAX_HOT_DETAIL_BYTES
                && pageable(event)
                && !snapshot.events.payload_is_cold(&event.id)
            {
                let shell = crate::lan_sync::compact_event(event);
                snapshot.events.evict_payload(index, Arc::new(shell));
            }
        }
        for index in indices.iter().rev().skip(HOT_EVENTS).copied() {
            let event = &snapshot.events[index];
            if snapshot.events.payload_is_cold(&event.id) {
                // A large payload may already have been compacted out of order.
                // Keep scanning through the possible gap at the hot boundary.
                continue;
            }
            // Mutable advisory receipts are small and must remain parseable.
            if event.kind == "jevDecision" {
                continue;
            }

            // Retain the bounded summary used by the live UI; the full body
            // remains exclusively in SQLite.
            let shell = crate::lan_sync::compact_event(event);
            snapshot.events.evict_payload(index, Arc::new(shell));
        }
    }
    if !discard.is_empty() {
        snapshot.events.retain(|row| !discard.contains(&row.id));
        snapshot.events.has_omitted_rows = true;
    }
}
