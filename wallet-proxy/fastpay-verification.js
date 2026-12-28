'use strict';

// Signing bytes are independent of the protobuf transport. Keep in sync with
// types/fastpay_recovery_types.rs and execution/owned_transfer_recovery.rs.
const { createHash } = require('node:crypto');
const transferContext = Buffer.from('postfiat-l1-v2/owned-transfer/v3');
const unwrapContext = Buffer.from('postfiat-l1-v2/owned-unwrap/v3');
const fenceContext = Buffer.from('postfiat-l1-v2/fastpay-fence-status/v2');
const ackContext = Buffer.from('postfiat-l1-v2/fastpay-apply-ack/v1');
const digest = (domain, bytes) => createHash('sha3-384').update(domain + '\0').update(bytes).digest('hex');
const hash = s => typeof s === 'string' && /^[0-9a-f]{96}$/.test(s);

function integer(n, width = 8) {
  if (typeof n !== 'bigint' && !Number.isSafeInteger(n)) throw Error('invalid FastPay integer');
  const b = Buffer.alloc(width);
  if (width === 8) b.writeBigUInt64LE(BigInt(n));
  else b.writeUInt32LE(n);
  return b;
}

function text(value) {
  if (typeof value !== 'string' && !Buffer.isBuffer(value)) throw Error('invalid FastPay text');
  const bytes = Buffer.from(value);
  return Buffer.concat([integer(bytes.length), bytes]);
}

function signingBytes(o, unwrap = false) {
  const operation = unwrap ? 'unwrap' : 'transfer';
  const d = o.domain, r = o.recovery, memos = o.memos ?? [];
  const preimage = Buffer.concat([
    Buffer.from(`postfiat.fastpay.${operation}-lock-preimage.v1\0`),
    text(d.schema), text(d.chain_id), text(d.genesis_hash), integer(d.protocol_version, 4), text(d.registry_id),
    integer(r.committee_epoch), integer(r.valid_from_height), integer(r.expires_at_height),
    integer(r.recovery_closes_at_height), integer(o.inputs.length),
    ...o.inputs.flatMap(i => [text(i.id), integer(i.version)]),
    ...(unwrap ? [text(o.to_address), integer(o.amount), text(o.asset)]
      : [integer(o.outputs.length), ...o.outputs.flatMap(x => [text(x.owner_pubkey_hex), integer(x.value), text(x.asset)])]),
    integer(o.fee), integer(o.nonce), integer(memos.length),
    ...memos.flatMap(m => [text(m.memo_type ?? ''), text(m.memo_format ?? ''), text(m.memo_data ?? '')]),
    ...(r.owner_key_epoch == null ? [] : [Buffer.from('postfiat.fastpay.owner-epoch.v1\0'), integer(r.owner_key_epoch)]),
  ]);
  if (digest('postfiat.fastpay.lock-id.v1', preimage) !== r.lock_id) throw Error('invalid FastPay lock');
  return Buffer.concat([Buffer.from(`postfiat.owned-${operation}.v3\0`), text(preimage), text(r.lock_id)]);
}

function ackBytes(a) {
  const d = a.domain;
  return Buffer.concat([Buffer.from('postfiat.fastpay.apply-ack.v1\0'),
    ...[a.schema, d.schema, d.chain_id, d.genesis_hash, d.registry_id, a.lock_id, a.order_digest,
      a.certificate_digest, a.terminal_state_digest, a.validator_id].map(text),
    integer(d.protocol_version, 4), integer(a.committee_epoch)]);
}

// FastPayFenceStatusV2 and FastPayRecoveryCommitteeV1 use big-endian
// integers and byte lengths, unlike the order and apply encodings above.
const be = (n, width) => integer(n, width).reverse();
const commitText = value => Buffer.concat([be(Buffer.byteLength(value)), Buffer.from(value)]);

