'use strict';
require('./isolated-test-home');

const assert = require('node:assert/strict');
const { execFileSync } = require('node:child_process');
const { once } = require('node:events');
const net = require('node:net');
const tls = require('node:tls');
const fixture = require('./fixtures/fastpay-transfer');
const { createClient, encodeFrame, decodeResponse, field, fields } = require('./fastpay-rpc-v2-client');
const { create } = require('./rpc-routing');
const { boundedRead } = require('./admission');

const STATUS_INVALID_INPUT = 1;
const ERROR_MESSAGE_FIELD = 3;
const TRANSPORT_DETAIL_BYTES = 1024;
const TOO_EARLY = 'FastPay v3 transfer admission failed: NotYetValid';
const raw = v => Buffer.from(v, 'hex');
function responseBody(ack) {
  const d = ack.domain;
  const domain = Buffer.concat([field(1, d.schema), field(2, d.chain_id), field(3, raw(d.genesis_hash)),
    field(4, d.protocol_version), field(5, raw(d.registry_id))]);
  return Buffer.concat([field(1, ack.schema), field(2, domain), field(3, ack.committee_epoch),
    field(4, raw(ack.lock_id)), field(5, raw(ack.order_digest)), field(6, raw(ack.certificate_digest)),
    field(7, raw(ack.terminal_state_digest)), field(8, ack.validator_id), field(9, raw(ack.signature_hex)), field(10, 1)]);
}

