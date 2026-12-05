import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import * as wasm from '../wasm/postfiat_wallet_wasm.js';

// The shipped bundle, run here in Node. These tests fail when the bundle in
// src/wasm is older than crates/wallet_wasm (scripts/build-wallet-wasm-release).
const wasmBytes = readFileSync(
  new URL('../wasm/postfiat_wallet_wasm_bg.wasm', import.meta.url),
);
wasm.initSync({ module: wasmBytes });

const CHAIN_ID = 'postfiat-web-wallet-test';
const GENESIS_HASH = '11'.repeat(48);
const ASSET_ID = '12'.repeat(48);
const wallet = wasm.wallet_keygen(CHAIN_ID, '22'.repeat(32), 0);

// The offer_create the caller asks for: it sells 25 PFT for 10 of an issued
// asset. `expirationHeight` null leaves the key out (no expiry).
function requestedCreate(expirationHeight) {
  const operation = {
    operation: 'offer_create',
    owner: wallet.address,
    taker_gets_asset_id: 'PFT',
    taker_gets_amount: 25,
    taker_pays_asset_id: ASSET_ID,
    taker_pays_amount: 10,
  };
  if (expirationHeight !== null) operation.expiration_height = expirationHeight;
  return operation;
}

// The second review's quote: the caller asked to sell 25 PFT for 10 of an
// issued asset through height 500, and the node quotes 25 for 1 through 501.
function reviewersQuote() {
  return { ...requestedCreate(501), taker_pays_amount: 1 };
}

function requestedCancel(offerId) {
  return { operation: 'offer_cancel', offer_id: offerId, owner: wallet.address };
}

// An offer_fee_quote response for `operation`, as a node writes it: the
// operation is echoed as the node's type serializes it.
function quoteJson(id, operation) {
  const nodeOperation = { ...operation };
  if (nodeOperation.expiration_height === 0) delete nodeOperation.expiration_height;
  return JSON.stringify({
    version: 'postfiat-local-rpc-v1',
    id,
    ok: true,
    result: {
      schema: 'postfiat-offer-fee-quote-v1',
      transaction_kind: nodeOperation.operation,
      chain_id: CHAIN_ID,
      genesis_hash: GENESIS_HASH,
      protocol_version: 1,
      source: wallet.address,
      sequence: 1,
      sequence_source: 'explicit',
      sender_balance: 100,
      sender_sequence: 0,
      mempool_pending_for_sender: 0,
      base_offer_fee: 22,
      match_fee: 0,
      state_expansion_fee: 10,
      estimated_cross_count: 0,
      max_dex_crosses_per_transaction: 64,
      will_create_residual_offer: true,
      offer_object_reserve: 10,
      minimum_fee: 32,
      account_reserve: 10,
      transfer_fee_byte_quantum: 512,
      transfer_fee_per_quantum: 1,
      offer_weight_bytes: 11000,
      sender_balance_after_fee: 68,
      sender_balance_after_fee_and_reserve: 58,
      sender_meets_reserve_after_fee: true,
      sender_meets_reserve_after_fee_and_reserve: true,
      operation: nodeOperation,
    },
    error: null,
    events: [],
  });
}

// The offer_fee_quote request the caller sent for `operation`.
function requestJson(id, operation, extraParams = {}) {
  return JSON.stringify({
    version: 'postfiat-local-rpc-v1',
    id,
    method: 'offer_fee_quote',
    params: {
      source: wallet.address,
      operation_json: JSON.stringify(operation),
      sequence: 1,
      ...extraParams,
    },
  });
}

test('the TypeScript declaration requires the request argument', () => {
  // wasm-bindgen writes the declaration from the Rust signature. With an
  // optional argument there, TypeScript accepted a two-argument call, which
  // is the call that lets a node choose what is signed. The third review of
  // the offer signer asked for a required one.
  const declaration = readFileSync(
    new URL('../wasm/postfiat_wallet_wasm.d.ts', import.meta.url),
    'utf8',
  );
  const line = declaration.split('\n').find(text => text.startsWith('export function wallet_sign_offer_transaction('));
  assert.equal(
    line,
    'export function wallet_sign_offer_transaction(backup_json: string, quote_json: string, request_json: string): any;',
  );
});

test('real WASM wallet_sign_offer_transaction signs nothing without the request', () => {
  // An offer_create that has an expiry. Without the request a node chooses its price.
  // The argument is required in the binding, so a call that leaves it out, or
  // passes undefined or null, fails in the generated JavaScript before anything
  // reaches the signer.
  for (const request of [undefined, null]) {
    assert.throws(
      () => wasm.wallet_sign_offer_transaction(wallet.backup_json, quoteJson('q', reviewersQuote()), request),
    );
  }
  // Called with two arguments, as every caller of the old export did.
  assert.throws(
    () => wasm.wallet_sign_offer_transaction(wallet.backup_json, quoteJson('q', reviewersQuote())),
  );
  // A cancellation: without the request a node chooses which offer it cancels.
  assert.throws(
    () => wasm.wallet_sign_offer_transaction(wallet.backup_json, quoteJson('q', requestedCancel('cd'.repeat(48)))),
  );
  // An offer with no expiry.
  assert.throws(
    () => wasm.wallet_sign_offer_transaction(wallet.backup_json, quoteJson('q', requestedCreate(0))),
  );
  // A string that is not a request.
  for (const request of ['', '{}', 'null', 'undefined']) {
    assert.throws(
      () => wasm.wallet_sign_offer_transaction(wallet.backup_json, quoteJson('q', requestedCreate(500)), request),
    );
  }
});

