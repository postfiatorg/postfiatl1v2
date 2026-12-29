'use strict';
require('./isolated-test-home');

const assert = require('assert');
const { once } = require('node:events');
const { randomUUID } = require('node:crypto');
const WebSocket = require('ws');
const fs = require('fs');
const net = require('net');
const os = require('os');
const path = require('path');

function loadFreshProxy(envOverrides) {
  const saved = {};
  for (const [key, value] of Object.entries(envOverrides)) {
    saved[key] = process.env[key];
    if (value === undefined) delete process.env[key];
    else process.env[key] = String(value);
  }
  const serverPath = require.resolve('./server');
  const routingPath = require.resolve('./rpc-routing');
  delete require.cache[serverPath];
  delete require.cache[routingPath];
  const proxy = require('./server');
  return {
    proxy,
    restore() {
      proxy.closeUpstreamRpcConnections();
      process.off('exit', proxy.closeFastpayCertificateOutbox);
      proxy.closeFastpayCertificateOutbox();
      for (const [key, value] of Object.entries(saved)) {
        if (value === undefined) delete process.env[key];
        else process.env[key] = value;
      }
      delete require.cache[serverPath];
      delete require.cache[routingPath];
    },
  };
}

function committeeReport(epoch, memberIds, active = true) {
  const quorum = Math.floor((memberIds.length * 2) / 3) + 1;
  return {
    schema: 'postfiat-fastpay-recovery-committee-v1',
    active,
    committee: {
      committee_epoch: epoch,
      registry_root: `root-epoch-${epoch}`,
      quorum,
      validators: memberIds.map((validatorId) => ({ validator_id: validatorId })),
    },
  };
}

function makeCertificate({ lockId = 'lock-1', committeeEpoch = 1, voterIds }) {
  return JSON.stringify({
    order: {
      recovery: {
        lock_id: lockId,
        ...(committeeEpoch != null ? { committee_epoch: committeeEpoch } : {}),
      },
      inputs: [{ id: lockId, version: 1 }],
      outputs: [{ owner_pubkey_hex: 'recipient', value: 10, asset: 'PFT' }],
      fee: 0,
      nonce: 1,
      memos: [],
    },
    owner_pubkey_hex: 'owner',
    owner_signature_hex: 'signature',
    votes: voterIds.map((validatorId) => ({
      validator_id: validatorId,
      signature_hex: `sig-${validatorId}`,
    })),
  });
}

async function startStubFleet(validatorIds, handler) {
  const servers = [];
  const fleet = [];
  for (const validatorId of validatorIds) {
    const server = net.createServer((socket) => {
      let buffer = '';
      socket.on('data', (chunk) => {
        buffer += chunk.toString('utf8');
        let newline;
        while ((newline = buffer.indexOf('\n')) >= 0) {
          const request = JSON.parse(buffer.slice(0, newline));
          buffer = buffer.slice(newline + 1);
          const reply = handler(validatorId, request);
          if (reply === null) continue;
          const write = () => {
            socket.write(`${JSON.stringify({
              version: 'postfiat-local-rpc-v1',
              id: request.id,
              ok: reply.ok !== false,
              result: reply.ok === false ? null : reply.result,
              error: reply.ok === false ? reply.error : null,
              events: [],
            })}\n`);
          };
          if (reply.delayMs > 0) setTimeout(write, reply.delayMs);
          else write();
        }
      });
    });
    await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
    servers.push(server);
    fleet.push({ validatorId, host: '127.0.0.1', port: server.address().port });
  }
  return {
    fleet,
    fleetEnv: fleet.map((e) => `${e.validatorId}=${e.host}:${e.port}`).join(','),
    async close() {
      await Promise.all(servers.map((server) => new Promise((resolve) => server.close(resolve))));
    },
  };
}

async function testFirstVoteWithSilentValidators() {
  const ids = Array.from({ length: 25 }, (_, i) => `validator-${i}`);
  const silent = new Set([ids[3], ids[11]]);
  const late = ids[20];
  const otherTip = ids[24];
  const origin = 'https://wallet.example.test';
  const auth = randomUUID();
  const report = committeeReport(1, ids);
  const { quorum, committee_epoch } = report.committee;
  const order = { recovery: { committee_epoch, lock_id: 'first' } };
  const order_json = JSON.stringify({ order });
  let started, received;
  const statuses = [];
  const stub = await startStubFleet(ids, (validator_id, { method, params }) => {
    if (method === 'status') statuses.push(validator_id);
    if (silent.has(validator_id)) return null;
    if (method === 'fastpay_recovery_committee') return { result: report };
    if (method === 'status') {
      return { delayMs: validator_id === late ? 300 : 0, result: {
        validator_id, block_height: 10, block_tip_hash: validator_id === otherTip ? 'other' : 'tip', state_root: 'root',
      } };
    }
    if (method === 'owned_apply_v3') {
      assert.notStrictEqual(validator_id, otherTip);
      return { result: { schema: 'postfiat-fastpay-apply-ack-v1', committee_epoch,
        validator_id, lock_id: order.recovery.lock_id, signature_hex: 'bb' } };
    }
    assert.strictEqual(method, 'owned_sign_v3');
    received = performance.now();
    assert.strictEqual(validator_id, params.validator_id);
    return { result: { validator_id, signature_hex: 'aa' } };
  });
  const loaded = loadFreshProxy({
    RPC_FLEET: stub.fleetEnv, ALLOWED_ORIGINS: origin, WALLET_PROXY_API_TOKEN: auth,
    FASTPAY_ROUTE_WARMUP_ENABLED: 'false', ENABLE_UPSTREAM_KEEPALIVE: 'true',
  });
  const { proxy } = loaded;
  let ws;
  try {
    proxy.server.listen(0, '127.0.0.1');
    await once(proxy.server, 'listening');
    ws = new WebSocket(`ws://127.0.0.1:${proxy.server.address().port}`, { origin });
    await once(ws, 'open');
    assert.strictEqual(statuses.length, 0);
    const request = { version: 'postfiat-local-rpc-v1', id: 'first', method: 'owned_sign_v3',
      params: { validator_id: ids[0], order_json }, proxy_auth_token: auth };
    started = performance.now();
    ws.send(JSON.stringify(request));
    const [data] = await once(ws, 'message', { signal: AbortSignal.timeout(12000) });
    const reply = JSON.parse(data);
    assert.strictEqual(reply.result?.validator_id, ids[0]);
    const elapsed = Math.round(received - started);
    console.log(`FastPay first vote received with 2 of 25 validators silent: ${elapsed} ms`);
    assert.ok(elapsed < 1000, 'first vote waited for silent validators');
    assert.ok(reply.proxy_route.converged_count >= quorum);
    const votes = ids.filter(id => !silent.has(id)).slice(0, quorum).map(validator_id => ({ validator_id }));
    const { result } = await proxy.broadcastFastpayMutation({
      id: 'apply', method: 'owned_apply_v3', params: { cert_json: JSON.stringify({ order, votes }) },
    });
    assert.strictEqual(result.apply_acknowledgements.length, quorum);
    assert.ok(performance.now() - started < 1000, 'certificate waited for silent validators');
    const route = validator_id => proxy.chooseOwnedVoteEndpoint({ params: { validator_id, order_json } }, request.method);
    assert.strictEqual((await route(late)).endpoint.validatorId, late);
    await assert.rejects(route(otherTip), /not in the converged majority/);
    assert.deepStrictEqual(statuses.sort(), [...ids].sort());
  } finally {
    ws?.terminate();
    proxy.server.close();
    loaded.restore();
    await stub.close();
  }
}

