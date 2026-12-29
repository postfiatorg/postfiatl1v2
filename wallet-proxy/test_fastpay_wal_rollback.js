'use strict';
require('./isolated-test-home');

const assert = require('node:assert/strict');
const { createHash } = require('node:crypto');
const fs = require('node:fs');
const { execFileSync } = require('node:child_process');
const { join } = require('node:path');
const { test } = require('node:test');
const { FastpayCertificateOutbox, SCHEMA } = require('./fastpay-certificate-outbox');
const { prepareRollback } = require('./fastpay-wal-rollback');

test('offline rollback produces a main-readable checkpoint and keeps a private recovery copy', () => {
  const file = join(process.env.HOME, 'outbox');
  const box = new FastpayCertificateOutbox(file, { wal: true, expireMarginBlocks: 0 });
  const request = { method: 'owned_apply_v3', params: { cert_json: JSON.stringify({
    order: { recovery: { expires_at_height: 10, recovery_closes_at_height: 20 } },
  }) } };
  for (const id of ['active', 'lapsed']) box.enqueue({ certificate_id: id, method: request.method, request });
  box.markReveal('active', { status: 'revealed', revealed: true, checked_at_height: '12' });
  box.markReveal('lapsed', { status: 'unfiled', checked_at_height: '21', can_expire: true });
  assert.equal(box.sweepExpired(21), 1);
  assert.throws(() => prepareRollback(file), /held by another writer/);
  box.close();
  const before = fs.readFileSync(file, 'utf8');
  assert.match(before, /"op":"reveal"/);
  assert.match(before, /"op":"expire"/);
  execFileSync(process.execPath, [require.resolve('./fastpay-wal-rollback'), file]);

  // Main decodes the first line as a snapshot and rejects unknown tail
  // operations. Verify that shape and checksum independently of our reader.
  const [header, line, ...tail] = fs.readFileSync(file, 'utf8').trimEnd().split('\n');
  assert.equal(header, 'postfiat-fastpay-wal-v1');
  assert.deepEqual(tail, []);
  const body = line.slice(65);
  assert.equal(line.slice(0, 65), createHash('sha256').update('postfiat.fastpay.wal.v1\0').update(body).digest('hex') + ' ');
  const { schema, records, completed } = JSON.parse(body);
  assert.equal(schema, SCHEMA);
  assert.deepEqual(completed, []);
  assert.deepEqual(records.map(r => r.certificate_id), ['active']);
  assert.deepEqual(records[0].request, request);
  const copy = new FastpayCertificateOutbox(file + '.pre-rollback');
  assert.equal(copy.pending()[0].reveal.status, 'revealed');
  assert.deepEqual(copy.expired()[0].request, request);
  copy.close();
  assert.throws(() => prepareRollback(file), /EEXIST/);
});

test('compact deliveries survive rollback without relying on a companion directory', () => {
  const file = join(process.env.HOME, 'compact');
  const box = new FastpayCertificateOutbox(file, { wal: true });
  const request = { method: 'owned_apply_v3', params: { cert_json: JSON.stringify({
    order: { recovery: { expires_at_height: 10, recovery_closes_at_height: 20 } },
  }) } };
  const record = { method: request.method, certificate_id: 'complete', request };
  const ack = { schema: 'postfiat-fastpay-apply-ack-v1', validator_id: 'v1' };
  const result = { schema: 'postfiat-fastpay-certificate-finality-v1', method: record.method,
    certificate_id: record.certificate_id, certificate_final: true, certificate_quorum: 1,
    apply_acknowledgements: [ack] };
  box.enqueue(record);
  box.markApplied('complete', 'v1', ack);
  box.markTerminal('complete', result);
  box.complete('complete');
  box.close();
  const backup = prepareRollback(file);
  assert.deepEqual(fs.readdirSync(file + '.witnesses'), []);
  for (const checkpoint of [file, backup]) {
    const { completed } = JSON.parse(fs.readFileSync(checkpoint, 'utf8').split('\n')[1].slice(65));
    assert.equal(completed[0].witness, undefined);
    assert.deepEqual(completed[0].request, request);
    const reopened = new FastpayCertificateOutbox(checkpoint);
    assert.deepEqual(reopened.terminal(record), result);
    reopened.close();
  }
});

test('an archived witness remains verifiable in the independent rollback copy', () => {
  const file = join(process.env.HOME, 'archived');
  const box = new FastpayCertificateOutbox(file, { wal: true });
  const request = { method: 'owned_apply_v3', params: { cert_json: JSON.stringify({
    order: { recovery: { expires_at_height: 10, recovery_closes_at_height: 20 } },
  }) } };
  const ack = { schema: 'postfiat-fastpay-apply-ack-v1', validator_id: 'v1' };
  box.enqueue({ method: request.method, certificate_id: 'archived', request });
  box.markApplied('archived', 'v1', ack);
  box.markTerminal('archived', { schema: 'postfiat-fastpay-certificate-finality-v1', method: request.method,
    certificate_id: 'archived', certificate_final: true, certificate_quorum: 1, apply_acknowledgements: [ack] });
  box.finishRecovery('archived', { status: 'confirmed', tip_height: '15' });
  box.close();
  const backup = prepareRollback(file);
  fs.rmSync(file + '.witnesses', { recursive: true });
  const copy = new FastpayCertificateOutbox(backup);
  assert.deepEqual(copy.archived()[0].request, request);
  copy.close();
});

