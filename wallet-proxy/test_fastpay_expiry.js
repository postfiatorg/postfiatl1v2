'use strict';
require('./isolated-test-home');

const assert = require('node:assert/strict');
const fs = require('node:fs');
const { tmpdir } = require('node:os');
const { join } = require('node:path');
const { test } = require('node:test');
const { FastpayCertificateOutbox: Outbox, MAX_PENDING_CERTIFICATES, SCHEMA } = require('./fastpay-certificate-outbox');

function record(certificate_id, close) {
  const method = 'owned_apply_v3';
  const recovery = { expires_at_height: 10, recovery_closes_at_height: close };
  const reveal = { status: 'failed', checked_at_height: '91', can_expire: true };
  return { certificate_id, method, reveal, status: 'failed', request: { method, params: {
    cert_json: JSON.stringify({ order: { recovery } }),
  } } };
}

for (const wal of [false, true]) {
  test(`guarded expiry and durable capacity recovery (${wal ? 'WAL' : 'JSON'})`, async t => {
    const dir = fs.mkdtempSync(join(tmpdir(), 'fastpay-expiry-'));
    const file = join(dir, 'box');
    const alerts = [];
    t.mock.method(console, 'error', line => alerts.push(JSON.parse(line)));
    // Load a full snapshot. Normal JSON admissions reserve additional space for receipts.
    const records = Array.from({ length: MAX_PENDING_CERTIFICATES }, (_, i) => record('old-' + i, 100));
    records.splice(0, 4, record('inside', 102), record('boundary', 101),
      record('unknown'), record('unsafe', '18446744073709551615'));
    fs.writeFileSync(file, JSON.stringify({ schema: SCHEMA, records, completed: [] }));
    let box = new Outbox(file, { wal, expireMarginBlocks: 16 });
    t.after(() => {
      box.close();
      fs.rmSync(dir, { recursive: true, force: true });
    });
    const fresh = record('new', 200);
    box.markReveal('old-4', { checked_at_height: '91', can_expire: true, status: 'failed', tip_height: '91' });
    box.markReveal('inside', { status: 'submitted', tip_height: '92', tx_id: 'receipt' });
    assert.throws(() => box.enqueue(fresh), /outbox is full/);
    for (const tip of [null, undefined, NaN, Infinity, -1, 120.5, '117bad', Number.MAX_SAFE_INTEGER + 1,
      99, 100, 101, 115, 116]) {
      assert.equal(box.sweepExpired(tip), 0);
      assert.equal(box.records.size, MAX_PENDING_CERTIFICATES);
    }
    assert.deepEqual(box.expired(), []);
    const sync = fs.fsyncSync;
    fs.fsyncSync = () => { fs.fsyncSync = sync; throw Error('sync failed'); };
    try { assert.throws(() => box.sweepExpired(117), /sync failed/); }
    finally { fs.fsyncSync = sync; }
    assert.equal(box.records.size, MAX_PENDING_CERTIFICATES);
    assert.deepEqual(box.expired(), []);
    assert.deepEqual(alerts, []);

    const count = MAX_PENDING_CERTIFICATES - 4;
    assert.equal(box.sweepExpired(117n), count);
    assert.equal(box.sweepExpired(117), 0);
    assert.equal(alerts.length, count);
    assert(alerts.every(a => a.event === 'fastpay_certificate_expired' && a.tip_height === '117'
      && a.recovery_closes_at_height === '100' && a.margin_blocks === 16));
    assert.deepEqual(box.pending().map(r => r.certificate_id), ['inside', 'boundary', 'unknown', 'unsafe']);
    const expired = box.expired();
    assert.equal(expired[0].reveal_status, 'failed');
    assert.deepEqual(expired[0].request, records[4].request);
    assert.deepEqual(expired.map(r => r.certificate_id), alerts.map(a => a.certificate_id));
    assert.equal(box.pendingRecord('old-4'), null);
    box.enqueue(fresh);
    box.close();

    // Replay the actual WAL tail before checkpointing, with a different configured margin.
    box = new Outbox(file, { wal, expireMarginBlocks: 30 });
    assert.deepEqual(box.expired(), expired);
    assert.equal(alerts.length, count, 'replay must not re-alert');
    assert.equal(box.sweepExpired(131), 0);
    assert.equal(box.pending().length, 5);
    assert(box.pendingRecord('boundary'));
    assert(box.pendingRecord('new'));
    assert.equal(box.pendingRecord('inside').reveal.tx_id, 'receipt');
    assert.throws(() => box.enqueue(record('old-4', 100)), /expired/);
    for (let i = 0; i < 10; i++) box.enqueue(record('later-' + i, 20));
    assert.equal(box.sweepExpired(131), 10);
    assert.equal(box.expired().length, 1024);
    assert.equal(box.expired().at(-1).certificate_id, 'later-9');
    const expected = box.expired();
    await box.compactInBackground();
    box.close();
    box = new Outbox(file, { wal: !wal });
    assert.deepEqual(box.expired(), expected);
    assert.equal(box.pending().length, 5);
    assert.equal(box.sweepExpired(117), 0);
    if (box.wal) {
      const records = [...box.pending(), ...box.expired()];
      assert.equal(box.liveBytes, records.reduce((n, r) => n + Buffer.byteLength(JSON.stringify(r)) + 1, 0));
    }
  });
}
