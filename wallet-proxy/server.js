#!/usr/bin/env node
// WebSocket-to-TCP proxy for PostFiat L1 RPC.
// Bridges browser WebSocket connections to the raw TCP JSON-RPC server.

const {
    PUBLIC, OPERATOR, PUBLIC_READ_RPC_METHODS, httpPolicy, httpRequestRequiresAuth,
    rpcPolicy, rpcRequestRequiresAuth,
} = require('./authorization');
const { createPool, minuteBudget, boundedRead } = require('./admission');
const net = require('net');
const http = require('http');
const crypto = require('crypto');
const zlib = require('zlib');
const fs = require('fs');
const os = require('os');
const path = require('path');
const { execFile, execFileSync, spawn } = require('child_process');
const { promisify } = require('util');
const { WebSocket, WebSocketServer } = require('ws');
const atomicNavswapModule = require('./navswap-atomic');
const { FastpayCertificateOutbox } = require('./fastpay-certificate-outbox');
const {
    OPEN_PATH: NATIVE_SESSION_OPEN_PATH, createNativeSessions,
} = require('./native-session');
const { createPrivateActions } = require('./private-actions');
const { PUBLIC_READ_CACHE_METHODS, createPublicReadCache } = require('./public-read-cache');
const { parseJsonWithBigInts, stringifyJsonWithBigInts } = require('./json-exact');
const {
    handleRetiredLegacyRoute,
    legacyShieldedCertificationEnabled,
    legacyShieldedCertificationStartup,
} = require('./legacy-shielded-certification');

// Fail fast on an invalid WALLET_PROXY_LEGACY_SHIELDED_CERTIFICATION value.
legacyShieldedCertificationEnabled();

const execFileAsync = promisify(execFile);

function compactFastpayVoteRequest(request) {
    if (![
        'owned_sign',
        'owned_unwrap_sign',
        'owned_sign_v3',
        'owned_unwrap_sign_v3',
        'owned_cancel_attest_v3',
    ].includes(request?.method)) return request;
    const orderJson = request?.params?.order_json;
    if (typeof orderJson !== 'string' || orderJson.length === 0) return request;
    const compressed = zlib.gzipSync(Buffer.from(orderJson, 'utf8'), { level: 1 }).toString('base64');
    if (compressed.length >= Buffer.byteLength(orderJson, 'utf8')) return request;
    const params = { ...request.params, order_json_gzip_base64: compressed };
    delete params.order_json;
    const compact = { ...request, params };
    if (process.env.FASTPAY_TRAFFIC_LOG === '1') {
        compact[require('./fastpay-traffic').originalOrder] = orderJson;
    }
    return compact;
}

// On/off settings. The whole trimmed token must be true/false (any case) or
// 1/0; an unset or empty variable keeps the default; anything else refuses to
// start, so ENABLE_X=0, =off or =no never silently keeps a feature on and
// FASTPAY_REQUIRE_PRIMARY_SUCCESS=1 or =yes never silently leaves it off.
function parseBooleanEnv(name, fallback) {
    const raw = process.env[name];
    if (raw === undefined || String(raw).trim() === '') return fallback;
    const token = String(raw).trim().toLowerCase();
    if (token === 'true' || token === '1') return true;
    if (token === 'false' || token === '0') return false;
    throw new Error(`${name} must be true or false`);
}

const RPC_HOST = process.env.RPC_HOST || '127.0.0.1';
const RPC_PORT = parseBoundedIntegerEnv('RPC_PORT', 27650, 1, 65_535);
const LISTEN_PORT = parseBoundedIntegerEnv('LISTEN_PORT', 8080, 0, 65_535);
const LISTEN_HOST = parseListenHost(process.env.LISTEN_HOST);
// Client ids are bounded below rpc-serve's 256-byte id limit.
const PROXY_MAX_CLIENT_ID_BYTES = 192;
const explicitOrigins = process.env.ALLOWED_ORIGINS !== undefined;
const ALLOWED_ORIGINS = (process.env.ALLOWED_ORIGINS
    ?? 'http://127.0.0.1:5173,http://localhost:5173')
    .split(',')
    .map((origin) => origin.trim())
    .filter(Boolean);
const WALLET_PROXY_API_TOKEN = (process.env.WALLET_PROXY_API_TOKEN || '').trim();
const WALLET_PROXY_API_TOKENS = parseProxyApiTokens(
    WALLET_PROXY_API_TOKEN,
    process.env.WALLET_PROXY_API_TOKENS_JSON,
    process.env.WALLET_PROXY_API_TOKENS_FILE,
);
const operatorPrincipal = (process.env.WALLET_PROXY_OPERATOR_PRINCIPAL || '').trim()
    || (WALLET_PROXY_API_TOKENS.size === 1 ? WALLET_PROXY_API_TOKENS.keys().next().value : null);
if (operatorPrincipal && !WALLET_PROXY_API_TOKENS.has(operatorPrincipal)) {
    throw new Error('WALLET_PROXY_OPERATOR_PRINCIPAL must name a configured proxy principal');
}
const WALLET_PROXY_LOCAL_SESSION_PRINCIPAL = (
    process.env.WALLET_PROXY_LOCAL_SESSION_PRINCIPAL || ''
).trim();
const WALLET_STATIC_DIR = path.resolve(
    process.env.WALLET_STATIC_DIR || path.join(__dirname, '..', 'wallet-web', 'dist'),
);
const WALLET_CSP = "default-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'; script-src 'self' 'wasm-unsafe-eval'; object-src 'none'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self' wss: ws://127.0.0.1:8080 ws://localhost:8080 http://127.0.0.1:8789 http://localhost:8789;";
const DEFAULT_RPC_FLEET = [
    'validator-0=127.0.0.1:27650',
    'validator-1=127.0.0.1:27651',
    'validator-2=127.0.0.1:27652',
    'validator-3=127.0.0.1:27653',
    'validator-4=127.0.0.1:27654',
    'validator-5=127.0.0.1:27655',
].join(',');
const RPC_FLEET_CONFIGURED = typeof process.env.RPC_FLEET === 'string' && process.env.RPC_FLEET.trim().length > 0;
const RPC_FLEET = parseRpcFleet(RPC_FLEET_CONFIGURED ? process.env.RPC_FLEET : DEFAULT_RPC_FLEET);

function parseListenHost(value) {
    const host = (value || '127.0.0.1').trim();
    if (net.isIP(host) === 0) {
        throw new Error('LISTEN_HOST must be an explicit IPv4 or IPv6 address');
    }
    return host;
}

function isLoopbackHost(host) {
    return host === '127.0.0.1' || host === '::1';
}

function isTrustedProxyPeer(req, trustedProxyIps = TRUSTED_PROXY_IPS) {
    const peerIp = normalizedRemoteIp(req?.socket);
    return Boolean(trustedProxyIps && trustedProxyIps.size > 0 && trustedProxyIps.has(peerIp));
}

function requestHostForOriginCheck(req, trustedProxyIps = TRUSTED_PROXY_IPS) {
    if (isTrustedProxyPeer(req, trustedProxyIps)) {
        const rawForwardedHost = req?.headers?.['x-forwarded-host'];
        if (rawForwardedHost !== undefined && rawForwardedHost !== null) {
            // Require a single unambiguous forwarded authority; reject comma-
            // separated lists or duplicate headers where a client-supplied hop
            // could precede the proxy's value.
            if (Array.isArray(rawForwardedHost)) return '';
            const trimmed = String(rawForwardedHost).trim();
            if (trimmed.includes(',')) return '';
            if (trimmed) return trimmed;
        }
    }
    return String(req?.headers?.host || '').trim();
}

function websocketOriginAllowed(req, trustedProxyIps = TRUSTED_PROXY_IPS) {
    const origin = String(req?.headers?.origin || '').trim();
    if (explicitOrigins) return !!origin && ALLOWED_ORIGINS.includes(origin);
    if (!origin || ALLOWED_ORIGINS.includes(origin)) return true;

    // Reverse proxies retain the browser-facing Host (or provide
    // X-Forwarded-Host when the direct peer is in TRUSTED_PROXY_IPS).
    // Accept that exact same origin so SSH tunnels and localhost aliases do
    // not require an ever-growing static allowlist. Untrusted peers cannot
    // spoof X-Forwarded-Host, and any different host remains forbidden.
    const requestHost = requestHostForOriginCheck(req, trustedProxyIps);
    if (!requestHost) return false;
    try {
        const parsed = new URL(origin);
        return (parsed.protocol === 'https:' || parsed.protocol === 'http:')
            && parsed.host.toLowerCase() === requestHost.toLowerCase();
    } catch (_) {
        return false;
    }
}

function parseProxyApiTokens(singleToken, tokensJson, tokensFile) {
    const single = String(singleToken || '').trim();
    const inlineJson = String(tokensJson || '').trim();
    const filePath = String(tokensFile || '').trim();
    const configuredSources = [single, inlineJson, filePath].filter(Boolean).length;
    if (configuredSources > 1) {
        throw new Error(
            'configure exactly one wallet proxy token source: single token, JSON, or token file',
        );
    }
    let encoded = inlineJson;
    if (filePath) {
        const stat = fs.statSync(filePath);
        if (!stat.isFile() || stat.size === 0 || stat.size > 64 * 1024) {
            throw new Error('WALLET_PROXY_API_TOKENS_FILE must be a nonempty regular file no larger than 64 KiB');
        }
        encoded = fs.readFileSync(filePath, 'utf8').trim();
    }
    let entries = [];
    if (encoded) {
        let parsed;
        try {
            parsed = JSON.parse(encoded);
        } catch (_) {
            throw new Error('WALLET_PROXY_API_TOKENS_JSON must be a JSON object');
        }
        if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
            throw new Error('WALLET_PROXY_API_TOKENS_JSON must be a JSON object');
        }
        entries = Object.entries(parsed);
    } else if (single) {
        entries = [['default', single]];
    }
    const principals = new Map();
    const tokenValues = new Set();
    for (const [rawPrincipal, rawToken] of entries) {
        const principal = String(rawPrincipal || '').trim();
        const token = String(rawToken || '').trim();
        if (!/^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/.test(principal)) {
            throw new Error('wallet proxy principal IDs must be 1-64 safe characters');
        }
        if (Buffer.byteLength(token, 'utf8') < 32) {
            throw new Error(`wallet proxy token for principal ${principal} must contain at least 32 bytes`);
        }
        if (tokenValues.has(token)) {
            throw new Error('wallet proxy tokens must be unique per principal');
        }
        principals.set(principal, token);
        tokenValues.add(token);
    }
    return principals;
}

function validateProxyExposureConfig(host, allowedOrigins, apiTokens) {
    const tokenCount = apiTokens instanceof Map
        ? apiTokens.size
        : (String(apiTokens || '').trim() ? 1 : 0);
    if (!(apiTokens instanceof Map) && tokenCount > 0
        && Buffer.byteLength(String(apiTokens), 'utf8') < 32) {
        throw new Error('WALLET_PROXY_API_TOKEN must contain at least 32 bytes');
    }
    if (!isLoopbackHost(host) && (tokenCount === 0 || allowedOrigins.length === 0)) {
        throw new Error(
            'non-loopback LISTEN_HOST requires wallet proxy API tokens and an explicit ALLOWED_ORIGINS allowlist',
        );
    }
}

validateProxyExposureConfig(LISTEN_HOST, explicitOrigins ? ALLOWED_ORIGINS : [], WALLET_PROXY_API_TOKENS);

function validateLocalSessionConfig(
    host,
    principal,
    apiTokens,
) {
    if (!principal) return;
    if (!isLoopbackHost(host)) {
        throw new Error('automatic wallet proxy local sessions require a loopback LISTEN_HOST');
    }
    if (!apiTokens.has(principal)) {
        throw new Error(
            `WALLET_PROXY_LOCAL_SESSION_PRINCIPAL is not present in the configured token map: ${principal}`,
        );
    }
}

validateLocalSessionConfig(
    LISTEN_HOST,
    WALLET_PROXY_LOCAL_SESSION_PRINCIPAL,
    WALLET_PROXY_API_TOKENS,
);

function isLoopbackRemoteAddress(address) {
    const normalized = String(address || '').toLowerCase();
    return normalized === '127.0.0.1'
        || normalized === '::1'
        || normalized === '::ffff:127.0.0.1';
}

function localSessionAuthorityValueAllowed(authorityValue) {
    const authority = String(authorityValue || '').trim().toLowerCase();
    if (!authority) return false;
    try {
        const hostname = new URL(`http://${authority}`).hostname.toLowerCase();
        if (hostname === 'localhost' || hostname === '127.0.0.1' || hostname === '[::1]') {
            return true;
        }
    } catch (_) {
        return false;
    }
    return ALLOWED_ORIGINS.some((origin) => {
        try {
            return new URL(origin).host.toLowerCase() === authority;
        } catch (_) {
            return false;
        }
    });
}

const LOCAL_SESSION_FORBIDDEN_PROXY_HEADERS = new Set([
    'x-forwarded-for',
    'x-forwarded-host',
    'x-forwarded-proto',
    'forwarded',
    'x-real-ip',
    'via',
]);

function requestHasProxyHeaders(req) {
    const headers = req?.headers;
    if (!headers || typeof headers !== 'object') return false;
    for (const [name, value] of Object.entries(headers)) {
        if (!LOCAL_SESSION_FORBIDDEN_PROXY_HEADERS.has(String(name).toLowerCase())) continue;
        if (value !== undefined && value !== null) return true;
    }
    return false;
}

function localSessionAuthorityAllowed(req) {
    const host = String(req?.headers?.host || '').trim();
    return localSessionAuthorityValueAllowed(host);
}

function localSessionRequestAllowed(req) {
    if (!WALLET_PROXY_LOCAL_SESSION_PRINCIPAL || !isLoopbackHost(LISTEN_HOST)) return false;
    if (!isLoopbackRemoteAddress(req?.socket?.remoteAddress)) return false;
    // Reject requests carrying standard reverse-proxy forwarding headers even
    // over loopback, complementing edge-level denies (e.g. Caddyfile.production)
    // and operator deployment isolation.
    if (requestHasProxyHeaders(req)) return false;
    if (!localSessionAuthorityAllowed(req)) return false;
    // Fetch Metadata is supplied by browsers and complements the loopback-only
    // peer check, proxy-header rejection, and exact authority binding above.
    return String(req?.headers?.['sec-fetch-site'] || '').toLowerCase() === 'same-origin';
}

function handleLocalSessionRequest(req, res, url) {
    if (req.method !== 'GET' || url.pathname !== '/api/bridge/local-session') return false;
    if (!localSessionRequestAllowed(req)) {
        res.writeHead(403, {
            'Content-Type': 'application/json',
            'Cache-Control': 'no-store',
        });
        res.end(JSON.stringify({
            ok: false,
            schema: 'postfiat-local-wallet-session-v1',
            code: 'local_session_forbidden',
        }));
        return true;
    }
    res.writeHead(200, {
        'Content-Type': 'application/json',
        'Cache-Control': 'no-store',
    });
    res.end(JSON.stringify({
        ok: true,
        schema: 'postfiat-local-wallet-session-v1',
        principal: WALLET_PROXY_LOCAL_SESSION_PRINCIPAL,
        token: WALLET_PROXY_API_TOKENS.get(WALLET_PROXY_LOCAL_SESSION_PRINCIPAL),
    }));
    return true;
}

