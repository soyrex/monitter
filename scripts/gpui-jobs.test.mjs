import assert from 'node:assert/strict';
import test from 'node:test';
import { defaultJobs, packagingJobs } from './gpui-toolchain.mjs';

test('reduce background competition on a single CPU or low available memory', () => {
  const GiB = 1024 ** 2; // KiB
  assert.equal(defaultJobs(1, 16 * GiB), 1);
  assert.equal(defaultJobs(8, 4 * GiB - 1), 1);
  assert.equal(defaultJobs(8, 4 * GiB), 2);
  assert.equal(defaultJobs(64, 128 * GiB), 2);
  assert.equal(defaultJobs(8, NaN), 2);
});

test('packaging honors a one-job environment and explicit --jobs takes priority', () => {
  assert.equal(packagingJobs(undefined, { CARGO_BUILD_JOBS: '1' }), 1);
  assert.equal(packagingJobs(4, { CARGO_BUILD_JOBS: '1' }), 4);
  assert.ok(packagingJobs(undefined, { CARGO_BUILD_JOBS: '16' }) <= 2);
});
