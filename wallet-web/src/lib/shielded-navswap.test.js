import assert from 'node:assert/strict';
import { webcrypto } from 'node:crypto';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import * as wasm from '../wasm/postfiat_wallet_wasm.js';
import { TxBuilder } from './tx-builder.js';
import { snapshotQuote } from './quote-review.js';
import { SwapServer } from './swap-server.js';
import { CHAIN_ID, GENESIS_HASH, PROTOCOL_VERSION } from './utils.js';

import {
  assertNoShieldedPrivateMaterial,
  assetOrchardIngressRecipientKey,
  buildAssetOrchardIngressBurnOperation,
  buildAssetOrchardIngressPayload,
  computeAssetOrchardDeliveryDigest,
  orchardDepositBindingStateFromStatus,
  orchardIngressBindingActivationHeightFromStatus,
  ASSET_ORCHARD_DELIVERY_DOMAIN,
  ASSET_ORCHARD_DELIVERY_HASH_ALGORITHM,
  deriveShieldedNoteVaultKey,
  LocalAssetOrchardProverClient,
  normalizeLocalProverReadiness,
  normalizeShieldedCapabilitiesEnvelope,
  normalizeShieldedNavswapCapability,
  normalizeShieldedNavswapQuote,
  openShieldedNoteVault,
  reconcileShieldedNotes,
  resolveAssetOrchardSoundCircuitsState,
  sealShieldedNoteVault,
  shieldedPrivateEgressDisclosureFields,
  shieldedPrivateEgressDisclosureHash,
  spendableShieldedNotes,
  verifyAssetOrchardPrivateEgressJson,
  verifyAssetOrchardSwapActionJson,
  ASSET_ORCHARD_PRIVATE_EGRESS_ACTION_SCHEMA,
  ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_PRE_CUTOVER,
  ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_SOUND_V1,
  ASSET_ORCHARD_PRIVATE_EGRESS_FILE_SCHEMA,
  ASSET_ORCHARD_POOL_ID,
  ASSET_ORCHARD_SWAP_ACTION_SCHEMA,
  ASSET_ORCHARD_SWAP_CIRCUIT_ID_PRE_CUTOVER,
  ASSET_ORCHARD_SWAP_CIRCUIT_ID_SOUND_V1,
  SHIELDED_NAVSWAP_EGRESS_POLICY_ID,
  SHIELDED_NAVSWAP_ROUTE,
} from './shielded-navswap.js';

test('shielded request guard rejects private wallet material', () => {
  const forbiddenBodies = [
    { seed: 'seed words' },
    { backupJson: { wallet: 'secret' } },
    { private_key: '0xabc' },
    { nested: { note_openings: ['opening'] } },
    { files: [{ note_file: '/tmp/note.json' }] },
    { spendKey: 'spend-secret' },
    { diversifier: '01'.repeat(11) },
    { g_d: '02'.repeat(32) },
    { pk_d: '03'.repeat(32) },
    { rho: '04'.repeat(32) },
    { psi: '05'.repeat(32) },
    { rcm: '06'.repeat(32) },
    { nk: '07'.repeat(32) },
    { rivk: '08'.repeat(32) },
    { rseed: '09'.repeat(32) },
    { spend_auth_signing_key: '0a'.repeat(32) },
    { full_viewing_key_hex: '0b'.repeat(32) },
  ];
  for (const body of forbiddenBodies) {
    assert.throws(
      () => assertNoShieldedPrivateMaterial(body),
      /forbidden private wallet material/,
    );
  }
  const oversizedSerializedAction = JSON.stringify({
    padding: 'x'.repeat(1_048_576),
    private_witness: { diversifier: '0c'.repeat(11) },
  });
  assert.throws(
    () => assertNoShieldedPrivateMaterial({ swap_action_json: oversizedSerializedAction }),
    /forbidden private wallet material/,
    'JSON-looking strings above the inspection limit must fail closed',
  );
  assert.doesNotThrow(() => assertNoShieldedPrivateMaterial({
    route: SHIELDED_NAVSWAP_ROUTE,
    wallet_address: 'pfwallet',
    asset_registry: [{ symbol: 'a652' }],
  }));
});

test('shielded capability normalization stays blocked without quote config', () => {
  const cap = normalizeShieldedNavswapCapability({
    enabled: true,
    can_quote: true,
    can_run: false,
    custody_boundary: 'wallet_local_note_keys_only',
    requires_local_prover: true,
    requires_note_scan: true,
    liquidity_mode: 'dark_pool',
    privacy_label: 'Private note-settled route',
    asset_registry: [
      {
        symbol: 'a651',
        asset_id: 'aa'.repeat(48),
        precision: 6,
        issuer: 'pfissuer',
        nav_source: 'finalized_nav_state',
        policy_hash: '11'.repeat(48),
        supported: true,
      },
      {
        symbol: 'a652',
        asset_id: 'bb'.repeat(48),
        precision: 6,
        issuer: 'pfissuer',
        nav_source: 'finalized_nav_state',
        policy_hash: '22'.repeat(48),
      },
    ],
    supported_pairs: [
      { from: 'pfusdc', to: 'a652', enabled: true },
      { from: 'a651', to: 'a652', enabled: true },
    ],
    local_prover: {
      local_only: true,
      ready: true,
      pool_id: ASSET_ORCHARD_POOL_ID,
      circuit_id: 'asset-orchard-swap-v1',
      k: 15,
      params_hash: '33'.repeat(48),
      vk_hash: '44'.repeat(48),
    },
  });
  assert.equal(cap.enabled, true);
  assert.equal(cap.can_quote, false);
  assert.equal(cap.can_run, false);
  assert.equal(cap.can_ingress, false);
  assert.equal(cap.adapter_can_run, false);
  assert.equal(cap.status, 'preflight_only');
  assert.equal(cap.asset_registry.find(asset => asset.symbol === 'a652').ok, true);
  assert.equal(cap.asset_registry.find(asset => asset.symbol === 'a652').supported, false);
  assert.equal(cap.supported_pairs[0].ok, false);
  assert.match(cap.supported_pairs[0].errors.join(' '), /pfusdc|display-only|registry/);
  assert.equal(cap.supported_pairs[1].ok, false);
  assert.match(cap.disabled_reason, /adapter cannot quote/);
});

test('shielded capability normalization allows Step 7 private swap submit', () => {
  const cap = normalizeShieldedNavswapCapability({
    enabled: true,
    can_quote: true,
    can_run: true,
    custody_boundary: 'wallet_local_private_swap_submit_boundary',
    requires_local_prover: true,
    requires_note_scan: true,
    liquidity_mode: 'pool_managed_note',
    asset_registry: [
      {
        symbol: 'a651',
        asset_id: 'aa'.repeat(48),
        precision: 6,
        issuer: 'pfissuer',
        nav_source: 'finalized_nav_state',
        policy_hash: '11'.repeat(32),
        supported: true,
      },
      {
        symbol: 'a652',
        asset_id: 'bb'.repeat(48),
        precision: 6,
        issuer: 'pfissuer',
        nav_source: 'finalized_nav_state',
        policy_hash: '11'.repeat(32),
        supported: true,
      },
    ],
    supported_pairs: [
      { from_asset: 'a651', to_asset: 'a652', enabled: true, liquidity_mode: 'pool_managed_note' },
    ],
    quote: { enabled: true, liquidity_mode: 'pool_managed_note', policy_hash: '11'.repeat(32) },
    swap: {
      enabled: true,
      endpoint: '/api/shielded-nav-swap/swap',
      quote_binding_enforcement: 'proxy_checked_quote_freshness_and_liquidity_commitment_not_circuit_external_binding',
    },
  });
  assert.equal(cap.can_quote, true);
  assert.equal(cap.can_run, true);
  assert.equal(cap.status, 'step6_quote_ready');
  assert.equal(cap.disabled_reason, '');
  assert.equal(cap.swap.endpoint, '/api/shielded-nav-swap/swap');
});

test('shielded capability normalization exposes explicit Step 9 public exit', () => {
  const cap = normalizeShieldedNavswapCapability({
    enabled: true,
    can_quote: true,
    can_run: true,
    can_egress: true,
    bridge_out_requires_public_exit_receipt: true,
    custody_boundary: 'wallet_local_private_egress_proof_proxy_certified_public_exit',
    requires_local_prover: true,
    requires_note_scan: true,
    liquidity_mode: 'pool_managed_note',
    asset_registry: [
      {
        symbol: 'a651',
        asset_id: 'aa'.repeat(48),
        precision: 6,
        issuer: 'pfissuer',
        nav_source: 'finalized_nav_state',
        policy_hash: '11'.repeat(32),
        supported: true,
      },
      {
        symbol: 'a652',
        asset_id: 'bb'.repeat(48),
        precision: 6,
        issuer: 'pfissuer',
        nav_source: 'finalized_nav_state',
        policy_hash: '11'.repeat(32),
        supported: true,
      },
    ],
    supported_pairs: [
      { from_asset: 'a651', to_asset: 'a652', enabled: true, liquidity_mode: 'pool_managed_note' },
    ],
    egress: {
      enabled: true,
      endpoint: '/api/shielded-nav-swap/egress',
      policy_id: SHIELDED_NAVSWAP_EGRESS_POLICY_ID,
      bridge_out_requires_public_exit_receipt: true,
    },
  });
  assert.equal(cap.can_egress, true);
  assert.equal(cap.bridge_out_requires_public_exit_receipt, true);
  assert.equal(cap.egress.endpoint, '/api/shielded-nav-swap/egress');
  assert.equal(cap.p9_status.status, 'explicit_public_exit_required');
  assert.match(cap.p9_status.copy, /stay private by default/i);
});

