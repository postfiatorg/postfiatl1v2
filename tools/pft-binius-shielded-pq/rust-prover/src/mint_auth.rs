//! Outer R0 deposit authorization and PFSH03 per-input external ML-DSA-65 spend authorization.
//! Only public keys and signatures travel on the wire; the deposit account address is derived
//! exactly as in crates/crypto_provider.
use crate::shake256::{
    owner_addr, pk_hash, spend_dsa_seed, spend_r_pk, ADDR_BYTES, OWNER_SECRET_BYTES, PK_HASH_BYTES,
};
use fips204::{
    ml_dsa_65,
    traits::{KeyGen, SerDes, Signer, Verifier},
};
use rand::{rngs::OsRng, RngCore};
use sha2::{Digest, Sha384};
use sha3::Sha3_384;

const CONTEXT: &[u8] = b"postfiat-l1-v2/tx/v1";

pub use crate::wire::{MintAuth, SpendAuth};

fn signing_randomness() -> [u8; 32] {
    let mut rnd = [0; 32];
    loop {
        OsRng.fill_bytes(&mut rnd);
        if rnd != [0; 32] {
            return rnd;
        }
    }
}

impl MintAuth {
    pub fn source(&self) -> String {
        source(&self.public_key)
    }

    pub fn sign(key: &ml_dsa_65::PrivateKey, tx_ctx: &[u8; 48]) -> Result<Self, String> {
        Self::sign_with_seed(key, tx_ctx, &signing_randomness())
    }

    /// Reproducible signatures for published test vectors.
    pub fn sign_deterministic(
        key: &ml_dsa_65::PrivateKey,
        tx_ctx: &[u8; 48],
    ) -> Result<Self, String> {
        Self::sign_with_seed(key, tx_ctx, &[0; 32])
    }

    fn sign_with_seed(
        key: &ml_dsa_65::PrivateKey,
        tx_ctx: &[u8; 48],
        rnd: &[u8; 32],
    ) -> Result<Self, String> {
        let public_key = key.get_public_key().into_bytes();
        let signature = key
            .try_sign_with_seed(rnd, &digest(&public_key, tx_ctx), CONTEXT)
            .map_err(str::to_owned)?;
        Ok(Self {
            public_key,
            signature,
        })
    }

    pub fn verify(&self, tx_ctx: &[u8; 48]) -> bool {
        ml_dsa_65::PublicKey::try_from_bytes(self.public_key)
            .is_ok_and(|pk| pk.verify(&digest(&self.public_key, tx_ctx), &self.signature, CONTEXT))
    }
}

impl SpendAuth {
    pub fn pk_hash(&self) -> [u8; PK_HASH_BYTES] {
        pk_hash(&self.public_key)
    }

    pub fn sign(
        slot: u8,
        key: &ml_dsa_65::PrivateKey,
        statement_ctx: &[u8; 48],
    ) -> Result<Self, String> {
        Self::sign_with_seed(slot, key, statement_ctx, &signing_randomness())
    }

    /// Reproducible signatures for published test vectors.
    pub fn sign_deterministic(
        slot: u8,
        key: &ml_dsa_65::PrivateKey,
        statement_ctx: &[u8; 48],
    ) -> Result<Self, String> {
        Self::sign_with_seed(slot, key, statement_ctx, &[0; 32])
    }

    fn sign_with_seed(
        slot: u8,
        key: &ml_dsa_65::PrivateKey,
        statement_ctx: &[u8; 48],
        rnd: &[u8; 32],
    ) -> Result<Self, String> {
        let public_key = key.get_public_key().into_bytes();
        let pk_h = pk_hash(&public_key);
        let msg = spend_auth_digest(slot, &pk_h, statement_ctx);
        let signature = key
            .try_sign_with_seed(rnd, &msg, CONTEXT)
            .map_err(str::to_owned)?;
        Ok(Self {
            public_key,
            signature,
        })
    }

    pub fn verify(&self, slot: u8, statement_ctx: &[u8; 48]) -> bool {
        let pk_h = self.pk_hash();
        let msg = spend_auth_digest(slot, &pk_h, statement_ctx);
        ml_dsa_65::PublicKey::try_from_bytes(self.public_key)
            .is_ok_and(|pk| pk.verify(&msg, &self.signature, CONTEXT))
    }
}

/// Deterministically derive the domain-separated ML-DSA-65 spend keypair, pk_hash, and r_pk
/// from a 48-byte spend secret.
pub fn spend_keypair_from_secret(
    spend_secret: &[u8; OWNER_SECRET_BYTES],
) -> (
    ml_dsa_65::PublicKey,
    ml_dsa_65::PrivateKey,
    [u8; PK_HASH_BYTES],
    [u8; OWNER_SECRET_BYTES],
) {
    let seed = spend_dsa_seed(spend_secret);
    let (pk, sk) = ml_dsa_65::KG::keygen_from_seed(&seed);
    let pk_h = pk_hash(&pk.clone().into_bytes());
    let r_pk = spend_r_pk(spend_secret);
    (pk, sk, pk_h, r_pk)
}

/// Convenience helper computing the blinded note address `A = H_A(pk_hash, r_pk)` from `spend_secret`.
pub fn owner_addr_for_secret(spend_secret: &[u8; OWNER_SECRET_BYTES]) -> [u8; ADDR_BYTES] {
    let (_, _, pk_h, r_pk) = spend_keypair_from_secret(spend_secret);
    owner_addr(&pk_h, &r_pk)
}

pub fn spend_auth_digest(
    slot: u8,
    pk_h: &[u8; PK_HASH_BYTES],
    statement_ctx: &[u8; 48],
) -> [u8; 48] {
    Sha384::new()
        .chain_update(b"PFT-SH-SPEND-AUTH-V3")
        .chain_update([slot])
        .chain_update(pk_h)
        .chain_update(statement_ctx)
        .finalize()
        .into()
}

fn source(pk: &[u8; ml_dsa_65::PK_LEN]) -> String {
    let address = Sha3_384::new()
        .chain_update(b"postfiat.address.v1\0")
        .chain_update(pk)
        .finalize();
    format!("pf{}", hex::encode(&address[..20]))
}

fn digest(pk: &[u8; ml_dsa_65::PK_LEN], tx_ctx: &[u8; 48]) -> [u8; 48] {
    Sha384::new()
        .chain_update(b"PFT-SH-MINT-AUTH-V2")
        .chain_update(source(pk))
        .chain_update(tx_ctx)
        .finalize()
        .into()
}
