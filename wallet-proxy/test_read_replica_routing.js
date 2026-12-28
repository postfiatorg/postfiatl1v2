'use strict';
require('./isolated-test-home');

const assert = require('assert');
const net = require('net');
const path = require('path');
const { spawn, spawnSync } = require('child_process');
const { create, parseReadReplicas } = require('./rpc-routing');

function startMockRpcServer(handler) {
  return new Promise((resolve, reject) => {
    const requests = [];
    const sockets = new Set();
    const server = net.createServer((socket) => {
      sockets.add(socket);
      socket.on('close', () => sockets.delete(socket));
      let buffer = '';
      socket.on('data', (chunk) => {
        buffer += chunk.toString('utf8');
        let idx;
        while ((idx = buffer.indexOf('\n')) >= 0) {
          const raw = buffer.slice(0, idx).trim();
          buffer = buffer.slice(idx + 1);
          if (!raw) continue;
          const req = JSON.parse(raw);
          requests.push(req);
          const reply = handler(req, socket);
          if (reply === 'disconnect') {
            socket.destroy();
            return;
          }
          if (typeof reply === 'string') {
            socket.write(reply + '\n');
          } else if (reply !== undefined) {
            socket.write(JSON.stringify(reply) + '\n');
          }
        }
      });
    });
    server.on('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const { port } = server.address();
      resolve({
        port,
        requests,
        close: () => new Promise((done) => {
          for (const socket of sockets) socket.destroy();
          server.close(() => done());
        }),
      });
    });
  });
}

function makeRouting({ replicasEnv, validators, fleetConfigured = true, primaryPort = null }) {
  return create({
    ENABLE_UPSTREAM_KEEPALIVE: true,
    RPC_FLEET: validators,
    RPC_FLEET_CONFIGURED: fleetConfigured,
    RPC_HOST: '127.0.0.1',
    RPC_PORT: primaryPort ?? validators[0].port,
    RPC_READ_REPLICAS: replicasEnv,
    TCP_TIMEOUT_MS: 2000,
    WALLET_SUBSCRIPTION_READ_TIMEOUT_MS: 2000,
    net,
  });
}

