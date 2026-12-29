// Wire encodings from crates/types/src/fastpay_recovery_types.rs. Committee
// commitments and v2 fence answers are big endian. Orders are little endian.
import { ml_dsa65, ml_dsa87 } from '@noble/post-quantum/ml-dsa.js';
import { sha3_384 } from '@noble/hashes/sha3.js';
import { bytesToHex, concatBytes, hexToBytes, utf8ToBytes } from '@noble/hashes/utils.js';
import { assertWalletNetwork } from './utils.js';

const context = utf8ToBytes('postfiat-l1-v2/fastpay-fence-status/v2');
const hash = value => typeof value === 'string' && /^[0-9a-f]{96}$/.test(value);
const tag = name => utf8ToBytes(name + '\0');
const digest = (name, ...parts) => bytesToHex(sha3_384(concatBytes(tag(name), ...parts)));

function uint(value, littleEndian = false, width = 8) {
  if (!(typeof value === 'bigint' || Number.isSafeInteger(value)
    || (typeof value === 'string' && /^(0|[1-9][0-9]{0,19})$/.test(value)))
    || value < 0 || BigInt(value) >= (1n << BigInt(width * 8))) throw Error('Invalid FastPay integer');
  const bytes = new Uint8Array(width);
  const view = new DataView(bytes.buffer);
  if (width === 4) view.setUint32(0, Number(value), littleEndian);
  else view.setBigUint64(0, BigInt(value), littleEndian);
  return bytes;
}

function text(value, littleEndian = false) {
  const bytes = utf8ToBytes(value);
  return concatBytes(uint(bytes.length, littleEndian), bytes);
}

function orderDigest(order, operation) {
  const { domain: d, recovery: r, memos = [] } = order;
  const le = n => uint(n, true);
  const field = s => text(s, true);
  const preimage = concatBytes(
    tag(`postfiat.fastpay.${operation}-lock-preimage.v1`),
    field(d.schema), field(d.chain_id), field(d.genesis_hash), uint(d.protocol_version, true, 4), field(d.registry_id),
    le(r.committee_epoch), le(r.valid_from_height), le(r.expires_at_height), le(r.recovery_closes_at_height),
    le(order.inputs.length), ...order.inputs.flatMap(i => [field(i.id), le(i.version)]),
    ...(operation === 'unwrap' ? [field(order.to_address), le(order.amount), field(order.asset)]
      : [le(order.outputs.length), ...order.outputs.flatMap(o => [field(o.owner_pubkey_hex), le(o.value), field(o.asset)])]),
    le(order.fee), le(order.nonce), le(memos.length),
    ...memos.flatMap(m => [field(m.memo_type ?? ''), field(m.memo_format ?? ''), field(m.memo_data ?? '')]),
    ...(r.owner_key_epoch == null ? [] : [tag('postfiat.fastpay.owner-epoch.v1'), le(r.owner_key_epoch)]),
  );
  if (digest('postfiat.fastpay.lock-id.v1', preimage) !== r.lock_id) throw Error('Wrong FastPay lock');
  return digest(`postfiat.fastpay.${operation}-order.v3`, tag(`postfiat.owned-${operation}.v3`),
    le(preimage.length), preimage, field(r.lock_id));
}

// The returned roster is untrusted until its canonical root matches the
// registry pinned in the locally signed order. The quorum is derived separately.
function committeeKeys(c, { domain, recovery }, suite) {
  const v2 = c.schema === 'postfiat-fastpay-recovery-committee-v2';
  if ((!v2 && c.schema !== 'postfiat-fastpay-recovery-committee-v1') || (!v2 && suite === ml_dsa87)
    || c.chain_id !== domain.chain_id || c.genesis_hash !== domain.genesis_hash
    || c.protocol_version !== domain.protocol_version || c.registry_root !== domain.registry_id
    || c.committee_epoch !== recovery.committee_epoch || !(c.valid_from_height > 0)
    || !(c.valid_from_height <= recovery.valid_from_height && recovery.valid_from_height <= c.new_orders_through_height)
    || !Array.isArray(c.validators) || c.validators.length < 4 || c.validators.length > 128
    || c.quorum !== Math.floor(c.validators.length * 2 / 3) + 1) return null;

  const name = 'postfiat.fastpay.recovery-committee.root.' + (v2 ? 'v2' : 'v1');
  const parts = [tag(name), text(c.chain_id), text(c.genesis_hash), uint(c.protocol_version, false, 4),
    uint(c.committee_epoch), ...(v2 ? [uint(c.valid_from_height), uint(c.new_orders_through_height)] : []),
    uint(c.validators.length)];
  const keys = new Map();
  const unique = new Set();
  let previous = '';
  for (const { validator_id: id, algorithm_id: algorithm, public_key_hex: key } of c.validators) {
    const encodedId = utf8ToBytes(id);
    const sortKey = bytesToHex(encodedId);
    if (sortKey <= previous || encodedId.length > 255 || unique.has(key)
      || algorithm !== (suite === ml_dsa87 ? 'ML-DSA-87' : 'ML-DSA-65')
      || key.length !== suite.lengths.publicKey * 2 || !/^[0-9a-f]+$/.test(key)) return null;
    previous = sortKey;
    unique.add(key);
    keys.set(id, hexToBytes(key));
    parts.push(text(id), text(algorithm), text(key));
  }
  return digest(name, ...parts) === c.registry_root ? keys : null;
}

