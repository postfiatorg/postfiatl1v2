import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { CHAIN_ID } from '../../wallet-web/src/lib/utils.js';
import { displayAddress } from './address.js';
import { keystore } from './keystore.js';
import { RpcClient } from './rpc-client.js';
import * as wasm from '../wasm/postfiat_wallet_wasm.js';

// Drive the actual popup handlers with in-memory storage, DOM and RPC.
const bytes = await readFile(new URL('../wasm/postfiat_wallet_wasm_bg.wasm', import.meta.url));
const seed = '23'.repeat(32);
const pass = 'popup-test-passphrase';
const legacy = 'postfiat-wan-devnet';
wasm.initSync({ module: bytes });
const derived = chain => wasm.wallet_keygen(chain, seed, 0).address;
let stored, nodes, messages;
const element = id => nodes[id] ??= {
  value: '', textContent: '', classList: { add() {}, remove() {} },
  addEventListener(name, fn) { this[name] = fn; },
};
globalThis.document = { getElementById: element, createElement: () => ({ click() {} }) };
globalThis.chrome = {
  storage: { local: { get: async () => stored, set: async data => Object.assign(stored, data) } },
  runtime: { getURL: () => 'fixture', sendMessage: message => messages.push(message) },
};
globalThis.fetch = async () => ({ arrayBuffer: async () => bytes });
globalThis.alert = () => {};
globalThis.confirm = () => true;
RpcClient.prototype.account = async () => ({ ok: false });
RpcClient.prototype.status = async () => ({ ok: false });

async function popup(t) {
  stored = {};
  nodes = {};
  messages = [];
  await import('../popup/popup.js?test=' + encodeURIComponent(t.name));
  await new Promise(resolve => setImmediate(resolve));
}
async function importSeed() {
  element('createPassphrase').value = pass;
  element('importSeed').value = seed;
  await element('importBtn').click();
}
async function unlock() {
  element('unlockPass').value = pass;
  await element('unlockBtn').click();
}
async function importBackup(wallet) {
  await element('importBackupFile').change({ target: { files: [new Blob([JSON.stringify(wallet)])] } });
}

test('W1 offline seed import uses the same signing domain and address as the web wallet', async t => {
  await popup(t);
  await importSeed();
  assert.equal(stored.wallet_metadata.chainId, CHAIN_ID);
  assert.equal(stored.wallet_metadata.address, derived(CHAIN_ID));
});

test('W2 popup export and file import retain KDF parameters and unlock', async t => {
  await popup(t);
  await importSeed();
  let exported;
  t.mock.method(URL, 'createObjectURL', blob => { exported = blob; return 'blob:fixture'; });
  await element('exportBackupBtn').click();
  const wallet = JSON.parse(await exported.text());
  stored = {};
  await importBackup(wallet);
  assert.equal(stored.wallet_encrypted.iterations, wallet.blob.iterations);
  await unlock();
  assert.equal(element('unlockError').textContent, '');
  assert.equal(messages.at(-1).type, 'unlock');
});

test('W3 unlock refuses a stored address that differs from the derived address', async t => {
  await popup(t);
  await importSeed();
  element('lockBtn').click();
  stored.wallet_metadata.address = 'pf' + '0'.repeat(40);
  await unlock();
  assert.match(element('unlockError').textContent, /address mismatch/i);
  assert.equal(messages.at(-1).type, 'lock');
});

test('W1 unlocking an old-domain vault preserves its original address and identifies its network', async t => {
  await popup(t);
  await keystore.saveWallet(await keystore.encrypt(seed, pass), { address: derived(legacy), chainId: legacy, accountIndex: 0 });
  await unlock();
  assert.deepEqual(messages.at(-1), { type: 'unlock', address: derived(legacy) });
  assert.equal(element('walletAddress').textContent, displayAddress(derived(legacy)));
  assert.match(element('walletNetwork').textContent, /postfiat-wan-devnet\b/);
});

test('previously stripped current backups still unlock; an explicit unsupported KDF leaves storage intact', async t => {
  await popup(t);
  await importSeed();
  const backup = await keystore.loadWallet();
  delete backup.blob.iterations;
  await importBackup(backup);
  await unlock();
  assert.deepEqual(messages.at(-1), { type: 'unlock', address: derived(CHAIN_ID) });
  const priorBlob = { ...stored.wallet_encrypted };
  await importBackup({ ...backup, blob: { ...backup.blob, iterations: 1 } });
  assert.match(element('backupError').textContent, /Unsupported encrypted vault KDF/);
  assert.deepEqual(stored.wallet_encrypted, priorBlob);
});

test('W1 and W5 popup signs only an in-domain, within-limit quote', async t => {
  await popup(t);
  await importSeed();
  const from = derived(CHAIN_ID);
  const to = 'pf' + 'ab'.repeat(20);
  element('sendAmount').value = '0.000001';
  element('sendTo').value = to;
  const quote = {
    chain_id: CHAIN_ID, genesis_hash: '11'.repeat(48), protocol_version: 1,
    from, to, amount: 1, minimum_fee: 1, sequence: 1, sequence_source: 'account',
    sender_balance: 200000, sender_sequence: 0, mempool_pending_for_sender: 0,
    recipient_exists: true, will_create_recipient_account: false, base_transfer_fee: 1,
    state_expansion_fee: 0, account_reserve: 10, transfer_account_creation_fee: 10,
    transfer_fee_byte_quantum: 512, transfer_fee_per_quantum: 1, transfer_weight_bytes: 256,
    sender_meets_reserve_after_transfer: true, recipient_meets_reserve_after_transfer: true,
  };
  const captured = [];
  t.mock.method(RpcClient.prototype, 'transferFeeQuote', async () => ({ ok: true, result: quote }));
  t.mock.method(RpcClient.prototype, 'submitSignedTransfer', async json => {
    captured.push(JSON.parse(json).unsigned);
    return { ok: false, error: { message: 'local capture' } };
  });
  await element('confirmSendBtn').click();
  assert.equal(captured.length, 1);
  assert.equal(captured[0].from, from);
  assert.equal(captured[0].chain_id, CHAIN_ID);
  quote.minimum_fee = 100001;
  await element('confirmSendBtn').click();
  assert.match(element('sendError').textContent, /fee exceeds wallet limit/i);
  quote.minimum_fee = 1;
  element('lockBtn').click();
  await keystore.saveWallet(stored.wallet_encrypted, { address: derived(legacy), chainId: legacy });
  await unlock();
  quote.from = derived(legacy);
  await element('confirmSendBtn').click();
  assert.match(element('sendError').textContent, /chain_id/);
  assert.equal(captured.length, 1);
  quote.chain_id = legacy;
  await element('confirmSendBtn').click();
  assert.equal(captured.length, 2);
  assert.equal(captured[1].from, derived(legacy));
  assert.equal(captured[1].chain_id, legacy);
});

test('unlock recovers the address shown before an old popup saved a late RPC chain ID', async t => {
  await popup(t);
  await keystore.saveWallet(await keystore.encrypt(seed, pass), {
    address: derived(legacy), chainId: CHAIN_ID, accountIndex: 0,
  });
  await unlock();
  assert.deepEqual(messages.at(-1), { type: 'unlock', address: derived(legacy) });
  assert.match(element('walletNetwork').textContent, /postfiat-wan-devnet \(/);
});
