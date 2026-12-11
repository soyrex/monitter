import { copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { packageFreehandAcp } from './package-freehand-acp.mjs';
import { runCargo } from './gpui-toolchain.mjs';
import { buildLinuxBrowser } from './build-linux-browser.mjs';
import { buildLinuxTray } from './build-linux-tray.mjs';
import { lanProfile, publishLanWeb } from './publish-lan-web.mjs';
import { checkBuildSpace, defaultTarget, recordDisk } from './gpui-disk.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
if (!['darwin', 'linux'].includes(process.platform)) {
  throw new Error('The experimental GPUI build supports macOS and Linux.');
}

let release = false;
let visualExport = false;
let performanceProfiling = false;
let jobs = 2;
for (let i = 2; i < process.argv.length; i += 1) {
  const arg = process.argv[i];
  if (arg === '--release') {
    release = true;
  } else if (arg === '--visual-export') {
    visualExport = true;
  } else if (arg === '--performance-profiling') {
    performanceProfiling = true;
  } else if (arg === '--jobs') {
    const value = process.argv[++i];
    if (!value || !/^\d+$/.test(value) || Number(value) < 1) {
      throw new Error('--jobs requires a positive integer.');
    }
    jobs = Number(value);
  } else {
    throw new Error(`Unknown build:gpui option: ${arg}`);
  }
}
if (release && visualExport) {
  throw new Error('Visual export is a development feature; release measurements must use the normal renderer.');
}

const profile = release ? 'release' : 'debug';
const targetDir = process.env.CARGO_TARGET_DIR
  ? resolve(root, process.env.CARGO_TARGET_DIR)
  : defaultTarget;
const binary = join(targetDir, profile, 'monitter-gpui-desktop');
const serverBinary = join(targetDir, profile, 'monitter-gpui-server');
const mcpBinary = join(targetDir, profile, 'monitter-mcp');
const manifest = join(root, 'desktop-gpui', 'Cargo.toml');
const icon = join(root, 'src-tauri', 'icons', 'icon.icns');
const version = '0.1.0';
const warmTarget = existsSync(binary) && existsSync(serverBinary);
checkBuildSpace(targetDir, {
  warmDebug: !release && warmTarget,
  warmRelease: release && warmTarget && process.env.MONITTER_GPUI_SUPERVISED_WARM_RELEASE === '1',
});
process.on('exit', () => {
  try { recordDisk('after-build', targetDir); }
  catch (error) { console.error(`Could not record build disk usage: ${error.message}`); }
});

const cargoArgs = ['build', '--manifest-path', manifest, '--locked', '--bins', '--jobs', String(jobs)];
if (release) cargoArgs.push('--release');
const features = [visualExport && 'visual-export', performanceProfiling && 'performance-profiling'].filter(Boolean);
if (features.length) cargoArgs.push('--features', features.join(','));
let sourceCommit = null;
let sourceDirty = null;
try {
  sourceCommit = execFileSync('git', ['rev-parse', 'HEAD'], { cwd: root, encoding: 'utf8' }).trim();
  sourceDirty = execFileSync('git', ['status', '--porcelain', '--untracked-files=normal'], { cwd: root, encoding: 'utf8' }).trim().length > 0;
} catch { /* Source archives can be built without Git metadata. */ }
console.log(`Building experimental GPUI desktop (${profile}, ${jobs} jobs).`);
console.log('This is separate from the Tauri build:mac artifact and will not install or launch either app.');
if (process.platform === 'linux') {
  buildLinuxBrowser(root, targetDir, profile, jobs);
  buildLinuxTray(root, targetDir, profile, jobs);
}
const cargoStatus = runCargo(cargoArgs, { cwd: root });
if (cargoStatus !== 0) throw new Error(`GPUI cargo build failed with exit status ${cargoStatus}; no app bundle was staged.`);

if (!existsSync(binary)) throw new Error(`Cargo succeeded but the GPUI executable is missing: ${binary}`);
if (!existsSync(serverBinary)) throw new Error(`Cargo succeeded but the GPUI server is missing: ${serverBinary}`);
if (!existsSync(mcpBinary)) throw new Error(`Cargo succeeded but the MCP bridge is missing: ${mcpBinary}`);
if (process.platform === 'linux') {
  const freehandLauncher = packageFreehandAcp(root, dirname(binary));
  const webBuild = join(root, 'build');
  if (existsSync(join(webBuild, 'index.html'))) {
    publishLanWeb(webBuild, join(lanProfile(), 'lan-web'));
  } else {
    console.warn('LAN client assets are absent. Run npm run build before enabling LAN access.');
  }
  const artifacts = join(root, 'artifacts', 'gpui', profile);
  mkdirSync(artifacts, { recursive: true });
  writeFileSync(join(artifacts, 'latest.json'), `${JSON.stringify({ app: binary, serverApp: serverBinary, freehandLauncher, mcpBridge: mcpBinary, browserHelper: join(targetDir, profile, 'monitter-native-browser'), trayHelper: join(targetDir, profile, 'monitter-tray'), profile, platform: 'linux', visualExport, performanceProfiling, sourceCommit, sourceDirty, builtAt: new Date().toISOString() }, null, 2)}\n`);
  console.log(`Built Linux GUI: ${binary}`);
  console.log(`Built independent Linux backend: ${serverBinary}`);
  process.exit(0);
}

// The pinned Phonon macOS binary target is arm64-only and requires macOS 15.
// Preserve desktop packaging on unsupported hosts without shipping a stale helper.
const macVersion = execFileSync('/usr/bin/sw_vers', ['-productVersion'], { encoding: 'utf8' }).trim();
const macMajor = Number(macVersion.split('.')[0]);
if (!Number.isInteger(macMajor) || macMajor < 1) throw new Error(`Cannot determine macOS version: ${macVersion}`);
const voiceSupported = process.arch === 'arm64' && macMajor >= 15;
const voiceUnavailableReason = voiceSupported ? null : 'Local voice requires Apple silicon and macOS 15 or later.';
const voicePackage = join(root, 'desktop-gpui', 'native-voice');
const voiceBuild = join(voicePackage, '.build', profile);
const voiceHelper = join(voiceBuild, 'monitter-native-voice');
const voiceResources = join(voiceBuild, 'FluidAudio_LuxTtsG2pResources.bundle');
if (voiceSupported) {
  console.log(`Building pinned native voice helper with SwiftPM (${profile}).`);
  execFileSync('/usr/bin/xcrun', ['swift', 'build', '--package-path', voicePackage, '--configuration', profile, '--disable-automatic-resolution', '--jobs', String(jobs)], { cwd: root, stdio: 'inherit' });
  if (!existsSync(voiceHelper) || !existsSync(voiceResources)) throw new Error('Swift build did not produce the native voice helper and its resource bundle.');
  const voiceArchitectures = execFileSync('/usr/bin/lipo', ['-archs', voiceHelper], { encoding: 'utf8' }).trim().split(/\s+/);
  if (!voiceArchitectures.includes('arm64')) throw new Error('The native voice helper is missing its arm64 architecture.');
} else {
  console.warn(`${voiceUnavailableReason} Packaging the desktop without local voice.`);
}

if (!existsSync(icon)) throw new Error(`The app icon is missing: ${icon}`);

const artifacts = join(root, 'artifacts', 'gpui', profile);
mkdirSync(artifacts, { recursive: true });
const staging = mkdtempSync(join(artifacts, '.Monitter-GPUI-'));
const app = join(staging, 'Monitter GPUI.app');
const contents = join(app, 'Contents');
const executableDir = join(contents, 'MacOS');
const resources = join(contents, 'Resources');
mkdirSync(executableDir, { recursive: true });
mkdirSync(resources, { recursive: true });
copyFileSync(binary, join(executableDir, 'monitter-gpui-desktop'));
copyFileSync(mcpBinary, join(executableDir, 'monitter-mcp'));
if (voiceSupported) {
  copyFileSync(voiceHelper, join(executableDir, 'monitter-native-voice'));
  // Bundle.module resolves either app resources or the executable directory.
  for (const destination of [resources, executableDir]) {
    cpSync(voiceResources, join(destination, 'FluidAudio_LuxTtsG2pResources.bundle'), { recursive: true });
  }
  const notices = join(resources, 'licenses', 'native-voice');
  const fluid = join(voicePackage, '.build', 'checkouts', 'FluidAudio');
  const phonon = join(voicePackage, '.build', 'checkouts', 'xn-ptts');
  const requiredNotices = [join(fluid, 'LICENSE'), join(fluid, 'ThirdPartyLicenses'), join(phonon, 'LICENSE-APACHE'), join(phonon, 'LICENSE-MIT')];
  for (const notice of requiredNotices) {
    if (!existsSync(notice)) throw new Error(`Native voice license notice is missing: ${notice}`);
  }
  mkdirSync(join(notices, 'FluidAudio'), { recursive: true });
  mkdirSync(join(notices, 'xn-ptts'), { recursive: true });
  copyFileSync(join(fluid, 'LICENSE'), join(notices, 'FluidAudio', 'LICENSE'));
  cpSync(join(fluid, 'ThirdPartyLicenses'), join(notices, 'FluidAudio', 'ThirdPartyLicenses'), { recursive: true });
  for (const name of ['LICENSE-APACHE', 'LICENSE-MIT']) copyFileSync(join(phonon, name), join(notices, 'xn-ptts', name));
}
copyFileSync(icon, join(resources, 'AppIcon.icns'));
const lanWeb = join(root, 'build');
const lanAssets = existsSync(join(lanWeb, 'index.html'));
if (lanAssets) {
  // Worktrees may share the web build through a symlink; bundles must own it.
  cpSync(realpathSync(lanWeb), join(resources, 'lan-web'), { recursive: true });
} else {
  console.warn('LAN client assets are absent. Build the web client before testing native LAN access.');
}
// Font bytes are embedded in the executable; redistribute their notices too.
const fontNotices = join(resources, 'licenses', 'ibm-plex');
mkdirSync(fontNotices, { recursive: true });
for (const notice of ['IBM-Plex-Sans-LICENSE.txt', 'IBM-Plex-Mono-LICENSE.txt', 'SOURCE.txt']) {
  copyFileSync(join(root, 'desktop-gpui', 'assets', 'fonts', notice), join(fontNotices, notice));
}
const brandingNotices = join(resources, 'licenses', 'branding');
mkdirSync(brandingNotices, { recursive: true });
copyFileSync(
  join(root, 'desktop-gpui', 'assets', 'branding', 'LICENSE-LOBEHUB.txt'),
  join(brandingNotices, 'LICENSE-LOBEHUB.txt'),
);
writeFileSync(join(contents, 'Info.plist'), `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>monitter-gpui-desktop</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundleIdentifier</key><string>com.monitter.gpui.experimental</string>
  <key>CFBundleName</key><string>Monitter</string>
  <key>CFBundleDisplayName</key><string>Monitter</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${version}</string>
  <key>CFBundleVersion</key><string>${version}</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>Use the microphone for local dictation and voice conversation.</string>
  <key>NSPrincipalClass</key><string>NSApplication</string>
</dict>
</plist>
`);

// The server is a separate menu-bar application. GUI updates never replace
// or signal an already running server; each build keeps both signed bundles.
if (!existsSync(serverBinary)) throw new Error(`Backend server executable is missing: ${serverBinary}`);
const serverApp = join(staging, 'Monitter GPUI Server.app');
const serverContents = join(serverApp, 'Contents');
mkdirSync(join(serverContents, 'MacOS'), { recursive: true });
mkdirSync(join(serverContents, 'Resources'), { recursive: true });
copyFileSync(serverBinary, join(serverContents, 'MacOS', 'monitter-gpui-server'));
copyFileSync(mcpBinary, join(serverContents, 'MacOS', 'monitter-mcp'));
copyFileSync(icon, join(serverContents, 'Resources', 'AppIcon.icns'));
if (lanAssets) cpSync(realpathSync(lanWeb), join(serverContents, 'Resources', 'lan-web'), { recursive: true });
writeFileSync(join(serverContents, 'Info.plist'), `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>monitter-gpui-server</string>
<key>CFBundleIconFile</key><string>AppIcon</string>
<key>CFBundleIdentifier</key><string>com.monitter.gpui.experimental.server</string>
<key>CFBundleName</key><string>Monitter GPUI Server</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>${version}</string>
<key>CFBundleVersion</key><string>${version}</string>
<key>LSUIElement</key><true/>
<key>NSPrincipalClass</key><string>NSApplication</string>
</dict></plist>
`);
execFileSync('/usr/bin/codesign', ['--force', '--deep', '--sign', '-', serverApp], { stdio: 'inherit' });
execFileSync('/usr/bin/codesign', ['--verify', '--deep', '--strict', serverApp], { stdio: 'inherit' });

execFileSync('/usr/bin/codesign', ['--force', '--deep', '--sign', '-', app], { stdio: 'inherit' });
execFileSync('/usr/bin/codesign', ['--verify', '--deep', '--strict', app], { stdio: 'inherit' });

// A preview may still be running from an earlier bundle. Keep every new build
// separate; launch/restart is an explicit later step, never a packaging side effect.
const buildDir = join(artifacts, `build-${Date.now()}`);
mkdirSync(buildDir, { recursive: true });
const output = join(buildDir, 'Monitter GPUI.app');
renameSync(app, output);
const serverOutput = join(buildDir, 'Monitter GPUI Server.app');
renameSync(serverApp, serverOutput);
rmSync(staging, { recursive: true, force: true });
const latestPath = join(artifacts, 'latest.json');
const latestTemporaryPath = join(artifacts, `.latest-${process.pid}-${Date.now()}.json`);
const buildMetadata = {
  app: output, serverApp: serverOutput, profile, visualExport, performanceProfiling, lanAssets, sourceCommit, sourceDirty,
  nativeVoice: { included: voiceSupported, unavailableReason: voiceUnavailableReason },
  desktopSha256: createHash('sha256').update(readFileSync(join(output, 'Contents', 'MacOS', 'monitter-gpui-desktop'))).digest('hex'),
  builtAt: new Date().toISOString(),
};
writeFileSync(join(buildDir, 'build.json'), `${JSON.stringify(buildMetadata, null, 2)}\n`, { flag: 'wx' });
writeFileSync(latestTemporaryPath, `${JSON.stringify(buildMetadata, null, 2)}\n`, { flag: 'wx' });
renameSync(latestTemporaryPath, latestPath);
console.log(`Packaged experimental GPUI app: ${output}`);
console.log(`Packaged persistent GPUI server: ${serverOutput}`);
