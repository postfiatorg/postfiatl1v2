'use strict';
require('./isolated-test-home');

const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const { test } = require('node:test');
const { setImmediate: nextTurn } = require('node:timers/promises');
const { verifyTransfer } = require('./fastpay-verification');
const fleetTest = require('./fixtures/fastpay-fleet');
const fixture = require('./fixtures/fastpay-transfer');

for (const failure of ['refuseFiling', 'dropFiling']) {
  test(`recovery sends identical filings to two validators when proposer v2 fails (${failure})`, async t => {
    const f = await fleetTest(t, { keepAlive: true });
    // At tip 13 the next proposer is v2. v0 reports a different tip.
    Object.assign(f, { height: 13, [failure]: 2 });
    assert.equal((await f.send()).error.status, 'revealed');
    assert.equal(f.submissions.length, 2);
    const targets = new Set(f.submissions.map(r => r.validator_id));
    assert.equal(targets.size, 2);
    assert(targets.has('v2') && !targets.has('v0'));
    assert.equal(f.submissions[0].json, f.submissions[1].json);
    assert.equal(f.submissions[0].id, f.submissions[1].id);
  });
}

test('a failed filing retries at the same height after a refusal and restart', async t => {
  const f = await fleetTest(t, { keepAlive: true });
  Object.assign(f, { height: 13, refuse: 'rpc_finality_submit_failed' });
  assert.equal((await f.send()).error.status, 'failed');
  assert.equal(f.box.forLock(f.id).reveal.attempted, true);
  f.open();
  f.refuse = null;
  assert.equal((await f.send()).error.status, 'revealed');
  assert.equal(f.box.forLock(f.id).reveal.tip_height, '13');
  assert.equal(f.filings.length, 4);
});

test('recovery uses the last free lane, reports busy at zero and releases each lane independently', async t => {
  const f = await fleetTest(t, { keepAlive: true, connections: 1, itemMs: 1000 });
  const second = await f.make();
  const third = await f.make();
  Object.assign(f, { height: 13, holdFilings: [] });
  const first = f.send();
  await waitUntil(() => f.holdFilings.length === 2, 'first filing did not start both RPCs');
  const single = f.send(second.cert);
  await waitUntil(() => f.holdFilings.length === 3, 'last free lane unused');
  assert.equal(new Set(f.submissions.map(r => r.validator_id)).size, 3);
  assert.equal((await f.send(third.cert)).error.status, 'failed');
  assert.equal(f.box.forLock(third.id).reveal.code, 'rpc_upstream_busy');
  assert.equal(f.filings.length, 3);
  f.holdFilings[0]();
  assert.equal((await first).error.status, 'revealed', 'waited for the slower validator');
  f.holdFilings[2]();
  assert.equal((await single).error.status, 'revealed');
  // The slow copy fails after the other copy succeeded.
  for (const socket of f.held) socket.destroy();
  f.holdFilings = null;
  assert.equal((await f.send(third.cert)).error.status, 'revealed');
  assert.equal(f.filings.length, 5);
});

test('epoch 2 absence quorum reveals an epoch 1 certificate before close after rotation', async t => {
  const f = await fleetTest(t, { size: 6 });
  const next = await fixture(true, 4, { recoveryFiling: true, epoch: 2 });
  f.height = 11;
  assert.equal((await f.send()).error.status, 'pending'); // Warm both epoch and active caches.
  f.height = 13;
  f.activeRoster = next.roster;
  assert.equal((await f.send()).error.status, 'pending', 'old signatures cannot establish absence');
  const absent = i => next.fence(i, f.height, null, { lock_id: f.id });
  f.answer = i => f.fence(i, f.height, null, {
    committee_epoch: 2, registry_root: next.roster.registry_root,
  });
  assert.equal((await f.send()).error.status, 'pending', 'epoch 1 keys cannot sign as epoch 2');
  f.answer = i => i < next.quorum - 1 ? absent(i) : null;
  assert.equal((await f.send()).error.status, 'pending');
  assert.equal(f.filings.length, 0);
  f.answer = i => i < next.quorum ? absent(i) : null;
  assert.equal((await f.send()).error.status, 'revealed');
  assert(f.height + 1 < f.cert.order.recovery.recovery_closes_at_height);
  assert.equal(f.filings.length, 2);
  assert.deepEqual(f.filings[0], { kind: 'fast_pay_recovery_reveal', certificate: { operation: 'transfer', certificate: f.cert } });
  f.open();
  f.height = 16;
  f.answer = i => i < next.quorum ? f.fence(i, f.height, 'confirmed') : null;
  assert.equal((await f.send()).error.status, 'pending', 'three original signers cannot decide a six-seat order');
  f.answer = i => f.fence(i, f.height, 'confirmed');
  assert.equal((await f.send()).result.status, 'confirmed', 'the decision still needs the original committee');
});

test('one silent seat cannot exhaust a five-block recovery window', { timeout: 6000 }, async t => {
  const f = await fleetTest(t, { size: 6, close: 17, tcpTimeoutMs: 30_000 });
  // v3 would be the preferred proposer for block 15. It never replies.
  Object.assign(f, { height: 13, converged: true, silent: 3, compact: null });
  const clock = setInterval(() => f.height++, 1000);
  t.after(() => clearInterval(clock));
  assert.equal((await f.send()).error.status, 'revealed');
  clearInterval(clock);
  assert.equal(f.fences, 5);
  assert(f.height >= 14 && f.height + 1 < f.cert.order.recovery.recovery_closes_at_height);
  assert.equal(f.box.forLock(f.id).reveal.tip_height, String(f.height));
  assert.equal(f.filings[0].kind, 'fast_pay_recovery_reveal');
  Object.assign(f, { height: 16, code: 'fastpay_recovery_confirmed' });
  assert.equal((await f.send()).result.status, 'confirmed');
  assert.equal(f.filings.at(-1).request.submitted_at_height, 17);
});

