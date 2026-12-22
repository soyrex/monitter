# GPUI Frontend RAM Footprint & Throughput Optimization Plan

Handoff guide for continuing the `desktop-gpui/` RAM and throughput optimization work on `/run/media/alex/Code/monitter` (branch `linux-port`, Rust edition 2024).

Status legend: `[x]` Complete · `[ ]` Pending

---

## 0. Current State (Phase 1 + Phase 2 + Phase 3C Complete)

Phase 1, Phase 2, and Phase 3C are complete, merged onto `linux-port`, built in release mode, and installed live:
- **Phase 1** (`7a42b3c`): passed `npm run check:gpui`, release build, and 132 focused unit tests.
- **Phase 3C** (`d7f3e8d`): passed `npm run check:gpui`, 11/11 GPU `backdrop_blur`/`alpha_fade` tests, 20/20 backdrop/dialog/popup/wallpaper tests, and 34/34 regression tests; live verification after ~3 h uptime showed `RssShmem` down `271 → 181 MiB` (`-33%`) and GUI `VmRSS` down `549 → 444 MiB` (`-105 MiB`).
- **Phase 2** (`80039cf`): passed `npm run check:gpui`, 92/92 core Phase 2 unit tests, 54/54 non-pre-existing chat/markdown/transcript/Neovim integration tests, and release build (`21ab7046…`, live on GUI).

Next up: **Phase 3A** (pooled IPC + typed `MetadataPatch::apply` + single background state actor), **Phase 3B** (`Desktop.snapshot` off `Rc<Value>` to `Arc<Snapshot>`), and **Phase 3D** (idle browser tab suspension, `gpui-wry` buffer pool, allocator upgrade).

### Completed in Phase 1
- [x] **Image & GPU atlas leak fixes** (`attachment_preview.rs`, `message_attachments.rs`, `chat_attachments.rs`, `activity_overview.rs`, `browser.rs`):
  - Dynamic/ephemeral raster images now decode directly to BGRA `Arc<RenderImage>` (bypassing `App::loading_assets` and PNG re-encode) and evict GPU atlas tiles via `cx.drop_image`.
  - `message_attachments.rs` replaced retained `preview_data_url` (≤512 KiB) with a 16-byte fingerprint + `pending_preview_url` cleared after decode.
  - `activity_overview.rs` replaced `PROJECT_WASHES` with an LRU `Vec<(u32, Arc<RenderImage>)>` (cap 32) calling `cx.drop_image` on eviction.
  - `browser.rs` calls `cx.drop_image` on `omnibar_snapshot` / `context_snapshot` replace/clear and stopped 600 ms toolbar-hover re-snapshots once `page_edge_colour` is sampled for the current URL.
- [x] **Shared visibility-gated usage poller & ring cache** (`sidebar_usage.rs`):
  - Replaced per-workspace 1 s loops and 8 MiB-stack `std::thread::spawn` every 2 s / 65 s with two persistent workers (`QUOTA_WORKER`, `METRICS_WORKER`) and one `App`-global `SharedUsagePoller` gated on render freshness + `set_visible`.
  - Replaced `RING_OUTER_CACHE` / `RING_WEEKLY_CACHE` (512 each) with an `App`-global LRU `RingImageCache` (combined cap 128) calling `cx.drop_image` + `remove_asset` on eviction.
- [x] **Workspace LRU cache, shared `WallpaperBackdrop`, Linux glibc tuning** (`workspace_windows.rs`, `wallpaper_backdrop.rs`, `memory_trim.rs`, `main.rs`):
  - Capped `workspace_view_cache` via LRU (`DEFAULT_MAX_CACHED_WORKSPACES = 3`, env `MONITTER_GPUI_MAX_CACHED_WORKSPACES`, clamped `0..=24`), bounded startup preload to `max_cached.min(2)` adjacent workspaces, and pruned orphaned `chat_panes` + trimmed heap on eviction.
  - Hoisted `wallpaper_backdrop` to one shared `Desktop` entity and gated off in Omarchy mode.
  - Added `memory_trim.rs` (`mallopt(M_ARENA_MAX, 4)`, `mallopt(M_MMAP_THRESHOLD, 128 KiB)`, 5 s rate-limited `malloc_trim(0)` on `linux-gnu`, zero new dependencies).