async function testReadRoutingAndWriteIsolation() {
  const replica0 = await startMockRpcServer((req) => ({
    version: 'postfiat-local-rpc-v1',
    id: req.id,
    ok: true,
    result: { served_by: 'replica-0', method: req.method, balance_atoms: 100000000000000001n.toString() },
    error: null,
    events: [],
  }));
  const replica1 = await startMockRpcServer((req) => {
    // Emit raw unsafe integer JSON to verify exact preservation on readFleetRpcMajority.
    return `{"version":"postfiat-local-rpc-v1","id":${JSON.stringify(req.id)},"ok":true,"result":{"served_by":"replica-1","balance_atoms":100000000000000001},"error":null,"events":[]}`;
  });
  const validator0 = await startMockRpcServer((req) => ({
    version: 'postfiat-local-rpc-v1',
    id: req.id,
    ok: true,
    result: { served_by: 'validator-0', method: req.method },
    error: null,
    events: [],
  }));
  const validator1 = await startMockRpcServer((req) => ({
    version: 'postfiat-local-rpc-v1',
    id: req.id,
    ok: true,
    result: { served_by: 'validator-1', method: req.method },
    error: null,
    events: [],
  }));

  const validators = [
    { validatorId: 'validator-0', host: '127.0.0.1', port: validator0.port },
    { validatorId: 'validator-1', host: '127.0.0.1', port: validator1.port },
  ];
  const routing = makeRouting({
    replicasEnv: `replica-0=127.0.0.1:${replica0.port},replica-1=127.0.0.1:${replica1.port}`,
    validators,
  });

  try {
    // Read methods round-robin across configured read replicas.
    const t0 = await routing.resolveRpcTarget('account_lines');
    assert.strictEqual(t0.endpoint.validatorId, 'replica-0');
    const r0 = await routing.rpcForwardLine({ id: 'acc-0', method: 'account_lines', params: {} }, 2000, 'default', t0.endpoint);
    assert.strictEqual(r0.endpoint.validatorId, 'replica-0');
    assert.strictEqual(JSON.parse(r0.line).result.served_by, 'replica-0');

    const t1 = await routing.resolveRpcTarget('tx');
    assert.strictEqual(t1.endpoint.validatorId, 'replica-1');
    const r1 = await routing.rpcForwardLine({ id: 'tx-1', method: 'tx', params: {} }, 2000, 'default', t1.endpoint);
    assert.strictEqual(r1.endpoint.validatorId, 'replica-1');
    assert.ok(
      r1.line.includes('"balance_atoms":100000000000000001'),
      `rpcForwardLine must preserve exact raw integer token, got ${r1.line}`,
    );
    assert.strictEqual(JSON.parse(r1.line).result.served_by, 'replica-1');

    // DEX read methods (account_offers, offer_info) are in REPLICA_READ_METHODS and route to replicas.
    assert.strictEqual(routing.REPLICA_READ_METHODS.has('account_offers'), true);
    assert.strictEqual(routing.REPLICA_READ_METHODS.has('offer_info'), true);
    for (const dexMethod of ['account_offers', 'offer_info']) {
      const target = await routing.resolveRpcTarget(dexMethod);
      assert.ok(
        target.endpoint.validatorId.startsWith('replica-'),
        `${dexMethod} must route to a read replica, got ${target.endpoint.validatorId}`,
      );
      const forwarded = await routing.rpcForwardLine(
        { id: `dex-${dexMethod}`, method: dexMethod, params: {} },
        2000,
        'default',
        target.endpoint,
      );
      assert.ok(forwarded.endpoint.validatorId.startsWith('replica-'));
      assert.strictEqual(JSON.parse(forwarded.line).ok, true);
    }

    assert.strictEqual(validator0.requests.length, 0);
    assert.strictEqual(validator1.requests.length, 0);

    // readFleetRpcMajority routes REPLICA_READ_METHODS to replicas and preserves unsafe integers.
    const maj0 = await routing.readFleetRpcMajority('account_lines', { account: 'pf1' });
    assert.strictEqual(maj0.ok, true);
    assert.strictEqual(maj0.source.read_replica, true);
    assert.deepStrictEqual(maj0.source.validators, ['replica-0']);
    const maj1 = await routing.readFleetRpcMajority('account_assets', { account: 'pf1' });
    assert.strictEqual(maj1.ok, true);
    assert.strictEqual(maj1.source.read_replica, true);
    assert.deepStrictEqual(maj1.source.validators, ['replica-1']);
    assert.strictEqual(maj1.result.balance_atoms, '100000000000000001');

    // A replica can be at the same height and still lack a FastPay credit.
    // Neither a direct account read nor the subscription path can use it.
    const before = replica0.requests.length + replica1.requests.length;
    const accountTarget = await routing.resolveRpcTarget('account');
    assert.ok(accountTarget.endpoint.validatorId.startsWith('validator-'));
    const direct = await routing.rpcForwardLine(
      { id: 'post-unwrap', method: 'account', params: { address: 'pf1' } },
      2000, 'default', accountTarget.endpoint,
    );
    assert.ok(JSON.parse(direct.line).result.served_by.startsWith('validator-'));
    const balance = await routing.readFleetRpcMajority('account', { address: 'pf1' });
    assert.strictEqual(balance.ok, true);
    assert.strictEqual(balance.source.fleet_count, 2);
    assert.strictEqual(balance.source.read_replica, undefined);
    assert.strictEqual(replica0.requests.length + replica1.requests.length, before);

    // owned_objects is NOT a replica read method: it must query the validator fleet.
    const ownedTarget = await routing.resolveRpcTarget('owned_objects');
    assert.ok(ownedTarget.endpoint.validatorId.startsWith('validator-'));
    const directOwned = await routing.rpcForwardLine(
      { id: 'post-unwrap-objects', method: 'owned_objects', params: { owner_public_key_hex: 'aa'.repeat(32) } },
      2000, 'default', ownedTarget.endpoint,
    );
    assert.ok(JSON.parse(directOwned.line).result.served_by.startsWith('validator-'));
    assert.strictEqual(replica0.requests.length + replica1.requests.length, before);
    const owned = await routing.readFleetRpcMajority('owned_objects', { owner_public_key_hex: 'aa'.repeat(32) });
    assert.strictEqual(owned.ok, true);
    assert.strictEqual(owned.source.read_replica, undefined);
    assert.strictEqual(owned.source.fleet_count, 2);

    const replicaCountBeforeWrites = replica0.requests.length + replica1.requests.length;

    // Write / submit / status methods ALWAYS route to validator fleet, never replicas.
    for (const method of [
      'mempool_submit_signed_transfer',
      'mempool_submit_signed_transfer_finality',
      'mempool_submit_signed_payment_v2_finality',
      'mempool_submit_signed_asset_transaction_finality',
      'owned_apply',
      'owned_apply_v3',
      'status',
    ]) {
      const target = await routing.resolveRpcTarget(method);
      assert.ok(
        target.endpoint.validatorId.startsWith('validator-'),
        `${method} must route to a validator, got ${target.endpoint.validatorId}`,
      );
      const forwarded = await routing.rpcForwardLine(
        { id: `w-${method}`, method, params: {} },
        2000,
        'default',
        target.endpoint,
      );
      assert.ok(forwarded.endpoint.validatorId.startsWith('validator-'));
    }

    // FastPay-sign methods still require request-aware routing (never routed to replicas).
    for (const signMethod of [
      'owned_sign',
      'owned_unwrap_sign',
      'owned_sign_v3',
      'owned_unwrap_sign_v3',
      'owned_cancel_attest_v3',
    ]) {
      await assert.rejects(
        routing.resolveRpcTarget(signMethod),
        /requires request-aware routing/,
      );
    }

    // Defensive check: even if a replica endpoint (including a shallow copy,
    // not the same JS object reference) is passed as preferredEndpoint for a
    // mutation, rpcForwardLine refuses to send the mutation to the replica.
    for (const candidate of [routing.READ_REPLICAS[0], { ...routing.READ_REPLICAS[0] }]) {
      const forcedWrite = await routing.rpcForwardLine(
        { id: 'forced-write', method: 'mempool_submit_signed_transfer', params: {} },
        2000,
        'default',
        candidate,
      );
      assert.ok(forcedWrite.endpoint.validatorId.startsWith('validator-'));
    }

    assert.strictEqual(
      replica0.requests.length + replica1.requests.length,
      replicaCountBeforeWrites,
      'replicas must never receive write/submit/FastPay-sign/status/owned_objects requests',
    );
  } finally {
    routing.stopUpstreamRpc();
    await Promise.all([replica0.close(), replica1.close(), validator0.close(), validator1.close()]);
  }
}

