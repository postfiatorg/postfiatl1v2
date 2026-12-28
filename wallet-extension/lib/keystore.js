// Shared browser vault format. Only KeyStore's storage methods depend on Chrome.

import { decodeVaultBlob, deriveVerifiedWallet, validDomain, validateVaultIdentity } from './vault-format.js';

export const CURRENT_CHAIN_ID = 'postfiat-wan-devnet-2';
const LEGACY_CHAIN_ID = 'postfiat-wan-devnet';
const SALT_BYTES = 16;
const IV_BYTES = 12;
const LEGACY_PBKDF2_ITERATIONS = 100000;
export const PBKDF2_ITERATIONS = 310000;
export const MIN_PASSPHRASE_LENGTH = 10;

// RFC 9106 §4, second recommended profile. No cost is chosen by an importer.
const PROFILE = Object.freeze({
  version: 2, kdf: 'argon2id', v: 19, m: 65536, t: 3, p: 4, dkLen: 32,
});
const encoder = new TextEncoder();
const base64 = bytes => btoa(String.fromCharCode(...bytes));
const payloadFields = ['salt', 'iv', 'ciphertext'];
const legacyFields = [...payloadFields, 'version', 'kdf', 'iterations'];
const v2Fields = [...payloadFields, ...Object.keys(PROFILE), 'chain_id', 'account_index', 'address'];

export function validateNewPassphrase(passphrase) {
  if (typeof passphrase !== 'string' || passphrase.length < MIN_PASSPHRASE_LENGTH) {
    throw new Error(`Passphrase must be at least ${MIN_PASSPHRASE_LENGTH} characters`);
  }
}

function invalidParameters() {
  throw new Error('Unsupported encrypted vault KDF parameters');
}

export function vaultIterations(blob) {
  const iterations = Object.hasOwn(blob, 'iterations') ? blob.iterations : LEGACY_PBKDF2_ITERATIONS;
  if (![LEGACY_PBKDF2_ITERATIONS, PBKDF2_ITERATIONS].includes(iterations)) invalidParameters();
  return iterations;
}

function identity(metadata) {
  // Low-level seed-only callers have no account. UI callers always supply one.
  if (metadata === undefined) return { chain_id: null, account_index: null, address: null };
  const { chain_id, account_index = 0, address } = metadata;
  if (!validDomain(chain_id)) throw new Error('Invalid encrypted vault identity');
  validateVaultIdentity(address, account_index);
  return { chain_id, account_index, address };
}

export function validateVault(blob, { legacyWeb = false } = {}) {
  if (!blob || typeof blob !== 'object' || Array.isArray(blob)) throw new Error('Invalid encrypted blob');
  if (blob.version === 2) {
    if (Object.entries(PROFILE).some(([name, value]) => blob[name] !== value) ||
        Object.keys(blob).some(name => !v2Fields.includes(name)) ||
        v2Fields.some(name => !Object.hasOwn(blob, name))) invalidParameters();
    if (blob.chain_id !== null || blob.account_index !== null || blob.address !== null) identity(blob);
  } else {
    if (Object.keys(blob).some(name => !legacyFields.includes(name)) ||
        (Object.hasOwn(blob, 'version') && blob.version !== 1) ||
        (Object.hasOwn(blob, 'kdf') && blob.kdf !== 'pbkdf2')) invalidParameters();
    if (legacyWeb && Object.hasOwn(blob, 'iterations') && blob.iterations !== PBKDF2_ITERATIONS) {
      invalidParameters();
    }
    vaultIterations(blob);
  }
  return decodeVaultBlob(blob);
}

export function sanitizeVault(blob) {
  validateVault(blob);
  const fields = blob.version === 2 ? v2Fields : legacyFields;
  return Object.fromEntries(fields.filter(name => Object.hasOwn(blob, name)).map(name => [name, blob[name]]));
}

function header({ chain_id, account_index, address, salt, iv }) {
  return encoder.encode(JSON.stringify({
    ...PROFILE, chain_id, account_index, address, salt, iv,
  }));
}

async function deriveBytes(password, salt, options) {
  if (typeof Worker === 'undefined' && typeof window === 'undefined') {
    // Node test/CLI path uses the exact module shipped in the browser worker.
    const { argon2id } = await import('./noble-argon2id.js');
    return argon2id(password, salt, options);
  }
  const worker = new Worker(new URL('./vault-worker.js', import.meta.url), { type: 'module' });
  try {
    return await new Promise((resolve, reject) => {
      worker.onmessage = event => resolve(event.data);
      worker.onerror = worker.onmessageerror = () => reject(new Error('Vault key derivation failed'));
      worker.postMessage({ password, salt, options }, [password.buffer]);
    });
  } finally {
    worker.terminate();
  }
}

async function vaultKey(passphrase, salt, additionalData, usage) {
  const password = encoder.encode(passphrase);
  const { m, t, p, dkLen, v } = PROFILE;
  let raw;
  try {
    raw = await deriveBytes(password, salt, {
      m, t, p, dkLen, version: v, maxmem: m * 1024, personalization: additionalData,
    });
    return await crypto.subtle.importKey('raw', raw, 'AES-GCM', false, [usage]);
  } finally {
    if (password.byteLength) password.fill(0);
    raw?.fill(0);
  }
}