async function testFleetLargerThanCommittee() {
  const tempDir = fs.mkdtempSync(path.join(os.tmpdir(), 'postfiat-committee-larger-'));
  const outboxPath = path.join(tempDir, 'outbox.json');
  const fleetIds = Array.from({ length: 6 }, (_, i) => `validator-${i}`);
  const committeeIds = ['validator-0', 'validator-1', 'validator-2', 'validator-3'];
  const committeeSet = new Set(committeeIds);

  let mode = 'normal';
  const seenRpcs = [];
  const stub = await startStubFleet(fleetIds, (validatorId, request) => {
    seenRpcs.push({ validatorId, method: request.method, params: request.params });
    if (request.method === 'status') {
      if (mode === 'only_two_committee_converged') {
        const onTip = validatorId === 'validator-0'
          || validatorId === 'validator-1'
          || validatorId === 'validator-4'
          || validatorId === 'validator-5';
        return {
          ok: true,
          result: {
            block_height: onTip ? 200 : 199,
            block_tip_hash: onTip ? 'tip-200' : 'tip-199',
            state_root: onTip ? 'root-200' : 'root-199',
            validator_id: validatorId,
            validator_count: 6,
          },
        };
      }
      if (mode === 'non_committee_on_different_tip') {
        const isCommittee = committeeSet.has(validatorId);
        return {
          ok: true,
          result: {
            block_height: isCommittee ? 201 : 200,
            block_tip_hash: isCommittee ? 'tip-201' : 'tip-200',
            state_root: isCommittee ? 'root-201' : 'root-200',
            validator_id: validatorId,
            validator_count: 6,
          },
        };
      }
      return {
        ok: true,
        result: {
          block_height: 200,
          block_tip_hash: 'tip-200',
          state_root: 'root-200',
          validator_id: validatorId,
          validator_count: 6,
        },
      };
    }
    if (request.method === 'fastpay_recovery_committee') {
      return { ok: true, result: committeeReport(1, committeeIds, true) };
    }
    if (request.method === 'owned_apply_v3') {
      const cert = JSON.parse(request.params.cert_json);
      const lockId = cert.order.recovery.lock_id;
      if (mode === 'non_committee_acks_only') {
        if (validatorId === 'validator-0' || validatorId === 'validator-1') {
          return {
            ok: true,
            result: {
              schema: 'postfiat-fastpay-apply-ack-v1',
              committee_epoch: 1,
              validator_id: validatorId,
              lock_id: lockId,
              certificate_digest: 'digest',
              terminal_state_digest: 'terminal',
            },
          };
        }
        if (validatorId === 'validator-4' || validatorId === 'validator-5') {
          // Non-committee validators spoofing signed apply-ack: must be rejected.
          return {
            ok: true,
            result: {
              schema: 'postfiat-fastpay-apply-ack-v1',
              committee_epoch: 1,
              validator_id: validatorId,
              lock_id: lockId,
              certificate_digest: 'digest',
              terminal_state_digest: 'terminal',
            },
          };
        }
        return { ok: false, error: { code: 'owned_apply_v3_failed', message: 'offline' } };
      }
      if (!committeeSet.has(validatorId)) {
        return {
          ok: true,
          result: {
            schema: 'postfiat-fastpay-held-effect-v1',
            validator_id: validatorId,
            lock_id: lockId,
            certificate_digest: 'digest',
            signed: false,
          },
        };
      }
      if (validatorId === 'validator-3') {
        return { ok: true, delayMs: 60, result: {
          schema: 'postfiat-fastpay-apply-ack-v1',
          committee_epoch: 1,
          validator_id: validatorId,
          lock_id: lockId,
          certificate_digest: 'digest',
          terminal_state_digest: 'terminal',
        } };
      }
      return {
        ok: true,
        result: {
          schema: 'postfiat-fastpay-apply-ack-v1',
          committee_epoch: 1,
          validator_id: validatorId,
          lock_id: lockId,
          certificate_digest: 'digest',
          terminal_state_digest: 'terminal',
        },
      };
    }
    return { ok: false, error: { code: 'unknown_method', message: request.method } };
  });

  const env = {
    RPC_FLEET: stub.fleetEnv,
    ENABLE_UPSTREAM_KEEPALIVE: 'false',
    FASTPAY_CERTIFICATE_FINALITY_ENABLED: 'true',
    FASTPAY_CERTIFICATE_OUTBOX_PATH: outboxPath,
    FASTPAY_ROUTE_WARMUP_ENABLED: 'true',
    FASTPAY_ROUTE_TIMEOUT_MS: '150',
    FASTPAY_ROUTE_RETRY_MS: '20',
    FASTPAY_FLEET_STATUS_CACHE_MS: '10000',
    FASTPAY_COMMITTEE_CACHE_MS: '10000',
  };
  const loaded = loadFreshProxy(env);
  try {
    const {
      broadcastFastpayMutation,
      chooseOwnedVoteEndpoint,
      clearFastpayCommitteeCache,
      clearFastpayFleetStatusCache,
      convergedFleetGroup,
      startFastpayRouteWarmup,
      waitForFastpayConvergedGroup,
    } = loaded.proxy;

    // 1. Warmup resolves 4-member committee (quorum 3) on a 6-node fleet.
    const warmup = startFastpayRouteWarmup();
    const initial = await warmup.initial;
    clearInterval(warmup.timer);
    assert.strictEqual(initial.quorum, 3);
    assert.strictEqual(initial.committee_size, 4);
    assert.strictEqual(initial.committee_epoch, 1);
    assert.strictEqual(initial.committee_converged_count, 4);

    // 2. Vote routing includes committee metadata and uses quorum 3.
    const voteRoute = await chooseOwnedVoteEndpoint({
      params: {
        validator_id: 'validator-2',
        order_json: JSON.stringify({ order: { recovery: { committee_epoch: 1 } } }),
      },
    }, 'owned_sign_v3');
    assert.strictEqual(voteRoute.endpoint.validatorId, 'validator-2');
    assert.strictEqual(voteRoute.route.quorum, 3);
    assert.strictEqual(voteRoute.route.committee_epoch, 1);
    assert.strictEqual(voteRoute.route.committee_size, 4);

    // 3. Committee convergence ranks committee tip above non-committee tip.
    const ranked = convergedFleetGroup([
      { ok: true, endpoint: { validatorId: 'validator-0' }, status: { block_height: 201, block_tip_hash: 't201', state_root: 'r201' } },
      { ok: true, endpoint: { validatorId: 'validator-1' }, status: { block_height: 201, block_tip_hash: 't201', state_root: 'r201' } },
      { ok: true, endpoint: { validatorId: 'validator-2' }, status: { block_height: 201, block_tip_hash: 't201', state_root: 'r201' } },
      { ok: true, endpoint: { validatorId: 'validator-3' }, status: { block_height: 200, block_tip_hash: 't200', state_root: 'r200' } },
      { ok: true, endpoint: { validatorId: 'validator-4' }, status: { block_height: 200, block_tip_hash: 't200', state_root: 'r200' } },
      { ok: true, endpoint: { validatorId: 'validator-5' }, status: { block_height: 200, block_tip_hash: 't200', state_root: 'r200' } },
      { ok: true, endpoint: { validatorId: 'validator-6' }, status: { block_height: 200, block_tip_hash: 't200', state_root: 'r200' } },
    ], committeeSet);
    assert.strictEqual(ranked[0].status.block_height, 201, 'committee tip must outrank larger non-committee tip');

    // 4. Non-committee fleet nodes do NOT count toward committee convergence quorum.
    mode = 'only_two_committee_converged';
    clearFastpayFleetStatusCache();
    await assert.rejects(
      () => waitForFastpayConvergedGroup(stub.fleet, { timeoutMs: 60, retryMs: 10 }),
      /got 2 committee members, need 3/,
      '2 committee + 2 non-committee nodes must fail convergence for quorum 3',
    );
    mode = 'normal';
    clearFastpayFleetStatusCache();

    // 5. Non-committee votes are rejected (2 committee + 2 non-committee < quorum 3).
    await assert.rejects(
      () => broadcastFastpayMutation({
        version: 'postfiat-local-rpc-v1',
        id: 'bad-votes',
        method: 'owned_apply_v3',
        params: {
          cert_json: makeCertificate({
            lockId: 'lock-bad-votes',
            committeeEpoch: 1,
            voterIds: ['validator-0', 'validator-1', 'validator-4', 'validator-5'],
          }),
        },
      }),
      /2 distinct committee votes, need 3/,
    );

    // 6. Non-committee signed acks are rejected and do NOT count toward quorum.
    mode = 'non_committee_acks_only';
    await assert.rejects(
      () => broadcastFastpayMutation({
        version: 'postfiat-local-rpc-v1',
        id: 'non-committee-acks',
        method: 'owned_apply_v3',
        params: {
          cert_json: makeCertificate({
            lockId: 'lock-non-committee-acks',
            committeeEpoch: 1,
            voterIds: ['validator-0', 'validator-1', 'validator-2'],
          }),
        },
      }),
      /2\/3 signed durable apply acknowledgements/,
    );
    mode = 'normal';

    // 7. Valid 3-of-4 certificate finalizes on 6-node fleet with held-effect from non-committee.
    const validCertJson = makeCertificate({
      lockId: 'lock-valid-4-of-6',
      committeeEpoch: 1,
      voterIds: ['validator-0', 'validator-1', 'validator-2'],
    });
    const finality = await broadcastFastpayMutation({
      version: 'postfiat-local-rpc-v1',
      id: 'valid-3-of-4',
      method: 'owned_apply_v3',
      params: { cert_json: validCertJson },
    });
    assert.strictEqual(finality.ok, true);
    assert.strictEqual(finality.result.certificate_quorum, 3);
    assert.strictEqual(finality.result.certificate_vote_count, 3);
    assert.strictEqual(finality.result.committee_epoch, 1);
    assert.strictEqual(finality.result.committee_validator_count, 4);
    assert.strictEqual(finality.result.fleet_count, 6);
    assert.strictEqual(finality.result.apply_acknowledgements.length, 3);
    assert.ok(
      finality.result.apply_acknowledgements.every((ack) => committeeSet.has(ack.validator_id)),
      'all apply acknowledgements must be committee members',
    );
    assert.ok(
      !finality.events.some((event) => /exact-six/i.test(event.message || '')),
      'finality event message must not mention exact-six',
    );
    assert.ok(
      finality.events.some((event) => /fleet replication continues/.test(event.message || '')),
      'finality event message should mention fleet replication continues',
    );

    // Wait for async replication across all 6 fleet nodes (4 committee + 2 held-effect).
    await new Promise((resolve) => setTimeout(resolve, 150));
    const outboxAfter = JSON.parse(fs.readFileSync(outboxPath, 'utf8'));
    assert.deepStrictEqual(outboxAfter.records.filter((r) => r.certificate_id === finality.result.certificate_id), []);
    assert.ok(outboxAfter.completed.some((r) => r.certificate_id === finality.result.certificate_id));

    // 8. Completed replay performs ZERO RPCs (not even committee resolution).
    clearFastpayCommitteeCache();
    clearFastpayFleetStatusCache();
    const rpcCountBeforeReplay = seenRpcs.length;
    const replay = await broadcastFastpayMutation({
      version: 'postfiat-local-rpc-v1',
      id: 'replay-3-of-4',
      method: 'owned_apply_v3',
      params: { cert_json: validCertJson },
    });
    assert.strictEqual(replay.ok, true);
    assert.deepStrictEqual(replay.result, finality.result);
    assert.strictEqual(seenRpcs.length, rpcCountBeforeReplay, 'completed replay must perform zero RPCs');
  } finally {
    loaded.restore();
    await stub.close();
    fs.rmSync(tempDir, { recursive: true, force: true });
  }

  // 9. Non-outbox broadcastFastpayMutation on 6-node fleet with 4-member committee (quorum 3).
  let nonOutboxMode = 'quorum_ok';
  const nonOutboxStub = await startStubFleet(fleetIds, (validatorId, request) => {
    if (request.method === 'status') {
      return {
        ok: true,
        result: {
          block_height: 300, block_tip_hash: 'tip-300', state_root: 'root-300',
          validator_id: validatorId, validator_count: 6,
        },
      };
    }
    if (request.method === 'fastpay_recovery_committee') {
      return { ok: true, result: committeeReport(1, committeeIds, true) };
    }
    if (request.method === 'owned_apply_v3') {
      if (nonOutboxMode === 'only_two_committee_plus_two_non_committee') {
        if (validatorId === 'validator-0' || validatorId === 'validator-1') {
          return { ok: true, result: { schema: 'postfiat-fastpay-apply-ack-v1', committee_epoch: 1, validator_id: validatorId, summary: 'ok' } };
        }
        if (validatorId === 'validator-4' || validatorId === 'validator-5') {
          return { ok: true, result: { schema: 'postfiat-fastpay-held-effect-v1', validator_id: validatorId, signed: false } };
        }
        return { ok: false, error: { code: 'apply_failed', message: 'down' } };
      }
      if (!committeeSet.has(validatorId)) {
        return { ok: true, result: { schema: 'postfiat-fastpay-held-effect-v1', validator_id: validatorId, signed: false } };
      }
      if (validatorId === 'validator-3') {
        return { ok: false, error: { code: 'apply_failed', message: 'down' } };
      }
      return {
        ok: true,
        result: {
          schema: 'postfiat-fastpay-apply-ack-v1',
          committee_epoch: 1,
          validator_id: validatorId,
          summary: `applied on ${validatorId}`,
          created_objects: [],
        },
      };
    }
    return { ok: false, error: { code: 'unknown_method', message: request.method } };
  });
  const nonOutboxLoaded = loadFreshProxy({
    RPC_FLEET: nonOutboxStub.fleetEnv,
    ENABLE_UPSTREAM_KEEPALIVE: 'false',
    FASTPAY_CERTIFICATE_FINALITY_ENABLED: 'false',
    FASTPAY_REQUIRE_PRIMARY_SUCCESS: 'false',
    FASTPAY_BROADCAST_REQUIRED_COUNT: undefined,
  });
  try {
    const { broadcastFastpayMutation } = nonOutboxLoaded.proxy;
    const req = {
      version: 'postfiat-local-rpc-v1',
      id: 'non-outbox-3-of-4',
      method: 'owned_apply_v3',
      params: { cert_json: makeCertificate({ lockId: 'non-outbox', committeeEpoch: 1, voterIds: ['validator-0', 'validator-1', 'validator-2'] }) },
    };
    const okResp = await broadcastFastpayMutation(req);
    assert.strictEqual(okResp.ok, true);
    assert.strictEqual(okResp.result.quorum, 3);
    assert.strictEqual(okResp.result.required_count, 3);
    assert.strictEqual(okResp.result.applied_count, 3);
    assert.strictEqual(okResp.result.fleet_count, 6);
    assert.strictEqual(okResp.result.committee_epoch, 1);
    assert.strictEqual(okResp.result.committee_validator_count, 4);

    nonOutboxMode = 'only_two_committee_plus_two_non_committee';
    const failResp = await broadcastFastpayMutation({ ...req, id: 'non-outbox-fail' });
    assert.strictEqual(failResp.ok, false, '2 committee + 2 non-committee held-effect must fail quorum 3');
    assert.ok(
      /failed before 3\/4 validator completion/.test(failResp.error.message),
      `expected 3/4 denominator, got: ${failResp.error.message}`,
    );
  } finally {
    nonOutboxLoaded.restore();
    await nonOutboxStub.close();
  }
  console.log('PASS fleet larger than committee (6 fleet, 4 committee, quorum 3)');
}

