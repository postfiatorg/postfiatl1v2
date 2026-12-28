import assert from 'node:assert/strict';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { build } from 'vite';

// Mount the production screens with local RPC responses and a retained
// certificate. The experimental Send lane stays disabled.
test('W3 the wallet automatically rejoins delivery, keeps reveals pending and stops at each outcome', async t => {
  const root = fileURLToPath(new URL('../../', import.meta.url));
  const bundle = await build({
    root, configFile: false, logLevel: 'error', define: { 'process.env.NODE_ENV': '"production"' },
    build: { write: false, lib: { entry: 'src/main.jsx', name: 'Fixture', formats: ['iife'] } },
    plugins: [{
      name: 'fastpay-home', enforce: 'pre',
      load(id) {
        if (!id.endsWith('/src/main.jsx')) return;
        return `
          import React from 'react';
          import { createRoot } from 'react-dom/client';
          import WalletHome from './components/WalletHome.jsx';
          import Send from './components/Send.jsx';
          import { loadFastPayRecoveries, saveFastPayRecovery } from './lib/fastpay-recovery-store.js';
          const owner = 'owner';
          window.records = () => loadFastPayRecoveries(localStorage, owner);
          saveFastPayRecovery(localStorage, owner, {
            certificate: { owner_pubkey_hex: owner, order: { recovery: { lock_id: '1'.repeat(96) } } },
          });
          const rpc = {
            account: async () => ({ ok: true, result: { balance: 1 } }),
            ownedObjects: async () => ({ ok: true, result: { objects: [], truncated: false } }),
          };
          const screen = location.pathname.slice(1);
          if (screen === 'full') Storage.prototype.setItem = () => { throw new Error('storage full'); };
          window.checks = 0;
          const txBuilder = { recoverFastPay: async pending => {
            if (!pending.certificate) throw new Error('missing certificate');
            window.checks++;
            return { status: window.checks === 1 ? 'certificate_revealed' : location.hash.slice(1) };
          } };
          const Screen = screen === 'send' ? Send : WalletHome;
          createRoot(document.body).render(<Screen markets={[]} rpc={rpc} txBuilder={txBuilder}
            address="fixture" publicKeyHex={owner} chainCapabilities={{ read_only: false }} />);
        `;
      },
    }],
  });
  const browser = await chromium.launch();
  t.after(() => browser.close());
  for (const [screen, outcome] of [
    ['home', 'confirmed'], ['home', 'cancelled'], ['home', 'expired'], ['home', 'retired'],
    ['send', 'finalized'], ['full', 'confirmed'],
  ]) {
    const page = await browser.newPage();
    page.on('pageerror', e => console.error(e.message));
    await page.clock.install();
    await page.route('**/*', route => route.fulfill({ contentType: 'text/html', body: '<body></body>' }));
    await page.goto('http://localhost/' + screen + '#' + outcome);
    await page.addScriptTag({ content: bundle[0].output[0].code });
    await page.getByText(/FastPay recovery pending/i).waitFor({ timeout: 3000 });
    await page.clock.runFor(2500);
    assert.equal(await page.evaluate(() => window.checks), 1, 'replay without clicking');
    assert.match(await page.locator('body').innerText(), /FastPay recovery pending/i);
    assert.equal(await page.evaluate(() => window.records().length), 1);
    await page.clock.runFor(2500);
    const label = ['confirmed', 'finalized'].includes(outcome) ? 'final' : outcome;
    await page.getByText('FastPay recovery ' + label, { exact: true }).waitFor({ timeout: 3000 });
    assert.doesNotMatch(await page.locator('body').innerText(), /already finalized|recovery pending|failed/i);
    assert.equal(await page.evaluate(() => window.records().length), screen === 'full' ? 1 : 0);
    await page.clock.runFor(5000);
    assert.equal(await page.evaluate(() => window.checks), 2, 'terminal outcome stopped polling');
    await page.close();
  }
});
