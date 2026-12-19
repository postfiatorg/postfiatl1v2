'use strict';

const { OPEN_PATH, INFO_PATH } = require('./native-session');
const { LEGACY_ROUTES } = require('./legacy-shielded-certification');
const roundtrip = require('./a666-roundtrip');

const PUBLIC = 'public-read';
const OPERATOR = 'operator-auth';
const PRINCIPAL = 'principal-scoped';

// The handler is part of the grant. A static-file grant must never reach an API.
const routes = [];
function register(method, access, handler, ...patterns) {
    for (const pattern of patterns) routes.push({ method, access, handler, pattern });
}

for (const method of ['GET', 'HEAD']) {
    register(method, PUBLIC, 'static', '/', '/index.html', '/favicon.ico', /^\/assets\/[A-Za-z0-9_.-]+$/);
}
register('GET', PUBLIC, 'health', '/healthz');
register('GET', PUBLIC, 'native', INFO_PATH);
register('HEAD', PUBLIC, 'native', INFO_PATH);
register('POST', PUBLIC, 'native', OPEN_PATH); // signed bootstrap, checked by openSession
register('GET', PUBLIC, 'local', '/api/bridge/local-session'); // direct loopback bootstrap only
register('POST', PRINCIPAL, 'private', /^\/api\/private\/v1\/(snapshot|submit|receipt)$/);
register('POST', PRINCIPAL, 'pq', /^\/api\/private\/v1\/pq\/(snapshot|submit|receipt|page|authorize)$/);
register('GET', PUBLIC, 'api',
    '/api/navswap/capabilities', '/api/bridge/readiness', '/api/bridge/withdrawals/readiness',
    '/api/pnok-fix/readiness', '/api/shielded-nav-swap/status', '/api/shielded-nav-swap/prover-readiness',
    /^\/api\/navcoin\/[A-Za-z0-9][A-Za-z0-9._-]{0,63}\/(market-data|export-readiness|return-readiness)$/);
register('POST', PUBLIC, 'api',
    '/api/shielded-nav-swap/quote', '/api/shielded-nav-swap/preflight',
    '/api/navswap/planner-inputs', '/api/navswap/quotes', '/api/navswap/readiness',
    '/api/navswap/actions/prepare', '/api/navswap/actions/prepare-batch');
register('GET', PRINCIPAL, 'api',
    '/api/bridge/jobs', '/api/bridge/withdrawals', '/api/navswap/runs',
    /^\/api\/bridge\/jobs\/0x[0-9a-fA-F]{64}$/,
    /^\/api\/bridge\/withdrawals\/[0-9a-fA-F]{64}$/,
    /^\/api\/pnok-fix\/jobs\/0x[0-9a-fA-F]{64}$/,
    /^\/api\/navcoin\/[A-Za-z0-9][A-Za-z0-9._-]{0,63}\/(export-jobs|return-jobs)(\/0x[0-9a-f]{64})?$/,
    /^\/api\/navswap\/runs\/[A-Za-z0-9._-]+(\/(events|receipts|stream))?$/);
register('POST', PRINCIPAL, 'api',
    '/api/bridge/jobs', '/api/bridge/withdrawals', /^\/api\/bridge\/withdrawals\/[0-9a-f]{64}\/retry$/,
    /^\/api\/navcoin\/[A-Za-z0-9][A-Za-z0-9._-]{0,63}\/(export-jobs|return-jobs)$/,
    '/api/pnok-fix/jobs', '/api/navswap/runs', '/api/navswap/devnet-fund-pfusdc', '/api/navswap/atomic-templates');
register('GET', OPERATOR, 'api',
    roundtrip.STATUS_PATH, '/api/pftl-private-swap/readiness',
    /^\/api\/pftl-private-swap\/jobs\/[A-Za-z0-9._:-]+$/,
    '/api/shielded-nav-swap/balances', '/api/shielded-nav-swap/note-capability');
register('POST', OPERATOR, 'api',
    roundtrip.START_PATH, '/api/bridge/relay', '/api/pnok-fix/test-restore-jobs',
    '/api/pftl-private-swap/quotes', '/api/pftl-private-swap/jobs', ...LEGACY_ROUTES);

function httpPolicy(method, pathname) {
    const matches = routes.filter(({ pattern }) => typeof pattern === 'string'
        ? pattern === pathname : pattern.test(pathname));
    if (matches.length) {
        if (method === 'OPTIONS' && matches.some(route => route.handler === 'api')) {
            return { access: PUBLIC, handler: 'preflight' };
        }
        return matches.find(route => route.method === method) || { denied: 405 };
    }
    return { denied: 404 };
}

function httpRequestRequiresAuth(method, pathname) {
    return httpPolicy(method, pathname).access !== PUBLIC;
}

