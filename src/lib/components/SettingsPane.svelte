<script lang="ts">
  import UserRound from '@lucide/svelte/icons/user-round';
  import Palette from '@lucide/svelte/icons/palette';
  import PanelsTopLeft from '@lucide/svelte/icons/panels-top-left';
  import Type from '@lucide/svelte/icons/type';
  import Keyboard from '@lucide/svelte/icons/keyboard';
  import MessageSquare from '@lucide/svelte/icons/message-square';
  import Bot from '@lucide/svelte/icons/bot';
  import Users from '@lucide/svelte/icons/users';
  import Blocks from '@lucide/svelte/icons/blocks';
  import BadgeCheck from '@lucide/svelte/icons/badge-check';
  import KeyRound from '@lucide/svelte/icons/key-round';
  import Wifi from '@lucide/svelte/icons/wifi';
  import Smartphone from '@lucide/svelte/icons/smartphone';
  import ScanLine from '@lucide/svelte/icons/scan-line';
  import { onMount, onDestroy, tick } from 'svelte';
  import { rangeFill } from '$lib/range-fill';
  import Check from "@lucide/svelte/icons/check";
  import ChevronDown from "@lucide/svelte/icons/chevron-down";
  import LoaderCircle from "@lucide/svelte/icons/loader-circle";
  import type { Agent, ApprovalRule, Host, Settings, SystemFontFamily } from "$lib/types";
  import { getBridge } from '$lib/bridge';
  import { surfaceTint, setSurfaceTint, DEFAULT_SURFACE_TINT } from '$lib/surface-tint';
  import { borderOpacity, setBorderOpacity, DEFAULT_BORDER_OPACITY } from '$lib/border-opacity';
  import { motionPreference, motionView, setMotionPreference, type MotionPreference } from '$lib/motion';
  import { setTerminalTheme, terminalTheme, terminalThemes, type TerminalThemeId } from '$lib/terminal-theme';
  import { appTheme, appThemePreset, appThemes, applyThemeContrast, resetAppTheme, setAppTheme, setAppThemeAccent, setAppThemeContrast, type AppThemeId } from '$lib/app-theme';
  import { isLanBrowser, isOwnerRelayBrowser } from '$lib/lan';
  import { mobileSpeechMode, nativeSpeechPlatform, setMobileSpeechMode } from '$lib/mobile-speech';
  import { remoteControlOpen, setRemoteControlTarget } from '$lib/workspace-panels';
  import LanSettings from './LanSettings.svelte';
  import SavedApprovalRules from './SavedApprovalRules.svelte';
  import ExtensionsSettings from './ExtensionsSettings.svelte';
  import EnvironmentSecretsSettings from './EnvironmentSecretsSettings.svelte';

  import { SETTINGS_CATEGORIES, SETTINGS_GROUPS, normalizeSettingsCategory } from '$lib/settings-navigation';

  import { SETTINGS_SEARCH_ENTRIES, searchSettings, type SettingsSearchEntry } from '$lib/settings-search';
  import { SETTINGS_CATEGORY_LABELS, type SettingsCategoryId } from '$lib/settings-navigation';

  // The agent directory and the agent editor are merged into a single
  // "Agents" category. The in-pane route inside AppSurface decides whether
  // the directory or the edit view is shown, so this component only
  // owns the sidebar slot.
  type FontKey = "interfaceFont" | "chatFont" | "terminalFont";
  type FontSizeKey = "interfaceFontSize" | "chatFontSize" | "terminalFontSize";
  type FontWeightKey = "interfaceFontWeight" | "chatFontWeight" | "terminalFontWeight";
  type LineHeightKey = "chatLineHeight" | "terminalLineHeight";

  let {
    settings,
    approvalRules = [],
    agents = [],
    hosts = [],
    revokingRuleId = null,
    onrevokeRule,
    agentEditor,
    headerActions,
    onsave,
    interfaceScale,
    interfaceScaleViewer,
    onscale,
    category = $bindable<string>("appearance"),
    visible = true,
    active = true,
  }: {
    settings: Settings;
    approvalRules?: ApprovalRule[];
    agents?: Agent[];
    hosts?: Host[];
    revokingRuleId?: string | null;
    onrevokeRule?: (rule: ApprovalRule) => void;
    headerActions?: import("svelte").Snippet;
    agentEditor?: import("svelte").Snippet;
    onsave: (patch: Partial<Settings>) => Promise<void>;
    interfaceScale?: number;
    interfaceScaleViewer?: 'desktop' | 'mobile';
    onscale?: (scale: number) => void | Promise<void>;
    category?: string;
    visible?: boolean;
    active?: boolean;
  } = $props();

  const accents = ["#00a8f0", "#3978d4", "#8755c7", "#c44c79", "#c27524"];
  const remoteControlAvailable = !isLanBrowser() && getBridge().available;
  let iosConnectionAvailable = $state(false);
  let androidConnectionAvailable = $state(false);
  let mobileNativeSpeechAvailable = $state(false);
  let mobileSpeechDevice = $state('phone');
  onMount(() => {
    iosConnectionAvailable = !!(window as Window & { webkit?: { messageHandlers?: { changeConnection?: { postMessage: (value: null) => void } } } }).webkit?.messageHandlers?.changeConnection;
    const platform = nativeSpeechPlatform();
    androidConnectionAvailable = platform === 'android' && isOwnerRelayBrowser();
    mobileNativeSpeechAvailable = platform !== null && isOwnerRelayBrowser();
    mobileSpeechDevice = platform === 'ios' ? 'iPhone' : platform === 'android' ? 'Android phone' : 'phone';
  });
  let categoryMenuOpen = $state(false);
  let categoryTrigger = $state<HTMLButtonElement | null>(null);
  const categoryIcons = { profile: UserRound, appearance: Palette, interface: PanelsTopLeft, typography: Type, behaviour: Keyboard, conversation: MessageSquare, agents: Bot, collaboration: Users, extensions: Blocks, approvals: BadgeCheck, environment: KeyRound, lan: Wifi, connection: Smartphone, remote: ScanLine };
  const categories = $derived(SETTINGS_CATEGORIES.filter(item =>
    item.id === 'connection' ? iosConnectionAvailable || androidConnectionAvailable :
    item.id === 'remote' ? remoteControlAvailable : true).map(item => ({ ...item, icon: categoryIcons[item.id] })));
  const searchId = $props.id();
  let highlightTimer: ReturnType<typeof setTimeout> | undefined;
  onDestroy(() => { clearTimeout(highlightTimer); highlightedCard?.classList.remove('search-highlight'); });
  let searchQuery = $state('');
  let searchOpen = $state(false);
  let searchIndex = $state(0);
  let searchInput = $state<HTMLInputElement | null>(null);
  let pane = $state<HTMLElement | null>(null);
  let highlightedCard: HTMLElement | null = null;
  const searchEntries = $derived(SETTINGS_SEARCH_ENTRIES.filter(entry => categories.some(item => item.id === entry.category) && (entry.id !== 'speech' || mobileNativeSpeechAvailable) && (entry.id !== 'voice-transcription' || (!isLanBrowser() && getBridge().available && typeof navigator !== 'undefined' && /Mac/.test(navigator.platform)))));
  const searchResults = $derived(searchSettings(searchQuery, searchEntries));
  function clearSearch() { searchQuery = ''; searchOpen = false; searchIndex = 0; searchInput?.focus(); }
  async function selectSearchResult(entry: SettingsSearchEntry) {
    category = entry.category;
    categoryMenuOpen = false;
    searchOpen = false;
    searchQuery = '';
    await tick();
    highlightedCard?.classList.remove('search-highlight');
    const heading = entry.target ? pane?.querySelector<HTMLElement>(`[id="${entry.target}"]`) : null;
    const details = heading?.closest('details');
    if (details) details.open = true;
    const card = heading?.closest<HTMLElement>('.setting-card') ?? heading;
    if (card) {
      highlightedCard = card;
      card.classList.add('search-highlight');
      clearTimeout(highlightTimer);
      highlightTimer = setTimeout(() => card.classList.remove('search-highlight'), 1800);
      card.scrollIntoView({ block: 'nearest', behavior: 'instant' });
      heading?.setAttribute('tabindex', '-1');
      heading?.focus({ preventScroll: true });
    } else {
      const header = pane?.querySelector<HTMLElement>('.settings-header h1');
      header?.setAttribute('tabindex', '-1');
      header?.focus({ preventScroll: true });
      pane?.querySelector('.settings-content')?.scrollTo({ top: 0 });
    }
  }
  function searchKeydown(event: KeyboardEvent) {
    if (event.isComposing) return;
    if (event.key === 'Escape' && searchQuery.trim()) { event.preventDefault(); event.stopPropagation(); clearSearch(); }
    else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault(); searchOpen = true;
      searchIndex = searchResults.length ? (searchIndex + (event.key === 'ArrowDown' ? 1 : -1) + searchResults.length) % searchResults.length : 0;
      void tick().then(() => pane?.querySelector(`[id="${searchId}-preference-result-${searchIndex}"]`)?.scrollIntoView({ block: 'nearest' }));
    } else if (event.key === 'Enter' && searchOpen && searchQuery.trim() && searchResults[searchIndex]) { event.preventDefault(); void selectSearchResult(searchResults[searchIndex]); }
  }
  const fonts: { key: FontKey; sizeKey: FontSizeKey; weightKey: FontWeightKey; size: number; label: string; fallback: string }[] = [
    { key: "interfaceFont", sizeKey: "interfaceFontSize", weightKey: "interfaceFontWeight", size: 14, label: "Interface font", fallback: "IBM Plex Sans" },
    { key: "chatFont", sizeKey: "chatFontSize", weightKey: "chatFontWeight", size: 13, label: "Chat font", fallback: "IBM Plex Sans" },
    { key: "terminalFont", sizeKey: "terminalFontSize", weightKey: "terminalFontWeight", size: 14, label: "Terminal font", fallback: "IBM Plex Mono" },
  ];
  const defaultTextFonts = ["IBM Plex Sans", "Arial", "Helvetica Neue", "Avenir Next", "Georgia", "Verdana", "IBM Plex Mono", "Menlo"];
  const defaultTerminalFonts = ["IBM Plex Mono", "Menlo", "Monaco", "Courier New", "SF Mono", "JetBrains Mono", "Fira Code"];
  const currentCategory = $derived(categories.find(item => item.id === normalizeSettingsCategory(category)));
  const activeCategory = $derived(categories.some((item) => item.id === normalizeSettingsCategory(category)) ? normalizeSettingsCategory(category) : "appearance");
  const densities = ['tight', 'normal', 'spacious'] as const;
  const windowSurfaces = ['opaque', 'translucent', 'glass'] as const;
  const density = $derived(settings.interfaceDensity ?? 'normal');
  const windowSurface = $derived(settings.windowSurface ?? 'opaque');
  const windowTransparency = $derived(settings.windowTransparency ?? 18);
  const activityAnimationExtent = $derived(Math.min(90, Math.max(20, Math.round(settings.activityAnimationExtent ?? 20))));
  const displayedInterfaceScale = $derived(interfaceScale ?? settings.interfaceScale ?? 125);
  const selectedTerminalTheme = $derived(terminalThemes.find(option=>option.id === $terminalTheme) ?? terminalThemes[0]);
  const selectedLightTheme = $derived(appThemePreset($appTheme.light));
  const selectedDarkTheme = $derived(appThemePreset($appTheme.dark));
  const selectedLightPalette = $derived(applyThemeContrast(selectedLightTheme.light, 'light', $appTheme.contrast));
  const selectedDarkPalette = $derived(applyThemeContrast(selectedDarkTheme.dark, 'dark', $appTheme.contrast));
  const advancedAccent = $derived($appTheme.accent ?? selectedLightTheme.light.accent);

  function uniqueFontChoices(...groups: (string | SystemFontFamily)[][]) {
    const choices: string[] = [];
    const seen = new Set<string>();
    for (const group of groups) {
      for (const item of group) {
        const family = typeof item === "string" ? item : item.family;
        const key = family.trim().toLowerCase();
        if (!key || seen.has(key)) continue;
        seen.add(key);
        choices.push(family);
      }
    }
    return choices;
  }

  let pending = $state(0);
  let previewWeights = $state<Partial<Record<FontWeightKey, number>>>({});
  let systemFonts = $state<SystemFontFamily[]>([]);
  let systemFontsLoaded = $state(false);
  let systemFontError = $state("");
  let saveError = $state("");
  let userNameError = $state("");
  let savedAt = $state(0);
  let boardGuidanceDraft = $state("");
  let syncedBoardGuidance: string | undefined;
  let remoteControlHost = $state<HTMLDivElement | null>(null);
  const systemFontsByMonospace = $derived([...systemFonts].sort((left, right) => Number(right.monospace) - Number(left.monospace) || left.family.localeCompare(right.family)));
  const textFontChoices = $derived(uniqueFontChoices(defaultTextFonts, systemFonts));
  const terminalFontChoices = $derived(uniqueFontChoices(defaultTerminalFonts, systemFontsByMonospace));

  $effect(() => {
    if (!visible || activeCategory !== "typography" || systemFontsLoaded) return;
    systemFontsLoaded = true;
    systemFontError = "";
    void getBridge().listSystemFonts()
      .then((families) => { systemFonts = families; })
      .catch((reason) => { systemFontError = reason instanceof Error ? reason.message : String(reason); });
  });

  $effect(() => {
    const savedGuidance = settings.boardGuidanceText ?? "";
    if (savedGuidance !== syncedBoardGuidance) {
      syncedBoardGuidance = savedGuidance;
      boardGuidanceDraft = savedGuidance;
    }
  });

  // Register only the visible Remote-control category. The route-root controller
  // remains mounted when this target changes, so remembered phones keep reconnecting.
  $effect(() => {
    if (!visible || activeCategory !== 'remote' || !remoteControlHost) return;
    remoteControlOpen.set(true);
    return setRemoteControlTarget(remoteControlHost, active);
  });

  async function save(patch: Partial<Settings>) {
    pending += 1;
    saveError = "";
    try {
      await onsave(patch);
      savedAt = Date.now();
      return true;
    } catch (reason) {
      saveError = reason instanceof Error ? reason.message : String(reason);
      return false;
    } finally {
      pending -= 1;
    }
  }

  async function saveInterfaceScale(value: number) {
    if (!onscale) { await save({ interfaceScale: value }); return; }
    pending += 1;
    saveError = '';
    try { await onscale(value); savedAt = Date.now(); }
    catch (reason) { saveError = reason instanceof Error ? reason.message : String(reason); }
    finally { pending -= 1; }
  }

  function saveNumber(event: Event, key: FontSizeKey, fallback: number) {
    const input = event.currentTarget as HTMLInputElement;
    if (input.checkValidity()) void save({ [key]: Number(input.value || fallback) });
  }

  function previewFontWeight(event: Event, key: FontWeightKey) {
    const weight = Number((event.currentTarget as HTMLInputElement).value);
    previewWeights = { ...previewWeights, [key]: weight };
    document.documentElement.style.setProperty(`--${key.replace(/[A-Z]/g, letter => `-${letter.toLowerCase()}`)}`, String(weight));
  }

  async function saveFontWeight(event: Event, key: FontWeightKey) {
    const input = event.currentTarget as HTMLInputElement;
    const weight = Number(input.value);
    const saved = await save({ [key]: weight });
    if (!saved) {
      input.value = String(settings[key] ?? 400);
      input.dispatchEvent(new Event('input', { bubbles: true }));
    }
    const next = { ...previewWeights };
    delete next[key];
    previewWeights = next;
  }

  function saveLineHeight(event: Event, key: LineHeightKey, fallback: number) {
    const input = event.currentTarget as HTMLInputElement;
    if (input.checkValidity()) void save({ [key]: Number(input.value || fallback) });
  }

  function checkedUserName(value: string) {
    const name = value.trim();
    if (/[\u0000-\u001F\u007F-\u009F]/.test(name)) return { name, error: "Your name cannot contain control characters." };
    if (Array.from(name).length > 80) return { name, error: "Your name can be at most 80 characters." };
    return { name, error: "" };
  }

  function editUserName(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const checked = checkedUserName(input.value);
    userNameError = checked.error;
    input.setCustomValidity(checked.error);
  }

  function saveUserName(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const checked = checkedUserName(input.value);
    userNameError = checked.error;
    input.setCustomValidity(checked.error);
    if (checked.error) return;
    void save({ userName: checked.name });
  }

  function chooseAppTheme(mode: 'light' | 'dark', id: AppThemeId, event: MouseEvent) {
    setAppTheme(mode, id);
    const menu = (event.currentTarget as HTMLElement).closest('details');
    if (menu) menu.open = false;
  }

  function changeIOSConnection() {
    (window as Window & { webkit?: { messageHandlers?: { changeConnection?: { postMessage: (value: null) => void } } } }).webkit?.messageHandlers?.changeConnection?.postMessage(null);
  }
  function manageAndroidPairing() { window.location.assign('/mobile?owner=1'); }
