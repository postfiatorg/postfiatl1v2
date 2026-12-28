import { createHash } from 'node:crypto';
import { snapshotQuote } from './quote-review.js';
import { CHAIN_ID, GENESIS_HASH } from './utils.js';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import * as wasm from '../wasm/postfiat_wallet_wasm.js';
import { stringifyRpcJson } from './rpc-client.js';
import { TxBuilder } from './tx-builder.js';

const wasmBytes = readFileSync(
  new URL('../wasm/postfiat_wallet_wasm_bg.wasm', import.meta.url),
);
wasm.initSync({ module: wasmBytes });

test('real WASM parse_rpc_response preserves >2^53 integers as exact BigInt without rounding', () => {
  const responseJson =
    '{"version":"1","id":"wasm-1","ok":true,"result":{' +
    '"balance":100000000000000001,' +
    '"neg":-9007199254740993,' +
    '"safe":42,' +
    '"max_safe":9007199254740991,' +
    '"min_safe":-9007199254740991,' +
    '"above_safe":9007199254740992,' +
    '"below_safe":-9007199254740992,' +
    '"u64_max":18446744073709551615,' +
    '"nested":[{"amount":100000000000000000}]' +
    '},"error":null,"events":[]}';

  const parsed = wasm.parse_rpc_response(responseJson);

  assert.equal(parsed.ok, true);
  assert.equal(parsed.error, null);
  assert.equal(typeof parsed.result.balance, 'bigint');
  assert.equal(parsed.result.balance, 100000000000000001n);
  assert.equal(typeof parsed.result.neg, 'bigint');
  assert.equal(parsed.result.neg, -9007199254740993n);
  assert.equal(typeof parsed.result.safe, 'number');
  assert.equal(parsed.result.safe, 42);
  assert.equal(typeof parsed.result.max_safe, 'number');
  assert.equal(parsed.result.max_safe, 9007199254740991);
  assert.equal(typeof parsed.result.min_safe, 'number');
  assert.equal(parsed.result.min_safe, -9007199254740991);
  assert.equal(typeof parsed.result.above_safe, 'bigint');
  assert.equal(parsed.result.above_safe, 9007199254740992n);
  assert.equal(typeof parsed.result.below_safe, 'bigint');
  assert.equal(parsed.result.below_safe, -9007199254740992n);
  assert.equal(typeof parsed.result.u64_max, 'bigint');
  assert.equal(parsed.result.u64_max, 18446744073709551615n);
  assert.equal(typeof parsed.result.nested[0].amount, 'bigint');
  assert.equal(parsed.result.nested[0].amount, 100000000000000000n);
});

test('real WASM parse_rpc_response preserves error responses', () => {
  const errorJson =
    '{"version":"1","id":"wasm-2","ok":false,"result":null,' +
    '"error":{"code":"bad_sequence","message":"mismatch"},"events":[]}';

  const parsed = wasm.parse_rpc_response(errorJson);

  assert.deepEqual(parsed, {
    ok: false,
    result: null,
    error: {
      code: 'bad_sequence',
      message: 'mismatch',
    },
  });
});

test('real WASM parse_rpc_response defines __proto__ as an own data property without mutating prototype', () => {
  const objectProtoJson =
    '{"version":"1","id":"wasm-proto-1","ok":true,"result":{' +
    '"__proto__":{"spoofed":123,"amount":999}' +
    '},"error":null,"events":[]}';
  const parsedObj = wasm.parse_rpc_response(objectProtoJson);

  assert.equal(Object.getPrototypeOf(parsedObj.result), Object.prototype);
  assert.equal(Object.hasOwn(parsedObj.result, '__proto__'), true);
  assert.equal(parsedObj.result.spoofed, undefined);
  assert.equal(parsedObj.result.amount, undefined);
  const objDesc = Object.getOwnPropertyDescriptor(parsedObj.result, '__proto__');
  assert.equal(objDesc.enumerable, true);
  assert.equal(objDesc.writable, true);
  assert.equal(objDesc.configurable, true);
  assert.equal(objDesc.value.spoofed, 123);
  assert.equal(objDesc.value.amount, 999);

  const nullProtoJson =
    '{"version":"1","id":"wasm-proto-2","ok":true,"result":{' +
    '"__proto__":null' +
    '},"error":null,"events":[]}';
  const parsedNull = wasm.parse_rpc_response(nullProtoJson);

  assert.equal(Object.getPrototypeOf(parsedNull.result), Object.prototype);
  assert.equal(Object.hasOwn(parsedNull.result, '__proto__'), true);
  assert.equal(Object.getOwnPropertyDescriptor(parsedNull.result, '__proto__').value, null);

  const numProtoJson =
    '{"version":"1","id":"wasm-proto-3","ok":true,"result":{' +
    '"__proto__":123' +
    '},"error":null,"events":[]}';
  const parsedNum = wasm.parse_rpc_response(numProtoJson);

  assert.equal(Object.getPrototypeOf(parsedNum.result), Object.prototype);
  assert.equal(Object.hasOwn(parsedNum.result, '__proto__'), true);
  assert.equal(Object.getOwnPropertyDescriptor(parsedNum.result, '__proto__').value, 123);
});

