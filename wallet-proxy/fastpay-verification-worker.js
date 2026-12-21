'use strict';

const { parentPort } = require('node:worker_threads');
const { parseJsonWithBigInts } = require('./json-exact');
const { verifyTransfer } = require('./fastpay-verification');

parentPort.on('message', async ({ id, certJson, roster }) => {
  parentPort.postMessage({ id, started: true });
  try {
    const certificate = parseJsonWithBigInts(certJson);
    const { certificateDigest, orderDigest } = await verifyTransfer(certificate, { roster });
    const { domain, recovery } = certificate.order;
    parentPort.postMessage({ id, certificateDigest, orderDigest, domain, recovery });
  } catch (error) {
    parentPort.postMessage({ id, error: error.message });
  }
});
