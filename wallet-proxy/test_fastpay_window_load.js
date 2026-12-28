'use strict';
require('./isolated-test-home');

const assert = require('node:assert/strict');
const { once } = require('node:events');
const fs = require('node:fs');
const { join } = require('node:path');
const { test } = require('node:test');
const { setImmediate: nextTurn } = require('node:timers/promises');
const fleetTest = require('./fixtures/fastpay-fleet');

test('500 signed six-validator payments in one window fit the 16 MiB outbox', async t => {
  const { Worker } = require('node:worker_threads');
  const { ml_dsa87 } = await import('@noble/post-quantum/ml-dsa.js');
  const keys = Array.from({ length: 6 }, () => ml_dsa87.keygen());
  const f = await fleetTest(t, { committeeKeys: keys, size: 6, cacheMs: 1000 });
  f.converged = true;
  t.mock.method(console, 'log', () => {});
  const workers = Array.from({ length: 4 }, () => new Worker(require.resolve('./fixtures/fastpay-load-worker'), {
    workerData: { keys, cert: f.cert, acks: f.acks },
  }));
  t.after(() => Promise.all(workers.map(w => w.terminate())));
  const ids = new Set();
  let first;
  for (let i = 0; i < 500; i += workers.length) {
    const batch = await Promise.all(workers.map(async (worker, j) => {
      worker.postMessage(i + j + 1);
      return (await once(worker, 'message'))[0];
    }));
    for (const { cert, acks } of batch) {
      first ??= cert;
      f.currentAcks = acks;
      const response = await f.send(cert);
      assert.equal(response.result?.certificate_final, true);
      ids.add(response.result.certificate_id);
      await nextTurn();
    }
  }
  assert.equal(ids.size, 500);
  assert.equal(f.applies, 3000);
  await f.box.compactInBackground();
  assert(f.box.liveBytes <= 16 * 1024 * 1024);
  const bytes = fs.statSync(f.file).size;
  assert(bytes <= 16 * 1024 * 1024);
  const witnessDir = f.file + '.witnesses';
  const witnesses = fs.readdirSync(witnessDir);
  assert.equal(witnesses.length, 500);
  const stored = witnesses.reduce((n, name) => n + fs.statSync(join(witnessDir, name)).size, 0);
  t.diagnostic(`500 payments: ${bytes} checkpoint bytes, ${stored} compressed witness bytes`);
  f.open();
  assert.equal(f.box.deliveredWindows().length, 500);
  assert.equal(f.box.pending().length, 0);
  assert.equal((await f.send(first)).result.apply_acknowledgements.length, 5);
  assert.equal(f.applies, 3000);
});
