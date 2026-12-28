'use strict';
require('./isolated-test-home');

const assert = require('node:assert/strict');
const { once } = require('node:events');
const fs = require('node:fs');
const net = require('node:net');
const { join } = require('node:path');
const { tmpdir } = require('node:os');
const { setTimeout: sleep } = require('node:timers/promises');
const fixture = require('./fixtures/fastpay-transfer');
const { FastpayCertificateOutbox } = require('./fastpay-certificate-outbox');

async function main() {
  const { roster, acks, cert, certificate_digest } = await fixture();
  const dir = fs.mkdtempSync(join(tmpdir(), 'certify-'));
  const file = join(dir, 'outbox');
  const servers = [], calls = Array(6).fill(0);
  let release;
  const delayed = new Promise(resolve => { release = resolve; });
  let bad = true;
  const fleet = [];
  for (const [index, { validator_id }] of roster.validators.entries()) {
    const server = net.createServer(socket => {
      let line = '';
      socket.on('data', async chunk => {
        line += chunk;
        if (!line.includes('\n')) return;
        const { method, params, id } = JSON.parse(line);
        let result;
        if (method === 'status') {
          result = { validator_id, block_height: 4, state_root: 'root', block_tip_hash: 'tip' };
        } else if (method === 'fastpay_recovery_committee') {
          result = { schema: 'postfiat-fastpay-recovery-committee-v1', active: true, committee: roster,
            policy: { max_validity_blocks: 10, max_recovery_blocks: 10 } };
        } else {
          assert.equal(method, 'owned_apply_v3');
          assert.equal(params.return_on_durable_enqueue, undefined);
          assert.equal(params.validator_id, validator_id);
          calls[index]++;
          await delayed;
          result = bad && index >= 4 ? { ...acks[index], signature_hex: acks[0].signature_hex } : acks[index];
        }
        socket.end(JSON.stringify({ id, ok: true, result }) + '\n');
      });
    });
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    servers.push(server);
    fleet.push(validator_id + '=127.0.0.1:' + server.address().port);
  }
  Object.assign(process.env, { RPC_FLEET: fleet.join(','), FASTPAY_CERTIFICATE_OUTBOX_PATH: file,
    ENABLE_UPSTREAM_KEEPALIVE: 'false', FASTPAY_CERTIFY_ENABLED: 'true',
    FASTPAY_OUTBOX_WAL_ENABLED: 'true', FASTPAY_CERTIFICATE_RETRY_MS: '250' });
  const verification = require('./fastpay-verification');
  const original = verification.verifyTransfer;
  let localChecks = 0;
  verification.verifyTransfer = (...args) => {
    localChecks++;
    return original(...args);
  };
  const enabled = require('./boolean-env').parseBooleanEnv('FASTPAY_VERIFY_ONCE_ENABLED', false);
  const proxy = require('./server');
  const send = (value = cert, early = true) => proxy.broadcastFastpayMutation({
    version: 'postfiat-local-rpc-v1', method: 'owned_apply_v3', id: 'send',
    params: { cert_json: JSON.stringify(value), ...(early && { return_on_durable_enqueue: true }) },
  });
  const snapshot = () => {
    fs.copyFileSync(file, join(dir, 'copy'));
    if (fs.existsSync(file + '.witnesses')) fs.cpSync(file + '.witnesses', join(dir, 'copy.witnesses'), { recursive: true });
    const copy = new FastpayCertificateOutbox(join(dir, 'copy'), { wal: true });
    copy.close();
    return copy;
  };
  try {
    const votes = cert.votes;
    await assert.rejects(send({ ...cert, votes: votes.slice(0, 4) }), /invalid FastPay committee/);
    await assert.rejects(send({ ...cert, votes: [...votes, votes[0]] }), /duplicate/);
    await assert.rejects(send({ ...cert, votes: votes.map((v, i) => i ? v :
      { ...v, signature_hex: votes[1].signature_hex }) }), /invalid/);
    await assert.rejects(send({ ...cert, owner_signature_hex: votes[0].signature_hex }), /owner/);
    assert(calls.every(n => !n));
    localChecks = 0;
    const { result } = await send();
    assert.equal(result.durable, true);
    assert.equal(result.durable_enqueued, true);
    assert.equal(result.apply_pending, true);
    assert.equal(result.finality_status, 'being_applied');
    assert.equal(result.applied_final, false);
    assert.equal(result.certificate_digest, certificate_digest);
    assert.equal(result.apply_acknowledgements, undefined);
    assert(result.proxy_enqueue_ms >= 0);
    assert.equal(snapshot().pending()[0].certificate_id, result.certificate_id);
    assert.equal((await send()).result.certificate_id, result.certificate_id);
    const joined = send(cert, false);
    release();
    await assert.rejects(joined, /4\/5 signed/);
    assert.equal(snapshot().pending()[0].apply_acknowledgements.length, 4);
    assert.equal(localChecks, enabled ? 0 : 3, 'off by default checks both CERT requests and APPLY locally');
    bad = false;
    proxy.startFastpayCertificateRecovery();
    for (let i = 0; i < 100 && !snapshot().completed().length; i++) await sleep(25);
    assert.equal(snapshot().completed().length, 1);
    assert.equal(localChecks, enabled ? 1 : 4, 'recovery checks the pending certificate locally');
    const applied = await send(cert, false);
    assert.equal(localChecks, enabled ? 1 : 5, 'stored replay still checks locally when disabled');
    assert.equal(applied.result.certificate_id, result.certificate_id);
    assert.equal(applied.result.apply_acknowledgements.length, 5);
    const replay = (await send()).result;
    assert.equal(replay.apply_pending, false);
    assert.equal(replay.finality_status, 'applied');
    assert.equal(replay.applied_final, true);
    assert.deepEqual(calls, [1, 1, 1, 1, 2, 2]);
    console.log('PASS forged_vote_and_ack, distinct_committee_quorum and durable async retry');
  } finally {
    release();
    proxy.stopUpstreamRpc();
    servers.forEach(s => s.close());
    fs.rmSync(dir, { recursive: true, force: true });
  }
}
main().catch(e => { console.error(e); process.exit(1); });
