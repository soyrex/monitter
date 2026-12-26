import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';

test('desktop Cargo preflight reports missing inputs before invoking Cargo', t => {
  const root = mkdtempSync(join(tmpdir(), 'gpui-inputs-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const bin = join(root, 'scripts');
  mkdirSync(bin);
  const wrapper = join(bin, 'gpui-toolchain.mjs');
  copyFileSync(new URL('./gpui-toolchain.mjs', import.meta.url), wrapper);
  for (const [name, text] of [['cargo', 'cargo'], ['rustc', 'rustc 1.98.1']]) {
    writeFileSync(join(bin, name), `#!/bin/sh\necho "${text} $*"\n`, { mode: 0o755 });
  }
  const run = (args, env = {}) => spawnSync(process.execPath, [wrapper, 'cargo', ...args], {
    cwd: root, encoding: 'utf8', env: { PATH: bin, ...env },
  });
  const path = 'desktop-gpui/Cargo.toml';
  for (const command of ['check', 'test', 'build']) {
    const result = run([command, '--manifest-path', path]);
    assert.equal(result.status, 1);
    assert.match(result.stderr, /npm run build/);
    assert.match(result.stderr, /esbuild/);
    assert.equal(result.stdout, '');
  }
  for (const args of [
    ['test', '--manifest-path', 'src-tauri/Cargo.toml'],
    ['check', '--manifest-path', path, '--help'],
    ['test', '--', '--manifest-path', path],
    ['metadata', '--manifest-path', path],
  ]) {
    assert.equal(run(args).stdout.trim(), 'cargo ' + args.join(' '));
  }
  const args = ['test', '--manifest-path=' + path, '--', '--help'];
  const deps = join(root, 'node_modules', 'esbuild');
  mkdirSync(deps, { recursive: true });
  writeFileSync(join(deps, 'index.js'), 'throw Error("must only resolve")');
  assert.match(run(args).stderr, /npm run build/);
  assert.equal(run(args, { TAURI_CONFIG: '{"bundle":{"resources":[]}}' }).status, 0);
  mkdirSync(join(root, 'build'));
  assert.equal(run(args).stdout.trim(), 'cargo ' + args.join(' '));
});
