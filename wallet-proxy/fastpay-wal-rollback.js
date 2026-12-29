'use strict';

const fs = require('node:fs');
const { dirname, join } = require('node:path');
const { FastpayCertificateOutbox, MAX_OUTBOX_BYTES } = require('./fastpay-certificate-outbox');

// Opening with the current reader validates every checksum and atomically
// checkpoints all transitions into one v2 snapshot under the writer lock.
// Main understands that snapshot but drops recovery metadata on its next save.
function prepareRollback(file) {
  if (!file || !fs.statSync(file).isFile()) throw Error('Expected an existing FastPay outbox file');
  const backup = file + '.pre-rollback';
  const box = new FastpayCertificateOutbox(file, { wal: true, requireWitnesses: true });
  try {
    // Main reads only pending and completed records. Expand these in full,
    // refusing rollback if they exceed the old writer's admission limit.
    if (box.witnessNames().size) {
      let bytes = 128;
      for (const records of [box.records, box.completedRecords]) {
        for (const [id, record] of records) {
          const expanded = box.expand(record);
          delete expanded.witness;
          bytes += Buffer.byteLength(JSON.stringify(expanded)) + 1;
          if (bytes > MAX_OUTBOX_BYTES) {
            throw Error('Expanded FastPay snapshot exceeds the old 16 MiB limit. Reconcile outstanding locks before rollback.');
          }
          records.set(id, expanded);
        }
      }
      box.persist();
    }
    const fd = fs.openSync(backup, 'wx', 0o600);
    try {
      // Archived witnesses are immutable. Give the backup its own links
      // before publishing the index, so later collection cannot break it.
      const archived = box.witnessNames();
      if (archived.size) {
        const dir = backup + '.witnesses';
        fs.mkdirSync(dir, { mode: 0o700 });
        for (const name of archived) fs.linkSync(join(box.witnesses.dir, name), join(dir, name));
        const directory = fs.openSync(dir, 'r');
        try { fs.fsyncSync(directory); } finally { fs.closeSync(directory); }
      }
      fs.writeFileSync(fd, fs.readFileSync(file));
      fs.fsyncSync(fd);
    } finally { fs.closeSync(fd); }
    const parent = fs.openSync(dirname(file), 'r');
    try { fs.fsyncSync(parent); } finally { fs.closeSync(parent); }
    box.witnesses.collect(box.witnessNames());
    return backup;
  } finally { box.close(); }
}

if (require.main === module) {
  if (process.argv.length !== 3) throw Error('Usage: node fastpay-wal-rollback.js OUTBOX_PATH');
  console.log('FastPay WAL checkpoint ready. Recovery snapshot saved at', prepareRollback(process.argv[2]));
}

module.exports = { prepareRollback };
