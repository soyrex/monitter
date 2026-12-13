import { chromium, expect as baseExpect } from '@playwright/test';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { createServer } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

const expect = baseExpect.configure({ timeout: 30000 });
const root = process.cwd();
mkdirSync(join(root, 'verification'), { recursive: true });
const harness = mkdtempSync(join(root, 'verification', 'process-metrics-harness-'));
writeFileSync(join(harness, 'App.svelte'), `<script>
  import ProcessMetricsModal from ${JSON.stringify(join(root, 'src/lib/components/ProcessMetricsModal.svelte'))};
  import SessionCost from ${JSON.stringify(join(root, 'src/lib/components/SessionCost.svelte'))};
  let open = $state(true);
  let task = $state({ id: 'one', nativeSessionId: 'live', status: 'idle' });
  let clear = $state(null);
  window.changeTask = id => task.id = id;
  window.clearMeter = () => clear = 3000;
  window.reads = 0;
  async function read(id) {
    window.reads++;
    if (id === 'unpriced') {
      return { sessionCost: { taskId:id, nativeSessionId:'live', clearedAt:null, usd:null, totalTokens:17754323, source:'API price' } };
    }
    return { sessionCost: { taskId:'one', nativeSessionId:'live', clearedAt:null, usd:0.003, totalTokens:12345, source:'API price' } };
  }
  const mib = 1024 * 1024;
  const process = (pid, parentPid, name, memory, cpuTimeMs) => ({ pid, parentPid, name, commandLine: name, startedAt: pid, residentMemoryBytes: memory * mib, cpuTimeMs });
  const initial = [process(1, 0, 'Monitter', 25, 0), process(2, 1, 'codex', 1, 0), process(3, 2, 'node', 250, 0), process(4, 1, 'mona', 1, 0), process(5, 4, 'python', 500, 0), process(6, 1, 'shell', 1, 0), process(7, 3, 'sleep', 1, 0)];
  const current = [process(1, 0, 'Monitter', 25, 100), process(2, 1, 'codex', 1, 100), process(3, 2, 'node', 250, 200), process(4, 1, 'mona', 1, 50), process(5, 4, 'python', 500, 250), process(6, 1, 'shell', 1, 50), process(7, 3, 'sleep', 1, 50)];
  let samples = $state([
    { sampledAt: 1000, rootPid: 1, cpuTimeMs: 0, residentMemoryBytes: 779 * mib, processes: initial },
    { sampledAt: 2000, rootPid: 1, cpuTimeMs: 800, residentMemoryBytes: 779 * mib, processes: current },
  ]);
  window.normalize = () => samples = samples.map(s => ({ ...s, logicalCpuCount:8 }));
  window.advance = () => samples = [...samples, { ...samples.at(-1), sampledAt:3000, cpuTimeMs:2400,
    processes:current.map(p => p.pid === 3 ? {...p, startedAt:3000} : p) }];
</script>
<SessionCost {task} clearedAt={clear} {read}/>
<ProcessMetricsModal {open} {samples} onclose={() => open = false}/>
<style>:global(:root){color-scheme:light;--line:#d9d3c7;--panel:#fff;--soft:#eeeae2;--ink:#27231e;--muted:#776f63;--accent:#3f9d6a;--danger:#b82f3e;--mono:monospace;--interface-font-ratio:1}:global(body){font-family:system-ui}</style>`);
writeFileSync(join(harness, 'main.js'), `import { mount } from 'svelte';import App from './App.svelte';mount(App,{target:document.querySelector('#app')});`);
const entry = relative(root, join(harness, 'main.js'));
const server = await createServer({
  root, configFile: false, plugins: [svelte()],
  resolve: { alias: [{ find: '$lib', replacement: join(root, 'src/lib') }] },
  optimizeDeps: { noDiscovery: true, include: [] }, appType: 'custom',
  server: { host: '127.0.0.1', port: 0 },
});
server.middlewares.stack.unshift({
  route: '',
  handle(request, response, next) {
    if (request.url !== '/') return next();
    response.setHeader('Content-Type', 'text/html');
    response.end(`<div id="app"></div><script type="module" src="/${entry}"></script>`);
  },
});
let browser;
try {
  await server.listen();
  const url = `http://127.0.0.1:${server.httpServer.address().port}`;
  browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE || '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome' });
  const page = await browser.newPage({ viewport: { width: 1100, height: 850 } });
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.goto(url, { timeout: 60000 });
  const breakdown = page.getByRole('region', { name: 'Live process breakdown' });
  const groups = breakdown.locator('.process-group-row');
  await expect(groups).toHaveCount(3);
  await expect(groups.nth(0)).toContainText('80.0%');
  await expect(groups.nth(0)).toContainText('779 MB');
  await expect(groups.nth(1)).toContainText('35.0%');
  await expect(groups.nth(1)).toContainText('252 MB');
  await expect(groups.nth(2)).toContainText('30.0%');
  await expect(groups.nth(2)).toContainText('501 MB');
  await expect(groups.nth(1).locator('.memory-value')).toHaveAttribute('data-memory-level', 'warning');
  await expect(groups.nth(2).locator('.memory-value')).toHaveAttribute('data-memory-level', 'critical');
  const colours = await groups.evaluateAll(rows => rows.map(row => getComputedStyle(row.querySelector('.memory-value')).color));
  expect(colours).toEqual(['rgb(184, 47, 62)', 'rgb(169, 90, 13)', 'rgb(184, 47, 62)']);
  await page.evaluate(() => document.documentElement.style.colorScheme = 'dark');
  const darkColours = await groups.evaluateAll(rows => rows.map(row => getComputedStyle(row.querySelector('.memory-value')).color));
  expect(darkColours).toEqual(['rgb(255, 114, 123)', 'rgb(255, 177, 92)', 'rgb(255, 114, 123)']);

  await groups.nth(1).click();
  await expect(groups.nth(1)).toContainText('10.0%');
  await expect(groups.nth(1)).toContainText('1 MB');
  const codexChild = breakdown.locator('.process-child-row').filter({ hasText: 'node' });
  await expect(codexChild).toContainText('20.0%');
  await expect(codexChild.locator('.memory-value')).toHaveAttribute('data-memory-level', 'normal');
  await expect(breakdown.locator('.process-child-row').filter({ hasText: 'sleep' })).toContainText('5.0%');
  await groups.nth(2).click();
  await expect(groups.nth(2)).toContainText('5.0%');
  await expect(groups.nth(2)).toContainText('1 MB');
  const monaChild = breakdown.locator('.process-child-row').filter({ hasText: 'python' });
  await expect(monaChild).toContainText('25.0%');
  await expect(monaChild.locator('.memory-value')).toHaveAttribute('data-memory-level', 'warning');
  await groups.nth(0).click();
  await expect(groups.nth(0)).toContainText('10.0%');
  await expect(groups.nth(0)).toContainText('25 MB');
  await expect(breakdown.locator('.process-child-row').filter({ hasText: 'shell' })).toHaveCount(1);
  await page.evaluate(() => { document.documentElement.style.colorScheme = 'light'; window.normalize(); });
  const modal = page.getByRole('dialog');
  await expect(modal).toContainText('0.80 / 8 cores');
  await expect(modal).toContainText('100% = all 8 host CPUs');
  await expect(codexChild).toContainText('2.5%');
  await page.getByRole('button', { name:'Pause updates' }).click();
  await page.evaluate(() => window.advance());
  await expect(modal).toContainText('0.80 / 8 cores');
  await page.getByRole('button', { name:'Resume updates' }).click();
  await expect(modal).toContainText('1.60 / 8 cores');
  await expect(codexChild).toContainText('—');
  const filter = page.getByRole('searchbox');
  await filter.fill('sleep');
  await expect(breakdown.locator('.process-row')).toHaveCount(1);
  await filter.fill('3');
  await expect(breakdown.locator('.process-row')).toContainText('node');
  await filter.fill('');
  await page.getByRole('button', { name:'All', exact:true }).click();
  await page.getByRole('button', { name:/Sort by memory/ }).click();
  await expect(breakdown.locator('.process-row').first()).toContainText('python');
  await page.getByRole('button', { name:'Grouped' }).click();
  for (const [width, height] of [[320,568],[390,844],[768,1024],[844,390],[1100,850]]) {
    await page.setViewportSize({width,height});
    const bounds = await modal.boundingBox();
    expect(bounds.x >= 0 && bounds.y >= 0 && bounds.x + bounds.width <= width && bounds.y + bounds.height <= height).toBeTruthy();
    expect(await modal.evaluate(el => [...el.querySelectorAll('.resource-modal,.columns,.process-row,.tools,header,.charts section')].every(e => e.scrollWidth <= e.clientWidth+1))).toBeTruthy();
    await expect(breakdown.locator('.process-row').first()).toBeInViewport();
    if (process.env.METRICS_SHOTS) await page.screenshot({path:join(process.env.METRICS_SHOTS, width + '.png')});
  }
  // Mobile owner workspaces inherit the web shell's zoom in the top layer.
  await page.setViewportSize({width:390,height:844});
  await page.locator('#app').evaluate(el => {
    el.style.zoom = '1.25';
    el.style.setProperty('--browser-interface-scale-inverse', '0.8');
  });
  await expect(modal.getByRole('button', { name:'Close', exact:true })).toBeInViewport({ ratio:0.99 });
  await page.keyboard.press('Escape');
  await expect(modal).toHaveCount(0);
  const indicator = page.locator('.session-cost');
  await expect(indicator).toHaveText('~$0.003');
  await indicator.click();
  await expect(indicator).toHaveText('12,345 tokens');
  await indicator.click();
  await expect(indicator).toHaveText('~$0.003');
  expect(await page.evaluate(() => window.reads)).toBe(1);
  await page.evaluate(() => window.changeTask('two'));
  await expect(indicator).toHaveCount(0);
  await page.evaluate(() => window.changeTask('unpriced'));
  await expect(indicator).toHaveText('~17.8m');
  await expect(indicator).toHaveAttribute('title', /17,754,323 tokens.*Price unavailable/);
  await expect(page.locator('button.session-cost')).toHaveCount(0);
  await page.evaluate(() => window.changeTask('one'));
  await expect(indicator).toHaveText('~$0.003');
  await page.evaluate(() => window.changeTask('unpriced'));
  await expect(indicator).toHaveText('~17.8m');
  await page.evaluate(() => window.clearMeter());
  await expect(indicator).toHaveCount(0);
  expect(errors).toEqual([]);
  console.log('Inclusive process metrics and memory text-colour assertions passed.');
} finally {
  await browser?.close();
  await server.close();
  rmSync(harness, { recursive: true, force: true });
}
