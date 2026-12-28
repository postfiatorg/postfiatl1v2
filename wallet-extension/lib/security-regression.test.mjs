import assert from 'node:assert/strict';
import test from 'node:test';
import { vaultTests } from './vault-test-cases.mjs';
import { webcrypto } from 'node:crypto';

import {
  KeyStore,
  MIN_PASSPHRASE_LENGTH,
  keystore,
} from './keystore.js';
import { assertTransferQuoteMatchesIntent } from './tx-builder.js';

if (!globalThis.crypto) globalThis.crypto = webcrypto;
if (!globalThis.btoa) {
  globalThis.btoa = value => Buffer.from(value, 'binary').toString('base64');
  globalThis.atob = value => Buffer.from(value, 'base64').toString('binary');
}

test('extension transfer signing rejects an RPC-selected recipient or amount', () => {
  const quote = {
    from: 'pf-from',
    to: 'pf-recipient',
    amount: 25,
  };
  assert.doesNotThrow(() => {
    assertTransferQuoteMatchesIntent(quote, 'pf-from', 'pf-recipient', 25);
  });
  assert.throws(
    () => assertTransferQuoteMatchesIntent(
      { ...quote, to: 'pf-attacker', amount: 10_000 },
      'pf-from',
      'pf-recipient',
      25,
    ),
    /does not match the reviewed sender, recipient, and amount/,
  );
});

test('extension creates only strengthened vaults and retains legacy read compatibility', async () => {
  const store = new KeyStore();
  await assert.rejects(
    () => store.encrypt('00'.repeat(32), 'x'.repeat(MIN_PASSPHRASE_LENGTH - 1)),
    /at least 10 characters/,
  );

  const vaultUnlockInput = 'x'.repeat(MIN_PASSPHRASE_LENGTH);
  const seed = '12'.repeat(32);
  const current = await store.encrypt(seed, vaultUnlockInput);
  assert.equal(current.kdf, 'argon2id');
  assert.equal(await store.decrypt(current, vaultUnlockInput), seed);

  const enc = new TextEncoder();
  const salt = crypto.getRandomValues(new Uint8Array(16));
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const keyMaterial = await crypto.subtle.importKey(
    'raw', enc.encode('old-pass'), 'PBKDF2', false, ['deriveKey'],
  );
  const legacyKey = await crypto.subtle.deriveKey(
    { name: 'PBKDF2', salt, iterations: 100000, hash: 'SHA-256' },
    keyMaterial,
    { name: 'AES-GCM', length: 256 },
    false,
    ['encrypt'],
  );
  const ciphertext = new Uint8Array(await crypto.subtle.encrypt(
    { name: 'AES-GCM', iv },
    legacyKey,
    enc.encode(seed),
  ));
  const legacy = {
    salt: btoa(String.fromCharCode(...salt)),
    iv: btoa(String.fromCharCode(...iv)),
    ciphertext: btoa(String.fromCharCode(...ciphertext)),
  };
  assert.equal(await store.decrypt(legacy, 'old-pass'), seed);
  await assert.rejects(
    () => store.decrypt({ ...legacy, iterations: 1 }, 'old-pass'),
    /Unsupported encrypted vault KDF parameters/,
  );
});

vaultTests({
  encrypt: keystore.encrypt, decrypt: keystore.decrypt, upgrade: keystore.upgrade,
  metadata: { address: 'pf' + 'ab'.repeat(20), chainId: 'fixture', accountIndex: 17 },
});

test('extension rejects malformed vault fields before decoding large strings or starting PBKDF2', async t => {
  const store = new KeyStore();
  const blob = { salt: btoa('s'.repeat(16)), iv: btoa('i'.repeat(12)), ciphertext: btoa('c'.repeat(80)) };
  const original = globalThis.atob;
  const decode = globalThis.atob = t.mock.fn(original);
  t.after(() => { globalThis.atob = original; });
  const derive = t.mock.method(crypto.subtle, 'deriveKey');
  for (const fields of [
    { salt: 'A'.repeat(65536) }, { iv: 'A'.repeat(65536) }, { ciphertext: 'A'.repeat(65536) },
    { salt: btoa('s'.repeat(17)) }, { iv: [blob.iv] }, { ciphertext: btoa('c'.repeat(79)) },
    { ciphertext: blob.ciphertext.slice(0, -2) + 'B=' },
    { iterations: null }, { iterations: '310000' }, { iterations: [100000] },
    { version: 1, kdf: 'argon2id' }, { kdf: 'pbkdf2', m: 65536 },
  ]) {
    await assert.rejects(store.decrypt({ ...blob, ...fields }, 'fixture'), /invalid encrypted|unsupported encrypted vault KDF/i);
  }
  assert.equal(derive.mock.callCount(), 0);
  assert.ok(decode.mock.calls.every(call => call.arguments[0].length <= 108));
});
