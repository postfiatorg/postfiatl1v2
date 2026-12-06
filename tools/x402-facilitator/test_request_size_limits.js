'use strict';

const assert = require('node:assert/strict');
const { encodeApplyFastRequestFrame, encodeApplyFullRequestFrame, encodeSignRequestFrame } = require('./fastpay-rpc-v2');

const id = '00'.repeat(48);
const recovery = { schema: 'v1', committee_epoch: 1, valid_from_height: 1,
  expires_at_height: 2, recovery_closes_at_height: 3, lock_id: id };
const order = { domain: { schema: 'v2', chain_id: 'fixture', genesis_hash: id,
  protocol_version: 1, registry_id: id }, recovery, inputs: [], outputs: [], nonce: 1, fee: 1 };
const signed = { order, owner_pubkey_hex: 'aa'.repeat(2592), owner_signature_hex: 'ab'.repeat(37500) };
const votes = Array.from({ length: 128 }, (_, index) => ({
  validator_id: 'member-' + index, signature_hex: 'cd'.repeat(3309)
}));
const request = { requestId: 1, validatorId: 'member-0' };
const fast = { ...request, lockId: id, votes };
const certificate = { ...signed, votes };
const legacy = encodeSignRequestFrame({ ...request, signedOrder: signed });
order.recovery.owner_key_epoch = 1;
const root = encodeSignRequestFrame({ ...request, signedOrder: signed });
assert.equal(root.length, legacy.length + 2);
assert.notDeepEqual(root, legacy);
assert(encodeApplyFullRequestFrame({ ...request, certificate }).length > 65536);
assert(encodeApplyFastRequestFrame({ ...fast, ownerKeyEpoch: 1 }).length > 65536);
assert.throws(() => encodeApplyFastRequestFrame(fast), /exceeds cap/);
delete order.recovery.owner_key_epoch;
assert.throws(() => encodeApplyFullRequestFrame({ ...request, certificate }), /exceeds cap/);
