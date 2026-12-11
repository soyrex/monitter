//! Ephemeral native pane presence, never part of a transcript or journal revision.
use crate::Service;
use std::{collections::BTreeMap, sync::{Arc, Mutex}, time::{Duration, Instant}};

const PULSE: Duration = Duration::from_secs(6);
const MAX_ENTRIES: usize = 512;
type Key = (String, String); // task and display name; duplicate names share a watch count
#[derive(Default)]
struct Entry { watches: usize, pulse: Option<(Instant, &'static str)> }
#[derive(Default)]
struct State { entries: BTreeMap<Key, Entry>, sweeping: bool }
#[derive(Default)]
pub(crate) struct Presence(Mutex<State>);
fn key(task: &str, name: &str) -> Key {
    let name: String = name.chars().filter(|c| !c.is_control()).take(120).collect();
    (task.into(), if name.trim().is_empty() { "Agent".into() } else { name.trim().to_owned() })
}
impl State {
    fn entry(&mut self, key: &Key) -> Option<&mut Entry> {
        if self.entries.len() >= MAX_ENTRIES && !self.entries.contains_key(key) { return None; }
        Some(self.entries.entry(key.clone()).or_default())
    }
    fn expire(&mut self, now: Instant) -> (bool, Option<Instant>) {
        let mut changed = false;
        let mut next = None;
        self.entries.retain(|_, entry| {
            if let Some((deadline, _)) = entry.pulse {
                if deadline <= now { entry.pulse = None; changed = true; }
                else { next = Some(next.map_or(deadline, |n: Instant| n.min(deadline))); }
            }
            entry.watches != 0 || entry.pulse.is_some()
        });
        (changed, next)
    }
}
impl Presence {
    #[cfg(test)]
    pub(crate) fn labels(&self) -> BTreeMap<String,String> { self.labels_with_turns(&BTreeMap::new()) }
    fn labels_with_turns(&self, turns: &BTreeMap<String, std::collections::BTreeSet<String>>) -> BTreeMap<String,String> {
        let Ok(state) = self.0.lock() else { return BTreeMap::new() };
        let mut tasks: BTreeMap<String,Vec<String>> = BTreeMap::new();
        for (task, senders) in turns {
            for name in senders {
                tasks.entry(task.clone()).or_default().push(format!("Agent: {} — turn running",key(task,name).1));
            }
        }
        for ((task,name), entry) in &state.entries {
            if turns.get(task).is_some_and(|senders| senders.contains(name)) { continue; }
            let pulse = entry.pulse.filter(|(deadline,_)| *deadline > Instant::now()).map(|(_,label)| label);
            let activity = match (entry.watches > 0, pulse) {
                (true,Some("sent a message")) => "watching · sent a message",
                (true,_) => "watching", (false,Some(label)) => label, _ => continue,
            };
            tasks.entry(task.clone()).or_default().push(format!("Agent: {name} — {activity}"));
        }
        tasks.into_iter().map(|(task, mut names)| {
            let extra = names.len().saturating_sub(3); names.truncate(3);
            if extra > 0 { names.push(format!("+{extra} more")); }
            (task,names.join("\n"))
        }).collect()
    }
}
pub(crate) struct Watch<'a> { service: &'a Service, key: Key }
impl Drop for Watch<'_> {
    fn drop(&mut self) {
        let Ok(mut state) = self.service.mcp_presence.0.lock() else { return };
        if let Some(entry) = state.entries.get_mut(&self.key) {
            entry.watches -= 1;
            if entry.watches != 0 { return; }
            if entry.pulse.is_none() { state.entries.remove(&self.key); }
        }
        drop(state); self.service.notify_native_subscribers();
    }
}
impl Service {
    pub(crate) fn mcp_pane_labels(&self) -> Result<BTreeMap<String,String>,String> {
        let data = self.committed_data()?;
        Ok(self.mcp_presence.labels_with_turns(&data.mcp_turn_senders))
    }
    pub(crate) fn mcp_watch(&self, task: &str, name: &str) -> Option<Watch<'_>> {
        let key = key(task,name);
        let mut state = self.mcp_presence.0.lock().ok()?;
        let entry = state.entry(&key)?; entry.watches += 1;
        let first = entry.watches == 1; drop(state);
        if first { self.notify_native_subscribers(); }
        Some(Watch { service: self, key })
    }
    pub(crate) fn mcp_pulse(self: &Arc<Self>, task: &str, name: &str, sent: bool) {
        let Ok(mut state) = self.mcp_presence.0.lock() else { return };
        let Some(entry) = state.entry(&key(task,name)) else { return };
        let now = Instant::now();
        let label = if sent { "sent a message" } else { "recently read this chat" };
        // A follow-up status poll must not immediately replace a send badge.
        if !sent && entry.pulse.is_some_and(|(d,l)| d > now && l == "sent a message") { return; }
        let changed = !entry.pulse.is_some_and(|(d,l)| d > now && l == label);
        entry.pulse = Some((now + PULSE,label));
        let start = !state.sweeping; state.sweeping = true; drop(state);
        if changed { self.notify_native_subscribers(); }
        if !start { return; }
        // One expiry worker for all panes, only while short-lived pulses exist.
        let weak = Arc::downgrade(self);
        std::thread::spawn(move || loop {
            let Some(service) = weak.upgrade() else { return };
            let Ok(mut state) = service.mcp_presence.0.lock() else { return };
            let (changed, next) = state.expire(Instant::now());
            if next.is_none() { state.sweeping = false; }
            drop(state);
            if changed { service.notify_native_subscribers(); }
            drop(service);
            let Some(next) = next else { return };
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        });
    }
}
