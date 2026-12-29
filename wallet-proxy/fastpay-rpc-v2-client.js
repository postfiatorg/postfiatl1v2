'use strict';

const { observe } = require('./fastpay-traffic');

// Mirrors crates/node/src/fastpay_rpc_v2.rs. Only the upstream hop changes.
const fs = require('node:fs');
const tls = require('node:tls');
const { isIP } = require('node:net');
const { parseJsonWithBigInts } = require('./json-exact');
const utf8 = new TextDecoder('utf-8', { fatal: true });
const ERROR_MESSAGE_FIELD = 3;
const TRANSPORT_DETAIL_BYTES = 1024;
const INTERNAL_PATH = /^\/| [`'"]\/| \/(?:home|var|tmp)\/|[a-zA-Z]:\\/;

function varint(value) {
  if (!(typeof value === 'bigint' || Number.isSafeInteger(value)) || value < 0 || value > 0xffffffffffffffffn) {
    throw Error('invalid protobuf u64');
  }
  let n = BigInt(value);
  const out = [];
  while (n > 127n) {
    out.push(Number(n & 127n) | 128);
    n >>= 7n;
  }
  return Buffer.from([...out, Number(n)]);
}

function raw(value, width) {
  if (typeof value !== 'string' || !/^(?:[0-9a-fA-F]{2})+$/.test(value)
      || (width && value.length !== width * 2)) throw Error('invalid FastPay hex');
  return Buffer.from(value, 'hex');
}

function field(tag, value) {
  if (typeof value === 'string') value = Buffer.from(value);
  if (!Buffer.isBuffer(value)) {
    return value === 0 || value === 0n ? Buffer.alloc(0) : Buffer.concat([varint(tag * 8), varint(value)]);
  }
  return value.length ? Buffer.concat([varint(tag * 8 + 2), varint(value.length), value]) : value;
}

function signedOrder({ order: o, owner_pubkey_hex: owner, owner_signature_hex: signature }) {
  const d = o.domain, r = o.recovery;
  return Buffer.concat([
    field(1, raw(owner)), field(2, raw(signature)),
    field(3, Buffer.concat([field(1, d.schema), field(2, d.chain_id), field(3, raw(d.genesis_hash, 48)),
      field(4, d.protocol_version), field(5, raw(d.registry_id, 48))])),
    field(4, Buffer.concat([field(1, r.schema), field(2, r.committee_epoch), field(3, r.valid_from_height),
      field(4, r.expires_at_height), field(5, r.recovery_closes_at_height), field(6, raw(r.lock_id, 48)),
      field(7, r.owner_key_epoch ?? 0)])),
    ...o.inputs.map(i => field(5, Buffer.concat([field(1, i.id), field(2, i.version)]))),
    ...o.outputs.map(x => field(6, Buffer.concat([
      x.owner_pubkey_hex.toLowerCase() === owner.toLowerCase() ? field(4, 1) : field(1, raw(x.owner_pubkey_hex)),
      field(2, x.value), field(3, x.asset)]))),
    field(7, o.fee), field(8, o.nonce),
    ...(o.memos ?? []).map(m => field(9, Buffer.concat([
      field(1, m.memo_type ?? ''), field(2, m.memo_format ?? ''), field(3, m.memo_data ?? '')]))),
  ]);
}

function encodeFrame(id, method, validator, data) {
  const root = data.owner_signature_hex?.length === 4627 * 2;
  if (![1, 2, 3].includes(method) || !validator || Buffer.byteLength(validator) > (root ? 255 : 128)) {
    throw Error('invalid FastPay target');
  }
  let payload;
  if (method === 1) payload = signedOrder(data);
  else {
    if (!data.votes.length || data.votes.length > (root ? 25 : 16)) throw Error('invalid vote count');
    payload = Buffer.concat([
      field(1, method === 2 ? raw(data.order.recovery.lock_id, 48) : signedOrder(data)),
      ...data.votes.map(v => field(2, Buffer.concat([
        field(1, v.validator_id), field(2, raw(v.signature_hex, root ? 4627 : 3309))]))),
    ]);
  }
  const body = Buffer.concat([field(1, id), field(2, method), field(3, validator), field(method + 3, payload)]);
  if (body.length > (root ? 131072 : 65536)) throw Error('FastPay frame too large');
  const header = Buffer.alloc(5);
  header[0] = 2;
  header.writeUInt32BE(body.length, 1);
  return Buffer.concat([header, body]);
}

// Server responses have only singular fields. Reject ambiguous or partial replies.
function fields(buf) {
  if (!Buffer.isBuffer(buf)) throw Error('missing FastPay message');
  let pos = 0;
  function read() {
    let n = 0n;
    for (let shift = 0n; shift <= 63n; shift += 7n) {
      if (pos === buf.length) throw Error('truncated varint');
      const byte = buf[pos++];
      if (shift === 63n && byte > 1) break;
      n |= BigInt(byte & 127) << shift;
      if (byte < 128) return n;
    }
    throw Error('varint overflow');
  }
  const out = new Map();
  while (pos < buf.length) {
    const tag = Number(read()), num = Math.floor(tag / 8);
    if (!num || num > 0x1fffffff || out.has(num)) throw Error('invalid protobuf field');
    if (tag % 8 === 0) out.set(num, read());
    else if (tag % 8 === 2) {
      const len = Number(read());
      if (len > buf.length - pos) throw Error('truncated protobuf field');
      out.set(num, buf.subarray(pos, pos + len));
      pos += len;
    } else throw Error('invalid wire type');
  }
  return {
    uint(i) {
      const n = out.get(i) ?? 0n;
      if (typeof n !== 'bigint') throw Error('expected integer');
      return n;
    },
    bytes(i) {
      const bytes = out.get(i);
      if (!Buffer.isBuffer(bytes)) throw Error('expected bytes');
      return bytes;
    },
    text(i) { return utf8.decode(this.bytes(i)); },
    optionalText(i) { return out.has(i) ? this.text(i) : ''; },
    hex(i, length = 48) {
      const b = this.bytes(i);
      if (b.length !== length) throw Error('invalid response length');
      return b.toString('hex');
    },
  };
}

function refusalMessage(msg, status) {
  const message = msg.optionalText(ERROR_MESSAGE_FIELD);
  if (!message) return 'FastPay v2 status ' + status;
  if (INTERNAL_PATH.test(message)) return 'request failed';
  if (Buffer.byteLength(message) <= TRANSPORT_DETAIL_BYTES) return message;
  const bytes = Buffer.alloc(TRANSPORT_DETAIL_BYTES);
  return bytes.toString('utf8', 0, bytes.write(message));
}

function decodeResponse(buf, id, method, validator, signatureBytes) {
  const msg = fields(buf);
  const status = Number(msg.uint(2));
  // Pre-dispatch failures (including rate limits) carry request_id = 0.
  if (msg.uint(1) !== BigInt(id) && !(status && msg.uint(1) === 0n)) throw Error('wrong FastPay response id');
  if (status) return { status, message: refusalMessage(msg, status) };
  const result = fields(msg.bytes(method === 1 ? 4 : 5));
  const validator_id = result.text(method === 1 ? 1 : 8);
  if (validator_id !== validator) throw Error('wrong FastPay validator');
  if (method === 1) return { status, result: { validator_id, signature_hex: result.hex(2, signatureBytes) } };
  const ack = { schema: result.text(1), validator_id, lock_id: result.hex(4), certificate_digest: result.hex(6) };
  if (result.uint(10) === 0n && ack.schema === 'postfiat-fastpay-held-effect-v1') {
    return { status, result: { ...ack, signed: false } };
  }
  if (result.uint(10) !== 1n || ack.schema !== 'postfiat-fastpay-apply-ack-v1') throw Error('unsigned ack');
  const d = fields(result.bytes(2));
  const epoch = Number(result.uint(3));
  if (!Number.isSafeInteger(epoch) || d.uint(4) > 0xffffffffn) throw Error('invalid ack domain');
  return { status, result: { ...ack, committee_epoch: epoch, order_digest: result.hex(5),
    terminal_state_digest: result.hex(7), signature_hex: result.hex(9, signatureBytes),
    domain: { schema: d.text(1), chain_id: d.text(2), genesis_hash: d.hex(3),
      protocol_version: Number(d.uint(4)), registry_id: d.hex(5) } } };
}

class Lane {
  constructor(options) { this.options = options; }

  connect() {
    if (this.socket && !this.socket.destroyed) return this.socket;
    const socket = this.socket = tls.connect(this.options);
    socket.setNoDelay(true);
    socket.setTimeout(5000, () => socket.destroy());
    socket.once('secureConnect', () => socket.setTimeout(0));
    socket.on('error', () => socket.destroy());
    socket.once('close', () => { if (this.socket === socket) this.socket = null; });
    return socket;
  }

  exchange(frame, timeout, request, code) {
    return new Promise((resolve, reject) => {
      if (timeout <= 0) return reject(Error('FastPay deadline'));
      const socket = this.connect();
      let done = false;
      let traffic;
      const finish = (error, data) => {
        if (done) return;
        done = true;
        traffic?.finish(!error);
        clearTimeout(timer);
        socket.removeListener('data', read);
        socket.removeListener('close', closed);
        if (error) reject(error);
        else resolve(data);
      };
      const timer = setTimeout(() => {
        finish(Error('FastPay deadline'));
        socket.destroy();
      }, timeout);
      const closed = () => finish(Error('FastPay TLS closed'));
      let size = 0, expected = 5;
      const header = Buffer.alloc(5);
      let buffer = header;
      function read(chunk) {
        traffic?.read(chunk);
        while (chunk.length) {
          const n = Math.min(expected - size, chunk.length);
          chunk.copy(buffer, size, 0, n);
          size += n;
          chunk = chunk.subarray(n);
          if (size !== expected) return;
          if (buffer === header) {
            expected = header.readUInt32BE(1);
            if (header[0] !== 2 || !expected || expected > 65536) return socket.destroy();
            buffer = Buffer.alloc(expected);
            size = 0;
          } else {
            if (chunk.length) return socket.destroy();
            return finish(null, buffer);
          }
        }
      }
      socket.once('close', closed);
      socket.on('data', read);
      socket.write(frame);
      traffic = observe(request, frame, code);
    });
  }
}

// Reserve a lane for the whole request, including an order-cache miss. Only
// admission can report saturation, so a JSON fallback never repeats a write.
class LanePool {
  constructor(options, limit, waitMs) {
    this.waitMs = waitMs;
    this.lanes = [new Lane(options), new Lane(options)];
    this.limit = limit;
    this.queue = [];
  }

  async run(deadline, send) {
    if (this.closed) throw Error('FastPay client closed');
    const remaining = deadline - performance.now();
    if (!(remaining > 0)) throw Error('FastPay deadline');
    let lane = this.lanes.find(l => !l.busy);
    const queued = !lane;
    const queueDeadline = Math.min(deadline, performance.now() + this.waitMs);
    if (lane) lane.busy = true;
    else {
      if (this.queue.length >= this.limit) {
        throw Object.assign(Error('FastPay v2 busy: queue full'), { code: 'FASTPAY_V2_BUSY' });
      }
      lane = await new Promise((resolve, reject) => {
        const waiter = { deadline: queueDeadline, resolve, reject };
        waiter.timer = setTimeout(() => {
          const index = this.queue.indexOf(waiter);
          if (index < 0) return;
          this.queue.splice(index, 1);
          reject(Error('FastPay deadline while queued'));
        }, queueDeadline - performance.now());
        this.queue.push(waiter);
      });
    }
    try {
      if (this.closed) throw Error('FastPay client closed');
      return await send(lane, queued ? queueDeadline : null);
    } finally {
      this.release(lane);
    }
  }

  release(lane) {
    while (this.queue.length) {
      const waiter = this.queue.shift();
      clearTimeout(waiter.timer);
      if (performance.now() < waiter.deadline) return waiter.resolve(lane);
      waiter.reject(Error('FastPay deadline while queued'));
    }
    lane.busy = false;
  }

  preconnect() {
    if (!this.closed) this.lanes[0].connect();
  }

  close() {
    this.closed = true;
    for (const waiter of this.queue.splice(0)) {
      clearTimeout(waiter.timer);
      waiter.reject(Error('FastPay client closed'));
    }
    for (const lane of this.lanes) lane.socket?.destroy();
  }
}

function createClient(fleet, env = process.env, read = fs.readFileSync) {
  if (!env.FASTPAY_RPC_V2_FLEET?.trim()) return null;
  const targets = new Map();
  const waitMs = Number(env.FASTPAY_RPC_V2_QUEUE_WAIT_MS ?? 5000);
  if (!Number.isSafeInteger(waitMs) || waitMs < 1 || waitMs > 10000) throw Error('invalid FASTPAY_RPC_V2_QUEUE_WAIT_MS');
  const limit = Number(env.FASTPAY_RPC_V2_QUEUE_LIMIT ?? 16);
  if (!Number.isSafeInteger(limit) || limit < 0 || limit > 1024) throw Error('invalid FASTPAY_RPC_V2_QUEUE_LIMIT');
  const { FASTPAY_RPC_V2_CA_FILE: ca, FASTPAY_RPC_V2_CERT_FILE: cert, FASTPAY_RPC_V2_KEY_FILE: key } = env;
  if (!!cert !== !!key) throw Error('FastPay mTLS requires certificate and key together');
  const options = { minVersion: 'TLSv1.3', maxVersion: 'TLSv1.3', rejectUnauthorized: true,
    ...(ca && { ca: read(ca) }), ...(cert && { cert: read(cert), key: read(key) }) };
  for (const entry of env.FASTPAY_RPC_V2_FLEET.split(',')) {
    const match = /^([^=,\s]+)=([\w.-]+):(\d+)$/.exec(entry.trim());
    if (!match || !fleet.some(e => e.validatorId === match[1]) || targets.has(match[1])
        || +match[3] < 1 || +match[3] > 65535) throw Error('invalid FASTPAY_RPC_V2_FLEET');
    const [, id, host, port] = match;
    const target = { ...options, host, port: Number(port), servername: isIP(host) ? undefined : host };
    targets.set(id, { vote: new LanePool(target, limit, waitMs), apply: new LanePool(target, limit, waitMs) });
  }
  let seq = 0n;
  return {
    has: id => targets.has(id),
    preconnect() {
      for (const { vote, apply } of targets.values()) {
        vote.preconnect();
        apply.preconnect();
      }
    },
    close() {
      for (const { vote, apply } of targets.values()) {
        vote.close();
        apply.close();
      }
    },
    async request(request, timeoutMs, voteGuard) {
      const { method, params, id } = request;
      const validator = params.validator_id;
      const sign = method === 'owned_sign_v3';
      if (!sign && method !== 'owned_apply_v3') throw Error('unsupported FastPay method');
      const pool = targets.get(validator)[sign ? 'vote' : 'apply'];
      const deadline = performance.now() + timeoutMs;
      const reply = await pool.run(deadline, async (lane, queueDeadline) => {
        const data = parseJsonWithBigInts(sign ? params.order_json : params.cert_json);
        async function send(code) {
          const requestId = ++seq;
          const frame = encodeFrame(requestId, code, validator, data);
          if (sign && queueDeadline !== null) {
            if (!voteGuard?.isConnected()) throw Error('FastPay wallet disconnected');
            const expiry = data.order.recovery.expires_at_height;
            const remaining = queueDeadline - performance.now();
            if (remaining <= 0) throw Error('FastPay deadline while queued');
            let timer;
            try {
              const height = await Promise.race([
                voteGuard.currentHeight(data.order.recovery.committee_epoch),
                new Promise((_, reject) => {
                  timer = setTimeout(() => reject(Error('FastPay deadline while queued')), remaining);
                }),
              ]);
              if (height == null || height >= BigInt(expiry)) throw Error('FastPay queued vote expired');
            } finally { clearTimeout(timer); }
            if (performance.now() >= queueDeadline) throw Error('FastPay deadline while queued');
            if (pool.closed || !voteGuard.isConnected()) throw Error('FastPay wallet disconnected');
          }
          const response = await lane.exchange(frame, deadline - performance.now(), request, code);
          return decodeResponse(response, requestId, code, validator, data.owner_signature_hex.length / 2);
        }
        const first = await send(sign ? 1 : 2);
        return !sign && first.status === 3 ? send(3) : first;
      });
      return { id, version: 'postfiat-local-rpc-v1', ok: !reply.status, result: reply.result ?? null, events: [],
        error: reply.status ? { code: method + '_failed', message: reply.message } : null };
    },
  };
}

module.exports = { createClient, encodeFrame, decodeResponse, field, fields };
