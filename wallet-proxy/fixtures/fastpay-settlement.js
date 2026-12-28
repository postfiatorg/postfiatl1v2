'use strict';

// Launched by the Rust fastpay_proxy_settlement test. Only its fresh local
// validator directories and loopback endpoints participate.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const { join, resolve } = require('node:path');
const { spawn } = require('node:child_process');
const { once } = require('node:events');
const { setTimeout: sleep } = require('node:timers/promises');

const [, , root, base, role, mode] = process.argv;
const seats = Array.from({ length: 6 }, (_, i) => 'validator-' + i);
const read = file => JSON.parse(fs.readFileSync(file, 'utf8').split('\npftmac1:')[0]);
const heights = () => seats.map(seat => read(join(root, seat, 'chain_tip.json')).height);
const height = () => Math.max(...heights());
const box = name => join(root, name + '.json');
const deadline = Date.now() + 600_000;
async function until(check, label) {
  while (!check()) {
    assert(Date.now() < deadline, 'timeout at height ' + height() + ' waiting for ' + label);
    await sleep(50);
  }
}

async function proxy() {
  const server = require('../server');
  if (!mode) {
    const all = read(box('certificates'));
    const orders = { offline: [all[0]], restart: [all[1]], first: [all[2]], second: [all[2]], burst: all.slice(3) };
    // At expiry - 1 the proxy takes custody but cannot directly apply.
    assert.equal(height(), 1);
    await Promise.all(orders[role].map(async cert => {
      const reply = await server.broadcastFastpayMutation({
        version: 'postfiat-local-rpc-v1', method: 'owned_apply_v3', id: role,
        params: { cert_json: JSON.stringify(cert) },
      });
      assert.equal(reply.error?.status, 'pending', JSON.stringify(reply.error));
    }));
    assert.equal(read(box(role)).records.length, orders[role].length);
    console.log(role, 'durable', orders[role].length, 'at height', height());
  }
  // No browser or HTTP listener keeps this process alive.
  server.startFastpayCertificateRecovery().ref();
}

