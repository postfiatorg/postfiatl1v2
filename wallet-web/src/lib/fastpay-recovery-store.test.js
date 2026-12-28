import assert from 'node:assert/strict';
import test from 'node:test';

import {
  loadFastPayRecoveries,
  removeFastPayRecovery,
  saveFastPayRecovery,
} from './fastpay-recovery-store.js';
import { stringifyRpcJson } from './rpc-client.js';

function memoryStorage() {
  const values = new Map();
  return {
    getItem: key => values.get(key) || null,
    setItem: (key, value) => values.set(key, value),
  };
}

function pending(owner = 'owner-pk', lockId = '1'.repeat(96)) {
  return {
    signed_order: {
      operation: 'transfer',
      signed_order: {
        order: { recovery: { lock_id: lockId } },
        owner_pubkey_hex: owner,
        owner_signature_hex: 'public-order-signature',
      },
    },
  };
}

test('FastPay recovery store is wallet-scoped, durable, and removable', () => {
  const storage = memoryStorage();
  const lockId = saveFastPayRecovery(storage, 'owner-pk', pending());
  assert.equal(loadFastPayRecoveries(storage, 'owner-pk').length, 1);
  assert.equal(loadFastPayRecoveries(storage, 'other-owner').length, 0);
  removeFastPayRecovery(storage, lockId);
  assert.deepEqual(loadFastPayRecoveries(storage, 'owner-pk'), []);
});

test('FastPay recovery store refuses a record owned by another wallet', () => {
  const storage = memoryStorage();
  assert.throws(
    () => saveFastPayRecovery(storage, 'owner-pk', pending('attacker-pk')),
    /does not match this wallet/,
  );
});

test('FastPay recovery store preserves >MAX_SAFE_INTEGER integers as unquoted JSON integers across reload', () => {
  const storage = memoryStorage();
  const largeValue = 50_000_000_000_000_001n;
  const largeAmount = 99_999_999_999_999_999n;
  const first = pending('owner-pk', 'a'.repeat(96));
  first.signed_order.signed_order.order.outputs = [{ value: largeValue, asset: 'PFT' }];
  first.signed_order.signed_order.order.amount = largeAmount;

  saveFastPayRecovery(storage, 'owner-pk', first);
  // Save a second record and remove it to exercise re-read/re-write paths too.
  const secondLock = saveFastPayRecovery(storage, 'owner-pk', pending('owner-pk', 'b'.repeat(96)));
  removeFastPayRecovery(storage, secondLock);

  const reloaded = loadFastPayRecoveries(storage, 'owner-pk');
  assert.equal(reloaded.length, 1);
  assert.equal(reloaded[0].pending.signed_order.signed_order.order.outputs[0].value, largeValue);
  assert.equal(reloaded[0].pending.signed_order.signed_order.order.amount, largeAmount);

  const wire = stringifyRpcJson(reloaded[0].pending);
  assert.match(wire, /"value":50000000000000001\b/);
  assert.match(wire, /"amount":99999999999999999\b/);
  assert.doesNotMatch(wire, /"value":"50000000000000001"/);
  assert.doesNotMatch(wire, /"amount":"99999999999999999"/);
});

test('a full store refuses a new order without evicting another unresolved lock', () => {
  const storage = memoryStorage();
  for (let i = 0; i < 16; i++) saveFastPayRecovery(storage, 'owner-pk', pending('owner-pk', i.toString(16).repeat(96)));
  const before = loadFastPayRecoveries(storage, 'owner-pk');
  assert.throws(() => saveFastPayRecovery(storage, 'owner-pk', pending('owner-pk', 'ab'.repeat(48))), /full/i);
  assert.deepEqual(loadFastPayRecoveries(storage, 'owner-pk'), before);
});
