export type Provider = 'codex' | 'claude' | 'opencode' | 'hermes' | 'acp';
export type JsonValue = null | boolean | number | string | JsonValue[] | { [key: string]: JsonValue };
export interface LanServerInfo {
  urls: string[]; token: string; error: string | null; accessCodeRequired: boolean;
  /** Public local root CA certificate in PEM form; never contains the private key. */
  localCaPem?: string | null;
  /** SHA-256 fingerprint of the public local root CA certificate. */
  localCaFingerprint?: string | null;
}
export interface CommandCapabilities { protocolVersion: number; commands: string[]; }
export type UsageProvider = Provider | 'gemini' | 'minimax' | 'opencode-go';
export type UsageRefreshPolicy = 'cache-only' | 'if-stale' | 'refresh';
export interface AllowanceWindow {
  key: string; label: string; metric: 'requests' | 'tokens' | 'spend' | 'combined' | 'unknown';
  usedPercent: number | null; used: number | null; limit: number | null;
  unit: 'requests' | 'tokens' | 'usd' | 'credits' | 'unknown'; resetsAt: number | null;
}
export interface AllowanceBalance {
  key: string; label: string; unit: 'usd' | 'credits' | 'unknown';
  remaining: number | null; limit: number | null; resetsAt: number | null;
}
export interface SubscriptionUsageSource {
  provider: UsageProvider; hostId: string; source: string;
  /** Owner-only local Codex profile identity; omitted from shared projections. */
  codexHome?: string | null; accountLabel?: string | null;
  state: 'available' | 'unsupported' | 'not-applicable' | 'not-authenticated' | 'error';
  planType: string | null; fetchedAt: number | null; staleAfter: number | null;
  lastAttemptAt: number; windows: AllowanceWindow[]; balances: AllowanceBalance[]; error: string | null;
}
export interface RunUsageSummary {
  runId: string; taskId: string; provider: Provider; configuredModel: string | null;
  startedAt: number; finishedAt: number | null; final: boolean;
  tokens: { input: number | null; output: number | null; cacheRead: number | null; cacheWrite: number | null; reasoning: number | null; total: number | null };
  costUsd: number | null; durationMs: number | null; apiDurationMs: number | null; providerTurns: number | null;
  context: { used: number; size: number } | null;
}
export interface RunUsageAggregate {
  provider: Provider; runs: number; finalRuns: number;
  tokens: { input: number; output: number; cacheRead: number; cacheWrite: number; reasoning: number; total: number };
  costUsd: number | null; durationMs: number | null;
}
export interface SessionMeter {
  taskId: string; nativeSessionId: string | null; clearedAt: number | null;
  usd: number | null; source: string; totalTokens?: number | null;
}
export interface UsageOverview {
  sessionCost?: SessionMeter | null;
  generatedAt: number; capturedSince: number | null; subscriptions: SubscriptionUsageSource[];
  providerTotals: RunUsageAggregate[]; recentRuns: RunUsageSummary[];
}
/** Explicit stdio launcher, never a shell command. Copied into each new task. */
export interface AcpLaunch { command: string; args: string[]; }
export interface SlashCommand {
  /** Command name without the leading slash. */
  name: string; description: string; inputHint?: string | null;
  source: 'monitter' | 'codex' | 'acp'; provider: Provider;
}
export interface SlashCommandExecution {
  effect: 'sent' | 'notice' | 'openModel' | 'refreshGoal'; message?: string | null;
}
/** Finding an executable does not prove protocol support or authentication. */
export interface AcpCandidate {
  id: string; name: string; description: string; sourceUrl: string;
  integration: 'native' | 'bridge'; launch: AcpLaunch; detected: boolean;
}
export interface AcpProbeResult {
  protocolVersion: number; agentName: string | null; agentVersion: string | null;
  loadSession: boolean; resumeSession: boolean;
  image: boolean; audio: boolean; embeddedContext: boolean;
  // Per-harness Monitter extensions, surfaced as picker badges.
  jevRouting?: boolean; authLoader?: boolean; reasoningEffort?: boolean;
}
export type Sandbox = 'read-only' | 'workspace-write' | 'harness-configured' | 'yolo';
/** Per-harness opt-in. Jev recommends model settings only; it never grants authority. */
export type JevRoutingMode = 'off' | 'recommend' | 'safe_auto';
export interface JevModelTiers { fast: string; balanced: string; strong: string; frontier: string; }
export interface JevRoutingDecision {
  task_kind: 'answer' | 'investigate' | 'localized_edit' | 'bug_fix' | 'refactor' | 'architecture' | 'production_sensitive';
  model_tier: 'fast' | 'balanced' | 'strong' | 'frontier';
  reasoning_level: 'low' | 'medium' | 'high' | 'xhigh';
  execution_mode: 'answer' | 'inspect' | 'edit';
  permission_tier: 'read_only' | 'workspace_write' | 'shell_and_tests' | 'human_review_required';
  confidence: number;
  question_confidences?: { task_kind: number; model_tier: number; reasoning_level: number; execution_mode: number; permission_tier: number } | null;
  question_probabilities?: { task_kind: Record<string, number>; model_tier: Record<string, number>; reasoning_level: Record<string, number>; execution_mode: Record<string, number>; permission_tier: Record<string, number> } | null;
  rationale: string; escalation_conditions: string[];
}
export interface JevRoutePlan {
  traceId: string; agentId?: string | null; promptFingerprint: string; decision: JevRoutingDecision;
  policyVersion?: string; questionSchemaVersion?: string;
  autoRoutePolicy?: { confidence: number; threshold: number; eligible: boolean; basis: 'model_and_reasoning' | 'task_kind' } | null;
  classifierEvidence: { provider: string; model: string; modelVersion?: string | null; latencyMs: number; inputTokens: number | null; outputTokens: number | null; costUsd: number | null; };
}
export interface JevCommandCandidate { id: string; label: string; description?: string | null; }
export interface JevCommandPlan { traceId: string; candidateId: string; confidence: number; reason: string; }
export type TaskStatus = 'idle' | 'running' | 'completed' | 'error' | 'interrupted';
export type SidebarView = 'standard' | 'activity' | 'projects';
export type ProjectIdeaStatus = 'open' | 'inPlan' | 'done' | 'dropped';
export interface ProjectIdeaActor { kind: string; id: string | null; name: string | null; }
export interface ProjectIdeaEdit { editedAt: number; editedBy: ProjectIdeaActor; title: string; markdown: string; status: ProjectIdeaStatus; tags?: string[]; }
export interface ProjectIdea {
  id: string; title: string; markdown: string; createdAt: number; updatedAt: number;
  authorKind?: string; authorId?: string | null; authorName?: string | null;
  updatedBy?: ProjectIdeaActor | null; status?: ProjectIdeaStatus;
  sourceTaskId?: string | null; history?: ProjectIdeaEdit[]; tags?: string[];
}
export interface Project {
  buildManagementEnabled?: boolean;
  agentWorktreesEnabled?: boolean;
  id: string; name: string; description: string; icon: string; color: string;
  workspaces: { hostId: string; cwd: string }[];
  /** Optional project-specific override for project-board coordination guidance. */
  boardGuidanceText?: string | null;
  ideas?: ProjectIdea[];
  ideasRevision?: number;
}
/** Owner-local project coordinator controls; never accepted through shared-client commands. */
export interface ProjectOrchestratorInput {
  projectId: string;
  agentId: string;
  modelId: string | null;
  /** Explicit user-approved scope. Idea/queue text does not expand this mandate. */
  mandate: string;
  intervalSeconds: number;
  maxCycles: number;
}
export type ProjectOrchestratorAction = 'start' | 'runNow' | 'pause';
export interface ProjectOrchestrator extends ProjectOrchestratorInput {
  enabled: boolean;
  taskId: string | null;
  cyclesUsed: number;
  lastRunAt: number | null;
  lastError: string | null;
  pending: boolean;
}
export interface Host {
  id: string; name: string; kind: 'local' | 'ssh'; address: string;
  user: string; port: number; identityFile: string; defaultCwd: string;
  codexPath: string; claudePath: string; opencodePath: string; hermesPath: string;
}
export interface CodexAccount { home: string; label: string; }
export interface Agent {
  id: string; name: string; description: string; instructions: string;
  avatar: string | null;
  provider: Provider; model: string; hostId: string; cwd: string;
  /** Local Codex account home. Applies to chats created after saving. */
  codexHome?: string | null;
  acp?: AcpLaunch | null;
  color: string; sandbox: Sandbox;
  expertise: string[]; responsibilities: string[]; skills: string[];
  collaborationEnabled: boolean;
  /** Separate host-shell capability. Each command needs native approval; unavailable in read-only tasks. */
  terminalExecutionEnabled?: boolean;
  /** Defaults to ask; omitting the field on edits preserves the saved policy. */
  autoResumeAfterQuotaExhaustions?: 'no' | 'ask' | 'always';
  jevRouting?: JevRoutingMode | 'inherit';
  jevModelTiers?: JevModelTiers;
  /** Adds Jev's separate decision MCP tools to supported local harness launches. */
  jevDecisionsEnabled?: boolean;
  /** Advisory backend override; omitted or inherit uses the global System One backend. */
  decisionBackend?: 'inherit' | 'type_safe' | 'laya';
  /** Omit to preserve stored picker curation on save; a list replaces it. */
  modelCuration?: ModelCurationEntry[] | null;
  /** Internal agents are configurable in Settings but hidden from conversation surfaces. */
  internal?: boolean;
}
export interface AgentWorktree { root: string; path: string; branch: string; baseCommit: string; targetBranch: string; }
export interface Task {
  quotaResume?: { id: string; resetsAt: number | null; scheduled: boolean; verifyQuota?: boolean; quotaWasBlocked?: boolean };
  agentWorktree?: AgentWorktree | null;
  id: string; agentId: string; title: string; nativeSessionId: string | null;
  archived: boolean; pinned: boolean; status: TaskStatus; createdAt: number; updatedAt: number;
  parentTaskId: string | null; channelId: string | null; projectId: string | null;
  hostId: string; cwd: string; provider: Provider; model: string; sandbox: Sandbox;
  /** Account home pinned when this chat was created. */
  codexHome?: string | null;
  acp?: AcpLaunch | null;
  modelSettings?: ModelSettings | null;
  /** Captured when archived by removing the owning agent; null otherwise. */
  archivedAgentName?: string | null;
}
export interface Message {
  streamStatus?: 'streaming' | 'complete' | 'interrupted';
  phase?: 'commentary' | 'final_answer' | 'orchestrator_cycle';
  id: string; taskId: string; role: 'user' | 'assistant' | 'system';
  text: string; createdAt: number;
  externalMcpSenderName?: string | null;
  senderAgentId?: string | null; collaborationId?: string | null;
  attachments?: Attachment[];
  responseMetadata?: AssistantResponseMetadata | null;
}
export interface AssistantResponseMetadata {
  model: string;
  inputTokens: number;
  outputTokens: number;
  jevRationale?: string | null;
  requestedModel?: string | null;
  requestedEffort?: string | null;
  confidence?: number | null;
  routeApplied?: boolean | null;
  applicationError?: string | null;
}
export type MailImportance = 'critical' | 'high' | 'normal' | 'low';
export type MailIntent = 'action_request' | 'decision_needed' | 'information' | 'scheduling' | 'transactional' | 'newsletter' | 'personal' | 'other';
export type MailReplyState = 'yes' | 'no' | 'unclear';
export type MailOwner = 'me' | 'sender' | 'named_recipient' | 'shared' | 'unclear';
export type MailSuggestedAction = 'reply' | 'review' | 'schedule' | 'delegate' | 'track' | 'archive' | 'none';
export type MailCardState = 'active' | 'history';
export interface MailClassifierTrace {
  mode: 'pending' | 'jev' | 'mock' | 'fallback' | 'not_needed'; provider: string; model: string; latencyMs: number;
  inputTokens: number | null; outputTokens: number | null; costMicrousd: number | null;
  fallbackReason: string | null;
}
export interface MailClassificationMetrics {
  importanceConfidence: number; intentConfidence: number; replyConfidence: number;
  ownerConfidence: number; actionConfidence: number;
}
/** Jev Noul yes-probabilities (0–100), distinct from Choice confidence. */
export interface MailInboxFit {
  workRelated: number; requiresMyAction: number; excludedBulkOrAutomated: number;
}
export interface MailCard {
  id: string; providerMessageId: string; providerThreadId: string | null;
  from: string; to: string[]; cc: string[]; subject: string; receivedAt: number; snippet: string;
  importance: MailImportance; importanceScore: number; intent: MailIntent;
  replyRequired: MailReplyState; suggestedOwner: MailOwner; suggestedAction: MailSuggestedAction;
  confidence: number; classificationMetrics?: MailClassificationMetrics; rationale: string;
  inboxFit?: MailInboxFit | null;
  state: MailCardState; firstSeenAt: number; lastSeenAt: number;
  isNew: boolean;
}
export interface MailBatch {
  id: string; messageId: string; taskId: string; source: 'gmail'; accountLabel: string; nativeAccountId?: string | null;
  queryLabel: string; createdAt: number; updatedAt: number; syncCount: number; lastAdded: number;
  lastUpdated: number; lastMovedToHistory: number; classifier: MailClassifierTrace; items: MailCard[];
}
export interface WorkPlanItem {
  id: string; title: string; status: 'pending' | 'in_progress' | 'completed' | 'blocked' | 'skipped';
  note: string | null; updatedAt: number;
}
export interface WorkPlan {
  id: string; taskId: string; requestId: string; title: string; status: 'active' | 'closed';
  items: WorkPlanItem[]; summary: string | null; createdAt: number; updatedAt: number; closedAt: number | null;
}
export interface MailDetail {
  mailId: string; source: 'gmail'; accountLabel: string; from: string; to: string[]; cc: string[];
  subject: string; receivedAt: number; bodyText: string; bodyHtml?: string | null;
}
export interface MailDetailRequestResult { status: 'ready'; }
export interface MailThreadSummary { summary: string; messageCount: number; generatedAt: number; }
/** Private desktop Mail MCP configuration. Tokens and client secrets are never returned. */
export interface MailConfig {
  revision: string;
  clientId: string;
  clientSecretConfigured: boolean;
  accounts: MailAccount[];
}
export interface MailAccount {
  id: string;
  provider: 'gmail';
  email: string;
  label: string;
  agentIds: string[];
  connectedAt: number;
}
export interface MailConnectStart { attemptId: string; authorizationUrl: string; expiresAt: number; }
export interface MailConnectStatus {
  status: 'pending' | 'connected' | 'error' | 'cancelled';
  error: string | null;
  account: MailAccount | null;
}
export interface Collaboration {
  id: string; kind: 'message' | 'delegation';
  fromAgentId: string; fromTaskId: string; toAgentId: string; toTaskId: string;
  text: string; requestId: string;
  status: 'queued' | 'running' | 'completed' | 'error' | 'interrupted';
  result: string | null; error: string | null; createdAt: number; updatedAt: number;
  modelSelection?: CollaborationModelSelection | null;
}
/** Durable, provider-normalized delegated work. `source` is diagnostic and is never a UI label. */
export interface SubagentSession {
  id: string;
  source: 'codex' | 'claude' | 'acp' | 'native' | 'collaboration';
  parentTaskId: string;
  parentThreadId?: string | null;
  collaborationId?: string | null;
  agentPath?: string | null;
  agentThreadId?: string | null;
  prompt?: string | null;
  model?: string | null;
  reasoningEffort?: string | null;
  status: 'queued' | 'running' | 'completed' | 'error' | 'interrupted';
  result?: string | null;
  error?: string | null;
  createdAt: number;
  updatedAt: number;
}
export interface SubagentTranscriptEntry {
  id: string;
  role: 'user' | 'assistant' | 'reasoning' | 'activity';
  text: string;
  createdAt: number;
}
export interface RunEvent {
  id: string; taskId: string; kind: 'status' | 'tool' | 'reasoning' | 'usage' | 'error' | 'output' | 'computer' | 'goal' | 'log' | 'collaboration' | 'subagent' | 'schedule' | 'jevDecision' | 'agent_progress' | 'codexObservation' | 'external_mcp';
  title: string; detail: string; createdAt: number;
}
/** JSON in RunEvent.detail for a passive, content-free Codex observation. */
export interface CodexObservation {
  schemaVersion: 1;
  source: 'codexAppServer';
  eventType: 'turnStarted' | 'turnCompleted' | 'itemStarted' | 'itemCompleted' | 'inputRequested' | 'approvalRequested';
  threadId: string;
  turnId: string;
  itemId?: string;
  requestId?: string;
  itemType?: string;
  outcome?: 'inProgress' | 'completed' | 'failed' | 'declined' | 'interrupted' | 'cancelled';
  exitCode?: number;
  changeCount?: number;
}
/** A revision-aware, compact UI projection. A null snapshot means unchanged. */
export interface UiSnapshotResponse { revision: string; snapshot: Snapshot | null; }
export type MetadataFieldPatch =
  | { kind: 'replace'; value: unknown }
  | { kind: 'rows'; upserts: Record<string, unknown>; removed: string[]; order?: string[] | null }
  | { kind: 'map'; upserts: Record<string, unknown>; removed: string[] };
