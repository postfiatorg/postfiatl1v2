import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import * as wasm from '../wasm/postfiat_wallet_wasm.js';

const wasmBytes = readFileSync(
  new URL('../wasm/postfiat_wallet_wasm_bg.wasm', import.meta.url),
);
wasm.initSync({ module: wasmBytes });

const CHAIN_ID = 'postfiat-web-wallet-test';
const GENESIS_HASH = '11'.repeat(48);
const ASSET_ID = '12'.repeat(48);
const wallet = wasm.wallet_keygen(CHAIN_ID, '22'.repeat(32), 0);
const recipient = wasm.wallet_keygen(CHAIN_ID, '33'.repeat(32), 0);
const attacker = wasm.wallet_keygen(CHAIN_ID, '44'.repeat(32), 0);
const issuer = wasm.wallet_keygen(CHAIN_ID, '55'.repeat(32), 0);

function assetQuoteJson(id, operation, sequence = 1) {
  return JSON.stringify({
    version: 'postfiat-local-rpc-v1',
    id,
    ok: true,
    result: {
      schema: 'postfiat-asset-fee-quote-v1',
      transaction_kind: operation.operation,
      chain_id: CHAIN_ID,
      genesis_hash: GENESIS_HASH,
      protocol_version: 1,
      source: wallet.address,
      sequence,
      sequence_source: 'explicit',
      sender_balance: 1000,
      sender_sequence: sequence - 1,
      mempool_pending_for_sender: 0,
      base_asset_fee: 22,
      state_expansion_fee: 20,
      minimum_fee: 42,
      account_reserve: 10,
      transfer_fee_byte_quantum: 512,
      transfer_fee_per_quantum: 1,
      asset_weight_bytes: 11000,
      sender_balance_after_fee: 958,
      sender_meets_reserve_after_fee: true,
      operation,
    },
    error: null,
    events: [],
  });
}

function escrowQuoteJson(id, operation, sequence = 1) {
  return JSON.stringify({
    version: 'postfiat-local-rpc-v1',
    id,
    ok: true,
    result: {
      schema: 'postfiat-escrow-fee-quote-v1',
      transaction_kind: operation.operation,
      chain_id: CHAIN_ID,
      genesis_hash: GENESIS_HASH,
      protocol_version: 1,
      source: wallet.address,
      sequence,
      sequence_source: 'explicit',
      sender_balance: 1000,
      sender_sequence: sequence - 1,
      mempool_pending_for_sender: 0,
      base_escrow_fee: 22,
      state_expansion_fee: 10,
      minimum_fee: 32,
      account_reserve: 10,
      transfer_fee_byte_quantum: 512,
      transfer_fee_per_quantum: 1,
      escrow_weight_bytes: 11000,
      sender_balance_after_fee: 968,
      sender_meets_reserve_after_fee: true,
      operation,
    },
    error: null,
    events: [],
  });
}

function quoteRequestJson(method, id, operation, sequence = 1) {
  return JSON.stringify({
    version: 'postfiat-local-rpc-v1',
    id,
    method,
    params: {
      source: wallet.address,
      operation_json: JSON.stringify(operation),
      sequence,
    },
  });
}

test('TypeScript declarations require request_json for asset and escrow quote signers', () => {
  const declaration = readFileSync(
    new URL('../wasm/postfiat_wallet_wasm.d.ts', import.meta.url),
    'utf8',
  );
  const lines = declaration.split('\n');
  assert.equal(
    lines.find(line => line.startsWith('export function wallet_sign_asset_transaction(')),
    'export function wallet_sign_asset_transaction(backup_json: string, quote_json: string, request_json: string): any;',
  );
  assert.equal(
    lines.find(line => line.startsWith('export function wallet_sign_escrow_transaction(')),
    'export function wallet_sign_escrow_transaction(backup_json: string, quote_json: string, request_json: string): any;',
  );
});