function transferFixture() {
  const chainId = CHAIN_ID;
  const genesisHash = GENESIS_HASH;
  const sender = wasm.wallet_keygen(chainId, '22'.repeat(32), 0);
  const recipient = wasm.wallet_keygen(chainId, '33'.repeat(32), 0);
  const exactAmount = 100000000000000001n;
  const senderBalance = 200000000000000005n;
  const remainingBalance = 100000000000000003n;

  const quoteRpcJson =
    '{"version":"1","id":"wasm-3","ok":true,"result":{' +
    `"chain_id":"${chainId}",` +
    `"genesis_hash":"${genesisHash}",` +
    '"protocol_version":1,' +
    `"from":"${sender.address}",` +
    `"to":"${recipient.address}",` +
    `"amount":${exactAmount.toString()},` +
    '"sequence":1,' +
    '"sequence_source":"account",' +
    `"sender_balance":${senderBalance.toString()},` +
    '"sender_sequence":1,' +
    '"mempool_pending_for_sender":0,' +
    '"recipient_exists":true,' +
    '"will_create_recipient_account":false,' +
    '"base_transfer_fee":1,' +
    '"state_expansion_fee":0,' +
    '"minimum_fee":1,' +
    '"account_reserve":1000000,' +
    '"transfer_account_creation_fee":0,' +
    '"transfer_fee_byte_quantum":256,' +
    '"transfer_fee_per_quantum":1,' +
    '"transfer_weight_bytes":256,' +
    `"sender_balance_after_amount_and_fee":${remainingBalance.toString()},` +
    '"sender_meets_reserve_after_transfer":true,' +
    `"recipient_balance_after_amount":${exactAmount.toString()},` +
    '"recipient_meets_reserve_after_transfer":true' +
    '},"error":null,"events":[]}';

  const parsedQuote = wasm.parse_rpc_response(quoteRpcJson);
  return { chainId, genesisHash, sender, recipient, exactAmount, senderBalance, remainingBalance, parsedQuote };
}

test('real WASM signing preserves exact 100B+ PFT BigInt amounts through quote parse and sign', () => {
  const { chainId, genesisHash, sender, recipient, exactAmount, senderBalance, remainingBalance, parsedQuote } = transferFixture();
  assert.equal(parsedQuote.ok, true);
  assert.equal(parsedQuote.result.amount, exactAmount);
  assert.equal(parsedQuote.result.sender_balance, senderBalance);
  assert.equal(parsedQuote.result.sender_balance_after_amount_and_fee, remainingBalance);

  const intentJson = stringifyRpcJson({
    from: sender.address,
    to: recipient.address,
    amount: exactAmount,
  });
  const signedFromQuote = wasm.wallet_sign_transfer(
    sender.backup_json,
    stringifyRpcJson(parsedQuote.result),
    intentJson,
  );
  assert.equal(typeof signedFromQuote.unsigned.amount, 'bigint');
  assert.equal(signedFromQuote.unsigned.amount, exactAmount);
  assert.equal(signedFromQuote.unsigned.from, sender.address);
  assert.equal(signedFromQuote.unsigned.to, recipient.address);

  const signedFromFields = wasm.wallet_sign_transfer_fields(
    sender.backup_json,
    stringifyRpcJson({
      chain_id: chainId,
      genesis_hash: genesisHash,
      protocol_version: 1,
      to: recipient.address,
      amount: exactAmount,
      fee: 1,
      sequence: 1,
    }),
  );
  assert.equal(typeof signedFromFields.unsigned.amount, 'bigint');
  assert.equal(signedFromFields.unsigned.amount, exactAmount);
});