export interface UiDelta {
  fromRevision: string;
  metadata?: Snapshot | null;
  metadataPatch?: { fields: Record<string, MetadataFieldPatch> } | null;
  messages: Message[];
  removedMessageIds: string[];
  retainedChannelIds: string[];
  channelMessageChanges?: { channelId: string; messages: ChannelMessage[]; removedMessageIds: string[]; reset: boolean }[];
  retainedSubagentTranscriptIds: string[];
}
export interface UiDeltaResponse { revision: string; snapshot: Snapshot | null; delta: UiDelta | null; }
export interface ChannelMessagesPage { channelId: string; messages: ChannelMessage[]; nextBeforeId: string | null; revision: string; }
export interface TaskMessagesPage { messages: Message[]; nextBeforeId: string | null; revision: string; }
/** Fast-send acknowledgement: acceptance is durable, but no snapshot is implied. */
export interface SendAccepted { accepted: true; }
/** Full diagnostic activity is deliberately loaded only when its pane is opened. */
export interface TaskEventsPage { events: RunEvent[]; nextBefore: number | null; }
export interface ProcessMetricsProcess { pid: number; parentPid: number; name: string; commandLine: string; startedAt: number; cpuTimeMs: number; residentMemoryBytes: number; chatTitle?: string; }
export interface ProcessMetricsSample { logicalCpuCount?: number; cpuTimeMs: number; residentMemoryBytes: number; sampledAt: number; rootPid: number; processes: ProcessMetricsProcess[]; }
export interface SystemFontFamily { family: string; monospace: boolean; }
export interface EventDetailChunk { chunk: string; nextOffset: number | null; totalBytes: number; }
/** A local Markdown document explicitly scoped to one local task folder. */
export interface MarkdownDocument { path: string; title: string; content: string; }
export interface ImageDocument { path: string; title: string; mimeType: string; dataUrl: string; }
export interface ReportDocument { path: string; title: string; mimeType: string; dataUrl: string; }
export interface ChannelMessage {
  id: string; role: 'user' | 'assistant'; agentId: string | null;
  text: string; createdAt: number; taskId: string | null;
  authorName?: string;
  attachments?: Attachment[];
}
export interface Channel {
  agentConversationEnabled?: boolean; agentConversationTurnLimit?: number;
  agentConversationTurnsUsed?: number; agentConversationPaused?: boolean;
  id: string; name: string; description: string; agentIds: string[];
  messages: ChannelMessage[];
}
export interface QueuedMessage {
  id: string; taskId: string; channelId: string | null; text: string;
  attachmentIds: string[]; createdAt: number; status: 'queued' | 'sending' | 'error'; error?: string | null;
  externalMcpSenderName?: string | null;
  senderAgentId?: string | null; origin?: string | null;
  externalMcpClientId?: string;
}
export interface ApprovalRequest {
  id: string; taskId: string; provider: Provider; runId: string; tool: string;
  summary: string; detail: string;
  risk: 'low' | 'medium' | 'high' | 'unknown';
  status: 'pending' | 'approved' | 'denied' | 'expired' | 'unsupported';
  createdAt: number; resolvedAt: number | null;
  decision: ApprovalDecision | null;
  input?: InteractionInput | null;
  response?: unknown;
  /** Missing means an older runtime that cannot create a remembered rule. */
  rememberable?: boolean;
  /** Runtime-only approval category offered by the live harness session. */
  sessionScope?: 'file_changes';
  ruleId?: string | null;
}
export type ApprovalDecision = 'approve_once' | 'approve_session' | 'approve_always' | 'deny';
/** An app-owned, exact-scope approval rule. Native harness permissions remain one-shot. */
export interface ApprovalRule {
  id: string; agentId: string; hostId: string; provider: Provider; cwd: string; tool: string;
  summary: string; detail: string; createdAt: number; lastUsedAt: number | null; useCount: number;
  sandbox?: string;
  scopeDescription?: string;
}
export interface InteractionInput {
  kind: 'questions' | 'form' | 'url';
  questions: { id: string; header: string; question: string; isSecret: boolean; selectionMode?: 'single' | 'multiple'; options: { label: string; description: string }[] }[];
  schema: Record<string, unknown> | null;
  url: string | null;
}
export interface Settings {
  /** Default backend for System One routing, classification and decisions. */
  systemOneBackend?: 'type_safe' | 'laya';
  /** Default task routing mode; agents can override it. */
  systemOneRouting?: JevRoutingMode;
  /** Opt-in private coordination board for project tasks. */
  projectBoardEnabled?: boolean;
  allowAgentPaneRenames?: boolean;
  /** Defaults to true; controls automatic approval of the built-in Monitter MCP tools for Codex and Claude. */
  autoApproveMonitterMcp?: boolean;
  /** Global fallback for editable project-board coordination guidance. */
  boardGuidanceText?: string | null;
  /** Optional user identity supplied to agents for chats started after saving. */
  userName?: string;
  shortcutMode?: 'standard' | 'vim';
  showTabCloseButtons?: boolean;
  autoHideTabs?: boolean;
  tabStyle?: 'classic' | 'modern';
  interfaceDensity?: 'tight' | 'normal' | 'spacious';
  tintUserMessages?: boolean;
  compressToolCalls?: boolean;
  terminalFontSize?: number; chatFontSize?: number; interfaceFontSize?: number;
  terminalFontWeight?: number; chatFontWeight?: number; interfaceFontWeight?: number;
  chatLineHeight?: number; terminalLineHeight?: number;
  terminalFont?: string; chatFont?: string; interfaceFont?: string;
  windowSurface?: 'opaque' | 'translucent' | 'glass';
  /** Background transparency percentage, from 0 to 100 inclusive. */
  windowTransparency?: number;
  showActivePaneBorder?: boolean; activePaneBorderWidth?: number; dimInactivePanes?: boolean; inactivePaneOpacity?: number; focusFollowsMouse?: boolean;
  /** Decorative effect shown while an agent is working. */
  activityAnimation?: 'sparkles' | 'liquid' | 'grid' | 'matrix';
  /** Vertical share of the pane occupied by the working animation, 20-90 percent. */
  activityAnimationExtent?: number;
  /** Native macOS voice mode; absent settings retain Whisper. Remote voice remains on desktop Whisper. */
  voiceTranscriptionEngine?: 'whisper' | 'apple';
  accent: string; theme: 'light' | 'dark' | 'system'; interfaceScale: number;
  showToolActivity: boolean; showReasoningSummaries: boolean; sendWithEnter: boolean;
  /** Legacy migration seed; active sidebar selection is client-local UI state. */
  sidebarView: SidebarView; busyMessageMode?: 'queue' | 'steer';
}
/** Owner-local native theme data. Colors are validated as #RRGGBB at the backend. */
export interface ThemeVariant {
  ui: {
    paper: string; sidebar: string; panel: string; ink: string; muted: string; line: string;
    soft: string; code: string; accent: string; selection: string; success: string;
    warning: string; error: string; info: string; cyan: string; magenta: string;
  };
  activity: { fill: [string, string, string, string]; text: [string, string, string, string]; hairline: [string, string]; tint: string; glow: string };
  syntax: { keyword: string; string: string; type: string; function: string; number: string; comment: string; special: string; text: string };
  terminal: { background: string; foreground: string; cursor: string; selection: string;
    ansi: [string, string, string, string, string, string, string, string, string, string, string, string, string, string, string, string] };
  style: { controlRadius: number; cardRadius: number };
}
export type ThemeVisualSettings = Partial<Pick<Settings,
  'terminalFontSize' | 'chatFontSize' | 'interfaceFontSize' | 'interfaceFontWeight' |
  'chatFontWeight' | 'terminalFontWeight' | 'chatLineHeight' | 'terminalLineHeight' |
  'terminalFont' | 'chatFont' | 'interfaceFont' | 'windowSurface' | 'windowTransparency' |
  'theme' | 'interfaceScale' | 'tintUserMessages' | 'sidebarView' | 'showActivePaneBorder' |
  'activePaneBorderWidth' | 'dimInactivePanes' | 'inactivePaneOpacity' |
  'showTabCloseButtons' | 'autoHideTabs' | 'tabStyle' | 'interfaceDensity' | 'activityAnimation' | 'activityAnimationExtent'>>;
