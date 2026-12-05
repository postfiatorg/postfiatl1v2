import assert from 'node:assert/strict';
import test from 'node:test';
import { TxBuilder } from './tx-builder.js';
import { RpcClient } from './rpc-client.js';

const domain = {
  schema: 'postfiat-owned-certificate-domain-v3', chain_id: 'synthetic',
  genesis_hash: 'a'.repeat(96), protocol_version: 1, registry_id: 'b'.repeat(96),
};
const validators = Array.from({ length: 4 }, (_, i) => ({
  node_id: `v${i}`, public_key_hex: `${i + 1}`.repeat(64),
}));
const missingQuorum = {
  accepted: false, code: 'fastpay_recovery_decision_rejected',
  message: 'FastPay recovery decision rejected: InsufficientQuorum { have: 0, need: 3 }',
};
const cancelled = { accepted: true, code: 'fastpay_recovery_cancelled' };

// All RPC responses, keys, signatures and receipts are synthetic. No network or signing.
function fixture(operation = 'transfer') {
  const order = {
    domain, inputs: [{ id: 'synthetic-object', version: 1 }],
    recovery: { lock_id: 'c'.repeat(96), committee_epoch: 7,
      expires_at_height: 110, recovery_closes_at_height: 120 },
  };
  if (operation === 'unwrap') order.to_address = 'synthetic-address';
  const signedOrder = { operation, signed_order: {
    order, owner_pubkey_hex: 'synthetic-key', owner_signature_hex: 'synthetic-signature',
  } };
  const capabilities = {
    schema: 'postfiat-fastpay-recovery-capabilities-v1', domain,
    committee_epoch: 7, current_height: 120, validator_count: 4, quorum: 3,
  };
  const submissions = [];
  const attestCalls = [];
  const receipts = [missingQuorum, cancelled];
  const rpc = {
    async ownedRecoveryCapabilities() { return { ok: true, result: { ...capabilities } }; },
    async ownedRecoveryStatus() { return { ok: true, result: { status: 'open_or_unknown' } }; },
    async validators() { return { ok: true, result: { validators } }; },
    async ownedCancelAttestV3(json, id) {
      assert.deepEqual(JSON.parse(json), signedOrder, 'send the tagged signed order unchanged');
      attestCalls.push(id);
      return { ok: true, result: {
        schema: 'postfiat-fastpay-cancel-attestation-v1', domain: capabilities.domain,
        committee_epoch: capabilities.committee_epoch, lock_id: order.recovery.lock_id,
        inputs: order.inputs, validator_id: id, signature_hex: 'aa',
      } };
    },
    async submitFastlanePrimary(json) {
      submissions.push(JSON.parse(json));
      return { ok: true, result: { tx_id: `synthetic-${submissions.length}` } };
    },
  };
  const builder = new TxBuilder(rpc, async () => { throw new Error('must not sign'); });
  builder.pollReceipt = async () => receipts.shift();
  return { rpc, builder, capabilities, signedOrder, submissions, attestCalls, receipts };
}

const isPending = error => error?.code === 'fastpay_recovery_pending';

test('cancel attestation RPC uses the tagged order, validator and signing timeout', async () => {
  const client = new RpcClient('ws://127.0.0.1:1');
  const calls = [];
  client.call = async (...args) => { calls.push(args); return { ok: true }; };
  await client.ownedCancelAttestV3('tagged-signed-order', 'v2');
  assert.deepEqual(calls, [['owned_cancel_attest_v3', {
    order_json: 'tagged-signed-order', validator_id: 'v2',
  }, 30000]]);
});

for (const operation of ['transfer', 'unwrap']) {
  test(`v2 ${operation} cancellation retries a confirmed quorum refusal with attestations`, async () => {
    const f = fixture(operation);
    const originalAttest = f.rpc.ownedCancelAttestV3;
    f.rpc.ownedCancelAttestV3 = async (...args) => {
      const response = await originalAttest(...args);
      f.capabilities.current_height = 124; // collection spans blocks
      return response;
    };
    assert.equal((await f.builder.recoverFastPay({ signed_order: f.signedOrder })).status, 'cancelled');
    assert.equal(f.submissions.length, 2);
    const [first, retry] = f.submissions.map(tx => tx.operation.request);
    assert.equal(Object.hasOwn(first, 'cancel_attestations'), false, 'legacy bytes unchanged');
    assert.equal(first.submitted_at_height, 121);
    assert.equal(retry.submitted_at_height, 125, 'refresh height after collecting');
    assert.deepEqual(retry.signed_order, f.signedOrder);
    assert.equal(retry.cancel_attestations.length, 3);
    assert.equal(new Set(retry.cancel_attestations.map(a => a.validator_id)).size, 3);
  });
}

