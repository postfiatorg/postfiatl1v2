import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { build } from 'vite';
import { fenceFixture } from './fastpay-fence.fixture.test.mjs';

let browser, script;
const fixture = fenceFixture();
const accepted = 'accepted by validators, on its way';

before(async () => {
  const root = fileURLToPath(new URL('../../', import.meta.url));
  const bundle = await build({
    root, configFile: false, logLevel: 'error', define: { 'process.env.NODE_ENV': '"production"' },
    build: { write: false, lib: { entry: 'src/main.jsx', name: 'Fixture', formats: ['iife'] } },
    plugins: [{
      name: 'fastpay-home', enforce: 'pre',
      // Exercise the dormant payment form only in the send-flow fixtures.
      transform(code, id) {
        if (id.endsWith('/components/Send.jsx')) return code.replace('const fastpayEnabled = false;', 'const fastpayEnabled = window.form;');
      },
      load(id) {
        if (id.endsWith('/lib/wasm-loader.js')) return 'export function getWasm() { throw Error("missing test signer"); }';
        if (!id.endsWith('/src/main.jsx')) return;
        return `
          import React from 'react';
          import { createRoot } from 'react-dom/client';
          import WalletHome from './components/WalletHome.jsx';
          import Send from './components/Send.jsx';
          import { TxBuilder } from './lib/tx-builder.js';
          import { loadFastPayRecoveries, saveFastPayRecovery } from './lib/fastpay-recovery-store.js';
          const { certificate, signed_order, committee, proof, scenario } = window.fixture;
          const { order } = certificate;
          const owner = 'owner';
          const screen = location.pathname.slice(1);
          window.form = ['first', 'refusal', 'quota'].includes(scenario);
          window.records = () => loadFastPayRecoveries(localStorage, owner);
          if (!window.form && !window.records().length) {
            saveFastPayRecovery(localStorage, owner, ['order', 'errors'].includes(scenario) ? { signed_order } : { certificate });
          }
          window.tip = 100;
          window.checks = [];
          window.filings = [];
          window.reads = 0;
          window.prove = false;
          const known = { id: order.inputs[0].id, version: 1, value: 9000000, asset: 'PFT' };
          const free = { id: 'available', version: 2, value: 3000000, asset: 'PFT' };
          const rpc = {
            account: async () => ({ ok: true, result: { balance: 20000000 } }),
            ownedObjects: async () => ({ ok: true, result: { objects: [known, free], truncated: false } }),
            validators: async () => ({ ok: true, result: committee.validators }),
            status: async () => {
              window.reads++;
              if (['errors', 'window-errors'].includes(scenario) && window.reads < 3) throw Error('offline');
              return { ok: true, result: { block_height: window.tip } };
            },
            fastpayRecoveryCommittee: async () => ({ ok: true, result: { committee, height: window.tip } }),
            ownedFenceStatus: async () => window.prove ? proof : { ok: true, result: { answers: [] } },
            ownedRecoveryCapabilities: async () => ({ ok: true, result: {
              schema: 'postfiat-fastpay-recovery-capabilities-v1', domain: order.domain, committee_epoch: 7,
              quorum: 3, validator_count: 4, current_height: window.tip,
              policy: { schema: 'postfiat-fastpay-recovery-policy-v1', activation_height: 1, max_validity_blocks: 10, max_recovery_blocks: 10 },
            } }),
            ownedRecoveryStatus: async () => ({ ok: true, result: { status: scenario === 'order' ? 'confirmed' : 'open_or_unknown' } }),
            ownedSignV3: async (_, validator_id) => scenario === 'refusal'
              ? { ok: false, error: { message: 'RPC method not allowed' } }
              : { ok: true, result: { validator_id, signature_hex: 'vote' } },
            submitFastlanePrimary: async () => { window.filings.push(window.tip); throw Error('offline'); },
            ownedApplyV3: async () => {
              if (scenario === 'window-errors') throw Error('offline');
              if (['expired', 'retired', 'cancelled'].includes(scenario)) return { ok: false, error: { status: scenario } };
              if (['first', 'finalized', 'quota'].includes(scenario)) return { ok: true, result: {
                certificate_final: true, apply_acknowledgements: committee.validators.map(({validator_id}) => ({
                  schema: 'postfiat-fastpay-apply-ack-v1', domain: order.domain, validator_id,
                  committee_epoch: 7, lock_id: order.recovery.lock_id, certificate_digest: 'digest',
                  order_digest: 'order', terminal_state_digest: 'terminal', signature_hex: 'signed',
                })),
              } };
              if (scenario === 'delivery-errors' && window.checks.length < 3) throw Error('offline');
              return { ok: true, result: { status: scenario === 'confirmed' ? scenario : 'pending' } };
            },
          };
          const txBuilder = new TxBuilder(rpc, () => ({
            wallet_fastpay_transfer_lock_id: () => order.recovery.lock_id,
            wallet_sign_owned_transfer_v3: (_, raw) => ({ order: JSON.parse(raw), owner_pubkey_hex: owner, owner_signature_hex: 'sig' }),
            wallet_fastpay_transfer_certificate_digest: () => 'digest',
            wallet_verify_fastpay_apply_ack: () => true,
          }));
          const recover = txBuilder.recoverFastPay.bind(txBuilder);
          txBuilder.recoverFastPay = async (pending, options) => {
            window.checks.push({ tip: window.tip, cancel: !!options?.cancel });
            return recover(pending, options);
          };
          if (scenario === 'full') Storage.prototype.setItem = () => { throw Error('storage full'); };
          if (scenario === 'quota') Storage.prototype.setItem = () => { throw new DOMException('quota', 'QuotaExceededError'); };
          const Screen = screen === 'send' ? Send : WalletHome;
          createRoot(document.body).render(<Screen markets={[]} rpc={rpc} txBuilder={txBuilder}
            address="fixture" publicKeyHex={owner} backupJson="fixture" onToast={() => {}}
            initialSource={window.form ? 'fastpay' : 'account'} chainCapabilities={{ read_only: false, owned_lane_enabled: true }} />);
        `;
      },
    }],
  });
  script = bundle[0].output.find(chunk => chunk.type === 'chunk').code;
  browser = await chromium.launch();
});
after(async () => browser?.close());

