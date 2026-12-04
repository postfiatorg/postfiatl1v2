'use strict';

// Many wallets against one slow validator, through the real proxy with its
// default settings (upstream keep-alive on). The fixture validator behaves like
// rpc-serve: it answers the requests of one connection in order and serves
// connections side by side; a finality submit is held as if it waited for a
// block.

const assert = require('assert');
const net = require('net');
const WebSocket = require('ws');

const ORIGIN = 'https://wallet.example.test';
const SENDERS = 20;
const FINALITY_HOLD_MS = 600;
const FINALITY_METHOD = 'mempool_submit_signed_transfer_finality';
const QUOTE_METHOD = 'transfer_fee_quote';
const RESPONSE_TIMEOUT_MS = 60_000;
// The proxy's default for WALLET_PROXY_UPSTREAM_CONNECTIONS_PER_VALIDATOR.
const DEFAULT_UPSTREAM_CONNECTIONS = 8;

const tokens = Object.fromEntries(Array.from({ length: SENDERS }, (_, i) => [
    `sender-${i}`,
    `wallet-upstream-concurrency-token-${String(i).padStart(2, '0')}-32b`,
]));

function fixtureValidator() {
    const stats = { open: 0, maxOpen: 0, inFlight: 0, maxInFlight: 0, received: [] };
    const receivedWaiters = new Map();
    const sockets = new Set();
    const server = net.createServer((socket) => {
        sockets.add(socket);
        stats.open += 1;
        stats.maxOpen = Math.max(stats.maxOpen, stats.open);
        socket.on('close', () => { stats.open -= 1; sockets.delete(socket); });
        socket.on('error', () => {});
        let buffer = '';
        const lines = [];
        let busy = false;
        const next = () => {
            if (busy || lines.length === 0) return;
            busy = true;
            const request = JSON.parse(lines.shift());
            stats.received.push(request.id);
            receivedWaiters.get(request.id)?.();
            stats.inFlight += 1;
            stats.maxInFlight = Math.max(stats.maxInFlight, stats.inFlight);
            const holdMs = request.method === FINALITY_METHOD ? FINALITY_HOLD_MS : 5;
            setTimeout(() => {
                stats.inFlight -= 1;
                busy = false;
                if (!socket.destroyed) {
                    socket.write(`${JSON.stringify({
                        version: 'postfiat-local-rpc-v1',
                        id: request.id,
                        ok: true,
                        result: { method: request.method },
                        error: null,
                        events: [],
                    })}\n`);
                }
                next();
            }, holdMs);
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
            call(principal, id, method) {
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
                        params: { signed_transfer_json: '{}' },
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

const settle = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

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

        await settle(50);

        await check(`${SENDERS} wallets' finality submits to one validator run side by side, none refused`, async () => {
            const started = Date.now();
            const results = await Promise.all(wallets.map((wallet, i) => wallet.call(`sender-${i}`, `burst-${i}`, FINALITY_METHOD)));
            const elapsed = Date.now() - started;
            const refused = results.filter((result) => !result.response.ok);
            const times = results.map((result) => result.ms).sort((a, b) => a - b);
            console.log(`  ${SENDERS} submits in ${elapsed} ms; median ${times[Math.floor(SENDERS / 2)]} ms, `
                + `slowest ${times[SENDERS - 1]} ms; refused ${refused.length}`
                + ` (${[...new Set(refused.map((result) => result.response.error?.code))].join(', ') || 'none'}); `
                + `validator saw at most ${validator.stats.maxInFlight} at once on ${validator.stats.maxOpen} connections`);
            assert.strictEqual(refused.length, 0, `${refused.length} submits were refused`);
            assert.ok(elapsed < FINALITY_HOLD_MS * 5, `the burst took ${elapsed} ms`);
        });

        await settle(100);

        await check('the proxy holds a bounded number of connections and keeps one warm', async () => {
            assert.ok(validator.stats.maxOpen <= DEFAULT_UPSTREAM_CONNECTIONS,
                `the validator saw ${validator.stats.maxOpen} connections at once`);
            assert.strictEqual(validator.stats.open, 1, `${validator.stats.open} connections stay open after the burst`);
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