- [x] **Chat retention cleanup** (`chat.rs`, `streaming_message.rs`):
  - Added `StreamingMessage::is_settled()`; `prepare_transcript_viewport` keeps only active streams, OpenUI bodies, and the newest `MAX_RETAINED_FINISHED_STREAMS = 4` settled plain-text replies in `streaming_bodies`.
  - Pruned `cycle_summaries` and capped `preview_attachment_rows` at 16.
- [x] **Terminal & OpenUI memory caps** (`terminal.rs`, `terminal_model.rs`, `openui_output.rs`, `vendor/nsh-platform-gpui/src/image.rs`):
  - Reduced `vt100::Parser` scrollback `10000 -> 4000`, removed eager `TerminalModel` creation in `Operation::List`, pruned closed sessions, and slowed `TerminalExitMonitor` from 1 s to 30 s when all watchers are hidden (waking immediately on reveal).
  - Reduced OpenUI `MAX_ENGINES` `8 -> 4` with 30 s idle stop on reservation; reduced `nsh` `CACHE_BYTES` `128 -> 32 MiB` and `MAX_ANIMATION_BYTES` `48 -> 16 MiB`.

### Completed in Phase 3C (commit `d7f3e8d` on `linux-port`)
- [x] **Vendored `gpui-fast` core RAM, text system & GPU renderer optimizations**:
  - Lazy alloc + idle `.destroy()` for `wgpu` & Metal path/4× MSAA/backdrop-blur textures, dynamic uniform buffer + cached bind groups, `TileCache` budget `64 → 24 MiB`, X11 `PresentMode::Mailbox`, `CosmicTextSystem` `.read()` fast-path + capped `pending_glyph_images`, `WgpuAtlas` budget eviction, `Arena`/`Scene`/`SortScratch` shrink, `LIST_ROW_NODE_LINGER_FRAMES` `240 → 32`, O(1) `try_layout_line_by_hash`.
  - Live verification confirmed `RssShmem` reduced `271 → 181 MiB` (`-33%`) and GUI `VmRSS` reduced `549 → 444 MiB`.

### Completed in Phase 2 (commit `80039cf` on `linux-port`)
- [x] **2A — Streaming reveal & Markdown O(1) incremental append** (`streaming_reveal.rs`, `streaming_message.rs`, `vendor/gpui-base/src/text/{document,state}.rs`):
  - Amortized O(1) `DocumentSource` shared prefix buffer + in-place `ParsedPayload::Append` block updates; eliminated duplicate `<= 4 KiB` background parse via `BaselineSync`; virtualized scrollable docs >64 blocks; inline 0/1-ID `RevealState::sync`, zero-alloc `Cow` literal escaping, and skipped no-op literal→markdown re-parse.
- [x] **2B — Publication serialization trim, fast-path append & typed notifications** (`native_state.rs`, `native_publication.rs`, `notification_model.rs`, `publication_scope.rs`):
  - `O(k log M)` tail-append + point-update fast path (`apply_history_delta`); `mem::take` + incremental `History::delta_since` serialization caching for `events`, `subagent_transcripts`, and `channel.messages` (and omitted channel messages before `metadata["channels"]` build); typed `prepare_notifications` with zero JSON serialization; compact `Arc`-cached typed `ShellInputs`.
- [x] **2C — Neovim row-shaping cache, in-place scroll & hidden poll backoff** (`neovim_model.rs`, `neovim.rs`):
  - In-place vertical/horizontal `on_grid_scroll` with per-row `row_generations` + `hl_generation`; O(1) `cell_at` without `render_frame`; per-grid `RowShapeCache` + ASCII run-batching + merged background spans; `1 s → 10 s` hidden poll backoff with immediate reveal wake.
- [x] **2D — Desktop & Terminal per-frame gating + immediate `sidebar_usage` visibility** (`main.rs`, `terminal.rs`, `workspace_windows.rs`):
  - ABA-safe `SnapshotToken(Weak<Value>)` + entity-keyed sync signatures gating `markdown_pane::sync_typography`, `neovim_sessions` theme sync, `dock.set_empty_*`, `browser.set_appearance`, and `overview.set_snapshot`/`set_visible`; immediate `sidebar_usage.set_visible(false/true, cx)` on workspace park/unpark; `RowFrameKey` + cached row backgrounds in `TerminalGrid::paint`.

