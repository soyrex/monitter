//! Presentation-only reveal state. Source messages remain authoritative.
use std::collections::{HashMap, HashSet};
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

#[derive(Clone, Copy)]
pub struct RevealMessage<'a> {
    pub id: &'a str,
    pub text: &'a str,
    pub is_streaming: bool,
    pub is_interrupted: bool,
}

#[derive(Default)]
pub struct RevealState {
    messages: HashMap<String, MessageReveal>,
}

struct MessageReveal {
    // One current snapshot per live message; no chunk/history accumulation.
    source: String,
    ends: Vec<usize>,
    visible: usize,
    streaming: bool,
}

impl MessageReveal {
    fn new(message: RevealMessage<'_>, fully_visible: bool) -> Self {
        Self {
            source: message.text.to_owned(),
            ends: grapheme_ends(message.text),
            visible: if fully_visible { message.text.len() } else { 0 },
            streaming: message.is_streaming && !message.is_interrupted,
        }
    }
    fn append(&mut self, suffix: &str) {
        // Only the old final cluster can change: appending moves the break
        // at end-of-text, not an interior break. Give the cursor the full
        // string for lookbehind (regional indicators, ZWJ, Indic clusters).
        self.ends.pop();
        let boundary = self.ends.last().copied().unwrap_or(0);
        self.source.push_str(suffix);
        let mut cursor = GraphemeCursor::new(boundary, self.source.len(), true);
        while let Some(end) = cursor.next_boundary(&self.source, 0).expect("full grapheme input") {
            self.ends.push(end);
        }
        // A combining mark can extend the last visible cluster. Snap to the
        // new end instead of leaving a torn cluster on screen until the tick.
        if self.visible > boundary {
            self.visible = self.ends[self.ends.partition_point(|end| *end < self.visible)];
        }
    }
    fn pending(&self) -> bool {
        self.visible < self.source.len()
    }
}

fn grapheme_ends(text: &str) -> Vec<usize> {
    text.grapheme_indices(true)
        .map(|(start, g)| start + g.len())
        .collect()
}

