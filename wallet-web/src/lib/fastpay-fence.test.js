import test from 'node:test';
import assert from 'node:assert/strict';
import { TxBuilder } from './tx-builder.js';
import { fastPayStatusLabel } from './fastpay.js';
import { fenceFixture } from './fastpay-fence.fixture.test.mjs';

for (const unwrap of [false, true]) {
  const fixture = fenceFixture(unwrap);
  const { committee, certificate, signed_order, response, answer } = fixture;
  const kind = signed_order.operation;
  const recover = (answers, pending, roster = committee) => new TxBuilder({
    ownedApplyV3: async () => ({ ok: true, result: { status: 'confirmed' } }),
    ownedUnwrapApplyV3: async () => ({ ok: true, result: { status: 'confirmed' } }),
    fastpayRecoveryCommittee: async () => ({ ok: true, result: { committee: roster, height: 100 } }),
    ownedFenceStatus: async lock => {
      assert.equal(lock, certificate.order.recovery.lock_id);
      return response(answers);
    },
    status: async () => ({ ok: true, result: { block_height: 100 } }),
    ownedRecoveryStatus: async () => ({ ok: true, result: { status: 'confirmed' } }),
    ownedRecoveryCapabilities: async () => ({ ok: true, result: { current_height: 100 } }),
  }).recoverFastPay(pending);

  for (const outcome of ['confirmed', 'cancelled']) {
    const answers = [0, 1, 2].map(i => answer(i, outcome));
    test(`${kind} verifies a signed v2 ${outcome} quorum with or without a local certificate`, async () => {
      for (const record of [{ certificate }, { signed_order }]) {
        const result = await recover([answer(3, 'cancelled', { fence_digest: 'ff'.repeat(48) }), ...answers], record);
        assert.equal(result.status, outcome);
        assert.equal(fastPayStatusLabel(result), outcome === 'confirmed' ? 'final' : 'cancelled');
      }
    });
    test(`${kind} rejects invalid, stale, duplicate or disagreeing signed ${outcome} answers`, async () => {
      const badSignature = structuredClone(answers[2]);
      badSignature.status.signature_hex = '00'.repeat(badSignature.status.signature_hex.length / 2);
      for (const bad of [
        badSignature, answers[0], { ...answers[2], validator_id: 'v3' },
        answer(2, outcome, { lock_id: 'ff'.repeat(48) }),
        answer(2, outcome, { operation: unwrap ? 'transfer' : 'unwrap' }),
        answer(2, outcome, { observed_height: 99 }),
        answer(2, outcome, { anchored_at_or_before_height: 103 }),
        answer(2, outcome, { committee_epoch: 8 }),
        answer(2, outcome, { fence_digest: 'de'.repeat(48) }),
        answer(2, outcome === 'confirmed' ? 'cancelled' : 'confirmed'),
        answer(2, outcome, { unsigned: true }),
      ]) {
        assert.equal((await recover([answers[0], answers[1], bad], { certificate })).status, 'pending');
      }
      const substituted = structuredClone(committee);
      substituted.validators[3].public_key_hex = 'aa'.repeat(unwrap ? 2592 : 1952);
      for (const roster of [substituted, { ...committee, quorum: 1 }]) {
        assert.equal((await recover(answers, { signed_order }, roster)).status, 'pending');
      }
    });
  }
  test(`${kind} requires the local order digest and agreement on the anchored certificate`, async () => {
    const votes = [0, 1, 2].map(i => answer(i, 'confirmed'));
    const confirmed = votes[0].status.decision.confirmed;
    const wrong = [0, 1, 2].map(i => answer(i, 'confirmed', {
      decision: { confirmed: { ...confirmed, order_digest: '00'.repeat(48) } },
    }));
    assert.equal((await recover(wrong, { signed_order })).status, 'pending');
    votes[2] = answer(2, 'confirmed', { decision: { confirmed: { ...confirmed, certificate_digest: '00'.repeat(48) } } });
    assert.equal((await recover(votes, { certificate })).status, 'pending');
  });
}
