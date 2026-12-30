//! Operator-provisioned COB-9 material. Never part of the peer-visible log.
use postfiat_consensus_cobalt::v2::{
    coin::{CoinKeySpec, LocalCoinSecrets},
    wire::{check_cobalt_coin_key, Chain, CoinKey, Digest, ValidatorId},
};
use postfiat_crypto_provider::{cobalt_coin::CoinSecretShare, sha3_256_bytes};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use zeroize::Zeroizing;

const NAME: &str = "cobalt-v2.coin-secrets";
const MAGIC: &[u8] = b"PFT-COIN\x01";
const DEALER: usize = 96 + 32;
const HOLDER: usize = 96 + 48 + 2 + 32;
const OVERHEAD: usize = MAGIC.len() + 4 + 4 + 32;

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid Cobalt coin secrets")
}

pub struct CoinSecretStore {
    root: PathBuf,
}

impl CoinSecretStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Two sorted tables with u32 counts, followed by a SHA3-256 checksum.
    /// The public commitments independently authenticate each scalar on load.
    pub fn save(&self, secrets: &LocalCoinSecrets) -> io::Result<()> {
        let dealers = u32::try_from(secrets.dealer_secrets.len()).map_err(|_| invalid())?;
        let holders = u32::try_from(secrets.holder_shares.len()).map_err(|_| invalid())?;
        let len = OVERHEAD + dealers as usize * DEALER + holders as usize * HOLDER;
        // Reserve once so no allocation containing scalars is abandoned on growth.
        let mut bytes = Zeroizing::new(Vec::with_capacity(len));
        bytes.extend(MAGIC);
        bytes.extend(dealers.to_be_bytes());
        for (pk, secret) in &secrets.dealer_secrets {
            bytes.extend(pk.as_bytes());
            bytes.extend(secret.as_bytes());
        }
        bytes.extend(holders.to_be_bytes());
        for ((pk, digest, place), secret) in &secrets.holder_shares {
            bytes.extend(pk.as_bytes());
            bytes.extend(digest.0);
            bytes.extend(place.to_be_bytes());
            bytes.extend(secret.as_bytes());
        }
        let checksum = sha3_256_bytes(&bytes);
        bytes.extend(checksum);
        fs::create_dir_all(&self.root)?;
        let temp = self.root.join(format!("{NAME}.{}.tmp", std::process::id()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        let result = (|| {
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, self.root.join(NAME))?;
            File::open(&self.root)?.sync_all()
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }

    pub fn load(
        &self,
        chain: &Chain,
        owner: ValidatorId,
        specs: &[CoinKeySpec],
    ) -> io::Result<LocalCoinSecrets> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        let mut file = options.open(self.root.join(NAME))?;
        let metadata = file.metadata()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if metadata.permissions().mode() & 0o777 != 0o600 {
                return Err(invalid());
            }
        }
        // An owner has at most one place per sharing.
        let max = OVERHEAD
            + specs.len() * DEALER
            + specs.iter().map(|s| s.subsets.len()).sum::<usize>() * HOLDER;
        let len = usize::try_from(metadata.len()).map_err(|_| invalid())?;
        if !metadata.is_file() || !(OVERHEAD..=max).contains(&len) {
            return Err(invalid());
        }
        let mut bytes = Zeroizing::new(vec![0; len]);
        file.read_exact(&mut bytes)?;
        let (data, checksum) = bytes.split_at(len - 32);
        if sha3_256_bytes(data) != checksum {
            return Err(invalid());
        }
        let mut input = data.strip_prefix(MAGIC).ok_or_else(invalid)?;
        let mut secrets = LocalCoinSecrets::default();
        for _ in 0..u32::from_be_bytes(*take(&mut input)?) {
            let pk = read_key(&mut input)?;
            if secrets
                .dealer_secrets
                .last_key_value()
                .is_some_and(|(last, _)| *last >= pk)
            {
                return Err(invalid());
            }
            secrets.dealer_secrets.insert(pk, read_secret(&mut input)?);
        }
        for _ in 0..u32::from_be_bytes(*take(&mut input)?) {
            let key = (
                read_key(&mut input)?,
                Digest(*take(&mut input)?),
                u16::from_be_bytes(*take(&mut input)?),
            );
            if secrets
                .holder_shares
                .last_key_value()
                .is_some_and(|(last, _)| *last >= key)
            {
                return Err(invalid());
            }
            secrets.holder_shares.insert(key, read_secret(&mut input)?);
        }
        if !input.is_empty() {
            return Err(invalid());
        }
        secrets
            .validate(chain, owner, specs)
            .map_err(|_| invalid())?;
        Ok(secrets)
    }
}

