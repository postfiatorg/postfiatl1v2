pub const OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3: &str = "postfiat-owned-certificate-domain-v3";
pub const FASTPAY_ORDER_RECOVERY_SCHEMA_V1: &str = "postfiat-fastpay-order-recovery-v1";
pub const FASTPAY_RECOVERY_POLICY_SCHEMA_V1: &str = "postfiat-fastpay-recovery-policy-v1";
pub const FASTPAY_RECOVERY_REVEAL_SCHEMA_V1: &str = "postfiat-fastpay-recovery-reveal-v1";
pub const FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1: &str =
    "postfiat-fastpay-recovery-decision-request-v1";
pub const FASTPAY_VERSION_FENCE_SCHEMA_V1: &str = "postfiat-fastpay-version-fence-v1";
pub const FASTPAY_APPLY_ACK_SCHEMA_V1: &str = "postfiat-fastpay-apply-ack-v1";
pub const FASTPAY_RECOVERY_CAPABILITIES_SCHEMA_V1: &str =
    "postfiat-fastpay-recovery-capabilities-v1";
pub const FASTPAY_RECOVERY_COMMITTEE_SCHEMA_V1: &str = "postfiat-fastpay-recovery-committee-v1";
pub const FASTPAY_RECOVERY_COMMITTEE_SCHEMA_V2: &str = "postfiat-fastpay-recovery-committee-v2";

/// Selected by ordered committee installation, never by trying alternative hashes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FastPayRecoveryCommitmentVersion {
    V1,
    V2,
}

impl FastPayRecoveryCommitmentVersion {
    pub fn for_committees(committees: &[FastPayRecoveryCommitteeV1]) -> Result<Self, String> {
        if committees.len() > MAX_FASTPAY_RECOVERY_COMMITTEES {
            return Err("too many FastPay recovery committees".to_string());
        }
        let mut version = Self::V1;
        let mut previous_epoch = 0;
        for committee in committees {
            committee.validate()?;
            let next = committee.commitment_version()?;
            if committee.committee_epoch <= previous_epoch
                || (version == Self::V2 && next == Self::V1)
            {
                return Err(
                    "FastPay committee order or commitment downgrade is invalid".to_string()
                );
            }
            previous_epoch = committee.committee_epoch;
            version = next;
        }
        Ok(version)
    }
}
pub const FASTPAY_RECOVERY_GOVERNANCE_KIND_PREFIX_V1: &str = "fastpay_recovery_bootstrap_v1:";
pub const FASTPAY_RECOVERY_GOVERNANCE_VERSION_V1: u32 = 1;
pub const FASTPAY_LOCK_ID_DOMAIN_V1: &str = "postfiat.fastpay.lock-id.v1";
pub const FASTPAY_CERTIFICATE_DIGEST_DOMAIN_V1: &str = "postfiat.fastpay.certificate.v1";
pub const MAX_FASTPAY_VALIDITY_BLOCKS: u64 = 10_000;
pub const MAX_FASTPAY_RECOVERY_BLOCKS: u64 = 10_000;
pub const MAX_FASTPAY_RECOVERY_REVEALS: usize = 4_096;
pub const MAX_FASTPAY_VERSION_FENCES: usize = 65_536;
pub const MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK: usize = 64;
pub const MAX_FASTPAY_RECOVERY_COMMITTEES: usize = 64;
pub const MAX_FASTPAY_RECOVERY_VALIDATORS: usize =
    crate::validator_profile::LEGACY_FASTPAY_COMMITTEE_CAP;
/// The active validator set is the FastPay committee under the launch rules:
/// the root-key profile cap before the compact recovery activation height.
pub const FASTPAY_LAUNCH_COMMITTEE_CAP: usize =
    crate::validator_profile::PROFILE_ACTIVE_VALIDATOR_CAP_LAUNCH;
pub const FASTPAY_PROFILE_COMMITTEE_CEILING: usize = FASTPAY_LAUNCH_COMMITTEE_CAP;
/// Inputs of one root-profile FastPay order before the activation height.
pub const FASTPAY_PROFILE_INPUT_CAP: usize = 16;
/// Root-profile validator cap from `fastpay_compact_recovery_activation_height`.
pub const FASTPAY_COMPACT_COMMITTEE_CAP: usize =
    crate::validator_profile::PROFILE_ACTIVE_VALIDATOR_CAP_COMPACT;
pub const FASTPAY_COMPACT_QUORUM_CAP: usize = 17;
const _: () = assert!(
    FASTPAY_COMPACT_QUORUM_CAP
        == FASTPAY_COMPACT_COMMITTEE_CAP - (FASTPAY_COMPACT_COMMITTEE_CAP - 1) / 3
);
pub const FASTPAY_TRIM_CANDIDATE_MULTIPLIER: usize = 2;
pub const fn fastpay_max_trim_candidates(committee_len: usize) -> Option<usize> {
    committee_len.checked_mul(FASTPAY_TRIM_CANDIDATE_MULTIPLIER)
}
pub const fn fastpay_bft_quorum(validator_count: usize) -> Option<usize> {
    if validator_count == 0 {
        None
    } else {
        Some(validator_count - (validator_count - 1) / 3)
    }
}

/// Root-profile inputs of one order from the activation height. A quorum
/// filing (17 of 25 votes) at 64 inputs fits the 131,072-byte filing limit;
/// a reveal carrying all 25 votes at 64 inputs does not, and the text form
/// refuses it too.
pub const FASTPAY_COMPACT_INPUT_CAP: usize = 64;

/// The FastPay caps and filing forms of the root-key profile at one height,
/// from `Genesis::fastpay_profile_rules_at` (or [`FastPayProfileRules::at`]
/// with the genesis activation height). Every cap check and every filing
/// check takes its rule from here, so all validators agree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FastPayProfileRules {
    require_input_commitment: bool,
    compact: bool,
}

impl FastPayProfileRules {
    /// The rules of every chain without the activation height: 7 validators,
    /// 16 inputs, filings in tags 6 and 7 only.
    pub const LEGACY: Self = Self {
        compact: false,
        require_input_commitment: false,
    };
    /// From the activation height (root-key profile): 25 validators, 64
    /// inputs, filings in tags 9 and 10 only.
    pub const COMPACT: Self = Self {
        compact: true,
        require_input_commitment: false,
    };

    pub fn is_compact(self) -> bool {
        self.compact
    }

    pub fn with_input_commitment(mut self, required: bool) -> Self {
        self.require_input_commitment = required;
        self
    }

    pub fn requires_input_commitment(self) -> bool {
        self.require_input_commitment
    }

    pub fn at(activation_height: Option<u64>, height: u64) -> Self {
        Self {
            require_input_commitment: false,
            compact: activation_height.is_some_and(|a| a > 0 && height >= a),
        }
    }

    /// Compact filings (tags 9 and 10) are accepted, and tags 6 and 7 are
    /// refused, on the root-key profile.
    pub fn compact_filings(self) -> bool {
        self.compact
    }

    /// Root-profile cap on active validators, FastPay committee members,
    /// voters per certificate and attestations per decision.
    pub fn committee_cap(self) -> usize {
        if self.compact {
            FASTPAY_COMPACT_COMMITTEE_CAP
        } else {
            FASTPAY_LAUNCH_COMMITTEE_CAP
        }
    }

    pub fn input_cap(self) -> usize {
        if self.compact {
            FASTPAY_COMPACT_INPUT_CAP
        } else {
            FASTPAY_PROFILE_INPUT_CAP
        }
    }

    pub fn input_limit(self, root_profile: bool) -> usize {
        if root_profile {
            self.input_cap()
        } else {
            MAX_OWNED_INPUTS_PER_TRANSFER
        }
    }

    pub fn voter_limit(self, root_profile: bool) -> usize {
        if root_profile {
            self.committee_cap()
        } else {
            MAX_FASTPAY_RECOVERY_VALIDATORS
        }
    }
}

/// Input cap of the rules before the activation height.
pub fn fastpay_input_limit(root_profile: bool) -> usize {
    FastPayProfileRules::LEGACY.input_limit(root_profile)
}

