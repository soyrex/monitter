<script lang="ts">
  import { onMount, setContext, untrack, type Snippet } from 'svelte';
import ArrowRightLeft from "@lucide/svelte/icons/arrow-right-left";
  import Check from "@lucide/svelte/icons/check";
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import CircleStop from "@lucide/svelte/icons/circle-stop";
  import Copy from "@lucide/svelte/icons/copy";
  import GitFork from "@lucide/svelte/icons/git-fork";
  import GitBranch from "@lucide/svelte/icons/git-branch";
  import FolderGit2 from "@lucide/svelte/icons/folder-git-2";
  import Inbox from "@lucide/svelte/icons/inbox";
  import Maximize2 from "@lucide/svelte/icons/maximize-2";
  import MessageSquare from "@lucide/svelte/icons/message-square";
  import MoreHorizontal from "@lucide/svelte/icons/more-horizontal";
  import Paperclip from "@lucide/svelte/icons/paperclip";
  import Pencil from "@lucide/svelte/icons/pencil";
  import Reply from "@lucide/svelte/icons/reply";
  import Share2 from "@lucide/svelte/icons/share-2";
  import Terminal from "@lucide/svelte/icons/terminal";
  import type { Agent, ApprovalRequest, Collaboration, ComputerActivity, Goal, MailBatch, Message, QueuedMessage, RunEvent, Snapshot, Task, TaskGitStatus, TaskMessagesPage } from '$lib/types';
  import type { UnifiedSubagent } from '$lib/unified-subagents';
  import type { OptimisticMessage } from '$lib/pane-outbox-types';
  import { autonaming } from '$lib/autoname-state';
  import { floating } from '$lib/floating';
  import { forkBoundaryLabel, isBlankReasoning, isCancellationMessage, isContextClearedMessage, modelSettingsChangeLabel, subagentThreadLink, showThinkingFallback, toolPresentation, type ConversationActivityItem } from '$lib/activity-grouping';
  import { splitOperatorMessage } from '$lib/operator-sharing';
  import { participantColour } from '$lib/shared-chat';
  import { chatDay } from '$lib/chat-dates';
  import { isLanBrowser, isOwnerRelayBrowser, isOwnerRelayReconnecting, isOwnerRelayDisconnectedError, subscribeOwnerRelayConnection } from '$lib/lan';
  import ObserverIndicator from '$lib/components/ObserverIndicator.svelte';
  import AnimatedTitle from '$lib/components/AnimatedTitle.svelte';
  import TaskActivity from '$lib/components/TaskActivity.svelte';
  import MessagePane from '$lib/components/MessagePane.svelte';
  import TranscriptVirtualList from '$lib/components/TranscriptVirtualList.svelte';
  import AgentExchange from '$lib/components/AgentExchange.svelte';
  import { liveTranscriptActivity, transcriptExchangeGroups } from '$lib/transcript-notices';
  import RunActivity from '$lib/components/RunActivity.svelte';
  import JevDecisionCard from '$lib/components/JevDecisionCard.svelte';
  import UnifiedSubagentItem from '$lib/components/UnifiedSubagentItem.svelte';
  import ThinkingStatus from '$lib/components/ThinkingStatus.svelte';
  import MessageMeta from '$lib/components/MessageMeta.svelte';
  import ChatDateDivider from '$lib/components/ChatDateDivider.svelte';
  import ResponseMetadata from '$lib/components/ResponseMetadata.svelte';
  import Markdown from '$lib/components/Markdown.svelte';
  import AttachmentList from '$lib/components/AttachmentList.svelte';
  import ExpandableUserRequest from '$lib/components/ExpandableUserRequest.svelte';
  import SparkleField from '$lib/components/SparkleField.svelte';
  import NativeMailInbox from '$lib/components/NativeMailInbox.svelte';
  import { createTranscriptBuffer } from '$lib/transcript-buffer.svelte';
  import { captureTranscriptAnchor, mergeOlderTranscriptMessages } from '$lib/ui-sync';
  import { perfMark, perfMeasure } from '$lib/perf-phases';

  type Avatar = Snippet<[Agent | null | undefined, number?]>;
  type Delivery = Snippet<[OptimisticMessage]>;
  type EmptySnippet = Snippet;
  type CollaborationRecord = Collaboration;

  let {
    active,
    task,
    agent,
    snapshot,
    conversationItems,
    optimisticMessages,
    steeringMessages,
    confirmedDeliveryIds,
    pendingApprovals,
    selectedTaskStarting,
    goal,
    goalNote,
    clearingGoal,
    goalClearError,
    onClearGoal,
    gitStatus = null,
    onOpenGit = () => {},
    computerTools,
    scrollRevision,
    busy,
    canShare,
    observers = [],
    showHeader,
    mobile = false,
    avatarVisual,
    messageAvatar,
    deliveryStatus,
    maximised,
    rightSidebar,
    queuedMessages,
    composer,
    subagentDock,
    senderName,
    operatorMessageText,
    approvalEventText,
    collaborations,
    turnBoundaryEvents = [],
    subagents,
    collaborationWasSteering = () => false,
    menuOpen,
    onMenuChange,
    formatTime,
    onOpenSubagent,
    onOpenCollaboration = () => {},
    onOpenApproval,
    onLoadFullEventDetail,
    liveError = '',
    onStop,
    onEditTask,
    onShare,
    onHandoff,
    onCopyMessage,
    onReplyMessage,
    onForkMessage,
    onMaximise,
    getTaskMessages,
  }: {
    active: boolean;
    task: Task;
    agent: Agent | null;
    snapshot: Snapshot;
    conversationItems: ConversationActivityItem[];
    optimisticMessages: OptimisticMessage[];
    steeringMessages: QueuedMessage[];
    confirmedDeliveryIds: Record<string, true>;
    pendingApprovals: ApprovalRequest[];
    selectedTaskStarting: boolean;
    goal: Goal | null;
    goalNote: string;
    clearingGoal: boolean;
    goalClearError: string;
    onClearGoal: () => void;
    gitStatus?: TaskGitStatus | null;
    onOpenGit?: () => void;
    computerTools: ComputerActivity[];
    scrollRevision: number;
    busy: boolean;
    canShare: boolean;
    observers?: string[];
    showHeader: boolean;
    mobile?: boolean;
    avatarVisual: Avatar;
    messageAvatar: Snippet<[Agent | null | undefined]>;
    deliveryStatus: Delivery;
    maximised: boolean;
    rightSidebar: EmptySnippet;
    queuedMessages?: EmptySnippet;
    composer: EmptySnippet;
    subagentDock: EmptySnippet;
    senderName: (message: Message) => string | null;
    operatorMessageText: (value: string) => string;
    approvalEventText: (request: ApprovalRequest) => string;
    turnBoundaryEvents?: RunEvent[];
    collaborations: CollaborationRecord[];
    subagents: UnifiedSubagent[];
    collaborationWasSteering?: (value: CollaborationRecord) => boolean;
    menuOpen: boolean;
    onMenuChange: (open: boolean) => void;
    formatTime: (value: number) => string;
    onOpenSubagent: (value: UnifiedSubagent) => void;
    onOpenCollaboration?: (value: CollaborationRecord) => void;
    onOpenApproval: (request: ApprovalRequest) => void;
    onLoadFullEventDetail: (event: RunEvent, onChunk: (detail: string) => void) => Promise<string>;
    liveError?: string;
    onStop: () => void;
    onEditTask: () => void;
    onShare: () => void;
    onHandoff: () => void;
    onCopyMessage: (message: Message) => void;
    onReplyMessage: (message: Message) => void;
    onForkMessage: (message: Message) => void;
    onMaximise: () => void;
    getTaskMessages?: (taskId: string, beforeId?: string, limit?: number) => Promise<TaskMessagesPage>;
  } = $props();

  let composerHeight = $state(0);
  let transcriptTailDistance = $state(0);
  const composerHidden = $derived(mobile ? Math.min(transcriptTailDistance, composerHeight) : 0);

  function measureComposer(node: HTMLElement) {
    const measure = () => composerHeight = node.getBoundingClientRect().height;
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    measure();
    return { destroy: () => observer.disconnect() };
  }

  // The keyed transcript is recreated when the selected task changes.
  setContext('monitter-markdown-task-id', task.id);

  let taskMenuAnchor = $state<HTMLButtonElement>();
  let conversationRoot = $state<HTMLElement>();
  const nativeDesktopInbox = typeof window !== 'undefined' && Boolean((window as any).__TAURI_INTERNALS__) && !isLanBrowser();
  let inboxView = $state(false);
  let inboxTouched = false;
  let inboxTaskId = '';
  type TranscriptDisplay = { task: Task; agent: Agent | null; settings: Snapshot['settings']; agents: Agent[]; mailBatches: NonNullable<Snapshot['mailBatches']>; conversationItems: ConversationActivityItem[]; turnBoundaryEvents: RunEvent[]; optimisticMessages: OptimisticMessage[]; steeringMessages: QueuedMessage[]; confirmedDeliveryIds: Record<string, true>; collaborations: CollaborationRecord[]; subagents: UnifiedSubagent[]; hasPendingApprovals: boolean; selectedTaskStarting: boolean };
  const taskMailBatches = $derived((snapshot.mailBatches ?? []).filter(batch => batch.taskId === task.id));
  const transcriptFingerprint = $derived(JSON.stringify({ conversationItems, turnBoundaryEvents, mailBatches: taskMailBatches, optimisticMessages, steeringMessages, confirmedDeliveryIds, taskStatus: task.status, collaborations, subagents, hasPendingApprovals: pendingApprovals.length > 0, selectedTaskStarting }));
  const transcriptBuffer = createTranscriptBuffer<TranscriptDisplay>(
    () => task.id,
    () => ({ task, agent, settings: snapshot.settings, agents: snapshot.agents, mailBatches: taskMailBatches, conversationItems, turnBoundaryEvents, optimisticMessages, steeringMessages, confirmedDeliveryIds, collaborations, subagents, hasPendingApprovals: pendingApprovals.length > 0, selectedTaskStarting }),
    () => transcriptFingerprint,
  );
  const display = $derived(transcriptBuffer.value());
  const displayTask = $derived(display.task);
  const displayAgent = $derived(display.agent);
  let olderMessages = $state<Message[]>([]);
  let nextHistoryCursor = $state<string | null | undefined>();
  let transcriptList: { restoreItemAnchor: (key: string, offset: number) => Promise<boolean> } | undefined = $state();
  let historyLoading = $state(false);
  let historyError = $state('');
  let relayHistoryReady = $state(false);
  let relayHistoryError = $state('');
  let relayHistoryPending = 0;
  let relayHistoryGeneration = 0;
  let relayHistoryTaskId = '';
  let loadedEarlierHistory = false;
  let retryEarlierAfterReconnect = false;
  // The owner relay starts with metadata only. Refresh just this open chat's
  // bounded tail, including after a reconnect or a revision reset.
  async function refreshRelayHistory(generation = relayHistoryGeneration, taskId = relayHistoryTaskId) {
    if (!getTaskMessages || !taskId || relayHistoryPending === generation || isOwnerRelayReconnecting()) return;
    relayHistoryPending = generation;
    try {
      const page = await getTaskMessages(taskId, undefined, 64);
      if (generation !== relayHistoryGeneration || taskId !== relayHistoryTaskId) return;
      if (!loadedEarlierHistory) nextHistoryCursor = page.nextBeforeId;
      relayHistoryReady = true;
      relayHistoryError = '';
    } catch (reason) {
      if (generation !== relayHistoryGeneration || taskId !== relayHistoryTaskId) return;
      if (!isOwnerRelayDisconnectedError(reason)) relayHistoryError = reason instanceof Error ? reason.message : String(reason);
    } finally { if (relayHistoryPending === generation) relayHistoryPending = 0; }
  }
  $effect(() => {
    if (!isOwnerRelayBrowser() || !getTaskMessages) return;
    const taskId = task.id;
    const generation = ++relayHistoryGeneration;
    relayHistoryTaskId = taskId;
    relayHistoryReady = false;
    relayHistoryError = '';
    nextHistoryCursor = undefined;
    loadedEarlierHistory = false;
    olderMessages = [];
    historyLoading = false;
    historyError = '';
    retryEarlierAfterReconnect = false;
    const refreshConnectedHistory = () => {
      if (generation !== relayHistoryGeneration || isOwnerRelayReconnecting()) return;
      void refreshRelayHistory(generation, taskId);
      if (retryEarlierAfterReconnect) void loadEarlierMessages();
    };
    const stopConnection = subscribeOwnerRelayConnection(connected => {
      if (connected) untrack(refreshConnectedHistory);
    });
    const timer = setInterval(() => {
      if (typeof document !== 'undefined' && document.visibilityState === 'hidden') return;
      refreshConnectedHistory();
    }, 2000);
    const onVisibilityChange = () => {
      if (typeof document === 'undefined' || document.visibilityState === 'hidden') return;
      untrack(refreshConnectedHistory);
    };
    if (typeof document !== 'undefined') document.addEventListener('visibilitychange', onVisibilityChange);
    return () => {
      stopConnection();
      clearInterval(timer);
      if (typeof document !== 'undefined') document.removeEventListener('visibilitychange', onVisibilityChange);
      if (relayHistoryGeneration === generation) relayHistoryGeneration++;
    };
  });
  const displayExchangeGroups = $derived(transcriptExchangeGroups(display.conversationItems));
  const displayExchangeMembers = $derived(new Set([...displayExchangeGroups.values()].flatMap(events => events.slice(1).map(event => event.id))));
  const displayItems = $derived.by(() => {
    const items = [...display.conversationItems];
    const existing = new Set(items.flatMap(item => item.type === 'message' ? [item.value.id] : []));
    for (const message of olderMessages) if (!existing.has(message.id)) items.push({ type: 'message', value: message });
    const at = (item: ConversationActivityItem) => item.type === 'message' || item.type === 'activity' ? item.value.createdAt
      : item.type === 'approval' ? item.value.resolvedAt ?? item.value.createdAt
      : item.values[0]?.createdAt ?? 0;
    return items.filter(item => item.type !== 'activity' || !displayExchangeMembers.has(item.value.id)).sort((left, right) => at(left) - at(right));
  });
  const baseTranscriptMessageCount = $derived(display.conversationItems.filter(item => item.type === 'message').length);
  const hasEarlierMessages = $derived(!!getTaskMessages && (nextHistoryCursor === undefined ? baseTranscriptMessageCount >= 64 : nextHistoryCursor !== null));
  const displayOptimisticMessages = $derived(display.optimisticMessages);
  const displaySteeringMessages = $derived(display.steeringMessages);
  const displayConfirmedDeliveryIds = $derived(display.confirmedDeliveryIds);
  const displayCollaborations = $derived(display.collaborations);
  const displaySubagents = $derived(display.subagents);
  const displayMailBatches = $derived(display.mailBatches);
  const displayDateBreaks = $derived.by(() => {
    const hiddenMessageIds = new Set(displayMailBatches.map(batch => batch.messageId));
    let previousDay: number | null = null;
    return displayItems.map(item => {
      if (item.type === 'message' && hiddenMessageIds.has(item.value.id)) return null;
      const at = item.type === 'message' || item.type === 'activity' ? item.value.createdAt
        : item.type === 'approval' ? item.value.resolvedAt ?? item.value.createdAt
        : item.values[0]?.createdAt;
      if (at === undefined) return null;
      const day = chatDay(at);
      if (day === null || day === previousDay) return null;
      previousDay = day;
      return at;
    });
  });
  // The inbox is a live surface, even when the chat transcript is held while
  // the user reads older history. Keep the durable mail cards on the current
  // snapshot so an agent's later check is visible without forcing the reader
  // back to the bottom of the conversation.
  const liveMailInboxes = $derived.by(() => {
    const latest = new Map<string, MailBatch>();
    for (const batch of taskMailBatches) {
      const key = `${batch.source}\u0000${batch.nativeAccountId ?? batch.accountLabel}`;
      const current = latest.get(key);
      if (!current || (batch.updatedAt || batch.createdAt) > (current.updatedAt || current.createdAt)) latest.set(key, batch);
    }
    return [...latest.values()].sort((a, b) => (b.updatedAt || b.createdAt) - (a.updatedAt || a.createdAt));
  });
  const displayMailInboxes = $derived(liveMailInboxes);
  $effect(() => {
    const currentTaskId = task.id;
    const hasNativeInbox = taskMailBatches.some(batch => !!batch.nativeAccountId);
    if (currentTaskId !== inboxTaskId) {
      inboxTaskId = currentTaskId;
      inboxTouched = false;
    }
    if (!inboxTouched) inboxView = nativeDesktopInbox && hasNativeInbox;
  });
  const displayLatestUserRequest = $derived(displayItems.flatMap(item => item.type === 'message' && item.value.role === 'user' ? [item.value] : []).at(-1));
  const displayThinking = $derived.by(() => {
    if (displayTask.status !== 'running' || display.hasPendingApprovals) return false;
    const latest = displayItems.at(-1);
    return showThinkingFallback(displayItems, true) || (latest?.type === 'reasoning-group' && latest.values.every(isBlankReasoning));
  });
  const usageExhausted = $derived(/(?:credits? exhausted|usage limit|rate limit|quota[^\n]*exhaust|limit reached|out of credits)/i.test(liveError));
  function handleFollowChange(following: boolean) {
    transcriptBuffer.setFollowing(following);
    // Paged rows are also retained in the bridge snapshot. Drop the detached
    // display overlay on release so deleted history cannot be resurrected and
    // updated history cannot be shadowed by an old page copy.
    if (following && olderMessages.length) olderMessages = [];
  }
  async function loadEarlierMessages() {
    if (!getTaskMessages || historyLoading || !hasEarlierMessages) return;
    if (isOwnerRelayBrowser() && isOwnerRelayReconnecting()) { retryEarlierAfterReconnect = true; return; }
    const requestedTaskId = task.id, generation = relayHistoryGeneration;
    const persistedMessages = display.conversationItems.flatMap(item => item.type === 'message' && item.value.taskId === task.id ? [item.value] : []);
    const beforeId = nextHistoryCursor ?? [...persistedMessages].sort((left, right) => left.createdAt - right.createdAt)[0]?.id;
    if (!beforeId) { nextHistoryCursor = null; return; }
    historyLoading = true;
    retryEarlierAfterReconnect = false;
    historyError = '';
    const viewport = conversationRoot?.querySelector<HTMLElement>('.messages');
    const viewportAnchor = transcriptBuffer.held() ? captureTranscriptAnchor(viewport) : null;
    try {
      const page = await getTaskMessages(task.id, beforeId, 64);
      if (isOwnerRelayBrowser() && (generation !== relayHistoryGeneration || requestedTaskId !== relayHistoryTaskId)) return;
      if (page.messages.some(message => message.taskId !== task.id)) throw new Error('History page did not match this chat.');
      olderMessages = mergeOlderTranscriptMessages(olderMessages, page.messages);
      loadedEarlierHistory = true;
      nextHistoryCursor = page.nextBeforeId === beforeId ? null : page.nextBeforeId;
      if (viewportAnchor) await transcriptList?.restoreItemAnchor(viewportAnchor.key, viewportAnchor.offset);
    } catch (reason) {
      if (isOwnerRelayBrowser() && (generation !== relayHistoryGeneration || requestedTaskId !== relayHistoryTaskId)) return;
      if (isOwnerRelayBrowser() && isOwnerRelayDisconnectedError(reason)) retryEarlierAfterReconnect = true;
      else historyError = reason instanceof Error ? reason.message : String(reason);
    } finally { if (!isOwnerRelayBrowser() || generation === relayHistoryGeneration) historyLoading = false; }
  }
  function routedLifecycle(item: UnifiedSubagent, title: string): UnifiedSubagent {
    if (title === 'Collaboration queued') return { ...item, status: 'queued', activity: `${item.agentName} was assigned` };
    if (title === 'Peer delivery started') return { ...item, status: 'running', activity: `${item.agentName} started working` };
    if (/completed$/i.test(title)) return { ...item, status: 'completed', activity: `${item.agentName} finished` };
    if (/error$/i.test(title)) return { ...item, status: 'error', activity: `${item.agentName} needs attention` };
    if (/interrupted$/i.test(title)) return { ...item, status: 'interrupted', activity: `${item.agentName} stopped` };
    return { ...item, activity: title };
  }
  function exchangePeerName(event: RunEvent): string | undefined {
    const record = displayCollaborations.find(record => record.id === event.detail);
    if (!record) return undefined;
    const id = record.fromTaskId === displayTask.id ? record.toAgentId : record.toTaskId === displayTask.id ? record.fromAgentId : undefined;
    return display.agents.find(agent => agent.id === id)?.name;
  }
  function subagentForEvents(events: RunEvent[]) {
    const collaborationId = events.find(event => event.kind === 'collaboration')?.detail;
    if (collaborationId) {
      const match = displaySubagents.find(item => item.collaborationId === collaborationId);
      if (match) return routedLifecycle(match, events.at(-1)?.title ?? 'Subagent activity');
    }
    for (const event of [...events].reverse()) {
      const activity = subagentThreadLink(event);
      if (!activity) continue;
      const threadIds = [activity.agentThreadId, ...activity.receiverThreadIds].filter((value): value is string => !!value);
      const match = displaySubagents.find(item => !!item.agentThreadId && threadIds.includes(item.agentThreadId));
      if (match) return { ...match, activity: toolPresentation(event, match.status === 'running').label };
    }
    return null;
  }
  onMount(() => { perfMark('transcript-mounted'); perfMeasure('chat-switch.open-to-mount', 'chat-open', 'transcript-mounted'); });