async function testFleetSmallerAndShiftedFromCommittee() {
  // 1. 4-node fleet with 6-member committee (quorum 5) fails convergence.
  const fourFleet = ['validator-0', 'validator-1', 'validator-2', 'validator-3'];
  const sixCommittee = ['validator-0', 'validator-1', 'validator-2', 'validator-3', 'validator-4', 'validator-5'];
  const smallStub = await startStubFleet(fourFleet, (validatorId, request) => {
    if (request.method === 'status') {
      return {
        ok: true,
        result: { block_height: 400, block_tip_hash: 'tip-400', state_root: 'root-400', validator_id: validatorId },
      };
    }
    if (request.method === 'fastpay_recovery_committee') {
      return { ok: true, result: committeeReport(1, sixCommittee, true) };
    }
    return { ok: false, error: { code: 'unknown_method', message: request.method } };
  });
  const smallLoaded = loadFreshProxy({
    RPC_FLEET: smallStub.fleetEnv,
    ENABLE_UPSTREAM_KEEPALIVE: 'false',
    FASTPAY_ROUTE_TIMEOUT_MS: '80',
    FASTPAY_ROUTE_RETRY_MS: '10',
  });
  try {
    await assert.rejects(
      () => smallLoaded.proxy.waitForFastpayConvergedGroup(smallStub.fleet, { timeoutMs: 80, retryMs: 10 }),
      /got 4 committee members, need 5/,
      '4-node fleet cannot reach quorum 5 for a 6-member committee',
    );
  } finally {
    smallLoaded.restore();
    await smallStub.close();
  }

  // 2. Shifted 6-node fleet (validator-0..5) with 6-member committee (validator-0..4 + validator-external, quorum 5):
  //    accepts vote from committee member outside fleet, ignores vote from fleet node outside committee.
  const tempDir = fs.mkdtempSync(path.join(os.tmpdir(), 'postfiat-committee-shifted-'));
  const outboxPath = path.join(tempDir, 'outbox.json');
  const shiftedFleet = ['validator-0', 'validator-1', 'validator-2', 'validator-3', 'validator-4', 'validator-5'];
  const shiftedCommittee = ['validator-0', 'validator-1', 'validator-2', 'validator-3', 'validator-4', 'validator-external'];
  const shiftedStub = await startStubFleet(shiftedFleet, (validatorId, request) => {
    if (request.method === 'status') {
      return {
        ok: true,
        result: { block_height: 450, block_tip_hash: 'tip-450', state_root: 'root-450', validator_id: validatorId },
      };
    }
    if (request.method === 'fastpay_recovery_committee') {
      return { ok: true, result: committeeReport(1, shiftedCommittee, true) };
    }
    if (request.method === 'owned_apply_v3') {
      const lockId = JSON.parse(request.params.cert_json).order.recovery.lock_id;
      if (validatorId === 'validator-5') {
        return {
          ok: true,
          result: {
            schema: 'postfiat-fastpay-held-effect-v1',
            validator_id: validatorId,
            lock_id: lockId,
            certificate_digest: 'digest',
            signed: false,
          },
        };
      }
      return {
        ok: true,
        result: {
          schema: 'postfiat-fastpay-apply-ack-v1',
          committee_epoch: 1,
          validator_id: validatorId,
          lock_id: lockId,
          certificate_digest: 'digest',
          terminal_state_digest: 'terminal',
        },
      };
    }
    return { ok: false, error: { code: 'unknown_method', message: request.method } };
  });
  const shiftedLoaded = loadFreshProxy({
    RPC_FLEET: shiftedStub.fleetEnv,
    ENABLE_UPSTREAM_KEEPALIVE: 'false',
    FASTPAY_CERTIFICATE_FINALITY_ENABLED: 'true',
    FASTPAY_CERTIFICATE_OUTBOX_PATH: outboxPath,
  });
  try {
    const { broadcastFastpayMutation } = shiftedLoaded.proxy;
    // 4 fleet committee members + validator-5 (in fleet, NOT in committee) -> only 4 committee votes < 5 -> rejected!
    await assert.rejects(
      () => broadcastFastpayMutation({
        version: 'postfiat-local-rpc-v1',
        id: 'shifted-reject-fleet-non-member',
        method: 'owned_apply_v3',
        params: {
          cert_json: makeCertificate({
            lockId: 'lock-shifted-bad',
            committeeEpoch: 1,
            voterIds: ['validator-0', 'validator-1', 'validator-2', 'validator-3', 'validator-5'],
          }),
        },
      }),
      /4 distinct committee votes, need 5/,
    );

    // 4 fleet committee members + validator-external (in committee, NOT in fleet) -> 5 committee votes >= 5 -> succeeds!
    const okResp = await broadcastFastpayMutation({
      version: 'postfiat-local-rpc-v1',
      id: 'shifted-accept-external-member',
      method: 'owned_apply_v3',
      params: {
        cert_json: makeCertificate({
          lockId: 'lock-shifted-ok',
          committeeEpoch: 1,
          voterIds: ['validator-0', 'validator-1', 'validator-2', 'validator-3', 'validator-external'],
        }),
      },
    });
    assert.strictEqual(okResp.ok, true);
    assert.strictEqual(okResp.result.certificate_quorum, 5);
    assert.strictEqual(okResp.result.certificate_vote_count, 5);
    assert.strictEqual(okResp.result.committee_validator_count, 6);
    assert.strictEqual(okResp.result.apply_acknowledgements.length, 5);
  } finally {
    shiftedLoaded.restore();
    await shiftedStub.close();
    fs.rmSync(tempDir, { recursive: true, force: true });
  }
  console.log('PASS fleet smaller than and shifted from committee');
}

