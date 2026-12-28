//! Height-gated node policy and consensus preflight. The execution crate
//! owns all pricing and proof weights.
use super::*;
use postfiat_execution::fee_schedule_v1::{minimum_fee_v1, tx_proof_units_v1, TxFamily, TxMetrics};
use postfiat_types::{
    OrchardRelayerFeeV1, FEE_V1_BLOCK_DISCRETIONARY_PROOF_UNITS_MAX,
    FEE_V1_BLOCK_PROOF_COMPUTE_UNITS_MAX, FEE_V1_MAX_GOV_AMENDMENTS_PER_BLOCK,
    FEE_V1_MAX_GOV_BATCH_BYTES_PER_BLOCK, FEE_V1_MAX_ORCHARD_ACTIONS_PER_BLOCK,
    FEE_V1_PQ_MAX_PROOFS_PER_BLOCK,
};
use std::sync::{LazyLock, Mutex};

const ORCHARD_RELAYER_FEE_SIGNING_CONTEXT: &[u8] = b"postfiat.orchard_relayer_fee.v1";

pub(super) static ADMISSION: LazyLock<Mutex<postfiat_mempool_dag::ProofAdmission>> =
    LazyLock::new(Default::default);

pub(super) fn active(g: &Genesis, gov: &GovernanceState, height: u64) -> bool {
    postfiat_types::fee_schedule_v1_activation_height(g, gov).is_some_and(|h| height >= h)
}

pub(super) fn active_versions(g: &Genesis, gov: &GovernanceState, height: u64) -> (bool, bool) {
    let v1 = active(g, gov, height);
    let v2 = v1
        && gov
            .fee_schedule_v2_activation_height()
            .is_some_and(|h| height >= h);
    (v1, v2)
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Budget {
    total: u64,
    discretionary: u64,
    pq: u64,
    orchard: u64,
    amendments: u64,
    governance_bytes: u64,
    signatures: u64,
}

impl Budget {
    /// Preview only. The caller publishes the next counters after authorization.
    pub(super) fn next(mut self, m: &TxMetrics) -> Result<Self, &'static str> {
        use TxFamily::*;
        fn add(
            counter: &mut u64,
            value: u64,
            limit: u64,
            code: &'static str,
        ) -> Result<(), &'static str> {
            *counter = counter
                .checked_add(value)
                .filter(|v| *v <= limit)
                .ok_or(code)?;
            Ok(())
        }
        let units = tx_proof_units_v1(m).ok_or("rejectedProofBudget")?;
        add(
            &mut self.total,
            units,
            FEE_V1_BLOCK_PROOF_COMPUTE_UNITS_MAX,
            "rejectedProofBudget",
        )?;
        if m.family != Sp1Groth16Asset {
            add(
                &mut self.discretionary,
                units,
                FEE_V1_BLOCK_DISCRETIONARY_PROOF_UNITS_MAX,
                "rejectedDiscretionaryBudget",
            )?;
        }
        match m.family {
            PqBiniusShielded => {
                if m.proof_count != 1 {
                    return Err("invalid_pq_proof_count");
                }
                add(
                    &mut self.pq,
                    1,
                    FEE_V1_PQ_MAX_PROOFS_PER_BLOCK,
                    "rejectedFamilyQuota",
                )?;
            }
            OrchardNative => {
                if !(1..=DEFAULT_MAX_ORCHARD_ACTIONS as u64).contains(&m.orchard_action_count) {
                    return Err("invalid_orchard_action_count");
                }
                add(
                    &mut self.orchard,
                    m.orchard_action_count,
                    FEE_V1_MAX_ORCHARD_ACTIONS_PER_BLOCK,
                    "rejectedFamilyQuota",
                )?;
            }
            GovernanceQuorumBatch => {
                add(
                    &mut self.amendments,
                    m.amendment_count,
                    FEE_V1_MAX_GOV_AMENDMENTS_PER_BLOCK,
                    "rejectedGovBudget",
                )?;
                add(
                    &mut self.governance_bytes,
                    m.payload_bytes,
                    FEE_V1_MAX_GOV_BATCH_BYTES_PER_BLOCK,
                    "rejectedGovBudget",
                )?;
            }
            _ => (),
        }
        Ok(self)
    }

    pub(super) fn charge_signatures(&mut self, units: u64) -> Result<(), &'static str> {
        self.signatures = self
            .signatures
            .checked_add(units)
            .filter(|n| *n <= u64::from(postfiat_types::root_accounts::DEFAULT_VERIFICATION_UNITS))
            .ok_or("account_verification_budget_exceeded")?;
        Ok(())
    }
}

pub(super) fn sp1(tx: &SignedAssetTransaction) -> bool {
    postfiat_execution::asset_fee_family_v1(&tx.unsigned.operation)
        == Some(TxFamily::Sp1Groth16Asset)
}

pub(super) fn governance_gate(batch: &GovernanceActionBatch) -> Result<(), &'static str> {
    let relayed = batch
        .root_approval
        .as_ref()
        .and_then(|a| a.relay_fee.as_ref())
        .is_some();
    let family = if relayed {
        TxFamily::GovernanceRelayedBatch
    } else {
        TxFamily::GovernanceQuorumBatch
    };
    let mut m = TxMetrics::new(
        family,
        serde_json::to_vec(batch)
            .map_err(|_| "invalid_governance")?
            .len() as u64,
    );
    m.amendment_count = batch.amendments.len() as u64;
    if m.payload_bytes > postfiat_mempool_dag::MAX_BATCH_PAYLOAD_BYTES as u64 {
        return Err("rejectedGovBudget");
    }
    // An isolated trust decision has a bounded transcript and key proofs.
    // The combined wire limit above and signature meter below still apply.
    if let Some(cert) = crate::cobalt_authority::isolated_certificate(batch) {
        let bytes = serde_json::to_vec(cert)
            .map_err(|_| "invalid_governance")?
            .len() as u64;
        if bytes > 768 * 1024 {
            return Err("rejectedGovBudget");
        }
        let body = m
            .payload_bytes
            .checked_sub(bytes)
            .ok_or("rejectedGovBudget")?;
        // Two SLH proofs plus one vote proof on admission, encoded as hex.
        let proof_allowance = if batch.validator_change.is_some() {
            128 * 1024
        } else {
            0
        };
        m.payload_bytes = body.saturating_sub(proof_allowance);
    }
    let mut next = Budget::default().next(&m)?;
    next.charge_signatures(governance_signature_work(batch))
}

