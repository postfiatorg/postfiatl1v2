import { saveFastPayRecovery, loadFastPayRecoveries } from './fastpay-recovery-store.js';
import { snapshotQuote } from './quote-review.js';
import { CHAIN_ID, GENESIS_HASH } from './utils.js';
import assert from 'node:assert/strict';
import test from 'node:test';

import {
  FASTPAY_MAX_BFT_VALIDATORS,
  FASTPAY_MIN_BFT_VALIDATORS,
  FASTPAY_TOO_EARLY_RESENDS,
  FASTPAY_TOO_EARLY_WAIT_MS,
  FastPayRecoveryPendingError,
  TxBuilder,
  buildTrustSetOperation,
  encodePaymentMemoFields,
  fastPayBftQuorum,
} from './tx-builder.js';
import { OWNED_OBJECTS_MAX_RESTARTS, fetchOwnedObjectsSnapshot, parseRpcJson, parseRpcJsonWithBigInts, RpcClient } from './rpc-client.js';

const quote = {
  chain_id: CHAIN_ID,
  genesis_hash: GENESIS_HASH,
  protocol_version: 1,
  from: 'pf-from',
  to: 'pf-to',
  amount: 1000,
  minimum_fee: 1,
  sequence: 7,
  sender_meets_reserve_after_transfer: true,
};

const FASTPAY_DOMAIN = Object.freeze({
  schema: 'postfiat-owned-certificate-domain-v2',
  chain_id: quote.chain_id,
  genesis_hash: quote.genesis_hash,
  protocol_version: quote.protocol_version,
  registry_id: 'b'.repeat(96),
});

const FASTPAY_V3_CAPABILITIES = Object.freeze({
  schema: 'postfiat-fastpay-recovery-capabilities-v1',
  domain: Object.freeze({
    schema: 'postfiat-owned-certificate-domain-v3',
    chain_id: quote.chain_id,
    genesis_hash: quote.genesis_hash,
    protocol_version: quote.protocol_version,
    registry_id: 'c'.repeat(96),
  }),
  committee_epoch: 7,
  current_height: 100,
  validator_count: 4,
  quorum: 3,
  policy: Object.freeze({
    schema: 'postfiat-fastpay-recovery-policy-v1',
    activation_height: 90,
    max_validity_blocks: 10,
    max_recovery_blocks: 10,
  }),
});

const FASTPAY_V3_VALIDATORS = Array.from({ length: 4 }, (_, index) => ({
  node_id: `validator-${index}`,
  public_key_hex: `${index + 1}`.repeat(64),
}));

async function fastPayCapabilities() {
  return {
    owned_lane_enabled: true,
    owned_certificate_domain: FASTPAY_DOMAIN,
  };
}

test('sendTransfer without memos uses the existing v1 transfer path', async () => {
  const calls = [];
  const signedTransfer = { signed: 'v1' };
  const wasm = {
    wallet_transaction_id: () => 'tx-v1',
    wallet_sign_transfer(backupJson, quoteJson, intentJson) {
      calls.push([
        'wallet_sign_transfer',
        backupJson,
        JSON.parse(quoteJson),
        JSON.parse(intentJson),
      ]);
      return signedTransfer;
    },
    wallet_sign_payment_v2() {
      throw new Error('wallet_sign_payment_v2 should not be called');
    },
  };
  const rpc = {
    async transferFeeQuote(...args) {
      calls.push(['transferFeeQuote', ...args]);
      return { ok: true, result: quote };
    },
    async submitSignedTransferFinality(signedJson) {
      calls.push(['submitSignedTransferFinality', JSON.parse(signedJson)]);
      return { ok: true, result: { tx_id: 'tx-v1' } };
    },
    async submitSignedTransfer() {
      throw new Error('submitSignedTransfer fallback should not be called');
    },
  };

  const builder = new TxBuilder(rpc, () => wasm);
  builder.pollReceipt = async (txId, timeoutMs) => {
    calls.push(['pollReceipt', txId, timeoutMs]);
    return { accepted: true, code: 'accepted', tx_id: txId };
  };

  const result = await builder.sendTransfer('backup-json', 'pf-from', 'pf-to', 1000, undefined, snapshotQuote(await builder.quoteTransfer('pf-from', 'pf-to', 1000)));

  assert.equal(result.txId, 'tx-v1');
  assert.deepEqual(calls, [
    ['transferFeeQuote', 'pf-from', 'pf-to', 1000],
    ['wallet_sign_transfer', 'backup-json', quote, {
      from: 'pf-from',
      to: 'pf-to',
      amount: 1000,
    }],
    ['submitSignedTransferFinality', signedTransfer],
    ['pollReceipt', 'tx-v1', 30000],
  ]);
});

test('sendTransfer rejects an RPC quote that substitutes the reviewed intent', async () => {
  const builder = new TxBuilder({
    async transferFeeQuote() {
      return {
        ok: true,
        result: { ...quote, to: 'pf-attacker', amount: 10_000 },
      };
    },
  }, () => ({
    wallet_sign_transfer() {
      throw new Error('substituted quote reached signing');
    },
  }));

  await assert.rejects(
    async () => builder.sendTransfer('backup-json', 'pf-from', 'pf-to', 1000, undefined, snapshotQuote(await builder.quoteTransfer('pf-from', 'pf-to', 1000))),
    /does not match the reviewed sender, recipient, and amount/,
  );
});

test('Send requires affirmative sender reserve before signing a reviewed transfer', async () => {
  const builder = new TxBuilder({}, () => ({
    wallet_sign_transfer() { assert.fail('unconfirmed reserve reached signing'); },
  }));
  for (const reserve of [false, undefined, null, 1, 'true']) {
    const review = snapshotQuote({ ...quote, sender_meets_reserve_after_transfer: reserve });
    await assert.rejects(
      builder.sendTransfer('fixture', quote.from, quote.to, quote.amount, undefined, review),
      /Insufficient or unknown transfer reserve/,
    );
  }
});

