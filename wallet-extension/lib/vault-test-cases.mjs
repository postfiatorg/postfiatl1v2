// Shared by both Node suites. Synthetic fixtures only.
import test from 'node:test';
import assert from 'node:assert/strict';
import { createCipheriv, pbkdf2Sync, randomBytes } from 'node:crypto';
import { argon2id } from './noble-argon2id.js';

export function legacyBlob(seed, passphrase, iterations) {
  const salt = randomBytes(16);
  const iv = randomBytes(12);
  const key = pbkdf2Sync(passphrase, salt, iterations, 32, 'sha256');
  const cipher = createCipheriv('aes-256-gcm', key, iv);
  const ciphertext = Buffer.concat([cipher.update(seed), cipher.final(), cipher.getAuthTag()]);
  return { salt: salt.toString('base64'), iv: iv.toString('base64'), ciphertext: ciphertext.toString('base64') };
}

export function vaultTests({ encrypt, decrypt, upgrade, metadata }) {
  const profile = { version: 2, kdf: 'argon2id', v: 19, m: 65536, t: 3, p: 4, dkLen: 32 };
  const seed = '57'.repeat(32);
  const pass = 'example-π-password';

  test('RFC 9106 §5.3 Argon2id v19 including secret K and associated data X', () => {
    const tag = argon2id(new Uint8Array(32).fill(1), new Uint8Array(16).fill(2), {
      version: 19, m: 32, t: 3, p: 4, dkLen: 32,
      key: new Uint8Array(8).fill(3), personalization: new Uint8Array(12).fill(4),
    });
    assert.equal(Buffer.from(tag).toString('hex'),
      '0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659');
  });

  // Independent full-cost fixture from libargon2 argon2_ctx (lanes=threads=4)
  // and Python cryptography AESGCM. Both use the same UTF-8 JSON header.
  const fixture = {
    ...profile, chain_id: 'fixture', account_index: 17, address: 'pf' + 'ab'.repeat(20),
    salt: 'AAECAwQFBgcICQoLDA0ODw==', iv: 'EBESExQVFhcYGRob',
    ciphertext: 'LOrJhYcfswkvBtDmULoJ7q63XdgOfuxJR3nvv+IwcXr8UsjLv85XzdNfTy/5avr1ERYemWRS0hhtQUCSC5ccS4c/6LgNk3z79Tnw7R6+ANc=',
  };

  test('opens the independent 64 MiB fixture and authenticates the account header', async () => {
    assert.equal(await decrypt(fixture, pass, metadata), seed);
    await assert.rejects(decrypt({ ...fixture, account_index: 18 }, pass));
    await assert.rejects(decrypt(fixture, pass, { ...metadata, address: 'pf' + '00'.repeat(20) }), /mismatch/);
  });

  test('new v2 vault round-trips, rejects wrong passwords and needs no rewrite', async () => {
    const blob = await encrypt(seed, pass, metadata);
    for (const name of Object.keys(profile)) assert.equal(blob[name], profile[name]);
    assert.equal(Object.hasOwn(blob, 'iterations'), false);
    assert.equal(blob.chain_id, 'fixture');
    assert.equal(blob.account_index, 17);
    assert.equal(blob.address, metadata.address);
    assert.equal(await decrypt(JSON.parse(JSON.stringify(blob)), pass, metadata), seed);
    await assert.rejects(decrypt(blob, pass + '!', metadata));
    assert.equal(await upgrade(blob, seed, pass, metadata), blob);
  });

  test('v2 authentication failure never invokes legacy PBKDF2', async t => {
    const derive = t.mock.method(crypto.subtle, 'deriveKey');
    const damaged = { ...fixture, ciphertext: 'A' + fixture.ciphertext.slice(1) };
    await assert.rejects(decrypt(damaged, pass, metadata));
    assert.equal(derive.mock.callCount(), 0);
  });

  test('rejects weakened, excessive, missing or ambiguous parameters before derivation', async () => {
    for (const patch of [
      { m: 19456 }, { m: 65535 }, { m: 2 ** 31 }, { t: 2 }, { t: 4 }, { t: '3' },
      { p: 0 }, { p: 1 }, { p: 8 }, { dkLen: 16 }, { v: 16 }, { version: 3 },
      { version: 1, kdf: 'pbkdf2' }, { kdf: 'other' }, { iterations: 310000 },
    ]) {
      await assert.rejects(decrypt({ ...fixture, ...patch }, pass), /Unsupported encrypted vault KDF/);
    }
    for (const name of Object.keys(profile)) {
      const blob = { ...fixture };
      delete blob[name];
      await assert.rejects(decrypt(blob, pass), /Unsupported encrypted vault KDF/);
    }
    for (const name of ['iv', 'salt', 'ciphertext']) {
      await assert.rejects(decrypt({ ...fixture, [name]: 'AA==' }, pass), /Invalid encrypted blob/);
    }
  });

  test('v1 PBKDF2 unlock and verified upgrade retain a pre-policy password', async () => {
    const legacy = legacyBlob(seed, 'old', 310000);
    const original = { ...legacy };
    await assert.rejects(decrypt(legacy, 'incorrect'));
    assert.equal(await decrypt({ ...legacy, version: 1, kdf: 'pbkdf2', iterations: 310000 }, 'old'), seed);
    const recovered = await decrypt(legacy, 'old');
    assert.equal(recovered, seed);
    const blob = await upgrade(legacy, recovered, 'old', metadata);
    assert.deepEqual(legacy, original);
    assert.equal(blob.kdf, 'argon2id');
    assert.notEqual(blob.salt, legacy.salt);
    assert.notEqual(blob.iv, legacy.iv);
    assert.equal(await decrypt(blob, 'old', metadata), seed);
  });
}