test('shielded capability normalization allows Step 6 quote preview but not run', () => {
  const cap = normalizeShieldedNavswapCapability({
    enabled: true,
    can_quote: true,
    can_run: false,
    custody_boundary: 'wallet_local_note_keys_only',
    requires_local_prover: true,
    requires_note_scan: true,
    liquidity_mode: 'pool_managed_note',
    asset_registry: [
      {
        symbol: 'a651',
        asset_id: 'aa'.repeat(48),
        precision: 6,
        issuer: 'pfissuer',
        nav_source: 'finalized_nav_state',
        policy_hash: '11'.repeat(32),
        supported: true,
      },
      {
        symbol: 'a652',
        asset_id: 'bb'.repeat(48),
        precision: 6,
        issuer: 'pfissuer',
        nav_source: 'finalized_nav_state',
        policy_hash: '11'.repeat(32),
        supported: true,
      },
    ],
    supported_pairs: [
      { from_asset: 'a651', to_asset: 'a652', enabled: true, liquidity_mode: 'pool_managed_note' },
      { from_asset: 'a652', to_asset: 'a651', enabled: true, liquidity_mode: 'pool_managed_note' },
    ],
    quote: {
      enabled: true,
      liquidity_mode: 'pool_managed_note',
      policy_hash: '11'.repeat(32),
    },
  });
  assert.equal(cap.can_quote, true);
  assert.equal(cap.can_run, false);
  assert.equal(cap.status, 'step6_quote_ready');
  assert.equal(cap.supported_pairs.length, 2);
  assert.equal(cap.supported_pairs.every(pair => pair.ok), true);
  assert.match(cap.disabled_reason, /Step 7/);
});

test('shielded quote normalization requires live commitment and non-expired expiry', () => {
  const quote = {
    ok: true,
    schema: 'postfiat-shielded-navswap-quote-v1',
    from_asset: 'a651',
    to_asset: 'a652',
    input_amount_atoms: '1000000',
    output_amount_atoms: '1000000',
    quote_generated_at_ms: '2000',
    quote_expires_at_ms: '5000',
    liquidity: {
      mode: 'pool_managed_note',
      commitment: 'aa'.repeat(32),
      commitment_status: 'live',
    },
    policy_hash: '11'.repeat(32),
    quote_binding_hash: '22'.repeat(32),
    can_prove: false,
    can_run: false,
    submit_enabled: false,
  };
  const live = normalizeShieldedNavswapQuote(quote, 3000);
  assert.equal(live.ready, true);
  assert.equal(live.expired, false);
  assert.equal(live.can_run, false);
  const expired = normalizeShieldedNavswapQuote(quote, 5001);
  assert.equal(expired.ready, false);
  assert.equal(expired.expired, true);
  assert.ok(expired.missing.includes('quote_not_expired'));
});

test('private egress disclosure hash is stable and public-field bound', async () => {
  const disclosure = shieldedPrivateEgressDisclosureFields({
    walletAddress: 'pf124071fd53a12ca4556b7aa1f5ec98b585e73468',
    to: 'pf124071fd53a12ca4556b7aa1f5ec98b585e73468',
    assetId: 'aa'.repeat(48),
    amountAtoms: '2000',
    noteCommitment: 'bb'.repeat(32),
    policyId: SHIELDED_NAVSWAP_EGRESS_POLICY_ID,
  });
  const hash = await shieldedPrivateEgressDisclosureHash(disclosure, { cryptoImpl: webcrypto });
  const same = await shieldedPrivateEgressDisclosureHash({ ...disclosure }, { cryptoImpl: webcrypto });
  const changed = await shieldedPrivateEgressDisclosureHash({
    ...disclosure,
    amount_atoms: '2001',
  }, { cryptoImpl: webcrypto });
  assert.match(hash, /^[0-9a-f]{64}$/);
  assert.equal(hash, same);
  assert.notEqual(hash, changed);
  assert.deepEqual(disclosure.visible_after_submit, ['destination', 'asset_id', 'amount_atoms', 'receipt_timing']);
  assert.ok(disclosure.stays_private.includes('note_opening'));
});

test('private egress verifier permits public proof fields and rejects note openings', () => {
  const file = {
    schema: ASSET_ORCHARD_PRIVATE_EGRESS_FILE_SCHEMA,
    payload: {
      version: 1,
      schema: ASSET_ORCHARD_PRIVATE_EGRESS_ACTION_SCHEMA,
      pool_id: ASSET_ORCHARD_POOL_ID,
      to: 'pf124071fd53a12ca4556b7aa1f5ec98b585e73468',
      asset_id: 'aa'.repeat(48),
      amount: 2000,
      fee: 0,
      policy_id: SHIELDED_NAVSWAP_EGRESS_POLICY_ID,
      disclosure_hash: '11'.repeat(32),
      proof_system_id: 'postfiat.privacy.asset-orchard-halo2.v1',
      circuit_id: 'asset_orchard.private_egress.v3',
      pool_domain: '22'.repeat(32),
      anchor: '33'.repeat(32),
      nullifier: '44'.repeat(32),
      randomized_verification_key: '55'.repeat(32),
      asset_tag_lo: '0x01',
      asset_tag_hi: '0x02',
      exit_binding_hash: '66'.repeat(64),
      proof: '77'.repeat(64),
      spend_authorization_signature: '88'.repeat(64),
    },
  };
  const verified = verifyAssetOrchardPrivateEgressJson(file, {
    pool_id: ASSET_ORCHARD_POOL_ID,
    to: file.payload.to,
    asset_id: file.payload.asset_id,
    amount_atoms: '2000',
    policy_id: SHIELDED_NAVSWAP_EGRESS_POLICY_ID,
    disclosure_hash: file.payload.disclosure_hash,
  });
  assert.equal(verified.amount_atoms, '2000');
  assert.equal(verified.proof_bytes, 64);
  assert.throws(
    () => verifyAssetOrchardPrivateEgressJson({
      ...file,
      payload: { ...file.payload, note_opening: { value: 2000 } },
    }),
    /forbidden private material/,
  );
});

const warmProver = {
  local_only: true, ready: true, circuit_id: 'swap', k: 15, params_hash: 'p', vk_hash: 'v',
};
const preCutoverCircuits = {
  effective_height: 2264, next_height: 2263, active_at_next_height: false,
  swap_circuit_id: ASSET_ORCHARD_SWAP_CIRCUIT_ID_PRE_CUTOVER,
  private_egress_circuit_id: ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_PRE_CUTOVER,
  private_primary_circuit_id: ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_PRE_CUTOVER,
};

test('upgraded local prover readiness checks the configured authenticated gateway', async () => {
  const capabilitiesUrl = 'https://gateway.example/api/navswap/capabilities';
  const calls = [];
  let blockHeight = 2265;
  const client = new LocalAssetOrchardProverClient({
    capabilitiesUrl, proxyAuthToken: 'test-session',
    fetchImpl: async (url, options) => {
      calls.push([url, options.headers.Authorization]);
      const payload = url === capabilitiesUrl
        ? {chain_status: {block_height: blockHeight, asset_orchard_sound_circuits_v1_activation_height: 2264}}
        : {...warmProver, sound_circuits: preCutoverCircuits};
      return {ok: true, json: async () => payload};
    },
  });
  assert.equal((await client.readiness()).ready, false);
  assert.deepEqual(calls, [
    ['http://127.0.0.1:8789/asset-orchard/readiness', undefined],
    [capabilitiesUrl, 'Bearer test-session'],
  ]);
  blockHeight = 2262;
  assert.equal((await client.readiness()).ready, true);
});

test('missing or failed chain status leaves an upgraded prover unverified', () => {
  const prover = {...warmProver, sound_circuits: preCutoverCircuits};
  for (const chain_status of [undefined, null, {ok: false, block_height: 2262}]) {
    const direct = normalizeLocalProverReadiness(prover, chain_status);
    const caps = normalizeShieldedCapabilitiesEnvelope({
      chain_status, routes: {[SHIELDED_NAVSWAP_ROUTE]: {local_prover: prover}},
    });
    for (const result of [direct, caps.routes[SHIELDED_NAVSWAP_ROUTE].local_prover]) {
      assert.equal(result.ready, false);
      assert.equal(result.status, 'chain_status_unavailable');
    }
  }
});

