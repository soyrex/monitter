import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, existsSync, rmSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { join } from 'node:path';
import { publishLanWeb, lanProfile } from './publish-lan-web.mjs';
const root = mkdtempSync(join(tmpdir(), 'monitter-publish-test-'));
try {
  assert.equal(lanProfile('linux', {}, '/test/home'), '/test/home/.local/share/com.monitter.gpui.experimental');
  assert.equal(lanProfile('linux', {XDG_DATA_HOME: '/test/data'}, '/test/home'), '/test/data/com.monitter.gpui.experimental');
  assert.equal(lanProfile('linux', {XDG_DATA_HOME: 'relative'}, '/test/home'), '/test/home/.local/share/com.monitter.gpui.experimental');
  assert.equal(lanProfile('darwin', {}, '/test/home'), '/test/home/Library/Application Support/com.monitter.gpui.experimental');
  assert.equal(lanProfile('linux', {MONITTER_GPUI_PROFILE_DIR: '/test/profile'}, '/test/home'), '/test/profile');
  assert.throws(() => lanProfile('linux', {MONITTER_GPUI_PROFILE_DIR: 'relative'}, '/test/home'));

  const source = join(root, 'build'), live = join(root, 'live');
  mkdirSync(join(source, '_app/immutable'), { recursive: true });
  writeFileSync(join(source, 'index.html'), 'first');
  writeFileSync(join(source, '_app/immutable/old.js'), 'old');
  assert.throws(() => publishLanWeb(source, join(homedir(), '.local/share/com.monitter.desktop/lan-web')), /Refusing to publish/);
  publishLanWeb(source, live);
  assert.equal(readFileSync(join(live, 'index.html'), 'utf8'), 'first');
  rmSync(join(source, '_app/immutable/old.js'));
  writeFileSync(join(source, '_app/immutable/new.js'), 'new');
  writeFileSync(join(source, 'index.html'), 'second');
  publishLanWeb(source, live);
  assert.equal(readFileSync(join(live, 'index.html'), 'utf8'), 'second');
  assert.ok(existsSync(join(live, '_app/immutable/old.js')));
  assert.ok(existsSync(join(live, '_app/immutable/new.js')));
  rmSync(join(source, 'index.html'));
  assert.throws(() => publishLanWeb(source, live));
  assert.equal(readFileSync(join(live, 'index.html'), 'utf8'), 'second');
  console.log('Live web publishing, retained chunks and incomplete-build protection passed.');
} finally { rmSync(root, { recursive: true, force: true }); }
