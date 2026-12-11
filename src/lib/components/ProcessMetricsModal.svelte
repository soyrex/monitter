<script lang="ts">
  import Pause from '@lucide/svelte/icons/pause';
  import Play from '@lucide/svelte/icons/play';
  import Search from '@lucide/svelte/icons/search';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import Monitor from '@lucide/svelte/icons/monitor';
  import Bot from '@lucide/svelte/icons/bot';
  import Modal from './Modal.svelte';
  import { report, type Row, type Group } from '$lib/process-metrics';
  import type { ProcessMetricsSample } from '$lib/types';

  let { open = false, samples = [], error = '', onclose }: {
    open?: boolean;
    samples?: ProcessMetricsSample[];
    error?: string;
    onclose: () => void;
  } = $props();

  let frozen = $state.raw<ProcessMetricsSample[] | null>(null);
  let expanded = $state<Record<string, boolean>>({});
  let search = $state('');
  let grouped = $state(true);
  let order = $state<'cpu' | 'memory'>('cpu');
  let descending = $state(true);
  const data = $derived(open ? report(frozen ?? samples) : null);
  const query = $derived(search.trim().toLowerCase());
  const flat = $derived(!grouped || !!query);
  const scale = $derived(data?.latest.logicalCpuCount);
  const stamp = new Intl.DateTimeFormat(undefined, { hour: '2-digit', minute: '2-digit', second: '2-digit' });

  function close() {
    frozen = null;
    search = '';
    expanded = {};
    onclose();
  }
  function sort(by: typeof order) {
    descending = order !== by || !descending;
    order = by;
  }
  function compare(a: number | null, b: number | null) {
    if (a === null || b === null) return Number(a === null) - Number(b === null);
    return descending ? b - a : a - b;
  }
  const sorted = $derived.by(() => {
    if (!data) return [];
    const value = (row: Row) => order === 'cpu' ? row.cpu : row.process.residentMemoryBytes;
    const byValue = (a: Row, b: Row) => compare(value(a), value(b));
    const single = (row: Row) => ({ row, group: null as Group | null });
    if (flat) return data.rows.filter(({process: p, label}) =>
      [label, p.name, p.chatTitle, String(p.pid)].some(v => v?.toLowerCase().includes(query))
    ).sort(byValue).map(single);
    const groups = [...data.groups].sort((a,b) => compare(a[order], b[order]));
    if (data.main) groups.unshift(data.main);
    return groups.flatMap(group => [
      { row: group.head, group },
      ...(expanded[group.head.id] ? [...group.members].sort(byValue).map(single) : []),
    ]);
  });

  function memory(bytes: number) {
    const mib = bytes / 1048576;
    return mib >= 1024 ? (mib / 1024).toFixed(2) + ' GB' : Math.round(mib) + ' MB';
  }
  const level = (n: number) => n > 500 * 1048576 ? 'critical' : n > 250 * 1048576 ? 'warning' : 'normal';
  const percent = (n: number | null) => n === null ? '—' : n.toFixed(n >= 100 ? 0 : 1) + '%';
  function points(values: number[]) {
    const peak = Math.max(1, ...values);
    return values.map((n,i) => (300 * i / (values.length - 1)).toFixed(1) + ',' + (49 - n / peak * 45).toFixed(1)).join(' ');
  }
</script>