export interface ThemeDocument {
  version: 1; name: string; light: ThemeVariant; dark: ThemeVariant;
  settings: ThemeVisualSettings;
  appearance: { borderOpacity?: number; interfaceScale?: number };
  device: {
    motion?: 'system' | 'subtle' | 'on' | 'off'; workspaceTabAccent?: boolean;
    activePaneBorderOpacity?: number;
    surfaceBlend?: Partial<Record<'workspace' | 'sidebar' | 'pane' | 'bubbles' | 'composer' | 'separators', 'normal' | 'screen' | 'multiply'>>;
  };
}
export interface SavedTheme { id: string; document: ThemeDocument; createdAt: number; updatedAt: number; }
export interface CustomThemeState {
  active: ThemeDocument | null; saved: SavedTheme[]; previous: ThemeDocument | null;
  /** Optional on older stored state; distinguishes disabled from missing undo history. */
  hasPrevious?: boolean;
}

/** Native-owner configuration, deliberately not part of any workspace snapshot. */
export interface McpServerConfig {
  id: string; name: string; enabled: boolean; agentIds: string[];
  transport: 'stdio' | 'http'; command: string; args: string[];
  env: Record<string, string>; url: string; headers: Record<string, string>;
}
/** Portable markdown instructions, not an executable plugin bundle. */
export interface ManagedSkill {
  id: string; name: string; description: string; enabled: boolean;
  agentIds: string[]; allAgents?: boolean; sourceUrl?: string; content: string;
}
export interface ExtensionConfig {
  /** Opaque edit revision; stale saves are rejected rather than overwriting newer edits. */
  revision?: string;
  mcpServers: McpServerConfig[]; skills: ManagedSkill[];
}
/** Redacted desktop-only metadata. Secret values are never returned to the renderer. */
export interface EnvironmentSecretMetadata {
  name: string;
  description: string;
  updatedAt: number;
}
export interface EnvironmentSecretsConfig {
  revision: string;
  entries: EnvironmentSecretMetadata[];
}
export interface Snapshot {
  hosts: Host[]; agents: Agent[]; tasks: Task[]; messages: Message[];
  /** Body-free owner projection. Older runtimes and shared visitors omit it. */
  mailBatches?: MailBatch[];
  /** Task-scoped checklists maintained through the injected collaboration MCP. */
  workPlans?: WorkPlan[];
  buildRequests?: BuildRequest[];
  buildRuns?: BuildRun[];
  events: RunEvent[]; channels: Channel[]; projects: Project[]; settings: Settings;
  /** Owner-only project notes; absent from shared-visitor projections. */
  projectBoardMessages?: ProjectBoardMessage[];
  collaborations: Collaboration[]; queuedMessages: QueuedMessage[];
  /** Omitted by older runtimes; current runtimes always provide this durable projection. */
  subagentSessions?: SubagentSession[];
  /** Inline transcript for sources with no re-queryable native thread (`acp`), keyed by subagent id. */
  subagentTranscripts?: Record<string, SubagentTranscriptEntry[]>;
  approvalRequests: ApprovalRequest[];
  /** Omitted by older runtimes and deliberately absent from visitor projections. */
  approvalRules?: ApprovalRule[];
  /** In-process scheduled agent runs. See CONTRACT.md. */
  schedules?: Schedule[];
  /** Native age-based archive policies. Project rules override the global fallback. */
  chatArchiveRules?: ChatArchiveRule[];
  /** Per-fire records of schedule activity; bounded to 200 per schedule and 500 globally. */
  scheduleRuns?: ScheduleRun[];
  /**
   * Task IDs created by `throwaway` schedule fires. The scheduler
   * cleanup pass uses this list to find finished throwaway tasks,
   * write their Markdown report, and delete or archive them. This
   * field is intentionally runtime-only in spirit (it tracks work
   * in flight) but is persisted because cleanup must survive
   * restarts; an empty list means "no throwaway work pending".
   */
  pendingThrowawayTaskIds?: string[];
}