async function testReplicaFailoverOnDeclineAndDisconnect() {
  let replicaMode = 'ok';
  const replica = await startMockRpcServer((req) => {
    if (replicaMode === 'disconnect') return 'disconnect';
    if (replicaMode === 'silent') return undefined;
    if (replicaMode === 'invalid_json') return '{not-json';
    if (replicaMode === 'non_object_json') return 'null';
    if (replicaMode === 'missing_version') {
      return { id: req.id, ok: true, result: { source: 'replica' }, error: null, events: [] };
    }
    if (replicaMode === 'wrong_version') {
      return { version: 'wrong-rpc-v99', id: req.id, ok: true, result: { source: 'replica' }, error: null, events: [] };
    }
    if (replicaMode === 'missing_ok') {
      return { version: 'postfiat-local-rpc-v1', id: req.id, result: { source: 'replica' } };
    }
    if (replicaMode === 'ok_missing_result') {
      return { version: 'postfiat-local-rpc-v1', id: req.id, ok: true, error: null, events: [] };
    }
    if (replicaMode === 'err_missing_code') {
      return { version: 'postfiat-local-rpc-v1', id: req.id, ok: false, result: null, error: { message: 'no code' }, events: [] };
    }
    if (replicaMode.startsWith('error:')) {
      const code = replicaMode.slice('error:'.length);
      return {
        version: 'postfiat-local-rpc-v1',
        id: req.id,
        ok: false,
        result: null,
        error: { code, message: `simulated ${code}` },
        events: [],
      };
    }
    return {
      version: 'postfiat-local-rpc-v1',
      id: req.id,
      ok: true,
      result: { source: 'replica' },
      error: null,
      events: [],
    };
  });
  const validator = await startMockRpcServer((req) => ({
    version: 'postfiat-local-rpc-v1',
    id: req.id,
    ok: true,
    result: { source: 'validator', method: req.method },
    error: null,
    events: [],
  }));

  const validators = [{ validatorId: 'validator-0', host: '127.0.0.1', port: validator.port }];
  const routing = makeRouting({
    replicasEnv: `replica-0=127.0.0.1:${replica.port}`,
    validators,
  });

  try {
    const failoverCases = [
      'error:replica_lagging',
      'error:method_not_served_by_profile',
      'error:rpc_rate_limited',
      'error:storage_unavailable',
      'error:rpc_child_timeout',
      'error:rpc_server_error',
      'disconnect',
      'invalid_json',
      'non_object_json',
      'missing_version',
      'wrong_version',
      'missing_ok',
      'ok_missing_result',
      'err_missing_code',
    ];

    for (const mode of failoverCases) {
      replicaMode = mode;
      const validatorHitsBefore = validator.requests.length;

      // 1) rpcForwardLine failover
      const target = await routing.resolveRpcTarget('account_lines');
      assert.strictEqual(target.endpoint.validatorId, 'replica-0');
      const forwarded = await routing.rpcForwardLine(
        { id: `fwd-${mode}`, method: 'account_lines', params: { account: 'pf1' } },
        2000,
        'default',
        target.endpoint,
      );
      assert.strictEqual(forwarded.endpoint.validatorId, 'validator-0', `rpcForwardLine failed to fail over for ${mode}`);
      assert.strictEqual(JSON.parse(forwarded.line).result.source, 'validator');

      // 2) readFleetRpcMajority failover
      const majority = await routing.readFleetRpcMajority('account_lines', { account: 'pf1' });
      assert.strictEqual(majority.ok, true, `readFleetRpcMajority failed to fail over for ${mode}`);
      assert.strictEqual(majority.result.source, 'validator');
      assert.strictEqual(majority.source.read_replica, undefined);
      assert.deepStrictEqual(majority.source.validators, ['validator-0']);

      assert.strictEqual(validator.requests.length, validatorHitsBefore + 2, `validator should have answered both requests for ${mode}`);
    }

    // Non-decline RPC error (e.g., account_not_found) is returned directly from replica without hitting validator.
    replicaMode = 'error:account_not_found';
    const validatorHitsBefore = validator.requests.length;
    const target = await routing.resolveRpcTarget('account_lines');
    const forwarded = await routing.rpcForwardLine(
      { id: 'not-found', method: 'account_lines', params: { account: 'pf-missing' } },
      2000,
      'default',
      target.endpoint,
    );
    assert.strictEqual(forwarded.endpoint.validatorId, 'replica-0');
    assert.strictEqual(JSON.parse(forwarded.line).error.code, 'account_not_found');
    const majority = await routing.readFleetRpcMajority('account_lines', { account: 'pf-missing' });
    assert.strictEqual(majority.ok, false);
    assert.strictEqual(majority.source.read_replica, true);
    assert.strictEqual(validator.requests.length, validatorHitsBefore);

    // Silent replica that accepts TCP and never replies times out and fails over promptly.
    replicaMode = 'silent';
    const silentStart = Date.now();
    const silentTarget = await routing.resolveRpcTarget('account_lines');
    const silentForwarded = await routing.rpcForwardLine(
      { id: 'silent-fwd', method: 'account_lines', params: { account: 'pf1' } },
      100,
      'default',
      silentTarget.endpoint,
    );
    assert.strictEqual(silentForwarded.endpoint.validatorId, 'validator-0');
    assert.strictEqual(JSON.parse(silentForwarded.line).result.source, 'validator');
    const silentMajority = await routing.readFleetRpcMajority('account_lines', { account: 'pf1' }, 100);
    assert.strictEqual(silentMajority.ok, true);
    assert.strictEqual(silentMajority.result.source, 'validator');
    assert.strictEqual(silentMajority.source.read_replica, undefined);
    assert.ok(Date.now() - silentStart < 1500, 'silent replica failover should complete promptly');

    // Unreachable replica (closed port / ECONNREFUSED) also fails over to validator.
    await replica.close();
    const closedTarget = await routing.resolveRpcTarget('ledger');
    const closedForwarded = await routing.rpcForwardLine(
      { id: 'closed-replica', method: 'ledger', params: {} },
      2000,
      'default',
      closedTarget.endpoint,
    );
    assert.strictEqual(closedForwarded.endpoint.validatorId, 'validator-0');
    assert.strictEqual(JSON.parse(closedForwarded.line).result.source, 'validator');
  } finally {
    routing.stopUpstreamRpc();
    await Promise.all([replica.close(), validator.close()]);
  }
}