test('upgraded local prover must report all circuit IDs without an error', () => {
  const chainStatus = {block_height: 2262, asset_orchard_sound_circuits_v1_activation_height: 2264};
  for (const key of ['error', 'swap_circuit_id', 'private_egress_circuit_id', 'private_primary_circuit_id']) {
    const circuits = {...preCutoverCircuits};
    if (key === 'error') circuits.error = '';
    else delete circuits[key];
    assert.equal(normalizeLocalProverReadiness({...warmProver, sound_circuits: circuits}, chainStatus).ready, false, key);
  }
});

test('prover mirror and RPC may differ by a block within the same generation', () => {
  const sound_circuits = {
    effective_height: 12, next_height: 13, active_at_next_height: true,
    swap_circuit_id: ASSET_ORCHARD_SWAP_CIRCUIT_ID_SOUND_V1,
    private_egress_circuit_id: ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_SOUND_V1,
    private_primary_circuit_id: ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_SOUND_V1,
  };
  for (const [block_height, ready] of [[13,true],[11,true],[10,false]]) {
    const chainStatus = {block_height, asset_orchard_sound_circuits_v1_activation_height: 12};
    assert.equal(normalizeLocalProverReadiness({...warmProver, sound_circuits}, chainStatus).ready, ready);
  }
});

test('legacy local prover readiness obtains missing chain context from wallet capabilities', async () => {
  const client = new LocalAssetOrchardProverClient({fetchImpl: async url => ({
    ok: true, json: async () => url === '/api/navswap/capabilities'
      ? {chain_status: {block_height: 10}}
      : {ready: true, local_only: true, circuit_id: 'swap', k: 15, prover_warm: {circuits: {swap: {params_hash: 'p', vk_hash: 'v'}}}},
  })});
  assert.equal((await client.readiness()).ready, true);
  assert.equal((await client.readiness({block_height: 10, asset_orchard_sound_circuits_v1_activation_height: 11})).ready, false);
});

test('local prover readiness requires local-only K=15 hashes', () => {
  assert.deepEqual(
    normalizeLocalProverReadiness({
      local_only: true,
      ready: true,
      pool_id: ASSET_ORCHARD_POOL_ID,
      circuit_id: 'asset-orchard-swap-v1',
      k: 15,
      params_hash: 'a'.repeat(96),
      vk_hash: 'b'.repeat(96),
    }, { block_height: 10 }).missing,
    [],
  );
  for (const activation of [11, 15]) {
    const chainStatus = { block_height: 10, asset_orchard_sound_circuits_v1_activation_height: activation };
    const result = normalizeLocalProverReadiness({
      local_only: true, ready: true, circuit_id: 'asset-orchard-swap-v1', k: 15,
      params_hash: 'params', vk_hash: 'vk', sound_circuits: null,
    }, chainStatus);
    assert.equal(result.ready, false);
    assert.deepEqual(result.missing, ['sound_circuits']);
  }
  const bad = normalizeLocalProverReadiness({
    local_only: false,
    ready: true,
    circuit_id: 'asset-orchard-swap-v1',
    k: 14,
    params_hash: 'a'.repeat(96),
  }, { block_height: 10 });
  assert.equal(bad.ready, false);
  assert.deepEqual(bad.missing, ['k=15', 'vk_hash', 'local_only']);
});

test('shielded note vault encryption recovers spendable state without selecting nullified notes', async () => {
  const { key, salt } = await deriveShieldedNoteVaultKey('test-passphrase', { cryptoImpl: webcrypto });
  const snapshot = {
    notes: [
      { note_id: 'n1', state: 'pending', commitment: 'cm1' },
      { note_id: 'n2', state: 'spendable', commitment: 'cm2' },
    ],
    keys: { spend_key: 'local-only-secret' },
  };
  const envelope = await sealShieldedNoteVault(snapshot, { key, salt, cryptoImpl: webcrypto });
  const encoded = JSON.stringify(envelope);
  assert.doesNotMatch(encoded, /local-only-secret/);
  assert.doesNotMatch(encoded, /spend_key/);

  const opened = await openShieldedNoteVault(envelope, { key, cryptoImpl: webcrypto });
  assert.equal(opened.keys.spend_key, 'local-only-secret');
  const reconciled = reconcileShieldedNotes(opened.notes, [
    { note_id: 'n1', confirmed: true },
    { note_id: 'n2', nullified: true, nullifier: 'nf2' },
  ]);
  assert.deepEqual(spendableShieldedNotes(reconciled).map(note => note.note_id), ['n1']);
});

test('Asset-Orchard action verification rejects cleartext assets and note openings', () => {
  const action = {
    schema: ASSET_ORCHARD_SWAP_ACTION_SCHEMA,
    chain_id: 'postfiat-wan-devnet',
    genesis_hash: 'genesis',
    pool_id: ASSET_ORCHARD_POOL_ID,
    circuit_id: 'asset-orchard-swap-v1',
    anchor: 'anchor-1',
    nullifiers: ['nf1', 'nf2'],
    output_commitments: ['cm1', 'cm2'],
    accounting_inputs: [
      { output_commitment: 'ai1', value_commitment: 'vc1' },
      { output_commitment: 'ai2', value_commitment: 'vc2' },
    ],
    accounting_outputs: [
      { output_commitment: 'ao1', value_commitment: 'vc3' },
      { output_commitment: 'ao2', value_commitment: 'vc4' },
    ],
    proof: 'proof-bytes',
    spend_authorization_signatures: ['sig1', 'sig2'],
  };
  const verified = verifyAssetOrchardSwapActionJson(action, {
    chain_id: 'postfiat-wan-devnet',
    genesis_hash: 'genesis',
    pool_id: ASSET_ORCHARD_POOL_ID,
    anchor: 'anchor-1',
    nullifier_count: 2,
    output_count: 2,
    accounting_input_count: 2,
    accounting_output_count: 2,
  });
  assert.equal(verified.ok, true);

  assert.throws(
    () => verifyAssetOrchardSwapActionJson({ ...action, asset_id: 'aa'.repeat(48) }),
    /forbidden cleartext/,
  );
  assert.throws(
    () => verifyAssetOrchardSwapActionJson({ ...action, input: { note_opening: 'secret' } }),
    /forbidden cleartext/,
  );
  for (const privateField of [
    'diversifier',
    'g_d',
    'pk_d',
    'rho',
    'psi',
    'rcm',
    'nk',
    'rivk',
    'rseed',
    'spend_auth_signing_key',
    'full_viewing_key_hex',
  ]) {
    assert.throws(
      () => verifyAssetOrchardSwapActionJson({
        ...action,
        private_witness: { [privateField]: 'ab'.repeat(32) },
      }),
      /forbidden cleartext/,
      privateField,
    );
  }
});

test('local Asset-Orchard prover client is loopback-only and verifies returned actions', async () => {
  assert.throws(
    () => new LocalAssetOrchardProverClient({ baseUrl: 'https://prover.example.com' }),
    /local-only/,
  );
  const calls = [];
  const action = {
    schema: ASSET_ORCHARD_SWAP_ACTION_SCHEMA,
    chain_id: 'postfiat-wan-devnet',
    genesis_hash: 'genesis',
    pool_id: ASSET_ORCHARD_POOL_ID,
    circuit_id: ASSET_ORCHARD_SWAP_CIRCUIT_ID_PRE_CUTOVER,
    anchor: 'anchor-1',
    nullifiers: ['nf1', 'nf2'],
    output_commitments: ['cm1', 'cm2'],
    accounting_inputs: [{ output_commitment: 'ai1' }, { output_commitment: 'ai2' }],
    accounting_outputs: [{ output_commitment: 'ao1' }, { output_commitment: 'ao2' }],
    proof: 'proof-bytes',
  };
  const client = new LocalAssetOrchardProverClient({
    baseUrl: 'http://127.0.0.1:8789',
    fetchImpl: async (url, options) => {
      calls.push({ url, options });
      return {
        ok: true,
        async json() {
          return { ok: true, action, readiness: {ready: true, local_only: true, circuit_id: 'swap', k: 15, params_hash: 'p', vk_hash: 'v'} };
        },
      };
    },
  });
  await assert.rejects(
    () => client.buildSwapAction({
      route: SHIELDED_NAVSWAP_ROUTE,
      note_refs: ['note-local-ref-1', 'note-local-ref-2'],
      quote_commitment: 'quote-commitment',
    }),
    /requires a valid blockHeight or nextHeight/i,
  );
  assert.equal(calls.length, 0, 'buildSwapAction must fail closed before calling prover when status is missing');
  const result = await client.buildSwapAction({
    route: SHIELDED_NAVSWAP_ROUTE,
    note_refs: ['note-local-ref-1', 'note-local-ref-2'],
    quote_commitment: 'quote-commitment',
  }, {
    chain_id: 'postfiat-wan-devnet',
    genesis_hash: 'genesis',
    pool_id: ASSET_ORCHARD_POOL_ID,
    anchor: 'anchor-1',
    nullifier_count: 2,
    output_count: 2,
    blockHeight: 10, activationHeight: null,
  });
  assert.equal(result.ok, true);
  assert.equal(result.readiness.ready, true);
  assert.equal(calls[0].url, 'http://127.0.0.1:8789/asset-orchard/swap-actions');
  assert.equal(calls[0].options.method, 'POST');
  assert.deepEqual(JSON.parse(calls[0].options.body).note_refs, ['note-local-ref-1', 'note-local-ref-2']);

  await assert.rejects(
    () => client.buildSwapAction({
      route: SHIELDED_NAVSWAP_ROUTE,
      note_opening: 'secret',
    }),
    /forbidden private wallet material/,
  );
});