for (const code of ['fastpay_recovery_cancelled', 'fastpay_recovery_confirmed']) {
  test(`legacy or already revealed decision ${code} needs no attestations`, async () => {
    const f = fixture();
    f.receipts.splice(0, 2, { accepted: true, code });
    f.rpc.validators = async () => { throw new Error('must not collect'); };
    await f.builder.recoverFastPay({ signed_order: f.signedOrder });
    assert.equal(f.submissions.length, 1);
    assert.equal(Object.hasOwn(f.submissions[0].operation.request, 'cancel_attestations'), false);
    assert.equal(f.attestCalls.length, 0);
  });
}

for (const receipt of [
  { accepted: null, message: 'timeout' },
  { ...missingQuorum, message: 'FastPay recovery decision rejected: NotYetValid' },
  { ...missingQuorum, code: 'unrelated_rejection' },
  { ...missingQuorum, accepted: true },
]) {
  test(`do not retry uncertain or unrelated decision: ${JSON.stringify(receipt)}`, async () => {
    const f = fixture();
    f.receipts.splice(0, 2, receipt);
    await assert.rejects(f.builder.recoverFastPay({ signed_order: f.signedOrder }), isPending);
    assert.equal(f.submissions.length, 1);
    assert.equal(f.attestCalls.length, 0);
  });
}

test('quorum returns without waiting for a slow fourth validator', async () => {
  const f = fixture();
  const original = f.rpc.ownedCancelAttestV3;
  f.rpc.ownedCancelAttestV3 = (json, id) => id === 'v3'
    ? new Promise(() => {}) : original(json, id);
  const result = await f.builder.recoverFastPay({ signed_order: f.signedOrder });
  assert.equal(result.status, 'cancelled');
  assert.equal(f.submissions[1].operation.request.cancel_attestations.length, 3);
});

for (const change of ['validator', 'lock', 'inputs', 'domain', 'epoch', 'signature', 'schema']) {
  test(`reject mismatched ${change} attestation and keep partial quorum pending`, async () => {
    const f = fixture();
    const original = f.rpc.ownedCancelAttestV3;
    f.rpc.ownedCancelAttestV3 = async (json, id) => {
      const response = await original(json, id);
      if (id === 'v2' || id === 'v3') {
        const a = response.result;
        if (change === 'validator') a.validator_id = 'v0';
        if (change === 'lock') a.lock_id = 'd'.repeat(96);
        if (change === 'inputs') a.inputs = [{ id: 'other-object', version: 1 }];
        if (change === 'domain') a.domain = { ...domain, registry_id: 'e'.repeat(96) };
        if (change === 'epoch') a.committee_epoch += 1;
        if (change === 'signature') a.signature_hex = '';
        if (change === 'schema') a.schema = 'wrong-schema';
      }
      return response;
    };
    await assert.rejects(f.builder.recoverFastPay({ signed_order: f.signedOrder }), error =>
      isPending(error) && /2\/3/.test(error.message));
    assert.equal(f.submissions.length, 1, 'never submit partial attestations');
  });
}

test('validator refusal during committee overlap stays pending', async () => {
  const f = fixture();
  f.rpc.ownedCancelAttestV3 = async () => ({ ok: false, error: {
    message: 'FastPay cancellation must wait until exactly one committee can certify these inputs',
  } });
  await assert.rejects(f.builder.recoverFastPay({ signed_order: f.signedOrder }), isPending);
  assert.equal(f.submissions.length, 1);
});

test('roster mismatch prevents attestations and a second decision', async () => {
  const f = fixture();
  f.rpc.validators = async () => ({ ok: true, result: validators.slice(0, 2) });
  await assert.rejects(f.builder.recoverFastPay({ signed_order: f.signedOrder }), isPending);
  assert.equal(f.attestCalls.length, 0);
  assert.equal(f.submissions.length, 1);
});

test('a second rejection remains pending rather than looping or claiming success', async () => {
  const f = fixture();
  f.receipts.splice(0, 2, missingQuorum, missingQuorum);
  await assert.rejects(f.builder.recoverFastPay({ signed_order: f.signedOrder }), isPending);
  assert.equal(f.submissions.length, 2);
});

test('expired receipt at a rotated committee uses current committee, not the order epoch', async () => {
  const f = fixture();
  f.capabilities.committee_epoch = 8;
  f.capabilities.domain = { ...domain, registry_id: 'd'.repeat(96) };
  assert.equal((await f.builder.recoverFastPay({ signed_order: f.signedOrder })).status, 'cancelled');
  assert.equal(f.submissions[1].operation.request.cancel_attestations[0].committee_epoch, 8);
  assert.equal(f.signedOrder.signed_order.order.recovery.committee_epoch, 7);
});

test('committee rotation during collection leaves the recovery pending', async () => {
  const f = fixture();
  const original = f.rpc.ownedCancelAttestV3;
  f.rpc.ownedCancelAttestV3 = async (...args) => {
    const result = await original(...args);
    queueMicrotask(() => { f.capabilities.committee_epoch = 8; });
    return result;
  };
  await assert.rejects(f.builder.recoverFastPay({ signed_order: f.signedOrder }), isPending);
  assert.equal(f.submissions.length, 1);
});
