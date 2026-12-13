import { sha3_384DomainHex } from './evm.js';

export const SHIELDED_NAVSWAP_ROUTE = 'shielded_navswap';
export const ASSET_ORCHARD_SWAP_ACTION_SCHEMA = 'postfiat-asset-orchard-swap-action-v1';
export const ASSET_ORCHARD_POOL_ID = 'asset-orchard-v1';
export const ASSET_ORCHARD_DELIVERY_DOMAIN = 'postfiat.account.orchard.delivery.v1';
export const ASSET_ORCHARD_DELIVERY_HASH_ALGORITHM = 'SHA3-384';
export const ASSET_ORCHARD_SWAP_CIRCUIT_K = 15;
export const ASSET_ORCHARD_SWAP_CIRCUIT_ID_PRE_CUTOVER = 'asset_orchard.swap.pricing_bound.v4';
export const ASSET_ORCHARD_SWAP_CIRCUIT_ID_SOUND_V1 = 'asset_orchard.swap.pricing_bound.v5';
export const ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_PRE_CUTOVER = 'asset_orchard.private_egress.v2';
export const ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_SOUND_V1 = 'asset_orchard.private_egress.v3';
export const ASSET_ORCHARD_INGRESS_FILE_SCHEMA = 'postfiat-asset-orchard-ingress-file-v2';
export const ASSET_ORCHARD_PRIVATE_EGRESS_FILE_SCHEMA = 'postfiat-asset-orchard-private-egress-file-v1';
export const ASSET_ORCHARD_PRIVATE_EGRESS_ACTION_SCHEMA = 'postfiat-asset-orchard-private-egress-action-v1';
export const SHIELDED_NAVSWAP_EGRESS_POLICY_ID = 'wallet_private_egress_public_exit_v1';
const MAX_SERIALIZED_JSON_INSPECTION_BYTES = 1_048_576;

export const SHIELDED_NAVSWAP_NOTE_STATES = Object.freeze([
  'pending',
  'spendable',
  'locked_for_swap',
  'locked_for_egress',
  'spent',
  'egressed',
  'unknown',
]);

export const SHIELDED_NAVSWAP_P9_STATUS = Object.freeze({
  step: 'P9',
  status: 'explicit_public_exit_required',
  copy: 'Private swap outputs stay private by default. Public exit requires a separate acknowledgement and receipt before bridge-out is available.',
});

export const SHIELDED_PRIVATE_MATERIAL_KEYS = Object.freeze([
  'backup',
  'backup_json',
  'decrypted_backup',
  'key_file',
  'note_file',
  'note_files',
  'note_opening',
  'note_openings',
  'opening',
  'passphrase',
  'private_key',
  'secret_key',
  'seed',
  'seed_phrase',
  'spend_authority',
  'spend_authorization_key',
  'spend_key',
  'spending_key',
]);

const PRIVATE_KEY_PATTERNS = [
  /(^|_)backup(_json)?$/,
  /(^|_)decrypted_backup$/,
  /(^|_)key_file$/,
  /(^|_)mnemonic$/,
  /(^|_)note_file(s)?$/,
  /(^|_)note_opening(s)?$/,
  /(^|_)passphrase$/,
  /(^|_)private_key$/,
  /(^|_)secret_key$/,
  /(^|_)seed(_phrase|_hex)?$/,
  /(^|_)spend(_|$)/,
  /(^|_)spending_key$/,
  /^(diversifier|g_d|pk_d|rho|psi|rcm|nk|rivk|rseed|spend_auth_signing_key|full_viewing_key(_hex)?)$/,
];

const CLEAR_ASSET_ORCHARD_ACTION_KEYS = new Set([
  'amount',
  'amount_atoms',
  'asset_id',
  'asset_tag',
  'asset_tag_hi',
  'asset_tag_lo',
  'diversifier',
  'full_viewing_key',
  'full_viewing_key_hex',
  'g_d',
  'input_note',
  'input_notes',
  'note',
  'note_opening',
  'note_openings',
  'nk',
  'output_note',
  'output_notes',
  'pk_d',
  'psi',
  'rcm',
  'rho',
  'rivk',
  'rseed',
  'spend_auth_signing_key',
  'spend_key',
  'spending_key',
]);

function normalizeKey(key) {
  return String(key || '')
    .replace(/([a-z0-9])([A-Z])/g, '$1_$2')
    .replace(/[^A-Za-z0-9]+/g, '_')
    .replace(/^_+|_+$/g, '')
    .toLowerCase();
}

function isPlainObject(value) {
  return Boolean(value) && typeof value === 'object' && !Array.isArray(value);
}

function stringField(obj, names, fallback = '') {
  for (const name of names) {
    const value = obj?.[name];
    if (value !== undefined && value !== null && String(value).trim()) {
      return String(value).trim();
    }
  }
  return fallback;
}

function boolField(obj, names, fallback = false) {
  for (const name of names) {
    const value = obj?.[name];
    if (value === true || value === false) return value;
    if (typeof value === 'string') {
      const normalized = value.trim().toLowerCase();
      if (normalized === 'true') return true;
      if (normalized === 'false') return false;
    }
  }
  return fallback;
}

function integerField(obj, names) {
  for (const name of names) {
    const value = obj?.[name];
    if (value === undefined || value === null || value === '') continue;
    const parsed = Number.parseInt(String(value), 10);
    if (Number.isSafeInteger(parsed) && parsed >= 0) return parsed;
    return null;
  }
  return null;
}

function arrayField(obj, names) {
  for (const name of names) {
    const value = obj?.[name];
    if (Array.isArray(value)) return value;
  }
  return [];
}

function stableJson(value) {
  if (value === null || typeof value !== 'object') return JSON.stringify(value);
  if (Array.isArray(value)) return `[${value.map(stableJson).join(',')}]`;
  return `{${Object.keys(value).sort().map(key => `${JSON.stringify(key)}:${stableJson(value[key])}`).join(',')}}`;
}

function forbiddenPrivateKey(key) {
  const normalized = normalizeKey(key);
  if (SHIELDED_PRIVATE_MATERIAL_KEYS.includes(normalized)) return true;
  return PRIVATE_KEY_PATTERNS.some(pattern => pattern.test(normalized));
}

const INGRESS_COMMITMENT_OPENING_KEYS = new Set(['g_d', 'pk_d', 'rho', 'psi', 'rcm']);
const HEX_64_LOWER_RE = /^[0-9a-f]{64}$/;

function isValidIngressCommitmentOpeningObject(value) {
  if (!isPlainObject(value)) return false;
  const keys = Object.keys(value);
  if (keys.length !== INGRESS_COMMITMENT_OPENING_KEYS.size) return false;
  for (const field of INGRESS_COMMITMENT_OPENING_KEYS) {
    if (!Object.prototype.hasOwnProperty.call(value, field)) return false;
    const fieldValue = value[field];
    if (typeof fieldValue !== 'string' || !HEX_64_LOWER_RE.test(fieldValue)) return false;
  }
  return true;
}

function isAssetOrchardIngressPayloadObject(value) {
  if (!isPlainObject(value)) return false;
  return value.pool_id === ASSET_ORCHARD_POOL_ID
    && isPlainObject(value.burn_transaction)
    && typeof value.output_commitment === 'string'
    && typeof value.encrypted_output === 'string';
}

function isAssetOrchardIngressPreflightObject(value) {
  if (!isPlainObject(value)) return false;
  return typeof value.output_commitment === 'string'
    && typeof value.encrypted_output === 'string'
    && (typeof value.asset_id === 'string' || typeof value.assetId === 'string')
    && (typeof value.wallet_address === 'string' || typeof value.owner === 'string' || typeof value.source === 'string');
}

export function findShieldedPrivateMaterial(
  value,
  path = '$',
  seen = new WeakSet(),
  depth = 0,
  options = {},
) {
  const allowIngressCommitmentOpening = options?.allowIngressCommitmentOpening === true;
  const allowIngressPreflightCommitmentOpening = options?.allowIngressPreflightCommitmentOpening === true;
  const inValidatedIngressOpening = options?.inValidatedIngressOpening === true;
  const hits = [];
  if (depth > 32) return [{ path, key: 'inspection_depth_exceeded' }];
  if (typeof value === 'string') {
    const trimmed = value.trim();
    if (['{', '['].includes(trimmed[0])) {
      if (trimmed.length > MAX_SERIALIZED_JSON_INSPECTION_BYTES) {
        return [{ path, key: 'serialized_json_inspection_limit_exceeded' }];
      }
      try {
        return findShieldedPrivateMaterial(JSON.parse(trimmed), `${path}<json>`, seen, depth + 1, {
          allowIngressCommitmentOpening: false,
        });
      } catch (_) {
        return hits;
      }
    }
    return hits;
  }
  if (!value || typeof value !== 'object') return hits;
  if (seen.has(value)) return hits;
  seen.add(value);

  if (Array.isArray(value)) {
    value.forEach((item, index) => {
      hits.push(...findShieldedPrivateMaterial(item, `${path}[${index}]`, seen, depth + 1, {
        allowIngressCommitmentOpening: false,
      }));
    });
    return hits;
  }

  const isIngressContainerPath = path === '$.ingress_payload' || path === '$.payload' || path === '$';
  const canExemptCommitmentOpening = (
    allowIngressCommitmentOpening
    && isIngressContainerPath
    && isAssetOrchardIngressPayloadObject(value)
  ) || (
    allowIngressPreflightCommitmentOpening
    && path === '$'
    && isAssetOrchardIngressPreflightObject(value)
  );

  for (const [key, child] of Object.entries(value)) {
    const childPath = `${path}.${key}`;
    const normalized = normalizeKey(key);
    const publicSpendAuthorization = [
      'spend_authorization_signature',
      'spend_authorization_signatures',
    ].includes(normalized);
    const publicIngressCommitmentBinding = inValidatedIngressOpening
      && INGRESS_COMMITMENT_OPENING_KEYS.has(normalized)
      && typeof child === 'string'
      && HEX_64_LOWER_RE.test(child);
    if (!publicSpendAuthorization && !publicIngressCommitmentBinding && forbiddenPrivateKey(key)) {
      hits.push({ path: childPath, key });
    }
    const enterValidatedOpening = canExemptCommitmentOpening
      && key === 'commitment_opening'
      && isValidIngressCommitmentOpeningObject(child);
    const childOptions = enterValidatedOpening
      ? { allowIngressCommitmentOpening: false, inValidatedIngressOpening: true }
      : allowIngressCommitmentOpening && path === '$' && (key === 'ingress_payload' || key === 'payload')
        ? { allowIngressCommitmentOpening: true, inValidatedIngressOpening: false }
        : { allowIngressCommitmentOpening: false, inValidatedIngressOpening: false };
    hits.push(...findShieldedPrivateMaterial(child, childPath, seen, depth + 1, childOptions));
  }
  return hits;
}

export function assertNoShieldedPrivateMaterial(
  value,
  label = 'shielded NAVSwap request',
  options = {},
) {
  const hits = findShieldedPrivateMaterial(value, '$', new WeakSet(), 0, options);
  if (hits.length) {
    const first = hits[0];
    throw new Error(`${label} contains forbidden private wallet material at ${first.path}`);
  }
}

export function isShieldedNavswapRequest(path, body = null) {
  if (String(path || '').startsWith('/api/shielded-nav-swap/')) return true;
  return body?.route === SHIELDED_NAVSWAP_ROUTE || body?.route_id === SHIELDED_NAVSWAP_ROUTE;
}

