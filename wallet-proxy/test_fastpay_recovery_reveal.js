'use strict';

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

test('direct quorum, recovery reveal and guarded sweep use the converged tip', async t => {
  const { cert, roster, acks, quorum } = await fixture(true, 4, { recoveryFiling: true });
  const dir = fs.mkdtempSync(join(tmpdir(), 'fastpay-reveal-'));
  const file = join(dir, 'box');
  const servers = [], fleet = [], reveals = [], alerts = [];
  const originalError = console.error;
  t.mock.method(console, 'error', line => {
    if (line.startsWith('{')) alerts.push(JSON.parse(line));
    else originalError(line);
  });
  let height = 10, refuseApply = false, refuseReveal = true, box, router;
  const open = () => {
    router?.stopUpstreamRpc();
    box?.close();
    box = new FastpayCertificateOutbox(file, { wal: true, expireMarginBlocks: 16 });
    router = create({
      crypto, fs, net, FASTPAY_CERTIFY_ENABLED: true, FASTPAY_CERTIFICATE_FINALITY_ENABLED: true,
      fastpayCertificateOutbox: box, RPC_FLEET: fleet, RPC_FLEET_CONFIGURED: true,
      TCP_TIMEOUT_MS: 2500, FASTPAY_ROUTE_TIMEOUT_MS: 1000, FASTPAY_CERTIFICATE_RETRY_MS: 60_000,
      FASTPAY_FLEET_STATUS_CACHE_MS: 0, FINALITY_METHODS: new Set(),
    });
  };
  t.after(() => {
    router?.stopUpstreamRpc();
    box?.close();
    servers.forEach(s => s.close());
    fs.rmSync(dir, { recursive: true, force: true });
  });
  let applies = 0;
  for (const [index, { validator_id }] of roster.validators.entries()) {
    const server = net.createServer(socket => {
      let line = '';
      socket.on('data', chunk => {
        line += chunk;
        if (!line.includes('\n')) return;
        const { id, method, params } = JSON.parse(line);
        let result, error;
        if (method === 'status') {
          result = { validator_id, block_height: index === 0 ? 999 : height, state_root: 'root',
            block_tip_hash: 'tip', fastpay_compact_recovery_activation_height: 15 };
        } else if (method === 'fastpay_recovery_committee') {
          result = { schema: 'postfiat-fastpay-recovery-committee-v1', active: true, committee: roster };
        } else if (method === 'owned_apply_v3') {
          applies++;
          if (refuseApply) error = { code: 'owned_apply_v3_failed' };
          else result = acks[index];
        } else {
          assert.equal(method, 'mempool_submit_fastlane_primary_finality');
          assert.deepEqual(Object.keys(params), ['fastlane_primary_json']);
          reveals.push(JSON.parse(params.fastlane_primary_json));
          if (height + 1 >= 22) error = { code: 'rpc_finality_submit_failed' };
          else if (refuseReveal) error = { code: 'rpc_finality_submit_busy' };
          else result = { tx_id: 'ab'.repeat(48), finality: { confirmed: true } };
        }
        socket.end(JSON.stringify({ id, ok: !error, result, error }) + '\n');
      });
    });
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    servers.push(server);
    fleet.push({ validatorId: validator_id, host: '127.0.0.1', port: server.address().port });
  }
  open();
  const send = (suffix = '') => router.broadcastFastpayMutation({
    version: 'postfiat-local-rpc-v1', id: 'cert', method: 'owned_apply_v3',
    params: { cert_json: JSON.stringify(cert) + suffix, return_on_durable_enqueue: true },
  });
  const final = await send();
  assert.equal(final.result.certificate_final, true, 'at exactly two blocks wait for signed quorum');
  assert.equal(final.result.apply_acknowledgements.length, quorum);
  assert.equal(final.result.durable_enqueued, undefined);
  await nextTurn();
  height = 12;
  refuseApply = true;
  // A distinct outbox operation with the same signed evidence.
  await assert.rejects(send(' '), /0\/3 signed/);
  await nextTurn();
  const directCalls = applies;
  assert.equal(directCalls, 6);
  const id = box.pending().find(r => !r.terminal_result).certificate_id;
  height = 13;
  router.startFastpayCertificateRecovery();
  const until = Date.now() + 5000;
  while (!box.pendingRecord(id)?.reveal?.status || box.pendingRecord(id).reveal.status === 'submitting') {
    assert(Date.now() < until, 'timer must finish a reveal');
    await nextTurn();
  }
  assert.equal(box.pendingRecord(id).reveal.status, 'failed');
  assert.equal(alerts.length, 1);
  assert.equal(alerts[0].event, 'fastpay_recovery_reveal_failed');
  assert.equal(alerts[0].code, 'rpc_finality_submit_busy');
  assert.deepEqual(reveals, [{ operation: { kind: 'fast_pay_recovery_reveal',
    certificate: { operation: 'transfer', certificate: cert } } }]);
  open();
  const expired = await send(' ');
  assert.equal(expired.ok, false);
  assert.equal(expired.error.reveal_status, 'failed');
  assert.equal(reveals.length, 1, 'no repeat on the same block after WAL replay');
  assert.equal(alerts.length, 1);

  height = 14;
  refuseReveal = false;
  const responses = await Promise.all([send(' '), send(' ')]);
  assert(responses.every(r => !r.ok && r.error.reveal_status === 'submitted' && !r.error.applied_final));
  assert.equal(reveals.length, 2, 'one compact reveal despite concurrent sends');
  assert.equal(reveals[1].operation.kind, 'fast_pay_compact_recovery_reveal');
  assert(reveals[1].operation.compact.length > 0);
  open();
  assert.equal(box.pendingRecord(id).reveal.tx_id, 'ab'.repeat(48));
  height = 15;
  assert.equal((await send(' ')).error.reveal_status, 'submitted');
  assert.equal(reveals.length, 2);
  height = 22;
  const late = await send('  ');
  assert.equal(late.error.reveal_status, 'failed', 'validator checks the execution block against the close');
  assert.equal(alerts.at(-1).code, 'rpc_finality_submit_failed');
  height = 38;
  assert.equal((await send(' ')).error.code, 'fastpay_recovery_unavailable');
  assert(box.pendingRecord(id), 'retain through close plus margin');
  assert(box.pendingRecord(late.error.certificate_id));
  height = 39;
  assert.equal((await send(' ')).ok, false);
  assert.equal(box.pendingRecord(id), null);
  assert.deepEqual(box.expired().map(r => r.certificate_id), [id, late.error.certificate_id]);
  assert.equal((await send()).result.certificate_final, true, 'quorum results remain replayable');
  assert.equal(applies, directCalls);
  assert.equal(reveals.length, 3);
});
