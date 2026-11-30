//! Process-local admission limits for external MCP transports.
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const COOLDOWN: Duration = Duration::from_secs(300);
const MAX_FAILURES: u8 = 5;
const MAX_PEERS: usize = 1024;
#[derive(Default)]
struct State { failures: HashMap<String, (u8, Instant)>, active: HashMap<String, usize> }
#[derive(Default, Clone)]
pub(crate) struct Limits(Arc<Mutex<State>>);
pub(crate) struct ClientPermit { limits: Limits, client: String }
impl Limits {
    /// A fixed cooldown starts on the fifth invalid proof; failures expire after
    /// the same window. Keys must be network peer identities, never bearer tokens.
    pub(crate) fn is_blocked(&self, peer: &str, now: Instant) -> bool {
        let Ok(mut state) = self.0.lock() else { return true; };
        state.failures.retain(|_, (_, at)| now.saturating_duration_since(*at) < COOLDOWN);
        state.failures.get(peer).map_or(state.failures.len() >= MAX_PEERS, |(count, _)| *count >= MAX_FAILURES)
    }
    pub(crate) fn record_failure(&self, peer: &str, now: Instant) {
        let Ok(mut state) = self.0.lock() else { return; };
        state.failures.retain(|_, (_, at)| now.saturating_duration_since(*at) < COOLDOWN);
        if !state.failures.contains_key(peer) && state.failures.len() >= MAX_PEERS { return; }
        let entry = state.failures.entry(peer.to_owned()).or_insert((0, now));
        if entry.0 < MAX_FAILURES { entry.0 += 1; entry.1 = now; }
    }
    pub(crate) fn admit(&self, client: &str, max_tasks: u32) -> Option<ClientPermit> {
        if client.is_empty() { return None; }
        let cap = max_tasks.saturating_mul(2).clamp(1, 16) as usize;
        let mut state = self.0.lock().ok()?;
        let current = state.active.entry(client.to_owned()).or_default();
        if *current >= cap { return None; }
        *current += 1;
        Some(ClientPermit { limits: self.clone(), client: client.to_owned() })
    }
}
impl Drop for ClientPermit {
    fn drop(&mut self) {
        if let Ok(mut state) = self.limits.0.lock() {
            if let Some(count) = state.active.get_mut(&self.client) {
                *count = count.saturating_sub(1);
                if *count == 0 { state.active.remove(&self.client); }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cooldown_and_per_client_limits_are_independent() {
        let gate = Limits::default();
        let now = Instant::now();
        for _ in 0..4 { gate.record_failure("peer", now); assert!(!gate.is_blocked("peer", now)); }
        gate.record_failure("peer", now);
        assert!(gate.is_blocked("peer", now));
        assert!(!gate.is_blocked("peer", now + COOLDOWN));
        let a = gate.admit("one", 1).unwrap();
        let b = gate.admit("one", 1).unwrap();
        assert!(gate.admit("one", 1).is_none());
        assert!(gate.admit("two", 1).is_some());
        drop(a); drop(b);
        assert!(gate.admit("one", 1).is_some());
    }
}