### Known Pre-existing `linux-port` Caveats (Do Not Confuse With Regressions)
- `main.rs` and `include!`d files (`workspace_windows.rs`, etc.) glob-import `gpui_kit::*`, which shadows Rust's `#[test]`. Standard unit tests in those files MUST use `#[::core::prelude::v1::test]` (GPUI async tests use `#[gpui_kit::test]`).
- Running `monitter-gpui-desktop` bin tests requires `--features visual-export,performance-profiling` (for `gpui-kit/test-support`, `gpui-ui-fixtures`, and `ChatPane::performance_fixture`). Pass `--test-threads=1` when running UI suites together to avoid global `UI_FONT_SCALE` and `hidden_publication_tests` counter races.
- Pre-existing `linux-port` test failures confirmed outside optimization changes:
  1. `workspace_restore_regression_tests::desktop_workspace_restore_explicit_failure_preserves_active_workspace_and_allows_next_switch` (`workspace_tabs.rs` `begin_named_workspace_switch` queues async preload instead of setting `workspace_switch` synchronously).
  2. `command_palette::tests::browser_snapshots_are_scoped_to_opening_and_survive_catalog_refresh`.
  3. `browser::tests::browser_pane_uses_a_slide_down_dock_drag_topbar` (drag width bounds assertion).
  4. `chat::transcript_view::pane_selection_tests::pane_selection_stays_in_cached_transcript_and_changes_owner_on_new_gesture` (confirmed failing on baseline `f44f67d` on Linux headless font metrics).
  5. `chat::transcript_view::tests::streaming_bodies_reuse_preparation_and_remount_current_text` (confirmed failing on baseline `f44f67d` — row 9980 falls inside viewport on Linux font metrics).
- Running `openui_runtime_tests` alongside other GPUI tests in headless Linux can abort the test binary at teardown in `nsh-settings-portal` (`TestScheduler` drop race); run `openui_runtime_tests` separately if needed.
- `desktop-gpui/vendor/nsh-platform-gpui/` has no standalone `Cargo.lock`, and `desktop-gpui/vendor/gpui-base/` has dev-dependencies not vendored in `desktop-gpui/Cargo.lock`; test via the parent `monitter-gpui-desktop` crate.
- On Omarchy hosts, `design::palette` returns the live Omarchy theme regardless of dark/light; tests asserting dark != light palette must override or disable Omarchy theme.
- Build management: always check for active builds / honor build reservations before invoking `cargo`, and keep `desktop-gpui/Cargo.lock` compatible with `npm run check:gpui` (`--locked`) unless explicitly authorized to update lockfiles.

---

## 1. [x] Phase 2 — Streaming & Render Throughput (Complete — commit `80039cf`)

All four Phase 2 workstreams (`2A`–`2D`) landed in commit `80039cf` on `linux-port` (92/92 core Phase 2 tests passed).

### [x] 2A. Streaming Reveal & Markdown O(1) Incremental Append
- **Owned files**:
  - `desktop-gpui/src/streaming_reveal.rs`
  - `desktop-gpui/src/streaming_message.rs`
  - `desktop-gpui/vendor/gpui-base/src/text/state.rs`
  - `desktop-gpui/vendor/gpui-base/src/text/document.rs` (if `source` type changes)
- **Bottlenecks verified**:
  1. `streaming_reveal.rs:18-44, 69-72`: On every backend delta where `state.source != message.text`, `MessageReveal` clones the entire `message.text` into `state.source` and rescans `grapheme_indices(true)` across the entire string into a fresh `Vec<usize>` (`O(N)` per delta -> `O(N²)` per response).
  2. `vendor/gpui-base/src/text/state.rs:1265-1268`: On every 16 ms (60 fps) `push_str` reveal tick, `parse_content` runs:
     ```rust
     content.document.source = format!("{}{}", content.document.source, options.pending_text).into();
     ```
     reallocating and copying the entire accumulated markdown string (`O(N²)` allocations over a long response) and calling `Arc::make_mut(&mut content.document.blocks)` on every tick.
  3. `vendor/gpui-base/src/text/state.rs:44, 541, 1143`: Small docs (`<= MAX_SYNC_FULL_REPLACE_BYTES = 4 KiB`) parse synchronously on the UI thread AND dispatch a `BaselineAck` with `pending_text: text.to_string()` that parses the document a **second time** on the background task.
  4. `vendor/gpui-base/src/text/state.rs:251`: `TextViewState::new` unconditionally builds `ListState::new(0, ListAlignment::Top, px(1000.)).measure_all()`, forcing layout of every block even in scrollable long `MarkdownPane` documents.
