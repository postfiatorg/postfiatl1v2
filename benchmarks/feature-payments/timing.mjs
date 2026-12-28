import { closeSync, mkdirSync, openSync, writeFileSync } from 'node:fs';
import { basename, dirname } from 'node:path';

const FIELDS = ['proxy_vote_ms', 'proxy_verify_ms', 'proxy_enqueue_ms', 'proxy_durable_quorum_ms', 'proxy_ack_ms',
  'convergence_wait_ms', 'convergence_attempts', 'converged_count',
  'readiness_wait_ms', 'mempool_submit_ms', 'certified_round_ms', 'total_ms', 'acks'];
const ms = value => Math.round(value * 10) / 10;
const valid = value => Number.isFinite(value) && value >= 0;

export function recorder(file) {
  let fd;
  if (file !== undefined) {
    if (/^(state\.json|samples\.jsonl|measurements\.jsonl)(\.tmp)?$/i.test(basename(file))) {
      throw Error('Reserved run file');
    }
    mkdirSync(dirname(file), { recursive: true, mode: 0o700 });
    fd = openSync(file, 'wx', 0o600);
  }
  const slots = new Map();
  const pending = new Set();
  let sequence = 0;
  let failed = false;

  function start(method, params) {
    const row = { seq: ++sequence, method };
    if (params.return_on_durable_enqueue === true) row.clock = 'CERT';
    if (method === 'owned_sign_v3' || method === 'owned_unwrap_sign_v3') {
      const id = params.validator_id;
      if (!slots.has(id)) slots.set(id, slots.size + 1);
      row.slot = slots.get(id);
    }
    pending.add(row);
    row.start_ms = ms(performance.now());
    return row;
  }

  function finish(row, reply) {
    if (!pending.delete(row)) return;
    row.end_ms = ms(performance.now());
    row.ok = reply?.ok === true;
    row.route_refused = reply?.error?.code === 'proxy_fastpay_vote_route_unavailable';
    for (const field of FIELDS) {
      const value = reply?.proxy_route?.[field] ?? reply?.result?.[field];
      if (valid(value)) row[field] = value;
    }
    const acks = reply?.result?.apply_acknowledgements;
    if (Array.isArray(acks)) row.acks = acks.length;
    if (fd !== undefined && !failed) {
      // A diagnostic write must never turn a successful submit into a lost reply.
      try { writeFileSync(fd, JSON.stringify(row) + '\n'); } catch { failed = true; }
    }
  }

  function close() {
    for (const row of pending) finish(row);
    if (fd !== undefined) closeSync(fd);
    if (failed) throw Error('Incomplete trace');
  }

  return { start, finish, close };
}

export function fastSteps(first, deciding, apply) {
  if (!first || !deciding || !valid(first.start_ms) || !valid(deciding.end_ms) ||
      !valid(apply.start_ms) || !valid(apply.end_ms)) return;
  return {
    collect_signatures: ms(deciding.end_ms - first.start_ms),
    agreement_check: deciding.convergence_wait_ms,
    apply: ms(apply.end_ms - apply.start_ms),
  };
}

export function normalSteps(wait, { mempool_submit_ms: admission, certified_round_ms: certification }) {
  if (!valid(admission) || !valid(certification) || admission + certification > wait) return;
  return { admission: ms(admission), certification: ms(certification), route: ms(wait - admission - certification) };
}
