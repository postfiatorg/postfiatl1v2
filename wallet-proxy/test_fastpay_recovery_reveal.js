'use strict';
require('./isolated-test-home');

const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const { once } = require('node:events');
const fs = require('node:fs');
const net = require('node:net');
const { tmpdir } = require('node:os');
const { join } = require('node:path');
const { test } = require('node:test');
const { setImmediate: nextTurn } = require('node:timers/promises');
const fixture = require('./fixtures/fastpay-transfer');
const { FastpayCertificateOutbox } = require('./fastpay-certificate-outbox');
const { create } = require('./rpc-routing');

async function fleetTest(t, options = {}) {
  const payment = await fixture(true, 4, { recoveryFiling: true, ...options });
  const { roster, acks, cert } = payment;
  const file = join(fs.mkdtempSync(join(tmpdir(), 'fastpay-reveal-')), 'box');
  const servers = [], fleet = [];
  const state = { fleet, ...payment, height: 10, accepts: 4, filings: [], applies: 0, compact: 15,
    redemption: null, recoveryStatus: 'open_or_unknown', policy: { max_validity_blocks: 10, max_recovery_blocks: 10 } };
  const stop = () => {
    state.router?.stopUpstreamRpc();
    state.box?.close();
  };
  state.open = () => {
    stop();
    state.box = new FastpayCertificateOutbox(file, { wal: true, expireMarginBlocks: 16 });
    state.router = create({
      crypto, fs, net, FASTPAY_CERTIFY_ENABLED: true, FASTPAY_CERTIFICATE_FINALITY_ENABLED: true,
      fastpayCertificateOutbox: state.box, RPC_FLEET: fleet, RPC_FLEET_CONFIGURED: true,
      TCP_TIMEOUT_MS: 2500, FASTPAY_ROUTE_TIMEOUT_MS: 1000, FASTPAY_CERTIFICATE_RETRY_MS: 60_000,
      FASTPAY_FLEET_STATUS_CACHE_MS: 10000, FINALITY_METHODS: new Set(),
    });
  };
  t.after(() => {
    stop();
    servers.forEach(s => s.close());
    fs.rmSync(join(file, '..'), { recursive: true, force: true });
  });
  for (const [index, { validator_id }] of roster.validators.entries()) {
    const server = net.createServer(socket => {
      let line = '';
      socket.on('data', chunk => {
        line += chunk;
        if (!line.includes('\n')) return;
        const { id, method, params } = JSON.parse(line);
        let result, error;
        if (method === 'status') {
          result = { validator_id, block_height: index === 0 && !state.converged ? 999 : state.height, state_root: 'root',
            block_tip_hash: 'tip', fastpay_compact_recovery_activation_height: state.disagree && index === 1 ? 1 : state.compact,
            fastpay_redemption_v1_activation_height: state.redemption };
        } else if (method === 'fastpay_recovery_committee') {
          result = { schema: 'postfiat-fastpay-recovery-committee-v1', active: true, committee: roster, policy: state.policy };
        } else if (method === 'owned_recovery_status') {
          result = { schema: 'postfiat-fastpay-recovery-status-v1', lock_id: params.lock_id, status: state.recoveryStatus };
        } else if (method === 'owned_apply_v3' || method === 'owned_unwrap_apply_v3') {
          state.applies++;
          if (state.advance) state.height = state.advance;
          if (index > state.accepts) error = { code: method + '_failed' };
          else result = acks[index];
        } else {
          assert.equal(method, 'mempool_submit_fastlane_primary_finality');
          assert.deepEqual(Object.keys(params), ['fastlane_primary_json']);
          const filing = JSON.parse(params.fastlane_primary_json);
          state.filings.push(filing.operation);
          if (state.refuse) error = { code: state.refuse };
          else {
            const tx_id = 'ab'.repeat(48);
            const code = state.code || 'fastpay_recovery_certificate_revealed';
            result = { tx_id, finality: { confirmed: true, receipt: { tx_id, accepted: true, code } } };
          }
        }
        socket.end(JSON.stringify({ id, ok: !error, result, error }) + '\n');
      });
    });
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    servers.push(server);
    fleet.push({ validatorId: validator_id, host: '127.0.0.1', port: server.address().port });
  }
  state.open();
  state.send = (value = cert, suffix = '') => state.router.broadcastFastpayMutation({
    version: 'postfiat-local-rpc-v1', id: 'cert', method: options.unwrap ? 'owned_unwrap_apply_v3' : 'owned_apply_v3',
    params: { cert_json: JSON.stringify(value) + suffix, ...(!options.unwrap && { return_on_durable_enqueue: true }) },
  });
  return state;
}

