use super::{timestamp, token, verify, Credential, DidRegistry, Error, Presentation};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

pub const REGISTRY_CONTEXT: &[u8] = b"postfiat/identity/registry/v1";
pub const STATUS_BYTES: usize = 16384;

#[derive(Default)]
pub struct TrustedIssuersRegistry(BTreeMap<String, BTreeSet<String>>);

#[derive(Default)]
pub struct ClaimTopicsRegistry(BTreeSet<String>);

#[derive(Serialize)]
pub enum Mutation {
    Bind {
        account: String,
        did: String,
    },
    Remove {
        account: String,
    },
    Trust {
        issuer: String,
        topic: String,
        enabled: bool,
    },
    Require {
        topic: String,
        enabled: bool,
    },
    Publish {
        issuer: String,
        valid_until: String,
        bits: Vec<u8>,
    },
}

#[derive(Serialize)]
pub struct RegistryChange {
    pub owner: String,
    pub sequence: u64,
    pub method: String,
    pub mutation: Mutation,
}

impl RegistryChange {
    pub fn signing_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap()
    }
}

struct StatusList {
    published: i64,
    expires: i64,
    bits: Vec<u8>,
    issuer_version: u64,
}

pub struct IdentityRegistry {
    owner: String,
    sequence: u64,
    accounts: BTreeMap<String, String>,
    issuers: TrustedIssuersRegistry,
    required: ClaimTopicsRegistry,
    status: BTreeMap<String, StatusList>,
}

impl IdentityRegistry {
    pub fn new(dids: &DidRegistry, owner: &str) -> Result<Self, Error> {
        dids.resolve(owner)?;
        Ok(Self {
            owner: owner.into(),
            sequence: 0,
            accounts: BTreeMap::new(),
            issuers: TrustedIssuersRegistry::default(),
            required: ClaimTopicsRegistry::default(),
            status: BTreeMap::new(),
        })
    }

    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    /// The owner controls policy. Only a trusted issuer can publish its own
    /// monotone revocation list. Failed writes do not advance the sequence.
    pub fn apply(
        &mut self,
        dids: &DidRegistry,
        change: RegistryChange,
        signature: &str,
        now: i64,
    ) -> Result<(), Error> {
        let next = self.sequence.checked_add(1).ok_or(Error::Conflict)?;
        if change.sequence != next || change.owner != self.owner {
            return Err(Error::Conflict);
        }
        let signer = match &change.mutation {
            Mutation::Publish { issuer, .. } => issuer,
            _ => &self.owner,
        };
        let doc = dids.resolve(signer)?;
        if change.method != doc.method("capabilityInvocation") || now < timestamp(&doc.updated)? {
            return Err(Error::InvalidProof);
        }
        verify(
            &doc.keys.capability_invocation,
            &change.signing_bytes(),
            REGISTRY_CONTEXT,
            signature,
        )?;
        match change.mutation {
            Mutation::Bind { account, did } => {
                if account.is_empty()
                    || account.len() > postfiat_types::validator_profile::MAX_VALIDATOR_ID_BYTES
                    || !account.bytes().all(|b| b.is_ascii_graphic())
                {
                    return Err(Error::InvalidDocument);
                }
                dids.resolve(&did)?;
                self.accounts.insert(account, did);
            }
            Mutation::Remove { account } => {
                self.accounts.remove(&account).ok_or(Error::Unregistered)?;
            }
            Mutation::Trust {
                issuer,
                topic,
                enabled,
            } => {
                if enabled {
                    dids.resolve(&issuer)?;
                }
                if !token(&topic) {
                    return Err(Error::InvalidDocument);
                }
                let topics = self.issuers.0.entry(issuer).or_default();
                if enabled {
                    topics.insert(topic);
                } else {
                    topics.remove(&topic);
                }
            }
            Mutation::Require { topic, enabled } => {
                if !token(&topic) {
                    return Err(Error::InvalidDocument);
                }
                if enabled {
                    self.required.0.insert(topic);
                } else {
                    self.required.0.remove(&topic);
                }
            }
            Mutation::Publish {
                issuer,
                valid_until,
                bits,
            } => {
                if self.issuers.0.get(&issuer).is_none_or(BTreeSet::is_empty) {
                    return Err(Error::UntrustedIssuer);
                }
                let expires = timestamp(&valid_until)?;
                if expires <= now || bits.len() != STATUS_BYTES {
                    return Err(Error::StatusUnavailable);
                }
                if let Some(old) = self.status.get(&issuer) {
                    if old.published > now || old.bits.iter().zip(&bits).any(|(a, b)| a & !b != 0) {
                        return Err(Error::Conflict);
                    }
                }
                self.status.insert(
                    issuer,
                    StatusList {
                        published: now,
                        expires,
                        bits,
                        issuer_version: doc.version,
                    },
                );
            }
        }
        self.sequence = next;
        Ok(())
    }

    /// Verify an issuer claim independently of the holder's live presentation.
    pub fn verify_credential<'a>(
        &self,
        dids: &DidRegistry,
        vc: &'a Credential,
        holder: &str,
        now: i64,
    ) -> Result<&'a str, Error> {
        dids.resolve(holder)?;
        let topic = vc.verify_issuer(dids, holder, now)?;
        if !self
            .issuers
            .0
            .get(&vc.issuer)
            .is_some_and(|topics| topics.contains(topic))
        {
            return Err(Error::UntrustedIssuer);
        }
        let entry = &vc.credential_status;
        let list = self
            .status
            .get(&vc.issuer)
            .ok_or(Error::StatusUnavailable)?;
        let index = entry
            .status_list_index
            .parse::<usize>()
            .map_err(|_| Error::InvalidDocument)?;
        if entry.kind != "BitstringStatusListEntry"
            || entry.status_purpose != "revocation"
            || entry.status_list_credential != format!("{}/revocations", vc.issuer)
            || entry.id != format!("{}#{index}", entry.status_list_credential)
            || entry.status_list_index != index.to_string()
            || index >= STATUS_BYTES * 8
        {
            return Err(Error::InvalidDocument);
        }
        if list.issuer_version != dids.resolve(&vc.issuer)?.version
            || now < list.published
            || now >= list.expires
        {
            return Err(Error::StatusUnavailable);
        }
        if list.bits[index / 8] & (0x80 >> (index % 8)) != 0 {
            return Err(Error::Revoked);
        }
        Ok(topic)
    }

    /// View against the caller's trusted snapshot. Every grant must check a
    /// fresh challenge and atomically consume it in the calling application.
    pub fn is_verified(
        &self,
        dids: &DidRegistry,
        account: &str,
        vp: &Presentation,
        nonce: &[u8; 32],
        now: i64,
    ) -> Result<(), Error> {
        if timestamp(&dids.resolve(&self.owner)?.updated)? > now {
            return Err(Error::OutsideValidity);
        }
        if self.accounts.get(account) != Some(&vp.holder) {
            return Err(Error::Unregistered);
        }
        if self.required.0.is_empty() || vp.verifiable_credential.len() != self.required.0.len() {
            return Err(Error::MissingClaim);
        }
        vp.verify_holder(
            dids,
            &self.owner,
            &Presentation::challenge(account, nonce),
            now,
        )?;
        let mut seen = BTreeSet::new();
        let mut ids = BTreeSet::new();
        for vc in &vp.verifiable_credential {
            let topic = self.verify_credential(dids, vc, &vp.holder, now)?;
            if !self.required.0.contains(topic) || !seen.insert(topic) || !ids.insert(&vc.id) {
                return Err(Error::MissingClaim);
            }
        }
        Ok(())
    }
}