{#snippet graph(values: number[], name: string)}
  <svg viewBox="0 0 300 52" preserveAspectRatio="none" role="img" aria-label={name + ' over time'}>
    <path d="M0 13H300M0 26H300M0 39H300" stroke="currentColor" opacity=".14" stroke-dasharray="3 4"/>
    {#if values.length > 1}
      {@const line = points(values)}
      <polygon points={'0,52 ' + line + ' 300,52'} fill="currentColor" opacity=".13"/>
      <polyline points={line} fill="none" stroke="currentColor" stroke-width="1.7" vector-effect="non-scaling-stroke" stroke-linejoin="round"/>
    {/if}
  </svg>
{/snippet}

<Modal title="Resource usage" {open} onclose={close} globalLayer fixedBody>
  {#snippet headerActions()}
    <span class="status" class:idle={!!frozen || !!error || !data}>
      {frozen ? 'Paused' : error ? 'Offline' : data ? 'Live' : 'Waiting'}
    </span>
    <button class="pause" type="button" disabled={!data} aria-label={frozen ? 'Resume updates' : 'Pause updates'}
      onclick={() => frozen = frozen ? null : samples}>
      {#if frozen}<Play size={14}/><span>Resume</span>{:else}<Pause size={14}/><span>Pause</span>{/if}
    </button>
  {/snippet}
  <div class="resource-modal">
    {#if error && !frozen}<div class="error" role="alert">{error}</div>{/if}
    {#if data}
      {@const {latest, totalCpu, memoryHistory, cpuHistory} = data}
      <div class="charts">
        <section>
          <div class="caption">CPU <span>Peak {percent(cpuHistory.length ? Math.max(...cpuHistory) : null)}</span></div>
          <div class="reading"><strong>{percent(totalCpu)}</strong>
            <span>{scale ? (totalCpu === null ? '—' : (totalCpu * scale / 100).toFixed(2)) + ' / ' + scale + ' cores' : 'Per core'}</span>
          </div>
          {@render graph(cpuHistory, 'CPU usage')}
        </section>
        <section>
          <div class="caption">Memory <span>Peak {memory(Math.max(...memoryHistory))}</span></div>
          <div class="reading"><strong>{memory(latest.residentMemoryBytes)}</strong>
            <span>{data.rows.length} {data.rows.length === 1 ? 'process' : 'processes'}</span>
          </div>
          {@render graph(memoryHistory, 'Resident memory')}
        </section>
      </div>
      <div class="tools">
        <label><Search size={15}/><input type="search" aria-label="Filter processes" placeholder="Name or PID" bind:value={search}/></label>
        <div class="switch">
          <button type="button" aria-pressed={!flat} onclick={() => { grouped = true; search = ''; }}>Grouped</button>
          <button type="button" aria-pressed={flat} onclick={() => grouped = false}>All</button>
        </div>
      </div>
      <section class="process-list" aria-label="Live process breakdown">
        <div class="columns">
          <span>Process</span><span class="pid">PID</span>
          {#each ['cpu', 'memory'] as field}
            <button type="button" class:active={order === field} onclick={() => sort(field === 'cpu' ? 'cpu' : 'memory')}
              aria-label={'Sort by ' + field + (order === field ? (descending ? ', descending' : ', ascending') : '')}>
              {field === 'cpu' ? 'CPU' : 'Memory'}{order === field ? (descending ? ' ↓' : ' ↑') : ''}
            </button>
          {/each}
          <span class="recent">Recent CPU</span>
        </div>
        <div class="process-scroll">
          {#each sorted as {row, group} (row.id)}
            {@const p = row.process}
            {@const isOpen = expanded[row.id] === true}
            {@const bytes = group && !isOpen ? group.memory : p.residentMemoryBytes}
            {@const command = p.commandLine || p.name}
            <button type="button" class="process-row" class:process-group-row={!!group} class:process-child-row={!group}
              aria-expanded={isOpen} onclick={() => expanded[row.id] = !isOpen}>
              <span class="identity">
                <span class="arrow" class:turned={isOpen}><ChevronRight size={14}/></span>
                {#if group}<span class="badge">{#if group === data.main}<Monitor size={15}/>{:else}<Bot size={15}/>{/if}</span>{/if}
                <span class="name"><b>{row.label}</b><small title={command}><span class="mobile-pid">{p.pid} · </span>{p.chatTitle || command}</small></span>
              </span>
              <span class="pid">{p.pid}</span>
              <span>{percent(group && !isOpen ? group.cpu : row.cpu)}</span>
              <span class="memory-value" data-memory-level={level(bytes)}>{memory(bytes)}</span>
              <span class="recent">{@render graph(group === data.main && !isOpen ? cpuHistory : row.history, 'Process CPU')}</span>
            </button>
            {#if isOpen}<div class="detail">PID {p.pid} · {command}</div>{/if}
          {:else}
            <p>{query ? 'No matching processes' : 'No process details available'}</p>
          {/each}
        </div>
      </section>
      <footer>
        <span>{data.seconds ? 'Last ' + data.seconds + 's · ' : ''}100% = {scale ? 'all ' + scale + ' host CPUs' : 'one core'}</span>
        <span>{frozen ? 'Paused' : 'Updated'} {stamp.format(latest.sampledAt)}</span>
      </footer>
    {:else if !error}
      <p>Waiting for the first sample…</p>
    {/if}
  </div>
</Modal>

<style>
  .resource-modal {
    --pad:20px;
    --cpu:light-dark(#087c92,#56cce1);
    --memory:light-dark(#19824f,#68d69c);
    --columns:minmax(0,1fr) 64px 78px 100px 104px;
    display:flex; flex-direction:column; height:100%; min-width:0;
    color:var(--ink); font-size:calc(13px * var(--interface-font-ratio,1)); font-variant-numeric:tabular-nums;
  }
  .resource-modal *, .pause { box-sizing:border-box; }
  button { border:0; border-radius:6px; background:transparent; color:inherit; font:inherit; cursor:pointer; padding:0; box-shadow:none; }
  button:hover { background:var(--soft); }
  .pause, .status { display:flex; align-items:center; gap:6px; font-size:12px; }
  .status { color:var(--muted); margin-right:6px; }
  .status::before { content:''; width:7px; height:7px; border-radius:50%; background:#35bb78; }
  .idle::before { background:var(--muted); }
  .pause { height:30px; padding:0 10px; border:1px solid var(--line); justify-content:center; }
  .charts { display:grid; grid-template-columns:repeat(2,minmax(0,1fr)); gap:12px; padding:16px var(--pad) 0; }
  .charts section {
    --tint:var(--cpu);
    border-radius:10px; overflow:hidden; padding-top:12px;
    background:color-mix(in srgb,var(--tint) 4%,var(--panel));
    border:1px solid color-mix(in srgb,var(--tint) 23%,var(--line));
  }
  .charts section + section { --tint:var(--memory); }
  .caption, .reading { display:flex; align-items:baseline; gap:9px; margin:0 14px; font-weight:600; }
  .caption { justify-content:space-between; color:var(--tint); }
  .reading { margin-top:4px; }
  .reading strong { font-size:1.9em; letter-spacing:-.035em; }
  .reading span, .caption span { font-size:.88em; color:var(--muted); font-weight:400; }
  svg { display:block; height:52px; width:100%; color:var(--tint,var(--cpu)); }
  .tools, label, .switch { display:flex; align-items:center; gap:8px; }
  .tools { justify-content:space-between; padding:12px var(--pad); }
  label { padding:0 10px; min-width:0; border:1px solid var(--line); border-radius:7px; color:var(--muted); height:34px; }
  label :global(svg) { flex:none; }
  label:focus-within { border-color:var(--accent); }
  input { min-width:0; width:100%; height:100%; border:none; padding:0; color:var(--ink); background:transparent; font:inherit; outline:none; }
  .switch { padding:3px; border-radius:8px; background:var(--soft); gap:2px; color:var(--muted); font-size:.93em; }
  .switch button { padding:0 12px; height:28px; }
  .switch button[aria-pressed=true] { color:var(--ink); background:var(--panel); box-shadow:0 1px 3px #0002; }
  .process-list { display:flex; flex:1; min-height:0; flex-direction:column; }
  .process-scroll { overflow:auto; overscroll-behavior:contain; min-height:0; }
  .columns, .process-row {
    display:grid; grid-template-columns:var(--columns); width:100%; align-items:center;
    padding:0 var(--pad); gap:8px; text-align:right; border-bottom:1px solid var(--line); border-radius:0;
  }
  .columns { color:var(--muted); border-top:1px solid var(--line); font-size:.91em; font-weight:500; }
  .columns button { height:32px; text-align:right; }
  .columns .active { color:var(--ink); font-weight:600; }
  .columns span:first-child, .identity { text-align:left; }
  .process-row { min-height:52px; font-family:var(--mono); }
  .identity { font-family:var(--font-sans,system-ui); display:flex; gap:7px; align-items:center; min-width:0; }
  .arrow, .badge { display:grid; place-items:center; color:var(--muted); }
  .turned { transform:rotate(90deg); }
  .badge { width:27px; height:27px; flex:none; border-radius:7px; color:var(--ink); background:var(--soft); }
  .name { min-width:0; }
  .name b, .name small { display:block; overflow:hidden; white-space:nowrap; text-overflow:ellipsis; }
  .name b { font-weight:550; }
  .pid, .name small, .detail, footer, p { color:var(--muted); font-size:.88em; }
  .name small { margin-top:2px; }
  .detail { overflow-wrap:anywhere; padding:8px var(--pad); font-family:var(--mono); background:var(--soft); user-select:text; }
  .mobile-pid { display:none; }
  .recent svg { height:23px; width:88px; margin-left:auto; }
  .memory-value[data-memory-level=warning] { color:light-dark(#a95a0d,#ffb15c); }
  .memory-value[data-memory-level=critical] { color:light-dark(var(--danger),#ff727b); }
  footer { margin-top:auto; display:flex; justify-content:space-between; gap:4px; flex-wrap:wrap; padding:11px var(--pad); border-top:1px solid var(--line); }
  .error { color:var(--danger); padding:8px var(--pad); overflow:auto; max-height:15%; overflow-wrap:anywhere; }
  p { text-align:center; margin:24px auto; }
  @media (pointer:coarse), (max-width:600px) {
    .pause, .switch button, label, .columns button { min-height:44px; min-width:44px; }
    .switch { padding:0; }
    input { font-size:16px; }
  }
  @container resource (max-width:625px) {
    .resource-modal { --pad:12px; --columns:minmax(0,1fr) 62px 83px; }
    .pid, .recent, .badge { display:none; }
    .mobile-pid { display:inline; }
    .charts { gap:8px; padding-top:10px; }
    .charts section { padding-top:9px; }
    .caption, .reading { margin:0 9px; gap:1px; }
    .reading { flex-direction:column; margin-top:3px; }
    .reading strong { font-size:1.55em; }
    .caption span { font-size:.78em; }
    svg { height:39px; }
    .tools { padding-block:8px; }
    .identity { gap:3px; }
    .switch button { padding:0 9px; }
    footer { padding-block:9px; font-size:.8em; }
  }
  @container resource (max-width:425px) {
    .pause span { display:none; }
    .pause { border:0; }
    .caption span { display:none; }
    .process-row { font-size:.92em; }
    .resource-modal { --pad:9px; --columns:minmax(0,1fr) 49px 72px; }
    label { gap:4px; padding-inline:6px; }
    input::placeholder { font-size:13px; }
  }
  @container resource (max-width:275px) {
    .status { display:none; }
    .switch button { padding:0 6px; }
    .resource-modal { --columns:minmax(0,1fr) 44px 65px; font-size:12px; }
    .reading strong { font-size:1.35em; }
    .columns,.process-row { gap:3px; }
  }
  @container resource (max-height:480px) {
    .charts svg, .caption span { display:none; }
    .charts section { padding:5px 0; }
    .reading strong { font-size:1.25em; }
    .charts { padding-top:6px; }
    .tools, footer { padding-block:4px; }
    .resource-modal { overflow:auto; overscroll-behavior:contain; }
    .charts, .tools { flex:none; }
    .process-list { min-height:114px; }
  }
</style>
