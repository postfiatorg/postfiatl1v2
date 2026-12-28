'use strict';
require('./isolated-test-home');

const assert = require('assert');
const crypto = require('crypto');
const net = require('net');
const WebSocket = require('ws');
const { startProxyFixture } = require('./proxy-test-fixture');

const TEST_API_TOKEN = 'test-fastpay-instant-push-token-32-bytes';
const ALLOWED_ORIGIN = 'http://127.0.0.1:5173';

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function openWs(url, origin = ALLOWED_ORIGIN) {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(url, { headers: { origin } });
    const messages = [];
    const waiters = [];

    ws.on('message', (data) => {
      const parsed = JSON.parse(data.toString('utf8'));
      messages.push(parsed);
      for (let i = waiters.length - 1; i >= 0; i -= 1) {
        const waiter = waiters[i];
        if (waiter.predicate(parsed)) {
          clearTimeout(waiter.timer);
          waiters.splice(i, 1);
          waiter.resolve(parsed);
        }
      }
    });

    const waitFor = (predicate, timeoutMs = 4000, label = 'message') => {
      const existingIdx = messages.findIndex(predicate);
      if (existingIdx >= 0) {
        return Promise.resolve(messages.splice(existingIdx, 1)[0]);
      }
      return new Promise((res, rej) => {
        const waiter = {
          predicate,
          resolve: (msg) => {
            const idx = messages.indexOf(msg);
            if (idx >= 0) messages.splice(idx, 1);
            res(msg);
          },
          timer: setTimeout(() => {
            const idx = waiters.indexOf(waiter);
            if (idx >= 0) waiters.splice(idx, 1);
            rej(new Error(`timed out waiting for ${label} after ${timeoutMs}ms`));
          }, timeoutMs),
        };
        waiters.push(waiter);
      });
    };

    const call = async (method, params = {}, id = `${method}-${Date.now()}-${Math.random().toString(16).slice(2, 8)}`) => {
      const responsePromise = waitFor((msg) => msg.id === id, 4000, `${method} response (${id})`);
      ws.send(JSON.stringify({
        version: 'postfiat-local-rpc-v1',
        id,
        method,
        proxy_auth_token: TEST_API_TOKEN,
        params,
      }));
      return responsePromise;
    };

    ws.once('open', () => resolve({ ws, call, waitFor, messages }));
    ws.once('error', reject);
  });
}

function closeWs(client) {
  if (!client?.ws) return Promise.resolve();
  if (client.ws.readyState === WebSocket.CLOSED) return Promise.resolve();
  return new Promise((resolve) => {
    client.ws.once('close', resolve);
    client.ws.close();
  });
}

function createStatefulValidatorFixture(options = {}) {
  const ownedBalances = new Map(Object.entries(options.initialOwned || {}));
  const accountBalances = new Map(Object.entries(options.initialAccounts || {}));
  const ownedPollCounts = new Map();
  const accountPollCounts = new Map();
  let fastpaySeq = 0;
  let blockHeight = 100;

  const rpcHandler = async (request) => {
    if (options.onRequest) {
      const maybeOverride = await options.onRequest(request);
      if (maybeOverride) return maybeOverride;
    }

    if (request.method === 'status') {
      return {
        ok: true,
        result: {
          block_height: blockHeight,
          block_tip_hash: `tip-${blockHeight}`,
          state_root: `root-${blockHeight}`,
          validator_id: 'validator-0',
          validator_count: 1,
          chain_id: 'postfiat-wan-devnet',
        },
      };
    }

    if (request.method === 'fastpay_recovery_committee') {
      return {
        ok: true,
        result: {
          schema: 'postfiat-fastpay-recovery-committee-v1',
          active: true,
          committee: {
            committee_epoch: 1,
            registry_root: 'root-epoch-1',
            quorum: 1,
            validators: [{ validator_id: 'validator-0' }],
          },
        },
      };
    }

    if (request.method === 'owned_objects') {
      const ownerKey = String(request.params?.owner_public_key_hex || '').trim().toLowerCase();
      ownedPollCounts.set(ownerKey, (ownedPollCounts.get(ownerKey) || 0) + 1);
      const balance = ownedBalances.get(ownerKey) || 0;
      const objects = balance > 0
        ? [{ id: `${ownerKey.slice(0, 16)}-${fastpaySeq}`, version: fastpaySeq + 1, value: balance, asset: 'PFT' }]
        : [];
      return {
        ok: true,
        result: {
          schema: 'postfiat-owned-objects-v1',
          objects,
          object_count: objects.length,
          total_value: balance,
          truncated: false,
          cursor: null,
          next_cursor: null,
          view_digest: `digest-${ownerKey}-${balance}-${fastpaySeq}`,
          height: blockHeight,
          state_root: `root-${blockHeight}`,
          node_id: 'node-0',
          inventory_revision: { finalized_height: blockHeight, fastpay_sequence: fastpaySeq },
        },
      };
    }

    if (request.method === 'account') {
      const addrKey = String(request.params?.address || '').trim().toLowerCase();
      accountPollCounts.set(addrKey, (accountPollCounts.get(addrKey) || 0) + 1);
      const balance = accountBalances.get(addrKey) || 0;
      return {
        ok: true,
        result: {
          address: request.params?.address,
          balance,
          sequence: fastpaySeq + 1,
        },
      };
    }

    if (request.method === 'owned_apply_v3' || request.method === 'owned_apply') {
      const cert = JSON.parse(request.params.cert_json);
      const senderKey = String(cert.owner_pubkey_hex || '').trim().toLowerCase();
      const outputs = Array.isArray(cert.order?.outputs) ? cert.order.outputs : [];
      let totalOut = 0;
      const nextByOwner = new Map();
      for (const out of outputs) {
        const key = String(out.owner_pubkey_hex || '').trim().toLowerCase();
        const val = Number(out.value || 0);
        totalOut += val;
        nextByOwner.set(key, (nextByOwner.get(key) || 0) + val);
      }
      // Replace sender's balance with any change output, and credit recipients.
      ownedBalances.set(senderKey, nextByOwner.get(senderKey) || 0);
      for (const [key, val] of nextByOwner.entries()) {
        if (key !== senderKey) {
          ownedBalances.set(key, (ownedBalances.get(key) || 0) + val);
        }
      }
      fastpaySeq += 1;
      return {
        ok: true,
        result: request.method === 'owned_apply_v3'
          ? {
            schema: 'postfiat-fastpay-apply-ack-v1',
            validator_id: request.params.validator_id || 'validator-0',
            lock_id: cert.order?.recovery?.lock_id || `lock-${fastpaySeq}`,
            certificate_digest: `cert-${fastpaySeq}`,
            terminal_state_digest: `term-${fastpaySeq}`,
            total_out: totalOut,
          }
          : {
            summary: `applied-${fastpaySeq}`,
            created_objects: [],
          },
      };
    }

    if (request.method === 'owned_unwrap_apply_v3' || request.method === 'owned_unwrap_apply') {
      const cert = JSON.parse(request.params.cert_json);
      const ownerKey = String(cert.owner_pubkey_hex || '').trim().toLowerCase();
      const toAddressKey = String(cert.order?.to_address || '').trim().toLowerCase();
      const amount = Number(cert.order?.amount || 0);
      ownedBalances.set(ownerKey, Math.max(0, (ownedBalances.get(ownerKey) || 0) - amount));
      accountBalances.set(toAddressKey, (accountBalances.get(toAddressKey) || 0) + amount);
      fastpaySeq += 1;
      return {
        ok: true,
        result: request.method === 'owned_unwrap_apply_v3'
          ? {
            schema: 'postfiat-fastpay-apply-ack-v1',
            validator_id: request.params.validator_id || 'validator-0',
            lock_id: cert.order?.recovery?.lock_id || `unwrap-lock-${fastpaySeq}`,
            certificate_digest: `unwrap-cert-${fastpaySeq}`,
            terminal_state_digest: `unwrap-term-${fastpaySeq}`,
          }
          : {
            summary: `unwrapped-${fastpaySeq}`,
            created_objects: [],
          },
      };
    }

    if (request.method === 'mempool_submit_fastlane_primary_finality') {
      const tx = JSON.parse(request.params.fastlane_primary_json);
      const deposit = tx?.operation?.signed?.deposit;
      if (deposit) {
        const srcKey = String(deposit.source_address || '').trim().toLowerCase();
        const dstKey = Array.isArray(deposit.destination_owner_pubkey)
          ? Buffer.from(deposit.destination_owner_pubkey).toString('hex')
          : String(deposit.destination_owner_pubkey || '').trim().toLowerCase();
        const amount = Number(deposit.amount_atoms || 0);
        accountBalances.set(srcKey, Math.max(0, (accountBalances.get(srcKey) || 0) - amount));
        ownedBalances.set(dstKey, (ownedBalances.get(dstKey) || 0) + amount);
        blockHeight += 1;
        fastpaySeq += 1;
      }
      return {
        ok: true,
        result: {
          tx_id: `fastlane-tx-${fastpaySeq}`,
          finalized: true,
        },
      };
    }

    return {
      ok: false,
      error: { code: 'unknown_method', message: `unexpected method ${request.method}` },
    };
  };

  return {
    rpcHandler,
    ownedBalances,
    accountBalances,
    ownedPollCounts,
    accountPollCounts,
  };
}

