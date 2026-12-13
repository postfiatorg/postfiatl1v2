pub const BRIDGE_MAX_CANONICAL_BYTES: usize = 128 * 1024;
pub const BRIDGE_MAX_VALIDATORS: usize = 64;
pub const BRIDGE_MAX_STRING_BYTES: usize = 4096;
macro_rules! hash48_newtype {
    ($name:ident) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub [u8; 48]);

        impl $name {
            pub const ZERO: Self = Self([0; 48]);
        }

        impl Serialize for $name {
            fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
            where
                S: serde::Serializer,
            {
                serializer.serialize_bytes(&self.0)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: serde::Deserializer<'de>,
            {
                struct Hash48Visitor;

                impl<'de> serde::de::Visitor<'de> for Hash48Visitor {
                    type Value = [u8; 48];

                    fn expecting(
                        &self,
                        formatter: &mut std::fmt::Formatter<'_>,
                    ) -> std::fmt::Result {
                        formatter.write_str("exactly 48 bytes")
                    }

                    fn visit_bytes<E>(self, value: &[u8]) -> Result<Self::Value, E>
                    where
                        E: serde::de::Error,
                    {
                        value
                            .try_into()
                            .map_err(|_| E::custom("expected exactly 48 bytes"))
                    }

                    fn visit_byte_buf<E>(self, value: Vec<u8>) -> Result<Self::Value, E>
                    where
                        E: serde::de::Error,
                    {
                        self.visit_bytes(&value)
                    }

                    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
                    where
                        A: serde::de::SeqAccess<'de>,
                    {
                        let mut value = [0_u8; 48];
                        for byte in &mut value {
                            *byte = sequence.next_element()?.ok_or_else(|| {
                                serde::de::Error::custom("expected exactly 48 bytes")
                            })?;
                        }
                        if sequence.next_element::<u8>()?.is_some() {
                            return Err(serde::de::Error::custom("expected exactly 48 bytes"));
                        }
                        Ok(value)
                    }
                }

                deserializer.deserialize_bytes(Hash48Visitor).map(Self)
            }
        }
    };
}

hash48_newtype!(BridgeCommitteeRoot);
hash48_newtype!(BridgeOpaqueHash48);
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum BridgeCodecError {
    UnexpectedEnd,
    TrailingBytes,
    InvalidSchema(u32),
    InvalidBoolean(u8),
    InvalidEnum(&'static str, u8),
    InvalidUtf8,
    LengthExceeded(&'static str),
    NonCanonical(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeChainDomain {
    pub chain_id: String,
    pub genesis_hash: BridgeOpaqueHash48,
    pub protocol_version: u32,
}

fn hash48(domain: &[u8], bytes: &[u8]) -> [u8; 48] {
    let mut hasher = Sha3_384::new();
    hasher.update(domain);
    hasher.update([0_u8]);
    hasher.update(bytes);
    hasher.finalize().into()
}

fn len_u16(value: usize, field: &'static str) -> Result<u16, BridgeCodecError> {
    value
        .try_into()
        .map_err(|_| BridgeCodecError::LengthExceeded(field))
}

fn append_len_bytes(output: &mut Vec<u8>, bytes: &[u8]) -> Result<(), BridgeCodecError> {
    let len: u32 = bytes
        .len()
        .try_into()
        .map_err(|_| BridgeCodecError::LengthExceeded("bytes"))?;
    output.extend_from_slice(&len.to_be_bytes());
    output.extend_from_slice(bytes);
    Ok(())
}

struct Encoder {
    limit: usize,
    bytes: Vec<u8>,
}

impl Encoder {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            limit: BRIDGE_MAX_CANONICAL_BYTES,
        }
    }
    fn finish(self) -> Vec<u8> {
        self.bytes
    }
    fn fixed(&mut self, value: &[u8]) -> Result<(), BridgeCodecError> {
        if self.bytes.len().saturating_add(value.len()) > self.limit {
            return Err(BridgeCodecError::LengthExceeded("canonical bytes"));
        }
        self.bytes.extend_from_slice(value);
        Ok(())
    }
    fn u8(&mut self, value: u8) {
        self.bytes.push(value);
    }
    fn boolean(&mut self, value: bool) {
        self.u8(u8::from(value));
    }
    fn u16(&mut self, value: u16) {
        self.bytes.extend_from_slice(&value.to_be_bytes());
    }
    fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_be_bytes());
    }
    fn u64(&mut self, value: u64) {
        self.bytes.extend_from_slice(&value.to_be_bytes());
    }
    fn u128(&mut self, value: u128) {
        self.bytes.extend_from_slice(&value.to_be_bytes());
    }
    fn bytes(&mut self, value: &[u8]) -> Result<(), BridgeCodecError> {
        let length: u32 = value
            .len()
            .try_into()
            .map_err(|_| BridgeCodecError::LengthExceeded("bytes"))?;
        self.u32(length);
        self.fixed(value)
    }
    fn string(&mut self, value: &str) -> Result<(), BridgeCodecError> {
        if value.len() > BRIDGE_MAX_STRING_BYTES {
            return Err(BridgeCodecError::LengthExceeded("string"));
        }
        self.bytes(value.as_bytes())
    }
}

