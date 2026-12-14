import type { Snapshot, Task, UsageOverview } from './types';
import { usageRingMap } from './usage-ring-data';

export function elapsed(ms: number | null) {
  if (ms === null) return '—';
  const s = Math.max(0, Math.floor(ms / 1000));
  if (s >= 3600) return Math.floor(s / 3600) + 'h ' + Math.floor(s / 60) % 60 + 'm';
  return s >= 60 ? Math.floor(s / 60) + 'm ' + s % 60 + 's' : s + 's';
}

export function projectDashboard(snapshot: Snapshot, usage: UsageOverview | null) {
  const agents = new Map(snapshot.agents.filter(a => !a.internal).map(a => [a.id, a]));
  const tasks = snapshot.tasks.filter(t => !t.archived && !t.channelId && agents.has(t.agentId));
  const byId = new Map(tasks.map(t => [t.id, t]));
  const requests = snapshot.approvalRequests.filter(r => r.status === 'pending' && byId.has(r.taskId))
    .sort((a,b) => a.createdAt - b.createdAt);
  const waiting = new Map(requests.map(r => [r.taskId, r]));
  const active = tasks.filter(t => t.status === 'running' || waiting.has(t.id))
    .sort((a,b) => Number(waiting.has(b.id)) - Number(waiting.has(a.id)) || a.createdAt - b.createdAt);
  const recent = tasks.filter(t => !waiting.has(t.id) && t.status !== 'running')
    .sort((a,b) => b.updatedAt - a.updatedAt).slice(0, Math.max(0, 6 - active.length));
  const milestones: {task: Task; title: string; at: number; failed: boolean}[] = [];
  const steps = new Map<string, {at: number; title: string}>();
  function step(id: string, title: string, at: number) {
    if (title && at > (steps.get(id)?.at ?? 0)) steps.set(id, {at, title});
  }
  for (const plan of snapshot.workPlans ?? []) {
    const task = byId.get(plan.taskId);
    if (!task) continue;
    for (const item of plan.items) {
      if (plan.status === 'active' && item.status === 'in_progress') step(task.id, item.title, item.updatedAt);
      if (item.status === 'completed' || item.status === 'blocked')
        milestones.push({task, title:item.title, at:item.updatedAt, failed:item.status === 'blocked'});
    }
  }
  for (const e of snapshot.events) {
    if (e.kind === 'agent_progress') step(e.taskId, e.title, e.createdAt);
  }
  const lastUser = new Map<string, number>();
  for (const m of snapshot.messages) {
    if (m.role === 'user' && !m.senderAgentId && m.createdAt > (lastUser.get(m.taskId) ?? 0))
      lastUser.set(m.taskId, m.createdAt);
  }
  for (const t of tasks) {
    if (t.status === 'completed' || t.status === 'error' || t.status === 'interrupted')
      milestones.push({task:t, title:t.status === 'completed' ? 'Turn completed' : t.status === 'error' ? 'Turn failed' : 'Turn interrupted',
        at:t.updatedAt, failed:t.status !== 'completed'});
  }
  const runs = usage?.recentRuns ?? [];
  const cards = [...active, ...recent].map(task => {
    const request = waiting.get(task.id);
    const live = task.status === 'running' || !!request;
    const history = runs.filter(r => r.taskId === task.id).sort((a,b) => b.startedAt - a.startedAt);
    const latest = history[0];
    const start = live ? (latest && !latest.final ? latest.startedAt : lastUser.get(task.id)) : undefined;
    const finished = history.filter(r => r.final);
    const duration = (r: typeof latest) => r.durationMs ?? (r.finishedAt == null ? null : Math.max(0,r.finishedAt-r.startedAt));
    const prior = finished.reduce((sum,r) => sum + (duration(r) ?? 0),0);
    const current = steps.get(task.id);
    const detail = request ? (request.input ? 'Waiting for input' : 'Waiting for approval')
      : live ? current && current.at >= (start ?? 0) ? current.title : 'Working'
      : task.status === 'error' ? 'Turn failed' : task.status === 'interrupted' ? 'Turn interrupted' : 'Last activity';
    return {task, agent:agents.get(task.agentId)!, live, request, detail, start,
      prior: finished.length || start != null ? prior : null,
      last:latest ? duration(latest) : null,
      tokens:history.length && history.every(r => r.tokens.total != null) ? history.reduce((n,r) => n + r.tokens.total!,0) : null,
      cost:history.length && history.every(r => r.costUsd != null) ? history.reduce((n,r) => n + r.costUsd!,0) : null};
  });
  const groups = new Map<string, {label:string; count:number; key:string; home?:string|null}>();
  for (const task of active) {
    const home = task.provider === 'codex' ? task.codexHome ?? agents.get(task.agentId)?.codexHome : null;
    const key = JSON.stringify([task.hostId,task.provider,home]);
    const old = groups.get(key);
    if (old) old.count++;
    else groups.set(key,{label:task.provider,count:1,key,home});
  }
  const rings = Array.from(groups.values(), g => {
    const [host] = JSON.parse(g.key);
    const filtered = usage && {...usage, subscriptions:usage.subscriptions.filter(s =>
      s.hostId === host && (!g.home || s.codexHome === g.home))};
    const map = usageRingMap(filtered);
    const id = g.label === 'opencode' ? 'opencode-go' : g.label;
    const ring = Object.hasOwn(map,id) ? map[id as keyof typeof map] : undefined;
    return {label:g.label,count:g.count,ring:ring?.accounts && ring.accounts.length > 1 ? undefined : ring};
  });
  return {cards, requests, byId, rings, active:active.length, waiting:waiting.size,
    milestones:milestones.sort((a,b) => b.at-a.at).slice(0,5)};
}