test('real WASM wallet_sign_asset_transaction binds request and rejects rogue quote substitution', () => {
  const requested = {
    operation: 'issued_payment',
    from: wallet.address,
    to: recipient.address,
    issuer: issuer.address,
    asset_id: ASSET_ID,
    amount: 500,
  };
  const request = quoteRequestJson('asset_fee_quote', 'aq-1', requested);
  const quote = assetQuoteJson('aq-1', requested);

  // Missing request argument is rejected.
  assert.throws(() => wasm.wallet_sign_asset_transaction(wallet.backup_json, quote));
  assert.throws(() => wasm.wallet_sign_asset_transaction(wallet.backup_json, quote, '{}'));

  // Matching request + quote signs cleanly.
  const signed = wasm.wallet_sign_asset_transaction(wallet.backup_json, quote, request);
  assert.equal(signed.unsigned.to, recipient.address);
  assert.equal(signed.unsigned.amount, 500);

  // Substituted operation in quote is rejected before signing.
  const substituted = assetQuoteJson('aq-1', { ...requested, to: attacker.address });
  assert.throws(
    () => wasm.wallet_sign_asset_transaction(wallet.backup_json, substituted, request),
    /does not match the requested operation/,
  );

  // Unknown field in asset_transaction_fields is rejected.
  const fieldsWithUnknown = JSON.stringify({
    chain_id: CHAIN_ID,
    genesis_hash: GENESIS_HASH,
    protocol_version: 1,
    source: wallet.address,
    fee: 42,
    sequence: 1,
    operation: { ...requested, rogue_field: null },
  });
  assert.throws(
    () => wasm.wallet_sign_asset_transaction_fields(wallet.backup_json, fieldsWithUnknown),
    /unrecognized or altered field/,
  );
});

test('real WASM wallet_sign_escrow_transaction binds request and rejects rogue quote substitution', () => {
  const requested = {
    operation: 'escrow_create',
    owner: wallet.address,
    recipient: recipient.address,
    asset_id: 'PFT',
    amount: 250,
    condition: 'secret',
    finish_after: 0,
    cancel_after: 500,
  };
  const nodeOp = { ...requested };
  delete nodeOp.finish_after;
  const request = quoteRequestJson('escrow_fee_quote', 'eq-1', requested);
  const quote = escrowQuoteJson('eq-1', nodeOp);

  // Missing request argument is rejected.
  assert.throws(() => wasm.wallet_sign_escrow_transaction(wallet.backup_json, quote));
  assert.throws(() => wasm.wallet_sign_escrow_transaction(wallet.backup_json, quote, '{}'));

  // Matching request + quote signs cleanly (preserving explicit finish_after: 0 equivalence).
  const signed = wasm.wallet_sign_escrow_transaction(wallet.backup_json, quote, request);
  assert.equal(signed.unsigned.recipient, recipient.address);
  assert.equal(signed.unsigned.amount, 250);

  // Substituted recipient in quote is rejected before signing.
  const substituted = escrowQuoteJson('eq-1', { ...nodeOp, recipient: attacker.address });
  assert.throws(
    () => wasm.wallet_sign_escrow_transaction(wallet.backup_json, substituted, request),
    /does not match the requested operation/,
  );

  // Unknown field in escrow_transaction_fields is rejected.
  const fieldsWithUnknown = JSON.stringify({
    chain_id: CHAIN_ID,
    genesis_hash: GENESIS_HASH,
    protocol_version: 1,
    source: wallet.address,
    fee: 32,
    sequence: 1,
    operation: { ...requested, rogue_field: 0 },
  });
  assert.throws(
    () => wasm.wallet_sign_escrow_transaction_fields(wallet.backup_json, fieldsWithUnknown),
    /unrecognized or altered field/,
  );

  // Duplicate JSON key in fields is rejected.
  const fieldsWithDuplicateKey = `{"chain_id":"${CHAIN_ID}","genesis_hash":"${GENESIS_HASH}","protocol_version":1,"source":"${wallet.address}","fee":32,"fee":16,"sequence":1,"operation":${JSON.stringify(requested)}}`;
  assert.throws(
    () => wasm.wallet_sign_escrow_transaction_fields(wallet.backup_json, fieldsWithDuplicateKey),
    /duplicate JSON key/,
  );
});
