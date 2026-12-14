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

/// `external_lane_export_v1` (design
/// `docs/specs/pft-erc20-base-bridge-phase3-export-design-20261105.md`
/// sections 3 and 4). An unknown lane and the lane's own lock contract as
/// the Base recipient are refused first; a lane whose genesis policy does
/// not set `exports_enabled` refuses with `external_lane_export_not_supported`
/// and reads nothing more. Otherwise, in order: the zero-cap halt, the lane's
/// export rules, then the sender's debit of `amount_atoms` (the fee is
/// already debited) with the ordinary balance and reserve refusals; only
/// then the lane records the packet. Every check precedes the first write.
/// Under governed caps and an active export root (the dispatcher passes the
/// chain's activation); the tests call it directly.
#[cfg(test)]
pub(crate) fn apply_external_lane_export(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    operation: &ExternalLaneExportOperationV1,
    source: &str,
    tx_id: String,
    block_height: u64,
    caps: ExternalLaneReleaseCaps,
) -> Result<(), ExecutionError> {
    apply_external_lane_export_with_caps(
        genesis,
        ledger,
        operation,
        source,
        tx_id,
        block_height,
        caps,
        true,
        true,
    )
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
    use postfiat_types::{
        Account, ExternalLaneReleaseCapAmendment, GenesisExternalLane, GenesisExternalLanePolicy,
        EXTERNAL_LANE_NONCE_ALREADY_RELEASED, EXTERNAL_LANE_REMAINDER_EXCEEDED,
        EXTERNAL_LANE_WINDOW_CAP_EXCEEDED,
    };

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

    fn live_native(ledger: &LedgerState) -> u128 {
        let accounts: u128 = ledger.accounts.iter().map(|a| u128::from(a.balance)).sum();
        let lanes: u128 = ledger
            .external_lanes
            .iter()
            .map(|lane| u128::from(lane.remainder_atoms().expect("remainder")))
            .sum();
        accounts + lanes
    }

    #[test]
    fn external_lane_release_credits_recipient_once() {
        let genesis = lane_genesis();
        let mut ledger = lane_ledger(&genesis);
        let supply = live_native(&ledger);
        let amount = ACCOUNT_RESERVE + 1_000;
        apply_external_lane_release(
            &genesis,
            &mut ledger,
            lock(4, amount, "holder"),
            10,
            ExternalLaneReleaseCaps::genesis(),
        )
        .expect("release");
        assert_eq!(ledger.account("holder").expect("created").balance, amount);
        let lane = &ledger.external_lanes[0];
        assert_eq!(lane.released_atoms, amount);
        assert_eq!(lane.releases[0].released_at_height, 10);
        assert_eq!(
            live_native(&ledger),
            supply,
            "atoms move from the lane to the account"
        );
        lane.validate_against_genesis(&genesis.external_lanes()[0])
            .expect("recorded release");

        let before = ledger.clone();
        let (code, _) = apply_external_lane_release(
            &genesis,
            &mut ledger,
            lock(4, amount, "holder"),
            11,
            ExternalLaneReleaseCaps::genesis(),
        )
        .unwrap_err();
        assert_eq!(code, EXTERNAL_LANE_NONCE_ALREADY_RELEASED);
        assert_eq!(ledger, before);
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

    #[test]
    fn external_lane_release_refuses_cap_and_remainder_without_mutation() {
        let genesis = lane_genesis();
        let cap = genesis.external_lanes()[0].window_cap_atoms();
        let mut ledger = lane_ledger(&genesis);
        let before = ledger.clone();
        let (code, _) = apply_external_lane_release(
            &genesis,
            &mut ledger,
            lock(1, cap + 1, "holder"),
            5,
            ExternalLaneReleaseCaps::genesis(),
        )
        .unwrap_err();
        assert_eq!(code, EXTERNAL_LANE_WINDOW_CAP_EXCEEDED);
        assert_eq!(ledger, before);
        let (code, _) = apply_external_lane_release(
            &genesis,
            &mut ledger,
            lock(1, RESERVED, "holder"),
            5,
            ExternalLaneReleaseCaps::genesis(),
        )
        .unwrap_err();
        assert_eq!(code, EXTERNAL_LANE_REMAINDER_EXCEEDED);
        assert_eq!(ledger, before);
        // The capped nonce is released later in a fresh window, in two parts.
        apply_external_lane_release(
            &genesis,
            &mut ledger,
            lock(1, cap, "holder"),
            5,
            ExternalLaneReleaseCaps::genesis(),
        )
        .expect("full window");
        let (code, _) = apply_external_lane_release(
            &genesis,
            &mut ledger,
            lock(2, 1, "holder"),
            99,
            ExternalLaneReleaseCaps::genesis(),
        )
        .unwrap_err();
        assert_eq!(code, EXTERNAL_LANE_WINDOW_CAP_EXCEEDED);
        apply_external_lane_release(
            &genesis,
            &mut ledger,
            lock(2, 1, "holder"),
            100,
            ExternalLaneReleaseCaps::genesis(),
        )
        .expect("next window");
    }

    /// Caps of the test lane under `amendments` (window 100 blocks, genesis
    /// cap 200 bps of `RESERVED / 2`).
    fn amended_caps(genesis: &Genesis, amendments: &[(u32, u64)]) -> ExternalLaneReleaseCaps {
        let amendments = amendments
            .iter()
            .enumerate()
            .map(
                |(index, (cap_bps, committed_height))| ExternalLaneReleaseCapAmendment {
                    amendment_id: format!("cap-{index}"),
                    cap_bps: *cap_bps,
                    committed_height: *committed_height,
                },
            )
            .collect::<Vec<_>>();
        ExternalLaneReleaseCaps::from_amendments(genesis.external_lanes(), |_| amendments.clone())
    }

    #[test]
    fn external_lane_release_applies_the_amended_cap() {
        let genesis = lane_genesis();
        let lane = &genesis.external_lanes()[0];
        let lower = lane.window_cap_atoms_for_bps(50);
        let mut ledger = lane_ledger(&genesis);
        // Lowered to 50 bps at height 10: above it is refused, unchanged.
        let caps = amended_caps(&genesis, &[(50, 10)]);
        let before = ledger.clone();
        let (code, _) = apply_external_lane_release(
            &genesis,
            &mut ledger,
            lock(1, lower + 1, "holder"),
            10,
            caps,
        )
        .unwrap_err();
        assert_eq!(code, EXTERNAL_LANE_WINDOW_CAP_EXCEEDED);
        assert_eq!(ledger, before);
        apply_external_lane_release(&genesis, &mut ledger, lock(1, lower, "holder"), 10, caps)
            .expect("release at the lowered cap");

        // Raised to 400 bps at height 150: the lowered cap holds until 850.
        let caps = amended_caps(&genesis, &[(50, 10), (400, 150)]);
        let raised = lane.window_cap_atoms_for_bps(400);
        let before = ledger.clone();
        let (code, _) = apply_external_lane_release(
            &genesis,
            &mut ledger,
            lock(2, lower + 1, "holder"),
            849,
            caps,
        )
        .unwrap_err();
        assert_eq!(code, EXTERNAL_LANE_WINDOW_CAP_EXCEEDED);
        assert_eq!(ledger, before);
        apply_external_lane_release(&genesis, &mut ledger, lock(2, raised, "holder"), 850, caps)
            .expect("release at the raised cap");
    }

    #[test]
    fn external_lane_release_cap_of_zero_refuses_every_release() {
        let genesis = lane_genesis();
        let mut ledger = lane_ledger(&genesis);
        let caps = amended_caps(&genesis, &[(0, 1)]);
        let before = ledger.clone();
        for (nonce, amount, height) in [(1, ACCOUNT_RESERVE, 1), (2, 1, 500), (3, 1, 100_000)] {
            let (code, _) = apply_external_lane_release(
                &genesis,
                &mut ledger,
                lock(nonce, amount, "holder"),
                height,
                caps,
            )
            .unwrap_err();
            assert_eq!(code, EXTERNAL_LANE_WINDOW_CAP_EXCEEDED);
        }
        assert_eq!(ledger, before);
        assert_eq!(live_native(&ledger), live_native(&before));
    }

    fn export_genesis() -> Genesis {
        let mut genesis = lane_genesis();
        genesis.external_lanes.as_mut().expect("lanes")[0]
            .policy
            .exports_enabled = true;
        genesis
    }

    #[test]
    fn signed_external_lane_export_uses_the_account_profile() {
        use crate::tests::*;
        use postfiat_types::AssetTransactionOperation;
        let g = export_genesis();
        let mut state = lane_ledger(&g);
        let key = postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[31; 32]);
        let address = fixture_address(&key.public_key);
        state.accounts[0] = fixture_account(
            &address,
            state.accounts[0].balance,
            Some(fixture_public(&key)),
        );
        apply_external_lane_release(
            &g,
            &mut state,
            lock(1, ACCOUNT_RESERVE + 1000, &address),
            10,
            ExternalLaneReleaseCaps::genesis(),
        )
        .unwrap();
        let operation = AssetTransactionOperation::ExternalLaneExportV1(export_op(&address, 100));
        let tx = signed_asset_transaction_with_minimum_fee(
            &g,
            &state,
            &key,
            operation.transaction_kind(),
            1,
            operation,
        );
        let rules = crate::AssetExecutionCompatibility::strict()
            .with_external_lane_release_caps(ExternalLaneReleaseCaps::genesis())
            .with_external_lane_export_root_activation_height(Some(0));
        let receipt = execute_asset_transaction_with_compatibility(&g, &mut state, &tx, 11, rules);
        assert!(receipt.accepted, "{receipt:?}");
    }

    fn export_op(sender: &str, amount_atoms: u64) -> ExternalLaneExportOperationV1 {
        ExternalLaneExportOperationV1 {
            sender: sender.to_string(),
            lane_id: LANE_ID.to_string(),
            amount_atoms,
            base_recipient: format!("0x{}", "2c".repeat(20)),
        }
    }

    /// A release then exports: the sender is debited, the lane takes the
    /// atoms back, and accounts + lanes' remainder is unchanged.
    #[test]
    fn external_lane_export_debits_the_sender_and_returns_atoms_to_the_lane() {
        let genesis = export_genesis();
        let mut ledger = lane_ledger(&genesis);
        let supply = live_native(&ledger);
        let amount = ACCOUNT_RESERVE + 1_000;
        apply_external_lane_release(
            &genesis,
            &mut ledger,
            lock(1, amount, "holder"),
            10,
            ExternalLaneReleaseCaps::genesis(),
        )
        .expect("release");
        let caps = ExternalLaneReleaseCaps::genesis();
        let faucet = ledger.account("faucet").expect("faucet").balance;
        apply_external_lane_export(
            &genesis,
            &mut ledger,
            &export_op("faucet", 600),
            "faucet",
            "tx-a".to_string(),
            11,
            caps,
        )
        .expect("export");
        assert_eq!(
            ledger.account("faucet").expect("faucet").balance,
            faucet - 600
        );
        let lane = &ledger.external_lanes[0];
        assert_eq!((lane.exported_atoms, lane.next_export_nonce), (600, 1));
        assert_eq!(lane.exports[0].tx_id, "tx-a");
        assert_eq!(live_native(&ledger), supply);
        // One atom above released - exported, then exactly it.
        let before = ledger.clone();
        let (code, _) = apply_external_lane_export(
            &genesis,
            &mut ledger,
            &export_op("faucet", amount - 599),
            "faucet",
            "tx-b".to_string(),
            12,
            caps,
        )
        .unwrap_err();
        assert_eq!(code, postfiat_types::EXTERNAL_LANE_EXPORT_ABOVE_RELEASED);
        assert_eq!(ledger, before);
        apply_external_lane_export(
            &genesis,
            &mut ledger,
            &export_op("faucet", amount - 600),
            "faucet",
            "tx-b".to_string(),
            12,
            caps,
        )
        .expect("export of exactly released - exported");
        assert_eq!(
            ledger.external_lanes[0]
                .remainder_atoms()
                .expect("remainder"),
            RESERVED / 2
        );
        assert_eq!(live_native(&ledger), supply);
    }

    #[test]
    fn external_lane_export_refuses_balance_and_reserve_shortfalls_without_mutation() {
        let genesis = export_genesis();
        let mut ledger = lane_ledger(&genesis);
        apply_external_lane_release(
            &genesis,
            &mut ledger,
            lock(1, ACCOUNT_RESERVE + 10_000, "holder"),
            10,
            ExternalLaneReleaseCaps::genesis(),
        )
        .expect("release");
        let before = ledger.clone();
        let caps = ExternalLaneReleaseCaps::genesis();
        // Within released - exported, but above what the sender holds.
        let (code, _) = apply_external_lane_export(
            &genesis,
            &mut ledger,
            &export_op("pftl-empty", 1),
            "pftl-empty",
            "tx".to_string(),
            11,
            caps,
        )
        .unwrap_err();
        assert_eq!(code, "insufficient_funds");
        let (code, _) = apply_external_lane_export(
            &genesis,
            &mut ledger,
            &export_op("holder", 10_001),
            "holder",
            "tx".to_string(),
            11,
            caps,
        )
        .unwrap_err();
        assert_eq!(code, "below_account_reserve");
        assert_eq!(ledger, before);
        apply_external_lane_export(
            &genesis,
            &mut ledger,
            &export_op("holder", 10_000),
            "holder",
            "tx".to_string(),
            11,
            caps,
        )
        .expect("export down to the reserve");
    }

    /// The governed zero cap halts exports after the lane and lock-address
    /// checks and before any counter: nothing changes.
    #[test]
    fn external_lane_export_freeze_is_independent_of_ingress() {
        let mut genesis = export_genesis();
        let mut policy = postfiat_types::BaseSettlement {
            registry: [7; 20],
            finalized_receipts_roots: vec![],
            beacon: None,
            export_freeze_height: None,
        };
        policy.export_freeze_height = Some(12);
        genesis.external_lanes.as_mut().unwrap()[0]
            .policy
            .settlement = Some(policy);
        let mut ledger = lane_ledger(&genesis);
        apply_external_lane_release(
            &genesis,
            &mut ledger,
            lock(1, 1000, "holder"),
            10,
            ExternalLaneReleaseCaps::genesis(),
        )
        .unwrap();
        apply_external_lane_export(
            &genesis,
            &mut ledger,
            &export_op("faucet", 1),
            "faucet",
            "tx".into(),
            11,
            amended_caps(&genesis, &[(0, 11)]),
        )
        .unwrap();
        let before = ledger.clone();
        assert_eq!(
            apply_external_lane_export(
                &genesis,
                &mut ledger,
                &export_op("faucet", 1),
                "faucet",
                "tx".into(),
                12,
                ExternalLaneReleaseCaps::genesis()
            )
            .unwrap_err()
            .0,
            EXTERNAL_LANE_EXPORT_HALTED
        );
        assert_eq!(ledger, before);
    }

    #[test]
    fn external_lane_export_is_halted_by_a_zero_active_cap() {
        let genesis = export_genesis();
        let mut ledger = lane_ledger(&genesis);
        apply_external_lane_release(
            &genesis,
            &mut ledger,
            lock(1, ACCOUNT_RESERVE + 1_000, "holder"),
            10,
            ExternalLaneReleaseCaps::genesis(),
        )
        .expect("release");
        let caps = amended_caps(&genesis, &[(0, 11)]);
        let before = ledger.clone();
        let (code, _) = apply_external_lane_export(
            &genesis,
            &mut ledger,
            &export_op("faucet", 1),
            "faucet",
            "tx".to_string(),
            11,
            caps,
        )
        .unwrap_err();
        assert_eq!(code, postfiat_types::EXTERNAL_LANE_EXPORT_HALTED);
        let mut to_lock = export_op("faucet", 1);
        to_lock.base_recipient = format!("0x{}", "1a".repeat(20));
        let (code, _) = apply_external_lane_export(
            &genesis,
            &mut ledger,
            &to_lock,
            &to_lock.sender,
            "tx".to_string(),
            11,
            caps,
        )
        .unwrap_err();
        assert_eq!(code, EXTERNAL_LANE_EXPORT_RECIPIENT_IS_LOCK);
        assert_eq!(ledger, before);
        let mut to_token = export_op("faucet", 1);
        to_token.base_recipient = format!("0x{}", "2b".repeat(20));
        let (code, _) = apply_external_lane_export(
            &genesis,
            &mut ledger,
            &to_token,
            &to_token.sender,
            "tx".to_string(),
            11,
            caps,
        )
        .unwrap_err();
        assert_eq!(code, EXTERNAL_LANE_EXPORT_RECIPIENT_IS_TOKEN);
        assert_eq!(ledger, before);
        // Under the genesis cap the same export is applied.
        apply_external_lane_export(
            &genesis,
            &mut ledger,
            &export_op("faucet", 1),
            "faucet",
            "tx".to_string(),
            11,
            ExternalLaneReleaseCaps::genesis(),
        )
        .expect("export without the halt");
    }

    /// A sender other than the transaction source: refused as not supported
    /// while the switch is off, as `sender_mismatch` once it is on.
    #[test]
    fn external_lane_export_sender_mismatch_is_checked_after_the_switch() {
        for (genesis, code) in [
            (lane_genesis(), EXTERNAL_LANE_EXPORT_NOT_SUPPORTED),
            (export_genesis(), "sender_mismatch"),
        ] {
            let mut ledger = lane_ledger(&genesis);
            let before = ledger.clone();
            let (refused, _) = apply_external_lane_export(
                &genesis,
                &mut ledger,
                &export_op("faucet", 1),
                "holder",
                "tx".to_string(),
                11,
                ExternalLaneReleaseCaps::genesis(),
            )
            .unwrap_err();
            assert_eq!(refused, code);
            assert_eq!(ledger, before);
        }
    }

    #[test]
    fn external_lane_export_without_the_switch_is_not_supported() {
        let genesis = lane_genesis();
        let mut ledger = lane_ledger(&genesis);
        apply_external_lane_release(
            &genesis,
            &mut ledger,
            lock(1, ACCOUNT_RESERVE + 1_000, "holder"),
            10,
            ExternalLaneReleaseCaps::genesis(),
        )
        .expect("release");
        let before = ledger.clone();
        let (code, _) = apply_external_lane_export(
            &genesis,
            &mut ledger,
            &export_op("faucet", 1),
            "faucet",
            "tx".to_string(),
            11,
            ExternalLaneReleaseCaps::genesis(),
        )
        .unwrap_err();
        assert_eq!(code, EXTERNAL_LANE_EXPORT_NOT_SUPPORTED);
        assert_eq!(ledger, before);
    }

    #[test]
    fn external_lane_release_below_reserve_for_new_account_is_refused() {
        let genesis = lane_genesis();
        let mut ledger = lane_ledger(&genesis);
        let before = ledger.clone();
        let small = ACCOUNT_RESERVE - 1;
        let (code, _) = apply_external_lane_release(
            &genesis,
            &mut ledger,
            lock(1, small, "fresh"),
            1,
            ExternalLaneReleaseCaps::genesis(),
        )
        .unwrap_err();
        assert_eq!(code, "below_account_reserve");
        assert_eq!(ledger, before, "the nonce stays unused");

        // The same amount to an existing funded account is released.
        ledger.ensure_account("funded").balance = ACCOUNT_RESERVE;
        ledger.accounts[0].balance -= ACCOUNT_RESERVE;
        apply_external_lane_release(
            &genesis,
            &mut ledger,
            lock(2, small, "funded"),
            1,
            ExternalLaneReleaseCaps::genesis(),
        )
        .expect("release below the reserve to a funded account");
        assert_eq!(
            ledger.account("funded").expect("funded").balance,
            ACCOUNT_RESERVE + small
        );

        // Once the fresh account exists, the refused Lock is retried and passes.
        ledger.ensure_account("fresh").balance = ACCOUNT_RESERVE;
        ledger.accounts[0].balance -= ACCOUNT_RESERVE;
        apply_external_lane_release(
            &genesis,
            &mut ledger,
            lock(1, small, "fresh"),
            2,
            ExternalLaneReleaseCaps::genesis(),
        )
        .expect("retry after the account exists");
        ledger.external_lanes[0]
            .validate_against_genesis(&genesis.external_lanes()[0])
            .expect("recorded releases");
    }

    /// The dry run the export command and the fee quote use reaches every
    /// deterministic lane refusal: above released - exported and an
    /// exhausted export nonce (the records ceiling is 1,000,000 stored
    /// packets; `check_export_within` pins it with a small ceiling in the
    /// type tests). A dry run writes nothing; an export that fits reaches
    /// the governed-caps gate under bare caps and passes under governed caps.
    #[test]
    fn external_lane_export_dry_run_returns_the_lane_refusals_without_writing() {
        let genesis = export_genesis();
        let mut ledger = lane_ledger(&genesis);
        apply_external_lane_release(
            &genesis,
            &mut ledger,
            lock(1, ACCOUNT_RESERVE + 1_000, "holder"),
            10,
            ExternalLaneReleaseCaps::genesis(),
        )
        .expect("release");
        let governed = crate::AssetExecutionCompatibility::strict()
            .with_external_lane_release_caps(ExternalLaneReleaseCaps::genesis())
            .with_external_lane_export_root_activation_height(Some(0));
        let next_sequence = ledger.account("faucet").expect("faucet").sequence + 1;
        let dry_run_at = |ledger: &LedgerState, amount, compatibility, sequence| {
            dry_run_external_lane_export(
                &genesis,
                ledger,
                &export_op("faucet", amount),
                "faucet",
                sequence,
                22,
                11,
                compatibility,
            )
        };
        let dry_run = |ledger: &LedgerState, amount, compatibility| {
            dry_run_at(ledger, amount, compatibility, next_sequence)
        };
        let before = ledger.clone();
        dry_run(&ledger, ACCOUNT_RESERVE + 1_000, governed).expect("fits");
        // A quote sequence past the ledger's next one (a pending entry of a
        // later family holds it) is refused first, as execution refuses it.
        for (amount, sequence) in [
            (ACCOUNT_RESERVE + 1_000, next_sequence + 1),
            (ACCOUNT_RESERVE + 1_001, next_sequence + 1),
            (1, next_sequence - 1),
        ] {
            let (code, message) = dry_run_at(&ledger, amount, governed, sequence).unwrap_err();
            assert_eq!(code, "bad_sequence", "{message}");
            assert_eq!(
                message.contains("runs after asset transactions"),
                sequence > next_sequence,
                "{message}"
            );
        }
        let (code, _) = dry_run(
            &ledger,
            1,
            crate::AssetExecutionCompatibility::strict()
                .with_external_lane_export_root_activation_height(Some(0)),
        )
        .unwrap_err();
        assert_eq!(code, EXTERNAL_LANE_EXPORT_NEEDS_GOVERNED_CAPS);
        let (code, _) = dry_run(&ledger, ACCOUNT_RESERVE + 1_001, governed).unwrap_err();
        assert_eq!(code, postfiat_types::EXTERNAL_LANE_EXPORT_ABOVE_RELEASED);
        ledger.external_lanes[0].next_export_nonce = u64::MAX;
        let exhausted = ledger.clone();
        let (code, _) = dry_run(&ledger, 1, governed).unwrap_err();
        assert_eq!(code, postfiat_types::EXTERNAL_LANE_EXPORT_NONCE_EXHAUSTED);
        assert_eq!(ledger, exhausted);
        ledger.external_lanes[0].next_export_nonce = 0;
        assert_eq!(ledger, before);
    }
}