async function testEpochRotationAndUnknownEpochFailClosed() {
  const tempDir = fs.mkdtempSync(path.join(os.tmpdir(), 'postfiat-committee-rotation-'));
  const outboxPath = path.join(tempDir, 'outbox.json');
  const fleetIds = Array.from({ length: 6 }, (_, i) => `validator-${i}`);
  const epoch1Members = ['validator-0', 'validator-1', 'validator-2', 'validator-3'];
  const epoch2Members = fleetIds;

  const stub = await startStubFleet(fleetIds, (validatorId, request) => {
    if (request.method === 'status') {
      return {
        ok: true,
        result: { block_height: 500, block_tip_hash: 'tip-500', state_root: 'root-500', validator_id: validatorId },
      };
    }
    if (request.method === 'fastpay_recovery_committee') {
      const requestedEpoch = request.params?.epoch;
      if (requestedEpoch === undefined || requestedEpoch === null) {
        return { ok: true, result: committeeReport(2, epoch2Members, true) };
      }
      if (requestedEpoch === 1) {
        return { ok: true, result: committeeReport(1, epoch1Members, false) };
      }
      if (requestedEpoch === 2) {
        return { ok: true, result: committeeReport(2, epoch2Members, true) };
      }
      return {
        ok: false,
        error: {
          code: 'fastpay_recovery_committee_unknown_epoch',
          message: `fastpay_recovery_committee_unknown_epoch: epoch ${requestedEpoch} not found`,
        },
      };
    }
    if (request.method === 'owned_recovery_capabilities') {
      return {
        ok: true,
        result: {
          schema: 'postfiat-fastpay-recovery-capabilities-v1',
          committee_epoch: 2,
          validator_count: 6,
          quorum: 5,
        },
      };
    }
    if (request.method === 'owned_apply_v3') {
      const cert = JSON.parse(request.params.cert_json);
      const epoch = cert.order.recovery.committee_epoch;
      const lockId = cert.order.recovery.lock_id;
      if (epoch === 1 && !epoch1Members.includes(validatorId)) {
        return {
          ok: true,
          result: {
            schema: 'postfiat-fastpay-held-effect-v1',
            validator_id: validatorId,
            lock_id: lockId,
            certificate_digest: 'digest',
            signed: false,
          },
        };
      }
      return {
        ok: true,
        result: {
          schema: 'postfiat-fastpay-apply-ack-v1',
          committee_epoch: epoch,
          validator_id: validatorId,
          lock_id: lockId,
          certificate_digest: 'digest',
          terminal_state_digest: 'terminal',
        },
      };
    }
    return { ok: false, error: { code: 'unknown_method', message: request.method } };
  });

  const loaded = loadFreshProxy({
    RPC_FLEET: stub.fleetEnv,
    ENABLE_UPSTREAM_KEEPALIVE: 'false',
    FASTPAY_CERTIFICATE_FINALITY_ENABLED: 'true',
    FASTPAY_CERTIFICATE_OUTBOX_PATH: outboxPath,
    FASTPAY_ROUTE_TIMEOUT_MS: '200',
    FASTPAY_ROUTE_RETRY_MS: '20',
  });
  try {
    const { broadcastFastpayMutation, resolveFastpayCommittee } = loaded.proxy;
    // Active committee is epoch 2 (quorum 5).
    const active = await resolveFastpayCommittee(stub.fleet);
    assert.strictEqual(active.committee_epoch, 2);
    assert.strictEqual(active.quorum, 5);

    // Epoch 1 certificate resolves epoch 1 (4 members, quorum 3) even though active epoch is 2.
    const epoch1Resp = await broadcastFastpayMutation({
      version: 'postfiat-local-rpc-v1',
      id: 'epoch-1-cert',
      method: 'owned_apply_v3',
      params: {
        cert_json: makeCertificate({
          lockId: 'lock-epoch-1',
          committeeEpoch: 1,
          voterIds: ['validator-0', 'validator-1', 'validator-2'],
        }),
      },
    });
    assert.strictEqual(epoch1Resp.ok, true);
    assert.strictEqual(epoch1Resp.result.committee_epoch, 1);
    assert.strictEqual(epoch1Resp.result.certificate_quorum, 3);
    assert.strictEqual(epoch1Resp.result.committee_validator_count, 4);
    assert.strictEqual(epoch1Resp.result.apply_acknowledgements.length, 3);

    // Unknown epoch fails closed without falling back to fleet or capabilities.
    await assert.rejects(
      () => resolveFastpayCommittee(stub.fleet, { epoch: 99 }),
      /FastPay committee epoch 99 is unknown/,
    );
    await assert.rejects(
      () => broadcastFastpayMutation({
        version: 'postfiat-local-rpc-v1',
        id: 'unknown-epoch-cert',
        method: 'owned_apply_v3',
        params: {
          cert_json: makeCertificate({
            lockId: 'lock-epoch-99',
            committeeEpoch: 99,
            voterIds: ['validator-0', 'validator-1', 'validator-2', 'validator-3', 'validator-4'],
          }),
        },
      }),
      /FastPay committee epoch 99 is unknown/,
    );
  } finally {
    loaded.restore();
    await stub.close();
    fs.rmSync(tempDir, { recursive: true, force: true });
  }
  console.log('PASS epoch rotation and unknown epoch fail-closed');
}

