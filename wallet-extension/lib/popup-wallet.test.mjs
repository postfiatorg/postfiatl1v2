import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { CHAIN_ID, GENESIS_HASH } from '../../wallet-web/src/lib/utils.js';
import { displayAddress } from './address.js';
import { legacyBlob } from './vault-test-cases.mjs';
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
  await unlock();
  assert.equal(wallet.blob.kdf, 'argon2id');
  assert.deepEqual(stored.wallet_encrypted, wallet.blob);
  await importBackup({ ...wallet, blob: { ...wallet.blob, unexpected: 'rejected' } });
  assert.match(element('backupError').textContent, /Unsupported encrypted vault KDF/);
  assert.deepEqual(stored.wallet_encrypted, wallet.blob);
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
  await keystore.saveWallet(legacyBlob(seed, pass, 100000), { address: derived(legacy), chainId: legacy, accountIndex: 0 });
  await unlock();
  assert.deepEqual(messages.at(-1), { type: 'unlock', address: derived(legacy) });
  assert.equal(element('walletAddress').textContent, displayAddress(derived(legacy)));
  assert.equal(stored.wallet_encrypted.version, 2);
  assert.equal(stored.wallet_encrypted.chain_id, legacy);
  assert.equal(await keystore.decrypt(stored.wallet_encrypted, pass), seed);
  assert.match(element('walletNetwork').textContent, /postfiat-wan-devnet\b/);
});

test('previously stripped current backups still unlock; an explicit unsupported KDF leaves storage intact', async t => {
  await popup(t);
  await importSeed();
  const backup = await keystore.loadWallet();
  backup.blob = legacyBlob(seed, pass, 310000);
  await importBackup(backup);
  await unlock();
  assert.deepEqual(messages.at(-1), { type: 'unlock', address: derived(CHAIN_ID) });
  const priorBlob = { ...stored.wallet_encrypted };
  assert.equal(priorBlob.kdf, 'argon2id');
  assert.notEqual(priorBlob.ciphertext, backup.blob.ciphertext);
  await importBackup({ ...backup, blob: { ...backup.blob, iterations: 1 } });
  assert.match(element('backupError').textContent, /Unsupported encrypted vault KDF/);
  assert.deepEqual(stored.wallet_encrypted, priorBlob);
});

function transferQuote(from, to) {
  return {
    chain_id: CHAIN_ID, genesis_hash: GENESIS_HASH, protocol_version: 1,
    from, to, amount: 1, minimum_fee: 1, sequence: 1, sequence_source: 'account',
    sender_balance: 200000, sender_sequence: 0, mempool_pending_for_sender: 0,
    recipient_exists: true, will_create_recipient_account: false, base_transfer_fee: 1,
    state_expansion_fee: 0, account_reserve: 10, transfer_account_creation_fee: 10,
    transfer_fee_byte_quantum: 512, transfer_fee_per_quantum: 1, transfer_weight_bytes: 256,
    sender_meets_reserve_after_transfer: true, recipient_meets_reserve_after_transfer: true,
  };
}

test('W1 and W5 popup signs only an in-domain, within-limit quote', async t => {
  await popup(t);
  await importSeed();
  const from = derived(CHAIN_ID);
  const to = 'pf' + 'ab'.repeat(20);
  element('sendAmount').value = '0.000001';
  element('sendTo').value = to;
  const quote = transferQuote(from, to);
  const captured = [];
  let quotes = 0;
  t.mock.method(RpcClient.prototype, 'transferFeeQuote', async () => {
    quotes++;
    return { ok: true, result: { ...quote } };
  });
  t.mock.method(RpcClient.prototype, 'submitSignedTransfer', async json => {
    captured.push(JSON.parse(json).unsigned);
    return { ok: false, error: { message: 'local capture' } };
  });
  await element('confirmSendBtn').click();
  assert.equal(captured.length, 0, 'review required');
  await element('quoteBtn').click();
  quote.minimum_fee = 100000;
  await element('confirmSendBtn').click();
  assert.equal(quotes, 1);
  assert.equal(captured[0].fee, 1);
  assert.equal(captured[0].from, from);
  await element('quoteBtn').click();
  element('sendAmount').value = '0.000002';
  await element('confirmSendBtn').click();
  assert.equal(captured.length, 1, 'edited amount requires another review');
  element('sendAmount').value = '0.000001';
  quote.minimum_fee = 100001;
  await element('quoteBtn').click();
  await element('confirmSendBtn').click();
  assert.match(element('sendError').textContent, /fee exceeds wallet limit/i);
  quote.minimum_fee = 1;
  quote.genesis_hash = 'ff'.repeat(48);
  await element('quoteBtn').click();
  assert.match(element('sendError').textContent, /genesis/i);
  quote.genesis_hash = GENESIS_HASH;
  quote.chain_id = legacy;
  await element('quoteBtn').click();
  assert.match(element('sendError').textContent, /chain_id/i);
  assert.equal(captured.length, 1);
});

