import { DurableObject } from 'cloudflare:workers';
import type { Env } from './index';

const MAX_FILE = 4 * 1024 * 1024;
const MAX_FRAME = Math.ceil(MAX_FILE / 3) * 4 + 4096;
const SLUG = /^[a-z0-9][a-z0-9-]{2,62}$/;
const KEY = /^[0-9a-f]{64}$/;
const encoder = new TextEncoder();
const decoder = new TextDecoder('utf-8', { fatal: true, ignoreBOM: false });

async function digest(value: string): Promise<Uint8Array> {
  return new Uint8Array(await crypto.subtle.digest('SHA-256', encoder.encode(value)));
}
function equal(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a[i] ^ b[i];
  return diff === 0;
}
// A relay operator can issue a different credential per installation. A
// publisher never needs to know the secret used to sign other publisher IDs.
async function authorized(secret: string, presented: string, key: string): Promise<boolean> {
  if (!KEY.test(key) || !KEY.test(presented)) return false;
  const id = Array.from(await digest(key), b => b.toString(16).padStart(2, '0')).join('');
  const signer = await crypto.subtle.importKey('raw', encoder.encode(secret), { name: 'HMAC', hash: 'SHA-256' }, false, ['verify']);
  return crypto.subtle.verify('HMAC', signer, Uint8Array.from(presented.match(/../g)!, pair => parseInt(pair, 16)),
    encoder.encode('monitter-sites-v1/' + id));
}

function decode64(value: string): Uint8Array | null {
  try {
    const binary = atob(value);
    if (btoa(binary) !== value) return null;
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < bytes.length; i++) bytes[i] = binary.charCodeAt(i);
    return bytes;
  } catch { return null; }
}
function headers(): Headers {
  return new Headers({
    'Cache-Control': 'no-store, private',
    'Referrer-Policy': 'no-referrer',
    'X-Robots-Tag': 'noindex, nofollow, noarchive',
    'X-Content-Type-Options': 'nosniff',
    'Content-Security-Policy': "sandbox allow-scripts; default-src 'self' data:; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; connect-src 'none'; worker-src 'none'; form-action 'none'; base-uri 'none'; frame-src 'none'; object-src 'none'",
  });
}
function reply(status: number, body: BodyInit | null = null, extra?: Record<string, string>): Response {
  const h = headers();
  if (extra) for (const [k, v] of Object.entries(extra)) h.set(k, v);
  return new Response(body, { status, headers: h });
}

// Only the site host (and local development) can reach this router.
function customDomains(env: Env): Record<string, unknown> {
  try {
    const parsed = JSON.parse(env.SITES_CUSTOM_HOSTS || '{}');
    if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) return parsed;
  } catch { /* Invalid configuration denies custom domains. */ }
  return {};
}

export function isSiteHost(request: Request, env: Env): boolean {
  const url = new URL(request.url);
  if (url.hostname === (env.SITES_HOST || 's.monitter.com')) return true;
  const owner = customDomains(env)[url.hostname];
  return typeof owner === 'string' && KEY.test(owner);
}

export function siteRoute(request: Request, env: Env): { slug: string; publisher: boolean; host: string; owner?: string; path?: string; redirect?: string } | null {
  const url = new URL(request.url);
  const local = ['localhost', '127.0.0.1', '[::1]'].includes(url.hostname);
  const primary = env.SITES_HOST || 's.monitter.com';
  const domains = customDomains(env);
  const customOwner = domains[url.hostname];
  const isCustom = (url.protocol === 'https:' || local) && typeof customOwner === 'string' && KEY.test(customOwner);
  const isPrimary = (url.hostname === primary && url.protocol === 'https:') || (local && !isCustom);
  if (!isPrimary && !isCustom) return null;
  const publisher = url.pathname.match(/^\/_sites\/([^/]+)$/);
  if (publisher) {
    if (!isPrimary || !SLUG.test(publisher[1])) return null;
    const target = request.headers.get('X-Site-Host');
    if (!target) return { slug: publisher[1], publisher: true, host: primary };
    const owner = domains[target];
    if (target !== target.toLowerCase() || typeof owner !== 'string' || !KEY.test(owner) || target === primary) return null;
    return { slug: publisher[1], publisher: true, host: target, owner };
  }
  const match = url.pathname.match(/^\/([^/]+)(\/.*)?$/);
  if (!match || !SLUG.test(match[1])) return null;
  if (!match[2]) return { slug: match[1], publisher: false, host: isPrimary ? primary : url.hostname, redirect: `/${match[1]}/${url.search}` };
  let pieces: string[];
  try { pieces = match[2].slice(1).split('/').map(decodeURIComponent); } catch { return null; }
  if (pieces.some(part => part === '.' || part === '..' || part.includes('/') || part.includes('\\') || part.includes('\0'))) return null;
  if (pieces[pieces.length - 1] === '') pieces[pieces.length - 1] = 'index.html';
  if (pieces.some(part => !part || !/^[a-zA-Z0-9._ -]{1,200}$/.test(part)) || pieces.join('/').length > 1024) return null;
  return { slug: match[1], publisher: false, host: isPrimary ? primary : url.hostname, owner: isCustom ? String(customOwner) : undefined, path: pieces.join('/') };
}