function tokenDigest(token) {
    return crypto.createHash('sha256').update(token, 'utf8').digest();
}

const proxyTokenDigests = Array.from(WALLET_PROXY_API_TOKENS, ([principal, token]) => [principal, tokenDigest(token)]);

function authenticateProxyToken(candidate) {
    if (typeof candidate !== 'string' || !candidate || Buffer.byteLength(candidate) > 4096) return null;
    const digest = tokenDigest(candidate);
    let authenticatedPrincipal = null;
    // Always compare fixed-size digests against every configured principal.
    for (const [principal, expected] of proxyTokenDigests) {
        if (crypto.timingSafeEqual(digest, expected)) authenticatedPrincipal = principal;
    }
    return authenticatedPrincipal;
}

function requestBearerToken(req) {
    const authorization = String(req?.headers?.authorization || '');
    const match = authorization.match(/^Bearer ([^\s]+)$/);
    return match ? match[1] : '';
}

// Native sessions supply an install principal. They cannot become the operator.
function credentialAuthentication(candidate, requestOrigin) {
    if (typeof candidate !== 'string') return { principal: null, failure: null };
    if (nativeSessions.isNativeToken(candidate)) {
        return nativeSessions.authenticate(candidate, String(requestOrigin || '').trim());
    }
    return { principal: authenticateProxyToken(candidate), failure: null };
}

function httpMutationAuthentication(req) {
    return credentialAuthentication(requestBearerToken(req), req?.headers?.origin);
}

function httpMutationPrincipal(req) {
    return httpMutationAuthentication(req).principal;
}

function queryCarriesCredential(url) {
    if (nativeSessions.queryCarriesToken(url)) return true;
    for (const [key, value] of url.searchParams) {
        if (['token', 'proxy_auth_token', 'access_token', 'authorization'].includes(key.toLowerCase())) return true;
        if (authenticateProxyToken(value) !== null) return true;
    }
    return false;
}

// Short shared answers for the heavy anonymous private reads (public-read-cache.js).
const publicReadCache = createPublicReadCache();

const REMOVED_PUBLIC_RPC_METHODS = new Set([
    'wallet_sign_owned_transfer',
    'wallet_sign_owned_unwrap',
]);

function rpcRequestAuthentication(request, req = null) {
    return credentialAuthentication(request?.proxy_auth_token, req?.headers?.origin);
}

function walletStaticContentType(filePath) {
    switch (path.extname(filePath)) {
    case '.html': return 'text/html; charset=utf-8';
    case '.js': return 'text/javascript; charset=utf-8';
    case '.css': return 'text/css; charset=utf-8';
    case '.json': return 'application/json; charset=utf-8';
    case '.svg': return 'image/svg+xml';
    case '.png': return 'image/png';
    case '.ico': return 'image/x-icon';
    case '.wasm': return 'application/wasm';
    default: return 'application/octet-stream';
    }
}

function setWalletSecurityHeaders(res) {
    res.setHeader('Content-Security-Policy', WALLET_CSP);
    res.setHeader('X-Content-Type-Options', 'nosniff');
    res.setHeader('X-Frame-Options', 'DENY');
    res.setHeader('Referrer-Policy', 'no-referrer');
    res.setHeader('Permissions-Policy', 'camera=(), geolocation=(), microphone=()');
}

function walletStaticPathAllowed(relativePath) {
    const normalized = relativePath.replaceAll('\\', '/');
    const segments = normalized.split('/');
    if (segments.some((segment) => segment.startsWith('.'))) return false;
    if (
        normalized === '@vite/client'
        || normalized.startsWith('@vite/')
        || normalized.startsWith('@fs/')
        || normalized.startsWith('src/')
        || normalized.startsWith('node_modules/')
        || normalized.endsWith('.map')
    ) {
        return false;
    }
    return true;
}

function walletStaticAssetIsContentHashed(relativePath) {
    return /^assets\/[A-Za-z0-9_.-]+-[A-Za-z0-9_-]{8,}\.[A-Za-z0-9]+$/.test(relativePath);
}

async function serveWalletStatic(req, res, url, staticDir = WALLET_STATIC_DIR) {
    if (!['GET', 'HEAD'].includes(req.method || 'GET')) return false;
    let pathname;
    try {
        pathname = decodeURIComponent(url.pathname);
    } catch (_) {
        return false;
    }
    if (pathname.startsWith('/api/') || pathname === '/rpc') return false;
    const relativePath = pathname === '/' ? 'index.html' : pathname.replace(/^\/+/, '');
    if (!walletStaticPathAllowed(relativePath)) return false;
    const root = path.resolve(staticDir);
    const filePath = path.resolve(root, relativePath);
    if (filePath !== root && !filePath.startsWith(`${root}${path.sep}`)) return false;

    let stat;
    let canonicalRoot;
    let canonicalFile;
    try {
        [canonicalRoot, canonicalFile] = await Promise.all([
            fs.promises.realpath(root),
            fs.promises.realpath(filePath),
        ]);
        if (
            canonicalFile !== canonicalRoot
            && !canonicalFile.startsWith(`${canonicalRoot}${path.sep}`)
        ) {
            return false;
        }
        stat = await fs.promises.stat(canonicalFile);
    } catch (error) {
        if (error?.code === 'ENOENT') return false;
        throw error;
    }
    if (!stat.isFile()) return false;

    setWalletSecurityHeaders(res);
    res.statusCode = 200;
    res.setHeader('Content-Type', walletStaticContentType(filePath));
    res.setHeader(
        'Cache-Control',
        walletStaticAssetIsContentHashed(relativePath)
            ? 'public, max-age=31536000, immutable'
            : 'no-store',
    );
    res.setHeader('Content-Length', stat.size);
    if (req.method === 'HEAD') {
        res.end();
    } else {
        res.end(await fs.promises.readFile(canonicalFile));
    }
    return true;
}

// Capability injection: the wallet-facing proxy narrows the upstream WAN RPC
// surface to finality submits plus controlled-devnet FastPay broadcasts. Keep
// the exposed rate limits aligned with the upstream validator RPC limit;
// overstating them makes wallet/tooling latency runs fail with server-side
// rate-limit errors after clients have already trusted server_info.
const INJECT_RPC_CAPS = parseBooleanEnv('INJECT_RPC_CAPS', true);
const RPC_CAPS = {
    read_only: false,
    mempool_submit_enabled: false,
    mempool_submit_finality_enabled: true,
    mempool_submit_asset_transaction_finality_enabled: true,
    mempool_submit_escrow_transaction_finality_enabled: true,
    atomic_swap_fee_quote_enabled: true,
    mempool_submit_atomic_swap_finality_enabled: true,
    mempool_submit_atomic_swap_enabled: false,
    fastpay_bridge_enabled: true,
    fastpay_bridge_mode: 'proxy_broadcast_devnet',
    fastpay_owned_apply_broadcast_enabled: true,
    max_mempool_submit_per_peer: 16,
    max_mempool_submit_total: 64,
    mempool_submit_rate_limit_window_secs: 60,
};

const PFUSDC_ASSET_ID = process.env.PFUSDC_ASSET_ID
    || '02c46a36eb0da3516b4d8affea8f4028ad3f36825a3e8f0e009ea9dbbbcfb3c233f6830bd5221fe2717fb6a1a7005d7b';
const VAULT_BRIDGE_RELAY_SCHEMA = 'postfiat-vault-bridge-relay-v1';
const VAULT_BRIDGE_RELAY_SOURCE_RPC_URL = process.env.VAULT_BRIDGE_SOURCE_RPC_URL
    || 'https://ethereum-rpc.publicnode.com';
// Money-destination fields are deliberately absent here. The relay resolves
// chain ID, vault/token addresses and runtime hashes, policy hash, route epoch,
// and route binding from `vault_bridge_route` replicated state for each relay.
// Environment variables are transport configuration, never route authority.
const VAULT_BRIDGE_RELAY_SOURCE_CHAIN_ID = 0;
const VAULT_BRIDGE_RELAY_VAULT_ADDRESS = '';
const VAULT_BRIDGE_RELAY_TOKEN_ADDRESS = '';
const VAULT_BRIDGE_RELAY_POLICY_HASH = '';
const VAULT_BRIDGE_RELAY_DEFAULT_ACCOUNT = process.env.VAULT_BRIDGE_RELAY_ACCOUNT
    || 'pf65c9783ceafc0f519a74195e78cc7909f92429c3';
const VAULT_BRIDGE_RELAY_EXPIRES_AT_HEIGHT = Number.parseInt(
    process.env.VAULT_BRIDGE_RELAY_EXPIRES_AT_HEIGHT || '1000000',
    10,
);
const VAULT_BRIDGE_RECIPIENT_SPONSOR_AMOUNT = Number.parseInt(
    process.env.VAULT_BRIDGE_RECIPIENT_SPONSOR_AMOUNT || '10',
    10,
);
const VAULT_BRIDGE_RECIPIENT_SPONSOR_MIN_AMOUNT_ATOMS = (() => {
    try {
        const value = BigInt(process.env.VAULT_BRIDGE_RECIPIENT_SPONSOR_MIN_AMOUNT_ATOMS || '1000000');
        return value > 0n ? value : 1000000n;
    } catch (_) {
        return 1000000n;
    }
})();
const A651_ASSET_ID = process.env.A651_ASSET_ID
    || 'dcddbf56e7e15f7893d0038e8e0e6089d5a41418dead75353aabb8c016cf626beeb93bc802929f29883c078d910f59d5';
const A652_ASSET_ID = process.env.A652_ASSET_ID || '';
const LEGACY_A651_ETH_TOKEN = '0x1e55EDa7ce0788E8b624456C4d401A33bD83b62e';
const LEGACY_A651_UNISWAP_POOL_ID = '0xabacd0ca774d387525599100a27a3f0e2cfcb5e9694a4d3543c39057447a5a84';
const ETHEREUM_USDC_TOKEN = '0xA0b86991c6218b36c1d19D4A2e9Eb0cE3606eB48';
const NAVSWAP_MAX_LIVE_USD = Number.parseFloat(process.env.NAVSWAP_MAX_LIVE_USD || '100');
const NAVSWAP_CAPABILITIES_SCHEMA = 'postfiat-navswap-capabilities-v1';
const NAVSWAP_QUOTE_SCHEMA = 'postfiat-navswap-quote-v1';
const NAVSWAP_RUN_SCHEMA = 'postfiat-navswap-run-v1';
const NAVSWAP_RUN_STATUS_SCHEMA = 'postfiat-navswap-run-status-v1';
const NAVSWAP_RUN_LIST_SCHEMA = 'postfiat-navswap-run-list-v1';
const NAVSWAP_RUN_EVENTS_SCHEMA = 'postfiat-navswap-run-events-v1';
const NAVSWAP_RUN_RECEIPTS_SCHEMA = 'postfiat-navswap-run-receipts-v1';
const NAVSWAP_RUN_STREAM_SCHEMA = 'postfiat-navswap-run-stream-v1';
const NAVSWAP_RUN_STREAM_EVENT_SCHEMA = 'postfiat-navswap-run-stream-event-v1';
const NAVSWAP_RUN_STORE_SCHEMA = 'postfiat-navswap-run-store-v1';
const NAVSWAP_IDEMPOTENCY_STORE_SCHEMA = 'postfiat-navswap-idempotency-store-v2';
const NAVSWAP_READINESS_SCHEMA = 'postfiat-navswap-readiness-v1';
const NAVSWAP_DEVNET_FUNDING_SCHEMA = 'postfiat-navswap-devnet-funding-v1';
const NAVSWAP_WALLET_ACTION_SCHEMA = 'postfiat-navswap-wallet-action-request-v1';
const NAVSWAP_WALLET_ACTION_PREPARE_SCHEMA = 'postfiat-navswap-wallet-action-prepare-v1';
const NAVSWAP_WALLET_ACTION_BATCH_PREPARE_SCHEMA = 'postfiat-navswap-wallet-action-batch-prepare-v1';
const NAVSWAP_TRANSPARENT_PLANNER_INPUTS_SCHEMA = 'postfiat-navswap-transparent-planner-inputs-v1';
const NAVSWAP_ROUTE_TRUST_CLASSES = new Set(['CONTROLLED', 'OPTIMISTIC', 'TRUSTLESS_FINALITY', 'DISABLED']);
const NAVSWAP_PRIMARY_MINT_ROUTE_FAMILY = 'primary_pftl_mint';
const SHIELDED_NAVSWAP_STATUS_SCHEMA = 'postfiat-shielded-navswap-status-v1';
const SHIELDED_NAVSWAP_PREFLIGHT_SCHEMA = 'postfiat-shielded-navswap-ingress-preflight-v1';
const SHIELDED_NAVSWAP_INGRESS_SCHEMA = 'postfiat-shielded-navswap-ingress-v1';
const SHIELDED_NAVSWAP_QUOTE_SCHEMA = 'postfiat-shielded-navswap-quote-v1';
const SHIELDED_NAVSWAP_SWAP_SCHEMA = 'postfiat-shielded-navswap-swap-v1';
const SHIELDED_NAVSWAP_EGRESS_SCHEMA = 'postfiat-shielded-navswap-egress-v1';
const SHIELDED_NAVSWAP_LIQUIDITY_MODES = new Set([
    'bilateral_rfq',
    'operator_inventory',
    'pool_managed_note',
    'issuer_reserve_source',
]);
const ASSET_ORCHARD_INGRESS_FILE_SCHEMA = 'postfiat-asset-orchard-ingress-file-v2';
const ASSET_ORCHARD_SWAP_ACTION_SCHEMA = 'postfiat-asset-orchard-swap-action-v1';
const ASSET_ORCHARD_PRIVATE_EGRESS_FILE_SCHEMA = 'postfiat-asset-orchard-private-egress-file-v1';
const ASSET_ORCHARD_PRIVATE_EGRESS_ACTION_SCHEMA = 'postfiat-asset-orchard-private-egress-action-v1';
const ASSET_ORCHARD_POOL_ID = 'asset-orchard-v1';
const DEFAULT_ASSET_ORCHARD_LOCAL_SERVICE_URL = 'http://127.0.0.1:8789';
const DEFAULT_ASSET_ORCHARD_LOCAL_SERVICE_READINESS_TIMEOUT_MS = 1500;
const SHIELDED_NAVSWAP_EGRESS_POLICY_ID = process.env.NAVSWAP_SHIELDED_EGRESS_POLICY_ID
    || 'wallet_private_egress_public_exit_v1';
const SHIELDED_ROUND_TIMEOUT_DEFAULT_MS = 2_400_000;
const VAULT_BRIDGE_BUCKET_STATUS_ACTIVE = 'active';
const VAULT_BRIDGE_RECEIPT_STATUS_COUNTED = 'counted';
const VAULT_BRIDGE_ALLOCATION_PURPOSE_SUPPLY = 'vault_bridge_supply';
const VAULT_BRIDGE_ALLOCATION_PURPOSE_NAV_SUBSCRIPTION = 'nav_subscription';
const NAVSWAP_RUN_STORE_DEFAULT_PATH = path.join(
    os.homedir(),
    '.local',
    'share',
    'postfiat',
    'wallet-proxy',
    'navswap-runs.jsonl',
);
const NAVSWAP_IDEMPOTENCY_STORE_DEFAULT_PATH = path.join(
    os.homedir(),
    '.local',
    'share',
    'postfiat',
    'wallet-proxy',
    'navswap-idempotency.jsonl',
);

