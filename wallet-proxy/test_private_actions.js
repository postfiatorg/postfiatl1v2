'use strict';
require('./isolated-test-home');

// W-1 segment S2: the gateway's private action routes against two stub
// validators implementing private_action_submit / private_action_receipt.

const assert = require('assert');
const crypto = require('crypto');
const fs = require('fs');
const http = require('http');
const net = require('net');
const os = require('os');
const path = require('path');
const { spawnSync } = require('child_process');

const FIXTURES = path.join(__dirname, '..', 'crates', 'node', 'tests', 'fixtures', 'private-actions-v1');
const vectors = JSON.parse(fs.readFileSync(path.join(FIXTURES, 'vectors.json'), 'utf8'));
const assets = JSON.parse(fs.readFileSync(path.join(FIXTURES, 'assets.json'), 'utf8')).assets;
const schema = JSON.parse(fs.readFileSync(path.join(FIXTURES, 'schema.json'), 'utf8'));
const { batchIdFor, createPrivateActions, intentIdFor, parsePublicAction, sha3Hex } = require('./private-actions');
const { RPC_TRANSPORT_ERROR_CLASSES, rpcTransportError } = require('./rpc-transport-errors');

const DOMAIN = vectors.domain;
const WALLET = 'pf0123456789abcdef0123456789abcdef01234567';
const ALPHA = 'alpha-private-actions-token-32-bytes-01';
const BETA = 'beta-private-actions-token-32-bytes-0002';
const ORIGIN = 'https://wallet.example.test';
const A666 = assets.A666.asset_id.value;
const PFUSDC = assets.pfUSDC.asset_id.value;
const positive = Object.fromEntries(vectors.positive.map((vector) => [vector.name, vector]));
const negative = Object.fromEntries(vectors.negative.map((vector) => [vector.name, vector]));
const h96 = (byte) => byte.repeat(48);

const NODE_RECORD_SCHEMA = 'postfiat.private_action_admission.record.v1';
const NODE_RECEIPT_SCHEMA = 'postfiat.private_action_receipt.v1';
const SUBMIT_PARAMS = ['chain_id', 'genesis_hash', 'protocol_version', 'pool_id', 'session_scope', 'intent_id', 'action_json', 'action_hash'];
const SECTIONS = ['commitments', 'nullifiers', 'accepted_anchors', 'outputs', 'assets'];
const assetRow = (row) => ({
    asset_id: row.asset_id.value, ingress_total: 1, egress_total: 0, live_total: 1, asset_info_bound: true,
    issuer: row.issuer.value, code: row.code.value, precision: row.precision.value,
    requires_authorization: row.requires_authorization.value, proof_profile_id: row.proof_profile_id.value,
});
function capabilityHash(secret) {
    return require('crypto').createHash('sha3-384').update('postfiat.gateway.capability.v1\0').update(secret).digest('hex');
}

function basePool() {
    const field = (n) => `${n.toString(16).padStart(2, '0')}${'00'.repeat(31)}`;
    return {
        commitments: [1, 2, 3, 4].map(field),
        nullifiers: [5, 6, 7, 8].map(field),
        accepted_anchors: [9, 10, 11, 12].map((n, i) => ({ root: field(n), output_count: i + 1 })),
        outputs: [1, 2, 3, 4].map((n, i) => ({ position: i, commitment: field(n), kind: 'asset_orchard', ciphertext: `${'4'}${n}`.repeat(290) })),
        assets: [assetRow(assets.A666), assetRow(assets.pfUSDC)],
        lines: [{ trustline_id: h96('11'), asset_id: assets.pfUSDC.asset_id.value, issuer: assets.pfUSDC.issuer.value,
            code: 'PFUSDC', precision: 6, requires_authorization: false, balance: 0, limit: 1000000, authorized: true,
            frozen: false, line_status: 'ok' }],
        pricing_claim_json: '{"nav_epoch":12}',
        completeness: { empty_pool_before_ingress: false, history_complete: true, outputs_complete: true, anchors_from_retained_prefixes: true, complete: true },
    };
}

function stub(validatorId) {
    const state = { submits: [], records: new Map(), submitError: null, receipts: new Map(), tip: { height: 1161 }, pool: basePool(), pageSize: {}, pageCalls: [], refusals: [], onPage: null, sockets: new Set() };
    const answer = (request) => {
        const p = request.params || {};
        // Shapes of crates/node/src/private_action_rpc.rs and private_action_admission.rs.
        if (request.method === 'status') return { ok: true, result: {
            ...DOMAIN, block_height: state.tip.height,
            asset_orchard_sound_circuits_v1_activation_height: state.soundHeight ?? 1,
            orchard_ingress_binding_v1_activation_height: state.bindingHeight === undefined ? state.tip.height + 2 : state.bindingHeight,
            ...(state.depositBindingHeight !== undefined ? { orchard_deposit_binding_v1_activation_height: state.depositBindingHeight } : {}),
            ...(state.deliveryHash !== undefined ? { orchard_delivery_hash: state.deliveryHash } : {}),
        } };
        if (request.method === 'private_action_submit') {
            state.submits.push(p);
            const extra = Object.keys(p).find((key) => !SUBMIT_PARAMS.includes(key));
            if (extra || SUBMIT_PARAMS.some((key) => p[key] === undefined)) {
                return { ok: false, error: { code: 'private_action_request_invalid', message: `unknown or missing param ${extra || ''}` } };
            }
            if (state.submitError) return { ok: false, error: { code: state.submitError, message: 'stubbed refusal' } };
            const existing = state.records.get(p.intent_id);
            // Like the node: the same bytes over an abandoned record reserve a fresh one.
            if (existing && existing.state !== 'abandoned') {
                return { ok: true, result: { schema: NODE_RECORD_SCHEMA, existing: true, record: existing } };
            }
            const domain = { chain_id: p.chain_id, genesis_hash: p.genesis_hash, protocol_version: p.protocol_version };
            const parsed = parsePublicAction(p.action_json);
            const batchId = batchIdFor(domain, parsed.canonical);
            const record = {
                schema: NODE_RECORD_SCHEMA, intent_id: p.intent_id,
                domain: { ...domain, pool_id: p.pool_id, session_scope: p.session_scope },
                action_hash: p.action_hash, action_kind: parsed.kind, action_json: p.action_json, batch_id: batchId,
                batch_json: `{"batch_id":"${batchId}","atomic":true,"actions":[${parsed.canonical}]}`,
                state: 'queued', received_height: state.tip.height, dispatch_count: 0, outcome: null,
            };
            state.records.set(p.intent_id, record);
            if (state.loseNextAdmissionReply) {
                state.loseNextAdmissionReply = false;
                return { ok: false, error: { code: 'rpc_internal' } };
            }
            return { ok: true, result: { schema: NODE_RECORD_SCHEMA, existing: false, record } };
        }
        if (request.method === 'private_action_receipt') {
            const contract = state.receipts.get(p.intent_id);
            const record = state.records.get(p.intent_id) || null;
            if (!contract && !record) {
                return { ok: true, result: { schema: NODE_RECEIPT_SCHEMA, intent_id: p.intent_id, state: 'pending_unknown', record: null, contract_receipt: null } };
            }
            const receipt = contract || {
                schema: 'postfiat-private-actions-v1', intent_id: record.intent_id, state: record.state, action_hash: record.action_hash,
                batch_id: record.batch_id, transaction_id: null, inclusion_height: null, block_hash: null, state_root: null,
                accepted: null, code: record.state === 'abandoned' ? 'private_action_abandoned' : null, fee: null, finality: null,
                ...(record.state === 'abandoned' ? { abandon_reason: record.abandon_reason } : {}),
            };
            return { ok: true, result: { schema: NODE_RECEIPT_SCHEMA, intent_id: p.intent_id, state: receipt.state, record, contract_receipt: receipt } };
        }
        if (request.method === 'private_pool_snapshot') {
            const height = state.tip.height;
            return { ok: true, result: {
                schema: 'postfiat.private_pool_snapshot.v1', ...DOMAIN, address: p.address ?? null,
                snapshot_token: `tok-${p.pool_id}-${height}`, finalized_height: height,
                finalized_block_hash: h96('a4'), finalized_state_root: h96('f3'), pool_id: p.pool_id, pool_present: true,
                counts: Object.fromEntries(SECTIONS.map((section) => [section, state.pool[section].length])),
                page_limits: { items: 512, outputs: 64, output_ciphertext_bytes: 1048576, assets: 16 },
                base_asset_id: p.base_asset_id, quote_asset_id: p.quote_asset_id, inclusion_height: height + (state.quoteOffset || 1),
                ...(state.quote && {pq_issued_fee:state.quote}),
                pricing_status: 'ok', pricing_refusal: null, pricing_claim: null, pricing_claim_json: state.pool.pricing_claim_json,
                egress_status: 'ungoverned', policy_id: null, disclosure_hash: null, completeness: state.pool.completeness,
            } };
        }
        if (request.method === 'private_pool_page' || request.method === 'private_account_lines') {
            state.pageCalls.push(request.method === 'private_pool_page' ? p.section : 'lines');
            const report = { snapshot_token: p.snapshot_token, status: 'ok', refusal: null };
            if (state.onPage) state.onPage(state.pageCalls.length, state.pageCalls[state.pageCalls.length - 1]);
            // Like resolve_snapshot_token (110997f1): the tip, a retained point below
            // it (pages only; account lines need the tip), expired at 16 behind.
            const match = /^tok-asset-orchard-v1-(\d+)$/.exec(String(p.snapshot_token));
            const behind = match ? state.tip.height - Number(match[1]) : -1;
            const code = behind < 0 ? 'snapshot_unavailable' : behind >= 16 ? 'snapshot_expired'
                : behind > 0 && request.method === 'private_account_lines' ? 'snapshot_not_current' : null;
            if (code) {
                state.refusals.push(code);
                return { ok: true, result: { ...report, status: 'refused', refusal: { code, reason: 'stale token' } } };
            }
            if (request.method === 'private_account_lines') {
                return { ok: true, result: { ...report, schema: 'postfiat.private_account_lines.v1', address: p.address,
                    line_count: state.pool.lines.length, lines: state.pool.lines, positive_asset_count: 1,
                    account_assets_consistent: true, all_lines_usable: true } };
            }
            const rows = state.pool[p.section];
            const offset = p.cursor ? Number(p.cursor.split(':')[1]) : 0;
            const limit = state.pageSize[p.section] ?? (p.section === 'assets' ? 1 : 2);
            const end = Math.min(rows.length, offset + limit);
            return { ok: true, result: { ...report, schema: 'postfiat.private_pool_page.v1', section: p.section, offset, limit,
                total: rows.length, item_count: end - offset, items: rows.slice(offset, end),
                next_cursor: end < rows.length ? `${p.section}:${end}` : null } };
        }
        return { ok: false, error: { code: 'unknown_method' } };
    };
    const server = net.createServer((socket) => {
        state.sockets.add(socket);
        socket.on('close', () => state.sockets.delete(socket));
        let buffer = '';
        socket.on('data', (chunk) => {
            buffer += chunk.toString('utf8');
            let index;
            while ((index = buffer.indexOf('\n')) >= 0) {
                const line = buffer.slice(0, index);
                buffer = buffer.slice(index + 1);
                const request = JSON.parse(line);
                socket.write(`${JSON.stringify({ version: request.version, id: request.id, ...answer(request) })}\n`);
            }
        });
        socket.on('error', () => {});
    });
    return { validatorId, state, server };
}