async function testOwnedApplyV3InstantPush() {
  const senderPk = 'aa'.repeat(32);
  const recipientPk = 'bb'.repeat(32);
  const bystanderPk = 'cc'.repeat(32);

  const validator = createStatefulValidatorFixture({
    initialOwned: {
      [senderPk]: 100,
      [recipientPk]: 0,
      [bystanderPk]: 50,
    },
  });

  const fixture = await startProxyFixture({
    rpcHandler: validator.rpcHandler,
    env: {
      WALLET_PROXY_API_TOKEN: TEST_API_TOKEN,
      ALLOWED_ORIGINS: ALLOWED_ORIGIN,
      FASTPAY_CERTIFICATE_FINALITY_ENABLED: 'true',
      WALLET_SUBSCRIPTION_INTERVAL_MS: '60000',
    },
  });

  const clients = [];
  try {
    const senderWs = await openWs(fixture.url);
    const recipientWs = await openWs(fixture.url);
    const bystanderWs = await openWs(fixture.url);
    clients.push(senderWs, recipientWs, bystanderWs);

    // Subscribe sender using uppercase hex to verify case-insensitive matching.
    const senderSub = await senderWs.call('wallet_subscribe', {
      owner_public_key_hex: senderPk.toUpperCase(),
      interval_ms: 60000,
    });
    assert.strictEqual(senderSub.ok, true);

    const recipientSub = await recipientWs.call('wallet_subscribe', {
      owner_public_key_hex: recipientPk,
      interval_ms: 60000,
    });
    assert.strictEqual(recipientSub.ok, true);

    const bystanderSub = await bystanderWs.call('wallet_subscribe', {
      owner_public_key_hex: bystanderPk,
      interval_ms: 60000,
    });
    assert.strictEqual(bystanderSub.ok, true);

    const senderInit = await senderWs.waitFor((m) => m.method === 'wallet_update' && m.params?.reason === 'initial', 3000, 'sender initial');
    const recipientInit = await recipientWs.waitFor((m) => m.method === 'wallet_update' && m.params?.reason === 'initial', 3000, 'recipient initial');
    const bystanderInit = await bystanderWs.waitFor((m) => m.method === 'wallet_update' && m.params?.reason === 'initial', 3000, 'bystander initial');
    assert.strictEqual(senderInit.params.snapshot.owned.total_value, 100);
    assert.strictEqual(recipientInit.params.snapshot.owned.total_value, 0);
    assert.strictEqual(bystanderInit.params.snapshot.owned.total_value, 50);

    const bystanderPollsBefore = validator.ownedPollCounts.get(bystanderPk) || 0;

    // Submit owned_apply_v3 transferring 25 PFT from sender to recipient (75 change).
    const cert = {
      order: {
        recovery: { lock_id: 'lock-transfer-1' },
        inputs: [{ id: 'input-1', version: 1 }],
        outputs: [
          { owner_pubkey_hex: recipientPk, value: 25, asset: 'PFT' },
          { owner_pubkey_hex: senderPk, value: 75, asset: 'PFT' },
        ],
        fee: 0,
        nonce: 1,
        memos: [],
      },
      owner_pubkey_hex: senderPk,
      owner_signature_hex: 'sig-owner',
      votes: [{ validator_id: 'validator-0', signature_hex: 'sig-v0' }],
    };

    const startedAt = Date.now();
    const senderPushPromise = senderWs.waitFor(
      (m) => m.method === 'wallet_update' && m.params?.reason === 'fastpay_apply',
      3000,
      'sender fastpay_apply push',
    );
    const recipientPushPromise = recipientWs.waitFor(
      (m) => m.method === 'wallet_update' && m.params?.reason === 'fastpay_apply',
      3000,
      'recipient fastpay_apply push',
    );

    const applyResp = await senderWs.call('owned_apply_v3', {
      cert_json: JSON.stringify(cert),
      // Extra ignored fields targeting bystander must NOT wake unrelated wallets.
      order_json: JSON.stringify({
        owner_pubkey_hex: bystanderPk,
        outputs: [{ owner_pubkey_hex: bystanderPk, value: 1 }],
      }),
    });
    assert.strictEqual(applyResp.ok, true, `owned_apply_v3 failed: ${JSON.stringify(applyResp)}`);

    const [senderPush, recipientPush] = await Promise.all([senderPushPromise, recipientPushPromise]);
    const elapsedMs = Date.now() - startedAt;

    assert.ok(elapsedMs < 3000, `expected instant push well below 60s timer, took ${elapsedMs}ms`);
    assert.strictEqual(senderPush.params.reason, 'fastpay_apply');
    assert.strictEqual(senderPush.params.snapshot.owned.total_value, 75);
    assert.strictEqual(recipientPush.params.reason, 'fastpay_apply');
    assert.strictEqual(recipientPush.params.snapshot.owned.total_value, 25);

    // Bystander must not be polled or notified.
    await sleep(100);
    assert.strictEqual(
      validator.ownedPollCounts.get(bystanderPk) || 0,
      bystanderPollsBefore,
      'unrelated subscriber must not receive extra polls on owned_apply_v3',
    );
    assert.strictEqual(
      bystanderWs.messages.filter((m) => m.method === 'wallet_update').length,
      0,
      'unrelated subscriber must not receive wallet_update notifications',
    );

    // Unsubscribe sender and close recipient, then apply another transfer: zero pushes/polls for gone clients.
    const unsubResp = await senderWs.call('wallet_unsubscribe', {
      subscription_id: senderSub.result.subscription_id,
    });
    assert.strictEqual(unsubResp.ok, true);
    assert.strictEqual(unsubResp.result.unsubscribed, true);
    await closeWs(recipientWs);
    await sleep(50);

    const senderPollsAfterUnsub = validator.ownedPollCounts.get(senderPk) || 0;
    const recipientPollsAfterClose = validator.ownedPollCounts.get(recipientPk) || 0;

    const cert2 = {
      order: {
        recovery: { lock_id: 'lock-transfer-2' },
        inputs: [{ id: 'input-2', version: 2 }],
        outputs: [
          { owner_pubkey_hex: recipientPk, value: 10, asset: 'PFT' },
          { owner_pubkey_hex: senderPk, value: 65, asset: 'PFT' },
        ],
        fee: 0,
        nonce: 2,
        memos: [],
      },
      owner_pubkey_hex: senderPk,
      owner_signature_hex: 'sig-owner-2',
      votes: [{ validator_id: 'validator-0', signature_hex: 'sig-v0-2' }],
    };
    const applyResp2 = await senderWs.call('owned_apply_v3', { cert_json: JSON.stringify(cert2) });
    assert.strictEqual(applyResp2.ok, true);
    await sleep(100);

    assert.strictEqual(
      validator.ownedPollCounts.get(senderPk) || 0,
      senderPollsAfterUnsub,
      'unsubscribed client must not be polled after wallet_unsubscribe',
    );
    assert.strictEqual(
      validator.ownedPollCounts.get(recipientPk) || 0,
      recipientPollsAfterClose,
      'closed client must not be polled after ws close',
    );

    console.log(`PASS owned_apply_v3 instant push delivered to sender+recipient in ${elapsedMs}ms and cleaned up on unsubscribe/close`);
  } finally {
    await Promise.all(clients.map(closeWs));
    await fixture.close();
  }
}

