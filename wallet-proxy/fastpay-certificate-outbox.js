'use strict';

const crypto = require('crypto');
const fs = require('fs');
const os = require('os');
const path = require('path');
const { FastpayWitnesses } = require('./fastpay-witnesses');
const { parseJsonWithBigInts } = require('./json-exact');

const LEGACY_SCHEMA = 'postfiat-fastpay-certificate-outbox-v1';
const SCHEMA = 'postfiat-fastpay-certificate-outbox-v2';
const RECORD_SCHEMA = 'postfiat-fastpay-certificate-outbox-record-v2';
const COMPLETED_SCHEMA = 'postfiat-fastpay-certificate-completed-v1';
const ARCHIVED_STATUSES = new Set(['expired', 'confirmed', 'cancelled', 'retired']);
const MAX_PENDING_CERTIFICATES = 1024;
const MAX_COMPLETED_CERTIFICATES = 1024;
const MAX_ARCHIVED_CERTIFICATES = 1024;
const COMPLETED_RETENTION_MS = 7 * 24 * 60 * 60 * 1000;
const MAX_OUTBOX_BYTES = 16 * 1024 * 1024;

const WAL_HEADER = 'postfiat-fastpay-wal-v1\n';
const MAX_WAL_BYTES = 4 * MAX_OUTBOX_BYTES;

const LOCK_SUFFIX = '.lock';
const LOCK_SCHEMA = 'postfiat-fastpay-certificate-outbox-lock-v1';
const LOCK_HEARTBEAT_MS = 10_000;
const LOCK_STALE_MS = 60_000;
// Contents of the locks held by an open outbox in this process.
const heldLocks = new Set();

function processAlive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return error.code === 'EPERM';
  }
}

// A holder is dead when its heartbeat stopped for LOCK_STALE_MS, or at once
// when it ran on this host and its process id no longer exists (or is our
// own id, which a restarted container reuses). A holder on another host is
// judged by its heartbeat alone. Returns the stale lock's content, or null.
function staleLockContent(lockPath) {
  let stat;
  let content;
  try {
    stat = fs.statSync(lockPath);
    content = fs.readFileSync(lockPath, 'utf8');
  } catch (error) {
    if (error.code === 'ENOENT') return null;
    throw error;
  }
  if (heldLocks.has(content)) return null;
  if (Date.now() - stat.mtimeMs > LOCK_STALE_MS) return content;
  let owner = null;
  try { owner = JSON.parse(content); } catch { /* a lock still being written is live */ }
  if (owner?.schema === LOCK_SCHEMA && owner.host === os.hostname()
      && Number.isSafeInteger(owner.pid)
      && (owner.pid === process.pid || !processAlive(owner.pid))) {
    return content;
  }
  return null;
}

// Locks are told apart by their content, which carries a random token:
// a file system may give a new lock the inode number of a removed one.
function lockContent(lockPath) {
  try {
    return fs.readFileSync(lockPath, 'utf8');
  } catch {
    return null;
  }
}

function writerBusy(filePath) {
  return new Error(`FastPay certificate outbox ${filePath} is held by another writer `
    + `(${filePath}${LOCK_SUFFIX}); a lock whose holder stopped is taken over after ${LOCK_STALE_MS} ms`);
}

// Move a stale lock aside, then check that the file moved is the one judged
// stale; a lock created in between by another starter is put back.
function removeStaleLock(filePath, staleContent) {
  const lockPath = filePath + LOCK_SUFFIX;
  const aside = `${lockPath}.stale-${crypto.randomUUID()}`;
  try {
    fs.renameSync(lockPath, aside);
  } catch (error) {
    if (error.code === 'ENOENT') return;
    throw error;
  }
  try {
    if (fs.readFileSync(aside, 'utf8') !== staleContent) {
      try {
        fs.linkSync(aside, lockPath);
      } catch (error) {
        if (error.code === 'EEXIST') throw writerBusy(filePath);
        throw error;
      }
      throw new Error('FastPay certificate outbox lock changed while it was being taken over');
    }
  } finally {
    fs.rmSync(aside, { force: true });
  }
}

function walLine(event) {
  const body = JSON.stringify(event);
  return sha256('postfiat.fastpay.wal.v1', body) + ' ' + body + '\n';
}

function decodeLine(line) {
  const body = line.slice(65);
  if (line[64] !== ' ' || line.slice(0, 64) !== sha256('postfiat.fastpay.wal.v1', body)) {
    throw new Error('FastPay WAL checksum mismatch');
  }
  return JSON.parse(body);
}

function syncDirectory(parent) {
  const fd = fs.openSync(parent, 'r');
  try { fs.fsyncSync(fd); } finally { fs.closeSync(fd); }
}

function clone(value) {
  return structuredClone(value);
}

function blockHeight(value) {
  if (typeof value === 'string' && /^(0|[1-9]\d{0,19})$/.test(value)) value = BigInt(value);
  if (Number.isSafeInteger(value)) value = BigInt(value);
  return typeof value === 'bigint' && value >= 0n && value <= 0xffffffffffffffffn ? value : null;
}

// Read the signed window, never a caller-supplied expiry on the outbox entry.
const windows = new WeakMap();
function signedWindow(record) {
  if (!windows.has(record)) {
    let recovery;
    try {
      recovery = parseJsonWithBigInts(record.request.params.cert_json)?.order?.recovery;
    } catch { /* Legacy tombstones have no certificate. */ }
    windows.set(record, {
      lockId: recovery?.lock_id,
      expiry: blockHeight(recovery?.expires_at_height),
      close: blockHeight(recovery?.recovery_closes_at_height),
    });
  }
  return windows.get(record);
}

function closingHeight(record) {
  return signedWindow(record).close;
}

// A cached direct response still needs its post-expiry settlement check.
function needsSettlement(record) {
  return record && (record.method === 'owned_apply_v3' || record.method === 'owned_unwrap_apply_v3')
    && closingHeight(record) !== null;
}

function canonicalJson(value) {
  if (Array.isArray(value)) {
    return `[${value.map(canonicalJson).join(',')}]`;
  }
  if (value && typeof value === 'object') {
    return `{${Object.keys(value).sort().map(key => (
      `${JSON.stringify(key)}:${canonicalJson(value[key])}`
    )).join(',')}}`;
  }
  return JSON.stringify(value);
}

function sha256(domain, value) {
  return crypto.createHash('sha256')
    .update(domain)
    .update('\0')
    .update(value)
    .digest('hex');
}