test('Asset-Orchard ingress helpers gate commitment_opening on chain status and enforce seed freshness', async () => {
  const walletNote = {
    schema: 'postfiat-asset-orchard-wallet-note-v1',
    pool_id: ASSET_ORCHARD_POOL_ID,
    asset_id: 'aa'.repeat(48),
    value: 7,
    output_commitment: 'bb'.repeat(32),
    note: {
      diversifier: '11'.repeat(11),
      g_d: '22'.repeat(32),
      pk_d: '33'.repeat(32),
      asset_tag_lo: '0x1',
      asset_tag_hi: '0x2',
      value: 7,
      rho: '44'.repeat(32),
      psi: '55'.repeat(32),
      rcm: '66'.repeat(32),
    },
    nk: 'local-only-secret',
    rivk: 'local-only-secret',
    spend_auth_signing_key: 'local-only-secret',
  };
  const signedBurn = {
    unsigned: {
      source: 'pfwallet',
      transaction_kind: 'asset_burn',
      asset_burn: {
        owner: 'pfwallet',
        issuer: 'pfissuer',
        asset_id: 'aa'.repeat(48),
        amount: 7,
      },
    },
    signature_hex: '77',
  };
  const ciphertext = `5046414f454e4331${'00'.repeat(64)}`;

  // Omitting all status/readiness/height arguments fails closed (explicit null means unset).
  assert.throws(
    () => buildAssetOrchardIngressPayload({
      signedBurnTransaction: signedBurn,
      assetId: 'aa'.repeat(48),
      amountAtoms: '7',
      walletNote,
      encryptedOutput: ciphertext,
    }),
    /requires chainStatus, privateReadiness, or orchardIngressBindingActivationHeight/i,
  );
  for (const explicitUnset of [
    { chainStatus: null },
    { privateReadiness: null },
    { orchardIngressBindingActivationHeight: null },
  ]) {
    const unsetExplicitPayload = buildAssetOrchardIngressPayload({
      signedBurnTransaction: signedBurn,
      assetId: 'aa'.repeat(48),
      amountAtoms: '7',
      walletNote,
      encryptedOutput: ciphertext,
      ...explicitUnset,
    });
    assert.equal(Object.hasOwn(unsetExplicitPayload, 'commitment_opening'), false);
  }

  // Rollout step 1 (height unset): builder MUST NOT attach commitment_opening.
  for (const unsetStatus of [
    null,
    {},
    { orchard_ingress_binding_v1_activation_height: null },
    { result: { orchard_ingress_binding_v1_activation_height: null } },
    { orchard_ingress_binding: { effective_height: null, active_at_next_height: false } },
  ]) {
    assert.equal(orchardIngressBindingActivationHeightFromStatus(unsetStatus), null);
    const unsetPayload = buildAssetOrchardIngressPayload({
      signedBurnTransaction: signedBurn,
      assetId: 'aa'.repeat(48),
      amountAtoms: '7',
      walletNote,
      encryptedOutput: ciphertext,
      chainStatus: unsetStatus,
    });
    assert.equal(Object.hasOwn(unsetPayload, 'commitment_opening'), false);
    assert.doesNotThrow(() => assertNoShieldedPrivateMaterial({ ingress_payload: unsetPayload }));
  }

  // Rollout step 4 (height set in status or private_readiness): builder attaches exact 5-field commitment_opening.
  assert.equal(
    orchardIngressBindingActivationHeightFromStatus({ result: { orchard_ingress_binding_v1_activation_height: 500 } }),
    500,
  );
  assert.equal(
    orchardIngressBindingActivationHeightFromStatus({ orchard_ingress_binding: { effective_height: 500, active_at_next_height: false } }),
    500,
  );
  assert.throws(
    () => orchardIngressBindingActivationHeightFromStatus({ orchard_ingress_binding_v1_activation_height: 0 }),
    /positive safe integer/i,
  );
  // Error envelopes ({ ok: false, ... }) from rpc.status() or failed preflight must fail closed, never read as unset.
  for (const failedEnvelope of [
    { ok: false, error: { code: 'status_unavailable', message: 'validator status RPC unavailable' } },
    { ok: false, code: 'shielded_ingress_status_unavailable', message: 'Could not read chain status' },
    { ok: false, orchard_ingress_binding_v1_activation_height: 500 },
    { ok: false, result: { orchard_ingress_binding_v1_activation_height: null } },
    { result: { ok: false, code: 'status_unavailable' } },
  ]) {
    assert.throws(
      () => orchardIngressBindingActivationHeightFromStatus(failedEnvelope),
      /ok=false/i,
    );
    assert.throws(
      () => buildAssetOrchardIngressPayload({
        signedBurnTransaction: signedBurn,
        assetId: 'aa'.repeat(48),
        amountAtoms: '7',
        walletNote,
        encryptedOutput: ciphertext,
        chainStatus: failedEnvelope,
      }),
      /ok=false/i,
    );
    assert.throws(
      () => buildAssetOrchardIngressPayload({
        signedBurnTransaction: signedBurn,
        assetId: 'aa'.repeat(48),
        amountAtoms: '7',
        walletNote,
        encryptedOutput: ciphertext,
        privateReadiness: failedEnvelope,
      }),
      /ok=false/i,
    );
  }

  const payload = buildAssetOrchardIngressPayload({
    signedBurnTransaction: signedBurn,
    assetId: 'aa'.repeat(48),
    amountAtoms: '7',
    walletNote,
    encryptedOutput: ciphertext,
    chainStatus: { orchard_ingress_binding_v1_activation_height: 500, orchard_ingress_binding_v1_active: false },
  });

  assert.equal(payload.pool_id, ASSET_ORCHARD_POOL_ID);
  assert.equal(payload.output_commitment, 'bb'.repeat(32));
  assert.equal(payload.encrypted_output, ciphertext);
  assert.deepEqual(payload.commitment_opening, {
    g_d: '22'.repeat(32),
    pk_d: '33'.repeat(32),
    rho: '44'.repeat(32),
    psi: '55'.repeat(32),
    rcm: '66'.repeat(32),
  });
  assert.equal(Object.hasOwn(payload, 'note'), false);
  for (const privateField of ['value', 'rho', 'psi', 'rcm', 'diversifier', 'g_d', 'pk_d', 'nk', 'rivk', 'rseed', 'spend_auth_signing_key']) {
    assert.equal(Object.hasOwn(payload, privateField), false);
  }
  for (const secretField of ['diversifier', 'nk', 'rivk', 'rseed', 'spend_auth_signing_key']) {
    assert.equal(Object.hasOwn(payload.commitment_opening, secretField), false);
  }
  assert.equal(JSON.stringify(payload).includes('local-only-secret'), false);

  // Narrowed private-material guard: default (non-ingress) rejects commitment_opening;
  // ingress option accepts exact 5-field 64-hex on ingress_payload only.
  assert.throws(
    () => assertNoShieldedPrivateMaterial({ ingress_payload: payload }),
    /forbidden private wallet material/,
  );
  assert.doesNotThrow(
    () => assertNoShieldedPrivateMaterial({ ingress_payload: payload }, 'shielded NAVSwap request', {
      allowIngressCommitmentOpening: true,
    }),
  );
  assert.throws(
    () => assertNoShieldedPrivateMaterial(
      { swap_request: { commitment_opening: payload.commitment_opening } },
      'shielded NAVSwap request',
      { allowIngressCommitmentOpening: true },
    ),
    /forbidden private wallet material/,
  );
  assert.throws(
    () => assertNoShieldedPrivateMaterial(
      {
        ingress_payload: {
          ...payload,
          commitment_opening: { ...payload.commitment_opening, g_d: 'not-64-hex' },
        },
      },
      'shielded NAVSwap request',
      { allowIngressCommitmentOpening: true },
    ),
    /forbidden private wallet material/,
  );
  assert.throws(
    () => assertNoShieldedPrivateMaterial(
      {
        ingress_payload: {
          ...payload,
          commitment_opening: { ...payload.commitment_opening, nk: '07'.repeat(32) },
        },
      },
      'shielded NAVSwap request',
      { allowIngressCommitmentOpening: true },
    ),
    /forbidden private wallet material/,
  );

  // Missing, malformed, or non-string commitment_opening values fail closed when height is set.
  assert.throws(
    () => buildAssetOrchardIngressPayload({
      signedBurnTransaction: signedBurn,
      assetId: 'aa'.repeat(48),
      amountAtoms: '7',
      walletNote: { output_commitment: 'bb'.repeat(32) },
      encryptedOutput: ciphertext,
      privateReadiness: { orchard_ingress_binding: { effective_height: 500, active_at_next_height: false } },
    }),
    /commitment opening is required/i,
  );
  assert.throws(
    () => buildAssetOrchardIngressPayload({
      signedBurnTransaction: signedBurn,
      assetId: 'aa'.repeat(48),
      amountAtoms: '7',
      walletNote: {
        ...walletNote,
        note: { ...walletNote.note, rcm: 'not-hex' },
      },
      encryptedOutput: ciphertext,
      orchardIngressBindingActivationHeight: 500,
    }),
    /commitment opening rcm is invalid/i,
  );
  assert.throws(
    () => buildAssetOrchardIngressPayload({
      signedBurnTransaction: signedBurn,
      assetId: 'aa'.repeat(48),
      amountAtoms: '7',
      walletNote: {
        ...walletNote,
        note: { ...walletNote.note, g_d: ['22'.repeat(32)] },
      },
      encryptedOutput: ciphertext,
      orchardIngressBindingActivationHeight: 500,
    }),
    /commitment opening g_d is invalid/i,
  );

  // Seed / (g_d, pk_d) reuse is refused by the builder and LocalAssetOrchardProverClient.
  const seenNoteSeeds = new Set();
  assert.equal(assetOrchardIngressRecipientKey(walletNote), `${'22'.repeat(32)}:${'33'.repeat(32)}`);
  buildAssetOrchardIngressPayload({
    signedBurnTransaction: signedBurn,
    assetId: 'aa'.repeat(48),
    amountAtoms: '7',
    walletNote,
    encryptedOutput: ciphertext,
    orchardIngressBindingActivationHeight: 500,
    seenNoteSeeds,
    noteSeedHex: 'ab'.repeat(32),
  });
  assert.throws(
    () => buildAssetOrchardIngressPayload({
      signedBurnTransaction: signedBurn,
      assetId: 'aa'.repeat(48),
      amountAtoms: '7',
      walletNote,
      encryptedOutput: ciphertext,
      orchardIngressBindingActivationHeight: 500,
      seenNoteSeeds,
    }),
    (err) => err.code === 'asset_orchard_ingress_reused_note_seed',
  );
  assert.throws(
    () => buildAssetOrchardIngressPayload({
      signedBurnTransaction: signedBurn,
      assetId: 'aa'.repeat(48),
      amountAtoms: '7',
      walletNote,
      encryptedOutput: ciphertext,
      orchardIngressBindingActivationHeight: 500,
      existingNotes: [walletNote],
    }),
    (err) => err.code === 'asset_orchard_ingress_reused_note_seed',
  );

  const seenArray = [];
  buildAssetOrchardIngressPayload({
    signedBurnTransaction: signedBurn,
    assetId: 'aa'.repeat(48),
    amountAtoms: '7',
    walletNote,
    encryptedOutput: ciphertext,
    orchardIngressBindingActivationHeight: 500,
    seenNoteSeeds: seenArray,
    noteSeedHex: 'cd'.repeat(32),
  });
  assert.throws(
    () => buildAssetOrchardIngressPayload({
      signedBurnTransaction: signedBurn,
      assetId: 'aa'.repeat(48),
      amountAtoms: '7',
      walletNote,
      encryptedOutput: ciphertext,
      orchardIngressBindingActivationHeight: 500,
      seenNoteSeeds: seenArray,
    }),
    (err) => err.code === 'asset_orchard_ingress_reused_note_seed',
  );

  const proverClient = new LocalAssetOrchardProverClient({
    baseUrl: 'http://127.0.0.1:8789',
    fetchImpl: async () => ({
      ok: true,
      status: 200,
      async json() {
        return { ok: true, wallet_note: walletNote, encrypted_output: ciphertext };
      },
    }),
  });
  await assert.rejects(
    () => proverClient.buildIngressNote({
      asset_id: 'aa'.repeat(48),
      amount_atoms: '7',
      note_seed_hex: 'ab'.repeat(32),
    }),
    /forbidden private wallet material/i,
  );
  await proverClient.buildIngressNote({ asset_id: 'aa'.repeat(48), amount_atoms: '7' });
  await assert.rejects(
    () => proverClient.buildIngressNote({ asset_id: 'aa'.repeat(48), amount_atoms: '7' }),
    (err) => err.code === 'asset_orchard_ingress_reused_note_seed',
  );

  assert.throws(
    () => buildAssetOrchardIngressPayload({
      signedBurnTransaction: signedBurn,
      assetId: 'aa'.repeat(48),
      amountAtoms: '7',
      walletNote,
      chainStatus: null,
    }),
    /encrypted output is required/i,
  );
  assert.throws(
    () => buildAssetOrchardIngressPayload({
      signedBurnTransaction: signedBurn,
      assetId: 'aa'.repeat(48),
      amountAtoms: '7',
      walletNote,
      encryptedOutput: '00'.repeat(72),
      chainStatus: null,
    }),
    /PFAOENC1/i,
  );
});