// S3.1: Limit WS message size to 1 MB (RPC max is 8 MB, but wallet requests are small)
const MAX_WS_MESSAGE_BYTES = 1024 * 1024;
const MAX_WS_OUTBOUND_BUFFERED_BYTES = parseBoundedPositiveIntegerEnv(
    'MAX_WS_OUTBOUND_BUFFERED_BYTES',
    4 * 1024 * 1024,
    64 * 1024 * 1024,
);
const MAX_WS_CONNECTIONS = parseBoundedPositiveIntegerEnv('MAX_WS_CONNECTIONS', 256, 65_536);
const MAX_WS_CONNECTIONS_PER_IP = parseBoundedPositiveIntegerEnv('MAX_WS_CONNECTIONS_PER_IP', 32, 4096);
const WS_HEARTBEAT_INTERVAL_MS = parseBoundedIntegerEnv('WALLET_PROXY_WS_HEARTBEAT_INTERVAL_MS', 30_000, 0, 600_000);
const WS_SHUTDOWN_GRACE_MS = parseBoundedIntegerEnv('WALLET_PROXY_WS_SHUTDOWN_GRACE_MS', 500, 0, 10_000);
const TRUST_PROXY = parseBooleanEnv('TRUST_PROXY', false);
const TRUSTED_PROXY_IPS = parseTrustedProxyIps(TRUST_PROXY, process.env.TRUST_PROXY_IPS);
const MAX_HTTP_BODY_BYTES = parseBoundedPositiveIntegerEnv(
    'WALLET_PROXY_MAX_HTTP_BODY_BYTES',
    16 * 1024 * 1024,
    16 * 1024 * 1024,
);
const MUTATION_RATE_LIMIT = parseBoundedPositiveIntegerEnv(
    'WALLET_PROXY_MUTATION_RATE_LIMIT',
    120,
    100_000,
);
const MUTATION_RATE_WINDOW_MS = parseBoundedPositiveIntegerEnv(
    'WALLET_PROXY_MUTATION_RATE_WINDOW_MS',
    60_000,
    86_400_000,
);
const MUTATION_RATE_MAX_PRINCIPALS = parseBoundedPositiveIntegerEnv(
    'WALLET_PROXY_MUTATION_MAX_PRINCIPALS',
    4096,
    1_000_000,
);
const MUTATION_CONCURRENCY = parseBoundedPositiveIntegerEnv(
    'WALLET_PROXY_MUTATION_CONCURRENCY',
    16,
    4096,
);
// A mutation that finds every slot taken waits for one instead of being
// refused at once: at most this many wait in all. 0 refuses at once.
const MUTATION_QUEUE_LIMIT = parseBoundedIntegerEnv('WALLET_PROXY_MUTATION_QUEUE_LIMIT', 64, 0, 4096);
const MUTATION_QUEUE_WAIT_MS = parseBoundedPositiveIntegerEnv('WALLET_PROXY_MUTATION_QUEUE_WAIT_MS', 10_000, 120_000);
// One principal waits for at most this many, so it can never fill the queue.
const MUTATION_QUEUE_LIMIT_PER_PRINCIPAL = Math.min(MUTATION_CONCURRENCY, Math.max(1, Math.floor(MUTATION_QUEUE_LIMIT / 2)));
const MUTATION_CONCURRENCY_RETRY_AFTER_MS = 100;
// The refusal a waiter gets when its client connection closed; nothing is sent.
const MUTATION_CLIENT_GONE_CODE = 'proxy_client_gone';
const mutationAdmissionByPrincipal = new Map();
const activeMutationAdmissionsByPrincipal = new Map();
const mutationAdmissionWaiters = [];
let lastMutationAdmissionPruneMs = 0;
let mutationAdmissionPrunerTimer = null;
const nativeSessions = createNativeSessions({
    env: process.env,
    caps: {
        mutation_rate_limit: MUTATION_RATE_LIMIT,
        mutation_rate_window_ms: MUTATION_RATE_WINDOW_MS,
        mutation_concurrency: MUTATION_CONCURRENCY,
        max_http_body_bytes: MAX_HTTP_BODY_BYTES,
        max_ws_message_bytes: MAX_WS_MESSAGE_BYTES,
    },
    resolveClientIp: resolveWsClientIp,
});
let activeMutationAdmissions = 0;

function parseBoundedIntegerEnv(name, fallback, minimum, maximum) {
    const raw = process.env[name];
    if (raw === undefined || String(raw).trim() === '') return fallback;
    // Number.parseInt reads only a numeric prefix ("5e3" -> 5, "1.5" -> 1, "10000junk" -> 10000),
    // so the whole trimmed token must be an optionally signed run of decimal digits.
    const token = String(raw).trim();
    const value = /^[+-]?\d+$/.test(token) ? Number.parseInt(token, 10) : Number.NaN;
    if (!Number.isSafeInteger(value) || value < minimum || value > maximum) {
        throw new Error(`${name} must be an integer between ${minimum} and ${maximum}`);
    }
    return value;
}

function parseBoundedPositiveIntegerEnv(name, fallback, maximum) {
    return parseBoundedIntegerEnv(name, fallback, 1, maximum);
}

function boundedHttpBodyLimit(routeLimit) {
    const requested = Number.isSafeInteger(routeLimit) && routeLimit > 0
        ? routeLimit
        : MAX_HTTP_BODY_BYTES;
    return Math.min(requested, MAX_HTTP_BODY_BYTES);
}

function pruneMutationAdmissionByPrincipal(nowMs = Date.now()) {
    lastMutationAdmissionPruneMs = nowMs;
    // Only evict expired windows; never evict unexpired counters so live
    // per-principal rate limits cannot be reset under capacity pressure.
    // Because windows are deleted and reinserted on reset, Map iteration order
    // is ascending by started_at_ms; stop as soon as we hit a live window.
    for (const [key, entry] of mutationAdmissionByPrincipal) {
        if (nowMs - entry.started_at_ms >= MUTATION_RATE_WINDOW_MS) {
            mutationAdmissionByPrincipal.delete(key);
        } else {
            break;
        }
    }
}

function startMutationAdmissionPruner() {
    if (mutationAdmissionPrunerTimer) return;
    const intervalMs = Math.max(1_000, Math.min(MUTATION_RATE_WINDOW_MS, 60_000));
    mutationAdmissionPrunerTimer = setInterval(() => {
        pruneMutationAdmissionByPrincipal(Date.now());
    }, intervalMs);
    mutationAdmissionPrunerTimer.unref?.();
}

function stopMutationAdmissionPruner() {
    if (!mutationAdmissionPrunerTimer) return;
    clearInterval(mutationAdmissionPrunerTimer);
    mutationAdmissionPrunerTimer = null;
}

function mutationRateRefusal(principal, nowMs) {
    let window = mutationAdmissionByPrincipal.get(principal);
    if (!window || nowMs - window.started_at_ms >= MUTATION_RATE_WINDOW_MS) {
        if (window) mutationAdmissionByPrincipal.delete(principal);
        if (
            mutationAdmissionByPrincipal.size >= MUTATION_RATE_MAX_PRINCIPALS
            || nowMs - lastMutationAdmissionPruneMs >= MUTATION_RATE_WINDOW_MS
        ) {
            pruneMutationAdmissionByPrincipal(nowMs);
        }
        // Fail closed when the table is full of live windows rather than
        // evicting active/throttled principals and resetting their rate limits.
        if (mutationAdmissionByPrincipal.size >= MUTATION_RATE_MAX_PRINCIPALS) {
            const oldest = mutationAdmissionByPrincipal.values().next().value;
            const retryAfterMs = oldest
                ? Math.max(1, MUTATION_RATE_WINDOW_MS - (nowMs - oldest.started_at_ms))
                : MUTATION_RATE_WINDOW_MS;
            return {
                ok: false,
                code: 'proxy_mutation_rate_limited',
                retry_after_ms: retryAfterMs,
            };
        }
        window = { started_at_ms: nowMs, count: 0 };
        mutationAdmissionByPrincipal.set(principal, window);
    }
    if (window.count >= MUTATION_RATE_LIMIT) {
        return {
            ok: false,
            code: 'proxy_mutation_rate_limited',
            retry_after_ms: Math.max(1, MUTATION_RATE_WINDOW_MS - (nowMs - window.started_at_ms)),
        };
    }
    return null;
}

function mutationConcurrencyRefusal() {
    return {
        ok: false,
        code: 'proxy_mutation_concurrency_limited',
        retry_after_ms: MUTATION_CONCURRENCY_RETRY_AFTER_MS,
    };
}

function grantMutationAdmission(principal, nowMs = Date.now()) {
    let window = mutationAdmissionByPrincipal.get(principal);
    if (!window) {
        window = { started_at_ms: nowMs, count: 0 };
        mutationAdmissionByPrincipal.set(principal, window);
    }
    window.count += 1;
    activeMutationAdmissions += 1;
    activeMutationAdmissionsByPrincipal.set(principal, (activeMutationAdmissionsByPrincipal.get(principal) || 0) + 1);
    let released = false;
    return {
        ok: true,
        principal_id: principal,
        release() {
            if (released) return;
            released = true;
            activeMutationAdmissions = Math.max(0, activeMutationAdmissions - 1);
            const held = (activeMutationAdmissionsByPrincipal.get(principal) || 1) - 1;
            if (held > 0) activeMutationAdmissionsByPrincipal.set(principal, held);
            else activeMutationAdmissionsByPrincipal.delete(principal);
            admitWaitingMutations();
        },
    };
}

// A freed slot goes to the waiting principal that holds the fewest slots,
// the earliest of them first, so one busy principal cannot starve the others.
function admitWaitingMutations(nowMs = Date.now()) {
    while (activeMutationAdmissions < MUTATION_CONCURRENCY && mutationAdmissionWaiters.length > 0) {
        let chosen = 0;
        for (let i = 1; i < mutationAdmissionWaiters.length; i += 1) {
            const held = activeMutationAdmissionsByPrincipal.get(mutationAdmissionWaiters[i].principal) || 0;
            const chosenHeld = activeMutationAdmissionsByPrincipal.get(mutationAdmissionWaiters[chosen].principal) || 0;
            if (held < chosenHeld) chosen = i;
        }
        const [waiter] = mutationAdmissionWaiters.splice(chosen, 1);
        clearTimeout(waiter.timer);
        waiter.resolve(mutationRateRefusal(waiter.principal, nowMs) || grantMutationAdmission(waiter.principal, nowMs));
    }
}

function acquireMutationAdmission(principalId, nowMs = Date.now()) {
    const principal = String(principalId || '').trim();
    if (!principal) {
        return { ok: false, code: 'proxy_auth_required', retry_after_ms: 0 };
    }
    const rateRefusal = mutationRateRefusal(principal, nowMs);
    if (rateRefusal) return rateRefusal;
    if (activeMutationAdmissions >= MUTATION_CONCURRENCY) return mutationConcurrencyRefusal();
    return grantMutationAdmission(principal, nowMs);
}

// Like acquireMutationAdmission, but a request refused only for want of a slot
// waits for one, within MUTATION_QUEUE_LIMIT, MUTATION_QUEUE_LIMIT_PER_PRINCIPAL
// and MUTATION_QUEUE_WAIT_MS. `owner` is the client connection: when it goes,
// cancelMutationAdmissionWaiters drops its waiters before any slot or rate
// count is spent on them.
function queueMutationAdmission(principalId, owner = null, nowMs = Date.now()) {
    const admission = acquireMutationAdmission(principalId, nowMs);
    if (admission.ok || admission.code !== 'proxy_mutation_concurrency_limited') return Promise.resolve(admission);
    const principal = String(principalId).trim();
    const waitingForPrincipal = mutationAdmissionWaiters.filter((waiter) => waiter.principal === principal).length;
    if (mutationAdmissionWaiters.length >= MUTATION_QUEUE_LIMIT || waitingForPrincipal >= MUTATION_QUEUE_LIMIT_PER_PRINCIPAL) {
        return Promise.resolve(admission);
    }
    return new Promise((resolve) => {
        const waiter = { principal, owner, resolve, timer: null };
        waiter.timer = setTimeout(() => {
            const index = mutationAdmissionWaiters.indexOf(waiter);
            if (index < 0) return;
            mutationAdmissionWaiters.splice(index, 1);
            resolve(mutationConcurrencyRefusal());
        }, MUTATION_QUEUE_WAIT_MS);
        mutationAdmissionWaiters.push(waiter);
    });
}

function cancelMutationAdmissionWaiters(owner) {
    for (let i = mutationAdmissionWaiters.length - 1; i >= 0; i -= 1) {
        const waiter = mutationAdmissionWaiters[i];
        if (waiter.owner !== owner) continue;
        mutationAdmissionWaiters.splice(i, 1);
        clearTimeout(waiter.timer);
        waiter.resolve({ ok: false, code: MUTATION_CLIENT_GONE_CODE, retry_after_ms: 0 });
    }
}

function mutationAdmissionWaiterCountForTest() {
    return mutationAdmissionWaiters.length;
}

function mutationAdmissionWindowCountForTest() {
    return mutationAdmissionByPrincipal.size;
}