export interface ChatArchiveRule {
  /** null is the global fallback. */
  projectId: string | null; olderThanDays: number; enabled: boolean;
  createdAt: number; updatedAt: number;
}

export interface ProjectBoardMessage {
  id: string; projectId: string; taskId: string | null; agentId: string | null;
  authorName: string; text: string; requestId: string | null; createdAt: number; sequence: number;
}

/**
 * Three execution modes a schedule can pick. See CONTRACT.md for
 * the full property set; in short:
 * - `persistent_thread` reuses one task per schedule; every fire
 *   appends a user message into the same task.
 * - `new_thread_per_fire` creates a fresh task for every fire.
 * - `throwaway` creates a task per fire, writes a Markdown report,
 *   then deletes the task. On failure the task is auto-archived.
 */
export type ScheduleMode = 'persistent_thread' | 'new_thread_per_fire' | 'throwaway';
/**
 * Behaviour when a tick arrives while the previous fire is still
 * running. `persistent_thread` defaults to `queue`; the other two
 * modes force `skip` because queuing makes no sense for ephemeral
 * tasks.
 */
export type OverlapPolicy = 'skip' | 'queue';
export type ScheduleRunStatus = 'succeeded' | 'error' | 'skipped' | 'missed';
export interface Schedule {
  id: string;
  title: string;
  /** Agent ID the schedule dispatches to. Must reference a non-internal agent. */
  agentId: string;
  /** Prompt text sent to the agent on each fire. v1 has no token interpolation. */
  prompt: string;
  /** 5-field cron expression — see the SCHEDULER section of CONTRACT.md for the format. */
  frequency: string;
  /** Timezone — `host` for OS local zone, otherwise an IANA name like `Australia/Sydney`. */
  tz: string;
  mode: ScheduleMode;
  overlapPolicy: OverlapPolicy;
  /** null disables auto-pause; a number pauses after that many consecutive failures. */
  maxConsecutiveFailures: number | null;
  enabled: boolean;
  lastFireAtMs: number | null;
  consecutiveFailures: number;
  createdAt: number;
  updatedAt: number;
}
export interface ScheduleRun {
  id: string;
  scheduleId: string;
  firedAtMs: number;
  mode: ScheduleMode;
  taskId: string | null;
  status: ScheduleRunStatus;
  finishedAtMs: number | null;
  summary: string;
  error: string | null;
  skippedOverlap: boolean;
}
export interface ProbeResult { ok: boolean; versions: Record<string, string>; message: string; }
export interface CreateTaskInput {
  agentId: string; title: string; nativeSessionId?: string | null;
  parentTaskId?: string | null; channelId?: string | null; projectId?: string | null; cwd?: string | null;
  modelSettings?: ModelSettings | null;
  sandbox?: Sandbox | null;
}
/** Start a new harness with a bounded, visible continuation brief from an idle chat. */
export interface HandoffTaskInput {
  sourceTaskId: string; agentId: string; note?: string | null;
}
/** Copy visible chat history through one message into a new, idle task. */
export interface ForkTaskInput {
  sourceTaskId: string; throughMessageId: string; agentId: string;
  modelSettings?: ModelSettings | null;
}

