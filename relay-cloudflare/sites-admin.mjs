// Offline provisioning helper. Only domain verification makes network calls (DNS).
import { createHmac } from 'node:crypto';
import { resolveTxt } from 'node:dns/promises';
import { writeFile } from 'node:fs/promises';
import { pathToFileURL } from 'node:url';

const checkId = id => {
  if (!/^[a-f0-9]{64}$/.test(id)) throw Error('Expected the 64-character publisher ID from Sites.');
};

export function publisherToken(secret, id) {
  checkId(id);
  if (!secret || secret.length < 32) throw Error('Set a high-entropy SITES_PUBLISH_TOKEN of at least 32 characters.');
  return createHmac('sha256', secret).update('monitter-sites-v1/' + id).digest('hex');
}

export async function verifyHost(input, id, resolve = resolveTxt) {
  checkId(id);
  const host = input.toLowerCase();
  const labels = host.split('.');
  if (host.length > 253 || labels.length < 3 || !labels.every(label =>
    /^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$/.test(label)) ||
    !/[a-z]/.test(labels.at(-1)) || ['api.monitter.com', 's.monitter.com', 'share.monitter.com'].includes(host)) {
    throw Error('Enter a dedicated subdomain such as share.example.com.');
  }
  const records = (await resolve('_monitter.' + host + '.')).map(chunks => chunks.join(''));
  if (records.length !== 1 || records[0] !== id) {
    throw Error('Expected one _monitter TXT record containing the exact publisher ID.');
  }
  return { [host]: id };
}

async function main([command, value, arg]) {
  if (command === 'verify' && value && arg) {
    console.log(JSON.stringify(await verifyHost(value, arg)));
  } else if (command === 'issue' && value && arg) {
    const token = publisherToken(process.env.SITES_PUBLISH_TOKEN, value);
    await writeFile(arg, JSON.stringify({ token }) + '\n', { mode: 0o600, flag: 'wx' });
    console.log('Created a new private relay configuration. Deliver it securely to this publisher.');
  } else {
    throw Error('Expected verify <hostname> <publisher-id> or issue <publisher-id> <new-private-file>.');
  }
}
if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main(process.argv.slice(2)).catch(error => { console.error(error.message); process.exitCode = 1; });
}