const PUBLIC_READ_RPC_METHODS = new Set([
    'status',
    'fee',
    'validators',
    'server_info',
    'account',
    'account_assets',
    'account_lines',
    'account_offers',
    'account_tx',
    'asset_info',
    'fx_fix_list',
    'fx_fix_info',
    'fx_fix_reservation_info',
    'asset_orchard_action_status',
    'private_readiness',
    'private_pool_snapshot',
    'private_pool_page',
    'asset_orchard_private_egress_binding',
    'external_lane_info',
    'fx_fix_quote',
    'vault_bridge_route',
    'vault_bridge_status',
    'navcoin_bridge_routes',
    'navcoin_bridge_supply_status',
    'nav_reserve_proof_status',
    'escrow_info',
    'offer_info',
    'owned_objects',
    'owned_recovery_capabilities',
    'owned_certificate',
    'owned_recovery_status',
    'owned_fence_status',
    'fastpay_recovery_committee',
    'blocks',
    'receipt',
    'mempool',
    'transfer_fee_quote',
    'asset_fee_quote',
    'escrow_fee_quote',
    'nft_fee_quote',
    'offer_fee_quote',
    'atomic_swap_fee_quote',
]);

const rpcMethods = new Map([...PUBLIC_READ_RPC_METHODS].map(method => [method, PUBLIC]));
for (const method of [
    'wallet_subscribe', 'wallet_unsubscribe',
    'mempool_submit_signed_transfer', 'mempool_submit_signed_transfer_finality',
    'mempool_submit_signed_payment_v2', 'mempool_submit_signed_payment_v2_finality',
    'mempool_submit_signed_asset_transaction', 'mempool_submit_signed_asset_transaction_finality',
    'mempool_submit_signed_offer_transaction', 'mempool_submit_signed_offer_transaction_finality',
    'mempool_submit_signed_escrow_transaction', 'mempool_submit_signed_escrow_transaction_finality',
    'mempool_submit_signed_nft_transaction', 'mempool_submit_signed_nft_transaction_finality',
    'mempool_submit_fastlane_primary',
    'mempool_submit_fastlane_primary_finality', 'mempool_submit_signed_atomic_swap_transaction',
    'mempool_submit_signed_atomic_swap_transaction_finality', 'atomic_settlement_template',
    'owned_sign', 'owned_sign_v3', 'owned_apply', 'owned_apply_v3', 'owned_cancel_attest_v3',
    'owned_unwrap_sign', 'owned_unwrap_sign_v3', 'owned_unwrap_apply', 'owned_unwrap_apply_v3',
    'private_action_submit', 'private_pool_market',
    'ledger', 'tx', 'receipts', 'book_offers', 'issuer_assets', 'account_escrows', 'account_nfts',
    'issuer_nfts', 'nft_info', 'account_bridge_holds', 'asset_bridge_holds', 'bridge_status',
    'navcoin_bridge_claims', 'navcoin_bridge_packet', 'navcoin_bridge_receipt_replay',
    'fastpay_fee_quote', 'fastswap_capabilities', 'fastswap_status', 'fastswap_objects',
    'fastswap_effects', 'fastswap_policy', 'fastswap_votes', 'fastswap_checkpoint_status',
    'fastswap_preview', 'mempool_status', 'pftl_uniswap_receipt', 'pfusdc_ingress_preflight',
]) rpcMethods.set(method, PRINCIPAL);
for (const method of [
    'private_action_receipt', 'private_account_lines', 'private_pool_receipts', 'pfusdc_egress_witness',
    'archive_window', 'batch_archive', 'block_attendance', 'block_vote_records',
    'account_tx_index_status', 'market_ops_status', 'metrics', 'manifests',
    'shield_turnstile', 'orchard_pool_report', 'account_tx_history', 'asset_orchard_pricing_claim',
    'verify_blocks', 'verify_state', 'verify_bridge', 'verify_mempool', 'verify_shielded', 'yolo_target_receipt',
]) rpcMethods.set(method, OPERATOR);

const rpcPolicy = method => rpcMethods.get(method);
const rpcRequestRequiresAuth = method => rpcPolicy(method) !== PUBLIC;

// Ownership is metadata on the durable record, never a client-provided account,
// request body field or part of the economic job ID. Unbound legacy records are
// available only to the designated operator or internal (non-HTTP) workers.
function canAccess(record, scope) {
    if (!record) return false;
    if (record.proxy_principal === undefined) return !scope || scope.operator === true;
    return !!scope?.principal && record.proxy_principal === scope.principal;
}

function requireAccess(record, scope) {
    if (record && !canAccess(record, scope)) {
        throw Object.assign(new Error('Forbidden'), { code: 'proxy_forbidden' });
    }
}

module.exports = {
    PUBLIC, OPERATOR, PRINCIPAL, PUBLIC_READ_RPC_METHODS,
    httpPolicy, httpRequestRequiresAuth, rpcPolicy, rpcRequestRequiresAuth, canAccess, requireAccess,
};
