//! Genesis validator registrations for the root-key chain profile.
mod changes;
use crate::{compact_vote::compact_scheme_tag, root_accounts::ChainHash, Genesis};
/// Longest registered validator id, in bytes; FastPay RPC v2 addresses a
/// member by this id, so it takes the same bound.
pub const MAX_VALIDATOR_ID_BYTES: usize = 255;

pub use changes::*;
use postfiat_crypto_provider::{bytes_to_hex, hex_to_bytes, signature, SignatureScheme};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Up to 35 distinct prior prepare QCs and the current 35-member SLH commit.
pub const MAX_PROFILE_BLOCK_BYTES: usize = 64 * 1024 * 1024;
/// A response with two full blocks or an escaped transport certificate.
pub const MAX_PROFILE_FRAME_BYTES: usize = 2 * MAX_PROFILE_BLOCK_BYTES;

pub const ACTIVE: SignatureScheme = SignatureScheme::MlDsa87;
pub const EMERGENCY: SignatureScheme = SignatureScheme::SlhDsaSha2_256s;
pub const LINK_ENVELOPE_CONTEXT: &[u8] = b"postfiat-l1-v2/validator-link-envelope/v1";
pub const REGISTRATION_CONTEXT: &[u8] = b"postfiat-l1-v2/registry-control/v2";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidatorBinding {
    pub validator_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub vote_key: String,
    pub emergency_key: String,
    pub link_key: String,
}

fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) -> Result<(), String> {
    let len = u32::try_from(bytes.len()).map_err(|_| "validator field too long")?;
    out.extend(len.to_be_bytes());
    out.extend(bytes);
    Ok(())
}

fn public_key(scheme: SignatureScheme, hex: &str) -> Result<Vec<u8>, String> {
    if hex.len() != 2 * scheme.public_key_len() {
        return Err(format!("invalid {scheme} key length"));
    }
    let key = hex_to_bytes(hex).map_err(|e| e.to_string())?;
    if bytes_to_hex(&key) != hex {
        return Err("noncanonical validator key encoding".into());
    }
    signature::validate_public_key(scheme, &key).map_err(|e| e.to_string())?;
    Ok(key)
}

impl ValidatorBinding {
    pub fn key(&self, suite: SignatureScheme) -> &String {
        match suite {
            EMERGENCY => &self.emergency_key,
            _ => &self.vote_key,
        }
    }

