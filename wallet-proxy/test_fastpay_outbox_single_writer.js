'use strict';
require('./isolated-test-home');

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

function checkFreshLocks(dir) {
  const file = join(dir, 'fresh.json');
  const open = () => new Outbox(file);
  for (const partial of ['', '{"schema":']) {
    fs.writeFileSync(file + '.lock', partial);
    assert.throws(open, HELD, 'another writer may still be filling in its lock');
    assert.equal(fs.readFileSync(file + '.lock', 'utf8'), partial);
  }

  writeLock(file, { pid: process.ppid, host: hostname() });
  const kill = process.kill;
  try {
    process.kill = (pid, signal) => {
      assert.equal(pid, process.ppid);
      assert.equal(signal, 0);
      throw Object.assign(new Error('permission denied'), { code: 'EPERM' });
    };
    assert.throws(open, HELD, 'a process we cannot signal may still be alive');
  } finally { process.kill = kill; }
}

async function checkLostCheckpoint(dir) {
  const file = join(dir, 'checkpoint.wal');
  const open = () => new Outbox(file, { wal: true });
  const first = open();
  const checkpoint = first.writeCheckpoint();
  fs.rmSync(file + '.lock');
  const next = open();
  try {
    next.enqueue(record('next'));
    const wal = fs.readFileSync(file);
    await assert.rejects(checkpoint, /lost its writer lock/);
    assert.deepEqual(fs.readFileSync(file), wal, 'a stale checkpoint must not replace the new WAL');
  } finally {
    first.close();
    next.close();
  }
}

function checkStaleTakeover(dir, thirdStarter) {
  const file = join(dir, thirdStarter ? 'three.json' : 'two.json');
  const lock = file + '.lock';
  const open = () => new Outbox(file);
  writeLock(file, { pid: process.pid, host: FOREIGN_HOST }, LOCK_STALE_MS + 1_000);

  const rename = fs.renameSync;
  let second, third;
  try {
    // The second starter wins after the stale read but before the rename.
    // The third can then claim the path before the first restores the lock.
    fs.renameSync = (from, to) => {
      fs.renameSync = rename;
      assert.equal(from, lock);
      fs.rmSync(lock);
      second = open();
      rename(from, to);
      if (thirdStarter) third = open();
    };
    assert.throws(open, thirdStarter ? HELD : /lock changed/);
    if (thirdStarter) {
      assert.throws(() => second.enqueue(record('displaced')), /lost its writer lock/);
      third.enqueue(record('third'));
    } else {
      second.enqueue(record('second'));
    }
  } finally {
    fs.renameSync = rename;
    second?.close();
    third?.close();
  }
}

function checkLostDuringOpen(dir, wal) {
  const file = join(dir, wal ? 'startup.wal' : 'startup.json');
  const open = () => new Outbox(file, { wal });
  if (wal) {
    open().close();
    fs.appendFileSync(file, 'partial record');
  }
  const original = wal && fs.readFileSync(file);
  const sync = fs.fsyncSync;
  try {
    fs.fsyncSync = fd => {
      fs.fsyncSync = sync;
      sync(fd);
      fs.rmSync(file + '.lock');
      writeLock(file, { pid: process.pid, host: FOREIGN_HOST });
    };
    assert.throws(open, /lost its writer lock/);
    assert.throws(open, HELD, 'failed startup must leave the replacement lock in place');
    if (wal) assert.deepEqual(fs.readFileSync(file), original, 'only the owner can trim a partial WAL');
  } finally { fs.fsyncSync = sync; }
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
    checkFreshLocks(dir);
    await checkLostCheckpoint(dir);
    checkStaleTakeover(dir, false);
    checkStaleTakeover(dir, true);
    checkLostDuringOpen(dir, false);
    checkLostDuringOpen(dir, true);
    await checkForm(dir, false);
    await checkForm(dir, true);
    console.log('PASS single_writer_lock for json and wal outboxes, live refusal, stale takeover, lost lock');
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
}
main().catch(e => { console.error(e); process.exit(1); });