test('sound-circuits height cutover selects pre-cutover circuits before H and sound v1 from H on', () => {
  // Unset activation height -> pre-cutover v4/v2.
  const unset = resolveAssetOrchardSoundCircuitsState({
    chainStatus: { block_height: 10 },
  });
  assert.equal(unset.active, false);
  assert.equal(unset.activation_height, null);
  assert.equal(unset.next_height, 11);
  assert.equal(unset.swap_circuit_id, ASSET_ORCHARD_SWAP_CIRCUIT_ID_PRE_CUTOVER);
  assert.equal(unset.private_egress_circuit_id, ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_PRE_CUTOVER);
  assert.equal(unset.private_primary_circuit_id, ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_PRE_CUTOVER);

  // Before H=12 (tip 10 => next block 11 < 12) -> pre-cutover v4/v2.
  const before = resolveAssetOrchardSoundCircuitsState({
    chainStatus: {
      block_height: 10,
      asset_orchard_sound_circuits_v1_activation_height: 12,
      asset_orchard_sound_circuits_v1_active: false,
    },
  });
  assert.equal(before.active, false);
  assert.equal(before.swap_circuit_id, ASSET_ORCHARD_SWAP_CIRCUIT_ID_PRE_CUTOVER);
  assert.equal(before.private_egress_circuit_id, ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_PRE_CUTOVER);

  // At H=12 (tip 11 => next block 12 >= 12): finalized tip active flag is false,
  // while next_height=12 selects sound v5/v3 circuits.
  const atHeight = resolveAssetOrchardSoundCircuitsState({
    chainStatus: {
      block_height: 11,
      asset_orchard_sound_circuits_v1_activation_height: 12,
      asset_orchard_sound_circuits_v1_active: false,
    },
  });
  assert.equal(atHeight.active, true);
  assert.equal(atHeight.swap_circuit_id, ASSET_ORCHARD_SWAP_CIRCUIT_ID_SOUND_V1);
  assert.equal(atHeight.private_egress_circuit_id, ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_SOUND_V1);

  // Finalized tip at H=12 (block_height 12 >= 12): status active is true and next_height 13 selects v5/v3.
  const finalizedAtHeight = resolveAssetOrchardSoundCircuitsState({
    chainStatus: {
      block_height: 12,
      asset_orchard_sound_circuits_v1_activation_height: 12,
      asset_orchard_sound_circuits_v1_active: true,
    },
  });
  assert.equal(finalizedAtHeight.active, true);
  assert.equal(finalizedAtHeight.swap_circuit_id, ASSET_ORCHARD_SWAP_CIRCUIT_ID_SOUND_V1);

  // After H=12 (via private_readiness) -> sound v5/v3.
  const after = resolveAssetOrchardSoundCircuitsState({
    privateReadiness: {
      finalized_height: 15,
      next_height: 16,
      sound_circuits: { effective_height: 12, active_at_next_height: true },
    },
  });
  assert.equal(after.active, true);
  assert.equal(after.swap_circuit_id, ASSET_ORCHARD_SWAP_CIRCUIT_ID_SOUND_V1);
  assert.equal(after.private_egress_circuit_id, ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_SOUND_V1);

  // Fail closed on missing, empty, malformed, non-plain-object, error, or split-brain status.
  for (const badInput of [
    undefined,
    null,
    'bad',
    [],
    {},
    { chainStatus: {} },
    { chainStatus: 'bad' },
    { chainStatus: [] },
    { chainStatus: { ok: false, block_height: 10 } },
    { privateReadiness: 'bad' },
    { privateReadiness: [] },
    { privateReadiness: { ok: false, finalized_height: 10 } },
    { soundCircuits: 'bad' },
    { soundCircuits: [] },
    { soundCircuits: { effective_height: null, next_height: null, active_at_next_height: false } },
    { soundCircuits: { effective_height: null, next_height: null, active_at_next_height: null, error: 'InvalidData' } },
    { chainStatus: { block_height: '' } },
    { chainStatus: { block_height: ['10'] } },
    { chainStatus: { block_height: 10, asset_orchard_sound_circuits_v1_activation_height: '' } },
    { chainStatus: { block_height: 10, asset_orchard_sound_circuits_v1_activation_height: ['12'] } },
    {
      chainStatus: { block_height: 10, asset_orchard_sound_circuits_v1_activation_height: 12, asset_orchard_sound_circuits_v1_active: true },
    },
    {
      chainStatus: { block_height: 11, asset_orchard_sound_circuits_v1_activation_height: 12, asset_orchard_sound_circuits_v1_active: true },
    },
    {
      chainStatus: { block_height: 12, asset_orchard_sound_circuits_v1_activation_height: 12, asset_orchard_sound_circuits_v1_active: false },
    },
    {
      chainStatus: { block_height: 10, asset_orchard_sound_circuits_v1_activation_height: 12 },
      soundCircuits: { effective_height: null, next_height: 11, active_at_next_height: false },
    },
    {
      chainStatus: { block_height: 15, asset_orchard_sound_circuits_v1_activation_height: 12, asset_orchard_sound_circuits_v1_active: true },
      soundCircuits: { effective_height: 12, next_height: 16, active_at_next_height: false },
    },
    {
      soundCircuits: { next_height: 11, effective_height: 12, active_at_next_height: false },
      privateReadiness: {
        finalized_height: 10,
        next_height: 11,
        sound_circuits: { effective_height: 12, active_at_next_height: false, error: 'NotFound' },
      },
    },
    {
      nextHeight: 15,
      privateReadiness: {
        next_height: 11,
        sound_circuits: { effective_height: 12, active_at_next_height: false },
      },
    },
    {
      nextHeight: 15,
      soundCircuits: { next_height: 11, effective_height: 12, active_at_next_height: false },
    },
    {
      soundCircuits: { next_height: 11, effective_height: 12, active_at_next_height: false },
      privateReadiness: {
        sound_circuits: { next_height: 13, effective_height: 12, active_at_next_height: false },
      },
    },
  ]) {
    assert.throws(
      () => resolveAssetOrchardSoundCircuitsState(badInput),
      `expected fail-closed throw for ${JSON.stringify(badInput)}`,
    );
  }

  // Swap & private-egress verifiers enforce expected circuit_id before, at, and after H.
  const baseSwap = {
    schema: ASSET_ORCHARD_SWAP_ACTION_SCHEMA,
    pool_id: ASSET_ORCHARD_POOL_ID,
    anchor: 'anchor-1',
    nullifiers: ['nf1', 'nf2'],
    output_commitments: ['cm1', 'cm2'],
    accounting_inputs: [{ output_commitment: 'ai1' }, { output_commitment: 'ai2' }],
    accounting_outputs: [{ output_commitment: 'ao1' }, { output_commitment: 'ao2' }],
    proof: 'proof-bytes',
  };
  const baseEgress = {
    schema: ASSET_ORCHARD_PRIVATE_EGRESS_FILE_SCHEMA,
    payload: {
      version: 1,
      schema: ASSET_ORCHARD_PRIVATE_EGRESS_ACTION_SCHEMA,
      pool_id: ASSET_ORCHARD_POOL_ID,
      to: 'pf124071fd53a12ca4556b7aa1f5ec98b585e73468',
      asset_id: 'aa'.repeat(48),
      amount: 2000,
      fee: 0,
      policy_id: SHIELDED_NAVSWAP_EGRESS_POLICY_ID,
      disclosure_hash: '11'.repeat(32),
      anchor: '33'.repeat(32),
      nullifier: '44'.repeat(32),
      exit_binding_hash: '66'.repeat(64),
      proof: '77'.repeat(64),
    },
  };

  for (const [label, ctx, expectedSwap, wrongSwap, expectedEgress, wrongEgress] of [
    [
      'unset',
      { chainStatus: { block_height: 10 } },
      ASSET_ORCHARD_SWAP_CIRCUIT_ID_PRE_CUTOVER,
      ASSET_ORCHARD_SWAP_CIRCUIT_ID_SOUND_V1,
      ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_PRE_CUTOVER,
      ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_SOUND_V1,
    ],
    [
      'before',
      { chainStatus: { block_height: 10, asset_orchard_sound_circuits_v1_activation_height: 12 } },
      ASSET_ORCHARD_SWAP_CIRCUIT_ID_PRE_CUTOVER,
      ASSET_ORCHARD_SWAP_CIRCUIT_ID_SOUND_V1,
      ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_PRE_CUTOVER,
      ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_SOUND_V1,
    ],
    [
      'at',
      { chainStatus: { block_height: 11, asset_orchard_sound_circuits_v1_activation_height: 12 } },
      ASSET_ORCHARD_SWAP_CIRCUIT_ID_SOUND_V1,
      ASSET_ORCHARD_SWAP_CIRCUIT_ID_PRE_CUTOVER,
      ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_SOUND_V1,
      ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_PRE_CUTOVER,
    ],
    [
      'after',
      { chainStatus: { block_height: 20, asset_orchard_sound_circuits_v1_activation_height: 12 } },
      ASSET_ORCHARD_SWAP_CIRCUIT_ID_SOUND_V1,
      ASSET_ORCHARD_SWAP_CIRCUIT_ID_PRE_CUTOVER,
      ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_SOUND_V1,
      ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_PRE_CUTOVER,
    ],
  ]) {
    const swapOk = verifyAssetOrchardSwapActionJson({ ...baseSwap, circuit_id: expectedSwap }, ctx);
    assert.equal(swapOk.circuit_id, expectedSwap, `${label}: swap circuit_id`);
    assert.throws(
      () => verifyAssetOrchardSwapActionJson({ ...baseSwap, circuit_id: wrongSwap }, ctx),
      /circuit_id mismatch/,
      `${label}: wrong swap circuit_id must fail`,
    );

    const egressOk = verifyAssetOrchardPrivateEgressJson(
      { ...baseEgress, payload: { ...baseEgress.payload, circuit_id: expectedEgress } },
      ctx,
    );
    assert.equal(egressOk.circuit_id, expectedEgress, `${label}: egress circuit_id`);
    assert.throws(
      () => verifyAssetOrchardPrivateEgressJson(
        { ...baseEgress, payload: { ...baseEgress.payload, circuit_id: wrongEgress } },
        ctx,
      ),
      /circuit_id mismatch/,
      `${label}: wrong egress circuit_id must fail`,
    );
  }

  // normalizeLocalProverReadiness surfaces sound_circuits metadata.
  const readiness = normalizeLocalProverReadiness({
    local_only: true,
    ready: true,
    pool_id: ASSET_ORCHARD_POOL_ID,
    circuit_id: 'asset-orchard-swap-v1',
    k: 15,
    params_hash: 'a'.repeat(96),
    vk_hash: 'b'.repeat(96),
    sound_circuits: {...preCutoverCircuits, effective_height: 12, next_height: 11},
  }, {block_height: 10, asset_orchard_sound_circuits_v1_activation_height: 12});
  assert.equal(readiness.sound_circuits.activation_height, 12);
  assert.equal(readiness.sound_circuits.active, false);
  assert.equal(readiness.sound_circuits.swap_circuit_id, ASSET_ORCHARD_SWAP_CIRCUIT_ID_PRE_CUTOVER);

  // normalizeLocalProverReadiness fails closed when sound_circuits reports an error or malformed state.
  const badReadiness = normalizeLocalProverReadiness({
    local_only: true,
    ready: true,
    pool_id: ASSET_ORCHARD_POOL_ID,
    circuit_id: 'asset-orchard-swap-v1',
    k: 15,
    params_hash: 'a'.repeat(96),
    vk_hash: 'b'.repeat(96),
    sound_circuits: {
      effective_height: null,
      next_height: null,
      active_at_next_height: null,
      error: 'InvalidData',
    },
  }, {block_height: 10});
  assert.equal(badReadiness.ready, false);
  assert.equal(badReadiness.sound_circuits, null);
  assert.ok(badReadiness.missing.includes('sound_circuits'));
});

