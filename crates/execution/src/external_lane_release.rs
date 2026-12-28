//! `external_lane_release_v1`: native PFT leaves a genesis external lane for a
//! PFTL account against a proven Base Lock. Design:
//! `docs/specs/pft-erc20-base-bridge-phase2-design-20261026.md` sections 5 and
//! 5.1. The lane record rules live on `ExternalLaneState`; this module finds
//! the lane, applies them and credits the recipient. Execution runs on a
//! cloned ledger, and every check here precedes the first write, so a refused
//! release changes nothing.
//!
//! Release also requires an L1 seal of the Base output (see base_finality).
//! Its receipt block must agree with the Base block checkpoint signed by a quorum of the bridge committee the lane's
//! genesis policy names, and a receipt-inclusion proof of the lock contract's
//! `Locked` event under that checkpoint's receipts root. The checkpoint reuses
//! `EthereumFinalizedCheckpointV1`; for a lane its route fields carry the lane
//! id, the lane's route-config digest, the lock contract and the token with
//! their runtime code hashes.

use postfiat_bridge::{
    decode_locked_event, ethereum_keccak256, verify_ethereum_checkpoint_certificate,
    verify_ethereum_receipt_log,
};
use postfiat_crypto_provider::{bytes_to_hex, hex_to_bytes};
use postfiat_types::{
    EthereumExternalEventProofV1, ExternalLaneCommitteeSelector, ExternalLaneCommittees,
    ExternalLaneReleaseCaps, ExternalLaneReleaseOperationV1, ExternalLaneReleaseRecord,
    FastSwapChainDomainV1, FastSwapCommitteeV1, FastSwapOpaqueHashV1, Genesis, GenesisExternalLane,
    LedgerState, EXTERNAL_LANE_CHECKPOINT_MISMATCH, EXTERNAL_LANE_COMMITTEE_INACTIVE,
    EXTERNAL_LANE_COMMITTEE_MISSING, EXTERNAL_LANE_LOCK_MISMATCH, EXTERNAL_LANE_NOT_CONFIGURED,
    EXTERNAL_LANE_PROOF_INVALID, EXTERNAL_LANE_SOURCE_MISMATCH,
};
use postfiat_types::{
    ExternalLaneExportOperationV1, ExternalLaneExportPacket, EXTERNAL_LANE_EXPORT_HALTED,
    EXTERNAL_LANE_EXPORT_NEEDS_GOVERNED_CAPS, EXTERNAL_LANE_EXPORT_NOT_SUPPORTED,
    EXTERNAL_LANE_EXPORT_RECIPIENT_IS_LOCK, EXTERNAL_LANE_EXPORT_RECIPIENT_IS_TOKEN,
    EXTERNAL_LANE_EXPORT_ROOT_NOT_ACTIVE, EXTERNAL_LANE_RELEASE_NEEDS_GOVERNED_CAPS,
    EXTERNAL_LANE_RELEASE_NEEDS_GOVERNED_COMMITTEES,
};

type ExecutionError = (&'static str, String);

/// What a release claims: the Lock, keyed by source chain, lock contract and
/// nonce, with its amount and PFTL recipient.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExternalLockClaim<'a> {
    pub lane_id: &'a str,
    pub source_chain_id: u64,
    pub lock_contract_address: &'a str,
    pub lock_nonce: u64,
    pub amount_atoms: u64,
    pub recipient: &'a str,
}

/// A Base Lock whose proof has been checked against the lane's policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VerifiedExternalLock {
    pub lane_id: String,
    pub source_chain_id: u64,
    pub lock_contract_address: String,
    pub lock_nonce: u64,
    pub amount_atoms: u64,
    pub recipient: String,
    pub source_block_number: u64,
    pub source_block_hash: String,
    /// The committee epoch a governed move named, `None` for the genesis
    /// committee.
    pub committee_epoch: Option<u64>,
}

fn configured_lane<'a>(
    genesis: &'a Genesis,
    lane_id: &str,
) -> Result<&'a GenesisExternalLane, ExecutionError> {
    genesis
        .external_lanes()
        .iter()
        .find(|lane| lane.id == lane_id)
        .ok_or_else(|| {
            (
                EXTERNAL_LANE_NOT_CONFIGURED,
                format!("genesis configures no external lane `{lane_id}`"),
            )
        })
}

