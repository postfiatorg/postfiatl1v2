'use strict';

// Preserve attribution when the JSON vote is compressed, without changing its wire format.
const originalOrder = Symbol('originalOrder');

function observe(request, frame, code) {
    if (process.env.FASTPAY_TRAFFIC_LOG !== '1' ||
        !['owned_sign_v3', 'owned_apply_v3'].includes(request.method)) return;
    try {
        const { order_json, cert_json } = request.params;
        const lock_id = JSON.parse(request[originalOrder] ?? order_json ?? cert_json).order.recovery.lock_id;
        if (typeof lock_id !== 'string' || !/^[a-f0-9]{96}$/i.test(lock_id)) return;
        const row = { event: 'fastpay_traffic', lock_id, method: request.method,
            transport: code ? 'v2' : 'json', code, upload_bytes: Buffer.byteLength(frame), download_bytes: 0 };
        return {
            read(chunk) { row.download_bytes += chunk.length; },
            finish(answered) {
                try { console.log(JSON.stringify({ ...row, exchanges: Number(answered) })); }
                catch { /* Diagnostics cannot fail a payment. */ }
            },
        };
    } catch { return undefined; }
}

module.exports = { observe, originalOrder };
