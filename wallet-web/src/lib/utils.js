import { formatNavcoinUnits, parseNavcoinUnits } from './navcoin-primary-route.js';

// Utility functions for address validation, formatting, etc.

// Only the canonical lowercase form is accepted: callers use the value as-is
// in signed transactions, and a mixed-case key is a different ledger account.
export function isValidAddress(addr) {
  if (typeof addr !== 'string') return false;
  if (!addr.startsWith('pf')) return false;
  const hex = addr.slice(2);
  if (hex.length !== 40) return false;
  return /^[0-9a-f]+$/.test(hex);
}

// 1 PFT = 1,000,000 atoms (PFTL_PRECISION)
const PFTL_PRECISION = 1_000_000n;
const PFTL_DECIMALS = 6;

// Fixed en-US grouping: the browser locale would change what the number reads
// as ("5.000" in de-DE), and the wrap Max/Half fills strip only ",".
export function formatBalance(raw) {
  if (raw === null || raw === undefined) return '0';
  const n = BigInt(raw);
  const sign = n < 0n ? '-' : '';
  const abs = n < 0n ? -n : n;
  const pft = abs / PFTL_PRECISION;
  const remainder = abs % PFTL_PRECISION;
  if (remainder === 0n) {
    return `${sign}${pft.toLocaleString('en-US')}`;
  }
  // Show fractional PFT (e.g. "1.5" for 1,500,000 atoms)
  const fracStr = remainder.toString().padStart(PFTL_DECIMALS, '0');
  const trimmed = fracStr.replace(/0+$/, '');
  return `${sign}${pft.toLocaleString('en-US')}.${trimmed}`;
}

// Amount fields take a plain decimal (no grouping, '.' as the decimal
// point), so a value a MAX button writes must not use the display format.
export function formatAmountInput(raw, decimals = 6) {
  const n = BigInt(raw ?? 0);
  const sign = n < 0n ? '-' : '';
  const abs = n < 0n ? -n : n;
  const scale = 10n ** BigInt(decimals);
  const fraction = decimals > 0
    ? (abs % scale).toString().padStart(decimals, '0').replace(/0+$/, '')
    : '';
  return fraction ? `${sign}${abs / scale}.${fraction}` : `${sign}${abs / scale}`;
}

export function validAssetPrecision(precision) {
  return Number.isInteger(precision) && precision >= 0 && precision <= 18;
}

export function formatAssetBalance(precision, raw) {
  if (!validAssetPrecision(precision)) return `${raw ?? 0} atoms`;
  return formatNavcoinUnits(raw ?? 0, precision);
}

export function parseIssuedAssetAmount(input, precision) {
  if (!validAssetPrecision(precision)) throw new Error('Asset precision is unavailable');
  const decimal = input.trim().replace(/^0+(?=\d)/, '').replace(/^\./, '0.');
  const atoms = parseNavcoinUnits(decimal, precision);
  if (atoms === null || atoms > 0xffff_ffff_ffff_ffffn) {
    throw new Error(`Enter a positive asset amount with at most ${precision} decimal places within the u64 range`);
  }
  return atoms;
}

// Parse a decimal PFT input (string, number, or bigint) into exact BigInt atoms
// using pure base-10 string arithmetic (no parseFloat/Math.round precision loss
// above Number.MAX_SAFE_INTEGER / 9.007B PFT). Returns null on invalid input.
export function parsePftToAtomsBigInt(pftValue, { allowZero = false, allowNegative = false } = {}) {
  if (pftValue === null || pftValue === undefined) return null;
  if (typeof pftValue === 'bigint') {
    if (pftValue < 0n && !allowNegative) return null;
    if (pftValue === 0n && !allowZero) return null;
    return pftValue * PFTL_PRECISION;
  }
  let rawText;
  if (typeof pftValue === 'number') {
    if (!Number.isFinite(pftValue)) return null;
    rawText = String(pftValue);
  } else if (typeof pftValue === 'string') {
    rawText = pftValue.trim();
  } else {
    return null;
  }
  if (!rawText) return null;

  let negative = false;
  if (rawText.startsWith('-')) {
    if (!allowNegative) return null;
    negative = true;
    rawText = rawText.slice(1);
  } else if (rawText.startsWith('+')) {
    rawText = rawText.slice(1);
  }

  const match = rawText.match(/^(?:(\d+)(?:\.(\d*))?|\.(\d+))(?:[eE]([+-]?\d+))?$/);
  if (!match) return null;

  const intPart = match[1] || '';
  const fracPart = match[2] || match[3] || '';
  const exp = match[4] ? Number.parseInt(match[4], 10) : 0;
  if (!Number.isSafeInteger(exp)) return null;

  const digits = intPart + fracPart;
  if (!digits || /^0+$/.test(digits)) {
    return allowZero ? 0n : null;
  }

  const atomPos = intPart.length + exp + PFTL_DECIMALS;
  let atoms;
  if (atomPos >= digits.length) {
    if (atomPos - digits.length > 30) return null;
    atoms = BigInt(digits + '0'.repeat(atomPos - digits.length));
  } else if (atomPos >= 0) {
    const wholeAtoms = digits.slice(0, atomPos) || '0';
    const roundDigit = digits[atomPos];
    atoms = BigInt(wholeAtoms) + (roundDigit >= '5' ? 1n : 0n);
  } else {
    atoms = 0n;
  }

  if (atoms === 0n) {
    return allowZero ? 0n : null;
  }
  return negative ? -atoms : atoms;
}

