'use strict';
require('./isolated-test-home');

// A mutation that finds every slot taken waits for the next one, within the
// queue's bounds, instead of being refused at once.

const assert = require('assert');
const fs = require('fs');
const http = require('http');
const net = require('net');
const os = require('os');
const path = require('path');
const { spawnSync } = require('child_process');
const WebSocket = require('ws');

const ORIGIN = 'https://wallet.example.test';
const SLOTS = 2;
const QUEUE_LIMIT = 4;
const PER_PRINCIPAL_WAIT_LIMIT = 2;
const WAIT_MS = 200;
const RATE_LIMIT = 3;
const UPSTREAM_WAIT_MS = 150;
const BUSY_RETRY_AFTER_MS = 1000;
const POLL_MS = 5;
// Well below WAIT_MS: the waiter must go because its client left, not because its wait ran out.
const LEAVE_NOTICED_MS = WAIT_MS / 2;
const tokens = {
    alpha: 'mutation-admission-queue-token-alpha-32-bytes',
    beta: 'mutation-admission-queue-token-beta-32-bytes-',
    gamma: 'mutation-admission-queue-token-gamma-32-bytes',
    delta: 'mutation-admission-queue-token-delta-32-bytes',
};

const privateActionsStore = fs.mkdtempSync(path.join(os.tmpdir(), 'mutation-admission-queue-'));
const settings = {
    WALLET_PROXY_MUTATION_CONCURRENCY: String(SLOTS),
    WALLET_PROXY_MUTATION_QUEUE_LIMIT: String(QUEUE_LIMIT),
    WALLET_PROXY_MUTATION_QUEUE_WAIT_MS: String(WAIT_MS),
    WALLET_PROXY_MUTATION_RATE_LIMIT: String(RATE_LIMIT),
    WALLET_PROXY_FINALITY_CONNECTIONS_PER_VALIDATOR: '1',
    WALLET_PROXY_UPSTREAM_WAIT_MS: String(UPSTREAM_WAIT_MS),
    WALLET_PROXY_API_TOKENS_JSON: JSON.stringify(tokens),
    WALLET_PROXY_PRIVATE_ACTIONS_CHAIN_ID: 'admission-queue-test',
    WALLET_PROXY_PRIVATE_ACTIONS_GENESIS_HASH: 'ab'.repeat(48),
    WALLET_PROXY_PRIVATE_ACTIONS_RPC_SOURCES: 'validator-a=127.0.0.1:9,validator-b=127.0.0.1:10',
    WALLET_PROXY_PRIVATE_ACTIONS_STORE: privateActionsStore,
    ALLOWED_ORIGINS: ORIGIN,
    FASTPAY_ROUTE_WARMUP_ENABLED: 'false',
};
Object.assign(process.env, settings);

const pendingWithin = (promise, ms) => Promise.race([
    promise.then((value) => ({ state: 'settled', value })),
    new Promise((resolve) => setTimeout(() => resolve({ state: 'pending' }), ms)),
]);

async function until(condition, what, withinMs = 5000) {
    const deadline = Date.now() + withinMs;
    while (!condition()) {
        if (Date.now() > deadline) throw new Error(`timed out waiting for ${what}`);
        await new Promise((resolve) => setTimeout(resolve, POLL_MS));
    }
}

async function check(name, run) {
    try {
        await run();
        console.log(`PASS ${name}`);
    } catch (error) {
        console.error(`FAIL ${name}: ${error.message.split('\n')[0]}`);
        process.exitCode = 1;
    }
}

function openWallet(port) {
    return new Promise((resolve, reject) => {
        const ws = new WebSocket(`ws://127.0.0.1:${port}`, { origin: ORIGIN });
        ws.on('open', () => resolve(ws));
        ws.on('error', reject);
    });
}

function send(ws, principal, id, method) {
    const answer = new Promise((resolve) => {
        ws.on('message', function onMessage(message) {
            const response = JSON.parse(message.toString('utf8'));
            if (response.id !== id) return;
            ws.off('message', onMessage);
            resolve(response);
        });
    });
    ws.send(JSON.stringify({
        version: 'postfiat-local-rpc-v1',
        id,
        method,
        params: { signed_transfer_json: '{}' },
        proxy_auth_token: tokens[principal],
    }));
    return answer;
}

