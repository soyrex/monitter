import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import { checkOpenUI, needsOpenUI } from './gpui-openui.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const desktop = 'desktop-gpui/Cargo.toml';

test('cover packaged builds, checks and tests without intercepting unrelated Cargo work', () => {
  for (const command of ['build', 'check', 'test', 'clippy', 'run']) {
    assert.ok(needsOpenUI([command, '--manifest-path', desktop, '--locked'], root));
    assert.ok(needsOpenUI([command, '--manifest-path=' + join(root, desktop), '--', '--help'], root));
  }
  assert.ok(needsOpenUI(['test'], join(root, 'desktop-gpui')));
  assert.ok(!needsOpenUI(['metadata', '--manifest-path', desktop], root));
  assert.ok(!needsOpenUI(['check', '--manifest-path', desktop, '--help'], root));
  assert.ok(!needsOpenUI(['test', '--manifest-path', 'src-tauri/Cargo.toml'], root));
  assert.ok(!needsOpenUI(['test', '--', '--manifest-path', desktop], root));
});

test('probe the binary from the bundler directory and give actionable repair instructions', t => {
  const dir = mkdtempSync(join(tmpdir(), 'openui-check-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  for (const [name, code] of [
    ['broken', 'exports.transformSync = () => { throw Error("wrong platform"); };'],
    ['working', 'exports.transformSync = () => {};'],
  ]) {
    const pkg = join(dir, name, 'openui', 'node_modules', 'esbuild');
    mkdirSync(pkg, { recursive: true });
    writeFileSync(join(pkg, 'index.js'), code);
  }
  assert.throws(() => checkOpenUI(join(dir, 'broken')), /wrong platform\nRun npm ci --ignore-scripts/);
  checkOpenUI(join(dir, 'working'));
});