impl RevealState {
    /// Seed the current snapshot fully visible when mounting or enabling the effect.
    /// Existing streaming history is also visible; only subsequent appends animate.
    pub fn seed<'a>(&mut self, messages: impl IntoIterator<Item = RevealMessage<'a>>) {
        self.messages.clear();
        for message in messages {
            self.messages
                .insert(message.id.to_owned(), MessageReveal::new(message, true));
        }
    }

    /// Reconcile an authoritative snapshot and prune messages no longer present.
    pub fn sync<'a>(&mut self, messages: impl IntoIterator<Item = RevealMessage<'a>>) {
        let mut present = HashSet::new();
        for message in messages {
            present.insert(message.id.to_owned());
            let Some(state) = self.messages.get_mut(message.id) else {
                self.messages.insert(
                    message.id.to_owned(),
                    MessageReveal::new(message, !message.is_streaming || message.is_interrupted),
                );
                continue;
            };
            if state.source != message.text {
                if let Some(suffix) = message.text.strip_prefix(&state.source)
                    .filter(|_| !message.is_interrupted)
                {
                    state.append(suffix);
                } else {
                    *state = MessageReveal::new(message, true);
                }
            }
            if message.is_interrupted {
                state.visible = message.text.len();
            }
            state.streaming = message.is_streaming && !message.is_interrupted;
        }
        self.messages.retain(|id, _| present.contains(id));
    }

    /// Advance exactly one extended Unicode grapheme per pending message.
    /// Returns whether any visible prefix changed.
    pub fn tick(&mut self) -> bool {
        self.advance(1)
    }

    /// Advance a frame's budget without splitting any Unicode grapheme.
    pub fn advance(&mut self, characters: usize) -> bool {
        if characters == 0 {
            return false;
        }
        let mut changed = false;
        for state in self.messages.values_mut() {
            if state.pending() {
                let next = state.ends.partition_point(|end| *end <= state.visible);
                let end = next.saturating_add(characters).min(state.ends.len()) - 1;
                state.visible = state.ends[end];
                changed = true;
            }
        }
        changed
    }

    /// UTF-8 prefix length for a known message. Unknown IDs render their full source.
    pub fn visible_bytes(&self, id: &str) -> Option<usize> {
        self.messages.get(id).map(|state| state.visible)
    }

    /// Keep the streaming presentation until both generation and reveal have ended.
    pub fn cursor_visible(&self, id: &str) -> bool {
        self.messages
            .get(id)
            .is_some_and(|state| state.streaming || state.pending())
    }

    pub fn is_pending(&self, id: &str) -> bool {
        self.messages.get(id).is_some_and(MessageReveal::pending)
    }

    /// Schedule ticks only while there are unrevealed graphemes.
    pub fn has_pending(&self) -> bool {
        self.messages.values().any(MessageReveal::pending)
    }

    /// Includes streaming messages waiting for their next source chunk.
    pub fn is_active(&self) -> bool {
        self.messages
            .values()
            .any(|state| state.streaming || state.pending())
    }

    /// Disable/hide: discard all presentation state. Unknown IDs then render fully.
    /// Call `seed` with the current snapshot before enabling/showing again.
    pub fn flush(&mut self) {
        self.messages.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn message(text: &str, streaming: bool) -> RevealMessage<'_> {
        RevealMessage {
            id: "m",
            text,
            is_streaming: streaming,
            is_interrupted: false,
        }
    }
    #[test]
    fn unicode_ticks_are_graphemes() {
        let mut state = RevealState::default();
        state.sync([message("e\u{301}👩‍💻🇦🇺!", true)]);
        for prefix in ["e\u{301}", "e\u{301}👩‍💻", "e\u{301}👩‍💻🇦🇺", "e\u{301}👩‍💻🇦🇺!"]
        {
            assert!(state.tick());
            assert_eq!(state.visible_bytes("m"), Some(prefix.len()));
        }
        assert!(!state.tick());
    }
    #[test]
    fn frame_budget_reveals_fast_without_splitting_unicode_or_overshooting() {
        let mut state = RevealState::default();
        state.sync([message("e\u{301}👩‍💻🇦🇺!", true)]);
        assert!(!state.advance(0));
        assert!(state.advance(3));
        assert_eq!(state.visible_bytes("m"), Some("e\u{301}👩‍💻🇦🇺".len()));
        assert!(state.advance(usize::MAX));
        assert_eq!(state.visible_bytes("m"), Some("e\u{301}👩‍💻🇦🇺!".len()));
        assert!(!state.has_pending());
        state.flush();
        let burst = "x".repeat(1800);
        state.sync([message(&burst, true)]);
        for _ in 0..60 { state.advance(30); }
        assert_eq!(state.visible_bytes("m"), Some(1800));
    }
    #[test]
    fn append_and_completion_drain() {
        let mut state = RevealState::default();
        state.sync([message("ab", true)]);
        state.tick();
        state.sync([message("abcd", false)]);
        assert_eq!(state.visible_bytes("m"), Some(1));
        assert!(state.cursor_visible("m"));
        for _ in 0..3 {
            state.tick();
        }
        assert!(!state.cursor_visible("m"));
        assert!(!state.has_pending());
    }
    #[test]
    fn seed_history_and_new_completed_messages_do_not_replay() {
        let mut state = RevealState::default();
        state.seed([message("history", true)]);
        assert_eq!(state.visible_bytes("m"), Some(7));
        assert!(!state.has_pending());
        state.sync([message("history!", true)]);
        assert_eq!(state.visible_bytes("m"), Some(7));
        state.tick();
        state.flush();
        state.sync([message("complete", false)]);
        assert_eq!(state.visible_bytes("m"), Some(8));
    }
    #[test]
    fn interruption_and_rewrite_flush() {
        let mut state = RevealState::default();
        state.sync([message("abc", true)]);
        state.sync([message("xyz", true)]);
        assert_eq!(state.visible_bytes("m"), Some(3));
        let mut interrupted = message("xyz more", true);
        interrupted.is_interrupted = true;
        state.sync([interrupted]);
        assert_eq!(state.visible_bytes("m"), Some(8));
        assert!(!state.is_active());
    }
    #[test]
    fn prune_and_flush_clear_activity() {
        let mut state = RevealState::default();
        state.sync([message("abc", true)]);
        state.sync([]);
        assert_eq!(state.visible_bytes("m"), None);
        assert!(!state.is_active());
        state.sync([message("abc", true)]);
        state.flush();
        assert_eq!(state.visible_bytes("m"), None);
        assert!(!state.has_pending());
    }
    #[test]
    fn append_boundaries_match_full_segmentation_at_every_utf8_split() {
        let examples = [
            "plain ASCII and a final character",
            "CRLF\r\nwith\nseveral\rbreaks",
            "e\u{301}👩‍💻🇦🇺🇨🇦🇯🇵!",
            "👨‍👩‍👧‍👦👩🏿‍🚀1\u{fe0f}\u{20e3}",
            "한글क्षिक्‍ष\u{0600}ab",
        ];
        for text in examples {
            let splits: Vec<_> = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect();
            for (i, &before) in splits.iter().enumerate() {
                for &after in &splits[i + 1..] {
                    let old_ends = grapheme_ends(&text[..before]);
                    let next_ends = grapheme_ends(&text[..after]);
                    for old_visible in std::iter::once(0).chain(old_ends.iter().copied()) {
                        let mut state = RevealState::default();
                        state.sync([message(&text[..before], true)]);
                        state.messages.get_mut("m").unwrap().visible = old_visible;
                        state.sync([message(&text[..after], true)]);
                        let expected = if old_visible == 0 { 0 } else {
                            *next_ends.iter().find(|end| **end >= old_visible).unwrap()
                        };
                        assert_eq!(state.visible_bytes("m"), Some(expected), "{text:?} {before}..{after}");
                        assert_eq!(state.messages["m"].ends, next_ends, "{text:?} {before}..{after}");
                    }
                }
            }
        }
    }

    #[test]
    fn repeated_small_chunks_preserve_boundaries_across_buffer_growth() {
        let source = "e\u{301} 👩🏿‍🚀 🇫🇮🇸🇪क्‍ष\r\n".repeat(128);
        let mut state = RevealState::default();
        for (i, (offset, ch)) in source.char_indices().enumerate() {
            state.sync([message(&source[..offset + ch.len_utf8()], true)]);
            if i % 4 == 0 { state.advance(2); }
            let current = &state.messages["m"];
            assert!(current.visible == 0 || current.ends.contains(&current.visible));
            if i % 29 == 0 { assert_eq!(current.ends, grapheme_ends(&current.source)); }
        }
        assert_eq!(state.messages["m"].ends, grapheme_ends(&source));
        state.advance(usize::MAX);
        assert_eq!(state.visible_bytes("m"), Some(source.len()));
    }

    #[test]
    fn appended_combining_mark_keeps_visible_prefix_valid() {
        let mut state = RevealState::default();
        state.sync([message("e", true)]);
        state.tick();
        state.sync([message("e\u{301}!", true)]);
        assert_eq!(state.visible_bytes("m"), Some("e\u{301}".len()));
        state.tick();
        assert_eq!(state.visible_bytes("m"), Some("e\u{301}!".len()));
    }
}