const signedFields = ['schema', 'chain_id', 'genesis_hash', 'protocol_version', 'committee_epoch',
  'registry_root', 'lock_id', 'decision', 'operation', 'fence_digest', 'anchored_at_or_before_height',
  'observed_height', 'validator_id', 'signature_hex'];

function exactFields(obj, fields) {
  return obj && Object.keys(obj).length === fields.length && fields.every(key => Object.hasOwn(obj, key));
}

function terminalBytes(s, confirmed) {
  return concatBytes(
    tag('postfiat.fastpay.fence-status.v2'), text(s.schema), text(s.chain_id), text(s.genesis_hash),
    uint(s.protocol_version, false, 4), uint(s.committee_epoch), text(s.registry_root), text(s.lock_id),
    Uint8Array.of(confirmed ? 1 : 2),
    ...(confirmed ? [text(confirmed.order_digest), text(confirmed.certificate_digest)] : []),
    Uint8Array.of(s.operation === 'transfer' ? 1 : 2, 1), text(s.fence_digest),
    Uint8Array.of(1), uint(s.anchored_at_or_before_height), uint(s.observed_height), text(s.validator_id),
  );
}

export function verifyFastPayFence(signedOrder, committee, response, tip) {
  const { operation, signed_order: { order } } = signedOrder;
  const { domain, recovery } = order;
  const { lock_id } = recovery;
  const result = response?.result;
  if (response?.ok !== true || result?.schema !== 'postfiat-proxy-fastpay-fence-statuses-v1'
    || result.lock_id !== lock_id || !Array.isArray(result.answers) || !Number.isSafeInteger(tip) || tip < 0
    || operation !== (Object.hasOwn(order, 'to_address') ? 'unwrap' : 'transfer')
    || domain?.schema !== 'postfiat-owned-certificate-domain-v3') return null;
  assertWalletNetwork(domain);
  const suite = recovery.owner_key_epoch == null ? ml_dsa65 : ml_dsa87;
  const keys = committeeKeys(committee, order, suite);
  if (!keys) return null;
  const expectedOrder = orderDigest(order, operation);
  const groups = new Map();
  for (const row of result.answers) {
    const s = row?.status;
    const key = keys.get(row?.validator_id);
    if (row?.ok !== true || !key || !exactFields(s, signedFields)
      || s.schema !== 'postfiat-fastpay-fence-status-v2' || s.validator_id !== row.validator_id
      || s.chain_id !== domain.chain_id || s.genesis_hash !== domain.genesis_hash
      || s.protocol_version !== domain.protocol_version || s.committee_epoch !== recovery.committee_epoch
      || s.registry_root !== domain.registry_id || s.lock_id !== lock_id || s.operation !== operation
      || !hash(s.fence_digest) || !Number.isSafeInteger(s.observed_height) || s.observed_height < tip
      || !Number.isSafeInteger(s.anchored_at_or_before_height) || s.anchored_at_or_before_height <= 0
      || s.anchored_at_or_before_height > s.observed_height
      || typeof s.signature_hex !== 'string' || s.signature_hex.length !== suite.lengths.signature * 2
      || !/^[0-9a-f]+$/.test(s.signature_hex)) continue;
    const confirmed = s.decision?.confirmed;
    if (s.decision !== 'cancelled' && (!exactFields(s.decision, ['confirmed'])
      || !exactFields(confirmed, ['order_digest', 'certificate_digest'])
      || confirmed.order_digest !== expectedOrder || !hash(confirmed.certificate_digest))) continue;
    // Anchor bounds can differ. The anchored witness may use a different
    // subset of votes from ours, but all signers must agree on that witness.
    const group = s.fence_digest + ':' + (confirmed?.certificate_digest ?? 'cancelled');
    const voters = groups.get(group) ?? new Set();
    if (voters.has(s.validator_id)) continue;
    try {
      if (!suite.verify(hexToBytes(s.signature_hex), terminalBytes(s, confirmed), key, { context })) continue;
    } catch {
      continue;
    }
    groups.set(group, voters);
    voters.add(s.validator_id);
    if (voters.size >= committee.quorum) {
      return Object.freeze({ status: confirmed ? 'confirmed' : 'cancelled', lock_id });
    }
  }
  return null;
}