pub(super) fn governance_signature_work(batch: &GovernanceActionBatch) -> u64 {
    let votes = batch
        .amendments
        .iter()
        .map(|a| (a.votes.len() + a.signed_authorizations.len()) as u64)
        .sum::<u64>();
    account_block_budget::governance_work(batch).saturating_add(votes)
}

fn relayer_slot(action: &mut ShieldedAction) -> Option<&mut Option<OrchardRelayerFeeV1>> {
    match action {
        ShieldedAction::ShieldedSwapV1(p) => Some(&mut p.relayer),
        ShieldedAction::AssetOrchardPrivateEgressV1(p) => Some(&mut p.relayer),
        ShieldedAction::AssetOrchardPrivatePrimaryIssueV1(p)
        | ShieldedAction::AssetOrchardPrivatePrimaryRedeemV1(p) => Some(&mut p.relayer),
        _ => None,
    }
}

/// Raw ASCII domain, u64 big-endian length-prefixed UTF-8 chain and payer,
/// u64 big-endian sequence and atoms, then the raw transaction hash of the
/// compact tagged JSON action with the signature field set to the empty string.
pub fn orchard_relayer_signing_bytes(chain: &str, action: &ShieldedAction) -> io::Result<Vec<u8>> {
    let mut unsigned = action.clone();
    let fee = relayer_slot(&mut unsigned)
        .and_then(Option::as_mut)
        .ok_or_else(|| invalid_data("missing relayer"))?;
    fee.signature_hex.clear();
    let mut bytes = b"postfiat/fee-schedule-v1/relayer-fee".to_vec();
    for s in [chain, &fee.fee_payer] {
        bytes.extend_from_slice(&(s.len() as u64).to_be_bytes());
        bytes.extend_from_slice(s.as_bytes());
    }
    bytes.extend_from_slice(&fee.sequence.to_be_bytes());
    bytes.extend_from_slice(&fee.relayer_fee_pft.to_be_bytes());
    bytes.extend(hash_bytes(
        "postfiat.tx_id.v1",
        &serde_json::to_vec(&unsigned).map_err(invalid_data)?,
    ));
    Ok(bytes)
}

pub(super) fn asset_metrics(
    action: &ShieldedAction,
) -> Option<(TxMetrics, Option<&OrchardRelayerFeeV1>)> {
    asset_metrics_for_schedule(action, false)
}

pub(super) fn asset_metrics_for_schedule(
    action: &ShieldedAction,
    v2: bool,
) -> Option<(TxMetrics, Option<&OrchardRelayerFeeV1>)> {
    use ShieldedAction::*;
    let (family, count, fee) = match action {
        ShieldedSwapV1(p) => {
            // Use the same circuit discriminator as the verifier. Malformed
            // actions still go through the ordinary precondition checks.
            #[derive(serde::Deserialize)]
            struct Header {
                circuit_id: String,
            }
            let split = v2
                && serde_json::from_str::<Header>(&p.swap_json).is_ok_and(|h| {
                    h.circuit_id == postfiat_privacy_orchard::asset_orchard_circuit::SPLIT_ID
                });
            (
                TxFamily::AssetOrchardSwap,
                if split { 2 } else { 1 },
                &p.relayer,
            )
        }
        AssetOrchardPrivateEgressV1(p) => (
            TxFamily::AssetOrchardPrivateEgress,
            1 + u64::from(p.association.is_some()),
            &p.relayer,
        ),
        AssetOrchardPrivatePrimaryIssueV1(p) | AssetOrchardPrivatePrimaryRedeemV1(p) => {
            (TxFamily::AssetOrchardPrivatePrimary, 2, &p.relayer)
        }
        _ => return None,
    };
    let mut metrics = TxMetrics::new(family, serde_json::to_vec(action).ok()?.len() as u64);
    metrics.proof_count = count;
    Some((metrics, fee.as_ref()))
}

/// Attach a real signature only after converging on the size of the fully
/// serialized envelope. Call before computing the chain-bound batch ID.
pub fn sign_orchard_relayer_fee(
    chain: &str,
    action: &mut ShieldedAction,
    sequence: u64,
    public_key: &[u8],
    private_key: &[u8],
    declared: Option<u64>,
) -> io::Result<u64> {
    sign_orchard_relayer_fee_for_profile(
        chain,
        None,
        action,
        sequence,
        public_key,
        private_key,
        declared,
    )
}

/// Use the same account derivation as the transfer that funds the relayer.
pub fn sign_orchard_relayer_fee_for_profile(
    chain: &str,
    hash: Option<postfiat_types::root_accounts::ChainHash>,
    action: &mut ShieldedAction,
    sequence: u64,
    public_key: &[u8],
    private_key: &[u8],
    declared: Option<u64>,
) -> io::Result<u64> {
    sign_orchard_relayer_fee_for_schedule(
        chain,
        hash,
        action,
        sequence,
        public_key,
        private_key,
        declared,
        false,
    )
}

