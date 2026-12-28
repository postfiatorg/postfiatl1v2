'use strict';
require('./isolated-test-home');

// Many wallets against one slow validator, through the real proxy with its
// default settings (upstream keep-alive on). The fixture validator keeps the
// rpc-serve rules that matter here: it answers the requests of one connection
// in order and serves connections side by side; a finality submit takes the
// mempool lock to be admitted and is then held as if it waited for its block;
// a plain submit is refused while the lock is taken (`rpc_mempool_mutation_busy`);
// a worker-served read is refused past 4 at once from one caller.

const assert = require('assert');
const net = require('net');
const WebSocket = require('ws');

const ORIGIN = 'https://wallet.example.test';
const SENDERS = 20;
const FINALITY_HOLD_MS = 600;
const FINALITY_ADMIT_MS = 20;
const PLAIN_SUBMIT_MS = 20;
const QUOTE_MS = 5;
const WORKER_READ_MS = 50;
const WORKER_READS_PER_CALLER = 4;
const FINALITY_METHOD = 'mempool_submit_signed_transfer_finality';
const PLAIN_METHOD = 'mempool_submit_signed_transfer';
const QUOTE_METHOD = 'transfer_fee_quote';
const READ_METHOD = 'account';
const RESPONSE_TIMEOUT_MS = 60_000;
// The proxy's default for WALLET_PROXY_FINALITY_CONNECTIONS_PER_VALIDATOR.
const DEFAULT_FINALITY_CONNECTIONS = 4;

const tokens = Object.fromEntries(Array.from({ length: SENDERS }, (_, i) => [
    `sender-${i}`,
    `wallet-upstream-concurrency-token-${String(i).padStart(2, '0')}-32b`,
]));

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function fixtureValidator() {
    const stats = { open: 0, maxOpen: 0, workerReads: 0, maxWorkerReads: 0, finalityRunning: 0, maxFinalityRunning: 0,
        received: [], timeline: [], refusals: [] };
    const receivedWaiters = new Map();
    const sockets = new Set();
    let mempoolLocked = false;
    const lockWaiters = [];
    const takeLock = async () => {
        while (mempoolLocked) await new Promise((resolve) => lockWaiters.push(resolve));
        mempoolLocked = true;
    };
    const dropLock = () => {
        mempoolLocked = false;
        lockWaiters.shift()?.();
    };
    const answer = (request, error = null) => ({
        version: 'postfiat-local-rpc-v1',
        id: request.id,
        ok: error === null,
        result: error === null ? { method: request.method } : null,
        error,
        events: [],
    });
    async function handle(request) {
        if (request.method === FINALITY_METHOD) {
            stats.finalityRunning += 1;
            stats.maxFinalityRunning = Math.max(stats.maxFinalityRunning, stats.finalityRunning);
            const admitMs = request.params?.admit_ms ?? FINALITY_ADMIT_MS;
            await takeLock();
            await sleep(admitMs);
            dropLock();
            await sleep(Math.max(0, FINALITY_HOLD_MS - admitMs));
            stats.finalityRunning -= 1;
            return answer(request);
        }
        if (request.method === PLAIN_METHOD) {
            if (mempoolLocked) {
                stats.refusals.push('rpc_mempool_mutation_busy');
                return answer(request, { code: 'rpc_mempool_mutation_busy', message: 'another mempool mutation is already in progress' });
            }
            mempoolLocked = true;
            await sleep(PLAIN_SUBMIT_MS);
            dropLock();
            return answer(request);
        }
        if (request.method === QUOTE_METHOD) {
            await sleep(QUOTE_MS);
            return answer(request);
        }
        if (stats.workerReads >= WORKER_READS_PER_CALLER) {
            stats.refusals.push('rpc_server_error');
            return answer(request, { code: 'rpc_server_error', message: 'rpc serve exceeded per-peer concurrent child dispatch limit 4' });
        }
        stats.workerReads += 1;
        stats.maxWorkerReads = Math.max(stats.maxWorkerReads, stats.workerReads);
        await sleep(WORKER_READ_MS);
        stats.workerReads -= 1;
        return answer(request);
    }
    const server = net.createServer((socket) => {
        sockets.add(socket);
        stats.open += 1;
        stats.maxOpen = Math.max(stats.maxOpen, stats.open);
        socket.on('close', () => { stats.open -= 1; sockets.delete(socket); });
        socket.on('error', () => {});
        let buffer = '';
        const lines = [];
        let busy = false;
        const next = async () => {
            if (busy || lines.length === 0) return;
            busy = true;
            const request = JSON.parse(lines.shift());
            stats.received.push(request.id);
            stats.timeline.push(`received ${request.id}`);
            receivedWaiters.get(request.id)?.();
            const response = await handle(request);
            stats.timeline.push(`answered ${request.id}`);
            if (!socket.destroyed) socket.write(`${JSON.stringify(response)}\n`);
            busy = false;
            next();
        };
        socket.on('data', (chunk) => {
            buffer += chunk.toString('utf8');
            let newline;
            while ((newline = buffer.indexOf('\n')) >= 0) {
                lines.push(buffer.slice(0, newline));
                buffer = buffer.slice(newline + 1);
            }
            next();
        });
    });
    const received = (id) => new Promise((resolve) => {
        if (stats.received.includes(id)) resolve();
        else receivedWaiters.set(id, resolve);
    });
    const close = () => {
        for (const socket of sockets) socket.destroy();
        return new Promise((resolve) => server.close(resolve));
    };
    return { server, stats, received, close };
}

