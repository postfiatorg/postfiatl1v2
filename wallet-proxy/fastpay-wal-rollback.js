'use strict';

const fs = require('node:fs');
const { dirname } = require('node:path');
const { FastpayCertificateOutbox } = require('./fastpay-certificate-outbox');

// Opening with the current reader validates every checksum and atomically
// checkpoints all transitions into one v2 snapshot under the writer lock.
// Main understands that snapshot but drops recovery metadata on its next save.
function prepareRollback(file) {
  if (!file || !fs.statSync(file).isFile()) throw Error('Expected an existing FastPay outbox file');
  const backup = file + '.pre-rollback';
  const box = new FastpayCertificateOutbox(file, { wal: true });
  try {
    const fd = fs.openSync(backup, 'wx', 0o600);
    try {
      fs.writeFileSync(fd, fs.readFileSync(file));
      fs.fsyncSync(fd);
    } finally { fs.closeSync(fd); }
    const parent = fs.openSync(dirname(file), 'r');
    try { fs.fsyncSync(parent); } finally { fs.closeSync(parent); }
    return backup;
  } finally { box.close(); }
}

if (require.main === module) {
  if (process.argv.length !== 3) throw Error('Usage: node fastpay-wal-rollback.js OUTBOX_PATH');
  console.log('FastPay WAL checkpoint ready. Recovery snapshot saved at', prepareRollback(process.argv[2]));
}

module.exports = { prepareRollback };
