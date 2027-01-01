import { setTimeout as sleep } from 'node:timers/promises';
import { account, appointment, certify, committee, deposit, fast, inventory, natural, normal, quoteFast } from './wallet.mjs';
import { check, Failure } from './rpc.mjs';
import { results } from './results.mjs';
import { normalSteps } from './timing.mjs';

const POLL_MS = 500;
const POLLS = 20;
const BLOCK_WAIT_MS = 360_000;
const BLOCK_POLL_MS = 2500;
const elapsed = start => Math.round((performance.now() - start) * 10) / 10;

function receipt(result, id) {
  const rows = [result?.finality?.receipt, result?.receipt, ...(Array.isArray(result) ? result : []),
    ...(result?.receipts ?? []), ...(result?.finality?.local_hot_finality ?? result?.local_hot_finality ?? [])
      .map(row => row.receipt)].filter(r => r?.tx_id === id && typeof r.accepted === 'boolean');
  if (!rows.length) return null;
  check(rows.every(r => r.accepted === rows[0].accepted), 'Conflicting receipts');
  return { accepted: rows[0].accepted, receipt_fee_atoms: rows[0].fee_charged };
}

async function anchor(ctx, row) {
  if (!row.certificate_digest) return null;
  // Only an anchored effect can recover a lost apply reply. The proxy also
  // serves speculative certificates, which by themselves prove no inclusion.
  ctx.roster ??= await committee(ctx.call, ctx.domain, ctx.validators);
  const { c, members } = ctx.roster;
  const result = await ctx.call('owned_fence_status', { lock_id: row.id });
  const heights = new Map();
  let terminal = row.terminal_digest;
  for (const { ok, validator_id, status: s } of result.answers ?? []) {
    if (ok && members.has(validator_id) && s?.validator_id === validator_id && s.signature_hex && s.lock_id === row.id &&
        s.registry_root === c.domain.registry_id && s.committee_epoch === c.committee_epoch &&
        s.fence_digest && (!terminal || terminal === s.fence_digest) &&
        s.protocol_version === ctx.domain.protocol_version &&
        s.genesis_hash === ctx.domain.genesis_hash && s.chain_id === ctx.domain.chain_id &&
        s.decision?.confirmed?.certificate_digest === row.certificate_digest &&
        Number.isSafeInteger(s.anchored_at_or_before_height)) {
      terminal = s.fence_digest;
      heights.set(validator_id, s.anchored_at_or_before_height);
    }
  }
  if (heights.size < row.quorum) return null;
  return { anchor_height_bound: Math.max(...heights.values()), anchor_observed_at: new Date().toISOString() };
}

// A signed apply makes a balance visible before its output can be spent.
// Never start the next vote while the preceding output is provisional.
async function waitForBlock(ctx) {
  const row = ctx.log?.samples.at(-1);
  if (!row?.quorum || row.anchor_height_bound || !row.accepted) return;
  const deadline = Date.now() + BLOCK_WAIT_MS;
  do {
    const proof = await anchor(ctx, row);
    if (proof) {
      Object.assign(row, proof);
      ctx.log.publish();
      return;
    }
    await sleep(BLOCK_POLL_MS);
  } while (Date.now() < deadline);
  throw new Failure('FastPay applied but not yet observed in a block. Resume this run.');
}

async function lookup(ctx, pending) {
  if (pending.quorum) {
    if (!pending.certificate_digest) {
      await ctx.call('owned_certificate', { lock_id: pending.id });
      return null;
    }
    const proof = await anchor(ctx, pending);
    return proof && { accepted: true, ...proof };
  }
  return receipt(await ctx.call('receipts', { tx_id: pending.id }), pending.id);
}

async function visible({ call, wallets, domain }, expected) {
  const { index, epoch, balance, owned, recipient, recipientOwned } = expected;
  if (balance != null) {
    const a = await account(call, wallets[index]);
    if (balance !== a.balance || (epoch && a.epoch !== epoch)) return false;
  }
  if (recipient != null && recipient !== (await account(call, wallets[1])).balance) return false;
  if (owned != null && owned !== (await inventory(call, wallets[index], domain)).total) return false;
  if (recipientOwned != null && recipientOwned !== (await inventory(call, wallets[1], domain)).total) return false;
  return true;
}

