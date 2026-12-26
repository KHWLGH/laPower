/*!
 * SPDX-FileCopyrightText: 2026 KHWLGH
 * SPDX-License-Identifier: GPL-3.0-only
 * For original project contributions; see COPYRIGHT.
 */
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { SeriesBuckets } from '../src/chart-buckets.js';
import { ExactExtremaIndex } from '../src/chart-extrema.js';
import { captureRangeStatsSnapshot, computeRangeStatsSync } from '../src/range-stats.js';
import { emptyChartColumns } from '../src/state.js';
import { environment, options, provenance, quantiles, ROOT, readJson, saveJson, sha256 } from './common.mjs';
import { main as core, referenceEnergy } from './core.mjs';
import { canonicalBytes, fixture, fixtureBytes, SIZES, segmentsFixture } from './fixtures.mjs';

const windowBench = process.argv[2] === '--window';
const config = windowBench
  ? options(process.argv.slice(3), { output: '', rapid: false, append: false })
  : options(process.argv.slice(2), { output: 'bench/results/gpui.json', reference: '' });
const before = await provenance();
const host = environment();
const rust = execFileSync('rustc', ['--version'], { encoding: 'utf8' }).trim();
const features = windowBench ? ['--features', 'bench-window'] : [];
const build = execFileSync(
  'cargo',
  ['build', '--release', '--locked', '-p', 'lapower', '--example', 'gpui-bench', ...features, '--message-format=json'],
  { cwd: ROOT, encoding: 'utf8', maxBuffer: 32 << 20, stdio: ['ignore', 'pipe', 'inherit'] },
);
const runner = build
  .trim()
  .split('\n')
  .map(JSON.parse)
  .find((m) => m.target?.name === 'gpui-bench' && m.executable);
assert.ok(runner, 'missing GPUI benchmark executable');
async function verifySources() {
  const after = await provenance();
  assert.deepEqual(after.files, before.files, 'source or benchmark changed while benchmarking');
}

if (windowBench) {
  const output = resolve(
    ROOT,
    config.output || (config.append ? 'bench/results/gpui-window-append.json' : 'bench/results/gpui-window.json'),
  );
  const flags = ['--window', '--output', output];
  if (config.rapid) flags.push('--rapid');
  if (config.append) flags.push('--append');
  execFileSync(runner.executable, flags, { cwd: ROOT, stdio: 'inherit' });
  const result = await readJson(output);
  assert.equal(result.results.length, config.rapid ? 28 : 24);
  assert.equal(result.append, config.append);
  assert.equal(result.rapid, config.rapid);
  await verifySources();
  await saveJson(output, {
    ...result,
    environment: { ...host, clock: 'Rust Instant, milliseconds' },
    rust,
    source: before,
    sourceStable: true,
  });
  console.log({ output, sourceStable: true });
  process.exit(0);
}

const baseline = await readJson('bench/baselines/core.json');
const original = config.reference
  ? await readJson(config.reference)
  : await core(['--output', 'bench/results/gpui-reference.json']);
assert.ok(original.sourceStable);
for (const field of ['cpu', 'logicalCpus', 'arch', 'platform', 'osRelease', 'node', 'v8']) {
  assert.equal(host[field], original.environment[field], 'reference host mismatch: ' + field);
}
for (const file of [
  'src/measurement.js',
  'src/range-stats.js',
  'src/state.js',
  'src/chart-buckets.js',
  'src/chart-extrema.js',
  'bench/core.mjs',
  'bench/fixtures.mjs',
]) {
  assert.equal(before.files[file], original.provenanceBefore.files[file], file);
}
const { warmup, runs, passes } = original.config;
assert.deepEqual([warmup, runs, passes], [5, 20, 3]);

function measure(operation) {
  const times = [];
  let value;
  for (let p = 0; p < passes; p++) {
    const samples = [];
    for (let i = -warmup; i < runs; i++) {
      const start = performance.now();
      value = operation();
      if (i >= 0) samples.push(performance.now() - start);
    }
    times.push(samples);
  }
  return { times, value };
}

// Indexed by-X geometry is what the original UI actually displays. Its cold
// stripe rebuild and cached flatten timings measure different work.
function byX(f) {
  const index = new ExactExtremaIndex();
  index.sync(f.ys, f.size);
  const buckets = new SeriesBuckets();
  return measure(() => {
    buckets.rebuildByX(f.x, f.ys, 0, f.size, 0, f.x.at(-1), 1200, index);
    return buckets.flatten().channels;
  });
}

