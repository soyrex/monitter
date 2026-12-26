import { deriveProviderKey, getProviderOption, knownProviderFromLaunch } from './agent-permissions';
import type { Snapshot, Task, UsageOverview, WorkPlan } from './types';
import { usageRingMap } from './usage-ring-data';

function harnessLabel(task: Task, agent: Snapshot['agents'][number]) {
  const key = task.provider === 'acp'
    ? knownProviderFromLaunch(task.acp ?? agent.acp)
      ?? (/\bgemini\b/i.test(task.model) ? 'gemini' : null)
    : deriveProviderKey(task);
  return key ? getProviderOption(key).friendlyName : 'ACP';
}

function planPreview(plan: WorkPlan | undefined) {
  if (!plan?.items.length) return null;
  const items = plan.items;
  let index = items.findIndex(item => item.status === 'in_progress');
  if (index < 0) index = items.findIndex(item => item.status === 'blocked');
  if (index < 0) index = items.findIndex(item => item.status === 'pending');
  if (index < 0) index = items.length - 1;
  return { id:plan.id, completed:items.filter(item => item.status === 'completed').length,
    items,
    position:index+1, total:items.length, closed:plan.status === 'closed' };
}

function completionSummary(text: string) {
  const summary = text.replace(/^\s*(?:#{1,6}|[-*+])\s+/gm, '')
    .replace(/\[([^\]]+)\]\([^)]+\)/g, '$1').replace(/\*\*|`/g, '')
    .replace(/\s+/g, ' ').trim();
  return summary.length > 180 ? summary.slice(0, 179).trimEnd() + '…' : summary || 'Turn completed';
}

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
    if (title && at >= (steps.get(id)?.at ?? 0)) steps.set(id, {at, title});
  }
  const plans = new Map<string, WorkPlan>();
  for (const plan of snapshot.workPlans ?? []) {
    const task = byId.get(plan.taskId);
    if (!task) continue;
    const previous = plans.get(task.id);
    if (plan.items.length && (!previous || (previous.status === plan.status
      ? plan.updatedAt > previous.updatedAt : plan.status === 'active'))) plans.set(task.id,plan);
    for (const item of plan.items) {
      if (item.status === 'completed' || item.status === 'blocked')
        milestones.push({task, title:item.title, at:item.updatedAt, failed:item.status === 'blocked'});
    }
  }
  for (const e of snapshot.events) {
    if (e.kind === 'agent_progress') step(e.taskId, e.title, e.createdAt);
  }
  const statusSince = new Map<string, number>();
  const lastUser = new Map<string, number>();
  const replies = new Map<string, Snapshot['messages'][number]>();
  for (const m of snapshot.messages) {
    if (m.role === 'assistant' && m.phase !== 'commentary' && !m.collaborationId
      && (!m.streamStatus || m.streamStatus === 'complete')
      && m.createdAt >= (replies.get(m.taskId)?.createdAt ?? 0) && m.text?.trim())
      replies.set(m.taskId, m);
    // Match the desktop working bubble independently of usage reporting times.
    if (m.role !== 'user') continue;
    statusSince.set(m.taskId, Math.max(statusSince.get(m.taskId) ?? 0, m.createdAt));
    if (!m.senderAgentId && m.createdAt > (lastUser.get(m.taskId) ?? 0))
      lastUser.set(m.taskId, m.createdAt);
  }
  for (const t of tasks) {
    if (t.status === 'completed' || t.status === 'error' || t.status === 'interrupted')
      milestones.push({task:t, title:t.status === 'completed' ? 'Turn completed' : t.status === 'error' ? 'Turn failed' : 'Turn interrupted',
        at:t.updatedAt, failed:t.status !== 'completed'});
  }
  const runs = usage?.recentRuns ?? [];
  // Keep the most recent selection, then group completed tasks into shorter rows.
  const full = [...active, ...recent.filter(t => t.status !== 'completed')];
  const cards = [...full, ...recent.filter(t => t.status === 'completed')].map(task => {
    const request = waiting.get(task.id);
    const live = task.status === 'running' || !!request;
    const history = runs.filter(r => r.taskId === task.id).sort((a,b) => b.startedAt - a.startedAt);
    const latest = history[0];
    const start = live ? (latest && !latest.final ? latest.startedAt : lastUser.get(task.id)) : undefined;
    const finished = history.filter(r => r.final);
    const duration = (r: typeof latest) => r.durationMs ?? (r.finishedAt == null ? null : Math.max(0,r.finishedAt-r.startedAt));
    const prior = finished.reduce((sum,r) => sum + (duration(r) ?? 0),0);
    const current = steps.get(task.id);
    const plan = plans.get(task.id);
    const reply = replies.get(task.id);
    const since = statusSince.get(task.id) ?? 0;
    const detail = request ? (request.input ? 'Waiting for input' : 'Waiting for approval')
      : live ? current && current.at >= since ? current.title : 'Working…'
      : task.status === 'completed' ? completionSummary(
          reply && reply.createdAt >= since ? reply.text
          : plan?.status === 'closed' && plan.updatedAt >= since && plan.summary?.trim() ? plan.summary
          : current && current.at >= since ? current.title : 'Turn completed')
      : task.status === 'error' ? 'Turn failed' : task.status === 'interrupted' ? 'Turn interrupted' : 'Last activity';
    const agent = agents.get(task.agentId)!;
    const preview = planPreview(live && plan?.status === 'closed' ? undefined : plan);
    return {task, agent, preview, harness:harnessLabel(task,agent), live, request, detail, start,
      prior: finished.length || start != null ? prior : null,
      last:latest ? duration(latest) : null,
      tokens:history.length && history.every(r => r.tokens.total != null) ? history.reduce((n,r) => n + r.tokens.total!,0) : null,
      cost:history.length && history.every(r => r.costUsd != null) ? history.reduce((n,r) => n + r.costUsd!,0) : null};
  });
  return {cards, fullCount:full.length, requests, byId, rings:usageRingMap(usage), active:active.length, waiting:waiting.size,
    milestones:milestones.sort((a,b) => b.at-a.at).slice(0,5)};
}
