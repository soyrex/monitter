<script lang="ts">
  import { getBridge } from '$lib/bridge';
  import type { Task, SessionMeter } from '$lib/types';

  let { task, online, tokens, cost, clearedAt }: {
    task: Task; online: boolean; tokens: number|null; cost: number|null; clearedAt: number|null;
  } = $props();
  const bridge = getBridge();
  const compact = new Intl.NumberFormat('en-US',{notation:'compact',maximumFractionDigits:1});
  let showTokens = $state(false);
  let meter = $state.raw<SessionMeter|null|undefined>(undefined);
  const taskId = $derived(task.id);
  const nativeSession = $derived(task.nativeSessionId);
  const running = $derived(task.status === 'running');
  $effect(() => {
    const id = taskId, session = nativeSession, clear = clearedAt;
    const active = running;
    if (!online) return;
    let stopped = false, pending = false;
    async function read() {
      if (pending || document.hidden) return;
      pending = true;
      try {
        const result = await bridge.getUsageOverview('cache-only', id);
        if (stopped) return;
        const value = result.sessionCost;
        meter = value == null ? value : value.taskId === id && value.nativeSessionId === session &&
          (clear === null || clear === value.clearedAt) ? value : null;
      } catch { /* Keep the last reading on transient connection errors. */ }
      finally { pending = false; }
    }
    void read();
    const timer = active ? window.setInterval(read,15000) : undefined;
    document.addEventListener('visibilitychange',read);
    return () => {
      stopped = true;
      window.clearInterval(timer);
      document.removeEventListener('visibilitychange',read);
    };
  });
  const usd = $derived(meter === undefined ? cost : meter?.usd);
  const total = $derived(meter === undefined ? tokens : meter?.totalTokens);
  const toggle = $derived(usd != null && total != null);
  const showingCount = $derived(usd == null || (showTokens && toggle));
  const price = $derived(usd == null ? 'Price unavailable' : usd > 0 && usd < .01 ? '<$0.01' : '$'+usd.toFixed(2));
  const hint = $derived([total == null ? 'Tokens unavailable' : total.toLocaleString('en-US')+' tokens', price,
    meter?.source ?? 'Recent runs', toggle ? showingCount ? 'Show cost' : 'Show tokens' : ''].filter(Boolean).join(' · '));
</script>

<label class="meter" class:interactive={toggle} title={hint}>
  <input type="checkbox" aria-label="Show tokens instead of cost" disabled={!toggle} bind:checked={showTokens}/>
  {showingCount?'Tokens':'Cost'}
  <strong>{showingCount ? total == null ? '—' : compact.format(total) : price}</strong>
</label>

<style>
  .meter { position:relative; z-index:2; justify-self:end; text-align:right; min-width:64px; align-content:center }
  .interactive { cursor:pointer }
  input { position:absolute; width:1px; height:1px; margin:0; opacity:0 }
  .meter:has(input:focus-visible) { outline:2px solid var(--highlight); outline-offset:2px }
  strong { display:block; font-size:14px; font-weight:500; color:var(--fg) }
  @media(pointer:coarse){.meter{min-height:44px}}
</style>
