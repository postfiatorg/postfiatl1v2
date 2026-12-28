//! Deterministic identity state for replay at a trusted ledger snapshot.
//! No LLM input, network calls, system clock or implicit admission authority.

mod credential;
mod did;
mod registry;
pub use credential::*;
pub use did::*;
pub use registry::*;

use chrono::DateTime;
use postfiat_crypto_provider::{
    bytes_to_hex, hex_to_bytes, ml_dsa_65_verify_with_context, ML_DSA_65_SIGNATURE_BYTES,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidDid,
    NotFound,
    Deactivated,
    InvalidKey,
    Conflict,
    InvalidProof,
    InvalidDocument,
    OutsideValidity,
    StatusUnavailable,
    Revoked,
    Unregistered,
    UntrustedIssuer,
    MissingClaim,
}

fn timestamp(text: &str) -> Result<i64, Error> {
    let time = DateTime::parse_from_rfc3339(text).map_err(|_| Error::InvalidDocument)?;
    if text.len() != 20
        || !text.ends_with('Z')
        || text.as_bytes()[10] != b'T'
        || time.timestamp_subsec_nanos() != 0
    {
        return Err(Error::InvalidDocument);
    }
    Ok(time.timestamp())
}

fn token(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn verify(key: &[u8], bytes: &[u8], context: &[u8], signature: &str) -> Result<(), Error> {
    if signature.len() != ML_DSA_65_SIGNATURE_BYTES * 2 {
        return Err(Error::InvalidProof);
    }
    let raw = hex_to_bytes(signature).map_err(|_| Error::InvalidProof)?;
    if bytes_to_hex(&raw) != signature || !ml_dsa_65_verify_with_context(key, bytes, &raw, context)
    {
        return Err(Error::InvalidProof);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
