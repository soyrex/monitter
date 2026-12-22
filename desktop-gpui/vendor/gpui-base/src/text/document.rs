use gpui::{
    App, IntoElement, ListState, ParentElement as _, Pixels, SharedString, Styled as _, Window,
    div, px,
};

use std::{
    fmt,
    ops::{Range, RangeInclusive},
    sync::{Arc, Mutex},
};

use crate::text::{
    SelectionFormat,
    node::{BlockNode, NodeContext, SourceRangeSelection},
};

/// Maximum block count for eager `ListState::measure_all` layout in scrollable
/// views. Longer documents virtualize with an estimated block height so
/// off-screen blocks are not laid out up front.
pub(crate) const MAX_MEASURE_ALL_BLOCKS: usize = 64;
const ESTIMATED_VIRTUAL_BLOCK_HEIGHT: Pixels = px(28.);

/// Document source text supporting amortized O(1) incremental appends while
/// keeping every cloned snapshot immutable and `Send + Sync`.
#[derive(Clone)]
pub(crate) struct DocumentSource {
    inner: DocumentSourceInner,
}

#[derive(Clone)]
enum DocumentSourceInner {
    /// Immutable flat source for non-streamed / full-replace documents.
    Flat(SharedString),
    /// Immutable prefix `0..len` of a shared append-only `String` buffer.
    /// Readers only access bytes in `0..len`; writers append in-place when
    /// `buf.len() == len` and fork if an earlier snapshot is extended out-of-line.
    SharedPrefix {
        buf: Arc<Mutex<String>>,
        len: usize,
    },
}

pub(crate) enum DocumentSourceBytes<'a> {
    Flat(std::str::Bytes<'a>),
    Owned(std::vec::IntoIter<u8>),
}

impl Iterator for DocumentSourceBytes<'_> {
    type Item = u8;

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Flat(iter) => iter.next(),
            Self::Owned(iter) => iter.next(),
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        match self {
            Self::Flat(iter) => iter.size_hint(),
            Self::Owned(iter) => iter.size_hint(),
        }
    }
}

impl DoubleEndedIterator for DocumentSourceBytes<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        match self {
            Self::Flat(iter) => iter.next_back(),
            Self::Owned(iter) => iter.next_back(),
        }
    }
}

impl ExactSizeIterator for DocumentSourceBytes<'_> {}

impl Default for DocumentSource {
    fn default() -> Self {
        Self {
            inner: DocumentSourceInner::Flat(SharedString::default()),
        }
    }
}

impl From<String> for DocumentSource {
    fn from(value: String) -> Self {
        Self {
            inner: DocumentSourceInner::Flat(SharedString::from(value)),
        }
    }
}

impl From<&'static str> for DocumentSource {
    fn from(value: &'static str) -> Self {
        Self {
            inner: DocumentSourceInner::Flat(SharedString::new_static(value)),
        }
    }
}

impl From<SharedString> for DocumentSource {
    fn from(value: SharedString) -> Self {
        Self {
            inner: DocumentSourceInner::Flat(value),
        }
    }
}

impl DocumentSource {
    pub(crate) fn len(&self) -> usize {
        match &self.inner {
            DocumentSourceInner::Flat(s) => s.len(),
            DocumentSourceInner::SharedPrefix { len, .. } => *len,
        }
    }

    #[allow(dead_code)]
    pub(crate) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Append `suffix` in amortized O(1) without cloning the existing prefix.
    pub(crate) fn push_str(&mut self, suffix: &str) {
        if suffix.is_empty() {
            return;
        }
        match &mut self.inner {
            DocumentSourceInner::Flat(s) => {
                let mut buf =
                    String::with_capacity(s.len().saturating_add(suffix.len()).max(256));
                buf.push_str(s.as_str());
                buf.push_str(suffix);
                let len = buf.len();
                self.inner = DocumentSourceInner::SharedPrefix {
                    buf: Arc::new(Mutex::new(buf)),
                    len,
                };
            }
            DocumentSourceInner::SharedPrefix { buf, len } => {
                let forked = {
                    let mut guard = buf.lock().unwrap_or_else(|e| e.into_inner());
                    if guard.len() == *len {
                        guard.push_str(suffix);
                        *len = guard.len();
                        None
                    } else {
                        let mut next =
                            String::with_capacity((*len).saturating_add(suffix.len()));
                        next.push_str(&guard[..*len]);
                        next.push_str(suffix);
                        Some(next)
                    }
                };
                if let Some(next) = forked {
                    let next_len = next.len();
                    *buf = Arc::new(Mutex::new(next));
                    *len = next_len;
                }
            }
        }
    }

