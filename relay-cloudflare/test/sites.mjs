import assert from 'node:assert/strict';
import { createHash, pbkdf2Sync, randomBytes } from 'node:crypto';
import { localSites } from './sites-worker.mjs';
import { request as httpRequest } from 'node:http';
import WebSocket from 'ws';
import { publisherToken, verifyHost } from '../sites-admin.mjs';


const port = 19000 + Math.floor(Math.random() * 1000);
const base = `http://127.0.0.1:${port}`;
const token = 'local-private-operator-token-test-fixture';
const key = 'a'.repeat(64);
const owner = createHash('sha256').update(key).digest('hex');
const salt = randomBytes(16);
const verifier = Buffer.concat([salt, pbkdf2Sync('sëcret', salt, 100000, 32, 'sha256')]).toString('base64');
const worker = await localSites(port, token, { localhost: owner });
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));
const sockets = [];
function rawGet(path, headers = {}) {
  return new Promise((resolve, reject) => {
    const req = httpRequest({ hostname: '127.0.0.1', port, path, headers }, res => {
      const chunks = []; res.on('data', chunk => chunks.push(chunk));
      res.on('end', () => resolve({ status: res.statusCode, body: Buffer.concat(chunks).toString() }));
    });
    req.on('upgrade', (_res, socket) => { socket.destroy(); reject(new Error('unexpected upgrade')); });
    req.on('error', reject); req.end();
  });
}