test('Asset-Orchard ingress orchard_delivery binds preflight -> real WASM signing -> submission and fails closed on tampering', async () => {
  const wasmBytes = readFileSync(new URL('../wasm/postfiat_wallet_wasm_bg.wasm', import.meta.url));
  wasm.initSync({ module: wasmBytes });

  const wallet = wasm.wallet_keygen(CHAIN_ID, '22'.repeat(32), 0);
  const issuer = wasm.wallet_keygen(CHAIN_ID, '55'.repeat(32), 0);
  const assetId = 'aa'.repeat(48);
  const amountAtoms = 250000;
  const outputCommitment = '11'.repeat(32);
  const encryptedOutput = '5046414f454e4331' + '22'.repeat(16);
  const commitmentOpening = {
    g_d: '33'.repeat(32),
    pk_d: '44'.repeat(32),
    rho: '55'.repeat(32),
    psi: '66'.repeat(32),
    rcm: '77'.repeat(32),
  };
  const walletNote = {
    output_commitment: outputCommitment,
    commitment_opening: commitmentOpening,
  };

  // Exact pinned SHA3-384 vectors verified against Rust `postfiat_types::asset_orchard_account_delivery`.
  const RUST_VECTOR_WITHOUT_OPENING =
    'e005cb96cc46a2ce6e0ded08ff9f5d9d865a939cc672d9d64badee012689e5e6fadcc0e3fa867dd53ddc8806070e665f';
  const RUST_VECTOR_WITH_OPENING =
    '7d31faa5c249fff59ef79e271fe1cc55dc6df9dbf81ab0a495b46c4f1a0053e9ccf7985291e0c7d781fa8d6aafac5dac';

  assert.equal(ASSET_ORCHARD_DELIVERY_DOMAIN, 'postfiat.account.orchard.delivery.v1');
  assert.equal(ASSET_ORCHARD_DELIVERY_HASH_ALGORITHM, 'SHA3-384');
  assert.equal(
    computeAssetOrchardDeliveryDigest({
      assetId,
      amountAtoms,
      outputCommitment,
      encryptedOutput,
      commitmentOpening: null,
    }),
    RUST_VECTOR_WITHOUT_OPENING,
  );
  assert.equal(
    computeAssetOrchardDeliveryDigest({
      assetId,
      amountAtoms,
      outputCommitment,
      encryptedOutput,
      commitmentOpening: {
        rcm: commitmentOpening.rcm,
        psi: commitmentOpening.psi,
        rho: commitmentOpening.rho,
        pk_d: commitmentOpening.pk_d,
        g_d: commitmentOpening.g_d,
      },
    }),
    RUST_VECTOR_WITH_OPENING,
  );

  // Status height resolution & fail-closed validation.
  assert.deepEqual(
    orchardDepositBindingStateFromStatus({
      block_height: 0,
      orchard_deposit_binding_v1_activation_height: 1,
      orchard_deposit_binding_v1_active: false,
    }),
    {
      specified: true,
      activationHeight: 1,
      blockHeight: 0,
      nextHeight: 1,
      active: false,
      activeAtNextHeight: true,
      deliveryHashAlgorithm: 'SHA3-384',
      rootAccountChain: false,
    },
  );
  assert.deepEqual(
    orchardDepositBindingStateFromStatus({
      block_height: 10,
      orchard_deposit_binding_v1_activation_height: 500,
      orchard_deposit_binding_v1_active: false,
    }),
    {
      specified: true,
      activationHeight: 500,
      blockHeight: 10,
      nextHeight: 11,
      active: false,
      activeAtNextHeight: false,
      deliveryHashAlgorithm: 'SHA3-384',
      rootAccountChain: false,
    },
  );
  // Root-account chain with SHA3-384 requires orchard_delivery even when deposit binding height is unset.
  assert.equal(
    orchardDepositBindingStateFromStatus({
      block_height: 0,
      orchard_delivery_hash: 'SHA3-384',
    }).activeAtNextHeight,
    true,
  );
  // Unsupported SHA-384 root-account hash fails closed explicitly instead of silently computing SHA3-384.
  assert.throws(
    () => orchardDepositBindingStateFromStatus({ block_height: 0, orchard_delivery_hash: 'SHA-384' }),
    /Unsupported orchard_delivery hash algorithm SHA-384/,
  );
  for (const badStatus of [
    { ok: false, orchard_deposit_binding_v1_activation_height: 1 },
    { block_height: 5, orchard_deposit_binding_v1_activation_height: 0 },
    { block_height: 5, orchard_deposit_binding_v1_activation_height: 10, orchard_deposit_binding_v1_active: true },
    { block_height: 10, orchard_deposit_binding_v1_activation_height: 10, orchard_deposit_binding_v1_active: false },
    { orchard_deposit_binding_v1_activation_height: 1 },
    { block_height: 5, orchard_deposit_binding_v1_active: true },
    { orchard_deposit_binding_v1_activation_height: 500, orchard_deposit_binding_v1_active: true, orchard_deposit_binding_v1_active_at_next_height: false },
    { block_height: 5, orchard_delivery_hash: 'SHA-256' },
  ]) {
    assert.throws(() => orchardDepositBindingStateFromStatus(badStatus), Error, JSON.stringify(badStatus));
  }
  // Strict integer parsing rejects fractional / scientific strings without parseInt truncation.
  for (const badAmount of ['1.9', '1e3', '01', 1.5, 0, -5, '9007199254740993']) {
    assert.throws(
      () => computeAssetOrchardDeliveryDigest({
        assetId,
        amountAtoms: badAmount,
        outputCommitment,
        encryptedOutput,
      }),
      /positive safe integer/,
      JSON.stringify(badAmount),
    );
  }

  // Build mock RPC + real WASM TxBuilder.
  const makeBuilder = (quoteMutator = null) => {
    const rpc = {
      async assetFeeQuote(source, operationJson) {
        const op = JSON.parse(operationJson);
        return {
          ok: true,
          result: {
            chain_id: CHAIN_ID,
            genesis_hash: GENESIS_HASH,
            protocol_version: PROTOCOL_VERSION,
            source,
            minimum_fee: 42,
            sequence: 7,
            operation: quoteMutator ? quoteMutator(op) : op,
            sender_meets_reserve_after_fee: true,
          },
        };
      },
    };
    return new TxBuilder(rpc, () => wasm);
  };

  // 1. Active deposit binding + active ingress binding (new-chain genesis tip=0, activation=1):
  //    preflight -> burn op -> quote -> real WASM sign -> payload -> SwapServer submit.
  const activeChainStatus = {
    block_height: 0,
    orchard_deposit_binding_v1_activation_height: 1,
    orchard_deposit_binding_v1_active: false,
    orchard_ingress_binding_v1_activation_height: 1,
    orchard_ingress_binding_v1_active: false,
  };
  const activePreflight = {
    ok: true,
    wallet_address: wallet.address,
    amount_atoms: String(amountAtoms),
    orchard_ingress_binding_v1_activation_height: 1,
    orchard_ingress_binding_v1_active: false,
    orchard_deposit_binding_v1_activation_height: 1,
    orchard_deposit_binding_v1_active: false,
    orchard_deposit_binding_v1_active_at_next_height: true,
    orchard_delivery_required: true,
    orchard_delivery: RUST_VECTOR_WITH_OPENING,
    operation: {
      operation: 'asset_burn',
      orchard_delivery: RUST_VECTOR_WITH_OPENING,
      owner: wallet.address,
      issuer: issuer.address,
      asset_id: assetId,
      amount: amountAtoms,
    },
  };

  const boundBurnOp = buildAssetOrchardIngressBurnOperation({
    preflight: activePreflight,
    walletNote,
    encryptedOutput,
    chainStatus: activeChainStatus,
  });
  assert.deepEqual(boundBurnOp, {
    operation: 'asset_burn',
    orchard_delivery: RUST_VECTOR_WITH_OPENING,
    owner: wallet.address,
    issuer: issuer.address,
    asset_id: assetId,
    amount: amountAtoms,
  });

  const builder = makeBuilder();
  const rawQuote = await builder.quoteAsset(wallet.address, boundBurnOp);
  const { signed: signedBoundBurn } = await builder.signAssetTransaction(wallet.backup_json, wallet.address, {
    reviewedQuote: snapshotQuote(rawQuote),
    operation: boundBurnOp,
  });
  assert.equal(signedBoundBurn.unsigned.operation, 'asset_burn');
  assert.equal(signedBoundBurn.unsigned.orchard_delivery, RUST_VECTOR_WITH_OPENING);
  assert.equal(signedBoundBurn.unsigned.owner, wallet.address);

  // Rogue RPC stripping or tampering with orchard_delivery in quote is rejected BEFORE signing.
  const strippingBuilder = makeBuilder((op) => {
    const { orchard_delivery: _dropped, ...rest } = op;
    return rest;
  });
  const strippedQuote = await strippingBuilder.quoteAsset(wallet.address, boundBurnOp);
  await assert.rejects(
    () => strippingBuilder.signAssetTransaction(wallet.backup_json, wallet.address, {
      reviewedQuote: snapshotQuote(strippedQuote),
      operation: boundBurnOp,
    }),
    /does not match the reviewed action/,
  );

  const boundPayload = buildAssetOrchardIngressPayload({
    signedBurnTransaction: signedBoundBurn,
    assetId,
    amountAtoms,
    walletNote,
    encryptedOutput,
    preflight: activePreflight,
    chainStatus: activeChainStatus,
  });
  assert.equal(boundPayload.burn_transaction.unsigned.orchard_delivery, RUST_VECTOR_WITH_OPENING);
  assert.deepEqual(boundPayload.commitment_opening, commitmentOpening);

  // Verify SwapServer accepts both preflight with valid 5-field commitment_opening and final ingress submit,
  // while still blocking private keys on preflight.
  const posted = [];
  const previousFetch = globalThis.fetch;
  globalThis.fetch = async (url, options) => {
    posted.push({ url, body: JSON.parse(options.body) });
    return {
      ok: true,
      async json() {
        return { ok: true };
      },
    };
  };
  try {
    const server = new SwapServer('http://127.0.0.1:8080');
    await server.getShieldedNavswapPreflight({
      wallet_address: wallet.address,
      asset_id: assetId,
      amount_atoms: amountAtoms,
      output_commitment: outputCommitment,
      encrypted_output: encryptedOutput,
      commitment_opening: commitmentOpening,
    });
    await server.submitShieldedNavswapIngress({
      wallet_address: wallet.address,
      ingress_payload: boundPayload,
    });
    assert.equal(posted.length, 2);
    assert.equal(
      posted[1].body.ingress_payload.burn_transaction.unsigned.orchard_delivery,
      RUST_VECTOR_WITH_OPENING,
    );
    await assert.rejects(
      () => server.getShieldedNavswapPreflight({
        wallet_address: wallet.address,
        asset_id: assetId,
        amount_atoms: amountAtoms,
        output_commitment: outputCommitment,
        encrypted_output: encryptedOutput,
        commitment_opening: { ...commitmentOpening, nk: '99'.repeat(32) },
      }),
      /forbidden private wallet material/,
    );
  } finally {
    globalThis.fetch = previousFetch;
  }

  // 2. Pre-activation (tip=10, activation=500): omits orchard_delivery, and signature differs from bound burn.
  const preActivationStatus = {
    block_height: 10,
    orchard_deposit_binding_v1_activation_height: 500,
    orchard_deposit_binding_v1_active: false,
    orchard_ingress_binding_v1_activation_height: 1,
    orchard_ingress_binding_v1_active: true,
  };
  const legacyBurnOp = buildAssetOrchardIngressBurnOperation({
    owner: wallet.address,
    issuer: issuer.address,
    assetId,
    amountAtoms,
    walletNote,
    encryptedOutput,
    chainStatus: preActivationStatus,
  });
  assert.equal(Object.hasOwn(legacyBurnOp, 'orchard_delivery'), false);
  const legacyQuote = await builder.quoteAsset(wallet.address, legacyBurnOp);
  const { signed: signedLegacyBurn } = await builder.signAssetTransaction(wallet.backup_json, wallet.address, {
    reviewedQuote: snapshotQuote(legacyQuote),
    operation: legacyBurnOp,
  });
  assert.equal(Object.hasOwn(signedLegacyBurn.unsigned, 'orchard_delivery'), false);
  assert.notEqual(signedLegacyBurn.signature_hex, signedBoundBurn.signature_hex);

  // Legacy burn succeeds pre-activation, but FAILS CLOSED once deposit binding is active!
  const legacyPayload = buildAssetOrchardIngressPayload({
    signedBurnTransaction: signedLegacyBurn,
    assetId,
    amountAtoms,
    walletNote,
    encryptedOutput,
    chainStatus: preActivationStatus,
  });
  assert.equal(Object.hasOwn(legacyPayload.burn_transaction.unsigned, 'orchard_delivery'), false);

  assert.throws(
    () => buildAssetOrchardIngressPayload({
      signedBurnTransaction: signedLegacyBurn,
      assetId,
      amountAtoms,
      walletNote,
      encryptedOutput,
      chainStatus: activeChainStatus,
    }),
    /must sign orchard_delivery once orchard_deposit_binding_v1 is active/,
  );

  // Bound burn FAILS CLOSED before activation!
  assert.throws(
    () => buildAssetOrchardIngressPayload({
      signedBurnTransaction: signedBoundBurn,
      assetId,
      amountAtoms,
      walletNote,
      encryptedOutput,
      chainStatus: preActivationStatus,
    }),
    /must not sign orchard_delivery before orchard_deposit_binding_v1 activates/,
  );

  // Tampered preflight digest FAILS CLOSED before signing!
  assert.throws(
    () => buildAssetOrchardIngressBurnOperation({
      preflight: {
        ...activePreflight,
        orchard_delivery: 'ee'.repeat(48),
        operation: { ...activePreflight.operation, orchard_delivery: 'ee'.repeat(48) },
      },
      walletNote,
      encryptedOutput,
      chainStatus: activeChainStatus,
    }),
    /does not match the locally computed delivery digest/,
  );

  // Wallet MUST NOT produce a signable unbound burn when no binding status source was provided.
  assert.throws(
    () => buildAssetOrchardIngressBurnOperation({
      owner: wallet.address,
      issuer: issuer.address,
      assetId,
      amountAtoms,
    }),
    /requires chainStatus, preflight, privateReadiness, or orchardDepositBindingActivationHeight/,
  );

  // Explicit blockHeight at activation boundary (499 -> next 500 >= 500) rejects a stale
  // preflight active_at_next_height=false instead of silently returning an unbound burn.
  assert.throws(
    () => buildAssetOrchardIngressBurnOperation({
      preflight: {
        ok: true,
        wallet_address: wallet.address,
        amount_atoms: String(amountAtoms),
        orchard_deposit_binding_v1_activation_height: 500,
        orchard_deposit_binding_v1_active: false,
        orchard_deposit_binding_v1_active_at_next_height: false,
        operation: {
          operation: 'asset_burn',
          owner: wallet.address,
          issuer: issuer.address,
          asset_id: assetId,
          amount: amountAtoms,
        },
      },
      walletNote,
      encryptedOutput,
      blockHeight: 499,
    }),
    /disagrees with explicit blockHeight/,
  );

  // Wallet MUST NOT blindly copy an unverified preflight.orchard_delivery without walletNote + encryptedOutput.
  assert.throws(
    () => buildAssetOrchardIngressBurnOperation({
      preflight: activePreflight,
      chainStatus: activeChainStatus,
    }),
    /requires walletNote and encryptedOutput to compute orchard_delivery before signing/,
  );

  // Wallet supports note-less preflight (operation: null, burn_parameters populated) and projects 5 fields
  // from walletNote.note containing ordinary extra metadata (matching buildAssetOrchardIngressPayload).
  const burnFromNoteLessPreflight = buildAssetOrchardIngressBurnOperation({
    preflight: {
      ok: true,
      status: 'delivery_binding_required',
      wallet_address: wallet.address,
      amount_atoms: String(amountAtoms),
      operation: null,
      burn_parameters: {
        owner: wallet.address,
        issuer: issuer.address,
        asset_id: assetId,
        amount: amountAtoms,
      },
      orchard_ingress_binding_v1_activation_height: 1,
      orchard_deposit_binding_v1_activation_height: 1,
      orchard_deposit_binding_v1_active_at_next_height: true,
      orchard_delivery_required: true,
      orchard_delivery: null,
    },
    walletNote: {
      output_commitment: outputCommitment,
      note: { ...commitmentOpening, diversifier: '88'.repeat(11), amount: amountAtoms },
    },
    encryptedOutput,
    chainStatus: activeChainStatus,
  });
  assert.equal(burnFromNoteLessPreflight.orchard_delivery, RUST_VECTOR_WITH_OPENING);

  // Mixed-version node status omitting orchard_deposit_binding_v1_activation_height (including
  // partial status with only orchard_deposit_binding_v1_active=false) MUST fail closed in the
  // burn builder instead of building an unbound asset_burn.
  for (const partialStatus of [
    {
      block_height: 10,
      orchard_ingress_binding_v1_activation_height: 1,
      orchard_ingress_binding_v1_active: true,
    },
    {
      block_height: 499,
      orchard_deposit_binding_v1_active: false,
    },
  ]) {
    assert.throws(
      () => buildAssetOrchardIngressBurnOperation({
        owner: wallet.address,
        issuer: issuer.address,
        assetId,
        amountAtoms,
        walletNote,
        encryptedOutput,
        chainStatus: partialStatus,
      }),
      /requires chainStatus, preflight, privateReadiness, or orchardDepositBindingActivationHeight/,
    );
  }

  // Explicit unset deposit-binding attestation builds an unbound burn and rejects a bound burn.
  const explicitlyUnsetStatus = {
    block_height: 10,
    orchard_ingress_binding_v1_activation_height: 1,
    orchard_ingress_binding_v1_active: true,
    orchard_deposit_binding_v1_activation_height: null,
    orchard_deposit_binding_v1_active: false,
  };
  const explicitlyUnsetBurn = buildAssetOrchardIngressBurnOperation({
    owner: wallet.address,
    issuer: issuer.address,
    assetId,
    amountAtoms,
    walletNote,
    encryptedOutput,
    chainStatus: explicitlyUnsetStatus,
  });
  assert.equal(Object.hasOwn(explicitlyUnsetBurn, 'orchard_delivery'), false);
  assert.throws(
    () => buildAssetOrchardIngressPayload({
      signedBurnTransaction: signedBoundBurn,
      assetId,
      amountAtoms,
      walletNote,
      encryptedOutput,
      chainStatus: explicitlyUnsetStatus,
    }),
    /must not sign orchard_delivery before orchard_deposit_binding_v1 activates/,
  );

  // Tampered signed burn orchard_delivery or swapped output_commitment FAILS CLOSED before submission!
  const tamperedBurn = structuredClone(signedBoundBurn);
  tamperedBurn.unsigned.orchard_delivery = 'de'.repeat(48);
  assert.throws(
    () => buildAssetOrchardIngressPayload({
      signedBurnTransaction: tamperedBurn,
      assetId,
      amountAtoms,
      walletNote,
      encryptedOutput,
      chainStatus: activeChainStatus,
    }),
    /does not match the ingress payload delivery digest/,
  );
  assert.throws(
    () => buildAssetOrchardIngressPayload({
      signedBurnTransaction: signedBoundBurn,
      assetId,
      amountAtoms,
      walletNote: { ...walletNote, output_commitment: '99'.repeat(32) },
      encryptedOutput,
      chainStatus: activeChainStatus,
    }),
    /does not match the ingress payload delivery digest/,
  );
});