function operationDigest(record) {
  const certJson = record?.request?.params?.cert_json;
  if (typeof record?.method !== 'string' || typeof certJson !== 'string' || certJson.length === 0) {
    throw new Error('FastPay certificate outbox record requires method and cert_json');
  }
  return sha256(
    'postfiat.fastpay.certificate-outbox-operation.v2',
    `${record.method}\0${certJson}`,
  );
}

function terminalDigest(result) {
  return sha256('postfiat.fastpay.certificate-outbox-terminal.v1', canonicalJson(result));
}

function validateTerminalResult(record, result) {
  if (!result || typeof result !== 'object' || Array.isArray(result)
      || result.schema !== 'postfiat-fastpay-certificate-finality-v1'
      || result.certificate_id !== record.certificate_id
      || result.method !== record.method
      || result.certificate_final !== true) {
    throw new Error('FastPay terminal result is not bound to its certificate operation');
  }
  if (record.method !== 'owned_apply_v3' && record.method !== 'owned_unwrap_apply_v3') return;
  const quorum = result.certificate_quorum;
  const acknowledgements = Array.isArray(result.apply_acknowledgements)
    ? result.apply_acknowledgements : [];
  if (!Number.isSafeInteger(quorum) || quorum <= 0 || acknowledgements.length < quorum) {
    throw new Error('FastPay v3 terminal result lacks its signed acknowledgement quorum');
  }
  const storedByValidator = new Map(
    record.apply_acknowledgements.map(acknowledgement => [
      acknowledgement.validator_id,
      canonicalJson(acknowledgement),
    ]),
  );
  const terminalValidators = new Set();
  for (const acknowledgement of acknowledgements) {
    const validatorId = acknowledgement?.validator_id;
    if (typeof validatorId !== 'string'
        || terminalValidators.has(validatorId)
        || storedByValidator.get(validatorId) !== canonicalJson(acknowledgement)) {
      throw new Error('FastPay v3 terminal result conflicts with its signed acknowledgements');
    }
    terminalValidators.add(validatorId);
  }
}

function normalizedAcknowledgements(record) {
  const acknowledgements = new Map();
  for (const acknowledgement of Array.isArray(record.apply_acknowledgements)
    ? record.apply_acknowledgements : []) {
    if (acknowledgement?.schema !== 'postfiat-fastpay-apply-ack-v1'
        || typeof acknowledgement.validator_id !== 'string') {
      throw new Error('FastPay certificate outbox contains a malformed apply acknowledgement');
    }
    acknowledgements.set(acknowledgement.validator_id, clone(acknowledgement));
  }
  return [...acknowledgements.values()]
    .sort((left, right) => left.validator_id.localeCompare(right.validator_id));
}

class FastpayCertificateOutbox {
  constructor(filePath, options = {}) {
    if (!filePath || typeof filePath !== 'string') {
      throw new Error('FastPay certificate outbox path is required');
    }
    this.filePath = filePath;
    this.now = typeof options.now === 'function' ? options.now : Date.now;
    this.maxCompletedCertificates = Number.isInteger(options.maxCompletedCertificates)
      && options.maxCompletedCertificates > 0
      ? Math.min(options.maxCompletedCertificates, MAX_COMPLETED_CERTIFICATES)
      : MAX_COMPLETED_CERTIFICATES;
    this.completedTtlMs = Number.isInteger(options.completedTtlMs)
      && options.completedTtlMs > 0
      ? options.completedTtlMs
      : COMPLETED_RETENTION_MS;
    this.records = new Map();
    this.completedRecords = new Map();
    this.archivedRecords = new Map();
    this.quarantinedRecords = new Map();
    const margin = options.expireMarginBlocks ?? process.env.FASTPAY_OUTBOX_EXPIRE_MARGIN_BLOCKS ?? 16;
    if (!/^\d+$/.test(String(margin)) || !Number.isSafeInteger(Number(margin))) {
      throw new Error('Invalid FASTPAY_OUTBOX_EXPIRE_MARGIN_BLOCKS');
    }
    this.expireMarginBlocks = Number(margin);
    this.applyBatches = new Map();
    // Reserve both copies of each possible signed receipt plus terminal metadata.
    // Only configured endpoints can add receipts. Standalone tools assume the full fleet.
    const seats = Number.isSafeInteger(options.fleetSize) && options.fleetSize > 0 ? options.fleetSize : 25;
    this.receiptReserveBytes = 2 * Math.min(25, seats) * 12 * 1024 + 64 * 1024;
    this.wal = options.wal === true;
    this.compactBytes = options.compactBytes || 4 * 1024 * 1024;
    this.appendedBytes = 0;
    this.sizes = new Map();
    this.liveBytes = 0;
    this.acquireLock();
    try {
      this.witnesses = new FastpayWitnesses(filePath);
      this.load(options.requireWitnesses);
      this.witnesses.collect(this.witnessNames());
      for (const record of [...this.records.values(), ...this.completedRecords.values(),
        ...this.archivedRecords.values(), ...this.quarantinedRecords.values()]) {
        this.trackSize(record.certificate_id, Buffer.byteLength(JSON.stringify(record)) + 1);
      }
      this.assertLockHeld();
    } catch (error) {
      this.close();
      throw error;
    }
  }

  // One process writes an outbox file: a second writer would rewrite the
  // file from its own memory and drop records the first already reported
  // as durable.
  acquireLock() {
    const lockPath = this.filePath + LOCK_SUFFIX;
    fs.mkdirSync(path.dirname(lockPath), { recursive: true, mode: 0o700 });
    const content = JSON.stringify({
      schema: LOCK_SCHEMA, pid: process.pid, host: os.hostname(), token: crypto.randomUUID(),
    }) + '\n';
    let fd;
    for (let attempt = 0; fd === undefined; attempt += 1) {
      try {
        fd = fs.openSync(lockPath, 'wx', 0o600);
      } catch (error) {
        if (error.code !== 'EEXIST') throw error;
        const stale = attempt === 0 ? staleLockContent(lockPath) : null;
        if (stale === null) throw writerBusy(this.filePath);
        removeStaleLock(this.filePath, stale);
      }
    }
    try {
      fs.writeFileSync(fd, content);
      fs.fsyncSync(fd);
      this.lock = { path: lockPath, content };
    } catch (error) {
      fs.rmSync(lockPath, { force: true });
      throw error;
    } finally { fs.closeSync(fd); }
    heldLocks.add(content);
    this.lockHeartbeat = setInterval(() => this.refreshLock(), LOCK_HEARTBEAT_MS);
    this.lockHeartbeat.unref();
  }