test('a fresh height crossing close switches to confirmation even with a warm cache', async t => {
  const f = await fleetTest(t, { cacheMs: 1000 });
  Object.assign(f, { height: 13, compact: null });
  assert.equal((await f.send()).error.status, 'revealed');
  f.open();
  Object.assign(f, { height: 20, code: 'fastpay_recovery_confirmed', recoveryStatus: 'certificate_revealed' });
  f.answer = i => {
    f.height = 21;
    return f.fence(i, 20, null);
  };
  assert.equal((await f.send()).result.status, 'confirmed');
  assert.equal(f.filings.at(-1).kind, 'fast_pay_recovery_decision');
  assert.equal(f.filings.at(-1).request.submitted_at_height, 22);
});

for (const absentFirst of [true, false]) {
  test(`five absences and one confirmation file while pending, absence first = ${absentFirst}`, async t => {
    const f = await fleetTest(t, { size: 6, wal: absentFirst });
    f.converged = true;
    assert.equal((await f.send()).result.certificate_final, true);
    await nextTurn();
    const original = f.box.forLock(f.id);
    f.height = 15;
    f.answer = i => f.fence(i, f.height, i === 5 ? 'confirmed' : null);
    f.delayFence = i => absentFirst ? i === 5 : i !== 5;
    if (!absentFirst) f.refuse = 'rpc_finality_submit_failed';
    assert.equal((await f.send()).error.status, 'pending');
    assert(f.height + 1 < f.cert.order.recovery.recovery_closes_at_height);
    assert.equal(f.filings[0].kind, 'fast_pay_compact_recovery_reveal');
    f.open();
    assert.deepEqual(f.box.terminal(original), original.terminal_result);
    assert.equal((await f.send()).error.status, 'pending');
    assert.equal(f.filings.length, absentFirst ? 2 : 4, 'only a failed filing can retry at the same height');
    if (absentFirst) {
      Object.assign(f, { height: 21, recoveryStatus: 'certificate_revealed', code: 'fastpay_recovery_confirmed' });
      assert.equal((await f.send()).error.status, 'pending', 'a receipt cannot settle a disputed fence');
      assert.equal(f.filings.at(-1).kind, 'fast_pay_compact_recovery_decision');
      f.open();
    }
    // Even if the dissenting seat goes away, only a signed decision can settle the dispute.
    f.answer = i => i === 5 ? null : f.fence(i, f.height, null);
    f.height = 39;
    f.recoveryStatus = 'open_or_unknown';
    assert.equal((await f.send()).error.status, 'pending');
    f.open();
    assert.deepEqual(f.box.forLock(f.id).terminal_result, original.terminal_result);
    f.answer = i => i === 5 ? null : f.fence(i, f.height, 'confirmed');
    assert.equal((await f.send()).result.status, 'confirmed');
    assert.equal(f.box.forLock(f.id).status, 'confirmed');
  });
}

test('a minority decision contests rotated absence in either arrival order', async t => {
  const f = await fleetTest(t, { size: 6 });
  const next = await fixture(true, 4, { recoveryFiling: true, epoch: 2 });
  f.converged = true;
  const direct = await f.send();
  await nextTurn();
  const original = f.box.forLock(f.id);
  assert.equal(original.terminal_result.certificate_id, direct.result.certificate_id);
  f.activeRoster = next.roster;
  f.height = 15;
  f.refuse = 'rpc_finality_submit_failed';
  for (const decision of ['confirmed', 'cancelled']) {
    for (const absentFirst of [true, false]) {
      f.height++;
      const absent = [0, 1, 2].map(i => next.fence(i, f.height, null, { lock_id: f.id }));
      const answers = [...absent, null, f.fence(4, f.height, decision),
        decision === 'confirmed' ? f.fence(5, f.height, decision) : null];
      f.answer = i => answers[i];
      f.delayFence = i => absentFirst ? i >= 4 : i < 3;
      const before = f.filings.length;
      assert.equal((await f.send()).error.status, 'pending');
      assert.equal(f.filings.length, before + 2);
      assert.equal(f.filings.at(-1).kind, 'fast_pay_compact_recovery_reveal');
      f.open();
      assert.deepEqual(f.box.terminal(original), original.terminal_result);
    }
  }
});

test('a signed quorum for the same order with a different certificate settles it', async t => {
  const f = await fleetTest(t);
  const other = await verifyTransfer({ ...f.cert, votes: f.votes.slice(1) }, f);
  assert.notEqual(other.certificateDigest, f.certificate_digest);
  f.height = 16;
  const confirmed = { order_digest: other.orderDigest, certificate_digest: other.certificateDigest };
  f.answer = i => f.fence(i, f.height, 'confirmed', {
    decision: { confirmed: { ...confirmed, order_digest: 'aa'.repeat(48) } },
  });
  assert.equal((await f.send()).error.status, 'pending');
  f.answer = i => f.fence(i, f.height, 'confirmed', { decision: { confirmed } });
  const response = await f.send();
  assert.equal(response.result.status, 'confirmed');
  assert.equal(response.result.certificate_final, false);
  assert.equal(response.result.settled, true);
  f.open();
  assert.equal(f.box.forLock(f.id).status, 'confirmed');
  assert.equal(f.filings.length, 0);
});