export function normalizeShieldedAssetRegistry(capability = {}) {
  const rawAssets = arrayField(capability, [
    'asset_registry',
    'assetRegistry',
    'assets',
    'supported_assets',
    'supportedAssets',
  ]);
  return rawAssets.map((asset, index) => {
    const row = isPlainObject(asset) ? asset : {};
    const symbol = stringField(row, ['symbol', 'ticker', 'code', 'asset']).toLowerCase();
    const assetId = stringField(row, ['asset_id', 'assetId', 'id']);
    const precision = integerField(row, ['precision', 'decimals', 'scale']);
    const issuer = stringField(row, ['issuer', 'issuer_address', 'issuerAddress']);
    const navSource = stringField(row, ['nav_source', 'navSource', 'nav_epoch_source', 'price_source']);
    const policyHash = stringField(row, ['policy_hash', 'policyHash', 'nav_policy_hash', 'navPolicyHash']);
    const missing = [];
    if (!symbol) missing.push('symbol');
    if (!assetId) missing.push('asset_id');
    if (precision === null) missing.push('precision');
    if (!issuer) missing.push('issuer');
    if (!navSource) missing.push('nav_source');
    if (!policyHash) missing.push('policy_hash');
    return {
      index,
      symbol,
      asset_id: assetId,
      precision,
      issuer,
      nav_source: navSource,
      policy_hash: policyHash,
      supported: boolField(row, ['supported', 'tradeable', 'enabled'], false),
      display_only: boolField(row, ['display_only', 'displayOnly'], true),
      missing,
      ok: missing.length === 0,
    };
  });
}

function registryLookup(registry) {
  const byKey = new Map();
  for (const asset of registry) {
    if (asset.symbol) byKey.set(asset.symbol.toLowerCase(), asset);
    if (asset.asset_id) byKey.set(asset.asset_id.toLowerCase(), asset);
  }
  return byKey;
}

export function normalizeShieldedSupportedPairs(capability = {}, registry = normalizeShieldedAssetRegistry(capability)) {
  const lookup = registryLookup(registry);
  return arrayField(capability, ['supported_pairs', 'supportedPairs', 'pairs']).map((pair, index) => {
    const row = isPlainObject(pair) ? pair : {};
    const fromKey = stringField(row, ['from_asset', 'fromAsset', 'from', 'base']).toLowerCase();
    const toKey = stringField(row, ['to_asset', 'toAsset', 'to', 'quote']).toLowerCase();
    const fromAsset = lookup.get(fromKey) || null;
    const toAsset = lookup.get(toKey) || null;
    const errors = [];
    if (!fromAsset) errors.push('from asset is not in registry');
    if (!toAsset) errors.push('to asset is not in registry');
    if (fromAsset && !fromAsset.ok) errors.push(`${fromAsset.symbol || fromKey} registry entry is incomplete`);
    if (toAsset && !toAsset.ok) errors.push(`${toAsset.symbol || toKey} registry entry is incomplete`);
    if (fromAsset && fromAsset.supported !== true) errors.push(`${fromAsset.symbol} is display-only`);
    if (toAsset && toAsset.supported !== true) errors.push(`${toAsset.symbol} is display-only`);
    if (boolField(row, ['enabled', 'supported'], false) !== true) errors.push('pair is not enabled by adapter');
    return {
      index,
      from: fromAsset?.symbol || fromKey,
      to: toAsset?.symbol || toKey,
      from_asset_id: fromAsset?.asset_id || '',
      to_asset_id: toAsset?.asset_id || '',
      liquidity_mode: stringField(row, ['liquidity_mode', 'liquidityMode']),
      ok: errors.length === 0,
      errors,
    };
  });
}

const SHIELDED_NAVSWAP_LIQUIDITY_MODES = new Set([
  'bilateral_rfq',
  'operator_inventory',
  'pool_managed_note',
  'issuer_reserve_source',
]);

export function normalizeShieldedNavswapQuote(rawQuote = {}, nowMs = Date.now()) {
  const quote = isPlainObject(rawQuote) ? rawQuote : {};
  const liquidity = isPlainObject(quote.liquidity) ? quote.liquidity : {};
  const mode = stringField(liquidity, ['mode', 'liquidity_mode'], stringField(quote, ['liquidity_mode', 'liquidityMode']));
  const commitment = stringField(liquidity, ['commitment', 'liquidity_commitment'], stringField(quote, ['liquidity_commitment', 'liquidityCommitment']));
  const commitmentStatus = stringField(liquidity, ['commitment_status', 'commitmentStatus'], stringField(quote, ['liquidity_commitment_status', 'liquidityCommitmentStatus']));
  const policyHash = stringField(quote, ['policy_hash', 'policyHash']);
  const quoteBindingHash = stringField(quote, ['quote_binding_hash', 'quoteBindingHash']);
  const generatedAtMs = integerField(quote, ['quote_generated_at_ms', 'quoteGeneratedAtMs']);
  const expiresAtMs = integerField(quote, ['quote_expires_at_ms', 'quoteExpiresAtMs']);
  const missing = [];
  if (quote.schema && quote.schema !== 'postfiat-shielded-navswap-quote-v1') missing.push('schema');
  if (quote.ok !== true) missing.push('ok');
  if (!SHIELDED_NAVSWAP_LIQUIDITY_MODES.has(mode)) missing.push('liquidity_mode');
  if (!/^[0-9a-f]{64}$/.test(commitment) && !/^[0-9a-f]{96}$/.test(commitment)) missing.push('liquidity_commitment');
  if (commitmentStatus !== 'live') missing.push('liquidity_commitment_live');
  if (!/^[0-9a-f]{64}$/.test(policyHash)) missing.push('policy_hash');
  if (!/^[0-9a-f]{64}$/.test(quoteBindingHash)) missing.push('quote_binding_hash');
  if (!stringField(quote, ['output_amount_atoms', 'expected_output', 'outputAmountAtoms'])) missing.push('output_amount_atoms');
  if (expiresAtMs === null) missing.push('quote_expires_at_ms');
  const expired = expiresAtMs !== null && expiresAtMs <= nowMs;
  if (expired) missing.push('quote_not_expired');
  return {
    ok: quote.ok === true,
    ready: quote.ok === true && missing.length === 0,
    schema: quote.schema || '',
    status: stringField(quote, ['status'], quote.ok === true ? 'quote_ready_submit_disabled' : 'quote_unavailable'),
    message: stringField(quote, ['message']),
    from_asset: stringField(quote, ['from_asset', 'fromAsset']),
    to_asset: stringField(quote, ['to_asset', 'toAsset']),
    input_amount_atoms: stringField(quote, ['input_amount_atoms', 'amount_atoms', 'inputAmountAtoms', 'amountAtoms']),
    output_amount_atoms: stringField(quote, ['output_amount_atoms', 'expected_output', 'outputAmountAtoms']),
    minimum_output_atoms: stringField(quote, ['minimum_output_atoms', 'minimumOutputAtoms']),
    price_model: stringField(quote, ['price_model', 'priceModel']),
    quote_generated_at_ms: generatedAtMs,
    quote_expires_at_ms: expiresAtMs,
    expires_in_ms: expiresAtMs === null ? null : Math.max(0, expiresAtMs - nowMs),
    expired,
    liquidity: {
      mode,
      mode_label: stringField(liquidity, ['mode_label', 'modeLabel'], mode),
      source_class: stringField(liquidity, ['source_class', 'sourceClass'], mode),
      trust_class: stringField(liquidity, ['trust_class', 'trustClass'], 'CONTROLLED'),
      counterparty: stringField(liquidity, ['counterparty']),
      commitment,
      commitment_status: commitmentStatus,
      copy: stringField(liquidity, ['copy']),
    },
    policy_hash: policyHash,
    quote_binding_hash: quoteBindingHash,
    failure_mode: stringField(quote, ['failure_mode', 'failureMode']),
    next_gate: stringField(quote, ['next_gate', 'nextGate'], 'Step 7 private swap submit'),
    can_prove: quote.can_prove === true,
    can_run: quote.can_run === true,
    submit_enabled: quote.submit_enabled === true,
    missing,
    raw: quote,
  };
}

function optionalSafeHeight(value, label, { allowZero = false } = {}) {
  if (value === undefined || value === null) return null;
  let parsed;
  if (typeof value === 'number') {
    parsed = value;
  } else if (typeof value === 'string') {
    const trimmed = value.trim();
    if (!/^\d+$/.test(trimmed)) {
      throw new Error(`${label} must be ${allowZero ? 'a non-negative' : 'a positive'} safe integer height`);
    }
    parsed = Number(trimmed);
    const canonical = trimmed.replace(/^0+(?=\d)/, '');
    if (!Number.isSafeInteger(parsed) || String(parsed) !== canonical) {
      throw new Error(`${label} must be ${allowZero ? 'a non-negative' : 'a positive'} safe integer height`);
    }
  } else {
    throw new Error(`${label} must be an integer height`);
  }
  if (!Number.isSafeInteger(parsed) || (allowZero ? parsed < 0 : parsed < 1)) {
    throw new Error(`${label} must be ${allowZero ? 'a non-negative' : 'a positive'} safe integer height`);
  }
  return parsed;
}

function optionalBool(value, label) {
  if (value === undefined || value === null) return null;
  if (typeof value !== 'boolean') throw new Error(`${label} must be a boolean`);
  return value;
}

