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

pub const PROFILE_EMERGENCY_SLH_CEILING: usize = 35;
pub const PROFILE_GOVERNANCE_COUNCIL_CAP: usize = PROFILE_EMERGENCY_SLH_CEILING;
pub const PROFILE_ACTIVE_VALIDATOR_CAP_LAUNCH: usize = 7;
pub const PROFILE_ACTIVE_VALIDATOR_CAP_COMPACT: usize = 25;
pub const LEGACY_CONSENSUS_CAP: usize = 64;
pub const LEGACY_FASTSWAP_COMMITTEE_CAP: usize = PROFILE_ACTIVE_VALIDATOR_CAP_COMPACT;
pub const LEGACY_FASTPAY_COMMITTEE_CAP: usize = 128;

/// Padded base64 for up to n prior QCs, four current sets and one proposal.
/// This subtotal excludes the enclosing block metadata.
pub const fn slh_view_change_subtotal_bytes(
    n: usize,
    votes_per_set: usize,
    include_batch: bool,
) -> usize {
    const fn set(v: usize) -> usize {
        4 * crate::compact_vote::compact_vote_set_len(v, EMERGENCY.signature_len()).div_ceil(3)
    }
    (n + 4) * set(votes_per_set) + set(1) + if include_batch { 3_000_000 } else { 0 }
}

