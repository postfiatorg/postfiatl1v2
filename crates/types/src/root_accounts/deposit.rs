//! Role-separated account witnesses for direct deposit operations.
use super::{Result, EVERYDAY, ROOT};

pub const CONTEXT: &[u8] = b"postfiat-l1-v2/deposit/v2";

pub struct DepositWitness<'a> {
    pub epoch: u64,
    pub root_key: &'a [u8],
    pub everyday: Option<&'a [u8]>,
    pub root: &'a [u8],
}

impl<'a> DepositWitness<'a> {
    pub fn decode(bytes: &'a [u8]) -> Result<Self> {
        Self::decode_tag(bytes, b"PFD2")
    }

    pub fn decode_object(bytes: &'a [u8]) -> Result<Self> {
        Self::decode_tag(bytes, b"PFO2")
    }

    fn decode_tag(bytes: &'a [u8], tag: &[u8; 4]) -> Result<Self> {
        let (header, rest) = bytes.split_at_checked(13).ok_or("short deposit witness")?;
        if &header[..4] != tag {
            return Err("invalid deposit witness version");
        }
        let epoch = u64::from_be_bytes(header[5..].try_into().map_err(|_| "invalid epoch")?);
        let (root_key, rest) = rest
            .split_at_checked(ROOT.public_key_len())
            .ok_or("short root key")?;
        let (everyday, root) = match header[4] {
            2 => {
                let len = rest
                    .len()
                    .checked_sub(ROOT.signature_len())
                    .ok_or("short signature")?;
                if len != EVERYDAY.signature_len() && len != super::SUCCESSOR.signature_len() {
                    return Err("invalid everyday signature width");
                }
                let (day, root) = rest
                    .split_at_checked(len)
                    .ok_or("short everyday signature")?;
                (Some(day), root)
            }
            3 => (None, rest),
            _ => return Err("invalid deposit authority mode"),
        };
        if root.len() != ROOT.signature_len() {
            return Err("invalid root signature size");
        }
        Ok(Self {
            epoch,
            root_key,
            everyday,
            root,
        })
    }

    pub fn intent_body(&self, body: &[u8]) -> Vec<u8> {
        let mut unsigned = vec![if self.everyday.is_some() { 2 } else { 3 }];
        unsigned.extend(self.epoch.to_be_bytes());
        unsigned.extend((body.len() as u64).to_be_bytes());
        unsigned.extend(body);
        unsigned
    }

    pub fn intent_id(&self, source: &str, body: &[u8]) -> Option<[u8; 48]> {
        let key = self.root_key.try_into().ok()?;
        [super::ChainHash::Sha384, super::ChainHash::Sha3_384]
            .into_iter()
            .find(|hash| super::RootAddress::derive(*hash, key).to_string() == source)?
            .intent_digest(&self.intent_body(body))
    }

    pub fn encode(&self) -> Vec<u8> {
        self.encode_tag(b"PFD2")
    }

    pub fn encode_object(&self) -> Vec<u8> {
        self.encode_tag(b"PFO2")
    }

    fn encode_tag(&self, tag: &[u8; 4]) -> Vec<u8> {
        let mut out = tag.to_vec();
        out.push(if self.everyday.is_some() { 2 } else { 3 });
        out.extend(self.epoch.to_be_bytes());
        out.extend(self.root_key);
        if let Some(signature) = self.everyday {
            out.extend(signature);
        }
        out.extend(self.root);
        out
    }
}

pub fn signing_bytes(body: &[u8], epoch: u64, dual: bool, slot: u8) -> Vec<u8> {
    let mut out = vec![slot, if dual { 2 } else { 3 }];
    out.extend(epoch.to_be_bytes());
    out.extend((body.len() as u64).to_be_bytes());
    out.extend(body);
    out
}

/// The two ML public keys in a direct deposit already occupy several JSON
/// kilobytes. Keep the framed witnesses compact in human-readable transports.
pub mod wire_signature {
    use super::DepositWitness;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use serde::{de::Error, Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(
        value: &[u8],
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        if serializer.is_human_readable() && DepositWitness::decode(value).is_ok() {
            serializer.serialize_str(&format!("PFD2:{}", STANDARD.encode(value)))
        } else if cfg!(feature = "new-devnet-accounts")
            && serializer.is_human_readable()
            && DepositWitness::decode_object(value).is_ok()
        {
            serializer.serialize_str(&format!("PFO2:{}", STANDARD.encode(value)))
        } else {
            value.serialize(serializer)
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Vec<u8>, D::Error> {
        if !deserializer.is_human_readable() {
            return Vec::deserialize(deserializer);
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Wire {
            Bytes(Vec<u8>),
            Framed(String),
        }
        match Wire::deserialize(deserializer)? {
            Wire::Bytes(bytes) => Ok(bytes),
            Wire::Framed(value) => {
                let (tag, encoded) = value
                    .split_once(':')
                    .ok_or_else(|| D::Error::custom("unknown account witness encoding"))?;
                if tag != "PFD2" && !(cfg!(feature = "new-devnet-accounts") && tag == "PFO2") {
                    return Err(D::Error::custom("unknown account witness encoding"));
                }
                let max = 13
                    + super::ROOT.public_key_len()
                    + super::ROOT.signature_len()
                    + crate::root_accounts::SUCCESSOR.signature_len();
                if encoded.len() > max.div_ceil(3) * 4 {
                    return Err(D::Error::custom("deposit witness exceeds its bound"));
                }
                let bytes = STANDARD.decode(encoded).map_err(D::Error::custom)?;
                if tag == "PFD2" {
                    DepositWitness::decode(&bytes)
                } else {
                    DepositWitness::decode_object(&bytes)
                }
                .map_err(D::Error::custom)?;
                Ok(bytes)
            }
        }
    }
}

#[cfg(all(test, feature = "new-devnet-accounts"))]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};

    #[derive(Serialize, Deserialize)]
    struct Wire(#[serde(with = "wire_signature")] Vec<u8>);

    #[test]
    fn direct_deposit_witness_wire_preserves_bytes_and_bounds() {
        let day = vec![1; EVERYDAY.signature_len()];
        let root = vec![2; ROOT.signature_len()];
        let encoded = DepositWitness {
            epoch: 7,
            root_key: &[3; 64],
            everyday: Some(&day),
            root: &root,
        }
        .encode();
        let json = serde_json::to_string(&Wire(encoded.clone())).unwrap();
        assert!(json.len() < 50_000 && json.starts_with("\"PFD2:"));
        assert_eq!(serde_json::from_str::<Wire>(&json).unwrap().0, encoded);
        let mut malformed = encoded.clone();
        malformed.pop();
        assert!(DepositWitness::decode(&malformed).is_err());
        assert!(serde_json::from_str::<Wire>("\"PFD2:AAAA\"").is_err());
        let legacy = Wire(vec![1, 2, 3]);
        assert_eq!(serde_json::to_string(&legacy).unwrap(), "[1,2,3]");
    }
}
