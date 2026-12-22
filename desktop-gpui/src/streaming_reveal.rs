//! Presentation-only reveal state. Source messages remain authoritative.
use std::collections::{HashMap, HashSet};
use unicode_segmentation::GraphemeCursor;
#[cfg(test)]
use unicode_segmentation::UnicodeSegmentation;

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
    visible: usize,
    streaming: bool,
}

impl MessageReveal {
    fn new(message: RevealMessage<'_>, fully_visible: bool) -> Self {
        Self {
            source: message.text.to_owned(),
            visible: if fully_visible { message.text.len() } else { 0 },
            streaming: message.is_streaming && !message.is_interrupted,
        }
    }
    fn pending(&self) -> bool {
        self.visible < self.source.len()
    }

    fn append(&mut self, suffix: &str) {
        let at_end = !self.pending() && self.visible != 0;
        self.source.push_str(suffix);
        // Only a break at the old end can move. A combining mark, flag or
        // ZWJ sequence may extend the last already-visible grapheme.
        if at_end {
            let mut cursor = GraphemeCursor::new(self.visible, self.source.len(), true);
            if !cursor.is_boundary(&self.source, 0).expect("complete source") {
                self.visible = cursor.next_boundary(&self.source, 0)
                    .expect("complete source").unwrap_or(self.source.len());
            }
        }
    }

    fn advance(&mut self, characters: usize) {
        // Walk only this frame's budget. Keep the full source available for
        // Unicode lookbehind without a boundary table for the entire reply.
        if characters >= self.source.len() - self.visible {
            self.visible = self.source.len();
            return;
        }
        let mut cursor = GraphemeCursor::new(self.visible, self.source.len(), true);
        for _ in 0..characters {
            let Some(end) = cursor.next_boundary(&self.source, 0).expect("complete source") else {
                break;
            };
            self.visible = end;
        }
    }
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
        // Most callers sync a single live body per update; track 0 or 1 ID
        // inline and spill to a HashSet only when multiple IDs are present.
        let mut first_id: Option<&'a str> = None;
        let mut present: Option<HashSet<&'a str>> = None;
        for message in messages {
            if let Some(set) = &mut present {
                set.insert(message.id);
            } else if let Some(first) = first_id {
                if first != message.id {
                    let mut set = HashSet::new();
                    set.insert(first);
                    set.insert(message.id);
                    present = Some(set);
                }
            } else {
                first_id = Some(message.id);
            }
            let Some(state) = self.messages.get_mut(message.id) else {
                self.messages.insert(
                    message.id.to_owned(),
                    MessageReveal::new(message, !message.is_streaming || message.is_interrupted),
                );
                continue;
            };
            if state.source != message.text {
                if !message.is_interrupted
                    && let Some(suffix) = message.text.strip_prefix(&state.source)
                {
                    state.append(suffix);
                } else {
                    state.source.clear();
                    state.source.push_str(message.text);
                    state.visible = state.source.len();
                }
            }
            if message.is_interrupted {
                state.visible = message.text.len();
            }
            state.streaming = message.is_streaming && !message.is_interrupted;
        }
        match (present, first_id) {
            (Some(present), _) => self.messages.retain(|id, _| present.contains(id.as_str())),
            (None, Some(only)) => self.messages.retain(|id, _| id == only),
            (None, None) => self.messages.clear(),
        }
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
                state.advance(characters);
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
    fn grapheme_ends(text: &str) -> Vec<usize> {
        text.grapheme_indices(true)
            .map(|(start, g)| start + g.len())
            .collect()
    }

    fn assert_remaining_boundaries(state: &MessageReveal, ends: &[usize]) {
        let mut replay = MessageReveal::new(message(&state.source, true), false);
        replay.visible = state.visible;
        for &end in ends.iter().filter(|&&end| end > state.visible) {
            replay.advance(1);
            assert_eq!(replay.visible, end);
        }
        assert!(!replay.pending());
    }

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
                        assert_remaining_boundaries(&state.messages["m"], &next_ends);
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
            let ends = grapheme_ends(&current.source);
            assert!(current.visible == 0 || ends.contains(&current.visible));
            if i % 29 == 0 {
                assert_remaining_boundaries(current, &ends);
            }
        }
        assert_remaining_boundaries(&state.messages["m"], &grapheme_ends(&source));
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

    #[test]
    fn incremental_append_handles_empty_crlf_zwj_flags_and_shrink_reset() {
        // Empty initial source starts revealing from 0 when text arrives.
        let mut state = RevealState::default();
        state.sync([message("", true)]);
        assert_eq!(state.visible_bytes("m"), Some(0));
        state.sync([message("a\r", true)]);
        assert_eq!(state.visible_bytes("m"), Some(0));
        assert!(state.advance(2));
        assert_eq!(state.visible_bytes("m"), Some("a\r".len()));

        // CRLF split across chunks extends the already-visible \r into \r\n.
        state.sync([message("a\r\n", true)]);
        assert_eq!(state.visible_bytes("m"), Some("a\r\n".len()));

        // ZWJ emoji split across chunks extends the already-visible base emoji.
        state.sync([message("a\r\n👩", true)]);
        assert!(state.tick());
        assert_eq!(state.visible_bytes("m"), Some("a\r\n👩".len()));
        state.sync([message("a\r\n👩‍💻", true)]);
        assert_eq!(state.visible_bytes("m"), Some("a\r\n👩‍💻".len()));

        // Regional indicator flags: incomplete pair merges on 2nd RI, complete pair stays split.
        state.sync([message("a\r\n👩‍💻🇺", true)]);
        assert!(state.tick());
        assert_eq!(state.visible_bytes("m"), Some("a\r\n👩‍💻🇺".len()));
        state.sync([message("a\r\n👩‍💻🇺🇸", true)]);
        assert_eq!(state.visible_bytes("m"), Some("a\r\n👩‍💻🇺🇸".len()));
        state.sync([message("a\r\n👩‍💻🇺🇸🇨🇦", true)]);
        assert_eq!(state.visible_bytes("m"), Some("a\r\n👩‍💻🇺🇸".len()));
        assert!(state.tick());
        assert_eq!(state.visible_bytes("m"), Some("a\r\n👩‍💻🇺🇸🇨🇦".len()));

        // Non-prefix shrink resets to fully visible without panicking.
        state.sync([message("short", true)]);
        assert_eq!(state.visible_bytes("m"), Some("short".len()));
        assert!(!state.has_pending());
    }

    #[test]
    fn multi_message_sync_tracks_and_prunes_independently() {
        let mut state = RevealState::default();
        let a = RevealMessage { id: "a", text: "alpha", is_streaming: true, is_interrupted: false };
        let b = RevealMessage { id: "b", text: "beta", is_streaming: true, is_interrupted: false };
        let c = RevealMessage { id: "c", text: "gamma", is_streaming: true, is_interrupted: false };
        state.sync([a, b, c]);
        assert!(state.tick());
        assert_eq!(state.visible_bytes("a"), Some(1));
        assert_eq!(state.visible_bytes("b"), Some(1));
        assert_eq!(state.visible_bytes("c"), Some(1));

        // Prune to two messages, then to one message, then to zero.
        state.sync([a, c]);
        assert_eq!(state.visible_bytes("b"), None);
        assert_eq!(state.visible_bytes("a"), Some(1));
        assert_eq!(state.visible_bytes("c"), Some(1));

        state.sync([c]);
        assert_eq!(state.visible_bytes("a"), None);
        assert_eq!(state.visible_bytes("c"), Some(1));

        state.sync([]);
        assert_eq!(state.visible_bytes("c"), None);
        assert!(!state.is_active());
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
