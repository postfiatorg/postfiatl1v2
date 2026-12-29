require('./isolated-test-home');
const assert = require('assert');
const fs = require('fs');
const os = require('os');
const path = require('path');
const {
  FastpayCertificateOutbox,
  MAX_COMPLETED_CERTIFICATES,
  SCHEMA,
} = require('./fastpay-certificate-outbox');

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'postfiat-fastpay-outbox-unit-'));
const file = path.join(dir, 'outbox.json');
const outbox = new FastpayCertificateOutbox(file);
const request = { method: 'owned_apply', params: { cert_json: '{}' } };
outbox.enqueue({
  certificate_id: 'cert-1',
  method: 'owned_apply',
  request,
  created_at_ms: 1,
});
const signedAck = { schema: 'postfiat-fastpay-apply-ack-v1', validator_id: 'validator-0' };
outbox.markApplied('cert-1', 'validator-0', signedAck);
outbox.markApplied('cert-1', 'validator-0', signedAck);
outbox.close();

const recovered = new FastpayCertificateOutbox(file);
assert.strictEqual(recovered.pending().length, 1);
assert.deepStrictEqual(recovered.pending()[0].applied_validators, ['validator-0']);
assert.deepStrictEqual(recovered.pending()[0].apply_acknowledgements, [signedAck]);
assert.strictEqual(recovered.terminal({ certificate_id: 'cert-1', method: 'owned_apply', request }), null);
assert.strictEqual(recovered.complete('cert-1'), false, 'a pre-terminal crash cannot complete');
const conflictingOperation = {
  certificate_id: 'cert-1',
  method: request.method,
  request: { ...request, params: { cert_json: '{"conflict":true}' } },
};
assert.throws(() => recovered.enqueue(conflictingOperation), /conflicts with its durable record/);
const terminalResult = {
  schema: 'postfiat-fastpay-certificate-finality-v1',
  method: 'owned_apply',
  certificate_id: 'cert-1',
  certificate_final: true,
  apply_acknowledgements: [signedAck],
};
recovered.markTerminal('cert-1', terminalResult);
assert.throws(
  () => recovered.markTerminal('cert-1', { ...terminalResult, apply_acknowledgements: [] }),
  /terminal result conflicts with its durable record/,
);
assert.strictEqual(recovered.complete('cert-1'), true);
recovered.close();
const restarted = new FastpayCertificateOutbox(file);
assert.throws(() => restarted.enqueue(conflictingOperation), /conflicts with its durable record/);
assert.deepStrictEqual(restarted.pending(), []);
assert.strictEqual(restarted.completed().length, 1);
assert.deepStrictEqual(restarted.terminal({
  certificate_id: 'cert-1',
  method: 'owned_apply',
  request,
}), terminalResult, 'a lost response must replay after proxy restart');
assert.throws(() => restarted.terminal(conflictingOperation), /conflicts with its durable record/);
restarted.close();

const stored = JSON.parse(fs.readFileSync(file, 'utf8'));
assert.strictEqual(stored.schema, SCHEMA);
stored.completed[0].terminal_result.certificate_final = false;
fs.writeFileSync(file, `${JSON.stringify(stored)}\n`);
assert.throws(
  () => new FastpayCertificateOutbox(file),
  /terminal (?:result is not bound|digest mismatch)/,
  'a tampered completed response must fail closed',
);

const boundedFile = path.join(dir, 'bounded.json');
let now = 10_000;
const bounded = new FastpayCertificateOutbox(boundedFile, {
  now: () => now,
  maxCompletedCertificates: 2,
  completedTtlMs: 1_000,
});
for (let index = 0; index < 3; index += 1) {
  const certificateId = `bounded-${index}`;
  const request = { method: 'owned_apply', params: { cert_json: `{"index":${index}}` } };
  bounded.enqueue({ certificate_id: certificateId, method: request.method, request, created_at_ms: now });
  bounded.markTerminal(certificateId, {
    schema: 'postfiat-fastpay-certificate-finality-v1',
    certificate_id: certificateId,
    method: 'owned_apply',
    certificate_final: true,
  });
  bounded.complete(certificateId);
  now += 1;
}
assert.strictEqual(bounded.completed().length, 2);
assert.strictEqual(bounded.terminal({
  certificate_id: 'bounded-0',
  method: 'owned_apply',
  request: { method: 'owned_apply', params: { cert_json: '{"index":0}' } },
}), null, 'count compaction must evict the oldest completed response');
now += 2_000;
bounded.compact();
assert.deepStrictEqual(bounded.completed(), [], 'age compaction must remain bounded');
assert.ok(MAX_COMPLETED_CERTIFICATES >= 2);

