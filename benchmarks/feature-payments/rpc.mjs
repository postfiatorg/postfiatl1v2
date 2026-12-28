import { createRequire } from 'node:module';
import { randomUUID } from 'node:crypto';
import { recorder } from './timing.mjs';

// Use the wallet proxy's existing dependency for its required Origin header.
const WebSocket = createRequire(new URL('../../wallet-proxy/package.json', import.meta.url))('ws');
const VERSION = 'postfiat-local-rpc-v1';
const TASK_ORIGIN = 'https://tasknode.postfiat.org';
const READ_MS = 30_000;
const SUBMIT_MS = 180_000;

export class Failure extends Error {}

export function check(condition, message) {
  if (!condition) throw new Failure(message);
}

// This function also runs in Chromium. Only RPC frames cross the page boundary.
function session(socket) {
  return new Promise((resolve, reject) => {
    const waiting = new Map();
    const encoder = new TextEncoder();
    const timer = setTimeout(() => { socket.close(); reject(Error('connect')); }, 10_000);
    socket.onclose = socket.onerror = () => {
      clearTimeout(timer);
      reject(Error('connection'));
      for (const entry of waiting.values()) entry.fail();
    };
    socket.onmessage = ({ data }) => {
      try {
        const response = JSON.parse(data);
        waiting.get(response.id)?.done(response, data);
      } catch {
        socket.close();
      }
    };
    socket.onopen = () => {
      clearTimeout(timer);
      resolve({
        close() { socket.close(); },
        send(frame, timeout, traffic) {
          return new Promise((ok, fail) => {
            if (socket.readyState !== 1) return fail(Error('closed'));
            const finish = callback => value => {
              clearTimeout(deadline);
              waiting.delete(frame.id);
              callback(value);
            };
            const deadline = setTimeout(finish(fail), timeout);
            waiting.set(frame.id, {
              done(response, data) {
                if (traffic) {
                  traffic.download_bytes += encoder.encode(data).length;
                  traffic.exchanges++;
                }
                finish(ok)(response);
              },
              fail: finish(fail),
            });
            const text = JSON.stringify(frame);
            try {
              socket.send(text);
              if (traffic) traffic.upload_bytes += encoder.encode(text).length;
            } catch (error) {
              finish(fail)(error);
            }
          });
        },
      });
    };
  });
}

async function browser(port) {
  check(Number.isInteger(port) && port > 0 && port <= 65535, 'Invalid Chromium port');
  const local = '127.0.0.1:' + port;
  const list = await fetch('http://' + local + '/json/list', {
    redirect: 'error', signal: AbortSignal.timeout(5000),
  });
  const targets = (await list.json()).filter(t => t.type === 'page' && new URL(t.url).origin === TASK_ORIGIN);
  check(targets.length === 1, 'Expected one existing Task Node page');
  const url = new URL(targets[0].webSocketDebuggerUrl);
  check(url.protocol === 'ws:' && url.host === local && url.pathname.startsWith('/devtools/page/'),
    'Unexpected Chromium endpoint');
  const control = await session(new WebSocket(url));
  let id = 0;
  async function invoke(method, params, timeout = READ_MS) {
    const response = await control.send({ id: ++id, method, params: { ...params, awaitPromise: true } }, timeout);
    check(response.result?.result && !response.result.exceptionDetails, 'Browser RPC unavailable');
    return response.result.result;
  }
  try {
    const { objectId } = await invoke('Runtime.evaluate', {
      expression: 'location.origin === "' + TASK_ORIGIN + '" && (' + session.toString()
        + ')(new WebSocket("wss://tasknode.postfiat.org/api/l1/rpc"))',
    });
    check(objectId, 'Check the signed-in Task Node page');
    const call = (fn, values, timeout) => invoke('Runtime.callFunctionOn', {
      objectId, functionDeclaration: fn, arguments: values.map(value => ({ value })), returnByValue: true,
    }, timeout);
    return {
      async send(frame, timeout, traffic) {
        // Count on the wallet socket before Chromium re-encodes the reply for CDP.
        const { value } = await call(`async function(f,t,c) {
          try { return { reply: await this.send(f,t,c), traffic: c }; }
          catch { return { traffic: c }; }
        }`, [frame, timeout, traffic && { upload_bytes: 0, download_bytes: 0, exchanges: 0 }], timeout + 1000);
        if (traffic) {
          traffic.upload_bytes += value.traffic.upload_bytes;
          traffic.download_bytes += value.traffic.download_bytes;
          traffic.exchanges += value.traffic.exchanges;
        }
        if (!value.reply) throw Error('connection');
        return value.reply;
      },
      async close() {
        try { await call('function(){this.close()}', [], 2000); } finally { control.close(); }
      },
    };
  } catch (error) {
    control.close();
    throw error;
  }
}

async function direct(proxy) {
  const url = new URL(proxy);
  check(!url.username && !url.password && !url.search && (url.protocol === 'wss:' ||
    (url.protocol === 'ws:' && ['localhost', '127.0.0.1', '[::1]'].includes(url.hostname))),
  'Use wss or a loopback ws proxy without credentials');
  const token = process.env.WALLET_PROXY_API_TOKEN;
  return session(new WebSocket(url, {
    origin: process.env.WALLET_PROXY_ORIGIN || url.origin.replace(/^ws/, 'http'),
    headers: token ? { Authorization: 'Bearer ' + token } : {},
  }));
}

export async function connect({ proxy, port, trace, dryRun = false }) {
  check(Boolean(proxy) !== Boolean(port), 'Choose --proxy or --cdp-port');
  const socket = await (proxy ? direct(proxy) : browser(port)).catch(e => {
    throw e instanceof Failure ? e : new Failure('Cannot connect to wallet proxy or Chromium');
  });
  let calls;
  try {
    calls = recorder(trace);
  } catch {
    await socket.close();
    throw new Failure('Choose a new, writable --trace file outside the reserved run files');
  }
  return {
    async close() {
      try { await socket.close(); } finally {
        try { calls.close(); } catch { throw new Failure('Trace incomplete. Check the saved payment results.'); }
      }
    },
    async call(method, params = {}, timing) {
      const write = /^(mempool_|owned_(unwrap_)?(sign|apply)_)/.test(method);
      check(!dryRun || !write, 'Submission disabled');
      const id = randomUUID();
      const row = calls.start(method, params);
      if (timing) timing.start_ms = row.start_ms;
      let reply;
      try {
        reply = await socket.send({ version: VERSION, id, method, params }, write ? SUBMIT_MS : READ_MS, timing?.traffic);
      } catch {
        throw new Failure(method + ' lost its reply');
      } finally {
        calls.finish(row, reply);
        if (timing) Object.assign(timing, row);
      }
      const code = reply?.error?.code;
      check(reply?.id === id, 'Unexpected RPC response');
      if (reply.ok !== true) {
        const name = /^[a-z][a-z0-9_]{0,62}$/.test(code) ? code : 'unknown';
        const failure = new Failure(method + ' failed (' + name + ')');
        failure.code = name;
        failure.tooEarly = /\bNotYetValid\b/.test(reply.error?.message);
        throw failure;
      }
      return reply.result;
    },
  };
}
