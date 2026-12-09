'use strict';

const assert = require('assert');
const net = require('net');
const WebSocket = require('ws');
const { startProxyFixture } = require('./proxy-test-fixture');
const { parseHttpRequestUrl } = require('./server');

const ALLOWED_ORIGIN = 'http://localhost:5173';
const TEST_API_TOKEN = 'p0-regression-test-token-0123456789abcdef';

function sleep(ms) {
    return new Promise((resolve) => setTimeout(resolve, ms));
}

function decodeChunkedBody(raw) {
    let offset = 0;
    let out = '';
    while (offset < raw.length) {
        const lineEnd = raw.indexOf('\r\n', offset);
        if (lineEnd < 0) break;
        const sizeHex = raw.slice(offset, lineEnd).split(';')[0].trim();
        const size = Number.parseInt(sizeHex, 16);
        if (!Number.isFinite(size) || size === 0) break;
        const chunkStart = lineEnd + 2;
        out += raw.slice(chunkStart, chunkStart + size);
        offset = chunkStart + size + 2;
    }
    return out;
}

function sendRawHttp(port, rawRequest) {
    return new Promise((resolve, reject) => {
        const socket = net.connect(port, '127.0.0.1');
        let response = '';
        const timer = setTimeout(() => {
            socket.destroy();
            reject(new Error('raw HTTP request timed out'));
        }, 5_000);
        socket.on('connect', () => {
            socket.write(rawRequest);
        });
        socket.on('data', (chunk) => {
            response += chunk.toString('utf8');
        });
        socket.on('end', () => {
            clearTimeout(timer);
            const [head, rawBody = ''] = response.split('\r\n\r\n');
            const statusLine = (head || '').split('\r\n')[0] || '';
            const statusMatch = statusLine.match(/^HTTP\/\d\.\d\s+(\d+)/);
            const isChunked = /^transfer-encoding:\s*chunked\b/im.test(head || '');
            resolve({
                status: statusMatch ? Number.parseInt(statusMatch[1], 10) : 0,
                statusLine,
                head,
                body: isChunked ? decodeChunkedBody(rawBody) : rawBody,
            });
        });
        socket.on('error', (err) => {
            clearTimeout(timer);
            reject(err);
        });
    });
}

function openWs(url, options = {}) {
    return new Promise((resolve, reject) => {
        const ws = new WebSocket(url, options);
        const timer = setTimeout(() => {
            ws.terminate();
            reject(new Error('WebSocket open timed out'));
        }, 5_000);
        ws.once('open', () => {
            clearTimeout(timer);
            ws.on('error', () => {});
            resolve(ws);
        });
        ws.once('unexpected-response', (_req, res) => {
            clearTimeout(timer);
            const err = new Error(`unexpected-response ${res.statusCode}`);
            err.statusCode = res.statusCode;
            res.resume();
            reject(err);
        });
        ws.once('error', (err) => {
            clearTimeout(timer);
            reject(err);
        });
    });
}

function closeWs(ws) {
    return new Promise((resolve) => {
        if (!ws || ws.readyState === WebSocket.CLOSED) {
            resolve();
            return;
        }
        ws.once('close', () => resolve());
        ws.close();
    });
}

function wsSendAndReceive(ws, rawPayload, match = () => true) {
    return new Promise((resolve, reject) => {
        const timer = setTimeout(() => {
            ws.off('message', onMessage);
            reject(new Error(`timed out waiting for WS response to ${rawPayload}`));
        }, 5_000);
        const onMessage = (data) => {
            const parsed = JSON.parse(data.toString('utf8'));
            if (!match(parsed)) return;
            clearTimeout(timer);
            ws.off('message', onMessage);
            resolve(parsed);
        };
        ws.on('message', onMessage);
        ws.send(rawPayload);
    });
}

async function testWsNonObjectPayloadsDoNotCrash() {
    const fixture = await startProxyFixture();
    let ws;
    try {
        ws = await openWs(fixture.url);
        for (const payload of ['null', '[]', '123', 'true', '"hello"']) {
            const response = await wsSendAndReceive(ws, payload);
            assert.strictEqual(response.ok, false, `expected ok=false for ${payload}`);
            assert.strictEqual(response.id, 'proxy-error', `expected proxy-error id for ${payload}`);
            assert.strictEqual(
                response.error?.code,
                'proxy_invalid_request',
                `expected proxy_invalid_request for ${payload}, got ${JSON.stringify(response)}`,
            );
        }

        // Verify the server is still alive and serves normal RPC + HTTP traffic.
        const statusResp = await wsSendAndReceive(
            ws,
            JSON.stringify({
                version: 'postfiat-local-rpc-v1',
                id: 'still-alive-1',
                method: 'status',
                params: {},
            }),
            (msg) => msg.id === 'still-alive-1',
        );
        assert.strictEqual(statusResp.ok, true, 'proxy must still answer status RPC after non-object WS payloads');

        const health = await sendRawHttp(
            fixture.port,
            'GET /healthz HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n',
        );
        assert.strictEqual(health.status, 200);
        console.log('PASS P0 #1: WS non-object JSON ("null", "[]", "123", etc.) returns structured error without crashing');
    } finally {
        await closeWs(ws);
        await fixture.close();
    }
}

