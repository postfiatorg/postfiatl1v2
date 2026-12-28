'use strict';
require('./isolated-test-home');

const assert = require('node:assert/strict');
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const { join } = require('node:path');
const { tmpdir } = require('node:os');
const { FastpayCertificateOutbox: Outbox, SCHEMA } = require('./fastpay-certificate-outbox');

const record = certificate_id => ({ method: 'owned_apply_v3', certificate_id,
  request: { method: 'owned_apply_v3', params: { cert_json: JSON.stringify({ certificate_id }) } } });
const entries = Array.from({ length: 5 }, (_, i) => ({ validatorId: 'v' + i,
  acknowledgement: { schema: 'postfiat-fastpay-apply-ack-v1', validator_id: 'v' + i } }));
const terminal = { certificate_id: 'cut', method: 'owned_apply_v3', certificate_final: true,
  certificate_quorum: 5, schema: 'postfiat-fastpay-certificate-finality-v1',
  apply_acknowledgements: entries.map(e => e.acknowledgement) };

async function main() {
  if (process.argv[2]) {
    const box = new Outbox(process.argv[2], { wal: true });
    box.enqueue(record('cut'));
    if (process.argv[3] === 'ack') box.markAppliedBatch('cut', entries);
    process.kill(process.pid, 'SIGKILL');
    return;
  }
  const dir = fs.mkdtempSync(join(tmpdir(), 'wal-'));
  const file = join(dir, 'outbox');
  const open = () => new Outbox(file, { wal: true });
  const restart = cut => {
    const child = spawnSync(process.execPath, [__filename, file, cut]);
    assert.equal(child.signal, 'SIGKILL');
    return open();
  };
  try {
    const json = new Outbox(file);
    json.enqueue(record('json'));
    json.close();
    const replayed = restart('enqueue');
    assert.equal(replayed.pending().length, 2);
    replayed.close();
    const box = restart('ack');
    assert.deepEqual(box.pendingRecord('cut').apply_acknowledgements, terminal.apply_acknowledgements);
    const failSync = operation => {
      const original = fs.fsyncSync;
      let first = true;
      fs.fsyncSync = fd => {
        if (first) { first = false; throw Error('simulated sync failure'); }
        original(fd);
      };
      try { assert.throws(operation, /simulated sync failure/); }
      finally { fs.fsyncSync = original; }
    };
    const length = fs.statSync(file).size;
    failSync(() => box.enqueue(record('failed')));
    failSync(() => box.markAppliedBatch('json', entries));
    failSync(() => box.markTerminal('cut', terminal));
    assert.equal(fs.statSync(file).size, length);
    assert.equal(box.pendingRecord('failed'), null);
    assert.deepEqual(box.pendingRecord('json').applied_validators, []);
    assert.equal(box.terminal(record('cut')), null);
    box.markTerminal('cut', terminal);
    box.complete('cut');
    const pending = box.compactInBackground();
    while (!box.tail) await new Promise(resolve => setImmediate(resolve));
    box.enqueue(record('concurrent'));
    box.markAppliedBatch('concurrent', entries);
    await pending;
    assert.deepEqual(fs.readdirSync(dir).sort(), ['outbox', 'outbox.lock']);
    box.close();
    fs.appendFileSync(file, 'torn final record');
    const restarted = open();
    assert.equal(restarted.pendingRecord('concurrent').applied_validators.length, 5);
    assert.deepEqual(restarted.terminal(record('cut')), terminal);
    assert.equal(restarted.pendingRecord('failed'), null);
    assert.equal(restarted.pendingRecord('json').applied_validators.length, 0);
    restarted.enqueue(record('rollback'));
    restarted.close();
    const restored = new Outbox(file);
    assert.equal(restored.pending().length, 3);
    assert.equal(JSON.parse(fs.readFileSync(file)).schema, SCHEMA);
    restored.close();
    open().close();
    fs.appendFileSync(file, 'corrupt complete record\n');
    assert.throws(open, /checksum/);
    console.log('PASS wal_crash_replay, concurrent_compaction, rollback, sync and corruption faults');
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
}
main().catch(e => { console.error(e); process.exit(1); });