async function poll(read) {
  for (let i = 0; i < POLLS; i++) {
    if (i) await sleep(POLL_MS);
    const answer = await read();
    if (answer) return answer;
  }
  return null;
}

async function resumeVotes(ctx, pending) {
  // The digest is flushed before apply. With no digest only votes could
  // have been requested, and only the identical order may collect more.
  try {
    await ctx.call('owned_certificate', { lock_id: pending.id });
    throw new Failure('Unexpected existing certificate. Stopped.');
  } catch (e) {
    if (e.code !== 'owned_certificate_failed') throw e;
  }
  const unwrap = pending.step === 'out-of-fastpay';
  const w = ctx.wallets[unwrap ? 1 : 0];
  const a = await account(ctx.call, w);
  const owned = await inventory(ctx.call, w, ctx.domain);
  const recipient = unwrap ? null : await inventory(ctx.call, ctx.wallets[1], ctx.domain);
  const plan = await fast(ctx, unwrap, a, owned, recipient, pending);
  check(plan.fee === pending.fee_atoms && plan.amount === pending.amount_atoms,
    'FastPay cost changed during recovery');
  return plan;
}

// Quorum may precede the last vote. Drain those requests after the clocks
// stop so a late reply stays with its payment even when the next one starts.
export function paymentTraffic(call) {
  const traffic = { upload_bytes: 0, download_bytes: 0, exchanges: 0 };
  const pending = new Set();
  return {
    async call(method, params, timing = {}) {
      timing.traffic = traffic;
      const request = call(method, params, timing);
      pending.add(request);
      try { return await request; } finally { pending.delete(request); }
    },
    async totals() {
      await Promise.allSettled(pending);
      return traffic;
    },
  };
}

async function settle(ctx, log, plan) {
  const p = log.state.pending;
  const meter = paymentTraffic(ctx.call);
  const submission = {};
  let start;
  let outcome = p.outcome;
  let error;
  const resumed = !plan;
  if (resumed && p.quorum && p.nonce && !p.certificate_digest) plan = await resumeVotes(ctx, p);
  if (plan) {
    start = performance.now();
    try {
      outcome = plan.quorum ? await certify(meter.call, plan, digest => {
        p.certificate_digest = digest;
        log.save();
      }, ctx.cert) : receipt(await meter.call(plan.method, plan.params, submission), p.id);
    } catch (e) {
      error = e;
    }
  }
  const direct = Boolean(outcome);
  if (!outcome) {
    try {
      outcome = await poll(() => lookup({ ...ctx, call: meter.call }, p));
    } catch (e) {
      error ??= e;
    }
    if (!outcome) throw new Failure((error instanceof Failure ? error.message + '. ' : '') +
      'Unresolved ' + p.step + '. Resume with the same output directory.');
  }
  if (!p.outcome) {
    const timed = !resumed && (!p.quorum || outcome.acknowledgements);
    p.wait_ms = timed && outcome.accepted ? elapsed(start) : null;
    if (p.wait_ms == null) {
      delete outcome.substeps_ms;
      delete outcome.clocks_ms;
    } else if (p.step === 'fast-payment') {
      p.wait_ms = outcome.clocks_ms.APPLY;
      if (p.wait_ms > 1000) outcome.apply_over_1s = true;
    } else if (p.step === 'normal-payment') {
      outcome.clocks_ms = { L1: p.wait_ms };
      if (direct) outcome.substeps_ms = normalSteps(p.wait_ms, submission);
    }
    p.outcome = outcome;
    log.save();
  }
  if (outcome.accepted) {
    check(await poll(() => visible(ctx, p.expected)), 'Confirmed, waiting for matching balances. Resume this run.');
  }
  const { expected, nonce, valid_from_height, outcome: saved, ...row } = p;
  const balance_visible_ms = !resumed && outcome.accepted ? elapsed(start) : null;
  // After a process restart the earlier frames cannot be reconstructed.
  const client_proxy = resumed ? null : await meter.totals();
  log.finish({ ...row, ...saved, balance_visible_ms, client_proxy });
  check(outcome.accepted, 'Payment refused by execution. Stopped.');
}

