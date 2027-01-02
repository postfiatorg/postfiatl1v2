'use strict';
require('./isolated-test-home');

const assert = require('node:assert/strict');
const http = require('node:http');
const { once } = require('node:events');
const WebSocket = require('ws');
const { defaultRpcResult, startProxyFixture } = require('./proxy-test-fixture');

const origin = 'https://wallet.example.test';
const version = 'postfiat-local-rpc-v1';
const alice = 'a'.repeat(32);
const bob = 'b'.repeat(32);
const env = {
    ALLOWED_ORIGINS: origin,
    WALLET_PROXY_API_TOKEN: '',
    WALLET_PROXY_API_TOKENS_JSON: JSON.stringify({ alice, bob }),
    WALLET_PROXY_OPERATOR_PRINCIPAL: 'bob',
    MAX_WS_CONNECTIONS: '4', MAX_WS_CONNECTIONS_PER_IP: '3',
    MAX_HTTP_REQUESTS: '2', MAX_HTTP_REQUESTS_PER_IP: '2',
    WALLET_PROXY_MAX_READ_FANOUT: '2',
    WALLET_PROXY_SUBSCRIPTIONS_PER_MINUTE: '1',
    FASTPAY_ROUTE_WARMUP_ENABLED: 'false',
};

function connect(url, options = {}, protocols = []) {
    return new Promise((resolve, reject) => {
        const ws = new WebSocket(url, protocols, { origin, handshakeTimeout: 3000, ...options });
        ws.once('error', reject);
        ws.once('unexpected-response', (_, response) => {
            response.resume();
            reject(Object.assign(new Error('upgrade refused'), { status: response.statusCode }));
        });
        ws.once('open', () => resolve(ws));
    });
}

let sequence = 0;
function rpc(ws, method, fields = {}) {
    const id = String(++sequence);
    return new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error('no response to ' + method)), 4000);
        const receive = data => {
            const message = JSON.parse(data);
            if (message.id !== id) return;
            ws.off('message', receive);
            clearTimeout(timer);
            resolve(message);
        };
        ws.on('message', receive);
        ws.send(JSON.stringify({ version, id, method, params: {}, ...fields }));
    });
}

async function testHttp(fixture) {
    const url = 'http://127.0.0.1:' + fixture.port;
    const pending = http.request(url + '/api/navswap/quotes', {
        method: 'POST', headers: { origin, 'content-length': '2', expect: '100-continue' },
    });
    pending.on('error', () => {});
    try {
        pending.flushHeaders();
        await once(pending, 'continue');
        pending.write('{');
        assert.equal((await fetch(url + '/healthz')).status, 429);
        const headers = { origin, authorization: 'Bearer ' + alice };
        const reserved = await fetch(url + '/api/bridge/withdrawals?owner=unknown', { headers });
        assert.equal(reserved.status, 200);
        pending.end('}');
        const [response] = await once(pending, 'response');
        response.resume();
        await once(response, 'end');
        assert.equal((await fetch(url + '/healthz')).status, 200);
    } finally {
        pending.destroy();
    }
}

