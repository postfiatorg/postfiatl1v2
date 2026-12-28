import assert from 'node:assert/strict';
import test from 'node:test';

import {
  RpcClient,
  humanRpcErrorMessage,
  parseAccountResult,
  parseOwnedObjectsResult,
  parseRpcJson,
  pollOwnedObjectsTotal,
  stringifyRpcJson,
} from './rpc-client.js';
import {
  clearCustodyMaterialRegistry,
  registerCustodyMaterial,
} from './custody-boundary.js';

test('parseAccountResult accepts flat account responses', () => {
  const account = parseAccountResult({
    ok: true,
    result: {
      address: 'pf1234',
      balance: 123000000,
      sequence: 7,
    },
  });

  assert.equal(account.balance, 123000000);
  assert.equal(account.sequence, 7);
});

test('parseAccountResult accepts nested account responses', () => {
  const account = parseAccountResult({
    ok: true,
    result: {
      account: {
        address: 'pf1234',
        balance: 42,
        sequence: 2,
      },
    },
  });

  assert.equal(account.balance, 42);
  assert.equal(account.sequence, 2);
});

test('parseAccountResult preserves genuine zero balances', () => {
  const account = parseAccountResult({
    ok: true,
    result: {
      address: 'pfzero',
      balance: 0,
      sequence: 0,
    },
  });

  assert.equal(account.balance, 0);
  assert.equal(account.sequence, 0);
});

test('parseAccountResult rejects RPC errors instead of returning zero', () => {
  assert.throws(
    () => parseAccountResult({
      ok: false,
      result: null,
      error: { code: 'connection_error', message: 'connection closed' },
    }),
    /connection closed/,
  );
});

test('parseAccountResult rejects missing balance instead of returning zero', () => {
  assert.throws(
    () => parseAccountResult({
      ok: true,
      result: { address: 'pfmissing', sequence: 1 },
    }),
    /missing balance/,
  );
});

test('parseOwnedObjectsResult preserves total_value and objects', () => {
  const snapshot = parseOwnedObjectsResult({
    ok: true,
    result: {
      total_value: 50,
      objects: [{ id: 'a', value: 20 }, { id: 'b', value: 30 }],
    },
  });

  assert.equal(snapshot.totalValue, 50);
  assert.equal(snapshot.objects.length, 2);
});

test('parseOwnedObjectsResult computes total from objects when total_value is absent', () => {
  const snapshot = parseOwnedObjectsResult({
    ok: true,
    result: {
      objects: [{ id: 'a', value: 20 }, { id: 'b', value: 30 }],
    },
  });

  assert.equal(snapshot.totalValue, 50n);
});

test('humanRpcErrorMessage translates owned-object transport failures', () => {
  assert.equal(
    humanRpcErrorMessage(new Error('RPC send failed: owned_objects')),
    'FastPay object lookup is unavailable from this RPC endpoint. Check wallet network status and retry.',
  );
});

test('humanRpcErrorMessage translates finality submit failures', () => {
  assert.equal(
    humanRpcErrorMessage(new Error('wallet RPC connection dropped while sending mempool_submit_signed_payment_v2_finality')),
    'Finality submit is unavailable from this RPC endpoint. Use a finality-enabled wallet endpoint and retry.',
  );
});

test('RpcClient attaches the session-only proxy token to mutation requests', async () => {
  const previousWebSocket = globalThis.WebSocket;
  globalThis.WebSocket = { OPEN: 1, CLOSING: 2, CLOSED: 3 };
  try {
    const rpc = new RpcClient('ws://127.0.0.1:8080/rpc', 'session-token');
    rpc.connect = async () => {};
    rpc.ws = {
      readyState: 1,
      send(raw) {
        const request = JSON.parse(raw);
        assert.equal(request.proxy_auth_token, 'session-token');
        queueMicrotask(() => {
          rpc.pending.get(request.id).resolve({
            version: request.version,
            id: request.id,
            ok: true,
            result: {},
            error: null,
            events: [],
          });
        });
      },
    };
    const response = await rpc.call('owned_apply', { cert_json: '{}' });
    assert.equal(response.ok, true);
  } finally {
    globalThis.WebSocket = previousWebSocket;
  }
});

