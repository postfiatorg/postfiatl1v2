use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    ChaCha20Poly1305, Nonce,
};
use ff::{Field, PrimeField};
use group::{prime::PrimeCurveAffine, Curve, GroupEncoding};
use pasta_curves::pallas;
use rand::{rngs::OsRng, CryptoRng, RngCore};
use sha3::{Digest, Sha3_256};
use zeroize::{DefaultIsZeroes, Zeroizing};

use crate::asset_orchard::{
    asset_orchard_incoming_viewing_key_from_seed, build_asset_orchard_wallet_note_with_rho,
    fixed_lower_hex_array, orchard_psi, orchard_rcm, validate_asset_orchard_wallet_note_for_pool,
    AssetOrchardBoundedBytes, AssetOrchardError, AssetOrchardPoint, AssetOrchardPublicNoteOpening,
    AssetOrchardSecret, AssetOrchardSwapAction, AssetOrchardWalletNote,
    ASSET_ORCHARD_ENCRYPTED_OUTPUT_MAX_BYTES,
};

pub const ASSET_ORCHARD_NOTE_CIPHERTEXT_MAGIC: &[u8; 8] = b"PFAOENC2";
const EPK_BYTES: usize = 32;
const NONCE_BYTES: usize = 12;
const TAG_BYTES: usize = 16;
const HEADER_BYTES: usize = ASSET_ORCHARD_NOTE_CIPHERTEXT_MAGIC.len() + EPK_BYTES + NONCE_BYTES;
const KDF_DOMAIN: &[u8] = b"postfiat.asset_orchard.note_encryption.kdf.v1";
const AAD_DOMAIN: &[u8] = b"postfiat.asset_orchard.note_encryption.aad.v1";

/// pasta_curves 0.5 implements no `Zeroize` for its scalars or points, but `pallas::Scalar`,
/// `pallas::Base` and `pallas::Affine` are `Copy + Default` with all-zero defaults (zero, identity),
/// so this owner lets `Zeroizing` overwrite them on drop. Copies made inside curve arithmetic
/// (projective points, registers) are outside its reach.
#[derive(Clone, Copy, Default)]
struct SecretCurveValue<T: Copy + Default>(T);

impl<T: Copy + Default> DefaultIsZeroes for SecretCurveValue<T> {}

fn secret_curve_value<T: Copy + Default>(value: T) -> Zeroizing<SecretCurveValue<T>> {
    Zeroizing::new(SecretCurveValue(value))
}

/// A per-note reporting capability. Export only this type to an auditor.
/// It cannot decode legacy wallet plaintexts or derive spend authority.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetOrchardViewingKey {
    ivk: AssetOrchardSecret<[u8; 32]>,
    pk_d: AssetOrchardPoint,
    ovk: AssetOrchardSecret<[u8; 32]>,
}

/// The complete v2 plaintext. Deliberately independent of the wallet file schema.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetOrchardViewedNote {
    pub asset_id: String,
    pub note: AssetOrchardPublicNoteOpening,
    pub rseed: AssetOrchardSecret<String>,
    pub memo: AssetOrchardSecret<Vec<u8>>,
}

impl From<&AssetOrchardWalletNote> for AssetOrchardViewedNote {
    fn from(wallet: &AssetOrchardWalletNote) -> Self {
        Self {
            asset_id: wallet.asset_id.clone(),
            note: wallet.note.clone(),
            rseed: wallet.rseed.clone(),
            memo: AssetOrchardSecret::new(Vec::new()),
        }
    }
}

pub(crate) fn outgoing_key(note: &AssetOrchardWalletNote) -> AssetOrchardSecret<[u8; 32]> {
    viewing_secret(note, b"postfiat.asset_orchard.ovk.v2")
}

fn viewing_secret(note: &AssetOrchardWalletNote, domain: &[u8]) -> AssetOrchardSecret<[u8; 32]> {
    let mut hash = Sha3_256::new();
    hash.update(domain);
    hash.update(note.nk.as_hex().as_bytes());
    hash.update(note.rivk.as_bytes());
    AssetOrchardSecret::new(hash.finalize().into())
}