async function testInFlightPollCoalescing() {
  const senderPk = '11'.repeat(32);
  const recipientPk = '22'.repeat(32);

  let releaseInFlightPoll;
  let initialPollStartedResolve;
  const initialPollStarted = new Promise((resolve) => { initialPollStartedResolve = resolve; });
  const initialPollGate = new Promise((resolve) => { releaseInFlightPoll = resolve; });
  let recipientPollCount = 0;

  const validator = createStatefulValidatorFixture({
    initialOwned: {
      [senderPk]: 100,
      [recipientPk]: 0,
    },
    onRequest: async (request) => {
      if (
        request.method === 'owned_objects'
        && String(request.params?.owner_public_key_hex || '').toLowerCase() === recipientPk
      ) {
        recipientPollCount += 1;
        if (recipientPollCount === 1) {
          // Capture pre-apply balance (0) before blocking on gate.
          const staleResult = {
            ok: true,
            result: {
              schema: 'postfiat-owned-objects-v1',
              objects: [],
              object_count: 0,
              total_value: 0,
              truncated: false,
              cursor: null,
              next_cursor: null,
              view_digest: `digest-${recipientPk}-0-0`,
              height: 100,
              state_root: 'root-100',
              node_id: 'node-0',
              inventory_revision: { finalized_height: 100, fastpay_sequence: 0 },
            },
          };
          initialPollStartedResolve();
          await initialPollGate;
          return staleResult;
        }
      }
      return null;
    },
  });

  const fixture = await startProxyFixture({
    rpcHandler: validator.rpcHandler,
    env: {
      WALLET_PROXY_API_TOKEN: TEST_API_TOKEN,
      ALLOWED_ORIGINS: ALLOWED_ORIGIN,
      FASTPAY_CERTIFICATE_FINALITY_ENABLED: 'true',
      WALLET_SUBSCRIPTION_INTERVAL_MS: '60000',
    },
  });

  const clients = [];
  try {
    const recipientWs = await openWs(fixture.url);
    const senderWs = await openWs(fixture.url);
    clients.push(recipientWs, senderWs);

    const sub = await recipientWs.call('wallet_subscribe', {
      owner_public_key_hex: recipientPk,
      interval_ms: 60000,
    });
    assert.strictEqual(sub.ok, true);

    // Wait until recipient's initial poll is actively in flight (subscription.polling === true).
    await initialPollStarted;

    // While the initial poll is blocked in flight, complete owned_apply_v3!
    const cert = {
      order: {
        recovery: { lock_id: 'lock-coalesce-1' },
        inputs: [{ id: 'input-c1', version: 1 }],
        outputs: [
          { owner_pubkey_hex: recipientPk, value: 40, asset: 'PFT' },
          { owner_pubkey_hex: senderPk, value: 60, asset: 'PFT' },
        ],
        fee: 0,
        nonce: 1,
        memos: [],
      },
      owner_pubkey_hex: senderPk,
      owner_signature_hex: 'sig-coalesce',
      votes: [{ validator_id: 'validator-0', signature_hex: 'sig-v0' }],
    };

    const applyResp = await senderWs.call('owned_apply_v3', { cert_json: JSON.stringify(cert) });
    assert.strictEqual(applyResp.ok, true);

    // Now release the blocked initial poll so it returns the stale pre-apply snapshot.
    const initialPushPromise = recipientWs.waitFor(
      (m) => m.method === 'wallet_update' && m.params?.reason === 'initial',
      3000,
      'coalesced initial push',
    );
    const fastpayPushPromise = recipientWs.waitFor(
      (m) => m.method === 'wallet_update' && m.params?.reason === 'fastpay_apply',
      3000,
      'coalesced fastpay_apply push',
    );
    releaseInFlightPoll();

    const [initialPush, fastpayPush] = await Promise.all([initialPushPromise, fastpayPushPromise]);
    assert.strictEqual(initialPush.params.snapshot.owned.total_value, 0);
    assert.strictEqual(fastpayPush.params.snapshot.owned.total_value, 40);
    assert.strictEqual(recipientPollCount, 2, 'must run exactly one immediate re-poll after in-flight poll finishes');

    console.log('PASS in-flight poll coalescing preserves fastpay_apply update without losing notification');
  } finally {
    await Promise.all(clients.map(closeWs));
    await fixture.close();
  }
}