test('RpcClient does not close a healthy shared socket when one RPC times out', async () => {
  const previousWebSocket = globalThis.WebSocket;
  globalThis.WebSocket = { OPEN: 1, CLOSING: 2, CLOSED: 3 };
  try {
    const rpc = new RpcClient('ws://127.0.0.1:8080/rpc');
    let closes = 0;
    rpc.connect = async () => {};
    rpc.ws = {
      readyState: 1,
      send() {},
      close() { closes += 1; },
    };

    const response = await rpc.call('status', {}, 1);

    assert.equal(response.ok, false);
    assert.equal(response.error.code, 'rpc_timeout');
    assert.equal(closes, 0);
    assert.equal(rpc.ws.readyState, 1);
  } finally {
    globalThis.WebSocket = previousWebSocket;
  }
});

test('RpcClient rejects registered custody material before opening a socket', async () => {
  const seed = 'a7'.repeat(32);
  registerCustodyMaterial({ seed });
  try {
    const rpc = new RpcClient('ws://127.0.0.1:8080/rpc');
    let connected = false;
    rpc.connect = async () => { connected = true; };
    await assert.rejects(
      () => rpc.call('mempool_submit_signed_transfer', { metadata: seed }),
      /registered-secret-value/,
    );
    assert.equal(connected, false);
  } finally {
    clearCustodyMaterialRegistry();
  }
});

test('RpcClient exposes no unsigned account-to-owned mutation', () => {
  const client = new RpcClient('ws://127.0.0.1:18793');
  assert.equal(client.wrapOwned, undefined);
  assert.equal(client.unwrapOwned, undefined);
});

test('RpcClient discovers governed NAVCoin routes and reads exact route/NAV state', async () => {
  const rpc = new RpcClient('ws://127.0.0.1:8080/rpc');
  const calls = [];
  rpc.call = async (method, params, timeoutMs) => {
    calls.push({ method, params, timeoutMs });
    return { ok: true, result: {} };
  };

  await rpc.navcoinBridgeRoutes();
  await rpc.navcoinBridgeSupplyStatus('route-qnav');
  await rpc.vaultBridgeStatus('asset-a666');
  await rpc.navReserveProofStatus('asset-a666');
  await rpc.vaultBridgeRoute('asset-a666');

  assert.deepEqual(calls, [
    {
      method: 'navcoin_bridge_routes',
      params: {},
      timeoutMs: undefined,
    },
    {
      method: 'navcoin_bridge_supply_status',
      params: { route_id: 'route-qnav' },
      timeoutMs: undefined,
    },
    {
      method: 'vault_bridge_status',
      params: { asset_id: 'asset-a666' },
      timeoutMs: undefined,
    },
    {
      method: 'nav_reserve_proof_status',
      params: { asset_id: 'asset-a666' },
      timeoutMs: undefined,
    },
    {
      method: 'vault_bridge_route',
      params: { asset_id: 'asset-a666' },
      timeoutMs: 60000,
    },
  ]);
});

