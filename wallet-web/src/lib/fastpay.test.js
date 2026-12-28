import assert from 'node:assert/strict';
import test from 'node:test';
import { createHash } from 'node:crypto';

import {
  looksLikePublicKeyHex,
  resolveFastpayRecipientPublicKey,
} from './fastpay.js';

const OWN_ADDRESS = 'pf1111111111111111111111111111111111111111';
const OWN_PUBLIC_KEY = 'a'.repeat(3904);
const OTHER_PUBLIC_KEY = 'b'.repeat(3904);
const OTHER_ADDRESS = 'pf' + createHash('sha3-384').update('postfiat.address.v1\0')
  .update(Buffer.from(OTHER_PUBLIC_KEY, 'hex')).digest('hex').slice(0, 40);

test('looksLikePublicKeyHex accepts long even hex public keys', () => {
  assert.equal(looksLikePublicKeyHex(OWN_PUBLIC_KEY), true);
});

test('looksLikePublicKeyHex rejects account addresses', () => {
  assert.equal(looksLikePublicKeyHex(OWN_ADDRESS), false);
});

test('resolveFastpayRecipientPublicKey accepts a pasted public key', async () => {
  const resolved = await resolveFastpayRecipientPublicKey({
    rpc: null,
    recipient: OTHER_PUBLIC_KEY.toUpperCase(),
    ownAddress: OWN_ADDRESS,
    ownPublicKeyHex: OWN_PUBLIC_KEY,
  });

  assert.equal(resolved, OTHER_PUBLIC_KEY);
});

test('resolveFastpayRecipientPublicKey maps the wallet address to its local public key', async () => {
  const resolved = await resolveFastpayRecipientPublicKey({
    rpc: null,
    recipient: OWN_ADDRESS,
    ownAddress: OWN_ADDRESS,
    ownPublicKeyHex: OWN_PUBLIC_KEY,
  });

  assert.equal(resolved, OWN_PUBLIC_KEY);
});

test('resolveFastpayRecipientPublicKey reads a published public key from account RPC', async () => {
  const rpc = {
    async account(address) {
      assert.equal(address, OTHER_ADDRESS);
      return {
        ok: true,
        result: {
          address,
          balance: 0,
          sequence: 0,
          public_key_hex: OTHER_PUBLIC_KEY.toUpperCase(),
        },
      };
    },
  };

  const resolved = await resolveFastpayRecipientPublicKey({
    rpc,
    recipient: OTHER_ADDRESS,
    ownAddress: OWN_ADDRESS,
    ownPublicKeyHex: OWN_PUBLIC_KEY,
  });

  assert.equal(resolved, OTHER_PUBLIC_KEY);
});

test('resolveFastpayRecipientPublicKey rejects unpublished account public keys', async () => {
  const rpc = {
    async account(address) {
      return {
        ok: true,
        result: { address, balance: 0, sequence: 0, public_key_hex: null },
      };
    },
  };

  await assert.rejects(
    () => resolveFastpayRecipientPublicKey({
      rpc,
      recipient: OTHER_ADDRESS,
      ownAddress: OWN_ADDRESS,
      ownPublicKeyHex: OWN_PUBLIC_KEY,
    }),
    /has not published a public key/,
  );
});

test('FastPay binds the published recipient key to the requested address', async () => {
  await assert.rejects(resolveFastpayRecipientPublicKey({
    rpc: { account: async () => ({ ok: true, result: { balance: 1, public_key_hex: OWN_PUBLIC_KEY } }) },
    recipient: OTHER_ADDRESS, ownAddress: OWN_ADDRESS, ownPublicKeyHex: OWN_PUBLIC_KEY,
  }), /does not match/);
});

test('W3 wallet labels separate final transfers, pending reveals and all unsuccessful outcomes', async () => {
  const { fastPayStatusLabel } = await import('./fastpay.js');
  for (const status of ['confirmed', 'confirmed_by_recovery', 'finalized']) {
    assert.equal(fastPayStatusLabel(status), 'final');
  }
  for (const status of ['cancelled', 'expired', 'retired']) assert.equal(fastPayStatusLabel(status), status);
  for (const status of [undefined, 'pending', 'certificate_revealed', 'revealed', 'unfiled', 'awaiting_decision', 'applied']) {
    assert.equal(fastPayStatusLabel(status), 'pending');
  }
});
