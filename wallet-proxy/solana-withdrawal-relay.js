'use strict';

const fs = require('fs');

// The relay only accepts a finalized burn ID. The chain supplies the amount and destination.
function solanaWithdrawalRelay() {
    const base = process.env.PFT_SOL_WITHDRAW_URL;
    const tokenFile = process.env.PFT_SOL_WITHDRAW_TOKEN_FILE;
    const unavailable = { status: 503, body: { ready: false, code: 'solana_withdrawals_unavailable' } };
    return async function forward(action, scope, burn) {
        if (action !== 'readiness') {
            if (!scope?.operator) return { status: 403, body: { code: 'proxy_forbidden' } };
            if (typeof burn !== 'string' || !/^[a-f0-9]{96}$/.test(burn)) {
                return { status: 400, body: { code: 'invalid_burn_tx_id' } };
            }
        }
        if (!base || !tokenFile) return unavailable;
        try {
            const url = new URL(base);
            if (url.protocol !== 'http:' || url.hostname !== 'localhost' || !url.port) return unavailable;
            const token = fs.readFileSync(tokenFile, 'utf8').trim();
            if (!token) return unavailable;
            const suffix = action === 'readiness' ? '/readiness' : action === 'status' ? '/' + burn : '';
            const response = await fetch(new URL('/solana/withdrawals' + suffix, url), {
                method: action === 'submit' ? 'POST' : 'GET',
                headers: { 'Content-Type': 'application/json', Authorization: 'Bearer ' + token },
                body: action === 'submit' ? JSON.stringify({ burn_tx_id: burn }) : undefined,
                redirect: 'error', signal: AbortSignal.timeout(5000),
            });
            const body = await response.json();
            if (action === 'readiness') {
                return response.ok && body.ready === true ? { status: 200, body: { ready: true } } : unavailable;
            }
            return { status: response.status, body };
        } catch {
            return unavailable;
        }
    };
}

module.exports = { solanaWithdrawalRelay };