test('fresh tip, last block refusal, signed post-expiry checks and one reveal per lock across restart', async t => {
  const f = await fleetTest(t);
  f.height = 4;
  await f.router.collectFastpayFleetStatuses(f.fleet);
  f.height = 11;
  const pending = await f.send();
  assert.equal(pending.ok, false);
  assert.equal(pending.error.certificate_final, false);
  f.height = 12;
  assert.equal((await f.send()).ok, false);
  assert.equal(f.applies, 0);
  assert.equal(f.box.pending().length, 1);
  f.height = 13;
  f.accepts = 0;
  f.refuse = 'rpc_finality_submit_busy';
  assert.equal((await f.send()).error.reveal_status, 'failed');
  assert.equal(f.filings.length, 2);
  assert.deepEqual(f.filings[0], { kind: 'fast_pay_recovery_reveal', certificate: { operation: 'transfer', certificate: f.cert } });
  f.open();
  f.refuse = null;
  const responses = await Promise.all([f.send(), f.send(f.cert, ' '), f.send({ ...f.cert, votes: f.votes })]);
  assert(responses.every(r => !r.ok && r.error.reveal_status === 'revealed' && !r.error.certificate_final));
  assert.equal(f.filings.length, 4, 'busy permits immediate retry, aliases coalesce');
  assert.equal(f.applies, 0);
  f.open();
  f.height = 14;
  assert.equal((await f.send()).error.status, 'revealed');
  assert.equal(f.filings.length, 4);
  f.height = 39;
  f.recoveryStatus = 'certificate_revealed';
  f.code = 'fastpay_recovery_confirmed';
  const confirmed = await f.send();
  assert.equal(confirmed.result.status, 'confirmed');
  assert.equal(confirmed.result.certificate_final, false);
  assert.equal(f.filings.at(-1).kind, 'fast_pay_compact_recovery_decision');
  f.open();
  assert.deepEqual(f.box.expired(), []);
  assert.equal(f.box.archived()[0].request.params.cert_json, JSON.stringify(f.cert));
  assert.equal((await f.send()).result.settled, true);
  assert.equal(f.applies, 0);
});

test('terminal replay after expiry checks validators despite pre-expiry quorum', async t => {
  const f = await fleetTest(t);
  const result = (await f.send()).result;
  assert.equal(result.certificate_final, true, 'two blocks allow direct quorum');
  assert.equal(result.durable, undefined);
  f.open();
  f.height = 11;
  assert.equal((await f.send()).ok, false);
  f.height = 14;
  f.accepts = 0;
  assert.equal((await f.send()).error.status, 'revealed');
  assert.equal(f.applies, 3);
  assert.equal(f.filings[0].kind, 'fast_pay_compact_recovery_reveal');
  assert(f.filings[0].compact.length > 0);
});

for (const remaining of [2, 3, 4]) {
  test(`direct quorum forces a fresh height with ${remaining} blocks left`, async t => {
    const f = await fleetTest(t, { cacheMs: 1000 });
    f.height = 12 - remaining;
    f.advance = 11;
    const response = await f.router.broadcastFastpayMutation({
      id: 'direct', method: 'owned_apply_v3', params: { cert_json: JSON.stringify(f.cert) },
    });
    assert.equal(response.error.certificate_final, false);
    assert.equal(response.error.status, 'pending');
    assert(f.statuses >= 2 * f.quorum);
    await nextTurn();
  });
}

test('a cached final receipt is withheld if the next height read crosses the cutoff', async t => {
  const f = await fleetTest(t, { cacheMs: 1000, wal: false });
  f.height = 8;
  const request = { id: 'replay', method: 'owned_apply_v3', params: { cert_json: JSON.stringify(f.cert) } };
  assert.equal((await f.router.broadcastFastpayMutation(request)).result.certificate_final, true);
  f.height = 11;
  assert.equal((await f.router.broadcastFastpayMutation(request)).error.status, 'pending');
  assert.equal(f.applies, f.quorum);
});

test('a sixth validator 60 ms behind the height quorum completes delivery when one seat refuses', async t => {
  const f = await fleetTest(t, { size: 6 });
  Object.assign(f, { converged: true, slowStatus: 0, accepts: 4 });
  const response = await f.send();
  assert.equal(response.result.certificate_final, true);
  assert.equal(f.applies, 6);
  assert.deepEqual(response.result.apply_acknowledgements.map(a => a.validator_id), ['v0', 'v1', 'v2', 'v3', 'v4']);
  await nextTurn();
});

test('a late status on another tip never receives the certificate', async t => {
  const f = await fleetTest(t, { size: 6 });
  Object.assign(f, { slowStatus: 0, accepts: 4 });
  await assert.rejects(f.send(), /4\/5 signed/);
  assert.equal(f.applies, 5);
});

for (const stored of [false, true]) {
  test(`restart after settlement before terminal fsync, stored quorum = ${stored}`, async t => {
    const f = await fleetTest(t);
    f.accepts = 1;
    await assert.rejects(f.send(), /1\/3 signed/);
    const id = f.box.pending()[0].certificate_id;
    if (stored) for (const ack of f.acks.slice(1)) f.box.markApplied(id, ack.validator_id, ack);
    f.open();
    f.height = 44;
    f.decision = 'confirmed';
    const result = await f.send();
    assert.equal(result.result.status, 'confirmed');
    assert.equal(result.result.certificate_final, false);
    assert.deepEqual(result.result.apply_acknowledgements, []);
    assert(f.fences >= f.quorum);
    assert.equal(f.applies, 3);
    assert.equal(f.filings.length, 0);
    assert.equal(f.box.pending().length, 0);
    f.open();
    assert.equal(f.box.archived()[0].status, 'confirmed');
    assert.equal((await f.send()).result.settled, true);
    assert.equal(f.applies, 3);
  });
}

