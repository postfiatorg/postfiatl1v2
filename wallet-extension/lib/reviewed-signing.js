import { normalizeQuoteForWasm, parseExactUint64, stringifyRpcJson } from './units.js';
import { assertTransferQuoteMatchesIntent } from './tx-builder.js';

const INTEGER_OPERATION_FIELDS = new Set([
  'amount',
  'amount_atoms',
  'taker_gets_amount',
  'taker_pays_amount',
  'cancel_after',
  'epoch',
  'fee',
  'finish_after',
  'limit',
  'mint_amount',
  'mint_amount_atoms',
  'nav_epoch',
  'redeem_amount',
  'redeem_amount_atoms',
  'sequence',
  'settlement_amount',
  'settlement_amount_atoms',
]);

function normalizeOperationForWasm(value, key = null) {
  if (INTEGER_OPERATION_FIELDS.has(key) && typeof value === 'string') {
    const parsed = parseExactUint64(value);
    if (parsed !== null) return parsed;
  }
  if (value === null || typeof value !== 'object') return value;
  if (Array.isArray(value)) return value.map(item => normalizeOperationForWasm(item, null));
  const out = {};
  for (const [childKey, childVal] of Object.entries(value)) {
    out[childKey] = normalizeOperationForWasm(childVal, childKey);
  }
  return out;
}

function stableOperationJson(value, key = null) {
  if (INTEGER_OPERATION_FIELDS.has(key)) {
    if (typeof value === 'number' && Number.isSafeInteger(value) && value >= 0) {
      return JSON.stringify(String(value));
    }
    if (typeof value === 'bigint' && value >= 0n) {
      return JSON.stringify(value.toString());
    }
    if (typeof value === 'string' && /^(0|[1-9][0-9]*)$/.test(value)) {
      return JSON.stringify(BigInt(value).toString());
    }
  }
  if (value === null || typeof value !== 'object') return JSON.stringify(value);
  if (Array.isArray(value)) return `[${value.map(item => stableOperationJson(item, null)).join(',')}]`;
  return `{${Object.keys(value).sort().map(childKey => `${JSON.stringify(childKey)}:${stableOperationJson(value[childKey], childKey)}`).join(',')}}`;
}

const reviews = new WeakSet();

function freezeTree(value) {
  if (value && typeof value === 'object') {
    for (const child of Object.values(value)) freezeTree(child);
    Object.freeze(value);
  }
  return value;
}

// Take the snapshot before rendering the review. RPC-owned objects may be reused.
export function snapshotQuote(quote) {
  if (!quote || typeof quote !== 'object') throw new Error('A reviewed quote is required before signing');
  const snapshot = freezeTree(structuredClone(quote));
  reviews.add(snapshot);
  return snapshot;
}

export function assertNetwork(quote, network) {
  if (!quote) throw new Error('A reviewed quote is required before signing');
  if (!network?.chain_id || quote.chain_id !== network.chain_id) {
    throw new Error('Quote chain_id differs from the configured signing network');
  }
  if (!/^[0-9a-f]{96}$/.test(network.genesis_hash) || quote.genesis_hash !== network.genesis_hash) {
    throw new Error('Quote differs from the pinned genesis hash of the configured signing network');
  }
  if (quote.protocol_version !== network.protocol_version || network.protocol_version !== 1) {
    throw new Error('Unsupported protocol version for the configured signing network');
  }
}

function requireAtoms(actual, reviewed, label) {
  const amount = parseExactUint64(actual);
  if (amount === null || amount !== parseExactUint64(reviewed)) {
    throw new Error(label + ' differs from the reviewed quote');
  }
}