#[cfg(test)]
mod proof_tests {
    use super::tests::{lane_genesis, lane_ledger, LANE_ID};
    use super::*;
    use postfiat_crypto_provider::{
        ml_dsa_65_keygen_from_seed,
        signature::{self, SignatureKeyPair},
    };
    use postfiat_types::{
        EthereumCheckpointCertificateV1, EthereumCheckpointVoteV1, EthereumFinalizedCheckpointV1,
        EthereumReceiptProofV1, FastSwapCommitteeDomainV1, FastSwapValidatorV1,
        ETHEREUM_CHECKPOINT_SCHEMA_V1, ETHEREUM_CHECKPOINT_VOTE_CONTEXT_V1,
        FASTSWAP_SCHEMA_VERSION_V1,
    };

    const LOCK: [u8; 20] = [0x1a; 20];
    const RECIPIENT: &str = "pfrecipient00000000000000000000000001";

    struct Fixture {
        genesis: Genesis,
        ledger: LedgerState,
        keys: Vec<SignatureKeyPair>,
        committee: FastSwapCommitteeV1,
    }

    fn committee_key(seed: u8) -> SignatureKeyPair {
        let scheme = if crate::tests::root_fixture_enabled() {
            postfiat_types::validator_profile::ACTIVE
        } else {
            signature::SignatureScheme::MlDsa65
        };
        signature::keygen_from_seed(scheme, &[seed; 32]).unwrap()
    }
    mod l1 {
        include!("../test_support/base_finality.rs");
    }
    fn fixture_on(chain_id: u64) -> Fixture {
        let keys: Vec<_> = (0..6_u8).map(|index| committee_key(0x71 + index)).collect();
        let mut committee = FastSwapCommitteeV1 {
            domain: FastSwapCommitteeDomainV1 {
                chain: genesis_chain_domain(&lane_genesis()).expect("domain"),
                fastswap_schema_version: if crate::tests::root_fixture_enabled() {
                    2
                } else {
                    FASTSWAP_SCHEMA_VERSION_V1
                },
                committee_epoch: 2,
                committee_root: postfiat_types::FastSwapCommitteeRootV1::ZERO,
                validator_count: 6,
                quorum: 5,
            },
            validators: keys
                .iter()
                .enumerate()
                .map(|(index, key)| FastSwapValidatorV1 {
                    validator_id: format!("validator-{index}"),
                    public_key: key.public_key.clone(),
                })
                .collect(),
        };
        committee.domain.committee_root = committee.computed_root().expect("root");
        let mut genesis = lane_genesis();
        let lane = &mut genesis.external_lanes.as_mut().expect("lanes")[0];
        lane.policy.chain_id = chain_id;
        let roots = [
            (RECIPIENT.to_string(), 1000),
            (
                crate::tests::fixture_address(&keys[0].public_key),
                crate::ACCOUNT_RESERVE + 100,
            ),
        ]
        .into_iter()
        .map(|(recipient, amount)| {
            l1::seal(
                chain_id,
                500,
                locked_receipt(LOCK, 7, &recipient, amount).0,
                604800,
            )
            .l1_receipts_root
        })
        .collect();
        lane.policy.settlement = Some(l1::config(roots));
        lane.policy.committee_root =
            format!("0x{}", bytes_to_hex(&committee.domain.committee_root.0));
        super::tests::register_for_fixture(&mut genesis);
        committee.domain.chain = genesis_chain_domain(&genesis).expect("domain");
        let mut ledger = lane_ledger(&genesis);
        ledger.fastswap_committees.push(committee.clone());
        Fixture {
            genesis,
            ledger,
            keys,
            committee,
        }
    }

