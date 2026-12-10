//! A length-delimited FastPay receive descriptor for an independently held key.
use super::{RootAddress, EVERYDAY, SUCCESSOR};
use postfiat_crypto_provider::signature::{self, SignatureScheme};

const PREFIX: &[u8] = b"PFOBJ\x01";
const HEADER: usize = PREFIX.len() + 1 + 32;

pub fn max_descriptor_bytes() -> usize {
    HEADER + EVERYDAY.public_key_len()
}

pub struct ObjectKey<'a> {
    pub owner: RootAddress,
    pub scheme: SignatureScheme,
    pub public_key: &'a [u8],
}

impl<'a> ObjectKey<'a> {
    pub fn encoded_width(length: usize) -> bool {
        cfg!(feature = "new-devnet-accounts")
            && [EVERYDAY, SUCCESSOR]
                .iter()
                .any(|s| HEADER + s.public_key_len() == length)
    }

    pub fn decode(bytes: &'a [u8]) -> Option<Self> {
        if !Self::encoded_width(bytes.len()) {
            return None;
        }
        let payload = bytes.strip_prefix(PREFIX)?;
        let scheme = match payload[0] {
            1 => EVERYDAY,
            2 => SUCCESSOR,
            _ => return None,
        };
        let public_key = &payload[33..];
        if public_key.len() != scheme.public_key_len() {
            return None;
        }
        let owner = RootAddress(payload[1..33].try_into().ok()?);
        Some(Self {
            owner,
            scheme,
            public_key,
        })
    }

    pub fn encode(
        owner: RootAddress,
        scheme: SignatureScheme,
        public: &[u8],
    ) -> super::Result<Vec<u8>> {
        let tag = if scheme == EVERYDAY {
            1
        } else if scheme == SUCCESSOR {
            2
        } else {
            return Err("unsupported object key");
        };
        signature::validate_public_key(scheme, public).map_err(|_| "invalid object key")?;
        Ok([PREFIX, &[tag], &owner.0, public].concat())
    }

    /// Both owner slots sign the entire descriptor as well as the original order.
    pub fn order_message(encoded: &[u8], order: &[u8]) -> Vec<u8> {
        [
            b"postfiat.fastpay.object-owner.v1\0".as_slice(),
            &(encoded.len() as u32).to_be_bytes(),
            encoded,
            order,
        ]
        .concat()
    }
}