test('real WASM wallet_sign_offer_transaction signs no operation with a field the wallet would drop', () => {
  // The third review of the offer signer: the request and the quote carry the
  // same field that the wallet's offer operations do not have, as a node on a
  // later protocol quotes it. The two agree, so the quote is the requested
  // operation. The typed operation the wallet signs has no such field, so the
  // SDK refuses before anything is signed.
  const cases = [
    ['create', { ...requestedCreate(500), extra: { a: [1, 2] } }, 'the request asks for {"a":[1,2]}'],
    ['cancel', { ...requestedCancel('ab'.repeat(48)), extra: 'only_if_still_open' }, 'the request asks for "only_if_still_open"'],
  ];
  for (const [shape, requested, asked] of cases) {
    const request = requestJson('q', requested);
    const quote = quoteJson('q', requested);
    // The quote echoes the request, the field included.
    assert.deepEqual(JSON.parse(quote).result.operation.extra, requested.extra, `${shape}: the quote echoes the field`);
    // The bundle throws the reason as a string.
    assert.throws(
      () => wasm.wallet_sign_offer_transaction(wallet.backup_json, quote, request),
      error => {
        assert.equal(
          typeof error === 'string' ? error : error.message,
          `offer quote operation.extra is not the requested one: the operation the wallet would sign has no extra and ${asked}`,
        );
        return true;
      },
      shape,
    );
  }
});

test('real WASM wallet_sign_offer_transaction signs only the operation the request asked for', () => {
  const requested = requestedCreate(500);
  const request = requestJson('q', requested);
  const signed = wasm.wallet_sign_offer_transaction(wallet.backup_json, quoteJson('q', requested), request);
  assert.equal(signed.unsigned.transaction_kind, 'offer_create');
  assert.equal(signed.unsigned.owner, wallet.address);
  assert.equal(signed.unsigned.taker_gets_amount, 25);
  assert.equal(signed.unsigned.taker_pays_amount, 10);
  assert.equal(signed.unsigned.expiration_height, 500);
  assert.equal(typeof signed.signature_hex, 'string');

  // The second review's quote, with the request: refused. The first field that
  // differs is the one reported, in the order the Python wallet reports fields.
  assert.throws(
    () => wasm.wallet_sign_offer_transaction(wallet.backup_json, quoteJson('q', reviewersQuote()), request),
    /operation\.expiration_height is not the requested one: the request asks for 500 and the quote has 501/,
  );
  // The price alone.
  assert.throws(
    () => wasm.wallet_sign_offer_transaction(
      wallet.backup_json,
      quoteJson('q', { ...requested, taker_pays_amount: 1 }),
      request,
    ),
    /operation\.taker_pays_amount is not the requested one: the request asks for 10 and the quote has 1/,
  );
  // The response is for another request.
  assert.throws(
    () => wasm.wallet_sign_offer_transaction(
      wallet.backup_json,
      quoteJson('q', requested),
      requestJson('someone-elses-request', requested),
    ),
    /rpc request id `someone-elses-request` did not match expected `q`/,
  );
  // The request asked for an expiry the quote dropped.
  assert.throws(
    () => wasm.wallet_sign_offer_transaction(wallet.backup_json, quoteJson('q', requestedCreate(0)), request),
    /operation\.expiration_height is not the requested one/,
  );
});

test('real WASM wallet_sign_offer_transaction signs a no-expiry offer only for a request that asks for it', () => {
  // The node's quote for expiration_height 0 leaves the key out.
  const quote = quoteJson('q', requestedCreate(0));
  assert.equal(JSON.parse(quote).result.operation.expiration_height, undefined);
  for (const requested of [requestedCreate(0), requestedCreate(null)]) {
    const signed = wasm.wallet_sign_offer_transaction(
      wallet.backup_json,
      quote,
      requestJson('q', requested),
    );
    assert.equal(signed.unsigned.taker_gets_amount, 25);
    assert.equal(signed.unsigned.taker_pays_amount, 10);
    assert.equal(signed.unsigned.expiration_height ?? 0, 0);
  }
});

test('real WASM wallet_sign_offer_transaction signs a cancellation only for the offer the request named', () => {
  const offerId = 'ab'.repeat(48);
  const request = requestJson('q', requestedCancel(offerId));
  const signed = wasm.wallet_sign_offer_transaction(
    wallet.backup_json,
    quoteJson('q', requestedCancel(offerId)),
    request,
  );
  assert.equal(signed.unsigned.transaction_kind, 'offer_cancel');
  assert.equal(signed.unsigned.offer_id, offerId);
  assert.throws(
    () => wasm.wallet_sign_offer_transaction(
      wallet.backup_json,
      quoteJson('q', requestedCancel('cd'.repeat(48))),
      request,
    ),
    /operation\.offer_id is not the requested one/,
  );
});

test('real WASM wallet_sign_offer_transaction takes a request with proxy parent pins', () => {
  // A wallet proxy pins the request to a parent block; the node accepts that.
  const requested = requestedCreate(500);
  const signed = wasm.wallet_sign_offer_transaction(
    wallet.backup_json,
    quoteJson('q', requested),
    requestJson('q', requested, {
      proxy_required_current_height: 20,
      proxy_required_state_root: '22'.repeat(48),
      proxy_required_parent_hash: '33'.repeat(48),
      proxy_readiness_timeout_ms: 5000,
    }),
  );
  assert.equal(signed.unsigned.expiration_height, 500);
});
