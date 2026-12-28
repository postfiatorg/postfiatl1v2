// Transaction builder - orchestrates quote -> sign -> submit -> poll.

import { rpcErrorMessage, stringifyRpcJson } from './rpc-client.js';
import { assertWalletNetwork, parsePftToAtomsBigInt, webWalletApi } from './utils.js';

import { availableFastPayObjects, loadFastPayRecoveries, removeFastPayRecovery, saveFastPayRecovery } from './fastpay-recovery-store.js';
import { verifiedFastPayDecision } from './fastpay.js';
import { hasAcceptedReceipt, matchesFastPayDecisionReceipt, submittedId } from '../../../wallet-extension/lib/reviewed-signing.js';
export { assertTransferQuoteMatchesIntent } from '../../../wallet-extension/lib/tx-builder.js';

const MAX_UINT64 = 18_446_744_073_709_551_615n;
const MAX_SAFE_INT_BIG = BigInt(Number.MAX_SAFE_INTEGER);

function parseExactUint64(value) {
  if (typeof value === 'bigint') {
    return value >= 0n && value <= MAX_UINT64 ? value : null;
  }
  if (typeof value === 'number') {
    return Number.isSafeInteger(value) && value >= 0 ? BigInt(value) : null;
  }
  if (typeof value === 'string' && /^(0|[1-9][0-9]*)$/.test(value)) {
    const parsed = BigInt(value);
    return parsed <= MAX_UINT64 ? parsed : null;
  }
  return null;
}

function jsonAtomValue(atomsBig) {
  return atomsBig <= MAX_SAFE_INT_BIG ? Number(atomsBig) : atomsBig;
}

export const PAYMENT_MEMO_LIMITS = {
  memo_type: 64,
  memo_format: 64,
  memo_data: 256,
  total: 512,
};

export const FASTPAY_MIN_BFT_VALIDATORS = 4;
export const FASTPAY_MAX_BFT_VALIDATORS = 128;
export const FASTPAY_TOO_EARLY_RESENDS = 3;
export const FASTPAY_TOO_EARLY_WAIT_MS = 1500;

export function fastPayBftQuorum(validatorCount) {
  if (
    !Number.isSafeInteger(validatorCount)
    || validatorCount < FASTPAY_MIN_BFT_VALIDATORS
    || validatorCount > FASTPAY_MAX_BFT_VALIDATORS
  ) {
    throw new RangeError(
      `FastPay BFT committee size must be an integer in ${FASTPAY_MIN_BFT_VALIDATORS}..=${FASTPAY_MAX_BFT_VALIDATORS}`,
    );
  }
  return Math.floor((2 * validatorCount) / 3) + 1;
}

const MEMO_KEYS = ['memo_type', 'memo_format', 'memo_data'];
const MEMO_LABELS = {
  memo_type: 'Memo Type',
  memo_format: 'Memo Format',
  memo_data: 'Memo Data',
};

async function getDefaultWasm() {
  const { getWasm } = await import('./wasm-loader.js');
  return getWasm();
}

function memoInputValue(memos, key) {
  const value = memos?.[key];
  if (value === undefined || value === null) return '';
  if (typeof value !== 'string') throw new Error(`${MEMO_LABELS[key]} must be a string`);
  return value;
}

function utf8Bytes(value) {
  return new TextEncoder().encode(value);
}

function bytesToHex(bytes) {
  return Array.from(bytes, b => b.toString(16).padStart(2, '0')).join('');
}

function strictHexToBytes(value, expectedBytes, label) {
  const hex = String(value || '').toLowerCase();
  if (hex.length !== expectedBytes * 2 || !/^[0-9a-f]+$/.test(hex)) {
    throw new Error(`${label} must be ${expectedBytes} bytes of lowercase hex`);
  }
  return Array.from({ length: expectedBytes }, (_, index) => Number.parseInt(hex.slice(index * 2, index * 2 + 2), 16));
}

function receiptFromFinalityResult(txId, result) {
  if (typeof txId !== 'string' || !txId) throw new Error('Submission has no transaction ID');
  const finality = result?.finality;
  if (finality?.receipt?.tx_id === txId) {
    return finality.receipt;
  }

  const hotReceipts = finality?.local_hot_finality || result?.local_hot_finality || [];
  const match = hotReceipts.find(r => r.receipt?.tx_id === txId);
  if (match?.receipt) {
    return match.receipt;
  }

  return null;
}

export function hasMemoFields(memos = {}) {
  return MEMO_KEYS.some(key => {
    const value = memos?.[key];
    return value !== undefined && value !== null && value !== '';
  });
}

export function encodePaymentMemoFields(memos = {}) {
  const encoded = {
    memo_type: '',
    memo_format: '',
    memo_data: '',
  };

  let totalBytes = 0;
  for (const key of MEMO_KEYS) {
    const value = memoInputValue(memos, key);
    const bytes = utf8Bytes(value);
    if (bytes.length > PAYMENT_MEMO_LIMITS[key]) {
      throw new Error(`${MEMO_LABELS[key]} must be ${PAYMENT_MEMO_LIMITS[key]} bytes or less`);
    }
    totalBytes += bytes.length;
    encoded[key] = bytesToHex(bytes);
  }

  if (totalBytes > PAYMENT_MEMO_LIMITS.total) {
    throw new Error(`Memo fields must be ${PAYMENT_MEMO_LIMITS.total} bytes or less in total`);
  }

  return encoded;
}

export function buildTrustSetOperation({ account, issuer, assetId, limit } = {}) {
  if (typeof account !== 'string' || account.length === 0) {
    throw new TypeError('trust_set account must be a nonempty string');
  }
  if (typeof issuer !== 'string' || issuer.length === 0) {
    throw new TypeError('trust_set issuer must be a nonempty string');
  }
  if (account === issuer) {
    throw new Error('trust_set account must differ from issuer');
  }
  if (typeof assetId !== 'string' || !/^[0-9a-f]{96}$/.test(assetId)) {
    throw new TypeError('trust_set assetId must be exactly 96 lowercase hex characters');
  }
  if (typeof limit !== 'number' || !Number.isSafeInteger(limit) || limit <= 0) {
    throw new TypeError('trust_set limit must be a positive safe integer');
  }
  return {
    operation: 'trust_set',
    account,
    issuer,
    asset_id: assetId,
    limit,
    authorized: false,
    frozen: false,
    reserve_paid: 10,
  };
}

function fastPayRecoveryStatus(response) {
  const result = response?.ok === true ? response.result : response?.error;
  if (result?.schema === 'postfiat-fastpay-durable-certificate-v1' || result?.durable_enqueued === true) {
    return 'pending';
  }
  if (['expired', 'retired'].includes(result?.status)) return result.status;
  if (['confirmed', 'cancelled'].includes(result?.status)) return 'pending';
  if (result?.certificate_final === false
    || ['pending', 'revealed', 'unfiled', 'awaiting_decision'].includes(result?.status)) return 'pending';
  return null;
}

// Only explicit refusals before dispatch are safe to forget. Timeouts,
// malformed replies and validator-level failures can hide a durable lock.
function preLockRefusal({ resp, error }) {
  if (!error && resp?.ok !== false) return false;
  const { code, message } = error ?? resp.error ?? {};
  return ['proxy_method_not_allowed', 'rpc_method_not_allowed', 'method_not_allowed', 'method_not_found',
    'unsupported_method', 'unknown_method', 'method_not_served_by_profile', 'fastpay_disabled',
    'fastpay_unsupported', 'owned_lane_disabled', 'invalid_request', -32600, -32601].includes(code)
    || /^(?:RPC method not allowed|(?:unsupported|disabled) FastPay method|FastPay (?:method )?(?:is )?(?:disabled|unsupported|not supported)|invalid request)$/i.test(message);
}

function requiresFastPayQuorum(response) {
  // The proxy gates this flag on a fresh height with at least two blocks left.
  return response?.ok === true && response.result?.certificate_final === true
    && response.result.status == null && !fastPayRecoveryStatus(response);
}

export class FastPayRecoveryPendingError extends Error {
  constructor(message, recovery) {
    super(message);
    this.name = 'FastPayRecoveryPendingError';
    this.code = 'fastpay_recovery_pending';
    this.recovery = recovery;
  }
}

export class TxBuilder {
  #delivering = new Set();

  constructor(rpcClient, wasmProvider, recoveryStorage) {
    this.recoveryStorage = recoveryStorage;
    this.rpc = rpcClient;
    this.getWasm = wasmProvider ? async () => webWalletApi(await wasmProvider()) : getDefaultWasm;
  }

  async hasAcceptedReceipt(kind, { txId, receipt, signed }) {
    const wasm = await this.getWasm();
    const canonicalId = wasm.wallet_transaction_id(kind, stringifyRpcJson(signed));
    return txId === canonicalId && hasAcceptedReceipt(kind, receipt, canonicalId);
  }