    /// Append `self[start..]` into `out`.
    pub(crate) fn push_tail_to(&self, start: usize, out: &mut String) {
        match &self.inner {
            DocumentSourceInner::Flat(s) => out.push_str(&s[start..]),
            DocumentSourceInner::SharedPrefix { buf, len } => {
                let guard = buf.lock().unwrap_or_else(|e| e.into_inner());
                out.push_str(&guard[start..*len]);
            }
        }
    }

    /// Copy `self[range]` into a `String`, or `None` if `range` is invalid.
    pub(crate) fn slice_to_string(&self, range: Range<usize>) -> Option<String> {
        match &self.inner {
            DocumentSourceInner::Flat(s) => s.get(range).map(str::to_owned),
            DocumentSourceInner::SharedPrefix { buf, len } => {
                let guard = buf.lock().unwrap_or_else(|e| e.into_inner());
                guard[..*len].get(range).map(str::to_owned)
            }
        }
    }

    /// Materialize a `SharedString` snapshot of this source.
    pub(crate) fn to_shared_string(&self) -> SharedString {
        match &self.inner {
            DocumentSourceInner::Flat(s) => s.clone(),
            DocumentSourceInner::SharedPrefix { buf, len } => {
                let guard = buf.lock().unwrap_or_else(|e| e.into_inner());
                SharedString::from(guard[..*len].to_owned())
            }
        }
    }

    /// Iterate over UTF-8 bytes from either end without holding any lock across
    /// iteration.
    pub(crate) fn bytes(&self) -> DocumentSourceBytes<'_> {
        match &self.inner {
            DocumentSourceInner::Flat(s) => DocumentSourceBytes::Flat(s.bytes()),
            DocumentSourceInner::SharedPrefix { buf, len } => {
                let guard = buf.lock().unwrap_or_else(|e| e.into_inner());
                DocumentSourceBytes::Owned(guard.as_bytes()[..*len].to_vec().into_iter())
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn shares_append_buffer(&self, other: &Self) -> bool {
        matches!(
            (&self.inner, &other.inner),
            (
                DocumentSourceInner::SharedPrefix { buf: a, .. },
                DocumentSourceInner::SharedPrefix { buf: b, .. }
            ) if Arc::ptr_eq(a, b)
        )
    }
}

impl PartialEq for DocumentSource {
    fn eq(&self, other: &Self) -> bool {
        match (&self.inner, &other.inner) {
            (DocumentSourceInner::Flat(a), DocumentSourceInner::Flat(b)) => a == b,
            (
                DocumentSourceInner::SharedPrefix { buf: a, len: al },
                DocumentSourceInner::SharedPrefix { buf: b, len: bl },
            ) => {
                if al != bl {
                    return false;
                }
                if Arc::ptr_eq(a, b) {
                    return true;
                }
                let (first, second) =
                    if (Arc::as_ptr(a) as usize) < (Arc::as_ptr(b) as usize) {
                        (a, b)
                    } else {
                        (b, a)
                    };
                let g1 = first.lock().unwrap_or_else(|e| e.into_inner());
                let g2 = second.lock().unwrap_or_else(|e| e.into_inner());
                g1.as_bytes()[..*al] == g2.as_bytes()[..*al]
            }
            (DocumentSourceInner::Flat(a), DocumentSourceInner::SharedPrefix { buf: b, len: bl })
            | (
                DocumentSourceInner::SharedPrefix { buf: b, len: bl },
                DocumentSourceInner::Flat(a),
            ) => {
                if a.len() != *bl {
                    return false;
                }
                let gb = b.lock().unwrap_or_else(|e| e.into_inner());
                a.as_bytes() == &gb.as_bytes()[..*bl]
            }
        }
    }
}

impl Eq for DocumentSource {}

impl fmt::Debug for DocumentSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.inner {
            DocumentSourceInner::Flat(s) => fmt::Debug::fmt(s.as_str(), f),
            DocumentSourceInner::SharedPrefix { buf, len } => {
                let guard = buf.lock().unwrap_or_else(|e| e.into_inner());
                fmt::Debug::fmt(&guard[..*len], f)
            }
        }
    }
}

/// The parsed document AST.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct ParsedDocument {
    pub(crate) source: DocumentSource,
    pub(crate) blocks: Arc<Vec<BlockNode>>,
}

