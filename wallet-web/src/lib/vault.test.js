import assert from 'node:assert/strict';
import test from 'node:test';
import { legacyBlob, vaultTests } from '../../../wallet-extension/lib/vault-test-cases.mjs';
import { readFile } from 'node:fs/promises';

import {
  acquireAutoLockLease,
  clearAutoLock,
  defaultRpcEndpoint,
  decryptVault,
  encryptVault,
  upgradeVault,
  readVaultBackup,
  reopenVault,
  normalizeRpcEndpoint,
  resetAutoLock,
  setAutoLockMinutes,
} from './vault.js';

function withLocation(location, fn) {
  const previous = globalThis.window;
  Object.defineProperty(globalThis, 'window', {
    value: { location },
    configurable: true,
  });
  try {
    fn();
  } finally {
    if (previous === undefined) {
      delete globalThis.window;
    } else {
      Object.defineProperty(globalThis, 'window', {
        value: previous,
        configurable: true,
      });
    }
  }
}

test('defaultRpcEndpoint uses wallet proxy for local Vite dev server', () => {
  withLocation({
    protocol: 'http:',
    hostname: '127.0.0.1',
    host: '127.0.0.1:5173',
    port: '5173',
  }, () => {
    assert.equal(defaultRpcEndpoint(), 'ws://127.0.0.1:8080');
  });
});

test('defaultRpcEndpoint keeps remote host when Vite serves over a public address', () => {
  withLocation({
    protocol: 'http:',
    hostname: '192.0.2.1',
    host: '192.0.2.1:5173',
    port: '5173',
  }, () => {
  assert.equal(defaultRpcEndpoint(), 'ws://192.0.2.1:8080');
  });
});

test('defaultRpcEndpoint tunnels rpc through Vite over HTTPS on 5173', () => {
  withLocation({
    protocol: 'https:',
    hostname: '192.0.2.1',
    host: '192.0.2.1:5173',
    port: '5173',
  }, () => {
  assert.equal(defaultRpcEndpoint(), 'wss://192.0.2.1:5173/rpc');
  });
});

test('defaultRpcEndpoint uses same-origin rpc outside Vite dev mode', () => {
  withLocation({
    protocol: 'https:',
    hostname: 'wallet.postfiat.example',
    host: 'wallet.postfiat.example',
    port: '',
  }, () => {
    assert.equal(defaultRpcEndpoint(), 'wss://wallet.postfiat.example/rpc');
  });
});

test('normalizeRpcEndpoint migrates stale loopback endpoints on public HTTPS wallet', () => {
  withLocation({
    protocol: 'https:',
    hostname: '192.0.2.1',
    host: '192.0.2.1:5173',
    port: '5173',
  }, () => {
  assert.equal(normalizeRpcEndpoint('ws://localhost:8080'), 'wss://192.0.2.1:5173/rpc');
  assert.equal(normalizeRpcEndpoint('ws://127.0.0.1:8080'), 'wss://192.0.2.1:5173/rpc');
  });
});

test('normalizeRpcEndpoint self-heals stale local settings on the controlled wallet port', () => {
  withLocation({
    protocol: 'http:',
    hostname: '127.0.0.1',
    host: '127.0.0.1:5173',
    port: '5173',
  }, () => {
    assert.equal(normalizeRpcEndpoint('ws://localhost:8080'), 'ws://127.0.0.1:8080');
    assert.equal(normalizeRpcEndpoint('wss://stale-wallet.example/rpc'), 'ws://127.0.0.1:8080');
  });
});

test('encryptVault rejects clearly when crypto.subtle is unavailable (insecure origin)', async () => {
  const previousCrypto = globalThis.crypto;
  const previousWindow = globalThis.window;
  Object.defineProperty(globalThis, 'window', {
    value: { location: { protocol: 'http:', hostname: '192.0.2.1', host: '192.0.2.1:5173' } },
    configurable: true,
  });
  // Simulate a non-secure context: crypto exists (getRandomValues) but subtle is absent.
  Object.defineProperty(globalThis, 'crypto', {
    value: { getRandomValues: (arr) => { for (let i = 0; i < arr.length; i++) arr[i] = 0; return arr; } },
    configurable: true,
  });
  try {
    await assert.rejects(
      () => encryptVault('31'.repeat(32), 'passphrase-1234'),
      /secure context/,
    );
  } finally {
    if (previousCrypto === undefined) {
      delete globalThis.crypto;
    } else {
      Object.defineProperty(globalThis, 'crypto', { value: previousCrypto, configurable: true });
    }
    if (previousWindow === undefined) {
      delete globalThis.window;
    } else {
      Object.defineProperty(globalThis, 'window', { value: previousWindow, configurable: true });
    }
  }
});

test('active money operation prevents idle auto-lock until its lease is released', async () => {
  setAutoLockMinutes(0.0005);
  let locks = 0;
  const release = acquireAutoLockLease();
  resetAutoLock(() => { locks += 1; });
  try {
    await new Promise((resolve) => setTimeout(resolve, 80));
    assert.equal(locks, 0);
    release();
    await new Promise((resolve) => setTimeout(resolve, 80));
    assert.equal(locks, 1);
  } finally {
    release();
    clearAutoLock();
    setAutoLockMinutes(15);
  }
});