export function resolveAssetOrchardSoundCircuitsState(options) {
  if (!isPlainObject(options)) {
    throw new Error('Asset-Orchard sound circuits cutover requires a status or readiness object');
  }
  const {
    chainStatus = null,
    privateReadiness = null,
    soundCircuits = null,
    blockHeight = undefined,
    nextHeight = undefined,
    activationHeight = undefined,
  } = options;

  if (chainStatus !== null && chainStatus !== undefined && !isPlainObject(chainStatus)) {
    throw new Error('Asset-Orchard sound circuits chainStatus must be a plain object');
  }
  if (privateReadiness !== null && privateReadiness !== undefined && !isPlainObject(privateReadiness)) {
    throw new Error('Asset-Orchard sound circuits privateReadiness must be a plain object');
  }
  if (soundCircuits !== null && soundCircuits !== undefined && !isPlainObject(soundCircuits)) {
    throw new Error('Asset-Orchard sound circuits soundCircuits must be a plain object');
  }

  const statusObj = chainStatus || null;
  const readinessObj = privateReadiness || null;
  if (statusObj?.ok === false) {
    throw new Error('Asset-Orchard sound circuits chainStatus reported ok=false');
  }
  if (readinessObj?.ok === false) {
    throw new Error('Asset-Orchard sound circuits privateReadiness reported ok=false');
  }
  if (
    readinessObj
    && readinessObj.sound_circuits !== undefined
    && readinessObj.sound_circuits !== null
    && !isPlainObject(readinessObj.sound_circuits)
  ) {
    throw new Error('Asset-Orchard sound circuits privateReadiness.sound_circuits must be a plain object');
  }
  const readinessSoundObj = readinessObj?.sound_circuits || null;
  if (soundCircuits && readinessSoundObj) {
    const directEff = optionalSafeHeight(
      soundCircuits.effective_height ?? soundCircuits.activation_height,
      'soundCircuits.effective_height',
    );
    const nestedEff = optionalSafeHeight(
      readinessSoundObj.effective_height ?? readinessSoundObj.activation_height,
      'privateReadiness.sound_circuits.effective_height',
    );
    if (directEff !== nestedEff) {
      throw new Error('Asset-Orchard sound circuits effective_height disagrees between soundCircuits and privateReadiness');
    }
    const directAct = optionalBool(
      soundCircuits.active_at_next_height ?? soundCircuits.active,
      'soundCircuits.active_at_next_height',
    );
    const nestedAct = optionalBool(
      readinessSoundObj.active_at_next_height ?? readinessSoundObj.active,
      'privateReadiness.sound_circuits.active_at_next_height',
    );
    if (directAct !== null && nestedAct !== null && directAct !== nestedAct) {
      throw new Error('Asset-Orchard sound circuits active flag disagrees between soundCircuits and privateReadiness');
    }
  }
  if (soundCircuits?.error !== undefined && soundCircuits?.error !== null && soundCircuits?.error !== '') {
    throw new Error(`Asset-Orchard sound circuits readiness reported error: ${soundCircuits.error}`);
  }
  if (
    readinessSoundObj?.error !== undefined
    && readinessSoundObj?.error !== null
    && readinessSoundObj?.error !== ''
  ) {
    throw new Error(`Asset-Orchard sound circuits readiness reported error: ${readinessSoundObj.error}`);
  }
  const soundObj = soundCircuits || readinessSoundObj || null;

  const statusBlockHeight = optionalSafeHeight(
    statusObj?.block_height ?? statusObj?.height,
    'chainStatus.block_height',
    { allowZero: true },
  );
  const readinessBlockHeight = optionalSafeHeight(
    readinessObj?.finalized_height,
    'privateReadiness.finalized_height',
    { allowZero: true },
  );
  if (
    statusBlockHeight !== null
    && readinessBlockHeight !== null
    && statusBlockHeight !== readinessBlockHeight
  ) {
    throw new Error('Asset-Orchard sound circuits block height disagrees between chainStatus and privateReadiness');
  }
  const explicitBlockHeight = optionalSafeHeight(blockHeight, 'blockHeight', { allowZero: true });
  if (explicitBlockHeight !== null && statusBlockHeight !== null && explicitBlockHeight !== statusBlockHeight) {
    throw new Error('Asset-Orchard sound circuits blockHeight disagrees with chainStatus.block_height');
  }
  if (explicitBlockHeight !== null && readinessBlockHeight !== null && explicitBlockHeight !== readinessBlockHeight) {
    throw new Error('Asset-Orchard sound circuits blockHeight disagrees with privateReadiness.finalized_height');
  }
  const resolvedBlockHeight = explicitBlockHeight !== null
    ? explicitBlockHeight
    : statusBlockHeight !== null
      ? statusBlockHeight
      : readinessBlockHeight;

  const readinessNextHeight = optionalSafeHeight(readinessObj?.next_height, 'privateReadiness.next_height');
  const directSoundNextHeight = optionalSafeHeight(soundCircuits?.next_height, 'soundCircuits.next_height');
  const nestedSoundNextHeight = optionalSafeHeight(
    readinessSoundObj?.next_height,
    'privateReadiness.sound_circuits.next_height',
  );
  if (
    directSoundNextHeight !== null
    && nestedSoundNextHeight !== null
    && directSoundNextHeight !== nestedSoundNextHeight
  ) {
    throw new Error('Asset-Orchard sound circuits next_height disagrees between soundCircuits and privateReadiness.sound_circuits');
  }
  const soundNextHeight = directSoundNextHeight ?? nestedSoundNextHeight;
  if (readinessNextHeight !== null && soundNextHeight !== null && readinessNextHeight !== soundNextHeight) {
    throw new Error('Asset-Orchard sound circuits next_height disagrees between privateReadiness and soundCircuits');
  }
  const argNextHeight = optionalSafeHeight(nextHeight, 'nextHeight');
  if (argNextHeight !== null && readinessNextHeight !== null && argNextHeight !== readinessNextHeight) {
    throw new Error('Asset-Orchard sound circuits nextHeight disagrees with privateReadiness.next_height');
  }
  if (argNextHeight !== null && soundNextHeight !== null && argNextHeight !== soundNextHeight) {
    throw new Error('Asset-Orchard sound circuits nextHeight disagrees with soundCircuits.next_height');
  }
  const explicitNextHeight = argNextHeight ?? readinessNextHeight ?? soundNextHeight;
  if (
    resolvedBlockHeight !== null
    && explicitNextHeight !== null
    && explicitNextHeight !== resolvedBlockHeight + 1
  ) {
    throw new Error('Asset-Orchard sound circuits nextHeight disagrees with blockHeight + 1');
  }
  const resolvedNextHeight = explicitNextHeight !== null
    ? explicitNextHeight
    : resolvedBlockHeight !== null
      ? resolvedBlockHeight + 1
      : null;
  if (resolvedNextHeight === null) {
    throw new Error('Asset-Orchard sound circuits cutover requires a valid blockHeight or nextHeight from chainStatus or privateReadiness');
  }
  const derivedBlockHeight = resolvedBlockHeight !== null
    ? resolvedBlockHeight
    : resolvedNextHeight > 0
      ? resolvedNextHeight - 1
      : null;

  const statusActivation = optionalSafeHeight(
    statusObj?.asset_orchard_sound_circuits_v1_activation_height,
    'chainStatus.asset_orchard_sound_circuits_v1_activation_height',
  );
  const soundActivation = optionalSafeHeight(
    soundObj?.effective_height ?? soundObj?.activation_height,
    'soundCircuits.effective_height',
  );
  const explicitActivation = optionalSafeHeight(activationHeight, 'activationHeight');
  if (statusObj && soundObj && statusActivation !== soundActivation) {
    throw new Error('Asset-Orchard sound circuits activation height disagrees between chainStatus and readiness');
  }
  if (activationHeight !== undefined) {
    if (statusObj && explicitActivation !== statusActivation) {
      throw new Error('Asset-Orchard sound circuits activationHeight disagrees with chainStatus');
    }
    if (soundObj && explicitActivation !== soundActivation) {
      throw new Error('Asset-Orchard sound circuits activationHeight disagrees with readiness');
    }
  }
  const resolvedActivationHeight = activationHeight !== undefined
    ? explicitActivation
    : statusObj
      ? statusActivation
      : soundActivation;

  const statusActive = optionalBool(
    statusObj?.asset_orchard_sound_circuits_v1_active,
    'chainStatus.asset_orchard_sound_circuits_v1_active',
  );
  const soundActiveAtNext = optionalBool(
    soundObj?.active_at_next_height,
    'soundCircuits.active_at_next_height',
  );
  const soundActiveAlias = optionalBool(soundObj?.active, 'soundCircuits.active');
  if (soundActiveAtNext !== null && soundActiveAlias !== null && soundActiveAtNext !== soundActiveAlias) {
    throw new Error('Asset-Orchard sound circuits active_at_next_height disagrees with active');
  }
  const resolvedSoundActive = soundActiveAtNext !== null ? soundActiveAtNext : soundActiveAlias;

  let active;
  if (resolvedActivationHeight === null) {
    if (statusActive === true || resolvedSoundActive === true) {
      throw new Error('Asset-Orchard sound circuits cannot be active while activation height is unset');
    }
    active = false;
  } else {
    active = resolvedNextHeight >= resolvedActivationHeight;
    if (
      statusActive !== null
      && derivedBlockHeight !== null
      && statusActive !== (derivedBlockHeight >= resolvedActivationHeight)
    ) {
      throw new Error('Asset-Orchard sound circuits chainStatus active flag disagrees with finalized block height and activation height');
    }
    if (resolvedSoundActive !== null && resolvedSoundActive !== active) {
      throw new Error('Asset-Orchard sound circuits readiness active_at_next_height disagrees with next height and activation height');
    }
  }

  return {
    activation_height: resolvedActivationHeight,
    block_height: resolvedBlockHeight,
    next_height: resolvedNextHeight,
    active,
    swap_circuit_id: active
      ? ASSET_ORCHARD_SWAP_CIRCUIT_ID_SOUND_V1
      : ASSET_ORCHARD_SWAP_CIRCUIT_ID_PRE_CUTOVER,
    private_egress_circuit_id: active
      ? ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_SOUND_V1
      : ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_PRE_CUTOVER,
    private_primary_circuit_id: active
      ? ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_SOUND_V1
      : ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_PRE_CUTOVER,
  };
}

function hasSoundCircuitsCutoverContext(expected = {}) {
  if (!isPlainObject(expected)) return false;
  for (const key of [
    'chainStatus',
    'privateReadiness',
    'soundCircuits',
    'blockHeight',
    'nextHeight',
    'activationHeight',
  ]) {
    if (Object.prototype.hasOwnProperty.call(expected, key) && expected[key] !== undefined) {
      return true;
    }
  }
  return false;
}

function resolveProverGeneration(soundCircuits, chainState) {
  if (soundCircuits?.error != null) {
    throw new Error(`Local prover reported a sound_circuits error: ${soundCircuits.error}`);
  }
  const mirror = resolveAssetOrchardSoundCircuitsState({soundCircuits});
  if (!Object.hasOwn(soundCircuits, 'effective_height') || typeof soundCircuits.active_at_next_height !== 'boolean') {
    throw new Error('Incomplete local prover sound_circuits state');
  }
  if (mirror.activation_height !== chainState.activation_height || mirror.active !== chainState.active) {
    throw new Error('Local prover generation disagrees with chain status');
  }
  for (const key of ['swap_circuit_id', 'private_egress_circuit_id', 'private_primary_circuit_id']) {
    if (soundCircuits[key] !== mirror[key]) {
      throw new Error(`Local prover ${key} disagrees with its generation`);
    }
  }
  return mirror;
}

export function normalizeLocalProverReadiness(payload = {}, chainStatus = payload?.chain_status) {
  const readiness = isPlainObject(payload) ? payload : {};
  const circuitId = stringField(readiness, ['circuit_id', 'circuitId']);
  const poolId = stringField(readiness, ['pool_id', 'poolId'], ASSET_ORCHARD_POOL_ID);
  const k = integerField(readiness, ['k', 'circuit_k']);
  const warmSwap = readiness.prover_warm?.circuits?.swap;
  const paramsHash = stringField(readiness, ['params_hash', 'paramsHash']) || stringField(warmSwap || {}, ['params_hash']);
  const vkHash = stringField(readiness, ['vk_hash', 'vkHash']) || stringField(warmSwap || {}, ['vk_hash']);
  const provingKeyHash = stringField(readiness, ['proving_key_hash', 'provingKeyHash', 'pk_hash']);
  const rawSoundCircuits = readiness.sound_circuits ?? readiness.service_readiness?.sound_circuits;
  let soundCircuits = null;
  let soundCircuitsError = null;
  let chainState;
  try {
    chainState = resolveAssetOrchardSoundCircuitsState({chainStatus});
    if (rawSoundCircuits != null) {
      soundCircuits = resolveProverGeneration(rawSoundCircuits, chainState);
    } else if (chainState.activation_height !== null) {
      soundCircuitsError = 'local prover omitted sound_circuits for a governed activation height';
    }
  } catch (error) {
    soundCircuitsError = error.message;
  }
  const missing = [];
  if (!poolId) missing.push('pool_id');
  if (!circuitId) missing.push('circuit_id');
  if (k !== ASSET_ORCHARD_SWAP_CIRCUIT_K) missing.push('k=15');
  if (!paramsHash) missing.push('params_hash');
  if (!vkHash) missing.push('vk_hash');
  if (boolField(readiness, ['local_only', 'localOnly'], false) !== true) missing.push('local_only');
  if (!chainState) missing.push('chain_status');
  else if (soundCircuitsError) missing.push('sound_circuits');
  return {
    local_only: boolField(readiness, ['local_only', 'localOnly'], false),
    ready: boolField(readiness, ['ready'], false) && missing.length === 0,
    status: !chainState ? 'chain_status_unavailable'
      : soundCircuitsError ? 'not_ready' : stringField(readiness, ['status'], missing.length ? 'not_ready' : 'ready'),
    pool_id: poolId,
    circuit_id: circuitId,
    k,
    params_hash: paramsHash,
    vk_hash: vkHash,
    proving_key_hash: provingKeyHash,
    sound_circuits: soundCircuits,
    ...(soundCircuitsError ? { sound_circuits_error: soundCircuitsError } : {}),
    missing,
  };
}

export function shieldedPrivateEgressDisclosureFields({
  walletAddress,
  to,
  assetId,
  amountAtoms,
  noteCommitment = '',
  policyId = SHIELDED_NAVSWAP_EGRESS_POLICY_ID,
} = {}) {
  return {
    schema: 'postfiat-shielded-navswap-private-egress-disclosure-v1',
    route: SHIELDED_NAVSWAP_ROUTE,
    action: 'private_egress_public_exit',
    wallet_address: String(walletAddress || '').trim(),
    destination: String(to || '').trim(),
    asset_id: String(assetId || '').trim().toLowerCase(),
    amount_atoms: String(amountAtoms || ''),
    note_commitment: String(noteCommitment || '').trim().toLowerCase(),
    policy_id: String(policyId || '').trim(),
    visible_after_submit: ['destination', 'asset_id', 'amount_atoms', 'receipt_timing'],
    stays_private: ['note_opening', 'spend_authority', 'wallet_local_note_file'],
  };
}

