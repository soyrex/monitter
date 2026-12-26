# Monitter agent guide

## Canonical desktop and mobile boundary

The GPUI application in `desktop-gpui/` is the only current desktop app. It is
developed and released from the canonical `main` branch. The names `GPUI`,
`build:gpui`, `Monitter GPUI.app`, and `Monitter GPUI Server.app` are retained
legacy names for the default desktop product; they do not identify an
experimental branch or an alternative desktop app.

Tauri/Svelte is retained for iOS, Android, and mobile/shared web surfaces. Do
not use the Tauri desktop commands or `/Applications/Monitter.app` when asked
to change, build, install, launch, or verify the desktop app. The shared Rust
backend remains in `src-tauri/`.

Use `npm run check:gpui`, `npm run build:gpui`, and `npm run dev:gpui` for all
desktop development. `npm run build:gpui -- --release` packages the default
desktop GUI and its persistent server; a successful package build does not
install, restart, or runtime-verify them. Do not use legacy `build:mac`,
`install:mac`, `npm run tauri dev`, or `/Applications/Monitter.app` for desktop
delivery. See `desktop-gpui/LINUX.md` for Omarchy builds.

`/Users/alex/code/monitter` on `main` is the canonical source checkout. The
path `/Users/alex/code/monitter-gpui` may exist only as a host for the shared
`.toolchain` and `.cargo-target/gpui` caches referenced by build commands. It
must not be treated as a source checkout or as evidence of a separate GPUI
branch. Do not recreate `experiment/gpui-desktop`; its history is already in
`main`.
When adding a harness, update the GPUI desktop picker and applicable mobile clients.
Verify installed bundle identity before replacing it. Preserve live backend agents,
profiles and sessions; installs and restarts require session authorization.

Prefer retained GPUI entities, native focus/actions/input, virtualized lists and
typed Rust state. Keep execution/security authoritative in the Rust backend and
retain the mobile protocol. Track incomplete desktop features in
`desktop-gpui/parity.json`; source availability does not establish platform parity.

Track cache growth with `node scripts/gpui-disk.mjs`. Native commands share
`.cargo-target/gpui`. Preserve active builds and warm caches; reclaim only idle,
regenerable owned artifacts under disk pressure. Preserve user data and rollback copies.

Monitter is a GPUI desktop workspace for real CLI and ACP agents. The desktop runs the agents locally or over SSH; mobile and shared browser clients connect to that desktop. macOS is the primary tested desktop platform. Do not edit the unrelated CME checkout.

## Project map

- `src/routes/` contains the SvelteKit entry points for the desktop, mobile web view, and shared view.
- `src/lib/components/` contains Svelte UI components; `src/lib/` also holds UI state, the native/LAN bridge, and canonical TypeScript shapes in `types.ts`.
- `src-tauri/src/` contains the Rust authority for persistence, Tauri commands, harness execution, ACP, collaboration, SSH/LAN access, and permissions. `src-tauri/permissions/` contains Tauri capability grants.
- `mobile-ios/` and `mobile-android/` are paired controllers. `share-web/` is the shared browser client. `relay-cloudflare/` and `deploy/relay/` contain optional relay code and deployment material.
- `docs/CONTRACT.md` defines the frontend/backend protocol. `design/reference.html` is the visual reference; `design/` holds supporting styles. `scripts/` contains build and focused verification tools.

## Code choices and boundaries

- Use **Rust** for native services, process and filesystem access, persistence, and security decisions. Use **GPUI + Rust** for the desktop UI and **Svelte 5 + SvelteKit + TypeScript** for mobile and web UI, with Vite/npm for development. Follow existing patterns before introducing another framework or dependency.
- Read `docs/CONTRACT.md` and `src/lib/types.ts` before changing data exchanged across the frontend/backend boundary. Keep Rust serde fields and TypeScript fields aligned, use camelCase JSON, Unix millisecond timestamps, and UUID string IDs as the contract specifies. Update the contract when behavior or commands change.
- The Rust backend is authoritative for task and agent state. Use the existing bridge and scoped Tauri/LAN permissions; do not move privileged operations into the renderer or widen remote access for UI convenience. Keep errors visible.
- Preserve users' CLI authentication, configuration, native sessions, transcripts, and data. Use real installed harnesses, starting with Codex; never fabricate working agents, conversations, progress, usage, host connections, or model replies.
- Match `design/reference.html` where applicable and retain configurable accent plus light and dark themes. Keep mobile and shared-client permissions appropriate to their roles.
- Do not overwrite unrelated edits. Inspect Git status before editing; use an isolated worktree for substantial or risky changes when the main checkout is dirty.