function validFenceCommittee(group) {
  if (!group || !Array.isArray(group.validators) || !group.validators.length
      || group.quorum !== Math.floor(2 * group.validators.length / 3) + 1
      || new Set(group.validators.map(v => v.public_key_hex)).size !== group.validators.length) return false;
  const v2 = group.schema === 'postfiat-fastpay-recovery-committee-v2';
  if ((!v2 && group.schema !== 'postfiat-fastpay-recovery-committee-v1')
      || !group.chain_id || group.valid_from_height <= 0
      || group.new_orders_through_height < group.valid_from_height) return false;
  const domain = 'postfiat.fastpay.recovery-committee.root.' + (v2 ? 'v2' : 'v1');
  const parts = [Buffer.from(domain + '\0'), commitText(group.chain_id), commitText(group.genesis_hash),
    be(group.protocol_version, 4), be(group.committee_epoch)];
  if (v2) parts.push(be(group.valid_from_height), be(group.new_orders_through_height));
  parts.push(be(group.validators.length));
  let previous = Buffer.alloc(0);
  for (const v of group.validators) {
    const id = Buffer.from(v.validator_id);
    const root = v.public_key_hex.length === 2592 * 2;
    if (id.length > 255 || Buffer.compare(previous, id) >= 0 || (root && !v2)
        || (!root && v.public_key_hex.length !== 1952 * 2)
        || v.algorithm_id !== (root ? 'ML-DSA-87' : 'ML-DSA-65')) return false;
    previous = id;
    parts.push(commitText(v.validator_id), commitText(v.algorithm_id), commitText(v.public_key_hex));
  }
  return digest(domain, Buffer.concat(parts)) === group.registry_root;
}

function fenceStatusBytes(s) {
  const confirmed = s.decision?.confirmed;
  const present = s.decision !== null;
  return Buffer.concat([
    Buffer.from('postfiat.fastpay.fence-status.v2\0'),
    commitText(s.schema), commitText(s.chain_id), commitText(s.genesis_hash),
    be(s.protocol_version, 4), be(s.committee_epoch), commitText(s.registry_root), commitText(s.lock_id),
    Buffer.from([confirmed ? 1 : present ? 2 : 0]),
    ...(confirmed ? [commitText(confirmed.order_digest), commitText(confirmed.certificate_digest)] : []),
    Buffer.from([s.operation === 'transfer' ? 1 : s.operation === 'unwrap' ? 2 : 0, present ? 1 : 0]),
    ...(present ? [commitText(s.fence_digest), Buffer.from([1]), be(s.anchored_at_or_before_height)] : [Buffer.from([0])]),
    be(s.observed_height), commitText(s.validator_id),
  ]);
}

const fenceFields = ['schema', 'chain_id', 'genesis_hash', 'protocol_version', 'committee_epoch',
  'registry_root', 'lock_id', 'decision', 'operation', 'fence_digest', 'anchored_at_or_before_height',
  'observed_height', 'validator_id', 'signature_hex'];

function verify(dsa, key, signature, bytes, context) {
  if (typeof key !== 'string' || typeof signature !== 'string'
      || !/^[0-9a-f]+$/.test(key) || !/^[0-9a-f]+$/.test(signature)
      || key.length % 2 || signature.length % 2) return false;
  const suite = key.length === 1952 * 2 ? dsa.ml_dsa65 : dsa.ml_dsa87;
  return suite.verify(Buffer.from(signature, 'hex'), bytes, Buffer.from(key, 'hex'), { context });
}

async function voteVerifier(order, members) {
  const dsa = await import('@noble/post-quantum/ml-dsa.js');
  const bytes = signingBytes(order);
  return vote => verify(dsa, members.get(vote.validator_id), vote.signature_hex, bytes, transferContext);
}

function checkFields(value, allowed) {
  if (!value || typeof value !== 'object' || Array.isArray(value)
      || Object.keys(value).some(k => !allowed.includes(k))) throw Error('invalid FastPay fields');
}

function verifyTransfer(cert, committee) {
  return verifyCertificate(cert, committee, false);
}