export async function shieldedPrivateEgressDisclosureHash(disclosure, { cryptoImpl = globalThis.crypto } = {}) {
  const cryptoApi = getCrypto(cryptoImpl);
  const bytes = new TextEncoder().encode(stableJson(disclosure));
  const digest = new Uint8Array(await cryptoApi.subtle.digest('SHA-256', bytes));
  return Array.from(digest, byte => byte.toString(16).padStart(2, '0')).join('');
}

function readinessChainStatus(expected) {
  if (expected.chainStatus !== undefined || !hasSoundCircuitsCutoverContext(expected)) return expected.chainStatus;
  const state = resolveAssetOrchardSoundCircuitsState(expected);
  return {block_height: state.next_height - 1, asset_orchard_sound_circuits_v1_activation_height: state.activation_height};
}

export class LocalAssetOrchardProverClient {
  constructor({
    baseUrl = 'http://127.0.0.1:8789',
    capabilitiesUrl = '/api/navswap/capabilities',
    proxyAuthToken = '',
    fetchImpl = globalThis.fetch,
  } = {}) {
    assertLocalProverUrl(baseUrl);
    if (typeof fetchImpl !== 'function') throw new Error('Local prover fetch implementation is required');
    this.baseUrl = String(baseUrl).replace(/\/+$/, '');
    this.capabilitiesUrl = capabilitiesUrl;
    this.proxyAuthToken = proxyAuthToken;
    this.fetchImpl = fetchImpl;
    this._seenIngressRecipients = new Set();
  }

  async readiness(chainStatus) {
    const payload = await this._request('GET', '/asset-orchard/readiness');
    if (chainStatus === undefined && payload.chain_status == null) {
      const headers = { Accept: 'application/json' };
      if (this.proxyAuthToken) headers.Authorization = `Bearer ${this.proxyAuthToken}`;
      try {
        const response = await this.fetchImpl(this.capabilitiesUrl, { headers });
        if (response.ok) {
          const caps = await response.json();
          chainStatus = caps?.ok === false ? null : caps?.chain_status;
        }
      } catch {
        // The gateway is unavailable. The prover alone cannot confirm its generation.
        chainStatus = null;
      }
    }
    return normalizeLocalProverReadiness(payload, chainStatus);
  }

  async buildSwapAction(body, expected = {}) {
    assertNoShieldedPrivateMaterial(body, 'local Asset-Orchard prover request');
    const resolvedCircuitId = expected?.circuit_id
      || resolveAssetOrchardSoundCircuitsState(expected).swap_circuit_id;
    const payload = await this._request('POST', '/asset-orchard/swap-actions', body);
    const actionJson = typeof payload?.action_json === 'string'
      ? payload.action_json
      : payload?.action
        ? JSON.stringify(payload.action)
        : JSON.stringify(payload);
    const action = payload?.action || JSON.parse(actionJson);
    const verification = verifyAssetOrchardSwapActionJson(action, {
      ...expected,
      circuit_id: resolvedCircuitId,
    });
    return {
      ok: true,
      swap_id: payload?.swap_id || null,
      action,
      action_json: actionJson,
      action_json_bytes: payload?.action_json_bytes || actionJson.length,
      verification,
      vault_update: payload?.vault_update || null,
      readiness: payload?.readiness ? normalizeLocalProverReadiness(payload.readiness, readinessChainStatus(expected)) : null,
    };
  }

  async listNotes() {
    const payload = await this._request('GET', '/asset-orchard/notes');
    return Array.isArray(payload?.notes) ? payload.notes : [];
  }

  async finalizeSwap(body) {
    assertNoShieldedPrivateMaterial(body, 'local Asset-Orchard swap finalize request');
    return this._request('POST', '/asset-orchard/swap-finalize', body);
  }

  async buildPrivateEgressAction(body, expected = {}) {
    assertNoShieldedPrivateMaterial(body, 'local Asset-Orchard private egress request');
    const resolvedCircuitId = expected?.circuit_id
      || resolveAssetOrchardSoundCircuitsState(expected).private_egress_circuit_id;
    const payload = await this._request('POST', '/asset-orchard/private-egress-actions', body);
    const egressJson = typeof payload?.egress_json === 'string'
      ? payload.egress_json
      : payload?.egress
        ? JSON.stringify(payload.egress)
        : JSON.stringify(payload);
    const verification = verifyAssetOrchardPrivateEgressJson(egressJson, {
      ...expected,
      circuit_id: resolvedCircuitId,
    });
    return {
      ok: true,
      egress_id: payload?.egress_id || null,
      egress_json: egressJson,
      egress_json_bytes: payload?.egress_json_bytes || egressJson.length,
      verification,
      vault_update: payload?.vault_update || null,
      readiness: payload?.readiness ? normalizeLocalProverReadiness(payload.readiness, readinessChainStatus(expected)) : null,
    };
  }

  async finalizePrivateEgress(body) {
    assertNoShieldedPrivateMaterial(body, 'local Asset-Orchard private egress finalize request');
    return this._request('POST', '/asset-orchard/private-egress-finalize', body);
  }

  async buildIngressNote(body) {
    // assertNoShieldedPrivateMaterial forbids sending note_seed_hex over HTTP;
    // asset-orchard-local-service derives each note from fresh OS CSPRNG entropy.
    assertNoShieldedPrivateMaterial(body, 'local Asset-Orchard ingress note request');
    const payload = await this._request('POST', '/asset-orchard/ingress-notes', body);
    if (!payload?.wallet_note) {
      throw new Error('Local prover did not return a wallet note');
    }
    const recipientKey = assetOrchardIngressRecipientKey(payload.wallet_note);
    if (recipientKey && this._seenIngressRecipients.has(recipientKey)) {
      const err = new Error('Asset-Orchard ingress note recipient (g_d, pk_d) must be fresh for every deposit');
      err.code = 'asset_orchard_ingress_reused_note_seed';
      throw err;
    }
    if (recipientKey) this._seenIngressRecipients.add(recipientKey);
    return payload;
  }

  async _request(method, path, body = undefined) {
    const options = {
      method,
      headers: { Accept: 'application/json' },
    };
    if (body !== undefined) {
      options.headers['Content-Type'] = 'application/json';
      options.body = JSON.stringify(body);
    }
    const resp = await this.fetchImpl(`${this.baseUrl}${path}`, options);
    const payload = await resp.json();
    if (!resp.ok || payload?.ok === false) {
      throw new Error(payload?.message || payload?.error || `Local prover request failed: ${resp.status}`);
    }
    return payload;
  }
}

export function randomAssetOrchardNoteSeedHex({ cryptoImpl = globalThis.crypto } = {}) {
  const cryptoApi = getCrypto(cryptoImpl);
  const bytes = cryptoApi.getRandomValues(new Uint8Array(32));
  return Array.from(bytes, byte => byte.toString(16).padStart(2, '0')).join('');
}

export function orchardIngressBindingActivationHeightFromStatus(source) {
  if (source === null || source === undefined) return null;
  if (typeof source === 'number') {
    if (!Number.isSafeInteger(source) || source <= 0) {
      throw new Error('orchard_ingress_binding_v1_activation_height must be a positive safe integer');
    }
    return source;
  }
  if (!isPlainObject(source)) {
    throw new Error('orchard_ingress_binding_v1_activation_height source must be an object, positive safe integer, or null');
  }
  if (source.ok === false) {
    throw new Error('orchard_ingress_binding_v1_activation_height status source reported ok=false');
  }
  const root = isPlainObject(source.result) ? source.result : source;
  if (root.ok === false) {
    throw new Error('orchard_ingress_binding_v1_activation_height status source reported ok=false');
  }
  const raw = root.orchard_ingress_binding_v1_activation_height !== undefined
    ? root.orchard_ingress_binding_v1_activation_height
    : root.orchard_ingress_binding?.effective_height !== undefined
      ? root.orchard_ingress_binding.effective_height
      : root.ingress?.orchard_ingress_binding_v1_activation_height;
  if (raw === null || raw === undefined) return null;
  if (typeof raw !== 'number' || !Number.isSafeInteger(raw) || raw <= 0) {
    throw new Error('orchard_ingress_binding_v1_activation_height must be a positive safe integer');
  }
  return raw;
}

export function assetOrchardIngressRecipientKey(source) {
  if (!source || typeof source !== 'object') return null;
  const opening = source.commitment_opening || source.note || source;
  if (!opening || typeof opening !== 'object' || Array.isArray(opening)) return null;
  const gD = opening.g_d;
  const pkD = opening.pk_d;
  if (typeof gD !== 'string' || typeof pkD !== 'string') return null;
  if (!HEX_64_LOWER_RE.test(gD) || !HEX_64_LOWER_RE.test(pkD)) return null;
  return `${gD}:${pkD}`;
}

const HEX_96_LOWER_RE = /^[0-9a-f]{96}$/;

function parsePositiveSafeAtomInteger(raw, label) {
  if (typeof raw === 'number') {
    if (!Number.isSafeInteger(raw) || raw <= 0) {
      throw new Error(`${label} must be a positive safe integer atom amount`);
    }
    return raw;
  }
  if (typeof raw === 'bigint') {
    if (raw <= 0n || raw > BigInt(Number.MAX_SAFE_INTEGER)) {
      throw new Error(`${label} must be a positive safe integer atom amount`);
    }
    return Number(raw);
  }
  if (typeof raw === 'string') {
    const trimmed = raw.trim();
    if (!/^[1-9][0-9]*$/.test(trimmed)) {
      throw new Error(`${label} must be a positive safe integer atom amount`);
    }
    const parsed = Number(trimmed);
    if (!Number.isSafeInteger(parsed) || String(parsed) !== trimmed) {
      throw new Error(`${label} must be a positive safe integer atom amount`);
    }
    return parsed;
  }
  throw new Error(`${label} must be a positive safe integer atom amount`);
}

function projectAssetOrchardCommitmentOpening(source) {
  if (source === null || source === undefined) return null;
  if (!source || typeof source !== 'object' || Array.isArray(source)) {
    throw new Error('Asset-Orchard ingress commitment opening must be an object');
  }
  const fields = ['g_d', 'pk_d', 'rho', 'psi', 'rcm'];
  const parsed = {};
  for (const field of fields) {
    const fieldValue = source[field];
    if (typeof fieldValue !== 'string' || !HEX_64_LOWER_RE.test(fieldValue)) {
      throw new Error(`Asset-Orchard ingress commitment opening ${field} is invalid`);
    }
    parsed[field] = fieldValue;
  }
  return parsed;
}

function canonicalizeAssetOrchardCommitmentOpening(opening) {
  if (opening === null || opening === undefined) return null;
  if (!opening || typeof opening !== 'object' || Array.isArray(opening)) {
    throw new Error('Asset-Orchard ingress commitment opening must be an object');
  }
  const fields = ['g_d', 'pk_d', 'rho', 'psi', 'rcm'];
  const keys = Object.keys(opening);
  if (keys.length !== fields.length || fields.some((field) => !Object.prototype.hasOwnProperty.call(opening, field))) {
    throw new Error('Asset-Orchard ingress commitment opening must provide exact g_d, pk_d, rho, psi, and rcm fields');
  }
  return projectAssetOrchardCommitmentOpening(opening);
}

