import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, renameSync, statSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, isAbsolute, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { randomUUID } from 'node:crypto';

export function lanProfile(platform = process.platform, env = process.env, home = homedir()) {
  if (env.MONITTER_GPUI_PROFILE_DIR !== undefined) {
    if (!isAbsolute(env.MONITTER_GPUI_PROFILE_DIR)) throw new Error('MONITTER_GPUI_PROFILE_DIR must be an absolute directory.');
    return resolve(env.MONITTER_GPUI_PROFILE_DIR);
  }
  if (platform === 'darwin') return join(home, 'Library/Application Support/com.monitter.gpui.experimental');
  if (platform === 'linux') return join(env.XDG_DATA_HOME && isAbsolute(env.XDG_DATA_HOME) ? env.XDG_DATA_HOME : join(home, '.local/share'), 'com.monitter.gpui.experimental');
  throw new Error(`LAN asset publishing is unsupported on ${platform}.`);
}

// Publish assets first, then atomically switch the entry page. Keep previous
// hashed chunks: an already-open browser may still request one lazily.
export function publishLanWeb(source, destination) {
  const liveProfiles = [join(homedir(), 'Library/Application Support/com.monitter.desktop'), join(homedir(), '.local/share/com.monitter.desktop'), ...(process.env.XDG_DATA_HOME && isAbsolute(process.env.XDG_DATA_HOME) ? [join(process.env.XDG_DATA_HOME, 'com.monitter.desktop')] : [])];
  const resolvedDestination = resolve(destination);
  if (liveProfiles.some(liveProfile => resolvedDestination === liveProfile || resolvedDestination.startsWith(`${liveProfile}/`))) {
    throw new Error('Refusing to publish experimental assets into the live Monitter profile.');
  }
  const entry = join(source, 'index.html');
  if (!existsSync(entry) || !statSync(entry).isFile()) throw new Error('Build has no index.html; live LAN assets unchanged.');
  // Linux desktop packaging can reuse a build/ directory from an older checkout.
  // Never replace a working dashboard with a client that ignores ?dashboard=1.
  if (!readFileSync(entry, 'utf8').includes('name="monitter-activity-dashboard"')) {
    console.warn('Skipping LAN web publish. This build lacks the Activity Dashboard marker. Run npm run build to refresh it.');
    return false;
  }
  function copyDirectory(from, to, root = false) {
    mkdirSync(to, { recursive: true });
    for (const item of readdirSync(from, { withFileTypes: true })) {
      if (root && item.name === 'index.html') continue;
      const input = join(from, item.name), output = join(to, item.name);
      if (item.isDirectory()) copyDirectory(input, output);
      else if (item.isFile()) {
        const staged = `${output}.${randomUUID()}.tmp`;
        copyFileSync(input, staged);
        renameSync(staged, output);
      } else throw new Error(`Unsupported build entry: ${input}`);
    }
  }
  copyDirectory(source, destination, true);
  const staged = join(destination, `index.${randomUUID()}.tmp`);
  copyFileSync(entry, staged);
  renameSync(staged, join(destination, 'index.html'));
  return true;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  if (['darwin', 'linux'].includes(process.platform)) {
    const source = resolve(dirname(fileURLToPath(import.meta.url)), '../build');
    const destination = join(lanProfile(), 'lan-web');
    if (publishLanWeb(source, destination)) console.log(`Published live LAN web assets: ${destination}`);
    else process.exitCode = 1;
  } else console.log('LAN web auto-publish is unavailable on this platform; web build is available in build/.');
}
