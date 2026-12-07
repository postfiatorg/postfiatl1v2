'use strict';

const assert = require('assert');
const fs = require('fs');
const http = require('http');
const os = require('os');
const path = require('path');

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pft-sol-root-recipient-'));
const solTokenFile = path.join(root, 'sol-token.txt');
const SOL_TOKEN = 'test-solana-relay-token-32-bytes-minimum';
const WALLET_TOKEN = 'test-wallet-proxy-token-32-bytes-minimum';
fs.writeFileSync(solTokenFile, `${SOL_TOKEN}\n`, { mode: 0o600 });

const ROOT_RECIPIENT = `pf${'ab'.repeat(32)}`;
const LEGACY_RECIPIENT = `pf${'33'.repeat(20)}`;
const forwarded = [];

const fakeSolRelay = http.createServer((req, res) => {
    const parsed = new URL(req.url, 'http://127.0.0.1');
    forwarded.push({
        method: req.method,
        pathname: parsed.pathname,
        recipient: parsed.searchParams.get('recipient'),
        auth: req.headers.authorization,
    });
    const recipient = parsed.searchParams.get('recipient') || '';
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({
        ok: true,
        recipient,
        jobs: [{
            job_id: `0x${'cd'.repeat(32)}`,
            route_id: 'solana-mainnet-usdc-v1',
            status: 'accepted',
            created_at_unix: 1700000000,
            request: { pftl_recipient: recipient },
        }],
    }));
});

function request(port, pathAndQuery) {
    return new Promise((resolve, reject) => {
        const req = http.request({
            hostname: '127.0.0.1',
            port,
            path: pathAndQuery,
            method: 'GET',
            headers: {
                Origin: 'http://localhost:5173',
                Authorization: `Bearer ${WALLET_TOKEN}`,
            },
        }, (res) => {
            let body = '';
            res.on('data', (chunk) => { body += chunk; });
            res.on('end', () => resolve({ status: res.statusCode, body: JSON.parse(body) }));
        });
        req.on('error', reject);
        req.end();
    });
}

(async () => {
    await new Promise((resolve) => fakeSolRelay.listen(0, '127.0.0.1', resolve));
    const relayPort = fakeSolRelay.address().port;

    process.env.WALLET_PROXY_API_TOKEN = WALLET_TOKEN;
    process.env.TRUSTLESS_BRIDGE_JOB_ROOT = root;
    process.env.TRUSTLESS_BRIDGE_ROUTES_JSON = '[]';
    process.env.PFT_SOL_RELAY_URL = `http://127.0.0.1:${relayPort}`;
    process.env.PFT_SOL_RELAY_TOKEN_FILE = solTokenFile;
    process.env.PFT_SOL_RELAY_ROUTE_ID = 'solana-mainnet-usdc-v1';

    const { server } = require('./server');
    await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
    const proxyPort = server.address().port;

    try {
        // 1. Canonical 32-byte (pf + 64 hex) root recipient returns 200 and forwards once.
        const rootRes = await request(proxyPort, `/api/bridge/jobs?recipient=${ROOT_RECIPIENT}`);
        assert.strictEqual(rootRes.status, 200, JSON.stringify(rootRes.body));
        assert.strictEqual(rootRes.body.recipient, ROOT_RECIPIENT);
        assert.strictEqual(rootRes.body.jobs.length, 1);
        assert.strictEqual(rootRes.body.jobs[0].request.pftl_recipient, ROOT_RECIPIENT);
        assert.strictEqual(forwarded.length, 1);
        assert.strictEqual(forwarded[0].recipient, ROOT_RECIPIENT);
        assert.strictEqual(forwarded[0].auth, `Bearer ${SOL_TOKEN}`);

        // 2. Legacy 20-byte (pf + 40 hex) recipient returns 200 and forwards cleanly.
        const legacyRes = await request(proxyPort, `/api/bridge/jobs?recipient=${LEGACY_RECIPIENT}`);
        assert.strictEqual(legacyRes.status, 200, JSON.stringify(legacyRes.body));
        assert.strictEqual(legacyRes.body.recipient, LEGACY_RECIPIENT);
        assert.strictEqual(forwarded.length, 2);

        // 3. Malformed recipients return HTTP 400 invalid_bridge_recipient and do NOT forward.
        const beforeBad = forwarded.length;
        for (const bad of [
            `pf${'ab'.repeat(31)}`,
            `pf${'ab'.repeat(33)}`,
            `pf${'zz'.repeat(32)}`,
            `0x${'ab'.repeat(32)}`,
            'not-a-recipient',
        ]) {
            const badRes = await request(proxyPort, `/api/bridge/jobs?recipient=${encodeURIComponent(bad)}`);
            assert.strictEqual(badRes.status, 400, `${bad}: ${JSON.stringify(badRes.body)}`);
            assert.strictEqual(badRes.body.code, 'invalid_bridge_recipient');
        }
        assert.strictEqual(forwarded.length, beforeBad, 'malformed recipients must never forward to solana relay');
    } finally {
        await new Promise((resolve) => server.close(resolve));
        await new Promise((resolve) => fakeSolRelay.close(resolve));
        fs.rmSync(root, { recursive: true, force: true });
    }
})().catch((err) => {
    console.error(err);
    process.exit(1);
});
