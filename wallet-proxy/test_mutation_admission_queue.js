'use strict';

// A WebSocket mutation that finds every slot taken waits for the next one,
// within the queue's bounds, instead of being refused at once.

const assert = require('assert');
const net = require('net');
const WebSocket = require('ws');

const ORIGIN = 'https://wallet.example.test';
const SLOTS = 2;
const QUEUE_LIMIT = 3;
const WAIT_MS = 200;
const RATE_LIMIT = 3;
const tokens = {
    alpha: 'mutation-admission-queue-token-alpha-32-bytes',
    beta: 'mutation-admission-queue-token-beta-32-bytes-',
    gamma: 'mutation-admission-queue-token-gamma-32-bytes',
};

process.env.WALLET_PROXY_MUTATION_CONCURRENCY = String(SLOTS);
process.env.WALLET_PROXY_MUTATION_QUEUE_LIMIT = String(QUEUE_LIMIT);
process.env.WALLET_PROXY_MUTATION_QUEUE_WAIT_MS = String(WAIT_MS);
process.env.WALLET_PROXY_MUTATION_RATE_LIMIT = String(RATE_LIMIT);
process.env.WALLET_PROXY_API_TOKENS_JSON = JSON.stringify(tokens);
process.env.ALLOWED_ORIGINS = ORIGIN;
process.env.FASTPAY_ROUTE_WARMUP_ENABLED = 'false';

const pendingWithin = (promise, ms) => Promise.race([
    promise.then((value) => ({ state: 'settled', value })),
    new Promise((resolve) => setTimeout(() => resolve({ state: 'pending' }), ms)),
]);

async function check(name, run) {
    try {
        await run();
        console.log(`PASS ${name}`);
    } catch (error) {
        console.error(`FAIL ${name}: ${error.message.split('\n')[0]}`);
        process.exitCode = 1;
    }
}

async function main() {
    const upstreamRequests = [];
    const upstream = net.createServer((socket) => {
        socket.on('data', (chunk) => upstreamRequests.push(...chunk.toString('utf8').trim().split('\n')));
        socket.on('error', () => {});
    });
    await new Promise((resolve) => upstream.listen(0, '127.0.0.1', resolve));
    process.env.RPC_HOST = '127.0.0.1';
    process.env.RPC_PORT = String(upstream.address().port);

    const {
        acquireMutationAdmission,
        clearMutationAdmissionForTest,
        queueMutationAdmission,
        server,
    } = require('./server');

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

        await check('the queue is bounded in all and per principal', async () => {
            clearMutationAdmissionForTest();
            acquireMutationAdmission('gamma'); acquireMutationAdmission('gamma');
            const alphaWaits = [queueMutationAdmission('alpha'), queueMutationAdmission('alpha')];
            const alphaThird = await pendingWithin(queueMutationAdmission('alpha'), 20);
            assert.strictEqual(alphaThird.state, 'settled', 'one principal waits for at most as many as there are slots');
            assert.strictEqual(alphaThird.value.code, 'proxy_mutation_concurrency_limited');
            const betaWait = queueMutationAdmission('beta');
            const overflow = await pendingWithin(queueMutationAdmission('gamma'), 20);
            assert.strictEqual(overflow.state, 'settled', 'a full queue refuses at once');
            assert.strictEqual(overflow.value.code, 'proxy_mutation_concurrency_limited');
            clearMutationAdmissionForTest();
            await Promise.all([...alphaWaits, betaWait]);
        });

        await check('the rate limit is checked again when a slot is handed over', async () => {
            clearMutationAdmissionForTest();
            const held = [acquireMutationAdmission('alpha'), acquireMutationAdmission('alpha')];
            const first = queueMutationAdmission('alpha');
            const second = queueMutationAdmission('alpha');
            held[0].release();
            assert.strictEqual((await first).ok, true);
            held[1].release();
            const overRate = await second;
            assert.strictEqual(overRate.code, 'proxy_mutation_rate_limited');
            assert.ok(acquireMutationAdmission('beta').ok, 'the slot the refused waiter did not take stays free');
        });

        await check('a wallet that leaves while waiting sends nothing and frees its slot', async () => {
            clearMutationAdmissionForTest();
            await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
            const held = [acquireMutationAdmission('alpha'), acquireMutationAdmission('alpha')];
            const ws = new WebSocket(`ws://127.0.0.1:${server.address().port}`, { origin: ORIGIN });
            await new Promise((resolve, reject) => { ws.on('open', resolve); ws.on('error', reject); });
            ws.send(JSON.stringify({
                version: 'postfiat-local-rpc-v1',
                id: 'left-while-waiting',
                method: 'mempool_submit_signed_transfer',
                params: { signed_transfer_json: '{}' },
                proxy_auth_token: tokens.beta,
            }));
            await new Promise((resolve) => setTimeout(resolve, 50));
            ws.terminate();
            await new Promise((resolve) => setTimeout(resolve, 50));
            held[0].release();
            await new Promise((resolve) => setTimeout(resolve, 50));
            assert.deepStrictEqual(upstreamRequests, []);
            assert.ok(acquireMutationAdmission('gamma').ok, 'the slot handed to the departed wallet was released');
            assert.strictEqual(acquireMutationAdmission('gamma').code, 'proxy_mutation_concurrency_limited');
        });
    } finally {
        clearMutationAdmissionForTest();
        if (server.listening) await new Promise((resolve) => server.close(resolve));
        await new Promise((resolve) => upstream.close(resolve));
    }
}

main().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