// Never export the legacy IVK. With a reused seed it would also open
// historical PFAOENC1 ciphertexts containing spend authority.
fn incoming_scalar(
    note: &AssetOrchardWalletNote,
) -> Result<crate::AssetOrchardSecretValue<pallas::Scalar>, AssetOrchardError> {
    let material = viewing_secret(note, b"postfiat.asset_orchard.ivk.v2");
    crate::hash_to_pallas_scalar_nonzero("postfiat.asset_orchard.transmission.v2", &*material)
        .map(Into::into)
}

pub(crate) fn transmission_key(
    note: &AssetOrchardWalletNote,
) -> Result<AssetOrchardPoint, AssetOrchardError> {
    let point = pallas::Point::from(note.note.g_d.to_affine()?) * *incoming_scalar(note)?;
    AssetOrchardPoint::from_affine(point.to_affine())
}

const WRAP_BYTES: usize = 32 + TAG_BYTES;
const LEGACY_MAGIC: &[u8; 8] = b"PFAOENC1";

pub fn is_asset_orchard_ciphertext(bytes: &[u8]) -> bool {
    bytes.starts_with(ASSET_ORCHARD_NOTE_CIPHERTEXT_MAGIC) || bytes.starts_with(LEGACY_MAGIC)
}

fn wrap_key(ovk: &[u8; 32], aad: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut hash = Sha3_256::new();
    hash.update(b"postfiat.asset_orchard.outgoing_wrap.v2");
    hash.update(ovk);
    hash.update(aad);
    Zeroizing::new(hash.finalize().into())
}

impl AssetOrchardViewingKey {
    pub fn from_seed(seed: &str) -> Result<Self, AssetOrchardError> {
        // The address and viewing keys are independent of chain, asset, amount and rho.
        let template = build_asset_orchard_wallet_note_with_rho(
            "viewing-key",
            [0; 32],
            1,
            "view",
            1,
            seed,
            pallas::Base::one(),
        )?;
        Self::from_wallet_note(&template)
    }

    pub fn from_wallet_note(template: &AssetOrchardWalletNote) -> Result<Self, AssetOrchardError> {
        Ok(Self {
            ivk: AssetOrchardSecret::new(incoming_scalar(template)?.to_repr()),
            pk_d: template.note.pk_d.clone(),
            ovk: outgoing_key(template),
        })
    }

    pub fn incoming(
        &self,
        chain: &str,
        genesis: [u8; 32],
        version: u32,
        cmx: &str,
        bytes: &[u8],
    ) -> Result<Option<AssetOrchardViewedNote>, AssetOrchardError> {
        self.read(chain, genesis, version, cmx, bytes, false)
    }

    pub fn outgoing(
        &self,
        chain: &str,
        genesis: [u8; 32],
        version: u32,
        cmx: &str,
        bytes: &[u8],
    ) -> Result<Option<AssetOrchardViewedNote>, AssetOrchardError> {
        self.read(chain, genesis, version, cmx, bytes, true)
    }

