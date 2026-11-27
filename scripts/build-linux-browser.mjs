// Build the offscreen Qt helper beside the Linux GUI, keeping native Wayland in GPUI.
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, renameSync, rmSync } from 'node:fs';
import { join } from 'node:path';

export function buildLinuxBrowser(root, targetDir, profile, jobs = 2) {
  const buildDir = join(targetDir, 'native-browser', profile);
  mkdirSync(buildDir, { recursive: true });
  try {
    execFileSync('qmake6', [join(root, 'desktop-gpui/native-browser/browser.pro'),
      profile === 'release' ? 'CONFIG+=release' : 'CONFIG+=debug'], { cwd: buildDir, stdio: 'inherit' });
    execFileSync('make', ['-j', String(jobs)], { cwd: buildDir, stdio: 'inherit' });
  } catch (error) {
    throw new Error('Linux browser helper build failed. Install qt6-base and qt6-webengine, then retry.', { cause: error });
  }
  const destination = join(targetDir, profile, 'monitter-native-browser');
  mkdirSync(join(targetDir, profile), { recursive: true });
  // Atomic replacement keeps a running helper's executable inode intact.
  const staged = join(targetDir, profile, `.monitter-native-browser-${process.pid}`);
  try {
    copyFileSync(join(buildDir, 'monitter-native-browser'), staged);
    renameSync(staged, destination);
  } finally {
    rmSync(staged, { force: true });
  }
  return destination;
}