  async #submissionResult(kind, response, signedJson, details) {
    const txId = submittedId(await this.getWasm(), kind, signedJson, response);
    const inline = receiptFromFinalityResult(txId, response);
    const receipt = inline || await this.pollReceipt(txId, 30000);
    if (receipt?.accepted === true && !hasAcceptedReceipt(kind, receipt, txId)) {
      throw new Error('An explicit accepted receipt code and matching signed transaction ID are required');
    }
    return { ...details, txId, receipt, ...(inline ? { finality: response.finality } : {}) };
  }

  async requireAccepted(kind, result) {
    if (!await this.hasAcceptedReceipt(kind, result)) {
      throw new Error('An explicit accepted receipt code and matching signed transaction ID are required');
    }
    return result;
  }

  async quoteAsset(source, operation) {
    const response = await this.rpc.assetFeeQuote(source, stringifyRpcJson(operation));
    if (!response.ok) throw new Error('Asset fee quote failed: ' + rpcErrorMessage(response));
    return response.result;
  }

  async fastPayRecoveryCapabilities() {
    if (typeof this.rpc.ownedRecoveryCapabilities !== 'function') return null;
    const response = await this.rpc.ownedRecoveryCapabilities();
    if (!response?.ok || !response.result) {
      throw new Error(`FastPay recovery capability is unavailable: ${rpcErrorMessage(response)}`);
    }
    return response.result;
  }

  // Validators commit a block at slightly different moments. Starting one block
  // back keeps those a block behind from refusing the order as too early.
  async fastPayStartHeight(capabilities) {
    const current = Number(capabilities.current_height);
    let committee;
    try {
      const response = await this.rpc.fastpayRecoveryCommittee(capabilities.committee_epoch);
      committee = response?.ok ? response.result?.committee : null;
    } catch (error) {
      console.warn('FastPay committee read failed:', error?.message || error);
    }
    const first = Number(committee?.valid_from_height);
    // Without the committee's first block only the reported height is known to be allowed.
    if (
      Number(committee?.committee_epoch) !== Number(capabilities.committee_epoch)
      || committee.registry_root !== capabilities.domain.registry_id
      || !Number.isSafeInteger(first)
      || first < 1
      || first > current
    ) {
      return current;
    }
    return Math.max(first, current - 1);
  }

  fastPayRecoveryWindow(capabilities, start) {
    const current = Number(capabilities?.current_height);
    const validity = Number(capabilities?.policy?.max_validity_blocks);
    const recovery = Number(capabilities?.policy?.max_recovery_blocks);
    const committeeEpoch = Number(capabilities?.committee_epoch);
    const expires = start + validity;
    const closes = expires + recovery;
    if (
      capabilities?.schema !== 'postfiat-fastpay-recovery-capabilities-v1'
      || capabilities?.domain?.schema !== 'postfiat-owned-certificate-domain-v3'
      || typeof capabilities?.domain?.registry_id !== 'string'
      || !/^[0-9a-f]{96}$/.test(capabilities.domain.registry_id)
      || capabilities?.policy?.schema !== 'postfiat-fastpay-recovery-policy-v1'
      || ![current, start, validity, recovery, committeeEpoch, expires, closes].every(Number.isSafeInteger)
      || start <= 0
      || start > current
      || validity <= 0
      || recovery <= 0
      || committeeEpoch <= 0
      || current < Number(capabilities.policy.activation_height)
    ) {
      throw new Error('FastPay recovery capability is invalid or inactive');
    }
    return {
      schema: 'postfiat-fastpay-order-recovery-v1',
      committee_epoch: committeeEpoch,
      lock_id: '0'.repeat(96),
      valid_from_height: start,
      expires_at_height: expires,
      recovery_closes_at_height: closes,
    };
  }

  fastPayValidatorContext(validators, capabilities) {
    if (!Array.isArray(validators)) throw new Error('No FastPay validators available');
    const byId = new Map();
    const seenKeys = new Set();
    for (const validator of validators) {
      const validatorId = validator?.node_id || validator?.validator_id || validator?.id;
      const publicKeyHex = validator?.public_key_hex;
      if (
        typeof validatorId !== 'string'
        || validatorId.length === 0
        || validatorId !== validatorId.trim()
        || typeof publicKeyHex !== 'string'
        || publicKeyHex.length === 0
        || publicKeyHex.length % 2 !== 0
        || !/^[0-9a-fA-F]+$/.test(publicKeyHex)
        || byId.has(validatorId)
      ) {
        throw new Error('FastPay validator roster is incomplete or non-distinct');
      }
      const normalizedKey = publicKeyHex.toLowerCase();
      if (seenKeys.has(normalizedKey)) {
        throw new Error('FastPay validator roster is incomplete or non-distinct');
      }
      seenKeys.add(normalizedKey);
      byId.set(validatorId, normalizedKey);
    }
    const rawCount = capabilities?.validator_count;
    const rawQuorum = capabilities?.quorum;
    const validatorCount = typeof rawCount === 'boolean' || rawCount === null || rawCount === ''
      ? NaN
      : Number(rawCount);
    const quorum = typeof rawQuorum === 'boolean' || rawQuorum === null || rawQuorum === ''
      ? NaN
      : Number(rawQuorum);
    if (
      !Number.isSafeInteger(validatorCount)
      || validatorCount < FASTPAY_MIN_BFT_VALIDATORS
      || validatorCount > FASTPAY_MAX_BFT_VALIDATORS
      || byId.size !== validatorCount
    ) {
      throw new Error(
        `FastPay validator roster does not match a valid BFT committee (${FASTPAY_MIN_BFT_VALIDATORS}..=${FASTPAY_MAX_BFT_VALIDATORS} validators)`,
      );
    }
    const expectedQuorum = fastPayBftQuorum(byId.size);
    if (!Number.isSafeInteger(quorum) || quorum !== expectedQuorum) {
      throw new Error(
        `FastPay quorum ${quorum} does not match canonical BFT supermajority threshold ${expectedQuorum} for ${byId.size} validators`,
      );
    }
    if (capabilities?.domain !== undefined) {
      const registryId = capabilities.domain?.registry_id;
      if (typeof registryId !== 'string' || !/^[0-9a-f]{96}$/.test(registryId)) {
        throw new Error('FastPay recovery capability domain registry_id is invalid');
      }
    }
    return { byId, quorum };
  }

  async collectFastPayV3Votes(signedOrder, validators, quorum, unwrap = false) {
    const signedOrderJson = stringifyRpcJson(signedOrder);
    const sign = unwrap ? this.rpc.ownedUnwrapSignV3 : this.rpc.ownedSignV3;
    let collecting = true;
    let allRefusedBeforeLock = true;
    // Resend only these signed bytes. A second order for the same input can lock it.
    const requestVote = async validatorId => {
      for (let resends = 0; ; resends += 1) {
        const resp = await sign.call(this.rpc, signedOrderJson, validatorId);
        const tooEarly = !resp?.ok && /\bNotYetValid\b/.test(resp?.error?.message);
        if (!tooEarly || resends >= FASTPAY_TOO_EARLY_RESENDS) return resp;
        await new Promise(resolve => setTimeout(resolve, FASTPAY_TOO_EARLY_WAIT_MS));
        if (!collecting) return resp;
      }
    };
    const pending = new Set(validators.map((validator) => {
      const validatorId = validator.node_id || validator.validator_id || validator.id;
      const request = requestVote(validatorId)
        .then(resp => ({ validatorId, resp }))
        .catch(error => ({ validatorId, error }));
      return { validatorId, request };
    }));
    const votes = [];
    const failures = [];
    const seen = new Set();
    while (pending.size > 0 && votes.length < quorum) {
      const { item, outcome } = await Promise.race(
        [...pending].map(item => item.request.then(outcome => ({ item, outcome }))),
      );
      pending.delete(item);
      if (!preLockRefusal(outcome)) allRefusedBeforeLock = false;
      const vote = outcome.resp?.result;
      if (
        !outcome.error
        && outcome.resp?.ok
        && vote?.validator_id === outcome.validatorId
        && typeof vote.signature_hex === 'string'
        && vote.signature_hex.length > 0
        && !seen.has(vote.validator_id)
      ) {
        seen.add(vote.validator_id);
        votes.push({ validator_id: vote.validator_id, signature_hex: vote.signature_hex });
      } else {
        failures.push({
          validator_id: outcome.validatorId,
          message: outcome.error?.message || outcome.resp?.error?.message || 'invalid FastPay vote',
        });
      }
    }
    collecting = false;
    return { votes, failures, allRefusedBeforeLock };
  }

  #availableInputs(owner, objects) {
    const storage = this.recoveryStorage ?? globalThis.window?.localStorage;
    return availableFastPayObjects(objects, loadFastPayRecoveries(storage, owner));
  }

  async #deliverFastPayV3(signedOrder, validators, validatorContext, capabilities, operation) {
    const storage = this.recoveryStorage ?? globalThis.window?.localStorage;
    const owner = signedOrder.owner_pubkey_hex;
    const { inputs } = signedOrder.order;
    if (this.#availableInputs(owner, inputs).length !== inputs.length) {
      throw new Error('A FastPay input is already reserved by another payment');
    }
    const pending = { signed_order: { operation, signed_order: signedOrder } };
    const lockId = signedOrder.order.recovery.lock_id;
    let recovery, storageWarning;
    function save(record) {
      recovery = record;
      try {
        saveFastPayRecovery(storage, owner, record);
      } catch (error) {
        const reason = error?.name === 'QuotaExceededError' ? ' (browser storage is full)' : '';
        storageWarning = `Could not save the FastPay recovery record${reason}. Keep this tab open and stay on this screen until settlement.`;
      }
    }
    this.#delivering.add(lockId);
    try {
      save(pending);
      const result = await this.#collectAndApply(pending, validators, validatorContext, capabilities, save);
      return storageWarning ? { ...result, storageWarning, recovery } : result;
    } catch (error) {
      if (error.code === 'fastpay_not_sent' && !storageWarning) removeFastPayRecovery(storage, lockId);
      if (storageWarning && error instanceof FastPayRecoveryPendingError) error.storageWarning = storageWarning;
      throw error;
    } finally {
      this.#delivering.delete(lockId);
    }
  }

  async #collectAndApply(pending, validators, validatorContext, capabilities, save) {
    const { operation, signed_order: signedOrder } = pending.signed_order;
    const owner = signedOrder.owner_pubkey_hex;
    const { votes, failures, allRefusedBeforeLock } = await this.collectFastPayV3Votes(
      signedOrder, validators, validatorContext.quorum, operation === 'unwrap',
    );
    if (!votes.length && allRefusedBeforeLock) {
      throw Object.assign(new Error('FastPay is unavailable. Nothing was sent and no coin is locked. Try a normal payment.'),
        { code: 'fastpay_not_sent' });
    }
    if (votes.length < validatorContext.quorum) {
      throw new FastPayRecoveryPendingError(
        `FastPay collected ${votes.length}/${validatorContext.quorum} votes. Keep the order for recovery.`,
        { ...pending, failures },
      );
    }

    const certificate = {
      order: signedOrder.order, owner_pubkey_hex: owner, owner_signature_hex: signedOrder.owner_signature_hex, votes,
    };
    const retained = { certificate };
    try {
      save(retained);
      const result = await this.#applyFastPayV3(certificate, capabilities, validatorContext);
      if (result.status === 'finalized') retained.apply_acknowledgements = result.acknowledgements;
      if (['expired', 'retired'].includes(result.status)) retained.proxy_status = result.status;
      if (retained.apply_acknowledgements || retained.proxy_status) save(retained);
      return { ...result, order: signedOrder.order, cert: certificate, votes };
    } catch (error) {
      if (error instanceof FastPayRecoveryPendingError) throw error;
      throw new FastPayRecoveryPendingError(error.message, retained);
    }
  }

  // A retry goes straight to apply with the retained certificate. Only the
  // initial transfer may ask for an early custody acknowledgement (W3).
  async #applyFastPayV3(certificate, capabilities, validatorContext, report) {
    const { order } = certificate;
    const unwrap = Object.hasOwn(order, 'to_address');
    const certJson = stringifyRpcJson(certificate);
    let response;
    try {
      response = unwrap
        ? await this.rpc.ownedUnwrapApplyV3(certJson)
        : await this.rpc.ownedApplyV3(certJson, capabilities?.durable_enqueue === true);
    } catch (error) {
      throw new FastPayRecoveryPendingError(`FastPay delivery pending: ${error.message}`, { certificate });
    }
    // Recovery replies use the error envelope for every state except confirmed.
    const result = response?.ok === true ? response.result : response?.error;
    const status = fastPayRecoveryStatus(response);
    if (status && (status !== 'pending' || ['confirmed', 'cancelled'].includes(result?.status))) {
      return { status, applyResult: result, acknowledgements: [] };
    }
    if (!requiresFastPayQuorum(response)) {
      const error = new FastPayRecoveryPendingError('FastPay delivery pending', { certificate });
      error.deliveryFailed = !status;
      throw error;
    }

    // After a reload, verify receipts against the order's original committee,
    // even if another epoch has since become active.
    if (!validatorContext) {
      const epoch = order.recovery.committee_epoch;
      report ??= await this.rpc.fastpayRecoveryCommittee(epoch);
      const committee = report?.ok && report.result?.committee;
      if (committee?.committee_epoch !== epoch || committee.registry_root !== order.domain.registry_id) {
        throw new FastPayRecoveryPendingError('FastPay committee unavailable', { certificate });
      }
      capabilities = {
        committee_epoch: epoch, domain: order.domain,
        quorum: committee.quorum, validator_count: committee.validators?.length,
      };
      validatorContext = this.fastPayValidatorContext(committee.validators, capabilities);
    }
    const wasm = await this.getWasm();
    const digest = unwrap ? wasm.wallet_fastpay_unwrap_certificate_digest(certJson)
      : wasm.wallet_fastpay_transfer_certificate_digest(certJson);
    const acknowledgements = this.verifyFastPayV3Apply(
      wasm, response, certificate, digest, capabilities, validatorContext,
    );
    return { status: 'finalized', applyResult: result, acknowledgements };
  }

  verifyFastPayV3Apply(wasm, response, certificate, certificateDigest, capabilities, validatorContext) {
    if (
      !(validatorContext?.byId instanceof Map)
      || validatorContext.byId.size < FASTPAY_MIN_BFT_VALIDATORS
      || validatorContext.byId.size > FASTPAY_MAX_BFT_VALIDATORS
      || validatorContext.quorum !== fastPayBftQuorum(validatorContext.byId.size)
    ) {
      throw new Error('FastPay apply verification requires a valid BFT validator quorum context');
    }
    const result = response?.result;
    const rows = Array.isArray(result?.apply_acknowledgements)
      ? result.apply_acknowledgements.map(ack => ({ validator_id: ack?.validator_id, ok: true, result: ack }))
      : Array.isArray(result?.validators) ? result.validators : [];
    const accepted = [];
    const seen = new Set();
    let terminalStateDigest = null;
    let orderDigest = null;
    for (const row of rows) {
      const ack = row?.result;
      const validatorId = row?.validator_id;
      const publicKeyHex = validatorContext.byId.get(validatorId);
      if (!row?.ok || !ack || !publicKeyHex || seen.has(validatorId)) continue;
      if (
        ack.validator_id !== validatorId
        || ack.schema !== 'postfiat-fastpay-apply-ack-v1'
        || !ack.domain || Object.keys(ack.domain).length !== Object.keys(capabilities.domain).length
        || Object.entries(capabilities.domain).some(([key, value]) => ack.domain[key] !== value)
        || Number(ack.committee_epoch) !== Number(capabilities.committee_epoch)
        || ack.lock_id !== certificate.order.recovery.lock_id
        || ack.certificate_digest !== certificateDigest
        || (terminalStateDigest !== null && ack.terminal_state_digest !== terminalStateDigest)
        || (orderDigest !== null && ack.order_digest !== orderDigest)
      ) continue;
      try {
        if (!wasm.wallet_verify_fastpay_apply_ack(stringifyRpcJson(ack), publicKeyHex)) continue;
      } catch (_) {
        continue;
      }
      seen.add(validatorId);
      terminalStateDigest = ack.terminal_state_digest;
      orderDigest = ack.order_digest;
      accepted.push(ack);
    }
    if (!requiresFastPayQuorum(response) || accepted.length < validatorContext.quorum) {
      throw new FastPayRecoveryPendingError(
        `FastPay apply has ${accepted.length}/${validatorContext.quorum} authenticated durable acknowledgements`,
        {
          certificate,
          signed_order: this.fastPaySignedOrderFromCertificate(certificate),
          accepted_acknowledgements: accepted,
        },
      );
    }
    return accepted;
  }

  fastPaySignedOrderFromCertificate(certificate) {
    const operation = Object.hasOwn(certificate?.order || {}, 'to_address') ? 'unwrap' : 'transfer';
    return {
      operation,
      signed_order: {
        order: certificate.order,
        owner_pubkey_hex: certificate.owner_pubkey_hex,
        owner_signature_hex: certificate.owner_signature_hex,
      },
    };
  }

  async recoverFastPay(pending, { tip, cancel = false } = {}) {
    const certificate = pending?.certificate;
    const signedOrder = certificate ? this.fastPaySignedOrderFromCertificate(certificate) : pending?.signed_order;
    const order = signedOrder?.signed_order?.order;
    const recovery = order?.recovery;
    if (!recovery?.lock_id) throw new Error('FastPay recovery requires the locally retained signed order');
    if (this.#delivering.has(recovery.lock_id)) return { status: 'pending' };
    if (order.domain) assertWalletNetwork(order.domain);
    const rootProfile = recovery.owner_key_epoch != null;
    const unavailable = error => ({ ok: false, error: { message: error.message } });
    // Proof reads are independent of delivery. A failed fence read must not
    // prevent the holder from filing its own certificate in a short window.
    const [report, fences, chainStatusResponse, capabilities] = await Promise.all([
      this.rpc.fastpayRecoveryCommittee?.(recovery.committee_epoch).catch(unavailable),
      this.rpc.ownedFenceStatus?.(recovery.lock_id).catch(unavailable),
      rootProfile || tip == null ? this.rpc.status?.().catch(unavailable) : null,
      !rootProfile && tip == null ? this.fastPayRecoveryCapabilities().catch(() => null) : null,
    ]);
    const heights = [tip, report?.ok && report.result?.height,
      chainStatusResponse?.ok && (chainStatusResponse.result?.block_height ?? chainStatusResponse.result?.height),
      capabilities?.current_height].filter(h => Number.isSafeInteger(h) && h >= 0);
    const currentHeight = heights.length ? Math.max(...heights) : null;
    let failed = fences?.ok === false || report?.ok === false;
    if (report?.ok && fences?.ok) {
      try {
        const decision = await verifiedFastPayDecision(signedOrder, report.result.committee, fences, currentHeight);
        if (decision) return decision;
      } catch {
        failed = true; // Malformed proof or committee. Keep the original order.
      }
    }

    let progress = pending.apply_acknowledgements?.length
      ? { status: 'finalized', acknowledgements: pending.apply_acknowledgements }
      : { status: 'pending' };
    const windowOpen = currentHeight != null && currentHeight >= recovery.expires_at_height;
    let stopped = ['expired', 'retired'].includes(pending.proxy_status) ? pending.proxy_status : null;
    const apply = signedOrder.operation === 'unwrap' ? this.rpc.ownedUnwrapApplyV3 : this.rpc.ownedApplyV3;
    if (certificate && !cancel && !pending.cancel_requested && !stopped
      && (progress.status === 'pending' || windowOpen) && typeof apply === 'function') {
      assertWalletNetwork(order.domain);
      try {
        const delivery = await this.#applyFastPayV3(certificate, null, null, report);
        if (['expired', 'retired'].includes(delivery.status)) stopped = delivery.status;
        else if (progress.status === 'pending') progress = delivery;
      } catch (error) {
        failed ||= error.deliveryFailed !== false;
      }
    }
    // An order without a certificate is checked automatically but never
    // cancelled automatically. A stopped proxy cannot release a locked coin.
    const waiting = (status = 'pending') => ({
      ...progress, status: progress.status === 'finalized' ? progress.status : stopped || status,
      ...(stopped && { proxy_status: stopped }), retryError: failed,
    });
    if ((!certificate || pending.cancel_requested) && !cancel) return waiting();
    if (rootProfile && !chainStatusResponse?.ok) {
      throw new FastPayRecoveryPendingError(
        `FastPay recovery requires chain status: ${rpcErrorMessage(chainStatusResponse)}`, pending,
      );
    }
    if (cancel && currentHeight != null && currentHeight + 1 < recovery.recovery_closes_at_height) {
      return { ...waiting(), next_action_height: recovery.recovery_closes_at_height };
    }
    if (!windowOpen && typeof apply === 'function') return waiting();
    const response = await this.rpc.ownedRecoveryStatus?.(recovery.lock_id).catch(unavailable);
    const status = response?.ok && (response.result?.lock_id == null || response.result.lock_id === recovery.lock_id)
      ? response.result : null;
    if (['expired', 'retired'].includes(status?.status)) stopped = status.status;
    if (!windowOpen) return waiting();

    const revealed = ['certificate_revealed', 'revealed'].includes(status?.status);
    if (cancel && revealed) return { ...waiting(), detail: 'A certificate is already filed. Check its decision.' };
    try {
      const filing = await this.#fileFastPayRecovery({
        pending, signedOrder, certificate: cancel ? null : certificate, currentHeight, chain: report,
        chainStatusResponse, revealed, status,
      });
      // Even a matching accepted receipt is an unsigned hint. The next block
      // check will independently authenticate the decision.
      return { ...filing, ...waiting(filing.status), ...(cancel && { cancel_requested: true }) };
    } catch (error) {
      if (!stopped && progress.status !== 'finalized') throw error;
      return { ...waiting(), retryError: true, detail: error.message };
    }
  }

  async #fileFastPayRecovery({ pending, signedOrder, certificate, currentHeight, chain, chainStatusResponse, revealed, status }) {
    const recovery = signedOrder.signed_order.order.recovery;
    const rootProfile = recovery.owner_key_epoch != null;
    if (rootProfile && !chain?.ok) throw new FastPayRecoveryPendingError(rpcErrorMessage(chain), pending);
    let compactFilings = false;
    if (rootProfile) {
      const rawCommitteeHeight = chain.result?.height;
      if (
        typeof rawCommitteeHeight !== 'number'
        || !Number.isSafeInteger(rawCommitteeHeight)
        || rawCommitteeHeight < 0
      ) {
        throw new FastPayRecoveryPendingError(
          'FastPay recovery committee reported an invalid height',
          pending,
        );
      }
      const chainStatus = chainStatusResponse.result;
      const rawStatusHeight = chainStatus.block_height !== undefined
        ? chainStatus.block_height
        : chainStatus.height;
      if (typeof rawStatusHeight !== 'number' || !Number.isSafeInteger(rawStatusHeight) || rawStatusHeight < 0) {
        throw new FastPayRecoveryPendingError('Chain status reported an invalid block_height for FastPay recovery', pending);
      }
      const rawActivation = chainStatus.fastpay_compact_recovery_activation_height;
      if (
        rawActivation !== undefined
        && rawActivation !== null
        && (typeof rawActivation !== 'number' || !Number.isSafeInteger(rawActivation) || rawActivation <= 0)
      ) {
        throw new FastPayRecoveryPendingError(
          'Chain status reported an invalid fastpay_compact_recovery_activation_height',
          pending,
        );
      }
      const committeeNext = rawCommitteeHeight + 1;
      const statusNext = rawStatusHeight + 1;
      if (!Number.isSafeInteger(committeeNext) || !Number.isSafeInteger(statusNext)) {
        throw new FastPayRecoveryPendingError('FastPay recovery height overflow', pending);
      }
      if (rawActivation != null && (committeeNext >= rawActivation) !== (statusNext >= rawActivation)) {
        throw new FastPayRecoveryPendingError(
          'Chain status and FastPay committee heights straddle compact recovery activation; retry on next block',
          pending,
        );
      }
      if (rawActivation != null && (currentHeight + 1 >= rawActivation) !== (statusNext >= rawActivation)) {
        throw new FastPayRecoveryPendingError('Retry at a consistent FastPay activation height', pending);
      }
      compactFilings = rawActivation != null && statusNext >= rawActivation;
    }
    const submittedAtHeight = currentHeight + 1;
    if (!Number.isSafeInteger(submittedAtHeight)) throw new Error('FastPay recovery decision height overflow');
    if (revealed && submittedAtHeight < recovery.recovery_closes_at_height) {
      return { status: 'certificate_revealed', next_action_height: recovery.recovery_closes_at_height };
    }
    const wasm = await this.getWasm();
    if (rootProfile && typeof wasm.wallet_build_fastpay_recovery_filing !== 'function') {
      throw new FastPayRecoveryPendingError('Load the new-devnet-accounts wallet to file root-profile recovery', pending);
    }
    const assertFilingKind = (json, expectedKind) => {
      let parsed;
      try {
        parsed = JSON.parse(json);
      } catch (error) {
        throw new FastPayRecoveryPendingError(`Invalid FastPay recovery filing JSON: ${error}`, pending);
      }
      if (parsed?.operation?.kind !== expectedKind) {
        throw new FastPayRecoveryPendingError(
          `FastPay recovery filing form mismatch: expected ${expectedKind}, got ${parsed?.operation?.kind || 'unknown'}`,
          pending,
        );
      }
    };
    // The same reveal redeems an unfiled certificate at or after close.
    if (certificate && !revealed) {
      const reveal = {
        operation: {
          kind: 'fast_pay_recovery_reveal',
          certificate: {
            operation: signedOrder.operation,
            certificate,
          },
        },
      };
      let filingJson = stringifyRpcJson(reveal);
      if (rootProfile) {
        try {
          filingJson = wasm.wallet_build_fastpay_recovery_filing(
            stringifyRpcJson(chain.result.committee),
            filingJson,
            compactFilings,
          );
        } catch (error) {
          throw new FastPayRecoveryPendingError(String(error), pending);
        }
        assertFilingKind(
          filingJson,
          compactFilings ? 'fast_pay_compact_recovery_reveal' : 'fast_pay_recovery_reveal',
        );
      }
      const submit = await this.rpc.submitFastlanePrimary(filingJson);
      if (!submit?.ok || !submit.result?.tx_id) {
        throw new FastPayRecoveryPendingError(
          `FastPay recovery reveal submit failed: ${rpcErrorMessage(submit)}`,
          pending,
        );
      }
      const txId = submittedId(wasm, 'fastlane_primary', filingJson, submit.result);
      const receipt = await this.pollReceipt(txId, 30000);
      if (receipt?.code === 'fastpay_recovery_confirmed' && matchesFastPayDecisionReceipt(receipt, txId)) {
        return { status: 'pending', recovery_status: status, receipt };
      }
      if (!hasAcceptedReceipt('reveal', receipt, txId)) {
        throw new FastPayRecoveryPendingError(
          `FastPay recovery reveal was not accepted: ${receipt?.code || 'unknown'}`,
          pending,
        );
      }
      return {
        status: 'certificate_revealed',
        recovery_status: status,
        receipt,
        next_action_height: recovery.recovery_closes_at_height,
      };
    }
    const decision = {
      operation: {
        kind: 'fast_pay_recovery_decision',
        request: {
          schema: 'postfiat-fastpay-recovery-decision-request-v1',
          submitted_at_height: submittedAtHeight,
          signed_order: signedOrder,
        },
      },
    };
    let filingJson = stringifyRpcJson(decision);
    if (!revealed && (rootProfile || (chain?.result?.committee?.validators && this.rpc.ownedCancelAttestV3))) {
      if (submittedAtHeight < Number(recovery.recovery_closes_at_height)) {
        throw new FastPayRecoveryPendingError('Waiting for the FastPay cancellation window', pending);
      }
      // A later committee may be the sole cancellation witness after rotation.
      // Query installed epochs explicitly so a closed order window can still be recovered.
      let committee = chain.result.committee;
      while (Number(committee.new_orders_through_height) < submittedAtHeight) {
        const nextEpoch = Number(committee.committee_epoch) + 1;
        const next = await this.rpc.fastpayRecoveryCommittee(nextEpoch);
        if (next?.error?.code === 'fastpay_recovery_committee_unknown_epoch') break;
        if (!next?.ok || Number(next.result.committee.committee_epoch) !== nextEpoch) {
          throw new FastPayRecoveryPendingError('Cannot resolve the FastPay attesting committee', pending);
        }
        if (Number(next.result.committee.valid_from_height) > submittedAtHeight) break;
        committee = next.result.committee;
      }
      const orderJson = stringifyRpcJson(signedOrder);
      const responses = await Promise.allSettled(committee.validators.map(
        v => this.rpc.ownedCancelAttestV3(orderJson, v.validator_id, committee.committee_epoch),
      ));
      decision.operation.request.cancel_attestations = responses
        .filter(r => r.status === 'fulfilled' && r.value?.ok).map(r => r.value.result);
      if (rootProfile) {
        try {
          filingJson = wasm.wallet_build_fastpay_recovery_filing(
            stringifyRpcJson(committee),
            stringifyRpcJson(decision),
            compactFilings,
          );
        } catch (error) {
          throw new FastPayRecoveryPendingError(String(error), pending);
        }
        assertFilingKind(
          filingJson,
          compactFilings ? 'fast_pay_compact_recovery_decision' : 'fast_pay_recovery_decision',
        );
      } else {
        filingJson = stringifyRpcJson(decision);
      }
    } else if (rootProfile && revealed) {
      if (compactFilings) {
        if (typeof wasm.wallet_build_fastpay_recovery_confirmation !== 'function') {
          throw new FastPayRecoveryPendingError(
            'Load an updated new-devnet-accounts wallet to file compact FastPay recovery confirmations',
            pending,
          );
        }
        try {
          filingJson = wasm.wallet_build_fastpay_recovery_confirmation(filingJson, true);
        } catch (error) {
          throw new FastPayRecoveryPendingError(String(error), pending);
        }
        assertFilingKind(filingJson, 'fast_pay_compact_recovery_decision');
      } else {
        if (typeof wasm.wallet_build_fastpay_recovery_confirmation === 'function') {
          try {
            filingJson = wasm.wallet_build_fastpay_recovery_confirmation(filingJson, false);
          } catch (error) {
            throw new FastPayRecoveryPendingError(String(error), pending);
          }
        }
        assertFilingKind(filingJson, 'fast_pay_recovery_decision');
      }
    }
    const submit = await this.rpc.submitFastlanePrimary(filingJson);
    if (!submit?.ok || !submit.result?.tx_id) {
      throw new FastPayRecoveryPendingError(
        `FastPay recovery decision submit failed: ${rpcErrorMessage(submit)}`,
        pending,
      );
    }
    const txId = submittedId(wasm, 'fastlane_primary', filingJson, submit.result);
    const receipt = await this.pollReceipt(txId, 30000);
    if (!matchesFastPayDecisionReceipt(receipt, txId)) {
      throw new FastPayRecoveryPendingError(
        `FastPay recovery decision was not accepted: ${receipt?.code || 'unknown'}`,
        pending,
      );
    }
    return {
      status: 'pending',
      recovery_status: status,
      receipt,
    };
  }

  async sendTransfer(backupJson, fromAddress, toAddress, amount, memos = undefined, reviewedQuote = null) {
    const memoFields = encodePaymentMemoFields(memos);
    if (hasMemoFields(memoFields)) {
      return this.sendPaymentV2(backupJson, fromAddress, toAddress, amount, memoFields, reviewedQuote);
    }

    const quote = reviewedQuote;
    const wasm = await this.getWasm();
    const signed = wasm.signReviewed(backupJson, 'transfer', quote, { from: fromAddress, to: toAddress, amount });

    // 4. Submit through the peer-certified finality RPC. The demo wallet must
    // not silently downgrade to a mempool-only submit.
    const signedJson = stringifyRpcJson(signed);
    const submitResp = await this.rpc.submitSignedTransferFinality(signedJson);
    if (!submitResp.ok) throw new Error('Finality submit failed: ' + (submitResp.error?.message || 'unknown'));
    return this.#submissionResult('transfer', submitResp.result, signedJson, { quote, signed });
  }

  /**
   * Publish the wallet's public key to the ledger so other wallets can resolve
   * it for FastPay recipient verification.
   *
   * The L1 execution engine (crates/execution/src/lib_parts/entrypoints.rs)
   * records `public_key_hex` onto the sender's Account on the first Account-lane
   * transfer or payment v2 the sender submits. Wrapping to FastPay
   * (`wrap_owned`) and receiving funds do NOT publish it, so a wallet that has
   * only wrapped/received has `account.public_key_hex === null` and cannot be
   * addressed by FastPay senders.
   *
   * This signs a minimal self-transfer of 1 atom (the smallest non-zero amount)
   * through the standard Account-lane finality path. The execution engine
   * records the signed transaction's `public_key_hex` onto the sender Account.
   * The 1 atom returns to the sender; the only net cost is the transfer fee
   * (`minimum_fee`, typically 1 atom = 0.000001 PFT).
   *
   * @param {string} backupJson - WalletBackupFile JSON
   * @param {string} fromAddress - the wallet's own pf address (also the recipient)
   * @returns {Promise<{txId, receipt, quote, signed}>} the transfer result
   */
  async publishPublicKey(backupJson, fromAddress, reviewedQuote) {
    if (!backupJson) throw new Error('Wallet not unlocked');
    if (!fromAddress) throw new Error('Wallet address is missing');
    // 1 atom is the smallest representable amount (>0). A self-transfer at
    // 1 atom costs only the fee and returns the atom to the sender.
    const PUBLISH_AMOUNT = 1;
    const result = await this.sendTransfer(backupJson, fromAddress, fromAddress, PUBLISH_AMOUNT, undefined, reviewedQuote);
    return this.requireAccepted('transfer', result);
  }

  /**
   * Ensure the wallet's public key is published on the ledger before a
   * FastPay-related action (wrap/unwrap/owned-transfer). Wrapping and
   * receiving do NOT publish the account public key (only an Account-lane
   * transfer/payment does — see entrypoints.rs:341/589), so a wallet that has
   * only ever wrapped would be invisible to FastPay senders. This makes
   * "I wrapped, why can't anyone FastPay me?" impossible by chaining a minimal
   * 1-atom self-transfer before the wrap whenever the key is not yet on-chain.
   *
   * Idempotent: when `publishedPublicKey` is truthy this is a no-op.
   *
   * @param {string} backupJson - WalletBackupFile JSON
   * @param {string} fromAddress - the wallet's own pf address
   * @param {boolean|string|null} publishedPublicKey - account.public_key_hex
   *        from the account RPC. falsy => not published yet => publish now.
   * @returns {Promise<{published: boolean, result?: object}>}
   */
  async ensurePublicKeyPublished(backupJson, fromAddress, publishedPublicKey, reviewedQuote) {
    if (publishedPublicKey) return { published: true };
    const result = await this.publishPublicKey(backupJson, fromAddress, reviewedQuote);
    return { published: true, result };
  }

  // Fund the FastPay owned-object lane through a source-signed,
  // sequence-bound transaction committed by normal consensus.
  async quoteDeposit(sourceAddress, sourcePubkeyHex, amountPft) {
    const amountAtomsBig = parsePftToAtomsBigInt(amountPft);
    if (amountAtomsBig === null || amountAtomsBig <= 0n || amountAtomsBig > MAX_UINT64) {
      throw new Error('FastPay deposit amount must be a positive u64 amount');
    }
    if (!globalThis.crypto?.getRandomValues) {
      throw new Error('Secure browser randomness is unavailable');
    }
    const [capabilities, accountResp] = await Promise.all([
      this.rpc.serverCapabilities(),
      this.rpc.account(sourceAddress),
    ]);
    if (!capabilities?.owned_lane_enabled || !capabilities?.mempool_submit_enabled) {
      throw new Error('Signed FastPay deposit is unavailable from this endpoint');
    }
    if (!capabilities.chain_id || !capabilities.genesis_hash || !capabilities.protocol_version) {
      throw new Error('FastPay deposit chain domain is unavailable');
    }
    if (!accountResp?.ok || !accountResp.result) {
      throw new Error('FastPay deposit account state is unavailable');
    }
    const account = accountResp.result.account || accountResp.result;
    const sequence = Number(account.sequence ?? 0) + 1;
    const feePft = 1;
    const balance = parseExactUint64(account.balance ?? 0);
    if (!Number.isSafeInteger(sequence) || balance === null) {
      throw new Error('FastPay deposit account values are invalid');
    }
    if (balance < amountAtomsBig + BigInt(feePft)) {
      throw new Error(`Insufficient Account balance for ${amountAtomsBig} atoms plus fee`);
    }
    const nonce = new Uint8Array(32);
    globalThis.crypto.getRandomValues(nonce);
    const deposit = {
      domain: {
        chain_id: capabilities.chain_id,
        genesis_hash: strictHexToBytes(capabilities.genesis_hash, 48, 'genesis hash'),
        protocol_version: capabilities.protocol_version,
      },
      source_address: sourceAddress,
      source_pubkey: strictHexToBytes(sourcePubkeyHex, 1952, 'wallet public key'),
      sequence,
      fee_pft: feePft,
      destination_owner_pubkey: strictHexToBytes(sourcePubkeyHex, 1952, 'FastPay owner public key'),
      asset: 'PFT',
      amount_atoms: jsonAtomValue(amountAtomsBig),
      valid_through_height: Number(capabilities.block_height) + 100,
      nonce: Array.from(nonce),
    };
    assertWalletNetwork(capabilities);
    return { chain_id: capabilities.chain_id, genesis_hash: capabilities.genesis_hash, protocol_version: capabilities.protocol_version,
      kind: 'deposit', to: sourceAddress, amount: amountAtomsBig, fee: feePft, deposit };
  }

  async depositToFastPay(backupJson, sourceAddress, sourcePubkeyHex, amountPft, reviewedQuote) {
    const wasm = await this.getWasm();
    const transaction = wasm.signReviewed(backupJson, 'deposit', reviewedQuote, {
      source: sourceAddress, publicKey: sourcePubkeyHex, amount: parsePftToAtomsBigInt(amountPft),
    });
    const submit = await this.rpc.submitFastlanePrimary(stringifyRpcJson(transaction));
    if (!submit?.ok || !submit.result?.tx_id) {
      throw new Error('Signed FastPay deposit submit failed: ' + rpcErrorMessage(submit));
    }
    const txId = submittedId(wasm, 'fastlane_primary', stringifyRpcJson(transaction), submit.result);
    const receipt = await this.pollReceipt(txId, 30000);
    if (!hasAcceptedReceipt('deposit', receipt, txId)) {
      throw new Error(`FastPay deposit requires accepted receipt code owned_deposit_applied; received ${receipt?.code || 'none'}`);
    }
    return { txId, receipt, deposit: reviewedQuote.deposit, transaction };
  }

  async quoteTransfer(fromAddress, toAddress, amount, memoFields = undefined) {
    const quoteResp = memoFields === undefined
      ? await this.rpc.transferFeeQuote(fromAddress, toAddress, amount)
      : await this.rpc.transferFeeQuote(fromAddress, toAddress, amount, memoFields);
    if (!quoteResp.ok) throw new Error('Fee quote failed: ' + (quoteResp.error?.message || 'unknown'));
    return quoteResp.result;
  }

  async sendPaymentV2(backupJson, fromAddress, toAddress, amount, memoFields, reviewedQuote = null) {
    const quote = reviewedQuote;
    const wasm = await this.getWasm();
    const signed = wasm.signReviewed(backupJson, 'payment_v2', quote, {
      from: fromAddress, to: toAddress, amount, memos: [memoFields],
    });
    const signedJson = stringifyRpcJson(signed);
    const submitResp = await this.rpc.submitSignedPaymentV2Finality(signedJson);
    if (!submitResp.ok) throw new Error('Finality submit failed: ' + (submitResp.error?.message || 'unknown'));
    return this.#submissionResult('payment_v2', submitResp.result, signedJson, { quote, signed, paymentV2: true, memos: memoFields });
  }

  async sendAssetTransfer(backupJson, sourceAddress, fields) {
    const { quote, signed, signedJson } = await this.signAssetTransaction(backupJson, sourceAddress, fields);

    // Submit
    const submitAsset = typeof this.rpc.submitSignedAssetTransactionFinality === 'function'
      ? this.rpc.submitSignedAssetTransactionFinality.bind(this.rpc)
      : this.rpc.submitSignedAssetTransaction.bind(this.rpc);
    const submitResp = await submitAsset(signedJson);
    if (!submitResp.ok) throw new Error('Asset submit failed: ' + (submitResp.error?.message || 'unknown'));
    return this.#submissionResult('asset', submitResp.result, signedJson, { quote, signed });
  }

  async signAssetTransaction(backupJson, sourceAddress, fields) {
    const quote = fields.reviewedQuote;
    if (quote?.sender_meets_reserve_after_fee === false) throw new Error('Insufficient balance for asset transaction fee');
    const signed = (await this.getWasm()).signReviewed(backupJson, 'asset', quote, { source: sourceAddress, operation: fields.operation });
    return { quote, signed, signedJson: stringifyRpcJson(signed) };
  }

  async preparePftlUniswapMintPacket(policyHash, mintPacket) {
    const wasm = await this.getWasm();
    if (typeof wasm.wallet_prepare_pftl_uniswap_mint_packet !== 'function') {
      throw new Error('Wallet WASM does not support proof-bound NAVCoin export packets');
    }
    return wasm.wallet_prepare_pftl_uniswap_mint_packet(
      String(policyHash || ''),
      stringifyRpcJson(mintPacket),
    );
  }

  async sendEscrowTransaction(backupJson, sourceAddress, fields, options = {}) {
    const wasm = await this.getWasm();
    const quote = fields.reviewedQuote;
    if (quote?.sender_meets_reserve_after_fee === false) throw new Error('Insufficient balance for escrow transaction fee and locked amount.');
    if (options.sequence != null && quote?.sequence !== options.sequence) throw new Error('Escrow fee quote sequence does not match the reviewed template');
    const signed = wasm.signReviewed(backupJson, 'escrow', quote, { source: sourceAddress, operation: fields.operation });
    const signedJson = stringifyRpcJson(signed);
    const submitEscrow = typeof this.rpc.submitSignedEscrowTransactionFinality === 'function'
      ? this.rpc.submitSignedEscrowTransactionFinality.bind(this.rpc)
      : this.rpc.submitSignedEscrowTransaction.bind(this.rpc);
    const submitResp = await submitEscrow(signedJson);
    if (!submitResp.ok) throw new Error('Escrow submit failed: ' + (submitResp.error?.message || 'unknown'));
    return this.#submissionResult('escrow', submitResp.result, signedJson, { quote, signed });
  }

  async sendOfferTransaction(backupJson, sourceAddress, fields) {
    const wasm = await this.getWasm();

    const quote = fields.reviewedQuote;
    if (quote?.sender_meets_reserve_after_fee === false || quote?.sender_meets_reserve_after_fee_and_reserve === false) {
      throw new Error('Insufficient balance for offer transaction amount and reserve.');
    }
    const signed = wasm.signReviewed(backupJson, 'offer', quote, { source: sourceAddress, operation: fields.operation });

    // Submit
    const signedJson = stringifyRpcJson(signed);
    const submitResp = await this.rpc.submitSignedOfferTransaction(signedJson);
    if (!submitResp.ok) throw new Error('Offer submit failed: ' + (submitResp.error?.message || 'unknown'));
    return this.#submissionResult('offer', submitResp.result, signedJson, { quote, signed });
  }

  /**
   * FastPay owned-transfer: sign an OwnedTransferOrder with the wallet key,
   * collect validator votes via owned_sign RPC, assemble a certificate, and
   * apply it via owned_apply RPC.
   *
   * @param {string} backupJson - WalletBackupFile JSON
   * @param {string} ownerPubkeyHex - wallet public key hex
   * @param {Object} ownedObjects - array of owned objects owned by this wallet
   * @param {string} recipientPubkeyHex - recipient's public key hex
   * @param {number} amountPft - amount in PFT (human-readable, will be converted to atoms)
   * @param {number} feePft - fee in PFT
   * @param {Array} validators - array of { node_id, public_key_hex } from validators RPC
   */
  async quoteOwned(kind, to, amountPft, feePft, changeOwner) {
    const recoveryCapabilities = await this.fastPayRecoveryCapabilities();
    const server = recoveryCapabilities ? null : await this.rpc.serverCapabilities();
    const domain = recoveryCapabilities?.domain || (server?.owned_lane_enabled && server.owned_certificate_domain);
    if (!domain) throw new Error('FastPay certificate domain is unavailable');
    assertWalletNetwork(domain);
    const startHeight = recoveryCapabilities ? await this.fastPayStartHeight(recoveryCapabilities) : null;
    return { ...domain, kind, to, changeOwner, amount: parsePftToAtomsBigInt(amountPft),
      fee: parsePftToAtomsBigInt(feePft, { allowZero: true }), domain, recoveryCapabilities, startHeight };
  }

  async sendOwnedTransfer(backupJson, ownerPubkeyHex, ownedObjects, recipientPubkeyHex, amountPft, feePft, validators, reviewedQuote) {
    const wasm = await this.getWasm();
    assertWalletNetwork(reviewedQuote);
    ownedObjects = this.#availableInputs(ownerPubkeyHex, ownedObjects);
    const { recoveryCapabilities, domain: ownedDomain } = reviewedQuote;
    if (recoveryCapabilities) {
      return this.#sendOwnedTransferV3(
        wasm,
        backupJson,
        ownerPubkeyHex,
        ownedObjects,
        recipientPubkeyHex,
        amountPft,
        feePft,
        validators,
        recoveryCapabilities,
        reviewedQuote,
      );
    }
    const amountAtomsBig = parsePftToAtomsBigInt(amountPft);
    const feeAtomsBig = parsePftToAtomsBigInt(feePft, { allowZero: true });
    if (
      amountAtomsBig === null
      || amountAtomsBig <= 0n
      || feeAtomsBig === null
      || feeAtomsBig < 0n
    ) {
      throw new Error('FastPay amount or fee is invalid');
    }
    const requiredAtomsBig = amountAtomsBig + feeAtomsBig;
    if (amountAtomsBig > MAX_UINT64 || feeAtomsBig > MAX_UINT64 || requiredAtomsBig > MAX_UINT64) {
      throw new Error('FastPay amount exceeds u64 range');
    }

    if (!ownedObjects || ownedObjects.length === 0) {
      throw new Error('No owned objects available for FastPay transfer');
    }
    if (!Array.isArray(validators) || validators.length === 0) {
      throw new Error('No FastPay validators available');
    }

    const candidates = ownedObjects.filter(o => {
      const value = parseExactUint64(o?.value ?? 0);
      return value !== null && value >= requiredAtomsBig;
    });
    if (candidates.length === 0) {
      const largest = ownedObjects.reduce((max, obj) => {
        const value = parseExactUint64(obj?.value ?? 0) ?? 0n;
        return value > max ? value : max;
      }, 0n);
      throw new Error(`Insufficient owned object balance. Need ${requiredAtomsBig} atoms, largest object has ${largest}`);
    }

    const validatorCount = Array.isArray(validators) ? validators.length : 0;
    const quorum = Math.floor((validatorCount * 2) / 3) + 1;
    const attempts = [];

    for (let attemptIndex = 0; attemptIndex < candidates.length; attemptIndex += 1) {
      const input = candidates[attemptIndex];
      const inputValue = parseExactUint64(input.value);
      const change = inputValue - requiredAtomsBig;
      const nonce = (Date.now() * 1000) + attemptIndex;

      // Build the order: 1 input, 1 output to recipient (+ optional change output)
      const outputs = [
        { owner_pubkey_hex: recipientPubkeyHex, value: jsonAtomValue(amountAtomsBig), asset: input.asset },
      ];
      if (change > 0n) {
        outputs.push({ owner_pubkey_hex: ownerPubkeyHex, value: jsonAtomValue(change), asset: input.asset });
      }

      const order = {
        domain: ownedDomain,
        inputs: [{ id: input.id, version: input.version }],
        outputs,
        fee: jsonAtomValue(feeAtomsBig),
        nonce,
        memos: [],
      };

      // 1. Sign the order with the wallet owner's key (WASM)
      const signResult = wasm.signReviewed(backupJson, 'owned_transfer', reviewedQuote, { order });
      const ownerSignatureHex = signResult.owner_signature_hex;
      const signedOwnerPubkeyHex = signResult.owner_pubkey_hex;
      const signedOrderEnvelopeJson = stringifyRpcJson({
        order,
        owner_pubkey_hex: signedOwnerPubkeyHex,
        owner_signature_hex: ownerSignatureHex,
      });

      // 2. Collect validator votes via owned_sign RPC. Request votes in
      // parallel and stop at quorum so one slow validator does not stall a
      // complete FastPay certificate.
      const votes = [];
      const voteFailures = [];
      const voteRequests = validators
        .map(validator => {
          const validatorId = validator.node_id || validator.validator_id || validator.id;
          if (!validatorId) return null;
          const promise = this.rpc.ownedSign(signedOrderEnvelopeJson, validatorId)
            .then(resp => ({ validatorId, resp }))
            .catch(error => ({ validatorId, error }));
          return { validatorId, promise };
        })
        .filter(Boolean);
      const pendingVotes = new Set(voteRequests);

      while (pendingVotes.size > 0 && votes.length < quorum) {
        const { request, result } = await Promise.race(
          [...pendingVotes].map(request => request.promise.then(result => ({ request, result }))),
        );
        pendingVotes.delete(request);
        if (result.error) {
          const message = result.error.message || String(result.error);
          voteFailures.push({ validator_id: result.validatorId, message });
          console.warn(`owned_sign failed for ${result.validatorId}:`, message);
          continue;
        }
        const voteResp = result.resp;
        if (voteResp?.ok && voteResp.result) {
          votes.push({
            validator_id: voteResp.result.validator_id,
            signature_hex: voteResp.result.signature_hex,
          });
        } else {
          const message = voteResp?.error?.message || voteResp?.error?.code || 'owned_sign refused';
          voteFailures.push({ validator_id: result.validatorId, message });
          console.warn(`owned_sign refused for ${result.validatorId}:`, message);
        }
      }

      const attempt = {
        input_id: input.id,
        votes: votes.length,
        failures: voteFailures,
      };
      attempts.push(attempt);

      if (votes.length < quorum) {
        continue;
      }

      // 3. Assemble the certificate
      const cert = {
        order,
        owner_pubkey_hex: signedOwnerPubkeyHex,
        owner_signature_hex: ownerSignatureHex,
        votes,
      };
      const certJson = stringifyRpcJson(cert);

      // 4. Apply the certificate via owned_apply RPC. A quorum-voted
      // certificate that fails apply is not treated as a stale-input retry,
      // because the object may already be locked by the collected votes.
      const applyResp = await this.rpc.ownedApply(certJson);
      const status = fastPayRecoveryStatus(applyResp);
      if (!applyResp.ok && !status) {
        const validatorDetails = Array.isArray(applyResp.error?.validators)
          ? ` (${applyResp.error.validators.slice(0, 3).map(v => `${v.validator_id || v.validatorId}: ${v.error?.message || v.error?.code || 'failed'}`).join('; ')})`
          : '';
        throw new Error('Owned apply failed: ' + (applyResp.error?.message || 'unknown') + validatorDetails);
      }

      return {
        cert,
        status: status ?? 'pending',
        applyResult: applyResp.result ?? applyResp.error,
        order,
        votes,
        input,
        attempts,
      };
    }

    const summarizeAttempt = attempt => {
      const id = String(attempt.input_id || '').slice(0, 12) || 'unknown-input';
      const details = attempt.failures
        .slice(0, 3)
        .map(failure => `${failure.validator_id}: ${failure.message}`)
        .join('; ');
      return details
        ? `${id} collected ${attempt.votes}/${quorum} votes (${details})`
        : `${id} collected ${attempt.votes}/${quorum} votes`;
    };

    if (attempts.length === 1) {
      const [attempt] = attempts;
      const details = attempt.failures.length > 0
        ? ` (${attempt.failures.slice(0, 3).map(failure => `${failure.validator_id}: ${failure.message}`).join('; ')})`
        : '';
      throw new Error(`FastPay collected ${attempt.votes} validator votes, need ${quorum}${details}`);
    }

    throw new Error(`FastPay could not collect ${quorum} validator votes from ${attempts.length} owned objects: ${attempts.map(summarizeAttempt).join(' | ')}`);
  }

  async #sendOwnedTransferV3(
    wasm,
    backupJson,
    ownerPubkeyHex,
    ownedObjects,
    recipientPubkeyHex,
    amountPft,
    feePft,
    validators,
    capabilities,
    reviewedQuote,
  ) {
    const amountAtomsBig = parsePftToAtomsBigInt(amountPft);
    const feeAtomsBig = parsePftToAtomsBigInt(feePft, { allowZero: true });
    if (
      amountAtomsBig === null
      || amountAtomsBig <= 0n
      || feeAtomsBig === null
      || feeAtomsBig < 0n
    ) {
      throw new Error('FastPay amount is invalid');
    }
    const requiredAtomsBig = amountAtomsBig + feeAtomsBig;
    if (amountAtomsBig > MAX_UINT64 || feeAtomsBig > MAX_UINT64 || requiredAtomsBig > MAX_UINT64) {
      throw new Error('FastPay amount exceeds u64 range');
    }
    const validatorContext = this.fastPayValidatorContext(validators, capabilities);
    const input = (ownedObjects || []).find(object => {
      const value = parseExactUint64(object?.value);
      return value !== null
        && value >= requiredAtomsBig
        && object?.id
        && object?.version !== undefined;
    });
    if (!input) throw new Error(`Insufficient owned object balance. Need ${requiredAtomsBig} atoms`);
    const outputs = [{
      owner_pubkey_hex: recipientPubkeyHex,
      value: jsonAtomValue(amountAtomsBig),
      asset: input.asset,
    }];
    const change = parseExactUint64(input.value) - requiredAtomsBig;
    if (change > 0n) {
      outputs.push({ owner_pubkey_hex: ownerPubkeyHex, value: jsonAtomValue(change), asset: input.asset });
    }
    const order = {
      domain: capabilities.domain,
      recovery: this.fastPayRecoveryWindow(capabilities, reviewedQuote.startHeight),
      inputs: [{ id: input.id, version: input.version }],
      outputs,
      fee: jsonAtomValue(feeAtomsBig),
      nonce: Date.now() * 1000,
      memos: [],
    };
    order.recovery.lock_id = wasm.wallet_fastpay_transfer_lock_id(stringifyRpcJson(order));
    const signedOrder = wasm.signReviewed(backupJson, 'owned_transfer', reviewedQuote, { order, capabilities });
    if (
      signedOrder?.owner_pubkey_hex !== ownerPubkeyHex
      || signedOrder?.order?.recovery?.lock_id !== order.recovery.lock_id
    ) {
      throw new Error('Wallet signer returned a different FastPay v3 owner or lock');
    }
    return {
      ...await this.#deliverFastPayV3(signedOrder, validators, validatorContext, capabilities, 'transfer'),
      input,
    };
  }

  /**
   * Standard FastPay unwrap: sign an OwnedUnwrapOrder with the wallet key,
   * collect validator votes via owned_unwrap_sign RPC, assemble a certificate,
   * and apply it via owned_unwrap_apply RPC. The UI supplies an amount; object
   * selection and change are internal wallet details.
   */
  async unwrapOwnedTransfer(backupJson, ownerPubkeyHex, ownedObjects, toAddress, amountPft, feePft, validators, reviewedQuote) {
    const wasm = await this.getWasm();
    assertWalletNetwork(reviewedQuote);
    ownedObjects = this.#availableInputs(ownerPubkeyHex, ownedObjects);
    const { recoveryCapabilities, domain: ownedDomain } = reviewedQuote;
    if (recoveryCapabilities) {
      return this.#unwrapOwnedTransferV3(
        wasm,
        backupJson,
        ownerPubkeyHex,
        ownedObjects,
        toAddress,
        amountPft,
        feePft,
        validators,
        recoveryCapabilities,
        reviewedQuote,
      );
    }
    const amountAtomsBig = parsePftToAtomsBigInt(amountPft, { allowZero: true, allowNegative: true });
    const feeAtomsBig = parsePftToAtomsBigInt(feePft, { allowZero: true, allowNegative: true });
    const maxInputs = 2048;

    if (!ownedObjects || ownedObjects.length === 0) {
      throw new Error('No owned objects available for FastPay unwrap');
    }
    if (!Array.isArray(validators) || validators.length === 0) {
      throw new Error('No FastPay validators available');
    }
    if (!toAddress) {
      throw new Error('Account address is required for FastPay unwrap');
    }
    if (amountAtomsBig === null || amountAtomsBig <= 0n) {
      throw new Error('Unwrap amount must be positive');
    }
    if (feeAtomsBig === null || feeAtomsBig < 0n) {
      throw new Error('Unwrap fee cannot be negative');
    }
    const requiredAtomsBig = amountAtomsBig + feeAtomsBig;
    if (amountAtomsBig > MAX_UINT64 || feeAtomsBig > MAX_UINT64 || requiredAtomsBig > MAX_UINT64) {
      throw new Error('Unwrap amount exceeds u64 range');
    }

    const usableObjects = ownedObjects
      .map((object, index) => {
        try {
          return { object, index, value: BigInt(object?.value ?? 0) };
        } catch (_) {
          return null;
        }
      })
      .filter(item => item && item.value > 0n && item.object?.id && item.object?.version !== undefined && (item.object?.asset || 'PFT') === 'PFT');
    const totalUsable = usableObjects.reduce((sum, item) => sum + item.value, 0n);
    if (totalUsable < requiredAtomsBig) {
      throw new Error(`Insufficient FastPay balance. Need ${requiredAtomsBig} atoms, available objects total ${totalUsable.toString()}`);
    }

    const singleCoverSets = usableObjects
      .filter(item => item.value >= requiredAtomsBig)
      .sort((a, b) => {
        if (a.value < b.value) return -1;
        if (a.value > b.value) return 1;
        return a.index - b.index;
      })
      .map(item => [item.object]);

    const largestFirst = [...usableObjects].sort((a, b) => {
      if (a.value > b.value) return -1;
      if (a.value < b.value) return 1;
      return a.index - b.index;
    });
    const multiCoverSets = [];
    for (let start = 0; start < largestFirst.length; start += 1) {
      const group = [];
      let total = 0n;
      for (let index = start; index < largestFirst.length && group.length < maxInputs; index += 1) {
        group.push(largestFirst[index].object);
        total += largestFirst[index].value;
        if (total >= requiredAtomsBig) {
          if (group.length > 1) multiCoverSets.push(group);
          break;
        }
      }
    }

    const seenInputSets = new Set();
    const candidates = [];
    for (const group of [...singleCoverSets, ...multiCoverSets]) {
      const key = group.map(object => `${object.id}:${object.version}`).sort().join('|');
      if (seenInputSets.has(key)) continue;
      seenInputSets.add(key);
      candidates.push(group);
    }
    if (candidates.length === 0) {
      throw new Error(`No combination of up to ${maxInputs} FastPay objects covers ${requiredAtomsBig} atoms`);
    }

    const validatorCount = validators.length;
    const quorum = Math.floor((validatorCount * 2) / 3) + 1;
    const attempts = [];

    for (let attemptIndex = 0; attemptIndex < candidates.length; attemptIndex += 1) {
      const inputs = candidates[attemptIndex];
      const nonce = (Date.now() * 1000) + attemptIndex;
      const order = {
        domain: ownedDomain,
        inputs: inputs.map(input => ({ id: input.id, version: input.version })),
        to_address: toAddress,
        amount: jsonAtomValue(amountAtomsBig),
        asset: inputs[0]?.asset || 'PFT',
        fee: jsonAtomValue(feeAtomsBig),
        nonce,
        memos: [],
      };

      const signResult = wasm.signReviewed(backupJson, 'unwrap', reviewedQuote, { order });
      const ownerSignatureHex = signResult.owner_signature_hex;
      const signedOwnerPubkeyHex = signResult.owner_pubkey_hex;
      if (
        ownerPubkeyHex
        && signedOwnerPubkeyHex
        && String(signedOwnerPubkeyHex).toLowerCase() !== String(ownerPubkeyHex).toLowerCase()
      ) {
        throw new Error('Wallet signer returned a different FastPay owner public key');
      }
      const signedOrderEnvelopeJson = stringifyRpcJson({
        order,
        owner_pubkey_hex: signedOwnerPubkeyHex,
        owner_signature_hex: ownerSignatureHex,
      });

      const votes = [];
      const voteFailures = [];
      const voteRequests = validators
        .map(validator => {
          const validatorId = validator.node_id || validator.validator_id || validator.id;
          if (!validatorId) return null;
          const promise = this.rpc.ownedUnwrapSign(signedOrderEnvelopeJson, validatorId)
            .then(resp => ({ validatorId, resp }))
            .catch(error => ({ validatorId, error }));
          return { validatorId, promise };
        })
        .filter(Boolean);
      const pendingVotes = new Set(voteRequests);

      while (pendingVotes.size > 0 && votes.length < quorum) {
        const { request, result } = await Promise.race(
          [...pendingVotes].map(request => request.promise.then(result => ({ request, result }))),
        );
        pendingVotes.delete(request);
        if (result.error) {
          const message = result.error.message || String(result.error);
          voteFailures.push({ validator_id: result.validatorId, message });
          console.warn(`owned_unwrap_sign failed for ${result.validatorId}:`, message);
          continue;
        }
        const voteResp = result.resp;
        if (voteResp?.ok && voteResp.result) {
          votes.push({
            validator_id: voteResp.result.validator_id,
            signature_hex: voteResp.result.signature_hex,
          });
        } else {
          const message = voteResp?.error?.message || voteResp?.error?.code || 'owned_unwrap_sign refused';
          voteFailures.push({ validator_id: result.validatorId, message });
          console.warn(`owned_unwrap_sign refused for ${result.validatorId}:`, message);
        }
      }

      const attempt = {
        input_id: inputs.map(input => input.id).join(','),
        input_ids: inputs.map(input => input.id),
        votes: votes.length,
        failures: voteFailures,
      };
      attempts.push(attempt);

      if (votes.length < quorum) {
        continue;
      }

      const cert = {
        order,
        owner_pubkey_hex: signedOwnerPubkeyHex,
        owner_signature_hex: ownerSignatureHex,
        votes,
      };
      const certJson = stringifyRpcJson(cert);
      const applyResp = await this.rpc.ownedUnwrapApply(certJson);
      const status = fastPayRecoveryStatus(applyResp);
      if (!applyResp.ok && !status) {
        const validatorDetails = Array.isArray(applyResp.error?.validators)
          ? ` (${applyResp.error.validators.slice(0, 3).map(v => `${v.validator_id || v.validatorId}: ${v.error?.message || v.error?.code || 'failed'}`).join('; ')})`
          : '';
        throw new Error('Owned unwrap apply failed: ' + (applyResp.error?.message || 'unknown') + validatorDetails);
      }

      return {
        cert,
        status: status ?? 'pending',
        applyResult: applyResp.result ?? applyResp.error,
        order,
        votes,
        input: inputs[0],
        inputs,
        attempts,
      };
    }

    const summarizeAttempt = attempt => {
      const id = String(attempt.input_id || '').slice(0, 12) || 'unknown-input';
      const details = attempt.failures
        .slice(0, 3)
        .map(failure => `${failure.validator_id}: ${failure.message}`)
        .join('; ');
      return details
        ? `${id} collected ${attempt.votes}/${quorum} votes (${details})`
        : `${id} collected ${attempt.votes}/${quorum} votes`;
    };

    if (attempts.length === 1) {
      const [attempt] = attempts;
      const details = attempt.failures.length > 0
        ? ` (${attempt.failures.slice(0, 3).map(failure => `${failure.validator_id}: ${failure.message}`).join('; ')})`
        : '';
      throw new Error(`FastPay unwrap collected ${attempt.votes} validator votes, need ${quorum}${details}`);
    }

    throw new Error(`FastPay unwrap could not collect ${quorum} validator votes from ${attempts.length} owned objects: ${attempts.map(summarizeAttempt).join(' | ')}`);
  }

  async #unwrapOwnedTransferV3(
    wasm,
    backupJson,
    ownerPubkeyHex,
    ownedObjects,
    toAddress,
    amountPft,
    feePft,
    validators,
    capabilities,
    reviewedQuote,
  ) {
    const amountAtomsBig = parsePftToAtomsBigInt(amountPft);
    const feeAtomsBig = parsePftToAtomsBigInt(feePft, { allowZero: true });
    if (
      !toAddress
      || amountAtomsBig === null
      || amountAtomsBig <= 0n
      || feeAtomsBig === null
      || feeAtomsBig < 0n
    ) {
      throw new Error('FastPay unwrap destination or amount is invalid');
    }
    const requiredAtomsBig = amountAtomsBig + feeAtomsBig;
    if (amountAtomsBig > MAX_UINT64 || feeAtomsBig > MAX_UINT64 || requiredAtomsBig > MAX_UINT64) {
      throw new Error('FastPay unwrap destination or amount is invalid');
    }
    const validatorContext = this.fastPayValidatorContext(validators, capabilities);
    const candidates = (ownedObjects || [])
      .filter(object => object?.id && object?.version !== undefined && (object.asset || 'PFT') === 'PFT')
      .map(object => ({ object, value: parseExactUint64(object.value) ?? 0n }))
      .filter(candidate => candidate.value > 0n)
      .sort((left, right) => (left.value > right.value ? -1 : left.value < right.value ? 1 : 0));
    const inputs = [];
    let total = 0n;
    for (const candidate of candidates) {
      inputs.push(candidate.object);
      total += candidate.value;
      if (total >= requiredAtomsBig) break;
      if (inputs.length >= 2048) break;
    }
    if (total < requiredAtomsBig) {
      throw new Error(`Insufficient FastPay balance. Need ${requiredAtomsBig} atoms, available ${total}`);
    }
    const order = {
      domain: capabilities.domain,
      recovery: this.fastPayRecoveryWindow(capabilities, reviewedQuote.startHeight),
      inputs: inputs.map(input => ({ id: input.id, version: input.version })),
      to_address: toAddress,
      amount: jsonAtomValue(amountAtomsBig),
      asset: 'PFT',
      fee: jsonAtomValue(feeAtomsBig),
      nonce: Date.now() * 1000,
      memos: [],
    };
    order.recovery.lock_id = wasm.wallet_fastpay_unwrap_lock_id(stringifyRpcJson(order));
    const signedOrder = wasm.signReviewed(backupJson, 'unwrap', reviewedQuote, { order, capabilities });
    if (
      signedOrder?.owner_pubkey_hex !== ownerPubkeyHex
      || signedOrder?.order?.recovery?.lock_id !== order.recovery.lock_id
    ) {
      throw new Error('Wallet signer returned a different FastPay v3 owner or lock');
    }
    return {
      ...await this.#deliverFastPayV3(signedOrder, validators, validatorContext, capabilities, 'unwrap'),
      input: inputs[0], inputs,
    };
  }

  async pollReceipt(txId, timeoutMs) {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
      await new Promise(r => setTimeout(r, 2000));
      try {
        const resp = await this.rpc.receipts(txId);
        if (resp.ok && resp.result && Array.isArray(resp.result) && resp.result.length > 0) {
          const receipt = resp.result.find(row => row?.tx_id === txId);
          if (receipt) return receipt;
        }
      } catch (e) {
        // keep polling
      }
    }
    return { accepted: null, message: 'timeout' };
  }
}
