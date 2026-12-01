import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import test from 'node:test';

import {
  CHAIN_ID,
  GENESIS_HASH,
  LEGACY_CHAIN_IDS,
  atomsToPft,
  formatAmountInput,
  formatBalance,
  pftToAtoms,
} from './utils.js';

test('public wallet defaults are bound to the live WAN devnet domain', () => {
  assert.equal(CHAIN_ID, 'postfiat-wan-devnet-2');
  assert.equal(
    GENESIS_HASH,
    'ce22ca8c932da0998b484483a09647138a30e0bf44408dd49a8d6d452787ad25521aff3ed334da07e150a7233a3e90a9',
  );
  assert.deepEqual(LEGACY_CHAIN_IDS, ['postfiat-wan-devnet']);
});

// formatBalance must not follow the browser locale: WalletHome's wrap/unwrap
// Max and Half fill `formatBalance(balance).replace(/,/g, '')` and parse it
// with pftToAtoms, so any other grouping separator changes the amount.
test('formatBalance groups with en-US separators in every locale', () => {
  const script = [
    "const { formatBalance, pftToAtoms } = await import('./src/lib/utils.js');",
    'const out = [5000000000n, 1234500000n, 999500000n].map((atoms) => {',
    '  const shown = formatBalance(atoms);',
    "  return `${shown}=${pftToAtoms(shown.replace(/,/g, ''))}`;",
    '});',
    "process.stdout.write(out.join(' '));",
  ].join('\n');
  for (const locale of ['en_US.UTF-8', 'de_DE.UTF-8', 'fr_FR.UTF-8']) {
    const run = spawnSync(process.execPath, ['--input-type=module', '-e', script], {
      cwd: new URL('../../', import.meta.url),
      env: { ...process.env, LC_ALL: locale, LANG: locale },
      encoding: 'utf8',
    });
    assert.equal(run.status, 0, run.stderr);
    assert.equal(run.stdout, '5,000=5000000000 1,234.5=1234500000 999.5=999500000', locale);
  }
});

test('100B PFT supply formatting and conversions are exact above Number.MAX_SAFE_INTEGER', () => {
  const fullSupply = 100_000_000_000_000_000n;
  const nearFullSupply = 99_999_999_999_999_999n;

  assert.equal(formatBalance(fullSupply), '100,000,000,000');
  assert.equal(formatBalance('100000000000000000'), '100,000,000,000');
  assert.equal(formatBalance(nearFullSupply), '99,999,999,999.999999');
  assert.equal(formatBalance('99999999999999999'), '99,999,999,999.999999');

  assert.equal(atomsToPft(fullSupply), '100000000000');
  assert.equal(atomsToPft('100000000000000000'), '100000000000');
  assert.equal(atomsToPft(nearFullSupply), '99999999999.999999');
  assert.equal(atomsToPft('99999999999999999'), '99999999999.999999');

  assert.equal(pftToAtoms('100000000000'), fullSupply);
  assert.equal(pftToAtoms('99999999999.999999'), nearFullSupply);
  assert.equal(pftToAtoms('0.000001'), 1n);
  assert.equal(pftToAtoms('0.0000005'), 1n);
  assert.equal(pftToAtoms('5e-8'), 0n);
  assert.equal(pftToAtoms('1e1000000000'), 0n);
  assert.equal(pftToAtoms('0'), 0n);
  assert.equal(pftToAtoms('-5'), 0n);
  assert.equal(pftToAtoms('not-a-number'), 0n);

  // BigInt halving used by WalletHome Half buttons stays exact at 100B PFT.
  assert.equal(formatAmountInput(fullSupply / 2n, 6), '50000000000');
  assert.equal(formatAmountInput(nearFullSupply / 2n, 6), '49999999999.999999');
  assert.equal(pftToAtoms(formatAmountInput(nearFullSupply, 6)), nearFullSupply);
});
