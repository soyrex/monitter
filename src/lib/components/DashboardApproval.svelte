<script lang="ts">
  import { onMount } from 'svelte';
  import ApprovalRequestCard from './ApprovalRequestCard.svelte';
  import type { ApprovalRequest, ApprovalDecision } from '$lib/types';

  let { request, title, online, resolving, error, dismiss, onresolve, oninput }: {
    request: ApprovalRequest;
    title: string;
    online: boolean;
    resolving: boolean;
    error: string;
    dismiss: () => void;
    onresolve: (request: ApprovalRequest, decision: ApprovalDecision) => void;
    oninput: (request: ApprovalRequest, response: unknown) => void;
  } = $props();

  let dialog: HTMLDialogElement;
  onMount(() => {
    dialog.showModal();
    return () => dialog.close();
  });
</script>

<dialog bind:this={dialog} aria-labelledby="review-task" oncancel={event => {
  event.preventDefault();
  if (!resolving) dismiss();
}}>
  <div class="bar">
    <strong id="review-task">{title}</strong>
    <button disabled={resolving} onclick={dismiss}>Close</button>
  </div>
  <div class="body">
    {#if !request.input && request.sessionScope === 'file_changes'}
      <p>Session approval allows every file edit in this chat until the harness stops.</p>
    {/if}
    {#if !request.input && request.rememberable}
      <p>Always allow saves this exact action for this agent, host and folder.</p>
    {/if}
    <ApprovalRequestCard {request} disabled={!online} {resolving} {onresolve} {oninput}/>
    {#if !online}<p role="status">Offline. Reconnect to respond.</p>
    {:else if error}<p role="alert">{error}</p>{/if}
  </div>
</dialog>

<style>
  dialog {
    --panel:var(--tile); --line:var(--edge); --ink:var(--fg); --muted:var(--dim);
    --accent:var(--highlight); --accent-ink:var(--fg); --mono:ui-monospace,monospace;
    --interface-font-ratio:calc(1.15 * var(--desktop-scale,1));
    width:min(620px, calc(100% - 24px)); max-width:none;
    max-height:calc(100vh - 32px);
    max-height:calc(100dvh - 32px - env(safe-area-inset-top) - env(safe-area-inset-bottom));
    margin:auto; padding:0; border:1px solid var(--edge); border-radius:16px;
    background:var(--bg); color:var(--fg); font:inherit; overflow-wrap:anywhere;
    overscroll-behavior:contain; box-shadow:0 12px 48px #0005;
  }
  dialog::backdrop { background:#0008 }
  .bar { position:sticky; top:0; background:var(--bg); display:flex; align-items:center;
    justify-content:space-between; gap:12px; padding:8px 14px; border-bottom:1px solid var(--edge) }
  strong { overflow:hidden; text-overflow:ellipsis; white-space:nowrap }
  button { min-height:44px; padding:0 12px; border:1px solid var(--edge); border-radius:8px;
    background:var(--tile); color:inherit; font:inherit; cursor:pointer }
  .body { padding:14px }
  .body :global(.approval-request) { margin:0 }
  .body :global(.approval-metadata div) { flex-wrap:wrap }
  .body :global(.approve), .body :global(button[type=submit]) { background:var(--fg);color:var(--bg) }
  .body :global(.deny) { background:var(--bg);color:var(--warn) }
  p { color:var(--dim); font-size:14px }
  p[role] { color:var(--warn) }
  @media(max-width:520px) {
    .body { padding:8px }
    .body :global(button) { width:100%; min-height:44px; justify-content:center }
  }
</style>
