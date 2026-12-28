import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { check } from './rpc.mjs';

export const labels = {
  'normal-payment': 'Normal payment',
  'into-fastpay': 'Into FastPay',
  'fast-payment': 'FastPay payment',
  'out-of-fastpay': 'Out of FastPay',
};

function lines(rows) {
  return rows.map(row => JSON.stringify(row) + '\n').join('');
}

function replace(file, text) {
  const temp = file + '.tmp';
  writeFileSync(temp, text, { mode: 0o600, flush: true });
  renameSync(temp, file);
}

export function results(dir, identity, meta) {
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  const statePath = join(dir, 'state.json');
  const samplesPath = join(dir, 'samples.jsonl');
  const fingerprint = createHash('sha256').update(JSON.stringify([identity, meta])).digest('hex');
  const state = existsSync(statePath) ? JSON.parse(readFileSync(statePath)) :
    { fingerprint, next: 0, spent: 0, rows: 0, pending: null };
  check(state.fingerprint === fingerprint, 'Run settings or wallet pair changed');
  const samples = existsSync(samplesPath)
    ? readFileSync(samplesPath, 'utf8').split('\n').filter(Boolean).map(s => JSON.parse(s)) : [];
  function save() {
    replace(statePath, JSON.stringify(state) + '\n');
  }
  function advance(row) {
    if (!row.setup) state.next++;
    state.rows++;
    state.spent += row.fee_atoms + row.amount_atoms;
    state.pending = null;
    save();
  }
  // A crash between publishing a sample and advancing the cursor is safe.
  if (state.pending && samples.length === state.rows + 1 && samples.at(-1).id === state.pending.id) {
    advance(samples.at(-1));
  }
  check(samples.length === state.rows, 'Missing or inconsistent run data');
  save();
  function publish() {
    replace(samplesPath, lines(samples));
    const text = lines(summary(samples, meta));
    replace(join(dir, 'measurements.jsonl'), text);
    return text;
  }
  return {
    state, samples, save, publish,
    finish(row) {
      samples.push(row);
      publish();
      advance(row);
    },
  };
}

const parts = {
  collect_signatures: 'Collecting the signatures',
  agreement_check: "The proxy's agreement check",
  apply: 'Applying',
  admission: 'Taken in by the validator',
  certification: 'The round until it is certified',
  route: 'The route',
};

function percentiles(times) {
  times.sort((a, b) => a - b);
  const p = q => times[Math.ceil(times.length * q) - 1] ?? null;
  return { p50: p(0.5), p90: p(0.9), max: p(1) };
}

function substeps(rows) {
  function part(step) {
    const times = rows.map(r => r.substeps_ms?.[step]).filter(Number.isFinite);
    if (!times.length) return;
    return { step, label: parts[step], samples: times.length, wait_ms: percentiles(times) };
  }
  const signing = part('collect_signatures');
  const check = part('agreement_check');
  if (signing && check) signing.substeps = [check];
  const steps = [signing, part('apply'), part('admission'), part('certification'), part('route')].filter(Boolean);
  return steps.length ? steps : undefined;
}

function clockSummary(rows) {
  const result = {};
  for (const clock of ['CERT', 'APPLY', 'L1']) {
    const values = rows.map(row => row.clocks_ms?.[clock]).filter(Number.isFinite).sort((a, b) => a - b);
    const samples = values.length;
    if (!samples) continue;
    result[clock] = { samples, ...percentiles(values), p95: values[Math.ceil(samples * 0.95) - 1],
      ...(samples === 200 && { p99: values[197] }),
      ...(clock === 'APPLY' && { over_1s: values.filter(v => v > 1000).length }) };
  }
  return Object.keys(result).length ? result : undefined;
}

function trafficSummary(rows) {
  const measured = rows.map(row => row.client_proxy).filter(Boolean);
  if (!measured.length) return;
  const result = { samples: measured.length };
  for (const field of ['upload_bytes', 'download_bytes', 'exchanges']) {
    const values = measured.map(row => row[field]).sort((a, b) => a - b);
    result[field] = { p50: values[Math.ceil(values.length / 2) - 1], p95: values[Math.ceil(values.length * 0.95) - 1] };
  }
  return result;
}

export function summary(samples, meta) {
  const output = [];
  for (const [step, label] of Object.entries(labels)) {
    const rows = samples.filter(r => r.step === step);
    if (!rows.length) continue;
    const good = rows.filter(r => r.accepted);
    const timed = good.filter(r => Number.isFinite(r.wait_ms));
    const fees = new Set(good.map(r => r.fee_atoms));
    const notes = [];
    if (fees.size > 1) notes.push('Fees varied');
    if (timed.length < good.length) notes.push('Recovered confirmations without timing are excluded');
    if (good.some(r => r.quorum && !r.anchor_height_bound)) notes.push('Block inclusion remains unobserved for some payments');
    output.push({
      schema: 'feature-measurement-v1', feature: step === 'normal-payment' ? 'execution-and-state' : 'fastpay',
      step, label, ...meta, measured_at: rows[0].measured_at, tries: rows.length, confirmed: good.length,
      refused: rows.length - good.length, wait_ms: percentiles(timed.map(r => r.wait_ms)),
      clocks_ms: clockSummary(timed), substeps: substeps(timed), client_proxy: trafficSummary(good),
      fee_atoms: fees.size === 1 ? good[0].fee_atoms : null, note: notes.length ? notes.join('. ') + '.' : '',
    });
  }
  return output;
}
