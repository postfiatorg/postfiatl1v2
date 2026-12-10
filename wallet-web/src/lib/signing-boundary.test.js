import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';

const root = fileURLToPath(new URL('../../../', import.meta.url));
const boundary = 'wallet-extension/lib/reviewed-signing.js';
const rawImports = new Set(['wallet-web/src/lib/wasm-loader.js', 'wallet-extension/popup/popup.js',
  'wallet-web/scripts/live-a666-entitlement-recovery.mjs']);

function* sources(dir) {
  for (const item of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, item.name);
    if (item.isDirectory()) {
      if (!['node_modules', 'dist', 'wasm', '.git'].includes(item.name)) yield* sources(path);
    } else if (/\.(?:[cm]?[jt]sx?|html)$/.test(path) && !/\.(?:test|e2e)\.[cm]?[jt]sx?$/.test(path)) {
      yield path;
    }
  }
}

test('all wallet application signing references go through the reviewed signer', () => {
  for (const dir of ['wallet-web', 'wallet-extension']) {
    for (const path of sources(join(root, dir))) {
      const name = relative(root, path);
      const source = readFileSync(path, 'utf8');
      if (name !== boundary) {
        assert.doesNotMatch(source, /wallet_sign_|\b(?:wasm|wasmMod|walletWasm)\s*\[/, name);
        if (!rawImports.has(name)) assert.doesNotMatch(source, /(?:from|import|fetch|new URL)\s*\(?\s*['"][^'"]*postfiat_wallet_wasm(?:_bg)?\.(?:js|wasm)/, name);
      }
    }
  }
});

test('every signer checks the configured domain and requires a review snapshot before invoking WASM', async () => {
  const { snapshotQuote, walletApi } = await import('../../../wallet-extension/lib/reviewed-signing.js');
  const pin = { chain_id: 'fixture', genesis_hash: 'ab'.repeat(48), protocol_version: 1 };
  const api = walletApi({}, pin);
  for (const kind of ['transfer', 'payment_v2', 'asset', 'offer', 'escrow', 'deposit', 'owned_transfer', 'unwrap', 'private_primary']) {
    const sign = quote => api.signReviewed('fixture', kind, quote, {});
    for (const missing of [undefined, pin]) assert.throws(() => sign(missing), /reviewed quote snapshot/);
    for (const change of [{ chain_id: 'other' }, { genesis_hash: 'ee'.repeat(48) }, { protocol_version: 99 }]) {
      assert.throws(() => sign(snapshotQuote({ ...pin, ...change })), /signing network/);
    }
  }
});