async function testOwnedUnwrapAndFastlanePrimaryPush() {
  const ownerPk = '33'.repeat(32);
  const destAddress = `pf${'a'.repeat(40)}`;
  const depositOwnerBytes = Array.from(Buffer.from('44'.repeat(32), 'hex'));
  const depositOwnerHex = '44'.repeat(32);
  const depositSrcAddress = `pf${'b'.repeat(40)}`;

  const validator = createStatefulValidatorFixture({
    initialOwned: {
      [ownerPk]: 200,
      [depositOwnerHex]: 0,
    },
    initialAccounts: {
      [destAddress]: 10,
      [depositSrcAddress]: 500,
    },
  });

  const fixture = await startProxyFixture({
    rpcHandler: validator.rpcHandler,
    env: {
      WALLET_PROXY_API_TOKEN: TEST_API_TOKEN,
      ALLOWED_ORIGINS: ALLOWED_ORIGIN,
      FASTPAY_CERTIFICATE_FINALITY_ENABLED: 'true',
      WALLET_SUBSCRIPTION_INTERVAL_MS: '60000',
    },
  });

  const clients = [];
  try {
    const ownerWs = await openWs(fixture.url);
    const destWs = await openWs(fixture.url);
    const combinedWs = await openWs(fixture.url);
    const depositSrcWs = await openWs(fixture.url);
    const depositDstWs = await openWs(fixture.url);
    clients.push(ownerWs, destWs, combinedWs, depositSrcWs, depositDstWs);

    assert.strictEqual((await ownerWs.call('wallet_subscribe', {
      owner_public_key_hex: ownerPk,
      interval_ms: 60000,
    })).ok, true);
    assert.strictEqual((await destWs.call('wallet_subscribe', {
      address: destAddress.toUpperCase(),
      interval_ms: 60000,
    })).ok, true);
    assert.strictEqual((await combinedWs.call('wallet_subscribe', {
      owner_public_key_hex: ownerPk,
      address: destAddress,
      interval_ms: 60000,
    })).ok, true);
    assert.strictEqual((await depositSrcWs.call('wallet_subscribe', {
      address: depositSrcAddress,
      interval_ms: 60000,
    })).ok, true);
    assert.strictEqual((await depositDstWs.call('wallet_subscribe', {
      owner_public_key_hex: depositOwnerHex,
      interval_ms: 60000,
    })).ok, true);

    await Promise.all([
      ownerWs.waitFor((m) => m.method === 'wallet_update' && m.params?.reason === 'initial'),
      destWs.waitFor((m) => m.method === 'wallet_update' && m.params?.reason === 'initial'),
      combinedWs.waitFor((m) => m.method === 'wallet_update' && m.params?.reason === 'initial'),
      depositSrcWs.waitFor((m) => m.method === 'wallet_update' && m.params?.reason === 'initial'),
      depositDstWs.waitFor((m) => m.method === 'wallet_update' && m.params?.reason === 'initial'),
    ]);

    // 1. owned_unwrap_apply_v3 notifies both owner_public_key_hex AND to_address (and deduplicates combined sub).
    const ownerPollsBeforeUnwrap = validator.ownedPollCounts.get(ownerPk) || 0;
    const destPollsBeforeUnwrap = validator.accountPollCounts.get(destAddress) || 0;

    const unwrapCert = {
      order: {
        recovery: { lock_id: 'lock-unwrap-1' },
        inputs: [{ id: 'unwrap-in-1', version: 1 }],
        amount: 75,
        asset: 'PFT',
        to_address: destAddress,
        fee: 0,
        nonce: 1,
      },
      owner_pubkey_hex: ownerPk,
      owner_signature_hex: 'sig-unwrap',
      votes: [{ validator_id: 'validator-0', signature_hex: 'sig-v0' }],
    };

    const ownerPushP = ownerWs.waitFor((m) => m.method === 'wallet_update' && m.params?.reason === 'fastpay_apply');
    const destPushP = destWs.waitFor((m) => m.method === 'wallet_update' && m.params?.reason === 'fastpay_apply');
    const combinedPushP = combinedWs.waitFor((m) => m.method === 'wallet_update' && m.params?.reason === 'fastpay_apply');

    const unwrapResp = await ownerWs.call('owned_unwrap_apply_v3', { cert_json: JSON.stringify(unwrapCert) });
    assert.strictEqual(unwrapResp.ok, true);

    const [ownerPush, destPush, combinedPush] = await Promise.all([ownerPushP, destPushP, combinedPushP]);
    assert.strictEqual(ownerPush.params.snapshot.owned.total_value, 125);
    assert.strictEqual(destPush.params.snapshot.account.balance, 85);
    assert.strictEqual(combinedPush.params.snapshot.owned.total_value, 125);
    assert.strictEqual(combinedPush.params.snapshot.account.balance, 85);

    // Ensure combined subscription was only pushed once and only issued 1 read per unique snapshot shape
    // (ownerWs + combinedWs = 2 owned_objects reads total; destWs + combinedWs = 2 account reads total).
    await sleep(100);
    assert.strictEqual(
      combinedWs.messages.filter((m) => m.method === 'wallet_update').length,
      0,
      'combined owner+address subscription must receive exactly one deduplicated push',
    );
    assert.strictEqual(
      (validator.ownedPollCounts.get(ownerPk) || 0) - ownerPollsBeforeUnwrap,
      2,
      'combined owner+address subscription must trigger exactly one owned_objects read, not two',
    );
    assert.strictEqual(
      (validator.accountPollCounts.get(destAddress) || 0) - destPollsBeforeUnwrap,
      2,
      'combined owner+address subscription must trigger exactly one account read, not two',
    );

    // 2. mempool_submit_fastlane_primary_finality notifies both source_address and destination_owner_pubkey.
    const depositSrcPushP = depositSrcWs.waitFor((m) => m.method === 'wallet_update' && m.params?.reason === 'fastpay_apply');
    const depositDstPushP = depositDstWs.waitFor((m) => m.method === 'wallet_update' && m.params?.reason === 'fastpay_apply');

    const fastlaneTx = {
      operation: {
        kind: 'owned_deposit',
        signed: {
          deposit: {
            source_address: depositSrcAddress,
            destination_owner_pubkey: depositOwnerBytes,
            asset: 'PFT',
            amount_atoms: 120,
          },
          algorithm_id: 'ml-dsa-65',
          signature: [1, 2, 3],
        },
      },
    };
    const depositResp = await depositSrcWs.call('mempool_submit_fastlane_primary_finality', {
      fastlane_primary_json: JSON.stringify(fastlaneTx),
    });
    assert.strictEqual(depositResp.ok, true);

    const [depositSrcPush, depositDstPush] = await Promise.all([depositSrcPushP, depositDstPushP]);
    assert.strictEqual(depositSrcPush.params.snapshot.account.balance, 380);
    assert.strictEqual(depositDstPush.params.snapshot.owned.total_value, 120);

    console.log('PASS owned_unwrap_apply_v3 and mempool_submit_fastlane_primary_finality instant push verified');
  } finally {
    await Promise.all(clients.map(closeWs));
    await fixture.close();
  }
}