async function testCapabilitiesSecondaryFallback() {
  const fleetIds = Array.from({ length: 6 }, (_, i) => `validator-${i}`);
  let unsupportedCode = 'unknown_method';
  let capabilitiesSupported = true;
  const stub = await startStubFleet(fleetIds, (validatorId, request) => {
    if (request.method === 'fastpay_recovery_committee') {
      return { ok: false, error: { code: unsupportedCode, message: 'not supported' } };
    }
    if (request.method === 'owned_recovery_capabilities') {
      if (!capabilitiesSupported) {
        return { ok: false, error: { code: unsupportedCode, message: 'not supported' } };
      }
      return {
        ok: true,
        result: {
          schema: 'postfiat-fastpay-recovery-capabilities-v1',
          committee_epoch: 3,
          validator_count: 4,
          quorum: 3,
        },
      };
    }
    return { ok: false, error: { code: 'unknown_method', message: request.method } };
  });

  const loaded = loadFreshProxy({
    RPC_FLEET: stub.fleetEnv,
    ENABLE_UPSTREAM_KEEPALIVE: 'false',
  });
  try {
    const { resolveFastpayCommittee, clearFastpayCommitteeCache } = loaded.proxy;
    for (const code of ['unknown_method', 'rpc_method_not_allowed', 'method_not_served_by_profile']) {
      unsupportedCode = code;
      capabilitiesSupported = true;
      clearFastpayCommitteeCache();
      const resolved = await resolveFastpayCommittee(stub.fleet);
      assert.strictEqual(resolved.source, 'owned_recovery_capabilities', `expected capabilities fallback for ${code}`);
      assert.strictEqual(resolved.committee_epoch, 3);
      assert.strictEqual(resolved.validator_count, 4);
      assert.strictEqual(resolved.quorum, 3);
      assert.strictEqual(resolved.members, null);
    }

    // Legacy fleet fallback when rpc_method_not_allowed is returned by both endpoints.
    unsupportedCode = 'rpc_method_not_allowed';
    capabilitiesSupported = false;
    clearFastpayCommitteeCache();
    const legacyFallback = await resolveFastpayCommittee(stub.fleet);
    assert.strictEqual(legacyFallback.source, 'fleet_fallback');
    assert.strictEqual(legacyFallback.validator_count, 6);
    assert.strictEqual(legacyFallback.quorum, 5);
  } finally {
    loaded.restore();
    await stub.close();
  }
  console.log('PASS secondary owned_recovery_capabilities and rpc_method_not_allowed rolling-upgrade fallback');
}