## Delegation and model cost

- Delegate independent, bounded work when it saves time and the parent can make useful progress alongside it. Handle small or sequential work directly. **For every subagent, choose the least expensive available model and route that can reliably do the assigned task**; raise capability only when complexity or observed results justify it.
- For built-in Codex agents, prefer Luna for extraction, codebase lookups, and focused checks; Terra for implementation and harder investigation; Sol for complex architecture or synthesis. These are starting points, not fixed requirements. Use a stronger model when the lower-cost choice has failed or would create material rework.
- Monitter's collaboration MCP may expose agents from other providers. When available and authorized, consider those agents alongside built-in subagents. Compare likely total cost, capability, latency, tool access, and data scope; do not assume a provider is cheaper based only on its name or a stale price. Do not install, subscribe, buy credits, or change provider settings merely to delegate.
- When availability on a shared provider account is uncertain, send one small part of the actual work first. Confirm a model result before launching more tasks on that account. Reuse a recent successful turn when available. Skip synthetic probes.
- On an explicit quota or plan-limit error, pause new delegations on that account until there is evidence of recovery. Check which tasks already returned work, continue locally or through an authorized available route, and preserve the original request ID when retrying an ambiguous submission. Do not retry a whole batch or enable paid fallback.
- Give each delegate a self-contained brief with the objective, relevant paths/evidence, authorization, file or responsibility ownership, and expected output. Prefer `fork_turns="none"` when sufficient. Tell editing agents that others share the checkout and that they must preserve others' changes. Reuse an existing agent for related follow-ups and avoid repeating completed investigation.
- Keep delegation permissions scoped. Review results and verify important claims before integrating them. A successful ACP handshake alone does not prove an authenticated, working model turn.

## Working and verification

### Temporary Codex command-runner workaround

Until the process-reaping issue is verified fixed, use `tty: true` for Codex
`exec_command` calls, including those made through Code Mode. On 2026-10-25,
non-PTY commands in long-lived Monitter Codex workers finished but remained
zombies with nonterminal tool sessions; equivalent PTY commands were reaped.
Fresh isolated workers did not reproduce the leak, so do not assume a version
upgrade alone fixes it. Preserve live workers and backend sessions; do not kill
or restart them merely to clear zombies. Record an observed exit code before
releasing a build reservation.


- In a tight edit loop, run the smallest test that exercises the change before reserving a shared build. For an OpenUI chart edit, for example, use `node --test desktop-gpui/openui/charts.test.mjs`. For native changes, group related test filters into one compatible Cargo invocation. Reuse a test binary only when the source, dependencies, target, toolchain, profile and features still match.
- Batch related edits into one full verification pass when they share the same inputs and target. Keep separate builds for different worktrees or feature sets. Run the required integration, packaging and runtime checks on the final revision. Record the revision, commands and outcome so peers can reuse valid evidence. A focused check alone does not establish platform parity.
- When the queue is busy, do independent checks while waiting. Recheck at a meaningful transition or after a bounded backoff. If a queue read exceeds the response limit, avoid repeating the same read in a loop and use the authorized owner view or ask the coordinator for current reservations. Never infer that a missing response means the resource is free.
- Use `npm ci` for a clean dependency install. `npm run check` checks Svelte/TypeScript; `npm run build` builds the web assets; `cargo test --manifest-path src-tauri/Cargo.toml` runs Rust tests. Choose focused tests from `scripts/` for the changed behavior, then broaden only for a concrete remaining risk.
- `npm run dev:gpui` runs the desktop app. `npm run dev` is a browser design preview and does not run native agents. Tauri and `dev:app-ui` workflows apply only to retained mobile/web surfaces and are not desktop verification.
- Do not purchase or provision paid services. A specific transaction requires Alex's explicit approval of vendor/account, total price and currency, term, and recurring charges before any charge or commitment; research or setup approval is not purchase approval.

## Experimental preview lifecycle authorization

Alex has authorized this agent to own experimental preview launches and restarts for development and verification. This supersedes the earlier requirement to ask before restarting the preview. Verify the exact experimental executable before stopping it. Production Monitter, mobile/shared clients, profiles, and unrelated processes remain protected.