fn require_lane_source(
    lane: &GenesisExternalLane,
    source_chain_id: u64,
    lock_contract_address: &str,
) -> Result<(), ExecutionError> {
    if source_chain_id != lane.policy.chain_id
        || lock_contract_address != lane.policy.lock_contract_address
    {
        return Err((
            EXTERNAL_LANE_SOURCE_MISMATCH,
            format!(
                "external lane `{}` releases only Locks of chain {} contract {}",
                lane.id, lane.policy.chain_id, lane.policy.lock_contract_address
            ),
        ));
    }
    Ok(())
}

fn policy_bytes<const N: usize>(
    field: &'static str,
    value: &str,
) -> Result<[u8; N], ExecutionError> {
    value
        .strip_prefix("0x")
        .and_then(|digits| hex_to_bytes(digits).ok())
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or_else(|| {
            (
                EXTERNAL_LANE_CHECKPOINT_MISMATCH,
                format!("external lane policy {field} is not {N} hex bytes"),
            )
        })
}

fn genesis_chain_domain(genesis: &Genesis) -> Result<FastSwapChainDomainV1, ExecutionError> {
    let genesis_hash = hex_to_bytes(&crate::genesis_hash(genesis))
        .ok()
        .and_then(|bytes| <[u8; 48]>::try_from(bytes).ok())
        .ok_or_else(|| {
            (
                EXTERNAL_LANE_CHECKPOINT_MISMATCH,
                "genesis hash is not 48 bytes".to_string(),
            )
        })?;
    Ok(FastSwapChainDomainV1 {
        chain_id: genesis.chain_id.clone(),
        genesis_hash: FastSwapOpaqueHashV1(genesis_hash),
        protocol_version: genesis.protocol_version,
    })
}

/// The governed committee the lane names at the release's height
/// (`selector`: its genesis policy's, or the one a committee move bound), on
/// this chain.
fn lane_committee<'a>(
    genesis: &Genesis,
    ledger: &'a LedgerState,
    lane: &GenesisExternalLane,
    selector: ExternalLaneCommitteeSelector,
) -> Result<&'a FastSwapCommitteeV1, ExecutionError> {
    let chain = genesis_chain_domain(genesis)?;
    ledger
        .fastswap_committees
        .iter()
        .find(|committee| committee.domain.chain == chain && selector.matches(lane, committee)
            && committee.domain.signature_scheme().ok() == Some(genesis.account_signature_scheme(false)))
        .ok_or_else(|| {
            (
                EXTERNAL_LANE_COMMITTEE_MISSING,
                format!(
                    "no governed committee matches the committee external lane `{}` names at this height",
                    lane.id
                ),
            )
        })
}

