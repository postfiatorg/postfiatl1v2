'use strict';

const { parentPort } = require('node:worker_threads');
const { verifyTransfer } = require('./fastpay-verification');

parentPort.on('message', async ({ id, certificate, roster }) => {
  try {
    const { certificateDigest, orderDigest } = await verifyTransfer(certificate, { roster });
    parentPort.postMessage({ id, certificateDigest, orderDigest });
  } catch (error) {
    parentPort.postMessage({ id, error: error.message });
  }
});
