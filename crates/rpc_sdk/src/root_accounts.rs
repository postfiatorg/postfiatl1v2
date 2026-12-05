//! Offline new-devnet wallet formats. Root and everyday backups must be kept separately.
use hkdf::Hkdf;
use postfiat_crypto_provider::{
    bytes_to_hex,
    signature::{self, SignatureKeyPair},
};
use postfiat_types::root_accounts::{
    self as codec, ChainHash, Domain, Intent, Operation, Result, RootAddress, EVERYDAY,
};
use serde::{Deserialize, Serialize};
use sha2::Sha384;
use zeroize::{Zeroize, Zeroizing};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RootBackup {
    profile: u8,
    chain_id: String,
    genesis_hex: String,
    protocol_version: u32,
    general_hash: ChainHash,
    #[serde(with = "display_address")]
    pub address: RootAddress,
    entropy: [u8; 32],
}
mod display_address {
    use super::*;
    use serde::{Deserializer, Serializer};
    pub fn serialize<S: Serializer>(
        addr: &RootAddress,
        s: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&addr.checksummed())
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> std::result::Result<RootAddress, D::Error> {
        let s = String::deserialize(d)?;
        let a: RootAddress = s.parse().map_err(serde::de::Error::custom)?;
        if s != a.checksummed() {
            return Err(serde::de::Error::custom("expected checksummed address"));
        }
        Ok(a)
    }
}
impl Drop for RootBackup {
    fn drop(&mut self) {
        self.entropy.zeroize()
    }
}
fn root_seeds(entropy: &[u8; 32]) -> Zeroizing<[u8; 96]> {
    let mut seeds = Zeroizing::new([0; 96]);
    Hkdf::<Sha384>::new(Some(b"postfiat.root-backup.v1"), entropy)
        .expand(b"SLH-DSA-SHA2-256s", seeds.as_mut())
        .expect("valid HKDF output length");
    seeds
}
fn random_entropy() -> Result<Zeroizing<[u8; 32]>> {
    let mut entropy = Zeroizing::new([0; 32]);
    getrandom::getrandom(entropy.as_mut())
        .map_err(|_| "operating system randomness unavailable")?;
    Ok(entropy)
}
impl RootBackup {
    pub fn generate(domain: &Domain) -> Result<Self> {
        let entropy = random_entropy()?;
        Self::from_entropy(domain, &entropy)
    }
    pub fn from_entropy(domain: &Domain, entropy: &[u8; 32]) -> Result<Self> {
        domain.validate()?;
        let key = signature::root_key_from_seeds(&root_seeds(entropy));
        let address = RootAddress::derive(
            domain.chain_hash,
            key.public_key
                .as_slice()
                .try_into()
                .expect("root public key size"),
        );
        Ok(Self {
            profile: 1,
            chain_id: domain.chain_id.clone(),
            genesis_hex: bytes_to_hex(&domain.genesis),
            protocol_version: domain.protocol_version,
            general_hash: domain.chain_hash,
            address,
            entropy: *entropy,
        })
    }
    fn restore(&self, domain: &Domain) -> Result<SignatureKeyPair> {
        if self.profile != 1
            || self.general_hash != domain.chain_hash
            || self.chain_id != domain.chain_id
            || self.protocol_version != domain.protocol_version
            || self.genesis_hex != bytes_to_hex(&domain.genesis)
        {
            return Err("backup domain or version mismatch");
        }
        let key = signature::root_key_from_seeds(&root_seeds(&self.entropy));
        if RootAddress::derive(
            self.general_hash,
            key.public_key
                .as_slice()
                .try_into()
                .expect("root public key size"),
        ) != self.address
        {
            return Err("backup address mismatch");
        }
        Ok(key)
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EverydayBackup {
    profile: u8,
    scheme: String,
    seed: [u8; 32],
    public_hex: String,
}
impl Drop for EverydayBackup {
    fn drop(&mut self) {
        self.seed.zeroize()
    }
}
impl EverydayBackup {
    pub fn generate() -> Result<Self> {
        let seed = random_entropy()?;
        let key = signature::keygen_from_seed(EVERYDAY, &seed)
            .map_err(|_| "everyday key generation failed")?;
        Ok(Self {
            profile: 1,
            scheme: EVERYDAY.algorithm_id().into(),
            seed: *seed,
            public_hex: bytes_to_hex(&key.public_key),
        })
    }
    pub fn restore(&self) -> Result<SignatureKeyPair> {
        if self.profile != 1 || self.scheme != EVERYDAY.algorithm_id() {
            return Err("invalid everyday backup");
        }
        let key = signature::keygen_from_seed(EVERYDAY, &self.seed)
            .map_err(|_| "everyday restore failed")?;
        if bytes_to_hex(&key.public_key) != self.public_hex {
            return Err("everyday backup key mismatch");
        }
        Ok(key)
    }
}
pub fn sign_control(
    backup: &RootBackup,
    domain: &Domain,
    op: Operation,
    sequence: u64,
    epoch: u64,
    fee: u64,
) -> Result<Vec<u8>> {
    match &op {
        Operation::Appoint(_) if sequence == 1 && epoch == 0 => (),
        Operation::Replace(_) if fee != 0 => {
            return Err("pinned replacement encoding requires a zero signed fee")
        }
        Operation::Replace(_) if epoch > 0 && epoch < u64::MAX && sequence > epoch => (),
        _ => return Err("invalid control or counters"),
    }
    codec::sign(
        domain,
        Intent {
            sender: backup.address,
            sequence,
            epoch,
            fee,
        },
        &op,
        &backup.restore(domain)?,
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    #[test]
    fn restore_profile_one_spec_vector() {
        let seeds = root_seeds(&std::array::from_fn(|i| i as u8));
        assert_eq!(
            bytes_to_hex(&Sha256::digest(*seeds)),
            "407f89c07fe0ba784a74d1b93bb84d293b42ea5012af4a238abeee4920204402"
        );
    }
}