export function computeAssetOrchardDeliveryDigest({
  poolId = ASSET_ORCHARD_POOL_ID,
  assetId,
  amountAtoms,
  outputCommitment,
  encryptedOutput,
  commitmentOpening = null,
} = {}) {
  if (poolId !== ASSET_ORCHARD_POOL_ID) {
    throw new Error(`Asset-Orchard delivery pool_id must be ${ASSET_ORCHARD_POOL_ID}`);
  }
  const normalizedAssetId = String(assetId || '').trim().toLowerCase();
  if (!HEX_96_LOWER_RE.test(normalizedAssetId)) {
    throw new Error('Asset-Orchard delivery asset_id must be 96 lowercase hex characters');
  }
  const amount = parsePositiveSafeAtomInteger(amountAtoms, 'Asset-Orchard delivery amount');
  if (typeof outputCommitment !== 'string' || !HEX_64_LOWER_RE.test(outputCommitment)) {
    throw new Error('Asset-Orchard delivery output_commitment must be 64 lowercase hex characters');
  }
  if (
    typeof encryptedOutput !== 'string'
    || encryptedOutput.length === 0
    || encryptedOutput.length % 2 !== 0
    || !/^[0-9a-f]+$/.test(encryptedOutput)
    || !/^5046414f454e433[12]/.test(encryptedOutput)
  ) {
    throw new Error('Asset-Orchard delivery encrypted_output must be lowercase PFAOENC1 or PFAOENC2 ciphertext hex');
  }
  const canonicalOpening = canonicalizeAssetOrchardCommitmentOpening(commitmentOpening);
  // Exact match to Rust postfiat_types::asset_orchard_account_delivery:
  // SHA3-384("postfiat.account.orchard.delivery.v1\0" || serde_json::to_vec(&(pool, asset, amount, commitment, ciphertext, opening)))
  const fieldsJson = JSON.stringify([
    poolId,
    normalizedAssetId,
    amount,
    outputCommitment,
    encryptedOutput,
    canonicalOpening,
  ]);
  return sha3_384DomainHex(ASSET_ORCHARD_DELIVERY_DOMAIN, fieldsJson);
}

export function orchardDepositBindingStateFromStatus(source) {
  if (source === null || source === undefined) {
    return {
      specified: false,
      activationHeight: null,
      blockHeight: null,
      nextHeight: null,
      active: null,
      activeAtNextHeight: false,
      deliveryHashAlgorithm: ASSET_ORCHARD_DELIVERY_HASH_ALGORITHM,
      rootAccountChain: false,
    };
  }
  if (!isPlainObject(source)) {
    throw new Error('orchard_deposit_binding_v1 status source must be an object or null');
  }
  if (source.ok === false) {
    throw new Error('orchard_deposit_binding_v1 status source reported ok=false');
  }
  const root = isPlainObject(source.result) ? source.result : source;
  if (root.ok === false) {
    throw new Error('orchard_deposit_binding_v1 status source reported ok=false');
  }
  const rawDeliveryHash = root.orchard_delivery_hash !== undefined
    ? root.orchard_delivery_hash
    : root.orchard_delivery_hash_algorithm;
  if (rawDeliveryHash !== undefined && rawDeliveryHash !== null) {
    if (rawDeliveryHash === 'SHA-384') {
      throw new Error('Unsupported orchard_delivery hash algorithm SHA-384 in browser wallet');
    }
    if (rawDeliveryHash !== ASSET_ORCHARD_DELIVERY_HASH_ALGORITHM) {
      throw new Error(`Invalid orchard_delivery_hash value: ${rawDeliveryHash}`);
    }
  }
  const rootAccountChain = root.orchard_delivery_hash === ASSET_ORCHARD_DELIVERY_HASH_ALGORITHM;

  const nested = isPlainObject(root.orchard_deposit_binding) ? root.orchard_deposit_binding : null;
  const rawHeight = root.orchard_deposit_binding_v1_activation_height !== undefined
    ? root.orchard_deposit_binding_v1_activation_height
    : nested?.effective_height !== undefined
      ? nested.effective_height
      : root.ingress?.orchard_deposit_binding_v1_activation_height;
  if (rawHeight !== undefined && rawHeight !== null) {
    if (typeof rawHeight !== 'number' || !Number.isSafeInteger(rawHeight) || rawHeight <= 0) {
      throw new Error('orchard_deposit_binding_v1_activation_height must be a positive safe integer');
    }
  }
  const activationHeight = rawHeight ?? null;

  const rawActive = root.orchard_deposit_binding_v1_active;
  if (rawActive !== undefined && rawActive !== null && typeof rawActive !== 'boolean') {
    throw new Error('orchard_deposit_binding_v1_active must be a boolean or null');
  }
  const rawActiveAtNext = root.orchard_deposit_binding_v1_active_at_next_height !== undefined
    ? root.orchard_deposit_binding_v1_active_at_next_height
    : nested?.active_at_next_height !== undefined
      ? nested.active_at_next_height
      : root.orchard_delivery_required;
  if (rawActiveAtNext !== undefined && rawActiveAtNext !== null && typeof rawActiveAtNext !== 'boolean') {
    throw new Error('orchard_deposit_binding_v1_active_at_next_height must be a boolean or null');
  }
  const rawBlockHeight = root.block_height !== undefined
    ? root.block_height
    : root.height !== undefined
      ? root.height
      : root.finalized_height;
  if (rawBlockHeight !== undefined && rawBlockHeight !== null) {
    if (typeof rawBlockHeight !== 'number' || !Number.isSafeInteger(rawBlockHeight) || rawBlockHeight < 0) {
      throw new Error('orchard_deposit_binding_v1 block_height must be a non-negative safe integer');
    }
  }
  const blockHeight = rawBlockHeight ?? null;
  const rawNextHeight = nested?.next_height !== undefined ? nested.next_height : root.next_height;
  if (rawNextHeight !== undefined && rawNextHeight !== null) {
    if (typeof rawNextHeight !== 'number' || !Number.isSafeInteger(rawNextHeight) || rawNextHeight <= 0) {
      throw new Error('orchard_deposit_binding_v1 next_height must be a positive safe integer');
    }
  }
  if (blockHeight !== null && rawNextHeight !== undefined && rawNextHeight !== null && rawNextHeight !== blockHeight + 1) {
    throw new Error('orchard_deposit_binding_v1 next_height disagrees with block_height + 1');
  }
  const nextHeight = rawNextHeight ?? (blockHeight !== null ? blockHeight + 1 : null);

  const hasExplicitUnscheduledHeight = rawHeight === null;
  const hasExplicitNextHeightInactive = rawActiveAtNext === false;
  const hasNextHeightAttestation = rootAccountChain
    || hasExplicitUnscheduledHeight
    || hasExplicitNextHeightInactive;

  if (activationHeight === null) {
    if (rawActive === true) {
      throw new Error('orchard_deposit_binding_v1_active cannot be true when activation height is unset');
    }
    if (!rootAccountChain && rawActiveAtNext === true) {
      throw new Error('orchard_deposit_binding_v1_active_at_next_height cannot be true when activation height is unset');
    }
    if (rootAccountChain && rawActiveAtNext === false) {
      throw new Error('orchard_deposit_binding_v1_active_at_next_height cannot be false when orchard_delivery_hash is set');
    }
    if (!hasNextHeightAttestation) {
      return {
        specified: false,
        activationHeight: null,
        blockHeight,
        nextHeight,
        active: null,
        activeAtNextHeight: false,
        deliveryHashAlgorithm: ASSET_ORCHARD_DELIVERY_HASH_ALGORITHM,
        rootAccountChain: false,
      };
    }
    return {
      specified: true,
      activationHeight: null,
      blockHeight,
      nextHeight,
      active: rawActive ?? null,
      activeAtNextHeight: rootAccountChain,
      deliveryHashAlgorithm: ASSET_ORCHARD_DELIVERY_HASH_ALGORITHM,
      rootAccountChain,
    };
  }

  if (blockHeight !== null && rawActive !== undefined && rawActive !== null) {
    if (rawActive !== (blockHeight >= activationHeight)) {
      throw new Error('orchard_deposit_binding_v1_active disagrees with block_height and activation height');
    }
  }
  let activeAtNextHeight;
  if (nextHeight !== null) {
    activeAtNextHeight = rootAccountChain || nextHeight >= activationHeight;
    if (rawActiveAtNext !== undefined && rawActiveAtNext !== null && rawActiveAtNext !== activeAtNextHeight) {
      throw new Error('orchard_deposit_binding_v1_active_at_next_height disagrees with next_height and activation height');
    }
  } else if (typeof rawActiveAtNext === 'boolean') {
    if (rootAccountChain && !rawActiveAtNext) {
      throw new Error('orchard_deposit_binding_v1_active_at_next_height cannot be false when orchard_delivery_hash is set');
    }
    activeAtNextHeight = rawActiveAtNext;
  } else if (rootAccountChain) {
    activeAtNextHeight = true;
  } else {
    throw new Error('orchard_deposit_binding_v1 requires block_height or active_at_next_height once activation height is set');
  }

  if (rawActive === true && !activeAtNextHeight) {
    throw new Error('orchard_deposit_binding_v1_active_at_next_height cannot be false when orchard_deposit_binding_v1_active is true');
  }

  return {
    specified: true,
    activationHeight,
    blockHeight,
    nextHeight,
    active: blockHeight !== null ? blockHeight >= activationHeight : (rawActive ?? null),
    activeAtNextHeight,
    deliveryHashAlgorithm: ASSET_ORCHARD_DELIVERY_HASH_ALGORITHM,
    rootAccountChain,
  };
}

function resolveMergedOrchardDepositBinding({
  preflight = undefined,
  chainStatus = undefined,
  privateReadiness = undefined,
  orchardDepositBindingActivationHeight = undefined,
  blockHeight = undefined,
} = {}) {
  const states = [];
  if (preflight !== undefined && preflight !== null) {
    states.push(orchardDepositBindingStateFromStatus(preflight));
  }
  if (chainStatus !== undefined && chainStatus !== null) {
    states.push(orchardDepositBindingStateFromStatus(chainStatus));
  }
  if (privateReadiness !== undefined && privateReadiness !== null) {
    states.push(orchardDepositBindingStateFromStatus(privateReadiness));
  }
  if (orchardDepositBindingActivationHeight !== undefined) {
    if (orchardDepositBindingActivationHeight !== null) {
      if (
        typeof orchardDepositBindingActivationHeight !== 'number'
        || !Number.isSafeInteger(orchardDepositBindingActivationHeight)
        || orchardDepositBindingActivationHeight <= 0
      ) {
        throw new Error('orchard_deposit_binding_v1_activation_height must be a positive safe integer');
      }
    }
    const resolvedBlock = blockHeight !== undefined && blockHeight !== null
      ? blockHeight
      : states.find((s) => s.blockHeight !== null)?.blockHeight ?? null;
    if (blockHeight !== undefined && blockHeight !== null) {
      if (typeof blockHeight !== 'number' || !Number.isSafeInteger(blockHeight) || blockHeight < 0) {
        throw new Error('orchard_deposit_binding_v1 blockHeight must be a non-negative safe integer');
      }
    }
    states.push(orchardDepositBindingStateFromStatus({
      orchard_deposit_binding_v1_activation_height: orchardDepositBindingActivationHeight,
      ...(resolvedBlock !== null ? { block_height: resolvedBlock } : {}),
    }));
  } else if (blockHeight !== undefined && blockHeight !== null) {
    if (typeof blockHeight !== 'number' || !Number.isSafeInteger(blockHeight) || blockHeight < 0) {
      throw new Error('orchard_deposit_binding_v1 blockHeight must be a non-negative safe integer');
    }
    const existingBlock = states.find((s) => s.blockHeight !== null)?.blockHeight;
    if (existingBlock !== undefined && existingBlock !== blockHeight) {
      throw new Error('Conflicting block_height values supplied for orchard_deposit_binding_v1');
    }
  }

  const specifiedStates = states.filter((s) => s.specified);
  if (specifiedStates.length === 0) {
    return {
      specified: false,
      activationHeight: null,
      blockHeight: states.find((s) => s.blockHeight !== null)?.blockHeight ?? null,
      nextHeight: states.find((s) => s.nextHeight !== null)?.nextHeight ?? null,
      active: null,
      activeAtNextHeight: false,
      deliveryHashAlgorithm: ASSET_ORCHARD_DELIVERY_HASH_ALGORITHM,
      rootAccountChain: false,
    };
  }
  const heights = new Set(specifiedStates.map((s) => s.activationHeight));
  if (heights.size > 1) {
    throw new Error('Conflicting orchard_deposit_binding_v1_activation_height values supplied');
  }
  const activeFlags = new Set(specifiedStates.map((s) => s.activeAtNextHeight));
  if (activeFlags.size > 1) {
    throw new Error('Conflicting orchard_deposit_binding_v1 active_at_next_height values supplied');
  }
  const merged = specifiedStates[0];
  if (blockHeight !== undefined && blockHeight !== null) {
    if (merged.blockHeight !== null && merged.blockHeight !== blockHeight) {
      throw new Error('Conflicting block_height values supplied for orchard_deposit_binding_v1');
    }
    if (merged.activationHeight !== null) {
      const expectedAtBlock = merged.rootAccountChain || blockHeight + 1 >= merged.activationHeight;
      if (merged.activeAtNextHeight !== expectedAtBlock) {
        throw new Error('Stale orchard_deposit_binding_v1 active_at_next_height disagrees with explicit blockHeight');
      }
      return {
        ...merged,
        blockHeight,
        nextHeight: blockHeight + 1,
        active: blockHeight >= merged.activationHeight,
      };
    }
  }
  return merged;
}