async function main() {
    const forwarded = [];
    const fixture = await startProxyFixture({
        env, fleetSize: 3,
        rpcHandler(request) {
            forwarded.push(request);
            return defaultRpcResult(request);
        },
    });
    const sockets = [];
    const headers = { authorization: 'Bearer ' + alice };
    try {
        await testHttp(fixture);
        const url = fixture.url + '/rpc';
        for (const [options, status] of [
            [{ origin: undefined }, 403],
            [{ origin: 'http://127.0.0.1:' + fixture.port }, 403],
            [{ protocolVersion: 8 }, 400],
            [{ headers: { authorization: 'Bearer wrong' } }, 401],
        ]) await assert.rejects(connect(url, options), { status });
        await assert.rejects(connect(url, {}, ['unknown']), { status: 400 });
        await assert.rejects(connect(url + '?token=' + alice), { status: 400 });
        await assert.rejects(connect(fixture.url + '/rpc/extra', { headers }), { status: 404 });

        sockets.push(await connect(url));
        sockets.push(await connect(fixture.url + '/ws'));
        await assert.rejects(connect(url), { status: 429 }); // anonymous IP share
        sockets.push(await connect(fixture.url, { localAddress: '127.0.0.2' }));
        await assert.rejects(connect(url, { localAddress: '127.0.0.3' }), { status: 429 });
        const reserved = await connect(url, { headers }, [version]);
        sockets.push(reserved);
        assert.equal(reserved.protocol, version);
        await assert.rejects(connect(url, { headers, localAddress: '127.0.0.3' }), { status: 429 });
        assert.equal((await rpc(reserved, 'status')).ok, true);
        assert.equal((await rpc(reserved, 'future_method')).error.code, 'proxy_method_not_allowed');
        assert.equal((await rpc(sockets[0], 'constructor')).error.code, 'proxy_method_not_allowed');
        assert.equal((await rpc(reserved, 'status', { version: 'v2' })).error.code, 'proxy_invalid_request');
        assert.equal((await rpc(reserved, 'private_pool_receipts')).error.code, 'proxy_forbidden');
        assert.equal((await rpc(reserved, 'status', { proxy_auth_token: bob })).error.code, 'proxy_forbidden');
        assert.deepEqual(forwarded.map(req => req.method), ['status']);

        const read = await rpc(sockets[0], 'owned_fence_status', { params: { lock_id: '22'.repeat(48) } });
        assert.equal(read.result.fleet_count, 3);
        assert.equal(forwarded.filter(req => req.method === 'owned_fence_status').length, 2);
        const subscribe = { proxy_auth_token: alice, params: { address: 'pf' + '33'.repeat(20) } };
        const started = await rpc(sockets[0], 'wallet_subscribe', subscribe);
        assert.equal(started.ok, true);
        const params = { subscription_id: started.result.subscription_id };
        assert.equal((await rpc(sockets[0], 'wallet_unsubscribe', { params, proxy_auth_token: bob })).error.code,
            'proxy_forbidden');
        assert.equal((await rpc(sockets[0], 'wallet_unsubscribe', { params, proxy_auth_token: alice })).result.unsubscribed, true);
        assert.equal((await rpc(sockets[1], 'wallet_subscribe', subscribe)).error.code, 'proxy_rate_limited');
        assert(forwarded.every(req => !Object.hasOwn(req, 'proxy_auth_token')));
        reserved.close();
        await once(reserved, 'close');
        sockets.push(await connect(url, { headers }));
    } finally {
        sockets.forEach(socket => socket.terminate());
        await fixture.close();
    }
}

// Admission counts per clock minute. Do not let a rate test run across the change of the minute.
async function stayInsideMinute(neededMs) {
    const left = 60_000 - Date.now() % 60_000;
    if (left < neededMs) await new Promise(resolve => setTimeout(resolve, left + 50));
}

async function testRate() {
    const fixture = await startProxyFixture({
        env: { ...env, WALLET_PROXY_ANONYMOUS_RATE: '5', WALLET_PROXY_WS_MESSAGES_PER_MINUTE: '3' },
    });
    await stayInsideMinute(5_000); // the connection counts as well
    const ws = await connect(fixture.url);
    try {
        assert.equal((await rpc(ws, 'status')).ok, true);
        assert.equal((await rpc(ws, 'status')).error.code, 'proxy_rate_limited');
        assert.equal((await rpc(ws, 'status', { proxy_auth_token: alice })).ok, true);
        ws.send('{}');
        assert.equal((await once(ws, 'close'))[0], 1008);
    } finally {
        ws.terminate();
        await fixture.close();
    }
}

main().then(testRate).catch(error => {
    console.error(error);
    process.exitCode = 1;
});