async function testFallbackBroadcastPathInstantPush() {
  const senderPk = '55'.repeat(32);
  const recipientPk = '66'.repeat(32);
  const unwrapDest = `pf${'c'.repeat(40)}`;

  const validator = createStatefulValidatorFixture({
    initialOwned: {
      [senderPk]: 90,
      [recipientPk]: 10,
    },
    initialAccounts: {
      [unwrapDest]: 5,
    },
  });

  const fixture = await startProxyFixture({
    rpcHandler: validator.rpcHandler,
    env: {
      WALLET_PROXY_API_TOKEN: TEST_API_TOKEN,
      ALLOWED_ORIGINS: ALLOWED_ORIGIN,
      FASTPAY_CERTIFICATE_FINALITY_ENABLED: 'false',
      WALLET_SUBSCRIPTION_INTERVAL_MS: '60000',
    },
  });

  const clients = [];
  try {
    const recipientWs = await openWs(fixture.url);
    const unwrapDestWs = await openWs(fixture.url);
    clients.push(recipientWs, unwrapDestWs);

    assert.strictEqual((await recipientWs.call('wallet_subscribe', {
      owner_public_key_hex: recipientPk,
      interval_ms: 60000,
    })).ok, true);
    assert.strictEqual((await unwrapDestWs.call('wallet_subscribe', {
      address: unwrapDest,
      interval_ms: 60000,
    })).ok, true);
    await Promise.all([
      recipientWs.waitFor((m) => m.method === 'wallet_update' && m.params?.reason === 'initial'),
      unwrapDestWs.waitFor((m) => m.method === 'wallet_update' && m.params?.reason === 'initial'),
    ]);

    const pushPromise = recipientWs.waitFor((m) => m.method === 'wallet_update' && m.params?.reason === 'fastpay_apply');
    const cert = {
      order: {
        inputs: [{ id: 'legacy-in', version: 1 }],
        outputs: [
          { owner_pubkey_hex: recipientPk, value: 30, asset: 'PFT' },
          { owner_pubkey_hex: senderPk, value: 60, asset: 'PFT' },
        ],
        fee: 0,
        nonce: 1,
      },
      owner_pubkey_hex: senderPk,
      owner_signature_hex: 'sig-legacy',
      votes: [{ validator_id: 'validator-0', signature_hex: 'sig-v0' }],
    };

    const resp = await recipientWs.call('owned_apply', { cert_json: JSON.stringify(cert) });
    assert.strictEqual(resp.ok, true);

    const push = await pushPromise;
    assert.strictEqual(push.params.snapshot.owned.total_value, 40);

    // Also verify legacy owned_unwrap_apply notifies both owner and destination address.
    const unwrapOwnerPushP = recipientWs.waitFor((m) => m.method === 'wallet_update' && m.params?.reason === 'fastpay_apply');
    const unwrapAddrPushP = unwrapDestWs.waitFor((m) => m.method === 'wallet_update' && m.params?.reason === 'fastpay_apply');
    const unwrapCert = {
      order: {
        inputs: [{ id: 'legacy-unwrap-in', version: 1 }],
        amount: 15,
        asset: 'PFT',
        to_address: unwrapDest,
        fee: 0,
        nonce: 2,
      },
      owner_pubkey_hex: recipientPk,
      owner_signature_hex: 'sig-legacy-unwrap',
      votes: [{ validator_id: 'validator-0', signature_hex: 'sig-v0' }],
    };
    const unwrapResp = await recipientWs.call('owned_unwrap_apply', { cert_json: JSON.stringify(unwrapCert) });
    assert.strictEqual(unwrapResp.ok, true);

    const [unwrapOwnerPush, unwrapAddrPush] = await Promise.all([unwrapOwnerPushP, unwrapAddrPushP]);
    assert.strictEqual(unwrapOwnerPush.params.snapshot.owned.total_value, 25);
    assert.strictEqual(unwrapAddrPush.params.snapshot.account.balance, 20);

    console.log('PASS legacy owned_apply and owned_unwrap_apply fallback broadcast paths trigger instant push');
  } finally {
    await Promise.all(clients.map(closeWs));
    await fixture.close();
  }
}