  assertLockHeld() {
    if (lockContent(this.lock.path) !== this.lock.content) {
      this.failed = true;
      throw new Error(`FastPay certificate outbox lost its writer lock ${this.lock.path}`);
    }
  }

  refreshLock() {
    try {
      this.assertLockHeld();
      const now = new Date();
      fs.utimesSync(this.lock.path, now, now);
    } catch (error) {
      this.failed = true;
      console.error(`FastPay certificate outbox stopped writing: ${error.message}`);
    }
  }

  // Release the lock so the next process may write. Writes fail afterwards.
  close() {
    if (!this.lock || this.closed) return;
    this.closed = true;
    clearInterval(this.lockHeartbeat);
    heldLocks.delete(this.lock.content);
    if (lockContent(this.lock.path) === this.lock.content) fs.rmSync(this.lock.path, { force: true });
  }

  load(requireWitnesses = false) {
    let document, lines;
    const clock = this.now;
    try {
      const stat = fs.statSync(this.filePath);
      if (!stat.isFile() || stat.size > MAX_WAL_BYTES) {
        throw new Error('outbox is not a bounded regular file');
      }
      const data = fs.readFileSync(this.filePath);
      if (data.subarray(0, WAL_HEADER.length).toString() === WAL_HEADER) {
        const end = data.lastIndexOf(10) + 1;
        lines = data.subarray(WAL_HEADER.length, end).toString().split('\n');
        lines.pop();
        document = decodeLine(lines.shift() || '');
        if (end < data.length) {
          const fd = fs.openSync(this.filePath, 'r+');
          try {
            this.assertLockHeld();
            fs.ftruncateSync(fd, end);
            fs.fsyncSync(fd);
          } finally { fs.closeSync(fd); }
        }
      } else {
        if (stat.size > MAX_OUTBOX_BYTES) throw new Error('outbox exceeds its byte limit');
        document = JSON.parse(data);
      }
    } catch (error) {
      if (error.code === 'ENOENT') {
        if (this.wal) this.persist();
        return;
      }
      throw new Error(`FastPay certificate outbox load failed: ${error.message}`);
    }
    const legacy = document?.schema === LEGACY_SCHEMA;
    if ((!legacy && document?.schema !== SCHEMA) || !Array.isArray(document.records)) {
      throw new Error('FastPay certificate outbox has an invalid schema');
    }
    const completed = legacy ? [] : document.completed;
    const archived = document.archived ?? document.expired ?? [];
    if (!Array.isArray(completed)) {
      throw new Error('FastPay certificate outbox has an invalid completed-record set');
    }
    if (document.records.length > MAX_PENDING_CERTIFICATES
        || completed.length > MAX_COMPLETED_CERTIFICATES
        || !Array.isArray(archived) || archived.length > MAX_ARCHIVED_CERTIFICATES) {
      throw new Error('FastPay certificate outbox exceeds its record limit');
    }
    const quarantined = document.quarantined ?? [];
    if (!Array.isArray(quarantined)) throw new Error('Invalid FastPay quarantine');
    for (const record of quarantined) {
      if (typeof record?.certificate_id !== 'string' || !/^[0-9a-f]{64}$/.test(record.witness)
          || this.quarantinedRecords.has(record.certificate_id)) {
        throw new Error('Invalid FastPay quarantined certificate');
      }
      this.quarantinedRecords.set(record.certificate_id, record);
    }
    for (const value of document.records) {
      const record = this.restoreRecord(value, false);
      if (!record) continue;
      if (this.records.has(record.certificate_id) || this.quarantinedRecords.has(record.certificate_id)) {
        throw new Error('FastPay certificate outbox contains a duplicate pending certificate');
      }
      this.records.set(record.certificate_id, record);
    }
    for (const value of completed) {
      const record = this.restoreRecord(value, true);
      if (!record) continue;
      if (this.records.has(record.certificate_id) || this.quarantinedRecords.has(record.certificate_id)
          || this.completedRecords.has(record.certificate_id)) {
        throw new Error('FastPay certificate outbox contains a duplicate certificate');
      }
      this.completedRecords.set(record.certificate_id, record);
    }
    for (const record of archived) {
      const id = record?.certificate_id;
      if (typeof id !== 'string' || !ARCHIVED_STATUSES.has(record.status)
          || (!record.witness && (record.request ? operationDigest(record) !== record.operation_digest : record.status !== 'expired'))
          || this.records.has(id) || this.quarantinedRecords.has(id)
          || this.completedRecords.has(id) || this.archivedRecords.has(id)) {
        throw new Error('Invalid FastPay archived certificate');
      }
      if (record.witness) {
        const full = this.restoreWitness(record);
        if (!full) continue;
        windows.set(record, signedWindow(full));
      }
      this.archivedRecords.set(id, record);
    }
    if (lines) {
      this.replaying = true;
      for (const line of lines) {
        const { op, id, value, at, evicted, resume, witness, tracked } = decodeLine(line);
        this.now = () => at;
        const isolated = this.quarantinedRecords.get(id);
        if (isolated && ['terminal', 'ack', 'complete', 'reveal'].includes(op)) {
          // The witness holds the receipts. Keep subsequent index changes
          // so a restored witness returns to the right queue after replay.
          if (op === 'complete') Object.assign(isolated, {
            schema: COMPLETED_SCHEMA, completed_at_ms: at, settlement_tracked: tracked === true,
          });
          if (op === 'reveal') Object.assign(isolated, {
            schema: RECORD_SCHEMA, reveal: value, status: value.revealed ? 'revealed' : value.status,
            ...(!value.contested && { terminal_digest: null, restore_terminal: false }),
          });
        } else if (op === 'enqueue') this.enqueue(value, resume);
        else if (op === 'reveal' && (this.records.has(id) || this.completedRecords.has(id))) this.markReveal(id, value);
        else if (op === 'expire' || op === 'archive') this.#moveToArchive(value);
        else if (op === 'ack' && this.records.has(id)) this.markAppliedBatch(id, value);
        else if (op === 'terminal' && this.records.has(id)) this.markTerminal(id, value, witness);
        else if (op === 'complete') {
          if (!this.complete(id, tracked === true)) throw new Error('Invalid FastPay WAL completion');
        } else if (op !== 'compact') throw new Error('Invalid FastPay WAL transition');
        for (const key of evicted || []) {
          this.completedRecords.delete(key);
          this.archivedRecords.delete(key);
          this.quarantinedRecords.delete(key);
        }
      }
      this.now = clock;
      this.replaying = false;
    }
    // Replay wallet replacements first. A previously missing file may have
    // reappeared since the replacement was synced.
    const isolated = this.quarantinedRecords.size;
    for (const record of quarantined) {
      if (this.quarantinedRecords.get(record.certificate_id) === record) this.restoreQuarantined(record);
    }
    if (requireWitnesses && this.quarantinedRecords.size) throw Error('FastPay outbox has quarantined witnesses');
    const compacted = this.compact(false);
    // Upgrade and rollback both finish before accepting new work.
    if (legacy || compacted || lines || this.wal || isolated !== quarantined.length
        || this.quarantinedRecords.size !== isolated) this.persist();
  }

