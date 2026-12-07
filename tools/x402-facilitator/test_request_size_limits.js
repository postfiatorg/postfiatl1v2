'use strict';

const assert = require('node:assert/strict');
const { encodeApplyFastRequestFrame, encodeApplyFullRequestFrame, encodeSignRequestFrame } = require('./fastpay-rpc-v2');

const id = '00'.repeat(48);
const recovery = { schema: 'v1', committee_epoch: 1, valid_from_height: 1,
  expires_at_height: 2, recovery_closes_at_height: 3, lock_id: id };
const order = { domain: { schema: 'v2', chain_id: 'fixture', genesis_hash: id,
  protocol_version: 1, registry_id: id }, recovery, inputs: [], outputs: [], nonce: 1, fee: 1 };
const signed = { order, owner_pubkey_hex: 'aa'.repeat(2592), owner_signature_hex: 'ab'.repeat(4627) };
const makeVotes = (count) => Array.from({ length: count }, (_, index) => ({
  validator_id: 'member-' + index, signature_hex: 'cd'.repeat(3309)
}));
const votes18 = makeVotes(18);
const votes20 = makeVotes(20);
const votes128 = makeVotes(128);
const request = { requestId: 1, validatorId: 'member-0' };
const legacy = encodeSignRequestFrame({ ...request, signedOrder: signed });
order.recovery.owner_key_epoch = 1;
const root = encodeSignRequestFrame({ ...request, signedOrder: signed });
assert.equal(root.length, legacy.length + 2);
assert.notDeepEqual(root, legacy);
const cert18 = { ...signed, votes: votes18 };
const full18 = encodeApplyFullRequestFrame({ ...request, certificate: cert18 });
assert(full18.length > 65536 && full18.length <= 131072 + 5);
const fast20 = { ...request, lockId: id, votes: votes20 };
const encodedFast20 = encodeApplyFastRequestFrame({ ...fast20, ownerKeyEpoch: 1 });
assert(encodedFast20.length > 65536 && encodedFast20.length <= 131072 + 5);
assert.throws(() => encodeApplyFastRequestFrame(fast20), /exceeds cap/);
delete order.recovery.owner_key_epoch;
assert.throws(() => encodeApplyFullRequestFrame({ ...request, certificate: cert18 }), /exceeds cap/);
const cert128 = { ...signed, votes: votes128 };
const fast128 = { ...request, lockId: id, votes: votes128 };
assert.throws(() => encodeApplyFullRequestFrame({ ...request, certificate: cert128 }), /exceeds cap/);
assert.throws(() => encodeApplyFastRequestFrame(fast128), /exceeds cap/);
order.recovery.owner_key_epoch = 1;
assert.throws(() => encodeApplyFullRequestFrame({ ...request, certificate: cert128 }), /exceeds cap/);
assert.throws(() => encodeApplyFastRequestFrame({ ...fast128, ownerKeyEpoch: 1 }), /exceeds cap/);