test('money operation cancels an already scheduled idle timer and restarts a full window', async () => {
  setAutoLockMinutes(0.001);
  let locks = 0;
  resetAutoLock(() => { locks += 1; });
  await new Promise((resolve) => setTimeout(resolve, 30));
  const release = acquireAutoLockLease();
  try {
    await new Promise((resolve) => setTimeout(resolve, 80));
    assert.equal(locks, 0);
    release();
    await new Promise((resolve) => setTimeout(resolve, 30));
    assert.equal(locks, 0);
    await new Promise((resolve) => setTimeout(resolve, 50));
    assert.equal(locks, 1);
  } finally {
    release();
    clearAutoLock();
    setAutoLockMinutes(15);
  }
});

vaultTests({
  encrypt: encryptVault, decrypt: decryptVault, upgrade: upgradeVault,
  metadata: { address: 'pf' + 'ab'.repeat(20), chain_id: 'fixture', account_index: 17 },
});

test('web vault rejects malformed fields before decoding large strings or starting PBKDF2', async t => {
  const blob = { salt: btoa('s'.repeat(16)), iv: btoa('i'.repeat(12)), ciphertext: btoa('c'.repeat(80)) };
  const original = globalThis.atob;
  const decode = globalThis.atob = t.mock.fn(original);
  t.after(() => { globalThis.atob = original; });
  const derive = t.mock.method(crypto.subtle, 'deriveKey');
  for (const fields of [
    { salt: 'A'.repeat(65536) }, { iv: 'A'.repeat(65536) }, { ciphertext: 'A'.repeat(65536) },
    { salt: btoa('s'.repeat(17)) }, { iv: [blob.iv] }, { ciphertext: btoa('c'.repeat(79)) },
    { ciphertext: blob.ciphertext.slice(0, -2) + 'B=' }, { iterations: 1 },
    { iterations: null }, { iterations: '310000' }, { iterations: 100000 },
    { version: 1, kdf: 'argon2id' }, { kdf: 'pbkdf2', m: 65536 },
  ]) {
    await assert.rejects(decryptVault({ ...blob, ...fields }, 'fixture'), /invalid encrypted|unsupported/i);
  }
  assert.equal(derive.mock.callCount(), 0);
  assert.ok(decode.mock.calls.every(call => call.arguments[0].length <= 108));
});

test('web backup import checks file size before reading JSON and validates the encrypted fields', async t => {
  const file = new Blob([' '.repeat(65536)]);
  const read = t.mock.method(file, 'text');
  await assert.rejects(readVaultBackup(file), /too large/i);
  assert.equal(read.mock.callCount(), 0);
  await assert.rejects(readVaultBackup(new Blob(['{'])), SyntaxError);
  await assert.rejects(readVaultBackup(new Blob(['{"vault":{}}'])), /invalid encrypted/i);
  const vault = { ...legacyBlob('23'.repeat(32), 'pass', 100000), iterations: 100000 };
  await assert.rejects(readVaultBackup(new Blob([JSON.stringify({ vault })])), /unsupported encrypted vault KDF/i);
});

test('web reopen verifies the stored address with the original domain and account index', async () => {
  const wasm = await import('../wasm/postfiat_wallet_wasm.js');
  wasm.initSync({ module: await readFile(new URL('../wasm/postfiat_wallet_wasm_bg.wasm', import.meta.url)) });
  const seed = '23'.repeat(32);
  const domain = 'postfiat-wan-devnet';
  const pass = 'fixture-passphrase';
  const metadata = { address: wasm.wallet_keygen(domain, seed, 7).address, account_index: 7 };
  const vault = legacyBlob(seed, pass, 310000);
  const backup = await readVaultBackup(new Blob([JSON.stringify({ vault, metadata })]));
  const record = { blob: backup.vault, metadata: backup.metadata };
  const opened = await reopenVault(record, pass, wasm);
  assert.equal(opened.domain, domain);
  assert.equal(opened.result.address, metadata.address);
  assert.equal(opened.seed, seed);
  record.metadata.address = wasm.wallet_keygen(domain, seed, 8).address;
  await assert.rejects(reopenVault(record, pass, wasm), /address mismatch/i);
});

test('web v2 reopen binds the recovered domain and nonzero account index', async () => {
  const wasm = await import('../wasm/postfiat_wallet_wasm.js');
  wasm.initSync({ module: await readFile(new URL('../wasm/postfiat_wallet_wasm_bg.wasm', import.meta.url)) });
  const seed = '23'.repeat(32);
  const chain_id = 'postfiat-wan-devnet';
  const pass = 'fixture-passphrase';
  const metadata = { address: wasm.wallet_keygen(chain_id, seed, 7).address, account_index: 7, chain_id };
  const vault = await encryptVault(seed, pass, metadata);
  const { vault: blob } = await readVaultBackup(new Blob([JSON.stringify({ vault, metadata })]));
  assert.equal((await reopenVault({ blob, metadata }, pass, wasm)).seed, seed);
  for (const patch of [{ chain_id: 'postfiat-wan-devnet-2' }, { account_index: 8 }]) {
    await assert.rejects(reopenVault({ blob, metadata: { ...metadata, ...patch } }, pass, wasm), /address mismatch/i);
  }
});
