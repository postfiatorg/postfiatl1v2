import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import * as wasm from '../wasm/postfiat_wallet_wasm.js';

const wasmBytes = readFileSync(
  new URL('../wasm/postfiat_wallet_wasm_bg.wasm', import.meta.url),
);
wasm.initSync({ module: wasmBytes });

const CHAIN_ID = 'postfiat-web-wallet-test';
const GENESIS_HASH = '11'.repeat(48);

function mutateEncodedEkAndRehash(validEncoded, mutator) {
  const raw = Buffer.from(validEncoded.slice('pfpq1'.length), 'base64url');
  assert.equal(raw.length, 1677);
  // Layout: version (1) + network_digest (48) + owner (48) + ek (1568) + checksum (12)
  const ekView = raw.subarray(97, 97 + 1568);
  mutator(ekView);
  const checksum = createHash('sha384').update(raw.subarray(0, 1665)).digest().subarray(0, 12);
  checksum.copy(raw, 1665);
  return 'pfpq1' + raw.toString('base64url');
}

test('packaged WASM enforces FIPS 203 ML-KEM-1024 modulus (< 3329) on pq_encode_address and pq_check_address', () => {
  const owner = new Uint8Array(48).fill(0x22);

  // Boundary-valid coefficient 3328 (0xD00) at first 12-bit slot, unconstrained rho = 0xFF.
  const validEk = Buffer.alloc(1568, 0);
  validEk[0] = 0x00;
  validEk[1] = 0x0d; // coeff0 = 3328 (< 3329)
  validEk.fill(0xff, 1536, 1568);
  const encodedValid = wasm.pq_encode_address(CHAIN_ID, GENESIS_HASH, owner, validEk);
  assert.doesNotThrow(() => wasm.pq_check_address(CHAIN_ID, GENESIS_HASH, encodedValid));

  // Verify rehash helper produces a valid address when mutating only unconstrained rho bytes.
  const mutatedRho = mutateEncodedEkAndRehash(encodedValid, (ek) => {
    ek[1536] = 0xab;
  });
  assert.doesNotThrow(() => wasm.pq_check_address(CHAIN_ID, GENESIS_HASH, mutatedRho));

  // Invalid coefficient 3329 (0xD01) must be rejected by both pq_encode_address and pq_check_address.
  const invalidEk = Buffer.alloc(1568, 0);
  invalidEk[0] = 0x01;
  invalidEk[1] = 0x0d; // coeff0 = 3329 (>= 3329)
  assert.throws(
    () => wasm.pq_encode_address(CHAIN_ID, GENESIS_HASH, owner, invalidEk),
    /3329|modulus|encapsulation|kem|pq/i,
  );
  const invalidAddr = mutateEncodedEkAndRehash(encodedValid, (ek) => {
    ek[0] = 0x01;
    ek[1] = 0x0d; // coeff0 = 3329 (>= 3329) with valid SHA3-384 checksum
  });
  assert.throws(
    () => wasm.pq_check_address(CHAIN_ID, GENESIS_HASH, invalidAddr),
    /3329|modulus|encapsulation|kem|pq|mismatch/i,
  );
});
