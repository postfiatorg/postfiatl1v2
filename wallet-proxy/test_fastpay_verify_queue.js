'use strict';
require('./isolated-test-home');

const assert = require('node:assert/strict');
const { test, mock } = require('node:test');
const fixture = require('./fixtures/fastpay-transfer');
const verification = require('./fastpay-verification');
const local = mock.method(verification, 'verifyTransfer');
const fromWorker = mock.method(verification, 'transferProof');
const { createTransferVerifier } = require('./fastpay-verify-once');

test('workerBurst', async t => {
  const { cert, roster, certificate_digest } = await fixture(true, 25);
  const verifier = createTransferVerifier();
  t.after(() => verifier.close());

  const count = 200;
  const json = JSON.stringify(cert);
  const before = local.mock.callCount();
  const beforeWorker = fromWorker.mock.callCount();
  // Distinct raw inputs avoid cache hits without changing the signed order.
  const proofs = await Promise.all(Array.from({ length: count }, (_, i) =>
    verifier.verify(json + ' '.repeat(i), { roster })));
  for (const proof of proofs) assert.equal(proof.certificateDigest, certificate_digest);
  const fallbacks = local.mock.callCount() - before;
  const workers = fromWorker.mock.callCount() - beforeWorker;
  t.diagnostic(`worker=${workers} fallback=${fallbacks}`);
  assert.equal(workers, count);
  assert.equal(fallbacks, 0);
});

test('bigIntCommittee', async t => {
  const { cert, roster, certificate_digest } = await fixture();
  const verifier = createTransferVerifier();
  t.after(() => verifier.close());

  const before = local.mock.callCount();
  roster.new_orders_through_height = 2n ** 53n;
  const proof = await verifier.verify(JSON.stringify(cert), { roster });
  assert.equal(proof.certificateDigest, certificate_digest);
  await assert.rejects(verifier.verify(JSON.stringify(cert), {
    roster: { ...roster, valid_from_height: 2n ** 53n },
  }), /window/);
  assert.equal(local.mock.callCount() - before, 2);
});

test('fullQueue', async t => {
  const { cert, roster, certificate_digest } = await fixture();
  const verifier = createTransferVerifier({ maxPending: 2 });
  t.after(() => verifier.close());

  const before = local.mock.callCount();
  const json = JSON.stringify(cert);
  const invalid = { ...cert, owner_signature_hex: cert.votes[0].signature_hex };
  const first = verifier.verify(json, { roster });
  const queued = verifier.verify(json + ' ', { roster });
  const overflow = verifier.verify(json + '  ', { roster });
  await assert.rejects(verifier.verify(JSON.stringify(invalid), { roster }), /owner/);
  for (const proof of await Promise.all([first, queued, overflow])) {
    assert.equal(proof.certificateDigest, certificate_digest);
  }
  assert.equal(local.mock.callCount() - before, 2, 'only excess requests fall back');
});