export interface Goal {
  objective: string; status: string; tokenBudget?: number | null;
  tokensUsed?: number; timeUsedSeconds?: number;
}
export interface ComputerActivity { id: string; tool: string; summary: string; }

export type GitDiffScope = 'staged' | 'unstaged' | 'untracked';
export interface TaskDeletionPreview { supported: boolean; reason: string; files: string[]; }
export interface Attachment {
  id: string; name: string; mimeType: string; size: number; path: string;
  previewDataUrl?: string | null; sourceId?: string | null;
}
export interface AttachmentTarget { taskId?: string; agentId?: string; projectId?: string | null; }
export interface AttachmentFileData { filename: string; mimeType: string; dataBase64: string; }
export interface VoiceTranscription { text: string; }
export interface GitLineStats { additions: number | null; deletions: number | null; }
export interface GitFileStatus {
  path: string;
  originalPath: string | null;
  indexStatus: string;
  worktreeStatus: string;
  untracked: boolean;
  stagedStats?: GitLineStats;
  unstagedStats?: GitLineStats;
}
export type TaskGitStatus = { repository: false } | {
  repository: true;
  root: string;
  branch: string | null;
  worktree: boolean;
  files: GitFileStatus[];
  truncated: boolean;
};
export type TaskGitDiff = { repository: false } | {
  repository: true;
  path: string;
  scope: GitDiffScope;
  contextLines?: number;
  text: string;
  truncated: boolean;
  binary: boolean;
};