/// Use the fee version of the candidate block when signing a split swap.
pub fn sign_orchard_relayer_fee_for_schedule(
    chain: &str,
    hash: Option<postfiat_types::root_accounts::ChainHash>,
    action: &mut ShieldedAction,
    sequence: u64,
    public_key: &[u8],
    private_key: &[u8],
    declared: Option<u64>,
    v2: bool,
) -> io::Result<u64> {
    let mut candidate = action.clone();
    *relayer_slot(&mut candidate).ok_or_else(|| invalid_data("not AssetOrchard"))? =
        Some(OrchardRelayerFeeV1 {
            fee_payer: postfiat_types::fee_payer_address_v1(hash, public_key),
            sequence,
            relayer_fee_pft: declared.unwrap_or(0),
            algorithm_id: ML_DSA_65_ALGORITHM.into(),
            public_key_hex: bytes_to_hex(public_key),
            signature_hex: "00".repeat(ML_DSA_65_SIGNATURE_BYTES),
        });
    loop {
        let (m, _) = asset_metrics_for_schedule(&candidate, v2)
            .ok_or_else(|| invalid_data("invalid action"))?;
        let floor = minimum_fee_v1(&m).ok_or_else(|| invalid_data("fee_overflow"))?;
        let fee = relayer_slot(&mut candidate).unwrap().as_mut().unwrap();
        if fee.relayer_fee_pft >= floor {
            break;
        }
        if declared.is_some() {
            return Err(invalid_data("rejectedFeeTooLow"));
        }
        fee.relayer_fee_pft = floor;
    }
    let bytes = orchard_relayer_signing_bytes(chain, &candidate)?;
    let sig = ml_dsa_65_sign_with_context(private_key, &bytes, ORCHARD_RELAYER_FEE_SIGNING_CONTEXT)
        .map_err(invalid_data)?;
    if !ml_dsa_65_verify_with_context(
        public_key,
        &bytes,
        &sig,
        ORCHARD_RELAYER_FEE_SIGNING_CONTEXT,
    ) {
        return Err(invalid_data("relayer key mismatch"));
    }
    let fee = relayer_slot(&mut candidate).unwrap().as_mut().unwrap();
    fee.signature_hex = bytes_to_hex(&sig);
    let amount = fee.relayer_fee_pft;
    *action = candidate;
    Ok(amount)
}

/// Attach an exact-floor sponsor signature to a finalized FastLane certificate.
/// The caller supplies the sponsor's next account sequence on this chain.
pub fn sign_fastlane_submission_fee(
    genesis: &Genesis,
    transaction: &mut postfiat_types::FastLanePrimaryTransactionV1,
    sequence: u64,
    public_key: &[u8],
    private_key: &[u8],
) -> io::Result<u64> {
    use postfiat_types::{FastLaneSubmissionFeeV1, FASTLANE_SUBMISSION_FEE_CONTEXT_V1};
    let mut candidate = transaction.clone();
    *candidate
        .operation
        .submission_fee_slot()
        .ok_or_else(|| invalid_data("not a FastLane certificate"))? =
        Some(FastLaneSubmissionFeeV1 {
            fee_payer: postfiat_types::fee_payer_address_v1(genesis.root_account_hash, public_key),
            sequence,
            fee_pft: 0,
            public_key_hex: bytes_to_hex(public_key),
            signature_hex: "00".repeat(ML_DSA_65_SIGNATURE_BYTES),
        });
    let amount = loop {
        let floor = postfiat_execution::fastlane_primary::certificate_floor_v1(&candidate)
            .ok_or_else(|| invalid_data("fee_overflow"))?;
        let fee = candidate
            .operation
            .submission_fee_slot()
            .unwrap()
            .as_mut()
            .unwrap();
        if fee.fee_pft == floor {
            break floor;
        }
        fee.fee_pft = floor;
    };
    let bytes = candidate
        .submission_fee_signing_bytes()
        .map_err(|_| invalid_data("invalid certificate"))?;
    let sig = ml_dsa_65_sign_with_context(private_key, &bytes, FASTLANE_SUBMISSION_FEE_CONTEXT_V1)
        .map_err(invalid_data)?;
    if !ml_dsa_65_verify_with_context(public_key, &bytes, &sig, FASTLANE_SUBMISSION_FEE_CONTEXT_V1)
    {
        return Err(invalid_data("sponsor key mismatch"));
    }
    candidate
        .operation
        .submission_fee_slot()
        .unwrap()
        .as_mut()
        .unwrap()
        .signature_hex = bytes_to_hex(&sig);
    candidate
        .canonical_bytes()
        .map_err(|_| invalid_data("invalid signed certificate"))?;
    *transaction = candidate;
    Ok(amount)
}

fn check_pool<'a>(
    shielded: &ShieldedState,
    pool_id: &str,
    anchor: &str,
    nullifiers: impl Iterator<Item = &'a str>,
) -> Result<(), &'static str> {
    let pool = shielded.orchard.as_ref();
    if let Some(pool) = pool {
        if pool.pool_id != pool_id {
            return Err("pool_id_mismatch");
        }
        if !orchard_anchor_is_retained_for_apply(pool, anchor).unwrap_or(false) {
            return Err("unretained_orchard_anchor");
        }
    } else if anchor != orchard_empty_root_hex() {
        return Err("unretained_orchard_anchor");
    }
    let mut seen = BTreeSet::new();
    for nf in nullifiers {
        if !seen.insert(nf) || pool.is_some_and(|p| p.is_nullified(nf)) {
            return Err("duplicate_nullifier");
        }
    }
    Ok(())
}

