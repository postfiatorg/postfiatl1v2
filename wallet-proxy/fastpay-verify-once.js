'use strict';

const { createHash } = require('node:crypto');
const { Worker } = require('node:worker_threads');
const { parseJsonWithBigInts } = require('./json-exact');
const { transferProof, verifyTransfer } = require('./fastpay-verification');

const MAX_VERIFIED = 256;
const VERIFIED_MS = 30_000;
const WORKER_TIMEOUT_MS = 5_000;

function createTransferVerifier({ maxEntries = MAX_VERIFIED, ttlMs = VERIFIED_MS, timeoutMs = WORKER_TIMEOUT_MS } = {}) {
  const verified = new Map();
  const pending = new Map();
  let worker, nextId = 0;

  function stop(current) {
    if (!current || worker !== current) return;
    worker = null;
    current.terminate();
    for (const finish of pending.values()) finish(null);
  }

  function start() {
    const current = new Worker(require.resolve('./fastpay-verification-worker'));
    current.on('message', result => pending.get(result.id)?.(result));
    current.once('error', () => stop(current));
    current.once('messageerror', () => stop(current));
    current.once('exit', () => stop(current));
    return current;
  }

  function check(certJson, roster) {
    worker ??= start();
    const current = worker;
    const id = ++nextId;
    return new Promise(resolve => {
      const timer = setTimeout(() => stop(current), timeoutMs);
      pending.set(id, result => {
        clearTimeout(timer);
        pending.delete(id);
        if (!pending.size) current.unref();
        resolve(result);
      });
      current.ref();
      try {
        current.postMessage({ id, certJson, roster });
      } catch {
        stop(current);
      }
    });
  }

  async function verify(certJson, committee) {
    const { roster } = committee;
    // The certificate digest sorts votes. Match the original bytes instead,
    // together with the entire roster (including chain, keys and validity window).
    const evidence = JSON.stringify([certJson, roster], (_, value) => {
      if (typeof value === 'number' && !Number.isFinite(value)) throw Error('invalid FastPay committee');
      return value;
    });
    const key = createHash('sha256').update(evidence).digest('hex');
    let result = verified.get(key);
    if (!result || result.expires <= performance.now()) {
      verified.delete(key);
      try {
        result = await check(certJson, roster);
      } catch {
        // Worker construction can fail before the first request is posted.
        result = null;
      }
      if (result?.error) throw Error(result.error);
      if (!result?.certificateDigest || !result.orderDigest || !result.domain || !result.recovery) {
        return verifyTransfer(parseJsonWithBigInts(certJson), committee);
      }
      if (verified.size >= maxEntries) verified.delete(verified.keys().next().value);
      verified.set(key, { ...result, expires: performance.now() + ttlMs });
    }
    const dsa = await import('@noble/post-quantum/ml-dsa.js');
    const keys = new Map(roster.validators.map(v => [v.validator_id, v.public_key_hex]));
    return transferProof(dsa, keys, result);
  }

  return { verify, close: () => stop(worker) };
}

module.exports = { createTransferVerifier };
