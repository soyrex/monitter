import type { ProcessMetricsProcess as Process, ProcessMetricsSample as Sample } from './types';

const key = (p: Process) => p.pid + ':' + p.startedAt;
const root = (s: Sample) => s.processes.find(p => p.pid === s.rootPid);
export function sameHost(a: Sample, b: Sample) {
  return a.rootPid === b.rootPid && a.logicalCpuCount === b.logicalCpuCount
    && root(a)?.startedAt === root(b)?.startedAt;
}

// Only the host knows its capacity. A legacy host uses one CPU as the unit
// and can legitimately exceed 100%.
export function cpuPercentBetween(now: Sample, before: Sample, delta = now.cpuTimeMs - before.cpuTimeMs) {
  const elapsed = now.sampledAt - before.sampledAt;
  if (elapsed <= 0 || delta < 0 || !Number.isFinite(delta / elapsed)) return null;
  const percent = 100 * delta / elapsed;
  return now.logicalCpuCount ? Math.min(100, percent / now.logicalCpuCount) : percent;
}

const agents: [RegExp, string][] = [
  [/mona/i, 'Mona'], [/codex/i, 'Codex'], [/claude/i, 'Claude'], [/open-?code/i, 'OpenCode'],
  [/hermes/i, 'Hermes'], [/minimax|mmx/i, 'MiniMax'], [/freehand/i, 'Freehand'],
];
export type Row = {
  id: string; process: Process; label: string; cpu: number | null; history: number[];
};
export type Group = { head: Row; members: Row[]; cpu: number | null; memory: number };

export function report(samples: Sample[]) {
  const latest = samples.at(-1);
  if (!latest) return null;
  const history = new Map<string, number[]>();
  const cpuHistory: number[] = [];
  let totalCpu: number | null = null;
  const cpu = new Map<string, number>();
  let prior = new Map<string, number>();
  // Index each frame once. Matching a PID alone would splice unrelated
  // processes together after PID reuse.
  for (const [i, frame] of samples.entries()) {
    const before = samples[i - 1];
    if (before) {
      totalCpu = cpuPercentBetween(frame, before);
      if (totalCpu !== null) cpuHistory.push(totalCpu);
    }
    const next = new Map<string, number>();
    cpu.clear();
    for (const p of frame.processes) {
      const id = key(p);
      next.set(id, p.cpuTimeMs);
      const old = prior.get(id);
      if (old === undefined) continue;
      const value = cpuPercentBetween(frame, before, p.cpuTimeMs - old);
      if (value === null) continue;
      cpu.set(id, value);
      const values = history.get(id) ?? [];
      values.push(value);
      history.set(id, values);
    }
    prior = next;
  }

  const rows = latest.processes.map(process => {
    const id = key(process);
    const label = process.pid === latest.rootPid ? 'Monitter'
      : agents.find(([pattern]) => pattern.test(process.name))?.[1] ?? process.name;
    return { id, process, label, cpu: cpu.get(id) ?? null, history: history.get(id) ?? [] };
  });
  const byPid = new Map(rows.map(row => [row.process.pid, row]));
  const app = byPid.get(latest.rootPid);
  const owners = new Set(rows.filter(r => r.process.chatTitle || agents.some(([re]) => re.test(r.process.name))));
  const groups = new Map<Row, Group>();
  for (const row of rows) {
    // The highest harness owns its entire subtree. Preserve orphaned rows
    // even when a parent exited during sampling.
    let owner = app ?? row;
    let parent: Row | undefined = row;
    const visited = new Set<Row>();
    while (parent && parent !== app && !visited.has(parent)) {
      visited.add(parent);
      if (owners.has(parent)) owner = parent;
      parent = byPid.get(parent.process.parentPid);
    }
    let group = groups.get(owner);
    if (!group) {
      group = { head: owner, members: [], cpu: null, memory: 0 };
      groups.set(owner, group);
    }
    if (owner !== row) group.members.push(row);
    if (row.cpu !== null) group.cpu = (group.cpu ?? 0) + row.cpu;
    group.memory += row.process.residentMemoryBytes;
  }
  // The pinned Monitter row includes agent groups when collapsed.
  const main = app && groups.get(app);
  if (main) {
    main.cpu = totalCpu;
    main.memory = latest.residentMemoryBytes;
  }
  return { latest, totalCpu, cpuHistory, memoryHistory: samples.map(s => s.residentMemoryBytes),
    seconds: Math.round((latest.sampledAt - samples[0].sampledAt) / 1000),
    rows, main, groups: [...groups.values()].filter(g => g !== main) };
}