fn take<'a, const N: usize>(input: &mut &'a [u8]) -> io::Result<&'a [u8; N]> {
    let (bytes, rest) = input.split_first_chunk().ok_or_else(invalid)?;
    *input = rest;
    Ok(bytes)
}

fn read_key(input: &mut &[u8]) -> io::Result<CoinKey> {
    CoinKey::new(*take(input)?, &check_cobalt_coin_key).map_err(|_| invalid())
}

fn read_secret(input: &mut &[u8]) -> io::Result<CoinSecretShare> {
    CoinSecretShare::from_bytes(take(input)?).map_err(|_| invalid())
}

#[cfg(test)]
mod tests {
    use super::*;
    use postfiat_consensus_cobalt::v2::{coin::CoinSubsetSpec, wire::EssentialSubset};
    use std::collections::BTreeMap;

    #[test]
    fn private_atomic_roundtrip_rejects_damage_and_rechecks_each_scalar() {
        let dir = tempfile::tempdir().unwrap();
        let store = CoinSecretStore::new(dir.path());
        let path = dir.path().join(NAME);
        let chain = Chain::new("coin-test", [1; 48], 2).unwrap();
        let owner = ValidatorId([2; 32]);
        let subset = EssentialSubset::new(vec![owner], 0, 1).unwrap();
        let digest = subset.digest(&chain);
        let scalar = || CoinSecretShare::from_bytes(&[1; 32]).unwrap();
        let pk = CoinKey::new(scalar().public_key().unwrap(), &check_cobalt_coin_key).unwrap();
        let spec = CoinKeySpec {
            dealer: owner,
            public_key: pk.clone(),
            subsets: BTreeMap::from([(
                digest,
                CoinSubsetSpec {
                    subset,
                    commitment: vec![pk.clone()],
                },
            )]),
        };
        let load = || store.load(&chain, owner, std::slice::from_ref(&spec));
        assert!(load().is_err());
        let mut local = LocalCoinSecrets::default();
        local.dealer_secrets.insert(pk.clone(), scalar());
        local
            .holder_shares
            .insert((pk.clone(), digest, 1), scalar());
        store.save(&local).unwrap();
        let loaded = load().unwrap();
        assert_eq!(loaded.dealer_secrets[&pk].as_bytes(), &[1; 32]);
        assert_eq!(loaded.holder_shares[&(pk, digest, 1)].as_bytes(), &[1; 32]);
        let original = fs::read(&path).unwrap();
        assert_eq!(original.len(), OVERHEAD + DEALER + HOLDER);
        assert_eq!(&original[MAGIC.len()..MAGIC.len() + 4], &1u32.to_be_bytes());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
            assert!(load().is_err());
            store.save(&loaded).unwrap();
            assert_eq!(fs::read(&path).unwrap(), original);
        }
        fs::write(&path, &original[..original.len() - 1]).unwrap();
        assert!(load().is_err());
        let end = original.len() - 32;
        for index in [MAGIC.len() + 4 + 96, end - 1] {
            let mut damaged = original.clone();
            damaged[index] ^= 1;
            fs::write(&path, &damaged).unwrap();
            assert!(load().is_err());
            let checksum = sha3_256_bytes(&damaged[..end]);
            damaged[end..].copy_from_slice(&checksum);
            fs::write(&path, &damaged).unwrap();
            assert!(load().is_err());
        }
    }
}
