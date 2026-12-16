import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtempSync, readFileSync, rmSync, writeFileSync, existsSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { randomBytes } from 'node:crypto';
import test from 'node:test';
import { appointmentId, transferId } from './ids.mjs';
import { results, summary } from './results.mjs';
import { measure } from './measure.mjs';
import { fast, deposit } from './wallet.mjs';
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
    } else if (method === 'receipts') {
      result = [receipts.get(params.tx_id)].filter(Boolean);
    } else assert.fail('Unexpected RPC: ' + method);
    socket.send(JSON.stringify({ id, ok: true, result }));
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
  const a = { balance: 50000, epoch: 1, sequence: 0 };
  const owned = { total: 20000, objects: [{ id: 'cc'.repeat(48), version: 1, value: 20000 }] };
  const wrap = await deposit(ctx, a, { total: 0 });
  assert.equal(wrap.id.length, 96);
  for (const unwrap of [false, true]) {
    const plan = await fast(ctx, unwrap, a, owned, { total: 0 });
    assert.equal(plan.signed.order.recovery.lock_id, plan.id);
    assert.equal(plan.signed.order.fee, 0);
    assert.equal(plan.amount, unwrap ? 20000 : 2000);
  }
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
});
