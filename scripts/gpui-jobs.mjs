import { availableParallelism } from 'node:os';
import { readFileSync } from 'node:fs';

function availableKiB() {
  if (process.platform !== 'linux') return undefined;
  try {
    const info = readFileSync('/proc/meminfo', 'utf8');
    return Number(/^MemAvailable:\s+(\d+) kB$/m.exec(info)?.[1]);
  } catch {
    return undefined;
  }
}

// A large rustc process can use multiple GiB. Keep the existing two-job
// ceiling but avoid starting a second one on a constrained development host.
export function defaultJobs(cpus = availableParallelism(), memoryKiB = availableKiB()) {
  return cpus < 2 || memoryKiB < 4 * 1024 ** 2 ? 1 : 2;
}

export function packagingJobs(explicit, env = process.env) {
  if (explicit !== undefined) return explicit;
  // Packaging also passes this to SwiftPM. Honor a tighter Cargo budget
  // without turning a machine-wide high setting into an opt-in to more work.
  if (Number(env.CARGO_BUILD_JOBS) === 1) return 1;
  return defaultJobs();
}