- **Implementation**:
  1. In `streaming_reveal.rs`: when `message.text.starts_with(&state.source)` (the 99.9% streaming case), only append `&message.text[old_len..]` to `state.source` and extend `state.ends` by scanning graphemes from the last safe grapheme boundary (back up one grapheme in case a combining mark/ZWJ extends the last cluster, then scan only the tail). Fall back to full rebuild only on non-prefix replacement.
  2. In `gpui-base/src/text/state.rs`: store an appendable `String` (or `Arc<String>` / separate growable buffer in `UpdateFuture` + `ParsedContent`) so `append` uses `String::push_str` in amortized `O(1)` rather than `format!("{}{}", ...)`. Keep `document.source()` API compatible (or convert cheaply only where a `SharedString` slice is needed).
  3. Eliminate duplicate `BaselineAck` re-parsing by sending the already-parsed `ParsedContent` (or `Arc` document) to `UpdateFuture` instead of re-parsing `pending_text`.
  4. Make `.measure_all()` opt-in / conditional on `!scrollable` (chat message `TextView`s are non-scrollable and embedded in an outer `ListState`, whereas `MarkdownPane` is scrollable and should virtualize!).
  5. Check `streaming_message.rs`: on stream completion (`literal` turning `false`), avoid redundant full re-parse if the final literal text contains no markdown syntax that differs from literal escaping (or coalesce completion with the final chunk).
- **Tests to add/verify**:
  - Prefix-append grapheme boundary test in `streaming_reveal.rs` (including multi-byte UTF-8, emoji ZWJ sequences, combining marks, and non-prefix reset).
  - Streaming append & small-doc single-parse tests in `gpui-base/src/text/state.rs` + `chat::hidden_publication_tests` + `chat::transcript_view` tests.

### [x] 2B. Publication Serialization Trim, Fast-Path Message Append & Typed Notifications
- **Owned files**:
  - `desktop-gpui/src/native_state.rs`
  - `desktop-gpui/src/native_publication.rs`
  - `desktop-gpui/src/notification_model.rs`
  - `desktop-gpui/src/publication_scope.rs`
- **Bottlenecks verified**:
  1. `native_state.rs:264-270`: Whenever a delta appends a new message (not an in-place point update), `merge_messages(old.messages.iter().cloned(), ...)` deep-clones **every** `Message` in `History<Message>`, inserts into a `BTreeMap`, converts to `Vec`, sorts all `M` messages, and rebuilds `History` from scratch.
  2. `native_publication.rs:348, 393, 469-491`: `prepare_visible` only `mem::take`s `snapshot.messages` before calling `serde_json::to_value(snapshot)`. It **still serializes all `events` (thousands of `Arc<RunEvent>`), all `subagent_transcripts`, and all `channels` + `channel.messages`** into `serde_json::Value` on **every 100 ms tick**. Worse, lines 469–491 clone `channels` (including all channel messages!) into `metadata` and then immediately call `object.remove("messages")`!
  3. `native_publication.rs:245-257, 585-608`: Retains a second full copy of `metadata: Value` + `events: HashMap<String, Vec<Value>>` in `PublicationIndex` and runs deep `Value != Value` comparisons on every tick.
  4. `notification_model.rs:195-207`: On reset or any task status transition (`running -> idle`), `prepare_notifications` calls `index.task_history(id)`, serializing **every message** of the task into `serde_json::Value` solely to hash `text` and read `id`/`createdAt`/`role`/`phase`/`streamStatus`.
  5. `publication_scope.rs:12-52`: `ShellInputs::prepare` clones `settings` and rebuilds `serde_json::Map`/`Value` objects for every task/agent/project/host/channel on every tick.
