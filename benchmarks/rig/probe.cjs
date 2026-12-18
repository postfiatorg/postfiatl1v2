// A measuring probe the rig loads into Node with --require. It changes nothing
// that is sent or received. It writes sizes, times, method names and validator
// names only: no address, no key and no request or reply text.
//
// PERF_RIG_PROBE_ROLE=proxy   one line for every request the proxy sends to a
//   validator's RPC port, when its reply line arrives:
//   {"k":"up","v":validator,"m":method,"t":sent, ms since 1970,"ms":time to
//    the reply,"out":request bytes,"in":reply bytes,"new":true on a new connection}
// PERF_RIG_PROBE_ROLE=client  one line for every write to the proxy's port:
//   {"k":"w","t":performance.now() in ms, the clock of the benchmark's trace,"n":bytes}
'use strict';
const fs = require('node:fs');
const net = require('node:net');
const path = require('node:path');

const out = process.env.PERF_RIG_PROBE_OUT;
const role = process.env.PERF_RIG_PROBE_ROLE;
if (out && (role === 'proxy' || role === 'client')) {
  let fd;
  let failed = false;
  const emit = row => {
    if (failed) return;
    try {
      if (fd === undefined) {
        fs.mkdirSync(path.dirname(out), { recursive: true, mode: 0o700 });
        fd = fs.openSync(out, 'a', 0o600);
      }
      fs.writeSync(fd, JSON.stringify(row) + '\n');
    } catch { failed = true; }  // a probe that cannot write must never break the program
  };
  const size = (chunk, encoding) => typeof chunk === 'string'
    ? Buffer.byteLength(chunk, typeof encoding === 'string' ? encoding : 'utf8')
    : chunk?.byteLength ?? 0;
  // validator name by RPC port; the rig gives every validator its own port
  const fleet = new Map();
  for (const entry of (process.env.RPC_FLEET || '').split(',')) {
    const [name, endpoint] = entry.split('=');
    const port = Number(endpoint?.slice(endpoint.lastIndexOf(':') + 1));
    if (name && Number.isInteger(port)) fleet.set(port, name);
  }
  const proxyPort = Number(process.env.PERF_RIG_PROBE_PORT);
  const state = new WeakMap();
  const write = net.Socket.prototype.write;
  const push = net.Socket.prototype.push;

  net.Socket.prototype.write = function (chunk, encoding, callback) {
    try {
      const bytes = size(chunk, encoding);
      if (role === 'client') {
        if (this.remotePort === proxyPort && bytes) emit({ k: 'w', t: performance.now(), n: bytes });
      } else if (bytes && fleet.has(this.remotePort)) {
        let s = state.get(this);
        const fresh = !s;
        if (!s) state.set(this, s = { queue: [], open: null });
        if (s.open) s.open.out += bytes;  // a request written in several pieces
        else {
          const head = typeof chunk === 'string' ? chunk.slice(0, 4096) : chunk.subarray(0, 4096).toString('latin1');
          const named = /"method":"([A-Za-z0-9_]{1,80})"/;
          const tail = typeof chunk === 'string' ? chunk.slice(-512) : chunk.subarray(-512).toString('latin1');
          const method = (named.exec(head) ?? named.exec(tail))?.[1] ?? 'unknown';
          s.open = { k: 'up', v: fleet.get(this.remotePort), m: method, t: Date.now(), at: performance.now(),
            out: bytes, in: 0, ...(fresh && { new: true }) };
        }
        const ended = typeof chunk === 'string' ? chunk.endsWith('\n') : chunk[chunk.length - 1] === 10;
        if (ended) { s.queue.push(s.open); s.open = null; }
      }
    } catch { /* never disturb the write */ }
    return write.apply(this, arguments);
  };

  if (role === 'proxy') {
    net.Socket.prototype.push = function (chunk) {
      try {
        const s = chunk && state.get(this);
        if (s) {
          let from = 0;
          for (;;) {
            const row = s.queue[0];
            if (!row) break;
            const end = chunk.indexOf(10, from);
            if (end < 0) { row.in += chunk.length - from; break; }
            row.in += end + 1 - from;
            from = end + 1;
            s.queue.shift();
            const { at, ...line } = row;
            emit({ ...line, ms: Math.round((performance.now() - at) * 10) / 10 });
          }
        }
      } catch { /* never disturb the read */ }
      return push.apply(this, arguments);
    };
  }
}