fn asset_preconditions(
    action: &ShieldedAction,
    ledger: &LedgerState,
    shielded: &ShieldedState,
) -> Result<(), &'static str> {
    match action {
        ShieldedAction::ShieldedSwapV1(p) => {
            let a: AssetOrchardSwapAction =
                serde_json::from_str(&p.swap_json).map_err(|_| "invalid_shielded_swap_json")?;
            if a.fee != 0 {
                return Err("unsupported_asset_orchard_fee");
            }
            check_pool(
                shielded,
                &a.pool_id,
                a.anchor.as_hex(),
                a.nullifiers.iter().map(|n| n.as_hex()),
            )
        }
        ShieldedAction::AssetOrchardPrivateEgressV1(p) => {
            if shielded.orchard.is_none() {
                return Err("asset_orchard_private_egress_empty_pool");
            }
            check_pool(
                shielded,
                &p.pool_id,
                &p.anchor,
                std::iter::once(p.nullifier.as_str()),
            )
        }
        ShieldedAction::AssetOrchardPrivatePrimaryIssueV1(p)
        | ShieldedAction::AssetOrchardPrivatePrimaryRedeemV1(p) => {
            if ledger.pftl_uniswap_route(&p.route_id).is_none() {
                return Err("missing_pftl_uniswap_route");
            }
            check_pool(
                shielded,
                &p.pool_id,
                &p.anchor,
                std::iter::once(p.nullifier.as_str()),
            )
        }
        _ => Err("unsupported_fee_family"),
    }
}

pub(super) fn authorize(
    g: &Genesis,
    ledger: &LedgerState,
    action: &ShieldedAction,
    fee: &OrchardRelayerFeeV1,
    budget: &mut Budget,
) -> Result<postfiat_types::Account, &'static str> {
    if fee.algorithm_id != ML_DSA_65_ALGORITHM {
        return Err("invalid_relayer_scheme");
    }
    let mut payer = ledger
        .account(&fee.fee_payer)
        .cloned()
        .ok_or("missing_sender")?;
    if payer.sequence.checked_add(1) != Some(fee.sequence) {
        return Err("bad_sequence");
    }
    payer.balance = payer
        .balance
        .checked_sub(fee.relayer_fee_pft)
        .filter(|b| *b >= postfiat_execution::required_account_reserve(&fee.fee_payer))
        .ok_or("insufficient_funds")?;
    let (key, signature) = postfiat_execution::fee_schedule_v1::fee_payer_witness(
        g.root_account_hash,
        &payer,
        &fee.public_key_hex,
        &fee.signature_hex,
    )?;
    let bytes =
        orchard_relayer_signing_bytes(&g.chain_id, action).map_err(|_| "invalid_relayer")?;
    // Reserve the entire Stage 4 cost even if the first signature fails.
    budget.charge_signatures(relayed_signature_work(action))?;
    if !ml_dsa_65_verify_with_context(
        &key,
        &bytes,
        &signature,
        ORCHARD_RELAYER_FEE_SIGNING_CONTEXT,
    ) {
        return Err("bad_signature");
    }
    payer.sequence = fee.sequence;
    payer.public_key_hex = Some(fee.public_key_hex.clone());
    Ok(payer)
}

pub(super) fn native_gate(
    action: &ShieldedAction,
    ledger: &LedgerState,
    json: &str,
    bytes: u64,
) -> Result<(TxMetrics, OrchardShieldedAction, u64), &'static str> {
    let reserve = match action {
        ShieldedAction::OrchardWithdrawV1(p) => orchard_withdraw_state_expansion_fee(ledger, &p.to),
        _ => 0,
    };
    native_gate_with_reserve(action, json, bytes, reserve)
}

pub(super) fn native_gate_with_reserve(
    action: &ShieldedAction,
    json: &str,
    bytes: u64,
    reserve: u64,
) -> Result<(TxMetrics, OrchardShieldedAction, u64), &'static str> {
    let a: OrchardShieldedAction =
        serde_json::from_str(json).map_err(|_| "invalid_orchard_action_json")?;
    let mut m = TxMetrics::new(TxFamily::OrchardNative, bytes);
    m.orchard_action_count = a.nullifiers.len() as u64;
    if !(1..=DEFAULT_MAX_ORCHARD_ACTIONS as u64).contains(&m.orchard_action_count) {
        return Err("invalid_orchard_action_count");
    }
    let (declared, amount) = match action {
        ShieldedAction::OrchardWithdrawV1(p) => {
            m.creation_reserve = reserve;
            (p.fee, Some(p.amount))
        }
        // The native deposit circuit fixes the inner fee to zero. Its
        // transparent funding envelope carries the resource fee.
        ShieldedAction::OrchardDepositV1(p) => (p.fee, None),
        _ => (a.fee, Some(0)),
    };
    let floor = minimum_fee_v1(&m).ok_or("fee_overflow")?;
    if declared < floor {
        return Err("rejectedFeeTooLow");
    }
    if let Some(amount) = amount {
        if a.fee != declared
            || declared.checked_add(amount).ok_or("fee_overflow")?
                != u64::try_from(a.value_balance).map_err(|_| "orchard_fee_mismatch")?
        {
            return Err("orchard_fee_mismatch");
        }
    }
    Ok((m, a, floor))
}

fn relayed_signature_work(action: &ShieldedAction) -> u64 {
    use ShieldedAction::*;
    match action {
        ShieldedSwapV1(_)
        | AssetOrchardPrivatePrimaryIssueV1(_)
        | AssetOrchardPrivatePrimaryRedeemV1(_) => 3,
        AssetOrchardPrivateEgressV1(p) => 2 + u64::from(p.association.is_some()),
        _ => 0,
    }
}