async function testMalformedHttpPathsAndHostHeader() {
    // Unit-check parseHttpRequestUrl on control chars and edge cases.
    assert.strictEqual(parseHttpRequestUrl('//[invalid'), null);
    assert.strictEqual(parseHttpRequestUrl('//[::1'), null);
    assert.strictEqual(parseHttpRequestUrl('/\\evil.example/foo'), null);
    assert.strictEqual(parseHttpRequestUrl('/foo\x00bar'), null);
    assert.strictEqual(parseHttpRequestUrl('/foo\x1fbar'), null);
    assert.strictEqual(parseHttpRequestUrl('/foo\x7fbar'), null);
    assert.strictEqual(parseHttpRequestUrl('http://evil.example/foo'), null);
    assert.strictEqual(parseHttpRequestUrl('/healthz')?.pathname, '/healthz');
    assert.strictEqual(parseHttpRequestUrl('')?.pathname, '/');

    const fixture = await startProxyFixture();
    try {
        for (const badPath of ['//[invalid', '//[::1', '//evil.example/healthz', '/\\evil.example/healthz']) {
            const res = await sendRawHttp(
                fixture.port,
                `GET ${badPath} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n`,
            );
            assert.strictEqual(res.status, 400, `expected HTTP 400 for ${badPath}, got ${res.statusLine}`);
            const body = JSON.parse(res.body);
            assert.strictEqual(body.ok, false);
            assert.strictEqual(body.code, 'proxy_invalid_url');
        }

        // Malformed Host header must not crash URL parsing since req.url is parsed against fixed dummy origin.
        const badHost = await sendRawHttp(
            fixture.port,
            'GET /healthz HTTP/1.1\r\nHost: [::invalid\r\nConnection: close\r\n\r\n',
        );
        assert.strictEqual(badHost.status, 200, `expected HTTP 200 with bad Host header, got ${badHost.statusLine}`);
        assert.deepStrictEqual(JSON.parse(badHost.body), { status: 'ok' });

        // Server remains healthy after all malformed HTTP requests.
        const health = await sendRawHttp(
            fixture.port,
            'GET /healthz HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n',
        );
        assert.strictEqual(health.status, 200);
        console.log('PASS P0 #2: malformed HTTP paths and bad Host header return clean responses without crashing');
    } finally {
        await fixture.close();
    }
}

async function testWsConnectionCaps() {
    const fixture = await startProxyFixture({
        env: {
            MAX_WS_CONNECTIONS: '3',
            MAX_WS_CONNECTIONS_PER_IP: '2',
        },
    });
    const sockets = [];
    try {
        // An invalid upgrade handshake (missing Sec-WebSocket-Key) must not leak a WS slot.
        const badUpgrade = await sendRawHttp(
            fixture.port,
            'GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\n\r\n',
        );
        assert.strictEqual(badUpgrade.status, 400, `expected 400 for bad upgrade, got ${badUpgrade.statusLine}`);
        await sleep(50);

        // Open up to per-IP cap (2) from 127.0.0.1.
        const ws1 = await openWs(fixture.url, { localAddress: '127.0.0.1' });
        sockets.push(ws1);
        const ws2 = await openWs(fixture.url, { localAddress: '127.0.0.1' });
        sockets.push(ws2);

        // 3rd from 127.0.0.1 exceeds MAX_WS_CONNECTIONS_PER_IP=2 -> 429.
        await assert.rejects(
            openWs(fixture.url, { localAddress: '127.0.0.1' }),
            (err) => err.statusCode === 429,
            'expected 429 when exceeding MAX_WS_CONNECTIONS_PER_IP',
        );

        // 1st from 127.0.0.2 succeeds (global count now 3 = MAX_WS_CONNECTIONS).
        const ws3 = await openWs(fixture.url, { localAddress: '127.0.0.2' });
        sockets.push(ws3);

        // 2nd from 127.0.0.2 is within per-IP cap (2), but exceeds global cap (3) -> 429.
        await assert.rejects(
            openWs(fixture.url, { localAddress: '127.0.0.2' }),
            (err) => err.statusCode === 429,
            'expected 429 when exceeding MAX_WS_CONNECTIONS global cap',
        );

        // Closing a 127.0.0.1 socket frees both its per-IP slot and global slot.
        await closeWs(ws1);
        await sleep(50);
        const ws4 = await openWs(fixture.url, { localAddress: '127.0.0.1' });
        sockets.push(ws4);

        console.log('PASS P0 #3a: global and per-IP WebSocket connection caps enforce 429 and release on close');
    } finally {
        await Promise.all(sockets.map(closeWs));
        await fixture.close();
    }
}