async function testSingleFlightCoalescingAcrossIdenticalSubscribers() {
  const senderPk = '77'.repeat(32);
  const recipientPk = '88'.repeat(32);

  const validator = createStatefulValidatorFixture({
    initialOwned: {
      [senderPk]: 100,
      [recipientPk]: 0,
    },
  });

  const fixture = await startProxyFixture({
    rpcHandler: validator.rpcHandler,
    env: {
      WALLET_PROXY_API_TOKEN: TEST_API_TOKEN,
      ALLOWED_ORIGINS: ALLOWED_ORIGIN,
      FASTPAY_CERTIFICATE_FINALITY_ENABLED: 'true',
      WALLET_SUBSCRIPTION_INTERVAL_MS: '60000',
    },
  });

  const clients = [];
  try {
    const subscribers = [];
    for (let i = 0; i < 4; i += 1) {
      const client = await openWs(fixture.url);
      clients.push(client);
      subscribers.push(client);
      assert.strictEqual((await client.call('wallet_subscribe', {
        owner_public_key_hex: recipientPk,
        interval_ms: 60000,
      })).ok, true);
      await client.waitFor((m) => m.method === 'wallet_update' && m.params?.reason === 'initial');
    }

    const pollsBeforeApply = validator.ownedPollCounts.get(recipientPk) || 0;
    const pushPromises = subscribers.map((client, idx) => client.waitFor(
      (m) => m.method === 'wallet_update' && m.params?.reason === 'fastpay_apply',
      3000,
      `subscriber ${idx} fastpay_apply push`,
    ));

    const cert = {
      order: {
        recovery: { lock_id: 'lock-singleflight-1' },
        inputs: [{ id: 'sf-in-1', version: 1 }],
        outputs: [
          { owner_pubkey_hex: recipientPk, value: 35, asset: 'PFT' },
          { owner_pubkey_hex: senderPk, value: 65, asset: 'PFT' },
        ],
        fee: 0,
        nonce: 1,
        memos: [],
      },
      owner_pubkey_hex: senderPk,
      owner_signature_hex: 'sig-sf',
      votes: [{ validator_id: 'validator-0', signature_hex: 'sig-v0' }],
    };
    const applyResp = await subscribers[0].call('owned_apply_v3', { cert_json: JSON.stringify(cert) });
    assert.strictEqual(applyResp.ok, true);

    const pushes = await Promise.all(pushPromises);
    for (const push of pushes) {
      assert.strictEqual(push.params.snapshot.owned.total_value, 35);
    }
    const pollsAfterApply = validator.ownedPollCounts.get(recipientPk) || 0;
    assert.strictEqual(
      pollsAfterApply - pollsBeforeApply,
      1,
      `4 identical subscribers must share 1 single-flight owned_objects fetch (got ${pollsAfterApply - pollsBeforeApply})`,
    );
    console.log('PASS 4 identical subscribers share a single coalesced upstream read on owned_apply_v3');
  } finally {
    await Promise.all(clients.map(closeWs));
    await fixture.close();
  }
}

