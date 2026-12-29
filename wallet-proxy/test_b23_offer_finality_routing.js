'use strict';
require('./isolated-test-home');

const assert = require('node:assert/strict');
const net = require('node:net');
const WebSocket = require('ws');

const TOKEN = 'b23-offer-finality-routing-token-32-bytes-min';
const ORIGIN = 'http://localhost:5173';

async function main() {
  const received = [];
  const upstream = net.createServer((socket) => {
    socket.setEncoding('utf8');
    let buffer = '';
    socket.on('data', (chunk) => {
      buffer += chunk;
      let idx;
      while ((idx = buffer.indexOf('\n')) >= 0) {
        const request = JSON.parse(buffer.slice(0, idx));
        buffer = buffer.slice(idx + 1);
        received.push(request);
        socket.write(JSON.stringify({
          version: 'postfiat-local-rpc-v1',
          id: request.id,
          ok: true,
          result: { accepted: true },
          error: null,
          events: [],
        }) + '\n');
      }
    });
  });
  await new Promise((resolve) => upstream.listen(0, '127.0.0.1', resolve));

  delete process.env.RPC_FLEET;
  delete process.env.LISTEN_HOST;
  process.env.RPC_HOST = '127.0.0.1';
  process.env.RPC_PORT = String(upstream.address().port);
  process.env.ALLOWED_ORIGINS = ORIGIN;
  process.env.WALLET_PROXY_API_TOKEN = TOKEN;
  process.env.NAVSWAP_IDEMPOTENCY_STORE_PATH = 'off';
  process.env.NAVSWAP_RUN_STORE_PATH = 'off';

  const {
    FINALITY_TCP_TIMEOUT_MS,
    closeUpstreamRpcConnections,
    isFinalityMethod,
    server,
  } = require('./server');

  const method = 'mempool_submit_signed_offer_transaction_finality';
  assert.equal(isFinalityMethod(method), true, 'offer finality must be recognized as a finality method');
  assert.equal(isFinalityMethod('mempool_submit_signed_offer_transaction'), false);
  assert.equal(FINALITY_TCP_TIMEOUT_MS, 120_000, 'finality submits must default to a 120s timeout');

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const proxyPort = server.address().port;
  try {
    const response = await new Promise((resolve, reject) => {
      const ws = new WebSocket(`ws://127.0.0.1:${proxyPort}`, {
        headers: { origin: ORIGIN },
      });
      ws.on('open', () => {
        ws.send(JSON.stringify({
          version: 'postfiat-local-rpc-v1',
          id: 'offer-finality-1',
          method,
          params: { signed_offer_transaction_json: '{"synthetic":true}' },
          proxy_auth_token: TOKEN,
        }));
      });
      ws.on('message', (raw) => {
        ws.close();
        resolve(JSON.parse(raw.toString('utf8')));
      });
      ws.on('error', reject);
    });

    assert.equal(response.ok, true);
    assert.equal(received.length, 1);
    assert.equal(received[0].method, method);
    assert.equal(received[0].params.signed_offer_transaction_json, '{"synthetic":true}');
    assert.deepEqual(Object.keys(received[0].params), ['signed_offer_transaction_json']);
    assert.equal(response.proxy_route, undefined);
    console.log('PASS: offer finality forwards directly without proxy readiness or view-change parameters');
  } finally {
    closeUpstreamRpcConnections();
    await new Promise((resolve) => server.close(resolve));
    await new Promise((resolve) => upstream.close(resolve));
  }
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