test('legacy expiry preserves the entire record and distinguishes cancellation', async t => {
  const f = await fleetTest(t);
  f.height = 38;
  f.accepts = 0;
  assert.equal((await f.send()).error.status, 'unfiled');
  assert.equal(f.box.pending().length, 1);
  f.height = 39;
  assert.equal((await f.send()).error.status, 'expired');
  f.open();
  assert.equal(f.box.expired()[0].request.params.cert_json, JSON.stringify(f.cert));
  assert.equal(f.applies, 0);
  const other = await f.make({ nonce: 51 });
  f.decision = 'cancelled';
  assert.equal((await f.send(other.cert)).error.status, 'cancelled');
  assert.equal(f.box.expired().length, 1);
  assert.equal(f.box.archived()[1].status, 'cancelled');
  assert.equal(f.filings.length, 0);

  // A later switch also covers older unfiled certificates.
  f.decision = null;
  f.redemption = 40;
  f.code = 'fastpay_recovery_confirmed';
  assert.equal((await f.send()).result.status, 'confirmed');
  assert.equal(f.filings.at(-1).kind, 'fast_pay_compact_recovery_reveal');
  f.open();
  assert.equal(f.box.expired().length, 0);
  assert.equal(f.box.archived().length, 2);
});

test('redemption at close files a full certificate, retries in the same block after a sent refusal', async t => {
  const f = await fleetTest(t);
  Object.assign(f, { height: 21, accepts: 0, compact: null, redemption: 22, refuse: 'rpc_finality_submit_failed' });
  assert.equal((await f.send()).error.status, 'failed');
  f.open();
  assert.equal((await f.send()).error.status, 'failed');
  assert.equal(f.filings.length, 4);
  assert.deepEqual(f.filings[0].certificate.certificate, f.cert);
  Object.assign(f, { height: 50, refuse: null, code: 'fastpay_recovery_confirmed' });
  assert.equal((await f.send()).result.status, 'confirmed');
  assert.equal(f.filings.length, 6);
  assert.equal(f.box.expired().length, 0);
});

for (const [refuse, heights] of [
  ['rpc_finality_submit_busy', [21, 21, 21, 21, 21]],
  ['rpc_finality_submit_failed', [21, 22, 23, 39]],
]) {
  test(`a revealed payment keeps confirming after ${refuse} without a redemption height`, async t => {
    const f = await fleetTest(t);
    f.height = 13;
    assert.equal((await f.send()).error.status, 'revealed');
    Object.assign(f, { compact: null, redemption: undefined, recoveryStatus: 'certificate_revealed', refuse });
    for (const height of heights) {
      f.height = height;
      assert.equal((await f.send()).error.status, 'failed');
      f.open();
      assert.equal(f.box.forLock(f.id).status, 'revealed');
    }
    if (refuse !== 'rpc_finality_submit_busy') f.height++;
    Object.assign(f, { refuse: null, code: 'fastpay_recovery_confirmed' });
    assert.equal((await f.send()).result.status, 'confirmed');
    assert.equal(f.filings.length, 2 * (heights.length + 2));
    assert(f.filings.slice(2).every(op => op.kind === 'fast_pay_recovery_decision'));
    assert.equal(f.box.forLock(f.id).status, 'confirmed');
  });
}

for (const status of ['open_or_unknown', null]) {
  test(`a pruned reveal retires past the margin and stays retired, recovery status = ${status}`, async t => {
    const f = await fleetTest(t);
    f.height = 13;
    assert.equal((await f.send()).error.status, 'revealed');
    Object.assign(f, { height: 38, recoveryStatus: status, refuse: 'rpc_finality_submit_failed' });
    assert.equal((await f.send()).error.status, 'failed', 'still retry through close plus margin');
    assert.equal(f.box.forLock(f.id).status, 'revealed');
    f.open();
    f.height++;
    assert.equal((await f.send()).error.status, 'retired');
    const filings = f.filings.length;
    assert.equal(filings, status === 'open_or_unknown' ? 4 : 6);
    f.open();
    assert.equal(f.box.pendingWindows().length, 0);
    assert.equal(f.box.forLock(f.id).status, 'retired');
    f.redemption = 40;
    f.height++;
    assert.equal((await f.send()).error.status, 'retired');
    assert.equal(f.filings.length, filings, 'redemption cannot reopen a pruned reveal');
  });
}

test('only three refused redemption heights count across busy, unsent and repeated tries', async t => {
  const f = await fleetTest(t);
  Object.assign(f, { height: 21, compact: null, redemption: undefined, refuse: 'rpc_finality_submit_busy' });
  for (let i = 0; i < 4; i++) {
    assert.equal((await f.send()).error.status, 'failed');
    f.open();
  }
  f.hang = f.id;
  const interrupted = f.send();
  const until = Date.now() + 3000;
  while (f.held.size < 2) {
    assert(Date.now() < until, 'submission did not reach the node');
    await nextTurn();
  }
  for (const socket of f.held) socket.destroy();
  assert.equal((await interrupted).error.status, 'failed');
  f.open();
  f.hang = null;
  f.refuse = 'rpc_finality_submit_failed';
  for (const [count, height] of [22, 23, 24].entries()) {
    f.height = height;
    f.disagree = true;
    assert.equal((await f.send()).error.status, 'failed');
    f.open();
    assert.equal(f.box.forLock(f.id).reveal.unknown_redemption_attempts ?? 0, count);
    f.disagree = false;
    assert.equal((await f.send()).error.status, 'failed');
    f.open();
    assert.equal((await f.send()).error.status, 'failed');
    const { reveal } = f.box.forLock(f.id);
    assert.equal(reveal.unknown_redemption_attempts, count + 1);
    assert.equal(reveal.last_refused_height, String(height));
  }
  f.height = 38;
  assert.equal((await f.send()).error.status, 'failed');
  assert.equal(f.box.pending().length, 1, 'keep checking for a signed decision through the margin');
  f.height = 39;
  assert.equal((await f.send()).error.status, 'expired');
  f.open();
  assert.equal(f.box.pending().length, 0);
  assert.equal(f.box.forLock(f.id).status, 'expired');
  assert.equal(f.filings.length, 20, 'four busy attempts, a transport failure and refusals at three distinct heights (2 + 2 + 1)');
});

