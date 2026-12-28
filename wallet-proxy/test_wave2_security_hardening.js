'use strict';
require('./isolated-test-home');

// Wave 2 security hardening regressions:
// 1. Trusted-proxy X-Forwarded-Host gate on WS & HTTP origin checks
// 2. Trusted-proxy client IP wiring in owned_fence_status & native-session
// 3. /api/bridge/local-session proxy-header rejection (even from loopback)
// 4. Bounded & pruned mutationAdmissionByPrincipal
// 5. Graceful WS 1001 shutdown + zombie socket heartbeat sweep
// 6. wallet-caddy/Caddyfile.production edge deny & security headers

const assert = require('assert');
const fs = require('fs');
const http = require('http');
const path = require('path');
const { Readable } = require('stream');
const { WebSocket } = require('ws');
const { defaultRpcResult, startProxyFixture } = require('./proxy-test-fixture');

delete process.env.LISTEN_HOST;
delete process.env.ALLOWED_ORIGINS;
delete process.env.TRUST_PROXY;
delete process.env.TRUST_PROXY_IPS;
process.env.WALLET_PROXY_API_TOKEN = 'wave2-hardening-test-token-32-bytes-minimum';
process.env.WALLET_PROXY_LOCAL_SESSION_PRINCIPAL = 'default';
process.env.WALLET_PROXY_MUTATION_MAX_PRINCIPALS = '4';
process.env.WALLET_PROXY_MUTATION_RATE_LIMIT = '2';
process.env.WALLET_PROXY_MUTATION_RATE_WINDOW_MS = '1000';

const {
    MUTATION_RATE_MAX_PRINCIPALS,
    acquireMutationAdmission,
    clearMutationAdmissionForTest,
    closeWebSocketClientsGracefully,
    localSessionRequestAllowed,
    mutationAdmissionWindowCountForTest,
    parseTrustedProxyIps,
    pruneMutationAdmissionByPrincipal,
    requestHasProxyHeaders,
    resolveWsClientIp,
    server,
    sweepZombieWsClients,
    websocketOriginAllowed,
} = require('./server');
const { createNativeSessions } = require('./native-session');

const lock = (index) => index.toString(16).padStart(96, '0');
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function httpRequest(port, method, pathname, headers = {}, body = null) {
    return new Promise((resolve, reject) => {
        const payload = body === null ? '' : JSON.stringify(body);
        const req = http.request({
            host: '127.0.0.1',
            port,
            path: pathname,
            method,
            headers: {
                ...(body !== null ? { 'content-type': 'application/json', 'content-length': Buffer.byteLength(payload) } : {}),
                ...headers,
            },
        }, (res) => {
            let raw = '';
            res.setEncoding('utf8');
            res.on('data', (chunk) => { raw += chunk; });
            res.on('end', () => {
                let parsed = null;
                try { parsed = JSON.parse(raw); } catch (_) { /* non-json */ }
                resolve({ statusCode: res.statusCode, headers: res.headers, body: parsed, raw });
            });
        });
        req.on('error', reject);
        req.end(payload);
    });
}

function openWsExpectingFailure(url, headers) {
    return new Promise((resolve, reject) => {
        const ws = new WebSocket(url, { headers });
        const timer = setTimeout(() => {
            ws.terminate();
            reject(new Error('WS upgrade timed out'));
        }, 5_000);
        ws.once('open', () => {
            clearTimeout(timer);
            ws.close();
            resolve({ opened: true, statusCode: 101 });
        });
        ws.once('unexpected-response', (_req, res) => {
            clearTimeout(timer);
            res.resume();
            resolve({ opened: false, statusCode: res.statusCode });
        });
        ws.once('error', () => {});
    });
}

