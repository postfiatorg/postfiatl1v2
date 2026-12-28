'use strict';

const { createHash } = require('node:crypto');
const { Worker } = require('node:worker_threads');
const { parseJsonWithBigInts } = require('./json-exact');
const { transferProof, verifyTransfer } = require('./fastpay-verification');

const MAX_VERIFIED = 256;
const MAX_PENDING = 256;
const VERIFIED_MS = 30_000;
const WORKER_TIMEOUT_MS = 5_000;

function createTransferVerifier({
  maxEntries = MAX_VERIFIED, ttlMs = VERIFIED_MS, timeoutMs = WORKER_TIMEOUT_MS, maxPending = MAX_PENDING,
} = {}) {
  const verified = new Map();
  const pending = [];
  let worker, timer, nextId = 0;

  function stop(current) {
    if (!current || worker !== current) return;
    clearTimeout(timer);
    worker = null;
    current.terminate();
    for (const job of pending.splice(0)) job.resolve(null);
  }

  function dispatch(current) {
    const job = pending[0];
    if (!job) return current.unref();
    current.ref();
    // Guard a worker that never acknowledges pickup, including on cold start.
    timer = setTimeout(() => stop(current), timeoutMs);
    try {
      current.postMessage(job.request);
    } catch {
      stop(current);
    }
  }

  function start() {
    const current = new Worker(require.resolve('./fastpay-verification-worker'));
    current.on('message', result => {
      const job = pending[0];
      if (current !== worker || !job || result?.id !== job.request.id) return;
      clearTimeout(timer);
      if (result.started) {
        timer = setTimeout(() => stop(current), timeoutMs);
        return;
      }
      pending.shift();
      job.resolve(result);
      dispatch(current);
    });
    current.once('error', () => stop(current));
    current.once('messageerror', () => stop(current));
    current.once('exit', () => stop(current));
    return current;
  }

  function check(certJson, roster) {
    if (pending.length >= maxPending) return null;
    worker ??= start();
    // Preserve the roster used for the cache key until the worker is ready.
    const request = { id: ++nextId, certJson, roster: pending.length ? structuredClone(roster) : roster };
    return new Promise(resolve => {
      pending.push({ request, resolve });
      if (pending.length === 1) dispatch(worker);
    });
  }

  async function verify(certJson, committee) {
    const { roster } = committee;
    // The certificate digest sorts votes. Match the original bytes instead,
    // together with the entire roster (including chain, keys and validity window).
    let key;
    try {
      const evidence = JSON.stringify([certJson, roster], (_, value) => {
        if (typeof value === 'number' && !Number.isFinite(value)) throw Error('invalid FastPay committee');
        return value;
      });
      key = createHash('sha256').update(evidence).digest('hex');
    } catch {
      // A roster can contain exact BigInt heights. Never round them to form a cache key.
      return verifyTransfer(parseJsonWithBigInts(certJson), committee);
    }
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
