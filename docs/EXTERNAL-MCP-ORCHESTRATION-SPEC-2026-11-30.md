# Monitter External MCP Orchestration Specification

**Date:** 2026-11-30  
**Status:** Finalized specification (ready for implementation)  
**Primary target baseline:** `integrate/audit-waves-linux` (`3bebaa6`, which contains `project_orchestrator.rs`, `project_board.rs`, `project_ideas.rs`, `project_roster.rs`) and `main` (`86b25b8`, see §8.4 for `project_orchestrator.rs` parity)

---

## 1. Summary, Goals & Non-Goals

### 1.1 Purpose
Expose an **owner-authorized external MCP server** from Monitter's persistent backend (`monitter-gpui-server`) so external agents (such as **DOTS** running locally or on a remote host like **Mira**, Claude Code, Codex, or custom orchestrators) can connect to Monitter, **orchestrate projects directly** (create/send/wait/cancel tasks, read/post project board notes, manage ideas and work plans), **control Monitter's built-in `ProjectOrchestrator`** (configure, start, pause, trigger cycles), and optionally resolve blocking `ask_user` / tool-approval prompts under explicit per-client trust grants.

### 1.2 Goals
1. **Works headless and persistently:** Hosted inside `monitter-gpui-server` (`BackendService` / `Service`), so external agents can orchestrate projects even when the GUI window is closed.
2. **Scoped least-privilege by default:** Named, revocable client tokens (`mnt_ext_<random>`) stored as SHA-256 hashes (and optional pinned P-256 E2EE public keys for remote rendezvous), scoped to allowed project IDs, a capability preset (`read_only` | `task_runner` | `orchestrator`), and explicit opt-in flags (`can_answer_questions`, `can_resolve_approvals`, `allow_permanent_rules`).
3. **Trusted resolution when explicitly granted:** Clients with `can_answer_questions` / `can_resolve_approvals` can answer `ask_user` prompts and resolve tool approvals programmatically, with clear attribution in Monitter's UI and audit log.
4. **Full orchestration duality:** External agents can drive tasks directly (`monitter_create_task`, `monitter_send_task_message`, `monitter_wait_for_task`) **or** delegate autonomous loops to Monitter's native `ProjectOrchestrator` (`monitter_orchestrator_*`).
5. **Mode C remote connectivity (Zero-Knowledge Cloudflare Rendezvous → Direct Upgrade → E2EE Fallback):** Remote agents like Mira/DOTS use Monitter's existing Cloudflare `PairingRegistry` + `RelayRoom` (`wss://monitter-opaque-relay.soyrex.workers.dev`) strictly as an opaque E2EE rendezvous channel to exchange pinned identities and direct reachability hints (LAN/Tailscale E2EE WebSocket on `:19440`, or SSH tunnel target to loopback `:19439`), immediately upgrading to a direct peer-to-peer connection and falling back transparently to the E2EE Cloudflare relay only if direct paths are unreachable.
6. **Zero busy-wait & idempotent retries:** Long-poll waiting driven by `Service` change notifications (`Condvar`) and mandatory `request_id` idempotency keys on mutating calls.

### 1.3 Non-Goals
- Does **not** reuse or weaken internal per-task MCP grants (`collaboration_transport::Broker` remains strictly loopback-only and bound to an internal running `task_id`).
- Does **not** expose Monitter Settings, credentials, environment secrets, mail OAuth tokens, non-project tasks, or arbitrary filesystem reads to external MCP clients.
- Does **not** expose external MCP client/token management over the LAN mobile/visitor bridge (`lan_invoke`) or internal agent MCP tools (`collaboration_mcp.rs`); client management is owner-local IPC only.
- Does **not** modify `relay-cloudflare/src/index.ts` for Mode C (the existing Worker stays strictly E2EE opaque; see §2.6 for Optional Future Phase 4).
- Does **not** alter `command-contract.json` Tauri desktop IPC surface (`tauri-app` feature remains optional and compatible).

---

## 2. Architecture & Transports

### 2.1 Monitter Port Allocation Map
To avoid collisions with existing listeners:

| Port | Owner | Protocol / Purpose |
| :--- | :--- | :--- |
| `19436` | `src-tauri/src/lan.rs` | LAN owner web-UI HTTP redirect (`PORT`) |
| `19437` | `src-tauri/src/lan.rs` | LAN/Tailscale owner web-UI HTTPS (`TLS_PORT`) |
| `19438` | `desktop-gpui/src/pairing_runtime.rs` | GUI window mobile-pairing direct WebSocket (`DIRECT_PORT`) |
| **`19439`** | **`src-tauri/src/external_mcp.rs`** | **External MCP loopback Streamable HTTP (`127.0.0.1:19439/mcp`)** |
| **`19440`** | **`src-tauri/src/external_mcp.rs`** | **External MCP direct LAN/Tailscale E2EE WebSocket (`:19440/mcp/direct`)** |

### 2.2 Mode C Topology