#[derive(Default, Clone, Copy)]
pub(crate) struct NodeRenderOptions {
    pub(crate) ix: usize,
    pub(crate) in_list: bool,
    pub(crate) todo: bool,
    pub(crate) ordered: bool,
    pub(crate) list_start: Option<u32>,
    pub(crate) depth: usize,
    pub(crate) is_last: bool,
}

impl NodeRenderOptions {
    pub(crate) fn is_last(mut self, is_last: bool) -> Self {
        self.is_last = is_last;
        self
    }
}

impl ParsedDocument {
    pub(super) fn text(&self) -> String {
        let mut text = String::new();
        for block in self.blocks.iter() {
            text.push_str(&block.text());
        }
        text
    }

    /// The selected text across all blocks, in `format`.
    ///
    /// In [`SelectionFormat::Source`] each block reconstructs its own Markdown
    /// source (inline markup, and block prefixes for headings and lists), and
    /// top-level blocks are joined with a blank line so the result re-renders
    /// with the same block structure.
    ///
    /// A block only learns its selection when it is painted, so in a scrollable
    /// (virtualized) view every block the user scrolled past reports nothing.
    /// The selection is one continuous range, so blocks it spans that came up
    /// empty are inside it and are emitted whole rather than dropped. `blocks`
    /// bounds that span; it comes from the selection endpoints, which hold on to
    /// their block index even after it scrolls out of view (the painted blocks
    /// alone cannot bound the span, because the press that starts a drag leaves
    /// an empty selection that never reaches paint). Without it, fall back to
    /// the painted blocks. (Source mode is only used by non-scrollable views,
    /// where `blocks` is `None` and every block paints.)
    ///
    /// A standalone image (a paragraph that is only an image) has no selectable
    /// text run, so it never carries a selection of its own. It is therefore
    /// included when it is *enclosed* by the selection — some block before and
    /// some block after it are selected — mirroring how an inline image is
    /// emitted when the selection runs into it. (Select-all returns the source
    /// verbatim, so a leading or trailing image is still copied there.)
    pub(super) fn selected_text(
        &self,
        format: SelectionFormat,
        blocks: Option<RangeInclusive<usize>>,
    ) -> String {
        let requested_blocks = blocks.clone();
        let painted = self
            .blocks
            .iter()
            .map(|block| block.has_selection())
            .collect::<Vec<_>>();
        let (Some(painted_first), Some(painted_last)) = (
            painted.iter().position(|painted| *painted),
            painted.iter().rposition(|painted| *painted),
        ) else {
            return String::new();
        };

        let last_ix = self.blocks.len().saturating_sub(1);
        let (first, last) = match blocks {
            Some(blocks) => (*blocks.start().min(&last_ix), *blocks.end().min(&last_ix)),
            None => (painted_first, painted_last),
        };

        if format == SelectionFormat::Plain {
            let mut text = String::new();
            for (ix, block) in self.blocks.iter().enumerate().take(last + 1).skip(first) {
                let selected = block.selected_text(format);
                let is_virtual_endpoint = requested_blocks
                    .as_ref()
                    .is_some_and(|blocks| ix == *blocks.start() || ix == *blocks.end());
                if requested_blocks.is_some() && !is_virtual_endpoint {
                    text.push_str(&block.text());
                } else if !selected.is_empty() {
                    text.push_str(&selected);
                } else if !painted[ix] {
                    // Never painted, so it cannot report a selection of its own
                    // even though the span covers it. A painted block that came
                    // up empty really has nothing selected, and stays empty.
                    text.push_str(&block.text());
                }
            }
            return text;
        }

        let mut out: Vec<String> = Vec::new();
        for (ix, block) in self.blocks.iter().enumerate().take(last + 1).skip(first) {
            // The selection is one continuous range, so only the block it
            // starts in and the block it ends in can be partly selected.
            // Everything between them is covered whole, and so is any block
            // that reports nothing — it either scrolled past without painting,
            // or renders no selectable text run at all (a rule, a break, a
            // custom node, a standalone image).
            let source = if (ix == first || ix == last) && painted[ix] {
                block.selected_text(format)
            } else {
                self.whole_source(block)
            };

            let trimmed = source.trim_end_matches('\n');
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
        }
        out.join("\n\n")
    }

    /// The whole source of a block the selection covers.
    ///
    /// Copied straight out of the original text, which the Markdown parser
    /// locates per block. That keeps whatever the author wrote — `_italic_`
    /// stays `_italic_`, a reference link keeps its `[ref]` form, a table keeps
    /// its column padding — and it needs no rule of its own per block type.
    /// Blocks the parser could not locate fall back to reconstruction.
    fn whole_source(&self, block: &BlockNode) -> String {
        if let Some(span) = block.span()
            && let Some(source) = self.source.slice_to_string(span.start..span.end)
        {
            return source;
        }

        block.selected_text(SelectionFormat::Source)
    }

