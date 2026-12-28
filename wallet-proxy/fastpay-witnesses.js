'use strict';

// One immutable copy of the original request and signed terminal answer per
// timed delivery. The live index and WAL refer to it by its content hash.
const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const zlib = require('node:zlib');

const MAX_RAW = 512 * 1024;
const MAX_PACKED = 128 * 1024;
const hashName = /^[0-9a-f]{64}$/;
const digest = bytes => crypto.createHash('sha256').update(bytes).digest('hex');

function syncDirectory(dir) {
  const fd = fs.openSync(dir, 'r');
  try { fs.fsyncSync(fd); } finally { fs.closeSync(fd); }
}

class FastpayWitnesses {
  constructor(file) {
    this.dir = file + '.witnesses';
    this.files = new Set();
    if (fs.existsSync(this.dir)) {
      for (const name of fs.readdirSync(this.dir)) {
        if (hashName.test(name) || /^[0-9a-f]{64}\.tmp$/.test(name)) this.files.add(name);
      }
    }
  }

  save(request, terminal_result) {
    const raw = JSON.stringify({ request, terminal_result });
    // Oversized records retain the old inline representation and budget.
    if (Buffer.byteLength(raw) > MAX_RAW) return null;
    const bytes = zlib.deflateRawSync(raw, { level: 1 });
    if (bytes.length > MAX_PACKED) return null;
    const name = digest(bytes);
    // A wallet retry can reproduce the name of a quarantined, corrupt file.
    // Reuse it only if the bytes on disk still match.
    if (this.files.has(name)) {
      try { this.read(name); return name; }
      catch { /* Replace the damaged copy atomically below. */ }
    }
    // Bound even uncheckpointed WAL tails and orphaned writes to 512 MiB.
    if (!this.files.has(name) && this.files.size >= 4096) return null;
    if (fs.mkdirSync(this.dir, { mode: 0o700, recursive: true })) syncDirectory(path.dirname(this.dir));
    const file = path.join(this.dir, name);
    const temp = file + '.tmp';
    const fd = fs.openSync(temp, 'wx', 0o600);
    try {
      try {
        fs.writeFileSync(fd, bytes);
        fs.fsyncSync(fd);
      } finally { fs.closeSync(fd); }
      fs.renameSync(temp, file);
      syncDirectory(this.dir);
      this.files.add(name);
      return name;
    } finally { fs.rmSync(temp, { force: true }); }
  }

  read(name) {
    if (typeof name !== 'string' || !hashName.test(name)) throw Error('Invalid FastPay witness reference');
    const file = path.join(this.dir, name);
    const stat = fs.lstatSync(file);
    if (!stat.isFile() || stat.size > MAX_PACKED) throw Error('Invalid FastPay witness file');
    const bytes = fs.readFileSync(file);
    if (digest(bytes) !== name) throw Error('FastPay witness checksum mismatch');
    return JSON.parse(zlib.inflateRawSync(bytes, { maxOutputLength: MAX_RAW }));
  }

  // Only after the replacement snapshot and its directory entry are synced.
  // Include every reference in its concurrent WAL tail, even a later eviction.
  collect(keep) {
    for (const name of this.files) {
      if (keep.has(name)) continue;
      try {
        fs.rmSync(path.join(this.dir, name), { force: true });
        this.files.delete(name);
      } catch (error) { console.error('FastPay witness cleanup deferred', error.code); }
    }
  }
}

module.exports = { FastpayWitnesses };