function extractAssetBurnOperation(signedBurnTransaction) {
  const unsigned = signedBurnTransaction?.unsigned || {};
  return unsigned.asset_burn
    || unsigned.operation?.asset_burn
    || (unsigned.operation?.operation === 'asset_burn' ? unsigned.operation : null)
    || (unsigned.operation === 'asset_burn' ? unsigned : null)
    || signedBurnTransaction?.asset_burn
    || (signedBurnTransaction?.operation === 'asset_burn' ? signedBurnTransaction : null);
}

export function buildAssetOrchardIngressBurnOperation({
  preflight = null,
  owner = undefined,
  issuer = undefined,
  assetId = undefined,
  amountAtoms = undefined,
  walletNote = null,
  encryptedOutput = null,
  commitmentOpening = null,
  chainStatus = undefined,
  privateReadiness = undefined,
  orchardIngressBindingActivationHeight = undefined,
  orchardDepositBindingActivationHeight = undefined,
  blockHeight = undefined,
} = {}) {
  const preflightOp = isPlainObject(preflight?.operation) ? preflight.operation : null;
  const preflightParams = isPlainObject(preflight?.burn_parameters) ? preflight.burn_parameters : null;
  if (preflight !== null && preflight !== undefined) {
    if (!isPlainObject(preflight) || preflight.ok === false) {
      throw new Error('Shielded ingress preflight must be a successful response');
    }
  }
  const resolvedOwner = owner ?? preflightOp?.owner ?? preflightParams?.owner ?? preflight?.wallet_address;
  const resolvedIssuer = issuer ?? preflightOp?.issuer ?? preflightParams?.issuer;
  const resolvedAssetId = String(assetId ?? preflightOp?.asset_id ?? preflightParams?.asset_id ?? '').trim().toLowerCase();
  const resolvedAmountRaw = amountAtoms ?? preflightOp?.amount ?? preflightParams?.amount ?? preflight?.amount_atoms;
  const resolvedAmount = parsePositiveSafeAtomInteger(resolvedAmountRaw, 'Asset-Orchard ingress burn amount');

  if (typeof resolvedOwner !== 'string' || !resolvedOwner.trim()) {
    throw new Error('Asset-Orchard ingress burn owner is required');
  }
  if (typeof resolvedIssuer !== 'string' || !resolvedIssuer.trim()) {
    throw new Error('Asset-Orchard ingress burn issuer is required');
  }
  if (!HEX_96_LOWER_RE.test(resolvedAssetId)) {
    throw new Error('Asset-Orchard ingress burn asset_id must be 96 lowercase hex characters');
  }
  for (const template of [preflightOp, preflightParams].filter(Boolean)) {
    if (template.operation && template.operation !== 'asset_burn') {
      throw new Error('Preflight burn template operation must be asset_burn');
    }
    if (template.owner && template.owner !== resolvedOwner) {
      throw new Error('Preflight burn template owner does not match requested owner');
    }
    if (template.issuer && template.issuer !== resolvedIssuer) {
      throw new Error('Preflight burn template issuer does not match requested issuer');
    }
    if (template.asset_id && String(template.asset_id).toLowerCase() !== resolvedAssetId) {
      throw new Error('Preflight burn template asset_id does not match requested asset_id');
    }
    if (template.amount !== undefined && parsePositiveSafeAtomInteger(template.amount, 'Preflight burn template amount') !== resolvedAmount) {
      throw new Error('Preflight burn template amount does not match requested amount');
    }
  }

  const explicitIngressHeight = orchardIngressBindingActivationHeightFromStatus(orchardIngressBindingActivationHeight);
  const statusIngressHeight = orchardIngressBindingActivationHeightFromStatus(chainStatus);
  const readinessIngressHeight = orchardIngressBindingActivationHeightFromStatus(privateReadiness);
  const preflightIngressHeight = orchardIngressBindingActivationHeightFromStatus(preflight);
  const resolvedIngressHeights = [
    explicitIngressHeight,
    statusIngressHeight,
    readinessIngressHeight,
    preflightIngressHeight,
  ].filter((h) => h !== null);
  if (resolvedIngressHeights.length > 1 && new Set(resolvedIngressHeights).size > 1) {
    throw new Error('Conflicting orchard_ingress_binding_v1_activation_height values supplied to ingress burn builder');
  }
  const ingressActivationHeight = resolvedIngressHeights.length > 0 ? resolvedIngressHeights[0] : null;

  const depositBinding = resolveMergedOrchardDepositBinding({
    preflight,
    chainStatus,
    privateReadiness,
    orchardDepositBindingActivationHeight,
    blockHeight,
  });
  if (!depositBinding.specified) {
    throw new Error(
      'Asset-Orchard ingress burn builder requires chainStatus, preflight, privateReadiness, or orchardDepositBindingActivationHeight (pass explicit null when unset)',
    );
  }

  const preflightTopDelivery = preflight?.orchard_delivery ?? null;
  const preflightOpDelivery = preflightOp?.orchard_delivery ?? null;
  if (preflightTopDelivery !== null && !HEX_96_LOWER_RE.test(String(preflightTopDelivery))) {
    throw new Error('Preflight orchard_delivery must be 96 lowercase hex characters');
  }
  if (preflightOpDelivery !== null && !HEX_96_LOWER_RE.test(String(preflightOpDelivery))) {
    throw new Error('Preflight operation.orchard_delivery must be 96 lowercase hex characters');
  }
  if (preflightTopDelivery !== null && preflightOpDelivery !== null && preflightTopDelivery !== preflightOpDelivery) {
    throw new Error('Preflight orchard_delivery disagrees with preflight operation.orchard_delivery');
  }
  const preflightDelivery = preflightOpDelivery ?? preflightTopDelivery;

  if (!depositBinding.activeAtNextHeight) {
    if (preflightDelivery !== null) {
      throw new Error('orchard_delivery is refused before orchard_deposit_binding_v1 activates');
    }
    return {
      operation: 'asset_burn',
      owner: resolvedOwner,
      issuer: resolvedIssuer,
      asset_id: resolvedAssetId,
      amount: resolvedAmount,
    };
  }

  // Always compute orchard_delivery locally from the wallet's intended note
  // before signing; never blindly sign an unverified preflight digest.
  if (!walletNote || typeof walletNote !== 'object' || typeof encryptedOutput !== 'string' || !encryptedOutput.length) {
    throw new Error('Asset-Orchard ingress burn requires walletNote and encryptedOutput to compute orchard_delivery before signing');
  }
  const outputCommitment = String(walletNote.output_commitment || '');
  let projectedOpening = null;
  if (ingressActivationHeight !== null) {
    const openingSource = commitmentOpening || walletNote.commitment_opening || walletNote.note;
    if (!openingSource || typeof openingSource !== 'object' || Array.isArray(openingSource)) {
      throw new Error('Asset-Orchard ingress commitment opening is required once orchard_ingress_binding_v1_activation_height is set');
    }
    projectedOpening = projectAssetOrchardCommitmentOpening(openingSource);
  }
  const expectedDelivery = computeAssetOrchardDeliveryDigest({
    poolId: ASSET_ORCHARD_POOL_ID,
    assetId: resolvedAssetId,
    amountAtoms: resolvedAmount,
    outputCommitment,
    encryptedOutput,
    commitmentOpening: projectedOpening,
  });
  if (preflightDelivery !== null && preflightDelivery !== expectedDelivery) {
    throw new Error('Preflight orchard_delivery does not match the locally computed delivery digest');
  }

  return {
    operation: 'asset_burn',
    orchard_delivery: expectedDelivery,
    owner: resolvedOwner,
    issuer: resolvedIssuer,
    asset_id: resolvedAssetId,
    amount: resolvedAmount,
  };
}