async function testRegistryZeroLeakUnit() {
  let seq = 0;
  const server = net.createServer((socket) => {
    let buffer = '';
    socket.on('data', (chunk) => {
      buffer += chunk.toString('utf8');
      let nl;
      while ((nl = buffer.indexOf('\n')) >= 0) {
        const req = JSON.parse(buffer.slice(0, nl));
        buffer = buffer.slice(nl + 1);
        const result = req.method === 'owned_objects'
          ? { objects: [], total_value: seq, truncated: false, view_digest: `v-${seq}` }
          : { address: req.params?.address, balance: seq };
        socket.write(`${JSON.stringify({ id: req.id, ok: true, result })}\n`);
      }
    });
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));

  try {
    const routing = require('./rpc-routing').create({
      crypto,
      net,
      RPC_FLEET: [{ validatorId: 'v0', host: '127.0.0.1', port: server.address().port }],
      FASTPAY_OWNED_OBJECT_LOOKUP_LIMIT: 2048,
      WALLET_SUBSCRIPTION_INTERVAL_MS: 60000,
      WALLET_SUBSCRIPTION_MIN_INTERVAL_MS: 750,
      WALLET_SUBSCRIPTION_READ_TIMEOUT_MS: 2000,
      TCP_TIMEOUT_MS: 2000,
      ENABLE_UPSTREAM_KEEPALIVE: false,
    });

    assert.deepStrictEqual(routing.getActiveWalletSubscriptionRegistryStats(), {
      total: 0,
      ownerKeyCount: 0,
      addressKeyCount: 0,
    });

    const sent = [];
    const mockWs = {
      readyState: 1,
      bufferedAmount: 0,
      send: (payload) => sent.push(JSON.parse(payload)),
    };
    const perWsMap = new Map();

    const sub1 = routing.startWalletSubscription(mockWs, {
      params: { owner_public_key_hex: 'AB'.repeat(32), address: `PF${'9'.repeat(40)}`, interval_ms: 60000 },
    }, perWsMap);
    const sub2 = routing.startWalletSubscription(mockWs, {
      params: { owner_public_key_hex: 'ab'.repeat(32), interval_ms: 60000 },
    }, perWsMap);

    assert.deepStrictEqual(routing.getActiveWalletSubscriptionRegistryStats(), {
      total: 2,
      ownerKeyCount: 1,
      addressKeyCount: 1,
    });

    // Wait for initial polls to settle.
    await sleep(60);
    const sentBeforeBackpressure = sent.length;
    assert.ok(sentBeforeBackpressure >= 2);

    // Backpressured slow socket must skip pushing without advancing lastDigest; once drained, push delivers.
    seq = 50;
    mockWs.bufferedAmount = 2 * 1024 * 1024;
    const triggeredWhileBackpressured = routing.notifyWalletSubscribersForOwnedApply({
      method: 'owned_apply_v3',
      request: {
        params: {
          cert_json: JSON.stringify({
            owner_pubkey_hex: 'ab'.repeat(32),
            order: { outputs: [{ owner_pubkey_hex: 'ab'.repeat(32), value: 50 }] },
          }),
        },
      },
    });
    assert.strictEqual(triggeredWhileBackpressured, 0, 'backpressured socket must not trigger immediate polls');
    await sleep(40);
    assert.strictEqual(sent.length, sentBeforeBackpressure, 'backpressured socket must not queue snapshots');

    mockWs.bufferedAmount = 0;
    const triggeredAfterDrain = routing.notifyWalletSubscribersForOwnedApply({
      method: 'owned_apply_v3',
      request: {
        params: {
          cert_json: JSON.stringify({
            owner_pubkey_hex: 'ab'.repeat(32),
            order: { outputs: [{ owner_pubkey_hex: 'ab'.repeat(32), value: 50 }] },
          }),
        },
      },
    });
    assert.strictEqual(triggeredAfterDrain, 2);
    await sleep(60);
    assert.strictEqual(sent.length, sentBeforeBackpressure + 2, 'drained socket must receive deferred snapshot updates');

    const sentBeforeStop = sent.length;

    // Stop sub1: owner bucket still has sub2, address bucket is deleted cleanly.
    routing.stopWalletSubscription(sub1);
    assert.deepStrictEqual(routing.getActiveWalletSubscriptionRegistryStats(), {
      total: 1,
      ownerKeyCount: 1,
      addressKeyCount: 0,
    });

    // Stop sub2 (and verify idempotent second stop).
    routing.stopWalletSubscription(sub2);
    routing.stopWalletSubscription(sub2);
    assert.deepStrictEqual(routing.getActiveWalletSubscriptionRegistryStats(), {
      total: 0,
      ownerKeyCount: 0,
      addressKeyCount: 0,
    });

    // Triggering after all subscriptions stopped must return 0 and send nothing.
    seq = 99;
    const triggered = routing.notifyWalletSubscribersForOwnedApply({
      method: 'owned_apply_v3',
      request: {
        params: {
          certificate_json: JSON.stringify({
            owner_pubkey_hex: 'ab'.repeat(32),
            order: { outputs: [{ owner_pubkey_hex: 'ab'.repeat(32), value: 1 }], to_address: `pf${'9'.repeat(40)}` },
          }),
        },
      },
    });
    assert.strictEqual(triggered, 0);
    await sleep(60);
    assert.strictEqual(sent.length, sentBeforeStop, 'no notification may be sent after stopWalletSubscription');

    console.log('PASS active subscription registry tracks and cleans up keys with zero leaks');
  } finally {
    server.close();
  }
}

