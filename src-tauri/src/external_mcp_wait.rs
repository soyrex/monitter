//! Notification-driven external MCP wait registry. The caller owns scoped state
//! inspection and grant revalidation; no service lock is held while sleeping.
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex,
    },
    time::{Duration, Instant},
};

#[derive(Default)]
struct State {
    generation: u64,
    waits: HashMap<(String, String), Arc<AtomicBool>>,
    early_cancellations: HashMap<(String, String), Instant>,
    saturation_until: Option<Instant>,
}
#[derive(Default)]
pub(crate) struct WaitRegistry {
    state: Mutex<State>,
    changed: Condvar,
}
struct Registration<'a> {
    registry: &'a WaitRegistry,
    key: (String, String),
    cancelled: Arc<AtomicBool>,
}
impl Drop for Registration<'_> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.registry.state.lock() {
            state.waits.remove(&self.key);
            #[cfg(test)]
            self.registry.changed.notify_all();
        }
    }
}
impl WaitRegistry {
    #[cfg(test)]
    pub(crate) fn wait_until_registered(&self, client: &str, request: &str) -> bool {
        let key = (client.to_owned(), request.to_owned());
        let state = self.state.lock().unwrap();
        let (state, _) = self
            .changed
            .wait_timeout_while(state, Duration::from_secs(2), |state| {
                !state.waits.contains_key(&key)
            })
            .unwrap();
        state.waits.contains_key(&key)
    }
    #[cfg(test)]
    pub(crate) fn wait_until_removed(&self, client: &str, request: &str) -> bool {
        let key = (client.to_owned(), request.to_owned());
        let state = self.state.lock().unwrap();
        let (state, _) = self
            .changed
            .wait_timeout_while(state, Duration::from_secs(2), |state| {
                state.waits.contains_key(&key)
            })
            .unwrap();
        !state.waits.contains_key(&key)
    }
    pub(crate) fn notify(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.generation = state.generation.wrapping_add(1);
            self.changed.notify_all();
        }
    }
    pub(crate) fn cancel_all(&self) {
        if let Ok(mut state) = self.state.lock() {
            for cancelled in state.waits.values() {
                cancelled.store(true, Ordering::Release);
            }
            state.generation = state.generation.wrapping_add(1);
            self.changed.notify_all();
        }
    }
    pub(crate) fn cancel(&self, client: &str, request: &str) {
        if let Ok(mut state) = self.state.lock() {
            let key = (client.to_owned(), request.to_owned());
            if let Some(cancelled) = state.waits.get(&key) {
                cancelled.store(true, Ordering::Release);
            } else {
                let now = Instant::now();
                state
                    .early_cancellations
                    .retain(|_, at| now.saturating_duration_since(*at) < Duration::from_secs(60));
                if !state.early_cancellations.contains_key(&key)
                    && state.early_cancellations.len() >= 2048
                {
                    // Do not silently drop a cancellation. New waits fail closed
                    // until the bounded early-cancellation window expires.
                    state.saturation_until = Some(now + Duration::from_secs(60));
                } else {
                    state.early_cancellations.insert(key, now);
                }
            }
            state.generation = state.generation.wrapping_add(1);
            self.changed.notify_all();
        }
    }
    pub(crate) fn wait<F>(
        &self,
        client: &str,
        request: &str,
        timeout: Duration,
        inspect: F,
    ) -> Result<Option<Value>, String>
    where
        F: Fn() -> Result<Option<Value>, String>,
    {
        self.wait_with_cancel(
            client,
            request,
            timeout,
            Arc::new(AtomicBool::new(false)),
            inspect,
        )
    }
    pub(crate) fn wait_with_cancel<F>(
        &self,
        client: &str,
        request: &str,
        timeout: Duration,
        cancelled: Arc<AtomicBool>,
        inspect: F,
    ) -> Result<Option<Value>, String>
    where
        F: Fn() -> Result<Option<Value>, String>,
    {
        if client.is_empty() || request.is_empty() || request.len() > 130 {
            return Err("Invalid wait identifier".into());
        }
        let key = (client.to_owned(), request.to_owned());
        {
            let mut state = self.state.lock().map_err(|_| "Wait state unavailable")?;
            if state.waits.contains_key(&key) {
                return Err("Wait already active".into());
            }
            let now = Instant::now();
            state
                .early_cancellations
                .retain(|_, at| now.saturating_duration_since(*at) < Duration::from_secs(60));
            if state.early_cancellations.remove(&key).is_some() {
                cancelled.store(true, Ordering::Release);
            } else if state.saturation_until.is_some_and(|until| until > now) {
                return Err("Wait registration temporarily unavailable".into());
            }
            if state.saturation_until.is_some_and(|until| until <= now) {
                state.saturation_until = None;
            }
            state.waits.insert(key.clone(), cancelled.clone());
            #[cfg(test)]
            self.changed.notify_all();
        }
        let registration = Registration {
            registry: self,
            key,
            cancelled,
        };
        let deadline = Instant::now() + timeout;
        loop {
            let generation = self
                .state
                .lock()
                .map_err(|_| "Wait state unavailable")?
                .generation;
            if registration.cancelled.load(Ordering::Acquire) {
                return Err("Wait cancelled".into());
            }
            if let Some(value) = inspect()? {
                if registration.cancelled.load(Ordering::Acquire) {
                    return Err("Wait cancelled".into());
                }
                return Ok(Some(value));
            }
            let remaining = match deadline.checked_duration_since(Instant::now()) {
                Some(v) if !v.is_zero() => v,
                _ => return Ok(None),
            };
            let state = self.state.lock().map_err(|_| "Wait state unavailable")?;
            if state.generation != generation {
                continue;
            }
            let _ = self
                .changed
                .wait_timeout(state, remaining)
                .map_err(|_| "Wait state unavailable")?;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_before_registration_is_not_lost() {
        let registry = WaitRegistry::default();
        registry.cancel("client", "request");
        let result = registry.wait("client", "request", Duration::from_secs(1), || {
            panic!("cancelled wait must not inspect")
        });
        assert_eq!(result.unwrap_err(), "Wait cancelled");
    }
    #[test]
    fn saturated_cancellation_tracking_fails_closed() {
        let registry = WaitRegistry::default();
        for n in 0..2049 {
            registry.cancel("client", &format!("id-{n}"));
        }
        let result = registry.wait("client", "id-2048", Duration::from_secs(1), || {
            panic!("untracked cancellation must not proceed")
        });
        assert_eq!(
            result.unwrap_err(),
            "Wait registration temporarily unavailable"
        );
    }
    #[test]
    fn waits_wake_for_change_and_cancel_without_polling() {
        let registry = Arc::new(WaitRegistry::default());
        let ready = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let (r, flag) = (registry.clone(), ready.clone());
        let worker = std::thread::spawn(move || {
            r.wait("client", "request", Duration::from_secs(5), || {
                let _ = tx.send(());
                Ok(flag
                    .load(Ordering::Acquire)
                    .then(|| serde_json::json!({"done":true})))
            })
        });
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        ready.store(true, Ordering::Release);
        registry.notify();
        assert_eq!(worker.join().unwrap().unwrap().unwrap()["done"], true);
        let (tx, rx) = std::sync::mpsc::channel();
        let r = registry.clone();
        let worker = std::thread::spawn(move || {
            r.wait("client", "cancel", Duration::from_secs(5), || {
                let _ = tx.send(());
                Ok(None)
            })
        });
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        registry.cancel("client", "cancel");
        assert_eq!(worker.join().unwrap().unwrap_err(), "Wait cancelled");
    }
}
