// parse_rpc_response returns integers above 2^53 as BigInt, exactly, like
// the signing exports; safe integers stay Numbers.
//
//   wasm-pack build crates/wallet_wasm --target web --out-dir pkg --release
//   node crates/wallet_wasm/tests/parse_rpc_response_exactness.mjs [PKG_DIR]
//
// PKG_DIR defaults to that build (crates/wallet_wasm/pkg); pass
// wallet-web/src/wasm to check the checked-in bundle.

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const crateDir = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const pkgDir = resolve(process.argv[2] ?? join(crateDir, 'pkg'));
const wasm = await import(pathToFileURL(join(pkgDir, 'postfiat_wallet_wasm.js')).href);
wasm.initSync({ module: readFileSync(join(pkgDir, 'postfiat_wallet_wasm_bg.wasm')) });

const raw = '{"version":"postfiat-local-rpc-v1","id":"t","ok":true,"result":'
    + '{"balance":100000000000000001,"supply":18446744073709551615,'
    + '"debt":-9007199254740993,"height":470,"ratio":1.25,"items":[9007199254740993]},'
    + '"error":null,"events":[]}';
const parsed = wasm.parse_rpc_response(raw);
assert.equal(parsed.ok, true);
assert.equal(parsed.error, null);
assert.equal(parsed.result.balance, 100000000000000001n);
assert.equal(parsed.result.supply, 18446744073709551615n);
assert.equal(parsed.result.debt, -9007199254740993n);
assert.equal(parsed.result.items[0], 9007199254740993n);
assert.equal(parsed.result.height, 470);
assert.equal(parsed.result.ratio, 1.25);
console.log(`parse_rpc_response exactness: ok (${pkgDir})`);