function verifyUnwrap(cert, committee) {
  return verifyCertificate(cert, committee, true);
}

async function verifyCertificate(cert, committee, unwrap) {
  const context = unwrap ? unwrapContext : transferContext;
  const dsa = await import('@noble/post-quantum/ml-dsa.js');
  const { order: o, votes, owner_pubkey_hex: owner, owner_signature_hex: signature } = cert;
  const d = o.domain, r = o.recovery, group = committee.roster;
  if (!group || group.chain_id !== d.chain_id || group.genesis_hash !== d.genesis_hash
      || group.protocol_version !== d.protocol_version || group.registry_root !== d.registry_id
      || group.committee_epoch !== r.committee_epoch || !hash(d.genesis_hash) || !hash(d.registry_id)
      || d.schema !== 'postfiat-owned-certificate-domain-v3' || r.schema !== 'postfiat-fastpay-order-recovery-v1'
      || !o.inputs?.length || (!unwrap && !o.outputs?.length) || !Array.isArray(votes)
      || votes.length < group.quorum || votes.length > group.validators.length
      || group.quorum !== Math.floor(2 * group.validators.length / 3) + 1) throw Error('invalid FastPay committee or order');
  checkFields(cert, ['order', 'votes', 'owner_pubkey_hex', 'owner_signature_hex']);
  checkFields(o, ['domain', 'recovery', 'inputs', ...(unwrap ? ['to_address', 'amount', 'asset'] : ['outputs']), 'fee', 'nonce', 'memos']);
  checkFields(d, ['schema', 'chain_id', 'genesis_hash', 'registry_id', 'protocol_version']);
  checkFields(r, ['schema', 'owner_key_epoch', 'committee_epoch', 'valid_from_height', 'expires_at_height',
    'recovery_closes_at_height', 'lock_id']);
  if (!Array.isArray(o.inputs) || (!unwrap && !Array.isArray(o.outputs)) || (o.memos !== undefined && !Array.isArray(o.memos))
      || r.valid_from_height < group.valid_from_height || r.valid_from_height > group.new_orders_through_height
      || r.expires_at_height < r.valid_from_height || r.recovery_closes_at_height <= r.expires_at_height) {
    throw Error('invalid FastPay order shape or window');
  }
  for (const i of o.inputs) checkFields(i, ['id', 'version']);
  for (const x of o.outputs ?? []) checkFields(x, ['owner_pubkey_hex', 'value', 'asset']);
  for (const m of o.memos ?? []) checkFields(m, ['memo_type', 'memo_format', 'memo_data']);
  for (const v of votes) checkFields(v, ['validator_id', 'signature_hex']);
  const keys = new Map(group.validators.map(v => [v.validator_id, v.public_key_hex]));
  const root = group.validators[0].public_key_hex?.length === 2592 * 2;
  if (keys.size !== group.validators.length || new Set(keys.values()).size !== keys.size
      || group.validators.some(v => v.public_key_hex?.length !== (root ? 2592 : 1952) * 2
        || (v.algorithm_id && v.algorithm_id !== (root ? 'ML-DSA-87' : 'ML-DSA-65')))) {
    throw Error('invalid FastPay committee keys');
  }
  const bytes = signingBytes(o, unwrap);
  let ownerContext = context, ownerBytes = bytes, ownerKey = owner;
  if (root) {
    if (!r.owner_key_epoch) throw Error('missing FastPay owner epoch');
    ownerContext = Buffer.concat([Buffer.from('postfiat.account.everyday.v1/'),
      integer(r.owner_key_epoch).reverse(), context]);
    if (owner.length === (2592 + 39) * 2 && owner.startsWith('50464f424a0101')) {
      const descriptor = Buffer.from(owner, 'hex');
      ownerKey = owner.slice(78);
      ownerBytes = Buffer.concat([Buffer.from('postfiat.fastpay.object-owner.v1\0'),
        integer(descriptor.length, 4).reverse(), descriptor, bytes]);
    }
  }
  if (ownerKey.length !== (root ? 2592 : 1952) * 2
      || !verify(dsa, ownerKey, signature, ownerBytes, ownerContext)) throw Error('invalid FastPay owner');
  const seen = new Set();
  for (const v of votes) {
    if (seen.has(v.validator_id) || !verify(dsa, keys.get(v.validator_id), v.signature_hex, bytes, context)) {
      throw Error('invalid or duplicate FastPay vote');
    }
    seen.add(v.validator_id);
  }
  const sorted = [...votes].sort((a, b) => Buffer.compare(Buffer.from(a.validator_id), Buffer.from(b.validator_id)));
  const certificateDigest = digest('postfiat.fastpay.certificate.v1', Buffer.concat([
    bytes, text(owner), text(signature), integer(sorted.length),
    ...sorted.flatMap(v => [text(v.validator_id), text(v.signature_hex)]),
  ]));
  const orderDigest = digest(unwrap ? 'postfiat.fastpay.unwrap-order.v3' : 'postfiat.fastpay.transfer-order.v3', bytes);
  return transferProof(dsa, keys, { certificateDigest, orderDigest, domain: d, recovery: r });
}