test('RpcClient binds private FIX discovery and exact atom quotes to public RPC methods', async () => {
  const rpc = new RpcClient('ws://127.0.0.1:8080/rpc');
  const calls = [];
  rpc.call = async (method, params) => {
    calls.push({ method, params });
    return { ok: true, result: {} };
  };

  await rpc.fxFixList({
    baseAssetId: 'aa'.repeat(48),
    quoteAssetId: 'bb'.repeat(48),
    activeOnly: true,
    limit: 5,
  });
  await rpc.fxFixInfo('cc'.repeat(48));
  await rpc.fxFixReservationInfo('dd'.repeat(48));
  await rpc.assetOrchardActionStatus(
    ['11'.repeat(32), '22'.repeat(32)],
    ['33'.repeat(32), '44'.repeat(32)],
  );
  await rpc.fxFixQuote('ee'.repeat(48), 20_000_000n);

  assert.deepEqual(calls, [
    {
      method: 'fx_fix_list',
      params: {
        base_asset_id: 'aa'.repeat(48),
        quote_asset_id: 'bb'.repeat(48),
        active_only: true,
        limit: 5,
      },
    },
    { method: 'fx_fix_info', params: { fix_packet_hash: 'cc'.repeat(48) } },
    { method: 'fx_fix_reservation_info', params: { reservation_id: 'dd'.repeat(48) } },
    {
      method: 'asset_orchard_action_status',
      params: {
        nullifier_1: '11'.repeat(32),
        nullifier_2: '22'.repeat(32),
        output_commitment_1: '33'.repeat(32),
        output_commitment_2: '44'.repeat(32),
      },
    },
    {
      method: 'fx_fix_quote',
      params: { fix_packet_hash: 'ee'.repeat(48), base_atoms: '20000000' },
    },
  ]);
});

test('RpcClient binds FastPay v3 mutations and recovery reads to exact RPC methods', async () => {
  const client = new RpcClient('ws://127.0.0.1:18793');
  const calls = [];
  client.call = async (method, params = {}, timeoutMs) => {
    calls.push({ method, params, timeoutMs });
    return { ok: true, result: {} };
  };
  await client.ownedRecoveryCapabilities();
  await client.ownedSignV3('signed-order', 'validator-2');
  await client.ownedApplyV3('certificate');
  await client.ownedUnwrapSignV3('signed-unwrap', 'validator-3');
  await client.ownedUnwrapApplyV3('unwrap-certificate');
  await client.ownedCertificate({ lock_id: 'a'.repeat(96) });
  await client.ownedRecoveryStatus('b'.repeat(96));
  assert.deepEqual(calls.map(call => call.method), [
    'owned_recovery_capabilities',
    'owned_sign_v3',
    'owned_apply_v3',
    'owned_unwrap_sign_v3',
    'owned_unwrap_apply_v3',
    'owned_certificate',
    'owned_recovery_status',
  ]);
  assert.deepEqual(calls[1].params, { order_json: 'signed-order', validator_id: 'validator-2' });
  assert.deepEqual(calls[2].params, { cert_json: 'certificate' });
  assert.deepEqual(calls[5].params, { lock_id: 'a'.repeat(96) });
});

test('serverCapabilities fails closed when the FastPay owned lane is not advertised', async () => {
  const rpc = new RpcClient('ws://127.0.0.1:8080/rpc');
  rpc.call = async method => method === 'server_info'
    ? { ok: true, result: { rpc: { read_only: false } } }
    : { ok: true, result: { block_height: 1 } };
  const disabled = await rpc.serverCapabilities();
  assert.equal(disabled.owned_lane_enabled, false);

  rpc.call = async method => method === 'server_info'
    ? {
        ok: true,
        result: {
          rpc: {
            read_only: false,
            owned_lane_enabled: true,
            owned_certificate_domain: {
              schema: 'postfiat-owned-certificate-domain-v2',
              chain_id: 'postfiat-test',
              genesis_hash: 'a'.repeat(96),
              protocol_version: 1,
              registry_id: 'b'.repeat(96),
            },
          },
        },
      }
    : { ok: true, result: { block_height: 1 } };
  const enabled = await rpc.serverCapabilities();
  assert.equal(enabled.owned_lane_enabled, true);
  assert.equal(enabled.owned_certificate_domain.chain_id, 'postfiat-test');
});