async function open(t, screen, scenario) {
  const page = await browser.newPage();
  t.after(() => page.close());
  page.setDefaultTimeout(2500);
  await page.clock.install();
  await page.route('**/*', route => route.fulfill({ contentType: 'text/html', body: '<body></body>' }));
  await page.goto('http://localhost/' + screen);
  const { committee, certificate, signed_order, response, answer } = fixture;
  const proof = response([1, 2, 3].map(i => answer(i, scenario === 'cancelled' ? 'cancelled' : 'confirmed')));
  await page.evaluate(data => { window.fixture = data; }, { committee, certificate, signed_order, proof, scenario });
  await page.addScriptTag({ content: script });
  await page.locator('.pf-page').waitFor();
  return page;
}

for (const scenario of ['confirmed', 'cancelled', 'order', 'full']) {
  test(`W3 ${scenario} requires a signed quorum before settlement or removal`, async t => {
    const page = await open(t, 'home', scenario);
    await page.clock.runFor(2400);
    assert.equal(await page.evaluate(() => window.records().length), 1);
    assert.match(await page.locator('body').innerText(), /FastPay recovery pending/);
    await page.evaluate(() => { window.prove = true; window.tip++; });
    await page.clock.runFor(2300);
    const label = scenario === 'cancelled' ? 'cancelled' : 'final';
    await page.getByText('FastPay recovery ' + label, { exact: true }).waitFor();
    assert.equal(await page.evaluate(() => window.records().length), scenario === 'full' ? 1 : 0);
    if (scenario === 'full') assert.match(await page.locator('body').innerText(), /could not clear/i);
    await page.clock.runFor(6000);
    assert.equal(await page.evaluate(() => window.checks.length), 2);
  });
}

for (const scenario of ['expired', 'retired']) {
  test(`W3 ${scenario} keeps the lock, explains the risk and offers cancellation`, async t => {
    const page = await open(t, 'home', scenario);
    await page.clock.runFor(2400);
    assert.equal(await page.evaluate(() => window.records().length), 1);
    assert.match(await page.locator('body').innerText(), /proxy stopped working on this certificate.*coin may still be locked/i);
    await page.getByRole('button', { name: /request cancellation/i }).click();
    assert.deepEqual(await page.evaluate(() => window.checks.map(c => c.cancel)), [false, true]);
    await page.getByText(/Check again at height 120/).waitFor();
    assert.equal(await page.evaluate(() => window.records().length), 1);
  });
}

test('W3 accepted by validators stays saved on Send through another block', async t => {
  const page = await open(t, 'send', 'finalized');
  await page.clock.runFor(2500);
  await page.getByText('FastPay recovery ' + accepted, { exact: true }).waitFor();
  await page.evaluate(() => window.tip++);
  await page.clock.runFor(2500);
  assert.doesNotMatch(await page.locator('body').innerText(), /FastPay recovery final/);
  assert.equal(await page.evaluate(() => window.records().length), 1);
});

