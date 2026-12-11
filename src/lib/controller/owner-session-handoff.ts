import { goto } from '$app/navigation';
import type { ResumableMobileSession } from './resumable-session';

// The two routes share this single live transport only during client navigation.
// A direct visit or a full reload restores the saved pairing through the gate.
let pending: ResumableMobileSession | null = null;

export async function openOwnerWorkspace(session: ResumableMobileSession): Promise<void> {
  pending?.close();
  pending = session;
  try {
    await goto('/?monitter-owner-relay=1', { replaceState: true });
    if (pending === session) throw new Error('The workspace did not open.');
  } finally {
    if (pending === session) {
      pending = null;
      session.close();
    }
  }
}

export function takeOwnerSession(): ResumableMobileSession | null {
  const session = pending;
  pending = null;
  return session;
}