    fn read(
        &self,
        chain: &str,
        genesis: [u8; 32],
        version: u32,
        cmx: &str,
        bytes: &[u8],
        outgoing: bool,
    ) -> Result<Option<AssetOrchardViewedNote>, AssetOrchardError> {
        if !bytes.starts_with(ASSET_ORCHARD_NOTE_CIPHERTEXT_MAGIC)
            || bytes.len() < HEADER_BYTES + WRAP_BYTES + TAG_BYTES
            || bytes.len() > ASSET_ORCHARD_ENCRYPTED_OUTPUT_MAX_BYTES
        {
            return Ok(None);
        }
        let pool = AssetOrchardSwapAction::expected_pool_domain(chain, genesis, version)?;
        let epk_bytes = bytes[8..40].try_into().expect("checked header");
        let Some(epk) = Option::<pallas::Affine>::from(pallas::Affine::from_bytes(&epk_bytes))
            .filter(|p| !bool::from(p.is_identity()))
        else {
            return Ok(None);
        };
        let nonce = Nonce::from_slice(&bytes[40..HEADER_BYTES]);
        let (wrapped, body) = bytes[HEADER_BYTES..].split_at(WRAP_BYTES);
        let mut aad = note_encryption_aad(chain, genesis, version, cmx, &epk_bytes);
        aad.extend_from_slice(ASSET_ORCHARD_NOTE_CIPHERTEXT_MAGIC);
        let key = if outgoing {
            let wrapping = wrap_key(&self.ovk, &aad);
            let Ok(raw) = ChaCha20Poly1305::new((&*wrapping).into()).decrypt(
                nonce,
                Payload {
                    msg: wrapped,
                    aad: &aad,
                },
            ) else {
                return Ok(None);
            };
            let raw = Zeroizing::new(raw);
            Zeroizing::new(
                raw.as_slice()
                    .try_into()
                    .expect("authenticated 32 byte key"),
            )
        } else {
            let Some(ivk) = Option::<pallas::Scalar>::from(pallas::Scalar::from_repr(*self.ivk))
                .filter(|s| !bool::from(s.is_zero()))
            else {
                return Ok(None);
            };
            let shared = secret_curve_value((pallas::Point::from(epk) * ivk).to_affine());
            Zeroizing::new(note_encryption_key(
                chain,
                genesis,
                version,
                cmx,
                &epk_bytes,
                &self.pk_d.to_affine()?.to_bytes(),
                &Zeroizing::new(shared.0.to_bytes()),
                false,
            ))
        };
        aad.extend_from_slice(wrapped);
        let Ok(raw) = ChaCha20Poly1305::new((&*key).into()).decrypt(
            nonce,
            Payload {
                msg: body,
                aad: &aad,
            },
        ) else {
            return Ok(None);
        };
        let view: AssetOrchardViewedNote =
            serde_json::from_slice(&Zeroizing::new(raw)).map_err(|_| {
                AssetOrchardError::new("invalid_asset_orchard_note_plaintext", "invalid v2 note")
            })?;
        view.note
            .validate_for_asset(&view.asset_id, view.note.value)?;
        let rseed = fixed_lower_hex_array::<32>("asset_orchard_rseed", &view.rseed)?;
        let opening = view.note.to_note_opening()?;
        if (!outgoing && view.note.pk_d != self.pk_d)
            || *opening.psi != orchard_psi(&rseed, *opening.rho)?
            || *opening.rcm != orchard_rcm(&rseed, *opening.rho)?
            || view.note.cmx(pool)?.as_hex() != cmx
        {
            return Err(AssetOrchardError::new(
                "asset_orchard_note_ciphertext_commitment_mismatch",
                "invalid v2 opening",
            ));
        }
        Ok(Some(view))
    }
}

pub fn encrypt_asset_orchard_wallet_note(
    chain_id: &str,
    genesis_hash: [u8; 32],
    protocol_version: u32,
    note: &AssetOrchardWalletNote,
) -> Result<AssetOrchardBoundedBytes, AssetOrchardError> {
    encrypt_asset_orchard_wallet_note_with_rng(
        chain_id,
        genesis_hash,
        protocol_version,
        note,
        &outgoing_key(note),
        &mut OsRng,
    )
}

pub(crate) fn encrypt_asset_orchard_wallet_note_with_rng<R: RngCore + CryptoRng>(
    chain_id: &str,
    genesis_hash: [u8; 32],
    protocol_version: u32,
    note: &AssetOrchardWalletNote,
    ovk: &[u8; 32],
    rng: &mut R,
) -> Result<AssetOrchardBoundedBytes, AssetOrchardError> {
    let pool_domain =
        AssetOrchardSwapAction::expected_pool_domain(chain_id, genesis_hash, protocol_version)?;
    validate_asset_orchard_wallet_note_for_pool(note, pool_domain)?;

    encrypt_view(
        chain_id,
        genesis_hash,
        protocol_version,
        &AssetOrchardViewedNote::from(note),
        &transmission_key(note)?,
        ovk,
        rng,
    )
}

