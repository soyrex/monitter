// A slow receiver must slow its sender down, not be disconnected. Run: npm run test:relay
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { connect, createServer } from 'node:net';
import WebSocket from 'ws';

const STALL_MS = 3_000;
const PONG_DEADLINE_MS = 10_000; // desktop and phone clients both use this
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
const until = async (predicate, ms, what) => {
  const end = Date.now() + ms;
  while (!predicate()) { if (Date.now() > end) assert.fail(`timed out: ${what}`); await sleep(5); }
};

const relay = spawn(process.execPath, ['scripts/relay-server.mjs'], {
  env: { ...process.env, MONITTER_RELAY_PORT: '0', MONITTER_RELAY_STALL_MS: String(STALL_MS) },
  stdio: ['ignore', 'pipe', 'inherit'],
});
process.on('exit', () => relay.kill());
const port = await new Promise(resolve => relay.stdout.on('data', data => resolve(Number(/:(\d+)\s*$/.exec(data)[1]))));

// A link that carries relay-to-client bytes at a fixed rate.
const slowLink = async mbit => {
  const server = createServer(client => {
    const upstream = connect(port, '127.0.0.1');
    client.pipe(upstream);
    upstream.on('data', chunk => {
      upstream.pause();
      client.write(chunk, () => setTimeout(() => upstream.resume(), chunk.length * 8 / (mbit * 1000)));
    });
    for (const [a, b] of [[client, upstream], [upstream, client]]) a.on('error', () => b.destroy()).on('close', () => b.destroy());
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  return server;
};

const open = [];
const join = async (room, role, via = port) => {
  const socket = new WebSocket(`ws://127.0.0.1:${via}`);
  Object.assign(socket, { seqs: [], types: [], pongAt: [], code: undefined });
  socket.on('message', data => {
    const message = JSON.parse(data);
    socket.types.push(message.type);
    if (message.type === 'secure') socket.seqs.push(message.seq);
    if (message.type === 'pong') socket.pongAt.push(Date.now());
  });
  socket.on('close', code => { socket.code = code; });
  socket.on('error', () => {});
  open.push(socket);
  await new Promise(resolve => socket.once('open', resolve));
  socket.send(JSON.stringify({ type: 'join', room, role, capabilities: ['relay-heartbeat-v1'] }));
  await until(() => socket.types.includes('joined') || socket.code, 5_000, 'join');
  return socket;
};
const pair = async (via) => {
  const room = randomBytes(24).toString('base64url');
  const desktop = await join(room, 'desktop');
  const phone = await join(room, 'mobile', via);
  await until(() => desktop.types.includes('peer') && phone.types.includes('peer'), 5_000, 'peer');
  return { room, desktop, phone };
};
const flood = (socket, count, bytes = 933_000, from = 0) => {
  const ciphertext = 'A'.repeat(bytes);
  for (let seq = from; seq < from + count; seq++) socket.send(JSON.stringify({ type: 'secure', seq, ciphertext }));
};
const inOrder = count => Array.from({ length: count }, (_, i) => i);
const ping = async (socket, ms = 5_000) => {
  const seen = socket.pongAt.length;
  socket.send('{"type":"ping"}');
  await until(() => socket.pongAt.length > seen, ms, 'pong');
};
const rssMb = () => process.platform === 'linux' ? Number(/VmRSS:\s+(\d+)/.exec(readFileSync(`/proc/${relay.pid}/status`, 'utf8'))[1]) / 1024 : 0;
const test = async (name, body) => {
  const started = Date.now();
  try { await body(); } finally { for (const socket of open.splice(0)) socket.terminate(); await sleep(100); }
  console.log(`ok - ${name} (${((Date.now() - started) / 1000).toFixed(1)} s)`);
};

await test('the sender is held, not the receiver; everything arrives in order', async () => {
  const { desktop, phone } = await pair();
  phone.pause();
  flood(desktop, 40);
  await sleep(500);
  assert.ok(desktop.bufferedAmount > 10e6, 'relay stopped reading the sender');
  flood(phone, 1, 100);
  await until(() => desktop.seqs.length === 1, 2_000, 'the slow receiver is still read');
  phone.resume();
  await until(() => phone.seqs.length === 40, 10_000, 'all frames');
  assert.deepEqual(phone.seqs, inOrder(40));
  assert.equal(phone.code, undefined);
  await ping(desktop);
});

await test('memory stays bounded and a receiver with no progress is closed', async () => {
  const { desktop, phone } = await pair();
  phone.pause();
  const before = rssMb();
  const started = Date.now();
  flood(desktop, 2_000, 1_000);
  flood(desktop, 100, 2_000_000, 2_000);
  let peak = before;
  while (!desktop.types.includes('peer_left')) {
    peak = Math.max(peak, rssMb());
    assert.ok(Date.now() - started < STALL_MS + 3_000, 'stalled receiver not closed');
    await sleep(20);
  }
  assert.ok(Date.now() - started >= STALL_MS - 200, 'closed before the stall timeout (queue limit hit)');
  assert.ok(peak - before < 100, `relay grew ${(peak - before).toFixed(0)} MB with 200 MB offered`);
  await ping(desktop);
});

await test('a slow receiver that keeps draining outlives the stall timeout', async () => {
  // One 2 MB frame takes longer at 5 Mbit than the stall timeout, so progress must be seen within a frame.
  const link = await slowLink(5);
  const { desktop, phone } = await pair(link.address().port);
  const started = Date.now();
  flood(desktop, 5, 2_096_000);
  await until(() => phone.seqs.length === 5 || phone.code, 40_000, 'all frames');
  assert.equal(phone.code, undefined);
  assert.ok(Date.now() - started > 2 * STALL_MS);
  link.close();
});

await test('the receiver disconnects while its sender is held', async () => {
  const { room, desktop, phone } = await pair();
  phone.pause();
  flood(desktop, 40);
  await sleep(500);
  phone.terminate();
  await until(() => desktop.types.includes('peer_left'), 2_000, 'peer_left');
  await until(() => desktop.bufferedAmount === 0, 2_000, 'sender read again');
  await ping(desktop);
  const next = await join(room, 'mobile');
  flood(desktop, 3);
  await until(() => next.seqs.length === 3, 2_000, 'new receiver');
});

await test('a held sender disconnects and another takes its place', async () => {
  const link = await slowLink(100);
  const { room, desktop, phone } = await pair(link.address().port);
  flood(desktop, 40);
  await sleep(300);
  assert.ok(desktop.bufferedAmount > 0, 'sender held');
  desktop.terminate();
  await until(() => phone.types.includes('peer_left'), 20_000, 'peer_left');
  const next = await join(room, 'desktop');
  const seen = phone.seqs.length;
  flood(next, 10, 933_000, 100);
  await until(() => phone.seqs.length === seen + 10, 10_000, 'new sender');
  assert.deepEqual(phone.seqs.slice(seen), inOrder(10).map(i => i + 100));
  assert.equal(phone.code, undefined);
  await ping(next);
  // A room has one sender and one receiver per direction; a second sender is refused.
  const third = await join(room, 'desktop');
  await until(() => third.code === 1008, 2_000, 'refused');
  link.close();
});

await test('both directions held at once', async () => {
  const { desktop, phone } = await pair();
  desktop.pause(); phone.pause();
  flood(desktop, 20); flood(phone, 20);
  await sleep(500);
  desktop.resume(); phone.resume();
  await until(() => desktop.seqs.length === 20 && phone.seqs.length === 20, 10_000, 'both directions');
});

await test('other rooms are unaffected', async () => {
  const stalled = await pair();
  stalled.phone.pause();
  flood(stalled.desktop, 40);
  await sleep(300);
  const other = await pair();
  flood(other.desktop, 20);
  await until(() => other.phone.seqs.length === 20, 2_000, 'other room');
  await ping(other.desktop, 1_000);
});

// Worst case: maximum-size frames, and the desktop pings behind everything it has queued.
const mbit = 5, megabytes = Number(process.env.RELAY_TEST_SNAPSHOT_MB || 17);
await test(`heartbeats survive ${megabytes} MB at ${mbit} Mbit`, async () => {
  const link = await slowLink(mbit);
  const { desktop, phone } = await pair(link.address().port);
  const frames = Math.ceil(megabytes / 2), started = Date.now();
  flood(desktop, frames, 2_096_000);
  // The clients' heartbeat: ping 15 s after the last pong, give up 10 s after an unanswered ping.
  const missed = [];
  // The desktop restarts that 15 s on every pong; the phone only on the one it is waiting for.
  const beats = [desktop, phone].map(socket => {
    let next, deadline, waiting = false;
    const beat = () => { waiting = true; deadline = setTimeout(() => missed.push(socket), PONG_DEADLINE_MS); socket.send('{"type":"ping"}'); };
    socket.on('message', data => {
      if (String(data) !== '{"type":"pong"}' || (socket === phone && !waiting)) return;
      waiting = false; clearTimeout(deadline); clearTimeout(next); next = setTimeout(beat, 15_000);
    });
    beat();
    return () => { clearTimeout(next); clearTimeout(deadline); };
  });
  // Longest time the kernel accepted no bytes from the desktop (its write timeout is also 10 s).
  const unsent = () => desktop._socket._handle.writeQueueSize;
  let held = 0, queued = unsent(), movedAt = Date.now();
  const watch = setInterval(() => {
    if (unsent() !== queued) { queued = unsent(); movedAt = Date.now(); }
    else if (queued) held = Math.max(held, Date.now() - movedAt);
  }, 20);
  await until(() => phone.seqs.length === frames || phone.code || desktop.code, megabytes * 4_000, 'transfer');
  clearInterval(watch);
  assert.deepEqual([desktop.code, phone.code], [undefined, undefined]);
  beats.forEach(stop => stop());
  console.log(`  transfer ${((Date.now() - started) / 1000).toFixed(1)} s; longest write stall ${(held / 1000).toFixed(1)} s; pongs desktop ${desktop.pongAt.length}, phone ${phone.pongAt.length}`);
  assert.equal(missed.length, 0, 'a client would have given up on the relay');
  assert.ok(held < PONG_DEADLINE_MS);
  link.close();
});

relay.kill();
