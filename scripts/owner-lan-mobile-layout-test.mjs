import { webkit, expect } from '@playwright/test';
import { readFileSync } from 'node:fs';

// Owner LAN uses AppSurface, not the separate paired-mobile controller.
// Provide the existing test bridge while exercising the LAN gate and layout.
const fixture = readFileSync('scripts/ui-fixture.js', 'utf8');
const browser = await webkit.launch({ headless: true });
const cases = [
  { width: 390, height: 844, scale: 125 },
  { width: 390, height: 660, scale: 125 },
  { width: 375, height: 667, scale: 175 },
  { width: 320, height: 568, scale: 125 },
];
try {
  for (const { width, height, scale } of cases) {
    const page = await browser.newPage({ viewport: { width, height }, isMobile: true, hasTouch: true });
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await page.route('**/', async route => { const response = await route.fetch(); const html = await response.text(); await route.fulfill({ response, body: html.replace('<html lang="en"', '<html data-monitter-lan lang="en"') }); });
    await page.route('**/api/access', route => route.fulfill({ json: { required: false } }));
    await page.addInitScript(`${fixture}\n;(() => {
      localStorage.setItem('monitter.interface-scale.v1:mobile', ${JSON.stringify(String(scale))});
      const snapshot = window.__MONITTER_QA__.snapshot();
      snapshot.tasks = [{id:'existing-chat',agentId:'atlas',title:'Existing chat',status:'completed',archived:false,parentTaskId:null,channelId:null,projectId:null,hostId:'local',cwd:'/tmp/monitter-ui-test',provider:'codex',model:'',sandbox:'read-only',nativeSessionId:null,createdAt:1,updatedAt:1}];
      snapshot.messages = [{id:'existing-message',taskId:'existing-chat',role:'assistant',text:'Existing transcript remains visible',createdAt:1,phase:'final_answer',attachments:[]}];
      window.__MONITTER_QA__.setSnapshot(snapshot);
    })();`);
    await page.goto(process.env.MONITTER_TEST_URL || 'http://127.0.0.1:18438/');
    const legacy = page.getByRole('button', { name: 'Use LAN access code' });
    await legacy.waitFor({ state: 'visible' });
    await legacy.click();
    const sidebar = page.getByRole('complementary', { name: 'Agents and tasks' });
    const list = sidebar.locator('.side-scroll');
    const item = sidebar.getByRole('button', { name: 'Open chat Existing chat' });
    await expect(item).toBeVisible();
    const listBox = await list.boundingBox();
    expect(listBox, `${width}x${height} sidebar list`).not.toBeNull();
    expect(listBox.height, `${width}x${height} has room for the main list`).toBeGreaterThan(100);
    await item.click();
    const messages = page.getByRole('region', { name: 'Messages' });
    const transcript = messages.getByText('Existing transcript remains visible');
    await expect(transcript).toBeVisible();
    const messageBox = await messages.boundingBox();
    const textBox = await transcript.boundingBox();
    const composerBox = await page.getByRole('textbox', { name: 'Task message' }).boundingBox();
    expect(messageBox, `${width}x${height} message pane`).not.toBeNull();
    expect(textBox).not.toBeNull();
    expect(composerBox).not.toBeNull();
    expect(messageBox.height, `${width}x${height} has room for the transcript`).toBeGreaterThan(100);
    expect(textBox.y + textBox.height).toBeGreaterThan(messageBox.y);
    expect(textBox.y).toBeLessThan(messageBox.y + messageBox.height);
    expect(composerBox.y + composerBox.height).toBeLessThanOrEqual(height + 1);
    expect(errors).toEqual([]);
    await page.close();
  }
  console.log('Owner LAN sidebar and existing chats retain usable content space at phone sizes and interface scales.');
} finally {
  await browser.close();
}