pub(crate) fn encrypt_view<R: RngCore + CryptoRng>(
    chain_id: &str,
    genesis_hash: [u8; 32],
    protocol_version: u32,
    note: &AssetOrchardViewedNote,
    transmission: &AssetOrchardPoint,
    ovk: &[u8; 32],
    rng: &mut R,
) -> Result<AssetOrchardBoundedBytes, AssetOrchardError> {
    let pool =
        AssetOrchardSwapAction::expected_pool_domain(chain_id, genesis_hash, protocol_version)?;
    note.note
        .validate_for_asset(&note.asset_id, note.note.value)?;
    let cmx = note.note.cmx(pool)?;
    let g_d = secret_curve_value(note.note.g_d.to_affine()?);
    let pk_d = secret_curve_value(note.note.pk_d.to_affine()?);
    let esk = secret_curve_value(loop {
        let candidate = pallas::Scalar::random(&mut *rng);
        if !bool::from(candidate.is_zero()) {
            break candidate;
        }
    });
    let epk = (pallas::Point::from(g_d.0) * esk.0).to_affine();
    if bool::from(epk.is_identity()) {
        return Err(AssetOrchardError::new(
            "invalid_asset_orchard_note_ephemeral_key",
            "asset-orchard note encryption derived an identity ephemeral key",
        ));
    }
    let shared =
        secret_curve_value((pallas::Point::from(transmission.to_affine()?) * esk.0).to_affine());
    if bool::from(shared.0.is_identity()) {
        return Err(AssetOrchardError::new(
            "invalid_asset_orchard_note_shared_secret",
            "asset-orchard note encryption derived an identity shared secret",
        ));
    }

    let epk_bytes = epk.to_bytes();
    let pk_d_bytes = Zeroizing::new(pk_d.0.to_bytes());
    let shared_bytes = Zeroizing::new(shared.0.to_bytes());
    let key = Zeroizing::new(note_encryption_key(
        chain_id,
        genesis_hash,
        protocol_version,
        cmx.as_hex(),
        &epk_bytes,
        &pk_d_bytes,
        &shared_bytes,
        false,
    ));
    let mut aad = note_encryption_aad(
        chain_id,
        genesis_hash,
        protocol_version,
        cmx.as_hex(),
        &epk_bytes,
    );
    let plaintext = Zeroizing::new(serde_json::to_vec(note).map_err(|error| {
        AssetOrchardError::new(
            "asset_orchard_note_plaintext_serialization_failed",
            error.to_string(),
        )
    })?);
    let mut nonce = [0u8; NONCE_BYTES];
    rng.fill_bytes(&mut nonce);
    aad.extend_from_slice(ASSET_ORCHARD_NOTE_CIPHERTEXT_MAGIC);
    let wrapping = wrap_key(ovk, &aad);
    let wrapped = ChaCha20Poly1305::new((&*wrapping).into())
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: &*key,
                aad: &aad,
            },
        )
        .map_err(|_| {
            AssetOrchardError::new("asset_orchard_wrap_failed", "outgoing key wrap failed")
        })?;
    aad.extend_from_slice(&wrapped);
    let cipher = ChaCha20Poly1305::new((&*key).into());
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: &plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| {
            AssetOrchardError::new(
                "asset_orchard_note_encryption_failed",
                "asset-orchard note encryption failed",
            )
        })?;
    let mut encoded = Vec::with_capacity(HEADER_BYTES + WRAP_BYTES + ciphertext.len());
    encoded.extend_from_slice(ASSET_ORCHARD_NOTE_CIPHERTEXT_MAGIC);
    encoded.extend_from_slice(&epk_bytes);
    encoded.extend_from_slice(&nonce);
    encoded.extend_from_slice(&wrapped);
    encoded.extend_from_slice(&ciphertext);
    AssetOrchardBoundedBytes::from_bytes(&encoded, ASSET_ORCHARD_ENCRYPTED_OUTPUT_MAX_BYTES)
}