export interface ModelSettings {
  model: string;
  reasoningEffort: string | null;
  fastMode: boolean | null;
}
export interface ModelTarget { taskId?: string; agentId?: string; projectId?: string | null; codexHome?: string | null; refresh?: boolean; /** Editors read the full catalog; pickers omit this so hidden models stay out. */ includeHidden?: boolean; }
/** Saved per-agent visibility and specialty note, scoped to provider/host/account and catalog model ID. Absent means enabled with no note. */
export interface ModelCurationEntry { scope: string; modelId: string; enabled: boolean; note?: string | null; }
export interface ModelCurationItem { modelId: string; enabled: boolean; note: string | null; }
export interface ModelCurationView {
  scope: string; entries: ModelCurationItem[]; hiddenCount: number;
  /** Every model is hidden: pickers keep only the active selection. */
  allHidden: boolean;
  /** The active/default model is hidden but kept selectable so it is not lost. */
  currentHidden: boolean;
}
export interface HarnessModel {
  id: string; name: string; description: string;
  reasoningEfforts: { id: string; description: string }[];
  defaultEffort: string | null;
  supportsFast: boolean; fastDescription: string | null;
}
/** Wire name of the curated `get_model_catalog` response. */
export type CuratedModelCatalog = ModelCatalog;
export interface ModelCatalog {
  models: HarnessModel[]; current: ModelSettings;
  source: string; warning: string | null;
  /** Present for agent-backed targets; `entries` always covers the full discovered catalog. */
  curation?: ModelCurationView | null;
}


