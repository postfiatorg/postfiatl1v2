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
    pub fn intent_digest(self, body: &[u8]) -> Option<[u8; 48]> {
        let len = u32::try_from(body.len()).ok()?.to_be_bytes();
        Some(self.digest(&[b"\x09postfiat.tx-intent.v2", &len, body]))
    }

    pub fn object_digest(self, domain: &[u8], intent: &[u8]) -> [u8; 48] {
        self.digest(&[b"\x0e", domain, intent])
    }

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

/// The source intent of a public object created by a root-authorized account operation.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AccountIntent {
    pub chain_hash: ChainHash,
    pub id: String,
}
impl AccountIntent {
    pub fn from_root(
        source: &str,
        public_hex: &str,
        body: impl FnOnce() -> Vec<u8>,
    ) -> Option<Self> {
        if !cfg!(feature = "new-devnet-accounts") || !RootAddress::is_canonical(source) {
            return None;
        }
        if public_hex.len() != ROOT.public_key_len() * 2 {
            return None;
        }
        let key: [u8; 64] = hex_to_bytes(public_hex).ok()?.try_into().ok()?;
        let chain_hash = [ChainHash::Sha3_384, ChainHash::Sha384]
            .into_iter()
            .find(|hash| RootAddress::derive(*hash, &key).to_string() == source)?;
        let id = bytes_to_hex(&chain_hash.intent_digest(&body())?);
        Some(Self { chain_hash, id })
    }

    pub fn object_id(&self, domain: &[u8]) -> std::result::Result<String, String> {
        if self.id.len() != 96
            || !self
                .id
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err("invalid object creation intent digest".into());
        }
        let digest = hex_to_bytes(&self.id).map_err(|e| e.to_string())?;
        Ok(bytes_to_hex(
            &self.chain_hash.object_digest(domain, &digest),
        ))
    }
}

#[cfg(all(test, feature = "new-devnet-accounts"))]
#[test]
fn account_intents_bind_the_network_hash_and_object_domain() {
    let key = [17; 64];
    for hash in [ChainHash::Sha3_384, ChainHash::Sha384] {
        let owner = RootAddress::derive(hash, &key).to_string();
        let intent =
            AccountIntent::from_root(&owner, &bytes_to_hex(&key), || b"body".to_vec()).unwrap();
        assert_eq!(intent.chain_hash, hash);
        assert_eq!(
            intent.id,
            bytes_to_hex(&hash.digest(&[b"\x09postfiat.tx-intent.v2", &[0, 0, 0, 4], b"body"]))
        );
        assert_ne!(
            intent.object_id(b"postfiat.offer.v2"),
            intent.object_id(b"postfiat.escrow.v2")
        );
        assert!(AccountIntent::from_root(&owner, &bytes_to_hex(&[18; 64]), Vec::new).is_none());
    }
}

/// Public metadata needed to look up an everyday intent without loading a ledger.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EverydayIntent {
    pub chain_hash: ChainHash,
    pub epoch: u64,
}

impl Default for EverydayIntent {
    fn default() -> Self {
        Self {
            chain_hash: ChainHash::Sha3_384,
            epoch: 1,
        }
    }
}

impl From<u64> for EverydayIntent {
    fn from(epoch: u64) -> Self {
        Self {
            epoch,
            ..Self::default()
        }
    }
}

impl EverydayIntent {
    pub fn append_signed(self, bytes: &mut Vec<u8>) {
        if self != Self::default() {
            self.append_to(bytes);
        }
    }

    fn append_to(self, bytes: &mut Vec<u8>) {
        bytes.extend_from_slice(b"postfiat.everyday.intent.v2\0");
        bytes.push(match self.chain_hash {
            ChainHash::Sha3_384 => 0,
            ChainHash::Sha384 => 1,
        });
        bytes.extend_from_slice(&self.epoch.to_be_bytes());
    }

    pub fn id(self, source: &str, algorithm: &str, body: &[u8]) -> Option<[u8; 48]> {
        if !cfg!(feature = "new-devnet-accounts")
            || !RootAddress::is_canonical(source)
            || everyday_scheme(algorithm).is_none()
            || self.epoch == 0
        {
            return None;
        }
        let mut intent = Vec::new();
        self.append_to(&mut intent);
        intent.extend_from_slice(algorithm.as_bytes());
        intent.push(0);
        intent.extend_from_slice(body);
        self.chain_hash.intent_digest(&intent)
    }
}