/// Verifies that `proof` proves exactly the claimed Lock under the lane's
/// genesis policy: a quorum checkpoint of the configured committee over a
/// block of the configured Base chain, bound to the lane, the lock contract
/// and the token with their code hashes, whose receipts include the lock
/// contract's `Locked` event with the claimed nonce, amount and recipient.
pub(crate) fn verify_external_lane_lock(
    genesis: &Genesis,
    ledger: &LedgerState,
    claim: &ExternalLockClaim<'_>,
    proof: &EthereumExternalEventProofV1,
    selector: ExternalLaneCommitteeSelector,
) -> Result<VerifiedExternalLock, ExecutionError> {
    let lane = configured_lane(genesis, claim.lane_id)?;
    require_lane_source(lane, claim.source_chain_id, claim.lock_contract_address)?;
    // The attested distance from the Lock's block to the observed head, not
    // only the signed echo of the depth, must reach the policy's depth.
    let attested = &proof.checkpoint_certificate.checkpoint;
    if attested
        .observed_head_number
        .checked_sub(attested.block_number)
        .is_none_or(|distance| distance < lane.policy.confirmation_depth)
    {
        return Err((
            EXTERNAL_LANE_CHECKPOINT_MISMATCH,
            format!(
                "Base checkpoint observes head {} for block {}: fewer than the {} confirmations external lane `{}` requires",
                attested.observed_head_number,
                attested.block_number,
                lane.policy.confirmation_depth,
                lane.id
            ),
        ));
    }
    proof.validate_bounds().map_err(|error| {
        (
            EXTERNAL_LANE_PROOF_INVALID,
            format!("external lane proof is malformed: {error:?}"),
        )
    })?;
    let committee = lane_committee(genesis, ledger, lane, selector)?;
    // A checkpoint must name the committee the lane names at this height:
    // from the block after a move, the previous epoch's checkpoints are
    // refused, and the Lock is re-proven by the new committee.
    if attested.authority_epoch != committee.domain.committee_epoch
        || attested.committee_root != committee.domain.committee_root
    {
        return Err((
            EXTERNAL_LANE_COMMITTEE_INACTIVE,
            format!(
                "Base checkpoint of committee epoch {} is not from the committee epoch {} external lane `{}` names at this height",
                attested.authority_epoch, committee.domain.committee_epoch, lane.id
            ),
        ));
    }
    let (checkpoint, _) =
        verify_ethereum_checkpoint_certificate(committee, &proof.checkpoint_certificate).map_err(
            |error| {
                (
                    EXTERNAL_LANE_PROOF_INVALID,
                    format!("Base checkpoint certificate is invalid: {error:?}"),
                )
            },
        )?;
    let lock_contract =
        policy_bytes::<20>("lock_contract_address", &lane.policy.lock_contract_address)?;
    let digest = lane
        .route_config_digest()
        .map_err(|error| (EXTERNAL_LANE_CHECKPOINT_MISMATCH, error))?;
    if checkpoint.route_id != lane.id
        || checkpoint.route_config_digest != FastSwapOpaqueHashV1(digest)
        || checkpoint.ethereum_chain_id != lane.policy.chain_id
        || u64::from(checkpoint.minimum_confirmations) != lane.policy.confirmation_depth
        || checkpoint.handoff_controller != lock_contract
        || checkpoint.wrapped_navcoin_token
            != policy_bytes::<20>("token_address", &lane.policy.token_address)?
        || checkpoint.handoff_controller_code_hash
            != policy_bytes::<32>(
                "lock_runtime_code_hash",
                &lane.policy.lock_runtime_code_hash,
            )?
        || checkpoint.wrapped_navcoin_code_hash
            != policy_bytes::<32>(
                "token_runtime_code_hash",
                &lane.policy.token_runtime_code_hash,
            )?
    {
        return Err((
            EXTERNAL_LANE_CHECKPOINT_MISMATCH,
            format!(
                "Base checkpoint does not bind external lane `{}`: its chain, lane, digest, confirmations, lock contract, token and code hashes must all match the genesis policy",
                lane.id
            ),
        ));
    }
    let log_index = usize::try_from(proof.log_index).map_err(|_| {
        (
            EXTERNAL_LANE_PROOF_INVALID,
            "log index exceeds this platform's range".to_string(),
        )
    })?;
    let invalid = |error: postfiat_bridge::EthereumProofError| {
        (
            EXTERNAL_LANE_PROOF_INVALID,
            format!("Locked receipt proof is invalid: {error:?}"),
        )
    };
    let log =
        verify_ethereum_receipt_log(checkpoint.receipts_root, &proof.receipt_proof, log_index)
            .map_err(invalid)?;
    let event = decode_locked_event(&log, lock_contract).map_err(invalid)?;
    if event.nonce != claim.lock_nonce
        || event.amount_atoms != claim.amount_atoms
        || event.pftl_recipient != claim.recipient.as_bytes()
        || event.pftl_recipient_hash != ethereum_keccak256(&event.pftl_recipient)
    {
        return Err((
            EXTERNAL_LANE_LOCK_MISMATCH,
            format!(
                "Locked event (nonce {}, amount {}) does not match the claimed release of Lock nonce {} for {} atoms to `{}`",
                event.nonce, event.amount_atoms, claim.lock_nonce, claim.amount_atoms, claim.recipient
            ),
        ));
    }
    Ok(VerifiedExternalLock {
        lane_id: lane.id.clone(),
        source_chain_id: claim.source_chain_id,
        lock_contract_address: claim.lock_contract_address.to_string(),
        lock_nonce: claim.lock_nonce,
        amount_atoms: claim.amount_atoms,
        recipient: claim.recipient.to_string(),
        source_block_number: checkpoint.block_number,
        source_block_hash: format!("0x{}", bytes_to_hex(&checkpoint.block_hash)),
        committee_epoch: selector.recorded_epoch(),
    })
}