    fn rlp_bytes(bytes: &[u8]) -> Vec<u8> {
        if bytes.len() == 1 && bytes[0] <= 0x7f {
            return bytes.to_vec();
        }
        rlp_prefixed(0x80, bytes)
    }

    fn rlp_list(items: &[Vec<u8>]) -> Vec<u8> {
        rlp_prefixed(0xc0, &items.concat())
    }

    fn rlp_prefixed(base: u8, payload: &[u8]) -> Vec<u8> {
        let mut encoded = if payload.len() < 56 {
            vec![base + payload.len() as u8]
        } else {
            let length = payload.len().to_be_bytes();
            let first = length.iter().position(|byte| *byte != 0).unwrap_or(7);
            let mut prefix = vec![base + 55 + (8 - first) as u8];
            prefix.extend_from_slice(&length[first..]);
            prefix
        };
        encoded.extend_from_slice(payload);
        encoded
    }

    fn word_u64(value: u64) -> [u8; 32] {
        let mut word = [0_u8; 32];
        word[24..].copy_from_slice(&value.to_be_bytes());
        word
    }

    /// One receipt whose one log is `Locked(nonce, holder, keccak(recipient),
    /// recipient, amount)` emitted by `emitter`.
    fn locked_receipt(
        emitter: [u8; 20],
        nonce: u64,
        recipient: &str,
        amount: u64,
    ) -> ([u8; 32], EthereumReceiptProofV1) {
        let mut holder = [0_u8; 32];
        holder[12..].copy_from_slice(&[0x11; 20]);
        let topics = [
            ethereum_keccak256(b"Locked(uint64,address,bytes32,bytes,uint64)"),
            word_u64(nonce),
            holder,
            ethereum_keccak256(recipient.as_bytes()),
        ];
        let mut data = word_u64(0x40).to_vec();
        data.extend_from_slice(&word_u64(amount));
        data.extend_from_slice(&word_u64(recipient.len() as u64));
        data.extend_from_slice(recipient.as_bytes());
        data.resize(data.len().div_ceil(32) * 32, 0);
        let log = rlp_list(&[
            rlp_bytes(&emitter),
            rlp_list(
                &topics
                    .iter()
                    .map(|topic| rlp_bytes(topic))
                    .collect::<Vec<_>>(),
            ),
            rlp_bytes(&data),
        ]);
        let receipt = rlp_list(&[
            rlp_bytes(&[1]),
            rlp_bytes(&[1]),
            rlp_bytes(&[0; 256]),
            rlp_list(&[log]),
        ]);
        let leaf = rlp_list(&[rlp_bytes(&[0x20, 0x80]), rlp_bytes(&receipt)]);
        (
            ethereum_keccak256(&leaf),
            EthereumReceiptProofV1 {
                transaction_index: 0,
                receipt_rlp: receipt,
                proof_nodes_rlp: vec![leaf],
            },
        )
    }

