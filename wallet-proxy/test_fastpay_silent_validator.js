'use strict';

const assert = require('node:assert/strict');
const { once } = require('node:events');
const fs = require('node:fs');
const net = require('node:net');
const os = require('node:os');
const path = require('node:path');

const QUORUM = 17;
const EPOCH = 7;
const ROUTE_LIMIT_MS = 1000;
const LATE_MS = 300;
const SILENT = new Set(['validator-3', 'validator-11']);
const LATE = 'validator-20';
const OTHER_BLOCK = 'validator-24';
const ids = Array.from({ length: 25 }, (_, i) => `validator-${i}`);
const prompt = ids.filter(id => !SILENT.has(id) && id !== LATE && id !== OTHER_BLOCK);

async function main() {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'fastpay-silent-'));
  const calls = [];
  const connections = new Set();
  const servers = [];
  const fleet = [];

  function answer(validator_id, method, params) {
    if (method === 'status') {
      const height = validator_id === OTHER_BLOCK ? 9 : 10;
      return { block_height: height, block_tip_hash: `tip-${height}`, state_root: `root-${height}`, validator_id };
    }
    if (method === 'fastpay_recovery_committee') {
      return {
        schema: 'postfiat-fastpay-recovery-committee-v1', active: true,
        committee: { committee_epoch: EPOCH, registry_root: 'root', quorum: QUORUM,
          validators: ids.map(id => ({ validator_id: id })) },
      };
    }
    assert.equal(method, 'owned_apply_v3');
    return { schema: 'postfiat-fastpay-apply-ack-v1', committee_epoch: EPOCH, validator_id,
      lock_id: JSON.parse(params.cert_json).order.recovery.lock_id, signature_hex: 'bb' };
  }

  for (const validator_id of ids) {
    const server = net.createServer(socket => {
      connections.add(socket);
      let buffer = '';
      socket.setEncoding('utf8');
      socket.on('error', () => {});
      socket.on('data', chunk => {
        buffer += chunk;
        while (buffer.includes('\n')) {
          const end = buffer.indexOf('\n');
          const { id, method, params } = JSON.parse(buffer.slice(0, end));
          buffer = buffer.slice(end + 1);
          calls.push({ method, validator_id });
          if (SILENT.has(validator_id)) continue;
          const result = answer(validator_id, method, params);
          setTimeout(() => {
            if (!socket.destroyed) socket.write(JSON.stringify({ id, ok: true, result, error: null }) + '\n');
          }, validator_id === LATE ? LATE_MS : 0);
        }
      });
    });
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    servers.push(server);
    fleet.push({ validatorId: validator_id, host: '127.0.0.1', port: server.address().port });
  }

  Object.assign(process.env, {
    RPC_FLEET: fleet.map(entry => `${entry.validatorId}=${entry.host}:${entry.port}`).join(','),
    FASTPAY_CERTIFICATE_OUTBOX_PATH: path.join(tmp, 'outbox.json'),
    FASTPAY_CERTIFICATE_FINALITY_ENABLED: 'true', FASTPAY_ROUTE_TIMEOUT_MS: '1000',
    FASTPAY_FLEET_STATUS_CACHE_MS: '60000', FASTPAY_COMMITTEE_CACHE_MS: '60000',
  });
  delete process.env.FASTPAY_ROUTE_WARMUP_ENABLED;
  delete process.env.ENABLE_UPSTREAM_KEEPALIVE;
  const proxy = require('./server');
  const order = { recovery: { lock_id: 'lock', committee_epoch: EPOCH } };
  const vote = validator_id => proxy.chooseOwnedVoteEndpoint(
    { params: { validator_id, order_json: JSON.stringify({ order }) } }, 'owned_sign_v3');
  const asked = method => calls.filter(call => call.method === method).map(call => call.validator_id).sort();

  try {
    const started = Date.now();
    const elapsed = () => Date.now() - started;
    const votes = new Map(ids.map(id => [id, vote(id).then(
      route => ({ validator: route.endpoint.validatorId, ms: elapsed() }),
      error => ({ error: error.message, ms: elapsed() }),
    )]));

    // Two silent validators do not hold up the ones that already agree.
    const promptVotes = await Promise.all(prompt.map(id => votes.get(id)));
    const lookupMs = Math.max(...promptVotes.map(result => result.ms));
    console.log(`FastPay committee lookup with ${SILENT.size} of ${ids.length} validators silent: ${lookupMs} ms`);
    assert.deepEqual(promptVotes.map(result => result.validator), prompt);
    assert.ok(lookupMs < ROUTE_LIMIT_MS, `the lookup waited ${lookupMs} ms for silent validators`);

    // The certificate leaves at once and still reaches the validator that answers late.
    const cert = { order, votes: prompt.slice(0, QUORUM).map(validator_id => ({ validator_id })) };
    const { result } = await proxy.broadcastFastpayMutation({
      id: 'apply', method: 'owned_apply_v3', params: { cert_json: JSON.stringify(cert) },
    });
    const applyMs = elapsed();
    assert.ok(applyMs < ROUTE_LIMIT_MS, `the certificate took ${applyMs} ms`);
    assert.equal(result.apply_acknowledgements.length, QUORUM);

    // Sixteen validators on one block and one on another are not a quorum.
    const [silentEndpoint] = fleet.filter(entry => SILENT.has(entry.validatorId));
    const agreeing = new Set(prompt.slice(0, QUORUM - 1));
    const shortFleet = fleet.map(entry => (agreeing.has(entry.validatorId) || entry.validatorId === OTHER_BLOCK
      ? entry : { ...silentEndpoint, validatorId: entry.validatorId }));
    await assert.rejects(
      proxy.waitForFastpayConvergedGroup(shortFleet, { committeeEpoch: EPOCH, returnAtQuorum: true }),
      /not converged enough for routing: got 16 committee members, need 17/,
    );

    // Every other validator gets the same answer as when the lookup waited for all.
    assert.equal((await votes.get(LATE)).validator, LATE);
    for (const id of [...SILENT, OTHER_BLOCK]) {
      assert.match((await votes.get(id)).error, /is not in the converged majority/);
    }
    assert.deepEqual(asked('owned_apply_v3'), [...prompt, LATE].sort());

    // The late answers filled the cache: the next lookup asks nobody.
    calls.length = 0;
    const cached = await proxy.waitForFastpayConvergedGroup(proxy.RPC_FLEET,
      { committeeEpoch: EPOCH, returnAtQuorum: true });
    assert.equal(cached.majority.length, prompt.length + 1);
    assert.equal(calls.length, 0);
    console.log('PASS a fast payment goes on at quorum and still reaches validators that answer late');
  } finally {
    proxy.closeUpstreamRpcConnections();
    for (const socket of connections) socket.destroy();
    for (const server of servers) server.close();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

main().catch(error => { console.error(error); process.exitCode = 1; });
