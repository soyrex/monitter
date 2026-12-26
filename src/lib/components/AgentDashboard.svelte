<script lang="ts">
  import { desktopAppearance } from '$lib/desktop-appearance';
  import LoaderCircle from '@lucide/svelte/icons/loader-circle';
  import X from '@lucide/svelte/icons/x';
  import Activity from '@lucide/svelte/icons/activity';
  import ChartPie from '@lucide/svelte/icons/chart-pie';
  import ShieldAlert from '@lucide/svelte/icons/shield-alert';
  import { SvelteSet } from 'svelte/reactivity';
  import ListChecks from '@lucide/svelte/icons/list-checks';
  import Check from '@lucide/svelte/icons/check';
  import CirclePause from '@lucide/svelte/icons/circle-pause';
  import CircleDashed from '@lucide/svelte/icons/circle-dashed';
  import CircleDot from '@lucide/svelte/icons/circle-dot';
  import Flag from '@lucide/svelte/icons/flag';
  import UsageRings from './UsageRings.svelte';
  import DashboardMeter from './DashboardMeter.svelte';
  import { contextCleared } from '$lib/context-usage-data';
  import DashboardApproval from './DashboardApproval.svelte';
  import SparkleField from './SparkleField.svelte';
  import { onMount } from 'svelte';
  import { getBridge } from '$lib/bridge';
  import { appTheme, appThemePreset, applyThemeContrast } from '$lib/app-theme';
  import { isOwnerRelayBrowser, subscribeOwnerRelayConnection } from '$lib/lan';
  import { elapsed, projectDashboard } from '$lib/dashboard';
  import { cpuPercentBetween, sameHost } from '$lib/process-metrics';
  import type { ApprovalRequest, JsonValue, Snapshot, Task, UsageOverview, ProcessMetricsSample } from '$lib/types';

  let { workspace, onopen, onclose }: {
    workspace?: { snapshot: Snapshot; usage: UsageOverview | null; connected: boolean; resolve: (request: ApprovalRequest, action: () => Promise<Snapshot>) => Promise<void> };
    onopen: (task: Task) => void; onclose: () => void;
  } = $props();

  const flippedPlans = new SvelteSet<string>();
  const returns = new Map<string, number>();
  function cancelReturn(key: string) {
    window.clearTimeout(returns.get(key));
    returns.delete(key);
  }
  function watchExit(node: HTMLElement, key: string) {
    function enter() { cancelReturn(key); }
    function leave() {
      enter();
      if (!flippedPlans.has(key)) return;
      returns.set(key, window.setTimeout(() => {
        flippedPlans.delete(key);
        returns.delete(key);
      }, 30000));
    }
    node.addEventListener('mouseenter', enter);
    node.addEventListener('mouseleave', leave);
    function reset() { enter(); flippedPlans.delete(key); }
    return {
      update(next: string) { if (next !== key) { reset(); key = next; } },
      destroy() {
        reset();
        node.removeEventListener('mouseenter', enter);
        node.removeEventListener('mouseleave', leave);
      }
    };
  }
  function centerStep(node: HTMLElement, position: number) {
    function center(index: number) {
      const row = node.children[index-1] as HTMLElement;
      if (row) node.scrollTop = row.offsetTop - (node.clientHeight-row.offsetHeight)/2;
    }
    center(position);
    return { update: center };
  }
  function togglePlan(key: string) {
    cancelReturn(key);
    if (!flippedPlans.delete(key)) flippedPlans.add(key);
  }

  const bridge = getBridge();
  let windowWidth = $state(0);
  const scale = $derived(($desktopAppearance?.scale ?? 100) / 100);
  // Only draw the outer frame when its scaled width and both gutters fit.
  const flush = $derived(!workspace && (windowWidth <= 980 || windowWidth <= 1292 * scale + 48));
  const system = matchMedia('(prefers-color-scheme: dark)');
  let dark = $state(system.matches);
  let snapshot = $state.raw<Snapshot | null>(null);
  let usage = $state.raw<UsageOverview | null>(null);
  let connected = $state(false);
  let relay = $state(!isOwnerRelayBrowser());
  let checked = $state(0);
  let now = $state(Date.now());
  let synced = $state(0);
  let cpu = $state.raw<number[]>([]);
  let ram = $state.raw<number[]>([]);
  let metricsError = $state(false);
  let previous: ProcessMetricsSample | undefined;
  const source = $derived(workspace?.snapshot ?? snapshot);
  const online = $derived(relay && (workspace ? workspace.connected : connected && now - synced < 12000));
  const view = $derived(source && projectDashboard(source, workspace ? workspace.usage : usage));
  const cardLayout = $derived.by(() => {
    const full = view?.fullCount ?? 0;
    const completed = (view?.cards.length ?? 0) - full;
    // Share any extra height from the Milestones column in the same 5:3 ratio.
    const rows = (regular: number, short: number) => [
      regular && `repeat(${regular},minmax(min-content,5fr))`,
      short && `repeat(${short},minmax(min-content,3fr))`,
    ].filter(Boolean).join(' ') || 'auto';
    return {
      paired: rows(Math.ceil(full/2), Math.ceil(completed/2)),
      single: rows(full, completed),
      lastFull: full % 2 ? full - 1 : -1,
      lastCompleted: completed % 2 ? full + completed - 1 : -1,
    };
  });
  let reviewId = $state<string | null>(null);
  let resolving = $state(false);
  let reviewError = $state('');
  const review = $derived(view?.requests.find(item => item.id === reviewId));
  $effect(() => {
    if (!review) {
      reviewId = null;
      reviewError = '';
    }
  });

  async function respond(request: ApprovalRequest, action: () => Promise<Snapshot>) {
    if (!online || resolving || review?.id !== request.id || review.taskId !== request.taskId) return;
    resolving = true;
    reviewError = '';
    try {
      if (workspace) await workspace.resolve(request, action);
      else snapshot = await action();
      reviewId = null;
    } catch (error) {
      if (reviewId === request.id) reviewError = error instanceof Error ? error.message : 'Could not confirm your response. Check the request and try again.';
    } finally {
      resolving = false;
    }
  }

  const theme = $derived($desktopAppearance ? ($desktopAppearance.dark ? 'dark' : 'light') : source?.settings.theme);
  const mode = $derived(theme === 'light' || theme === 'dark' ? theme : dark ? 'dark' : 'light');
  const palette = $derived($desktopAppearance?.palette ?? applyThemeContrast(appThemePreset($appTheme[mode])[mode],mode,$appTheme.contrast));
  const clears = $derived(new Map(source?.messages.filter(contextCleared).map(m => [m.taskId,m.createdAt] as const)));
  const time = (at: number) => new Date(at).toLocaleTimeString([], {hour:'2-digit',minute:'2-digit'});
  const percent = (n: number | null | undefined) => n == null ? '—' : Math.round(n)+'%';
  const points = (v:number[],max:number) => v.map((n,i) => [1+i*198/(v.length-1), 33-32*n/max].join(',')).join(' ');

  onMount(() => {
    let disposed = false, reading = false, sampling = false, loadingUsage = false;
    let lastSample = 0, lastUsage = 0;
    const visible = () => !disposed && !document.hidden && relay;
    async function refresh() {
      if (!visible() || workspace || resolving || reading) return;
      reading = true;
      try {
        const next = await bridge.getSnapshot();
        if (disposed || resolving || !relay) return;
        snapshot = next;
        connected = true;
        synced = Date.now();
      } catch { connected = false; }
      finally { reading = false; checked = Date.now(); }
    }
    async function sample() {
      if (!visible() || sampling || !(workspace?.connected ?? connected)) return;
      sampling = true;
      lastSample = Date.now();
      try {
        const next = await bridge.getProcessMetrics();
        if (disposed) return;
        if (previous && (!sameHost(next,previous) || next.sampledAt-previous.sampledAt > 15000)) {
          previous = undefined; cpu = []; ram = [];
        }
        const load = previous ? cpuPercentBetween(next,previous) : null;
        if (load != null) cpu = [...cpu,load].slice(-30);
        ram = [...ram,next.residentMemoryBytes / 1048576].slice(-30);
        previous = next;
        metricsError = false;
      } catch { metricsError = true; }
      finally { sampling = false; }
    }
    async function quotas() {
      if (!visible() || workspace || loadingUsage || !connected) return;
      loadingUsage = true;
      lastUsage = Date.now();
      try { usage = await bridge.getUsageOverview('cache-only'); }
      catch { usage = null; }
      finally { loadingUsage = false; }
    }
    function tick() {
      if (!visible()) return;
      now = Date.now();
      if (workspace?.connected) synced = now;
      if (!workspace && now-checked >= (connected ? 1800 : 4500)) void refresh();
      if (now-lastSample >= (isOwnerRelayBrowser() ? 5000 : 2000)) void sample();
      if (now-lastUsage >= 15000) void quotas();
    }
    const resume = () => { checked = lastSample = lastUsage = 0; tick(); };
    const stop = isOwnerRelayBrowser() ? subscribeOwnerRelayConnection(ok => {
      relay = ok;
      if (ok) resume(); else connected = false;
    }) : undefined;
    const appearance = () => dark = system.matches;
    system.addEventListener('change',appearance);
    document.addEventListener('visibilitychange',resume);
    const timer = setInterval(tick,1000);
    tick();
    return () => {
      disposed = true; clearInterval(timer); stop?.();
      document.removeEventListener('visibilitychange',resume);
      system.removeEventListener('change',appearance);
    };
  });
