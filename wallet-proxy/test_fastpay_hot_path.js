'use strict';
require('./isolated-test-home');

const assert = require('node:assert/strict');
const { once } = require('node:events');
const fs = require('node:fs');
const net = require('node:net');
const os = require('node:os');
const path = require('node:path');
const WebSocket = require('ws');

const ids = Array.from({ length: 6 }, (_, i) => `validator-${i}`);
const origin = 'https://wallet.example.test';
const auth = 'fastpay-latency-fixture-only-32-characters';

async function main() {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'fastpay-latency-'));
  let pollMs = 0;
  let height = 10;
  let unknown = false;
  const calls = [];
  const connections = new Set();
  const fleet = [];
  const servers = [];
  for (const [index, validator_id] of ids.entries()) {
    const server = net.createServer(socket => {
      connections.add(socket);
      let buffer = '';
      socket.setEncoding('utf8');
      socket.on('data', chunk => {
        buffer += chunk;
        while (buffer.includes('\n')) {
          const end = buffer.indexOf('\n');
          const { id, method, params } = JSON.parse(buffer.slice(0, end));
          buffer = buffer.slice(end + 1);
          calls.push({ method, socket, epoch: params.epoch, index });
          let delay = pollMs;
          let result;
          let error = null;
          if (method === 'status') {
            result = { block_height: height, block_tip_hash: 'tip', state_root: 'root', validator_id };
          } else if (method === 'fastpay_recovery_committee') {
            if (params.epoch && (unknown || params.epoch !== 7)) {
              error = { code: 'fastpay_recovery_committee_unknown_epoch' };
            } else {
              result = {
                schema: 'postfiat-fastpay-recovery-committee-v1', active: true,
                committee: { committee_epoch: 7, registry_root: 'root7', quorum: 5,
                  validators: ids.map(validator_id => ({ validator_id })) },
              };
            }
          } else if (method === 'owned_sign_v3') {
            assert.equal(params.validator_id, validator_id);
            delay = 20;
            result = { validator_id, signature_hex: 'aa' };
          } else {
            assert.equal(method, 'owned_apply_v3');
            assert.equal(params.validator_id, validator_id);
            const lock_id = JSON.parse(params.cert_json).order.recovery.lock_id;
            // A different validator straggles on each send. The second quorum
            // needs the validator still delivering the first certificate.
            delay = (lock_id === 'first' && index === 5) || (lock_id === 'second' && index === 4) ? 1200 : 20;
            result = { schema: 'postfiat-fastpay-apply-ack-v1', committee_epoch: 7,
              validator_id, lock_id, signature_hex: 'bb' };
            if (lock_id === 'invalid' && index === 4) delete result.committee_epoch;
            if (lock_id === 'invalid' && index === 5) result.committee_epoch = 8;
          }
          setTimeout(() => {
            if (!socket.destroyed) socket.write(JSON.stringify({ id, ok: !error, result, error }) + '\n');
          }, delay);
        }
      });
    });
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    servers.push(server);
    fleet.push(`${validator_id}=127.0.0.1:${server.address().port}`);
  }

  Object.assign(process.env, {
    RPC_FLEET: fleet.join(','), ALLOWED_ORIGINS: origin, WALLET_PROXY_API_TOKEN: auth,
    FASTPAY_CERTIFICATE_OUTBOX_PATH: path.join(tmp, 'outbox.json'),
    FASTPAY_CERTIFICATE_FINALITY_ENABLED: 'true', FASTPAY_ROUTE_REFRESH_MS: '5000',
    FASTPAY_FLEET_STATUS_CACHE_MS: '10000', FASTPAY_COMMITTEE_CACHE_MS: '10000',
  });
  delete process.env.FASTPAY_ROUTE_WARMUP_ENABLED;
  delete process.env.ENABLE_UPSTREAM_KEEPALIVE;
  const proxy = require('./server');
  const warmup = proxy.startFastpayRouteWarmup();
  let ws;
  try {
    assert.equal((await warmup.initial).quorum, 5);
    clearInterval(warmup.timer);
    proxy.server.listen(0, '127.0.0.1');
    await once(proxy.server, 'listening');
    ws = new WebSocket(`ws://127.0.0.1:${proxy.server.address().port}`, { origin });
    await once(ws, 'open');
    const pending = new Map();
    ws.on('message', data => {
      const reply = JSON.parse(data);
      const finish = pending.get(reply.id);
      pending.delete(reply.id);
      finish(reply);
    });
    function rpc(id, method, params) {
      return new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error(`timeout: ${id}`)), 5000);
        pending.set(id, reply => {
          clearTimeout(timer);
          if (reply.ok) resolve(reply);
          else reject(new Error(JSON.stringify(reply.error)));
        });
        ws.send(JSON.stringify({ version: 'postfiat-local-rpc-v1', id, method, params, proxy_auth_token: auth }));
      });
    }
    async function send(lock_id) {
      const order = { recovery: { lock_id, committee_epoch: 7 } };
      const start = Date.now();
      const replies = await Promise.all(ids.map(validator_id => rpc(`${lock_id}-${validator_id}`,
        'owned_sign_v3', { validator_id, order_json: JSON.stringify({ order }) })));
      const signed = Date.now();
      const votes = replies.slice(0, 5).map(r => r.result);
      const { result } = await rpc(lock_id, 'owned_apply_v3', { cert_json: JSON.stringify({ order, votes }) });
      const end = Date.now();
      assert.equal(result.apply_acknowledgements.length, 5);
      assert.equal(result.replication_pending_count, 1);
      return { sign: signed - start, apply: end - signed, total: end - start,
        convergence: Math.max(result.convergence_wait_ms, ...replies.map(r => r.proxy_route.convergence_wait_ms)) };
    }

    const warmSockets = new Set(connections);
    pollMs = 650;
    const refresh = proxy.collectFastpayFleetStatuses(proxy.RPC_FLEET, { forceRefresh: true });
    const first = await send('first');
    const second = await send('second');
    console.log('FastPay v3 proxy latency (ms)', { first, second });
    for (const sample of [first, second]) {
      assert.ok(sample.total <= 500, JSON.stringify(sample));
      assert.ok(sample.convergence < 75, JSON.stringify(sample));
    }
    const byMethod = method => calls.filter(c => c.method === method);
    const votes = byMethod('owned_sign_v3');
    const applies = byMethod('owned_apply_v3');
    assert.equal(votes.length, 12);
    assert.equal(applies.length, 12);
    assert.ok([...votes, ...applies.slice(0, 6)].every(c => warmSockets.has(c.socket)));
    const reads = calls.filter(c => c.method === 'status' || c.method === 'fastpay_recovery_committee');
    assert.ok(reads.every(r => ![...votes, ...applies].some(c => c.socket === r.socket)));
    assert.ok(votes.every(v => !applies.some(a => v.socket === a.socket)));
    assert.equal(new Set(votes.map(c => c.socket)).size, 6);
    assert.equal(new Set(applies.map(c => c.socket)).size, 7);
    await refresh;
    assert.equal(byMethod('status').length, 12, 'only warmup and background refresh');
    assert.equal(byMethod('fastpay_recovery_committee').filter(c => c.epoch === 7).length, 6);

    // After invalidation, six cold callers share the entire route attempt.
    proxy.clearFastpayFleetStatusCache();
    proxy.clearFastpayCommitteeCache();
    calls.length = 0;
    pollMs = 100;
    const routes = await Promise.all(ids.map(() =>
      proxy.waitForFastpayConvergedGroup(proxy.RPC_FLEET, { committeeEpoch: 7 })));
    assert.ok(routes.every(r => r === routes[0]));
    assert.equal(byMethod('status').length, 6);
    assert.equal(byMethod('fastpay_recovery_committee').length, 6);
    assert.ok(byMethod('fastpay_recovery_committee').every(c => c.epoch === 7));
    await assert.rejects(proxy.waitForFastpayConvergedGroup(proxy.RPC_FLEET, { committeeEpoch: 8 }),
      { code: 'fastpay_recovery_committee_unknown_epoch' });

    // A missing or wrong epoch cannot provide the fifth signed receipt.
    const cert = { order: { recovery: { lock_id: 'invalid', committee_epoch: 7 } },
      votes: ids.map(validator_id => ({ validator_id })) };
    await assert.rejects(proxy.broadcastFastpayMutation({
      id: 'invalid', method: 'owned_apply_v3', params: { cert_json: JSON.stringify(cert) },
    }), /4\/5 signed durable/);

    // An authoritative unknown-epoch result invalidates a previously warm entry.
    unknown = true;
    pollMs = 0;
    for (const forceRefresh of [true, false]) {
      await assert.rejects(proxy.resolveFastpayCommittee(proxy.RPC_FLEET, { epoch: 7, forceRefresh }),
        { code: 'fastpay_recovery_committee_unknown_epoch' });
    }

    // A clear during a refresh must detach the old reply from the next generation.
    pollMs = 60;
    const stale = proxy.collectFastpayFleetStatuses(proxy.RPC_FLEET, { forceRefresh: true });
    proxy.clearFastpayFleetStatusCache();
    await stale;
    height++;
    const fresh = await proxy.collectFastpayFleetStatuses(proxy.RPC_FLEET);
    assert.ok(fresh.every(row => row.status.block_height === height));
  } finally {
    clearInterval(warmup.timer);
    ws?.terminate();
    proxy.server.close();
    proxy.closeUpstreamRpcConnections();
    for (const socket of connections) socket.destroy();
    for (const server of servers) server.close();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

main().catch(error => { console.error(error); process.exitCode = 1; });
