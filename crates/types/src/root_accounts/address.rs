use super::*;
use postfiat_crypto_provider::{bytes_to_hex, hex_to_bytes};
use sha3::{Digest, Sha3_256, Sha3_384};
use std::{fmt, str::FromStr};

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ChainHash {
    #[serde(rename = "SHA3-384")]
    Sha3_384,
    #[serde(rename = "SHA-384")]
    Sha384,
}
impl ChainHash {
    pub fn digest(self, pieces: &[&[u8]]) -> [u8; 48] {
        match self {
            Self::Sha3_384 => {
                let mut h = Sha3_384::new();
                for part in pieces {
                    h.update(part)
                }
                h.finalize().into()
            }
            Self::Sha384 => {
                use sha2::{Digest, Sha384};
                let mut h = Sha384::new();
                for part in pieces {
                    h.update(part)
                }
                h.finalize().into()
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RootAddress(pub [u8; 32]);
impl RootAddress {
    pub fn is_canonical(value: &str) -> bool {
        value.strip_prefix("pf").is_some_and(|digits| {
            digits.len() == 64
                && digits
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
    }

    pub fn derive(hash: ChainHash, public: &[u8; 64]) -> Self {
        let digest = hash.digest(&[
            b"postfiat.address.v2\0",
            ROOT.algorithm_id().as_bytes(),
            b"\0",
            public,
        ]);
        Self(digest[..32].try_into().expect("fixed hash prefix"))
    }
    pub fn checksummed(self) -> String {
        let lower = bytes_to_hex(&self.0);
        let mask = Sha3_256::new()
            .chain_update(b"postfiat.address.checksum.v2\0")
            .chain_update(lower.as_bytes())
            .finalize();
        let mut result = String::from("pf");
        for (i, byte) in lower.bytes().enumerate() {
            let bit = if i % 2 == 0 { 0x80 } else { 0x08 };
            result.push(if mask[i / 2] & bit != 0 {
                byte.to_ascii_uppercase()
            } else {
                byte
            } as char);
        }
        result
    }
}
impl fmt::Display for RootAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "pf{}", bytes_to_hex(&self.0))
    }
}
impl FromStr for RootAddress {
    type Err = &'static str;
    fn from_str(s: &str) -> Result<Self> {
        let digits = s.strip_prefix("pf").ok_or("address prefix")?;
        if digits.len() != 64 || !digits.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err("invalid address");
        }
        let id = Self(
            hex_to_bytes(digits)
                .map_err(|_| "invalid address")?
                .try_into()
                .map_err(|_| "address length")?,
        );
        if digits.bytes().any(|c| c.is_ascii_uppercase()) && id.checksummed() != s {
            return Err("address checksum");
        }
        Ok(id)
    }
}
