'use strict';

const { AsyncLocalStorage } = require('node:async_hooks');

// Count total and anonymous occupancy separately so an authenticated client
// can use either share. Keep the hard ceiling even behind a shared NAT.
function createPool(total, perIp, reserve, reservePerIp) {
    const global = { active: 0, anonymous: 0 };
    const addresses = new Map();
    return (ip, authenticated) => {
        const local = addresses.get(ip) || { active: 0, anonymous: 0 };
        if (global.active >= total || local.active >= perIp) return null;
        if (!authenticated && (global.anonymous >= total - reserve
            || local.anonymous >= perIp - reservePerIp)) return null;
        addresses.set(ip, local);
        const change = delta => {
            for (const bucket of [global, local]) {
                bucket.active += delta;
                if (!authenticated) bucket.anonymous += delta;
            }
        };
        change(1);
        let released = false;
        return () => {
            if (released) return;
            released = true;
            change(-1);
            if (!local.active) addresses.delete(ip);
        };
    };
}

// Separate bounded anonymous and authenticated maps. Expire a whole minute
// at once so cycling addresses cannot force eviction of a live counter.
function minuteBudget(limit) {
    const entries = new Map();
    let window;
    return (key, cost = 1) => {
        const now = Math.floor(Date.now() / 60000);
        if (now !== window) {
            entries.clear();
            window = now;
        }
        if (!entries.has(key) && entries.size >= 16384) return false;
        const used = (entries.get(key) || 0) + cost;
        if (used > limit) return false;
        entries.set(key, used);
        return true;
    };
}

// Include concurrent branches, fallbacks and retries in the same read budget.
// Background reconciliation and signed submissions have their own lifecycles.
const fanout = new AsyncLocalStorage();
function boundedRead(limit, operation) {
    return fanout.run({ remaining: limit }, operation);
}
function takeUpstreamPermit() {
    const budget = fanout.getStore();
    return !budget || budget.remaining-- > 0;
}

module.exports = { createPool, minuteBudget, boundedRead, takeUpstreamPermit };