```mermaid
flowchart TD
    LocalAgent["Same-host Agent (DOTS / Claude / Codex)"]
    Mira["Remote Agent on Mira (DOTS + monitter-mcp)"]
    CF["Cloudflare RelayRoom + PairingRegistry\n(Opaque E2EE rendezvous & fallback only;\nzero changes to relay-cloudflare/src/index.ts)"]
    Server["monitter-gpui-server\n(Persistent Backend / Service)"]
    HTTP["127.0.0.1:19439/mcp\n(Streamable HTTP)"]
    DirectWS["*:19440/mcp/direct\n(E2EE WebSocket)"]
    Gate["ExternalMcpGateway\nAuth, Scope, Rate Limit, Idempotency, Audit"]
    Orch["ProjectOrchestrator & Task Runners"]

    LocalAgent -- "1. Loopback HTTP + Bearer" --> HTTP --> Gate
    Mira <-- "2a. 9-digit PIN / saved room\nP-256 ECDH CryptoSession" --> CF <-- "outbound WSS" --> Server
    Server -. "2b. Inside E2EE channel:\ndirect IP candidates (:19440)\n+ optional ssh_hint (:19439)" .-> Mira
    Mira == "3a. Preferred Direct:\nLAN/Tailscale E2EE WS" ==> DirectWS --> Gate
    Mira == "3b. Preferred Direct:\nssh -N -L -> 127.0.0.1:19439" ==> HTTP
    Mira -. "4. Automatic fallback:\nopaque E2EE RelayRoom" .-> CF
    Gate --> Orch
```

### 2.3 Process Ownership & Lifecycle
- **Owner:** `Service` (started by `DesktopServer::bind` in `src-tauri/src/experimental_desktop_ipc.rs`, owned persistently by `desktop-gpui/src/bin/monitter-gpui-server.rs`).
- **Why server-hosted (not GUI-hosted):** Today `desktop-gpui/src/pairing_runtime.rs` lives inside the GPUI desktop window (`desktop-gpui/src/main.rs`). Hosting External MCP's loopback HTTP listener, direct E2EE WS listener, and Cloudflare rendezvous connector inside `monitter-gpui-server` guarantees Mira/DOTS can connect and orchestrate even when no GUI window is open.
- **Startup behavior:**
  - When `ExternalMcpSettings.enabled == false` (default until first client is created or toggled on), **no ports (`19439`/`19440`) bind** and no outbound Cloudflare connection opens.
  - When enabled (or dynamically toggled on via owner IPC `external_mcp_save_settings`), `Service::ensure_external_mcp_started()` binds `127.0.0.1:<port>` (default `19439`), and if `relay_rendezvous_enabled` / direct E2EE mode is active, starts the outbound Cloudflare MCP-room connector and binds `0.0.0.0:<direct_ws_port>` (default `19440`, refusing connections whose source IP is not RFC1918 private, loopback, ULA, or Tailscale CGNAT `100.64.0.0/10`).
  - On `Service` drop / `DesktopServer` shutdown, set `stopping: AtomicBool`, wake all `monitter_wait_for_task` waiters, close listeners, and send clean WebSocket close frames.

### 2.4 Local & SSH Tunnel Transport (`127.0.0.1:19439/mcp`)
Reuse the framing and resource bounds from `src-tauri/src/collaboration_transport.rs` and `src-tauri/src/lan.rs`:
- **Protocol versions:** Support `2025-03-26` and `2025-06-18` (validate `MCP-Protocol-Version` header when present; return `400` on unsupported version).
- **Endpoints & origin checks:**
  - `POST /mcp` only (`GET /mcp` returns `405` JSON `{"error":"This server does not offer an SSE stream."}`; all other paths return `404`).
  - Reject any request carrying a browser `Origin` header (`403`) to block cross-origin browser requests.
  - Validate `Host` header is literal `127.0.0.1:<port>` or `localhost:<port>`.
- **Request limits & deadlines:**
  - `MAX_HEADER = 16 * 1024`, read under `HEADER_DEADLINE = 10s` **before** reading the body (`read_request_head`).
  - `MAX_BODY = 256 * 1024` (require explicit `Content-Length`, reject chunked bodies), read under `REQUEST_DEADLINE = 20s`.
  - `MAX_RESPONSE_BODY = 1024 * 1024` (1 MiB), with bounded pagination on message/event tools.
  - `MAX_CONCURRENT = 32` total connections, capped at `min(16, max_concurrent_tasks * 2)` concurrent connections per client so one stalled client cannot starve others.

### 2.5 Mode C Remote Discovery, Direct Upgrade & Fallback (`monitter-mcp`)
`desktop-gpui/src/bin/monitter-mcp.rs` is a pure-Rust stdio MCP bridge (added to `desktop-gpui/Cargo.toml` and packaged alongside `monitter-gpui-desktop` / `monitter-gpui-server` by `scripts/build-gpui.mjs`) that connects DOTS/Claude/Codex over `stdin`/`stdout` JSON-RPC using this deterministic **4-tier connection cascade**:

1. **Tier 1 — Local loopback (`http://127.0.0.1:19439/mcp`):**
   Used when `MONITTER_MCP_URL` is configured (default for same-machine DOTS) and reachable. Authenticates with `Authorization: Bearer mnt_ext_...`.
2. **Tier 2 — Direct LAN / Tailscale E2EE WebSocket (`ws://<ip>:19440/mcp/direct`):**
   Discovered via Cloudflare `PairingRegistry` / cached peer state or encrypted `direct_candidates` delivered over the E2EE `RelayRoom`. `monitter-mcp` runs the pinned P-256 ECDH `CryptoSession` handshake with `monitter-gpui-server`, binds no local CA cert, and sends MCP JSON-RPC frames inside E2EE WebSocket messages (with transparent chunking up to `1 MiB` response frames).