</script>

{#snippet workingAnimation()}
  <SparkleField active contained pane
    animation={source?.settings.activityAnimation ?? 'sparkles'}
    extent={source?.settings.activityAnimationExtent ?? 20} />
{/snippet}

<svelte:head><title>Agent dashboard · Monitter</title></svelte:head>
<svelte:window bind:innerWidth={windowWidth}/>
<div class="receiver" class:flush data-monitter-startup-ready={source ? true : undefined}
  style:--bg={palette.paper} style:--tile={palette.panel} style:--edge={palette.line}
  style:--fg={palette.ink} style:--dim={palette.muted} style:--base={palette.sidebar}
  style:--dashboard-radius={($desktopAppearance?.controlRadius ?? 8)+'px'}
  style:--highlight={$desktopAppearance?.palette.accent ?? $appTheme.accent ?? palette.accent}
  style:--ok={mode==='dark'?'#75d9a6':'#167044'} style:--warn={mode==='dark'?'#ffb341':'#945400'}>
  <section style:--desktop-scale={scale} style:font-weight={source?.settings.interfaceFontWeight ?? 400} style:font-family={source?.settings.interfaceFont ? JSON.stringify(source.settings.interfaceFont)+',system-ui,sans-serif' : undefined} class="frame" aria-label="Agent dashboard">
    {#snippet agentsHeader()}
      {@const status = online ? 'Connected' : source ? 'Offline · last known' : checked ? 'Reconnecting…' : 'Connecting…'}
      <header>
        <h1><button onclick={onclose} aria-label="Workspace" title="Workspace"><img src="/monitter-mark.png" width="20" height="20" alt=""/></button>Agents</h1>
        <div class="summary">
          {#if view}<small>{view.active-view.waiting} running · {view.waiting} waiting</small>{/if}
          <span class="sync" class:offline={!online} role="status" title={status} aria-label={status}></span>
        </div>
      </header>
    {/snippet}
    {#if view}
      {#if review}
        {#key review.id}
          <DashboardApproval request={review} title={view.byId.get(review.taskId)!.title}
            {online} {resolving} error={reviewError} dismiss={()=>reviewId=null}
            onresolve={(request,decision)=>respond(request,()=>bridge.resolveApproval(request.id,decision))}
            oninput={(request,response)=>respond(request,()=>bridge.resolveInput(request.id,response as JsonValue))}/>
        {/key}
      {/if}
      <div class="columns">
        <div class="stack">
          {@render agentsHeader()}
          {#if view.requests.length}
            <section class="tile attention">
              <h2><ShieldAlert size={17}/>Needs you · {view.requests.length}</h2>
              {#each view.requests as request (request.id)}
                {@const task = view.byId.get(request.taskId)!}
                <button class="request" disabled={!online || resolving} onclick={()=>reviewId=request.id}>
                  <span><strong>{task.title}</strong><small>{request.input?'Input':'Approval'} · {elapsed((online?now:synced || checked)-request.createdAt)} waiting</small></span>
                  <b>Review ›</b>
                </button>
              {/each}
            </section>
          {/if}
          <div class="cards" style:--paired-rows={cardLayout.paired} style:--single-rows={cardLayout.single}>
            {#each view.cards as card,i (card.task.id)}
              {@const turn = card.live ? card.start == null ? null : Math.max(0,(online?now:synced || checked)-card.start) : card.last}
              {@const plan = card.preview}
              {@const key = JSON.stringify([card.task.id,plan?.id])}
              {@const active = online && $desktopAppearance?.motion !== false && card.live && !card.request}
              {@const outcome = !card.live && (card.task.status === 'completed' || card.task.status === 'error') ? card.task.status : null}
              {@const flipped = !!plan && flippedPlans.has(key)}
              <div class="flip" class:wide={i===cardLayout.lastFull || i===cardLayout.lastCompleted}
                class:compact={outcome==='completed'} use:watchExit={key} class:flipped class:animated={$desktopAppearance?.motion !== false} class:has-plan={!!plan}>
                <div class="tile card" inert={flipped} class:waiting={!!card.request} data-outcome={outcome}>
                  {#if outcome}
                    <div class="outcome-corner" aria-hidden="true">
                      {#if outcome === 'completed'}<Check size={18} strokeWidth={3}/>
                      {:else}<X size={18} strokeWidth={3}/>{/if}
                    </div>
                  {/if}
                  {#if active && !flipped}
                    {@render workingAnimation()}
                  {/if}
                  <span class="title"><button class="open-card" title={card.task.title} disabled={!online || resolving} onclick={()=>card.request ? reviewId=card.request.id : onopen(card.task)}>{card.task.title || 'Untitled chat'}</button>
                    <b class:running={card.live && !card.request}>
                      {#if card.live && !card.request}
                        <span class="spinner" class:online={online} aria-hidden="true"><LoaderCircle size={14} /></span>
                      {/if}
                      {card.request ? card.request.input?'Input':'Approval' : card.live?'Running':card.task.status}
                    </b>
                  </span>
                  <small>{card.agent.name} · {card.harness}</small>
                  <span class="detail" title={card.detail}>{card.detail}{!card.live && card.detail==='Last activity'?' · '+time(card.task.updatedAt):''}</span>
                  <span class="stats">
                    <span>Total<strong>{elapsed(card.prior == null ? null : card.prior+(card.live ? turn ?? 0 : 0))}</strong></span>
                    <span>{card.live?'This turn':'Last turn'}<strong>{elapsed(turn)}</strong></span>
                    {#key JSON.stringify([card.task.nativeSessionId,clears.get(card.task.id)])}
                      <DashboardMeter task={card.task} {online} tokens={card.tokens} cost={card.cost} clearedAt={clears.get(card.task.id) ?? null}/>
                    {/key}
                  </span>
                </div>
                {#if plan}
                  {@const action = flipped ? 'Show status' : 'Show work plan'}
                  <button class="flip-toggle" title={action} aria-label={action+' for '+(card.task.title || 'Untitled chat')}
                    onclick={()=>togglePlan(key)}>
                    {#if flipped}<Activity size={17}/>{:else}<ListChecks size={18}/>{/if}
                  </button>
                  <div class="tile back" inert={!flipped} class:waiting={!!card.request}>
                    {#if active && flipped}
                      {@render workingAnimation()}
                    {/if}
                    <strong title={card.task.title}>{card.task.title || 'Untitled chat'}</strong>
                    <ol class="plan" aria-label="Work plan" tabindex="0" use:centerStep={flipped ? plan.position : 0}>
                      {#each plan.items as item,i}
                        <li class:focus={i+1===plan.position} class:blocked={item.status==='blocked'}>
                          {#if item.status === 'completed'}<Check size={15}/>
                          {:else if item.status === 'blocked'}<CirclePause size={15}/>
                          {:else if item.status === 'in_progress'}<CircleDot size={15}/>
                          {:else}<CircleDashed size={15}/>{/if}
                          <span>{item.title}</span>
                        </li>
                      {/each}
                    </ol>
                    <div class="plan-progress">
                      <div class="track"><div style:width={plan.completed/plan.total*100+'%'}></div></div>
                      <small aria-label={`Step ${plan.position} of ${plan.total}, ${plan.completed} complete`}>{plan.position}/{plan.total}</small>
                    </div>
                  </div>
                {/if}
              </div>
            {:else}<small>No recent agents</small>{/each}
          </div>
        </div>
        <div class="stack">
          <section class="tile harness-usage">
            <h2><ChartPie size={17}/>Harness usage</h2>
            <UsageRings usage={view.rings} showHeader={false} iconOnly />
          </section>
          <section class="tile">
            <div class="heading"><h2><Activity size={17}/>Machine</h2><small>Monitter processes</small></div>
            {#each [cpu,ram] as values,i}
              <div class="metric">
                <span>{i?'RAM':'CPU'}</span>
                <svg viewBox="0 0 200 34" preserveAspectRatio="none" aria-hidden="true">
                  <path d="M1 33H199" stroke="var(--edge)"/>
                  {#if values.length>1 && !metricsError}
                    <polyline fill="none" stroke="var(--highlight)" stroke-width="2" vector-effect="non-scaling-stroke"
                      points={points(values,i ? Math.max(512,...values)*1.08 : Math.max(100,...values))}/>
                  {/if}
                </svg>
                <strong>{metricsError || !values.length?'—':i?(values.at(-1)!/1024).toFixed(2)+' GB':percent(values.at(-1))}</strong>
              </div>
            {/each}
          </section>
          <section class="tile milestones"><h2><Flag size={17}/>Milestones</h2>
            {#each view.milestones as item}
              <button class="event" disabled={!online} onclick={()=>onopen(item.task)}>
                <time>{time(item.at)}</time><b class:running={!item.failed}>{item.failed?'!':'✓'}</b>
                <span>{item.title}<small>{item.task.title}</small></span>
              </button>
            {:else}<small>No recent milestones</small>{/each}
          </section>
        </div>
      </div>
    {:else}
      {@render agentsHeader()}
    {/if}
  </section>
</div>
<style>
  .receiver{position:fixed;inset:0;z-index:9000;overflow:auto;overscroll-behavior:contain;display:flex;background:var(--base);color:var(--fg);font:16px/1.35 "IBM Plex Sans",system-ui,sans-serif;font-variant-numeric:tabular-nums;padding:max(16px,env(safe-area-inset-top)) max(12px,env(safe-area-inset-right)) max(16px,env(safe-area-inset-bottom)) max(12px,env(safe-area-inset-left))}
  .receiver *{box-sizing:border-box;min-width:0}
  .frame{width:min(100%,1292px);margin:auto;background:var(--bg);border:1px solid var(--edge);border-radius:var(--dashboard-radius);padding:20px 24px;box-shadow:0 0 200px color-mix(in srgb,var(--highlight) 40%,transparent)}
  header,.heading,.title,.request,.metric,.event{display:flex;align-items:center;gap:12px}
  header{flex-wrap:wrap;row-gap:2px}
  h1,h2{padding:0;margin:0;line-height:1.2;font-family:inherit;font-weight:600;letter-spacing:-.02em;color:inherit}
  h1{display:flex;align-items:center;gap:8px;font-size:20px} h2{font-size:18px}
  small,time,.stats{color:var(--dim)}
  .sync{width:9px;height:9px;border-radius:50%;background:currentColor;color:var(--ok)}
  .sync.offline,.attention h2,.waiting b,.request b,.event b{color:var(--warn)}
  .receiver button{font:inherit;text-align:left;background:none;border:0;padding:0;cursor:pointer;color:inherit;border-radius:var(--dashboard-radius);white-space:normal;height:auto}
  .receiver button:disabled{cursor:default}
  .receiver button:focus-visible{outline:2px solid var(--highlight)}
  .receiver header button{display:grid;place-items:center;min-height:36px}
  .summary{display:flex;align-items:center;gap:8px;margin-left:auto}
  h2{display:flex;align-items:center;gap:7px}
  .columns{display:grid;grid-template-columns:1.55fr 1fr;gap:18px}
  .stack{display:flex;flex-direction:column;gap:14px}
  .tile,.receiver .card{padding:16px;background:var(--tile);border:1px solid var(--edge);border-radius:var(--dashboard-radius);overflow-wrap:anywhere}
  .receiver .waiting,.attention{border-color:var(--warn);border-color:color-mix(in srgb,var(--warn) 52%,var(--edge))}
  .attention{background:color-mix(in srgb,var(--warn) 7%,var(--bg))}
  .cards{display:grid;grid-template-rows:var(--paired-rows);grid-template-columns:repeat(2,minmax(0,1fr));gap:10px}
  .receiver .card{position:relative;isolation:isolate;overflow:hidden;--accent:var(--highlight);--accent-ink:var(--highlight);display:flex;flex-direction:column;align-items:stretch;gap:6px}
  .card > span:not(.title),.card > small{position:relative}
  .receiver .open-card{font-weight:600;overflow-wrap:anywhere}
  .open-card::after{content:"";position:absolute;inset:0;z-index:1}
  .card:has(.open-card:enabled:hover){border-color:var(--highlight)}
  @media(min-width:981px){
    .frame{zoom:var(--desktop-scale)}
    .milestones{flex:1 0 auto}
    .cards{flex:1 0 auto}
    .detail{margin-block:auto}
    .card .stats{margin-top:0}
  }
  .flip{display:grid;position:relative;perspective:1000px;grid-template-columns:minmax(0,1fr)}
  .flip>.tile{grid-area:1/1;backface-visibility:hidden}
  .flip.wide{grid-column:1/-1}
  .flip:not(.compact){min-height:180px}
  .flip.compact{min-height:108px}
  .receiver .compact .card,.compact .back{padding:8px 12px;gap:2px}
  .compact .open-card,.compact .card>small{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
  .compact .card>small{font-size:13px}
  .compact .detail{margin-block:auto;-webkit-line-clamp:1;font-size:14px}
  .compact .card .stats{margin-top:0;padding-top:4px;grid-template-columns:auto auto auto;justify-content:space-between}
  .compact .stats strong,.compact .stats :global(.meter strong){display:inline;margin-left:4px;font-size:13px}
  .compact .back>strong{padding-right:40px}
  .has-plan{--plan-space:34px}
  .title{padding-right:calc(var(--plan-space,0px) + var(--corner-space,0px))}
  .has-plan .title b{margin-left:auto}
  .receiver .flip-toggle{position:absolute;top:5px;right:4px;width:44px;height:44px;display:grid;place-items:center;z-index:3;color:var(--fg)}
  .back{
    position:relative;overflow:hidden;--accent:var(--highlight);--accent-ink:var(--highlight);
    display:grid;grid-template-rows:auto minmax(0,1fr) auto;gap:6px;transform:rotateY(-180deg);
    background:var(--base);
    background:color-mix(in srgb,var(--highlight) 16%,var(--tile));
    --dim:color-mix(in srgb,var(--fg) 78%,var(--tile));
  }
  .back>:global(.sparkle-field){z-index:-1}
  .back>strong{padding-right:34px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-weight:600}
  .plan-progress{display:grid;grid-template-columns:1fr auto;align-items:center;gap:10px}
  .track{height:4px;border-radius:4px;overflow:hidden;background:var(--edge)}
  .track>div{height:100%;background:var(--ok)}
  .flipped .card{transform:rotateY(180deg)}
  .flipped .back{transform:rotateY(0deg)}
  @media(prefers-reduced-motion:no-preference){
    .has-plan.animated>.tile{transition:transform 360ms ease-in-out}
  }
  .heading,.title,.request{justify-content:space-between}
  .title b,.request b{font-size:13px;flex:none;text-transform:capitalize}
  .title b{color:var(--dim)}.waiting .title b{color:var(--warn)}
  .card[data-outcome="completed"]{--outcome-color:#198754}
  .card[data-outcome="error"]{--outcome-color:#d13042}
  .card[data-outcome]{--corner-space:24px}
  .card[data-outcome]::before{
    content:"";position:absolute;inset:0;pointer-events:none;z-index:-1;
    background:var(--outcome-color);opacity:.05;
  }
  .outcome-corner{
    position:absolute;top:0;right:0;width:42px;height:42px;pointer-events:none;
    display:flex;justify-content:flex-end;padding:4px;color:white;background:var(--outcome-color);
    clip-path:polygon(0 0,100% 0,100% 100%);
  }
  .flip:not(.flipped) .card[data-outcome] + .flip-toggle{right:38px}
  .has-plan .card[data-outcome]{--corner-space:40px}
  .card[data-outcome="completed"] > :is(.title,small,.detail),.card[data-outcome="completed"] .stats > :global(*){opacity:.5}
  .card[data-outcome="completed"] > :is(small,.detail,.stats){pointer-events:none}
  .card[data-outcome="completed"] .stats :global(.meter){pointer-events:auto}
  .receiver b.running{color:var(--ok);display:inline-flex;align-items:center;gap:5px}
  .spinner{display:grid}
  @keyframes spin{to{transform:rotate(360deg)}}
  @media(prefers-reduced-motion:no-preference){
    .animated .spinner.online{animation:spin 1s linear infinite}
  }
  .receiver small{font-size:14px;display:block}
  .detail{display:-webkit-box;-webkit-line-clamp:2;-webkit-box-orient:vertical;overflow:hidden;font-size:15px;margin-bottom:5px}
  .plan{position:relative;contain:size;list-style:none;margin:0;padding:6px 0;overflow:auto;overscroll-behavior:contain;scrollbar-width:thin;font-size:14px;line-height:20px;mask-image:linear-gradient(transparent,#000 6px,#000 calc(100% - 6px),transparent)}
  .plan li{display:grid;grid-template-columns:15px 1fr;align-items:baseline;gap:6px;padding:2px 0;color:var(--dim)}
  .plan li :global(svg){align-self:start;margin-top:2px}
  .plan .focus{color:var(--fg);font-weight:600}
  .focus :global(svg){color:var(--highlight)}
  .plan .blocked :global(svg){color:var(--warn)}
  .stats{display:grid;grid-template-columns:1fr 1fr auto;gap:4px;padding-top:8px;margin-top:auto;border-top:1px solid var(--edge);font-size:12px}
  .stats strong{display:block;color:var(--fg);font-size:14px;font-weight:500}
  .stats{align-items:center}
  .receiver .request,.receiver .event,.metric{margin-top:11px;padding-top:11px;border-top:1px solid var(--edge);border-radius:0;width:100%}
  .event{align-items:baseline;font-size:15px}
  .event time,.event b,.metric strong,.metric span{flex:none}
  .harness-usage{container-type:inline-size;--ink:var(--fg);--muted:var(--dim);--accent:var(--highlight);--line:var(--edge);--panel:var(--tile)}
  .harness-usage :global(.usage-rings){margin-top:11px;background:transparent;border:0;border-radius:0}
  .harness-usage :global(.usage-rings.rings-only .usage-body){padding:8px 0 0}
  @container (min-width:330px){
    .harness-usage :global(.usage-rings){zoom:1.3}
  }
  .metric svg{flex:1;width:100%;height:34px}
  .metric strong{text-align:right;width:82px}
  @media(hover:hover){.receiver button:enabled:hover:not(.open-card){background:var(--base)}}
  @media(max-width:980px){
    .columns{display:flex;flex-direction:column;gap:12px}
    .stack{display:contents}
    .frame{padding:14px;box-shadow:none}
  }
  @media(max-width:620px){
    .receiver{background:var(--bg)}
    .frame{padding:0;border:0;box-shadow:none}
    .cards{grid-template-columns:1fr;grid-template-rows:var(--single-rows)}
    .receiver header small{font-size:12px}
    .receiver header button{min-height:44px}
    .tile,.receiver .card{padding:12px}
    .request{gap:8px}
  }
  .receiver.flush {
    display:block;
    padding:max(24px,env(safe-area-inset-top)) max(24px,env(safe-area-inset-right)) max(24px,env(safe-area-inset-bottom)) max(24px,env(safe-area-inset-left));
    background:var(--bg);
  }
  .flush .frame {width:100%;margin:0;padding:0;border:0;border-radius:0;box-shadow:none}
</style>