test('fresh tip, last block refusal, one post-expiry check and one reveal per lock across restart', async t => {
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
  assert.deepEqual(f.filings, [{ kind: 'fast_pay_recovery_reveal', certificate: { operation: 'transfer', certificate: f.cert } }]);
  f.open();
  f.refuse = null;
  const responses = await Promise.all([f.send(), f.send(f.cert, ' '), f.send({ ...f.cert, votes: f.votes })]);
  assert(responses.every(r => !r.ok && r.error.reveal_status === 'revealed' && !r.error.certificate_final));
  assert.equal(f.filings.length, 2, 'busy permits immediate retry, aliases coalesce');
  assert.equal(f.applies, f.quorum);
  f.open();
  f.height = 14;
  assert.equal((await f.send()).error.status, 'revealed');
  assert.equal(f.filings.length, 2);
  f.height = 39;
  f.code = 'fastpay_recovery_confirmed';
  const confirmed = await f.send();
  assert.equal(confirmed.result.status, 'confirmed');
  assert.equal(confirmed.result.certificate_final, false);
  assert.equal(f.filings.at(-1).kind, 'fast_pay_compact_recovery_decision');
  f.open();
  assert.deepEqual(f.box.expired(), []);
  assert.equal(f.box.archived()[0].request.params.cert_json, JSON.stringify(f.cert));
  assert.equal((await f.send()).result.settled, true);
  assert.equal(f.applies, f.quorum);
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
  assert.equal(f.applies, 6);
  assert.equal(f.filings[0].kind, 'fast_pay_compact_recovery_reveal');
  assert(f.filings[0].compact.length > 0);
});

test('height crossing during direct quorum suppresses the final response', async t => {
  const f = await fleetTest(t);
  f.advance = 11;
  assert.equal((await f.send()).error.certificate_final, false);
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
    f.accepts = stored ? 0 : 4;
    const result = await f.send();
    assert.equal(result.result.status, 'confirmed');
    assert.equal(result.result.certificate_final, false);
    assert.equal(result.result.apply_acknowledgements.length, f.quorum);
    assert.equal(f.applies, stored ? 3 : 6);
    assert.equal(f.filings.length, 0);
    assert.equal(f.box.pending().length, 0);
    f.open();
    assert.equal(f.box.archived()[0].status, 'confirmed');
    assert.equal((await f.send()).result.settled, true);
    assert.equal(f.applies, stored ? 3 : 6);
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
  assert.equal(f.applies, f.quorum);
  const other = await f.make({ nonce: 51 });
  f.recoveryStatus = 'cancelled';
  assert.equal((await f.send(other.cert)).error.status, 'cancelled');
  assert.equal(f.box.expired().length, 1);
  assert.equal(f.box.archived()[1].status, 'cancelled');
  assert.equal(f.filings.length, 0);

  // A later switch also covers older unfiled certificates.
  f.recoveryStatus = 'open_or_unknown';
  f.redemption = 40;
  f.code = 'fastpay_recovery_confirmed';
  assert.equal((await f.send()).result.status, 'confirmed');
  assert.equal(f.filings.at(-1).kind, 'fast_pay_compact_recovery_reveal');
  f.open();
  assert.equal(f.box.expired().length, 0);
  assert.equal(f.box.archived().length, 2);
});

test('redemption at close files a full certificate, retries only a new block after a sent refusal', async t => {
  const f = await fleetTest(t);
  Object.assign(f, { height: 21, accepts: 0, compact: null, redemption: 22, refuse: 'rpc_finality_submit_failed' });
  assert.equal((await f.send()).error.status, 'failed');
  f.open();
  assert.equal((await f.send()).error.status, 'failed');
  assert.equal(f.filings.length, 1);
  assert.deepEqual(f.filings[0].certificate.certificate, f.cert);
  Object.assign(f, { height: 50, refuse: null, code: 'fastpay_recovery_confirmed' });
  assert.equal((await f.send()).result.status, 'confirmed');
  assert.equal(f.filings.length, 2);
  assert.equal(f.box.expired().length, 0);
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
  assert.deepEqual(f.filings.map(r => r.certificate.certificate.order.recovery.lock_id), [urgent.id, f.id]);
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
  assert.equal(f.filings.length, 1);
  assert.equal(f.applies, 3);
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
  assert.equal(f.filings.length, 1);
  assert.equal(f.applies, 8);
});