async function testTrustedProxyForwardedHostGate() {
    const trustedLoopback = parseTrustedProxyIps(true, '');
    const untrustedEmpty = parseTrustedProxyIps(false, '');

    // Direct client spoofing X-Forwarded-Host must NEVER bypass origin check.
    assert.strictEqual(websocketOriginAllowed({
        socket: { remoteAddress: '198.51.100.9' },
        headers: {
            origin: 'https://attacker.example',
            host: 'wallet.example',
            'x-forwarded-host': 'attacker.example',
        },
    }, trustedLoopback), false, 'untrusted peer spoofing X-Forwarded-Host must be rejected');

    // Even loopback peer cannot use X-Forwarded-Host when TRUST_PROXY is off.
    assert.strictEqual(websocketOriginAllowed({
        socket: { remoteAddress: '127.0.0.1' },
        headers: {
            origin: 'https://attacker.example',
            host: 'wallet.example',
            'x-forwarded-host': 'attacker.example',
        },
    }, untrustedEmpty), false, 'loopback peer must not trust X-Forwarded-Host when TRUST_PROXY=false');

    // Trusted proxy peer MAY use X-Forwarded-Host, and only exact origin matches pass.
    assert.strictEqual(websocketOriginAllowed({
        socket: { remoteAddress: '::ffff:127.0.0.1' },
        headers: {
            origin: 'https://wallet-edge.example',
            host: 'wallet-proxy:8080',
            'x-forwarded-host': 'wallet-edge.example',
        },
    }, trustedLoopback), true, 'trusted proxy X-Forwarded-Host matching Origin should be allowed');

    assert.strictEqual(websocketOriginAllowed({
        socket: { remoteAddress: '127.0.0.1' },
        headers: {
            origin: 'https://attacker.example',
            host: 'wallet-proxy:8080',
            'x-forwarded-host': 'wallet-edge.example',
        },
    }, trustedLoopback), false, 'trusted proxy X-Forwarded-Host mismatching Origin must be rejected');

    // Ambiguous comma-separated or multi-valued X-Forwarded-Host must fail closed even from a trusted proxy.
    assert.strictEqual(websocketOriginAllowed({
        socket: { remoteAddress: '127.0.0.1' },
        headers: {
            origin: 'https://attacker.example',
            host: 'wallet-proxy:8080',
            'x-forwarded-host': 'attacker.example, wallet-edge.example',
        },
    }, trustedLoopback), false, 'comma-separated X-Forwarded-Host must fail closed');
    assert.strictEqual(websocketOriginAllowed({
        socket: { remoteAddress: '127.0.0.1' },
        headers: {
            origin: 'https://wallet-edge.example',
            host: 'wallet-proxy:8080',
            'x-forwarded-host': ['attacker.example', 'wallet-edge.example'],
        },
    }, trustedLoopback), false, 'multi-header X-Forwarded-Host must fail closed');

    // Live check with TRUST_PROXY=false: WS upgrade & HTTP mutation reject spoofed X-Forwarded-Host.
    await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
    const port = server.address().port;
    try {
        const wsSpoof = await openWsExpectingFailure(`ws://127.0.0.1:${port}`, {
            origin: 'https://attacker.example',
            host: `127.0.0.1:${port}`,
            'x-forwarded-host': 'attacker.example',
        });
        assert.strictEqual(wsSpoof.opened, false);
        assert.strictEqual(wsSpoof.statusCode, 403);

        const httpSpoof = await httpRequest(port, 'POST', '/api/bridge/relay', {
            authorization: `Bearer ${process.env.WALLET_PROXY_API_TOKEN}`,
            origin: 'https://attacker.example',
            host: `127.0.0.1:${port}`,
            'x-forwarded-host': 'attacker.example',
        }, {});
        assert.strictEqual(httpSpoof.statusCode, 403);
    } finally {
        await new Promise((resolve) => server.close(resolve));
    }
    console.log('PASS 1: X-Forwarded-Host gated on TRUSTED_PROXY_IPS for WS and HTTP');
}

