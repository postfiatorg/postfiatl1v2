'use strict';

// Generate independent inputs, owner signatures, five votes and six receipts.
// The proxy under test does all verification in the main thread.
const { parentPort, workerData } = require('node:worker_threads');
const { createHash } = require('node:crypto');
const { readFileSync } = require('node:fs');
const { signingBytes, transferContext, ackBytes, ackContext } = require('../fastpay-verification');

async function start() {
  const { ml_dsa87 } = await import('@noble/post-quantum/ml-dsa.js');
  const wasm = await import('../../wallet-extension/wasm/postfiat_wallet_wasm.js');
  wasm.initSync({ module: readFileSync(require.resolve('../../wallet-extension/wasm/postfiat_wallet_wasm_bg.wasm')) });
  const { keys, cert, acks } = workerData;
  const owner = ml_dsa87.keygen();
  const sign = (message, key, context) => Buffer.from(ml_dsa87.sign(message, key.secretKey, { context })).toString('hex');
  const epochContext = Buffer.concat([Buffer.from('postfiat.account.everyday.v1/'), Buffer.from('0000000000000001', 'hex'), transferContext]);
  const { order } = cert;
  cert.owner_pubkey_hex = order.outputs[1].owner_pubkey_hex = Buffer.from(owner.publicKey).toString('hex');
  parentPort.on('message', nonce => {
    order.nonce = nonce;
    order.inputs[0].id = nonce.toString(16).padStart(96, '0');
    order.recovery.lock_id = wasm.wallet_fastpay_transfer_lock_id(JSON.stringify(order));
    const bytes = signingBytes(order);
    cert.owner_signature_hex = sign(bytes, owner, epochContext);
    cert.votes.forEach((vote, i) => { vote.signature_hex = sign(bytes, keys[i], transferContext); });
    const order_digest = createHash('sha3-384').update('postfiat.fastpay.transfer-order.v3\0').update(bytes).digest('hex');
    const certificate_digest = wasm.wallet_fastpay_transfer_certificate_digest(JSON.stringify(cert));
    acks.forEach((ack, i) => {
      Object.assign(ack, { lock_id: order.recovery.lock_id, order_digest, certificate_digest });
      ack.signature_hex = sign(ackBytes(ack), keys[i], ackContext);
    });
    parentPort.postMessage({ cert, acks });
  });
}
start().catch(error => { throw error; });
