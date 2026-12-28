'use strict';

const fs = require('node:fs');
const { blockHeight } = require('./fastpay-certificate-outbox');
const { stringifyJsonWithBigInts } = require('./json-exact');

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

// A quorum must agree on a single outcome, including the terminal state digest.
function matchingReceipts(acks, quorum) {
  const groups = new Map();
  for (const ack of acks) {
    const bucket = groups.get(ack.terminal_state_digest) || new Map();
    bucket.set(ack.validator_id, ack);
    if (bucket.size >= quorum) return [...bucket.values()];
    groups.set(ack.terminal_state_digest, bucket);
  }
  return null;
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

let encoder;
async function loadEncoder() {
  const wallet = await import('../wallet-extension/wasm/postfiat_wallet_wasm.js');
  const file = require.resolve('../wallet-extension/wasm/postfiat_wallet_wasm_bg.wasm');
  wallet.initSync({ module: await fs.promises.readFile(file) });
  return wallet;
}

async function filing({ certificate, record, majority, committee, tip }, action) {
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
  if (!activation(majority, committee, 'fastpay_compact_recovery_activation_height', tip + 1n)) return json;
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
  if (!reply.ok || typeof tx_id !== 'string' || !tx_id || tx_id.length > 128
      || finality?.confirmed !== true || receipt?.accepted !== true || receipt.tx_id !== tx_id) {
    throw Object.assign(Error('Recovery filing unconfirmed'), { code: reply.error?.code });
  }
  if (receipt.code === 'fastpay_recovery_confirmed') return { status: 'confirmed', tx_id };
  if (action === 'confirm' && receipt.code === 'fastpay_recovery_cancelled') return { status: 'cancelled', tx_id };
  if (action === 'reveal' && receipt.code === 'fastpay_recovery_certificate_revealed') {
    return { status: 'revealed', revealed: true, tx_id };
  }
  throw Error('Unexpected FastPay receipt');
}

function createRecovery({ box, request, submit }) {
  const inFlight = new Map();

  // Ask only once after expiry. A pre-expiry terminal result can describe
  // speculative effects, so never combine its votes with this fresh round.
  async function probe({ record, proof, majority, committee }) {
    const members = majority.filter(({ endpoint }) => committee.members.has(endpoint.validatorId));
    const results = await Promise.allSettled(members.map(async ({ endpoint }) => {
      const validator_id = endpoint.validatorId;
      const reply = await request(endpoint, {
        ...record.request, params: { ...record.request.params, validator_id },
      });
      if (reply.ok && reply.result?.validator_id === validator_id && proof.validAck(reply.result)) {
        return reply.result;
      }
      if (!reply.ok && reply.error?.code === record.method + '_failed') return null;
      throw Error('No authoritative apply response');
    }));
    const answered = results.filter(r => r.status === 'fulfilled');
    const acks = answered.map(r => r.value).filter(Boolean);
    // A transport outage alone cannot establish that direct application failed.
    const refusals = answered.length - acks.length;
    return { acks, refused: refusals > 0 && answered.length >= committee.quorum };
  }

  // An external wallet may already have filed or decided this lock. Never
  // submit a witness-free decision for a lock without a retained reveal.
  async function recoveryStatus({ majority, committee, certificate }) {
    const { lock_id } = certificate.order.recovery;
    const results = await Promise.allSettled(majority.filter(({ endpoint }) =>
      committee.members.has(endpoint.validatorId)).map(({ endpoint }) => request(endpoint, {
      version: 'postfiat-local-rpc-v1', id: 'proxy-recovery-' + lock_id,
      method: 'owned_recovery_status', params: { lock_id },
    })));
    const counts = new Map();
    for (const { value } of results) {
      const result = value?.result;
      if (!value?.ok || result?.schema !== 'postfiat-fastpay-recovery-status-v1' || result.lock_id !== lock_id) continue;
      const count = (counts.get(result.status) || 0) + 1;
      if (count >= committee.quorum) return result.status;
      counts.set(result.status, count);
    }
    return null;
  }

  async function recover(ctx) {
    const { record, proof, majority, committee, tip, close } = ctx;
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
    let checked = previous.checked_at_height;
    if (!checked) {
      // Crash between the grouped receipt fsync and the deferred terminal write.
      const stored = !record.terminal_result && matchingReceipts(
        (record.apply_acknowledgements || []).filter(proof.validAck), committee.quorum,
      );
      if (stored) return finish({ status: 'confirmed', apply_acknowledgements: stored });
      const { acks, refused } = await probe(ctx);
      if (acks.length) admit();
      const receipts = matchingReceipts(acks, committee.quorum);
      if (receipts) return finish({ status: 'confirmed', apply_acknowledgements: receipts });
      if (!refused) return { status: 'pending' };
      checked = height;
      if (admitted) box.markReveal(id, { status: 'checked', ...previous, checked_at_height: checked });
    }

    let revealed = previous.revealed || previous.status === 'revealed';
    const atClose = tip + 1n >= close;
    if (revealed && !atClose) return previous;
    const last = blockHeight(previous.tip_height);
    if (previous.attempted !== false && previous.code !== 'rpc_finality_submit_busy'
        && last !== null && last >= tip) return previous;

    let action = 'reveal';
    if (atClose || previous.status === 'submitted' || previous.status === 'submitting') {
      const status = await recoveryStatus(ctx);
      if (status === 'cancelled' || status === 'confirmed') {
        return admitted ? finish({ status }) : { status };
      }
      revealed ||= status === 'certificate_revealed';
      if (!atClose && revealed) {
        const outcome = { status: 'revealed', revealed, checked_at_height: checked, tip_height: height };
        admit();
        box.markReveal(id, outcome);
        return outcome;
      }
      if (atClose) {
        const redemption = redemptionActive(majority, committee, tip);
        // Older status RPCs omit this governance switch. An unfiled certificate
        // can safely be presented to execution, which enforces the actual gate.
        if (redemption === true || (redemption === undefined && !revealed)) action = 'redeem';
        else if (revealed) action = 'confirm';
        else {
          if (status !== 'open_or_unknown' || !admitted) return { status: 'pending' };
          box.markReveal(id, { status: 'unfiled', checked_at_height: checked, can_expire: true });
          return { status: box.sweepExpired(tip, id) ? 'expired' : 'unfiled' };
        }
      }
    }

    const attempt = { tip_height: height, action, checked_at_height: checked, revealed };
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

module.exports = { createRecovery, validateWindow, redemptionActive };
