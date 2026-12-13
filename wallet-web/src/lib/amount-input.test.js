import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import { parseNavcoinUnits } from './navcoin-primary-route.js';
import * as utils from './utils.js';

import { parseUsdcAtoms } from './evm.js';

function component(name) {
  return readFileSync(new URL(`../components/${name}`, import.meta.url), 'utf8');
}

test('MAX amounts are written as plain decimals the amount fields accept', () => {
  assert.equal(typeof utils.formatAmountInput, 'function', 'utils.js exports formatAmountInput');
  const cases = [
    [999_500_000n, '999.5'],
    [1_000_000_000n, '1000'],
    [1_234_500_000n, '1234.5'],
    [9_007_199_254_740_991n, '9007199254.740991'],
    [1n, '0.000001'],
  ];
  for (const [atoms, expected] of cases) {
    const field = utils.formatAmountInput(atoms, 6);
    assert.equal(field, expected);
    assert.equal(parseNavcoinUnits(field, 6), atoms, `NAV-coin field accepts ${field}`);
    assert.equal(parseUsdcAtoms(field), atoms, `withdraw field accepts ${field}`);
  }
  assert.equal(utils.formatAmountInput('1234500000', 6), '1234.5');
  assert.equal(utils.formatAmountInput(1_234_500n, 3), '1234.5');
  assert.equal(utils.formatAmountInput(1_000n, 0), '1000');
});

test('MAX amounts do not depend on the browser locale', () => {
  const script = [
    "const { formatAmountInput } = await import('./src/lib/utils.js');",
    "const { parseNavcoinUnits } = await import('./src/lib/navcoin-primary-route.js');",
    "const field = formatAmountInput(1234500000n, 6);",
    'process.stdout.write(`${field} ${parseNavcoinUnits(field, 6)}`);',
  ].join('\n');
  for (const locale of ['en_US.UTF-8', 'de_DE.UTF-8', 'fr_FR.UTF-8']) {
    const run = spawnSync(process.execPath, ['--input-type=module', '-e', script], {
      cwd: new URL('../../', import.meta.url),
      env: { ...process.env, LC_ALL: locale, LANG: locale },
      encoding: 'utf8',
    });
    assert.equal(run.status, 0, run.stderr);
    assert.equal(run.stdout, '1234.5 1234500000', locale);
  }
});

test('MAX buttons fill the amount field with formatAmountInput', () => {
  const navcoin = component('NavcoinPrimaryMarket.jsx');
  assert.match(navcoin, /setAmount\(formatAmountInput\(maximum, market\.decimals\)\)/);
  assert.doesNotMatch(navcoin, /setAmount\(formatNavcoinUnits\(/);
  const withdraw = component('BridgeWithdraw.jsx');
  assert.match(withdraw, /setAmount\(formatAmountInput\(maximum, 6\)\)/);
  assert.doesNotMatch(withdraw, /setAmount\(units\(/);
});

test('W4 issued balances use the asset precision', () => {
  assert.equal(utils.formatAssetBalance(2, 12345n), '123.45');
  assert.equal(utils.formatAssetBalance(0, 12345n), '12,345');
  assert.equal(utils.formatAssetBalance(18, 1n), '0.000000000000000001');
  assert.equal(utils.formatAssetBalance(undefined, 100n), '100 atoms');
});

test('issued sends use exact positive u64 amounts at the declared precision', () => {
  assert.equal(utils.parseIssuedAssetAmount('1', 2), 100n);
  assert.equal(utils.parseIssuedAssetAmount('.5', 2), 50n);
  assert.equal(utils.parseIssuedAssetAmount('01', 0), 1n);
  assert.equal(utils.parseIssuedAssetAmount('18.446744073709551615', 18), 2n ** 64n - 1n);
  for (const precision of [undefined, null, '2', -1, 19]) {
    assert.throws(() => utils.parseIssuedAssetAmount('1', precision), /precision/);
  }
  for (const amount of ['0', '0.001', '184467440737095516.16']) {
    assert.throws(() => utils.parseIssuedAssetAmount(amount, 2), /positive asset amount/);
  }
});

test('native send accepts only exact u64 decimal amounts and preserves the text field', () => {
  assert.equal(utils.pftToAtoms('01.000001'), 1_000_001n);
  assert.equal(utils.pftToAtoms('.5'), 500_000n);
  assert.equal(utils.pftToAtoms('9007199254.740993'), 9_007_199_254_740_993n);
  for (const value of ['0.0000005', '1.0000000', '1.2345675', '1e2', '1,23', '1,000', '-5', '+1', '18446744073709.551616']) {
    assert.equal(utils.pftToAtoms(value), 0n, value);
  }
  assert.equal(utils.pftToAtoms('18446744073709.551615'), 2n ** 64n - 1n);
  assert.match(component('Send.jsx'), /setAmt\(e.target.value\)/);
});

test('wrap and withdrawal fields also retain the text pasted for validation', () => {
  for (const name of ['WalletHome.jsx', 'BridgeWithdraw.jsx']) {
    assert.doesNotMatch(component(name), /set(?:WrapAmt|Amount)\(\w+\.target\.value\.replace/);
  }
});

test('Send checks the configured chain, genesis and protocol before review', () => {
  const domain = { chain_id: utils.CHAIN_ID, genesis_hash: utils.GENESIS_HASH, protocol_version: utils.PROTOCOL_VERSION };
  for (const change of [{ chain_id: 'other' }, { genesis_hash: '00'.repeat(48) }, { protocol_version: 2 }]) {
    assert.throws(() => utils.assertWalletNetwork({ ...domain, ...change }), /signing network/);
  }
  assert.doesNotThrow(() => utils.assertWalletNetwork(domain));
});

test('Ethereum deposit preserves the literal amount for validation', () => {
  assert.match(component('Bridge.jsx'), /setAmount\(event.target.value\)/);
});

test('native and issued amounts require digits after a decimal point', () => {
  assert.equal(utils.pftToAtoms('1.'), 0n);
  assert.throws(() => utils.parseIssuedAssetAmount('1.', 6), /asset amount/);
});

test('bridge, public NAV and private NAV reject incomplete and over-precision amounts', async () => {
  const { usdcToAtoms } = await import('./evm.js');
  const { parsePrivateNavcoinAmountAtoms } = await import('./pftl-private-primary.js');
  for (const input of ['1.', '1.0000001', '0.1.2', '1,23']) {
    assert.equal(parseNavcoinUnits(input, 6), null, input);
    assert.throws(() => parsePrivateNavcoinAmountAtoms(input));
    assert.throws(() => usdcToAtoms(input));
  }
  for (const name of ['Bridge.jsx', 'BridgeWithdraw.jsx']) {
    assert.match(component(name), /evm\.parseUsdcAtoms\(amount\)/);
  }
});
