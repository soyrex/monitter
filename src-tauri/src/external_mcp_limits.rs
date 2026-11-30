//! Process-local per-client connection admission. Authentication throttling is
//! owned by `ExternalMcpAuthThrottle` in the grant store.
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Default, Clone)]
pub(crate) struct Limits(Arc<Mutex<HashMap<String, usize>>>);
pub(crate) struct ClientPermit {
    limits: Limits,
    client: String,
}
impl Limits {
    pub(crate) fn admit(&self, client: &str, max_tasks: u32) -> Option<ClientPermit> {
        if client.is_empty() {
            return None;
        }
        let cap = max_tasks.saturating_mul(2).clamp(1, 16) as usize;
        let mut state = self.0.lock().ok()?;
        let current = state.entry(client.to_owned()).or_default();
        if *current >= cap {
            return None;
        }
        *current += 1;
        Some(ClientPermit {
            limits: self.clone(),
            client: client.to_owned(),
        })
    }
}
impl Drop for ClientPermit {
    fn drop(&mut self) {
        if let Ok(mut state) = self.limits.0.lock() {
            if let Some(count) = state.get_mut(&self.client) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    state.remove(&self.client);
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn client_limits_are_independent_and_permits_release() {
        let gate = Limits::default();
        let a = gate.admit("one", 1).unwrap();
        let b = gate.admit("one", 1).unwrap();
        assert!(gate.admit("one", 1).is_none());
        assert!(gate.admit("two", 1).is_some());
        drop(a);
        drop(b);
        assert!(gate.admit("one", 1).is_some());
    }
}