- **Implementation**:
  1. **O(k log M) append fast-path in `native_state.rs`**: When `delta.removed_message_ids.is_empty()` and every incoming message in `delta.messages` is either an existing same-scope/same-timestamp point update OR a new ID with `(created_at, id) > last_message_key` (monotonic tail append), clone `old.messages` (O(1) persistent `im::Vector` refcount bump) and use `update_by_id` / `push` instead of `merge_messages`.
  2. **Stop cloning/serializing unused giant collections in `native_publication.rs`**:
     - `mem::take(&mut snapshot.events)` and `mem::take(&mut snapshot.subagent_transcripts)` before `serde_json::to_value(snapshot)` (keep typed `events: History<Arc<RunEvent>>` and `subagent_transcripts` in `PublicationIndex`; only serialize the subset of `events` for `relevant_tasks` when `events` actually changed via `History` version/ptr equality, and keep `snapshot["events"]` populated only if/where readers still expect it — audit all `snapshot["events"]` readers first!).
     - Strip `channel.messages` *before* cloning `channels` into `metadata` (or compare typed channel metadata directly without cloning `Value` trees!).
     - Compare typed `Snapshot` fields (or hashes / `Arc` identity) instead of cloning a full second `metadata: Value` tree in `PublicationIndex` whenever possible.
  3. **Typed `notification_model::prepare_notifications`**: Read directly from typed `index.messages` (`History<Message>`) instead of calling `index.task_history(id)` (`serde_json::to_value`), avoiding all JSON serialization for notification cursors!
  4. **Lean `ShellInputs`**: Store typed Rust structs (`Vec<ShellRow>`, `Vec<(String, String, bool)>`) instead of `serde_json::Value` maps, avoiding heap-allocated string keys on every 100 ms tick.
- **Tests to add/verify**:
  - `native_state::tests`, `native_publication::tests`, `notification_model::tests`, `chat::hidden_publication_tests`.

### [x] 2C. Neovim Row-Shaping Cache, In-Place Scroll & Hidden Poll Gating
- **Owned files**:
  - `desktop-gpui/src/neovim.rs`
  - `desktop-gpui/src/neovim_model.rs`
- **Bottlenecks verified**:
  1. `neovim_model.rs:604-642` (`on_grid_scroll`): Clones the entire `Grid` AND clones `grid.cells` (`let mut new_cells = grid.cells.clone()`), duplicating every `Cell { text: String, hl_id }` heap allocation on every scroll event.
  2. `neovim.rs:474-528, 712` (`render_frame` / `cell_at`): Clones every cell's `text: String` into a fresh `Vec<RenderCell>` on every paint AND on every mouse hit-test (`cell_at`).
  3. `neovim.rs:790-862` (`NeovimGrid::paint`): Loops over all `rows * cols` non-empty cells and calls `window.text_system().shape_line(cell.text.clone().into(), ...)` **per cell on every frame** with **zero shaping cache**.
  4. `neovim.rs:31-36` (`neovim_poll_delay`): Hidden `NeovimPane`s in background tabs or cached workspaces still poll `read_neovim` every 1 s indefinitely while `gui_panes` is non-empty.
- **Implementation**:
  1. In `neovim_model.rs`: rewrite `on_grid_scroll` to shift cells **in-place** inside `grid.cells` (`mem::take` / row index swaps within `[top..bot, left..right]`) with zero full-grid clones, and add a per-row `row_generations: Vec<u64>` dirty counter bumped whenever a row's cells/scroll change! Also consider compact inline cell text (`CompactString` or `SmallString` / `[u8; 8]` inline ASCII fast-path? Or just avoid cloning by borrowing `&str` / `SharedString`).
  2. In `neovim.rs`:
     - Fix `cell_at` to compute `(row, col)` directly from grid geometry/cell dimensions without calling `render_frame`!
     - Port `TerminalGrid`'s ASCII run-batching + `RowShapeCache` (keyed by `(grid_id, row, row_generation, theme_key, font_size)`) to `NeovimGrid::paint` so unchanged rows do zero text shaping and changed ASCII rows shape once per row instead of once per cell!
     - Back off hidden `NeovimSession` polling (e.g., 10–15 s when `!visible`, waking immediately via `wake` channel on `set_visible(true)`).
- **Tests to add/verify**:
  - `neovim_model` scroll tests (up/down/sub-region scroll preserving exact grid content & bumping dirty row generations).
  - `neovim` row-batching & `cell_at` geometry tests + `workspace_restore_regression_tests::*neovim*`.

### [x] 2D. Gate `Desktop::render_surface` & `Desktop::render` Per-Frame Redundant Syncs
- **Owned files**:
  - `desktop-gpui/src/main.rs`
  - `desktop-gpui/src/terminal.rs` (optional: add dirty-row generation from `vt100` / seq to skip `row_render_plan` allocations on unchanged frames)
