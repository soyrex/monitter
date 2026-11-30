# Codebase Audit & Improvement Plan (2026-11-29)

Comprehensive audit of Monitter (`desktop-gpui/`, `src-tauri/`, `src/`, `relay-cloudflare/`) covering verified bugs, concurrency/reliability hazards, performance bottlenecks, security/contract gaps, and build efficiency.

Status legend: `[ ]` Pending · `[~]` In Progress · `[x]` Done

---

## Wave 1 — High-ROI Stability & Efficiency Quick Wins

Low blast radius, directly verified issues with immediate stability and performance payoff.

### Wave 1A: Reliability, Crash & Bug Fixes

- [x] **1A.1 `Desktop::commit_native_publication` `HashMap` index panic**
  - **Where**: `desktop-gpui/src/main.rs` (`commit_native_publication`, `render_surface`, `render_subagents_sidebar`)
  - **Issue**: `start_native_publication` snapshots `self.chat_panes` before computing `collaboration_records`/`collaboration_transcripts` off-thread, then `commit_native_publication` replaces the maps and iterates the *current* `self.chat_panes` using `self.collaboration_records[id]` / `self.collaboration_transcripts[id]`. Opening a pane during an in-flight publication with `shared_settings_changed` panics (`no entry found for key`).
  - **Fix**: Replaced direct map indexing with `.get(id)` fallbacks computing collaboration records/transcripts lazily when absent (and guarded the two secondary sidebar lookups too).

- [x] **1A.2 `codex_app_server::OwnedRun::drop` ignores planned retirement**
  - **Where**: `src-tauri/src/codex_app_server.rs` (`OwnedRun::drop`)
  - **Issue**: Unlike `acp_runtime.rs`, `OwnedRun::drop` omits `if self.control.is_planned_retirement() { return; }`, terminating retired runs on drop instead of honoring planned retirement.
  - **Fix**: Guarded `OwnedRun::drop` with `if self.control.is_planned_retirement() { return; }`.

- [x] **1A.3 IPC `ReplayReceipts` panic leak & `REPLAY_ARGS_LIMIT` < attachment cap**
  - **Where**: `src-tauri/src/experimental_desktop_ipc.rs` (`ReplayReceipts::reserve`, `ReplayReceipts::execute`)
  - **Issue**:
    1. `REPLAY_ARGS_LIMIT` (`16 MiB`) rejects valid GPUI attachments between ~12 MiB and `attachments::MAX_BYTES` (`20 MiB` raw ≈ `26.7 MiB` base64) even though `MAX_FRAME` is `32 MiB`.
    2. `execute` sets `ReplayStatus::Running` and calls `dispatch(...)` with no `Drop` guard; a panic permanently leaks the `Running` slot and hangs waiters for 360s.
  - **Fix**: Raised `REPLAY_ARGS_LIMIT` to `MAX_FRAME` (`32 MiB`), wrapped `dispatch` in an RAII `RunningGuard` that completes with `Err(...)` and calls `entry.changed.notify_all()` on unwind, and added unit test `replay_panic_completes_receipt_and_does_not_leak_running_slot`.

- [x] **1A.4 `usage_quota` probe CLIs leave `ChildStdin` open**
  - **Where**: `src-tauri/src/usage_quota.rs` (`configure`, `refresh_codex`, `read_all_bounded_with_timeout`)
  - **Issue**: `configure` sets `.stdin(Stdio::piped())` for probes that never write stdin, and `read_all_bounded_with_timeout` never drops `child.stdin`. CLIs awaiting stdin EOF hang until timeout.
  - **Fix**: Defaulted `configure` to `Stdio::null()`, explicitly enabled `Stdio::piped()` only in `refresh_codex` (which writes JSON-RPC to stdin), and added `drop(child.stdin.take())` in `read_all_bounded_with_timeout`.

- [x] **1A.5 `ModelSaveQueue` immediately unpauses `SaveOutcome::Deferred`**
  - **Where**: `desktop-gpui/src/model_save_queue.rs` (`reconcile_at`), `desktop-gpui/src/composer_footer.rs`
  - **Issue**: `SaveOutcome::Deferred` sets `paused = true` with `resume_at = None`, and `reconcile_at` treats `resume_at.is_none_or(|r| now >= r)` as immediately resumable, causing a retry storm on every snapshot while the run is busy.
  - **Fix**: Added explicit `deferred: bool` and `ModelSaveQueue::defer()` so `reconcile_at` keeps the queue paused while the task is running and resumes once idle; added unit test `deferred_sandbox_stays_paused_while_running_and_resumes_when_idle`.