/// The export as execution would apply it to `ledger`, without a signature
/// and without writing, in execution's order: the source's next sequence
/// must be `sequence` (`bad_sequence` otherwise), then, on a copy, the fee is
/// taken off the source and `apply_external_lane_export_with_caps` runs with
/// `compatibility`'s caps.
/// Run on the ledger asset admission executes a new asset transaction on
/// (the pending plain transfers, `payment_v2` entries and asset transactions;
/// `asset_fee_quote` uses that ledger for an export), it returns the refusal admission would return for
/// the signed transaction, so a caller can refuse before anything is signed.
#[allow(clippy::too_many_arguments)]
pub fn dry_run_external_lane_export(
    genesis: &Genesis,
    ledger: &LedgerState,
    operation: &ExternalLaneExportOperationV1,
    source: &str,
    sequence: u64,
    fee: u64,
    block_height: u64,
    compatibility: crate::AssetExecutionCompatibility,
) -> Result<(), ExecutionError> {
    if let Some(account) = ledger.account(source) {
        let Some(expected) = account.sequence.checked_add(1) else {
            return Err((
                "sequence_overflow",
                "source sequence is exhausted".to_string(),
            ));
        };
        if sequence != expected {
            let held = if sequence > expected {
                ": a pending transaction of this sender that runs after asset transactions (escrow, NFT, offer, FastLane) holds the next sequence; send the export again once it is in a block"
            } else {
                ""
            };
            return Err((
                "bad_sequence",
                format!("expected sequence {expected}, got {sequence}{held}"),
            ));
        }
    }
    let mut dry_run = ledger.clone();
    if let Some(account) = dry_run.account_mut(source) {
        account.balance = account.balance.saturating_sub(fee);
    }
    apply_external_lane_export_with_caps(
        genesis,
        &mut dry_run,
        operation,
        source,
        String::new(),
        block_height,
        compatibility.external_lane_release_caps,
        compatibility.external_lane_governed.caps,
        compatibility.external_lane_export_root_active(block_height),
    )
}