function clearMutationAdmissionForTest() {
    for (const waiter of mutationAdmissionWaiters.splice(0)) {
        clearTimeout(waiter.timer);
        waiter.resolve(mutationConcurrencyRefusal());
    }
    mutationAdmissionByPrincipal.clear();
    activeMutationAdmissionsByPrincipal.clear();
    activeMutationAdmissions = 0;
    lastMutationAdmissionPruneMs = 0;
}
// S3.4: TCP connection timeout
const TCP_TIMEOUT_MS = 30000;
const FINALITY_TCP_TIMEOUT_MS = parseBoundedPositiveIntegerEnv('FINALITY_TCP_TIMEOUT_MS', 120_000, 600_000);
const FASTPAY_FRESH_HEIGHT_CACHE_MS = parseBoundedIntegerEnv('FASTPAY_FRESH_HEIGHT_CACHE_MS', 1000, 0, 1000);
const FASTPAY_RECOVERY_ITEM_TIMEOUT_MS = parseBoundedIntegerEnv('FASTPAY_RECOVERY_ITEM_TIMEOUT_MS', 1000, 100, 5000);
const FASTPAY_FLEET_STATUS_CACHE_MS = parseBoundedIntegerEnv('FASTPAY_FLEET_STATUS_CACHE_MS', 10_000, 0, 600_000);
const FASTPAY_COMMITTEE_CACHE_MS = parseBoundedIntegerEnv(
    'FASTPAY_COMMITTEE_CACHE_MS',
    FASTPAY_FLEET_STATUS_CACHE_MS,
    0,
    600_000,
);
const FASTPAY_ROUTE_WARMUP_ENABLED = parseBooleanEnv('FASTPAY_ROUTE_WARMUP_ENABLED', true);
// Refresh halfway through the shorter enabled TTL. A disabled cache
// should not cause a 250 ms polling loop. Keep idle sockets warm too.
const FASTPAY_ROUTE_REFRESH_MS = parseBoundedIntegerEnv(
    'FASTPAY_ROUTE_REFRESH_MS',
    Math.max(250, Math.floor(Math.min(
        FASTPAY_FLEET_STATUS_CACHE_MS || Infinity,
        FASTPAY_COMMITTEE_CACHE_MS || Infinity,
        10_000,
    ) / 2)),
    250,
    600_000,
);
const FASTPAY_ROUTE_TIMEOUT_MS = parseBoundedPositiveIntegerEnv('FASTPAY_ROUTE_TIMEOUT_MS', 10_000, 600_000);
const FASTPAY_ROUTE_RETRY_MS = parseBoundedIntegerEnv('FASTPAY_ROUTE_RETRY_MS', 50, 0, 60_000);
const FASTPAY_REQUIRE_PRIMARY_SUCCESS = parseBooleanEnv('FASTPAY_REQUIRE_PRIMARY_SUCCESS', false);
const ENABLE_UPSTREAM_KEEPALIVE = parseBooleanEnv('ENABLE_UPSTREAM_KEEPALIVE', true);
// With keep-alive, the connections finality submits may use side by side per
// validator (1 keeps one), and the longest a request waits for a connection or
// for the mempool submit gate before it moves on unwritten.
const FINALITY_CONNECTIONS_PER_VALIDATOR = parseBoundedPositiveIntegerEnv(
    'WALLET_PROXY_FINALITY_CONNECTIONS_PER_VALIDATOR',
    4,
    16,
);
const UPSTREAM_WAIT_MS = parseBoundedPositiveIntegerEnv('WALLET_PROXY_UPSTREAM_WAIT_MS', 10_000, 120_000);
const UPSTREAM_BUSY_RETRY_AFTER_MS = 1000;
const FASTPAY_CERTIFICATE_FINALITY_ENABLED = parseBooleanEnv('FASTPAY_CERTIFICATE_FINALITY_ENABLED', true);
const FASTPAY_CERTIFICATE_RETRY_MS = parseBoundedIntegerEnv('FASTPAY_CERTIFICATE_RETRY_MS', 2000, 250, 600_000);
const FASTPAY_CERTIFICATE_OUTBOX_PATH = process.env.FASTPAY_CERTIFICATE_OUTBOX_PATH
    || path.join(os.homedir(), '.postfiat', 'wallet-proxy', 'fastpay-certificate-outbox.json');
const fastpayCertificateOutbox = new FastpayCertificateOutbox(FASTPAY_CERTIFICATE_OUTBOX_PATH, {
    fleetSize: RPC_FLEET.length,
    wal: parseBooleanEnv('FASTPAY_OUTBOX_WAL_ENABLED', false),
});
function closeFastpayCertificateOutbox() {
    fastpayCertificateOutbox.close();
}
process.once('exit', closeFastpayCertificateOutbox);
const WALLET_SUBSCRIPTION_INTERVAL_MS = parseBoundedPositiveIntegerEnv('WALLET_SUBSCRIPTION_INTERVAL_MS', 1500, 3_600_000);
const WALLET_SUBSCRIPTION_MIN_INTERVAL_MS = parseBoundedPositiveIntegerEnv('WALLET_SUBSCRIPTION_MIN_INTERVAL_MS', 750, 3_600_000);
const WALLET_SUBSCRIPTION_READ_TIMEOUT_MS = parseBoundedPositiveIntegerEnv('WALLET_SUBSCRIPTION_READ_TIMEOUT_MS', 5000, 600_000);
const MAX_WALLET_SUBSCRIPTIONS_PER_WS = parseBoundedPositiveIntegerEnv('MAX_WALLET_SUBSCRIPTIONS_PER_WS', 4, 256);
const MAX_WALLET_SUBSCRIPTIONS_GLOBAL = parseBoundedPositiveIntegerEnv('MAX_WALLET_SUBSCRIPTIONS_GLOBAL', 256, 65_536);
const FASTPAY_OWNED_OBJECT_LOOKUP_LIMIT = 2048;
const NAVSWAP_IDEMPOTENCY_TTL_MS = parseBoundedIntegerEnv('NAVSWAP_IDEMPOTENCY_TTL_MS', 86_400_000, 1000, 2_592_000_000);
const NAVSWAP_QUOTE_FRESHNESS_TTL_MS = parseBoundedIntegerEnv('NAVSWAP_QUOTE_FRESHNESS_TTL_MS', 300_000, 1000, 86_400_000);
const NAVSWAP_SETTLEMENT_RECEIPT_MAX_SNAPSHOT_AGE_BLOCKS = parseBoundedPositiveIntegerEnv(
    'NAVSWAP_SETTLEMENT_RECEIPT_MAX_SNAPSHOT_AGE_BLOCKS',
    100,
    100_000,
);
const NAVSWAP_SETTLEMENT_RECEIPT_SAFETY_BLOCKS = parseBoundedIntegerEnv(
    'NAVSWAP_SETTLEMENT_RECEIPT_SAFETY_BLOCKS',
    5,
    0,
    100_000,
);
// S3.4: Max concurrent TCP connections per WS client. Dev React hydration can
// briefly duplicate read effects; keep the bound explicit without stalling the
// first user action behind startup reads.
const MAX_TCP_PER_WS = parseBoundedPositiveIntegerEnv('MAX_TCP_PER_WS', 32, 4096);

const FINALITY_METHODS = new Set([
    'mempool_submit_signed_transfer_finality',
    'mempool_submit_signed_payment_v2_finality',
    'mempool_submit_signed_asset_transaction_finality',
    'mempool_submit_signed_offer_transaction_finality',
    'mempool_submit_signed_escrow_transaction_finality',
    'mempool_submit_signed_nft_transaction_finality',
    'mempool_submit_fastlane_primary_finality',
    atomicNavswapModule.ATOMIC_FINALITY_METHOD,
]);

const FASTPAY_BROADCAST_METHODS = new Set([
    'owned_apply',
    'owned_unwrap_apply',
    'owned_apply_v3',
    'owned_unwrap_apply_v3',
]);

const navswapRuns = new Map();
const navswapRunStreams = new Map();
const navswapDevnetFundingUsage = new Map();
const navswapIdempotencyRecords = new Map();

function parseRpcFleet(value) {
    return value.split(',')
        .map((part) => part.trim())
        .filter(Boolean)
        .map((part) => {
            const eq = part.indexOf('=');
            if (eq <= 0) throw new Error(`invalid RPC_FLEET entry: ${part}`);
            const validatorId = part.slice(0, eq);
            const endpoint = part.slice(eq + 1);
            const colon = endpoint.lastIndexOf(':');
            if (colon <= 0) throw new Error(`invalid RPC_FLEET endpoint: ${part}`);
            const host = endpoint.slice(0, colon);
            const port = Number.parseInt(endpoint.slice(colon + 1), 10);
            if (!host || !Number.isInteger(port) || port <= 0 || port > 65535) {
                throw new Error(`invalid RPC_FLEET endpoint: ${part}`);
            }
            return { validatorId, host, port };
        });
}