export function buildAssetOrchardIngressPayload({
  signedBurnTransaction,
  assetId,
  amountAtoms,
  walletNote,
  encryptedOutput,
  commitmentOpening = null,
  preflight = undefined,
  chainStatus = undefined,
  privateReadiness = undefined,
  orchardIngressBindingActivationHeight = undefined,
  orchardDepositBindingActivationHeight = undefined,
  blockHeight = undefined,
  seenNoteSeeds = null,
  noteSeedHex = null,
  existingNotes = null,
}) {
  if (
    preflight === undefined
    && chainStatus === undefined
    && privateReadiness === undefined
    && orchardIngressBindingActivationHeight === undefined
  ) {
    throw new Error(
      'Asset-Orchard ingress builder requires chainStatus, privateReadiness, or orchardIngressBindingActivationHeight (or preflight; pass explicit null when unset)',
    );
  }
  if (!signedBurnTransaction || typeof signedBurnTransaction !== 'object') {
    throw new Error('Signed burn transaction is required for Asset-Orchard ingress');
  }
  const outputCommitment = String(walletNote?.output_commitment || '');
  if (!/^[0-9a-f]{64}$/.test(outputCommitment)) {
    throw new Error('Asset-Orchard wallet note output commitment is invalid');
  }
  const amount = parsePositiveSafeAtomInteger(amountAtoms, 'Asset-Orchard ingress amount');
  if (typeof encryptedOutput !== 'string' || encryptedOutput.length === 0) {
    throw new Error('Asset-Orchard ingress encrypted output is required from the local prover');
  }
  if (
    encryptedOutput.length % 2 !== 0
    || !/^[0-9a-f]+$/.test(encryptedOutput)
    || !/^5046414f454e433[12]/.test(encryptedOutput)
  ) {
    throw new Error('Asset-Orchard ingress encrypted output must be lowercase PFAOENC1 or PFAOENC2 ciphertext hex');
  }
  const normalizedSeed = typeof noteSeedHex === 'string' && noteSeedHex.trim().length > 0
    ? noteSeedHex.trim().toLowerCase()
    : null;
  const candidateRecipientKey = assetOrchardIngressRecipientKey(
    commitmentOpening || walletNote?.commitment_opening || walletNote?.note,
  );
  const seenContains = (value) => {
    if (!value || !seenNoteSeeds) return false;
    if (seenNoteSeeds instanceof Set) return seenNoteSeeds.has(value);
    if (Array.isArray(seenNoteSeeds)) return seenNoteSeeds.includes(value);
    return false;
  };
  const existingNoteReuse = Boolean(
    candidateRecipientKey
    && Array.isArray(existingNotes)
    && existingNotes.some((existing) => assetOrchardIngressRecipientKey(existing) === candidateRecipientKey),
  );
  if (seenContains(normalizedSeed) || seenContains(candidateRecipientKey) || existingNoteReuse) {
    const err = new Error(
      'Asset-Orchard ingress note seed must be fresh for every deposit; reusing a seed publishes identical (g_d, pk_d) values and links deposits',
    );
    err.code = 'asset_orchard_ingress_reused_note_seed';
    throw err;
  }

  const explicitHeight = orchardIngressBindingActivationHeightFromStatus(orchardIngressBindingActivationHeight);
  const statusHeight = orchardIngressBindingActivationHeightFromStatus(chainStatus);
  const readinessHeight = orchardIngressBindingActivationHeightFromStatus(privateReadiness);
  const preflightHeight = orchardIngressBindingActivationHeightFromStatus(preflight);
  const resolvedHeights = [explicitHeight, statusHeight, readinessHeight, preflightHeight].filter((h) => h !== null);
  if (resolvedHeights.length > 1 && new Set(resolvedHeights).size > 1) {
    throw new Error('Conflicting orchard_ingress_binding_v1_activation_height values supplied to ingress builder');
  }
  const activationHeight = resolvedHeights.length > 0 ? resolvedHeights[0] : null;

  const depositBinding = resolveMergedOrchardDepositBinding({
    preflight,
    chainStatus,
    privateReadiness,
    orchardDepositBindingActivationHeight,
    blockHeight,
  });

  let parsedOpening = null;
  if (activationHeight !== null) {
    const openingSource = commitmentOpening || walletNote?.commitment_opening || walletNote?.note;
    if (!openingSource || typeof openingSource !== 'object' || Array.isArray(openingSource)) {
      throw new Error('Asset-Orchard ingress commitment opening is required once orchard_ingress_binding_v1_activation_height is set');
    }
    parsedOpening = projectAssetOrchardCommitmentOpening(openingSource);
  }

  const normalizedAssetId = String(assetId || '').toLowerCase();
  const expectedDelivery = computeAssetOrchardDeliveryDigest({
    poolId: ASSET_ORCHARD_POOL_ID,
    assetId: normalizedAssetId,
    amountAtoms: amount,
    outputCommitment,
    encryptedOutput,
    commitmentOpening: parsedOpening,
  });
  const burnOperation = extractAssetBurnOperation(signedBurnTransaction);
  const burnDelivery = burnOperation?.orchard_delivery;
  if (burnDelivery !== undefined) {
    if (typeof burnDelivery !== 'string' || !HEX_96_LOWER_RE.test(burnDelivery)) {
      throw new Error('Signed ingress burn orchard_delivery must be 96 lowercase hex characters');
    }
    if (burnDelivery !== expectedDelivery) {
      throw new Error('Signed ingress burn orchard_delivery does not match the ingress payload delivery digest');
    }
  }
  if (preflight?.orchard_delivery !== undefined && preflight?.orchard_delivery !== null) {
    if (preflight.orchard_delivery !== expectedDelivery) {
      throw new Error('Preflight orchard_delivery does not match the ingress payload delivery digest');
    }
  }
  if (depositBinding.activeAtNextHeight && burnDelivery === undefined) {
    throw new Error('Asset-Orchard ingress burn must sign orchard_delivery once orchard_deposit_binding_v1 is active');
  }
  if (depositBinding.specified && !depositBinding.activeAtNextHeight && burnDelivery !== undefined) {
    throw new Error('Asset-Orchard ingress burn must not sign orchard_delivery before orchard_deposit_binding_v1 activates');
  }

  const payload = {
    burn_transaction: signedBurnTransaction,
    pool_id: ASSET_ORCHARD_POOL_ID,
    asset_id: normalizedAssetId,
    amount,
    output_commitment: outputCommitment,
    encrypted_output: encryptedOutput,
  };
  const recordSeen = (value) => {
    if (!value || !seenNoteSeeds) return;
    if (seenNoteSeeds instanceof Set) {
      seenNoteSeeds.add(value);
    } else if (Array.isArray(seenNoteSeeds) && !seenNoteSeeds.includes(value)) {
      seenNoteSeeds.push(value);
    }
  };
  if (activationHeight === null) {
    recordSeen(normalizedSeed);
    recordSeen(candidateRecipientKey);
    return payload;
  }

  const parsedRecipientKey = `${parsedOpening.g_d}:${parsedOpening.pk_d}`;
  recordSeen(normalizedSeed);
  recordSeen(parsedRecipientKey);
  payload.commitment_opening = parsedOpening;
  return payload;
}

function assertLocalProverUrl(baseUrl) {
  let parsed;
  try {
    parsed = new URL(baseUrl);
  } catch (_) {
    throw new Error('Local prover URL is invalid');
  }
  const host = parsed.hostname.toLowerCase();
  const local = host === 'localhost' || host === '127.0.0.1' || host === '::1' || host === '[::1]';
  if (!local) throw new Error('Asset-Orchard prover must be local-only');
  if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
    throw new Error('Asset-Orchard prover URL must be HTTP(S)');
  }
}

export function normalizeShieldedNavswapCapability(rawCapability = {}, chainStatus = rawCapability?.chain_status) {
  const capability = isPlainObject(rawCapability) ? rawCapability : {};
  const registry = normalizeShieldedAssetRegistry(capability);
  const supportedPairs = normalizeShieldedSupportedPairs(capability, registry);
  const canIngress = boolField(capability, ['can_ingress', 'canIngress'], false);
  const quote = normalizeShieldedNavswapQuote(capability.quote || {});
  const adapterCanQuote = capability.can_quote === true && supportedPairs.some(pair => pair.ok);
  const proverReadiness = normalizeLocalProverReadiness(
    capability.local_prover || capability.localProver || capability.prover_readiness || {},
    chainStatus,
  );
  const disabledReasons = [];
  if (capability.enabled !== true) {
    disabledReasons.push(stringField(capability, ['disabled_reason', 'reason'], 'adapter has not enabled shielded NAVSwap'));
  }
  if (!adapterCanQuote && canIngress !== true) {
    disabledReasons.push('adapter cannot quote shielded NAVSwap');
  }
  const adapterCanRun = capability.can_run === true;
  const egress = isPlainObject(capability.egress) ? capability.egress : null;
  const canEgress = capability.can_egress === true || egress?.enabled === true;
  if (boolField(capability, ['requires_local_prover', 'requiresLocalProver'], true) !== true) {
    disabledReasons.push('adapter did not declare the local prover boundary');
  }
  if (boolField(capability, ['requires_note_scan', 'requiresNoteScan'], true) !== true) {
    disabledReasons.push('adapter did not declare local note scanning');
  }

  return {
    route: SHIELDED_NAVSWAP_ROUTE,
    enabled: capability.enabled === true,
    can_quote: adapterCanQuote,
    can_run: adapterCanRun,
    adapter_can_quote: capability.can_quote === true,
    adapter_can_run: adapterCanRun,
    can_ingress: canIngress,
    can_egress: canEgress,
    bridge_out_requires_public_exit_receipt: boolField(capability, ['bridge_out_requires_public_exit_receipt', 'bridgeOutRequiresPublicExitReceipt'], true),
    status: adapterCanQuote
      ? stringField(capability, ['status'], 'step6_quote_ready')
      : canIngress
      ? stringField(capability, ['status'], 'step5_ingress_ready')
      : 'preflight_only',
    custody_boundary: stringField(capability, ['custody_boundary', 'custodyBoundary'], 'wallet_local_note_keys_only'),
    requires_local_prover: boolField(capability, ['requires_local_prover', 'requiresLocalProver'], true),
    requires_note_scan: boolField(capability, ['requires_note_scan', 'requiresNoteScan'], true),
    supported_pairs: supportedPairs,
    liquidity_mode: stringField(capability, ['liquidity_mode', 'liquidityMode'], quote.liquidity.mode || 'adapter_reported'),
    privacy_label: stringField(capability, ['privacy_label', 'privacyLabel'], 'Private, wallet-local custody'),
    disabled_reason: disabledReasons[0] || (adapterCanRun ? '' : 'private submit/run remain disabled until the Step 7 review gate'),
    reason: disabledReasons[0] || stringField(
      capability,
      ['reason'],
      adapterCanRun ? 'Private submit is available for the controlled Step 7 route.' : 'Private quote preview is available; private submit/run remain disabled.',
    ),
    asset_registry: registry,
    local_prover: proverReadiness,
    ingress: capability.ingress || null,
    swap: capability.swap || null,
    egress,
    quote,
    p9_status: capability.p9_status || SHIELDED_NAVSWAP_P9_STATUS,
    privacy: {
      label: stringField(capability.privacy || {}, ['label'], 'Private'),
      disclosure_label: stringField(
        capability.privacy || {},
        ['disclosure_label', 'disclosureLabel'],
        'Wallet address and route preflight only; note openings and spend authority stay local.',
      ),
    },
  };
}

export function normalizeShieldedCapabilitiesEnvelope(envelope = {}) {
  const caps = isPlainObject(envelope) ? { ...envelope } : {};
  const routes = isPlainObject(caps.routes) ? { ...caps.routes } : {};
  routes[SHIELDED_NAVSWAP_ROUTE] = normalizeShieldedNavswapCapability(routes[SHIELDED_NAVSWAP_ROUTE] || {}, envelope?.chain_status);
  return {
    ...caps,
    routes,
  };
}

export function reconcileShieldedNotes(notes = [], statuses = []) {
  const statusMap = new Map();
  for (const status of statuses || []) {
    const key = status?.note_id || status?.note_ref || status?.id || status?.commitment;
    if (key) statusMap.set(String(key), status);
  }
  return (notes || []).map(note => {
    const key = note?.note_id || note?.note_ref || note?.id || note?.commitment;
    const status = key ? statusMap.get(String(key)) : null;
    if (!status) return { ...note };
    if (status.nullified === true || status.spent === true || status.state === 'spent') {
      return { ...note, state: 'spent', nullifier: status.nullifier || note.nullifier || null };
    }
    if (status.egressed === true || status.state === 'egressed') return { ...note, state: 'egressed' };
    if (status.confirmed === true && note.state === 'pending') return { ...note, state: 'spendable' };
    return { ...note, state: status.state || note.state || 'unknown' };
  });
}

export function spendableShieldedNotes(notes = []) {
  return (notes || []).filter(note => note?.state === 'spendable' && note?.nullified !== true);
}

function getCrypto(cryptoImpl = globalThis.crypto) {
  if (!cryptoImpl?.subtle || typeof cryptoImpl.getRandomValues !== 'function') {
    throw new Error('WebCrypto is required for the shielded note vault');
  }
  return cryptoImpl;
}

function bytesToBase64(bytes) {
  if (typeof Buffer !== 'undefined') return Buffer.from(bytes).toString('base64');
  let binary = '';
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary);
}

