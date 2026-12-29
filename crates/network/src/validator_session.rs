//! Shared R7 ephemeral key exchange and directional record protection.
//! The caller authenticates the transcript and supplies the framing-specific AAD.
use aws_lc_rs::{aead, digest, hkdf, kem};
use postfiat_crypto_provider::mlkem::MlKem;

pub const HELLO_V2: &str = "postfiat-validator-session-mldsa-v2";
pub type MlKemKeyPair = (kem::DecapsulationKey, Vec<u8>);

/// AWS-LC owns and clears the ephemeral private key and shared secret.
pub fn generate_ml_kem_1024() -> Result<MlKemKeyPair, String> {
    let dk = kem::DecapsulationKey::generate(&kem::ML_KEM_1024).map_err(|e| e.to_string())?;
    MlKem::Kem1024.check_private(dk.key_bytes().map_err(|e| e.to_string())?.as_ref())?;
    let ek = dk
        .encapsulation_key()
        .and_then(|k| k.key_bytes())
        .map_err(|e| e.to_string())?;
    MlKem::Kem1024.check_public(ek.as_ref())?;
    Ok((dk, ek.as_ref().to_vec()))
}

pub fn encapsulate_ml_kem_1024(public: &[u8]) -> Result<(Vec<u8>, kem::SharedSecret), String> {
    MlKem::Kem1024.check_public(public)?;
    let ek = kem::EncapsulationKey::new(&kem::ML_KEM_1024, public).map_err(|e| e.to_string())?;
    let (ct, secret) = ek.encapsulate().map_err(|e| e.to_string())?;
    Ok((ct.as_ref().to_vec(), secret))
}

pub fn decapsulate_ml_kem_1024(
    dk: &kem::DecapsulationKey,
    ciphertext: &[u8],
) -> Result<kem::SharedSecret, String> {
    MlKem::Kem1024.check_ciphertext(ciphertext)?;
    dk.decapsulate(ciphertext.into()).map_err(|e| e.to_string())
}

struct Direction {
    key: aead::LessSafeKey,
    seq: u64,
}

impl Direction {
    fn new(prk: &hkdf::Prk, hello: &str, label: &[u8]) -> Result<Self, String> {
        let info = [hello.as_bytes(), label];
        let okm = prk
            .expand(&info, &aead::AES_256_GCM)
            .map_err(|e| e.to_string())?;
        let key = aead::UnboundKey::from(okm);
        Ok(Self {
            key: aead::LessSafeKey::new(key),
            seq: 0,
        })
    }
    fn next(&mut self) -> Result<aead::Nonce, String> {
        let seq = self.seq;
        self.seq = seq.checked_add(1).ok_or("validator session exhausted")?;
        let mut nonce = [0; 12];
        nonce[4..].copy_from_slice(&seq.to_be_bytes());
        Ok(aead::Nonce::assume_unique_for_key(nonce))
    }
}

pub struct DirectionalSession {
    outgoing: Direction,
    incoming: Direction,
}

impl DirectionalSession {
    pub fn new(hello: &str, secret: &[u8], transcript: &str, client: bool) -> Result<Self, String> {
        let salt = digest::digest(&digest::SHA384, transcript.as_bytes());
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA384, salt.as_ref()).extract(secret);
        let initiator = Direction::new(&prk, hello, b"initiator")?;
        let responder = Direction::new(&prk, hello, b"responder")?;
        let (outgoing, incoming) = if client {
            (initiator, responder)
        } else {
            (responder, initiator)
        };
        Ok(Self { outgoing, incoming })
    }

    pub fn seal_in_place_append_tag(
        &mut self,
        aad: &[u8],
        buf: &mut Vec<u8>,
    ) -> Result<(), String> {
        let nonce = self.outgoing.next()?;
        self.outgoing
            .key
            .seal_in_place_append_tag(nonce, aead::Aad::from(aad), buf)
            .map_err(|_| "validator session seal failed".into())
    }

    pub fn seal_in_place_separate_tag(
        &mut self,
        aad: &[u8],
        buf: &mut [u8],
    ) -> Result<aead::Tag, String> {
        let nonce = self.outgoing.next()?;
        self.outgoing
            .key
            .seal_in_place_separate_tag(nonce, aead::Aad::from(aad), buf)
            .map_err(|_| "validator session seal failed".into())
    }

    pub fn open_in_place<'a>(
        &mut self,
        aad: &[u8],
        buf: &'a mut [u8],
    ) -> Result<&'a mut [u8], String> {
        let nonce = self.incoming.next()?;
        self.incoming
            .key
            .open_in_place(nonce, aead::Aad::from(aad), buf)
            .map_err(|_| "validator session authentication failed".into())
    }

    #[cfg(test)]
    pub(crate) fn set_send_counter(&mut self, seq: u64) {
        self.outgoing.seq = seq;
    }
}