async function testSafeWsSendBackpressureAndFrameSizing() {
  const { safeWsSend } = require('./server');
  const rpcRoutingModule = require('./rpc-routing');

  // 1. safeWsSend enforces bufferedAmount + frameBytes backpressure and closes slow sockets with 1008.
  const sentFrames = [];
  const closeCalls = [];
  const slowWs = {
    readyState: WebSocket.OPEN,
    bufferedAmount: 0,
    send: (frame) => sentFrames.push(frame),
    close: (code, reason) => closeCalls.push({ code, reason }),
    terminate: () => closeCalls.push({ terminated: true }),
  };
  assert.strictEqual(safeWsSend(slowWs, 'hello', 1024), true);
  assert.strictEqual(sentFrames.length, 1);
  assert.strictEqual(closeCalls.length, 0);

  // Buffered + next frame exceeds budget -> refuse send and close slow client.
  slowWs.bufferedAmount = 900;
  assert.strictEqual(safeWsSend(slowWs, 'x'.repeat(200), 1024), false);
  assert.strictEqual(sentFrames.length, 1, 'must not queue frame above outbound buffer budget');
  assert.strictEqual(closeCalls.length, 1);
  assert.strictEqual(closeCalls[0].code, 1008);

  // Buffered at or above budget -> refuse send and close slow client even for tiny replies.
  slowWs.bufferedAmount = 1024;
  assert.strictEqual(safeWsSend(slowWs, 'ok', 1024), false);
  assert.strictEqual(sentFrames.length, 1);
  assert.strictEqual(closeCalls.length, 2);

  // Empty queue (bufferedAmount === 0) must still enforce budget: oversized first send rejected,
  // exact-budget send accepted, multibyte UTF-8 and Uint8Array measured accurately, unsupported types rejected.
  slowWs.bufferedAmount = 0;
  assert.strictEqual(safeWsSend(slowWs, 'a'.repeat(1024), 1024), true);
  assert.strictEqual(sentFrames.length, 2);
  assert.strictEqual(safeWsSend(slowWs, 'a'.repeat(1025), 1024), false);
  assert.strictEqual(sentFrames.length, 2);
  assert.strictEqual(closeCalls.length, 3);
  // 4-byte UTF-8 emoji × 257 = 1028 bytes > 1024 even though .length is 514.
  assert.strictEqual(safeWsSend(slowWs, '😀'.repeat(257), 1024), false);
  assert.strictEqual(sentFrames.length, 2);
  assert.strictEqual(closeCalls.length, 4);
  assert.strictEqual(safeWsSend(slowWs, new Uint8Array(1025), 1024), false);
  assert.strictEqual(sentFrames.length, 2);
  assert.strictEqual(closeCalls.length, 5);
  assert.strictEqual(safeWsSend(slowWs, { unsupported: true }, 1024), false);
  assert.strictEqual(sentFrames.length, 2);
  assert.strictEqual(closeCalls.length, 6);

  // 2. wallet_subscribe passes omit_owner_keys=true by default and truncates >maxFrameBytes push snapshots
  //    instead of blasting oversized frames that trigger gateway WS 1011 kill loops.
  let observedOmitOwnerKeys = null;
  const server = net.createServer((socket) => {
    let buffer = '';
    socket.on('data', (chunk) => {
      buffer += chunk.toString('utf8');
      let nl;
      while ((nl = buffer.indexOf('\n')) >= 0) {
        const line = buffer.slice(0, nl).trim();
        buffer = buffer.slice(nl + 1);
        if (!line) continue;
        const req = JSON.parse(line);
        let result = {};
        if (req.method === 'owned_objects') {
          observedOmitOwnerKeys = req.params?.omit_owner_keys;
          result = {
            schema: 'postfiat-owned-objects-v1',
            objects: Array.from({ length: 40 }, (_, i) => ({
              id: `obj-${i}-${'a'.repeat(40)}`,
              version: 1,
              value: 1000,
              asset: 'PFT',
            })),
            object_count: 40,
            total_value: 40000,
            truncated: false,
            height: 10,
            node_id: 'node-0',
            inventory_revision: { finalized_height: 10, fastpay_sequence: 1 },
          };
        }
        socket.write(`${JSON.stringify({ version: 'postfiat-local-rpc-v1', id: req.id, ok: true, result, error: null, events: [] })}\n`);
      }
    });
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;
  try {
    const routing = rpcRoutingModule.create({
      crypto,
      net,
      RPC_FLEET: [{ validatorId: 'validator-0', host: '127.0.0.1', port }],
      RPC_HOST: '127.0.0.1',
      RPC_PORT: port,
      FASTPAY_OWNED_OBJECT_LOOKUP_LIMIT: 2048,
      WALLET_SUBSCRIPTION_INTERVAL_MS: 60000,
      WALLET_SUBSCRIPTION_MIN_INTERVAL_MS: 750,
      WALLET_SUBSCRIPTION_READ_TIMEOUT_MS: 2000,
      WALLET_SUBSCRIPTION_MAX_FRAME_BYTES: 2048,
      TCP_TIMEOUT_MS: 2000,
      ENABLE_UPSTREAM_KEEPALIVE: false,
    });
    const pushed = [];
    const mockWs = {
      readyState: 1,
      bufferedAmount: 0,
      send: (payload) => pushed.push(payload),
    };
    const perWsMap = new Map();
    const sub = routing.startWalletSubscription(mockWs, {
      params: { owner_public_key_hex: 'cd'.repeat(32), interval_ms: 60000 },
    }, perWsMap);
    await sleep(80);
    routing.stopWalletSubscription(sub);

    assert.strictEqual(observedOmitOwnerKeys, true, 'wallet_subscribe must request omit_owner_keys=true by default');
    assert.ok(pushed.length >= 1, 'initial snapshot push must be delivered');
    assert.ok(Buffer.byteLength(pushed[0], 'utf8') <= 2048, 'oversized snapshot must be compacted within frame budget');
    const parsedPush = JSON.parse(pushed[0]);
    assert.strictEqual(parsedPush.params.snapshot.frame_truncated, true);
    assert.strictEqual(parsedPush.params.snapshot.owned_complete, false);
    assert.deepStrictEqual(parsedPush.params.snapshot.owned.objects, []);

    // Ceiling smaller than even the minimal envelope must not emit any oversized frame.
    const tinyRouting = rpcRoutingModule.create({
      crypto,
      net,
      RPC_FLEET: [{ validatorId: 'validator-0', host: '127.0.0.1', port }],
      RPC_HOST: '127.0.0.1',
      RPC_PORT: port,
      FASTPAY_OWNED_OBJECT_LOOKUP_LIMIT: 2048,
      WALLET_SUBSCRIPTION_INTERVAL_MS: 60000,
      WALLET_SUBSCRIPTION_MIN_INTERVAL_MS: 750,
      WALLET_SUBSCRIPTION_READ_TIMEOUT_MS: 2000,
      WALLET_SUBSCRIPTION_MAX_FRAME_BYTES: 64,
      TCP_TIMEOUT_MS: 2000,
      ENABLE_UPSTREAM_KEEPALIVE: false,
    });
    const tinyPushed = [];
    const tinyWs = {
      readyState: 1,
      bufferedAmount: 0,
      send: (payload) => tinyPushed.push(payload),
    };
    const tinySub = tinyRouting.startWalletSubscription(tinyWs, {
      params: { owner_public_key_hex: 'cd'.repeat(32), interval_ms: 60000 },
    }, new Map());
    await sleep(80);
    tinyRouting.stopWalletSubscription(tinySub);
    assert.strictEqual(tinyPushed.length, 0, 'frame smaller than minimum envelope must not be emitted');
    console.log('PASS safeWsSend backpressure and wallet_subscribe frame sizing guards');
  } finally {
    server.close();
  }
}

async function main() {
  await testSafeWsSendBackpressureAndFrameSizing();
  await testRegistryZeroLeakUnit();
  await testOwnedApplyV3InstantPush();
  await testInFlightPollCoalescing();
  await testOwnedUnwrapAndFastlanePrimaryPush();
  await testFallbackBroadcastPathInstantPush();
  await testSingleFlightCoalescingAcrossIdenticalSubscribers();
  console.log('ALL fastpay instant push tests passed');
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