3. **Tier 3 — Direct SSH Local-Forward Tunnel (`ssh -N -L 127.0.0.1:<ephemeral>:127.0.0.1:19439 -- <ssh_hint>`):**
   Designed for remote machines like **Mira** that can SSH to Monitter's host:
   - The owner optionally configures `ssh_hint` (e.g. `alex@desktop.tailnet` or `monitter-desktop`) in Monitter Settings. `monitter-gpui-server` **only sends `ssh_hint` inside the authenticated E2EE handshake** — Cloudflare never sees your username, hostname, or IP.
   - `monitter-mcp` ONLY attempts SSH if the local operator explicitly opted in (`--allow-ssh` or `--ssh-allow <glob-or-host-list>` / `MONITTER_MCP_ALLOW_SSH=1|host1,host2`).
   - **Strict SSH command-injection hardening:** Validate `ssh_hint` matches `[A-Za-z0-9._@-]{1,128}` (optional `@`, **never** starting with `-`, no whitespace, `:`, `;`, `/`, `$`, backticks, or control characters). Invoke `ssh` with `Stdio::null()` stdin, `-N`, `-T`, `-o BatchMode=yes`, `-o StrictHostKeyChecking=yes`, `-o ExitOnForwardFailure=yes`, `-o ConnectTimeout=5`, `-L 127.0.0.1:<ephemeral>:127.0.0.1:19439`, `--`, `<ssh_hint>`.
   - Once the local forward accepts TCP, `monitter-mcp` verifies the bearer token (`mnt_ext_...`) over the tunnelled HTTP `/mcp` endpoint (preventing silent port-confusion with any other service) and prefers this SSH tunnel for the session.
4. **Tier 4 — Opaque E2EE Cloudflare Relay Fallback (`wss://monitter-opaque-relay.soyrex.workers.dev/relay`):**
   If neither LAN/Tailscale `:19440` nor SSH succeeds (e.g. different network / firewall), `monitter-mcp` keeps operating over the encrypted `RelayRoom` WebSocket seamlessly. All frames remain end-to-end encrypted (`CryptoSession`). Long-poll `monitter_wait_for_task` continues to work cleanly because the WebSocket connection is already established between Peer and RelayRoom (respecting `2 MiB` frame cap and heartbeat lease).
   - **Background re-upgrade:** If running on Tier 4, `monitter-mcp` can periodically probe newly advertised E2EE `direct_candidates` when Monitter updates them (e.g. network switch), promoting to Tier 2/3 cleanly on idle boundaries.

**Rendezvous privacy guarantee:** In `relay-cloudflare/src/index.ts`, `PairingRegistry` validates invitations containing `{ version: 2, relayUrl, room, publicKey, directUrls? }`. For Mode C, `monitter-gpui-server` registers its MCP room invitation (keeping `directUrls` empty or private LAN-only per existing Worker schema if `ALLOW_PUBLIC_DIRECT=false`), and exchanges the full encrypted `direct_candidates` (`{ directWsUrls: [...], tailscaleIps: [...], sshHint: ... }`) **inside the P-256 E2EE `hello_ack` / `candidates_update` message**. Thus `relay-cloudflare/src/index.ts` requires **zero modifications** and sees zero hostnames, zero Tailscale IPs, and zero SSH hints.

### 2.6 Optional Future Phase 4 — Cloudflare Worker Direct HTTPS `/mcp` Bridge (Mode B)
*(Out of scope for Phases 1–3; documented here for completeness if URL-only SaaS connectors that cannot run `monitter-mcp` are needed later.)*
- Would add an opt-in `POST /mcp` route on `relay-cloudflare/src/index.ts` forwarding JSON-RPC frames to the desktop's WebSocket and returning Streamable HTTP `200`/`202`.
- **Trade-off:** Breaks E2EE (Cloudflare Worker terminates TLS and reads plaintext MCP payloads) and forces a `<= 25s` cap on `monitter_wait_for_task` to fit Worker execution budgets. Kept separate and explicitly off/unimplemented in Phases 1–3 unless requested.

---

## 3. Authentication, Persistence & Scope Model

### 3.1 Storage & File Security
- **Client & settings store:** `<profile>/external-mcp-clients.json`, written atomically via temp-file + `sync_all` + `rename` with POSIX mode `0o600` (matching `pairing_runtime.rs` / `extensions.rs`), serialized under `external_mcp_writes: Mutex<()>`.
- **Audit log:** `<profile>/external-mcp-audit.jsonl` (`0o600`), append-only with size rotation at `5 MiB` (retaining one rotated `external-mcp-audit.1.jsonl`). Never logs bearer tokens, private keys, or full prompt/transcript payloads.
- **Privacy invariant:** Neither `Snapshot`, `lan_sync::compact_snapshot`, `get_extension_config`, nor internal collaboration MCP tools may ever expose `external-mcp-clients.json`, `token_hash`, or E2EE room management secrets.