</script>

<svelte:window onkeydown={event => { if (categoryMenuOpen && event.key === "Escape") { categoryMenuOpen = false; categoryTrigger?.focus(); event.stopPropagation(); } }} />

<section class="settings-pane" aria-label="Settings" bind:this={pane}>
  <div class="preferences-search">
    <label for={`${searchId}-preferences-search-input`}>Search preferences</label>
    <div class="search-input-row">
      <input id={`${searchId}-preferences-search-input`} bind:this={searchInput} type="search" placeholder="Find a setting…" autocomplete="off" role="combobox" aria-expanded={searchOpen && !!searchQuery.trim()} aria-controls={`${searchId}-preference-search-results`} aria-autocomplete="list" aria-activedescendant={searchOpen && searchResults[searchIndex] ? `${searchId}-preference-result-${searchIndex}` : undefined} bind:value={searchQuery} oninput={() => { searchOpen = true; searchIndex = 0; }} onfocus={() => searchOpen = true} onkeydown={searchKeydown} />
      {#if searchQuery}<button type="button" aria-label="Clear preferences search" onclick={clearSearch}>Clear</button>{/if}
    </div>
    {#if searchOpen && searchQuery.trim()}
      <div id={`${searchId}-preference-search-results`} class="search-results" role="listbox" aria-label="Preference search results">
        {#each searchResults as entry, index}
          <button id={`${searchId}-preference-result-${index}`} type="button" role="option" aria-selected={index === searchIndex} class:selected={index === searchIndex} onclick={() => void selectSearchResult(entry)}><strong>{entry.label}</strong><span>{SETTINGS_CATEGORY_LABELS[entry.category as SettingsCategoryId] ?? entry.category}</span><small>{entry.description}</small></button>
        {:else}<p role="status">No preferences found. Try a setting name or category.</p>{/each}
      </div>
    {/if}
  </div>
  <nav class="settings-nav" aria-label="Settings categories">
    <div class="category-picker">
      <span>Preferences category</span>
      <button bind:this={categoryTrigger} class="category-trigger" type="button" aria-label="Preferences category" aria-expanded={categoryMenuOpen} aria-controls="phone-preferences-categories" onclick={() => categoryMenuOpen = !categoryMenuOpen}>
        {#if currentCategory}<currentCategory.icon size={18} aria-hidden="true" /><strong>{currentCategory.label}</strong>{/if}<ChevronDown size={18} aria-hidden="true" />
      </button>
      {#if categoryMenuOpen}
        <div id="phone-preferences-categories" class="phone-category-list" role="group" aria-label="Preferences categories">
          {#each SETTINGS_GROUPS as group}
            <div class="nav-heading">{group}</div>
            {#each categories.filter(item => item.group === group) as item}
              <button type="button" class:active={activeCategory === item.id} aria-current={activeCategory === item.id ? 'page' : undefined} onclick={() => { category = item.id; categoryMenuOpen = false; }}><item.icon size={18} aria-hidden="true" /><strong>{item.label}</strong></button>
            {/each}
          {/each}
        </div>
      {/if}
    </div>
    <div class="category-list">
      {#each SETTINGS_GROUPS as group}
        <div class="nav-heading">{group}</div>
        {#each categories.filter(item => item.group === group) as item}
          <button type="button" class:active={activeCategory === item.id} aria-current={activeCategory === item.id ? "page" : undefined} aria-label={item.label} title={item.detail} onclick={() => category = item.id}>
            <item.icon size={18} aria-hidden="true" /><span><strong>{item.label}</strong></span>
          </button>
        {/each}
      {/each}
    </div>
  </nav>

  <div class="settings-content">
    <header class="settings-header">
      <div>
        <p>Preferences</p>
        <h1>{categories.find((item) => item.id === activeCategory)?.label}</h1>
      </div>
      <div class="save-state" aria-live="polite">
        {#if activeCategory === "connection"}<span>{iosConnectionAvailable ? 'iPhone app' : 'Android app'}</span>
        {:else if activeCategory === "lan"}<span>Local network</span>
        {:else if activeCategory === "remote"}<span>Desktop pairing</span>
        {:else if activeCategory === "extensions" || activeCategory === "environment"}<span>Applies on next harness launch</span>
        {:else if activeCategory === "agents"}<span>Browse and configure your agents</span>
        {:else if activeCategory === "approvals"}<span>Rules update immediately</span>
        {:else if pending > 0}<LoaderCircle class="spin" size={14} /> Saving…
        {:else if saveError}<span class="save-error">Could not save</span>
        {:else if savedAt}<Check size={14} /> Saved{:else}Controls apply on change; guidance uses Save{/if}
      </div>
      {#if headerActions}{@render headerActions()}{/if}
    </header>

    {#if saveError}
      <p class="error" role="alert">{saveError}</p>
    {/if}

    <div class="settings-category" use:motionView={{ key: activeCategory, y: 4, duration: 150, opacity: .9, enabled: visible && active }}>
    {#if activeCategory === "connection"}
      <div class="section-stack">
        <section class="setting-card" aria-labelledby="phone-connection-heading">
          <div class="card-heading"><h2 id="phone-connection-heading">Workspace connection</h2><p>{iosConnectionAvailable ? 'Switch between the nearby LAN workspace and your paired relay connection without leaving the app.' : 'Reconnect or pair this phone with your desktop through the encrypted relay.'}</p></div>
          <div class="setting-actions"><button class="secondary" type="button" onclick={iosConnectionAvailable ? changeIOSConnection : manageAndroidPairing}>{iosConnectionAvailable ? 'Change connection' : 'Manage pairing'}</button></div>
        </section>
      </div>
    {:else if activeCategory === "lan"}<LanSettings />
    {:else if activeCategory === "remote"}
      <div class="section-stack">
        <section class="setting-card" aria-labelledby="remote-control-heading">
          <div class="card-heading"><h2 id="remote-control-heading">Pair a phone</h2><p>Create a one-time pairing code from this desktop. The listener and remembered phones remain active while you use another Settings category or close Settings.</p></div>
          <div class="remote-control-host" bind:this={remoteControlHost}></div>
        </section>
      </div>
    {:else if activeCategory === "agents"}
      <div class="section-stack">
        <section class="setting-card" aria-labelledby="system-one-heading">
          <div class="card-heading"><h2 id="system-one-heading">System One</h2><p>Choose the default backend for routing, classifications and advisory decisions. Agents can override these defaults.</p></div>
          <label>Backend<select value={settings.systemOneBackend ?? 'type_safe'} disabled={pending > 0} onchange={(event) => void save({ systemOneBackend: event.currentTarget.value as Settings['systemOneBackend'] })}><option value="type_safe">TypeSafe</option><option value="laya">Local Laya</option></select></label>
          <label>Task routing<select value={settings.systemOneRouting ?? 'off'} disabled={pending > 0} onchange={(event) => void save({ systemOneRouting: event.currentTarget.value as Settings['systemOneRouting'] })}><option value="off">Off</option><option value="recommend">Recommend only</option><option value="safe_auto">Safe auto-route</option></select></label>
          <p class="hint">TypeSafe uses <code>TYPESAFE_API_KEY</code> from Environment &amp; Secrets. Local Laya runs on this desktop and starts on demand when its configured model is available.</p>
        </section>
        {#if agentEditor}{@render agentEditor()}{/if}
        <section class="setting-card" aria-labelledby="permissions-heading">
          <div class="card-heading"><h2 id="permissions-heading">Agent permissions</h2><p>Permission modes are configured per agent. Each task keeps the permission mode captured when it was created, so changing an agent affects future tasks.</p></div>
        </section>
      </div>
    {:else if activeCategory === "extensions"}
      <ExtensionsSettings {agents} {hosts}/>
    {:else if activeCategory === "environment"}
      <EnvironmentSecretsSettings />
    {:else if activeCategory === "approvals"}
      <div class="section-stack" data-approval-rules-settings>
        <section class="setting-card" aria-labelledby="saved-approvals-heading">
          <div class="card-heading"><h2 id="saved-approvals-heading">Saved approvals</h2><p>These rules only cover the exact agent, host, folder and launch identity that created them. Revoking a rule affects future requests only; work already approved keeps running.</p></div>
          <SavedApprovalRules rules={approvalRules} {agents} {hosts} onrevoke={onrevokeRule} revokingId={revokingRuleId}/>
        </section>
      </div>
    {:else if activeCategory === "profile"}
      <div class="section-stack">
        <section class="setting-card" aria-labelledby="your-name-heading">
          <div class="card-heading"><h2 id="your-name-heading">Your name</h2><p>Used by agents in new chats.</p></div>
          <label class="profile-name"><span class="sr-only">Your name</span><input aria-label="Your name" autocomplete="name" value={settings.userName ?? ""} aria-invalid={userNameError ? "true" : undefined} oninput={editUserName} onchange={saveUserName} /></label>
          {#if userNameError}<p class="error" role="alert">{userNameError}</p>{/if}
        </section>
      </div>
    {:else if activeCategory === "appearance"}
      <div class="section-stack">
        <section class="setting-card" aria-labelledby="theme-heading">
          <div class="card-heading"><h2 id="theme-heading">Appearance mode</h2><p>Follow the system, or keep one of your two palettes active.</p></div>
          <div class="segmented" aria-label="Theme">
            {#each ["system", "light", "dark"] as theme}
              <button type="button" class:chosen={settings.theme === theme} aria-pressed={settings.theme === theme}
                onclick={() => void save({ theme: theme as Settings["theme"] })}>{theme}</button>
            {/each}
          </div>
        </section>



        <section class="setting-card" aria-labelledby="app-theme-heading">
          <div class="card-heading"><h2 id="app-theme-heading">App theme</h2><p>Choose the palette Monitter uses in light and dark mode. System appearance switches between them automatically.</p></div>
          <div class="app-theme-selectors">
            {#each ['light', 'dark'] as mode}
              {@const selected = mode === 'light' ? selectedLightTheme : selectedDarkTheme}
              {@const palette = mode === 'light' ? selectedLightPalette : selectedDarkPalette}
              <label class="app-theme-label">
                <span>{mode === 'light' ? 'Light theme' : 'Dark theme'}</span>
                <details class="rich-theme-select">
                  <summary aria-label={`${mode === 'light' ? 'Light' : 'Dark'} theme: ${selected.label}`} style={`--theme-paper:${palette.paper};--theme-panel:${palette.panel};--theme-accent:${palette.accent};--theme-ink:${palette.ink}`}>
                    <span class="theme-preview" aria-hidden="true"><i></i><i></i><i></i></span>
                    <strong>{selected.label}</strong>
                    <ChevronDown size={15} aria-hidden="true" />
                  </summary>
                  <div class="theme-options" role="listbox" aria-label={`${mode === 'light' ? 'Light' : 'Dark'} theme choices`}>
                    {#each appThemes as option}
                      {@const optionPalette = option[mode as 'light' | 'dark']}
                      <button type="button" role="option" aria-selected={$appTheme[mode as 'light' | 'dark'] === option.id} class:chosen={$appTheme[mode as 'light' | 'dark'] === option.id} style={`--theme-paper:${optionPalette.paper};--theme-panel:${optionPalette.panel};--theme-accent:${optionPalette.accent};--theme-ink:${optionPalette.ink}`} onclick={(event)=>chooseAppTheme(mode as 'light' | 'dark', option.id, event)}>
                        <span class="theme-preview" aria-hidden="true"><i></i><i></i><i></i></span><strong>{option.label}</strong>{#if $appTheme[mode as 'light' | 'dark'] === option.id}<Check size={14} aria-hidden="true" />{/if}
                      </button>
                    {/each}
                  </div>
                </details>
              </label>
            {/each}
          </div>
        </section>

        <section class="setting-card" aria-labelledby="window-surface-heading">
          <div class="card-heading"><h2 id="window-surface-heading">Window surface</h2><p>Choose how much shows through the connected desktop’s native Monitter window. This does not make your phone or browser transparent.</p></div>
          <div class="segmented" aria-label="Primary window surface">
            {#each windowSurfaces as surface}
              <button type="button" class:chosen={windowSurface === surface} aria-pressed={windowSurface === surface}
                onclick={() => void save({ windowSurface: surface })}>{surface}</button>
            {/each}
          </div>
          <label class:disabled={windowSurface === 'opaque'} class="range-setting">Background transparency <strong>{windowTransparency}%</strong>
            <input class="range" type="range" use:rangeFill={windowTransparency} aria-label="Background transparency" aria-valuetext={`${windowTransparency}%`} min="0" max="100" step="1" disabled={windowSurface === 'opaque'} value={windowTransparency} oninput={(event) => void save({ windowTransparency: Number(event.currentTarget.value) })} />
          </label>
          <div class="range-footer"><span>Opaque</span><button type="button" onclick={() => void save({ windowTransparency: 18 })}>Reset to default · 18%</button><span>100%</span></div>
          <p class="hint">Opaque ignores this slider. Translucent and glass use it for the primary window background; glass also adds blur.</p>
        </section>

        <section class="setting-card" aria-labelledby="contrast-heading">
          <div class="card-heading inline-heading"><div><h2 id="contrast-heading">Contrast</h2><p>Push surfaces and text further apart while keeping the selected themes.</p></div><strong>{$appTheme.contrast}%</strong></div>
          <label class="range-setting">Theme contrast
            <input class="range" type="range" use:rangeFill={$appTheme.contrast} aria-label="Theme contrast" aria-valuetext={`${$appTheme.contrast}% stronger than the preset`} min="0" max="100" step="1" value={$appTheme.contrast} oninput={event=>setAppThemeContrast(Number(event.currentTarget.value))} />
          </label>
          <div class="range-footer"><span>Preset</span><button type="button" onclick={()=>setAppThemeContrast(0)}>Reset to preset</button><span>Maximum</span></div>
          <p class="hint">Dark palettes use darker surfaces and lighter text; light palettes do the reverse. Saved on this device/browser.</p>
        </section>

        <details class="advanced-theme">
          <summary><span><strong>Advanced theme controls</strong><small>Fine-tune both light and dark palettes together.</small></span><ChevronDown size={16} aria-hidden="true" /></summary>
          <div class="advanced-theme-content">
            <section class="setting-card" aria-labelledby="accent-heading">
              <div class="card-heading"><h2 id="accent-heading">Accent colour</h2><p>Override the selected themes with one accent in both modes.</p></div>
              <div class="swatches">
                {#each accents as accent}
                  <button type="button" aria-label={accent} class:chosen={$appTheme.accent === accent}
                    style={`--swatch:${accent}`} onclick={() => setAppThemeAccent(accent)}></button>
                {/each}
                <label class="colour-picker"><span>Custom accent colour</span><input aria-label="Custom accent colour" type="color" value={advancedAccent} onchange={(event) => setAppThemeAccent(event.currentTarget.value)} /></label>
              </div>
              <div class="theme-default-row"><span>{#if $appTheme.accent}Custom accent applies to both themes.{:else}Each theme is using its own accent.{/if}</span><button type="button" disabled={!$appTheme.accent} onclick={()=>setAppThemeAccent(null)}>Use theme accents</button></div>
              <label class="range-setting">Tint intensity <strong>{$surfaceTint}%</strong>
                <input class="range" type="range" use:rangeFill={$surfaceTint} aria-label="Tint intensity" aria-valuetext={`${$surfaceTint}%`} min="0" max="50" step="1" value={$surfaceTint} oninput={event=>setSurfaceTint(Number(event.currentTarget.value))} />
              </label>
              <div class="range-footer"><span>0%</span><button type="button" onclick={()=>setSurfaceTint(DEFAULT_SURFACE_TINT)}>Reset to default · {DEFAULT_SURFACE_TINT}%</button><span>50%</span></div>
              <p class="hint">Light mode uses half this intensity. Saved on this device/browser.</p>
            </section>

            <section class="setting-card" aria-labelledby="borders-heading">
              <div class="card-heading"><h2 id="borders-heading">Borders & dividers</h2><p>Adjust structural lines in both themes.</p></div>
              <label class="range-setting">Line opacity <strong>{$borderOpacity}%</strong>
                <input class="range" type="range" use:rangeFill={$borderOpacity} aria-label="Border and divider opacity" aria-valuetext={`${$borderOpacity}%`} min="0" max="100" step="1" value={$borderOpacity} oninput={event=>setBorderOpacity(Number(event.currentTarget.value))} />
              </label>
              <div class="range-footer"><span>0%</span><button type="button" onclick={()=>setBorderOpacity(DEFAULT_BORDER_OPACITY)}>Reset to default · {DEFAULT_BORDER_OPACITY}%</button><span>100%</span></div>
              <p class="hint">Saved on this device/browser.</p>
            </section>

            <button type="button" class="reset-theme" onclick={resetAppTheme}>Reset themes, accent and contrast</button>
          </div>
        </details>

        <section class="setting-card" aria-labelledby="terminal-theme-heading">
          <div class="card-heading"><h2 id="terminal-theme-heading">Terminal colour theme</h2><p>Choose a familiar ANSI palette for every terminal. Open terminals update immediately.</p></div>
          <label class="terminal-theme-picker">Colour theme<select aria-label="Terminal colour theme" value={$terminalTheme} onchange={event=>setTerminalTheme(event.currentTarget.value as TerminalThemeId)}>{#each terminalThemes as option}<option value={option.id}>{option.label}</option>{/each}</select></label>
          <div class="terminal-palette" aria-hidden="true" title={`${selectedTerminalTheme.label} ANSI colours`}>
            {#each [selectedTerminalTheme.palette.black,selectedTerminalTheme.palette.red,selectedTerminalTheme.palette.green,selectedTerminalTheme.palette.yellow,selectedTerminalTheme.palette.blue,selectedTerminalTheme.palette.magenta,selectedTerminalTheme.palette.cyan,selectedTerminalTheme.palette.white,selectedTerminalTheme.palette.brightBlack,selectedTerminalTheme.palette.brightRed,selectedTerminalTheme.palette.brightGreen,selectedTerminalTheme.palette.brightYellow,selectedTerminalTheme.palette.brightBlue,selectedTerminalTheme.palette.brightMagenta,selectedTerminalTheme.palette.brightCyan,selectedTerminalTheme.palette.brightWhite] as colour}<span style={`--terminal-swatch:${colour}`}></span>{/each}
          </div>
          <p class="hint">Saved on this device/browser.</p>
        </section>



        <section class="setting-card" aria-labelledby="activity-animation-heading">
          <div class="card-heading"><h2 id="activity-animation-heading">Working animation</h2><p>Choose one accent effect shown while an agent is working.</p></div>
          <div class="segmented activity-animation" aria-label="Working animation">
            {#each [{ id: 'sparkles', label: 'Sparkles' }, { id: 'liquid', label: 'Liquid wave' }, { id: 'grid', label: 'Pulse grid' }, { id: 'matrix', label: 'Letter stream' }] as option}
              <button type="button" class:chosen={(settings.activityAnimation ?? 'sparkles') === option.id} aria-pressed={(settings.activityAnimation ?? 'sparkles') === option.id}
                onclick={() => void save({ activityAnimation: option.id as NonNullable<Settings['activityAnimation']> })}>{option.label}</button>
            {/each}
          </div>
          <label class="range-setting">Animation height <strong>{activityAnimationExtent}%</strong>
            <input class="range" type="range" use:rangeFill={activityAnimationExtent} aria-label="Animation height" aria-valuetext={`${activityAnimationExtent}% of the pane`} min="20" max="90" step="1" value={activityAnimationExtent} onchange={(event) => void save({ activityAnimationExtent: Number(event.currentTarget.value) })} />
          </label>
          <div class="range-footer"><span>20%</span><button type="button" onclick={() => void save({ activityAnimationExtent: 20 })}>Reset to default · 20%</button><span>90%</span></div>
          <p class="hint">How much of the pane the animation fills before it fades away. Letter stream uses changing glyphs in a Matrix-style cascade. The Motion setting in Layout & panes can still reduce or turn off all movement.</p>
        </section>







      </div>
    {:else if activeCategory === "interface"}
      <div class="section-stack">
        <section class="setting-card" aria-labelledby="scale-heading">
          <div class="card-heading inline-heading"><div><h2 id="scale-heading">Interface scale</h2><p>Resize text and controls for this {interfaceScale === undefined ? 'connection' : 'viewer type'}.</p></div><strong>{displayedInterfaceScale}%</strong></div>
          <input class="range" type="range" use:rangeFill={displayedInterfaceScale} aria-label="Interface scale" min="80" max="200" step="5" value={displayedInterfaceScale} onchange={(event) => void saveInterfaceScale(Number(event.currentTarget.value))} />
          <div class="range-footer"><span>80%</span><button type="button" onclick={() => void saveInterfaceScale(125)}>Reset to default · 125%</button><span>200%</span></div>
          {#if interfaceScale !== undefined}<p class="hint">Saved on this device/browser for {interfaceScaleViewer ?? 'desktop'} viewers, independent of the connected workspace.</p>{/if}
        </section>
        <section class="setting-card" aria-labelledby="density-heading">
          <div class="card-heading"><h2 id="density-heading">Interface density</h2><p>Adjust the height and spacing of tabs, sidebars and pane controls.</p></div>
          <input class="range density-range" type="range" use:rangeFill={densities.indexOf(density)} aria-label="Interface density" aria-valuetext={density} min="0" max="2" step="1" value={densities.indexOf(density)} onchange={(event) => void save({ interfaceDensity: densities[Number(event.currentTarget.value)] ?? 'normal' })} />
          <div class="density-labels">
            {#each densities as option}<button type="button" class:chosen={density === option} onclick={() => void save({ interfaceDensity: option })}>{option}</button>{/each}
          </div>
        </section>
        <section class="setting-card" aria-labelledby="tabs-heading">
          <div class="card-heading"><h2 id="tabs-heading">Tabs</h2><p>Choose a classic rounded strip or a modern full-height straight-edge strip.</p></div>
          <div class="segmented" aria-label="Tab style">
            {#each ['classic', 'modern'] as tabStyle}
              <button type="button" class:chosen={(settings.tabStyle ?? 'classic') === tabStyle} aria-pressed={(settings.tabStyle ?? 'classic') === tabStyle} onclick={() => void save({ tabStyle: tabStyle as NonNullable<Settings['tabStyle']> })}>{tabStyle}</button>
            {/each}
          </div>
          <label class="switch-row"><span><strong>Show tab close buttons</strong><small>Tabs can also be closed with your chosen keyboard shortcuts.</small></span><input type="checkbox" role="switch" aria-label="Show tab close buttons" checked={settings.showTabCloseButtons !== false} onchange={event=>void save({showTabCloseButtons:event.currentTarget.checked})}/></label>
          <label class="switch-row"><span><strong>Auto hide tabs</strong><small>Reveal a pane's tabs by hovering over its top bar.</small></span><input type="checkbox" role="switch" aria-label="Auto hide tabs" checked={settings.autoHideTabs === true} onchange={event=>void save({autoHideTabs:event.currentTarget.checked})}/></label>
        </section>
        <section class="setting-card" aria-labelledby="panes-heading">
          <div class="card-heading"><h2 id="panes-heading">Pane appearance</h2><p>Keep the active workspace easy to identify.</p></div>
          <label class="switch-row"><span><strong>Highlight active pane</strong><small>Draw an accent-colour border around the active pane.</small></span><input type="checkbox" role="switch" aria-label="Highlight active pane" checked={settings.showActivePaneBorder ?? true} onchange={(event) => void save({ showActivePaneBorder: event.currentTarget.checked })} /></label>
          <label class="switch-row"><span><strong>Dim inactive panes</strong><small>Reduce visual weight for panes that are not active.</small></span><input type="checkbox" role="switch" aria-label="Dim inactive panes" checked={settings.dimInactivePanes ?? true} onchange={(event) => void save({ dimInactivePanes: event.currentTarget.checked })} /></label>
          <label class:disabled={settings.dimInactivePanes === false} class="range-setting">Inactive pane opacity <strong>{Math.round((settings.inactivePaneOpacity ?? 0.6) * 100)}%</strong><input class="range" type="range" use:rangeFill={(settings.inactivePaneOpacity ?? 0.6) * 100} aria-label="Inactive pane opacity" min="10" max="90" step="5" disabled={settings.dimInactivePanes === false} value={(settings.inactivePaneOpacity ?? 0.6) * 100} onchange={(event) => void save({ inactivePaneOpacity: Number(event.currentTarget.value) / 100 })} /></label>
        </section>
        <section class="setting-card" aria-labelledby="motion-heading">
          <div class="card-heading"><h2 id="motion-heading">Motion</h2><p>System follows your device. On keeps Monitter animated even when Reduce Motion is enabled.</p></div>
          <div class="segmented" aria-label="Motion">
            {#each ['system', 'subtle', 'on', 'off'] as preference}
              <button type="button" class:chosen={$motionPreference === preference} aria-pressed={$motionPreference === preference}
                onclick={() => setMotionPreference(preference as MotionPreference)}>{preference[0].toUpperCase() + preference.slice(1)}</button>
            {/each}
          </div>
          <p class="hint">Saved on this device/browser.</p>
        </section>
      </div>
    {:else if activeCategory === "typography"}
      <div class="section-stack">
        <section class="setting-card" aria-labelledby="fonts-heading">
          <div class="card-heading"><h2 id="fonts-heading">Fonts</h2><p>Choose from fonts installed on this desktop, or type a family name. Clear a field to restore its default.</p></div>
          <div class="font-grid">
            {#each fonts as font}
              <div class="font-setting">
                <label>{font.label}<input aria-label={font.label} list={font.key === "terminalFont" ? "terminal-font-choices" : "text-font-choices"} placeholder={font.fallback + " (default)"} maxlength="100" value={settings[font.key] ?? ""} onchange={(event) => void save({ [font.key]: event.currentTarget.value.trim() })} /></label>
                <label>{font.label} base size (px)<input type="number" aria-label={font.label + " base size"} min="8" max="32" step="1" value={settings[font.sizeKey] ?? font.size} onchange={(event) => saveNumber(event, font.sizeKey, font.size)} /></label>
                <label class="font-weight-row"><span>{font.label} weight <strong>{previewWeights[font.weightKey] ?? settings[font.weightKey] ?? 400}</strong></span><input class="range" type="range" use:rangeFill={previewWeights[font.weightKey] ?? settings[font.weightKey] ?? 400} aria-label={font.label + " weight"} min="300" max="700" step="100" value={settings[font.weightKey] ?? 400} oninput={event => previewFontWeight(event, font.weightKey)} onchange={event => void saveFontWeight(event, font.weightKey)} /><small>Light · Regular · Medium · Semibold · Bold</small></label>
              </div>
            {/each}
          </div>
          <datalist id="text-font-choices">{#each textFontChoices as name}<option value={name}></option>{/each}</datalist>
          <datalist id="terminal-font-choices">{#each terminalFontChoices as name}<option value={name}></option>{/each}</datalist>
          <p class="hint">{#if systemFontError}Could not load local font suggestions: {systemFontError}. You can still type any installed family name.{:else if systemFonts.length}Loaded {systemFonts.length} local font families. {/if}Base sizes are before interface scaling. Weight steps depend on the selected font's available styles; headings and bold text retain their emphasis. Use a monospace font for terminals.</p>
        </section>
        <section class="setting-card" aria-labelledby="line-height-heading">
          <div class="card-heading"><h2 id="line-height-heading">Line height</h2><p>Control the vertical space in chat messages and terminal output.</p></div>
          <label class="range-setting">Chat line height <strong>{(settings.chatLineHeight ?? 1.65).toFixed(2)}×</strong><input class="range" type="range" use:rangeFill={settings.chatLineHeight ?? 1.65} aria-label="Chat line height" min="1" max="2.5" step="0.05" value={settings.chatLineHeight ?? 1.65} onchange={(event) => saveLineHeight(event, "chatLineHeight", 1.65)} /></label>
          <label class="range-setting">Terminal line height <strong>{(settings.terminalLineHeight ?? 1).toFixed(2)}×</strong><input class="range" type="range" use:rangeFill={settings.terminalLineHeight ?? 1} aria-label="Terminal line height" min="1" max="2.5" step="0.05" value={settings.terminalLineHeight ?? 1} onchange={(event) => saveLineHeight(event, "terminalLineHeight", 1)} /></label>
          <p class="hint">These values are relative to each surface’s chosen font size. Terminal changes refit open terminal tabs immediately.</p>
        </section>
      </div>
    {:else if activeCategory === "behaviour"}
      <div class="section-stack">
        <section class="setting-card" aria-labelledby="shortcut-heading">
          <div class="card-heading"><h2 id="shortcut-heading">Keyboard shortcuts</h2><p>Choose how workspace commands and pane navigation behave.</p></div>
          <label>Shortcut mode<select aria-label="Shortcut mode" value={settings.shortcutMode ?? 'standard'} onchange={event=>void save({shortcutMode:event.currentTarget.value as 'standard'|'vim'})}><option value="standard">Standard</option><option value="vim">Vim</option></select></label>
          <p class="hint">{#if settings.shortcutMode === 'vim'}Escape then : opens commands. Ctrl/Cmd-W then an arrow or h/j/k/l moves between panes. Use :q to close a tab. Terminal keystrokes stay with the terminal.{:else}Cmd/Ctrl-W closes the current tab. Preferences and the command palette keep their standard shortcuts.{/if} Cmd/Ctrl+Shift+arrow moves the current tab to a pane in that direction, creating one if needed. Cmd/Ctrl+Option/Alt+Up/Down focuses the pane above or below.</p>
        </section>
        <section class="setting-card" aria-labelledby="focus-heading">
          <div class="card-heading"><h2 id="focus-heading">Workspace focus</h2><p>Set how split panes respond as you move through them.</p></div>
          <label class="switch-row"><span><strong>Focus follows mouse</strong><small>Activate a pane when the pointer enters it.</small></span><input type="checkbox" role="switch" aria-label="Focus follows mouse" checked={settings.focusFollowsMouse ?? false} onchange={(event) => void save({ focusFollowsMouse: event.currentTarget.checked })} /></label>
        </section>


      </div>
    {:else if activeCategory === "collaboration"}
      <div class="section-stack">
        <section class="setting-card" aria-labelledby="project-board-heading">
          <div class="card-heading"><h2 id="project-board-heading">Project boards</h2><p>Private coordination notes shown as #channels for each project.</p></div>
          <label class="switch-row"><span><strong>Enable project boards</strong><small>Agents working in a project receive recent notes at turn start and can check for newer notes at meaningful checkpoints. Posting never wakes another agent. Turning this off hides boards but preserves their notes.</small></span><input type="checkbox" role="switch" aria-label="Enable project boards" checked={settings.projectBoardEnabled === true} onchange={(event) => void save({ projectBoardEnabled: event.currentTarget.checked })} /></label>
          <label class="board-guidance-field"><strong>Default agent guidance</strong><textarea bind:value={boardGuidanceDraft} maxlength="8000" rows="6" aria-label="Default project-board guidance" placeholder="Use the board when work could affect coordination with other agents…"></textarea><small>{Array.from(boardGuidanceDraft).length}/8000 characters. Project-specific guidance overrides this; blank uses Monitter's built-in wording. Guidance is context and does not grant permission.</small></label>
          <div class="setting-actions"><button class="secondary" type="button" disabled={pending > 0} onclick={() => { boardGuidanceDraft = ""; void save({ boardGuidanceText: null }); }}>Reset to built-in wording</button><button class="primary" type="button" disabled={pending > 0 || Array.from(boardGuidanceDraft).length > 8000} onclick={() => void save({ boardGuidanceText: boardGuidanceDraft.trim() ? boardGuidanceDraft : null })}>Save guidance</button></div>
        </section>
      </div>
    {:else if activeCategory === "conversation"}
      <div class="section-stack">

        <section class="setting-card" aria-labelledby="messages-heading">
          <div class="card-heading"><h2 id="messages-heading">Messages</h2><p>Choose the keyboard shortcut that sends a task or channel message.</p></div>
          <label class="switch-row"><span><strong>Enter to send</strong><small>{settings.sendWithEnter ? "Enter sends. Shift+Enter adds a new line." : "Cmd/Ctrl+Enter sends. Enter adds a new line."}</small></span><input type="checkbox" role="switch" aria-label="Enter to send" checked={settings.sendWithEnter ?? false} onchange={(event) => void save({ sendWithEnter: event.currentTarget.checked })} /></label>
        </section>
        <section class="setting-card" aria-labelledby="busy-heading">
          <div class="card-heading"><h2 id="busy-heading">Busy agents</h2><p>Choose what happens when you send another message during a running turn.</p></div>
          <label class="switch-row"><span><strong>Default to steering busy agents</strong><small>Off queues a message for the next turn. On steers a live Codex turn or an ACP agent that explicitly supports it; other harnesses queue safely.</small></span><input type="checkbox" role="switch" aria-label="Default to steering busy agents" checked={settings.busyMessageMode === "steer"} onchange={(event) => void save({ busyMessageMode: event.currentTarget.checked ? "steer" : "queue" })} /></label>
          <p class="hint">Follow-ups stay queued until the active harness confirms the steer. Queued messages appear above the input box.</p>
        </section>
        {#if !isLanBrowser() && getBridge().available && typeof navigator !== 'undefined' && /Mac/.test(navigator.platform)}
          <section class="setting-card" aria-labelledby="voice-transcription-heading">
            <div class="card-heading"><h2 id="voice-transcription-heading">Voice transcription</h2><p>Choose how voice recordings are transcribed on this desktop. The result is added to your editable message draft.</p></div>
            <label>Transcription engine<select aria-label="Voice transcription engine" value={settings.voiceTranscriptionEngine ?? 'whisper'} onchange={event=>void save({voiceTranscriptionEngine:event.currentTarget.value as 'whisper'|'apple'})}><option value="whisper">Whisper (local)</option><option value="apple">Apple on-device</option></select></label>
            <p class="hint">Apple on-device transcription is available in the macOS app. Whisper remains the default. Voice audio is not attached to the message.</p>
          </section>
        {/if}
        {#if mobileNativeSpeechAvailable}
          <section class="setting-card" aria-labelledby="speech-heading">
            <div class="card-heading"><h2 id="speech-heading">Voice transcription on this {mobileSpeechDevice}</h2><p>Choose where spoken messages become editable text. This choice is saved on this {mobileSpeechDevice}.</p></div>
            <label class="speech-choice"><input type="radio" name="mobile-speech-mode" value="desktop" checked={$mobileSpeechMode === 'desktop'} onchange={() => setMobileSpeechMode('desktop')}/><span><strong>Desktop Whisper</strong><small>Current method. The recording goes to your paired desktop for local transcription.</small></span></label>
            <label class="speech-choice"><input type="radio" name="mobile-speech-mode" value="on-device" checked={$mobileSpeechMode === 'on-device'} onchange={() => setMobileSpeechMode('on-device')}/><span><strong>On this {mobileSpeechDevice}</strong><small>Recognize speech on the phone and send only the text. Availability depends on the phone and language.</small></span></label>
          </section>
        {/if}

        <section class="setting-card" aria-labelledby="activity-heading">
          <div class="card-heading"><h2 id="activity-heading">Conversation activity</h2><p>Control supporting information shown alongside messages.</p></div>
          <label class="switch-row"><span><strong>Show tool activity</strong><small>Show collapsible blocks for activity supplied by the harness.</small></span><input type="checkbox" role="switch" aria-label="Show tool activity" checked={settings.showToolActivity !== false} onchange={(event) => void save({ showToolActivity: event.currentTarget.checked })} /></label>
          <label class="switch-row"><span><strong>Compress tool calls</strong><small>Combine calls of the same kind across thinking time within each turn. Open the summary to see every call.</small></span><input type="checkbox" role="switch" aria-label="Compress tool calls" checked={settings.compressToolCalls === true} onchange={(event) => void save({ compressToolCalls: event.currentTarget.checked })} /></label>
          <label class="switch-row"><span><strong>Tint my messages</strong><small>Use the accent colour for your message bubbles.</small></span><input type="checkbox" role="switch" aria-label="Tint my messages" checked={settings.tintUserMessages ?? false} onchange={event=>void save({tintUserMessages:event.currentTarget.checked})}/></label>
          <label class="switch-row"><span><strong>Show reasoning summaries</strong><small>Show summaries supplied by the harness.</small></span><input type="checkbox" role="switch" aria-label="Show reasoning summaries" checked={settings.showReasoningSummaries !== false} onchange={(event) => void save({ showReasoningSummaries: event.currentTarget.checked })} /></label>
        </section>
        <section class="setting-card" aria-labelledby="monitter-mcp-approval-heading">
          <div class="card-heading"><h2 id="monitter-mcp-approval-heading">Monitter MCP approvals</h2><p>Choose whether built-in Monitter tools run without a harness approval prompt.</p></div>
          <label class="switch-row"><span><strong>Automatically approve Monitter tools</strong><small>Let Codex and Claude use built-in Monitter tools without asking each time. Host terminal commands and skill installation still need approval. Changes apply when the agent process next starts; running agents keep their current setting.</small></span><input type="checkbox" role="switch" aria-label="Automatically approve Monitter tools" checked={settings.autoApproveMonitterMcp === true} disabled={pending > 0 || settings.autoApproveMonitterMcp === undefined} onchange={(event) => void save({ autoApproveMonitterMcp: event.currentTarget.checked })} /></label>
          {#if settings.autoApproveMonitterMcp === undefined}<p class="hint">This setting requires a Monitter backend update.</p>{/if}
        </section>
      </div>
    {/if}
    </div>
  </div>
</section>

<style>
  .preferences-search { grid-column:1 / -1; position:relative; padding:12px 16px; border-bottom:1px solid var(--line); z-index:3; }
  .preferences-search > label { display:block; margin-bottom:5px; color:var(--muted); font-size:11px; }
  .search-input-row { display:flex; gap:8px; }
  .search-input-row input { min-width:0; width:100%; padding:9px 11px; border:1px solid var(--line); border-radius:7px; background:var(--paper); color:var(--ink); font:inherit; font-size:13px; }
  .search-input-row input::-webkit-search-cancel-button { display:none; }
  .search-input-row button { border:1px solid var(--line); border-radius:7px; background:var(--soft); color:var(--ink); cursor:pointer; }
  .search-results { position:absolute; left:16px; right:16px; top:calc(100% - 6px); max-height:min(360px,50vh); overflow:auto; padding:5px; border:1px solid var(--line); border-radius:8px; background:var(--paper); box-shadow:0 8px 24px #0002; }
  .search-results button { display:grid; grid-template-columns:1fr auto; gap:4px 10px; width:100%; padding:10px; border:0; border-radius:5px; text-align:left; font:inherit; background:transparent; color:var(--ink); cursor:pointer; }
  .search-results button.selected,.search-results button:hover { background:var(--soft); }
  .search-results span,.search-results small { color:var(--muted); font-size:11px; }
  .search-results small { grid-column:1 / -1; }
  .search-results p { padding:10px; color:var(--muted); font-size:12px; }
  .preferences-search input:focus-visible,.preferences-search button:focus-visible { outline:2px solid var(--accent); outline-offset:2px; }
  .settings-pane :global(.search-highlight) { outline:2px solid var(--accent); outline-offset:3px; }

  .settings-pane { display:grid; flex:1; width:100%; min-width:0; grid-template-columns:220px minmax(0, 1fr); grid-template-rows:auto minmax(0,1fr); height:100%; min-height:0; color:var(--ink); background:var(--paper); font-family:var(--interface-font, "IBM Plex Sans", system-ui, sans-serif); }
  .settings-nav { min-height:0; overflow:auto; padding:20px 12px; border-right:1px solid var(--line); background:var(--paper); }
  .nav-heading { padding:0 9px 11px; color:var(--muted); font:600 calc(10px * var(--interface-font-ratio, 1)) var(--mono, monospace); letter-spacing:.09em; text-transform:uppercase; }
  .settings-nav button { display:flex; width:100%; align-items:flex-start; gap:9px; padding:10px 9px; border:0; border-radius:7px; color:var(--muted); background:transparent; text-align:left; font-family:inherit; cursor:pointer; }
  .settings-nav button:hover { color:var(--ink); background:color-mix(in srgb, var(--accent) 7%, transparent); }
  .settings-nav button.active { color:var(--accent-ink, var(--accent)); background:color-mix(in srgb, var(--accent) 13%, transparent); }
  .settings-nav span { display:grid; gap:2px; min-width:0; }.settings-nav strong { font-size:calc(12px * var(--interface-font-ratio, 1)); font-weight:600; }
  .settings-content { --scroll-fade:20px; -webkit-mask-image:linear-gradient(to bottom,transparent 0,#000 var(--scroll-fade),#000 calc(100% - var(--scroll-fade)),transparent 100%); mask-image:linear-gradient(to bottom,transparent 0,#000 var(--scroll-fade),#000 calc(100% - var(--scroll-fade)),transparent 100%); min-width:0; min-height:0; overflow:auto; padding:clamp(18px, 4cqi, 38px); }
  .settings-header { display:flex; align-items:flex-start; justify-content:space-between; gap:16px; max-width:760px; margin:0 auto 24px; }.settings-header p { margin:0 0 4px; color:var(--muted); font:600 calc(10px * var(--interface-font-ratio, 1)) var(--mono, monospace); letter-spacing:.09em; text-transform:uppercase; }.settings-header h1 { margin:0; font-size:calc(24px * var(--interface-font-ratio, 1)); letter-spacing:-.03em; }.save-state { display:flex; flex:none; align-items:center; gap:5px; margin-top:4px; color:var(--muted); font-size:calc(11px * var(--interface-font-ratio, 1)); white-space:nowrap; }.save-error { color:#b84c44; }.save-state :global(svg.spin) { animation:spin .85s linear infinite; }
  .settings-category { min-width:0; }.section-stack { display:grid; gap:14px; max-width:760px; margin:0 auto; }.setting-card { display:grid; gap:16px; padding:18px; border:1px solid var(--line); border-radius:10px; background:var(--panel); box-shadow:0 1px 2px rgba(0,0,0,.025); }.card-heading h2 { margin:0 0 4px; font-size:calc(14px * var(--interface-font-ratio, 1)); }.card-heading p,.hint { margin:0; color:var(--muted); font-size:calc(11.5px * var(--interface-font-ratio, 1)); line-height:1.5; }.inline-heading { display:flex; align-items:start; justify-content:space-between; gap:12px; }.inline-heading > strong { color:var(--accent-ink, var(--accent)); font:600 calc(13px * var(--interface-font-ratio, 1)) var(--mono, monospace); }
  .segmented { display:flex; padding:3px; border:1px solid var(--line); border-radius:7px; background:var(--soft); }.segmented button { flex:1; padding:7px 8px; border:0; border-radius:4px; color:var(--muted); background:transparent; font:calc(11.5px * var(--interface-font-ratio, 1)) var(--interface-font, sans-serif); text-transform:capitalize; cursor:pointer; }.segmented button.chosen { color:var(--ink); background:var(--panel); box-shadow:0 1px 2px rgba(0,0,0,.08); }
  .app-theme-selectors { display:grid; grid-template-columns:repeat(2,minmax(0,1fr)); gap:12px; }.app-theme-label { display:grid; gap:6px; color:var(--muted); font-size:calc(11px * var(--interface-font-ratio,1)); }.rich-theme-select { position:relative; color:var(--ink); }.rich-theme-select > summary { display:grid; grid-template-columns:44px minmax(0,1fr) auto; align-items:center; gap:9px; min-height:44px; padding:7px; border:1px solid var(--line); border-radius:7px; background:var(--paper); cursor:pointer; list-style:none; }.rich-theme-select > summary::-webkit-details-marker { display:none; }.rich-theme-select > summary:hover,.rich-theme-select[open] > summary { border-color:color-mix(in srgb,var(--accent) 55%,var(--line)); background:var(--soft); }.rich-theme-select > summary strong,.theme-options strong { overflow:hidden; font-size:calc(11.5px * var(--interface-font-ratio,1)); font-weight:600; text-overflow:ellipsis; white-space:nowrap; }.rich-theme-select > summary > :global(svg) { color:var(--muted); transition:transform .15s ease; }.rich-theme-select[open] > summary > :global(svg) { transform:rotate(180deg); }.theme-options { position:absolute; z-index:12; top:calc(100% + 5px); left:0; display:grid; width:100%; max-height:280px; overflow:auto; padding:5px; border:1px solid var(--line); border-radius:8px; background:var(--panel); box-shadow:0 18px 40px rgba(0,0,0,.35); }.theme-options button { display:grid; grid-template-columns:44px minmax(0,1fr) 14px; align-items:center; gap:9px; width:100%; min-width:0; padding:6px; border:0; border-radius:5px; color:var(--muted); background:transparent; text-align:left; cursor:pointer; }.theme-options button:hover,.theme-options button.chosen { color:var(--ink); background:var(--soft); }.theme-options button.chosen > :global(svg) { color:var(--accent-ink); }.theme-preview { display:grid; grid-template-columns:repeat(3,1fr); width:44px; height:28px; overflow:hidden; border:1px solid color-mix(in srgb,var(--theme-ink) 30%,transparent); border-radius:5px; background:var(--theme-paper); }.theme-preview i:first-child { background:var(--theme-paper); }.theme-preview i:nth-child(2) { background:var(--theme-panel); }.theme-preview i:last-child { background:var(--theme-accent); }
  .advanced-theme { overflow:visible; border:1px solid var(--line); border-radius:10px; background:var(--panel); }.advanced-theme > summary { display:flex; align-items:center; justify-content:space-between; gap:12px; padding:16px 18px; cursor:pointer; list-style:none; }.advanced-theme > summary::-webkit-details-marker { display:none; }.advanced-theme > summary span { display:grid; gap:3px; }.advanced-theme > summary strong { font-size:calc(13px * var(--interface-font-ratio,1)); }.advanced-theme > summary small { color:var(--muted); font-size:calc(11px * var(--interface-font-ratio,1)); }.advanced-theme > summary > :global(svg) { flex:none; color:var(--muted); transition:transform .15s ease; }.advanced-theme[open] > summary > :global(svg) { transform:rotate(180deg); }.advanced-theme-content { display:grid; gap:10px; padding:0 10px 10px; }.advanced-theme-content > .setting-card { box-shadow:none; }.theme-default-row { display:flex; align-items:center; justify-content:space-between; gap:12px; color:var(--muted); font-size:calc(10.5px * var(--interface-font-ratio,1)); }.theme-default-row button,.reset-theme { padding:6px 8px; border:1px solid var(--line); border-radius:6px; color:var(--ink); background:var(--paper); font:calc(10.5px * var(--interface-font-ratio,1)) var(--interface-font,sans-serif); cursor:pointer; }.theme-default-row button:disabled { opacity:.45; cursor:default; }.reset-theme { justify-self:end; margin:2px 4px 4px; color:var(--muted); }
  .swatches { display:flex; align-items:center; gap:9px; flex-wrap:wrap; }.swatches > button { width:26px; height:26px; padding:0; border:2px solid transparent; border-radius:50%; background:var(--swatch); cursor:pointer; }.swatches > button.chosen { border-color:var(--ink); outline:2px solid var(--paper); outline-offset:-4px; }.colour-picker { display:flex; align-items:center; gap:7px; margin-left:3px; color:var(--muted); font-size:calc(11px * var(--interface-font-ratio, 1)); }.colour-picker input { width:28px; height:25px; padding:1px; border:1px solid var(--line); border-radius:5px; background:var(--paper); cursor:pointer; }.colour-picker span { position:absolute; width:1px; height:1px; overflow:hidden; clip:rect(0 0 0 0); }
  .range { width:100%; padding:0; accent-color:var(--accent); cursor:pointer; }.range:disabled { cursor:not-allowed; }.range-footer { display:flex; align-items:center; justify-content:space-between; gap:10px; color:var(--muted); font:calc(10px * var(--interface-font-ratio, 1)) var(--mono, monospace); }.range-footer button { padding:0; border:0; color:var(--accent-ink, var(--accent)); background:none; font:calc(11px * var(--interface-font-ratio, 1)) var(--interface-font, sans-serif); cursor:pointer; }
  .density-range { margin-top:2px; }.density-labels { display:grid; grid-template-columns:repeat(3,1fr); gap:8px; }.density-labels button { padding:0; color:var(--muted); text-transform:capitalize; font-size:calc(10.5px * var(--interface-font-ratio, 1)); }.density-labels button:first-child { text-align:left; }.density-labels button:last-child { text-align:right; }.density-labels button.chosen { color:var(--accent-ink); font-weight:600; }
  .terminal-theme-picker { display:grid; gap:6px; color:var(--muted); font-size:calc(11px * var(--interface-font-ratio, 1)); }.terminal-theme-picker select { width:100%; padding:8px 9px; border:1px solid var(--line); border-radius:6px; color:var(--ink); background:var(--paper); font:calc(12px * var(--interface-font-ratio, 1)) var(--interface-font,sans-serif); }
  .terminal-palette { display:grid; grid-template-columns:repeat(8,1fr); height:24px; overflow:hidden; border:1px solid var(--line); border-radius:6px; background:var(--terminal-background); }.terminal-palette span { min-width:0; background:var(--terminal-swatch); }
  .remote-control-host { min-width:0; }
  .board-guidance-field { display:grid; gap:7px; color:var(--muted); font-size:calc(11px * var(--interface-font-ratio,1)); }
  .board-guidance-field > strong { color:var(--ink); font-size:calc(12px * var(--interface-font-ratio,1)); font-weight:600; }
  .board-guidance-field textarea { display:block; width:100%; min-height:142px; box-sizing:border-box; padding:10px 12px; resize:vertical; border:1px solid var(--line); border-radius:7px; outline:none; color:var(--ink); background:var(--paper); font:calc(12px * var(--interface-font-ratio,1)) var(--interface-font,sans-serif); line-height:1.55; transition:border-color .15s ease,box-shadow .15s ease; }
  .board-guidance-field textarea:focus-visible { border-color:var(--accent); box-shadow:0 0 0 2px color-mix(in srgb,var(--accent) 16%,transparent); }
  .board-guidance-field small { color:var(--muted); font-size:calc(10.5px * var(--interface-font-ratio,1)); line-height:1.45; }
  .profile-name { display:grid; gap:6px; color:var(--muted); font-size:calc(11px * var(--interface-font-ratio, 1)); }.profile-name input { width:100%; max-width:420px; padding:8px 9px; border:1px solid var(--line); border-radius:6px; outline:none; color:var(--ink); background:var(--paper); font:calc(12px * var(--interface-font-ratio, 1)) var(--interface-font, sans-serif); }.profile-name input:focus { border-color:var(--accent); box-shadow:0 0 0 2px color-mix(in srgb, var(--accent) 16%, transparent); }
  .switch-row { display:flex; align-items:center; justify-content:space-between; gap:20px; padding:5px 0; }.switch-row span { display:grid; gap:3px; }.switch-row strong,.range-setting { font-size:calc(12px * var(--interface-font-ratio, 1)); }.switch-row small { color:var(--muted); font-size:calc(11px * var(--interface-font-ratio, 1)); line-height:1.45; }.switch-row input { appearance:none; -webkit-appearance:none; position:relative; flex:none; width:32px; height:18px; margin:0; border:1px solid var(--line); border-radius:999px; background:var(--soft); cursor:pointer; transition:.15s ease; }.switch-row input::after { position:absolute; top:2px; left:2px; width:12px; height:12px; border-radius:50%; background:var(--muted); content:""; transition:.15s ease; }.switch-row input:checked { border-color:var(--accent); background:var(--accent); }.switch-row input:checked::after { left:16px; background:var(--on-accent, #fff); }.switch-row input:focus-visible,.settings-nav button:focus-visible,.segmented button:focus-visible,.swatches button:focus-visible { outline:2px solid var(--accent); outline-offset:2px; }
  .range-setting { display:grid; grid-template-columns:1fr auto; gap:9px; padding-top:8px; }.range-setting input { grid-column:1 / -1; }.range-setting.disabled { opacity:.52; }.font-grid { display:grid; gap:16px; }.font-setting { display:grid; grid-template-columns:minmax(0, 1fr) 180px; gap:12px; padding-bottom:16px; border-bottom:1px solid var(--line); }.font-setting:last-child { padding-bottom:0; border-bottom:0; }.font-setting label { display:grid; gap:6px; color:var(--muted); font-size:calc(11px * var(--interface-font-ratio, 1)); }.font-setting input { width:100%; padding:8px 9px; border:1px solid var(--line); border-radius:6px; outline:none; color:var(--ink); background:var(--paper); font:calc(12px * var(--interface-font-ratio, 1)) var(--interface-font, sans-serif); }.font-setting input:focus { border-color:var(--accent); box-shadow:0 0 0 2px color-mix(in srgb, var(--accent) 16%, transparent); }.error { max-width:760px; margin:0 auto 14px; padding:9px 11px; border:1px solid color-mix(in srgb, #b84c44 40%, var(--line)); border-radius:7px; color:#b84c44; background:color-mix(in srgb, #b84c44 7%, transparent); font-size:calc(11.5px * var(--interface-font-ratio, 1)); }
  .font-setting .font-weight-row { grid-column:1 / -1; gap:8px; }
  .font-weight-row span { display:flex; justify-content:space-between; align-items:baseline; gap:12px; }
  .font-weight-row strong { color:var(--accent-ink,var(--accent)); font:600 calc(11px * var(--interface-font-ratio,1)) var(--mono,monospace); }
  .font-setting .font-weight-row input[type="range"] { width:100%; padding:0; border:0; border-radius:0; box-shadow:none; background:transparent; accent-color:var(--accent); cursor:pointer; }
  .font-setting .font-weight-row input[type="range"]:focus-visible { outline:2px solid var(--accent); outline-offset:3px; }
  .font-weight-row small { color:var(--muted); font-size:calc(10px * var(--interface-font-ratio,1)); }
  @keyframes spin { to { transform:rotate(360deg); } }
  @container (max-width:620px) { .settings-pane { grid-template-columns:150px minmax(0,1fr); }.settings-nav { padding:14px 7px; }.settings-nav button { padding:9px 7px; }.settings-content { padding:18px 14px; }.settings-header { margin-bottom:18px; }.settings-header h1 { font-size:calc(20px * var(--interface-font-ratio, 1)); }.save-state { font-size:calc(10px * var(--interface-font-ratio, 1)); }.font-setting { grid-template-columns:1fr; gap:10px; } }
  @container (max-width:620px) {
    .settings-pane { grid-template-columns:minmax(0,1fr); grid-template-rows:auto auto minmax(0,1fr); }
    .settings-nav { overflow:visible; padding:12px 14px; border-right:0; border-bottom:1px solid var(--line); }
    .category-list { display:none; }.category-picker { display:grid; }
    .settings-content { padding:18px 12px; }.setting-card { padding:14px; }
    .settings-header { flex-wrap:wrap; gap:8px; }.save-state { flex-basis:100%; white-space:normal; }
    .app-theme-selectors,.font-setting { grid-template-columns:minmax(0,1fr); }
    .theme-default-row { align-items:flex-start; flex-direction:column; }
    .segmented { flex-wrap:wrap; }.segmented button { flex:1 1 80px; }
    .range-footer { flex-wrap:wrap; }.range-footer button { order:3; flex-basis:100%; text-align:center; }
    .setting-actions { flex-direction:column; }.setting-actions button { width:100%; }
  }
  .speech-choice { display:flex; align-items:flex-start; gap:10px; padding:11px 12px; border:1px solid var(--line); border-radius:9px; cursor:pointer; }
  .speech-choice:has(input:checked) { border-color:var(--accent); background:color-mix(in srgb,var(--accent) 8%,var(--panel)); }
  .speech-choice input { flex:none; margin:2px 0 0; accent-color:var(--accent); }
  .speech-choice span { display:grid; gap:3px; }
  .speech-choice strong { font-size:calc(12px * var(--interface-font-ratio,1)); }
  .speech-choice small { color:var(--muted); font-size:calc(11px * var(--interface-font-ratio,1)); line-height:1.45; }
  @media (prefers-reduced-motion: reduce) { :global(:root:not([data-motion="on"])) .save-state :global(svg.spin) { animation:none; }:global(:root:not([data-motion="on"])) .switch-row input,:global(:root:not([data-motion="on"])) .switch-row input::after { transition:none; } }
  .category-picker { display:none; gap:6px; font-size:12px; color:var(--muted); }
  .category-trigger { display:flex; align-items:center; gap:10px; text-align:left; }
  .category-trigger strong { flex:1; }
  .phone-category-list { max-height:min(50vh,400px); overflow:auto; padding:8px 0; }
  .category-trigger { width:100%; min-width:0; padding:10px; color:var(--ink); background:var(--panel); border:1px solid var(--line); border-radius:7px; font:inherit; }
  .category-list .nav-heading { margin-top:18px; padding-bottom:6px; letter-spacing:.04em; }
  .category-list .nav-heading:first-child { margin-top:0; }
  .settings-nav button { align-items:center; min-height:44px; }
  .settings-pane :is(button,select,summary,input:not([type="checkbox"]):not([type="radio"])) { min-height:44px; }
  .settings-header > div { min-width:0; }
  .save-state { white-space:normal; flex-shrink:1; }
  .segmented button { min-width:0; overflow-wrap:anywhere; }
  .settings-pane :is(input,select,textarea) { box-sizing:border-box; max-width:100%; min-width:0; }
  .inline-heading > strong { flex:none; white-space:nowrap; }
  .inline-heading > div { min-width:0; }
  .setting-card { min-width:0; overflow-wrap:anywhere; }
  .setting-card > label:not(.switch-row):not(.speech-choice) { display:grid; gap:7px; }
  .setting-card select { width:100%; padding:8px; color:var(--ink); background:var(--paper); border:1px solid var(--line); border-radius:6px; font:inherit; }
  .switch-row { min-height:44px; }.switch-row span { min-width:0; }
  .switch-row input { width:44px; height:26px; }.switch-row input::after { top:4px; left:4px; width:16px; height:16px; }.switch-row input:checked::after { left:22px; }
  .swatches > button { width:44px; height:44px; }.colour-picker input { width:44px; height:44px; }
  .setting-actions { display:flex; flex-wrap:wrap; gap:8px; justify-content:flex-end; }
  .setting-actions button { padding:8px 12px; border:1px solid var(--line); border-radius:6px; color:var(--ink); background:var(--paper); font:inherit; }
  .setting-actions .primary { color:var(--on-accent); background:var(--accent); }
  .sr-only { position:absolute; width:1px; height:1px; padding:0; overflow:hidden; clip:rect(0,0,0,0); white-space:nowrap; }
  .settings-pane :is(button,select,input,textarea,summary):focus-visible { outline:2px solid var(--accent); outline-offset:2px; }
  @container (max-width:620px) { .category-picker { display:grid; } }
</style>
