# Test decisions, 26 December 2026

## Good tests

These checks have evidence of a regression or real implementation mistake. Retain the behavior even if a fixture or the implementation changes.

| Check | Evidence |
| --- | --- |
| [Task history scroll anchor](../scripts/ui-sync-history-test.mjs) | [PR #6](https://github.com/soyrex/monitter/actions/runs/52012106158) exposed an 832 px jump on prepend. Keep the four-pixel tolerance, frozen reader, paging race and channel checks. |
| [ACP catalog uniqueness and safe launch](../src-tauri/src/acp_discovery.rs) | [PR #6](https://github.com/soyrex/monitter/actions/runs/52012942942) and ten local runs rejected two entries with the same OMP ID. The duplicate was removed. |
| [Loopback development UI](../src-tauri/src/dev_ui.rs) | The failing `hot_ui_origin_is_exact_loopback` check in [PR #6](https://github.com/soyrex/monitter/actions/runs/52012942942) exposed a stale expectation. The production probe also still used port 18420 after the move to 19420. Keep the loopback and port checks. |
| [Controller key and share expiry type checks](../src/lib/controller/pairing-store.ts) | [PR #6](https://github.com/soyrex/monitter/actions/runs/52009356112) found widened key buffers and nullable expiry. Keep the Svelte check. |
| [Owner relay handoff](../scripts/owner-relay-ui-test.mjs) | An [iPhone push](https://github.com/soyrex/monitter/actions/runs/48767216625) missed the owner snapshot after approval. The next revision selected the authenticated bridge after navigation and [passed](https://github.com/soyrex/monitter/actions/runs/48767809038). |
| [Cached transcript selection](../desktop-gpui/src/chat_selection_tests.rs) | A local caret change broke same-pane selection. The test `pane_selection_stays_in_cached_transcript_and_changes_owner_on_new_gesture` caught empty selected text, and the repaired selection path passed on the development branch. |
| Short-draft upward scrolling, desktop development branch | A local regression test reproduced the history offset resetting to zero and tail following reattaching. Keep both motion settings when integrating that branch. These cases are outside this PR's base. |

## Other decisions

Three review agents covered backend Rust, web and scripts, and desktop clients. The default decision for unlisted first-party tests is **keep**. The reviewers used source searches and focused inspection. Only tests with a concrete reason for removal were cut. Vendored code, external services, manual device tests and opt-in benchmarks were outside the timed suite.

| Decision | Scope | Reason |
| --- | --- | --- |
| Delete | DraftPicker standalone unit script | All six examples ran local copies of filtering, wrapping or clamping. None imported the picker. The [Chromium test](../scripts/ui-draft-pickers-smoke.mjs) now uses the real component, enough options to enable search and the public fixture API. It checks filtering, wraparound, selection and focus in All activity. |
| Delete | Retired title subprocess source scan | The neighboring broker test calls the real service and checks its response. |
| Trim | Command guard and inventory | Remove the fake dispatch counter and the second working-tree check. Keep production guard checks, fixture baseline and all eight drift cases. |
| Trim | Hot UI and performance probes | Calling middleware and the timer already proves callability. Check actual start and end times instead of their primitive types. |
| Trim | Rename slash and MCP tests | Drop old spelling checks. Keep registration and routing, and check that an unlisted tool cannot reach its handler. |
| Trim | Watchdog and export shutdown | Wait directly for disconnection and insert 2,000 fixture events in one transaction. Retain the deadline and payload volume. |
| Keep | Idle collection | Exercise reconnection on macOS and reuse on platforms without process inspection. Restrict real PID inspection and dependent subagent retirement scenarios to macOS, where CI runs them. |
| Keep | Other security, history, rendering and workspace checks | Redaction, ownership, permissions, anchoring and interaction state are observable behavior. A failure alone does not establish a bad test. |

## What failed

For the 30 days ending 2026-12-26 22:12:32 UTC, GitHub recorded 22 PR runs across 13 PRs, 24 contract pushes and nine iPhone pushes. Each had one attempt. The median PR took 41.5 seconds from creation to completion. Only [one](https://github.com/soyrex/monitter/actions/runs/52015530687) completed successfully, in 413 seconds. The faster failures stopped before finishing the suite.

| First failing stage | PR runs | Finding |
| --- | ---: | --- |
| LAN inventory | 14 | The checker counted a nested native response match as a second LAN command. |
| Visitor sharing | 1 | The test still expected six legacy reads after the bridge switched to bounded reads. |
| Type checking | 1 | Three TypeScript errors. |
| WebKit | 2 | One history jump and one click timeout when entering channel history. |
| Rust | 3 | Mixed fixture and product failures, including a missing test home, stale catalog setup, the duplicate OMP entry and an outdated instruction snapshot. |

The LAN and visitor checks alone account for 15 of 22 PR runs blocked by incorrect checks. This is a conservative false-failure count. No same-revision reruns were available to estimate an intermittent CI failure rate. The 24 contract push failures comprised 23 LAN inventory failures and one visitor assertion. Two iPhone pushes failed. One encountered a packaging command error and the other exposed the owner relay issue above.

The local review covered 498 retained project builds, including 63 failures and one cancellation, plus test output in 293 project task histories. The counts exclude this audit’s own builds. Many failures came from type checks, compilation or setup. Repeated mentions of a failure in a transcript do not count as separate runs.

## Timing method

Run all eight test stages from the workflow, continuing after a failure. Time the command inventory, protocol, negative contract cases, controller, visitor, WebKit and Python checks with a monotonic clock. Add the Rust test runner's reported test time. Exclude one-time setup, type checking, the production Vite build and Rust compilation from the local test total. Compare GitHub wall time from workflow creation to completion on successful PR runs only.

Ten Linux ARM64 passes on `beec138` took 176.66 seconds median. The same 25 Rust tests and four other stages failed every time. WebKit failed at two different assertions. During the audit [PR #6](https://github.com/soyrex/monitter/pull/6) fixed the inventory, catalog, fixture and anchor problems. Its successful revision `7a7f4ec` and the merge `fa62414` have identical source trees. Three control runs on that tree took 176.81 seconds median. The same 17 Linux tests failed in each run because they assumed macOS process inspection.

The hosted Rust step took 268 of 413 seconds, including 85.19 seconds inside the test runner. For the disposable CI runner, disable test debug symbols and incremental compilation while keeping debug assertions. Use four test threads instead of two. Linux measurements use a warm Cargo target and exclude compilation, so they measure test execution separately from the hosted build.

| Linux ARM64 | Runs | Median test time | Total test time | Rust passed / failed / ignored per run |
| --- | ---: | ---: | ---: | ---: |
| Initial main, two threads | 10 | 176.66 s | 1,768.19 s | 1,052 / 25 / 15 |
| Merged base, two threads | 3 | 176.81 s | 528.59 s | 1,060 / 17 / 15 |
| This change, four threads | 10 | 98.20 s | 989.27 s | 1,063 / 0 / 15 |

All eight stages passed on all ten comparison runs. The median fell 44.5% against the merged base. This comparison includes the thread change and Linux platform corrections. Thirteen process inspection cases still run on macOS and four cases now verify the fallback on Linux. No Rust test alternated between passing and failing within a revision. The separate Chromium picker smoke test also passed ten times.