async function testLocalSessionProxyHeaderRejection() {
    assert.strictEqual(requestHasProxyHeaders({ headers: {} }), false);
    assert.strictEqual(requestHasProxyHeaders({ headers: { 'X-Forwarded-For': '203.0.113.1' } }), true);
    assert.strictEqual(requestHasProxyHeaders({ headers: { 'x-forwarded-host': 'localhost' } }), true);
    assert.strictEqual(requestHasProxyHeaders({ headers: { 'x-forwarded-proto': 'https' } }), true);
    assert.strictEqual(requestHasProxyHeaders({ headers: { Forwarded: 'for=203.0.113.1' } }), true);

    assert.strictEqual(localSessionRequestAllowed({
        socket: { remoteAddress: '127.0.0.1' },
        headers: { host: 'localhost:8080', 'sec-fetch-site': 'same-origin' },
    }), true);

    for (const [headerName, headerValue] of [
        ['x-forwarded-for', '127.0.0.1'],
        ['x-forwarded-host', 'localhost:8080'],
        ['x-forwarded-proto', 'https'],
        ['forwarded', 'for=127.0.0.1;proto=https'],
        ['x-real-ip', '203.0.113.5'],
        ['via', '1.1 caddy'],
        ['X-Forwarded-For', ''],
    ]) {
        assert.strictEqual(localSessionRequestAllowed({
            socket: { remoteAddress: '127.0.0.1' },
            headers: {
                host: 'localhost:8080',
                'sec-fetch-site': 'same-origin',
                [headerName]: headerValue,
            },
        }), false, `/api/bridge/local-session must reject ${headerName}`);
    }

    // Live HTTP test even with TRUST_PROXY=true.
    const fixture = await startProxyFixture({
        env: {
            TRUST_PROXY: 'true',
            WALLET_PROXY_API_TOKEN: process.env.WALLET_PROXY_API_TOKEN,
            WALLET_PROXY_LOCAL_SESSION_PRINCIPAL: 'default',
        },
    });
    try {
        const direct = await httpRequest(fixture.port, 'GET', '/api/bridge/local-session', {
            host: `127.0.0.1:${fixture.port}`,
            'sec-fetch-site': 'same-origin',
        });
        assert.strictEqual(direct.statusCode, 200);
        assert.strictEqual(direct.body.ok, true);

        for (const extra of [
            { 'x-forwarded-for': '203.0.113.5' },
            { 'x-forwarded-host': `127.0.0.1:${fixture.port}` },
            { 'x-forwarded-proto': 'https' },
            { forwarded: 'for=203.0.113.5;proto=https' },
        ]) {
            const proxied = await httpRequest(fixture.port, 'GET', '/api/bridge/local-session', {
                host: `127.0.0.1:${fixture.port}`,
                'sec-fetch-site': 'same-origin',
                ...extra,
            });
            assert.strictEqual(proxied.statusCode, 403, `expected 403 for ${JSON.stringify(extra)}`);
            assert.strictEqual(proxied.body.code, 'local_session_forbidden');
        }
    } finally {
        await fixture.close();
    }
    console.log('PASS 2: /api/bridge/local-session rejects all forwarded proxy headers even over loopback');
}