/// Shape bound of stored and committed FastPay data: the largest any height
/// allows. Nothing above the bound of its height is ever stored, because
/// every entry point checks that bound first (with the same error), so on a
/// chain without the activation height this accepts exactly what 7 did.
fn fastpay_voter_limit(root_profile: bool) -> usize {
    FastPayProfileRules::COMPACT.voter_limit(root_profile)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FastPayRecoveryPolicyV1 {
    /// Signed, permanent suite retirement heights for the root-account lane.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    pub retired_schemes: std::collections::BTreeMap<String, u64>,
    pub schema: String,
    pub activation_height: u64,
    pub max_validity_blocks: u64,
    pub max_recovery_blocks: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FastPayRecoveryCapabilitiesV1 {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mint_version: Option<u64>,
    pub schema: String,
    pub domain: OwnedCertificateDomain,
    pub committee_epoch: u64,
    pub current_height: u64,
    pub validator_count: usize,
    pub quorum: usize,
    pub policy: FastPayRecoveryPolicyV1,
}

impl FastPayRecoveryCapabilitiesV1 {
    pub fn validate(&self) -> Result<(), String> {
        self.policy.validate()?;
        if self.schema != FASTPAY_RECOVERY_CAPABILITIES_SCHEMA_V1
            || self.domain.schema != OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3
            || self.committee_epoch == 0
            || self.validator_count == 0
            || self.quorum == 0
            || self.quorum > self.validator_count
            // The serving node reports the active committee, whose own
            // validate() pins quorum to expected_quorum(validator count).
            || FastPayRecoveryCommitteeV1::expected_quorum(self.validator_count)
                != Some(self.quorum)
        {
            return Err("FastPay recovery capabilities are invalid".to_string());
        }
        Ok(())
    }
}

impl FastPayRecoveryPolicyV1 {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema != FASTPAY_RECOVERY_POLICY_SCHEMA_V1 {
            return Err("FastPay recovery policy schema mismatch".to_string());
        }
        if self.retired_schemes.iter().any(|(scheme, height)| {
            *height == 0
                || ![
                    crate::root_accounts::EVERYDAY.algorithm_id(),
                    postfiat_crypto_provider::signature::SignatureScheme::MlDsa65.algorithm_id(),
                    crate::root_accounts::ROOT.algorithm_id(),
                ]
                .contains(&scheme.as_str())
        }) {
            return Err("invalid FastPay scheme retirement".into());
        }
        if self.activation_height == 0
            || self.max_validity_blocks == 0
            || self.max_validity_blocks > MAX_FASTPAY_VALIDITY_BLOCKS
            || self.max_recovery_blocks == 0
            || self.max_recovery_blocks > MAX_FASTPAY_RECOVERY_BLOCKS
        {
            return Err("FastPay recovery policy heights are invalid or unbounded".to_string());
        }
        Ok(())
    }

    pub fn state_commitment_bytes(&self) -> Result<Vec<u8>, String> {
        self.validate()?;
        let mut bytes = b"postfiat.fastpay.recovery-policy.state.v1\0".to_vec();
        fastpay_commit_text(&mut bytes, &self.schema);
        bytes.extend_from_slice(&self.activation_height.to_be_bytes());
        bytes.extend_from_slice(&self.max_validity_blocks.to_be_bytes());
        bytes.extend_from_slice(&self.max_recovery_blocks.to_be_bytes());
        for (scheme, height) in &self.retired_schemes {
            fastpay_commit_text(&mut bytes, scheme);
            bytes.extend_from_slice(&height.to_be_bytes());
        }
        Ok(bytes)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FastPayRecoveryValidatorV1 {
    pub validator_id: String,
    pub algorithm_id: String,
    pub public_key_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FastPayRecoveryCommitteeV1 {
    pub schema: String,
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub committee_epoch: u64,
    pub valid_from_height: u64,
    pub new_orders_through_height: u64,
    pub registry_root: String,
    pub quorum: usize,
    pub validators: Vec<FastPayRecoveryValidatorV1>,
}

impl FastPayRecoveryCommitteeV1 {
    pub fn scheme(&self) -> Result<postfiat_crypto_provider::SignatureScheme, String> {
        let first = self.validators.first().ok_or("empty FastPay roster")?;
        let scheme = crate::validator_profile::signer_scheme(&first.algorithm_id)?;
        if !matches!(
            scheme,
            postfiat_crypto_provider::SignatureScheme::MlDsa65 | crate::validator_profile::ACTIVE
        ) || self
            .validators
            .iter()
            .any(|v| v.algorithm_id != first.algorithm_id)
        {
            return Err("FastPay committee must use one active ML suite".into());
        }
        Ok(scheme)
    }

    pub fn from_public_keys(
        chain_id: String,
        genesis_hash: String,
        protocol_version: u32,
        committee_epoch: u64,
        valid_from_height: u64,
        new_orders_through_height: u64,
        validator_public_keys: Vec<(String, String)>,
    ) -> Result<Self, String> {
        Self::from_public_keys_for_scheme(
            chain_id,
            genesis_hash,
            protocol_version,
            committee_epoch,
            valid_from_height,
            new_orders_through_height,
            validator_public_keys,
            postfiat_crypto_provider::SignatureScheme::MlDsa65,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn from_public_keys_for_scheme(
        chain_id: String,
        genesis_hash: String,
        protocol_version: u32,
        committee_epoch: u64,
        valid_from_height: u64,
        new_orders_through_height: u64,
        mut validator_public_keys: Vec<(String, String)>,
        scheme: postfiat_crypto_provider::SignatureScheme,
    ) -> Result<Self, String> {
        validator_public_keys.sort_by(|left, right| left.0.cmp(&right.0));
        if validator_public_keys
            .windows(2)
            .any(|pair| pair[0].0 == pair[1].0)
        {
            return Err("FastPay recovery committee contains a duplicate validator".to_string());
        }
        let validators = validator_public_keys
            .into_iter()
            .map(
                |(validator_id, public_key_hex)| FastPayRecoveryValidatorV1 {
                    validator_id,
                    algorithm_id: scheme.algorithm_id().into(),
                    public_key_hex,
                },
            )
            .collect::<Vec<_>>();
        let mut committee = Self {
            schema: FASTPAY_RECOVERY_COMMITTEE_SCHEMA_V2.to_string(),
            chain_id,
            genesis_hash,
            protocol_version,
            committee_epoch,
            valid_from_height,
            new_orders_through_height,
            registry_root: String::new(),
            quorum: Self::expected_quorum(validators.len()).unwrap_or(0),
            validators,
        };
        committee.registry_root = committee.computed_root()?;
        committee.validate()?;
        Ok(committee)
    }

    pub fn expected_quorum(validator_count: usize) -> Option<usize> {
        fastpay_bft_quorum(validator_count)
    }

    pub fn commitment_version(&self) -> Result<FastPayRecoveryCommitmentVersion, String> {
        match self.schema.as_str() {
            FASTPAY_RECOVERY_COMMITTEE_SCHEMA_V1 => Ok(FastPayRecoveryCommitmentVersion::V1),
            FASTPAY_RECOVERY_COMMITTEE_SCHEMA_V2 => Ok(FastPayRecoveryCommitmentVersion::V2),
            _ => Err("FastPay recovery committee schema mismatch".to_string()),
        }
    }

    fn root_domain(&self) -> Result<&'static str, String> {
        Ok(match self.commitment_version()? {
            FastPayRecoveryCommitmentVersion::V1 => "postfiat.fastpay.recovery-committee.root.v1",
            FastPayRecoveryCommitmentVersion::V2 => "postfiat.fastpay.recovery-committee.root.v2",
        })
    }

    pub fn root_preimage(&self) -> Result<Vec<u8>, String> {
        let version = self.commitment_version()?;
        if self.validators.is_empty()
            || self.validators.len()
                > fastpay_voter_limit(self.validators.first().is_some_and(|v| {
                    v.algorithm_id == crate::validator_profile::ACTIVE.algorithm_id()
                }))
            || self.chain_id.is_empty()
            || validate_lower_hex_len("fastpay_committee.genesis_hash", &self.genesis_hash, 96)
                .is_err()
            || self.committee_epoch == 0
            || self.valid_from_height == 0
            || self.new_orders_through_height < self.valid_from_height
        {
            return Err("FastPay recovery committee size or epoch is invalid".to_string());
        }
        let mut bytes = self.root_domain()?.as_bytes().to_vec();
        bytes.push(0);
        fastpay_commit_text(&mut bytes, &self.chain_id);
        fastpay_commit_text(&mut bytes, &self.genesis_hash);
        bytes.extend_from_slice(&self.protocol_version.to_be_bytes());
        bytes.extend_from_slice(&self.committee_epoch.to_be_bytes());
        if version == FastPayRecoveryCommitmentVersion::V2 {
            bytes.extend_from_slice(&self.valid_from_height.to_be_bytes());
            bytes.extend_from_slice(&self.new_orders_through_height.to_be_bytes());
        }
        bytes.extend_from_slice(&(self.validators.len() as u64).to_be_bytes());
        let scheme = self.scheme()?;
        if scheme == postfiat_crypto_provider::SignatureScheme::MlDsa65
            && self.validators.len() > FASTPAY_LAUNCH_COMMITTEE_CAP
        {
            return Err("FastPay text quorum exceeds launch cap".into());
        }
        let mut previous = None;
        for validator in &self.validators {
            if validator.validator_id.is_empty()
                || validator.validator_id.len() > crate::validator_profile::MAX_VALIDATOR_ID_BYTES
                || (scheme == crate::validator_profile::ACTIVE
                    && (version != FastPayRecoveryCommitmentVersion::V2
                        || validator.public_key_hex.len() != scheme.public_key_len() * 2))
                || previous.is_some_and(|value| value >= validator.validator_id.as_str())
            {
                return Err("FastPay recovery validators are not canonical".to_string());
            }
            validate_lower_hex_max(
                "fastpay_committee.public_key_hex",
                &validator.public_key_hex,
                if scheme == crate::validator_profile::ACTIVE {
                    scheme.public_key_len() * 2
                } else {
                    MAX_TRANSFER_PUBLIC_KEY_HEX_LEN
                },
            )?;
            fastpay_commit_text(&mut bytes, &validator.validator_id);
            fastpay_commit_text(&mut bytes, &validator.algorithm_id);
            fastpay_commit_text(&mut bytes, &validator.public_key_hex);
            previous = Some(validator.validator_id.as_str());
        }
        Ok(bytes)
    }

    pub fn computed_root(&self) -> Result<String, String> {
        Ok(hash_hex_domain(self.root_domain()?, &self.root_preimage()?))
    }

    pub fn validate(&self) -> Result<(), String> {
        self.commitment_version()?;
        if self.quorum != Self::expected_quorum(self.validators.len()).unwrap_or(0)
            || self.registry_root != self.computed_root()?
        {
            return Err("FastPay recovery committee is invalid".to_string());
        }
        Ok(())
    }

    pub fn validator_public_keys(&self) -> Vec<(String, String)> {
        self.validators
            .iter()
            .map(|validator| {
                (
                    validator.validator_id.clone(),
                    validator.public_key_hex.clone(),
                )
            })
            .collect()
    }

    pub fn certificate_domain(&self) -> OwnedCertificateDomain {
        OwnedCertificateDomain {
            schema: OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3.to_string(),
            chain_id: self.chain_id.clone(),
            genesis_hash: self.genesis_hash.clone(),
            protocol_version: self.protocol_version,
            registry_id: self.registry_root.clone(),
        }
    }

    pub fn state_commitment_bytes(&self) -> Result<Vec<u8>, String> {
        self.validate()?;
        let mut bytes = match self.commitment_version()? {
            FastPayRecoveryCommitmentVersion::V1 => {
                b"postfiat.fastpay.recovery-committee.state.v1\0"
            }
            FastPayRecoveryCommitmentVersion::V2 => {
                b"postfiat.fastpay.recovery-committee.state.v2\0"
            }
        }
        .to_vec();
        fastpay_commit_text(&mut bytes, &self.schema);
        bytes.extend_from_slice(&self.root_preimage()?);
        bytes.extend_from_slice(&self.valid_from_height.to_be_bytes());
        bytes.extend_from_slice(&self.new_orders_through_height.to_be_bytes());
        fastpay_commit_text(&mut bytes, &self.registry_root);
        bytes.extend_from_slice(&(self.quorum as u64).to_be_bytes());
        Ok(bytes)
    }
}

pub const FASTPAY_COMMITTEE_HEALTH_SCHEMA_V1: &str = "postfiat-fastpay-committee-health-v1";
pub const FASTPAY_COMMITTEE_HEALTH_OK: &str = "ok";
pub const FASTPAY_COMMITTEE_HEALTH_DRIFT: &str = "drift";
pub const FASTPAY_COMMITTEE_HEALTH_EXPIRING: &str = "expiring";
pub const FASTPAY_COMMITTEE_HEALTH_NO_FAULT_TOLERANCE: &str = "no_fault_tolerance";
pub const FASTPAY_COMMITTEE_HEALTH_STALLED: &str = "stalled";
pub const FASTPAY_COMMITTEE_HEALTH_INACTIVE: &str = "inactive";
pub const FASTPAY_COMMITTEE_HEALTH_ERROR: &str = "error";
pub const FASTPAY_COMMITTEE_SEVERITY_OK: &str = "ok";
pub const FASTPAY_COMMITTEE_SEVERITY_WARN: &str = "warn";
pub const FASTPAY_COMMITTEE_SEVERITY_CRITICAL: &str = "critical";
/// Default lead times before the last installed order height with no later
/// epoch installed. These two numbers are operator alarm settings, not
/// protocol rules; at the devnet's recent pace of a few hundred blocks a day
/// they give days of notice.
pub const FASTPAY_COMMITTEE_EXPIRY_WARN_BLOCKS: u64 = 2_000;
pub const FASTPAY_COMMITTEE_EXPIRY_CRITICAL_BLOCKS: u64 = 500;
/// The same alarms when the FastPay committee rules v1 are not in force. A
/// missed deadline is then permanent (no later epoch can be installed), so
/// they start earlier. Operator settings, not protocol rules.
pub const FASTPAY_COMMITTEE_EXPIRY_WARN_BLOCKS_WITHOUT_RULES_V1: u64 = 5_000;
pub const FASTPAY_COMMITTEE_EXPIRY_CRITICAL_BLOCKS_WITHOUT_RULES_V1: u64 = 2_000;
/// Fewest members with one fault tolerated (`n >= 3f + 1`, `f = 1`).
pub const FASTPAY_COMMITTEE_MIN_FAULT_TOLERANT_SIZE: usize = 4;

/// Settings for `fastpay_committee_health_v1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FastPayCommitteeHealthSettingsV1 {
    /// Warn this many blocks before the last installed order height when no
    /// later epoch is installed.
    pub expiry_warn_blocks: u64,
    /// Critical from this many blocks before it.
    pub expiry_critical_blocks: u64,
    /// Both lead times when the committee rules v1 are not in force.
    pub expiry_warn_blocks_without_rules_v1: u64,
    pub expiry_critical_blocks_without_rules_v1: u64,
    /// The governed FastPay committee rules v1 are in force: a lapsed window
    /// can still be followed by a new epoch.
    pub committee_rules_v1_active: bool,
}

impl Default for FastPayCommitteeHealthSettingsV1 {
    fn default() -> Self {
        Self {
            expiry_warn_blocks: FASTPAY_COMMITTEE_EXPIRY_WARN_BLOCKS,
            expiry_critical_blocks: FASTPAY_COMMITTEE_EXPIRY_CRITICAL_BLOCKS,
            expiry_warn_blocks_without_rules_v1:
                FASTPAY_COMMITTEE_EXPIRY_WARN_BLOCKS_WITHOUT_RULES_V1,
            expiry_critical_blocks_without_rules_v1:
                FASTPAY_COMMITTEE_EXPIRY_CRITICAL_BLOCKS_WITHOUT_RULES_V1,
            committee_rules_v1_active: false,
        }
    }
}

impl FastPayCommitteeHealthSettingsV1 {
    /// No expiry alarm, for reading a committee's membership only.
    pub fn without_expiry(self) -> Self {
        Self {
            expiry_warn_blocks: 0,
            expiry_critical_blocks: 0,
            expiry_warn_blocks_without_rules_v1: 0,
            expiry_critical_blocks_without_rules_v1: 0,
            ..self
        }
    }
}

/// How one installed FastPay committee compares with the current validator
/// set and registry keys. Read-only; never part of replicated state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastPayCommitteeComparisonV1 {
    pub committee_epoch: u64,
    pub valid_from_height: u64,
    pub new_orders_through_height: u64,
    pub registry_root: String,
    pub size: usize,
    pub quorum: usize,
    /// Members whose committee entry is in the node's registry with the same
    /// key: exactly the members a node's signing path lets sign.
    pub eligible_signers: usize,
    /// Members in the validator set whose registered key has changed.
    pub stale_key_members: Vec<String>,
    /// Members no longer in the validator set. Their committee keys still
    /// count in certificate checks until the epoch ends.
    pub members_not_in_validator_set: Vec<String>,
    /// Validators in the set that are not members.
    pub validators_not_in_committee: Vec<String>,
    pub matches_validator_set: bool,
    /// Fewer members able to sign than the quorum.
    pub stalled: bool,
}

/// FastPay committee health at one height, shown by `status` and `top`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastPayCommitteeHealthV1 {
    pub schema: String,
    pub height: u64,
    /// The most severe finding: `ok`, `drift`, `expiring`,
    /// `no_fault_tolerance`, `stalled`, `inactive` or `error`.
    pub state: String,
    /// `ok`, `warn` or `critical`.
    pub severity: String,
    pub validator_set_size: usize,
    /// The committee admitting new orders at `height`, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<FastPayCommitteeComparisonV1>,
    /// Eligible signers above the quorum in the active committee: how many
    /// signers can be offline before FastPay stops.
    pub spare_signers: usize,
    /// Every installed epoch that starts after `height`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub upcoming: Vec<FastPayCommitteeComparisonV1>,
    /// The last installed committee.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest: Option<FastPayCommitteeComparisonV1>,
    /// The last height at which some installed committee admits orders,
    /// following epochs that start where the previous one ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orders_admitted_through_height: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocks_until_orders_stop: Option<u64>,
    /// One plain sentence per finding, most severe first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub findings: Vec<String>,
    /// All findings in one line, for a single alarm message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

impl FastPayCommitteeHealthV1 {
    /// The report when the committee could not be compared at all (for example
    /// the registry could not be read). Always critical: silence would hide it.
    pub fn error(height: u64, message: impl Into<String>) -> Self {
        let message = format!(
            "FastPay committee health could not be computed: {}",
            message.into()
        );
        Self {
            schema: FASTPAY_COMMITTEE_HEALTH_SCHEMA_V1.to_string(),
            height,
            state: FASTPAY_COMMITTEE_HEALTH_ERROR.to_string(),
            severity: FASTPAY_COMMITTEE_SEVERITY_CRITICAL.to_string(),
            validator_set_size: 0,
            active: None,
            spare_signers: 0,
            upcoming: Vec::new(),
            latest: None,
            orders_admitted_through_height: None,
            blocks_until_orders_stop: None,
            findings: vec![message.clone()],
            warning: Some(message),
        }
    }
}

impl FastPayCommitteeComparisonV1 {
    fn of(
        committee: &FastPayRecoveryCommitteeV1,
        validator_set: &std::collections::BTreeSet<&str>,
        registered_keys: &[(String, String)],
    ) -> Self {
        let mut eligible_signers = 0;
        let mut stale_key_members = Vec::new();
        let mut members_not_in_validator_set = Vec::new();
        for member in &committee.validators {
            // Who can sign: an active validator whose current key is the
            // member key. A key kept in the registry for a validator outside
            // the active set cannot sign.
            if validator_set.contains(member.validator_id.as_str())
                && registered_keys
                    .iter()
                    .any(|(id, key)| id == &member.validator_id && key == &member.public_key_hex)
            {
                eligible_signers += 1;
            }
            if !validator_set.contains(member.validator_id.as_str()) {
                members_not_in_validator_set.push(member.validator_id.clone());
            } else if !registered_keys
                .iter()
                .any(|(id, key)| id == &member.validator_id && key == &member.public_key_hex)
            {
                stale_key_members.push(member.validator_id.clone());
            }
        }
        let validators_not_in_committee = validator_set
            .iter()
            .filter(|id| {
                !committee
                    .validators
                    .iter()
                    .any(|member| member.validator_id == **id)
            })
            .map(|id| (*id).to_string())
            .collect::<Vec<_>>();
        let matches_validator_set = stale_key_members.is_empty()
            && members_not_in_validator_set.is_empty()
            && validators_not_in_committee.is_empty();
        Self {
            committee_epoch: committee.committee_epoch,
            valid_from_height: committee.valid_from_height,
            new_orders_through_height: committee.new_orders_through_height,
            registry_root: committee.registry_root.clone(),
            size: committee.validators.len(),
            quorum: committee.quorum,
            eligible_signers,
            stale_key_members,
            members_not_in_validator_set,
            validators_not_in_committee,
            matches_validator_set,
            stalled: eligible_signers < committee.quorum,
        }
    }

    fn differences(&self) -> String {
        let mut parts = Vec::new();
        if !self.stale_key_members.is_empty() {
            parts.push(format!("stale key: {}", self.stale_key_members.join(", ")));
        }
        if !self.members_not_in_validator_set.is_empty() {
            parts.push(format!(
                "not in validator set: {}",
                self.members_not_in_validator_set.join(", ")
            ));
        }
        if !self.validators_not_in_committee.is_empty() {
            parts.push(format!(
                "missing from committee: {}",
                self.validators_not_in_committee.join(", ")
            ));
        }
        parts.join("; ")
    }
}

/// Compares every installed FastPay committee that admits orders now or later
/// with the validator set and the registered keys at `height`. `None` when
/// FastPay was never bootstrapped. The active committee is chosen as every
/// FastPay read chooses it: the highest epoch whose order range contains
/// `height`. `eligible_signers` counts members in `validator_set` whose key in
/// `registered_keys` is their member key: the validators that can sign.
pub fn fastpay_committee_health_v1(
    committees: &[FastPayRecoveryCommitteeV1],
    height: u64,
    validator_set: &[String],
    registered_keys: &[(String, String)],
    settings: FastPayCommitteeHealthSettingsV1,
) -> Option<FastPayCommitteeHealthV1> {
    let last = committees.last()?;
    let set = validator_set
        .iter()
        .map(String::as_str)
        .collect::<std::collections::BTreeSet<_>>();
    let compare = |committee| FastPayCommitteeComparisonV1::of(committee, &set, registered_keys);
    let active = committees
        .iter()
        .filter(|committee| {
            committee.valid_from_height <= height && height <= committee.new_orders_through_height
        })
        .max_by_key(|committee| committee.committee_epoch)
        .map(compare);
    let mut upcoming = committees
        .iter()
        .filter(|committee| committee.valid_from_height > height)
        .map(compare)
        .collect::<Vec<_>>();
    upcoming.sort_by_key(|committee| committee.valid_from_height);
    let latest = compare(last);
    let spare_signers = active.as_ref().map_or(0, |active| {
        active.eligible_signers.saturating_sub(active.quorum)
    });
    // Coverage: from the active window, follow epochs that start right after.
    let orders_admitted_through_height = active.as_ref().map(|active| {
        let mut through = active.new_orders_through_height;
        for next in &upcoming {
            if next.valid_from_height == through.saturating_add(1) {
                through = next.new_orders_through_height;
            }
        }
        through
    });
    let blocks_until_orders_stop =
        orders_admitted_through_height.map(|through| through.saturating_sub(height));

    const CRITICAL: u8 = 2;
    const WARN: u8 = 1;
    let mut findings: Vec<(u8, &'static str, String)> = Vec::new();
    let next_start = |through: u64| through.saturating_add(1);
    let lapse_note = if settings.committee_rules_v1_active {
        "With the FastPay committee rules v1 in force, a new epoch installed now starts one \
         block after its installing block."
    } else {
        "Without the FastPay committee rules v1, no later epoch can be installed once a \
         window has ended: owned-lane funds stay frozen until a protocol change."
    };
    match &active {
        None => {
            let first_start = committees.iter().map(|c| c.valid_from_height).min();
            match upcoming.first() {
                Some(next) if first_start == Some(next.valid_from_height) => findings.push((
                    WARN,
                    FASTPAY_COMMITTEE_HEALTH_INACTIVE,
                    format!(
                        "FastPay admits no orders yet; committee epoch {} starts at height {}.",
                        next.committee_epoch, next.valid_from_height
                    ),
                )),
                Some(next) => findings.push((
                    CRITICAL,
                    FASTPAY_COMMITTEE_HEALTH_INACTIVE,
                    format!(
                        "FastPay admits no new orders at height {height}; the next committee, \
                         epoch {}, starts at height {}. Owned-lane funds cannot move until then.",
                        next.committee_epoch, next.valid_from_height
                    ),
                )),
                None => findings.push((
                    CRITICAL,
                    FASTPAY_COMMITTEE_HEALTH_INACTIVE,
                    format!(
                        "FastPay admits no new orders at height {height}: committee epoch {} \
                         stopped at height {} and no later epoch is installed. Owned-lane funds \
                         cannot move. {lapse_note}",
                        latest.committee_epoch, latest.new_orders_through_height
                    ),
                )),
            }
        }
        Some(active) => {
            if active.stalled {
                findings.push((
                    CRITICAL,
                    FASTPAY_COMMITTEE_HEALTH_STALLED,
                    format!(
                        "FastPay is stopped: committee epoch {} has {} of {} members able to \
                         sign and needs {} ({}).",
                        active.committee_epoch,
                        active.eligible_signers,
                        active.size,
                        active.quorum,
                        active.differences()
                    ),
                ));
            }
            if active.size < FASTPAY_COMMITTEE_MIN_FAULT_TOLERANT_SIZE {
                findings.push((
                    CRITICAL,
                    FASTPAY_COMMITTEE_HEALTH_NO_FAULT_TOLERANCE,
                    format!(
                        "FastPay committee epoch {} has {} member(s) and needs {}: any one \
                         member offline stops FastPay.",
                        active.committee_epoch, active.size, active.quorum
                    ),
                ));
            }
            if !active.members_not_in_validator_set.is_empty() {
                findings.push((
                    CRITICAL,
                    FASTPAY_COMMITTEE_HEALTH_DRIFT,
                    format!(
                        "FastPay committee epoch {} still contains {}, no longer in the \
                         validator set; their committee keys still count toward certificates \
                         until height {}.",
                        active.committee_epoch,
                        active.members_not_in_validator_set.join(", "),
                        active.new_orders_through_height
                    ),
                ));
            }
            if !active.stalled
                && (!active.stale_key_members.is_empty()
                    || !active.validators_not_in_committee.is_empty())
            {
                findings.push((
                    if spare_signers == 0 { CRITICAL } else { WARN },
                    FASTPAY_COMMITTEE_HEALTH_DRIFT,
                    format!(
                        "FastPay committee epoch {} differs from the validator set ({}). {} of \
                         {} members can sign, quorum {}, spare {}: {} more signer(s) offline \
                         stops FastPay. A rotated-out key still counts toward certificates \
                         until height {}. The next epoch can start no earlier than height {}.",
                        active.committee_epoch,
                        active.differences(),
                        active.eligible_signers,
                        active.size,
                        active.quorum,
                        spare_signers,
                        spare_signers + 1,
                        active.new_orders_through_height,
                        next_start(active.new_orders_through_height)
                    ),
                ));
            }
        }
    }
    for next in &upcoming {
        if next.stalled || next.size < FASTPAY_COMMITTEE_MIN_FAULT_TOLERANT_SIZE {
            findings.push((
                CRITICAL,
                if next.stalled {
                    FASTPAY_COMMITTEE_HEALTH_STALLED
                } else {
                    FASTPAY_COMMITTEE_HEALTH_NO_FAULT_TOLERANCE
                },
                format!(
                    "Installed committee epoch {}, from height {}, would stop FastPay: {} of {} \
                     members able to sign, quorum {} ({}).",
                    next.committee_epoch,
                    next.valid_from_height,
                    next.eligible_signers,
                    next.size,
                    next.quorum,
                    next.differences()
                ),
            ));
        } else if !next.matches_validator_set {
            findings.push((
                WARN,
                FASTPAY_COMMITTEE_HEALTH_DRIFT,
                format!(
                    "Installed committee epoch {}, from height {}, differs from the validator \
                     set ({}).",
                    next.committee_epoch,
                    next.valid_from_height,
                    next.differences()
                ),
            ));
        } else if active
            .as_ref()
            .is_some_and(|active| !active.matches_validator_set)
        {
            findings.push((
                WARN,
                FASTPAY_COMMITTEE_HEALTH_DRIFT,
                format!(
                    "Epoch {} matches the validator set and admits orders from height {}.",
                    next.committee_epoch, next.valid_from_height
                ),
            ));
        }
    }
    if let (Some(through), Some(left)) = (orders_admitted_through_height, blocks_until_orders_stop)
    {
        // An installed epoch that starts after a gap: orders stop, then resume.
        let after_gap = upcoming
            .iter()
            .filter(|next| next.valid_from_height > through.saturating_add(1))
            .min_by_key(|next| next.valid_from_height);
        let (warn_blocks, critical_blocks) =
            if settings.committee_rules_v1_active || after_gap.is_some() {
                (settings.expiry_warn_blocks, settings.expiry_critical_blocks)
            } else {
                (
                    settings.expiry_warn_blocks_without_rules_v1,
                    settings.expiry_critical_blocks_without_rules_v1,
                )
            };
        let severity = if left <= critical_blocks {
            Some(CRITICAL)
        } else if left <= warn_blocks {
            Some(WARN)
        } else {
            None
        };
        if let Some(severity) = severity {
            let message = match after_gap {
                Some(next) => format!(
                    "FastPay stops admitting orders after height {through}, {left} block(s) from \
                     now, and resumes only at height {} when committee epoch {} starts: no \
                     orders for {} block(s).",
                    next.valid_from_height,
                    next.committee_epoch,
                    next.valid_from_height - through - 1
                ),
                None => format!(
                    "FastPay stops admitting orders after height {through}, {left} block(s) \
                     from now, and no later epoch is installed. Install the next epoch by \
                     block {through}. {lapse_note}"
                ),
            };
            findings.push((severity, FASTPAY_COMMITTEE_HEALTH_EXPIRING, message));
        }
    }
    if let Some(active) = &active {
        if upcoming.is_empty()
            && !active.matches_validator_set
            && !findings
                .iter()
                .any(|(_, state, _)| *state == FASTPAY_COMMITTEE_HEALTH_EXPIRING)
        {
            findings.push((
                WARN,
                FASTPAY_COMMITTEE_HEALTH_DRIFT,
                format!(
                    "No installed epoch matches the validator set. Prepare epoch {} with \
                     `postfiat-node fastpay-committee-prepare`; it starts at height {} and must \
                     be installed by block {}.",
                    active.committee_epoch + 1,
                    next_start(active.new_orders_through_height),
                    active.new_orders_through_height
                ),
            ));
        }
    }
    // Most severe first; the first finding of the top severity names the state.
    findings.sort_by_key(|finding| std::cmp::Reverse(finding.0));
    let (severity, state) = match findings.first() {
        Some((CRITICAL, state, _)) => (FASTPAY_COMMITTEE_SEVERITY_CRITICAL, *state),
        Some((_, state, _)) => (FASTPAY_COMMITTEE_SEVERITY_WARN, *state),
        None => (FASTPAY_COMMITTEE_SEVERITY_OK, FASTPAY_COMMITTEE_HEALTH_OK),
    };
    let findings = findings
        .into_iter()
        .map(|(_, _, message)| message)
        .collect::<Vec<_>>();
    let warning = (!findings.is_empty()).then(|| findings.join(" "));
    Some(FastPayCommitteeHealthV1 {
        schema: FASTPAY_COMMITTEE_HEALTH_SCHEMA_V1.to_string(),
        height,
        state: state.to_string(),
        severity: severity.to_string(),
        validator_set_size: set.len(),
        active,
        spare_signers,
        upcoming,
        latest: Some(latest),
        orders_admitted_through_height,
        blocks_until_orders_stop,
        findings,
        warning,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FastPayRecoveryGovernancePayloadV1 {
    pub policy: FastPayRecoveryPolicyV1,
    pub committee: FastPayRecoveryCommitteeV1,
}

impl FastPayRecoveryGovernancePayloadV1 {
    pub fn payload_bytes(&self) -> Result<Vec<u8>, String> {
        self.policy.validate()?;
        self.committee.validate()?;
        if self.policy.activation_height > self.committee.valid_from_height {
            return Err("FastPay committee cannot activate before the recovery policy".to_string());
        }
        let mut bytes = b"postfiat.fastpay.recovery-governance-bootstrap.v1\0".to_vec();
        let policy = self.policy.state_commitment_bytes()?;
        let committee = self.committee.state_commitment_bytes()?;
        bytes.extend_from_slice(&(policy.len() as u64).to_be_bytes());
        bytes.extend_from_slice(&policy);
        bytes.extend_from_slice(&(committee.len() as u64).to_be_bytes());
        bytes.extend_from_slice(&committee);
        Ok(bytes)
    }

    pub fn payload_id(&self) -> Result<String, String> {
        Ok(hash_hex_domain(
            "postfiat.fastpay.recovery-governance-bootstrap.v1",
            &self.payload_bytes()?,
        ))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FastPayRecoveryGovernanceBootstrapV1 {
    pub amendment: GovernanceAmendment,
    pub payload: FastPayRecoveryGovernancePayloadV1,
}

impl FastPayRecoveryGovernanceBootstrapV1 {
    pub fn validate_payload_binding(&self) -> Result<(), String> {
        self.validate_payload_binding_with_profile(false)
    }

    pub fn validate_payload_binding_with_profile(
        &self,
        validator_profile: bool,
    ) -> Result<(), String> {
        let voters = &self.amendment.validators;
        let members = &self.payload.committee.validators;
        // The signed payload hash commits every lane member and key. The
        // block verifier resolves the exact eligible subset at this height.
        let roster_matches = if validator_profile
            && self.payload.committee.scheme()? == crate::validator_profile::ACTIVE
        {
            voters.windows(2).all(|pair| pair[0] < pair[1])
                && members
                    .iter()
                    .all(|member| voters.binary_search(&member.validator_id).is_ok())
        } else {
            members.iter().map(|member| &member.validator_id).eq(voters)
        };
        if self.amendment.kind
            != format!(
                "{}{}",
                FASTPAY_RECOVERY_GOVERNANCE_KIND_PREFIX_V1,
                self.payload.payload_id()?
            )
            || self.amendment.value != FASTPAY_RECOVERY_GOVERNANCE_VERSION_V1
            || self.amendment.chain_id != self.payload.committee.chain_id
            || self.amendment.genesis_hash != self.payload.committee.genesis_hash
            || self.amendment.protocol_version != self.payload.committee.protocol_version
            // The amendment commits the complete payload hash immediately. The
            // policy's activation height governs when validators may use the
            // recovery lane; making the amendment itself wait for that height
            // would make a future activation impossible to stage on chain.
            || self.amendment.activation_height != 0
            || !roster_matches
            || self.amendment.paused
        {
            return Err("FastPay recovery governance payload binding is invalid".to_string());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FastPayOrderRecoveryV1 {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    pub owner_key_epoch: Option<u64>,
    pub schema: String,
    pub committee_epoch: u64,
    /// Domain-separated SHA3-384 digest, lowercase hex without a prefix.
    pub lock_id: String,
    pub valid_from_height: u64,
    pub expires_at_height: u64,
    pub recovery_closes_at_height: u64,
}

impl FastPayOrderRecoveryV1 {
    pub fn validate(&self, policy: &FastPayRecoveryPolicyV1) -> Result<(), String> {
        policy.validate()?;
        if self.schema != FASTPAY_ORDER_RECOVERY_SCHEMA_V1 {
            return Err("FastPay order recovery schema mismatch".to_string());
        }
        if self.committee_epoch == 0 {
            return Err("FastPay recovery committee epoch must be nonzero".to_string());
        }
        validate_lower_hex_len("fastpay.lock_id", &self.lock_id, 96)?;
        if self.valid_from_height == 0
            || self.expires_at_height < self.valid_from_height
            || self.recovery_closes_at_height <= self.expires_at_height
        {
            return Err("FastPay recovery window ordering is invalid".to_string());
        }
        let validity_blocks = self
            .expires_at_height
            .checked_sub(self.valid_from_height)
            .ok_or_else(|| "FastPay validity window underflow".to_string())?;
        let recovery_blocks = self
            .recovery_closes_at_height
            .checked_sub(self.expires_at_height)
            .ok_or_else(|| "FastPay recovery window underflow".to_string())?;
        if validity_blocks > policy.max_validity_blocks
            || recovery_blocks > policy.max_recovery_blocks
        {
            return Err("FastPay order exceeds the governed recovery policy".to_string());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FastPayOperationKindV1 {
    Transfer,
    Unwrap,
}

impl FastPayOperationKindV1 {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Transfer => "transfer",
            Self::Unwrap => "unwrap",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnedTransferOrderV3 {
    pub domain: OwnedCertificateDomain,
    pub recovery: FastPayOrderRecoveryV1,
    pub inputs: Vec<OwnedObjectRef>,
    pub outputs: Vec<OwnedOutputSpec>,
    pub fee: u64,
    pub nonce: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub memos: Vec<PaymentMemo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedOwnedTransferOrderV3 {
    pub order: OwnedTransferOrderV3,
    pub owner_pubkey_hex: String,
    pub owner_signature_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnedTransferCertificateV3 {
    pub order: OwnedTransferOrderV3,
    pub owner_pubkey_hex: String,
    pub owner_signature_hex: String,
    pub votes: Vec<OwnedTransferVote>,
}

impl OwnedTransferCertificateV3 {
    /// Orders votes by validator, the order the certificate digest uses.
    pub fn canonicalize_votes(&mut self) {
        self.votes
            .sort_by(|a, b| a.validator_id.cmp(&b.validator_id));
    }

    pub fn validate_commitment_shape(&self) -> Result<(), String> {
        self.validate_commitment_shape_for(FastPayProfileRules::COMPACT)
    }

    /// The shape under the voter bound of `rules`.
    pub fn validate_commitment_shape_for(&self, rules: FastPayProfileRules) -> Result<(), String> {
        validate_fastpay_certificate_voters(
            self.votes.iter().map(|vote| vote.validator_id.as_str()),
            rules.voter_limit(self.order.recovery.owner_key_epoch.is_some()),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnedUnwrapOrderV3 {
    pub domain: OwnedCertificateDomain,
    pub recovery: FastPayOrderRecoveryV1,
    pub inputs: Vec<OwnedObjectRef>,
    pub to_address: String,
    pub amount: u64,
    pub asset: String,
    pub fee: u64,
    pub nonce: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub memos: Vec<PaymentMemo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedOwnedUnwrapOrderV3 {
    pub order: OwnedUnwrapOrderV3,
    pub owner_pubkey_hex: String,
    pub owner_signature_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnedUnwrapCertificateV3 {
    pub order: OwnedUnwrapOrderV3,
    pub owner_pubkey_hex: String,
    pub owner_signature_hex: String,
    pub votes: Vec<OwnedUnwrapVote>,
}

impl OwnedUnwrapCertificateV3 {
    /// Orders votes by validator, the order the certificate digest uses.
    pub fn canonicalize_votes(&mut self) {
        self.votes
            .sort_by(|a, b| a.validator_id.cmp(&b.validator_id));
    }

    pub fn validate_commitment_shape(&self) -> Result<(), String> {
        self.validate_commitment_shape_for(FastPayProfileRules::COMPACT)
    }

    /// The shape under the voter bound of `rules`.
    pub fn validate_commitment_shape_for(&self, rules: FastPayProfileRules) -> Result<(), String> {
        validate_fastpay_certificate_voters(
            self.votes.iter().map(|vote| vote.validator_id.as_str()),
            rules.voter_limit(self.order.recovery.owner_key_epoch.is_some()),
        )
    }
}

/// Same stable sort by validator as `canonicalize_votes`, over references.
fn votes_eq_ignoring_order<T: PartialEq>(left: &[T], right: &[T], key: fn(&T) -> &String) -> bool {
    fn sorted<T>(votes: &[T], key: fn(&T) -> &String) -> Vec<&T> {
        let mut refs: Vec<&T> = votes.iter().collect();
        refs.sort_by(|a, b| key(a).cmp(key(b)));
        refs
    }
    left.len() == right.len() && sorted(left, key) == sorted(right, key)
}

/// Shared by admission and V2 commitments; arrival order is not a shape constraint.
fn validate_fastpay_certificate_voters<'a>(
    voters: impl ExactSizeIterator<Item = &'a str>,
    voter_limit: usize,
) -> Result<(), String> {
    if voters.len() > voter_limit {
        return Err("FastPay retained certificate exceeds the validator bound".to_string());
    }
    if voters.len() == 0 {
        return Err("FastPay certificate votes are empty".to_string());
    }
    let mut seen = BTreeSet::new();
    for voter in voters {
        if !seen.insert(voter) {
            return Err("FastPay certificate has duplicate validators".to_string());
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation", content = "certificate", rename_all = "snake_case")]
pub enum FastPayCertificateV1 {
    Transfer(OwnedTransferCertificateV3),
    Unwrap(OwnedUnwrapCertificateV3),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation", content = "signed_order", rename_all = "snake_case")]
pub enum FastPaySignedOrderV1 {
    Transfer(SignedOwnedTransferOrderV3),
    Unwrap(SignedOwnedUnwrapOrderV3),
}

impl FastPaySignedOrderV1 {
    pub fn operation(&self) -> FastPayOperationKindV1 {
        match self {
            Self::Transfer(_) => FastPayOperationKindV1::Transfer,
            Self::Unwrap(_) => FastPayOperationKindV1::Unwrap,
        }
    }

    pub fn recovery(&self) -> &FastPayOrderRecoveryV1 {
        match self {
            Self::Transfer(signed) => &signed.order.recovery,
            Self::Unwrap(signed) => &signed.order.recovery,
        }
    }

    pub fn inputs(&self) -> &[OwnedObjectRef] {
        match self {
            Self::Transfer(signed) => &signed.order.inputs,
            Self::Unwrap(signed) => &signed.order.inputs,
        }
    }

    pub fn domain(&self) -> &OwnedCertificateDomain {
        match self {
            Self::Transfer(signed) => &signed.order.domain,
            Self::Unwrap(signed) => &signed.order.domain,
        }
    }

    pub fn canonical_bytes(&self) -> Result<Vec<u8>, String> {
        let mut bytes = b"postfiat.fastpay.signed-order.v1\0".to_vec();
        match self {
            Self::Transfer(signed) => {
                bytes.push(1);
                let preimage = fastpay_transfer_lock_preimage_v1(&signed.order);
                bytes.extend_from_slice(&(preimage.len() as u64).to_be_bytes());
                bytes.extend_from_slice(&preimage);
                fastpay_commit_text(&mut bytes, &signed.order.recovery.lock_id);
                fastpay_commit_text(&mut bytes, &signed.owner_pubkey_hex);
                fastpay_commit_text(&mut bytes, &signed.owner_signature_hex);
            }
            Self::Unwrap(signed) => {
                bytes.push(2);
                let preimage = fastpay_unwrap_lock_preimage_v1(&signed.order);
                bytes.extend_from_slice(&(preimage.len() as u64).to_be_bytes());
                bytes.extend_from_slice(&preimage);
                fastpay_commit_text(&mut bytes, &signed.order.recovery.lock_id);
                fastpay_commit_text(&mut bytes, &signed.owner_pubkey_hex);
                fastpay_commit_text(&mut bytes, &signed.owner_signature_hex);
            }
        }
        Ok(bytes)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FastPayRecoveryDecisionRequestV1 {
    pub schema: String,
    pub submitted_at_height: u64,
    pub signed_order: FastPaySignedOrderV1,
    /// Validator cancel attestations (recovery v2). Omitted when empty, so a
    /// request without them has the same JSON and the same canonical bytes,
    /// and so the same transaction id, as before the field existed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cancel_attestations: Vec<FastPayCancelAttestationV1>,
}

impl FastPayRecoveryDecisionRequestV1 {
    pub fn validate_shape(&self) -> Result<(), String> {
        self.validate_shape_for(FastPayProfileRules::COMPACT)
    }

    /// The shape under the attestation bound of `rules`.
    pub fn validate_shape_for(&self, rules: FastPayProfileRules) -> Result<(), String> {
        self.shape_check(rules, cfg!(feature = "new-devnet-accounts"))
    }

    /// `profile_signatures`: an attestation may carry the exact ML-DSA-87
    /// signature width. The compact form (root-key profile only) always
    /// passes `true`, so what it accepts does not depend on the build.
    fn shape_check(
        &self,
        rules: FastPayProfileRules,
        profile_signatures: bool,
    ) -> Result<(), String> {
        if self.schema != FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1
            || self.submitted_at_height == 0
            || self.signed_order.inputs().is_empty()
            || self.cancel_attestations.len()
                > rules.voter_limit(self.signed_order.recovery().owner_key_epoch.is_some())
        {
            return Err("FastPay recovery decision request shape is invalid".to_string());
        }
        for attestation in &self.cancel_attestations {
            attestation.shape_check(profile_signatures)?;
        }
        validate_lower_hex_len(
            "fastpay_recovery_decision.lock_id",
            &self.signed_order.recovery().lock_id,
            96,
        )
    }

    pub fn canonical_bytes(&self) -> Result<Vec<u8>, String> {
        self.canonical_bytes_for(FastPayProfileRules::COMPACT)
    }

    /// The canonical bytes under the attestation bound of `rules`: a tag 7
    /// filing uses [`FastPayProfileRules::LEGACY`], so its bytes and id are
    /// main's.
    pub fn canonical_bytes_for(&self, rules: FastPayProfileRules) -> Result<Vec<u8>, String> {
        self.validate_shape_for(rules)?;
        self.encode_canonical()
    }

    /// The canonical bytes as the compact form checks them: root-key profile
    /// bounds and signature widths, independent of the build feature.
    pub(crate) fn canonical_bytes_compact(&self) -> Result<Vec<u8>, String> {
        self.shape_check(FastPayProfileRules::COMPACT, true)?;
        self.encode_canonical()
    }

    fn encode_canonical(&self) -> Result<Vec<u8>, String> {
        let mut bytes = b"postfiat.fastpay.recovery-decision-request.v1\0".to_vec();
        fastpay_commit_text(&mut bytes, &self.schema);
        bytes.extend_from_slice(&self.submitted_at_height.to_be_bytes());
        let order = self.signed_order.canonical_bytes()?;
        bytes.extend_from_slice(&(order.len() as u64).to_be_bytes());
        bytes.extend_from_slice(&order);
        // Appended only when present: requests without attestations keep
        // their historical bytes and transaction ids.
        if !self.cancel_attestations.is_empty() {
            bytes.extend_from_slice(FASTPAY_CANCEL_ATTESTATION_LIST_TAG_V1);
            bytes.extend_from_slice(&(self.cancel_attestations.len() as u64).to_be_bytes());
            for attestation in &self.cancel_attestations {
                let signed = attestation.signing_bytes()?;
                bytes.extend_from_slice(&(signed.len() as u64).to_be_bytes());
                bytes.extend_from_slice(&signed);
                fastpay_commit_text(&mut bytes, &attestation.signature_hex);
            }
        }
        Ok(bytes)
    }
}

pub const FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1: &str = "postfiat-fastpay-cancel-attestation-v1";
/// ML-DSA context of a cancel attestation. No other FastPay message uses it.
pub const FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1: &[u8] =
    b"postfiat-l1-v2/fastpay-cancel-attestation/v1";
/// First bytes of the signed encoding; no other FastPay encoding starts so.
pub const FASTPAY_CANCEL_ATTESTATION_SIGNING_TAG_V1: &[u8] =
    b"postfiat.fastpay.cancel-attestation.v1\0";
const FASTPAY_CANCEL_ATTESTATION_LIST_TAG_V1: &[u8] =
    b"postfiat.fastpay.recovery-decision-request.cancel-attestations.v1\0";

/// One validator's signed statement about one FastPay lock: it holds no
/// signed lock for any other order on `inputs` at these versions, and it has
/// durably locked those inputs to `lock_id` in its own lock table, so it will
/// never sign a conflicting order or another order's attestation on them.
///
/// The attestation is itself a lock. A validator signs a vote for an order
/// only if it can lock the order's inputs to that order's lock id, and signs
/// this attestation only if it can lock the inputs to `lock_id`. Two quorums
/// of one committee share an honest validator, so a quorum certificate for a
/// conflicting order and a quorum of these attestations cannot both exist.
///
/// After recovery v2 activates, a `Cancelled` decision needs a quorum of
/// these from the one committee that can still certify or reveal an order
/// on the inputs (see `execute_fastpay_recovery_decision_v1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FastPayCancelAttestationV1 {
    pub schema: String,
    /// Domain of the attesting committee (its registry root is the lock
    /// table namespace the validator locked under).
    pub domain: OwnedCertificateDomain,
    pub committee_epoch: u64,
    /// Lock id of the order being cancelled.
    pub lock_id: String,
    /// Exactly the cancelled order's inputs, in order.
    pub inputs: Vec<OwnedObjectRef>,
    pub validator_id: String,
    pub signature_hex: String,
}

// The registered committee selects the suite at verification. Only the
// exact ML-DSA-87 signature width extends the legacy decoder bound.
fn fastpay_signature_hex_bound(signature: &str, profile_signatures: bool) -> usize {
    let profile_width = crate::validator_profile::ACTIVE.signature_len() * 2;
    if profile_signatures && signature.len() == profile_width {
        profile_width
    } else {
        MAX_TRANSFER_SIGNATURE_HEX_LEN
    }
}

impl FastPayCancelAttestationV1 {
    pub fn validate_signing_shape(&self) -> Result<(), String> {
        if self.schema != FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1
            || self.domain.schema != OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3
            || self.committee_epoch == 0
            || self.inputs.is_empty()
            || self.inputs.len() > MAX_OWNED_INPUTS_PER_TRANSFER
            || self.validator_id.is_empty()
            || self.validator_id.len() > 256
        {
            return Err("FastPay cancel attestation shape is invalid".to_string());
        }
        validate_lower_hex_len("cancel_attestation.lock_id", &self.lock_id, 96)
    }

    pub fn validate_shape(&self) -> Result<(), String> {
        self.shape_check(cfg!(feature = "new-devnet-accounts"))
    }

    fn shape_check(&self, profile_signatures: bool) -> Result<(), String> {
        self.validate_signing_shape()?;
        if self.signature_hex.is_empty() {
            return Err("FastPay cancel attestation signature is empty".to_string());
        }
        validate_lower_hex_max(
            "cancel_attestation.signature_hex",
            &self.signature_hex,
            fastpay_signature_hex_bound(&self.signature_hex, profile_signatures),
        )
    }

    /// The canonical signed bytes: the tag, then every field but the
    /// signature in declaration order; text is length-prefixed and integers
    /// are big-endian.
    pub fn signing_bytes(&self) -> Result<Vec<u8>, String> {
        self.validate_signing_shape()?;
        let mut bytes = FASTPAY_CANCEL_ATTESTATION_SIGNING_TAG_V1.to_vec();
        fastpay_commit_text(&mut bytes, &self.schema);
        fastpay_commit_text(&mut bytes, &self.domain.schema);
        fastpay_commit_text(&mut bytes, &self.domain.chain_id);
        fastpay_commit_text(&mut bytes, &self.domain.genesis_hash);
        bytes.extend_from_slice(&self.domain.protocol_version.to_be_bytes());
        fastpay_commit_text(&mut bytes, &self.domain.registry_id);
        bytes.extend_from_slice(&self.committee_epoch.to_be_bytes());
        fastpay_commit_text(&mut bytes, &self.lock_id);
        bytes.extend_from_slice(&(self.inputs.len() as u64).to_be_bytes());
        for input in &self.inputs {
            fastpay_commit_text(&mut bytes, &input.id);
            bytes.extend_from_slice(&input.version.to_be_bytes());
        }
        fastpay_commit_text(&mut bytes, &self.validator_id);
        Ok(bytes)
    }
}

impl FastPayCertificateV1 {
    pub fn canonicalize_votes(&mut self) {
        match self {
            Self::Transfer(value) => value.canonicalize_votes(),
            Self::Unwrap(value) => value.canonicalize_votes(),
        }
    }

    /// Equal after `canonicalize_votes` on both sides, without cloning.
    pub fn eq_ignoring_vote_order(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Transfer(left), Self::Transfer(right)) => {
                let OwnedTransferCertificateV3 {
                    order,
                    owner_pubkey_hex,
                    owner_signature_hex,
                    votes,
                } = left;
                order == &right.order
                    && owner_pubkey_hex == &right.owner_pubkey_hex
                    && owner_signature_hex == &right.owner_signature_hex
                    && votes_eq_ignoring_order(votes, &right.votes, |v| &v.validator_id)
            }
            (Self::Unwrap(left), Self::Unwrap(right)) => {
                let OwnedUnwrapCertificateV3 {
                    order,
                    owner_pubkey_hex,
                    owner_signature_hex,
                    votes,
                } = left;
                order == &right.order
                    && owner_pubkey_hex == &right.owner_pubkey_hex
                    && owner_signature_hex == &right.owner_signature_hex
                    && votes_eq_ignoring_order(votes, &right.votes, |v| &v.validator_id)
            }
            _ => false,
        }
    }

    pub fn validate_commitment_shape(&self) -> Result<(), String> {
        self.validate_commitment_shape_for(FastPayProfileRules::COMPACT)
    }

    pub fn validate_commitment_shape_for(&self, rules: FastPayProfileRules) -> Result<(), String> {
        match self {
            Self::Transfer(value) => value.validate_commitment_shape_for(rules),
            Self::Unwrap(value) => value.validate_commitment_shape_for(rules),
        }
    }

    pub fn vote_count(&self) -> usize {
        match self {
            Self::Transfer(value) => value.votes.len(),
            Self::Unwrap(value) => value.votes.len(),
        }
    }

    pub fn operation(&self) -> FastPayOperationKindV1 {
        match self {
            Self::Transfer(_) => FastPayOperationKindV1::Transfer,
            Self::Unwrap(_) => FastPayOperationKindV1::Unwrap,
        }
    }

    pub fn recovery(&self) -> &FastPayOrderRecoveryV1 {
        match self {
            Self::Transfer(certificate) => &certificate.order.recovery,
            Self::Unwrap(certificate) => &certificate.order.recovery,
        }
    }

    pub fn inputs(&self) -> &[OwnedObjectRef] {
        match self {
            Self::Transfer(certificate) => &certificate.order.inputs,
            Self::Unwrap(certificate) => &certificate.order.inputs,
        }
    }

    pub fn domain(&self) -> &OwnedCertificateDomain {
        match self {
            Self::Transfer(certificate) => &certificate.order.domain,
            Self::Unwrap(certificate) => &certificate.order.domain,
        }
    }

    pub fn canonical_bytes(&self) -> Result<Vec<u8>, String> {
        self.canonical_bytes_for(FastPayProfileRules::COMPACT)
    }

    /// The canonical bytes under the voter bound of `rules`: a tag 6 filing
    /// uses [`FastPayProfileRules::LEGACY`], so its bytes and id are main's.
    pub fn canonical_bytes_for(&self, rules: FastPayProfileRules) -> Result<Vec<u8>, String> {
        self.validate_commitment_shape_for(rules)?;
        let mut bytes = b"postfiat.fastpay.certificate-envelope.v1\0".to_vec();
        let (signed_order, votes) = match self {
            Self::Transfer(certificate) => (
                FastPaySignedOrderV1::Transfer(SignedOwnedTransferOrderV3 {
                    order: certificate.order.clone(),
                    owner_pubkey_hex: certificate.owner_pubkey_hex.clone(),
                    owner_signature_hex: certificate.owner_signature_hex.clone(),
                }),
                certificate
                    .votes
                    .iter()
                    .map(|vote| (vote.validator_id.as_str(), vote.signature_hex.as_str()))
                    .collect::<Vec<_>>(),
            ),
            Self::Unwrap(certificate) => (
                FastPaySignedOrderV1::Unwrap(SignedOwnedUnwrapOrderV3 {
                    order: certificate.order.clone(),
                    owner_pubkey_hex: certificate.owner_pubkey_hex.clone(),
                    owner_signature_hex: certificate.owner_signature_hex.clone(),
                }),
                certificate
                    .votes
                    .iter()
                    .map(|vote| (vote.validator_id.as_str(), vote.signature_hex.as_str()))
                    .collect::<Vec<_>>(),
            ),
        };
        if !votes.windows(2).all(|pair| pair[0].0 < pair[1].0) {
            return Err("FastPay certificate votes are not canonical".to_string());
        }
        let signed = signed_order.canonical_bytes()?;
        bytes.extend_from_slice(&(signed.len() as u64).to_be_bytes());
        bytes.extend_from_slice(&signed);
        bytes.extend_from_slice(&(votes.len() as u64).to_be_bytes());
        for (validator_id, signature_hex) in votes {
            fastpay_commit_text(&mut bytes, validator_id);
            fastpay_commit_text(&mut bytes, signature_hex);
        }
        Ok(bytes)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FastPayApplyAckV1 {
    pub schema: String,
    pub domain: OwnedCertificateDomain,
    pub committee_epoch: u64,
    pub lock_id: String,
    pub order_digest: String,
    pub certificate_digest: String,
    pub terminal_state_digest: String,
    pub validator_id: String,
    pub signature_hex: String,
}

impl FastPayApplyAckV1 {
    pub fn validate_signing_shape(&self) -> Result<(), String> {
        if self.schema != FASTPAY_APPLY_ACK_SCHEMA_V1
            || self.domain.schema != OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3
            || self.committee_epoch == 0
            || self.validator_id.is_empty()
        {
            return Err("FastPay apply acknowledgement domain is invalid".to_string());
        }
        for (field, value) in [
            ("fastpay_ack.lock_id", self.lock_id.as_str()),
            ("fastpay_ack.order_digest", self.order_digest.as_str()),
            (
                "fastpay_ack.certificate_digest",
                self.certificate_digest.as_str(),
            ),
            (
                "fastpay_ack.terminal_state_digest",
                self.terminal_state_digest.as_str(),
            ),
        ] {
            validate_lower_hex_len(field, value, 96)?;
        }
        Ok(())
    }

    pub fn validate_shape(&self) -> Result<(), String> {
        self.validate_signing_shape()?;
        if self.signature_hex.is_empty() {
            return Err("FastPay apply acknowledgement signature is empty".to_string());
        }
        validate_lower_hex_max(
            "fastpay_ack.signature_hex",
            &self.signature_hex,
            fastpay_signature_hex_bound(&self.signature_hex, cfg!(feature = "new-devnet-accounts")),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FastPayRecoveryRevealV1 {
    pub schema: String,
    pub lock_id: String,
    pub order_digest: String,
    pub certificate_digest: String,
    pub revealed_at_height: u64,
    pub certificate: FastPayCertificateV1,
}

impl FastPayRecoveryRevealV1 {
    pub fn validate_shape(&self) -> Result<(), String> {
        if self.schema != FASTPAY_RECOVERY_REVEAL_SCHEMA_V1 || self.revealed_at_height == 0 {
            return Err("FastPay recovery reveal metadata is invalid".to_string());
        }
        for (field, value) in [
            ("fastpay_reveal.lock_id", self.lock_id.as_str()),
            ("fastpay_reveal.order_digest", self.order_digest.as_str()),
            (
                "fastpay_reveal.certificate_digest",
                self.certificate_digest.as_str(),
            ),
        ] {
            validate_lower_hex_len(field, value, 96)?;
        }
        if self.certificate.recovery().lock_id != self.lock_id {
            return Err("FastPay reveal lock ID does not match its certificate".to_string());
        }
        Ok(())
    }

    /// Historical v1 bytes, also retained by the v1 application acknowledgement.
    pub fn state_commitment_bytes(&self) -> Result<Vec<u8>, String> {
        self.state_commitment_bytes_for_version(FastPayRecoveryCommitmentVersion::V1)
    }

    pub fn state_commitment_bytes_for_version(
        &self,
        version: FastPayRecoveryCommitmentVersion,
    ) -> Result<Vec<u8>, String> {
        self.validate_shape()?;
        let mut bytes = match version {
            FastPayRecoveryCommitmentVersion::V1 => b"postfiat.fastpay.recovery-reveal.state.v1\0",
            FastPayRecoveryCommitmentVersion::V2 => b"postfiat.fastpay.recovery-reveal.state.v2\0",
        }
        .to_vec();
        fastpay_commit_text(&mut bytes, &self.schema);
        bytes.push(match self.certificate.operation() {
            FastPayOperationKindV1::Transfer => 1,
            FastPayOperationKindV1::Unwrap => 2,
        });
        fastpay_commit_text(&mut bytes, &self.lock_id);
        fastpay_commit_text(&mut bytes, &self.order_digest);
        fastpay_commit_text(&mut bytes, &self.certificate_digest);
        bytes.extend_from_slice(&self.revealed_at_height.to_be_bytes());
        if version == FastPayRecoveryCommitmentVersion::V2 {
            fastpay_commit_certificate(&mut bytes, &self.certificate)?;
        }
        Ok(bytes)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FastPayRecoveryDecisionV1 {
    Confirmed {
        order_digest: String,
        certificate_digest: String,
    },
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FastPayFenceOriginV1 {
    Consensusless,
    OrderedRecovery,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FastPayVersionFenceV1 {
    pub schema: String,
    pub operation: FastPayOperationKindV1,
    pub origin: FastPayFenceOriginV1,
    pub committee_epoch: u64,
    pub registry_root: String,
    pub lock_id: String,
    pub inputs: Vec<OwnedObjectRef>,
    pub decision: FastPayRecoveryDecisionV1,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate: Option<FastPayCertificateV1>,
    pub decided_at_height: u64,
    pub next_versions: Vec<OwnedObjectRef>,
}

impl FastPayVersionFenceV1 {
    pub fn canonicalize_votes(&mut self) {
        if let Some(certificate) = self.certificate.as_mut() {
            certificate.canonicalize_votes();
        }
    }

    /// Equality that forgives only the order of certificate votes.
    /// Equal after `canonicalize_votes` on both sides: cheap fields first,
    /// votes compared as sorted references without cloning.
    pub fn eq_ignoring_vote_order(&self, other: &Self) -> bool {
        // Exhaustive so a new field cannot be skipped silently.
        let Self {
            schema,
            operation,
            origin,
            committee_epoch,
            registry_root,
            lock_id,
            inputs,
            decision,
            certificate,
            decided_at_height,
            next_versions,
        } = self;
        lock_id == &other.lock_id
            && decided_at_height == &other.decided_at_height
            && committee_epoch == &other.committee_epoch
            && operation == &other.operation
            && origin == &other.origin
            && schema == &other.schema
            && registry_root == &other.registry_root
            && inputs == &other.inputs
            && next_versions == &other.next_versions
            && decision == &other.decision
            && match (certificate, &other.certificate) {
                (None, None) => true,
                (Some(left), Some(right)) => left.eq_ignoring_vote_order(right),
                _ => false,
            }
    }

    pub fn validate_shape(&self) -> Result<(), String> {
        if self.schema != FASTPAY_VERSION_FENCE_SCHEMA_V1
            || self.committee_epoch == 0
            || self.decided_at_height == 0
            || self.inputs.is_empty()
            || self.inputs.len() != self.next_versions.len()
        {
            return Err("FastPay version fence shape is invalid".to_string());
        }
        validate_lower_hex_len("fastpay_fence.registry_root", &self.registry_root, 96)?;
        validate_lower_hex_len("fastpay_fence.lock_id", &self.lock_id, 96)?;
        let mut seen = BTreeSet::new();
        for (input, next) in self.inputs.iter().zip(&self.next_versions) {
            if input.id != next.id
                || next.version
                    != input
                        .version
                        .checked_add(1)
                        .ok_or_else(|| "FastPay version fence input version overflow".to_string())?
                || !seen.insert((input.id.as_str(), input.version))
            {
                return Err(
                    "FastPay version fence does not advance each unique input once".to_string(),
                );
            }
        }
        match &self.decision {
            FastPayRecoveryDecisionV1::Confirmed {
                order_digest,
                certificate_digest,
            } => {
                validate_lower_hex_len("fastpay_fence.order_digest", order_digest, 96)?;
                validate_lower_hex_len("fastpay_fence.certificate_digest", certificate_digest, 96)?;
                let certificate = self.certificate.as_ref().ok_or_else(|| {
                    "confirmed FastPay fence must retain its complete certificate".to_string()
                })?;
                if certificate.operation() != self.operation
                    || certificate.recovery().lock_id != self.lock_id
                    || certificate.inputs() != self.inputs
                {
                    return Err(
                        "confirmed FastPay fence certificate does not match its lock".to_string(),
                    );
                }
            }
            FastPayRecoveryDecisionV1::Cancelled => {
                if self.certificate.is_some() {
                    return Err("cancelled FastPay fence must not retain a certificate".to_string());
                }
            }
        }
        Ok(())
    }

    /// Historical v1 bytes, also retained by the v1 application acknowledgement.
    pub fn state_commitment_bytes(&self) -> Result<Vec<u8>, String> {
        self.state_commitment_bytes_for_version(FastPayRecoveryCommitmentVersion::V1)
    }

    pub fn state_commitment_bytes_for_version(
        &self,
        version: FastPayRecoveryCommitmentVersion,
    ) -> Result<Vec<u8>, String> {
        self.validate_shape()?;
        let mut bytes = match version {
            FastPayRecoveryCommitmentVersion::V1 => b"postfiat.fastpay.version-fence.state.v1\0",
            FastPayRecoveryCommitmentVersion::V2 => b"postfiat.fastpay.version-fence.state.v2\0",
        }
        .to_vec();
        fastpay_commit_text(&mut bytes, &self.schema);
        bytes.push(match self.operation {
            FastPayOperationKindV1::Transfer => 1,
            FastPayOperationKindV1::Unwrap => 2,
        });
        bytes.push(match self.origin {
            FastPayFenceOriginV1::Consensusless => 1,
            FastPayFenceOriginV1::OrderedRecovery => 2,
        });
        bytes.extend_from_slice(&self.committee_epoch.to_be_bytes());
        fastpay_commit_text(&mut bytes, &self.registry_root);
        fastpay_commit_text(&mut bytes, &self.lock_id);
        bytes.extend_from_slice(&(self.inputs.len() as u64).to_be_bytes());
        for input in &self.inputs {
            fastpay_commit_text(&mut bytes, &input.id);
            bytes.extend_from_slice(&input.version.to_be_bytes());
        }
        match &self.decision {
            FastPayRecoveryDecisionV1::Confirmed {
                order_digest,
                certificate_digest,
            } => {
                bytes.push(1);
                fastpay_commit_text(&mut bytes, order_digest);
                fastpay_commit_text(&mut bytes, certificate_digest);
            }
            FastPayRecoveryDecisionV1::Cancelled => bytes.push(2),
        }
        bytes.extend_from_slice(&self.decided_at_height.to_be_bytes());
        bytes.extend_from_slice(&(self.next_versions.len() as u64).to_be_bytes());
        for next in &self.next_versions {
            fastpay_commit_text(&mut bytes, &next.id);
            bytes.extend_from_slice(&next.version.to_be_bytes());
        }
        if version == FastPayRecoveryCommitmentVersion::V2 {
            if let Some(certificate) = &self.certificate {
                fastpay_commit_certificate(&mut bytes, certificate)?;
            }
        }
        Ok(bytes)
    }
}

fn fastpay_commit_text(bytes: &mut Vec<u8>, value: &str) {
    bytes.extend_from_slice(&(value.len() as u64).to_be_bytes());
    bytes.extend_from_slice(value.as_bytes());
}

fn fastpay_commit_certificate(
    bytes: &mut Vec<u8>,
    certificate: &FastPayCertificateV1,
) -> Result<(), String> {
    // Historical storage preserves arrival order; certificate identity already
    // orders votes by validator. Normalize the commitment without rewriting state.
    certificate.validate_commitment_shape()?;
    let mut canonical = certificate.clone();
    canonical.canonicalize_votes();
    // The strict encoder still rejects duplicate validators after sorting.
    let encoded = canonical.canonical_bytes()?;
    let length = u64::try_from(encoded.len())
        .map_err(|_| "FastPay retained certificate length exceeds u64".to_string())?;
    bytes.extend_from_slice(&length.to_be_bytes());
    bytes.extend_from_slice(&encoded);
    Ok(())
}

fn fastpay_append_text(bytes: &mut Vec<u8>, value: &str) {
    bytes.extend_from_slice(&(value.len() as u64).to_le_bytes());
    bytes.extend_from_slice(value.as_bytes());
}

pub fn fastpay_transfer_lock_preimage_v1(order: &OwnedTransferOrderV3) -> Vec<u8> {
    let mut bytes = b"postfiat.fastpay.transfer-lock-preimage.v1\0".to_vec();
    fastpay_append_text(&mut bytes, &order.domain.schema);
    fastpay_append_text(&mut bytes, &order.domain.chain_id);
    fastpay_append_text(&mut bytes, &order.domain.genesis_hash);
    bytes.extend_from_slice(&order.domain.protocol_version.to_le_bytes());
    fastpay_append_text(&mut bytes, &order.domain.registry_id);
    bytes.extend_from_slice(&order.recovery.committee_epoch.to_le_bytes());
    bytes.extend_from_slice(&order.recovery.valid_from_height.to_le_bytes());
    bytes.extend_from_slice(&order.recovery.expires_at_height.to_le_bytes());
    bytes.extend_from_slice(&order.recovery.recovery_closes_at_height.to_le_bytes());
    bytes.extend_from_slice(&(order.inputs.len() as u64).to_le_bytes());
    for input in &order.inputs {
        fastpay_append_text(&mut bytes, &input.id);
        bytes.extend_from_slice(&input.version.to_le_bytes());
    }
    bytes.extend_from_slice(&(order.outputs.len() as u64).to_le_bytes());
    for output in &order.outputs {
        fastpay_append_text(&mut bytes, &output.owner_pubkey_hex);
        bytes.extend_from_slice(&output.value.to_le_bytes());
        fastpay_append_text(&mut bytes, &output.asset);
    }
    bytes.extend_from_slice(&order.fee.to_le_bytes());
    bytes.extend_from_slice(&order.nonce.to_le_bytes());
    bytes.extend_from_slice(&(order.memos.len() as u64).to_le_bytes());
    for memo in &order.memos {
        fastpay_append_text(&mut bytes, &memo.memo_type);
        fastpay_append_text(&mut bytes, &memo.memo_format);
        fastpay_append_text(&mut bytes, &memo.memo_data);
    }
    if let Some(epoch) = order.recovery.owner_key_epoch {
        bytes.extend_from_slice(b"postfiat.fastpay.owner-epoch.v1\0");
        bytes.extend_from_slice(&epoch.to_le_bytes());
    }
    bytes
}

pub fn fastpay_unwrap_lock_preimage_v1(order: &OwnedUnwrapOrderV3) -> Vec<u8> {
    let mut bytes = b"postfiat.fastpay.unwrap-lock-preimage.v1\0".to_vec();
    fastpay_append_text(&mut bytes, &order.domain.schema);
    fastpay_append_text(&mut bytes, &order.domain.chain_id);
    fastpay_append_text(&mut bytes, &order.domain.genesis_hash);
    bytes.extend_from_slice(&order.domain.protocol_version.to_le_bytes());
    fastpay_append_text(&mut bytes, &order.domain.registry_id);
    bytes.extend_from_slice(&order.recovery.committee_epoch.to_le_bytes());
    bytes.extend_from_slice(&order.recovery.valid_from_height.to_le_bytes());
    bytes.extend_from_slice(&order.recovery.expires_at_height.to_le_bytes());
    bytes.extend_from_slice(&order.recovery.recovery_closes_at_height.to_le_bytes());
    bytes.extend_from_slice(&(order.inputs.len() as u64).to_le_bytes());
    for input in &order.inputs {
        fastpay_append_text(&mut bytes, &input.id);
        bytes.extend_from_slice(&input.version.to_le_bytes());
    }
    fastpay_append_text(&mut bytes, &order.to_address);
    bytes.extend_from_slice(&order.amount.to_le_bytes());
    fastpay_append_text(&mut bytes, &order.asset);
    bytes.extend_from_slice(&order.fee.to_le_bytes());
    bytes.extend_from_slice(&order.nonce.to_le_bytes());
    bytes.extend_from_slice(&(order.memos.len() as u64).to_le_bytes());
    for memo in &order.memos {
        fastpay_append_text(&mut bytes, &memo.memo_type);
        fastpay_append_text(&mut bytes, &memo.memo_format);
        fastpay_append_text(&mut bytes, &memo.memo_data);
    }
    if let Some(epoch) = order.recovery.owner_key_epoch {
        bytes.extend_from_slice(b"postfiat.fastpay.owner-epoch.v1\0");
        bytes.extend_from_slice(&epoch.to_le_bytes());
    }
    bytes
}

pub fn fastpay_transfer_lock_id_v1(order: &OwnedTransferOrderV3) -> String {
    hash_hex_domain(
        FASTPAY_LOCK_ID_DOMAIN_V1,
        &fastpay_transfer_lock_preimage_v1(order),
    )
}

pub fn fastpay_unwrap_lock_id_v1(order: &OwnedUnwrapOrderV3) -> String {
    hash_hex_domain(
        FASTPAY_LOCK_ID_DOMAIN_V1,
        &fastpay_unwrap_lock_preimage_v1(order),
    )
}

pub const FASTPAY_FENCE_STATUS_SCHEMA_V2: &str = "postfiat-fastpay-fence-status-v2";
/// ML-DSA context of a signed fence status. No other FastPay message uses it.
pub const FASTPAY_FENCE_STATUS_CONTEXT_V2: &[u8] = b"postfiat-l1-v2/fastpay-fence-status/v2";
/// First bytes of the signed encoding; no other FastPay encoding starts so.
pub const FASTPAY_FENCE_STATUS_SIGNING_TAG_V2: &[u8] = b"postfiat.fastpay.fence-status.v2\0";

/// One validator's signed answer, from its certified state only, about one
/// FastPay lock. `decision` is `None` when no certified block has anchored a
/// confirmed effect or executed a cancellation for the lock by
/// `observed_height` ("not terminal at observed height"); then `operation`,
/// `fence_digest` and `anchored_at_or_before_height` are `None` too.
///
/// v2 (replacing v1, whose `anchored_height` claimed an exact block height):
/// a validator that inherited the effect from a history checkpoint, or pruned
/// the anchoring block, can show only the checkpoint height, so the signed
/// height is an upper bound and is not part of what a quorum must agree on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FastPayFenceStatusV2 {
    pub schema: String,
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub committee_epoch: u64,
    pub registry_root: String,
    pub lock_id: String,
    pub decision: Option<FastPayRecoveryDecisionV1>,
    pub operation: Option<FastPayOperationKindV1>,
    /// The fence's terminal-state digest, the same value an apply
    /// acknowledgement carries as `terminal_state_digest`.
    pub fence_digest: Option<String>,
    /// The lowest certified height at which this validator can show the
    /// effect anchored or the cancellation executed: the anchoring block's
    /// height while it holds that block, else the history checkpoint's.
    pub anchored_at_or_before_height: Option<u64>,
    /// The certified tip the validator answered at.
    pub observed_height: u64,
    pub validator_id: String,
    pub signature_hex: String,
}

impl FastPayFenceStatusV2 {
    /// Parses a status from JSON, refusing any member the type does not
    /// sign, at any depth, and any omitted optional member: a signed object
    /// carries exactly its signed fields (the Python verifier applies the
    /// same rule).
    pub fn from_json_strict(value: &serde_json::Value) -> Result<Self, String> {
        let status: Self = serde_json::from_value(value.clone())
            .map_err(|error| format!("FastPay fence status is malformed: {error}"))?;
        if serde_json::to_value(&status).map_err(|error| error.to_string())? != *value {
            return Err("FastPay fence status has unknown or missing members".to_string());
        }
        Ok(status)
    }

    pub fn validate_signing_shape(&self) -> Result<(), String> {
        if self.schema != FASTPAY_FENCE_STATUS_SCHEMA_V2
            || self.chain_id.is_empty()
            || self.committee_epoch == 0
            || self.validator_id.is_empty()
        {
            return Err("FastPay fence status domain is invalid".to_string());
        }
        validate_lower_hex_len("fence_status.genesis_hash", &self.genesis_hash, 96)?;
        validate_lower_hex_len("fence_status.registry_root", &self.registry_root, 96)?;
        validate_lower_hex_len("fence_status.lock_id", &self.lock_id, 96)?;
        match (
            &self.decision,
            &self.operation,
            &self.fence_digest,
            self.anchored_at_or_before_height,
        ) {
            (None, None, None, None) => Ok(()),
            (Some(decision), Some(_), Some(digest), Some(height))
                if height > 0 && height <= self.observed_height =>
            {
                validate_lower_hex_len("fence_status.fence_digest", digest, 96)?;
                if let FastPayRecoveryDecisionV1::Confirmed {
                    order_digest,
                    certificate_digest,
                } = decision
                {
                    validate_lower_hex_len("fence_status.order_digest", order_digest, 96)?;
                    validate_lower_hex_len(
                        "fence_status.certificate_digest",
                        certificate_digest,
                        96,
                    )?;
                }
                Ok(())
            }
            _ => Err("FastPay fence status terminal fields are inconsistent".to_string()),
        }
    }

    pub fn validate_shape(&self) -> Result<(), String> {
        self.validate_signing_shape()?;
        if self.signature_hex.is_empty() {
            return Err("FastPay fence status signature is empty".to_string());
        }
        validate_lower_hex_max(
            "fence_status.signature_hex",
            &self.signature_hex,
            fastpay_signature_hex_bound(&self.signature_hex, cfg!(feature = "new-devnet-accounts")),
        )
    }

    /// The canonical signed bytes: the tag, then every field but the
    /// signature in declaration order; text is length-prefixed, integers are
    /// big-endian, each optional field has a presence byte.
    pub fn signing_bytes(&self) -> Result<Vec<u8>, String> {
        self.validate_signing_shape()?;
        let mut bytes = FASTPAY_FENCE_STATUS_SIGNING_TAG_V2.to_vec();
        fastpay_commit_text(&mut bytes, &self.schema);
        fastpay_commit_text(&mut bytes, &self.chain_id);
        fastpay_commit_text(&mut bytes, &self.genesis_hash);
        bytes.extend_from_slice(&self.protocol_version.to_be_bytes());
        bytes.extend_from_slice(&self.committee_epoch.to_be_bytes());
        fastpay_commit_text(&mut bytes, &self.registry_root);
        fastpay_commit_text(&mut bytes, &self.lock_id);
        match &self.decision {
            None => bytes.push(0),
            Some(FastPayRecoveryDecisionV1::Confirmed {
                order_digest,
                certificate_digest,
            }) => {
                bytes.push(1);
                fastpay_commit_text(&mut bytes, order_digest);
                fastpay_commit_text(&mut bytes, certificate_digest);
            }
            Some(FastPayRecoveryDecisionV1::Cancelled) => bytes.push(2),
        }
        bytes.push(match self.operation {
            None => 0,
            Some(FastPayOperationKindV1::Transfer) => 1,
            Some(FastPayOperationKindV1::Unwrap) => 2,
        });
        match &self.fence_digest {
            None => bytes.push(0),
            Some(digest) => {
                bytes.push(1);
                fastpay_commit_text(&mut bytes, digest);
            }
        }
        match self.anchored_at_or_before_height {
            None => bytes.push(0),
            Some(height) => {
                bytes.push(1);
                bytes.extend_from_slice(&height.to_be_bytes());
            }
        }
        bytes.extend_from_slice(&self.observed_height.to_be_bytes());
        fastpay_commit_text(&mut bytes, &self.validator_id);
        Ok(bytes)
    }

    /// What a quorum must agree on: decision, operation and fence digest.
    /// The anchored and observed heights may differ between honest signers.
    pub fn terminal_answer(
        &self,
    ) -> (
        Option<FastPayRecoveryDecisionV1>,
        Option<FastPayOperationKindV1>,
        Option<String>,
    ) {
        (
            self.decision.clone(),
            self.operation,
            self.fence_digest.clone(),
        )
    }
}

/// Why a set of signed fence statuses does not prove an answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "reason")]
pub enum FastPayFenceStatusRefusalV2 {
    /// The committee fails `FastPayRecoveryCommitteeV1::validate` (registry
    /// root recomputed from the members, the protocol quorum for the member
    /// count, schema, order range, canonical member order).
    InvalidCommittee,
    /// A valid committee whose registry root is not the caller's pinned one.
    UntrustedCommittee,
    /// An answer reached the quorum, but the valid statuses contradicting it
    /// also come from at least a quorum of distinct members (for example two
    /// terminal answers each signed by a quorum). That needs more faulty
    /// members than the committee's fault bound, so nothing is proved.
    Conflicting,
    /// No answer was signed by a quorum of distinct members; `agreeing` is
    /// the largest number of distinct members behind one valid answer.
    BelowQuorum { agreeing: usize, quorum: usize },
}

/// Why one status was set aside; it counts for no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FastPayFenceStatusFaultV2 {
    Malformed,
    WrongLock,
    WrongDomain,
    WrongEpoch,
    NonMember,
    BadSignature,
    /// A second valid status of a member for an answer it already signed.
    DuplicateValidator,
}

/// A status that failed its own checks, reported beside the result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastPayFenceStatusInvalidV2 {
    /// The claimed id (empty when the status carries none).
    pub validator_id: String,
    pub reason: FastPayFenceStatusFaultV2,
}

/// A fence status answer proved by `signers`, a quorum of distinct members.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastPayFenceStatusQuorumV2 {
    pub lock_id: String,
    pub committee_epoch: u64,
    pub decision: Option<FastPayRecoveryDecisionV1>,
    pub operation: Option<FastPayOperationKindV1>,
    pub fence_digest: Option<String>,
    /// The highest `anchored_at_or_before_height` of the agreeing quorum:
    /// every signer showed the effect anchored at or below it.
    pub anchored_at_or_before_height: Option<u64>,
    /// The lowest observed height of the quorum.
    pub observed_height: u64,
    pub signers: Vec<String>,
    pub quorum: usize,
    /// Valid, signed statuses that contradict the proved answer: another
    /// terminal answer, or "not terminal" at or above the quorum-supported
    /// bound (for a "not terminal" answer: a terminal answer anchored at or
    /// below the quorum-supported observed height). Signed evidence for
    /// operators; it never changes the proved answer.
    pub contradicting: Vec<FastPayFenceStatusV2>,
    /// Statuses that failed their own checks, in input order.
    pub invalid: Vec<FastPayFenceStatusInvalidV2>,
    /// Signers whose own bound is below the quorum-supported bound (for a
    /// "not terminal" answer: whose observed height is above the
    /// quorum-supported one): listed on their own, never counted toward a
    /// refusal or used to blame others.
    pub inconsistent_bounds: Vec<FastPayFenceStatusV2>,
}

/// Accepts when a quorum of distinct `committee` members signed the same
/// decision, operation and fence digest for `lock_id` on the committee's
/// chain, genesis, protocol version and epoch.
///
/// The committee must validate and its registry root must equal
/// `pinned_registry_root`, which the caller takes from its own trusted
/// configuration, never from the answer carrying the statuses; the root
/// commits to the chain, genesis, protocol version, epoch and members.
///
/// Each status is checked on its own (shape, lock, domain, epoch and root,
/// membership, signature); one that fails is reported in `invalid` and does
/// not affect the others. Valid statuses are grouped by answer, counting
/// each member once per answer. A terminal answer reaching the quorum is
/// proved, else "not terminal" if it reaches the quorum. Valid statuses that
/// contradict the proved answer are returned in `contradicting`.
///
/// A "not terminal" status contradicts a terminal quorum only when observed
/// at or above the quorum-supported bound, the `(f + 1)`-th smallest bound of
/// its distinct signers (`f = (n - 1) / 3`): at least one honest signer claims
/// a bound at or below it, so up to `f` false bounds cannot move it below the
/// true anchoring height. A signer whose own bound is below it is listed in
/// `inconsistent_bounds`, not blamed and not counted toward a refusal.
///
/// Likewise a terminal status contradicts a "not terminal" quorum only when
/// anchored at or below the quorum-supported observed height, the `(f + 1)`-th
/// largest observed height of its distinct signers: at least one honest signer
/// observed "not terminal" at or above it, so up to `f` false high heights
/// cannot move it above the true one. A signer observed above it is listed in
/// `inconsistent_bounds` on the same terms.
///
/// Assumption: at most the committee's fault bound, `(n - 1) / 3` of `n`
/// members, is faulty. Then a faulty minority can neither prove an answer
/// (a quorum always holds more than the bound of honest members) nor veto
/// one; two contradicting quorums need more faulty members than that, so
/// the set is refused as `Conflicting`.
///
/// `verify(public_key_hex, message, signature_hex)` checks one ML-DSA-65
/// signature under `FASTPAY_FENCE_STATUS_CONTEXT_V2`.
pub fn verify_fastpay_fence_status_quorum_v2(
    statuses: &[FastPayFenceStatusV2],
    committee: &FastPayRecoveryCommitteeV1,
    pinned_registry_root: &str,
    lock_id: &str,
    verify: impl Fn(&str, &[u8], &str) -> bool,
) -> Result<FastPayFenceStatusQuorumV2, FastPayFenceStatusRefusalV2> {
    verify_fence_status_entries(
        statuses.iter().map(Ok).collect(),
        committee,
        pinned_registry_root,
        lock_id,
        verify,
    )
}

/// `verify_fastpay_fence_status_quorum_v2` over statuses as received: each
/// is parsed with `FastPayFenceStatusV2::from_json_strict`, and one that
/// does not parse is reported as `Malformed` beside the others.
pub fn verify_fastpay_fence_status_quorum_v2_json(
    statuses: &[serde_json::Value],
    committee: &FastPayRecoveryCommitteeV1,
    pinned_registry_root: &str,
    lock_id: &str,
    verify: impl Fn(&str, &[u8], &str) -> bool,
) -> Result<FastPayFenceStatusQuorumV2, FastPayFenceStatusRefusalV2> {
    let parsed = statuses
        .iter()
        .map(|value| {
            FastPayFenceStatusV2::from_json_strict(value).map_err(|_| {
                value["validator_id"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string()
            })
        })
        .collect::<Vec<_>>();
    verify_fence_status_entries(
        parsed.iter().map(Result::as_ref).collect(),
        committee,
        pinned_registry_root,
        lock_id,
        verify,
    )
}

/// One status's own checks; `Ok` carries nothing, the status is valid.
fn fence_status_fault(
    status: &FastPayFenceStatusV2,
    committee: &FastPayRecoveryCommitteeV1,
    lock_id: &str,
    verify: &impl Fn(&str, &[u8], &str) -> bool,
) -> Result<(), FastPayFenceStatusFaultV2> {
    let bytes = status
        .validate_shape()
        .and_then(|()| status.signing_bytes())
        .map_err(|_| FastPayFenceStatusFaultV2::Malformed)?;
    if status.lock_id != lock_id {
        return Err(FastPayFenceStatusFaultV2::WrongLock);
    }
    if status.chain_id != committee.chain_id
        || status.genesis_hash != committee.genesis_hash
        || status.protocol_version != committee.protocol_version
    {
        return Err(FastPayFenceStatusFaultV2::WrongDomain);
    }
    if status.committee_epoch != committee.committee_epoch
        || status.registry_root != committee.registry_root
    {
        return Err(FastPayFenceStatusFaultV2::WrongEpoch);
    }
    let member = committee
        .validators
        .iter()
        .find(|member| member.validator_id == status.validator_id)
        .ok_or(FastPayFenceStatusFaultV2::NonMember)?;
    if !verify(&member.public_key_hex, &bytes, &status.signature_hex) {
        return Err(FastPayFenceStatusFaultV2::BadSignature);
    }
    Ok(())
}

fn verify_fence_status_entries(
    entries: Vec<Result<&FastPayFenceStatusV2, &String>>,
    committee: &FastPayRecoveryCommitteeV1,
    pinned_registry_root: &str,
    lock_id: &str,
    verify: impl Fn(&str, &[u8], &str) -> bool,
) -> Result<FastPayFenceStatusQuorumV2, FastPayFenceStatusRefusalV2> {
    if committee.validate().is_err() {
        return Err(FastPayFenceStatusRefusalV2::InvalidCommittee);
    }
    if committee.registry_root != pinned_registry_root {
        return Err(FastPayFenceStatusRefusalV2::UntrustedCommittee);
    }
    let mut invalid = Vec::new();
    let mut valid: Vec<&FastPayFenceStatusV2> = Vec::new();
    // One group per answer, in first-seen order; each member counts once.
    let mut groups: Vec<Vec<&FastPayFenceStatusV2>> = Vec::new();
    for entry in entries {
        let fault = match entry {
            Err(validator_id) => Err((validator_id.clone(), FastPayFenceStatusFaultV2::Malformed)),
            Ok(status) => fence_status_fault(status, committee, lock_id, &verify)
                .map(|()| status)
                .map_err(|fault| (status.validator_id.clone(), fault)),
        };
        let status = match fault {
            Ok(status) => status,
            Err((validator_id, reason)) => {
                invalid.push(FastPayFenceStatusInvalidV2 {
                    validator_id,
                    reason,
                });
                continue;
            }
        };
        match groups
            .iter_mut()
            .find(|group| group[0].terminal_answer() == status.terminal_answer())
        {
            Some(group) if group.iter().any(|s| s.validator_id == status.validator_id) => {
                invalid.push(FastPayFenceStatusInvalidV2 {
                    validator_id: status.validator_id.clone(),
                    reason: FastPayFenceStatusFaultV2::DuplicateValidator,
                });
                continue;
            }
            Some(group) => group.push(status),
            None => groups.push(vec![status]),
        }
        valid.push(status);
    }
    let quorum = committee.quorum;
    let candidate = groups
        .iter()
        .filter(|group| group.len() >= quorum)
        .min_by_key(|group| group[0].decision.is_none());
    let Some(group) = candidate else {
        return Err(FastPayFenceStatusRefusalV2::BelowQuorum {
            agreeing: groups.iter().map(Vec::len).max().unwrap_or(0),
            quorum,
        });
    };
    let first = group[0];
    // The quorum-supported bound: the (f + 1)-th smallest of the group's
    // bounds, so at least one honest member claims one at or below it.
    let mut bounds = group
        .iter()
        .filter_map(|status| status.anchored_at_or_before_height)
        .collect::<Vec<_>>();
    bounds.sort_unstable();
    let fault_bound = committee.validators.len().saturating_sub(1) / 3;
    let supported = bounds
        .get(fault_bound.min(bounds.len().saturating_sub(1)))
        .copied();
    // For a "not terminal" answer, the quorum-supported height: the (f + 1)-th
    // largest of the group's observed heights, so at least one honest member
    // observed "not terminal" at or above it.
    let mut observed = group
        .iter()
        .map(|status| status.observed_height)
        .collect::<Vec<_>>();
    observed.sort_unstable_by(|a, b| b.cmp(a));
    let seen = observed[fault_bound.min(observed.len() - 1)];
    let contradicting = valid
        .into_iter()
        .filter(
            |status| match (supported, status.anchored_at_or_before_height) {
                (Some(_), Some(_)) => status.terminal_answer() != first.terminal_answer(),
                (Some(bound), None) => status.observed_height >= bound,
                (None, Some(bound)) => bound <= seen,
                (None, None) => false,
            },
        )
        .collect::<Vec<_>>();
    let inconsistent_bounds = group
        .iter()
        .filter(|status| match supported {
            Some(bound) => status
                .anchored_at_or_before_height
                .is_some_and(|own| own < bound),
            None => status.observed_height > seen,
        })
        .map(|status| (*status).clone())
        .collect();
    let contradictors = contradicting
        .iter()
        .map(|status| status.validator_id.as_str())
        .collect::<BTreeSet<_>>();
    if contradictors.len() >= quorum {
        return Err(FastPayFenceStatusRefusalV2::Conflicting);
    }
    let mut signers = group
        .iter()
        .map(|status| status.validator_id.clone())
        .collect::<Vec<_>>();
    signers.sort();
    Ok(FastPayFenceStatusQuorumV2 {
        lock_id: lock_id.to_string(),
        committee_epoch: committee.committee_epoch,
        decision: first.decision.clone(),
        operation: first.operation,
        fence_digest: first.fence_digest.clone(),
        anchored_at_or_before_height: group
            .iter()
            .map(|status| status.anchored_at_or_before_height)
            .max()
            .flatten(),
        observed_height: group
            .iter()
            .map(|status| status.observed_height)
            .min()
            .unwrap_or_default(),
        signers,
        quorum,
        contradicting: contradicting.into_iter().cloned().collect(),
        invalid,
        inconsistent_bounds,
    })
}

#[cfg(test)]
mod fastpay_recovery_type_tests {
    use super::*;

    fn domain() -> OwnedCertificateDomain {
        OwnedCertificateDomain {
            schema: OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3.to_string(),
            chain_id: "fastpay-recovery-types".to_string(),
            genesis_hash: "11".repeat(48),
            protocol_version: 3,
            registry_id: "22".repeat(48),
        }
    }

    fn policy() -> FastPayRecoveryPolicyV1 {
        FastPayRecoveryPolicyV1 {
            retired_schemes: Default::default(),
            schema: FASTPAY_RECOVERY_POLICY_SCHEMA_V1.to_string(),
            activation_height: 90,
            max_validity_blocks: 20,
            max_recovery_blocks: 20,
        }
    }

    fn transfer() -> OwnedTransferOrderV3 {
        let mut order = OwnedTransferOrderV3 {
            domain: domain(),
            recovery: FastPayOrderRecoveryV1 {
                owner_key_epoch: None,
                schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
                committee_epoch: 7,
                lock_id: "00".repeat(48),
                valid_from_height: 100,
                expires_at_height: 110,
                recovery_closes_at_height: 120,
            },
            inputs: vec![OwnedObjectRef {
                id: "33".repeat(32),
                version: 9,
            }],
            outputs: vec![OwnedOutputSpec {
                owner_pubkey_hex: "44".repeat(32),
                value: 9,
                asset: "PFT".to_string(),
            }],
            fee: 1,
            nonce: 8,
            memos: Vec::new(),
        };
        order.recovery.lock_id = fastpay_transfer_lock_id_v1(&order);
        order
    }

    fn retained_certificate() -> FastPayCertificateV1 {
        FastPayCertificateV1::Transfer(OwnedTransferCertificateV3 {
            order: transfer(),
            owner_pubkey_hex: "aa".repeat(32),
            owner_signature_hex: "bb".repeat(32),
            votes: vec![OwnedTransferVote {
                validator_id: "validator-0".to_string(),
                signature_hex: "cc".repeat(32),
            }],
        })
    }

    fn capabilities(validator_count: usize, quorum: usize) -> FastPayRecoveryCapabilitiesV1 {
        FastPayRecoveryCapabilitiesV1 {
            mint_version: None,
            schema: FASTPAY_RECOVERY_CAPABILITIES_SCHEMA_V1.to_string(),
            domain: domain(),
            committee_epoch: 7,
            current_height: 120,
            validator_count,
            quorum,
            policy: policy(),
        }
    }

    #[test]
    fn capabilities_require_the_exact_committee_quorum() {
        for (validator_count, quorum) in [(1, 1), (2, 2), (3, 3), (4, 3), (5, 4), (7, 5), (10, 7)] {
            assert_eq!(
                FastPayRecoveryCommitteeV1::expected_quorum(validator_count),
                Some(quorum)
            );
        }
        for validator_count in 1..=31_usize {
            let expected = FastPayRecoveryCommitteeV1::expected_quorum(validator_count)
                .expect("nonzero committee");
            capabilities(validator_count, expected)
                .validate()
                .unwrap_or_else(|error| panic!("{validator_count}/{expected}: {error}"));
            for quorum in (0..=validator_count + 1).filter(|quorum| *quorum != expected) {
                assert!(
                    capabilities(validator_count, quorum).validate().is_err(),
                    "{validator_count}/{quorum} must be rejected"
                );
            }
        }
        // The in-range wrong quorums from review.
        assert!(capabilities(4, 2).validate().is_err());
        assert!(capabilities(4, 4).validate().is_err());
        let largest = FastPayRecoveryCommitteeV1::expected_quorum(usize::MAX).expect("quorum");
        capabilities(usize::MAX, largest)
            .validate()
            .expect("largest committee at its exact quorum");
    }

    #[test]
    fn v2_retained_votes_accept_historical_order_and_reject_duplicates() {
        let mut certificate = retained_certificate();
        let FastPayCertificateV1::Transfer(value) = &mut certificate else {
            unreachable!()
        };
        value.votes.push(OwnedTransferVote {
            validator_id: "validator-1".into(),
            signature_hex: "dd".repeat(32),
        });
        let mut expected = Vec::new();
        fastpay_commit_certificate(&mut expected, &certificate).unwrap();
        let FastPayCertificateV1::Transfer(value) = &mut certificate else {
            unreachable!()
        };
        value.votes.reverse();
        let stored = certificate.clone();
        assert!(
            certificate.canonical_bytes().is_err(),
            "wire encoder stays strict"
        );
        let mut actual = Vec::new();
        fastpay_commit_certificate(&mut actual, &certificate).unwrap();
        assert_eq!(actual, expected);
        assert_eq!(certificate, stored, "historical state is unchanged");
        let FastPayCertificateV1::Transfer(value) = &mut certificate else {
            unreachable!()
        };
        value.votes.push(value.votes[0].clone());
        assert!(fastpay_commit_certificate(&mut Vec::new(), &certificate).is_err());
    }

    #[test]
    fn historical_v1_committee_root_and_state_bytes_remain_stable() {
        let mut committee = FastPayRecoveryCommitteeV1::from_public_keys(
            domain().chain_id,
            domain().genesis_hash,
            domain().protocol_version,
            7,
            100,
            120,
            (0..4)
                .map(|index| (format!("validator-{index}"), "aa".repeat(32)))
                .collect(),
        )
        .unwrap();
        committee.schema = FASTPAY_RECOVERY_COMMITTEE_SCHEMA_V1.to_string();
        // Independently reconstructed from the pre-0a1216c3 canonical encoder.
        committee.registry_root = "7994495faefce27215cfae8bbb4fb34fee43c5219da4fab2e693551f4b28fa6bcc9a197982b5f9cfdd1aa2da20399a3d".to_string();
        committee.validate().expect("historical v1 root verifies");
        let before = committee.state_commitment_bytes().unwrap();
        committee.valid_from_height += 1;
        assert_eq!(committee.computed_root().unwrap(), committee.registry_root);
        assert_ne!(
            committee.state_commitment_bytes().unwrap(),
            before,
            "v1 governance/state already committed the admission heights"
        );
        committee.schema = "postfiat-fastpay-recovery-committee-v999".into();
        assert!(
            committee.computed_root().is_err(),
            "unknown encodings fail closed"
        );
    }

    #[test]
    fn recovery_committee_root_binds_both_admission_heights() {
        let committee = FastPayRecoveryCommitteeV1::from_public_keys(
            domain().chain_id,
            domain().genesis_hash,
            domain().protocol_version,
            7,
            100,
            120,
            (0..4)
                .map(|index| (format!("validator-{index}"), "aa".repeat(32)))
                .collect(),
        )
        .expect("valid committee");
        let original_root = committee.computed_root().expect("root");
        for change in 0..2 {
            let mut changed = committee.clone();
            if change == 0 {
                changed.valid_from_height += 1;
            } else {
                changed.new_orders_through_height += 1;
            }
            assert_ne!(
                original_root,
                changed.computed_root().expect("changed root")
            );
            assert!(changed.validate().is_err());
        }
    }

    #[test]
    fn recovery_reveal_commitment_binds_retained_certificate_signatures() {
        let certificate = retained_certificate();
        let reveal = FastPayRecoveryRevealV1 {
            schema: FASTPAY_RECOVERY_REVEAL_SCHEMA_V1.to_string(),
            lock_id: certificate.recovery().lock_id.clone(),
            order_digest: "44".repeat(48),
            certificate_digest: "55".repeat(48),
            revealed_at_height: 120,
            certificate,
        };
        let original = reveal
            .state_commitment_bytes_for_version(FastPayRecoveryCommitmentVersion::V2)
            .expect("reveal commitment");
        for change in 0..2 {
            let mut changed = reveal.clone();
            let FastPayCertificateV1::Transfer(certificate) = &mut changed.certificate else {
                unreachable!("fixture is a transfer certificate")
            };
            if change == 0 {
                certificate.owner_signature_hex = "dd".repeat(32);
            } else {
                certificate.votes[0].signature_hex = "ee".repeat(32);
            }
            assert_ne!(
                original,
                changed
                    .state_commitment_bytes_for_version(FastPayRecoveryCommitmentVersion::V2)
                    .expect("changed reveal")
            );
        }
    }

    #[test]
    fn confirmed_version_fence_commitment_binds_retained_certificate() {
        let certificate = retained_certificate();
        let input = certificate.inputs()[0].clone();
        let fence = FastPayVersionFenceV1 {
            schema: FASTPAY_VERSION_FENCE_SCHEMA_V1.to_string(),
            operation: FastPayOperationKindV1::Transfer,
            origin: FastPayFenceOriginV1::OrderedRecovery,
            committee_epoch: 7,
            registry_root: "22".repeat(48),
            lock_id: certificate.recovery().lock_id.clone(),
            inputs: vec![input.clone()],
            decision: FastPayRecoveryDecisionV1::Confirmed {
                order_digest: "44".repeat(48),
                certificate_digest: "55".repeat(48),
            },
            certificate: Some(certificate),
            decided_at_height: 120,
            next_versions: vec![OwnedObjectRef {
                id: input.id,
                version: input.version + 1,
            }],
        };
        let original = fence
            .state_commitment_bytes_for_version(FastPayRecoveryCommitmentVersion::V2)
            .expect("fence commitment");
        let mut changed = fence.clone();
        let Some(FastPayCertificateV1::Transfer(certificate)) = &mut changed.certificate else {
            unreachable!("fixture is a confirmed transfer certificate")
        };
        certificate.votes[0].signature_hex = "ee".repeat(32);
        assert_ne!(
            original,
            changed
                .state_commitment_bytes_for_version(FastPayRecoveryCommitmentVersion::V2)
                .expect("changed fence")
        );
    }

    fn two_vote_fence() -> FastPayVersionFenceV1 {
        let mut certificate = retained_certificate();
        let FastPayCertificateV1::Transfer(transfer) = &mut certificate else {
            unreachable!()
        };
        transfer.votes.insert(
            0,
            OwnedTransferVote {
                validator_id: "validator-1".to_string(),
                signature_hex: "dd".repeat(32),
            },
        );
        let input = certificate.inputs()[0].clone();
        FastPayVersionFenceV1 {
            schema: FASTPAY_VERSION_FENCE_SCHEMA_V1.to_string(),
            operation: FastPayOperationKindV1::Transfer,
            origin: FastPayFenceOriginV1::OrderedRecovery,
            committee_epoch: 7,
            registry_root: "22".repeat(48),
            lock_id: certificate.recovery().lock_id.clone(),
            inputs: vec![input.clone()],
            decision: FastPayRecoveryDecisionV1::Confirmed {
                order_digest: "44".repeat(48),
                certificate_digest: "55".repeat(48),
            },
            certificate: Some(certificate),
            decided_at_height: 120,
            next_versions: vec![OwnedObjectRef {
                id: input.id,
                version: input.version + 1,
            }],
        }
    }

    fn votes_of(fence: &mut FastPayVersionFenceV1) -> &mut Vec<OwnedTransferVote> {
        match fence.certificate.as_mut() {
            Some(FastPayCertificateV1::Transfer(value)) => &mut value.votes,
            _ => unreachable!(),
        }
    }

    #[test]
    fn fence_equality_forgives_only_vote_order() {
        let fence = two_vote_fence();
        let reference = |other: &FastPayVersionFenceV1| {
            let (mut left, mut right) = (fence.clone(), other.clone());
            left.canonicalize_votes();
            right.canonicalize_votes();
            left == right
        };
        let check = |other: &FastPayVersionFenceV1, expected: bool| {
            assert_eq!(fence.eq_ignoring_vote_order(other), expected, "{other:?}");
            assert_eq!(other.eq_ignoring_vote_order(&fence), expected, "{other:?}");
            assert_eq!(reference(other), expected, "{other:?}");
        };
        check(&fence, true);
        let mut reordered = fence.clone();
        votes_of(&mut reordered).reverse();
        check(&reordered, true);
        let mut lock = fence.clone();
        lock.lock_id = "66".repeat(48);
        check(&lock, false);
        let mut signers = fence.clone();
        votes_of(&mut signers)[0].validator_id = "validator-2".to_string();
        check(&signers, false);
        let mut fewer = fence.clone();
        votes_of(&mut fewer).pop();
        check(&fewer, false);
        // Duplicate validator: same multiset size, different signer set.
        let mut duplicate = fence.clone();
        let first = votes_of(&mut duplicate)[1].clone();
        votes_of(&mut duplicate)[0] = first;
        check(&duplicate, false);
        let mut signature = fence.clone();
        votes_of(&mut signature)[1].signature_hex = "ee".repeat(32);
        check(&signature, false);
        let mut height = fence.clone();
        height.decided_at_height += 1;
        check(&height, false);
        let mut registry = fence.clone();
        registry.registry_root = "77".repeat(48);
        check(&registry, false);
        let mut origin = fence.clone();
        origin.origin = FastPayFenceOriginV1::Consensusless;
        check(&origin, false);
        let mut owner = fence.clone();
        let Some(FastPayCertificateV1::Transfer(value)) = owner.certificate.as_mut() else {
            unreachable!()
        };
        value.owner_signature_hex = "ff".repeat(32);
        check(&owner, false);
        let mut bare = fence.clone();
        bare.certificate = None;
        check(&bare, false);
    }

    #[test]
    fn recovery_committee_admission_window_property_changes_root_and_rejects_stale_root() {
        let committee = FastPayRecoveryCommitteeV1::from_public_keys(
            domain().chain_id,
            domain().genesis_hash,
            domain().protocol_version,
            7,
            100,
            120,
            (0..4)
                .map(|index| (format!("validator-{index}"), "aa".repeat(32)))
                .collect(),
        )
        .expect("committee");
        let original = committee.registry_root.clone();
        for delta in 1..=32 {
            for field in 0..2 {
                let mut changed = committee.clone();
                if field == 0 {
                    changed.valid_from_height += delta;
                    changed.new_orders_through_height = changed
                        .new_orders_through_height
                        .max(changed.valid_from_height);
                } else {
                    changed.new_orders_through_height += delta;
                }
                assert_ne!(changed.computed_root().expect("new root"), original);
                assert!(changed.validate().is_err(), "stale root must reject");
                changed.registry_root = changed.computed_root().expect("new root");
                changed.validate().expect("matching root accepts");
            }
        }
        for (from, through) in [(0, 120), (121, 120)] {
            let mut changed = committee.clone();
            changed.valid_from_height = from;
            changed.new_orders_through_height = through;
            assert!(
                changed.computed_root().is_err(),
                "invalid window must reject"
            );
        }
    }

    #[test]
    fn recovery_reveal_certificate_mutation_property_changes_committed_bytes() {
        let certificate = retained_certificate();
        let reveal = FastPayRecoveryRevealV1 {
            schema: FASTPAY_RECOVERY_REVEAL_SCHEMA_V1.to_string(),
            lock_id: certificate.recovery().lock_id.clone(),
            order_digest: "44".repeat(48),
            certificate_digest: "55".repeat(48),
            revealed_at_height: 120,
            certificate,
        };
        let original = reveal
            .state_commitment_bytes_for_version(FastPayRecoveryCommitmentVersion::V2)
            .expect("original commitment");
        for mutation in 0..=63_u8 {
            for field in 0..2 {
                let mut changed = reveal.clone();
                let FastPayCertificateV1::Transfer(certificate) = &mut changed.certificate else {
                    unreachable!("transfer fixture")
                };
                let signature = format!("{:02x}", mutation);
                if field == 0 {
                    certificate.owner_signature_hex = signature.repeat(32);
                } else {
                    certificate.votes[0].signature_hex = signature.repeat(32);
                }
                assert_ne!(
                    changed
                        .state_commitment_bytes_for_version(FastPayRecoveryCommitmentVersion::V2)
                        .expect("changed commitment"),
                    original,
                    "mutation={mutation} field={field}"
                );
            }
        }
    }

    #[test]
    fn lock_id_commits_every_recovery_and_value_field() {
        let order = transfer();
        order.recovery.validate(&policy()).expect("valid recovery");
        assert_eq!(order.recovery.lock_id, fastpay_transfer_lock_id_v1(&order));
        let baseline = order.recovery.lock_id.clone();
        for mutation in 0..4 {
            let mut changed = order.clone();
            match mutation {
                0 => changed.recovery.committee_epoch += 1,
                1 => changed.recovery.expires_at_height += 1,
                2 => changed.inputs[0].version += 1,
                _ => changed.outputs[0].value += 1,
            }
            assert_ne!(baseline, fastpay_transfer_lock_id_v1(&changed));
        }
    }

    #[test]
    fn policy_and_fence_fail_closed_on_unbounded_or_nonmonotonic_state() {
        let mut order = transfer();
        order.recovery.recovery_closes_at_height = 10_001;
        assert!(order.recovery.validate(&policy()).is_err());

        let input = OwnedObjectRef {
            id: "33".repeat(32),
            version: 9,
        };
        let mut fence = FastPayVersionFenceV1 {
            schema: FASTPAY_VERSION_FENCE_SCHEMA_V1.to_string(),
            operation: FastPayOperationKindV1::Transfer,
            origin: FastPayFenceOriginV1::Consensusless,
            committee_epoch: 7,
            registry_root: "22".repeat(48),
            lock_id: "44".repeat(48),
            inputs: vec![input.clone()],
            decision: FastPayRecoveryDecisionV1::Cancelled,
            certificate: None,
            decided_at_height: 120,
            next_versions: vec![OwnedObjectRef {
                id: input.id.clone(),
                version: 10,
            }],
        };
        fence.validate_shape().expect("valid fence");
        fence.next_versions[0].version = 11;
        assert!(fence.validate_shape().is_err());
    }

    fn fence_status_committee() -> FastPayRecoveryCommitteeV1 {
        FastPayRecoveryCommitteeV1::from_public_keys(
            "fence-status".to_string(),
            "11".repeat(48),
            1,
            3,
            2,
            100,
            (0..6)
                .map(|index| {
                    (
                        format!("validator-{index}"),
                        format!("{index:02x}").repeat(8),
                    )
                })
                .collect(),
        )
        .expect("committee")
    }

    /// Test signatures: the member's public key; `verify` compares them.
    fn fence_status(
        committee: &FastPayRecoveryCommitteeV1,
        index: usize,
        anchored_at_or_before_height: Option<u64>,
        observed_height: u64,
    ) -> FastPayFenceStatusV2 {
        let terminal = anchored_at_or_before_height.is_some();
        FastPayFenceStatusV2 {
            schema: FASTPAY_FENCE_STATUS_SCHEMA_V2.to_string(),
            chain_id: committee.chain_id.clone(),
            genesis_hash: committee.genesis_hash.clone(),
            protocol_version: committee.protocol_version,
            committee_epoch: committee.committee_epoch,
            registry_root: committee.registry_root.clone(),
            lock_id: "22".repeat(48),
            decision: terminal.then_some(FastPayRecoveryDecisionV1::Cancelled),
            operation: terminal.then_some(FastPayOperationKindV1::Unwrap),
            fence_digest: terminal.then(|| "33".repeat(48)),
            anchored_at_or_before_height,
            observed_height,
            validator_id: committee.validators[index].validator_id.clone(),
            signature_hex: committee.validators[index].public_key_hex.clone(),
        }
    }

    fn check(
        statuses: &[FastPayFenceStatusV2],
        committee: &FastPayRecoveryCommitteeV1,
    ) -> Result<FastPayFenceStatusQuorumV2, FastPayFenceStatusRefusalV2> {
        verify_fastpay_fence_status_quorum_v2(
            statuses,
            committee,
            &committee.registry_root,
            &"22".repeat(48),
            |key, _, signature| key == signature,
        )
    }

    #[test]
    fn fence_status_quorum_is_the_committees_own_quorum() {
        let committee = fence_status_committee();
        assert_eq!(committee.quorum, 5);
        let statuses = (0..6)
            .map(|index| fence_status(&committee, index, Some(7), 7 + index as u64))
            .collect::<Vec<_>>();
        assert_eq!(
            check(&statuses[..4], &committee),
            Err(FastPayFenceStatusRefusalV2::BelowQuorum {
                agreeing: 4,
                quorum: 5
            })
        );
        // Observed heights differ; the anchored answer is the same.
        let accepted = check(&statuses[..5], &committee).expect("5 of 6");
        assert_eq!(accepted.anchored_at_or_before_height, Some(7));
        assert_eq!(accepted.signers.len(), 5);
        assert_eq!(
            accepted.decision,
            Some(FastPayRecoveryDecisionV1::Cancelled)
        );
        // "Not yet" is an answer too, signed at its observed height.
        let not_yet = (0..5)
            .map(|index| fence_status(&committee, index, None, 6))
            .collect::<Vec<_>>();
        let accepted = check(&not_yet, &committee).expect("not terminal");
        assert_eq!((accepted.decision, accepted.observed_height), (None, 6));
    }

    #[test]
    fn fence_status_quorum_reports_each_faulty_status_beside_the_quorum() {
        let committee = fence_status_committee();
        let honest = (0..6)
            .map(|index| fence_status(&committee, index, Some(7), 9))
            .collect::<Vec<_>>();
        type Mutation = fn(&mut FastPayFenceStatusV2);
        let faults: [(usize, Mutation, FastPayFenceStatusFaultV2); 6] = [
            (
                0,
                |s| s.validator_id = "validator-9".into(),
                FastPayFenceStatusFaultV2::NonMember,
            ),
            (
                1,
                |s| s.committee_epoch = 4,
                FastPayFenceStatusFaultV2::WrongEpoch,
            ),
            (
                2,
                |s| s.chain_id = "other".into(),
                FastPayFenceStatusFaultV2::WrongDomain,
            ),
            (
                3,
                |s| s.signature_hex = "00".into(),
                FastPayFenceStatusFaultV2::BadSignature,
            ),
            (
                4,
                |s| s.fence_digest = None,
                FastPayFenceStatusFaultV2::Malformed,
            ),
            (
                5,
                |s| s.lock_id = "77".repeat(48),
                FastPayFenceStatusFaultV2::WrongLock,
            ),
        ];
        for (index, mutate, reason) in faults {
            let mut statuses = honest.clone();
            mutate(&mut statuses[index]);
            let accepted = check(&statuses, &committee).expect("five valid of six");
            assert_eq!(accepted.signers.len(), 5, "{reason:?}");
            assert_eq!(
                accepted.invalid,
                vec![FastPayFenceStatusInvalidV2 {
                    validator_id: statuses[index].validator_id.clone(),
                    reason
                }]
            );
        }
        let mut duplicate = honest[..5].to_vec();
        duplicate.push(honest[0].clone());
        let accepted = check(&duplicate, &committee).expect("counted once");
        assert_eq!(accepted.signers.len(), 5);
        assert_eq!(
            accepted.invalid[0].reason,
            FastPayFenceStatusFaultV2::DuplicateValidator
        );
        let mut forged = honest[..4].to_vec();
        forged.push(honest[4].clone());
        forged[4].signature_hex = "00".into();
        assert_eq!(
            check(&forged, &committee),
            Err(FastPayFenceStatusRefusalV2::BelowQuorum {
                agreeing: 4,
                quorum: 5
            })
        );
    }

    /// P1-N1: one member cannot veto five; its signed contradiction is
    /// returned, and only two contradicting quorums refuse the set.
    #[test]
    fn fence_status_minority_contradiction_is_reported_not_a_veto() {
        let committee = fence_status_committee();
        let five = (0..5)
            .map(|index| fence_status(&committee, index, Some(7), 9))
            .collect::<Vec<_>>();
        let mut late = five.clone();
        late.push(fence_status(&committee, 5, None, 7));
        let accepted = check(&late, &committee).expect("the reviewer's five plus one");
        assert_eq!(accepted.signers.len(), 5);
        assert_eq!(accepted.contradicting, vec![late[5].clone()]);
        let mut other = five.clone();
        other.push(fence_status(&committee, 5, Some(7), 9));
        other[5].fence_digest = Some("77".repeat(48));
        let accepted = check(&other, &committee).expect("another terminal minority");
        assert_eq!(accepted.contradicting, vec![other[5].clone()]);
        // A lagging "not yet" below the anchored height is no contradiction.
        let mut lagging = five.clone();
        lagging.push(fence_status(&committee, 5, None, 6));
        assert!(check(&lagging, &committee)
            .unwrap()
            .contradicting
            .is_empty());
        // Four members equivocate: two answers each reach the quorum.
        let mut two = five;
        two.extend((1..6).map(|index| {
            let mut status = fence_status(&committee, index, Some(7), 9);
            status.fence_digest = Some("77".repeat(48));
            status
        }));
        assert_eq!(
            check(&two, &committee),
            Err(FastPayFenceStatusRefusalV2::Conflicting)
        );
    }

    /// R3-N1 generalised, as in the Python test of the same name: for
    /// n = 4, 6, 7 (f = 1, 1, 2) the last f members sign false bounds (low or
    /// high), false "not terminal" or false terminal answers; honest members
    /// sign true upper bounds and older "not terminal" history. Each set is
    /// checked in three orders.
    #[test]
    fn fence_status_up_to_f_false_bounds_never_prove_a_false_terminal_or_veto_an_honest_quorum() {
        let mut seed = 20_261_112_u64;
        let mut next = |below: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % below
        };
        for count in [4_usize, 6, 7] {
            let committee = FastPayRecoveryCommitteeV1::from_public_keys(
                "fence-status".to_string(),
                "11".repeat(48),
                1,
                3,
                2,
                100,
                (0..count)
                    .map(|index| {
                        (
                            format!("validator-{index}"),
                            format!("{index:02x}").repeat(8),
                        )
                    })
                    .collect(),
            )
            .expect("committee");
            let honest = count - (count - 1) / 3;
            for _ in 0..400 {
                let terminal_world = next(2) == 0;
                let mut statuses = Vec::new();
                for index in 0..honest {
                    if terminal_world {
                        statuses.push(fence_status(
                            &committee,
                            index,
                            Some([7, 7, 12][next(3) as usize]),
                            20,
                        ));
                    }
                    if !terminal_world || next(10) < 7 {
                        statuses.push(fence_status(&committee, index, None, 5 + next(2)));
                    }
                }
                for index in honest..count {
                    for _ in 0..=next(3) {
                        let bound = [None, Some(1), Some(3), Some(6), Some(7), Some(12), Some(20)]
                            [next(7) as usize];
                        let observed = if bound.is_some() {
                            20
                        } else {
                            [6, 7, 19, 20][next(4) as usize]
                        };
                        statuses.push(fence_status(&committee, index, bound, observed));
                    }
                }
                let mut shuffled = statuses.clone();
                for i in (1..shuffled.len()).rev() {
                    shuffled.swap(i, next(i as u64 + 1) as usize);
                }
                let reversed = statuses.iter().rev().cloned().collect::<Vec<_>>();
                for order in [statuses, reversed, shuffled] {
                    let proved = check(&order, &committee).expect("an honest quorum stands");
                    assert_eq!(proved.decision.is_some(), terminal_world);
                    assert!(proved.contradicting.iter().all(|status| {
                        status.validator_id[10..].parse::<usize>().unwrap() >= honest
                    }));
                }
            }
        }
    }

    /// The other direction, as in the Python test of the same name: the lock
    /// became terminal by 10 or 12 after every honest member said "not
    /// terminal" at 5 to 9, and too few honest members to reach a quorum (even
    /// with the faulty) signed the terminal answer. The last f members sign
    /// "not terminal" at false high heights or terminal answers at any bound.
    #[test]
    fn fence_status_up_to_f_false_observed_heights_never_blame_honest_terminal_statuses() {
        let mut seed = 20_261_113_u64;
        let mut next = |below: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % below
        };
        for count in [4_usize, 6, 7] {
            let committee = FastPayRecoveryCommitteeV1::from_public_keys(
                "fence-status".to_string(),
                "11".repeat(48),
                1,
                3,
                2,
                100,
                (0..count)
                    .map(|index| {
                        (
                            format!("validator-{index}"),
                            format!("{index:02x}").repeat(8),
                        )
                    })
                    .collect(),
            )
            .expect("committee");
            let faults = (count - 1) / 3;
            let honest = count - faults;
            for _ in 0..400 {
                let mut statuses = (0..honest)
                    .map(|index| fence_status(&committee, index, None, 5 + next(5)))
                    .collect::<Vec<_>>();
                let terminal = next((committee.quorum - faults) as u64) as usize;
                let first = next(honest as u64) as usize;
                for offset in 0..terminal {
                    let bound = [10, 12][next(2) as usize];
                    statuses.push(fence_status(
                        &committee,
                        (first + offset) % honest,
                        Some(bound),
                        20,
                    ));
                }
                for index in honest..count {
                    for _ in 0..=next(3) {
                        let bound =
                            [None, None, Some(1), Some(6), Some(10), Some(20)][next(6) as usize];
                        let observed = if bound.is_some() {
                            20
                        } else {
                            [9, 10, 19, 20, 50][next(5) as usize]
                        };
                        statuses.push(fence_status(&committee, index, bound, observed));
                    }
                }
                let mut shuffled = statuses.clone();
                for i in (1..shuffled.len()).rev() {
                    shuffled.swap(i, next(i as u64 + 1) as usize);
                }
                let reversed = statuses.iter().rev().cloned().collect::<Vec<_>>();
                for order in [statuses, reversed, shuffled] {
                    let proved = check(&order, &committee).expect("the honest quorum stands");
                    assert_eq!(proved.decision, None);
                    assert!(proved.contradicting.iter().all(|status| {
                        status.validator_id[10..].parse::<usize>().unwrap() >= honest
                    }));
                }
            }
        }
    }

    /// The vectors python/tests/test_fastpay_fence_status.py also runs.
    #[test]
    fn fence_status_shared_acceptance_vectors() {
        let doc: serde_json::Value = serde_json::from_str(include_str!(
            "../test-vectors/fastpay_fence_status_acceptance_v2.json"
        ))
        .unwrap();
        let cases = doc["cases"].as_array().unwrap();
        assert!(cases.len() >= 50);
        let mut failed = Vec::new();
        for case in cases {
            let outcome =
                serde_json::from_value::<FastPayRecoveryCommitteeV1>(case["committee"].clone())
                    .map_err(|_| FastPayFenceStatusRefusalV2::InvalidCommittee)
                    .and_then(|committee| {
                        verify_fastpay_fence_status_quorum_v2_json(
                            case["statuses"].as_array().unwrap(),
                            &committee,
                            case["pinned_registry_root"].as_str().unwrap(),
                            case["lock_id"].as_str().unwrap(),
                            |key, _, signature| key == signature,
                        )
                    });
            let got = match outcome {
                Ok(accepted) => serde_json::json!({ "accepted": accepted }),
                Err(refused) => serde_json::json!({ "refused": refused }),
            };
            if got != case["expected"] {
                failed.push(format!("{}: {got}", case["name"]));
            }
        }
        assert!(failed.is_empty(), "{failed:#?}");
    }

    #[test]
    fn fence_status_quorum_agrees_across_original_block_and_checkpoint_heights() {
        // Two validators hold the anchoring block at height 7; a third was
        // restored from a history checkpoint at height 12 and can show only
        // that. All three are honest and the quorum of three agrees.
        let committee = FastPayRecoveryCommitteeV1::from_public_keys(
            "fence-status".to_string(),
            "11".repeat(48),
            1,
            3,
            2,
            100,
            (0..3)
                .map(|index| {
                    (
                        format!("validator-{index}"),
                        format!("{index:02x}").repeat(8),
                    )
                })
                .collect(),
        )
        .expect("committee");
        assert_eq!(committee.quorum, 3);
        let statuses = [(0, 7, 20), (1, 7, 21), (2, 12, 20)]
            .map(|(index, anchored, observed)| {
                fence_status(&committee, index, Some(anchored), observed)
            })
            .to_vec();
        let accepted = check(&statuses, &committee).expect("honest heights agree");
        assert_eq!(accepted.anchored_at_or_before_height, Some(12));
        assert_eq!(accepted.observed_height, 20);
        assert_eq!(accepted.signers.len(), 3);
        // "Not yet" at or above any signer's bound contradicts it; alone it
        // leaves the quorum short, beside a quorum it is reported.
        let mut late = statuses[..2].to_vec();
        late.push(fence_status(&committee, 2, None, 7));
        assert_eq!(
            check(&late, &committee).unwrap_err(),
            FastPayFenceStatusRefusalV2::BelowQuorum {
                agreeing: 2,
                quorum: 3
            }
        );
        late.push(statuses[2].clone());
        assert_eq!(
            check(&late, &committee).unwrap().contradicting,
            vec![late[2].clone()]
        );
    }

    #[test]
    fn fence_status_encoding_is_tagged_and_binds_every_field() {
        let committee = fence_status_committee();
        let status = fence_status(&committee, 0, Some(7), 9);
        let bytes = status.signing_bytes().unwrap();
        assert!(bytes.starts_with(FASTPAY_FENCE_STATUS_SIGNING_TAG_V2));
        let mut variants = vec![
            fence_status(&committee, 0, None, 9),
            fence_status(&committee, 0, Some(8), 9),
            fence_status(&committee, 0, Some(7), 10),
            fence_status(&committee, 1, Some(7), 9),
        ];
        let mut confirmed = status.clone();
        confirmed.decision = Some(FastPayRecoveryDecisionV1::Confirmed {
            order_digest: "44".repeat(48),
            certificate_digest: "55".repeat(48),
        });
        variants.push(confirmed);
        let mut transfer = status.clone();
        transfer.operation = Some(FastPayOperationKindV1::Transfer);
        variants.push(transfer);
        for variant in variants {
            assert_ne!(variant.signing_bytes().unwrap(), bytes);
        }
        let json = serde_json::to_string(&status).unwrap();
        assert_eq!(
            serde_json::from_str::<FastPayFenceStatusV2>(&json).unwrap(),
            status
        );
    }

    #[test]
    fn fence_status_encoding_matches_the_python_vector() {
        use sha2::Digest;
        // The same status as python/tests/test_fastpay_fence_status.py.
        let status = FastPayFenceStatusV2 {
            schema: FASTPAY_FENCE_STATUS_SCHEMA_V2.to_string(),
            chain_id: "fence-status".to_string(),
            genesis_hash: "11".repeat(48),
            protocol_version: 1,
            committee_epoch: 3,
            registry_root: "44".repeat(48),
            lock_id: "22".repeat(48),
            decision: Some(FastPayRecoveryDecisionV1::Confirmed {
                order_digest: "55".repeat(48),
                certificate_digest: "66".repeat(48),
            }),
            operation: Some(FastPayOperationKindV1::Unwrap),
            fence_digest: Some("33".repeat(48)),
            anchored_at_or_before_height: Some(7),
            observed_height: 9,
            validator_id: "validator-0".to_string(),
            signature_hex: "00".repeat(8),
        };
        let digest = sha2::Sha256::digest(status.signing_bytes().unwrap());
        let hex = digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        assert_eq!(
            hex,
            "78a70cda3b47c57f2ce98138145aae1fde90fa4374a057620bc1a40f3c05ea89"
        );
    }
}

/// The reviewer's health cases for PR #365, with the fixed behaviour.
#[cfg(test)]
mod fastpay_committee_health_review_365_tests {
    use super::*;

    fn keys(n: usize, seed: u8) -> Vec<(String, String)> {
        (0..n)
            .map(|i| {
                (
                    format!("validator-{i}"),
                    format!("{:02x}", seed as usize + i).repeat(8),
                )
            })
            .collect()
    }

    fn committee(
        epoch: u64,
        from: u64,
        through: u64,
        members: Vec<(String, String)>,
    ) -> FastPayRecoveryCommitteeV1 {
        FastPayRecoveryCommitteeV1::from_public_keys(
            "c".into(),
            "11".repeat(48),
            1,
            epoch,
            from,
            through,
            members,
        )
        .unwrap()
    }

    fn ids(reg: &[(String, String)]) -> Vec<String> {
        reg.iter().map(|(id, _)| id.clone()).collect()
    }

    fn health(
        c: &[FastPayRecoveryCommitteeV1],
        height: u64,
        reg: &[(String, String)],
    ) -> FastPayCommitteeHealthV1 {
        fastpay_committee_health_v1(c, height, &ids(reg), reg, Default::default()).unwrap()
    }

    #[test]
    fn review_last_block_of_window_with_no_successor_is_critical() {
        let reg = keys(6, 0x10);
        let c = vec![committee(1, 11, 10_000, reg.clone())];
        // Without the rules v1 a missed deadline is permanent: alarms start
        // 5000 and 2000 blocks ahead.
        assert_eq!(health(&c, 4_999, &reg).state, "ok");
        let warn = health(&c, 5_000, &reg);
        assert_eq!(
            (warn.state.as_str(), warn.severity.as_str()),
            ("expiring", "warn")
        );
        assert_eq!(health(&c, 8_000, &reg).severity, "critical");
        let last = health(&c, 10_000, &reg);
        assert_eq!(
            (last.state.as_str(), last.severity.as_str()),
            ("expiring", "critical")
        );
        assert!(last
            .warning
            .unwrap()
            .contains("Install the next epoch by block 10000"));
        let after = health(&c, 10_001, &reg);
        assert_eq!(
            (after.state.as_str(), after.severity.as_str()),
            ("inactive", "critical")
        );
        assert!(after
            .warning
            .unwrap()
            .contains("Without the FastPay committee rules v1"));
        // With the rules v1: 2000 and 500 blocks ahead.
        let rules = FastPayCommitteeHealthSettingsV1 {
            committee_rules_v1_active: true,
            ..Default::default()
        };
        let at = |height| fastpay_committee_health_v1(&c, height, &ids(&reg), &reg, rules).unwrap();
        assert_eq!(at(7_999).state, "ok");
        assert_eq!(at(8_000).severity, "warn");
        assert_eq!(at(9_500).severity, "critical");
        assert!(at(10_001)
            .warning
            .unwrap()
            .contains("With the FastPay committee rules v1"));
        // A successor that starts right after the window clears the alarm.
        let c = vec![
            committee(1, 11, 10_000, reg.clone()),
            committee(2, 10_001, 20_000, reg.clone()),
        ];
        let covered = health(&c, 10_000, &reg);
        assert_eq!(covered.state, "ok");
        assert_eq!(covered.orders_admitted_through_height, Some(20_000));
    }

    /// Reviewer's probe (f): epoch 2 starts 100 blocks after epoch 1 ends.
    /// The message names the gap instead of "no later epoch is installed".
    #[test]
    fn review_gap_before_next_epoch_is_named() {
        let reg = keys(6, 0x10);
        let c = vec![
            committee(1, 11, 10_000, reg.clone()),
            committee(2, 10_101, 30_000, reg.clone()),
        ];
        let h = health(&c, 9_000, &reg);
        assert_eq!(
            (h.state.as_str(), h.severity.as_str()),
            ("expiring", "warn")
        );
        let warning = h.warning.unwrap();
        assert!(
            warning.contains("resumes only at height 10101"),
            "{warning}"
        );
        assert!(warning.contains("no orders for 100 block(s)"), "{warning}");
        assert!(
            !warning.contains("no later epoch is installed"),
            "{warning}"
        );
    }

    /// Reviewer's probes (c), (d), (e) with assertions.
    #[test]
    fn review_admitted_removed_and_small_committees() {
        let reg = keys(6, 0x10);
        let ids6 = ids(&reg);
        let settings = FastPayCommitteeHealthSettingsV1::default().without_expiry();
        // (c) validator-6 admitted, in committee and registry: ok, 7 signers.
        let mut r7 = reg.clone();
        r7.push(("validator-6".into(), "aa".repeat(8)));
        let h = fastpay_committee_health_v1(
            &[committee(1, 11, 100_000, r7.clone())],
            50,
            &ids(&r7),
            &r7,
            settings,
        )
        .unwrap();
        assert_eq!(
            (h.state.as_str(), h.active.unwrap().eligible_signers),
            ("ok", 7)
        );
        // (d) validator-4 removed: no registry record, still a member: critical.
        let five: Vec<String> = ids6
            .iter()
            .filter(|i| *i != "validator-4")
            .cloned()
            .collect();
        let reg5: Vec<(String, String)> = reg
            .iter()
            .filter(|(i, _)| i != "validator-4")
            .cloned()
            .collect();
        let h = fastpay_committee_health_v1(
            &[committee(1, 11, 100_000, reg.clone())],
            50,
            &five,
            &reg5,
            settings,
        )
        .unwrap();
        assert_eq!(h.severity, "critical");
        assert_eq!(h.active.unwrap().eligible_signers, 5);
        // (e) sizes 1 to 3 critical, 4 ok.
        for n in 1..=4 {
            let r = keys(n, 0x10);
            let h = fastpay_committee_health_v1(
                &[committee(1, 1, 100_000, r.clone())],
                50,
                &ids(&r),
                &r,
                settings,
            )
            .unwrap();
            let expected = if n < 4 { "critical" } else { "ok" };
            assert_eq!(h.severity, expected, "n={n}");
        }
    }

    #[test]
    fn review_bad_intermediate_epoch_is_critical_before_it_starts() {
        let reg = keys(6, 0x10);
        let mut bad = reg.clone();
        bad[4].1 = "ee".repeat(8);
        bad[5].1 = "ef".repeat(8);
        let c = vec![
            committee(1, 11, 10_000, reg.clone()),
            committee(2, 10_001, 10_100, bad),
            committee(3, 10_101, 20_000, reg.clone()),
        ];
        let h = health(&c, 5_000, &reg);
        assert_eq!(
            (h.state.as_str(), h.severity.as_str()),
            ("stalled", "critical")
        );
        assert!(h
            .warning
            .unwrap()
            .contains("epoch 2, from height 10001, would stop FastPay"));
        assert_eq!(h.upcoming.len(), 2);
        assert_eq!(health(&c, 10_001, &reg).state, "stalled");
    }

    #[test]
    fn review_small_committees_are_critical() {
        for n in 1..=3 {
            let reg = keys(n, 0x10);
            let c = vec![committee(1, 1, 100_000, reg.clone())];
            let h = health(&c, 50, &reg);
            assert_eq!(
                (h.state.as_str(), h.severity.as_str(), h.spare_signers),
                ("no_fault_tolerance", "critical", 0),
                "n={n}"
            );
        }
    }

    #[test]
    fn review_future_stalled_epoch_is_critical() {
        let reg = keys(6, 0x10);
        let mut bad = reg.clone();
        bad[4].1 = "ee".repeat(8);
        bad[5].1 = "ef".repeat(8);
        let c = vec![
            committee(1, 11, 10_000, reg.clone()),
            committee(2, 10_001, 20_000, bad),
        ];
        let h = health(&c, 5_000, &reg);
        assert_eq!(
            (h.state.as_str(), h.severity.as_str()),
            ("stalled", "critical")
        );
    }

    #[test]
    fn health_error_report_is_critical() {
        let h = FastPayCommitteeHealthV1::error(7, "registry unreadable");
        assert_eq!(
            (h.state.as_str(), h.severity.as_str()),
            ("error", "critical")
        );
    }
}

#[cfg(test)]
mod trim_limit_tests {
    use super::*;
    #[test]
    fn quorum_for_every_committee() {
        assert_eq!(fastpay_bft_quorum(0), None);
        assert_eq!(fastpay_max_trim_candidates(usize::MAX), None);
        for n in 1..=128 {
            assert_eq!(fastpay_max_trim_candidates(n), Some(2 * n));
            assert_eq!(fastpay_bft_quorum(n), Some(2 * n / 3 + 1));
            assert_eq!(
                FastPayRecoveryCommitteeV1::expected_quorum(n),
                Some(n - (n - 1) / 3)
            );
        }
    }
}