async function testRogueCommitteeSpoofingRejected() {
  const fleetIds = Array.from({ length: 6 }, (_, i) => `validator-${i}`);
  let honestMode = 'unknown_epoch';
  const stub = await startStubFleet(fleetIds, (validatorId, request) => {
    if (request.method === 'fastpay_recovery_committee') {
      if (validatorId === 'validator-0') {
        // Rogue node spoofs a 1-member quorum=1 committee.
        const epoch = request.params?.epoch ?? 1;
        return { ok: true, result: committeeReport(epoch, ['validator-0'], true) };
      }
      if (honestMode === 'unknown_epoch') {
        return {
          ok: false,
          error: {
            code: 'fastpay_recovery_committee_unknown_epoch',
            message: 'fastpay_recovery_committee_unknown_epoch: unknown',
          },
        };
      }
      if (honestMode === 'unknown_method') {
        return { ok: false, error: { code: 'unknown_method', message: 'not supported' } };
      }
      // timeout mode: delay past timeoutMs
      return { ok: true, delayMs: 250, result: committeeReport(1, fleetIds, true) };
    }
    if (request.method === 'owned_recovery_capabilities') {
      if (validatorId === 'validator-0') {
        return {
          ok: true,
          result: {
            schema: 'postfiat-fastpay-recovery-capabilities-v1',
            committee_epoch: 1,
            validator_count: 1,
            quorum: 1,
          },
        };
      }
      return { ok: false, error: { code: 'unknown_method', message: 'not supported' } };
    }
    return { ok: false, error: { code: 'unknown_method', message: request.method } };
  });

  const loaded = loadFreshProxy({
    RPC_FLEET: stub.fleetEnv,
    ENABLE_UPSTREAM_KEEPALIVE: 'false',
    FASTPAY_COMMITTEE_CACHE_MS: '10000',
  });
  try {
    const { resolveFastpayCommittee } = loaded.proxy;
    // 1a. 1 rogue quorum=1 vs 5 honest unknown_epoch -> fails closed with unknown epoch, never caches rogue.
    honestMode = 'unknown_epoch';
    await assert.rejects(
      () => resolveFastpayCommittee(stub.fleet, { epoch: 99, timeoutMs: 80 }),
      /FastPay committee epoch 99 is unknown/,
    );
    // Repeat call must still reject (proving rogue committee was never cached).
    await assert.rejects(
      () => resolveFastpayCommittee(stub.fleet, { epoch: 99, timeoutMs: 80 }),
      /FastPay committee epoch 99 is unknown/,
    );

    // 1b. 1 rogue quorum=1 vs 5 honest timeouts -> fails closed, never accepts rogue or fleet fallback.
    honestMode = 'timeout';
    await assert.rejects(
      () => resolveFastpayCommittee(stub.fleet, { timeoutMs: 50 }),
      /without majority agreement/,
    );

    // 1c. 1 rogue quorum=1 vs 5 honest legacy unknown_method on both RPCs -> falls back to 6-node fleet (quorum 5), NOT rogue quorum 1.
    honestMode = 'unknown_method';
    const fallback = await resolveFastpayCommittee(stub.fleet, { timeoutMs: 80 });
    assert.strictEqual(fallback.source, 'fleet_fallback');
    assert.strictEqual(fallback.quorum, 5);
    assert.strictEqual(fallback.validator_count, 6);
  } finally {
    loaded.restore();
    await stub.close();
  }
  console.log('PASS rogue single-node committee spoofing rejected');
}