function oneShot(source, request) {
    return new Promise((resolve, reject) => {
        const socket = net.connect(source.port, source.host);
        let buffer = '';
        socket.on('connect', () => socket.write(`${JSON.stringify(request)}\n`));
        socket.on('data', (chunk) => {
            buffer += chunk;
            const index = buffer.indexOf('\n');
            if (index >= 0) { socket.end(); resolve(JSON.parse(buffer.slice(0, index))); }
        });
        socket.on('error', reject);
    });
}

function post(port, route, body, { token = ALPHA, origin = ORIGIN, raw = null } = {}) {
    return new Promise((resolve, reject) => {
        const payload = raw ?? JSON.stringify(body);
        const req = http.request({
            host: '127.0.0.1', port, path: `/api/private/v1/${route}`, method: 'POST',
            headers: {
                'content-type': 'application/json', 'content-length': Buffer.byteLength(payload),
                ...(token ? { authorization: `Bearer ${token}` } : {}), ...(origin ? { origin } : {}),
            },
        }, (res) => {
            let text = '';
            res.setEncoding('utf8');
            res.on('data', (chunk) => { text += chunk; });
            res.on('end', () => resolve({ statusCode: res.statusCode, headers: res.headers, body: text ? JSON.parse(text) : null }));
        });
        req.on('error', reject);
        req.end(payload);
    });
}

const body = (vector, overrides = {}) => ({ address: WALLET, intent_id: vector.intent_id, action_json: vector.action_json, ...overrides });
const withIntent = (actionJson, domain = DOMAIN) => ({ address: WALLET, intent_id: intentIdFor(domain, actionJson), action_json: actionJson });
const submitsFor = (s, intentId) => s.state.submits.filter((p) => p.intent_id === intentId);

