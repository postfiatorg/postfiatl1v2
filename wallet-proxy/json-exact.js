'use strict';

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

// Parse JSON preserving integer literals outside JS safe integer range as
// exact decimal strings (lossless for 100B PFT = 10^17 atoms and full u64).
function parseJsonPreservingUnsafeIntegers(text) {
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

const BIGINT_TAG_PREFIX = '__pftl_bigint__:';

function tagUnsafeJsonIntegers(text) {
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
                    out += `${text.slice(last, i)}"${BIGINT_TAG_PREFIX}${token}"`;
                    last = j;
                }
            }
            i = j - 1;
        }
    }
    return last === 0 ? text : out + text.slice(last);
}

// Parse JSON preserving unsafe integer literals as BigInt so they round-trip
// via stringifyJsonWithBigInts as exact unquoted JSON integers.
function parseJsonWithBigInts(text) {
    if (typeof text !== 'string') return text;
    if (HAS_JSON_PARSE_SOURCE) {
        return JSON.parse(text, (_key, val, ctx) => {
            if (
                typeof val === 'number'
                && typeof ctx?.source === 'string'
                && /^-?[0-9]+$/.test(ctx.source)
                && !Number.isSafeInteger(val)
            ) {
                return BigInt(ctx.source);
            }
            return val;
        });
    }
    const tagged = tagUnsafeJsonIntegers(text);
    if (tagged === text) return JSON.parse(text);
    return JSON.parse(tagged, (_key, val) => {
        if (typeof val === 'string' && val.startsWith(BIGINT_TAG_PREFIX)) {
            const digits = val.slice(BIGINT_TAG_PREFIX.length);
            if (/^-?[0-9]+$/.test(digits)) {
                return BigInt(digits);
            }
        }
        return val;
    });
}

function stringifyJsonWithBigInts(value) {
    if (typeof value === 'bigint') {
        return value.toString();
    }
    if (value === null || typeof value !== 'object') {
        return JSON.stringify(value);
    }
    if (typeof value.toJSON === 'function') {
        return stringifyJsonWithBigInts(value.toJSON());
    }
    if (Array.isArray(value)) {
        return `[${value.map((item) => (
            item === undefined || typeof item === 'function' || typeof item === 'symbol'
                ? 'null'
                : stringifyJsonWithBigInts(item)
        )).join(',')}]`;
    }
    const parts = [];
    for (const [key, entry] of Object.entries(value)) {
        if (entry === undefined || typeof entry === 'function' || typeof entry === 'symbol') {
            continue;
        }
        parts.push(`${JSON.stringify(key)}:${stringifyJsonWithBigInts(entry)}`);
    }
    return `{${parts.join(',')}}`;
}

module.exports = {
    parseJsonPreservingUnsafeIntegers,
    parseJsonWithBigInts,
    stringifyJsonWithBigInts,
};