  witnessNames() {
    const names = new Set();
    for (const records of [this.records, this.completedRecords, this.archivedRecords, this.quarantinedRecords]) {
      for (const record of records.values()) if (record.witness) names.add(record.witness);
    }
    return names;
  }

  // Derive the timer's window from the original signed bytes, including
  // after restart. Neither checkpoints nor WAL pointers supply an expiry.
  compactRecord(record, witness) {
    if (!witness) return record;
    const { request, terminal_result, apply_acknowledgements, ...index } = record;
    index.witness = witness;
    windows.set(index, signedWindow(record));
    return index;
  }

  expand(record, restoreTerminal = false) {
    if (!record.witness) return clone(record);
    const { request, terminal_result } = this.witnesses.read(record.witness);
    const result = { ...clone(record), request, apply_acknowledgements: terminal_result.apply_acknowledgements,
      terminal_result: record.terminal_digest || restoreTerminal ? terminal_result : null };
    if (operationDigest(result) !== record.operation_digest
        || (record.terminal_digest && terminalDigest(terminal_result) !== record.terminal_digest)) {
      throw Error('FastPay witness does not match its record');
    }
    return result;
  }

  restoreRecord(value, completed) {
    if (!value?.witness) return this.normalizeRecord(value, completed);
    const full = this.restoreWitness(value);
    return full && this.compactRecord(this.normalizeRecord(full, completed), value.witness);
  }

  restoreQuarantined(record) {
    const { restore_terminal, ...index } = record;
    const { certificate_id: id, witness } = index;
    let full;
    try { full = this.expand(index, restore_terminal ?? !index.reveal); }
    catch { return; } // Still missing or damaged. Keep the original quarantine.
    // An archive can inherit the completed schema, so check its status first.
    if (ARCHIVED_STATUSES.has(record.status)) {
      if (restore_terminal) {
        validateTerminalResult(full, full.terminal_result);
        index.terminal_digest = terminalDigest(full.terminal_result);
      }
      windows.set(index, signedWindow(full));
      this.archivedRecords.set(id, index);
    } else {
      const completed = record.schema === COMPLETED_SCHEMA;
      const target = completed ? this.completedRecords : this.records;
      target.set(id, this.compactRecord(this.normalizeRecord(full, completed), witness));
    }
    this.quarantinedRecords.delete(id);
  }

  // Isolate only failures reading the immutable companion file. Index,
  // WAL checksum and ordinary record validation errors still stop the load.
  restoreWitness(record) {
    try { return this.expand(record); }
    catch (error) { return this.quarantine(record, error); }
  }

  quarantine(record, error) {
    const { certificate_id, witness } = record;
    if (typeof certificate_id !== 'string' || !/^[0-9a-f]{64}$/.test(witness)
        || this.records.has(certificate_id) || this.completedRecords.has(certificate_id)
        || this.quarantinedRecords.has(certificate_id)) throw error;
    this.quarantinedRecords.set(certificate_id, record);
    console.error(JSON.stringify({ event: 'fastpay_witness_quarantined', certificate_id, witness,
      code: error.code || 'invalid_witness' }));
    return null;
  }

  normalizeRecord(value, completed) {
    if (!value || typeof value.certificate_id !== 'string'
        || typeof value.method !== 'string' || !value.request) {
      throw new Error('FastPay certificate outbox contains a malformed record');
    }
    const digest = operationDigest(value);
    if (value.operation_digest !== undefined && value.operation_digest !== digest) {
      throw new Error('FastPay certificate outbox operation digest mismatch');
    }
    const record = {
      schema: completed ? COMPLETED_SCHEMA : RECORD_SCHEMA,
      certificate_id: value.certificate_id,
      method: value.method,
      request: clone(value.request),
      ...(value.reveal && { reveal: clone(value.reveal), status: value.status }),
      ...(value.verified_transfer ? { verified_transfer: true } : {}),
      operation_digest: digest,
      created_at_ms: Number.isSafeInteger(value.created_at_ms) && value.created_at_ms >= 0
        ? value.created_at_ms : 0,
      applied_validators: [...new Set(
        (Array.isArray(value.applied_validators) ? value.applied_validators : [])
          .filter(validator => typeof validator === 'string'),
      )].sort(),
      apply_acknowledgements: normalizedAcknowledgements(value),
      terminal_result: value.terminal_result === undefined || value.terminal_result === null
        ? null : clone(value.terminal_result),
      terminal_digest: value.terminal_digest || null,
    };
    if (record.terminal_result !== null) {
      validateTerminalResult(record, record.terminal_result);
      const digestValue = terminalDigest(record.terminal_result);
      if (record.terminal_digest !== null && record.terminal_digest !== digestValue) {
        throw new Error('FastPay certificate outbox terminal digest mismatch');
      }
      record.terminal_digest = digestValue;
    } else if (record.terminal_digest !== null) {
      throw new Error('FastPay certificate outbox has a terminal digest without a result');
    }
    if (completed) {
      if (value.settlement_tracked) record.settlement_tracked = true;
      if (record.terminal_result === null
          || !Number.isSafeInteger(value.completed_at_ms)
          || value.completed_at_ms < 0) {
        throw new Error('FastPay certificate outbox contains a malformed completed record');
      }
      record.completed_at_ms = value.completed_at_ms;
    }
    return record;
  }

  assertMatchingOperation(existing, candidate) {
    if (operationDigest(candidate) !== existing.operation_digest
        || (candidate.operation_digest !== undefined && candidate.operation_digest !== existing.operation_digest)
        || candidate.method !== existing.method) {
      throw new Error(`FastPay certificate ${candidate.certificate_id} conflicts with its durable record`);
    }
  }

  pending() {
    return [...this.records.values()].map(record => this.expand(record));
  }