// Same inclusive crop as phase3.mjs. Both sides start from a fixed snapshot
// with the recorded 10 ms interval and no separate magnitude correction.
function rangeStats(f, segments) {
  const columns = emptyChartColumns(1);
  columns.x.set(f.x);
  for (const [i, key] of ['voltage', 'current', 'power', 'temp'].entries()) columns[key].set(f.ys[i]);
  columns.recordingSegments.set(segments);
  columns.currentMagnitudes.set(new Float64Array(f.size).fill(NaN));
  columns.sampleIntervals.set(new Float64Array(f.size).fill(10));
  const snapshot = captureRangeStatsSnapshot(columns, 7, f.size - 8, 2);
  return measure(() => computeRangeStatsSync(snapshot));
}

function summarize(samples) {
  const stats = samples.map(quantiles);
  const median = (key) => quantiles(stats.map((pass) => pass[key])).p50;
  return { p50: median('p50'), p95: median('p95'), rawMs: samples };
}

const results = [];
for (const n of SIZES) {
  const f = fixture(n);
  const segments = segmentsFixture(n);
  const bytes = fixtureBytes(f);
  const boundaries = canonicalBytes([segments]);
  const old = original.passes.map((p) => p.cases.find((c) => c.size === n));
  for (const ref of old) {
    assert.ok(ref.correctness.passed);
    assert.equal(sha256(bytes), ref.correctness.inputSha256);
    assert.equal(sha256(boundaries), ref.correctness.segmentsSha256);
  }
  const geometry = byX(f);
  const stats = rangeStats(f, segments);
  const native = JSON.parse(
    execFileSync(runner.executable, {
      input: Buffer.concat([bytes, boundaries]),
      maxBuffer: 16 << 20,
      encoding: 'utf8',
    }),
  );
  assert.deepEqual(native.energy, referenceEnergy(f.x, f.ys[1], f.ys[2], 3600, 7, n - 2));
  assert.deepEqual(native.segmented, referenceEnergy(f.x, f.ys[1], f.ys[2], 3600, 7, n - 2, segments));
  assert.deepEqual(native.stats.energy, { wh: stats.value.wh, mah: stats.value.mah });
  for (const [i, suffix] of ['V', 'C', 'P', 'T'].entries()) {
    for (const key of ['min', 'max', 'count', 'sum']) {
      assert.equal(native.stats.signals[i][key], stats.value[key + suffix], suffix + '.' + key);
    }
  }
  for (const [i, channel] of geometry.value.entries()) {
    for (const key of ['indices', 'connect']) assert.deepEqual(native.geometry[i][key], Array.from(channel[key]));
  }
  const paired = { 'projection.byX': geometry.times, rangeStats: stats.times };
  const metrics = Object.keys(native.passes[0]).map((name) => {
    const times = paired[name] ?? old.map((c) => c.metrics.find((m) => m.name === name).rawMs);
    const web = summarize(times);
    const gpui = summarize(native.passes.map((p) => p[name]));
    const historical = baseline.ops[name + '@' + n] ?? null;
    return { name, web, gpui, historical, speedup: web.p50 / gpui.p50 };
  });
  results.push({
    n,
    metrics,
    recordingBytes: native.recordingBytes,
    vertices: native.geometry.map((g) => g.indices.length),
    inputSha256: sha256(bytes),
    segmentsSha256: sha256(boundaries),
  });
}
await verifySources();
const output = await saveJson(config.output, {
  layer: 'CPU only, milliseconds. Indexed by-X projection includes vertices and gap flags. No device or window.',
  environment: { ...host, clock: 'Node performance.now and Rust Instant, milliseconds' },
  rust,
  warmup,
  runs,
  passes,
  source: before,
  sourceStable: true,
  reference: config.reference || original.config.output,
  results,
});
console.table(
  results.flatMap(({ n, metrics }) =>
    metrics.map(({ name, web, gpui, historical, speedup }) => ({
      n,
      name,
      'old p50': web.p50.toFixed(4),
      'GPUI p50': gpui.p50.toFixed(4),
      'GPUI p95': gpui.p95.toFixed(4),
      'historical p50': historical?.p50,
      speedup: speedup.toFixed(2),
    })),
  ),
);
console.log({ output, golden: 'passed' });