function openWallet(port) {
    return new Promise((resolve, reject) => {
        const ws = new WebSocket(`ws://127.0.0.1:${port}`, { origin: ORIGIN });
        const pending = new Map();
        ws.on('message', (message) => {
            const response = JSON.parse(message.toString('utf8'));
            pending.get(response.id)?.(response);
            pending.delete(response.id);
        });
        ws.on('open', () => resolve({
            call(principal, id, method, params = {}) {
                const started = Date.now();
                return new Promise((done, fail) => {
                    const timer = setTimeout(() => fail(new Error(`${id} got no answer`)), RESPONSE_TIMEOUT_MS);
                    pending.set(id, (response) => {
                        clearTimeout(timer);
                        done({ response, ms: Date.now() - started });
                    });
                    ws.send(JSON.stringify({
                        version: 'postfiat-local-rpc-v1',
                        id,
                        method,
                        params: { signed_transfer_json: '{}', ...params },
                        proxy_auth_token: tokens[principal],
                    }));
                });
            },
            close() { ws.close(); },
        }));
        ws.on('error', reject);
    });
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

const refusedCodes = (results) => results.filter((result) => !result.response.ok).map((result) => result.response.error?.code);

async function main() {
    const validator = fixtureValidator();
    await new Promise((resolve) => validator.server.listen(0, '127.0.0.1', resolve));

    process.env.RPC_FLEET = `validator-0=127.0.0.1:${validator.server.address().port}`;
    process.env.FASTPAY_ROUTE_WARMUP_ENABLED = 'false';
    process.env.ALLOWED_ORIGINS = ORIGIN;
    process.env.WALLET_PROXY_API_TOKENS_JSON = JSON.stringify(tokens);

    const { server } = require('./server');
    await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
    const wallets = await Promise.all(Array.from({ length: SENDERS }, () => openWallet(server.address().port)));

    try {
        await check('a wallet\'s quote is not held behind another wallet\'s finality submit', async () => {
            const submit = wallets[0].call('sender-0', 'held-submit', FINALITY_METHOD);
            await validator.received('held-submit');
            const quote = await wallets[1].call('sender-1', 'quote-beside', QUOTE_METHOD);
            const held = await submit;
            assert.strictEqual(quote.response.ok, true, JSON.stringify(quote.response.error));
            assert.strictEqual(held.response.ok, true, JSON.stringify(held.response.error));
            console.log(`  quote ${quote.ms} ms while a ${FINALITY_HOLD_MS} ms finality submit was in flight`);
            assert.ok(quote.ms < FINALITY_HOLD_MS / 2, `the quote waited ${quote.ms} ms`);
        });

        await check(`${SENDERS} wallets' finality submits to one validator run side by side, none refused`, async () => {
            const started = Date.now();
            const results = await Promise.all(wallets.map((wallet, i) => wallet.call(`sender-${i}`, `burst-${i}`, FINALITY_METHOD)));
            const elapsed = Date.now() - started;
            const refused = refusedCodes(results);
            const times = results.map((result) => result.ms).sort((a, b) => a - b);
            console.log(`  ${SENDERS} submits in ${elapsed} ms; median ${times[Math.floor(SENDERS / 2)]} ms, `
                + `slowest ${times[SENDERS - 1]} ms; refused ${refused.length} (${[...new Set(refused)].join(', ') || 'none'}); `
                + `validator ran at most ${validator.stats.maxFinalityRunning} at once`);
            assert.strictEqual(refused.length, 0, `${refused.length} submits were refused`);
            assert.ok(validator.stats.maxFinalityRunning <= DEFAULT_FINALITY_CONNECTIONS);
            assert.ok(elapsed < FINALITY_HOLD_MS * 7, `the burst took ${elapsed} ms`);
        });

        await check('wallet reads beside finality submits stay within the node\'s per-caller worker limit', async () => {
            const refusalsBefore = validator.stats.refusals.length;
            const submits = [wallets[0].call('sender-0', 'reads-submit-0', FINALITY_METHOD)];
            await validator.received('reads-submit-0');
            const reads = await Promise.all(wallets.map((wallet, i) => wallet.call(`sender-${i}`, `read-${i}`, READ_METHOD)));
            const refused = refusedCodes(reads);
            console.log(`  ${reads.length} reads, refused ${refused.length}; the validator ran at most ${validator.stats.maxWorkerReads} reads at once`);
            assert.strictEqual(refused.length, 0, `refused: ${[...new Set(refused)].join(', ')}`);
            assert.strictEqual(refusedCodes(await Promise.all(submits)).length, 0);
            assert.strictEqual(validator.stats.refusals.length, refusalsBefore);
        });

        await check('a plain submit is not refused for another wallet\'s finality submit holding the mempool lock', async () => {
            const submits = wallets.slice(0, 4).map((wallet, i) => wallet.call(`sender-${i}`, `lock-submit-${i}`, FINALITY_METHOD,
                { admit_ms: FINALITY_HOLD_MS / 2 }));
            await validator.received('lock-submit-0');
            const plain = await wallets[4].call('sender-4', 'plain-beside', PLAIN_METHOD);
            console.log(`  plain submit answered after ${plain.ms} ms: ${plain.response.ok ? 'ok' : plain.response.error?.code}`);
            assert.strictEqual(plain.response.ok, true, JSON.stringify(plain.response.error));
            assert.strictEqual(refusedCodes(await Promise.all(submits)).length, 0);
        });

        await check('one wallet\'s own submits reach the validator in order, one at a time', async () => {
            const sent = [
                wallets[5].call('sender-5', 'own-first', FINALITY_METHOD),
                wallets[5].call('sender-5', 'own-second', FINALITY_METHOD),
                wallets[5].call('sender-5', 'own-plain', PLAIN_METHOD),
            ];
            assert.strictEqual(refusedCodes(await Promise.all(sent)).length, 0);
            const { timeline } = validator.stats;
            for (const [earlier, later] of [['own-first', 'own-second'], ['own-second', 'own-plain']]) {
                assert.ok(timeline.indexOf(`answered ${earlier}`) >= 0 && timeline.indexOf(`received ${later}`) >= 0);
                assert.ok(timeline.indexOf(`answered ${earlier}`) < timeline.indexOf(`received ${later}`),
                    `${later} was written only after ${earlier} was answered`);
            }
        });

        await check('the proxy holds a bounded number of connections', async () => {
            console.log(`  the validator saw at most ${validator.stats.maxOpen} connections at once`);
            assert.ok(validator.stats.maxOpen <= DEFAULT_FINALITY_CONNECTIONS + 1,
                `the validator saw ${validator.stats.maxOpen} connections at once`);
        });
    } finally {
        for (const wallet of wallets) wallet.close();
        await new Promise((resolve) => server.close(resolve));
        await validator.close();
    }
}

main().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