test('submitSignedAssetTransaction uses canonical RPC parameter name', async () => {
  const calls = [];
  const rpc = new RpcClient('ws://127.0.0.1:8080/rpc');
  rpc.call = async (method, params, timeoutMs) => {
    calls.push([method, params, timeoutMs]);
    return { ok: true, result: { tx_id: 'asset-tx' } };
  };

  const result = await rpc.submitSignedAssetTransaction('signed-asset-json');

  assert.equal(result.result.tx_id, 'asset-tx');
  assert.deepEqual(calls, [[
    'mempool_submit_signed_asset_transaction',
    { signed_asset_transaction_json: 'signed-asset-json' },
    30000,
  ]]);
});

test('submitSignedAssetTransactionFinality uses certified asset finality RPC method', async () => {
  const calls = [];
  const rpc = new RpcClient('ws://127.0.0.1:8080/rpc');
  rpc.call = async (method, params, timeoutMs) => {
    calls.push([method, params, timeoutMs]);
    return { ok: true, result: { tx_id: 'asset-tx', round_ok: true } };
  };

  const result = await rpc.submitSignedAssetTransactionFinality('signed-asset-json');

  assert.equal(result.result.tx_id, 'asset-tx');
  assert.deepEqual(calls, [[
    'mempool_submit_signed_asset_transaction_finality',
    { signed_asset_transaction_json: 'signed-asset-json' },
    30000,
  ]]);
});

test('submitSignedOfferTransaction uses the RPC parameter name the node reads', async () => {
  // The node reads the transaction from `signed_offer_transaction_json`
  // (crates/node/src/rpc_dispatch.rs, `mempool_submit_signed_offer_transaction`,
  // and the SDK's validator for that request). Until the third review of #523
  // this client sent `signed_offer_json`, which the node does not read, so
  // every offer submit from the wallet failed with
  // `missing --signed-offer-transaction-json`.
  const calls = [];
  const rpc = new RpcClient('ws://127.0.0.1:8080/rpc');
  rpc.call = async (method, params, timeoutMs) => {
    calls.push([method, params, timeoutMs]);
    return { ok: true, result: { tx_id: 'offer-tx' } };
  };

  const result = await rpc.submitSignedOfferTransaction('signed-offer-json');

  assert.equal(result.result.tx_id, 'offer-tx');
  assert.deepEqual(calls, [[
    'mempool_submit_signed_offer_transaction',
    { signed_offer_transaction_json: 'signed-offer-json' },
    30000,
  ]]);
  // The key the node does not read is not sent beside it.
  assert.equal('signed_offer_json' in calls[0][1], false);
});

test('submitSignedEscrowTransactionFinality uses certified escrow finality RPC method', async () => {
  const calls = [];
  const rpc = new RpcClient('ws://127.0.0.1:8080/rpc');
  rpc.call = async (method, params, timeoutMs) => {
    calls.push([method, params, timeoutMs]);
    return { ok: true, result: { tx_id: 'escrow-tx', round_ok: true } };
  };

  const result = await rpc.submitSignedEscrowTransactionFinality('signed-escrow-json');

  assert.equal(result.result.tx_id, 'escrow-tx');
  assert.deepEqual(calls, [[
    'mempool_submit_signed_escrow_transaction_finality',
    { signed_escrow_transaction_json: 'signed-escrow-json' },
    30000,
  ]]);
});

test('pollOwnedObjectsTotal polls until the requested total is visible', async () => {
  const totals = [100, 100, 150];
  const snapshots = [];
  const rpc = {
    async ownedObjects() {
      const total = totals.shift() ?? 150;
      return { ok: true, result: { total_value: total, objects: [] } };
    },
  };

  const result = await pollOwnedObjectsTotal(rpc, 'pubkey', {
    minTotal: 150,
    intervalMs: 1,
    timeoutMs: 100,
    onSnapshot: snapshot => snapshots.push(snapshot.totalValue),
  });

  assert.equal(result.ok, true);
  assert.deepEqual(snapshots, [100, 100, 150]);
});

test('pollOwnedObjectsTotal returns a timeout result when the total never catches up', async () => {
  const rpc = {
    async ownedObjects() {
      return { ok: true, result: { total_value: 100, objects: [] } };
    },
  };

  const result = await pollOwnedObjectsTotal(rpc, 'pubkey', {
    minTotal: 200,
    intervalMs: 1,
    timeoutMs: 5,
  });

  assert.equal(result.ok, false);
  assert.equal(result.snapshot.totalValue, 100);
});