pub const BRIDGE_ML_DSA_65: u8 = 0x01;
pub const BRIDGE_ML_DSA_87: u8 = 0x02;
pub const BRIDGE_ARC_ED25519: u8 = 0x80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeQuorumPolicy {
    EqualWeight,
    WeightedSupermajority {
        numerator: u64,
        denominator: u64,
        min_signers: u16,
        max_single_signer_bps: u16,
    },
}

impl BridgeQuorumPolicy {
    pub const ETHEREUM: Self = Self::WeightedSupermajority {
        numerator: 2,
        denominator: 3,
        min_signers: 3,
        max_single_signer_bps: 3333,
    };

    pub const fn arc(n: usize) -> Self {
        Self::WeightedSupermajority {
            numerator: 2,
            denominator: 3,
            min_signers: 1,
            max_single_signer_bps: if n < 4 { 10000 } else { 3333 },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BridgeMember<'a> {
    pub member_id: &'a [u8],
    pub public_key: &'a [u8],
    pub voting_power: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeAttestationCommittee<'a> {
    pub schema_version: u32,
    pub signature_scheme_tag: u8,
    pub quorum_policy: BridgeQuorumPolicy,
    pub members: Vec<BridgeMember<'a>>,
    pub committee_root: BridgeCommitteeRoot,
}

impl<'a> From<&'a FastSwapCommitteeV1> for BridgeAttestationCommittee<'a> {
    // Projection only. Callers authenticating V1 must validate the original domain and root.
    fn from(source: &'a FastSwapCommitteeV1) -> Self {
        Self {
            schema_version: 1,
            signature_scheme_tag: source
                .domain
                .signature_scheme()
                .map(crate::compact_vote::compact_scheme_tag)
                .unwrap_or(0),
            quorum_policy: BridgeQuorumPolicy::EqualWeight,
            members: source
                .validators
                .iter()
                .map(|v| BridgeMember {
                    member_id: v.validator_id.as_bytes(),
                    public_key: &v.public_key,
                    voting_power: 1,
                })
                .collect(),
            committee_root: source.domain.committee_root,
        }
    }
}

impl<'a> BridgeAttestationCommittee<'a> {
    /// Canonical encoding only. Authority requires independent formation and pin checks.
    pub fn new_v2(
        signature_scheme_tag: u8,
        quorum_policy: BridgeQuorumPolicy,
        mut members: Vec<BridgeMember<'a>>,
    ) -> Result<Self, BridgeCodecError> {
        members.sort_unstable_by_key(|m| m.member_id);
        let mut committee = Self {
            schema_version: 2,
            signature_scheme_tag,
            quorum_policy,
            members,
            committee_root: BridgeCommitteeRoot::ZERO,
        };
        committee.committee_root = committee.computed_root()?;
        Ok(committee)
    }

    pub fn weighted_ethereum(
        source: &'a FastSwapCommitteeV1,
        weights: &[u8],
    ) -> Result<Self, BridgeCodecError> {
        source.validate()?;
        if source.validators.len() != weights.len() || weights.contains(&0) {
            return Err(BridgeCodecError::NonCanonical("bridge weights"));
        }
        let mut committee = Self::from(source);
        for (member, weight) in committee.members.iter_mut().zip(weights) {
            member.voting_power = u64::from(*weight);
        }
        Self::new_v2(
            committee.signature_scheme_tag,
            BridgeQuorumPolicy::ETHEREUM,
            committee.members,
        )
    }

    pub fn root_payload(&self) -> Result<Vec<u8>, BridgeCodecError> {
        // A full 64-key ML-DSA roster can exceed the transaction encoder's 128 KiB cap.
        let mut bytes = Vec::new();
        match self.schema_version {
            1 => {
                if self.signature_scheme_tag == BRIDGE_ML_DSA_87 {
                    bytes.push(crate::compact_vote::compact_scheme_tag(
                        crate::validator_profile::ACTIVE,
                    ));
                }
            }
            2 => {
                bytes.extend(2u32.to_be_bytes());
                bytes.push(self.signature_scheme_tag);
                match self.quorum_policy {
                    BridgeQuorumPolicy::EqualWeight => bytes.push(0),
                    BridgeQuorumPolicy::WeightedSupermajority {
                        numerator,
                        denominator,
                        min_signers,
                        max_single_signer_bps,
                    } => {
                        bytes.push(1);
                        bytes.extend(numerator.to_be_bytes());
                        bytes.extend(denominator.to_be_bytes());
                        bytes.extend(min_signers.to_be_bytes());
                        bytes.extend(max_single_signer_bps.to_be_bytes());
                    }
                }
                bytes.extend(len_u16(self.members.len(), "bridge members")?.to_be_bytes());
            }
            schema => return Err(BridgeCodecError::InvalidSchema(schema)),
        }
        for m in &self.members {
            append_len_bytes(&mut bytes, m.member_id)?;
            append_len_bytes(&mut bytes, m.public_key)?;
            if self.schema_version == 2 {
                bytes.extend(m.voting_power.to_be_bytes());
            }
        }
        Ok(bytes)
    }

