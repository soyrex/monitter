<script lang="ts" generics="T">
  import { createVirtualizer, defaultRangeExtractor, type VirtualizerOptions } from '@tanstack/svelte-virtual';
  import { flushSync, tick, untrack, type Snippet } from 'svelte';
  import { get } from 'svelte/store';
  import { useTranscriptScrollController } from '$lib/transcript-scroll-owner';
  import { perfGeometryStart, perfMark, perfMeasure } from '$lib/perf-phases';

  /** Bounded history renderer; explicit pane-follow owns the live bottom edge. */
  let { items, getKey, children, footer, estimateHeight = 120, overscan = 6, keepRecent = 0, stickyKey, active = true }: {
    items: T[];
    getKey: (item: T, index: number) => string;
    children: Snippet<[item: T, index: number]>;
    /** Height-contributing content after the rows, such as thinking and channel waiting states. */
    footer?: Snippet;
    estimateHeight?: number;
    overscan?: number;
    /** Optional additional mounted rows for callers that need them. */
    keepRecent?: number;
    /** Kept mounted by callers for their existing sticky CSS. */
    stickyKey?: string | null;
    active?: boolean;
  } = $props();

  let root = $state<HTMLDivElement>();
  let footerElement = $state<HTMLDivElement>();
  let scrollParent: HTMLElement | null = null;
  let footerHeight = $state(0);
  let scrollMargin = $state(0);
  let footerObserver: ResizeObserver | undefined;
  let unregisterOwner: (() => void) | undefined;
  let committingOptions = false;
  let canFlushMeasurements = false;
  let followCommitPending = false;
  let pendingSmoothScroll = false;
  let firstCommitMarked = false;
  // Suppresses instant follow-snap while a reader-initiated smooth scroll is in
  // flight. Without this, virtualizer layout commits triggered by `setFollowing`
  // re-clamp `scrollTop` each frame and visually turn the jump into an instant
  // snap. Cleared on the viewport's native `scrollend` (or after a generous
  // fallback timeout in case the event never fires — e.g. when already at bottom).
  let smoothScrollInFlight = false;
  let smoothScrollWatchdog: ReturnType<typeof setTimeout> | null = null;
  // A transcript may stay mounted while its owning chat changes. Keep a
  // stable row key from the current transcript so streaming appends and
  // prepended history retain their measurements, while a replacement chat
  // clears the old virtual range and size cache.
  let transcriptAnchorKey: string | null = null;
  const controller = useTranscriptScrollController();
  const isFollowing = () => controller?.isFollowing() !== false;

  /** Restore a reader's exact item position after older rows change its index. */
  export async function restoreItemAnchor(key: string, offset: number): Promise<boolean> {
    // The parent has just prepended page rows; flush Svelte's derived `items`
    // and virtualizer options before resolving the stable key's new index.
    await tick();
    const index = items.findIndex((item, itemIndex) => getKey(item, itemIndex) === key);
    if (index < 0 || !scrollParent) return false;
    const viewport = scrollParent;
    instance().scrollToIndex(index, { align: 'start' });
    // The scroll event can land after the first animation frame. Give the
    // virtualizer a bounded opportunity to mount and measure the new range.
    const selector = `[data-item-key="${CSS.escape(key)}"]`;
    let restored = false;
    for (let frame = 0; frame < 4; frame++) {
      await new Promise<void>(resolve => requestAnimationFrame(() => resolve()));
      await tick();
      if (scrollParent !== viewport || isFollowing() || !active) return false;
      const row = root?.querySelector<HTMLElement>(selector);
      if (!row) continue;
      const delta = row.getBoundingClientRect().top - viewport.getBoundingClientRect().top - offset;
      if (restored && Math.abs(delta) < 1) return true;
      // Replace the index target so later measurements cannot reapply start
      // alignment over the reader's exact offset.
      instance().scrollToOffset(viewport.scrollTop + delta);
      restored = true;
    }
    return restored;
  }

  // The virtualizer owns history measurement, but not the live bottom edge.
  // A single post-commit write follows the DOM that actually rendered. This
  // avoids competing virtualizer end anchors and scroll adjustments per chunk.
  //
  // Pass `{ animate: true }` for an explicit reader-initiated jump so the
  // viewport glides to the bottom. The streaming/follow path stays instant so
  // live chats don't lag behind new tokens.
  function followCommittedLayout(options: { animate?: boolean } = {}) {
    if (options.animate) pendingSmoothScroll = true;
    if (followCommitPending || (!isFollowing() && !pendingSmoothScroll)) return;
    followCommitPending = true;
    void tick().then(() => {
      followCommitPending = false;
      const animate = pendingSmoothScroll;
      pendingSmoothScroll = false;
      const viewport = scrollParent;
      if (!isFollowing() || !viewport?.isConnected || viewport.clientHeight === 0) return;
      const finishProbe = perfGeometryStart('follow-layout');
      try {
        const bottom = Math.max(0, viewport.scrollHeight - viewport.clientHeight);
        if (bottom - viewport.scrollTop <= 3) return;
        if (animate && typeof viewport.scrollTo === 'function') {
          // Mark the jump as in flight so any virtualizer layout commits that
          // fire mid-animation do not snap-scrollTop back to the bottom and
          // collapse the smooth motion into an instant jump. The flag is
          // cleared on the native scrollend (or the watchdog timeout below).
          smoothScrollInFlight = true;
          if (smoothScrollWatchdog) clearTimeout(smoothScrollWatchdog);
          smoothScrollWatchdog = setTimeout(() => {
            smoothScrollInFlight = false;
            smoothScrollWatchdog = null;
          }, 1500);
          viewport.addEventListener('scrollend', () => {
            smoothScrollInFlight = false;
            if (smoothScrollWatchdog) {
              clearTimeout(smoothScrollWatchdog);
              smoothScrollWatchdog = null;
            }
          }, { once: true });
          viewport.scrollTo({ top: bottom, behavior: 'smooth' });
        } else if (!smoothScrollInFlight) {
          viewport.scrollTop = bottom;
        }
      } finally { finishProbe?.(); }
    });
  }

  const onVirtualizerChange = (_instance: unknown, sync: boolean) => {
    if (!firstCommitMarked) {
      firstCommitMarked = true;
      perfMark('transcript-first-virtualizer-change');
      perfMeasure('chat-switch.open-to-first-virtualizer-change', 'chat-open', 'transcript-first-virtualizer-change');
    }
    // setOptions and initial measurement run during Svelte's own update. A
    // later ResizeObserver delivery is outside that update and must synchronously
    // commit its new range before core applies a scroll adjustment.
    if (sync && !committingOptions && canFlushMeasurements) {
      const finishProbe = perfGeometryStart('sync-flush');
      try { flushSync(); } finally { finishProbe?.(); }
    }
    followCommittedLayout();
  };

  const virtualizer = createVirtualizer<HTMLElement, HTMLDivElement>({
    count: 0,
    getScrollElement: () => scrollParent,
    estimateSize: () => estimateHeight,
    getItemKey: index => getKey(items[index], index),
    overscan: untrack(() => overscan),
    scrollMargin: 0,
    paddingEnd: 0,
    // Start anchoring preserves a reader's place when older measured rows
    // settle; the pane's explicit follow state alone controls the bottom.
    anchorTo: 'start',
    followOnAppend: false,
    // The adapter publishes before this callback. Flush the measured range
    // before core applies a synchronous start-anchor adjustment for history.
    onChange: onVirtualizerChange,
  });

  const instance = () => get(virtualizer);
  const rows = $derived($virtualizer.getVirtualItems().toSorted((left, right) => left.index - right.index));
  // The virtualizer may publish its previous range for one reactive turn while
  // a held transcript, task switch, or refresh supplies a shorter item list.
  // Never pass one of those stale indexes through to either a caller key or
  // the row snippet.
  const renderedRows = $derived(rows.filter(row =>
    row.index >= 0 && row.index < items.length && row.key === getKey(items[row.index], row.index)
  ));
  const renderedEnd = $derived(renderedRows.length ? renderedRows.at(-1)!.end - scrollMargin : 0);

  function setVirtualizerOptions(options: Partial<VirtualizerOptions<HTMLElement, HTMLDivElement>>) {
    // The Svelte adapter publishes on every setOptions call. Effects that both
    // read its store and write options loop forever, so option writes are
    // deliberately untracked and keyed only by component inputs.
    untrack(() => {
      const previousCommitting = committingOptions;
      committingOptions = true;
      try { instance().setOptions({ ...options, onChange: onVirtualizerChange }); }
      finally { committingOptions = previousCommitting; }
      followCommittedLayout();
    });
  }

  function updateFooterHeight() {
    untrack(() => {
      const finishProbe = perfGeometryStart('footer-measure');
      try {
        const next = Math.ceil(footerElement?.getBoundingClientRect().height ?? 0);
        if (next === footerHeight) return;
        footerHeight = next;
        setVirtualizerOptions({ paddingEnd: next });
        // Footer measurements use the same virtualizer-owned scroll write.
        followCommittedLayout();
      } finally { finishProbe?.(); }
    });
  }

  function measureRow(node: HTMLDivElement) {
    // This action can run while Svelte is mounting a newly visible range.
    // Its immediate measurement must not force a nested flush.
    const previousCommitting = committingOptions;
    committingOptions = true;
    const finishProbe = perfGeometryStart('row-measure');
    try { instance().measureElement(node); }
    finally { committingOptions = previousCommitting; finishProbe?.(); }
  }

  $effect(() => {
    const firstItem = items[0];
    const firstKey = firstItem === undefined ? null : getKey(firstItem, 0);
    const transcriptChanged = transcriptAnchorKey !== null &&
      (firstKey === null || !items.some((item, index) => getKey(item, index) === transcriptAnchorKey));
    if (transcriptChanged) instance().measure();
    transcriptAnchorKey = firstKey;

    const stickyIndex = stickyKey ? items.findIndex((item, index) => getKey(item, index) === stickyKey) : -1;
    setVirtualizerOptions({
      count: items.length,
      estimateSize: () => estimateHeight,
      getItemKey: index => {
        const item = items[index];
        return item === undefined ? `stale-row:${index}` : getKey(item, index);
      },
      overscan,
      scrollMargin,
      paddingEnd: footerHeight,
      rangeExtractor: range => {
        const indexes = defaultRangeExtractor(range);
        const recentStart = Math.max(0, items.length - keepRecent);
        for (let index = recentStart; index < items.length; index += 1) {
          if (!indexes.includes(index)) indexes.push(index);
        }
        return stickyIndex >= 0 && !indexes.includes(stickyIndex) ? [...indexes, stickyIndex].sort((a, b) => a - b) : indexes;
      },
    });
  });

  $effect(() => {
    if (!root) return;
    const virtualRoot = root;
    scrollParent = virtualRoot.closest<HTMLElement>('.messages');
    setVirtualizerOptions({ getScrollElement: () => scrollParent });
    const measureMargin = () => {
      if (!scrollParent) return;
      const finishProbe = perfGeometryStart('margin-measure');
      try {
        scrollMargin = virtualRoot.getBoundingClientRect().top - scrollParent.getBoundingClientRect().top + scrollParent.scrollTop;
        followCommittedLayout();
      } finally { finishProbe?.(); }
    };
    measureMargin();
    const observer = new ResizeObserver(measureMargin);
    observer.observe(virtualRoot);
    // Include outer padding and changes outside the rows, plus viewport height
    // changes when the composer/approval area grows or the column is resized.
    if (virtualRoot.parentElement) observer.observe(virtualRoot.parentElement);
    if (scrollParent) observer.observe(scrollParent);
    unregisterOwner = controller?.register({
      scrollToLatest: followCommittedLayout,
      isAtLatest: () => !!scrollParent && scrollParent.scrollHeight - scrollParent.clientHeight - scrollParent.scrollTop <= 3,
      setFollowing: following => { if (following) followCommittedLayout(); },
    });
    return () => { observer.disconnect(); unregisterOwner?.(); unregisterOwner = undefined; scrollParent = null; };
  });

  $effect(() => {
    if (!footerElement) return;
    footerObserver = new ResizeObserver(updateFooterHeight);
    footerObserver.observe(footerElement);
    updateFooterHeight();
    return () => { footerObserver?.disconnect(); footerObserver = undefined; };
  });

  queueMicrotask(() => { canFlushMeasurements = true; });

</script>

<div class="transcript-virtual-list" bind:this={root} role="feed" aria-busy={!active} aria-label="Conversation transcript">
  {#if renderedRows.length}<div aria-hidden="true" style:height={`${Math.max(0, renderedRows[0].start - scrollMargin)}px`}></div>{/if}
  {#each renderedRows as row, index (row.key)}
    {@const item = items[row.index]!}
    {#if index > 0}<div aria-hidden="true" style:height={`${Math.max(0, row.start - renderedRows[index - 1].end)}px`}></div>{/if}
    <div class="transcript-row" data-index={row.index} data-item-key={row.key} use:measureRow>
      {@render children(item, row.index)}
    </div>
  {/each}
  <div aria-hidden="true" style:height={`${Math.max(0, $virtualizer.getTotalSize() - footerHeight - renderedEnd)}px`}></div>
  {#if footer}<div class="transcript-footer" bind:this={footerElement}>{@render footer()}</div>{/if}
</div>

<style>
  .transcript-virtual-list,.transcript-row,.transcript-footer { min-width:0; }
  .transcript-row,.transcript-footer { display:flow-root; }
  .transcript-row { overflow-anchor:none; }
</style>