const legacyFile = path.join(dir, 'legacy.json');
fs.writeFileSync(legacyFile, `${JSON.stringify({
  schema: 'postfiat-fastpay-certificate-outbox-v1',
  records: [{
    schema: 'postfiat-fastpay-certificate-outbox-record-v1',
    certificate_id: 'legacy-cert',
    method: 'owned_apply',
    request: { method: 'owned_apply', params: { cert_json: '{"legacy":true}' } },
    created_at_ms: 5,
    applied_validators: ['validator-0'],
    apply_acknowledgements: [signedAck],
  }],
})}\n`, { mode: 0o600 });
const migrated = new FastpayCertificateOutbox(legacyFile);
assert.strictEqual(migrated.pending().length, 1);
assert.strictEqual(JSON.parse(fs.readFileSync(legacyFile, 'utf8')).schema, SCHEMA);

async function testGroupedWrites() {
  const file = path.join(dir, 'grouped.json');
  const outbox = new FastpayCertificateOutbox(file);
  outbox.enqueue({ certificate_id: 'grouped', method: 'owned_apply_v3',
    request: { ...request, method: 'owned_apply_v3' } });
  const persist = outbox.persist.bind(outbox);
  let writes = 0;
  outbox.persist = () => {
    writes++;
    if (writes === 1) throw new Error('simulated disk error');
    persist();
  };
  const submit = () => ['a', 'b', 'c', 'd', 'e'].map(validator_id =>
    outbox.markAppliedTogether('grouped', validator_id, { ...signedAck, validator_id }));
  const failed = submit();
  assert.deepStrictEqual(outbox.pendingRecord('grouped').applied_validators, []);
  await Promise.all(failed.map(p => assert.rejects(p, /simulated disk error/)));
  assert.deepStrictEqual(outbox.pendingRecord('grouped').applied_validators, []);
  assert.equal(writes, 1);
  await Promise.all(submit());
  assert.equal(writes, 2);
  outbox.close();
  const stored = new FastpayCertificateOutbox(file).pendingRecord('grouped');
  assert.deepStrictEqual(stored.apply_acknowledgements.map(a => a.validator_id), ['a', 'b', 'c', 'd', 'e']);
}

// Finished records larger than the file limit together: the oldest are dropped and new work is still accepted.
function testFinishedRecordsNeverFillTheFile() {
  const full = path.join(dir, 'full.json');
  const box = new FastpayCertificateOutbox(full);
  const big = id => ({ method: 'owned_apply', params: { cert_json: JSON.stringify({ id, pad: 'x'.repeat(3 * 1024 * 1024) }) } });
  for (let i = 0; i < 8; i += 1) {
    const id = 'big-' + i;
    box.enqueue({ certificate_id: id, method: 'owned_apply', request: big(id), created_at_ms: i + 1 });
    box.markTerminal(id, { schema: 'postfiat-fastpay-certificate-finality-v1', method: 'owned_apply', certificate_id: id,
      certificate_final: true, apply_acknowledgements: [] });
    assert.strictEqual(box.complete(id), true);
  }
  assert.ok(fs.statSync(full).size <= 16 * 1024 * 1024);
  box.close();
  const reopened = new FastpayCertificateOutbox(full);
  const ids = reopened.completed().map(r => r.certificate_id);
  assert.ok(ids.includes('big-7') && !ids.includes('big-0'), 'the newest finished record stays and the oldest goes');
  assert.deepStrictEqual(reopened.pending(), []);

  // Pending records are admitted only while each keeps room for its receipts: 600 KiB apiece on top of its size.
  const busy = new FastpayCertificateOutbox(path.join(dir, 'busy.json'));
  let admitted = 0;
  assert.throws(() => {
    for (; admitted < 64; admitted += 1) {
      busy.enqueue({ certificate_id: 'p-' + admitted, method: 'owned_apply', request: { method: 'owned_apply', params: { cert_json: '{"n":' + admitted + '}' } }, created_at_ms: admitted + 1 });
    }
  }, /pending byte budget exhausted/);
  assert.ok(admitted >= 20 && admitted <= 28, 'about 27 small pending records fit the reservation, got ' + admitted);
}
testFinishedRecordsNeverFillTheFile();

testGroupedWrites().then(() => {
  console.log('PASS FastPay certificate outbox is bounded, durable, conflict-safe, and replayable');
}).catch(error => {
  console.error(error);
  process.exitCode = 1;
}).finally(() => fs.rmSync(dir, { recursive: true, force: true }));