#[cfg(test)]
mod performance_benchmark {
    use super::*;
    use std::{hint::black_box, time::Instant};

    #[test]
    #[ignore = "manual streaming ingest CPU timing"]
    fn stream_chunk_cpu_benchmark() {
        let prefix = "Mixed prose e\u{301} and emoji 👩‍💻 🇦🇺.\n";
        let chunk = "Streaming more text 👋🏾. ";
        // Measure synchronization of each new chunk; intentionally exclude
        // reveal pacing, GPUI layout, frame submission, and source construction.
        for history in [1_000, 10_000] {
            let initial: String = prefix.graphemes(true).cycle().take(history).collect();
            for panes in [1, 4] {
                let mut timings = Vec::new();
                let mut advances = 0;
                for _ in 0..5 {
                    let mut replies = vec![initial.clone(); panes];
                    let mut states: Vec<_> = replies.iter().map(|text| {
                        let mut state = RevealState::default();
                        state.seed([RevealMessage { id: "body", text, is_streaming: true, is_interrupted: false }]);
                        state
                    }).collect();
                    for i in 0..110 {
                        for text in &mut replies { text.push_str(chunk); }
                        let started = Instant::now();
                        for (state, text) in states.iter_mut().zip(&replies) {
                            state.sync([RevealMessage { id: "body", text, is_streaming: true, is_interrupted: false }]);
                        }
                        let elapsed = started.elapsed().as_nanos();
                        if i >= 10 { timings.push(elapsed); }
                        for _ in 0..3 {
                            for state in &mut states { advances += usize::from(state.advance(9)); }
                        }
                        black_box(&states);
                    }
                }
                timings.sort_unstable();
                println!("history={history} panes={panes} samples={} p50_us={:.2} p95_us={:.2} reveal_advances={advances}",
                    timings.len(), timings[249] as f64 / 1000., timings[474] as f64 / 1000.);
            }
        }
    }
}