pub fn decrypt_asset_orchard_wallet_note(
    chain_id: &str,
    genesis_hash: [u8; 32],
    protocol_version: u32,
    note_seed_hex: &str,
    expected_output_commitment: &str,
    encrypted_output: &[u8],
) -> Result<Option<AssetOrchardWalletNote>, AssetOrchardError> {
    if encrypted_output.starts_with(ASSET_ORCHARD_NOTE_CIPHERTEXT_MAGIC) {
        let view_key = AssetOrchardViewingKey::from_seed(note_seed_hex)?;
        let Some(view) = view_key.incoming(
            chain_id,
            genesis_hash,
            protocol_version,
            expected_output_commitment,
            encrypted_output,
        )?
        else {
            return Ok(None);
        };
        let wallet = build_asset_orchard_wallet_note_with_rho(
            chain_id,
            genesis_hash,
            protocol_version,
            &view.asset_id,
            view.note.value,
            note_seed_hex,
            view.note.rho.to_field()?,
        )?;
        if wallet.note != view.note
            || wallet.rseed != view.rseed
            || wallet.output_commitment.as_hex() != expected_output_commitment
        {
            return Err(AssetOrchardError::new(
                "asset_orchard_note_ciphertext_recipient_mismatch",
                "v2 opening is not controlled by the scanning seed",
            ));
        }
        return Ok(Some(wallet));
    }
    // Only the seed holder may read historical wallet-bearing ciphertexts.
    if encrypted_output.len() < HEADER_BYTES + TAG_BYTES
        || !encrypted_output.starts_with(LEGACY_MAGIC)
    {
        return Err(AssetOrchardError::new(
            "invalid_asset_orchard_note_ciphertext",
            "invalid legacy envelope",
        ));
    }
    let epk_start = ASSET_ORCHARD_NOTE_CIPHERTEXT_MAGIC.len();
    let nonce_start = epk_start + EPK_BYTES;
    let ciphertext_start = nonce_start + NONCE_BYTES;
    let epk_bytes: [u8; EPK_BYTES] = encrypted_output[epk_start..nonce_start]
        .try_into()
        .expect("checked AssetOrchard ciphertext header");
    let epk = Option::<pallas::Affine>::from(pallas::Affine::from_bytes(&epk_bytes)).ok_or_else(
        || {
            AssetOrchardError::new(
                "invalid_asset_orchard_note_ephemeral_key",
                "asset-orchard encrypted output has a non-canonical ephemeral key",
            )
        },
    )?;
    if bool::from(epk.is_identity()) {
        return Err(AssetOrchardError::new(
            "invalid_asset_orchard_note_ephemeral_key",
            "asset-orchard encrypted output has an identity ephemeral key",
        ));
    }

    let ivk = asset_orchard_incoming_viewing_key_from_seed(note_seed_hex)?;
    let shared = secret_curve_value((pallas::Point::from(epk) * *ivk).to_affine());
    let pool_domain =
        AssetOrchardSwapAction::expected_pool_domain(chain_id, genesis_hash, protocol_version)?;
    let template = build_asset_orchard_wallet_note_with_rho(
        chain_id,
        genesis_hash,
        protocol_version,
        "scan-placeholder",
        1,
        note_seed_hex,
        pallas::Base::one(),
    )?;
    let pk_d_bytes = Zeroizing::new(template.note.pk_d.to_affine()?.to_bytes());
    let shared_bytes = Zeroizing::new(shared.0.to_bytes());
    let key = Zeroizing::new(note_encryption_key(
        chain_id,
        genesis_hash,
        protocol_version,
        expected_output_commitment,
        &epk_bytes,
        &pk_d_bytes,
        &shared_bytes,
        true,
    ));
    let aad = note_encryption_aad(
        chain_id,
        genesis_hash,
        protocol_version,
        expected_output_commitment,
        &epk_bytes,
    );
    let cipher = ChaCha20Poly1305::new((&*key).into());
    let Some(plaintext) = cipher
        .decrypt(
            Nonce::from_slice(&encrypted_output[nonce_start..ciphertext_start]),
            Payload {
                msg: &encrypted_output[ciphertext_start..],
                aad: &aad,
            },
        )
        .ok()
    else {
        return Ok(None);
    };
    let plaintext = Zeroizing::new(plaintext);
    // The typed copies (`note`, `template`, `expected`) wipe their opening and keys on drop.
    let note: AssetOrchardWalletNote = serde_json::from_slice(&plaintext).map_err(|error| {
        AssetOrchardError::new(
            "invalid_asset_orchard_note_plaintext",
            format!("decrypted asset-orchard note is invalid: {error}"),
        )
    })?;
    validate_asset_orchard_wallet_note_for_pool(&note, pool_domain)?;
    if note.output_commitment.as_hex() != expected_output_commitment {
        return Err(AssetOrchardError::new(
            "asset_orchard_note_ciphertext_commitment_mismatch",
            "decrypted asset-orchard note does not match the chain output commitment",
        ));
    }
    let rho = secret_curve_value(note.note.rho.to_field()?);
    let expected = build_asset_orchard_wallet_note_with_rho(
        chain_id,
        genesis_hash,
        protocol_version,
        &note.asset_id,
        note.value,
        note_seed_hex,
        rho.0,
    )?;
    if note != expected {
        return Err(AssetOrchardError::new(
            "asset_orchard_note_ciphertext_recipient_mismatch",
            "decrypted asset-orchard note is not controlled by the scanning key",
        ));
    }
    Ok(Some(note))
}