test('an unresolved retired payment resumes only once redemption activates', async t => {
  const f = await fleetTest(t);
  Object.assign(f, { compact: null, redemption: undefined, refuse: 'rpc_finality_submit_failed' });
  for (const height of [21, 22, 23]) {
    f.height = height;
    assert.equal((await f.send()).error.status, 'failed');
  }
  f.height = 39;
  f.recoveryStatus = null;
  assert.equal((await f.send()).error.status, 'retired');
  f.open();
  f.redemption = 41;
  assert.equal((await f.send()).error.status, 'retired');
  assert.equal(f.filings.length, 6);
  Object.assign(f, { height: 40, refuse: null, code: 'fastpay_recovery_confirmed' });
  assert.equal((await f.send()).result.status, 'confirmed');
  assert.deepEqual(f.filings.at(-1).certificate.certificate, f.cert);
  f.open();
  assert.deepEqual(f.box.archived().map(r => r.status), ['confirmed']);
});

test('unwrap admission requires acceptance, valid signatures and bounded policy', async t => {
  const f = await fleetTest(t, { unwrap: true });
  f.accepts = 0;
  await assert.rejects(f.send(), /0\/3 signed/);
  assert.equal(f.box.pending().length, 0);
  const tooLong = await f.make({ unwrap: true, close: 23 });
  await assert.rejects(f.send(tooLong.cert), /policy/);
  f.accepts = 1;
  await assert.rejects(f.send(), /1\/3 signed/);
  assert.equal(f.box.pending().length, 1);
  f.accepts = 0;
  f.height = 13;
  const forged = structuredClone(f.cert);
  forged.votes[0].signature_hex = forged.votes[1].signature_hex;
  await assert.rejects(f.send(forged), /vote/);
  assert.equal(f.filings.length, 0);
  assert.equal((await f.send()).error.status, 'revealed');
  assert.deepEqual(f.filings[0].certificate, { operation: 'unwrap', certificate: f.cert });
});

test('timer handles several expired locks in ascending close order', async t => {
  const f = await fleetTest(t);
  const urgent = await f.make({ close: 16 });
  f.height = 11;
  await f.send();
  await f.send(urgent.cert);
  f.accepts = 0;
  f.height = 13;
  f.router.startFastpayCertificateRecovery();
  const until = Date.now() + 5000;
  while (f.box.pending().some(r => r.status !== 'revealed')) {
    assert(Date.now() < until, 'timer did not finish');
    await nextTurn();
  }
  assert.deepEqual(f.filings.map(r => r.certificate.certificate.order.recovery.lock_id), [urgent.id, urgent.id, f.id, f.id]);
});

test('unsent encoding disagreement releases the same-block budget after restart', async t => {
  const f = await fleetTest(t);
  Object.assign(f, { height: 13, accepts: 0, disagree: true });
  assert.equal((await f.send()).error.status, 'failed');
  assert.equal(f.box.pending()[0].reveal.attempted, false);
  assert.equal(f.filings.length, 0);
  f.open();
  f.disagree = false;
  assert.equal((await f.send()).error.status, 'revealed');
  assert.equal(f.filings.length, 2);
  assert.equal(f.applies, 0);
});

test('complete direct delivery survives cache TTL and the timer reconciles it', async t => {
  const f = await fleetTest(t);
  f.converged = true;
  assert.equal((await f.send()).result.certificate_final, true);
  await nextTurn();
  f.box.now = () => Date.now() + 10 * 86400000;
  assert.equal(f.box.completed().length, 1);
  f.height = 13;
  f.accepts = -1;
  f.router.startFastpayCertificateRecovery();
  const until = Date.now() + 5000;
  while (f.box.forLock(f.id)?.status !== 'revealed') {
    assert(Date.now() < until, 'timer did not reconcile completed delivery');
    await nextTurn();
  }
  assert.equal(f.filings.length, 2);
  assert.equal(f.applies, 4);
});

test('pruning retires the applied effect but a signed anchor quorum still confirms after expiry', async t => {
  const f = await fleetTest(t);
  f.converged = true;
  const direct = await f.send();
  assert.equal(direct.result.certificate_final, true);
  await nextTurn();
  f.open();
  // A block carried this payment. The next block pruned it, so repeat apply refuses.
  f.height = 15;
  f.decision = 'confirmed';
  const settled = await f.send();
  assert.equal(settled.result?.status, 'confirmed');
  assert(f.fences >= f.quorum);
  assert.equal(f.applies, 4);
  f.open();
  f.height++;
  assert.equal((await f.send()).result.settled, true);
  assert.equal(f.filings.length, 0);
});

test('stored pre-expiry receipts without a terminal write cannot prove block inclusion', async t => {
  const f = await fleetTest(t);
  f.accepts = 1;
  await assert.rejects(f.send(), /1\/3 signed/);
  const id = f.box.pending()[0].certificate_id;
  for (const ack of f.acks.slice(1)) f.box.markApplied(id, ack.validator_id, ack);
  f.open();
  f.height = 13;
  assert.equal((await f.send()).error?.status, 'revealed');
  assert(f.fences >= f.quorum);
  assert.equal(f.filings.length, 2);
  assert.equal(f.applies, 3);
});

test('fresh height and direct delivery bypass one silent validator and reuse the quorum', async t => {
  const f = await fleetTest(t, { cacheMs: 1000 });
  f.silent = 0;
  f.height = 7;
  const start = performance.now();
  const deliver = async () => {
    const direct = await f.router.broadcastFastpayMutation({
      id: 'fast', method: 'owned_apply_v3', params: { cert_json: JSON.stringify(f.cert) },
    });
    assert.equal(direct.result?.certificate_final, true);
    const route = await f.router.waitForFastpayConvergedGroup(f.fleet, { committeeEpoch: 1, freshHeight: true });
    assert.equal(route.majority.length, f.quorum);
    assert.equal(f.statuses, f.quorum);
  };
  let timer;
  try {
    await Promise.race([deliver(), new Promise((_, reject) => {
      timer = setTimeout(() => reject(Error('fresh height blocked behind a silent validator')), 800);
    })]);
  } finally { clearTimeout(timer); }
  assert(performance.now() - start < 800);
  await nextTurn();
});