    fn checkpoint(fx: &Fixture, receipts_root: [u8; 32]) -> EthereumFinalizedCheckpointV1 {
        let lane = &fx.genesis.external_lanes()[0];
        EthereumFinalizedCheckpointV1 {
            schema_version: ETHEREUM_CHECKPOINT_SCHEMA_V1,
            pftl_domain: fx.committee.domain.chain.clone(),
            route_id: LANE_ID.to_string(),
            route_config_digest: FastSwapOpaqueHashV1(lane.route_config_digest().expect("digest")),
            ethereum_chain_id: lane.policy.chain_id,
            block_number: 500,
            block_hash: ethereum_keccak256(
                &l1::seal(lane.policy.chain_id, 500, receipts_root, 604800).output_header,
            ),
            receipts_root,
            observed_head_number: 600,
            minimum_confirmations: 64,
            authority_epoch: 2,
            committee_root: fx.committee.domain.committee_root,
            handoff_controller: LOCK,
            wrapped_navcoin_token: [0x2b; 20],
            handoff_controller_code_hash: [0x4d; 32],
            wrapped_navcoin_code_hash: [0x3c; 32],
        }
    }

    fn certify(
        fx: &Fixture,
        checkpoint: EthereumFinalizedCheckpointV1,
        signers: usize,
    ) -> EthereumCheckpointCertificateV1 {
        let votes = fx
            .keys
            .iter()
            .enumerate()
            .take(signers)
            .map(|(index, key)| {
                let mut vote = EthereumCheckpointVoteV1 {
                    validator_id: format!("validator-{index}"),
                    signature: Vec::new(),
                };
                vote.signature = signature::sign_with_seed(
                    key.scheme,
                    &key.private_key,
                    ETHEREUM_CHECKPOINT_VOTE_CONTEXT_V1,
                    &vote.signing_bytes(&checkpoint).expect("vote bytes"),
                    &[0xb0 + index as u8; 32],
                )
                .expect("vote signature");
                vote
            })
            .collect();
        EthereumCheckpointCertificateV1 { checkpoint, votes }
    }

