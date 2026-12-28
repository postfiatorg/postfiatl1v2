import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import {
  formatPftAtoms,
  normalizeQuoteForWasm,
  parsePftToAtoms,
  parseRpcJson,
  stringifyRpcJson,
} from './units.js';
import { assertTransferQuoteMatchesIntent } from './tx-builder.js';

test('extension formats 100B PFT and sub-atom boundaries as 6-decimal PFT via BigInt', () => {
  assert.equal(formatPftAtoms(100_000_000_000_000_000n), '100,000,000,000');
  assert.equal(formatPftAtoms('100000000000000000'), '100,000,000,000');
  assert.equal(formatPftAtoms(99_999_999_999_999_999n), '99,999,999,999.999999');
  assert.equal(formatPftAtoms('99999999999999999'), '99,999,999,999.999999');
  assert.equal(formatPftAtoms(1_500_000), '1.5');
  assert.equal(formatPftAtoms(1), '0.000001');
  assert.equal(formatPftAtoms(0), '0');
});

test('extension parses decimal PFT inputs into exact BigInt atoms', () => {
  assert.equal(parsePftToAtoms('100000000000'), 100_000_000_000_000_000n);
  assert.equal(parsePftToAtoms('99999999999.999999'), 99_999_999_999_999_999n);
  assert.equal(parsePftToAtoms('0.000001'), 1n);
  assert.equal(parsePftToAtoms('0'), 0n);
  assert.equal(parsePftToAtoms('-1'), 0n);
  assert.equal(parsePftToAtoms('abc'), 0n);
});

test('extension JSON and quote matching stay exact above Number.MAX_SAFE_INTEGER', () => {
  const raw = '{"ok":true,"result":{"from":"pf-a","to":"pf-b","amount":99999999999999999,"sender_balance":100000000000000000,"minimum_fee":1}}';
  const parsed = parseRpcJson(raw);
  assert.equal(parsed.result.amount, '99999999999999999');
  assert.equal(parsed.result.sender_balance, '100000000000000000');
  assert.doesNotThrow(() => {
    assertTransferQuoteMatchesIntent(parsed.result, 'pf-a', 'pf-b', 99_999_999_999_999_999n);
  });
  const wasmJson = stringifyRpcJson(normalizeQuoteForWasm(parsed.result));
  assert.match(wasmJson, /"amount":99999999999999999/);
  assert.match(wasmJson, /"sender_balance":100000000000000000/);
});

test('extension popup formats balances and send quotes via BigInt unit helpers', () => {
  const popup = readFileSync(new URL('../popup/popup.js', import.meta.url), 'utf8');
  assert.match(popup, /from '\.\.\/lib\/units\.js'/);
  assert.match(popup, /formatPftAtoms\(bal\)/);
  assert.match(popup, /parsePftToAtoms\(document\.getElementById\('sendAmount'\)\.value\)/);
  assert.doesNotMatch(popup, /bal\.toLocaleString\(\)/);
});

test('native input refuses rounding, exponents, grouping and overflow', () => {
  for (const value of ['0.0000005', '1e2', '1,23', '1,000', '+1', '18446744073709.551616']) {
    assert.equal(parsePftToAtoms(value), 0n, value);
  }
});

test('incomplete decimal is refused', () => assert.equal(parsePftToAtoms('1.'), 0n));
