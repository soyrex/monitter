// Build the session tray beside the persistent Linux backend.
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, renameSync, rmSync } from 'node:fs';
import { join } from 'node:path';

export function buildLinuxTray(root, targetDir, profile, jobs = 2) {
  const buildDir = join(targetDir, 'native-tray', profile);
  mkdirSync(buildDir, { recursive: true });
  try {
    execFileSync('qmake6', [join(root, 'desktop-gpui/native-tray/tray.pro'),
      profile === 'release' ? 'CONFIG+=release' : 'CONFIG+=debug'], { cwd: buildDir, stdio: 'inherit' });
    execFileSync('make', ['-j', String(jobs)], { cwd: buildDir, stdio: 'inherit' });
  } catch (error) {
    throw new Error('Linux tray helper build failed. Install qt6-base, then retry.', { cause: error });
  }
  const destination = join(targetDir, profile, 'monitter-tray');
  mkdirSync(join(targetDir, profile), { recursive: true });
  const staged = join(targetDir, profile, `.monitter-tray-${process.pid}`);
  try {
    copyFileSync(join(buildDir, 'monitter-tray'), staged);
    renameSync(staged, destination);
  } finally {
    rmSync(staged, { force: true });
  }
  return destination;
}
