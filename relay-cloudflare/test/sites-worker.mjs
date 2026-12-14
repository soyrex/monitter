import { build } from 'esbuild';
import { Miniflare, convertV4MiniflareOptions } from 'miniflare';
import { fileURLToPath } from 'node:url';
import { readFile } from 'node:fs/promises';

// Keep the incoming Host header for custom-domain tests. Wrangler's dev
// server otherwise infers the first configured production route as origin.
export async function localSites(port, token, hosts) {
  const root = fileURLToPath(new URL('../', import.meta.url));
  const config = JSON.parse(await readFile(root + 'wrangler.jsonc', 'utf8'));
  const { outputFiles } = await build({
    tsconfig: root + 'tsconfig.json', entryPoints: [root + config.main], bundle: true, format: 'esm',
    external: ['cloudflare:*'], write: false,
  });
  const worker = new Miniflare(convertV4MiniflareOptions({ cf: false, logRequests: false,
    host: '127.0.0.1', port, modules: true, script: outputFiles[0].text,
    compatibilityDate: config.compatibility_date,
    durableObjects: Object.fromEntries(config.durable_objects.bindings.map(binding =>
      [binding.name, { className: binding.class_name, useSQLite: true }])),
    bindings: {
      SITES_PUBLISH_TOKEN: token, SITES_HOST: '127.0.0.1',
      SITES_CUSTOM_HOSTS: JSON.stringify(hosts),
    },
  }));
  try {
    await worker.ready;
    return worker;
  } catch (error) {
    await worker.dispose();
    throw error;
  }
}