fn note_encryption_key(
    chain_id: &str,
    genesis_hash: [u8; 32],
    protocol_version: u32,
    output_commitment: &str,
    epk: &[u8; 32],
    pk_d: &[u8; 32],
    shared: &[u8; 32],
    legacy: bool,
) -> [u8; 32] {
    let mut hasher = Sha3_256::new();
    Digest::update(
        &mut hasher,
        if legacy {
            KDF_DOMAIN
        } else {
            b"postfiat.asset_orchard.note_encryption.kdf.v2"
        },
    );
    hash_context(
        &mut hasher,
        chain_id,
        genesis_hash,
        protocol_version,
        output_commitment,
        epk,
    );
    Digest::update(&mut hasher, pk_d);
    Digest::update(&mut hasher, shared);
    hasher.finalize().into()
}

fn note_encryption_aad(
    chain_id: &str,
    genesis_hash: [u8; 32],
    protocol_version: u32,
    output_commitment: &str,
    epk: &[u8; 32],
) -> Vec<u8> {
    let mut aad = Vec::new();
    aad.extend_from_slice(AAD_DOMAIN);
    aad.extend_from_slice(&(chain_id.len() as u32).to_le_bytes());
    aad.extend_from_slice(chain_id.as_bytes());
    aad.extend_from_slice(&genesis_hash);
    aad.extend_from_slice(&protocol_version.to_le_bytes());
    aad.extend_from_slice(&(output_commitment.len() as u32).to_le_bytes());
    aad.extend_from_slice(output_commitment.as_bytes());
    aad.extend_from_slice(epk);
    aad
}

fn hash_context(
    hasher: &mut Sha3_256,
    chain_id: &str,
    genesis_hash: [u8; 32],
    protocol_version: u32,
    output_commitment: &str,
    epk: &[u8; 32],
) {
    Digest::update(hasher, (chain_id.len() as u32).to_le_bytes());
    Digest::update(hasher, chain_id.as_bytes());
    Digest::update(hasher, genesis_hash);
    Digest::update(hasher, protocol_version.to_le_bytes());
    Digest::update(hasher, (output_commitment.len() as u32).to_le_bytes());
    Digest::update(hasher, output_commitment.as_bytes());
    Digest::update(hasher, epk);
}

#[cfg(test)]
mod tests {
    use postfiat_crypto_provider::bytes_to_hex;
    use rand::{rngs::StdRng, SeedableRng};

    use super::*;

