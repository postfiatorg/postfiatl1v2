'use strict';

const assert = require('assert');
const fs = require('fs');
const path = require('path');
const { EventEmitter } = require('events');
const { create } = require('./rpc-routing');

class Socket extends EventEmitter {
    constructor() { super(); this.destroyed = false; this.readyState = 'opening'; this.writes = []; }
    setKeepAlive() {}
    write(value) { this.writes.push(JSON.parse(value)); }
    destroy() { this.destroyed = true; this.readyState = 'closed'; }
    connect() { this.readyState = 'open'; this.emit('connect'); }
    reply(value) { this.emit('data', Buffer.from(JSON.stringify(value) + '\n')); }
    end() {}
}

const settledWithin = (promise, ms) => Promise.race([
    promise.then((value) => ({ state: 'resolved', value }), (error) => ({ state: 'rejected', error })),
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

function fixture(extra = {}) {
    const sockets = [];
    const routing = create({ TCP_TIMEOUT_MS: 1000, ...extra,
        net: { connect() { const socket = new Socket(); sockets.push(socket); return socket; } } });
    return { sockets, routing, connection: new routing.UpstreamRpcConnection('fixture', 1) };
}

async function main() {
    const sockets = [];
    const { UpstreamRpcConnection } = create({ TCP_TIMEOUT_MS: 1000,
        net: { connect() { const socket = new Socket(); sockets.push(socket); return socket; } } });
    const connection = new UpstreamRpcConnection('fixture', 1);
    const first = connection.requestLine({ id: 'first', method: 'private_pool_page' });
    const failed = assert.rejects(first, /fixture reset/);
    const old = sockets[0]; old.connect(); old.emit('error', new Error('fixture reset'));
    await failed;
    const second = connection.requestLine({ id: 'second', method: 'private_pool_page' });
    const replacement = sockets[1]; replacement.connect();
    old.emit('close'); old.emit('connect'); old.reply({ id: 'stale' });
    assert.strictEqual(connection.socket, replacement);
    replacement.reply({ id: 'second' });
    assert.deepStrictEqual(JSON.parse(await second), { id: 'second' });

    // Complete 64 frames, then submit a mutation. It must use a new socket
    // exactly once, and a late FIN from the retired socket must not reject it.
    for (let i = 1; i < 64; i += 1) {
        const read = connection.requestLine({ id: `read-${i}`, method: 'private_pool_page' });
        replacement.reply({ id: `read-${i}` }); await read;
    }
    assert.ok(replacement.destroyed);
    const mutation = connection.requestLine({ id: 'mutation', method: 'private_action_submit' });
    const third = sockets[2]; third.connect(); replacement.emit('close');
    assert.deepStrictEqual(third.writes.map(row => row.id), ['mutation']);
    third.reply({ id: 'mutation' }); await mutation;
    assert.strictEqual(sockets.flatMap(socket => socket.writes).filter(row => row.id === 'mutation').length, 1);
    connection.close();
    console.log('PASS stale socket events and 64-request retirement preserve replacement RPC connections');

    // The ceiling is the node's own constant.
    await check('the request ceiling and idle retirement follow rpc-serve', async () => {
        const rpcCli = fs.readFileSync(path.join(__dirname, '..', 'crates', 'node', 'src', 'rpc_cli.rs'), 'utf8');
        const nodeCeiling = Number(/const RPC_SERVE_MAX_REQUESTS_PER_CONNECTION: u64 = (\d+);/.exec(rpcCli)?.[1]);
        const { routing } = fixture();
        assert.strictEqual(routing.UPSTREAM_MAX_REQUESTS_PER_CONNECTION, nodeCeiling);
        const nodeIdleMs = Number(/const RPC_SERVE_CONNECTION_READ_TIMEOUT_MS: u64 = ([\d_]+);/.exec(rpcCli)?.[1].replace(/_/g, ''));
        assert.ok(routing.UPSTREAM_IDLE_RETIRE_MS > 0 && routing.UPSTREAM_IDLE_RETIRE_MS <= nodeIdleMs - 5000);
    });

    // A one-shot request refuses a response for another id.
    await check('a one-shot request refuses a mismatched response id', async () => {
        const { sockets, routing } = fixture();
        const oneShot = routing.rpcTcpRequestOneShotLine('fixture', 1, { id: 'mine', method: 'status' }, 1000);
        sockets[0].connect(); sockets[0].reply({ id: 'someone-else' });
        await assert.rejects(oneShot, (error) => error.transportClass === 'rpc_response_id_mismatch');
    });

    // The node answers a request it cannot parse under its own placeholder id
    // (remote-N); that is the node's error for this request, not a stream fault.
    await check('a node error under its placeholder id is surfaced, not called a mismatch', async () => {
        const { sockets, routing, connection: c } = fixture();
        const refusal = { code: 'rpc_protocol_error', message: 'rpc request id of 300 bytes exceeds the 256-byte limit' };
        const oneShot = routing.rpcTcpRequestOneShotLine('fixture', 1, { id: 'mine', method: 'status' }, 1000);
        sockets[0].connect(); sockets[0].reply({ id: 'remote-1', ok: false, result: null, error: refusal });
        const line = JSON.parse(await oneShot);
        assert.deepStrictEqual([line.id, line.error.code], ['mine', 'rpc_protocol_error']);
        const pooled = c.requestLine({ id: 'pooled', method: 'status' });
        sockets[1].connect(); sockets[1].reply({ id: 'remote-2', ok: false, result: null, error: refusal });
        assert.strictEqual(JSON.parse(await pooled).error.code, 'rpc_protocol_error');
        // The node may send more than one placeholder reply for a line it could not read whole
        // (F224-8): the socket is retired so no later reply is paired one request behind.
        assert.ok(sockets[1].destroyed, 'the socket is retired after a placeholder error');
        const next = c.requestLine({ id: 'next', method: 'status' });
        sockets[2].connect(); sockets[2].reply({ id: 'next', ok: true, result: {} });
        assert.strictEqual(JSON.parse(await next).id, 'next');
        c.close();
    });

    // A connect that never completes is bounded by the request timeout.
    await check('a hung connect fails within the request timeout', async () => {
        const { sockets, connection: hung } = fixture();
        const outcome = await settledWithin(hung.requestLine({ id: 'hung', method: 'status' }, 50), 500);
        assert.strictEqual(outcome.state, 'rejected');
        assert.strictEqual(outcome.error.transportClass, 'rpc_timeout');
        assert.ok(sockets[0].destroyed);
        assert.deepStrictEqual(sockets[0].writes, []);
        hung.close();
    });

    // A response whose id differs from the request is refused; the queue
    // continues on a new socket and nothing is written twice.
    await check('a mismatched response id is refused without replay', async () => {
        const { sockets, connection: c } = fixture();
        const mismatched = c.requestLine({ id: 'mine', method: 'status' });
        const next = c.requestLine({ id: 'next', method: 'private_action_submit' });
        sockets[0].connect();
        sockets[0].reply({ id: 'someone-else' });
        await assert.rejects(mismatched, (error) => error.transportClass === 'rpc_response_id_mismatch');
        assert.ok(sockets[0].destroyed);
        sockets[1].connect();
        sockets[1].reply({ id: 'next' });
        assert.deepStrictEqual(JSON.parse(await next), { id: 'next' });
        assert.deepStrictEqual(sockets.map((socket) => socket.writes.map((row) => row.id)), [['mine'], ['next']]);
        c.close();
    });

    // An idle socket is retired before the node's idle close can race a write.
    await check('an idle socket is retired before reuse', async () => {
        let now = 1_000_000;
        const { sockets, routing: idleRouting, connection: c } = fixture({ upstreamClockMs: () => now });
        const first = c.requestLine({ id: 'first', method: 'status' });
        sockets[0].connect(); sockets[0].reply({ id: 'first' }); await first;
        now += idleRouting.UPSTREAM_IDLE_RETIRE_MS - 1;
        const warm = c.requestLine({ id: 'warm', method: 'status' });
        assert.strictEqual(sockets.length, 1);
        sockets[0].reply({ id: 'warm' }); await warm;
        now += idleRouting.UPSTREAM_IDLE_RETIRE_MS;
        const idle = c.requestLine({ id: 'idle', method: 'status' });
        assert.strictEqual(sockets.length, 2);
        assert.ok(sockets[0].destroyed);
        assert.deepStrictEqual(sockets[0].writes.map((row) => row.id), ['first', 'warm']);
        sockets[1].connect(); sockets[1].reply({ id: 'idle' });
        assert.deepStrictEqual(JSON.parse(await idle), { id: 'idle' });
        sockets[0].emit('close');
        assert.strictEqual(c.socket, sockets[1]);
        c.close();
    });

    // A half-closed socket that is replaced is destroyed.
    await check('a replaced half-closed socket is destroyed', async () => {
        const { sockets, connection: c } = fixture();
        const first = c.requestLine({ id: 'first', method: 'status' });
        sockets[0].connect(); sockets[0].reply({ id: 'first' }); await first;
        sockets[0].readyState = 'writeOnly';
        const second = c.requestLine({ id: 'second', method: 'status' });
        assert.ok(sockets[0].destroyed);
        sockets[1].connect(); sockets[1].reply({ id: 'second' }); await second;
        c.close();
    });

    // Wallet requests to one validator run side by side, each connection still
    // one request at a time; past the connections they wait in order, past the
    // queue they are refused before any byte is written.
    await check('the wallet pool runs requests side by side within its bounds', async () => {
        const { sockets, routing } = fixture();
        const pool = new routing.UpstreamRpcLanePool('fixture', 1, 2, 1);
        const first = pool.requestLine({ id: 'first', method: 'mempool_submit_signed_transfer_finality' });
        const second = pool.requestLine({ id: 'second', method: 'transfer_fee_quote' });
        const third = pool.requestLine({ id: 'third', method: 'transfer_fee_quote' });
        const refused = await settledWithin(pool.requestLine({ id: 'refused', method: 'transfer_fee_quote' }), 100);
        assert.strictEqual(refused.state, 'rejected');
        assert.strictEqual(refused.error.transportClass, 'rpc_upstream_busy');
        assert.strictEqual(refused.error.beforeWrite, true);
        assert.strictEqual(sockets.length, 2);
        sockets[0].connect(); sockets[1].connect();
        assert.deepStrictEqual(sockets.map((socket) => socket.writes.map((row) => row.id)), [['first'], ['second']]);
        sockets[1].reply({ id: 'second' });
        assert.deepStrictEqual(JSON.parse(await second), { id: 'second' });
        assert.deepStrictEqual(sockets[1].writes.map((row) => row.id), ['second', 'third']);
        sockets[1].reply({ id: 'third' }); await third;
        sockets[0].reply({ id: 'first' }); await first;
        await settledWithin(new Promise(() => {}), 0);
        assert.strictEqual(sockets.filter((socket) => !socket.destroyed).length, 1, 'one idle connection stays open');
        assert.strictEqual(pool.lanes.length, 1);
        const written = sockets.flatMap((socket) => socket.writes.map((row) => row.id)).sort();
        assert.deepStrictEqual(written, ['first', 'second', 'third']);
        pool.close();
    });

    await check('a request that waits out its timeout is refused unwritten', async () => {
        const { sockets, routing } = fixture();
        const pool = new routing.UpstreamRpcLanePool('fixture', 1, 1, 4);
        const held = pool.requestLine({ id: 'held', method: 'mempool_submit_signed_transfer_finality' }, 1000);
        const waiting = pool.requestLine({ id: 'waiting', method: 'transfer_fee_quote' }, 30);
        sockets[0].connect();
        const outcome = await settledWithin(waiting, 500);
        assert.strictEqual(outcome.state, 'rejected');
        assert.strictEqual(outcome.error.transportClass, 'rpc_timeout');
        assert.notStrictEqual(outcome.error.beforeWrite, true, 'a request that waited its timeout is not moved to another validator');
        sockets[0].reply({ id: 'held' }); await held;
        assert.deepStrictEqual(sockets.flatMap((socket) => socket.writes.map((row) => row.id)), ['held']);
        pool.close();
    });

    await check('a failed connection rejects only its request; the waiting one goes on a new connection', async () => {
        const { sockets, routing } = fixture();
        const pool = new routing.UpstreamRpcLanePool('fixture', 1, 1, 4);
        const lost = pool.requestLine({ id: 'lost', method: 'mempool_submit_signed_transfer_finality' });
        const waiting = pool.requestLine({ id: 'waiting', method: 'transfer_fee_quote' });
        sockets[0].connect();
        sockets[0].emit('error', new Error('fixture reset'));
        await assert.rejects(lost, /fixture reset/);
        await settledWithin(new Promise(() => {}), 0);
        sockets[1].connect(); sockets[1].reply({ id: 'waiting' });
        assert.deepStrictEqual(JSON.parse(await waiting), { id: 'waiting' });
        assert.deepStrictEqual(sockets.map((socket) => socket.writes.map((row) => row.id)), [['lost'], ['waiting']]);
        pool.close();
    });

    await check('closing the pool refuses the waiting requests before any write', async () => {
        const { sockets, routing } = fixture();
        const pool = new routing.UpstreamRpcLanePool('fixture', 1, 1, 4);
        const running = pool.requestLine({ id: 'running', method: 'status' });
        const waiting = pool.requestLine({ id: 'waiting', method: 'status' });
        sockets[0].connect();
        pool.close();
        await assert.rejects(running, (error) => error.transportClass === 'rpc_connection_closed');
        await assert.rejects(waiting, (error) => error.transportClass === 'rpc_connection_closed' && error.beforeWrite === true);
        assert.deepStrictEqual(sockets[0].writes.map((row) => row.id), ['running']);
        assert.ok(sockets[0].destroyed);
    });

    await check('only the wallet channel is pooled', async () => {
        const { routing } = fixture({ ENABLE_UPSTREAM_KEEPALIVE: true });
        assert.ok(routing.upstreamRpcConnection('fixture', 1, routing.WALLET_UPSTREAM_CHANNEL) instanceof routing.UpstreamRpcLanePool);
        for (const channel of ['default', 'status', 'fastpay-vote', 'fastpay-apply']) {
            assert.ok(routing.upstreamRpcConnection('fixture', 1, channel) instanceof routing.UpstreamRpcConnection, channel);
        }
        routing.closeUpstreamRpcConnections();
    });

    await check('a validator with a full queue is passed over without being marked down', async () => {
        const fleet = [
            { validatorId: 'validator-0', host: 'busy', port: 1 },
            { validatorId: 'validator-1', host: 'free', port: 2 },
        ];
        const { sockets, routing } = fixture({ ENABLE_UPSTREAM_KEEPALIVE: true, RPC_FLEET: fleet, RPC_FLEET_CONFIGURED: true,
            UPSTREAM_CONNECTIONS_PER_VALIDATOR: 1, UPSTREAM_QUEUE_PER_VALIDATOR: 0 });
        const channel = routing.WALLET_UPSTREAM_CHANNEL;
        const held = routing.rpcForwardLine({ id: 'held', method: 'status' }, 1000, channel, fleet[0]);
        const moved = routing.rpcForwardLine({ id: 'moved', method: 'status' }, 1000, channel, fleet[0]);
        await settledWithin(new Promise(() => {}), 0);
        assert.strictEqual(sockets.length, 2);
        sockets[1].connect(); sockets[1].reply({ id: 'moved' });
        const answer = await moved;
        assert.strictEqual(answer.endpoint.validatorId, 'validator-1');
        assert.deepStrictEqual(sockets[0].writes, []);
        // A validator marked down is skipped by the rotation; a busy one is not.
        const targets = [];
        for (let i = 0; i < fleet.length; i += 1) targets.push((await routing.resolveRpcTarget('status')).endpoint.validatorId);
        assert.ok(targets.includes('validator-0'), `the rotation chose ${targets.join(', ')}`);
        sockets[0].connect(); sockets[0].reply({ id: 'held' });
        assert.strictEqual((await held).endpoint.validatorId, 'validator-0');
        routing.closeUpstreamRpcConnections();
    });

    // Transport errors carry their class from the throw site.
    await check('transport errors are classed where they are thrown', async () => {
        const { sockets, connection: c } = fixture();
        const timedOut = c.requestLine({ id: 'slow', method: 'status' }, 20);
        sockets[0].connect();
        await assert.rejects(timedOut, (error) => error.transportClass === 'rpc_timeout');
        const closed = c.requestLine({ id: 'closed', method: 'status' });
        sockets[1].connect(); sockets[1].emit('close');
        await assert.rejects(closed, (error) => error.transportClass === 'rpc_connection_closed');
        c.close();
    });
}
main().catch(error => { console.error(error); process.exitCode = 1; });
