import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import * as wasm from '../wasm/postfiat_wallet_wasm.js';

test('packaged wallet encodes legacy and compact FastPay confirmations', () => {
  const bytes = readFileSync(new URL('../wasm/postfiat_wallet_wasm_bg.wasm', import.meta.url));
  wasm.initSync({ module: bytes });
  assert.equal(typeof wasm.wallet_build_fastpay_recovery_filing, 'function');
  assert.equal(typeof wasm.wallet_build_fastpay_recovery_confirmation, 'function');

  // Serialization only. The fixture has no real signature or ledger state.
  const owner = '22'.repeat(2592);
  const order = {
    domain: {
      schema: 'postfiat-owned-certificate-domain-v3', chain_id: 'wasm-recovery-test',
      genesis_hash: 'aa'.repeat(48), registry_id: 'bb'.repeat(48), protocol_version: 1,
    },
    recovery: {
      schema: 'postfiat-fastpay-order-recovery-v1', owner_key_epoch: 1, committee_epoch: 1,
      lock_id: '', valid_from_height: 1, expires_at_height: 5, recovery_closes_at_height: 10,
    },
    inputs: [{ id: '11'.repeat(48), version: 1 }],
    outputs: [{ owner_pubkey_hex: owner, asset: 'PFT', value: 99 }],
    fee: 1, nonce: 1,
  };
  order.recovery.lock_id = wasm.wallet_fastpay_transfer_lock_id(JSON.stringify(order));
  const request = {
    schema: 'postfiat-fastpay-recovery-decision-request-v1', submitted_at_height: 11,
    signed_order: {
      operation: 'transfer',
      signed_order: { order, owner_pubkey_hex: owner, owner_signature_hex: '33'.repeat(4627) },
    },
  };
  const transaction = JSON.stringify({ operation: { kind: 'fast_pay_recovery_decision', request } });
  const encode = compact => JSON.parse(wasm.wallet_build_fastpay_recovery_confirmation(transaction, compact)).operation;
  assert.deepEqual(encode(false), JSON.parse(transaction).operation);
  const compact = encode(true);
  assert.equal(compact.kind, 'fast_pay_compact_recovery_decision');
  assert.ok(compact.compact.length > 0);
});
