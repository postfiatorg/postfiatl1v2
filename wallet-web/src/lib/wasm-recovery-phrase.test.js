import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import * as wasm from '../wasm/postfiat_wallet_wasm.js';

const read = path => readFileSync(new URL(path, import.meta.url));
const sha256 = text => createHash('sha256').update(text).digest('hex');

test('packaged wallet restores the published recovery phrase vectors', () => {
  wasm.initSync({ module: read('../wasm/postfiat_wallet_wasm_bg.wasm') });
  const { cases } = JSON.parse(read('../../../docs/fixtures/wallets/recovery-phrase-vectors-v1.json'));
  assert.equal(cases.length, 6);
  for (const c of cases) {
    const wallet = wasm.root_wallet_keygen_from_mnemonic(
      c.chain_id, c.genesis_hash, c.protocol_version, c.phrase, c.passphrase, c.account_index,
    );
    assert.equal(wallet.checksummed_address, c.address);
    assert.equal(sha256(wallet.root_backup_json), c.root_backup_sha256);
    assert.equal(sha256(wallet.everyday_backup_json), c.everyday_backup_sha256);
  }
});
