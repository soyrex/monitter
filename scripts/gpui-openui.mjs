import { createRequire } from 'node:module';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const desktop = fileURLToPath(new URL('../desktop-gpui/', import.meta.url));

// Match the build script's module resolution, including a working hoisted
// install. Resolving package.json alone misses wrong-platform binaries.
export function checkOpenUI(directory = desktop) {
  const bundle = join(directory, 'openui', 'bundle.mjs');
  try {
    createRequire(bundle)('esbuild').transformSync('export {};');
  } catch (error) {
    throw new Error(`OpenUI bundler unavailable for ${bundle}: ${error.message}\nRun npm ci --ignore-scripts --prefix desktop-gpui/openui in this worktree before compiling.`);
  }
}

export function needsOpenUI(args, cwd) {
  const end = args.indexOf('--');
  const flags = args.slice(0, end === -1 ? args.length : end);
  if (!['check', 'build', 'test', 'run', 'clippy'].includes(flags[0])) return false;
  if (flags.some(arg => ['--help', '-h', '--version', '-V'].includes(arg))) return false;
  const index = flags.indexOf('--manifest-path');
  const manifest = index === -1
    ? flags.find(arg => arg.startsWith('--manifest-path='))?.slice('--manifest-path='.length)
    : flags[index + 1];
  return resolve(cwd, manifest || 'Cargo.toml') === join(desktop, 'Cargo.toml');
}
