'use strict';
require('./isolated-test-home');

const assert = require('node:assert/strict');
const { solanaWithdrawalRelay } = require('./solana-withdrawal-relay');
const burn = 'ab'.repeat(48);
const operator = { operator: true };

(async () => {
    delete process.env.PFT_SOL_WITHDRAW_URL;
    assert.equal((await solanaWithdrawalRelay()('readiness')).status, 503);
    process.env.PFT_SOL_WITHDRAW_URL = 'http://localhost:12345';
    process.env.PFT_SOL_WITHDRAW_TOKEN_FILE = __filename;
    const relay = solanaWithdrawalRelay();
    assert.equal((await relay('submit', {}, burn)).status, 403);
    assert.equal((await relay('status', {}, burn)).status, 403);
    assert.equal((await relay('submit', operator, 'bad')).status, 400);
    const calls = [];
    global.fetch = async (url, opts) => {
        calls.push([url.pathname, opts.method, opts.body]);
        assert.equal(opts.redirect, 'error');
        return { ok: true, status: 200, json: async () => ({ ready: true, internal: 'private' }) };
    };
    assert.deepEqual((await relay('readiness')).body, { ready: true });
    await relay('submit', operator, burn);
    await relay('status', operator, burn);
    assert.deepEqual(calls, [
        ['/solana/withdrawals/readiness', 'GET', undefined],
        ['/solana/withdrawals', 'POST', JSON.stringify({ burn_tx_id: burn })],
        ['/solana/withdrawals/' + burn, 'GET', undefined],
    ]);
    console.log('Solana withdrawal relay tests passed');
})().catch(err => { console.error(err); process.exitCode = 1; });