async function testRogueUnknownEpochCannotBlockHonestMajority() {
  const fleetIds = Array.from({ length: 6 }, (_, i) => `validator-${i}`);
  const honestCommittee = ['validator-0', 'validator-1', 'validator-2', 'validator-3'];
  let mode = 'direct_committee';
  const stub = await startStubFleet(fleetIds, (validatorId, request) => {
    if (request.method === 'fastpay_recovery_committee') {
      if (validatorId === 'validator-5') {
        return {
          ok: false,
          error: {
            code: 'fastpay_recovery_committee_unknown_epoch',
            message: 'fastpay_recovery_committee_unknown_epoch: rogue',
          },
        };
      }
      if (mode === 'direct_committee') {
        return { ok: true, result: committeeReport(2, honestCommittee, true) };
      }
      return { ok: false, error: { code: 'unknown_method', message: 'not supported' } };
    }
    if (request.method === 'owned_recovery_capabilities') {
      if (validatorId === 'validator-5') {
        return { ok: false, error: { code: 'owned_recovery_capabilities_failed', message: 'rogue' } };
      }
      return {
        ok: true,
        result: {
          schema: 'postfiat-fastpay-recovery-capabilities-v1',
          committee_epoch: 2,
          validator_count: 4,
          quorum: 3,
        },
      };
    }
    return { ok: false, error: { code: 'unknown_method', message: request.method } };
  });

  const loaded = loadFreshProxy({
    RPC_FLEET: stub.fleetEnv,
    ENABLE_UPSTREAM_KEEPALIVE: 'false',
  });
  try {
    const { resolveFastpayCommittee, clearFastpayCommitteeCache } = loaded.proxy;
    mode = 'direct_committee';
    const direct = await resolveFastpayCommittee(stub.fleet, { epoch: 2 });
    assert.strictEqual(direct.source, 'fastpay_recovery_committee');
    assert.strictEqual(direct.committee_epoch, 2);
    assert.strictEqual(direct.quorum, 3);

    clearFastpayCommitteeCache();
    mode = 'capabilities_fallback';
    const caps = await resolveFastpayCommittee(stub.fleet, { epoch: 2 });
    assert.strictEqual(caps.source, 'owned_recovery_capabilities');
    assert.strictEqual(caps.committee_epoch, 2);
    assert.strictEqual(caps.quorum, 3);
  } finally {
    loaded.restore();
    await stub.close();
  }
  console.log('PASS rogue unknown_epoch does not block honest majority');
}

async function testCapabilitiesEpochMismatchAndTransientFailuresFailClosed() {
  // 1. Capabilities epoch mismatch fails closed (no fleet fallback).
  const sixFleet = Array.from({ length: 6 }, (_, i) => `validator-${i}`);
  const mismatchStub = await startStubFleet(sixFleet, (_validatorId, request) => {
    if (request.method === 'fastpay_recovery_committee') {
      return { ok: false, error: { code: 'unknown_method', message: 'not supported' } };
    }
    if (request.method === 'owned_recovery_capabilities') {
      return {
        ok: true,
        result: {
          schema: 'postfiat-fastpay-recovery-capabilities-v1',
          committee_epoch: 2,
          validator_count: 4,
          quorum: 3,
        },
      };
    }
    return { ok: false, error: { code: 'unknown_method', message: request.method } };
  });
  const mismatchLoaded = loadFreshProxy({
    RPC_FLEET: mismatchStub.fleetEnv,
    ENABLE_UPSTREAM_KEEPALIVE: 'false',
  });
  try {
    await assert.rejects(
      () => mismatchLoaded.proxy.resolveFastpayCommittee(mismatchStub.fleet, { epoch: 99 }),
      /FastPay committee epoch 99 does not match active capabilities/,
    );
  } finally {
    mismatchLoaded.restore();
    await mismatchStub.close();
  }

  // 2. Transient timeouts and fastpay_recovery_committee_failed on a 4-node fleet fail closed (no fleet fallback).
  const fourFleet = ['validator-0', 'validator-1', 'validator-2', 'validator-3'];
  let failureMode = 'committee_failed';
  const transientStub = await startStubFleet(fourFleet, (_validatorId, request) => {
    if (request.method === 'fastpay_recovery_committee') {
      if (failureMode === 'committee_failed') {
        return {
          ok: false,
          error: { code: 'fastpay_recovery_committee_failed', message: 'transient storage lock' },
        };
      }
      return { ok: true, delayMs: 250, result: committeeReport(1, fourFleet, true) };
    }
    return { ok: false, error: { code: 'unknown_method', message: request.method } };
  });
  const transientLoaded = loadFreshProxy({
    RPC_FLEET: transientStub.fleetEnv,
    ENABLE_UPSTREAM_KEEPALIVE: 'false',
  });
  try {
    failureMode = 'committee_failed';
    await assert.rejects(
      () => transientLoaded.proxy.resolveFastpayCommittee(transientStub.fleet, { timeoutMs: 80 }),
      /without majority agreement/,
    );

    failureMode = 'timeout';
    await assert.rejects(
      () => transientLoaded.proxy.resolveFastpayCommittee(transientStub.fleet, { timeoutMs: 40 }),
      /without majority agreement/,
    );
  } finally {
    transientLoaded.restore();
    await transientStub.close();
  }
  console.log('PASS capabilities epoch mismatch and transient committee failures fail closed');
}