export interface TerminalTarget { cwd?: string; taskId?: string; agentId?: string; hostId?: string; projectId?: string | null; command?: string; }
/** `title` is the display title. A custom title takes precedence over `autoTitle`. */
export interface TerminalSession { id: string; title: string; autoTitle?: string | null; customTitle?: string | null; hostId: string; cwd: string; status: 'running' | 'exited'; exitCode: number | null; }
/** `session` is optional for an older LAN desktop; normal native reads include it. */
export interface TerminalRead { chunks: { seq: number; data: number[] }[]; nextSeq: number; status: 'running' | 'exited'; exitCode: number | null; truncated: boolean; session?: TerminalSession; }
/** Logical window coordinates for a native, pane-owned browser webview. */
export interface BrowserBounds { x: number; y: number; width: number; height: number; }
/** Runtime state only. Browser credentials and extension data never enter workspace snapshots. */
export interface BrowserState {
  tabId: string; url: string; title: string;
  /** Null means the native engine cannot currently report this state. */
  canGoBack: boolean | null; canGoForward: boolean | null;
}
/** Result of loading a local unpacked extension. No manifest permissions or credentials are persisted. */
export interface BrowserExtensionLoadResult { path: string; displayName: string | null; }
export interface AutonameTarget { taskId?: string; channelId?: string; terminalId?: string; content?: string; }

/** Persisted record of how a collaboration's requested model/effort was resolved. */
export interface CollaborationModelSelection {
  requestedTitle?: string | null;
  requestedModel: string | null;
  requestedEffort: string | null;
  model: string | null;
  reasoningEffort: string | null;
  source: string;
  reason: string;
}

export type McpAgentPowerTier = 'fast' | 'balanced' | 'strong' | 'frontier' | 'unknown';
export type McpAgentPowerSource = 'operator-configured' | 'unknown';
export interface McpAgentPower {
  tier: McpAgentPowerTier;
  source: McpAgentPowerSource;
}
/** One advertised provider model, with operator-configured capacity metadata when known. */
export interface McpAgentModel extends HarnessModel { power: McpAgentPower; powerTiers: Exclude<McpAgentPowerTier, 'unknown'>[]; }
export interface McpAgentModelCatalogMetadata {
  source: string;
  warning: string | null;
  complete: boolean;
}
/** Profile projection returned by collaboration MCP list_agents. */
export interface McpAgentDirectoryEntry {
  id: string;
  name: string;
  description: string;
  expertise: string[];
  responsibilities: string[];
  skills: string[];
  provider: string;
  model: string;
  defaultModel: string;
  host: string | null;
  configured: boolean;
  active: boolean;
  active_task_ids: string[];
  current_task_id: string | null;
  models: McpAgentModel[];
  modelCatalog: McpAgentModelCatalogMetadata;
}
export interface McpListAgentsResult {
  agents: McpAgentDirectoryEntry[];
  caller_task_id: string;
  active_only: boolean;
}
export interface McpListAgentModelsInput { to_agent_id: string; refresh?: boolean; }
export interface McpListAgentModelsResult {
  to_agent_id: string;
  defaultModel: string;
  models: McpAgentModel[];
  modelCatalog: McpAgentModelCatalogMetadata;
}
export interface McpDelegateTaskInput {
  to_agent_id: string;
  title: string;
  message: string;
  request_id: string;
  /** Omit for recipient saved default; "auto" requests Jev/default routing. */
  model?: string;
  /** Exact advertised effort ID; requires an explicit model ID. */
  reasoning_effort?: string;
}

export interface BuildRequest {
  id: string; projectId: string; taskId: string; agentId: string; hostId: string; requestId: string;
  title: string; command: string; cwd: string; targetKey: string;
  status: 'planned' | 'ready' | 'running' | 'succeeded' | 'failed' | 'cancelled';
  buildRunId: string | null; createdAt: number; updatedAt: number;
}
export interface BuildRun {
  id: string; projectId: string; ownerTaskId: string; hostId: string; requestIds: string[];
  command: string; cwd: string; targetKey: string;
  status: 'running' | 'succeeded' | 'failed' | 'cancelled'; summary: string;
  exitCode: number | null; createdAt: number; updatedAt: number; leaseExpiresAt: number;
}