    pub(super) fn selected_source_range(&self) -> Option<Range<usize>> {
        let mut selected = SourceRangeSelection::Unselected;
        for block in self.blocks.iter() {
            selected.merge(block.selected_source_range());
        }
        selected.into_range()
    }

    /// Synchronously clear the selection stored in every inline state.
    ///
    /// This mirrors the [`selected_text`](Self::selected_text) traversal so the
    /// stored selection can be cleared without relying on a repaint. Offscreen
    /// (virtualized) views do not repaint, so their `InlineState.selection`
    /// would otherwise retain stale values from the last painted frame.
    pub(super) fn clear_selection(&self) {
        for block in self.blocks.iter() {
            block.clear_selection();
        }
    }

    /// Converts the node to markdown format.
    ///
    /// This is used to generate markdown for test.
    #[allow(dead_code)]
    pub(crate) fn to_markdown(&self) -> String {
        self.blocks
            .iter()
            .map(|child| child.to_markdown())
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    pub(super) fn render_root(
        &self,
        list_state: Option<ListState>,
        node_cx: &NodeContext,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let Some(list_state) = list_state else {
            let blocks_len = self.blocks.len();
            return div().children(self.blocks.iter().enumerate().map(move |(ix, node)| {
                let is_last = ix + 1 == blocks_len;
                node.render_block(
                    NodeRenderOptions {
                        ix,
                        is_last,
                        ..Default::default()
                    },
                    node_cx,
                    window,
                    cx,
                )
            }));
        };

        let options = NodeRenderOptions {
            is_last: true,
            ..Default::default()
        };

        let blocks = &self.blocks;
        if list_state.item_count() != blocks.len() {
            if blocks.len() > MAX_MEASURE_ALL_BLOCKS {
                list_state.reset_with_uniform_height(blocks.len(), ESTIMATED_VIRTUAL_BLOCK_HEIGHT);
            } else {
                list_state.reset(blocks.len());
            }
        }

        div().size_full().child(
            gpui::list(list_state, {
                let node_cx = node_cx.clone();
                let blocks = blocks.clone();
                move |ix, window, cx| {
                    let is_last = ix + 1 == blocks.len();
                    blocks[ix]
                        .render_block(
                            NodeRenderOptions {
                                ix,
                                is_last,
                                ..options
                            },
                            &node_cx,
                            window,
                            cx,
                        )
                        .into_any_element()
                }
            })
            .size_full(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::DocumentSource;

    #[test]
    fn shared_prefix_appends_in_place_and_keeps_older_snapshots_immutable() {
        let mut live = DocumentSource::from("hello");
        live.push_str(" world");
        let snap1 = live.clone();
        live.push_str(" — 中文 👋");
        let snap2 = live.clone();

        assert!(snap1.shares_append_buffer(&snap2));
        assert_eq!(snap1.to_shared_string().as_str(), "hello world");
        assert_eq!(snap2.to_shared_string().as_str(), "hello world — 中文 👋");
        assert_eq!(snap1.len(), "hello world".len());
        assert_eq!(snap2.len(), "hello world — 中文 👋".len());

        // Extending an older snapshot forks rather than overwriting newer snapshots.
        let mut forked = snap1.clone();
        forked.push_str("!");
        assert!(!forked.shares_append_buffer(&snap2));
        assert_eq!(forked.to_shared_string().as_str(), "hello world!");
        assert_eq!(snap1.to_shared_string().as_str(), "hello world");
        assert_eq!(snap2.to_shared_string().as_str(), "hello world — 中文 👋");

        // Bytes (forward and reverse) work across shared-buffer snapshots without deadlock.
        let common_prefix = snap1
            .bytes()
            .zip(snap2.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        assert_eq!(common_prefix, snap1.len());
        assert_eq!(
            snap2.bytes().rev().collect::<Vec<_>>(),
            "hello world — 中文 👋".bytes().rev().collect::<Vec<_>>()
        );

        // Equality across flat and shared representations.
        assert_eq!(snap2, DocumentSource::from("hello world — 中文 👋"));
        assert_ne!(snap1, snap2);
        let mut other = DocumentSource::from("hello");
        other.push_str(" world — 中文 👋");
        assert_eq!(snap2, other);
        assert_eq!(
            snap2.slice_to_string(6.."hello world".len()).as_deref(),
            Some("world")
        );
    }
}