async function main() {
  const { cert, votes, signed, acks } = await fixture(false);
  const sign = encodeFrame(1, 1, 'v0', signed);
  assert.equal(sign[0], 2);
  assert.equal(sign.readUInt32BE(1), sign.length - 5);
  assert.equal(sign.subarray(5, 13).toString('hex'), '080110011a027630');
  assert(sign.length < 8192);
  const fast = encodeFrame(2, 2, 'v0', cert);
  assert(fast.length > 16500 && fast.length < 17000);
  assert(!fast.includes(raw(cert.owner_pubkey_hex)));
  assert(fast.includes(raw(cert.order.recovery.lock_id)));
  assert(fast.includes(raw(votes[4].signature_hex)));
  assert(encodeFrame(3, 3, 'v0', cert).includes(sign.subarray(16)));
  assert.throws(() => encodeFrame(1, 1, 'v0', { ...signed, owner_signature_hex: 'zz' }));
  assert.throws(() => decodeResponse(Buffer.from([8, 2]), 1, 1, 'v0', 3309), /id/);
  assert.throws(() => fields(Buffer.from([10, 3, 1])), /truncated/);
  const large = await fixture(true, 25);
  assert.equal(large.quorum, 17);
  for (const method of [2, 3]) {
    const frame = encodeFrame(4, method, 'v0', large.cert);
    assert(frame.length > 65536 && frame.length <= 131077);
  }

  // Ephemeral loopback credentials only, generated and consumed in memory.
  const pem = execFileSync('openssl', ['req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '1',
    '-subj', '/CN=localhost', '-addext', 'subjectAltName=IP:127.0.0.1',
    '-keyout', '-', '-out', '-'], { stdio: ['ignore', 'pipe', 'ignore'] });
  const credentials = { cert: pem, key: pem, ca: pem };
  const codes = [];
  const expected = [];
  const logged = [];
  const originalLog = console.log;
  const previous = process.env.FASTPAY_TRAFFIC_LOG;
  delete process.env.FASTPAY_TRAFFIC_LOG;
  console.log = line => logged.push(JSON.parse(line));
  const unknownOrderCodes = [];
  const held = [];
  let holdVotes = false;
  let voteRefusal;
  const nextVote = async () => {
    const until = Date.now() + 2500;
    while (!held.length) {
      assert(Date.now() < until, 'expected a vote on a binary lane');
      await new Promise(resolve => setImmediate(resolve));
    }
    return held.shift();
  };
  const wrongOwner = { ...cert, owner_signature_hex: votes[0].signature_hex };
  let miss = true;
  const server = tls.createServer({ ...credentials, requestCert: true, rejectUnauthorized: true }, socket => {
    assert(socket.authorized);
    assert.equal(socket.getProtocol(), 'TLSv1.3');
    let buf = Buffer.alloc(0);
    socket.on('data', chunk => {
      buf = Buffer.concat([buf, chunk]);
      if (buf.length < 5 || buf.length < 5 + buf.readUInt32BE(1)) return;
      const body = fields(buf.subarray(5));
      const code = Number(body.uint(2));
      const upload = buf.length;
      let result;
      if (body.text(3) === 'v5') {
        // v5 never received a signing request. Reject the wrong signature on the full retry.
        unknownOrderCodes.push(code);
        const invalid = code === 3 && buf.equals(encodeFrame(body.uint(1), code, 'v5', wrongOwner));
        if (!invalid) assert(buf.equals(encodeFrame(body.uint(1), code, 'v5', cert)));
        result = code === 2 ? field(2, 3) : invalid ? field(2, STATUS_INVALID_INPUT) : field(5, responseBody(acks[5]));
      } else if (code === 1 && voteRefusal) {
        result = Buffer.concat([field(2, STATUS_INVALID_INPUT), field(ERROR_MESSAGE_FIELD, voteRefusal)]);
      } else {
        codes.push(code);
        assert(buf.equals(encodeFrame(body.uint(1), code, 'v0', code === 1 ? signed : cert)));
        const vote = Buffer.concat([field(1, 'v0'), field(2, raw(votes[0].signature_hex))]);
        result = code === 1 ? field(4, vote) : code === 2 && miss ? field(2, 3) : field(5, responseBody(acks[0]));
      }
      buf = Buffer.alloc(0);
      const response = Buffer.concat([field(1, body.uint(1)), result]);
      const header = Buffer.from([2, 0, 0, 0, 0]);
      header.writeUInt32BE(response.length, 1);
      expected.push([upload, header.length + response.length]);
      if (holdVotes && code === 1) {
        held.push({ answer: () => socket.write(Buffer.concat([header, response])), close: () => socket.destroy() });
        return;
      }
      socket.write(header.subarray(0, 2));
      setImmediate(() => socket.write(Buffer.concat([header.subarray(2), response])));
    });
  });
  let height = 5, connected = true;
  const legacy = net.createServer(socket => {
    let line = '';
    socket.on('data', chunk => {
      line += chunk;
      if (!line.endsWith('\n')) return;
      const request = JSON.parse(line);
      const result = request.method === 'status' ? { block_height: height, validator_id: 'v0' }
        : request.method === 'fastpay_recovery_committee' ? {
          schema: 'postfiat-fastpay-recovery-committee-v1', active: true,
          committee: { committee_epoch: 1, quorum: 1, validators: [{ validator_id: 'v0' }] },
        } : votes[1];
      const response = JSON.stringify(request.method === 'owned_sign_v3' && voteRefusal
        ? { id: request.id, ok: false, result: null, error: { code: 'owned_sign_v3_failed', message: voteRefusal } }
        : { id: request.id, ok: true, result }) + '\n';
      expected.push([Buffer.byteLength(line), Buffer.byteLength(response)]);
      socket.end(response);
    });
  });
  for (const listener of [server, legacy]) {
    listener.listen(0, '127.0.0.1');
    await once(listener, 'listening');
  }
  const fleet = [{ validatorId: 'v0' }, { validatorId: 'v1' }, { validatorId: 'v5' }];
  const endpoint = '127.0.0.1:' + server.address().port;
  const env = { FASTPAY_RPC_V2_FLEET: `v0=${endpoint},v5=${endpoint}`, FASTPAY_RPC_V2_QUEUE_LIMIT: '2', FASTPAY_RPC_V2_QUEUE_WAIT_MS: '500' };
  assert.equal(createClient(fleet, {}), null);
  assert.throws(() => createClient(fleet, { ...env, FASTPAY_RPC_V2_CERT_FILE: 'unpaired' }));
  const client = createClient(fleet, { ...env, FASTPAY_RPC_V2_CERT_FILE: 'cert',
    FASTPAY_RPC_V2_KEY_FILE: 'key', FASTPAY_RPC_V2_CA_FILE: 'ca' }, name => credentials[name]);
  assert.throws(() => createClient(fleet, { ...env, FASTPAY_RPC_V2_QUEUE_WAIT_MS: '0' }), /QUEUE_WAIT/);
  const router = create({ net, FASTPAY_FLEET_STATUS_CACHE_MS: 10000,
    RPC_FLEET: [{ validatorId: 'v0', host: '127.0.0.1', port: legacy.address().port }], fastpayV2: client, FINALITY_METHODS: new Set(), TCP_TIMEOUT_MS: 3000 });
  const send = (validator_id, certificate, timeout = 3000) => router.rpcTcpRequestLine('127.0.0.1', legacy.address().port, {
    id: 'test', method: certificate ? 'owned_apply_v3' : 'owned_sign_v3',
    params: { validator_id, ...(certificate
      ? { cert_json: JSON.stringify(certificate) }
      : { order_json: JSON.stringify(signed) }) },
  }, timeout, 'default', () => connected).then(JSON.parse);
  try {
    const untrusted = createClient(fleet, { ...env, FASTPAY_RPC_V2_CA_FILE: 'ca' }, () => pem);
    await assert.rejects(untrusted.request({ method: 'owned_sign_v3', params: { validator_id: 'v0',
      order_json: JSON.stringify(signed) } }, 2000));
    untrusted.close();
    assert.deepEqual((await send('v1')).result, votes[1]);
    assert.deepEqual(logged, []);
    expected.length = 0;
    process.env.FASTPAY_TRAFFIC_LOG = '1';
    assert.deepEqual((await send('v0')).result, votes[0]);
    assert.deepEqual((await send('v1')).result, votes[1]);
    assert.deepEqual((await send('v0', cert)).result, acks[0]);
    miss = false;
    assert.deepEqual((await send('v0', cert)).result, acks[0]);
    assert.deepEqual(codes, [1, 2, 3, 2]);
    assert.deepEqual(logged.map(r => [r.upload_bytes, r.download_bytes]), expected);
    assert.deepEqual(logged.map(r => r.code), [1, undefined, 2, 3, 2]);
    assert(logged.every(r => r.lock_id === signed.order.recovery.lock_id && r.exchanges === 1));

    voteRefusal = TOO_EARLY;
    const early = await send('v0');
    assert.equal(early.ok, false);
    assert.equal(early.result, null);
    assert.deepEqual(early.error, (await send('v1')).error);
    voteRefusal = 'Cannot open /var/lib/validator';
    assert.equal((await send('v0')).error.message, 'request failed');
    const prefix = 'x'.repeat(TRANSPORT_DETAIL_BYTES - 1);
    voteRefusal = prefix + 'é';
    assert.equal((await send('v0')).error.message, prefix);
    voteRefusal = null;

    assert(!cert.votes.some(vote => vote.validator_id === 'v5'));
    const refused = await send('v5', wrongOwner);
    assert.equal(refused.ok, false);
    assert.equal(refused.result, null);
    assert.equal(refused.error.message, 'FastPay v2 status 1');
    assert.deepEqual(unknownOrderCodes, [2, 3]);
    assert.deepEqual((await send('v5', cert)).result, acks[5]);
    assert.deepEqual((await send('v5', cert)).result, acks[5]);
    assert.deepEqual(unknownOrderCodes, [2, 3, 2, 3, 2, 3]);
    holdVotes = true;
    const first = send('v0'), second = send('v0');
    const one = await nextVote(), two = await nextVote();
    // A full vote pool has no effect on the same validator's apply pool.
    assert.deepEqual((await send('v0', cert)).result, acks[0]);
    const order = [];
    const queued = n => send('v0').then(reply => {
      assert.deepEqual(reply.result, votes[0]);
      order.push(n);
    });
    const third = queued(3);
    await assert.rejects(send('v0', null, 20), /deadline while queued/);
    const fourth = queued(4); // Takes the expired waiter's slot.
    const fallback = await boundedRead(1, () => send('v0'));
    assert.deepEqual(fallback.result, votes[1], 'only the overflow request goes to JSON');
    one.answer();
    (await nextVote()).answer();
    (await nextVote()).answer();
    await Promise.all([third, fourth]);
    assert.deepEqual(order, [3, 4]);
    two.answer();
    for (const reply of await Promise.all([first, second])) assert.deepEqual(reply.result, votes[0]);

    const burst = Promise.allSettled([send('v0'), send('v0'), send('v0')]);
    const broken = await nextVote(), other = await nextVote();
    broken.close();
    (await nextVote()).answer();
    other.answer();
    const results = await burst;
    assert.equal(results.filter(r => r.status === 'rejected').length, 1);
    assert.deepEqual(results[2].value.result, votes[0], 'close hands a reconnecting lane to the next waiter');

    const occupied = [send('v0'), send('v0')];
    const a = await nextVote(), b = await nextVote();
    const before = codes.length;
    await assert.rejects(send('v0'), /deadline while queued/);
    const expired = assert.rejects(send('v0'), /vote expired/);
    height = signed.order.recovery.expires_at_height;
    a.answer();
    await expired;
    height = 5;
    const refill = send('v0');
    const c = await nextVote();
    const disconnected = assert.rejects(send('v0'), /wallet disconnected/);
    connected = false;
    b.answer();
    await disconnected;
    c.answer();
    await Promise.all([...occupied, refill]);
    assert.equal(codes.length, before + 1, 'neither expired nor disconnected vote sent');
    connected = true;

    const stopped = Promise.allSettled([send('v0'), send('v0'), send('v0')]);
    await nextVote();
    await nextVote();
    router.stopUpstreamRpc();
    assert((await stopped).every(r => r.status === 'rejected' && /closed/.test(r.reason.message)));
    originalLog('PASS FastPay v2 framing, mTLS, traffic, FIFO, deadlines, overflow and close', sign.length, fast.length);
  } finally {
    console.log = originalLog;
    if (previous === undefined) delete process.env.FASTPAY_TRAFFIC_LOG;
    else process.env.FASTPAY_TRAFFIC_LOG = previous;
    router.stopUpstreamRpc();
    legacy.close();
    server.close();
  }
}

main().catch(e => { console.error(e.message?.slice(0, 200)); process.exit(1); });
