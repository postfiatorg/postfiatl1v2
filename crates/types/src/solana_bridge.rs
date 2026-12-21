pub const SOLANA_USDC_ROUTE: &str = "solana-mainnet-usdc-v1";
pub const SOLANA_MAINNET_GENESIS_HASH: &str =
    "45296998a6f8e2a784db5d9f95e18fc23f70441a1039446801089879b08c7ef0";
pub const SOLANA_DEPOSIT_PROOF: &str = "sp1-solana-alpenglow-finality-v1";
pub const SOLANA_HANDOFF_PROOF: &str = "sp1-solana-alpenglow-handoff-v1";
pub const SOLANA_EXCLUSION_PROOF: &str = "solana-expired-deposit-exclusion-v1";
pub const SOLANA_ACTIVATION_HEIGHT: &str = "solana_bridge_activation_height";
/// Maximum Solana epoch lag accepted for historical handoffs and deposit
/// certificates once `solana_epoch_history_bounds_v1` is active.
pub const MAX_EPOCH_LAG: u64 = 16;

pub fn solana_source_series_id(chain_id: &str, asset: &str, bucket: &str) -> String {
    hash_hex_domain(
        "postfiat.pfusdc.solana.source_series.v1",
        format!("{chain_id}\n{asset}\n{bucket}").as_bytes(),
    )
}

/// The anchor and epoch schedule are authenticated by the route amendment.
/// Agave runtime/src/bank.rs uses epoch_schedule.get_epoch(slot) to select
/// epoch stakes. Handoffs and deposits must use that same schedule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SolanaRoutePins {
    pub genesis_hash: String,
    pub route_binding: String,
    pub shred_version: u16,
    pub handoff_program_vkey: String,
    pub slots_per_epoch: u64,
    pub epoch_warmup: bool,
    pub recorder_program: String,
    pub anchor_slot: u64,
    pub anchor: SolanaLightClient,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub safety: Option<SolanaIngressSafety>,
}

/// Signed anchor witness in bitmap order. Each row contains a compressed
/// G1 key and LE64 stake. Explicit PoP rows also carry a compressed G2 proof.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SolanaIngressSafety {
    #[serde(default)]
    pub ranked_pop_hex: String,
    /// Mainnet VoteStateV4 keys, authenticated by the governed anchor.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ranked_keys_hex: String,
    pub cumulative_atoms: u64,
    pub rolling_atoms: u64,
    pub window_blocks: u64,
}