  pendingRecord(certificateId) {
    const record = this.records.get(certificateId);
    return record ? this.expand(record) : null;
  }

  hasPending(certificateId) {
    return this.records.has(certificateId);
  }

  archived() {
    return [...this.archivedRecords.values()].map(record => this.expand(record));
  }

  expired() {
    return this.archived().filter(r => r.status === 'expired');
  }

  // A different JSON spelling or signer subset can carry the same lock.
  forLock(id) {
    for (const records of [this.archivedRecords, this.records, this.completedRecords]) {
      for (const record of records.values()) {
        if (signedWindow(record).lockId === id) return this.expand(record);
      }
    }
    return null;
  }

  // Sort and filter the timer queue without loading a window of witnesses.
  pendingWindows() {
    return [...this.records.values()].map(record => ({
      id: record.certificate_id, ...signedWindow(record),
      awaitingClose: Boolean(record.reveal?.revealed && !record.reveal.contested),
    }));
  }

  deliveredWindows() {
    return [...this.completedRecords.values()].filter(needsSettlement)
      .map(record => ({ id: record.certificate_id, delivered: true, ...signedWindow(record) }));
  }

  deliveredRecord(id) {
    const record = this.completedRecords.get(id);
    return record && this.expand(record);
  }

  // Only called for an expired delivery after a fleet majority explicitly
  // reports unknown_epoch. No pending lock or tracked delivery can be retired.
  retireLegacyDelivery(id, tip) {
    const record = this.completedRecords.get(id);
    if (!record || record.witness || record.settlement_tracked || record.reveal || !needsSettlement(record)) return false;
    const { expiry } = signedWindow(record);
    const height = blockHeight(tip);
    if (expiry === null || height === null || height <= expiry) return false;
    this.#archive([{ certificate_id: id, operation_digest: record.operation_digest, status: 'retired',
      reason: 'unknown_epoch', tip_height: String(tip), retired_at_ms: this.now() }]);
    return true;
  }

  retireRecovery(id, tip, reason = 'redemption_height_unknown') {
    const record = this.records.get(id);
    const close = record && closingHeight(record);
    const height = blockHeight(tip);
    if (close == null || height === null || height <= close + BigInt(this.expireMarginBlocks)) {
      throw new Error('Invalid FastPay recovery retirement');
    }
    this.#archive([{ certificate_id: id, operation_digest: record.operation_digest, status: 'retired',
      reason, tip_height: String(tip), retired_at_ms: this.now() }]);
    console.error(JSON.stringify({ event: 'fastpay_recovery_retired', certificate_id: id, tip_height: String(tip) }));
  }

  markReveal(id, value) {
    // A contested filing must retain the direct answer until a signed decision.
    const completed = this.completedRecords.has(id);
    const before = this.records.get(id) || this.completedRecords.get(id);
    if (!before) throw new Error('Missing FastPay recovery record');
    const record = { ...before, schema: RECORD_SCHEMA, reveal: clone(value),
      ...(!value.contested && { terminal_result: null, terminal_digest: null }),
      status: value.revealed ? 'revealed' : value.status };
    windows.set(record, signedWindow(before));
    delete record.completed_at_ms;
    if (completed) {
      if (this.records.size >= MAX_PENDING_CERTIFICATES) throw new Error('FastPay certificate outbox is full');
      this.completedRecords.delete(id);
    }
    this.records.set(id, record);
    try {
      this.persist({ op: 'reveal', id, value }, record);
    } catch (error) {
      if (completed) {
        this.records.delete(id);
        this.completedRecords.set(id, before);
      } else this.records.set(id, before);
      throw error;
    }
  }

  // Old expire WAL entries only contain metadata. Reconstruct the full
  // archived record from the preceding enqueue while it is still available.
  #moveToArchive(entries) {
    for (const entry of entries) {
      const id = entry.certificate_id;
      if (this.replaying && this.quarantinedRecords.has(id)) {
        const isolated = this.quarantinedRecords.get(id);
        if (!ARCHIVED_STATUSES.has(entry.status) || entry.operation_digest !== isolated.operation_digest) {
          throw new Error('Invalid FastPay archive transition');
        }
        Object.assign(isolated, entry);
        continue;
      }
      const record = this.records.get(id) || this.completedRecords.get(id);
      const close = record && closingHeight(record);
      const tip = blockHeight(entry.tip_height);
      const margin = blockHeight(entry.margin_blocks);
      if (!record || tip === null || record.operation_digest !== entry.operation_digest
          || (entry.status === 'expired'
            ? close === null || margin === null || blockHeight(entry.recovery_closes_at_height) !== close
              || tip <= close + margin
            : !['confirmed', 'cancelled', 'retired'].includes(entry.status))) {
        throw new Error('Invalid FastPay archive transition');
      }
      this.records.delete(id);
      this.completedRecords.delete(id);
      const archived = { ...record, ...entry };
      windows.set(archived, signedWindow(record));
      this.archivedRecords.set(id, archived);
    }
  }

  finishRecovery(id, outcome) {
    const record = this.records.get(id) || this.completedRecords.get(id);
    if (!record || !['confirmed', 'cancelled'].includes(outcome.status)) throw Error('Invalid recovery outcome');
    this.#archive([{ certificate_id: id, operation_digest: record.operation_digest,
      status: outcome.status, tip_height: outcome.tip_height, reveal: clone(outcome), resolved_at_ms: this.now() }]);
  }

  sweepExpired(tipHeight, certificateId) {
    const tip = blockHeight(tipHeight);
    if (tip === null) return 0;
    const entries = [];
    for (const record of this.records.values()) {
      if (certificateId && record.certificate_id !== certificateId) continue;
      const { close, expiry } = signedWindow(record);
      const checked = blockHeight(record.reveal?.checked_at_height);
      // Only the recovery owner can authorize expiry after checking this lock.
      if (close === null || tip <= close + BigInt(this.expireMarginBlocks)
          || record.reveal?.can_expire !== true || record.reveal.revealed
          || expiry === null || checked === null || checked <= expiry || checked > tip) continue;
      entries.push({
        status: 'expired', certificate_id: record.certificate_id, method: record.method,
        operation_digest: record.operation_digest, expired_at_ms: this.now(),
        tip_height: String(tip), recovery_closes_at_height: String(close),
        margin_blocks: this.expireMarginBlocks, reveal_status: record.reveal?.status ?? null,
      });
    }
    if (!entries.length) return 0;
    this.#archive(entries);
    for (const entry of entries) console.error(JSON.stringify({ event: 'fastpay_certificate_expired', ...entry }));
    return entries.length;
  }

  #archive(entries) {
    const pendingBefore = new Map(this.records);
    const completedBefore = new Map(this.completedRecords);
    const archivedBefore = new Map(this.archivedRecords);
    try {
      this.#moveToArchive(entries);
      const evicted = [];
      while (this.archivedRecords.size > MAX_ARCHIVED_CERTIFICATES) {
        const id = this.archivedRecords.keys().next().value;
        this.archivedRecords.delete(id);
        evicted.push(id);
      }
      this.persist({ op: entries[0].status === 'expired' ? 'expire' : 'archive', value: entries, evicted });
    } catch (error) {
      this.records = pendingBefore;
      this.completedRecords = completedBefore;
      this.archivedRecords = archivedBefore;
      throw error;
    }
  }

  completed() {
    this.compact();
    return [...this.completedRecords.values()].map(record => this.expand(record));
  }

  terminal(record) {
    this.compact();
    const existing = this.records.get(record.certificate_id)
      || this.completedRecords.get(record.certificate_id);
    if (!existing) return null;
    this.assertMatchingOperation(existing, record);
    if ((existing.reveal && !existing.reveal.contested) || !existing.terminal_digest) return null;
    const full = this.expand(existing);
    validateTerminalResult(full, full.terminal_result);
    if (terminalDigest(full.terminal_result) !== full.terminal_digest) {
      throw new Error('FastPay certificate outbox terminal digest mismatch');
    }
    return full.terminal_result;
  }

  enqueue(record, resume = false) {
    if (this.failed) throw new Error('FastPay outbox requires restart');
    const quarantined = this.quarantinedRecords.get(record.certificate_id);
    if (quarantined) this.assertMatchingOperation(quarantined, record);
    const archived = this.archivedRecords.get(record.certificate_id);
    if (archived) {
      if (!resume || !['expired', 'retired'].includes(archived.status)) throw new Error(`FastPay certificate ${archived.status}`);
      this.assertMatchingOperation(archived, record);
    }
    const existing = this.records.get(record.certificate_id)
      || this.completedRecords.get(record.certificate_id);
    if (existing) {
      this.assertMatchingOperation(existing, record);
      return this.expand(existing);
    }
    const reserved = this.replaying ? 0 : this.deliveredWindows().length;
    if (this.records.size + reserved >= MAX_PENDING_CERTIFICATES) {
      throw new Error('FastPay certificate outbox is full');
    }
    const stored = this.normalizeRecord({
      ...record,
      ...(quarantined?.reveal && !ARCHIVED_STATUSES.has(quarantined.status)
        && { reveal: quarantined.reveal, status: quarantined.status }),
      schema: RECORD_SCHEMA,
      operation_digest: operationDigest(record),
      created_at_ms: Number(record.created_at_ms) || this.now(),
      applied_validators: [],
      apply_acknowledgements: [],
      terminal_result: null,
      terminal_digest: null,
    }, false);
    if (archived) this.archivedRecords.delete(stored.certificate_id);
    if (quarantined) this.quarantinedRecords.delete(stored.certificate_id);
    this.records.set(stored.certificate_id, stored);
    try {
      this.persist({ op: 'enqueue', value: stored, ...(archived && { resume: true }) }, stored);
    } catch (error) {
      this.records.delete(stored.certificate_id);
      if (archived) this.archivedRecords.set(stored.certificate_id, archived);
      if (quarantined) this.quarantinedRecords.set(stored.certificate_id, quarantined);
      throw error;
    }
    return clone(stored);
  }

  // Group receipts already arriving in the same event-loop turn. Every
  // waiter observes the same durable write or the same failure. No timer
  // waits for a straggler and no acknowledgement counts before fsync.
  markAppliedTogether(certificateId, validatorId, acknowledgement) {
    let batch = this.applyBatches.get(certificateId);
    if (!batch) {
      const entries = [];
      const flushed = new Promise((resolve, reject) => {
        setImmediate(() => {
          this.applyBatches.delete(certificateId);
          try {
            resolve(this.markAppliedBatch(certificateId, entries));
          } catch (error) {
            reject(error);
          }
        });
      });
      batch = { entries, flushed };
      this.applyBatches.set(certificateId, batch);
    }
    batch.entries.push({ validatorId, acknowledgement: clone(acknowledgement) });
    return batch.flushed;
  }

  markApplied(certificateId, validatorId, acknowledgement = null) {
    return this.markAppliedBatch(certificateId, [{ validatorId, acknowledgement }]);
  }

  markAppliedBatch(certificateId, entries) {
    const before = this.records.get(certificateId);
    // Check at flush time too: a reply queued before the handoff may arrive after it.
    if (!before || before.reveal) return null;
    const record = this.expand(before);
    const applied = new Set(record.applied_validators);
    const acknowledgements = new Map(record.apply_acknowledgements.map(ack => [ack.validator_id, ack]));
    let changed = false;
    for (const { validatorId, acknowledgement } of entries) {
      applied.add(validatorId);
      if (acknowledgement === null) continue;
      if (acknowledgement?.schema !== 'postfiat-fastpay-apply-ack-v1'
          || acknowledgement.validator_id !== validatorId) {
        throw new Error('FastPay apply acknowledgement does not match its validator');
      }
      acknowledgements.set(validatorId, clone(acknowledgement));
      changed = true;
    }
    if (!changed && applied.size === record.applied_validators.length) return record;
    record.applied_validators = [...applied].sort();
    record.apply_acknowledgements = [...acknowledgements.values()]
      .sort((left, right) => left.validator_id.localeCompare(right.validator_id));
    const updated = this.compactRecord(record, before.witness);
    this.records.set(certificateId, updated);
    try {
      this.persist({ op: 'ack', id: certificateId, value: entries }, updated);
    } catch (error) {
      this.records.set(certificateId, before);
      throw error;
    }
    return clone(record);
  }

  markTerminal(certificateId, terminalResultValue, replayWitness) {
    const before = this.records.get(certificateId);
    if (!before || before.reveal) return null;
    const record = this.expand(before);
    if (replayWitness) {
      let saved;
      try { saved = this.witnesses.read(replayWitness); }
      catch (error) {
        if (!this.replaying) throw error;
        this.records.delete(certificateId);
        // A terminal WAL entry stores only the witness hash. Rebuild the
        // terminal digest once the original signed answer is readable.
        return this.quarantine({ ...this.compactRecord(record, replayWitness), restore_terminal: true }, error);
      }
      if (operationDigest({ ...record, request: saved.request }) !== record.operation_digest) {
        throw Error('FastPay WAL witness operation mismatch');
      }
      terminalResultValue = saved.terminal_result;
    }
    if (!terminalResultValue || typeof terminalResultValue !== 'object'
        || Array.isArray(terminalResultValue)) {
      throw new Error('FastPay terminal result must be an object');
    }
    validateTerminalResult(record, terminalResultValue);
    const digest = terminalDigest(terminalResultValue);
    if (record.terminal_result !== null && record.terminal_digest !== digest) {
      throw new Error('FastPay certificate terminal result conflicts with its durable record');
    }
    record.terminal_result = clone(terminalResultValue);
    record.terminal_digest = digest;
    this.assertLockHeld();
    const witness = this.replaying ? replayWitness : needsSettlement(record)
      && this.witnesses.save(record.request, terminalResultValue);
    const updated = this.compactRecord(record, witness);
    this.records.set(certificateId, updated);
    try {
      this.persist({ op: 'terminal', id: certificateId, ...(witness ? { witness } : { value: terminalResultValue }) }, updated);
    } catch (error) {
      this.records.set(certificateId, before);
      throw error;
    }
    return clone(record);
  }

  complete(certificateId, tracked = true) {
    if (this.completedRecords.has(certificateId)) return true;
    const record = this.records.get(certificateId);
    if (!record || record.reveal || !record.terminal_digest) return false;
    if (!this.replaying && this.deliveredWindows().length >= this.maxCompletedCertificates) return false;
    const pendingBefore = new Map(this.records);
    const completedBefore = new Map(this.completedRecords);
    const completed = {
      ...clone(record),
      schema: COMPLETED_SCHEMA,
      completed_at_ms: this.now(),
      ...(tracked && needsSettlement(record) && { settlement_tracked: true }),
    };
    windows.set(completed, signedWindow(record));
    this.records.delete(certificateId);
    this.completedRecords.set(certificateId, completed);
    if (!this.replaying) this.compact(false);
    try {
      this.persist({ op: 'complete', id: certificateId, at: completed.completed_at_ms, tracked: completed.settlement_tracked,
        evicted: [...completedBefore.keys()].filter(id => !this.completedRecords.has(id)) }, completed);
    } catch (error) {
      this.records = pendingBefore;
      this.completedRecords = completedBefore;
      throw error;
    }
    return true;
  }

  compact(persist = true) {
    const now = this.now();
    const before = new Map(this.completedRecords);
    const ordered = [...this.completedRecords.values()].filter(r => !needsSettlement(r)).sort((left, right) => (
      left.completed_at_ms - right.completed_at_ms
        || left.certificate_id.localeCompare(right.certificate_id)
    ));
    let changed = false;
    for (const record of ordered) {
      if (record.completed_at_ms + this.completedTtlMs <= now) {
        this.completedRecords.delete(record.certificate_id);
        changed = true;
      }
    }
    const retained = ordered.filter(record => this.completedRecords.has(record.certificate_id));
    while (retained.length && this.completedRecords.size > this.maxCompletedCertificates) {
      const record = retained.shift();
      this.completedRecords.delete(record.certificate_id);
      changed = true;
    }
    if (changed && persist) {
      try {
        this.persist({ op: 'compact', evicted: [...before.keys()].filter(id => !this.completedRecords.has(id)) });
      } catch (error) {
        this.completedRecords = before;
        throw error;
      }
    }
    return changed;
  }

  trackSize(id, size) {
    this.liveBytes += size - (this.sizes.get(id) || 0);
    if (size) this.sizes.set(id, size);
    else this.sizes.delete(id);
  }

  snapshot() {
    const document = {
      schema: SCHEMA,
      records: [...this.records.values()],
      completed: [...this.completedRecords.values()],
      archived: [...this.archivedRecords.values()],
      ...(this.quarantinedRecords.size && { quarantined: [...this.quarantinedRecords.values()] }),
    };
    return this.wal ? WAL_HEADER + walLine(document) : JSON.stringify(document) + '\n';
  }

  persist(event, record) {
    if (this.replaying) return;
    if (this.failed) throw new Error('FastPay outbox requires restart');
    if (this.closed) throw new Error('FastPay certificate outbox is closed');
    this.assertLockHeld();
    const parent = path.dirname(this.filePath);
    fs.mkdirSync(parent, { recursive: true, mode: 0o700 });
    let protectedBytes = 128;
    if (event?.op === 'enqueue') {
      for (const id of this.quarantinedRecords.keys()) protectedBytes += this.sizes.get(id);
      for (const item of this.completedRecords.values()) {
        if (needsSettlement(item)) {
          protectedBytes += this.wal ? this.sizes.get(item.certificate_id) : Buffer.byteLength(JSON.stringify(item)) + 1;
        }
      }
    }
    if (this.wal && event) {
      const size = record ? Buffer.byteLength(JSON.stringify(record)) + 1 : 0;
      const evicted = event.evicted || [];
      if (event.op === 'enqueue') {
        // Reserve space for both the full fleet receipts and their quorum
        // copy in the terminal record, even if no earlier delivery drains.
        let pendingBytes = protectedBytes;
        for (const item of this.records.values()) {
          const actual = item === record ? size : this.sizes.get(item.certificate_id);
          const reserve = !item.witness && (needsSettlement(item) || item.verified_transfer) ? 4 * Buffer.byteLength(item.request.params.cert_json) + 4096 : 0;
          pendingBytes += Math.max(actual, reserve);
        }
        if (pendingBytes > MAX_OUTBOX_BYTES) throw new Error('FastPay outbox pending byte budget exhausted');
      }
      let total = this.liveBytes + size + 128 - (this.sizes.get(record?.certificate_id) || 0);
      const replacements = new Map();
      if (event.op === 'expire' || event.op === 'archive') {
        for (const entry of event.value) {
          const archived = this.archivedRecords.get(entry.certificate_id);
          if (!archived) continue;
          const bytes = Buffer.byteLength(JSON.stringify(archived)) + 1;
          replacements.set(entry.certificate_id, bytes);
          total += bytes - this.sizes.get(entry.certificate_id);
        }
      }
      for (const id of evicted) total -= this.sizes.get(id) || 0;
      // A completed replay cache must never crowd out a pending receipt.
      if (total > MAX_OUTBOX_BYTES) {
        for (const id of [...this.archivedRecords.keys(), ...this.completedRecords.keys()]) {
          if (id === record?.certificate_id || needsSettlement(this.completedRecords.get(id))) continue;
          evicted.push(id);
          total -= replacements.get(id) || this.sizes.get(id) || 0;
          if (total <= MAX_OUTBOX_BYTES) break;
        }
        if (total > MAX_OUTBOX_BYTES) throw new Error('FastPay certificate outbox exceeds its byte limit');
      }
      const line = walLine({ ...event, evicted });
      // Never recreate a missing WAL without its snapshot.
      const fd = fs.openSync(this.filePath, fs.constants.O_WRONLY | fs.constants.O_APPEND);
      try {
        const offset = fs.fstatSync(fd).size;
        if (offset + Buffer.byteLength(line) > MAX_WAL_BYTES) throw new Error('FastPay WAL full');
        try {
          fs.writeFileSync(fd, line);
          fs.fsyncSync(fd);
        } catch (error) {
          try {
            fs.ftruncateSync(fd, offset);
            fs.fsyncSync(fd);
          } catch { this.failed = true; }
          throw error;
        }
      } finally { fs.closeSync(fd); }
      this.tail?.push(line);
      if (event.witness) this.tailWitnesses?.add(event.witness);
      this.appendedBytes += Buffer.byteLength(line);
      for (const [id, bytes] of replacements) this.trackSize(id, bytes);
      for (const id of evicted) {
        this.completedRecords.delete(id);
        this.archivedRecords.delete(id);
        this.trackSize(id, 0);
      }
      if (record) this.trackSize(record.certificate_id, size);
      if (this.appendedBytes >= this.compactBytes && !this.compaction) {
        this.compactInBackground().catch(() => console.error('FastPay WAL compaction deferred'));
      }
      return;
    }
    let body = this.snapshot();
    let keptBeforeEviction = null;
    // A new pending record is admitted only if every pending record keeps, on top of its present size, room for the
    // whole fleet's receipts and their copy in its terminal record. Work already admitted may
    // always evict finished records.
    if (!this.wal && event?.op === 'enqueue') {
      let pendingBytes = protectedBytes;
      for (const item of this.records.values()) {
        const actual = Buffer.byteLength(JSON.stringify(item)) + 1;
        pendingBytes += actual + (item.witness ? 0 : this.receiptReserveBytes);
      }
      if (pendingBytes > MAX_OUTBOX_BYTES) throw new Error('FastPay outbox pending byte budget exhausted');
    }
    if (!this.wal && Buffer.byteLength(body) > MAX_OUTBOX_BYTES) {
      // Finished records are only a replay cache. A six-validator certificate record is about 184 KB, so the byte
      // limit is reached long before the record cap; drop the oldest finished ones, never a pending one.
      const kept = new Map(this.completedRecords);
      const expired = new Map(this.archivedRecords);
      const oldest = [...kept.values()].filter(r => !needsSettlement(r)).sort((left, right) => left.completed_at_ms - right.completed_at_ms
        || left.certificate_id.localeCompare(right.certificate_id));
      let excess = Buffer.byteLength(body) - MAX_OUTBOX_BYTES;
      for (const stale of [...expired.values(), ...oldest]) {
        if (excess <= 0) break;
        if (stale.certificate_id === record?.certificate_id) continue;
        this.completedRecords.delete(stale.certificate_id);
        this.archivedRecords.delete(stale.certificate_id);
        excess -= Buffer.byteLength(JSON.stringify(stale)) + 1;
      }
      body = this.snapshot();
      keptBeforeEviction = { completedRecords: kept, archivedRecords: expired };
      if (Buffer.byteLength(body) > MAX_OUTBOX_BYTES) Object.assign(this, keptBeforeEviction);
    }
    if (Buffer.byteLength(body) > (this.wal ? MAX_WAL_BYTES : MAX_OUTBOX_BYTES)) {
      throw new Error('FastPay certificate outbox exceeds its byte limit');
    }
    let temp;
    let fd;
    try {
      temp = this.filePath + '.tmp-' + crypto.randomUUID();
      fd = fs.openSync(temp, 'wx', 0o600);
      fs.writeFileSync(fd, body, 'utf8');
      fs.fsyncSync(fd);
      fs.closeSync(fd);
      fd = undefined;
      fs.renameSync(temp, this.filePath);
    } catch (error) {
      // The file still holds the evicted records, so memory must too, whatever the cleanup below does.
      if (keptBeforeEviction) Object.assign(this, keptBeforeEviction);
      if (fd !== undefined) fs.closeSync(fd);
      if (temp) fs.rmSync(temp, { force: true });
      throw error;
    }
    try { syncDirectory(parent); }
    catch (error) { this.failed = true; throw error; }
    if (!this.wal && this.witnesses.files.size) this.witnesses.collect(this.witnessNames());
  }

  compactInBackground() {
    if (!this.wal) return Promise.resolve();
    if (!this.compaction) {
      this.compaction = new Promise(resolve => setImmediate(resolve))
        .then(() => this.writeCheckpoint())
        .finally(() => { this.compaction = null; });
    }
    return this.compaction;
  }

  async writeCheckpoint() {
    const temp = this.filePath + '.tmp-' + crypto.randomUUID();
    const file = await fs.promises.open(temp, 'wx', 0o600);
    try {
      // Capture the snapshot and start recording concurrent appends in one turn.
      this.tail = [];
      this.tailWitnesses = this.witnessNames();
      await file.writeFile(this.snapshot());
      for (;;) {
        const batch = this.tail.splice(0);
        if (batch.length) await file.writeFile(batch.join(''));
        await file.sync();
        if (!this.tail.length) break;
      }
      // No await between the final empty-tail check and publication.
      if (this.failed) throw new Error('FastPay outbox requires restart');
      if (this.closed) throw new Error('FastPay certificate outbox is closed');
      this.assertLockHeld();
      fs.renameSync(temp, this.filePath);
      try { syncDirectory(path.dirname(this.filePath)); }
      catch (error) { this.failed = true; throw error; }
      this.appendedBytes = 0;
      this.witnesses.collect(this.tailWitnesses);
    } finally {
      this.tail = null;
      this.tailWitnesses = null;
      await file.close();
      await fs.promises.rm(temp, { force: true });
    }
  }
}

module.exports = {
  blockHeight,
  closingHeight,
  COMPLETED_RETENTION_MS,
  FastpayCertificateOutbox,
  LOCK_STALE_MS,
  MAX_COMPLETED_CERTIFICATES,
  MAX_OUTBOX_BYTES,
  MAX_PENDING_CERTIFICATES,
  SCHEMA,
};