async function main() {
    const a = stub('validator-a');
    const b = stub('validator-b');
    await Promise.all([a, b].map((s) => new Promise((resolve) => s.server.listen(0, '127.0.0.1', resolve))));
    const sources = [a, b].map((s) => ({ validatorId: s.validatorId, host: '127.0.0.1', port: s.server.address().port }));
    const storeDir = fs.mkdtempSync(path.join(os.tmpdir(), 'pft-private-actions-'));
    const privateEnv = {
        WALLET_PROXY_PRIVATE_ACTIONS_CHAIN_ID: DOMAIN.chain_id,
        WALLET_PROXY_PRIVATE_ACTIONS_GENESIS_HASH: DOMAIN.genesis_hash,
        WALLET_PROXY_PRIVATE_ACTIONS_RPC_SOURCES: sources.map((s) => `${s.validatorId}=${s.host}:${s.port}`).join(','),
        WALLET_PROXY_PRIVATE_ACTIONS_BASE_ASSET_ID: A666,
        WALLET_PROXY_PRIVATE_ACTIONS_QUOTE_ASSET_ID: PFUSDC,
        WALLET_PROXY_PRIVATE_ACTIONS_STORE: storeDir,
    };
    delete process.env.WALLET_PROXY_API_TOKEN;
    delete process.env.LISTEN_HOST;
    Object.assign(process.env, privateEnv, {
        WALLET_PROXY_API_TOKENS_JSON: JSON.stringify({ alpha: ALPHA, beta: BETA }),
        ALLOWED_ORIGINS: ORIGIN,
        WALLET_PROXY_MUTATION_RATE_LIMIT: '1000',
        NAVSWAP_IDEMPOTENCY_STORE_PATH: 'off',
        NAVSWAP_RUN_STORE_PATH: 'off',
    });
    const { server } = require('./server');
    await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
    const port = server.address().port;
    try {
        // Unauthenticated → 401.
        const anonymous = await post(port, 'submit', body(positive.asset_orchard_ingress_v2), { token: '' });
        assert.strictEqual(anonymous.statusCode, 401);
        assert.strictEqual(anonymous.body.code, 'proxy_auth_required');
        assert.strictEqual((await post(port, 'snapshot', { address: WALLET }, { token: '' })).statusCode, 401);

        // Snapshot: two pages per section join into complete, ordered lists pinned to one token.
        const sharedTip = { height: 1161 };
        a.state.tip = sharedTip;
        b.state.tip = sharedTip;
        const snap = await post(port, 'snapshot', { address: WALLET });
        assert.strictEqual(snap.statusCode, 200, JSON.stringify(snap.body));
        assert.deepStrictEqual(Object.keys(snap.body).sort(), Object.keys(schema.examples.snapshot.response).sort());
        assert.deepStrictEqual(snap.body.domain, DOMAIN);
        assert.deepStrictEqual(snap.body.snapshot_token, { height: 1161, block_hash: h96('a4'), state_root: h96('f3') });
        const pool = basePool();
        assert.deepStrictEqual(snap.body.commitments, pool.commitments);
        assert.deepStrictEqual(snap.body.nullifiers, pool.nullifiers);
        assert.deepStrictEqual(snap.body.accepted_anchors, pool.accepted_anchors.map((row) => row.root));
        assert.deepStrictEqual(snap.body.outputs, pool.outputs.map(({ commitment, ciphertext }) => ({ commitment, ciphertext })));
        assert.deepStrictEqual(snap.body.assets.map((row) => [row.code, row.precision, row.requires_authorization, row.proof_profile_id]), [
            ['A666', 6, true, assets.A666.proof_profile_id.value], ['PFUSDC', 6, false, assets.pfUSDC.proof_profile_id.value]]);
        assert.strictEqual(snap.body.pricing_claim_json, '{"nav_epoch":12}');
        assert.strictEqual(snap.body.policy_id, null);
        assert.deepStrictEqual(snap.body.complete, { commitments: true, nullifiers: true, accepted_anchors: true, outputs: true, assets: true });
        assert.deepStrictEqual(snap.body.cursors, { commitments: null, nullifiers: null, accepted_anchors: null, outputs: null });
        for (const section of SECTIONS) assert.strictEqual(a.state.pageCalls.filter((call) => call === section).length, 2, section);
        assert.ok(a.state.pageCalls.includes('lines'), 'account lines are read under the token');
        assert.strictEqual(b.state.pageCalls.length, 0, 'pages come from one source');

        // A frozen line for a listed asset, or incomplete node history, clears the matching flags.
        a.state.pool.lines = [{ ...pool.lines[0], frozen: true, line_status: 'frozen' }];
        a.state.pool.completeness = { ...pool.completeness, history_complete: false, complete: false };
        const flagged = await post(port, 'snapshot', { address: WALLET });
        assert.deepStrictEqual(flagged.body.complete, { commitments: false, nullifiers: false, accepted_anchors: true, outputs: true, assets: false });
        a.state.pool = basePool();

        // The lines are read right after the snapshot, before any page.
        a.state.pageCalls = [];
        await post(port, 'snapshot', { address: WALLET });
        assert.strictEqual(a.state.pageCalls[0], 'lines');

        // A block lands between the snapshot and the first page: the pages complete
        // under the old (retained) token, with no retry.
        a.state.pageCalls = [];
        a.state.refusals = [];
        a.state.onPage = (calls, kind) => { if (kind === 'commitments' && calls === 2) sharedTip.height += 1; };
        const retained = await post(port, 'snapshot', { address: WALLET });
        assert.strictEqual(retained.statusCode, 200, JSON.stringify(retained.body));
        assert.strictEqual(retained.body.snapshot_token.height, 1161);
        assert.deepStrictEqual(retained.body.commitments, pool.commitments);
        assert.deepStrictEqual(retained.body.complete, { commitments: true, nullifiers: true, accepted_anchors: true, outputs: true, assets: true });
        assert.strictEqual(a.state.pageCalls.filter((call) => call === 'lines').length, 1, 'no retry');
        assert.deepStrictEqual(a.state.refusals, []);

        // The tip moves before the lines read: snapshot_not_current, one retry from a fresh token.
        a.state.pageCalls = [];
        a.state.onPage = (calls, kind) => { if (kind === 'lines' && calls === 1) sharedTip.height += 1; };
        const refreshed = await post(port, 'snapshot', { address: WALLET });
        assert.strictEqual(refreshed.statusCode, 200, JSON.stringify(refreshed.body));
        assert.strictEqual(refreshed.body.snapshot_token.height, 1163);
        assert.deepStrictEqual(a.state.refusals, ['snapshot_not_current']);
        assert.strictEqual(a.state.pageCalls.filter((call) => call === 'lines').length, 2);

        // A token that left the retained points mid-scan: snapshot_expired, one retry.
        a.state.pageCalls = [];
        a.state.refusals = [];
        a.state.onPage = (calls, kind) => { if (kind === 'nullifiers' && a.state.refusals.length === 0) sharedTip.height += 16; };
        const expired = await post(port, 'snapshot', { address: WALLET });
        assert.strictEqual(expired.statusCode, 200, JSON.stringify(expired.body));
        assert.strictEqual(expired.body.snapshot_token.height, 1179);
        assert.deepStrictEqual(a.state.refusals, ['snapshot_expired']);

        // Stale on both attempts: 503 with the gateway's existing code.
        a.state.refusals = [];
        a.state.onPage = (calls, kind) => { if (kind === 'lines') sharedTip.height += 1; };
        const moving = await post(port, 'snapshot', { address: WALLET });
        assert.strictEqual(moving.statusCode, 503);
        assert.strictEqual(moving.body.code, 'private_snapshot_unavailable');
        assert.deepStrictEqual(a.state.refusals, ['snapshot_not_current', 'snapshot_not_current']);
        a.state.onPage = null;

        // Sources at different tokens: a mixed tip is refused.
        b.state.tip = { height: sharedTip.height + 1 };
        const diverged = await post(port, 'snapshot', { address: WALLET });
        assert.strictEqual(diverged.statusCode, 503);
        assert.strictEqual(diverged.body.code, 'private_snapshot_sources_diverged');
        b.state.tip = sharedTip;

        for (const [field,value] of [['quoteOffset',2], ['quote',['aa','5']]]) {
            b.state[field] = value;
            const response = await post(port, 'snapshot', {address:WALLET});
            assert.equal(response.body.code, 'private_snapshot_sources_diverged');
            delete b.state[field];
        }

        // Ceilings: 4096 list items, 64 ciphertexts, and the 4 MiB response.
        const big = basePool();
        big.commitments = Array.from({ length: 4100 }, (_, n) => n.toString(16).padStart(64, '0'));
        big.outputs = Array.from({ length: 70 }, (_, n) => ({ position: n, commitment: n.toString(16).padStart(64, '0'), kind: 'asset_orchard', ciphertext: 'ab'.repeat(100) }));
        a.state.pool = big;
        b.state.pool = big;
        a.state.pageSize = { commitments: 512, outputs: 64 };
        const capped = await post(port, 'snapshot', { address: WALLET });
        assert.strictEqual(capped.statusCode, 200, JSON.stringify(capped.body).slice(0, 300));
        assert.strictEqual(capped.body.commitments.length, 4096);
        assert.strictEqual(capped.body.outputs.length, 64);
        assert.strictEqual(capped.body.complete.commitments, false);
        assert.strictEqual(capped.body.complete.outputs, false);
        big.outputs = Array.from({ length: 64 }, (_, n) => ({ position: n, commitment: n.toString(16).padStart(64, '0'), kind: 'asset_orchard', ciphertext: 'cd'.repeat(48 * 1024) }));
        const heavy = await post(port, 'snapshot', { address: WALLET });
        assert.strictEqual(heavy.statusCode, 200);
        assert.ok(Buffer.byteLength(JSON.stringify(heavy.body)) <= 4 * 1024 * 1024);
        assert.ok(heavy.body.outputs.length < 64 && heavy.body.outputs.length > 0);
        assert.strictEqual(heavy.body.complete.outputs, false);
        a.state.pool = basePool();
        b.state.pool = basePool();
        a.state.pageSize = {};

        // Each S1 vector is admitted as queued with its pinned bindings, sent once to each source.
        for (const vector of vectors.positive) {
            const response = await post(port, 'submit', body(vector));
            assert.strictEqual(response.statusCode, 202, `${vector.kind}: ${JSON.stringify(response.body)}`);
            assert.deepStrictEqual(Object.keys(response.body).sort(), Object.keys(schema.examples.submit.response).sort());
            assert.deepStrictEqual(response.body, {
                schema: 'postfiat-private-actions-v1', intent_id: vector.intent_id, state: 'queued',
                batch_id: vector.batch_id, action_hash: vector.action_hash,
            });
            for (const s of [a, b]) {
                const sent = submitsFor(s, vector.intent_id);
                assert.strictEqual(sent.length, 1);
                assert.strictEqual(sent[0].action_json, vector.action_json);
                assert.deepStrictEqual(Object.keys(sent[0]).sort(), [...SUBMIT_PARAMS].sort());
                assert.strictEqual(sent[0].session_scope, 'alpha');
                assert.strictEqual(sent[0].pool_id, 'asset-orchard-v1');
            }
            const stored = JSON.parse(fs.readFileSync(path.join(storeDir, 'intents', `${vector.intent_id}.json`), 'utf8'));
            assert.strictEqual(stored.batch_json, vector.batch_json);
        }
        // New swaps omit input labels. Keep legacy vectors and reject a mixed
        // input schema or an output missing its commitment.
        const outer = JSON.parse(positive.shielded_swap_v1.action_json);
        const unlabeledSwap = JSON.parse(outer.swap_json);
        const parseSwap = () => parsePublicAction(JSON.stringify({ ...outer, swap_json: JSON.stringify(unlabeledSwap) }), DOMAIN);
        delete unlabeledSwap.accounting_inputs[0].output_commitment;
        assert.throws(parseSwap, { code: 'private_swap_json_fields_refused' });
        delete unlabeledSwap.accounting_inputs[1].output_commitment;
        assert.equal(parseSwap().poolId, unlabeledSwap.pool_id);
        delete unlabeledSwap.accounting_outputs[0].output_commitment;
        assert.throws(parseSwap, { code: 'private_swap_json_fields_refused' });
        const ingress = positive.asset_orchard_ingress_v2;

        // The same body twice: the same intent, no second dispatch.
        const again = await post(port, 'submit', body(ingress));
        assert.strictEqual(again.statusCode, 202);
        assert.strictEqual(again.body.intent_id, ingress.intent_id);
        assert.strictEqual(submitsFor(a, ingress.intent_id).length, 1);
        assert.strictEqual(submitsFor(b, ingress.intent_id).length, 1);

        const refused = async (requestBody, status, code, options) => {
            const response = await post(port, 'submit', requestBody, options);
            assert.strictEqual(response.statusCode, status, `${code}: ${JSON.stringify(response.body)}`);
            assert.strictEqual(response.body.code, code);
        };
        // Different bytes under an existing intent; a second intent replaying the same action.
        const changed = negative.changed_text_under_existing_intent;
        await refused(body(ingress, { action_json: changed.action_json }), 400, 'private_intent_mismatch');
        const reformatted = negative.reformatted_text_same_action;
        await refused({ address: WALLET, intent_id: reformatted.recomputed_intent_id, action_json: reformatted.action_json }, 409, 'private_action_duplicate');
        // Legacy kinds and unknown fields at either level.
        for (const name of [
            'legacy_asset_orchard_ingress_v1',
            'legacy_asset_orchard_egress_v1',
            'swap_json_unknown_field',
            'action_unknown_field',
            'ingress_v2_null_commitment_opening',
            'ingress_v2_commitment_opening_unknown_field',
        ]) {
            const statusCode = 400;
            await refused(withIntent(negative[name].action_json), statusCode, {
                legacy_asset_orchard_ingress_v1: 'private_action_legacy_refused',
                legacy_asset_orchard_egress_v1: 'private_action_legacy_refused',
                swap_json_unknown_field: 'private_swap_json_fields_refused',
                action_unknown_field: 'private_action_unknown_fields',
                ingress_v2_null_commitment_opening: 'private_action_malformed',
                ingress_v2_commitment_opening_unknown_field: 'private_action_unknown_fields',
            }[name]);
        }
        // Oversized: the request and the action text.
        await refused(null, 413, 'request_body_too_large', { raw: JSON.stringify({ padding: 'x'.repeat(2 * 1024 * 1024) }) });
        await refused(withIntent(`{"kind":"shielded_swap_v1","swap_json":${JSON.stringify('x'.repeat(1024 * 1024))}}`), 413, 'private_action_too_large');
        // Mismatched domain: the intent id under another genesis, or a burn signed for another chain.
        await refused(withIntent(ingress.action_json, { ...DOMAIN, genesis_hash: h96('ab') }), 400, 'private_intent_mismatch');
        await refused(withIntent(ingress.action_json.replace('"chain_id":"postfiat-wan-devnet-2"', '"chain_id":"postfiat-other"')), 403, 'private_action_domain_mismatch');
        await refused({ ...withIntent(ingress.action_json), address: `pf${'9'.repeat(40)}` }, 403, 'private_action_address_mismatch');
        // Another session cannot read or resubmit this intent.
        await refused(body(ingress), 403, 'private_session_mismatch', { token: BETA });
        assert.strictEqual(submitsFor(a, ingress.intent_id).length, 1);

        // Receipts: unknown intent stays pending; a final rejection carries its code and fee.
        const egress = JSON.parse(positive.asset_orchard_private_egress_v1.action_json);
        egress.amount += 1;
        const unseen = withIntent(JSON.stringify(egress));
        const pending = await post(port, 'receipt', unseen);
        assert.strictEqual(pending.statusCode, 200);
        assert.deepStrictEqual(Object.keys(pending.body).sort(), Object.keys(schema.examples.receipt.response).sort());
        assert.strictEqual(pending.body.state, 'unknown');
        assert.strictEqual(pending.body.accepted, null);
        assert.strictEqual(pending.body.finality, null);
        const queued = await post(port, 'receipt', body(ingress));
        assert.strictEqual(queued.body.state, 'queued');
        const rejection = {
            schema: 'postfiat-private-actions-v1', state: 'rejected', intent_id: ingress.intent_id, action_hash: ingress.action_hash, batch_id: ingress.batch_id,
            transaction_id: h96('d4'), inclusion_height: 1170, block_hash: h96('e5'), state_root: h96('f6'),
            accepted: false, code: 'asset_orchard_proof_invalid', fee: 10,
            finality: { kind: 'validator_quorum_block_certificate_v1', height: 1170, block_hash: h96('e5'), state_root: h96('f6'), quorum: 5, validator_count: 6, certificate_json: '{}' },
        };
        a.state.receipts.set(ingress.intent_id, rejection);
        const unconfirmed = await post(port, 'receipt', body(ingress));
        assert.strictEqual(unconfirmed.body.state, 'queued');
        assert.strictEqual(unconfirmed.body.code, 'private_receipt_unconfirmed');
        b.state.receipts.set(ingress.intent_id, rejection);
        const final = await post(port, 'receipt', body(ingress));
        assert.strictEqual(final.statusCode, 200);
        assert.strictEqual(final.body.state, 'rejected');
        assert.strictEqual(final.body.accepted, false);
        assert.strictEqual(final.body.code, 'asset_orchard_proof_invalid');
        assert.strictEqual(final.body.fee, 10);
        assert.strictEqual(final.body.inclusion_height, 1170);
        assert.deepStrictEqual(final.body.finality, rejection.finality);
        b.state.receipts.set(ingress.intent_id, { ...rejection, fee: 11 });
        const split = await post(port, 'receipt', body(ingress));
        assert.strictEqual(split.body.state, 'unknown');
        assert.strictEqual(split.body.code, 'private_action_source_mismatch');
        assert.strictEqual(submitsFor(a, ingress.intent_id).length, 1, 'receipt never resubmits');

        // The node's refusal classes: request_invalid reserves nothing (queued, resent later);
        // a final refusal from every source makes the record rejected.
        const variant = (amountDelta) => {
            const value = JSON.parse(positive.asset_orchard_private_egress_v1.action_json);
            value.amount += amountDelta;
            return withIntent(JSON.stringify(value));
        };
        for (const [i, code] of [
            'asset_orchard_legacy_circuit_replay_only',
            'asset_orchard_private_egress_legacy_circuit_replay_only',
            'asset_orchard_ingress_v2_missing_commitment_opening',
        ].entries()) {
            a.state.submitError = b.state.submitError = code;
            const intent = variant(100 + i);
            for (let retry = 0; retry < 2; retry++) {
                const rejected = await post(port, 'submit', intent);
                assert.equal(rejected.statusCode, 409);
                assert.equal(rejected.body.code, code);
            }
            for (const source of [a, b]) assert.equal(submitsFor(source, intent.intent_id).length, 1);
        }
        // Records saved before the upgrade classified these exact codes as retryable.
        const legacyIntent = variant(100);
        const legacyPath = path.join(storeDir, 'intents', legacyIntent.intent_id + '.json');
        const legacy = JSON.parse(fs.readFileSync(legacyPath));
        legacy.state = 'queued';
        for (const view of Object.values(legacy.sources)) view.final = false;
        fs.writeFileSync(legacyPath, JSON.stringify(legacy));
        await refused(legacyIntent, 409, 'asset_orchard_legacy_circuit_replay_only');
        for (const source of [a, b]) assert.equal(submitsFor(source, legacyIntent.intent_id).length, 1);
        assert.equal(JSON.parse(fs.readFileSync(legacyPath)).state, 'rejected');

        const partial = variant(150);
        const permanent = 'asset_orchard_private_egress_legacy_circuit_replay_only';
        a.state.submitError = permanent;
        b.state.submitError = 'private_action_stale_tip';
        assert.equal((await post(port, 'submit', partial)).body.state, 'queued');
        b.state.submitError = permanent;
        await refused(partial, 409, permanent);
        assert.equal(submitsFor(a, partial.intent_id).length, 1);
        assert.equal(submitsFor(b, partial.intent_id).length, 2);
        a.state.submitError = b.state.submitError = null;
        a.state.bindingHeight = b.state.bindingHeight = a.state.tip.height + 1;
        const staleActions = [
            [JSON.parse(variant(200).action_json), 'asset_orchard_private_egress_legacy_circuit_replay_only'],
            [JSON.parse(positive.shielded_swap_v1.action_json), 'asset_orchard_legacy_circuit_replay_only'],
            [JSON.parse(ingress.action_json), 'asset_orchard_ingress_v2_missing_commitment_opening'],
        ];
        staleActions[0][0].circuit_id = 'asset_orchard.private_egress.v2';
        const staleSwap = JSON.parse(staleActions[1][0].swap_json);
        staleSwap.circuit_id = 'asset_orchard.swap.pricing_bound.v4';
        staleActions[1][0].swap_json = JSON.stringify(staleSwap);
        staleActions[2][0].amount++;
        for (const [action, code] of staleActions) {
            const intent = withIntent(JSON.stringify(action));
            await refused(intent, 409, code);
            for (const source of [a, b]) assert.equal(submitsFor(source, intent.intent_id).length, 0);
        }
        // A retry after a lost admission reply must recover the pre-switch
        // reservation even if the bytes could no longer be admitted today.
        const recoveryAction = JSON.parse(ingress.action_json);
        recoveryAction.amount += 99;
        const recovery = withIntent(JSON.stringify(recoveryAction));
        for (const source of [a, b]) {
            source.state.bindingHeight = source.state.tip.height + 2;
            source.state.loseNextAdmissionReply = true;
        }
        assert.equal((await post(port, 'submit', recovery)).body.state, 'queued');
        for (const source of [a, b]) source.state.bindingHeight = source.state.tip.height + 1;
        const recovered = await post(port, 'submit', recovery);
        assert.equal(recovered.statusCode, 202);
        assert.equal(recovered.body.state, 'queued');
        const saved = intent => JSON.parse(fs.readFileSync(path.join(storeDir, 'intents', intent.intent_id + '.json')));
        assert.deepEqual(saved(recovery).acknowledged_by.sort(), [a.validatorId, b.validatorId].sort());
        for (const source of [a, b]) assert.equal(submitsFor(source, recovery.intent_id).length, 1);
        // No local admission record when the identical batch was ordered elsewhere.
        recoveryAction.amount++;
        const external = withIntent(JSON.stringify(recoveryAction));
        for (const source of [a, b]) {
            source.state.bindingHeight = source.state.tip.height + 2;
            source.state.submitError = 'rpc_internal';
        }
        await post(port, 'submit', external);
        for (const source of [a, b]) {
            source.state.bindingHeight = source.state.tip.height + 1;
            source.state.submitError = 'private_action_duplicate';
        }
        await Promise.all([post(port, 'submit', external), post(port, 'receipt', external)]);
        for (const source of [a, b]) {
            assert.equal(submitsFor(source, external.intent_id).length, 2);
            assert.deepEqual(saved(external).sources[source.validatorId], {final: false, code: 'private_action_duplicate'});
            source.state.submitError = null;
        }
        a.state.bindingHeight = b.state.bindingHeight = null;
        const opening = Object.fromEntries(['g_d','pk_d','rho','psi','rcm'].map(k => [k, '11'.repeat(32)]));
        for (const [action, code] of [
            [{...recoveryAction, commitment_opening: opening}, 'asset_orchard_ingress_v2_commitment_opening_not_active'],
            [JSON.parse(positive.shielded_swap_v1.action_json), 'unsupported_asset_orchard_circuit'],
            [{...recoveryAction, amount: recoveryAction.amount + 1}, 'private_action_status_invalid'],
        ]) {
            if (action.swap_json) {
                a.state.soundHeight = b.state.soundHeight = a.state.tip.height + 2;
                action.swap_json += ' '; // distinct intent with the post-switch circuit
            }
            if (code === 'private_action_status_invalid') a.state.bindingHeight = b.state.bindingHeight = -1;
            const intent = withIntent(JSON.stringify(action));
            await post(port, 'submit', intent);
            assert.equal(saved(intent).code, code);
            for (const source of [a,b]) assert.equal(submitsFor(source, intent.intent_id).length, 0);
        }
        a.state.soundHeight = b.state.soundHeight = 1;
        delete a.state.bindingHeight;
        delete b.state.bindingHeight;
        a.state.submitError = 'private_action_request_invalid';
        b.state.submitError = 'private_action_request_invalid';
        const invalid = variant(10);
        const held = await post(port, 'submit', invalid);
        assert.strictEqual(held.statusCode, 202);
        assert.strictEqual(held.body.state, 'queued');
        a.state.submitError = null;
        b.state.submitError = null;
        const resent = await post(port, 'submit', invalid);
        assert.strictEqual(resent.body.state, 'queued');
        assert.strictEqual(submitsFor(a, invalid.intent_id).length, 2, 'the reserved bytes are resent once nothing was reserved');
        await post(port, 'submit', invalid);
        assert.strictEqual(submitsFor(a, invalid.intent_id).length, 2, 'no resend once every source holds them');
        a.state.submitError = 'private_action_rejected';
        b.state.submitError = 'private_action_rejected';
        const refusedEverywhere = await post(port, 'submit', variant(11));
        assert.strictEqual(refusedEverywhere.body.state, 'rejected');
        a.state.submitError = 'private_action_rejected';
        b.state.submitError = 'shielded_atomic_batch_not_active';
        const notYet = await post(port, 'submit', variant(12));
        assert.strictEqual(notYet.body.state, 'queued', 'an execution code is not a final refusal');
        a.state.submitError = null;
        b.state.submitError = null;

        // The node's `unknown`: two unknown answers are unknown, not a mismatch.
        const unknownIntent = variant(13);
        await post(port, 'submit', unknownIntent);
        for (const s of [a, b]) s.state.records.get(unknownIntent.intent_id).state = 'unknown';
        const unknownReceipt = await post(port, 'receipt', unknownIntent);
        assert.strictEqual(unknownReceipt.body.state, 'unknown');
        assert.notStrictEqual(unknownReceipt.body.code, 'private_action_source_mismatch');

        // Abandoned by an operator on the nodes: reported as itself, never resent by the gateway
        // on its own; the wallet's explicit resubmit reaches every source, and the fresh node
        // records follow the chain.
        const lost = variant(15);
        await post(port, 'submit', lost);
        for (const s of [a, b]) {
            Object.assign(s.state.records.get(lost.intent_id), {
                state: 'abandoned', abandon_reason: 'abandoned by the operator at unix 1700000000: lost',
            });
        }
        const sentBefore = [a, b].map((s) => submitsFor(s, lost.intent_id).length);
        const abandonedReceipt = await post(port, 'receipt', lost);
        assert.strictEqual(abandonedReceipt.statusCode, 200, JSON.stringify(abandonedReceipt.body));
        assert.strictEqual(abandonedReceipt.body.state, 'abandoned');
        assert.strictEqual(abandonedReceipt.body.code, 'private_action_abandoned');
        assert.strictEqual(abandonedReceipt.body.abandon_reason, 'abandoned by the operator at unix 1700000000: lost');
        assert.deepStrictEqual(Object.keys(abandonedReceipt.body).sort(),
            Object.keys(schema.examples.receipt.abandoned_response).sort());
        assert.strictEqual((await post(port, 'receipt', lost)).body.state, 'abandoned');
        assert.deepStrictEqual([a, b].map((s) => submitsFor(s, lost.intent_id).length), sentBefore,
            'an abandoned intent is never resent on the gateway\'s own initiative');
        const resubmitted = await post(port, 'submit', lost);
        assert.strictEqual(resubmitted.statusCode, 202, JSON.stringify(resubmitted.body));
        assert.strictEqual(resubmitted.body.state, 'queued');
        for (const [index, s] of [a, b].entries()) {
            assert.strictEqual(submitsFor(s, lost.intent_id).length, sentBefore[index] + 1, s.validatorId);
            assert.strictEqual(submitsFor(s, lost.intent_id).at(-1).action_json, lost.action_json);
            assert.strictEqual(s.state.records.get(lost.intent_id).state, 'queued', 'a fresh node record');
        }
        assert.strictEqual((await post(port, 'submit', lost)).body.state, 'queued');
        assert.strictEqual(submitsFor(a, lost.intent_id).length, sentBefore[0] + 1, 'no further resend');
        const landed = {
            schema: 'postfiat-private-actions-v1', state: 'accepted', intent_id: lost.intent_id,
            action_hash: resubmitted.body.action_hash, batch_id: resubmitted.body.batch_id,
            transaction_id: h96('d8'), inclusion_height: 1180, block_hash: h96('e8'), state_root: h96('f8'),
            accepted: true, code: 'accepted', fee: 10,
            finality: { kind: 'validator_quorum_block_certificate_v1', height: 1180, block_hash: h96('e8'), state_root: h96('f8'), quorum: 5, validator_count: 6, certificate_json: '{}' },
        };
        a.state.receipts.set(lost.intent_id, landed);
        b.state.receipts.set(lost.intent_id, landed);
        const settled = await post(port, 'receipt', lost);
        assert.strictEqual(settled.body.state, 'accepted');
        assert.strictEqual(settled.body.abandon_reason, undefined);

        // Crash between the reservation write and the dispatch.
        const crashStore = fs.mkdtempSync(path.join(os.tmpdir(), 'pft-private-crash-'));
        const swap = positive.shielded_swap_v1;
        const crashEnv = { ...privateEnv, WALLET_PROXY_PRIVATE_ACTIONS_STORE: crashStore };
        const child = spawnSync(process.execPath, ['-e', `
            const { createPrivateActions } = require(${JSON.stringify(path.join(__dirname, 'private-actions.js'))});
            const actions = createPrivateActions({ env: ${JSON.stringify({ ...crashEnv, PFT_PRIVATE_ACTIONS_FAULT: 'after-reservation' })}, rpcRequest: () => { throw new Error('must not dispatch'); } });
            actions.submit(${JSON.stringify(body(swap))}, 'alpha').then(() => process.exit(3), () => process.exit(4));
        `], { encoding: 'utf8', timeout: 30_000 });
        assert.strictEqual(child.signal, 'SIGKILL', child.stderr);
        const restarted = createPrivateActions({ env: crashEnv, rpcRequest: (source, request) => oneShot(source, request) });
        const reserved = restarted.store.read(swap.intent_id);
        assert.strictEqual(reserved.state, 'queued');
        assert.strictEqual(reserved.acknowledged, false);
        assert.strictEqual(reserved.batch_id, swap.batch_id);
        assert.strictEqual((await restarted.receipt(body(swap), 'alpha')).state, 'queued');
        const before = submitsFor(a, swap.intent_id).length;
        const retried = await restarted.submit(body(swap), 'alpha');
        assert.strictEqual(retried.batch_id, swap.batch_id);
        assert.strictEqual(submitsFor(a, swap.intent_id).length, before + 1, 'the reserved batch is resent once');
        assert.strictEqual(submitsFor(a, swap.intent_id).at(-1).action_json, swap.action_json);
        await restarted.submit(body(swap), 'alpha');
        assert.strictEqual(submitsFor(a, swap.intent_id).length, before + 1, 'no further dispatch once acknowledged');

        // Three sources: the record reaches every one; the proposer's acceptance is
        // unconfirmed until another source follows the chain, then final.
        const c = stub('validator-c');
        await new Promise((resolve) => c.server.listen(0, '127.0.0.1', resolve));
        const trio = [a, b, c].map((s) => `${s.validatorId}=127.0.0.1:${s.server.address().port}`).join(',');
        const three = createPrivateActions({
            env: { ...privateEnv, WALLET_PROXY_PRIVATE_ACTIONS_RPC_SOURCES: trio, WALLET_PROXY_PRIVATE_ACTIONS_STORE: fs.mkdtempSync(path.join(os.tmpdir(), 'pft-private-three-')) },
            rpcRequest: (source, request) => oneShot(source, request),
        });
        const chained = variant(14);
        const admitted = await three.submit(chained, 'alpha');
        assert.strictEqual(admitted.state, 'queued');
        for (const s of [a, b, c]) assert.strictEqual(submitsFor(s, chained.intent_id).length, 1, s.validatorId);
        const accepted = {
            schema: 'postfiat-private-actions-v1', state: 'accepted', intent_id: chained.intent_id, action_hash: admitted.action_hash,
            batch_id: admitted.batch_id, transaction_id: h96('d7'), inclusion_height: 1175, block_hash: h96('e7'), state_root: h96('f7'),
            accepted: true, code: 'accepted', fee: 10,
            finality: { kind: 'validator_quorum_block_certificate_v1', height: 1175, block_hash: h96('e7'), state_root: h96('f7'), quorum: 5, validator_count: 6, certificate_json: '{}' },
        };
        c.state.receipts.set(chained.intent_id, accepted);
        const proposerOnly = await three.receipt(chained, 'alpha');
        assert.strictEqual(proposerOnly.code, 'private_receipt_unconfirmed');
        a.state.records.get(chained.intent_id).state = 'unknown';
        assert.strictEqual((await three.receipt(chained, 'alpha')).code, 'private_receipt_unconfirmed', 'accepted plus unknown stays unconfirmed');
        a.state.receipts.set(chained.intent_id, accepted);
        const followed = await three.receipt(chained, 'alpha');
        assert.strictEqual(followed.state, 'accepted');
        assert.strictEqual(followed.inclusion_height, 1175);
        assert.deepStrictEqual(followed.finality, accepted.finality);
        c.server.close();
        for (const socket of c.state.sockets) socket.destroy();

        // Transport failures carry a class from the closed list, set where the
        // error is thrown; system codes are mapped and never passed through, and
        // no upstream text reaches the caller.
        const systemError = (code) => Object.assign(new Error(`connect ${code} sensitive-upstream:1`), { code });
        for (const [thrown, code] of [
            [rpcTransportError('rpc_timeout', 'RPC timeout from sensitive-upstream'), 'rpc_timeout'],
            [rpcTransportError('rpc_connection_closed', 'RPC connection closed by sensitive-upstream'), 'rpc_connection_closed'],
            [rpcTransportError('rpc_invalid_json', 'invalid JSON from sensitive-upstream'), 'rpc_invalid_json'],
            [rpcTransportError('rpc_response_id_mismatch', 'RPC response id mismatch from sensitive-upstream'), 'rpc_response_id_mismatch'],
            [systemError('ECONNRESET'), 'rpc_connection_reset'],
            [systemError('ECONNREFUSED'), 'rpc_connection_refused'],
            [systemError('EPIPE'), 'rpc_connection_reset'],
            [systemError('ETIMEDOUT'), 'rpc_timeout'],
            [systemError('EHOSTUNREACH'), 'rpc_unreachable'],
            [Object.assign(new Error('x'), { code: 'sensitive-upstream-code' }), 'rpc_transport_error'],
            [new Error('RPC timeout from sensitive-upstream'), 'rpc_transport_error'],
            [new Error('unexpected sensitive-upstream body'), 'rpc_transport_error'],
        ]) {
            const failedRead = createPrivateActions({ env: privateEnv, rpcRequest: () => { throw thrown; } });
            await assert.rejects(failedRead.snapshot({ address: WALLET }), (error) =>
                error.statusCode === 503 && error.code === 'private_snapshot_unavailable'
                && error.message.endsWith(`: ${code}`) && RPC_TRANSPORT_ERROR_CLASSES.includes(code)
                && !error.message.includes('sensitive-upstream') && !/\bE[A-Z]{3,}\b/.test(error.message));
        }
        assert.throws(() => rpcTransportError('sensitive-upstream', 'x'), /unknown RPC transport class/);

        // The browser and gateway decode the same eight release vectors as Rust.
        const wasm = await import('../wallet-web/src/wasm/postfiat_wallet_wasm.js');
        wasm.initSync({module: fs.readFileSync(path.join(__dirname,'../wallet-web/src/wasm/postfiat_wallet_wasm_bg.wasm'))});
        const address = wasm.pq_encode_address(DOMAIN.chain_id, DOMAIN.genesis_hash, new Uint8Array(48).fill(17), new Uint8Array(1568).fill(1));
        wasm.pq_check_address(DOMAIN.chain_id, DOMAIN.genesis_hash, address);
        assert.throws(() => wasm.pq_check_address(DOMAIN.chain_id + '-other', DOMAIN.genesis_hash, address));
        assert.throws(() => wasm.pq_encode_address(DOMAIN.chain_id, DOMAIN.genesis_hash, new Uint8Array(47), new Uint8Array(1568)));
        const vectorDir = path.join(__dirname, '../tools/pft-binius-shielded-pq/l1-vectors');
        const files = fs.readdirSync(vectorDir).filter(f => f.endsWith('.bin')).sort();
        assert.equal(files.length, 8);
        for (const file of files) {
            const body = fs.readFileSync(path.join(vectorDir, file));
            const json = JSON.stringify({kind:'pq_payment_v1',body:body.toString('base64')});
            const parsed = parsePublicAction(json);
            const signed = JSON.parse(wasm.pq_review_payment(json));
            if (file === 'pft-shield.bin' || file === 'pft-pay.bin') {
                const route = createPrivateActions({
                    prefix: '/api/private/v1/pq/',
                    env: { ...privateEnv, WALLET_PROXY_PRIVATE_ACTIONS_POOL_ID: parsed.poolId,
                        WALLET_PROXY_PRIVATE_ACTIONS_BASE_ASSET_ID: '00'.repeat(48),
                        WALLET_PROXY_PRIVATE_ACTIONS_STORE: path.join(storeDir, 'pq') },
                    rpcRequest: oneShot,
                });
                const intent = intentIdFor(DOMAIN, json);
                if (!parsed.payer) {
                    const body = {address:null,intent_id:intent,action_json:json,capability:'12'.repeat(32)};
                    const before = a.state.submits.length;
                    await assert.rejects(route.submit(body, 'pq-owner'), e => e.code === 'private_capability_missing');
                    assert.equal(a.state.submits.length, before);
                    await route.authorize({intent_id:intent, capability_hash:capabilityHash(body.capability)});
                }
                const admitted = await route.submit({address:parsed.payer,intent_id:intent,action_json:json, ...(!parsed.payer && {capability:'12'.repeat(32)})}, 'pq-owner');
                assert.equal(admitted.state, 'queued');
                assert.equal(admitted.statement_id, parsePublicAction(json, DOMAIN).statementId);
                for (const node of [a,b]) assert.equal(submitsFor(node,intent).length, 1, node.validatorId);
            }
            const python = spawnSync('python3',['-c', [
                'import json,sys', 'from postfiat_rpc.client import private_action_hash, private_action_intent_id',
                'net,action=json.load(sys.stdin)',
                'print(json.dumps([private_action_hash(action), private_action_intent_id(**net,action_json=action)]))',
            ].join('\n')], {input:JSON.stringify([DOMAIN,json]), encoding:'utf8',
                env:{...process.env,PYTHONPATH:path.join(__dirname,'../python')}});
            assert.equal(python.status, 0);
            assert.deepEqual(JSON.parse(python.stdout),[signed.action_hash,intentIdFor(DOMAIN,json)]);
            assert.equal(signed.asset, parsed.assetId);
            assert.equal(signed.payer, parsed.payer);
            assert.equal(parsed.canonical,json);
            const mutations = [[6, 3]];
            if (file === 'pfusdc-pay.bin' || file === 'pfusdc-exit.bin') {
                assert.equal(parsed.payer, null);
                // The published wire corpus uses an archive-only issue. Use the
                // generic handler with that exact allowed issue for this relay test.
                const opts = {env: {...privateEnv, WALLET_PROXY_PRIVATE_ACTIONS_POOL_ID: parsed.poolId,
                    WALLET_PROXY_PRIVATE_ACTIONS_BASE_ASSET_ID: parsed.assetId,
                    WALLET_PROXY_PRIVATE_ACTIONS_STORE: path.join(storeDir, 'issued') }};
                const request = {address:null, intent_id:intentIdFor(DOMAIN,json), action_json:json, capability:require('crypto').randomBytes(32).toString('hex')};
                const route = createPrivateActions({...opts, rpcRequest:oneShot});
                for (const method of ['submit', 'receipt']) {
                    await assert.rejects(route[method]({...request, address:WALLET}, WALLET),
                        e => e.code === 'private_action_address_mismatch');
                }
                await route.authorize({intent_id:request.intent_id, capability_hash:capabilityHash(request.capability)});
                const refusal = createPrivateActions({...opts,
                    rpcRequest: async (_, req) => req.method === 'private_action_submit'
                        ? {ok:false, error:{code:'pq_fee_mismatch'}}
                        : {ok:true, result:{schema:'postfiat.private_action_receipt.v1',
                            intent_id:request.intent_id, state:'pending_unknown'}}});
                await assert.rejects(refusal.submit(request, WALLET),
                    e => e.statusCode === 409 && e.code === 'pq_fee_mismatch'
                        && e.unreserved.intent_id === request.intent_id && e.unreserved.action_hash === signed.action_hash);
                const admitted = await route.submit(request, WALLET);
                assert.equal(admitted.state, 'queued');
                for (const peer of [a,b]) {
                    assert.equal(submitsFor(peer, request.intent_id).at(-1).session_scope, 'pq-private-spend:' + route.store.read(request.intent_id).capability_hash);
                }
                assert.ok(!JSON.stringify(route.store.read(request.intent_id)).includes(WALLET));
                const record = route.store.read(request.intent_id);
                assert.equal(Object.hasOwn(record, 'principal'), false);
                assert.ok(!JSON.stringify(record).includes(request.capability));
                let upstreamCalls = 0;
                const denied = createPrivateActions({...opts, rpcRequest:() => { upstreamCalls++; }});
                await assert.rejects(denied.receipt({...request, capability:'00'.repeat(32)}, WALLET),
                    e => e.statusCode === 403);
                for (const method of ['receipt','submit']) {
                    await assert.rejects(denied[method]({...request, capability:'00'.repeat(32)}, WALLET),
                        e => e.statusCode === 403);
                }
                assert.equal(upstreamCalls, 0);
                await route.receipt(request, 'a different login');
                route.store.write({...record, capability_hash:undefined, principal:'legacy'});
                const upgraded = createPrivateActions({...opts, rpcRequest:() => { upstreamCalls++; }});
                assert.ok(!Object.hasOwn(upgraded.store.read(request.intent_id), 'principal'));
                for (const method of ['receipt','submit'])
                    await assert.rejects(upgraded[method](request, WALLET), e => e.code === 'private_legacy_record');
                assert.equal(upstreamCalls, 0);
                route.store.write(record);
                mutations.push([5, 1], [63, 1], [71, 1]);
            }
            for (const [offset, value] of mutations) {
                const invalid = Buffer.from(body);
                invalid[offset] = value;
                const malformed = JSON.stringify({kind:'pq_payment_v1', body:invalid.toString('base64')});
                assert.throws(() => parsePublicAction(malformed));
                assert.throws(() => wasm.pq_review_payment(malformed));
            }
        }
        console.log('8 shared PQ payment vectors: WASM, gateway and Python agree');
        // Bound ingress v2 with commitment_opening: verify gateway submit + receipt routing,
        // distinct batch_id/action_hash from unbound ingress, upstream pre-activation refusal,
        // and strict parse rejection of null/extra subfields.
        const boundVector = positive.asset_orchard_ingress_v2_bound;
        assert.ok(boundVector, 'vectors.json must define asset_orchard_ingress_v2_bound');
        assert.notStrictEqual(boundVector.batch_id, ingress.batch_id);
        assert.notStrictEqual(boundVector.action_hash, ingress.action_hash);
        for (const s of [a, b]) {
            const sentBound = submitsFor(s, boundVector.intent_id);
            assert.strictEqual(sentBound.length, 1);
            assert.strictEqual(sentBound[0].action_json, boundVector.action_json);
            assert.ok(JSON.parse(sentBound[0].action_json).commitment_opening);
        }
        const boundReceipt = await post(port, 'receipt', body(boundVector));
        assert.strictEqual(boundReceipt.statusCode, 200, JSON.stringify(boundReceipt.body));
        assert.strictEqual(boundReceipt.body.intent_id, boundVector.intent_id);
        assert.strictEqual(boundReceipt.body.batch_id, boundVector.batch_id);
        assert.strictEqual(boundReceipt.body.state, 'queued');

        const boundIngressObj = {
            ...JSON.parse(ingress.action_json),
            commitment_opening: {
                g_d: '00000000ed302d991bf94c09fc98462200000000000000000000000000000040',
                pk_d: '00000000ed302d991bf94c09fc98462200000000000000000000000000000040',
                rho: '16' + '00'.repeat(31),
                psi: '17' + '00'.repeat(31),
                rcm: '18' + '00'.repeat(31),
            },
        };
        const parsedBound = parsePublicAction(JSON.stringify(boundIngressObj));
        assert.strictEqual(parsedBound.kind, 'asset_orchard_ingress_v2');
        assert.strictEqual(parsedBound.canonical, JSON.stringify(boundIngressObj));
        const boundSubmit = await post(port, 'submit', withIntent(parsedBound.canonical));
        assert.strictEqual(boundSubmit.statusCode, 202, JSON.stringify(boundSubmit.body));
        assert.strictEqual(boundSubmit.body.state, 'queued');
        for (const s of [a, b]) {
            const sent = submitsFor(s, boundSubmit.body.intent_id);
            assert.strictEqual(sent.length, 1);
            assert.strictEqual(sent[0].action_json, parsedBound.canonical);
        }
        // Non-final activation refusal (e.g. before ratification) keeps the record queued without
        // reserving on validators; final upstream rejection marks the bound ingress rejected.
        const boundNotActiveObj = {
            ...boundIngressObj,
            commitment_opening: { ...boundIngressObj.commitment_opening, rcm: '19' + '00'.repeat(31) },
        };
        const boundNotActiveReq = withIntent(parsePublicAction(JSON.stringify(boundNotActiveObj)).canonical);
        a.state.submitError = 'asset_orchard_ingress_v2_commitment_opening_not_active';
        b.state.submitError = 'asset_orchard_ingress_v2_commitment_opening_not_active';
        const boundNotActiveResp = await post(port, 'submit', boundNotActiveReq);
        assert.strictEqual(boundNotActiveResp.statusCode, 202, JSON.stringify(boundNotActiveResp.body));
        assert.strictEqual(boundNotActiveResp.body.state, 'queued');
        assert.strictEqual(a.state.records.has(boundNotActiveReq.intent_id), false);
        assert.strictEqual(b.state.records.has(boundNotActiveReq.intent_id), false);

        const boundRejectedObj = {
            ...boundIngressObj,
            commitment_opening: { ...boundIngressObj.commitment_opening, rcm: '1a' + '00'.repeat(31) },
        };
        const boundRejectedReq = withIntent(parsePublicAction(JSON.stringify(boundRejectedObj)).canonical);
        a.state.submitError = 'private_action_rejected';
        b.state.submitError = 'private_action_rejected';
        const boundRejectedResp = await post(port, 'submit', boundRejectedReq);
        a.state.submitError = null;
        b.state.submitError = null;
        assert.strictEqual(boundRejectedResp.statusCode, 202, JSON.stringify(boundRejectedResp.body));
        assert.strictEqual(boundRejectedResp.body.state, 'rejected');
        assert.throws(
            () => parsePublicAction(JSON.stringify({ ...boundIngressObj, commitment_opening: null })),
            (err) => err.code === 'private_action_malformed',
        );
        assert.throws(
            () => parsePublicAction(JSON.stringify({
                ...boundIngressObj,
                commitment_opening: { ...boundIngressObj.commitment_opening, nk: '19' + '00'.repeat(31) },
            })),
            (err) => err.code === 'private_action_unknown_fields',
        );

        // Once orchard_deposit_binding_v1 is active (#660) a burn carries orchard_delivery
        // inside what it signs. This fixture adds the field to an already signed burn, so its
        // signature does not cover it: the proxy does not check burn signatures, the node
        // does. The field is admitted and re-serialized in serde order: right after the
        // operation tag, before owner, wherever the client put it.
        const deliveredIngressObj = JSON.parse(JSON.stringify(boundIngressObj));
        const plainUnsigned = deliveredIngressObj.burn_transaction.unsigned;
        assert.strictEqual(plainUnsigned.orchard_delivery, undefined);
        const deliveredUnsigned = {};
        for (const [key, value] of Object.entries(plainUnsigned)) {
            if (key === 'owner') deliveredUnsigned.orchard_delivery = '7c'.repeat(48);
            deliveredUnsigned[key] = value;
        }
        deliveredIngressObj.burn_transaction.unsigned = deliveredUnsigned;
        const parsedDelivered = parsePublicAction(JSON.stringify(deliveredIngressObj));
        assert.strictEqual(parsedDelivered.canonical, JSON.stringify(deliveredIngressObj));
        const { orchard_delivery: delivery, ...withoutDelivery } = deliveredUnsigned;
        const reordered = JSON.parse(JSON.stringify(deliveredIngressObj));
        reordered.burn_transaction.unsigned = { ...withoutDelivery, orchard_delivery: delivery };
        assert.strictEqual(parsePublicAction(JSON.stringify(reordered)).canonical, parsedDelivered.canonical);
        const deliveredSubmit = await post(port, 'submit', withIntent(parsedDelivered.canonical));
        assert.strictEqual(deliveredSubmit.statusCode, 202, JSON.stringify(deliveredSubmit.body));
        for (const s of [a, b]) {
            const sent = submitsFor(s, deliveredSubmit.body.intent_id);
            assert.strictEqual(sent.length, 1);
            assert.strictEqual(sent[0].action_json, parsedDelivered.canonical);
        }
        // The delivery is a SHA3-384 digest: 96 lowercase hex characters or refused.
        for (const malformed of [7, '', '7c'.repeat(47), '7c'.repeat(49), '7C'.repeat(48), 'zz'.repeat(48)]) {
            assert.throws(
                () => parsePublicAction(JSON.stringify({
                    ...deliveredIngressObj,
                    burn_transaction: { ...deliveredIngressObj.burn_transaction,
                        unsigned: { ...deliveredUnsigned, orchard_delivery: malformed } },
                })),
                (err) => err.code === 'private_action_malformed',
                JSON.stringify(malformed),
            );
        }

        // Once status reports orchard_deposit_binding_v1_activation_height active at height + 1,
        // orchardPreflight rejects missing or tampered orchard_delivery with 409 orchard_delivery_mismatch
        // and admits an ingress carrying the exact computed SHA3-384 digest.
        a.state.depositBindingHeight = a.state.tip.height + 1;
        b.state.depositBindingHeight = b.state.tip.height + 1;
        const missingDeliveryObj = JSON.parse(JSON.stringify(boundIngressObj));
        missingDeliveryObj.burn_transaction.unsigned.sequence = 9001;
        const missingDeliveryResp = await post(port, 'submit', withIntent(parsePublicAction(JSON.stringify(missingDeliveryObj)).canonical));
        assert.strictEqual(missingDeliveryResp.statusCode, 409, JSON.stringify(missingDeliveryResp.body));
        assert.strictEqual(missingDeliveryResp.body.code, 'orchard_delivery_mismatch');

        const tamperedDeliveryObj = JSON.parse(JSON.stringify(deliveredIngressObj));
        tamperedDeliveryObj.burn_transaction.unsigned.sequence = 9002;
        tamperedDeliveryObj.burn_transaction.unsigned.orchard_delivery = '9a'.repeat(48);
        const tamperedDeliveryResp = await post(port, 'submit', withIntent(parsePublicAction(JSON.stringify(tamperedDeliveryObj)).canonical));
        assert.strictEqual(tamperedDeliveryResp.statusCode, 409, JSON.stringify(tamperedDeliveryResp.body));
        assert.strictEqual(tamperedDeliveryResp.body.code, 'orchard_delivery_mismatch');

        const exactDeliveryObj = JSON.parse(JSON.stringify(deliveredIngressObj));
        exactDeliveryObj.burn_transaction.unsigned.sequence = 9003;
        const exactOpening = {
            g_d: exactDeliveryObj.commitment_opening.g_d,
            pk_d: exactDeliveryObj.commitment_opening.pk_d,
            rho: exactDeliveryObj.commitment_opening.rho,
            psi: exactDeliveryObj.commitment_opening.psi,
            rcm: exactDeliveryObj.commitment_opening.rcm,
        };
        const expectedExactDigest = sha3Hex(
            'postfiat.account.orchard.delivery.v1',
            JSON.stringify([
                exactDeliveryObj.pool_id,
                exactDeliveryObj.asset_id,
                exactDeliveryObj.amount,
                exactDeliveryObj.output_commitment,
                exactDeliveryObj.encrypted_output,
                exactOpening,
            ]),
        );
        exactDeliveryObj.burn_transaction.unsigned.orchard_delivery = expectedExactDigest;
        const exactCanonical = parsePublicAction(JSON.stringify(exactDeliveryObj)).canonical;
        const exactSubmit = await post(port, 'submit', withIntent(exactCanonical));
        assert.strictEqual(exactSubmit.statusCode, 202, JSON.stringify(exactSubmit.body));
        for (const s of [a, b]) {
            const sent = submitsFor(s, exactSubmit.body.intent_id);
            assert.strictEqual(sent.length, 1);
            assert.strictEqual(sent[0].action_json, exactCanonical);
        }
        a.state.depositBindingHeight = undefined;
        b.state.depositBindingHeight = undefined;

        // Root-account chain reporting orchard_delivery_hash='SHA-384' requires SHA-384 digest
        // even when orchard_deposit_binding_v1_activation_height is unset, and rejects SHA3-384 digest.
        a.state.deliveryHash = 'SHA-384';
        b.state.deliveryHash = 'SHA-384';
        const wrongHashObj = JSON.parse(JSON.stringify(exactDeliveryObj));
        wrongHashObj.burn_transaction.unsigned.sequence = 9004;
        const wrongHashResp = await post(port, 'submit', withIntent(parsePublicAction(JSON.stringify(wrongHashObj)).canonical));
        assert.strictEqual(wrongHashResp.statusCode, 409, JSON.stringify(wrongHashResp.body));
        assert.strictEqual(wrongHashResp.body.code, 'orchard_delivery_mismatch');

        const sha2DeliveryObj = JSON.parse(JSON.stringify(exactDeliveryObj));
        sha2DeliveryObj.burn_transaction.unsigned.sequence = 9005;
        sha2DeliveryObj.burn_transaction.unsigned.orchard_delivery = crypto.createHash('sha384')
            .update(Buffer.from('postfiat.account.orchard.delivery.v1', 'utf8'))
            .update(Buffer.from([0]))
            .update(Buffer.from(JSON.stringify([
                sha2DeliveryObj.pool_id,
                sha2DeliveryObj.asset_id,
                sha2DeliveryObj.amount,
                sha2DeliveryObj.output_commitment,
                sha2DeliveryObj.encrypted_output,
                exactOpening,
            ]), 'utf8'))
            .digest('hex');
        const sha2Canonical = parsePublicAction(JSON.stringify(sha2DeliveryObj)).canonical;
        const sha2Submit = await post(port, 'submit', withIntent(sha2Canonical));
        assert.strictEqual(sha2Submit.statusCode, 202, JSON.stringify(sha2Submit.body));
        a.state.deliveryHash = undefined;
        b.state.deliveryHash = undefined;

        // Disabled without a configured domain.
        const disabled = createPrivateActions({ env: {} });
        assert.strictEqual(disabled.enabled, false);

        console.log('private action routes regression passed');
    } finally {
        await new Promise((resolve) => server.close(resolve));
        for (const s of [a, b]) {
            s.server.close();
            for (const socket of s.state.sockets) socket.destroy();
        }
    }
}

main().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
