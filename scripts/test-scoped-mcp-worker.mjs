// Exercise the normal stdio bridge against Monitter and a loopback-only Worker.
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { access, mkdtemp, rm } from 'node:fs/promises';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('..', import.meta.url));
const relayRoot = join(root, 'relay-cloudflare');
const target = resolve(root, process.env.CARGO_TARGET_DIR || '.cargo-target/gpui');
const bridge = process.env.MONITTER_MCP_FIXTURE_BIN || join(target, 'debug', 'monitter-mcp');
const wrangler = join(relayRoot, 'node_modules/.bin/wrangler');
await Promise.all([access(bridge), access(wrangler)]);

const reservation = createServer();
reservation.listen(0, '127.0.0.1');
await once(reservation, 'listening');
const { port } = reservation.address();
await new Promise(resolveClose => reservation.close(resolveClose));

const state = await mkdtemp(join(tmpdir(), 'monitter-scoped-worker-'));
const worker = spawn(wrangler, [
  'dev', '--local', '--ip', '127.0.0.1', '--port', String(port), '--persist-to', state,
], {
  cwd: relayRoot,
  env: { ...process.env, WRANGLER_SEND_METRICS: 'false' },
  stdio: ['ignore', 'ignore', 'inherit'],
});
try {
  await once(worker, 'spawn');
  const deadline = Date.now() + 30_000;
  for (;;) {
    if (worker.exitCode !== null || worker.signalCode) throw new Error('Local Worker exited during startup');
    if (Date.now() >= deadline) throw new Error('Local Worker startup timed out');
    try {
      const response = await fetch(`http://127.0.0.1:${port}/health`, { signal: AbortSignal.timeout(1000) });
      if (response.ok) break;
    } catch { /* Wrangler may still be binding its local port. */ }
    await delay(125);
  }
  const fixture = 'external_mcp_mode_c::tests::scoped_bridge_through_local_worker';
  const test = spawn(process.execPath, [
    'scripts/gpui-toolchain.mjs', 'cargo', 'test', '--manifest-path', 'src-tauri/Cargo.toml',
    '--locked', '--no-default-features', '--features', 'experimental-gpui', '--lib', fixture,
    '--', '--ignored', '--exact',
  ], {
    cwd: root,
    env: {
      ...process.env,
      MONITTER_SCOPED_TEST_RELAY_URL: `ws://127.0.0.1:${port}/relay`,
      MONITTER_MCP_FIXTURE_BIN: resolve(bridge),
    },
    stdio: ['ignore', 'pipe', 'inherit'],
  });
  let output = '';
  test.stdout.setEncoding('utf8').on('data', text => {
    output = (output + text).slice(-8192);
    process.stdout.write(text);
  });
  const [code] = await once(test, 'close');
  if (code !== 0 || !output.includes('1 passed; 0 failed')) {
    throw new Error('The scoped MCP Worker fixture did not pass');
  }
} finally {
  if (worker.pid && worker.exitCode === null && !worker.signalCode) {
    const closed = once(worker, 'close');
    worker.kill('SIGTERM');
    await closed;
  }
  await rm(state, { recursive: true, force: true });
}