function base64ToBytes(value) {
  if (typeof Buffer !== 'undefined') return new Uint8Array(Buffer.from(value, 'base64'));
  const binary = atob(value);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

export async function deriveShieldedNoteVaultKey(passphrase, { salt = null, cryptoImpl = globalThis.crypto } = {}) {
  if (!String(passphrase || '')) throw new Error('Shielded note vault passphrase is required');
  const cryptoApi = getCrypto(cryptoImpl);
  const saltBytes = salt ? base64ToBytes(salt) : cryptoApi.getRandomValues(new Uint8Array(16));
  const material = await cryptoApi.subtle.importKey(
    'raw',
    new TextEncoder().encode(String(passphrase)),
    'PBKDF2',
    false,
    ['deriveKey'],
  );
  const key = await cryptoApi.subtle.deriveKey(
    { name: 'PBKDF2', salt: saltBytes, iterations: 150000, hash: 'SHA-256' },
    material,
    { name: 'AES-GCM', length: 256 },
    false,
    ['encrypt', 'decrypt'],
  );
  return { key, salt: bytesToBase64(saltBytes) };
}

export async function sealShieldedNoteVault(snapshot, { key, salt, cryptoImpl = globalThis.crypto } = {}) {
  const cryptoApi = getCrypto(cryptoImpl);
  if (!key) throw new Error('Shielded note vault key is required');
  const iv = cryptoApi.getRandomValues(new Uint8Array(12));
  const plaintext = new TextEncoder().encode(JSON.stringify({
    schema: 'postfiat-shielded-note-vault-plaintext-v1',
    saved_at_ms: Date.now(),
    ...snapshot,
  }));
  const ciphertext = new Uint8Array(await cryptoApi.subtle.encrypt({ name: 'AES-GCM', iv }, key, plaintext));
  return {
    schema: 'postfiat-shielded-note-vault-v1',
    cipher: 'AES-256-GCM',
    kdf: 'PBKDF2-SHA256',
    salt,
    iv: bytesToBase64(iv),
    ciphertext: bytesToBase64(ciphertext),
  };
}

export async function openShieldedNoteVault(envelope, { key, cryptoImpl = globalThis.crypto } = {}) {
  const cryptoApi = getCrypto(cryptoImpl);
  if (!key) throw new Error('Shielded note vault key is required');
  if (envelope?.schema !== 'postfiat-shielded-note-vault-v1') {
    throw new Error('Unsupported shielded note vault schema');
  }
  const plaintext = await cryptoApi.subtle.decrypt(
    { name: 'AES-GCM', iv: base64ToBytes(envelope.iv) },
    key,
    base64ToBytes(envelope.ciphertext),
  );
  return JSON.parse(new TextDecoder().decode(plaintext));
}

export class ShieldedNoteVault {
  constructor({ storage, namespace = 'postfiat:shielded-note-vault', key, cryptoImpl = globalThis.crypto }) {
    if (!storage || typeof storage.getItem !== 'function' || typeof storage.setItem !== 'function') {
      throw new Error('Shielded note vault storage must implement getItem/setItem');
    }
    this.storage = storage;
    this.namespace = namespace;
    this.key = key;
    this.cryptoImpl = cryptoImpl;
  }

  async load() {
    const encoded = this.storage.getItem(this.namespace);
    if (!encoded) return { schema: 'postfiat-shielded-note-vault-plaintext-v1', notes: [], keys: {}, p9_status: SHIELDED_NAVSWAP_P9_STATUS };
    return openShieldedNoteVault(JSON.parse(encoded), { key: this.key, cryptoImpl: this.cryptoImpl });
  }

  async save(snapshot) {
    const notes = Array.isArray(snapshot?.notes) ? snapshot.notes : [];
    for (const note of notes) {
      if (!SHIELDED_NAVSWAP_NOTE_STATES.includes(note?.state || 'unknown')) {
        throw new Error(`Unsupported shielded note state: ${note?.state}`);
      }
    }
    const envelope = await sealShieldedNoteVault({
      notes,
      keys: snapshot?.keys || {},
      p9_status: snapshot?.p9_status || SHIELDED_NAVSWAP_P9_STATUS,
    }, { key: this.key, salt: snapshot?.salt || null, cryptoImpl: this.cryptoImpl });
    this.storage.setItem(this.namespace, JSON.stringify(envelope));
    return envelope;
  }
}

function findCleartextActionKeys(value, path = '$', seen = new WeakSet()) {
  const hits = [];
  if (!value || typeof value !== 'object') return hits;
  if (seen.has(value)) return hits;
  seen.add(value);
  if (Array.isArray(value)) {
    value.forEach((item, index) => hits.push(...findCleartextActionKeys(item, `${path}[${index}]`, seen)));
    return hits;
  }
  for (const [key, child] of Object.entries(value)) {
    const normalized = normalizeKey(key);
    const publicSpendAuthSignatures = normalized === 'spend_authorization_signatures';
    if (
      CLEAR_ASSET_ORCHARD_ACTION_KEYS.has(normalized)
      || (!publicSpendAuthSignatures && forbiddenPrivateKey(key))
    ) {
      hits.push({ path: `${path}.${key}`, key });
    }
    hits.push(...findCleartextActionKeys(child, `${path}.${key}`, seen));
  }
  return hits;
}

export function verifyAssetOrchardSwapActionJson(actionJson, expected = {}) {
  const action = typeof actionJson === 'string' ? JSON.parse(actionJson) : actionJson;
  if (!isPlainObject(action)) throw new Error('Asset-Orchard swap action must be an object');
  const schema = action.schema || action.action_schema;
  if (schema !== ASSET_ORCHARD_SWAP_ACTION_SCHEMA) {
    throw new Error('Asset-Orchard swap action schema mismatch');
  }
  if (expected.chain_id && action.chain_id !== expected.chain_id) throw new Error('Asset-Orchard swap action chain_id mismatch');
  if (expected.genesis_hash && action.genesis_hash !== expected.genesis_hash) throw new Error('Asset-Orchard swap action genesis_hash mismatch');
  const poolId = action.pool_id || action.poolId;
  if (poolId !== (expected.pool_id || ASSET_ORCHARD_POOL_ID)) throw new Error('Asset-Orchard swap action pool_id mismatch');
  if (expected.anchor && action.anchor !== expected.anchor) throw new Error('Asset-Orchard swap action anchor mismatch');
  const expectedCircuitId = expected.circuit_id || (
    hasSoundCircuitsCutoverContext(expected)
      ? resolveAssetOrchardSoundCircuitsState(expected).swap_circuit_id
      : null
  );
  if (expectedCircuitId && action.circuit_id !== expectedCircuitId) {
    throw new Error(`Asset-Orchard swap action circuit_id mismatch: expected ${expectedCircuitId}, got ${action.circuit_id}`);
  }

  const cleartextHits = findCleartextActionKeys(action);
  if (cleartextHits.length) {
    throw new Error(`Asset-Orchard swap action contains forbidden cleartext at ${cleartextHits[0].path}`);
  }

  const nullifiers = action.nullifiers || action.input_nullifiers || [];
  const outputCommitments = action.output_commitments || [];
  const accountingInputs = action.accounting_inputs || [];
  const accountingOutputs = action.accounting_outputs || [];
  if (expected.nullifier_count !== undefined && nullifiers.length !== expected.nullifier_count) {
    throw new Error('Asset-Orchard swap action nullifier count mismatch');
  }
  if (expected.output_count !== undefined && outputCommitments.length !== expected.output_count) {
    throw new Error('Asset-Orchard swap action output count mismatch');
  }
  if (expected.accounting_input_count !== undefined && accountingInputs.length !== expected.accounting_input_count) {
    throw new Error('Asset-Orchard swap action accounting input count mismatch');
  }
  if (expected.accounting_output_count !== undefined && accountingOutputs.length !== expected.accounting_output_count) {
    throw new Error('Asset-Orchard swap action accounting output count mismatch');
  }
  return {
    ok: true,
    schema,
    pool_id: poolId,
    circuit_id: action.circuit_id || null,
    anchor: action.anchor || null,
    nullifier_count: nullifiers.length,
    output_count: outputCommitments.length,
    accounting_input_count: accountingInputs.length,
    accounting_output_count: accountingOutputs.length,
  };
}

const PRIVATE_EGRESS_ALLOWED_SPEND_KEYS = new Set(['spend_authorization_signature']);
const PRIVATE_EGRESS_FORBIDDEN_CLEAR_KEYS = new Set([
  'input_note',
  'input_notes',
  'note',
  'note_file',
  'note_files',
  'note_opening',
  'note_openings',
  'opening',
  'rho',
  'rseed',
  'rcm',
  'seed',
  'seed_hex',
  'spend_key',
  'spending_key',
  'wallet_note',
]);

function findPrivateEgressForbiddenCleartext(value, path = '$', seen = new WeakSet()) {
  const hits = [];
  if (!value || typeof value !== 'object') return hits;
  if (seen.has(value)) return hits;
  seen.add(value);
  if (Array.isArray(value)) {
    value.forEach((item, index) => hits.push(...findPrivateEgressForbiddenCleartext(item, `${path}[${index}]`, seen)));
    return hits;
  }
  for (const [key, child] of Object.entries(value)) {
    const normalized = normalizeKey(key);
    const childPath = `${path}.${key}`;
    if (
      PRIVATE_EGRESS_FORBIDDEN_CLEAR_KEYS.has(normalized)
      || (forbiddenPrivateKey(key) && !PRIVATE_EGRESS_ALLOWED_SPEND_KEYS.has(normalized))
    ) {
      hits.push({ path: childPath, key });
    }
    hits.push(...findPrivateEgressForbiddenCleartext(child, childPath, seen));
  }
  return hits;
}

export function verifyAssetOrchardPrivateEgressJson(egressJson, expected = {}) {
  const file = typeof egressJson === 'string' ? JSON.parse(egressJson) : egressJson;
  if (!isPlainObject(file)) throw new Error('Asset-Orchard private egress file must be an object');
  if (file.schema !== ASSET_ORCHARD_PRIVATE_EGRESS_FILE_SCHEMA) {
    throw new Error('Asset-Orchard private egress file schema mismatch');
  }
  const payload = file.payload;
  if (!isPlainObject(payload)) throw new Error('Asset-Orchard private egress payload is required');
  if (payload.schema !== ASSET_ORCHARD_PRIVATE_EGRESS_ACTION_SCHEMA) {
    throw new Error('Asset-Orchard private egress action schema mismatch');
  }
  if (payload.pool_id !== (expected.pool_id || ASSET_ORCHARD_POOL_ID)) {
    throw new Error('Asset-Orchard private egress pool_id mismatch');
  }
  if (expected.to && payload.to !== expected.to) throw new Error('Asset-Orchard private egress destination mismatch');
  if (expected.asset_id && payload.asset_id !== String(expected.asset_id).toLowerCase()) {
    throw new Error('Asset-Orchard private egress asset_id mismatch');
  }
  if (expected.amount_atoms !== undefined && String(payload.amount) !== String(expected.amount_atoms)) {
    throw new Error('Asset-Orchard private egress amount mismatch');
  }
  if (expected.policy_id && payload.policy_id !== expected.policy_id) {
    throw new Error('Asset-Orchard private egress policy_id mismatch');
  }
  if (expected.disclosure_hash && payload.disclosure_hash !== expected.disclosure_hash) {
    throw new Error('Asset-Orchard private egress disclosure_hash mismatch');
  }
  const expectedCircuitId = expected.circuit_id || (
    hasSoundCircuitsCutoverContext(expected)
      ? resolveAssetOrchardSoundCircuitsState(expected).private_egress_circuit_id
      : null
  );
  if (expectedCircuitId && payload.circuit_id !== expectedCircuitId) {
    throw new Error(`Asset-Orchard private egress circuit_id mismatch: expected ${expectedCircuitId}, got ${payload.circuit_id}`);
  }
  if (Number(payload.fee || 0) !== 0) throw new Error('Asset-Orchard private egress fee must be zero');
  for (const field of ['anchor', 'nullifier']) {
    if (!/^[0-9a-f]{64}$/.test(String(payload[field] || ''))) {
      throw new Error(`Asset-Orchard private egress ${field} is invalid`);
    }
  }
  if (!/^[0-9a-f]{128}$/.test(String(payload.exit_binding_hash || ''))) {
    throw new Error('Asset-Orchard private egress exit_binding_hash is invalid');
  }
  const proof = String(payload.proof || '');
  if (!/^[0-9a-f]+$/.test(proof) || proof.length % 2 !== 0) {
    throw new Error('Asset-Orchard private egress proof is invalid');
  }
  const cleartextHits = findPrivateEgressForbiddenCleartext(file);
  if (cleartextHits.length) {
    throw new Error(`Asset-Orchard private egress contains forbidden private material at ${cleartextHits[0].path}`);
  }
  return {
    schema: file.schema,
    action_schema: payload.schema,
    pool_id: payload.pool_id,
    circuit_id: payload.circuit_id || null,
    to: payload.to,
    asset_id: payload.asset_id,
    amount_atoms: String(payload.amount),
    fee: String(payload.fee || 0),
    policy_id: payload.policy_id,
    disclosure_hash: payload.disclosure_hash,
    anchor: payload.anchor,
    nullifier: payload.nullifier,
    exit_binding_hash: payload.exit_binding_hash,
    proof_bytes: Math.floor(proof.length / 2),
  };
}