const walletProxyRuntime = { A651_ASSET_ID,
A652_ASSET_ID,
ALLOWED_ORIGINS,
ASSET_ORCHARD_INGRESS_FILE_SCHEMA,
ASSET_ORCHARD_POOL_ID,
ASSET_ORCHARD_PRIVATE_EGRESS_ACTION_SCHEMA,
ASSET_ORCHARD_PRIVATE_EGRESS_FILE_SCHEMA,
ASSET_ORCHARD_SWAP_ACTION_SCHEMA,
DEFAULT_ASSET_ORCHARD_LOCAL_SERVICE_READINESS_TIMEOUT_MS,
DEFAULT_ASSET_ORCHARD_LOCAL_SERVICE_URL,
DEFAULT_RPC_FLEET,
ENABLE_UPSTREAM_KEEPALIVE,
ETHEREUM_USDC_TOKEN,
FASTPAY_BROADCAST_METHODS,
FASTPAY_CERTIFICATE_FINALITY_ENABLED,
FASTPAY_CERTIFICATE_RETRY_MS,
FASTPAY_FRESH_HEIGHT_CACHE_MS,
FASTPAY_RECOVERY_ITEM_TIMEOUT_MS,
FASTPAY_COMMITTEE_CACHE_MS,
FASTPAY_FLEET_STATUS_CACHE_MS,
FASTPAY_OWNED_OBJECT_LOOKUP_LIMIT,
FASTPAY_REQUIRE_PRIMARY_SUCCESS,
FASTPAY_ROUTE_RETRY_MS,
FASTPAY_ROUTE_TIMEOUT_MS,
FINALITY_CONNECTIONS_PER_VALIDATOR,
FINALITY_METHODS,
FINALITY_TCP_TIMEOUT_MS,
INJECT_RPC_CAPS,
LEGACY_A651_ETH_TOKEN,
LEGACY_A651_UNISWAP_POOL_ID,
LISTEN_PORT,
MAX_TCP_PER_WS,
MAX_WS_MESSAGE_BYTES,
MAX_WS_OUTBOUND_BUFFERED_BYTES,
NAVSWAP_CAPABILITIES_SCHEMA,
NAVSWAP_DEVNET_FUNDING_SCHEMA,
NAVSWAP_IDEMPOTENCY_STORE_DEFAULT_PATH,
NAVSWAP_IDEMPOTENCY_STORE_SCHEMA,
NAVSWAP_IDEMPOTENCY_TTL_MS,
NAVSWAP_MAX_LIVE_USD,
NAVSWAP_PRIMARY_MINT_ROUTE_FAMILY,
NAVSWAP_QUOTE_FRESHNESS_TTL_MS,
NAVSWAP_QUOTE_SCHEMA,
NAVSWAP_READINESS_SCHEMA,
NAVSWAP_ROUTE_TRUST_CLASSES,
NAVSWAP_RUN_EVENTS_SCHEMA,
NAVSWAP_RUN_LIST_SCHEMA,
NAVSWAP_RUN_RECEIPTS_SCHEMA,
NAVSWAP_RUN_SCHEMA,
NAVSWAP_RUN_STATUS_SCHEMA,
NAVSWAP_RUN_STORE_DEFAULT_PATH,
NAVSWAP_RUN_STORE_SCHEMA,
NAVSWAP_RUN_STREAM_EVENT_SCHEMA,
NAVSWAP_RUN_STREAM_SCHEMA,
NAVSWAP_SETTLEMENT_RECEIPT_MAX_SNAPSHOT_AGE_BLOCKS,
NAVSWAP_SETTLEMENT_RECEIPT_SAFETY_BLOCKS,
NAVSWAP_TRANSPARENT_PLANNER_INPUTS_SCHEMA,
NAVSWAP_WALLET_ACTION_BATCH_PREPARE_SCHEMA,
NAVSWAP_WALLET_ACTION_PREPARE_SCHEMA,
NAVSWAP_WALLET_ACTION_SCHEMA,
PFUSDC_ASSET_ID,
RPC_CAPS,
RPC_FLEET,
RPC_FLEET_CONFIGURED,
RPC_HOST,
RPC_PORT,
SHIELDED_NAVSWAP_EGRESS_POLICY_ID,
SHIELDED_NAVSWAP_EGRESS_SCHEMA,
SHIELDED_NAVSWAP_INGRESS_SCHEMA,
SHIELDED_NAVSWAP_LIQUIDITY_MODES,
SHIELDED_NAVSWAP_PREFLIGHT_SCHEMA,
SHIELDED_NAVSWAP_QUOTE_SCHEMA,
SHIELDED_NAVSWAP_STATUS_SCHEMA,
SHIELDED_NAVSWAP_SWAP_SCHEMA,
SHIELDED_ROUND_TIMEOUT_DEFAULT_MS,
TCP_TIMEOUT_MS,
UPSTREAM_WAIT_MS,
VAULT_BRIDGE_ALLOCATION_PURPOSE_NAV_SUBSCRIPTION,
VAULT_BRIDGE_ALLOCATION_PURPOSE_SUPPLY,
VAULT_BRIDGE_BUCKET_STATUS_ACTIVE,
VAULT_BRIDGE_RECEIPT_STATUS_COUNTED,
VAULT_BRIDGE_RECIPIENT_SPONSOR_AMOUNT,
VAULT_BRIDGE_RECIPIENT_SPONSOR_MIN_AMOUNT_ATOMS,
VAULT_BRIDGE_RELAY_DEFAULT_ACCOUNT,
VAULT_BRIDGE_RELAY_EXPIRES_AT_HEIGHT,
VAULT_BRIDGE_RELAY_POLICY_HASH,
VAULT_BRIDGE_RELAY_SCHEMA,
VAULT_BRIDGE_RELAY_SOURCE_CHAIN_ID,
VAULT_BRIDGE_RELAY_SOURCE_RPC_URL,
VAULT_BRIDGE_RELAY_TOKEN_ADDRESS,
VAULT_BRIDGE_RELAY_VAULT_ADDRESS,
WALLET_SUBSCRIPTION_INTERVAL_MS,
WALLET_SUBSCRIPTION_MIN_INTERVAL_MS,
WALLET_SUBSCRIPTION_READ_TIMEOUT_MS,
acquireMutationAdmission,
boundedHttpBodyLimit,
cancelMutationAdmissionWaiters,
queueMutationAdmission,
crypto,
execFileAsync,
fastpayCertificateOutbox,
fs,
http,
navswapDevnetFundingUsage,
navswapIdempotencyRecords,
navswapRunStreams,
navswapRuns,
net,
os,
parseRpcFleet,
path };
Object.assign(walletProxyRuntime, {
    execFile,
    execFileSync,
    spawn,
    fastpayV2: require('./fastpay-rpc-v2-client').createClient(RPC_FLEET),
    FASTPAY_CERTIFY_ENABLED: parseBooleanEnv('FASTPAY_CERTIFY_ENABLED', false),
    FASTPAY_VERIFY_ONCE_ENABLED: parseBooleanEnv('FASTPAY_VERIFY_ONCE_ENABLED', false),
    PROPOSER_REFRESH_ENABLED: parseBooleanEnv('PROPOSER_REFRESH_ENABLED', false),
    FASTPAY_ROUTE_WARMUP_ENABLED,
    FASTPAY_ROUTE_REFRESH_MS,
    requestHostForOriginCheck,
});
if (!FASTPAY_CERTIFICATE_FINALITY_ENABLED && (walletProxyRuntime.fastpayV2 || walletProxyRuntime.FASTPAY_CERTIFY_ENABLED)) {
    throw new Error('FastPay v2 and durable certification require certificate finality');
}
Object.assign(walletProxyRuntime, require('./rpc-routing').create(walletProxyRuntime));
const { UpstreamRpcConnection,
FINALITY_UPSTREAM_CHANNEL,
mempoolSubmitKind,
stopUpstreamRpc,
readFastpayFenceStatuses,
addProxyRouteEvent,
bftQuorumThreshold,
broadcastFastpayMutation,
canonicalReadResult,
chooseOwnedVoteEndpoint,
clearFastpayCommitteeCache,
clearFastpayFleetStatusCache,
clearUnhealthyEndpoints,
closeUpstreamRpcConnections,
collectFastpayFleetStatuses,
collectFleetStatuses,
conciseRpcError,
convergedFleetGroup,
fastpayRequestCommitteeEpoch,
fetchWalletSnapshot,
firstStructuredFastpayResult,
fleetFallbackCommittee,
getActiveWalletSubscriptionRegistryStats,
isFastpayBroadcastMethod,
isFastpayCommitteeMember,
isFinalityMethod,
normalizeFastpayBroadcastRequest,
normalizeWalletSubscriptionParams,
notifyWalletSubscribersForOwnedApply,
parseFastpayCapabilitiesReport,
parseFastpayCommitteeReport,
readFleetRpcMajority,
readGroupKey,
resolveFastpayCommittee,
resolveRpcTarget,
responseEnvelope,
rpcForwardLine,
rpcTcpRequest,
rpcTcpRequestLine,
rpcTcpRequestOneShotLine,
sendWalletNotification,
sleep,
startFastpayCertificateRecovery,
startFastpayRouteWarmup,
startProposerRefresh,
startWalletSubscription,
stopWalletSubscription,
upstreamEndpointKey,
upstreamRpcConnection,
upstreamRpcConnections,
waitForFastpayConvergedGroup,
walletSnapshotDigest } = walletProxyRuntime;
Object.assign(walletProxyRuntime, require('./navswap-config-bridge').create(walletProxyRuntime));
const { SHIELDED_PRIVATE_KEY_PATTERNS,
assertNoShieldedPrivateMaterial,
assertVaultBridgeEvidenceMatches,
assetOrchardLocalServiceConfig,
buildUniswapHandoffQuoteBinding,
buildVaultBridgeRelayBundle,
clearNavswapDevnetFundingUsageForTest,
currentA652AssetId,
ensureVaultBridgeRecipientAccount,
executeNavswapCapabilities,
executeVaultBridgeRelay,
findShieldedPrivateMaterialPaths,
governedVaultBridgeRelayConfig,
isBadSequenceSubmitResponse,
isReplayableVaultBridgeRelayDuplicate,
lower,
navswapBridgeConfig,
navswapCapabilities,
navswapDevnetFundingUsageSnapshot,
navswapDevnetFundingWindowUsage,
navswapDevnetPfusdcFundingConfig,
navswapInferTrustClass,
navswapNormalizeTrustClass,
navswapRoutePrivacy,
navswapTransparentOperatorConfig,
navswapTrustlessFinalityAgreement,
navswapUniswapBetaRouteState,
normalizeShieldedKey,
normalizeShieldedLiquidityMode,
normalizeVaultBridgeAddress,
normalizeVaultBridgeBytes32,
normalizeVaultBridgeTxHash,
parseUniswapHandoffBytes32,
parseUniswapHandoffPositiveInteger,
presentEnv,
presentPositiveSafeIntegerEnv,
readNavswapKeyFileAddress,
releaseNavswapDevnetFundingUsage,
reserveNavswapDevnetFundingUsage,
routedRpcRead,
shieldedLiquidityModeLabel,
shieldedNavswapEgressConfig,
shieldedNavswapIngressConfig,
shieldedNavswapQuoteConfig,
shieldedNavswapSwapConfig,
shieldedQuotePolicyHash,
signAndSubmitVaultBridgeRecipientSponsor,
signAndSubmitVaultBridgeRelayOperation,
vaultBridgeAccountAssets,
vaultBridgeBodyTxHash,
vaultBridgeEvidenceFromPlan,
vaultBridgeExpectedField,
vaultBridgePftlAccountExists,
vaultBridgeRelayConfig } = walletProxyRuntime;
Object.assign(walletProxyRuntime, require('./navswap-transparent').create(walletProxyRuntime));
const { assetIdForNavswapSymbol,
buildNavswapQuoteResponse,
buildPftlUniswapReceiptVerification,
buildTransparentNavswapReceiptVerification,
buildTransparentNavswapRedeemReceiptVerification,
buildUrl,
completePftlUniswapHandoffRun,
completeTransparentNavswapRun,
executeNavswapDevnetPfusdcFunding,
executeNavswapQuote,
executePftlUniswapHandoffRun,
executePftlUniswapWalletQuote,
executeTransparentNavswapQuote,
executeTransparentNavswapReadiness,
executeTransparentNavswapRun,
fetchJsonWithTimeout,
isIssuedAsset,
isPftAsset,
loadPftlUniswapWalletActionContext,
navswapAccountAssetItems,
navswapAccountBalanceAtoms,
navswapActionAutoPlanRequested,
navswapActionPrepareError,
navswapAllocationRemainingAtoms,
navswapAssetInfoAsset,
navswapAssetInfoIssuer,
navswapAssetIssuer,
navswapAssetPrecision,
navswapCompletionConsumerIds,
navswapCompletionOperationTemplate,
navswapCompletionSubmittedChainId,
navswapCompletionSubmittedSequence,
navswapConsumerMatchesRecipient,
navswapDecimalAmountToAtoms,
navswapFreshnessFromBody,
navswapFreshnessPayload,
navswapHashHexDomain,
navswapNativeAccountBalanceAtoms,
navswapNavRedemptionId,
navswapPftlUniswapControlledAttestationTxHash,
navswapPftlUniswapDefaultDeadlineSeconds,
navswapPftlUniswapDefaultEthereumRecipient,
navswapPftlUniswapDefaultRefundDelayBlocks,
navswapPftlUniswapDestinationHeights,
navswapPftlUniswapPacketHash,
navswapPftlUniswapRouteRow,
navswapPlannerCurrentHeight,
navswapPlannerError,
navswapPlannerNumber,
navswapPlannerPositiveNumber,
navswapPlannerRemainingAtoms,
navswapPrimaryMintIntentFields,
navswapProofIsFresh,
navswapRandomHex,
navswapReceiptFreshness,
navswapRedeemCompletionOperationTemplate,
navswapRequiredVaultBridgeSettlementAtoms,
navswapRouteFromBody,
navswapRpcRead,
navswapSafeU64Number,
navswapSettlementReceiptFreshnessConfig,
navswapSettlementReceiptHash,
navswapSubscriptionId,
navswapValuationUnitScale,
navswapWalletActionBatchItems,
navswapWalletActionId,
normalizePftlUniswapPacketStatus,
parseAtomicInteger,
parseNavswapActionInteger,
parseNavswapDisplayOrAtomAmount,
parseNavswapEvmAddress,
parseNavswapHexId,
parseNavswapWalletAddress,
pftlUniswapCompletionError,
pftlUniswapCompletionQuote,
pftlUniswapPreparedAction,
planTransparentNavswapWalletActions,
preflightNavswapPreparedActionFees,
prepareNavswapWalletAction,
prepareNavswapWalletActionBatch,
prepareNavswapWalletNavRedeemAtNavAction,
prepareNavswapWalletNavSubscriptionAllocateAction,
preparePftlUniswapWalletActionBatch,
selectNavswapIssuedSettlementSource,
selectTransparentRedeemSettlementAllocation,
signAndSubmitNavswapOperatorAssetTransaction,
transparentCompletionError,
transparentCompletionPreparedAction,
transparentCompletionQuote,
transparentCompletionStage,
transparentCompletionSubmission,
transparentCompletionWalletResult,
validateNavswapPlannerMarketStatus,
verifyPftlUniswapExportPacket,
verifyPftlUniswapWalletCompletionInput,
verifyTransparentNavRedeemSettlement,
verifyTransparentNavSubscriptionAllocation,
verifyTransparentWalletCompletionInput } = walletProxyRuntime;
Object.assign(walletProxyRuntime, atomicNavswapModule.create(walletProxyRuntime));
const { atomicRpcProxyError,
executeAtomicNavswapQuote,
executeAtomicNavswapRun,
executeNavswapCapabilitiesWithAtomic,
executeNavswapQuoteWithAtomic,
executeTransparentNavswapRunWithAtomic } = walletProxyRuntime;
walletProxyRuntime.executeNavswapCapabilities = executeNavswapCapabilitiesWithAtomic;
walletProxyRuntime.executeNavswapQuote = executeNavswapQuoteWithAtomic;
walletProxyRuntime.executeTransparentNavswapRun = executeTransparentNavswapRunWithAtomic;
Object.assign(walletProxyRuntime, require('./navswap-shielded').create(walletProxyRuntime));
const { ASSET_ORCHARD_ACTION_CLEAR_KEYS,
ASSET_ORCHARD_DELIVERY_DOMAIN,
ASSET_ORCHARD_DELIVERY_HASH_ALGORITHM,
ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_PRE_CUTOVER,
ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_SOUND_V1,
ASSET_ORCHARD_SWAP_CIRCUIT_ID_PRE_CUTOVER,
ASSET_ORCHARD_SWAP_CIRCUIT_ID_SOUND_V1,
buildShieldedCertifiedRoundArgs,
certifiedRoundFailure,
certifiedRoundHasQuorumCertificate,
certifiedRoundHeight,
certifiedRoundReceipts,
certifyShieldedBatchViaWarmLoop,
chooseShieldedCatchUpSource,
cloneJson,
collectShieldedTopologyStatuses,
computeAssetOrchardDeliveryDigest,
createShieldedSwapBatchViaLocalService,
executeShieldedNavswapBalances,
executeShieldedNavswapEgress,
executeShieldedNavswapIngress,
executeShieldedNavswapIngressPreflight,
executeShieldedNavswapNoteCapability,
executeShieldedNavswapProverReadiness,
executeShieldedNavswapQuote,
executeShieldedNavswapStatus,
executeShieldedNavswapSwap,
fileMtimeUnixMs,
findAssetOrchardActionCleartext,
loadShieldedTopologyPeers,
majorityRootAtHeight,
maxMtimeUnixMs,
msSpan,
navswapIdempotencyKeyFromRequest,
navswapIdempotencyStorePath,
navswapRunStorePath,
navswapStableJson,
navswapValidateIdempotencyKey,
newNavswapRunId,
parseShieldedPrivateEgressJson,
parseShieldedSwapActionJson,
resolveAssetOrchardSoundCircuitsState,
resolveOrchardDepositBindingFromStatus,
runShieldedLaggardCatchUp,
runShieldedRpcCatchUp,
shellQuote,
shieldedBatchExplicitActionIds,
shieldedCatchUpLaggards,
shieldedCatchUpSourceCandidates,
shieldedCertifiedRoundEnv,
shieldedCertifierLoopBatchFile,
shieldedCertifierLoopStartHeight,
shieldedCertifierLoopState,
shieldedConvergenceSummary,
shieldedEarlyQuorumEnabled,
shieldedIngressSupportedAsset,
shieldedLaggardCatchUpConfig,
shieldedPrivateEgressDisclosureFields,
shieldedPrivateEgressDisclosureHash,
shieldedQuoteAssetByInput,
shieldedQuoteFromSubmitBody,
shieldedQuotePairEnabled,
shieldedRemoteDataDir,
shieldedRemoteWorkDir,
shieldedRoundBatchIds,
shieldedRoundPhaseTimings,
shieldedRoundReceiptIds,
shieldedSwapProxyTimingReport,
startShieldedCertifierLoop,
validateShieldedCertifierLoopReportForBatch,
validateShieldedEgressSubmit,
validateShieldedIngressPayload,
validateShieldedPrivateEgressFile,
validateShieldedSwapAction,
validateShieldedSwapSubmit } = walletProxyRuntime;
Object.assign(walletProxyRuntime, require('./trustless-bridge-jobs').create(walletProxyRuntime));
Object.assign(walletProxyRuntime, require('./navcoin-export-jobs').create(walletProxyRuntime));
Object.assign(walletProxyRuntime, require('./navcoin-return-jobs').create(walletProxyRuntime));
Object.assign(walletProxyRuntime, require('./pfusdc-withdrawal-jobs').create(walletProxyRuntime));
Object.assign(walletProxyRuntime, require('./pnok-fix-jobs').create(walletProxyRuntime));
Object.assign(walletProxyRuntime, require('./pftl-private-swap').create(walletProxyRuntime));
Object.assign(walletProxyRuntime, require('./a666-roundtrip').create(walletProxyRuntime));
Object.assign(walletProxyRuntime, require('./navcoin-market-data').create(walletProxyRuntime));
Object.assign(walletProxyRuntime, require('./navswap-persistence-http').create(walletProxyRuntime));
const { annotateNavswapIdempotency,
buildNavswapRunResponse,
clearNavswapIdempotencyForTest,
clearNavswapRunsForTest,
compareNavswapRunsNewestFirst,
createNavswapRun,
executeNavswapAtomicTemplate,
executeNavswapIdempotentRequest,
executeNavswapRun,
finishNavswapRun,
handleNavswapHttp,
jsonHeaders,
loadNavswapIdempotencyStore,
loadNavswapRunStore,
markStoredNavswapRunInterrupted,
navswapAsyncRunRequested,
navswapIdempotencyHashBody,
navswapIdempotencyStoreSnapshot,
navswapListLimit,
navswapRunEvents,
navswapRunIsTerminal,
navswapRunList,
navswapRunPublic,
navswapRunReceipts,
navswapRunSortTime,
navswapRunStoreSnapshot,
navswapRunStreamSnapshot,
navswapTruthyParam,
normalizeAtomicTemplateParams,
normalizeStoredNavswapIdempotencyRecord,
normalizeStoredNavswapRun,
originAllowed,
persistNavswapIdempotencyRecord,
persistNavswapRun,
pruneNavswapIdempotencyRecords,
publishNavswapRunUpdate,
readJsonBody,
recordNavswapRunEvent,
removeNavswapRunStreamSubscriber,
sanitizeNavswapRunRequest,
sendJson,
sendNavswapRunStream,
sseHeaders,
swapAtomicTemplateParams,
verifyAtomicTemplateResult,
verifyAtomicTemplateSymmetry,
writeSseEvent } = walletProxyRuntime;
// W-1 private action routes: relay only, through the validators' node RPC (no key, no data dir).
const privateActions = createPrivateActions({
    env: process.env,
    fleet: RPC_FLEET,
    rpcRequest: (source, request, timeoutMs) => rpcTcpRequest(source.host, source.port, request, timeoutMs),
});
// The browser wallet can use both pools through one proxy. Their reservation
// journals, snapshot formats and asset allowlists remain independent.
const pqPrivateActions = createPrivateActions({
    prefix: '/api/private/v1/pq/',
    env: {
        ...process.env,
        WALLET_PROXY_PRIVATE_ACTIONS_POOL_ID: 'PFT-PQ-SHIELDED-POOL-V1',
        WALLET_PROXY_PRIVATE_ACTIONS_BASE_ASSET_ID: '00'.repeat(48),
        WALLET_PROXY_PRIVATE_ACTIONS_QUOTE_ASSET_ID: process.env.WALLET_PROXY_PQ_ISSUE_ID || '',
        WALLET_PROXY_PRIVATE_ACTIONS_STORE: path.join(process.env.WALLET_PROXY_PRIVATE_ACTIONS_STORE
            || path.join(os.homedir(), '.local', 'share', 'postfiat', 'wallet-proxy', 'private-actions'), 'pq'),
    },
    fleet: RPC_FLEET,
    rpcRequest: (source, request, timeoutMs) => rpcTcpRequest(source.host, source.port, request, timeoutMs),
});
const privateActionsAuth = {
    originAllowed,
    authenticate: req => req.walletProxyScope,
    admitMutation: queueMutationAdmission,
    cancelWaiting: cancelMutationAdmissionWaiters,
};
function parseHttpRequestUrl(rawUrl) {
    const target = typeof rawUrl === 'string' && rawUrl.length > 0 ? rawUrl : '/';
    // Reject protocol-relative paths (`//...`), backslash scheme-relative
    // paths (`/\...`), non-origin-form targets, and ASCII control characters.
    if (
        !target.startsWith('/')
        || target.startsWith('//')
        || target.startsWith('/\\')
        || /[\x00-\x1f\x7f]/.test(target)
    ) {
        return null;
    }
    try {
        const parsed = new URL(target, 'http://proxy.invalid');
        if (parsed.origin !== 'http://proxy.invalid') return null;
        return parsed;
    } catch (_) {
        return null;
    }
}