- **Bottlenecks verified**:
  1. `main.rs:6322-6325`: `Desktop::render` unconditionally calls `markdown_pane::sync_typography(&self.snapshot["settings"], cx)` and loops `neovim_sessions.values()` calling `session.set_theme(...)` on every root render.
  2. `main.rs:5619-5644, 5723-5727`: `Desktop::render_surface` unconditionally calls `dock.set_empty_presentation`, `dock.set_empty_sessions`, `browser.set_appearance`, and `overview.set_snapshot` / `overview.set_visible` on every root render, even when snapshot/palette/visibility did not change.
  3. `workspace_windows.rs` + `main.rs`: wire the 2-line `widget.set_visible(false/true, cx)` call on `sidebar_usage` when parking/unparking workspaces in `workspace_view_cache` (cuts pause delay from 5 s to 0 ms).
  4. `terminal.rs:2189-2214`: `TerminalGrid::paint` allocates `row_render_plan` (`Vec<RowSegmentSpec>`, `String`s) for every visible row on every frame (including cursor blinks) just to compare `cached.specs != plan.segments`. Gating re-plan on `(model_seq, scrollback_offset, selection_key, palette_key)` skips all row-plan allocations on cursor blink and unrelated redraws!
- **Implementation**:
  - Cache `(Rc::as_ptr(&self.snapshot), palette, font_ratio, empty_sessions_rev, activity_overview_open)` signatures on `DesktopWindowView` so unchanged child syncs in `Desktop::render` / `render_surface` are O(1) pointer/value comparisons with zero `.update(...)` closures.
  - Key `TerminalGrid`'s `RowShapeCache` on `(seq, scrollback_offset, rows, cols, palette, font_key)` so unchanged frames reuse cached shaped lines without rebuilding `row_render_plan`.

---

## 2. Phase 3 — Core Pipeline, Typed State & GPUI Engine / GPU Optimizations (Next Up: 3A, 3B, 3D)

Larger architectural and browser/allocator wins remaining after Phase 1 + Phase 2 + Phase 3C.

### [ ] 3A. Single Background State Actor + Typed `MetadataPatch::apply` + Pooled IPC
- **Files**: `src-tauri/src/experimental_desktop_ipc.rs`, `src-tauri/src/ui_sync.rs`, `desktop-gpui/src/main.rs`, `desktop-gpui/src/native_state.rs`, `desktop-gpui/src/native_publication.rs`
- **Current bottlenecks**:
  1. `experimental_desktop_ipc.rs:727-765`: `Client::call()` opens a **brand-new `UnixStream::connect` + reads token file + welcome handshake + server thread spawn** on every RPC (twice for mutations: `reserve_replay` + `execute_replay`), and double-serializes/deserializes through `Response { result: serde_json::Value }`.
  2. `ui_sync.rs:142-180`: `MetadataPatch::apply` clones the full `Snapshot` and, for every patched collection (e.g. `tasks` every 100 ms, or `events` on every tool event), serializes the **entire** collection to `serde_json::Value`, patches 1 row, and deserializes the **entire** collection back into Rust structs (destroying `Arc<RunEvent>` sharing).
  3. `main.rs:2432-2583`: `refresh()` and `start_native_publication()` run sequentially with two main-thread round-trips and clone `NativeState` (`Snapshot`) **3–4 times** (twice on the UI thread!).
- **Target architecture**:
  1. Add persistent connection pooling (or a multiplexed framed connection) in `experimental_desktop_ipc::Client` with direct `Response<T>` / `Box<serde_json::value::RawValue>` decoding (zero intermediate `Value` DOM on wire).
  2. Rewrite `MetadataPatch::apply` to patch typed collections in-place by ID (`Vec<Task>`, `History<Arc<RunEvent>>`, `Vec<Channel>`, etc.), deserializing only the `upserts` entries in the patch rather than round-tripping the entire collection through JSON.
  3. Move `NativeState` + `PublicationIndex` ownership into a **single persistent background worker actor** that consumes subscription wakes, reads deltas, applies patches, and emits prepared `Arc` updates to `Desktop` — eliminating all `Snapshot` clones on the UI thread and collapsing the two-stage `refresh -> start_native_publication` round-trip into one.