test('W5 transfer signing caps the exact fee, including public-key publication', async () => {
  const { sender, parsedQuote } = transferFixture();
  const quote = { ...parsedQuote.result, to: sender.address, amount: 1 };
  const intent = stringifyRpcJson({ from: sender.address, to: sender.address, amount: 1 });
  for (const fee of [100_001n, 18_446_744_073_709_551_615n]) {
    quote.minimum_fee = fee;
    assert.throws(() => wasm.wallet_sign_transfer(sender.backup_json, stringifyRpcJson(quote), intent),
      /fee exceeds wallet limit/i);
  }
  const builder = new TxBuilder({ transferFeeQuote: async () => ({ ok: true, result: quote }) }, () => wasm);
  await assert.rejects(builder.publishPublicKey(sender.backup_json, sender.address, snapshotQuote(quote)), /fee exceeds wallet limit/i);
  quote.minimum_fee = 100_000;
  assert.equal(wasm.wallet_sign_transfer(sender.backup_json, stringifyRpcJson(quote), intent).unsigned.fee, 100_000);
});

for (const [reason, finalWord] of [['word list', 'notabipword'], ['checksum', 'abandon']]) {
  test('W7 shipped WASM rejects an invalid BIP-39 ' + reason, () => {
    const words = 'abandon '.repeat(11) + finalWord;
    for (const derive of [wasm.wallet_bip39_derive_public_preview, wasm.wallet_bip39_derive_wallet_init]) {
      assert.throws(() => derive(words, '', 'postfiat-wan-devnet-2', '11'.repeat(48), 0, 0), /BIP-39/);
    }
  });
}

test('W5 the same fee cap covers memo payments and the quoted operation signers', () => {
  const chain_id = 'postfiat-wan-devnet-2';
  const { address, backup_json } = wasm.wallet_keygen(chain_id, '22'.repeat(32), 0);
  const fields = { chain_id, genesis_hash: '11'.repeat(48), protocol_version: 1,
    sequence: 1, fee: 100001, source: address, to: address, amount: 1 };
  const id = 'ab'.repeat(48);
  const cases = [
    [wasm.wallet_sign_transfer_fields, {}],
    [wasm.wallet_sign_payment_v2, { memos: [] }],
    [wasm.wallet_sign_asset_transaction_fields, { operation: 'issued_payment', asset_id: id, from: address, to: address, issuer: address, amount: 1 }],
    [wasm.wallet_sign_escrow_transaction_fields, { operation: 'escrow_cancel', escrow_id: id, owner: address }],
    [wasm.wallet_sign_offer_transaction_fields, { operation: 'offer_cancel', offer_id: id, owner: address }],
    [wasm.wallet_sign_nft_transaction_fields, { operation: 'nft_burn', nft_id: id, owner: address }],
  ];
  for (const [sign, operation] of cases) {
    const payload = operation.operation ? { ...fields, operation } : { ...fields, ...operation };
    assert.throws(() => sign(backup_json, JSON.stringify(payload)), /fee exceeds wallet limit/i, sign.name);
  }
});

test('WASM normalizes both BIP-39 inputs before validation and derivation', () => {
  const words = 'abandon '.repeat(23) + 'art';
  const preview = (phrase, pass) => wasm.wallet_bip39_derive_public_preview(
    phrase, pass, 'fixture', '11'.repeat(48), 0, 0).ml_dsa_address;
  const weak = 'abandon '.repeat(11) + 'about';
  assert.throws(() => preview(weak, ''), /24 words/);
  assert.throws(() => wasm.root_wallet_keygen_from_mnemonic(
    'fixture', '11'.repeat(48), 1, weak, '', 0), /24 words/);
  const expected = preview(words, 'e\u0301');
  assert.equal(preview(words, 'é'), expected);
  assert.equal(preview(words.replaceAll('a', 'ａ'), 'é'), expected);
});

// Use incomplete orders on purpose. The fee policy runs before custody/signature checks.
const chain = { chain_id: 'fixture', genesis_hash: '00'.repeat(48), protocol_version: 1 };
const domain = { ...chain, schema: '', registry_id: '' };
const order = { domain, fee: 100001, inputs: [], nonce: 1, memos: [] };
const transfer = { ...order, outputs: [] };
const unwrap = { ...order, amount: 1, asset: 'PFT', to_address: '' };
const recovery = { schema: '', committee_epoch: 1, lock_id: '', valid_from_height: 1,
  expires_at_height: 2, recovery_closes_at_height: 3 };
const caps = { schema: '', domain, committee_epoch: 1, current_height: 1, validator_count: 1, quorum: 1,
  policy: { schema: '', activation_height: 0, max_validity_blocks: 1, max_recovery_blocks: 1 } };
const intent = { ...chain, schema: '', principal: '', controlled_wallet_id: '', route_id: '',
  direction: 'issue', output_mode: 'private', input_reference: '', input_amount_atoms: 1,
  minimum_output_amount_atoms: 1, maximum_fee_atoms: 100001, quote_id: '', pricing_nav_epoch: 1,
  policy_hash: '', expiry_height: 1, idempotency_key: '' };