function normalizeIpAddress(value) {
    let raw = String(value || '').trim().toLowerCase();
    if (!raw) return '';
    if (raw.startsWith('[') && raw.endsWith(']')) {
        raw = raw.slice(1, -1);
    }
    return raw.startsWith('::ffff:') ? raw.slice('::ffff:'.length) : raw;
}

function parseTrustedProxyIps(trustProxy, rawList) {
    const trusted = new Set();
    if (trustProxy) {
        trusted.add('127.0.0.1');
        trusted.add('::1');
    }
    const entries = String(rawList || '')
        .split(',')
        .map((part) => normalizeIpAddress(part))
        .filter(Boolean);
    for (const entry of entries) {
        if (net.isIP(entry) === 0) {
            throw new Error(`TRUST_PROXY_IPS contains invalid IP address: ${entry}`);
        }
        trusted.add(entry);
    }
    return trusted;
}

function normalizedRemoteIp(socket) {
    return normalizeIpAddress(socket?.remoteAddress) || 'unknown';
}

// Resolve the WebSocket client IP for per-IP connection capping. X-Forwarded-For
// is ONLY consulted when the direct TCP peer is an explicitly trusted proxy
// (loopback when TRUST_PROXY=true, or listed in TRUST_PROXY_IPS), taking the
// rightmost non-trusted valid IP hop so clients cannot spoof left-side hops.
function resolveWsClientIp(req, trustedProxyIps = TRUSTED_PROXY_IPS) {
    const peerIp = normalizedRemoteIp(req?.socket);
    if (!trustedProxyIps || trustedProxyIps.size === 0 || !trustedProxyIps.has(peerIp)) {
        return peerIp;
    }
    const rawHeader = req?.headers?.['x-forwarded-for'];
    const headerValue = Array.isArray(rawHeader) ? rawHeader.join(',') : String(rawHeader || '');
    if (!headerValue.trim()) return peerIp;
    const hops = headerValue
        .split(',')
        .map((part) => normalizeIpAddress(part))
        .filter(Boolean);
    for (let i = hops.length - 1; i >= 0; i -= 1) {
        const candidate = hops[i];
        if (trustedProxyIps.has(candidate)) continue;
        return net.isIP(candidate) !== 0 ? candidate : peerIp;
    }
    return peerIp;
}

function safeWsSend(ws, payload, maxBufferedBytes = MAX_WS_OUTBOUND_BUFFERED_BYTES) {
    if (ws.readyState !== WebSocket.OPEN) return false;
    const buffered = typeof ws.bufferedAmount === 'number' && Number.isFinite(ws.bufferedAmount)
        ? ws.bufferedAmount
        : 0;
    const frameBytes = typeof payload === 'string'
        ? Buffer.byteLength(payload, 'utf8')
        : (Buffer.isBuffer(payload)
            ? payload.length
            : (ArrayBuffer.isView(payload)
                ? payload.byteLength
                : (payload instanceof ArrayBuffer ? payload.byteLength : null)));
    if (frameBytes === null || buffered >= maxBufferedBytes || buffered + frameBytes > maxBufferedBytes) {
        try {
            ws.close(1008, 'outbound buffer limit exceeded');
        } catch (_) {
            try { ws.terminate(); } catch (_) { /* best effort */ }
        }
        return false;
    }
    try {
        ws.send(payload);
        return true;
    } catch (_) {
        return false;
    }
}

const credentialsEnabled = WALLET_PROXY_API_TOKENS.size > 0 || nativeSessions.enabled;
function partitionedPool(total, perIp) {
    const reserve = limit => credentialsEnabled ? Math.ceil(limit / 8) : 0;
    return createPool(total, perIp, reserve(total), reserve(perIp));
}
const acquireWs = partitionedPool(MAX_WS_CONNECTIONS, MAX_WS_CONNECTIONS_PER_IP);
const acquireHttp = partitionedPool(
    parseBoundedPositiveIntegerEnv('MAX_HTTP_REQUESTS', 256, 65536),
    parseBoundedPositiveIntegerEnv('MAX_HTTP_REQUESTS_PER_IP', 32, 4096),
);
const anonymousBudget = minuteBudget(parseBoundedPositiveIntegerEnv('WALLET_PROXY_ANONYMOUS_RATE', 1200, 1000000));
const principalBudget = minuteBudget(parseBoundedPositiveIntegerEnv('WALLET_PROXY_PRINCIPAL_RATE', 2400, 1000000));
const MAX_READ_FANOUT = parseBoundedPositiveIntegerEnv('WALLET_PROXY_MAX_READ_FANOUT', 64, 4096);
const MAX_WS_MESSAGES = parseBoundedPositiveIntegerEnv('WALLET_PROXY_WS_MESSAGES_PER_MINUTE', 600, 1000000);
const subscriptionBudget = minuteBudget(parseBoundedPositiveIntegerEnv('WALLET_PROXY_SUBSCRIPTIONS_PER_MINUTE', 60, 10000));
const charge = (ip, principal, cost) => principal ? principalBudget(principal, cost) : anonymousBudget(ip, cost);

