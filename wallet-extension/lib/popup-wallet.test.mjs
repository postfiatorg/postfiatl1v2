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
