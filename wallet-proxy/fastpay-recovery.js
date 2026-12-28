'use strict';

const fs = require('node:fs');
const path = require('node:path');
const { validFenceCommittee } = require('./fastpay-verification');
const { blockHeight } = require('./fastpay-certificate-outbox');
const { stringifyJsonWithBigInts } = require('./json-exact');

const MAX_UNKNOWN_REDEMPTION_ATTEMPTS = 3;

function validateWindow(recovery, policy) {
  const start = blockHeight(recovery.valid_from_height);
  const expiry = blockHeight(recovery.expires_at_height);
  const close = blockHeight(recovery.recovery_closes_at_height);
  const validity = blockHeight(policy?.max_validity_blocks);
  const span = blockHeight(policy?.max_recovery_blocks);
  if (!start || !expiry || !close || !validity || !span || validity > 10000n || span > 10000n
      || expiry < start || close <= expiry || expiry - start > validity || close - expiry > span) {
    throw Error('Invalid FastPay order window or recovery policy');
  }
  return { expiry, close };
}

function activation(majority, committee, field, next) {
  let active = 0, inactive = 0, absent = 0;
  for (const { endpoint, status } of majority) {
    if (!committee.members.has(endpoint.validatorId)) continue;
    const raw = status[field];
    const height = blockHeight(raw);
    if (raw === undefined) absent++;
    else if (raw === null || (height && height > next)) inactive++;
    else if (height && height <= next) active++;
  }
  if (active >= committee.quorum) return true;
  if (inactive >= committee.quorum) return false;
  if (absent >= committee.quorum) return undefined;
  throw Object.assign(Error('No quorum on FastPay activation'), { code: 'filing_form_disagreement' });
}

function checkFilingEncoder() {
  const directory = path.resolve(__dirname, '../wallet-extension/wasm');
  const missing = ['postfiat_wallet_wasm.js', 'postfiat_wallet_wasm_bg.wasm']
    .filter(name => !fs.existsSync(path.join(directory, name)));
  if (missing.length) console.warn(JSON.stringify({
    event: 'fastpay_compact_recovery_encoder_missing', directory, missing,
    message: 'Compact FastPay recovery filings cannot be encoded. Mount wallet-extension/wasm beside wallet-proxy.',
  }));
}

let encoder;
async function loadEncoder() {
  const wallet = await import('../wallet-extension/wasm/postfiat_wallet_wasm.js');
  const file = require.resolve('../wallet-extension/wasm/postfiat_wallet_wasm_bg.wasm');
  wallet.initSync({ module: await fs.promises.readFile(file) });
  return wallet;
}

async function filing({ certificate, record, majority, committee, active, tip }, action) {
  const operation = record.method === 'owned_apply_v3' ? 'transfer' : 'unwrap';
  const { votes, ...signed_order } = certificate;
  const json = stringifyJsonWithBigInts({ operation: action === 'confirm' ? {
    kind: 'fast_pay_recovery_decision',
    request: {
      schema: 'postfiat-fastpay-recovery-decision-request-v1', submitted_at_height: tip + 1n,
      signed_order: { operation, signed_order },
    },
  } : {
    kind: 'fast_pay_recovery_reveal',
    certificate: { operation, certificate: { ...signed_order, votes: votes.slice(0, committee.quorum) } },
  } });
  if (!activation(majority, active, 'fastpay_compact_recovery_activation_height', tip + 1n)) return json;
  encoder ??= loadEncoder().catch(error => { encoder = null; throw error; });
  const wallet = await encoder;
  return action === 'confirm'
    ? wallet.wallet_build_fastpay_recovery_confirmation(json, true)
    : wallet.wallet_build_fastpay_recovery_filing(stringifyJsonWithBigInts(committee.roster), json, true);
}