async function run() {
  const defaultBin = [
    resolve(__dirname, '../../target/release/postfiat-node'),
    resolve(__dirname, '../../target/debug/postfiat-node'),
  ].find(p => fs.existsSync(p)) || resolve(__dirname, '../../target/debug/postfiat-node');
  const binary = resolve(process.env.POSTFIAT_NODE_BIN || defaultBin);
  fs.accessSync(binary, fs.constants.X_OK);
  const children = new Set();
  const fleet = seats.map((id, i) => id + '=127.0.0.1:' + (Number(base) + i)).join(',');
  function start(bin, args, env = {}) {
    const child = spawn(bin, args, { cwd: root, stdio: 'inherit',
      env: { PATH: process.env.PATH, HOME: root, ...env } });
    children.add(child);
    return child;
  }
  const launch = (name, resume = false) => start(process.execPath,
    [__filename, root, base, name, ...(resume ? ['resume'] : [])], {
      RPC_FLEET: fleet, FASTPAY_CERTIFY_ENABLED: 'true', FASTPAY_CERTIFICATE_OUTBOX_PATH: box(name),
    });
  async function stop(child) {
    children.delete(child);
    if (child.exitCode !== null || child.signalCode !== null) return;
    const exit = once(child, 'exit');
    child.kill('SIGKILL');
    await exit;
  }
  // Measure from durable handoff. Sample validator 0's tip on each driver
  // poll and pair those observations with the heights in its final ledger.
  let admittedAt;
  const observedMs = new Map();
  function healthy() {
    for (const child of children) {
      assert(child.exitCode === null && child.signalCode === null, 'child exited: ' + child.spawnargs[1]);
    }
    if (admittedAt !== undefined) {
      const tip = read(join(root, seats[0], 'chain_tip.json')).height;
      if (!observedMs.has(tip)) observedMs.set(tip, Math.round(performance.now() - admittedAt));
    }
    return true;
  }
  try {
    for (const [i, seat] of seats.entries()) {
      const dir = join(root, seat);
      start(binary, ['rpc-serve', '--unsafe-devnet-json-storage', '--data-dir', dir,
        '--bind-host', '127.0.0.1', '--port', String(Number(base) + i), '--keep-alive',
        '--spool-dir', join(dir, 'spool'), '--ready-file', join(dir, 'ready.json'),
        '--allow-owned-lane', '--allow-mempool-submit', '--allow-mempool-submit-finality',
        '--max-mempool-submit-per-peer', '1000', '--max-mempool-submit-total', '1000',
        '--finality-topology', join(root, 'topology.json'), '--finality-key-file', join(dir, 'validator_keys.json'),
        '--finality-artifact-root', join(dir, 'finality')],
      { POSTFIAT_VALIDATOR_LOOP_RPC_FINALITY_WAIT_MS: '7500' });
    }
    await until(() => healthy() && seats.every(s => fs.existsSync(join(root, s, 'ready.json'))), 'RPC');
    const names = ['offline', 'restart', 'first', 'second', 'burst'];
    const proxies = names.map(name => launch(name));
    await until(() => healthy() && names.every(name => fs.existsSync(box(name))
      && read(box(name)).records.length === (name === 'burst' ? 40 : 1)), 'durable outboxes');
    admittedAt = performance.now();
    fs.writeFileSync(join(root, 'admitted'), '');
    const revealed = name => read(box(name)).records.some(r => r.status === 'revealed');
    await until(() => healthy() && revealed('restart'), 'restart reveal');
    await stop(proxies[1]);
    assert.equal(proxies[1].signalCode, 'SIGKILL');
    const stopped = height();
    console.log('proxy killed after reveal at height', stopped);
    await until(() => healthy() && Math.min(...heights()) >= stopped + 2, 'two blocks offline');
    console.log('restarting from disk at height', height());
    launch('restart', true);
    await until(() => healthy() && revealed('first') && revealed('second'), 'both proxies to record the shared reveal');
    console.log('both proxies recorded one shared reveal');
    const certificates = read(box('certificates'));
    const close = certificates[0].order.recovery.recovery_closes_at_height;
    await until(() => healthy() && Math.min(...heights()) >= close - 1, 'last reveal block');
    const reveals = read(join(root, seats[0], 'ledger.json')).fastpay_recovery_reveals;
    assert.equal(reveals.length, certificates.length, 'missed recovery window');
    const lastRevealHeight = Math.max(...reveals.map(r => r.revealed_at_height));
    const blocksLeft = (close - 1) - lastRevealHeight;
    console.log('All', reveals.length, 'certificates revealed by height',
      lastRevealHeight, 'before close at', close, `(${blocksLeft} blocks left)`);
    await until(() => healthy() && names.every(name => {
      if (!fs.existsSync(box(name))) return false;
      const { archived } = read(box(name));
      assert(archived.every(r => r.status === 'confirmed'), name + ' archived without settlement');
      return archived.length === (name === 'burst' ? 40 : 1);
    }), 'all confirmations');
    assert.equal(read(box('first')).archived[0].certificate_id, read(box('second')).archived[0].certificate_id);
    console.log('All five proxy outboxes confirmed at height', height(), 'after', Math.round(performance.now() - admittedAt), 'ms');
    const ledger = () => read(join(root, seats[0], 'ledger.json'));
    await until(() => healthy() && ledger().fastpay_version_fences?.length === certificates.length, 'validator 0 settlements');
    const fences = ledger().fastpay_version_fences;
    for (const [label, records, field] of [['reveals', reveals, 'revealed_at_height'], ['confirmations', fences, 'decided_at_height']]) {
      const counts = new Map();
      for (const record of records) counts.set(record[field], (counts.get(record[field]) || 0) + 1);
      for (const block of [...counts.keys()].sort((a, b) => a - b)) {
        console.log(label, counts.get(block), 'block', block, 'observed_ms', observedMs.get(block));
      }
    }
  } finally {
    await Promise.all([...children].map(stop));
  }
}

(role ? proxy() : run()).catch(error => { console.error(error); process.exit(1); });