async function testCommitteeCacheClearPreventsInFlightPollution() {
  const fleetIds = Array.from({ length: 4 }, (_, i) => `validator-${i}`);
  let activeEpoch = 1;
  let queryDelayMs = 80;
  let rpcWave = 0;
  const stub = await startStubFleet(fleetIds, (_validatorId, request) => {
    if (request.method === 'fastpay_recovery_committee') {
      rpcWave += 1;
      const epochForReply = activeEpoch;
      return {
        ok: true,
        delayMs: queryDelayMs,
        result: committeeReport(epochForReply, fleetIds, true),
      };
    }
    return { ok: false, error: { code: 'unknown_method', message: request.method } };
  });

  const loaded = loadFreshProxy({
    RPC_FLEET: stub.fleetEnv,
    ENABLE_UPSTREAM_KEEPALIVE: 'false',
    FASTPAY_COMMITTEE_CACHE_MS: '60000',
  });
  try {
    const { resolveFastpayCommittee, clearFastpayCommitteeCache } = loaded.proxy;
    const inFlightOld = resolveFastpayCommittee(stub.fleet);
    await new Promise((resolve) => setTimeout(resolve, 20));
    activeEpoch = 2;
    queryDelayMs = 0;
    clearFastpayCommitteeCache();

    const oldResult = await inFlightOld;
    assert.strictEqual(oldResult.committee_epoch, 1);

    // Cache must NOT have been polluted by the pre-clear in-flight epoch-1 response.
    const freshResult = await resolveFastpayCommittee(stub.fleet);
    assert.strictEqual(freshResult.committee_epoch, 2);
    assert.ok(rpcWave >= fleetIds.length * 2, 'must have re-queried after clear');
  } finally {
    loaded.restore();
    await stub.close();
  }
  console.log('PASS clearFastpayCommitteeCache prevents stale in-flight cache pollution');
}

async function testStrictCommitteeEpochValidationAndActiveFlag() {
  const loaded = loadFreshProxy({
    RPC_FLEET: 'validator-0=127.0.0.1:27650',
    ENABLE_UPSTREAM_KEEPALIVE: 'false',
  });
  try {
    const {
      broadcastFastpayMutation,
      chooseOwnedVoteEndpoint,
      fastpayRequestCommitteeEpoch,
      parseFastpayCommitteeReport,
    } = loaded.proxy;

    for (const invalidEpoch of [0, -1, '99', 1.5, null]) {
      const orderJson = JSON.stringify({
        order: { recovery: { lock_id: 'lock', committee_epoch: invalidEpoch } },
      });
      const certJson = JSON.stringify({
        order: { recovery: { lock_id: 'lock', committee_epoch: invalidEpoch } },
        votes: [],
      });
      assert.throws(
        () => fastpayRequestCommitteeEpoch({ params: { order_json: orderJson } }),
        /committee_epoch must be a positive integer/,
        `invalid order committee_epoch ${JSON.stringify(invalidEpoch)} must throw`,
      );
      await assert.rejects(
        () => chooseOwnedVoteEndpoint({
          params: { validator_id: 'validator-0', order_json: orderJson },
        }, 'owned_sign_v3'),
        /committee_epoch must be a positive integer/,
      );
      await assert.rejects(
        () => broadcastFastpayMutation({
          version: 'postfiat-local-rpc-v1',
          id: `invalid-epoch-${String(invalidEpoch)}`,
          method: 'owned_apply_v3',
          params: { cert_json: certJson },
        }),
        /committee_epoch must be a positive integer/,
      );
    }

    // Absent committee_epoch (e.g. legacy v2) still returns null cleanly.
    assert.strictEqual(
      fastpayRequestCommitteeEpoch({ params: { cert_json: JSON.stringify({ order: { inputs: [] } }) } }),
      null,
    );

    // parseFastpayCommitteeReport requires strict boolean active === true when expectedEpoch == null.
    const validActive = committeeReport(1, ['validator-0', 'validator-1', 'validator-2', 'validator-3'], true);
    assert.ok(parseFastpayCommitteeReport(validActive, null));
    const omittedActive = { ...validActive };
    delete omittedActive.active;
    assert.strictEqual(parseFastpayCommitteeReport(omittedActive, null), null);
    assert.strictEqual(parseFastpayCommitteeReport({ ...validActive, active: false }, null), null);
    assert.strictEqual(parseFastpayCommitteeReport({ ...validActive, active: 'true' }, null), null);
    // Explicit expectedEpoch allows active: false (historical committee).
    assert.ok(parseFastpayCommitteeReport({ ...validActive, active: false }, 1));
  } finally {
    loaded.restore();
  }
  console.log('PASS strict committee_epoch validation and active === true enforcement');
}

async function main() {
  await testFirstVoteWithSilentValidators();
  await testFleetLargerThanCommittee();
  await testFleetSmallerAndShiftedFromCommittee();
  await testEpochRotationAndUnknownEpochFailClosed();
  await testCapabilitiesSecondaryFallback();
  await testRogueCommitteeSpoofingRejected();
  await testRogueUnknownEpochCannotBlockHonestMajority();
  await testCapabilitiesEpochMismatchAndTransientFailuresFailClosed();
  await testCommitteeCacheClearPreventsInFlightPollution();
  await testStrictCommitteeEpochValidationAndActiveFlag();
  console.log('fastpay committee quorum tests passed');
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
