// Checks part 2 of rule R4 in docs/specs/payment-latency-v1.md against the
// output directory of benchmarks/feature-payments/run.
import { readFileSync, realpathSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { parseArgs } from 'node:util';

const SPEC = fileURLToPath(new URL('../../docs/specs/payment-latency-v1.md', import.meta.url));
const HEADER = '| Layout | Payment | Best median | Source |';
const STEPS = { 'Normal (L1)': 'normal-payment', 'FastPay (APPLY)': 'fast-payment' };
const PAYMENTS = 50;
const usage = `Usage: node benchmarks/feature-payments/release-speed-floor.mjs --layout TEXT RUN_DIR
TEXT is any part of one layout name in the R4 table.
RUN_DIR is the --out directory of benchmarks/feature-payments/run.\n`;

class Failure extends Error {}

function check(ok, message) {
  if (!ok) throw new Failure(message);
}

// The floors stay in the spec. A row this cannot read stops the check.
export function floors(markdown) {
  const lines = markdown.split(/\r?\n/);
  const start = lines.indexOf(HEADER);
  check(start >= 0, 'R4 table not found in the spec');
  const rows = [];
  for (const line of lines.slice(start + 2)) {
    if (!line.startsWith('|')) break;
    const [name, payment, best] = line.split('|').slice(1, 4).map(cell => cell.trim());
    const layout = name === 'Same' ? rows.at(-1)?.layout : name;
    const count = /^(Six|\d+) validators\b/.exec(layout)?.[1];
    const step = STEPS[payment];
    const seconds = Number(/^(\d+(?:\.\d+)?) s\b/.exec(best)?.[1]);
    check(count && step && seconds > 0, 'Cannot read this R4 table row: ' + line);
    check(!rows.some(row => row.layout === layout && row.step === step), 'Two R4 table rows for the same layout: ' + line);
    rows.push({ layout, validators: count === 'Six' ? 6 : Number(count), step, best_ms: Math.round(seconds * 1000) });
  }
  return rows;
}

function pickLayout(rows, text) {
  const names = [...new Set(rows.map(row => row.layout))];
  const found = names.filter(name => name.toLowerCase().includes(text.toLowerCase()));
  check(found.length === 1, '--layout must match one of:\n  ' + names.join('\n  '));
  return rows.filter(row => row.layout === found[0]);
}

function readRun(dir) {
  const jsonl = name => readFileSync(join(dir, name), 'utf8').split('\n').filter(Boolean).map(line => JSON.parse(line));
  const { pending, rows } = JSON.parse(readFileSync(join(dir, 'state.json'), 'utf8'));
  const samples = jsonl('samples.jsonl');
  check(pending || samples.length === rows, dir + ': samples.jsonl does not match state.json');
  // The runner keeps the release, network and validators equal within a directory.
  return { samples, pending, meta: jsonl('measurements.jsonl')[0] };
}

const timed = row => Number.isFinite(row.wait_ms) && row.wait_ms >= 0;

export function judge(samples, step, best_ms) {
  const rows = samples.filter(row => row.step === step && row.id && !row.setup);
  // A repeated ID is the same payment with its earlier receipt.
  const payments = [...new Map(rows.toReversed().map(row => [row.id, row])).values()];
  const waits = payments.filter(timed).map(row => row.wait_ms).sort((a, b) => a - b);
  const median_ms = waits[Math.ceil(waits.length / 2) - 1];
  const limit_ms = best_ms && best_ms * 12 / 10;
  const problems = [];
  if (payments.length < PAYMENTS) problems.push(`needs ${PAYMENTS} different payments`);
  if (!best_ms) problems.push('no row in the R4 table for this layout');
  else if (median_ms > limit_ms) problems.push('median is above the limit');
  return { step, payments: payments.length, median_ms, best_ms, limit_ms, problems };
}

export function releaseSpeedFloor(spec, layout, dir) {
  const rows = pickLayout(floors(spec), layout);
  const { samples, pending, meta } = readRun(dir);
  check(meta?.validators === rows[0].validators,
    `The run has ${meta?.validators} validators, the layout has ${rows[0].validators}`);
  check(meta.machines === 'separate', 'The R4 layouts use several machines, this run used one');
  const results = Object.values(STEPS).map(step =>
    judge(samples, step, rows.find(row => row.step === step)?.best_ms));
  const problems = samples.filter(row => row.accepted !== true).map(row => `failed ${row.step} ${row.id}`);
  // I8: recovered untimed sends cannot pass.
  problems.push(...samples.filter(row => row.accepted && !row.setup && !timed(row))
    .map(row => `without a time: ${row.step} ${row.id}`));
  problems.push(...samples.filter(row => row.accepted && row.quorum && !row.anchor_height_bound)
    .map(row => `not seen in a block: ${row.step} ${row.id}`));
  if (pending) problems.push(`unresolved ${pending.step} ${pending.id}. Resume this run`);
  const count = step => samples.filter(row => row.step === step).length;
  if (count('into-fastpay') !== count('out-of-fastpay')) problems.push('stopped before the last withdrawal');
  return { layout: rows[0].layout, meta, results, problems,
    pass: !problems.length && results.every(result => !result.problems.length) };
}

function report({ layout, meta, results, problems, pass }) {
  const ms = value => value === undefined ? 'none' : value + ' ms';
  return [
    `Layout: ${layout}`,
    `Source: ${meta.source}, release ${meta.release}, commit ${meta.commit}, network ${meta.network}`,
    ...results.map(r => `${r.step}: ${r.payments} payments, median ${ms(r.median_ms)}, best ${ms(r.best_ms)}, ` +
      `limit ${ms(r.limit_ms)}: ${r.problems.join(', ') || 'ok'}`),
    ...problems.map(problem => 'Run: ' + problem),
    'Not checked: the settings R4 wants read from the running processes',
    pass ? 'PASS' : 'FAIL',
  ].join('\n') + '\n';
}

function main() {
  const { values, positionals } = parseArgs({ allowPositionals: true,
    options: { layout: { type: 'string', default: '' }, help: { type: 'boolean' } } });
  if (values.help) return process.stdout.write(usage);
  check(positionals.length === 1, usage);
  const result = releaseSpeedFloor(readFileSync(SPEC, 'utf8'), values.layout, positionals[0]);
  process.stdout.write(report(result));
  if (!result.pass) process.exitCode = 1;
}

if (process.argv[1] && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) {
  try {
    main();
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