export async function routeSite(request: Request, env: Env, route: NonNullable<ReturnType<typeof siteRoute>>): Promise<Response> {
  if (route.publisher) {
    if (request.method !== 'GET' || request.headers.get('Upgrade')?.toLowerCase() !== 'websocket') return reply(426, 'WebSocket upgrade required.');
    const token = env.SITES_PUBLISH_TOKEN;
    const supplied = request.headers.get('Authorization');
    if (!token || token.length < 32 || !supplied?.startsWith('Bearer ')) return reply(401, 'Unauthorized.');
    const presented = supplied.slice(7);
    if (!await authorized(token, presented, request.headers.get('X-Site-Key') ?? '')) {
      return reply(401, 'Unauthorized.');
    }
    if (route.owner) {
      const key = request.headers.get('X-Site-Key') ?? '';
      if (!KEY.test(key) || !equal(await digest(key), Uint8Array.from(route.owner.match(/../g)!, hex => parseInt(hex, 16)))) return reply(403, 'Site unavailable.');
    }
  } else {
    if (request.headers.has('Upgrade')) return reply(400, 'Upgrade not permitted.');
    if (request.headers.has('Service-Worker')) return reply(403, 'Forbidden.');
    if (request.method !== 'GET' && request.method !== 'HEAD') return reply(405, 'Method not allowed.', { Allow: 'GET, HEAD' });
    if (route.redirect) return reply(308, null, { Location: route.redirect });
  }
  const h = new Headers(request.headers);
  h.delete('Authorization');
  h.delete('X-Site-Visitor-Authorization');
  h.delete('X-Site-Path');
  h.delete('X-Site-Rate-Key');
  if (!route.publisher) {
    // Basic credentials are passed separately to avoid trusting a client-supplied internal header.
    h.set('X-Site-Visitor-Authorization', request.headers.get('Authorization') ?? '');
    h.set('X-Site-Path', route.path ?? '');
    h.set('X-Site-Rate-Key', request.headers.get('CF-Connecting-IP') ?? 'unknown');
  }
  return env.SITES.getByName(`v1:${route.host}:${route.owner ?? "primary"}:${route.slug}`).fetch(new Request(request, { headers: h }));
}