async function testSingleUpstreamModeFailoverAndUnsetReplicas() {
  const replica = await startMockRpcServer((req) => ({
    version: 'postfiat-local-rpc-v1',
    id: req.id,
    ok: false,
    result: null,
    error: { code: 'storage_unavailable', message: 'recovering' },
    events: [],
  }));
  const primary = await startMockRpcServer((req) => ({
    version: 'postfiat-local-rpc-v1',
    id: req.id,
    ok: true,
    result: { source: 'primary' },
    error: null,
    events: [],
  }));
  const fleetValidator = await startMockRpcServer((req) => ({
    version: 'postfiat-local-rpc-v1',
    id: req.id,
    ok: true,
    result: { source: 'fleet-validator' },
    error: null,
    events: [],
  }));

  const routingWithReplica = makeRouting({
    replicasEnv: `replica-0=127.0.0.1:${replica.port}`,
    validators: [{ validatorId: 'validator-0', host: '127.0.0.1', port: fleetValidator.port }],
    fleetConfigured: false,
    primaryPort: primary.port,
  });
  const routingUnset = makeRouting({
    replicasEnv: '',
    validators: [{ validatorId: 'validator-0', host: '127.0.0.1', port: fleetValidator.port }],
    fleetConfigured: true,
    primaryPort: primary.port,
  });

  try {
    const target = await routingWithReplica.resolveRpcTarget('account_lines');
    assert.strictEqual(target.endpoint.validatorId, 'replica-0');
    const forwarded = await routingWithReplica.rpcForwardLine(
      { id: 'single-upstream', method: 'account_lines', params: {} },
      2000,
      'default',
      target.endpoint,
    );
    assert.strictEqual(forwarded.endpoint.validatorId, 'primary');
    assert.strictEqual(JSON.parse(forwarded.line).result.source, 'primary');
    assert.strictEqual(fleetValidator.requests.length, 0);

    // When RPC_READ_REPLICAS is unset, reads go directly to RPC_FLEET validators.
    assert.strictEqual(routingUnset.READ_REPLICAS.length, 0);
    const unsetTarget = await routingUnset.resolveRpcTarget('account_lines');
    assert.strictEqual(unsetTarget.endpoint.validatorId, 'validator-0');
  } finally {
    routingWithReplica.stopUpstreamRpc();
    routingUnset.stopUpstreamRpc();
    await Promise.all([replica.close(), primary.close(), fleetValidator.close()]);
  }
}

