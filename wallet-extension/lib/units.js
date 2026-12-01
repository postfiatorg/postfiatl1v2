// Exact BigInt PFT <-> atom formatting, parsing, and 64-bit JSON helpers
// for supplies up to and beyond 100 billion PFT (10^17 atoms > MAX_SAFE_INTEGER).

const PFTL_PRECISION = 1_000_000n;
const PFTL_DECIMALS = 6;
const MAX_UINT64 = 18_446_744_073_709_551_615n;

const HAS_JSON_PARSE_SOURCE = (() => {
  let supported = false;
  try {
    JSON.parse('1', (_key, val, ctx) => {
      supported = typeof ctx?.source === 'string';
      return val;
    });
  } catch (_) {
    supported = false;
  }
  return supported;
})();

function quoteUnsafeJsonIntegers(text) {
  if (!/[0-9]{16}/.test(text)) return text;
  let out = '';
  let last = 0;
  let inString = false;
  let escaped = false;
  const len = text.length;
  for (let i = 0; i < len; i += 1) {
    const ch = text.charCodeAt(i);
    if (inString) {
      if (escaped) {
        escaped = false;
      } else if (ch === 92) {
        escaped = true;
      } else if (ch === 34) {
        inString = false;
      }
      continue;
    }
    if (ch === 34) {
      inString = true;
      continue;
    }
    if (ch === 45 || (ch >= 48 && ch <= 57)) {
      let j = i;
      if (text.charCodeAt(j) === 45) j += 1;
      const digitStart = j;
      while (j < len) {
        const c = text.charCodeAt(j);
        if (c < 48 || c > 57) break;
        j += 1;
      }
      const digitEnd = j;
      let isFloat = false;
      if (j < len && text.charCodeAt(j) === 46) {
        isFloat = true;
        j += 1;
        while (j < len) {
          const c = text.charCodeAt(j);
          if (c < 48 || c > 57) break;
          j += 1;
        }
      }
      if (j < len && (text.charCodeAt(j) === 101 || text.charCodeAt(j) === 69)) {
        isFloat = true;
        j += 1;
        if (j < len && (text.charCodeAt(j) === 43 || text.charCodeAt(j) === 45)) {
          j += 1;
        }
        while (j < len) {
          const c = text.charCodeAt(j);
          if (c < 48 || c > 57) break;
          j += 1;
        }
      }
      if (!isFloat && digitEnd - digitStart >= 16) {
        const token = text.slice(i, j);
        if (!Number.isSafeInteger(Number(token))) {
          out += `${text.slice(last, i)}"${token}"`;
          last = j;
        }
      }
      i = j - 1;
    }
  }
  return last === 0 ? text : out + text.slice(last);
}

export function parseRpcJson(text) {
  if (typeof text !== 'string') return text;
  if (HAS_JSON_PARSE_SOURCE) {
    return JSON.parse(text, (_key, val, ctx) => {
      if (
        typeof val === 'number'
        && typeof ctx?.source === 'string'
        && /^-?[0-9]+$/.test(ctx.source)
        && !Number.isSafeInteger(val)
      ) {
        return ctx.source;
      }
      return val;
    });
  }
  return JSON.parse(quoteUnsafeJsonIntegers(text));
}

export function stringifyRpcJson(value) {
  if (typeof value === 'bigint') {
    return value.toString();
  }
  if (value === null || typeof value !== 'object') {
    return JSON.stringify(value);
  }
  if (typeof value.toJSON === 'function') {
    return stringifyRpcJson(value.toJSON());
  }
  if (Array.isArray(value)) {
    return `[${value.map(item => (item === undefined || typeof item === 'function' || typeof item === 'symbol' ? 'null' : stringifyRpcJson(item))).join(',')}]`;
  }
  const parts = [];
  for (const [key, entry] of Object.entries(value)) {
    if (entry === undefined || typeof entry === 'function' || typeof entry === 'symbol') {
      continue;
    }
    parts.push(`${JSON.stringify(key)}:${stringifyRpcJson(entry)}`);
  }
  return `{${parts.join(',')}}`;
}