// The caller configures the network at wallet setup. Each entry signs synchronously
// from the supplied review. This module has no RPC client or asynchronous callback.
function createReviewedSigner(network) {
  const pin = Object.freeze({ ...network });
  return function signReviewed(wasm, backup, kind, quote, request) {
    if (!reviews.has(quote)) throw new Error('A reviewed quote snapshot is required before signing');
    assertNetwork(quote, pin);
    if (kind === 'transfer' || kind === 'payment_v2') {
      assertTransferQuoteMatchesIntent(quote, request.from, request.to, request.amount);
      const q = normalizeQuoteForWasm(quote);
      requireAtoms(q.minimum_fee, quote.minimum_fee, 'Fee');
      if (quote.sender_meets_reserve_after_transfer !== true) throw new Error('Insufficient or unknown transfer reserve');
      if (kind === 'transfer') return wasm.wallet_sign_transfer(backup, stringifyRpcJson(q), stringifyRpcJson(request));
      return wasm.wallet_sign_payment_v2(backup, stringifyRpcJson({
        ...pin, to: q.to, amount: q.amount, sequence: q.sequence, fee: q.minimum_fee, memos: request.memos,
      }));
    }
    if (['asset', 'offer', 'escrow'].includes(kind)) {
      if (quote.source !== request.source) throw new Error('Fee quote source does not match the wallet address');
      if (!quote.operation || stableOperationJson(quote.operation) !== stableOperationJson(request.operation)) {
        throw new Error('Fee quote operation does not match the reviewed action');
      }
      requireAtoms(quote.minimum_fee, quote.minimum_fee, 'Fee');
      const q = normalizeQuoteForWasm(quote);
      const fields = stringifyRpcJson({
        ...pin, source: q.source, sequence: q.sequence, fee: q.minimum_fee,
        operation: normalizeOperationForWasm(q.operation),
      });
      if (kind === 'asset') return wasm.wallet_sign_asset_transaction_fields(backup, fields);
      if (kind === 'escrow') return wasm.wallet_sign_escrow_transaction_fields(backup, fields);
      return wasm.wallet_sign_offer_transaction_fields(backup, fields);
    }
    if (kind === 'private_primary') {
      assertNetwork(request, pin);
      for (const key of ['quote_id', 'direction', 'route_id', 'output_mode', 'policy_hash', 'expiry_height',
        'pricing_nav_epoch', 'input_amount_atoms', 'maximum_fee_atoms']) {
        if (request[key] !== quote[key]) throw new Error(key + ' differs from the reviewed quote');
      }
      requireAtoms(request.minimum_output_amount_atoms, quote.output_amount_atoms, 'Minimum output');
      return wasm.wallet_sign_pftl_swap_intent(backup, stringifyRpcJson(request));
    }
    if (quote.kind !== kind) throw new Error('FastPay operation differs from the reviewed quote');
    if (kind === 'deposit') {
      const deposit = quote.deposit;
      const genesis = Array.from(deposit.domain.genesis_hash, byte => byte.toString(16).padStart(2, '0')).join('');
      assertNetwork({ ...deposit.domain, genesis_hash: genesis }, pin);
      requireAtoms(deposit.amount_atoms, request.amount, 'Deposit amount');
      requireAtoms(deposit.amount_atoms, quote.amount, 'Deposit amount');
      requireAtoms(deposit.fee_pft, quote.fee, 'Deposit fee');
      const expectedKey = request.publicKey?.toLowerCase();
      for (const key of [deposit.source_pubkey, deposit.destination_owner_pubkey]) {
        if (key.map(byte => byte.toString(16).padStart(2, '0')).join('') !== expectedKey) {
          throw new Error('Deposit owner differs from the reviewed quote');
        }
      }
      if (deposit.source_address !== request.source || deposit.source_address !== quote.to) throw new Error('Deposit source differs from review');
      return wasm.wallet_sign_owned_deposit(backup, stringifyRpcJson(deposit));
    }
    const { order, capabilities } = request;
    assertNetwork(order.domain, pin);
    if (stringifyRpcJson(order.domain) !== stringifyRpcJson(quote.domain)
      || (capabilities ?? null) !== (quote.recoveryCapabilities ?? null)) {
      throw new Error('FastPay domain or recovery policy differs from the reviewed quote');
    }
    requireAtoms(order.fee, quote.fee, 'FastPay fee');
    const orderJson = stringifyRpcJson(order);
    // durable_enqueue is a proxy transport option. The WASM capability type
    // rejects unknown fields. Keep the reviewed snapshot intact for delivery.
    const { durable_enqueue, ...chainCapabilities } = capabilities ?? {};
    if (kind === 'unwrap') {
      requireAtoms(order.amount, quote.amount, 'Unwrap amount');
      if (order.to_address !== quote.to) throw new Error('Unwrap recipient differs from review');
      return capabilities ? wasm.wallet_sign_owned_unwrap_v3(backup, orderJson, stringifyRpcJson(chainCapabilities))
        : wasm.wallet_sign_owned_unwrap(backup, orderJson);
    }
    if (kind === 'owned_transfer') {
      if (order.outputs.length > 2 || (order.outputs.length === 2 && order.outputs[1].owner_pubkey_hex !== quote.changeOwner)
        || order.outputs.some(output => output.asset !== 'PFT')) throw new Error('FastPay change differs from the reviewed order');
      requireAtoms(order.outputs[0].value, quote.amount, 'FastPay amount');
      if (order.outputs[0].owner_pubkey_hex !== quote.to) throw new Error('FastPay recipient differs from review');
      return capabilities ? wasm.wallet_sign_owned_transfer_v3(backup, orderJson, stringifyRpcJson(chainCapabilities))
        : wasm.wallet_sign_owned_transfer(backup, orderJson);
    }
    throw new Error('Unknown reviewed signing operation');
  };
}

