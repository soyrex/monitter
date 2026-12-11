import { chmodSync, copyFileSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';

export function packageFreehandAcp(root, binaryDir) {
  const src = join(root, 'scripts', 'freehand-acp');
  const dest = join(binaryDir, 'freehand-acp');
  mkdirSync(dest, { recursive: true });
  copyFileSync(join(src, 'freehand'), join(dest, 'adapter.py'));
  const launcher = join(dest, 'freehand');
  copyFileSync(join(src, 'launch.py'), launcher);
  chmodSync(launcher, 0o755);
  return launcher;
}
