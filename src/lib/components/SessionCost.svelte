<script lang="ts">
  import type { SessionMeter, Task, UsageOverview } from '$lib/types';

  let { task, clearedAt, read }: {
    task: Pick<Task, 'id' | 'nativeSessionId' | 'status'>;
    clearedAt: number | null;
    read: (id: string) => Promise<UsageOverview>;
  } = $props();

  let tokens = $state(false);
  let meter = $state.raw<SessionMeter | null>(null);
  const id = $derived(task.id);
  const session = $derived(task.nativeSessionId);
  const running = $derived(task.status === 'running');
  const scope = $derived({ id, session, clearedAt });
  const current = $derived(meter && meter.taskId === scope.id && meter.nativeSessionId === scope.session
    && (scope.clearedAt === null || meter.clearedAt === scope.clearedAt) ? meter : null);
  const usd = $derived(current?.usd != null && Number.isFinite(current.usd) && current.usd >= 0 ? current.usd : null);
  const total = $derived(current?.totalTokens != null && Number.isSafeInteger(current.totalTokens)
    && current.totalTokens >= 0 ? current.totalTokens : null);
  const exact = $derived(total === null ? 'Tokens unavailable' :
    total.toLocaleString('en-US') + (total === 1 ? ' token' : ' tokens'));
  const count = $derived(total !== null && total >= 1_000_000
    ? '~' + (Math.round(total / 100_000) / 10).toFixed(1) + 'm' : exact);

  // The overview in the sidebar is shared by all panes. Keep the task-specific
  // result local and discard late replies after navigation or a context reset.
  $effect(() => {
    const taskId = scope.id;
    const active = running;

    let stopped = false;
    let pending = false;
    let timer: number | undefined;
    async function refresh() {
      if (pending || document.hidden) return;
      pending = true;
      window.clearTimeout(timer);
      try {
        const result = await read(taskId);
        if (!stopped) meter = result.sessionCost ?? null;
      } catch {
        if (!stopped) meter = null;
      } finally {
        pending = false;
        if (!stopped && active) timer = window.setTimeout(refresh, 15000);
      }
    }
    timer = window.setTimeout(refresh, 200);
    document.addEventListener('visibilitychange', refresh);
    return () => {
      stopped = true;
      window.clearTimeout(timer);
      document.removeEventListener('visibilitychange', refresh);
    };
  });

  function price(usd: number) {
    if (usd === 0 || usd >= 0.01) return '~$' + usd.toFixed(2);
    return '~$' + (usd < 0.000001 ? usd.toExponential(1) : usd.toFixed(6).replace(/0+$/, ''));
  }
</script>

{#if current && usd !== null}
  {@const label = tokens ? count : price(usd)}
  {@const hint = tokens ? exact + ' since the last clear. Show price' : current.source + ' since the last clear. Show tokens'}
  <button type="button" class="session-cost" title={hint} aria-label={label + '. ' + hint}
    onclick={() => tokens = !tokens}>{label}</button>
{:else if total !== null}
  {@const hint = exact + ' since the last clear. Price unavailable.'}
  <span class="session-cost" title={hint}>{count}</span>
{/if}

<style>
  .session-cost {
    flex:none; padding:3px 7px; min-height:26px; border:1px solid var(--line); border-radius:7px;
    background:var(--soft); color:var(--ink); font:500 calc(11px * var(--interface-font-ratio,1)) var(--mono);
    font-variant-numeric:tabular-nums; display:inline-flex; align-items:center;
  }
  button.session-cost { cursor:pointer; }
  button.session-cost:hover, button.session-cost:focus-visible { border-color:var(--accent); }
  @media (pointer:coarse) { .session-cost { min-height:44px; min-width:44px; } }
</style>
