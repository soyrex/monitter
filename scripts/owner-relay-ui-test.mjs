import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { chromium, webkit, expect as baseExpect } from '@playwright/test';
import WebSocket from 'ws';

const { createResumableDesktopSession, generatePairingKeyPair, bytesToBase64url, randomBytes } =
  await import(process.env.MONITTER_OWNER_TEST_BRIDGE);

globalThis.WebSocket = WebSocket;
const expect = baseExpect.configure({ timeout: 30_000 });
const children = [];
const android = process.env.MONITTER_OWNER_TEST_PLATFORM === 'android';

function start(command, args, env, pattern) {
  const child = spawn(command, args, { env: { ...process.env, ...env }, stdio: ['ignore', 'pipe', 'pipe'] });
  children.push(child);
  return new Promise((resolve, reject) => {
    let output = '';
    const timer = setTimeout(() => reject(new Error(`Test server startup timed out: ${output.slice(-500)}`)), 60_000);
    child.once('error', reason => { clearTimeout(timer); reject(reason); });
    child.once('exit', code => { clearTimeout(timer); reject(new Error(`Test server exited ${code}: ${output.slice(-500)}`)); });
    const receive = data => {
      output += data.toString();
      const match = output.match(pattern);
      if (match) { clearTimeout(timer); resolve(match[1]); }
    };
    child.stdout.on('data', receive);
    child.stderr.on('data', receive);
  });
}