async function testTrustedProxyFenceStatusIsolation() {
    const runFenceCheck = async (trustProxy) => {
        const fixture = await startProxyFixture({
            fleetSize: 2,
            env: {
                TRUST_PROXY: trustProxy ? 'true' : 'false',
                FASTPAY_FENCE_STATUS_SOURCE_BURST: '1',
                FASTPAY_FENCE_STATUS_SOURCE_REFILL_MS: '600000',
            },
            rpcHandler(request) {
                if (request.method !== 'owned_fence_status') return defaultRpcResult(request);
                return {
                    ok: true,
                    result: { lock_id: request.params.lock_id, validator_id: request.id, signature_hex: 'ab' },
                };
            },
        });
        const sockets = [];
        let seq = 0;
        const connectWithXff = async (xff) => {
            const ws = new WebSocket(fixture.url, { headers: { 'x-forwarded-for': xff } });
            sockets.push(ws);
            await new Promise((resolve, reject) => { ws.once('open', resolve); ws.once('error', reject); });
            return (lockId) => new Promise((resolve, reject) => {
                const id = `fence-${seq++}`;
                const timer = setTimeout(() => reject(new Error(`timeout ${id}`)), 5_000);
                const onMsg = (data) => {
                    const parsed = JSON.parse(data.toString('utf8'));
                    if (parsed.id !== id) return;
                    clearTimeout(timer);
                    ws.off('message', onMsg);
                    resolve(parsed);
                };
                ws.on('message', onMsg);
                ws.send(JSON.stringify({
                    version: 'postfiat-local-rpc-v1',
                    id,
                    method: 'owned_fence_status',
                    params: { lock_id: lockId },
                }));
            });
        };
        try {
            const askA = await connectWithXff('198.51.100.1, 203.0.113.10');
            const askA2 = await connectWithXff('192.0.2.1, 203.0.113.10');
            const askB = await connectWithXff('203.0.113.20');
            assert.strictEqual((await askA(lock(1))).ok, true);
            const secondA = await askA2(lock(2));
            assert.strictEqual(secondA.ok, false);
            assert.strictEqual(secondA.error.code, 'proxy_fence_status_busy');
            const firstB = await askB(lock(3));
            return firstB;
        } finally {
            sockets.forEach((ws) => ws.close());
            await fixture.close();
        }
    };

    // Behind trusted proxy: client A cannot starve client B.
    const trustedB = await runFenceCheck(true);
    assert.strictEqual(trustedB.ok, true, 'TRUST_PROXY=true must isolate fenceStatusSource per client IP');

    // With TRUST_PROXY=false: fail closed to loopback peer IP (spoofed XFF shares budget).
    const untrustedB = await runFenceCheck(false);
    assert.strictEqual(untrustedB.ok, false, 'TRUST_PROXY=false must fail closed and ignore XFF');
    assert.strictEqual(untrustedB.error.code, 'proxy_fence_status_busy');
    console.log('PASS 3: owned_fence_status uses resolveWsClientIp with fail-closed default');
}

async function testTrustedProxyNativeSessionIsolation() {
    const baseEnv = {
        WALLET_PROXY_NATIVE_SESSION_ORIGIN: 'https://wallet.example.test',
        WALLET_PROXY_NATIVE_SESSION_SECRET: 'wave2-native-session-secret-32-bytes-minimum',
        WALLET_PROXY_NATIVE_SESSION_CHAIN_ID: 'postfiat-wan-devnet-2',
        WALLET_PROXY_NATIVE_SESSION_GENESIS_HASH: 'aa'.repeat(48),
        WALLET_PROXY_NATIVE_SESSION_OPEN_RATE_LIMIT: '1',
        WALLET_PROXY_NATIVE_SESSION_OPEN_RATE_WINDOW_MS: '60000',
    };
    const makeReq = (remoteAddress, xff) => {
        const req = Readable.from([Buffer.from('{not-json')]);
        req.method = 'POST';
        req.headers = xff ? { 'x-forwarded-for': xff } : {};
        req.socket = { remoteAddress };
        return req;
    };

    // Trusted proxy mode: isolated per client IP + audit log records resolved IP.
    const trustedLogs = [];
    const trustedIps = parseTrustedProxyIps(true, '');
    const trustedNative = createNativeSessions({
        env: baseEnv,
        log: (line) => trustedLogs.push(JSON.parse(line)),
        resolveClientIp: (req) => resolveWsClientIp(req, trustedIps),
    });

    const a1 = await trustedNative.open(makeReq('::ffff:127.0.0.1', '198.51.100.1, 203.0.113.10'));
    assert.strictEqual(a1.statusCode, 400); // admitted to open, failed JSON parse
    const a2 = await trustedNative.open(makeReq('127.0.0.1', '192.0.2.1, 203.0.113.10'));
    assert.strictEqual(a2.statusCode, 429);
    assert.strictEqual(a2.body.code, 'native_session_rate_limited');
    const b1 = await trustedNative.open(makeReq('127.0.0.1', '203.0.113.20'));
    assert.strictEqual(b1.statusCode, 400, 'client B behind trusted proxy must have independent open budget');
    assert.deepStrictEqual(
        trustedLogs.map((entry) => [entry.source, entry.outcome]),
        [
            ['203.0.113.10', 'invalid_json'],
            ['203.0.113.10', 'native_session_rate_limited'],
            ['203.0.113.20', 'invalid_json'],
        ],
    );

    // Fail-closed mode (TRUST_PROXY=false): XFF ignored, peer IP used for budget & audit.
    const untrustedLogs = [];
    const emptyIps = parseTrustedProxyIps(false, '');
    const untrustedNative = createNativeSessions({
        env: baseEnv,
        log: (line) => untrustedLogs.push(JSON.parse(line)),
        resolveClientIp: (req) => resolveWsClientIp(req, emptyIps),
    });
    const u1 = await untrustedNative.open(makeReq('127.0.0.1', '203.0.113.10'));
    assert.strictEqual(u1.statusCode, 400);
    const u2 = await untrustedNative.open(makeReq('127.0.0.1', '203.0.113.20'));
    assert.strictEqual(u2.statusCode, 429, 'TRUST_PROXY=false must fail closed on native-session open');
    assert.deepStrictEqual(
        untrustedLogs.map((entry) => [entry.source, entry.outcome]),
        [
            ['127.0.0.1', 'invalid_json'],
            ['127.0.0.1', 'native_session_rate_limited'],
        ],
    );
    console.log('PASS 4: native-session open rate-limit & audit log use trusted-proxy client IP resolver');
}