function connect(slug, overrides = {}) {
  const id = createHash('sha256').update(overrides['X-Site-Key'] ?? key).digest('hex');
  const headers = { Authorization: `Bearer ${publisherToken(token, id)}`, 'X-Site-Key': key, 'X-Site-Expires': '0', ...overrides };
  const socket = new WebSocket(`ws://127.0.0.1:${port}/_sites/${slug}`, { headers });
  sockets.push(socket);
  const frames = [];
  let notify;
  socket.on('message', data => { frames.push(JSON.parse(String(data))); notify?.(); });
  const opened = new Promise((resolve, reject) => {
    socket.once('open', resolve);
    socket.once('unexpected-response', (_req, response) => reject(new Error(`status ${response.statusCode}`)));
    socket.once('error', reject);
  });
  const next = async () => {
    for (let i = 0; i < 100; i++) {
      if (frames.length) return frames.shift();
      await Promise.race([new Promise(resolve => { notify = resolve; }), delay(100)]);
    }
    throw new Error('Timed out waiting for frame');
  };
  return { socket, opened, next };
}
try {
  assert.equal((await fetch(`${base}/relay`)).status, 426);
  await assert.rejects(connect('example', { Authorization: 'Bearer wrong' }).opened, /status 401/);
  await assert.rejects(connect('example', { 'X-Site-Key': 'bad' }).opened, /status 401/);
  await assert.rejects(connect('example', { Authorization: 'Bearer ' + token }).opened, /status 401/);
  const scoped = publisherToken(token, owner);
  await assert.rejects(connect('scoped', { Authorization: 'Bearer ' + scoped, 'X-Site-Key': 'b'.repeat(64) }).opened, /status 401/);
  const publisher = connect('scoped', { Authorization: 'Bearer ' + scoped });
  await publisher.opened;
  assert.equal((await publisher.next()).type, 'ready');
  assert.deepEqual(await verifyHost('share.example.com', owner, async name => {
    assert.equal(name, '_monitter.share.example.com.');
    return [[owner]];
  }), { 'share.example.com': owner });
  await assert.rejects(verifyHost('share.example.com', owner, async () => [['wrong']]));
  await assert.rejects(verifyHost('api.monitter.com', owner, async () => [[owner]]));
  const pub = connect('example', { 'X-Site-Password': verifier });
  await pub.opened;
  assert.equal((await pub.next()).type, 'ready');
  assert.equal((await fetch(`${base}/example`, { redirect: 'manual' })).headers.get('location'), '/example/');
  assert.equal((await fetch(`${base}/example/`)).status, 401);
  assert.equal((await rawGet('/example/', { Upgrade: 'websocket', Connection: 'Upgrade' })).status, 400);
  assert.equal((await fetch(`${base}/example/`, { headers: { 'X-Site-Visitor-Authorization': `Basic ${Buffer.from('x:sëcret').toString('base64')}`, 'X-Site-Path': 'secret' } })).status, 401);
  assert.equal((await rawGet('/health', { Host: 'unconfigured.example' })).status, 404);
  assert.equal((await rawGet('/relay', { Host: 'unconfigured.example' })).status, 404);
  assert.equal((await fetch(`${base}/example/`, { headers: { Authorization: `Basic ${Buffer.from('x:wrong').toString('base64')}` } })).status, 401);
  const auth = `Basic ${Buffer.from('any:sëcret').toString('base64')}`;
  const visiting = fetch(`${base}/example/`, { headers: { Authorization: auth } });
  const get = await pub.next();
  assert.equal(get.type, 'get'); assert.equal(get.path, 'index.html');
  pub.socket.send(JSON.stringify({ type: 'file', id: get.id, status: 200, mime: 'text/html', data: Buffer.from('<h1>hello</h1>').toString('base64') }));
  const response = await visiting;
  assert.equal(await response.text(), '<h1>hello</h1>');
  assert.match(response.headers.get('content-security-policy'), /sandbox allow-scripts/);
  assert.match(response.headers.get('content-security-policy'), /worker-src 'none'/);
  assert.equal(response.headers.get('referrer-policy'), 'no-referrer');
  assert.equal(response.headers.get('x-content-type-options'), 'nosniff');
  assert.equal((await fetch(`${base}/example/sw.js`, { headers: { 'Service-Worker': 'script' } })).status, 403);
  const missing = fetch(`${base}/example/nested/file`, { headers: { Authorization: auth } });
  const missingGet = await pub.next(); assert.equal(missingGet.path, 'nested/file');
  pub.socket.send(JSON.stringify({ type: 'file', id: missingGet.id, status: 404 }));
  assert.equal((await missing).status, 404);
  const concurrentA = fetch(`${base}/example/a`, { headers: { Authorization: auth } });
  const concurrentB = fetch(`${base}/example/b`, { method: 'HEAD', headers: { Authorization: auth } });
  const firstGet = await pub.next(); const secondGet = await pub.next();
  for (const item of [firstGet, secondGet]) pub.socket.send(JSON.stringify({ type: 'file', id: item.id, status: 200, mime: 'text/plain', data: Buffer.from(item.path).toString('base64') }));
  assert.equal(await (await concurrentA).text(), 'a');
  assert.equal(await (await concurrentB).text(), '');
  const oversized = fetch(`${base}/example/large`, { headers: { Authorization: auth } });
  const largeGet = await pub.next();
  pub.socket.send(JSON.stringify({ type: 'file', id: largeGet.id, status: 200, mime: 'text/plain', data: Buffer.alloc(4 * 1024 * 1024 + 1).toString('base64') }));
  assert.equal((await oversized).status, 502);
  pub.socket.send(JSON.stringify({ type: 'ping' })); assert.equal((await pub.next()).type, 'pong');
  await assert.rejects(connect('example', { 'X-Site-Key': 'b'.repeat(64) }).opened, /status 403/);
  const replacement = connect('example'); await replacement.opened; assert.equal((await replacement.next()).type, 'ready');
  await assert.rejects(connect('custom', { 'X-Site-Host': 'localhost', 'X-Site-Key': 'b'.repeat(64) }).opened, /status 403/);
  const custom = connect('custom', { 'X-Site-Host': 'localhost' }); await custom.opened; assert.equal((await custom.next()).type, 'ready');
  const customVisit = rawGet('/custom/', { Host: `localhost:${port}` });
  const customGet = await custom.next(); assert.equal(customGet.path, 'index.html');
  custom.socket.send(JSON.stringify({ type: 'file', id: customGet.id, status: 200, mime: 'text/plain', data: Buffer.from('custom').toString('base64') }));
  assert.equal((await customVisit).body, 'custom');
  assert.equal((await fetch(`${base}/custom/`)).status, 503);
  await assert.rejects(connect('expired', { 'X-Site-Expires': '1' }).opened, /status 400/);
  const expiring = connect('expiring', { 'X-Site-Expires': String(Date.now() + 1000) }); await expiring.opened; assert.equal((await expiring.next()).type, 'ready');
  await delay(1200); assert.equal((await fetch(`${base}/expiring/`)).status, 503);
  replacement.socket.close();
  await delay(100);
  assert.equal((await fetch(`${base}/example/`)).status, 503);
  console.log('Sites integration passed.');
} finally {
  for (const socket of sockets) socket.terminate();
  await worker.dispose();
}
