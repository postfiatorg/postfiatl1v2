'use strict';
require('./isolated-test-home');

const assert = require('assert');
const fs = require('fs');
const net = require('net');
const os = require('os');
const path = require('path');
const { spawn, spawnSync } = require('child_process');

delete process.env.RPC_FLEET;
delete process.env.LISTEN_HOST;

// Every proxy subprocess writes its own outbox; one file has one writer.
const childOutboxDir = fs.mkdtempSync(path.join(os.tmpdir(), 'proposer-routing-outbox-'));
process.on('exit', () => fs.rmSync(childOutboxDir, { recursive: true, force: true }));
let childOutboxCount = 0;
const nextChildOutboxPath = () => path.join(childOutboxDir, `outbox-${childOutboxCount++}.json`);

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
    FASTPAY_CERTIFICATE_OUTBOX_PATH: nextChildOutboxPath(),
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
    env: { ...process.env, FASTPAY_CERTIFICATE_OUTBOX_PATH: nextChildOutboxPath(), ...env },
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
      env: { ...process.env, FASTPAY_CERTIFICATE_OUTBOX_PATH: nextChildOutboxPath(), ENABLE_UPSTREAM_KEEPALIVE: 'true' },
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
    env: { ...process.env, FASTPAY_CERTIFICATE_OUTBOX_PATH: nextChildOutboxPath(), ...env },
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
      env: { ...process.env, FASTPAY_CERTIFICATE_OUTBOX_PATH: nextChildOutboxPath(), ENABLE_UPSTREAM_KEEPALIVE: value },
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
    env: { ...process.env, FASTPAY_CERTIFICATE_OUTBOX_PATH: nextChildOutboxPath(), ...env },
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
    env: { ...process.env, FASTPAY_CERTIFICATE_OUTBOX_PATH: nextChildOutboxPath(), FASTPAY_ROUTE_WARMUP_ENABLED: 'false', ...env },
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