export async function encryptSeed(seed, passphrase, metadata) {
  if (typeof seed !== 'string' || !/^[0-9a-fA-F]{64}$/.test(seed)) throw new Error('Invalid master seed');
  const salt = crypto.getRandomValues(new Uint8Array(SALT_BYTES));
  const iv = crypto.getRandomValues(new Uint8Array(IV_BYTES));
  const blob = { ...PROFILE, ...identity(metadata), salt: base64(salt), iv: base64(iv) };
  const additionalData = header(blob);
  const key = await vaultKey(passphrase, salt, additionalData, 'encrypt');
  const plaintext = encoder.encode(seed);
  try {
    const ciphertext = await crypto.subtle.encrypt({ name: 'AES-GCM', iv, additionalData }, key, plaintext);
    return { ...blob, ciphertext: base64(new Uint8Array(ciphertext)) };
  } finally {
    plaintext.fill(0);
  }
}

async function openSeed(key, algorithm, ciphertext) {
  const bytes = new Uint8Array(await crypto.subtle.decrypt(algorithm, key, ciphertext));
  try {
    return new TextDecoder().decode(bytes);
  } finally {
    bytes.fill(0);
  }
}

export async function decryptSeed(blob, passphrase, metadata, { legacyWeb = false } = {}) {
  const { salt, iv, ciphertext } = validateVault(blob, { legacyWeb });
  if (blob.version === 2) {
    if (metadata !== undefined) {
      const expected = identity(metadata);
      if (Object.keys(expected).some(name => expected[name] !== blob[name])) {
        throw new Error('Address mismatch — check your backup and signing domain');
      }
    }
    const additionalData = header(blob);
    const key = await vaultKey(passphrase, salt, additionalData, 'decrypt');
    return openSeed(key, { name: 'AES-GCM', iv, additionalData }, ciphertext);
  }

  const password = encoder.encode(passphrase);
  let material;
  try {
    material = await crypto.subtle.importKey('raw', password, 'PBKDF2', false, ['deriveKey']);
  } finally {
    password.fill(0);
  }
  async function decryptWith(iterations) {
    const key = await crypto.subtle.deriveKey(
      { name: 'PBKDF2', salt, iterations, hash: 'SHA-256' },
      material, { name: 'AES-GCM', length: 256 }, false, ['decrypt'],
    );
    return openSeed(key, { name: 'AES-GCM', iv }, ciphertext);
  }
  if (legacyWeb) return decryptWith(PBKDF2_ITERATIONS);
  try {
    return await decryptWith(vaultIterations(blob));
  } catch (error) {
    // Some extension imports stripped the 310k count. Only an absent field is ambiguous.
    if (Object.hasOwn(blob, 'iterations') || error.name !== 'OperationError') throw error;
    return decryptWith(PBKDF2_ITERATIONS);
  }
}

// Called only after authenticated unlock and address verification. Retain even
// short legacy passwords. Reopen the replacement before touching persistent state.
export async function upgradeVault(blob, seed, passphrase, metadata) {
  if (blob.version === 2) return blob;
  const replacement = await encryptSeed(seed, passphrase, metadata);
  if (await decryptSeed(replacement, passphrase, metadata) !== seed) {
    throw new Error('Vault upgrade verification failed');
  }
  return replacement;
}

function extensionIdentity(metadata) {
  if (metadata === undefined) return undefined;
  return { address: metadata.address, chain_id: metadata.chainId, account_index: metadata.accountIndex };
}

export class KeyStore {
  async encrypt(seed, passphrase, metadata) {
    validateNewPassphrase(passphrase);
    return encryptSeed(seed, passphrase, extensionIdentity(metadata));
  }

  async decrypt(blob, passphrase, metadata) {
    return decryptSeed(blob, passphrase, extensionIdentity(metadata));
  }

  async upgrade(blob, seed, passphrase, metadata) {
    return upgradeVault(blob, seed, passphrase, extensionIdentity(metadata));
  }

  async reopen({ blob, metadata }, passphrase, wasm) {
    const { address, accountIndex = 0, chainId } = metadata || {};
    validateVaultIdentity(address, accountIndex);
    const seed = await this.decrypt(blob, passphrase, metadata);
    const domains = blob.version === 2 ? [chainId] : [chainId, LEGACY_CHAIN_ID, CURRENT_CHAIN_ID];
    return { seed, ...deriveVerifiedWallet(wasm, seed, address, accountIndex, domains) };
  }

  async saveWallet(blob, metadata) {
    await chrome.storage.local.set({
      wallet_encrypted: blob,
      wallet_metadata: metadata
    });
  }

  async loadWallet() {
    const data = await chrome.storage.local.get(['wallet_encrypted', 'wallet_metadata']);
    if (!data.wallet_encrypted) return null;
    return { blob: data.wallet_encrypted, metadata: data.wallet_metadata };
  }

  async removeWallet() {
    await chrome.storage.local.remove(['wallet_encrypted', 'wallet_metadata', 'tx_history', 'settings']);
  }

  async saveSettings(settings) {
    await chrome.storage.local.set({ settings });
  }

  async loadSettings() {
    const data = await chrome.storage.local.get('settings');
    return data.settings || { rpcEndpoint: 'ws://127.0.0.1:8080', autoLockMinutes: 15 };
  }
}

export const keystore = new KeyStore();
