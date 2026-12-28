import assert from 'node:assert/strict';
import test from 'node:test';
import { snapshotQuote, walletApi } from './reviewed-signing.js';

for (const kind of ['owned_transfer', 'unwrap']) {
  test(`FastPay ${kind} keeps the proxy's durable_enqueue hint out of strict WASM capabilities`, () => {
    const domain = { chain_id: 'test', genesis_hash: 'a'.repeat(96), protocol_version: 1 };
    const capabilities = { domain, committee_epoch: 7 };
    const quote = snapshotQuote({
      ...domain, kind, domain, to: 'recipient', amount: 5, fee: 1,
      recoveryCapabilities: { ...capabilities, durable_enqueue: true },
    });
    const order = { domain, fee: 1, ...(kind === 'unwrap'
      ? { to_address: quote.to, amount: 5 }
      : { outputs: [{ owner_pubkey_hex: quote.to, value: 5, asset: 'PFT' }] }) };
    const sign = (_, json, caps) => {
      assert.deepEqual(JSON.parse(json), order);
      assert.deepEqual(JSON.parse(caps), capabilities);
      return 'signed';
    };
    const api = walletApi({ wallet_sign_owned_transfer_v3: sign, wallet_sign_owned_unwrap_v3: sign }, domain);
    assert.equal(api.signReviewed('fixture', kind, quote, { order, capabilities: quote.recoveryCapabilities }), 'signed');
    assert.equal(quote.recoveryCapabilities.durable_enqueue, true);
  });
}

for (const code of ['fastpay_recovery_confirmed', 'fastpay_recovery_cancelled']) {
  test(`a matching unsigned ${code} receipt cannot establish a decision`, async () => {
    const { hasAcceptedReceipt } = await import('./reviewed-signing.js');
    assert.equal(hasAcceptedReceipt('decision', { accepted: true, code, tx_id: 'id' }, 'id'), false);
  });
}
