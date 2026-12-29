'use strict';

const assert = require('node:assert/strict');
const { createHash, randomBytes } = require('node:crypto');
const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const { signingBytes, transferContext, unwrapContext, verifyUnwrap, ackBytes, ackContext, verifyTransfer } = require('../fastpay-verification');
const hex = bytes => Buffer.from(bytes).toString('hex');

// FastPayRecoveryCommitteeV1::computed_root, needed by the wallet filing encoder.
function registryRoot(roster) {
  const domain = 'postfiat.fastpay.recovery-committee.root.v2\0';
  const hash = createHash('sha3-384').update(domain).update(domain);
  const u64 = n => {
    const bytes = Buffer.alloc(8);
    bytes.writeBigUInt64BE(BigInt(n));
    hash.update(bytes);
  };
  const text = value => { u64(Buffer.byteLength(value)); hash.update(value); };
  text(roster.chain_id);
  text(roster.genesis_hash);
  const protocol = Buffer.alloc(4);
  protocol.writeUInt32BE(roster.protocol_version);
  hash.update(protocol);
  u64(roster.committee_epoch);
  u64(roster.valid_from_height);
  u64(roster.new_orders_through_height);
  u64(roster.validators.length);
  for (const v of roster.validators) {
    text(v.validator_id);
    text(v.algorithm_id);
    text(v.public_key_hex);
  }
  return hash.digest('hex');
}

module.exports = async function fixture(root = true, size = 6, { recoveryFiling = false, unwrap = false, close = 22, nonce = 33, committeeKeys, epoch = 1 } = {}) {
  const wasm = await import('../../wallet-extension/wasm/postfiat_wallet_wasm.js');
  wasm.initSync({ module: readFileSync(join(__dirname, '../../wallet-extension/wasm/postfiat_wallet_wasm_bg.wasm')) });
  const suites = await import('@noble/post-quantum/ml-dsa.js');
  const suite = root ? suites.ml_dsa87 : suites.ml_dsa65;
  const keys = committeeKeys || Array.from({ length: size }, () => suite.keygen());
  const validators = keys.map(({ publicKey }, i) => ({ validator_id: 'v' + i, public_key_hex: hex(publicKey) }));
  const chain = { chain_id: 'fixture', genesis_hash: 'ab'.repeat(48), protocol_version: 1 };
  const quorum = Math.floor(size * 2 / 3) + 1;
  const roster = { ...chain, validators, committee_epoch: epoch, registry_root: 'cc'.repeat(48), quorum,
    valid_from_height: 1, new_orders_through_height: 100 };
  if (recoveryFiling) {
    roster.schema = 'postfiat-fastpay-recovery-committee-v2';
    for (const v of validators) v.algorithm_id = root ? 'ML-DSA-87' : 'ML-DSA-65';
    roster.registry_root = registryRoot(roster);
  }
  const domain = { ...chain, schema: 'postfiat-owned-certificate-domain-v3', registry_id: roster.registry_root };
  const wallet = wasm.root_wallet_keygen(chain.chain_id, chain.genesis_hash, 1, hex(randomBytes(32)), hex(randomBytes(32)));
  const owner = suite.keygen();
  const owner_pubkey_hex = root ? wallet.everyday_public_key_hex : hex(owner.publicKey);
  const order = { domain, recovery: { schema: 'postfiat-fastpay-order-recovery-v1',
    ...(root && { owner_key_epoch: 1 }), committee_epoch: epoch, valid_from_height: 2,
    expires_at_height: 12, recovery_closes_at_height: close, lock_id: '00'.repeat(48) },
    inputs: [{ id: '01'.repeat(48), version: 1 }],
    outputs: [{ owner_pubkey_hex: validators[0].public_key_hex, value: 2, asset: 'PFT' },
      { owner_pubkey_hex, value: 3, asset: 'PFT' }], memos: [], fee: 1, nonce };
  if (unwrap) {
    delete order.outputs;
    Object.assign(order, { to_address: 'rDestination', amount: 2, asset: 'PFT' });
  }
  const context = unwrap ? unwrapContext : transferContext;
  const operation = unwrap ? 'unwrap' : 'transfer';
  const id = order.recovery.lock_id = wasm[`wallet_fastpay_${operation}_lock_id`](JSON.stringify(order));
  const bytes = signingBytes(order, unwrap);
  const sign = (key, msg, context) => hex(suite.sign(msg, key.secretKey, { context }));
  const signed = root ? wasm.root_wallet_sign_everyday_tx(wallet.everyday_backup_json, 1n,
    `fastpay-${operation}`, JSON.stringify(order)) : { order, owner_pubkey_hex,
    owner_signature_hex: sign(owner, bytes, context) };
  const votes = validators.map(({ validator_id }, i) => ({
    validator_id, signature_hex: sign(keys[i], bytes, context),
  }));
  const cert = { ...signed, votes: votes.slice(0, quorum) };
  const proof = await (unwrap ? verifyUnwrap : verifyTransfer)(cert, { roster });
  const certificate_digest = wasm[`wallet_fastpay_${operation}_certificate_digest`](JSON.stringify(cert));
  assert.equal(proof.certificateDigest, certificate_digest);
  const acks = validators.map(({ validator_id }, i) => {
    const a = { schema: 'postfiat-fastpay-apply-ack-v1', domain, validator_id, committee_epoch: epoch,
      lock_id: id, order_digest: proof.orderDigest, certificate_digest, terminal_state_digest: 'ef'.repeat(48) };
    a.signature_hex = sign(keys[i], ackBytes(a), ackContext);
    assert(proof.validAck(a));
    assert(wasm.wallet_verify_fastpay_apply_ack(JSON.stringify(a), validators[i].public_key_hex));
    return a;
  });
  // Produce the signed response of a validator, including explicit nulls.
  function fence(i, height, decision, overrides = {}) {
    const { fenceStatusBytes } = require('../fastpay-verification');
    const terminal = decision !== null;
    const { order_digest } = acks[i];
    const status = {
      schema: 'postfiat-fastpay-fence-status-v2', ...chain, committee_epoch: roster.committee_epoch,
      registry_root: roster.registry_root, lock_id: id, decision: decision === 'confirmed'
        ? { confirmed: { order_digest, certificate_digest } } : decision,
      operation: terminal ? operation : null, fence_digest: terminal ? acks[i].terminal_state_digest : null,
      anchored_at_or_before_height: terminal ? 10 + i : null, observed_height: height,
      validator_id: validators[i].validator_id, ...overrides,
    };
    status.signature_hex = sign(keys[i], fenceStatusBytes(status), Buffer.from('postfiat-l1-v2/fastpay-fence-status/v2'));
    return status;
  }
  return { fence, make: options => fixture(root, size, { recoveryFiling, committeeKeys: keys, ...options }),
    roster, signed, votes, acks, cert, id, quorum, certificate_digest,
    members: new Map(validators.map(v => [v.validator_id, v.public_key_hex])) };
};