/// Include every potential signature in the preflight with anchored work.
/// The execution meter also charges attempts that return bad_signature.
pub(super) fn additional_signature_work(batch: &ShieldedActionBatch) -> u64 {
    use ShieldedAction::*;
    batch
        .actions
        .iter()
        .map(|action| {
            let json = match action {
                OrchardV1(p) => &p.action_json,
                OrchardWithdrawV1(p) => &p.action_json,
                OrchardDepositV1(p) => &p.action_json,
                _ => return relayed_signature_work(action),
            };
            serde_json::from_str::<OrchardShieldedAction>(json)
                .map_or(0, |a| a.nullifiers.len() as u64 + 1)
        })
        .sum()
}

pub(super) fn check_batch(batch: &ShieldedActionBatch) -> io::Result<()> {
    if batch.actions.len() > postfiat_mempool_dag::MAX_BATCH_TRANSACTIONS
        || serde_json::to_vec(&batch.actions)
            .map_err(invalid_data)?
            .len()
            > postfiat_mempool_dag::MAX_BATCH_PAYLOAD_BYTES
    {
        return Err(invalid_data("shielded payload exceeds block limits"));
    }
    // The PQ verifier operates on the whole isolated group before execution.
    let mut budget = Budget::default();
    for a in &batch.actions {
        if let ShieldedAction::PqPaymentV1(payment) = a {
            payment.parts().map_err(invalid_data)?;
            let mut m = TxMetrics::new(TxFamily::PqBiniusShielded, 0);
            m.proof_count = 1;
            budget = budget.next(&m).map_err(invalid_data)?;
        }
    }
    Ok(())
}

pub(super) fn retain_atomic_burns(
    ledger: &mut LedgerState,
    batch: &ShieldedActionBatch,
    receipts: &[Receipt],
) -> io::Result<()> {
    let mut fees = ledger.clone();
    for (action, receipt) in batch.actions.iter().zip(receipts) {
        let Some((_, Some(carrier))) = asset_metrics(action) else {
            continue;
        };
        if receipt.fee_burned == 0 {
            continue;
        }
        let payer = fees
            .account_mut(&carrier.fee_payer)
            .ok_or_else(|| invalid_data("missing atomic relayer"))?;
        if payer.sequence.checked_add(1) != Some(carrier.sequence)
            || receipt.fee_burned != carrier.relayer_fee_pft
        {
            return Err(invalid_data("atomic fee depends on reverted action"));
        }
        payer.balance = payer
            .balance
            .checked_sub(carrier.relayer_fee_pft)
            .filter(|b| *b >= postfiat_execution::required_account_reserve(&carrier.fee_payer))
            .ok_or_else(|| invalid_data("atomic relayer balance"))?;
        payer.sequence = carrier.sequence;
        payer.public_key_hex = Some(carrier.public_key_hex.clone());
    }
    *ledger = fees;
    Ok(())
}

