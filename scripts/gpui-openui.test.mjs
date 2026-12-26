import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { checkOpenUI } from './gpui-openui.mjs';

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
