import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { createServer } from 'node:http';
import { mkdtempSync, readFileSync, rmSync, writeFileSync, existsSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { randomBytes } from 'node:crypto';
import test from 'node:test';
import { appointmentId, transferId } from './ids.mjs';
import { results, summary } from './results.mjs';
import { connect } from './rpc.mjs';
import { measure, paymentTraffic } from './measure.mjs';
import { account, collectVotes, fast, deposit } from './wallet.mjs';
import { fastSteps, normalSteps, recorder } from './timing.mjs';
import * as wasm from '../../wallet-extension/wasm/postfiat_wallet_wasm.js';

const { WebSocketServer } = createRequire(new URL('../../wallet-proxy/package.json', import.meta.url))('ws');
const run = fileURLToPath(new URL('./run', import.meta.url));
const domain = { chain_id: 'payments-test', genesis_hash: 'aa'.repeat(48), protocol_version: 1 };
const generate = () => wasm.root_wallet_keygen(domain.chain_id, domain.genesis_hash, 1,
  randomBytes(32).toString('hex'), randomBytes(32).toString('hex'));
const pair = [generate(), generate()];

async function fixture(t, options = {}) {
  const temp = mkdtempSync(join(tmpdir(), 'payments-'));
  const out = join(temp, 'run');
  const ws = new WebSocketServer({ host: '127.0.0.1', port: 0 });
  await once(ws, 'listening');
  t.after(() => {
    ws.close();
    rmSync(temp, { recursive: true, force: true });
  });
  const accounts = pair.map((w, i) => ({
    address: w.address, balance: i ? 0 : 100000, sequence: 0,
    ...(options.fresh ? {} : { public_key_hex: w.everyday_public_key_hex, root_authority: { epoch: 1 } }),
  }));
  const files = pair.flatMap((w, i) => ['root', 'everyday'].flatMap(kind => {
    const name = kind + '-' + (i + 1);
    const file = join(temp, name);
    writeFileSync(file, w[kind + '_backup_json'], { mode: 0o600 });
    return ['--' + name, file];
  }));
  const log = [];
  const receipts = new Map();
  let child;
  const [a, b] = accounts;
  ws.on('connection', socket => socket.on('message', data => {
    const { method, params, id } = JSON.parse(data);
    log.push(method);
    let result;
    if (method === 'status') result = { ...domain, validator_count: 6, block_height: 10 };
    else if (method === 'account') result = accounts.find(row => row.address === params.address);
    else if (method === 'transfer_fee_quote') {
      result = { ...domain, ...params, minimum_fee: 40, sequence: a.sequence + 1,
        sender_meets_reserve_after_transfer: true };
    } else if (method === 'asset_fee_quote') {
      result = { ...domain, source: params.source, operation: JSON.parse(params.operation_json),
        sequence: 1, minimum_fee: 400, sender_meets_reserve_after_fee: true };
    } else if (method === 'mempool_submit_signed_asset_transaction_finality') {
      const signed = JSON.parse(params.signed_asset_transaction_json);
      const tx_id = appointmentId(signed);
      a.public_key_hex = pair[0].everyday_public_key_hex;
      a.root_authority = { epoch: 1 };
      a.balance -= signed.unsigned.fee;
      result = { receipt: { tx_id, accepted: true } };
    } else if (method === 'mempool_submit_signed_transfer_finality') {
      const signed = JSON.parse(params.signed_transfer_json);
      const tx_id = transferId(signed, 1);
      const { amount, fee, sequence } = signed.unsigned;
      assert.equal(sequence, a.sequence + 1);
      const receipt = { tx_id, accepted: !options.refuse };
      if (receipt.accepted) {
        a.balance -= amount + fee;
        b.balance += amount;
        a.sequence++;
      }
      receipts.set(tx_id, receipt);
      if (options.kill && receipts.size === 1) return child.kill('SIGKILL');
      if (options.drop) return socket.terminate();
      result = options.poll ? { receipt: { tx_id: 'wrong', accepted: true } } : { finality: { receipt } };
      Object.assign(result, options.timings);
    } else if (method === 'receipts') {
      result = [receipts.get(params.tx_id)].filter(Boolean);
    } else assert.fail('Unexpected RPC: ' + method);
    const respond = () => socket.send(JSON.stringify({ id, ok: true, result }));
    if (result?.total_ms) setTimeout(respond, Math.ceil(result.total_ms));
    else respond();
  }));
  return {
    log, out,
    rows(name = 'samples') {
      return readFileSync(join(out, name + '.jsonl'), 'utf8').trim().split('\n').map(s => JSON.parse(s));
    },
    async start({ count = 1, fee = 1000, total = 100000, extra = [] } = {}) {
      child = spawn(process.execPath, [run, '--proxy', 'ws://127.0.0.1:' + ws.address().port,
        ...files, '--out', out, '--release', 'test', '--commit', '1234567', '--source', 'simulated',
        '--step', 'normal-payment', '--gap-ms', '0', '--count', String(count),
        '--max-fee-atoms', String(fee), '--max-total-atoms', String(total), ...extra]);
      let stdout = '', stderr = '';
      child.stdout.on('data', chunk => { stdout += chunk; });
      child.stderr.on('data', chunk => { stderr += chunk; });
      const [code, signal] = await once(child, 'close');
      assert(!stdout.includes(temp) && !stderr.includes(temp));
      return { code, signal, stdout, stderr };
    },
  };
}

test('count, one appointment, matching receipt only and idempotent rerun', async t => {
  const f = await fixture(t, { fresh: true, poll: true });
  for (let i = 0; i < 2; i++) {
    const result = await f.start({ count: 3 });
    assert.equal(result.code, 0, result.stderr);
    assert.deepEqual(JSON.parse(result.stdout), f.rows('measurements')[0]);
  }
  assert.equal(f.rows().filter(row => row.setup).length, 1);
  assert.equal(f.rows('measurements')[0].confirmed, 3);
  assert.deepEqual(f.rows().map(r => r.client_proxy.exchanges), [1, 2, 2, 2]);
  assert.deepEqual(f.rows('measurements')[0].client_proxy.exchanges, { p50: 2, p95: 2 });
  assert.equal(f.rows('measurements')[0].substeps, undefined);
  assert.equal(f.log.filter(m => m === 'receipts').length, 3);
  assert.equal(f.log.filter(m => m.startsWith('mempool_')).length, 4);
  assert.equal((await f.start({ count: 4 })).code, 1);
});

test('refusal stops the series without a latency or retry', async t => {
  const f = await fixture(t, { refuse: true });
  assert.equal((await f.start({ count: 2 })).code, 1);
  assert.equal((await f.start({ count: 2 })).code, 1);
  const [r] = f.rows('measurements');
  assert.deepEqual([r.tries, r.confirmed, r.refused, r.wait_ms.p50], [1, 0, 1, null]);
  assert.equal(f.log.filter(m => m.startsWith('mempool_')).length, 1);
});

for (const mode of ['drop', 'kill']) {
  test(mode + ' after submit recovers by ID before any new send', async t => {
    const f = await fixture(t, { [mode]: true });
    const first = await f.start({ count: 2 });
    if (mode === 'kill') assert.equal(first.signal, 'SIGKILL');
    else assert.equal(first.code, 1);
    const at = f.log.length;
    const second = await f.start({ count: 2 });
    assert.equal(f.log[at + 1], 'receipts');
    if (mode === 'drop') assert.equal((await f.start({ count: 2 })).code, 0);
    else assert.equal(second.code, 0, second.stderr);
    assert.equal(f.log.filter(m => m.startsWith('mempool_')).length, 2);
    assert.equal(f.rows()[0].wait_ms, null);
    assert.equal(f.rows()[0].client_proxy, null);
    assert.equal(f.rows('measurements')[0].confirmed, 2);
  });
}

test('fee and total limits stop before the next write', async t => {
  const f = await fixture(t);
  assert.match((await f.start({ fee: 39 })).stderr, /max-fee-atoms/);
  assert(!f.log.some(m => m.startsWith('mempool_')));
  const g = await fixture(t);
  assert.match((await g.start({ total: 4079, count: 2 })).stderr, /max-total-atoms/);
  assert.equal(g.rows().length, 1);
});

test('dry run signs locally without sending or advancing state', async t => {
  const f = await fixture(t);
  const result = await f.start({ count: 2, extra: ['--dry-run'] });
  assert.equal(result.code, 0, result.stderr);
  assert.equal(JSON.parse(result.stdout).preview.length, 2);
  assert(!f.log.some(m => m.startsWith('mempool_')));
  assert(!existsSync(f.out));
});

test('nearest rank excludes missing confirmations and mixed fees', () => {
  const samples = [1, 2, 3, 5, null].map((wait_ms, i) => ({
    step: 'fast-payment', accepted: true, wait_ms, fee_atoms: i,
  }));
  const [r] = summary(samples, {});
  assert.deepEqual(r.wait_ms, { p50: 2, p90: 5, max: 5 });
  assert.equal(r.fee_atoms, null);
});

test('wallet signs deposit, FastPay transfer and withdrawal with the quoted fees', async () => {
  const wallets = pair.map(w => ({ address: w.address, publicKey: w.everyday_public_key_hex,
    sign: (epoch, kind, value) => wasm.root_wallet_sign_everyday_tx(w.everyday_backup_json,
      BigInt(epoch), kind, JSON.stringify(value)) }));
  const group = { ...domain, registry_root: 'bb'.repeat(48), quorum: 5, committee_epoch: 1,
    valid_from_height: 1, new_orders_through_height: 100,
    validators: Array.from({ length: 6 }, (_, i) => ({ validator_id: 'validator-' + i })) };
  const ctx = { wallets, domain, validators: 6, maxFee: 1800, wrap: 20000, amount: 2000, budget: fee => fee,
    async call(method, params) {
      if (method === 'owned_recovery_capabilities') return {
        domain: { ...domain, schema: 'postfiat-owned-certificate-domain-v3', registry_id: group.registry_root },
        validator_count: 6, quorum: 5, committee_epoch: 1, current_height: 10,
        policy: { max_validity_blocks: 10, max_recovery_blocks: 10 },
      };
      if (method === 'fastpay_recovery_committee') return { active: true, committee: group };
      if (method === 'fastpay_fee_quote') return { ...params, chain_id: domain.chain_id,
        weight_bytes: params.estimated_weight_bytes, outputs_count: params.operation === 'unwrap' ? 0 : 2,
        minimum_fee: 0 };
      return { ...domain, block_height: 10, minimum_transfer_fee: 1, account_reserve: 10 };
    } };
  const a = { balance: 50000, epoch: 1, keyStart: 1, sequence: 0 };
  const owned = { total: 20000, objects: [{ id: 'cc'.repeat(48), version: 1, value: 20000 }] };
  const wrap = await deposit(ctx, a, { total: 0 });
  assert.equal(wrap.id.length, 96);
  for (const unwrap of [false, true]) {
    const plan = await fast(ctx, unwrap, a, owned, { total: 0 });
    assert.equal(plan.signed.order.recovery.lock_id, plan.id);
    assert.equal(plan.signed.order.fee, 0);
    assert.equal(plan.amount, unwrap ? 20000 : 2000);
  }
  for (const [committeeStart, keyStart, start] of [[1, 1, 9], [9, 1, 9], [10, 1, 10], [1, 10, 10]]) {
    group.valid_from_height = committeeStart;
    const { signed } = await fast(ctx, false, { ...a, keyStart }, owned, { total: 0 });
    const { valid_from_height, expires_at_height, recovery_closes_at_height } = signed.order.recovery;
    assert.deepEqual([valid_from_height, expires_at_height, recovery_closes_at_height], [start, start + 10, start + 20]);
  }
});

test('account reports the first block of the appointed key', async () => {
  const [{ address, everyday_public_key_hex: publicKey }] = pair;
  const epochs = [{ epoch: 1, active_from_height: 3 }, { epoch: 2, active_from_height: 8 }];
  const call = async () => ({ address, public_key_hex: publicKey, balance: 1, sequence: 0,
    root_authority: { epoch: 2, epochs } });
  assert.equal((await account(call, { address, publicKey })).keyStart, 8);
});

test('a vote refused as too early gets the same signed bytes again, a few times at most', async t => {
  const server = new WebSocketServer({ host: '127.0.0.1', port: 0 });
  t.after(() => server.close());
  await once(server, 'listening');
  const sent = new Map();
  let refusals = 1;
  server.on('connection', socket => socket.on('message', data => {
    const { id, params } = JSON.parse(data);
    const { validator_id, order_json } = params;
    const orders = sent.get(validator_id) ?? [];
    sent.set(validator_id, [...orders, order_json]);
    const early = validator_id === 1 && orders.length < refusals;
    socket.send(JSON.stringify(early
      ? { id, ok: false, error: { code: 'owned_sign_v3_failed', message: 'FastPay order refused: NotYetValid' } }
      : { id, ok: true, result: { validator_id, signature_hex: 'signature' } }));
  }));
  const rpc = await connect({ proxy: 'ws://127.0.0.1:' + server.address().port });
  t.after(() => rpc.close());
  const members = new Map([1, 2, 3, 4].map(id => [id, null]));
  const collect = () => collectVotes(rpc.call, 'owned_sign_v3', '{"signed":1}', members, 4);
  assert.equal((await collect()).votes.length, 4);
  assert.deepEqual([...sent].sort().map(([id, orders]) => [id, orders.length]), [[1, 2], [2, 1], [3, 1], [4, 1]]);
  assert.deepEqual(new Set([...sent.values()].flat()), new Set(['{"signed":1}']));
  sent.clear();
  refusals = Infinity;
  await assert.rejects(collect(), { code: 'owned_sign_v3_failed' });
  assert.equal(sent.get(1).length, 4);
});

test('restart after FastPay apply requires matching block evidence without another vote', async t => {
  const dir = mkdtempSync(join(tmpdir(), 'payments-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const wallets = pair.map(w => ({ address: w.address }));
  const step = 'fast-payment';
  const options = { dir, count: 1, step, perCycle: 1, amount: 2000, wrap: 20000,
    maxFee: 1800, maxTotal: 5000, meta: { validators: 6 } };
  const { count, amount, wrap, maxFee, maxTotal, meta } = options;
  const identity = { domain, addresses: wallets.map(w => w.address), count, series: [step],
    amount, wrap, maxFee, maxTotal };
  const log = results(dir, identity, meta);
  const row = { step, id: 'ab'.repeat(48), amount_atoms: amount, fee_atoms: 0, accepted: true,
    wait_ms: 12, quorum: 5, acknowledgements: 5, terminal_digest: 'cd'.repeat(48),
    certificate_digest: 'ef'.repeat(48), measured_at: new Date().toISOString() };
  log.finish(row);
  const validators = Array.from({ length: 6 }, (_, i) => ({ validator_id: 'validator-' + i }));
  const registry = 'ab'.repeat(48);
  const group = { ...domain, registry_root: registry, quorum: 5, committee_epoch: 1,
    valid_from_height: 1, new_orders_through_height: 100, validators };
  let reads = 0;
  async function call(method, params) {
    if (method === 'owned_recovery_capabilities') return {
      domain: { ...domain, registry_id: registry }, committee_epoch: 1,
      validator_count: 6, quorum: 5, current_height: 10,
    };
    if (method === 'fastpay_recovery_committee') return { active: true, committee: group };
    assert.equal(method, 'owned_fence_status');
    assert.equal(params.lock_id, row.id);
    reads++;
    return { answers: validators.map(({ validator_id }, i) => ({
      ok: true, validator_id,
      status: { ...domain, validator_id, lock_id: row.id, signature_hex: 'placeholder',
        committee_epoch: 1, registry_root: registry, fence_digest: row.terminal_digest,
        decision: { confirmed: { certificate_digest: i < 2 && reads === 1 ? 'other' : row.certificate_digest } },
        anchored_at_or_before_height: 10 },
    })) };
  }
  for (let i = 0; i < 2; i++) {
    const report = JSON.parse(await measure(options, call, wallets, domain, 6));
    assert.equal(report.wait_ms.p50, 12);
    assert.equal(report.confirmed, 1);
    assert.equal(report.note, '');
  }
  assert.equal(reads, 2);
  assert.equal(JSON.parse(readFileSync(join(dir, 'samples.jsonl'))).anchor_height_bound, 10);
  // Routes are never pooled, so a proxy run cannot continue through the browser.
  await assert.rejects(measure({ ...options, port: 9222 }, call, wallets, domain, 6), /Run settings/);
});

test('CLI traces all calls and splits normal confirmation without logging payloads', async t => {
  const timings = { readiness_wait_ms: 0, mempool_submit_ms: 0.1, certified_round_ms: 0.1, total_ms: 0.2 };
  const f = await fixture(t, { timings });
  const extra = ['--trace', join(f.out, 'trace.jsonl')];
  const result = await f.start({ extra });
  assert.equal(result.code, 0, result.stderr);
  const rows = f.rows('trace');
  assert.deepEqual(rows.map(r => r.method), f.log);
  for (const [i, row] of rows.entries()) {
    assert(row.start_ms >= 0 && row.end_ms >= row.start_ms);
    assert.deepEqual(row, { seq: i + 1, method: f.log[i], start_ms: row.start_ms,
      end_ms: row.end_ms, ok: true, route_refused: false, ...(row.method.startsWith('mempool_') ? timings : {}) });
  }
  const [sample] = f.rows();
  assert.equal(sample.clocks_ms.L1, sample.wait_ms);
  assert.deepEqual(sample.substeps_ms, { admission: 0.1, certification: 0.1,
    route: Math.round((sample.wait_ms - 0.2) * 10) / 10 });
  const report = JSON.parse(result.stdout);
  assert.deepEqual(report.substeps.map(s => [s.step, s.samples, s.wait_ms.p50]),
    Object.entries(sample.substeps_ms).map(([name, time]) => [name, 1, time]));
  assert.equal((await f.start({ extra })).code, 1);
  assert.equal((await f.start({ extra: ['--trace', join(f.out, 'state.json.tmp')] })).code, 1);
  assert.deepEqual(f.rows('trace'), rows);
});

test('lost replies are traced and missing or inconsistent validator times are omitted', async t => {
  const f = await fixture(t, { drop: true });
  assert.equal((await f.start({ extra: ['--trace', join(f.out, 'trace.jsonl')] })).code, 1);
  const submit = f.rows('trace').find(r => r.method.startsWith('mempool_'));
  assert.equal(submit.ok, false);
  assert(submit.end_ms >= submit.start_ms);
  assert.equal(normalSteps(8, { mempool_submit_ms: 2 }), undefined);
  assert.equal(normalSteps(8, { mempool_submit_ms: 2, certified_round_ms: 7 }), undefined);
  assert.deepEqual(normalSteps(8, { mempool_submit_ms: 0, certified_round_ms: 7 }),
    { admission: 0, certification: 7, route: 1 });
});

test('trace numbers signing slots across retries and keeps only allowed reply fields', t => {
  const dir = mkdtempSync(join(tmpdir(), 'payments-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const file = join(dir, 'trace.jsonl');
  const calls = recorder(file);
  const sign = id => calls.start('owned_sign_v3', { validator_id: id, order_json: 'omit' });
  const first = sign('first');
  const second = sign('second');
  calls.finish(second, { ok: false, error: { code: 'proxy_fastpay_vote_route_unavailable', message: 'omit' } });
  const retry = sign('second');
  calls.finish(first, { ok: true, proxy_route: { convergence_wait_ms: 30, convergence_attempts: 2,
    converged_count: 5, endpoint: 'omit' }, result: { signature_hex: 'omit' } });
  calls.finish(retry, { ok: true, result: { convergence_wait_ms: 'omit' } });
  calls.finish(calls.start('owned_apply_v3', { return_on_durable_enqueue: true }), {
    ok: true, result: { proxy_verify_ms: 6, proxy_enqueue_ms: 7, certificate_digest: 'omit' } });
  calls.finish(calls.start('owned_apply_v3', {}), { ok: true,
    result: { apply_acknowledgements: [{ signature_hex: 'omit' }, {}] } });
  calls.close();
  const raw = readFileSync(file, 'utf8');
  assert.doesNotMatch(raw, /omit|first|second|validator_id|signature|endpoint|order_json/);
  const rows = raw.trim().split('\n').map(line => JSON.parse(line));
  assert.deepEqual(rows.map(r => [r.seq, r.slot]), [[2, 2], [1, 1], [3, 2], [4, undefined], [5, undefined]]);
  assert.equal(rows[0].route_refused, true);
  assert.deepEqual([rows[1].convergence_wait_ms, rows[1].convergence_attempts, rows[1].converged_count], [30, 2, 5]);
  assert.equal(rows[3].clock, 'CERT');
  assert.equal(rows[3].proxy_enqueue_ms, 7);
  assert.equal(rows[3].proxy_verify_ms, 6);
  assert.equal(rows[4].acks, 2);
});

test('signing starts with the first request and ends at the fifth matching signed reply', async () => {
  const members = new Map(Array.from({ length: 6 }, (_, i) => [i, null]));
  const replies = [];
  function call(method, { validator_id }, timing) {
    timing.start_ms = 10 + validator_id;
    return new Promise(resolve => {
      replies[validator_id] = (end, vote) => {
        Object.assign(timing, { end_ms: end, convergence_wait_ms: validator_id * 2 });
        resolve({ validator_id, signature_hex: 'signature', ...vote });
      };
    });
  }
  for (const invalid of [{ validator_id: 0 }, { signature_hex: '' }]) {
    const pending = collectVotes(call, 'owned_sign_v3', '{}', members, 5);
    replies[1](20, invalid);
    replies[5](30);
    replies[4](40);
    replies[0](50);
    replies[2](60);
    replies[3](80);
    const { votes, first, deciding } = await pending;
    assert.deepEqual(votes.map(v => v.validator_id), [5, 4, 0, 2, 3]);
    const substeps_ms = fastSteps(first, deciding, { start_ms: 85, end_ms: 110 });
    assert.deepEqual(substeps_ms, { collect_signatures: 70, agreement_check: 6, apply: 25 });
    const row = { step: 'fast-payment', accepted: true, wait_ms: 101, substeps_ms };
    const [report] = summary([row, { ...row, wait_ms: null }, { ...row, accepted: false },
      { ...row, substeps_ms: { collect_signatures: 65, apply: 20 } }], {});
    const [signing, apply] = report.substeps;
    assert.deepEqual(signing.wait_ms, { p50: 65, p90: 70, max: 70 });
    assert.equal(signing.samples, 2);
    assert.equal(signing.substeps[0].samples, 1);
    assert.equal(signing.substeps[0].wait_ms.max, 6);
    assert.equal(apply.wait_ms.max, 25);
  }
});

test('page route traces a late first signer without waiting for it to start apply', async t => {
  const dir = mkdtempSync(join(tmpdir(), 'payments-'));
  const trace = join(dir, 'trace.jsonl');
  const server = createServer((req, res) => {
    assert.equal(req.url, '/json/list');
    res.end(JSON.stringify([{ type: 'page', url: 'https://tasknode.postfiat.org/',
      webSocketDebuggerUrl: 'ws://127.0.0.1:' + server.address().port + '/devtools/page/test' }]));
  });
  const control = new WebSocketServer({ server });
  t.after(() => {
    control.close();
    server.close();
    rmSync(dir, { recursive: true, force: true });
  });
  let late;
  control.on('connection', socket => socket.on('message', data => {
    const { id, method, params } = JSON.parse(data);
    const answer = result => socket.send(JSON.stringify({ id, result: { result } }));
    if (method === 'Runtime.evaluate') return answer({ objectId: 'session' });
    assert.equal(method, 'Runtime.callFunctionOn');
    const frame = params.arguments[0]?.value;
    if (!frame) return answer({});
    const reply = (result, proxy_route) => answer({ value: {
      reply: { id: frame.id, ok: true, result, proxy_route },
      traffic: { upload_bytes: 30, download_bytes: 12, exchanges: 1 },
    } });
    if (frame.method === 'owned_sign_v3') {
      const { validator_id } = frame.params;
      const sign = () => reply({ validator_id, signature_hex: 'omit' }, { convergence_wait_ms: validator_id });
      if (validator_id === 1) late = sign;
      else sign();
    } else {
      assert.equal(frame.method, 'owned_apply_v3');
      reply({ apply_acknowledgements: Array(5).fill({}) });
      late();
    }
  }));
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const rpc = await connect({ port: server.address().port, trace });
  try {
    const members = new Map(Array.from({ length: 6 }, (_, i) => [i + 1, null]));
    const meter = paymentTraffic(rpc.call);
    const { first, deciding } = await collectVotes(meter.call, 'owned_sign_v3', '{}', members, 5);
    assert.equal(first.end_ms, undefined);
    const apply = {};
    await meter.call('owned_apply_v3', {}, apply);
    assert.deepEqual(await meter.totals(), { upload_bytes: 210, download_bytes: 84, exchanges: 7 });
    assert.equal(deciding.slot, 6);
    assert.equal(fastSteps(first, deciding, apply).agreement_check, 6);
  } finally {
    await rpc.close();
  }
  const lines = readFileSync(trace, 'utf8').trim().split('\n').map(l => JSON.parse(l));
  assert.deepEqual(lines.map(r => r.seq), [2, 3, 4, 5, 6, 7, 1]);
  assert.equal(lines[5].acks, 5);
  assert.equal(lines[6].slot, 1);
  assert.equal(lines[6].ok, true);
});

test('durable_certificate_clock verifies votes, durable receipt and later APPLY separately', async () => {
  const { certify } = await import('./wallet.mjs');
  const fixture = createRequire(import.meta.url)('../../wallet-proxy/fixtures/fastpay-transfer');
  const plan = { ...await fixture(), operation: 'transfer', weight: 120000 };
  const certificate_id = 'aa'.repeat(32);
  let saved, stored, fail = false;
  async function call(method, params, timing) {
    timing.start_ms = performance.now();
    if (method === 'owned_sign_v3') {
      timing.proxy_vote_ms = 3;
      timing.end_ms = performance.now();
      return plan.votes.find(v => v.validator_id === params.validator_id);
    }
    assert.equal(method, 'owned_apply_v3');
    assert.equal(saved, plan.certificate_digest);
    if (params.return_on_durable_enqueue) {
      stored = params.cert_json;
      timing.proxy_enqueue_ms = 4;
      timing.end_ms = performance.now();
      return { schema: 'postfiat-fastpay-durable-certificate-v1', durable: !fail, certificate_id,
        committee_epoch: 1, certificate_quorum: 5, certificate_digest: saved, lock_id: plan.id };
    }
    assert.equal(params.cert_json, stored);
    await new Promise(resolve => setTimeout(resolve, 15));
    timing.proxy_durable_quorum_ms = 12;
    timing.end_ms = performance.now();
    return { certificate_id, certificate_final: true, apply_acknowledgements: plan.acks.slice(0, 5) };
  }
  const send = () => certify(call, plan, digest => { saved = digest; }, true);
  const sample = await send();
  assert(sample.clocks_ms.CERT > 0 && sample.clocks_ms.APPLY > sample.clocks_ms.CERT);
  assert.equal(sample.substeps_ms.proxy_enqueue_ms, 4);
  assert.equal(sample.substeps_ms.proxy_durable_quorum_ms, 12);
  fail = true;
  await assert.rejects(send, /Missing durable/);
  plan.votes = plan.votes.map(v => ({ ...v, signature_hex: plan.acks[0].signature_hex }));
  await assert.rejects(send, /No vote quorum/);
});

test('separate nearest-rank clocks and tails exclude refused samples', () => {
  const rows = Array.from({ length: 200 }, (_, i) => ({ step: 'fast-payment', accepted: true,
    wait_ms: 901 + i, clocks_ms: { CERT: i + 1, APPLY: 901 + i } }));
  const [r] = summary([...rows, { ...rows[0], accepted: false }], {});
  assert.equal(r.clocks_ms.CERT.p99, 198);
  assert.equal(r.clocks_ms.APPLY.over_1s, 100);
  assert.equal(r.clocks_ms.APPLY.samples, 200);
  const [short] = summary(rows.slice(0, 50), {});
  assert.equal(short.clocks_ms.CERT.p95, 48);
  assert.equal(short.clocks_ms.CERT.p99, undefined);
});

test('FastPay counts actual UTF-8 messages, including a refused vote and its retry', async t => {
  const ws = new WebSocketServer({ host: '127.0.0.1', port: 0 });
  await once(ws, 'listening');
  t.after(() => ws.close());
  let upload = 0, download = 0, requests = 0;
  ws.on('connection', socket => socket.on('message', data => {
    const { id } = JSON.parse(data);
    const response = ++requests === 1
      ? { id, ok: false, error: { code: 'proxy_fastpay_vote_route_unavailable' } }
      : { id, ok: true, result: { validator_id: 'v', signature_hex: 'ok' }, extra: '€' };
    const text = JSON.stringify(response, null, 2);
    upload += data.length;
    download += Buffer.byteLength(text);
    socket.send(text);
  }));
  const rpc = await connect({ proxy: 'ws://127.0.0.1:' + ws.address().port });
  try {
    const meter = paymentTraffic(rpc.call);
    await collectVotes(meter.call, 'owned_sign_v3', '€', new Map([['v', null]]), 1);
    assert.deepEqual(await meter.totals(), { upload_bytes: upload, download_bytes: download, exchanges: 2 });
  } finally {
    await rpc.close();
  }
});

test('traffic percentiles exclude refusals and recovered payments', () => {
  const rows = Array.from({ length: 100 }, (_, i) => ({ step: 'fast-payment', accepted: true,
    client_proxy: { upload_bytes: i + 1, download_bytes: 200 - i, exchanges: 2 * (i + 1) } }));
  const [report] = summary([...rows, { ...rows[0], client_proxy: null }, { ...rows[99], accepted: false }], {});
  assert.deepEqual(report.client_proxy, { samples: 100, upload_bytes: { p50: 50, p95: 95 },
    download_bytes: { p50: 150, p95: 195 }, exchanges: { p50: 100, p95: 190 } });
});