### Wave 1B: Efficiency & Build Quick Wins

- [x] **1B.1 SQLite composite index `(collection, task_id, position)`**
  - **Where**: `src-tauri/src/sqlite_backend.rs`
  - **Issue**: Per-task `position`-ordered queries (`message_page`, `messages_through`, `event_page`, `captured_event_page`, work-log queries) lack an `(collection, task_id, position)` index.
  - **Fix**: Added `CREATE INDEX IF NOT EXISTS entities_collection_task_position ON entities(collection, task_id, position)` in both `initialize_schema` and `migrate_schema`, plus unit test `task_position_index_is_created_on_init_and_reopen`.

- [x] **1B.2 Avoid `History::iter_mut` full-dirty resets in `Service::cancel`**
  - **Where**: `src-tauri/src/lib.rs` (`cancel`, `cancel_task_for_owner_removal`)
  - **Issue**: `state.messages.iter_mut()` unconditionally marks `History` `full_change = true` and `indexes_dirty = true`, triggering O(N) index rebuilds, SQLite cold-history diffs, and `HistoryDelta::Full` UI resets even when zero messages are `"streaming"`.
  - **Fix**: Replaced both `iter_mut()` loops with `scope_indices(task_id)` + `update_at` only on matching `"streaming"` indices.

- [x] **1B.3 `pairing_runtime` idle CPU wakeups & `queue_owner` re-serialization**
  - **Where**: `desktop-gpui/src/pairing_runtime.rs`
  - **Issue**:
    1. When `!record.enabled`, the thread wakes every 100 ms calling `publish()` -> `invitation()` -> `libc::getifaddrs` syscalls and cloning devices.
    2. `queue_owner` re-serializes every queued `Value` via `value.to_string().len()` (up to 64 MiB) just to compute queued bytes; `queue_controller` calls `response.to_string()` twice.
    3. `publish()` runs 3× per active loop tick.
  - **Fix**: Blocked on `commands.recv()` when disabled; introduced `OutgoingQueue` tracking `bytes` in O(1); serialized once in `queue_controller`; eliminated redundant `publish()` calls per tick.

- [x] **1B.4 `ChatPane` `O(N²)` collaboration scan & preview attachment entity leak**
  - **Where**: `desktop-gpui/src/chat.rs` (`prepare_transcript_viewport`)
  - **Issue**:
    1. `row_renderer` scans the entire `timeline_rows` via `.leaves()` for every collaboration/peer-comm row (`O(N²)`).
    2. Preview-scaled attachment rows allocate a brand-new `cx.new(|_| snapshot)` entity on every render/measure and never reuse it.
  - **Fix**: Precomputed `collaboration_steps: HashMap<String, Vec<(i64, String)>>` once in `prepare_transcript_viewport` for O(1) lookups; cached preview `Entity<MessageAttachments>` per `(message_id, scale_bits)` and synced via `.update(...)`.

- [x] **1B.5 `get_command_capabilities` caching (reviewed & intentionally retained)**
  - **Where**: `src/lib/command-protocol.ts`, `src/lib/bridge.ts`, `scripts/command-protocol-test.mjs`
  - **Finding**: `scripts/command-protocol-test.mjs` explicitly enforces per-call probing (*"A desktop replacement cannot inherit capabilities cached for a previous backend"*). Preserved the existing contract untouched and verified `npm run test:command-protocol` passes.

