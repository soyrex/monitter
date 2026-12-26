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
  const marker = '<meta name="monitter-activity-dashboard" content="1" />';
  writeFileSync(join(source, 'index.html'), marker + 'first');
  writeFileSync(join(source, '_app/immutable/old.js'), 'old');
  assert.throws(() => publishLanWeb(source, join(homedir(), '.local/share/com.monitter.desktop/lan-web')), /Refusing to publish/);
  assert.equal(publishLanWeb(source, live), true);
  assert.equal(readFileSync(join(live, 'index.html'), 'utf8'), marker + 'first');
  rmSync(join(source, '_app/immutable/old.js'));
  writeFileSync(join(source, '_app/immutable/new.js'), 'new');
  writeFileSync(join(source, 'index.html'), marker + 'second');
  assert.equal(publishLanWeb(source, live), true);
  assert.equal(readFileSync(join(live, 'index.html'), 'utf8'), marker + 'second');
  assert.ok(existsSync(join(live, '_app/immutable/old.js')));
  assert.ok(existsSync(join(live, '_app/immutable/new.js')));
  writeFileSync(join(source, 'index.html'), '<html>Old workspace</html>');
  writeFileSync(join(source, '_app/immutable/new.js'), 'stale');
  assert.equal(publishLanWeb(source, live), false);
  assert.equal(readFileSync(join(live, 'index.html'), 'utf8'), marker + 'second');
  assert.equal(readFileSync(join(live, '_app/immutable/new.js'), 'utf8'), 'new');
  rmSync(join(source, 'index.html'));
  assert.throws(() => publishLanWeb(source, live));
  assert.equal(readFileSync(join(live, 'index.html'), 'utf8'), marker + 'second');
  console.log('Live web publishing, retained chunks and incomplete-build protection passed.');
} finally { rmSync(root, { recursive: true, force: true }); }