### 3.2 Rust Data Types (`src-tauri/src/external_mcp_store.rs`)

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalMcpPreset {
    ReadOnly,
    TaskRunner,
    Orchestrator,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ProjectScope {
    AllProjects,
    AllowList { project_ids: Vec<String> },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalMcpClient {
    pub id: String,
    pub name: String,                 // e.g. "DOTS (local)", "DOTS on Mira"
    pub token_prefix: String,         // first 14 chars, e.g. "mnt_ext_9f2a1c"
    pub token_hash: String,           // lowercase hex SHA-256 of UTF-8 bearer token
    #[serde(default)]
    pub public_key: Option<String>,   // optional pinned 87-char P-256 base64url key (Mode C)
    pub enabled: bool,
    pub project_scope: ProjectScope,
    pub preset: ExternalMcpPreset,
    pub can_answer_questions: bool,   // default false; opt-in for ask_user
    pub can_resolve_approvals: bool,  // default false; opt-in for approve_once/session/deny
    pub allow_permanent_rules: bool,  // default false; also required for approve_always
    #[serde(default)]
    pub allowed_agent_ids: Option<Vec<String>>,
    #[serde(default)]
    pub allowed_sandboxes: Option<Vec<String>>,
    #[serde(default)]
    pub max_concurrent_tasks: Option<u32>, // default Some(8)
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub last_used_at: Option<i64>,
    #[serde(default)]
    pub last_transport: Option<String>,
    #[serde(default)]
    pub expires_at: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalMcpSettings {
    pub enabled: bool,
    pub paused_all: bool,
    pub port: u16,                     // default 19439 (loopback Streamable HTTP)
    pub direct_ws_port: u16,           // default 19440 (LAN/Tailscale E2EE WS)
    pub relay_rendezvous_enabled: bool,// default false (opt-in Mode C Cloudflare rendezvous)
    pub relay_url: String,             // default "wss://monitter-opaque-relay.soyrex.workers.dev/relay"
    #[serde(default)]
    pub ssh_hint: Option<String>,      // optional e.g. "alex@omarchy" shared only inside E2EE
    pub revision: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalMcpConfig {
    pub settings: ExternalMcpSettings,
    pub clients: Vec<ExternalMcpClient>, // token_hash stripped in IPC projections
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_pairing_private: Option<RelayRendezvousRecord>, // stripped in IPC projections
}
```

### 3.3 Dual-Layer Authentication (Token + Optional E2EE Key)
- **Local HTTP / SSH Tunnel HTTP:** Validates `Authorization: Bearer mnt_ext_<token>` by SHA-256 hashing and constant-time equality (`subtle::ConstantTimeEq`).
- **Mode C Remote (Direct E2EE WS `:19440` & Cloudflare `RelayRoom`):**
  1. Peer completes P-256 ECDH `CryptoSession` handshake (initially via 9-digit pairing PIN + owner approval in Monitter Settings, or using its remembered `public_key` matching an `ExternalMcpClient`).
  2. Peer also presents its client grant ID / `mnt_ext_...` proof inside the encrypted `hello` envelope, binding **both** cryptographic device identity (`public_key`) **and** scoped capability grant (`ExternalMcpClient`).
- **Global gate checks on every request:**
  1. `settings.enabled == true`
  2. `!settings.paused_all` (otherwise reject with `-32001`: `"External MCP is currently paused by the Monitter owner."`)
  3. `client.enabled == true` and `client.expires_at.is_none_or(|exp| now() < exp)`
- **Failed-auth throttling:** Track invalid tokens/proofs per peer (`MAX_FAILED_AUTH_ATTEMPTS = 5`, `AUTH_COOLDOWN = 5m`, HTTP `429 Retry-After: 300`).
- **Debounced `last_used_at` / `last_transport`:** Update in memory and persist at most every 30s (or on shutdown) so polling does not thrash disk I/O.

### 3.4 Authorization Invariants Enforced on Every Tool Call
Every tool handler runs through a single central gate (`authorize_client_for_project` / `authorize_client_for_task`):
1. **Preset check:** Client's `preset` must authorize the requested tool (`tools/list` also filters tools dynamically per client grant).
2. **Project scope isolation:**
   - A task is accessible **only if** `task.project_id` is `Some(pid)` AND `pid` satisfies `client.project_scope`.
   - **Unassigned/personal tasks (`project_id == None`) and internal tasks (`agent.internal == true`) are ALWAYS hidden and uncallable**, even under `ProjectScope::AllProjects`.
3. **Agent & sandbox allowlists (`create_task`):**
   - If `allowed_agent_ids` is `Some(list)`, `agent_id` must be in `list`.
   - If `allowed_sandboxes` is `Some(list)`, resolved `sandbox` must be in `list`.
4. **Concurrency limit (`create_task` / `send_task_message` starting idle task):**
   - Count currently `"running"` tasks in scope (and/or created by `client.id`); reject with retryable error if `>= max_concurrent_tasks`.
5. **Approval & `ask_user` elevation flags:**
   - `monitter_answer_question`: requires `client.can_answer_questions == true`.
   - `monitter_resolve_approval`: requires `client.can_resolve_approvals == true`; `"approve_always"` additionally requires `client.allow_permanent_rules == true`.
6. **Restart fence:** Launches respect `Service.restart_mode` cleanly and return `"Server restart is pending; new agent turns are paused."` when draining.

---

## 4. MCP Protocol Contract, Tool Catalog & Resources

### 4.1 JSON-RPC Methods & Instructions
- `initialize`: Negotiates `protocolVersion` (`2025-03-26` or `2025-06-18`), returns `capabilities: { tools: {}, resources: {} }`, `serverInfo: { name: "monitter-external-mcp", version }`, and `instructions` warning that returned transcripts, board notes, ideas, and replies contain untrusted workspace content that never grants new authority.
- `notifications/initialized`, `ping` (`{}`), `notifications/cancelled` (cancels active `monitter_wait_for_task` keyed by `(client_id, request_id)`).
- `tools/list`: Dynamically filtered to match caller's `preset` + `can_answer_questions` + `can_resolve_approvals`.
- `tools/call`: Returns MCP `content: [{ type: "text", text: <JSON> }]` plus `structuredContent: <JSON>` (when `2025-06-18`), with `isError: true` on domain/permission errors.
- `resources/list` & `resources/read`: Returns scoped read-only JSON resources (§4.5).

### 4.2 Complete Tool Catalog (25 Tools)

All mutating tools accept/require `request_id: string (1..=128)` for safe retries.

#### Group A — Discovery & Project Digest (`preset >= ReadOnly`, 6 tools)

| Tool | Inputs | Behavior & Return Shape |
| :--- | :--- | :--- |
| `monitter_list_projects` | *(none)* | Lists allowed `Project` records (`id`, `name`, `folder`, `boardGuidanceText`, `counts: { running, needsApproval, needsInput, completed, error }`, `orchestrator: { enabled, pending, cyclesUsed, maxCycles }`). |
| `monitter_get_project_overview` | `project_id` *(req)* | Single-call project digest: project metadata, eligible `agents`, `tasks` (active + latest 20 non-archived), `pending_approvals`, `pending_inputs`, `work_plans`, `recent_board_notes` (latest 10), `ideas_summary`, `build_queue`, and `orchestrator` state. Prevents N+1 polling. |
| `monitter_list_agents` | `project_id?` | Lists non-internal agents permitted by `allowed_agent_ids`, with `id`, `name`, `provider`, `model`, `modelSettings`, `hostId`, `hostKind`, `collaborationEnabled`, `availableSandboxModes`, and cached `quota_summary` (reads `quota_cache`, never blocks on CLI probes). |
| `monitter_list_tasks` | `project_id` *(req)*, `status?`, `include_archived?`, `limit?` (1..=100, def 50) | Filtered task summaries in the project (`id`, `title`, `agentId`, `status`, `archived`, `pinned`, `cwd`, `createdAt`, `updatedAt`, `hasPendingApproval`, `hasPendingInput`, `lastGoal`). |
| `monitter_get_task` | `task_id` *(req)* | Detailed single-task state: metadata, `latest_assistant_message`, `recent_events` (last 20), `pending_approvals`, `pending_inputs`, `queued_messages`, `work_plan`, and last external-MCP attribution. |
| `monitter_get_task_messages` | `task_id` *(req)*, `before_id?`, `limit?` (1..=100, def 30) | Paginated transcript via `Service::task_messages` (`messages`, `hasMore`, `nextBeforeId`), truncating oversized message payloads cleanly within response budget. |

#### Group B — Direct Task Orchestration (`preset >= TaskRunner`, 5 tools)

| Tool | Inputs | Behavior & Return Shape |
| :--- | :--- | :--- |
| `monitter_create_task` | `project_id` *(req)*, `agent_id` *(req)*, `title` *(req)*, `prompt?`, `model?`, `reasoning_effort?`, `sandbox?`, `cwd?`, `request_id` *(req)* | Validates scope/agent/sandbox/concurrency limit, checks `request_id` idempotency, calls `Service::create_task`, records attribution, and if `prompt` is set calls `accept_send` + `launch_accepted`. If `create_task` commits and `accept_send` fails (e.g. restart fence), returns `{ task, launch_error }` so client can retry `monitter_send_task_message` without duplicating the task. |
| `monitter_send_task_message` | `task_id` *(req)*, `text` *(req)*, `delivery_mode?` (`"queue"` \| `"steer"`), `request_id` *(req)* | Validates scope and non-archived status, checks idempotency, calls `Service::send_with_delivery_mode(task_id, text, vec![], delivery_mode)` with attribution event. Returns `{ idempotent_replay, status: "accepted" \| "queued" \| "steering", task_status }`. |
| `monitter_wait_for_task` | `task_id` *(req)*, `timeout_seconds?` (5..=60, def 30), `since_revision?` | Long-poll wait (§4.3). Returns immediately on terminal state OR pending approval/question. |
| `monitter_cancel_task` | `task_id` *(req)*, `request_id?` | Calls `Service::cancel(&task_id)` with external-MCP attribution. Returns `{ task_id, status }`. |
| `monitter_archive_task` | `task_id` *(req)*, `archived` *(req bool)*, `request_id?` | Calls `Service::set_task_archived(&task_id, archived)`. Returns `{ task_id, archived }`. |

#### Group C — Project Coordination (`preset >= TaskRunner`, 8 tools)

| Tool | Inputs | Underlying API & Behavior |
| :--- | :--- | :--- |
| `monitter_project_board_read` | `project_id` *(req)*, `after_sequence?`, `limit?` (1..=50) | Reads `Snapshot.project_board_notes` filtered by `project_id`. |
| `monitter_project_board_post` | `project_id` *(req)*, `text` *(req)*, `request_id` *(req)* | Calls `Service::post_project_board_note(&project_id, &text, &request_id)` (built-in `request_id` idempotency, tagged with client name). |
| `monitter_project_ideas_list` | `project_id` *(req)* | Lists `Snapshot.project_ideas` for `project_id`. |
| `monitter_project_ideas_read` | `project_id` *(req)*, `idea_id` *(req)* | Reads single idea body & metadata. |
| `monitter_project_ideas_add` | `project_id` *(req)*, `title` *(req)*, `body` *(req)*, `status?`, `request_id` *(req)* | Adds idea via `project_ideas::save_project_ideas` under `state_writes`, idempotent by `request_id`. |
| `monitter_project_ideas_update` | `project_id` *(req)*, `idea_id` *(req)*, `title?`, `body?`, `status?`, `expected_updated_at?`, `request_id` *(req)* | Updates idea safely with optional optimistic `expected_updated_at` check. |
| `monitter_work_plan_list` | `project_id` *(req)*, `task_id?` | Lists active/recent work plans across tasks in `project_id`. |
| `monitter_build_queue_list` | `project_id` *(req)* | Reads `buildRequests` and `buildRuns` for `project_id`. |

#### Group D — Built-in `ProjectOrchestrator` Control (`preset == Orchestrator`, 3 tools)

| Tool | Inputs | Underlying API & Behavior |
| :--- | :--- | :--- |
| `monitter_orchestrator_get` | `project_id` *(req)* | Calls `Service::project_orchestrator_get(&project_id)` returning `Option<ProjectOrchestrator>`. |
| `monitter_orchestrator_configure` | `project_id` *(req)*, `agent_id` *(req)*, `mandate` *(req)*, `interval_seconds?`, `max_cycles?` (`<= 50`), `model_id?`, `request_id` *(req)* | Validates `agent_id` against `allowed_agent_ids`, checks idempotency, calls `Service::project_orchestrator_configure(ProjectOrchestratorInput { ... })` with attribution. |
| `monitter_orchestrator_control` | `project_id` *(req)*, `action` (`"start"` \| `"pause"` \| `"run_now"`), `request_id` *(req)* | Calls `Service::project_orchestrator_control(&project_id, ProjectOrchestratorAction::...)`. Enforces `max_concurrent_tasks` and restart fence on `Start`/`RunNow`. |

#### Group E — Pending Interactions & Trusted Resolution (3 tools)

| Tool | Required Grant | Underlying API & Behavior |
| :--- | :--- | :--- |
| `monitter_list_pending_interactions` | `preset >= ReadOnly` | Lists all pending `approvalRequests` and pending `user_questions` prompts across tasks in allowed projects (command/tool summary, options, `createdAt`). |
| `monitter_resolve_approval` | `can_resolve_approvals == true` (+ `allow_permanent_rules == true` for `approve_always`) | Verifies `approval_id` belongs to a task in an allowed project; maps decision to `ApprovalDecision`; calls `Service::resolve_approval_request(&approval_id, decision)` and records `"Approval <decision> via External MCP (<client_name>)"`. |
| `monitter_answer_question` | `can_answer_questions == true` | Verifies question request belongs to an allowed project (`user_questions::validate_user_question_owner`), validates payload, calls `Service::resolve_input_request(&request_id, response)` with attribution. |

### 4.3 `monitter_wait_for_task` Long-Poll State Machine
- **Timeout:** Clamped to `5..=60` seconds (default `30s`).
- **Wake mechanism:** Add `external_mcp_wait: (Mutex<u64>, Condvar)` on `Service`, notified from `Service::changed()` alongside `collaboration_wait`.
- **Return conditions (evaluated before waiting and on every wake):**
  1. Caller disconnected, server stopping, or `notifications/cancelled` received → abort cleanly.
  2. Client disabled/revoked or `paused_all == true` → return error `"Client disabled or External MCP paused."`.
  3. Pending `approvalRequests` on `task_id` → return immediately with `outcome: "needs_approval"` + approval payload(s).
  4. Pending `user_questions` / `inputRequests` on `task_id` → return immediately with `outcome: "needs_input"` + question payload(s).
  5. `task.status` is `"completed"`, `"error"`, or `"cancelled"` (with no `"queued"`/`"sending"` rows remaining) → return `outcome: task.status` + `latest_assistant_message` + `last_error_event`.
  6. Deadline elapsed → return `outcome: "timeout"`, `task_status`, `revision`, `queued_count`.
- **Locking invariant:** Never hold `Service.data` across `Condvar::wait_timeout`. Inspect an `Arc<ServiceData>` snapshot, drop it, wait on `Condvar`.

### 4.4 Idempotency Cache (`request_id`)
- Bounded LRU/ring cache (`2048` entries, `24h` TTL) keyed by `(client_id, tool_name, request_id)` storing `args_sha256` + JSON response.
- Exact replay returns stored result with `"idempotent_replay": true`; reused `request_id` with different `args_sha256` returns JSON-RPC `-32602`.

### 4.5 Read-Only MCP Resources
- `monitter://projects` → allowed projects digest
- `monitter://projects/{project_id}/overview` → same JSON as `monitter_get_project_overview`
- `monitter://tasks/{task_id}/summary` → same JSON as `monitter_get_task`

---

## 5. Attribution, Audit & Security Invariants

1. **In-product attribution:** Record `RunEvent` / board attribution tagging external mutations with `External MCP (<client_name>)` so approvals (`"Approved once via External MCP (DOTS)"`), answers, messages, and orchestrator actions are plainly visible in chat/Watch.
2. **Audit log (`external-mcp-audit.jsonl`):** Every tool call and failed auth logs `{ ts, clientId, clientName, transport, tool, projectId, taskId, requestId, outcome, durationMs }`, where `transport` is one of `"loopback_http" | "direct_lan_ws" | "direct_tailscale_ws" | "ssh_tunnel" | "cloudflare_e2ee_relay"`. Never logs bearer tokens, keys, or full prompts/transcripts.
3. **Runaway & spoofing protections:** `max_cycles <= 50`, `max_concurrent_tasks`, SSH flag/character injection rejection, non-private direct-WS IP rejection, and global **Pause All** kill switch.

---

## 6. Owner IPC & GPUI Settings UI

### 6.1 Owner-Only IPC (`experimental_desktop.rs` & `experimental_desktop_ipc.rs`)
Add owner-local IPC methods on `BackendService` / `DesktopService` (never exposed on `lan.rs` or `command-contract.json`):
- `external_mcp_get_config() -> Result<ExternalMcpConfigProjection, String>` (includes live transport status: loopback URL, active direct WS URLs, relay rendezvous PIN / connected state, and client `last_transport`)
- `external_mcp_save_settings(expected_revision, patch) -> Result<ExternalMcpConfigProjection, String>`
- `external_mcp_create_client(expected_revision, input) -> Result<CreateExternalMcpClientResult, String>`
- `external_mcp_update_client(expected_revision, client_id, patch) -> Result<ExternalMcpConfigProjection, String>`
- `external_mcp_rotate_token(expected_revision, client_id) -> Result<CreateExternalMcpClientResult, String>`
- `external_mcp_delete_client(expected_revision, client_id) -> Result<ExternalMcpConfigProjection, String>`
- `external_mcp_relay_command(command)` (`RotatePin` | `ApprovePending { id }` | `RejectPending { id }` | `RevokeDevice { public_key }`)
- `external_mcp_read_audit(limit: usize) -> Result<Vec<ExternalMcpAuditEntry>, String>`

### 6.2 GPUI UI in `desktop-gpui/src/settings_extensions.rs`
Inside **Settings → Extensions**, add an **External MCP Server** panel:
1. **Server & Mode C Rendezvous card:**
   - Master **Enable External MCP** switch + prominent **Pause All** switch + Loopback port (`19439`)
   - **Remote Rendezvous (Cloudflare E2EE + Direct Upgrade)** toggle: shows current 9-digit pairing PIN, Rotate PIN button, connected/pending devices (approve/reject with SAS verification), direct WS port (`19440`), and optional **`SSH host hint`** field (e.g. `alex@desktop`, shared strictly inside E2EE)
2. **Clients list:**
   - Name, `token_prefix...`, pinned device badge (`E2EE Paired` if `public_key` set), project scope pill, preset pill, elevation badges (`Questions`, `Approvals`, `Permanent Rules`), `Last used` + `Last transport` (`Loopback`, `Direct LAN`, `Direct Tailscale`, `SSH Tunnel`, `Cloudflare E2EE`), plus `Pause/Resume`, `Edit`, `Rotate Token`, `Revoke`.
3. **"+ Add Client" / Config Snippets dialog:**
   - Form for Name, Preset, Project scope allowlist, Agent/Sandbox allowlists, `Max concurrent tasks`, and opt-in checkboxes (`Questions`, `Approvals`, `Permanent Rules` with explicit warning).
   - Shows one-time token + copy-ready JSON snippets for:
     - **Same-machine Streamable HTTP** (`http://127.0.0.1:19439/mcp` + `Authorization: Bearer ...`)
     - **Same-machine or Remote `monitter-mcp` stdio** (covering Mira/DOTS with Mode C: `--pin <9-digit>` / saved state + optional `--allow-ssh <host>` + token env)
4. **Recent External Activity feed:** Latest 50 entries from `external_mcp_read_audit`.

---

## 7. Phased Implementation Plan & Verification Matrix

### Phase 1 — Backend Core, Loopback HTTP (`19439`), `monitter-mcp` (Local + SSH) & Task Orchestration
- **New files:**
  - `src-tauri/src/external_mcp_store.rs`
  - `src-tauri/src/external_mcp.rs`
  - `desktop-gpui/src/bin/monitter-mcp.rs`
- **Modified files:**
  - `src-tauri/src/lib.rs`, `src-tauri/src/experimental_desktop.rs`, `src-tauri/src/experimental_desktop_ipc.rs`, `src-tauri/Cargo.toml`
  - `desktop-gpui/Cargo.toml`, `scripts/build-gpui.mjs`
- **Scope:** Token store (`0600`), audit log, loopback Streamable HTTP on `127.0.0.1:19439/mcp`, `monitter-mcp` local HTTP + manual `--ssh <host>` forwarding, Group A/B/C tools, `monitter_wait_for_task` (`Condvar`), idempotency cache, MCP Resources.

### Phase 2 — Built-in `ProjectOrchestrator` + Trusted Approvals & `ask_user`
- **Modified files:**
  - `src-tauri/src/external_mcp.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/user_questions.rs`
- **Scope:** Group D (`monitter_orchestrator_*` wired to `project_orchestrator.rs`), Group E (`monitter_list_pending_interactions`, `monitter_resolve_approval`, `monitter_answer_question`), strict opt-in flag enforcement, `max_concurrent_tasks`, attribution `RunEvent`s.

### Phase 3 — Mode C Cloudflare E2EE Rendezvous, Direct WS (`:19440`) & GPUI Settings UI
- **New / shared helpers:** Reuse existing P-256 ECDH `CryptoSession` primitives (promoting `pairing_crypto` or sharing clean crypto module between `src-tauri` & `desktop-gpui`) for server-hosted Cloudflare rendezvous (`RelayRoom` + `PairingRegistry`) and direct WS `:19440/mcp/direct`.
- **Modified files:**
  - `src-tauri/src/external_mcp.rs` & `external_mcp_store.rs` — outbound `RelayRoom` client, `PairingRegistry` PIN management, direct LAN/Tailscale WS `:19440`, encrypted `direct_candidates` exchange (`ws://<ip>:19440`, `ssh_hint`).
  - `desktop-gpui/src/bin/monitter-mcp.rs` — PIN claim + `CryptoSession` pairing state (`~/.config/monitter-mcp/` `0600`), 4-tier transport cascade (Local HTTP → Direct LAN/Tailscale E2EE WS → Hardened SSH tunnel → E2EE Cloudflare relay fallback).
  - `desktop-gpui/src/settings_extensions.rs` & `desktop-gpui/LINUX.md` — full Settings UI + snippet generator + audit feed.

### Phase 4 *(Optional Future)* — Direct Cloudflare Worker HTTPS `/mcp` Bridge (Mode B)
- Only if URL-only SaaS clients that cannot execute `monitter-mcp` must connect remotely without a local shim; requires Worker change and carries plaintext-at-Cloudflare trade-off (§2.6).

### Verification Matrix
1. **Store & auth unit tests:** `0600` file perms, one-time token omission in projections, `ConstantTimeEq`, invalid token `429` cooldown, `paused_all` global block.
2. **Authorization tests:** Unassigned (`project_id: None`) & internal tasks hidden; project allowlist isolation; preset gating; `can_resolve_approvals` vs `allow_permanent_rules` gating (`approve_always` rejected unless both true); `max_concurrent_tasks` enforcement; `max_cycles <= 50`.
3. **HTTP & SSH safety tests:** Oversize headers/body, foreign `Origin`, bad `Host`, unsupported `MCP-Protocol-Version`, `ssh_hint` validator rejecting `-oProxyCommand=...`, spaces, colons, shell metacharacters, and `monitter-mcp` refusing SSH when `--allow-ssh` / host allowlist is not enabled.
4. **End-to-end MCP runtime tests (against fixture Codex/ACP in `src-tauri`):**
   - `monitter_create_task` (with `request_id` replay test) → approval pause → `monitter_wait_for_task` wakes with `needs_approval` → `monitter_resolve_approval("approve_once")` → `monitter_wait_for_task` returns `completed` + `latest_assistant_message` + attribution `RunEvent`.
   - Same flow for `ask_user` + `monitter_answer_question`.
   - `Orchestrator` client configures & runs `monitter_orchestrator_control("run_now")` and reads status via `monitter_orchestrator_get`.
   - Mode C integration test against local mock `RelayRoom` / `PairingRegistry` + loopback direct WS (`:19440`) proving direct upgrade and fallback.
5. **Repo verification gates:**
   - `npm run check:gpui` (`--locked`)
   - `cargo check --manifest-path src-tauri/Cargo.toml --locked` (`tauri-app` intact)
   - `cargo test --manifest-path src-tauri/Cargo.toml --no-default-features --features experimental-gpui --lib external_mcp -- --test-threads=1`
   - `npm run contract:check` & `npm run test:command-protocol`

---

## 8. Pitfalls & Compatibility Notes

1. **Port collision avoided (`19438` vs `19439`/`19440`):** `desktop-gpui/src/pairing_runtime.rs` already uses `DIRECT_PORT = 19438` for the GUI window's mobile WebSocket; External MCP uses **`19439`** (loopback HTTP) and **`19440`** (direct E2EE WebSocket).
2. **`tauri-app` feature gate:** Keep all External MCP modules in `src-tauri` dependency-free of `tauri` crates (`std`, `serde`, `sha2`, `subtle`, `url`, `tungstenite`) so `desktop-gpui`'s `default-features = false` stays decoupled.
3. **Lock ordering:** Never hold `Service.data`, `Service.state_writes`, or `external_mcp_writes` across `Condvar::wait_timeout`, SSH process probes, or network I/O.
4. **`main` branch parity:** `project_orchestrator.rs`, `project_board.rs`, `project_ideas.rs`, and `project_roster.rs` currently live on the Linux integration line (`3bebaa6`), not yet on `main` (`86b25b8`). Implement Phases 1–3 on top of `3bebaa6` first (or port those 4 project modules to `main` beforehand).