function filingReceipt(reply, action) {
  const tx_id = reply.result?.tx_id;
  const finality = reply.result?.finality;
  const receipt = finality?.receipt;
  const confirmed = reply.ok === true && typeof tx_id === 'string' && tx_id.length > 0 && tx_id.length <= 128
    && finality?.confirmed === true && receipt?.tx_id === tx_id;
  if (!confirmed || receipt.accepted !== true) {
    // Older nodes return only the code. With details, distinguish an
    // admission or execution refusal from a failed round or local I/O.
    const { code, message } = reply.error || {};
    const refused = confirmed ? receipt.accepted === false
      : reply.ok === false && code === 'rpc_finality_submit_failed'
        && (!message || message.startsWith('mempool_submit_fastlane_primary_finality admission failed:')
          || message.startsWith('FastLane primary finality round did not emit '));
    throw Object.assign(Error('Recovery filing unconfirmed'), { code, refused });
  }
  if (receipt.code === 'fastpay_recovery_confirmed') return { status: 'confirmed', tx_id };
  if (action === 'confirm' && receipt.code === 'fastpay_recovery_cancelled') return { status: 'cancelled', tx_id };
  if (action === 'reveal' && receipt.code === 'fastpay_recovery_certificate_revealed') {
    return { status: 'revealed', revealed: true, tx_id };
  }
  throw Error('Unexpected FastPay receipt');
}