- [x] **1B.6 Add `[profile.release]` to `desktop-gpui/Cargo.toml`**
  - **Where**: `desktop-gpui/Cargo.toml`
  - **Issue**: `desktop-gpui` lacks a `[profile.release]` table (Cargo ignores `src-tauri/Cargo.toml`'s profile), so release builds miss thin LTO and symbol stripping.
  - **Fix**: Added `[profile.release]` (`codegen-units = 16`, `lto = "thin"`, `strip = true`), preserving default `opt-level = 3` for GPUI rendering speed and `panic = "unwind"` for `catch_unwind` / IPC drop guards.

---

## Wave 2 — Deeper Correctness, Security & Runtime Reliability

- [x] **2.1 Fix `runner::start` approval-wait deadlock & bounded stdout/stderr readers**
  - **Where**: `src-tauri/src/runner.rs` (`start`, `ProviderApprovalExit`, `read_provider_line`)
  - **Fix**: Added `ProviderApprovalExit` so `runner::start` sets `exited = true` and expires in-flight approval requests immediately after `control.wait()` before joining `stdout_thread` (without flipping `cancelled`); replaced unbounded `BufReader::lines()` on stdout/stderr with bounded `read_provider_line` (`PROVIDER_STDOUT_LINE_MAX = 256 MiB`, `PROVIDER_STDERR_LINE_MAX = 64 KiB`) and capped error previews (`provider_error_preview`). Added unit tests in `runner::tests`.

- [x] **2.2 Harden LAN HTTP/HTTPS request parsing & clarify desktop-only file reader boundary**
  - **Where**: `src-tauri/src/lan.rs`, `src-tauri/src/lib.rs`, `docs/CONTRACT.md`
  - **Fix**: Split `read_request` into `read_request_head` (≤ `MAX_HEADER` = 16 KiB, `HEADER_DEADLINE` = 10s) and `read_request_body` (up to `MAX_BODY`, `REQUEST_DEADLINE` = 120s); enforced `local_ip` pre-head and `valid_host`, `origin_valid`, and `auth_limiter`/`authorized` before reading body; fixed `random_token()` on `#[cfg(not(unix))]` to use unbiased OS CSPRNG digits; aligned `lib.rs` doc comments and `docs/CONTRACT.md` for owner LAN/relay exposure of `read_markdown_file`/`read_image_file`/`read_report_file`. Added unit tests in `lan::tests`.

- [x] **2.3 Fix `dispatch_queued`, channel cancel races, & non-atomic task/agent deletion**
  - **Where**: `src-tauri/src/lib.rs`, `src-tauri/src/store.rs`
  - **Fix**: Guarded `dispatch_queued` Pass 1 against concurrent `"sending"` rows and atomically removed queued rows inside the `mutate_data` commit in `accept_send_inner`/`send_queued_channel` (restoring `"queued"` on busy races); added `Service::cancel_if_running` treating `"Task is not running."` as no-op in `stop_channel_agent_conversation` and `set_channel_membership`; added `Store::save_update_work_log_removing_usage` + `ServiceData::pending_usage_removals` for atomic usage deletion; extracted shared `purge_tasks_from_data` used by `delete_task_blocking` and `delete_agent`. Added unit tests in `store::atomic_usage_tests` and `lib.rs` `tests::`.

- [x] **2.4 Fix `codex_app_server` `RequestLifecycle` leaks & `subagent_reconciliation` `in_flight` guard**
  - **Where**: `src-tauri/src/codex_app_server.rs`, `src-tauri/src/subagent_reconciliation.rs`, `src-tauri/src/model_router.rs`
  - **Fix**: Added poison-tolerant RAII `ReceivedRequestGuard` in `codex_app_server` and `revoke_turn_requests` pruning `state.approvals`/`state.received` on `turn/completed`; added poison-tolerant RAII `InFlightGuard` in `subagent_reconciliation`; added `CurlChild` Drop guard, `max-filesize`, and `read_bounded_file` in `model_router.rs`, plus `run_command_bounded` (`600s` timeout, process-group kill, bounded stdout/stderr) for `CodexCliProvider::run`. Added unit tests in all three modules.

- [x] **2.5 Reconcile frontend/backend contracts & Relay Durable Object limits**
  - **Where**: `src-tauri/src/model.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/lan_sync.rs`, `src-tauri/src/ui_sync.rs`, `src/lib/types.ts`, `src/lib/bridge.ts`, `relay-cloudflare/src/index.ts`, `docs/CONTRACT.md`
  - **Fix**:
    - Added `ApprovalRule::ui_projection()` (clears fingerprints, fills `scope_description`) and `ApprovalRequest::ui_projection()` (clears `approval_scope`) applied at `lan_sync`, `ui_sync`, and `get_snapshot` UI boundaries while preserving full SQLite persistence durability.
    - Accepted explicit JSON `null` in `portable_invoke` for nullable `chatHandling`, `attachmentIds`, and event paging args.
    - Added backward-compatible `ChannelMessage.attachments` in `model.rs` and populated it in `send_channel_message_accepted`.
    - Wrapped `getChannelMessages` in `withSnapshotCache` + `get_ui_delta` staging/replay matching `getTaskMessages`.
    - Separated ephemeral (`1_000`) and persistent (`10_000`, `16` per key) quotas in Cloudflare `PairingRegistry` with 30-day inactivity TTL + DO alarm reaping.

- [x] **2.6 Fix GPUI `ActivityOverview` drag `.unwrap()` panics & rehosted `ChatPane` voice listeners**
  - **Where**: `desktop-gpui/src/activity_overview.rs`, `desktop-gpui/src/chat.rs`
  - **Fix**: Replaced `.unwrap()` and unchecked card indexing in `begin_drag`, `end_drag`, `drag_mouse_move`, `step_motion`, and `spring_strength` with safe `.get`/`.get_mut` guards that cleanly cancel drags/motion; stored `[Subscription; 2]` for voice window focus/activation listeners on `ChatPane` and rebound them in `rehost_to_window`. Added unit tests in both modules.

---

## Wave 3 — Major UI Rendering, Backend Concurrency & Build Architecture

- [x] **3.1 Batch row text shaping in `TerminalGrid::paint`** *(via Codex `gpt-6.2-sol`)*
  - **Where**: `desktop-gpui/src/terminal.rs`
  - **Fix**: Added `row_render_plan`, `shape_row_segment` + `fits_cell_grid` fallback, and `RowShapeCache` to batch contiguous ASCII single-column styled cells per row into a single `String` + `Vec<TextRun>`, isolate gaps/wide/combining clusters at exact columns, and skip re-shaping unchanged rows on cursor blinks or unrelated redraws. Added 4 row-shaping unit tests in `native_terminal_tests`.

- [x] **3.2 Optimize `transcript_grouping`, `chat_watcher`, `sidebar_usage`, `activity_overview`, and `terminal` idle timers** *(via Claude `sonnet` & Codex `gpt-6.2-sol`)*
  - **Where**: `desktop-gpui/src/transcript_grouping.rs`, `chat_watcher.rs`, `sidebar_usage.rs`, `activity_overview.rs`, `main.rs`, `terminal.rs`, `chat_conversation.rs`
  - **Fix**:
    - `transcript_grouping.rs`: Indexed per-task message boundaries with `partition_point` (`O(log M)`) and added per-projection `DetailCache` + `ParsedDetail` single-pass JSON decode.
    - `chat_watcher.rs`: Eliminated per-render `im::Vector` clones, switched event collection to a single-pass bounded `BinaryHeap`, and cached `Rc<WatcherProjection>` in `WatcherState`.
    - `sidebar_usage.rs`: Added `RetainedUsage` with `staleness_window` caching, split `clock_revision`/`rings_revision`, and stopped unconditional 1 Hz repaints.
    - `activity_overview.rs` + `main.rs`: Gated the 100 ms `communication_clock` and 60s refresh on `visible && active links` (updating `set_visible` from `main.rs`).
    - `terminal.rs`: Gated `PaneMode::Manager` 60 ms poll timer via `poll_timer_active` + `wake_poll` so idle/exited manager panes park on `poll_wake`.
    - `chat_conversation.rs`: Replaced `observed_ids` linear scans with `ObservedIdWindow` (`VecDeque` + `HashSet`, cap 512) and simplified `pause_for_handoff`/`stop_audio` signatures.

- [x] **3.3 Reduce backend lock contention, polling & SQLite N+1** *(via Codex `gpt-6.1-terra`, MiniMax `mcode` & OpenCode `deepseek-v4.1-flash`)*
  - **Where**: `src-tauri/src/lib.rs`, `ui_sync.rs`, `collaboration.rs`, `experimental_desktop_ipc.rs`, `sqlite_backend.rs`, `mail.rs`, `mail_triage.rs`, `model_router/laya_service.rs`, `work_log/retention.rs`
  - **Fix**:
    - `lib.rs` & `collaboration.rs`: Moved `usage_overview` quota probes (`quota_refresh_lock`) and `set_task_model_settings` CLI/SSH catalog probes outside global mutexes; dropped `runs` lock before `save_update` in `finish_if_current_run`; removed `state_writes.lock()` from `task_captured_events`/`task_events`/`task_event_detail`; replaced `History` `[index]` mutations with `update_at`; replaced `wait_protocol` 100 ms `self.mutate` polling with `Condvar` + read-only fast path and flattened `cancel_collaboration_children`.
    - `ui_sync.rs` (Wave 3B via OpenCode): Removed `state_writes.lock()` from read-only `task_messages` and `channel_messages` (reading consistent snapshots via `committed_data()`), avoided double JSON sizing in `Journal::record_snapshot`, and added tests verifying lock-free paging and keyed `MetadataPatch` serialization.
    - `experimental_desktop_ipc.rs`: Replaced 25 ms `try_recv` + `sleep` loop in `serve` with `wait_for_change` thread-waker parking.
    - `sqlite_backend.rs`: Added `EntityStatements` statement reuse via `prepare`, batched `read_channels` into a single grouped query, added `before == 0` / covering-index anchor optimization in `event_page`/`captured_event_page`, and fixed pre-existing `bad_schema_and_payload_are_rejected_without_reinitializing` test to check `SCHEMA_VERSION + 1`.
    - `mail.rs` & `mail_triage.rs`: Moved Gmail OAuth `curl` calls outside `self.writes.lock()` with per-account `Condvar` + `RefreshGuard`, fixed blocking bounded `callback_parameters` reads, and added chunked `native_mark_read_batch` (`messages/batchModify`) used by `finish_jev_enrichment`.
    - `laya_service.rs`: Replaced global mutex held across I/O/60s poll with `ServiceCoordinator` (`Mutex<StartState>` + `Condvar` + `StartGuard`).
    - `work_log/retention.rs`: Added `schema_ready` probe to skip steady-state DDL and chunked `delete_minute_buckets`.

- [x] **3.4 Svelte reactive & hidden-tab efficiency** *(via OpenCode `opencode-go/deepseek-v4.1-flash`)*
  - **Where**: `src/lib/components/AppSurface.svelte`, `TaskTranscript.svelte`, `OwnerRelayGate.svelte`, `SidebarClock.svelte`, `src/lib/bridge.ts`
  - **Fix**: Replaced `JSON.stringify` dependency-tracking `$effect` with shallow reactive trackers and `JSON.parse(JSON.stringify(...))` clones with Proxy-safe structural helpers (`cloneAgent`, `cloneAgentEditorState`); gated background intervals in `TaskTranscript.svelte`, `OwnerRelayGate.svelte`, `SidebarClock.svelte`, and `bridge.ts` on `document.visibilityState === 'hidden'` with cleaned-up `visibilitychange` refresh listeners.

- [x] **3.5 Feature-gate Tauri/WebView out of GPUI builds & trim dependencies** *(via `w3b-tauri-recovery` & OpenCode)*
  - **Where**: `src-tauri/Cargo.toml`, `src-tauri/build.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/experimental_desktop.rs`, `desktop-gpui/Cargo.toml`, `desktop-gpui/Cargo.lock`, `package.json`
  - **Fix**: Feature-gated `tauri`, `tauri-plugin-opener`, `tauri-build`, `webkit2gtk`, `webview2-com`, and `objc2-web-kit` behind `default = ["tauri-app"]`; replaced `tauri::Url::parse` with `url::Url::parse` across `browser_open.rs`, `browser_links.rs`, `experimental_desktop.rs`, and `extensions.rs`; added non-Tauri `open_external_url` fallback; updated `desktop-gpui` to `default-features = false` (verified ZERO `tauri`/`tauri-build` in `desktop-gpui` `cargo tree`, shrinking `desktop-gpui/Cargo.lock` by 1,077 lines); moved `ws` to `devDependencies` in `package.json`. *(Optional future split: separate `monitter-gpui-server` into its own lean crate without GPUI/tree-sitter/wry.)*

- [x] **3.6 Split monolithic files, remove `render()` side effects & unify shared runtime plumbing** *(via MiniMax `mcode`, OpenCode `deepseek-v4.1-flash` & `w3b-tauri-recovery`)*
  - **Where**: `src-tauri/src/runtime_io.rs` (new), `src-tauri/src/tauri_commands.rs` (new), `src-tauri/src/lib.rs`, `codex_app_server.rs`, `acp_runtime.rs`, `runner.rs`, `model_router.rs`, `mail.rs`, `desktop-gpui/src/browser.rs`, `main.rs`, `chat.rs`, `chat_message_helpers.rs` (new)
  - **Fix**:
    - Extracted shared `OwnedRun`, `CurlChild`, and `read_bounded_line` (`strict` & `draining`) into `src-tauri/src/runtime_io.rs` and migrated `codex_app_server.rs`, `acp_runtime.rs`, `runner.rs`, `model_router.rs`, and `mail.rs`.
    - Extracted 115 `#[tauri::command]` handlers + macOS escape shield from `src-tauri/src/lib.rs` into `#[cfg(feature = "tauri-app")] pub mod tauri_commands`.
    - Replaced `BrowserTab::render()`'s `set_loading(true, cx)` `cx.notify()` call with `ensure_loading_watch(cx)`, gated `Desktop::render_surface` preference checks & sidebar slice cloning, and extracted pure message/composer helpers + `message_stream_tests` from `chat.rs` into `chat_message_helpers.rs`.
