'use strict';

const assert = require('assert');
const net = require('net');
const path = require('path');
const { spawn, spawnSync } = require('child_process');

delete process.env.RPC_FLEET;
delete process.env.LISTEN_HOST;

const serverExports = require('./server');
const {
  FINALITY_TCP_TIMEOUT_MS,
  RPC_FLEET,
  RPC_FLEET_CONFIGURED,
  RPC_HOST,
  TCP_TIMEOUT_MS,
  addProxyRouteEvent,
  isFastpayBroadcastMethod,
  isFinalityMethod,
  normalizeFastpayBroadcastRequest,
  parseRpcFleet,
  resolveRpcTarget,
  waitForFastpayConvergedGroup,
} = serverExports;

const REPO_ROOT = path.join(__dirname, '..');

function status(validatorId, height = 479, root = 'root-479') {
  const port = 27650 + Number(validatorId.split('-')[1]);
  return {
    ok: true,
    endpoint: { validatorId, host: `host-${validatorId}`, port },
    status: {
      block_height: height,
      block_tip_hash: `tip-${height}`,
      state_root: root,
    },
  };
}

function testProposerChoiceAndRoundSkippingAreRemoved() {
  for (const removed of [
    'chooseProposerEndpointCached',
    'chooseProposerEndpointFromStatuses',
    'chooseProposerEndpointWithRetry',
    'chooseSequencedAccountReadEndpoint',
    'collectFinalityTimeoutVotes',
    'deterministicProposer',
    'endpointStatusMeetsRoute',
    'endpointStatusMeetsSequencedReadRoute',
    'finalityFailureCanAdvanceView',
    'isSequencedAccountMethod',
    'primeNextProposerRouteCache',
    'primeNextProposerRouteCacheFromResponse',
    'proposerEndpointForHeight',
    'recoverFinalityAcrossViews',
    'rememberFinalizedReadEndpoint',
    'requestWithProxyReadiness',
    'shouldUseFirstReadySequencedRead',
  ]) {
    assert.strictEqual(
      serverExports[removed],
      undefined,
      `${removed} must be removed from wallet-proxy/server`,
    );
  }
}

function testFinalityMethodFilter() {
  assert.strictEqual(isFinalityMethod('mempool_submit_signed_transfer_finality'), true);
  assert.strictEqual(isFinalityMethod('mempool_submit_signed_payment_v2_finality'), true);
  assert.strictEqual(isFinalityMethod('mempool_submit_signed_asset_transaction_finality'), true);
  assert.strictEqual(isFinalityMethod('mempool_submit_signed_offer_transaction_finality'), true);
  assert.strictEqual(isFinalityMethod('mempool_submit_signed_escrow_transaction_finality'), true);
  assert.strictEqual(isFinalityMethod('mempool_submit_fastlane_primary_finality'), true);
  assert.strictEqual(isFinalityMethod('status'), false);
  assert.strictEqual(isFinalityMethod('mempool_submit_signed_transfer'), false);
}

function testFastpayBroadcastMethodFilter() {
  assert.strictEqual(isFastpayBroadcastMethod('wrap_owned'), false);
  assert.strictEqual(isFastpayBroadcastMethod('unwrap_owned'), false);
  assert.strictEqual(isFastpayBroadcastMethod('owned_apply'), true);
  assert.strictEqual(isFastpayBroadcastMethod('owned_unwrap_apply'), true);
  assert.strictEqual(isFastpayBroadcastMethod('owned_objects'), false);
  assert.strictEqual(isFastpayBroadcastMethod('owned_sign'), false);
  assert.strictEqual(isFastpayBroadcastMethod('owned_unwrap_sign'), false);
}

function testRemovedWrapIsNotNormalizedIntoMutation() {
  const normalized = normalizeFastpayBroadcastRequest({
    version: 'postfiat-local-rpc-v1',
    id: 'wrap',
    method: 'wrap_owned',
    params: {
      from_address: 'pfabc',
      owner_pubkey_hex: 'aa',
      amount: 10,
      asset: 'PFT',
    },
  });
  assert.strictEqual(normalized.params.object_id, undefined);

  const preselected = normalizeFastpayBroadcastRequest({
    version: 'postfiat-local-rpc-v1',
    id: 'wrap',
    method: 'wrap_owned',
    params: {
      from_address: 'pfabc',
      owner_pubkey_hex: 'aa',
      amount: 10,
      asset: 'PFT',
      object_id: '11'.repeat(32),
    },
  });
  assert.strictEqual(preselected.params.object_id, '11'.repeat(32));
}

async function testFastpayConvergenceWaitRefreshesUntilRequiredCount() {
  const fleet = [0, 1, 2, 3, 4, 5]
    .map((idx) => ({ validatorId: `validator-${idx}`, host: `host-${idx}`, port: 27650 + idx }));
  const fourConverged = [
    status('validator-0', 100, 'root-100'),
    status('validator-1', 100, 'root-100'),
    status('validator-2', 100, 'root-100'),
    status('validator-3', 100, 'root-100'),
    status('validator-4', 99, 'root-99'),
    status('validator-5', 99, 'root-99'),
  ];
  const allConverged = [0, 1, 2, 3, 4, 5]
    .map((idx) => status(`validator-${idx}`, 100, 'root-100'));
  let attempts = 0;
  const selected = await waitForFastpayConvergedGroup(fleet, {
    retryMs: 0,
    timeoutMs: 1000,
    requiredCount: 6,
    collectStatuses: async (_fleet, options) => {
      attempts += 1;
      assert.strictEqual(options.forceRefresh, attempts > 1);
      return attempts === 1 ? fourConverged : allConverged;
    },
  });

  assert.strictEqual(selected.majority.length, 6);
  assert.strictEqual(selected.quorum, 5);
  assert.strictEqual(selected.required_count, 6);
  assert.strictEqual(selected.attempts, 2);
}

