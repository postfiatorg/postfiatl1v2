'use strict';
require('./isolated-test-home');

const assert = require('node:assert/strict');
const { execFileSync } = require('node:child_process');
const { Worker } = require('node:worker_threads');
const fixture = require('./fixtures/fastpay-transfer');
const { createTransferVerifier } = require('./fastpay-verify-once');

const changeByte = hex => (hex[0] === '0' ? '1' : '0') + hex.slice(1);

async function main() {
  const { cert, roster, acks, certificate_digest } = await fixture();
  const post = Worker.prototype.postMessage;
  let checks = 0;
  Worker.prototype.postMessage = function (...args) {
    checks++;
    return post.apply(this, args);
  };
  const verifier = createTransferVerifier();
  const check = (c = cert, r = roster) => verifier.verify(JSON.stringify(c), { roster: r });

  async function refused(name, change, error) {
    const input = structuredClone({ cert, roster });
    change(input);
    const before = checks;
    await assert.rejects(check(input.cert, input.roster), error, name);
    assert.equal(checks, before + 1, name);
  }

  try {
    assert.equal((await check()).certificateDigest, certificate_digest);
    const hit = await check(structuredClone(cert), structuredClone(roster));
    assert.equal(checks, 1, 'byte-identical evidence is checked once');
    assert(hit.validAck(acks[0]));
    assert(!hit.validAck({ ...acks[0], signature_hex: changeByte(acks[0].signature_hex) }),
      'a cached transfer never authenticates a forged receipt');

    const badVote = ({ cert }) => { cert.votes[0].signature_hex = changeByte(cert.votes[0].signature_hex); };
    await refused('a changed vote is checked and refused', badVote, /vote/);
    await refused('a failed check is never reused', badVote, /vote/);
    await refused('a changed order is checked and refused', ({ cert }) => { cert.order.nonce++; }, /lock/);
    await refused('a changed owner signature is checked and refused', ({ cert }) => {
      cert.owner_signature_hex = changeByte(cert.owner_signature_hex);
    }, /owner/);
    await refused('a changed committee key is checked and refused', ({ roster }) => {
      const validator = roster.validators[0];
      validator.public_key_hex = changeByte(validator.public_key_hex);
    }, /vote/);
    await refused('a changed chain is checked and refused', ({ roster }) => { roster.chain_id += '2'; }, /committee/);

    const mixed = await Promise.allSettled([
      verifier.verify(' ' + JSON.stringify(cert), { roster }),
      check({ ...cert, owner_signature_hex: changeByte(cert.owner_signature_hex) }),
    ]);
    assert.equal(mixed[0].value?.certificateDigest, certificate_digest, 'concurrent replies stay with their requests');
    assert.match(mixed[1].reason?.message, /owner/);

    const before = checks;
    await check({ ...cert, votes: [...cert.votes].reverse() });
    await verifier.verify(JSON.stringify(cert) + ' ', { roster });
    await check(cert, { ...roster, new_orders_through_height: roster.new_orders_through_height + 1 });
    assert.equal(checks, before + 3, 'vote order, raw bytes and committee window each require a new check');
  } finally {
    verifier.close();
  }

  for (const options of [{ ttlMs: 0 }, { maxEntries: 1 }]) {
    const bounded = createTransferVerifier(options);
    try {
      const before = checks;
      for (const suffix of ['', ' ', '']) await bounded.verify(JSON.stringify(cert) + suffix, { roster });
      assert.equal(checks, before + 3, 'expired or evicted evidence is checked again');
    } finally {
      bounded.close();
    }
  }

  for (const failure of ['exit', 'timeout']) {
    Worker.prototype.postMessage = function () {
      if (failure === 'exit') this.terminate();
    };
    const fallback = createTransferVerifier({ timeoutMs: failure === 'exit' ? 5000 : 20 });
    const invalid = { ...cert, owner_signature_hex: changeByte(cert.owner_signature_hex) };
    try {
      const [valid, refused] = await Promise.allSettled([cert, invalid].map(c =>
        fallback.verify(JSON.stringify(c), { roster })));
      assert.equal(valid.value?.certificateDigest, certificate_digest, failure + ' falls back to local verification');
      assert.match(refused.reason?.message, /owner/, failure + ' never skips an invalid signature');
    } finally {
      fallback.close();
      Worker.prototype.postMessage = post;
    }
  }

  execFileSync(process.execPath, [require.resolve('./test_fastpay_durable')], {
    env: { ...process.env, FASTPAY_VERIFY_ONCE_ENABLED: 'true' },
  });
  console.log('PASS FastPay verify once, evidence changes, receipts, bounds, worker failure and recovery');
}

main().catch(error => { console.error(error); process.exit(1); });