async function main() {
    const upstreamRequests = [];
    const upstream = net.createServer((socket) => {
        socket.on('data', (chunk) => upstreamRequests.push(...chunk.toString('utf8').trim().split('\n').map((line) => JSON.parse(line).id)));
        socket.on('error', () => {});
    });
    await new Promise((resolve) => upstream.listen(0, '127.0.0.1', resolve));
    process.env.RPC_HOST = '127.0.0.1';
    process.env.RPC_PORT = String(upstream.address().port);

    const {
        acquireMutationAdmission,
        clearMutationAdmissionForTest,
        closeUpstreamRpcConnections,
        mutationAdmissionWaiterCountForTest,
        queueMutationAdmission,
        server,
    } = require('./server');
    await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
    const port = server.address().port;

    try {
        await check('a request refused only for a slot gets the next freed slot', async () => {
            clearMutationAdmissionForTest();
            const held = [acquireMutationAdmission('alpha'), acquireMutationAdmission('alpha')];
            assert.ok(held.every((admission) => admission.ok));
            const waiting = queueMutationAdmission('beta');
            assert.strictEqual((await pendingWithin(waiting, 20)).state, 'pending');
            assert.strictEqual(acquireMutationAdmission('gamma').code, 'proxy_mutation_concurrency_limited',
                'a caller that does not wait cannot take a slot from a waiting one');
            held[0].release();
            const admitted = await waiting;
            assert.deepStrictEqual([admitted.ok, admitted.principal_id], [true, 'beta']);
            assert.strictEqual(acquireMutationAdmission('gamma').code, 'proxy_mutation_concurrency_limited');
        });

        await check('a freed slot goes to the waiting principal that holds the fewest', async () => {
            clearMutationAdmissionForTest();
            const held = [acquireMutationAdmission('alpha'), acquireMutationAdmission('alpha')];
            const alphaWaiting = queueMutationAdmission('alpha');
            const betaWaiting = queueMutationAdmission('beta');
            held[0].release();
            assert.strictEqual((await betaWaiting).principal_id, 'beta');
            assert.strictEqual((await pendingWithin(alphaWaiting, 20)).state, 'pending');
            held[1].release();
            assert.strictEqual((await alphaWaiting).principal_id, 'alpha');
        });

        await check('the wait is bounded in time', async () => {
            clearMutationAdmissionForTest();
            acquireMutationAdmission('alpha'); acquireMutationAdmission('alpha');
            const started = Date.now();
            const refused = await queueMutationAdmission('beta');
            assert.strictEqual(refused.ok, false);
            assert.strictEqual(refused.code, 'proxy_mutation_concurrency_limited');
            assert.ok(Date.now() - started >= WAIT_MS - 10);
        });

        // The review of 4 December: one principal can never fill the queue.
        await check('the queue is bounded in all and per principal', async () => {
            clearMutationAdmissionForTest();
            acquireMutationAdmission('gamma'); acquireMutationAdmission('gamma');
            const waits = [queueMutationAdmission('alpha'), queueMutationAdmission('alpha')];
            const alphaThird = await pendingWithin(queueMutationAdmission('alpha'), 20);
            assert.strictEqual(alphaThird.state, 'settled', `one principal waits for at most ${PER_PRINCIPAL_WAIT_LIMIT}`);
            assert.strictEqual(alphaThird.value.code, 'proxy_mutation_concurrency_limited');
            waits.push(queueMutationAdmission('beta'), queueMutationAdmission('delta'));
            assert.strictEqual(mutationAdmissionWaiterCountForTest(), QUEUE_LIMIT);
            const overflow = await pendingWithin(queueMutationAdmission('beta'), 20);
            assert.strictEqual(overflow.state, 'settled', 'a full queue refuses at once');
            assert.strictEqual(overflow.value.code, 'proxy_mutation_concurrency_limited');
            clearMutationAdmissionForTest();
            await Promise.all(waits);
        });

        // The review of 4 December: a waiter refused at hand-over for its rate
        // limit passes the slot straight to the next waiter.
        await check('a slot a rate-limited waiter cannot take goes to the next waiter', async () => {
            clearMutationAdmissionForTest();
            for (let i = 0; i < RATE_LIMIT - 1; i += 1) acquireMutationAdmission('alpha').release();
            const held = [acquireMutationAdmission('gamma'), acquireMutationAdmission('gamma')];
            const alphaFirst = queueMutationAdmission('alpha');
            const alphaSecond = queueMutationAdmission('alpha');
            const betaWaiting = queueMutationAdmission('beta');
            held[0].release();
            const first = await alphaFirst;
            assert.strictEqual(first.ok, true);
            first.release();
            assert.strictEqual((await alphaSecond).code, 'proxy_mutation_rate_limited');
            assert.strictEqual((await betaWaiting).principal_id, 'beta');
            held[1].release();
        });

        // The review of 4 December: a wallet that leaves while waiting is
        // dropped from the queue at once; no slot or rate count is spent on it.
        await check('a wallet that leaves while waiting is dropped at once and sends nothing', async () => {
            clearMutationAdmissionForTest();
            const held = [acquireMutationAdmission('alpha'), acquireMutationAdmission('alpha')];
            const ws = await openWallet(port);
            ws.send(JSON.stringify({
                version: 'postfiat-local-rpc-v1',
                id: 'left-while-waiting',
                method: 'mempool_submit_signed_transfer',
                params: { signed_transfer_json: '{}' },
                proxy_auth_token: tokens.beta,
            }));
            await until(() => mutationAdmissionWaiterCountForTest() === 1, 'the request to wait');
            ws.terminate();
            await until(() => mutationAdmissionWaiterCountForTest() === 0, 'the waiter to be dropped', LEAVE_NOTICED_MS);
            held[0].release();
            const gamma = acquireMutationAdmission('gamma');
            assert.ok(gamma.ok, 'the freed slot was not given to the departed wallet');
            gamma.release();
            held[1].release();
            const beta = [];
            for (let i = 0; i < RATE_LIMIT; i += 1) {
                const admission = acquireMutationAdmission('beta');
                beta.push(admission.ok);
                admission.release?.();
            }
            assert.deepStrictEqual(beta, Array(RATE_LIMIT).fill(true), 'no rate count was spent on the departed wallet');
            assert.ok(!upstreamRequests.includes('left-while-waiting'));
        });

        await check('an HTTP mutation waits for a slot and is dropped when its client leaves', async () => {
            clearMutationAdmissionForTest();
            const held = [acquireMutationAdmission('alpha'), acquireMutationAdmission('alpha')];
            const post = () => {
                const request = http.request({
                    host: '127.0.0.1', port, method: 'POST', path: '/api/private/v1/submit',
                    headers: { authorization: `Bearer ${tokens.beta}`, origin: ORIGIN, 'content-type': 'application/json' },
                });
                const answer = new Promise((resolve) => {
                    request.on('response', (response) => resolve(response.statusCode));
                    request.on('error', () => resolve('closed'));
                });
                request.end('{}');
                return { request, answer };
            };
            const waiting = post();
            await until(() => mutationAdmissionWaiterCountForTest() === 1, 'the HTTP request to wait');
            assert.strictEqual((await pendingWithin(waiting.answer, 30)).state, 'pending', 'not refused at once');
            held[0].release();
            const status = await waiting.answer;
            assert.notStrictEqual(status, 429, 'it was admitted after the wait');
            const second = acquireMutationAdmission('gamma');
            assert.ok(second.ok);
            const leaving = post();
            await until(() => mutationAdmissionWaiterCountForTest() === 1, 'the second HTTP request to wait');
            leaving.request.destroy();
            await until(() => mutationAdmissionWaiterCountForTest() === 0, 'the HTTP waiter to be dropped', LEAVE_NOTICED_MS);
            held[1].release();
            second.release();
        });

        await check('a finality submit that finds no free connection gets proxy_upstream_busy, unsent', async () => {
            clearMutationAdmissionForTest();
            const holder = await openWallet(port);
            const waiter = await openWallet(port);
            send(holder, 'gamma', 'holds-the-connection', 'mempool_submit_signed_transfer_finality');
            await until(() => upstreamRequests.includes('holds-the-connection'), 'the first submit to be written');
            const started = Date.now();
            const busy = await send(waiter, 'delta', 'finds-it-busy', 'mempool_submit_signed_transfer_finality');
            assert.strictEqual(busy.ok, false);
            assert.strictEqual(busy.error.code, 'proxy_upstream_busy');
            assert.strictEqual(busy.error.retry_after_ms, BUSY_RETRY_AFTER_MS);
            assert.ok(Date.now() - started >= UPSTREAM_WAIT_MS - 10);
            assert.ok(!upstreamRequests.includes('finds-it-busy'));
            holder.terminate(); waiter.terminate();
        });

        await check('one principal cannot fill the queue when the slots outnumber it', async () => {
            const script = `
                const { acquireMutationAdmission, queueMutationAdmission } = require('./server');
                for (let i = 0; i < 8; i += 1) acquireMutationAdmission('gamma');
                const waits = [0, 1, 2].map(() => queueMutationAdmission('alpha'));
                Promise.race([waits[2], new Promise((resolve) => setTimeout(() => resolve('waiting'), 50))])
                    .then((third) => { console.log(third === 'waiting' ? 'waiting' : third.code); process.exit(0); });`;
            const run = spawnSync(process.execPath, ['-e', script], {
                cwd: __dirname, encoding: 'utf8', timeout: 20_000,
                env: { ...process.env, WALLET_PROXY_MUTATION_CONCURRENCY: '8', WALLET_PROXY_MUTATION_QUEUE_LIMIT: '4',
                    WALLET_PROXY_MUTATION_RATE_LIMIT: '100',
                    FASTPAY_CERTIFICATE_OUTBOX_PATH: path.join(privateActionsStore, 'child-outbox.json') },
            });
            assert.strictEqual(run.stdout.trim(), 'proxy_mutation_concurrency_limited',
                `with 8 slots and a queue of 4, alpha's third wait: ${run.stdout.trim() || run.stderr.split('\n')[0]}`);
        });

        await check('the new settings refuse values out of range', async () => {
            const cases = [
                ['WALLET_PROXY_FINALITY_CONNECTIONS_PER_VALIDATOR', '17'],
                ['WALLET_PROXY_FINALITY_CONNECTIONS_PER_VALIDATOR', '0'],
                ['WALLET_PROXY_UPSTREAM_WAIT_MS', '0'],
                ['WALLET_PROXY_UPSTREAM_WAIT_MS', '120001'],
                ['WALLET_PROXY_MUTATION_QUEUE_LIMIT', '4097'],
                ['WALLET_PROXY_MUTATION_QUEUE_LIMIT', '-1'],
                ['WALLET_PROXY_MUTATION_QUEUE_WAIT_MS', '120001'],
                ['WALLET_PROXY_MUTATION_QUEUE_WAIT_MS', '0'],
            ];
            for (const [name, value] of cases) {
                const run = spawnSync(process.execPath, ['-e', "require('./server')"], {
                    cwd: __dirname, env: { ...process.env, [name]: value }, encoding: 'utf8', timeout: 20_000,
                });
                assert.notStrictEqual(run.status, 0, `${name}=${value} was accepted`);
                assert.ok(run.stderr.includes(`${name} must be an integer`), `${name}=${value}: ${run.stderr.split('\n')[0]}`);
            }
        });
    } finally {
        clearMutationAdmissionForTest();
        closeUpstreamRpcConnections();
        await new Promise((resolve) => server.close(resolve));
        server.closeAllConnections?.();
        await new Promise((resolve) => upstream.close(resolve));
        fs.rmSync(privateActionsStore, { recursive: true, force: true });
    }
}

main().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
