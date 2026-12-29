'use strict';
require('./isolated-test-home');
const assert = require('node:assert/strict');
const net = require('node:net');
const { once } = require('node:events');
const { create } = require('./rpc-routing');

async function main() {
  let now = 0, probes = 0;
  const servers = [], fleet = [];
  const method = 'mempool_submit_signed_transfer_finality';
  for (const validatorId of ['v0', 'v1', 'v2']) {
    const server = net.createServer(socket => socket.once('data', data => {
      const req = JSON.parse(data);
      if (req.method === 'status') probes++;
      else assert.equal(req.method, method);
      socket.end(JSON.stringify({ id: req.id, ok: true, result: { block_height: 10, validatorId } }) + '\n');
    }));
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    servers.push(server);
    fleet.push({ validatorId, host: '127.0.0.1', port: server.address().port });
  }
  const runtime = { net, RPC_FLEET: fleet, RPC_FLEET_CONFIGURED: true, FINALITY_METHODS: new Set([method]),
    PROPOSER_REFRESH_ENABLED: true, upstreamClockMs: () => now, RPC_READ_REPLICAS: '', TCP_TIMEOUT_MS: 1000 };
  const proxy = create(runtime);
  try {
    const refresh = proxy.startProposerRefresh();
    await refresh.initial;
    for (now = 5000; now < 60000; now += 5000) await refresh.tick();
    assert.equal(probes, 36);
    const { endpoint } = await proxy.resolveRpcTarget(method);
    const reply = await proxy.rpcTcpRequest(endpoint.host, endpoint.port, { id: 'submit', method });
    assert.equal(reply.result.validatorId, 'v2');
    now += 15001;
    assert.equal((await proxy.resolveRpcTarget(method)).endpoint.validatorId, 'v0');
    console.log('PASS idle_proposer_refresh keeps preference through a quiet heartbeat and expires on failure');
  } finally {
    proxy.stopUpstreamRpc();
    servers.forEach(s => s.close());
  }
}
main().catch(e => { console.error(e); process.exit(1); });