    pub fn computed_root(&self) -> Result<BridgeCommitteeRoot, BridgeCodecError> {
        let domain: &[u8] = if self.schema_version == 1 {
            b"postfiat.fastswap.committee.v1"
        } else {
            b"postfiat.bridge.committee.v2"
        };
        Ok(BridgeCommitteeRoot(hash48(domain, &self.root_payload()?)))
    }
}

pub const BRIDGE_QUORUM_V2_PREFIX: &str = "bridge_quorum_v2:";
pub const INVALID_BRIDGE_QUORUM_V2_BINDING: &str = "invalid_bridge_quorum_v2_binding";
pub const BRIDGE_GUARDRAIL_PREREQUISITE_MISSING: &str = "bridge_guardrail_prerequisite_missing";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeQuorumBinding {
    pub source_root: BridgeCommitteeRoot,
    pub epoch: u64,
    pub weights: Vec<u8>,
}

impl BridgeQuorumBinding {
    pub fn parse(kind: &str, value: u32) -> Option<Self> {
        let (root, weights) = kind
            .strip_prefix(BRIDGE_QUORUM_V2_PREFIX)?
            .split_once(':')?;
        if value == 0
            || root.len() != 96
            || !(8..=128).contains(&weights.len())
            || weights.len() % 2 != 0
            || !root
                .bytes()
                .chain(weights.bytes())
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return None;
        }
        let source_root = BridgeCommitteeRoot(
            postfiat_crypto_provider::hex_to_bytes(root)
                .ok()?
                .try_into()
                .ok()?,
        );
        let weights = postfiat_crypto_provider::hex_to_bytes(weights).ok()?;
        if weights.contains(&0) || source_root == BridgeCommitteeRoot::ZERO {
            return None;
        }
        Some(Self {
            source_root,
            epoch: u64::from(value),
            weights,
        })
    }
}

#[cfg(test)]
mod bridge_type_tests {
    use super::*;

    #[test]
    fn q02_golden_root_and_policy_binding() {
        let ids = [[1; 20], [2; 20], [3; 20], [4; 20]];
        let keys = [[1; 32], [2; 32], [3; 32], [4; 32]];
        let roster = (0..4)
            .rev()
            .map(|i| BridgeMember {
                member_id: &ids[i],
                public_key: &keys[i],
                voting_power: 1,
            })
            .collect();
        let c = BridgeAttestationCommittee::new_v2(
            BRIDGE_ARC_ED25519,
            BridgeQuorumPolicy::ETHEREUM,
            roster,
        )
        .unwrap();
        assert_eq!(c.root_payload().unwrap().len(), 300);
        assert_eq!(postfiat_crypto_provider::bytes_to_hex(&c.committee_root.0),"8aca23a33e04e3d6495485c63ef41bfdb9c34c61e3dfa87a131a1396d251932f268454c085d6053f9582965db1ed393b");
        for mutation in 0..4 {
            let mut other = c.clone();
            match mutation {
                0 => other.members[0].voting_power = 2,
                1 => other.quorum_policy = BridgeQuorumPolicy::EqualWeight,
                2 => other.signature_scheme_tag = BRIDGE_ML_DSA_65,
                _ => other.members[0].public_key = &[9; 32],
            }
            assert_ne!(other.computed_root().unwrap(), c.committee_root);
        }
    }

    #[test]
    fn weight_encoding_is_canonical_and_bounded() {
        let prefix = format!("bridge_quorum_v2:{}:", "ab".repeat(48));
        let kind = format!("{prefix}{}", "ff".repeat(64));
        assert_eq!(kind.len(), 242);
        assert_eq!(
            BridgeQuorumBinding::parse(&kind, 1).unwrap().weights,
            vec![255; 64]
        );
        assert!(BridgeQuorumBinding::parse(&kind, 0).is_none());
        assert!(BridgeQuorumBinding::parse(&kind.replace("ab", "AB"), 1).is_none());
        for weights in [
            "",
            "010203",
            "010203040",
            "01020300",
            "0102030A",
            "0102030g",
            &"01".repeat(65),
        ] {
            assert!(BridgeQuorumBinding::parse(&format!("{prefix}{weights}"), 1).is_none());
        }
    }
}