    fn proof_with(
        fx: &Fixture,
        emitter: [u8; 20],
        nonce: u64,
        amount: u64,
        edit: impl FnOnce(&mut EthereumFinalizedCheckpointV1),
        signers: usize,
    ) -> EthereumExternalEventProofV1 {
        let (root, receipt_proof) = locked_receipt(emitter, nonce, RECIPIENT, amount);
        let mut checkpoint = checkpoint(fx, root);
        edit(&mut checkpoint);
        EthereumExternalEventProofV1 {
            inbound: None,
            checkpoint_certificate: certify(fx, checkpoint, signers),
            receipt_proof,
            log_index: 0,
        }
    }

    fn proof(fx: &Fixture) -> EthereumExternalEventProofV1 {
        proof_with(fx, LOCK, 7, 1_000, |_| {}, 5)
    }

    fn claim(fx: &Fixture) -> ExternalLockClaim<'_> {
        let policy = &fx.genesis.external_lanes()[0].policy;
        ExternalLockClaim {
            lane_id: LANE_ID,
            source_chain_id: policy.chain_id,
            lock_contract_address: &policy.lock_contract_address,
            lock_nonce: 7,
            amount_atoms: 1_000,
            recipient: RECIPIENT,
        }
    }

    fn refusal(
        fx: &Fixture,
        claim: &ExternalLockClaim<'_>,
        proof: &EthereumExternalEventProofV1,
    ) -> (&'static str, String) {
        verify_external_lane_lock(
            &fx.genesis,
            &fx.ledger,
            claim,
            proof,
            ExternalLaneCommitteeSelector::Genesis,
        )
        .unwrap_err()
    }

    #[test]
    fn external_lane_l1_seal_rejects_depth_only_forgery_and_early_games() {
        let fx = fixture_on(8453);
        let mut op = release_operation(&fx, proof(&fx));
        let mut policy = fx.genesis.external_lanes()[0].policy.clone();
        let witness = op.finality.take().unwrap();
        assert!(crate::base_finality::verify(&policy, &op).is_err());
        let early = l1::seal(
            8453,
            500,
            op.proof.checkpoint_certificate.checkpoint.receipts_root,
            604799,
        );
        policy
            .settlement
            .as_mut()
            .unwrap()
            .finalized_receipts_roots
            .push(early.l1_receipts_root);
        op.finality = Some(early);
        assert_eq!(
            crate::base_finality::verify(&policy, &op),
            Err("unresolved challenge window")
        );
        op.finality = Some(witness);
        crate::base_finality::verify(&policy, &op).unwrap();
        op.proof.checkpoint_certificate.checkpoint.receipts_root[0] ^= 1;
        assert!(crate::base_finality::verify(&policy, &op).is_err());
        op.finality.as_mut().unwrap().l1_receipts_root[0] ^= 1;
        assert_eq!(
            crate::base_finality::verify(&policy, &op),
            Err("untrusted L1 receipts root")
        );
    }

    #[test]
    fn inbound_sunset_rejects_valid_committee_only_proofs() {
        for chain in [1, 8453] {
            let fx = fixture_on(8453);
            let mut g = fx.genesis.clone();
            g.inbound_proof_height = Some(50);
            let p = proof_with(&fx, LOCK, 7, 1000, |c| c.ethereum_chain_id = chain, 5);
            assert!(crate::ethereum_beacon::require_inbound(&g, 49, Some(&p)).is_ok());
            assert!(crate::ethereum_beacon::require_inbound(&g, 50, Some(&p)).is_err());
        }
    }

    #[test]
    fn external_lane_lock_proof_of_either_base_source_verifies() {
        for chain_id in [8453, 84_532] {
            let fx = fixture_on(chain_id);
            let verified = verify_external_lane_lock(
                &fx.genesis,
                &fx.ledger,
                &claim(&fx),
                &proof(&fx),
                ExternalLaneCommitteeSelector::Genesis,
            )
            .expect("quorum checkpoint of a Base Lock");
            assert_eq!(verified.source_chain_id, chain_id);
            assert_eq!(verified.lock_nonce, 7);
            assert_eq!(verified.source_block_number, 500);
            assert_eq!(
                verified.source_block_hash,
                format!(
                    "0x{}",
                    bytes_to_hex(&proof(&fx).checkpoint_certificate.checkpoint.block_hash)
                )
            );
            let mut ledger = fx.ledger.clone();
            apply_external_lane_release(
                &fx.genesis,
                &mut ledger,
                verified,
                3,
                ExternalLaneReleaseCaps::genesis(),
            )
            .expect("release");
            assert_eq!(ledger.account(RECIPIENT).expect("recipient").balance, 1_000);
        }
    }

    #[test]
    fn external_lane_release_rejects_wrong_chain_contract_or_token() {
        let fx = fixture_on(8453);
        let mut foreign = claim(&fx);
        foreign.source_chain_id = 84_532;
        assert_eq!(
            refusal(&fx, &foreign, &proof(&fx)).0,
            EXTERNAL_LANE_SOURCE_MISMATCH
        );
        let edits: [fn(&mut EthereumFinalizedCheckpointV1); 7] = [
            |c| c.ethereum_chain_id = 84_532,
            |c| c.route_id = "other-lane".to_string(),
            |c| c.route_config_digest = FastSwapOpaqueHashV1([9; 48]),
            |c| c.handoff_controller = [0x99; 20],
            |c| c.wrapped_navcoin_token = [0x99; 20],
            |c| c.handoff_controller_code_hash = [0x99; 32],
            |c| c.minimum_confirmations = 63,
        ];
        for edit in edits {
            let proof = proof_with(&fx, LOCK, 7, 1_000, edit, 5);
            assert_eq!(
                refusal(&fx, &claim(&fx), &proof).0,
                EXTERNAL_LANE_CHECKPOINT_MISMATCH
            );
        }
        // A Locked event emitted by another contract under a valid checkpoint.
        let proof = proof_with(&fx, [0x99; 20], 7, 1_000, |_| {}, 5);
        let (code, message) = refusal(&fx, &claim(&fx), &proof);
        assert_eq!(code, EXTERNAL_LANE_PROOF_INVALID);
        assert!(
            message.contains("ethereum_event_emitter_mismatch"),
            "{message}"
        );
    }

    #[test]
    fn external_lane_release_requires_the_attested_confirmation_distance() {
        let fx = fixture_on(8453);
        // Head exactly `confirmation_depth` (64) past the Lock's block.
        let distant = proof_with(&fx, LOCK, 7, 1_000, |c| c.observed_head_number = 564, 5);
        verify_external_lane_lock(
            &fx.genesis,
            &fx.ledger,
            &claim(&fx),
            &distant,
            ExternalLaneCommitteeSelector::Genesis,
        )
        .expect("a checkpoint with the policy's distance");
        // The depth is echoed but the head is at, one short of, or below the block.
        for head in [500, 563, 499] {
            let mut at_head = proof(&fx);
            at_head
                .checkpoint_certificate
                .checkpoint
                .observed_head_number = head;
            let (code, message) = refusal(&fx, &claim(&fx), &at_head);
            assert_eq!(code, EXTERNAL_LANE_CHECKPOINT_MISMATCH, "{message}");
            assert!(message.contains("confirmations"), "{message}");
        }
    }

    #[test]
    fn external_lane_release_rejects_checkpoint_below_quorum() {
        let fx = fixture_on(8453);
        let proof = proof_with(&fx, LOCK, 7, 1_000, |_| {}, 4);
        let (code, message) = refusal(&fx, &claim(&fx), &proof);
        assert_eq!(code, EXTERNAL_LANE_PROOF_INVALID);
        assert!(message.contains("BelowQuorum"), "{message}");
    }

    #[test]
    fn external_lane_release_rejects_committee_the_policy_does_not_name() {
        let mut fx = fixture_on(8453);
        fx.ledger.fastswap_committees[0].domain.committee_epoch = 3;
        assert_eq!(
            refusal(&fx, &claim(&fx), &proof(&fx)).0,
            EXTERNAL_LANE_COMMITTEE_MISSING
        );
    }

    #[test]
    fn external_lane_release_rejects_claim_that_differs_from_the_lock() {
        let fx = fixture_on(8453);
        let proof = proof(&fx);
        let mut amount = claim(&fx);
        amount.amount_atoms = 1_001;
        let mut nonce = claim(&fx);
        nonce.lock_nonce = 8;
        let mut recipient = claim(&fx);
        recipient.recipient = "pfrecipient00000000000000000000000002";
        for claim in [amount, nonce, recipient] {
            assert_eq!(refusal(&fx, &claim, &proof).0, EXTERNAL_LANE_LOCK_MISMATCH);
        }
    }

    #[test]
    fn signed_external_lane_release_uses_the_account_profile() {
        use crate::tests::*;
        use postfiat_types::AssetTransactionOperation;
        let mut fx = fixture_on(8453);
        let key = ml_dsa_65_keygen_from_seed(&[32; 32]);
        let address = fixture_address(&key.public_key);
        fx.ledger.accounts[0] = fixture_account(
            &address,
            fx.ledger.accounts[0].balance,
            Some(fixture_public(&key)),
        );
        let recipient = fixture_address(&fx.keys[0].public_key);
        let amount = crate::ACCOUNT_RESERVE + 100;
        let (root, receipt_proof) = locked_receipt(LOCK, 7, &recipient, amount);
        let proof = EthereumExternalEventProofV1 {
            inbound: None,
            checkpoint_certificate: certify(&fx, checkpoint(&fx, root), 5),
            receipt_proof,
            log_index: 0,
        };
        let mut release = release_operation(&fx, proof);
        release.submitter = address;
        release.recipient = recipient;
        release.amount_atoms = amount;
        let op = AssetTransactionOperation::ExternalLaneReleaseV1(release);
        let tx = signed_asset_transaction_with_minimum_fee(
            &fx.genesis,
            &fx.ledger,
            &key,
            op.transaction_kind(),
            1,
            op,
        );
        let rules = crate::AssetExecutionCompatibility::strict()
            .with_external_lane_release_caps(ExternalLaneReleaseCaps::genesis())
            .with_external_lane_committees(ExternalLaneCommittees::genesis());
        let result = execute_asset_transaction_with_compatibility(
            &fx.genesis,
            &mut fx.ledger,
            &tx,
            11,
            rules,
        );
        assert!(result.accepted, "{result:?}");
    }

    fn release_operation(
        fx: &Fixture,
        proof: EthereumExternalEventProofV1,
    ) -> ExternalLaneReleaseOperationV1 {
        let policy = &fx.genesis.external_lanes()[0].policy;
        ExternalLaneReleaseOperationV1 {
            finality: Some(l1::seal(
                policy.chain_id,
                500,
                proof.checkpoint_certificate.checkpoint.receipts_root,
                604800,
            )),
            submitter: "faucet".to_string(),
            lane_id: LANE_ID.to_string(),
            source_chain_id: policy.chain_id,
            lock_contract_address: policy.lock_contract_address.clone(),
            lock_nonce: 7,
            amount_atoms: 1_000,
            recipient: RECIPIENT.to_string(),
            proof,
        }
    }

    /// The lane fixture with a committee move to epoch 3 committed at
    /// height 10: the ledger with the new committee registered, the governed
    /// committees, and the same Lock proven by the old and the new committee.
    fn committee_move_fixture() -> (
        Fixture,
        LedgerState,
        ExternalLaneCommittees,
        EthereumExternalEventProofV1,
        EthereumExternalEventProofV1,
    ) {
        let fx = fixture_on(8453);
        // Epoch 3: the same members with new keys, registered on the ledger.
        let keys: Vec<_> = (0..6_u8).map(|index| committee_key(0x61 + index)).collect();
        let mut committee = fx.committee.clone();
        committee.domain.committee_epoch = 3;
        for (validator, key) in committee.validators.iter_mut().zip(&keys) {
            validator.public_key = key.public_key.clone();
        }
        committee.domain.committee_root = committee.computed_root().expect("root");
        let mut ledger = fx.ledger.clone();
        ledger.fastswap_committees.push(committee.clone());
        let binding = postfiat_types::external_lane_committee_binding(
            LANE_ID,
            3,
            &committee.domain.committee_root.0,
        );
        let committees =
            ExternalLaneCommittees::from_amendments(fx.genesis.external_lanes(), |_| {
                vec![postfiat_types::ExternalLaneCommitteeAmendment {
                    amendment_id: "move".to_string(),
                    committee_epoch: 3,
                    binding: binding.clone(),
                    committed_height: 10,
                }]
            });
        let moved = Fixture {
            genesis: fx.genesis.clone(),
            ledger: ledger.clone(),
            keys,
            committee,
        };
        let old = proof(&fx);
        let new = proof_with(
            &moved,
            LOCK,
            7,
            1_000,
            |checkpoint| checkpoint.authority_epoch = 3,
            5,
        );
        (fx, ledger, committees, old, new)
    }

    /// `execute_external_lane_release` under `compatibility`, as the asset
    /// dispatch calls it.
    fn release_under(
        fx: &Fixture,
        ledger: &mut LedgerState,
        proof: &EthereumExternalEventProofV1,
        height: u64,
        compatibility: crate::AssetExecutionCompatibility,
    ) -> Result<(), ExecutionError> {
        execute_external_lane_release(
            &fx.genesis,
            ledger,
            &release_operation(fx, proof.clone()),
            height,
            compatibility.external_lane_release_caps,
            compatibility.external_lane_committees,
            compatibility.external_lane_governed,
        )
    }

    #[test]
    fn external_lane_release_after_a_committee_move_needs_the_new_committee() {
        let (fx, mut ledger, committees, old, new) = committee_move_fixture();
        // The same Base block, attested by the new committee.
        assert_eq!(
            (
                new.checkpoint_certificate.checkpoint.block_number,
                new.checkpoint_certificate.checkpoint.block_hash
            ),
            (
                old.checkpoint_certificate.checkpoint.block_number,
                old.checkpoint_certificate.checkpoint.block_hash
            )
        );
        let release =
            |ledger: &mut LedgerState, proof: &EthereumExternalEventProofV1, height: u64| {
                execute_external_lane_release(
                    &fx.genesis,
                    ledger,
                    &release_operation(&fx, proof.clone()),
                    height,
                    ExternalLaneReleaseCaps::genesis(),
                    committees,
                    crate::ExternalLaneGovernedInputs {
                        caps: true,
                        committees: true,
                    },
                )
            };
        // Up to the move's block the old committee holds and the new one is refused.
        assert_eq!(
            release(&mut ledger.clone(), &new, 10).unwrap_err().0,
            EXTERNAL_LANE_COMMITTEE_INACTIVE
        );
        release(&mut ledger.clone(), &old, 10).expect("old committee before the move");
        // From the block after, the old committee's checkpoint is refused and changes nothing.
        let before = ledger.clone();
        assert_eq!(
            release(&mut ledger, &old, 11).unwrap_err().0,
            EXTERNAL_LANE_COMMITTEE_INACTIVE
        );
        assert_eq!(ledger, before);
        // The same Lock, re-proven by the new committee, is released once.
        release(&mut ledger, &new, 11).expect("re-proven by the new committee");
        let lane = &ledger.external_lanes[0];
        assert!(lane.released_lock_nonces.contains(&7));
        assert_eq!(
            lane.releases.last().expect("record").committee_epoch,
            Some(3)
        );
        assert_eq!(
            release(&mut ledger, &new, 12).unwrap_err().0,
            postfiat_types::EXTERNAL_LANE_NONCE_ALREADY_RELEASED
        );
    }

    /// Governed caps alone do not make the committees governed: after the
    /// move, a compatibility with the caps but the implicit genesis committee
    /// refuses the old committee's release instead of applying it; with both
    /// supplied the moved-committee rule holds.
    #[test]
    fn external_lane_release_needs_governed_committees_beside_governed_caps() {
        let (fx, mut ledger, committees, old, new) = committee_move_fixture();
        let caps_only = crate::AssetExecutionCompatibility::strict()
            .with_external_lane_release_caps(ExternalLaneReleaseCaps::genesis());
        let both = caps_only.with_external_lane_committees(committees);
        let committees_only =
            crate::AssetExecutionCompatibility::strict().with_external_lane_committees(committees);
        let release = |ledger: &mut LedgerState,
                       proof: &EthereumExternalEventProofV1,
                       compatibility: crate::AssetExecutionCompatibility| {
            release_under(&fx, ledger, proof, 11, compatibility)
        };
        let before = ledger.clone();
        assert_eq!(
            release(&mut ledger, &old, caps_only).unwrap_err().0,
            postfiat_types::EXTERNAL_LANE_RELEASE_NEEDS_GOVERNED_COMMITTEES
        );
        assert_eq!(
            release(&mut ledger, &new, committees_only).unwrap_err().0,
            postfiat_types::EXTERNAL_LANE_RELEASE_NEEDS_GOVERNED_CAPS
        );
        assert_eq!(ledger, before);
        assert_eq!(
            release(&mut ledger, &old, both).unwrap_err().0,
            EXTERNAL_LANE_COMMITTEE_INACTIVE
        );
        release(&mut ledger, &new, both).expect("the new committee with both governed");
    }
}