const _: () = {
    assert!(PROFILE_ACTIVE_VALIDATOR_CAP_LAUNCH <= PROFILE_ACTIVE_VALIDATOR_CAP_COMPACT);
    assert!(PROFILE_ACTIVE_VALIDATOR_CAP_COMPACT <= PROFILE_EMERGENCY_SLH_CEILING);
    let n = PROFILE_EMERGENCY_SLH_CEILING;
    assert!(slh_view_change_subtotal_bytes(n, n, true) <= MAX_PROFILE_BLOCK_BYTES * 9 / 10);
    assert!(
        33_050 + crate::FASTPAY_COMPACT_QUORUM_CAP * 4_884
            <= crate::FASTSWAP_MAX_INTENT_BYTES * 9 / 10
    );
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValidatorProfileLimits {
    pub root_profile: bool,
    pub unified_bounds_active: bool,
    pub bridge_bounds_active: bool,
    pub compact_vote_v2_active: bool,
    pub consensus_ceiling: Option<usize>,
    pub active_validator_cap: usize,
    pub auxiliary_committee_cap: usize,
    pub fastpay_committee_cap: usize,
    pub fastpay_input_cap: usize,
    pub exact_fastpay_quorum: bool,
    pub exact_ethereum_quorum: bool,
    pub bridge_proof_tx_json_cap: usize,
    pub max_network_frame_bytes: usize,
    pub compact_vote_policy: crate::compact_vote::CompactVoteDecodePolicy,
}

impl ValidatorProfileLimits {
    /// Validate the entire schedule, including gates that have not yet activated.
    pub fn resolve_from_schedule(
        genesis: &Genesis,
        height: u64,
        unified_height: Option<u64>,
        bridge_height: Option<u64>,
        compact_vote_v2_height: Option<u64>,
    ) -> Result<Self, String> {
        validate_profile_bounds_schedule(
            genesis.root_account_hash.is_some(),
            genesis.fastpay_compact_recovery_activation_height,
            genesis.consensus_v2_activation_height,
            genesis.compact_vote_activation_height,
            unified_height,
            bridge_height,
            compact_vote_v2_height,
        )?;
        let active = |gate: Option<u64>| gate.is_some_and(|start| height >= start);
        Self::resolve(
            genesis,
            height,
            active(unified_height),
            active(bridge_height),
            active(compact_vote_v2_height),
        )
    }

    /// Resolve already-selected gates for one height.
    pub fn resolve(
        genesis: &Genesis,
        height: u64,
        unified_bounds_active: bool,
        bridge_bounds_active: bool,
        compact_vote_v2_active: bool,
    ) -> Result<Self, String> {
        if !unified_bounds_active && (bridge_bounds_active || compact_vote_v2_active) {
            return Err("bridge bounds and compact vote v2 require unified bounds".into());
        }
        let root_profile = genesis.root_account_hash.is_some();
        let rules = genesis.fastpay_profile_rules_at(height);
        let root_unified = root_profile && unified_bounds_active;
        if root_unified && !rules.compact_filings() {
            return Err("root unified bounds require compact FastPay".into());
        }
        Ok(Self {
            root_profile,
            unified_bounds_active,
            bridge_bounds_active,
            compact_vote_v2_active,
            consensus_ceiling: unified_bounds_active.then_some(if root_profile {
                PROFILE_EMERGENCY_SLH_CEILING
            } else {
                LEGACY_CONSENSUS_CAP
            }),
            active_validator_cap: if root_profile {
                rules.committee_cap()
            } else {
                LEGACY_CONSENSUS_CAP
            },
            auxiliary_committee_cap: if root_unified {
                PROFILE_ACTIVE_VALIDATOR_CAP_COMPACT
            } else {
                LEGACY_FASTSWAP_COMMITTEE_CAP
            },
            fastpay_committee_cap: if root_profile {
                rules.committee_cap()
            } else {
                PROFILE_ACTIVE_VALIDATOR_CAP_LAUNCH
            },
            fastpay_input_cap: rules.input_limit(root_profile),
            exact_fastpay_quorum: root_unified,
            exact_ethereum_quorum: bridge_bounds_active,
            bridge_proof_tx_json_cap: if bridge_bounds_active {
                crate::MAX_BRIDGE_PROOF_TX_JSON_BYTES
            } else if root_profile {
                4 * 1024 * 1024
            } else {
                crate::root_accounts::MAX_ROOT_RPC_BYTES
            },
            max_network_frame_bytes: if root_profile {
                MAX_PROFILE_FRAME_BYTES
            } else {
                4 * 1024 * 1024
            },
            compact_vote_policy: crate::compact_vote::CompactVoteDecodePolicy::for_profile(
                root_profile,
                unified_bounds_active,
                compact_vote_v2_active,
            ),
        })
    }
    fn check_size(size: usize, cap: Option<usize>) -> Result<(), String> {
        if size == 0 || cap.is_some_and(|max| size > max) {
            return Err(format!("invalid committee size {size} for bound {cap:?}"));
        }
        Ok(())
    }
    pub fn check_consensus_committee_size(&self, size: usize) -> Result<(), String> {
        Self::check_size(size, self.consensus_ceiling)
    }
    pub fn check_active_roster_size(&self, size: usize) -> Result<(), String> {
        Self::check_size(
            size,
            (self.root_profile || self.unified_bounds_active).then_some(self.active_validator_cap),
        )
    }
    pub fn check_auxiliary_committee_size(&self, size: usize) -> Result<(), String> {
        Self::check_size(size, Some(self.auxiliary_committee_cap))
    }
}

/// Validate the effective schedule after merging all committed height minima.
pub fn validate_profile_bounds_schedule(
    root_profile: bool,
    fastpay_compact_height: Option<u64>,
    consensus_v2_height: Option<u64>,
    compact_vote_v1_height: Option<u64>,
    unified_height: Option<u64>,
    bridge_height: Option<u64>,
    compact_vote_v2_height: Option<u64>,
) -> Result<(), String> {
    if [
        fastpay_compact_height,
        consensus_v2_height,
        compact_vote_v1_height,
        unified_height,
        bridge_height,
        compact_vote_v2_height,
    ]
    .contains(&Some(0))
    {
        return Err("activation heights must be positive".into());
    }
    if root_profile {
        if consensus_v2_height != Some(1) || compact_vote_v1_height != Some(1) {
            return Err("root consensus v2 and compact votes must start at genesis".into());
        }
        if unified_height.is_some_and(|u| fastpay_compact_height.is_none_or(|f| f > u)) {
            return Err("root unified bounds require compact FastPay".into());
        }
    } else if fastpay_compact_height.is_some() {
        return Err("compact FastPay requires root accounts".into());
    }
    for h in [bridge_height, compact_vote_v2_height]
        .into_iter()
        .flatten()
    {
        if unified_height.is_none_or(|u| u > h) {
            return Err("bridge bounds and compact vote v2 require unified bounds".into());
        }
    }
    if compact_vote_v1_height.is_some_and(|v| consensus_v2_height.is_none_or(|s| s > v))
        || compact_vote_v2_height.is_some_and(|c| compact_vote_v1_height.is_none_or(|v| v > c))
    {
        return Err("invalid consensus and compact vote activation order".into());
    }
    Ok(())
}

/// Compiled for a single release domain. Also used by stateless amendment validation.
pub const RELEASE: Option<u64> = None;
pub fn selected(chain: &str, digest: &str, height: u64, release: Option<u64>) -> bool {
    release.is_some_and(|h| h != 0 && height >= h)
        && chain == crate::solana_exit::TESTNET_CHAIN
        && digest == crate::solana_exit::TESTNET_GENESIS
}
#[cfg(any(test, feature = "test-second-release"))]
thread_local! {
    pub static POLICY_RELEASE_FOR_TESTS: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}
pub fn policy_release_at(chain: &str, digest: &str) -> Option<u64> {
    #[cfg(any(test, feature = "test-second-release"))]
    if let Some(h) = POLICY_RELEASE_FOR_TESTS.get() {
        return Some(h);
    }
    RELEASE.filter(|h| selected(chain, digest, *h, RELEASE))
}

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
        || members.len() > PROFILE_EMERGENCY_SLH_CEILING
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
            || self.governance.len() > PROFILE_GOVERNANCE_COUNCIL_CAP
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

#[cfg(test)]
mod bounds_tests {
    use super::*;
    #[test]
    fn height_limits() {
        let mut g = Genesis::new("bounds");
        let legacy = ValidatorProfileLimits::resolve(&g, 1, false, false, false).unwrap();
        assert!(legacy.check_consensus_committee_size(65).is_ok());
        let l = ValidatorProfileLimits::resolve(&g, 1, true, true, true).unwrap();
        assert_eq!(
            (
                l.fastpay_committee_cap,
                l.fastpay_input_cap,
                l.max_network_frame_bytes
            ),
            (7, crate::MAX_OWNED_INPUTS_PER_TRANSFER, 4194304)
        );
        assert!(
            l.check_consensus_committee_size(64).is_ok()
                && l.check_consensus_committee_size(65).is_err()
        );
        assert!(l.check_active_roster_size(65).is_err());
        assert!(l.exact_ethereum_quorum && !l.exact_fastpay_quorum);
        g.root_account_hash = Some(ChainHash::Sha3_384);
        g.consensus_v2_activation_height = Some(1);
        g.compact_vote_activation_height = Some(1);
        g.fastpay_compact_recovery_activation_height = Some(2);
        for (h, n, inputs) in [(1, 7, 16), (2, 25, 64), (3, 25, 64)] {
            let l = ValidatorProfileLimits::resolve_from_schedule(&g, h, Some(2), Some(2), Some(3))
                .unwrap();
            assert_eq!(l.bridge_bounds_active, h >= 2);
            assert_eq!(l.compact_vote_v2_active, h >= 3);
            assert_eq!((l.fastpay_committee_cap, l.fastpay_input_cap), (n, inputs));
            assert!(
                l.check_active_roster_size(n).is_ok() && l.check_active_roster_size(n + 1).is_err()
            );
            assert!(l.check_consensus_committee_size(35).is_ok());
            assert_eq!(l.check_consensus_committee_size(36).is_err(), h >= 2);
            assert!(l.check_auxiliary_committee_size(26).is_err());
            assert!(l.check_auxiliary_committee_size(25).is_ok());
            assert!(l.check_active_roster_size(0).is_err());
            assert_eq!(l.exact_fastpay_quorum, h >= 2);
        }
    }

    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn independent_roster_and_council_limits() {
        let mut g = Genesis::new("council");
        g.root_account_hash = Some(ChainHash::Sha3_384);
        let key = |i: u8| bytes_to_hex(&[i; 64]);
        let mut profile = ValidatorGenesis {
            nonce_hex: "00".repeat(32),
            governance_threshold: 1,
            governance: (0..35)
                .map(|i| ProfileGovernanceKey {
                    member_id: format!("{i:02}"),
                    public_key: key(i + 100),
                })
                .collect(),
            validators: (0..35)
                .map(|i| ValidatorRegistration {
                    binding: ValidatorBinding {
                        validator_id: format!("{i:02}"),
                        vote_key: bytes_to_hex(
                            &signature::keygen_from_seed(ACTIVE, &[i; 32])
                                .unwrap()
                                .public_key,
                        ),
                        emergency_key: key(i + 1),
                        link_key: key(i + 40),
                    },
                    vote_proof: String::new(),
                    link_proof: String::new(),
                    emergency_proof: String::new(),
                })
                .collect(),
        };
        profile.descriptor_digest(&g).unwrap();
        profile.governance.push(ProfileGovernanceKey {
            member_id: "35".into(),
            public_key: key(200),
        });
        assert_eq!(
            profile.descriptor_digest(&g).unwrap_err(),
            "invalid genesis governance roster or threshold"
        );
        profile.governance.pop();
        let mut extra = profile.validators[0].clone();
        extra.binding.validator_id = "35".into();
        profile.validators.push(extra);
        assert_eq!(
            profile.descriptor_digest(&g).unwrap_err(),
            "expected 1 to 35 validators in ascending id order"
        );
    }

    #[test]
    fn slh_subtotals() {
        for (n, q, all) in [
            (7, 2225724, 3099784),
            (25, 19628492, 28845736),
            (35, 37229268, 54273204),
            (38, 43427316, 63450900),
            (39, 46168656, 66668992),
            (40, 47241420, 69966716),
            (46, 61624004, 91421004),
            (47, 64881816, 95274756),
            (48, 68219084, 99207964),
            (64, 116213452, 172946940),
        ] {
            for (v, bytes) in [(2 * n / 3 + 1, q), (n, all)] {
                assert_eq!(slh_view_change_subtotal_bytes(n, v, false), bytes);
                assert_eq!(
                    slh_view_change_subtotal_bytes(n, v, true),
                    bytes + 3_000_000
                );
                assert_eq!(
                    bytes + 3_000_000 > MAX_PROFILE_BLOCK_BYTES,
                    if v == n { n >= 39 } else { n >= 47 }
                );
            }
        }
        assert!(slh_view_change_subtotal_bytes(35, 35, true) <= 60_397_977);
    }

    #[test]
    fn invalid_gates_fail_even_before_scheduled_activation() {
        let mut g = Genesis::new("bounds");
        let resolve = ValidatorProfileLimits::resolve;
        assert!(resolve(&g, 1, false, true, false).is_err());
        assert!(resolve(&g, 1, false, false, true).is_err());
        let schedule = ValidatorProfileLimits::resolve_from_schedule;
        assert!(schedule(&g, 1, Some(5), Some(4), None).is_err());
        assert!(schedule(&g, 1, Some(5), None, Some(6)).is_err());
        g.root_account_hash = Some(ChainHash::Sha3_384);
        g.consensus_v2_activation_height = Some(1);
        g.compact_vote_activation_height = Some(1);
        assert!(resolve(&g, 5, true, false, false).is_err());
        g.fastpay_compact_recovery_activation_height = Some(6);
        assert!(resolve(&g, 5, true, false, false).is_err());
        assert!(schedule(&g, 1, Some(5), None, None).is_err());
        assert!(schedule(&g, 1, Some(6), None, Some(5)).is_err());
        assert!(schedule(&g, 1, Some(6), Some(6), Some(6)).is_ok());
    }

    #[test]
    fn schedule_dependencies() {
        let v = validate_profile_bounds_schedule;
        for root in [true, false] {
            for f in [1, 2] {
                for b in [None, Some(2), Some(3), Some(4)] {
                    for c in [None, Some(2), Some(3), Some(4)] {
                        v(root, root.then_some(f), Some(1), Some(1), Some(2), b, c).unwrap();
                    }
                }
            }
            let valid = [
                root.then_some(1),
                Some(1),
                Some(1),
                Some(2),
                Some(2),
                Some(2),
            ];
            let check = |[f, s, a, u, b, c]: [Option<u64>; 6]| v(root, f, s, a, u, b, c);
            for i in 0..6 {
                let mut invalid = valid;
                invalid[i] = Some(0);
                assert!(check(invalid).is_err());
                if (1..=3).contains(&i) || (root && i == 0) {
                    invalid[i] = None;
                    assert!(check(invalid).is_err());
                }
            }
            for i in [4, 5] {
                let mut invalid = valid;
                invalid[i] = Some(1);
                assert!(check(invalid).is_err());
            }
            assert!(v(root, Some(3), Some(1), Some(1), Some(2), None, None).is_err());
        }
        v(false, None, None, None, None, None, None).unwrap();
        v(false, None, Some(2), Some(3), Some(1), None, Some(3)).unwrap();
        assert!(v(false, None, Some(3), Some(2), Some(1), None, Some(3)).is_err());
        assert!(v(false, None, Some(1), Some(3), Some(1), None, Some(2)).is_err());
    }

    #[test]
    fn bridge_size_constants() {
        use crate::*;
        assert_eq!(
            [
                ETHEREUM_RECEIPT_PROOF_MAX_RECEIPT_BYTES_V2,
                ETHEREUM_RECEIPT_PROOF_MAX_NODES_V2,
                ETHEREUM_RECEIPT_PROOF_MAX_INTERNAL_NODE_BYTES_V2,
                ETHEREUM_RECEIPT_PROOF_MAX_TOTAL_NODE_BYTES_V2,
                ETHEREUM_EXTERNAL_EVENT_PROOF_MAX_RAW_BYTES_V2,
                MAX_BRIDGE_PROOF_TX_JSON_BYTES,
                MAX_BRIDGE_PROOF_WRAPPER_JSON_BYTES,
                MAX_BRIDGE_SINGLETON_BATCH_PAYLOAD_BYTES
            ],
            [524288, 24, 2048, 589824, 1310720, 2097152, 129330, 2359296]
        );
    }
}