function transferProof(dsa, keys, { certificateDigest, orderDigest, recovery: r, domain: d }) {
  return {
    certificateDigest, orderDigest,
    validFence(s, operation, tip, active) {
      try {
        checkFields(s, fenceFields);
        if (Object.keys(s).length !== fenceFields.length || s.schema !== 'postfiat-fastpay-fence-status-v2'
            || s.chain_id !== d.chain_id || s.genesis_hash !== d.genesis_hash || s.protocol_version !== d.protocol_version
            || s.lock_id !== r.lock_id || s.observed_height < tip) return false;
        let key;
        if (s.decision === null) {
          // The node signs absence with the committee active at observation.
          if (!active || s.committee_epoch !== active.committee_epoch || s.registry_root !== active.registry_root
              || s.chain_id !== active.chain_id || s.genesis_hash !== active.genesis_hash
              || s.protocol_version !== active.protocol_version
              || s.observed_height < active.valid_from_height || s.observed_height > active.new_orders_through_height
              || s.operation !== null || s.fence_digest !== null || s.anchored_at_or_before_height !== null) return false;
          key = active.validators.find(v => v.validator_id === s.validator_id)?.public_key_hex;
        } else {
          if (s.committee_epoch !== r.committee_epoch || s.registry_root !== d.registry_id
              || s.operation !== operation || !hash(s.fence_digest)
              || s.anchored_at_or_before_height <= 0 || s.anchored_at_or_before_height > s.observed_height) return false;
          key = keys.get(s.validator_id);
          if (s.decision !== 'cancelled') {
            checkFields(s.decision, ['confirmed']);
            checkFields(s.decision.confirmed, ['order_digest', 'certificate_digest']);
            if (s.decision.confirmed.order_digest !== orderDigest
                || !hash(s.decision.confirmed.certificate_digest)) return false;
          }
        }
        return verify(dsa, key, s.signature_hex, fenceStatusBytes(s), fenceContext);
      } catch { return false; }
    },
    validAck(a) {
      try {
        return a.schema === 'postfiat-fastpay-apply-ack-v1' && a.lock_id === r.lock_id
          && a.order_digest === orderDigest && a.certificate_digest === certificateDigest
          && a.committee_epoch === r.committee_epoch && hash(a.terminal_state_digest)
          && ['schema', 'chain_id', 'genesis_hash', 'protocol_version', 'registry_id'].every(k => a.domain[k] === d[k])
          && verify(dsa, keys.get(a.validator_id), a.signature_hex, ackBytes(a), ackContext);
      } catch { return false; }
    },
  };
}

module.exports = { validFenceCommittee, fenceStatusBytes, verifyUnwrap, unwrapContext, verifyTransfer, transferProof, voteVerifier, ackBytes, signingBytes, transferContext, ackContext };