### [ ] 3B. Migrate `Desktop.snapshot` Off `Rc<serde_json::Value>` to `Arc<Snapshot>`
- **Files**: `desktop-gpui/src/main.rs` and consumers (`chat.rs`, `shell.rs`, `collaboration.rs`, `activity_overview.rs`, `sidebar_usage.rs`, `channels.rs`, `plans.rs`, `schedules.rs`, etc.)
- **Impact**: Eliminates the entire `serde_json::Value` DOM copy of workspace state (typically 5–10× larger in RAM than typed Rust structs because every field name is a heap-allocated `String` in a `BTreeMap`) and removes `serde_json::to_value(snapshot)` from every 100 ms publication tick.
- **Approach**: Incremental migration — expose `Arc<Snapshot>` alongside `Rc<Value>` first, migrate high-churn readers (`chat.rs`, `shell.rs`, `sidebar_list.rs`, `collaboration.rs`, `activity_overview.rs`, `notification_model.rs`) one module at a time, then remove `Rc<Value>` once the last consumer is migrated.

### [x] 3C. Vendored `gpui-fast` Core RAM, Text System & GPU Renderer Optimizations
- **Status**: `[x]` Complete — commit `d7f3e8d` on `linux-port`. Live verification: `RssShmem` `271 → 181 MiB` (`-33%`), GUI `VmRSS` `549 → 444 MiB`.
- **Files**:
  - `desktop-gpui/vendor/gpui-fast/crates/gpui/src/arena.rs` (`Arena::force_clear`)
  - `desktop-gpui/vendor/gpui-fast/crates/gpui/src/window.rs` & `fast/scene.rs` (`Frame` / `Scene` / `SortScratch` high-water retention)
  - `desktop-gpui/vendor/gpui-fast/crates/gpui/src/fast/layout.rs` (`LIST_ROW_NODE_LINGER_FRAMES = 240`)
  - `desktop-gpui/vendor/gpui-fast/crates/gpui/src/platform.rs` (`AtlasState` eviction)
  - `desktop-gpui/vendor/gpui-fast/crates/gpui/src/text_system/line_layout.rs` (`try_layout_line_by_hash` O(N) scan)
  - `desktop-gpui/vendor/gpui-fast/crates/gpui_wgpu/src/cosmic_text_system.rs`
  - `desktop-gpui/vendor/gpui-fast/crates/gpui_wgpu/src/fast/backdrop_blur.rs` & `fast/layers/tile_cache.rs`
  - `desktop-gpui/vendor/gpui-fast/crates/gpui_linux/src/linux/x11/window.rs`
  - `desktop-gpui/vendor/gpui-fast/crates/gpui_apple/src/metal_renderer.rs`
- **Concrete targets**:
  1. **Linux `CosmicTextSystem` `.write()` lock & bitmap leak** (`cosmic_text_system.rs:53, 190-275, 473-488`):
     - Switch read-mostly lookups (`font_id`, cached metrics) to `.read()`.
     - Sweep or cap `pending_glyph_images` on `finish_frame` so clipped/unrendered glyphs don't leak `swash::scale::image::Image` bitmaps forever.
  2. **`try_layout_line_by_hash` O(N) linear scan** (`line_layout.rs:745-768`): Index `lines_by_hash` by hash key instead of `.iter().find(...)`.
  3. **High-water RAM shrinking**:
     - `Arena::force_clear` (`arena.rs:150-158`): release excess 1 MiB chunks beyond a baseline (e.g., keep 2–4 chunks) when idle / after N consecutive low-usage frames.
     - `Scene` / `SortScratch`: shrink primitive `Vec`s when capacity exceeds `4×` recent rolling max for >60 frames.
     - Reduce `LIST_ROW_NODE_LINGER_FRAMES` (`fast/layout.rs:98`) from `240` to `24–32` frames so scrolling through huge chats doesn't pin 240 frames of offscreen Taffy nodes + measure closures.
  4. **GPU Atlas LRU / page cap** (`platform.rs:1801-1857`): Add an LRU or generation-based sweep for `AtlasKey::Glyph` and `AtlasKey::Svg` when total atlas VRAM exceeds a budget (e.g. 64–128 MiB) so long-running sessions across many fonts/sizes/emojis cannot grow atlas VRAM monotonically.
  5. **Linux `BackdropBlur` & X11 present mode**:
     - `backdrop_blur.rs:182-218`: replace per-quad `device.create_buffer_init` + `device.create_bind_group` every frame with a small uniform ring buffer + cached bind groups; release the 3 full-viewport textures (`frame`, `snapshot`, `scratch`) when no blurred quad has rendered for N frames.
     - `tile_cache.rs:20`: lower `DEFAULT_BUDGET_BYTES` from `64 MiB/window` to `16–32 MiB/window` (or scale with window count).
     - `x11/window.rs:778`: prefer `PresentMode::Mailbox` when supported (matching Wayland) to avoid VSync FIFO CPU stalls in `get_current_texture()`.
  6. **macOS Metal** (`metal_renderer.rs:199-203, 466-551`): Lazily allocate `path_intermediate_texture` + 4× MSAA texture only when a frame actually submits paths, and only disable `framebuffer_only` when backdrop blur is active.
  7. `[ ]` *(Optional follow-up, not in `d7f3e8d`)* **Working-logo `.cached()` splice bypass**: See `docs/UI-SPEED-AUDIT-2026-10-25.md:512` — isolate the 30 fps `WorkingLogo` outside `ChatPane`'s `.cached()` boundary (or use the uncached splice path once validated) so 30 fps logo ticks don't re-render `ChatPane` chrome.

