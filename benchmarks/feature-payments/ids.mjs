// The wallet signs but does not export the receipt IDs. Derive them before
// sending, even if the proxy never returns a transaction ID. See tx_hashing.rs,
// root_accounts/address.rs, transactions_mempool_receipts.rs and fastswap_types.rs.
import { createHash } from 'node:crypto';

function numberBytes(value, length) {
  const b = Buffer.alloc(length);
  b.writeUIntBE(value, 0, length);
  return b;
}

function u64(value) {
  const b = Buffer.alloc(8);
  b.writeBigUInt64BE(BigInt(value));
  return b;
}

function variable(value) {
  const bytes = Buffer.from(value);
  return Buffer.concat([numberBytes(bytes.length, 4), bytes]);
}

function intent(body) {
  return createHash('sha3-384').update('\x09postfiat.tx-intent.v2').update(variable(body)).digest('hex');
}

function everyday(algorithm, epoch, body) {
  const metadata = Buffer.concat([Buffer.from('postfiat.everyday.intent.v2\0\0'), u64(epoch)]);
  return intent(Buffer.concat([metadata, Buffer.from(algorithm + '\0'), body,
    ...(epoch === 1 ? [] : [metadata])]));
}

function fields(unsigned, keys) {
  const header = ['chain_id', 'genesis_hash', 'protocol_version', 'address_namespace',
    'transaction_kind', 'signature_algorithm_id'];
  return [...header, ...keys].map(k => k + '=' + unsigned[k] + '\n').join('');
}

export function appointmentId({ unsigned }) {
  // Root intents omit the consent witness.
  return intent('postfiat.asset_transaction.v1\n' + fields(unsigned, [
    'source', 'fee', 'sequence', 'operation', 'account', 'epoch', 'everyday_public_key_base64',
  ]) + 'consent_signature_base64=\n');
}

export function transferId({ unsigned, algorithm_id }, epoch) {
  const body = 'postfiat.transfer.v1\n' + fields(unsigned, ['from', 'to', 'amount', 'fee', 'sequence']);
  return everyday(algorithm_id, epoch, Buffer.from(body));
}

export function depositId({ operation }, epoch) {
  const { deposit: d, algorithm_id } = operation.signed;
  return everyday(algorithm_id, epoch, Buffer.concat([
    Buffer.from('PFOWNEDDEPOSIT'), variable(d.domain.chain_id), Buffer.from(d.domain.genesis_hash),
    numberBytes(d.domain.protocol_version, 4), variable(d.source_address), variable(d.source_pubkey),
    u64(d.sequence), u64(d.fee_pft), variable(d.destination_owner_pubkey), variable(d.asset),
    u64(d.amount_atoms), u64(d.valid_through_height), Buffer.from(d.nonce),
  ]));
}
