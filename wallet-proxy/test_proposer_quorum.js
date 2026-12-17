'use strict';
const assert = require('node:assert/strict');
const net = require('node:net');
const { once } = require('node:events');
const { create } = require('./rpc-routing');

const SUBMIT = 'mempool_submit_signed_transfer_finality';
const VALIDATOR_IDS = ['v0', 'v1', 'v2', 'v3'];

async function main() {
  let now = 0;
  const heights = new Map(VALIDATOR_IDS.map(id => [id, 10]));
  const servers = new Map(), fleet = [];
  for (const validatorId of VALIDATOR_IDS) {
    const server = net.createServer(socket => socket.once('data', data => {
      const req = JSON.parse(data);
      const result = req.method === 'status' ? { block_height: heights.get(validatorId) } : { validatorId };
      socket.end(JSON.stringify({ id: req.id, ok: true, result }) + '\n');
    }));
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    servers.set(validatorId, server);
    fleet.push({ validatorId, host: '127.0.0.1', port: server.address().port });
  }
  const runtime = { net, RPC_FLEET: fleet, RPC_FLEET_CONFIGURED: true, FINALITY_METHODS: new Set([SUBMIT]),
    PROPOSER_REFRESH_ENABLED: true, upstreamClockMs: () => now, RPC_READ_REPLICAS: '', TCP_TIMEOUT_MS: 1000 };
  const proxy = create(runtime);
  const choice = async () => (await proxy.resolveRpcTarget(SUBMIT)).endpoint.validatorId;
  const roundRobins = async () => {
    const seen = new Set();
    for (let i = 0; i < fleet.length; i += 1) seen.add(await choice());
    return seen.size === fleet.length;
  };
  try {
    const refresh = proxy.startProposerRefresh();
    await refresh.initial;
    // All four at 10: next height 11 -> 11 % 4 = 3.
    assert.equal(await choice(), 'v3');

    // v1 reports 1000, so that 1001 % 4 would land on itself. A quorum (3 of 4) is still at 10.
    heights.set('v1', 1000);
    now += 5000;
    await refresh.tick();
    assert.equal(await choice(), 'v3');
    console.log('PASS one validator reporting a far higher height does not move the proposer choice');

    // A quorum moves to 13: next height 14 -> 14 % 4 = 2.
    for (const id of ['v0', 'v2', 'v3']) heights.set(id, 13);
    now += 5000;
    await refresh.tick();
    assert.equal(await choice(), 'v2');
    console.log('PASS the proposer choice follows once a quorum reports the new height');

    // Every report goes stale, then only two validators answer: no preference, plain rotation.
    now += 15_001;
    for (const id of ['v0', 'v1']) {
      const { host, port } = fleet.find(entry => entry.validatorId === id);
      await proxy.rpcTcpRequest(host, port, { id: `status-${id}`, method: 'status' });
    }
    assert.ok(await roundRobins(), 'fewer than a quorum of fresh reports must not set a preference');
    console.log('PASS with fewer than a quorum of fresh reports there is no proposer preference');

    // The preferred validator refuses the connection before any request byte is sent:
    // the submit goes to the next validator in fleet order.
    now += 15_001;
    await refresh.tick();
    assert.equal(await choice(), 'v2');
    const preferred = servers.get('v2');
    preferred.close();
    await once(preferred, 'close');
    const { line, endpoint } = await proxy.rpcForwardLine({ id: 'submit', method: SUBMIT }, 1000, 'default', null);
    assert.equal(endpoint.validatorId, 'v3');
    assert.equal(JSON.parse(line).result.validatorId, 'v3');
    console.log('PASS a submit fails over to the next validator when the preferred one is unreachable');
  } finally {
    proxy.stopUpstreamRpc();
    servers.forEach(s => s.close());
  }
}
main().catch(e => { console.error(e); process.exit(1); });