function testMutationAdmissionBoundedAndPruned() {
    assert.strictEqual(MUTATION_RATE_MAX_PRINCIPALS, 4);
    clearMutationAdmissionForTest();

    // Fill to cap (4 principals): p0 hits its full rate limit (2/2) while p1..p3 hold live windows.
    for (let i = 0; i < 2; i += 1) {
        const adm = acquireMutationAdmission('native:p0', 1000);
        assert.strictEqual(adm.ok, true);
        adm.release();
    }
    const throttledBefore = acquireMutationAdmission('native:p0', 1050);
    assert.strictEqual(throttledBefore.ok, false);
    assert.strictEqual(throttledBefore.code, 'proxy_mutation_rate_limited');

    for (const id of ['native:p1', 'native:p2', 'native:p3']) {
        const adm = acquireMutationAdmission(id, 1050);
        assert.strictEqual(adm.ok, true);
        adm.release();
    }
    assert.strictEqual(mutationAdmissionWindowCountForTest(), 4);

    // Capacity pressure from brand-new principals must FAIL CLOSED rather than
    // evicting live windows and resetting rate limits.
    for (let i = 4; i < 20; i += 1) {
        const refused = acquireMutationAdmission(`native:p${i}`, 1100);
        assert.strictEqual(refused.ok, false);
        assert.strictEqual(refused.code, 'proxy_mutation_rate_limited');
        assert(refused.retry_after_ms > 0);
        assert.strictEqual(
            mutationAdmissionWindowCountForTest(),
            MUTATION_RATE_MAX_PRINCIPALS,
            'table size must remain strictly bounded at MUTATION_RATE_MAX_PRINCIPALS',
        );
    }

    // Previously throttled principal p0 must STILL be rate-limited (no reset under capacity pressure).
    const throttledAfter = acquireMutationAdmission('native:p0', 1100);
    assert.strictEqual(throttledAfter.ok, false);
    assert.strictEqual(throttledAfter.code, 'proxy_mutation_rate_limited');

    // Advancing past MUTATION_RATE_WINDOW_MS (1000ms) prunes expired windows and admits new principals.
    const admittedAfterExpiry = acquireMutationAdmission('native:fresh', 2500);
    assert.strictEqual(admittedAfterExpiry.ok, true);
    admittedAfterExpiry.release();
    assert.strictEqual(mutationAdmissionWindowCountForTest(), 1);

    pruneMutationAdmissionByPrincipal(4000);
    assert.strictEqual(mutationAdmissionWindowCountForTest(), 0);
    clearMutationAdmissionForTest();
    console.log('PASS 5: mutationAdmissionByPrincipal prunes expired entries and fails closed without resetting live limits');
}