function testParseAndFailClosedValidation() {
  assert.deepStrictEqual(parseReadReplicas(undefined), []);
  assert.deepStrictEqual(parseReadReplicas(null), []);
  assert.deepStrictEqual(parseReadReplicas(''), []);
  assert.deepStrictEqual(parseReadReplicas('   '), []);

  assert.deepStrictEqual(
    parseReadReplicas('replica-0=127.0.0.1:27750, replica-1=replica.internal:27751, replica-v6=[::1]:27752, replica-v6b=[2001:db8::1]:27753'),
    [
      { validatorId: 'replica-0', host: '127.0.0.1', port: 27750 },
      { validatorId: 'replica-1', host: 'replica.internal', port: 27751 },
      { validatorId: 'replica-v6', host: '::1', port: 27752 },
      { validatorId: 'replica-v6b', host: '2001:db8::1', port: 27753 },
    ],
  );

  const invalidEntries = [
    '127.0.0.1:27750',
    '=127.0.0.1:27750',
    'replica-0=',
    'replica-0=127.0.0.1',
    'replica-0=:27750',
    'replica-0=127.0.0.1:',
    'replica-0=127.0.0.1:0',
    'replica-0=127.0.0.1:65536',
    'replica-0=127.0.0.1:-1',
    'replica-0=127.0.0.1:27750abc',
    'replica-0=127.0.0.1:abc',
    'replica 0=127.0.0.1:27750',
    'replica-0= 127.0.0.1:27750',
    'replica-0=::1:27750',
    'replica-0=[::1]',
    'replica-0=[]:27750',
    'replica-0=[not-an-ip]:27750',
    'replica-0=[127.0.0.1]:27750',
    'replica-0=127.0.0.1]:27750',
    'replica-0=replica/internal:27750',
    'replica-0=foo=bar:27750',
    'replica-0=bad..host:27750',
    'replica-0=-bad:27750',
    'bad/id=127.0.0.1:27750',
    'replica-0=127.0.0.1:27750,bad-entry',
  ];

  for (const invalid of invalidEntries) {
    assert.throws(
      () => parseReadReplicas(invalid),
      /invalid RPC_READ_REPLICAS/,
      `expected parseReadReplicas(${JSON.stringify(invalid)}) to throw`,
    );
    assert.throws(
      () => create({ RPC_READ_REPLICAS: invalid }),
      /invalid RPC_READ_REPLICAS/,
      `expected create({ RPC_READ_REPLICAS: ${JSON.stringify(invalid)} }) to throw`,
    );
  }

  assert.throws(() => parseReadReplicas(12345), /invalid RPC_READ_REPLICAS/);

  // Fail-closed when a configured read replica overlaps an active validator or primary endpoint.
  assert.throws(
    () => create({
      RPC_FLEET_CONFIGURED: true,
      RPC_FLEET: [{ validatorId: 'validator-0', host: '127.0.0.1', port: 27650 }],
      RPC_READ_REPLICAS: 'replica-0=127.0.0.1:27650',
    }),
    /overlaps validator endpoint/,
  );
  assert.throws(
    () => create({
      RPC_FLEET_CONFIGURED: false,
      RPC_HOST: '127.0.0.1',
      RPC_PORT: 27650,
      RPC_READ_REPLICAS: 'replica-0=127.0.0.1:27650',
    }),
    /overlaps validator endpoint/,
  );

  // Fail-closed at wallet-proxy/server.js startup when RPC_READ_REPLICAS env is invalid.
  const serverPath = path.join(__dirname, 'server.js');
  const startup = spawnSync(
    process.execPath,
    ['-e', `require(${JSON.stringify(serverPath)})`],
    {
      env: {
        ...process.env,
        RPC_READ_REPLICAS: 'replica-0=127.0.0.1:notaport',
      },
      encoding: 'utf8',
      timeout: 15_000,
    },
  );
  assert.notStrictEqual(startup.status, 0, 'server.js must exit non-zero on invalid RPC_READ_REPLICAS');
  assert.match(startup.stderr || '', /invalid RPC_READ_REPLICAS entry/);
}