function testParseFleet() {
  const parsed = parseRpcFleet('validator-0=127.0.0.1:27650,validator-1=127.0.0.2:27651');
  assert.deepStrictEqual(parsed[0], { validatorId: 'validator-0', host: '127.0.0.1', port: 27650 });
  assert.deepStrictEqual(parsed[1], { validatorId: 'validator-1', host: '127.0.0.2', port: 27651 });
}

function testRouteEventInjection() {
  const line = JSON.stringify({ id: 'x', ok: true, result: {}, events: [] });
  assert.strictEqual(addProxyRouteEvent(line, null), line);

  const fastpay = JSON.parse(addProxyRouteEvent(line, {
    routed: true,
    route_kind: 'fastpay_vote',
    validator: 'validator-3',
    height: 486,
    quorum: 5,
    converged_count: 6,
  }));
  assert.strictEqual(fastpay.proxy_route.validator, 'validator-3');
  assert.strictEqual(fastpay.events[0].event_type, 'proxy_fastpay_vote_route');

  const generic = JSON.parse(addProxyRouteEvent(line, {
    routed: true,
    validator: 'validator-2',
  }));
  assert.strictEqual(generic.proxy_route.validator, 'validator-2');
  assert.strictEqual(generic.events[0].event_type, 'proxy_rpc_route');
}

async function testSingleUpstreamModeWhenRpcFleetIsUnset() {
  assert.strictEqual(RPC_FLEET_CONFIGURED, false);
  assert.strictEqual(RPC_FLEET.length, 6);
  assert.strictEqual(TCP_TIMEOUT_MS, 30_000);
  assert.strictEqual(FINALITY_TCP_TIMEOUT_MS, 120_000);

  const statusTarget = await resolveRpcTarget('status');
  assert.deepStrictEqual(statusTarget, {
    endpoint: { validatorId: 'primary', host: RPC_HOST, port: 27650 },
    route: null,
  });

  const finalityTarget = await resolveRpcTarget('mempool_submit_signed_transfer_finality');
  assert.deepStrictEqual(finalityTarget, {
    endpoint: { validatorId: 'primary', host: RPC_HOST, port: 27650 },
    route: null,
  });

  for (const method of ['owned_sign', 'owned_unwrap_sign', 'owned_sign_v3', 'owned_unwrap_sign_v3']) {
    await assert.rejects(resolveRpcTarget(method), /requires request-aware routing/);
  }
}

function startMockValidator(handler) {
  return new Promise((resolve) => {
    const requests = [];
    const srv = net.createServer((socket) => {
      socket.setEncoding('utf8');
      let buffer = '';
      socket.on('data', (chunk) => {
        buffer += chunk;
        let idx;
        while ((idx = buffer.indexOf('\n')) >= 0) {
          const line = buffer.slice(0, idx);
          buffer = buffer.slice(idx + 1);
          if (!line.trim()) continue;
          const request = JSON.parse(line);
          requests.push(request);
          handler(request, socket);
        }
      });
    });
    srv.listen(0, '127.0.0.1', () => {
      resolve({
        server: srv,
        port: srv.address().port,
        requests,
        close: () => new Promise((done) => srv.close(done)),
      });
    });
  });
}

function reserveClosedPort() {
  return new Promise((resolve) => {
    const srv = net.createServer();
    srv.listen(0, '127.0.0.1', () => {
      const { port } = srv.address();
      srv.close(() => resolve(port));
    });
  });
}