    fn memberspec(&self) -> Result<Vec<u8>, String> {
        if self.validator_id.is_empty() || self.validator_id.len() > MAX_VALIDATOR_ID_BYTES {
            return Err("invalid validator id length".into());
        }
        let mut out = vec![];
        put_bytes(&mut out, self.validator_id.as_bytes())?;
        if self.vote_key.is_empty() {
            out.push(0);
        } else {
            out.extend([1, compact_scheme_tag(ACTIVE)]);
            put_bytes(&mut out, &public_key(ACTIVE, &self.vote_key)?)?;
        }
        out.extend([0, compact_scheme_tag(EMERGENCY)]);
        put_bytes(&mut out, &public_key(EMERGENCY, &self.emergency_key)?)?;
        out.push(compact_scheme_tag(EMERGENCY));
        put_bytes(&mut out, &public_key(EMERGENCY, &self.link_key)?)?;
        Ok(out)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidatorRegistration {
    pub binding: ValidatorBinding,
    pub vote_proof: String,
    pub emergency_proof: String,
    pub link_proof: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileGovernanceKey {
    pub member_id: String,
    pub public_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidatorGenesis {
    pub nonce_hex: String,
    pub validators: Vec<ValidatorRegistration>,
    pub governance: Vec<ProfileGovernanceKey>,
    pub governance_threshold: u16,
}

pub fn roster_digest<'a>(
    hash: ChainHash,
    scheme: SignatureScheme,
    members: impl IntoIterator<Item = &'a ValidatorBinding>,
) -> Result<[u8; 48], String> {
    if !matches!(scheme, ACTIVE | EMERGENCY) {
        return Err("invalid validator suite".into());
    }
    let members: Vec<_> = members.into_iter().collect();
    if members.is_empty()
        || members.len() > 35
        || members
            .windows(2)
            .any(|p| p[0].validator_id >= p[1].validator_id)
    {
        return Err("expected 1 to 35 validators in ascending id order".into());
    }
    let mut out = b"\x0fpostfiat.roster.dual.v2".to_vec();
    out.push(compact_scheme_tag(scheme));
    out.extend((members.len() as u16).to_be_bytes());
    let mut seen = BTreeSet::new();
    for m in members {
        if [&m.vote_key, &m.emergency_key, &m.link_key]
            .into_iter()
            .filter(|k| !k.is_empty())
            .any(|k| !seen.insert(k))
        {
            return Err("validator public keys must be distinct across members and roles".into());
        }
        if scheme == ACTIVE && m.vote_key.is_empty() {
            return Err("active roster needs an ML vote key".into());
        }
        out.extend(m.memberspec()?);
    }
    Ok(hash.digest(&[&out]))
}

impl ValidatorGenesis {
    pub fn descriptor_digest(&self, genesis: &Genesis) -> Result<[u8; 48], String> {
        let hash = genesis
            .root_account_hash
            .ok_or("validator profile requires root-key genesis")?;
        // The existing canonical genesis JSON commits every non-validator parameter.
        // Remove this field entirely to avoid hashing proofs or their own digest.
        let mut base = genesis.clone();
        base.validator_profile = None;
        let mut out = b"postfiat.validator.genesis.v2".to_vec();
        put_bytes(
            &mut out,
            base.to_json().map_err(|e| e.to_string())?.as_bytes(),
        )?;
        let nonce = hex_to_bytes(&self.nonce_hex).map_err(|e| e.to_string())?;
        if nonce.len() != 32 || bytes_to_hex(&nonce) != self.nonce_hex {
            return Err("expected a canonical 32-byte genesis nonce".into());
        }
        out.extend(nonce);
        out.extend(self.governance_threshold.to_be_bytes());
        if self.governance_threshold == 0
            || self.governance.len() > 35
            || self.governance.len() < usize::from(self.governance_threshold)
            || self
                .governance
                .windows(2)
                .any(|w| w[0].member_id >= w[1].member_id)
        {
            return Err("invalid genesis governance roster or threshold".into());
        }
        let mut seen: BTreeSet<_> = self
            .validators
            .iter()
            .flat_map(|m| {
                [
                    &m.binding.vote_key,
                    &m.binding.emergency_key,
                    &m.binding.link_key,
                ]
            })
            .collect();
        out.extend((self.governance.len() as u16).to_be_bytes());
        for member in &self.governance {
            if member.member_id.is_empty()
                || member.member_id.len() > 255
                || !seen.insert(&member.public_key)
            {
                return Err("invalid governance member or duplicate key".into());
            }
            put_bytes(&mut out, member.member_id.as_bytes())?;
            put_bytes(&mut out, &public_key(EMERGENCY, &member.public_key)?)?;
        }
        out.extend(roster_digest(
            hash,
            ACTIVE,
            self.validators.iter().map(|v| &v.binding),
        )?);
        Ok(hash.digest(&[&out]))
    }

    pub fn registration_message(
        chain_id: &str,
        descriptor: &[u8; 48],
        binding: &ValidatorBinding,
        slot: u8,
    ) -> Result<Vec<u8>, String> {
        if !matches!(slot, 0 | 2 | 3) {
            return Err("unsupported validator slot".into());
        }
        let mut out = vec![0];
        put_bytes(&mut out, chain_id.as_bytes())?;
        out.extend(descriptor);
        out.extend(binding.memberspec()?);
        out.push(slot);
        Ok(out)
    }

    pub fn validate(&self, genesis: &Genesis) -> Result<(), String> {
        // A process reopens genesis for each request. Cache only a verified
        // complete descriptor with its witnesses. A changed byte misses.
        static LAST: std::sync::Mutex<Option<Genesis>> = std::sync::Mutex::new(None);
        let attached = genesis
            .validator_profile
            .as_ref()
            .is_some_and(|p| std::ptr::eq(p, self));
        if attached && LAST.lock().unwrap_or_else(|e| e.into_inner()).as_ref() == Some(genesis) {
            return Ok(());
        }
        self.check_proofs(genesis)?;
        if attached {
            *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(genesis.clone());
        }
        Ok(())
    }

    fn check_proofs(&self, genesis: &Genesis) -> Result<(), String> {
        // The genesis set serves from block 1, so it takes the rules of
        // height 1: 25 only when the compact recovery activates at 1.
        let cap = genesis.fastpay_profile_rules_at(1).committee_cap();
        if self.validators.len() > cap {
            return Err(format!("genesis exceeds the active validator cap of {cap}"));
        }
        if self.validators.len() != genesis.validator_count as usize
            || genesis.replicated_state_v2_activation_height != Some(0)
            || genesis.consensus_v2_activation_height != Some(1)
            || genesis.compact_vote_activation_height != Some(1)
        {
            return Err(
                "profile requires the genesis validator count and compact v2 votes from block one"
                    .into(),
            );
        }
        let d0 = self.descriptor_digest(genesis)?;
        for member in &self.validators {
            for (slot, scheme, key, proof) in [
                (0, ACTIVE, &member.binding.vote_key, &member.vote_proof),
                (
                    2,
                    EMERGENCY,
                    &member.binding.emergency_key,
                    &member.emergency_proof,
                ),
                (3, EMERGENCY, &member.binding.link_key, &member.link_proof),
            ] {
                if proof.len() != scheme.signature_len() * 2 {
                    return Err("invalid registration proof length".into());
                }
                let msg =
                    Self::registration_message(&genesis.chain_id, &d0, &member.binding, slot)?;
                let sig = hex_to_bytes(proof).map_err(|e| e.to_string())?;
                if bytes_to_hex(&sig) != *proof {
                    return Err("noncanonical registration proof".into());
                }
                signature::verify(
                    scheme,
                    &public_key(scheme, key)?,
                    REGISTRATION_CONTEXT,
                    &msg,
                    &sig,
                )
                .map_err(|_| {
                    format!(
                        "invalid validator registration proof for {} slot {slot}",
                        member.binding.validator_id
                    )
                })?;
            }
        }
        Ok(())
    }
}

/// Schemes understood by this validator signer build. Network admission also
/// requires the exact scheme and key of the chain's effective registry.
pub fn signer_scheme(id: &str) -> Result<SignatureScheme, String> {
    match SignatureScheme::from_algorithm_id(id) {
        Some(SignatureScheme::MlDsa65) => Ok(SignatureScheme::MlDsa65),
        #[cfg(feature = "new-devnet-accounts")]
        Some(s @ (ACTIVE | EMERGENCY)) => Ok(s),
        _ => Err(format!("unsupported validator signature suite {id}")),
    }
}

impl Genesis {
    pub fn validator_scheme(&self, registered: &str) -> Result<SignatureScheme, String> {
        let scheme = signer_scheme(registered)?;
        if self.root_account_hash.is_some() != (scheme != SignatureScheme::MlDsa65) {
            return Err("validator scheme differs from the genesis profile".into());
        }
        Ok(scheme)
    }
}

#[cfg(all(test, feature = "new-devnet-accounts"))]
mod tests;

/// The two ML public key encodings have disjoint widths. Only use this
/// after selecting the key from an authenticated committee or key file.
pub fn committee_key_scheme(key: &[u8]) -> Option<SignatureScheme> {
    [SignatureScheme::MlDsa65, ACTIVE].into_iter().find(|s| {
        (cfg!(feature = "new-devnet-accounts") || *s == SignatureScheme::MlDsa65)
            && key.len() == s.public_key_len()
    })
}

pub fn verify_committee_key(key: &[u8], msg: &[u8], sig: &[u8], ctx: &[u8]) -> bool {
    committee_key_scheme(key)
        .is_some_and(|scheme| signature::verify(scheme, key, ctx, msg, sig).is_ok())
}