    #[test]
    fn recipient_recovers_note_from_chain_ciphertext_without_note_file() {
        let chain_id = "postfiat-note-encryption-test";
        let genesis_hash = [7u8; 32];
        let protocol_version = 1;
        let seed = bytes_to_hex(&[11u8; 32]);
        let note = crate::build_asset_orchard_wallet_note(
            chain_id,
            genesis_hash,
            protocol_version,
            "asset-secret-label",
            42,
            &seed,
        )
        .expect("build recipient note");
        let mut rng = StdRng::from_seed([13u8; 32]);
        let encrypted = encrypt_asset_orchard_wallet_note_with_rng(
            chain_id,
            genesis_hash,
            protocol_version,
            &note,
            &outgoing_key(&note),
            &mut rng,
        )
        .expect("encrypt recipient note")
        .to_bytes()
        .expect("ciphertext bytes");

        assert!(encrypted.starts_with(b"PFAOENC2"));
        let view = AssetOrchardViewingKey::from_seed(&seed).unwrap();
        assert!(
            *view.ivk
                != asset_orchard_incoming_viewing_key_from_seed(&seed)
                    .unwrap()
                    .to_repr()
        );
        let exported = serde_json::to_string(&view).unwrap();
        assert!(!exported.contains(note.spend_auth_signing_key.as_str()));
        let view: AssetOrchardViewingKey = serde_json::from_str(&exported).unwrap();
        let cmx = note.output_commitment.as_hex();
        let incoming = view
            .incoming(chain_id, genesis_hash, 1, cmx, &encrypted)
            .unwrap()
            .unwrap();
        assert!(incoming == AssetOrchardViewedNote::from(&note));
        let plaintext = serde_json::to_string(&incoming).unwrap();
        for forbidden in [
            "spend_auth_signing_key",
            "nk",
            "rivk",
            note.spend_auth_signing_key.as_str(),
            note.nk.as_hex(),
            note.rivk.as_str(),
        ] {
            assert!(!plaintext.contains(forbidden));
        }
        assert!(view
            .incoming("wrong", genesis_hash, 1, cmx, &encrypted)
            .unwrap()
            .is_none());
        assert!(view
            .outgoing(chain_id, genesis_hash, 1, cmx, &encrypted)
            .unwrap()
            .is_some());
        assert!(!encrypted
            .windows(b"asset-secret-label".len())
            .any(|window| window == b"asset-secret-label"));
        assert!(!encrypted
            .windows(note.output_commitment.as_hex().len())
            .any(|window| window == note.output_commitment.as_hex().as_bytes()));

        let recovered = decrypt_asset_orchard_wallet_note(
            chain_id,
            genesis_hash,
            protocol_version,
            &seed,
            note.output_commitment.as_hex(),
            &encrypted,
        )
        .expect("scan ciphertext")
        .expect("recipient match");
        assert_eq!(recovered, note);

        let wrong_seed = bytes_to_hex(&[12u8; 32]);
        assert!(decrypt_asset_orchard_wallet_note(
            chain_id,
            genesis_hash,
            protocol_version,
            &wrong_seed,
            note.output_commitment.as_hex(),
            &encrypted,
        )
        .expect("wrong recipient scan")
        .is_none());

        let mut tampered = encrypted;
        *tampered.last_mut().expect("ciphertext byte") ^= 1;
        assert!(decrypt_asset_orchard_wallet_note(
            chain_id,
            genesis_hash,
            protocol_version,
            &seed,
            note.output_commitment.as_hex(),
            &tampered,
        )
        .expect("tampered scan")
        .is_none());
    }

    #[test]
    fn note_ciphertext_bytes_are_pinned() {
        let chain_id = "postfiat-note-encryption-test";
        let genesis_hash = [7u8; 32];
        let seed = bytes_to_hex(&[11u8; 32]);
        let note = crate::build_asset_orchard_wallet_note(
            chain_id,
            genesis_hash,
            1,
            "asset-secret-label",
            42,
            &seed,
        )
        .expect("build recipient note");
        let encrypted = encrypt_asset_orchard_wallet_note_with_rng(
            chain_id,
            genesis_hash,
            1,
            &note,
            &outgoing_key(&note),
            &mut StdRng::from_seed([13u8; 32]),
        )
        .expect("encrypt recipient note")
        .to_bytes()
        .expect("ciphertext bytes");
        let legacy =
            postfiat_crypto_provider::hex_to_bytes(include_str!("legacy_note_test.hex").trim())
                .unwrap();
        assert_eq!(
            bytes_to_hex(&Sha3_256::digest(&legacy)),
            "1df41ba0f38a66decb84814ec9c29f3088976b6a2f4b258693bf2c2df4d5c4d7"
        );
        assert_eq!(
            decrypt_asset_orchard_wallet_note(
                chain_id,
                genesis_hash,
                1,
                &seed,
                note.output_commitment.as_hex(),
                &legacy
            )
            .unwrap()
            .unwrap(),
            note
        );
        assert!(AssetOrchardViewingKey::from_seed(&seed)
            .unwrap()
            .incoming(
                chain_id,
                genesis_hash,
                1,
                note.output_commitment.as_hex(),
                &legacy
            )
            .unwrap()
            .is_none());
        assert_eq!(
            bytes_to_hex(&Sha3_256::digest(&encrypted)),
            "241db3d6237f3875fd64f1012a808e88eca4982b33589b7b8a8c5adf884924e6"
        );
        let recovered = decrypt_asset_orchard_wallet_note(
            chain_id,
            genesis_hash,
            1,
            &seed,
            note.output_commitment.as_hex(),
            &encrypted,
        )
        .expect("scan ciphertext")
        .expect("recipient match");
        assert!(recovered == note);
    }
}