const server = http.createServer(async (req, res) => {
    try {
        const url = parseHttpRequestUrl(req.url);
        if (!url) {
            res.writeHead(400, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
            res.end(JSON.stringify({ ok: false, code: 'proxy_invalid_url', error: 'invalid request URL' }));
            return;
        }
        if (queryCarriesCredential(url)) {
            res.writeHead(400, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
            res.end(JSON.stringify({ ok: false, code: 'proxy_token_in_query' }));
            return;
        }
        const route = httpPolicy(req.method, url.pathname);
        if (route.denied || req.url.split('?', 1)[0] !== url.pathname) {
            sendJson(req, res, route.denied || 404, { ok: false, code: route.denied === 405 ? 'method_not_allowed' : 'proxy_route_unknown' });
            return;
        }
        const ip = resolveWsClientIp(req);
        const { principal, failure } = httpMutationAuthentication(req);
        const release = acquireHttp(ip, !!principal);
        if (!release || !charge(ip, principal, req.method === 'POST' ? 4 : 1)) {
            release?.();
            res.setHeader('Connection', 'close');
            sendJson(req, res, 429, { ok: false, code: 'proxy_rate_limited' });
            return;
        }
        res.once('close', release);
        res.once('finish', release);

        const protectedRoute = route.access !== PUBLIC;
        if ((protectedRoute || route.handler === 'api' || route.handler === 'preflight')
            && !originAllowed(req, protectedRoute)) {
            sendJson(req, res, 403, { ok: false, code: 'origin_not_allowed', error: 'origin not allowed' });
            return;
        }
        if (protectedRoute && !principal) {
            sendJson(req, res, failure?.statusCode || 401, { ok: false, code: failure?.code || 'proxy_auth_required' });
            return;
        }
        if (route.access === OPERATOR && principal !== operatorPrincipal) {
            sendJson(req, res, 403, { ok: false, code: 'proxy_forbidden' });
            return;
        }
        if (protectedRoute) req.walletProxyScope = { principal, operator: principal === operatorPrincipal };

        switch (route.handler) {
        case 'native': {
            const result = url.pathname === NATIVE_SESSION_OPEN_PATH ? await nativeSessions.open(req) : nativeSessions.info(req);
            res.writeHead(result.statusCode, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
            res.end(JSON.stringify(result.body));
            return;
        }
        case 'local':
            if (handleLocalSessionRequest(req, res, url)) return;
            break;
        case 'private':
        case 'pq': {
            const actions = route.handler === 'pq' ? pqPrivateActions : privateActions;
            if (await actions.handleHttp(req, res, url, privateActionsAuth)) return;
            break;
        }
        case 'preflight':
            res.writeHead(204, jsonHeaders(req));
            res.end();
            return;
        case 'api': {
            if (handleRetiredLegacyRoute(req, res, url)) return;
            const dispatch = () => handleNavswapHttp(req, res, url);
            const handled = protectedRoute ? await dispatch() : await boundedRead(MAX_READ_FANOUT, dispatch);
            if (handled) return;
            break;
        }
        case 'static':
            if (await serveWalletStatic(req, res, url)) return;
            break;
        case 'health':
            sendJson(req, res, 200, { status: 'ok' });
            return;
        }
        sendJson(req, res, 404, { ok: false, error: 'not found' });
    } catch (_) {
        if (!res.headersSent) {
            res.writeHead(500, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
            res.end(JSON.stringify({ ok: false, code: 'proxy_internal_error', error: 'internal proxy error' }));
        } else if (!res.writableEnded) {
            res.end();
        }
    }
});

// Validate paths, browser origins and connection caps before completing the WebSocket
// upgrade. Only the implicit local profile allows originless reads.
const WS_UPGRADE_PATHS = new Set(['/', '/rpc', '/ws']);
const wss = new WebSocketServer({ noServer: true, maxPayload: MAX_WS_MESSAGE_BYTES });
let activeWalletSubscriptionsGlobal = 0;
let wsHeartbeatTimer = null;

function sweepZombieWsClients(wsServer = wss) {
    let terminated = 0;
    for (const client of wsServer.clients) {
        if (client.isAlive === false) {
            terminated += 1;
            try { client.terminate(); } catch (_) { /* best effort */ }
            continue;
        }
        client.isAlive = false;
        try {
            if (client.readyState === WebSocket.OPEN) {
                client.ping();
            }
        } catch (_) {
            terminated += 1;
            try { client.terminate(); } catch (__) { /* best effort */ }
        }
    }
    return terminated;
}

function startWsHeartbeat() {
    if (wsHeartbeatTimer || WS_HEARTBEAT_INTERVAL_MS <= 0) return;
    wsHeartbeatTimer = setInterval(() => {
        sweepZombieWsClients(wss);
    }, WS_HEARTBEAT_INTERVAL_MS);
    wsHeartbeatTimer.unref?.();
}

function stopWsHeartbeat() {
    if (!wsHeartbeatTimer) return;
    clearInterval(wsHeartbeatTimer);
    wsHeartbeatTimer = null;
}

function closeWebSocketClientsGracefully(wsServer = wss, graceMs = WS_SHUTDOWN_GRACE_MS) {
    const pending = [];
    for (const client of wsServer.clients) {
        try {
            if (client.readyState === WebSocket.OPEN) {
                client.close(1001, 'proxy shutting down');
                pending.push(client);
            } else if (client.readyState === WebSocket.CONNECTING) {
                client.terminate();
            } else if (client.readyState === WebSocket.CLOSING) {
                pending.push(client);
            }
        } catch (_) {
            try { client.terminate(); } catch (__) { /* best effort */ }
        }
    }
    if (pending.length === 0) return null;
    const fallback = setTimeout(() => {
        for (const client of pending) {
            if (client.readyState !== WebSocket.CLOSED) {
                try { client.terminate(); } catch (_) { /* best effort */ }
            }
        }
    }, graceMs);
    fallback.unref?.();
    return fallback;
}

server.on('listening', startWsHeartbeat);
server.on('close', stopWsHeartbeat);

const RPC_VERSION = 'postfiat-local-rpc-v1';
server.on('upgrade', (req, socket, head) => {
    const refuse = status => socket.end(
        `HTTP/1.1 ${status} ${http.STATUS_CODES[status]}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n`,
        () => socket.destroy(),
    );
    try {
        if (!WS_UPGRADE_PATHS.has(req.url.split('?', 1)[0])) return refuse(404);
        const url = parseHttpRequestUrl(req.url);
        const protocol = req.headers['sec-websocket-protocol'];
        if (!url || queryCarriesCredential(url) || req.method !== 'GET'
            || req.headers.upgrade?.toLowerCase() !== 'websocket'
            || req.headers['sec-websocket-version'] !== '13'
            || (protocol !== undefined && protocol !== RPC_VERSION)) return refuse(400);
        if (!websocketOriginAllowed(req)) return refuse(403);
        if (socket.destroyed) return;
        const { principal } = httpMutationAuthentication(req);
        if (req.headers.authorization !== undefined && !principal) return refuse(401);
        const ip = resolveWsClientIp(req);
        if (!charge(ip, principal, 4)) return refuse(429);
        const release = acquireWs(ip, !!principal);
        if (!release) return refuse(429);
        socket.once('close', release);
        wss.handleUpgrade(req, socket, head, ws => {
            ws.once('close', release);
            wss.emit('connection', ws, req);
        });
    } catch (_) {
        socket.destroy();
    }
});

wss.on('connection', (ws, req) => {
    // Browser WebSockets always carry Origin. Non-browser clients may omit it,
    // but all mutation methods still require the per-request bearer below.
    const origin = req.headers.origin || '';
    if (!websocketOriginAllowed(req)) {
        ws.close(1008, 'origin not allowed');
        return;
    }

    // Track pending upstream requests for this WS client and mark alive for
    // ping/pong zombie-socket sweeps.
    ws.isAlive = true;
    ws.on('pong', () => {
        ws.isAlive = true;
    });
    let activeTcpConnections = 0;
    const fenceStatusCaller = Symbol('fence-status-caller');
    // The owned_fence_status budget's source: resolve through TRUSTED_PROXY_IPS
    // (failing closed to the direct peer address when TRUST_PROXY is off or
    // the peer is untrusted) so behind a reverse proxy one client cannot
    // exhaust the per-source budget for all other users.
    const fenceStatusSource = resolveWsClientIp(req);
    const walletSubscriptions = new Map();

    // Each mempool submit of this wallet to a validator starts after its
    // previous one there has settled, so its own submits keep their order.
    const mempoolSubmitTails = new Map();
    async function inWalletSubmitOrder(endpoint, send) {
        const orderKey = `${endpoint.host}:${endpoint.port}`;
        const previous = mempoolSubmitTails.get(orderKey);
        let settled;
        const tail = new Promise((resolve) => { settled = resolve; });
        mempoolSubmitTails.set(orderKey, tail);
        try {
            if (previous) await previous;
            return await send();
        } finally {
            settled();
            if (mempoolSubmitTails.get(orderKey) === tail) mempoolSubmitTails.delete(orderKey);
        }
    }

    ws.on('close', () => {
        cancelMutationAdmissionWaiters(ws);
        for (const subscription of walletSubscriptions.values()) {
            stopWalletSubscription(subscription);
            activeWalletSubscriptionsGlobal = Math.max(0, activeWalletSubscriptionsGlobal - 1);
        }
        walletSubscriptions.clear();
    });

    ws.on('error', () => {
        // The ws library emits connection-level errors for rejected frames
        // such as maxPayload violations. Treat them as client disconnects
        // instead of letting an unhandled event terminate the proxy.
    });

    const acceptFrame = minuteBudget(MAX_WS_MESSAGES);
    ws.on('message', async (data) => {
        if (!acceptFrame('frames')) {
            ws.close(1008, 'message rate exceeded');
            return;
        }
        if (
            typeof ws.bufferedAmount === 'number'
            && Number.isFinite(ws.bufferedAmount)
            && ws.bufferedAmount >= MAX_WS_OUTBOUND_BUFFERED_BYTES
        ) {
            try {
                ws.close(1008, 'outbound buffer limit exceeded');
            } catch (_) {
                try { ws.terminate(); } catch (_) { /* best effort */ }
            }
            return;
        }
        let parsed = null;
        let mutationAdmission = null;
        try {
            const msg = data.toString('utf8');

            // S3.2: Validate JSON before forwarding to TCP
            try {
                parsed = parseJsonWithBigInts(msg);
            } catch (e) {
                safeWsSend(ws, JSON.stringify({
                    version: 'postfiat-local-rpc-v1',
                    id: 'proxy-error',
                    ok: false,
                    result: null,
                    error: { code: 'proxy_invalid_json', message: 'message is not valid JSON' },
                    events: []
                }));
                return;
            }

            if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
                safeWsSend(ws, JSON.stringify({
                    version: 'postfiat-local-rpc-v1',
                    id: 'proxy-error',
                    ok: false,
                    result: null,
                    error: { code: 'proxy_invalid_request', message: 'RPC message must be a JSON object' },
                    events: []
                }));
                return;
            }

            // S3.2e: rpc-serve's RpcRequest.id is a String. Any other id could only be
            // answered under a placeholder id, which the proxy pairs by string id: refuse it.
            if (parsed.id !== undefined && parsed.id !== null && typeof parsed.id !== 'string') {
                safeWsSend(ws, JSON.stringify({
                    version: 'postfiat-local-rpc-v1',
                    id: 'proxy-error',
                    ok: false,
                    result: null,
                    error: {
                        code: 'proxy_request_id_not_string',
                        message: `${typeof parsed.method === 'string' ? parsed.method.slice(0, 64) : 'request'} refused: `
                            + `its id is a ${Array.isArray(parsed.id) ? 'array' : typeof parsed.id}; the node accepts only a string id`
                    },
                    events: []
                }));
                return;
            }

            // S3.2b: rpc-serve refuses ids over 256 bytes; bound client ids here.
            if (typeof parsed.id === 'string' && Buffer.byteLength(parsed.id, 'utf8') > PROXY_MAX_CLIENT_ID_BYTES) {
                safeWsSend(ws, JSON.stringify({
                    version: 'postfiat-local-rpc-v1',
                    id: 'proxy-error',
                    ok: false,
                    result: null,
                    error: {
                        code: 'proxy_request_id_too_long',
                        // The id itself is too long to echo; name the refused request instead.
                        message: `${typeof parsed.method === 'string' ? parsed.method.slice(0, 64) : 'request'} refused: `
                            + `its id is ${Buffer.byteLength(parsed.id, 'utf8')} bytes; the limit is ${PROXY_MAX_CLIENT_ID_BYTES}`
                    },
                    events: []
                }));
                return;
            }

            // S3.2: Validate required RPC fields
            if (
                parsed.version !== RPC_VERSION
                || typeof parsed.id !== 'string' || !parsed.id
                || typeof parsed.method !== 'string' || !parsed.method
            ) {
                safeWsSend(ws, JSON.stringify({
                    version: 'postfiat-local-rpc-v1',
                    id: typeof parsed.id === 'string' && parsed.id ? parsed.id : 'proxy-error',
                    ok: false,
                    result: null,
                    error: { code: 'proxy_invalid_request', message: 'invalid RPC version or required fields' },
                    events: []
                }));
                return;
            }

            if (REMOVED_PUBLIC_RPC_METHODS.has(parsed.method)) {
                safeWsSend(ws, JSON.stringify(responseEnvelope(
                    parsed.id,
                    false,
                    null,
                    {
                        code: 'proxy_method_removed',
                        message: 'remote wallet custody signing is not available; sign locally in the wallet',
                    },
                    [],
                )));
                return;
            }

            if (parsed.method === 'consensus_v2_timeout_vote') {
                safeWsSend(ws, JSON.stringify(responseEnvelope(
                    parsed.id,
                    false,
                    null,
                    {
                        code: 'proxy_internal_method',
                        message: 'consensus timeout votes are internal to validators',
                    },
                    [],
                )));
                return;
            }

            const refuse = (code, message) => safeWsSend(ws, JSON.stringify(
                responseEnvelope(parsed.id, false, null, { code, message }, []),
            ));
            const policy = rpcPolicy(parsed.method);
            if (!policy) return refuse('proxy_method_not_allowed', 'RPC method not allowed');
            const requiresAuth = policy !== PUBLIC;
            if (requiresAuth && !origin) return refuse('proxy_origin_required', 'allowed Origin required');
            // Header credentials reserve transport capacity. Revalidate on every
            // message and never let an invalid explicit token inherit the header.
            const header = httpMutationAuthentication(req);
            const authentication = Object.hasOwn(parsed, 'proxy_auth_token')
                ? rpcRequestAuthentication(parsed, req) : header;
            delete parsed.proxy_auth_token;
            const principalId = authentication.principal;
            if (req.headers.authorization && (!header.principal || header.principal !== principalId)) {
                return refuse('proxy_forbidden', 'credential mismatch');
            }
            if (requiresAuth && !principalId) {
                return refuse(authentication.failure?.code || 'proxy_auth_required', 'authenticated wallet proxy request required');
            }
            if (policy === OPERATOR && principalId !== operatorPrincipal) {
                return refuse('proxy_forbidden', 'operator required');
            }
            const cost = ['owned_fence_status', 'wallet_subscribe'].includes(parsed.method)
                ? Math.max(4, RPC_FLEET.length) : 1;
            if (!charge(fenceStatusSource, principalId, cost)
                || (parsed.method === 'wallet_subscribe' && !subscriptionBudget(principalId))) {
                return refuse('proxy_rate_limited', 'request budget exceeded');
            }

            const atomicProxyError = atomicRpcProxyError(parsed);
            if (atomicProxyError) {
                safeWsSend(ws, JSON.stringify(responseEnvelope(
                    parsed.id,
                    false,
                    null,
                    atomicProxyError,
                    [],
                )));
                return;
            }

            if (parsed.method === 'wallet_subscribe') {
                if (ws.readyState !== WebSocket.OPEN) return;
                if (walletSubscriptions.size >= MAX_WALLET_SUBSCRIPTIONS_PER_WS) {
                    safeWsSend(ws, JSON.stringify(responseEnvelope(
                        parsed.id,
                        false,
                        null,
                        {
                            code: 'proxy_wallet_subscribe_limit',
                            message: `wallet subscription limit per connection (${MAX_WALLET_SUBSCRIPTIONS_PER_WS}) exceeded`,
                        },
                        [],
                    )));
                    return;
                }
                if (activeWalletSubscriptionsGlobal >= MAX_WALLET_SUBSCRIPTIONS_GLOBAL) {
                    safeWsSend(ws, JSON.stringify(responseEnvelope(
                        parsed.id,
                        false,
                        null,
                        {
                            code: 'proxy_wallet_subscribe_limit',
                            message: `global wallet subscription limit (${MAX_WALLET_SUBSCRIPTIONS_GLOBAL}) exceeded`,
                        },
                        [],
                    )));
                    return;
                }
                try {
                    const subscription = startWalletSubscription(ws, parsed, walletSubscriptions, MAX_READ_FANOUT);
                    subscription.principal = principalId;
                    activeWalletSubscriptionsGlobal += 1;
                    safeWsSend(ws, JSON.stringify(responseEnvelope(
                        parsed.id,
                        true,
                        {
                            schema: 'postfiat-wallet-subscription-v1',
                            subscription_id: subscription.id,
                            interval_ms: subscription.params.interval_ms,
                            push_method: 'wallet_update',
                        },
                        null,
                        [{
                            event_type: 'proxy_wallet_feed',
                            subject: subscription.id,
                            message: 'wallet feed subscription started',
                        }],
                    )));
                } catch (error) {
                    safeWsSend(ws, JSON.stringify(responseEnvelope(
                        parsed.id,
                        false,
                        null,
                        {
                            code: 'proxy_wallet_subscribe_failed',
                            message: 'could not start wallet feed',
                        },
                        [],
                    )));
                }
                return;
            }

            if (parsed.method === 'wallet_unsubscribe') {
                const subscriptionId = parsed.params?.subscription_id;
                const subscription = walletSubscriptions.get(subscriptionId);
                if (subscription && subscription.principal !== principalId) {
                    return refuse('proxy_forbidden', 'subscription access denied');
                }
                if (subscription) {
                    stopWalletSubscription(subscription);
                    walletSubscriptions.delete(subscriptionId);
                    activeWalletSubscriptionsGlobal = Math.max(0, activeWalletSubscriptionsGlobal - 1);
                }
                safeWsSend(ws, JSON.stringify(responseEnvelope(
                    parsed.id,
                    true,
                    {
                        subscription_id: subscriptionId || null,
                        unsubscribed: !!subscription,
                    },
                    null,
                    [],
                )));
                return;
            }

            if (requiresAuth) {
                const admission = await queueMutationAdmission(principalId, ws);
                if (admission.code === MUTATION_CLIENT_GONE_CODE) return;
                if (admission.ok && ws.readyState !== WebSocket.OPEN) {
                    admission.release();
                    return;
                }
                if (!admission.ok) {
                    safeWsSend(ws, JSON.stringify(responseEnvelope(
                        parsed.id,
                        false,
                        null,
                        {
                            code: admission.code,
                            message: admission.code === 'proxy_mutation_rate_limited'
                                ? 'authenticated mutation rate limit exceeded'
                                : 'authenticated mutation concurrency limit exceeded',
                            retry_after_ms: admission.retry_after_ms,
                        },
                        [],
                    )));
                    return;
                }
                mutationAdmission = admission;
            }

            // S3.4: Limit concurrent connections. Use the request id so browser
            // clients resolve the pending RPC immediately instead of waiting for
            // their own timeout and retrying.
            if (activeTcpConnections >= MAX_TCP_PER_WS) {
                mutationAdmission?.release();
                safeWsSend(ws, JSON.stringify({
                    version: 'postfiat-local-rpc-v1',
                    id: parsed.id,
                    ok: false,
                    result: null,
                    error: { code: 'proxy_rate_limited', message: 'too many concurrent requests' },
                    events: []
                }));
                return;
            }

            activeTcpConnections++;
            try {
                if (requiresAuth) await forward(parsed);
                else await boundedRead(MAX_READ_FANOUT, () => forward(parsed));
            } finally {
                activeTcpConnections--;
                mutationAdmission?.release();
            }
        } catch (_) {
            const errorId = (
                parsed
                && typeof parsed === 'object'
                && !Array.isArray(parsed)
                && typeof parsed.id === 'string'
                && parsed.id.length > 0
                && Buffer.byteLength(parsed.id, 'utf8') <= PROXY_MAX_CLIENT_ID_BYTES
            )
                ? parsed.id
                : 'proxy-error';
            safeWsSend(ws, JSON.stringify({
                version: 'postfiat-local-rpc-v1',
                id: errorId,
                ok: false,
                result: null,
                error: { code: 'proxy_internal_error', message: 'internal proxy error' },
                events: [],
            }));
        }
    });

    async function forward(parsed) {
        if (parsed.method === 'owned_fence_status') {
            const response = await readFastpayFenceStatuses(parsed, undefined, undefined, fenceStatusCaller, fenceStatusSource);
            safeWsSend(ws, JSON.stringify(response));
            return;
        }

        if (isFastpayBroadcastMethod(parsed.method)) {
            try {
                const response = await broadcastFastpayMutation(parsed);
                safeWsSend(ws, JSON.stringify(response));
            } catch (e) {
                // The client gets a fixed message; the operator needs the reason.
                console.error(`FastPay broadcast unavailable method=${parsed.method} reason=${String(e?.message).slice(0, 300)}`);
                safeWsSend(ws, JSON.stringify(responseEnvelope(
                    parsed.id,
                    false,
                    null,
                    {
                        code: 'proxy_fastpay_broadcast_unavailable',
                        message: 'FastPay broadcast unavailable',
                    },
                    [],
                )));
            }
            return;
        }

        const isFastpayVote = [
            'owned_sign',
            'owned_unwrap_sign',
            'owned_sign_v3',
            'owned_unwrap_sign_v3',
            'owned_cancel_attest_v3',
        ].includes(parsed.method);
        let target;
        try {
            target = isFastpayVote
                ? await chooseOwnedVoteEndpoint(parsed, parsed.method)
                : await resolveRpcTarget(parsed.method);
            if (isFastpayVote) {
                console.log(`[fastpay-${parsed.method}] routed to ${target.endpoint.validatorId} (${target.endpoint.host}:${target.endpoint.port})`);
            }
        } catch (e) {
            safeWsSend(ws, JSON.stringify({
                version: 'postfiat-local-rpc-v1',
                id: parsed.id,
                ok: false,
                result: null,
                error: {
                    code: isFastpayVote
                        ? 'proxy_fastpay_vote_route_unavailable'
                        : 'proxy_rpc_route_unavailable',
                    message: 'could not route request',
                },
                events: []
            }));
            return;
        }

        try {
            const timeoutMs = isFinalityMethod(parsed.method)
                ? FINALITY_TCP_TIMEOUT_MS
                : TCP_TIMEOUT_MS;
            const binaryVote = parsed.method === 'owned_sign_v3'
                && walletProxyRuntime.fastpayV2?.has(target.endpoint.validatorId) && parsed.params.order_json;
            const outbound = binaryVote ? parsed : compactFastpayVoteRequest(parsed);
            const annotateProxyCapabilities = (method, rawLine) => {
                if (method !== 'owned_recovery_capabilities'
                    || !walletProxyRuntime.FASTPAY_CERTIFY_ENABLED
                    || !FASTPAY_CERTIFICATE_FINALITY_ENABLED
                    || !fastpayCertificateOutbox) {
                    return rawLine;
                }
                try {
                    const parsedReply = parseJsonWithBigInts(rawLine);
                    if (parsedReply?.ok === true && parsedReply.result
                        && typeof parsedReply.result === 'object' && !Array.isArray(parsedReply.result)) {
                        parsedReply.result = { ...parsedReply.result, durable_enqueue: true };
                        return stringifyJsonWithBigInts(parsedReply);
                    }
                } catch (_) { /* ignore malformed upstream response */ }
                return rawLine;
            };
            if (PUBLIC_READ_CACHE_METHODS.has(parsed.method)) {
                const response = await publicReadCache.read(parsed.method, parsed.params, parsed.id, async () => {
                    const forwarded = await rpcForwardLine(outbound, timeoutMs, 'default', target.endpoint);
                    return parseJsonWithBigInts(forwarded.line);
                }, `${target.endpoint.host}:${target.endpoint.port}`);
                safeWsSend(ws, addProxyRouteEvent(annotateProxyCapabilities(parsed.method, stringifyJsonWithBigInts(response)), target.route));
                return;
            }
            let line;
            if (isFastpayVote) {
                const started = performance.now();
                line = await rpcTcpRequestLine(
                    target.endpoint.host,
                    target.endpoint.port,
                    outbound,
                    timeoutMs,
                    'fastpay-vote',
                    () => ws.readyState === WebSocket.OPEN,
                );
                if (outbound !== parsed) {
                    try {
                        const compactResponse = JSON.parse(line);
                        if (
                            compactResponse?.error?.code === 'rpc_protocol_error'
                            && String(compactResponse.error.message || '').includes('order_json_gzip_base64')
                        ) {
                            line = await rpcTcpRequestLine(
                                target.endpoint.host,
                                target.endpoint.port,
                                parsed,
                                timeoutMs,
                                'fastpay-vote',
                            );
                        }
                    } catch (_) { /* preserve the original response */ }
                }
                target.route.proxy_vote_ms = performance.now() - started;
            } else if (mempoolSubmitKind(parsed.method) !== null) {
                const channel = isFinalityMethod(parsed.method) ? FINALITY_UPSTREAM_CHANNEL : 'default';
                const forwarded = await inWalletSubmitOrder(
                    target.endpoint,
                    () => rpcForwardLine(outbound, timeoutMs, channel, target.endpoint),
                );
                line = forwarded.line;
            } else {
                const forwarded = await rpcForwardLine(outbound, timeoutMs, 'default', target.endpoint);
                line = forwarded.line;
            }
            // Inject RPC capability fields into server_info responses
            if (INJECT_RPC_CAPS && parsed.method === 'server_info') {
                try {
                    const resp = JSON.parse(line);
                    if (resp.ok && resp.result) {
                        if (!resp.result.rpc) resp.result.rpc = {};
                        Object.assign(resp.result.rpc, RPC_CAPS);
                        safeWsSend(ws, JSON.stringify(resp));
                        return;
                    }
                } catch (e) { /* fall through to send raw line */ }
            }
            if (isFinalityMethod(parsed.method)) {
                try {
                    const finalityResponse = JSON.parse(line);
                    if (finalityResponse?.ok === true) {
                        clearFastpayFleetStatusCache();
                        clearFastpayCommitteeCache();
                        if (parsed.method === 'mempool_submit_fastlane_primary_finality') {
                            notifyWalletSubscribersForOwnedApply({
                                method: parsed.method,
                                request: parsed,
                                result: finalityResponse.result,
                            });
                        }
                    }
                } catch (_) { /* ignore malformed upstream response */ }
            }
            safeWsSend(ws, addProxyRouteEvent(annotateProxyCapabilities(parsed.method, line), target.route));
        } catch (initialError) {
            // S3.3: Don't leak internal error details — send generic message
            safeWsSend(ws, JSON.stringify({
                version: 'postfiat-local-rpc-v1',
                id: parsed.id,
                ok: false,
                result: null,
                error: initialError?.transportClass === 'rpc_upstream_busy'
                    ? {
                        code: 'proxy_upstream_busy',
                        message: 'validators are busy; nothing was sent',
                        retry_after_ms: UPSTREAM_BUSY_RETRY_AFTER_MS,
                    }
                    : { code: 'proxy_connection_error', message: 'could not connect to RPC server' },
                events: []
            }));
        }
    }
});

if (require.main === module) {
    if (FASTPAY_CERTIFICATE_FINALITY_ENABLED) require('./fastpay-recovery').checkFilingEncoder();
    startMutationAdmissionPruner();
    startFastpayRouteWarmup();
    startProposerRefresh();
    startFastpayCertificateRecovery();
    const navswapStoreLoad = loadNavswapRunStore();
    const navswapIdempotencyStoreLoad = loadNavswapIdempotencyStore();
    const startupShieldedSwapConfig = shieldedNavswapSwapConfig();
    const legacyStartup = legacyShieldedCertificationStartup(shieldedNavswapIngressConfig());
    if (legacyStartup.warning) console.warn(legacyStartup.line);
    else console.log(legacyStartup.line);
    const startupCertifierLoop = startupShieldedSwapConfig.certifier_loop?.enabled
        ? startShieldedCertifierLoop(startupShieldedSwapConfig)
        : null;
    if (startupCertifierLoop) {
        startupCertifierLoop.done.catch((error) => {
            console.error(`Shielded certifier loop exited before use: ${error.message || error}`);
        });
    }
    let shuttingDown = false;
    const shutdown = (signal) => {
        if (shuttingDown) return;
        shuttingDown = true;
        console.log(`Wallet proxy received ${signal}; draining listeners and durable workers.`);
        try { stopWsHeartbeat(); } catch (_) { /* best effort */ }
        try { stopMutationAdmissionPruner(); } catch (_) { /* best effort */ }
        try { walletProxyRuntime.closeNavcoinExportRelayJobs?.(); } catch (_) { /* best effort */ }
        try { walletProxyRuntime.closeNavcoinReturnRelayJobs?.(); } catch (_) { /* best effort */ }
        try { walletProxyRuntime.closePnokFixWalletJobs?.(); } catch (_) { /* best effort */ }
        try { walletProxyRuntime.closeTrustlessBridgeJobs?.(); } catch (_) { /* best effort */ }
        try { stopUpstreamRpc(); } catch (_) { /* best effort */ }
        try {
            closeWebSocketClientsGracefully(wss, WS_SHUTDOWN_GRACE_MS);
            wss.close();
        } catch (_) { /* best effort */ }
        // Upgraded WebSocket/long-poll clients can keep Node's close callback
        // pending even after they have been terminated. Durable workers have
        // already received SIGTERM above, so finish the service stop cleanly
        // after a short bounded drain rather than making systemd report a
        // false crash on every intentional restart.
        const forced = setTimeout(() => process.exit(0), 3_000);
        forced.unref?.();
        server.close(() => {
            clearTimeout(forced);
            process.exit(0);
        });
        server.closeIdleConnections?.();
        const closeLingering = setTimeout(() => server.closeAllConnections?.(), 1_000);
        closeLingering.unref?.();
    };
    process.once('SIGTERM', () => shutdown('SIGTERM'));
    process.once('SIGINT', () => shutdown('SIGINT'));
    server.listen(LISTEN_PORT, LISTEN_HOST, () => {
        console.log(`PostFiat RPC proxy listening on ${LISTEN_HOST}:${LISTEN_PORT} -> ${RPC_HOST}:${RPC_PORT}`);
        if (startupCertifierLoop) {
            console.log(
                `Shielded certifier loop: warming pid=${startupCertifierLoop.child.pid} `
                + `ready=${startupCertifierLoop.ready_file} start_height=${startupCertifierLoop.start_height}`,
            );
        }
        if (navswapStoreLoad.enabled) {
            console.log(
                `NAVSwap run store: ${navswapStoreLoad.path} `
                + `(loaded ${navswapStoreLoad.loaded_count}, interrupted ${navswapStoreLoad.interrupted_count || 0})`,
            );
        } else {
            console.log('NAVSwap run store: disabled');
        }
        if (navswapIdempotencyStoreLoad.enabled) {
            console.log(
                `NAVSwap idempotency store: ${navswapIdempotencyStoreLoad.path} `
                + `(loaded ${navswapIdempotencyStoreLoad.loaded_count}, expired ${navswapIdempotencyStoreLoad.expired_count || 0})`,
            );
        } else {
            console.log('NAVSwap idempotency store: disabled');
        }
        if (RPC_FLEET_CONFIGURED) {
            console.log(`RPC forwarding: enabled across ${RPC_FLEET.length} validators`);
        } else {
            console.log(`RPC forwarding: single upstream ${RPC_HOST}:${RPC_PORT}`);
        }
        console.log(`Upstream RPC keep-alive: ${ENABLE_UPSTREAM_KEEPALIVE
            ? `enabled; finality submits use up to ${FINALITY_CONNECTIONS_PER_VALIDATOR} connections per validator, `
                + `a request waits at most ${UPSTREAM_WAIT_MS}ms for one`
            : 'disabled'}`);
        console.log(`Mutation slots: ${MUTATION_CONCURRENCY}; up to ${MUTATION_QUEUE_LIMIT} mutations (HTTP and WebSocket) `
            + `wait ${MUTATION_QUEUE_WAIT_MS}ms for one`);
        console.log(`Finality RPC timeout: ${FINALITY_TCP_TIMEOUT_MS}ms`);
        if (ALLOWED_ORIGINS.length > 0) {
            console.log(`Allowed origins: ${ALLOWED_ORIGINS.join(', ')}`);
        } else {
            console.log('Origin checking: disabled (all origins allowed)');
        }
    });
}

module.exports = {
    DEFAULT_RPC_FLEET,
    FINALITY_TCP_TIMEOUT_MS,
    LISTEN_HOST,
    MAX_WALLET_SUBSCRIPTIONS_GLOBAL,
    MAX_WALLET_SUBSCRIPTIONS_PER_WS,
    MAX_WS_CONNECTIONS,
    MAX_WS_CONNECTIONS_PER_IP,
    MAX_WS_OUTBOUND_BUFFERED_BYTES,
    safeWsSend,
    MUTATION_RATE_MAX_PRINCIPALS,
    WS_HEARTBEAT_INTERVAL_MS,
    WS_SHUTDOWN_GRACE_MS,
    TRUST_PROXY,
    TRUSTED_PROXY_IPS,
    RPC_FLEET,
    RPC_FLEET_CONFIGURED,
    RPC_HOST,
    RPC_CAPS,
    TCP_TIMEOUT_MS,
    WALLET_STATIC_DIR,
    acquireMutationAdmission,
    atomicRpcProxyError,
    addProxyRouteEvent,
    assertVaultBridgeEvidenceMatches,
    bftQuorumThreshold,
    broadcastFastpayMutation,
    chooseOwnedVoteEndpoint,
    clearUnhealthyEndpoints,
    closeUpstreamRpcConnections,
    closeFastpayCertificateOutbox,
    stopUpstreamRpc,
    clearFastpayCommitteeCache,
    clearFastpayFleetStatusCache,
    clearMutationAdmissionForTest,
    closeWebSocketClientsGracefully,
    mutationAdmissionWaiterCountForTest,
    mutationAdmissionWindowCountForTest,
    pruneMutationAdmissionByPrincipal,
    sweepZombieWsClients,
    compactFastpayVoteRequest,
    collectFastpayFleetStatuses,
    convergedFleetGroup,
    fastpayRequestCommitteeEpoch,
    fleetFallbackCommittee,
    getActiveWalletSubscriptionRegistryStats,
    isFastpayBroadcastMethod,
    isFastpayCommitteeMember,
    isFinalityMethod,
    notifyWalletSubscribersForOwnedApply,
    parseFastpayCapabilitiesReport,
    parseFastpayCommitteeReport,
    queueMutationAdmission,
    resolveFastpayCommittee,
    httpRequestRequiresAuth,
    handleLocalSessionRequest,
    isLoopbackRemoteAddress,
    isTrustedProxyPeer,
    localSessionRequestAllowed,
    requestHasProxyHeaders,
    requestHostForOriginCheck,
    httpMutationAuthentication,
    httpMutationPrincipal,
    nativeSessions,
    PUBLIC_READ_RPC_METHODS,
    rpcRequestRequiresAuth,
    serveWalletStatic,
    validateProxyExposureConfig,
    validateLocalSessionConfig,
    buildNavswapQuoteResponse,
    buildNavswapRunResponse,
    buildShieldedCertifiedRoundArgs,
    createShieldedSwapBatchViaLocalService,
    clearNavswapDevnetFundingUsageForTest,
    clearNavswapIdempotencyForTest,
    clearNavswapRunsForTest,
    executeNavswapAtomicTemplate,
    executeNavswapDevnetPfusdcFunding,
    executeNavswapIdempotentRequest,
    executeAtomicNavswapQuote,
    executeAtomicNavswapRun,
    executeNavswapQuote: executeNavswapQuoteWithAtomic,
    executeNavswapRun,
    executeNavswapCapabilities: executeNavswapCapabilitiesWithAtomic,
    executeShieldedNavswapEgress,
    executeShieldedNavswapIngress,
    executeShieldedNavswapIngressPreflight,
    executeShieldedNavswapProverReadiness,
    executeShieldedNavswapQuote,
    executeShieldedNavswapSwap,
    executeShieldedNavswapStatus,
    executeVaultBridgeRelay,
    governedVaultBridgeRelayConfig,
    executeTransparentNavswapReadiness,
    executeTransparentNavswapRun: executeTransparentNavswapRunWithAtomic,
    loadNavswapIdempotencyStore,
    loadNavswapRunStore,
    navswapIdempotencyStorePath,
    navswapRunEvents,
    navswapRunList,
    navswapRunPublic,
    navswapRunReceipts,
    navswapRunStorePath,
    navswapRunStreamSnapshot,
    navswapTransparentOperatorConfig,
    shieldedNavswapEgressConfig,
    shieldedNavswapIngressConfig,
    shieldedNavswapSwapConfig,
    assertNoShieldedPrivateMaterial,
    computeAssetOrchardDeliveryDigest,
    resolveOrchardDepositBindingFromStatus,
    validateShieldedIngressPayload,
    ASSET_ORCHARD_DELIVERY_DOMAIN,
    ASSET_ORCHARD_DELIVERY_HASH_ALGORITHM,
    shieldedCertifiedRoundEnv,
    certifyShieldedBatchViaWarmLoop,
    startShieldedCertifierLoop,
    validateShieldedCertifierLoopReportForBatch,
    shieldedCertifierLoopBatchFile,
    shieldedPrivateEgressDisclosureFields,
    shieldedPrivateEgressDisclosureHash,
    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_PRE_CUTOVER,
    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_SOUND_V1,
    ASSET_ORCHARD_SWAP_CIRCUIT_ID_PRE_CUTOVER,
    ASSET_ORCHARD_SWAP_CIRCUIT_ID_SOUND_V1,
    resolveAssetOrchardSoundCircuitsState,
    validateShieldedPrivateEgressFile,
    validateShieldedSwapAction,
    runShieldedLaggardCatchUp,
    planTransparentNavswapWalletActions,
    prepareNavswapWalletAction,
    prepareNavswapWalletActionBatch,
    server,
    normalizeFastpayBroadcastRequest,
    normalizeAtomicTemplateParams,
    navswapBridgeConfig,
    navswapCapabilities,
    vaultBridgeRelayConfig,
    parseHttpRequestUrl,
    parseTrustedProxyIps,
    parseRpcFleet,
    parseProxyApiTokens,
    parseListenHost,
    resolveRpcTarget,
    resolveWsClientIp,
    rpcForwardLine,
    rpcTcpRequest,
    startFastpayRouteWarmup,
    startProposerRefresh,
    startFastpayCertificateRecovery,
    verifyAtomicTemplateResult,
    verifyAtomicTemplateSymmetry,
    verifyTransparentNavSubscriptionAllocation,
    waitForFastpayConvergedGroup,
    websocketOriginAllowed,
};