let browser;
let desktop;
try {
  const relayUrl = await start(process.execPath, ['scripts/relay-server.mjs'],
    { MONITTER_RELAY_PORT: '0', MONITTER_RELAY_HOST: '127.0.0.1' }, /listening on (ws:\/\/[^\s]+)/);
  const baseUrl = await start(process.execPath,
    ['node_modules/vite/bin/vite.js', 'preview', '--host', '127.0.0.1', '--port', '31977', '--strictPort'],
    { NO_COLOR: '1' }, /Local:\s+(http:\/\/[^\s]+)/);

  const controllerTrusted = new Set();
  const ownerTrusted = new Set();
  let controllerHandshakes = 0;
  let holdControllerTrust = false;
  let controllerTrustWaiters = [];
  let holdOwnerTrust = false;
  let ownerTrustWaiters = [];
  const ownerCommands = [];
  const ownerVoiceCalls = [];
  const ownerSentMessages = [];
  let limitedSnapshotCalls = 0;
  const snapshot = {
    hosts: [],
    agents: [{ id: 'test-agent', name: 'Recovery test agent', provider: 'codex', model: '', hostId: 'local', cwd: '/tmp', sandbox: 'workspace-write', color: '#00A8F0', description: '', instructions: '', avatar: null, expertise: [], responsibilities: [], skills: [], collaborationEnabled: false }],
    tasks: [{ id: 'test-task', agentId: 'test-agent', title: 'Recovery reading test', nativeSessionId: null, archived: false, status: 'idle', createdAt: Date.now(), updatedAt: Date.now(), parentTaskId: null, channelId: null, projectId: null, hostId: 'local', cwd: '/tmp', provider: 'codex', model: '', sandbox: 'workspace-write' }],
    messages: [{ id: 'test-message', taskId: 'test-task', role: 'assistant', text: 'Keep this conversation readable while reconnecting.', createdAt: Date.now() }],
    events: [], channels: [], projects: [],
    collaborations: [], queuedMessages: [], approvalRequests: [], settings: { theme: 'dark', accent: '#00A8F0' },
  };
  let rejectMetrics = false;
  const desktopOptions = {
    relayUrl,
    identity: { keyPair: await generatePairingKeyPair(), room: bytesToBase64url(randomBytes(18)) },
    bridge: {
      getSnapshot: async () => { limitedSnapshotCalls++; return snapshot; },
      sendMessage: async () => snapshot, cancelTask: async () => snapshot, resumeTask: async () => snapshot,
      listTerminals: async () => [], readTerminal: async () => ({ chunks: [], nextSeq: 0, status: 'exited', exitCode: 0, truncated: false }),
    },
    isTrustedController: async key => {
      controllerHandshakes++;
      if (holdControllerTrust) await new Promise(resolve => controllerTrustWaiters.push(resolve));
      return controllerTrusted.has(key);
    },
    onControllerAccess: key => { controllerTrusted.add(key); },
    isTrustedOwnerWorkspace: async key => {
      if (holdOwnerTrust) await new Promise(resolve => ownerTrustWaiters.push(resolve));
      return ownerTrusted.has(key);
    },
    onOwnerWorkspaceAccess: () => {},
    onOwnerInvoke: async (command, args) => {
      ownerCommands.push(command);
      if (command === 'get_process_metrics') {
        if (rejectMetrics) throw new Error('Temporary metrics failure');
        return { sampledAt: Date.now(), cpuTimeMs: 200, residentMemoryBytes: 512 * 1024 * 1024, rootPid: 1, processes: [] };
      }
      if (command === 'transcribe_voice_message') {
        ownerVoiceCalls.push(args);
        return { text: 'Transcript from iPhone' };
      }
      if (command === 'send_message') ownerSentMessages.push(args);
      if (command === 'get_owner_appearance') return {
        version: 1, appTheme: { light: 'monitter', dark: 'monitter', accent: null, contrast: 0 },
        surfaceTint: 3, terminalTheme: 'monitter',
      };
      if (command === 'get_command_capabilities') return { protocolVersion: 1, commands: ['get_snapshot', 'get_process_metrics', 'save_settings', 'invoke_ui_mutation', 'get_usage_overview', 'list_codex_accounts', 'send_message', 'transcribe_voice_message', 'get_task_git_status', 'get_task_goal', 'list_terminals', 'get_task_model_settings', 'get_task_slash_commands'] };
      if (command === 'invoke_ui_mutation') {
        assert.equal(args.command, 'save_settings');
        snapshot.settings = args.args.settings;
        return { accepted: true };
      }
      if (command === 'get_snapshot' || command === 'send_message') return snapshot;
      if (command === 'list_codex_accounts' || command === 'list_terminals' || command === 'get_task_slash_commands') return [];
      if (command === 'get_usage_overview') return { generatedAt: Date.now(), capturedSince: null, subscriptions: [], providerTotals: [], recentRuns: [] };
      return null;
    },
  };
  desktop = await createResumableDesktopSession(desktopOptions);

  browser = await (android ? chromium : webkit).launch(android ? { args: ['--disable-features=LocalNetworkAccessChecks'] } : {});
  const phone = await browser.newPage({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });
  if (android) {
    phone.on('pageerror', reason => console.error('Android-origin page error:', reason));
    phone.on('console', message => { if (message.type() === 'error') console.error('Android-origin console:', message.text()); });
  }
  if (android) {
    // Mirror WebViewAssetLoader's secure bundled origin while serving the
    // exact Vite build under test. The relay remains a local test server.
    await phone.route('https://appassets.androidplatform.net/**', async route => {
      const requested = new URL(route.request().url());
      const response = await fetch(new URL(requested.pathname + requested.search, baseUrl));
      await route.fulfill({ status: response.status, contentType: response.headers.get('content-type') ?? 'application/octet-stream', body: Buffer.from(await response.arrayBuffer()) });
    });
  }
  await phone.addInitScript(() => {
    Object.defineProperty(navigator, 'mediaDevices', {
      configurable: true,
      value: { getUserMedia: async () => ({ getTracks: () => [{ stop() {} }] }) },
    });
    window.MediaRecorder = class {
      state = 'inactive';
      mimeType = 'audio/mp4';
      start() { this.state = 'recording'; }
      stop() {
        this.state = 'inactive';
        this.ondataavailable?.({ data: new Blob([new Uint8Array([1])], { type: this.mimeType }) });
        this.onstop?.();
      }
    };
    window.AudioContext = class {
      async decodeAudioData() {
        return { numberOfChannels: 1, sampleRate: 16_000, length: 16, getChannelData: () => new Float32Array(16) };
      }
      async close() {}
    };
    window.__nativeSpeechCalls = [];
    const nativeSpeech = {
      postMessage(rawMessage) {
        const message = typeof rawMessage === 'string' ? JSON.parse(rawMessage) : rawMessage;
        window.__nativeSpeechCalls.push(message);
        const emit = (type, extra = {}) => window.dispatchEvent(new CustomEvent('monitter:native-speech', {
          detail: { sessionId: message.sessionId, type, ...extra },
        }));
        if (message.action === 'status') emit('availability', { available: true });
        if (message.action === 'start') {
          emit('started');
          emit('partial', { text: 'These words should be readable while I am still speaking.' });
        }
        if (message.action === 'stop') emit('final', { text: 'Transcript from on-device speech' });
        if (message.action === 'cancel') emit('stopped');
      },
    };
    if (window.location.origin === 'https://appassets.androidplatform.net') window.monitterSpeechAndroid = nativeSpeech;
    else {
      window.webkit ??= {};
      window.webkit.messageHandlers ??= {};
      window.webkit.messageHandlers.monitterSpeech = nativeSpeech;
      window.__connectionChooserCalls = 0;
      window.webkit.messageHandlers.changeConnection = { postMessage: () => { window.__connectionChooserCalls++; } };
    }
  });
  // The shell's fixed private origin must enter owner bootstrap even if a
  // WebKit navigation drops the optional ?owner=1 query string.
  await phone.goto(android ? 'https://appassets.androidplatform.net/mobile' : new URL('/mobile', baseUrl).href, { waitUntil: 'domcontentloaded', timeout: 60_000 });
  await expect(phone.getByRole('button', { name: 'Scan desktop QR code' })).toBeVisible();
  await phone.evaluate(invitation => window.dispatchEvent(new CustomEvent('monitter:qr', { detail: invitation })), desktop.invitation);
  await expect.poll(() => desktop.getStatus()).toBe('pending');
  await desktop.approve();
  await expect.poll(() => desktop.getOwnerWorkspaceState()).toBe('requested');
  assert.equal(limitedSnapshotCalls, 0, 'iOS owner bootstrap fetched the limited controller workspace');
  assert.equal(await phone.locator('.view-tabs').count(), 0, 'limited controller UI was rendered during owner approval');
  const phoneKey = desktop.getPeerControllerPublicKey();
  assert.ok(phoneKey, 'phone identity was missing');
  ownerTrusted.add(phoneKey);
  const handshakesAtApproval = controllerHandshakes;
  await desktop.approveOwnerWorkspace();
  await phone.waitForURL(url => url.pathname === '/', { timeout: 30_000 });
  await expect(phone.locator('.app-shell')).toHaveCount(1);
  await expect.poll(() => ownerCommands.includes('get_owner_appearance')).toBe(true);
  await expect.poll(() => ownerCommands.includes('get_snapshot')).toBe(true);
  assert.equal(controllerHandshakes, handshakesAtApproval, 'opening the workspace repeated the phone handshake');
  await expect(phone.locator('.app-shell')).not.toHaveAttribute('inert', '');
  assert.equal(limitedSnapshotCalls, 0, 'iOS owner bootstrap fell back to the limited controller after approval');
  // A phone must only write a preference after user input, and the saved
  // state must come back through the same authenticated workspace.
  const openSettings = phone.getByRole('button', { name: 'Open Settings', exact: true });
  const connectionButton = phone.locator('.topbar').getByRole('button', { name: 'Change computer connection' });
  await expect(connectionButton).toHaveCount(0);
  await openSettings.click();
  if (!android) {
    await expect(connectionButton).toBeVisible();
    const box = await connectionButton.boundingBox();
    assert.ok(box && box.x + box.width > 350, 'connection control belongs at the right edge of the phone top bar');
    await connectionButton.click();
    assert.equal(await phone.evaluate(() => window.__connectionChooserCalls), 1);
  } else {
    await expect(connectionButton).toHaveCount(0);
  }
  const theme = phone.getByRole('region', { name: 'Appearance mode', exact: true });
  await expect(theme.getByRole('button', { name: 'dark', exact: true })).toHaveAttribute('aria-pressed', 'true');
  assert.equal(ownerCommands.includes('invoke_ui_mutation') || ownerCommands.includes('save_settings'), false,
    'opening preferences wrote settings before any edit');
  const light = theme.getByRole('button', { name: 'light', exact: true });
  await light.click();
  await expect(phone.locator('.settings-pane .save-state')).toHaveText('Saved');
  await expect(light).toHaveAttribute('aria-pressed', 'true');
  assert.deepEqual(snapshot.settings, { theme: 'light', accent: '#00A8F0' });
  assert.equal(ownerCommands.filter(command => command === 'invoke_ui_mutation').length, 1);
  assert.equal(ownerCommands.includes('save_settings'), false, 'the edit was replayed as a legacy mutation');
  assert.ok(ownerCommands.lastIndexOf('get_snapshot') > ownerCommands.indexOf('invoke_ui_mutation'),
    'the phone did not read back the saved settings');
  await phone.getByRole('button', { name: 'Open chats menu', exact: true }).click();
  console.log('Owner settings saved once and read back after a fresh phone pairing.');
  const metrics = phone.locator('.sidebar-statistics .process-metrics');
  await expect(metrics).toContainText('512 MB');
  const metricsReads = () => ownerCommands.filter(command => command === 'get_process_metrics').length;
  const beforeFailure = metricsReads();
  rejectMetrics = true;
  await expect.poll(metricsReads).toBeGreaterThanOrEqual(beforeFailure + 3);
  await expect(metrics).toContainText('512 MB');
  await expect(metrics.locator('.metrics-error')).toHaveCount(0);
  await expect(metrics.locator('.metrics-error')).toBeVisible({ timeout: 36_000 });
  rejectMetrics = false;
  await expect(metrics).toContainText('512 MB');
  await expect(metrics.locator('.metrics-error')).toHaveCount(0);
  console.log('Metrics held the last good reading, expired on sustained failure, then recovered.');
  // Awaiting controller approval is also a normal, transient part of every
  // remembered encrypted handshake. Exercise the actual trust boundary,
  // including revoked trust that must remain available for manual approval.
  await phone.addInitScript(() => {
    window.__pairingPageFrames = [];
    const sample = () => {
      const pairing = document.querySelector('.pair');
      if (pairing?.getBoundingClientRect().height) window.__pairingPageFrames.push(pairing.innerText);
      requestAnimationFrame(sample);
    };
    requestAnimationFrame(sample);
  });
  for (const known of [true, false]) {
    holdControllerTrust = true;
    if (!known) controllerTrusted.delete(phoneKey);
    await phone.goto(new URL('/mobile', phone.url()).href, { waitUntil: 'domcontentloaded', timeout: 60_000 });
    await expect.poll(() => controllerTrustWaiters.length).toBeGreaterThan(0);
    await expect.poll(() => desktop.getStatus()).toBe('pending');
    const code = desktop.getVerificationCode();
    assert.ok(code, 'remembered encrypted handshake did not produce a verification code');
    const splash = phone.locator('.workspace-loading-screen');
    await expect(splash).toBeVisible();
    await expect(phone.locator('.pair')).toHaveCount(0);
    await expect(splash.getByRole('status').first()).toBeVisible();
    await expect(splash.getByRole('status').first()).toContainText('Preparing workspace…');
    await expect(splash).not.toContainText('then approve this phone');
    await expect(splash.getByRole('img', { name: 'Monitter', exact: true })).toBeVisible();
    await expect(splash).toContainText(code);
    await expect(splash).toContainText('then approve this phone');
    await phone.waitForTimeout(150);
    assert.deepEqual(await phone.evaluate(() => window.__pairingPageFrames), [], 'remembered handshake flashed the old pairing page');
    await expect(phone.locator('.pair')).toHaveCount(0);
    holdControllerTrust = false;
    for (const release of controllerTrustWaiters.splice(0)) release();
    if (!known) {
      await phone.waitForTimeout(150);
      assert.equal(desktop.getStatus(), 'pending', 'revoked trust was automatically approved');
      await expect(splash).toContainText(code);
      await desktop.approve();
    }
    await expect(phone.locator('.app-shell')).toHaveCount(1);
    await expect(phone.locator('.workspace-loading-screen')).toHaveCount(0);
  }
  // A slow remembered-owner decision used to replace the branded splash
  // with a separate connection/marketing screen after 1.5 seconds. Hold the
  // real trust check beyond that boundary, then complete the encrypted grant.
  for (const path of ['/mobile', '/?monitter-owner-relay=1']) {
    holdOwnerTrust = true;
    await phone.goto(new URL(path, phone.url()).href, { waitUntil: 'domcontentloaded', timeout: 60_000 });
    await expect.poll(() => ownerTrustWaiters.length).toBeGreaterThan(0);
    await phone.waitForTimeout(1700);
    const splash = phone.locator('.workspace-loading-screen');
    await expect(splash).toBeVisible();
    await expect(splash.getByRole('img', { name: 'Monitter', exact: true })).toBeVisible();
    await expect(splash.getByRole('status').first()).toBeVisible();
    await expect(splash.getByRole('status').first()).toContainText('Preparing workspace…');
    await expect(splash).toContainText(/approval|Approve full workspace/);
    await expect(phone.locator('h1').filter({ hasText: /Your desktop|Monitter/ })).toHaveCount(0);
    holdOwnerTrust = false;
    for (const release of ownerTrustWaiters.splice(0)) release();
    await expect(phone.locator('.app-shell')).toHaveCount(1);
    await expect(phone.locator('.workspace-loading-screen')).toHaveCount(0);
  }
  // iOS can report native resume, online and pageshow together. Exercise the
  // real owner route. Retain the healthy transport, then drop a heartbeat
  // and verify a single replacement with the same page and owner trust.
  await phone.waitForTimeout(500);
  const snapshotsBeforeResume = ownerCommands.filter(command => command === 'get_snapshot').length;
  let resumedConnections = 0;
  const stopResume = desktop.subscribe(state => { if (state.status === 'connected') resumedConnections++; });
  resumedConnections = 0;
  await phone.evaluate(() => {
    window.__networkRecoveryPage = 'same-page';
    window.__probeCount = 0;
    const send = WebSocket.prototype.send;
    WebSocket.prototype.send = function (data) {
      if (data === '{"type":"ping"}') {
        window.__probeCount++;
        if (window.__dropProbe) { window.__dropProbe = false; return; }
      }
      return send.call(this, data);
    };
    for (const type of ['monitter:resume', 'online', 'pageshow']) window.dispatchEvent(new Event(type));
  });
  await expect.poll(() => phone.evaluate(() => window.__probeCount)).toBeGreaterThan(0);
  await phone.waitForTimeout(1000);
  assert.equal(resumedConnections, 0, 'a path update replaced a healthy socket');
  await phone.evaluate(() => { window.__dropProbe = true; window.dispatchEvent(new Event('monitter:resume')); });
  await expect.poll(() => resumedConnections).toBe(1);
  await expect(phone.locator('.app-shell')).toHaveCount(1);
  await expect.poll(() => ownerCommands.filter(command => command === 'get_snapshot').length).toBeGreaterThan(snapshotsBeforeResume);
  assert.equal(desktop.getPeerControllerPublicKey(), phoneKey);
  assert.equal(desktop.getOwnerWorkspaceState(), 'approved');
  assert.equal(await phone.evaluate(() => window.__networkRecoveryPage), 'same-page', 'resume reloaded the page');
  await phone.waitForTimeout(750);
  assert.equal(resumedConnections, 1, 'lifecycle hints produced duplicate reconnects');
  stopResume();
  // Keep a real chat/draft mounted during a sustained outage. Background
  // snapshot polling must not report the drop before an attempted action.
  await phone.getByRole('button', { name: 'Open chat Recovery reading test', exact: true }).click();
  await expect(phone.getByText('Keep this conversation readable while reconnecting.', { exact: true })).toBeVisible();
  const composer = phone.getByRole('textbox', { name: 'Task message', exact: true });
  const recorder = phone.locator('.composer .voice-recorder');
  await expect(recorder.getByRole('button', { name: 'Record voice message' })).toBeVisible();
  await recorder.getByRole('button', { name: 'Record voice message' }).click();
  await expect(recorder.getByRole('button', { name: 'Stop recording' })).toBeVisible();
  await recorder.getByRole('button', { name: 'Stop recording' }).click();
  await expect(composer).toHaveValue('Transcript from iPhone');
  assert.equal(ownerVoiceCalls.length, 1, 'iPhone audio did not reach desktop transcription');
  assert.equal(typeof ownerVoiceCalls[0]?.audioBase64, 'string');
  await phone.getByRole('button', { name: 'Send task message', exact: true }).click();
  await expect.poll(() => ownerSentMessages.length).toBe(1);
  assert.deepEqual(ownerSentMessages[0]?.attachmentIds ?? [], [], 'iPhone voice attached audio to the agent message');
  assert.equal(ownerSentMessages[0]?.text, 'Transcript from iPhone');
  assert.equal(ownerCommands.includes('store_attachment'), false, 'iPhone audio was stored as an attachment');
  await phone.evaluate(() => {
    const key = 'monitter:mobile-speech-mode:v1';
    localStorage.setItem(key, 'on-device');
    window.dispatchEvent(new StorageEvent('storage', { key, newValue: 'on-device' }));
  });
  const nativeRecorder = phone.locator('.composer .native-speech-recorder');
  await expect(nativeRecorder.getByRole('button', { name: 'Record voice message on this device' })).toBeVisible();
  await nativeRecorder.getByRole('button', { name: 'Record voice message on this device' }).click();
  await expect(nativeRecorder.getByRole('button', { name: 'Stop recording' })).toBeVisible();
  const speechPreview = phone.getByRole('region', { name: 'On-device speech transcript' });
  await expect(speechPreview).toContainText('These words should be readable while I am still speaking.');
  const previewRect = await speechPreview.boundingBox();
  const composerRect = await composer.boundingBox();
  assert.ok(previewRect && composerRect && previewRect.y + previewRect.height < composerRect.y,
    'live transcript was not displayed above the composer input');
  await nativeRecorder.getByRole('button', { name: 'Stop recording' }).click();
  await expect(composer).toHaveValue('Transcript from on-device speech');
  await expect(speechPreview).toContainText('Transcript from on-device speech');
  assert.equal(ownerVoiceCalls.length, 1, 'on-device recognition uploaded audio to desktop Whisper');
  await phone.getByRole('button', { name: 'Send task message', exact: true }).click();
  await expect.poll(() => ownerSentMessages.length).toBe(2);
  assert.equal(ownerSentMessages[1]?.text, 'Transcript from on-device speech');
  assert.deepEqual(ownerSentMessages[1]?.attachmentIds ?? [], [], 'on-device speech attached audio');
  await composer.fill('Readable transcript line. '.repeat(120));
  await expect.poll(() => composer.evaluate(node => node.scrollHeight > node.clientHeight)).toBe(true);
  const longDraftHeight = (await composer.boundingBox()).height;
  const viewportHeight = await phone.evaluate(() => innerHeight);
  assert.ok(longDraftHeight < viewportHeight * 0.4, 'a long transcript grew the mobile input beyond its visible review area');
  await composer.fill('Preserve this unsent draft');
  await phone.evaluate(() => { window.__networkRecoveryShell = document.querySelector('.app-shell'); });
  desktop.close();
  await expect(phone.getByTestId('connection-recovery-spinner')).toBeVisible();
  await phone.waitForTimeout(2_000); // Cross the actual background snapshot poll.
  await expect(phone.locator('.alert.error')).toHaveCount(0);
  await expect(phone.getByText('Keep this conversation readable while reconnecting.', { exact: true })).toBeVisible();
  assert.equal(await phone.evaluate(() => window.__networkRecoveryShell === document.querySelector('.app-shell')), true, 'outage remounted the workspace');
  assert.equal(await composer.evaluate(node => !!node.closest('[inert]')), false, 'outage blocked the composer');
  assert.equal(await phone.locator('.owner-relay-content').evaluate(node => !!node.closest('[inert]')), false, 'outage blocked the workspace');
  assert.equal(await phone.getByTestId('connection-recovery-spinner').evaluate(node => getComputedStyle(node).pointerEvents), 'none');
  await phone.getByRole('button', { name: 'Send task message', exact: true }).click();
  await expect(phone.getByTestId('connection-recovery-spinner')).toBeVisible();
  await expect(composer).toHaveValue('Preserve this unsent draft');
  assert.equal(ownerSentMessages.length, 2, 'offline send was dispatched');
  desktop = await createResumableDesktopSession(desktopOptions);
  await expect(phone.getByTestId('connection-recovery-spinner')).toHaveCount(0);
  await expect.poll(() => desktop.getOwnerWorkspaceState()).toBe('approved');
  assert.equal(desktop.getPeerControllerPublicKey(), phoneKey);
  assert.equal(await phone.evaluate(() => window.__networkRecoveryShell === document.querySelector('.app-shell')), true, 'reconnect remounted the workspace');
  await expect(composer).toHaveValue('Preserve this unsent draft');
  assert.equal(ownerSentMessages.length, 2, 'reconnect replayed an unsent draft');
  await phone.getByRole('button', { name: 'Open chats menu' }).click();
  await phone.getByRole('button', { name: 'Open Settings' }).click();
  const preferenceNavigation = phone.getByRole('navigation', { name: 'Settings categories' });
  await preferenceNavigation.getByRole('button', { name: 'Preferences category', exact: true }).click();
  const preferenceMenu = preferenceNavigation.getByRole('group', { name: 'Preferences categories', exact: true });
  await expect(preferenceMenu.getByText('Security & access', { exact: true })).toBeVisible();
  assert.ok(await preferenceMenu.locator('button svg').count() >= 12, 'phone preference destinations need icons');
  await preferenceMenu.getByRole('button', { name: 'Conversation', exact: true }).click();
  await expect(preferenceMenu).toHaveCount(0);
  await expect(phone.getByRole('radio', { name: /Desktop Whisper/ })).toBeVisible();
  await expect(phone.getByRole('radio', { name: /On this (iPhone|Android phone)/ })).toBeChecked();
  const preferencesSearch = phone.getByRole('combobox', { name: 'Search preferences', exact: true });
  await preferencesSearch.fill('transparncy');
  const preferenceResults = phone.getByRole('listbox', { name: 'Preference search results', exact: true });
  await expect(preferenceResults.getByRole('option').first()).toContainText('Window transparency');
  await preferencesSearch.press('Enter');
  await expect(phone.locator('.settings-header h1')).toHaveText('Appearance');
  await expect(phone.locator('#window-surface-heading')).toBeFocused();
  await expect(preferencesSearch).toHaveValue('');
  console.log(`${android ? 'Android-origin Chromium' : 'WebKit'} owner relay: desktop and on-device transcript-only voice, approval, foreground recovery, quiet readable outage, and explicit send feedback passed.`);
} finally {
  desktop?.close();
  await browser?.close();
  for (const child of children) child.kill('SIGTERM');
}