async function testUnauthenticatedPublicDexReadsRouteToReplicasOverWebSocket() {
  const replica = await startMockRpcServer((req) => ({
    version: 'postfiat-local-rpc-v1',
    id: req.id,
    ok: true,
    result: { served_by: 'replica-0', method: req.method, offers: [] },
    error: null,
    events: [],
  }));
  const validator = await startMockRpcServer((req) => ({
    version: 'postfiat-local-rpc-v1',
    id: req.id,
    ok: true,
    result: { served_by: 'validator-0', method: req.method },
    error: null,
    events: [],
  }));

  try {
    const script = `
      const assert = require('assert');
      const WebSocket = require('ws');
      const { server, closeUpstreamRpcConnections } = require('./server');
      function callWs(port, payload) {
        return new Promise((resolve, reject) => {
          const ws = new WebSocket('ws://127.0.0.1:' + port, { headers: { origin: 'http://localhost:5173' } });
          ws.on('open', () => ws.send(JSON.stringify(payload)));
          ws.on('message', (raw) => { ws.close(); resolve(JSON.parse(raw.toString('utf8'))); });
          ws.on('error', reject);
        });
      }
      server.listen(0, '127.0.0.1', async () => {
        const port = server.address().port;
        try {
          const accountOffers = await callWs(port, {
            version: 'postfiat-local-rpc-v1',
            id: 'pub-account-offers',
            method: 'account_offers',
            params: { account: 'pf1111111111111111111111111111111111111111' },
          });
          assert.strictEqual(accountOffers.ok, true);
          assert.strictEqual(accountOffers.result.served_by, 'replica-0');
          assert.strictEqual(accountOffers.result.method, 'account_offers');

          const offerInfo = await callWs(port, {
            version: 'postfiat-local-rpc-v1',
            id: 'pub-offer-info',
            method: 'offer_info',
            params: { offer_id: 'offer-123' },
          });
          assert.strictEqual(offerInfo.ok, true);
          assert.strictEqual(offerInfo.result.served_by, 'replica-0');
          assert.strictEqual(offerInfo.result.method, 'offer_info');

          closeUpstreamRpcConnections();
          server.close(() => process.exit(0));
        } catch (error) {
          console.error(error);
          closeUpstreamRpcConnections();
          server.close(() => process.exit(1));
        }
      });
    `;
    const cleanEnv = { ...process.env };
    delete cleanEnv.LISTEN_HOST;
    delete cleanEnv.WALLET_PROXY_API_TOKENS_JSON;
    delete cleanEnv.WALLET_PROXY_API_TOKENS_FILE;
    const child = await new Promise((resolve, reject) => {
      const proc = spawn(process.execPath, ['-e', script], {
        cwd: __dirname,
        stdio: ['ignore', 'pipe', 'pipe'],
        env: {
          ...cleanEnv,
          RPC_FLEET: `validator-0=127.0.0.1:${validator.port}`,
          RPC_READ_REPLICAS: `replica-0=127.0.0.1:${replica.port}`,
          WALLET_PROXY_API_TOKEN: 'dex-public-read-replica-test-token-32-bytes-min',
          ALLOWED_ORIGINS: 'http://localhost:5173',
          NAVSWAP_IDEMPOTENCY_STORE_PATH: 'off',
          NAVSWAP_RUN_STORE_PATH: 'off',
          FASTPAY_ROUTE_WARMUP_ENABLED: 'false',
        },
      });
      let stdout = '';
      let stderr = '';
      const timer = setTimeout(() => {
        proc.kill('SIGKILL');
        reject(new Error(`proxy subprocess timed out\nstdout: ${stdout}\nstderr: ${stderr}`));
      }, 15_000);
      proc.stdout.on('data', (chunk) => { stdout += chunk.toString('utf8'); });
      proc.stderr.on('data', (chunk) => { stderr += chunk.toString('utf8'); });
      proc.on('error', (error) => { clearTimeout(timer); reject(error); });
      proc.on('close', (status) => { clearTimeout(timer); resolve({ status, stdout, stderr }); });
    });
    assert.strictEqual(child.status, 0, child.stderr || child.stdout);
    assert.deepStrictEqual(replica.requests.map((r) => r.method), ['account_offers', 'offer_info']);
    assert.strictEqual(validator.requests.length, 0, 'validators must not receive replica-served DEX reads');
  } finally {
    await Promise.all([replica.close(), validator.close()]);
  }
}

async function main() {
  testParseAndFailClosedValidation();
  await testReadRoutingAndWriteIsolation();
  await testReplicaFailoverOnDeclineAndDisconnect();
  await testSingleUpstreamModeFailoverAndUnsetReplicas();
  await testUnauthenticatedPublicDexReadsRouteToReplicasOverWebSocket();
  console.log('PASS test_read_replica_routing');
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