function runProxySubprocessScript(env, script) {
  const cleanEnv = { ...process.env };
  delete cleanEnv.RPC_FLEET;
  delete cleanEnv.LISTEN_HOST;
  delete cleanEnv.WALLET_PROXY_API_TOKENS_JSON;
  delete cleanEnv.WALLET_PROXY_API_TOKENS_FILE;
  Object.assign(cleanEnv, {
    WALLET_PROXY_API_TOKEN: 'proxy-forward-only-test-token-32-bytes-minimum',
    ALLOWED_ORIGINS: 'http://localhost:5173',
    NAVSWAP_IDEMPOTENCY_STORE_PATH: 'off',
    NAVSWAP_RUN_STORE_PATH: 'off',
    FASTPAY_ROUTE_WARMUP_ENABLED: 'false',
    ...env,
  });
  return new Promise((resolve, reject) => {
    const child = spawn(process.execPath, ['-e', script], {
      cwd: __dirname,
      env: cleanEnv,
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    let stdout = '';
    let stderr = '';
    const timer = setTimeout(() => {
      child.kill('SIGKILL');
      reject(new Error(`proxy subprocess timed out\nstdout: ${stdout}\nstderr: ${stderr}`));
    }, 15_000);
    child.stdout.on('data', (chunk) => { stdout += chunk.toString('utf8'); });
    child.stderr.on('data', (chunk) => { stderr += chunk.toString('utf8'); });
    child.on('error', (error) => {
      clearTimeout(timer);
      reject(error);
    });
    child.on('close', (status) => {
      clearTimeout(timer);
      resolve({ status, stdout, stderr });
    });
  });
}

async function testFinalityForwardsDirectlyWithoutProxyReadinessOrTimeoutVotes() {
  const upstream = await startMockValidator((request, socket) => {
    if (request.id === 'fin-ok') {
      socket.write(JSON.stringify({
        version: 'postfiat-local-rpc-v1',
        id: request.id,
        ok: true,
        result: { finality: { block: { header: { height: 10, state_root: 'r10' } } } },
        error: null,
        events: [],
      }) + '\n');
      return;
    }
    if (request.id === 'fin-spent') {
      socket.write(JSON.stringify({
        version: 'postfiat-local-rpc-v1',
        id: request.id,
        ok: false,
        result: null,
        error: { code: 'rpc_finality_view_spent', message: 'view 0 spent' },
        events: [],
      }) + '\n');
      return;
    }
    socket.write(JSON.stringify({
      version: 'postfiat-local-rpc-v1',
      id: request.id,
      ok: false,
      result: null,
      error: { code: 'rpc_finality_submit_failed', message: 'vote request timed out' },
      events: [],
    }) + '\n');
  });

  try {
    const script = `
      const assert = require('assert');
      const WebSocket = require('ws');
      const { server, closeUpstreamRpcConnections } = require('./server');
      const TOKEN = process.env.WALLET_PROXY_API_TOKEN;
      function callWs(port, payload) {
        return new Promise((resolve, reject) => {
          const ws = new WebSocket('ws://127.0.0.1:' + port, { headers: { origin: 'http://localhost:5173' } });
          ws.on('open', () => ws.send(JSON.stringify({ ...payload, proxy_auth_token: TOKEN })));
          ws.on('message', (raw) => { ws.close(); resolve(JSON.parse(raw.toString('utf8'))); });
          ws.on('error', reject);
        });
      }
      server.listen(0, '127.0.0.1', async () => {
        const port = server.address().port;
        try {
          const ok = await callWs(port, {
            version: 'postfiat-local-rpc-v1',
            id: 'fin-ok',
            method: 'mempool_submit_signed_transfer_finality',
            params: { signed_transfer_json: '{"signed":true}' },
          });
          assert.strictEqual(ok.ok, true);
          assert.strictEqual(ok.proxy_route, undefined);

          const spent = await callWs(port, {
            version: 'postfiat-local-rpc-v1',
            id: 'fin-spent',
            method: 'mempool_submit_signed_transfer_finality',
            params: { signed_transfer_json: '{"signed":true}' },
          });
          assert.strictEqual(spent.ok, false);
          assert.strictEqual(spent.error.code, 'rpc_finality_view_spent');

          const failed = await callWs(port, {
            version: 'postfiat-local-rpc-v1',
            id: 'fin-failed',
            method: 'mempool_submit_signed_transfer_finality',
            params: { signed_transfer_json: '{"signed":true}' },
          });
          assert.strictEqual(failed.ok, false);
          assert.strictEqual(failed.error.code, 'rpc_finality_submit_failed');

          const timeoutVote = await callWs(port, {
            version: 'postfiat-local-rpc-v1',
            id: 'client-timeout',
            method: 'consensus_v2_timeout_vote',
            params: { block_height: 11, view: 0 },
          });
          assert.strictEqual(timeoutVote.ok, false);
          assert.strictEqual(timeoutVote.error.code, 'proxy_internal_method');
          assert.strictEqual(timeoutVote.error.message, 'consensus timeout votes are internal to validators');

          closeUpstreamRpcConnections();
          server.close(() => process.exit(0));
        } catch (error) {
          console.error(error);
          closeUpstreamRpcConnections();
          server.close(() => process.exit(1));
        }
      });
    `;
    const result = await runProxySubprocessScript({
      RPC_HOST: '127.0.0.1',
      RPC_PORT: String(upstream.port),
    }, script);
    assert.strictEqual(result.status, 0, result.stderr || result.stdout);

    assert.strictEqual(upstream.requests.length, 3, 'proxy must forward each finality submit once with no recovery calls');
    assert.strictEqual(
      upstream.requests.some((req) => req.method === 'consensus_v2_timeout_vote'),
      false,
      'proxy must never send consensus_v2_timeout_vote',
    );
    assert.strictEqual(
      upstream.requests.some((req) => req.method === 'status'),
      false,
      'proxy must not probe validator status for finality forwarding',
    );
    for (const req of upstream.requests) {
      assert.deepStrictEqual(Object.keys(req.params), ['signed_transfer_json']);
      assert.strictEqual(req.params.proxy_required_current_height, undefined);
      assert.strictEqual(req.params.proxy_required_state_root, undefined);
      assert.strictEqual(req.params.proxy_required_parent_hash, undefined);
      assert.strictEqual(req.params.proxy_readiness_timeout_ms, undefined);
      assert.strictEqual(req.params.proxy_consensus_view, undefined);
      assert.strictEqual(req.params.proxy_timeout_votes_encoding, undefined);
    }
  } finally {
    await upstream.close();
  }
}

async function testExplicitRpcFleetForwardsAcrossHealthyValidatorsAndSkipsUnreachable() {
  const deadPort = await reserveClosedPort();
  const v1 = await startMockValidator((request, socket) => {
    socket.write(JSON.stringify({
      version: 'postfiat-local-rpc-v1',
      id: request.id,
      ok: true,
      result: { served_by: 'validator-1' },
      error: null,
      events: [],
    }) + '\n');
  });
  const v2 = await startMockValidator((request, socket) => {
    socket.write(JSON.stringify({
      version: 'postfiat-local-rpc-v1',
      id: request.id,
      ok: true,
      result: { served_by: 'validator-2' },
      error: null,
      events: [],
    }) + '\n');
  });

  try {
    const fleet = [
      `validator-0=127.0.0.1:${deadPort}`,
      `validator-1=127.0.0.1:${v1.port}`,
      `validator-2=127.0.0.1:${v2.port}`,
    ].join(',');
    const script = `
      const assert = require('assert');
      const WebSocket = require('ws');
      const { RPC_FLEET_CONFIGURED, server, closeUpstreamRpcConnections } = require('./server');
      assert.strictEqual(RPC_FLEET_CONFIGURED, true);
      const TOKEN = process.env.WALLET_PROXY_API_TOKEN;
      function callWs(port, payload) {
        return new Promise((resolve, reject) => {
          const ws = new WebSocket('ws://127.0.0.1:' + port, { headers: { origin: 'http://localhost:5173' } });
          ws.on('open', () => ws.send(JSON.stringify({ ...payload, proxy_auth_token: TOKEN })));
          ws.on('message', (raw) => { ws.close(); resolve(JSON.parse(raw.toString('utf8'))); });
          ws.on('error', reject);
        });
      }
      server.listen(0, '127.0.0.1', async () => {
        const port = server.address().port;
        try {
          const servedBy = [];
          for (let i = 0; i < 4; i += 1) {
            const resp = await callWs(port, {
              version: 'postfiat-local-rpc-v1',
              id: 'fleet-' + i,
              method: 'mempool_submit_signed_transfer_finality',
              params: { signed_transfer_json: '{"seq":' + i + '}' },
            });
            assert.strictEqual(resp.ok, true);
            servedBy.push(resp.result.served_by);
          }
          assert.ok(servedBy.includes('validator-1'), 'must forward to healthy validator-1');
          assert.ok(servedBy.includes('validator-2'), 'must forward to healthy validator-2');
          closeUpstreamRpcConnections();
          server.close(() => process.exit(0));
        } catch (error) {
          console.error(error);
          closeUpstreamRpcConnections();
          server.close(() => process.exit(1));
        }
      });
    `;
    const result = await runProxySubprocessScript({ RPC_FLEET: fleet }, script);
    assert.strictEqual(result.status, 0, result.stderr || result.stdout);
    assert.strictEqual(v1.requests.length + v2.requests.length, 4);
    assert.ok(v1.requests.length >= 1 && v2.requests.length >= 1);
    for (const req of [...v1.requests, ...v2.requests]) {
      assert.deepStrictEqual(Object.keys(req.params), ['signed_transfer_json']);
    }
  } finally {
    await v1.close();
    await v2.close();
  }
}

async function testFinalityNeverRetriesAfterBytesWrittenToConnectedSocket() {
  const dropAfterRead = await startMockValidator((_request, socket) => {
    socket.destroy();
  });
  const backup = await startMockValidator((request, socket) => {
    socket.write(JSON.stringify({
      version: 'postfiat-local-rpc-v1',
      id: request.id,
      ok: true,
      result: { served_by: 'validator-1' },
      error: null,
      events: [],
    }) + '\n');
  });

  try {
    const fleet = [
      `validator-0=127.0.0.1:${dropAfterRead.port}`,
      `validator-1=127.0.0.1:${backup.port}`,
    ].join(',');
    const script = `
      const assert = require('assert');
      const WebSocket = require('ws');
      const { server, closeUpstreamRpcConnections } = require('./server');
      const TOKEN = process.env.WALLET_PROXY_API_TOKEN;
      server.listen(0, '127.0.0.1', async () => {
        const port = server.address().port;
        try {
          const resp = await new Promise((resolve, reject) => {
            const ws = new WebSocket('ws://127.0.0.1:' + port, { headers: { origin: 'http://localhost:5173' } });
            ws.on('open', () => ws.send(JSON.stringify({
              version: 'postfiat-local-rpc-v1',
              id: 'single-shot-fin',
              method: 'mempool_submit_signed_transfer_finality',
              params: { signed_transfer_json: '{"once":true}' },
              proxy_auth_token: TOKEN,
            })));
            ws.on('message', (raw) => { ws.close(); resolve(JSON.parse(raw.toString('utf8'))); });
            ws.on('error', reject);
          });
          assert.strictEqual(resp.ok, false);
          assert.strictEqual(resp.error.code, 'proxy_connection_error');
          closeUpstreamRpcConnections();
          server.close(() => process.exit(0));
        } catch (error) {
          console.error(error);
          closeUpstreamRpcConnections();
          server.close(() => process.exit(1));
        }
      });
    `;
    const result = await runProxySubprocessScript({ RPC_FLEET: fleet }, script);
    assert.strictEqual(result.status, 0, result.stderr || result.stdout);
    assert.strictEqual(dropAfterRead.requests.length, 1, 'validator-0 received the single finality write');
    assert.strictEqual(backup.requests.length, 0, 'proxy must never retry a finality submit after bytes are written');
  } finally {
    await dropAfterRead.close();
    await backup.close();
  }
}

async function testFinalityTcpTimeoutMsIsUsedForFinalityMethods() {
  const slow = await startMockValidator((request, socket) => {
    const delayMs = request.method === 'status' ? 120 : 250;
    const timer = setTimeout(() => {
      if (!socket.destroyed) {
        socket.write(JSON.stringify({
          version: 'postfiat-local-rpc-v1',
          id: request.id,
          ok: true,
          result: { delayed: true },
          error: null,
          events: [],
        }) + '\n');
      }
    }, delayMs);
    timer.unref?.();
  });

  try {
    const script = `
      const assert = require('assert');
      const WebSocket = require('ws');
      const { FINALITY_TCP_TIMEOUT_MS, server, closeUpstreamRpcConnections } = require('./server');
      const TOKEN = process.env.WALLET_PROXY_API_TOKEN;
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
          const expectOk = process.env.EXPECT_FINALITY_OK === 'true';
          assert.strictEqual(FINALITY_TCP_TIMEOUT_MS, expectOk ? 2000 : 80);

          const statusResp = await callWs(port, {
            version: 'postfiat-local-rpc-v1',
            id: 'slow-status',
            method: 'status',
            params: {},
          });
          assert.strictEqual(statusResp.ok, true, 'non-finality reads use TCP_TIMEOUT_MS');

          const finResp = await callWs(port, {
            version: 'postfiat-local-rpc-v1',
            id: 'slow-fin',
            method: 'mempool_submit_signed_transfer_finality',
            params: { signed_transfer_json: '{"slow":true}' },
            proxy_auth_token: TOKEN,
          });
          if (expectOk) {
            assert.strictEqual(finResp.ok, true);
          } else {
            assert.strictEqual(finResp.ok, false);
            assert.strictEqual(finResp.error.code, 'proxy_connection_error');
          }
          closeUpstreamRpcConnections();
          server.close(() => process.exit(0));
        } catch (error) {
          console.error(error);
          closeUpstreamRpcConnections();
          server.close(() => process.exit(1));
        }
      });
    `;
    const shortTimeout = await runProxySubprocessScript({
      RPC_HOST: '127.0.0.1',
      RPC_PORT: String(slow.port),
      FINALITY_TCP_TIMEOUT_MS: '80',
      EXPECT_FINALITY_OK: 'false',
    }, script);
    assert.strictEqual(shortTimeout.status, 0, shortTimeout.stderr || shortTimeout.stdout);

    const longTimeout = await runProxySubprocessScript({
      RPC_HOST: '127.0.0.1',
      RPC_PORT: String(slow.port),
      FINALITY_TCP_TIMEOUT_MS: '2000',
      EXPECT_FINALITY_OK: 'true',
    }, script);
    assert.strictEqual(longTimeout.status, 0, longTimeout.stderr || longTimeout.stdout);
  } finally {
    await slow.close();
  }
}

function testWalletFeedAndTcpCapEnvAreValidatedAtStartup() {
  const probe = "require('./wallet-proxy/server'); process.stdout.write('loaded');";
  const run = (env) => spawnSync(process.execPath, ['-e', probe], {
    cwd: REPO_ROOT,
    encoding: 'utf8',
    env: { ...process.env, ...env },
  });

  const interval = run({ WALLET_SUBSCRIPTION_INTERVAL_MS: 'abc' });
  assert.notStrictEqual(interval.status, 0, 'a malformed feed interval must not start the proxy');
  assert.ok(interval.stderr.includes('WALLET_SUBSCRIPTION_INTERVAL_MS must be an integer between 1 and 3600000'), interval.stderr);

  const minInterval = run({ WALLET_SUBSCRIPTION_MIN_INTERVAL_MS: '0' });
  assert.notStrictEqual(minInterval.status, 0, 'a zero feed interval floor must not start the proxy');
  assert.ok(minInterval.stderr.includes('WALLET_SUBSCRIPTION_MIN_INTERVAL_MS must be an integer between 1 and 3600000'), minInterval.stderr);

  const readTimeout = run({ WALLET_SUBSCRIPTION_READ_TIMEOUT_MS: '-1' });
  assert.notStrictEqual(readTimeout.status, 0, 'a negative feed read timeout must not start the proxy');
  assert.ok(readTimeout.stderr.includes('WALLET_SUBSCRIPTION_READ_TIMEOUT_MS must be an integer between 1 and 600000'), readTimeout.stderr);

  const tcpCap = run({ MAX_TCP_PER_WS: 'abc' });
  assert.notStrictEqual(tcpCap.status, 0, 'a malformed per-connection TCP cap must not start the proxy');
  assert.ok(tcpCap.stderr.includes('MAX_TCP_PER_WS must be an integer between 1 and 4096'), tcpCap.stderr);

  for (const [name, value, bounds] of [
    ['WALLET_SUBSCRIPTION_INTERVAL_MS', '1500junk', '1 and 3600000'],
    ['WALLET_SUBSCRIPTION_MIN_INTERVAL_MS', '1.5', '1 and 3600000'],
    ['WALLET_SUBSCRIPTION_READ_TIMEOUT_MS', '5e3', '1 and 600000'],
    ['MAX_TCP_PER_WS', '32junk', '1 and 4096'],
    ['WALLET_PROXY_MUTATION_CONCURRENCY', '16ms', '1 and 4096'],
  ]) {
    const partial = run({ [name]: value });
    assert.notStrictEqual(partial.status, 0, `${name}=${value} must not start the proxy`);
    assert.ok(partial.stderr.includes(`${name} must be an integer between ${bounds}`), partial.stderr);
  }

  const padded = run({ WALLET_SUBSCRIPTION_INTERVAL_MS: ' 2000 ' });
  assert.strictEqual(padded.status, 0, padded.stderr);
  assert.strictEqual(padded.stdout, 'loaded');

  const valid = run({
    WALLET_SUBSCRIPTION_INTERVAL_MS: '2000',
    WALLET_SUBSCRIPTION_MIN_INTERVAL_MS: '1',
    WALLET_SUBSCRIPTION_READ_TIMEOUT_MS: '600000',
    MAX_TCP_PER_WS: '4096',
  });
  assert.strictEqual(valid.status, 0, valid.stderr);
  assert.strictEqual(valid.stdout, 'loaded');

  const unset = run({ WALLET_SUBSCRIPTION_INTERVAL_MS: '', MAX_TCP_PER_WS: '' });
  assert.strictEqual(unset.status, 0, unset.stderr);
  assert.strictEqual(unset.stdout, 'loaded');
}

function testRpcTcpRequestReusesKeepAliveConnectionWhenEnabled() {
  const script = `
    const net = require('net');
    const { closeUpstreamRpcConnections, rpcTcpRequest } = require('./wallet-proxy/server');
    let connectionCount = 0;
    const server = net.createServer((socket) => {
      connectionCount += 1;
      let buffer = '';
      socket.on('data', (chunk) => {
        buffer += chunk.toString('utf8');
        let idx;
        while ((idx = buffer.indexOf('\\n')) >= 0) {
          const line = buffer.slice(0, idx);
          buffer = buffer.slice(idx + 1);
          const request = JSON.parse(line);
          socket.write(JSON.stringify({
            version: 'postfiat-local-rpc-v1',
            id: request.id,
            ok: true,
            result: { method: request.method },
            error: null,
            events: [],
          }) + '\\n');
        }
      });
    });
    server.listen(0, '127.0.0.1', async () => {
      const port = server.address().port;
      try {
        const first = await rpcTcpRequest('127.0.0.1', port, {
          version: 'postfiat-local-rpc-v1',
          id: 'first',
          method: 'status',
          params: {},
        }, 1000);
        const second = await rpcTcpRequest('127.0.0.1', port, {
          version: 'postfiat-local-rpc-v1',
          id: 'second',
          method: 'server_info',
          params: {},
        }, 1000);
        const ok = first.result.method === 'status'
          && second.result.method === 'server_info'
          && connectionCount === 1;
        closeUpstreamRpcConnections();
        server.close(() => process.exit(ok ? 0 : 1));
      } catch (error) {
        console.error(error);
        closeUpstreamRpcConnections();
        server.close(() => process.exit(1));
      }
    });
  `;
  const result = spawnSync(
    process.execPath,
    ['-e', script],
    {
      cwd: REPO_ROOT,
      env: { ...process.env, ENABLE_UPSTREAM_KEEPALIVE: 'true' },
      encoding: 'utf8',
    },
  );
  assert.strictEqual(result.status, 0, result.stderr || result.stdout);
}

function testBooleanEnvFlagsAreValidatedAtStartup() {
  const probe = "require('./wallet-proxy/server'); process.stdout.write('loaded');";
  const run = (env) => spawnSync(process.execPath, ['-e', probe], {
    cwd: REPO_ROOT,
    encoding: 'utf8',
    env: { ...process.env, ...env },
  });

  for (const [name, value] of [
    ['INJECT_RPC_CAPS', 'no'],
    ['FASTPAY_ROUTE_WARMUP_ENABLED', 'Off'],
    ['FASTPAY_REQUIRE_PRIMARY_SUCCESS', 'enabled'],
    ['ENABLE_UPSTREAM_KEEPALIVE', '2'],
    ['FASTPAY_CERTIFICATE_FINALITY_ENABLED', 'tru'],
  ]) {
    const refused = run({ [name]: value });
    assert.notStrictEqual(refused.status, 0, `${name}=${value} must not start the proxy`);
    assert.ok(refused.stderr.includes(`${name} must be true or false`), refused.stderr);
  }

  const accepted = run({
    INJECT_RPC_CAPS: 'FALSE',
    FASTPAY_ROUTE_WARMUP_ENABLED: '0',
    FASTPAY_REQUIRE_PRIMARY_SUCCESS: 'TRUE',
    ENABLE_UPSTREAM_KEEPALIVE: 'False',
    FASTPAY_CERTIFICATE_FINALITY_ENABLED: 'true',
  });
  assert.strictEqual(accepted.status, 0, accepted.stderr);
  assert.strictEqual(accepted.stdout, 'loaded');

  const empty = run({ FASTPAY_REQUIRE_PRIMARY_SUCCESS: '', ENABLE_UPSTREAM_KEEPALIVE: '' });
  assert.strictEqual(empty.status, 0, empty.stderr);
  assert.strictEqual(empty.stdout, 'loaded');

  const script = `
    const net = require('net');
    const { closeUpstreamRpcConnections, rpcTcpRequest } = require('./wallet-proxy/server');
    let connections = 0;
    const server = net.createServer((socket) => {
      connections += 1;
      let buffer = '';
      socket.on('data', (chunk) => {
        buffer += chunk.toString('utf8');
        let idx;
        while ((idx = buffer.indexOf('\\n')) >= 0) {
          const request = JSON.parse(buffer.slice(0, idx));
          buffer = buffer.slice(idx + 1);
          socket.write(JSON.stringify({ version: 'postfiat-local-rpc-v1', id: request.id, ok: true, result: {}, error: null, events: [] }) + '\\n');
        }
      });
    });
    server.listen(0, '127.0.0.1', async () => {
      const port = server.address().port;
      const request = (id) => rpcTcpRequest('127.0.0.1', port, { version: 'postfiat-local-rpc-v1', id, method: 'status', params: {} }, 1000);
      await request('first');
      await request('second');
      process.stdout.write(String(connections));
      closeUpstreamRpcConnections();
      server.close(() => process.exit(0));
    });
  `;
  const connectionsWith = (value) => {
    const result = spawnSync(process.execPath, ['-e', script], {
      cwd: REPO_ROOT,
      encoding: 'utf8',
      env: { ...process.env, ENABLE_UPSTREAM_KEEPALIVE: value },
    });
    assert.strictEqual(result.status, 0, result.stderr);
    return result.stdout;
  };
  assert.strictEqual(connectionsWith('false'), '2');
  assert.strictEqual(connectionsWith('0'), '2', 'ENABLE_UPSTREAM_KEEPALIVE=0 must disable the keep-alive pool');
  assert.strictEqual(connectionsWith('true'), '1');
  assert.strictEqual(connectionsWith('1'), '1', 'ENABLE_UPSTREAM_KEEPALIVE=1 must enable the keep-alive pool');
}

function testRouteTimingEnvIsValidatedAtStartup() {
  const probe = "const { FINALITY_TCP_TIMEOUT_MS } = require('./wallet-proxy/server'); process.stdout.write(String(FINALITY_TCP_TIMEOUT_MS));";
  const run = (env) => spawnSync(process.execPath, ['-e', probe], {
    cwd: REPO_ROOT,
    encoding: 'utf8',
    env: { ...process.env, ...env },
  });

  const malformed = run({ FINALITY_TCP_TIMEOUT_MS: 'abc' });
  assert.notStrictEqual(malformed.status, 0, 'a malformed finality timeout must not start the proxy');
  assert.ok(malformed.stderr.includes('FINALITY_TCP_TIMEOUT_MS must be an integer between 1 and 600000'), malformed.stderr);

  const zero = run({ FINALITY_TCP_TIMEOUT_MS: '0' });
  assert.notStrictEqual(zero.status, 0, 'a zero finality timeout must not start the proxy');
  assert.ok(zero.stderr.includes('FINALITY_TCP_TIMEOUT_MS must be an integer between 1 and 600000'), zero.stderr);

  const fastpay = run({ FASTPAY_ROUTE_TIMEOUT_MS: '-5' });
  assert.notStrictEqual(fastpay.status, 0, 'a negative fastpay route timeout must not start the proxy');
  assert.ok(fastpay.stderr.includes('FASTPAY_ROUTE_TIMEOUT_MS must be an integer between 1 and 600000'), fastpay.stderr);

  for (const [name, value, bounds] of [
    ['FINALITY_TCP_TIMEOUT_MS', '120000ms', '1 and 600000'],
    ['FINALITY_TCP_TIMEOUT_MS', '600001', '1 and 600000'],
    ['FASTPAY_ROUTE_TIMEOUT_MS', '600000ms', '1 and 600000'],
    ['FASTPAY_ROUTE_RETRY_MS', '50.0', '0 and 60000'],
  ]) {
    const partial = run({ [name]: value });
    assert.notStrictEqual(partial.status, 0, `${name}=${value} must not start the proxy`);
    assert.ok(partial.stderr.includes(`${name} must be an integer between ${bounds}`), partial.stderr);
  }

  const padded = run({ FINALITY_TCP_TIMEOUT_MS: ' 45000 ' });
  assert.strictEqual(padded.status, 0, padded.stderr);
  assert.strictEqual(padded.stdout, '45000');

  const valid = run({ FINALITY_TCP_TIMEOUT_MS: '600000', FASTPAY_ROUTE_TIMEOUT_MS: '10000', FASTPAY_ROUTE_RETRY_MS: '0' });
  assert.strictEqual(valid.status, 0, valid.stderr);
  assert.strictEqual(valid.stdout, '600000');

  const unset = run({ FINALITY_TCP_TIMEOUT_MS: '' });
  assert.strictEqual(unset.status, 0, unset.stderr);
  assert.strictEqual(unset.stdout, '120000');
}

function testRemainingIntegerEnvIsValidatedAtStartup() {
  const probe = "require('./wallet-proxy/server'); process.stdout.write('loaded');";
  const run = (env) => spawnSync(process.execPath, ['-e', probe], {
    cwd: REPO_ROOT,
    encoding: 'utf8',
    env: { ...process.env, FASTPAY_ROUTE_WARMUP_ENABLED: 'false', ...env },
  });

  for (const [name, value, bounds] of [
    ['RPC_PORT', '8080x', '1 and 65535'],
    ['LISTEN_PORT', '8080.5', '0 and 65535'],
    ['FASTPAY_FLEET_STATUS_CACHE_MS', '1e4', '0 and 600000'],
    ['FASTPAY_ROUTE_REFRESH_MS', '5e3', '250 and 600000'],
    ['FASTPAY_CERTIFICATE_RETRY_MS', '2000ms', '250 and 600000'],
    ['NAVSWAP_IDEMPOTENCY_TTL_MS', '86400000junk', '1000 and 2592000000'],
    ['NAVSWAP_QUOTE_FRESHNESS_TTL_MS', '3e5', '1000 and 86400000'],
    ['NAVSWAP_SETTLEMENT_RECEIPT_MAX_SNAPSHOT_AGE_BLOCKS', '100.0', '1 and 100000'],
    ['NAVSWAP_SETTLEMENT_RECEIPT_SAFETY_BLOCKS', '5blocks', '0 and 100000'],
    ['RPC_PORT', '65536', '1 and 65535'],
    ['LISTEN_PORT', '-1', '0 and 65535'],
    ['FASTPAY_CERTIFICATE_RETRY_MS', '249', '250 and 600000'],
    ['NAVSWAP_QUOTE_FRESHNESS_TTL_MS', '999', '1000 and 86400000'],
    ['NAVSWAP_SETTLEMENT_RECEIPT_MAX_SNAPSHOT_AGE_BLOCKS', '0', '1 and 100000'],
  ]) {
    const refused = run({ [name]: value });
    assert.notStrictEqual(refused.status, 0, `${name}=${value} must not start the proxy`);
    assert.ok(refused.stderr.includes(`${name} must be an integer between ${bounds}`), refused.stderr);
  }

  const bounds = run({
    RPC_PORT: '65535',
    LISTEN_PORT: '0',
    FASTPAY_FLEET_STATUS_CACHE_MS: '0',
    FASTPAY_ROUTE_REFRESH_MS: '250',
    FASTPAY_CERTIFICATE_RETRY_MS: '250',
    NAVSWAP_IDEMPOTENCY_TTL_MS: '1000',
    NAVSWAP_QUOTE_FRESHNESS_TTL_MS: ' 86400000 ',
    NAVSWAP_SETTLEMENT_RECEIPT_MAX_SNAPSHOT_AGE_BLOCKS: '100000',
    NAVSWAP_SETTLEMENT_RECEIPT_SAFETY_BLOCKS: '0',
  });
  assert.strictEqual(bounds.status, 0, bounds.stderr);
  assert.strictEqual(bounds.stdout, 'loaded');

  const defaults = run({ RPC_PORT: '', LISTEN_PORT: '', FASTPAY_FLEET_STATUS_CACHE_MS: '', NAVSWAP_SETTLEMENT_RECEIPT_SAFETY_BLOCKS: '' });
  assert.strictEqual(defaults.status, 0, defaults.stderr);
  assert.strictEqual(defaults.stdout, 'loaded');
}

async function testCooldownSkipsUnhealthyEndpointAndSingleShotWorksInBothModes() {
  const { EventEmitter } = require('events');
  const { create: createRpcRouting } = require('./rpc-routing');

  for (const keepAlive of [true, false]) {
    let now = 10_000;
    const connectAttempts = [];
    const writesByPort = new Map();
    const downPorts = new Set([27650]);
    const dropAfterWritePorts = new Set();

    const fakeNet = {
      connect(port) {
        connectAttempts.push(port);
        const socket = new EventEmitter();
        socket.destroyed = false;
        socket.readyState = 'opening';
        socket.setKeepAlive = () => {};
        socket.destroy = () => { socket.destroyed = true; socket.readyState = 'closed'; };
        socket.end = () => { socket.readyState = 'closed'; };
        socket.write = (payload) => {
          const list = writesByPort.get(port) || [];
          const parsed = JSON.parse(payload);
          list.push(parsed);
          writesByPort.set(port, list);
          if (dropAfterWritePorts.has(port)) {
            setImmediate(() => {
              const err = new Error('connection reset');
              err.code = 'ECONNRESET';
              socket.emit('error', err);
            });
            return;
          }
          setImmediate(() => {
            socket.emit('data', Buffer.from(JSON.stringify({
              version: 'postfiat-local-rpc-v1',
              id: parsed.id,
              ok: true,
              result: { port },
              error: null,
              events: [],
            }) + '\n'));
          });
        };
        setImmediate(() => {
          if (downPorts.has(port)) {
            const err = new Error('connect ECONNREFUSED');
            err.code = 'ECONNREFUSED';
            socket.emit('error', err);
            return;
          }
          socket.readyState = 'open';
          socket.emit('connect');
        });
        return socket;
      },
    };

    const fleet = [
      { validatorId: 'validator-0', host: '127.0.0.1', port: 27650 },
      { validatorId: 'validator-1', host: '127.0.0.1', port: 27651 },
      { validatorId: 'validator-2', host: '127.0.0.1', port: 27652 },
    ];
    const routing = createRpcRouting({
      ENABLE_UPSTREAM_KEEPALIVE: keepAlive,
      ENDPOINT_UNHEALTHY_COOLDOWN_MS: 5_000,
      RPC_FLEET: fleet,
      RPC_FLEET_CONFIGURED: true,
      RPC_HOST: '127.0.0.1',
      RPC_PORT: 27650,
      TCP_TIMEOUT_MS: 1_000,
      net: fakeNet,
      upstreamClockMs: () => now,
    });

    // Request 1 tries validator-0, gets ECONNREFUSED before write, marks it unhealthy, and fails over to validator-1.
    const t1 = await routing.resolveRpcTarget('mempool_submit_signed_transfer_finality');
    assert.strictEqual(t1.endpoint.port, 27650);
    const r1 = await routing.rpcForwardLine({ id: 'r1', method: 'mempool_submit_signed_transfer_finality', params: {} }, 1000, 'default', t1.endpoint);
    assert.strictEqual(r1.endpoint.port, 27651);
    assert.strictEqual((writesByPort.get(27650) || []).length, 0);
    assert.strictEqual((writesByPort.get(27651) || []).length, 1);

    // During cooldown, validator-0 is skipped completely.
    const attemptsBefore = connectAttempts.filter((port) => port === 27650).length;
    for (let i = 2; i <= 5; i += 1) {
      const target = await routing.resolveRpcTarget('status');
      assert.notStrictEqual(target.endpoint.port, 27650, 'unhealthy endpoint must be skipped during cooldown');
      await routing.rpcForwardLine({ id: `r${i}`, method: 'status', params: {} }, 1000, 'default', target.endpoint);
    }
    assert.strictEqual(connectAttempts.filter((port) => port === 27650).length, attemptsBefore);

    // After cooldown expires and validator-0 recovers, it rejoins forwarding.
    downPorts.delete(27650);
    now += 5_001;
    let sawRecovered = false;
    for (let i = 6; i <= 9; i += 1) {
      const target = await routing.resolveRpcTarget('status');
      const res = await routing.rpcForwardLine({ id: `r${i}`, method: 'status', params: {} }, 1000, 'default', target.endpoint);
      if (res.endpoint.port === 27650) sawRecovered = true;
    }
    assert.strictEqual(sawRecovered, true, 'recovered validator must rejoin after cooldown');

    // A reset after bytes are written must never fail over to another validator.
    dropAfterWritePorts.add(27650);
    const writesBefore = [...writesByPort.values()].reduce((sum, list) => sum + list.length, 0);
    await assert.rejects(
      routing.rpcForwardLine(
        { id: 'single-shot', method: 'mempool_submit_signed_transfer_finality', params: {} },
        1000,
        'default',
        fleet[0],
      ),
      /connection reset/,
    );
    const writesAfter = [...writesByPort.values()].reduce((sum, list) => sum + list.length, 0);
    assert.strictEqual(writesAfter - writesBefore, 1, 'bytes must be written once with no failover after write');
    routing.closeUpstreamRpcConnections();
  }
}

async function main() {
  testProposerChoiceAndRoundSkippingAreRemoved();
  testFinalityMethodFilter();
  testFastpayBroadcastMethodFilter();
  testRemovedWrapIsNotNormalizedIntoMutation();
  await testFastpayConvergenceWaitRefreshesUntilRequiredCount();
  testParseFleet();
  testRouteEventInjection();
  await testSingleUpstreamModeWhenRpcFleetIsUnset();
  await testFinalityForwardsDirectlyWithoutProxyReadinessOrTimeoutVotes();
  await testExplicitRpcFleetForwardsAcrossHealthyValidatorsAndSkipsUnreachable();
  await testFinalityNeverRetriesAfterBytesWrittenToConnectedSocket();
  await testFinalityTcpTimeoutMsIsUsedForFinalityMethods();
  await testCooldownSkipsUnhealthyEndpointAndSingleShotWorksInBothModes();
  testRpcTcpRequestReusesKeepAliveConnectionWhenEnabled();
  testBooleanEnvFlagsAreValidatedAtStartup();
  testWalletFeedAndTcpCapEnvAreValidatedAtStartup();
  testRouteTimingEnvIsValidatedAtStartup();
  testRemainingIntegerEnvIsValidatedAtStartup();
  console.log('proxy forward-only routing tests passed');
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