for (const screen of ['home', 'send']) {
  test(`W3 ${screen} omits the pending coin from available FastPay balance`, async t => {
    const page = await open(t, screen, 'pending');
    await page.getByText('Available FastPay', { exact: true }).waitFor();
    await page.getByText('3 PFT', { exact: true }).waitFor();
    assert.doesNotMatch(await page.locator('body').innerText(), /12 PFT/);
  });
}

test('W3 polls a saved lock once per new height, ignoring repeated and older tips', async t => {
  const page = await open(t, 'home', 'pending');
  await page.clock.runFor(7200);
  await page.evaluate(() => { window.tip = 99; });
  await page.clock.runFor(2400);
  await page.evaluate(() => { window.tip = 101; });
  await page.clock.runFor(5200);
  assert.deepEqual(await page.evaluate(() => window.checks.map(c => c.tip)), [100, 101]);
});

test('W3 height errors without a certificate back off exponentially until progress resumes', async t => {
  const page = await open(t, 'home', 'errors');
  await page.clock.runFor(5500);
  assert.equal(await page.evaluate(() => window.reads), 1);
  await page.clock.runFor(7700);
  assert.equal(await page.evaluate(() => window.reads), 2);
  await page.clock.runFor(1300);
  await page.evaluate(() => window.tip++);
  await page.clock.runFor(2200);
  assert.deepEqual(await page.evaluate(() => window.checks.map(c => c.tip)), [100, 101]);
});

test('A1 repeated height and delivery errors still allow filing every block from expiry to close', async t => {
  const page = await open(t, 'home', 'window-errors');
  await page.clock.runFor(4100); // Two failed height reads before expiry.
  for (let tip = 109; tip <= 121; tip++) {
    await page.evaluate(height => { window.tip = height; }, tip);
    await page.clock.runFor(2000);
  }
  // The failure at close (120) may back off again.
  assert.deepEqual(await page.evaluate(() => window.filings), [110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120]);
});

test('W3 failed delivery checks back off until progress resumes', async t => {
  const page = await open(t, 'home', 'delivery-errors');
  for (const [advance, expected] of [[5500, 1], [7700, 2], [1300, 3], [2200, 4]]) {
    await page.clock.runFor(advance);
    assert.equal(await page.evaluate(() => window.checks.length), expected);
    await page.evaluate(() => window.tip++);
  }
});

for (const scenario of ['first', 'refusal', 'quota']) {
  test(`W3 Send ${scenario} preserves an accepted certificate or offers a normal payment`, async t => {
    const page = await open(t, 'send', scenario);
    await page.getByPlaceholder('0', { exact: true }).fill('1');
    await page.getByPlaceholder('pf… or public key hex').fill('ab'.repeat(64));
    await page.getByRole('button', { name: 'Review send' }).click();
    await page.getByRole('button', { name: 'Confirm and Sign' }).click();
    if (scenario === 'quota') {
      await page.getByText(/browser storage is full.*keep this tab open/i).waitFor();
      await page.getByText('FastPay recovery ' + accepted, { exact: true }).waitFor();
      await page.getByText('3 PFT', { exact: true }).first().waitFor();
      assert.equal(await page.evaluate(() => window.records().length), 0);
    } else if (scenario === 'first') {
      await page.getByText('FastPay recovery ' + accepted, { exact: true }).waitFor();
      assert.equal(await page.evaluate(() => window.records()[0].pending.certificate.votes.length), 3);
      await page.getByText('3 PFT', { exact: true }).first().waitFor();
      const savedFixture = await page.evaluate(() => window.fixture);
      await page.reload();
      await page.evaluate(data => { window.fixture = data; }, savedFixture);
      await page.addScriptTag({ content: script });
      await page.getByText('FastPay recovery ' + accepted, { exact: true }).waitFor();
      assert.equal(await page.evaluate(() => window.records().length), 1);
    } else {
      await page.getByText(/Nothing was sent and no coin is locked/).waitFor();
      await page.getByRole('button', { name: /normal payment/i }).click();
      await page.getByText('Account balance', { exact: true }).waitFor();
      assert.equal(await page.evaluate(() => window.records().length), 0);
      assert.doesNotMatch(await page.locator('body').innerText(), /FastPay recovery/);
    }
  });
}