const deposit = { domain: { ...chain, genesis_hash: Array(48).fill(0) }, source_address: '',
  source_pubkey: [], destination_owner_pubkey: [], sequence: 1, fee_pft: 100001, asset: 'PFT',
  amount_atoms: 1, valid_through_height: 1, nonce: Array(32).fill(0) };
for (const [name, payload, ...rest] of [
  ['owned_deposit', deposit], ['owned_transfer', transfer], ['owned_unwrap', unwrap],
  ['owned_transfer_v3', { ...transfer, recovery }, caps], ['owned_unwrap_v3', { ...unwrap, recovery }, caps],
  ['pftl_swap_intent', intent],
]) {
  test('WASM enforces the native fee limit on ' + name, () => {
    const { backup_json } = wasm.wallet_keygen('fixture', '22'.repeat(32), 0);
    assert.throws(() => wasm['wallet_sign_' + name](backup_json, ...[payload, ...rest].map(v => JSON.stringify(v))),
      /fee exceeds wallet limit/i);
  });
}

test('every signing export in the compiled WASM has a fee classification', () => {
  const bounded = [
    'asset_transaction', 'asset_transaction_fields', 'escrow_transaction', 'escrow_transaction_fields',
    'nft_transaction', 'nft_transaction_fields', 'offer_transaction', 'offer_transaction_fields',
    'owned_deposit', 'owned_transfer', 'owned_transfer_v3', 'owned_unwrap', 'owned_unwrap_v3',
    'payment_v2', 'pftl_swap_intent', 'transfer', 'transfer_fields',
  ];
  const noNativeFee = [
    'delegated_credential_accept', 'identity_controller_link_proof', 'identity_rotate_account_cosig',
    'identity_self_unlink_proof', 'identity_set_mint_v1', 'identity_set_mint_v2', 'identity_set_rotate_v2',
    'nft_claim_envelope', 'nft_metadata_envelope',
  ];
  const exports = WebAssembly.Module.exports(new WebAssembly.Module(wasmBytes)).map(e => e.name);
  assert.deepEqual(exports.filter(name => name.startsWith('wallet_sign_')).sort(),
    [...bounded, ...noNativeFee].map(name => 'wallet_sign_' + name).sort());
});

test('fee limit is checked by each operation quote export', () => {
  const { sender } = transferFixture();
  const response = JSON.stringify({ version: '1', id: 'fixture', ok: true, result: { minimum_fee: 100001 }, events: [] });
  const request = JSON.stringify({ version: '1', id: 'fixture', method: 'offer_fee_quote', params: {} });
  for (const kind of ['asset', 'escrow', 'nft', 'offer']) {
    assert.throws(() => wasm['wallet_sign_' + kind + '_transaction'](sender.backup_json, response, request),
      /fee exceeds wallet limit/i);
  }
});

test('memo payment keeps the reviewed u64 sequence through the real fields signer', async () => {
  const { sender, recipient, parsedQuote, exactAmount } = transferFixture();
  const reviewed = { ...parsedQuote.result, sequence: '9007199254740993' };
  const builder = new TxBuilder({
    submitSignedPaymentV2Finality: async json => {
      const tx_id = wasm.wallet_transaction_id('payment_v2', json);
      return { ok: true, result: { tx_id, finality: { receipt: { tx_id, accepted: true, code: 'accepted' } } } };
    },
  }, () => wasm);
  const { signed } = await builder.sendTransfer(sender.backup_json, sender.address, recipient.address,
    exactAmount, { memo_data: 'memo' }, snapshotQuote(reviewed));
  assert.equal(signed.unsigned.sequence, 9007199254740993n);
});

test('withdrawal cannot fetch a replacement quote when confirm omits the review', async () => {
  let fetched = false;
  const builder = new TxBuilder({ assetFeeQuote() { fetched = true; throw Error('unexpected second quote'); } }, () => wasm);
  await assert.rejects(builder.sendAssetTransfer('{}', 'source', { operation: {} }), /reviewed quote/i);
  assert.equal(fetched, false);
});