test('a hanging filing does not starve the next expired lock in the same timer pass', async t => {
  const f = await fleetTest(t);
  const urgent = await f.make({ close: 16 });
  f.hang = urgent.id;
  f.height = 11;
  await f.send();
  await f.send(urgent.cert);
  f.height = 13;
  f.router.startFastpayCertificateRecovery();
  const until = Date.now() + 1500;
  while (f.box.forLock(f.id)?.status !== 'revealed') {
    assert(Date.now() < until, 'timer stalled behind the first submission');
    await nextTurn();
  }
  assert.equal(f.filings.length, 4);
  assert.equal(f.box.forLock(urgent.id).status, 'submitting');
  for (const socket of f.held) socket.destroy();
  while (f.box.forLock(urgent.id).status === 'submitting') {
    assert(Date.now() < until + 1000, 'the timed-out submission did not return');
    await nextTurn();
  }
});

test('the timer archives untracked legacy completions for an unknown historical epoch', async t => {
  const f = await fleetTest(t, { wal: false });
  f.converged = true;
  await f.send();
  const [legacy] = f.box.completed();
  delete legacy.witness;
  delete legacy.settlement_tracked;
  f.box.close();
  const snapshot = JSON.parse(fs.readFileSync(f.file));
  snapshot.completed = [legacy];
  fs.writeFileSync(f.file, JSON.stringify(snapshot));
  f.open();
  f.height = 15;
  f.unknownEpoch = true;
  f.router.startFastpayCertificateRecovery();
  const until = Date.now() + 3000;
  while (f.box.deliveredWindows().length) {
    assert(Date.now() < until, 'legacy completion is still pinned');
    await nextTurn();
  }
  f.open();
  assert.equal(f.box.completed().length, 0);
  const [archived] = f.box.archived();
  assert.equal(archived.status, 'retired');
  assert.equal(archived.reason, 'unknown_epoch');
  assert.equal(archived.tip_height, '15');
  assert.deepEqual(archived.request, legacy.request);
  assert.deepEqual(archived.terminal_result, legacy.terminal_result);
  assert.deepEqual(archived.apply_acknowledgements, legacy.apply_acknowledgements);
  assert.equal(f.filings.length, 0);
});

test('split, refused, stale and invalid fence answers leave the direct result intact across restart', async t => {
  const f = await fleetTest(t, { wal: false });
  f.converged = true;
  const direct = await f.send();
  const [original] = f.box.completed();
  assert.equal(original.terminal_result.certificate_id, direct.result.certificate_id);
  assert.equal(f.box.retireLegacyDelivery(original.certificate_id), false);
  f.height = 15;
  const anchored = [0, 1, 2, 3].map(i => f.fence(i, 15 + i, 'confirmed'));
  const absent = [0, 1, 2, 3].map(i => f.fence(i, 15, null));
  for (const minority of [
    [anchored[0], anchored[1], null, absent[3]],
    [anchored[0], anchored[1], f.fence(2, 15, 'confirmed', { fence_digest: 'cd'.repeat(48) }), absent[3]],
    [absent[0], absent[1], f.fence(2, 11, null), anchored[3]],
    [absent[0], absent[1], { ...absent[2], signature_hex: absent[0].signature_hex }, anchored[3]],
    [absent[0], absent[1], { ...absent[2], extra: true }, anchored[3]],
    [absent[0], absent[1], absent[0], anchored[3]],
    [absent[0], absent[1], f.fence(2, 15, null, { committee_epoch: 2 }), anchored[3]],
    [absent[0], absent[1], f.fence(2, 15, null, { chain_id: 'other' }), anchored[3]],
    [absent[0], absent[1], f.fence(2, 15, null, { lock_id: 'ab'.repeat(48) }), anchored[3]],
    [anchored[0], anchored[1], f.fence(2, 15, 'confirmed', { operation: 'unwrap' }), absent[3]],
    [anchored[0], anchored[1], f.fence(2, 15, 'confirmed', { anchored_at_or_before_height: 16 }), absent[3]],
    [anchored[0], anchored[1], f.fence(2, 15, 'confirmed', {
      decision: { confirmed: { ...anchored[2].decision.confirmed, certificate_digest: 'ab'.repeat(48) } },
    }), absent[3]],
  ]) {
    f.answer = i => minority[i];
    assert.equal((await f.send()).error?.status, 'pending');
    assert.equal(f.filings.length, 0);
    f.open();
    assert.deepEqual(f.box.terminal(original), original.terminal_result);
  }
  f.answer = i => i ? anchored[i] : absent[i];
  assert.equal((await f.send()).result.status, 'confirmed');
  assert.equal(f.filings.length, 0);
});

test('fence status signing bytes match the Rust and Python v2 vector', () => {
  const { fenceStatusBytes } = require('./fastpay-verification');
  const bytes = fenceStatusBytes({
    schema: 'postfiat-fastpay-fence-status-v2', chain_id: 'fence-status', genesis_hash: '11'.repeat(48),
    protocol_version: 1, committee_epoch: 3, registry_root: '44'.repeat(48), lock_id: '22'.repeat(48),
    decision: { confirmed: { order_digest: '55'.repeat(48), certificate_digest: '66'.repeat(48) } },
    operation: 'unwrap', fence_digest: '33'.repeat(48), anchored_at_or_before_height: 7, observed_height: 9,
    validator_id: 'validator-0',
  });
  assert.equal(crypto.createHash('sha256').update(bytes).digest('hex'),
    '78a70cda3b47c57f2ce98138145aae1fde90fa4374a057620bc1a40f3c05ea89');
});

