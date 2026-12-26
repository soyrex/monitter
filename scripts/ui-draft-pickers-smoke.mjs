// Run node scripts/ui-draft-pickers-smoke.mjs against the web UI at MONITTER_TEST_URL.

import { chromium, expect } from '@playwright/test';
import { readFileSync } from 'node:fs';

const browser = await chromium.launch({ headless: true });
try {
  const page = await browser.newPage({ viewport: { width: 1200, height: 800 } });
  const fixture = readFileSync('scripts/ui-fixture.js', 'utf8');
  // The real picker shows search only above five options.
  await page.addInitScript({ content: fixture + `
    (() => {
      const qa = window.__MONITTER_QA__;
      const state = qa.snapshot();
      const atlas = state.agents.find(agent => agent.id === 'atlas');
      for (const id of ['Mariner', 'Cobalt', 'Amber', 'Indigo', 'Crimson']) {
        state.agents.push({ ...atlas, id: id.toLowerCase(), name: id, description: id === 'Mariner' ? 'Supply chain' : '' });
      }
      state.projects = ['Seafood ops', 'Orchard', 'Garden', 'Library', 'Cafe', 'Park'].map((name, i) => ({
        id: 'project-' + i, name, description: '', icon: '', color: '#2c8d6a',
        workspaces: [{ hostId: atlas.hostId, cwd: atlas.cwd + '/project-' + i }]
      }));
      qa.setSnapshot(state);
    })();
  ` });
  await page.goto(process.env.MONITTER_TEST_URL || 'http://127.0.0.1:18450', { waitUntil: 'domcontentloaded', timeout: 120000 });

  // Start in All activity. An agent-scoped draft moves to a different
  // workspace when the agent changes, remounting both pickers.
  await expect(page.getByRole('button', { name: 'New chat with Atlas', exact: true }).first()).toBeVisible();
  await page.keyboard.press('Meta+p');
  const palette = page.getByRole('dialog', { name: 'Controls', exact: true });
  await palette.getByText('New chat', { exact: true }).click({ timeout: 5000 });
  await expect(palette).toBeHidden();
  await page.mouse.move(0, 0); // Keep hover from changing the active row during keyboard navigation.

  const draft = page.getByRole('region', { name: 'New chat draft', exact: true });
  await expect(draft).toBeVisible();

  const agentTrigger = draft.getByRole('button', { name: /Agent:/, exact: false }).first();
  await expect(agentTrigger).toBeFocused({ timeout: 5000 });

  await agentTrigger.press('Enter');
  const agentSearch = draft.getByRole('searchbox', { name: /Search agent/i });
  await expect(agentSearch).toBeVisible();
  const options = draft.getByRole('option');
  await expect(options).toHaveCount(6);
  await agentSearch.press('ArrowUp');
  await expect(options.last()).toHaveAttribute('data-active', 'true');
  await agentSearch.fill('sUPPly');
  await expect(options).toHaveCount(1);
  await expect(options).toContainText('Mariner');
  await agentSearch.fill('codex');
  await expect(options).toHaveCount(6);
  await agentSearch.fill('no-such-agent');
  await expect(options).toHaveCount(0);
  await agentSearch.fill('mARI');
  await expect(options).toHaveCount(1);
  await agentSearch.press('Enter');

  const projectTrigger = draft.getByRole('button', { name: /Project:/, exact: false }).first();
  await expect(projectTrigger).toBeFocused({ timeout: 5000 });

  await projectTrigger.press('Enter');
  const projectSearch = draft.getByRole('searchbox', { name: /Search project/i });
  await expect(projectSearch).toBeVisible();
  await projectSearch.fill('Sea');
  await expect(options).toHaveCount(1);
  await projectSearch.press('ArrowDown');
  await projectSearch.press('Enter');

  const composer = draft.getByLabel('Task message', { exact: true });
  await expect(composer).toBeFocused({ timeout: 5000 });

  await expect(agentTrigger).toContainText(/Mariner/);
  await expect(projectTrigger).toContainText(/Seafood ops/);

  console.log('draft pickers: cascade Agent→Project→composer works with search filter');
} finally {
  await browser.close();
}