type Pending = { resolve: (response: Response) => void; timer: ReturnType<typeof setTimeout>; socket: WebSocket; head: boolean };
export class SiteRoom extends DurableObject<Env> {
  private publisher: WebSocket | null = null;
  private expires = 0;
  private password: Uint8Array | null = null;
  private pending = new Map<string, Pending>();
  private rates = new Map<string, { started: number; count: number }>();
  private authRates = new Map<string, { started: number; count: number }>();
  private authActive = 0;
  private verifiedCredential: Uint8Array | null = null;
  private leaseTimer: ReturnType<typeof setTimeout> | null = null;
  private expiryTimer: ReturnType<typeof setTimeout> | null = null;
  private frameStart = 0;
  private frameCount = 0;

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    ctx.storage.sql.exec('CREATE TABLE IF NOT EXISTS owner (id INTEGER PRIMARY KEY CHECK (id = 1), key_hash TEXT NOT NULL)');
  }
  async fetch(request: Request): Promise<Response> {
    if (request.headers.get('Upgrade')?.toLowerCase() === 'websocket') return this.attachPublisher(request);
    if (request.method !== 'GET' && request.method !== 'HEAD') return reply(405);
    const socket = this.publisher;
    if (!socket || socket.readyState !== WebSocket.OPEN || (this.expires !== 0 && this.expires <= Date.now())) return reply(503, 'Site unavailable.');
    const ip = request.headers.get('X-Site-Rate-Key') ?? 'unknown';
    const now = Date.now();
    for (const [key, value] of this.rates) if (now - value.started >= 60_000) this.rates.delete(key);
    if (this.rates.size >= 1024 && !this.rates.has(ip)) return reply(429, 'Too many requests.');
    const rate = this.rates.get(ip) ?? { started: now, count: 0 };
    if (++rate.count > 120) return reply(429, 'Too many requests.');
    this.rates.set(ip, rate);
    if (this.password) {
      const auth = request.headers.get('X-Site-Visitor-Authorization') ?? '';
      const credentialHash = await digest(auth);
      if (socket !== this.publisher || (this.expires !== 0 && this.expires <= Date.now())) return reply(503, 'Site unavailable.');
      if (!this.verifiedCredential || !equal(credentialHash, this.verifiedCredential)) {
        for (const [key, value] of this.authRates) if (now - value.started >= 60_000) this.authRates.delete(key);
        const authRate = this.authRates.get(ip) ?? { started: now, count: 0 };
        const globalRate = this.authRates.get(':global') ?? { started: now, count: 0 };
        if (this.authActive >= 4 || ++authRate.count > 10 || ++globalRate.count > 60) return reply(429, 'Too many authentication attempts.');
        this.authRates.set(ip, authRate); this.authRates.set(':global', globalRate);
        const bytes = auth.startsWith('Basic ') && auth.length <= 2048 ? decode64(auth.slice(6)) : null;
        let password = '';
        try { const text = bytes ? decoder.decode(bytes) : ''; const colon = text.indexOf(':'); if (colon >= 0) password = text.slice(colon + 1); else throw new Error(); }
        catch { return reply(401, 'Authentication required.', { 'WWW-Authenticate': 'Basic realm="Monitter Site", charset="UTF-8"' }); }
        const verifier = this.password;
        this.authActive++;
        let actual: Uint8Array;
        try {
          const material = await crypto.subtle.importKey('raw', encoder.encode(password), 'PBKDF2', false, ['deriveBits']);
          actual = new Uint8Array(await crypto.subtle.deriveBits({ name: 'PBKDF2', hash: 'SHA-256', salt: verifier.slice(0, 16), iterations: 100_000 }, material, 256));
        } finally { this.authActive--; }
        if (socket !== this.publisher || (this.expires !== 0 && this.expires <= Date.now())) return reply(503, 'Site unavailable.');
        if (!equal(actual, verifier.slice(16))) return reply(401, 'Authentication required.', { 'WWW-Authenticate': 'Basic realm="Monitter Site", charset="UTF-8"' });
        this.verifiedCredential = credentialHash;
      }
    }
    if (this.pending.size >= 32) return reply(503, 'Site busy.');
    const id = crypto.randomUUID();
    return new Promise<Response>(resolve => {
      const finish = (result: Response) => { const p = this.pending.get(id); if (!p) return; clearTimeout(p.timer); this.pending.delete(id); resolve(result); };
      const timer = setTimeout(() => finish(reply(504, 'Site request timed out.')), 10_000);
      this.pending.set(id, { resolve: finish, timer, socket, head: request.method === 'HEAD' });
      request.signal.addEventListener('abort', () => finish(reply(499)), { once: true });
      try { socket.send(JSON.stringify({ type: 'get', id, path: request.headers.get('X-Site-Path') })); }
      catch { finish(reply(503, 'Site unavailable.')); }
    });
  }
  private async attachPublisher(request: Request): Promise<Response> {
    const key = request.headers.get('X-Site-Key') ?? '';
    const rawExpiry = request.headers.get('X-Site-Expires') ?? '';
    const expiry = Number(rawExpiry);
    const rawPassword = request.headers.get('X-Site-Password');
    const passwordBytes = rawPassword === null || rawPassword.length > 64 ? null : decode64(rawPassword);
    if (!KEY.test(key) || !/^\d+$/.test(rawExpiry) || !Number.isSafeInteger(expiry) || (expiry !== 0 && expiry <= Date.now()) || (rawPassword !== null && (!passwordBytes || passwordBytes.length !== 48))) return reply(400, 'Invalid site configuration.');
    const keyHash = Array.from(await digest(key), b => b.toString(16).padStart(2, '0')).join('');
    const passwordHash = passwordBytes;
    // The synchronous SQL check and insert cannot interleave with another claim.
    const owner = this.ctx.storage.sql.exec<{key_hash: string}>('SELECT key_hash FROM owner WHERE id = 1').toArray()[0];
    if (owner && !equal(encoder.encode(owner.key_hash), encoder.encode(keyHash))) return reply(403, 'Site unavailable.');
    if (!owner) this.ctx.storage.sql.exec('INSERT INTO owner (id, key_hash) VALUES (1, ?)', keyHash);
    const previous = this.publisher;
    const pair = new WebSocketPair();
    const [client, server] = Object.values(pair);
    server.accept();
    this.publisher = server;
    this.expires = expiry;
    this.password = passwordHash;
    this.verifiedCredential = null;
    if (this.leaseTimer) clearTimeout(this.leaseTimer);
    if (this.expiryTimer) clearTimeout(this.expiryTimer);
    this.resetLease(server);
    this.scheduleExpiry(server);
    this.frameStart = Date.now(); this.frameCount = 0;
    if (previous) { this.failPending(previous); try { previous.close(1000, 'Replaced'); } catch {} }
    server.addEventListener('message', event => this.message(server, event.data));
    server.addEventListener('close', () => this.disconnect(server));
    server.addEventListener('error', () => this.disconnect(server));
    server.send(JSON.stringify({ type: 'ready' }));
    return new Response(null, { status: 101, webSocket: client });
  }
  private message(socket: WebSocket, data: unknown): void {
    if (socket !== this.publisher) return;
    const now = Date.now();
    if (now - this.frameStart >= 10_000) { this.frameStart = now; this.frameCount = 0; }
    if (++this.frameCount > 300 || typeof data !== 'string' || data.length > MAX_FRAME) { this.disconnect(socket); try { socket.close(1008, 'Invalid frame'); } catch {} return; }
    let frame: Record<string, unknown>;
    try { frame = JSON.parse(data); if (!frame || typeof frame !== 'object' || Array.isArray(frame)) throw new Error(); } catch { this.disconnect(socket); try { socket.close(1008, 'Invalid frame'); } catch {} return; }
    if (frame.type === 'ping') { this.resetLease(socket); try { socket.send(JSON.stringify({ type: 'pong' })); } catch { this.disconnect(socket); } return; }
    if (frame.type !== 'file' || typeof frame.id !== 'string') return;
    const p = this.pending.get(frame.id);
    if (!p || p.socket !== socket) return;
    if (this.expires !== 0 && this.expires <= now) return p.resolve(reply(503, 'Site unavailable.'));
    if (frame.status === 404) return p.resolve(reply(404, 'Not found.'));
    if (frame.status !== 200 || typeof frame.mime !== 'string' || frame.mime.length > 255 || !/^[\x20-\x7e]+$/.test(frame.mime) || typeof frame.data !== 'string' || frame.data.length > Math.ceil(MAX_FILE / 3) * 4) return p.resolve(reply(502, 'Invalid file response.'));
    const bytes = decode64(frame.data);
    if (!bytes || bytes.byteLength > MAX_FILE) return p.resolve(reply(502, 'Invalid file response.'));
    p.resolve(reply(200, p.head ? null : bytes, { 'Content-Type': frame.mime }));
  }
  private resetLease(socket: WebSocket): void {
    if (this.leaseTimer) clearTimeout(this.leaseTimer);
    this.leaseTimer = setTimeout(() => { this.disconnect(socket); try { socket.close(1008, 'Heartbeat timeout'); } catch {} }, 45_000);
  }
  private scheduleExpiry(socket: WebSocket): void {
    if (!this.expires) return;
    const remaining = this.expires - Date.now();
    if (remaining <= 0) { this.disconnect(socket); try { socket.close(1008, 'Site expired'); } catch {} return; }
    this.expiryTimer = setTimeout(() => this.scheduleExpiry(socket), Math.min(remaining, 2_147_483_647));
  }
  private failPending(socket: WebSocket): void {
    for (const p of this.pending.values()) if (p.socket === socket) p.resolve(reply(503, 'Site unavailable.'));
  }
  private disconnect(socket: WebSocket): void {
    this.failPending(socket);
    if (this.publisher === socket) {
      this.publisher = null; this.password = null; this.verifiedCredential = null; this.expires = 0;
      if (this.leaseTimer) clearTimeout(this.leaseTimer);
      if (this.expiryTimer) clearTimeout(this.expiryTimer);
      this.leaseTimer = null; this.expiryTimer = null;
    }
  }
}