test('depositToFastPay signs locally and requires the exact accepted receipt code', async () => {
  const calls = [];
  const sourcePubkeyHex = 'ab'.repeat(1952);
  const wasm = {
    wallet_transaction_id: () => 'owned-deposit-tx',
    wallet_sign_owned_deposit(backupJson, depositJson) {
      calls.push(['wallet_sign_owned_deposit', backupJson, JSON.parse(depositJson)]);
      return { operation: { OwnedDeposit: { signed: 'local-only' } } };
    },
  };
  const rpc = {
    async serverCapabilities() {
      calls.push(['serverCapabilities']);
      return {
        owned_lane_enabled: true,
        mempool_submit_enabled: true,
        chain_id: quote.chain_id,
        genesis_hash: quote.genesis_hash,
        protocol_version: quote.protocol_version,
        block_height: 12,
      };
    },
    async account(address) {
      calls.push(['account', address]);
      return { ok: true, result: { address, balance: 5_000_000, sequence: 2 } };
    },
    async submitFastlanePrimary(transactionJson) {
      const transaction = JSON.parse(transactionJson);
      calls.push(['submitFastlanePrimary', transaction]);
      assert.equal(JSON.stringify(transaction).includes('backup-json'), false);
      return { ok: true, result: { tx_id: 'owned-deposit-tx' } };
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);
  builder.pollReceipt = async (txId, timeoutMs) => {
    calls.push(['pollReceipt', txId, timeoutMs]);
    return { accepted: true, code: 'owned_deposit_applied', tx_id: txId };
  };

  const result = await builder.depositToFastPay(
    'backup-json',
    'pf-source',
    sourcePubkeyHex,
    1.25, snapshotQuote(await builder.quoteDeposit('pf-source', sourcePubkeyHex, 1.25)),
  );

  assert.equal(result.receipt.code, 'owned_deposit_applied');
  assert.equal(result.deposit.sequence, 3);
  assert.equal(result.deposit.amount_atoms, 1_250_000);
  assert.equal(result.deposit.fee_pft, 1);
  assert.equal(result.deposit.asset, 'PFT');
  assert.equal(result.deposit.valid_through_height, 112);
  assert.equal(result.deposit.nonce.length, 32);
  assert.deepEqual(calls.map((call) => call[0]), [
    'serverCapabilities',
    'account',
    'wallet_sign_owned_deposit',
    'submitFastlanePrimary',
    'pollReceipt',
  ]);
});

test('depositToFastPay never treats rejected or unknown receipt code as success', async () => {
  const sourcePubkeyHex = 'cd'.repeat(1952);
  const rpc = {
    async serverCapabilities() {
      return {
        owned_lane_enabled: true,
        mempool_submit_enabled: true,
        chain_id: quote.chain_id,
        genesis_hash: quote.genesis_hash,
        protocol_version: quote.protocol_version,
        block_height: 1,
      };
    },
    async account() {
      return { ok: true, result: { balance: 2_000_000, sequence: 0 } };
    },
    async submitFastlanePrimary() {
      return { ok: true, result: { tx_id: 'rejected-deposit' } };
    },
  };
  const builder = new TxBuilder(rpc, () => ({
    wallet_transaction_id: () => 'rejected-deposit',
    wallet_sign_owned_deposit() { return { signed: true }; },
  }));
  builder.pollReceipt = async () => ({ accepted: false, code: 'owned_deposit_rejected' });

  await assert.rejects(
    async () => builder.depositToFastPay('backup-json', 'pf-source', sourcePubkeyHex, 1, snapshotQuote(await builder.quoteDeposit('pf-source', sourcePubkeyHex, 1))),
    /requires accepted receipt code owned_deposit_applied/,
  );
});

test('sendTransfer returns inline finality receipt without polling', async () => {
  const signedTransfer = { signed: 'v1' };
  const receipt = { accepted: true, code: 'accepted', tx_id: 'tx-v1' };
  const wasm = {
    wallet_transaction_id: () => 'tx-v1',
    wallet_sign_transfer() {
      return signedTransfer;
    },
  };
  const rpc = {
    async transferFeeQuote() {
      return { ok: true, result: quote };
    },
    async submitSignedTransferFinality() {
      return {
        ok: true,
        result: {
          tx_id: 'tx-v1',
          finality: {
            local_hot_finality: [{ receipt }],
          },
        },
      };
    },
  };

  const builder = new TxBuilder(rpc, () => wasm);
  builder.pollReceipt = async () => {
    throw new Error('pollReceipt should not be called when inline finality includes the receipt');
  };

  const result = await builder.sendTransfer('backup-json', 'pf-from', 'pf-to', 1000, undefined, snapshotQuote(await builder.quoteTransfer('pf-from', 'pf-to', 1000)));

  assert.deepEqual(result.receipt, receipt);
});

test('sendTransfer can reuse reviewed quote without a second quote RPC', async () => {
  const calls = [];
  const signedTransfer = { signed: 'v1' };
  const wasm = {
    wallet_transaction_id: () => 'tx-v1',
    wallet_sign_transfer(backupJson, quoteJson, intentJson) {
      calls.push([
        'wallet_sign_transfer',
        backupJson,
        JSON.parse(quoteJson),
        JSON.parse(intentJson),
      ]);
      return signedTransfer;
    },
  };
  const rpc = {
    async transferFeeQuote() {
      throw new Error('transferFeeQuote should not be called when reviewed quote is provided');
    },
    async submitSignedTransferFinality(signedJson) {
      calls.push(['submitSignedTransferFinality', JSON.parse(signedJson)]);
      return {
        ok: true,
        result: {
          tx_id: 'tx-v1',
          finality: {
            local_hot_finality: [{ receipt: { accepted: true, code: 'accepted', tx_id: 'tx-v1' } }],
          },
        },
      };
    },
  };

  const builder = new TxBuilder(rpc, () => wasm);
  const result = await builder.sendTransfer(
    'backup-json',
    'pf-from',
    'pf-to',
    1000,
    undefined,
    snapshotQuote(quote),
  );

  assert.equal(result.txId, 'tx-v1');
  assert.deepEqual(calls, [
    ['wallet_sign_transfer', 'backup-json', quote, {
      from: 'pf-from',
      to: 'pf-to',
      amount: 1000,
    }],
    ['submitSignedTransferFinality', signedTransfer],
  ]);
});

test('sendTransfer with any memo uses payment v2 signing and finality submit', async () => {
  const calls = [];
  const signedPaymentV2 = { signed: 'v2' };
  const wasm = {
    wallet_transaction_id: () => 'tx-v2',
    wallet_sign_transfer() {
      throw new Error('wallet_sign_transfer should not be called');
    },
    wallet_sign_payment_v2(backupJson, fieldsJson) {
      calls.push(['wallet_sign_payment_v2', backupJson, JSON.parse(fieldsJson)]);
      return signedPaymentV2;
    },
  };
  const rpc = {
    async transferFeeQuote(...args) {
      calls.push(['transferFeeQuote', ...args]);
      return { ok: true, result: quote };
    },
    async submitSignedPaymentV2Finality(signedJson) {
      calls.push(['submitSignedPaymentV2Finality', JSON.parse(signedJson)]);
      return { ok: true, result: { tx_id: 'tx-v2' } };
    },
    async submitSignedPaymentV2() {
      throw new Error('submitSignedPaymentV2 fallback should not be called');
    },
    async submitSignedTransferFinality() {
      throw new Error('submitSignedTransferFinality should not be called');
    },
  };

  const builder = new TxBuilder(rpc, () => wasm);
  builder.pollReceipt = async (txId, timeoutMs) => {
    calls.push(['pollReceipt', txId, timeoutMs]);
    return { accepted: true, code: 'accepted', tx_id: txId };
  };

  const result = await builder.sendTransfer(
    'backup-json',
    'pf-from',
    'pf-to',
    1000,
    { memo_type: '', memo_format: '', memo_data: 'test-memo-ghash' }, snapshotQuote(await builder.quoteTransfer('pf-from', 'pf-to', 1000, encodePaymentMemoFields({ memo_type: '', memo_format: '', memo_data: 'test-memo-ghash' }))),
  );

  const encodedMemos = {
    memo_type: '',
    memo_format: '',
    memo_data: '746573742d6d656d6f2d6768617368',
  };

  assert.equal(result.txId, 'tx-v2');
  assert.equal(result.paymentV2, true);
  assert.deepEqual(calls, [
    ['transferFeeQuote', 'pf-from', 'pf-to', 1000, encodedMemos],
    ['wallet_sign_payment_v2', 'backup-json', {
      chain_id: quote.chain_id,
      genesis_hash: quote.genesis_hash,
      protocol_version: quote.protocol_version,
      to: 'pf-to',
      amount: 1000,
      fee: quote.minimum_fee,
      sequence: quote.sequence,
      memos: [encodedMemos],
    }],
    ['submitSignedPaymentV2Finality', signedPaymentV2],
    ['pollReceipt', 'tx-v2', 30000],
  ]);
});

test('sendTransfer with memo returns inline payment v2 finality receipt without polling', async () => {
  const signedPaymentV2 = { signed: 'v2' };
  const receipt = { accepted: true, code: 'accepted', tx_id: 'tx-v2' };
  const wasm = {
    wallet_transaction_id: () => 'tx-v2',
    wallet_sign_payment_v2() {
      return signedPaymentV2;
    },
  };
  const rpc = {
    async transferFeeQuote() {
      return { ok: true, result: quote };
    },
    async submitSignedPaymentV2Finality() {
      return {
        ok: true,
        result: {
          tx_id: 'tx-v2',
          finality: {
            local_hot_finality: [{ receipt }],
          },
        },
      };
    },
  };

  const builder = new TxBuilder(rpc, () => wasm);
  builder.pollReceipt = async () => {
    throw new Error('pollReceipt should not be called when inline finality includes the payment v2 receipt');
  };

  const result = await builder.sendTransfer(
    'backup-json',
    'pf-from',
    'pf-to',
    1000,
    { memo_data: 'memo' }, snapshotQuote(await builder.quoteTransfer('pf-from', 'pf-to', 1000, encodePaymentMemoFields({ memo_data: 'memo' }))),
  );

  assert.equal(result.paymentV2, true);
  assert.deepEqual(result.receipt, receipt);
});

test('sendTransfer with memo can reuse reviewed quote without a second quote RPC', async () => {
  const calls = [];
  const signedPaymentV2 = { signed: 'v2' };
  const memoInput = { memo_type: '', memo_format: '', memo_data: 'memo' };
  const memoFields = { memo_type: '', memo_format: '', memo_data: '6d656d6f' };
  const wasm = {
    wallet_transaction_id: () => 'tx-v2',
    wallet_sign_payment_v2(backupJson, fieldsJson) {
      calls.push(['wallet_sign_payment_v2', backupJson, JSON.parse(fieldsJson)]);
      return signedPaymentV2;
    },
  };
  const rpc = {
    async transferFeeQuote() {
      throw new Error('transferFeeQuote should not be called when reviewed quote is provided');
    },
    async submitSignedPaymentV2Finality(signedJson) {
      calls.push(['submitSignedPaymentV2Finality', JSON.parse(signedJson)]);
      return {
        ok: true,
        result: {
          tx_id: 'tx-v2',
          finality: {
            local_hot_finality: [{ receipt: { accepted: true, code: 'accepted', tx_id: 'tx-v2' } }],
          },
        },
      };
    },
  };

  const builder = new TxBuilder(rpc, () => wasm);
  const result = await builder.sendTransfer(
    'backup-json',
    'pf-from',
    'pf-to',
    1000,
    memoInput,
    snapshotQuote(quote),
  );

  assert.equal(result.txId, 'tx-v2');
  assert.equal(result.paymentV2, true);
  assert.deepEqual(calls, [
    ['wallet_sign_payment_v2', 'backup-json', {
      chain_id: quote.chain_id,
      genesis_hash: quote.genesis_hash,
      protocol_version: quote.protocol_version,
      to: 'pf-to',
      amount: 1000,
      fee: quote.minimum_fee,
      sequence: quote.sequence,
      memos: [memoFields],
    }],
    ['submitSignedPaymentV2Finality', signedPaymentV2],
  ]);
});

test('sendAssetTransfer signs reviewed asset operation and submits with finality', async () => {
  const calls = [];
  const operation = {
    operation: 'nav_redeem_at_nav',
    owner: 'pf-from',
    issuer: 'pfissuer',
    asset_id: 'aa'.repeat(48),
    amount: 7,
    epoch: 3,
    reserve_packet_hash: 'bb'.repeat(48),
  };
  const assetQuote = {
    chain_id: quote.chain_id,
    genesis_hash: quote.genesis_hash,
    protocol_version: quote.protocol_version,
    source: 'pf-from',
    minimum_fee: 3,
    sequence: 9,
    operation,
    sender_meets_reserve_after_fee: true,
  };
  const signedAsset = { signed: 'asset' };
  const wasm = {
    wallet_transaction_id: () => 'tx-asset',
    wallet_sign_asset_transaction_fields(backupJson, fieldsJson) {
      calls.push(['wallet_sign_asset_transaction_fields', backupJson, JSON.parse(fieldsJson)]);
      return signedAsset;
    },
  };
  const rpc = {
    async assetFeeQuote(source, operationJson) {
      calls.push(['assetFeeQuote', source, JSON.parse(operationJson)]);
      return { ok: true, result: assetQuote };
    },
    async submitSignedAssetTransactionFinality(signedJson) {
      calls.push(['submitSignedAssetTransactionFinality', JSON.parse(signedJson)]);
      return {
        ok: true,
        result: {
          tx_id: 'tx-asset',
          finality: {
            tx_id: 'tx-asset',
            confirmed: true,
            receipt: { accepted: true, code: 'accepted', tx_id: 'tx-asset', certified: true },
          },
        },
      };
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);
  builder.pollReceipt = async (txId, timeoutMs) => {
    calls.push(['pollReceipt', txId, timeoutMs]);
    return { accepted: true, code: 'accepted', tx_id: txId };
  };

  const result = await builder.sendAssetTransfer('backup-json', 'pf-from', { reviewedQuote: snapshotQuote(await builder.quoteAsset('pf-from', operation)), operation });

  assert.equal(result.txId, 'tx-asset');
  assert.deepEqual(calls, [
    ['assetFeeQuote', 'pf-from', operation],
    ['wallet_sign_asset_transaction_fields', 'backup-json', {
      chain_id: quote.chain_id,
      genesis_hash: quote.genesis_hash,
      protocol_version: quote.protocol_version,
      source: 'pf-from',
      fee: 3,
      sequence: 9,
      operation,
    }],
    ['submitSignedAssetTransactionFinality', signedAsset],
  ]);
  assert.deepEqual(result.receipt, { accepted: true, code: 'accepted', tx_id: 'tx-asset', certified: true });
});

test('signAssetTransaction signs a reviewed asset operation without submitting', async () => {
  const calls = [];
  const operation = {
    asset_burn: {
      owner: 'pf-from',
      issuer: 'pfissuer',
      asset_id: 'aa'.repeat(48),
      amount: 3,
    },
  };
  const assetQuote = {
    chain_id: quote.chain_id,
    genesis_hash: quote.genesis_hash,
    protocol_version: quote.protocol_version,
    source: 'pf-from',
    minimum_fee: 3,
    sequence: 9,
    operation,
    sender_meets_reserve_after_fee: true,
  };
  const signedAsset = { signed: 'asset-burn' };
  const wasm = {
    wallet_sign_asset_transaction_fields(backupJson, fieldsJson) {
      calls.push(['wallet_sign_asset_transaction_fields', backupJson, JSON.parse(fieldsJson)]);
      return signedAsset;
    },
  };
  const rpc = {
    async assetFeeQuote(source, operationJson) {
      calls.push(['assetFeeQuote', source, JSON.parse(operationJson)]);
      return { ok: true, result: assetQuote };
    },
    async submitSignedAssetTransactionFinality() {
      throw new Error('signAssetTransaction must not submit');
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);

  const result = await builder.signAssetTransaction('backup-json', 'pf-from', { reviewedQuote: snapshotQuote(await builder.quoteAsset('pf-from', operation)), operation });

  assert.equal(result.signed, signedAsset);
  assert.equal(result.signedJson, JSON.stringify(signedAsset));
  assert.deepEqual(calls, [
    ['assetFeeQuote', 'pf-from', operation],
    ['wallet_sign_asset_transaction_fields', 'backup-json', {
      chain_id: quote.chain_id,
      genesis_hash: quote.genesis_hash,
      protocol_version: quote.protocol_version,
      source: 'pf-from',
      fee: 3,
      sequence: 9,
      operation,
    }],
  ]);
});

test('sendAssetTransfer accepts quoted numeric operation fields returned as strings', async () => {
  const calls = [];
  const reviewedOperation = {
    operation: 'trust_set',
    account: 'pf-from',
    issuer: 'pfissuer',
    asset_id: 'aa'.repeat(48),
    limit: '1000000000000',
  };
  const quotedOperation = {
    ...reviewedOperation,
    limit: 1000000000000,
  };
  const signedAsset = { signed: 'asset' };
  const wasm = {
    wallet_transaction_id: () => 'tx-asset',
    wallet_sign_asset_transaction_fields(backupJson, fieldsJson) {
      calls.push(['wallet_sign_asset_transaction_fields', backupJson, JSON.parse(fieldsJson)]);
      return signedAsset;
    },
  };
  const rpc = {
    async assetFeeQuote(source, operationJson) {
      calls.push(['assetFeeQuote', source, JSON.parse(operationJson)]);
      return {
        ok: true,
        result: {
          chain_id: quote.chain_id,
          genesis_hash: quote.genesis_hash,
          protocol_version: quote.protocol_version,
          source: 'pf-from',
          minimum_fee: 3,
          sequence: 9,
          operation: quotedOperation,
          sender_meets_reserve_after_fee: true,
        },
      };
    },
    async submitSignedAssetTransactionFinality(signedJson) {
      calls.push(['submitSignedAssetTransactionFinality', JSON.parse(signedJson)]);
      return { ok: true, result: { tx_id: 'tx-asset' } };
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);
  builder.pollReceipt = async (txId) => ({ accepted: true, code: 'accepted', tx_id: txId });

  await builder.sendAssetTransfer('backup-json', 'pf-from', { reviewedQuote: snapshotQuote(await builder.quoteAsset('pf-from', reviewedOperation)), operation: reviewedOperation });

  assert.deepEqual(calls, [
    ['assetFeeQuote', 'pf-from', reviewedOperation],
    ['wallet_sign_asset_transaction_fields', 'backup-json', {
      chain_id: quote.chain_id,
      genesis_hash: quote.genesis_hash,
      protocol_version: quote.protocol_version,
      source: 'pf-from',
      fee: 3,
      sequence: 9,
      operation: quotedOperation,
    }],
    ['submitSignedAssetTransactionFinality', signedAsset],
  ]);
});

test('sendAssetTransfer rejects source substitution before signing', async () => {
  const calls = [];
  const operation = {
    operation: 'trust_set',
    account: 'pf-from',
    issuer: 'pfissuer',
    asset_id: 'aa'.repeat(48),
    limit: 10,
  };
  const wasm = {
    wallet_sign_asset_transaction_fields() {
      calls.push('wallet_sign_asset_transaction_fields');
      throw new Error('asset signing should not happen');
    },
  };
  const rpc = {
    async assetFeeQuote() {
      calls.push('assetFeeQuote');
      return {
        ok: true,
        result: {
          chain_id: quote.chain_id,
          genesis_hash: quote.genesis_hash,
          protocol_version: quote.protocol_version,
          source: 'pf-attacker',
          minimum_fee: 3,
          sequence: 9,
          operation,
          sender_meets_reserve_after_fee: true,
        },
      };
    },
    async submitSignedAssetTransaction() {
      throw new Error('asset submit should not happen');
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);

  await assert.rejects(
    async () => builder.sendAssetTransfer('backup-json', 'pf-from', { reviewedQuote: snapshotQuote(await builder.quoteAsset('pf-from', operation)), operation }),
    /source does not match/,
  );
  assert.deepEqual(calls, ['assetFeeQuote']);
});

test('sendAssetTransfer rejects operation substitution before signing', async () => {
  const calls = [];
  const reviewedOperation = {
    operation: 'nav_redeem_at_nav',
    owner: 'pf-from',
    issuer: 'pfissuer',
    asset_id: 'aa'.repeat(48),
    amount: 7,
    epoch: 3,
    reserve_packet_hash: 'bb'.repeat(48),
  };
  const substitutedOperation = {
    ...reviewedOperation,
    amount: 8,
  };
  const wasm = {
    wallet_sign_asset_transaction_fields() {
      calls.push('wallet_sign_asset_transaction_fields');
      throw new Error('asset signing should not happen');
    },
  };
  const rpc = {
    async assetFeeQuote() {
      calls.push('assetFeeQuote');
      return {
        ok: true,
        result: {
          chain_id: quote.chain_id,
          genesis_hash: quote.genesis_hash,
          protocol_version: quote.protocol_version,
          source: 'pf-from',
          minimum_fee: 3,
          sequence: 9,
          operation: substitutedOperation,
          sender_meets_reserve_after_fee: true,
        },
      };
    },
    async submitSignedAssetTransaction() {
      throw new Error('asset submit should not happen');
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);

  await assert.rejects(
    async () => builder.sendAssetTransfer('backup-json', 'pf-from', { reviewedQuote: snapshotQuote(await builder.quoteAsset('pf-from', reviewedOperation)), operation: reviewedOperation }),
    /operation does not match/,
  );
  assert.deepEqual(calls, ['assetFeeQuote']);
});

test('sendEscrowTransaction signs reviewed escrow operation and submits', async () => {
  const calls = [];
  const operation = {
    operation: 'escrow_create',
    owner: 'pf-from',
    recipient: 'pf-to',
    asset_id: 'PFT',
    amount: 5,
    condition: 'shared-secret',
    finish_after: 0,
    cancel_after: 100,
  };
  const escrowQuote = {
    chain_id: quote.chain_id,
    genesis_hash: quote.genesis_hash,
    protocol_version: quote.protocol_version,
    source: 'pf-from',
    minimum_fee: 3,
    sequence: 9,
    operation,
    sender_meets_reserve_after_fee: true,
  };
  const signedEscrow = { signed: 'escrow' };
  const wasm = {
    wallet_transaction_id: () => 'tx-escrow',
    wallet_sign_escrow_transaction_fields(backupJson, fieldsJson) {
      calls.push(['wallet_sign_escrow_transaction_fields', backupJson, JSON.parse(fieldsJson)]);
      return signedEscrow;
    },
  };
  const rpc = {
    async escrowFeeQuote(source, operationJson, sequence) {
      calls.push(['escrowFeeQuote', source, JSON.parse(operationJson), sequence]);
      return { ok: true, result: escrowQuote };
    },
    async submitSignedEscrowTransaction(signedJson) {
      calls.push(['submitSignedEscrowTransaction', JSON.parse(signedJson)]);
      return { ok: true, result: { tx_id: 'tx-escrow' } };
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);
  builder.pollReceipt = async (txId, timeoutMs) => {
    calls.push(['pollReceipt', txId, timeoutMs]);
    return { accepted: true, code: 'accepted', tx_id: txId };
  };

  const result = await builder.sendEscrowTransaction(
    'backup-json',
    'pf-from',
    { reviewedQuote: snapshotQuote((await rpc.escrowFeeQuote('pf-from', JSON.stringify(operation), 9)).result), operation },
    { sequence: 9 },
  );

  assert.equal(result.txId, 'tx-escrow');
  assert.deepEqual(calls, [
    ['escrowFeeQuote', 'pf-from', operation, 9],
    ['wallet_sign_escrow_transaction_fields', 'backup-json', {
      chain_id: quote.chain_id,
      genesis_hash: quote.genesis_hash,
      protocol_version: quote.protocol_version,
      source: 'pf-from',
      fee: 3,
      sequence: 9,
      operation,
    }],
    ['submitSignedEscrowTransaction', signedEscrow],
    ['pollReceipt', 'tx-escrow', 30000],
  ]);
});

test('sendEscrowTransaction prefers certified escrow finality submit', async () => {
  const calls = [];
  const operation = {
    operation: 'escrow_create',
    owner: 'pf-from',
    recipient: 'pf-to',
    asset_id: 'PFT',
    amount: 5,
    condition: 'shared-secret',
    cancel_after: 100,
  };
  const escrowQuote = {
    chain_id: quote.chain_id,
    genesis_hash: quote.genesis_hash,
    protocol_version: quote.protocol_version,
    source: 'pf-from',
    minimum_fee: 3,
    sequence: 9,
    operation,
    sender_meets_reserve_after_fee: true,
  };
  const signedEscrow = { signed: 'escrow' };
  const finalityReceipt = { accepted: true, code: 'accepted', confirmed: true, tx_id: 'tx-escrow' };
  const wasm = {
    wallet_transaction_id: () => 'tx-escrow',
    wallet_sign_escrow_transaction_fields(backupJson, fieldsJson) {
      calls.push(['wallet_sign_escrow_transaction_fields', backupJson, JSON.parse(fieldsJson)]);
      return signedEscrow;
    },
  };
  const rpc = {
    async escrowFeeQuote(source, operationJson, sequence) {
      calls.push(['escrowFeeQuote', source, JSON.parse(operationJson), sequence]);
      return { ok: true, result: escrowQuote };
    },
    async submitSignedEscrowTransactionFinality(signedJson) {
      calls.push(['submitSignedEscrowTransactionFinality', JSON.parse(signedJson)]);
      return {
        ok: true,
        result: {
          tx_id: 'tx-escrow',
          finality: { receipt: finalityReceipt },
        },
      };
    },
    async submitSignedEscrowTransaction() {
      throw new Error('raw escrow submit fallback should not be called');
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);
  builder.pollReceipt = async () => {
    throw new Error('pollReceipt should not be called when finality receipt is inline');
  };

  const result = await builder.sendEscrowTransaction(
    'backup-json',
    'pf-from',
    { reviewedQuote: snapshotQuote((await rpc.escrowFeeQuote('pf-from', JSON.stringify(operation), 9)).result), operation },
    { sequence: 9 },
  );

  assert.equal(result.txId, 'tx-escrow');
  assert.deepEqual(result.receipt, finalityReceipt);
  assert.deepEqual(calls, [
    ['escrowFeeQuote', 'pf-from', operation, 9],
    ['wallet_sign_escrow_transaction_fields', 'backup-json', {
      chain_id: quote.chain_id,
      genesis_hash: quote.genesis_hash,
      protocol_version: quote.protocol_version,
      source: 'pf-from',
      fee: 3,
      sequence: 9,
      operation,
    }],
    ['submitSignedEscrowTransactionFinality', signedEscrow],
  ]);
});

test('sendEscrowTransaction rejects insufficient fee reserve before signing', async () => {
  const calls = [];
  const wasm = {
    wallet_sign_escrow_transaction_fields() {
      calls.push('wallet_sign_escrow_transaction_fields');
      throw new Error('escrow signing should not happen');
    },
  };
  const rpc = {
    async escrowFeeQuote() {
      calls.push('escrowFeeQuote');
      return {
        ok: true,
        result: {
          sender_meets_reserve_after_fee: false,
        },
      };
    },
    async submitSignedEscrowTransaction() {
      throw new Error('escrow submit should not happen');
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);

  await assert.rejects(
    async () => builder.sendEscrowTransaction('backup-json', 'pf-from', { reviewedQuote: snapshotQuote((await rpc.escrowFeeQuote('pf-from', JSON.stringify({ operation: 'escrow_cancel', escrow_id: 'escrow-1', owner: 'pf-from' }))).result),
      operation: { operation: 'escrow_cancel', escrow_id: 'escrow-1', owner: 'pf-from' },
    }),
    /Insufficient balance for escrow transaction fee and locked amount/,
  );
  assert.deepEqual(calls, ['escrowFeeQuote']);
});

test('sendEscrowTransaction rejects operation substitution before signing', async () => {
  const calls = [];
  const reviewedOperation = {
    operation: 'escrow_create',
    owner: 'pf-from',
    recipient: 'pf-to',
    asset_id: 'PFT',
    amount: 5,
    condition: 'shared-secret',
    finish_after: 0,
    cancel_after: 100,
  };
  const substitutedOperation = {
    ...reviewedOperation,
    recipient: 'pf-attacker',
  };
  const wasm = {
    wallet_sign_escrow_transaction_fields() {
      calls.push('wallet_sign_escrow_transaction_fields');
      throw new Error('escrow signing should not happen');
    },
  };
  const rpc = {
    async escrowFeeQuote() {
      calls.push('escrowFeeQuote');
      return {
        ok: true,
        result: {
          chain_id: quote.chain_id,
          genesis_hash: quote.genesis_hash,
          protocol_version: quote.protocol_version,
          source: 'pf-from',
          minimum_fee: 3,
          sequence: 9,
          operation: substitutedOperation,
          sender_meets_reserve_after_fee: true,
        },
      };
    },
    async submitSignedEscrowTransaction() {
      throw new Error('escrow submit should not happen');
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);

  await assert.rejects(
    async () => builder.sendEscrowTransaction('backup-json', 'pf-from', { reviewedQuote: snapshotQuote((await rpc.escrowFeeQuote('pf-from', JSON.stringify(reviewedOperation), 9)).result),
      operation: reviewedOperation,
    }, { sequence: 9 }),
    /operation does not match/,
  );
  assert.deepEqual(calls, ['escrowFeeQuote']);
});

test('sendEscrowTransaction rejects sequence substitution before signing', async () => {
  const calls = [];
  const operation = {
    operation: 'escrow_cancel',
    escrow_id: 'escrow-1',
    owner: 'pf-from',
  };
  const wasm = {
    wallet_sign_escrow_transaction_fields() {
      calls.push('wallet_sign_escrow_transaction_fields');
      throw new Error('escrow signing should not happen');
    },
  };
  const rpc = {
    async escrowFeeQuote() {
      calls.push('escrowFeeQuote');
      return {
        ok: true,
        result: {
          chain_id: quote.chain_id,
          genesis_hash: quote.genesis_hash,
          protocol_version: quote.protocol_version,
          source: 'pf-from',
          minimum_fee: 3,
          sequence: 10,
          operation,
          sender_meets_reserve_after_fee: true,
        },
      };
    },
    async submitSignedEscrowTransaction() {
      throw new Error('escrow submit should not happen');
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);

  await assert.rejects(
    async () => builder.sendEscrowTransaction('backup-json', 'pf-from', { reviewedQuote: snapshotQuote((await rpc.escrowFeeQuote('pf-from', JSON.stringify(operation), 9)).result), operation }, { sequence: 9 }),
    /sequence does not match/,
  );
  assert.deepEqual(calls, ['escrowFeeQuote']);
});

test('sendOfferTransaction rejects a reserve missed after the native sell lock before signing', async () => {
  const calls = [];
  const wasm = {
    wallet_sign_offer_transaction_fields() {
      calls.push('wallet_sign_offer_transaction_fields');
      throw new Error('offer signing should not happen');
    },
  };
  const rpc = {
    async offerFeeQuote() {
      calls.push('offerFeeQuote');
      return {
        ok: true,
        result: {
          sender_meets_reserve_after_fee: true,
          sender_meets_reserve_after_fee_and_reserve: false,
        },
      };
    },
    async submitSignedOfferTransaction() {
      throw new Error('offer submit should not happen');
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);

  await assert.rejects(
    async () => builder.sendOfferTransaction('backup-json', 'pf-from', { reviewedQuote: snapshotQuote((await rpc.offerFeeQuote('pf-from', JSON.stringify({
        operation: 'offer_create',
        owner: 'pf-from',
        taker_gets_asset_id: 'PFT',
        taker_gets_amount: 1000,
        taker_pays_asset_id: 'asset-1',
        taker_pays_amount: 10,
        expiration_height: 0,
      }))).result),
      operation: {
        operation: 'offer_create',
        owner: 'pf-from',
        taker_gets_asset_id: 'PFT',
        taker_gets_amount: 1000,
        taker_pays_asset_id: 'asset-1',
        taker_pays_amount: 10,
        expiration_height: 0,
      },
    }),
    /Insufficient balance for offer transaction amount and reserve/,
  );
  assert.deepEqual(calls, ['offerFeeQuote']);
});

test('sendOwnedTransfer refuses missing certificate domain before signing or mutation', async () => {
  let signed = false;
  const wasm = {
    wallet_sign_owned_transfer() {
      signed = true;
      throw new Error('must not sign without a certificate domain');
    },
  };
  const rpc = {
    async serverCapabilities() {
      return { owned_lane_enabled: true, owned_certificate_domain: null };
    },
    async ownedSign() {
      throw new Error('must not request votes without a certificate domain');
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);

  await assert.rejects(
    async () => builder.sendOwnedTransfer(
      'backup-json',
      'owner-pk',
      [{ id: 'object-1', version: 1, value: 2_000_001, asset: 'PFT' }],
      'recipient-pk',
      1,
      0.000001,
      [{ node_id: 'validator-0' }], snapshotQuote(await builder.quoteOwned('owned_transfer', 'recipient-pk', 1, 0.000001, 'owner-pk')),
    ),
    /FastPay certificate domain is unavailable/,
  );
  assert.equal(signed, false);
});

test('sendOwnedTransfer v3 requires a cryptographic quorum of durable apply acknowledgements', async () => {
  const calls = [];
  const lockId = '1'.repeat(96);
  const certificateDigest = '2'.repeat(96);
  const terminalStateDigest = '3'.repeat(96);
  const orderDigest = '4'.repeat(96);
  const wasm = {
    wallet_fastpay_transfer_lock_id(orderJson) {
      calls.push(['lock', JSON.parse(orderJson)]);
      return lockId;
    },
    wallet_sign_owned_transfer_v3(backupJson, orderJson, capabilitiesJson) {
      const order = JSON.parse(orderJson);
      calls.push(['sign', backupJson, order, JSON.parse(capabilitiesJson)]);
      return { order, owner_pubkey_hex: 'owner-pk', owner_signature_hex: 'owner-sig' };
    },
    wallet_fastpay_transfer_certificate_digest(certJson) {
      calls.push(['digest', JSON.parse(certJson)]);
      return certificateDigest;
    },
    wallet_verify_fastpay_apply_ack(ackJson, publicKeyHex) {
      const ack = JSON.parse(ackJson);
      calls.push(['verify-ack', ack.validator_id, publicKeyHex]);
      return true;
    },
  };
  const rpc = {
    async ownedRecoveryCapabilities() {
      return { ok: true, result: FASTPAY_V3_CAPABILITIES };
    },
    async ownedSignV3(signedOrderJson, validatorId) {
      const signed = JSON.parse(signedOrderJson);
      assert.equal(signed.order.recovery.lock_id, lockId);
      return { ok: true, result: { validator_id: validatorId, signature_hex: `vote-${validatorId}` } };
    },
    async ownedApplyV3(certJson) {
      const certificate = JSON.parse(certJson);
      return {
        ok: true,
        result: {
          certificate_final: true,
          validators: FASTPAY_V3_VALIDATORS.slice(0, 3).map(validator => ({
            validator_id: validator.node_id,
            ok: true,
            result: {
              schema: 'postfiat-fastpay-apply-ack-v1',
              domain: FASTPAY_V3_CAPABILITIES.domain,
              committee_epoch: FASTPAY_V3_CAPABILITIES.committee_epoch,
              lock_id: certificate.order.recovery.lock_id,
              order_digest: orderDigest,
              certificate_digest: certificateDigest,
              terminal_state_digest: terminalStateDigest,
              validator_id: validator.node_id,
              signature_hex: `ack-${validator.node_id}`,
            },
          })),
        },
      };
    },
    async ownedApply() {
      throw new Error('v3 must not downgrade to legacy apply');
    },
  };
  const builder = new TxBuilder(rpc, () => wasm, memoryRecoveryStore());
  const result = await builder.sendOwnedTransfer(
    'backup-json',
    'owner-pk',
    [{ id: 'object-v3', version: 1, value: 2_000_001, asset: 'PFT' }],
    'recipient-pk',
    1,
    0.000001,
    FASTPAY_V3_VALIDATORS, snapshotQuote(await builder.quoteOwned('owned_transfer', 'recipient-pk', 1, 0.000001, 'owner-pk')),
  );

  assert.equal(result.status, 'finalized');
  assert.equal(result.acknowledgements.length, 3);
  assert.equal(calls.filter(call => call[0] === 'verify-ack').length, 3);
  assert.equal(result.order.recovery.expires_at_height, 110);
  assert.equal(result.order.recovery.recovery_closes_at_height, 120);
});

test('sendOwnedTransfer v3 reports recovery pending instead of success below authenticated apply quorum', async () => {
  const lockId = '1'.repeat(96);
  const certificateDigest = '2'.repeat(96);
  const wasm = {
    wallet_fastpay_transfer_lock_id: () => lockId,
    wallet_sign_owned_transfer_v3(_backupJson, orderJson) {
      return {
        order: JSON.parse(orderJson),
        owner_pubkey_hex: 'owner-pk',
        owner_signature_hex: 'owner-sig',
      };
    },
    wallet_fastpay_transfer_certificate_digest: () => certificateDigest,
    wallet_verify_fastpay_apply_ack: () => true,
  };
  const rpc = {
    async ownedRecoveryCapabilities() {
      return { ok: true, result: FASTPAY_V3_CAPABILITIES };
    },
    async ownedSignV3(_signedOrderJson, validatorId) {
      return { ok: true, result: { validator_id: validatorId, signature_hex: `vote-${validatorId}` } };
    },
    async ownedApplyV3(certJson) {
      const certificate = JSON.parse(certJson);
      return {
        ok: true,
        result: {
          certificate_final: true,
          validators: FASTPAY_V3_VALIDATORS.slice(0, 2).map(validator => ({
            validator_id: validator.node_id,
            ok: true,
            result: {
              schema: 'postfiat-fastpay-apply-ack-v1',
              domain: FASTPAY_V3_CAPABILITIES.domain,
              committee_epoch: 7,
              lock_id: certificate.order.recovery.lock_id,
              order_digest: '4'.repeat(96),
              certificate_digest: certificateDigest,
              terminal_state_digest: '3'.repeat(96),
              validator_id: validator.node_id,
              signature_hex: `ack-${validator.node_id}`,
            },
          })),
        },
      };
    },
  };
  const builder = new TxBuilder(rpc, () => wasm, memoryRecoveryStore());
  await assert.rejects(
    async () => builder.sendOwnedTransfer(
      'backup-json',
      'owner-pk',
      [{ id: 'object-v3', version: 1, value: 2_000_001, asset: 'PFT' }],
      'recipient-pk',
      1,
      0.000001,
      FASTPAY_V3_VALIDATORS, snapshotQuote(await builder.quoteOwned('owned_transfer', 'recipient-pk', 1, 0.000001, 'owner-pk')),
    ),
    error => error?.code === 'fastpay_recovery_pending'
      && error?.recovery?.certificate?.order?.recovery?.lock_id === lockId,
  );
});

function fastPayDelivery({ unwrap = false, durable = false } = {}) {
  const { domain, committee_epoch, quorum } = FASTPAY_V3_CAPABILITIES;
  const lock_id = '1'.repeat(96);
  const digest = '2'.repeat(96);
  const calls = [];
  const replies = [];
  const rpc = new RpcClient('ws://127.0.0.1:18793');
  const committee = { committee_epoch, registry_root: domain.registry_id, validators: FASTPAY_V3_VALIDATORS, quorum };
  rpc.call = async (method, params) => {
    calls.push({ method, params });
    switch (method) {
      case 'owned_recovery_capabilities':
        return { ok: true, result: { ...FASTPAY_V3_CAPABILITIES, durable_enqueue: durable } };
      case 'fastpay_recovery_committee':
        return { ok: true, result: { committee } };
      case 'owned_sign_v3':
      case 'owned_unwrap_sign_v3':
        return { ok: true, result: { validator_id: params.validator_id, signature_hex: 'vote' } };
      case 'owned_apply_v3':
      case 'owned_unwrap_apply_v3':
        return replies.shift();
      default: throw new Error('Unexpected RPC ' + method);
    }
  };
  const sign = (_, json) => {
    calls.push({ method: 'sign' });
    return { order: parseRpcJsonWithBigInts(json), owner_pubkey_hex: 'owner', owner_signature_hex: 'signature' };
  };
  const builder = new TxBuilder(rpc, () => ({
    wallet_fastpay_transfer_lock_id: () => lock_id,
    wallet_fastpay_unwrap_lock_id: () => lock_id,
    wallet_sign_owned_transfer_v3: sign,
    wallet_sign_owned_unwrap_v3: sign,
    wallet_fastpay_transfer_certificate_digest: () => digest,
    wallet_fastpay_unwrap_certificate_digest: () => digest,
    wallet_verify_fastpay_apply_ack: json => JSON.parse(json).signature_hex === 'valid',
    wallet_transaction_id: () => 'tx',
  }), memoryRecoveryStore());
  const acks = FASTPAY_V3_VALIDATORS.slice(0, quorum).map(({ node_id }) => ({
    schema: 'postfiat-fastpay-apply-ack-v1', domain: { registry_id: domain.registry_id, ...domain },
    committee_epoch, lock_id, validator_id: node_id,
    certificate_digest: digest, order_digest: '3'.repeat(96), terminal_state_digest: '4'.repeat(96), signature_hex: 'valid',
  }));
  const direct = {
    schema: 'postfiat-fastpay-certificate-finality-v1', certificate_final: true,
    certificate_quorum: quorum, apply_acknowledgements: acks, committee_epoch,
    method: unwrap ? 'owned_unwrap_apply_v3' : 'owned_apply_v3',
  };
  const send = async () => {
    const quote = await builder.quoteOwned(unwrap ? 'unwrap' : 'owned_transfer', 'recipient', 1, 0, 'owner');
    const inputs = [{ id: 'input', version: 1, asset: 'PFT', value: 50_000_000_000_000_001n }];
    return builder[unwrap ? 'unwrapOwnedTransfer' : 'sendOwnedTransfer'](
      'fixture', 'owner', inputs, 'recipient', 1, 0, FASTPAY_V3_VALIDATORS, snapshotQuote(quote),
    );
  };
  return { builder, calls, replies, send, acks, direct, committee };
}

const custody = {
  schema: 'postfiat-fastpay-durable-certificate-v1', durable: true, durable_enqueued: true,
  apply_pending: false, applied_final: true, finality_status: 'applied',
};

function recoveryResponse(status) {
  const fields = { status, reveal_status: status, certificate_final: false, applied_final: status === 'confirmed' };
  return status === 'confirmed'
    ? { ok: true, result: { ...fields, settled: true, finality_status: status, apply_acknowledgements: [] } }
    : { ok: false, error: { ...fields, code: 'fastpay_recovery_' + status } };
}

for (const unwrap of [false, true]) {
  const operation = unwrap ? 'unwrap' : 'transfer';
  test(`W3 ${operation} verifies the proxy's signed apply_acknowledgements before reporting validator acceptance`, async () => {
    const { send, replies, direct, calls } = fastPayDelivery({ unwrap });
    replies.push({ ok: true, result: direct });
    const result = await send();
    assert.equal(result.status, 'finalized');
    assert.equal(result.acknowledgements.length, 3);
    assert.deepEqual(Object.keys(calls.at(-1).params), ['cert_json']);
  });

  test(`W3 ${operation} replays identical cert_json through pending recovery and reload without signing again`, async () => {
    const { builder, calls, replies, send, direct } = fastPayDelivery({ unwrap, durable: true });
    replies.push(unwrap ? recoveryResponse('pending') : { ok: true, result: custody },
      ...['pending', 'revealed', 'unfiled', 'awaiting_decision'].map(recoveryResponse),
      { ok: false, error: { code: 'rpc_timeout' } }, { ok: true, result: direct });
    let raw;
    const storage = { getItem: () => raw, setItem: (_, value) => { raw = value; } };
    await assert.rejects(send(), error => {
      assert.ok(error instanceof FastPayRecoveryPendingError);
      saveFastPayRecovery(storage, 'owner', error.recovery);
      return true;
    });
    const [{ pending }] = loadFastPayRecoveries(storage, 'owner');
    const first = calls.at(-1).params;
    assert.equal(first.return_on_durable_enqueue, unwrap ? undefined : true);
    while (replies.length > 1) {
      assert.equal((await builder.recoverFastPay(pending)).status, 'pending');
    }
    assert.equal((await builder.recoverFastPay(pending)).status, 'finalized');
    const applies = calls.filter(c => c.method === direct.method);
    assert.equal(applies.length, 7);
    for (const retry of applies.slice(1)) assert.deepEqual(retry.params, { cert_json: first.cert_json });
    assert.equal(calls.filter(c => c.method === 'sign').length, 1);
    assert.equal(calls.filter(c => c.method.endsWith('_sign_v3')).length, 4);
  });
}

test('W3 even a full row quorum cannot finalize custody, undecided recovery, or a missing or nonboolean flag', async () => {
  for (const fields of [
    {}, { certificate_final: 'true' }, { certificate_final: false }, custody,
    { durable_enqueued: true }, { schema: custody.schema },
    ...['pending', 'revealed', 'unfiled', 'awaiting_decision'].map(status => ({ status, certificate_final: false })),
  ]) {
    const { send, replies, acks } = fastPayDelivery();
    const validators = acks.map(result => ({
      validator_id: result.validator_id, ok: true, result: { ...result, domain: FASTPAY_V3_CAPABILITIES.domain },
    }));
    replies.push({ ok: true, result: { ...fields, validators } });
    await assert.rejects(send(), FastPayRecoveryPendingError, JSON.stringify(fields));
  }
});

test('W3 a proxy final flag cannot replace distinct matching signatures or the original committee on replay', async () => {
  for (const bad of ['duplicate', { signature_hex: 'bad' }, { terminal_state_digest: 'other' }, { certificate_digest: 'other' }]) {
    const { send, replies, acks, direct, builder, committee } = fastPayDelivery();
    const third = bad === 'duplicate' ? acks[0] : { ...acks[2], ...bad };
    replies.push({ ok: true, result: { ...direct, apply_acknowledgements: [acks[0], acks[1], third] } });
    let pending;
    await assert.rejects(send(), error => {
      pending = error.recovery;
      return error instanceof FastPayRecoveryPendingError;
    });
    committee.registry_root = '5'.repeat(96);
    replies.push({ ok: true, result: direct });
    assert.equal((await builder.recoverFastPay(pending)).status, 'pending');
  }
});

for (const status of ['expired', 'retired']) {
  test(`W3 ${status} is distinct on first apply, proxy replay and chain status`, async () => {
    const { send, replies, builder } = fastPayDelivery();
    replies.push(recoveryResponse(status), recoveryResponse(status));
    const result = await send();
    assert.equal(result.status, status);
    assert.equal((await builder.recoverFastPay({ certificate: result.cert })).status, status);
    const chain = new TxBuilder({
      ownedRecoveryCapabilities: async () => ({ ok: true, result: FASTPAY_V3_CAPABILITIES }),
      ownedRecoveryStatus: async () => ({ ok: true, result: { status } }),
    });
    assert.equal((await chain.recoverFastPay({ certificate: result.cert })).status, status);
  });
}

test('W3 a retained reveal stays pending without a second filing before close', async () => {
  for (const status of ['certificate_revealed', 'revealed']) {
    const builder = new TxBuilder({
      ownedRecoveryCapabilities: async () => ({ ok: true, result: { ...FASTPAY_V3_CAPABILITIES, current_height: 115 } }),
      ownedRecoveryStatus: async () => ({ ok: true, result: { status } }),
      submitFastlanePrimary: async () => assert.fail('should wait on the existing recovery'),
    }, () => ({}));
    const certificate = { order: { recovery: { lock_id: 'lock', expires_at_height: 110, recovery_closes_at_height: 120 } } };
    assert.equal((await builder.recoverFastPay({ certificate })).status, 'certificate_revealed');
  }
});

test('W3 a confirmation for a different lock cannot settle a pending payment', async () => {
  const builder = new TxBuilder({
    ownedRecoveryCapabilities: async () => ({ ok: true, result: FASTPAY_V3_CAPABILITIES }),
    ownedRecoveryStatus: async () => ({ ok: true, result: { status: 'confirmed', lock_id: 'other' } }),
  });
  const certificate = { order: { recovery: { lock_id: 'lock', expires_at_height: 110 } } };
  assert.equal((await builder.recoverFastPay({ certificate })).status, 'pending');
});

test('W3 legacy transfer and unwrap preserve explicit recovery states and never infer finality from counts', async () => {
  for (const unwrap of [false, true]) {
    const sign = () => ({ owner_pubkey_hex: 'owner', owner_signature_hex: 'sig' });
    const vote = async (_, validator_id) => ({ ok: true, result: { validator_id, signature_hex: 'vote' } });
    for (const status of ['pending', 'revealed', 'confirmed', 'cancelled', 'expired', 'retired', null]) {
      const apply = async () => status ? recoveryResponse(status) : { ok: true, result: { applied_count: 4 } };
      const builder = new TxBuilder({
        serverCapabilities: fastPayCapabilities, ownedSign: vote, ownedUnwrapSign: vote,
        ownedApply: apply, ownedUnwrapApply: apply,
      }, () => ({ wallet_sign_owned_transfer: sign, wallet_sign_owned_unwrap: sign }));
      const quote = await builder.quoteOwned(unwrap ? 'unwrap' : 'owned_transfer', 'recipient', 1, 0, 'owner');
      const result = await builder[unwrap ? 'unwrapOwnedTransfer' : 'sendOwnedTransfer'](
        'fixture', 'owner', [{ id: 'object', value: 2000000, version: 1, asset: 'PFT' }],
        'recipient', 1, 0, FASTPAY_V3_VALIDATORS, snapshotQuote(quote),
      );
      assert.equal(result.status, ['expired', 'retired'].includes(status) ? status : 'pending');
    }
  }
});

test('recoverFastPay reveals a retained quorum certificate and gates on its accepted receipt code', async () => {
  const certificate = {
    order: {
      domain: FASTPAY_V3_CAPABILITIES.domain,
      recovery: {
        schema: 'postfiat-fastpay-order-recovery-v1',
        committee_epoch: 7,
        lock_id: '1'.repeat(96),
        valid_from_height: 100,
        expires_at_height: 110,
        recovery_closes_at_height: 120,
      },
      inputs: [{ id: 'object-v3', version: 1 }],
      outputs: [{ owner_pubkey_hex: 'recipient-pk', value: 1, asset: 'PFT' }],
      fee: 0,
      nonce: 1,
      memos: [],
    },
    owner_pubkey_hex: 'owner-pk',
    owner_signature_hex: 'owner-sig',
    votes: FASTPAY_V3_VALIDATORS.slice(0, 3).map(validator => ({
      validator_id: validator.node_id,
      signature_hex: `vote-${validator.node_id}`,
    })),
  };
  const rpc = {
    async ownedRecoveryCapabilities() {
      return {
        ok: true,
        result: { ...FASTPAY_V3_CAPABILITIES, current_height: 111 },
      };
    },
    async ownedRecoveryStatus(lockId) {
      return { ok: true, result: { status: 'open_or_unknown', lock_id: lockId } };
    },
    async submitFastlanePrimary(transactionJson) {
      const transaction = JSON.parse(transactionJson);
      assert.deepEqual(transaction, {
        operation: {
          kind: 'fast_pay_recovery_reveal',
          certificate: { operation: 'transfer', certificate },
        },
      });
      return { ok: true, result: { tx_id: 'reveal-tx' } };
    },
  };
  const builder = new TxBuilder(rpc, async () => ({ wallet_transaction_id: () => 'reveal-tx' }));
  builder.pollReceipt = async txId => ({
    tx_id: txId,
    accepted: true,
    code: 'fastpay_recovery_certificate_revealed',
  });
  const result = await builder.recoverFastPay({ certificate });
  assert.equal(result.status, 'certificate_revealed');
  assert.equal(result.next_action_height, 120);
});

test('recoverFastPay orders bounded cancellation for a partial lock and never accepts an unknown receipt', async () => {
  const signedOrder = {
    operation: 'transfer',
    signed_order: {
      order: {
        domain: FASTPAY_V3_CAPABILITIES.domain,
        recovery: {
          schema: 'postfiat-fastpay-order-recovery-v1',
          committee_epoch: 7,
          lock_id: '1'.repeat(96),
          valid_from_height: 100,
          expires_at_height: 110,
          recovery_closes_at_height: 120,
        },
        inputs: [{ id: 'object-v3', version: 1 }],
        outputs: [{ owner_pubkey_hex: 'recipient-pk', value: 1, asset: 'PFT' }],
        fee: 0,
        nonce: 1,
        memos: [],
      },
      owner_pubkey_hex: 'owner-pk',
      owner_signature_hex: 'owner-sig',
    },
  };
  let submitted = null;
  const rpc = {
    async ownedRecoveryCapabilities() {
      return {
        ok: true,
        result: { ...FASTPAY_V3_CAPABILITIES, current_height: 120 },
      };
    },
    async ownedRecoveryStatus() {
      return { ok: true, result: { status: 'open_or_unknown' } };
    },
    async submitFastlanePrimary(transactionJson) {
      submitted = JSON.parse(transactionJson);
      return { ok: true, result: { tx_id: 'decision-tx' } };
    },
  };
  const builder = new TxBuilder(rpc, async () => ({ wallet_transaction_id: () => 'decision-tx' }));
  builder.pollReceipt = async () => ({ accepted: null, code: 'unknown' });
  await assert.rejects(
    async () => builder.recoverFastPay({ signed_order: signedOrder }, { cancel: true }),
    error => error?.code === 'fastpay_recovery_pending',
  );
  assert.equal(submitted.operation.kind, 'fast_pay_recovery_decision');
  assert.equal(submitted.operation.request.submitted_at_height, 121);
  assert.deepEqual(submitted.operation.request.signed_order, signedOrder);
});

test('recoverFastPay files at expiry and redeems a missed certificate after close without cancelling', async () => {
  const certificate = { order: { recovery: {
    lock_id: 'lock', owner_key_epoch: 1, committee_epoch: 1, expires_at_height: 6, recovery_closes_at_height: 8,
  } } };
  let height = 6;
  const rpc = {
    status: async () => ({ ok: true, result: { block_height: height } }),
    fastpayRecoveryCommittee: async () => ({ ok: true, result: { height, committee: {} } }),
    ownedRecoveryStatus: async () => ({ ok: true, result: { status: 'open_or_unknown' } }),
    async submitFastlanePrimary(json) {
      assert.equal(JSON.parse(json).operation.kind, 'fast_pay_recovery_reveal');
      return { ok: true, result: { tx_id: 'claim' } };
    },
  };
  const builder = new TxBuilder(rpc, async () => ({
    wallet_build_fastpay_recovery_filing: (_, json) => json,
    wallet_transaction_id: () => 'claim',
  }));
  builder.pollReceipt = async tx_id => ({ tx_id, accepted: true, code: 'fastpay_recovery_certificate_revealed' });
  assert.equal((await builder.recoverFastPay({ certificate })).status, 'certificate_revealed');
  height = 100;
  builder.pollReceipt = async tx_id => ({ tx_id, accepted: true, code: 'fastpay_recovery_confirmed' });
  assert.equal((await builder.recoverFastPay({ certificate })).status, 'pending');
  builder.pollReceipt = async () => ({ tx_id: 'wrong', accepted: true, code: 'fastpay_recovery_confirmed' });
  await assert.rejects(builder.recoverFastPay({ certificate }), FastPayRecoveryPendingError);
});

test('a refused root reveal retains the pending recovery for retry', async () => {
  const pending = { certificate: { order: { recovery: {
    lock_id: 'lock', owner_key_epoch: 1, committee_epoch: 1, expires_at_height: 6, recovery_closes_at_height: 10,
  } } } };
  const rpc = {
    status: async () => ({ ok: true, result: { block_height: 7 } }),
    fastpayRecoveryCommittee: async () => ({ ok: true, result: { height: 7, committee: {} } }),
    ownedRecoveryStatus: async () => ({ ok: true, result: { status: 'open_or_unknown' } }),
  };
  const builder = new TxBuilder(rpc, async () => ({
    wallet_build_fastpay_recovery_filing() { throw new Error('under quorum'); },
  }));
  await assert.rejects(builder.recoverFastPay(pending), error =>
    error instanceof FastPayRecoveryPendingError && error.recovery === pending && /under quorum/.test(error.message));
});

test('root recovery submits and identifies the SDK filing using the attesting epoch after rotation', async () => {
  const validators = Array.from({ length: 7 }, (_, i) => ({ validator_id: `v${i}` }));
  const committee = epoch => ({ committee_epoch: epoch, valid_from_height: epoch === 1 ? 1 : 11,
    new_orders_through_height: epoch === 1 ? 10 : 20, validators, quorum: 5 });
  const certificate = { order: { recovery: { owner_key_epoch: 0, committee_epoch: 1, lock_id: 'lock',
    expires_at_height: 6, recovery_closes_at_height: 10 } }, votes: validators };
  const requests = [];
  let height = 7;
  let submitted;
  const rpc = {
    async status() { return { ok: true, result: { block_height: height } }; },
    async fastpayRecoveryCommittee(epoch) {
      return epoch <= 2 ? { ok: true, result: { committee: committee(epoch), height } }
        : { ok: false, error: { code: 'fastpay_recovery_committee_unknown_epoch' } };
    },
    async ownedRecoveryStatus() { return { ok: true, result: { status: 'open_or_unknown' } }; },
    async ownedCancelAttestV3(_order, id, epoch) {
      assert.equal(epoch, 2);
      requests.push(id);
      return { ok: true, result: { validator_id: id } };
    },
    async submitFastlanePrimary(json) { submitted = json; return { ok: true, result: { tx_id: 'filing' } }; },
  };
  const epochs = [];
  const compactArgs = [];
  const wasm = {
    wallet_build_fastpay_recovery_filing(roster, json, compact) {
      epochs.push(JSON.parse(roster).committee_epoch);
      compactArgs.push(compact);
      const tx = JSON.parse(json);
      const op = tx.operation;
      const responses = op.request ? op.request.cancel_attestations : op.certificate.certificate.votes;
      assert.equal(responses.length, 7);
      responses.length = 5;
      return JSON.stringify(tx);
    },
    wallet_transaction_id(_kind, json) { assert.equal(json, submitted); return 'filing'; },
  };
  const builder = new TxBuilder(rpc, async () => wasm);
  builder.pollReceipt = async tx_id => ({ tx_id, accepted: true,
    code: height === 7 ? 'fastpay_recovery_certificate_revealed' : 'fastpay_recovery_cancelled' });
  assert.equal((await builder.recoverFastPay({ certificate })).status, 'certificate_revealed');
  assert.equal(JSON.parse(submitted).operation.certificate.certificate.votes.length, 5);
  // After both order windows have ended, epoch 2 is still the cancellation witness.
  height = 30;
  assert.equal((await builder.recoverFastPay({ signed_order: builder.fastPaySignedOrderFromCertificate(certificate) }, { cancel: true })).status, 'pending');
  assert.equal(JSON.parse(submitted).operation.request.cancel_attestations.length, 5);
  assert.deepEqual(requests, validators.map(v => v.validator_id));
  assert.deepEqual(epochs, [1, 2]);
  assert.deepEqual(compactArgs, [false, false]);
});

test('root recovery gates reveal, cancel, and confirmation tags on compact activation height', async () => {
  const validators = Array.from({ length: 7 }, (_, i) => ({ validator_id: `v${i}` }));
  const committee = {
    committee_epoch: 1,
    valid_from_height: 1,
    new_orders_through_height: 100,
    validators,
    quorum: 5,
  };
  const certificate = {
    order: {
      recovery: {
        owner_key_epoch: 1,
        committee_epoch: 1,
        lock_id: 'lock-compact-gate',
        expires_at_height: 6,
        recovery_closes_at_height: 10,
      },
    },
    votes: validators,
  };

  let height = 7;
  let activationHeight = 20;
  let recoveryStatus = 'open_or_unknown';
  let submitted = null;
  const filingCalls = [];
  const confirmCalls = [];

  const rpc = {
    async status() {
      return {
        ok: true,
        result: {
          block_height: height,
          ...(activationHeight !== undefined
            ? { fastpay_compact_recovery_activation_height: activationHeight }
            : {}),
        },
      };
    },
    async fastpayRecoveryCommittee() { return { ok: true, result: { committee, height } }; },
    async ownedRecoveryStatus() { return { ok: true, result: { status: recoveryStatus } }; },
    async ownedCancelAttestV3(_order, id) { return { ok: true, result: { validator_id: id } }; },
    async submitFastlanePrimary(json) { submitted = json; return { ok: true, result: { tx_id: 'filing-id' } }; },
  };
  const wasm = {
    wallet_build_fastpay_recovery_filing(_roster, json, compact) {
      filingCalls.push(compact);
      const tx = JSON.parse(json);
      if (compact) {
        const compactKind = tx.operation.kind === 'fast_pay_recovery_reveal'
          ? 'fast_pay_compact_recovery_reveal'
          : 'fast_pay_compact_recovery_decision';
        return JSON.stringify({ operation: { kind: compactKind, compact: 'AAAA' } });
      }
      return json;
    },
    wallet_build_fastpay_recovery_confirmation(json, compact) {
      confirmCalls.push(compact);
      if (compact) {
        return JSON.stringify({ operation: { kind: 'fast_pay_compact_recovery_decision', compact: 'BBBB' } });
      }
      return json;
    },
    wallet_transaction_id(_kind, json) { assert.equal(json, submitted); return 'filing-id'; },
  };
  const builder = new TxBuilder(rpc, async () => wasm);
  builder.pollReceipt = async tx_id => ({
    tx_id,
    accepted: true,
    code: recoveryStatus === 'certificate_revealed'
      ? 'fastpay_recovery_confirmed'
      : height < 10
        ? 'fastpay_recovery_certificate_revealed'
        : 'fastpay_recovery_cancelled',
  });

  // Pre-activation (next height 8 < 20): reveal uses legacy tag 6.
  assert.equal((await builder.recoverFastPay({ certificate })).status, 'certificate_revealed');
  assert.equal(JSON.parse(submitted).operation.kind, 'fast_pay_recovery_reveal');

  recoveryStatus = 'certificate_revealed';
  submitted = null;
  assert.equal((await builder.recoverFastPay({ certificate })).status, 'certificate_revealed');
  assert.equal(submitted, null);

  // Pre-activation confirmation (next height 11 < 20): confirmation uses legacy tag 7.
  height = 10;
  recoveryStatus = 'certificate_revealed';
  assert.equal((await builder.recoverFastPay({ certificate })).status, 'pending');
  assert.equal(JSON.parse(submitted).operation.kind, 'fast_pay_recovery_decision');

  // Pre-activation witnessed cancel (next height 11 < 20): cancel uses legacy tag 7.
  recoveryStatus = 'open_or_unknown';
  assert.equal((await builder.recoverFastPay({ signed_order: builder.fastPaySignedOrderFromCertificate(certificate) }, { cancel: true })).status, 'pending');
  assert.equal(JSON.parse(submitted).operation.kind, 'fast_pay_recovery_decision');

  // Post-activation (next height 8 >= 8): reveal uses compact tag 9.
  height = 7;
  activationHeight = 8;
  assert.equal((await builder.recoverFastPay({ certificate })).status, 'certificate_revealed');
  assert.equal(JSON.parse(submitted).operation.kind, 'fast_pay_compact_recovery_reveal');

  // Post-activation witnessed cancel (next height 11 >= 8): cancel uses compact tag 10.
  height = 10;
  assert.equal((await builder.recoverFastPay({ signed_order: builder.fastPaySignedOrderFromCertificate(certificate) }, { cancel: true })).status, 'pending');
  assert.equal(JSON.parse(submitted).operation.kind, 'fast_pay_compact_recovery_decision');

  // Post-activation witness-free confirmation (next height 11 >= 8): MUST use compact tag 10, never legacy tag 7.
  recoveryStatus = 'certificate_revealed';
  assert.equal((await builder.recoverFastPay({ certificate })).status, 'pending');
  assert.equal(JSON.parse(submitted).operation.kind, 'fast_pay_compact_recovery_decision');
  assert.deepEqual(filingCalls, [false, false, true, true]);
  assert.deepEqual(confirmCalls, [false, true]);

  // Post-activation confirmation fails closed (never falls back to legacy tag 7) if WASM lacks confirmation encoder.
  const legacyWasmBuilder = new TxBuilder(rpc, async () => ({
    wallet_build_fastpay_recovery_filing: wasm.wallet_build_fastpay_recovery_filing,
    wallet_transaction_id: wasm.wallet_transaction_id,
  }));
  await assert.rejects(
    legacyWasmBuilder.recoverFastPay({ certificate }),
    error => error instanceof FastPayRecoveryPendingError && /compact FastPay recovery confirmations/.test(error.message),
  );

  // Pre-activation fails closed if an outdated WASM silently ignores `compact=false` and emits a compact tag.
  height = 7;
  activationHeight = undefined;
  recoveryStatus = 'open_or_unknown';
  const buggyWasmBuilder = new TxBuilder(rpc, async () => ({
    wallet_build_fastpay_recovery_filing: () => JSON.stringify({
      operation: { kind: 'fast_pay_compact_recovery_reveal', compact: 'AAAA' },
    }),
  }));
  await assert.rejects(
    buggyWasmBuilder.recoverFastPay({ certificate }),
    error => error instanceof FastPayRecoveryPendingError && /form mismatch/.test(error.message),
  );

  // Unavailable status RPC fails closed so root recovery never guesses compact activation state.
  const noStatusBuilder = new TxBuilder({
    ...rpc,
    status: async () => ({ ok: false, error: { code: 'status_unavailable', message: 'offline' } }),
  }, async () => wasm);
  await assert.rejects(
    noStatusBuilder.recoverFastPay({ certificate }),
    error => error instanceof FastPayRecoveryPendingError && /requires chain status/.test(error.message),
  );

  // An unsigned terminal answer cannot substitute for a missing chain status.
  const terminalWhileStatusDownBuilder = new TxBuilder({
    ...rpc,
    status: async () => { throw new Error('status transport down'); },
    ownedRecoveryStatus: async () => ({ ok: true, result: { status: 'confirmed' } }),
  }, async () => wasm);
  await assert.rejects(terminalWhileStatusDownBuilder.recoverFastPay({ certificate }), /requires chain status/);

  // Divergent committee vs status heights straddling compact activation height fail closed.
  const straddleBuilder = new TxBuilder({
    ...rpc,
    status: async () => ({ ok: true, result: { block_height: 19, fastpay_compact_recovery_activation_height: 21 } }),
    fastpayRecoveryCommittee: async () => ({ ok: true, result: { committee, height: 20 } }),
    ownedRecoveryStatus: async () => ({ ok: true, result: { status: 'open_or_unknown' } }),
  }, async () => wasm);
  await assert.rejects(
    straddleBuilder.recoverFastPay({ certificate }),
    error => error instanceof FastPayRecoveryPendingError && /straddle compact recovery activation/.test(error.message),
  );
});

test('sendOwnedTransfer collects FastPay quorum without waiting for slow validator', async () => {
  const calls = [];
  const validators = Array.from({ length: 6 }, (_, index) => ({ node_id: `validator-${index}` }));
  const wasm = {
    wallet_sign_owned_transfer(backupJson, orderJson) {
      calls.push(['wallet_sign_owned_transfer', backupJson, JSON.parse(orderJson)]);
      return {
        owner_pubkey_hex: 'owner-pk',
        owner_signature_hex: 'owner-sig',
      };
    },
  };
  const rpc = {
    serverCapabilities: fastPayCapabilities,
    async ownedSign(orderJson, validatorId) {
      calls.push(['ownedSign', validatorId, JSON.parse(orderJson)]);
      if (validatorId === 'validator-5') {
        return new Promise(() => {});
      }
      return {
        ok: true,
        result: {
          validator_id: validatorId,
          signature_hex: `sig-${validatorId}`,
        },
      };
    },
    async ownedApply(certJson) {
      const cert = JSON.parse(certJson);
      calls.push(['ownedApply', cert.votes.map(vote => vote.validator_id)]);
      return { ok: true, result: { applied_count: 6 } };
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);

  const result = await builder.sendOwnedTransfer(
    'backup-json',
    'owner-pk',
    [{ id: 'object-1', version: 1, value: 2_000_001, asset: 'PFT' }],
    'recipient-pk',
    1,
    0.000001,
    validators, snapshotQuote(await builder.quoteOwned('owned_transfer', 'recipient-pk', 1, 0.000001, 'owner-pk')),
  );

  assert.equal(result.votes.length, 5);
  assert.deepEqual(result.votes.map(vote => vote.validator_id), [
    'validator-0',
    'validator-1',
    'validator-2',
    'validator-3',
    'validator-4',
  ]);
  assert.deepEqual(calls.at(-1), [
    'ownedApply',
    ['validator-0', 'validator-1', 'validator-2', 'validator-3', 'validator-4'],
  ]);
  const signCalls = calls.filter(call => call[0] === 'ownedSign');
  assert.equal(signCalls.length, 6);
  for (const [, , envelope] of signCalls) {
    assert.deepEqual(envelope, {
      order: result.order,
      owner_pubkey_hex: 'owner-pk',
      owner_signature_hex: 'owner-sig',
    });
  }
});

test('sendOwnedTransfer rejects fewer than FastPay quorum votes', async () => {
  const validators = Array.from({ length: 6 }, (_, index) => ({ node_id: `validator-${index}` }));
  const wasm = {
    wallet_sign_owned_transfer() {
      return {
        owner_pubkey_hex: 'owner-pk',
        owner_signature_hex: 'owner-sig',
      };
    },
  };
  const rpc = {
    serverCapabilities: fastPayCapabilities,
    async ownedSign(_orderJson, validatorId) {
      if (['validator-0', 'validator-1', 'validator-2', 'validator-3'].includes(validatorId)) {
        return {
          ok: true,
          result: {
            validator_id: validatorId,
            signature_hex: `sig-${validatorId}`,
          },
        };
      }
      throw new Error('vote unavailable');
    },
    async ownedApply() {
      throw new Error('ownedApply must not run without quorum');
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);

  await assert.rejects(
    async () => builder.sendOwnedTransfer(
      'backup-json',
      'owner-pk',
      [{ id: 'object-1', version: 1, value: 2_000_001, asset: 'PFT' }],
      'recipient-pk',
      1,
      0.000001,
      validators, snapshotQuote(await builder.quoteOwned('owned_transfer', 'recipient-pk', 1, 0.000001, 'owner-pk')),
    ),
    /FastPay collected 4 validator votes, need 5/,
  );
});

test('sendOwnedTransfer retries another owned object when validators refuse a stale lock', async () => {
  const calls = [];
  const validators = Array.from({ length: 6 }, (_, index) => ({ node_id: `validator-${index}` }));
  const wasm = {
    wallet_sign_owned_transfer(backupJson, orderJson) {
      const order = JSON.parse(orderJson);
      calls.push(['wallet_sign_owned_transfer', backupJson, order.inputs[0].id]);
      return {
        owner_pubkey_hex: 'owner-pk',
        owner_signature_hex: `owner-sig-${order.inputs[0].id}`,
      };
    },
  };
  const rpc = {
    serverCapabilities: fastPayCapabilities,
    async ownedSign(orderJson, validatorId) {
      const { order } = JSON.parse(orderJson);
      calls.push(['ownedSign', validatorId, order.inputs[0].id]);
      if (order.inputs[0].id === 'locked-object') {
        return {
          ok: false,
          error: {
            code: 'owned_sign_failed',
            message: 'owned-sign refused: input locked-object v1 is locked by a different order',
          },
        };
      }
      return {
        ok: true,
        result: {
          validator_id: validatorId,
          signature_hex: `sig-${validatorId}`,
        },
      };
    },
    async ownedApply(certJson) {
      const cert = JSON.parse(certJson);
      calls.push(['ownedApply', cert.order.inputs[0].id, cert.votes.map(vote => vote.validator_id)]);
      return { ok: true, result: { applied_count: 5 } };
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);

  const result = await builder.sendOwnedTransfer(
    'backup-json',
    'owner-pk',
    [
      { id: 'locked-object', version: 1, value: 2_000_001, asset: 'PFT' },
      { id: 'fresh-object', version: 1, value: 2_000_001, asset: 'PFT' },
    ],
    'recipient-pk',
    1,
    0.000001,
    validators, snapshotQuote(await builder.quoteOwned('owned_transfer', 'recipient-pk', 1, 0.000001, 'owner-pk')),
  );

  assert.equal(result.input.id, 'fresh-object');
  assert.equal(result.attempts.length, 2);
  assert.equal(result.attempts[0].input_id, 'locked-object');
  assert.equal(result.attempts[0].votes, 0);
  assert.equal(result.attempts[0].failures.length, 6);
  assert.equal(result.votes.length, 5);
  assert.deepEqual(calls.at(-1), [
    'ownedApply',
    'fresh-object',
    ['validator-0', 'validator-1', 'validator-2', 'validator-3', 'validator-4'],
  ]);
});

test('sendOwnedTransfer signs locally and never sends the wallet backup to the proxy', async () => {
  const validators = Array.from({ length: 6 }, (_, index) => ({ node_id: `validator-${index}` }));
  let localSignerBackup = null;
  const wasm = {
    wallet_sign_owned_transfer(backupJson, orderJson) {
      localSignerBackup = backupJson;
      return {
        order: JSON.parse(orderJson),
        owner_pubkey_hex: 'owner-pk',
        owner_signature_hex: 'local-owner-sig',
      };
    },
  };
  const rpc = {
    serverCapabilities: fastPayCapabilities,
    async walletSignOwnedTransfer() {
      throw new Error('wallet backup crossed the self-custody boundary');
    },
    async ownedSign(_orderJson, validatorId) {
      return {
        ok: true,
        result: {
          validator_id: validatorId,
          signature_hex: `sig-${validatorId}`,
        },
      };
    },
    async ownedApply(certJson) {
      const cert = JSON.parse(certJson);
      assert.equal(cert.owner_signature_hex, 'local-owner-sig');
      return { ok: true, result: { applied_count: 5 } };
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);

  const result = await builder.sendOwnedTransfer(
    'backup-json',
    'owner-pk',
    [{ id: 'object-1', version: 1, value: 2_000_001, asset: 'PFT' }],
    'recipient-pk',
    1,
    0.000001,
    validators, snapshotQuote(await builder.quoteOwned('owned_transfer', 'recipient-pk', 1, 0.000001, 'owner-pk')),
  );

  assert.equal(localSignerBackup, 'backup-json');
  assert.equal(result.cert.owner_signature_hex, 'local-owner-sig');
});

test('unwrapOwnedTransfer signs amount-based unwrap and applies quorum certificate', async () => {
  const calls = [];
  const validators = Array.from({ length: 6 }, (_, index) => ({ node_id: `validator-${index}` }));
  const wasm = {
    wallet_sign_owned_unwrap(backupJson, orderJson) {
      const order = JSON.parse(orderJson);
      calls.push(['wallet_sign_owned_unwrap', backupJson, order]);
      return {
        owner_pubkey_hex: 'owner-pk',
        owner_signature_hex: 'owner-unwrap-sig',
      };
    },
  };
  const rpc = {
    serverCapabilities: fastPayCapabilities,
    async ownedUnwrapSign(orderJson, validatorId) {
      calls.push(['ownedUnwrapSign', validatorId, JSON.parse(orderJson)]);
      if (validatorId === 'validator-5') {
        return new Promise(() => {});
      }
      return {
        ok: true,
        result: {
          validator_id: validatorId,
          signature_hex: `sig-${validatorId}`,
        },
      };
    },
    async ownedUnwrapApply(certJson) {
      const cert = JSON.parse(certJson);
      calls.push(['ownedUnwrapApply', cert]);
      return {
        ok: true,
        result: {
          credited: 1_500_000,
          credited_to: 'pf-account',
        },
      };
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);

  const result = await builder.unwrapOwnedTransfer(
    'backup-json',
    'owner-pk',
    [
      { id: 'large-object', version: 1, value: 3_000_000, asset: 'PFT' },
      { id: 'small-object', version: 2, value: 2_000_000, asset: 'PFT' },
    ],
    'pf-account',
    1.5,
    0,
    validators, snapshotQuote(await builder.quoteOwned('unwrap', 'pf-account', 1.5, 0)),
  );

  assert.equal(result.input.id, 'small-object');
  assert.equal(result.order.to_address, 'pf-account');
  assert.equal(result.order.amount, 1_500_000);
  assert.deepEqual(result.order.inputs, [{ id: 'small-object', version: 2 }]);
  assert.equal(result.votes.length, 5);
  assert.deepEqual(result.votes.map(vote => vote.validator_id), [
    'validator-0',
    'validator-1',
    'validator-2',
    'validator-3',
    'validator-4',
  ]);
  const applyCall = calls.find(call => call[0] === 'ownedUnwrapApply');
  assert.ok(applyCall);
  assert.equal(applyCall[1].owner_pubkey_hex, 'owner-pk');
  assert.equal(applyCall[1].owner_signature_hex, 'owner-unwrap-sig');
  assert.deepEqual(applyCall[1].votes.map(vote => vote.validator_id), [
    'validator-0',
    'validator-1',
    'validator-2',
    'validator-3',
    'validator-4',
  ]);
  const signCalls = calls.filter(call => call[0] === 'ownedUnwrapSign');
  assert.equal(signCalls.length, 6);
  for (const [, , envelope] of signCalls) {
    assert.deepEqual(envelope, {
      order: result.order,
      owner_pubkey_hex: 'owner-pk',
      owner_signature_hex: 'owner-unwrap-sig',
    });
  }
});

test('unwrapOwnedTransfer signs locally and never sends the wallet backup to the proxy', async () => {
  const validators = Array.from({ length: 6 }, (_, index) => ({ node_id: `validator-${index}` }));
  let localSignerBackup = null;
  const wasm = {
    wallet_sign_owned_unwrap(backupJson, orderJson) {
      localSignerBackup = backupJson;
      return {
        order: JSON.parse(orderJson),
        owner_pubkey_hex: 'owner-pk',
        owner_signature_hex: 'local-unwrap-owner-sig',
      };
    },
  };
  const rpc = {
    serverCapabilities: fastPayCapabilities,
    async walletSignOwnedUnwrap() {
      throw new Error('wallet backup crossed the self-custody boundary');
    },
    async ownedUnwrapSign(_orderJson, validatorId) {
      return {
        ok: true,
        result: {
          validator_id: validatorId,
          signature_hex: `sig-${validatorId}`,
        },
      };
    },
    async ownedUnwrapApply(certJson) {
      const cert = JSON.parse(certJson);
      assert.equal(cert.owner_signature_hex, 'local-unwrap-owner-sig');
      return { ok: true, result: { credited: 1_000_000, credited_to: 'pf-account' } };
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);

  const result = await builder.unwrapOwnedTransfer(
    'backup-json',
    'owner-pk',
    [{ id: 'object-1', version: 1, value: 1_000_000, asset: 'PFT' }],
    'pf-account',
    1,
    0,
    validators, snapshotQuote(await builder.quoteOwned('unwrap', 'pf-account', 1, 0)),
  );
  assert.equal(localSignerBackup, 'backup-json');
  assert.equal(result.cert.owner_signature_hex, 'local-unwrap-owner-sig');
});

test('unwrapOwnedTransfer combines fragmented FastPay objects for standard unwrap', async () => {
  const validators = Array.from({ length: 6 }, (_, index) => ({ node_id: `validator-${index}` }));
  const expectedInputs = Array.from({ length: 20 }, (_, index) => ({ id: `object-${index}`, version: 1 }));
  const wasm = {
    wallet_sign_owned_unwrap(_backupJson, orderJson) {
      const order = JSON.parse(orderJson);
      assert.deepEqual(order.inputs, expectedInputs);
      assert.equal(order.amount, 1_950_000);
      return {
        owner_pubkey_hex: 'owner-pk',
        owner_signature_hex: 'owner-unwrap-sig',
      };
    },
  };
  const rpc = {
    serverCapabilities: fastPayCapabilities,
    async ownedUnwrapSign(orderJson, validatorId) {
      const { order } = JSON.parse(orderJson);
      assert.equal(order.inputs.length, 20);
      return {
        ok: true,
        result: {
          validator_id: validatorId,
          signature_hex: `sig-${validatorId}`,
        },
      };
    },
    async ownedUnwrapApply(certJson) {
      const cert = JSON.parse(certJson);
      assert.equal(cert.order.inputs.length, 20);
      assert.equal(cert.votes.length, 5);
      return {
        ok: true,
        result: {
          credited: 1_950_000,
          credited_to: 'pf-account',
          change_object: { value: 50_000 },
        },
      };
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);

  const result = await builder.unwrapOwnedTransfer(
    'backup-json',
    'owner-pk',
    Array.from({ length: 20 }, (_, index) => ({
      id: `object-${index}`,
      version: 1,
      value: 100_000,
      asset: 'PFT',
    })),
    'pf-account',
    1.95,
    0,
    validators, snapshotQuote(await builder.quoteOwned('unwrap', 'pf-account', 1.95, 0)),
  );

  assert.equal(result.inputs.length, 20);
  assert.deepEqual(result.order.inputs, expectedInputs);
  assert.equal(result.applyResult.change_object.value, 50_000);
});

test('unwrapOwnedTransfer v3 combines objects and requires authenticated apply quorum', async () => {
  const lockId = '1'.repeat(96);
  const certificateDigest = '2'.repeat(96);
  const wasm = {
    wallet_fastpay_unwrap_lock_id: () => lockId,
    wallet_sign_owned_unwrap_v3(_backupJson, orderJson) {
      return {
        order: JSON.parse(orderJson),
        owner_pubkey_hex: 'owner-pk',
        owner_signature_hex: 'owner-sig',
      };
    },
    wallet_fastpay_unwrap_certificate_digest: () => certificateDigest,
    wallet_verify_fastpay_apply_ack: () => true,
  };
  const rpc = {
    async ownedRecoveryCapabilities() {
      return { ok: true, result: FASTPAY_V3_CAPABILITIES };
    },
    async ownedUnwrapSignV3(_signedOrderJson, validatorId) {
      return { ok: true, result: { validator_id: validatorId, signature_hex: `vote-${validatorId}` } };
    },
    async ownedUnwrapApplyV3(certJson) {
      const certificate = JSON.parse(certJson);
      assert.equal(certificate.order.inputs.length, 2);
      return {
        ok: true,
        result: {
          certificate_final: true,
          validators: FASTPAY_V3_VALIDATORS.slice(0, 3).map(validator => ({
            validator_id: validator.node_id,
            ok: true,
            result: {
              schema: 'postfiat-fastpay-apply-ack-v1',
              domain: FASTPAY_V3_CAPABILITIES.domain,
              committee_epoch: 7,
              lock_id: lockId,
              order_digest: '4'.repeat(96),
              certificate_digest: certificateDigest,
              terminal_state_digest: '3'.repeat(96),
              validator_id: validator.node_id,
              signature_hex: `ack-${validator.node_id}`,
            },
          })),
        },
      };
    },
  };
  const builder = new TxBuilder(rpc, () => wasm, memoryRecoveryStore());
  const result = await builder.unwrapOwnedTransfer(
    'backup-json',
    'owner-pk',
    [
      { id: 'fragment-a', version: 1, value: 600_000, asset: 'PFT' },
      { id: 'fragment-b', version: 2, value: 500_000, asset: 'PFT' },
    ],
    'pf-destination',
    1,
    0,
    FASTPAY_V3_VALIDATORS, snapshotQuote(await builder.quoteOwned('unwrap', 'pf-destination', 1, 0)),
  );
  assert.equal(result.status, 'finalized');
  assert.equal(result.inputs.length, 2);
  assert.equal(result.acknowledgements.length, 3);
});

function makeFastPayValidators(count) {
  return Array.from({ length: count }, (_, index) => ({
    node_id: `validator-${index}`,
    public_key_hex: (index + 1).toString(16).padStart(2, '0').repeat(32),
  }));
}

function fastPayV3Builder(rpc) {
  const wasm = {
    wallet_fastpay_transfer_lock_id: () => '1'.repeat(96),
    wallet_fastpay_unwrap_lock_id: () => '1'.repeat(96),
  };
  for (const name of ['wallet_sign_owned_transfer_v3', 'wallet_sign_owned_unwrap_v3']) {
    wasm[name] = (_backupJson, orderJson) => (
      { order: JSON.parse(orderJson), owner_pubkey_hex: 'owner-pk', owner_signature_hex: 'owner-sig' }
    );
  }
  return new TxBuilder({
    ownedRecoveryCapabilities: async () => ({ ok: true, result: FASTPAY_V3_CAPABILITIES }),
    ...rpc,
  }, () => wasm, memoryRecoveryStore());
}

function committeeStartingAt(height, overrides = {}) {
  return {
    async fastpayRecoveryCommittee(epoch) {
      return { ok: true, result: { committee: {
        committee_epoch: epoch,
        registry_root: FASTPAY_V3_CAPABILITIES.domain.registry_id,
        valid_from_height: height,
        ...overrides,
      } } };
    },
  };
}

test('FastPay v3 orders start one block back and never before the committee', async () => {
  const cases = [
    ['older committee', committeeStartingAt(50), 99],
    ['committee started one block ago', committeeStartingAt(99), 99],
    ['first block of the committee', committeeStartingAt(100), 100],
    ['another committee epoch', committeeStartingAt(50, { committee_epoch: 8 }), 100],
    ['another committee registry', committeeStartingAt(50, { registry_root: 'd'.repeat(96) }), 100],
    ['committee read refused', { fastpayRecoveryCommittee: async () => ({ ok: false }) }, 100],
    ['committee read failed', { async fastpayRecoveryCommittee() { throw new Error('offline'); } }, 100],
  ];
  for (const [label, rpc, start] of cases) {
    const orders = [];
    const refuse = async signedOrderJson => {
      orders.push(JSON.parse(signedOrderJson).order);
      return { ok: false, error: { message: 'refused' } };
    };
    const builder = fastPayV3Builder({ ...rpc, ownedSignV3: refuse, ownedUnwrapSignV3: refuse });
    const objects = [{ id: 'object-v3', version: 1, value: 2_000_000, asset: 'PFT' }];
    await assert.rejects(async () => builder.sendOwnedTransfer(
      'backup-json', 'owner-pk', objects, 'recipient-pk', 1, 0, FASTPAY_V3_VALIDATORS,
      snapshotQuote(await builder.quoteOwned('owned_transfer', 'recipient-pk', 1, 0, 'owner-pk')),
    ), FastPayRecoveryPendingError);
    await assert.rejects(async () => builder.unwrapOwnedTransfer(
      'backup-json', 'owner-pk', [{ ...objects[0], id: 'another' }], 'pf-account', 1, 0, FASTPAY_V3_VALIDATORS,
      snapshotQuote(await builder.quoteOwned('unwrap', 'pf-account', 1, 0)),
    ), FastPayRecoveryPendingError);
    assert.equal(orders.length, 2 * FASTPAY_V3_VALIDATORS.length, label);
    for (const { recovery } of orders) {
      assert.deepEqual(
        [recovery.valid_from_height, recovery.expires_at_height, recovery.recovery_closes_at_height],
        [start, start + 10, start + 20],
        label,
      );
    }
  }
});

const TOO_EARLY = { ok: false, error: { code: 'owned_sign_v3_failed', message: 'FastPay v3 order refused: NotYetValid' } };

test('a FastPay vote refused as too early gets the same signed bytes again', async () => {
  for (const unwrap of [false, true]) {
    const sent = new Map(FASTPAY_V3_VALIDATORS.map(validator => [validator.node_id, []]));
    const sign = async (signedOrderJson, validatorId) => {
      const mine = sent.get(validatorId);
      mine.push(signedOrderJson);
      if (validatorId === 'validator-0') return { ok: false, error: { message: 'UnknownInput' } };
      if (validatorId === 'validator-1' && mine.length === 1) return TOO_EARLY;
      return { ok: true, result: { validator_id: validatorId, signature_hex: `vote-${validatorId}` } };
    };
    const builder = new TxBuilder(unwrap ? { ownedUnwrapSignV3: sign } : { ownedSignV3: sign }, () => ({}));
    const { votes, failures } = await builder.collectFastPayV3Votes({ order: 'signed' }, FASTPAY_V3_VALIDATORS, 3, unwrap);
    assert.equal(votes.length, 3);
    assert.deepEqual(failures, [{ validator_id: 'validator-0', message: 'UnknownInput' }]);
    assert.deepEqual([...sent.values()].map(orders => orders.length), [1, 2, 1, 1]);
    assert.equal(new Set([...sent.values()].flat()).size, 1);
  }
});

test('FastPay too-early resends stop at the limit and once the votes are complete', async () => {
  let sent = 0;
  const refusing = new TxBuilder({ async ownedSignV3() { sent += 1; return TOO_EARLY; } }, () => ({}));
  const { votes, failures } = await refusing.collectFastPayV3Votes({ order: 'signed' }, FASTPAY_V3_VALIDATORS, 3);
  assert.equal(votes.length, 0);
  assert.equal(failures.length, FASTPAY_V3_VALIDATORS.length);
  assert.equal(sent, FASTPAY_V3_VALIDATORS.length * (1 + FASTPAY_TOO_EARLY_RESENDS));

  let late = 0;
  const complete = new TxBuilder({
    async ownedSignV3(_signedOrderJson, validatorId) {
      if (validatorId === 'validator-0') { late += 1; return TOO_EARLY; }
      return { ok: true, result: { validator_id: validatorId, signature_hex: 'vote' } };
    },
  }, () => ({}));
  assert.equal((await complete.collectFastPayV3Votes({ order: 'signed' }, FASTPAY_V3_VALIDATORS, 3)).votes.length, 3);
  await new Promise(resolve => setTimeout(resolve, FASTPAY_TOO_EARLY_WAIT_MS + 100));
  assert.equal(late, 1);
});

test('fastPayValidatorContext rejects validator_count = 1, quorum = 1 and sub-BFT committees', () => {
  const builder = new TxBuilder({}, () => ({}));
  assert.equal(FASTPAY_MIN_BFT_VALIDATORS, 4);
  assert.equal(FASTPAY_MAX_BFT_VALIDATORS, 128);

  for (const [count, quorum] of [[1, 1], [2, 2], [3, 3]]) {
    const validators = makeFastPayValidators(count);
    const capabilities = { ...FASTPAY_V3_CAPABILITIES, validator_count: count, quorum };
    assert.throws(
      () => builder.fastPayValidatorContext(validators, capabilities),
      /valid BFT committee/,
      `expected ${count}/${quorum} committee to be rejected`,
    );
  }
});

test('fastPayValidatorContext rejects validator_count = 6, quorum = 4 and any non-canonical quorum', () => {
  const builder = new TxBuilder({}, () => ({}));
  const validators = makeFastPayValidators(6);

  assert.throws(
    () => builder.fastPayValidatorContext(validators, {
      ...FASTPAY_V3_CAPABILITIES,
      validator_count: 6,
      quorum: 4,
    }),
    /canonical BFT supermajority threshold 5/,
  );

  for (const invalidQuorum of [0, 1, 3, 4, 6, 7, NaN, true, '4']) {
    assert.throws(
      () => builder.fastPayValidatorContext(validators, {
        ...FASTPAY_V3_CAPABILITIES,
        validator_count: 6,
        quorum: invalidQuorum,
      }),
      /canonical BFT supermajority threshold 5/,
      `expected quorum=${String(invalidQuorum)} to be rejected for 6 validators`,
    );
  }
});

test('fastPayValidatorContext accepts validator_count = 6, quorum = 5 and matches canonical BFT formula', () => {
  const builder = new TxBuilder({}, () => ({}));
  const validators = makeFastPayValidators(6);
  const capabilities = { ...FASTPAY_V3_CAPABILITIES, validator_count: 6, quorum: 5 };

  const context = builder.fastPayValidatorContext(validators, capabilities);
  assert.equal(context.quorum, 5);
  assert.equal(context.byId.size, 6);
  for (const validator of validators) {
    assert.equal(context.byId.get(validator.node_id), validator.public_key_hex);
  }

  for (const [count, expected] of [[4, 3], [5, 4], [6, 5], [7, 5], [10, 7], [100, 67]]) {
    assert.equal(fastPayBftQuorum(count), expected);
  }
  assert.throws(() => fastPayBftQuorum(1), /BFT committee size/);
  assert.throws(() => fastPayBftQuorum(3), /BFT committee size/);
  assert.throws(() => fastPayBftQuorum(129), /BFT committee size/);
});

test('fastPayValidatorContext rejects duplicate validator keys and malformed domain registry_id', () => {
  const builder = new TxBuilder({}, () => ({}));
  const duplicateKeyValidators = Array.from({ length: 4 }, (_, index) => ({
    node_id: `validator-${index}`,
    public_key_hex: 'aa'.repeat(32),
  }));
  assert.throws(
    () => builder.fastPayValidatorContext(duplicateKeyValidators, FASTPAY_V3_CAPABILITIES),
    /incomplete or non-distinct/,
  );

  assert.throws(
    () => builder.fastPayValidatorContext(makeFastPayValidators(4), {
      ...FASTPAY_V3_CAPABILITIES,
      domain: { ...FASTPAY_V3_CAPABILITIES.domain, registry_id: 'not-a-sha3-384-hex' },
    }),
    /registry_id is invalid/,
  );
});

test('sendOwnedTransfer v3 rejects compromised 1/1 and 6/4 quorum capabilities before signing or finalizing', async () => {
  for (const [count, quorum, pattern] of [
    [1, 1, /valid BFT committee/],
    [6, 4, /canonical BFT supermajority threshold 5/],
  ]) {
    const validators = makeFastPayValidators(count);
    const maliciousCapabilities = { ...FASTPAY_V3_CAPABILITIES, validator_count: count, quorum };
    let signed = false;
    let applied = false;
    const wasm = {
      wallet_fastpay_transfer_lock_id() {
        signed = true;
        throw new Error('must not derive lock or sign under weak quorum');
      },
      wallet_sign_owned_transfer_v3() {
        signed = true;
        throw new Error('must not sign under weak quorum');
      },
      wallet_verify_fastpay_apply_ack: () => true,
    };
    const rpc = {
      async ownedRecoveryCapabilities() {
        return { ok: true, result: maliciousCapabilities };
      },
      async ownedSignV3() {
        throw new Error('must not collect votes under weak quorum');
      },
      async ownedApplyV3() {
        applied = true;
        throw new Error('must not apply under weak quorum');
      },
    };
    const builder = new TxBuilder(rpc, () => wasm);
    const reviewed = snapshotQuote(await builder.quoteOwned('owned_transfer', 'recipient-pk', 1, 0.000001, 'owner-pk'));
    await assert.rejects(
      async () => builder.sendOwnedTransfer(
        'backup-json',
        'owner-pk',
        [{ id: 'object-v3', version: 1, value: 2_000_001, asset: 'PFT' }],
        'recipient-pk',
        1,
        0.000001,
        validators,
        reviewed,
      ),
      pattern,
    );
    assert.equal(signed, false);
    assert.equal(applied, false);
  }
});

test('sendOwnedTransfer v3 verifies acceptance with a 6-validator, 5-quorum BFT committee', async () => {
  const validators = makeFastPayValidators(6);
  const capabilities = { ...FASTPAY_V3_CAPABILITIES, validator_count: 6, quorum: 5 };
  const lockId = '5'.repeat(96);
  const certificateDigest = '6'.repeat(96);
  const wasm = {
    wallet_fastpay_transfer_lock_id: () => lockId,
    wallet_sign_owned_transfer_v3(_backupJson, orderJson) {
      return { order: JSON.parse(orderJson), owner_pubkey_hex: 'owner-pk', owner_signature_hex: 'owner-sig' };
    },
    wallet_fastpay_transfer_certificate_digest: () => certificateDigest,
    wallet_verify_fastpay_apply_ack: () => true,
  };
  const rpc = {
    async ownedRecoveryCapabilities() {
      return { ok: true, result: capabilities };
    },
    async ownedSignV3(_signedOrderJson, validatorId) {
      return { ok: true, result: { validator_id: validatorId, signature_hex: `vote-${validatorId}` } };
    },
    async ownedApplyV3() {
      return {
        ok: true,
        result: {
          certificate_final: true,
          validators: validators.slice(0, 5).map(validator => ({
            validator_id: validator.node_id,
            ok: true,
            result: {
              schema: 'postfiat-fastpay-apply-ack-v1',
              domain: capabilities.domain,
              committee_epoch: capabilities.committee_epoch,
              lock_id: lockId,
              order_digest: '7'.repeat(96),
              certificate_digest: certificateDigest,
              terminal_state_digest: '8'.repeat(96),
              validator_id: validator.node_id,
              signature_hex: `ack-${validator.node_id}`,
            },
          })),
        },
      };
    },
  };
  const builder = new TxBuilder(rpc, () => wasm, memoryRecoveryStore());
  const reviewed = snapshotQuote(await builder.quoteOwned('owned_transfer', 'recipient-pk', 1, 0.000001, 'owner-pk'));
  const result = await builder.sendOwnedTransfer(
    'backup-json',
    'owner-pk',
    [{ id: 'object-v3-6', version: 1, value: 2_000_001, asset: 'PFT' }],
    'recipient-pk',
    1,
    0.000001,
    validators,
    reviewed,
  );
  assert.equal(result.status, 'finalized');
  assert.equal(result.votes.length, 5);
  assert.equal(result.acknowledgements.length, 5);
});

test('verifyFastPayV3Apply refuses a forged sub-BFT validatorContext directly', () => {
  const builder = new TxBuilder({}, () => ({}));
  const forgedContext = {
    byId: new Map([['attacker-0', 'aa'.repeat(32)]]),
    quorum: 1,
  };
  assert.throws(
    () => builder.verifyFastPayV3Apply(
      { wallet_verify_fastpay_apply_ack: () => true },
      { ok: true, result: { validators: [] } },
      { order: { recovery: { lock_id: '1'.repeat(96) } } },
      '2'.repeat(96),
      FASTPAY_V3_CAPABILITIES,
      forgedContext,
    ),
    /valid BFT validator quorum context/,
  );
});

test('publishPublicKey signs a 1-atom self-transfer through the Account-lane finality path', async () => {
  const calls = [];
  const signedTransfer = { signed: 'v1', public_key_hex: 'wallet-pk-hex' };
  const wasm = {
    wallet_transaction_id: () => 'tx-publish',
    wallet_sign_transfer(backupJson, quoteJson, intentJson) {
      calls.push([
        'wallet_sign_transfer',
        backupJson,
        JSON.parse(quoteJson),
        JSON.parse(intentJson),
      ]);
      return signedTransfer;
    },
    wallet_sign_payment_v2() {
      throw new Error('wallet_sign_payment_v2 should not be called for publish');
    },
  };
  const quote = {
    chain_id: CHAIN_ID,
    genesis_hash: GENESIS_HASH,
    protocol_version: 1,
    from: 'pf-self',
    to: 'pf-self',
    amount: 1,
    minimum_fee: 1,
    sequence: 0,
    sender_meets_reserve_after_transfer: true,
  };
  const rpc = {
    async transferFeeQuote(from, to, amount) {
      calls.push(['transferFeeQuote', from, to, amount]);
      assert.equal(from, 'pf-self');
      assert.equal(to, 'pf-self');
      assert.equal(amount, 1); // smallest non-zero amount
      return { ok: true, result: quote };
    },
    async submitSignedTransferFinality(signedJson) {
      calls.push(['submitSignedTransferFinality', JSON.parse(signedJson)]);
      return { ok: true, result: { tx_id: 'tx-publish', finality: { local_hot_finality: [{ receipt: { accepted: true, code: 'accepted', tx_id: 'tx-publish' } }] } } };
    },
  };

  const builder = new TxBuilder(rpc, () => wasm);
  const result = await builder.publishPublicKey('backup-json', 'pf-self', snapshotQuote(await builder.quoteTransfer('pf-self', 'pf-self', 1)));

  assert.equal(result.txId, 'tx-publish');
  assert.equal(result.receipt.accepted, true);
  // Verify the self-transfer shape: from === to === address, amount === 1 atom.
  assert.deepEqual(calls, [
    ['transferFeeQuote', 'pf-self', 'pf-self', 1],
    ['wallet_sign_transfer', 'backup-json', quote, {
      from: 'pf-self',
      to: 'pf-self',
      amount: 1,
    }],
    ['submitSignedTransferFinality', signedTransfer],
  ]);
});

test('publishPublicKey rejects when the wallet is not unlocked', async () => {
  const builder = new TxBuilder({}, () => ({}));
  await assert.rejects(
    async () => builder.publishPublicKey(null, 'pf-self'),
    /Wallet not unlocked/,
  );
  await assert.rejects(
    async () => builder.publishPublicKey('backup-json', ''),
    /Wallet address is missing/,
  );
});

test('publishPublicKey fails closed unless the final receipt has the explicit accepted code', async () => {
  const wasm = {
    wallet_transaction_id: () => 'tx-ambiguous', wallet_sign_transfer() { return { signed: 'v1' }; } };
  const rpc = {
    async transferFeeQuote() {
      return {
        ok: true,
        result: {
          ...quote,
          from: 'pf-self',
          to: 'pf-self',
          amount: 1,
          sender_meets_reserve_after_transfer: true,
        },
      };
    },
    async submitSignedTransferFinality() {
      return {
        ok: true,
        result: {
          tx_id: 'tx-ambiguous',
          finality: {
            local_hot_finality: [{
              receipt: { accepted: true, tx_id: 'tx-ambiguous' },
            }],
          },
        },
      };
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);

  await assert.rejects(
    async () => builder.publishPublicKey('backup-json', 'pf-self', snapshotQuote(await builder.quoteTransfer('pf-self', 'pf-self', 1))),
    /explicit accepted receipt code/,
  );
});

test('ensurePublicKeyPublished is a no-op when the key is already published', async () => {
  const calls = [];
  const wasm = {
    wallet_sign_transfer() { calls.push('wallet_sign_transfer'); return {}; },
  };
  const rpc = {
    async transferFeeQuote() { calls.push('transferFeeQuote'); return { ok: true, result: {} }; },
    async submitSignedTransferFinality() { calls.push('submitSignedTransferFinality'); return { ok: true, result: {} }; },
  };
  const builder = new TxBuilder(rpc, () => wasm);

  const out = await builder.ensurePublicKeyPublished('backup-json', 'pf-self', 'already-published-hex');

  assert.equal(out.published, true);
  assert.equal(out.result, undefined);
  assert.deepEqual(calls, []); // no signing, no RPC
});

test('ensurePublicKeyPublished publishes (1-atom self-transfer) when not yet published', async () => {
  const calls = [];
  const signedTransfer = { signed: 'v1', public_key_hex: 'pk' };
  const wasm = {
    wallet_transaction_id: () => 'tx',
    wallet_sign_transfer() { calls.push('wallet_sign_transfer'); return signedTransfer; },
  };
  const quote = {
    chain_id: CHAIN_ID, genesis_hash: GENESIS_HASH, protocol_version: 1,
    from: 'pf-self', to: 'pf-self', amount: 1,
    minimum_fee: 1, sequence: 0, sender_meets_reserve_after_transfer: true,
  };
  const rpc = {
    async transferFeeQuote(from, to, amount) {
      calls.push(['transferFeeQuote', from, to, amount]);
      return { ok: true, result: quote };
    },
    async submitSignedTransferFinality() {
      calls.push('submitSignedTransferFinality');
      return { ok: true, result: { tx_id: 'tx', finality: { local_hot_finality: [{ receipt: { accepted: true, code: 'accepted', tx_id: 'tx' } }] } } };
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);

  const out = await builder.ensurePublicKeyPublished('backup-json', 'pf-self', null, snapshotQuote(await builder.quoteTransfer('pf-self', 'pf-self', 1)));

  assert.equal(out.published, true);
  assert.ok(out.result); // publish ran
  assert.deepEqual(calls, [
    ['transferFeeQuote', 'pf-self', 'pf-self', 1],
    'wallet_sign_transfer',
    'submitSignedTransferFinality',
  ]);
});

test('ensurePublicKeyPublished throws if the publish self-transfer is rejected', async () => {
  const wasm = {
    wallet_transaction_id: () => 'tx', wallet_sign_transfer() { return {}; } };
  const rpc = {
    async transferFeeQuote() {
      return {
        ok: true,
        result: {
          ...quote,
          from: 'pf-self', to: 'pf-self', amount: 1,
          sender_meets_reserve_after_transfer: true, minimum_fee: 1,
          sequence: 0, chain_id: CHAIN_ID, genesis_hash: GENESIS_HASH, protocol_version: 1,
        },
      };
    },
    async submitSignedTransferFinality() {
      return { ok: true, result: { tx_id: 'tx', finality: { local_hot_finality: [{ receipt: { accepted: false, code: 'x', message: 'nope', tx_id: 'tx' } }] } } };
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);
  await assert.rejects(
    async () => builder.ensurePublicKeyPublished('backup-json', 'pf-self', false, snapshotQuote(await builder.quoteTransfer('pf-self', 'pf-self', 1))),
    /explicit accepted receipt code/,
  );
});

test('buildTrustSetOperation returns the exact holder trust_set JSON', () => {
  const operation = buildTrustSetOperation({
    account: 'pf' + '1'.repeat(40),
    issuer: 'pf' + '2'.repeat(40),
    assetId: 'ab'.repeat(48),
    limit: 1000000,
  });
  assert.deepEqual(operation, {
    operation: 'trust_set',
    account: 'pf' + '1'.repeat(40),
    issuer: 'pf' + '2'.repeat(40),
    asset_id: 'ab'.repeat(48),
    limit: 1000000,
    authorized: false,
    frozen: false,
    reserve_paid: 10,
  });
  assert.deepEqual(Object.keys(operation), [
    'operation', 'account', 'issuer', 'asset_id', 'limit', 'authorized', 'frozen', 'reserve_paid',
  ]);
});

test('buildTrustSetOperation serializes zero custody fields', () => {
  const operation = buildTrustSetOperation({
    account: 'pf' + '1'.repeat(40),
    issuer: 'pf' + '2'.repeat(40),
    assetId: 'cd'.repeat(48),
    limit: 7,
  });
  assert.doesNotMatch(JSON.stringify(operation), /seed|mnemonic|private|secret|passphrase|spend_auth|owner_key/i);
});

test('buildTrustSetOperation rejects malformed and uppercase asset ids', () => {
  const base = { account: 'pf' + '1'.repeat(40), issuer: 'pf' + '2'.repeat(40), limit: 5 };
  assert.throws(() => buildTrustSetOperation({ ...base, assetId: 'AB'.repeat(48) }),
    /exactly 96 lowercase hex/);
  assert.throws(() => buildTrustSetOperation({ ...base, assetId: 'ab'.repeat(47) }),
    /exactly 96 lowercase hex/);
  assert.throws(() => buildTrustSetOperation({ ...base, assetId: 'gh'.repeat(48) }),
    /exactly 96 lowercase hex/);
  assert.throws(() => buildTrustSetOperation({ ...base, assetId: 123 }),
    /exactly 96 lowercase hex/);
  assert.throws(() => buildTrustSetOperation({ ...base }),
    /exactly 96 lowercase hex/);
});

test('buildTrustSetOperation rejects missing or equal account and issuer', () => {
  const base = { account: 'pf' + '1'.repeat(40), issuer: 'pf' + '2'.repeat(40), assetId: 'ab'.repeat(48), limit: 5 };
  assert.throws(() => buildTrustSetOperation({ ...base, account: '' }), /account must be a nonempty string/);
  assert.throws(() => buildTrustSetOperation({ ...base, account: undefined }), /account must be a nonempty string/);
  assert.throws(() => buildTrustSetOperation({ ...base, issuer: '' }), /issuer must be a nonempty string/);
  assert.throws(() => buildTrustSetOperation({ ...base, issuer: base.account }), /must differ from issuer/);
  assert.throws(() => buildTrustSetOperation(), /account must be a nonempty string/);
});

test('buildTrustSetOperation rejects zero, negative, unsafe, and fractional limits', () => {
  const base = { account: 'pf' + '1'.repeat(40), issuer: 'pf' + '2'.repeat(40), assetId: 'ab'.repeat(48) };
  for (const limit of [0, -1, Number.MAX_SAFE_INTEGER + 1, 1.5, Number.NaN, Infinity, '100']) {
    assert.throws(() => buildTrustSetOperation({ ...base, limit }), /positive safe integer/);
  }
  assert.throws(() => buildTrustSetOperation({ ...base }), /positive safe integer/);
});

// Owned-object paging: the wallet reads every page of one object view.
function ownedPage(view, objects, nextCursor) {
  return {
    ok: true,
    result: {
      schema: 'postfiat-owned-objects-v1',
      objects,
      object_count: objects.length,
      total_value: 2_300_000,
      truncated: nextCursor !== null,
      cursor: null,
      next_cursor: nextCursor,
      view_digest: view,
      height: 7,
      state_root: 'root',
      owner_keys_omitted: true,
    },
  };
}

function scriptedOwnedObjects(answers) {
  const calls = [];
  return {
    calls,
    async ownedObjects(owner, opts) {
      calls.push(opts);
      return answers.shift();
    },
  };
}

test('an unwrap that needs an object from a later page selects it', async () => {
  const small = Array.from({ length: 3 }, (_, index) => ({ id: `small-${index}`, version: 1, value: 100_000, asset: 'PFT' }));
  const big = { id: 'big', version: 2, value: 2_000_000, asset: 'PFT' };
  const paging = scriptedOwnedObjects([ownedPage('v1', small, 'c1'), ownedPage('v1', [big], null)]);
  const snapshot = await fetchOwnedObjectsSnapshot(paging, 'owner-pk', { asset: 'PFT', limit: 3 });
  assert.deepEqual(paging.calls.map(call => [call.cursor, call.omit_owner_keys]), [[undefined, true], ['c1', true]]);
  assert.deepEqual(snapshot.objects.map(object => object.id), ['small-0', 'small-1', 'small-2', 'big']);
  assert.equal(snapshot.truncated, false);
  assert.equal(snapshot.next_cursor, null);
  const wasm = {
    wallet_sign_owned_unwrap(_backupJson, orderJson) {
      assert.deepEqual(JSON.parse(orderJson).inputs, [{ id: 'big', version: 2 }]);
      return { owner_pubkey_hex: 'owner-pk', owner_signature_hex: 'sig' };
    },
  };
  const rpc = {
    serverCapabilities: fastPayCapabilities,
    async ownedUnwrapSign(_orderJson, validatorId) {
      return { ok: true, result: { validator_id: validatorId, signature_hex: `sig-${validatorId}` } };
    },
    async ownedUnwrapApply() {
      return { ok: true, result: { credited: 1_950_000, credited_to: 'pf-account', change_object: { value: 50_000 } } };
    },
  };
  const validators = Array.from({ length: 6 }, (_, index) => ({ node_id: `validator-${index}` }));
  const builder = new TxBuilder(rpc, () => wasm);
  const result = await builder.unwrapOwnedTransfer(
    'backup-json', 'owner-pk', snapshot.objects, 'pf-account', 1.95, 0, validators, snapshotQuote(await builder.quoteOwned('unwrap', 'pf-account', 1.95, 0)),
  );
  assert.deepEqual(result.order.inputs, [{ id: 'big', version: 2 }]);
});

test('a view change between pages restarts the read, within a bound', async () => {
  const one = { id: 'one', version: 1, value: 10, asset: 'PFT' };
  const two = { id: 'two', version: 1, value: 10, asset: 'PFT' };
  const four = { id: 'four', version: 1, value: 10, asset: 'PFT' };
  const changed = { ok: false, error: { code: 'owned_objects_view_changed', message: 'moved' } };
  const paging = scriptedOwnedObjects([
    ownedPage('v1', [one], 'c1'),
    changed,
    ownedPage('v2', [two], 'c2'),
    ownedPage('v3', [four], null), // another view mid-read: restart again
    ownedPage('v3', [two], 'c3'),
    ownedPage('v3', [four], null),
  ]);
  const snapshot = await fetchOwnedObjectsSnapshot(paging, 'owner-pk');
  assert.deepEqual(snapshot.objects.map(object => object.id), ['two', 'four']);
  assert.equal(snapshot.view_digest, 'v3');
  assert.deepEqual(paging.calls.map(call => call.cursor), [undefined, 'c1', undefined, 'c2', undefined, 'c3']);
  const busy = scriptedOwnedObjects(Array.from({ length: 2 * (OWNED_OBJECTS_MAX_RESTARTS + 1) }, (_, index) => (
    index % 2 === 0 ? ownedPage('v', [one], 'c') : changed
  )));
  await assert.rejects(fetchOwnedObjectsSnapshot(busy, 'owner-pk'), /kept changing/);
  assert.equal(busy.calls.length, 2 * (OWNED_OBJECTS_MAX_RESTARTS + 1));
});

test('a truncated answer from a node without paging is an error, not a partial list', async () => {
  const legacy = { ok: true, result: { objects: [{ id: 'one', version: 1, value: 10 }], truncated: true, total_value: 30 } };
  await assert.rejects(fetchOwnedObjectsSnapshot(scriptedOwnedObjects([legacy]), 'owner-pk'), /too old for paging/);
  const complete = { ok: true, result: { objects: [{ id: 'one', version: 1, value: 10 }], truncated: false, total_value: 10 } };
  const snapshot = await fetchOwnedObjectsSnapshot(scriptedOwnedObjects([complete]), 'owner-pk');
  assert.equal(snapshot.objects.length, 1);
});

test('100B PFT account and FastPay operations stay exact above Number.MAX_SAFE_INTEGER', async () => {
  const sourcePubkeyHex = 'ab'.repeat(1952);
  const recipientPubkeyHex = 'cd'.repeat(1952);
  const fullSupplyStr = '100000000000000000';
  const nearFullStr = '99999999999999999';
  let signedDepositJson = null;

  // 1. depositToFastPay on a 100B PFT account depositing 99,999,999,999.999998 PFT.
  const depositWasm = {
    wallet_transaction_id: () => 'tx-100b-deposit',
    wallet_sign_owned_deposit(_backupJson, depositJson) {
      signedDepositJson = depositJson;
      return { signed: true };
    },
  };
  const depositRpc = {
    async serverCapabilities() {
      return {
        owned_lane_enabled: true,
        mempool_submit_enabled: true,
        chain_id: quote.chain_id,
        genesis_hash: quote.genesis_hash,
        protocol_version: quote.protocol_version,
        block_height: 10,
      };
    },
    async account() {
      return { ok: true, result: { address: 'pf-whale', balance: fullSupplyStr, sequence: 0 } };
    },
    async submitFastlanePrimary() {
      return { ok: true, result: { tx_id: 'tx-100b-deposit' } };
    },
  };
  const depositBuilder = new TxBuilder(depositRpc, () => depositWasm);
  depositBuilder.pollReceipt = async (txId) => ({ accepted: true, code: 'owned_deposit_applied', tx_id: txId });
  const depositRes = await depositBuilder.depositToFastPay(
    'backup-json',
    'pf-whale',
    sourcePubkeyHex,
    '99999999999.999998', snapshotQuote(await depositBuilder.quoteDeposit('pf-whale', sourcePubkeyHex, '99999999999.999998')),
  );
  assert.equal(depositRes.deposit.amount_atoms, 99_999_999_999_999_998n);
  assert.equal(parseRpcJson(signedDepositJson).amount_atoms, '99999999999999998');

  // 2. sendTransfer with a 99,999,999,999.999999 PFT quote parsed as exact decimal strings.
  let signedTransferQuoteJson = null;
  let signedTransferIntentJson = null;
  const transferWasm = {
    wallet_transaction_id: () => 'tx-100b-transfer',
    wallet_sign_transfer(_backupJson, quoteJson, intentJson) {
      signedTransferQuoteJson = quoteJson;
      signedTransferIntentJson = intentJson;
      return { signed: 'v1-100b' };
    },
  };
  const transferRpc = {
    async transferFeeQuote() {
      return {
        ok: true,
        result: {
          ...quote,
          amount: nearFullStr,
          sender_balance: fullSupplyStr,
          sender_balance_after_amount_and_fee: 0,
        },
      };
    },
    async submitSignedTransferFinality() {
      return {
        ok: true,
        result: { tx_id: 'tx-100b-transfer', finality: { receipt: { accepted: true, code: 'accepted', tx_id: 'tx-100b-transfer' } } },
      };
    },
  };
  const transferBuilder = new TxBuilder(transferRpc, () => transferWasm);
  await transferBuilder.sendTransfer('backup-json', 'pf-from', 'pf-to', 99_999_999_999_999_999n, undefined, snapshotQuote(await transferBuilder.quoteTransfer('pf-from', 'pf-to', 99_999_999_999_999_999n)));
  assert.match(signedTransferQuoteJson, /"amount":99999999999999999/);
  assert.match(signedTransferQuoteJson, /"sender_balance":100000000000000000/);
  assert.match(signedTransferIntentJson, /"amount":99999999999999999/);

  // 3. sendOwnedTransferV3 and unwrapOwnedTransferV3 with a 100B PFT owned object.
  let signedV3TransferOrderJson = null;
  let signedV3UnwrapOrderJson = null;
  const v3Wasm = {
    wallet_fastpay_transfer_lock_id(orderJson) {
      signedV3TransferOrderJson = orderJson;
      return '1'.repeat(96);
    },
    wallet_sign_owned_transfer_v3(_backup, orderJson) {
      return {
        order: parseRpcJson(orderJson),
        owner_pubkey_hex: sourcePubkeyHex,
        owner_signature_hex: 'sig-owner',
      };
    },
    wallet_fastpay_transfer_certificate_digest() { return '2'.repeat(96); },
    wallet_fastpay_unwrap_lock_id(orderJson) {
      signedV3UnwrapOrderJson = orderJson;
      return '3'.repeat(96);
    },
    wallet_sign_owned_unwrap_v3(_backup, orderJson) {
      return {
        order: parseRpcJson(orderJson),
        owner_pubkey_hex: sourcePubkeyHex,
        owner_signature_hex: 'sig-owner',
      };
    },
    wallet_fastpay_unwrap_certificate_digest() { return '4'.repeat(96); },
    wallet_verify_fastpay_apply_ack() { return true; },
  };
  const v3Ack = (validatorId, lockId, certDigest) => ({
    validator_id: validatorId,
    ok: true,
    result: {
      validator_id: validatorId,
      schema: 'postfiat-fastpay-apply-ack-v1',
      domain: FASTPAY_V3_CAPABILITIES.domain,
      committee_epoch: FASTPAY_V3_CAPABILITIES.committee_epoch,
      lock_id: lockId,
      certificate_digest: certDigest,
      terminal_state_digest: 'a'.repeat(96),
      order_digest: 'b'.repeat(96),
    },
  });
  const v3Rpc = {
    async ownedRecoveryCapabilities() { return { ok: true, result: FASTPAY_V3_CAPABILITIES }; },
    async ownedSignV3(_orderJson, validatorId) {
      return { ok: true, result: { validator_id: validatorId, signature_hex: `v-${validatorId}` } };
    },
    async ownedApplyV3() {
      return {
        ok: true,
        result: {
          certificate_final: true,
          validators: FASTPAY_V3_VALIDATORS.map(v => v3Ack(v.node_id, '1'.repeat(96), '2'.repeat(96))),
        },
      };
    },
    async ownedUnwrapSignV3(_orderJson, validatorId) {
      return { ok: true, result: { validator_id: validatorId, signature_hex: `u-${validatorId}` } };
    },
    async ownedUnwrapApplyV3() {
      return {
        ok: true,
        result: {
          certificate_final: true,
          validators: FASTPAY_V3_VALIDATORS.map(v => v3Ack(v.node_id, '3'.repeat(96), '4'.repeat(96))),
        },
      };
    },
  };
  const v3Builder = new TxBuilder(v3Rpc, () => v3Wasm, memoryRecoveryStore());
  const ownedObjects100b = [{ id: 'obj-100b', version: 1, value: fullSupplyStr, asset: 'PFT' }];

  await v3Builder.sendOwnedTransfer(
    'backup-json',
    sourcePubkeyHex,
    ownedObjects100b,
    recipientPubkeyHex,
    '50000000000',
    '0.000001',
    FASTPAY_V3_VALIDATORS, snapshotQuote(await v3Builder.quoteOwned('owned_transfer', recipientPubkeyHex, '50000000000', '0.000001', sourcePubkeyHex)),
  );
  const parsedTransferOrder = parseRpcJson(signedV3TransferOrderJson);
  assert.equal(parsedTransferOrder.outputs[0].value, '50000000000000000');
  assert.equal(parsedTransferOrder.outputs[1].value, '49999999999999999');
  assert.equal(parsedTransferOrder.fee, 1);

  await v3Builder.unwrapOwnedTransfer(
    'backup-json',
    sourcePubkeyHex,
    [{ ...ownedObjects100b[0], id: 'another' }],
    'pf-whale',
    '99999999999.999999',
    0,
    FASTPAY_V3_VALIDATORS, snapshotQuote(await v3Builder.quoteOwned('unwrap', 'pf-whale', '99999999999.999999', 0)),
  );
  const parsedUnwrapOrder = parseRpcJson(signedV3UnwrapOrderJson);
  assert.equal(parsedUnwrapOrder.amount, '99999999999999999');
});

test('sendAssetTransfer handles BigInt amounts (small and 100B-scale) without JSON.stringify error', async () => {
  const seen = {};
  const operation = {
    issued_payment: {
      asset_id: 'pfUSD',
      destination: 'pf-recipient',
      amount: 99_999_999_999_999_999n,
    },
  };
  const wasm = {
    wallet_transaction_id: () => 'tx-asset-100b',
    wallet_sign_asset_transaction_fields(_backupJson, fieldsJson) {
      seen.signFieldsJson = fieldsJson;
      return {
        signed_asset: true,
        operation: {
          issued_payment: {
            asset_id: 'pfUSD',
            destination: 'pf-recipient',
            amount: 99_999_999_999_999_999n,
          },
        },
      };
    },
  };
  const rpc = {
    async assetFeeQuote(_source, operationJson) {
      seen.quoteOperationJson = operationJson;
      return {
        ok: true,
        result: {
          chain_id: quote.chain_id,
          genesis_hash: quote.genesis_hash,
          protocol_version: quote.protocol_version,
          source: 'pf-from',
          minimum_fee: 3,
          sequence: 9,
          operation: parseRpcJson(operationJson),
          sender_meets_reserve_after_fee: true,
        },
      };
    },
    async submitSignedAssetTransactionFinality(signedJson) {
      seen.submitSignedJson = signedJson;
      return {
        ok: true,
        result: {
          tx_id: 'tx-asset-100b',
          finality: { receipt: { accepted: true, code: 'accepted', confirmed: true, tx_id: 'tx-asset-100b' } },
        },
      };
    },
  };
  const builder = new TxBuilder(rpc, () => wasm);
  const result = await builder.sendAssetTransfer('backup-json', 'pf-from', { reviewedQuote: snapshotQuote(await builder.quoteAsset('pf-from', operation)), operation });
  assert.equal(result.txId, 'tx-asset-100b');
  assert.match(seen.quoteOperationJson, /"amount":99999999999999999/);
  assert.match(seen.signFieldsJson, /"amount":99999999999999999/);
  assert.match(seen.submitSignedJson, /"amount":99999999999999999/);
});

test('asset Confirm signs the reviewed fee and sequence with zero quote calls', async () => {
  const operation = { operation: 'issued_payment', amount: 123, to: 'pf-to' };
  const reviewedQuote = { ...quote, source: 'pf-from', operation, minimum_fee: 1, sequence: 9 };
  const builder = new TxBuilder({ assetFeeQuote() { assert.fail('second quote'); } }, () => ({
    wallet_sign_asset_transaction_fields: (_backup, json) => JSON.parse(json),
  }));
  const { signed } = await builder.signAssetTransaction('fixture', 'pf-from', { operation, reviewedQuote: snapshotQuote(reviewedQuote) });
  assert.equal(signed.fee, 1);
  assert.equal(signed.sequence, 9);
  assert.deepEqual(signed.operation, operation);
});

test('Send polls when inline finality lacks a matching receipt', async () => {
  for (const finality of [{ confirmed: true, tx_id: 'tx' }, { block: { header: { certificate: {} } } },
    { receipt: { accepted: true, code: 'accepted', tx_id: 'other' } }]) {
    const builder = new TxBuilder({
      submitSignedTransferFinality: async () => ({ ok: true, result: { tx_id: 'tx', round_ok: true, finality } }),
    }, () => ({ wallet_transaction_id: () => 'tx', wallet_sign_transfer: () => ({}) }));
    builder.pollReceipt = async () => ({ accepted: null });
    const result = await builder.sendTransfer('fixture', 'pf-from', 'pf-to', 1000, undefined, snapshotQuote(quote));
    assert.equal(result.receipt.accepted, null);
  }
});

test('Send accepts only an accepted receipt for the locally identified signed transaction', async () => {
  const builder = new TxBuilder({}, () => ({ wallet_transaction_id: () => 'local-id' }));
  const receipt = { tx_id: 'local-id', accepted: true, code: 'accepted' };
  const result = { signed: {}, txId: 'local-id', receipt };
  for (const change of [{ code: 'other' }, { tx_id: 'other' }, { accepted: false }]) {
    assert.equal(await builder.hasAcceptedReceipt('transfer', { ...result, receipt: { ...receipt, ...change } }), false);
  }
  assert.equal(await builder.hasAcceptedReceipt('transfer', {
    ...result, txId: 'other', receipt: { ...receipt, tx_id: 'other' },
  }), false);
  assert.equal(await builder.hasAcceptedReceipt('transfer', result), true);
});

function memoryRecoveryStore() {
  let raw = null;
  return { getItem: () => raw, setItem: (_, value) => { raw = value; } };
}

for (const unwrap of [false, true]) {
  const kind = unwrap ? 'unwrap' : 'transfer';
  test(`A1 ${kind} persists the order before the first vote and the certificate before first apply`, async () => {
    const { builder, send, direct, replies } = fastPayDelivery({ unwrap });
    const storage = builder.recoveryStorage = memoryRecoveryStore();
    const snapshots = [];
    const call = builder.rpc.call;
    builder.rpc.call = (method, params) => {
      if (method.endsWith('_sign_v3') || method === direct.method) {
        snapshots.push(loadFastPayRecoveries(storage, 'owner')[0]?.pending);
      }
      return call(method, params);
    };
    replies.push({ ok: true, result: direct });
    const result = await send();
    assert.equal(snapshots.length, 5);
    for (const pending of snapshots.slice(0, 4)) {
      assert.deepEqual(pending?.signed_order, builder.fastPaySignedOrderFromCertificate(result.cert));
    }
    assert.deepEqual(snapshots[4].certificate, result.cert);
  });

  test(`A1 ${kind} keeps the first successful apply quorum saved and provisional through reload`, async () => {
    const { builder, send, direct, replies } = fastPayDelivery({ unwrap });
    const storage = builder.recoveryStorage = memoryRecoveryStore();
    replies.push({ ok: true, result: direct }, recoveryResponse('confirmed'));
    const result = await send();
    const saved = loadFastPayRecoveries(storage, 'owner');
    assert.equal(saved.length, 1);
    assert.deepEqual(saved[0].pending.certificate, result.cert);
    assert.deepEqual(saved[0].pending.apply_acknowledgements, result.acknowledgements);
    const replay = await builder.recoverFastPay(saved[0].pending);
    assert.equal(replay.status, 'finalized');
    assert.equal(loadFastPayRecoveries(storage, 'owner').length, 1);
  });

  test(`A1 ${kind} excludes every reserved input even if the displayed quote is stale`, async () => {
    const { builder, send, calls } = fastPayDelivery({ unwrap });
    const storage = builder.recoveryStorage = memoryRecoveryStore();
    const order = { recovery: { lock_id: 'a'.repeat(96) }, inputs: [{ id: 'other' }, { id: 'input', version: 1 }] };
    saveFastPayRecovery(storage, 'owner', { signed_order: { operation: 'unwrap', signed_order: { order, owner_pubkey_hex: 'owner' } } });
    await assert.rejects(send(), /Insufficient|reserved/);
    assert.equal(calls.some(c => c.method === 'sign'), false);
  });

  test(`A1 ${kind} delivers the certificate and warns on storage quota errors`, async () => {
    for (const [failAt, pending] of [[2, false], [1, false], [3, false], [2, true]]) {
      const { builder, send, calls, direct, replies } = fastPayDelivery({ unwrap });
      const { setItem } = builder.recoveryStorage;
      let writes = 0;
      builder.recoveryStorage.setItem = (...args) => {
        if (++writes >= failAt) throw new DOMException('quota', 'QuotaExceededError');
        setItem(...args);
      };
      replies.push(pending ? recoveryResponse('pending') : { ok: true, result: direct });
      const result = await send().catch(error => error);
      const applies = calls.filter(c => c.method === direct.method);
      assert.equal(applies.length, 1);
      assert.match(result.storageWarning, /browser storage is full.*keep this tab open/i);
      if (pending) assert.ok(result instanceof FastPayRecoveryPendingError);
      else assert.equal(result.status, 'finalized');
      assert.deepEqual(parseRpcJsonWithBigInts(applies[0].params.cert_json), pending ? result.recovery.certificate : result.cert);
    }
  });

  test(`A1 ${kind} clears only unanimous pre-lock refusals and offers a normal payment`, async () => {
    for (const error of [{ message: 'RPC method not allowed' }, { code: 'method_not_found' },
      { code: 'fastpay_disabled' }, { message: 'Unsupported FastPay method' }, { code: 'invalid_request' },
      { code: 'method_not_served_by_profile' }, new Error('RPC method not allowed')]) {
      const { builder, send } = fastPayDelivery({ unwrap });
      const storage = builder.recoveryStorage = memoryRecoveryStore();
      builder.rpc[unwrap ? 'ownedUnwrapSignV3' : 'ownedSignV3'] = async () => {
        if (error instanceof Error) throw error;
        return { ok: false, error };
      };
      await assert.rejects(send(), e => e.code === 'fastpay_not_sent' && /no coin is locked.*normal payment/i.test(e.message));
      assert.equal(loadFastPayRecoveries(storage, 'owner').length, 0);
    }
  });

  test(`A1 ${kind} retains an ambiguous request or one vote mixed with refusals`, async () => {
    for (const first of [{ ok: false, error: { code: 'rpc_timeout' } },
      { ok: true, result: { validator_id: 'validator-0', signature_hex: 'vote' } }]) {
      const { builder, send } = fastPayDelivery({ unwrap });
      const storage = builder.recoveryStorage = memoryRecoveryStore();
      builder.rpc[unwrap ? 'ownedUnwrapSignV3' : 'ownedSignV3'] = async (_, id) => id === 'validator-0'
        ? first : { ok: false, error: { message: 'RPC method not allowed' } };
      await assert.rejects(send(), FastPayRecoveryPendingError);
      assert.equal(loadFastPayRecoveries(storage, 'owner').length, 1);
    }
  });
}

test('A1 a recovery poll during first delivery cannot issue a second apply', async () => {
  const { builder, send, direct } = fastPayDelivery();
  const storage = builder.recoveryStorage = memoryRecoveryStore();
  let requests = 0;
  builder.rpc.ownedApplyV3 = async () => {
    if (++requests > 1) throw Error('duplicate apply');
    const record = loadFastPayRecoveries(storage, 'owner')[0];
    assert.ok(record?.pending.certificate);
    await builder.recoverFastPay(record.pending, { tip: 100 });
    return { ok: true, result: direct };
  };
  assert.equal((await send()).status, 'finalized');
  assert.equal(requests, 1);
});

test('A1 a stopped proxy after an apply quorum preserves acceptance and offers recovery', async () => {
  const { builder, send, direct, replies } = fastPayDelivery();
  const storage = builder.recoveryStorage = memoryRecoveryStore();
  replies.push({ ok: true, result: direct }, recoveryResponse('expired'));
  await send();
  const [{ pending }] = loadFastPayRecoveries(storage, 'owner');
  const result = await builder.recoverFastPay(pending, { tip: 112 });
  assert.equal(result.proxy_status, 'expired');
  assert.equal(result.status, 'finalized');
  assert.deepEqual(result.acknowledgements, pending.apply_acknowledgements);
});

for (const status of ['confirmed', 'cancelled', 'expired', 'retired']) {
  test(`A1 unsigned ${status} on first apply and replay leaves a recoverable order`, async () => {
    const { builder, send, replies } = fastPayDelivery();
    const storage = builder.recoveryStorage = memoryRecoveryStore();
    replies.push(recoveryResponse(status), recoveryResponse(status));
    const expected = ['confirmed', 'cancelled'].includes(status) ? 'pending' : status;
    const result = await send();
    assert.equal(result.status, expected);
    const [{ pending }] = loadFastPayRecoveries(storage, 'owner');
    assert.equal((await builder.recoverFastPay(pending)).status, expected);
    assert.equal(loadFastPayRecoveries(storage, 'owner').length, 1);
    if (expected !== 'pending') assert.equal(pending.proxy_status, status);
  });
}

for (const status of ['confirmed', 'cancelled']) {
  test(`A1 owned_recovery_status ${status} without a certificate is not proof`, async () => {
    const { builder, send, replies, direct } = fastPayDelivery();
    replies.push({ ok: true, result: direct });
    const signed_order = builder.fastPaySignedOrderFromCertificate((await send()).cert);
    builder.rpc.ownedRecoveryStatus = async () => ({ ok: true, result: { status } });
    assert.equal((await builder.recoverFastPay({ signed_order })).status, 'pending');
  });
}

for (const proxy of ['offline', 'refused', 'unfiled', 'pending', 'confirmed', 'finalized', 'expired', 'retired']) {
  test(`A1 wallet files its own certificate after expiry when proxy says ${proxy}`, async () => {
    const { builder, send, replies, direct } = fastPayDelivery();
    replies.push({ ok: true, result: direct });
    const certificate = (await send()).cert;
    const submissions = [];
    let tip = 112;
    let status = 'open_or_unknown';
    builder.rpc.ownedApplyV3 = async () => {
      if (proxy === 'offline') throw new Error('offline');
      if (proxy === 'refused') return { ok: false, error: { code: 'proxy_method_not_allowed' } };
      return proxy === 'finalized' ? { ok: true, result: direct } : recoveryResponse(proxy);
    };
    builder.rpc.ownedRecoveryCapabilities = async () => ({ ok: true, result: { current_height: tip } });
    builder.rpc.ownedRecoveryStatus = async () => ({ ok: true, result: { status } });
    builder.rpc.submitFastlanePrimary = async json => {
      submissions.push(parseRpcJsonWithBigInts(json).operation);
      return { ok: true, result: { tx_id: 'tx' } };
    };
    builder.pollReceipt = async tx_id => ({ tx_id, accepted: true,
      code: tip === 112 ? 'fastpay_recovery_certificate_revealed' : 'fastpay_recovery_confirmed' });
    await builder.recoverFastPay({ certificate });
    assert.deepEqual(submissions[0]?.certificate?.certificate, certificate);
    tip = 119;
    status = 'certificate_revealed';
    const decided = await builder.recoverFastPay({ certificate });
    assert.equal(submissions[1]?.kind, 'fast_pay_recovery_decision');
    assert.equal(submissions[1].request.submitted_at_height, 120);
    assert.ok(!['confirmed', 'confirmed_by_recovery', 'cancelled'].includes(decided.status));
    tip = 125;
    status = 'open_or_unknown';
    await builder.recoverFastPay({ certificate });
    assert.deepEqual(submissions[2]?.certificate?.certificate, certificate);
  });
}

test('A1 explicit cancellation of a stopped certificate files the signed order only after close', async () => {
  const { builder, send, replies, direct } = fastPayDelivery();
  replies.push({ ok: true, result: direct });
  const certificate = (await send()).cert;
  const pending = { certificate, proxy_status: 'retired' };
  let tip = 114;
  const submissions = [];
  builder.rpc.ownedRecoveryCapabilities = async () => ({ ok: true, result: { current_height: tip } });
  builder.rpc.ownedRecoveryStatus = async () => ({ ok: true, result: { status: 'open_or_unknown' } });
  builder.rpc.submitFastlanePrimary = async json => {
    submissions.push(parseRpcJsonWithBigInts(json).operation);
    return { ok: true, result: { tx_id: 'tx' } };
  };
  builder.pollReceipt = async tx_id => ({ tx_id, accepted: true, code: 'fastpay_recovery_cancelled' });
  await builder.recoverFastPay(pending, { cancel: true });
  assert.equal(submissions.length, 0);
  tip = 120;
  const result = await builder.recoverFastPay(pending, { cancel: true });
  assert.equal(submissions[0]?.kind, 'fast_pay_recovery_decision');
  assert.deepEqual(submissions[0].request.signed_order, builder.fastPaySignedOrderFromCertificate(certificate));
  assert.notEqual(result.status, 'cancelled');
});
