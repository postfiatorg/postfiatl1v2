import crypto from 'node:crypto';

import { chromium } from 'playwright';

const walletUrl = process.env.WALLET_WEB_URL || 'https://127.0.0.1:5173';
const browser = await chromium.launch({ headless: true });
const context = await browser.newContext({ ignoreHTTPSErrors: true, viewport: { width: 1440, height: 1100 } });
const page = await context.newPage();
page.setDefaultTimeout(30_000);
const browserErrors = [];
page.on('pageerror', error => browserErrors.push(error.message));

try {
  await page.goto(walletUrl, { waitUntil: 'networkidle' });
  await page.getByRole('button', { name: 'Create a new wallet', exact: true }).click();
  await page.locator('.pf-seed-display').waitFor();
  await page.locator('.pf-checkbox input').check();
  const passphrase = crypto.randomBytes(24).toString('base64url');
  await page.getByPlaceholder('Encryption passphrase (min 10 chars)').fill(passphrase);
  await page.getByPlaceholder('Confirm passphrase').fill(passphrase);
  await page.getByRole('button', { name: 'Create Wallet', exact: true }).click();

  const sidebar = page.locator('.pf-sidebar');
  await sidebar.getByRole('button', { name: /Trade/ }).waitFor({ state: 'visible' });
  if (await sidebar.getByText('A666 Market', { exact: true }).count()) {
    throw new Error('product navigation still exposes an A666-specific market');
  }
  await sidebar.getByRole('button', { name: /Trade/ }).click();

  const market = page.getByTestId('navcoin-market');
  await market.waitFor({ state: 'visible' });
  await market.getByRole('heading', { name: /Buy or redeem .* at verified NAV/ }).waitFor({ state: 'visible' });
  const selector = market.locator('#navcoin-market-select');
  const configuredMarkets = await selector.locator('option').count();
  if (configuredMarkets < 1) throw new Error('NAVCoin market registry is empty');
  if (await selector.inputValue() === 'a666') throw new Error('market selection is keyed by a product symbol instead of a route identity');

  await market.getByRole('button', { name: 'Redeem at NAV', exact: true }).click();
  await market.getByRole('button', { name: 'From MetaMask', exact: true }).waitFor({ state: 'visible' });
  if (!String(await market.getByRole('button', { name: 'From MetaMask', exact: true }).getAttribute('class')).includes('on')) {
    throw new Error('redemption did not default to MetaMask when native NAVCoin balance was insufficient');
  }
  await market.getByText(/Burn .* in MetaMask, wait for Ethereum confirmation/).waitFor({ state: 'visible' });
  await market.getByRole('button', { name: 'Connect MetaMask', exact: true }).first().waitFor({ state: 'visible' });
  await market.getByRole('button', { name: /Return & redeem/ }).waitFor({ state: 'visible' });

  await sidebar.getByRole('button', { name: /Assets/ }).click();
  await page.getByText('Verified NAV and trading actions appear only for active markets', { exact: false }).waitFor({ state: 'visible' });
  if (browserErrors.length) throw new Error(`browser errors: ${browserErrors.join(' | ')}`);

  process.stdout.write(`${JSON.stringify({
    ok: true,
    schema: 'postfiat.wallet.navcoin_market_registry_ux.v1',
    wallet_url: walletUrl,
    configured_markets: configuredMarkets,
  }, null, 2)}\n`);
} finally {
  await browser.close();
}
