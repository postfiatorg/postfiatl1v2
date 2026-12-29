import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { ml_dsa65, ml_dsa87 } from '@noble/post-quantum/ml-dsa.js';
import { fenceStatusBytes, signingBytes } from '../../../wallet-proxy/fastpay-verification.js';
import * as wasm from '../wasm/postfiat_wallet_wasm.js';
import { CHAIN_ID, GENESIS_HASH } from './utils.js';

// Independent test inputs: packaged WASM lock ID, gateway wire format and real ML-DSA signatures.
const network = { chain_id: CHAIN_ID, genesis_hash: GENESIS_HASH, protocol_version: 1 };
const hex = bytes => Buffer.from(bytes).toString('hex');
function registryRoot(committee) {
  const tag = 'postfiat.fastpay.recovery-committee.root.v2\0';
  const hash = createHash('sha3-384').update(tag).update(tag);
  function number(n) {
    const bytes = Buffer.alloc(8);
    bytes.writeBigUInt64BE(BigInt(n));
    hash.update(bytes);
  }
  function text(value) { number(Buffer.byteLength(value)); hash.update(value); }
  text(network.chain_id);
  text(network.genesis_hash);
  hash.update(Buffer.from([0, 0, 0, 1]));
  number(committee.committee_epoch);
  number(committee.valid_from_height);
  number(committee.new_orders_through_height);
  number(committee.validators.length);
  for (const v of committee.validators) {
    text(v.validator_id);
    text(v.algorithm_id);
    text(v.public_key_hex);
  }
  return hash.digest('hex');
}

export function fenceFixture(unwrap = false) {
  wasm.initSync({ module: readFileSync(new URL('../wasm/postfiat_wallet_wasm_bg.wasm', import.meta.url)) });
  const suite = unwrap ? ml_dsa87 : ml_dsa65;
  const keys = Array.from({ length: 4 }, () => suite.keygen());
  const validators = keys.map((k, i) => ({
    validator_id: 'v' + i, public_key_hex: hex(k.publicKey), algorithm_id: unwrap ? 'ML-DSA-87' : 'ML-DSA-65',
  }));
  const committee = { ...network, schema: 'postfiat-fastpay-recovery-committee-v2', committee_epoch: 7,
    validators, quorum: 3, valid_from_height: 1, new_orders_through_height: 200 };
  committee.registry_root = registryRoot(committee);
  const operation = unwrap ? 'unwrap' : 'transfer';
  const order = {
    domain: { ...network, schema: 'postfiat-owned-certificate-domain-v3', registry_id: committee.registry_root },
    recovery: { schema: 'postfiat-fastpay-order-recovery-v1', committee_epoch: 7, valid_from_height: 90,
      expires_at_height: 110, recovery_closes_at_height: 120, lock_id: '', ...(unwrap ? { owner_key_epoch: 1 } : {}) },
    inputs: [{ id: '01'.repeat(48), version: 1 }], fee: 1, nonce: 33, memos: [],
    ...(unwrap ? { to_address: 'pf' + '2'.repeat(40), amount: 2, asset: 'PFT' }
      : { outputs: [{ owner_pubkey_hex: validators[0].public_key_hex, value: 2, asset: 'PFT' }] }),
  };
  const lock_id = order.recovery.lock_id = wasm[`wallet_fastpay_${operation}_lock_id`](JSON.stringify(order));
  const order_digest = createHash('sha3-384').update(`postfiat.fastpay.${operation}-order.v3\0`)
    .update(signingBytes(order, unwrap)).digest('hex');
  const signed_order = { operation, signed_order: { order, owner_pubkey_hex: 'owner', owner_signature_hex: 'fixture' } };
  const certificate = { ...signed_order.signed_order, votes: [] };
  function answer(index, outcome, overrides = {}) {
    const validator_id = validators[index].validator_id;
    const status = {
      ...network, schema: 'postfiat-fastpay-fence-status-v2', committee_epoch: 7,
      registry_root: committee.registry_root, lock_id, validator_id, operation,
      decision: outcome === 'confirmed' ? { confirmed: { order_digest, certificate_digest: 'ab'.repeat(48) } } : outcome,
      fence_digest: 'ef'.repeat(48), anchored_at_or_before_height: 96 + index, observed_height: 100 + index,
      ...overrides,
    };
    status.signature_hex = hex(suite.sign(fenceStatusBytes(status), keys[index].secretKey, {
      context: Buffer.from('postfiat-l1-v2/fastpay-fence-status/v2'),
    }));
    return { validator_id, ok: true, status };
  }
  const response = answers => ({ ok: true, result: { schema: 'postfiat-proxy-fastpay-fence-statuses-v1', lock_id, answers } });
  return { committee, signed_order, certificate, answer, response };
}