async function perform(ctx, step, plan, setup = false) {
  if (ctx.dryRun) {
    ctx.preview.push({ step, amount_atoms: plan.amount, fee_atoms: plan.fee });
    return;
  }
  const { log } = ctx;
  if (log.samples.length) await sleep(ctx.gap);
  log.state.pending = { step, setup, id: plan.id, amount_atoms: plan.amount, fee_atoms: plan.fee,
    nonce: plan.signed?.order.nonce, valid_from_height: plan.signed?.order.recovery.valid_from_height,
    measured_at: new Date().toISOString(), quorum: plan.quorum, expected: plan.expected };
  log.save();
  await settle(ctx, log, plan);
}

async function prepare(ctx, index) {
  const w = ctx.wallets[index];
  const a = await account(ctx.call, w);
  if (a.epoch || ctx.previewKeys.has(index)) return a;
  if (ctx.dryRun && a.balance === 0) {
    ctx.preview.push({ step: 'appoint-' + (index + 1), requires: 'funding' });
  } else {
    await perform(ctx, 'appoint-' + (index + 1), await appointment(ctx, index, a.balance), true);
  }
  if (ctx.dryRun) {
    ctx.previewKeys.add(index);
    return a;
  }
  return account(ctx.call, w);
}

async function execute(ctx, step) {
  const a = await prepare(ctx, 0);
  const b = step === 'normal-payment' ? await account(ctx.call, ctx.wallets[1]) : await prepare(ctx, 1);
  if (step === 'normal-payment') return perform(ctx, step, await normal(ctx, a, b));
  const unwrap = step === 'out-of-fastpay';
  const owned = await inventory(ctx.call, ctx.wallets[unwrap ? 1 : 0], ctx.domain);
  if (step === 'into-fastpay') return perform(ctx, step, await deposit(ctx, a, owned));
  if (ctx.dryRun && (!owned.total || !a.epoch || !b.epoch)) {
    const { quorum } = await committee(ctx.call, ctx.domain, ctx.validators);
    const inputs = unwrap ? ctx.perCycle : 1;
    const { fee } = await quoteFast(ctx, unwrap, inputs, quorum);
    const amount = unwrap ? ctx.amount * inputs - fee : ctx.amount;
    check(amount > 0, 'Withdrawal does not cover its fee');
    ctx.budget(fee, amount);
    ctx.preview.push({ step, amount_atoms: amount, fee_atoms: fee, inputs,
      requires: 'appointed keys and spendable FastPay objects' });
    return;
  }
  const recipient = unwrap ? null : await inventory(ctx.call, ctx.wallets[1], ctx.domain);
  await perform(ctx, step, await fast(ctx, unwrap, unwrap ? b : a, owned, recipient));
}

export async function measure(options, call, wallets, domain, validators) {
  const { dir, count, perCycle, step, amount, wrap, dryRun, maxFee, maxTotal, meta } = options;
  const series = step === 'all' ? [
    ...Array(perCycle).fill('normal-payment'), 'into-fastpay',
    ...Array(perCycle).fill('fast-payment'), 'out-of-fastpay',
  ] : [step];
  const identity = { domain, addresses: wallets.map(w => w.address), count, series, amount, wrap, maxFee, maxTotal };
  if (options.cert) identity.cert = true;
  if (options.port) identity.browser = true;
  const log = dryRun ? null : results(dir, identity, meta);
  let previewSpent = 0;
  const ctx = { ...options, call, wallets, domain, validators, log, previewKeys: new Set(), preview: [],
    budget(fee, principal) {
      check(natural(fee) <= maxFee, 'Fee exceeds --max-fee-atoms');
      const total = (log?.state.spent ?? previewSpent) + fee + natural(principal);
      check(total <= maxTotal, 'Cost exceeds --max-total-atoms');
      previewSpent = total;
      return fee;
    },
  };
  if (log?.state.pending) await settle(ctx, log);
  await waitForBlock(ctx);
  check(!log?.samples.some(r => !r.accepted), 'Run already stopped after a refusal');
  for (let i = log?.state.next ?? 0; i < count * series.length; i++) {
    await execute(ctx, series[i % series.length]);
    await waitForBlock(ctx);
  }
  if (dryRun) return JSON.stringify({ dry_run: true, preview: ctx.preview }) + '\n';
  return log.publish();
}
