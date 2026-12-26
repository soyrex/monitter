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

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    checkOpenUI();
    console.log('OpenUI bundler ready.');
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