async function testWalletSubscriptionCaps() {
    const fixture = await startProxyFixture({
        env: {
            WALLET_PROXY_API_TOKEN: TEST_API_TOKEN,
            ALLOWED_ORIGINS: ALLOWED_ORIGIN,
            MAX_WALLET_SUBSCRIPTIONS_PER_WS: '2',
            MAX_WALLET_SUBSCRIPTIONS_GLOBAL: '3',
            WALLET_SUBSCRIPTION_INTERVAL_MS: '60000',
        },
    });
    const sockets = [];
    const subscribe = (ws, id, addrSuffix) => wsSendAndReceive(
        ws,
        JSON.stringify({
            version: 'postfiat-local-rpc-v1',
            id,
            method: 'wallet_subscribe',
            proxy_auth_token: TEST_API_TOKEN,
            params: {
                address: `pf${String(addrSuffix).padStart(40, '0')}`,
                interval_ms: 60000,
            },
        }),
        (msg) => msg.id === id,
    );
    const unsubscribe = (ws, id, subscriptionId) => wsSendAndReceive(
        ws,
        JSON.stringify({
            version: 'postfiat-local-rpc-v1',
            id,
            method: 'wallet_unsubscribe',
            proxy_auth_token: TEST_API_TOKEN,
            params: { subscription_id: subscriptionId },
        }),
        (msg) => msg.id === id,
    );

    try {
        const ws1 = await openWs(fixture.url, { origin: ALLOWED_ORIGIN });
        sockets.push(ws1);
        const ws2 = await openWs(fixture.url, { origin: ALLOWED_ORIGIN });
        sockets.push(ws2);

        const sub1 = await subscribe(ws1, 'sub-1', 1);
        assert.strictEqual(sub1.ok, true, `sub-1 should succeed: ${JSON.stringify(sub1)}`);
        const sub2 = await subscribe(ws1, 'sub-2', 2);
        assert.strictEqual(sub2.ok, true, `sub-2 should succeed: ${JSON.stringify(sub2)}`);

        // 3rd subscription on ws1 exceeds MAX_WALLET_SUBSCRIPTIONS_PER_WS=2.
        const sub3 = await subscribe(ws1, 'sub-3', 3);
        assert.strictEqual(sub3.ok, false);
        assert.strictEqual(sub3.error?.code, 'proxy_wallet_subscribe_limit');

        // 1st subscription on ws2 succeeds (global count = 3 = MAX_WALLET_SUBSCRIPTIONS_GLOBAL).
        const sub4 = await subscribe(ws2, 'sub-4', 4);
        assert.strictEqual(sub4.ok, true, `sub-4 should succeed: ${JSON.stringify(sub4)}`);

        // 2nd subscription on ws2 is within per-WS cap (2) but exceeds global cap (3).
        const sub5 = await subscribe(ws2, 'sub-5', 5);
        assert.strictEqual(sub5.ok, false);
        assert.strictEqual(sub5.error?.code, 'proxy_wallet_subscribe_limit');

        // Unsubscribing on ws1 frees a global slot so ws2 can subscribe.
        const unsub1 = await unsubscribe(ws1, 'unsub-1', sub1.result.subscription_id);
        assert.strictEqual(unsub1.ok, true);
        assert.strictEqual(unsub1.result?.unsubscribed, true);

        const sub6 = await subscribe(ws2, 'sub-6', 6);
        assert.strictEqual(sub6.ok, true, `sub-6 should succeed after unsubscribe: ${JSON.stringify(sub6)}`);

        // Closing ws1 frees its remaining subscription slot globally.
        await closeWs(ws1);
        await sleep(50);

        const ws3 = await openWs(fixture.url, { origin: ALLOWED_ORIGIN });
        sockets.push(ws3);
        const sub7 = await subscribe(ws3, 'sub-7', 7);
        assert.strictEqual(sub7.ok, true, `sub-7 should succeed after ws1 close freed global slot: ${JSON.stringify(sub7)}`);

        console.log('PASS P0 #3b: per-WS and global wallet_subscribe caps enforce limits and release on unsubscribe/close');
    } finally {
        await Promise.all(sockets.map(closeWs));
        await fixture.close();
    }
}

async function main() {
    await testWsNonObjectPayloadsDoNotCrash();
    await testMalformedHttpPathsAndHostHeader();
    await testWsConnectionCaps();
    await testWalletSubscriptionCaps();
    console.log('PASS all wallet-proxy P0 crash & resource cap regressions');
}

main().catch((err) => {
    console.error(err);
    process.exit(1);
});