test('unlock recovers the address shown before an old popup saved a late RPC chain ID', async t => {
  await popup(t);
  await keystore.saveWallet(legacyBlob(seed, pass, 100000), {
    address: derived(legacy), chainId: CHAIN_ID, accountIndex: 0,
  });
  await unlock();
  assert.deepEqual(messages.at(-1), { type: 'unlock', address: derived(legacy) });
  assert.match(element('walletNetwork').textContent, /postfiat-wan-devnet \(/);
});

test('invalid import metadata preserves the current wallet', async t => {
  await popup(t);
  await importSeed();
  const old = structuredClone(stored);
  const wallet = await keystore.loadWallet();
  for (const accountIndex of [-1, 1.5, 2 ** 32, '0', null]) {
    await importBackup({ ...wallet, metadata: { ...wallet.metadata, accountIndex } });
    assert.match(element('backupError').textContent, /index/i);
    assert.deepEqual(stored, old);
  }
});

test('a malformed stored domain still unlocks to the original address', async t => {
  await popup(t);
  await keystore.saveWallet(legacyBlob(seed, pass, 100000), { address: derived(legacy), chainId: ' invalid ' });
  await unlock();
  assert.deepEqual(messages.at(-1), { type: 'unlock', address: derived(legacy) });
});

test('extension shows the pinned genesis alongside the signing domain', async t => {
  await popup(t);
  await importSeed();
  assert.match(element('walletNetwork').textContent, /ce22ca8c[0-9a-f]{88}/);
});

test('prechecked creation still displays the seed before saving', async t => {
  await popup(t);
  element('createPassphrase').value = pass;
  element('seedSavedCheck').checked = true;
  await element('createBtn').click();
  assert.equal(!!stored.wallet_encrypted, false);
  assert.match(element('seedText').textContent, /^pfseed1-[0-9a-f]{64}-[0-9a-f]{16}$/);
});

test('replacement waits for authenticated decryption and a matching derived address', async t => {
  await popup(t);
  await importSeed();
  const old = structuredClone(stored);
  const wallet = await keystore.loadWallet();
  await importBackup({ ...wallet, metadata: { ...wallet.metadata, address: 'pf' + '00'.repeat(20) } });
  await unlock();
  assert.match(element('unlockError').textContent, /address mismatch/i);
  assert.deepEqual(stored, old, 'previous vault remains usable');
  await element('cancelImportBtn').click();
  await unlock();
  assert.equal(element('walletAddress').textContent, displayAddress(wallet.metadata.address));
  assert.deepEqual(stored, old);
});

test('popup requires a matching locally signed ID and accepted receipt code', async t => {
  await popup(t);
  await importSeed();
  const from = derived(CHAIN_ID);
  const to = 'pf' + 'ab'.repeat(20);
  const quote = transferQuote(from, to);
  element('sendAmount').value = '0.000001';
  element('sendTo').value = to;
  t.mock.method(RpcClient.prototype, 'transferFeeQuote', async () => ({ ok: true, result: quote }));
  t.mock.method(globalThis, 'setTimeout', fn => setImmediate(fn));
  let txId, wrongId = true, code = 'accepted';
  t.mock.method(RpcClient.prototype, 'submitSignedTransfer', async json => {
    txId = wasm.wallet_transaction_id('transfer', json);
    return { ok: true, result: { tx_id: txId } };
  });
  t.mock.method(RpcClient.prototype, 'receipts', async () => ({
    ok: true, result: [{ tx_id: wrongId ? 'other' : txId, accepted: true, code }],
  }));
  async function send() {
    await element('quoteBtn').click();
    await element('confirmSendBtn').click();
    return element('sendSuccess').textContent;
  }
  assert.match(await send(), /pending/i);
  wrongId = false;
  code = 'other';
  assert.match(await send(), /pending/i);
  code = 'accepted';
  assert.match(await send(), /confirmed/i);
});

test('failed balance and history reads remain visibly unavailable', async t => {
  await popup(t);
  await importSeed();
  t.mock.method(RpcClient.prototype, 'accountTx', async () => ({ ok: false }));
  await element('historyBtn').click();
  assert.equal(element('walletBalance').textContent, 'Unavailable');
  assert.equal(element('txList').textContent, 'History unavailable');
});

test('legacy signing requires an independent genesis pin and retains it on unlock', async t => {
  await popup(t);
  await keystore.saveWallet(legacyBlob(seed, pass, 100000), { address: derived(legacy), chainId: legacy });
  await unlock();
  assert.match(element('walletNetwork').textContent, /pin required/);
  element('pinGenesis').value = '11'.repeat(48);
  await element('pinGenesisBtn').click();
  element('lockBtn').click();
  await unlock();
  assert.ok(element('walletNetwork').textContent.includes('11'.repeat(48)));
  assert.equal(stored.wallet_metadata.address, derived(legacy));
});

test('failed v1 unlock or storage write preserves the local wallet', async t => {
  await popup(t);
  const blob = { ...legacyBlob(seed, pass, 100000), iterations: 100000 };
  await keystore.saveWallet(blob, { address: derived(legacy), chainId: legacy });
  const old = structuredClone(stored);
  element('unlockPass').value = 'incorrect';
  await element('unlockBtn').click();
  assert.match(element('unlockError').textContent, /Wrong passphrase/);
  assert.deepEqual(stored, old);
  t.mock.method(chrome.storage.local, 'set', async () => { throw new Error('quota exceeded'); });
  await unlock();
  assert.match(element('unlockError').textContent, /quota exceeded/);
  assert.deepEqual(stored, old);
  assert.equal(messages.some(m => m.type === 'unlock'), false);
});

test('extension checks backup size before reading JSON and rejects malformed fields before staging', async t => {
  await popup(t);
  const file = new Blob([' '.repeat(65536)]);
  const read = t.mock.method(file, 'text');
  await element('importBackupFile').change({ target: { files: [file] } });
  assert.equal(read.mock.callCount(), 0);
  assert.match(element('backupError').textContent, /too large/i);
  await element('importBackupFile').change({ target: { files: [new Blob(['{'])] } });
  assert.match(element('backupError').textContent, /import failed/i);
  const blob = await keystore.encrypt(seed, pass);
  blob.ciphertext += ' ';
  await importBackup({ blob, metadata: { address: derived(CHAIN_ID) } });
  assert.match(element('backupError').textContent, /invalid encrypted/i);
  assert.equal(messages.some(m => m.type === 'lock'), false);
});

test('extension keystore refuses to reopen a valid ciphertext paired with another account', async () => {
  const blob = legacyBlob(seed, pass, 310000);
  const metadata = { address: derived(CHAIN_ID), chainId: CHAIN_ID, accountIndex: 1 };
  await assert.rejects(keystore.reopen({ blob, metadata }, pass, wasm), /address mismatch/i);
});

test('extension v2 reopen cannot use legacy domain recovery to bypass the authenticated chain', async () => {
  const metadata = { address: derived(legacy), chainId: legacy, accountIndex: 0 };
  const blob = await keystore.encrypt(seed, pass, metadata);
  const changed = { ...metadata, chainId: CHAIN_ID };
  await assert.rejects(keystore.reopen({ blob, metadata: changed }, pass, wasm), /address mismatch/i);
  const inconsistent = await keystore.encrypt(seed, pass, changed);
  await assert.rejects(keystore.reopen({ blob: inconsistent, metadata: changed }, pass, wasm), /address mismatch/i);
});
