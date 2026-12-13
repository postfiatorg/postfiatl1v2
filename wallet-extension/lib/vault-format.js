// Shared by the extension and web wallet. A web export includes a 3904-character
// public key. Leave room for its metadata and formatting, but bound reads first.
const MAX_BACKUP_BYTES = 16 * 1024;

export async function readBackupText(file) {
  if (!Number.isSafeInteger(file.size) || file.size < 0 || file.size > MAX_BACKUP_BYTES) {
    throw new Error('Invalid backup size or file too large');
  }
  const text = await file.text();
  if (text.length > MAX_BACKUP_BYTES) throw new Error('Backup file too large');
  return text;
}

function decodeField(value, size, field) {
  // atob accepts whitespace, missing padding and nonzero unused bits.
  if (typeof value !== 'string' || value.length !== 4 * Math.ceil(size / 3)
      || !/^[A-Za-z0-9+/]+={0,2}$/.test(value)) {
    throw new Error('Invalid encrypted vault ' + field);
  }
  const binary = atob(value);
  if (binary.length !== size || btoa(binary) !== value) {
    throw new Error('Invalid encrypted vault ' + field);
  }
  return Uint8Array.from(binary, c => c.charCodeAt(0));
}

export function decodeVaultBlob(blob) {
  if (!blob || typeof blob !== 'object' || Array.isArray(blob)) {
    throw new Error('Invalid encrypted blob');
  }
  return {
    salt: decodeField(blob.salt, 16, 'salt'),
    iv: decodeField(blob.iv, 12, 'iv'),
    // Both formats encrypt 64 ASCII hex characters with a 16-byte GCM tag.
    ciphertext: decodeField(blob.ciphertext, 64 + 16, 'ciphertext'),
  };
}

export function validDomain(domain) {
  return typeof domain === 'string' && domain.length > 0 && domain.length <= 256
    && domain.trim() === domain && !/\p{Cc}/u.test(domain)
    && new TextEncoder().encode(domain).length <= 256;
}

export function validateVaultIdentity(address, index) {
  if (typeof address !== 'string' || !/^pf[0-9a-f]{40}$/.test(address)) {
    throw new Error('Invalid stored wallet address');
  }
  if (!Number.isSafeInteger(index) || index < 0 || index > 0xffffffff) {
    throw new Error('Invalid stored account index');
  }
}

// Older wallets could retain a different RPC chain ID after key generation.
// Only the original address can establish the correct signing domain.
export function deriveVerifiedWallet(wasm, seed, address, index, domains) {
  if (!/^[0-9a-fA-F]{64}$/.test(seed)) throw new Error('Invalid wallet seed');
  for (const domain of new Set(domains)) {
    if (!validDomain(domain)) continue;
    const result = wasm.wallet_keygen(domain, seed, index);
    if (result.address === address) return { domain, result };
  }
  throw new Error('Address mismatch — check your backup');
}
