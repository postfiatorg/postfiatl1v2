'use strict';

const assert = require('node:assert/strict');
const { spawn } = require('node:child_process');
const { once } = require('node:events');
const fs = require('node:fs');
const { hostname, tmpdir } = require('node:os');
const { join } = require('node:path');
const { FastpayCertificateOutbox: Outbox, LOCK_STALE_MS } = require('./fastpay-certificate-outbox');

const HELD = /held by another writer/;
const FOREIGN_HOST = 'another-proxy-host';

const record = certificate_id => ({ method: 'owned_apply_v3', certificate_id,
  request: { method: 'owned_apply_v3', params: { cert_json: JSON.stringify({ certificate_id }) } } });

function writeLock(file, owner, ageMs = 0) {
  fs.writeFileSync(file + '.lock', JSON.stringify({
    schema: 'postfiat-fastpay-certificate-outbox-lock-v1', ...owner,
  }) + '\n');
  const at = new Date(Date.now() - ageMs);
  fs.utimesSync(file + '.lock', at, at);
}

async function holdInChild(file, wal) {
  const child = spawn(process.execPath, [__filename, file, String(wal)], { stdio: ['ignore', 'pipe', 'inherit'] });
  await once(child.stdout, 'data');
  return child;
}

async function checkForm(dir, wal) {
  const file = join(dir, wal ? 'outbox.wal' : 'outbox.json');
  const open = () => new Outbox(file, { wal });

  const first = open();
  assert.throws(open, HELD, 'a second outbox in one process must refuse the file');
  first.enqueue(record('first'));
  first.close();
  assert.throws(() => first.enqueue(record('after-close')), /closed/);
  const second = open();
  assert.deepEqual(second.pending().map(r => r.certificate_id), ['first'],
    'a record enqueued before a restart must remain');
  second.close();

  const child = await holdInChild(file, wal);
  assert.throws(open, HELD, 'a live writer in another process must keep the file');
  child.kill('SIGKILL');
  await once(child, 'exit');
  const afterCrash = open();
  assert.deepEqual(afterCrash.pending().map(r => r.certificate_id).sort(), ['child', 'first'],
    'the lock of a writer that died is taken over at once on its host');
  afterCrash.close();

  writeLock(file, { pid: process.pid, host: FOREIGN_HOST });
  assert.throws(open, HELD, 'a fresh lock from another host must keep the file');
  writeLock(file, { pid: process.pid, host: FOREIGN_HOST }, LOCK_STALE_MS + 1_000);
  open().close();

  writeLock(file, { pid: process.pid, host: hostname() });
  open().close();

  const lost = open();
  fs.rmSync(file + '.lock');
  const taker = open();
  assert.throws(() => lost.enqueue(record('lost')), /lost its writer lock/);
  assert.throws(() => lost.enqueue(record('lost')), /requires restart/);
  taker.enqueue(record('taker'));
  lost.close();
  assert.ok(fs.existsSync(file + '.lock'), 'closing a lost lock must not remove the new holder');
  assert.throws(open, HELD, 'the new holder keeps the file after the lost writer closes');
  taker.close();
  assert.ok(!fs.existsSync(file + '.lock'));
  assert.deepEqual(open().pending().map(r => r.certificate_id).sort(), ['child', 'first', 'taker']);
}

async function main() {
  if (process.argv[2]) {
    new Outbox(process.argv[2], { wal: process.argv[3] === 'true' }).enqueue(record('child'));
    process.stdout.write('ready\n');
    setInterval(() => {}, 1_000);
    return;
  }
  const dir = fs.mkdtempSync(join(tmpdir(), 'outbox-writer-'));
  try {
    await checkForm(dir, false);
    await checkForm(dir, true);
    console.log('PASS single_writer_lock for json and wal outboxes, live refusal, stale takeover, lost lock');
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
}
main().catch(e => { console.error(e); process.exit(1); });
