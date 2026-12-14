<script lang="ts">
  import { desktopAppearance } from '$lib/desktop-appearance';
  import { localUuid, isLanBrowser, isOwnerRelayBrowser, isOwnerRelayReconnecting, isOwnerRelayDisconnectedError, isOwnerRelayReconnectPersistent, OwnerRelayDisconnectedError, subscribeOwnerRelayConnection } from '$lib/lan';
  import { OWNER_RELAY_DISCONNECTED_MESSAGE } from '$lib/owner-relay-error.js';
  import { workspaceShareOpen, workspaceShareTaskId } from '$lib/workspace-panels';
  import { responsiveBrand } from '$lib/responsive-brand';
  import { DEFAULT_SURFACE_TINT, setSurfaceTint, surfaceTint } from '$lib/surface-tint';
  import { borderOpacity, DEFAULT_BORDER_OPACITY, setBorderOpacity } from '$lib/border-opacity';
  import { appTheme, appThemes, appThemePreset, applyThemeContrast, mixThemeColour, setAppTheme, setAppThemeAccent, setAppThemeContrast, type AppThemeId, type AppThemeSelection } from '$lib/app-theme';
  import { appearanceKey, browserChromeKey } from '$lib/appearance-key';
  import { initMotion, motionPreference, motionView, setMotionPreference, type MotionPreference } from '$lib/motion';
  import { outgoingVisual, conversationMotion } from '$lib/navigation-motion';
  import { tabStripFade } from '$lib/tab-strip-fade';
  import { collectWorkspaceSidebarTabs, settingsTabTitle, terminalTabTitle, type SidebarWorkspaceTab } from '$lib/workspace-sidebar-tabs';
  import { normalizeSettingsCategory } from '$lib/settings-navigation';
  import { loadSidebarViewPreference, saveSidebarViewPreference, type SidebarViewClient } from '$lib/sidebar-view-preference';
  import { interfaceScaleStore, seedViewerInterfaceScale, setViewerInterfaceScale, watchViewerInterfaceScales, type ViewerType } from '$lib/interface-scale';
  import "../../app.css";
  import AnimatedTitle from "./AnimatedTitle.svelte";
  import WorkspaceLoadingScreen from "./WorkspaceLoadingScreen.svelte";
  import MessageMeta from "./MessageMeta.svelte";
  import RichMarkdownComposer from './LazyRichMarkdownComposer.svelte';
  import VoiceRecorder from './VoiceRecorder.svelte';
  import NativeSpeechRecorder from './NativeSpeechRecorder.svelte';
  import IdeaListPane from './IdeaListPane.svelte';
  import { captureWatchInterjection, projectWatchInterjection, type WatchInterjectionState } from '$lib/watch-interjection';
  import AgentDashboard from './AgentDashboard.svelte';
  import LayoutDashboard from '@lucide/svelte/icons/layout-dashboard';
  import WatchPane from './WatchPane.svelte';
  import { reconcileQuestionDrafts } from '$lib/question-drafts';
  import CompanionMode from './CompanionMode.svelte';
  import { isCompanionAvailable } from '$lib/companion-voice';
  import { mobileSpeechMode, nativeSpeechPlatform } from '$lib/mobile-speech';
  import ChatDateDivider from "./ChatDateDivider.svelte";
  import { chatDay } from '$lib/chat-dates';
  import { autoGrowTextarea } from '$lib/textarea-autogrow';
  import { autonaming } from "$lib/autoname-state";
  import { getContext, setContext, onMount, tick, untrack } from "svelte";
  import { sidebarReorder } from "$lib/sidebar-reorder";
  import { mobileViewport } from '$lib/mobile-viewport';
  import SidebarResize from "./SidebarResize.svelte";
  import SidebarClock from "./SidebarClock.svelte";
  import PaneNotice from "./PaneNotice.svelte";
  import SettingsPane from "./SettingsPane.svelte";
  import AcpAgentPicker from "./AcpAgentPicker.svelte";
  import { saveSettingsPatch } from "$lib/settings-save";
  import { setTerminalTheme, terminalTheme, terminalThemes, type TerminalThemeId } from '$lib/terminal-theme';
  import MentionComposer from "./MentionComposer.svelte";
  import ChannelMembers from "./ChannelMembers.svelte";
  import QueuedMessages from "./QueuedMessages.svelte";
  import { channelCommands, parseChannelCommand, resolveChannelAgent } from "$lib/channel-commands";
  import { completeVimCommand, parseVimCommand, parseVimWindowKey, vimCommandHelp, type VimCommand, type VimTabTarget } from "$lib/vim-commands";
  import { mentionedAgentIds } from "$lib/mentions";
  import { isTauri } from "@tauri-apps/api/core";
  import { invokeCommand } from '$lib/command-invoke';
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import Bot from "@lucide/svelte/icons/bot";
  import Archive from "@lucide/svelte/icons/archive";
  import Info from "@lucide/svelte/icons/info";
  import Activity from "@lucide/svelte/icons/activity";
  import Clock from "@lucide/svelte/icons/clock";
  import Check from "@lucide/svelte/icons/check";
  import ChartPie from "@lucide/svelte/icons/chart-pie";
  import Cog from "@lucide/svelte/icons/cog";
  import CornerDownLeft from "@lucide/svelte/icons/corner-down-left";
  import ArrowRightLeft from "@lucide/svelte/icons/arrow-right-left";
  import GitFork from "@lucide/svelte/icons/git-fork";
  import ArrowLeft from "@lucide/svelte/icons/arrow-left";
  import Menu from "@lucide/svelte/icons/menu";
  import Search from "@lucide/svelte/icons/search";
  import ChevronDown from "@lucide/svelte/icons/chevron-down";
  import ChevronRight from "@lucide/svelte/icons/chevron-right";
  import Cloud from "@lucide/svelte/icons/cloud";
  import Command from "@lucide/svelte/icons/command";
  import Folder from "@lucide/svelte/icons/folder";
  import FileText from "@lucide/svelte/icons/file-text";
  import ImageIcon from "@lucide/svelte/icons/image";
  import FileIcon from "@lucide/svelte/icons/file";
  import FileCode from "@lucide/svelte/icons/file-code";
  import Code from "@lucide/svelte/icons/code";
  import Rocket from "@lucide/svelte/icons/rocket";
  import Globe from "@lucide/svelte/icons/globe";
  import Palette from "@lucide/svelte/icons/palette";
  import Database from "@lucide/svelte/icons/database";
  import Wrench from "@lucide/svelte/icons/wrench";
  import Layers from "@lucide/svelte/icons/layers";
  import Briefcase from "@lucide/svelte/icons/briefcase";
  import HardDrive from "@lucide/svelte/icons/hard-drive";
  import LoaderCircle from "@lucide/svelte/icons/loader-circle";
  import MessageSquare from "@lucide/svelte/icons/message-square";
  import MessageSquarePlus from "@lucide/svelte/icons/message-square-plus";
  import MoreHorizontal from "@lucide/svelte/icons/more-horizontal";
  import MoveDiagonal from "@lucide/svelte/icons/move-diagonal";
  import Maximize2 from "@lucide/svelte/icons/maximize-2";
  import Minimize2 from "@lucide/svelte/icons/minimize-2";
  import PanelRight from "@lucide/svelte/icons/panel-right";
  import Paperclip from "@lucide/svelte/icons/paperclip";
  import Pencil from "@lucide/svelte/icons/pencil";
  import Play from "@lucide/svelte/icons/play";
  import Plus from "@lucide/svelte/icons/plus";
  import Radio from "@lucide/svelte/icons/radio";
  import Save from "@lucide/svelte/icons/save";
  import Settings2 from "@lucide/svelte/icons/settings-2";
  import Square from "@lucide/svelte/icons/square";
  import Terminal from "@lucide/svelte/icons/terminal";
  import SquareTerminal from "@lucide/svelte/icons/square-terminal";
  import Trash2 from "@lucide/svelte/icons/trash-2";
  import Wifi from "@lucide/svelte/icons/wifi";
  import X from "@lucide/svelte/icons/x";
  import type {
    Agent,
    Collaboration,
    Goal,
    Channel,
    Host,
    ProbeResult,
    Project,
    Provider,
    SidebarView,
    Snapshot,
    Settings,
    Task,
    ModelSettings,
    ModelCatalog,
    TerminalTarget,
    TaskGitStatus,
    Attachment,
    AttachmentTarget,
    Message,
    AttachmentFileData,
    ApprovalDecision,
    ApprovalRequest,
    ApprovalRule,
    Sandbox,
    RunEvent,
    CodexAccount,
    UsageOverview,
    UsageRefreshPolicy,
    JevRoutePlan,
    SubagentTranscriptEntry,
    SlashCommand,
    JsonValue,
  } from "$lib/types";
  import { getBridge } from "$lib/bridge";
  import ChannelTranscriptPane from '$lib/components/ChannelTranscriptPane.svelte';
  import { contrastForeground } from '$lib/accent-contrast';
  import { activeOperatorShare, formatOperatorMessage, splitOperatorMessage, sharedTaskIds } from '$lib/operator-sharing';
  import {
    applyProviderChoice,
    capabilityFor,
    clampLevelToCapability,
    denormalizePermission,
    deriveProviderKey,
    detectProviderFromLaunch,
    friendlyPermissionLabel,
    friendlyProviderName,
    getProviderOption,
    isAgyHeadlessLaunch,
    isLevelSupported,
    NORMALIZED_PERMISSIONS,
    normalizeStoredSandbox,
    PERMISSION_CAPABILITIES,
    permissionDescription,
    UI_PROVIDER_CATALOG,
    type NormalizedPermission,
    type ProviderKey,
  } from '$lib/agent-permissions';
  import Modal from "$lib/components/Modal.svelte";
  import { activeModal, activeModalCount } from "$lib/active-modal";
  import Markdown from "$lib/components/Markdown.svelte";
  import CommandPalette from "$lib/components/CommandPalette.svelte";
  import { activeComputerTools } from "$lib/activity";
  import { groupConversationActivity, isCancellationEvent, isNativeMessageTransportArtifact, withAcpFinalAnswers } from '$lib/activity-grouping';
  import { projectBoardChannels, projectBoardId } from '$lib/project-board-channels';
  import UnifiedSubagentVisor from '$lib/components/UnifiedSubagentVisor.svelte';
  import UnifiedSubagentSidebar from '$lib/components/UnifiedSubagentSidebar.svelte';
  import { activeUnifiedSubagent, unifiedSubagentInitials, unifiedSubagentsFromSnapshot, unifiedSubagentStatus, type UnifiedSubagent } from '$lib/unified-subagents';
  import { sidebarChildAgents, sidebarRootTasks, type SidebarChildAgent } from '$lib/sidebar-child-agents';
  import ThinkingStatus from "$lib/components/ThinkingStatus.svelte";
  import StartingTaskPane from '$lib/components/StartingTaskPane.svelte';
  import UsageRings from '$lib/components/UsageRings.svelte';
  import ProviderIcon from '$lib/components/ProviderIcon.svelte';
  import SlashCommandPalette, { type SlashPaletteItem } from '$lib/components/SlashCommandPalette.svelte';
  import { usageRingMap } from '$lib/usage-ring-data';
  import SessionCost from '$lib/components/SessionCost.svelte';
  import { contextCleared } from '$lib/context-usage-data';
  import ContextUsageBar from '$lib/components/ContextUsageBar.svelte';
  import { composerContextUsage } from '$lib/context-usage-data';
  import ApprovalDock from "$lib/components/ApprovalDock.svelte";
  import MessagePane from "$lib/components/MessagePane.svelte";
  import TranscriptVirtualList from '$lib/components/TranscriptVirtualList.svelte';
  import GitPane from "$lib/components/GitPane.svelte";
  import RunSummary from "$lib/components/RunSummary.svelte";
  import TimelinePane from "$lib/components/TimelinePane.svelte";
  import PaneGrid from '$lib/components/PaneGrid.svelte';
  import PaneSurface from '$lib/components/PaneSurface.svelte';
  import RootSurfaceLifecycle from '$lib/components/RootSurfaceLifecycle.svelte';
  import ObserverIndicator from '$lib/components/ObserverIndicator.svelte';
  import TaskTranscript from '$lib/components/TaskTranscript.svelte';
  import SparkleField from '$lib/components/SparkleField.svelte';
  import { createTranscriptBuffer } from '$lib/transcript-buffer.svelte';
  import { perfMark } from '$lib/perf-phases';
  import AppSurface from './AppSurface.svelte';
  import type { PaneLayout, PaneLayoutPreset, PaneTabTransfer } from '$lib/panes';
  import { balancePaneLayout, createPanePresetLayout, MAX_WORKSPACE_PANES, paneIds, panePresetDimensions } from '$lib/panes';
  import { paneRemovalDecision, paneTabCount, remapPromotedPaneId, remapQueuedPaneRemovals } from '$lib/pane-lifecycle';
  import { normalizeTabOrder, type TabKey } from '$lib/tab-order';
  import { createPaneLocalState } from '$lib/pane-local-state.svelte';
  import type { OptimisticMessage } from '$lib/pane-outbox-types';
  import { findPaneTabOwner, paneTabMatches, type PaneSurfaceHandle } from '$lib/pane-controller';
  import ArchivedChats from "$lib/components/ArchivedChats.svelte";
  import ModelPicker from '$lib/components/ModelPicker.svelte';
  import AgentModelPicker from '$lib/components/AgentModelPicker.svelte';
  import JevTierModelPicker from '$lib/components/JevTierModelPicker.svelte';
  import AccessPicker from '$lib/components/AccessPicker.svelte';
  import DraftPicker from '$lib/components/DraftPicker.svelte';
  import TerminalPane from '$lib/components/TerminalPane.svelte';
  import { liveBrowserTabs, browserLayoutRuntime } from '$lib/browser-runtime';
  import { guardBrowserResize } from '$lib/browser-resize';
  import BrowserTabPanel, { type BrowserTabMetadata, type BrowserViewport } from '$lib/components/BrowserTabPanel.svelte';
  import { terminalSessions, registerTerminal, closeTerminalSession, recentTerminalOutput } from '$lib/terminal-runtime';
  import AttachmentList from '$lib/components/AttachmentList.svelte';
  import ApprovalRequestCard from '$lib/components/ApprovalRequestCard.svelte';
  import SavedApprovalRules from '$lib/components/SavedApprovalRules.svelte';
  import {readBrowserFile,thumbnail,nativeBlob} from '$lib/attachment-files';
  import { floating } from "$lib/floating";
  import { tooltip } from "$lib/tooltip";
  import { loadWorkspaceSet, remapTerminalIds, saveWorkspaceSet, taskBelongsToWorkspace, workspaceForTask, type PersistedWorkspace, type PersistedWorkspaceSet, type WorkspaceKey } from '$lib/workspace-persistence';
  import { activeTasksForWorkspace, activityTasksForWorkspace, createSnapshotIndexes, type SnapshotIndexes } from '$lib/snapshot-indexes';
  import { createWorkspaceSaveScheduler } from '$lib/workspace-save-scheduler';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';

  // The in-app developer UI intentionally uses the authenticated browser bridge,
  // even though it is displayed in a Tauri WebView. Never treat that remote
  // renderer as bundled content when choosing native-only APIs.
  const nativeRuntime = !isLanBrowser() && isTauri();

  let { initialTaskId, embedded = false, paneId = 'main', active = true, parentSnapshot = null, snapshotIndexes = null, parentMobileSidebar = false, workspaceKey = 'all', parentGeometryRevision = '', parentBrowserVisible = true, parentBrowserResizing = false, onSnapshot, onTabDrop, onLayout, onSelection, onTerminalSelect, onWorkspaceChange, onSettingsSelect, onTabPointerStart, onClosePane, onAgentSettingsSelect, onExpandPane, onVimSplit, onVimWorkspace, onExistingChat, parentExpandedPaneId=null }:
    { initialTaskId?: string; embedded?: boolean; paneId?: string; active?: boolean; parentSnapshot?: Snapshot | null; snapshotIndexes?: SnapshotIndexes | null; parentMobileSidebar?: boolean; workspaceKey?: WorkspaceKey;
      onSnapshot?: (value: Snapshot) => void; onTabDrop?: (id: string, edge: DropEdge, data: PaneTabTransfer, before?: TabKey) => void | Promise<void>;
      parentExpandedPaneId?:string|null; parentGeometryRevision?:string; parentBrowserVisible?:boolean; parentBrowserResizing?:boolean; onExpandPane?:(id:string|null)=>void; onAgentSettingsSelect?:(draft:Agent)=>void; onClosePane?:(id:string)=>void; onLayout?: (mode: PaneLayoutPreset) => void; onSelection?: (taskId: string | null) => void; onTerminalSelect?: (id:string)=>void; onWorkspaceChange?:()=>void; onSettingsSelect?:(category?:string)=>void; onTabPointerStart?:(event:PointerEvent,tab:PaneTabTransfer)=>void; onVimSplit?:(id:string,axis:'horizontal'|'vertical')=>void; onVimWorkspace?:(id:string,command:VimCommand)=>Promise<void>; onExistingChat?:(kind:'task'|'channel',id:string,requester:string)=>boolean } = $props();
  type DropEdge = 'center' | 'left' | 'right' | 'top' | 'bottom';
  type AgentEditorState={draft:Agent|null;edits:Record<string,Agent>};
  type TabPayload = { watch?:boolean;ideaDraftKey?:string;settingsEditor?:AgentEditorState;settingsCategory?:string; tab: PaneTabTransfer; draft?: TaskDraft; document?: MarkdownDocument; browser?: BrowserTabMetadata; text?: string; attachments?:Attachment[]; attachmentContext?:string;recipients?:string[] };
  type MarkdownDocument = { taskId: string; path: string; title: string; kind?: 'markdown' | 'image' | 'pdf' | 'html' };
  type PaneState = { settingsEditor?:AgentEditorState;overviewOpen:boolean;settingsOpen:boolean;settingsCategory:string;openTerminalIds:string[];selectedTerminalId:string|null;openBrowserIds:string[];selectedBrowserId:string|null;browserTabs:Record<string,BrowserTabMetadata>;ideaDraftKeys?:Record<string,string>;openIdeaProjectIds:string[];selectedIdeaProjectId:string|null;openGitTaskIds:string[];selectedGitTaskId:string|null;openEmptyIds:string[];selectedEmptyId:string|null;documents:Record<string,MarkdownDocument>;openTaskIds:string[];openDraftIds:string[];openChannelIds:string[];tabOrder:TabKey[];taskDrafts:Record<string,TaskDraft>;drafts:Record<string,string>;selectedTaskId:string|null;currentDraftId:string|null;selectedChannelId:string|null;pane:typeof pane;focusedAgentId:string|null;focusedProjectId:string|null;showDetail:boolean;watchTaskIds?:string[];detailTab:'run'|'timeline'|'approvals'|'subagents';queuedAttachments:Record<string,Attachment[]>;attachmentContexts:Record<string,string>;channelRecipients:Record<string,string[]> };
  // Targeted copies replace JSON round-trips. Svelte 5 `$state` values are
  // Proxies, so structuredClone would throw; every copy below is explicit.
  function cloneAgent(agent: Agent): Agent {
    return {
      ...agent,
      acp: agent.acp ? { ...agent.acp, args: [...agent.acp.args] } : agent.acp,
      expertise: [...(agent.expertise ?? [])],
      responsibilities: [...(agent.responsibilities ?? [])],
      skills: [...(agent.skills ?? [])],
      ...(agent.jevModelTiers ? { jevModelTiers: { ...agent.jevModelTiers } } : {}),
      modelCuration: agent.modelCuration ? agent.modelCuration.map(entry => ({ ...entry })) : agent.modelCuration,
    };
  }
  function cloneAgentEditorState(draft: Agent | null, edits: Record<string, Agent>): AgentEditorState {
    return {
      draft: draft ? cloneAgent(draft) : null,
      edits: Object.fromEntries(Object.entries(edits).map(([id, agent]) => [id, cloneAgent(agent)])),
    };
  }
  let layout = $state<PaneLayout>({id:'main'}), activePaneId = $state('main');
  let sidebarSelected = $state(false);
  let pendingEmptyPaneIds = $state<string[]>([]);
  // Each AppSurface instance owns exactly one pane-local controller. The root
  // coordinates the layout tree; it no longer owns tab ordering or selection
  // history for every embedded pane.
  const paneLocal = createPaneLocalState();
  let expandedPaneId=$state<string|null>(null), focusStep=$state<0|1|2>(0), focusTarget=$state('');
  const workspaceExpansion=$derived(embedded?parentExpandedPaneId:expandedPaneId);
  const contentKey=$derived.by(()=>`${pane}:${pane==='task'?currentDraftId??selectedTaskId:pane==='channel'?selectedChannelId:pane==='terminal'?selectedTerminalId:pane==='browser'?selectedBrowserId:pane==='git'?selectedGitTaskId:pane==='ideas'?selectedIdeaProjectId:pane==='agent'?focusedAgentId:pane==='project'?focusedProjectId:''}`);
  function setPaneExpansion(id:string|null){if(embedded)onExpandPane?.(id);else{expandedPaneId=id;if(id)activePaneId=id;}}
  function resetTabExpansion(){focusStep=0;focusTarget='';if(workspaceExpansion===paneId)setPaneExpansion(null);}
  function expandTab(workspace=false){
    if(focusStep){resetTabExpansion();return;}
    focusTarget=contentKey;
    focusStep=workspace?2:1;
    if(workspace)setPaneExpansion(paneId);
  }
  export function maximizePane(){focusTarget=contentKey;focusStep=2;setPaneExpansion(paneId);}
  export function restorePaneLayout(){resetTabExpansion();}
  $effect(()=>{if(focusStep && (contentKey!==focusTarget || (focusStep===2 && workspaceExpansion!==paneId)))untrack(resetTabExpansion);});
  $effect(()=>{if(!embedded && expandedPaneId && (activePaneId!==expandedPaneId || !paneIds(layout).includes(expandedPaneId)))expandedPaneId=null;});

  let pointerTabDrag = $state<{tab:PaneTabTransfer;pointerId:number;startX:number;startY:number}|null>(null);
  let browserDragActive = $state(false);
  let browserResizeActive = $state(false);
  let workspaceTransition = $state(false);
  onMount(() => {
    if (embedded) return;
    return guardBrowserResize(suspended => { browserResizeActive = suspended; });
  });
  let paneRefs = $state<Record<string, PaneSurfaceHandle<PaneState, TabPayload>>>({});
  let paneSelections = $state<Record<string,string|null>>({});
  let workspaceReady = $state(false);
  let workspacePersistenceError = $state('');
  let workspacePersistenceDisabled = $state(false);
  let workspaceSet = $state<PersistedWorkspaceSet | null>(null);
  const unavailableTerminals = new Set<string>();
  let activeWorkspaceKey = $state<WorkspaceKey>('all');
  type SharedComposer = { text: string; attachments: Attachment[]; context?: string };
  const sharedComposers = getContext<Map<string, SharedComposer>>('monitter-task-composers') ?? new Map<string, SharedComposer>();
  setContext('monitter-task-composers', sharedComposers);
  const workspaceNavigation = getContext<{ task: (task: Task) => void; channel: (channel: Channel) => void; ideas: (project:Project) => void; draft: (payload: TabPayload) => Promise<void> }>('monitter-workspace-navigation')
    ?? { task: routeTaskWorkspace, channel: routeChannel, ideas: routeProjectIdeas, draft: moveDraftToWorkspace };
  setContext('monitter-workspace-navigation', workspaceNavigation);
  let compactDetail = $state(false);
  let compactTabs = $state(false);
  let queuedAttachments=$state<Record<string,Attachment[]>>({}), attachmentContexts=$state<Record<string,string>>({}), pendingUploads=$state<Record<string,boolean>>({});
  let voiceProcessing=$state<Record<string,boolean>>({}), voiceErrors=$state<Record<string,string>>({});
  let filePicker=$state<HTMLInputElement>();
  // Draft-form focus cascade: agent → project → composer textarea.
  type DraftPickerHandle = { focus: () => void; focusTrigger: () => void };
  let agentPicker = $state<DraftPickerHandle | null>(null);
  let projectPicker = $state<DraftPickerHandle | null>(null);
  let composerTextarea=$state<HTMLTextAreaElement>();
  let startingTaskTextarea=$state<HTMLTextAreaElement>();
  let lastDraftFocusId=$state<string|null>(null);
  type DraftComposerFocusTransfer = { draftId:string; phase:'starting'|'starting-focused'|'draft'|'task'; taskId?:string; token:number };
  let draftComposerFocusTransfer=$state<DraftComposerFocusTransfer|null>(null);
  let draftComposerFocusToken=0;
  function queueDraftComposerFocusTransfer(draftId:string,phase:DraftComposerFocusTransfer['phase'],taskId?:string) {
    draftComposerFocusTransfer={draftId,phase,taskId,token:++draftComposerFocusToken};
  }
  function beginDraftComposerFocusTransfer(draftId:string) {
    if(document.activeElement instanceof HTMLElement && document.activeElement.closest('.draft-composer')) queueDraftComposerFocusTransfer(draftId,'starting');
    else if(draftComposerFocusTransfer?.draftId===draftId) draftComposerFocusTransfer=null;
  }
  function finishDraftComposerFocusTransfer(draftId:string) {
    const transfer=draftComposerFocusTransfer;
    if(transfer?.draftId!==draftId || (transfer.phase!=='starting' && transfer.phase!=='starting-focused')) return;
    if(document.activeElement===startingTaskTextarea) queueDraftComposerFocusTransfer(draftId,'draft');
    else draftComposerFocusTransfer=null;
  }
  function focusTaskComposerAfterDraft(draftId:string,taskId:string) {
    if(draftComposerFocusTransfer?.draftId===draftId && document.activeElement===startingTaskTextarea) queueDraftComposerFocusTransfer(draftId,'task',taskId);
    else if(draftComposerFocusTransfer?.draftId===draftId) draftComposerFocusTransfer=null;
  }
  $effect(() => {
    const transfer=draftComposerFocusTransfer;
    if(!transfer) return;
    if(transfer.phase!=='task' && currentDraftId!==transfer.draftId) { draftComposerFocusTransfer=null; return; }
    const ready=transfer.phase==='starting' ? !!startingTaskDraft
      : transfer.phase==='draft' ? !startingTaskDraft
      : transfer.phase==='task' ? pane==='task' && !currentDraftId && selectedTaskId===transfer.taskId
      : false;
    if(!ready) return;
    void tick().then(() => {
      if(draftComposerFocusTransfer?.token!==transfer.token) return;
      const sameTarget=transfer.phase==='task'
        ? pane==='task' && !currentDraftId && selectedTaskId===transfer.taskId
        : pane==='task' && currentDraftId===transfer.draftId;
      if(!sameTarget) { draftComposerFocusTransfer=null; return; }
      const active=document.activeElement;
      if(active!==document.body && active!==document.documentElement) { draftComposerFocusTransfer=null; return; }
      const target=transfer.phase==='starting' ? startingTaskTextarea : composerTextarea;
      if(!target) { draftComposerFocusTransfer=null; return; }
      target.focus({preventScroll:true});
      if(transfer.phase==='starting') queueDraftComposerFocusTransfer(transfer.draftId,'starting-focused');
      else draftComposerFocusTransfer=null;
    });
  });
  function focusAgentPicker() {
    void tick().then(() => agentPicker?.focusTrigger());
  }
  function focusProjectPicker() {
    void tick().then(() => projectPicker?.focusTrigger());
  }
  function focusComposerTextarea() {
    void tick().then(() => {
      composerTextarea?.focus({ preventScroll: true });
      const length = composerTextarea?.value.length ?? 0;
      if (composerTextarea) composerTextarea.selectionStart = composerTextarea.selectionEnd = length;
    });
  }
  // When a draft tab opens, focus the Agent picker so the cascade begins.
  // We track the last draft ID we focused for so re-selecting the same draft
  // (e.g. via workspace restore) does not steal focus from a chat that the
  // user already started typing in.
  $effect(() => {
    const id = currentDraftId;
    if (!id || id === lastDraftFocusId) return;
    lastDraftFocusId = id;
    void tick().then(() => agentPicker?.focusTrigger());
  });
  const currentAttachments=$derived(queuedAttachments[currentDraftKey() ?? ''] ?? []);
  const filesBusy=$derived(pendingUploads[currentDraftKey() ?? ''] ?? false);
  let overviewOpen = $state(untrack(()=>!embedded));
  let settingsOpen = $state(false), settingsCategory = $state('appearance');
  let openChannelIds = $state<string[]>([]);
  let channelRecipients = $state<Record<string,string[]>>({});
  $effect(()=>{
    if (!embedded || !parentSnapshot) return;
    const next = parentSnapshot;
    snapshot = next;
    // Split panes no longer own bridge listeners. Reconcile their local
    // optimistic outbox whenever the root supplies a newer shared snapshot,
    // otherwise the persisted message appears beside its stale sending copy.
    untrack(() => reconcileOptimisticMessages(next));
  });
  $effect(()=>{ if(embedded) activeWorkspaceKey=workspaceKey; });
  $effect(()=>{ onSelection?.(selectedTaskId); });

  const bridge = getBridge();
  type BrowserBounds = Pick<BrowserViewport, 'x' | 'y' | 'width' | 'height'>;
  let codexAccounts = $state<CodexAccount[]>([]);
  let codexAccountsError = $state('');
  let codexAccountsLoading = $state(false);
  let codexAccountsLoaded = $state(false);
  type FileDocumentKind = 'markdown' | 'image' | 'pdf' | 'html';
  async function readFileDocument(kind: FileDocumentKind, taskId: string, href: string, basePath?: string) {
    if (kind === 'markdown') return bridge.readMarkdownFile(taskId, href, basePath);
    if (kind === 'image') return bridge.readImageFile(taskId, href, basePath);
    return bridge.readReportFile(taskId, href, basePath);
  }
  async function openFileDocument(kind: FileDocumentKind, taskId: string, href: string, basePath?: string) {
    const file = await readFileDocument(kind, taskId, href, basePath);
    let id = Object.keys(documents).find(key => openEmptyIds.includes(key) && documents[key].path === file.path);
    if (!id) {
      id = localUuid();
      documents[id] = { taskId, path: file.path, title: file.title, kind };
      openEmptyIds = [...openEmptyIds, id];
      rememberTab({ kind: 'empty', id });
    }
    documentContents[id] = 'dataUrl' in file ? file.dataUrl : file.content;
    delete documentErrors[id];
    saveCurrentDraft();
    selectedEmptyId = id; selectedTaskId = null; selectedChannelId = null; selectedTerminalId = null; currentDraftId = null;
    focusedAgentId = null; focusedProjectId = null; pane = 'empty';
  }
  const openMarkdownDocument = (taskId: string, href: string, basePath?: string) => openFileDocument('markdown', taskId, href, basePath);
  const openImageDocument = (taskId: string, href: string, basePath?: string) => openFileDocument('image', taskId, href, basePath);
  const openReportDocument = (taskId: string, href: string, basePath?: string) => openFileDocument(/\.(?:htm|html)(?:[?#]|$)/i.test(href) ? 'html' : 'pdf', taskId, href, basePath);
  // Every other local file type has no internal viewer; hand it to the OS
  // default application instead of leaving the link inert.
  const openFileExternally = (taskId: string, href: string, basePath?: string) => bridge.openTaskFile(taskId, href, basePath);
  setContext('monitter-open-markdown', openMarkdownDocument);
  setContext('monitter-open-image', openImageDocument);
  setContext('monitter-open-report', openReportDocument);
  setContext('monitter-open-file', openFileExternally);
  async function loadDocument(id: string) {
    const doc = documents[id];
    if (!doc || documentLoading[id]) return;
    documentLoading[id] = true;
    try {
      const file = await readFileDocument(doc.kind ?? 'markdown', doc.taskId, doc.path);
      if (documents[id]?.path !== doc.path) return;
      documentContents[id] = 'dataUrl' in file ? file.dataUrl : file.content;
      delete documentErrors[id];
    } catch (reason) { documentErrors[id] = text(reason); }
    finally { delete documentLoading[id]; }
  }
  $effect(() => {
    const id = pane === 'empty' ? selectedEmptyId : null;
    if (id && documents[id] && documentContents[id] === undefined && !documentErrors[id] && !documentLoading[id]) void loadDocument(id);
  });
  type SharedUsageState = { overview: UsageOverview | null; loading: boolean; error: string };
  const localUsageState = $state<SharedUsageState>({ overview: null, loading: true, error: '' });
  const usageState = getContext<SharedUsageState>('monitter-usage-overview') ?? localUsageState;
  setContext('monitter-usage-overview', usageState);
  const sidebarUsage = $derived(usageRingMap(usageState.overview, usageState.loading, usageState.error));
  async function refreshUsage(policy: UsageRefreshPolicy = 'if-stale') {
    if (!usageState.overview) usageState.loading = true;
    try {
      usageState.overview = await bridge.getUsageOverview(policy);
      usageState.error = '';
    } catch (reason) {
      if (!isOwnerRelayDisconnectedError(reason)) usageState.error = text(reason);
    } finally {
      usageState.loading = false;
    }
  }
  let usageRefreshTimer: number | undefined;
  function scheduleUsageRefresh() {
    if (embedded || usageRefreshTimer !== undefined) return;
    usageRefreshTimer = window.setTimeout(() => {
      usageRefreshTimer = undefined;
      void refreshUsage('cache-only');
    }, 500);
  }
  async function refreshCodexAccounts() {
    codexAccountsLoading = true;
    codexAccountsError = '';
    try { codexAccounts = await bridge.listCodexAccounts(); codexAccountsLoaded = true; }
    catch (reason) { if (!isOwnerRelayDisconnectedError(reason)) codexAccountsError = text(reason); }
    finally { codexAccountsLoading = false; }
  }
  onMount(() => { void refreshCodexAccounts(); });
  let mobileNativeSpeechBridge = $state(false);
  onMount(() => { mobileNativeSpeechBridge = nativeSpeechPlatform() !== null; });
  let companionAvailable = $state(false);
  let dashboardOpen = $state(false);
  let companionOpen = $state(false);
  let companionConnected = $state(false);
  let companionInitialTaskId = $state<string | null>(null);
  onMount(() => {
    if (embedded || !isOwnerRelayBrowser()) return;
    companionAvailable = isCompanionAvailable();
    return subscribeOwnerRelayConnection(connected => {
      companionConnected = connected;
      if (connected) debouncedReload();
    });
  });
  function openCompanion() {
    if (!companionAvailable || !snapshot) return;
    companionInitialTaskId = activePaneId === 'main' ? selectedTaskId : paneSelections[activePaneId] ?? selectedTaskId;
    companionOpen = true;
  }
  async function sendCompanionMessage(taskId: string, value: string) {
    if (isOwnerRelayReconnecting()) throw new OwnerRelayDisconnectedError();
    const target = snapshot?.tasks.find(task => task.id === taskId);
    if (!target || target.archived || target.channelId || snapshot?.agents.find(agent => agent.id === target.agentId)?.internal) {
      throw new Error('This chat is no longer available. Choose another chat.');
    }
    const message = value.trim();
    if (!message) throw new Error('Enter a message first.');
    const ticket = ++snapshotIssued;
    const result = await bridge.sendMessage(taskId, operatorPrompt(taskId, message), []);
    if (isSnapshot(result)) applySnapshot(result, ticket);
    else void reload();
  }
  async function resolveCompanionRequest(request: ApprovalRequest, action: () => Promise<Snapshot>) {
    if (isOwnerRelayReconnecting()) throw new OwnerRelayDisconnectedError();
    if (!snapshot?.approvalRequests.some(item => item.id === request.id && item.taskId === request.taskId && item.status === 'pending')) {
      throw new Error('This request has already been resolved or expired.');
    }
    const ticket = ++snapshotIssued;
    applySnapshot(await action(), ticket);
  }
  let motionReady = $state(false);
  onMount(() => { if (!embedded) motionReady = true; });
  onMount(() => {
    if (embedded) return;
    const colourScheme = window.matchMedia('(prefers-color-scheme: dark)'),
      update = () => { if (snapshot) syncBrowserChrome(snapshot.settings, $appTheme, $surfaceTint); };
    colourScheme.addEventListener('change', update);
    return () => colourScheme.removeEventListener('change', update);
  });
  $effect(() => {
    if (!embedded) {
      document.documentElement.style.setProperty('--surface-tint', `${$surfaceTint}%`);
    }
  });
  $effect(() => {
    if (!embedded) document.documentElement.style.setProperty('--border-opacity', `${$borderOpacity}%`);
  });
  const macPlatform = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);
  let tabIndexModifier = $state(false);
  const modifierLabel = macPlatform ? '⌘' : 'Ctrl+';
  const nativeMac = $derived(
    !embedded && typeof navigator !== "undefined" && nativeRuntime && /Mac/.test(navigator.userAgent));
  let nativeFullscreen = $state(false);
  onMount(() => {
    if (!nativeMac) return;
    let mounted = true, revision = 0;
    let timer: ReturnType<typeof setTimeout>;
    const updateFullscreen = () => {
      const request = ++revision;
      void getCurrentWindow().isFullscreen().then(value => {
        if (mounted && request === revision) nativeFullscreen = value;
      }).catch(() => { /* Keep the control clearance if native state is unavailable. */ });
    };
    const resized = () => { updateFullscreen(); clearTimeout(timer); timer = setTimeout(updateFullscreen, 200); };
    window.addEventListener('resize', resized);
    updateFullscreen();
    return () => { mounted = false; clearTimeout(timer); window.removeEventListener('resize', resized); };
  });
  // Bridge snapshots are immutable and replaced as a whole. Deep proxies make
  // every history/index traversal pay per-field reactive bookkeeping, even
  // though no UI code mutates these records. Keep form/composer state separate.
  let snapshot = $state.raw<Snapshot | null>(null),
    selectedTaskId = $state<string | null>(null),
    selectedChannelId = $state<string | null>(null),
    pane = $state<"empty" | "overview" | "task" | "channel" | "agent" | "project" | "terminal" | "browser" | "git" | "ideas" | "settings">(untrack(()=>embedded?"empty":"overview"));
  // Resolution must clear answers even while Watch has unmounted its composer.
  $effect(() => { if (snapshot) reconcileQuestionDrafts(snapshot.approvalRequests ?? []); });
  // Embedded panes share this projection from the root surface. Only a root
  // snapshot update rebuilds the indexes, rather than every pane re-filtering
  // messages/events/approvals from the full snapshot independently.
  const localSnapshotIndexes = $derived.by(() => snapshot ? createSnapshotIndexes(snapshot) : null);
  const indexes = $derived(snapshotIndexes ?? localSnapshotIndexes);
  // Internal agents and their tasks are excluded from conversation surfaces.
  // The raw indexes (and snapshot) remain authoritative for backend-linked historical lookups.
  const visibleAgents = $derived(indexes?.visibleAgents ?? []);
  // Settings can configure the resident agent; conversation surfaces use visibleAgents.
  const settingsAgents = $derived(snapshot?.agents ?? []);
  const visibleTasks = $derived(indexes?.visibleTasks ?? []);
  const visibleActiveTasks = $derived(indexes?.visibleActiveTasks ?? []);
  const visibleActivityTasks = $derived(indexes?.visibleActivityTasks ?? []);
  let openTerminalIds=$state<string[]>([]), selectedTerminalId=$state<string|null>(null), terminalBusy=$state(false);
  let openBrowserIds=$state<string[]>([]), selectedBrowserId=$state<string|null>(null);
  let ideaDraftKeys=$state<Record<string,string>>({});
  let ideaSaving = $state(false);
  let openIdeaProjectIds=$state<string[]>([]), selectedIdeaProjectId=$state<string|null>(null);
  const selectedIdeaProject = $derived(snapshot?.projects.find(project => project.id === selectedIdeaProjectId) ?? null);
  let openGitTaskIds=$state<string[]>([]), selectedGitTaskId=$state<string|null>(null);
  let browserTabs=$state<Record<string,BrowserTabMetadata>>({});
  let browserHistory=$state<Record<string, { canGoBack: boolean | null; canGoForward: boolean | null }>>({});
  const browserBounds = browserLayoutRuntime.bounds;
  // Tauri invokes may finish out of order. Serialize native layout writes
  // across tabs so a late hide cannot cover a newly selected browser view.
  const browserLayoutRevision = browserLayoutRuntime.revisions;
  const browserAppliedLayouts = browserLayoutRuntime.applied;
  const browserRefreshes = new Map<string, Promise<void>>();
  const browserOpenings = new Map<string, Promise<boolean>>();
  const browserClosings = new Set<string>();
  const browserCloseTasks = new Map<string, Promise<void>>();
  const browserRequestedUrls = new Map<string, string>();
  const browserEpoch = new Map<string, number>();
  let openEmptyIds=$state<string[]>([]), selectedEmptyId=$state<string|null>(null);
  let documents=$state<Record<string,MarkdownDocument>>({});
  let documentContents=$state<Record<string,string>>({});
  let documentErrors=$state<Record<string,string>>({});
  let documentLoading=$state<Record<string,boolean>>({});
  const selectedTerminal=$derived(selectedTerminalId ? $terminalSessions[selectedTerminalId] ?? null : null);
  const openTerminals=$derived(openTerminalIds.flatMap(id=>$terminalSessions[id]?[$terminalSessions[id]]:[]));
  const selectedBrowser=$derived(selectedBrowserId ? browserTabs[selectedBrowserId] ?? null : null);
  const selectedGitTask=$derived(selectedGitTaskId ? snapshot?.tasks.find(task=>task.id===selectedGitTaskId) ?? null : null);
  const selectedBrowserHistory=$derived(selectedBrowserId ? browserHistory[selectedBrowserId] ?? { canGoBack: null, canGoForward: null } : { canGoBack: null, canGoForward: null });
  // Each pane only accepts state for its own persisted tab IDs. This also
  // avoids leaking native history/auth information into workspace metadata.
  onMount(() => {
    let unlisten: (() => void) | undefined;
    let disposed = false;
    if (!nativeRuntime) return;
    void bridge.onBrowserState(state => {
      const tab = browserTabs[state.tabId];
      // Creating a child starts at about:blank. Do not let that transient
      // native event replace the address a user has just submitted.
      const requested = browserRequestedUrls.get(state.tabId);
      // Creation intentionally opens a blank child first. Preserve the
      // submitted address across that one event, but accept HTTP(S) redirects
      // and ordinary link navigation immediately.
      if (requested && state.url === 'about:blank') return;
      if (tab) applyBrowserState(state);
    }).then(stop => { if (disposed) stop(); else unlisten = stop; }).catch(reason => { if (!disposed && nativeRuntime) error = `Could not listen for browser state: ${text(reason)}`; });
    return () => { disposed = true; unlisten?.(); };
  });
  onMount(() => {
    if (embedded || !nativeRuntime) return;
    let unlisten: (() => void) | undefined;
    let disposed = false;
    void listen<{ tabId: string }>('monitter:browser-focus', event => {
      const tabId = event.payload?.tabId;
      if (typeof tabId !== 'string') return;
      // Native children receive pointer events outside the shell WebView, so
      // PaneGrid's onpointerdowncapture cannot activate their owning pane.
      // Ignore events from a closing or otherwise hidden browser tab.
      const owner = paneIds(layout).find(id => {
        const selected = id === 'main' ? currentVimTab() : paneRefs[id]?.currentVimTab();
        return selected?.kind === 'browser' && selected.id === tabId;
      });
      if (!owner) return;
      activePaneId = owner;
      sidebarSelected = false;
    }).then(stop => { if (disposed) stop(); else unlisten = stop; }).catch(reason => {
      if (!disposed) error = `Could not listen for browser focus: ${text(reason)}`;
    });
    return () => { disposed = true; unlisten?.(); };
  });
  let watchExchanges = $state<Record<string, WatchInterjectionState>>({});
  const watchExchange = $derived(snapshot && selectedTaskId && watchExchanges[selectedTaskId] ? projectWatchInterjection(snapshot, watchExchanges[selectedTaskId]) : null);
  $effect(() => {
    if (!snapshot) return;
    for (const [id, value] of Object.entries(watchExchanges)) {
      const next = projectWatchInterjection(snapshot, value).state;
      if (next !== value) watchExchanges[id] = next;
    }
  });
  let watchTaskIds = $state<string[]>([]);
  let watchInterjectTaskId = $state<string | null>(null);
  let watchInterjectTrigger = $state<HTMLButtonElement | null>(null);
  function openWatchInterject() {
    watchInterjectTaskId = selectedTaskId;
    focusComposerTextarea();
  }
  function closeWatchInterject() {
    watchInterjectTaskId = null;
    void tick().then(() => watchInterjectTrigger?.focus({ preventScroll: true }));
  }
  function toggleTaskWatch() {
    if (!selectedTaskId) return;
    saveCurrentDraft();
    watchTaskIds = watchingTask ? watchTaskIds.filter(id => id !== selectedTaskId) : [...watchTaskIds, selectedTaskId];
    watchInterjectTaskId = null;
  }
  let showDetail = $state(true),
    busy = $state(false),
    error = $state(""),
    notice = $state(""),
    composer = $state(""),
    composerExpanded = $state(false),
    composerPending = $state<Record<string, boolean>>({}),
    taskTitle = $state("");
  let composerDialog: HTMLDialogElement | undefined;
  let composerMultiline = $state(false);
  // The expand control only appears once the inline input has grown past a couple of lines.
  function watchComposerLines(node: HTMLElement) {
    const observer = new ResizeObserver(() => { composerMultiline = node.offsetHeight > 56; });
    observer.observe(node);
    return { destroy() { observer.disconnect(); composerMultiline = false; } };
  }
  function updateExpandedComposerBounds(node: HTMLDialogElement) {
    const workspace = node.closest<HTMLElement>('.workspace');
    if (!workspace || !node.classList.contains('expanded')) return;
    const pane = workspace.getBoundingClientRect();
    const topbar = workspace.querySelector<HTMLElement>(':scope > .topbar');
    const top = topbar?.getBoundingClientRect().bottom ?? pane.top;
    // The interface scale uses CSS zoom, so fixed-position coordinates must be
    // converted back from viewport pixels into the zoomed app's CSS pixels.
    const scale = pane.width / workspace.offsetWidth || 1;
    const origin = workspace.closest<HTMLElement>('.app-shell')?.getBoundingClientRect();
    node.style.setProperty('--composer-pane-left', `${(pane.left - (origin?.left ?? 0)) / scale}px`);
    node.style.setProperty('--composer-pane-top', `${(top - (origin?.top ?? 0)) / scale}px`);
    node.style.setProperty('--composer-pane-width', `${pane.width / scale}px`);
    node.style.setProperty('--composer-pane-height', `${Math.max(0, pane.bottom - top) / scale}px`);
  }
  function composerDialogLifecycle(node: HTMLDialogElement) {
    composerDialog = node;
    const workspace = node.closest<HTMLElement>('.workspace');
    const updateBounds = () => updateExpandedComposerBounds(node);
    const observer = new ResizeObserver(updateBounds);
    if (workspace) observer.observe(workspace);
    window.addEventListener('resize', updateBounds);
    requestAnimationFrame(updateBounds);
    return { destroy() {
      observer.disconnect();
      window.removeEventListener('resize', updateBounds);
      if (node.open) node.close();
      if (composerDialog === node) { composerDialog = undefined; composerExpanded = false; }
    } };
  }
  async function toggleComposerExpanded() {
    const dialog = composerDialog;
    if (!dialog) return;
    composerExpanded = !composerExpanded;
    await tick();
    if (composerExpanded) updateExpandedComposerBounds(dialog);
    dialog.querySelector<HTMLElement>(composerExpanded ? '[contenteditable="true"]' : 'textarea')?.focus();
  }
  // send_message starts a native run asynchronously, so its returned snapshot
  // may predate the persisted user message. Keep this UI-only record until a
  // later snapshot proves the message exists (or exposes its queued record).
  let optimisticMessages = $state<OptimisticMessage[]>([]);
  let confirmedDeliveryIds = $state<Record<string, true>>({});
  let optimisticOutboxRestored = $state(false);
  const optimisticOutboxKey = untrack(() => `monitter.optimistic-outbox.v1:${paneId}`);
  type StoredOptimisticMessage = Omit<OptimisticMessage, 'baselineIds' | 'baselineQueuedIds'> & { baselineIds: string[]; baselineQueuedIds: string[] };
  function persistOptimisticOutbox() {
    if (typeof sessionStorage === 'undefined') return;
    try {
      if (!optimisticMessages.length) { sessionStorage.removeItem(optimisticOutboxKey); return; }
      const stored: StoredOptimisticMessage[] = optimisticMessages.map(message => ({ ...message, baselineIds: [...message.baselineIds], baselineQueuedIds: [...message.baselineQueuedIds] }));
      sessionStorage.setItem(optimisticOutboxKey, JSON.stringify(stored));
    } catch { /* Session recovery is best-effort; never block a send for it. */ }
  }
  onMount(() => {
    try {
      const raw = sessionStorage.getItem(optimisticOutboxKey);
      const stored = raw ? JSON.parse(raw) as StoredOptimisticMessage[] : [];
      if (Array.isArray(stored)) optimisticMessages = stored.filter(message => message && typeof message.id === 'string' && typeof message.text === 'string' && ['task', 'channel', 'draft'].includes(message.kind)).map(message => ({
        ...message,
        // A page reload can interrupt a request after acceptance. Never replay
        // it; force an explicit refresh-backed retry instead.
        status: 'not-confirmed',
        error: message.status === 'sending' ? 'Delivery was interrupted by a reload. Refresh before retrying.' : message.error,
        attachments: Array.isArray(message.attachments) ? message.attachments : [],
        baselineIds: new Set(Array.isArray(message.baselineIds) ? message.baselineIds : []),
        baselineQueuedIds: new Set(Array.isArray(message.baselineQueuedIds) ? message.baselineQueuedIds : []),
      }));
      // Embedded panes receive their parent snapshot before mounting and do
      // not perform their own reload. Reconcile a restored outbox immediately
      // so an already-persisted user message cannot remain beside its stale
      // optimistic copy after relaunching the desktop app.
      if (optimisticMessages.length && snapshot) reconcileOptimisticMessages(snapshot);
    } catch { /* Ignore a corrupt recovery record and leave other drafts intact. */ }
    optimisticOutboxRestored = true;
  });
  $effect(() => { optimisticMessages; if (optimisticOutboxRestored) persistOptimisticOutbox(); });
  const canSend=$derived(Boolean(composer.trim() || currentAttachments.length) && !filesBusy && !voiceProcessing[currentDraftKey() ?? '']);
  let scaleQueued = $state<number | null>(null);
  let slashOpen = $state(false), slashIndex = $state(0);
  let providerSlashCommands = $state<SlashCommand[]>([]);
  let slashCommandsLoading = $state(false), slashCommandsError = $state('');
  let slashCommandTask = '', slashCommandRevision = 0;
  let taskMenu = $state(false);
  let sidebarCollapsed = $state(false);
  let statisticsModalOpen = $state(false);

  function openStatistics(event: MouseEvent) {
    const target = event.target as HTMLElement;
    // The resource modal is rendered beneath this footer in the component
    // tree. Its backdrop must not bubble back here and reopen itself.
    if (target.closest('button,a,input,select,textarea,[role="button"],.backdrop,[role="dialog"]')) return;
    statisticsModalOpen = true;
  }
  let mobileSidebar = $state(false);
  const desktopInterfaceScale = interfaceScaleStore('desktop');
  const mobileInterfaceScale = interfaceScaleStore('mobile');
  const interfaceScaleViewer = $derived<ViewerType>(mobileSidebar ? 'mobile' : 'desktop');
  const activeInterfaceScale = $derived($desktopAppearance?.scale ?? (mobileSidebar ? $mobileInterfaceScale : $desktopInterfaceScale));
  const backToChats = getContext<() => void>('monitter-back-to-chats')
    ?? (() => { mobileMain = false; railAgentId = null; railProjectId = null; });
  setContext('monitter-back-to-chats', backToChats);
  let mobileMain = $state(false);
  const sidebarCompressed = $derived(sidebarCollapsed && !mobileSidebar);
  $effect(() => { if (embedded) mobileSidebar = parentMobileSidebar; });
  onMount(() => {
    if (embedded) return;
    const viewport = window.matchMedia('(max-width: 760px)');
    const update = () => { mobileSidebar = viewport.matches; railAgentId = null; railProjectId = null; };
    const stopScaleWatch = watchViewerInterfaceScales();
    update();
    viewport.addEventListener('change', update);
    return () => { viewport.removeEventListener('change', update); stopScaleWatch(); };
  });
  let collapsedAgents = $state<Record<string, boolean>>({});
  let collapsedTaskChildren = $state<Record<string, boolean>>({});
  let railAgentId = $state<string | null>(null);
  let railAnchor = $state<HTMLButtonElement>();
  let railProjectId = $state<string | null>(null);
  let railProjectAnchor = $state<HTMLButtonElement>();
  let taskMenuAnchor = $state<HTMLButtonElement>();
  let detailTab = $state<'run' | 'timeline' | 'approvals' | 'subagents'>('run');
  let taskInfoOpen = $state(false);
  let selectedSubagentId = $state<string | null>(null);
  let subagentVisorOpen = $state(false);
  let subagentOwnerTaskId = $state<string | null>(null);
  let nativeSubagentTranscripts = $state<Record<string, SubagentTranscriptEntry[]>>({});
  let subagentTranscriptLoading = $state<Record<string, boolean>>({});
  let subagentTranscriptErrors = $state<Record<string, string>>({});
  let timelinePages = $state<Record<string, { events: RunEvent[]; nextBefore: number | null; loading: boolean; error: string; loadedOlder: boolean }>>({});
  let gitState = $state<{ repository: boolean | null; error: string; loading: boolean; status:TaskGitStatus|null }>({ repository: null, error: '', loading: false, status:null });
  const railAgent = $derived(railAgentId ? indexes?.agentById.get(railAgentId) ?? null : null);
  const sidebarViews = [{ id: 'standard', label: 'Agents', icon: Bot }, { id: 'projects', label: 'Projects', icon: Folder }, { id: 'activity', label: 'Activity', icon: Activity }] as const;
  const projectIcons = [
    { id: 'folder', label: 'Folder', icon: Folder }, { id: 'briefcase', label: 'Briefcase', icon: Briefcase }, { id: 'code', label: 'Code', icon: Code },
    { id: 'rocket', label: 'Rocket', icon: Rocket }, { id: 'globe', label: 'Globe', icon: Globe }, { id: 'palette', label: 'Palette', icon: Palette },
    { id: 'database', label: 'Database', icon: Database }, { id: 'wrench', label: 'Wrench', icon: Wrench }, { id: 'layers', label: 'Layers', icon: Layers },
  ];
  const projectColours = ['#3f9d6a', '#3978d4', '#8755c7', '#c44c79', '#c27524'];
  function projectIconComponent(id: string | undefined) { return projectIcons.find(option => option.id === id)?.icon ?? Folder; }

  let modal = $state<
      | "agent"
      | "hosts"
      | "host"
      | "taskSettings"
      | "handoff"
      | "fork"
      | "channel"
      | "archived"
      | "project"
      | "deleteProject"
      | "directory"
      | "deleteAgent"
      | null
    >(null),
    agentRemovalHandling = $state<"archive" | "delete">("archive"),
    agentDraft = $state<Agent | null>(null),
    hostDraft = $state<Host | null>(null),
    channelDraft = $state<Channel | null>(null),
    projectDraft = $state<Project | null>(null),
    probe = $state<ProbeResult | null>(null),
    recipients = $state<string[]>([]),
    drafts = $state<Record<string, string>>({});
  type TaskDraft = { modelSettings?:ModelSettings;modelAgentId?:string;sandbox?:Sandbox;sandboxAgentId?:string; id: string; text: string; title: string; agentId: string; projectId: string; parentId: string | null; nativeSessionId: string; cwd: string; createdTaskId?: string };
  type CollaborationRecord = Collaboration;
  type AgentProfile = Agent & { expertise?: string[]; responsibilities?: string[]; skills?: string[]; collaborationEnabled?: boolean };
  let taskDrafts = $state<Record<string, TaskDraft>>({});
  let openDraftIds = $state<string[]>([]);
  let currentDraftId = $state<string | null>(null);
  const watchingTask = $derived(!!selectedTaskId && pane === 'task' && !currentDraftId && watchTaskIds.includes(selectedTaskId));
  const draftSendPending=$derived(Boolean(currentDraftId && composerPending[`draft:${currentDraftId}`]));
  let taskAgentId = $state(""),
    taskProjectId = $state(""),
    taskParentId = $state<string | null>(null),
    taskNativeSessionId = $state(""),
    taskCwd = $state(""),
    renameTitle = $state("");
  let handoffAgentId = $state(""), handoffNote = $state("");
  let forkSourceTaskId = $state(""), forkMessageId = $state(""), forkAgentId = $state(""), forkModelSettings = $state<ModelSettings | null>(null), forkError = $state("");
  let forkCatalog = $state<ModelCatalog | null>(null), forkCatalogLoading = $state(false), forkCatalogError = $state(''), forkCatalogRevision = 0;
  const forkSourceTask = $derived(snapshot?.tasks.find(task => task.id === forkSourceTaskId) ?? null);
  const forkTargetAgent = $derived(visibleAgents.find(agent => agent.id === forkAgentId) ?? null);
  let palette = $state<"switch" | "controls" | null>(null);
  let paletteActionPending = $state(false);
  let jevPalette = $state<{ query: string; loading: boolean; error?: string; suggestion?: { candidateId: string; label: string; detail: string } }>({ query: '', loading: false });
  let jevPaletteRequest = 0;
  let tabPickerOpen = $state(false);
  let autoHiddenTabsRevealed = $state(false);
  // A browser child view uses window coordinates, so a position-only pane
  // change matters even when ResizeObserver sees unchanged viewport dimensions.
  // Pass the root topology revision into embedded split panes as well.
  const browserGeometryRevision = $derived(`${parentGeometryRevision}:${activeInterfaceScale}:${JSON.stringify(layout)}:${activePaneId}:${sidebarSelected ? 1 : 0}:${expandedPaneId ?? ''}:${activeWorkspaceKey}:${autoHiddenTabsRevealed ? 1 : 0}:${snapshot?.settings.showActivePaneBorder === false ? 0 : 1}`);
  // A browser page stays visible in its split even when another pane has
  // keyboard focus. Focus and on-screen visibility are different states.
  const browserGlobalVisible = $derived(!browserDragActive && !browserResizeActive && !workspaceTransition && $activeModalCount === 0 && !modal && !palette && (!mobileSidebar || mobileMain));
  const browserPaneVisible = $derived((embedded ? parentBrowserVisible : browserGlobalVisible) && !modal && !palette && (!workspaceExpansion || workspaceExpansion === paneId) && (!mobileSidebar || mobileMain));
  let vimCommandOpen = $state(false), vimCommandText = $state(''), vimCommandError = $state(''), vimHelpOpen = $state(false);
  let vimCommandInput = $state<HTMLInputElement>();
  let vimArmed = $state(false);
  let vimCompletionSeed='',vimCompletionValue='',vimCompletionIndex=-1;
  let paneFocusChord = $state(false);
  const vimShortcuts = $derived(snapshot?.settings.shortcutMode === 'vim');
  $effect(() => { vimShortcuts; paneFocusChord=false; vimArmed=false; vimCommandOpen=false; });
  let directoryQuery = $state("");
  /**
   * In-pane navigation for the merged Agents category. The Agents category
   * has two sub-views: the directory (landing) and the edit view. There is
   * no URL routing — the pane switches based on this local state. The
   * sidebar selection stays on "Agents" regardless of which sub-view is
   * active, and the back affordance is rendered inside the edit view.
   */
  let agentRoute = $state<{ kind: 'directory' } | { kind: 'edit'; agentId: string } | { kind: 'new' }>({ kind: 'directory' });
  /**
   * Local open-state for the inline provider picker disclosure in the
   * edit view. Reset on draft changes so we never show a stale list.
   */
  let providerPickerOpen = $state(false);
  let providerPickerQuery = $state('');
  /**
   * One-time notice shown the first time the user edits an agent whose
   * stored Sandbox predates the normalized permission model. Shown at
   * most once per session, since the model is normalised on load.
   */
  let permissionMigrationNoticeVisible = $state(false);
  let permissionMigrationNoticeShown = $state(false);
  let focusedAgentId = $state<string | null>(null);
  let focusedProjectId = $state<string | null>(null);
  let collapsedProjects = $state<Record<string, boolean>>({});
  let sidebarOrder = $state<Record<string,string[]>>({});
  const ownSidebarViewState = $state<{ view: SidebarView }>({ view: 'standard' });
  const sidebarViewState = getContext<{ view: SidebarView }>('monitter-sidebar-view') ?? ownSidebarViewState;
  setContext('monitter-sidebar-view', sidebarViewState);
  const selectRootSidebarView = getContext<(view: SidebarView) => void>('monitter-select-sidebar-view') ?? setSidebarView;
  setContext('monitter-select-sidebar-view', selectRootSidebarView);
  const sidebarView = $derived(sidebarViewState.view);
  $effect(() => {
    sidebarCompressed; sidebarView;
    if (embedded || !untrack(() => sidebarSelected)) return;
    void tick().then(() => {
      if (sidebarSelected && motionSidebar) focusSidebar();
    });
  });
  let sidebarViewClientReady = $state(false);
  let sidebarViewInitialized = $state(false);
  const sidebarViewClient: SidebarViewClient = untrack(() => nativeRuntime ? 'desktop' : 'web');
  function sidebarSorted<T extends {id:string}>(items:T[],group:string):T[] {
    const order=sidebarOrder[group]??[];
    if (!order.length) return items;
    const ranks = new Map(order.map((id, index) => [id, index]));
    return [...items].sort((a,b)=>(ranks.get(a.id)??Infinity)-(ranks.get(b.id)??Infinity));
  }
  function moveSidebar(group:string,id:string,target:string,after:boolean) {
    const visible=Array.from(document.querySelectorAll<HTMLElement>('[data-sidebar-sort-group]')).filter(node=>node.dataset.sidebarSortGroup===group).map(node=>node.dataset.sidebarSortId!).filter(Boolean);
    const order=[...new Set(visible)].filter(value=>value!==id);
    const index=order.indexOf(target);if(index<0)return;
    order.splice(index+(after?1:0),0,id);sidebarOrder={...sidebarOrder,[group]:order};
    try{localStorage.setItem('monitter.sidebar-order.v1',JSON.stringify(sidebarOrder));}catch{error='Could not save sidebar order.';}
  }

  const projects = $derived(indexes?.snapshot.projects ?? []);
  const draftAgentOptions = $derived(visibleAgents.map((agent) => ({
    id: agent.id,
    label: agent.name,
    secondary: agent.provider,
    description: agent.description || undefined,
    color: agent.color || null
  })));
  const draftProjectOptions = $derived([
    { id: '', label: 'No project', secondary: '', description: '' },
    ...projects.map((project) => ({
      id: project.id,
      label: project.name,
      secondary: '',
      description: project.description || undefined,
      color: project.color || null
    }))
  ]);
  const railProject = $derived(railProjectId && railProjectId !== 'unassigned'
    ? indexes?.projectById.get(railProjectId) ?? null
    : null);
  const focusedProject = $derived(focusedProjectId ? indexes?.projectById.get(focusedProjectId) ?? null : null);
  $effect(() => {
    if (!sidebarCompressed || sidebarView !== 'standard') railAgentId = null;
    if (!sidebarCompressed || sidebarView !== 'projects') railProjectId = null;
  });
  $effect(() => {
    if (embedded || !sidebarViewClientReady || sidebarViewInitialized || !snapshot) return;
    // Import the former shared preference once for a smooth migration, then
    // keep all subsequent choices local to this client surface.
    sidebarViewState.view = snapshot.settings.sidebarView ?? 'standard';
    saveSidebarViewPreference(sidebarViewClient, sidebarView);
    sidebarViewInitialized = true;
  });
  $effect(() => {
    if (!snapshot) return;
    seedViewerInterfaceScale('desktop', snapshot.settings.interfaceScale ?? 125);
    seedViewerInterfaceScale('mobile', snapshot.settings.interfaceScale ?? 125);
  });
  const activeTasks = $derived(visibleActiveTasks);
  const scopedTasks = $derived(activeTasksForWorkspace(indexes, activeWorkspaceKey));
  const activityTasks = $derived(visibleActivityTasks);
  const scopedActivityTasks = $derived(activityTasksForWorkspace(indexes, activeWorkspaceKey));
  const workspaceLabel = $derived(activeWorkspaceKey === 'all' ? 'All activity' : activeWorkspaceKey.startsWith('agent:')
    ? indexes?.agentById.get(activeWorkspaceKey.slice(6))?.name ?? 'Deleted agent'
    : activeWorkspaceKey.slice(8) === 'unassigned' ? 'No project' : indexes?.projectById.get(activeWorkspaceKey.slice(8))?.name ?? 'Deleted project');
  function suggestedTaskCwd(agentId: string, projectId: string) {
    const agent = indexes?.agentById.get(agentId);
    const project = indexes?.projectById.get(projectId);
    return project?.workspaces.find(workspace => workspace.hostId === agent?.hostId)?.cwd || agent?.cwd || indexes?.hostById.get(agent?.hostId ?? '')?.defaultCwd || '';
  }
  const taskFormAgent = $derived(indexes?.agentById.get(taskAgentId));
  const taskFormProject = $derived(indexes?.projectById.get(taskProjectId));
  const inheritedTaskCwd = $derived(taskFormAgent?.cwd || indexes?.hostById.get(taskFormAgent?.hostId ?? '')?.defaultCwd || '');
  const taskFormCwd = $derived(taskFormProject?.workspaces.find(workspace => workspace.hostId === taskFormAgent?.hostId)?.cwd || taskCwd || inheritedTaskCwd);
  const focusedAgent = $derived(focusedAgentId ? indexes?.agentById.get(focusedAgentId) ?? null : null);
  let refreshTimer: ReturnType<typeof setTimeout> | undefined;
  let snapshotIssued = 0,
    snapshotApplied = 0;
  // Retain bridge identity separately from local optimistic/synthetic snapshots
  // so an unchanged revision cannot overwrite those local replacements.
  let lastBridgeSnapshot: Snapshot | null = null;
  let appliedScale = 0;
  let openTaskIds = $state<string[]>([]);
  let scrollRevision = $state(0);
  const openDrafts = $derived(openDraftIds.flatMap(id => taskDrafts[id] ? [taskDrafts[id]] : []));
  const currentTaskDraft = $derived(currentDraftId ? taskDrafts[currentDraftId] ?? null : null);
  const openTasks = $derived(openTaskIds.flatMap(id => {
    const task = indexes?.taskById.get(id);
    return task && !task.archived ? [task] : [];
  }));
  const selectedTask = $derived(
    selectedTaskId ? indexes?.taskById.get(selectedTaskId) ?? null : null,
  );
  const selectedAgent = $derived(
    selectedTask ? indexes?.agentById.get(selectedTask.agentId) ?? null : null,
  );
  const selectedHost = $derived(
    indexes?.hostById.get(pane==='terminal' ? selectedTerminal?.hostId ?? '' : selectedTask?.hostId ?? '') ??
      indexes?.localHost ??
      null,
  );
  const messages = $derived(
    selectedTask
      ? (indexes?.messagesByTask.get(selectedTask.id) ?? [])
      : [],
  );
  const selectedTaskContextUsage = $derived(composerContextUsage(usageState.overview, selectedTask, messages));
  const events = $derived(
    selectedTask
      ? (indexes?.eventsByTask.get(selectedTask.id) ?? [])
      : [],
  );
  let goal = $state<Goal | null>(null);
  let goalError = $state("");
  let clearingGoalTaskId = $state("");
  let goalClearError = $state("");
  let goalRequestRevision = 0;
  let goalReadIdentity = '';
  async function clearSelectedGoal() {
    const taskId = selectedTask?.id;
    if (!taskId || clearingGoalTaskId) return;
    const sessionId = selectedTask?.nativeSessionId;
    clearingGoalTaskId = taskId;
    goalClearError = "";
    ++goalRequestRevision;
    try {
      await bridge.clearTaskGoal(taskId);
      if (selectedTask?.id === taskId && selectedTask.nativeSessionId === sessionId) { goal = null; goalError = ""; }
    } catch (reason) {
      if (selectedTask?.id === taskId && selectedTask.nativeSessionId === sessionId) goalClearError = text(reason);
    } finally {
      clearingGoalTaskId = "";
    }
  }
  const goalKey = $derived(selectedTask?.nativeSessionId && selectedTask.provider === "codex"
    ? `${selectedTask.id}|${selectedTask.nativeSessionId}|${selectedTask.status}|${watchingTask ? 'watch' : 'chat'}` : "");
  $effect(() => {
    const [taskId, sessionId, status, mode] = goalKey.split("|");
    const identity = `${taskId}|${sessionId}`;
    if (goalReadIdentity !== identity) {
      goalReadIdentity = identity;
      goal = null;
      goalError = "";
      goalClearError = "";
    }
    if (!taskId) return;
    let cancelled = false, pending = false;
    async function refreshGoal() {
      if (pending || clearingGoalTaskId === taskId) return;
      pending = true;
      const revision = goalRequestRevision;
      try {
        const result = await bridge.getTaskGoal(taskId);
        if (!cancelled && revision === goalRequestRevision) { goal = result; goalError = ""; }
      } catch (reason) {
        if (!cancelled && revision === goalRequestRevision && !isOwnerRelayDisconnectedError(reason)) goalError = text(reason);
      } finally { pending = false; }
    }
    untrack(() => { void refreshGoal(); });
    // Watch must discover a goal assigned while its native task is idle too.
    const interval = status === "running" || mode === 'watch' ? setInterval(refreshGoal, mode === 'watch' ? 60000 : 15000) : undefined;
    return () => { cancelled = true; if (interval) clearInterval(interval); };
  });
  const goalNote = $derived(selectedTask?.provider === "hermes" ? events.filter(event=>event.kind === "goal").at(-1)?.detail ?? "" : "");
  const computerTools = $derived(activeComputerTools(selectedTask, messages, events));
  const visibleEvents = $derived(events.filter(event => event.kind !== "computer" &&
    (event.kind !== "tool" || snapshot?.settings.showToolActivity !== false) &&
    (event.kind !== "reasoning" || snapshot?.settings.showReasoningSummaries !== false),
  ));
  const selectedTaskLiveError = $derived.by(() => {
    if (selectedTask?.status !== 'error') return '';
    const latest = events.filter(event => event.taskId === selectedTask.id && event.kind === 'error').at(-1);
    const value = (latest?.detail || latest?.title || '').trim();
    return value ? value.slice(0, 500) : '';
  });
  const timelinePage = $derived(selectedTask ? timelinePages[selectedTask.id] : undefined);
  // Older journals can contain raw conversation start envelopes. Their
  // completed content already lives in chat, so never present them as tools.
  const timelineEvents = $derived([...(timelinePage?.events ?? visibleEvents)]
    .filter(event => !isNativeMessageTransportArtifact(event))
    .sort((a, b) => b.createdAt - a.createdAt));
  async function loadTimeline(taskId: string, before?: number, reportDisconnect = false) {
    const current = timelinePages[taskId];
    if (current?.loading) return;
    timelinePages = { ...timelinePages, [taskId]: { events: current?.events ?? [], nextBefore: current?.nextBefore ?? null, loading: true, error: '', loadedOlder: current?.loadedOlder ?? false } };
    try {
      const page = await bridge.getTaskEvents(taskId, before, 100);
      const previous = timelinePages[taskId];
      const existing = before === undefined ? (previous?.events ?? []) : (previous?.events ?? []);
      const ids = new Set(existing.map(event => event.id));
      const events = before === undefined
        ? [...page.events, ...existing.filter(event => !page.events.some(fresh => fresh.id === event.id))]
        : [...existing, ...page.events.filter(event => !ids.has(event.id))];
      // Keep a cursor that already represents pages the reader loaded. A fresh
      // newest-page read is only for new diagnostics, not permission to throw
      // away the reader's older history.
      const loadedOlder = (previous?.loadedOlder ?? false) || before !== undefined;
      timelinePages = { ...timelinePages, [taskId]: { events, nextBefore: before === undefined && loadedOlder ? (previous ? previous.nextBefore : page.nextBefore) : page.nextBefore, loading: false, error: '', loadedOlder } };
    } catch (reason) {
      const page = timelinePages[taskId];
      const failure = !reportDisconnect && before === undefined && isOwnerRelayDisconnectedError(reason) ? '' : `Could not load full activity: ${text(reason)}`;
      timelinePages = { ...timelinePages, [taskId]: { events: page?.events ?? [], nextBefore: page?.nextBefore ?? null, loading: false, error: failure, loadedOlder: page?.loadedOlder ?? false } };
    }
  }
  let eventDetailChunksSupported: boolean | null = null;
  async function loadFullEventDetail(event: RunEvent, onChunk: (detail: string) => void): Promise<string> {
    if (eventDetailChunksSupported !== false) {
      let detail = '';
      let offset: number | undefined;
      try {
        for (let chunks = 0; chunks < 512; chunks += 1) {
          const page = await bridge.getTaskEventDetail(event.taskId, event.id, offset, 32 * 1024);
          eventDetailChunksSupported = true;
          detail += page.chunk;
          onChunk(detail);
          if (page.nextOffset === null) return detail;
          if (page.nextOffset === offset) throw new Error('Event detail did not advance.');
          offset = page.nextOffset;
        }
        throw new Error('Event detail exceeded the supported chunk count.');
      } catch (reason) {
        if (eventDetailChunksSupported === true) throw reason;
        eventDetailChunksSupported = false;
      }
    }
    // Compatibility with a running desktop that predates the exact-detail
    // command. This request still happens only after the activity is opened.
    const page = await bridge.getTaskEvents(event.taskId, undefined, 100);
    const full = page.events.find(candidate => candidate.id === event.id);
    if (!full) throw new Error('Full activity detail is no longer in the recent event page.');
    onChunk(full.detail);
    return full.detail;
  }
  const timelineVisible = $derived(showDetail && pane === 'task' && detailTab === 'timeline' && Boolean(selectedTask));
  $effect(() => { const taskId = selectedTask?.id; if (timelineVisible && taskId && !timelinePages[taskId]) void loadTimeline(taskId); });
  const compactTimelineKey = $derived(timelineVisible && selectedTask ? `${selectedTask.id}:${(indexes?.eventsByTask.get(selectedTask.id) ?? []).map(event => event.id).join(',')}` : '');
  $effect(() => {
    const taskId = selectedTask?.id;
    if (!compactTimelineKey || !taskId || !untrack(() => timelinePages[taskId])) return;
    const timer = setTimeout(() => void loadTimeline(taskId), 175);
    return () => clearTimeout(timer);
  });
  $effect(() => {
    const taskId = timelineVisible ? selectedTask?.id : undefined;
    if (!taskId) return;
    const timer = setInterval(() => { if (timelinePages[taskId] && !timelinePages[taskId].loading) void loadTimeline(taskId); }, 15000);
    return () => clearInterval(timer);
  });
  const selectedApprovalRequests = $derived(
    selectedTask ? (indexes?.approvalsByTask.get(selectedTask.id) ?? []) : [],
  );
  const pendingApprovalRequests = $derived(selectedApprovalRequests
    .filter(request => request.status === 'pending')
    .sort((left, right) => left.createdAt - right.createdAt));
  const resolvedApprovalRequests = $derived(selectedApprovalRequests
    .filter(request => request.status !== 'pending')
    .sort((left, right) => (left.resolvedAt ?? left.createdAt) - (right.resolvedAt ?? right.createdAt)));
  const approvalRules = $derived(snapshot?.approvalRules ?? []);
  const selectedApprovalRules = $derived(selectedTask
    ? approvalRules.filter(rule => rule.agentId === selectedTask.agentId && rule.hostId === selectedTask.hostId && rule.cwd === selectedTask.cwd && rule.provider === selectedTask.provider)
    : []);
  const taskOptimisticMessages = $derived(optimisticMessages.filter(message => message.kind === 'task' && message.targetId === selectedTaskId));
  const taskSteeringMessages = $derived(selectedTaskId
    ? (indexes?.queuedByTask.get(selectedTaskId) ?? []).filter(message => message.origin === 'steering')
    : []);
  const conversationItems = $derived(groupConversationActivity(
    [...(selectedTask?.provider === 'acp' ? withAcpFinalAnswers(messages, selectedTask.status === 'running') : messages), ...taskOptimisticMessages.map(message => ({
      id: message.id, taskId: message.targetId, role: 'user' as const, text: message.text,
      createdAt: message.createdAt, attachments: message.attachments,
    })), ...taskSteeringMessages.map(message => ({
      id: message.id, taskId: message.taskId, role: 'user' as const, text: message.text,
      externalMcpSenderName: message.externalMcpSenderName, createdAt: message.createdAt,
    }))],
    visibleEvents.filter(event => event.kind === "tool" || event.kind === "reasoning" || event.kind === "collaboration" || event.kind === "subagent"),
    snapshot?.settings.compressToolCalls === true,
    resolvedApprovalRequests,
  ));
  function approvalSubject(request: ApprovalRequest) {
    const summary = (request.summary || request.tool).trim().replace(/^allow\s+/i, '').replace(/[?。]\s*$/, '');
    return summary || request.tool;
  }
  function approvalEventText(request: ApprovalRequest) {
    const subject = approvalSubject(request);
    if (request.status === 'approved') return request.input ? `Submitted input for ${subject}` : request.ruleId ? `Approved by saved rule: ${subject}` : request.decision === 'approve_session' ? `Approved for this session: ${subject}` : request.decision === 'approve_always' ? `Always approved ${subject}` : `Approved ${subject}`;
    if (request.status === 'denied') return `Denied ${subject}`;
    if (request.status === 'expired') return `Approval expired for ${subject}`;
    return `Approval unavailable for ${subject}`;
  }
  function openApprovalHistory(request: ApprovalRequest) {
    showDetail = true; detailTab = 'approvals';
    void tick().then(() => {
      const record = document.getElementById(`approval-history-${paneId}-${request.id}`);
      record?.scrollIntoView({ block: 'center' }); record?.focus({ preventScroll: true });
    });
  }
  let resolvingApprovalId = $state<string | null>(null);
  const globalPendingApprovals = $derived((snapshot?.approvalRequests ?? []).filter(request => request.status === 'pending')
    .map(request => ({ request, task: indexes?.taskById.get(request.taskId) ?? null }))
    .filter((item): item is { request: ApprovalRequest; task: Task } => !!item.task && indexes?.visibleAgentIds.has(item.task.agentId) === true)
    .sort((left, right) => left.request.createdAt - right.request.createdAt));
  const channelPendingApprovals = $derived(globalPendingApprovals
    .filter(item => !!activeChannel && item.task.channelId === activeChannel.id)
    .map(item => item.request));
  function approvalCount(scope: WorkspaceKey) { return globalPendingApprovals.filter(item => taskBelongsToWorkspace(item.task, scope)).length; }
  const collaborations = $derived(((snapshot as (Snapshot & { collaborations?: CollaborationRecord[] }) | null)?.collaborations ?? []));
  const taskCollaborations = $derived(selectedTask ? collaborations.filter(item => item.fromTaskId === selectedTask.id || item.toTaskId === selectedTask.id) : []);
  // Tauri's revisioned bridge may replace a deep snapshot while a child
  // component still holds the prior array proxy. Give subagent surfaces an
  // explicit lifecycle scalar so a spawn or terminal transition cannot leave
  // the first observed child frozen in the visor/sidebar.
  const subagentLifecycleRevision = $derived((snapshot?.subagentSessions ?? [])
    .map(session => `${session.id}:${session.status}`)
    .sort()
    .join('|'));
  const sidebarChildren = $derived.by(() => {
    subagentLifecycleRevision;
    return snapshot ? sidebarChildAgents(snapshot, activityTasks) : new Map<string, SidebarChildAgent[]>();
  });
  function sidebarActiveChildren(taskId: string) {
    const seen = new Set<string>();
    const active: SidebarChildAgent[] = [];
    const visit = (parentId: string, depth: number) => {
      if (depth >= 6) return;
      for (const child of sidebarChildren.get(parentId) ?? []) {
        if (seen.has(child.id)) continue;
        seen.add(child.id);
        if (child.status === 'running' || child.status === 'queued') active.push(child);
        if (child.task) visit(child.task.id, depth + 1);
      }
    };
    visit(taskId, 0);
    return active;
  }
  const sidebarRootChats = $derived(sidebarRootTasks(activityTasks));
  const sidebarRunningChats = $derived(sidebarRootChats.filter(task => task.status === 'running'));
  const sidebarRecentChats = $derived(sidebarRootChats.filter(task => task.status !== 'running'));
  const taskSubagents = $derived.by(() => {
    subagentLifecycleRevision;
    return selectedTask && snapshot ? unifiedSubagentsFromSnapshot(snapshot, selectedTask.id) : [];
  });
  const activeTaskSubagentRecords = $derived.by(() => {
    subagentLifecycleRevision;
    return taskSubagents.filter(activeUnifiedSubagent);
  });
  const activeTaskSubagents = $derived(activeTaskSubagentRecords.map(item => ({
    ...item,
    transcript: item.agentThreadId ? (nativeSubagentTranscripts[item.id] ?? item.transcript) : item.transcript,
  })));
  $effect(() => {
    const owner = selectedTask?.id ?? null;
    if (subagentOwnerTaskId !== owner) {
      subagentOwnerTaskId = owner;
      selectedSubagentId = null;
      subagentVisorOpen = false;
    } else if (selectedSubagentId && !activeTaskSubagentRecords.some(item => item.id === selectedSubagentId) && subagentVisorOpen) {
      selectedSubagentId = activeTaskSubagentRecords[0]?.id ?? null;
      subagentVisorOpen = activeTaskSubagentRecords.length > 0;
    }
  });
  function inspectSubagent(item: UnifiedSubagent) {
    selectedSubagentId = item.id;
    subagentVisorOpen = activeUnifiedSubagent(item);
  }
  export function showSubagent(taskId: string, subagentId: string) {
    if (selectedTaskId !== taskId) {
      const task = indexes?.taskById.get(taskId);
      if (task) openTask(task);
    }
    showDetail = true;
    detailTab = 'subagents';
    // The task-change effect clears the prior selection. Apply the requested
    // child after that effect has observed the newly selected parent task.
    void tick().then(() => {
      if (selectedTaskId !== taskId) return;
      selectedSubagentId = subagentId;
      subagentVisorOpen = activeTaskSubagentRecords.some(item => item.id === subagentId);
    });
  }
  $effect(() => {
    const taskId = selectedTask?.id;
    const item = activeTaskSubagentRecords.find(value => value.id === selectedSubagentId) ?? activeTaskSubagentRecords[0];
    if (!subagentVisorOpen || !taskId || !item?.agentThreadId) return;
    const ownerTaskId = taskId;
    const subagent = item;
    let cancelled = false;
    let reading = false;
    async function refreshTranscript(ownerTaskId: string, subagent: UnifiedSubagent) {
      if (reading) return;
      reading = true;
      subagentTranscriptLoading[subagent.id] = true;
      try {
        const transcript = await bridge.getSubagentTranscript(ownerTaskId, subagent.id);
        if (!cancelled) {
          nativeSubagentTranscripts[subagent.id] = transcript;
          subagentTranscriptErrors[subagent.id] = '';
        }
      } catch (reason) {
        if (!cancelled && !isOwnerRelayDisconnectedError(reason)) subagentTranscriptErrors[subagent.id] = String(reason);
      } finally {
        reading = false;
        if (!cancelled) subagentTranscriptLoading[subagent.id] = false;
      }
    }
    void refreshTranscript(ownerTaskId, subagent);
    const timer = setInterval(() => refreshTranscript(ownerTaskId, subagent), 2_000);
    return () => { cancelled = true; clearInterval(timer); };
  });
  function taskIsStepping(task: Task) {
    if (task.status !== 'running') return false;
    const taskMessages = indexes?.messagesByTask.get(task.id) ?? [];
    const taskEvents = indexes?.eventsByTask.get(task.id) ?? [];
    const boundary = (taskMessages.filter(message => message.role === 'user').at(-1)?.createdAt ?? task.updatedAt);
    return taskMessages.some(message => message.role === 'assistant' && message.createdAt >= boundary)
      || taskEvents.some(event => event.createdAt >= boundary && (
        ['tool', 'reasoning', 'computer', 'output'].includes(event.kind)
        || (event.kind === 'status' && /^turn[.\s_-]started$/i.test(event.title))
      ));
  }
  const selectedTaskStarting = $derived(!!(selectedTask && (composerPending[`task:${selectedTask.id}`] || (selectedTask.status === 'running' && !taskIsStepping(selectedTask)))));
  const selectedTaskStepping = $derived(!!(selectedTask && taskIsStepping(selectedTask)));
  const startingTaskDraft = $derived(currentTaskDraft && currentDraftId && composerPending[`draft:${currentDraftId}`] ? currentTaskDraft : null);
  function setComposerPending(key: string, pending: boolean) { if (pending) composerPending[key] = true; else delete composerPending[key]; }
  function updatePaneMetrics(width: number) {
    // Use the pane's phone-width breakpoint, not the wider sidebar layout.
    compactTabs = width <= 430;
    const narrow = width < 700;
    if (narrow && !compactDetail) showDetail = false;
    compactDetail = narrow;
  }
  // Browser-wide motion and viewport listeners belong to the retained root.
  // Embedded panes inherit the root's responsive mode through props instead of
  // creating competing global listeners for every split.
  function rootMotion(node: HTMLElement) { return embedded ? undefined : initMotion(node); }
  function rootMobileViewport(node: HTMLElement) { return embedded ? undefined : mobileViewport(node); }
  function focusExistingChat(kind: 'task' | 'channel', id: string, requester: string): boolean {
    if (embedded) return onExistingChat?.(kind, id, requester) ?? false;
    const owner = findPaneTabOwner(paneIds(layout), activePaneId, allTabs(), paneRefs,
      tab => paneTabMatches(tab, { kind, id }));
    if (!owner || owner === requester) return false;
    activePaneId = owner;
    const target = owner === 'main' ? { openTask, openChannel } : paneRefs[owner];
    if (kind === 'task') {
      const task = snapshot?.tasks.find(item => item.id === id);
      if (task) target?.openTask(task);
    } else {
      const channel = availableChannels.find(item => item.id === id);
      if (channel) target?.openChannel(channel);
    }
    void tick().then(() => document.querySelector<HTMLElement>(`.pane-leaf[data-pane-id="${CSS.escape(owner)}"]`)?.focus({ preventScroll: true }));
    return true;
  }
  function focusRoutedPane() {
    if (embedded || mobileSidebar || !sidebarSelected) return;
    sidebarSelected = false;
    railAgentId = null;
    railProjectId = null;
    const owner = activePaneId;
    void tick().then(() => {
      if (sidebarSelected || activePaneId !== owner || modal || palette) return;
      const pane = document.querySelector<HTMLElement>(`.pane-leaf[data-pane-id="${CSS.escape(owner)}"]`);
      if (pane) focusPaneElement(pane);
    });
  }
  function routeTask(task: Task, newSplit = false) {
    mobileMain = true;
    if (newSplit && !embedded) { void openSidebarChatInNewSplit('task', task.id).then(focusRoutedPane); return; }
    const target = !embedded && activePaneId !== 'main' ? paneRefs[activePaneId] : null;
    if (target) target.openTask(task); else openTask(task);
    focusRoutedPane();
  }
  function routeSidebarTask(task: Task, newSplit: boolean) {
    const target: WorkspaceKey = sidebarView === 'standard' ? `agent:${task.agentId}` : sidebarView === 'projects' ? `project:${task.projectId ?? 'unassigned'}` : activeWorkspaceKey;
    if (target !== activeWorkspaceKey) void switchWorkspace(target).then(changed => { if (changed) routeTask(task, newSplit); });
    else routeTask(task, newSplit);
  }
  async function routeSidebarChild(parent: Task, child: SidebarChildAgent) {
    if (child.task) { routeSidebarTask(child.task, false); return; }
    const target: WorkspaceKey = sidebarView === 'standard' ? `agent:${parent.agentId}` : sidebarView === 'projects' ? `project:${parent.projectId ?? 'unassigned'}` : activeWorkspaceKey;
    if (target !== activeWorkspaceKey && !await switchWorkspace(target)) return;
    routeTask(parent);
    await tick();
    const owner = findPaneTabOwner(paneIds(layout), activePaneId, allTabs(), paneRefs,
      tab => tab.kind === 'task' && tab.id === parent.id);
    if (!child.sessionId) return;
    if (owner && owner !== 'main') paneRefs[owner]?.showSubagent(parent.id, child.sessionId);
    else showSubagent(parent.id, child.sessionId);
  }
  function sidebarTaskContextMenu(event: MouseEvent, task: Task) {
    // macOS reports Control-click as a context-menu gesture rather than a
    // normal click. Treat only that modified gesture as the requested split.
    if (!event.ctrlKey) return;
    event.preventDefault();
    routeSidebarTask(task, true);
  }
  function routeChannel(channel: Channel, newSplit = false) {
    mobileMain = true;
    if (embedded) { workspaceNavigation.channel(channel); return; }
    if (activeWorkspaceKey !== 'all') { void switchWorkspace('all').then(changed => { if (changed) routeChannel(channel, newSplit); }); return; }
    if (newSplit) { void openSidebarChatInNewSplit('channel', channel.id).then(focusRoutedPane); return; }
    const target = !embedded && activePaneId !== 'main' ? paneRefs[activePaneId] : null;
    if (target) target.openChannel(channel); else openChannel(channel);
    focusRoutedPane();
  }
  function sidebarChannelContextMenu(event: MouseEvent, channel: Channel) {
    if (!event.ctrlKey) return;
    event.preventDefault();
    routeChannel(channel, true);
  }
  function routeDraft(agentId: string) {
    mobileMain = true;
    const scope = `agent:${agentId}` as WorkspaceKey;
    if (!embedded && scope !== activeWorkspaceKey) { void switchWorkspace(scope).then(changed => { if (changed) routeDraft(agentId); }); return; }
    const target = !embedded && activePaneId !== 'main' ? paneRefs[activePaneId] : null;
    if (target) target.openTaskComposer(null, agentId); else openTaskComposer(null, agentId);
    focusRoutedPane();
  }
  function routeProjectDraft(projectId: string) {
    mobileMain = true;
    const scope = `project:${projectId}` as WorkspaceKey;
    if (!embedded && scope !== activeWorkspaceKey) { void switchWorkspace(scope).then(changed => { if (changed) routeProjectDraft(projectId); }); return; }
    const target = !embedded && activePaneId !== 'main' ? paneRefs[activePaneId] : null;
    if (target) target.openTaskComposer(null, null, projectId); else openTaskComposer(null, null, projectId);
    focusRoutedPane();
  }
  function resizeSplit(id: string, ratio: number) {
    function resize(node: PaneLayout): PaneLayout {
      if (!('axis' in node)) return node;
      return node.id === id ? {...node,ratio:Math.max(.15,Math.min(.85,ratio))}
        : {...node,first:resize(node.first),second:resize(node.second)};
    }
    layout = resize(layout);
  }
  function availableTabs(): TabKey[] {
    return [
      ...openTaskIds.map(id=>({kind:'task' as const,id})),
      ...openDraftIds.map(id=>({kind:'draft' as const,id})),
      ...openChannelIds.map(id=>({kind:'channel' as const,id})),
      ...openTerminalIds.map(id=>({kind:'terminal' as const,id})),
      ...openBrowserIds.map(id=>({kind:'browser' as const,id})),
      ...openIdeaProjectIds.map(id=>({kind:'ideas' as const,id})),
      ...openGitTaskIds.map(id=>({kind:'git' as const,id})),
      ...openEmptyIds.map(id=>({kind:'empty' as const,id})),
      ...(settingsOpen ? [{kind:'settings' as const,id:'settings'}] : []),
    ];
  }
  function orderedTabs(): TabKey[] { return paneLocal.ordered(availableTabs()); }
  // Selection history belongs to this pane and workspace, not to tab order.
  $effect(() => {
    const tab = currentVimTab(), scope = activeWorkspaceKey;
    if (tab) untrack(() => paneLocal.recordSelection(scope, tab));
  });
  function rememberTab(tab: TabKey, before?: TabKey) {
    paneLocal.remember(tab, availableTabs(), before);
  }
  function forgetTab(tab: TabKey) { paneLocal.forget(tab); }
  export function allTabs(): PaneTabTransfer[] {
    return orderedTabs().map(tab=>({sourcePaneId:paneId,...tab}));
  }
  export function focusExistingTab(tab: TabKey): boolean {
    const index = orderedTabs().findIndex(item => item.kind === tab.kind && item.id === tab.id);
    return index >= 0 && selectVimTab({ kind: 'index', index: index + 1 });
  }
  const sidebarWorkspaceTabs = $derived.by(() => {
    const result: Record<string, SidebarWorkspaceTab[]> = {};
    for (const agent of visibleAgents) {
      const scope = `agent:${agent.id}`;
      const saved = workspaceSet?.workspaces[scope];
      const states = scope === activeWorkspaceKey
        ? [{ openTerminalIds, settingsOpen, openEmptyIds, openDraftIds, taskDrafts, tabOrder: orderedTabs() },
          ...paneIds(layout).filter(id => id !== 'main').flatMap(id => paneRefs[id] ? [paneRefs[id].captureState()] : [])]
        : saved ? [saved.main, ...Object.values(saved.panes)] : [];
      result[agent.id] = collectWorkspaceSidebarTabs(states, $terminalSessions, snapshot?.hosts ?? []);
    }
    return result;
  });
  const selectedSidebarTab = $derived.by(() => {
    if (activePaneId === 'main') return currentVimTab();
    const state = paneRefs[activePaneId]?.captureState();
    if (!state) return null;
    if (state.pane === 'terminal' && state.selectedTerminalId) return { kind: 'terminal', id: state.selectedTerminalId };
    if (state.pane === 'settings') return { kind: 'settings', id: 'settings' };
    if (state.pane === 'task' && state.currentDraftId) return { kind: 'draft', id: state.currentDraftId };
    if (state.pane === 'empty' && state.selectedEmptyId) return { kind: 'empty', id: state.selectedEmptyId };
    return null;
  });
  async function openAgentWorkspaceTab(agentId: string, tab: SidebarWorkspaceTab) {
    if (tab.disabled) return;
    const scope = `agent:${agentId}` as WorkspaceKey;
    if (!await switchWorkspace(scope) || activeWorkspaceKey !== scope) return;
    const owner = findPaneTabOwner(paneIds(layout), activePaneId, allTabs(), paneRefs,
      item => paneTabMatches(item, tab));
    if (!owner) { notice = 'That tab is no longer open in this workspace.'; return; }
    if (expandedPaneId && expandedPaneId !== owner) setPaneExpansion(null);
    activePaneId = owner;
    collapsedAgents[agentId] = false;
    railAgentId = null;
    railProjectId = null;
    mobileMain = true;
    if (owner === 'main') focusExistingTab(tab);
    else paneRefs[owner]?.focusExistingTab(tab);
  }
  const sidebarOpenTaskIds = $derived.by(() => {
    const ids = new Set(openTaskIds);
    for (const id of paneIds(layout)) {
      if (id !== 'main') for (const tab of paneRefs[id]?.allTabs() ?? []) {
        if (tab.kind === 'task') ids.add(tab.id);
      }
    }
    for (const [key, workspace] of Object.entries(workspaceSet?.workspaces ?? {})) {
      if (key === activeWorkspaceKey) continue;
      for (const pane of [workspace.main, ...Object.values(workspace.panes)]) {
        if (Array.isArray(pane.openTaskIds)) for (const id of pane.openTaskIds) {
          if (typeof id === 'string') ids.add(id);
        }
      }
    }
    return ids;
  });
  export function reorderTab(tab: PaneTabTransfer, before?: TabKey) { paneLocal.reorder(tab, availableTabs(), before); }
  export function swapActiveTab(direction: 1 | -1) {
    const current = currentVimTab(), tabs = orderedTabs();
    if (!current || tabs.length < 2) return;
    paneLocal.swap(current, availableTabs(), direction);
  }
  export function toggleDetail() { showDetail = !showDetail; }
  export function hasPending() { return ideaSaving || terminalBusy || Object.values(composerPending).some(Boolean) || Object.values(pendingUploads).some(Boolean); }
  export function captureState():PaneState {
    // Persistence must only read reactive state: writing here can recursively trigger itself.
    const captured:PaneState={
      settingsEditor:cloneAgentEditorState(agentDraft,agentEdits),
      overviewOpen,settingsOpen,settingsCategory,
      openTerminalIds:[...openTerminalIds],selectedTerminalId,
      openBrowserIds:[...openBrowserIds],selectedBrowserId,
      browserTabs:Object.fromEntries(Object.entries(browserTabs).map(([k,v])=>[k,{...v}])),
      ideaDraftKeys:{...ideaDraftKeys},
      openIdeaProjectIds:[...openIdeaProjectIds],selectedIdeaProjectId,
      openGitTaskIds:[...openGitTaskIds],selectedGitTaskId,
      openEmptyIds:[...openEmptyIds],selectedEmptyId,
      documents:Object.fromEntries(Object.entries(documents).map(([k,v])=>[k,{...v}])),
      openTaskIds:[...openTaskIds],openDraftIds:[...openDraftIds],openChannelIds:[...openChannelIds],
      tabOrder:orderedTabs().map(tab=>({...tab})),
      taskDrafts:Object.fromEntries(Object.entries(taskDrafts).map(([k,v])=>[k,{...v,...(v.modelSettings?{modelSettings:{...v.modelSettings}}:{})}])),
      drafts:{...drafts},
      selectedTaskId,currentDraftId,selectedChannelId,pane,
      focusedAgentId,focusedProjectId,showDetail,
      watchTaskIds:[...watchTaskIds],detailTab,
      queuedAttachments:Object.fromEntries(Object.entries(queuedAttachments).map(([k,v])=>[k,v.map(item=>({...item}))])),
      attachmentContexts:{...attachmentContexts},
      channelRecipients:Object.fromEntries(Object.entries(channelRecipients).map(([k,v])=>[k,[...v]])),
    };
    const key=currentDraftKey();
    if(key)captured.drafts[key]=composer;
    if(pane==='channel' && selectedChannelId)captured.channelRecipients[selectedChannelId]=[...recipients];
    if(pane==='task' && currentDraftId && captured.taskDrafts[currentDraftId]) {
      captured.taskDrafts[currentDraftId]={...captured.taskDrafts[currentDraftId],text:composer,title:taskTitle,agentId:taskAgentId,projectId:taskProjectId,parentId:taskParentId,nativeSessionId:taskNativeSessionId,cwd:taskCwd};
    }
    return captured;
  }
  export function restoreState(value:PaneState, preserveWatchInterjection = false) {
    browserAppliedLayouts.clear(); // A restored pane must reveal its hidden native children.
    value = applySharedComposers(value as unknown as Record<string, unknown>) as unknown as PaneState;
    ideaDraftKeys = value.ideaDraftKeys ?? {};
    watchTaskIds = Array.isArray(value.watchTaskIds) ? value.watchTaskIds : [];
    if (!preserveWatchInterjection || value.pane !== 'task' || value.selectedTaskId !== watchInterjectTaskId || !watchTaskIds.includes(value.selectedTaskId ?? '')) watchInterjectTaskId = null;
    agentDraft=value.settingsEditor?.draft??null;agentEdits=value.settingsEditor?.edits??{};
    ({overviewOpen,settingsOpen,settingsCategory,openTerminalIds,selectedTerminalId,openBrowserIds,selectedBrowserId,browserTabs,openIdeaProjectIds,selectedIdeaProjectId,openGitTaskIds,selectedGitTaskId,openEmptyIds,selectedEmptyId,documents,openTaskIds,openDraftIds,openChannelIds,taskDrafts,drafts,selectedTaskId,currentDraftId,selectedChannelId,pane,focusedAgentId,focusedProjectId,showDetail,detailTab,queuedAttachments,attachmentContexts,channelRecipients}=value);
    paneLocal.restore(Array.isArray(value.tabOrder) ? value.tabOrder : [], availableTabs());
    composer=drafts[currentDraftKey() ?? ''] ?? '';
    recipients=selectedChannelId?channelRecipients[selectedChannelId]??[]:[];
    const draft=currentDraftId?taskDrafts[currentDraftId]:null;
    if(draft) {composer=draft.text;taskTitle=draft.title;taskAgentId=draft.agentId;taskProjectId=draft.projectId;taskParentId=draft.parentId;taskNativeSessionId=draft.nativeSessionId;taskCwd=draft.cwd??'';}
  }
  function captureChildren() {
    return Object.fromEntries(paneIds(layout).filter(id=>id!=='main').flatMap(id=>paneRefs[id]?[[id,paneRefs[id].captureState()]]:[]));
  }
  function captureWorkspace(): PersistedWorkspace {
    const main = captureState() as unknown as Record<string, unknown>;
    const panes = captureChildren() as unknown as Record<string, Record<string, unknown>>;
    const terminalIds = new Set<string>([
      ...(main.openTerminalIds as string[]),
      ...Object.values(panes).flatMap(state => Array.isArray(state.openTerminalIds) ? state.openTerminalIds as string[] : []),
    ]);
    const terminals = [...terminalIds].flatMap(id => {
      const session = $terminalSessions[id];
      return session ? [{ id, hostId: session.hostId, cwd: session.cwd }] : [];
    });
    for (const terminal of workspaceSet?.workspaces[activeWorkspaceKey]?.terminals ?? []) {
      if (unavailableTerminals.has(terminal.id) && !terminals.some(item => item.id === terminal.id)) terminals.push(terminal);
    }
    return { version: 1, layout, activePaneId, main, panes, sidebarCollapsed, collapsedAgents, collapsedProjects, terminals };
  }
  function syncSharedTaskDrafts(source: PersistedWorkspace) {
    if (!workspaceSet) return;
    // Each chat has one owning pane in the current layout. Only that pane's
    // visible composer is authoritative; cached copies in other panes are not.
    for (const state of [source.main, ...Object.values(source.panes)]) {
      if (state.pane === 'task' && typeof state.selectedTaskId === 'string' && !state.currentDraftId) {
        const key = `task:${state.selectedTaskId}`;
        sharedComposers.set(key, {
          text: (state.drafts as Record<string, string>)?.[key] ?? '',
          attachments: (state.queuedAttachments as Record<string, Attachment[]>)?.[key] ?? [],
          context: (state.attachmentContexts as Record<string, string>)?.[key],
        });
      }
    }
    for (const workspace of Object.values(workspaceSet.workspaces)) {
      workspace.main = applySharedComposers(workspace.main);
      workspace.panes = Object.fromEntries(Object.entries(workspace.panes).map(([id, state]) => [id, applySharedComposers(state)]));
    }
  }
  function applySharedComposers(state: Record<string, unknown>): Record<string, unknown> {
    const copy = { ...state, drafts: { ...(state.drafts as Record<string, string>) }, queuedAttachments: { ...(state.queuedAttachments as Record<string, Attachment[]>) }, attachmentContexts: { ...(state.attachmentContexts as Record<string, string>) } };
    for (const [key, value] of sharedComposers) {
      copy.drafts[key] = value.text;
      copy.queuedAttachments[key] = [...value.attachments];
      if (value.context) copy.attachmentContexts[key] = value.context;
      else delete copy.attachmentContexts[key];
    }
    return copy;
  }
  function seedSharedComposers(set: PersistedWorkspaceSet) {
    const workspaces = Object.entries(set.workspaces).sort(([left], [right]) => Number(left === set.activeWorkspaceKey) - Number(right === set.activeWorkspaceKey));
    for (const [, workspace] of workspaces) for (const state of [workspace.main, ...Object.values(workspace.panes)]) {
      for (const key of Object.keys((state.drafts as object) ?? {}).filter(key => key.startsWith('task:'))) {
        sharedComposers.set(key, { text: (state.drafts as Record<string, string>)[key], attachments: (state.queuedAttachments as Record<string, Attachment[]>)?.[key] ?? [], context: (state.attachmentContexts as Record<string, string>)?.[key] });
      }
    }
  }
  function publishComposer(key: string, text: string) {
    if (key.startsWith('task:')) sharedComposers.set(key, { text, attachments: [...(queuedAttachments[key] ?? [])], context: attachmentContexts[key] });
  }
  function persistWorkspace() {
    if (workspaceTransition) return true;
    if (!workspaceReady) return true;
    const captured = captureWorkspace();
    if (!workspaceSet) workspaceSet = { version: 2, activeWorkspaceKey, workspaces: {} };
    workspaceSet.workspaces[activeWorkspaceKey] = captured;
    workspaceSet.activeWorkspaceKey = activeWorkspaceKey;
    syncSharedTaskDrafts(captured);
    // Keep this window's workspaces usable in memory without touching a corrupt
    // recovery record. The visible restore error remains until a later restart.
    if (workspacePersistenceDisabled) return true;
    const failure = saveWorkspaceSet(workspaceSet);
    if (failure && !workspacePersistenceError) {
      workspacePersistenceError = failure;
      notice = `Could not save workspace state: ${failure}`;
    }
    if (!failure) workspacePersistenceError = '';
    return !failure;
  }
  // Ordinary edits wait briefly before the expensive deep capture/storage
  // write. Explicit topology changes and lifecycle exits still flush now.
  const workspaceSave = createWorkspaceSaveScheduler(persistWorkspace);
  function isWorkspaceLayout(value: PaneLayout) {
    const ids = paneIds(value);
    return ids.includes('main') && ids.length <= MAX_WORKSPACE_PANES && new Set(ids).size === ids.length;
  }
  function sanitizePaneState(value: Record<string, unknown>, terminalIds: Record<string, string>, scope = activeWorkspaceKey): PaneState {
    const saved = remapTerminalIds(value, terminalIds) as unknown as Partial<PaneState>;
    const fallback = emptyWorkspace();
    const state: PaneState = {
      ...fallback, ...saved,
      overviewOpen: saved.overviewOpen !== false,
      settingsOpen: saved.settingsOpen === true,
      watchTaskIds: Array.isArray(saved.watchTaskIds) ? saved.watchTaskIds.filter(id => typeof id === 'string') : [],
      // Keep saved panes and legacy links aligned with the preferences menu.
      settingsCategory: normalizeSettingsCategory(saved.settingsCategory ?? ''),
      openTerminalIds: Array.isArray(saved.openTerminalIds) ? saved.openTerminalIds : fallback.openTerminalIds,
      openBrowserIds: Array.isArray(saved.openBrowserIds) ? saved.openBrowserIds.filter(id => typeof id === 'string') : [],
      selectedBrowserId: typeof saved.selectedBrowserId === 'string' ? saved.selectedBrowserId : null,
      openGitTaskIds: Array.isArray(saved.openGitTaskIds) ? saved.openGitTaskIds.filter(id => typeof id === 'string') : [],
      ideaDraftKeys: saved.ideaDraftKeys && typeof saved.ideaDraftKeys === 'object' ? Object.fromEntries(Object.entries(saved.ideaDraftKeys).filter(([,key]) => typeof key === 'string')) : {},
      openIdeaProjectIds: Array.isArray(saved.openIdeaProjectIds) ? saved.openIdeaProjectIds.filter(id => typeof id === 'string') : [],
      selectedIdeaProjectId: typeof saved.selectedIdeaProjectId === 'string' ? saved.selectedIdeaProjectId : null,
      selectedGitTaskId: typeof saved.selectedGitTaskId === 'string' ? saved.selectedGitTaskId : null,
      browserTabs: saved.browserTabs && typeof saved.browserTabs === 'object' && !Array.isArray(saved.browserTabs)
        ? Object.fromEntries(Object.entries(saved.browserTabs).flatMap(([id, value]) => {
            const tab = value as BrowserTabMetadata;
            // Runtime ownership survives workspace/pane remounts, but never an app restart.
            return typeof tab?.url === 'string' && typeof tab?.title === 'string' && typeof tab?.unloaded === 'boolean' ? [[id, { id, url: tab.url, title: tab.title, unloaded: !liveBrowserTabs.has(id) }]] : [];
          })) : {},
      openEmptyIds: Array.isArray(saved.openEmptyIds) ? saved.openEmptyIds : fallback.openEmptyIds,
      documents: saved.documents && typeof saved.documents === 'object' && !Array.isArray(saved.documents)
        ? Object.fromEntries(Object.entries(saved.documents).filter(([id, item]) => {
            const doc = item as MarkdownDocument;
            return saved.openEmptyIds?.includes(id) && typeof doc?.taskId === 'string' && typeof doc.path === 'string' && typeof doc.title === 'string';
          })) : {},
      openTaskIds: Array.isArray(saved.openTaskIds) ? saved.openTaskIds : fallback.openTaskIds,
      openDraftIds: Array.isArray(saved.openDraftIds) ? saved.openDraftIds : fallback.openDraftIds,
      openChannelIds: Array.isArray(saved.openChannelIds) ? saved.openChannelIds : fallback.openChannelIds,
      tabOrder: Array.isArray(saved.tabOrder) ? saved.tabOrder.filter((tab): tab is TabKey => !!tab && typeof tab === 'object' && ['task','draft','channel','terminal','browser','git','ideas','settings','empty'].includes((tab as TabKey).kind) && typeof (tab as TabKey).id === 'string') : fallback.tabOrder,
      taskDrafts: saved.taskDrafts && typeof saved.taskDrafts === 'object' ? saved.taskDrafts : fallback.taskDrafts,
      drafts: saved.drafts && typeof saved.drafts === 'object' ? saved.drafts : fallback.drafts,
      queuedAttachments: saved.queuedAttachments && typeof saved.queuedAttachments === 'object' ? saved.queuedAttachments : fallback.queuedAttachments,
      attachmentContexts: saved.attachmentContexts && typeof saved.attachmentContexts === 'object' ? saved.attachmentContexts : fallback.attachmentContexts,
      channelRecipients: saved.channelRecipients && typeof saved.channelRecipients === 'object' ? saved.channelRecipients : fallback.channelRecipients,
      pane: ['empty', 'overview', 'task', 'channel', 'agent', 'project', 'terminal', 'browser', 'git', 'ideas', 'settings'].includes(saved.pane as string) ? saved.pane! : fallback.pane,
      detailTab: ['run', 'timeline', 'approvals', 'subagents'].includes(saved.detailTab as string) ? saved.detailTab! : fallback.detailTab,
    };
    const taskIds = new Set((snapshot?.tasks ?? []).filter(task => !task.archived && indexes?.visibleAgentIds.has(task.agentId) === true && taskBelongsToWorkspace(task, scope)).map(task => task.id) ?? []);
    const channelIds = new Set(availableChannels.map(channel => channel.id));
    const agentIds = indexes?.visibleAgentIds ?? new Set<string>();
    const projectIds = new Set(snapshot?.projects.map(project => project.id) ?? []);
    state.openIdeaProjectIds = state.openIdeaProjectIds.filter(id => projectIds.has(id) && (!scope.startsWith('project:') || scope === `project:${id}`));
    if (!state.selectedIdeaProjectId || !state.openIdeaProjectIds.includes(state.selectedIdeaProjectId)) state.selectedIdeaProjectId = null;
    state.openTaskIds = state.openTaskIds.filter(id => taskIds.has(id));
    state.openChannelIds = state.openChannelIds.filter(id => channelIds.has(id));
    state.openBrowserIds = state.openBrowserIds.filter(id => !!state.browserTabs[id]);
    if (!state.selectedBrowserId || !state.openBrowserIds.includes(state.selectedBrowserId)) state.selectedBrowserId = null;
    state.openGitTaskIds = state.openGitTaskIds.filter(id => taskIds.has(id));
    if (!state.selectedGitTaskId || !state.openGitTaskIds.includes(state.selectedGitTaskId)) state.selectedGitTaskId = null;
    state.openDraftIds = state.openDraftIds.filter(id => {
      const draft = state.taskDrafts[id];
      return !!draft && agentIds.has(draft.agentId) && taskBelongsToWorkspace(draft, scope);
    });
    // Closed draft tabs remain recoverable after restart; only their tab is closed.
    state.taskDrafts = Object.fromEntries(Object.entries(state.taskDrafts).filter(([, draft]) => {
      const value = draft as TaskDraft;
      return !!value;
    }));
    state.tabOrder = normalizeTabOrder(state.tabOrder, [
      ...state.openTaskIds.map(id=>({kind:'task' as const,id})), ...state.openDraftIds.map(id=>({kind:'draft' as const,id})),
      ...state.openChannelIds.map(id=>({kind:'channel' as const,id})), ...state.openTerminalIds.map(id=>({kind:'terminal' as const,id})), ...state.openBrowserIds.map(id=>({kind:'browser' as const,id})),
      ...state.openIdeaProjectIds.map(id=>({kind:'ideas' as const,id})),
      ...state.openGitTaskIds.map(id=>({kind:'git' as const,id})),
      ...(state.openEmptyIds ?? []).map(id=>({kind:'empty' as const,id})),
      ...(state.settingsOpen ? [{kind:'settings' as const,id:'settings'}] : []),
    ]);
    state.selectedTaskId = state.selectedTaskId && state.openTaskIds.includes(state.selectedTaskId) ? state.selectedTaskId : null;
    state.selectedChannelId = state.selectedChannelId && channelIds.has(state.selectedChannelId) ? state.selectedChannelId : null;
    state.currentDraftId = state.currentDraftId && state.openDraftIds.includes(state.currentDraftId) ? state.currentDraftId : null;
    state.focusedAgentId = state.focusedAgentId && agentIds.has(state.focusedAgentId) ? state.focusedAgentId : null;
    state.focusedProjectId = state.focusedProjectId && projectIds.has(state.focusedProjectId) ? state.focusedProjectId : null;
    if (state.pane === 'task' && !state.selectedTaskId && !state.currentDraftId) state.pane = 'overview';
    if (state.pane === 'channel' && !state.selectedChannelId) state.pane = 'overview';
    if (state.pane === 'settings' && !state.settingsOpen) state.pane = 'overview';
    if (state.pane === 'terminal' && !state.selectedTerminalId) state.pane = 'overview';
    if (state.pane === 'browser' && !state.selectedBrowserId) state.pane = 'overview';
    if (state.pane === 'ideas' && !state.selectedIdeaProjectId) state.pane = 'overview';
    if (state.pane === 'git' && !state.selectedGitTaskId) state.pane = 'overview';
    if (state.pane === 'overview' && !state.overviewOpen) state.pane = 'empty';
    return state;
  }
  function pruneWorkspaceScope() {
    if (embedded || !workspaceReady || workspaceTransition) return;
    persistWorkspace();
    const terminalIds = Object.fromEntries(Object.keys($terminalSessions).map(id => [id, id]));
    restoreState(sanitizePaneState(captureState() as unknown as Record<string, unknown>, terminalIds, activeWorkspaceKey), true);
    for (const id of paneIds(layout)) if (id !== 'main' && paneRefs[id]) {
      paneRefs[id].restoreState(sanitizePaneState(paneRefs[id].captureState() as unknown as Record<string, unknown>, terminalIds, activeWorkspaceKey), true);
    }
  }
  async function restoreWorkspace(saved = workspaceSet?.workspaces[activeWorkspaceKey], terminalIds: Record<string, string> = {}) {
    if (!saved || !snapshot || !isWorkspaceLayout(saved.layout)) return;
    layout = saved.layout;
    sidebarCollapsed = saved.sidebarCollapsed;
    collapsedAgents = saved.collapsedAgents;
    collapsedProjects = saved.collapsedProjects;
    await tick();
    // Shell restoration happens once at startup, never as a side effect of
    // navigating between workspaces.
    const replacements: Record<string, string> = { ...Object.fromEntries(saved.terminals.map(terminal => [terminal.id, terminal.id])), ...terminalIds };
    restoreState(sanitizePaneState(saved.main, replacements));
    for (const id of paneIds(layout)) if (id !== 'main' && saved.panes[id] && paneRefs[id]) {
      paneRefs[id].restoreState(sanitizePaneState(saved.panes[id], replacements));
    }
    activePaneId = paneIds(layout).includes(saved.activePaneId) ? saved.activePaneId : 'main';
  }
  async function restoreWorkspaceTerminals(workspace: PersistedWorkspace) {
    // A terminal is an owned process, not merely a tab. Restore only the
    // selected workspace at launch; inactive workspaces wait until the user
    // switches to them instead of eagerly reopening every remembered shell.
    const wanted = new Map<string, { id: string; hostId: string; cwd: string }>();
    for (const terminal of workspace.terminals) wanted.set(terminal.id, terminal);
    const replacements: Record<string, string> = {};
    if (!wanted.size) return replacements;
    const live = await bridge.listTerminals();
    await Promise.all([...wanted.values()].map(async terminal => {
      if (!snapshot?.hosts.some(host => host.id === terminal.hostId) || !terminal.cwd.trim()) { unavailableTerminals.add(terminal.id); return; }
      const existing = live.find(session => session.id === terminal.id);
      if (existing) { registerTerminal(existing); unavailableTerminals.delete(terminal.id); replacements[terminal.id] = existing.id; return; }
      try { const fresh = await bridge.openTerminal({ hostId: terminal.hostId, cwd: terminal.cwd }, 80, 24); registerTerminal(fresh); unavailableTerminals.delete(terminal.id); replacements[terminal.id] = fresh.id; }
      catch (reason) { unavailableTerminals.add(terminal.id); error = `Could not restore terminal in ${terminal.cwd}: ${text(reason)}. Its saved location has been preserved.`; }
    }));
    if (unavailableTerminals.size) notice = `${unavailableTerminals.size} saved terminal${unavailableTerminals.size === 1 ? '' : 's'} unavailable. Their locations are preserved for the next restart.`;
    return replacements;
  }
  function emptyWorkspace() {
    const state = captureState();
    return { ...state, ideaDraftKeys: {}, watchTaskIds: [], settingsEditor: { draft: null, edits: {} }, overviewOpen: true, settingsOpen: false, openTerminalIds: [], selectedTerminalId: null, openBrowserIds: [], selectedBrowserId: null, browserTabs: {}, openIdeaProjectIds: [], selectedIdeaProjectId: null, openGitTaskIds: [], selectedGitTaskId: null, openEmptyIds: [], selectedEmptyId: null, documents: {}, openTaskIds: [], openDraftIds: [], openChannelIds: [], tabOrder: [], taskDrafts: {}, drafts: {}, selectedTaskId: null, currentDraftId: null, selectedChannelId: null, focusedAgentId: null, focusedProjectId: null, pane: 'overview' as const, queuedAttachments: {}, attachmentContexts: {}, channelRecipients: {} };
  }
  export async function suspendBrowserTabs() {
    if (!nativeRuntime || !bridge.available) return;
    // Drain pending navigation/layout before parking the live pages. Hidden
    // children remain alive, preserving DOM, forms, scroll and JS state.
    await Promise.allSettled([...browserOpenings.values()]);
    await browserLayoutRuntime.tail.catch(() => {});
    for (const tab of Object.values(browserTabs)) {
      const bounds = browserBounds[tab.id];
      if (tab.unloaded || !bounds) continue;
      browserLayoutRevision.set(tab.id, (browserLayoutRevision.get(tab.id) ?? 0) + 1);
      const park = browserLayoutRuntime.tail.catch(() => {}).then(async () => {
        await bridge.browserSetLayout(tab.id, bounds, false);
        browserAppliedLayouts.delete(tab.id);
      });
      browserLayoutRuntime.tail = park;
      await park;
    }
  }
  async function suspendCurrentWorkspaceBrowsers() {
    const children = paneIds(layout).filter(id => id !== 'main').flatMap(id => {
      const pane = paneRefs[id] as unknown as { suspendBrowserTabs?: () => Promise<void> } | undefined;
      return pane?.suspendBrowserTabs ? [pane.suspendBrowserTabs()] : [];
    });
    const results = await Promise.allSettled([suspendBrowserTabs(), ...children]);
    const failed = results.find(result => result.status === 'rejected');
    if (failed?.status === 'rejected') throw failed.reason;
  }
  async function switchWorkspace(next: WorkspaceKey): Promise<boolean> {
    if (next === activeWorkspaceKey) return true;
    if (workspaceTransition || layoutPending()) { notice = 'Wait for the current send or upload before switching workspaces.'; return false; }
    if (!persistWorkspace()) return false;
    workspaceTransition = true;
    try {
      try { await suspendCurrentWorkspaceBrowsers(); }
      catch (reason) {
        error = `Could not switch workspace: ${text(reason)}. Browser tabs remain available to retry.`;
        return false;
      }
      activeWorkspaceKey = next;
      const saved = workspaceSet?.workspaces[next];
      if (saved) {
        const terminalIds = await restoreWorkspaceTerminals(saved);
        await restoreWorkspace(saved, terminalIds);
      }
      else { layout = { id: 'main' }; await tick(); restoreState(emptyWorkspace()); activePaneId = 'main'; }
    } finally { workspaceTransition = false; persistWorkspace(); }
    return activeWorkspaceKey === next;
  }
  async function openProjectWorkspace(project: Project) {
    const scope = `project:${project.id}` as WorkspaceKey;
    if (!await switchWorkspace(scope) || activeWorkspaceKey !== scope) return;
    mobileMain = true;
    collapsedProjects[project.id] = false;
    const tabs = paneIds(layout).flatMap(owner => (owner === 'main' ? allTabs() : paneRefs[owner]?.allTabs() ?? [])
      .map(tab => ({ owner, tab })));
    if (!tabs.length) { openProject(project); return; }

    const latestChat = tabs.reduce<(typeof tabs)[number] | null>((latest, candidate) => {
      if (candidate.tab.kind !== 'task') return latest;
      const task = snapshot?.tasks.find(item => item.id === candidate.tab.id);
      if (!task) return latest;
      const previous = latest && snapshot?.tasks.find(item => item.id === latest.tab.id);
      return !previous || task.updatedAt > previous.updatedAt ? candidate : latest;
    }, null);
    const selected = activePaneId === 'main' ? currentVimTab() : paneRefs[activePaneId]?.currentVimTab();
    const current = tabs.find(({ owner, tab }) => owner === activePaneId && tab.kind === selected?.kind && tab.id === selected.id);
    const target = latestChat ?? current ?? tabs.at(-1)!;
    activePaneId = target.owner;
    if (target.owner === 'main') focusExistingTab(target.tab);
    else paneRefs[target.owner]?.focusExistingTab(target.tab);
  }
  async function openGlobalOverview() {
    // `all` is deliberately its own persisted workspace. Returning to it must
    // not reuse or overwrite the current agent/project pane tree.
    const switched = await switchWorkspace('all');
    if (!switched || activeWorkspaceKey !== 'all') return;
    mobileMain = true;
    railAgentId = null;
    railProjectId = null;
    if (expandedPaneId) setPaneExpansion(null);
    activePaneId = 'main';
    overviewOpen = true;
    openOverview();
    focusRoutedPane();
  }
  function routeTaskWorkspace(task: Task) {
    if (embedded) { workspaceNavigation.task(task); return; }
    const target = workspaceForTask(task, activeWorkspaceKey);
    if (target !== activeWorkspaceKey) void switchWorkspace(target).then(changed => { if (changed) routeTask(task); });
    else routeTask(task);
  }
  function scheduleWorkspaceChange() {
    if (embedded) onWorkspaceChange?.();
    else workspaceSave.schedule();
  }
  // Svelte tracks every state read inside the effect below. These readers walk
  // exactly the state the saved workspace depends on, without copying drafts,
  // documents, or base64 attachment previews.
  function trackValue(_value: unknown): void {}
  function trackList(items: readonly unknown[] | null | undefined): void {
    if (!items) return;
    void items.length;
    for (const item of items) trackValue(item);
  }
  function trackRecord<T>(record: Record<string, T> | null | undefined, read: (value: T) => void): void {
    if (!record) return;
    for (const key of Object.keys(record)) { void key; read(record[key]); }
  }
  function trackDocument(document: MarkdownDocument): void {
    void document.taskId; void document.path; void document.title; void document.kind;
  }
  function trackTaskDraftFields(draft: TaskDraft): void {
    for (const value of Object.values(draft)) trackValue(value);
    const settings = draft.modelSettings;
    if (settings) { void settings.model; void settings.reasoningEffort; void settings.fastMode; }
  }
  function trackQueuedAttachments(items: Attachment[]): void {
    void items.length;
    for (const item of items) void item.id;
  }
  function trackAgent(agent: Agent | null | undefined): void {
    if (!agent) return;
    for (const value of Object.values(agent)) trackValue(value);
    if (agent.acp) { void agent.acp.command; trackList(agent.acp.args); }
    trackList(agent.expertise);
    trackList(agent.responsibilities);
    trackList(agent.skills);
    if (agent.jevModelTiers) for (const value of Object.values(agent.jevModelTiers)) trackValue(value);
    if (agent.modelCuration) for (const entry of agent.modelCuration) for (const value of Object.values(entry)) trackValue(value);
  }
  function trackLayout(node: PaneLayout): void {
    void node.id;
    if ('axis' in node) { void node.axis; void node.ratio; trackLayout(node.first); trackLayout(node.second); }
  }
  $effect(() => {
    // Track nested pane edits. Composer text has its own small effect below so
    // typing does not copy every retained draft and attachment preview.
    trackAgent(agentDraft);
    trackRecord(agentEdits, trackAgent);
    trackValue(overviewOpen); trackValue(settingsOpen); trackValue(settingsCategory);
    trackValue(selectedTerminalId); trackValue(selectedGitTaskId); trackValue(selectedEmptyId);
    trackValue(selectedTaskId); trackValue(currentDraftId); trackValue(selectedChannelId);
    trackValue(pane); trackValue(taskTitle); trackValue(taskAgentId); trackValue(taskProjectId);
    trackValue(taskParentId); trackValue(taskNativeSessionId); trackValue(taskCwd);
    trackValue(focusedAgentId); trackValue(focusedProjectId); trackValue(showDetail);
    trackValue(detailTab); trackValue(activePaneId); trackValue(sidebarCollapsed);
    trackList(openTerminalIds); trackList(openGitTaskIds); trackList(openEmptyIds);
    trackList(openTaskIds); trackList(openDraftIds); trackList(openChannelIds);
    trackList(paneLocal.order); trackList(recipients);
    trackRecord(drafts, trackValue);
    trackRecord(attachmentContexts, trackValue);
    trackRecord(collapsedAgents, trackValue);
    trackRecord(collapsedProjects, trackValue);
    trackRecord(documents, trackDocument);
    trackRecord(taskDrafts, trackTaskDraftFields);
    trackRecord(queuedAttachments, trackQueuedAttachments);
    trackRecord(channelRecipients, trackList);
    trackLayout(layout);
    workspaceReady;
    untrack(scheduleWorkspaceChange);
  });
  let composerPersistenceInitialized = false;
  $effect(() => {
    composer;
    workspaceReady;
    untrack(() => {
      if (!composerPersistenceInitialized) { composerPersistenceInitialized = true; return; }
      scheduleWorkspaceChange();
    });
  });
  function layoutPending() { return hasPending() || paneIds(layout).some(id=>paneRefs[id]?.hasPending()); }
  function tabCount(state: Pick<PaneState, 'openTaskIds'|'openDraftIds'|'openChannelIds'|'openTerminalIds'|'openGitTaskIds'|'openIdeaProjectIds'|'openEmptyIds'|'settingsOpen'>) { return paneTabCount(state); }
  function queueEmptyPaneRemoval(id: string) {
    if (!pendingEmptyPaneIds.includes(id)) pendingEmptyPaneIds = [...pendingEmptyPaneIds, id];
  }
  function collapseTablessPane() {
    if (orderedTabs().length) return;
    if (embedded) onClosePane?.(paneId);
    else queueEmptyPaneRemoval(paneId);
  }
  export function takeTab(tab: PaneTabTransfer): TabPayload | null {
    const active = currentVimTab();
    const wasActive = active?.kind === tab.kind && active.id === tab.id;
    const payload = takeTabPayload(tab);
    if (payload && wasActive) {
      const remaining = orderedTabs();
      const previous = paneLocal.mostRecentRemaining(activeWorkspaceKey, remaining);
      const next = previous ?? remaining.at(-1);
      if (next) focusExistingTab(next);
    }
    return payload;
  }
  function takeTabPayload(tab: PaneTabTransfer): TabPayload | null {
    saveCurrentDraft();
    if (ideaSaving || composerPending[`${tab.kind}:${tab.id}`] || pendingUploads[`${tab.kind}:${tab.id}`]) return null;
    if(tab.kind==='empty') {
      if (!openEmptyIds.includes(tab.id)) return null;
      const document = documents[tab.id];
      delete documents[tab.id]; delete documentContents[tab.id]; delete documentErrors[tab.id];
      openEmptyIds = openEmptyIds.filter(id => id !== tab.id);
      if (pane === 'empty' && selectedEmptyId === tab.id) { selectedEmptyId = null; openOverview(); }
      forgetTab(tab); return { tab, document };
    }
    if(tab.kind==='settings') {
      if(!settingsOpen)return null;
      const category=settingsCategory,settingsEditor:AgentEditorState=cloneAgentEditorState(agentDraft,agentEdits);closeSettings(false);forgetTab(tab);return {tab,settingsCategory:category,settingsEditor};
    }
    if(tab.kind==='terminal') {
      if(terminalBusy || !openTerminalIds.includes(tab.id))return null;
      openTerminalIds=openTerminalIds.filter(id=>id!==tab.id);
      if(pane==='terminal' && selectedTerminalId===tab.id)openOverview();
      forgetTab(tab);
      return {tab};
    }
    if(tab.kind==='browser') {
      if (browserOpenings.has(tab.id) || browserRequestedUrls.has(tab.id) || browserClosings.has(tab.id)) { notice = 'Wait for the browser navigation before moving this tab.'; return null; }
      const browser = browserTabs[tab.id]; if (!browser) return null;
      delete browserTabs[tab.id]; openBrowserIds = openBrowserIds.filter(id => id !== tab.id);
      if (pane === 'browser' && selectedBrowserId === tab.id) { selectedBrowserId = null; openOverview(); }
      forgetTab(tab); return { tab, browser: { ...browser } };
    }
    if(tab.kind==='ideas') {
      if (!openIdeaProjectIds.includes(tab.id)) return null;
      const ideaDraftKey = ideaDraftKeys[tab.id]; closeProjectIdeas(tab.id, false); forgetTab(tab); return {tab,ideaDraftKey};
    }
    if(tab.kind==='git') {
      if (!openGitTaskIds.includes(tab.id)) return null;
      openGitTaskIds=openGitTaskIds.filter(id=>id!==tab.id);
      if (pane==='git' && selectedGitTaskId===tab.id) { selectedGitTaskId=null; openOverview(); }
      forgetTab(tab); return {tab};
    }
    const attachments=queuedAttachments[`${tab.kind}:${tab.id}`], attachmentContext=attachmentContexts[`${tab.kind}:${tab.id}`];
    if (tab.kind === 'draft') {
      const draft = taskDrafts[tab.id];
      if (!draft) return null;
      const payload = {tab,draft:{...draft},text:draft.text,attachments,attachmentContext};
      closeTaskDraft(tab.id, false); delete taskDrafts[tab.id]; delete drafts[`draft:${tab.id}`];
      forgetTab(tab);
      return payload;
    }
    const key = `${tab.kind}:${tab.id}`, text = drafts[key] ?? '';
    if (tab.kind === 'task') closeTaskTab(tab.id, false);
    else {
      openChannelIds = openChannelIds.filter(id=>id!==tab.id);
      if (selectedChannelId === tab.id) openOverview();
    }
    delete drafts[key];
    forgetTab(tab);
    return {tab,text,attachments,attachmentContext,recipients:channelRecipients[tab.id],watch:tab.kind==='task' && watchTaskIds.includes(tab.id)};
  }
  export function receiveTab(payload: TabPayload, before?: TabKey) {
    const {tab} = payload;
    if(tab.kind==='empty') { if (!openEmptyIds.includes(tab.id)) openEmptyIds = [...openEmptyIds, tab.id]; if(payload.document) documents[tab.id]=payload.document; selectedEmptyId=tab.id; selectedTaskId=null; selectedChannelId=null; selectedTerminalId=null; currentDraftId=null; pane='empty'; rememberTab(tab,before); return; }
    if(tab.kind==='settings') {agentDraft=payload.settingsEditor?.draft??null;agentEdits=payload.settingsEditor?.edits??{};settingsCategory=payload.settingsCategory??'appearance';openSettings();rememberTab(tab,before);return;}
    if(tab.kind==='terminal') {openTerminalTab(tab.id);rememberTab(tab,before);return;}
    if(tab.kind==='browser') {
      if (browserOpenings.has(tab.id) || browserRequestedUrls.has(tab.id) || browserClosings.has(tab.id)) { notice = 'Wait for the browser navigation before moving this tab.'; return null; }
      const browser = payload.browser;
      if (!browser || browser.id !== tab.id || typeof browser.url !== 'string' || typeof browser.title !== 'string' || typeof browser.unloaded !== 'boolean') return;
      browserTabs[tab.id] = { ...browser }; openBrowser(tab.id); rememberTab(tab,before); return;
    }
    if(tab.kind==='ideas') {
      const project=snapshot?.projects.find(project=>project.id===tab.id);
      if (project) { if (openIdeaProjectIds.includes(tab.id) && payload.ideaDraftKey && ideaDraftKeys[tab.id] !== payload.ideaDraftKey) throw new Error('This pane already has an Idea List draft for that project.'); if(payload.ideaDraftKey) ideaDraftKeys[tab.id] = payload.ideaDraftKey; openProjectIdeas(project); rememberTab(tab,before); } return;
    }
    if(tab.kind==='git') {
      const task=snapshot?.tasks.find(task=>task.id===tab.id);
      if (task) { openGitReview(task); rememberTab(tab,before); }
      return;
    }
    if(tab.kind==='channel')channelRecipients[tab.id]=payload.recipients ?? [];
    queuedAttachments[`${tab.kind}:${tab.id}`]=payload.attachments ?? [];
    if(payload.attachmentContext) attachmentContexts[`${tab.kind}:${tab.id}`]=payload.attachmentContext;
    if (tab.kind === 'draft' && payload.draft) {
      taskDrafts[tab.id] = payload.draft;
      openTaskDraft(payload.draft); rememberTab(tab,before);
    } else if (tab.kind === 'task') {
      const task = snapshot?.tasks.find(task=>task.id===tab.id);
      if (task) { if(payload.watch && !watchTaskIds.includes(tab.id)) watchTaskIds=[...watchTaskIds,tab.id]; drafts[`task:${tab.id}`] = payload.text ?? ''; openTask(task); rememberTab(tab,before); }
    } else if (tab.kind === 'channel') {
      const channel = availableChannels.find(channel=>channel.id===tab.id);
      if (channel) { drafts[`channel:${tab.id}`] = payload.text ?? ''; openChannel(channel); rememberTab(tab,before); }
    }
  }
  async function setLayout(mode: PaneLayoutPreset) {
    if (embedded) { onLayout?.(mode); return; }
    if(layoutPending()) {notice='Wait for the message to be accepted before changing layout.';return;}
    const saved=captureChildren();
    const [columns, rows] = panePresetDimensions(mode);
    const existing = paneIds(layout), count = columns * rows;
    const ids = ['main',...existing.filter(id=>id!=='main')].slice(0,count);
    while(ids.length<count) ids.push(localUuid());
    for (const id of existing.filter(id=>!ids.includes(id))) {
      const source = paneRefs[id];
      for (const tab of source?.allTabs() ?? []) { const payload=source.takeTab(tab); if(payload) receiveTab(payload); }
    }
    layout = createPanePresetLayout(mode,ids,localUuid);
    if(!ids.includes(activePaneId)) activePaneId='main';
    await tick();
    for(const id of ids) if(saved[id]) paneRefs[id]?.restoreState(saved[id]);
  }
  async function splitPaneForVim(id: string, axis: 'horizontal' | 'vertical') {
    if (embedded) { onVimSplit?.(paneId, axis); return; }
    if (workspaceTransition || layoutPending()) { notice = 'Wait for the current action before splitting a pane.'; return; }
    if (!paneIds(layout).includes(id)) return;
    if (paneIds(layout).length >= MAX_WORKSPACE_PANES) { error = `Monitter supports up to ${MAX_WORKSPACE_PANES} panes.`; return; }
    saveCurrentDraft();
    const saved = captureChildren();
    const fresh = localUuid();
    const insert = (node: PaneLayout): PaneLayout => {
      if ('axis' in node) return { ...node, first: insert(node.first), second: insert(node.second) };
      return node.id === id ? { id: localUuid(), axis, ratio: .5, first: node, second: { id: fresh } } : node;
    };
    persistWorkspace(); workspaceTransition = true;
    try {
      layout = insert(layout); await tick();
      for (const pane of paneIds(layout)) if (saved[pane]) paneRefs[pane]?.restoreState(saved[pane]);
      activePaneId = fresh;
    } finally { workspaceTransition = false; persistWorkspace(); }
  }
  async function openSidebarChatInNewSplit(kind: 'task' | 'channel', id: string) {
    if (embedded) return;
    const source = activePaneId, previousCount = paneIds(layout).length;
    await splitPaneForVim(source, 'horizontal');
    if (paneIds(layout).length === previousCount || activePaneId === source) return;
    const destination = activePaneId;
    await tick();
    const receiver = destination === 'main' ? { openTask, openChannel } : paneRefs[destination];
    if (!receiver) { error = 'The new split pane could not be opened.'; return; }
    if (kind === 'task') {
      const task = snapshot?.tasks.find(item => item.id === id);
      if (task) receiver.openTask(task, true);
    } else {
      const channel = availableChannels.find(item => item.id === id);
      if (channel) receiver.openChannel(channel, true);
    }
  }
  async function dropTab(targetId: string, edge: DropEdge, tab: PaneTabTransfer, before?: TabKey, keepEmptySource = false) {
    if(embedded) return onTabDrop?.(targetId,edge,tab,before);
    if (workspaceTransition || composerPending[`${tab.kind}:${tab.id}`] || pendingUploads[`${tab.kind}:${tab.id}`] || terminalBusy) { notice='Wait for the current action before moving this tab.'; return; }
    const ids=paneIds(layout);
    if (!ids.includes(tab.sourcePaneId) || !ids.includes(targetId)) return;
    if (edge==='center' && targetId===tab.sourcePaneId) {
      if(before && before.kind===tab.kind && before.id===tab.id) return;
      if(targetId==='main') reorderTab(tab,before); else paneRefs[targetId]?.reorderTab(tab,before); return;
    }
    if (edge!=='center' && ids.length>=MAX_WORKSPACE_PANES) { notice=`Up to ${MAX_WORKSPACE_PANES} panes are available. Drop in the centre to move a tab.`; return; }
    if(edge!=='center' && layoutPending()) {notice='Wait for the message to be accepted before splitting a pane.';return;}
    if (edge === 'center' && tab.kind === 'ideas' && (targetId === 'main' ? allTabs() : paneRefs[targetId]?.allTabs() ?? []).some(item => item.kind === 'ideas' && item.id === tab.id)) { notice = 'That project’s Idea List is already open in the destination pane.'; return; }
    const source=tab.sourcePaneId==='main'?{takeTab,hasPending}:paneRefs[tab.sourcePaneId];
    if(!source || source.hasPending())return;
    const previousLayout=layout, previousMain=captureState(), previousChildren=captureChildren(), previousActive=activePaneId;
    // Keep disk state complete while split rendering temporarily unmounts panes.
    persistWorkspace();workspaceTransition=true;
    let moved=false;
    try {
      const payload=source.takeTab(tab);if(!payload)return;
      const saved=edge!=='center'?captureChildren():{};
      let destination=targetId;
      if(edge!=='center') {
        destination=localUuid();
        function insert(node:PaneLayout):PaneLayout {
          if('axis' in node)return {...node,first:insert(node.first),second:insert(node.second)};
          if(node.id!==targetId)return node;
          const fresh={id:destination}, before=edge==='left'||edge==='top';
          return {id:localUuid(),axis:edge==='left'||edge==='right'?'horizontal':'vertical',ratio:.5,first:before?fresh:node,second:before?node:fresh};
        }
        layout=insert(layout);
      }
      await tick();
      for(const id of paneIds(layout))if(saved[id])paneRefs[id]?.restoreState(saved[id]);
      const receiver=destination==='main'?{receiveTab,allTabs}:paneRefs[destination];
      if(!receiver)throw new Error('The destination pane could not be opened.');
      receiver.receiveTab(payload,before);
      if(!receiver.allTabs().some(item=>item.kind===tab.kind && item.id===tab.id))throw new Error('The destination could not accept this tab.');
      activePaneId=destination;moved=true;
    } catch(reason) {
      layout=previousLayout;await tick();restoreState(previousMain);
      for(const [id,state] of Object.entries(previousChildren))paneRefs[id]?.restoreState(state);
      activePaneId=previousActive;error=`Could not move tab: ${text(reason)}`;
    } finally {workspaceTransition=false;persistWorkspace();}
    if(moved){
      const remaining=tab.sourcePaneId==='main'?captureState():paneRefs[tab.sourcePaneId]?.captureState();
      if (!keepEmptySource && remaining && tabCount(remaining) === 0) await removeEmptyPane(tab.sourcePaneId);
    }
  }

  function dragTab(event:DragEvent,kind:PaneTabTransfer['kind'],id:string) {
    saveCurrentDraft();
    if(terminalBusy || !event.dataTransfer || composerPending[`${kind}:${id}`] || pendingUploads[`${kind}:${id}`]) {event.preventDefault();return;}
    event.dataTransfer.effectAllowed='move';
    event.dataTransfer.setData('application/x-monitter-tab',JSON.stringify({sourcePaneId:paneId,kind,id}));
  }
  function startTabPointer(event: PointerEvent, kind: PaneTabTransfer['kind'], id: string) {
    if (event.pointerType === 'touch' || event.button !== 0 || terminalBusy || composerPending[`${kind}:${id}`] || pendingUploads[`${kind}:${id}`]) return;
    // Do not cancel the initial press: Safari may then suppress the button's
    // synthetic click, turning ordinary tab activation into a second tap.
    // PaneGrid only prevents the pointer event once its drag threshold is met.
    const tab={sourcePaneId:paneId,kind,id};
    if (embedded) { onTabPointerStart?.(event,tab); return; }
    pointerTabDrag={tab,pointerId:event.pointerId,startX:event.clientX,startY:event.clientY};
  }
  function tabBarOver(event:DragEvent) {
    if(event.dataTransfer?.types.includes('application/x-monitter-tab')) {event.preventDefault();event.stopPropagation();}
  }
  function tabBarDrop(event:DragEvent) {
    const raw=event.dataTransfer?.getData('application/x-monitter-tab'); if(!raw)return;
    event.preventDefault();event.stopPropagation();
    try { void dropTab(paneId,'center',JSON.parse(raw)); } catch { /* Ignore non-Monitter data. */ }
  }
  function revealTabsFromPaneTop(event: PointerEvent) {
    if (event.pointerType !== 'mouse' || mobileSidebar || snapshot?.settings.autoHideTabs !== true || globalOverview) {
      autoHiddenTabsRevealed = false;
      return;
    }
    const paneTop = event.currentTarget instanceof HTMLElement ? event.currentTarget.getBoundingClientRect().top : 0;
    autoHiddenTabsRevealed = event.clientY >= paneTop && event.clientY <= paneTop + 40;
  }
  function clearAutoHiddenTabReveal() { autoHiddenTabsRevealed = false; }
  function paneAutoHideTrigger(node: HTMLElement) {
    node.addEventListener('pointermove', revealTabsFromPaneTop);
    node.addEventListener('pointerleave', clearAutoHiddenTabReveal);
    return {
      destroy() {
        node.removeEventListener('pointermove', revealTabsFromPaneTop);
        node.removeEventListener('pointerleave', clearAutoHiddenTabReveal);
      },
    };
  }
  $effect(() => {
    if (mobileSidebar || snapshot?.settings.autoHideTabs !== true || globalOverview) autoHiddenTabsRevealed = false;
  });
  function attachmentTargets():{target:AttachmentTarget;scope:string}[] {
    if(pane==='task' && !currentDraftId && selectedTask) return [{target:{taskId:selectedTask.id},scope:`${selectedTask.hostId}:${selectedTask.cwd}`}];
    const agentIds=pane==='channel'?effectiveRecipients:currentDraftId?[taskAgentId]:[];
    return agentIds.flatMap(agentId=>{
      const agent=visibleAgents.find(item=>item.id===agentId);if(!agent)return [];
      const projectId=pane==='channel'?null:taskProjectId||null;
      const cwd=snapshot?.projects.find(project=>project.id===projectId)?.workspaces.find(workspace=>workspace.hostId===agent.hostId)?.cwd || agent.cwd || snapshot?.hosts.find(host=>host.id===agent.hostId)?.defaultCwd || '';
      return [{target:{agentId,projectId},scope:`${agent.hostId}:${cwd}`}];
    }).filter((target,index,all)=>all.findIndex(other=>other.scope===target.scope)===index);
  }
  const attachmentScope=$derived(attachmentTargets().map(item=>item.scope).sort().join('|'));
  $effect(()=>{
    const key=currentDraftKey();
    if(key && !pendingUploads[key] && queuedAttachments[key]?.length && attachmentContexts[key]!==attachmentScope) {
      queuedAttachments[key]=[];
      notice='The working folder or recipients changed. Attach the files again for this destination.';
    }
  });
  function removeAttachment(id:string) {
    const key=currentDraftKey();if(!key)return;
    const item=queuedAttachments[key]?.find(item=>item.id===id);
    queuedAttachments[key]=(queuedAttachments[key]??[]).filter(other=>item?.sourceId?other.sourceId!==item.sourceId:other.id!==id);
  }
  function clearAttachments(key:string,ids:string[]) {queuedAttachments[key]=(queuedAttachments[key]??[]).filter(item=>!ids.includes(item.id)); publishComposer(key, currentDraftKey() === key ? composer : drafts[key] ?? sharedComposers.get(key)?.text ?? '');}
  async function attachFiles(items:(File|string|AttachmentFileData)[], captured?:{key:string;targets:{target:AttachmentTarget;scope:string}[];scope:string}):Promise<boolean> {
    const key=captured?.key ?? currentDraftKey(), targets=captured?.targets ?? attachmentTargets(), scope=captured?.scope ?? attachmentScope;
    if(!key || (pendingUploads[key] ?? false) || (key.startsWith('draft:') && composerPending[key]))return false;
    if(!captured && pane==='channel' && selectedChannelId && projectBoardId(selectedChannelId)) {error='Project board notes support text only.';return false;}
    if(!targets.length) {error='Choose an agent to receive these files.';return false;}
    pendingUploads[key]=true;error='';
    try {
      for(const item of items) {
        const file:AttachmentFileData=typeof item==='string'?await bridge.readAttachmentFile(item):item instanceof File?await readBrowserFile(item):item;
        const preview=file.mimeType.startsWith('image/') ? await thumbnail(item instanceof File ? item : nativeBlob(file)) : null, sourceId=localUuid();
        const uploaded:Attachment[]=[];
        for(const {target} of targets) uploaded.push(await bridge.storeAttachment(target,file,preview,sourceId));
        attachmentContexts[key]=scope;
        queuedAttachments[key]=[...(queuedAttachments[key]??[]),...uploaded];
      }
      return true;
    } catch(reason) {error=text(reason);return false;}
    finally {pendingUploads[key]=false;}
  }
  async function processVoiceRecording(file:AttachmentFileData) {
    const key=currentDraftKey();
    if(!key || !(nativeRuntime || (isLanBrowser() && !embedded)) || voiceProcessing[key]) return;
    const targets=attachmentTargets(), scope=attachmentScope;
    if(!targets.length) { voiceErrors[key]='Choose an agent to receive this voice message.'; return; }
    voiceProcessing[key]=true; voiceErrors[key]='';
    try {
      const transcription = nativeRuntime && macPlatform && snapshot?.settings.voiceTranscriptionEngine === 'apple'
        ? await bridge.transcribeVoiceMessageApple(file.dataBase64)
        : await bridge.transcribeVoiceMessage(file.dataBase64);
      const transcript=transcription.text.trim();
      // A pane switch must not lose the transcript. Keep it with the captured
      // composer, while refusing to apply it after that destination changes.
      if(key===currentDraftKey() && scope!==attachmentScope) return;
      appendVoiceTranscript(key,transcript);
    } catch(reason) { voiceErrors[key]=`Could not transcribe the voice message: ${text(reason)}`; }
    finally { voiceProcessing[key]=false; }
  }
  function appendVoiceTranscript(key:string, transcript:string) {
    const value=transcript.trim();
    if(!key || !value) return;
    const draftId=key.startsWith('draft:')?key.slice('draft:'.length):'';
    const previous=key===currentDraftKey()?composer:(sharedComposers.get(key)?.text ?? drafts[key] ?? (draftId ? taskDrafts[draftId]?.text : '') ?? '');
    const next=previous ? `${previous.replace(/\s+$/, '')}\n\n${value}` : value;
    drafts[key]=next;
    if(key===currentDraftKey()) composer=next;
    if(draftId) {
      const draft=taskDrafts[draftId];
      if(draft) taskDrafts[draftId]={...draft,text:next};
    }
    publishComposer(key,next);
  }
  export async function attachNativeFiles(paths:string[]):Promise<void> {await attachFiles(paths);}
  function fileDrop(node:HTMLElement) {
    const over=(event:DragEvent)=>{if(event.dataTransfer?.types.includes('Files')){event.preventDefault();event.stopPropagation();node.classList.add('drop-files');}};
    const clear=()=>node.classList.remove('drop-files');
    const leave=(event:DragEvent)=>{if(!(event.relatedTarget instanceof Node) || !node.contains(event.relatedTarget))clear();};
    const drop=(event:DragEvent)=>{clear();const files=Array.from(event.dataTransfer?.files??[]);if(files.length){event.preventDefault();event.stopPropagation();void attachFiles(files);}};
    const paste=(event:ClipboardEvent)=>{const files=Array.from(event.clipboardData?.files??[]);if(files.length){if(!event.clipboardData?.getData('text/plain'))event.preventDefault();void attachFiles(files);}};
    node.addEventListener('dragover',over);node.addEventListener('dragleave',leave);node.addEventListener('drop',drop);node.addEventListener('paste',paste);
    return {destroy(){node.removeEventListener('dragover',over);node.removeEventListener('dragleave',leave);node.removeEventListener('drop',drop);node.removeEventListener('paste',paste);}};
  }
  const draftModelSettings=$derived(currentTaskDraft?.modelAgentId===taskAgentId ? currentTaskDraft?.modelSettings ?? null : null);
  const draftSandbox=$derived(currentTaskDraft?.sandboxAgentId===taskAgentId ? currentTaskDraft?.sandbox ?? taskFormAgent?.sandbox ?? 'read-only' : taskFormAgent?.sandbox ?? 'read-only');
  async function changeModel(settings:ModelSettings) {
    const draft=currentTaskDraft, agentId=taskAgentId, taskId=selectedTask?.id ?? draft?.createdTaskId;
    if(taskId) {
      const ticket=++snapshotIssued;
      const result=await bridge.setTaskModelSettings(taskId,settings);
      applySnapshot(result,ticket);
    }
    if(draft && taskDrafts[draft.id]) taskDrafts[draft.id]={...taskDrafts[draft.id],modelSettings:settings,modelAgentId:agentId};
  }
  async function changeSandbox(sandbox:Sandbox) {
    const draft=currentTaskDraft, agentId=taskAgentId, taskId=selectedTask?.id ?? draft?.createdTaskId;
    if(taskId) {
      const ticket=++snapshotIssued;
      const result=await bridge.setTaskSandbox(taskId,sandbox);
      applySnapshot(result,ticket);
    }
    if(draft && taskDrafts[draft.id]) taskDrafts[draft.id]={...taskDrafts[draft.id],sandbox,sandboxAgentId:agentId};
  }
  const activeTurnDelivery = "Delivered to the recipient’s active turn via its Monitter inbox.";
  const collaborationStatus = (item: CollaborationRecord) => item.result === activeTurnDelivery ? "Delivered" : item.status;
  const profileList = (value: string[] | undefined) => (value ?? []).join("\n");
  const parseProfileList = (value: string) => value.split(/\n/);
  const senderName = (message: (typeof messages)[number]) => {
    if (message.role === 'user' && message.externalMcpSenderName) return `Agent: ${message.externalMcpSenderName}`;
    if (message.role === 'user') return splitOperatorMessage(message.text).name ?? operatorShareFor(message.taskId)?.primary.name ?? null;
    const sender = (message as typeof message & { senderAgentId?: string | null }).senderAgentId;
    return sender ? visibleAgents.find(agent => agent.id === sender)?.name ?? "Agent" : null;
  };
  const operatorMessageText = (value: string) => splitOperatorMessage(value.replace(/^\[Two human operators are collaborating[^\n]*\]\n/, '')).text;
  const observedTaskIds = $derived(snapshot && $activeOperatorShare ? sharedTaskIds(snapshot, $activeOperatorShare) : new Set<string>());
  const observerNames = $derived($activeOperatorShare ? [$activeOperatorShare.visitor.name] : []);
  const operatorShareFor = (taskId: string) => {
    const share = $activeOperatorShare;
    return share && snapshot && sharedTaskIds(snapshot, share).has(taskId) ? share : null;
  };
  const operatorPrompt = (taskId: string, value: string) => {
    const share = operatorShareFor(taskId);
    return share ? formatOperatorMessage([share.primary, share.visitor], share.primary, value) : value;
  };
  function shareSelectedChat() {
    if (!selectedTask || selectedTask.archived || selectedTask.channelId) return;
    workspaceShareTaskId.set(selectedTask.id);
    workspaceShareOpen.set(true);
    taskMenu = false;
  }
  const delegated = $derived(
    selectedTask
      ? (indexes?.tasksByParent.get(selectedTask.id) ?? [])
      : [],
  );
  const availableChannels = $derived([...(snapshot?.channels ?? []), ...projectBoardChannels(snapshot)]);
  const activeChannel = $derived(
    selectedChannelId ? availableChannels.find(channel => channel.id === selectedChannelId) ?? null : null,
  );
  const activeChannelTasks = $derived(
    activeChannel
      ? (indexes?.runningTasksByChannel.get(activeChannel.id) ?? []).filter(task => indexes?.visibleAgentIds.has(task.agentId) === true)
      : [],
  );
  const channelLiveErrors = $derived(activeChannel
    ? visibleTasks.filter(task => task.channelId === activeChannel.id && task.status === 'error')
    : []);
  const activeChannelStarting = $derived(
    !!(activeChannel && (composerPending[`channel:${activeChannel.id}`]
      || (activeChannelTasks.length && !activeChannelTasks.some(taskIsStepping)))),
  );
  type ChannelTranscriptDisplay = { messages: Channel['messages']; agents: Agent[]; tintUserMessages: boolean; optimisticMessages: OptimisticMessage[]; confirmedDeliveryIds: Record<string, true>; waiting: { agentId: string; starting: boolean }[] };
  const channelWaiting = $derived.by(() => [
    ...[...new Set(activeChannelTasks.map(task => task.agentId))].map(agentId => ({ agentId, starting: false })),
    ...(activeChannel && composerPending[`channel:${activeChannel.id}`] && !activeChannelTasks.length ? effectiveRecipients.map(agentId => ({ agentId, starting: true })) : []),
  ]);
  const channelTranscriptFingerprint = $derived(JSON.stringify({
    messages: activeChannel?.messages ?? [],
    optimistic: optimisticMessages.filter(message => message.kind === 'channel' && message.targetId === activeChannel?.id),
    confirmedDeliveryIds, waiting: channelWaiting,
  }));
  const channelTranscriptBuffer = createTranscriptBuffer<ChannelTranscriptDisplay>(
    () => activeChannel?.id ?? '',
    () => ({ messages: activeChannel?.messages ?? [], agents: visibleAgents, tintUserMessages: snapshot?.settings.tintUserMessages === true, optimisticMessages: optimisticMessages.filter(message => message.kind === 'channel' && message.targetId === activeChannel?.id), confirmedDeliveryIds, waiting: channelWaiting }),
    () => channelTranscriptFingerprint,
  );
  const displayedChannelTranscript = $derived(channelTranscriptBuffer.value());
  function handleChannelFollowChange(following: boolean) { channelTranscriptBuffer.setFollowing(following); }
  const localHost = $derived(indexes?.localHost ?? null);
  const defaultAgent = $derived(indexes?.defaultAgent ?? null);
  const text = (reason: unknown) =>
    reason instanceof Error ? reason.message : String(reason);
  // Phones drop and recover their relay connection routinely on cellular/Wi-Fi
  // handoffs; popping an alert for every blip is noisy. Only a persistent run
  // of failed reconnects (tracked in lan.ts) is worth interrupting the user
  // about, so quietly hold the message otherwise.
  const errorIsQuietDisconnect = $derived(error.includes(OWNER_RELAY_DISCONNECTED_MESSAGE) && !isOwnerRelayReconnectPersistent());
  const avatarSrc = (agent: Agent | null | undefined) => {
    const value = agent?.avatar;
    return value && /^data:image\/(png|jpeg|webp);base64,/i.test(value) ? value : null;
  };
  const isMonaAgent = (agent: Agent | null | undefined) => {
    const provider = String(agent?.provider ?? '').toLowerCase();
    const command = agent?.acp?.command?.toLowerCase() ?? '';
    return provider === 'mona' || agent?.model?.toLowerCase() === 'mona' || command.includes('mona-acp');
  };
  async function chooseAvatar(file?: File) {
    if (!agentDraft || !file) return;
    if (!['image/png', 'image/jpeg', 'image/webp'].includes(file.type) || file.size > 2 * 1024 * 1024) { error = 'Choose a PNG, JPEG, or WebP image up to 2 MiB.'; return; }
    const target = agentDraft;
    const reader = new FileReader();
    reader.onerror = () => { if (agentDraft === target) error = 'Could not read this image.'; };
    reader.onload = () => {
      if (agentDraft !== target || agentRoute.kind === 'directory') return;
      if (typeof reader.result === 'string' && reader.result.length <= 3 * 1024 * 1024) {
        target.avatar = reader.result;
        if (target.id) markAgentDirty(target.id);
      }
      else error = 'Avatar image is too large.';
    };
    reader.readAsDataURL(file);
  }
  const date = (time: number) =>
    new Intl.DateTimeFormat(undefined, {
      hour: "2-digit",
      minute: "2-digit",
    }).format(time);
  const relative = (time: number) => {
    const mins = Math.round((Date.now() - time) / 60000);
    return mins < 1
      ? "now"
      : mins < 60
        ? `${mins}m ago`
        : `${Math.round(mins / 60)}h ago`;
  };
  const activityAvatarFor = (agent: Agent | null | undefined) => {
    const name = agent?.name?.trim() || 'Agent';
    const provider = String(agent?.provider ?? '').toLowerCase();
    const tone = isMonaAgent(agent) ? 'mona'
      : /open\s?code/i.test(name) ? 'opencode'
      : /claude/i.test(name) ? 'claude'
      : /codex/i.test(name) ? 'codex'
      : provider === 'codex' ? 'codex' : provider === 'claude' ? 'claude' : 'default';
    return { tone };
  };
  const blankHost = (): Host => ({
    id: "",
    name: "",
    kind: "local",
    address: "",
    user: "",
    port: 0,
    identityFile: "",
    defaultCwd: "",
    codexPath: "",
    claudePath: "",
    opencodePath: "",
    hermesPath: "",
  });
  const blankAgent = (): Agent => ({
    id: "",
    name: "",
    description: "",
    instructions: "",
    provider: "codex",
    model: "",
    hostId: localHost?.id ?? "",
    cwd: localHost?.defaultCwd ?? "",
    color: "#3f9d6a",
    avatar: null,
    expertise: [], responsibilities: [], skills: [], collaborationEnabled: true,
    sandbox: "read-only",
    codexHome: null,
    jevRouting: 'inherit',
    jevModelTiers: { fast: '', balanced: '', strong: '', frontier: '' },
  });
  const blankChannel = (): Channel => ({
    id: "",
    name: "",
    description: "",
    agentIds: [],
    messages: [],
  });
  const isSnapshot = (value: unknown): value is Snapshot =>
    typeof value === "object" &&
    value !== null &&
    "agents" in value &&
    "tasks" in value;
  function rgb(hex: string) {
    return [1, 3, 5].map((index) =>
      Number.parseInt(hex.slice(index, index + 2), 16),
    );
  }
  function luminance(channels: number[]) {
    return channels
      .map((channel) => {
        const value = channel / 255;
        return value <= 0.04045
          ? value / 12.92
          : ((value + 0.055) / 1.055) ** 2.4;
      })
      .reduce(
        (sum, value, index) => sum + value * [0.2126, 0.7152, 0.0722][index],
        0,
      );
  }
  function contrast(a: number[], b: number[]) {
    const x = luminance(a),
      y = luminance(b);
    return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
  }
  function readable(colour: number[], background: number[], target: number) {
    for (let step = 0; step <= 100; step++) {
      const adjusted = colour.map((channel) =>
        Math.round(channel + ((target - channel) * step) / 100),
      );
      if (contrast(adjusted, background) >= 4.5) return adjusted;
    }
    return [target, target, target];
  }
  function browserThemeColours(selectedTheme: AppThemeSelection, tint: number) {
    const light = applyThemeContrast(appThemePreset(selectedTheme.light).light, 'light', selectedTheme.contrast),
      dark = applyThemeContrast(appThemePreset(selectedTheme.dark).dark, 'dark', selectedTheme.contrast);
    return {
      light: mixThemeColour(light.sidebar, selectedTheme.accent ?? light.accent, (tint / 100) * 0.5),
      dark: mixThemeColour(dark.sidebar, selectedTheme.accent ?? dark.accent, tint / 100),
    };
  }
  // Plain caches: writing them must not become an effect dependency. Only the
  // root surface renders document-wide appearance; embedded panes inherit it.
  let lastAppearanceKey: string | undefined;
  let lastBrowserChromeKey: string | undefined;
  function syncBrowserChrome(settings: Snapshot['settings'], selectedTheme: AppThemeSelection, tint: number) {
    const systemDark = settings.theme === 'system' && window.matchMedia('(prefers-color-scheme: dark)').matches;
    const key = browserChromeKey(settings, selectedTheme, tint, systemDark) + JSON.stringify($desktopAppearance);
    if (key === lastBrowserChromeKey) return;
    const colours = browserThemeColours(selectedTheme, tint),
      dark = settings.theme === 'dark' || systemDark,
      colour = $desktopAppearance?.palette.sidebar ?? (dark ? colours.dark : colours.light),
      root = document.documentElement,
      meta = document.querySelector<HTMLMetaElement>('meta[name="theme-color"]');
    // Glass needs a native desktop backdrop. A phone/browser's transparent
    // document exposes the WebView backing colour and washes out dark surfaces.
    const glass = nativeRuntime && settings.windowSurface === 'glass';
    root.style.backgroundColor = glass ? 'transparent' : colour;
    document.body.style.backgroundColor = glass ? 'transparent' : colour;
    meta?.setAttribute('content', colour);
    try {
      window.localStorage.setItem('monitter.appearance.browser-colours.v1', JSON.stringify(colours));
      window.localStorage.setItem('monitter.appearance.mode.v1', settings.theme);
    } catch { /* Live colour still applies when client storage is unavailable. */ }
    lastBrowserChromeKey = key;
  }
  function applyAppearance(settings: Snapshot["settings"], selectedTheme: AppThemeSelection = $appTheme, scale = activeInterfaceScale) {
    const tint = $surfaceTint;
    const key = appearanceKey(settings, selectedTheme, scale, tint, nativeRuntime) + JSON.stringify($desktopAppearance);
    if (key === lastAppearanceKey) return;
    const root = document.documentElement,
      light = $desktopAppearance?.palette ?? applyThemeContrast(appThemePreset(selectedTheme.light).light, 'light', selectedTheme.contrast),
      dark = $desktopAppearance?.palette ?? applyThemeContrast(appThemePreset(selectedTheme.dark).dark, 'dark', selectedTheme.contrast),
      lightAccent = $desktopAppearance?.palette.accent ?? selectedTheme.accent ?? light.accent,
      darkAccent = $desktopAppearance?.palette.accent ?? selectedTheme.accent ?? dark.accent,
      lightColour = rgb(lightAccent),
      darkColour = rgb(darkAccent);
    root.dataset.appThemeLight = selectedTheme.light;
    root.dataset.appThemeDark = selectedTheme.dark;
    root.dataset.theme = $desktopAppearance ? ($desktopAppearance.dark ? 'dark' : 'light') : settings.theme;
    root.dataset.windowSurface = nativeRuntime && ['opaque', 'translucent', 'glass'].includes(settings.windowSurface ?? '')
      ? settings.windowSurface!
      : 'opaque';
    syncBrowserChrome(settings, selectedTheme, tint);
    root.dataset.density = ['tight', 'normal', 'spacious'].includes(settings.interfaceDensity ?? '')
      ? settings.interfaceDensity!
      : 'normal';
    root.style.setProperty('--interface-font-ratio', String((settings.interfaceFontSize ?? 14) / 14));
    root.style.setProperty('--chat-font-ratio', String((settings.chatFontSize ?? 13) / 13));
    root.style.setProperty('--chat-font-size', `${settings.chatFontSize ?? 13}px`);
    root.style.setProperty('--terminal-font-size', String(settings.terminalFontSize ?? 14));
    root.style.setProperty('--interface-font-weight', String(settings.interfaceFontWeight ?? 400));
    root.style.setProperty('--chat-font-weight', String(settings.chatFontWeight ?? 400));
    root.style.setProperty('--terminal-font-weight', String(settings.terminalFontWeight ?? 400));
    root.style.setProperty('--chat-line-height', String(settings.chatLineHeight ?? 1.65));
    root.style.setProperty('--terminal-line-height', String(settings.terminalLineHeight ?? 1));
    root.style.setProperty('--window-transparency', `${settings.windowTransparency ?? 18}%`);
    const fontStack = (name: string | undefined, fallback: string) => name?.trim() ? `${JSON.stringify(name.trim())}, ${fallback}` : fallback;
    root.style.setProperty('--interface-font', fontStack(settings.interfaceFont, '"IBM Plex Sans", system-ui, sans-serif'));
    root.style.setProperty('--chat-font', fontStack(settings.chatFont, '"IBM Plex Sans", system-ui, sans-serif'));
    root.style.setProperty('--terminal-font', fontStack(settings.terminalFont, '"IBM Plex Mono", Menlo, monospace'));
    for (const [mode,palette,accent] of [['light',light,lightAccent],['dark',dark,darkAccent]] as const) {
      for (const key of ['paper','sidebar','panel','line','soft','code','ink','muted'] as const) {
        root.style.setProperty(`--app-${mode}-${key}`, palette[key]);
      }
      root.style.setProperty(`--app-${mode}-accent`, accent);
    }
    root.style.setProperty('--app-light-accent-rgb', lightColour.join(', '));
    root.style.setProperty('--app-dark-accent-rgb', darkColour.join(', '));
    root.style.setProperty('--app-light-accent-ink', `rgb(${readable(lightColour, rgb(light.paper), 0).join(', ')})`);
    root.style.setProperty('--app-dark-accent-ink', `rgb(${readable(darkColour, rgb(dark.paper), 255).join(', ')})`);
    root.style.setProperty('--app-light-on-accent', contrastForeground(lightAccent));
    root.style.setProperty('--app-dark-on-accent', contrastForeground(darkAccent));
    for (const legacy of ['--paper-base','--sidebar-base','--panel-base','--line-base','--soft-base','--code-base','--ink','--muted','--accent','--accent-rgb','--accent-light-ink','--accent-dark-ink','--on-accent']) root.style.removeProperty(legacy);
    root.style.setProperty("--interface-scale", String(scale / 100));
    const browserScale = nativeRuntime ? 1 : scale / 100;
    const previousBrowserScale = root.style.getPropertyValue("--browser-interface-scale");
    root.style.setProperty("--browser-interface-scale", String(browserScale));
    root.style.setProperty("--browser-interface-scale-inverse", String(1 / browserScale));
    if (previousBrowserScale !== String(browserScale)) window.dispatchEvent(new Event('monitter:interface-scale'));
    if (nativeRuntime && appliedScale !== scale) {
      appliedScale = scale;
      void getCurrentWebview().setZoom(scale / 100).catch(reason => {
        appliedScale = 0;
        lastAppearanceKey = undefined;
        error = `Could not apply interface scale: ${text(reason)}`;
      });
    }
    lastAppearanceKey = key;
  }
  $effect(() => {
    const selectedTheme = $appTheme;
    const scale = activeInterfaceScale;
    if (!embedded && snapshot) applyAppearance(snapshot.settings,selectedTheme,scale);
  });
  function applySnapshot(next: Snapshot, ticket: number, fromBridge = true) {
    if (ticket < snapshotApplied) return;
    snapshotApplied = ticket;
    // Local optimistic state can change while the revisioned bridge keeps the
    // same cached Snapshot object. Reconciliation must still run on that cache
    // hit even though replacing the visible snapshot would be redundant.
    reconcileOptimisticMessages(next);
    // Revision-aware bridge snapshots retain object identity when unchanged.
    // Avoid unnecessary appearance and workspace work on a poll no-op.
    if (fromBridge && next === lastBridgeSnapshot) return;
    if (fromBridge) lastBridgeSnapshot = next;
    snapshot = next;
    if(embedded) onSnapshot?.(next); else { applyAppearance(next.settings,$appTheme); untrack(pruneWorkspaceScope); }
  }
  function sameAttachments(left: Attachment[], right: string[]) {
    return left.length === right.length && left.every(item => right.includes(item.id));
  }
  function sameMessageAttachments(left: Attachment[], right: Attachment[] | undefined) {
    return sameAttachments(left, (right ?? []).map(item => item.id));
  }
  function confirmedMessageId(message: OptimisticMessage, next: Snapshot, used: Set<string>) {
    if (message.kind === 'draft') return undefined;
    if (message.kind === 'task') {
      return next.messages.find(item => item.taskId === message.targetId && item.role === 'user'
        && !used.has(item.id) && !message.baselineIds.has(item.id) && item.text === message.text && sameMessageAttachments(message.attachments, item.attachments));
    }
    const channel = next.channels.find(item => item.id === message.targetId);
    return channel?.messages.find(item => item.role === 'user' && !used.has(item.id) && !message.baselineIds.has(item.id) && item.text === message.text && sameMessageAttachments(message.attachments, item.attachments));
  }
  function messageQueued(message: OptimisticMessage, next: Snapshot, used: Set<string>) {
    if (message.kind === 'draft') return undefined;
    return next.queuedMessages.find(item => !used.has(item.id) && (message.kind === 'task' ? item.taskId === message.targetId : item.channelId === message.targetId)
      && !message.baselineQueuedIds.has(item.id) && item.text === message.text && sameAttachments(message.attachments, item.attachmentIds));
  }
  function reconcileOptimisticMessages(next: Snapshot) {
    // A response has no request ID. Consume each newly-observed server message
    // at most once so two identical quick sends cannot both vanish on one ack.
    const used = new Set<string>();
    const confirmedOptimistic = new Set<string>();
    const confirmed = optimisticMessages.flatMap(message => {
      const match = confirmedMessageId(message, next, used);
      if (!match || used.has(match.id)) return [];
      used.add(match.id);
      confirmedOptimistic.add(message.id);
      return [match.id];
    });
    if (confirmed.length) confirmedDeliveryIds = { ...confirmedDeliveryIds, ...Object.fromEntries(confirmed.map(id => [id, true] as const)) };
    const usedQueued = new Set<string>();
    const remaining = optimisticMessages.filter(message => {
      if (confirmedOptimistic.has(message.id)) return false;
      const queued = messageQueued(message, next, usedQueued);
      if (!queued) return true;
      usedQueued.add(queued.id);
      return false;
    });
    if (remaining.length !== optimisticMessages.length) optimisticMessages = remaining.map(message => ({...message, baselineIds: new Set([...message.baselineIds, ...used]), baselineQueuedIds: new Set([...message.baselineQueuedIds, ...usedQueued])}));
  }
  let workspaceConnected = $state<boolean | null>(null);
  let restoringInitialWorkspace = false;
  let snapshotLoadError = '';
  async function restoreInitialWorkspace() {
    if (embedded || workspaceReady || restoringInitialWorkspace || !snapshot) return;
    restoringInitialWorkspace = true;
    try {
      workspaceSet = loadWorkspaceSet();
      if (workspaceSet) {
        seedSharedComposers(workspaceSet);
        activeWorkspaceKey = workspaceSet.activeWorkspaceKey;
        const activeWorkspace = workspaceSet.workspaces[activeWorkspaceKey];
        const terminalIds = await restoreWorkspaceTerminals(activeWorkspace);
        await restoreWorkspace(activeWorkspace, terminalIds);
      }
    } catch (reason) {
      // A disconnected read has not corrupted the saved layout. Leave it
      // untouched and retry after a successful snapshot read. Terminal opens
      // handle their own errors and are never replayed by this retry.
      if (isOwnerRelayDisconnectedError(reason)) return;
      workspacePersistenceDisabled = true;
      workspacePersistenceError = text(reason);
      error = `Could not restore workspace state: ${workspacePersistenceError}`;
    } finally {
      restoringInitialWorkspace = false;
    }
    workspaceReady = true;
    if (!workspacePersistenceDisabled) persistWorkspace();
  }
  async function reload() {
    const ticket = ++snapshotIssued;
    try {
      applySnapshot(await bridge.getSnapshot(), ticket);
      if (snapshotLoadError && error === snapshotLoadError) error = '';
      snapshotLoadError = '';
      scheduleUsageRefresh();
      workspaceConnected = bridge.available;
      await restoreInitialWorkspace();
    } catch (reason) {
      if (isOwnerRelayDisconnectedError(reason)) return;
      workspaceConnected = false;
      snapshotLoadError = text(reason);
      error = snapshotLoadError;
    }
  }
  async function run<T>(
    action: () => Promise<T>,
    success = "",
  ): Promise<T | null> {
    const ticket = ++snapshotIssued;
    busy = true;
    error = "";
    notice = "";
    try {
      const result = await action();
      if (isSnapshot(result)) applySnapshot(result, ticket);
      notice = success;
      return result;
    } catch (reason) {
      error = text(reason);
      return null;
    } finally {
      busy = false;
    }
  }
  async function resolveApproval(request: ApprovalRequest, decision: ApprovalDecision) {
    if (busy || request.status !== 'pending') return;
    resolvingApprovalId = request.id;
    try {
      await run(() => bridge.resolveApproval(request.id, decision));
    } finally {
      resolvingApprovalId = null;
    }
  }
  let revokingApprovalRuleId = $state<string | null>(null);
  async function revokeApprovalRule(rule: ApprovalRule) {
    if (busy || revokingApprovalRuleId) return;
    revokingApprovalRuleId = rule.id;
    try { await run(() => bridge.revokeApprovalRule(rule.id), 'Saved approval revoked.'); }
    finally { revokingApprovalRuleId = null; }
  }
  async function resolveInput(request: ApprovalRequest, response: unknown) {
    if (busy || request.status !== 'pending') return;
    resolvingApprovalId = request.id;
    try {
      const encoded = JSON.stringify(response);
      if (encoded === undefined) throw new Error('Input response must be JSON data.');
      await run(() => bridge.resolveInput(request.id, JSON.parse(encoded) as JsonValue));
    }
    finally { resolvingApprovalId = null; }
  }
  function debouncedReload() {
    // A busy native event stream must not starve polling by resetting this
    // deadline for every event. bridge.getSnapshot coalesces the actual read.
    if (refreshTimer) return;
    refreshTimer = setTimeout(() => { refreshTimer = undefined; void reload(); }, 125);
  }
  function startRootLifecycle() {
    const storedView = loadSidebarViewPreference(sidebarViewClient);
    if (storedView) { sidebarViewState.view = storedView; sidebarViewInitialized = true; saveSidebarViewPreference(sidebarViewClient, storedView); }
    sidebarViewClientReady = true;
    try{const saved=JSON.parse(localStorage.getItem('monitter.sidebar-order.v1')??'{}');if(saved && typeof saved==='object' && !Array.isArray(saved))sidebarOrder=Object.fromEntries(Object.entries(saved).filter(([,ids])=>Array.isArray(ids)&&ids.every(id=>typeof id==='string')) as [string,string[]][]);}catch{/* Use original order if storage is unavailable. */}
    let unlisten: (() => void) | undefined;
    let unlistenDrop: (() => void) | undefined;
    let unlistenCloseTab: UnlistenFn | undefined;
    let unlistenBeforeQuit: UnlistenFn | undefined;
    let mounted = true;
    let dragGeneration = 0;
    const clearNativeDrop = () => document.querySelectorAll('.composer.drop-files').forEach(node=>node.classList.remove('drop-files'));
    const persistOnPageHide = () => workspaceSave.flush();
    window.addEventListener('pagehide', persistOnPageHide);
    void refreshUsage('if-stale');
    const usageTimer = setInterval(() => { void refreshUsage('if-stale'); }, 65_000);
    void (async () => {
      try {
        if (nativeRuntime) {
          const stopBeforeQuit = await listen('monitter-before-quit', async () => {
            if (workspaceReady && !workspaceSave.flush()) { error = workspacePersistenceError || 'Could not save workspace state before quitting.'; return; }
            try { await invokeCommand('finish_quit'); } catch (reason) { error = `Could not quit: ${text(reason)}`; }
          });
          if (mounted) unlistenBeforeQuit = stopBeforeQuit; else { stopBeforeQuit(); return; }
        }
        const stopListening = await bridge.onChanged(debouncedReload);
        if (!mounted) {
          stopListening();
          return;
        }
        unlisten = stopListening;
        await reload();
        if (mounted && initialTaskId) {
          const task = snapshot?.tasks.find(t => t.id === initialTaskId && !t.archived);
          if (task) routeTask(task);
        }
        if(nativeRuntime) {
          const stopCloseTab = await listen('monitter-close-tab', () => {
            if (mounted) {
              cancelPaneFocusChord();
              closeFocusedTab();
            }
          });
          if (mounted) unlistenCloseTab = stopCloseTab; else stopCloseTab();
          const stopDrop=await getCurrentWebview().onDragDropEvent(event=>{
            const payload=event.payload, generation=++dragGeneration;
            if(payload.type==='leave') { clearNativeDrop(); return; }
            if(payload.type==='drop') clearNativeDrop();
            void (async()=>{
              const physical=await getCurrentWindow().innerSize();
              if(!mounted || (payload.type!=='drop' && generation!==dragGeneration))return;
              const x=payload.position.x/(physical.width/window.innerWidth), y=payload.position.y/(physical.height/window.innerHeight);
              const composerNode=document.elementFromPoint(x,y)?.closest('.composer');
              if(payload.type!=='drop') {
                clearNativeDrop();
                composerNode?.classList.add('drop-files');
                return;
              }
              if(!composerNode)return;
              const id=composerNode.closest<HTMLElement>('[data-pane-id]')?.dataset.paneId ?? 'main';
              if(id==='main') await attachNativeFiles(payload.paths); else await paneRefs[id]?.attachNativeFiles(payload.paths);
            })().catch(reason=>{clearNativeDrop();error=text(reason)});
          });
          if(mounted)unlistenDrop=stopDrop;else stopDrop();
        }
      } catch (reason) {
        if (mounted) error = text(reason);
      }
    })();
    return () => {
      mounted = false;
      clearTimeout(refreshTimer);
      if (usageRefreshTimer !== undefined) clearTimeout(usageRefreshTimer);
      clearInterval(usageTimer);
      unlisten?.();
      unlistenDrop?.();
      unlistenCloseTab?.();
      unlistenBeforeQuit?.();
      cancelPaneFocusChord();
      workspaceSave.flush();
      workspaceSave.cancel();
      window.removeEventListener('pagehide', persistOnPageHide);
      clearNativeDrop();
    };
  }
  function currentDraftKey() {
    if (pane === "task" && currentDraftId) return `draft:${currentDraftId}`;
    if (pane === "task" && selectedTaskId) return `task:${selectedTaskId}`;
    if (pane === "channel" && selectedChannelId)
      return `channel:${selectedChannelId}`;
    return null;
  }
  function saveCurrentDraft() {
    taskMenu = false;
    railAgentId = null;
    railProjectId = null;
    const key = currentDraftKey();
    if(pane==='channel' && selectedChannelId)channelRecipients[selectedChannelId]=[...recipients];
    if (key && drafts[key] !== composer) drafts[key] = composer;
    if (key) publishComposer(key, composer);
    if (pane === "task" && currentDraftId && taskDrafts[currentDraftId]) {
      const current = taskDrafts[currentDraftId];
      if (current.text !== composer || current.title !== taskTitle || current.agentId !== taskAgentId || current.projectId !== taskProjectId || current.parentId !== taskParentId || current.nativeSessionId !== taskNativeSessionId || current.cwd !== taskCwd) {
        taskDrafts[currentDraftId] = { ...current, text: composer, title: taskTitle, agentId: taskAgentId, projectId: taskProjectId, parentId: taskParentId, nativeSessionId: taskNativeSessionId, cwd: taskCwd };
      }
    }
  }
  function terminalTarget():TerminalTarget {
    if(pane==='task' && selectedTask && !currentDraftId)return {taskId:selectedTask.id};
    if(currentTaskDraft && taskAgentId)return {agentId:taskAgentId,projectId:taskProjectId||null};
    if(pane==='agent' && focusedAgent)return {agentId:focusedAgent.id};
    if(pane==='project' && focusedProject)return {projectId:focusedProject.id};
    if(pane==='terminal' && selectedTerminal)return {hostId:selectedTerminal.hostId};
    if(activeWorkspaceKey.startsWith('agent:'))return {agentId:activeWorkspaceKey.slice(6)};
    if(activeWorkspaceKey.startsWith('project:'))return {projectId:activeWorkspaceKey.slice(8)==='unassigned'?null:activeWorkspaceKey.slice(8)};
    return {};
  }
  export async function newTerminal() {
    const emptyId = pane === 'empty' && selectedEmptyId && !documents[selectedEmptyId] ? selectedEmptyId : null;
    await runTerminalCommand('', emptyId);
  }
  async function runTerminalCommand(command: string, replaceEmptyId: string | null = null) {
    if(terminalBusy)return;
    const workspaceKey = activeWorkspaceKey;
    const target=terminalTarget();
    if(command) target.command=command;
    terminalBusy=true;error='';
    try {
      const session=await bridge.openTerminal(target,80,24);
      registerTerminal(session);openTerminalTab(session.id);
      if (replaceEmptyId && workspaceKey === activeWorkspaceKey) replaceEmptyTab(replaceEmptyId, { kind: 'terminal', id: session.id });
    }
    catch(reason){error=`Could not open terminal: ${text(reason)}`;}
    finally{terminalBusy=false;}
  }
  function nativeResumeCommand(provider: Provider, sessionId: string): string {
    switch (provider) {
      case 'claude': return `claude --resume ${sessionId}`;
      case 'codex': return `codex resume ${sessionId}`;
      default: return '';
    }
  }
  function openNativeSessionTerminal(task: Task) {
    if (!task.nativeSessionId) return;
    const command = nativeResumeCommand(task.provider, task.nativeSessionId);
    if (command) void runTerminalCommand(command);
  }
  export function openTerminalTab(id:string) {
    if(!$terminalSessions[id])return;
    // Opening a terminal is navigation just like opening a chat. Keep the
    // mobile sidebar from remaining over the newly-selected pane.
    mobileMain = true;
    saveCurrentDraft();if(!openTerminalIds.includes(id))openTerminalIds=[...openTerminalIds,id];
    rememberTab({kind:'terminal',id});
    selectedTerminalId=id;selectedEmptyId=null;selectedTaskId=null;selectedChannelId=null;currentDraftId=null;
    focusedAgentId=null;focusedProjectId=null;composer='';pane='terminal';
  }
  $effect(() => {
    const sessions=$terminalSessions, ids=openTerminalIds;
    if(!ids.some(id=>!sessions[id]))return;
    untrack(()=>{
      openTerminalIds=ids.filter(id=>sessions[id]);
      paneLocal.restore(orderedTabs(), availableTabs());
      if(pane!=='terminal'||!selectedTerminalId||sessions[selectedTerminalId]) { collapseTablessPane(); return; }
      const terminal=openTerminalIds.at(-1);
      const task=snapshot?.tasks.find(task=>task.id===openTaskIds.at(-1));
      const channel=availableChannels.find(channel=>channel.id===openChannelIds.at(-1));
      const draft=taskDrafts[openDraftIds.at(-1)??''];
      if(terminal)openTerminalTab(terminal);
      else if(task)openTask(task);
      else if(channel)openChannel(channel);
      else if(draft)openTaskDraft(draft);
      else openOverview();
      // Runtime terminal removal is also a tab close. Do not retain a blank
      // split merely because the session disappeared outside the tab button.
      collapseTablessPane();
    });
  });
  async function closeTerminalTab(id:string, collapse = true) {
    if(terminalBusy)return;
    terminalBusy=true;
    try {await closeTerminalSession(id);openTerminalIds=openTerminalIds.filter(value=>value!==id);forgetTab({kind:'terminal',id});
      if(pane==='terminal' && selectedTerminalId===id) {const next=openTerminalIds.at(-1);if(next)openTerminalTab(next);else openOverview();}
      if (collapse) collapseTablessPane();
    } catch(reason){error=`Could not close terminal: ${text(reason)}`;}
    finally{terminalBusy=false;}
  }
  function routeTerminal(id:string) {
    if(embedded){onTerminalSelect?.(id);return;}
    mobileMain = true;
    const owner=findPaneTabOwner(paneIds(layout), activePaneId, allTabs(), paneRefs,
      tab => paneTabMatches(tab, {kind:'terminal',id}));
    if (!owner) {
      const scope = Object.entries(workspaceSet?.workspaces ?? {}).find(([key, workspace]) => key !== activeWorkspaceKey && workspace.terminals.some(terminal => terminal.id === id))?.[0] as WorkspaceKey | undefined;
      if (scope) { void switchWorkspace(scope).then(changed => { if (changed) routeTerminal(id); }); return; }
    }
    if(owner && owner!=='main'){activePaneId=owner;paneRefs[owner]?.openTerminalTab(id);}
    else{activePaneId='main';openTerminalTab(id);}
  }
  function closeOverview() {
    const next=orderedTabs().at(-1);
    if(!next){if(embedded)onClosePane?.(paneId);else void removeEmptyPane(paneId);return;}
    overviewOpen=false;
    if(pane!=='overview')return;
    if(next.kind==='settings')openSettings();
    else if(next.kind==='terminal')openTerminalTab(next.id);
    else if(next.kind==='browser')openBrowser(next.id);
    else if(next.kind==='ideas'){const project=snapshot?.projects.find(item=>item.id===next.id);if(project)openProjectIdeas(project);}
    else if(next.kind==='git'){const task=snapshot?.tasks.find(item=>item.id===next.id);if(task)openGitReview(task);}
    else if(next.kind==='draft')openTaskDraft(taskDrafts[next.id]);
    else if(next.kind==='task'){const task=snapshot?.tasks.find(item=>item.id===next.id);if(task)openTask(task);}
    else {const channel=availableChannels.find(item=>item.id===next.id);if(channel)openChannel(channel);}
  }
  async function removeEmptyPane(id:string) {
    if(embedded){onClosePane?.(id);return;}
    queueEmptyPaneRemoval(id);
    await drainEmptyPaneRemovals();
  }
  function paneState(id: string): PaneState | null {
    if (!paneIds(layout).includes(id)) return null;
    return id === 'main' ? captureState() : paneRefs[id]?.captureState() ?? null;
  }
  async function drainEmptyPaneRemovals() {
    if (embedded || workspaceTransition || !pendingEmptyPaneIds.length) return;
    for (const id of [...pendingEmptyPaneIds]) {
      const state = paneState(id);
      // A recursive PaneGrid update may briefly unbind an embedded surface
      // between its tab mutation and the next keyed leaf mount. It is not a
      // signal that the pane gained a tab: retain the request until its state
      // is readable (or until the layout no longer contains it).
      if (!state && paneIds(layout).includes(id)) continue;
      const decision = state ? paneRemovalDecision(state, paneIds(layout).length, layoutPending()) : 'keep';
      if (decision === 'keep') {
        pendingEmptyPaneIds = pendingEmptyPaneIds.filter(candidate => candidate !== id);
        continue;
      }
      if (decision === 'defer') continue;
      pendingEmptyPaneIds = pendingEmptyPaneIds.filter(candidate => candidate !== id);
      await removeEmptyPaneNow(id);
    }
  }
  async function removeEmptyPaneNow(id:string) {
    const ids=paneIds(layout);
    if(ids.length===1 || !ids.includes(id))return;
    if(workspaceTransition || layoutPending()){queueEmptyPaneRemoval(id);return;}
    if((id==='main'?allTabs():paneRefs[id]?.allTabs()??[]).length)return;
    const states:Record<string,PaneState>={main:captureState(),...captureChildren()};
    function prune(node:PaneLayout):PaneLayout|null {
      if(!('axis' in node))return node.id===id?null:node;
      const first=prune(node.first),second=prune(node.second);
      return first && second?{...node,first,second}:first??second;
    }
    let next=prune(layout)!;
    const promoted=id==='main'?paneIds(next)[0]:null;
    if(promoted){
      const rename=(node:PaneLayout):PaneLayout=>'axis' in node?{...node,first:rename(node.first),second:rename(node.second)}:node.id===promoted?{id:'main'}:node;
      next=rename(next);
    }
    persistWorkspace();workspaceTransition=true;
    try {
      layout=next;await tick();
      if(promoted)restoreState(states[promoted]);
      for(const remaining of paneIds(next))if(remaining!=='main' && states[remaining])paneRefs[remaining]?.restoreState(states[remaining]);
      if(activePaneId===id)activePaneId=promoted?'main':paneIds(next)[0];
      else if(activePaneId===promoted)activePaneId='main';
      pendingEmptyPaneIds=remapQueuedPaneRemovals(pendingEmptyPaneIds,id,promoted);
      expandedPaneId=expandedPaneId===null?null:remapPromotedPaneId(expandedPaneId,id,promoted);
    }finally{workspaceTransition=false;persistWorkspace();}
  }
  $effect(() => {
    pendingEmptyPaneIds;
    layout;
    terminalBusy;
    workspaceTransition;
    if (!embedded) void drainEmptyPaneRemovals();
  });
  function handleChildWorkspaceChange() {
    workspaceSave.schedule();
    void drainEmptyPaneRemovals();
  }
  function openOverview() {
    saveCurrentDraft();
    selectedTaskId = null;
    currentDraftId = null;
    selectedChannelId = null;
    composer = "";
    focusedAgentId = null;
    focusedProjectId = null;
    pane = overviewOpen ? "overview" : "empty";
  }
  export function openTask(task: Task, allowDuplicate = false) {
    perfMark('chat-open');
    if (!taskBelongsToWorkspace(task, activeWorkspaceKey)) { workspaceNavigation.task(task); return; }
    if (!allowDuplicate && focusExistingChat('task', task.id, paneId)) return;
    saveCurrentDraft();
    if (!openTaskIds.includes(task.id)) openTaskIds = [...openTaskIds, task.id];
    rememberTab({kind:'task',id:task.id});
    selectedTaskId = task.id;
    currentDraftId = null;
    selectedChannelId = null;
    const key = `task:${task.id}`, shared = sharedComposers.get(key);
    if (shared) { drafts[key] = shared.text; queuedAttachments[key] = [...shared.attachments]; if (shared.context) attachmentContexts[key] = shared.context; else delete attachmentContexts[key]; }
    composer = shared?.text ?? drafts[key] ?? "";
    focusedAgentId = null;
    focusedProjectId = null;
    pane = "task";
    scrollRevision += 1;
    perfMark('chat-state-applied');
  }
  function closeTaskTab(id: string, collapse = true) {
    openTaskIds = openTaskIds.filter(openId => openId !== id);
    forgetTab({kind:'task',id});
    if (selectedTaskId === id) {
      const next = openTasks.at(-1);
      if (next) openTask(next); else openOverview();
    }
    if (collapse) collapseTablessPane();
  }
  function routeProjectIdeas(project: Project) {
    if (embedded) { workspaceNavigation.ideas(project); return; }
    const scope = activeWorkspaceKey.startsWith('project:') && activeWorkspaceKey !== `project:${project.id}` ? `project:${project.id}` as WorkspaceKey : activeWorkspaceKey;
    if (scope !== activeWorkspaceKey) { void switchWorkspace(scope).then(changed => { if(changed) routeProjectIdeas(project); }); return; }
    mobileMain = true;
    const owner=findPaneTabOwner(paneIds(layout),activePaneId,allTabs(),paneRefs,tab=>tab.kind==='ideas'&&tab.id===project.id);
    const target=owner ?? activePaneId;
    activePaneId=target;
    if(target==='main')openProjectIdeas(project); else paneRefs[target]?.openProjectIdeas(project);
  }
  export function openProjectIdeas(project: Project) {
    if(activeWorkspaceKey.startsWith('project:') && activeWorkspaceKey !== `project:${project.id}`){workspaceNavigation.ideas(project);return;}
    saveCurrentDraft();
    ideaDraftKeys[project.id] ??= localUuid();
    openIdeaProjectIds = [...new Set([...openIdeaProjectIds, project.id])];
    selectedIdeaProjectId = project.id;
    selectedTaskId = null; currentDraftId = null; selectedChannelId = null;
    selectedTerminalId = null; focusedAgentId = null; focusedProjectId = null;
    pane = 'ideas'; mobileMain = true;
    rememberTab({kind:'ideas',id:project.id});
  }
  function closeProjectIdeas(id: string, collapse = true) {
    openIdeaProjectIds = openIdeaProjectIds.filter(value => value !== id);
    forgetTab({kind:'ideas',id});
    if (selectedIdeaProjectId === id) { selectedIdeaProjectId = null; if (pane === 'ideas') openOverview(); }
    if (collapse) collapseTablessPane();
  }
  export function openGitReview(task: Task) {
    if (!taskBelongsToWorkspace(task, activeWorkspaceKey)) { workspaceNavigation.task(task); return; }
    saveCurrentDraft();
    if (!openGitTaskIds.includes(task.id)) {
      openGitTaskIds = [...openGitTaskIds, task.id];
      rememberTab({ kind: 'git', id: task.id });
    }
    selectedGitTaskId = task.id;
    selectedTaskId = null; currentDraftId = null; selectedChannelId = null;
    selectedTerminalId = null; selectedBrowserId = null;
    focusedAgentId = null; focusedProjectId = null;
    pane = 'git';
  }
  function closeGitReview(id: string, collapse = true) {
    openGitTaskIds = openGitTaskIds.filter(openId => openId !== id);
    forgetTab({ kind: 'git', id });
    if (selectedGitTaskId === id) {
      selectedGitTaskId = null;
      const task = snapshot?.tasks.find(item => item.id === openGitTaskIds.at(-1));
      const sourceTask = snapshot?.tasks.find(item => item.id === id);
      if (task) openGitReview(task); else if (sourceTask && openTaskIds.includes(id)) openTask(sourceTask); else openOverview();
    }
    if (collapse) collapseTablessPane();
  }
  export function openChannel(channel: Channel, allowDuplicate = false) {
    if (activeWorkspaceKey !== 'all') { workspaceNavigation.channel(channel); return; }
    if (!allowDuplicate && focusExistingChat('channel', channel.id, paneId)) return;
    if(!openChannelIds.includes(channel.id)) openChannelIds=[...openChannelIds,channel.id];
    rememberTab({kind:'channel',id:channel.id});
    saveCurrentDraft();
    selectedChannelId = channel.id;
    selectedTaskId = null;
    currentDraftId = null;
    recipients = channelRecipients[channel.id] ?? [];
    composer = drafts[`channel:${channel.id}`] ?? "";
    focusedAgentId = null;
    focusedProjectId = null;
    pane = "channel";
    scrollRevision += 1;
  }
  export function openEmptyTab() {
    saveCurrentDraft();
    const id = localUuid();
    openEmptyIds = [...openEmptyIds, id];
    selectedEmptyId = id; selectedTaskId = null; selectedChannelId = null; selectedTerminalId = null; currentDraftId = null;
    focusedAgentId = null; focusedProjectId = null; composer = ''; pane = 'empty';
    rememberTab({ kind: 'empty', id });
    focusSelectedTabInput();
  }
  function replaceEmptyTab(emptyId: string, replacement: TabKey) {
    if (!openEmptyIds.includes(emptyId) || documents[emptyId]) return;
    rememberTab(replacement, { kind: 'empty', id: emptyId });
    openEmptyIds = openEmptyIds.filter(id => id !== emptyId);
    if (selectedEmptyId === emptyId) selectedEmptyId = null;
    forgetTab({ kind: 'empty', id: emptyId });
  }
  export function openBrowserTab() {
    if (!nativeRuntime || !bridge.available) { notice = 'Browser tabs require the native desktop app.'; return; }
    saveCurrentDraft();
    const emptyId = pane === 'empty' && selectedEmptyId && !documents[selectedEmptyId] ? selectedEmptyId : null;
    const id = localUuid();
    // A tab is inert until the user enters an address. Never create a network
    // request merely because a workspace or a tab strip was restored.
    browserTabs[id] = { id, url: '', title: 'New browser tab', unloaded: true };
    openBrowserIds = [...openBrowserIds, id];
    selectedBrowserId = id; selectedTaskId = null; selectedChannelId = null; selectedTerminalId = null; selectedEmptyId = null; currentDraftId = null;
    focusedAgentId = null; focusedProjectId = null; composer = ''; pane = 'browser';
    rememberTab({ kind: 'browser', id });
    if (emptyId) replaceEmptyTab(emptyId, { kind: 'browser', id });
  }
  function openBrowser(id: string) {
    const tab = browserTabs[id]; if (!tab) return;
    saveCurrentDraft(); if (!openBrowserIds.includes(id)) openBrowserIds = [...openBrowserIds, id];
    selectedBrowserId = id; selectedTaskId = null; selectedChannelId = null; selectedTerminalId = null; selectedEmptyId = null; currentDraftId = null;
    focusedAgentId = null; focusedProjectId = null; composer = ''; pane = 'browser'; rememberTab({ kind: 'browser', id });
    if (!tab.unloaded && nativeRuntime && bridge.available) void refreshBrowserState(id);
  }
  function applyBrowserState(state: { tabId: string; url: string; title: string; canGoBack: boolean | null; canGoForward: boolean | null }, preserveAddress = false) {
    const tab = browserTabs[state.tabId];
    if (!tab) return;
    const url = preserveAddress ? tab.url : state.url, title = state.title || tab.title;
    if (tab.url !== url || tab.title !== title || tab.unloaded)
      browserTabs[state.tabId] = { ...tab, url, title, unloaded: false };
    const history = browserHistory[state.tabId];
    if (!history || history.canGoBack !== state.canGoBack || history.canGoForward !== state.canGoForward)
      browserHistory[state.tabId] = { canGoBack: state.canGoBack, canGoForward: state.canGoForward };
  }
  function refreshBrowserState(id: string): Promise<void> {
    const pending = browserRefreshes.get(id); if (pending) return pending;
    const epoch = browserEpoch.get(id) ?? 0, requestedUrl = browserTabs[id]?.url;
    const refresh = (async () => {
      try {
        const state = await bridge.browserGetState(id);
        if ((browserEpoch.get(id) ?? 0) !== epoch || browserClosings.has(id) || !browserTabs[id] || browserTabs[id].unloaded || browserTabs[id].url !== requestedUrl) return;
        applyBrowserState(state, browserRequestedUrls.has(id));
      } catch { /* The native child may still be creating or have been unloaded. */ }
    })();
    browserRefreshes.set(id, refresh);
    void refresh.finally(() => { if (browserRefreshes.get(id) === refresh) browserRefreshes.delete(id); });
    return refresh;
  }
  async function ensureNativeBrowser(id: string): Promise<boolean> {
    const tab = browserTabs[id], bounds = browserBounds[id];
    if (!tab || browserClosings.has(id) || !bounds || !nativeRuntime || !bridge.available) return false;
    if (!tab.unloaded) return true;
    const pending = browserOpenings.get(id); if (pending) return pending;
    const epoch = browserEpoch.get(id) ?? 0;
    const opening = (async () => {
      try {
        // Creation is deliberately blank. `navigateBrowser` performs the only
        // user-requested navigation after this child view is available.
        const state = await bridge.browserOpen(id, 'about:blank', bounds);
        const current = browserTabs[id];
        if ((browserEpoch.get(id) ?? 0) !== epoch || !current) { try { await bridge.browserClose(id); } catch { /* Closing an already-removed child is harmless. */ } return false; }
        liveBrowserTabs.add(id);
        browserAppliedLayouts.delete(id);
        applyBrowserState(state, true);
        return true;
      } catch (reason) { error = `Could not show browser tab: ${text(reason)}`; return false; }
      finally { browserOpenings.delete(id); }
    })();
    browserOpenings.set(id, opening);
    return opening;
  }
  async function layoutBrowser(id: string, viewport: BrowserViewport) {
    const tab = browserTabs[id];
    if ((!tab && viewport.visible) || browserClosings.has(id) || !nativeRuntime || !bridge.available) return;
    // DOM rects are CSS coordinates after the renderer WebView zoom. Tauri
    // child-webview bounds are window logical coordinates before that zoom.
    // At the default 125% UI scale this multiplies the CSS rect by 1.25,
    // preventing the native child from rendering at the observed 0.8 size.
    const nativeZoom = nativeRuntime ? activeInterfaceScale / 100 : 1;
    // The active pane outline is drawn by the shell renderer and cannot paint
    // above a native child WebView. Leave its 2 CSS-pixel left/right/bottom
    // stroke exposed; the top stroke is above this content viewport already.
    const focusedPane = embedded ? active : !sidebarSelected && activePaneId === 'main';
    const borderInset = focusedPane && snapshot?.settings.showActivePaneBorder !== false ? 2 : 0;
    const left = Math.round((viewport.x + borderInset) * nativeZoom);
    const top = Math.round(viewport.y * nativeZoom);
    const right = Math.round((viewport.x + viewport.width - borderInset) * nativeZoom);
    const bottom = Math.round((viewport.y + viewport.height - borderInset) * nativeZoom);
    const candidate: BrowserBounds = {
      x: left, y: top,
      width: Math.max(0, right - left), height: Math.max(0, bottom - top),
    };
    // Webview teardown may report 0×0. Native bounds reject that shape, so
    // retain the last valid geometry for the mandatory hidden transition.
    if (candidate.width > 0 && candidate.height > 0) browserBounds[id] = candidate;
    const bounds = browserBounds[id];
    if (!bounds) return;
    // An unloaded tab has no child to hide or resize. It remains inert until
    // address submission creates its blank native child.
    if (tab?.unloaded || !liveBrowserTabs.has(id)) return;
    const revision = (browserLayoutRevision.get(id) ?? 0) + 1;
    browserLayoutRevision.set(id, revision);
    const visible = viewport.visible;
    const write = browserLayoutRuntime.tail.catch(() => {}).then(async () => {
      // Collapse bursts of resize/movement reports to the newest bounds for
      // this tab, and never resurrect a child after unload or close.
      if (browserLayoutRevision.get(id) !== revision || browserClosings.has(id) || !liveBrowserTabs.has(id) || (visible && (!browserTabs[id] || browserTabs[id].unloaded))) return;
      const key = `${window.innerWidth}:${window.innerHeight}:${bounds.x}:${bounds.y}:${bounds.width}:${bounds.height}:${visible}`;
      if (browserAppliedLayouts.get(id) === key) return;
      try {
        await bridge.browserSetLayout(id, bounds, visible);
        browserAppliedLayouts.set(id, key);
      }
      catch (reason) {
        if (browserLayoutRevision.get(id) === revision && !browserClosings.has(id) && browserTabs[id] && !browserTabs[id].unloaded)
          error = `Could not position browser tab: ${text(reason)}`;
      }
    });
    browserLayoutRuntime.tail = write;
    await write;
  }
  function browserAddress(raw: string): string | null {
    const candidate = raw.trim(); if (!candidate) return null;
    const bareHostPort = /^(?:localhost|(?:\d{1,3}\.){3}\d{1,3}|[a-z0-9.-]+):\d+(?:[/?#]|$)/i.test(candidate);
    const localHostPort = /^(?:localhost|(?:\d{1,3}\.){3}\d{1,3}):\d+(?:[/?#]|$)/i.test(candidate);
    const withScheme = bareHostPort ? `${localHostPort ? 'http' : 'https'}://${candidate}`
      : /^[a-z][a-z0-9+.-]*:/i.test(candidate) ? candidate : `https://${candidate}`;
    try {
      const parsed = new URL(withScheme);
      if (!['http:', 'https:'].includes(parsed.protocol) || parsed.username || parsed.password) return null;
      return parsed.href;
    } catch { return null; }
  }
  async function navigateBrowser(id: string, url: string) {
    const tab = browserTabs[id], address = browserAddress(url);
    if (browserClosings.has(id)) return;
    if (!tab || !address || !nativeRuntime || !bridge.available) { if (tab && url.trim()) error = 'Enter an http or https address without embedded credentials.'; return; }
    browserRequestedUrls.set(id, address);
    browserTabs[id] = { ...tab, url: address, title: tab.title || 'Browser' };
    try {
      if (!await ensureNativeBrowser(id)) return;
      const state = await bridge.browserNavigate(id, address);
      applyBrowserState(state);
    } catch (reason) { error = `Could not navigate browser tab: ${text(reason)}`; }
    finally { if (browserRequestedUrls.get(id) === address) browserRequestedUrls.delete(id); }
  }
  async function reloadBrowser(id: string) {
    const tab = browserTabs[id]; if (!tab || !tab.url || !nativeRuntime || !bridge.available) return;
    // A restored tab has no native document yet; its reload action is the
    // explicit user consent to load the remembered address for the first time.
    if (tab.unloaded) { await navigateBrowser(id, tab.url); return; }
    if (!await ensureNativeBrowser(id)) return;
    try { applyBrowserState(await bridge.browserReload(id)); }
    catch (reason) { error = `Could not reload browser tab: ${text(reason)}`; }
  }
  async function browserBack(id: string) {
    if (!browserTabs[id] || !nativeRuntime || !bridge.available) return;
    try { applyBrowserState(await bridge.browserBack(id)); } catch (reason) { error = `Could not go back: ${text(reason)}`; }
  }
  async function browserForward(id: string) {
    if (!browserTabs[id] || !nativeRuntime || !bridge.available) return;
    try { applyBrowserState(await bridge.browserForward(id)); } catch (reason) { error = `Could not go forward: ${text(reason)}`; }
  }
  async function unloadBrowser(id: string) {
    const tab = browserTabs[id]; if (!tab || tab.unloaded || !nativeRuntime || !bridge.available) return;
    browserEpoch.set(id, (browserEpoch.get(id) ?? 0) + 1);
    browserLayoutRevision.set(id, (browserLayoutRevision.get(id) ?? 0) + 1);
    try { await browserLayoutRuntime.tail.catch(() => {}); await bridge.browserClose(id); liveBrowserTabs.delete(id); if (browserTabs[id]) browserTabs[id] = { ...browserTabs[id], unloaded: true }; delete browserBounds[id]; delete browserHistory[id]; browserLayoutRevision.delete(id); browserAppliedLayouts.delete(id); browserRequestedUrls.delete(id); }
    catch (reason) { error = `Could not unload browser tab: ${text(reason)}`; }
  }
  function retireNativeBrowser(id: string): Promise<void> {
    const existing = browserCloseTasks.get(id); if (existing) return existing;
    browserClosings.add(id);
    browserEpoch.set(id, (browserEpoch.get(id) ?? 0) + 1);
    browserLayoutRevision.set(id, (browserLayoutRevision.get(id) ?? 0) + 1);
    const closing = (async () => {
      // A pending open observes the changed epoch and retires itself. The
      // idempotent final close catches any child that survived that path.
      await browserOpenings.get(id);
      if (nativeRuntime && bridge.available) await bridge.browserClose(id);
      liveBrowserTabs.delete(id);
      if (browserTabs[id]) browserTabs[id] = { ...browserTabs[id], unloaded: true };
      delete browserBounds[id]; delete browserHistory[id]; browserRequestedUrls.delete(id);
      browserLayoutRevision.delete(id); browserAppliedLayouts.delete(id); browserEpoch.delete(id);
    })();
    browserCloseTasks.set(id, closing);
    void closing.finally(() => { if (browserCloseTasks.get(id) === closing) browserCloseTasks.delete(id); browserClosings.delete(id); }).catch(() => {});
    return closing;
  }
  async function closeBrowserTab(id: string, collapse = true) {
    if (!browserTabs[id] || browserClosings.has(id)) return;
    // Keep the tab and its close controls until the native child has actually
    // accepted cleanup. In-flight opens see the changed epoch and retire their
    // child; a final idempotent close also catches a failed retirement.
    try {
      // Do not wait behind a stalled resize invoke. Native close hides the
      // child first, and invalidated layout revisions prevent new writes.
      await retireNativeBrowser(id);
      delete browserTabs[id]; delete browserBounds[id]; delete browserHistory[id]; browserRequestedUrls.delete(id); openBrowserIds = openBrowserIds.filter(item => item !== id); forgetTab({ kind: 'browser', id });
      browserLayoutRevision.delete(id); browserAppliedLayouts.delete(id); browserEpoch.delete(id);
      if (selectedBrowserId === id) { selectedBrowserId = null; openOverview(); }
      if (collapse) collapseTablessPane();
    } catch (reason) {
      error = `Could not close browser tab: ${text(reason)}. Its controls remain available to retry.`;
    }
  }
  function closeEmptyTab(id: string, collapse = true) {
    delete documents[id]; delete documentContents[id]; delete documentErrors[id];
    openEmptyIds = openEmptyIds.filter(item => item !== id); forgetTab({ kind: 'empty', id });
    if (selectedEmptyId === id) { selectedEmptyId = null; openOverview(); }
    if (collapse) collapseTablessPane();
  }
  export function openTaskComposer(parentId: string | null = null, agentId: string | null = null, projectId?: string | null) {
    saveCurrentDraft();
    // Cmd/Ctrl+T opens an empty tab first. If the user chooses “New chat”
    // from that tab, turn the existing tab into the draft instead of opening
    // a second tab beside it.
    const reusableEmptyId = pane === 'empty' && selectedEmptyId ? selectedEmptyId : null;
    if (reusableEmptyId) {
      delete documents[reusableEmptyId];
      delete documentContents[reusableEmptyId];
      delete documentErrors[reusableEmptyId];
      openEmptyIds = openEmptyIds.filter(item => item !== reusableEmptyId);
      selectedEmptyId = null;
      forgetTab({ kind: 'empty', id: reusableEmptyId });
    }
    const id = localUuid();
    const scopedProject = activeWorkspaceKey.startsWith('project:') ? activeWorkspaceKey.slice(8) === 'unassigned' ? '' : activeWorkspaceKey.slice(8) : '';
    const scopedAgent = activeWorkspaceKey.startsWith('agent:') ? activeWorkspaceKey.slice(6) : '';
    const project = projectId === undefined ? (parentId ? snapshot?.tasks.find(task=>task.id===parentId)?.projectId ?? '' : focusedProjectId ?? selectedTask?.projectId ?? scopedProject) : projectId ?? '';
    const agent = agentId ?? (parentId ? selectedTask?.agentId ?? defaultAgent?.id ?? '' : (scopedAgent || focusedAgent?.id || defaultAgent?.id || ''));
    taskDrafts[id] = { id, text: '', title: '', agentId: agent, projectId: project, parentId, nativeSessionId: '', cwd: suggestedTaskCwd(agent, project) };
    openDraftIds = [...openDraftIds, id]; currentDraftId = id; selectedTaskId = null; selectedEmptyId = null; selectedChannelId = null; pane = 'task';
    rememberTab({kind:'draft',id});
    composer = ''; taskTitle = ''; taskAgentId = agent; taskProjectId = project; taskParentId = parentId; taskNativeSessionId = ''; taskCwd = suggestedTaskCwd(agent, project); scrollRevision += 1;
  }
  function openTaskDraft(draft: TaskDraft) {
    saveCurrentDraft();
    if (!openDraftIds.includes(draft.id)) openDraftIds = [...openDraftIds, draft.id];
    rememberTab({kind:'draft',id:draft.id});
    currentDraftId = draft.id; selectedTaskId = null; selectedEmptyId = null; selectedChannelId = null; pane = 'task';
    composer = draft.text; taskTitle = draft.title; taskAgentId = draft.agentId; taskProjectId = draft.projectId; taskParentId = draft.parentId; taskNativeSessionId = draft.nativeSessionId; taskCwd = draft.cwd ?? ''; scrollRevision += 1;
  }
  async function moveDraftToWorkspace(payload: TabPayload) {
    if (!payload.draft) return;
    const scope = workspaceForTask(payload.draft, activeWorkspaceKey);
    if (!await switchWorkspace(scope)) return;
    const target = activePaneId === 'main' ? { receiveTab } : paneRefs[activePaneId];
    target?.receiveTab(payload);
  }
  async function routeChangedDraft() {
    await tick();
    if (hasPending()) return;
    saveCurrentDraft();
    const draft = currentDraftId ? taskDrafts[currentDraftId] : null;
    if (!draft || taskBelongsToWorkspace(draft, activeWorkspaceKey)) return;
    const key = `draft:${draft.id}`;
    await workspaceNavigation.draft({ tab: { kind: 'draft', id: draft.id, sourcePaneId: paneId }, draft: { ...draft }, text: composer, attachments: queuedAttachments[key], attachmentContext: attachmentContexts[key] });
  }
  function closeTaskDraft(id: string, collapse = true) { saveCurrentDraft(); openDraftIds = openDraftIds.filter(item => item !== id); forgetTab({kind:'draft',id}); if (currentDraftId === id) { currentDraftId = null; const next = openDrafts.at(-1); if (next) openTaskDraft(next); else openOverview(); } if (collapse) collapseTablessPane(); }
  export function openSettings(category?:string) {
    if(category)settingsCategory=category;
    saveCurrentDraft(); settingsOpen=true; rememberTab({kind:'settings',id:'settings'}); pane='settings';
    selectedTaskId=null;selectedEmptyId=null;selectedChannelId=null;selectedTerminalId=null;currentDraftId=null;
    focusedAgentId=null;focusedProjectId=null;composer='';modal=null;palette=null;
  }
  function routeSettings(category?:string) {
    mobileMain = true;
    if(embedded){onSettingsSelect?.(category);return;}
    const owner=paneIds(layout).find(id=>(id==='main'?allTabs():paneRefs[id]?.allTabs()??[]).some(tab=>tab.kind==='settings')) ?? activePaneId;
    activePaneId=owner;
    if(owner==='main')openSettings(category);else paneRefs[owner]?.openSettings(category);
    focusRoutedPane();
  }
  function closeSettings(collapse = true) {
    settingsOpen=false;forgetTab({kind:'settings',id:'settings'});if(pane!=='settings'){if (collapse) collapseTablessPane();return;}
    const task=openTasks.at(-1), draft=openDrafts.at(-1);
    const channel=availableChannels.find(item=>item.id===openChannelIds.at(-1));
    const terminal=openTerminalIds.at(-1), browser=openBrowserIds.at(-1);
    if(task)openTask(task);else if(draft)openTaskDraft(draft);else if(channel)openChannel(channel);
    else if(terminal)openTerminalTab(terminal);else if(browser)openBrowser(browser);else openOverview();
    if (collapse) collapseTablessPane();
  }
  async function savePreference(patch:Partial<Settings>) {
    error='';
    try {
      const next=await saveSettingsPatch(patch);
      applySnapshot(next,++snapshotIssued);
    } catch(reason) {
      error=`Could not save settings: ${text(reason)}`;
      throw reason;
    }
  }
  export function closeActiveTab() {
    if(pane==='overview'){closeOverview();return;}
    if(pane==='empty'){if(selectedEmptyId)closeEmptyTab(selectedEmptyId);else closeOverview();return;}
    if(pane==='settings'){closeSettings();return;}
    if(pane==='browser' && selectedBrowserId){ void closeBrowserTab(selectedBrowserId); return; }
    if(pane==='ideas' && selectedIdeaProjectId){ closeProjectIdeas(selectedIdeaProjectId); return; }
    if(pane==='git' && selectedGitTaskId){ closeGitReview(selectedGitTaskId); return; }
    if (pane === 'terminal' && selectedTerminalId) { void closeTerminalTab(selectedTerminalId); return; }
    if (pane === 'task' && currentDraftId) { closeTaskDraft(currentDraftId); return; }
    if (pane === 'task' && selectedTaskId) { closeTaskTab(selectedTaskId); return; }
    if (pane === 'channel' && selectedChannelId) {
      saveCurrentDraft();
      openChannelIds = openChannelIds.filter(id => id !== selectedChannelId);
      forgetTab({kind:'channel',id:selectedChannelId});
      openOverview();
      collapseTablessPane();
    }
  }

  function openVimCommand() {
    vimCompletionSeed='';vimCompletionValue='';vimCompletionIndex=-1;
    vimArmed = false; vimCommandOpen = true; vimCommandError = ''; vimHelpOpen = false; vimCommandText = '';
    void tick().then(() => vimCommandInput?.focus());
  }
  function closeVimCommand() { vimCommandOpen = false; vimCommandError = ''; vimHelpOpen = false; }
  export function selectRelativeTab(direction: 1 | -1): boolean {
    const tabs = orderedTabs();
    const current = currentVimTab();
    if (!current) return false;
    const index = tabs.findIndex(tab => tab.kind === current.kind && tab.id === current.id);
    const target = index + direction;
    if (index < 0 || target < 0 || target >= tabs.length) return false;
    return selectVimTab({ kind: 'index', index: target + 1 });
  }
  const mobileEdgeSwipeWidth = 24;
  const mobileEdgeSwipeDistance = 56;
  let mobileEdgeSwipeOrigin: { edge: 'left' | 'right'; x: number; y: number; at: number } | null = null;
  let mobileTabSwipeOrigin: { x: number; y: number; at: number } | null = null;
  let mobileTabSwipeMotionKey = $state(0);
  let mobileTabSwipeMotionX = $state(0);
  const canRevealMobileDetails = $derived(compactDetail && ((pane === 'task' && !!selectedTask) || (pane === 'channel' && !!activeChannel)));
  function handleMobileEdgeSwipeStart(event: TouchEvent): void {
    mobileEdgeSwipeOrigin = null;
    if (embedded || !mobileSidebar || !mobileMain || modal || palette || event.touches.length !== 1) return;
    const touch = event.touches[0];
    const edge = touch.clientX <= mobileEdgeSwipeWidth ? 'left'
      : touch.clientX >= window.innerWidth - mobileEdgeSwipeWidth ? 'right' : null;
    if (edge) mobileEdgeSwipeOrigin = { edge, x: touch.clientX, y: touch.clientY, at: Date.now() };
  }
  function handleMobileEdgeSwipeEnd(event: TouchEvent): void {
    const start = mobileEdgeSwipeOrigin;
    mobileEdgeSwipeOrigin = null;
    if (!start || !mobileSidebar || !mobileMain || event.changedTouches.length !== 1) return;
    const touch = event.changedTouches[0];
    const deltaX = touch.clientX - start.x;
    const deltaY = touch.clientY - start.y;
    if (Date.now() - start.at > 900 || Math.abs(deltaX) < mobileEdgeSwipeDistance || Math.abs(deltaX) < Math.abs(deltaY) * 1.35) return;
    if (start.edge === 'left' && deltaX > 0) {
      tabPickerOpen = false;
      showDetail = false;
      backToChats();
    } else if (start.edge === 'right' && deltaX < 0 && canRevealMobileDetails) {
      tabPickerOpen = false;
      showDetail = true;
    }
  }
  function handleMobileEdgeSwipeCancel(): void { mobileEdgeSwipeOrigin = null; }
  function blocksMobileTabSwipe(target: EventTarget | null): boolean {
    if (!(target instanceof Element)) return true;
    if (target.closest('button, a, input, textarea, select, [contenteditable="true"], [role="button"], iframe, video, audio, .tab-picker, .composer, [data-no-tab-swipe]')) return true;
    for (let element: Element | null = target; element && !element.matches('.workspace'); element = element.parentElement) {
      const style = getComputedStyle(element);
      if ((style.overflowX === 'auto' || style.overflowX === 'scroll') && element.scrollWidth > element.clientWidth + 2) return true;
    }
    return false;
  }
  function handleMobileTabSwipeStart(event: TouchEvent): void {
    mobileTabSwipeOrigin = null;
    if (!mobileSidebar || !mobileMain || event.touches.length !== 1 || blocksMobileTabSwipe(event.target)) return;
    const touch = event.touches[0];
    if (touch.clientX <= mobileEdgeSwipeWidth || touch.clientX >= window.innerWidth - mobileEdgeSwipeWidth) return;
    mobileTabSwipeOrigin = { x: touch.clientX, y: touch.clientY, at: Date.now() };
  }
  function handleMobileTabSwipeEnd(event: TouchEvent): void {
    const start = mobileTabSwipeOrigin;
    mobileTabSwipeOrigin = null;
    if (!start || !mobileSidebar || !mobileMain || event.changedTouches.length !== 1) return;
    const touch = event.changedTouches[0];
    const deltaX = touch.clientX - start.x;
    const deltaY = touch.clientY - start.y;
    if (Date.now() - start.at > 1000 || Math.abs(deltaX) < 64 || Math.abs(deltaX) < Math.abs(deltaY) * 1.35) return;
    const tabDirection = deltaX < 0 ? 1 : -1;
    if (selectRelativeTab(tabDirection)) {
      // The next tab enters from the edge being revealed by the finger.
      mobileTabSwipeMotionX = tabDirection > 0 ? 26 : -26;
      mobileTabSwipeMotionKey += 1;
    }
  }
  function handleMobileTabSwipeCancel(): void { mobileTabSwipeOrigin = null; }
  export function currentVimTab(): TabKey | null {
    if (pane === 'task') return currentDraftId ? {kind:'draft',id:currentDraftId} : selectedTaskId ? {kind:'task',id:selectedTaskId} : null;
    if (pane === 'channel' && selectedChannelId) return {kind:'channel',id:selectedChannelId};
    if (pane === 'terminal' && selectedTerminalId) return {kind:'terminal',id:selectedTerminalId};
    if (pane === 'browser' && selectedBrowserId) return {kind:'browser',id:selectedBrowserId};
    if (pane === 'ideas' && selectedIdeaProjectId) return {kind:'ideas',id:selectedIdeaProjectId};
    if (pane === 'git' && selectedGitTaskId) return {kind:'git',id:selectedGitTaskId};
    if (pane === 'empty' && selectedEmptyId) return {kind:'empty',id:selectedEmptyId};
    return pane === 'settings' ? {kind:'settings',id:'settings'} : null;
  }
  function selectVimTab(target: VimTabTarget): boolean {
    const tabs=orderedTabs(); if(!tabs.length)return false;
    const current=currentVimTab(), index=current?tabs.findIndex(tab=>tab.kind===current.kind&&tab.id===current.id):-1;
    const targetIndex=target.kind==='last'?tabs.length-1:target.kind==='index'?target.index-1:((index+target.offset)%tabs.length+tabs.length)%tabs.length;
    const tab=tabs[targetIndex]; if(!tab)return false;
    if(tab.kind==='task'){const item=snapshot?.tasks.find(item=>item.id===tab.id);if(item)openTask(item);}
    else if(tab.kind==='draft'){const item=taskDrafts[tab.id];if(item)openTaskDraft(item);}
    else if(tab.kind==='channel'){const item=availableChannels.find(item=>item.id===tab.id);if(item)openChannel(item);}
    else if(tab.kind==='ideas'){const project=snapshot?.projects.find(item=>item.id===tab.id);if(project)openProjectIdeas(project);}
    else if(tab.kind==='terminal')openTerminalTab(tab.id); else if(tab.kind==='browser')openBrowser(tab.id); else if(tab.kind==='git'){const task=snapshot?.tasks.find(item=>item.id===tab.id);if(task)openGitReview(task);} else if(tab.kind==='empty'){selectedEmptyId=tab.id;pane='empty';} else openSettings();
    focusSelectedTabInput();
    return true;
  }
  async function executeWorkspaceVim(command: VimCommand) {
    if (embedded) { await onVimWorkspace?.(paneId,command); return; }
    const ids=paneIds(layout), current=activePaneId;
    if(command.kind==='focus-pane') {
      const target=command.target;
      if(typeof target==='object'&&'direction'in target)focusAdjacentPane(target.direction);
      else if(target==='first')focusSidebar();
      else {
        const columns=['sidebar',...ids];
        const selected=sidebarSelected?'sidebar':current;
        const index=target==='last'?columns.length-1
          :target==='next'?(columns.indexOf(selected)+1)%columns.length
          :target==='previous'?(columns.indexOf(selected)-1+columns.length)%columns.length
          :target.index;
        const id=columns[index];
        if(id==='sidebar')focusSidebar();
        else if(id){const pane=document.querySelector<HTMLElement>(`.pane-leaf[data-pane-id="${CSS.escape(id)}"]`);if(pane)focusPaneElement(pane);}
      }
      return;
    }
    if (sidebarSelected && command.kind !== 'equalize-panes') { notice='Select a content pane first.'; return; }
    if(command.kind==='only-pane') {
      const kept=current==='main'?captureState():paneRefs[current]?.captureState();
      await setLayout('single'); activePaneId='main';
      if(kept){
        if(kept.pane==='task'&&kept.currentDraftId&&taskDrafts[kept.currentDraftId])openTaskDraft(taskDrafts[kept.currentDraftId]);
        else if(kept.pane==='task'){const task=snapshot?.tasks.find(t=>t.id===kept.selectedTaskId);if(task)openTask(task);}
        else if(kept.pane==='channel'){const channel=availableChannels.find(c=>c.id===kept.selectedChannelId);if(channel)openChannel(channel);}
        else if(kept.pane==='terminal'&&kept.selectedTerminalId)openTerminalTab(kept.selectedTerminalId);
        else if(kept.pane==='settings')openSettings(kept.settingsCategory);
        else openOverview();
      }
      return;
    }
    if(command.kind==='close-pane') { const id=command.target?ids[command.target-1]:current; if(id&&ids.length>1) { const destination=ids.find(item=>item!==id)!; const tabs=id==='main'?allTabs():paneRefs[id]?.allTabs()??[]; for(const tab of tabs)await dropTab(destination,'center',tab); await removeEmptyPane(id); } return; }
    if(command.kind==='equalize-panes') { balanceWorkspacePanes();return; }
    if(command.kind==='split') { const previous=activePaneId;await splitPaneForVim(current,command.axis);if(command.size&&activePaneId!==previous)await executeWorkspaceVim({kind:'resize-pane',axis:command.axis,size:command.size});return; }
    const restoreLayout=async(next:PaneLayout)=>{const states:Record<string,PaneState>={main:captureState(),...captureChildren()};persistWorkspace();workspaceTransition=true;try{layout=next;await tick();for(const id of paneIds(next))if(id==='main')restoreState(states.main);else if(states[id])paneRefs[id]?.restoreState(states[id]);}finally{workspaceTransition=false;persistWorkspace();}};
    const exchangeContents = async (sources: string[]) => {
      const states: Record<string, PaneState> = {main: captureState(), ...captureChildren()};
      workspaceTransition = true;
      try {
        for (const [index, id] of ids.entries()) {
          const state = states[sources[index]];
          if (id === 'main') restoreState(state);
          else paneRefs[id]?.restoreState(state);
        }
        activePaneId = ids[sources.indexOf(current)];
        await tick();
      } finally { workspaceTransition = false; persistWorkspace(); }
    };
    if(command.kind==='rotate-panes') {
      await exchangeContents(command.direction===1?[ids.at(-1)!,...ids.slice(0,-1)]:[...ids.slice(1),ids[0]]);return;
    }
    if(command.kind==='exchange-pane') {
      const target=command.target?ids[command.target-1]:ids[(ids.indexOf(current)+1)%ids.length];
      if(!target)throw new Error('That pane number is not open.');
      await exchangeContents(ids.map(id=>id===current?target:id===target?current:id));return;
    }
    if(command.kind==='move-pane') {
      if(ids.length<2)return;
      const prune=(node:PaneLayout):PaneLayout|null=>{if(!('axis'in node))return node.id===current?null:node;const first=prune(node.first),second=prune(node.second);return first&&second?{...node,first,second}:first??second;};
      const rest=prune(layout)!;const leading=command.edge==='left'||command.edge==='top';
      await restoreLayout({id:localUuid(),axis:command.edge==='left'||command.edge==='right'?'horizontal':'vertical',ratio:.5,first:leading?{id:current}:rest,second:leading?rest:{id:current}});return;
    }
    if(command.kind==='resize-pane') {
      let nearest:{node:Extract<PaneLayout,{axis:string}>;first:boolean}|undefined;
      const search=(node:PaneLayout)=>{if(!('axis'in node))return;const first=paneIds(node.first).includes(current),second=paneIds(node.second).includes(current);if(!first&&!second)return;if(node.axis===command.axis)nearest={node,first};search(first?node.first:node.second);};search(layout);
      if(!nearest)return;
      const match=nearest as {node:Extract<PaneLayout,{axis:string}>;first:boolean};
      const box=document.querySelector<HTMLElement>(`.pane-split[data-split-id="${CSS.escape(match.node.id)}"]`)?.getBoundingClientRect();
      if(!box)return;
      const extent=Math.max(1,(command.axis==='horizontal'?box.width:box.height)-1);
      const font=parseFloat(getComputedStyle(document.documentElement).fontSize)||16;
      const unit=command.axis==='horizontal'?font*.6:font*1.5;
      const currentFraction=match.first?match.node.ratio:1-match.node.ratio;
      const requested=command.maximize ? .85:command.size!==undefined?command.size*unit/extent:currentFraction+(command.delta??0)*unit/extent;
      const fraction=Math.max(.15,Math.min(.85,requested));
      resizeSplit(match.node.id,match.first?fraction:1-fraction);persistWorkspace();return;
    }
  }

  async function executeVimCommand(command: VimCommand) {
    if (sidebarSelected && !['help','focus-pane','equalize-panes'].includes(command.kind)) {
      vimCommandError='Select a content pane first.'; return;
    }
    if (command.kind === 'help') { vimCommandError = ''; vimHelpOpen = true; return; }
    if (command.kind === 'tabnew') {
      const tabs=orderedTabs(),current=currentVimTab(),currentIndex=current?tabs.findIndex(t=>t.kind===current.kind&&t.id===current.id):-1;
      let before:TabKey|undefined;
      if(command.after){const target=command.after;const at=target.kind==='last'?tabs.length-1:target.kind==='index'?target.index-1:currentIndex+target.offset;if(at<0||at>=tabs.length){vimCommandError='That tab target does not exist.';return;}before=tabs[at+1];}
      openTaskComposer();if(currentDraftId&&command.after)reorderTab({sourcePaneId:paneId,kind:'draft',id:currentDraftId},before);
    }
    else if (command.kind === 'tabselect') selectVimTab(command.target);
    else if (command.kind === 'tabclose') { if(command.target&&!selectVimTab(command.target)){vimCommandError='That tab target does not exist.';return;} closeActiveTab(); }
    else if (command.kind === 'tabonly') {
      if(command.target&&!selectVimTab(command.target)){vimCommandError='That tab target does not exist.';return;}
      if(hasPending()){vimCommandError='Wait for the current action before closing tabs.';return;}
      const keep=currentVimTab();
      for(const tab of [...orderedTabs()]){
        if(keep&&tab.kind===keep.kind&&tab.id===keep.id)continue;
        if(tab.kind==='terminal')await closeTerminalTab(tab.id);
        else if(tab.kind==='task')closeTaskTab(tab.id);
        else if(tab.kind==='draft')closeTaskDraft(tab.id);
        else if(tab.kind==='channel'){openChannelIds=openChannelIds.filter(id=>id!==tab.id);forgetTab(tab);}
        else if(tab.kind==='ideas')closeProjectIdeas(tab.id);
        else if(tab.kind==='empty')closeEmptyTab(tab.id);
        else closeSettings();
      }
      if(keep)overviewOpen=false;
    }
    else if (command.kind === 'tabmove') { const current=currentVimTab(); if(current){const ordered=orderedTabs(), currentIndex=ordered.findIndex(tab=>tab.kind===current.kind&&tab.id===current.id),tabs=ordered.filter(tab=>tab.kind!==current.kind||tab.id!==current.id);let before:TabKey|undefined; if(command.target==='first')before=tabs[0]; else if(command.target==='last')before=undefined; else if(command.target.kind==='after')before=tabs[command.target.index]; else {const index=Math.max(0,Math.min(tabs.length,currentIndex+command.target.offset));before=tabs[index];} reorderTab({sourcePaneId:paneId,...current},before); } }
    else if (command.kind === 'terminal') await newTerminal();
    else if (command.kind === 'split' || command.kind === 'close-pane' || command.kind === 'only-pane' || command.kind === 'focus-pane' || command.kind === 'resize-pane' || command.kind === 'equalize-panes' || command.kind === 'rotate-panes' || command.kind === 'exchange-pane' || command.kind === 'move-pane') { await executeWorkspaceVim(command); }
    closeVimCommand();
  }
  function submitVimCommand() {
    const result = parseVimCommand(vimCommandText);
    if ('error' in result) { vimCommandError = result.error; return; }
    void executeVimCommand(result.command).catch(reason=>{vimCommandError=text(reason);});
  }
  function handleVimCommandKeydown(event: KeyboardEvent) {
    if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); closeVimCommand(); }
    else if (event.key === 'Tab') {
      event.preventDefault();event.stopPropagation();
      if(vimCommandText!==vimCompletionValue){vimCompletionSeed=vimCommandText;vimCompletionIndex=-1;}
      const choices=completeVimCommand(vimCompletionSeed);
      if(choices.length){vimCompletionIndex=(vimCompletionIndex<0?(event.shiftKey?choices.length-1:0):(vimCompletionIndex+(event.shiftKey?-1:1)+choices.length)%choices.length);vimCommandText=choices[vimCompletionIndex].value;vimCompletionValue=vimCommandText;}
    }
    else if (event.key === 'Enter' && !event.isComposing) { event.preventDefault(); submitVimCommand(); }
  }

  function isSendKey(event: KeyboardEvent) {
    return event.key === "Enter" && !event.isComposing && !event.shiftKey && !event.altKey &&
      (snapshot?.settings.sendWithEnter || event.metaKey || event.ctrlKey);
  }
  function beginHandoff() {
    if (!selectedTask || selectedTask.status === 'running') return;
    handoffAgentId = visibleAgents.find(agent => agent.id !== selectedTask!.agentId)?.id ?? '';
    handoffNote = '';
    modal = 'handoff';
  }
  async function handoffSelectedTask() {
    if (!selectedTask || !handoffAgentId || busy) return;
    busy = true; error = '';
    try {
      const target = await bridge.handoffTask({ sourceTaskId: selectedTask.id, agentId: handoffAgentId, note: handoffNote.trim() || null });
      const fresh = await bridge.getSnapshot();
      applySnapshot(fresh, ++snapshotIssued);
      modal = null;
      const created = fresh.tasks.find(task => task.id === target.id) ?? target;
      openTask(created);
      notice = `Handed off to ${fresh.agents.find(agent => agent.id === handoffAgentId)?.name ?? 'the selected harness'}.`;
    } catch (reason) {
      error = `Could not hand off this chat: ${text(reason)}`;
    } finally { busy = false; }
  }
  function visibleMessageText(message: Message) {
    return message.role === 'user' && !message.externalMcpSenderName ? operatorMessageText(message.text) : message.text;
  }
  async function copyMessage(message: Message) {
    try {
      await navigator.clipboard.writeText(visibleMessageText(message));
      notice = 'Message text copied.';
    } catch (reason) {
      error = `Could not copy this message: ${text(reason)}`;
    }
  }
  async function replyWithMessage(message: Message) {
    if (!selectedTask) return;
    const sourceTaskId = selectedTask.id;
    const author = senderName(message) ?? (message.role === 'user' ? 'You' : selectedAgent?.name ?? 'Agent');
    const safeAuthor = author.replace(/[^a-zA-Z0-9 _-]/g, '').trim().slice(0, 48) || 'message';
    await attachFiles([new File([visibleMessageText(message)], `Reply to ${safeAuthor}.md`, { type: 'text/markdown' })]);
    if (selectedTask?.id !== sourceTaskId) return;
    if (!error) {
      notice = `Attached ${author}'s message for your reply.`;
      void tick().then(() => composerDialog?.querySelector<HTMLElement>(composerExpanded ? '[contenteditable="true"]' : 'textarea')?.focus());
    }
  }
  function beginFork(message: Message) {
    if (!selectedTask) return;
    forkSourceTaskId = selectedTask.id;
    forkMessageId = message.id;
    forkAgentId = visibleAgents.some(agent => agent.id === selectedTask.agentId) ? selectedTask.agentId : (visibleAgents[0]?.id ?? '');
    forkModelSettings = forkAgentId === selectedTask.agentId ? (selectedTask.modelSettings ?? (selectedTask.model ? { model: selectedTask.model, reasoningEffort: null, fastMode: null } : null)) : null;
    forkError = '';
    void loadForkCatalog(forkAgentId);
    modal = 'fork';
  }
  async function loadForkCatalog(agentId: string) {
    const revision = ++forkCatalogRevision;
    forkCatalog = null; forkCatalogError = ''; forkCatalogLoading = true;
    const agent = visibleAgents.find(item => item.id === agentId);
    try {
      const catalog = await bridge.getModelCatalog({ agentId, projectId: forkSourceTask?.projectId ?? null, codexHome: agent?.provider === 'codex' ? agent.codexHome ?? null : null });
      if (revision === forkCatalogRevision && agentId === forkAgentId) forkCatalog = catalog;
    } catch (reason) {
      if (revision === forkCatalogRevision) forkCatalogError = `Could not load models: ${text(reason)}`;
    } finally {
      if (revision === forkCatalogRevision) forkCatalogLoading = false;
    }
  }
  function changeForkAgent(agentId: string) {
    forkAgentId = agentId;
    const source = forkSourceTask;
    forkModelSettings = source && agentId === source.agentId ? (source.modelSettings ?? (source.model ? { model: source.model, reasoningEffort: null, fastMode: null } : null)) : null;
    void loadForkCatalog(agentId);
  }
  function changeForkModel(modelId: string) {
    const model = forkCatalog?.models.find(item => item.id === modelId);
    forkModelSettings = modelId ? { model: modelId, reasoningEffort: model?.defaultEffort ?? null, fastMode: null } : null;
  }
  async function forkSelectedMessage() {
    if (!forkSourceTaskId || !forkMessageId || !forkAgentId || busy) return;
    busy = true; forkError = '';
    try {
      const target = await bridge.forkTask({ sourceTaskId: forkSourceTaskId, throughMessageId: forkMessageId, agentId: forkAgentId, modelSettings: forkModelSettings });
      const fresh = await bridge.getSnapshot();
      applySnapshot(fresh, ++snapshotIssued);
      modal = null;
      openTask(fresh.tasks.find(task => task.id === target.id) ?? target);
      notice = 'Fork opened. The new agent will receive copied conversation text when you send a message.';
    } catch (reason) {
      forkError = `Could not fork this chat: ${text(reason)}`;
    } finally { busy = false; }
  }
  function reportUnavailableConnection() {
    if (!isOwnerRelayReconnecting()) return false;
    error = new OwnerRelayDisconnectedError().message;
    return true;
  }
  async function send() {
    if (reportUnavailableConnection()) return;
    if (!watchingTask && handleSlashSubmit()) return;
    if (currentDraftId) { await createTask(); return; }
    if (!selectedTask || !canSend || (watchingTask && pendingApprovalRequests.some(request => request.input))) return;
    const taskId = selectedTask.id;
    if (composerPending[`task:${taskId}`]) return;
    const sentDraft = composer;
    const key = `task:${taskId}`, attachmentIds=currentAttachments.map(item=>item.id);
    const sentText = operatorPrompt(taskId, watchingTask ? sentDraft : promptText(sentDraft));
    const deliveryMode = watchingTask ? 'steer' as const : undefined;
    if (watchingTask && snapshot) watchExchanges[taskId] = captureWatchInterjection(snapshot, taskId, sentText);
    startOptimisticSend({ kind: 'task', targetId: taskId, text: sentText, displayText: sentDraft, deliveryMode, attachments: [...currentAttachments], baselineIds: new Set(messages.map(message => message.id)), baselineQueuedIds: new Set((snapshot?.queuedMessages ?? []).filter(message => message.taskId === taskId).map(message => message.id)) }, () => bridge.sendMessage(taskId, sentText, attachmentIds, deliveryMode));
    // Capture and clear synchronously: typing a follow-up must never mutate the
    // request currently in flight.
    clearSentDraft(key, sentDraft); clearAttachments(key, attachmentIds);
  }
  function beginOptimisticMessage(input: Omit<OptimisticMessage, 'id' | 'createdAt' | 'status'>) {
    const message: OptimisticMessage = { ...input, id: `optimistic:${localUuid()}`, createdAt: Date.now(), status: 'sending' };
    optimisticMessages = [...optimisticMessages, message];
    scrollRevision += 1;
    return message;
  }
  function updateOptimisticMessage(id: string, patch: Partial<OptimisticMessage>) {
    optimisticMessages = optimisticMessages.map(message => message.id === id ? { ...message, ...patch } : message);
  }
  async function refreshForOptimisticRetry(message: OptimisticMessage) {
    try {
      const ticket = ++snapshotIssued;
      const fresh = await bridge.getSnapshot();
      // Reconcile with this exact fresh response even if a later event already
      // owns the visual snapshot ticket.
      reconcileOptimisticMessages(fresh);
      applySnapshot(fresh, ticket);
      return !optimisticMessages.some(item => item.id === message.id);
    } catch (reason) {
      updateOptimisticMessage(message.id, { status: 'not-confirmed', error: `Could not refresh before retrying: ${text(reason)}` });
      return true;
    }
  }
  function startOptimisticSend(input: Omit<OptimisticMessage, 'id' | 'createdAt' | 'status'>, action: () => Promise<Snapshot | { accepted: true }>, existing?: OptimisticMessage) {
    const message = existing ?? beginOptimisticMessage(input);
    updateOptimisticMessage(message.id, { status: 'sending', error: undefined });
    setComposerPending(`${message.kind}:${message.targetId}`, true);
    void action().then(result => {
      if (isSnapshot(result)) applySnapshot(result, ++snapshotIssued);
      if (optimisticMessages.some(item => item.id === message.id)) updateOptimisticMessage(message.id, { status: 'sent' });
    }).catch(reason => {
      // The transport may have failed after the backend accepted the command.
      // Do not claim it was not sent and never automatically submit again.
      updateOptimisticMessage(message.id, { status: 'not-confirmed', error: text(reason) });
    }).finally(() => setComposerPending(`${message.kind}:${message.targetId}`, false));
  }
  async function retryOptimisticMessage(id: string) {
    const message = optimisticMessages.find(item => item.id === id);
    if (!message || message.status === 'sending') return;
    if (message.kind === 'draft') {
      updateOptimisticMessage(message.id, { error: 'No chat is confirmed yet. Review this draft, then send it again.' });
      return;
    }
    const targetKey = `${message.kind}:${message.targetId}`;
    if (composerPending[targetKey]) return;
    // Reserve this target before the snapshot read so concurrent retries and
    // ordinary sends cannot both submit while confirmation is being checked.
    setComposerPending(targetKey, true);
    let handedOffToSend = false;
    try {
      const confirmedOrUnknown = await refreshForOptimisticRetry(message);
      if (confirmedOrUnknown) return;
      if (message.kind === 'task') {
        startOptimisticSend(message, () => bridge.sendMessage(message.targetId, message.text, message.attachments.map(item => item.id), message.deliveryMode), message);
        handedOffToSend = true;
      } else if (message.kind === 'channel') {
        startOptimisticSend(message, () => bridge.sendChannelMessage(message.targetId, message.text, message.recipientIds ?? [], message.attachments.map(item => item.id)), message);
        handedOffToSend = true;
      }
    } finally {
      if (!handedOffToSend) setComposerPending(targetKey, false);
    }
  }
  function clearSentDraft(key: string, sentDraft: string) {
    if (currentDraftKey() === key) scrollRevision += 1;
    if (currentDraftKey() === key && composer === sentDraft) composer = "";
    if (drafts[key] === sentDraft) { delete drafts[key]; publishComposer(key, ''); }
  }
  function retainFailedTaskDraft(draftId: string, sentText: string) {
    if (currentDraftId !== draftId) return;
    if (!composer) composer = sentText;
    const draft = taskDrafts[draftId];
    if (draft && draft.text !== composer) taskDrafts[draftId] = { ...draft, text: composer };
  }
  async function browseTaskFolder() {
    if (!taskFormAgent || snapshot?.hosts.find(host => host.id === taskFormAgent.hostId)?.kind !== 'local') return;
    try {
      const folder = await bridge.chooseLocalFolder(taskCwd || inheritedTaskCwd);
      if (folder) taskCwd = folder;
    } catch (reason) { error = `Could not choose folder: ${text(reason)}`; }
  }
  async function createTask() {
    if (reportUnavailableConnection()) return;
    const draftId = currentDraftId;
    const draft = draftId ? taskDrafts[draftId] : null;
    if (!draftId || !draft || !canSend || !taskAgentId) { error = "Choose an agent and write a message."; return; }
    const draftKey = `draft:${draftId}`;
    if (composerPending[draftKey]) return;
    beginDraftComposerFocusTransfer(draftId);
    setComposerPending(draftKey, true);
    const textToSend = promptText(composer), attachmentIds=currentAttachments.map(item=>item.id), sentAttachments=[...currentAttachments];
    const captured = { text: composer, title: taskTitle, agentId: taskAgentId, projectId: taskProjectId, parentId: taskParentId, nativeSessionId: taskNativeSessionId, cwd: taskCwd, sandbox: draftSandbox };
    // Replacing an identical failed draft attempt avoids stacking duplicate
    // error bubbles when the user resends the restored prompt.
    optimisticMessages = optimisticMessages.filter(message => !(message.kind === 'draft' && message.targetId === draftId && message.status === 'not-confirmed' && message.text === textToSend));
    const optimistic = beginOptimisticMessage({ kind: 'draft', targetId: draftId, text: textToSend, displayText: captured.text, attachments: sentAttachments, baselineIds: new Set(), baselineQueuedIds: new Set() });
    // Move the submitted text into the pending item immediately. Anything the
    // user types after this point is a separate draft and must survive routing.
    if (currentDraftId === draftId && composer === captured.text) composer = '';
    let modelSettings = draftModelSettings;
    let routingNotice = '';
    let routePlan: JevRoutePlan | null = null;
    const routeAgent = taskFormAgent;
    const routeMode = !routeAgent?.jevRouting || routeAgent.jevRouting === 'inherit' ? snapshot?.settings.systemOneRouting ?? 'off' : routeAgent.jevRouting;
    // An explicit model selection is a user preference and always wins. System One
    // never changes the sandbox or approval path. System One's permission signal is
    // advisory and does not create a separate review step.
    if (!draft.createdTaskId && routeAgent && routeMode !== 'off' && !modelSettings) {
      error = ''; notice = '';
      try {
        routePlan = await bridge.planJevRoute(routeAgent.id, textToSend);
        const decision = routePlan.decision;
        const label = `${decision.model_tier.replace('_', ' ')} · ${decision.reasoning_level} reasoning`;
        const modelRouteConfidence = routePlan.autoRoutePolicy?.confidence ?? decision.confidence;
        const autoRouteEligible = routePlan.autoRoutePolicy?.eligible ?? decision.confidence >= 0.5;
        if (routeMode === 'safe_auto' && autoRouteEligible) {
          const tierModel = routeAgent.jevModelTiers?.[decision.model_tier]?.trim() || '';
          const mappedModel = tierModel || routeAgent.model;
          if (mappedModel) {
            const catalog = await bridge.getModelCatalog({agentId:routeAgent.id,projectId:captured.projectId||null,codexHome:routeAgent.provider==='codex'?routeAgent.codexHome??null:null});
            const wanted = mappedModel.trim().toLowerCase();
            const exact = catalog.models.find(model => model.id === mappedModel);
            const aliases = catalog.models.filter(model => {
              const unqualified = model.id.includes('/') ? model.id.slice(model.id.indexOf('/') + 1) : model.id;
              return model.id.toLowerCase() === wanted || model.name.toLowerCase() === wanted || unqualified.toLowerCase() === wanted;
            });
            const selected = exact ?? (aliases.length === 1 ? aliases[0] : null);
            if (selected) {
              const effort = routeAgent.provider === 'acp' || !selected.reasoningEfforts.some(option => option.id === decision.reasoning_level) ? null : decision.reasoning_level;
              modelSettings = { model: selected.id, reasoningEffort: effort, fastMode: null };
              const reasoningNotice = effort
                ? `${decision.reasoning_level} reasoning selected.`
                : routeAgent.provider === 'acp'
                  ? `${decision.reasoning_level} reasoning will be checked against this ACP session's advertised options.`
                  : `${decision.reasoning_level} reasoning is unavailable for this model; its default was kept.`;
              const modelNotice = tierModel
                ? selected.id === routeAgent.model
                  ? `System One recommends its ${decision.model_tier.replace('_', ' ')} tier (${Math.round(modelRouteConfidence * 100)}% route confidence). Its mapped model is already the default: ${selected.name}.`
                  : `System One selected ${selected.name} for its ${decision.model_tier.replace('_', ' ')} tier (${Math.round(modelRouteConfidence * 100)}% route confidence).`
                : `System One recommends its ${decision.model_tier.replace('_', ' ')} tier (${Math.round(modelRouteConfidence * 100)}% route confidence). No model is mapped to that tier, so the default ${selected.name} was kept.`;
              routingNotice = `${modelNotice} ${reasoningNotice}`;
            } else {
              routingNotice = `System One recommends ${label}, but its mapped model is not advertised by this harness. The harness default model was kept.${routeAgent.provider === 'acp' ? ' Its reasoning choice will be checked against the ACP session.' : ''}`;
            }
          } else {
            routingNotice = `System One recommends ${label}; this harness has no mapped model for that tier. ${routeAgent.provider === 'acp' ? 'Its reasoning choice will be checked against the ACP session.' : 'The harness default was kept.'}`;
          }
        } else {
          routingNotice = `System One recommends ${label} (${Math.round(modelRouteConfidence * 100)}% route confidence). The harness default model was kept.`;
        }
      } catch (reason) {
        error = `System One routing could not run: ${text(reason)}`;
        updateOptimisticMessage(optimistic.id, { status: 'not-confirmed', error: text(reason) });
        retainFailedTaskDraft(draftId, captured.text);
        finishDraftComposerFocusTransfer(draftId);
        setComposerPending(draftKey, false);
        return;
      }
    }
    const values = { modelSettings, sandbox:captured.sandbox, agentId: captured.agentId, title: captured.title.trim() || textToSend.slice(0, 72) || 'New chat', nativeSessionId: captured.nativeSessionId.trim() || null, parentTaskId: captured.parentId, channelId: null, projectId: captured.projectId || null, cwd: captured.projectId ? null : captured.cwd.trim() || null };
    const latestDraftText = currentDraftId === draftId
      ? composer
      : drafts[draftKey] ?? taskDrafts[draftId]?.text ?? captured.text;
    taskDrafts[draftId] = { ...draft, ...captured, text: latestDraftText, title: values.title };
    if (currentDraftId === draftId) taskTitle = values.title;
    let taskId = draft.createdTaskId;
    error = ''; notice = routingNotice;
    try {
      if (!taskId) {
        const task = await bridge.createTask(values);
        taskId = task.id;
        // LAN/native create_task returns the task before the next changed event.
        // Insert it locally so the first optimistic bubble has a transcript to
        // render in rather than leaving the user on an empty draft.
        if (snapshot && !snapshot.tasks.some(item => item.id === task.id)) applySnapshot({ ...snapshot, tasks: [...snapshot.tasks, task] }, ++snapshotIssued, false);
        if (taskDrafts[draftId]) taskDrafts[draftId] = { ...taskDrafts[draftId], createdTaskId: taskId };
      }
      if (!taskId) throw new Error('Task creation did not return an ID.');
      const resolvedTaskId = taskId;
      if (routePlan) {
        try {
          await bridge.recordJevRoute(resolvedTaskId, routePlan.traceId);
        } catch (reason) {
          notice = `${routingNotice} System One's route card could not be saved: ${text(reason)}`.trim();
        }
      }
      const baselineIds = new Set(snapshot?.messages.filter(message => message.taskId === resolvedTaskId).map(message => message.id) ?? []);
      updateOptimisticMessage(optimistic.id, { kind: 'task', targetId: resolvedTaskId, baselineIds, baselineQueuedIds: new Set((snapshot?.queuedMessages ?? []).filter(message => message.taskId === resolvedTaskId).map(message => message.id)) });
      const migrated = optimisticMessages.find(message => message.id === optimistic.id) ?? optimistic;
      // Task creation itself is still a normal foreground operation. Once a
      // task exists, the first message follows the same non-blocking path as
      // every subsequent message.
      startOptimisticSend(migrated, () => bridge.sendMessage(resolvedTaskId, textToSend, attachmentIds), migrated);
      clearAttachments(`draft:${draftId}`,attachmentIds);
      const latestText = currentDraftId === draftId ? composer : taskDrafts[draftId]?.text ?? captured.text;
      if (latestText !== captured.text) drafts[`task:${taskId}`] = latestText;
      const wasOpen = openDraftIds.includes(draftId);
      delete taskDrafts[draftId];
      delete drafts[`draft:${draftId}`];
      openDraftIds = openDraftIds.filter(id => id !== draftId);
      if (wasOpen && !openTaskIds.includes(taskId)) openTaskIds = [...openTaskIds, taskId];
      paneLocal.order = paneLocal.order.map(tab=>tab.kind==='draft' && tab.id===draftId?{kind:'task' as const,id:taskId!}:tab);
      if (currentDraftId === draftId) {
        focusTaskComposerAfterDraft(draftId, resolvedTaskId);
        currentDraftId = null;
        const created = snapshot?.tasks.find(task => task.id === taskId);
        if (created) openTask(created);
      }
    } catch (reason) {
      error = text(reason);
      updateOptimisticMessage(optimistic.id, { status: 'not-confirmed', error: text(reason) });
      retainFailedTaskDraft(draftId, captured.text);
    }
    finally { finishDraftComposerFocusTransfer(draftId); setComposerPending(draftKey, false); }
  }

  let agentEdits=$state<Record<string,Agent>>({});
  // Dirty tracking: whether the currently-displayed agent draft has
  // unsaved changes. Tracked by the draft's stable identity (it is created
  // once per edit session and re-used for every keystroke), not by the
  // stored Agent id, because a brand-new agent has no id until first save.
  let agentDraftDirty = $state(false);
  function isAgentDirty(agent: Agent | null): boolean {
    return Boolean(agent) && agentDraftDirty;
  }
  function markAgentClean(_id: string) {
    agentDraftDirty = false;
  }
  function markAgentDirty(_id: string) {
    agentDraftDirty = true;
  }
  function selectAgentEditor(id:string) {
    if(agentDraft)agentEdits[agentDraft.id]=cloneAgent(agentDraft);
    agentDraft=cloneAgent(agentEdits[id]??settingsAgents.find(agent=>agent.id===id)??blankAgent());
    agentRoute = id ? { kind: 'edit', agentId: id } : { kind: 'new' };
    agentDraftDirty = false;
  }
  /**
   * Open an agent in the edit view, creating a working draft from either
   * the supplied value or the persisted record. Sets the in-pane route
   * so the merged Agents category lands directly on the editor rather
   * than the directory.
   */
  export function openAgentSettings(draft:Agent) {
    if(agentDraft)agentEdits[agentDraft.id]=cloneAgent(agentDraft);
    agentDraft=cloneAgent(agentEdits[draft.id]??draft);
    agentRoute = draft.id ? { kind: 'edit', agentId: draft.id } : { kind: 'new' };
    agentDraftDirty = false;
    // First time after the upgrade, surface the permission migration notice
    // if the persisted agent carries a Sandbox value written before the
    // normalised picker existed. We treat any stored Sandbox that round-trips
    // through the normalised model as eligible (i.e., anything except the
    // canonical default), but only show the notice once per session.
    if (draft.id && !permissionMigrationNoticeShown) {
      permissionMigrationNoticeVisible = true;
      permissionMigrationNoticeShown = true;
    }
    openSettings();settingsCategory='agents';
  }
  function dismissPermissionMigrationNotice() {
    permissionMigrationNoticeVisible = false;
  }
  function routeAgentSettings(draft:Agent) {
    mobileMain = true;
    modal=null;
    if(embedded){onAgentSettingsSelect?.(draft);return;}
    const owner=paneIds(layout).find(id=>(id==='main'?allTabs():paneRefs[id]?.allTabs()??[]).some(tab=>tab.kind==='settings'))??activePaneId;
    activePaneId=owner;
    if(owner==='main')openAgentSettings(draft);else paneRefs[owner]?.openAgentSettings(draft);
    focusRoutedPane();
  }
  /**
   * In-pane navigation back to the directory landing. If the user has
   * unsaved edits we ask them to confirm before discarding.
   */
  function backToAgentDirectory() {
    if (agentDraft && isAgentDirty(agentDraft)) {
      const proceed = confirm(`Discard unsaved changes to ${agentDraft.name?.trim() || 'this agent'}?`);
      if (!proceed) return;
      if (agentDraft.id) discardAgentEdits();
      else {
        agentDraft = null;
        agentRoute = { kind: 'directory' };
      }
      return;
    }
    if (agentDraft?.id) {
      // No edits: just clear the draft and go back.
      discardAgentEdits();
      return;
    }
    agentDraft = null;
    agentRoute = { kind: 'directory' };
  }
  $effect(()=>{
    // When the Agents category first opens, land on the directory rather
    // than auto-selecting the first agent. The previous behaviour forced
    // the editor into view, which made "browse then edit" a two-click
    // detour. The directory has its own affordance to drill in.
    if (settingsOpen && settingsCategory === 'agents' && agentRoute.kind === 'directory' && !agentDraft) {
      // Already on the directory; nothing to do.
    }
  });
  function discardAgentEdits(){
    if(!agentDraft)return;
    const id = agentDraft.id;
    delete agentEdits[id];
    markAgentClean(id);
    agentDraft = null;
    agentRoute = { kind: 'directory' };
  }
  function agentTaskCount(agentId: string): number {
    return (snapshot?.tasks ?? []).filter(task => task.agentId === agentId).length;
  }
  function beginDeleteAgent() {
    if (!agentDraft?.id) return;
    const count = agentTaskCount(agentDraft.id);
    if (count === 0) {
      // No chats to archive: skip the modal so deleting an unused agent stays a single click.
      void deleteEditedAgent('archive');
      return;
    }
    agentRemovalHandling = 'archive';
    modal = 'deleteAgent';
  }
  async function deleteEditedAgent(handling: 'archive' | 'delete' = 'archive') {
    if (!agentDraft?.id) return;
    const id = agentDraft.id;
    if (await run(
      () => bridge.deleteAgent(id, handling),
      handling === 'delete'
        ? 'Agent and chats deleted. Their native session files were also removed where safe.'
        : 'Agent removed. Its chats are now archived with the agent name and LLM preserved.',
    )) {
      delete agentEdits[id];
      markAgentClean(id);
      agentDraft = null;
      modal = null;
      agentRoute = { kind: 'directory' };
    }
  }
  async function saveAgent() {
    if(!agentDraft)return;
    const oldId=agentDraft.id;
    // The normalised permission was tracked separately for the picker. Write
    // the matching stored Sandbox back into the persisted draft. This is
    // the only place the harness-specific vocabulary gets materialised.
    const submitted={...agentDraft,id:oldId||localUuid(),expertise:(agentDraft.expertise??[]).map(value=>value.trim()).filter(Boolean),responsibilities:(agentDraft.responsibilities??[]).map(value=>value.trim()).filter(Boolean),skills:(agentDraft.skills??[]).map(value=>value.trim()).filter(Boolean),sandbox:agentDraft.sandbox};
    if(await run(()=>bridge.saveAgent(submitted),'Agent saved.')){
      delete agentEdits[oldId];
      markAgentClean(submitted.id);
      agentDraft=cloneAgent(settingsAgents.find(agent=>agent.id===submitted.id)??submitted);
      // Once we have a real id, the edit view becomes a real edit, not a new agent.
      if (agentDraft?.id && agentRoute.kind === 'new') agentRoute = { kind: 'edit', agentId: agentDraft.id };
      void refreshCodexAccounts();
    }
  }
  function codexAccountOptions(agent: Agent) {
    const saved = agent.codexHome?.trim();
    const discovered = codexAccounts;
    return saved && !codexAccounts.some(account => account.home === saved)
      ? [{ home: saved, label: `${saved} (saved path unavailable)` }, ...discovered]
      : discovered;
  }
  const codexAccountLabel = (home: string | null | undefined) => {
    if (!home) return 'Inherited default account';
    return codexAccounts.find(account => account.home === home)?.label ?? (codexAccountsLoaded ? `${home} (saved path unavailable)` : home);
  };
  async function saveHost() {
    if (
      hostDraft &&
      (await run(() => bridge.saveHost(hostDraft!), "Host saved."))
    )
      modal = null;
  }
  async function saveChannel() {
    if (
      channelDraft &&
      (await run(() => bridge.saveChannel(channelDraft!), "Channel saved."))
    )
      modal = null;
  }
  function editProject(project?: Project) {
    projectDraft = {
      id: project?.id ?? '', name: project?.name ?? '', description: project?.description ?? '', icon: project?.icon ?? 'folder', color: project?.color ?? '#3f9d6a',
      boardGuidanceText: project?.boardGuidanceText ?? null,
      buildManagementEnabled: project?.buildManagementEnabled ?? false,
      workspaces: (snapshot?.hosts ?? []).map(host => ({hostId: host.id, cwd: project?.workspaces.find(workspace=>workspace.hostId===host.id)?.cwd ?? ''})),
    };
    modal = 'project';
  }
  async function saveProject() {
    if (!projectDraft) return;
    const previousIds = new Set(projects.map(project=>project.id));
    const draft = {...projectDraft, name:projectDraft.name.trim(), boardGuidanceText:projectDraft.boardGuidanceText?.trim() ? projectDraft.boardGuidanceText : null, workspaces:projectDraft.workspaces.filter(workspace=>workspace.cwd.trim()).map(workspace=>({...workspace,cwd:workspace.cwd.trim()}))};
    const result = await run(()=>bridge.saveProject(draft), 'Project saved.');
    if (result) {
      modal = null;
      const saved = result.projects.find(project=>draft.id ? project.id===draft.id : !previousIds.has(project.id));
      if (saved) openProject(saved);
    }
  }
  function openProject(project: Project) {
    mobileMain = true;
    saveCurrentDraft();
    currentDraftId = null;
    selectedTaskId = null;
    selectedChannelId = null;
    focusedAgentId = null;
    focusedProjectId = project.id;
    collapsedProjects[project.id] = false;
    composer = '';
    pane = 'project';
  }
  async function deleteProject() {
    if (!projectDraft?.id) return;
    const projectId = projectDraft.id;
    if (await run(()=>bridge.deleteProject(projectId), 'Project removed. Its chats are now under No project.')) {
      modal = null;
      if (focusedProjectId === projectId) openOverview();
    }
  }
  let motionSidebar = $state<HTMLElement>();
  let motionWorkspace = $state<{ element: () => HTMLElement | undefined }>();
  let sidebarMotionDirection = $state(1);
  let lastMotionSidebarView: SidebarView | undefined;
  let lastMotionCollapsed: boolean | undefined;
  let lastMotionDetail: boolean | undefined;
  $effect.pre(() => {
    const view = sidebarView;
    untrack(() => {
      if (lastMotionSidebarView && lastMotionSidebarView !== view) {
        sidebarMotionDirection = sidebarViews.findIndex(item => item.id === view) > sidebarViews.findIndex(item => item.id === lastMotionSidebarView) ? 1 : -1;
        outgoingVisual(motionSidebar?.querySelector<HTMLElement>('.sidebar-mode-content'), -16 * sidebarMotionDirection);
      }
      lastMotionSidebarView = view;
    });
  });
  $effect.pre(() => {
    const collapsed = sidebarCompressed;
    untrack(() => {
      if (lastMotionCollapsed !== undefined && lastMotionCollapsed !== collapsed)
        outgoingVisual(motionSidebar?.querySelector<HTMLElement>('.brand-logo'), 0, 0, 120);
      lastMotionCollapsed = collapsed;
    });
  });
  $effect.pre(() => {
    const visible = showDetail;
    untrack(() => {
      if (lastMotionDetail && !visible) outgoingVisual(motionWorkspace?.element()?.querySelector<HTMLElement>('.run-detail'), 12, 0, 120);
      lastMotionDetail = visible;
    });
  });
  function toggleSidebarGroup(kind: 'agent' | 'project', id: string, button: HTMLElement) {
    const collapsed = kind === 'agent' ? collapsedAgents : collapsedProjects;
    if (!collapsed[id]) outgoingVisual(button.closest('.agent-group, .project-group')?.querySelector<HTMLElement>('.task-tree'), 0, -4, 100);
    collapsed[id] = !collapsed[id];
  }
  function setSidebarView(view: SidebarView) {
    if (embedded) { selectRootSidebarView(view); return; }
    if (sidebarView === view) return;
    // This is presentation state, so update before any workspace restoration
    // and never enqueue a backend settings save or snapshot refresh.
    sidebarViewState.view = view;
    sidebarViewInitialized = true;
    saveSidebarViewPreference(sidebarViewClient, view);
    if (view === 'activity' && activeWorkspaceKey !== 'all') {
      // Let the changed sidebar paint before serialising and restoring a
      // different workspace layout. A rapid second choice cancels the restore.
      requestAnimationFrame(() => setTimeout(() => {
        if (sidebarView === 'activity') void switchWorkspace('all');
      }, 0));
    }
  }
  async function moveTaskProject(taskId: string, projectId: string) {
    await run(()=>bridge.setTaskProject(taskId, projectId || null), 'Chat project updated.');
  }
  async function checkHost() {
    if (hostDraft) {
      const result = await run(() => bridge.probeHost(hostDraft!));
      if (result) probe = result;
    }
  }
  async function renameTask() {
    if (!selectedTask || !renameTitle.trim()) return;
    if (
      await run(
        () => bridge.renameTask(selectedTask.id, renameTitle.trim()),
        "Task renamed.",
      )
    )
      modal = null;
  }
  async function autonameCurrentPane() {
    if (busy || terminalBusy) return;
    const terminalId = pane === 'terminal' ? selectedTerminal?.id ?? null : null;
    const target = pane === 'task' && selectedTask ? { taskId: selectedTask.id }
      : pane === 'channel' && activeChannel && !projectBoardId(activeChannel.id) ? { channelId: activeChannel.id }
      : pane === 'terminal' && selectedTerminal ? { terminalId: selectedTerminal.id, content: recentTerminalOutput(selectedTerminal.id) }
      : null;
    if (!target) { error = 'Open a chat, channel, or terminal with recent content to auto-name it.'; return; }
    const namingKey = 'taskId' in target ? `task:${target.taskId}` : 'channelId' in target ? `channel:${target.channelId}` : `terminal:${target.terminalId}`;
    if ($autonaming[namingKey]) return;
    autonaming.update(value=>({...value,[namingKey]:true}));
    try {
    const result = await run(() => bridge.autoname(target), 'Title updated.');
    if (result && terminalId) {
      const refreshed = (await bridge.listTerminals()).find(session => session.id === terminalId);
      if (refreshed) registerTerminal(refreshed);
    }
    } finally { autonaming.update(value=>{const next={...value};delete next[namingKey];return next;}); }
  }
  async function deleteArchivedTask(task: Task, removeNativeFiles: boolean) {
    const result = await bridge.deleteArchivedTask(task.id, removeNativeFiles);
    applySnapshot(result, ++snapshotIssued);
    closeTaskTab(task.id);
    delete drafts[`task:${task.id}`];
  }
  async function archiveTask(task: Task, archived = true) {
    if (await run(() => bridge.setTaskArchived(task.id, archived), archived ? "Chat archived. Restore it from Archived chats." : "Chat restored.")) {
      if (archived) closeTaskTab(task.id); else openTask({...task, archived:false});
    }
  }
  function openAgent(agent: Agent) {
    mobileMain = true;
    saveCurrentDraft();
    currentDraftId = null;
    selectedTaskId = null;
    selectedChannelId = null;
    composer = "";
    focusedAgentId = agent.id;
    focusedProjectId = null;
    pane = "agent";
  }
  function monitterSlash(id: string, label: string, detail: string): SlashPaletteItem {
    return { id, label, detail, name: label.slice(1), description: detail, source: 'monitter', provider: selectedTask?.provider ?? 'codex' };
  }
  const slashItems = $derived<SlashPaletteItem[]>([
    ...(pane === "channel" && !projectBoardId(activeChannel?.id ?? '') ? channelCommands.map(item => monitterSlash(item.id, item.label, item.detail)) : []),
    ...(pane === "task" ? [
      monitterSlash("context-new", "/new", "Clear context; add a title to rename this pane"),
      monitterSlash("context-clear", "/clear", "Alias for /new"),
    ] : [monitterSlash("new", "/new", "Open a local New chat draft")]),
    monitterSlash("settings", "/settings", "Open Monitter preferences"),
    monitterSlash("terminal", "/terminal", "Run a command in a terminal tab: /terminal <command>"),
    ...(pane === "task" ? [monitterSlash("project", "/project", "Choose the project for this chat")] : []),
    ...((pane === "task" && selectedTask) || (pane === "channel" && activeChannel && !projectBoardId(activeChannel.id)) ? [monitterSlash("autoname", "/rename", "Generate a title from recent content")] : []),
    ...(selectedTask?.status === "running" ? [monitterSlash("stop", "/stop", "Stop this running task")] : []),
    ...(pane === 'task' && selectedTask ? providerSlashCommands.map(item => ({
      ...item,
      id: `provider:${item.source}:${item.name}`,
      label: `/${item.name}`,
      detail: item.inputHint ? `${item.description} ${item.inputHint}` : item.description,
    })) : []),
  ]);
  const slashVisibleItems = $derived.by(() => {
    const token = composer.trim().split(/\s+/, 1)[0].toLowerCase();
    return slashItems.filter(item => item.label.toLowerCase().startsWith(token) || token === "/");
  });
  async function refreshProviderSlashCommands(taskId: string) {
    const revision = ++slashCommandRevision;
    slashCommandsLoading = true;
    slashCommandsError = '';
    try {
      const commands = await bridge.getTaskSlashCommands(taskId);
      if (revision !== slashCommandRevision || selectedTask?.id !== taskId) return;
      providerSlashCommands = commands;
      slashCommandTask = taskId;
    } catch (reason) {
      if (revision === slashCommandRevision && selectedTask?.id === taskId && !isOwnerRelayDisconnectedError(reason)) slashCommandsError = text(reason);
    } finally {
      if (revision === slashCommandRevision) slashCommandsLoading = false;
    }
  }
  $effect(() => {
    const taskId = slashOpen && pane === 'task' ? selectedTask?.id ?? '' : '';
    if (!taskId) {
      slashCommandRevision += 1;
      slashCommandTask = '';
      providerSlashCommands = [];
      slashCommandsLoading = false;
      slashCommandsError = '';
      return;
    }
    if (slashCommandTask !== taskId) {
      slashCommandTask = taskId;
      providerSlashCommands = [];
      void refreshProviderSlashCommands(taskId);
    }
    const timer = setInterval(() => void refreshProviderSlashCommands(taskId), 1500);
    return () => clearInterval(timer);
  });
  function isSlashCommand(value: string) {
    return /^\/[a-zA-Z0-9_-]*(?:\s|$)/.test(value.trim());
  }
  function promptText(value: string) {
    return value.replace(/^(\s*)\/\//, '$1/');
  }
  function updateSlash(value: string) {
    slashOpen = !watchingTask && isSlashCommand(value);
    slashIndex = 0;
  }
  function handleSlashSubmit() {
    if (!isSlashCommand(composer)) return false;
    const channelCommand = pane === 'channel' ? parseChannelCommand(composer) : null;
    if(channelCommand) { void executeChannelCommand(channelCommand.name,channelCommand.args,composer); return true; }
    const terminalCommand = composer.trim().match(/^\/terminal(?:\s+([\s\S]*))?$/i);
    if (terminalCommand) { void runTerminalCommand(terminalCommand[1]?.trim() ?? ''); return true; }
    if (pane === 'task' && /^\/new(?:\s|$)/i.test(composer.trim())) {
      void selectSlash(slashItems.find(item => item.id === 'context-new'));
      return true;
    }
    const typed = composer.trim().toLowerCase();
    const item = slashItems
      .filter(item => typed.startsWith(item.label.toLowerCase()) && (typed.length === item.label.length || /\s/.test(typed[item.label.length])))
      .sort((left, right) => right.label.length - left.label.length)[0];
    void selectSlash(item?.source === 'monitter' && typed !== item.label.toLowerCase() ? undefined : item);
    return true;
  }
  async function selectSlash(item?: SlashPaletteItem) {
    if (busy) return;
    if (!item) {
      error = "This command is not available through Monitter. Use the native terminal for harness commands, or start with // to send a literal slash message.";
      return;
    }
    if(item.id.startsWith('channel:')) {
      const name=item.id.slice(8);
      if(['invite','kick','topic'].includes(name)) { composer=`/${name} `; slashOpen=false; return; }
      await executeChannelCommand(name,'',composer); return;
    }
    if (item.id === 'terminal') { composer = '/terminal '; slashOpen = false; return; }
    if (item.source === 'monitter' && item.id !== 'context-new' && /\s/.test(composer.trim())) {
      error = `${item.label} does not take arguments.`;
      return;
    }
    const task = selectedTask;
    if (item.id.startsWith('provider:')) {
      if (!task) return;
      const typed = composer.trim();
      const label = item.label.toLowerCase();
      const argumentSuffix = typed.toLowerCase().startsWith(label) && (typed.length === label.length || /\s/.test(typed[label.length]))
        ? typed.slice(item.label.length)
        : '';
      const sentCommand = `${item.label}${argumentSuffix}`.trimEnd();
      const previous = composer;
      composer = '';
      slashOpen = false;
      error = '';
      notice = '';
      saveCurrentDraft();
      try {
        const result = await bridge.executeTaskSlashCommand(task.id, sentCommand);
        if (result.message) notice = result.message;
        if (result.effect === 'refreshGoal') {
          goalRequestRevision += 1;
          goal = await bridge.getTaskGoal(task.id);
        } else if (result.effect === 'openModel') {
          await tick();
          document.querySelector<HTMLButtonElement>(`.pane-leaf[data-pane-id="${CSS.escape(paneId)}"] .model-trigger`)?.click();
        }
      } catch (reason) {
        composer = previous;
        updateSlash(composer);
        error = text(reason);
      }
      return;
    }
    const requestedPaneTitle = item.id === 'context-new'
      ? composer.trim().match(/^\/new(?:\s+([\s\S]*))?$/i)?.[1]?.trim() ?? ''
      : '';
    const agentId = currentDraftId ? taskAgentId : selectedAgent?.id ?? null;
    const projectId = currentDraftId ? taskProjectId : task?.projectId ?? focusedProjectId;
    composer = "";
    slashOpen = false;
    error = "";
    notice = "";
    saveCurrentDraft();
    if ((item.id === "context-new" || item.id === "context-clear") && task) {
      const cleared = await run(
        () => bridge.clearTaskContext(task.id),
        requestedPaneTitle ? "Context cleared. Updating pane title…" : "Context cleared.",
      );
      if (cleared !== null) {
        scrollRevision += 1;
        if (requestedPaneTitle) {
          await run(
            () => bridge.renameTask(task.id, requestedPaneTitle),
            "Context cleared and pane title updated.",
          );
        }
      }
    }
    else if (item.id === "new") openTaskComposer(null, agentId, projectId);
    else if (item.id === "settings") routeSettings();
    else if (item.id === "project") {
      if (currentTaskDraft) document.getElementById("task-project")?.focus();
      else if (task) { renameTitle = task.title; modal = "taskSettings"; }
    } else if (item.id === "autoname") await autonameCurrentPane();
    else if (item.id === "stop" && task) await run(()=>bridge.cancelTask(task.id), "Stopping task…");
    else if (item.id === "goal" && task) {
      if (clearingGoalTaskId === task.id) return;
      const revision = goalRequestRevision;
      try {
        const result = await bridge.getTaskGoal(task.id);
        if (selectedTaskId === task.id && revision === goalRequestRevision) { goal = result; notice = result ? "Goal updated." : "This task has no active Codex goal."; }
      } catch(reason) { error = text(reason); }
    }
  }
  function handleComposerKeydown(event: KeyboardEvent) {
    if (event.isComposing) return;
    if (watchingTask) {
      if (isSendKey(event)) { event.preventDefault(); void send(); }
      return;
    }
    const typedChannelCommand = pane==='channel' ? parseChannelCommand(composer) : null;
    if(event.key==='Enter' && !event.shiftKey && typedChannelCommand && (typedChannelCommand.args || !['invite','kick'].includes(typedChannelCommand.name))) { event.preventDefault(); handleSlashSubmit(); return; }
    if(event.key==='Enter' && !event.shiftKey && /^\/terminal(?:\s|$)/i.test(composer.trim())) { event.preventDefault(); handleSlashSubmit(); return; }
    if(event.key==='Enter' && !event.shiftKey && pane === 'task' && /^\/new(?:\s|$)/i.test(composer.trim())) { event.preventDefault(); handleSlashSubmit(); return; }
    if (slashOpen && isSlashCommand(composer)) {
      if (event.key === "ArrowDown") { event.preventDefault(); slashIndex = Math.min(slashIndex + 1, Math.max(0, slashVisibleItems.length - 1)); return; }
      if (event.key === "ArrowUp") { event.preventDefault(); slashIndex = Math.max(0, slashIndex - 1); return; }
      if (event.key === "Escape") { event.preventDefault(); slashOpen = false; return; }
      if (event.key === "Enter" && !event.shiftKey) { event.preventDefault(); void selectSlash(slashVisibleItems[slashIndex]); return; }
    }
    if (isSendKey(event)) { event.preventDefault(); if (pane === "channel") void sendChannel(); else void send(); }
  }
  function handleExpandedComposerKeydown(event: KeyboardEvent) {
    if (event.isComposing) return;
    if (!watchingTask && slashOpen && isSlashCommand(composer) && ['ArrowDown', 'ArrowUp', 'Escape', 'Enter'].includes(event.key)) {
      handleComposerKeydown(event);
      return;
    }
    if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      if (pane === 'channel') void sendChannel(); else void send();
    }
  }
  function queueScale(delta: number) {
    const base = scaleQueued ?? activeInterfaceScale;
    scaleQueued = Math.max(80, Math.min(200, base + delta));
    flushScale();
  }
  function flushScale() {
    if (scaleQueued === null) return;
    const target = scaleQueued;
    scaleQueued = null;
    setViewerInterfaceScale(interfaceScaleViewer, target);
  }
  function dismissMonitterMenu(event: PointerEvent) {
    if (!(event.target instanceof Element) || !event.target.closest('.task-overflow')) taskMenu = false;
    if (!(event.target instanceof Element) || !event.target.closest('.agent-rail, .rail-chats')) railAgentId = null;
    if (!(event.target instanceof Element) || !event.target.closest('.project-rail, .rail-project-chats')) railProjectId = null;
    if (!(event.target instanceof Element) || !event.target.closest('.tab-picker')) tabPickerOpen = false;
  }
  let tabInputFocusRequest = 0;
  function focusSelectedTabInput() {
    const request = ++tabInputFocusRequest;
    void tick().then(() => {
      if (request !== tabInputFocusRequest || modal || palette || taskMenu || (embedded ? !active : activePaneId !== paneId)) return;
      if (document.querySelector('dialog[open]:not(.composer), .composer.expanded, [role="dialog"]')) return;
      const root = document.querySelector<HTMLElement>(`.pane-leaf[data-pane-id="${CSS.escape(paneId)}"]`);
      if (!root) return;
      const target = pane === 'terminal'
        ? root.querySelector<HTMLElement>('.terminal-pane .xterm-helper-textarea')
        : pane === 'browser'
          ? root.querySelector<HTMLInputElement>('input[aria-label="Browser address"]')
        : pane === 'task' || pane === 'channel'
          ? root.querySelector<HTMLTextAreaElement>('textarea[aria-label="Task message"], textarea[aria-label="Channel message"]')
          : pane === 'empty'
            ? root.querySelector<HTMLButtonElement>('.empty-pane .pane-choice')
          : null;
      if (target && !target.hasAttribute('disabled')) target.focus({ preventScroll: true });
    });
  }
  function handleEmptyChoiceKeydown(event: KeyboardEvent) {
    if (!['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].includes(event.key) || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    if (!(event.target instanceof HTMLButtonElement) || !event.target.matches('.pane-choice')) return;
    const choices = [...(event.target.closest('.pane-choices')?.querySelectorAll<HTMLButtonElement>('.pane-choice:not(:disabled)') ?? [])];
    const index = choices.indexOf(event.target);
    if (index < 0 || choices.length < 2) return;
    event.preventDefault();
    const direction = event.key === 'ArrowLeft' || event.key === 'ArrowUp' ? -1 : 1;
    choices[(index + direction + choices.length) % choices.length].focus({ preventScroll: true });
  }
  function selectTabPicker(select: () => void) {
    select();
    tabPickerOpen = false;
    focusSelectedTabInput();
  }
  const currentTabLabel = $derived.by(() => {
    if (pane === 'task') return currentDraftId ? taskDrafts[currentDraftId]?.title || 'New chat' : selectedTask?.title || 'Chat';
    if (pane === 'channel') return activeChannel?.name || 'Channel';
    if (pane === 'terminal') return selectedTerminal ? terminalTabTitle(selectedTerminal, snapshot?.hosts ?? []) : 'Terminal';
    if (pane === 'browser') return selectedBrowser?.title || 'Browser';
    if (pane === 'ideas') return `Ideas · ${selectedIdeaProject?.name ?? 'Project'}`;
    if (pane === 'git') return selectedGitTaskId ? `Git · ${snapshot?.tasks.find(task => task.id === selectedGitTaskId)?.title ?? 'review'}` : 'Git review';
    if (pane === 'empty') return selectedEmptyId && documents[selectedEmptyId]?.title || 'New tab';
    if (pane === 'settings') return settingsTabTitle(settingsCategory);
    if (pane === 'agent') return focusedAgent?.name || 'Agent';
    if (pane === 'project') return focusedProject?.name || 'Project';
    return 'Workspace';
  });
  const globalOverview = $derived(!embedded && activeWorkspaceKey === 'all' && pane === 'overview');
  const renderedTabCount = $derived(orderedTabs().length
    + (pane === 'agent' && focusedAgent ? 1 : 0)
    + (pane === 'project' && focusedProject ? 1 : 0));
  const useCompactTabPicker = $derived(compactTabs && renderedTabCount > 1);
  $effect(() => { if (!useCompactTabPicker) tabPickerOpen = false; });
  function adjacentPaneElement(direction: 'left' | 'right' | 'up' | 'down') {
    if (embedded) return null;
    const current = document.querySelector<HTMLElement>(`.pane-leaf[data-pane-id="${CSS.escape(activePaneId)}"]`);
    if (!current) return null;
    const origin = current.getBoundingClientRect(), horizontal = direction === 'left' || direction === 'right';
    const originCenter = horizontal ? origin.top + origin.height / 2 : origin.left + origin.width / 2;
    const candidates = [...document.querySelectorAll<HTMLElement>('.pane-leaf[data-pane-id]')]
      .filter(node => node !== current)
      .map(node => ({ node, rect: node.getBoundingClientRect() }))
      .filter(({ rect }) => direction === 'left' ? rect.right <= origin.left + 1 : direction === 'right' ? rect.left >= origin.right - 1 : direction === 'up' ? rect.bottom <= origin.top + 1 : rect.top >= origin.bottom - 1)
      .sort((a, b) => {
        const distanceA = horizontal ? Math.abs((direction === 'left' ? origin.left - a.rect.right : a.rect.left - origin.right)) : Math.abs((direction === 'up' ? origin.top - a.rect.bottom : a.rect.top - origin.bottom));
        const distanceB = horizontal ? Math.abs((direction === 'left' ? origin.left - b.rect.right : b.rect.left - origin.right)) : Math.abs((direction === 'up' ? origin.top - b.rect.bottom : b.rect.top - origin.bottom));
        const offsetA = Math.abs((horizontal ? a.rect.top + a.rect.height / 2 : a.rect.left + a.rect.width / 2) - originCenter);
        const offsetB = Math.abs((horizontal ? b.rect.top + b.rect.height / 2 : b.rect.left + b.rect.width / 2) - originCenter);
        return distanceA - distanceB || offsetA - offsetB;
      });
    return candidates[0]?.node ?? null;
  }
  function focusPaneElement(next: HTMLElement) {
    sidebarSelected = false;
    activePaneId = next.dataset.paneId!;
    const target = next.querySelector<HTMLElement>('.terminal-pane .xterm-helper-textarea')
      ?? next.querySelector<HTMLElement>('textarea[aria-label="Task message"], textarea[aria-label="Channel message"]')
      ?? next.querySelector<HTMLElement>('.messages') ?? next;
    target.focus({ preventScroll: true });
  }
  function sidebarNavigationButtons() {
    const primary = '.sidebar-tabs [role="tab"], .side-scroll .workspace-approval, .side-scroll .agent-name, .side-scroll .task-select, .side-scroll .project-name, .side-scroll .unassigned-folder, .side-scroll .channel-row, .agent-rail .sidebar-rail-view, .agent-rail .rail-avatar, .project-rail .sidebar-rail-view, .project-rail .rail-project, .activity-rail .sidebar-rail-view, .activity-rail .rail-activity, .rail-chats .task-select, .rail-project-chats .task-select';
    return [...(motionSidebar?.querySelectorAll<HTMLButtonElement>(primary) ?? [])]
      .filter(button => !button.disabled && button.getClientRects().length > 0 && !button.closest('[hidden], [inert]'));
  }
  function focusSidebar() {
    if (embedded || mobileSidebar || !motionSidebar) return false;
    sidebarSelected = true;
    const target = motionSidebar.querySelector<HTMLElement>('.sidebar-tabs [aria-selected="true"]')
      ?? motionSidebar.querySelector<HTMLElement>('.sidebar-rail-view[aria-selected="true"]')
      ?? motionSidebar.querySelector<HTMLElement>('.side-scroll button.current')
      ?? sidebarNavigationButtons()[0]
      ?? motionSidebar;
    target.focus({preventScroll:true});
    return true;
  }
  function focusAdjacentPane(direction: 'left' | 'right' | 'up' | 'down') {
    if (sidebarSelected) {
      if (direction !== 'right') return false;
      const first = document.querySelector<HTMLElement>('.pane-leaf[data-pane-id]');
      if (!first) return false;
      focusPaneElement(first);
      return true;
    }
    const next = adjacentPaneElement(direction);
    if (!next) return direction === 'left' && focusSidebar();
    focusPaneElement(next);
    return true;
  }
  function handleSidebarKeydown(event: KeyboardEvent) {
    if (event.defaultPrevented || paneFocusChord || event.isComposing || event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
    if (event.target instanceof HTMLInputElement || event.target instanceof HTMLTextAreaElement || (event.target instanceof HTMLElement && event.target.isContentEditable)) return;
    const buttons = sidebarNavigationButtons();
    const current = event.target instanceof HTMLButtonElement ? event.target : null;
    if ((event.key === 'ArrowLeft' || event.key === 'ArrowRight') && (current?.closest('.sidebar-tabs') || current?.matches('.sidebar-rail-view'))) {
      event.preventDefault();
      const index = sidebarViews.findIndex(view => view.id === sidebarView);
      const next = sidebarViews[Math.max(0, Math.min(sidebarViews.length - 1, index + (event.key === 'ArrowRight' ? 1 : -1)))];
      if (next) {
        setSidebarView(next.id);
        void tick().then(() => motionSidebar?.querySelector<HTMLElement>('.sidebar-tabs [aria-selected="true"], .sidebar-rail-view[aria-selected="true"]')?.focus({preventScroll:true}));
      }
      return;
    }
    const groupToggle = current?.closest('.agent-row')?.querySelector<HTMLButtonElement>('.agent-avatar-toggle')
      ?? current?.closest('.project-row')?.querySelector<HTMLButtonElement>('.folder-toggle')
      ?? (current?.hasAttribute('aria-expanded') ? current : null);
    if ((event.key === 'ArrowLeft' || event.key === 'ArrowRight') && groupToggle) {
      const expanded = groupToggle.getAttribute('aria-expanded') === 'true';
      if ((event.key === 'ArrowRight' && !expanded) || (event.key === 'ArrowLeft' && expanded)) {
        event.preventDefault(); groupToggle.click(); current?.focus({preventScroll:true});
      }
      return;
    }
    if (!['ArrowUp','ArrowDown','Home','End'].includes(event.key) || !buttons.length) return;
    event.preventDefault();
    const index = current ? buttons.indexOf(current) : -1;
    const next = event.key === 'Home' ? 0 : event.key === 'End' ? buttons.length - 1
      : Math.max(0, Math.min(buttons.length - 1, index + (event.key === 'ArrowDown' ? 1 : -1)));
    buttons[next].focus();
  }
  async function moveFocusedTab(direction: 'left' | 'right' | 'up' | 'down') {
    if (sidebarSelected) return;
    const current = activePaneId === 'main' ? currentVimTab() : paneRefs[activePaneId]?.currentVimTab();
    if (!current) return;
    const sourcePaneId = activePaneId;
    const neighbor = adjacentPaneElement(direction);
    const edge: DropEdge = neighbor ? 'center' : direction === 'up' ? 'top' : direction === 'down' ? 'bottom' : direction;
    await dropTab(neighbor?.dataset.paneId ?? sourcePaneId, edge, { sourcePaneId, ...current }, undefined, !neighbor);
    if (activePaneId === sourcePaneId) return;
    await tick();
    const destination = document.querySelector<HTMLElement>(`.pane-leaf[data-pane-id="${CSS.escape(activePaneId)}"]`);
    if (destination) focusPaneElement(destination);
  }
  $effect(() => {
    if (embedded || !nativeRuntime) return;
    const enabled = vimShortcuts;
    let disposed=false, stop:UnlistenFn|undefined;
    const syncShield=()=>{void invokeCommand('set_native_escape_shield',{enabled:enabled && !(document.activeElement instanceof Element && document.activeElement.closest('.terminal-pane'))}).catch(reason=>{error=`Could not apply keyboard mode: ${text(reason)}`;});};
    document.addEventListener('focusin',syncShield);
    syncShield();
    void listen('monitter-native-escape',()=>{
      if(!enabled||disposed)return;
      const target=document.activeElement ?? window;
      target.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',code:'Escape',bubbles:true,cancelable:true}));
    }).then(unlisten=>{if(disposed)unlisten();else stop=unlisten;});
    return()=>{disposed=true;stop?.();document.removeEventListener('focusin',syncShield);void invokeCommand('set_native_escape_shield',{enabled:false}).catch(()=>{});};
  });
  function cancelPaneFocusChord() { paneFocusChord=false; }
  function closeFocusedTab() {
    if (sidebarSelected) return;
    const target = activePaneId === 'main' ? { closeActiveTab } : paneRefs[activePaneId];
    target?.closeActiveTab();
  }
  function openFocusedTaskComposer() {
    if (activePaneId === 'main') openTaskComposer();
    else paneRefs[activePaneId]?.openTaskComposer();
  }
  function openFocusedEmptyTab() {
    if (activePaneId === 'main') openEmptyTab();
    else paneRefs[activePaneId]?.openEmptyTab();
  }
  function openFocusedTerminal() {
    if (activePaneId === 'main') void newTerminal();
    else void paneRefs[activePaneId]?.newTerminal();
  }
  function selectAdjacentTab(direction: 1 | -1) {
    if (sidebarSelected) return direction > 0 && focusAdjacentPane('right');
    const current = activePaneId === 'main' ? { selectRelativeTab } : paneRefs[activePaneId];
    if (current?.selectRelativeTab(direction)) return true;
    const nextPane = adjacentPaneElement(direction < 0 ? 'left' : 'right');
    const nextPaneId = nextPane?.dataset.paneId;
    if (!nextPane || !nextPaneId) return direction < 0 && focusSidebar();
    activePaneId = nextPaneId;
    const next = nextPaneId === 'main' ? { allTabs, focusExistingTab } : paneRefs[nextPaneId];
    const tabs = next?.allTabs() ?? [];
    const boundary = tabs[direction < 0 ? tabs.length - 1 : 0];
    if (!boundary || !next?.focusExistingTab(boundary)) focusPaneElement(nextPane);
    return true;
  }
  function toggleFocusedDetail() {
    if (activePaneId === 'main') toggleDetail();
    else paneRefs[activePaneId]?.toggleDetail();
  }
  function maximizeFocusedPane() {
    if (sidebarSelected) { notice='Select a content pane first.'; return; }
    if (activePaneId === 'main') maximizePane(); else paneRefs[activePaneId]?.maximizePane();
  }
  function restoreFocusedPaneLayout() {
    if (activePaneId === 'main') restorePaneLayout(); else paneRefs[activePaneId]?.restorePaneLayout();
  }
  function balanceWorkspacePanes() {
    if (embedded || paneIds(layout).length < 2) return;
    layout = balancePaneLayout(layout);
    persistWorkspace();
  }
  function handleShortcuts(event: KeyboardEvent) {
    if (dashboardOpen || (event.target instanceof Element && event.target.closest('.receiver'))) return;
    if (companionOpen || (event.target instanceof Element && event.target.closest('.companion'))) return;
    tabIndexModifier = macPlatform ? event.metaKey : event.ctrlKey;
    if (event.key === 'Escape' && tabPickerOpen) { event.preventDefault(); tabPickerOpen = false; return; }
    if (!embedded && !sidebarSelected && tabIndexModifier && !event.altKey && !event.shiftKey && !event.isComposing && /^[1-9]$/.test(event.key) && !document.querySelector('[role="dialog"]')) {
      event.preventDefault();
      const buttons=document.querySelectorAll<HTMLButtonElement>(`.pane-leaf[data-pane-id="${CSS.escape(activePaneId)}"] .tabs > .tab-picker-list > .tab-entry > button.tab`);
      buttons[Number(event.key)-1]?.click();
      return;
    }
    const inTerminal=event.target instanceof Element && !!event.target.closest('.terminal-pane');
    const commandModifier = macPlatform ? event.metaKey : event.ctrlKey;
    if (!embedded && commandModifier && event.altKey && !event.isComposing && (event.key === '=' || event.code === 'Equal') && !document.querySelector('[role="dialog"]')) {
      event.preventDefault();
      balanceWorkspacePanes();
      return;
    }
    if (!embedded && commandModifier && event.altKey && !event.shiftKey && !event.isComposing && ['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].includes(event.key) && !document.querySelector('[role="dialog"]')) {
      event.preventDefault();
      if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') selectAdjacentTab(event.key === 'ArrowLeft' ? -1 : 1);
      else focusAdjacentPane(event.key === 'ArrowUp' ? 'up' : 'down');
      return;
    }
    if (!embedded && commandModifier && !event.altKey && !event.shiftKey && !event.isComposing && !modal && !palette && !taskMenu && !railAgentId && !railProjectId && !document.querySelector('[role="dialog"]') && (event.key === 'ArrowUp' || event.key === 'ArrowDown')) {
      event.preventDefault();
      if (event.key === 'ArrowUp') maximizeFocusedPane(); else restoreFocusedPaneLayout();
      return;
    }
    if (!embedded && commandModifier && event.shiftKey && !event.altKey && !event.isComposing && !modal && !palette && !taskMenu && !railAgentId && !railProjectId && ['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].includes(event.key)) {
      event.preventDefault();
      if (sidebarSelected) { notice='Select a content pane first.'; return; }
      const direction = ({ ArrowLeft: 'left', ArrowRight: 'right', ArrowUp: 'up', ArrowDown: 'down' } as const)[event.key as 'ArrowLeft' | 'ArrowRight' | 'ArrowUp' | 'ArrowDown'];
      void moveFocusedTab(direction).catch(reason => { error = text(reason); });
      return;
    }
    if (!embedded && !vimShortcuts && commandModifier && !event.altKey && !event.isComposing && !modal && !palette && !taskMenu && !railAgentId && !railProjectId) {
      const key = event.key.toLowerCase();
      if (key === 't') {
        event.preventDefault();
        if (sidebarSelected) { notice='Select a content pane first.'; return; }
        if (event.shiftKey) openFocusedTerminal(); else openFocusedEmptyTab();
        return;
      }
      if (event.shiftKey && key === 'c') {
        if (sidebarSelected) { event.preventDefault(); notice='Select a content pane first.'; return; }
        event.preventDefault(); openFocusedTaskComposer(); return;
      }
      if (key === 'b') {
        event.preventDefault();
        if (event.shiftKey) { if (!sidebarSelected) toggleFocusedDetail(); }
        else sidebarCollapsed = !sidebarCollapsed;
        return;
      }
    }
    if (!embedded && !modal && !palette && !taskMenu && !railAgentId && !railProjectId && !vimCommandOpen) {
      if (paneFocusChord) {
        cancelPaneFocusChord(); event.preventDefault(); event.stopPropagation();
        if(event.key==='Escape')return;
        const aliases:Record<string,string>={ArrowLeft:'h',ArrowRight:'l',ArrowUp:'k',ArrowDown:'j'};
        const parsed=parseVimWindowKey(aliases[event.key]??event.key);
        if('error'in parsed){notice=parsed.error;return;}
        void executeWorkspaceVim(parsed.command).catch(reason=>{error=text(reason);});return;
      }
      if (!(inTerminal && event.ctrlKey && !event.metaKey) && (event.metaKey || event.ctrlKey) && !event.altKey && !event.shiftKey && !event.isComposing && event.key.toLowerCase() === 'w') {
        event.preventDefault();
        if (vimShortcuts) paneFocusChord=true;
        else closeFocusedTab();
        return;
      }
    }
    if(embedded ? !active : activePaneId !== 'main' && !sidebarSelected && !modal && !palette) return;
    if (vimCommandOpen) return;
    if(inTerminal && event.ctrlKey && !event.metaKey) {
      if(event.shiftKey && ['p','k'].includes(event.key.toLowerCase())) {event.preventDefault();palette=event.key.toLowerCase()==='p'?'controls':'switch';return;}
      if(!event.shiftKey)return;
    }
    if(!vimShortcuts && event.key==='Escape' && compactDetail && showDetail && !modal && !palette && !taskMenu && !railAgentId && !railProjectId) {event.preventDefault();showDetail=false;return;}
    if (event.key === 'Escape' && (taskMenu || railAgentId || railProjectId)) { event.preventDefault(); taskMenu = false; railAgentId = null; railProjectId = null; return; }
    if (vimShortcuts && !inTerminal && !modal && !palette && !taskMenu && !railAgentId && !railProjectId) {
      if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); vimArmed = true; return; }
      if (vimArmed && event.key === ':' && !event.metaKey && !event.ctrlKey && !event.altKey) { event.preventDefault(); openVimCommand(); return; }
      if (!event.metaKey && !event.ctrlKey && !event.altKey && event.key.length === 1) vimArmed = false;
    }

    if ((event.metaKey || event.ctrlKey) && event.key === ',' && !event.altKey && !event.shiftKey && !event.isComposing) {
      event.preventDefault();
      taskMenu = false; railAgentId = null; railProjectId = null;
      palette = null; routeSettings();
      return;
    }

    if ((event.metaKey || event.ctrlKey) && !event.altKey && !event.shiftKey && !event.isComposing && (event.key==='0' || event.code==='Numpad0')) {
      event.preventDefault();scaleQueued=125;flushScale();return;
    }
    if ((event.metaKey || event.ctrlKey) && !event.altKey && !event.isComposing && (event.key === "+" || event.key === "=" || event.code === "NumpadAdd" || event.key === "-" || event.code === "NumpadSubtract")) {
      event.preventDefault();
      queueScale(event.key === "-" || event.code === "NumpadSubtract" ? -5 : 5);
      return;
    }
    if (!(event.metaKey || event.ctrlKey) || event.altKey || event.shiftKey || event.isComposing) return;
    const key = event.key.toLowerCase();
    if (key !== "k" && key !== "p") return;
    event.preventDefault();
    if (modal) return;
    palette = key === "k" ? "switch" : "controls";
  }

  const switchItems = $derived([
    {id:"settings:settings",label:"Settings",group:"Workspace",detail:"Appearance, typography and behaviour"},
    ...Object.values($terminalSessions).map(session=>({id:`terminal:${session.id}`,label:session.title,group:'Terminals',detail:`${snapshot?.hosts.find(host=>host.id===session.hostId)?.name??'Host'} · ${session.cwd}`})),
    ...Object.values(taskDrafts).map(draft => ({id:`draft:${draft.id}`,label:draft.title || 'New chat',group:'Draft chats',detail:visibleAgents.find(agent=>agent.id===draft.agentId)?.name ?? 'Agent'})),
    ...visibleTasks.filter(task=>!task.channelId).toSorted((a,b)=>b.updatedAt-a.updatedAt).map(task=>({
      id:`task:${task.id}`,label:task.title,group:task.archived ? "Archived chats" : "Chats",
      detail:`${task.archived ? "Select to restore · " : ""}${visibleAgents.find(agent=>agent.id===task.agentId)?.name ?? task.archivedAgentName ?? "Agent"}${task.archived && task.model ? ` · ${task.model}` : ""}`,
      keywords:`${task.provider} ${task.model ?? ''} ${task.cwd} ${task.archivedAgentName ?? ''}`,
    })),
    ...availableChannels.map(channel=>({id:`channel:${channel.id}`,label:channel.name,group:"Channels",detail:channel.description})),
    ...visibleAgents.map(agent=>({id:`agent:${agent.id}`,label:agent.name,group:"Agents",detail:`${agent.provider} · ${agent.description}`})),
    ...projects.map(project=>({id:`project:${project.id}`,label:project.name,group:'Projects',detail:project.description || `${activityTasks.filter(task=>task.projectId===project.id).length} chats`})),
  ]);
  const controlItems = $derived([
    ...([{id:'single',label:'One pane'},{id:'columns',label:'Two columns'},{id:'columns-3',label:'3 columns'},{id:'columns-4',label:'4 columns'},{id:'grid',label:'2 × 2 grid'},{id:'grid-3x2',label:'3 × 2 grid'},{id:'grid-4x2',label:'4 × 2 grid'}] as const).map(item=>({id:`layout:${item.id}`,label:item.label,group:'Layout'})),
    {id:'balance-panes',label:'Balance panes',detail:macPlatform?'⌘⌥=':'Ctrl+Alt+=',keywords:'equalize resize panes',group:'Layout'},
    {id:"new-task",label:"New chat",group:"Create"},
    {id:"vim-command",label:"Vim command",detail:"Open : command mode for workspace controls",keywords:"vim ex command tabnew split terminal quit",group:"Workspace"},
    {id:"new-terminal",label:"New terminal",detail:"Open a shell in this host and folder",group:"Create",disabled:terminalBusy},
    ...(selectedTask || (activeChannel && !projectBoardId(activeChannel.id)) || selectedTerminal ? [{id:"autoname",label:"Auto-name current pane",detail:"Generate a title from recent visible content",keywords:"/rename title",group:"Current pane",disabled:terminalBusy}] : []),
    {id:"new-agent",label:"New agent",group:"Create"},
    {id:"agents-directory",label:"Browse agents",detail:"Open the Agents settings to browse, configure, or create an agent",group:"Collaborate"},
    {id:"new-channel",label:"New channel",group:"Create"},
    {id:"new-project",label:"New project",group:"Create"},
    ...(['standard','activity','projects'] as SidebarView[]).map(view=>({id:`sidebar:${view}`,label:`${view[0].toUpperCase()+view.slice(1)} sidebar view`,group:'Sidebar',checked:sidebarView===view})),
    {id:"appearance",label:"Appearance settings",detail:"Themes, colours and window surfaces",group:"Settings"},
    {id:"interface-settings",label:"Layout & panes",detail:"Interface scale, density, tabs, panes and motion",group:"Settings"},
    {id:"typography-settings",label:"Fonts & text",detail:"Fonts, sizes and line heights",keywords:"typography",group:"Settings"},
    {id:"behaviour-settings",label:"Keyboard & focus",detail:"Shortcuts and pane focus",keywords:"behaviour behavior",group:"Settings"},
    {id:"conversation-settings",label:"Conversation settings",detail:"Messages and activity display",group:"Settings"},
    {id:"collaboration-settings",label:"Collaboration settings",detail:"Project boards and shared guidance",group:"Settings"},
    {id:"environment-secrets",label:"Environment & secrets",detail:"Shared API keys for local agents",keywords:"credentials environment variables tokens",group:"Settings"},
    {id:"hosts",label:"Manage hosts",detail:"Local and SSH connections",group:"Settings"},
    {id:"archived",label:"Archived chats",detail:"Restore or permanently delete archived chats",group:"Workspace"},
    {id:"tools",label:"Show tool activity",checked:snapshot?.settings.showToolActivity !== false,group:"Toggles"},
    {id:"reasoning",label:"Show reasoning summaries",checked:snapshot?.settings.showReasoningSummaries !== false,group:"Toggles"},
    {id:"steer-busy",label:"Steer busy agents when supported",checked:snapshot?.settings.busyMessageMode==='steer',group:"Toggles"},
    {id:"focus-mouse",label:"Focus follows mouse",checked:snapshot?.settings.focusFollowsMouse ?? false,group:"Toggles"},
    {id:"active-pane-border",label:"Highlight active pane",checked:snapshot?.settings.showActivePaneBorder ?? true,group:"Toggles"},
    {id:"dim-panes",label:"Dim inactive panes",checked:snapshot?.settings.dimInactivePanes ?? true,group:"Toggles"},
    {id:"enter",label:"Enter to send",checked:snapshot?.settings.sendWithEnter ?? false,group:"Toggles"},
    {id:"compress-tools",label:"Compress tool calls",checked:snapshot?.settings.compressToolCalls === true,group:"Toggles"},
    {id:"tint-messages",label:"Tint my messages",checked:snapshot?.settings.tintUserMessages ?? false,group:"Toggles"},
    {id:"show-tab-close",label:"Show tab close buttons",checked:snapshot?.settings.showTabCloseButtons !== false,group:"Toggles"},
    {id:"auto-hide-tabs",label:"Auto-hide tabs",checked:snapshot?.settings.autoHideTabs === true,group:"Toggles"},
    {id:"detail",label:"Show run detail",checked:showDetail,group:"Toggles"},
    {id:"scale-up",label:"Increase interface scale",detail:`${activeInterfaceScale}% → up to 200%`,group:"Appearance",disabled:activeInterfaceScale>=200},
    {id:"scale-down",label:"Decrease interface scale",group:"Appearance",disabled:activeInterfaceScale<=80},
    {id:"scale-reset",label:"Reset interface scale to 125%",group:"Appearance"},
    ...["light","dark","system"].map(theme=>({id:`theme:${theme}`,label:`${theme[0].toUpperCase()+theme.slice(1)} theme`,checked:snapshot?.settings.theme===theme,group:"Appearance"})),
    ...(['opaque','translucent','glass'] as const).map(surface=>({id:`window-surface:${surface}`,label:`Window surface: ${surface}`,checked:(snapshot?.settings.windowSurface ?? 'opaque')===surface,group:'Appearance'})),
    ...appThemes.flatMap(theme=>[
      {id:`apply-theme:${theme.id}`,label:`Apply theme: ${theme.label}`,checked:$appTheme.light===theme.id && $appTheme.dark===theme.id,group:'Appearance'},
      {id:`app-theme-light:${theme.id}`,label:`Light app theme: ${theme.label}`,checked:$appTheme.light===theme.id,group:'Appearance'},
      {id:`app-theme-dark:${theme.id}`,label:`Dark app theme: ${theme.label}`,checked:$appTheme.dark===theme.id,group:'Appearance'},
    ]),
    ...(['system','subtle','on','off'] as const).map(preference=>({id:`motion:${preference}`,label:`Motion: ${preference}`,checked:$motionPreference===preference,group:'Appearance'})),
    ...(['tight','normal','spacious'] as const).map(density=>({id:`density:${density}`,label:`Interface density: ${density}`,checked:(snapshot?.settings.interfaceDensity ?? 'normal')===density,group:'Appearance'})),
    ...(['classic','modern'] as const).map(style=>({id:`tab-style:${style}`,label:`Tab style: ${style}`,checked:(snapshot?.settings.tabStyle ?? 'classic')===style,group:'Appearance'})),
    ...terminalThemes.map(theme=>({id:`terminal-theme:${theme.id}`,label:`Terminal theme: ${theme.label}`,checked:$terminalTheme===theme.id,group:'Appearance'})),
    {id:'contrast-reset',label:'Reset theme contrast',detail:`Current ${$appTheme.contrast}%`,group:'Appearance'},
    {id:'contrast-down',label:'Decrease theme contrast',detail:`${$appTheme.contrast}%`,group:'Appearance',disabled:$appTheme.contrast<=0},
    {id:'contrast-up',label:'Increase theme contrast',detail:`${$appTheme.contrast}%`,group:'Appearance',disabled:$appTheme.contrast>=100},
    {id:'accent-reset',label:'Use theme accent colours',checked:$appTheme.accent === null,group:'Appearance'},
    {id:'tint-reset',label:`Reset surface tint to ${DEFAULT_SURFACE_TINT}%`,detail:`Current ${$surfaceTint}%`,group:'Appearance'},
    {id:'tint-down',label:'Decrease surface tint',detail:`${$surfaceTint}%`,group:'Appearance',disabled:$surfaceTint<=0},
    {id:'tint-up',label:'Increase surface tint',detail:`${$surfaceTint}%`,group:'Appearance',disabled:$surfaceTint>=50},
    {id:'border-opacity-reset',label:`Reset border opacity to ${DEFAULT_BORDER_OPACITY}%`,detail:`Current ${$borderOpacity}%`,group:'Appearance'},
    {id:'border-opacity-down',label:'Decrease border opacity',detail:`${$borderOpacity}%`,group:'Appearance',disabled:$borderOpacity<=0},
    {id:'border-opacity-up',label:'Increase border opacity',detail:`${$borderOpacity}%`,group:'Appearance',disabled:$borderOpacity>=100},
    {id:'pane-appearance-settings',label:'Pane appearance settings',detail:'Active highlight, dimming and inactive opacity',group:'Settings'},
    {id:'inactive-opacity-down',label:'Decrease inactive pane opacity',detail:`${Math.round((snapshot?.settings.inactivePaneOpacity ?? 0.6) * 100)}%`,group:'Appearance',disabled:(snapshot?.settings.inactivePaneOpacity ?? 0.6)<=0.1},
    {id:'inactive-opacity-up',label:'Increase inactive pane opacity',detail:`${Math.round((snapshot?.settings.inactivePaneOpacity ?? 0.6) * 100)}%`,group:'Appearance',disabled:(snapshot?.settings.inactivePaneOpacity ?? 0.6)>=0.9},
    {id:'appearance-detail-settings',label:'Advanced appearance settings',detail:'Accent, contrast, tint and border opacity',group:'Settings'},
    ...(['standard','vim'] as const).map(mode=>({id:`shortcut-mode:${mode}`,label:`Shortcut mode: ${mode}`,checked:(snapshot?.settings.shortcutMode ?? 'standard')===mode,group:'Behaviour'})),
    ...(selectedTask ? [{id:"archive",label:"Archive current chat",group:"Current chat",disabled:selectedTask.status==="running"},
      ...(selectedTask.status==="running" ? [{id:"stop",label:"Stop current chat",group:"Current chat"}] : [])] : []),
  ].map(item=>({...item,disabled:(!item.id.startsWith('sidebar:') && (busy || paletteActionPending)) || ("disabled" in item && item.disabled)})));
  function resetJevPalette(query = '') {
    jevPaletteRequest += 1;
    jevPalette = { query, loading: false };
  }
  function updateJevPaletteQuery(query: string) {
    if (query !== jevPalette.query) resetJevPalette(query);
  }
  async function interpretPaletteCommand(query: string) {
    const normalized = query.trim();
    if (!normalized || palette !== 'controls' || jevPalette.loading) return;
    const candidates = controlItems
      .filter(item => !item.disabled)
      .slice(0, 80)
      .map(item => ({
        id: item.id,
        label: item.label,
        description: [
          'detail' in item ? item.detail : undefined,
          'keywords' in item ? item.keywords : undefined,
          item.group,
        ].filter(Boolean).join(' · ') || null,
      }));
    const request = ++jevPaletteRequest;
    jevPalette = { query: normalized, loading: true };
    try {
      const plan = await bridge.planJevCommand(normalized, candidates);
      if (request !== jevPaletteRequest || palette !== 'controls' || jevPalette.query !== normalized) return;
      const candidate = controlItems.find(item => item.id === plan.candidateId && !item.disabled);
      if (!candidate) throw new Error('System One returned a control that is no longer available.');
      jevPalette = {
        query: normalized,
        loading: false,
        suggestion: {
          candidateId: candidate.id,
          label: candidate.label,
          detail: `System One · ${Math.round(plan.confidence * 100)}% · ${plan.reason}`,
        },
      };
    } catch (reason) {
      if (request !== jevPaletteRequest || palette !== 'controls') return;
      jevPalette = { query: normalized, loading: false, error: `System One unavailable: ${text(reason)}` };
    }
  }
  function closeCommandPalette() {
    resetJevPalette();
    palette = null;
  }
  async function savePaletteSettings(patch: Partial<Settings>) {
    if (paletteActionPending) return;
    paletteActionPending = true;
    error = '';
    notice = 'Saving setting…';
    try {
      const ticket = ++snapshotIssued;
      applySnapshot(await saveSettingsPatch(patch), ticket);
      notice = 'Setting saved.';
    } catch (reason) {
      notice = '';
      error = `Could not save settings: ${text(reason)}`;
    } finally {
      paletteActionPending = false;
    }
  }
  async function selectPalette(id: string) {
    if (palette === "switch") {
      palette = null;
      const [kind,itemId] = id.split(":");
      if (kind === "settings") { routeSettings();
      } else if (kind === "terminal") { routeTerminal(itemId);
      } else if (kind === "draft") {
        const draft = taskDrafts[itemId]; if (draft) openTaskDraft(draft);
      } else if (kind === "task") {
        const task = snapshot?.tasks.find(task=>task.id===itemId);
        if (task?.archived) await archiveTask(task,false); else if (task) routeTaskWorkspace(task);
      } else if (kind === "channel") {
        const channel = availableChannels.find(channel=>channel.id===itemId);
        if (channel) { if (activeWorkspaceKey !== 'all') { if (await switchWorkspace('all')) routeChannel(channel); } else routeChannel(channel); }
      } else if (kind === 'project') {
        const project = projects.find(project=>project.id===itemId);
        if (project) await openProjectWorkspace(project);
      } else {
        const agent = visibleAgents.find(agent=>agent.id===itemId);
        if (agent) { const scope=`agent:${agent.id}` as WorkspaceKey; if(scope===activeWorkspaceKey)openAgent(agent);else await switchWorkspace(scope); }
      }
      return;
    }
    if (id.startsWith('__jev-suggestion:')) {
      const candidateId = id.slice('__jev-suggestion:'.length);
      if (jevPalette.suggestion?.candidateId !== candidateId || !controlItems.some(item => item.id === candidateId && !item.disabled)) {
        jevPalette = { query: jevPalette.query, loading: false, error: 'That System One suggestion is no longer available.' };
        return;
      }
      id = candidateId;
      resetJevPalette(jevPalette.query);
    }
    if (id.startsWith('sidebar:')) { palette = null; setSidebarView(id.slice(8) as SidebarView); return; }
    const settings = snapshot?.settings;
    if (!settings || busy || paletteActionPending) return;
    // Close before starting asynchronous controls so their modal overlay cannot
    // hold the workspace hostage while a settings bridge call is pending.
    closeCommandPalette();
    if (id === "vim-command") { palette=null; openVimCommand(); }
    else if (id === "appearance" || id === "appearance-detail-settings") { palette=null; routeSettings('appearance'); }
    else if (id === "interface-settings" || id === "pane-appearance-settings") { palette=null; routeSettings('interface'); }
    else if (id === "typography-settings") { palette=null; routeSettings('typography'); }
    else if (id === "behaviour-settings") { palette=null; routeSettings('behaviour'); }
    else if (id === "conversation-settings") { palette=null; routeSettings('conversation'); }
    else if (id === "collaboration-settings") { palette=null; routeSettings('collaboration'); }
    else if (id === "environment-secrets") { palette=null; routeSettings('environment'); }
    else if (id === "new-terminal") {palette=null;await newTerminal();}
    else if (id === "autoname") { palette=null; await autonameCurrentPane(); }
    else if (id.startsWith('layout:')) {palette=null;setLayout(id.slice(7) as PaneLayoutPreset);}
    else if (id === 'balance-panes') { palette=null; balanceWorkspacePanes(); }
    else if (id === "tools") await savePaletteSettings({showToolActivity:!settings.showToolActivity});
    else if (id === "reasoning") await savePaletteSettings({showReasoningSummaries:!settings.showReasoningSummaries});
    else if (id === "steer-busy") await savePaletteSettings({busyMessageMode:settings.busyMessageMode==='steer'?'queue':'steer'});
    else if (id === "focus-mouse") await savePaletteSettings({focusFollowsMouse:!settings.focusFollowsMouse});
    else if (id === "active-pane-border") await savePaletteSettings({showActivePaneBorder:!(settings.showActivePaneBorder ?? true)});
    else if (id === "dim-panes") await savePaletteSettings({dimInactivePanes:!(settings.dimInactivePanes ?? true)});
    else if (id === "enter") await savePaletteSettings({sendWithEnter:!settings.sendWithEnter});
    else if (id === "compress-tools") await savePaletteSettings({compressToolCalls:settings.compressToolCalls !== true});
    else if (id === "tint-messages") await savePaletteSettings({tintUserMessages:settings.tintUserMessages !== true});
    else if (id === "show-tab-close") await savePaletteSettings({showTabCloseButtons:settings.showTabCloseButtons === false});
    else if (id === "auto-hide-tabs") await savePaletteSettings({autoHideTabs:settings.autoHideTabs !== true});
    else if (id === "detail") showDetail = !showDetail;
    else if (id.startsWith("scale-")) { if (id === "scale-reset") { scaleQueued = 125; flushScale(); } else queueScale(id === "scale-up" ? 5 : -5); }
    else if (id.startsWith('window-surface:')) await savePaletteSettings({windowSurface:id.slice(15) as 'opaque'|'translucent'|'glass'});
    else if (id.startsWith('apply-theme:')) { palette=null; const theme=id.slice(12) as AppThemeId; setAppTheme('light',theme); setAppTheme('dark',theme); }
    else if (id.startsWith('app-theme-light:')) { palette=null; setAppTheme('light',id.slice(16) as AppThemeId); }
    else if (id.startsWith('app-theme-dark:')) { palette=null; setAppTheme('dark',id.slice(15) as AppThemeId); }
    else if (id.startsWith('motion:')) { palette=null; setMotionPreference(id.slice(7) as MotionPreference); }
    else if (id.startsWith('density:')) await savePaletteSettings({interfaceDensity:id.slice(8) as 'tight'|'normal'|'spacious'});
    else if (id.startsWith('tab-style:')) await savePaletteSettings({tabStyle:id.slice(10) as 'classic'|'modern'});
    else if (id.startsWith('terminal-theme:')) { palette=null; setTerminalTheme(id.slice(15) as TerminalThemeId); }
    else if (id === 'contrast-reset') { palette=null; setAppThemeContrast(0); }
    else if (id === 'contrast-down') { palette=null; setAppThemeContrast($appTheme.contrast - 10); }
    else if (id === 'contrast-up') { palette=null; setAppThemeContrast($appTheme.contrast + 10); }
    else if (id === 'accent-reset') { palette=null; setAppThemeAccent(null); }
    else if (id === 'tint-reset') { palette=null; setSurfaceTint(DEFAULT_SURFACE_TINT); }
    else if (id === 'tint-down') { palette=null; setSurfaceTint($surfaceTint - 5); }
    else if (id === 'tint-up') { palette=null; setSurfaceTint($surfaceTint + 5); }
    else if (id === 'border-opacity-reset') { palette=null; setBorderOpacity(DEFAULT_BORDER_OPACITY); }
    else if (id === 'border-opacity-down') { palette=null; setBorderOpacity($borderOpacity - 5); }
    else if (id === 'border-opacity-up') { palette=null; setBorderOpacity($borderOpacity + 5); }
    else if (id === 'inactive-opacity-down') await savePaletteSettings({inactivePaneOpacity:Math.max(0.1,Math.round(((settings.inactivePaneOpacity ?? 0.6) - 0.05) * 100) / 100)});
    else if (id === 'inactive-opacity-up') await savePaletteSettings({inactivePaneOpacity:Math.min(0.9,Math.round(((settings.inactivePaneOpacity ?? 0.6) + 0.05) * 100) / 100)});
    else if (id.startsWith('shortcut-mode:')) await savePaletteSettings({shortcutMode:id.slice(14) as 'standard'|'vim'});
    else if (id.startsWith("theme:")) await savePaletteSettings({theme:id.slice(6) as "light"|"dark"|"system"});
    else {
      palette = null;
      if (id === "new-task") openTaskComposer();
      if (id === "new-agent") { routeAgentSettings(blankAgent()); }
      if (id === "agents-directory") { directoryQuery='';agentRoute = { kind: 'directory' };routeSettings('agents'); }
      if (id === "new-channel") { channelDraft=blankChannel(); modal="channel"; }
      if (id === 'new-project') editProject();
      if (id === "hosts") modal=id;
      if (id === "appearance") routeSettings();
      if (id === "archive" && selectedTask) await archiveTask(selectedTask);
      if (id === "archived") modal = 'archived';
      if (id === "stop" && selectedTask) await run(()=>bridge.cancelTask(selectedTask.id));
    }
  }
  function editActiveChannel() {
    if(!activeChannel)return;
    if (projectBoardId(activeChannel.id)) { error = 'Project boards are configured in Settings and Projects.'; return; }
    taskMenu=false;channelDraft={...activeChannel,agentIds:[...activeChannel.agentIds],messages:activeChannel.messages};modal='channel';
  }
  async function changeChannelMembership(agentId:string,member:boolean) {
    const channel=activeChannel;if(!channel)return false;
    const agent=visibleAgents.find(agent=>agent.id===agentId);
    const result=await run(()=>bridge.setChannelMembership(channel.id,agentId,member),`${agent?.name??'Agent'} ${member?'joined':'left'} ${channel.name}.`);
    if(result && !member) { channelRecipients[channel.id]=(channelRecipients[channel.id]??[]).filter(id=>id!==agentId);if(selectedChannelId===channel.id)recipients=recipients.filter(id=>id!==agentId); }
    return !!result;
  }
  async function executeChannelCommand(name:string,args:string,original:string) {
    const channel=activeChannel,key=currentDraftKey();if(!channel||!key||busy)return;
    let success=true;
    error="";notice="";
    try {
      if(['members','names','help','admin'].includes(name) && args)throw Error(`/${name} does not take arguments.`);
      if(name==='members'||name==='names') {showDetail=true;notice=`Members: ${channelMentionAgents.map(agent=>agent.name).join(', ')||'None'}`;}
      else if(name==='help') {showDetail=true;notice='Channel commands: /members, /invite @name, /kick @name, /topic text, /admin. Use // to send a literal slash message.';}
      else if(name==='admin')editActiveChannel();
      else if(name==='topic') {if(!args)notice=`Topic: ${channel.description||'No topic set'}`;else success=!!await run(()=>bridge.saveChannel({...channel,description:args==='-'?'':args}),'Channel topic updated.');}
      else if(name==='invite'||name==='kick') {
        if(!args)throw Error(`Usage: /${name} @agent-name`);
        const agent=resolveChannelAgent(args,name==='kick'?channelMentionAgents:visibleAgents);
        success=await changeChannelMembership(agent.id,name==='invite');
      }
      if(success) {clearSentDraft(key,original);slashOpen=false;}
    }catch(reason){error=text(reason);}
  }
  function toggleRecipient(id: string) {
    recipients = recipients.includes(id)
      ? recipients.filter((entry) => entry !== id)
      : [...recipients, id];
  }
  const boardPostRetries = new Map<string, { text: string; requestId: string }>();
  async function stopChannel() {
    if(activeChannel) await run(()=>bridge.stopChannelAgentConversation(activeChannel.id), "Channel stopped.");
  }
  async function configureChannelConversation(enabled:boolean,turnLimit:number) { if(activeChannel) await run(()=>bridge.setChannelAgentConversation(activeChannel.id,enabled,turnLimit)); }
  const channelMentionAgents = $derived(visibleAgents.filter(agent=>activeChannel?.agentIds.includes(agent.id)));
  const channelMentionIds = $derived(mentionedAgentIds(composer, channelMentionAgents));
  const effectiveRecipients = $derived([...new Set([...recipients, ...channelMentionIds])].filter(id=>activeChannel?.agentIds.includes(id)));
  const currentQueuedMessages = $derived(pane === 'channel'
    ? (selectedChannelId ? indexes?.queuedByChannel.get(selectedChannelId) ?? [] : [])
    : (selectedTaskId ? (indexes?.queuedByTask.get(selectedTaskId) ?? []).filter(message => message.origin !== 'steering') : []));
  async function editQueuedMessage(id:string,text:string) { return Boolean(await run(()=>bridge.editQueuedMessage(id,text))); }
  async function removeQueuedMessage(id:string) { await run(()=>bridge.cancelQueuedMessage(id)); }
  async function sendChannel() {
    if (reportUnavailableConnection()) return;
    if (!activeChannel) return;
    const channelKey = `channel:${activeChannel.id}`;
    if (composerPending[channelKey]) return;
    const boardProjectId = activeChannel ? projectBoardId(activeChannel.id) : null;
    if (boardProjectId) {
      if (!canSend) return;
      if (currentAttachments.length) { error = 'Project board notes support text only.'; return; }
      const sentDraft = composer;
      const sentText = promptText(sentDraft);
      const retry = boardPostRetries.get(boardProjectId);
      const requestId = retry?.text === sentText ? retry.requestId : localUuid();
      boardPostRetries.set(boardProjectId, { text: sentText, requestId });
      setComposerPending(channelKey, true);
      try {
        if (await run(() => bridge.postProjectBoardNote(boardProjectId, sentText, requestId), 'Project note posted.')) {
          boardPostRetries.delete(boardProjectId);
          clearSentDraft(channelKey, sentDraft);
        }
      } finally { setComposerPending(channelKey, false); }
      return;
    }
    if (handleSlashSubmit()) return;
    if (!activeChannel || !canSend || !effectiveRecipients.length) { error = "Choose at least one agent to receive this channel message."; return; }
    const channelId = activeChannel.id, sentDraft = composer, agentIds = [...effectiveRecipients], key = channelKey, attachmentIds=currentAttachments.map(item=>item.id);
    const sentText = promptText(sentDraft);
    startOptimisticSend({ kind: 'channel', targetId: channelId, text: sentText, displayText: sentDraft, attachments: [...currentAttachments], recipientIds: agentIds, baselineIds: new Set(activeChannel.messages.map(message => message.id)), baselineQueuedIds: new Set((snapshot?.queuedMessages ?? []).filter(message => message.channelId === channelId).map(message => message.id)) }, () => bridge.sendChannelMessage(channelId, sentText, agentIds, attachmentIds));
    clearSentDraft(key, sentDraft); clearAttachments(key, attachmentIds);
  }
</script>

<svelte:window onkeydown={handleShortcuts} onkeyup={event=>tabIndexModifier=macPlatform?event.metaKey:event.ctrlKey} onblur={()=>{tabIndexModifier=false;cancelPaneFocusChord()}} onpointerdown={dismissMonitterMenu} />

{#if vimCommandOpen}
  <div use:activeModal class="vim-commandbar" role="dialog" aria-label="Monitter Vim command">
    <form onsubmit={event=>{event.preventDefault();submitVimCommand();}}>
      <label><span aria-hidden="true">:</span><input aria-label="Monitter command" bind:this={vimCommandInput} bind:value={vimCommandText} onkeydown={handleVimCommandKeydown} autocomplete="off" spellcheck="false" /></label>
    </form>
    {#if vimCommandError}<p role="alert">{vimCommandError}</p>{/if}
    {#if vimHelpOpen}<ul aria-label="Available Monitter commands">{#each vimCommandHelp as item}<li>{item}</li>{/each}</ul>{/if}
  </div>
{/if}

{#snippet slashMenu()}
  <SlashCommandPalette
    open={!watchingTask && slashOpen && isSlashCommand(composer)}
    items={slashVisibleItems}
    activeIndex={slashIndex}
    loading={slashCommandsLoading}
    error={slashCommandsError}
    disabled={busy}
    onselect={selectSlash}
  />
{/snippet}

{#snippet composerExpandButton()}
  <button type="button" class="composer-expand" aria-label={composerExpanded ? 'Restore composer' : 'Expand composer'} title={composerExpanded ? 'Restore composer' : 'Expand composer'} onclick={toggleComposerExpanded}>
    {#if composerExpanded}<Minimize2 size={15}/>{:else}<Maximize2 size={15}/>{/if}
  </button>
{/snippet}

{#snippet composerEditor(placeholder: string, channel = false)}
  {#if composerExpanded}
    <div class="longform-editor"><RichMarkdownComposer bind:value={composer} {placeholder} oninput={updateSlash} onkeydown={handleExpandedComposerKeydown}/></div>
  {:else if channel}
    <MentionComposer bind:value={composer} agents={channelMentionAgents} oninput={updateSlash} onkeydown={handleComposerKeydown}/>
  {:else}
    <textarea bind:this={composerTextarea} bind:value={composer} use:autoGrowTextarea={composer} rows="1" aria-label="Task message" {placeholder} oninput={(event)=>updateSlash(event.currentTarget.value)} onkeydown={handleComposerKeydown}></textarea>
  {/if}
{/snippet}

{#snippet sidebarChildNodes(parent: Task, depth = 0)}
  {#if depth < 6}
    {#each sidebarChildren.get(parent.id) ?? [] as child (child.id)}
      <div class="sidebar-child-row" style={`--child-depth:${depth}`} data-sidebar-child-id={child.id} data-sidebar-parent-task-id={parent.id}>
        <button class="sidebar-child-select" class:sidebar-running-child={child.status === 'running'} title={`${child.agentName} · ${child.title}`} aria-label={`${child.agentName}: ${child.title}, ${unifiedSubagentStatus(child.status)}`} onclick={() => void routeSidebarChild(parent, child)}>
          {#if child.status === 'running'}<SparkleField active compact contained animation="sparkles" />{/if}
          <span class={`dot ${child.status === 'queued' ? 'running' : child.status}`}></span>
          <span class="chat-copy"><span>{child.title}</span><span class="chat-meta">{child.agentName} · {unifiedSubagentStatus(child.status)}</span></span>
          {#if child.status === 'running'}<span class="sidebar-live-spinner" aria-hidden="true"><LoaderCircle size={14}/></span>{/if}
        </button>
      </div>
      {#if child.task}{@render sidebarChildNodes(child.task, depth + 1)}{/if}
    {/each}
  {/if}
{/snippet}

{#snippet sidebarActiveChildNodes(parent: Task, children: SidebarChildAgent[])}
  {#each children as child (child.id)}
    <div class="sidebar-child-row activity-child-row" data-sidebar-child-id={child.id} data-sidebar-parent-task-id={child.parentTaskId}>
      <button class="sidebar-child-select activity-child-select" class:sidebar-running-child={child.status === 'running'} class:selected={child.task ? child.task.id === (activePaneId === 'main' ? selectedTaskId : paneSelections[activePaneId]) : selectedSubagentId === child.sessionId && selectedTaskId === parent.id} title={`${child.agentName} · ${child.title}`} aria-label={`${child.agentName}: ${child.title}, ${unifiedSubagentStatus(child.status)}`} onclick={() => void routeSidebarChild(activityTasks.find(task => task.id === child.parentTaskId) ?? parent, child)}>
        {#if child.status === 'running'}<SparkleField active compact contained animation="sparkles" />{/if}
        <span class="activity-child-mark" aria-hidden="true">{unifiedSubagentInitials(child.agentName)}</span>
        <span class="activity-child-copy"><span class="activity-child-heading"><strong>{child.title}</strong><span class="activity-child-status"><i></i>{unifiedSubagentStatus(child.status)}</span></span><small>{child.agentName}</small></span>
        {#if child.status === 'running'}<span class="sidebar-live-spinner" aria-hidden="true"><LoaderCircle size={14}/></span>{/if}
      </button>
    </div>
  {/each}
{/snippet}

{#snippet sidebarChat(task: Task, detail = false, recent = false)}
  {@const sortGroup=sidebarView==='activity'?'':sidebarView==='projects'?`project-chats:${task.projectId??'unassigned'}`:`agent-chats:${task.agentId}`}
  {@const agent = visibleAgents.find(item=>item.id===task.agentId)}
  {@const project = snapshot?.projects.find(item=>item.id===task.projectId)}
  {@const activityStyle = detail && sidebarView === 'activity'}
  {@const groupedStyle = !sidebarCompressed && sidebarView !== 'activity'}
  {@const cardStyle = activityStyle || groupedStyle}
  {@const activityAvatar = activityAvatarFor(agent)}
  {@const activityHost = activityStyle ? snapshot?.hosts.find(host => host.id === task.hostId) : null}
  {@const children = sidebarChildren.get(task.id) ?? []}
  {@const activeChildren = cardStyle ? sidebarActiveChildren(task.id) : []}
  <div class="sidebar-task-branch" data-sidebar-task-id={task.id}>
  <div use:sidebarReorder={{group:sortGroup,id:task.id,move:moveSidebar}} class="task-row" class:activity-task={activityStyle} class:grouped-task={groupedStyle} class:sidebar-card-task={cardStyle} class:recent class:current={task.id === (activePaneId==='main'?selectedTaskId:paneSelections[activePaneId])} data-task-id={task.id}>
    {#if task.status === 'running'}<SparkleField active compact contained animation="sparkles" />{/if}
    {#if cardStyle}
      <button class="task-select activity-task-tile" aria-label={`Open chat ${task.title}`} title={task.title} onclick={(event) => routeSidebarTask(task, event.metaKey || event.ctrlKey)} oncontextmenu={(event) => sidebarTaskContextMenu(event, task)}></button>
      <div class="activity-task-content">
        <span class={`activity-avatar ${activityAvatar.tone}`} class:grouped-task-mark={groupedStyle} aria-hidden="true">{@render avatarVisual(agent, groupedStyle ? 14 : 18)}<span class={`activity-status-dot ${task.status}`}></span></span>
        <span class="activity-task-copy">
          <span class="activity-task-title">{task.title}</span>
          <span class="chat-meta activity-task-meta">
            {#if activityStyle}<span class="activity-agent-name" title={project ? `${agent?.name ?? 'Agent'} · ${project.name}` : agent?.name ?? 'Agent'}>{agent?.name ?? 'Agent'}{#if project} · {project.name}{/if}</span>
            {:else if sidebarView === 'projects'}<span class="activity-agent-name">{agent?.name ?? 'Agent'}</span>
            {:else if project}<span class="activity-agent-name" title={project.name}>{project.name}</span>{/if}
            {#if activeChildren.length}<button class="activity-subagents" aria-label={`${collapsedTaskChildren[task.id] ? 'Expand' : 'Collapse'} ${activeChildren.length} active subagents for ${task.title}`} aria-expanded={!collapsedTaskChildren[task.id]} aria-controls={`sidebar-children-${task.id}`} onclick={() => collapsedTaskChildren[task.id] = !collapsedTaskChildren[task.id]}><span aria-hidden="true" class="activity-subagents-sparkle">✦</span>{activeChildren.length}</button>{/if}
            {#if activityHost?.kind === 'ssh'}<span class="activity-host">· {activityHost.name}</span>{/if}
            <span class="activity-time">{relative(task.updatedAt)}</span>
          </span>
        </span>
      </div>
    {:else}
      <button class="task-select" onclick={(event) => routeSidebarTask(task, event.metaKey || event.ctrlKey)} oncontextmenu={(event) => sidebarTaskContextMenu(event, task)} title={task.title}>
        {#if detail}<span class="avatar small" title={agent?.name ?? 'Agent'} aria-label={agent?.name ?? 'Agent'}>{@render avatarVisual(agent, 12)}</span>{/if}
        <span class={`dot ${task.status}`}></span><span class="chat-copy"><span>{task.title}</span>
          {#if detail}<span class="chat-meta">{agent?.name ?? 'Agent'} · {relative(task.updatedAt)}</span>{/if}
        </span>
      </button>
      {#if children.length}<button class="sidebar-child-toggle" aria-label={`${collapsedTaskChildren[task.id] ? 'Expand' : 'Collapse'} subagents for ${task.title}`} aria-expanded={!collapsedTaskChildren[task.id]} aria-controls={`sidebar-children-${task.id}`} onclick={() => collapsedTaskChildren[task.id] = !collapsedTaskChildren[task.id]}><ChevronDown size={12} class={collapsedTaskChildren[task.id] ? 'collapsed' : ''}/></button>{/if}
    {/if}
    <ObserverIndicator names={observedTaskIds.has(task.id) ? observerNames : []} onactivate={cardStyle ? (event) => routeSidebarTask(task, event.metaKey || event.ctrlKey) : undefined}/>
    {#if task.status !== 'running' || cardStyle}
      <div class="chat-actions">
        <button aria-label={`Archive chat ${task.title}`} title="Archive chat" disabled={busy} onclick={()=>archiveTask(task)}><Archive size={12}/></button>
      </div>
    {/if}
    {#if task.status === 'running'}<span class="sidebar-live-spinner" role="img" aria-label="Running"><LoaderCircle size={15}/></span>{/if}
  </div>
  {#if cardStyle && activeChildren.length}
    <div class="sidebar-child-group activity-child-group" id={`sidebar-children-${task.id}`} data-sidebar-children-for={task.id} hidden={collapsedTaskChildren[task.id]}>{@render sidebarActiveChildNodes(task, activeChildren)}</div>
  {:else if !cardStyle && children.length}
    <div class="sidebar-child-group" id={`sidebar-children-${task.id}`} data-sidebar-children-for={task.id} hidden={collapsedTaskChildren[task.id]}>{@render sidebarChildNodes(task)}</div>
  {/if}
  </div>
{/snippet}

{#snippet sidebarChats(tasks: Task[], detail = false, empty = 'No chats yet')}
  {#each tasks.filter(task => sidebarOpenTaskIds.has(task.id)) as task (task.id)}{@render sidebarChat(task, detail)}{/each}
  {@const recentTasks = tasks.filter(task => !sidebarOpenTaskIds.has(task.id))}
  {#if recentTasks.length}
    <div class="recents-divider"><Clock size={12} aria-hidden="true"/>Recents:</div>
    {#each recentTasks as task (task.id)}{@render sidebarChat(task, detail, true)}{/each}
  {/if}
  {#if !tasks.length}<p class="empty-tree">{empty}</p>{/if}
{/snippet}

{#snippet attachmentTools()}
  <div class="attachment-tools"><button class="icon" aria-label="Attach files" title="Attach files, or drop or paste them here" disabled={filesBusy || draftSendPending} onclick={()=>filePicker?.click()}>{#if filesBusy}<LoaderCircle class="spin" size={16}/>{:else}<Paperclip class="composer-paperclip" size={16}/>{/if}</button>{#if filesBusy}<small role="status">Saving attachments…</small>{/if}</div>
  <input class="attachment-input" bind:this={filePicker} type="file" multiple aria-label="Choose attachments" onchange={event=>{const files=Array.from(event.currentTarget.files??[]);event.currentTarget.value='';void attachFiles(files)}}/>
{/snippet}

{#snippet voiceButton()}
  {#if !companionOpen && (nativeRuntime || (isLanBrowser() && !embedded))}
    {#key `${currentDraftKey() ?? ''}:${attachmentScope}`}
      {#if isOwnerRelayBrowser() && mobileNativeSpeechBridge && $mobileSpeechMode==='on-device'}
        <NativeSpeechRecorder contextKey={currentDraftKey() ?? ''} disabled={filesBusy || draftSendPending || !!voiceProcessing[currentDraftKey() ?? '']} ontranscript={(transcript,key)=>appendVoiceTranscript(key,transcript)}/>
      {:else}
        <VoiceRecorder disabled={filesBusy || draftSendPending || !!voiceProcessing[currentDraftKey() ?? '']} onrecorded={processVoiceRecording}/>
      {/if}
    {/key}
  {/if}
{/snippet}

{#snippet voiceStatus()}
  {#if voiceProcessing[currentDraftKey() ?? '']}<small role="status">Transcribing voice…</small>{/if}
  {#if voiceErrors[currentDraftKey() ?? '']}<small class="error" role="alert">{voiceErrors[currentDraftKey() ?? '']}</small>{/if}
{/snippet}

{#snippet avatarVisual(agent: Agent | null | undefined, size = 13)}
  {#if isMonaAgent(agent)}
    <span class="mona-avatar-mark" aria-hidden="true">M</span>
  {:else if avatarSrc(agent)}
    <img src={avatarSrc(agent)!} alt="" />
  {:else}
    <span class="model-avatar-mark"><ProviderIcon provider={agent?.provider ?? 'acp'} model={agent?.model || agent?.acp?.command} {size} /></span>
  {/if}
{/snippet}

{#snippet messageAvatar(agent: Agent | null | undefined)}
  {#if agent}<span class="avatar message-avatar" title={agent.name}>{@render avatarVisual(agent, 12)}</span>{/if}
{/snippet}

{#snippet deliveryStatus(message: OptimisticMessage)}
  <span use:motionView={{key:message.status,y:0,duration:100}} class="delivery-status" data-delivery-status={message.status} role="status" aria-label={message.status === 'sending' ? 'Sending' : message.status === 'sent' ? 'Sent' : 'Not confirmed'} title={message.status === 'sending' ? 'Sending' : message.status === 'sent' ? 'Sent' : 'Not confirmed'}>
    {#if message.status === 'sending'}<LoaderCircle size={13} class="spin" aria-hidden="true"/>{:else if message.status === 'sent'}<Check size={13} aria-hidden="true"/>{:else}Not confirmed{/if}
  </span>
  {#if message.status === 'not-confirmed'}
    {@const retryPending=composerPending[`${message.kind}:${message.targetId}`]}
    <button class="delivery-retry" disabled={retryPending} aria-busy={retryPending} title={retryPending ? 'Waiting for this chat’s pending send or confirmation check' : 'Retry'} onclick={() => retryOptimisticMessage(message.id)}>{retryPending ? 'Waiting…' : 'Retry'}</button>
    {#if message.error}<small class="delivery-error">{message.error}</small>{/if}
  {/if}
{/snippet}

{#snippet sidebarWorkspacePanels(agentId: string)}
  {#each sidebarWorkspaceTabs[agentId] ?? [] as tab (`${tab.kind}:${tab.id}`)}
    <div class="task-row workspace-tab-row" class:current={activeWorkspaceKey === `agent:${agentId}` && selectedSidebarTab?.kind === tab.kind && selectedSidebarTab?.id === tab.id} data-workspace-tab-kind={tab.kind} data-workspace-tab-id={tab.id} data-workspace-agent={agentId}>
      <button class="task-select" disabled={tab.disabled} aria-label={`Open ${tab.title}`} title={tab.title} onclick={() => void openAgentWorkspaceTab(agentId, tab)}>
        <span class="workspace-tab-icon" aria-hidden="true">{#if tab.kind === 'terminal'}<SquareTerminal size={14}/>{:else if tab.kind === 'settings'}<Settings2 size={14}/>{:else if tab.kind === 'draft'}<MessageSquare size={14}/>{:else}<Plus size={14}/>{/if}</span><span>{tab.title}</span>
      </button>
    </div>
  {/each}
{/snippet}

{#snippet agentWaiting(agent: Agent | null | undefined, starting = false, startedAt?: number)}
  <ThinkingStatus active={(embedded ? active : activePaneId === 'main') && !channelTranscriptBuffer.held()} {starting} running={!starting} {startedAt}>
    {#snippet avatar()}{@render messageAvatar(agent)}{/snippet}
  </ThinkingStatus>
{/snippet}

{#snippet paneExpandControl()}
  {#if !mobileSidebar}
  {@const label=focusStep===0?'Expand pane':'Restore pane layout'}
  <button class="icon pane-expand-control" aria-label={label} aria-pressed={focusStep>0} title={focusStep?label:`Expand pane (${modifierLabel}click to fill workspace)`} oncontextmenu={event=>{if(event.ctrlKey){event.preventDefault();expandTab(true)}}} onclick={event=>expandTab(event.metaKey||event.ctrlKey)}>{#if focusStep}<Minimize2 size={15}/>{:else}<MoveDiagonal size={15}/>{/if}</button>
  {/if}
{/snippet}

{#snippet workspaceContext()}
  <div class="workspace-context" data-workspace-context data-workspace-key={activeWorkspaceKey} aria-label={`Current workspace: ${workspaceLabel}`} title={`Workspace: ${workspaceLabel}`}>
    {#if activeWorkspaceKey.startsWith('project:') && activeWorkspaceKey.slice(8) !== 'unassigned'}
      {@const project=projects.find(item=>item.id===activeWorkspaceKey.slice(8))}
      {@const ProjectIcon=project ? projectIconComponent(project.icon) : Folder}
      <ProjectIcon size={16} style={project ? `color:${project.color}` : undefined}/>
    {:else if activeWorkspaceKey === 'project:unassigned'}
      <Folder size={16}/>
    {:else}
      <Activity size={16}/>
    {/if}
  </div>
{/snippet}

{#snippet rightSidebarControl()}
  <button class="icon right-sidebar-control" aria-label={showDetail ? 'Hide right sidebar' : 'Show right sidebar'} title={showDetail ? 'Hide right sidebar' : 'Show right sidebar'} aria-pressed={showDetail} onclick={()=>showDetail=!showDetail}><PanelRight size={16}/></button>
{/snippet}

{#snippet workspaceView()}
  <PaneSurface bind:this={motionWorkspace} active={embedded ? active : activePaneId === 'main'} contentKey={pane+":"+(selectedTaskId??selectedChannelId??selectedGitTaskId??currentDraftId??"")} compactTabs={useCompactTabPicker} autoHideTabs={snapshot?.settings.autoHideTabs === true && !mobileSidebar && !globalOverview} modernTabs={snapshot?.settings.tabStyle === 'modern'} {focusStep} {mobileSidebar} onmetrics={updatePaneMetrics}>
  <section use:conversationMotion={{key:pane+":"+(selectedTaskId??selectedChannelId??selectedGitTaskId??currentDraftId??""),active:embedded?active:activePaneId==='main'}} use:motionView={{key:mobileTabSwipeMotionKey,x:mobileTabSwipeMotionX,y:0,duration:180,opacity:0.9,enabled:mobileTabSwipeMotionKey>0}} use:paneAutoHideTrigger class="workspace" class:compact-tabs={useCompactTabPicker} class:auto-hide-tabs={snapshot?.settings.autoHideTabs === true && !mobileSidebar && !globalOverview} class:tab-revealed={autoHiddenTabsRevealed} class:modern-tabs={snapshot?.settings.tabStyle === 'modern'} class:tab-expanded={focusStep>0} data-expansion={focusStep} ontouchstart={handleMobileTabSwipeStart} ontouchend={handleMobileTabSwipeEnd} ontouchcancel={handleMobileTabSwipeCancel}>
    {#if !globalOverview || mobileSidebar}<header class="topbar" class:overview-nav-only={globalOverview} data-tauri-drag-region>
      {#if mobileSidebar}
        <button class="icon mobile-back" type="button" aria-label="Open chats menu" title="Open chats menu" onclick={()=>{tabPickerOpen=false;backToChats();}}><Menu size={20}/></button>
      {:else}
        {#if activeWorkspaceKey.startsWith('project:')}{@render workspaceContext()}{/if}
      {/if}
      {#if pane === 'task' && selectedTask && !currentDraftId}
        <button class="task-watch-toggle" class:mobile-icon-only={mobileSidebar} aria-label={watchingTask ? 'Open chat' : 'Watch task'} title={watchingTask ? 'Open chat' : 'Watch task'} aria-pressed={watchingTask} onclick={toggleTaskWatch}><Activity size={mobileSidebar ? 20 : 15}/>{#if !mobileSidebar}<span>{watchingTask ? 'Chat' : 'Watch'}</span>{/if}</button>
      {/if}
      {#if !globalOverview}
      <nav class="tabs tab-picker" use:tabStripFade data-tauri-drag-region class:tab-picker-open={tabPickerOpen} class:hide-tab-close={snapshot?.settings.showTabCloseButtons === false} class:show-tab-index={tabIndexModifier && (embedded ? active : activePaneId === 'main')} aria-label="Open tasks" ondragover={tabBarOver} ondrop={tabBarDrop}>
        <button class="tab-picker-trigger" type="button" aria-expanded={tabPickerOpen} aria-controls={`open-tabs-${paneId}`} onclick={()=>tabPickerOpen=!tabPickerOpen}><span>{currentTabLabel}</span><ChevronDown size={15}/></button>
        <div class="tab-picker-list" id={`open-tabs-${paneId}`} aria-label="Open tabs">
        {#each orderedTabs() as tab (`${tab.kind}:${tab.id}`)}
          {#if tab.kind === 'draft'}{@const draft=taskDrafts[tab.id]}{#if draft}
            <div class="tab-entry task-tab" data-tab-kind={tab.kind} data-tab-id={tab.id} class:active={currentDraftId === tab.id}><button class="tab" draggable="false" ondragstart={event=>dragTab(event,'draft',tab.id)} onpointerdown={event=>startTabPointer(event,'draft',tab.id)} onclick={() => selectTabPicker(() => openTaskDraft(draft))}><span class="tab-kind-icon" aria-hidden="true"><MessageSquare size={13}/><span class="tab-shortcut"></span></span><span>{draft.title || 'New chat'}</span></button><span class="tab-status" aria-label="Draft"><span class="dot idle"></span></span><button class="close-tab" aria-label="Close draft" onclick={() => {closeTaskDraft(tab.id);tabPickerOpen=false;}}><X size={12}/></button></div>
          {/if}
          {:else if tab.kind === 'task'}{@const task=snapshot?.tasks.find(item=>item.id===tab.id)}{#if task}
            <div class="tab-entry task-tab" data-tab-kind={tab.kind} data-tab-id={tab.id} data-tab-status={task.status} class:active={selectedTaskId === tab.id}>
              {#if task.status==='running'}<SparkleField active animation={snapshot?.settings.activityAnimation ?? 'sparkles'} mirror contained />{/if}
              <button class="tab" draggable="false" ondragstart={event=>dragTab(event,'task',tab.id)} onpointerdown={event=>startTabPointer(event,'task',tab.id)} aria-pressed={selectedTaskId === tab.id} onclick={() => selectTabPicker(() => openTask(task))} title={task.title}><span class="tab-kind-icon" aria-hidden="true"><MessageSquare size={13}/><span class="tab-shortcut"></span></span><span><AnimatedTitle text={task.title} active={$autonaming[`task:${task.id}`]}/></span></button>

              <button class="edit-tab" aria-label={`Edit name for ${task.title}`} title="Edit name" disabled={busy} onclick={()=>{tabPickerOpen=false;openTask(task);renameTitle=task.title;taskProjectId=task.projectId??'';modal='taskSettings';}}><Pencil size={15}/></button>
              <span class="tab-status" aria-label={`Status: ${task.status}`}><span class={`dot ${task.status}`}></span></span>
              <button class="close-tab" aria-label={`Close tab ${task.title}`} title="Close tab" onclick={() => {closeTaskTab(tab.id);tabPickerOpen=false;}}><X size={12} /></button>
            </div>
          {/if}
          {:else if tab.kind === 'channel'}{@const channel=availableChannels.find(item=>item.id===tab.id)}{#if channel}
            <div class="tab-entry" data-tab-kind={tab.kind} data-tab-id={tab.id} class:active={selectedChannelId===tab.id}><button class="tab" aria-pressed={selectedChannelId===tab.id} draggable="false" ondragstart={event=>dragTab(event,'channel',tab.id)} onpointerdown={event=>startTabPointer(event,'channel',tab.id)} onclick={()=>selectTabPicker(()=>openChannel(channel))}><Radio size={13}/><span><AnimatedTitle text={channel.name} active={$autonaming[`channel:${channel.id}`]}/></span></button>{#if !projectBoardId(channel.id)}<button class="edit-tab" aria-label={`Edit name for ${channel.name}`} title="Edit name" disabled={busy} onclick={()=>{tabPickerOpen=false;openChannel(channel);editActiveChannel();}}><Pencil size={15}/></button>{/if}<button class="close-tab" aria-label={`Close channel tab ${channel.name}`} title="Close tab" onclick={()=>{saveCurrentDraft();openChannelIds=openChannelIds.filter(id=>id!==tab.id);forgetTab(tab);if(selectedChannelId===tab.id)openOverview();collapseTablessPane();tabPickerOpen=false;}}><X size={12}/></button></div>
          {/if}
          {:else if tab.kind === 'terminal'}{@const session=$terminalSessions[tab.id]}{#if session}
            {@const terminalTitle=terminalTabTitle(session,snapshot?.hosts??[])}<div class="tab-entry terminal-tab" data-tab-kind={tab.kind} data-tab-id={tab.id} class:active={pane==='terminal' && selectedTerminalId===tab.id}><button class="tab" draggable="false" ondragstart={event=>dragTab(event,'terminal',tab.id)} onpointerdown={event=>startTabPointer(event,'terminal',tab.id)} aria-pressed={pane==='terminal'&&selectedTerminalId===tab.id} onclick={()=>selectTabPicker(()=>openTerminalTab(tab.id))} title={session.cwd}><span class="tab-kind-icon" aria-hidden="true"><SquareTerminal size={13}/><span class="tab-shortcut"></span></span><span><AnimatedTitle text={terminalTitle} active={$autonaming[`terminal:${session.id}`]}/>{session.status==='exited'?' · exited':''}</span></button><button class="close-tab" aria-label={`Close terminal ${terminalTitle}`} title="Close terminal and end its session" disabled={terminalBusy} onclick={()=>{closeTerminalTab(tab.id);tabPickerOpen=false;}}><X size={12}/></button></div>
          {/if}
          {:else if tab.kind === 'browser'}{@const browser=browserTabs[tab.id]}{#if browser}
            <div class="tab-entry browser-tab" data-tab-kind={tab.kind} data-tab-id={tab.id} class:active={pane==='browser' && selectedBrowserId===tab.id}><button class="tab" draggable="false" ondragstart={event=>dragTab(event,'browser',tab.id)} onpointerdown={event=>startTabPointer(event,'browser',tab.id)} aria-pressed={pane==='browser'&&selectedBrowserId===tab.id} onclick={()=>selectTabPicker(()=>openBrowser(tab.id))} title={browser.url}><span class="tab-kind-icon" aria-hidden="true"><Globe size={13}/><span class="tab-shortcut"></span></span><span>{browser.title || 'Browser'}</span></button><button class="close-tab" aria-label={`Close browser tab ${browser.title}`} title="Close browser tab" onclick={()=>{void closeBrowserTab(tab.id);tabPickerOpen=false;}}><X size={12}/></button></div>
          {/if}
          {:else if tab.kind === 'git'}{@const task=snapshot?.tasks.find(item=>item.id===tab.id)}{#if task}
            <div class="tab-entry git-tab" data-tab-kind={tab.kind} data-tab-id={tab.id} class:active={pane==='git' && selectedGitTaskId===tab.id}><button class="tab" draggable="false" ondragstart={event=>dragTab(event,'git',tab.id)} onpointerdown={event=>startTabPointer(event,'git',tab.id)} aria-pressed={pane==='git'&&selectedGitTaskId===tab.id} onclick={()=>selectTabPicker(()=>openGitReview(task))} title={`Git review · ${task.title}`}><span class="tab-kind-icon" aria-hidden="true"><GitFork size={13}/><span class="tab-shortcut"></span></span><span>Git · {task.title}</span></button><button class="close-tab" aria-label={`Close Git review for ${task.title}`} title="Close Git review" onclick={()=>{closeGitReview(tab.id);tabPickerOpen=false;}}><X size={12}/></button></div>
          {/if}
          {:else if tab.kind === 'empty'}
            <div class="tab-entry" data-tab-kind={tab.kind} data-tab-id={tab.id} class:active={pane==='empty' && selectedEmptyId===tab.id}><button class="tab" aria-pressed={pane==='empty' && selectedEmptyId===tab.id} draggable="false" ondragstart={event=>dragTab(event,'empty',tab.id)} onpointerdown={event=>startTabPointer(event,'empty',tab.id)} onclick={()=>selectTabPicker(()=>{saveCurrentDraft();selectedEmptyId=tab.id;selectedTaskId=null;selectedChannelId=null;selectedTerminalId=null;currentDraftId=null;pane='empty'})}>{#if documents[tab.id]}{#if documents[tab.id].kind==='image'}<ImageIcon size={13}/>{:else if documents[tab.id].kind==='pdf'}<FileIcon size={13}/>{:else if documents[tab.id].kind==='html'}<FileCode size={13}/>{:else}<FileText size={13}/>{/if}<span title={documents[tab.id].path}>{documents[tab.id].title}</span>{:else}<Plus size={13}/><span>New tab</span>{/if}</button><button class="close-tab" aria-label={documents[tab.id] ? `Close document ${documents[tab.id].title}` : 'Close empty tab'} onclick={()=>{closeEmptyTab(tab.id);tabPickerOpen=false;}}><X size={12}/></button></div>
          {:else if tab.kind === 'ideas'}{@const project=snapshot?.projects.find(item=>item.id===tab.id)}{#if project}
            <div class="tab-entry ideas-tab" data-tab-kind="ideas" data-tab-id={tab.id} class:active={pane==='ideas' && selectedIdeaProjectId===tab.id}><button class="tab" aria-pressed={pane==='ideas' && selectedIdeaProjectId===tab.id} onpointerdown={event=>startTabPointer(event,'ideas',tab.id)} onclick={()=>selectTabPicker(()=>openProjectIdeas(project))}><FileText size={13}/><span>Ideas · {project.name}</span></button><button class="close-tab" aria-label={`Close Ideas for ${project.name}`} onclick={()=>closeProjectIdeas(tab.id)}><X size={12}/></button></div>
          {/if}
          {:else if tab.kind === 'settings'}
            <div class="tab-entry settings-tab" data-tab-kind={tab.kind} data-tab-id={tab.id} class:active={pane==='settings'}><button class="tab" aria-pressed={pane==='settings'} draggable="false" ondragstart={event=>dragTab(event,'settings','settings')} onpointerdown={event=>startTabPointer(event,'settings','settings')} title={settingsTabTitle(settingsCategory)} onclick={()=>selectTabPicker(()=>openSettings())}><span class="tab-kind-icon" aria-hidden="true"><Settings2 size={13}/><span class="tab-shortcut"></span></span><span>{settingsTabTitle(settingsCategory)}</span></button><button class="close-tab" aria-label="Close Settings tab" onclick={()=>{closeSettings();tabPickerOpen=false;}}><X size={12}/></button></div>
          {/if}
        {/each}
        {#if pane === "agent" && focusedAgent}<div class="tab-entry active"><button class="tab active" aria-pressed="true"><Bot size={13}/>{focusedAgent.name}</button></div>{/if}
        {#if pane === 'project' && focusedProject}{@const ProjectIcon = projectIconComponent(focusedProject.icon)}<div class="tab-entry active"><button class="tab active" aria-pressed="true"><ProjectIcon size={13} style={`color:${focusedProject.color}`}/>{focusedProject.name}</button></div>{/if}
        </div>
      </nav>
      {#if (pane==='empty' && (embedded || paneIds(layout).length>1)) || (mobileSidebar && ((pane==='task' && selectedTask) || (pane==='channel' && activeChannel)))}
      <div class="top-actions" data-tauri-drag-region>
        {#if pane==='empty' && (embedded || paneIds(layout).length>1)}<button class="icon" aria-label="Close empty pane" title="Close pane" onclick={closeOverview}><X size={16}/></button>{/if}
        {#if mobileSidebar && ((pane==='task' && selectedTask) || (pane==='channel' && activeChannel))}
          {@render rightSidebarControl()}
        {/if}
      </div>
      {/if}
      {/if}
    </header>{/if}
    {#if error && !errorIsQuietDisconnect}<PaneNotice message={error} blocking ondismiss={()=>error=''}/>{/if}
    {#if notice}<PaneNotice message={notice} ondismiss={()=>notice=''}/>{/if}
    {#if !bridge.available}<div class="preview-banner">
        <Command size={14} /> Browser design preview — connect the native app to
        use hosts, agents, and tasks.
      </div>{/if}
    {#if settingsOpen && snapshot}<div class="settings-surface" class:settings-hidden={pane!=='settings'}>
      <SettingsPane settings={snapshot.settings} interfaceScale={activeInterfaceScale} {interfaceScaleViewer} onscale={value=>{ setViewerInterfaceScale(interfaceScaleViewer,value); }} approvalRules={approvalRules} agents={visibleAgents} hosts={snapshot.hosts} revokingRuleId={revokingApprovalRuleId} onrevokeRule={revokeApprovalRule} bind:category={settingsCategory} visible={pane==='settings'&&(!workspaceExpansion||workspaceExpansion===paneId)} active={embedded?active:activePaneId==='main'} {agentEditor} headerActions={paneExpandControl} onsave={savePreference}/>
    </div>{/if}
    {#if !snapshot}<div class="loading">
        <LoaderCircle size={22} /><span>Loading your workspace…</span
        >{#if error}<button onclick={reload}>Try again</button>{/if}
      </div>
    {:else if pane === 'empty' && selectedEmptyId && documents[selectedEmptyId]}
      {@const document=documents[selectedEmptyId]}
      {@const isImage=document.kind==='image'}
      {@const isReport=document.kind==='pdf' || document.kind==='html'}
      {@const eyebrow=isImage ? 'IMAGE' : document.kind==='pdf' ? 'PDF' : document.kind==='html' ? 'HTML REPORT' : 'MARKDOWN DOCUMENT'}
      <section class="markdown-document" class:report-document={isReport} aria-label={`${eyebrow} ${document.title}`}>
        <header><div><p class="eyebrow">{eyebrow}</p><h1>{document.title}</h1><p class="document-path" title={document.path}>{document.path}</p></div><button class="secondary" type="button" disabled={!!documentLoading[selectedEmptyId]} onclick={()=>void loadDocument(selectedEmptyId!)}>Refresh</button></header>
        {#if documentErrors[selectedEmptyId]}<p class="document-error" role="alert">{documentErrors[selectedEmptyId]}</p>{/if}
        {#if documentContents[selectedEmptyId] !== undefined}
          {#if isImage}<div class="image-document-body"><img src={documentContents[selectedEmptyId]} alt={document.title}/></div>
          {:else if isReport}<div class="report-document-body"><iframe src={documentContents[selectedEmptyId]} title={document.title} sandbox={document.kind==='html' ? 'allow-scripts' : ''}></iframe></div>
          {:else}<div class="document-body"><Markdown text={documentContents[selectedEmptyId]} taskId={document.taskId} basePath={document.path}/></div>{/if}
        {:else if documentLoading[selectedEmptyId]}<p class="document-loading">Loading document…</p>{/if}
      </section>
    {:else if pane === 'empty'}<section class="empty-pane" aria-label="Choose pane content"><div class="pane-choices">
      <button class="pane-choice" disabled={busy} onkeydown={handleEmptyChoiceKeydown} onclick={()=>visibleAgents.length?openTaskComposer():routeAgentSettings(blankAgent())}><MessageSquare size={22}/><span>New chat</span></button>
      <button class="pane-choice" disabled={terminalBusy} onkeydown={handleEmptyChoiceKeydown} onclick={newTerminal}>{#if terminalBusy}<LoaderCircle size={22} class="spin"/>{:else}<SquareTerminal size={22}/>{/if}<span>Terminal</span></button>
      <button class="pane-choice" disabled={!nativeRuntime || !bridge.available} onkeydown={handleEmptyChoiceKeydown} onclick={()=>openBrowserTab()}><Globe size={22}/><span>Browser</span></button>
    </div></section>
    {:else if pane === 'terminal' && selectedTerminal}<div class="terminal-surface">{#if !mobileSidebar}<div class="terminal-pane-overlay">{@render paneExpandControl()}</div>{/if}<TerminalPane sessionId={selectedTerminal.id} active={(embedded?active:activePaneId==='main') && !modal && !palette}/></div>
    {:else if pane === 'browser' && selectedBrowser}
      {#key selectedBrowser.id}
        {@const browserId = selectedBrowser.id}
        <BrowserTabPanel tab={selectedBrowser} active={browserPaneVisible} resizing={embedded ? parentBrowserResizing : browserResizeActive} available={nativeRuntime && bridge.available} layoutRevision={browserGeometryRevision} canGoBack={selectedBrowserHistory.canGoBack} canGoForward={selectedBrowserHistory.canGoForward} onLayout={viewport=>void layoutBrowser(browserId,viewport)} onNavigate={url=>void navigateBrowser(browserId,url)} onBack={()=>void browserBack(browserId)} onForward={()=>void browserForward(browserId)} onRefreshState={()=>void refreshBrowserState(browserId)} onReload={()=>void reloadBrowser(browserId)} onUnload={()=>void unloadBrowser(browserId)} onLoadExtension={path=>bridge.browserLoadUnpackedExtension(path)} onClose={()=>void closeBrowserTab(browserId)}/>
      {/key}
    {:else if pane === 'git' && selectedGitTask}
      <section class="git-review-workspace" aria-label={`Git review for ${selectedGitTask.title}`}>
        <div class="git-review-heading"><div><p class="eyebrow">GIT REVIEW</p><h1>{selectedGitTask.title}</h1><p>{selectedGitTask.cwd || 'Task workspace'}</p></div><div class="task-actions">{@render paneExpandControl()}</div></div>
        <GitPane taskId={selectedGitTask.id} probeKey={`${selectedGitTask.hostId}\u001f${selectedGitTask.cwd}`} active={embedded ? active : activePaneId === 'main'}/>
      </section>
    {:else if pane === 'project' && focusedProject}
      {@const ProjectIcon = projectIconComponent(focusedProject.icon)}
      <section class="overview project-overview">
      <div class="overview-head"><div class="overview-expand">{@render paneExpandControl()}</div><div><p class="eyebrow"><ProjectIcon size={13} style={`color:${focusedProject.color}`}/>PROJECT</p><h1>{focusedProject.name}</h1><p>{focusedProject.description || 'A shared project for your agents.'}</p></div>
        <div class="project-overview-actions"><button class="secondary" onclick={()=>routeProjectIdeas(focusedProject)}><FileText size={15}/>Idea List</button><button class="secondary" aria-label={`Edit project ${focusedProject.name}`} onclick={()=>editProject(focusedProject)}><Settings2 size={15}/>Edit project</button><button class="primary" onclick={()=>routeProjectDraft(focusedProject.id)}><Plus size={16}/>New chat</button></div>
      </div>
      {#if focusedProject.workspaces.length}<dl class="project-folders">{#each focusedProject.workspaces as workspace}<div><dt><HardDrive size={13}/>{snapshot.hosts.find(host=>host.id===workspace.hostId)?.name ?? 'Host'}</dt><dd>{workspace.cwd}</dd></div>{/each}</dl>{/if}
      <div class="agent-chats">{#each scopedActivityTasks.filter(task=>task.projectId===focusedProject.id) as task (task.id)}<button class="overview-task" onclick={()=>openTask(task)}><span class={`dot ${task.status}`}></span><div><b>{task.title}</b><small>{visibleAgents.find(agent=>agent.id===task.agentId)?.name ?? 'Agent'} · {task.provider} · {relative(task.updatedAt)}</small></div></button>{:else}<p class="hint">No chats yet. Choose any agent to start working on this project.</p>{/each}</div>
    </section>
    {:else if pane === "agent" && focusedAgent}<section class="overview">
        <div class="overview-head"><div class="overview-expand">{@render paneExpandControl()}</div><div><p class="eyebrow">AGENT · {focusedAgent.provider}</p><h1>{focusedAgent.name}</h1><p>{focusedAgent.description}</p></div>
          <button class="primary" onclick={()=>openTaskComposer(null,focusedAgent.id)}><Plus size={16}/>New chat</button></div>
        <div class="agent-chats">{#each visibleTasks.filter(task=>task.agentId===focusedAgent.id && !task.archived) as task}<button class="overview-task" onclick={()=>openTask(task)}><span class={`dot ${task.status}`}></span><div><b>{task.title}</b><small>{relative(task.updatedAt)}</small></div></button>{:else}<p class="hint">No chats yet. Start one with {focusedAgent.name}.</p>{/each}</div>
      </section>
    {:else if pane === "overview" || (pane === "task" && !selectedTask && !currentTaskDraft) || (pane === "channel" && !activeChannel) || (pane === 'project' && !focusedProject) || (pane==='terminal' && !selectedTerminal)}<section
        class="overview dashboard-overview"
      >
        <div class="overview-head">
          <div>
            <p class="eyebrow">WORKSPACE · {workspaceLabel}</p>
            {#if !embedded}<div class="workspace-health" role="status" title="Connection reflects the latest workspace refresh; counts cover all saved agents and active tasks.">
              {#if !isOwnerRelayBrowser()}
                <span class="connection-light" class:connected={workspaceConnected===true} aria-hidden="true"></span>
                <span>{!bridge.available?'Preview only':workspaceConnected===true?'Connected':workspaceConnected===false?'Connection unavailable':'Connecting…'}</span>
              {/if}
              <span>{visibleAgents.length} {visibleAgents.length===1?'agent':'agents'} · {visibleTasks.filter(task=>task.status==='running'&&!task.archived).length} running</span>
            </div>{/if}
            <h1>
              {visibleAgents.length
                ? "Everything in motion."
                : "Start with one agent."}
            </h1>
            <p>
              {visibleAgents.length
                ? "Tasks stay with the agent, host and folder that started them."
                : "Create a Codex agent, choose where it works, then give it a task."}
            </p>
          </div>
          <div class="overview-create-actions"><button
            class="primary"
            onclick={() =>
              visibleAgents.length
                ? openTaskComposer()
                : routeAgentSettings(blankAgent())}
            ><Plus size={16} />{visibleAgents.length
              ? "New chat"
              : "Create agent"}</button
          >
          <button class="secondary" disabled={terminalBusy} onclick={newTerminal}>
            {#if terminalBusy}<LoaderCircle size={16} class="spin" />{:else}<SquareTerminal size={16} />{/if}
            New terminal
          </button><button class="secondary" disabled={!nativeRuntime || !bridge.available} onclick={()=>openBrowserTab()}><Globe size={16}/>New browser</button></div>
        </div>
        {#if !snapshot.hosts.length || !visibleAgents.length}<section
            class="onboarding"
          >
            <div class="onboard-number">01</div>
            <div>
              <h2>
                {snapshot.hosts.length
                  ? "Create your first agent"
                  : "Connect this Mac"}
              </h2>
              <p>
                {snapshot.hosts.length
                  ? "Codex is ready for local work. Give your agent a clear purpose and folder."
                  : "Monitter uses your existing Codex sign-in and CLI. It does not copy credentials or alter your setup."}
              </p>
              <button
                class="secondary"
                onclick={() =>
                  !snapshot!.hosts.length
                    ? ((hostDraft = blankHost()), (modal = "host"))
                    : routeAgentSettings(blankAgent())}
                >{snapshot.hosts.length
                  ? "Create Codex agent"
                  : "Add local host"}</button
              >
            </div>
          </section>{/if}
        <div class="overview-grid">
          {#each [["error", "Needs attention", "Nothing needs you."], ["running", "Running", "No agents are working."], ["idle", "Ready", "No chats are waiting."], ["completed", "Finished", "Nothing has finished yet."]] as [status, label, empty]}{@const tasks =
              scopedTasks.filter((task) => task.status === status)}
            <section class="status-group" data-status={status} class:attention={status === "error" && tasks.length > 0}>
              <header>
                <h2>{label}</h2>
                <span>{tasks.length}</span>
              </header>
              {#if tasks.length}{#each tasks as task}<button
                    class="overview-task"
                    onclick={() => openTask(task)}
                    ><span class={`dot ${task.status}`}></span>
                    <div>
                      <b>{task.title}</b><small
                        >{visibleAgents.find(
                          (agent) => agent.id === task.agentId,
                        )?.name ?? "Unknown agent"} · {task.provider}</small
                      >
                    </div>
                    <span>{relative(task.updatedAt)}</span></button
                  >{/each}{:else}<p>{empty}</p>{/if}
            </section>{/each}
        </div>
      </section>
    {:else if pane === "channel" && activeChannel}<section class="task-layout" class:detail-hidden={!showDetail || compactDetail} class:compact-detail={compactDetail}>
        {#if !mobileSidebar}<div class="conversation-head task-heading pane-task-header">
          <span class="avatar task-header-avatar" aria-label="Group chat"><Radio size={18}/></span>
          <h1 title={activeChannel.description || undefined}><AnimatedTitle text={activeChannel.name} active={$autonaming[`channel:${activeChannel.id}`]}/></h1>
          <div class="task-actions">
            {#if !projectBoardId(activeChannel.id)}<div class="task-overflow">
              <button bind:this={taskMenuAnchor} class="icon" aria-label="Channel actions" aria-haspopup="menu" aria-expanded={taskMenu} onclick={()=>taskMenu=!taskMenu}><MoreHorizontal size={17}/></button>
              {#if taskMenu && taskMenuAnchor}<div use:floating={{anchor:taskMenuAnchor}} class="task-menu floating-panel" role="menu" aria-label="Channel actions">
                <button role="menuitem" onclick={editActiveChannel}><Settings2 size={15}/>Edit channel</button>
              </div>{/if}
            </div>{/if}
            {@render paneExpandControl()}
            {@render rightSidebarControl()}
          </div>
          </div>
        {/if}
        <section class="conversation">
        {#key activeChannel.id}<ChannelTranscriptPane
          channelId={activeChannel.id}
          messages={displayedChannelTranscript.messages}
          getChannelMessages={projectBoardId(activeChannel.id) ? undefined : bridge.getChannelMessages}
          active={embedded ? active : activePaneId === 'main'}
          pendingUpdates={channelTranscriptBuffer.pendingUpdates()}
          onfollowchange={handleChannelFollowChange}
          resetKey={`channel:${activeChannel.id}:${scrollRevision}`}>
              {#snippet children(message, index, previous)}
              {#if !previous || chatDay(message.createdAt) !== chatDay(previous.createdAt)}<ChatDateDivider at={message.createdAt}/>{/if}
              <article
                class:user={message.role === "user"}
                class:tinted={message.role === "user" && displayedChannelTranscript.tintUserMessages}
                class="message"
                data-channel-message-id={message.id}
                data-live-entry={message.role==='assistant'}
              >
                <MessageMeta name={message.role === "user" ? "You" : (message.authorName ?? displayedChannelTranscript.agents.find(a => a.id === message.agentId)?.name ?? "Agent")} createdAt={message.createdAt}>
                  {#snippet avatar()}{@render messageAvatar(displayedChannelTranscript.agents.find(agent=>agent.id===message.agentId))}{/snippet}
                  {#if displayedChannelTranscript.confirmedDeliveryIds[message.id]}<span class="delivery-status" data-delivery-status="sent" role="status" aria-label="Sent" title="Sent"><Check size={13} aria-hidden="true"/></span>{/if}
                </MessageMeta>
                <Markdown text={message.text} taskId={message.taskId ?? undefined} preserveLineBreaks={message.role==='user'}/><AttachmentList attachments={message.attachments ?? []}/>
              </article>{/snippet}
              {#snippet footer()}
              {#each displayedChannelTranscript.optimisticMessages as message, index (message.id)}
                {#if index === 0 ? !displayedChannelTranscript.messages.length || chatDay(message.createdAt) !== chatDay(displayedChannelTranscript.messages.at(-1)!.createdAt) : chatDay(message.createdAt) !== chatDay(displayedChannelTranscript.optimisticMessages[index - 1].createdAt)}<ChatDateDivider at={message.createdAt}/>{/if}
                <article class="message user optimistic-message" data-delivery-status={message.status}>
                  <MessageMeta name="You" createdAt={message.createdAt}>{@render deliveryStatus(message)}</MessageMeta>
                  <Markdown text={message.displayText} preserveLineBreaks/><AttachmentList attachments={message.attachments}/>
                </article>
              {/each}
              {#each displayedChannelTranscript.waiting as waiting}
                {@render agentWaiting(displayedChannelTranscript.agents.find(agent=>agent.id===waiting.agentId), waiting.starting)}
              {/each}
                {#if !displayedChannelTranscript.messages.length && !displayedChannelTranscript.optimisticMessages.length}<div class="blank-conversation">
                  <MessageSquare size={24} />
                  <h2>{projectBoardId(activeChannel.id) ? 'Start this project board' : 'Start this channel'}</h2>
                  <p>{projectBoardId(activeChannel.id) ? 'Leave a coordination note. Project agents see recent notes on their next turn and can check for updates while working.' : 'Pick the agents who should receive your message. Each gets an explicit linked task.'}</p>
                </div>{/if}
              {/snippet}
        </ChannelTranscriptPane>{/key}
        {#if channelTranscriptBuffer.held() && channelLiveErrors.length}<div class="live-channel-status" aria-live="polite">
          {#each channelLiveErrors as task}<p class="live-transcript-notice" role="status">{(events.filter(event=>event.taskId===task.id&&event.kind==='error').at(-1)?.detail || 'A channel task stopped with an error.').slice(0, 500)}</p>{/each}
        </div>{/if}
        <QueuedMessages messages={currentQueuedMessages} agents={visibleAgents} tasks={visibleTasks} {busy} onremove={removeQueuedMessage} onedit={editQueuedMessage}/>
        <ApprovalDock authoritativeRequests={snapshot?.approvalRequests} requests={channelPendingApprovals} disabled={busy} resolvingId={resolvingApprovalId} onresolve={resolveApproval} oninput={resolveInput}/>
        {#if !composerExpanded && !projectBoardId(activeChannel.id)}{@render slashMenu()}{/if}
        <dialog open role={composerExpanded ? 'dialog' : 'group'} class="composer" class:expanded={composerExpanded} aria-label={composerExpanded ? 'Expanded channel composer' : 'Channel composer'} use:fileDrop use:composerDialogLifecycle onkeydown={(event)=>{if(composerExpanded && event.key==='Escape' && !event.defaultPrevented){event.preventDefault();void toggleComposerExpanded();}}}>
          {#if composerExpanded}<span class="composer-longform-hint">Markdown · Enter for a new paragraph · ⌘/Ctrl+Enter to send</span>{/if}
          {#if composerExpanded && !projectBoardId(activeChannel.id)}{@render slashMenu()}{/if}
          <div class="composer-box">
          {#if composerExpanded || composerMultiline}{@render composerExpandButton()}{/if}
          {#if !projectBoardId(activeChannel.id)}<AttachmentList attachments={currentAttachments} onremove={filesBusy?undefined:removeAttachment}/>{/if}
          <div class="composer-input-row" use:watchComposerLines>
            {#if !projectBoardId(activeChannel.id)}{@render attachmentTools()}{/if}
            {@render composerEditor(projectBoardId(activeChannel.id) ? 'Write a project coordination note…' : 'Message this channel… Use @ to mention an agent', true)}
            <div class="composer-actions">{#if !projectBoardId(activeChannel.id)}{@render voiceButton()}{/if}{#if activeChannelTasks.length}<button class="danger composer-control" aria-label="Stop channel tasks" title={activeChannelStarting ? "Starting channel — stop" : "Stop channel tasks"} onclick={stopChannel}>{#if activeChannelStarting}<LoaderCircle class="spin" size={15}/>{:else}<Square size={15}/>{/if}</button>{/if}<button class="primary composer-control" aria-label={composerPending[`channel:${activeChannel.id}`] ? "Starting channel message" : "Send channel message"} title={composerPending[`channel:${activeChannel.id}`] ? "Starting…" : "Send"} disabled={composerPending[`channel:${activeChannel.id}`] || !canSend} onclick={sendChannel}>{#if composerPending[`channel:${activeChannel.id}`]}<LoaderCircle class="spin" size={15}/>{:else}<CornerDownLeft size={16}/>{/if}</button></div>
          </div>
          </div>
          <div class="composer-footer">
            {#if !projectBoardId(activeChannel.id)}{@render voiceStatus()}
            <div class="recipient-picker">
              <span>Send to</span
              >{#each visibleAgents.filter( (a) => activeChannel.agentIds.includes(a.id), ) as agent}<button
                  class:selected={effectiveRecipients.includes(agent.id)}
                  aria-pressed={effectiveRecipients.includes(agent.id)}
                  disabled={channelMentionIds.includes(agent.id)}
                  title={channelMentionIds.includes(agent.id) ? "Mentioned in this message. Remove the @mention to deselect." : `Send to ${agent.name}`}
                  onclick={() => toggleRecipient(agent.id)}>{agent.name}</button
                >{/each}
            </div>{:else}<p class="hint">Private project notes · no agent is woken by posting</p>{/if}
          </div>
        </dialog>
      </section>
      {#if compactDetail && showDetail}<button class="detail-backdrop" aria-label={projectBoardId(activeChannel.id) ? 'Dismiss project board details' : 'Dismiss channel members'} onclick={()=>showDetail=false}></button>{/if}
      <aside use:motionView={{key:String(showDetail),enabled:showDetail,x:12,y:0,duration:180,opacity:0.4}} class="run-detail channel-members" class:closed={!showDetail} aria-label={projectBoardId(activeChannel.id) ? 'Project board details' : 'Channel members'}>
        <SidebarResize side="right"/>
        {#if projectBoardId(activeChannel.id)}<div class="board-detail"><h2>Project board</h2><p>Notes are visible to you and agents working on this project. Agents receive recent notes at turn start and can check again through Monitter MCP. Posts do not start a new agent turn.</p></div>{:else}<ChannelMembers channel={activeChannel} agents={visibleAgents} hosts={snapshot.hosts} tasks={visibleTasks} {busy} onmembership={changeChannelMembership} onadmin={editActiveChannel} onconversation={configureChannelConversation} onstopconversation={stopChannel} onclose={()=>showDetail=false}/>{/if}
      </aside>
      </section>
    {:else if startingTaskDraft}
      <StartingTaskPane title={startingTaskDraft.title} agentName={taskFormAgent?.name ?? 'agent'} messages={optimisticMessages.filter(message=>message.kind==='draft'&&message.targetId===currentDraftId)} bind:composer bind:textarea={startingTaskTextarea} showHeader={!mobileSidebar} oncomposer={updateSlash} onkeydown={handleComposerKeydown}>
        {#snippet avatar()}<span class="avatar task-header-avatar" aria-label={taskFormAgent?.name ?? 'Agent'}>{@render avatarVisual(taskFormAgent,18)}</span>{/snippet}
        {#snippet expand()}{@render paneExpandControl()}{/snippet}
      </StartingTaskPane>
    {:else if currentTaskDraft}
      <section class="draft-layout" aria-label="New chat draft">
        <div class="draft-content">
          <div class="draft-intro"><div class="draft-expand">{@render paneExpandControl()}</div>
            <p class="eyebrow">NEW CHAT</p>
            <h1>What would you like to work on?</h1>
            <p>Ask a question, explore a project, or describe a change. Your agent starts when you send.</p>
          </div>
          <div class="draft-options form-grid">
            <label>Agent<DraftPicker bind:this={agentPicker} options={draftAgentOptions} bind:value={taskAgentId} ariaLabel="Agent" placeholder="Choose an agent" searchPlaceholder="Search agents…" onchange={routeChangedDraft} onselect={focusProjectPicker} disabled={draftSendPending || filesBusy || !!currentTaskDraft.createdTaskId} /></label>
            <label>Project<DraftPicker bind:this={projectPicker} options={draftProjectOptions} bind:value={taskProjectId} ariaLabel="Project" placeholder="No project" searchPlaceholder="Search projects…" onchange={routeChangedDraft} onselect={focusComposerTextarea} disabled={draftSendPending || filesBusy || !!currentTaskDraft.createdTaskId} /></label>
          </div>
          {#if taskFormAgent && !taskProjectId}<label class="task-workspace-editor"><span><Folder size={13}/>Working folder</span><div><input aria-label="Working folder" bind:value={taskCwd} placeholder={inheritedTaskCwd || '/path/to/project'} disabled={draftSendPending || !!currentTaskDraft.createdTaskId}/>{#if nativeRuntime && snapshot.hosts.find(host=>host.id===taskFormAgent.hostId)?.kind === 'local'}<button class="icon" aria-label="Browse working folder" title="Choose folder" disabled={draftSendPending || !!currentTaskDraft.createdTaskId} onclick={browseTaskFolder}><Folder size={15}/></button>{/if}</div></label>{:else if taskFormAgent}<p class="task-workspace-preview"><Folder size={13}/><span><b>{snapshot.hosts.find(host=>host.id===taskFormAgent.hostId)?.name ?? 'Host'}</b><code>{taskFormCwd}</code></span></p>{/if}
          {#each optimisticMessages.filter(message => message.kind === 'draft' && message.targetId === currentDraftId) as message (message.id)}
            <article class="message user optimistic-message" data-delivery-status={message.status}>
              <MessageMeta name="You" createdAt={message.createdAt}>{@render deliveryStatus(message)}</MessageMeta>
              <Markdown text={message.displayText} preserveLineBreaks/><AttachmentList attachments={message.attachments}/>
            </article>
          {/each}
          {#if !composerExpanded}{@render slashMenu()}{/if}
          <dialog open role={composerExpanded ? 'dialog' : 'group'} class="composer draft-composer" class:expanded={composerExpanded} aria-label={composerExpanded ? 'Expanded new chat composer' : 'New chat composer'} use:fileDrop use:composerDialogLifecycle onkeydown={(event)=>{if(composerExpanded && event.key==='Escape' && !event.defaultPrevented){event.preventDefault();void toggleComposerExpanded();}}}>
            {#if composerExpanded}<span class="composer-longform-hint">Markdown · Enter for a new paragraph · ⌘/Ctrl+Enter to send</span>{/if}
            {#if composerExpanded}{@render slashMenu()}{/if}
            <div class="composer-box">
            {#if composerExpanded || composerMultiline}{@render composerExpandButton()}{/if}
            <AttachmentList attachments={currentAttachments} onremove={filesBusy?undefined:removeAttachment}/>
            <div class="composer-input-row" use:watchComposerLines>
              {@render attachmentTools()}
              {@render composerEditor('Describe what you want this agent to do…')}
              <div class="composer-actions">{@render voiceButton()}<button class="primary composer-control" aria-label={composerPending[`draft:${currentDraftId}`] ? "Starting task" : "Send task message"} title={composerPending[`draft:${currentDraftId}`] ? "Starting…" : "Send"} disabled={composerPending[`draft:${currentDraftId}`] || !canSend || !taskAgentId} onclick={send}>{#if composerPending[`draft:${currentDraftId}`]}<LoaderCircle class="spin" size={15}/>{:else}<CornerDownLeft size={16}/>{/if}</button></div>
            </div>
            </div>
      <div class="composer-footer"><div class="composer-left">{@render voiceStatus()}{#if taskFormAgent}<AccessPicker provider={taskFormAgent.provider} sandbox={draftSandbox} disabled={draftSendPending||filesBusy} onchange={changeSandbox}/>{/if}</div><div class="composer-right"><ModelPicker target={currentTaskDraft.createdTaskId?{taskId:currentTaskDraft.createdTaskId}:{agentId:taskAgentId,projectId:taskProjectId||null,codexHome:taskFormAgent?.provider==='codex'?taskFormAgent.codexHome??null:null}} settings={draftModelSettings} fallbackModel={taskFormAgent?.model??''} disabled={draftSendPending||filesBusy} jevMode={!taskFormAgent?.jevRouting || taskFormAgent.jevRouting === 'inherit' ? snapshot?.settings.systemOneRouting ?? 'off' : taskFormAgent.jevRouting} onchange={changeModel}/></div></div>
          </dialog>
          <div class="suggestions" aria-label="Suggestions">
            <button onclick={()=>{composer='Review this project and suggest the next concrete step.'; updateSlash(composer);}}>Review this project</button>
            <button onclick={()=>{composer='Investigate the current issue and report what you find.'; updateSlash(composer);}}>Investigate an issue</button>
            <button onclick={()=>{composer='Plan the implementation before making changes.'; updateSlash(composer);}}>Plan work</button>
          </div>
          <details class="draft-advanced">
            <summary>Chat options</summary>
            <div class="form-grid">
              <label>Task title <span class="optional">Optional</span><input aria-label="Task title" bind:value={taskTitle} disabled={busy || !!currentTaskDraft.createdTaskId} placeholder="Named from your first message"/></label>
              <label>Existing native session ID <span class="optional">Optional</span><input aria-label="Existing native session ID" bind:value={taskNativeSessionId} disabled={busy || !!currentTaskDraft.createdTaskId} placeholder="Resume an idle native session"/></label>
            </div>
          </details>
          {#if taskParentId}<p class="hint">Delegated from {visibleTasks.find(task=>task.id===taskParentId)?.title ?? 'the selected task'}.</p>{/if}
        </div>
      </section>
    {:else if pane === 'ideas' && selectedIdeaProject}<div class="idea-list-surface">{#key `${selectedIdeaProject.id}:${ideaDraftKeys[selectedIdeaProject.id] ?? selectedIdeaProject.id}`}<IdeaListPane project={selectedIdeaProject} draftKey={ideaDraftKeys[selectedIdeaProject.id] ?? selectedIdeaProject.id} onsaving={value => ideaSaving = value} onUpdate={next => applySnapshot(next, ++snapshotIssued)}/>{/key}</div>
    {:else if selectedTask}<section class="task-layout" class:watch-layout={watchingTask} class:detail-hidden={watchingTask || !showDetail || compactDetail} class:compact-detail={compactDetail}>
        {#snippet detailTabs()}<div class="detail-tabs" role="tablist" aria-label="Task detail views">
          <div class="detail-tab-entry" class:active={detailTab==='run'}><button class="detail-tab" role="tab" aria-selected={detailTab==='run'} onclick={()=>detailTab='run'}>Details</button></div>
          <div class="detail-tab-entry" class:active={detailTab==='timeline'}><button class="detail-tab" role="tab" aria-selected={detailTab==='timeline'} onclick={()=>detailTab='timeline'}>Timeline</button></div>
          <div class="detail-tab-entry" class:active={detailTab==='approvals'}><button class="detail-tab" role="tab" aria-selected={detailTab==='approvals'} onclick={()=>detailTab='approvals'}>Approvals</button></div>
          <div class="detail-tab-entry" class:active={detailTab==='subagents'}><button class="detail-tab" role="tab" aria-selected={detailTab==='subagents'} onclick={()=>detailTab='subagents'}>Subagents <span>{taskSubagents.length}</span></button></div>
        </div>{/snippet}
        {#snippet taskQueuedMessages()}
          <QueuedMessages messages={currentQueuedMessages} agents={visibleAgents} tasks={visibleTasks} {busy} onremove={removeQueuedMessage} onedit={editQueuedMessage}/>
        {/snippet}
        {#snippet taskComposer()}
          <ApprovalDock authoritativeRequests={snapshot?.approvalRequests} taskId={selectedTask.id} requests={pendingApprovalRequests} disabled={busy} resolvingId={resolvingApprovalId} onresolve={resolveApproval} oninput={resolveInput}/>
          {#if !(watchingTask && pendingApprovalRequests.some(request => request.input))}
          {#if !composerExpanded}{@render slashMenu()}{/if}
          <dialog open role={composerExpanded ? 'dialog' : 'group'} class="composer" class:expanded={composerExpanded} aria-label={composerExpanded ? 'Expanded task composer' : 'Task composer'} use:fileDrop use:composerDialogLifecycle onkeydown={(event)=>{if(composerExpanded && event.key==='Escape' && !event.defaultPrevented){event.preventDefault();void toggleComposerExpanded();}}}>
            {#if composerExpanded}<span class="composer-longform-hint">Markdown · Enter for a new paragraph · ⌘/Ctrl+Enter to send</span>{/if}
            {#if composerExpanded}{@render slashMenu()}{/if}
            <div class="composer-box">
            {#if composerExpanded || composerMultiline}{@render composerExpandButton()}{/if}
            <AttachmentList attachments={currentAttachments} onremove={filesBusy?undefined:removeAttachment}/>
            <div class="composer-input-row" use:watchComposerLines>
              {@render attachmentTools()}
              {@render composerEditor(`Message ${selectedAgent?.name ?? 'agent'}…`)}
              <div class="composer-actions">{@render voiceButton()}{#if selectedTask.status === "running"}<button class="danger composer-control" aria-label="Stop current task" title="Stop current task" onclick={() => run(() => bridge.cancelTask(selectedTask.id), "Stopping task…")}><Square size={15}/></button>{/if}<button class="primary composer-control" aria-label="Send task message" title={selectedTask.status==='running' ? (snapshot?.settings.busyMessageMode==='steer'?'Send follow-up (steer if supported, otherwise queue)':'Queue message') : 'Send'} disabled={composerPending[`task:${selectedTask.id}`] || !canSend} onclick={send}>{#if composerPending[`task:${selectedTask.id}`]}<LoaderCircle class="spin" size={15}/>{:else}<CornerDownLeft size={16}/>{/if}</button></div>
            </div>
            <ContextUsageBar usage={selectedTaskContextUsage}/>
            </div>
            <div class="composer-footer">
              <div class="composer-left">{@render voiceStatus()}<AccessPicker provider={selectedTask.provider} sandbox={selectedTask.sandbox} disabled={busy||(selectedTask.status==='running' && selectedTask.provider!=='codex')} appliesNextTurn={selectedTask.status==='running' && selectedTask.provider==='codex'} onchange={changeSandbox}/></div>
              <SessionCost task={selectedTask} clearedAt={messages.findLast(contextCleared)?.createdAt ?? null}
                read={id => bridge.getUsageOverview('cache-only', id)}/>
              <div class="composer-right">
                <ModelPicker target={{taskId:selectedTask.id,codexHome:selectedTask.provider==='codex'?selectedTask.codexHome??null:null}} settings={selectedTask.modelSettings??null} fallbackModel={selectedTask.model} disabled={busy||(selectedTask.status==='running' && selectedTask.provider!=='codex')} appliesNextTurn={selectedTask.status==='running' && selectedTask.provider==='codex'} jevMode={!selectedAgent?.jevRouting || selectedAgent.jevRouting === 'inherit' ? snapshot?.settings.systemOneRouting ?? 'off' : selectedAgent.jevRouting} onchange={changeModel}/>
              </div>
            </div>
          </dialog>
          {/if}
        {/snippet}
        {#snippet subagentDock()}
          {#if activeTaskSubagents.length}
            <div class="subagent-dock" data-subagent-count={activeTaskSubagents.length}>
              {#key subagentLifecycleRevision}<UnifiedSubagentVisor items={activeTaskSubagents} selectedId={selectedSubagentId} open={subagentVisorOpen} idPrefix={`${paneId}-subagent-visor`} transcriptLoading={selectedSubagentId ? !!subagentTranscriptLoading[selectedSubagentId] : false} transcriptError={selectedSubagentId ? subagentTranscriptErrors[selectedSubagentId] ?? '' : ''} onselect={inspectSubagent} onopenchange={(open) => subagentVisorOpen = open}/>{/key}
            </div>
          {/if}
        {/snippet}
        {#if watchingTask}
          <div class="task-watch" data-testid="task-watch">
            <div class="watch-scroll"><WatchPane task={selectedTask} {snapshot} {goal} {goalNote} {goalError} mobile={mobileSidebar} onOpenSubagent={id => { const member=taskSubagents.find(item => item.id===id); if(member)inspectSubagent(member); }}/>
              {#if watchExchange}<section class="watch-delivery" aria-label="Watch interjection exchange"><strong>Interjection</strong><p>{watchExchanges[selectedTask.id].text}</p><p role="status">{watchExchange.status}</p>{#if watchExchange.response}<Markdown text={watchExchange.response.text} taskId={selectedTask.id}/>{/if}</section>{/if}
              {#each taskOptimisticMessages as message (message.id)}<div class="watch-delivery"><p>{message.displayText}</p>{@render deliveryStatus(message)}</div>{/each}
              {@render taskQueuedMessages()}
            </div>
            <div class="watch-interject" class:open={watchInterjectTaskId === selectedTask.id || pendingApprovalRequests.length > 0}>
              {#if watchInterjectTaskId === selectedTask.id || pendingApprovalRequests.length > 0}
                <div class="watch-interject-heading"><strong>Interject</strong><button aria-label="Close Interject" onclick={closeWatchInterject} disabled={pendingApprovalRequests.length > 0}><X size={16}/></button></div>
                <div onkeydown={event => { if (event.key === 'Escape' && !pendingApprovalRequests.length) { event.preventDefault(); closeWatchInterject(); } }} role="dialog" tabindex="-1" aria-label="Watch interjection">{@render taskComposer()}</div>
              {:else}<button class="watch-interject-trigger" bind:this={watchInterjectTrigger} onclick={openWatchInterject}>Interject</button>{/if}
            </div>
          </div>
        {:else}
        {#key selectedTask.id}<TaskTranscript
          observers={observedTaskIds.has(selectedTask.id) ? observerNames : []}
          active={embedded ? active : activePaneId === 'main'}
          task={selectedTask}
          agent={selectedAgent}
          {snapshot}
          {conversationItems}
          turnBoundaryEvents={visibleEvents.filter(event => event.kind === 'status' && (['turn.started', 'turn.completed', 'turn.failed'].includes(event.title) || isCancellationEvent(event)))}
          optimisticMessages={taskOptimisticMessages}
          steeringMessages={taskSteeringMessages}
          {confirmedDeliveryIds}
          pendingApprovals={pendingApprovalRequests}
          {selectedTaskStarting}
          {goal}
          {goalNote}
          clearingGoal={!!clearingGoalTaskId}
          {goalClearError}
          onClearGoal={() => { void clearSelectedGoal(); }}
          gitStatus={gitState.status}
          onOpenGit={() => openGitReview(selectedTask)}
          computerTools={computerTools}
          {scrollRevision}
          {busy}
          canShare={!isLanBrowser()}
          showHeader={!mobileSidebar}
          mobile={mobileSidebar}
          {avatarVisual}
          {messageAvatar}
          {deliveryStatus}
          rightSidebar={rightSidebarControl}
          maximised={focusStep > 0}
          queuedMessages={taskQueuedMessages}
          composer={taskComposer}
          {subagentDock}
          {senderName}
          {operatorMessageText}
          {approvalEventText}
          {collaborations}
          subagents={taskSubagents}
          menuOpen={taskMenu}
          onMenuChange={(open) => taskMenu = open}
          formatTime={date}
          onOpenSubagent={inspectSubagent}
          onOpenApproval={openApprovalHistory}
          onLoadFullEventDetail={loadFullEventDetail}
          liveError={selectedTaskLiveError}
          onStop={() => { void run(() => bridge.cancelTask(selectedTask.id), "Stopping task…"); }}
          onEditTask={() => { renameTitle = selectedTask.title; taskProjectId = selectedTask.projectId ?? ''; modal = 'taskSettings'; }}
          onShare={shareSelectedChat}
          onHandoff={beginHandoff}
          onCopyMessage={(message) => { void copyMessage(message); }}
          onReplyMessage={(message) => { void replyWithMessage(message); }}
          onForkMessage={beginFork}
          onMaximise={() => expandTab(true)}
          getTaskMessages={bridge.getTaskMessages ? bridge.getTaskMessages.bind(bridge) : undefined}
        />{/key}
        {/if}
        {#if !watchingTask && compactDetail && showDetail}<button class="detail-backdrop" aria-label="Dismiss right sidebar" onclick={()=>showDetail=false}></button>{/if}
        <aside hidden={watchingTask} use:motionView={{key:String(showDetail),enabled:showDetail && !watchingTask,x:12,y:0,duration:180,opacity:0.4}} class="run-detail" class:closed={!showDetail} aria-label="Right sidebar">
          <SidebarResize side="right"/>
            {@render detailTabs()}
            <GitPane taskId={selectedTask.id} probeKey={`${selectedTask.hostId}\u001f${selectedTask.cwd}`} active={showDetail} statusOnly onStatus={value=>{gitState=value}}/>
            <div use:motionView={{key:detailTab,enabled:showDetail,y:4,duration:150}} class="detail-scroll" class:hidden={detailTab!=='timeline'}><TimelinePane events={timelineEvents} provider={selectedTask.provider} {goalError} loading={timelinePage?.loading ?? false} error={timelinePage?.error ?? ''} hasMore={timelinePage?.nextBefore !== null && timelinePage?.nextBefore !== undefined} onretry={()=>{ if (selectedTask) void loadTimeline(selectedTask.id, undefined, true); }} onloadolder={()=>{ if (selectedTask && timelinePage?.nextBefore !== null && timelinePage?.nextBefore !== undefined) void loadTimeline(selectedTask.id, timelinePage.nextBefore); }}/></div>
            <section use:motionView={{key:detailTab,enabled:showDetail,y:4,duration:150}} class="detail-scroll approval-history-panel" class:hidden={detailTab!=='approvals'} aria-label="Approval history">
              <header><h2>Approvals</h2><p>Saved rules for this agent, host and folder, plus this chat's resolved requests.</p></header>
              {#if selectedApprovalRules.length}<section class="saved-approvals-sidebar" aria-label="Saved approvals for this chat"><h3>Saved rules</h3><p>Revoking affects future requests only; work already approved keeps running.</p><SavedApprovalRules rules={selectedApprovalRules} agents={visibleAgents} hosts={snapshot.hosts} agentId={selectedTask.agentId} hostId={selectedTask.hostId} cwd={selectedTask.cwd} onrevoke={revokeApprovalRule} revokingId={revokingApprovalRuleId} compact={compactDetail}/></section>{/if}
              {#each resolvedApprovalRequests as request (request.id)}<div id={`approval-history-${paneId}-${request.id}`} tabindex="-1"><ApprovalRequestCard {request}/></div>{:else}<p class="detail-empty">No resolved approvals for this chat.</p>{/each}
            </section>
            <section use:motionView={{key:detailTab,enabled:showDetail,y:4,duration:150}} class="detail-scroll subagent-panel" class:hidden={detailTab!=='subagents'} aria-label="Subagents">
              {#key subagentLifecycleRevision}<UnifiedSubagentSidebar items={taskSubagents} selectedId={selectedSubagentId} onselect={inspectSubagent}/>{/key}
            </section>
            <div use:motionView={{key:detailTab,enabled:showDetail,y:4,duration:150}} class="detail-scroll" class:hidden={detailTab==='timeline' || detailTab==='approvals' || detailTab==='subagents'}>
              <section class="agent-identity" aria-label="Agent identity">
                <div class="agent-identity-heading">
                  <button class="avatar identity-avatar identity-avatar-button" aria-label={`Change ${selectedAgent?.name ?? 'agent'} avatar`} title="Change avatar" onclick={event=>{event.preventDefault();event.stopPropagation();if(selectedAgent)routeAgentSettings({...selectedAgent});}}>{@render avatarVisual(selectedAgent, 17)}<span class="avatar-edit-overlay"><Pencil size={13}/></span></button>
                  <span class="agent-identity-copy"><b>{selectedAgent?.name ?? 'Agent'}</b><small><ProviderIcon provider={selectedTask.provider} size={12} />{selectedTask.provider}{selectedTask.model ? ` · ${selectedTask.model}` : ''}</small></span>
                  <button type="button" class="agent-info-trigger" aria-label={`Show details for ${selectedAgent?.name ?? 'agent'}`} title="Agent and chat details" onclick={()=>taskInfoOpen=true}><Info size={15}/></button>
                </div>
                {#if selectedAgent?.description}<div class="identity-actions"><p>{selectedAgent.description}</p></div>{/if}
              </section>
              <RunSummary task={selectedTask} gitStatus={gitState.status} tasks={visibleTasks} terminalSessions={Object.values($terminalSessions)} workPlans={snapshot.workPlans?.filter(plan=>plan.taskId===selectedTask.id)} onOpenGit={()=>openGitReview(selectedTask)}/>
              <section class="detail-section collaboration-list"><h3>COLLABORATION <span>{taskCollaborations.length}</span></h3>{#each taskCollaborations as collaboration}<button class="collaboration-row" onclick={()=>{const id=collaboration.fromTaskId===selectedTask?.id?collaboration.toTaskId:collaboration.fromTaskId; const task=snapshot?.tasks.find(item=>item.id===id); if(task) openTask(task)}}><span class={`dot ${collaboration.status === 'running' ? 'running' : collaboration.status === 'error' ? 'error' : 'completed'}`}></span><span><b>{collaboration.kind === 'delegation' ? 'Delegation' : 'Agent message'} · {visibleAgents.find(agent=>agent.id===(collaboration.fromTaskId===selectedTask?.id?collaboration.toAgentId:collaboration.fromAgentId))?.name ?? 'Agent'}</b><small>{collaborationStatus(collaboration)} · {relative(collaboration.updatedAt)}</small>{#if collaboration.result}<em>{collaboration.result}</em>{/if}{#if collaboration.error}<em class="collaboration-error">{collaboration.error}</em>{:else if !collaboration.result}<em>{collaboration.text}</em>{/if}</span></button>{:else}<p class="detail-empty">No routed agent messages or delegations yet.</p>{/each}</section>
              <section class="detail-section">
                <h3>DELEGATED TASKS <span>{delegated.length}</span></h3>
                {#if delegated.length}{#each delegated as task}<button
                      class="delegated"
                      onclick={() => openTask(task)}
                      ><span class={`dot ${task.status}`}></span>
                      <div>
                        <b>{task.title}</b><small
                          >{visibleAgents.find((a) => a.id === task.agentId)
                            ?.name ?? "Agent"}</small
                        >
                      </div></button
                    >{/each}{:else}<p class="detail-empty">
                    Delegated tasks will be linked here.
                  </p>{/if}<button
                  class="delegate-button"
                  onclick={() => openTaskComposer(selectedTask.id)}
                  ><Plus size={15} /> Delegate a task</button
                >
              </section>
            </div>
          </aside>
      </section>{/if}
  </section>
  </PaneSurface>
{/snippet}

{#if !embedded}<RootSurfaceLifecycle start={startRootLifecycle}/>{/if}
{#if !embedded && !snapshot}<WorkspaceLoadingScreen {error} onretry={reload}/>{/if}

  <main use:rootMotion use:rootMobileViewport class:preview={!bridge.available} class:native-mac={nativeMac} class:native-fullscreen={nativeFullscreen} class:web-runtime={!embedded && !nativeRuntime} class:sidebar-collapsed={sidebarCompressed} class:mobile-navigation={mobileSidebar} class:mobile-main={mobileMain} class:mobile-task-chat={mobileSidebar && pane === 'task' && !currentDraftId} class:embedded class="app-shell" data-monitter-startup-ready={!embedded && snapshot ? true : undefined} inert={dashboardOpen || companionOpen || (!embedded && !snapshot)} ontouchstart={handleMobileEdgeSwipeStart} ontouchend={handleMobileEdgeSwipeEnd} ontouchcancel={handleMobileEdgeSwipeCancel}>
  {#if !embedded}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions (the sidebar delegates arrow navigation among its focusable controls) -->
  <aside bind:this={motionSidebar} class="sidebar" class:modern-tabs={snapshot?.settings.tabStyle === 'modern'} class:sidebar-compressed={sidebarCompressed} class:sidebar-selected={sidebarSelected} class:keyboard-active={sidebarSelected && (snapshot?.settings.showActivePaneBorder ?? true)} aria-label="Agents and tasks" tabindex="-1" inert={mobileSidebar && mobileMain} onfocusin={()=>{if(!mobileSidebar)sidebarSelected=true}} onpointerdowncapture={()=>{if(!mobileSidebar)sidebarSelected=true}} onkeydown={handleSidebarKeydown}>
    {#if !mobileSidebar}<SidebarResize side="left" collapsed={sidebarCompressed} oncollapse={value=>{sidebarCollapsed=value;railAgentId=null;railProjectId=null}}/>{/if}
    <div class="brand" use:responsiveBrand={sidebarCompressed}>
      {#if isLanBrowser()}
        <button type="button" class="icon brand-action dashboard-launch" aria-label="Agent dashboard"
          use:tooltip={{content:'Agent dashboard',side:'bottom'}} onclick={()=>dashboardOpen=true}>
          <LayoutDashboard size={18}/>
        </button>
      {/if}
      {#if mobileSidebar}
        <button class="icon brand-action" type="button" aria-label="Open Settings" title="Open Settings" onclick={()=>routeSettings()}><Cog size={18}/></button>
        {#if companionAvailable}<button class="icon brand-action" type="button" aria-label="Open Companion Mode" title="Companion Mode" onclick={openCompanion}><Bot size={18}/></button>{/if}
      {/if}
      {#if sidebarCompressed}<button use:motionView={{key:"mark",initial:motionReady,y:0,duration:160,opacity:0}} class="brand-app-icon brand-logo brand-logo-button" type="button" aria-label="Open global overview" title="Open global overview" onclick={openGlobalOverview}><img src="/monitter-mark.png" alt="" draggable="false" /></button>{:else}<button use:motionView={{key:"wordmark",initial:motionReady,y:0,duration:160,opacity:0}} class="brand-logo-button" type="button" aria-label="Open global overview" title="Open global overview" onclick={openGlobalOverview}><strong class="brand-logo" aria-hidden="true"><span class="brand-full"><img src="/monitter-wordmark.webp" alt="" draggable="false" /></span><span class="brand-short"><img src="/monitter-mark.png" alt="" draggable="false" /></span></strong></button>{/if}
      {#if !sidebarCompressed}<div class="brand-actions" role="group" aria-label="Sidebar actions">
        {#if companionAvailable && !mobileSidebar}<button class="icon brand-action" type="button" aria-label="Open Companion Mode" title="Companion Mode" onclick={openCompanion}><Bot size={18}/></button>{/if}
        <button class="icon brand-action" type="button" aria-label={terminalBusy?'Opening terminal':'New terminal'} title="New terminal in this host and folder" disabled={terminalBusy||!snapshot} onclick={newTerminal}>{#if terminalBusy}<LoaderCircle size={16} class="spin"/>{:else}<SquareTerminal size={16}/>{/if}</button>
        <button class="icon brand-action" type="button" aria-label="New chat" title="New chat" disabled={busy || !visibleAgents.length} onclick={()=>openTaskComposer()}><MessageSquarePlus size={16}/></button>
      </div>{/if}
    </div>
    {#if !sidebarCompressed}<div class="sidebar-tabs-row">
      <div class="sidebar-tabs" role="tablist" aria-label="Sidebar views">
        {#each sidebarViews as view}<div class="sidebar-tab-entry" class:active={sidebarView === view.id}><button type="button" class="sidebar-tab" role="tab" aria-label={`${view.label} view`} aria-selected={sidebarView === view.id} title={`${view.label} view`} onclick={()=>setSidebarView(view.id)}><view.icon size={12}/><span>{view.label}</span></button></div>{/each}
      </div>
    </div>{/if}
    {#if !sidebarCompressed}
    <nav use:motionView={{key:"sidebar",initial:motionReady,x:6,y:0,duration:160}} class="side-scroll">
      {#if globalPendingApprovals.length}<div class="workspace-approval-list" aria-label="Pending approvals across workspaces">
        {#each globalPendingApprovals as item (item.request.id)}<button class="workspace-approval" data-approval-task={item.task.id} onclick={()=>routeTaskWorkspace(item.task)}><span class="dot running"></span><span>Approval · {item.task.title}</span></button>{/each}
      </div>{/if}
      <div class="sidebar-mode-content" use:motionView={{key:sidebarView,x:16*sidebarMotionDirection,y:0,duration:180,opacity:0.35}}>
      {#if sidebarView === 'standard'}
      <p class="activity-heading">Agents</p>
      {#if visibleAgents.length}{#each sidebarSorted(visibleAgents,'agents') as agent}{@const agentTasks =
            sidebarSorted(sidebarRootChats.filter(task => task.agentId === agent.id),`agent-chats:${agent.id}`)}
          {@const agentHost = snapshot?.hosts.find(host=>host.id===agent.hostId) ?? null}
          <section class="agent-group" class:has-chats={(agentTasks.length > 0 || (sidebarWorkspaceTabs[agent.id]?.length ?? 0) > 0) && !collapsedAgents[agent.id]}>
            <div class="agent-row sidebar-parent-card" class:current={activeWorkspaceKey === `agent:${agent.id}` || selectedTask?.agentId === agent.id} use:sidebarReorder={{group:'agents',id:agent.id,move:moveSidebar}}>
              <button class={`avatar agent-avatar-toggle activity-avatar ${activityAvatarFor(agent).tone}`} aria-label={`${collapsedAgents[agent.id] ? 'Expand' : 'Collapse'} chats for ${agent.name}`} aria-expanded={!collapsedAgents[agent.id]} aria-controls={`agent-chats-${agent.id}`} onclick={event=>toggleSidebarGroup('agent',agent.id,event.currentTarget)}>
                {@render avatarVisual(agent, 14)}
                <span class={`activity-status-dot ${agentTasks.some(task=>task.status==='running') ? 'running' : 'completed'}`}></span>
                <span class="avatar-toggle-overlay" aria-hidden="true"><ChevronDown class="group-chevron" style={collapsedAgents[agent.id]?'transform:rotate(-90deg)':undefined} size={16}/></span>
              </button><button
                class="agent-name"
                aria-label={`Open agent ${agent.name}`}
                aria-pressed={activeWorkspaceKey === `agent:${agent.id}`}
                aria-controls={`agent-chats-${agent.id}`}
                onclick={() => { collapsedAgents[agent.id]=false; void switchWorkspace(`agent:${agent.id}`); }}
                  ><b>{agent.name}{#if approvalCount(`agent:${agent.id}`)}<span class="approval-badge" aria-label={`${approvalCount(`agent:${agent.id}`)} pending approvals`}>{approvalCount(`agent:${agent.id}`)}</span>{/if}</b><small
                  ><span class="agent-runtime"><ProviderIcon provider={agent.provider} size={11} />{agent.provider}{agent.model ? ` · ${agent.model}` : ""}</span><span class="agent-location" data-host-kind={agentHost?.kind ?? 'local'} role="img" aria-label={agentHost?.kind === 'ssh' ? `Remote host: ${agentHost.name}` : `Local host: ${agentHost?.name ?? 'This Mac'}`} title={agentHost?.kind === 'ssh' ? `Remote · ${agentHost.name}` : `Local · ${agentHost?.name ?? 'This Mac'}`}>{#if agentHost?.kind === 'ssh'}<Cloud size={10} aria-hidden="true"/>{:else}<HardDrive size={10} aria-hidden="true"/>{/if}</span></small
                ></button
              ><button
                class="quiet agent-new-chat"
                aria-label={`New chat with ${agent.name}`}
                title="New chat"
                onclick={() => routeDraft(agent.id)}><MessageSquarePlus size={15} /></button
              >
            </div>
            <div class="task-tree" id={`agent-chats-${agent.id}`} hidden={collapsedAgents[agent.id]} use:motionView={{key:String(!collapsedAgents[agent.id]),enabled:!collapsedAgents[agent.id],y:-4,duration:150}}>
              {#if agentTasks.length || !sidebarWorkspaceTabs[agent.id]?.length}{@render sidebarChats(agentTasks)}{/if}
              {@render sidebarWorkspacePanels(agent.id)}
            </div>
          </section>{/each}{:else}<div class="side-empty">
          <Bot size={18} />
          <p>Agents hold their own tasks and settings.</p>
          <button
            class="text-button"
            onclick={() => {
              routeAgentSettings(blankAgent());
            }}>Create first agent</button
          >
        </div>{/if}
      {:else if sidebarView === 'activity'}
        {#if sidebarRunningChats.length}
          <p class="activity-heading">Running</p>
          <div class="activity-list">{#each sidebarRunningChats as task (task.id)}{@render sidebarChat(task,true)}{/each}</div>
        {/if}
        {#if sidebarRecentChats.length}
          <p class="activity-heading activity-recent-heading">Recent</p>
          <div class="activity-list">{#each sidebarRecentChats as task (task.id)}{@render sidebarChat(task,true,true)}{/each}</div>
        {/if}
        {#if !sidebarRootChats.length}<p class="empty-tree">No chats yet</p>{/if}
      {:else}
        <div class="section-label project-section-label"><span>PROJECTS</span><button type="button" aria-label="New project" title="New project" onclick={()=>editProject()}><Plus size={15}/></button></div>
        {#each sidebarSorted(projects,'projects') as project (project.id)}
          {@const projectTasks = sidebarSorted(sidebarRootChats.filter(task=>task.projectId===project.id),`project-chats:${project.id}`)}
          {@const ProjectIcon = projectIconComponent(project.icon)}
          <section class="project-group" aria-label={`Project ${project.name}`}>
            <div use:sidebarReorder={{group:'projects',id:project.id,move:moveSidebar}} class="project-row sidebar-parent-card" class:current={focusedProjectId === project.id || selectedTask?.projectId === project.id}>
              <button class="project-name" aria-label={`Open project ${project.name}`} onclick={()=>{void openProjectWorkspace(project);}}><span class="project-card-mark" style={`--project-colour:${project.color}`}><ProjectIcon size={16}/>{#if projectTasks.some(task=>task.status==='running')}<span class="activity-status-dot running"></span>{/if}</span><span class="sidebar-card-copy"><strong>{project.name}</strong><small>{projectTasks.length} {projectTasks.length === 1 ? 'chat' : 'chats'}</small></span>{#if approvalCount(`project:${project.id}`)}<span class="approval-badge" aria-label={`${approvalCount(`project:${project.id}`)} pending approvals`}>{approvalCount(`project:${project.id}`)}</span>{/if}</button><button class="icon project-ideas-action" aria-label={`Open Idea List for ${project.name}`} title="Idea List" onclick={()=>{routeProjectIdeas(project);}}><FileText size={15}/></button>
              <button class="folder-toggle" aria-label={`${collapsedProjects[project.id] ? 'Expand' : 'Collapse'} project ${project.name}`} aria-expanded={!collapsedProjects[project.id]} onclick={event=>toggleSidebarGroup('project',project.id,event.currentTarget)}>
                <ChevronDown class="group-chevron" style={collapsedProjects[project.id]?'transform:rotate(-90deg)':undefined} size={13}/>
              </button>
              <button class="quiet" aria-label={`New chat in ${project.name}`} title="New chat" onclick={()=>routeProjectDraft(project.id)}><Plus size={14}/></button>
              <button class="quiet" aria-label={`Edit project ${project.name}`} title="Edit project" onclick={()=>editProject(project)}><MoreHorizontal size={14}/></button>
            </div>
            {#if !collapsedProjects[project.id]}<div class="task-tree" use:motionView={{key:project.id,initial:motionReady,y:-4,duration:150}}>
              {@render sidebarChats(projectTasks, true)}
            </div>{/if}
          </section>
        {:else}<p class="view-hint">Group chats from any agent in a project.</p>{/each}
        <section class="project-group" aria-label="No project">
          <button class="unassigned-folder sidebar-parent-card" class:current={activeWorkspaceKey === 'project:unassigned' || (!!selectedTask && !selectedTask.projectId)} aria-expanded={!collapsedProjects.unassigned} onclick={event=>toggleSidebarGroup('project','unassigned',event.currentTarget)}>
            <span class="project-card-mark"><Folder size={16}/></span><span class="sidebar-card-copy"><strong>No project</strong><small>{sidebarRootChats.filter(task=>!task.projectId).length} chats</small></span><ChevronDown class="group-chevron" style={collapsedProjects.unassigned?'transform:rotate(-90deg)':undefined} size={13}/>
          </button>
          {#if !collapsedProjects.unassigned}<div class="task-tree" use:motionView={{key:"unassigned",initial:motionReady,y:-4,duration:150}}>
            {@render sidebarChats(sidebarSorted(sidebarRootChats.filter(task=>!task.projectId),'project-chats:unassigned'), true, 'All chats are organised.')}
          </div>{/if}
        </section>
      {/if}
      </div>
      <div class="section-label channels-label">
        <span>CHANNELS</span><button
          aria-label="New channel"
          onclick={() => {
            channelDraft = blankChannel();
            modal = "channel";
          }}><Plus size={15} /></button
        >
      </div>
      {#each sidebarSorted(availableChannels,'channels') as channel}<button use:sidebarReorder={{group:'channels',id:channel.id,move:moveSidebar}}
          class:current={channel.id === selectedChannelId}
          class="channel-row"
          onclick={(event) => routeChannel(channel, event.metaKey || event.ctrlKey)}
          oncontextmenu={(event) => sidebarChannelContextMenu(event, channel)}
          ><Radio size={14} /><span>{channel.name}</span><small
            >{projectBoardId(channel.id) ? channel.messages.length : channel.agentIds.length}</small
          ></button
        >{/each}
    </nav>
    {:else}{#if sidebarView === 'standard'}<nav use:motionView={{key:"rail-agents",initial:motionReady,x:-4,y:0,duration:160}} class="agent-rail" aria-label="Agents">
      <div class="sidebar-rail-tabs" role="tablist" aria-label="Sidebar views"><button class="icon sidebar-rail-view" type="button" role="tab" aria-selected="true" aria-label="Agents view" title="Expand Agents sidebar" onclick={()=>sidebarCollapsed=false}><Bot size={16}/></button></div>
      {#if globalPendingApprovals.length}<div class="rail-approvals" aria-label="Pending approvals across workspaces">{#each globalPendingApprovals as item (item.request.id)}<button class="workspace-approval" data-approval-task={item.task.id} title={`Approval · ${item.task.title}`} onclick={()=>routeTaskWorkspace(item.task)}><span class="dot running"></span></button>{/each}</div>{/if}
      {#each sidebarSorted(visibleAgents,'agents') as agent}<button use:sidebarReorder={{group:'agents',id:agent.id,move:moveSidebar}} class="rail-avatar" class:current={railAgentId === agent.id || selectedAgent?.id === agent.id} aria-label={`Chats with ${agent.name}`} title={agent.name} aria-expanded={railAgentId === agent.id} onclick={(event)=>{railAnchor=event.currentTarget;railAgentId=railAgentId===agent.id?null:agent.id}}>
        <span class="avatar">{@render avatarVisual(agent, 15)}</span>
        {#if activeTasks.some(task=>task.agentId===agent.id && task.status==='running')}<span class="rail-running" aria-label="Running"></span>{/if}
      </button>{/each}
      <button class="icon" aria-label="New chat" title="New chat" disabled={busy || !visibleAgents.length} onclick={()=>openTaskComposer()}><Plus size={17}/></button>
      <button class="icon" aria-label="Switch channel, chat or agent" title={`Switch channel, chat or agent (${modifierLabel}K)`} onclick={()=>palette='switch'}><Search size={16}/></button>
    </nav>{:else if sidebarView === 'projects'}<nav use:motionView={{key:"rail-projects",initial:motionReady,x:-4,y:0,duration:160}} class="project-rail" aria-label="Projects">
      <div class="sidebar-rail-tabs" role="tablist" aria-label="Sidebar views"><button class="icon sidebar-rail-view" type="button" role="tab" aria-selected="true" aria-label="Projects view" title="Expand Projects sidebar" onclick={()=>sidebarCollapsed=false}><Folder size={16}/></button></div>
      {#each sidebarSorted(projects,'projects') as project (project.id)}{@const ProjectIcon = projectIconComponent(project.icon)}<button use:sidebarReorder={{group:'projects',id:project.id,move:moveSidebar}} class="rail-project" class:current={railProjectId === project.id || focusedProjectId === project.id || selectedTask?.projectId === project.id} aria-label={`Chats in ${project.name}`} title={project.name} aria-expanded={railProjectId === project.id} onclick={(event)=>{railProjectAnchor=event.currentTarget;railProjectId=railProjectId===project.id?null:project.id}}><ProjectIcon size={17} style={`color:${project.color}`}/>{#if activityTasks.some(task=>task.projectId===project.id && task.status==='running')}<span class="rail-running" aria-label="Running"></span>{/if}</button>{/each}
      <button class="rail-project" class:current={railProjectId === 'unassigned' || (!selectedTask?.projectId && activeWorkspaceKey === 'project:unassigned')} aria-label="Chats with no project" title="No project" aria-expanded={railProjectId === 'unassigned'} onclick={(event)=>{railProjectAnchor=event.currentTarget;railProjectId=railProjectId==='unassigned'?null:'unassigned'}}><Folder size={17}/>{#if activityTasks.some(task=>!task.projectId && task.status==='running')}<span class="rail-running" aria-label="Running"></span>{/if}</button>
      <button class="icon" aria-label="New chat" title="New chat" disabled={busy || !visibleAgents.length} onclick={()=>openTaskComposer()}><Plus size={17}/></button>
      <button class="icon" aria-label="Switch channel, chat or agent" title={`Switch channel, chat or agent (${modifierLabel}K)`} onclick={()=>palette='switch'}><Search size={16}/></button>
    </nav>{:else}<nav use:motionView={{key:"rail-activity",initial:motionReady,x:-4,y:0,duration:160}} class="activity-rail" aria-label="Activity">
      <div class="sidebar-rail-tabs" role="tablist" aria-label="Sidebar views"><button use:tooltip={{content:'Expand Activity sidebar',side:'right'}} class="icon sidebar-rail-view" type="button" role="tab" aria-selected="true" aria-label="Activity view" onclick={()=>sidebarCollapsed=false}><Activity size={16}/></button></div>
      {#if globalPendingApprovals.length}<div class="rail-approvals" aria-label="Pending approvals across workspaces">{#each globalPendingApprovals as item (item.request.id)}<button use:tooltip={{content:`Approval · ${item.task.title}`,side:'right'}} class="workspace-approval" data-approval-task={item.task.id} aria-label={`Approval for ${item.task.title}`} onclick={()=>routeTaskWorkspace(item.task)}><span class="dot running"></span></button>{/each}</div>{/if}
      {#each activityTasks as task (task.id)}{@const taskAgent = indexes?.agentById.get(task.agentId)}<button use:tooltip={{content:task.title,side:'right'}} class="rail-activity" class:current={selectedTask?.id === task.id} aria-label={`Open activity chat ${task.title}`} onclick={()=>routeTaskWorkspace(task)}>{#if taskAgent}<span class="avatar">{@render avatarVisual(taskAgent, 14)}</span>{:else}<MessageSquare size={16}/>{/if}{#if task.status==='running'}<span class="rail-running" aria-label="Running"></span>{/if}</button>{/each}
      <button use:tooltip={{content:'New chat',side:'right'}} class="icon" aria-label="New chat" disabled={busy || !visibleAgents.length} onclick={()=>openTaskComposer()}><Plus size={17}/></button>
      <button use:tooltip={{content:`Switch channel, chat or agent (${modifierLabel}K)`,side:'right'}} class="icon" aria-label="Switch channel, chat or agent" onclick={()=>palette='switch'}><Search size={16}/></button>
    </nav>{/if}{/if}
    {#if railAgent && railAnchor}<div class="rail-chats floating-panel" role="dialog" aria-label={`${railAgent.name} chats`} use:floating={{anchor:railAnchor,side:'right'}}>
      <header><strong>{railAgent.name}</strong><button class="icon" aria-label="Close agent chats" onclick={()=>railAgentId=null}><X size={14}/></button></header>
      <div class="rail-chat-list">{@render sidebarChats(sidebarSorted(sidebarRootChats.filter(task=>task.agentId===railAgent.id),`agent-chats:${railAgent.id}`))}{@render sidebarWorkspacePanels(railAgent.id)}</div>
      <button class="rail-new-chat" aria-label={`New chat with ${railAgent.name}`} onclick={()=>routeDraft(railAgent!.id)}><Plus size={14}/>New chat</button>
    </div>{/if}
    {#if railProjectId && railProjectAnchor}<div class="rail-project-chats floating-panel" role="dialog" aria-label={`${railProjectId === 'unassigned' ? 'No project' : railProject?.name ?? 'Deleted project'} chats`} use:floating={{anchor:railProjectAnchor,side:'right'}}>
      <header><strong>{railProjectId === 'unassigned' ? 'No project' : railProject?.name ?? 'Deleted project'}</strong><button class="icon" aria-label="Close project chats" onclick={()=>railProjectId=null}><X size={14}/></button></header>
      <div class="rail-chat-list">{@render sidebarChats(sidebarSorted(sidebarRootChats.filter(task=>railProjectId === 'unassigned' ? !task.projectId : task.projectId === railProjectId),`project-chats:${railProjectId}`), true, railProjectId === 'unassigned' ? 'All chats are organised.' : 'No chats yet.')}</div>
      {#if railProject}<button class="rail-new-chat" aria-label={`New chat in ${railProject.name}`} onclick={()=>routeProjectDraft(railProject!.id)}><Plus size={14}/>New chat</button>{/if}
    </div>{/if}
    {#if sidebarCompressed}
      <div class="sidebar-statistics-compact">
        <button class="icon compact-usage-control" aria-label="Open Statistics" title="Open Statistics" onclick={() => { sidebarCollapsed = false; }}><ChartPie size={16}/></button>
      </div>
    {:else}
      <!-- svelte-ignore a11y_click_events_have_key_events (the footer opens Statistics from its non-control surface) -->
      <section class="sidebar-statistics" aria-label="Statistics" onclick={openStatistics}>
        <div class="statistics-body" id="sidebar-statistics-body">
          <div class="statistics-content">
            <UsageRings usage={sidebarUsage} expanded={true} showHeader={false} iconOnly={true}/>
            {#if !dashboardOpen}<SidebarClock expanded={true} panel={true} bind:metricsModalOpen={statisticsModalOpen}/>{/if}
          </div>
        </div>
      </section>
    {/if}
  </aside>{/if}
  {#if embedded}{@render workspaceView()}{:else}<div class="pane-grid" inert={mobileSidebar && !mobileMain}>
    <PaneGrid {layout} activePaneId={sidebarSelected?'sidebar':activePaneId} {expandedPaneId} pointerDrag={pointerTabDrag} onPointerDragStart={()=>browserDragActive=true} onPointerDragEnd={()=>{browserDragActive=false;pointerTabDrag=null}} focusFollowsMouse={snapshot?.settings.focusFollowsMouse ?? false} showActivePaneBorder={snapshot?.settings.showActivePaneBorder ?? true} dimInactivePanes={snapshot?.settings.dimInactivePanes ?? true} inactivePaneOpacity={snapshot?.settings.inactivePaneOpacity ?? .6} onactivate={id=>{activePaneId=id;sidebarSelected=false}} onresize={resizeSplit} ondropTab={dropTab}>
      {#snippet children(id)}{#if id==='main'}{@render workspaceView()}{:else}
        <AppSurface embedded={true} paneId={id} active={!sidebarSelected && activePaneId===id && !modal && !palette} parentSnapshot={snapshot} snapshotIndexes={indexes} parentMobileSidebar={mobileSidebar} workspaceKey={activeWorkspaceKey} parentGeometryRevision={browserGeometryRevision} parentBrowserResizing={browserResizeActive} parentBrowserVisible={browserGlobalVisible && (!expandedPaneId || expandedPaneId === id)}
          onSnapshot={value=>applySnapshot(value,++snapshotIssued)} onTabDrop={dropTab} onLayout={setLayout} onVimSplit={splitPaneForVim} onVimWorkspace={(source,command)=>{activePaneId=source;return executeWorkspaceVim(command)}}
          onExistingChat={focusExistingChat} parentExpandedPaneId={expandedPaneId} onExpandPane={setPaneExpansion} onAgentSettingsSelect={routeAgentSettings} onClosePane={removeEmptyPane} onSettingsSelect={routeSettings} onTerminalSelect={routeTerminal} onSelection={taskId=>paneSelections[id]=taskId} onWorkspaceChange={handleChildWorkspaceChange} onTabPointerStart={(event,tab)=>pointerTabDrag={tab,pointerId:event.pointerId,startX:event.clientX,startY:event.clientY}} bind:this={paneRefs[id]}/>
      {/if}{/snippet}
    </PaneGrid>
    {#if mobileSidebar && compactDetail && showDetail && ((pane === 'task' && !!selectedTask) || (pane === 'channel' && !!activeChannel))}
      <div class="mobile-detail-bottom-fill" aria-hidden="true"></div>
    {/if}
    {#if mobileSidebar && pane === 'task' && !currentDraftId && (selectedTask?.status === 'running' || activeTaskSubagents.length > 0)}
      <div class="mobile-bottom-effect" class:subagent-bottom-effect={activeTaskSubagents.length > 0} aria-hidden="true">
        {#if activeTaskSubagents.length === 0}<SparkleField active animation={snapshot?.settings.activityAnimation ?? 'sparkles'} />{/if}
      </div>
    {/if}
  </div>{/if}
</main>

{#if !embedded && dashboardOpen && snapshot}
  <AgentDashboard workspace={{snapshot,usage:usageState.overview,connected:workspaceConnected===true,resolve:resolveCompanionRequest}}
    onclose={()=>dashboardOpen=false} onopen={task=>{dashboardOpen=false;routeTask(task)}}/>
{/if}
{#if !embedded && companionOpen && snapshot}
  <CompanionMode tasks={visibleTasks} agents={visibleAgents} approvals={snapshot.approvalRequests} messages={snapshot.messages}
    initialTaskId={companionInitialTaskId} connected={companionConnected}
    onclose={()=>{companionOpen=false;}}
    onresolve={(request,decision)=>resolveCompanionRequest(request,()=>bridge.resolveApproval(request.id,decision))}
    oninput={(request,response)=>resolveCompanionRequest(request,()=>bridge.resolveInput(request.id,response as JsonValue))}
    onsend={sendCompanionMessage}/>
{/if}

<CommandPalette open={palette !== null} title={palette === "switch" ? "Switch to" : "Controls"} placeholder={palette === "switch" ? "Find a channel, chat or agent…" : "Find a control or setting…"} items={palette === "switch" ? switchItems : controlItems} jev={palette === 'controls' ? jevPalette : undefined} oninterpret={palette === 'controls' ? interpretPaletteCommand : undefined} onquerychange={palette === 'controls' ? updateJevPaletteQuery : undefined} onselect={selectPalette} onclose={closeCommandPalette}/>
{#if snapshot}<ArchivedChats {snapshot} open={modal === 'archived'} onclose={()=>modal=null}
  onRestore={async taskId=>applySnapshot(await bridge.setTaskArchived(taskId,false),++snapshotIssued)}
  onDelete={deleteArchivedTask} previewDeletion={taskId=>bridge.previewTaskDeletion(taskId)}/>{/if}

<Modal title={`${selectedAgent?.name ?? 'Agent'} details`} open={taskInfoOpen && !!selectedTask} onclose={()=>taskInfoOpen=false} globalLayer>
  {#if selectedTask}<dl class="task-info-list">
    <div><dt>Harness</dt><dd><span class="provider-value"><ProviderIcon provider={selectedTask.provider} size={12} />{selectedTask.provider}</span></dd></div>
    <div><dt>Model</dt><dd>{selectedTask.model || "Harness default"}</dd></div>
    <div><dt>Host</dt><dd>{selectedHost?.name ?? "Unknown host"}</dd></div>
    {#if selectedTask.provider === 'codex'}<div><dt>Codex account</dt><dd>{codexAccountLabel(selectedTask.codexHome)}</dd></div>{/if}
    <div class="task-folder"><dt>Folder</dt><dd><code>{selectedTask.cwd || "No folder set"}</code></dd></div>
    <div><dt>Project</dt><dd>{projects.find(project=>project.id===selectedTask.projectId)?.name ?? 'No project'}</dd></div>
    <div><dt>Permissions</dt><dd>{selectedTask.sandbox === "yolo" ? "YOLO — skip permissions" : selectedTask.sandbox === "harness-configured" ? "Harness permissions" : selectedTask.sandbox}</dd></div>
    {#if selectedTask.nativeSessionId}<div><dt>Native session</dt><dd><button type="button" class="session-id-link" title="Open in terminal" onclick={()=>openNativeSessionTerminal(selectedTask)}>{selectedTask.nativeSessionId}</button></dd></div>{/if}
  </dl>{/if}
</Modal>

<Modal title={projectDraft?.id ? 'Edit project' : 'New project'} open={modal === 'project'} onclose={()=>modal=null}>
  {#if projectDraft}<form class="form" onsubmit={event=>{event.preventDefault();void saveProject();}}>
    <label>Name<input data-autofocus required bind:value={projectDraft.name} placeholder="Project name" /></label>
    <label>Description<input bind:value={projectDraft.description} placeholder="What you're working on together" /></label>
    <label class="check-row"><input type="checkbox" checked={projectDraft.buildManagementEnabled === true} disabled={busy} aria-describedby="project-build-management-help" onchange={event => { if (projectDraft) projectDraft.buildManagementEnabled = event.currentTarget.checked; }} /> Enable build management</label>
    <p id="project-build-management-help" class="modal-copy">Agents coordinate build requests, combine compatible ready changes and take turns using the build queue. They reuse useful artifacts and prune old builds and caches when disk space is low.</p>
    <label>Project-specific agent guidance<textarea maxlength="8000" rows="5" aria-label="Project-specific agent guidance" bind:value={projectDraft.boardGuidanceText} placeholder="Leave blank to use the default guidance."></textarea></label>
    <p class="modal-copy">{Array.from(projectDraft.boardGuidanceText ?? '').length}/8000 characters. This replaces the default for this project. Blank inherits Settings, then Monitter's built-in wording. Guidance is context and does not grant permission.</p>
    <fieldset class="project-identity"><legend>Project icon</legend><div class="project-icon-options">{#each projectIcons as option}{@const Icon = option.icon}<button type="button" class:selected={projectDraft.icon===option.id} aria-label={option.label} title={option.label} style={`--project-colour:${projectDraft.color}`} onclick={()=>projectDraft={...projectDraft!,icon:option.id}}><Icon size={17}/></button>{/each}</div></fieldset>
    <fieldset class="project-identity"><legend>Icon colour</legend><div class="project-colour-options">{#each projectColours as colour}<button type="button" class:selected={projectDraft.color===colour} aria-label={`Use ${colour}`} style={`--project-colour:${colour}`} onclick={()=>projectDraft={...projectDraft!,color:colour}}></button>{/each}<label class="project-custom-colour"><span>Custom colour</span><input type="color" aria-label="Custom project icon colour" value={projectDraft.color} onchange={event=>projectDraft={...projectDraft!,color:event.currentTarget.value}}/></label></div></fieldset>
    <div class="project-workspaces"><h3>Working folders <span class="optional">Optional</span></h3>
      <p class="modal-copy">New chats use the project folder on their agent's host. Leave a folder blank to use the agent's default.</p>
      {#each projectDraft.workspaces as workspace (workspace.hostId)}{@const host = snapshot?.hosts.find(host=>host.id===workspace.hostId)}
        <label>{host?.name ?? 'Host'}<input aria-label={`Folder on ${host?.name ?? 'Host'}`} bind:value={workspace.cwd} placeholder={host?.kind === 'ssh' ? '~/projects/my-project' : '/path/to/project'} /></label>
      {/each}
    </div>
    <footer>
      {#if projectDraft.id}<button type="button" class="danger-text" disabled={busy} onclick={()=>modal='deleteProject'}><Trash2 size={15}/>Delete project</button>{/if}
      <span></span><button type="button" class="secondary" onclick={()=>modal=null}>Cancel</button>
      <button class="primary" disabled={busy || !projectDraft.name.trim() || Array.from(projectDraft.boardGuidanceText ?? '').length > 8000}><Save size={15}/>Save project</button>
    </footer>
  </form>{/if}
</Modal>
<Modal title="Delete project" open={modal === 'deleteProject'} onclose={()=>modal='project'}>
  {#if projectDraft}<div class="form"><p>Delete “{projectDraft.name}”?</p><p class="modal-copy">Its chats will move to No project. Their messages, working folders and native sessions are kept.</p>
    <footer><button class="secondary" onclick={()=>modal='project'}>Cancel</button><span></span><button class="danger" disabled={busy} onclick={deleteProject}>Delete project</button></footer>
  </div>{/if}
</Modal>

<Modal title="Delete agent" open={modal === 'deleteAgent'} onclose={()=>{if(!busy)modal=null}}>
  {#if agentDraft}{@const taskCount = agentTaskCount(agentDraft.id)}
    <div class="form">
      <p>Delete “{agentDraft.name}”?</p>
      <p class="modal-copy">
        This agent owns {taskCount} chat{taskCount === 1 ? '' : 's'}. Choose what should happen to {taskCount === 1 ? 'it' : 'them'}:
      </p>
      <fieldset class="agent-removal-options">
        <legend class="sr-only">Chats handling</legend>
        <label class:selected={agentRemovalHandling === 'archive'}>
          <input type="radio" name="agent-removal" value="archive" checked={agentRemovalHandling === 'archive'} onchange={()=>{agentRemovalHandling = 'archive'}} />
          <span>
            <b>Archive chats</b>
            <small>Keep every chat under Archived chats. Each one is labelled with “{agentDraft.name}” and the LLM ({agentDraft.provider}{agentDraft.model ? ` · ${agentDraft.model}` : ''}) so it stays readable after the agent is gone. Recommended.</small>
          </span>
        </label>
        <label class:selected={agentRemovalHandling === 'delete'}>
          <input type="radio" name="agent-removal" value="delete" checked={agentRemovalHandling === 'delete'} onchange={()=>{agentRemovalHandling = 'delete'}} />
          <span>
            <b>Delete chats permanently</b>
            <small>Remove every chat, transcript and queued follow-up. Verified native session files are also deleted from disk where possible. This cannot be undone.</small>
          </span>
        </label>
      </fieldset>
      {#if error}<p class="error">{error}</p>{/if}
      <footer>
        <button type="button" class="secondary" disabled={busy} onclick={()=>{if(!busy)modal=null}}>Cancel</button>
        <span></span>
        <button type="button" class="danger" disabled={busy} onclick={()=>deleteEditedAgent(agentRemovalHandling)}>
          <Trash2 size={15} /> {agentRemovalHandling === 'delete' ? 'Delete chats and agent' : 'Archive chats and delete agent'}
        </button>
      </footer>
    </div>
  {/if}
 </Modal>

{#snippet agentEditor()}
  {#if agentRoute.kind === 'directory'}
    {@render agentDirectoryView()}
  {:else}
    {@render agentEditView()}
  {/if}
{/snippet}

{#snippet agentDirectoryView()}
  {@const haystack = (agent: typeof visibleAgents[number]) => {
    const profile = agent as AgentProfile;
    return [agent.name, agent.description, friendlyProviderName(agent), ...(profile.expertise ?? []), ...(profile.responsibilities ?? []), ...(profile.skills ?? [])].join(' ').toLowerCase();
  }}
  <!-- Agent profiles are owned by this desktop's store, even when their
       execution host is SSH. Treating a remote host as a peer made those
       profiles read-only and hid their edit/delete controls. -->
  {@const myAgents = visibleAgents}
  {@const peerAgents = [] as typeof visibleAgents}
  {@const adminAgents = settingsAgents.filter(agent => agent.internal && (!localHost || agent.hostId === localHost.id))}
  <div class="agent-directory-shell">
    <header class="agent-directory-header">
      <label class="agent-directory-search">
        <Search size={14} aria-hidden="true" />
        <input
          aria-label="Find agents"
          bind:value={directoryQuery}
          placeholder="Search agents, providers, or expertise"
          autocomplete="off"
        />
      </label>
      <button
        type="button"
        class="primary"
        onclick={() => { agentDraft = blankAgent(); agentRoute = { kind: 'new' }; }}
      >
        <Plus size={15} /> New agent
      </button>
    </header>
    {#if visibleAgents.length === 0}
      <section class="agent-directory-empty">
        <h2>No configured agents yet</h2>
        <p>Add your first agent to start a chat with it.</p>
        <button
          type="button"
          class="primary"
          onclick={() => { agentDraft = blankAgent(); agentRoute = { kind: 'new' }; }}
        >
          <Plus size={15} /> New agent
        </button>
      </section>
    {:else}
      {@const myMatches = myAgents.filter(agent => haystack(agent).includes(directoryQuery.trim().toLowerCase()))}
      <section class="agent-directory-section">
        <h2 class="agent-directory-section-title">My agents <span>{myMatches.length}</span></h2>
        {#if myAgents.length === 0}
          <p class="hint">No agents owned by this device. Peer agents appear under Available agents below.</p>
        {:else if myMatches.length === 0}
          <p class="hint">No agents in this section match your search.</p>
        {:else}
          <ul class="agent-directory-list">
            {#each myMatches as agent (agent.id)}
              {@const profile = agent as AgentProfile}
              {@const hostName = snapshot?.hosts.find(host => host.id === agent.hostId)?.name ?? 'Unknown host'}
              <li class="agent-row" class:disabled={profile.collaborationEnabled === false}>
                <button
                  type="button"
                  class="agent-row-edit"
                  aria-label={`Edit ${agent.name}`}
                  onclick={() => routeAgentSettings({ ...agent })}
                >
                  <span class="avatar">{@render avatarVisual(agent, 16)}</span>
                  <span class="agent-row-body">
                    <strong>{agent.name}</strong>
                    <small>{agent.description || (profile.expertise?.[0] ?? 'No description yet')}</small>
                    <small class="agent-row-meta">
                      {friendlyProviderName(agent)}{agent.model ? ` · ${agent.model}` : ''} · {hostName}
                    </small>
                  </span>
                </button>
                <label class="agent-row-collab">
                  <input
                    type="checkbox"
                    role="switch"
                    aria-label={`Available for collaboration: ${agent.name}`}
                    checked={profile.collaborationEnabled !== false}
                    disabled={busy || isAgyHeadlessLaunch(profile.acp)}
                    onchange={(event) => {
                      const target = settingsAgents.find(item => item.id === agent.id);
                      if (target) (target as AgentProfile).collaborationEnabled = event.currentTarget.checked;
                    }}
                  />
                  <span>Collaborate</span>
                </label>
                <div class="agent-row-actions">
                  <button
                    type="button"
                    class="primary"
                    onclick={() => { modal = null; openTaskComposer(null, agent.id); }}
                  >New chat</button>
                  <button
                    type="button"
                    class="icon"
                    aria-label={`Open ${agent.name} settings`}
                    title="Edit agent"
                    onclick={() => routeAgentSettings({ ...agent })}
                  ><MoreHorizontal size={15} /></button>
                </div>
              </li>
            {/each}
          </ul>
        {/if}
      </section>
      {#if peerAgents.length}
        {@const peerMatches = peerAgents.filter(agent => haystack(agent).includes(directoryQuery.trim().toLowerCase()))}
        <section class="agent-directory-section">
          <h2 class="agent-directory-section-title">Available agents <span>{peerMatches.length}</span></h2>
          {#if peerMatches.length === 0}
            <p class="hint">No peer agents match your search.</p>
          {:else}
            <ul class="agent-directory-list">
              {#each peerMatches as agent (agent.id)}
                {@const profile = agent as AgentProfile}
                {@const hostName = snapshot?.hosts.find(host => host.id === agent.hostId)?.name ?? 'Unknown host'}
                <li class="agent-row" class:disabled={profile.collaborationEnabled === false}>
                  <span class="agent-row-edit agent-row-readonly" aria-label={`${agent.name} (read-only)`}>
                    <span class="avatar">{@render avatarVisual(agent, 16)}</span>
                    <span class="agent-row-body">
                      <strong>{agent.name}</strong>
                      <small>{agent.description || (profile.expertise?.[0] ?? 'Peer agent')}</small>
                      <small class="agent-row-meta">
                        {friendlyProviderName(agent)}{agent.model ? ` · ${agent.model}` : ''} · {hostName}
                      </small>
                    </span>
                  </span>
                  <span class="agent-row-collab agent-row-collab-static">
                    <span>{profile.collaborationEnabled === false ? 'Collab off' : 'Collab on'}</span>
                  </span>
                  <div class="agent-row-actions">
                    <button
                      type="button"
                      class="primary"
                      onclick={() => { modal = null; openTaskComposer(null, agent.id); }}
                    >New chat</button>
                  </div>
                </li>
              {/each}
            </ul>
          {/if}
        </section>
      {/if}
    {/if}
    {#if adminAgents.length}
      {@const adminMatches = adminAgents.filter(agent => haystack(agent).includes(directoryQuery.trim().toLowerCase()))}
      <section class="agent-directory-section" aria-label="Monitter Admin">
        <h2 class="agent-directory-section-title">Monitter Admin</h2>
        {#if adminMatches.length === 0}
          <p class="hint">No system agents match your search.</p>
        {:else}
          <ul class="agent-directory-list">
            {#each adminMatches as agent (agent.id)}
              <li class="agent-row">
                <button type="button" class="agent-row-edit" aria-label={`Edit ${agent.name}`} onclick={() => routeAgentSettings({ ...agent })}>
                  <span class="avatar">{@render avatarVisual(agent, 16)}</span>
                  <span class="agent-row-body">
                    <strong>{agent.name}</strong>
                    <small>{agent.description || 'Handles Monitter interface requests'}</small>
                    <small class="agent-row-meta">{friendlyProviderName(agent)}{agent.model ? ` · ${agent.model}` : ''}</small>
                  </span>
                </button>
                <div class="agent-row-actions">
                  <button type="button" class="icon" aria-label={`Open ${agent.name} settings`} title="Edit agent" onclick={() => routeAgentSettings({ ...agent })}><MoreHorizontal size={15} /></button>
                </div>
              </li>
            {/each}
          </ul>
        {/if}
      </section>
    {/if}
  </div>
{/snippet}

{#snippet agentEditView()}
  {#if !agentDraft}
    {@const editAgentId = agentRoute.kind === 'edit' ? agentRoute.agentId : ''}
    {@const persisted = settingsAgents.find(agent => agent.id === editAgentId)}
    {#if persisted}
      {agentDraft = cloneAgent(persisted)}
    {:else if agentRoute.kind !== 'new'}
      {agentDraft = blankAgent()}
    {/if}
  {/if}
  {@const draft = agentDraft!}
  {@const providerKey = deriveProviderKey(draft)}
  {@const providerOption = getProviderOption(providerKey)}
  {@const providerCaps = capabilityFor(draft)}
  {@const normalizedPermission = normalizeStoredSandbox(draft)}
  {@const detectedFromLaunch = draft.provider === 'acp' && Boolean(draft.acp?.command)}
  {@const showMigrationNotice = draft.id && permissionMigrationNoticeVisible}
  {@const showAdvancedDefault = draft.provider === 'acp' || Boolean(draft.acp?.command) || Boolean(draft.acp?.args?.length)}
  <div class="agent-edit-shell">
    <header class="agent-edit-header">
      <button
        type="button"
        class="agent-back"
        aria-label="Back to agents"
        onclick={backToAgentDirectory}
      ><ArrowLeft size={14} aria-hidden="true" /> Back to agents</button>
      <div class="agent-edit-header-actions">
        <button
          type="button"
          class="danger-text"
          disabled={!draft.id || draft.internal === true || busy}
          onclick={beginDeleteAgent}
        ><Trash2 size={15} /> Delete</button>
        <button
          type="button"
          class="secondary"
          disabled={busy || !isAgentDirty(draft)}
          onclick={discardAgentEdits}
        >Discard changes</button>
        <button
          type="button"
          class="primary"
          disabled={busy || !draft.name.trim() || !isAgentDirty(draft)}
          onclick={() => { void saveAgent(); }}
        ><Save size={15} /> Save agent</button>
      </div>
    </header>
    {#if draft.internal}<p class="hint">Monitter Admin handles interface requests such as auto-naming. Choose its provider and model here; it stays hidden from chats and sidebars.</p>{/if}
    <form
      class="form agent-settings-form"
      onsubmit={(event) => {
        event.preventDefault();
        if (isAgentDirty(draft)) void saveAgent();
      }}
    >
      <div class="agent-name-row">
        <span class="avatar-large">{@render avatarVisual(draft, 28)}</span>
        <div class="agent-name-fields">
          <label>Name<input
            required
            disabled={draft.internal === true}
            bind:value={draft.name}
            oninput={() => markAgentDirty(draft.id)}
            placeholder="e.g. Product work"
          /></label>
          <label>Description<input
            bind:value={draft.description}
            oninput={() => markAgentDirty(draft.id)}
            placeholder="What this agent is responsible for"
          /></label>
        </div>
      </div>
      <label class="agent-avatar-row">Avatar <span class="optional">Optional</span>
        <input aria-label="Avatar image" type="file" accept="image/png,image/jpeg,image/webp" onchange={(event) => chooseAvatar(event.currentTarget.files?.[0])} />
        {#if avatarSrc(draft)}<span class="avatar-preview"><img src={avatarSrc(draft)!} alt="Current avatar" /><button type="button" onclick={() => { draft.avatar = null; markAgentDirty(draft.id); }}>Remove avatar</button></span>{/if}
        <small>PNG, JPEG, or WebP up to 2 MiB.</small>
      </label>
      <section class="agent-provider-card" aria-labelledby="agent-provider-heading">
        <div class="agent-provider-heading">
          <div>
            <h2 id="agent-provider-heading">{providerOption.friendlyName}</h2>
            <p>
              <ProviderIcon provider={providerOption.storedProvider} size={12} />
              {providerOption.subtitle}{draft.model ? ` · ${draft.model}` : ''}
            </p>
          </div>
          <button
            type="button"
            class="secondary"
            disabled={busy}
            onclick={() => { providerPickerOpen = !providerPickerOpen; }}
          >Change</button>
        </div>
        {#if detectedFromLaunch}
          <p class="agent-provider-notice">Provider detected from executable. Save to confirm.</p>
        {/if}
        {#if showMigrationNotice}
          <p class="agent-provider-notice" role="status">
            Your permissions were updated to the new format.
            <button type="button" class="link-button" onclick={dismissPermissionMigrationNotice}>Dismiss</button>
          </p>
        {/if}
        {#if providerPickerOpen}
          {@const query = providerPickerQuery.trim().toLowerCase()}
          {@const options = UI_PROVIDER_CATALOG.filter(option => !query || [option.friendlyName, option.subtitle, ...option.searchTerms].join(' ').toLowerCase().includes(query))}
          <div class="provider-picker" role="region" aria-label="Choose a provider">
            <label class="provider-picker-search">
              <Search size={14} aria-hidden="true" />
              <input
                aria-label="Find a provider"
                placeholder="Search providers"
                bind:value={providerPickerQuery}
                autocomplete="off"
              />
            </label>
            <div class="provider-picker-grid">
              {#each options as option (option.key)}
                <button
                  type="button"
                  class="provider-picker-tile"
                  class:selected={option.key === providerKey}
                  disabled={busy}
                  onclick={() => {
                    if (!agentDraft) return;
                    applyProviderChoice(agentDraft, option.key);
                    if (option.key === 'gemini' && snapshot?.hosts.find(host => host.id === agentDraft?.hostId)?.kind === 'ssh') {
                      agentDraft.acp = { command: 'agy_acp_server.par', args: [] };
                    }
                    agentDraft.sandbox = denormalizePermission(agentDraft.provider, clampLevelToCapability(agentDraft, normalizeStoredSandbox(agentDraft)));
                    providerPickerOpen = false;
                    providerPickerQuery = '';
                    markAgentDirty(agentDraft.id);
                  }}
                >
                  <strong>{option.friendlyName}</strong>
                  <small>{option.subtitle}</small>
                </button>
              {/each}
            </div>
          </div>
        {/if}
      </section>
      <section class="agent-permissions" aria-labelledby="agent-permissions-heading">
        <h2 id="agent-permissions-heading">Permissions</h2>
        <div class="permission-cards" role="radiogroup" aria-label="Permission level">
          {#each NORMALIZED_PERMISSIONS as level (level)}
            {@const supported = isLevelSupported(draft, level)}
            {@const reason = !supported ? providerCaps.hint : ''}
            <button
              type="button"
              role="radio"
              aria-label={friendlyPermissionLabel(level)}
              aria-checked={normalizedPermission === level}
              aria-disabled={!supported || undefined}
              class="permission-card"
              class:selected={normalizedPermission === level}
              class:disabled={!supported}
              disabled={busy || !supported}
              title={!supported ? reason : undefined}
              onclick={() => {
                if (!supported) return;
                const next = denormalizePermission(draft.provider, level);
                if (draft.sandbox !== next) {
                  draft.sandbox = next;
                  markAgentDirty(draft.id);
                }
              }}
            >
              <span class="permission-card-title">{friendlyPermissionLabel(level)}</span>
              <span class="permission-card-desc">{permissionDescription(level)}</span>
              {#if !supported}<span class="permission-card-reason">{reason}</span>{/if}
            </button>
          {/each}
        </div>
        <p class="hint">{providerCaps.hint}</p>
      </section>
      <details class="agent-profile">
        <summary>Collaboration profile</summary>
        <p>Saved profile details help other agents discover when to involve this agent.</p>
        <label>Expertise<textarea value={profileList((draft as AgentProfile).expertise)} oninput={(event) => { (draft as AgentProfile).expertise = parseProfileList(event.currentTarget.value); markAgentDirty(draft.id); }} placeholder="One area per line"></textarea></label>
        <label>Responsibilities<textarea value={profileList((draft as AgentProfile).responsibilities)} oninput={(event) => { (draft as AgentProfile).responsibilities = parseProfileList(event.currentTarget.value); markAgentDirty(draft.id); }} placeholder="One responsibility per line"></textarea></label>
        <label>Skills<textarea value={profileList((draft as AgentProfile).skills)} oninput={(event) => { (draft as AgentProfile).skills = parseProfileList(event.currentTarget.value); markAgentDirty(draft.id); }} placeholder="One skill per line"></textarea></label>
        <label class="check-row"><input type="checkbox" role="switch" checked={(draft as AgentProfile).collaborationEnabled !== false} disabled={isAgyHeadlessLaunch(draft.acp)} onchange={(event) => { (draft as AgentProfile).collaborationEnabled = event.currentTarget.checked; markAgentDirty(draft.id); }} /> Available for collaboration</label>
        <label class="check-row"><input type="checkbox" role="switch" checked={draft.terminalExecutionEnabled === true} disabled={draft.internal || isAgyHeadlessLaunch(draft.acp)} onchange={(event) => { draft.terminalExecutionEnabled = event.currentTarget.checked; markAgentDirty(draft.id); }} /> Allow host terminal requests</label>
        <p class="hint">Each terminal command needs your approval and runs with your host account's permissions. Read-only chats cannot request terminals.</p>
        {#if isAgyHeadlessLaunch(draft.acp)}<p class="hint">AGY CLI chats cannot receive Monitter collaboration tools. Choose Google's separately authenticated Antigravity ACP server in Advanced to use them.</p>{/if}
      </details>
      <label>Instructions<textarea
        bind:value={draft.instructions}
        oninput={() => markAgentDirty(draft.id)}
        placeholder="Guidance for new tasks"
      ></textarea></label>
      <div class="form-grid">
        <label>Model<AgentModelPicker draft={draft} saved={settingsAgents.find(agent => agent.id === draft?.id) ?? null} disabled={busy} onchange={(model) => { if (agentDraft) { agentDraft.model = model; markAgentDirty(agentDraft.id); } }} /></label>
        <label>Host<select bind:value={draft.hostId} onchange={(event) => { draft.hostId = event.currentTarget.value; if (snapshot?.hosts.find(host => host.id === draft.hostId)?.kind !== 'local' || draft.provider !== 'codex') draft.codexHome = null; if (snapshot?.hosts.find(host => host.id === draft.hostId)?.kind === 'ssh' && isAgyHeadlessLaunch(draft.acp)) draft.acp = { command: 'agy_acp_server.par', args: [] }; markAgentDirty(draft.id); }}
          >{#each snapshot?.hosts ?? [] as host}<option value={host.id}>{host.name} · {host.kind}</option>{/each}</select></label>
        <label>Folder<input bind:value={draft.cwd} oninput={() => markAgentDirty(draft.id)} placeholder="/path/to/project" /></label>
        {#if draft.provider === 'codex' && draft.hostId === localHost?.id}
          <label class="agent-account-row">Account<select aria-label="Account" bind:value={draft.codexHome} onchange={() => markAgentDirty(draft.id)}><option value={null}>Inherited default account</option>{#each codexAccountOptions(draft) as account (account.home)}<option value={account.home}>{account.label}</option>{/each}</select></label>
          <p class="agent-account-help">New chats use this account. Existing chats keep their pinned account.</p>
          {#if codexAccountsLoading}<p class="hint">Finding local Codex accounts…</p>{/if}
          {#if codexAccountsError}<p class="error" role="alert">Could not discover Codex accounts: {codexAccountsError}</p>{/if}
        {/if}
        <label>Colour<input type="color" bind:value={draft.color} onchange={() => markAgentDirty(draft.id)} /></label>
      </div>
      <details class="agent-profile">
        <summary>System One routing and backend <span class="optional">Optional</span></summary>
        <p>Classifies a new task before it starts. It can suggest a tier, or safely apply a model/reasoning mapping you choose. It never changes permissions, approvals, or the selected model when the user set one explicitly.</p>
        <label>System One backend override
          <select value={draft.decisionBackend ?? 'inherit'} disabled={busy} onchange={(event) => { draft.decisionBackend = event.currentTarget.value as Agent['decisionBackend']; markAgentDirty(draft.id); }}>
            <option value="inherit">Use global setting ({snapshot?.settings.systemOneBackend === 'laya' ? 'Local Laya' : 'TypeSafe'})</option>
            <option value="type_safe">TypeSafe</option>
            <option value="laya">Local Laya (127.0.0.1:8080)</option>
          </select>
        </label>
        {#if (draft.decisionBackend === 'inherit' || !draft.decisionBackend ? snapshot?.settings.systemOneBackend ?? 'type_safe' : draft.decisionBackend) === 'type_safe'}<p class="hint">TypeSafe requires <code>TYPESAFE_API_KEY</code> saved in Settings → Environment &amp; Secrets.</p>{:else}<p class="hint">Laya requires the local server at <code>http://127.0.0.1:8080/v1/systemone</code>. If it requires authentication, save <code>LAYA_API_KEY</code> in Environment &amp; Secrets. Monitter starts the configured local Laya service on demand when its model is available.</p>{/if}
        <label>Mode<select value={draft.jevRouting ?? 'inherit'} onchange={(event) => { draft.jevRouting = event.currentTarget.value as Agent['jevRouting']; if (!draft.jevModelTiers) draft.jevModelTiers = { fast: '', balanced: '', strong: '', frontier: '' }; markAgentDirty(draft.id); }}>
          <option value="inherit">Use global setting ({snapshot?.settings.systemOneRouting ?? 'off'})</option>
          <option value="off">Off</option>
          <option value="recommend">Recommend only</option>
          <option value="safe_auto">Safe auto-route</option>
        </select></label>
        {#if (draft.jevRouting === 'safe_auto' || ((!draft.jevRouting || draft.jevRouting === 'inherit') && snapshot?.settings.systemOneRouting === 'safe_auto')) && draft.jevModelTiers}
          <p class="hint">Map only the models this harness can use. A blank tier keeps this harness’s normal model. Any selected model is still validated by the provider before the task starts.</p>
          <JevTierModelPicker draft={draft} saved={settingsAgents.find(agent => agent.id === draft.id) ?? null} disabled={busy} onchange={(tier, modelId) => { if (agentDraft?.jevModelTiers) { agentDraft.jevModelTiers[tier] = modelId; markAgentDirty(agentDraft.id); } }} />
        {/if}
      </details>
      {#if !draft.internal}
        {@const jevDecisionsHost = snapshot?.hosts.find(host => host.id === draft.hostId)}
        {@const jevDecisionsSupported = jevDecisionsHost?.kind === 'local' && ['codex', 'claude', 'acp'].includes(draft.provider) && !isAgyHeadlessLaunch(draft.acp)}
        <details class="agent-jev-decisions" open={draft.jevDecisionsEnabled === true}>
          <summary>System One Decisions add-on <span class="optional">Optional</span></summary>
          <p>Provides separate <code>jev_choose</code> and <code>jev_assess</code> MCP tools for bounded choices and assessments, with guidance to treat their results as recommendations rather than authority. The tools use the selected backend and never grant or change agent permissions.</p>
          <p class="hint">Supported for local Codex, Claude, and ACP agents. Existing sessions keep their current tool configuration.</p>
          <label class="check-row">
            <input type="checkbox" role="switch" checked={draft.jevDecisionsEnabled === true} disabled={!jevDecisionsSupported || busy} onchange={(event) => { draft.jevDecisionsEnabled = event.currentTarget.checked; markAgentDirty(draft.id); }} />
            Enable System One Decisions for this agent
          </label>
          {#if !jevDecisionsSupported}<p class="hint">Choose a supported local Codex, Claude, or ACP agent to enable this add-on.</p>{/if}
        </details>
      {/if}
      <details class="agent-advanced" open={showAdvancedDefault}>
        <summary><span><strong>Advanced</strong><small>Executable, arguments and presets. Most agents don\u2019t need this.</small></span></summary>
        {#if draft.provider === 'acp'}
          <AcpAgentPicker hostId={draft.hostId} launch={draft.acp} disabled={busy} onchange={(launch, name) => { if (agentDraft) { agentDraft.acp = launch; if (isAgyHeadlessLaunch(launch)) { agentDraft.collaborationEnabled = false; agentDraft.jevDecisionsEnabled = false; } if (!agentDraft.name.trim() && name) agentDraft.name = name; markAgentDirty(agentDraft.id); } }} />
        {:else}
          <p class="hint">Nothing to configure for this provider.</p>
        {/if}
      </details>
    </form>
  </div>
{/snippet}

<Modal title="Hosts" open={modal === "hosts"} onclose={() => (modal = null)}
  ><div class="host-list">
    {#each snapshot?.hosts ?? [] as host}<button
        class="host-card"
        onclick={() => {
          hostDraft = { ...host };
          probe = null;
          modal = "host";
        }}
        ><span class="host-card-icon"
          >{#if host.kind === "ssh"}<Cloud size={17} />{:else}<HardDrive
              size={17}
            />{/if}</span
        ><span
          ><b>{host.name}</b><small
            >{host.kind === "ssh"
              ? `${host.user ? `${host.user}@` : ""}${host.address}${host.port ? `:${host.port}` : ""}`
              : host.defaultCwd || "This Mac"}</small
          ></span
        ><ChevronDown size={15} /></button
      >{/each}
    {#if !snapshot?.hosts.length}<p class="modal-copy">
        No hosts configured yet.
      </p>{/if}
    <button
      class="secondary add-host"
      onclick={() => {
        hostDraft = blankHost();
        probe = null;
        modal = "host";
      }}><Plus size={15} /> Add host</button
    >
  </div></Modal
>
<Modal
  title={hostDraft?.id ? "Host settings" : "Add host"}
  open={modal === "host"}
  onclose={() => (modal = null)}
  >{#if hostDraft}<form
      class="form"
      onsubmit={(event) => {
        event.preventDefault();
        saveHost();
      }}
    >
      <div class="segmented">
        <button
          type="button"
          class:chosen={hostDraft.kind === "local"}
          onclick={() => hostDraft && (hostDraft.kind = "local")}
          ><HardDrive size={15} /> This Mac</button
        ><button
          type="button"
          class:chosen={hostDraft.kind === "ssh"}
          onclick={() => hostDraft && (hostDraft.kind = "ssh")}
          ><Cloud size={15} /> SSH host</button
        >
      </div>
      <label
        >Name<input
          required
          bind:value={hostDraft.name}
          placeholder={hostDraft.kind === "local" ? "My Mac" : "e.g. Mira"}
        /></label
      >{#if hostDraft.kind === "ssh"}<div class="form-grid">
          <label
            >SSH alias or address<input
              required
              bind:value={hostDraft.address}
              placeholder="e.g. mira or server.example.com"
            /><small>Use the exact host name that works with SSH in Terminal. An alias and its .local address can use different keys and settings.</small></label
          ><label
            >User<input
              bind:value={hostDraft.user}
              placeholder="Use SSH config"
            /></label
          ><label
            >Port<input
              type="number"
              min="0"
              bind:value={hostDraft.port}
              placeholder="SSH config"
            /><small>0 uses your SSH config or its normal default.</small
            ></label
          ><label
            >Identity file<input
              bind:value={hostDraft.identityFile}
              placeholder="Use SSH config"
            /></label
          >
        </div>{/if}<label
        >Default folder<input
          bind:value={hostDraft.defaultCwd}
          placeholder="/path/to/workspace"
        /></label
      ><label
        >Codex CLI path<input
          bind:value={hostDraft.codexPath}
          placeholder="Leave blank to find Codex automatically"
        /></label
      >
      <details>
        <summary>Other harness paths</summary><label>Claude Code CLI<input bind:value={hostDraft.claudePath} /></label><label
          >OpenCode CLI<input bind:value={hostDraft.opencodePath} /></label
        ><label>Hermes CLI<input bind:value={hostDraft.hermesPath} /></label>
      </details>
      {#if probe}<div class:bad={!probe.ok} class="probe">
          <b>{probe.ok ? "Connection ready" : "Could not connect"}</b>
          <p>{probe.message}</p>
          {#each Object.entries(probe.versions) as [name, version]}<code
              >{name} {version}</code
            >{/each}
        </div>{/if}
      <footer>
        <button
          type="button"
          class="danger-text"
          disabled={!hostDraft.id || busy}
          onclick={() =>
            hostDraft?.id &&
            run(() => bridge.deleteHost(hostDraft!.id), "Host removed.").then(
              (ok) => ok && (modal = null),
            )}><Trash2 size={15} /> Delete</button
        ><span></span><button
          type="button"
          class="secondary"
          disabled={busy}
          onclick={checkHost}><Wifi size={15} /> Probe</button
        ><button class="primary" disabled={busy}
          ><Save size={15} /> Save host</button
        >
      </footer>
    </form>{/if}</Modal
>
<Modal
  title="Task settings"
  open={modal === "taskSettings"}
  onclose={() => (modal = null)}
  >{#if selectedTask}<form
      class="form"
      onsubmit={(event) => {
        event.preventDefault();
        renameTask();
      }}
    >
      <label
        >Task title<input
          data-autofocus
          required
          bind:value={renameTitle}
      /></label>
      <label>Project<select aria-label="Project" value={selectedTask.projectId ?? ''} disabled={busy} onchange={event=>moveTaskProject(selectedTask.id,event.currentTarget.value)}>
        <option value="">No project</option>{#each projects as project}<option value={project.id}>{project.name}</option>{/each}
      </select><small>Moving a chat keeps its current working folder and native session.</small></label>
      <footer>
        <button
          type="button"
          class="secondary"
          disabled={busy || selectedTask.status === "running"}
          onclick={async()=>{await archiveTask(selectedTask);modal=null}}><Archive size={15} /> Archive chat</button
        ><span></span><button
          type="button"
          class="secondary"
          onclick={() => (modal = null)}>Cancel</button
        ><button class="primary" disabled={busy || !renameTitle.trim()}
          ><Save size={15} /> Save title</button
        >
      </footer>
</form>{/if}</Modal
>
<Modal
  title="Hand off this chat"
  open={modal === "handoff"}
  onclose={() => (modal = null)}
  >{#if selectedTask}<form class="form" onsubmit={(event) => { event.preventDefault(); void handoffSelectedTask(); }}>
      <p class="hint">Monitter starts a fresh target session with a bounded recent transcript and this chat’s working folder. The original session, approvals and credentials stay where they are.</p>
      <label>Continue with<select aria-label="Target harness" bind:value={handoffAgentId} disabled={busy}>
        {#each visibleAgents.filter(agent => agent.id !== selectedTask.agentId) as agent}<option value={agent.id}>{agent.name} · {agent.provider}</option>{/each}
      </select></label>
      <label>Handoff note <span class="optional">Optional</span><textarea aria-label="Handoff note" bind:value={handoffNote} disabled={busy} placeholder="What should the next harness prioritise?"></textarea></label>
      <footer><button type="button" class="secondary" disabled={busy} onclick={() => (modal = null)}>Cancel</button><button class="primary" disabled={busy || !handoffAgentId}><ArrowRightLeft size={15}/>Hand off and continue</button></footer>
</form>{/if}</Modal
>
<Modal
  title="Fork this chat"
  open={modal === "fork"}
  onclose={() => (modal = null)}
  >{#if forkSourceTask}<form class="form" onsubmit={(event) => { event.preventDefault(); void forkSelectedMessage(); }}>
      <p class="hint">Copies this chat's visible user and agent messages through the selected message into a new tab. The original native session, tools, attachments, approvals and credentials are not copied. On your first send, the new agent receives the latest 32 copied messages as startup context (up to 2,500 characters each).</p>
      <label>Continue with<select aria-label="Fork target agent" value={forkAgentId} disabled={busy} onchange={(event) => changeForkAgent(event.currentTarget.value)}>
        {#each visibleAgents as agent}<option value={agent.id}>{agent.name} · {agent.provider}</option>{/each}
      </select></label>
      {#if forkTargetAgent}<label>Model for the new chat<select aria-label="Fork model" value={forkModelSettings?.model ?? ''} disabled={busy || forkCatalogLoading} onchange={(event) => changeForkModel(event.currentTarget.value)}>
        <option value="">Agent default{forkTargetAgent.model ? ` · ${forkTargetAgent.model}` : ''}</option>
        {#if forkModelSettings?.model && !forkCatalog?.models.some(model => model.id === forkModelSettings?.model)}<option value={forkModelSettings.model}>Current model · {forkModelSettings.model}</option>{/if}
        {#each forkCatalog?.models ?? [] as model (model.id)}<option value={model.id}>{model.name} · {model.id}</option>{/each}
      </select></label>{/if}
      {#if forkCatalogLoading}<p class="hint" role="status">Reading available models…</p>{:else if forkCatalogError}<p class="hint">{forkCatalogError} The current or default model remains available.</p>{/if}
      {#if forkError}<p class="error" role="alert">{forkError}</p>{/if}
      <footer><button type="button" class="secondary" disabled={busy} onclick={() => (modal = null)}>Cancel</button><button class="primary" disabled={busy || !forkAgentId}><GitFork size={15}/>Create fork</button></footer>
    </form>{/if}</Modal
>
<Modal
  title={channelDraft?.id ? "Edit channel" : "Create channel"}
  open={modal === "channel"}
  onclose={() => (modal = null)}
  >{#if channelDraft}<form
      class="form"
      onsubmit={(event) => {
        event.preventDefault();
        saveChannel();
      }}
    >
      <label
        >Name<input
          required
          bind:value={channelDraft.name}
          placeholder="e.g. Release work"
        /></label
      ><label
        >Description<input
          bind:value={channelDraft.description}
          placeholder="What this channel is for"
        /></label
      >
      <fieldset>
        <legend>Agents in this channel</legend
        >{#each visibleAgents as agent}<label class="check-row"
            ><input
              type="checkbox" role="switch"
              checked={channelDraft.agentIds.includes(agent.id)}
              onchange={() =>
                channelDraft &&
                (channelDraft.agentIds = channelDraft.agentIds.includes(
                  agent.id,
                )
                  ? channelDraft.agentIds.filter((id) => id !== agent.id)
                  : [...channelDraft.agentIds, agent.id])}
            /><span class="avatar small"
              >{@render avatarVisual(agent, 12)}</span
            >{agent.name}<small>{agent.provider}</small></label
          >{/each}
      </fieldset>
      <footer>
        <span></span><button
          type="button"
          class="secondary"
          onclick={() => (modal = null)}>Cancel</button
        ><button class="primary" disabled={busy}
          ><Save size={15} /> Save channel</button
        >
      </footer>
    </form>{/if}</Modal
>

<style>
  .live-channel-status { flex:none; min-height:0; max-height:120px; overflow:auto; padding:0 var(--chat-side-padding, clamp(25px,4vw,50px)); color:var(--danger,#bd655b); }
  .live-transcript-notice { margin:7px 0; white-space:pre-wrap; overflow-wrap:anywhere; font-size:12px; }
  .side-scroll, .brand, .agent-group, .project-group { position:relative; }
  .sidebar-mode-content { position:relative; }
  :global(.group-chevron) { transition:transform 150ms ease-out; }
  :global(*) {
    box-sizing: border-box;
  }
  :global(:root) {
    --terminal-background: #090b0d;
    --terminal-foreground: #e5e7eb;
    --paper-base: var(--app-light-paper, #f7f7f7);
    --sidebar-base: var(--app-light-sidebar, #f0f0f0);
    --panel-base: var(--app-light-panel, #ffffff);
    --line-base: var(--app-light-line, #d8d8d8);
    --soft-base: var(--app-light-soft, #eeeeee);
    --code-base: var(--app-light-code, #e8e8e8);
    --window-transparency: 18%;
    --surface-tint-factor: 0.5;
    --effective-surface-tint: calc(var(--surface-tint, 5%) * var(--surface-tint-factor));
    --paper: color-mix(in srgb, var(--accent) var(--effective-surface-tint), var(--paper-base));
    --sidebar: color-mix(in srgb, var(--accent) var(--effective-surface-tint), var(--sidebar-base));
    --panel: color-mix(in srgb, var(--accent) var(--effective-surface-tint), var(--panel-base));
    --line-colour: color-mix(in srgb, var(--accent) var(--effective-surface-tint), var(--line-base));
    --line: color-mix(in srgb, var(--line-colour) var(--border-opacity, 100%), transparent);
    --soft: color-mix(in srgb, var(--accent) var(--effective-surface-tint), var(--soft-base));
    --code: color-mix(in srgb, var(--accent) var(--effective-surface-tint), var(--code-base));
    --ink: var(--app-light-ink, #252525);
    --muted: var(--app-light-muted, #747474);
    --accent: var(--app-light-accent, #00a8f0);
    --accent-rgb: var(--app-light-accent-rgb, 0, 168, 240);
    --accent-ink: var(--app-light-accent-ink, #28764d);
    --on-accent: var(--app-light-on-accent, #000);
    --density-tabbar-height: 46px;
    --density-native-tabbar-height: 60px;
    --density-tabbar-inset: 6px;
    --density-control-size: 30px;
    --density-sidebar-scroll-y: 9px;
    --density-sidebar-row-y: 5px;
    --density-sidebar-task-y: 6px;
    --density-sidebar-group-top: 2px;
    --density-sidebar-group-bottom: 4px;
    --density-pane-header-y: 8px;
    --density-header-avatar-size: 30px;
    --density-detail-tabs-height: 32px;
    --density-detail-tab-height: 24px;
    --density-tab-min-height: 28px;
    --density-composer-margin-inline: 12px;
    --density-composer-margin-bottom: 12px;
    --density-draft-composer-margin-top: 12px;
    --mono: "IBM Plex Mono", ui-monospace, SFMono-Regular, Menlo, monospace;
    font-family: var(--interface-font, "IBM Plex Sans", system-ui, sans-serif);
    font-weight: var(--interface-font-weight, 400);
    color: var(--ink);
    background: var(--paper);
    font-synthesis: none;
  }
  :global(:root[data-density="tight"]) {
    --density-tabbar-height: 38px;
    --density-native-tabbar-height: 52px;
    --density-tabbar-inset: 4px;
    --density-control-size: 26px;
    --density-sidebar-scroll-y: 6px;
    --density-sidebar-row-y: 3px;
    --density-sidebar-task-y: 3px;
    --density-sidebar-group-top: 1px;
    --density-sidebar-group-bottom: 2px;
    --density-pane-header-y: 5px;
    --density-header-avatar-size: 26px;
    --density-detail-tabs-height: 28px;
    --density-detail-tab-height: 22px;
    --density-tab-min-height: 24px;
    --density-composer-margin-inline: 8px;
    --density-composer-margin-bottom: 8px;
    --density-draft-composer-margin-top: 8px;
  }
  :global(:root[data-density="spacious"]) {
    --density-tabbar-height: 54px;
    --density-native-tabbar-height: 68px;
    --density-tabbar-inset: 8px;
    --density-control-size: 34px;
    --density-sidebar-scroll-y: 14px;
    --density-sidebar-row-y: 8px;
    --density-sidebar-task-y: 9px;
    --density-sidebar-group-top: 4px;
    --density-sidebar-group-bottom: 6px;
    --density-pane-header-y: 11px;
    --density-header-avatar-size: 34px;
    --density-detail-tabs-height: 38px;
    --density-detail-tab-height: 30px;
    --density-tab-min-height: 32px;
    --density-composer-margin-inline: 18px;
    --density-composer-margin-bottom: 18px;
    --density-draft-composer-margin-top: 18px;
  }
  :global(:root[data-density="normal"]) {
    --density-composer-margin-inline: 12px;
    --density-composer-margin-bottom: 12px;
    --density-draft-composer-margin-top: 12px;
  }
  :global(:root[data-theme="dark"]) {
    --surface-tint-factor: 1;
    --paper-base: var(--app-dark-paper, #151515);
    --sidebar-base: var(--app-dark-sidebar, #0f0f0f);
    --panel-base: var(--app-dark-panel, #202020);
    --line-base: var(--app-dark-line, #3d3d3d);
    --soft-base: var(--app-dark-soft, #272727);
    --code-base: var(--app-dark-code, #292929);
    --ink: var(--app-dark-ink, #eeeeee);
    --muted: var(--app-dark-muted, #a4a4a4);
    --accent: var(--app-dark-accent, #00a8f0);
    --accent-rgb: var(--app-dark-accent-rgb, 0, 168, 240);
    --accent-ink: var(--app-dark-accent-ink, #72d69d);
    --on-accent: var(--app-dark-on-accent, #000);
    background: var(--paper);
  }
  :global(html),
  :global(body) {
    margin: 0;
    width: 100%;
    height: 100%;
    min-width: 0;
    overflow: hidden;
    overscroll-behavior: none;
    background: var(--paper);
  }
  :global(*) { scrollbar-width: thin; scrollbar-color: transparent transparent; }
  :global(*:hover) { scrollbar-color: color-mix(in srgb, #fff 10%, transparent) transparent; }
  :global(*::-webkit-scrollbar) { width:8px; height:8px; }
  :global(*::-webkit-scrollbar-track) { background:transparent; }
  :global(*::-webkit-scrollbar-thumb) { min-height:28px; border:2px solid transparent; border-radius:999px; background:transparent; background-clip:padding-box; transition:background-color 180ms ease; }
  :global(*:hover::-webkit-scrollbar-thumb) { background:color-mix(in srgb, #fff 10%, transparent); background-clip:padding-box; }
  :global(*::-webkit-scrollbar-corner) { background:transparent; }
  @media (prefers-reduced-motion:reduce) { :global(:root:not([data-motion="on"]) *::-webkit-scrollbar-thumb) { transition:none; } }
  :global(button),
  :global(input),
  :global(textarea),
  :global(select) {
    font: inherit;
  }
  :global(button) {
    border: 0;
    color: inherit;
    background: transparent;
    cursor: pointer;
  }
  /* Monitter keeps focus visually quiet: interaction state comes from the
     surrounding control, never browser-provided focus rings or glows. */
  :global(:focus),
  :global(:focus-visible) {
    outline: none !important;
    box-shadow: none !important;
  }
  :global(button:disabled) {
    cursor: not-allowed;
    opacity: 0.5;
  }
  .app-shell {
    position: relative;
    height: 100vh;
    min-height: 0;
    overflow: hidden;
    display: grid;
    grid-template-columns: 252px minmax(0, 1fr);
    background: var(--paper);
  }
  :global(:root[data-window-surface="translucent"]) {
    --paper: color-mix(in srgb, var(--paper-base) calc(100% - var(--window-transparency)), transparent);
    --sidebar: color-mix(in srgb, var(--sidebar-base) calc(100% - var(--window-transparency)), transparent);
    --panel: color-mix(in srgb, var(--panel-base) calc(100% - var(--window-transparency)), transparent);
  }
  :global(html[data-window-surface="glass"]),
  :global(html[data-window-surface="glass"] body),
  :global(html[data-window-surface="glass"]) .app-shell {
    background: transparent;
  }
  :global(:root[data-window-surface="glass"]) .app-shell {
    --paper: color-mix(in srgb, var(--paper-base) calc(100% - var(--window-transparency)), transparent);
    --sidebar: color-mix(in srgb, var(--sidebar-base) calc(100% - var(--window-transparency)), transparent);
    --panel: var(--panel-base);
    backdrop-filter: blur(22px) saturate(125%);
    -webkit-backdrop-filter: blur(22px) saturate(125%);
  }
  /* Tauri applies the preference as native WebView zoom. Browsers need an
     equivalent layout zoom: the inverse dimensions keep the scaled shell
     fitted to the visual viewport while every px/rem measurement scales as a
     single system. Embedded panes inherit the root shell's scale exactly once. */
  .app-shell.web-runtime {
    width: 100%;
    height: 100%;
    zoom: var(--browser-interface-scale, 1);
  }
  .sidebar {
    position: relative;
    container: sidebar / inline-size;
    --sidebar-menu-hover: color-mix(in srgb, var(--accent) 5%, transparent);
    --sidebar-menu-border: color-mix(in srgb, var(--accent) 12%, transparent);
    display: flex;
    min-height: 0;
    flex-direction: column;
    border-right: 1px solid var(--line);
    background: var(--sidebar);
  }
  /* Sidebar focus is represented on the focused control, not as an active-pane
     outline around the entire sidebar. Keep it consistent with usage rows. */
  .sidebar.keyboard-active::after { content:none; }
  :global(.app-shell.native-mac:not(.native-fullscreen)) .sidebar.keyboard-active::after { border-radius:16px 0 0 16px; }
  :global(:root:has([data-active-modal])) .sidebar.keyboard-active::after { content:none; }
  .sidebar .side-scroll :is(.agent-row, .task-row, .project-row, .channel-row) {
    opacity:.75;
    transition:opacity .14s ease, background-color .14s ease, box-shadow .14s ease;
  }
  .sidebar .side-scroll :is(.agent-row, .task-row, .project-row, .channel-row):hover,
  .sidebar .side-scroll :is(.agent-row, .task-row, .project-row, .channel-row):focus-within {
    opacity:1;
    background:var(--sidebar-menu-hover);
    box-shadow:inset 0 0 0 1px var(--sidebar-menu-border) !important;
  }
  .sidebar .side-scroll :is(.agent-row, .task-row, .project-row, .channel-row):focus-within button:focus-visible {
    background:transparent !important;
    box-shadow:none !important;
  }
  .sidebar .agent-rail .rail-avatar, .sidebar .project-rail .rail-project, .sidebar .activity-rail .rail-activity {
    opacity:.75;
    transition:opacity .14s ease, background-color .14s ease, border-color .14s ease;
  }
  .sidebar .agent-rail .rail-avatar:hover, .sidebar .agent-rail .rail-avatar:focus-visible,
  .sidebar .project-rail .rail-project:hover, .sidebar .project-rail .rail-project:focus-visible,
  .sidebar .activity-rail .rail-activity:hover, .sidebar .activity-rail .rail-activity:focus-visible {
    opacity:1;
    border-color:var(--sidebar-menu-border);
    background:var(--sidebar-menu-hover);
    box-shadow:none !important;
  }
  @media (prefers-reduced-motion:reduce) { .sidebar .side-scroll :is(.agent-row, .task-row, .project-row, .channel-row), .sidebar .agent-rail .rail-avatar, .sidebar .project-rail .rail-project, .sidebar .activity-rail .rail-activity { transition:none; } }
  .sidebar.sidebar-selected :is(.sidebar-tabs, .side-scroll, .agent-rail, .project-rail, .activity-rail, .rail-chats, .rail-project-chats) button:focus {
    outline:none !important;
    outline-offset:0;
    border-radius:5px;
    background:color-mix(in srgb,var(--accent) 5%,transparent);
    box-shadow:inset 0 0 0 1px color-mix(in srgb,var(--accent) 12%,transparent);
  }
  .brand {
    position: relative;
    height: 38px;
    flex-shrink: 0;
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 0 13px;
  }
  .brand strong {
    display: flex;
    align-items: center;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    align-self: center;
    font-size: calc(13px * var(--interface-font-ratio, 1));
    line-height: 1;
    opacity: 1;
    letter-spacing: -0.02em;
  }
  .brand-logo-button { appearance:none; position:absolute; left:50%; margin:0; padding:0; border:0; color:inherit; background:transparent; cursor:pointer; translate:-50% 0; }
  .sidebar-compressed .brand:has(.dashboard-launch) { flex-direction:column; height:auto; gap:4px; padding:6px 0; }
  .sidebar-compressed .dashboard-launch ~ .brand-logo-button,
  .mobile-navigation .dashboard-launch ~ .brand-logo-button { position:static; translate:none; margin-inline:auto; }
  .mobile-navigation .dashboard-launch ~ .brand-actions { margin-left:0; }
  .brand-logo-button:focus-visible { outline:2px solid var(--accent); outline-offset:3px; border-radius:5px; }
  .brand { height: var(--pane-tabbar-height,52px); box-sizing: border-box; }
  .brand-full { display:inline-block; width:110px; height:34px; vertical-align:middle; }
  .brand-full img { display:block; width:100%; height:100%; object-fit:contain; }
  .brand-short { display:none; width:25px; height:28px; overflow:hidden; position:relative; vertical-align:middle; }
  .brand-short img { display:block; width:100%; height:100%; object-fit:contain; }
  .brand-app-icon { width:32px; height:32px; flex:none; }
  .brand-app-icon img { display:block; width:100%; height:100%; object-fit:contain; }
  .brand:global([data-compact-wordmark="true"]) .brand-full { position:absolute; visibility:hidden; pointer-events:none; }
  .brand:global([data-compact-wordmark="true"]) .brand-short { display:inline-block; }
  .native-mac .brand { height: var(--pane-tabbar-height); padding-left: calc(92px / var(--interface-scale,1)); padding-right: 8px; padding-top: 0; padding-bottom: 0; gap: 4px; }
  .native-mac.native-fullscreen .brand { padding-left: 13px; }
  .native-mac.native-fullscreen.sidebar-collapsed { grid-template-columns: 48px minmax(0,1fr); }
  .native-mac .brand-actions { gap: 0; }
  .app-shell { --pane-tabbar-height: var(--density-tabbar-height); }
  .native-mac { --pane-tabbar-height: max(36px, calc(var(--density-native-tabbar-height) / var(--interface-scale, 1))); }
  .native-mac .topbar {
    height: var(--pane-tabbar-height);
    box-sizing: border-box;
    flex-shrink: 0;
    user-select: none;
    -webkit-user-select: none;
  }
  .icon {
    display: grid;
    place-items: center;
    width: var(--density-control-size);
    height: var(--density-control-size);
    border-radius: 6px;
  }
  .icon:hover,
  .quiet:hover {
    background: var(--soft);
  }
  .side-scroll {
    --scroll-fade: 20px;
    -webkit-mask-image: linear-gradient(to bottom, transparent 0, #000 var(--scroll-fade), #000 calc(100% - var(--scroll-fade)), transparent 100%);
    mask-image: linear-gradient(to bottom, transparent 0, #000 var(--scroll-fade), #000 calc(100% - var(--scroll-fade)), transparent 100%);
    flex: 1;
    min-height: 0;
    min-width: 0;
    overflow: auto;
    overscroll-behavior: contain;
    padding: var(--density-sidebar-scroll-y) 8px;
  }
  .sidebar-statistics {
    position:absolute; right:0; bottom:var(--sidebar-footer-safe-area,0px); left:0; z-index:4;
    min-width:0; border-top:1px solid var(--line);
    background:color-mix(in srgb,var(--sidebar) 96%,transparent);
    backdrop-filter:blur(12px); -webkit-backdrop-filter:blur(12px);
  }
  .statistics-body { overflow:visible; }
  .statistics-content { display:grid; gap:0; min-height:0; padding:4px 0 0; }
  .statistics-content :global(.usage-rings) { border:0; border-radius:0; background:transparent; }
  .statistics-content :global(.usage-rings.rings-only .usage-body) { padding:2px 4px 4px; }
  .statistics-content :global(.usage-rings.rings-only .usage-ring-wrap),
  .statistics-content :global(.usage-rings.rings-only .usage-ring) { width:36px; height:36px; }
  .statistics-content :global(.usage-rings.rings-only .usage-ring-label) { font-size:calc(7px * var(--interface-font-ratio,1)); }
  .sidebar-statistics-compact { position:absolute; right:0; bottom:var(--sidebar-footer-safe-area,0px); left:0; z-index:4; display:grid; place-items:center; height:41px; border-top:1px solid var(--line); background:var(--sidebar); }
  .sidebar-statistics-compact .compact-usage-control { width:100%; height:40px; border-radius:0; color:var(--muted); }
  .sidebar-statistics-compact .compact-usage-control:hover { color:var(--ink); background:var(--soft); }
  .sidebar-statistics::before {
    content:'';
    position:absolute;
    top:-44px;
    right:0;
    left:0;
    height:44px;
    pointer-events:none;
    background:linear-gradient(to bottom,transparent 0%,color-mix(in srgb,var(--sidebar) 94%,transparent) 100%);
  }
  .brand-actions { display:flex; flex:none; align-items:center; gap:2px; margin-left:auto; }
  .brand-action { color:var(--muted); }
  .brand-action:disabled { opacity:.45; }
  .sidebar-tabs-row { display:flex; flex:none; align-items:flex-end; gap:3px; min-height:32px; padding:6px 6px 0; border-bottom:1px solid var(--line); background:var(--sidebar); }
  .sidebar-tabs { display:flex; flex:1; min-width:0; align-items:flex-end; gap:3px; }
  .sidebar-tab-entry { display:flex; flex:1; align-self:flex-end; align-items:stretch; min-width:0; margin-bottom:-1px; border:1px solid transparent; border-bottom:0; border-radius:6px 6px 0 0; }
  .sidebar-tab { display:flex; flex:1; align-items:center; justify-content:center; gap:3px; min-width:0; min-height:25px; padding:0 3px; border:0; border-radius:5px 5px 0 0; color:var(--muted); font:calc(9px * var(--interface-font-ratio, 1)) var(--mono); letter-spacing:.08em; text-transform:uppercase; }
  .sidebar-tab :global(svg) { flex:none; }
  .sidebar-tab > span { flex:none; max-width:calc(100% - 15px); overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
  @media (hover:hover) and (pointer:fine) { .sidebar-tab:hover { background:var(--soft); color:var(--ink); } }
  .sidebar-tab-entry.active { position:relative; z-index:1; color:var(--ink); border-color:var(--line); background:var(--sidebar); }
  .sidebar-tab-entry.active .sidebar-tab { color:var(--ink); }
  .sidebar-tab-entry.active .sidebar-tab:hover { background:var(--sidebar); }
  .sidebar.modern-tabs .sidebar-tabs-row { min-height:max(28px, calc(var(--density-detail-tabs-height) - 2px)); height:max(28px, calc(var(--density-detail-tabs-height) - 2px)); padding:0; gap:0; align-items:stretch; }
  .sidebar.modern-tabs .sidebar-tabs { gap:0; align-items:stretch; }
  .sidebar.modern-tabs .sidebar-tab-entry { align-self:stretch; margin-bottom:0; border:0; border-top:1px solid var(--line); border-right:1px solid var(--line); border-radius:0; }
  .sidebar.modern-tabs .sidebar-tab-entry:first-child { border-left:0; }
  .sidebar.modern-tabs .sidebar-tab-entry:last-child { border-right:0; }
  .sidebar.modern-tabs .sidebar-tab-entry.active { margin-bottom:-1px; }
  .sidebar.modern-tabs .sidebar-tab { border-radius:0; }
  @container sidebar (max-width: 270px) {
    .sidebar-tab { gap:2px; padding-inline:2px; font-size:calc(8.5px * var(--interface-font-ratio, 1)); letter-spacing:.045em; }
  }
  @container sidebar (max-width: 230px) {
    .sidebar-tab { gap:0; }
    .sidebar-tab > span { display:none; }
  }
  .view-hint { margin: 5px 7px 10px; color: var(--muted); font-size: calc(10px * var(--interface-font-ratio, 1)); line-height: 1.5; }
  .activity-heading { margin:10px 8px 8px; color:var(--muted); font:600 calc(9.5px * var(--interface-font-ratio,1)) var(--mono); letter-spacing:.2em; text-transform:uppercase; }
  .activity-recent-heading { margin-top:18px; }
  .activity-list { display:grid; gap:6px; }
  .sidebar-parent-card { --activity-row-surface:var(--sidebar); display:flex; align-items:center; gap:8px; min-height:58px; min-width:0; padding:6px 8px; border-radius:11px; }
  .sidebar-parent-card:is(.current, :hover, :focus-within) { --activity-row-surface:color-mix(in srgb,var(--accent) 8%,var(--sidebar)); background:var(--activity-row-surface); }
  .sidebar-parent-card:focus-visible { outline:2px solid var(--accent); outline-offset:2px; }
  .sidebar-card-copy { display:grid; flex:1; gap:2px; min-width:0; }
  .sidebar-card-copy strong { min-width:0; overflow:hidden; color:var(--ink); font-size:calc(13px * var(--interface-font-ratio,1)); font-weight:600; line-height:1.25; text-overflow:ellipsis; white-space:nowrap; }
  .sidebar-card-copy small { min-width:0; overflow:hidden; margin:0; padding:0; color:var(--muted); font:calc(10px * var(--interface-font-ratio,1))/1.3 var(--interface-font,sans-serif); text-overflow:ellipsis; white-space:nowrap; }
  .project-card-mark { position:relative; display:grid; place-items:center; flex:none; width:32px; height:32px; border-radius:9px; color:var(--project-colour,var(--muted)); background:color-mix(in srgb,var(--project-colour,var(--muted)) 16%,var(--sidebar)); }
  .project-group { margin:0 0 8px; }
  .workspace-approval-list { display:grid; gap:4px; margin:2px 2px 13px; padding-bottom:11px; border-bottom:1px solid var(--line); }
  .workspace-approval { display:flex; align-items:center; gap:6px; min-width:0; padding:5px 4px; border:0; border-radius:5px; color:var(--ink); background:color-mix(in srgb,var(--accent) 8%,transparent); text-align:left; font-size:calc(10px * var(--interface-font-ratio, 1)); }
  .workspace-approval > span:last-child { overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
  .approval-badge { display:inline-flex; align-items:center; justify-content:center; margin-left:5px; min-width:16px; padding:1px 4px; border-radius:8px; color:var(--accent-ink); background:color-mix(in srgb,var(--accent) 18%,transparent); font-size:10px; }
  .agent-name[aria-pressed="true"] { color:var(--accent-ink); }
  .rail-approvals { display:grid; gap:4px; }
  .rail-approvals .workspace-approval { display:grid; place-items:center; width:28px; height:22px; padding:0; }
  .project-row { display:flex; align-items:center; gap:3px; min-width:0; }
  .folder-toggle { display:grid; place-items:center; flex:none; width:21px; height:24px; padding:0; border-radius:5px; color:var(--muted); }
  .folder-toggle:hover, .folder-toggle:focus-visible { background:var(--soft); color:var(--ink); }
  .project-name { display:flex; align-items:center; flex:1; min-width:0; gap:9px; padding:0; text-align:left; }
  .project-name :global(svg) { flex: none; }
  .overview-head .eyebrow { display:flex; align-items:center; gap:6px; }
  .project-identity { display:grid; gap:8px; }.project-identity legend { color:var(--muted); font-size:calc(11px * var(--interface-font-ratio, 1)); }.project-icon-options,.project-colour-options { display:flex; flex-wrap:wrap; gap:7px; }.project-icon-options > button { display:grid; place-items:center; width:34px; height:34px; border:1px solid var(--line); border-radius:7px; color:var(--project-colour); background:var(--panel); }.project-icon-options > button.selected { border-color:var(--project-colour); background:color-mix(in srgb,var(--project-colour) 14%,var(--panel)); }.project-colour-options > button { width:24px; height:24px; padding:0; border:2px solid transparent; border-radius:50%; background:var(--project-colour); }.project-colour-options > button.selected { border-color:var(--ink); outline:2px solid var(--panel); outline-offset:-4px; }.project-custom-colour { position:relative; display:grid; place-items:center; width:25px; height:25px; overflow:hidden; border:1px solid var(--line); border-radius:50%; }.project-custom-colour > span { position:absolute; width:1px; height:1px; overflow:hidden; clip:rect(0 0 0 0); }.project-custom-colour input { position:absolute; inset:-6px; width:38px; height:38px; padding:0; border:0; background:transparent; cursor:pointer; }
  .project-row .quiet { flex:none; width:19px; height:24px; }
  .unassigned-folder { display:flex; align-items:center; gap:9px; width:100%; color:var(--ink); text-align:left; }
  .unassigned-folder > :global(svg:last-child) { flex:none; margin-left:auto; color:var(--muted); }
  .project-overview-actions { display: flex; flex-wrap: wrap; gap: 8px; }
  .project-folders { display: grid; gap: 10px; margin: 20px 0; padding: 14px; border: 1px solid var(--line); border-radius: 8px; }
  .project-folders dt { display: flex; align-items: center; gap: 5px; color: var(--muted); font: calc(10px * var(--interface-font-ratio, 1)) var(--mono); }
  .project-folders dd { margin: 5px 0 0; overflow-wrap: anywhere; font: calc(12px * var(--interface-font-ratio, 1)) var(--mono); }
  .project-workspaces { display: grid; gap: 12px; }
  .project-workspaces h3 { margin: 0; font-size: calc(12px * var(--interface-font-ratio, 1)); }
  .project-workspaces p { margin: 0; }
  .task-workspace-preview { display: flex; align-items: flex-start; gap: 8px; margin: 0; padding: 10px; border: 1px solid var(--line); border-radius: 6px; color: var(--muted); }
  .task-workspace-preview > span { display: grid; gap: 5px; min-width: 0; }
  .task-workspace-preview b { font-size: calc(11px * var(--interface-font-ratio, 1)); }
  .task-workspace-preview code { overflow-wrap: anywhere; font: calc(11px * var(--interface-font-ratio, 1)) var(--mono); }
  .section-label {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: var(--density-sidebar-row-y) 7px;
    color: var(--muted);
    font: calc(10px * var(--interface-font-ratio, 1)) var(--mono);
    letter-spacing: 0.1em;
  }
  .section-label > button {
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    border-radius: 4px;
  }
  .section-label > button:hover {
    background: var(--soft);
  }
  .agent-group {
    margin: var(--density-sidebar-group-top) 0 var(--density-sidebar-group-bottom);
  }
  .agent-row {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: var(--density-sidebar-row-y) 5px;
  }
  .avatar {
    display: grid;
    flex: none;
    place-items: center;
    width: 23px;
    height: 23px;
    border-radius: 6px;
    color: var(--on-accent);
    background: var(--accent);
    font: calc(11px * var(--interface-font-ratio, 1)) var(--mono);
  }
  .mona-avatar-mark { display:grid; place-items:center; width:100%; height:100%; color:var(--on-accent); background:linear-gradient(145deg, color-mix(in srgb, var(--accent) 88%, white), var(--accent)); font:700 calc(14px * var(--interface-font-ratio, 1)) var(--mono); letter-spacing:-.08em; }
  .model-avatar-mark { display:grid; place-items:center; width:100%; height:100%; background:var(--soft); color:var(--ink); }
  .agent-avatar-toggle { position:relative; padding:0; border:0; overflow:hidden; cursor:pointer; }
  .avatar-toggle-overlay { position:absolute; inset:0; display:grid; place-items:center; background:rgba(0,0,0,.75); color:#fff; opacity:0; pointer-events:none; border-radius:inherit; }
  .agent-avatar-toggle:focus-visible .avatar-toggle-overlay { opacity:1; }
  @media (hover:hover) and (pointer:fine) { .agent-avatar-toggle:hover .avatar-toggle-overlay { opacity:1; } }
  .task-tree[hidden] { display:none; }
  .task-row.recent { opacity:.7; }
  .task-row.recent:focus-within { opacity:1; }
  @media (hover:hover) and (pointer:fine) { .task-row.recent:hover { opacity:1; } }
  .recents-divider { display:flex; align-items:center; gap:8px; margin:9px 8px 5px; color:var(--muted); font-size:11px; }
  .recents-divider::after { content:''; flex:1; height:1px; background:var(--line); }
  .agent-group > .task-tree > .recents-divider { position:relative; margin-left:calc(var(--thread-axis) + 10px); }
  .agent-group > .task-tree > .recents-divider::before {
    content:''; position:absolute; pointer-events:none;
    left:-10.5px; width:1px; top:-9px; bottom:-5px; background:var(--line);
  }
  .recents-divider :global(svg) { flex:none; }
  .agent-group > .task-tree > .recents-divider :global(svg) {
    position:absolute; left:-10px; top:50%; transform:translate(-50%,-50%);
    z-index:1; background:var(--sidebar); border-radius:50%;
  }
  .avatar.small {
    width: 20px;
    height: 20px;
  }
  .agent-name {
    display: grid;
    flex: 1;
    min-width: 0;
    text-align: left;
  }
  .agent-name b {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: calc(12.5px * var(--interface-font-ratio, 1));
    font-weight: 600;
  }
  .agent-name small {
    display:flex;
    align-items:center;
    gap:5px;
    overflow: hidden;
    color: var(--muted);
    text-overflow: ellipsis;
    white-space: nowrap;
    font: calc(9.5px * var(--interface-font-ratio, 1)) var(--mono);
  }
  .agent-runtime { display:inline-flex; min-width:0; align-items:center; gap:4px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
  .agent-location { display:inline-flex; flex:none; align-items:center; }
  .quiet {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    border-radius: 5px;
    color: var(--muted);
  }
  .agent-new-chat { flex: none; }
  .mobile-navigation .agent-new-chat { width: 44px; height: 44px; }
  .agent-group { --thread-axis: 16.5px; }
  .agent-group > .agent-row { position: relative; }
  .agent-group.has-chats > .agent-row::after {
    content: ""; position: absolute; pointer-events: none;
    left: calc(var(--thread-axis) - .5px); width: 1px;
    top: calc(50% + 11.5px); bottom: 0; background: var(--line);
  }
  .task-tree { margin-left:10px; border-left:1px solid var(--line); padding-left:7px; }
  .agent-group > .task-tree { margin:0; border:0; padding:0; }
  .agent-group.has-chats > .task-tree { padding-bottom: var(--density-sidebar-group-bottom); }
  .sidebar-task-branch { position:relative; min-width:0; }
  .agent-group > .task-tree > .sidebar-task-branch > .task-row { position: relative; padding-left: calc(var(--thread-axis) - 3px); }
  .agent-group > .task-tree > .sidebar-task-branch > .task-row::before {
    content: ""; position: absolute; pointer-events: none;
    left: calc(var(--thread-axis) - .5px); width: 1px;
    top: 0; bottom: 0; background: var(--line);
  }
  .agent-group > .task-tree > .sidebar-task-branch:last-child > .task-row::before { bottom: 50%; }
  .agent-group > .task-tree .task-select > .dot { position: relative; z-index: 1; }
  .side-scroll .agent-group > .agent-row { min-height:58px; padding:6px 8px; border-radius:11px; }
  .side-scroll .agent-group .agent-avatar-toggle { width:32px; height:32px; overflow:visible; border-radius:9px; }
  .side-scroll .agent-group .agent-avatar-toggle .model-avatar-mark { border-radius:inherit; color:inherit; background:transparent; }
  .side-scroll .agent-group .agent-name b { font-size:calc(13px * var(--interface-font-ratio,1)); }
  .side-scroll .agent-group .agent-name small { font:calc(10px * var(--interface-font-ratio,1))/1.3 var(--interface-font,sans-serif); }
  .side-scroll .agent-group.has-chats > .agent-row::after,
  .side-scroll .agent-group > .task-tree > .sidebar-task-branch > .task-row::before,
  .side-scroll .agent-group > .task-tree > .recents-divider::before { display:none; }
  .side-scroll .agent-group > .task-tree,
  .side-scroll .project-group > .task-tree { display:grid; gap:3px; margin:2px 0 0 22px; padding:0; border:0; }
  .side-scroll .agent-group > .task-tree[hidden] { display:none; }
  .side-scroll .agent-group > .task-tree > .sidebar-task-branch > .task-row { padding-left:6px; }
  .side-scroll .agent-group > .task-tree > .recents-divider { margin:8px 6px 4px; }
  .side-scroll .agent-group > .task-tree > .recents-divider :global(svg) { position:static; transform:none; background:transparent; }
  .sidebar-child-toggle { display:grid; place-items:center; flex:none; width:17px; height:20px; padding:0; color:var(--muted); border-radius:4px; }
  .sidebar-child-toggle:hover, .sidebar-child-toggle:focus-visible { color:var(--ink); background:var(--soft); }
  .sidebar-child-toggle :global(svg) { transition:transform var(--motion-navigation,180ms) ease; }
  .sidebar-child-toggle :global(svg.collapsed) { transform:rotate(-90deg); }
  .sidebar-child-group { position:relative; min-width:0; margin-left:25px; border-left:1px solid var(--line); }
  .sidebar-child-group[hidden] { display:none; }
  .sidebar-child-row { position:relative; min-width:0; padding-left:calc(10px + var(--child-depth) * 15px); }
  .sidebar-child-row::before { content:""; position:absolute; left:0; top:50%; width:calc(9px + var(--child-depth) * 15px); height:1px; background:var(--line); pointer-events:none; }
  .sidebar-child-select { display:flex; align-items:center; gap:7px; width:100%; min-width:0; padding:5px 7px; border-radius:5px; text-align:left; font-size:calc(11px * var(--interface-font-ratio,1)); }
  .sidebar-running-child { position:relative; isolation:isolate; }
  .sidebar-running-child > :is(.dot,.chat-copy,.activity-child-mark,.activity-child-copy,.sidebar-live-spinner) { position:relative; z-index:1; }
  .sidebar-child-select:hover, .sidebar-child-select:focus-visible { background:var(--paper); }
  .sidebar-child-select .chat-copy { min-width:0; }
  .sidebar-child-select .chat-meta { font-size:calc(9px * var(--interface-font-ratio,1)); }
  .sidebar-child-select > .dot { flex:none; }
  @media(prefers-reduced-motion:reduce) { :global(:root:not([data-motion="on"])) .sidebar-child-toggle :global(svg) { transition:none; } }
  .task-row,
  .channel-row {
    display: flex;
    align-items: center;
    gap: 7px;
    width: 100%;
    min-width: 0;
    padding: var(--density-sidebar-task-y) 7px;
    border-radius: 5px;
    text-align: left;
    font-size: calc(11.5px * var(--interface-font-ratio, 1));
  }
  .task-row { position:relative; isolation:isolate; }
  .task-row:not(.sidebar-card-task) > .task-select { position:relative; z-index:1; }
  .sidebar-live-spinner { position:relative; z-index:2; display:grid; place-items:center; flex:none; width:18px; height:18px; margin-left:auto; color:var(--accent); filter:drop-shadow(0 0 4px color-mix(in srgb,var(--accent) 55%,transparent)); pointer-events:none; }
  .sidebar-live-spinner :global(svg) { animation:sidebar-running-spin 1.15s linear infinite; }
  @keyframes sidebar-running-spin { to { transform:rotate(360deg); } }
  :global([data-motion="off"]) .sidebar-live-spinner :global(svg) { animation:none; }
  @media (prefers-reduced-motion:reduce) { :global(:root:not([data-motion="on"])) .sidebar-live-spinner :global(svg) { animation:none; } }
  .task-row:hover,
  .task-row.current,
  .channel-row:hover {
    background: var(--paper);
  }
  .activity-list .activity-task {
    --activity-row-surface:var(--sidebar);
    position:relative;
    isolation:isolate;
    min-height:58px;
    gap:6px;
    padding:6px 8px;
    border-radius:11px;
  }
  .activity-list .activity-task:is(.current, :hover, :focus-within) {
    --activity-row-surface:color-mix(in srgb,var(--accent) 8%,var(--sidebar));
    background:var(--activity-row-surface);
  }
  .side-scroll .grouped-task { --activity-row-surface:var(--sidebar); position:relative; isolation:isolate; min-height:50px; gap:5px; padding:5px 6px; border-radius:9px; }
  .side-scroll .grouped-task:is(.current, :hover, :focus-within) { --activity-row-surface:color-mix(in srgb,var(--accent) 8%,var(--sidebar)); background:var(--activity-row-surface); }
  .grouped-task .activity-task-content { gap:9px; }
  .grouped-task .activity-avatar { width:24px; height:24px; border-radius:7px; font-size:calc(11px * var(--interface-font-ratio,1)); }
  .grouped-task .activity-status-dot { right:-3px; bottom:-3px; width:8px; height:8px; border-width:1.5px; }
  .grouped-task .activity-task-title { display:block; width:100%; overflow:hidden; color:var(--ink); font-size:calc(12px * var(--interface-font-ratio,1)); font-weight:400; line-height:1.2; text-overflow:ellipsis; white-space:nowrap; }
  .grouped-task.recent .activity-task-title { font-weight:200; }
  .grouped-task .activity-task-meta { display:flex; align-items:center; gap:4px; min-width:0; overflow:hidden; font-size:calc(10px * var(--interface-font-ratio,1)); line-height:1.25; white-space:nowrap; }
  .activity-task-tile { position:absolute; z-index:0; inset:0; width:100%; height:100%; padding:0; border:0; border-radius:inherit; color:inherit; background:transparent; cursor:pointer; }
  .activity-task-tile:focus-visible { outline:2px solid var(--accent); outline-offset:2px; }
  .sidebar-card-task:has(.activity-task-tile:focus-visible) { outline:2px solid var(--accent); outline-offset:2px; }
  .activity-task-content { position:relative; z-index:1; display:flex; align-items:center; flex:1; gap:10px; min-width:0; pointer-events:none; }
  .sidebar-card-task :global(.observer-indicator) { position:relative; z-index:2; }
  .activity-task-copy { display:grid; flex:1; gap:2px; min-width:0; }
  .activity-task .activity-task-title { display:block; width:100%; overflow:hidden; color:var(--ink); font-size:calc(13px * var(--interface-font-ratio,1)); font-weight:400; line-height:1.25; text-overflow:ellipsis; white-space:nowrap; }
  .activity-task.recent .activity-task-title { font-weight:200; }
  .activity-task .activity-task-meta { display:flex; align-items:center; gap:4px; min-width:0; overflow:hidden; font-size:calc(10px * var(--interface-font-ratio,1)); line-height:1.3; white-space:nowrap; }
  .activity-agent-name, .activity-host { min-width:0; overflow:hidden; text-overflow:ellipsis; }
  .activity-time { flex:none; margin-left:auto; text-align:right; }
  .activity-subagents { display:inline-flex; align-items:center; justify-content:center; gap:3px; flex:none; min-width:27px; height:19px; padding:0 6px; border:1px solid color-mix(in srgb,#48a4ff 45%,transparent); border-radius:999px; color:#0565b8; background:linear-gradient(135deg,color-mix(in srgb,#75b9ff 23%,transparent),color-mix(in srgb,#368fff 11%,transparent)); box-shadow:inset 0 1px 0 color-mix(in srgb,white 55%,transparent),0 0 8px color-mix(in srgb,#53a7ff 18%,transparent); font:700 calc(10px * var(--interface-font-ratio,1))/1 var(--mono); white-space:nowrap; cursor:pointer; pointer-events:auto; }
  .activity-subagents:hover { border-color:#5cb1ff; background:color-mix(in srgb,#75b9ff 29%,transparent); }
  .sidebar.sidebar-selected .activity-subagents:focus-visible { outline:2px solid #4c9feb; outline-offset:2px; }
  .activity-subagents-sparkle { color:#2b9aff; font-size:10px; line-height:1; filter:drop-shadow(0 0 3px color-mix(in srgb,#4aa8ff 70%,transparent)); animation:activity-sparkle 2.8s ease-in-out infinite; }
  @keyframes activity-sparkle { 0%,100% { opacity:.65; transform:scale(.88); } 50% { opacity:1; transform:scale(1.12); } }
  @media (prefers-reduced-motion:reduce) { :global(:root:not([data-motion="on"])) .activity-subagents-sparkle { animation:none; } }
  :global([data-theme='dark']) .activity-subagents { color:#b6dbff; }
  .side-scroll .activity-child-group { display:grid; gap:2px; margin:2px 0 3px 27px; border:0; }
  .side-scroll .activity-child-group[hidden] { display:none; }
  .side-scroll .activity-child-row { padding:0; }
  .side-scroll .activity-child-row::before { display:none; }
  .side-scroll .activity-child-select { gap:8px; padding:7px; border:1px solid transparent; border-radius:8px; color:var(--ink); background:transparent; font:inherit; }
  .side-scroll .activity-child-select:hover { background:var(--soft); }
  .side-scroll .activity-child-select.selected { border-color:color-mix(in srgb,var(--accent) 38%,var(--line)); background:color-mix(in srgb,var(--accent) 9%,var(--panel)); }
  .sidebar.sidebar-selected .side-scroll .activity-child-select:focus-visible { outline:2px solid var(--accent); outline-offset:2px; }
  .activity-child-mark { display:grid; place-items:center; flex:none; width:20px; height:20px; border-radius:6px; color:var(--on-accent); background:var(--accent); font:600 calc(9px * var(--interface-font-ratio,1))/1 var(--mono); }
  .activity-child-copy { display:grid; flex:1; gap:2px; min-width:0; }
  .activity-child-heading { display:flex; align-items:center; gap:7px; min-width:0; }
  .activity-child-heading strong { min-width:0; overflow:hidden; font-size:calc(12px * var(--interface-font-ratio,1)); font-weight:550; text-overflow:ellipsis; white-space:nowrap; }
  .activity-child-status { display:inline-flex; align-items:center; gap:4px; flex:none; color:var(--muted); font:calc(9px * var(--interface-font-ratio,1)) var(--mono); text-transform:uppercase; letter-spacing:.03em; }
  .activity-child-status i { width:5px; height:5px; border-radius:50%; background:var(--accent); box-shadow:0 0 0 3px color-mix(in srgb,var(--accent) 17%,transparent); }
  .activity-child-copy small { overflow:hidden; color:var(--muted); font-size:calc(10px * var(--interface-font-ratio,1)); text-overflow:ellipsis; white-space:nowrap; }
  @container (max-width:420px) { .activity-child-status { display:none; } }
  .activity-avatar {
    position:relative;
    display:grid;
    place-items:center;
    flex:none;
    width:32px;
    height:32px;
    border-radius:9px;
    color:var(--ink);
    background:var(--soft);
    font:700 calc(15px * var(--interface-font-ratio,1)) var(--mono);
    letter-spacing:-.05em;
  }
  .activity-avatar.mona { color:#073043; background:#20afd1; }
  .activity-avatar.codex { color:#d6e1e4; background:#263840; }
  .activity-avatar.claude { color:#f0b08d; background:#48342c; }
  .activity-avatar.opencode { color:#b4c2ff; background:#282f57; }
  .activity-status-dot { position:absolute; right:-4px; bottom:-4px; width:10px; height:10px; border:2px solid var(--activity-row-surface); border-radius:50%; background:#84969a; }
  .activity-status-dot.running { background:radial-gradient(circle at 35% 25%,color-mix(in srgb,white 78%,var(--accent)),var(--accent) 65%); box-shadow:0 0 0 2px color-mix(in srgb,var(--accent) 25%,transparent),0 0 8px color-mix(in srgb,var(--accent) 70%,transparent); animation:sidebar-running-glow 2.4s ease-in-out infinite; }
  .activity-status-dot.running::after { content:'✦'; position:absolute; left:50%; top:50%; transform:translate(-50%,-50%); color:white; font:7px/1 sans-serif; text-shadow:0 0 3px white; }
  @keyframes sidebar-running-glow { 50% { box-shadow:0 0 0 3px color-mix(in srgb,var(--accent) 32%,transparent),0 0 12px var(--accent); } }
  :global([data-motion="off"]) .activity-status-dot.running { animation:none; }
  @media (prefers-reduced-motion:reduce) { :global(:root:not([data-motion="on"])) .activity-status-dot.running { animation:none; } }
  .activity-status-dot.error { background:#e88683; }
  .activity-status-dot.interrupted { background:#d2ab75; }
  .task-select { display:flex; align-items:center; gap:7px; min-width:0; flex:1; padding:0; text-align:left; }
  .task-select > span:last-child { flex:1; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
  .workspace-tab-icon { display:grid; place-items:center; flex:none; position:relative; z-index:1; color:var(--muted); background:var(--sidebar); }
  .workspace-tab-row .task-select { min-height:var(--density-tab-min-height); }
  .workspace-tab-row .task-select:disabled { opacity:.5; cursor:not-allowed; }
  .mobile-navigation .workspace-tab-row .task-select { min-height:40px; }
  .chat-copy { display: grid; gap: 3px; }
  .chat-copy > span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .chat-meta { font-size: calc(9.5px * var(--interface-font-ratio, 1)); color: var(--muted); }
  .chat-actions { display:flex; align-items:center; flex:none; gap:1px; opacity:0; pointer-events:none; }
  .sidebar-card-task .chat-actions { position:relative; z-index:2; }
  .task-row:focus-within .chat-actions { opacity:1; pointer-events:auto; }
  @media (hover:hover) and (pointer:fine) { .task-row:hover .chat-actions { opacity:1; pointer-events:auto; } }
  @media (hover:hover) and (pointer:fine) {
    .task-row > .chat-actions {
      position:absolute;
      z-index:4;
      top:50%;
      right:4px;
      transform:translateY(-50%);
      padding:2px;
      border-radius:6px;
      background:color-mix(in srgb,var(--sidebar) 90%,transparent);
      box-shadow:0 1px 5px color-mix(in srgb,#000 18%,transparent);
      backdrop-filter:blur(5px);
    }
    .task-row:has(> .sidebar-live-spinner) > .chat-actions { right:26px; }
  }
  .chat-actions button { display:grid; place-items:center; width:20px; height:22px; padding:0; color:var(--muted); border-radius:4px; }
  .chat-actions button:hover { background:var(--soft); color:var(--ink); }
  .agent-chats { margin-top:24px; display:grid; gap:6px; }
  .channel-row span {
    overflow: hidden;
    flex: 1;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .task-row small,
  .channel-row small {
    color: var(--muted);
    font: calc(9px * var(--interface-font-ratio, 1)) var(--mono);
  }
  .empty-tree {
    margin: 5px 7px;
    color: var(--muted);
    font-size: calc(11px * var(--interface-font-ratio, 1));
  }
  .dot {
    flex: none;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: #999999;
  }
  .dot.running {
    background: var(--accent);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 17%, transparent);
  }
  .dot.error {
    background: #c44c4c;
  }
  .dot.completed {
    background: #72957a;
  }
  .channels-label {
    margin-top: 10px;
  }
  .channel-row {
    color: var(--muted);
  }
  .side-empty {
    padding: 19px 10px;
    color: var(--muted);
    text-align: center;
    font-size: calc(12px * var(--interface-font-ratio, 1));
  }
  .side-empty :global(svg) {
    opacity: 0.6;
  }
  .text-button {
    color: var(--accent-ink);
    font-size: calc(12px * var(--interface-font-ratio, 1));
  }
  .pane-grid { display: flex; min-width: 0; min-height: 0; overflow: hidden; }
  .app-shell.mobile-navigation:not(.embedded) {
    display:flex; flex-direction:column; position:fixed; left:0;
    top:var(--scaled-mobile-viewport-top,0px);
    width:100%;
    height:var(--scaled-mobile-viewport-height,100dvh);
  }
  .mobile-navigation > .sidebar, .mobile-navigation > .pane-grid {
    position:absolute; inset:0; width:100%; box-sizing:border-box;
    padding-top:env(safe-area-inset-top,0px); padding-bottom:env(safe-area-inset-bottom,0px);
    transition:transform .24s cubic-bezier(.22,.61,.36,1), visibility 0s .24s;
    background:var(--paper);
  }
  .mobile-navigation > .sidebar { border-right:0; transform:translateX(0); background:var(--sidebar); }
  .mobile-navigation .brand { padding-inline:8px; gap:0; }
  .mobile-navigation .brand-action { width:44px; height:44px; }
  .mobile-navigation > .pane-grid { --mobile-bottom-inset:env(safe-area-inset-bottom,0px); flex-direction:column; transform:translateX(100%); visibility:hidden; }
  .mobile-navigation.mobile-task-chat > .pane-grid { --mobile-bottom-inset:max(0px,calc(env(safe-area-inset-bottom,0px) - 12px)); padding-bottom:var(--mobile-bottom-inset); }
  .mobile-navigation > .pane-grid::before { content:''; position:absolute; inset:0 0 auto; height:env(safe-area-inset-top,0px); background:var(--sidebar); pointer-events:none; z-index:1; }
  .mobile-bottom-effect { --bottom-glow-strength:10%; position:absolute; inset:auto 0 0; height:calc(var(--mobile-bottom-inset) + 1px); overflow:hidden; pointer-events:none; z-index:1; background:color-mix(in srgb,var(--accent) var(--bottom-glow-strength),var(--paper)); }
  .mobile-bottom-effect.subagent-bottom-effect { background:var(--panel); }
  .mobile-detail-bottom-fill { position:absolute; right:0; bottom:0; z-index:23; box-sizing:border-box; width:min(max(260px,var(--right-sidebar-width,340px)),calc(100% - 24px)); height:calc(var(--mobile-bottom-inset) + 1px); border-left:1px solid var(--line); background:var(--sidebar); pointer-events:none; }
  .mobile-bottom-effect :global(.sparkle-glow) { display:none; }
  :global(:root[data-theme="dark"]) .mobile-bottom-effect { --bottom-glow-strength:20%; }
  @media (prefers-color-scheme:dark) { :global(:root[data-theme="system"]) .mobile-bottom-effect { --bottom-glow-strength:20%; } }
  .mobile-navigation.mobile-main > .sidebar { transform:translateX(-100%); visibility:hidden; }
  .mobile-navigation.mobile-main > .pane-grid { transform:translateX(0); visibility:visible; transition-delay:0s; }
  .mobile-navigation:not(.mobile-main) > .sidebar { visibility:visible; transition-delay:0s; }
  .mobile-navigation :global(textarea), .mobile-navigation :global(input:not([type=checkbox]):not([type=radio]):not([type=range])) {
    font-size:max(16px,var(--chat-font-size,13px));
  }
  .mobile-navigation :global(.composer textarea) { min-height:36px; resize:none; }
  .mobile-navigation :global(.composer:not(.expanded) textarea) { max-height:min(35dvh,240px); overflow-y:auto; }
  .mobile-navigation :global(.composer:not(.expanded)) { margin-bottom:0; }
  .mobile-navigation:global([data-keyboard-composer=true]) { --pane-tabbar-height:52px; }
  .mobile-navigation:global([data-keyboard-composer=true]) > .pane-grid { padding-bottom:0; }
  .mobile-navigation:global([data-keyboard-composer=true]) > .pane-grid > .mobile-bottom-effect { display:none; }
  .mobile-navigation:global([data-keyboard-composer=true]) > .pane-grid > .mobile-detail-bottom-fill { display:none; }
  .mobile-navigation:global([data-keyboard-composer=true]) :global(.composer:not(.expanded)) { margin-bottom:4px; }
  .mobile-navigation:global([data-keyboard-composer=true]) :global(.draft-layout) { padding:8px 12px; align-content:start; mask-image:none; -webkit-mask-image:none; }
  .mobile-navigation:global([data-keyboard-composer=true]) :global(.draft-content > :not(.composer)) { display:none; }
  .mobile-navigation:global([data-keyboard-composer=true]) :global(.draft-composer.composer) { width:100%; margin:0; }
  @media (prefers-reduced-motion:reduce) {
    :global(:root:not([data-motion="on"])) .mobile-navigation > .sidebar,
    :global(:root:not([data-motion="on"])) .mobile-navigation > .pane-grid { transition:none; }
  }
  .mobile-navigation .workspace > .topbar { display:flex; height:52px; box-sizing:border-box; align-items:center; padding:4px; gap:4px; }
  .mobile-navigation .agent-row, .mobile-navigation .task-row, .mobile-navigation .channel-row, .mobile-navigation .project-row { min-height:44px; }
  .mobile-navigation .compact-tabs .tab-picker-list > .tab-entry,
  .mobile-navigation .compact-tabs .tab-picker-list > .tab-entry > .tab { min-height:44px; }
  .mobile-navigation .mobile-back { flex:none; width:44px; height:44px; padding:0; color:#fff; }
  .mobile-navigation .topbar > .tabs { align-self:stretch; }
  .mobile-navigation .topbar > .top-actions { padding:0; gap:0; }
  .mobile-navigation .top-actions > .icon { width:44px; height:44px; }
  .settings-surface { container-type:inline-size; flex:1; min-width:0; min-height:0; overflow:hidden; display:flex; }
  .settings-surface.settings-hidden { display:none; }
  .pane-expand-control { flex:none; }
  .overview-expand { order:99; flex:none; }
  .draft-expand { float:right; }
  .terminal-surface { position:relative; display:flex; flex-direction:column; flex:1; min-height:0; overflow:hidden; background:var(--terminal-background,#090b0d); }
  .terminal-pane-overlay { position:absolute; top:2px; right:10px; z-index:2; display:flex; pointer-events:none; }
  .terminal-pane-overlay > .pane-expand-control { pointer-events:auto; background:color-mix(in srgb,var(--terminal-background,#090b0d) 80%,transparent); }
  .terminal-surface :global(.terminal-pane) { flex:1; height:auto; }
  .tab-expanded > .topbar { display:none; }
  .workspace {
    container: workspace-pane / inline-size;
    flex: 1; width: 100%; height: 100%;
    position: relative;
    display: flex;
    min-width: 0;
    min-height: 0;
    flex-direction: column;
  }
  .topbar {
    position:relative;
    display: flex;
    align-items: stretch;
    justify-content: space-between;
    height: var(--pane-tabbar-height);
    padding: var(--density-tabbar-inset) var(--density-tabbar-inset) 0;
    gap: 10px;
    flex-shrink: 0;
    border-bottom: 0;
    background: linear-gradient(var(--line), var(--line)) left bottom / 100% 1px no-repeat, var(--sidebar);
    transition:transform .18s ease, margin-top .18s ease;
  }
  .pane-surface[data-pane-autohide="true"] { overflow:visible; }
  .workspace.auto-hide-tabs > .topbar { margin-top:calc(-1 * var(--pane-tabbar-height) + 3px); transform:translateY(0); position:relative; z-index:10; }
  .workspace.auto-hide-tabs.tab-revealed > .topbar, .workspace.auto-hide-tabs > .topbar:hover, .workspace.auto-hide-tabs > .topbar:focus-within { margin-top:0; transform:translateY(0); }
  .workspace.auto-hide-tabs:not(.tab-revealed) > .topbar:not(:hover):not(:focus-within) .tab-entry { border:0; border-radius:0; background:color-mix(in srgb,var(--tab-strip-color,var(--accent)) 52%,var(--sidebar)); }
  .workspace.auto-hide-tabs:not(.tab-revealed) > .topbar:not(:hover):not(:focus-within) .tab-entry.active { background:var(--tab-strip-color,var(--accent)); }
  .workspace.auto-hide-tabs:not(.tab-revealed) > .topbar:not(:hover):not(:focus-within) .tab-entry > * { visibility:hidden; }
  .workspace.auto-hide-tabs:not(.tab-revealed) > .topbar:not(:hover):not(:focus-within) .tab-entry::after { content:""; position:absolute; z-index:4; right:0; bottom:0; left:0; height:3px; background:color-mix(in srgb,var(--tab-strip-color,var(--accent)) 58%,var(--sidebar)); pointer-events:none; }
  .workspace.auto-hide-tabs:not(.tab-revealed) > .topbar:not(:hover):not(:focus-within) .tab-entry.active::after { background:var(--tab-strip-color,var(--accent)); }
  .workspace.auto-hide-tabs:not(.tab-revealed) > .topbar:not(:hover):not(:focus-within) .tab-entry[data-tab-kind='task'] { --tab-strip-color:var(--muted); }
  .workspace.auto-hide-tabs:not(.tab-revealed) > .topbar:not(:hover):not(:focus-within) .tab-entry[data-tab-kind='task'][data-tab-status='running'] { --tab-strip-color:var(--accent); }
  .workspace.auto-hide-tabs:not(.tab-revealed) > .topbar:not(:hover):not(:focus-within) .tab-entry[data-tab-kind='task'][data-tab-status='error'] { --tab-strip-color:#c44c4c; }
  .workspace.auto-hide-tabs:not(.tab-revealed) > .topbar:not(:hover):not(:focus-within) .tab-entry[data-tab-kind='task'][data-tab-status='completed'] { --tab-strip-color:#72957a; }
  .workspace.auto-hide-tabs:not(.tab-revealed) > .topbar:not(:hover):not(:focus-within) .tab-entry[data-tab-kind='draft'] { --tab-strip-color:#8b91a0; }
  .workspace.auto-hide-tabs:not(.tab-revealed) > .topbar:not(:hover):not(:focus-within) .tab-entry[data-tab-kind='channel'] { --tab-strip-color:#6d91cf; }
  .workspace.auto-hide-tabs:not(.tab-revealed) > .topbar:not(:hover):not(:focus-within) .tab-entry[data-tab-kind='terminal'] { --tab-strip-color:var(--terminal-foreground,#aab4c0); }
  .workspace.auto-hide-tabs:not(.tab-revealed) > .topbar:not(:hover):not(:focus-within) .tab-entry[data-tab-kind='browser'] { --tab-strip-color:#63a7bb; }
  .workspace.auto-hide-tabs:not(.tab-revealed) > .topbar:not(:hover):not(:focus-within) .tab-entry[data-tab-kind='git'] { --tab-strip-color:#d08c4a; }
  .workspace.auto-hide-tabs:not(.tab-revealed) > .topbar:not(:hover):not(:focus-within) .tab-entry[data-tab-kind='settings'] { --tab-strip-color:#a284cd; }
  .workspace.auto-hide-tabs:not(.tab-revealed) > .topbar:not(:hover):not(:focus-within) .tab-entry[data-tab-kind='empty'] { --tab-strip-color:#8b91a0; }
  @media (prefers-reduced-motion:reduce) { :global(:root:not([data-motion="on"])) .topbar { transition:none; } }
  .workspace-context { display:grid; place-items:center; flex:none; width:var(--density-control-size); padding-bottom:var(--density-tabbar-inset); color:var(--muted); }
  .top-actions {
    display: flex;
    align-items: center;
    gap: 14px;
    flex-shrink: 0;
    padding-bottom: var(--density-tabbar-inset);
  }
  .sidebar { --sidebar-statistics-height:147px; }
  .sidebar.sidebar-compressed { --sidebar-statistics-height:41px; }
  .sidebar .side-scroll { padding-bottom:calc(var(--sidebar-statistics-height) + var(--sidebar-footer-safe-area,0px) + 12px); }
  .sidebar .agent-rail { padding-bottom:calc(var(--sidebar-statistics-height) + var(--sidebar-footer-safe-area,0px) + 12px); }
  .mobile-navigation { --sidebar-footer-safe-area:env(safe-area-inset-bottom,0px); }
  .mobile-navigation .sidebar-statistics,
  .mobile-navigation .sidebar-statistics-compact { bottom:0; padding-bottom:max(0px,calc(var(--sidebar-footer-safe-area) - 12px)); }
  .new-task,
  .primary {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 7px;
    border-radius: 6px;
    padding: 8px 11px;
    color: var(--on-accent);
    background: var(--accent);
    font-size: calc(12px * var(--interface-font-ratio, 1));
    font-weight: 600;
    box-shadow: inset 0 -1px rgba(0, 0, 0, 0.14);
  }
  .secondary {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    border: 1px solid var(--line);
    border-radius: 6px;
    padding: 8px 11px;
    background: var(--panel);
    font-size: calc(12px * var(--interface-font-ratio, 1));
  }
  .secondary:hover {
    background: var(--soft);
  }
  .compact {
    padding: 7px 9px;
  }
  .danger {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    border: 1px solid color-mix(in srgb, #bd4c43 34%, var(--line));
    border-radius: 6px;
    padding: 7px 9px;
    color: #b54b43;
    font-size: calc(12px * var(--interface-font-ratio, 1));
  }
  .preview-banner {
    position: absolute;
    z-index: 10;
    top: 64px;
    right: 20px;
    display: flex;
    align-items: center;
    gap: 8px;
    max-width: calc(100% - 40px);
    padding: 9px 10px;
    border: 1px solid var(--line);
    border-radius: 7px;
    background: var(--panel);
    box-shadow: 0 7px 18px rgba(0, 0, 0, 0.14);
    font-size: calc(12px * var(--interface-font-ratio, 1));
  }
  .preview-banner {
    left: 50%;
    right: auto;
    transform: translateX(-50%);
    color: var(--muted);
    white-space: nowrap;
  }
  .loading {
    display: grid;
    flex: 1;
    place-content: center;
    justify-items: center;
    gap: 10px;
    color: var(--muted);
    font-size: calc(13px * var(--interface-font-ratio, 1));
  }
  .loading :global(svg) {
    animation: spin 1s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  .empty-pane { flex:1;min-width:0;min-height:0;overflow:auto;display:grid;place-items:center;padding:20px; }
  .markdown-document { flex:1;min-width:0;min-height:0;overflow:auto;overscroll-behavior:contain;padding:clamp(20px,4vw,48px);color:var(--ink); }
  .markdown-document > header,.document-body,.image-document-body,.document-error,.document-loading { max-width:800px;margin-inline:auto; }
  .image-document-body { display:grid; place-items:center; }
  .image-document-body img { max-width:100%; height:auto; border-radius:8px; background:repeating-conic-gradient(color-mix(in srgb, var(--ink) 6%, transparent) 0% 25%, transparent 0% 50%) 0 0/20px 20px; }
  .markdown-document.report-document { display:flex; flex-direction:column; overflow:hidden; }
  .markdown-document.report-document > header,.markdown-document.report-document .report-document-body { max-width:none;margin-inline:0; }
  .report-document-body { flex:1; min-height:0; display:flex; }
  .report-document-body iframe { flex:1; width:100%; height:100%; border:1px solid var(--line); border-radius:8px; background:#fff; }
  .markdown-document > header { display:flex;align-items:flex-start;justify-content:space-between;gap:20px;margin-bottom:28px;padding-bottom:18px;border-bottom:1px solid var(--line); }
  .markdown-document h1 { margin:6px 0 8px;font-size:clamp(24px,3vw,34px);line-height:1.2;overflow-wrap:anywhere; }
  .document-path { margin:0;color:var(--muted);font:12px var(--mono);overflow-wrap:anywhere; }
  .document-body { font-size:15px;line-height:1.75; }
  .document-body :global(.markdown h1),.document-body :global(.markdown h2),.document-body :global(.markdown h3) { line-height:1.3;margin:1.4em 0 .55em; }
  .document-body :global(.markdown h1) { font-size:1.9em; }
  .document-body :global(.markdown h2) { font-size:1.5em; }
  .document-body :global(.markdown h3) { font-size:1.2em; }
  .document-body :global(.markdown pre) { overflow-x:auto;text-overflow:clip; }
  .document-error { color:#b84c44; }
  .document-loading { color:var(--muted); }
  .pane-choices { display:flex;flex-wrap:wrap;justify-content:center;gap:16px; }
  .pane-choice { display:flex;align-items:center;gap:12px;padding:20px 24px;border:1px solid var(--line);border-radius:10px;background:var(--panel);color:var(--muted); }
  .pane-choice:hover { color:var(--ink);background:var(--soft);border-color:var(--accent); }
  .pane-choice:focus { color:var(--ink);background:var(--soft);border-color:var(--accent); }
  .overview {
    --scroll-fade: 20px;
    -webkit-mask-image: linear-gradient(to bottom, transparent 0, #000 var(--scroll-fade), #000 calc(100% - var(--scroll-fade)), transparent 100%);
    mask-image: linear-gradient(to bottom, transparent 0, #000 var(--scroll-fade), #000 calc(100% - var(--scroll-fade)), transparent 100%);
    flex: 1;
    min-height: 0;
    overflow: auto;
    overscroll-behavior: contain;
    padding: 52px clamp(30px, 6vw, 82px);
  }
  .overview-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 30px;
    max-width: 1040px;
    margin: auto;
  }
  .eyebrow {
    margin: 0 0 8px;
    color: var(--muted);
    font: calc(10px * var(--interface-font-ratio, 1)) var(--mono);
    letter-spacing: 0.12em;
  }
  .overview-create-actions { display:flex; flex-wrap:wrap; align-items:center; gap:8px; flex-shrink:0; }
  .workspace-health { display:flex; flex-wrap:wrap; align-items:center; gap:8px; margin:0 0 12px; font-size:calc(11px * var(--interface-font-ratio,1)); color:var(--muted); }
  .connection-light { width:7px; height:7px; flex:none; border-radius:50%; background:var(--muted); }
  .connection-light.connected { background:var(--accent); }
  .overview-create-actions button { white-space:nowrap; }
  .dashboard-overview .overview-head { flex-wrap:wrap; }
  .overview h1,
  .conversation h1 {
    margin: 0;
    font-size: calc(28px * var(--interface-font-ratio, 1));
    font-weight: 600;
    letter-spacing: -0.045em;
  }
  .overview-head > div > p:last-child {
    max-width: 600px;
    margin: 9px 0 0;
    color: var(--muted);
    font-size: calc(13px * var(--interface-font-ratio, 1));
    line-height: 1.55;
  }
  .onboarding {
    display: flex;
    gap: 20px;
    max-width: 1040px;
    margin: 40px auto 30px;
    padding: 24px;
    border: 1px solid color-mix(in srgb, var(--accent) 35%, var(--line));
    border-radius: 11px;
    background: var(--panel);
  }
  .onboard-number {
    color: var(--accent-ink);
    font: 600 calc(13px * var(--interface-font-ratio, 1)) var(--mono);
  }
  .onboarding h2 {
    margin: 0;
    font-size: calc(15px * var(--interface-font-ratio, 1));
  }
  .onboarding p {
    max-width: 600px;
    margin: 6px 0 14px;
    color: var(--muted);
    font-size: calc(13px * var(--interface-font-ratio, 1));
    line-height: 1.5;
  }
  .overview-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    align-items: start;
    gap: 18px;
    max-width: 1040px;
    margin: 30px auto;
  }
  .status-group {
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--panel);
  }
  .status-group header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 14px 15px 10px;
    border-bottom: 1px solid var(--line);
  }
  .status-group h2 {
    margin: 0;
    font-size: calc(12px * var(--interface-font-ratio, 1));
    font-weight: 600;
  }
  .status-group header span {
    padding: 2px 5px;
    border-radius: 3px;
    color: var(--muted);
    background: var(--soft);
    font: calc(10px * var(--interface-font-ratio, 1)) var(--mono);
  }
  /* Failed chats lead the board; the badge carries the state without recolouring the card. */
  .status-group.attention { border-color: color-mix(in srgb, var(--danger, #bd655b) 45%, var(--line)); }
  .status-group.attention header span { color: var(--danger, #bd655b); background: color-mix(in srgb, var(--danger, #bd655b) 14%, transparent); }
  .status-group > p {
    margin: 15px;
    color: var(--muted);
    font-size: calc(12px * var(--interface-font-ratio, 1));
  }
  .overview-task {
    display: flex;
    align-items: center;
    gap: 9px;
    width: 100%;
    padding: 10px 13px;
    border-bottom: 1px solid var(--line);
    text-align: left;
  }
  .overview-task:hover {
    background: var(--soft);
  }
  .overview-task:last-child { border-bottom: 0; }
  .overview-task div {
    display: grid;
    flex: 1;
    min-width: 0;
    gap: 2px;
  }
  .overview-task b {
    overflow: hidden;
    font-size: calc(12px * var(--interface-font-ratio, 1));
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .overview-task small,
  .overview-task > span:last-child {
    color: var(--muted);
    font: calc(10px * var(--interface-font-ratio, 1)) var(--mono);
  }
  .overview-task > span:last-child {
    white-space: nowrap;
  }
  .task-layout {
    position: relative;
    display: grid;
    flex: 1;
    min-height: 0;
    grid-template-columns: minmax(0, 1fr) 292px;
    grid-template-rows: auto minmax(0, 1fr);
  }
  .idea-list-surface{flex:1;min-height:0;min-width:0;overflow:hidden}
  .project-ideas-action{min-width:44px;min-height:44px}
  .task-watch-toggle{display:flex;align-items:center;gap:5px;min-height:44px;border:0;background:transparent;color:var(--muted);padding:8px;flex:none}
  .task-watch-toggle.mobile-icon-only{min-width:44px;justify-content:center}
  .task-watch-toggle[aria-pressed=true]{color:var(--accent)}
  .task-watch{grid-column:1;grid-row:1 / -1;position:relative;min-width:0;min-height:0;display:flex;flex-direction:column;overflow:hidden}
  .watch-scroll{flex:1;min-height:0;overflow:auto;padding-bottom:80px;overscroll-behavior:contain}
  .watch-interject{position:absolute;bottom:8px;left:50%;transform:translateX(-50%);width:min(680px,calc(100% - 16px));display:flex;justify-content:center;max-height:calc(100% - 16px);z-index:4}
  .watch-interject.open{display:block;overflow:auto;border:1px solid var(--line);border-radius:12px;background:var(--panel);box-shadow:0 6px 28px #0002}
  .watch-interject-heading{display:flex;justify-content:space-between;align-items:center;padding:4px 12px;font-size:12px;color:var(--muted)}
  .watch-interject-heading button,.watch-interject-trigger{min-height:44px;border:0;border-radius:10px;background:var(--panel);color:var(--ink);padding:8px 16px}
  .watch-interject-trigger{box-shadow:0 3px 16px #0002;border:1px solid var(--line)}
  .watch-interject :global(.composer){margin:0;border:0;border-radius:0}
  .watch-delivery{margin:12px 20px;padding:12px;border:1px solid var(--line);border-radius:8px;overflow-wrap:anywhere}
  .watch-layout>.run-detail[hidden]{display:none}
  .task-layout.detail-hidden { grid-template-columns: minmax(0, 1fr); }
  .pane-task-header { grid-column: 1 / -1; grid-row: 1; }
  .task-layout > .conversation { grid-column: 1; grid-row: 2; }
  .task-layout > .run-detail { grid-column: 2; grid-row: 2; }
  .pane-task-header > .task-actions { margin-left:auto; }
  .compact-detail > .pane-task-header { position:relative; z-index:13; }
  .conversation {
    --chat-content-max-width: 900px;
    position:relative;
    display: flex;
    min-width: 0;
    min-height: 0;
    flex: 1;
    flex-direction: column;
    overflow-y: auto;
    overscroll-behavior: contain;
  }
  .tabs {
    display: flex;
    align-items: stretch;
    gap: 3px;
    min-width: 0;
    flex: 1;
    overflow-x: auto;
    overflow-y: hidden;
    overscroll-behavior: contain;
    scrollbar-width: none;
  }
  .tab-picker-trigger { display:none; }
  .workspace:not(.compact-tabs) .tabs {
    /* Keep the trailing border inside the scrollport even when zoom rounds its
       maximum scroll offset to a fractional pixel. */
    padding-inline-end: 2px;
    -webkit-mask-image: linear-gradient(to right, transparent, #000 var(--tab-fade-left, 0px), #000 calc(100% - var(--tab-fade-right, 0px)), transparent);
    mask-image: linear-gradient(to right, transparent, #000 var(--tab-fade-left, 0px), #000 calc(100% - var(--tab-fade-right, 0px)), transparent);
  }
  .edit-tab { display:none; }
  .tab-picker-list { display:contents; }
  .tab {
    display: flex;
    align-items: center;
    gap: 7px;
    flex-shrink: 0;
    max-width: 260px;
    min-height: var(--density-tab-min-height);
    padding: 0 9px;
    border: 1px solid transparent;
    border-bottom: 0;
    border-radius: 6px 6px 0 0;
    color: var(--muted);
    font-size: calc(11.5px * var(--interface-font-ratio, 1));
  }
  .tab.active {
    color: var(--ink);
    border-color: var(--line);
    background: color-mix(in srgb, var(--paper) 50%, transparent);
  }
  .tab-entry { position:relative; display: flex; align-items: stretch; flex-shrink: 0; border: 1px solid transparent; border-bottom: 0; border-radius: 6px 6px 0 0; }
  .tab-entry.active { color: var(--ink); border-color: var(--line); background: var(--paper); }
  .tab-entry.active .tab { color: var(--ink); }
  .tab span:last-child { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .tab-entry .tab { max-width: 210px; padding-right:31px; }
  .tab-kind-icon { position:relative; display:grid; flex:none; place-items:center; width:13px; height:13px; }
  .tab-shortcut { display:none; }
  .tab-status { position:absolute; z-index:2; right:3px; top:50%; display:grid; place-items:center; width:22px; height:24px; transform:translateY(-50%); pointer-events:none; transition:opacity .12s ease; }
  .tab-entry:focus-within .tab-status { opacity:0; }
  @media (hover:hover) and (pointer:fine) { .tab-entry:hover .tab-status { opacity:0; } }
  .close-tab { position:absolute; z-index:2; right:3px; top:50%; display:grid; place-items:center; width:22px; height:24px; transform:translateY(-50%); color:var(--muted); border-radius:4px; opacity:0; pointer-events:none; transition:opacity .12s ease; }
  .tab-entry:focus-within .close-tab { opacity:1; pointer-events:auto; }
  @media (hover:hover) and (pointer:fine) { .tab-entry:hover .close-tab { opacity:1; pointer-events:auto; } }
  .close-tab:hover, .tab:hover { background: var(--soft); }
  .tab.active:hover, .tab-entry.active .tab:hover { background: var(--paper); }
  .browser-tab.active, .browser-tab.active .tab:hover { background: var(--panel); }
  .terminal-tab.active, .terminal-tab.active .tab:hover { background: var(--terminal-background); }
  .terminal-tab.active .tab, .terminal-tab.active .close-tab { color: var(--terminal-foreground); }
  .terminal-tab.active .close-tab:hover { background: #252a31; }
  /* Only the ancestor mode flag is global; child rules stay scoped. This avoids
     expensive ancestor expansion through recursive workspace snippets in dev. */
  :global(.compact-tabs) {
    .tabs.tab-picker { position:relative; overflow:visible; min-width:0; }
    .tab-picker-trigger { display:flex; align-items:center; justify-content:space-between; gap:8px; width:100%; min-width:0; padding:0 8px; border:1px solid var(--line); border-radius:7px; color:var(--ink); background:var(--panel); font:calc(12px * var(--interface-font-ratio, 1)) var(--interface-font, sans-serif); text-align:left; }
    .tab-picker-trigger > span { overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
    .tab-picker-trigger :global(svg) { flex:none; transition:transform .16s ease; }
    .tab-picker-open .tab-picker-trigger :global(svg) { transform:rotate(180deg); }
    .tab-picker-list { position:absolute; z-index:40; top:calc(100% + 6px); left:0; right:0; display:grid; gap:3px; max-height:min(60vh,420px); padding:5px; overflow:auto; border:1px solid var(--line); border-radius:8px; background:var(--panel); box-shadow:0 10px 26px #0003; opacity:0; visibility:hidden; pointer-events:none; transform:translateY(-6px); transition:opacity .16s ease,transform .16s ease,visibility .16s step-end; }
    .tab-picker-open .tab-picker-list { opacity:1; visibility:visible; pointer-events:auto; transform:translateY(0); transition:opacity .16s ease,transform .16s ease; }
    /* Bound tab matching to this picker instead of recursively nested panes. */
    .tab-picker-list > .tab-entry { width:100%; min-height:max(36px, calc(var(--density-tab-min-height) + 12px)); border:1px solid transparent; border-radius:5px; background:transparent; }
    .tab-picker-list > .tab-entry.active { border-color:var(--line); background:var(--soft); }
    .tab-picker-list > .tab-entry:hover, .tab-picker-list > .tab-entry:focus-within { background:var(--soft); }
    .tab-picker-list > .tab-entry.active:hover, .tab-picker-list > .tab-entry.active:focus-within { background:var(--soft); }
    .tab-picker-list > .tab-entry > .tab { flex:1; width:0; min-width:0; max-width:none; min-height:max(36px, calc(var(--density-tab-min-height) + 12px)); padding-right:8px; border:0; border-radius:5px; background:transparent; }
    .tab-picker-list > .tab-entry > .edit-tab { position:static; display:grid; place-items:center; flex:none; width:44px; height:44px; padding:0; border:0; border-radius:4px; transform:none; color:var(--muted); opacity:1; pointer-events:auto; }
    .tab-picker-list > .tab-entry > .close-tab { position:static; display:grid; place-items:center; flex:none; width:44px; height:44px; padding:0; border:0; border-radius:4px; transform:none; color:var(--muted); opacity:0; pointer-events:none; }
    .tab-picker-list > .tab-entry > .tab-status { position:absolute; z-index:3; right:0; top:0; display:grid; place-items:center; width:44px; height:44px; padding:0; transform:none; color:var(--muted); opacity:1; pointer-events:none; }
    .tab-picker-list > .tab-entry:hover > .tab-status, .tab-picker-list > .tab-entry:focus-within > .tab-status { opacity:0; }
    .tab-picker-list > .tab-entry:hover > .close-tab, .tab-picker-list > .tab-entry:focus-within > .close-tab { opacity:1; pointer-events:auto; }
    .tab-picker-list > .tab-entry > .edit-tab:disabled { opacity:.5; }
    .tab-picker-list > .tab-entry > .edit-tab:focus-visible, .tab-picker-list > .tab-entry > .close-tab:focus-visible { outline:2px solid var(--accent); outline-offset:-2px; }
    .tab-picker-list > .tab-entry:hover > .tab, .tab-picker-list > .tab-entry:focus-within > .tab { background:transparent; }
  }
  .workspace.compact-tabs > .topbar { padding-block:var(--density-tabbar-inset); }
  .workspace.compact-tabs > .topbar > .workspace-context,
  .workspace.compact-tabs > .topbar > .top-actions { padding-bottom:0; }
  .mobile-navigation .workspace.compact-tabs > .topbar { padding-block:4px; }
  .mobile-navigation .compact-tabs > .topbar { position:relative; }
  .mobile-navigation .compact-tabs .tabs.tab-picker { position:static; }
  .mobile-navigation .compact-tabs .tab-picker-list { top:100%; left:0; right:0; border-radius:0 0 8px 8px; }
  .workspace.modern-tabs:not(.compact-tabs) > .topbar { height:max(30px, calc(var(--pane-tabbar-height) - 4px)); padding:0; gap:0; }
  .modern-tabs:not(.compact-tabs) .tabs { gap:0; }
  .modern-tabs:not(.compact-tabs) .tab-entry { border:0; border-right:1px solid var(--line); border-radius:0; }
  .modern-tabs:not(.compact-tabs) .tab-entry:first-child { border-left:0; }
  .modern-tabs:not(.compact-tabs) > .topbar:has(> .workspace-context) .tab-entry:first-child { border-left:1px solid var(--line); }
  .mobile-navigation .workspace.modern-tabs:not(.compact-tabs) > .topbar { border-top:1px solid var(--line); }
  .mobile-navigation .modern-tabs:not(.compact-tabs) > .topbar:has(> .mobile-back) .tab-entry:first-child { border-left:1px solid var(--line); }
  .modern-tabs:not(.compact-tabs) .tab { border:0; border-radius:0; }
  .modern-tabs:not(.compact-tabs) .tab-entry:not(.active):hover { background:var(--soft); }
  .modern-tabs:not(.compact-tabs) .tab-entry:not(.active):hover { box-shadow:inset 0 -1px 0 var(--line); }
  .modern-tabs:not(.compact-tabs) .tab-entry > .tab:hover { background:transparent; }
  .modern-tabs:not(.compact-tabs) .workspace-context { padding:0; }
  .modern-tabs:not(.compact-tabs) .top-actions { padding:0 8px; }
  @media (prefers-reduced-motion:reduce) {
    :global(:root:not([data-motion="on"])) .compact-tabs .tab-picker-trigger :global(svg),
    :global(:root:not([data-motion="on"])) .compact-tabs .tab-picker-list { transition:none; }
  }
  .conversation-head {
    background: var(--paper);
    -webkit-backdrop-filter: none;
    backdrop-filter: none;
    display: flex;
    flex-shrink: 0;
    overflow: visible;
    align-items: flex-start;
    justify-content: space-between;
    gap: 20px;
    padding: 25px clamp(25px, 4vw, 50px) 17px;
    border-bottom: 1px solid var(--line);
  }
  .task-heading {
    padding-top: 20px;
  }
  .conversation-head h1 {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    font-size: calc(22px * var(--interface-font-ratio, 1));
  }
  .conversation-head h1 :global(.animated-title) { display: block; min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  .task-actions {
    display: flex;
    flex: none;
    align-items: center;
    gap: 7px;
  }
  .message {
    max-width: 100%;
    margin: 0 0 24px;
  }
  .message.user.tinted { border-color:color-mix(in srgb, var(--accent) 32%, var(--soft)); background:color-mix(in srgb, var(--accent) 16%, var(--panel)); }
  .message.user {
    margin-left: auto;
    padding: 12px 14px;
    border: 1px solid color-mix(in srgb, var(--ink) 14%, var(--soft));
    border-radius: 10px 10px 3px 10px;
    background: var(--soft);
    box-shadow: none;
  }
  .message.final-answer {
    width: fit-content;
    padding: 12px 14px;
    border: 1px solid color-mix(in srgb, #4f9d69 18%, var(--line));
    border-radius: 10px 10px 10px 3px;
    background: color-mix(in srgb, #4f9d69 7%, var(--panel));
  }
  .message.system {
    padding-left: 12px;
    border-left: 2px solid var(--line);
    color: var(--muted);
  }
  .cancellation-event { display:flex; align-items:center; gap:8px; min-height:30px; margin:2px 0 9px; padding:4px 2px; color:var(--muted); }
  .cancellation-event :global(.message-meta) { flex:1; min-width:0; margin:0; }
  .cancellation-event :global(.message-meta time) { margin-left:auto; }
  .cancellation-event :global(svg) { flex:none; color:#b56a54; }
  .optimistic-message { position:relative; border: 1px solid color-mix(in srgb, var(--accent) 35%, var(--line)); }
  .delivery-status { display:inline-flex; align-items:center; margin-left:auto; color: var(--muted); font: calc(9px * var(--interface-font-ratio, 1)) var(--mono); text-transform: uppercase; letter-spacing: .04em; }
  .optimistic-message .delivery-status[data-delivery-status="sending"], .optimistic-message .delivery-status[data-delivery-status="sent"] { position:absolute; right:2px; bottom:2px; display:flex; width:13px; height:13px; align-items:center; justify-content:center; margin:0; transform:scale(.8); transform-origin:bottom right; }
  .delivery-status[data-delivery-status="sending"] { color: var(--accent); }
  .delivery-status[data-delivery-status="not-confirmed"], .delivery-error { color: #bd655b; }
  .delivery-retry { width: auto; min-height: 20px; padding: 1px 6px; border: 1px solid var(--line); border-radius: 4px; color: var(--ink); background: var(--panel); font: calc(10px * var(--interface-font-ratio, 1)) var(--mono); }
  .delivery-error { display: block; width: 100%; margin-top: 4px; font-size: calc(10px * var(--interface-font-ratio, 1)); font-weight: 400; }
  .message :global(.markdown) {
    font-size: var(--chat-font-size, 13px);
    line-height: var(--chat-line-height, 1.65);
  }
  .blank-conversation {
    display: grid;
    min-height: 260px;
    place-content: center;
    justify-items: center;
    max-width: 360px;
    margin: auto;
    color: var(--muted);
    text-align: center;
  }
  .blank-conversation :global(svg) {
    color: var(--accent);
  }
  .blank-conversation h2 {
    margin: 10px 0 5px;
    color: var(--ink);
    font-size: calc(15px * var(--interface-font-ratio, 1));
  }
  .blank-conversation p {
    margin: 0;
    font-size: calc(12.5px * var(--interface-font-ratio, 1));
    line-height: 1.55;
  }
  .draft-layout { --scroll-fade:20px; position:relative; -webkit-mask-image:linear-gradient(to bottom,transparent 0,#000 var(--scroll-fade),#000 calc(100% - var(--scroll-fade)),transparent 100%); mask-image:linear-gradient(to bottom,transparent 0,#000 var(--scroll-fade),#000 calc(100% - var(--scroll-fade)),transparent 100%); flex: 1; min-height: 0; min-width: 0; overflow: auto; overscroll-behavior: contain; display:grid; align-content:center; padding:clamp(24px, 5vh, 60px) clamp(16px, 5vw, 64px); }
  .draft-content { width:100%; max-width:700px; margin:auto; }
  .draft-intro { margin-bottom: 22px; }
  .draft-intro h1 { margin: 8px 0; font-size: clamp(22px, 2.6vw, 32px); font-weight: 500; }
  .draft-intro > p:last-child { color: var(--muted); line-height: 1.6; }
  .draft-options { margin-bottom: 10px; }
  .draft-composer.composer { max-height: none; margin: var(--density-draft-composer-margin-top) 0 var(--density-composer-margin-bottom); }
  .draft-options label { display:grid; gap:6px; color:var(--muted); font-size:calc(11px * var(--interface-font-ratio, 1)); }
  .draft-select { appearance:none; -webkit-appearance:none; width:100%; padding:10px 34px 10px 11px; border:1px solid var(--line); border-radius:7px; color:var(--ink); background:var(--panel) linear-gradient(45deg,transparent 50%,var(--muted) 50%) calc(100% - 15px) 52% / 5px 5px no-repeat,linear-gradient(135deg,var(--muted) 50%,transparent 50%) calc(100% - 10px) 52% / 5px 5px no-repeat; font:inherit; }
  .task-workspace-editor { display:grid; gap:6px; color:var(--muted); font-size:calc(11px * var(--interface-font-ratio, 1)); }.task-workspace-editor > span { display:flex; align-items:center; gap:6px; }.task-workspace-editor > div { display:flex; gap:6px; }.task-workspace-editor input { min-width:0; flex:1; padding:10px 11px; border:1px solid var(--line); border-radius:7px; outline:0; color:var(--ink); background:var(--panel); font:calc(12px * var(--interface-font-ratio, 1)) var(--mono); }.task-workspace-editor button { flex:none; }
  .suggestions { display: flex; gap: 7px; flex-wrap: wrap; }
  .suggestions button { border: 1px solid var(--line); border-radius: 7px; color: var(--muted); font-size: calc(12px * var(--interface-font-ratio, 1)); padding: 7px 10px; }
  .suggestions button:hover { border-color: var(--accent); color: var(--ink); }
  .draft-advanced { margin-top: 24px; color: var(--muted); font-size: calc(12px * var(--interface-font-ratio, 1)); }
  .draft-advanced summary { cursor: pointer; margin-bottom: 12px; }
  .composer {
    container-type: inline-size;
    position: relative;
    z-index: 1;
    display: flex;
    flex-direction: column;
    flex-shrink: 0;
    overflow: visible;
    overscroll-behavior: contain;
    width: min(var(--chat-content-max-width), calc(100% - (2 * var(--density-composer-margin-inline))));
    box-sizing: border-box;
    margin: 0 auto var(--density-composer-margin-bottom);
    padding: 0;
    border: 0;
    color: var(--ink);
    background: transparent;
  }
  .composer-box {
    position: relative;
    display: flex;
    flex-direction: column;
    min-width: 0;
    padding: 8px 8px 13px 14px;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: color-mix(in srgb, var(--panel) 80%, transparent);
    backdrop-filter: blur(16px);
    -webkit-backdrop-filter: blur(16px);
    box-shadow: 0 8px 30px rgba(0, 0, 0, 0.18);
  }
  .composer-box :global(.context-usage-bar) { border-radius: 0 0 9px 9px; background: color-mix(in srgb, var(--ink) 20%, transparent); }
  .composer.expanded .composer-box { flex: 1; min-height: 0; background: transparent; box-shadow: none; backdrop-filter: none; -webkit-backdrop-filter: none; }
  .composer.expanded {
    position: absolute;
    inset: 0;
    width: 100%;
    max-width: none;
    height: 100%;
    max-height: none;
    min-width: 0;
    min-height: 0;
    margin: 0;
    padding: 38px 18px 12px;
    z-index: 1000;
    border:0;
    border-radius:0;
    background:var(--paper);
    box-shadow:none;
    backdrop-filter:none;
    -webkit-backdrop-filter:none;
  }
  .workspace:has(.composer.expanded) .draft-layout { overflow:hidden; mask-image:none; -webkit-mask-image:none; }
  .composer-expand { position:absolute; top:6px; right:8px; z-index:2; display:grid; place-items:center; width:27px; height:27px; padding:0; border:1px solid transparent; border-radius:6px; color:var(--muted); background:transparent; cursor:pointer; }
  .composer-expand:hover, .composer-expand:focus-visible { border-color:var(--line); color:var(--ink); background:var(--soft); }
  .composer-longform-hint { position:absolute; top:15px; left:18px; max-width:calc(100% - 60px); overflow:hidden; text-overflow:ellipsis; white-space:nowrap; color:var(--muted); font:calc(10px * var(--interface-font-ratio,1)) var(--mono); }
  .longform-editor { flex:1; min-height:0; padding:4px 2px; overflow:auto; overscroll-behavior:contain; }
  .composer.expanded .composer-footer { padding-bottom:0; }
  .composer textarea {
    font-family: var(--chat-font, "IBM Plex Sans", system-ui, sans-serif);
    font-weight: var(--chat-font-weight, 400);
    display: block;
    width: 100%;
    min-height: 30px;
    box-sizing: border-box;
    padding: 4px 0;
    resize: none;
    overflow: hidden;
    border: 0;
    outline: 0;
    color: var(--ink);
    background: transparent;
    font-size: var(--chat-font-size, 13px);
    line-height: var(--chat-line-height, 1.65);
  }
  .composer :global(textarea:focus-visible) { outline: none; box-shadow: none; }
  .composer textarea::placeholder {
    color: var(--muted);
  }
  .composer-footer {
    display: flex;
    flex-wrap: wrap;
    flex-shrink: 0;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 8px 6px 0;
    color: var(--muted);
    font: calc(10px * var(--interface-font-ratio, 1)) var(--mono);
  }
  .composer-input-row { display:flex; align-items:flex-end; gap:8px; min-width:0; }
  .composer-input-row > .attachment-tools { flex:none; align-self:flex-start; margin-top:3px; margin-right:2px; }
  .composer-input-row > textarea, .composer-input-row > .longform-editor, .composer-input-row > :global(.mention-composer) { flex:1; min-width:0; }
  .composer.expanded .composer-input-row { flex:1; min-height:0; }
  .composer.expanded .composer-input-row > .longform-editor { align-self:stretch; }
  .composer-input-row :global(.mention-composer textarea) { min-height:30px; }
  .composer-input-row :global(.mention-composer textarea), .composer-input-row :global(.mention-composer .mention-text) { padding:4px 2px; }
  .composer-actions { display:flex; align-items:center; gap:4px; flex:none; }
  .composer-actions .composer-control { border-radius:7px; box-shadow:none; }
  .composer-actions .primary.composer-control { border:1px solid var(--accent); color:var(--accent-ink,var(--accent)); background:transparent; }
  .composer-actions .primary.composer-control:hover:not(:disabled) { background:color-mix(in srgb,var(--accent) 14%,transparent); }
  .composer-actions .primary.composer-control:disabled { opacity:.45; }
  .composer-actions :global(.voice-recorder .record) { border-color:transparent; background:transparent; }
  .composer-control { width: 30px; min-width: 30px; height: 30px; padding: 0; display: inline-grid; place-items: center; border-radius: 50%; }
  .spin { animation: composer-spin .8s linear infinite; }
  @media (prefers-reduced-motion: reduce) { :global(:root:not([data-motion="on"])) .spin { animation: none; } }
  @keyframes composer-spin { to { transform: rotate(360deg); } }
  .composer-footer > div {
    display: flex;
    gap: 6px;
  }
  .recipient-picker {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 5px;
    max-height: 72px;
    overflow: auto;
  }
  .recipient-picker > span {
    margin-right: 2px;
  }
  .recipient-picker button {
    border: 1px solid var(--line);
    border-radius: 4px;
    padding: 3px 5px;
    color: var(--muted);
    font: calc(10px * var(--interface-font-ratio, 1)) var(--mono);
  }
  .recipient-picker button.selected {
    border-color: color-mix(in srgb, var(--accent) 55%, var(--line));
    color: var(--accent-ink);
    background: color-mix(in srgb, var(--accent) 10%, transparent);
  }
  .run-detail {
    position: relative;
    display: flex;
    flex-direction: column;
    min-height: 0;
    min-width: 0;
    border-left: 1px solid var(--line);
    background: var(--sidebar);
  }
  .detail-tabs {
    flex-shrink: 0;
    display: flex;
    align-items: flex-end;
    gap: 3px;
    min-height: var(--density-detail-tabs-height);
    height: var(--density-detail-tabs-height);
    min-width: 0;
    overflow-x: auto;
    scrollbar-width: none;
    align-self: stretch;
    padding: 6px 6px 0;
    border-bottom: 1px solid var(--line);
    background: var(--paper);
  }
  .detail-section h3 {
    font: calc(10px * var(--interface-font-ratio, 1)) var(--mono);
    letter-spacing: 0.08em;
  }
  .detail-tab-entry {
    display: flex;
    align-self: flex-end;
    align-items: stretch;
    flex: 1 1 auto;
    min-width: 0;
    margin-bottom: -1px;
    border: 1px solid transparent;
    border-bottom: 0;
    border-radius: 6px 6px 0 0;
  }
  .detail-tab {
    display: flex;
    flex: 1;
    align-items: center;
    justify-content: center;
    gap: 4px;
    min-width: 0;
    min-height: var(--density-detail-tab-height);
    padding: 0 8px;
    overflow: hidden;
    border: 0;
    border-radius: 5px 5px 0 0;
    color: var(--muted);
    font-size: calc(10.5px * var(--interface-font-ratio, 1));
    text-transform: uppercase;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .detail-tab:hover { background: var(--soft); color: var(--ink); }
  .detail-tab-entry.active { position:relative; z-index:1; margin-bottom:-1px; color: var(--ink); border-color: var(--line); background: var(--sidebar); }
  .detail-tab-entry.active .detail-tab { color: var(--ink); }
  .detail-tab-entry.active .detail-tab:hover { background: var(--sidebar); }
  .modern-tabs .detail-tabs { min-height:max(28px, calc(var(--density-detail-tabs-height) - 2px)); height:max(28px, calc(var(--density-detail-tabs-height) - 2px)); padding:0; gap:0; align-items:stretch; }
  .modern-tabs .detail-tab-entry { align-self:stretch; margin-bottom:0; border:0; border-right:1px solid var(--line); border-radius:0; }
  /* Keep the divider inside the scrollport so the active tab can cover it. */
  .modern-tabs .detail-tabs { border-bottom:0; box-shadow:inset 0 -1px 0 var(--line); }
  .modern-tabs .detail-tab-entry.active { margin-bottom:0; }
  .modern-tabs .detail-tab { border-radius:0; }
  .channel-members { display:flex;flex-direction:column;overflow:hidden;padding:0; }
  .run-detail.closed, .hidden { display: none; }
  .git-review-workspace { display:flex; flex:1; min-height:0; flex-direction:column; overflow:hidden; }
  .git-review-heading { display:flex; flex:none; align-items:flex-start; justify-content:space-between; gap:12px; padding:18px 20px 12px; border-bottom:1px solid var(--line); }
  .git-review-heading h1 { margin:2px 0; font-size:calc(18px * var(--interface-font-ratio,1)); }
  .git-review-heading p:last-child { margin:0; color:var(--muted); font:calc(11px * var(--interface-font-ratio,1)) var(--mono); overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
  .git-review-workspace :global(.git-pane) { flex:1; min-height:0; border:0; border-radius:0; }
  .detail-scroll {
    --scroll-fade: 20px;
    -webkit-mask-image: linear-gradient(to bottom, transparent 0, #000 var(--scroll-fade), #000 calc(100% - var(--scroll-fade)), transparent 100%);
    mask-image: linear-gradient(to bottom, transparent 0, #000 var(--scroll-fade), #000 calc(100% - var(--scroll-fade)), transparent 100%);
    overflow: auto;
    flex: 1;
    min-height: 0;
    padding: 17px 14px;
  }
  .approval-history-panel > header { margin:0 0 12px; padding-bottom:10px; border-bottom:1px solid var(--line); }
  .approval-history-panel h2 { margin:0; color:var(--ink); font-size:calc(14px * var(--interface-font-ratio, 1)); }
  .approval-history-panel header p { margin:4px 0 0; color:var(--muted); font-size:calc(11px * var(--interface-font-ratio, 1)); }
  .saved-approvals-sidebar { display:grid; gap:7px; margin:0 0 12px; padding:10px; border:1px solid color-mix(in srgb, var(--accent) 25%, var(--line)); border-radius:8px; background:color-mix(in srgb, var(--accent) 5%, var(--panel)); }.saved-approvals-sidebar h3 { margin:0; font-size:calc(12px * var(--interface-font-ratio, 1)); }.saved-approvals-sidebar > p { margin:0; color:var(--muted); font-size:calc(10px * var(--interface-font-ratio, 1)); line-height:1.35; }
  .approval-history-panel :global(.approval-request) { margin:0 0 11px; }
  .approval-history-panel > div:focus { outline:2px solid var(--accent); outline-offset:3px; border-radius:8px; }
  .run-detail dl {
    display: grid;
    gap: 8px;
    margin: 0;
    container-type: inline-size;
  }
  .run-detail dl div {
    display: flex;
    align-items: baseline;
    gap: 10px;
    font: calc(10.5px * var(--interface-font-ratio, 1)) var(--mono);
  }
  .run-detail dt {
    flex: none;
    color: var(--muted);
    font-size: calc(9px * var(--interface-font-ratio, 1));
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  .run-detail dd {
    flex: 1;
    min-width: 0;
    margin: 0;
    overflow: hidden;
    text-align: left;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  @container (max-width: 210px) {
    .run-detail dl div { flex-direction: column; align-items: flex-start; gap: 2px; }
  }
  .session-id-link {
    display: inline;
    padding: 0;
    border: 0;
    color: var(--accent-ink);
    background: none;
    font: inherit;
    text-align: inherit;
    text-decoration: underline;
    text-decoration-color: color-mix(in srgb, var(--accent-ink) 40%, transparent);
    text-underline-offset: 2px;
    cursor: pointer;
  }
  .session-id-link:hover { text-decoration-color: var(--accent-ink); }
  .run-detail dl div.task-folder { align-items: flex-start; }
  .run-detail dd code { display: block; overflow-wrap: anywhere; white-space: normal; }
  .run-detail .task-folder dd { white-space: normal; }
  .detail-section {
    margin-top: 21px;
    padding-top: 15px;
    border-top: 1px solid var(--line);
  }
  .detail-section h3 {
    display: flex;
    gap: 5px;
    margin: 0 0 11px;
    color: var(--muted);
  }
  .detail-section h3 span {
    padding: 1px 4px;
    border-radius: 3px;
    background: var(--soft);
  }
  .detail-empty {
    margin: 0;
    padding: 2px 0 7px;
    color: var(--muted);
    font-size: calc(10.5px * var(--interface-font-ratio, 1));
    line-height: 1.45;
    overflow-wrap: anywhere;
  }
  .approval-history-panel > .detail-empty { padding-top: 0; }
  .delegated {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    width: 100%;
    padding: 8px 0;
    text-align: left;
  }
  .delegated:hover b {
    color: var(--accent-ink);
  }
  .delegated div {
    display: grid;
    gap: 2px;
    min-width: 0;
  }
  .delegated b {
    overflow: hidden;
    font-size: calc(11.5px * var(--interface-font-ratio, 1));
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .delegated small {
    color: var(--muted);
    font: calc(10px * var(--interface-font-ratio, 1)) var(--mono);
  }
  .delegate-button {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 5px;
    width: 100%;
    margin-top: 7px;
    padding: 7px;
    border: 1px dashed var(--line);
    border-radius: 6px;
    color: var(--muted);
    font-size: calc(11.5px * var(--interface-font-ratio, 1));
  }
  .delegate-button:hover {
    border-color: var(--accent);
    color: var(--accent-ink);
  }
  .form {
    display: grid;
    gap: 14px;
  }
  .draft-content label,
  .form label,
  .form fieldset {
    display: grid;
    gap: 6px;
    color: var(--muted);
    font-size: calc(11.5px * var(--interface-font-ratio, 1));
  }
  .form label small {
    line-height: 1.45;
  }
  .optional {
    justify-self: end;
    margin-top: -18px;
    color: var(--muted);
    font: calc(9.5px * var(--interface-font-ratio, 1)) var(--mono);
    text-transform: uppercase;
  }
  .draft-content input,
  .draft-content select,
  .form input,
  .form textarea,
  .form select {
    width: 100%;
    padding: 8px 9px;
    border: 1px solid var(--line);
    border-radius: 6px;
    outline: none;
    color: var(--ink);
    background: var(--paper);
    font-size: calc(12.5px * var(--interface-font-ratio, 1));
  }
  .form textarea {
    min-height: 86px;
    resize: vertical;
  }
  .form-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 12px;
  }
  .form footer {
    display: flex;
    align-items: center;
    gap: 7px;
    margin-top: 7px;
  }
  .form footer > span {
    flex: 1;
  }
  .danger-text {
    display: flex;
    align-items: center;
    gap: 5px;
    color: #b84c44;
    font-size: calc(12px * var(--interface-font-ratio, 1));
  }
  .modal-copy {
    margin: 0;
    color: var(--muted);
    font-size: calc(12.5px * var(--interface-font-ratio, 1));
    line-height: 1.55;
  }
  .hint {
    display: flex;
    align-items: center;
    gap: 5px;
    margin: 0;
    color: var(--muted);
    font-size: calc(11.5px * var(--interface-font-ratio, 1));
  }
  .segmented {
    display: flex;
    padding: 3px;
    border: 1px solid var(--line);
    border-radius: 7px;
    background: var(--soft);
  }
  .segmented button {
    display: flex;
    flex: 1;
    align-items: center;
    justify-content: center;
    gap: 5px;
    padding: 7px 8px;
    border-radius: 4px;
    color: var(--muted);
    font-size: calc(11.5px * var(--interface-font-ratio, 1));
    text-transform: capitalize;
  }
  .segmented button.chosen {
    color: var(--ink);
    background: var(--panel);
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.08);
  }
  .form details {
    color: var(--muted);
    font-size: calc(11.5px * var(--interface-font-ratio, 1));
  }
  .form details[open] {
    display: grid;
    gap: 9px;
  }
  .form summary {
    cursor: pointer;
  }
  .probe {
    padding: 10px;
    border: 1px solid color-mix(in srgb, var(--accent) 40%, var(--line));
    border-radius: 7px;
    color: var(--accent-ink);
    background: color-mix(in srgb, var(--accent) 6%, transparent);
    font-size: calc(11.5px * var(--interface-font-ratio, 1));
  }
  .probe.bad {
    border-color: color-mix(in srgb, #bd4c43 40%, var(--line));
    color: #b84c44;
  }
  .probe p {
    margin: 4px 0;
    color: var(--muted);
  }
  .probe code {
    margin-right: 6px;
    font: calc(10px * var(--interface-font-ratio, 1)) var(--mono);
  }
  .form fieldset {
    border: 0;
    padding: 0;
    margin: 0;
  }
  .form legend {
    margin-bottom: 7px;
    color: var(--muted);
  }
  .check-row {
    display: flex !important;
    align-items: center;
    grid-template-columns: none !important;
    gap: 7px !important;
    padding: 5px 0;
    color: var(--ink) !important;
  }
  .check-row input {
    appearance: none;
    -webkit-appearance: none;
    position: relative;
    flex: none;
    width: 34px !important;
    height: 20px;
    padding: 0;
    margin: 0;
    border: 1px solid var(--line);
    border-radius: 20px;
    background: var(--muted);
    cursor: pointer;
    transition: background 140ms;
  }
  .check-row input::before {
    content: "";
    position: absolute;
    top: 2px;
    left: 2px;
    width: 14px;
    height: 14px;
    border-radius: 50%;
    background: #fff;
    box-shadow: 0 1px 3px #0003;
    transition: transform 140ms;
  }
  .check-row input:checked { background: var(--accent); border-color: var(--accent); }
  .check-row input:checked::before { transform: translateX(14px); }
  .check-row input:disabled { opacity: 0.5; cursor: wait; }
  @media (prefers-reduced-motion: reduce) {
    :global(:root:not([data-motion="on"])) .check-row input,
    :global(:root:not([data-motion="on"])) .check-row input::before { transition: none; }
  }
  @media (forced-colors: active) {
    .check-row input { forced-color-adjust: none; background: Canvas; border-color: ButtonText; }
    .check-row input::before { background: ButtonText; }
    .check-row input:checked { background: Highlight; border-color: Highlight; }
    .check-row input:checked::before { background: HighlightText; }
  }
  .check-row small {
    margin-left: auto;
    color: var(--muted);
    font: calc(10px * var(--interface-font-ratio, 1)) var(--mono);
  }
  .host-list {
    display: grid;
    gap: 8px;
  }
  .host-card {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding: 11px;
    border: 1px solid var(--line);
    border-radius: 8px;
    text-align: left;
    background: var(--paper);
  }
  .host-card:hover {
    border-color: color-mix(in srgb, var(--accent) 48%, var(--line));
  }
  .host-card-icon {
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    border-radius: 6px;
    color: var(--accent-ink);
    background: color-mix(in srgb, var(--accent) 9%, var(--panel));
  }
  .host-card > span:nth-child(2) {
    display: grid;
    flex: 1;
    min-width: 0;
    gap: 2px;
  }
  .host-card b {
    font-size: calc(12.5px * var(--interface-font-ratio, 1));
  }
  .host-card small {
    overflow: hidden;
    color: var(--muted);
    text-overflow: ellipsis;
    white-space: nowrap;
    font: calc(10px * var(--interface-font-ratio, 1)) var(--mono);
  }
  .add-host {
    justify-self: start;
    margin-top: 4px;
  }
  @media (max-width: 1100px) {
    .task-layout {
      grid-template-columns: minmax(0, 1fr) 252px;
    }
    .overview {
      padding: 40px;
    }
  }
  @media (prefers-color-scheme: dark) {
    :global(:root[data-theme="system"]) {
      --surface-tint-factor: 1;
      --paper-base: var(--app-dark-paper, #151515);
      --sidebar-base: var(--app-dark-sidebar, #0f0f0f);
      --panel-base: var(--app-dark-panel, #202020);
      --line-base: var(--app-dark-line, #3d3d3d);
      --soft-base: var(--app-dark-soft, #272727);
      --code-base: var(--app-dark-code, #292929);
      --ink: var(--app-dark-ink, #eeeeee);
      --muted: var(--app-dark-muted, #a4a4a4);
      --accent: var(--app-dark-accent, #00a8f0);
      --accent-rgb: var(--app-dark-accent-rgb, 0, 168, 240);
      --accent-ink: var(--app-dark-accent-ink, #72d69d);
      --on-accent: var(--app-dark-on-accent, #000);
      background: var(--paper);
    }
  }
  @media (max-width: 900px) {
    :global(body) {
      min-width: 0;
    }
    .app-shell {
      grid-template-columns: 210px minmax(0, 1fr);
    }
    .sidebar {
      min-width: 210px;
    }
    .overview-grid {
      grid-template-columns: 1fr;
    }
    .task-layout { grid-template-columns: minmax(0, 1fr); }
    .run-detail { position: absolute; right: 0; top: 0; bottom: 0; width: min(292px, 100%); z-index: 10; box-shadow: -10px 0 25px #0002; }
    .overview-head { flex-wrap: wrap; }
    .conversation-head { padding: 20px; }
    .composer-footer { flex-wrap: wrap; }
  }
  @media (max-width: 640px) {
    .app-shell { grid-template-columns: 150px minmax(0, 1fr); }
    .sidebar { min-width: 0; }
    .brand { padding-right: 5px; gap: 3px; }
    .brand strong { font-size: calc(13px * var(--interface-font-ratio, 1)); }
    .conversation-head, .overview { padding: 12px; }
    .conversation-head { gap: 8px; }
    .conversation-head h1 { font-size: calc(18px * var(--interface-font-ratio, 1)); }
    .composer { margin: 0 var(--density-composer-margin-inline) var(--density-composer-margin-bottom); }
    .task-actions { flex-wrap: wrap; }
    .form-grid { grid-template-columns: minmax(0, 1fr); }
  }
  @container workspace-pane (width < 1000px) {
    .dashboard-overview { padding: 20px; }
    .conversation { --chat-side-padding: 20px; }
    .conversation-head { padding-left: 20px; padding-right: 20px; }
    .dashboard-overview .overview-head, .dashboard-overview .overview-grid { max-width: none; }
  }
  @media (max-height: 500px) {
    .conversation-head { padding-top: 10px; padding-bottom: 10px; gap: 6px; }
    .task-heading { padding-top: 10px; }
    .composer { margin-bottom: 8px; }
    .composer-box { padding: 6px 6px 11px 10px; }
  }

  .avatar img { width: 100%; height: 100%; object-fit: cover; border-radius: inherit; }
  .task-heading { align-items: center; padding-top: 13px; padding-bottom: 13px; }
  .task-heading > h1 { margin: 0; }
  .conversation-head.pane-task-header { padding:var(--density-pane-header-y) 15px; gap:10px; }
  .pane-task-header > .task-actions { flex:none; flex-wrap:nowrap; }
  .pane-task-header > h1 { font-size:calc(13.2px * var(--interface-font-ratio, 1)); }
  .pane-task-header > .task-header-avatar { flex:none; width:var(--density-header-avatar-size); height:var(--density-header-avatar-size); }
  .tabs.hide-tab-close .close-tab { display:none; }
  .tabs { counter-reset: tab-index; }
  .tabs > .tab-picker-list > .tab-entry { counter-increment: tab-index; }
  .tabs.show-tab-index > .tab-picker-list > .tab-entry:not([data-tab-kind='task']):not([data-tab-kind='draft']):not([data-tab-kind='terminal']):not([data-tab-kind='settings'])::after { content: counter(tab-index); position:absolute; right:5px; top:50%; transform:translateY(-50%); z-index:3; min-width:18px; height:18px; display:grid; place-items:center; border-radius:4px; background:var(--panel); color:var(--accent-ink); border:1px solid var(--line); font:11px var(--mono); pointer-events:none; }
  .tabs.show-tab-index > .tab-picker-list > .tab-entry .tab-kind-icon :global(svg) { opacity:0; }
  .tabs.show-tab-index > .tab-picker-list > .tab-entry .tab-shortcut { position:absolute; inset:-3px; display:grid; place-items:center; border:1px solid var(--line); border-radius:4px; background:var(--panel); color:var(--accent-ink); font:11px var(--mono); }
  .tabs.show-tab-index > .tab-picker-list > .tab-entry .tab-shortcut::after { content:counter(tab-index); }
  .task-title { display: inline-flex; min-width: 0; align-items: center; gap: 5px; }
  .task-overflow { position: relative; }
  .task-menu { display: grid; grid-auto-rows: min-content; align-content: start; width: max-content; min-width: 155px; max-width: min(240px, calc(100vw - 24px)); height: max-content; max-height: min(320px, calc(100vh - 24px)); overflow-y: auto; overflow-x: hidden; }
  .task-menu button { display: flex; width: 100%; min-height: 32px; height: auto; flex: none; align-self: stretch; box-sizing: border-box; gap: 7px; align-items: center; padding: 7px; text-align: left; }
  .agent-identity { margin: 0 0 14px; border-bottom: 1px solid var(--line); padding-bottom: 12px; }
  .agent-identity-heading { display:flex; align-items:center; gap:9px; min-width:0; }
  .agent-identity-copy { flex:1; min-width:0; }
  .agent-info-trigger { display:grid; place-items:center; flex:none; width:28px; height:28px; margin-left:auto; border:1px solid var(--line); border-radius:7px; color:var(--muted); background:var(--panel); }
  .agent-info-trigger:hover { color:var(--accent-ink); border-color:color-mix(in srgb,var(--accent) 45%,var(--line)); background:var(--soft); }
  .task-info-list { display:grid; gap:11px; margin:0; }
  .task-info-list > div { display:grid; grid-template-columns:minmax(105px,auto) minmax(0,1fr); align-items:start; gap:12px; padding-bottom:9px; border-bottom:1px solid var(--line); font-size:calc(12px * var(--interface-font-ratio,1)); }
  .task-info-list dt { color:var(--muted); font:calc(10px * var(--interface-font-ratio,1)) var(--mono); text-transform:uppercase; letter-spacing:.04em; }
  .task-info-list dd { min-width:0; margin:0; overflow-wrap:anywhere; color:var(--ink); }
  .task-info-list dd code { white-space:normal; overflow-wrap:anywhere; }
  .identity-avatar { width: 32px; height: 32px; }.identity-avatar-button { position:relative; padding:0; border:0; cursor:pointer; overflow:hidden; }.avatar-edit-overlay { position:absolute; inset:0; display:grid; place-items:center; border-radius:inherit; color:#fff; background:rgba(0,0,0,.75); opacity:0; transition:opacity .15s ease; pointer-events:none; }
  @media (hover:hover) and (pointer:fine) { .identity-avatar-button:hover .avatar-edit-overlay { opacity:1; } }
  @media (hover:none), (pointer:coarse) {
    .chat-actions, .close-tab { opacity:1; pointer-events:auto; }
    .tab-status, :global(.compact-tabs) .tab-picker-list > .tab-entry > .tab-status { opacity:0; }
    :global(.compact-tabs) .tab-picker-list > .tab-entry > .close-tab { opacity:1; pointer-events:auto; }
    .avatar-toggle-overlay, .avatar-edit-overlay { display:none; }
    button, .app-shell :global(a), summary { touch-action:manipulation; }
  }
  .agent-identity b, .agent-identity small { display: block; }
  .agent-identity small { color: var(--muted); font: calc(10px * var(--interface-font-ratio, 1)) var(--mono); margin-top: 2px; }
  .agent-identity small :global(.provider-icon), .provider-value :global(.provider-icon) { display:inline-grid; margin-right:4px; vertical-align:middle; }
  .provider-value { display:inline-flex; align-items:center; gap:4px; }
  .identity-actions { padding: 9px 0 0 41px; }
  .identity-actions p { margin: 6px 0 0; color: var(--muted); font-size: calc(11px * var(--interface-font-ratio, 1)); }
  .avatar-preview { display: flex; gap: 8px; align-items: center; margin-top: 6px; }
  .avatar-preview img { width: 34px; height: 34px; border-radius: 7px; object-fit: cover; }

  .floating-panel { position: fixed; inset: auto; z-index: 50; margin: 0; box-sizing: border-box; overflow: auto; overscroll-behavior: contain; padding: 5px; border: 1px solid var(--line); border-radius: 9px; color: var(--ink); background: var(--panel); box-shadow: 0 12px 30px #0003; }
  .app-shell.sidebar-collapsed { grid-template-columns: 48px minmax(0,1fr); }
  .sidebar-collapsed .sidebar { min-width: 0; }
  .sidebar-collapsed .brand { justify-content: center; padding: 0; height: var(--pane-tabbar-height,52px); }
  .native-mac.sidebar-collapsed { grid-template-columns: max(48px,calc(88px / var(--interface-scale,1))) minmax(0,1fr); }
  .native-mac.sidebar-collapsed:not(.native-fullscreen) .brand { height:calc(var(--pane-tabbar-height) + 36px); align-items:flex-end; padding-bottom:4px; }
  .agent-rail, .project-rail, .activity-rail { display: flex; align-items: center; gap: 8px; flex-direction: column; flex: 1; min-height: 0; overflow-y: auto; padding: 10px 4px; }
  .rail-avatar, .rail-project, .rail-activity { position: relative; flex: none; padding: 4px; border: 1px solid transparent; border-radius: 9px; }
  .rail-avatar.current, .rail-project.current, .rail-activity.current, .rail-avatar:hover, .rail-project:hover, .rail-activity:hover { border-color: var(--line); background: var(--soft); }
  .rail-avatar .avatar, .rail-activity .avatar { width: 30px; height: 30px; font-size: calc(12px * var(--interface-font-ratio, 1)); }
  .rail-project { display:grid; place-items:center; width:38px; min-height:38px; color:var(--muted); }
  .rail-activity { display:grid; place-items:center; width:38px; min-height:38px; }
  .rail-running { position: absolute; width: 6px; height: 6px; border: 2px solid var(--sidebar); border-radius: 50%; background: var(--accent); right: 0; bottom: 0; }
  .rail-chats, .rail-project-chats { width: 320px; }
  .rail-chats header, .rail-project-chats header { display: flex; align-items: center; justify-content: space-between; padding: 4px 8px; font-size: calc(13px * var(--interface-font-ratio, 1)); }
  .rail-chat-list { max-height: min(50vh,420px); overflow: auto; }
  .rail-new-chat { display: flex; gap: 7px; align-items: center; width: 100%; padding: 10px; color: var(--accent-ink); font-size: calc(12px * var(--interface-font-ratio, 1)); }

  .agent-profile { display: grid; gap: 9px; margin: 4px 0; padding: 10px; border: 1px solid var(--line); border-radius: 7px; }
  .agent-settings-form { max-width:none; }
  .agent-profile summary { cursor: pointer; font-weight: 600; }
  .agent-profile p { margin: 0; color: var(--muted); font-size: calc(11px * var(--interface-font-ratio, 1)); }
  .agent-edit-shell { display:grid; gap:18px; }
  .agent-edit-header { display:flex; align-items:center; justify-content:space-between; gap:16px; flex-wrap:wrap; }
  .agent-edit-header-actions { display:flex; gap:8px; align-items:center; margin-left:auto; }
  .agent-back { display:inline-flex; align-items:center; gap:6px; padding:6px 8px; border:0; border-radius:6px; color:var(--accent-ink,var(--accent)); background:transparent; font:inherit; cursor:pointer; }
  .agent-back:hover { background:color-mix(in srgb,var(--accent) 10%,transparent); }
  .agent-name-row { display:grid; grid-template-columns:56px minmax(0,1fr); gap:14px; align-items:start; }
  .agent-name-row .avatar-large { display:grid; place-items:center; width:56px; height:56px; overflow:hidden; border-radius:14px; background:var(--soft); }
  .agent-name-fields { display:grid; gap:10px; }
  .agent-name-fields label { display:grid; gap:6px; color:var(--muted); font-size:calc(11px * var(--interface-font-ratio, 1)); }
  .agent-name-fields input { padding:8px 9px; border:1px solid var(--line); border-radius:6px; outline:none; color:var(--ink); background:var(--paper); font:calc(12px * var(--interface-font-ratio, 1)) var(--interface-font, sans-serif); }
  .agent-name-fields input:focus { border-color:var(--accent); box-shadow:0 0 0 2px color-mix(in srgb,var(--accent) 16%,transparent); }
  .agent-avatar-row { display:grid; gap:6px; padding:10px; border:1px solid var(--line); border-radius:7px; color:var(--muted); font-size:calc(11px * var(--interface-font-ratio, 1)); }
  .agent-provider-card { display:grid; gap:6px; padding:14px; border:1px solid var(--line); border-radius:8px; background:var(--panel); }
  .agent-provider-heading { display:flex; justify-content:space-between; align-items:flex-start; gap:12px; }
  .agent-provider-heading h2 { margin:0 0 2px; font-size:calc(14px * var(--interface-font-ratio, 1)); }
  .agent-provider-heading p { margin:0; display:flex; align-items:center; gap:6px; color:var(--muted); font-size:calc(11.5px * var(--interface-font-ratio, 1)); }
  .agent-provider-model { color:var(--ink); }
  .agent-provider-notice { margin:0; padding:8px 10px; border-radius:6px; color:var(--accent-ink,var(--accent)); background:color-mix(in srgb,var(--accent) 9%,transparent); font-size:calc(11.5px * var(--interface-font-ratio, 1)); }
  .agent-permissions h2 { margin:0 0 8px; font-size:calc(13px * var(--interface-font-ratio, 1)); font-weight:600; }
  .permission-cards { display:grid; grid-template-columns:repeat(3,minmax(0,1fr)); gap:10px; }
  .permission-card { display:grid; gap:6px; padding:14px; border:1px solid var(--line); border-radius:8px; background:var(--panel); color:var(--ink); text-align:left; cursor:pointer; transition:border-color .15s ease, background-color .15s ease; }
  .permission-card:hover:not(.disabled):not(:disabled) { border-color:color-mix(in srgb,var(--accent) 45%,var(--line)); }
  .permission-card.selected { border-color:var(--accent); box-shadow:0 0 0 1px color-mix(in srgb,var(--accent) 35%,transparent) inset; }
  .permission-card.disabled { opacity:.5; cursor:not-allowed; }
  .permission-card-title { font-size:calc(13px * var(--interface-font-ratio, 1)); font-weight:600; }
  .permission-card-desc { color:var(--muted); font-size:calc(11px * var(--interface-font-ratio, 1)); line-height:1.45; }
  .permission-card-reason { color:var(--muted); font-size:calc(10.5px * var(--interface-font-ratio, 1)); font-style:italic; }
  .agent-advanced { border:1px solid var(--line); border-radius:8px; padding:4px 10px; background:var(--panel); }
  .agent-advanced summary { cursor:pointer; list-style:none; padding:6px 0; display:flex; align-items:center; justify-content:space-between; gap:8px; }
  .agent-advanced summary::-webkit-details-marker { display:none; }
  .agent-advanced summary strong { font-size:calc(12.5px * var(--interface-font-ratio, 1)); }
  .agent-advanced summary small { display:block; color:var(--muted); font-size:calc(11px * var(--interface-font-ratio, 1)); }
  .agent-advanced[open] > :not(summary) { padding-top:6px; }
  .agent-account-help { margin:6px 0 0; color:var(--muted); font-size:calc(11px * var(--interface-font-ratio, 1)); }
  .agent-directory-shell { display:grid; gap:18px; }
  .agent-directory-header { display:flex; gap:12px; align-items:center; }
  .agent-directory-search { display:flex; gap:6px; align-items:center; flex:1; padding:6px 10px; border:1px solid var(--line); border-radius:7px; background:var(--paper); color:var(--muted); }
  .agent-directory-search input { flex:1; min-width:0; border:0; background:transparent; color:var(--ink); outline:none; font:inherit; font-size:calc(12.5px * var(--interface-font-ratio, 1)); }
  .agent-directory-empty { display:grid; gap:10px; place-items:start; padding:32px; border:1px dashed var(--line); border-radius:10px; }
  .agent-directory-empty h2 { margin:0; font-size:calc(16px * var(--interface-font-ratio, 1)); }
  .agent-directory-empty p { margin:0; color:var(--muted); }
  .agent-directory-section-title { display:flex; align-items:center; gap:8px; margin:0 0 6px; color:var(--muted); font:600 calc(10.5px * var(--interface-font-ratio, 1)) var(--mono, monospace); letter-spacing:.07em; text-transform:uppercase; }
  .agent-directory-section-title span { color:var(--ink); font:600 calc(11px * var(--interface-font-ratio, 1)) var(--mono, monospace); }
  .agent-directory-list { list-style:none; margin:0; padding:0; display:grid; gap:8px; }
  .agent-directory-shell .agent-row { display:grid; grid-template-columns:minmax(0,1fr) auto auto; gap:14px; align-items:center; padding:10px; border:1px solid var(--line); border-radius:8px; background:var(--panel); }
  .agent-directory-shell .agent-row.disabled { opacity:.65; }
  .agent-directory-shell .agent-row-edit { display:grid; grid-template-columns:36px minmax(0,1fr); gap:12px; align-items:center; min-width:0; padding:0; border:0; background:transparent; color:inherit; text-align:left; cursor:pointer; }
  .agent-directory-shell .agent-row-edit:hover .agent-row-body strong { color:var(--accent-ink,var(--accent)); }
  .agent-directory-shell .agent-row-readonly { cursor:default; }
  .agent-directory-shell .agent-row-body { display:grid; gap:2px; min-width:0; }
  .agent-directory-shell .agent-row-body strong { overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-size:calc(13px * var(--interface-font-ratio, 1)); font-weight:600; }
  .agent-directory-shell .agent-row-body small { overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-size:calc(11px * var(--interface-font-ratio, 1)); color:var(--muted); }
  .agent-directory-shell .agent-row-meta { display:flex; align-items:center; gap:4px; }
  .agent-directory-shell .agent-row-collab { display:flex; align-items:center; gap:6px; color:var(--muted); font-size:calc(11px * var(--interface-font-ratio, 1)); }
  .agent-directory-shell .agent-row-collab-static { padding:0 4px; }
  .agent-directory-shell .agent-row-actions { display:flex; gap:6px; align-items:center; }
  .provider-picker { display:grid; gap:8px; margin-top:8px; padding:10px; border-top:1px solid var(--line); }
  .provider-picker-search { display:flex; gap:6px; align-items:center; padding:6px 10px; border:1px solid var(--line); border-radius:7px; background:var(--paper); color:var(--muted); }
  .provider-picker-search input { flex:1; border:0; background:transparent; color:var(--ink); outline:none; font:inherit; }
  .provider-picker-grid { display:grid; grid-template-columns:repeat(auto-fill,minmax(140px,1fr)); gap:8px; }
  .provider-picker-tile { display:grid; gap:4px; padding:10px; border:1px solid var(--line); border-radius:7px; background:var(--paper); color:var(--ink); text-align:left; cursor:pointer; }
  .provider-picker-tile:hover { border-color:color-mix(in srgb,var(--accent) 55%,var(--line)); }
  .provider-picker-tile.selected { border-color:var(--accent); box-shadow:0 0 0 1px color-mix(in srgb,var(--accent) 35%,transparent) inset; }
  .provider-picker-tile strong { font-size:calc(12.5px * var(--interface-font-ratio, 1)); }
  .provider-picker-tile small { color:var(--muted); font-size:calc(10.5px * var(--interface-font-ratio, 1)); }
  @container (max-width:520px){.permission-cards{grid-template-columns:1fr}.agent-directory-shell .agent-row{grid-template-columns:1fr}.agent-directory-shell .agent-row-collab,.agent-directory-shell .agent-row-actions{justify-self:start}}
  .collaboration-row { display: flex; width: 100%; gap: 7px; padding: 7px 0; text-align: left; border-bottom: 1px solid var(--line); }
  .collaboration-row > span:last-child { display: grid; min-width: 0; gap: 2px; }
  .collaboration-row small, .collaboration-row em { overflow: hidden; color: var(--muted); text-overflow: ellipsis; white-space: nowrap; font-size: calc(10px * var(--interface-font-ratio, 1)); font-style: normal; }
  .collaboration-row .collaboration-error { color: var(--danger, #c44c79); }
  .agent-removal-options { border: 1px solid var(--line); border-radius: 8px; padding: 4px; display: grid; gap: 4px; }
  .agent-removal-options label { display: grid; grid-template-columns: auto 1fr; gap: 10px; padding: 10px; border-radius: 6px; cursor: pointer; }
  .agent-removal-options label.selected { background: var(--soft, rgba(255,255,255,0.04)); outline: 1px solid var(--accent); }
  .agent-removal-options input[type="radio"] { margin: 4px 0 0; }
  .agent-removal-options span { display: grid; gap: 4px; }
  .agent-removal-options b { font-weight: 600; }
  .agent-removal-options small { display: block; color: var(--muted); font-size: calc(11px * var(--interface-font-ratio, 1)); line-height: 1.4; }
  .sr-only { position: absolute; width: 1px; height: 1px; padding: 0; margin: -1px; overflow: hidden; clip: rect(0,0,0,0); white-space: nowrap; border: 0; }
  .app-shell.embedded { height: 100%; width: 100%; grid-template-columns: minmax(0,1fr); }
  .embedded .topbar { height: var(--pane-tabbar-height,52px); min-height: 32px; padding: 0.5em 0.5em 0; }
  .compact-detail .run-detail { position: absolute; right: 0; top: 0; bottom: 0; width: min(340px,calc(100% - 24px)); z-index: 22; box-shadow: -10px 0 30px #0003; }
  .detail-backdrop { position: absolute; inset: 0; grid-column: 1 / -1; grid-row: 2 / 3; z-index: 21; background:rgb(255 255 255 / .5); backdrop-filter:blur(4px); -webkit-backdrop-filter:blur(4px); }
  :global(:root[data-theme="dark"]) .detail-backdrop { background:rgb(0 0 0 / .5); }
  @media (prefers-color-scheme:dark) { :global(:root[data-theme="system"]) .detail-backdrop { background:rgb(0 0 0 / .5); } }
  .app-shell:not(.embedded):not(.sidebar-collapsed) { grid-template-columns: min(40vw, max(230px, var(--left-sidebar-width, 252px))) minmax(0, 1fr); }
  .task-layout:not(.detail-hidden) { grid-template-columns: minmax(0, 1fr) min(40vw, max(260px, var(--right-sidebar-width, 292px)), calc(100% - 300px)); }
  /* Anchor overlays to the content row, keeping the pane header and neighbours clear. */
  .compact-detail .run-detail { grid-column: 1 / -1; grid-row: 2 / 3; width: min(max(260px, var(--right-sidebar-width, 340px)), calc(100% - 24px)); }
  /* The mobile detail drawer and its scrim cover the pane's bottom safe-area;
     keep the drawer's scrollable content above the home indicator. */
  .mobile-navigation .compact-detail .run-detail { bottom:calc(0px - var(--mobile-bottom-inset)); padding-bottom:var(--mobile-bottom-inset); }
  .mobile-navigation .compact-detail .detail-backdrop { bottom:calc(0px - var(--mobile-bottom-inset)); }
  .composer-right { display:flex;align-items:center;gap:8px;min-width:0; }
  .composer-left { display:flex;align-items:center;gap:8px;min-width:0; }
  .message-avatar { width:20px;height:20px;flex-shrink:0;border-radius:5px;font-size:calc(10px * var(--interface-font-ratio, 1)); }
  .human-avatar { background:var(--accent); color:var(--on-accent); }
  .attachment-tools { display: flex; align-items: center; gap: 7px; color: var(--muted); }
  .attachment-tools .icon { width: 24px; height: 24px; }
  .attachment-tools :global(.composer-paperclip) { opacity: 0.7; }
  .attachment-tools small { font-size: calc(10px * var(--interface-font-ratio, 1)); }
  .attachment-input { display: none; }
  .composer.drop-files .composer-box { outline: 2px solid var(--accent); background: color-mix(in srgb,var(--accent) 8%,var(--panel)); }
  .vim-commandbar { position: fixed; z-index: 80; left: 50%; bottom: 20px; width: min(540px,calc(100vw - 32px)); transform: translateX(-50%); padding: 8px; border: 1px solid var(--line); border-radius: 8px; color: var(--ink); background: var(--panel); box-shadow: 0 12px 30px #0004; }
  .vim-commandbar form { display: flex; align-items: center; gap: 6px; }
  .vim-commandbar label { display: flex; min-width: 0; flex: 1; align-items: center; gap: 5px; color: var(--accent-ink); font: 600 calc(14px * var(--interface-font-ratio,1)) var(--mono); }
  .vim-commandbar input { min-width: 0; flex: 1; border: 0; outline: 0; color: var(--ink); background: transparent; font: inherit; }
  .vim-commandbar p { margin: 7px 2px 0; color: var(--danger,#b84c44); font-size: calc(11px * var(--interface-font-ratio,1)); }
  .vim-commandbar ul { display: grid; grid-template-columns: repeat(2,minmax(0,1fr)); gap: 4px 10px; margin: 8px 2px 1px; padding: 0; list-style: none; color: var(--muted); font: calc(10px * var(--interface-font-ratio,1)) var(--mono); }
  @media (prefers-reduced-motion: reduce) { :global(:root:not([data-motion="on"])) .vim-commandbar { transition: none; } }
</style>
