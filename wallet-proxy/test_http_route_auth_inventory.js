'use strict';
require('./isolated-test-home');

// Every HTTP route needs an explicit grant even for authenticated clients.

const assert = require('assert');
const fs = require('fs');
const path = require('path');

process.env.WALLET_PROXY_API_TOKEN = 'test-only-wallet-proxy-token-32-bytes-minimum';
const { httpRequestRequiresAuth, httpPolicy } = require('./authorization');

const publicReadOnlyPosts = new Set([
  '/api/shielded-nav-swap/quote',
  '/api/shielded-nav-swap/preflight',
  '/api/navswap/planner-inputs',
  '/api/navswap/quotes',
  '/api/navswap/readiness',
  '/api/navswap/actions/prepare',
  '/api/navswap/actions/prepare-batch',
]);

const source = fs.readFileSync(
  path.join(__dirname, 'navswap-persistence-http.js'),
  'utf8',
);
const postRoutes = [...source.matchAll(/req\.method === 'POST' && url\.pathname === '([^']+)'/g)]
  .map((match) => match[1]);

for (const [, method, pathname] of source.matchAll(/req\.method === '(GET|POST)' && url\.pathname === '([^']+)'/g)) {
  assert.strictEqual(httpPolicy(method, pathname).handler, 'api', method + ' ' + pathname);
}
assert(postRoutes.length > 0, 'HTTP POST route inventory unexpectedly empty');
assert.strictEqual(new Set(postRoutes).size, postRoutes.length, 'duplicate HTTP POST handler');
for (const route of postRoutes) {
  assert.strictEqual(
    httpRequestRequiresAuth('POST', route),
    !publicReadOnlyPosts.has(route),
    `incorrect HTTP POST authorization classification for ${route}`,
  );
}
for (const route of publicReadOnlyPosts) {
  assert(postRoutes.includes(route), `stale public read-only POST exception ${route}`);
}
assert.strictEqual(httpRequestRequiresAuth('POST', '/api/future-unclassified-write'), true);
assert.strictEqual(httpRequestRequiresAuth('GET', '/api/future-unclassified-write'), true);
assert.strictEqual(httpRequestRequiresAuth('GET', '/api/bridge/jobs'), true);
assert.strictEqual(httpRequestRequiresAuth('GET', '/api/bridge/withdrawals'), true);
assert.strictEqual(httpRequestRequiresAuth('GET', '/api/navcoin/pftl-a666-ethereum-wA666-usdc-v1/export-jobs'), true);
assert.strictEqual(httpRequestRequiresAuth('GET', '/api/navcoin/pftl-a666-ethereum-wA666-usdc-v1/return-jobs'), true);
assert.strictEqual(httpRequestRequiresAuth('GET', '/api/a666-roundtrip/status'), true);
assert.strictEqual(httpRequestRequiresAuth('GET', '/api/bridge/jobs/0xabc'), true);
assert.strictEqual(httpRequestRequiresAuth('GET', '/api/pftl-private-swap/readiness'), true);
assert.strictEqual(httpRequestRequiresAuth('GET', '/api/pftl-private-swap/jobs/a666-browser-issue-01'), true);

console.log(`HTTP POST authorization inventory passed (${postRoutes.length} routes)`);