test('missing compact filing encoder gives a structured warning before any payment', t => {
  const { checkFilingEncoder } = require('./fastpay-recovery');
  const warnings = [];
  t.mock.method(console, 'warn', line => warnings.push(JSON.parse(line)));
  checkFilingEncoder();
  assert.deepEqual(warnings, []);
  t.mock.method(fs, 'existsSync', file => !file.endsWith('_bg.wasm'));
  checkFilingEncoder();
  assert.equal(warnings[0].event, 'fastpay_compact_recovery_encoder_missing');
  assert.deepEqual(warnings[0].missing, ['postfiat_wallet_wasm_bg.wasm']);
});

async function waitUntil(check, label, ms = 3000) {
  const end = Date.now() + ms;
  while (!check()) {
    assert(Date.now() < end, label);
    await new Promise(resolve => setTimeout(resolve, 10));
  }
}

for (const restart of [false, true]) {
  test(`timer recovers past a silent apply at expiry + 1, restart = ${restart}`, async t => {
    const f = await fleetTest(t, { size: 6, tcpTimeoutMs: 30_000, retryMs: 250, itemMs: 5000, cacheMs: 1000 });
    Object.assign(f, { converged: true, holdFilings: [], holdApply: 4 });
    if (restart) {
      // The timer itself owns this retry. Four stored replies cannot finish delivery.
      f.holdApply = null;
      f.accepts = 3;
      await assert.rejects(f.send(), /4\/5 signed/);
      f.open();
      f.holdApply = f.accepts = 4;
    } else {
      assert.equal((await f.send()).result.certificate_final, true);
    }
    f.router.startFastpayCertificateRecovery();
    await waitUntil(() => f.releaseApply, 'missing pre-expiry delivery');
    f.height = 12;
    await new Promise(resolve => setTimeout(resolve, 300));
    assert.equal(f.fences, 0);
    f.height++;
    await waitUntil(() => f.holdFilings.length, 'timer waited on pre-expiry apply', 2000);
    assert(f.fences >= f.quorum);
    const before = f.box.forLock(f.id);
    assert.equal(before.status, 'submitting');
    assert.equal(before.reveal.tip_height, '13');
    f.releaseApply();
    await waitUntil(() => [...f.held][0].closed, 'late apply did not finish');
    await nextTurn();
    assert.deepEqual(f.box.forLock(f.id), before, 'late reply mutated recovery');
    f.holdFilings[0]();
    await waitUntil(() => f.box.forLock(f.id).status === 'revealed', 'missing reveal');
    f.open();
    assert.equal(f.box.forLock(f.id).status, 'revealed');
    assert.equal(f.filings.length, 2);
  });
}

async function pendingBurst(t, wal) {
  const { once } = require('node:events');
  const { Worker } = require('node:worker_threads');
  const { ml_dsa87 } = await import('@noble/post-quantum/ml-dsa.js');
  const keys = Array.from({ length: 6 }, () => ml_dsa87.keygen());
  const f = await fleetTest(t, { size: 6, committeeKeys: keys, wal, keepAlive: true, itemMs: 5000, tcpTimeoutMs: 30_000 });
  const worker = new Worker(require.resolve('./fixtures/fastpay-load-worker'), {
    workerData: { keys, cert: f.cert, acks: f.acks },
  });
  t.after(() => worker.terminate());
  Object.assign(f, { height: 11, converged: true, compact: null, holdFilings: [] });
  const locks = new Set();
  let firstAcks;
  for (let nonce = 1; nonce <= 40; nonce++) {
    worker.postMessage(nonce);
    const [{ cert, acks }] = await once(worker, 'message');
    firstAcks ??= acks;
    assert.equal((await f.send(cert)).error.status, 'pending');
    locks.add(cert.order.recovery.lock_id);
  }
  f.open();
  assert.equal(locks.size, 40);
  assert.equal(f.box.pendingWindows().length, 40);
  return { f, locks, firstAcks };
}

test('rollback with 40 pending six-seat certificates preserves existing work in JSON and WAL', async t => {
  const { f, firstAcks } = await pendingBurst(t, false);
  // With no fleet size the JSON writer reserves 25 seats, just like d1e8c5ba.
  const { FastpayCertificateOutbox } = require('./fastpay-certificate-outbox');
  const snapshot = fs.readFileSync(f.file);
  assert.equal((await f.send()).error.status, 'pending');
  const extra = f.box.forLock(f.id);
  for (const wal of [false, true]) {
    const path = f.file + (wal ? '.wal' : '.json');
    fs.writeFileSync(path, snapshot);
    let box = new FastpayCertificateOutbox(path, { wal });
    try {
      const pending = box.pending();
      assert.equal(pending.length, 40);
      const [apply, reveal] = pending;
      if (wal) box.enqueue(extra);
      else assert.throws(() => box.enqueue(extra), /pending byte budget exhausted/);
      assert.equal(box.hasPending(extra.certificate_id), wal);
      box.markReveal(reveal.certificate_id, { status: 'revealed', revealed: true, tip_height: '13' });
      const id = apply.certificate_id;
      box.markAppliedBatch(id, firstAcks.map(ack => ({ validatorId: ack.validator_id, acknowledgement: ack })));
      box.close();
      box = new FastpayCertificateOutbox(path, { wal });
      assert.equal(box.pendingRecord(reveal.certificate_id).reveal.status, 'revealed');
      assert.deepEqual(box.pendingRecord(id).apply_acknowledgements, firstAcks);
      box.markTerminal(id, { schema: 'postfiat-fastpay-certificate-finality-v1',
        certificate_id: id, method: apply.method, certificate_final: true,
        certificate_quorum: f.quorum, apply_acknowledgements: firstAcks });
      assert.equal(box.complete(id), true);
      box.finishRecovery(reveal.certificate_id, { status: 'confirmed', tip_height: '22' });
      box.close();
      box = new FastpayCertificateOutbox(path, { wal });
      assert.equal(box.pending().length, wal ? 39 : 38);
      assert.deepEqual(box.completed()[0].apply_acknowledgements, firstAcks);
      assert.equal(box.archived()[0].certificate_id, reveal.certificate_id);
      assert.equal(box.archived()[0].status, 'confirmed');
      t.diagnostic(`JSON snapshot ${snapshot.length} bytes, wal=${wal}, loaded 40, enqueue 41 ${wal ? 'accepted' : 'refused'}, `
        + 'reveal/ack/terminal/complete/archive persisted');
    } finally { box.close(); }
  }
});