async function testGracefulWsShutdownAndZombieSweep() {
    // (a) Unit test zombie socket heartbeat sweep.
    const actions = [];
    const aliveClient = {
        isAlive: true,
        readyState: WebSocket.OPEN,
        ping() { actions.push('alive:ping'); },
        terminate() { actions.push('alive:terminate'); },
    };
    const zombieClient = {
        isAlive: true,
        readyState: WebSocket.OPEN,
        ping() { actions.push('zombie:ping'); },
        terminate() { actions.push('zombie:terminate'); },
    };
    const fakeWss = { clients: new Set([aliveClient, zombieClient]) };
    assert.strictEqual(sweepZombieWsClients(fakeWss), 0);
    assert.strictEqual(aliveClient.isAlive, false);
    assert.strictEqual(zombieClient.isAlive, false);
    // Alive client responds with pong; zombie does not.
    aliveClient.isAlive = true;
    assert.strictEqual(sweepZombieWsClients(fakeWss), 1);
    assert.deepStrictEqual(actions, ['alive:ping', 'zombie:ping', 'alive:ping', 'zombie:terminate']);

    // (b) Unit test graceful 1001 close with fallback terminate for stuck client.
    const closeEvents = [];
    const stuckClient = {
        readyState: WebSocket.OPEN,
        close(code, reason) { closeEvents.push(['close', code, reason]); },
        terminate() {
            closeEvents.push(['terminate']);
            this.readyState = WebSocket.CLOSED;
        },
    };
    const timer = closeWebSocketClientsGracefully({ clients: new Set([stuckClient]) }, 30);
    assert(timer !== null);
    assert.deepStrictEqual(closeEvents, [['close', 1001, 'proxy shutting down']]);
    await sleep(60);
    assert.deepStrictEqual(closeEvents, [['close', 1001, 'proxy shutting down'], ['terminate']]);

    // (c) End-to-end SIGTERM test against live server.js: client receives WS 1001 Going Away.
    const fixture = await startProxyFixture({
        env: { WALLET_PROXY_WS_SHUTDOWN_GRACE_MS: '500' },
    });
    try {
        const ws = new WebSocket(fixture.url);
        await new Promise((resolve, reject) => { ws.once('open', resolve); ws.once('error', reject); });
        const closed = new Promise((resolve, reject) => {
            const t = setTimeout(() => reject(new Error('WS close frame timed out')), 5_000);
            ws.once('close', (code, reason) => {
                clearTimeout(t);
                resolve({ code, reason: reason.toString('utf8') });
            });
        });
        await fixture.close();
        const wsClose = await closed;
        assert.strictEqual(wsClose.code, 1001, `expected WS 1001 Going Away, got ${wsClose.code}`);
        assert.strictEqual(wsClose.reason, 'proxy shutting down');
    } finally {
        await fixture.close();
    }
    console.log('PASS 6: graceful WS 1001 shutdown and zombie heartbeat sweep verified');
}

function testCaddyProductionHardening() {
    const caddy = fs.readFileSync(
        path.resolve(__dirname, '..', 'wallet-caddy', 'Caddyfile.production'),
        'utf8',
    );
    assert.match(caddy, /^\s*respond \/api\/bridge\/local-session\* 403$/m);
    assert.match(caddy, /^\s*X-Frame-Options "DENY"$/m);
    assert.match(caddy, /^\s*Permissions-Policy "camera=\(\), microphone=\(\), geolocation=\(\)"$/m);
    console.log('PASS 7: wallet-caddy/Caddyfile.production denies /api/bridge/local-session* and sets security headers');
}

async function main() {
    await testTrustedProxyForwardedHostGate();
    await testLocalSessionProxyHeaderRejection();
    await testTrustedProxyFenceStatusIsolation();
    await testTrustedProxyNativeSessionIsolation();
    testMutationAdmissionBoundedAndPruned();
    await testGracefulWsShutdownAndZombieSweep();
    testCaddyProductionHardening();
    console.log('Wave 2 security hardening suite passed');
}

main().catch((error) => {
    console.error(error);
    process.exit(1);
});