async function testProposerAwareSubmitRoutingFailoverAndStaleFallback() {
  const { EventEmitter } = require('events');
  const { create: createRpcRouting } = require('./rpc-routing');

  let now = 50_000;
  const downPorts = new Set();
  const socketsByPort = new Map();
  const writesByPort = new Map();
  const nextResponseById = new Map();

  function takePortDown(port) {
    downPorts.add(port);
    for (const socket of socketsByPort.get(port) || []) {
      if (!socket.destroyed) {
        socket.destroyed = true;
        socket.readyState = 'closed';
        socket.emit('close');
      }
    }
    socketsByPort.delete(port);
  }

  const fakeNet = {
    connect(port) {
      const socket = new EventEmitter();
      socket.destroyed = false;
      socket.readyState = 'opening';
      socket.setKeepAlive = () => {};
      socket.destroy = () => { socket.destroyed = true; socket.readyState = 'closed'; };
      socket.end = () => { socket.readyState = 'closed'; };
      socket.write = (payload) => {
        const parsed = JSON.parse(payload);
        const list = writesByPort.get(port) || [];
        list.push(parsed);
        writesByPort.set(port, list);
        const custom = nextResponseById.get(parsed.id);
        const reply = custom !== undefined
          ? custom
          : {
            version: 'postfiat-local-rpc-v1',
            id: parsed.id,
            ok: true,
            result: { port },
            error: null,
            events: [],
          };
        setImmediate(() => {
          socket.emit('data', Buffer.from(JSON.stringify(reply) + '\n'));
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
        const openList = socketsByPort.get(port) || [];
        openList.push(socket);
        socketsByPort.set(port, openList);
        socket.emit('connect');
      });
      return socket;
    },
  };

  // Deliberately pass fleet out of order to prove lexicographical leader_for_view alignment.
  const fleet = [
    { validatorId: 'validator-2', host: '127.0.0.1', port: 28652 },
    { validatorId: 'validator-0', host: '127.0.0.1', port: 28650 },
    { validatorId: 'validator-3', host: '127.0.0.1', port: 28653 },
    { validatorId: 'validator-1', host: '127.0.0.1', port: 28651 },
  ];
  const routing = createRpcRouting({
    ENABLE_UPSTREAM_KEEPALIVE: true,
    ENDPOINT_UNHEALTHY_COOLDOWN_MS: 5_000,
    PROPOSER_TIP_TTL_MS: 15_000,
    RPC_FLEET: fleet,
    RPC_FLEET_CONFIGURED: true,
    RPC_HOST: '127.0.0.1',
    RPC_PORT: 28650,
    RPC_READ_REPLICAS: 'replica-0=127.0.0.1:28750',
    TCP_TIMEOUT_MS: 1_000,
    net: fakeNet,
    upstreamClockMs: () => now,
  });

  try {
    // 1. Cold start (unknown height): submits fall back to round-robin across healthy validators.
    const coldTargets = [];
    for (let i = 0; i < 4; i += 1) {
      coldTargets.push((await routing.resolveRpcTarget('mempool_submit_signed_transfer_finality')).endpoint.validatorId);
    }
    assert.strictEqual(new Set(coldTargets).size, 4, 'unknown tip height must round-robin across fleet');

    // 2. Historical blocks(from_height) must NOT seed tip height.
    nextResponseById.set('hist-blocks', {
      version: 'postfiat-local-rpc-v1',
      id: 'hist-blocks',
      ok: true,
      result: [{ header: { height: 2 } }],
      error: null,
      events: [],
    });
    const histTarget = await routing.resolveRpcTarget('blocks');
    await routing.rpcForwardLine(
      { version: 'postfiat-local-rpc-v1', id: 'hist-blocks', method: 'blocks', params: { from_height: 1, limit: 1 } },
      1000,
      'default',
      histTarget.endpoint,
    );
    const afterHist = [];
    for (let i = 0; i < 4; i += 1) {
      afterHist.push((await routing.resolveRpcTarget('mempool_submit_signed_transfer_finality')).endpoint.validatorId);
    }
    assert.strictEqual(new Set(afterHist).size, 4, 'historical blocks(from_height) must not pin submits');

    // Sends one tip-height read to each named fleet validator; 3 of 4 is a quorum.
    async function reportFrom(validatorIds, id, method, result, params = {}) {
      nextResponseById.set(id, { version: 'postfiat-local-rpc-v1', id, ok: true, result, error: null, events: [] });
      for (const validatorId of validatorIds) {
        const endpoint = fleet.find((entry) => entry.validatorId === validatorId);
        const res = await routing.rpcForwardLine({ version: 'postfiat-local-rpc-v1', id, method, params }, 1000, 'default', endpoint);
        assert.strictEqual(res.endpoint.validatorId, validatorId);
      }
    }

    // 3. One validator's status at h=100 does not set a preference; a quorum does ->
    //    next proposer for height 101 is (101 % 4) = validator-1.
    await reportFrom(['validator-0'], 'st-100', 'status', { block_height: 100 });
    const belowQuorum = [];
    for (let i = 0; i < 4; i += 1) {
      belowQuorum.push((await routing.resolveRpcTarget('mempool_submit_signed_transfer_finality')).endpoint.validatorId);
    }
    assert.strictEqual(new Set(belowQuorum).size, 4, 'one validator report must not pin submits');
    await reportFrom(['validator-2', 'validator-3'], 'st-100', 'status', { block_height: 100 });

    for (const submitMethod of [
      'mempool_submit_signed_transfer_finality',
      'mempool_submit_signed_transfer',
      'mempool_submit_signed_offer_transaction_finality',
      'mempool_submit_signed_payment_v2_finality',
    ]) {
      const target = await routing.resolveRpcTarget(submitMethod);
      assert.strictEqual(target.endpoint.validatorId, 'validator-1', `${submitMethod} at h=100 must prefer validator-1`);
      assert.strictEqual(target.route, null);
    }
    // Direct rpcForwardLine without preferredEndpoint also prefers validator-1.
    nextResponseById.set('fin-101', {
      version: 'postfiat-local-rpc-v1',
      id: 'fin-101',
      ok: true,
      result: { finality: { block: { header: { height: 101, state_root: 'r101' } } } },
      error: null,
      events: [],
    });
    const fin101 = await routing.rpcForwardLine(
      { version: 'postfiat-local-rpc-v1', id: 'fin-101', method: 'mempool_submit_signed_transfer_finality', params: {} },
      1000,
      'default',
      null,
    );
    assert.strictEqual(fin101.endpoint.validatorId, 'validator-1');

    // 4. Finality response at height 101 immediately advances next proposer to (102 % 4) = validator-2!
    const nextAfterFin = await routing.resolveRpcTarget('mempool_submit_signed_transfer_finality');
    assert.strictEqual(nextAfterFin.endpoint.validatorId, 'validator-2');

    // 5. Lagging lower height response (e.g. replica ledger at 100) within TTL must NOT regress tip height 101.
    nextResponseById.set('lag-ledger', {
      version: 'postfiat-local-rpc-v1',
      id: 'lag-ledger',
      ok: true,
      result: { ledger_index: 100 },
      error: null,
      events: [],
    });
    const ledgerTarget = await routing.resolveRpcTarget('ledger');
    assert.strictEqual(ledgerTarget.endpoint.validatorId, 'replica-0');
    await routing.rpcForwardLine({ version: 'postfiat-local-rpc-v1', id: 'lag-ledger', method: 'ledger', params: {} }, 1000, 'default', ledgerTarget.endpoint);
    assert.strictEqual(
      (await routing.resolveRpcTarget('mempool_submit_signed_transfer_finality')).endpoint.validatorId,
      'validator-2',
      'lagging replica must not regress observed tip height',
    );

    // 6. Failover when predicted proposer (validator-2, port 28652) refuses connect:
    //    marks validator-2 unhealthy and immediately fails over to the next healthy fleet candidate.
    takePortDown(28652);
    const tFail = await routing.resolveRpcTarget('mempool_submit_signed_transfer_finality');
    assert.strictEqual(tFail.endpoint.validatorId, 'validator-2');
    const rFail = await routing.rpcForwardLine(
      { version: 'postfiat-local-rpc-v1', id: 'fin-failover', method: 'mempool_submit_signed_transfer_finality', params: {} },
      1000,
      routing.FINALITY_UPSTREAM_CHANNEL,
      tFail.endpoint,
    );
    assert.notStrictEqual(rFail.endpoint.validatorId, 'validator-2', 'must fail over away from down proposer');
    assert.strictEqual(rFail.endpoint.validatorId, 'validator-0', 'must fail over to next healthy fleet entry');

    // While validator-2 is in unhealthy cooldown, submits must skip validator-2 completely (never pin unhealthy).
    for (let i = 0; i < 4; i += 1) {
      const target = await routing.resolveRpcTarget('mempool_submit_signed_transfer_finality');
      assert.notStrictEqual(target.endpoint.validatorId, 'validator-2', 'unhealthy proposer must be skipped during cooldown');
    }

    // Even if a stale preferredEndpoint pointing at unhealthy validator-2 is passed to rpcForwardLine, it skips it.
    const skippedStalePreferred = await routing.rpcForwardLine(
      { version: 'postfiat-local-rpc-v1', id: 'fin-skip-unhealthy', method: 'mempool_submit_signed_transfer_finality', params: {} },
      1000,
      'default',
      fleet[0], // validator-2
    );
    assert.notStrictEqual(skippedStalePreferred.endpoint.validatorId, 'validator-2');

    // 7. After cooldown expires (still within 15s tip TTL) and validator-2 recovers, proposer routing resumes.
    downPorts.delete(28652);
    now += 5_001;
    assert.strictEqual(
      (await routing.resolveRpcTarget('mempool_submit_signed_transfer_finality')).endpoint.validatorId,
      'validator-2',
      'recovered proposer must resume priority while tip height is fresh',
    );

    // 8. Non-submit reads (status) continue to round-robin rather than pinning to proposer.
    const statusTargets = [];
    for (let i = 0; i < 4; i += 1) {
      statusTargets.push((await routing.resolveRpcTarget('status')).endpoint.validatorId);
    }
    assert.strictEqual(new Set(statusTargets).size, 4, 'non-submit reads must keep round-robin');

    // 9. Advance via tip blocks (without from_height) -> height 102 -> next proposer is (103 % 4) = validator-3.
    //    A replica's tip blocks never count; validators' do.
    nextResponseById.set('tip-blocks', {
      version: 'postfiat-local-rpc-v1',
      id: 'tip-blocks',
      ok: true,
      result: [{ header: { height: 101 } }, { header: { height: 102 } }],
      error: null,
      events: [],
    });
    const blkTarget = await routing.resolveRpcTarget('blocks');
    assert.strictEqual(blkTarget.endpoint.validatorId, 'replica-0');
    await routing.rpcForwardLine({ version: 'postfiat-local-rpc-v1', id: 'tip-blocks', method: 'blocks', params: { limit: 2 } }, 1000, 'default', blkTarget.endpoint);
    assert.strictEqual(
      (await routing.resolveRpcTarget('mempool_submit_signed_transfer_finality')).endpoint.validatorId,
      'validator-2',
      'replica tip blocks must not move the proposer choice',
    );
    await reportFrom(
      ['validator-0', 'validator-1', 'validator-3'],
      'tip-blocks',
      'blocks',
      [{ header: { height: 101 } }, { header: { height: 102 } }],
      { limit: 2 },
    );
    assert.strictEqual(
      (await routing.resolveRpcTarget('mempool_submit_signed_transfer_finality')).endpoint.validatorId,
      'validator-3',
    );

    // 10. Replica returning duplicate height 102 does NOT extend TTL past original observation.
    now += 10_000;
    nextResponseById.set('dup-replica-ledger', {
      version: 'postfiat-local-rpc-v1',
      id: 'dup-replica-ledger',
      ok: true,
      result: { ledger_index: 102 },
      error: null,
      events: [],
    });
    const dupLedgerTarget = await routing.resolveRpcTarget('ledger');
    await routing.rpcForwardLine({ version: 'postfiat-local-rpc-v1', id: 'dup-replica-ledger', method: 'ledger', params: {} }, 1000, 'default', dupLedgerTarget.endpoint);

    // 11. Duplicate replica response at TTL + 1 must latch expiry even BEFORE any submit resolves,
    //     so a subsequent backward clock rollback cannot revive the expired tip.
    now += 5_001; // 10_000 + 5_001 = 15_001 > 15_000 (no submit resolved yet!)
    nextResponseById.set('post-exp-latch-dup', {
      version: 'postfiat-local-rpc-v1',
      id: 'post-exp-latch-dup',
      ok: true,
      result: { ledger_index: 102 },
      error: null,
      events: [],
    });
    const latchTarget = await routing.resolveRpcTarget('ledger');
    assert.strictEqual(latchTarget.endpoint.validatorId, 'replica-0');
    await routing.rpcForwardLine({ version: 'postfiat-local-rpc-v1', id: 'post-exp-latch-dup', method: 'ledger', params: {} }, 1000, 'default', latchTarget.endpoint);

    // Roll clock back to TTL - 1 with no intervening submit: expired latch must stay set.
    now -= 5_000;
    const rollbackTargets = [];
    for (let i = 0; i < 4; i += 1) {
      rollbackTargets.push((await routing.resolveRpcTarget('mempool_submit_signed_transfer_finality')).endpoint.validatorId);
    }
    assert.strictEqual(new Set(rollbackTargets).size, 4, 'duplicate replica after expiry + clock rollback must stay round-robin');
    now += 5_000;

    // 11b. After expiry, a lagging replica (101) or repeating replica (102) must NOT re-arm proposer preference.
    for (const [id, ledgerIndex] of [['post-exp-lag', 101], ['post-exp-repeat', 102]]) {
      nextResponseById.set(id, {
        version: 'postfiat-local-rpc-v1',
        id,
        ok: true,
        result: { ledger_index: ledgerIndex },
        error: null,
        events: [],
      });
      const t = await routing.resolveRpcTarget('ledger');
      assert.strictEqual(t.endpoint.validatorId, 'replica-0');
      await routing.rpcForwardLine({ version: 'postfiat-local-rpc-v1', id, method: 'ledger', params: {} }, 1000, 'default', t.endpoint);
      const targetsAfterReplica = [];
      for (let i = 0; i < 4; i += 1) {
        targetsAfterReplica.push((await routing.resolveRpcTarget('mempool_submit_signed_transfer_finality')).endpoint.validatorId);
      }
      assert.strictEqual(new Set(targetsAfterReplica).size, 4, `replica ${id} must not re-arm expired proposer preference`);
    }

    // 12. A quorum observes the tip via account (height 103) -> next proposer (104 % 4) = validator-0.
    await reportFrom(
      ['validator-0', 'validator-1', 'validator-2'],
      'acc-103',
      'account',
      { address: 'pf1', balance: 100, block_height: 103 },
      { address: 'pf1' },
    );
    assert.strictEqual(
      (await routing.resolveRpcTarget('mempool_submit_signed_transfer_finality')).endpoint.validatorId,
      'validator-0',
    );

    // 13a. When every validator is cooling down, four consecutive resolve-and-forward submits must hit
    //      all four distinct validators (no double round-robin advance).
    for (const entry of fleet) {
      routing.markEndpointUnhealthy(entry, now);
    }
    const resolveAndForwardCooling = [];
    for (let i = 0; i < 4; i += 1) {
      const target = await routing.resolveRpcTarget('mempool_submit_signed_transfer_finality');
      const res = await routing.rpcForwardLine(
        { version: 'postfiat-local-rpc-v1', id: `all-cool-raf-${i}`, method: 'mempool_submit_signed_transfer_finality', params: {} },
        1000,
        routing.FINALITY_UPSTREAM_CHANNEL,
        target.endpoint,
      );
      resolveAndForwardCooling.push(res.endpoint.validatorId);
      for (const entry of fleet) routing.markEndpointUnhealthy(entry, now);
    }
    assert.strictEqual(
      new Set(resolveAndForwardCooling).size,
      4,
      'all-cooling resolve-and-forward must visit all four validators without skipping',
    );

    // 13b. When every validator is cooling down and callers pass a fixed stale preferredEndpoint,
    //      the stale preference is dropped and submits rotate across all four validators.
    const allCoolingAttempts = [];
    for (let i = 0; i < 4; i += 1) {
      const res = await routing.rpcForwardLine(
        { version: 'postfiat-local-rpc-v1', id: `all-cool-${i}`, method: 'mempool_submit_signed_transfer_finality', params: {} },
        1000,
        routing.FINALITY_UPSTREAM_CHANNEL,
        fleet[1], // validator-0 (marked unhealthy)
      );
      allCoolingAttempts.push(res.endpoint.validatorId);
      for (const entry of fleet) routing.markEndpointUnhealthy(entry, now);
    }
    assert.strictEqual(
      new Set(allCoolingAttempts).size,
      4,
      'all-unhealthy fallback must rotate instead of hammering the stale preferred endpoint',
    );
  } finally {
    routing.closeUpstreamRpcConnections();
  }

  // 14. UTF-8 byte-order leader selection matches Rust BTreeSet<String> (U+E000 before U+10000).
  const unicodeFleet = [
    { validatorId: '\u{10000}', host: '127.0.0.1', port: 28801 }, // UTF-8: F0 90 80 80 (UTF-16: D800 DC00)
    { validatorId: '\uE000', host: '127.0.0.1', port: 28802 },    // UTF-8: EE 80 80    (UTF-16: E000)
  ];
  const unicodeRouting = createRpcRouting({
    ENABLE_UPSTREAM_KEEPALIVE: false,
    PROPOSER_TIP_TTL_MS: 15_000,
    RPC_FLEET: unicodeFleet,
    RPC_FLEET_CONFIGURED: true,
    RPC_HOST: '127.0.0.1',
    RPC_PORT: 28801,
    TCP_TIMEOUT_MS: 1_000,
    net: fakeNet,
    upstreamClockMs: () => now,
  });
  try {
    nextResponseById.set('unicode-st', {
      version: 'postfiat-local-rpc-v1',
      id: 'unicode-st',
      ok: true,
      result: { block_height: 1 },
      error: null,
      events: [],
    });
    // Two validators: the quorum is both.
    for (const endpoint of unicodeFleet) {
      await unicodeRouting.rpcForwardLine(
        { version: 'postfiat-local-rpc-v1', id: 'unicode-st', method: 'status', params: {} },
        1000,
        'default',
        endpoint,
      );
    }
    // nextHeight = 2 -> 2 % 2 = 0 -> UTF-8 smallest is U+E000 (0xEE < 0xF0), whereas UTF-16 would pick U+10000.
    const nextProposer = await unicodeRouting.resolveRpcTarget('mempool_submit_signed_transfer_finality');
    assert.strictEqual(nextProposer.endpoint.validatorId, '\uE000', 'leader ordering must use UTF-8 byte order');
  } finally {
    unicodeRouting.closeUpstreamRpcConnections();
  }
}

async function testWebSocketProposerAwareFinalityRoutingEndToEnd() {
  const makeValidator = (id) => startMockValidator((request, socket) => {
    if (request.method === 'status') {
      socket.write(JSON.stringify({
        version: 'postfiat-local-rpc-v1',
        id: request.id,
        ok: true,
        result: { node_id: id, block_height: 100 },
        error: null,
        events: [],
      }) + '\n');
      return;
    }
    if (request.method === 'mempool_submit_signed_transfer_finality') {
      const nextHeight = request.id === 'ws-fin-1' ? 101 : 102;
      socket.write(JSON.stringify({
        version: 'postfiat-local-rpc-v1',
        id: request.id,
        ok: true,
        result: {
          served_by: id,
          finality: { block: { header: { height: nextHeight, state_root: `r${nextHeight}` } } },
        },
        error: null,
        events: [],
      }) + '\n');
      return;
    }
    socket.write(JSON.stringify({
      version: 'postfiat-local-rpc-v1',
      id: request.id,
      ok: true,
      result: { served_by: id },
      error: null,
      events: [],
    }) + '\n');
  });

  const v0 = await makeValidator('validator-0');
  const v1 = await makeValidator('validator-1');
  const v2 = await makeValidator('validator-2');

  try {
    const fleet = [
      `validator-0=127.0.0.1:${v0.port}`,
      `validator-1=127.0.0.1:${v1.port}`,
      `validator-2=127.0.0.1:${v2.port}`,
    ].join(',');
    const script = `
      const assert = require('assert');
      const WebSocket = require('ws');
      const { server, closeUpstreamRpcConnections } = require('./server');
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
          // Status reads rotate across the fleet; with three validators the quorum is all three.
          for (let i = 0; i < 3; i += 1) {
            const st = await callWs(port, {
              version: 'postfiat-local-rpc-v1',
              id: 'ws-status-' + i,
              method: 'status',
              params: {},
            });
            assert.strictEqual(st.ok, true);
            assert.strictEqual(st.result.block_height, 100);
          }

          // h=100 -> nextHeight=101 -> 101 % 3 = 2 -> validator-2
          const fin1 = await callWs(port, {
            version: 'postfiat-local-rpc-v1',
            id: 'ws-fin-1',
            method: 'mempool_submit_signed_transfer_finality',
            params: { signed_transfer_json: '{"seq":1}' },
            proxy_auth_token: TOKEN,
          });
          assert.strictEqual(fin1.ok, true);
          assert.strictEqual(fin1.result.served_by, 'validator-2');
          assert.strictEqual(fin1.proxy_route, undefined);

          // fin1 returned height 101 -> nextHeight=102 -> 102 % 3 = 0 -> validator-0
          const fin2 = await callWs(port, {
            version: 'postfiat-local-rpc-v1',
            id: 'ws-fin-2',
            method: 'mempool_submit_signed_transfer_finality',
            params: { signed_transfer_json: '{"seq":2}' },
            proxy_auth_token: TOKEN,
          });
          assert.strictEqual(fin2.ok, true);
          assert.strictEqual(fin2.result.served_by, 'validator-0');
          assert.strictEqual(fin2.proxy_route, undefined);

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
    const totalStatusCalls = [v0, v1, v2].reduce(
      (sum, v) => sum + v.requests.filter((r) => r.method === 'status').length,
      0,
    );
    assert.strictEqual(totalStatusCalls, 3, 'proxy must never issue extra status probes for finality submits');
    assert.strictEqual(v2.requests.filter((r) => r.id === 'ws-fin-1').length, 1);
    assert.strictEqual(v0.requests.filter((r) => r.id === 'ws-fin-2').length, 1);
    for (const req of [...v0.requests, ...v1.requests, ...v2.requests]) {
      if (req.method === 'mempool_submit_signed_transfer_finality') {
        assert.deepStrictEqual(Object.keys(req.params), ['signed_transfer_json']);
      }
    }
  } finally {
    await Promise.all([v0.close(), v1.close(), v2.close()]);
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
  await testProposerAwareSubmitRoutingFailoverAndStaleFallback();
  await testWebSocketProposerAwareFinalityRoutingEndToEnd();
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