pub(super) fn execute(
    g: &Genesis,
    height: u64,
    rules: AssetExecutionCompatibility,
    ledger: &mut LedgerState,
    shielded: &mut ShieldedState,
    action: &ShieldedAction,
    budget: &mut Budget,
    admission: bool,
    id: &str,
    index: usize,
    run: impl FnOnce(&mut LedgerState, &mut ShieldedState, &mut bool) -> io::Result<Receipt>,
) -> io::Result<Receipt> {
    use ShieldedAction::*;
    let reject = |code: &'static str| {
        Receipt::rejected(shielded_action_rejection_id(id, index, code), code, code)
    };
    macro_rules! gate {
        ($e:expr) => {
            match $e {
                Ok(x) => x,
                Err(code) => return Ok(reject(code)),
            }
        };
    }
    let wire = serde_json::to_vec(action).map_err(invalid_data)?;
    let digest = hash_hex("postfiat.tx_id.v1", &wire);
    let principal = asset_metrics(action).and_then(|(_, fee)| fee.map(|f| f.fee_payer.as_str()));
    if admission {
        ADMISSION
            .lock()
            .unwrap()
            .check(&digest, principal)
            .map_err(invalid_data)?;
    }
    let native = match action {
        OrchardV1(p) => Some(&p.action_json),
        OrchardDepositV1(p) => Some(&p.action_json),
        OrchardWithdrawV1(p) => Some(&p.action_json),
        ShieldedSwapV1(_)
        | AssetOrchardPrivateEgressV1(_)
        | AssetOrchardPrivatePrimaryIssueV1(_)
        | AssetOrchardPrivatePrimaryRedeemV1(_) => None,
        AssetOrchardIngressV1(_) | AssetOrchardIngressV2(_) | AssetOrchardEgressV1(_) => {
            return run(ledger, shielded, &mut false)
        }
        PqPaymentV1(_) => {
            let mut metrics = TxMetrics::new(TxFamily::PqBiniusShielded, wire.len() as u64);
            metrics.proof_count = 1;
            let next = gate!(budget.next(&metrics));
            let receipt = run(ledger, shielded, &mut false)?;
            if receipt.accepted {
                *budget = next;
            }
            return Ok(receipt);
        }
        Mint(_) | Spend(_) | Migrate(_) | PqFixtureHop { .. } => {
            return Ok(reject("unsupported_fee_family"))
        }
    };
    if let Some(json) = native {
        let (metrics, a, floor) = gate!(native_gate(action, ledger, json, wire.len() as u64));
        let mut next = gate!(budget.next(&metrics));
        gate!(check_pool(
            shielded,
            &a.pool_id,
            a.anchor.as_hex(),
            a.nullifiers.iter().map(|n| n.as_hex())
        ));
        if a.value_balance > 0
            && a.value_balance as u64
                > shielded
                    .orchard
                    .as_ref()
                    .map(orchard_pool_issued_value)
                    .transpose()?
                    .unwrap_or(0)
        {
            return Ok(reject("orchard_fee_exceeds_pool"));
        }
        if let OrchardWithdrawV1(p) = action {
            if validate_orchard_withdraw_payload(p).is_err()
                || orchard_withdraw_external_binding_hash(
                    g,
                    &a.pool_id,
                    &p.to,
                    p.amount,
                    p.fee,
                    &p.policy_id,
                    &p.disclosure_hash,
                )
                .ok()
                .as_deref()
                    != a.external_binding_hash.as_deref()
            {
                return Ok(reject("orchard_withdraw_bad_payload"));
            }
            if ledger
                .account(&p.to)
                .map_or(0, |account| account.balance)
                .checked_add(p.amount)
                .is_none_or(|b| b < ACCOUNT_RESERVE)
            {
                return Ok(reject("orchard_withdraw_recipient_balance"));
            }
        }
        let binding = OrchardDepositBindingRule::at(g, rules, height);
        if let OrchardDepositV1(p) = action {
            if check_native_orchard_deposit_launch(g).is_err()
                || validate_orchard_deposit_payload(p).is_err()
                || a.fee != 0
                || orchard_turnstile_deposit_amount(a.value_balance).ok() != Some(p.amount)
                || p.amount.checked_add(p.fee) != Some(p.funding_transfer.unsigned.amount)
            {
                return Ok(reject("orchard_deposit_bad_payload"));
            }
            let tx = &p.funding_transfer;
            if ledger
                .account(&tx.unsigned.from)
                .is_none_or(|a| a.sequence.checked_add(1) != Some(tx.unsigned.sequence))
            {
                return Ok(reject("bad_sequence"));
            }
            gate!(
                budget.charge_signatures(postfiat_types::root_accounts::everyday_work(
                    &tx.algorithm_id
                ))
            );
            // Deposits are class P. Even orchard_deposit_binding signs only
            // bundle effects, so a proposer can replace the Halo2 proof without
            // invalidating the transfer. Check funding on a copy and debit only
            // after verification, never on proof_verification_failed.
            if !execute_orchard_deposit_funding_transfer(g, &mut ledger.clone(), tx).accepted {
                return Ok(reject("orchard_deposit_funding_rejected"));
            }
        }
        gate!(budget.charge_signatures(metrics.orchard_action_count + 1));
        let domain = orchard_authorizing_domain(g, &a.pool_id)?;
        let verified =
            match postfiat_privacy_orchard::verify_serialized_orchard_action_v1(&a, &domain) {
                Ok(bundle) => bundle,
                Err(e) if e.code() == "proof_verification_failed" => {
                    if admission {
                        ADMISSION.lock().unwrap().penalize(digest, None);
                    }
                    return Err(invalid_data("invalid proof-authenticated Orchard action"));
                }
                Err(e) => return Ok(reject(e.code())),
            };
        next.signatures = budget.signatures;
        *budget = next;
        let mut r = match action {
            OrchardV1(_) => {
                apply_verified_orchard_action_to_shielded_state(g, shielded, &a, &verified)?
            }
            OrchardWithdrawV1(p) => apply_verified_orchard_withdraw_action_to_state(
                g, ledger, shielded, &a, &verified, p,
            )?,
            OrchardDepositV1(p) => apply_verified_orchard_deposit_action_to_state(
                g, ledger, shielded, &a, &verified, p, binding,
            )?,
            _ => unreachable!(),
        };
        if !r.accepted {
            return Err(invalid_data(format!(
                "proof-authenticated Orchard apply failed: {}",
                r.code
            )));
        }
        r.minimum_fee = if let OrchardDepositV1(p) = action {
            floor
                .checked_add(p.funding_transfer.unsigned.fee)
                .ok_or_else(|| invalid_data("fee_overflow"))?
        } else {
            floor
        };
        return Ok(r);
    }
    let Some((metrics, Some(fee))) =
        asset_metrics_for_schedule(action, rules.fee_schedule_v2_active(height))
    else {
        return Ok(reject("missing_relayer_fee"));
    };
    if fee.algorithm_id != ML_DSA_65_ALGORITHM {
        return Ok(reject("invalid_relayer_scheme"));
    }
    let floor = gate!(minimum_fee_v1(&metrics).ok_or("fee_overflow"));
    if fee.relayer_fee_pft < floor {
        return Ok(reject("rejectedFeeTooLow").with_fee_policy(0, 0, floor, 0));
    }
    let mut next = gate!(budget.next(&metrics));
    gate!(asset_preconditions(action, ledger, shielded));
    let payer = gate!(authorize(g, ledger, action, fee, budget));
    next.signatures = budget.signatures;
    // Stage the authenticated fee before calling the verifier. A failed
    // proof can only commit the fee and the replay barrier.
    let mut trial = ledger.clone();
    let mut pool = shielded.clone();
    *trial.account_mut(&fee.fee_payer).unwrap() = payer.clone();
    let mut verified = false;
    let mut receipt = run(&mut trial, &mut pool, &mut verified)?;
    let invalid = matches!(
        receipt.code.as_str(),
        "asset_orchard_swap_proof_verification_failed"
            | "asset_orchard_private_egress_proof_verification_failed"
            | "invalid_split_proof"
            | "shielded_funding_association_invalid"
    );
    if receipt.accepted {
        *ledger = trial;
        *shielded = pool;
    } else if invalid {
        if admission {
            ADMISSION
                .lock()
                .unwrap()
                .penalize(digest, Some(fee.fee_payer.clone()));
            return Ok(receipt);
        }
        *ledger.account_mut(&fee.fee_payer).unwrap() = payer;
        receipt = reject("tec_invalid_proof");
    } else if verified {
        if admission {
            return Ok(receipt);
        }
        *ledger.account_mut(&fee.fee_payer).unwrap() = payer;
    } else {
        return Ok(receipt);
    }
    *budget = next;
    Ok(receipt.with_fee_policy(
        fee.relayer_fee_pft,
        fee.relayer_fee_pft,
        floor,
        postfiat_execution::ACCOUNT_RESERVE,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use TxFamily::*;

    #[test]
    fn invalid_deposit_proof_invalidates_block_without_charging_funder() {
        use orchard::{
            primitives::redpallas::{Binding, SigningKey, SpendAuth, VerificationKey},
            value::{NoteValue, ValueCommitTrapdoor, ValueCommitment},
        };
        use postfiat_privacy_orchard::*;
        use rand::{rngs::StdRng, SeedableRng};

        let dir = tempfile::tempdir().unwrap();
        let genesis = Genesis::for_new_chain("postfiat-local", 1);
        lifecycle_queries::init_with_genesis(
            dir.path().into(),
            "validator-0".into(),
            genesis.clone(),
        )
        .unwrap();
        let store = NodeStore::new(dir.path());
        let mut ledger = store.read_ledger().unwrap();
        let mut shielded = store.read_shielded().unwrap();
        let governance = store.read_governance().unwrap();
        let rules = asset_execution_compatibility_for_genesis_and_governance(&genesis, &governance);
        assert!(rules.fee_schedule_v1_active(1));
        let domain = orchard_authorizing_domain(&genesis, ORCHARD_DEFAULT_POOL_ID).unwrap();
        let (amount, fee) = (50_000, 15_000);

        // A single synthetic output with real spend and binding signatures. Its
        // value commitment uses the binding key as its sole blinding factor.
        let spend = SigningKey::<SpendAuth>::try_from([1; 32]).unwrap();
        let rk = VerificationKey::from(&spend);
        let binding = SigningKey::<Binding>::try_from([2; 32]).unwrap();
        let cv = ValueCommitment::derive(
            NoteValue::from_raw(0) - NoteValue::from_raw(amount),
            ValueCommitTrapdoor::from_bytes((&binding).into()).unwrap(),
        );
        let cmx = OrchardOutputCommitment::from_bytes(&[3; 32]).unwrap();
        let mut proof = vec![0xff; orchard::Proof::expected_proof_size(1)];
        let mut action = OrchardShieldedAction {
            pool_id: ORCHARD_DEFAULT_POOL_ID.into(),
            proof_system_id: OrchardProofSystemId::production_v2(),
            circuit_id: OrchardCircuitId::action_v2(),
            flags: OrchardFlags::enabled(),
            anchor: orchard_empty_anchor(),
            nullifiers: vec![OrchardNullifier::from_bytes(&[4; 32]).unwrap()],
            randomized_verification_keys: vec![OrchardRandomizedVerificationKey::from_orchard(&rk)],
            value_commitments: vec![OrchardValueCommitment::from_orchard(&cv)],
            output_commitments: vec![cmx.clone()],
            encrypted_outputs: vec![EncryptedShieldedOutput::from_bytes(
                cmx,
                &(&rk).into(),
                &[0; ORCHARD_ENC_CIPHERTEXT_BYTES],
                &[0; ORCHARD_OUT_CIPHERTEXT_BYTES],
                None,
            )
            .unwrap()],
            value_balance: -(amount as i64),
            external_binding_hash: None,
            fee: 0,
            proof: OrchardProofBytes::from_bytes(&proof).unwrap(),
            spend_authorization_signatures: vec![OrchardSpendAuthSignature::parse_hex(
                "00".repeat(64),
            )
            .unwrap()],
            binding_signature: OrchardBindingSignature::parse_hex("00".repeat(64)).unwrap(),
        };
        let digest = orchard_deposit_funding_binding_for_action(&domain, &action).unwrap();
        let funding_transfer = build_signed_transfer_with_orchard_deposit_binding(
            &genesis,
            &ledger,
            dir.path(),
            None,
            FEE_COLLECTOR_ADDRESS.into(),
            amount + fee,
            Some(digest.clone()),
        )
        .unwrap();
        let payer = funding_transfer.unsigned.from.clone();
        let (policy_id, disclosure_hash) = orchard_deposit_payload_values(None, None).unwrap();
        action.external_binding_hash = Some(
            orchard_deposit_external_binding_hash(OrchardDepositExternalBindingInput {
                genesis: &genesis,
                pool_id: &action.pool_id,
                funding_transfer_id: &transfer_tx_id(&funding_transfer),
                from_address: &payer,
                amount,
                fee,
                policy_id: &policy_id,
                disclosure_hash: &disclosure_hash,
            })
            .unwrap(),
        );
        let sighash = orchard_authorizing_sighash_with_external_binding(
            &domain,
            0,
            action.external_binding_hash.as_deref(),
            &orchard_bundle_from_action(&action).unwrap(),
        )
        .unwrap();
        let mut rng = StdRng::from_seed([5; 32]);
        action.spend_authorization_signatures[0] =
            OrchardSpendAuthSignature::from_orchard(&spend.sign(&mut rng, &sighash));
        action.binding_signature =
            OrchardBindingSignature::from_orchard(&binding.sign(&mut rng, &sighash));

        proof[0] ^= 1;
        action.proof = OrchardProofBytes::from_bytes(&proof).unwrap();
        assert_eq!(
            orchard_deposit_funding_binding_for_action(&domain, &action).unwrap(),
            digest
        );
        assert_eq!(
            verify_serialized_orchard_action_v1(&action, &domain)
                .unwrap_err()
                .code(),
            "proof_verification_failed"
        );
        let deposit = ShieldedAction::OrchardDepositV1(OrchardDepositActionPayload {
            action_json: serde_json::to_string(&action).unwrap(),
            funding_transfer,
            amount,
            fee,
            policy_id,
            disclosure_hash,
        });
        let before = ledger.account(&payer).unwrap().clone();
        let error = execute(
            &genesis,
            1,
            rules,
            &mut ledger,
            &mut shielded,
            &deposit,
            &mut Budget::default(),
            false,
            "deposit",
            0,
            |_, _, _| unreachable!(),
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(
            error.to_string(),
            "invalid proof-authenticated Orchard action"
        );
        let after = ledger.account(&payer).unwrap();
        assert_eq!(after.balance, before.balance);
        assert_eq!(after.sequence, before.sequence);
    }

    #[test]
    fn relayer_preimage_vector() {
        let action: ShieldedAction = serde_json::from_str(r#"{"kind":"shielded_swap_v1","relayer":{"fee_payer":"pf01","sequence":1,"relayer_fee_pft":42017,"algorithm_id":"ML-DSA-65","public_key_hex":"ab","signature_hex":""},"swap_json":"{}"}"#).unwrap();
        let bytes = orchard_relayer_signing_bytes("test", &action).unwrap();
        assert_eq!(bytes_to_hex(&bytes), concat!(
            "706f7374666961742f6665652d7363686564756c652d76312f72656c617965722d666565",
            "000000000000000474657374000000000000000470663031",
            "0000000000000001000000000000a421",
            "35eba88d03b927da9e2e57eddb096c413d455163efa452d1bf895ea1ce0b9f504bf8cee6e58c1f765015236ee9e9bb19",
        ));
    }

    #[test]
    fn proof_reservation_and_family_caps() {
        let mut b = Budget::default();
        let swap = TxMetrics::new(AssetOrchardSwap, 0);
        let bridge = TxMetrics::new(Sp1Groth16Asset, 0);
        for _ in 0..2 {
            b = b.next(&swap).unwrap();
        }
        assert_eq!(b.next(&swap), Err("rejectedDiscretionaryBudget"));
        b = b.next(&bridge).unwrap();
        assert_eq!((b.total, b.discretionary), (3100, 2100));
        assert_eq!(b.next(&bridge), Err("rejectedProofBudget"));
        let mut b = Budget::default();
        for _ in 0..4 {
            b = b.next(&bridge).unwrap();
        }
        assert_eq!(b.next(&bridge), Err("rejectedProofBudget"));
        let mut pq = TxMetrics::new(PqBiniusShielded, 0);
        pq.proof_count = 1;
        let mut b = Budget::default();
        for _ in 0..4 {
            b = b.next(&pq).unwrap();
        }
        assert_eq!(b.total, 1000);
        assert_eq!(b.next(&pq), Err("rejectedFamilyQuota"));
        pq.proof_count = 2;
        assert!(Budget::default().next(&pq).is_err());
        let mut native = TxMetrics::new(OrchardNative, 0);
        native.orchard_action_count = 2;
        for _ in 0..6 {
            b = b.next(&native).unwrap();
        }
        assert_eq!(b.total, 2950);
        assert_eq!(b.next(&native), Err("rejectedDiscretionaryBudget"));
        assert!(b.next(&bridge).is_ok());
        let mut b = Budget::default();
        for _ in 0..8 {
            b = b.next(&native).unwrap();
        }
        assert_eq!(b.total, 2600);
        native.orchard_action_count = 1;
        assert_eq!(b.next(&native), Err("rejectedFamilyQuota"));
        native.orchard_action_count = 9;
        assert!(Budget::default().next(&native).is_err());
        let primary = TxMetrics::new(AssetOrchardPrivatePrimary, 0);
        let b = Budget::default().next(&primary).unwrap();
        assert_eq!(b.total, 2100);
        assert_eq!(b.next(&swap), Err("rejectedDiscretionaryBudget"));
        assert_eq!(b.next(&bridge).unwrap().total, 3100);

        // Two eight-action bundles plus four PQ proofs fill the discretionary cap.
        native.orchard_action_count = 8;
        let mut b = Budget::default()
            .next(&native)
            .unwrap()
            .next(&native)
            .unwrap();
        pq.proof_count = 1;
        for _ in 0..4 {
            b = b.next(&pq).unwrap();
        }
        let b = b.next(&bridge).unwrap();
        assert_eq!((b.total, b.discretionary), (4000, 3000));
    }

    #[test]
    fn governance_wire_limit() {
        let mut batch = GovernanceActionBatch::new("", Vec::new());
        let overhead = serde_json::to_vec(&batch).unwrap().len();
        batch.batch_id = "a".repeat(262_144 - overhead);
        assert!(governance_gate(&batch).is_ok());
        batch.batch_id.push('b');
        assert_eq!(governance_gate(&batch), Err("rejectedGovBudget"));
    }

    #[test]
    fn governance_and_failed_signature_limits() {
        let mut gov = TxMetrics::new(GovernanceQuorumBatch, 65536);
        gov.amendment_count = 1;
        let mut b = Budget::default();
        for _ in 0..4 {
            b = b.next(&gov).unwrap();
        }
        gov.payload_bytes = 0;
        assert_eq!(b.next(&gov), Err("rejectedGovBudget"));
        gov.amendment_count = 0;
        gov.payload_bytes = 1;
        assert_eq!(b.next(&gov), Err("rejectedGovBudget"));
        gov.family = GovernanceRelayedBatch;
        assert!(b.next(&gov).is_ok());
        for _ in 0..4096 {
            b.charge_signatures(1).unwrap();
        }
        assert!(b.charge_signatures(1).is_err());
    }
}