/// `apply_external_lane_export`, with `caps_governed` false for the bare
/// `execute_asset_transaction` entry, whose caps are the genesis caps: every
/// refusal keeps its code, and an export that would apply is refused with
/// `external_lane_export_needs_governed_caps` before the first write, so a
/// governed zero-cap halt holds at that entry too.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_external_lane_export_with_caps(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    operation: &ExternalLaneExportOperationV1,
    source: &str,
    tx_id: String,
    block_height: u64,
    caps: ExternalLaneReleaseCaps,
    caps_governed: bool,
    export_root_active: bool,
) -> Result<(), ExecutionError> {
    let lane = configured_lane(genesis, &operation.lane_id)?;
    if operation.base_recipient == lane.policy.lock_contract_address {
        return Err((
            EXTERNAL_LANE_EXPORT_RECIPIENT_IS_LOCK,
            format!(
                "the Base recipient is external lane `{}`'s lock contract, which a release can never pay",
                lane.id
            ),
        ));
    }
    if operation.base_recipient == lane.policy.token_address {
        return Err((
            EXTERNAL_LANE_EXPORT_RECIPIENT_IS_TOKEN,
            format!(
                "the Base recipient is external lane `{}`'s token contract, which would hold the release out of every holder's reach",
                lane.id
            ),
        ));
    }
    if !lane.policy.exports_enabled {
        return Err((
            EXTERNAL_LANE_EXPORT_NOT_SUPPORTED,
            format!(
                "external_lane_export_v1 on external lane `{}` is not built yet",
                lane.id
            ),
        ));
    }
    if !export_root_active {
        return Err((
            EXTERNAL_LANE_EXPORT_ROOT_NOT_ACTIVE,
            format!(
                "block headers do not carry the external lane export root at height {block_height}, so an export could never be proven on Base"
            ),
        ));
    }
    // After the switch: a disabled lane refuses every export as before.
    if operation.sender != source {
        return Err((
            "sender_mismatch",
            "external_lane_export_v1 sender must be the transaction source".to_string(),
        ));
    }
    let lane_index = genesis
        .external_lanes()
        .iter()
        .position(|configured| configured.id == lane.id)
        .unwrap_or(usize::MAX);
    if lane
        .policy
        .settlement
        .as_ref()
        .and_then(|s| s.export_freeze_height)
        .is_some_and(|h| block_height >= h)
    {
        return Err((
            EXTERNAL_LANE_EXPORT_HALTED,
            "independent export freeze".into(),
        ));
    }
    if lane.policy.settlement.is_none() && caps.cap_bps_at(lane_index, lane, block_height) == 0 {
        return Err((
            EXTERNAL_LANE_EXPORT_HALTED,
            format!(
                "external lane `{}` is halted: its active release cap is zero",
                lane.id
            ),
        ));
    }
    let state_index = ledger
        .external_lanes
        .iter()
        .position(|state| state.lane_id == lane.id)
        .ok_or_else(|| {
            (
                EXTERNAL_LANE_NOT_CONFIGURED,
                format!("ledger has no record for external lane `{}`", lane.id),
            )
        })?;
    let state = &ledger.external_lanes[state_index];
    state.check_export(lane, operation.amount_atoms, block_height)?;
    let packet = ExternalLaneExportPacket {
        lane_id: lane.id.clone(),
        export_nonce: state.next_export_nonce,
        sender: operation.sender.clone(),
        base_recipient: operation.base_recipient.clone(),
        amount_atoms: operation.amount_atoms,
        exported_at_height: block_height,
        tx_id,
    };
    let balance = ledger
        .account(&operation.sender)
        .map_or(0, |account| account.balance);
    let sender_after = balance.checked_sub(operation.amount_atoms).ok_or_else(|| {
        (
            "insufficient_funds",
            "sender balance is too low for the export".to_string(),
        )
    })?;
    if let Some(message) = crate::account_reserve_violation(&operation.sender, sender_after) {
        return Err(("below_account_reserve", message));
    }
    if !caps_governed {
        return Err((
            EXTERNAL_LANE_EXPORT_NEEDS_GOVERNED_CAPS,
            format!(
                "external_lane_export_v1 on external lane `{}` needs the governed release caps; execute it with execute_asset_transaction_with_compatibility",
                lane.id
            ),
        ));
    }
    ledger.external_lanes[state_index].apply_export(lane, packet)?;
    ledger.ensure_account(&operation.sender).balance = sender_after;
    Ok(())
}

/// Verifies the operation's proof against the lane's genesis policy, then
/// applies the release rules and credits the proven recipient. A release is
/// bounded by the governed cap and signed by the governed committee, so a
/// verified release fails closed before the cap is read unless `governed`
/// says the caller supplied both: without the caps (the bare
/// `execute_asset_transaction` entry) with
/// `external_lane_release_needs_governed_caps`, and with the caps but the
/// implicit genesis committees with
/// `external_lane_release_needs_governed_committees`.
pub(crate) fn execute_external_lane_release(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    operation: &ExternalLaneReleaseOperationV1,
    block_height: u64,
    caps: ExternalLaneReleaseCaps,
    committees: ExternalLaneCommittees,
    governed: crate::ExternalLaneGovernedInputs,
) -> Result<(), ExecutionError> {
    let lane_index = genesis
        .external_lanes()
        .iter()
        .position(|lane| lane.id == operation.lane_id)
        .unwrap_or(usize::MAX);
    let selector = committees.selector_at(lane_index, block_height);
    let claim = ExternalLockClaim {
        lane_id: &operation.lane_id,
        source_chain_id: operation.source_chain_id,
        lock_contract_address: &operation.lock_contract_address,
        lock_nonce: operation.lock_nonce,
        amount_atoms: operation.amount_atoms,
        recipient: &operation.recipient,
    };
    crate::ethereum_beacon::require_inbound(genesis, block_height, Some(&operation.proof))?;
    let lock = verify_external_lane_lock(genesis, ledger, &claim, &operation.proof, selector)?;
    if !governed.caps {
        return Err((
            EXTERNAL_LANE_RELEASE_NEEDS_GOVERNED_CAPS,
            format!(
                "external_lane_release_v1 on external lane `{}` needs the governed caps and committees; execute it with execute_asset_transaction_with_compatibility",
                lock.lane_id
            ),
        ));
    }
    if !governed.committees {
        return Err((
            EXTERNAL_LANE_RELEASE_NEEDS_GOVERNED_COMMITTEES,
            format!(
                "external_lane_release_v1 on external lane `{}` needs the governed committees beside the caps; pass them with with_external_lane_committees",
                lock.lane_id
            ),
        ));
    }
    crate::base_finality::verify(&genesis.external_lanes()[lane_index].policy, operation)
        .map_err(|reason| ("external_lane_l1_finality_invalid", reason.to_string()))?;
    apply_external_lane_release(genesis, ledger, lock, block_height, caps)
}

