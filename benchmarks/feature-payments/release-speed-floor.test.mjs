import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { floors, judge, releaseSpeedFloor } from './release-speed-floor.mjs';

const spec = `| Layout | Payment | Best median | Source |
|---|---|---:|---|
| Six validators, beside the proxy | Normal (L1) | 2.00 s (five samples) | test |
| Same | FastPay (APPLY) | 0.50 s (five samples) | test |
| 25 validators, one per machine | Normal (L1) | 4.00 s (50 samples) | test |
`;
const meta = { validators: 6, machines: 'separate' };

function payments(step, wait_ms, count = 50) {
  return Array.from({ length: count }, (_, i) => ({ step, setup: false, id: step + i, wait_ms, accepted: true,
    ...(step === 'fast-payment' && { quorum: 5, anchor_height_bound: 9 }) }));
}

function run(t, samples, info = {}, state = {}) {
  const dir = mkdtempSync(join(tmpdir(), 'speed-floor-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  writeFileSync(join(dir, 'state.json'), JSON.stringify({ rows: samples.length, pending: null, ...state }));
  writeFileSync(join(dir, 'samples.jsonl'), samples.map(row => JSON.stringify(row) + '\n').join(''));
  writeFileSync(join(dir, 'measurements.jsonl'), JSON.stringify({ ...meta, ...info }) + '\n');
  return dir;
}

const normal = payments('normal-payment', 1000);
const fast = payments('fast-payment', 400);
const verdict = dir => releaseSpeedFloor(spec, 'beside the proxy', dir);

test('release_speed_floor passes at 120% of the best median and fails above it', t => {
  assert.equal(verdict(run(t, [...payments('normal-payment', 2400), ...payments('fast-payment', 600)])).pass, true);
  const slow = verdict(run(t, [...payments('normal-payment', 2400.1), ...fast]));
  assert.equal(slow.pass, false);
  assert.deepEqual(slow.results.map(r => r.problems), [['median is above the limit'], []]);
});

test('needs 50 different payments of both types', t => {
  assert.deepEqual(verdict(run(t, normal)).results.map(r => r.problems), [[], ['needs 50 different payments']]);
  const repeated = normal.with(49, { ...normal[0], wait_ms: 1 });
  const result = verdict(run(t, [...repeated, ...fast]));
  assert.equal(result.results[0].payments, 49);
  assert.equal(result.pass, false);
  assert.equal(judge([{ ...normal[0], wait_ms: 5000 }, normal[0]], 'normal-payment', 2000).median_ms, 5000);
  const setup = normal.with(49, { ...normal[49], setup: true });
  assert.equal(verdict(run(t, [...setup, ...fast])).pass, false);
});

test('fails on a payment that failed, has no time or was not seen in a block', t => {
  const good = [...normal, ...fast];
  assert.equal(verdict(run(t, good)).pass, true);
  const refused = { ...normal[0], id: 'x', accepted: false };
  assert.equal(verdict(run(t, [...good, refused])).pass, false);
  assert.equal(verdict(run(t, [...good, { ...normal[0], id: 'x', wait_ms: null }])).pass, false);
  assert.equal(verdict(run(t, [...good, { ...fast[0], id: 'x', anchor_height_bound: undefined }])).pass, false);
  assert.equal(verdict(run(t, [...good, { ...normal[0], id: undefined }])).results[0].payments, 50);
  assert.equal(verdict(run(t, [...normal.with(0, { ...normal[0], wait_ms: -1 }), ...fast])).pass, false);
  assert.throws(() => verdict(run(t, good, {}, { rows: 101 })), /does not match state.json/);
});

test('an unfinished run fails and still shows its medians', t => {
  const cycle = ['into-fastpay', 'out-of-fastpay'].map(step => ({ ...fast[0], step, id: step }));
  const good = [...normal, ...fast, ...cycle];
  assert.equal(verdict(run(t, good)).pass, true);
  for (const result of [verdict(run(t, good.slice(0, -1))),
    verdict(run(t, good.with(-1, { ...cycle[1], anchor_height_bound: undefined }))),
    verdict(run(t, good.with(-2, { ...cycle[0], wait_ms: null }))),
    verdict(run(t, good, {}, { rows: 101, pending: { step: 'into-fastpay', id: 'x' } }))]) {
    assert.equal(result.pass, false);
    assert.equal(result.problems.length, 1);
    assert.deepEqual(result.results.map(r => r.median_ms), [1000, 400]);
  }
});

test('refuses a run on another layout', t => {
  const dir = run(t, normal);
  assert.throws(() => verdict(run(t, normal, { validators: 25 })), /25 validators, the layout has 6/);
  assert.throws(() => verdict(run(t, normal, { machines: 'one machine' })), /this run used one/);
  for (const text of ['', 'validators', 'nowhere']) {
    assert.throws(() => releaseSpeedFloor(spec, text, dir), /--layout must match one of/);
  }
  const wide = releaseSpeedFloor(spec, 'one per machine', run(t, [...normal, ...fast], { validators: 25 }));
  assert.deepEqual(wide.results.map(r => r.problems), [[], ['no row in the R4 table for this layout']]);
});

test('reads the R4 table and refuses a row it does not understand', () => {
  assert.ok(floors(readFileSync(new URL('../../docs/specs/payment-latency-v1.md', import.meta.url), 'utf8')).length >= 4);
  assert.deepEqual(floors(spec).map(row => [row.validators, row.step, row.best_ms]),
    [[6, 'normal-payment', 2000], [6, 'fast-payment', 500], [25, 'normal-payment', 4000]]);
  assert.deepEqual(floors(spec.replaceAll('\n', '\r\n')), floors(spec));
  assert.throws(() => floors(spec.replace('4.00 s', 'fast')), /Cannot read this R4 table row/);
  assert.throws(() => floors(spec.replace('FastPay (APPLY)', 'FastPay (CERT)')), /Cannot read this R4 table row/);
  assert.throws(() => floors(spec + '| Same | Normal (L1) | 3.00 s | test |\n'), /Two R4 table rows/);
  assert.throws(() => floors('no table'), /not found/);
});

test('gets the published medians from the saved samples', () => {
  const saved = name => readFileSync(new URL(`./results/${name}/samples.jsonl`, import.meta.url), 'utf8')
    .trim().split('\n').map(line => JSON.parse(line));
  assert.equal(judge(saved('2026-12-17/live-fastpay'), 'fast-payment', 290).median_ms, 1076.6);
  const both = saved('2026-12-22/spread-25-payment-speed').filter(row => row.phase.startsWith('BOTH'));
  assert.equal((judge(both, 'normal-payment', 4450).median_ms / 1000).toFixed(2), '4.45');
});

test('the command exits 0 on a pass and 1 otherwise', t => {
  const script = fileURLToPath(new URL('./release-speed-floor.mjs', import.meta.url));
  const command = (...dirs) => spawnSync(process.execPath, [script, '--layout', 'on the proxy host', ...dirs], { encoding: 'utf8' });
  const quick = payments('normal-payment', 1);
  const good = run(t, [...quick, ...payments('fast-payment', 1)]);
  const pass = command(good);
  assert.equal(pass.status, 0, pass.stderr);
  assert.match(pass.stdout, /Not checked: the settings.*\nPASS\n$/);
  const dir = run(t, quick);
  const fail = command(dir);
  assert.equal(fail.status, 1);
  assert.match(fail.stdout, /normal-payment: 50 payments.*: ok\nfast-payment: 0 payments.*needs 50.*\n.*\nFAIL\n$/);
  for (const dirs of [[], [good, dir], [join(dir, 'missing')]]) assert.equal(command(...dirs).status, 1);
});