/** Owner-local, bounded process-lifetime Monitter Admin timeline. */
export interface AdminActivityEntry {
  id: string;
  purpose: 'autoname' | 'notification_summary' | 'admin_turn';
  taskId: string | null;
  paneTitle: string | null;
  /** Explicitly labelled configured model; default does not claim a negotiated model. */
  model: string | null;
  status: 'queued' | 'running' | 'succeeded' | 'failed' | 'timeout';
  createdAt: number;
  startedAt: number | null;
  finishedAt: number | null;
  detail: string;
}
export interface AdminActivityTimeline { entries: AdminActivityEntry[]; }

/** Private owner IPC only; collection never enters Snapshot or LAN refresh. */
export interface WorkLogCollectionSettings {
  enabled: boolean; rawRetentionDays: number; minuteRetentionDays: number;
  softLimitBytes: number; hardLimitBytes: number;
}
export interface WorkLogHealth {
  state: string; reason: string | null; lastWriteAt: number | null;
  pendingRows: number; pendingBytes: number; droppedResources: number;
  databaseBytes: number; walBytes: number; watermark: number;
}
export interface WorkLogGrant {
  installationId: string; profileId: string; callerTaskId: string;
  operation: 'readLog' | 'readContext' | 'report';
  scope: {project: string} | {lineage: string} | {task: string}; revoked: boolean;
}
export interface WorkLogQuery {
  timezone?: string | null; from?: number | null; through?: number | null;
  projectId?: string | null; taskId?: string | null; agentId?: string | null;
  hostId?: string | null; harness?: string | null; model?: string | null;
  phase?: string | null; outcome?: string | null; cursor?: string | null; limit?: number | null;
}
export interface WorkLogContextPage {
  availability: 'available' | 'deleted' | 'notRecorded' | 'unsupported' | 'temporarilyUnavailable';
  messages: {id: string; role: 'user' | 'assistant'; text: string; createdAt: number; textOffsetBytes?: number; textComplete?: boolean}[];
  nextCursor: string | null; sourceMessageId: string | null; throughMessageId: string | null;
}
export type WorkLogTokens = RunUsageSummary['tokens'];
export interface WorkLogRun {
  runId: string; taskId: string; projectId: string | null; agentId: string; hostId: string;
  backendSessionId: string; parentRunId: string | null; parentTaskId: string | null; contextRef: string;
  title: string; projectName: string | null; agentName: string; hostName: string;
  harness: string; configuredModel: string | null; observedModel: string | null;
  cwd?: string; repositoryRoot?: string; commitSha?: string; adapterVersion?: string;
  reasoningSetting?: string; trigger?: string; remote: boolean;
  startedAt: number; observedAt: number; endedAt: number | null; elapsedMs: number | null;
  outcome: string | null; coverage: string;
}
export interface WorkLogEvent {
  eventId: string; runId: string; contextRef: string; kind: string; occurredAt: number; observedAt: number;
  phase: string | null; summary: string | null; planId: string | null; planItemId: string | null;
  labels: string[]; source: string; coverage: string;
}
export interface WorkLogPage {
  entries: {sequence: number; sourceKey: string; run: WorkLogRun; event: WorkLogEvent}[];
  nextCursor: string | null; coverage: string[];
}
export interface WorkLogSummary {
  days: {date: string; timezone: string; agentElapsedMs: number; projectCoveredMs: number}[];
  runs: number; agentElapsedMs: number; projectCoveredMs: number;
  knownWaitMs: number | null; runnableMs: number | null;
  cpuMs: number | null; rssByteMs: number | null; coveredResourceMs: number;
  sampledPeakRssBytes: number | null; tokens: WorkLogTokens; missingUsageRuns: number;
  reportedCostUnits: number | null; costScale: number; currency: string | null;
  coverage: string[]; resolution: string;
}
export interface WorkLogExportReceipt {
  path: string; format: 'json' | 'csv'; entries: number; bytes: number;
  resolution: string; coverage: string[];
}
export interface WorkLogExportStatus {
  exportId: string; status: 'running' | 'succeeded' | 'failed' | 'cancelled';
  cancelRequested?: boolean; receipt?: WorkLogExportReceipt; error?: string;
}
/** Authenticated same-user native IPC; absent from Tauri/LAN command capabilities. */
export type WorkLogOwnerOperation =
  | {operation: 'settings' | 'health' | 'grants' | 'flush'; args: Record<string, never>}
  | {operation: 'configure'; args: WorkLogCollectionSettings}
  | {operation: 'setGrants'; args: WorkLogGrant[]}
  | {operation: 'query' | 'summary'; args: WorkLogQuery}
  | {operation: 'deleteHistory'; args: {runIds: string[]}}
  | {operation: 'export'; args: {query: WorkLogQuery; path: string; format: 'json' | 'csv'}}
  | {operation: 'exportStatus' | 'cancelExport'; args: {exportId: string}};

/** Advisory coordination for active runtime turns; never a lock or build approval. */
export interface ProjectRosterResource {
  path: string;
  access: 'read' | 'write';
}
export interface ProjectRosterEntry {
  projectId: string;
  taskId: string;
  runId: string;
  agentId: string;
  agentName: string;
  taskTitle: string;
  hostId: string;
  cwd: string;
  summary: string;
  resources: ProjectRosterResource[];
  startedAt: number;
  updatedAt: number;
  reported: boolean;
}
export interface ProjectRosterCollision {
  taskId: string;
  peerTaskId: string;
  resource: ProjectRosterResource;
  peerResource: ProjectRosterResource;
}
export interface ProjectRosterResult {
  projectId: string;
  callerRunId: string;
  generatedAt: number;
  unreportedTaskIds: string[];
  collisionsTruncated: boolean;
  entries: ProjectRosterEntry[];
  collisions: ProjectRosterCollision[];
  advisory: true;
}