test('asset and public-key signers refuse a same-chain-ID genesis substitution', async () => {
  const { sender, parsedQuote } = transferFixture();
  const quote = { ...parsedQuote.result, genesis_hash: 'dd'.repeat(48), amount: 1, to: sender.address };
  const operation = { operation: 'trust_set', account: sender.address, issuer: parsedQuote.result.to,
    asset_id: 'ab'.repeat(48), limit: 10, authorized: false, frozen: false, reserve_paid: 10 };
  const builder = new TxBuilder({ transferFeeQuote: async () => ({ ok: true, result: quote }) }, () => wasm);
  await assert.rejects(builder.signAssetTransaction(sender.backup_json, sender.address, {
    operation, reviewedQuote: snapshotQuote({ ...quote, source: sender.address, operation }),
  }), /signing network/);
  await assert.rejects(builder.publishPublicKey(sender.backup_json, sender.address, snapshotQuote(quote)), /signing network/);
});

test('publication rejects an unrelated submit ID before polling or accepting an inline receipt', async () => {
  const { sender, parsedQuote } = transferFixture();
  const quote = { ...parsedQuote.result, amount: 1, to: sender.address };
  const receipt = { tx_id: 'forged-publish-id', accepted: true, code: 'accepted' };
  const builder = new TxBuilder({
    transferFeeQuote: async () => ({ ok: true, result: quote }),
    submitSignedTransferFinality: async () => ({ ok: true, result: { tx_id: receipt.tx_id, finality: { receipt } } }),
  }, () => wasm);
  builder.pollReceipt = () => assert.fail('polled an unrelated ID');
  await assert.rejects(builder.publishPublicKey(sender.backup_json, sender.address, snapshotQuote(quote)), /transaction ID/);
});

test('withdrawal Confirm uses the immutable one-atom burn review through real WASM', async () => {
  const { sender, recipient } = transferFixture();
  const operation = { operation: 'vault_bridge_burn_to_redeem', owner: sender.address, issuer: recipient.address,
    asset_id: 'ab'.repeat(48), bucket_id: '12'.repeat(48), amount_atoms: 123, epoch: 1,
    reserve_packet_hash: 'cd'.repeat(48), destination_ref: 'evm-erc20:1:0x' + 'ab'.repeat(20) };
  const rpcQuote = { chain_id: CHAIN_ID, genesis_hash: GENESIS_HASH, protocol_version: 1, source: sender.address,
    operation: structuredClone(operation), sequence: 1, minimum_fee: 1, sender_meets_reserve_after_fee: true };
  const reviewedQuote = snapshotQuote(rpcQuote);
  rpcQuote.minimum_fee = 100_000;
  rpcQuote.genesis_hash = 'ee'.repeat(48);
  rpcQuote.operation.amount_atoms++;
  let code = 'accepted';
  const builder = new TxBuilder({
    assetFeeQuote: () => assert.fail('Confirm requested a second quote'),
    submitSignedAssetTransactionFinality: async json => {
      const tx_id = wasm.wallet_transaction_id('asset', json);
      return { ok: true, result: { tx_id, finality: { receipt: { tx_id, accepted: true, code } } } };
    },
  }, () => wasm);
  const send = quote => builder.sendAssetTransfer(sender.backup_json, sender.address, { operation, reviewedQuote: quote });
  await assert.rejects(send(rpcQuote), /reviewed quote snapshot/);
  const result = await send(reviewedQuote);
  assert.equal(result.signed.unsigned.fee, 1);
  for (const [key, value] of Object.entries(operation)) assert.equal(result.signed.unsigned[key], value, key);
  assert.equal(result.signed.unsigned.genesis_hash, GENESIS_HASH);
  assert.equal(await builder.hasAcceptedReceipt('asset', result), true);
  code = 'anything_not_accepted';
  await assert.rejects(send(reviewedQuote), /accepted receipt code/);
});

test('recovery checksum protects import and v2 signing backups isolate the child', () => {
  const raw = '19'.repeat(32);
  const checksum = createHash('sha3-384').update('postfiat.recovery.v1\0')
    .update(Buffer.from(raw, 'hex')).digest('hex').slice(0, 16);
  const code = `pfseed1-${raw}-${checksum}`;
  const account = wasm.wallet_keygen('fixture', code, 0);
  assert.equal(account.address, wasm.wallet_keygen('fixture', raw, 0).address);
  assert.throws(() => wasm.wallet_keygen('fixture', code.replace('19', '29'), 0));
  const backup = JSON.parse(account.backup_json);
  assert.equal(backup.schema, 'postfiat-wallet-backup-v2');
  assert.equal(Object.hasOwn(backup, 'master_seed_hex'), false);
  assert.notEqual(backup.child_seed, raw);
  assert.match(backup.checksum, /^[a-f0-9]{32}$/);
  assert.notEqual(backup.child_seed, JSON.parse(wasm.wallet_keygen('fixture', code, 1).backup_json).child_seed);
});