</script>

{#if showHeader}<div class="conversation-head task-heading pane-task-header">
    <div class="task-heading-identity">
      <span class="avatar task-header-avatar" aria-label={agent?.name ?? 'Agent'}>{@render avatarVisual(agent, 18)}</span>
      <h1 class="task-title"><AnimatedTitle text={task.title} active={$autonaming[`task:${task.id}`]}/><button class="icon task-title-edit" aria-label="Task settings" title="Edit task" onclick={onEditTask}><Pencil size={14}/></button></h1>
    </div>
    <div class="task-actions">
      {#if nativeDesktopInbox}<button class="mail-view-toggle" type="button" aria-label={inboxView ? 'Show chat' : 'Show inbox'} title={inboxView ? 'Show chat' : 'Show inbox'} onclick={() => { inboxTouched = true; inboxView = !inboxView; if (inboxView) transcriptBuffer.setFollowing(true); }}>{#if inboxView}<MessageSquare size={14}/>Chat{:else}<Inbox size={14}/>Inbox{/if}</button>{/if}
      <ObserverIndicator names={observers}/>
      {@render rightSidebar()}
      <div class="task-overflow">
        <button bind:this={taskMenuAnchor} class="icon" aria-label="Chat actions" aria-haspopup="menu" aria-expanded={menuOpen} onclick={()=>onMenuChange(!menuOpen)}><MoreHorizontal size={17}/></button>
        {#if menuOpen && taskMenuAnchor}<div use:floating={{anchor:taskMenuAnchor}} class="task-menu floating-panel" role="menu" aria-label="Chat actions">
          <button role="menuitem" disabled={busy || task.status === 'running'} title={task.status === 'running' ? 'Stop the current turn before handing off' : 'Continue this chat with another harness'} onclick={()=>{onMenuChange(false);onHandoff();}}><ArrowRightLeft size={15}/>Hand off…</button>
          {#if canShare}<button role="menuitem" onclick={()=>{onMenuChange(false);onShare();}}><Share2 size={15}/>Share</button>{/if}
          <button role="menuitem" onclick={()=>{onMenuChange(false);onMaximise();}}><Maximize2 size={15}/>{maximised ? 'Restore layout' : 'Maximise'}</button>
        </div>{/if}
      </div>
    </div>
  </div>
{/if}
<section class="conversation" bind:this={conversationRoot}>
    <SparkleField active={task.status === 'running'} animation={snapshot.settings.activityAnimation ?? 'sparkles'} extent={snapshot.settings.activityAnimationExtent ?? 20} pane />
    <TaskActivity goal={null} onclear={onClearGoal} tools={computerTools} onstop={onStop} disabled={busy} />
    {#if inboxView && nativeDesktopInbox}
      <div class="mail-inbox-surface" aria-label="Mail inbox">
        {#key displayTask.id}<NativeMailInbox taskId={displayTask.id} agentId={displayTask.agentId} inboxes={displayMailInboxes}/>{/key}
      </div>
    {:else}
      <MessagePane {active} thinking={displayThinking} pendingUpdates={transcriptBuffer.pendingUpdates()} onfollowchange={handleFollowChange} onscrollchange={(distance) => transcriptTailDistance = distance} resetKey={`task:${task.id}:${scrollRevision}`} stickyRequest={!!displayLatestUserRequest}>
      {#snippet header()}
        {#if hasEarlierMessages || historyError}<div class="history-pager">
          {#if hasEarlierMessages}<button type="button" aria-label="Load earlier messages" disabled={historyLoading} onclick={() => void loadEarlierMessages()}>{historyLoading ? 'Loading earlier messages…' : 'Load earlier messages'}</button>{/if}
          {#if historyError}<span role="status">{historyError}</span>{/if}
        </div>{/if}
      {/snippet}
      <TranscriptVirtualList
        bind:this={transcriptList}
        items={displayItems}
        getKey={(item) => item.type === 'tool-group' || item.type === 'reasoning-group' || item.type === 'process-group' ? `${item.type}:${item.values[0].id}` : item.value.id}
        stickyKey={displayLatestUserRequest?.id ?? null}
        {active}>
        {#snippet children(item, index)}
          {@const dateBreak = displayDateBreaks[index]}
          {#if dateBreak !== null && dateBreak !== undefined}<ChatDateDivider at={dateBreak}/>{/if}
          {#if item.type === 'activity'}
            {@const inlineSubagent=subagentForEvents([item.value])}
            {#if item.value.kind === 'collaboration'}
              <AgentExchange events={displayExchangeGroups.get(item.value.id) ?? [item.value]} record={displayCollaborations.find(record => record.id === item.value.detail)} taskId={displayTask.id} peer={inlineSubagent} peerName={exchangePeerName(item.value)} messages={display.conversationItems.flatMap(entry => entry.type === 'message' && entry.value.collaborationId === item.value.detail ? [entry.value] : [])} onopen={onOpenSubagent}/>
            {:else if item.value.kind === 'jevDecision'}<JevDecisionCard event={item.value} onloaddetail={onLoadFullEventDetail}/>
            {:else if inlineSubagent}<div class="subagent-inline"><UnifiedSubagentItem item={inlineSubagent} onclick={onOpenSubagent}/></div>
            {:else}<RunActivity active={active && !transcriptBuffer.held()} event={item.value} onloaddetail={onLoadFullEventDetail}/>
            {/if}
          {:else if item.type === 'reasoning-group'}
            <RunActivity active={active && !transcriptBuffer.held()} events={item.values} onloaddetail={onLoadFullEventDetail} running={liveTranscriptActivity(item.values, display.conversationItems, displayTask.status === 'running', display.turnBoundaryEvents, [...display.optimisticMessages, ...display.steeringMessages].map(message => message.id)) && !display.hasPendingApprovals}>
              {#snippet avatar()}{@render messageAvatar(displayAgent)}{/snippet}
            </RunActivity>
          {:else if item.type === 'tool-group'}
            {@const inlineSubagent=subagentForEvents(item.values)}
            {#if inlineSubagent}<div class="subagent-inline"><UnifiedSubagentItem item={inlineSubagent} onclick={onOpenSubagent}/></div>{:else}<RunActivity active={active && !transcriptBuffer.held()} events={item.values} onloaddetail={onLoadFullEventDetail} processTree compressed={display.settings.compressToolCalls === true} running={liveTranscriptActivity(item.values, display.conversationItems, displayTask.status === 'running', display.turnBoundaryEvents, [...display.optimisticMessages, ...display.steeringMessages].map(message => message.id))}/>{/if}
          {:else if item.type === 'process-group'}
            <RunActivity active={active && !transcriptBuffer.held()} events={item.values} approvals={item.approvals} processGroups={item.groups} onapproval={onOpenApproval} onloaddetail={onLoadFullEventDetail} processTree running={liveTranscriptActivity(item.values, display.conversationItems, displayTask.status === 'running', display.turnBoundaryEvents, [...display.optimisticMessages, ...display.steeringMessages].map(message => message.id))}/>
          {:else if item.type === 'approval'}
            {@const approvalText=approvalEventText(item.value)}
            <button class={`approval-inline ${item.value.status}`} onclick={()=>onOpenApproval(item.value)} title={approvalText} aria-label={`${approvalText}. Open approval history`}><span>{approvalText}</span><time>{formatTime(item.value.resolvedAt ?? item.value.createdAt)}</time></button>
          {:else}
            {@const message=item.value}
            {@const mailBatch=displayMailBatches.find(batch => batch.messageId === message.id)}
            {@const settingsChange=modelSettingsChangeLabel(message)}
            {@const forkBoundary=forkBoundaryLabel(message)}
            {#if mailBatch}<!-- The durable live inbox is rendered at the transcript foot. -->
            {:else if isContextClearedMessage(message)}<div class="context-cleared-event" role="separator" aria-label={`Context Cleared at ${formatTime(message.createdAt)}`}><span aria-hidden="true"></span><time datetime={new Date(message.createdAt).toISOString()}>{formatTime(message.createdAt)} · Context Cleared</time><span aria-hidden="true"></span></div>
            {:else if settingsChange}<div class="context-cleared-event" role="separator" aria-label={`${settingsChange} at ${formatTime(message.createdAt)}`}><span aria-hidden="true"></span><time datetime={new Date(message.createdAt).toISOString()}>{formatTime(message.createdAt)} · {settingsChange}</time><span aria-hidden="true"></span></div>
            {:else if forkBoundary}<div class="context-cleared-event" role="separator" aria-label={`${forkBoundary} at ${formatTime(message.createdAt)}`}><span aria-hidden="true"></span><time datetime={new Date(message.createdAt).toISOString()}>{formatTime(message.createdAt)} · {forkBoundary}</time><span aria-hidden="true"></span></div>
            {:else if isCancellationMessage(message)}<div class="cancellation-event" role="status"><CircleStop size={15} aria-hidden="true"/><MessageMeta name={message.text} createdAt={message.createdAt}/></div>
            {:else if !message.collaborationId || !displayCollaborations.find(value => value.id === message.collaborationId)}
              {@const optimistic=displayOptimisticMessages.find(item=>item.id===message.id)}
              {@const steering=displaySteeringMessages.find(item=>item.id===message.id)}
              {@const confirmed=displayConfirmedDeliveryIds[message.id]}
              {@const mcpName=message.role==='user' ? message.externalMcpSenderName : null}
              {@const operator=message.role === 'user' && !mcpName ? splitOperatorMessage(message.text.replace(/^\[Two human operators are collaborating[^\n]*\]\n/, '')) : null}
              {@const humanName=operator?.name ?? (message.role==='user' && !mcpName ? senderName(message) : null)}
              {@const messageAgent=message.senderAgentId ? display.agents.find(agent=>agent.id===message.senderAgentId) : message.role==='assistant' ? displayAgent : null}
              <article class:mcp-agent={!!mcpName} class:user={message.role==='user'} class:tinted={message.role==='user' && !mcpName && (display.settings.tintUserMessages || !!humanName)} style:--participant-colour={humanName ? participantColour(humanName) : undefined} data-participant={humanName ?? undefined} class:sticky-user-request={message.role==='user' && message.id===displayLatestUserRequest?.id} class:system={message.role==='system'} class:final-answer={message.role==='assistant' && message.phase==='final_answer'} class:optimistic-message={!!optimistic || !!steering} class="message" data-message-phase={message.phase} data-live-entry={message.streamStatus==='streaming'} data-delivery-status={steering?.status ?? optimistic?.status} aria-label={message.role==='user' && message.id===displayLatestUserRequest?.id ? 'Latest user request' : undefined}>
                <div class="message-bubble">
                <MessageMeta name={senderName(message) ?? (message.role==='user' ? 'You' : message.role==='assistant' ? (messageAgent?.name ?? (message.senderAgentId ? 'Previous agent' : displayAgent?.name ?? 'Agent')) : 'System')} createdAt={message.createdAt}>
                  {#snippet avatar()}{#if mcpName}<span class="message-avatar" aria-hidden="true">🤖</span>{:else if humanName}<span class="avatar message-avatar human-avatar" title={humanName}>{humanName.slice(0, 1).toUpperCase()}</span>{:else}{@render messageAvatar(messageAgent)}{/if}{/snippet}
                  {#if steering}<span class="steering-status" data-steering-status={steering.status} role="status" aria-label={steering.status === 'sending' ? 'Steering' : steering.status === 'error' ? 'Needs attention' : 'Queued'}>{steering.status === 'sending' ? 'Steering' : steering.status === 'error' ? 'Needs attention' : 'Queued'}</span>{:else if optimistic}{@render deliveryStatus(optimistic)}{/if}
                  {#snippet actions()}{#if message.role === 'user' || message.role === 'assistant'}<span class="message-actions" aria-label="Message actions"><button type="button" title="Copy message text" aria-label="Copy message text" disabled={!message.text} onclick={() => onCopyMessage(message)}><Copy size={13}/></button><button type="button" title="Attach message to reply" aria-label="Attach message to reply" disabled={!message.text} onclick={() => onReplyMessage(message)}><Reply size={14}/></button><button type="button" title="Fork chat through this message" aria-label="Fork chat through this message" disabled={message.streamStatus === 'streaming'} onclick={() => onForkMessage(message)}><GitFork size={13}/></button></span>{/if}{/snippet}
                </MessageMeta>
                {#if message.role==='user' && message.id===displayLatestUserRequest?.id}<ExpandableUserRequest text={mcpName ? message.text : operatorMessageText(message.text)}/>
                {:else if message.role==='assistant' && message.streamStatus==='streaming'}<div class="streaming-text" data-stream-text>{message.text}</div>
                {:else}<Markdown text={message.role==='user' && !mcpName ? operatorMessageText(message.text) : message.text} preserveLineBreaks={message.role==='user'}/>{/if}
                <AttachmentList attachments={message.attachments ?? []}/>
                {#if steering?.attachmentIds.length}<small class="steering-attachments"><Paperclip size={11}/>{steering.attachmentIds.length} attachment{steering.attachmentIds.length === 1 ? '' : 's'}</small>{/if}
                {#if message.streamStatus==='streaming'}<small class="delivery-status" role="status">Receiving…</small>{:else if message.streamStatus==='interrupted'}<small class="delivery-status">Partial reply · interrupted</small>{/if}
                {#if confirmed}<span class="delivery-status sent-check" data-delivery-status="sent" role="status" aria-label="Sent" title="Sent"><Check size={13} aria-hidden="true"/></span>{/if}
                </div>
                {#if message.role==='assistant' && message.responseMetadata}<ResponseMetadata metadata={message.responseMetadata}/>{/if}
              </article>
            {/if}
          {/if}
        {/snippet}
        {#snippet footer()}
          {#if !displayItems.length && !display.hasPendingApprovals}
            {#if isOwnerRelayBrowser() && !relayHistoryReady}<div class="blank-conversation" role="status"><p>{relayHistoryError ? 'Could not load messages.' : 'Loading messages…'}</p></div>
            {:else if displayTask.status === 'error'}<div class="blank-conversation failed" role="status"><CircleAlert size={24}/><h2>This chat stopped before replying</h2><p>{liveError || 'The harness reported an error before any output arrived.'}</p><p class="blank-hint">Send a message to try again, or check Timeline for details.</p></div>
            {:else}<div class="blank-conversation"><Terminal size={24}/><h2>No messages yet</h2><p>Describe what you want this agent to do. Its actual output will appear here.</p></div>{/if}
          {/if}
          {#if showThinkingFallback(displayItems, displayTask.status==='running' || display.selectedTaskStarting, display.hasPendingApprovals)}
            <ThinkingStatus active={active && !transcriptBuffer.held()} starting={displayTask.status!=='running'} running={displayTask.status==='running'} startedAt={displayLatestUserRequest?.createdAt}>{#snippet avatar()}{@render messageAvatar(displayAgent)}{/snippet}</ThinkingStatus>
          {/if}
        {/snippet}
      </TranscriptVirtualList>
      </MessagePane>
    {/if}
    {#if isOwnerRelayBrowser() && relayHistoryError}<div class="history-pager" role="status"><span>{relayHistoryError}</span><button type="button" onclick={() => void refreshRelayHistory()}>Retry loading messages</button></div>{/if}
    {#if transcriptBuffer.held() && task.status === 'error'}<p class="live-transcript-notice" role="status">{liveError || 'This task stopped with an error.'}</p>{/if}
    {#if queuedMessages}<div class="queued-messages-float">{@render queuedMessages()}</div>{/if}
    <TaskActivity {goal} {goalNote} onclear={onClearGoal} clearing={clearingGoal} clearError={goalClearError} tools={[]} onstop={onStop} disabled={busy} docked />
    {#if gitStatus?.repository}
      <button class="git-changes-bar" type="button" aria-label={`Open Git changes: ${gitStatus.branch ?? 'Detached HEAD'}, ${gitStatus.files.length} changed ${gitStatus.files.length === 1 ? 'file' : 'files'}`} title="Open Git changes" onclick={onOpenGit}>
        <GitBranch size={13} aria-hidden="true"/>
        <code>{gitStatus.branch ?? 'Detached HEAD'}</code>
        {#if gitStatus.worktree}<span class="git-worktree" title="Linked Git worktree"><FolderGit2 size={12} aria-hidden="true"/>Worktree</span>{/if}
        <span>{gitStatus.files.length}{gitStatus.truncated ? '+' : ''} {gitStatus.files.length === 1 ? 'file changed' : 'files changed'}</span>
      </button>
    {/if}
  <div class="composer-area" class:git-docked={gitStatus?.repository === true} class:mobile-auto-hide={mobile} use:measureComposer style:--composer-hidden={`${composerHidden}px`}>
    {#if !inboxView || !nativeDesktopInbox}
      {#if usageExhausted}<div class="handoff-suggestion" role="status"><span>Usage credits exhausted.</span><button type="button" onclick={onHandoff} disabled={busy || task.status === 'running'}><ArrowRightLeft size={14}/>Hand off…</button></div>{/if}
      {@render composer()}
    {/if}
    {@render subagentDock()}
  </div>
</section>

<style>
  .avatar { display:grid; flex:none; place-items:center; width:23px; height:23px; border-radius:6px; color:var(--on-accent); background:var(--accent); font:calc(11px * var(--interface-font-ratio,1)) var(--mono); }
  .avatar :global(img) { width:100%; height:100%; object-fit:cover; border-radius:inherit; }
  .icon { display:grid; place-items:center; width:var(--density-control-size); height:var(--density-control-size); border-radius:6px; }
  .icon:hover { background:var(--soft); }
  .handoff-suggestion{display:flex;align-items:center;justify-content:space-between;gap:10px;margin:0 20px 8px;padding:8px 10px;border:1px solid color-mix(in srgb,var(--danger,#c44c79) 42%,var(--line));border-radius:8px;background:color-mix(in srgb,var(--danger,#c44c79) 8%,var(--panel));font-size:calc(12px * var(--interface-font-ratio,1));}.handoff-suggestion span{color:var(--danger,#c44c79);font-weight:600}.handoff-suggestion button{display:inline-flex;align-items:center;gap:5px;padding:5px 7px;border-radius:5px;background:var(--soft);color:var(--ink);font:inherit}.handoff-suggestion button:hover:not(:disabled){background:var(--panel)}.handoff-suggestion button:disabled{opacity:.55}
  .floating-panel { position:fixed; inset:auto; z-index:50; margin:0; box-sizing:border-box; overflow:auto; overscroll-behavior:contain; padding:5px; border:1px solid var(--line); border-radius:9px; color:var(--ink); background:var(--panel); box-shadow:0 12px 30px #0003; }
  .pane-task-header { grid-column: 1 / -1; grid-row: 1; }
  .task-heading-identity { display:flex; align-items:center; gap:10px; flex:1; min-width:0; }
  .conversation { --chat-content-max-width:900px; position:relative; display:flex; min-width:0; min-height:0; flex:1; flex-direction:column; grid-column:1; grid-row:2; }
  .mail-inbox-surface { display:flex; min-width:0; min-height:0; flex:1; flex-direction:column; gap:12px; overflow:auto; padding:12px var(--chat-side-padding,clamp(18px,3vw,36px)); }
  .mail-inbox-surface > :global(.mail-batch) { width:100%; }
  .mail-view-toggle { display:inline-flex; align-items:center; gap:6px; min-height:29px; padding:0 9px; border:1px solid var(--line); border-radius:7px; color:var(--muted); background:var(--panel); font:500 calc(10px * var(--interface-font-ratio,1)) var(--mono); }
  .mail-view-toggle:hover { color:var(--ink); background:var(--soft); }
  .history-pager{display:flex;align-items:center;justify-content:center;gap:10px;padding:5px 8px;background:color-mix(in srgb,var(--paper) 92%,transparent);font-size:calc(10px * var(--interface-font-ratio,1))}.history-pager button{padding:5px 10px;border:1px solid var(--line);border-radius:6px;color:var(--muted);background:var(--panel);font:inherit}.history-pager button:hover:not(:disabled){color:var(--ink);background:var(--soft)}.history-pager button:disabled{opacity:.55}.history-pager span{color:#bd655b}
  .live-transcript-notice { flex:none; margin:0; padding:7px var(--chat-side-padding, clamp(25px,4vw,50px)); border-top:1px solid var(--line); color:#bd655b; background:var(--paper); font-size:calc(11px * var(--interface-font-ratio,1)); }
  .queued-messages-float { position:relative; z-index:2; flex-shrink:0; filter:drop-shadow(0 3px 8px #0002) drop-shadow(0 10px 24px #0004); }
  .composer-area { position:relative; flex-shrink:0; }
  .composer-area.mobile-auto-hide { margin-bottom:calc(-1 * var(--composer-hidden)); transform:translateY(var(--composer-hidden)); transition:margin-bottom 80ms linear,transform 80ms linear; }
  .composer-area.mobile-auto-hide:focus-within,
  .composer-area.mobile-auto-hide:has(:global(.composer.expanded)) { margin-bottom:0; transform:none; }
  .composer-area:has(:global(.composer.expanded)) { position:static; }
  .composer-area :global(.subagent-dock) { width:100%; max-width:100%; min-width:0; }
  .composer-area.git-docked :global(.composer-box) { border-top-left-radius:0; border-top-right-radius:0; }
  .git-changes-bar { display:flex; align-items:center; gap:7px; width:min(var(--chat-content-max-width, 900px), calc(100% - (2 * var(--density-composer-margin-inline, 12px)))); box-sizing:border-box; margin:0 auto -1px; padding:6px 9px; overflow:hidden; border:1px solid var(--line); border-bottom-left-radius:0; border-bottom-right-radius:0; border-top-left-radius:7px; border-top-right-radius:7px; color:var(--muted); background:color-mix(in srgb, var(--panel) 92%, var(--ink)); font:500 calc(10px * var(--interface-font-ratio, 1)) / 1.2 var(--mono); text-align:left; }
  .git-changes-bar:hover { color:var(--ink); border-color:color-mix(in srgb, var(--accent) 42%, var(--line)); background:color-mix(in srgb, var(--panel) 82%, var(--accent)); }
  .git-changes-bar :global(svg) { flex:none; color:var(--accent-ink, var(--accent)); }
  .git-changes-bar code { min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; color:inherit; }
  .git-changes-bar .git-worktree { display:inline-flex; align-items:center; gap:4px; flex:none; margin-left:2px; padding-left:7px; border-left:1px solid var(--line); color:var(--muted); }
  .git-changes-bar .git-worktree :global(svg) { color:inherit; }
  .git-changes-bar span { flex:none; margin-left:auto; white-space:nowrap; color:var(--muted); }
  .conversation-head { background:var(--paper); display:flex; flex-shrink:0; overflow:visible; align-items:flex-start; justify-content:space-between; gap:20px; padding:25px clamp(25px,4vw,50px) 17px; border-bottom:1px solid var(--line); }
  .task-heading { align-items:center; padding-top:13px; padding-bottom:13px; }
  .conversation-head h1 { flex:1; min-width:0; margin:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; font-size:calc(22px * var(--interface-font-ratio,1)); }
  .task-heading-identity > h1 { font-size:calc(13.2px * var(--interface-font-ratio,1)); }
  .conversation-head h1 :global(.animated-title) { display:block; min-width:0; overflow:hidden; white-space:nowrap; text-overflow:ellipsis; }
  .task-actions { display:flex; flex:none; align-items:center; gap:7px; }
  .pane-task-header > .task-actions { margin-left:auto; flex:none; flex-wrap:nowrap; }
  .task-heading-identity > .task-header-avatar { flex:none; width:var(--density-header-avatar-size); height:var(--density-header-avatar-size); }
  .task-title { display:inline-flex; min-width:0; align-items:center; gap:5px; }
  .task-title-edit { flex:none; opacity:0; color:var(--muted); transition:opacity .12s ease,color .12s ease; }
  .task-title:focus-within .task-title-edit { opacity:1; }
  @media (hover:hover) and (pointer:fine) { .task-heading:hover .task-title-edit { opacity:1; } }
  .task-title-edit:hover { color:var(--ink); }
  .task-overflow { position:relative; }
  .task-menu { display:grid; grid-auto-rows:min-content; align-content:start; width:max-content; min-width:155px; max-width:min(240px,calc(100vw - 24px)); height:max-content; max-height:min(320px,calc(100vh - 24px)); overflow-y:auto; overflow-x:hidden; }
  .task-menu button { display:flex; width:100%; min-height:32px; height:auto; flex:none; align-self:stretch; box-sizing:border-box; gap:7px; align-items:center; padding:7px; text-align:left; }
  .message { max-width:100%; margin:12px 0; }
  .message-bubble { position:relative; }
  .message-actions { display:inline-flex; flex:none; align-items:center; gap:2px; max-width:0; overflow:hidden; color:var(--muted); opacity:0; visibility:hidden; pointer-events:none; transform:translateX(12px); transition:max-width .16s ease, opacity .12s ease, transform .16s ease, visibility 0s linear .16s; }
  .message-bubble:hover .message-actions,.message-bubble:focus-within .message-actions { max-width:76px; opacity:1; visibility:visible; pointer-events:auto; transform:translateX(0); transition-delay:0s; }
  .message-actions button { display:grid; place-items:center; width:23px; height:23px; padding:0; border:0; border-radius:5px; color:inherit; background:transparent; cursor:pointer; }
  .message-actions button:hover:not(:disabled),.message-actions button:focus-visible { color:var(--accent-ink,var(--accent)); background:var(--soft); }
  .message-actions button:focus-visible { outline:2px solid var(--accent); outline-offset:1px; }
  .message-actions button:disabled { opacity:.3; cursor:not-allowed; }
  .approval-inline { display:flex; align-items:baseline; width:100%; min-height:30px; gap:8px; margin:0 0 4px; padding:4px 2px; border:0; color:var(--muted); background:transparent; text-align:left; font:calc(11px * var(--interface-font-ratio,1)) var(--interface-font,"IBM Plex Sans",sans-serif); }
  .approval-inline > span { min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
  .approval-inline:hover,.approval-inline:focus-visible { color:var(--ink); text-decoration:underline; text-decoration-color:var(--accent); text-underline-offset:3px; }
  .approval-inline time { margin-left:auto; flex:none; color:var(--muted); font:calc(9px * var(--interface-font-ratio,1)) var(--mono); }
  .approval-inline.denied { color:#a54c44; }
  .subagent-inline { margin:0 0 8px; }
  .subagent-inline :global(.subagent-item) { border-color:var(--line); background:color-mix(in srgb,var(--accent) 4%,var(--panel)); }
  .message[data-participant] .human-avatar { background:color-mix(in srgb,var(--participant-colour) 25%,var(--panel));color:var(--ink); }
  .message.user { width:fit-content; margin-left:auto; }
  .message.user .message-bubble { padding:12px 14px; border:1px solid color-mix(in srgb,var(--ink) 14%,var(--soft)); border-radius:10px 10px 3px 10px; background:var(--soft); box-shadow:none; }
  .message.user.tinted .message-bubble { border-color:color-mix(in srgb,var(--participant-colour,var(--accent)) 32%,var(--soft)); background:color-mix(in srgb,var(--participant-colour,var(--accent)) 16%,var(--panel)); }
  .message.user.mcp-agent .message-bubble { background:color-mix(in srgb,#9972db 16%,var(--panel)); border-color:color-mix(in srgb,#9972db 32%,var(--soft)); }
  .message.final-answer { width:fit-content; }
  .message.final-answer .message-bubble { padding:12px 14px; border:1px solid color-mix(in srgb,#4f9d69 18%,var(--line)); border-radius:10px 10px 10px 3px; background:color-mix(in srgb,#4f9d69 7%,var(--panel)); }
  .message.system .message-bubble { padding-left:12px; border-left:2px solid var(--line); color:var(--muted); }
  .cancellation-event { display:flex; align-items:center; gap:8px; min-height:30px; margin:2px 0 9px; padding:4px 2px; color:var(--muted); }
  .cancellation-event :global(.message-meta) { flex:1; min-width:0; margin:0; }
  .cancellation-event :global(.message-meta time) { margin-left:auto; }
  .cancellation-event :global(svg) { flex:none; color:#b56a54; }
  .context-cleared-event { display:flex; align-items:center; gap:10px; margin:5px 0 18px; color:var(--muted); font:calc(9px * var(--interface-font-ratio,1)) var(--mono); text-transform:uppercase; letter-spacing:.045em; white-space:nowrap; }
  .context-cleared-event > span { height:1px; flex:1; background:var(--line); }
  .context-cleared-event time { flex:none; }
  .optimistic-message .message-bubble { border:1px solid color-mix(in srgb,var(--accent) 35%,var(--line)); }
  .delivery-status { display:inline-flex; align-items:center; margin-left:auto; color:var(--muted); font:calc(9px * var(--interface-font-ratio,1)) var(--mono); text-transform:uppercase; letter-spacing:.04em; }
  .delivery-status.sent-check, :global(.message-bubble .delivery-status[data-delivery-status="sending"]), :global(.message-bubble .delivery-status[data-delivery-status="sent"]) { position:absolute; right:2px; bottom:2px; display:flex; width:13px; height:13px; align-items:center; justify-content:center; margin:0; transform:scale(.8); transform-origin:bottom right; }
  .steering-status { display:inline-flex; align-items:center; margin-left:auto; padding:2px 6px; border:1px solid color-mix(in srgb,var(--accent) 38%,var(--line)); border-radius:999px; color:var(--accent); background:color-mix(in srgb,var(--accent) 8%,var(--panel)); font:600 calc(9px * var(--interface-font-ratio,1)) var(--mono); text-transform:uppercase; letter-spacing:.04em; }
  .steering-status[data-steering-status="queued"] { color:var(--muted); border-color:var(--line); background:var(--panel); }
  .steering-status[data-steering-status="error"] { color:#bd655b; border-color:color-mix(in srgb,#bd655b 38%,var(--line)); background:color-mix(in srgb,#bd655b 7%,var(--panel)); }
  .steering-attachments { display:flex; align-items:center; gap:4px; margin-top:7px; color:var(--muted); font:calc(10px * var(--interface-font-ratio,1)) var(--mono); }
  :global(.delivery-status[data-delivery-status="sending"]) { color:var(--accent); }
  :global(.delivery-status[data-delivery-status="not-confirmed"]) { color:#bd655b; }
  .message :global(.markdown) { font-size:var(--chat-font-size,13px); line-height:var(--chat-line-height,1.65); }
  /* A live reply patches one text node. Reparse its Markdown once, when the
     provider marks it complete, instead of replacing HTML on every token. */
  .streaming-text { min-width:0; max-width:100%; white-space:pre-wrap; overflow-wrap:anywhere; font-size:var(--chat-font-size,13px); line-height:var(--chat-line-height,1.65); }
  .message-avatar { width:20px; height:20px; flex-shrink:0; border-radius:5px; font-size:calc(10px * var(--interface-font-ratio,1)); }
  .human-avatar { background:var(--accent); color:var(--on-accent); }
  .blank-conversation { display:grid; min-height:260px; place-content:center; justify-items:center; max-width:360px; margin:auto; color:var(--muted); text-align:center; }
  .blank-conversation :global(svg) { color:var(--accent); }
  .blank-conversation h2 { margin:10px 0 5px; color:var(--ink); font-size:calc(15px * var(--interface-font-ratio,1)); }
  .blank-conversation p { margin:0; font-size:calc(12.5px * var(--interface-font-ratio,1)); line-height:1.55; }
  .blank-conversation.failed { max-width:440px; }
  .blank-conversation.failed :global(svg) { color:var(--danger,#bd655b); }
  .blank-conversation.failed p:not(.blank-hint) { color:var(--ink); font-family:var(--mono); font-size:calc(12px * var(--interface-font-ratio,1)); overflow-wrap:anywhere; }
  .blank-conversation .blank-hint { margin-top:10px; }
  @media (hover:none),(pointer:coarse) { .task-title-edit { opacity:1; pointer-events:auto; } .message-actions { max-width:78px; opacity:1; pointer-events:auto; transform:none; } .approval-inline { min-height:44px; padding-block:8px; } }
  @media (prefers-reduced-motion:reduce) { .message-actions { transition:none; } }

  @container workspace-pane (width < 1000px) { .conversation { --chat-side-padding:20px; } .conversation-head { padding-left:20px; padding-right:20px; } }
  @media (max-width:640px) { .conversation-head { padding:12px; gap:8px; } .conversation-head h1 { font-size:calc(18px * var(--interface-font-ratio,1)); } .task-actions { flex-wrap:wrap; } }
  @media (max-height:500px) { .conversation-head { padding-top:10px; padding-bottom:10px; gap:6px; } .task-heading { padding-top:10px; } }
</style>