impl SolanaIngressSafety {
    pub fn validate(&self) -> Result<(), String> {
        if self.rolling_atoms == 0
            || self.rolling_atoms > self.cumulative_atoms
            || self.cumulative_atoms > 500_000_000
            || self.window_blocks == 0
        {
            return Err("invalid Solana issuance bounds".into());
        }
        let (field, rows, width) =
            match (self.ranked_pop_hex.as_str(), self.ranked_keys_hex.as_str()) {
                ("", "") => return Err("missing Solana ranked witness".into()),
                (pop, "") => ("ranked_pop_hex", pop, 304),
                ("", keys) => ("ranked_keys_hex", keys, 112),
                _ => return Err("conflicting Solana ranked witnesses".into()),
            };
        if rows.len() > 2000 * width || !rows.len().is_multiple_of(width) {
            return Err(format!("invalid Solana {field} witness size"));
        }
        validate_lower_hex_len(field, rows, rows.len())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SolanaLightClient {
    pub epoch: u64,
    pub validator_set_hash: String,
    // Canonical decimal supports the guest's full u128 in JSON and CBOR.
    pub total_stake: String,
    pub known_key_table_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<SolanaRankedHandoff>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SolanaRankedHandoff {
    pub predecessor_set_hash: String,
    pub predecessor_key_table_hash: String,
    pub listed_stake: u64,
}

impl SolanaLightClient {
    pub fn validate(&self) -> Result<(), String> {
        solana_hash("validator_set_hash", &self.validator_set_hash)?;
        solana_hash("known_key_table_hash", &self.known_key_table_hash)?;
        let stake = self
            .total_stake
            .parse::<u128>()
            .map_err(|_| "invalid Solana stake")?;
        if stake == 0 || stake.to_string() != self.total_stake {
            return Err("invalid Solana stake".into());
        }
        if let Some(handoff) = &self.handoff {
            solana_hash("predecessor_set_hash", &handoff.predecessor_set_hash)?;
            solana_hash(
                "predecessor_key_table_hash",
                &handoff.predecessor_key_table_hash,
            )?;
            if handoff.listed_stake == 0
                || u128::from(handoff.listed_stake) > stake
                || handoff.predecessor_key_table_hash != self.known_key_table_hash
            {
                return Err("invalid Solana ranked handoff".into());
            }
        }
        Ok(())
    }
}

fn solana_hash(field: &str, value: &str) -> Result<(), String> {
    validate_lower_hex_len(field, value, 64)?;
    if value.bytes().all(|b| b == b'0') {
        return Err(format!("Solana {field} must be nonzero"));
    }
    Ok(())
}

/// Binding written by the Solana vault at initialization and into each receipt.
/// Chain and route IDs are UTF-8. Genesis hashes and program ID are raw bytes.
pub fn solana_deposit_route_binding(
    pftl_chain_id: &str,
    pftl_genesis_hash: &str,
    route_id: &str,
    solana_genesis_hash: &str,
    vault_program_id: &str,
) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"postfiat.pfusdc.solana.route_binding.v1");
    hash.update(pftl_chain_id.as_bytes());
    hash.update(decode_lower_hex_exact(
        "Post Fiat genesis hash",
        pftl_genesis_hash,
        48,
    )?);
    hash.update(route_id.as_bytes());
    hash.update(decode_lower_hex_exact(
        "Solana genesis hash",
        solana_genesis_hash,
        32,
    )?);
    hash.update(decode_lower_hex_exact(
        "Solana vault program",
        vault_program_id,
        32,
    )?);
    Ok(bytes_to_lower_hex(&hash.finalize()))
}

impl SolanaRoutePins {
    pub fn slot_epoch(&self, slot: u64) -> Option<u64> {
        use solana_epoch_schedule::{EpochSchedule, MINIMUM_SLOTS_PER_EPOCH};
        if self.slots_per_epoch < MINIMUM_SLOTS_PER_EPOCH
            || self.slots_per_epoch.checked_next_power_of_two().is_none()
        {
            return None;
        }
        Some(
            EpochSchedule::custom(
                self.slots_per_epoch,
                self.slots_per_epoch,
                self.epoch_warmup,
            )
            .get_epoch(slot),
        )
    }

