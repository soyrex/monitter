// Run with the Rust --lib test executable as argv[2]. Nothing leaves loopback.
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { createInterface } from 'node:readline';
import { setTimeout as delay } from 'node:timers/promises';
import { strict as assert } from 'node:assert';
import { chromium } from 'playwright';
import { publisherToken } from '../sites-admin.mjs';
import { localSites } from './sites-worker.mjs';

const port = 20500 + Math.floor(Math.random() * 1000);
const url = `http://127.0.0.1:${port}/example/`;
if (!process.argv[2]) throw Error('Pass the compiled monitter_lib test binary');
const child = spawn(process.argv[2], ['--exact', 'sites::tests::sites_loopback_publisher', '--ignored', '--nocapture'], {
  env: { ...process.env, MONITTER_SITES_TEST_PORT: String(port) }, stdio: ['pipe', 'pipe', 'inherit']
});
const exited = once(child, 'exit');
const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
async function read(tag) {
  const timer = AbortSignal.timeout(20000);
  const timedOut = once(timer, 'abort').then(() => { throw Error('Publisher timeout: ' + tag); });
  while (true) {
    const line = await Promise.race([lines.next(), timedOut]);
    if (line.done) throw Error('Publisher ended before ' + tag);
    if (line.value.includes(tag)) return line.value.split(tag).pop().trim();
  }
}
async function send(command, expected = 'Published') {
  child.stdin.write(command + '\n');
  assert.equal(await read('SITES_RESULT '), expected, command);
}
let browser, worker;
try {
  const owner = await read('SITES_OWNER ');
  assert.match(owner, /^[0-9a-f]{64}$/);
  const secret = 'local-private-operator-token-test-fixture';
  child.stdin.write(publisherToken(secret, owner) + '\n');
  worker = await localSites(port, secret, { 'share.example.com': owner });
  await send('publish');
  browser = await chromium.launch({ headless: true });
  for (const width of [390, 1280]) {
    const page = await browser.newPage({ viewport: { width, height: 800 } });
    page.on('console', msg => { if (msg.type() === 'error') console.error(msg.text()); });
    assert.equal((await page.goto(url)).status(), 200);
    const heading = page.locator('h1');
    assert.equal(await heading.innerText(), 'Version one');
    assert.equal(await heading.getAttribute('data-ready'), 'yes');
    assert.equal(await heading.evaluate(el => getComputedStyle(el).color), 'rgb(10, 20, 30)');
    assert.equal(await page.evaluate(() => window.origin), 'null');
    await page.close();
  }
  assert.equal((await fetch(url + 'relay.json')).status, 404);
  await send('update');
  assert.match(await (await fetch(url)).text(), /Version two/);
  await send('rollback');
  assert.match(await (await fetch(url)).text(), /Version one/);
  await send('pause', 'Paused');
  await delay(150);
  assert.equal((await fetch(url)).status, 503);
  await send('resume');
  assert.equal((await fetch(url)).status, 200);
  await send('custom');
  const custom = 'https://share.example.com/example/';
  const headers = { Authorization: 'Basic ' + Buffer.from('reader:test-password').toString('base64') };
  assert.equal((await worker.dispatchFetch(custom)).status, 401);
  assert.match(await (await worker.dispatchFetch(custom, { headers })).text(), /Version two/);
  assert.equal((await fetch(url)).status, 503);
  await send('unpublish', 'Draft');
  await delay(150);
  assert.equal((await worker.dispatchFetch(custom, { headers })).status, 503);
  child.stdin.end('exit\n');
  assert.equal((await exited)[0], 0);
  console.log('Desktop publisher → local Worker → Chromium, revisions, custom domain, password and revocation passed.');
} finally {
  if (child.exitCode === null) child.kill();
  await exited;
  await browser?.close();
  await worker?.dispose();
}