export function submittedId(wasm, kind, signedJson, response) {
  const expected = wasm.wallet_transaction_id(kind, signedJson);
  if (!expected || response?.tx_id !== expected) throw new Error('Submission transaction ID differs from the signed transaction');
  return expected;
}

const receiptCodes = {
  ethereum: ['0x1'], transfer: ['accepted'], payment_v2: ['accepted'], asset: ['accepted'], escrow: ['accepted'], offer: ['accepted'],
  deposit: ['owned_deposit_applied'], reveal: ['fastpay_recovery_certificate_revealed'],
};

export function hasAcceptedReceipt(kind, receipt, canonicalId) {
  return Boolean(canonicalId && receipt?.accepted === true && receipt.tx_id === canonicalId
    && receiptCodes[kind]?.includes(receipt.code));
}

// A matching RPC receipt identifies the filing. Only a verified fence
// quorum can turn this observation into a wallet settlement decision.
export function matchesFastPayDecisionReceipt(receipt, canonicalId) {
  return Boolean(canonicalId && receipt?.accepted === true && receipt.tx_id === canonicalId
    && ['fastpay_recovery_confirmed', 'fastpay_recovery_cancelled'].includes(receipt.code));
}

// Expose only the non-signing operations used by wallet screens alongside the
// reviewed signer. A screen cannot obtain a lower-level signer from getWasm().
export function walletApi(wasm, network) {
  const sign = createReviewedSigner(network);
  const api = { signReviewed: (backup, kind, quote, request) => sign(wasm, backup, kind, quote, request) };
  for (const name of ['random_master_seed', 'wallet_keygen', 'wallet_transaction_id', 'wallet_prepare_pftl_uniswap_mint_packet',
    'wallet_fastpay_transfer_lock_id', 'wallet_fastpay_transfer_certificate_digest', 'wallet_verify_fastpay_apply_ack',
    'wallet_build_fastpay_recovery_filing',
    'wallet_build_fastpay_recovery_confirmation',
    'wallet_fastpay_unwrap_lock_id', 'wallet_fastpay_unwrap_certificate_digest', 'pq_check_address', 'pq_review_payment']) {
    if (typeof wasm[name] === 'function') api[name] = wasm[name].bind(wasm);
  }
  return Object.freeze(api);
}