    pub fn validate(&self, profile: &VaultBridgeRouteProfileV1) -> Result<(), String> {
        if self.anchor.handoff.is_some()
            || !matches!(
                profile.route_id.as_str(),
                SOLANA_USDC_ROUTE | "solana-devnet-usdc-v1" | "solana-local-usdc-v1"
            )
            || profile.verifier_kind != SOLANA_DEPOSIT_PROOF
            || profile.source_chain_id != 0
            || !profile.vault_runtime_code_hash.is_empty()
            || !profile.token_runtime_code_hash.is_empty()
            || !profile.verifier_policy_hash.is_empty()
            || self.slot_epoch(self.anchor_slot) != Some(self.anchor.epoch)
        {
            return Err("invalid Solana route or epoch schedule".into());
        }
        self.anchor.validate()?;
        if let Some(safety) = &self.safety {
            safety.validate()?;
        }
        solana_hash("recorder_program", &self.recorder_program)?;
        solana_hash("genesis_hash", &self.genesis_hash)?;
        solana_hash("route_binding", &self.route_binding)?;
        solana_hash("vault program", &profile.vault_address)?;
        solana_hash("USDC mint", &profile.token_address)?;
        for key in [&profile.verifier_program_vkey, &self.handoff_program_vkey] {
            solana_hash(
                "program verifying key",
                key.strip_prefix("0x").ok_or("missing SP1 vkey prefix")?,
            )?;
        }
        if profile.verifier_program_vkey == self.handoff_program_vkey {
            return Err("Solana handoff and deposit require distinct program keys".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SolanaRouteState {
    pub profile: VaultBridgeRouteProfileV1,
    pub client: SolanaLightClient,
    /// Permanent, keyed by deposit ID. Supersession never erases this map.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub exclusions: std::collections::BTreeMap<String, SolanaDepositExclusion>,
    /// Enabled by a key-only rotation. Empty on all pre-rotation chain states.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub epoch_history: std::collections::BTreeMap<u64, SolanaLightClient>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SolanaDepositEvidence {
    pub program_id: String,
    pub slot: u64,
    pub block_id: String,
    pub receipt_address: String,
    pub recipient: String,
    pub amount_atoms: u64,
    pub nonce: String,
    pub deposit_id: String,
    pub depositor: String,
}

pub const SOLANA_DEPOSIT_JOURNAL_V1: &[u8; 8] = b"PFSOLDP1";
pub const SOLANA_DEPOSIT_JOURNAL_V2: &[u8; 8] = b"PFSOLDP2";
pub const SOLANA_DEPOSIT_JOURNAL_V3: &[u8; 8] = b"PFSOLDP3";
pub const SOLANA_DEPOSIT_JOURNAL_V3_ANCESTRY: &[u8; 8] = b"PFSOLDP4";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SolanaDepositPublicValues {
    pub root_recipient_format: bool,
    pub fast_finality: bool,
    pub certificate_slot: u64,
    pub validator_set_hash: String,
    pub total_stake: u128,
    pub shred_version: u16,
    pub route_binding: String,
    pub receipts: Vec<SolanaDepositEvidence>,
}

impl SolanaDepositPublicValues {
    /// programs/pfusdc-sol-ingress/src/lib.rs, DepositPublicValues::encode,
    /// BlockPublicValues::encode and StatePublicValues::encode in order.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        const HEADER: usize = 235;
        const LEGACY_RECEIPT: usize = 156;
        const ROOT_RECEIPT: usize = 168;
        let (header, body) = bytes
            .split_at_checked(HEADER)
            .ok_or("truncated Solana deposit")?;
        if header[56] > 1 {
            return Err("invalid Solana deposit domain or finality flag".into());
        }
        let fast_finality = header[56] == 1;
        let slot = u64::from_le_bytes(header[57..65].try_into().unwrap());
        let (root_recipient_format, ancestry) = match &header[..8] {
            b"PFSOLDP1" => (false, false),
            b"PFSOLDP2" => (false, true),
            b"PFSOLDP3" => (true, false),
            b"PFSOLDP4" => (true, true),
            _ => return Err("invalid Solana deposit domain".into()),
        };
        let (body, certificate_slot) = if ancestry {
            let (rows, tail) = body
                .split_at_checked(body.len().saturating_sub(8))
                .ok_or("truncated ancestry journal")?;
            let tip = u64::from_le_bytes(tail.try_into().map_err(|_| "missing certificate slot")?);
            if tip <= slot {
                return Err("invalid Solana descendant slot".into());
            }
            (rows, tip)
        } else {
            (body, slot)
        };
        let receipt_len = if root_recipient_format {
            ROOT_RECEIPT
        } else {
            LEGACY_RECEIPT
        };
        let changed = u32::from_le_bytes(header[227..231].try_into().unwrap());
        let count = u32::from_le_bytes(header[231..235].try_into().unwrap());
        if count == 0
            || count > changed
            || body.len() % receipt_len != 0
            || body.len() / receipt_len != count as usize
        {
            return Err("invalid Solana deposit receipt count".into());
        }
        let block_id = bytes_to_lower_hex(&header[65..97]);
        let program_id = bytes_to_lower_hex(&header[163..195]);
        let receipts = body
            .chunks_exact(receipt_len)
            .map(|row| {
                let (recipient, amount_atoms, nonce, depositor) = if root_recipient_format {
                    let recipient = format!("pf{}", bytes_to_lower_hex(&row[64..96]));
                    if !root_accounts::RootAddress::is_canonical(&recipient) {
                        return Err("invalid Solana root recipient address".to_string());
                    }
                    let amount_atoms = u64::from_le_bytes(row[96..104].try_into().unwrap());
                    (
                        recipient,
                        amount_atoms,
                        bytes_to_lower_hex(&row[104..136]),
                        bytes_to_lower_hex(&row[136..]),
                    )
                } else {
                    // Legacy v1/v2 20-byte recipient format retained for historical replay.
                    let amount_atoms = u64::from_le_bytes(row[84..92].try_into().unwrap());
                    (
                        format!("pf{}", bytes_to_lower_hex(&row[64..84])),
                        amount_atoms,
                        bytes_to_lower_hex(&row[92..124]),
                        bytes_to_lower_hex(&row[124..]),
                    )
                };
                if amount_atoms == 0 {
                    return Err("zero Solana deposit".to_string());
                }
                Ok(SolanaDepositEvidence {
                    program_id: program_id.clone(),
                    slot,
                    block_id: block_id.clone(),
                    deposit_id: bytes_to_lower_hex(&row[..32]),
                    receipt_address: bytes_to_lower_hex(&row[32..64]),
                    recipient,
                    amount_atoms,
                    nonce,
                    depositor,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            root_recipient_format,
            fast_finality,
            certificate_slot,
            validator_set_hash: bytes_to_lower_hex(&header[8..40]),
            total_stake: u128::from_le_bytes(header[40..56].try_into().unwrap()),
            shred_version: u16::from_le_bytes(header[97..99].try_into().unwrap()),
            route_binding: bytes_to_lower_hex(&header[195..227]),
            receipts,
        })
    }
}

impl SolanaDepositEvidence {
    pub fn validate(&self) -> Result<(), String> {
        solana_hash("deposit program", &self.program_id)?;
        if !root_accounts::RootAddress::is_canonical(&self.recipient) {
            validate_postfiat_address("Solana deposit recipient", &self.recipient)?;
        }
        for (field, value) in [
            ("block ID", &self.block_id),
            ("receipt address", &self.receipt_address),
            ("nonce", &self.nonce),
            ("deposit ID", &self.deposit_id),
            ("depositor", &self.depositor),
        ] {
            validate_lower_hex_len(field, value, 64)?;
        }
        if self.amount_atoms == 0 {
            return Err("empty Solana deposit".into());
        }
        Ok(())
    }

    fn finality_ref(&self) -> String {
        format!(
            "solana_slot:{}:{}:{}",
            self.slot, self.block_id, self.receipt_address
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SolanaProofOperation {
    pub submitter: String,
    pub profile_hash: String,
    pub proof_kind: String,
    pub proof: Vec<u8>,
    pub public_values: Vec<u8>,
}

impl SolanaProofOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("solana_proof.submitter", &self.submitter)?;
        validate_lower_hex_len("solana_proof.profile_hash", &self.profile_hash, 96)?;
        if !matches!(
            self.proof_kind.as_str(),
            SOLANA_DEPOSIT_PROOF | SOLANA_HANDOFF_PROOF | SOLANA_EXCLUSION_PROOF
        ) || self.proof.is_empty()
            || self.proof.len() > DEFAULT_MAX_NAV_SP1_PROOF_BYTES as usize
            || self.public_values.is_empty()
            || self.public_values.len() > DEFAULT_MAX_NAV_SP1_PUBLIC_VALUES_BYTES as usize
        {
            return Err("unsupported or out-of-bounds Solana proof".into());
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("SolanaProofOperation contains JSON primitives")
    }
}

// The governed verifying key authenticates the entire journal before this transition.
impl SolanaRouteState {
    /// A verifier rotation changes only the deposit key and revision coordinates.
    pub fn rotates_deposit_key(&self, next: &VaultBridgeRouteProfileV1) -> bool {
        if next.verifier_program_vkey == self.profile.verifier_program_vkey {
            return false;
        }
        let mut expected = self.profile.clone();
        expected.route_epoch = next.route_epoch;
        expected.activation_height = next.activation_height;
        expected
            .verifier_program_vkey
            .clone_from(&next.verifier_program_vkey);
        &expected == next
    }

    pub fn client_at(&self, epoch: u64) -> Option<&SolanaLightClient> {
        if self.client.epoch == epoch {
            Some(&self.client)
        } else {
            self.epoch_history.get(&epoch)
        }
    }

    /// Prune `epoch_history` entries strictly older than
    /// `self.client.epoch.saturating_sub(MAX_EPOCH_LAG)`, while retaining the
    /// governed route anchor so `validate_asset_state` keeps its anchor
    /// invariant whenever `epoch_history` is non-empty. Stale deposits
    /// targeting the retained anchor epoch are rejected in execution.
    pub fn prune_epoch_history(&mut self) {
        if self.epoch_history.is_empty() {
            return;
        }
        let anchor_epoch = self.profile.solana.as_ref().map(|pins| pins.anchor.epoch);
        let min_retained_epoch = self.client.epoch.saturating_sub(MAX_EPOCH_LAG);
        self.epoch_history
            .retain(|&epoch, _| epoch >= min_retained_epoch || anchor_epoch == Some(epoch));
    }

    /// Called only after the governed handoff program proof verifies. Rebuild a
    /// missing historical set forward from a previously authenticated predecessor.
    /// Historical handoffs cannot move the live client. A refinement must also
    /// agree with an already authenticated successor.
    pub fn apply_verified_handoff(&mut self, journal: &[u8]) -> Result<(), String> {
        self.apply_verified_handoff_with_bounds(journal, false)
    }

    /// Apply a verified handoff proof, optionally enforcing `MAX_EPOCH_LAG`
    /// bounds and deterministic `epoch_history` pruning once
    /// `solana_epoch_history_bounds_v1` is active.
    pub fn apply_verified_handoff_with_bounds(
        &mut self,
        journal: &[u8],
        enforce_epoch_lag_bounds: bool,
    ) -> Result<(), String> {
        let epoch = u64::from_le_bytes(
            journal
                .get(59..67)
                .ok_or("truncated Solana handoff")?
                .try_into()
                .unwrap(),
        );
        if epoch < self.client.epoch {
            if enforce_epoch_lag_bounds && epoch < self.client.epoch.saturating_sub(MAX_EPOCH_LAG) {
                return Err("historical Solana handoff epoch exceeds MAX_EPOCH_LAG".into());
            }
            let prior = self
                .epoch_history
                .get(&epoch)
                .or_else(|| {
                    epoch
                        .checked_sub(1)
                        .and_then(|e| self.epoch_history.get(&e))
                })
                .ok_or("missing authenticated historical predecessor")?;
            let next = self.successor_from(prior, journal)?;
            if self
                .client_at(epoch + 1)
                .and_then(|c| c.handoff.as_ref())
                .is_some_and(|h| {
                    h.predecessor_set_hash != next.validator_set_hash
                        || h.predecessor_key_table_hash != next.known_key_table_hash
                })
            {
                return Err("historical handoff differs from the authenticated successor".into());
            }
            self.epoch_history.insert(epoch, next);
            if enforce_epoch_lag_bounds {
                self.prune_epoch_history();
            }
        } else {
            let next = self.handoff_successor(journal)?;
            if !self.epoch_history.is_empty() && next.epoch > self.client.epoch {
                self.epoch_history
                    .insert(self.client.epoch, self.client.clone());
            }
            self.client = next;
            if enforce_epoch_lag_bounds {
                self.prune_epoch_history();
            }
        }
        Ok(())
    }

    pub fn handoff_successor(&self, journal: &[u8]) -> Result<SolanaLightClient, String> {
        self.successor_from(&self.client, journal)
    }

    fn successor_from(
        &self,
        client: &SolanaLightClient,
        journal: &[u8],
    ) -> Result<SolanaLightClient, String> {
        let pins = self.profile.solana.as_ref().ok_or("missing Solana pins")?;
        let listed_stake = match journal.len() {
            179 if &journal[..8] == b"PFSOLHP3"
                || (pins.safety.is_none() && &journal[..8] == b"PFSOLHP2") =>
            {
                Some(u64::from_le_bytes(journal[139..147].try_into().unwrap()))
            }
            171 if pins.safety.is_none()
                && &journal[..8] == b"PFSOLHP1"
                && client.handoff.is_none()
                && pins.handoff_program_vkey != SOLANA_RELEASE_HANDOFF_VKEY =>
            {
                None
            }
            _ => return Err("invalid Solana handoff journal domain or length".into()),
        };
        let slot = u64::from_le_bytes(journal[40..48].try_into().unwrap());
        let epoch = u64::from_le_bytes(journal[59..67].try_into().unwrap());
        let total = u64::from_le_bytes(journal[131..139].try_into().unwrap());
        let set_hash = bytes_to_lower_hex(&journal[67..99]);
        let key_hash = bytes_to_lower_hex(&journal[journal.len() - 32..]);
        if bytes_to_lower_hex(&journal[8..40]) != pins.recorder_program
            || u16::from_le_bytes(journal[48..50].try_into().unwrap()) != pins.shred_version
            || u64::from_le_bytes(journal[50..58].try_into().unwrap()) != pins.slots_per_epoch
            || journal[58] != u8::from(pins.epoch_warmup)
            || slot < pins.anchor_slot
            || pins.slot_epoch(slot) != Some(epoch)
        {
            return Err("Solana handoff differs from its recorder or epoch schedule".into());
        }
        if epoch == client.epoch {
            let prior = client
                .handoff
                .as_ref()
                .ok_or("no predecessor for Solana replacement")?;
            if listed_stake.is_none_or(|stake| stake <= prior.listed_stake)
                || client.total_stake != total.to_string()
                || set_hash != prior.predecessor_set_hash
                || key_hash != prior.predecessor_key_table_hash
            {
                return Err(
                    "Solana replacement must extend the same predecessor with more stake".into(),
                );
            }
        } else if client.epoch.checked_add(1) != Some(epoch)
            || set_hash != client.validator_set_hash
            || key_hash != client.known_key_table_hash
        {
            return Err("Solana handoff differs from the expected predecessor".into());
        }
        let next = SolanaLightClient {
            epoch,
            validator_set_hash: bytes_to_lower_hex(&journal[99..131]),
            total_stake: total.to_string(),
            known_key_table_hash: key_hash.clone(),
            handoff: listed_stake.map(|listed_stake| SolanaRankedHandoff {
                predecessor_set_hash: set_hash,
                predecessor_key_table_hash: key_hash,
                listed_stake,
            }),
        };
        next.validate()?;
        Ok(next)
    }
}

// programs/pfusdc-sol-ingress/program-info.json, reproduced release handoff guest.
pub const SOLANA_RELEASE_HANDOFF_VKEY: &str =
    "0x0030b8018a18de3eec41e3b5afb5a282b1796055ba680bcc95ab216bd403f584";

/// Opt-in PFSOLRC2 nonce layout: magic, exclusive Post Fiat height, 16 bytes of salt.
pub fn solana_ingress_expiry(nonce: &[u8]) -> Option<u64> {
    if nonce.len() != 32 || &nonce[..8] != b"PFEXP001" {
        return None;
    }
    Some(u64::from_le_bytes(nonce[8..16].try_into().unwrap()))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SolanaDepositExclusion {
    pub route_binding: String,
    pub deposit_id: String,
    pub expires_at_height: u64,
    pub excluded_at_height: u64,
}

impl SolanaDepositExclusion {
    /// This only commits to non-admission. Existence and ownership of the
    /// receipt must be checked against the original vault account at refund.
    pub fn from_receipt(
        program: &str,
        binding: &str,
        address: &[u8],
        receipt: &[u8],
        height: u64,
    ) -> Result<Self, String> {
        use sha2::{Digest, Sha256};
        if address.len() != 32
            || receipt.len() != 144
            || &receipt[..8] != b"PFSOLRC2"
            || bytes_to_lower_hex(&receipt[8..40]) != binding
            || receipt[72..80] == [0; 8]
        {
            return Err("invalid Solana receipt or route".into());
        }
        let expiry = solana_ingress_expiry(&receipt[80..112]).ok_or("missing deposit expiry")?;
        let id = Sha256::new()
            .chain_update(b"postfiat.pfusdc.solana.deposit_id.v1")
            .chain_update(decode_lower_hex_exact("vault", program, 32)?)
            .chain_update(address)
            .chain_update(receipt)
            .finalize();
        let leaf = Self {
            route_binding: binding.into(),
            deposit_id: bytes_to_lower_hex(&id),
            expires_at_height: expiry,
            excluded_at_height: height,
        };
        leaf.validate()?;
        Ok(leaf)
    }

    pub fn validate(&self) -> Result<(), String> {
        solana_hash("route binding", &self.route_binding)?;
        solana_hash("excluded deposit", &self.deposit_id)?;
        if self.expires_at_height == 0 || self.excluded_at_height < self.expires_at_height {
            return Err("Solana deposit has not expired".into());
        }
        Ok(())
    }

    pub fn commitment(&self) -> Result<String, String> {
        self.validate()?;
        let mut data = decode_lower_hex_exact("binding", &self.route_binding, 32)?;
        data.extend(decode_lower_hex_exact("deposit", &self.deposit_id, 32)?);
        data.extend(self.expires_at_height.to_le_bytes());
        data.extend(self.excluded_at_height.to_le_bytes());
        Ok(pfusdc_sha3_384_commitment(
            "postfiat.solana.deposit_exclusion.v1",
            &data,
        ))
    }

    /// The caller supplies an independently finalized Post Fiat header and
    /// the expected leaf reconstructed from the vault-owned receipt.
    pub fn verify_refund(
        &self,
        finalized_height: u64,
        finalized_exit_root: &str,
        proof: &BridgeExitMerkleProofV1<Self>,
    ) -> Result<(), String> {
        if self != &proof.leaf || self.excluded_at_height != finalized_height {
            return Err("wrong Solana exclusion or checkpoint".into());
        }
        verify_bridge_settlement_path_v1(finalized_exit_root, proof, &self.commitment()?)
    }
}

impl LedgerState {
    pub fn solana_exclusions_at(&self, height: u64) -> Vec<&SolanaDepositExclusion> {
        let mut leaves: Vec<_> = self
            .solana_clients()
            .flat_map(|r| r.exclusions.values())
            .filter(|leaf| leaf.excluded_at_height == height)
            .collect();
        leaves.sort_by_key(|leaf| &leaf.deposit_id);
        leaves
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SolanaRefundWitness {
    pub checkpoint: PfUsdcCheckpointProofWitnessV1,
    pub exclusion: BridgeExitMerkleProofV1<SolanaDepositExclusion>,
}