export function formatPftAtoms(raw) {
  if (raw === null || raw === undefined) return '0';
  const n = BigInt(raw);
  const sign = n < 0n ? '-' : '';
  const abs = n < 0n ? -n : n;
  const whole = abs / PFTL_PRECISION;
  const remainder = abs % PFTL_PRECISION;
  if (remainder === 0n) {
    return `${sign}${whole.toLocaleString('en-US')}`;
  }
  const frac = remainder.toString().padStart(PFTL_DECIMALS, '0').replace(/0+$/, '');
  return `${sign}${whole.toLocaleString('en-US')}.${frac}`;
}

export function parsePftToAtoms(input) {
  if (input === null || input === undefined) return 0n;
  let text;
  if (typeof input === 'bigint') {
    if (input <= 0n) return 0n;
    const atoms = input * PFTL_PRECISION;
    return atoms <= MAX_UINT64 ? atoms : 0n;
  }
  if (typeof input === 'number') {
    if (!Number.isFinite(input) || input <= 0) return 0n;
    text = String(input);
  } else if (typeof input === 'string') {
    text = input.trim();
  } else {
    return 0n;
  }
  if (!text || text.startsWith('-')) return 0n;
  if (text.startsWith('+')) text = text.slice(1);
  const match = text.match(/^(?:(\d+)(?:\.(\d*))?|\.(\d+))(?:[eE]([+-]?\d+))?$/);
  if (!match) return 0n;
  const intPart = match[1] || '';
  const fracPart = match[2] || match[3] || '';
  const exp = match[4] ? Number.parseInt(match[4], 10) : 0;
  if (!Number.isSafeInteger(exp)) return 0n;
  const digits = intPart + fracPart;
  if (!digits || /^0+$/.test(digits)) return 0n;
  const atomPos = intPart.length + exp + PFTL_DECIMALS;
  let atoms;
  if (atomPos >= digits.length) {
    if (atomPos - digits.length > 30) return 0n;
    atoms = BigInt(digits + '0'.repeat(atomPos - digits.length));
  } else if (atomPos >= 0) {
    const wholeAtoms = digits.slice(0, atomPos) || '0';
    atoms = BigInt(wholeAtoms) + (digits[atomPos] >= '5' ? 1n : 0n);
  } else {
    atoms = 0n;
  }
  if (atoms <= 0n || atoms > MAX_UINT64) return 0n;
  return atoms;
}

const QUOTE_UINT64_FIELDS = new Set([
  'amount',
  'sequence',
  'sender_balance',
  'sender_sequence',
  'mempool_pending_for_sender',
  'base_transfer_fee',
  'state_expansion_fee',
  'minimum_fee',
  'account_reserve',
  'transfer_account_creation_fee',
  'transfer_fee_byte_quantum',
  'transfer_fee_per_quantum',
  'transfer_weight_bytes',
  'sender_balance_after_amount_and_fee',
  'recipient_balance_after_amount',
]);

export function parseExactUint64(value) {
  if (typeof value === 'bigint') {
    return value >= 0n && value <= MAX_UINT64 ? value : null;
  }
  if (typeof value === 'number') {
    return Number.isSafeInteger(value) && value >= 0 ? BigInt(value) : null;
  }
  if (typeof value === 'string' && /^(0|[1-9][0-9]*)$/.test(value)) {
    const parsed = BigInt(value);
    return parsed <= MAX_UINT64 ? parsed : null;
  }
  return null;
}

export function normalizeQuoteForWasm(quote) {
  if (!quote || typeof quote !== 'object') return quote;
  const normalized = { ...quote };
  for (const key of QUOTE_UINT64_FIELDS) {
    if (typeof normalized[key] === 'string') {
      const parsed = parseExactUint64(normalized[key]);
      if (parsed !== null) normalized[key] = parsed;
    }
  }
  return normalized;
}