/// Applies a verified Lock under the lane's window cap at `block_height`: the
/// genesis cap, or the one its committed cap amendments set (`caps`).
pub(crate) fn apply_external_lane_release(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    lock: VerifiedExternalLock,
    block_height: u64,
    caps: ExternalLaneReleaseCaps,
) -> Result<(), ExecutionError> {
    let lane = configured_lane(genesis, &lock.lane_id)?;
    let state_index = ledger
        .external_lanes
        .iter()
        .position(|state| state.lane_id == lane.id)
        .ok_or_else(|| {
            (
                EXTERNAL_LANE_NOT_CONFIGURED,
                format!("ledger has no record for external lane `{}`", lane.id),
            )
        })?;
    require_lane_source(lane, lock.source_chain_id, &lock.lock_contract_address)?;
    let lane_index = genesis
        .external_lanes()
        .iter()
        .position(|configured| configured.id == lane.id)
        .unwrap_or(usize::MAX);
    let cap_atoms = lane.window_cap_atoms_for_bps(caps.cap_bps_at(lane_index, lane, block_height));
    ledger.external_lanes[state_index].check_release_capped(
        lane,
        lock.lock_nonce,
        lock.amount_atoms,
        block_height,
        cap_atoms,
    )?;
    let recipient_balance = ledger
        .account(&lock.recipient)
        .map_or(0, |account| account.balance)
        .checked_add(lock.amount_atoms)
        .ok_or_else(|| {
            (
                "amount_overflow",
                "external lane release overflows the recipient balance".to_string(),
            )
        })?;
    if let Some(message) = crate::account_reserve_violation(&lock.recipient, recipient_balance) {
        return Err(("below_account_reserve", message));
    }
    ledger.external_lanes[state_index].apply_release_capped(
        lane,
        ExternalLaneReleaseRecord {
            lock_nonce: lock.lock_nonce,
            source_chain_id: lock.source_chain_id,
            lock_contract_address: lock.lock_contract_address,
            amount_atoms: lock.amount_atoms,
            recipient: lock.recipient.clone(),
            source_block_number: lock.source_block_number,
            source_block_hash: lock.source_block_hash,
            released_at_height: block_height,
            committee_epoch: lock.committee_epoch,
        },
        cap_atoms,
    )?;
    ledger.ensure_account(&lock.recipient).balance = recipient_balance;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ACCOUNT_RESERVE;
    use postfiat_types::{Account, GenesisExternalLane, GenesisExternalLanePolicy};

    pub(super) const RESERVED: u64 = 1_000_000_000;
    pub(super) const LANE_ID: &str = "base-erc20";

    #[cfg(feature = "new-devnet-accounts")]
    mod registrations {
        include!("../../types/test_support/validator_registrations.rs");
    }
    pub(super) fn lane_genesis() -> Genesis {
        let mut genesis = crate::tests::fixture_genesis("postfiat-lane-release");
        genesis.native_supply_atoms = Some(postfiat_types::GENESIS_NATIVE_SUPPLY_ATOMS);
        genesis.external_lanes = Some(vec![GenesisExternalLane {
            id: LANE_ID.to_string(),
            reserved_atoms: RESERVED / 2,
            release_window_blocks: 100,
            release_cap_bps: 200,
            policy: GenesisExternalLanePolicy {
                settlement: None,
                chain_id: 8453,
                lock_contract_address: format!("0x{}", "1a".repeat(20)),
                token_address: format!("0x{}", "2b".repeat(20)),
                token_runtime_code_hash: format!("0x{}", "3c".repeat(32)),
                lock_runtime_code_hash: format!("0x{}", "4d".repeat(32)),
                committee_epoch: 2,
                committee_root: format!("0x{}", "5e".repeat(48)),
                confirmation_depth: 64,
                exports_enabled: false,
            },
        }]);
        register_for_fixture(&mut genesis);
        genesis
    }

    pub(super) fn register_for_fixture(genesis: &mut Genesis) {
        #[cfg(feature = "new-devnet-accounts")]
        if genesis.root_account_hash.is_some() {
            use std::{
                collections::HashMap,
                sync::{LazyLock, Mutex},
            };
            static SIGNED: LazyLock<Mutex<HashMap<String, Genesis>>> =
                LazyLock::new(Default::default);
            genesis.validator_profile = None;
            let descriptor = genesis.to_json().unwrap();
            let mut cached = SIGNED.lock().unwrap();
            *genesis = cached
                .entry(descriptor)
                .or_insert_with(|| {
                    registrations::register(genesis).expect("lane validator registration");
                    genesis.clone()
                })
                .clone();
        }
        genesis.validate().expect("lane genesis");
    }

    pub(super) fn lane_ledger(genesis: &Genesis) -> LedgerState {
        let mut ledger = LedgerState::new(vec![Account::new(
            "faucet",
            genesis.genesis_faucet_balance_atoms().expect("faucet"),
            None,
        )]);
        ledger.external_lanes = postfiat_types::ledger_vec(genesis.genesis_external_lane_states());
        ledger
    }

    fn lock(nonce: u64, amount_atoms: u64, recipient: &str) -> VerifiedExternalLock {
        VerifiedExternalLock {
            lane_id: LANE_ID.to_string(),
            source_chain_id: 8453,
            lock_contract_address: format!("0x{}", "1a".repeat(20)),
            lock_nonce: nonce,
            amount_atoms,
            recipient: recipient.to_string(),
            source_block_number: 500,
            source_block_hash: format!("0x{}", "6f".repeat(32)),
            committee_epoch: None,
        }
    }

    #[test]
    fn external_lane_release_refuses_unconfigured_lane_and_foreign_source() {
        let genesis = lane_genesis();
        let mut ledger = lane_ledger(&genesis);
        let before = ledger.clone();
        let mut other = lock(1, ACCOUNT_RESERVE, "holder");
        other.lane_id = "other-lane".to_string();
        let (code, _) = apply_external_lane_release(
            &genesis,
            &mut ledger,
            other,
            1,
            ExternalLaneReleaseCaps::genesis(),
        )
        .unwrap_err();
        assert_eq!(code, EXTERNAL_LANE_NOT_CONFIGURED);
        // A chain whose genesis has no lanes refuses every release.
        let laneless = Genesis::new("postfiat-laneless");
        let (code, _) = apply_external_lane_release(
            &laneless,
            &mut ledger,
            lock(1, ACCOUNT_RESERVE, "holder"),
            1,
            ExternalLaneReleaseCaps::genesis(),
        )
        .unwrap_err();
        assert_eq!(code, EXTERNAL_LANE_NOT_CONFIGURED);
        for edit in [
            |lock: &mut VerifiedExternalLock| lock.source_chain_id = 84_532,
            |lock: &mut VerifiedExternalLock| {
                lock.lock_contract_address = format!("0x{}", "99".repeat(20))
            },
        ] {
            let mut foreign = lock(1, ACCOUNT_RESERVE, "holder");
            edit(&mut foreign);
            let (code, _) = apply_external_lane_release(
                &genesis,
                &mut ledger,
                foreign,
                1,
                ExternalLaneReleaseCaps::genesis(),
            )
            .unwrap_err();
            assert_eq!(code, EXTERNAL_LANE_SOURCE_MISMATCH);
        }
        assert_eq!(ledger, before);
    }
}
