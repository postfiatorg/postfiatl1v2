'use strict';
require('./isolated-test-home');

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

    // Finality submits to one validator run side by side, each connection still
    // one request at a time; past the connections they wait in order.
    await check('the finality pool runs requests side by side within its bounds', async () => {
        const { sockets, routing } = fixture();
        const pool = new routing.UpstreamRpcLanePool('fixture', 1, 2);
        const first = pool.requestLine({ id: 'first', method: 'mempool_submit_signed_transfer_finality' });
        const second = pool.requestLine({ id: 'second', method: 'mempool_submit_signed_transfer_finality' });
        const third = pool.requestLine({ id: 'third', method: 'mempool_submit_signed_transfer_finality' });
        assert.strictEqual(sockets.length, 2);
        sockets[0].connect(); sockets[1].connect();
        assert.deepStrictEqual(sockets.map((socket) => socket.writes.map((row) => row.id)), [['first'], ['second']]);
        sockets[1].reply({ id: 'second' });
        assert.deepStrictEqual(JSON.parse(await second), { id: 'second' });
        await settledWithin(new Promise(() => {}), 0);
        assert.deepStrictEqual(sockets[1].writes.map((row) => row.id), ['second', 'third']);
        sockets[1].reply({ id: 'third' }); await third;
        sockets[0].reply({ id: 'first' }); await first;
        const written = sockets.flatMap((socket) => socket.writes.map((row) => row.id)).sort();
        assert.deepStrictEqual(written, ['first', 'second', 'third']);
        pool.close();
    });

    // The review of 4 December: a request that waited is written with what is
    // left of its timeout, not a fresh one.
    await check('a request that waited keeps only the rest of its timeout', async () => {
        const { sockets, routing } = fixture({ UPSTREAM_WAIT_MS: 1000 });
        const pool = new routing.UpstreamRpcLanePool('fixture', 1, 1);
        const held = pool.requestLine({ id: 'held', method: 'mempool_submit_signed_transfer_finality' }, 1000);
        const waiting = pool.requestLine({ id: 'waiting', method: 'mempool_submit_signed_transfer_finality' }, 300);
        sockets[0].connect();
        await settledWithin(new Promise(() => {}), 200);
        sockets[0].reply({ id: 'held' }); await held;
        const started = Date.now();
        const outcome = await settledWithin(waiting, 1000);
        assert.strictEqual(outcome.state, 'rejected');
        assert.strictEqual(outcome.error.transportClass, 'rpc_timeout');
        assert.ok(Date.now() - started < 250, `timed out ${Date.now() - started} ms after the write`);
        pool.close();
    });

    // The review of 4 December: a request still waiting when its wait runs out
    // was never written, so it moves to the next validator.
    await check('a request whose wait runs out is refused unwritten, to move on', async () => {
        const { sockets, routing } = fixture({ UPSTREAM_WAIT_MS: 30 });
        const pool = new routing.UpstreamRpcLanePool('fixture', 1, 1);
        const held = pool.requestLine({ id: 'held', method: 'mempool_submit_signed_transfer_finality' }, 1000);
        const waiting = pool.requestLine({ id: 'waiting', method: 'mempool_submit_signed_transfer_finality' }, 1000);
        sockets[0].connect();
        const outcome = await settledWithin(waiting, 500);
        assert.strictEqual(outcome.state, 'rejected');
        assert.strictEqual(outcome.error.transportClass, 'rpc_upstream_busy');
        assert.strictEqual(outcome.error.beforeWrite, true);
        sockets[0].reply({ id: 'held' }); await held;
        assert.deepStrictEqual(sockets.flatMap((socket) => socket.writes.map((row) => row.id)), ['held']);
        pool.close();
    });

    // The review of 4 December: a connect that fails while no connection is
    // open moves every waiting request on at once, as one connection's queue does.
    await check('a failed connect moves the waiting requests on at once', async () => {
        const { sockets, routing } = fixture();
        const pool = new routing.UpstreamRpcLanePool('fixture', 1, 1);
        const first = pool.requestLine({ id: 'first', method: 'mempool_submit_signed_transfer_finality' });
        const waiting = pool.requestLine({ id: 'waiting', method: 'mempool_submit_signed_transfer_finality' });
        sockets[0].emit('error', Object.assign(new Error('fixture refused'), { code: 'ECONNREFUSED' }));
        const [firstOutcome, waitingOutcome] = await Promise.all([settledWithin(first, 100), settledWithin(waiting, 100)]);
        assert.strictEqual(firstOutcome.error?.beforeWrite, true);
        assert.strictEqual(waitingOutcome.state, 'rejected');
        assert.strictEqual(waitingOutcome.error.beforeWrite, true);
        assert.strictEqual(sockets.length, 1, 'the dead validator is not dialled again for the waiting request');
        pool.close();
    });

    await check('a failed connect beside an open connection leaves the waiting requests queued', async () => {
        const { sockets, routing } = fixture();
        const pool = new routing.UpstreamRpcLanePool('fixture', 1, 2);
        const open = pool.requestLine({ id: 'open', method: 'mempool_submit_signed_transfer_finality' });
        sockets[0].connect();
        const failing = pool.requestLine({ id: 'failing', method: 'mempool_submit_signed_transfer_finality' });
        const waiting = pool.requestLine({ id: 'waiting', method: 'mempool_submit_signed_transfer_finality' });
        sockets[1].emit('error', Object.assign(new Error('fixture refused'), { code: 'ECONNREFUSED' }));
        await assert.rejects(failing, (error) => error.beforeWrite === true);
        await settledWithin(new Promise(() => {}), 0);
        assert.strictEqual(sockets.length, 3, 'the waiting request gets a new connection');
        sockets[2].connect(); sockets[2].reply({ id: 'waiting' });
        assert.deepStrictEqual(JSON.parse(await waiting), { id: 'waiting' });
        sockets[0].reply({ id: 'open' }); await open;
        pool.close();
    });

    // Our own read of 4 December: at shutdown nothing waiting moves to another validator.
    await check('closing the pool refuses the waiting requests without moving them on', async () => {
        const { sockets, routing } = fixture();
        const pool = new routing.UpstreamRpcLanePool('fixture', 1, 1);
        const running = pool.requestLine({ id: 'running', method: 'mempool_submit_signed_transfer_finality' });
        const waiting = pool.requestLine({ id: 'waiting', method: 'mempool_submit_signed_transfer_finality' });
        sockets[0].connect();
        pool.close();
        await assert.rejects(running, (error) => error.transportClass === 'rpc_connection_closed');
        await assert.rejects(waiting, (error) => error.transportClass === 'rpc_connection_closed' && error.beforeWrite !== true);
        assert.deepStrictEqual(sockets[0].writes.map((row) => row.id), ['running']);
        assert.ok(sockets[0].destroyed);
    });

    // Our own read of 4 December: steady overlapping load reuses its connections.
    await check('overlapping requests reuse the open connections', async () => {
        const { sockets, routing } = fixture();
        const pool = new routing.UpstreamRpcLanePool('fixture', 1, 4);
        for (let wave = 0; wave < 50; wave += 1) {
            const pair = [0, 1].map((i) => pool.requestLine({ id: `w${wave}-${i}`, method: 'mempool_submit_signed_transfer_finality' }));
            for (const socket of sockets) if (socket.readyState === 'opening') socket.connect();
            for (const socket of sockets) {
                const last = socket.writes[socket.writes.length - 1];
                if (last && last.id.startsWith(`w${wave}-`)) socket.reply({ id: last.id });
            }
            await Promise.all(pair);
        }
        assert.ok(sockets.length <= 3, `${sockets.length} connections for 100 requests`);
        pool.close();
    });

    await check('a spare idle connection is closed after a while; one stays open', async () => {
        const { sockets, routing } = fixture({ UPSTREAM_SPARE_IDLE_MS: 40 });
        const pool = new routing.UpstreamRpcLanePool('fixture', 1, 2);
        const pair = [0, 1].map((i) => pool.requestLine({ id: `p${i}`, method: 'mempool_submit_signed_transfer_finality' }));
        sockets[0].connect(); sockets[1].connect();
        sockets[0].reply({ id: 'p0' }); sockets[1].reply({ id: 'p1' });
        await Promise.all(pair);
        assert.strictEqual(sockets.filter((socket) => !socket.destroyed).length, 2);
        await settledWithin(new Promise(() => {}), 200);
        assert.strictEqual(sockets.filter((socket) => !socket.destroyed).length, 1);
        assert.strictEqual(pool.lanes.length, 1);
        pool.close();
    });

    await check('only finality and apply pool connections, with a single spare for apply', async () => {
        const { routing } = fixture({ ENABLE_UPSTREAM_KEEPALIVE: true });
        assert.ok(routing.upstreamRpcConnection('fixture', 1, routing.FINALITY_UPSTREAM_CHANNEL) instanceof routing.UpstreamRpcLanePool);
        const apply = routing.upstreamRpcConnection('fixture', 1, 'fastpay-apply');
        assert.ok(apply instanceof routing.UpstreamRpcLanePool);
        assert.strictEqual(apply.laneLimit, 2);
        for (const channel of ['default', 'status', 'fastpay-committee', 'fastpay-vote']) {
            assert.ok(routing.upstreamRpcConnection('fixture', 1, channel) instanceof routing.UpstreamRpcConnection, channel);
        }
        routing.closeUpstreamRpcConnections();
    });

    await check('a validator whose finality connections stay busy is passed over without being marked down', async () => {
        const fleet = [
            { validatorId: 'validator-0', host: 'busy', port: 1 },
            { validatorId: 'validator-1', host: 'free', port: 2 },
        ];
        const { sockets, routing } = fixture({ ENABLE_UPSTREAM_KEEPALIVE: true, RPC_FLEET: fleet, RPC_FLEET_CONFIGURED: true,
            FINALITY_CONNECTIONS_PER_VALIDATOR: 1, UPSTREAM_WAIT_MS: 30 });
        const channel = routing.FINALITY_UPSTREAM_CHANNEL;
        const submit = (id) => ({ id, method: 'mempool_submit_signed_transfer_finality' });
        const held = routing.rpcForwardLine(submit('held'), 1000, channel, fleet[0]);
        const moved = routing.rpcForwardLine(submit('moved'), 1000, channel, fleet[0]);
        sockets[0].connect();
        await settledWithin(new Promise(() => {}), 100);
        assert.strictEqual(sockets.length, 2);
        sockets[1].connect(); sockets[1].reply({ id: 'moved' });
        assert.strictEqual((await moved).endpoint.validatorId, 'validator-1');
        assert.deepStrictEqual(sockets[0].writes.map((row) => row.id), ['held']);
        const targets = [];
        for (let i = 0; i < fleet.length; i += 1) targets.push((await routing.resolveRpcTarget('status')).endpoint.validatorId);
        assert.ok(targets.includes('validator-0'), `the rotation chose ${targets.join(', ')}`);
        sockets[0].reply({ id: 'held' });
        assert.strictEqual((await held).endpoint.validatorId, 'validator-0');
        routing.closeUpstreamRpcConnections();
    });

    // Both reads of 4 December: rpc-serve refuses a plain mempool submit while
    // another submit holds its mempool lock, so this proxy never sends a plain
    // submit to a validator beside another submit there, on any channel.
    await check('a plain submit waits for the submits running on the same validator', async () => {
        const { sockets, routing } = fixture({ ENABLE_UPSTREAM_KEEPALIVE: true });
        const finality = routing.rpcTcpRequestLine('fixture', 1, { id: 'fin', method: 'mempool_submit_signed_transfer_finality' },
            1000, routing.FINALITY_UPSTREAM_CHANNEL);
        const plain = routing.rpcTcpRequestLine('fixture', 1, { id: 'plain', method: 'mempool_submit_signed_transfer' }, 1000, 'default');
        const laterFinality = routing.rpcTcpRequestLine('fixture', 1, { id: 'fin-later', method: 'mempool_submit_signed_payment_v2_finality' },
            1000, routing.FINALITY_UPSTREAM_CHANNEL);
        const read = routing.rpcTcpRequestLine('fixture', 1, { id: 'read', method: 'account' }, 1000, 'default');
        assert.strictEqual(sockets.length, 2, 'the plain submit waits; the read goes ahead on its channel');
        sockets[0].connect(); sockets[1].connect();
        assert.deepStrictEqual(sockets.map((socket) => socket.writes.map((row) => row.id)), [['fin'], ['read']]);
        sockets[1].reply({ id: 'read' }); await read;
        sockets[0].reply({ id: 'fin' }); await finality;
        await settledWithin(new Promise(() => {}), 0);
        assert.deepStrictEqual(sockets[1].writes.map((row) => row.id), ['read', 'plain'], 'the plain submit runs alone');
        assert.strictEqual(sockets.flatMap((socket) => socket.writes).filter((row) => row.id === 'fin-later').length, 0,
            'a later finality submit does not pass the waiting plain submit');
        sockets[1].reply({ id: 'plain' }); await plain;
        await settledWithin(new Promise(() => {}), 0);
        const laterSocket = sockets.find((socket) => socket.writes.some((row) => row.id === 'fin-later'));
        laterSocket.connect?.(); laterSocket.reply({ id: 'fin-later' }); await laterFinality;
        routing.closeUpstreamRpcConnections();
    });

    await check('finality submits to one validator run side by side through the gate', async () => {
        const { sockets, routing } = fixture({ ENABLE_UPSTREAM_KEEPALIVE: true });
        const submits = [0, 1].map((i) => routing.rpcTcpRequestLine('fixture', 1,
            { id: `fin-${i}`, method: 'mempool_submit_signed_transfer_finality' }, 1000, routing.FINALITY_UPSTREAM_CHANNEL));
        assert.strictEqual(sockets.length, 2);
        sockets.forEach((socket, i) => { socket.connect(); socket.reply({ id: `fin-${i}` }); });
        await Promise.all(submits);
        routing.closeUpstreamRpcConnections();
    });

    // Confirming read of 4 December: with one finality connection, which a
    // node without a validator loop needs, submits on any channel run alone.
    await check('with one finality connection every submit to a validator runs alone', async () => {
        const { sockets, routing } = fixture({ ENABLE_UPSTREAM_KEEPALIVE: true, FINALITY_CONNECTIONS_PER_VALIDATOR: 1 });
        const wallet = routing.rpcTcpRequestLine('fixture', 1, { id: 'wallet', method: 'mempool_submit_signed_transfer_finality' },
            1000, routing.FINALITY_UPSTREAM_CHANNEL);
        const background = routing.rpcTcpRequestLine('fixture', 1, { id: 'background', method: 'mempool_submit_signed_asset_transaction_finality' },
            1000, 'default');
        assert.strictEqual(sockets.length, 1, 'the second finality submit waits');
        sockets[0].connect(); sockets[0].reply({ id: 'wallet' }); await wallet;
        await settledWithin(new Promise(() => {}), 0);
        assert.strictEqual(sockets.length, 2);
        sockets[1].connect(); sockets[1].reply({ id: 'background' }); await background;
        routing.closeUpstreamRpcConnections();
    });

    // Confirming read of 4 December: after shutdown nothing new is written,
    // also not a request that was waiting behind another and nothing moves on.
    await check('after shutdown no request is written or moved to another validator', async () => {
        const fleet = [
            { validatorId: 'validator-0', host: 'first', port: 1 },
            { validatorId: 'validator-1', host: 'second', port: 2 },
        ];
        const { sockets, routing } = fixture({ ENABLE_UPSTREAM_KEEPALIVE: true, RPC_FLEET: fleet, RPC_FLEET_CONFIGURED: true });
        const first = routing.rpcForwardLine({ id: 'first', method: 'mempool_submit_signed_transfer_finality' }, 1000,
            routing.FINALITY_UPSTREAM_CHANNEL, fleet[0]);
        sockets[0].connect();
        const chained = first.catch(() => routing.rpcForwardLine({ id: 'chained', method: 'mempool_submit_signed_transfer_finality' },
            1000, routing.FINALITY_UPSTREAM_CHANNEL, fleet[0]));
        routing.stopUpstreamRpc();
        await assert.rejects(first, (error) => error.transportClass === 'rpc_connection_closed');
        await assert.rejects(chained, (error) => error.transportClass === 'rpc_connection_closed' && error.beforeWrite !== true);
        await assert.rejects(routing.rpcTcpRequestLine('second', 2, { id: 'late-read', method: 'account' }, 1000, 'default'),
            (error) => error.transportClass === 'rpc_connection_closed');
        assert.deepStrictEqual(sockets.flatMap((socket) => socket.writes.map((row) => row.id)), ['first']);
        assert.strictEqual(sockets.length, 1);
    });

    await check('the gate\'s two lists are rpc-serve\'s mempool submit methods', async () => {
        const rpcCli = fs.readFileSync(path.join(__dirname, '..', 'crates', 'node', 'src', 'rpc_cli.rs'), 'utf8');
        const body = /fn is_mempool_submit_signed_method\(method: &str\) -> bool \{([\s\S]*?)\n\}/.exec(rpcCli)?.[1] || '';
        const nodeMethods = [...body.matchAll(/"([a-z0-9_]+)"/g)].map((match) => match[1]);
        if (body.includes('RPC_FINALITY_TIMEOUT_VOTE_METHOD')) nodeMethods.push('consensus_v2_timeout_vote');
        const { routing } = fixture();
        const proxyMethods = [...routing.FINALITY_MEMPOOL_SUBMIT_METHODS, ...routing.PLAIN_MEMPOOL_SUBMIT_METHODS];
        assert.deepStrictEqual(proxyMethods.sort(), nodeMethods.sort());
        const loopBody = /fn is_mempool_submit_signed_transfer_finality_method\(method: &str\) -> bool \{([\s\S]*?)\n\}/.exec(rpcCli)?.[1] || '';
        for (const method of routing.FINALITY_MEMPOOL_SUBMIT_METHODS) {
            assert.ok(loopBody.includes(`"${method}"`), `${method} is taken by the validator loop`);
        }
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