test('timer files 40 locks in one window while each block holds responses until a batch arrives', async t => {
  const { f, locks } = await pendingBurst(t, true);
  f.height = 13;
  f.router.startFastpayCertificateRecovery();
  for (let count = 5; count <= locks.size; count += 5) {
    await waitUntil(() => f.holdFilings.length >= 10, 'serial retries starved the next block');
    f.height++;
    for (const reply of f.holdFilings.splice(0, 10)) reply();
  }
  await waitUntil(() => f.box.pending().every(r => r.status === 'revealed'), 'missing filings');
  assert.equal(f.filings.length, 80);
  assert.deepEqual(new Set(f.filings.map(op => op.certificate.certificate.order.recovery.lock_id)), locks);
  assert(f.height < f.cert.order.recovery.recovery_closes_at_height);
});

test('timer reconciles a lost reveal response after restart without filing the same reveal again', async t => {
  const f = await fleetTest(t, { retryMs: 250 });
  Object.assign(f, { height: 13, hang: f.id });
  const interrupted = f.send();
  await waitUntil(() => f.held.size === 2, 'reveal did not reach validator');
  for (const socket of f.held) socket.destroy();
  assert.equal((await interrupted).error.status, 'failed');
  f.open();
  Object.assign(f, { height: 14, hang: null, recoveryStatus: 'certificate_revealed' });
  f.router.startFastpayCertificateRecovery();
  await waitUntil(() => f.box.forLock(f.id).status === 'revealed', 'missing reveal after restart');
  assert.equal(f.filings.length, 2, 'refiled a committed reveal');
  Object.assign(f, { height: 39, decision: 'confirmed' });
  await waitUntil(() => f.box.forLock(f.id).status === 'confirmed', 'missed signed settlement');
  f.open();
  assert.equal(f.box.pendingWindows().length + f.box.deliveredWindows().length, 0);
  assert.equal(f.box.expired().length, 0);
  assert.equal(f.filings.length, 2);
});

test('an unanswered filing releases its lock for a fresh attempt at the next observed tip', async t => {
  const f = await fleetTest(t, { keepAlive: true, tcpTimeoutMs: 30_000, retryMs: 250, itemMs: 150 });
  f.height = 11;
  await f.send();
  Object.assign(f, { height: 13, hang: f.id });
  f.router.startFastpayCertificateRecovery();
  await waitUntil(() => f.held.size, 'first reveal never reached validator');
  await new Promise(resolve => setTimeout(resolve, 750));
  assert.equal(f.filings.length, 2);
  Object.assign(f, { height: 14, hang: null });
  await waitUntil(() => f.box.forLock(f.id).status === 'revealed', 'still blocked by the first filing', 1800);
  assert.equal(f.filings.length, 4);
});

test('a recorded reveal leaves timer capacity free until its first confirmation block', async t => {
  const f = await fleetTest(t, { retryMs: 250 });
  Object.assign(f, { height: 13, compact: null });
  assert.equal((await f.send()).error.status, 'revealed');
  const fences = f.fences;
  const statuses = f.statuses;
  f.router.startFastpayCertificateRecovery();
  await waitUntil(() => f.statuses > statuses + f.fleet.length, 'timer did not poll for close');
  assert.equal(f.fences, fences, 'rechecked a reveal before confirmation was possible');
  Object.assign(f, { height: 21, recoveryStatus: 'certificate_revealed', code: 'fastpay_recovery_confirmed' });
  await waitUntil(() => f.box.forLock(f.id).status === 'confirmed', 'missed first confirmation block');
  assert.equal(f.filings.length, 4);
  assert.equal(f.filings.at(-1).request.submitted_at_height, 22);
});

test('a stalled batch limits in-flight confirmations and rotates on release', async t => {
  const f = await fleetTest(t, { keepAlive: true, retryMs: 250, itemMs: 5000, tcpTimeoutMs: 30_000 });
  Object.assign(f, { height: 13, compact: null, converged: true });
  for (let i = 0; i < 8; i++) {
    assert.equal((await f.send((await f.make()).cert)).error.status, 'revealed');
  }
  Object.assign(f, { height: 21, recoveryStatus: 'certificate_revealed',
    code: 'fastpay_recovery_confirmed', holdFilings: [] });
  const submitted = f.submissions.length;
  f.router.startFastpayCertificateRecovery();
  for (const size of [3, 3, 2]) {
    const start = f.submissions.length;
    await waitUntil(() => f.holdFilings.length >= size, 'no confirmation batch');
    await new Promise(resolve => setTimeout(resolve, 550));
    const locks = new Set(f.submissions.slice(start).map(r => r.id));
    assert.equal(locks.size, size, 'queued extra height-specific requests behind live confirmations');
    assert.equal(f.holdFilings.length, size * 2);
    f.height++;
    for (const reply of f.holdFilings.splice(0)) reply();
  }
  await waitUntil(() => f.box.archived().length === 8, 'not all locks confirmed');
  assert.equal(new Set(f.submissions.slice(submitted).map(r => r.id)).size, 8);
});