test('parseRpcJson preserves > MAX_SAFE_INTEGER 100B PFT integers without rounding', () => {
  const raw = JSON.stringify({
    version: 'postfiat-local-rpc-v1',
    id: 'web-1',
    ok: true,
    result: {
      address: 'pf100b',
      safe: 9007199254740991,
      ratio: 1.5,
      note: 'quoted 99999999999999999 stays string',
    },
  }).replace('"safe":9007199254740991', '"safe":9007199254740991,"balance":99999999999999999,"supply":100000000000000000');

  const parsed = parseRpcJson(raw);
  assert.equal(parsed.result.safe, 9007199254740991);
  assert.equal(parsed.result.ratio, 1.5);
  assert.equal(parsed.result.balance, '99999999999999999');
  assert.equal(parsed.result.supply, '100000000000000000');
  assert.equal(parsed.result.note, 'quoted 99999999999999999 stays string');

  const account = parseAccountResult(parsed);
  assert.equal(account.balance, '99999999999999999');
  assert.equal(BigInt(account.balance), 99_999_999_999_999_999n);

  const encoded = stringifyRpcJson({
    method: 'transfer_fee_quote',
    params: { amount: 99_999_999_999_999_999n, sequence: 1 },
  });
  assert.equal(
    encoded,
    '{"method":"transfer_fee_quote","params":{"amount":99999999999999999,"sequence":1}}',
  );
  assert.equal(parseRpcJson(encoded).params.amount, '99999999999999999');
});

test('W3 transport retry drops the early flag and keeps the same certificate', async t => {
  const previousWebSocket = globalThis.WebSocket;
  globalThis.WebSocket = { OPEN: 1 };
  t.after(() => { globalThis.WebSocket = previousWebSocket; });
  const client = new RpcClient('ws://127.0.0.1:18793');
  const sent = [];
  client.connect = async () => {};
  client.ws = { readyState: 1, send: raw => {
    const { id, params } = JSON.parse(raw);
    sent.push(params);
    const request = client.pending.get(id);
    clearTimeout(request.timeout);
    client.pending.delete(id);
    if (sent.length === 1) request.reject(new Error('response lost'));
    else request.resolve({ ok: true });
  } };
  await client.ownedApplyV3('same bytes', true);
  assert.deepEqual(sent, [
    { cert_json: 'same bytes', return_on_durable_enqueue: true },
    { cert_json: 'same bytes' },
  ]);
});

test('FastPay requests all signed fence answers for exactly the saved lock', async () => {
  const rpc = new RpcClient('ws://127.0.0.1:18793');
  rpc.call = async (method, params) => ({ method, params });
  const lock_id = 'a'.repeat(96);
  assert.deepEqual(await rpc.ownedFenceStatus(lock_id), { method: 'owned_fence_status', params: { lock_id } });
});

test('an ambiguous vote transport failure cannot be hidden by a later pre-lock refusal', async t => {
  const previousWebSocket = globalThis.WebSocket;
  globalThis.WebSocket = { OPEN: 1 };
  t.after(() => { globalThis.WebSocket = previousWebSocket; });
  const client = new RpcClient('ws://127.0.0.1:18793');
  let count = 0;
  client.connect = async () => {};
  client.ws = { readyState: 1, send(raw) {
    const { id } = JSON.parse(raw);
    const request = client.pending.get(id);
    clearTimeout(request.timeout);
    client.pending.delete(id);
    if (++count === 1) request.reject(new Error('lost reply'));
    else request.resolve({ ok: false, error: { code: 'proxy_method_not_allowed' } });
  } };
  const response = await client.ownedSignV3('signed', 'v');
  assert.equal(response.error.code, 'rpc_timeout');
  assert.equal(count, 1);
});