// Convert PFT (human-readable) to exact BigInt atoms for RPC submission.
export function pftToAtoms(pftValue) {
  return parsePftToAtomsBigInt(pftValue) ?? 0n;
}

// Convert atoms to an exact decimal PFT string (lossless up to full u64 / 100B+ PFT).
export function atomsToPft(raw) {
  if (raw === null || raw === undefined) return '0';
  return formatAmountInput(raw, PFTL_DECIMALS);
}

export function copyToClipboard(text) {
  navigator.clipboard.writeText(text).then(() => {
    showToast('Copied to clipboard');
  }).catch(() => {
    // Fallback
    const ta = document.createElement('textarea');
    ta.value = text;
    document.body.appendChild(ta);
    ta.select();
    document.execCommand('copy');
    document.body.removeChild(ta);
    showToast('Copied to clipboard');
  });
}

let toastTimer = null;
function showToast(msg) {
  let toast = document.getElementById('copy-toast');
  if (!toast) {
    toast = document.createElement('div');
    toast.id = 'copy-toast';
    toast.className = 'copy-toast';
    document.body.appendChild(toast);
  }
  toast.textContent = msg;
  toast.style.display = 'block';
  if (toastTimer) clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { toast.style.display = 'none'; }, 2000);
}

export function truncateMiddle(str, len = 12) {
  if (str.length <= len * 2) return str;
  return str.slice(0, len) + '...' + str.slice(-len);
}

export function shortenAssetId(assetId) {
  if (!assetId || assetId.length < 20) return assetId;
  return assetId.slice(0, 8) + '...' + assetId.slice(-8);
}

// Current governed asset IDs on the WAN devnet.
export const PFUSDC_ASSET_ID = '02c46a36eb0da3516b4d8affea8f4028ad3f36825a3e8f0e009ea9dbbbcfb3c233f6830bd5221fe2717fb6a1a7005d7b';
const buildEnv = import.meta.env || {};
const processEnv = typeof process !== 'undefined' ? process.env || {} : {};

function chainEnv(name) {
  return processEnv[name] || buildEnv[`VITE_${name}`] || buildEnv[name] || '';
}

// Public wallet defaults must match the chain domain served by the WAN devnet.
// A wallet backup is domain-bound: signing fails closed when its chain_id does
// not exactly match the fee quote. Deployments for any other network must set
// VITE_POSTFIAT_CHAIN_ID and VITE_POSTFIAT_GENESIS_HASH explicitly.
export const CHAIN_ID = chainEnv('POSTFIAT_CHAIN_ID') || 'postfiat-wan-devnet-2';
export const GENESIS_HASH = chainEnv('POSTFIAT_GENESIS_HASH') || 'ce22ca8c932da0998b484483a09647138a30e0bf44408dd49a8d6d452787ad25521aff3ed334da07e150a7233a3e90a9';
export const LEGACY_CHAIN_IDS = Object.freeze(['postfiat-wan-devnet']);
export const PROTOCOL_VERSION = 1;
export const ACCOUNT_INDEX = 0;

// EVM chain constants for MetaMask bridge
export const ETH_MAINNET_CHAIN_ID = 1;
export const ETH_MAINNET_USDC = '0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48';
// Browser-safe Ethereum RPC path, proxied through the local wallet server.
export const ETH_MAINNET_RPC_BROWSER = '/eth-rpc';