### [ ] 3D. Browser Idle Tab Suspension, Linux `gpui-wry` Frame Reuse & Allocator Upgrade
- **Files**: `desktop-gpui/src/browser.rs`, `desktop-gpui/vendor/gpui-wry/src/linux.rs`, `desktop-gpui/Cargo.toml`
- **Concrete targets**:
  1. **Hidden browser tab discard/freeze** (`browser.rs:1323-1349`): Suspend/unload background `BrowserTab` WebViews after an idle TTL (e.g., 10–15 min hidden, keeping URL, title, and a small thumbnail), preventing up to 64 live WebKit/Qt WebEngine processes from pinning gigabytes of RAM.
  2. **Linux `gpui-wry` frame buffer reuse** (`vendor/gpui-wry/src/linux.rs:116-129`): Reuse a 2-slot recycled `Vec<u8>` buffer pool instead of allocating a fresh up-to-64 MiB `vec![0; len]` per incoming Qt WebEngine frame, and verify old `RenderImage`s call `drop_image`.
  3. **Custom global allocator (`mimalloc` or `tikv-jemallocator`)**: Requires updating `desktop-gpui/Cargo.lock` (coordinate with `--locked` build scripts). On Linux/macOS, `mimalloc` or `tikv-jemallocator` (with `dirty_decay_ms:1000`) outperforms glibc `mallopt`/`malloc_trim` on both steady-state RSS and multi-threaded allocation throughput.

---

## 3. Verification & Benchmarking Commands

Always respect project build reservations before running Cargo.

```bash
# Fast typecheck (--locked)
npm run check:gpui

# Dev binary build (--locked)
node scripts/gpui-toolchain.mjs cargo build --manifest-path desktop-gpui/Cargo.toml --locked --bin monitter-gpui-desktop

# Focused Phase 2 unit tests
node scripts/gpui-toolchain.mjs cargo test --manifest-path desktop-gpui/Cargo.toml --locked \
  --features visual-export,performance-profiling --bin monitter-gpui-desktop -- \
  streaming_reveal streaming_message native_state native_publication notification_model \
  neovim_model neovim:: native_terminal_tests hidden_publication_tests

# Release profiling build & controlled latency/CPU benchmark (see docs/GPUI_RESPONSIVENESS.md)
npm run build:gpui -- --release --performance-profiling
# Then run with MONITTER_GPUI_PERF_OUTPUT=/tmp/perf.json or scripts/gpui-performance-session.py
# (scenarios: idle, static, streaming-body, pipeline-updates, browser-adjacent)
```

Track both:
- **RAM / VRAM**: Process RSS (`/proc/<pid>/status` `VmRSS` & `RssAnon`, or macOS `footprint`/`vmmap`) after opening 4+ workspaces, loading image attachments + lightbox, streaming 10k-row chats, and switching workspaces repeatedly.
- **Throughput**: `MONITTER_GPUI_PERF_OUTPUT` draw p50/p95, input-to-submit p50/p95/p99, GUI CPU % under `pipeline-updates` (4 × 10k rows @ 100 ms cadence), and Neovim scroll FPS.
