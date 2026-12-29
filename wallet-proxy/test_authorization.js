'use strict';
require('./isolated-test-home');

const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { startProxyFixture } = require('./proxy-test-fixture');
const { jobId } = require('./pfusdc-withdrawal-jobs');

const tokens = { alice: 'a'.repeat(32), bob: 'b'.repeat(48) };
const origin = 'https://wallet.example.test';
const env = {
    WALLET_PROXY_API_TOKEN: '', WALLET_PROXY_API_TOKENS_JSON: JSON.stringify(tokens),
    WALLET_PROXY_OPERATOR_PRINCIPAL: 'bob', ALLOWED_ORIGINS: origin,
    NAVSWAP_IDEMPOTENCY_STORE_PATH: 'off',
};
const root = fs.mkdtempSync(path.join(os.tmpdir(), 'wallet-auth-'));
const withdrawal = {
    asset_id: '11'.repeat(48), burn_tx_id: '22'.repeat(48), owner: 'pf' + '33'.repeat(20),
    ethereum_recipient: '0x' + '44'.repeat(20), amount_atoms: '1000',
};
const base = '/api/bridge/withdrawals';
const id = jobId(withdrawal);
const endpoint = base + '/' + id;

function testTokenComparison() {
    Object.assign(process.env, env);
    const { httpMutationAuthentication } = require('./server');
    const compare = crypto.timingSafeEqual;
    const comparisons = [];
    try {
        crypto.timingSafeEqual = (left, right) => {
            comparisons.push([left.length, right.length]);
            return compare(left, right);
        };
        for (const [token, expected] of [[tokens.alice, 'alice'], [tokens.bob, 'bob'], ['x', null], ['x'.repeat(32), null]]) {
            const result = httpMutationAuthentication({ headers: { authorization: 'Bearer ' + token } });
            assert.equal(result.principal, expected);
            assert.deepEqual(comparisons.splice(0), [[32, 32], [32, 32]]);
        }
    } finally {
        crypto.timingSafeEqual = compare;
    }
}

function fixtureFiles() {
    const write = (name, contents) => {
        const file = path.join(root, name);
        fs.writeFileSync(file, typeof contents === 'string' ? contents : JSON.stringify(contents), { mode: 0o700 });
        return file;
    };
    const vkey = '0x' + '55'.repeat(32);
    const worker = write('fixture.sh', '#!/bin/sh\nexit 1\n');
    return {
        ...env,
        PFUSDC_WITHDRAWAL_ENABLED: 'true', PFUSDC_ASSET_ID: withdrawal.asset_id,
        PFUSDC_WITHDRAWAL_JOB_ROOT: root, PFUSDC_WITHDRAWAL_SCRIPT: worker,
        PFUSDC_WITHDRAWAL_LOCAL_PROVER_BIN: worker, PFUSDC_WITHDRAWAL_EGRESS_ELF: worker,
        PFUSDC_WITHDRAWAL_CONFIG_FILE: write('config', { pfusdc_egress_program_vkey: vkey }),
        PFUSDC_WITHDRAWAL_QUALIFICATION_REPORT: write('qualification', {
            schema: 'postfiat.pfusdc.egress_proof_report.v1', program_vkey: vkey,
            proof_mode: 'groth16', proof_bytes: 356, public_values_bytes: 1486,
        }),
        NAVSWAP_RUN_STORE_PATH: write('runs', {
            run_id: 'run1', proxy_principal: 'alice', status: 'complete',
            message: 'alice-only', request: { wallet_address: withdrawal.owner },
        }),
    };
}

async function request(fixture, url, token, body, method = body ? 'POST' : 'GET') {
    const res = await fetch('http://127.0.0.1:' + fixture.port + url, {
        headers: { origin, ...(token && { authorization: 'Bearer ' + token }) },
        method, body: JSON.stringify(body), signal: AbortSignal.timeout(4000),
    });
    return { status: res.status, body: await res.json() };
}

async function main() {
    testTokenComparison();
    const config = fixtureFiles();
    const { alice, bob } = tokens;
    let fixture = await startProxyFixture({ env: config });
    try {
        for (const method of ['GET', 'POST', 'OPTIONS']) {
            assert.equal((await request(fixture, '/api/future', bob, undefined, method)).status, 404);
        }
        assert.equal((await request(fixture, '/api/bridge/readiness', alice, {})).status, 405);
        assert.equal((await request(fixture, '/api/private/v1/pq/submit', null, {})).status, 401);
        assert.equal((await request(fixture, '/api/a666-roundtrip/status', alice)).status, 403);
        assert.equal((await request(fixture, '/api/a666-roundtrip/start', alice, {})).status, 403);
        assert.equal((await request(fixture, base + '/readiness')).status, 200);
        for (const token of [null, 'wrong', alice.slice(1)]) {
            assert.equal((await request(fixture, endpoint, token)).status, 401);
            assert.equal((await request(fixture, base, token, withdrawal)).status, 401);
        }
        const created = await request(fixture, base, alice, withdrawal);
        assert.equal(created.status, 202);
        assert.equal(created.body.job_id, id);
        assert.equal(created.body.proxy_principal, undefined);
        const file = path.join(root, 'jobs', id, 'job.json');
        assert.equal(JSON.parse(fs.readFileSync(file)).proxy_principal, 'alice');
        await fixture.close();
        fs.writeFileSync(file, JSON.stringify({ ...JSON.parse(fs.readFileSync(file)), status: 'failed', attempts: 3 }));
        fixture = await startProxyFixture({ env: config });
        const before = fs.readFileSync(file, 'utf8');
        assert(!before.includes(alice));
        for (const [url, body] of [[endpoint], [endpoint + '/retry', {}], [base, withdrawal]]) {
            const denied = await request(fixture, url, bob, body);
            assert.equal(denied.status, 403, JSON.stringify(denied));
            assert.deepEqual(denied.body, { ok: false, code: 'proxy_forbidden', message: 'Forbidden' });
        }
        assert.equal(fs.readFileSync(file, 'utf8'), before);
        assert.equal((await request(fixture, endpoint, alice)).body.request.owner, withdrawal.owner);
        assert.equal((await request(fixture, base, alice, withdrawal)).body.idempotent_replay, true);
        const list = base + '?owner=' + withdrawal.owner;
        assert.deepEqual((await request(fixture, list, bob)).body.jobs, []);
        assert.equal((await request(fixture, list, alice)).body.jobs.length, 1);
        for (const suffix of ['', '/events', '/receipts', '/stream']) {
            const denied = await request(fixture, '/api/navswap/runs/run1' + suffix, bob);
            assert.equal(denied.status, 403, JSON.stringify(denied));
            assert(!JSON.stringify(denied.body).includes('alice-only'));
        }
        assert.equal((await request(fixture, '/api/navswap/runs/run1', alice)).body.message, 'alice-only');
        // Simulate a filesystem failure at creation. Never expose a path or errno.
        const other = { ...withdrawal, amount_atoms: '1001' };
        fs.writeFileSync(path.join(root, 'jobs', jobId(other)), 'blocked');
        const failure = await request(fixture, base, alice, other);
        assert(failure.status >= 400);
        assert(!JSON.stringify(failure.body).includes(root));
        assert(!JSON.stringify(failure.body).includes('EEXIST'));
    } finally {
        await fixture.close();
    }
}
main().finally(() => fs.rmSync(root, { recursive: true, force: true })).catch(error => {
    console.error(error);
    process.exitCode = 1;
});