function deliver(box, id) {
  const method = 'owned_apply_v3';
  const ack = { schema: 'postfiat-fastpay-apply-ack-v1', validator_id: 'v1' };
  const recovery = { lock_id: id, expires_at_height: 10, recovery_closes_at_height: 20 };
  const request = { method, params: { cert_json: JSON.stringify({ order: { recovery } }) } };
  const record = { certificate_id: id, method, request };
  const result = { schema: 'postfiat-fastpay-certificate-finality-v1', method,
    certificate_id: id, certificate_final: true, certificate_quorum: 1, apply_acknowledgements: [ack] };
  box.enqueue(record);
  box.markApplied(id, 'v1', ack);
  box.markTerminal(id, result);
  const witness = box.pendingRecord(id).witness;
  if (id !== 'pending') box.complete(id);
  if (id === 'decided') box.finishRecovery(id, { status: 'confirmed', tip_height: '15' });
  return { record, result, ack, path: join(box.filePath + '.witnesses', witness) };
}

for (const wal of [false, true]) {
  test(`missing and corrupted witnesses are quarantined without losing healthy deliveries (${wal ? 'WAL tail' : 'JSON'})`, t => {
    const file = join(process.env.HOME, 'damaged-' + wal);
    const alarms = [];
    t.mock.method(console, 'error', line => alarms.push(JSON.parse(line)));
    let box = new FastpayCertificateOutbox(file, { wal });
    t.after(() => box.close());
    const missing = deliver(box, 'missing');
    const damaged = deliver(box, 'decided');
    const pending = deliver(box, 'pending');
    const healthy = deliver(box, 'healthy');
    box.close();
    fs.unlinkSync(missing.path);
    fs.appendFileSync(damaged.path, 'corrupt');
    fs.writeFileSync(pending.path, 'truncated');
    for (let i = 0; i < 2; i++) {
      box = new FastpayCertificateOutbox(file, { wal });
      assert.deepEqual([...box.quarantinedRecords.keys()].sort(), ['decided', 'missing', 'pending']);
      assert.deepEqual(box.pending(), []);
      assert.deepEqual(box.archived(), []);
      assert.deepEqual(box.deliveredWindows().map(r => r.id), ['healthy']);
      assert.equal(box.terminal(missing.record), null);
      assert.deepEqual(box.terminal(healthy.record), healthy.result);
      assert.throws(() => box.enqueue({ ...missing.record, request: healthy.record.request }), /conflicts/);
      assert.throws(() => box.enqueue({ ...missing.record, operation_digest: 'wrong' }), /conflicts/);
      assert(box.quarantinedRecords.has('missing'));
      box.persist();
      box.close();
    }
    assert.equal(alarms.length, 3);
    assert(alarms.every(a => a.event === 'fastpay_witness_quarantined' && a.witness.length === 64));
    assert.equal(alarms.find(a => a.certificate_id === 'missing').code, 'ENOENT');
    assert.equal(alarms.find(a => a.certificate_id === 'decided').code, 'invalid_witness');
    assert(fs.existsSync(damaged.path), 'keep damaged evidence through collection');
    assert.throws(() => prepareRollback(file), /quarantined witnesses/);

    box = new FastpayCertificateOutbox(file, { wal });
    for (const { record } of [missing, pending]) {
      assert.deepEqual(box.enqueue(record).request, record.request);
      assert(!box.quarantinedRecords.has(record.certificate_id));
    }
    box.markApplied('pending', 'v1', pending.ack);
    box.markTerminal('pending', pending.result);
    box.close();
    box = new FastpayCertificateOutbox(file, { wal });
    assert.deepEqual([...box.quarantinedRecords.keys()], ['decided']);
    assert.deepEqual(box.pendingRecord('missing').request, missing.record.request);
    assert.deepEqual(box.terminal(pending.record), pending.result);
  });

  test(`restoring the witness directory recovers pending, completed and archived payments (${wal ? 'WAL tail' : 'JSON'})`, t => {
    const file = join(process.env.HOME, 'restored-' + wal);
    const dir = file + '.witnesses';
    let box = new FastpayCertificateOutbox(file, { wal });
    t.after(() => box.close());
    const pending = deliver(box, 'pending');
    const completed = deliver(box, 'completed');
    deliver(box, 'decided');
    deliver(box, 'revealed');
    box.markReveal('revealed', { status: 'revealed', revealed: true, tip_height: '14' });
    const before = box.deliveredWindows();
    box.close();
    fs.renameSync(dir, dir + '.offline');
    box = new FastpayCertificateOutbox(file, { wal });
    assert.equal(box.quarantinedRecords.size, 4);
    assert.equal(box.terminal(completed.record), null);
    box.close();

    fs.renameSync(dir + '.offline', dir);
    box = new FastpayCertificateOutbox(file, { wal, requireWitnesses: true });
    assert.equal(box.quarantinedRecords.size, 0);
    assert.deepEqual(box.terminal(pending.record), pending.result);
    assert.deepEqual(box.terminal(completed.record), completed.result);
    assert.deepEqual(box.deliveredWindows(), before);
    assert.deepEqual(box.archived().map(r => r.status), ['confirmed']);
    assert.equal(box.forLock('decided').status, 'confirmed');
    assert.equal(box.pendingRecord('revealed').reveal.revealed, true);
    assert.equal(box.pendingRecord('revealed').terminal_result, null);
    box.finishRecovery('completed', { status: 'confirmed', tip_height: '16' });
    box.close();
    box = new FastpayCertificateOutbox(file, { wal });
    assert.equal(box.forLock('completed').status, 'confirmed');
    assert.equal(box.quarantinedRecords.size, 0);
  });
}