function createRecovery({ box, request, submit, fleet }) {
  const inFlight = new Map();

  // Ask the whole committee, including members outside the first converged
  // height quorum. A refusal, invalid answer or timeout contributes no vote.
  function readQuorum({ certificate }, method, members, answer) {
    const { lock_id } = certificate.order.recovery;
    const groups = new Map();
    let absentQuorum = false;
    return new Promise(resolve => {
      const requests = fleet.filter(endpoint => members.has(endpoint.validatorId)).map(async endpoint => {
        const reply = await request(endpoint, {
          version: 'postfiat-local-rpc-v1', id: 'proxy-recovery-' + lock_id, method, params: { lock_id },
        });
        if (!reply.ok || reply.result?.lock_id !== lock_id) return;
        const vote = answer(reply.result, endpoint.validatorId);
        if (!vote || !vote.committee.members.has(endpoint.validatorId)) return;
        const { key, committee } = vote;
        const voters = groups.get(key) || new Set();
        groups.set(key, voters);
        voters.add(endpoint.validatorId);
        if (voters.size < committee.quorum) return;
        if (key === 'absent') absentQuorum = true;
        else resolve(key);
      });
      // A pruned seat can sign absence. Even one valid decision from the
      // original committee vetoes it, including a reply that arrives last.
      Promise.allSettled(requests).then(() => resolve(absentQuorum && groups.size === 1 ? 'absent' : null));
    });
  }

  async function fenceStatus(ctx) {
    const { proof, committee, active, record, tip } = ctx;
    if (!validFenceCommittee(committee.roster)) return null;
    const absence = validFenceCommittee(active.roster) ? active.roster : null;
    const operation = record.method === 'owned_apply_v3' ? 'transfer' : 'unwrap';
    const members = new Set([...committee.members, ...(active.members || [])]);
    const key = await readQuorum(ctx, 'owned_fence_status', members, (s, validator) => {
      if (s.validator_id !== validator || !proof.validFence(s, operation, tip, absence)) return null;
      if (s.decision === null) return { key: 'absent', committee: active };
      // Different vote sets can certify the same order. Require agreement
      // on one signed decision, including the certificate actually anchored.
      return { committee, key: s.decision === 'cancelled' ? 'cancelled:' + s.fence_digest
        : 'confirmed:' + s.fence_digest + ':' + s.decision.confirmed.certificate_digest };
    });
    return key?.split(':')[0] ?? null;
  }

  // Unsigned recovery status can locate an earlier reveal for confirmation.
  // It cannot establish a terminal outcome.
  function recoveryStatus(ctx) {
    return readQuorum(ctx, 'owned_recovery_status', ctx.active.members, result =>
      result.schema === 'postfiat-fastpay-recovery-status-v1' && result.status
        ? { key: result.status, committee: ctx.active } : null);
  }

  async function recover(ctx) {
    const { record, majority, active, tip, close } = ctx;
    const id = record.certificate_id;
    const previous = record.reveal || {};
    const height = String(tip);
    let admitted = Boolean(record.operation_digest);
    const admit = () => {
      if (!admitted) box.enqueue(record);
      admitted = true;
    };
    const finish = outcome => {
      admit();
      box.finishRecovery(id, { ...outcome, tip_height: height });
      return outcome;
    };
    // Neither synced apply receipts nor a prior check (possibly written
    // before upgrade) establish settlement at this certified tip.
    const decision = await fenceStatus(ctx);
    if (!decision) return { status: 'pending' };
    if (decision !== 'absent') return finish({ status: decision });
    const checked = height;
    if (admitted && !record.reveal) box.markReveal(id, { status: 'checked', checked_at_height: checked });

    let revealed = previous.revealed || previous.status === 'revealed';
    const atClose = tip + 1n >= close;
    if (revealed && !atClose) return previous;
    const last = blockHeight(previous.tip_height);
    if (previous.attempted !== false && previous.code !== 'rpc_finality_submit_busy'
        && last !== null && last >= tip) return previous;

    let action = 'reveal';
    let unknownRedemption = false;
    const lastRefused = blockHeight(previous.last_refused_height);
    // Older records counted before sending, so only trust counts with a refusal height.
    const unknownAttempts = lastRefused === null ? 0 : previous.unknown_redemption_attempts ?? 0;
    if (atClose || previous.status === 'submitted' || previous.status === 'submitting') {
      const status = await recoveryStatus(ctx);
      if (status === 'cancelled' || status === 'confirmed') {
        return { status: 'pending' };
      }
      revealed ||= status === 'certificate_revealed';
      if (!atClose && revealed) {
        const outcome = { status: 'revealed', revealed, checked_at_height: checked, tip_height: height };
        admit();
        box.markReveal(id, outcome);
        return outcome;
      }
      if (atClose) {
        const redemption = redemptionActive(majority, active, tip);
        const expireUnfiled = () => {
          box.markReveal(id, { ...previous, status: 'unfiled', checked_at_height: checked, can_expire: true });
          return { status: box.sweepExpired(tip, id) ? 'expired' : 'unfiled' };
        };
        // Older nodes leave the gate to execution. A known reveal must
        // keep trying confirmation regardless of earlier redemption refusals.
        unknownRedemption = redemption === undefined && !revealed;
        if (unknownRedemption && unknownAttempts >= MAX_UNKNOWN_REDEMPTION_ATTEMPTS) {
          if (!admitted || tip <= close + BigInt(box.expireMarginBlocks)) return previous;
          if (status === 'open_or_unknown') return expireUnfiled();
          box.retireRecovery(id, tip);
          return { status: 'retired' };
        }
        if (redemption === true || unknownRedemption) action = 'redeem';
        else if (revealed) action = 'confirm';
        else return status === 'open_or_unknown' && admitted ? expireUnfiled() : { status: 'pending' };
      }
    }

    const attempt = { tip_height: height, action, checked_at_height: checked, revealed,
      ...(unknownAttempts && { unknown_redemption_attempts: unknownAttempts, last_refused_height: String(lastRefused) }) };
    let sending = false, outcome;
    try {
      const json = await filing(ctx, action);
      if (admitted) box.markReveal(id, { ...attempt, status: 'submitting' });
      sending = true;
      outcome = { ...attempt, ...filingReceipt(await submit(id, json), action) };
    } catch (error) {
      const code = String(error?.transportClass || error?.code || 'reveal_unavailable').slice(0, 96);
      const attempted = sending && !error.beforeWrite && !['rpc_finality_submit_busy', 'rpc_upstream_busy'].includes(code);
      outcome = { ...attempt, status: 'failed', code, attempted };
      if (unknownRedemption && attempted && error.refused && (lastRefused === null || tip > lastRefused)) {
        outcome.unknown_redemption_attempts = unknownAttempts + 1;
        outcome.last_refused_height = height;
      }
      console.error(JSON.stringify({ event: 'fastpay_recovery_reveal_failed', certificate_id: id, ...outcome }));
    }
    if (['confirmed', 'cancelled'].includes(outcome.status)) return finish(outcome);
    if (outcome.revealed) admit();
    if (admitted) box.markReveal(id, outcome);
    return outcome;
  }

  return ctx => {
    const key = ctx.certificate.order.recovery.lock_id;
    if (!inFlight.has(key)) {
      inFlight.set(key, recover(ctx).finally(() => inFlight.delete(key)));
    }
    return inFlight.get(key);
  };
}

function redemptionActive(majority, committee, tip) {
  return activation(majority, committee, 'fastpay_redemption_v1_activation_height', tip + 1n);
}

module.exports = { checkFilingEncoder, createRecovery, validateWindow, redemptionActive };
