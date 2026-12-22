use super::*;
use postfiat_types::solana_exit;
use std::borrow::Borrow;

pub(super) fn is_registration_amendment(kind: &str) -> bool {
    [&solana_exit::WAN, &solana_exit::TESTNET]
        .iter()
        .any(|route| {
            kind.strip_suffix(route.profile_hash).is_some_and(|prefix| {
                prefix == postfiat_types::vault_bridge_route_amendment_prefix(route.family)
            })
        })
}

pub(super) fn registers_descriptor(batch: &GovernanceActionBatch) -> bool {
    batch
        .vault_bridge_route_profile_activations
        .iter()
        .any(|a| {
            is_registration_amendment(&a.amendment.kind)
                && a.profile == solana_exit::custody(&a.amendment.chain_id).descriptor()
        })
}

pub(super) fn require_operator_release(
    chain: &str,
    genesis_hash: &str,
    height: u64,
) -> io::Result<()> {
    if solana_exit::release_height(chain, genesis_hash).is_none_or(|release| height < release) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Solana exit release height has not been reached",
        ));
    }
    Ok(())
}

/// Historical pre-release registration attempts must reproduce their original
/// rejection receipt. Every successful registration and every later decision
/// must cross the current validator signature boundary, including in replay.
/// Whether the second Solana exit release's rules apply at `height` on this chain.
pub(super) fn second_release(genesis: &Genesis, height: u64) -> bool {
    solana_exit::second_release_active(&genesis.chain_id, &genesis_hash(genesis), height)
}

/// The minimum-withdrawal and refund kinds exist only where the second release is active at
/// the block that includes them, whatever their activation height; elsewhere they are refused
/// with the first release's text for an unknown kind.
pub(super) fn refuse_unreleased_kind(
    genesis: &Genesis,
    amendment: &GovernanceAmendment,
    height: u64,
) -> io::Result<()> {
    if (amendment.kind.starts_with(solana_exit::MIN_WITHDRAWAL)
        || amendment.kind.starts_with(solana_exit::REFUND))
        && !second_release(genesis, height)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unsupported governance amendment kind `{}`", amendment.kind),
        ));
    }
    Ok(())
}

pub(super) fn needs_signatures(
    genesis: &Genesis,
    batch: &GovernanceActionBatch,
    height: u64,
) -> bool {
    let second = second_release(genesis, height);
    batch
        .amendments
        .iter()
        .any(|a| solana_exit::is_decision(&a.kind, second))
        || ((!batch.validator_registry_updates.is_empty()
            || batch
                .amendments
                .iter()
                .any(|a| a.kind == GOVERNANCE_KIND_VALIDATOR_SET)
            || registers_descriptor(batch))
            && solana_exit::release_height(&genesis.chain_id, &genesis_hash(genesis))
                .is_some_and(|h| h <= height))
}

/// On the root-account network the signed profile approval binds the whole
/// batch, its exact inclusion height and nonce. The protocol forbids adding
/// legacy authorizations to that batch. Support is a declaration, not a signature.
fn profile_support(
    genesis: &Genesis,
    amendment: &GovernanceAmendment,
    validators: &[String],
    profile_approval: bool,
    required: usize,
) -> Result<(), String> {
    if genesis.validator_profile.is_none()
        || !profile_approval
        || !amendment.signed_authorizations.is_empty()
        || amendment.validators != validators
        || amendment.support != validators
        || amendment.quorum != required
    {
        return Err("Solana exit requires profile approval and the full declared roster".into());
    }
    Ok(())
}

fn policy_support(
    a: &GovernanceAmendment,
    validators: &[String],
    verified: bool,
) -> Result<(), String> {
    let q = solana_exit::policy_quorum(validators.len());
    if !verified
        || a.validators != validators
        || a.quorum != q
        || a.support.len() != q
        || !a.signed_authorizations.is_empty()
    {
        return Err("Solana decision requires verified validator policy".into());
    }
    Ok(())
}

pub(super) fn require_registration(
    genesis: &Genesis,
    amendment: &GovernanceAmendment,
    validators: &[String],
    profile_approval: bool,
    policy: bool,
) -> Result<(), String> {
    if policy {
        return policy_support(amendment, validators, profile_approval);
    }
    if genesis.chain_id == solana_exit::TESTNET_CHAIN {
        return profile_support(
            genesis,
            amendment,
            validators,
            profile_approval,
            validators.len(),
        );
    }
    require_unanimity(amendment, validators)
}

pub(super) fn require_unanimity(
    amendment: &GovernanceAmendment,
    validators: &[String],
) -> Result<(), String> {
    if amendment.validators != validators
        || amendment.quorum != validators.len()
        || amendment.signed_authorizations.len() != validators.len()
    {
        return Err("Solana exit governance requires every active validator signature".into());
    }
    Ok(())
}

/// Second release: closing, settlement and a re-opening after a close need the registry
/// threshold; the first opening and retirement need every active validator
/// (`solana_exit::required_quorum`). The declared set is
/// always the full active set; the signature check enforces the declared quorum.
pub(super) fn check_decision_signers(
    kind: &str,
    declared: &[String],
    quorum: usize,
    signatures: usize,
    active: &[String],
    reopening: bool,
) -> Result<(), String> {
    if kind == solana_exit::OPEN
        && !reopening
        && quorum < solana_exit::required_quorum(kind, false, active.len(), true)
    {
        return Err(
            "Solana exit first opening needs every active validator; a re-opening after a close needs the close quorum"
                .into(),
        );
    }
    if declared != active
        || quorum > active.len()
        || quorum < solana_exit::required_quorum(kind, reopening, active.len(), true)
        || signatures < quorum
        || signatures > active.len()
    {
        return Err("Solana exit decision lacks its governance quorum of active validators".into());
    }
    Ok(())
}

/// The first release needs every active validator for every decision (`require_unanimity`);
/// the second release's quorum applies from its height.
pub(super) fn check_signers(
    genesis: &Genesis,
    governance: &GovernanceState,
    amendment: &GovernanceAmendment,
    height: u64,
) -> Result<(), String> {
    let active = active_validator_ids(governance).map_err(|e| e.to_string())?;
    if second_release(genesis, height) {
        check_decision_signers(
            &amendment.kind,
            &amendment.validators,
            amendment.quorum,
            amendment.signed_authorizations.len(),
            &active,
            solana_exit::closed_since_registration(governance),
        )
    } else {
        require_unanimity(amendment, &active)
    }
}

/// These are ordinary signed governance amendments. No relayer signature or
/// bare issuer settlement is an attestation of finalized Solana execution.
pub(super) fn validate_decision(
    genesis: &Genesis,
    governance: &GovernanceState,
    amendment: &GovernanceAmendment,
    height: u64,
    profile_approval: bool,
) -> Result<(), String> {
    let (record, registration) = solana_exit::registered(governance)
        .ok_or("Solana exit decision requires the released descriptor")?;
    if registration.chain_id != genesis.chain_id
        || registration.genesis_hash != genesis_hash(genesis)
        || amendment.chain_id != registration.chain_id
        || amendment.genesis_hash != registration.genesis_hash
        || record.authorized_height >= height
        || amendment.activation_height != height
        || amendment.value != 1
        || amendment.paused
    {
        return Err(
            "Solana exit decision requires a later explicit governance block at its signed height"
                .into(),
        );
    }
    if governance.policy_cutover.is_some() && crate::cobalt_authority::active(genesis, height) {
        policy_support(
            amendment,
            &active_validator_ids(governance).map_err(|e| e.to_string())?,
            profile_approval,
        )?;
    } else if genesis.chain_id == solana_exit::TESTNET_CHAIN {
        let active = active_validator_ids(governance).map_err(|e| e.to_string())?;
        let required = solana_exit::required_quorum(
            &amendment.kind,
            solana_exit::closed_since_registration(governance),
            active.len(),
            true,
        );
        profile_support(genesis, amendment, &active, profile_approval, required)?;
    } else {
        check_signers(genesis, governance, amendment, height)?;
    }
    if solana_exit::retirement_height(governance).is_some() {
        return Err("Solana exit descriptor has been retired".into());
    }
    if amendment.kind == solana_exit::OPEN {
        if solana_exit::open_height(governance).is_some()
            || height >= record.profile.expires_at_height
        {
            return Err("Solana exit burns already opened or descriptor expired".into());
        }
        if genesis.chain_id == solana_exit::TESTNET_CHAIN
            && governance
                .bridge_exit_root_activation_height()
                .is_none_or(|activation| activation > height)
        {
            return Err("Solana burns require an active bridge exit root".into());
        }
        verify_checkpoint_history(genesis, governance, height)?;
    } else if amendment.kind == solana_exit::CLOSE {
        if solana_exit::open_height(governance).is_none() {
            return Err("Solana exit burns are already closed".into());
        }
    } else if amendment.kind == solana_exit::RETIRE {
        if solana_exit::open_height(governance).is_some() {
            return Err("close Solana burns before retiring the descriptor".into());
        }
    } else if amendment.kind.starts_with(solana_exit::MIN_WITHDRAWAL) {
        solana_exit::minimum_withdrawal(&amendment.kind)?;
    } else if amendment.kind.starts_with(solana_exit::REFUND) {
        solana_exit::refund_fields(&amendment.kind)?;
    } else {
        solana_exit::payout_fields(&amendment.kind)?;
    }
    Ok(())
}

/// The revision-8 bucket exists and its series supply equals its outstanding; from the
/// second release the same holds for every covered bucket of the shared custody.
pub(super) fn require_reconciled_bucket(
    genesis: &Genesis,
    ledger: &LedgerState,
    orchard_balances: &[postfiat_types::AssetOrchardAssetBalance],
    height: u64,
) -> Result<(), String> {
    let second = second_release(genesis, height);
    let route = solana_exit::custody(&genesis.chain_id);
    ledger
        .vault_bridge_bucket(route.bucket)
        .filter(|b| b.policy_hash == route.policy && route.matches(b, second))
        .ok_or("missing governed Solana source bucket")?;
    postfiat_execution::SolanaExitAccounting::read(
        &genesis.chain_id,
        ledger,
        orchard_balances,
        second,
    )
    .and_then(|claims| claims.require_reconciled())
    .map_err(|(_, message)| message)
}

pub(super) fn apply_decision(
    genesis: Option<&Genesis>,
    governance: &GovernanceState,
    ledger: Option<&mut LedgerState>,
    orchard_balances: &[postfiat_types::AssetOrchardAssetBalance],
    amendment: &GovernanceAmendment,
    height: u64,
    profile_approval: bool,
) -> Result<(), String> {
    let genesis = genesis.ok_or("Solana exit decision requires genesis")?;
    validate_decision(genesis, governance, amendment, height, profile_approval)?;
    if amendment.kind == solana_exit::OPEN {
        let ledger = ledger.ok_or("opening Solana burns requires the committed ledger")?;
        return require_reconciled_bucket(genesis, ledger, orchard_balances, height);
    }
    if amendment.kind == solana_exit::RETIRE {
        let ledger = ledger.ok_or("Solana exit retirement requires canonical ledger")?;
        if let Some(reason) = redemption_obligation(
            &genesis.chain_id,
            ledger,
            height,
            second_release(genesis, height),
        )? {
            return Err(reason.into());
        }
        return Ok(());
    }
    if amendment.kind == solana_exit::CLOSE
        || amendment.kind.starts_with(solana_exit::MIN_WITHDRAWAL)
    {
        return Ok(());
    }
    if amendment.kind.starts_with(solana_exit::REFUND) {
        // Each signer read this burn's marker as cancelled at the finalized slot.
        let cancelled = solana_exit::refund_fields(&amendment.kind)?;
        return postfiat_execution::refund_cancelled_solana_burn(
            ledger.ok_or("Solana refund requires canonical ledger")?,
            &genesis.chain_id,
            cancelled.packet_hash,
            &amendment.amendment_id,
            height,
        );
    }
    let payout = solana_exit::payout_fields(&amendment.kind)?;
    if governance
        .amendments
        .iter()
        .filter(|a| a.kind.starts_with(solana_exit::PAID))
        .any(|a| {
            solana_exit::payout_fields(&a.kind).is_ok_and(|used| {
                used.signature_hex == payout.signature_hex && used.index == payout.index
            })
        })
    {
        return Err("Solana payout in this transaction already settled".into());
    }
    // Once the asset gate is active, settlement also prunes the burner's
    // emptied implicit line; before it, settlement is unchanged.
    postfiat_execution::settle_governed_solana_payout_with_compatibility(
        ledger.ok_or("Solana settlement requires canonical ledger")?,
        &genesis.chain_id,
        payout.packet_hash,
        &amendment.amendment_id,
        height,
        second_release(genesis, height),
        asset_execution_compatibility_for_genesis_and_governance(genesis, governance),
    )
}

/// A numbered amendment clears explicit membership. It preserves the parent IDs
/// only if those IDs are already exactly the requested numbered set.
pub(super) fn numbered_parent_count(governance: &GovernanceState) -> Option<u32> {
    let count = governance.active_validator_count;
    let ids = &governance.active_validators;
    (ids.is_empty() || local_validator_ids(count).is_ok_and(|numbered| *ids == numbered))
        .then_some(count)
}

/// Ordinary validator-set amendments replace the members with the numbered local set.
/// A real membership change has no registry transition witness for the frozen checker.
fn changes_declared_numbered_set(a: &GovernanceAmendment) -> bool {
    a.kind == GOVERNANCE_KIND_VALIDATOR_SET
        && (a.value as usize != a.validators.len()
            || local_validator_ids(a.value).is_ok_and(|ids| ids != a.validators))
}

/// Block finality epochs start at one. The current Foundation signature verifier
/// counts prior updates from zero, and Cobalt forbids V2 authorizations outright.
/// Check the actual record against the guest's requirements in both paths.
fn checker_accepts_authorization_form(
    governance: &GovernanceState,
    update: &ValidatorRegistryUpdateRecord,
) -> bool {
    let signatures = &update.signed_authorizations;
    let Ok(quorum) = postfiat_ordering_fast::bft_quorum_threshold(update.validators.len()) else {
        return false;
    };
    if update.quorum < quorum
        || signatures.len() < quorum
        || signatures.len() != update.votes.len()
        || signatures.len() != update.support.len()
    {
        return false;
    }
    let finality_epoch = 1 + governance
        .validator_registry_updates
        .iter()
        .filter(|prior| prior.activation_height < update.activation_height)
        .count() as u64;
    signatures
        .iter()
        .all(|a| a.committee_epoch == finality_epoch && a.proposal_slot == update.activation_height)
}

/// Each unsupported header format pairs its scheduling amendment with the
/// canonical height lookup (including genesis). Registration, opening, batch
/// admission and block activation all consult this same list.
struct UnsupportedHeader {
    amendment: &'static str,
    activation: fn(&Genesis, &GovernanceState) -> Option<u64>,
}

const UNSUPPORTED_HEADERS: &[UnsupportedHeader] = &[UnsupportedHeader {
    amendment: postfiat_types::GOVERNANCE_KIND_EXTERNAL_LANE_EXPORT_ROOT_ACTIVATION_HEIGHT,
    activation: postfiat_types::external_lane_export_root_activation_height,
}];

pub(super) fn verify_checkpoint_history(
    genesis: &Genesis,
    governance: &GovernanceState,
    height: u64,
) -> Result<(), String> {
    for format in UNSUPPORTED_HEADERS {
        if let Some(height) = (format.activation)(genesis, governance) {
            return Err(format!(
                "Frozen Solana payout checker cannot cross {} at height {height}",
                format.amendment
            ));
        }
    }
    if genesis.chain_id == solana_exit::TESTNET_CHAIN {
        // A coordinated recovery may replace keys without a journal entry.
        let replaced = if crate::cobalt_authority::active(genesis, height) {
            let original = genesis
                .validator_profile
                .as_ref()
                .ok_or("missing validator profile")?
                .epoch_at(&[], 1)?;
            let live = crate::cobalt_authority::effective_epoch(genesis, governance, height)?;
            original.scheme != live.scheme || original.members != live.members
        } else {
            false
        };
        if !governance.validator_changes.is_empty() || replaced {
            return Err("Solana profile checker requires the original vote roster".into());
        }
        if governance.bridge_exit_root_activation_height().is_none() {
            return Err("Solana profile checker requires a governed bridge exit root".into());
        }
    }
    let anchor = solana_exit::TRUSTED_CHECKPOINT_HEIGHT;
    for update in &governance.validator_registry_updates {
        // A Foundation update may have been ordered for a different activation height.
        let reaches_checkpoint = update.activation_height >= anchor
            || update
                .signed_authorizations
                .iter()
                .any(|a| a.proposal_slot >= anchor);
        if reaches_checkpoint
            && (update.activation_height == anchor
                || !checker_accepts_authorization_form(governance, update))
        {
            return Err(format!("Solana exit checker cannot cross registry update at height {} from checkpoint {anchor}", update.activation_height));
        }
    }
    for record in governance
        .amendment_activation_records
        .iter()
        .filter(|r| r.activated_height >= anchor && r.kind == GOVERNANCE_KIND_VALIDATOR_SET)
    {
        if record.previous_value != record.new_value
            || governance
                .amendments
                .iter()
                .find(|a| a.amendment_id == record.amendment_id)
                .is_none_or(changes_declared_numbered_set)
        {
            return Err(format!(
                "Solana exit checker cannot cross validator-set amendment at height {}",
                record.activated_height
            ));
        }
    }
    Ok(())
}

fn redemption_obligation(
    chain: &str,
    ledger: &LedgerState,
    height: u64,
    second: bool,
) -> Result<Option<&'static str>, String> {
    if !second {
        return first_release_redemption_obligation(ledger, height);
    }
    // Every bucket of the shared custody can exit, so every one is protected.
    let buckets = ledger
        .vault_bridge_bucket_states
        .iter()
        .filter(|b| solana_exit::custody(chain).matches(b, true))
        .collect::<Vec<_>>();
    if buckets.is_empty() {
        return Err("missing governed Solana source bucket".into());
    }
    if buckets.iter().any(|b| b.redemption_queue_atoms != 0)
        || ledger.vault_bridge_redemptions.iter().any(|r| {
            r.withdrawal_packet.source_chain_id == postfiat_types::SOLANA_EGRESS_PACKET_CHAIN
                && r.state == postfiat_types::VAULT_BRIDGE_REDEMPTION_STATE_PENDING
        })
    {
        return Ok(Some(
            "Solana redemptions are pending; pay and settle every queued redemption",
        ));
    }
    if buckets
        .iter()
        .any(|b| b.outstanding_vault_bridge_atoms != 0)
    {
        return Ok(Some("Solana custody buckets have outstanding claims"));
    }
    // Bucket status and a stopped relayer do not permanently close proof admission.
    if ledger.solana_clients().any(|r| {
        r.profile.asset_id == solana_exit::custody(chain).family
            && r.profile.source_domain() == solana_exit::custody(chain).domain
            && height < r.profile.expires_at_height
            && !ledger.solana_route_superseded(&r.profile)
    }) {
        return Ok(Some("the Solana custody can still receive deposits"));
    }
    Ok(None)
}

/// The first release protects the revision-8 bucket only.
fn first_release_redemption_obligation(
    ledger: &LedgerState,
    height: u64,
) -> Result<Option<&'static str>, String> {
    let bucket = ledger
        .vault_bridge_bucket(solana_exit::BUCKET)
        .filter(|b| solana_exit::matches_bucket(b, false))
        .ok_or("missing governed Solana source bucket")?;
    if bucket.redemption_queue_atoms != 0
        || ledger.vault_bridge_redemptions.iter().any(|r| {
            r.withdrawal_packet.source_chain_id == postfiat_types::SOLANA_EGRESS_PACKET_CHAIN
                && r.state == postfiat_types::VAULT_BRIDGE_REDEMPTION_STATE_PENDING
        })
    {
        return Ok(Some(
            "Solana redemptions are pending; pay and settle every queued redemption",
        ));
    }
    if bucket.outstanding_vault_bridge_atoms != 0 {
        return Ok(Some("revision 8 has outstanding claims"));
    }
    // Bucket status and a stopped relayer do not permanently close proof admission.
    let ingress = ledger
        .solana_clients()
        .find(|r| r.profile.profile_hash().as_deref() == Ok(solana_exit::POLICY))
        .ok_or("missing revision-8 Solana ingress profile")?;
    if height < ingress.profile.expires_at_height
        && !ledger.solana_route_superseded(&ingress.profile)
    {
        return Ok(Some("revision 8 can still receive deposits"));
    }
    Ok(None)
}

/// Evaluate against the parent, before applying any action in this batch. This
/// is shared by proposal, commit (including catch-up), and full archive replay.
pub(super) fn verify_rotation_interlock(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    parent_numbered_count: Option<u32>,
    batch: &GovernanceActionBatch,
    height: u64,
) -> io::Result<()> {
    crate::policy::payout::check_parent(genesis, ledger, batch, height)?;
    if governance.policy_cutover.is_some() {
        crate::policy::renewal::check_parent(ledger, batch)?;
    }
    if batch.validator_change.is_some()
        && genesis.chain_id == solana_exit::TESTNET_CHAIN
        && solana_exit::registered(governance).is_some()
        && solana_exit::retirement_height(governance).is_none()
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "retire Solana exits before changing the profile roster",
        ));
    }
    let updates = &batch.validator_registry_updates;
    let changes_set = batch
        .amendments
        .iter()
        .any(|a| a.kind == GOVERNANCE_KIND_VALIDATOR_SET && Some(a.value) != parent_numbered_count);
    let header = UNSUPPORTED_HEADERS
        .iter()
        .find(|format| batch.amendments.iter().any(|a| a.kind == format.amendment));
    if updates.is_empty() && !changes_set && header.is_none() {
        return Ok(());
    }
    if header.is_none()
        && !changes_set
        && updates.len() == 1
        && crate::cobalt_handoff::governance_batch_action_count(batch) == 1
        && updates[0].activation_height == height
        && checker_accepts_authorization_form(governance, &updates[0])
    {
        return Ok(());
    }
    require_change_allowed(
        genesis,
        governance,
        || Ok(ledger),
        height,
        header.map_or("committee change", |format| format.amendment),
        batch.amendments.iter().any(|a| a.kind == solana_exit::OPEN),
    )
}

/// Check the parent before voting, committing or replaying any batch kind.
/// A registry change at its activation block changes the next committee domain.
pub(super) fn verify_checker_activation<L: Borrow<LedgerState>>(
    genesis: &Genesis,
    governance: &GovernanceState,
    read_ledger: impl FnOnce() -> io::Result<L>,
    height: u64,
) -> io::Result<()> {
    let change = UNSUPPORTED_HEADERS
        .iter()
        .find(|format| (format.activation)(genesis, governance).is_some_and(|h| h <= height))
        .map(|format| format.amendment)
        .or_else(|| {
            governance
                .validator_registry_updates
                .iter()
                .any(|update| {
                    update.activation_height >= solana_exit::TRUSTED_CHECKPOINT_HEIGHT
                        && update.activation_height <= height
                        && !checker_accepts_authorization_form(governance, update)
                })
                .then_some("committee change")
        });
    if let Some(change) = change {
        require_change_allowed(genesis, governance, read_ledger, height, change, false)?;
    }
    Ok(())
}

fn require_change_allowed<L: Borrow<LedgerState>>(
    genesis: &Genesis,
    governance: &GovernanceState,
    read_ledger: impl FnOnce() -> io::Result<L>,
    height: u64,
    change: &str,
    opening: bool,
) -> io::Result<()> {
    let Some((descriptor, registration)) = solana_exit::registered(governance) else {
        return Ok(());
    };
    if height < descriptor.authorized_height
        || registration.chain_id != genesis.chain_id
        || registration.genesis_hash != genesis_hash(genesis)
        || solana_exit::retirement_height(governance).is_some()
    {
        return Ok(());
    }
    let second = second_release(genesis, height);
    let reason =
        if (solana_exit::open_height(governance).is_some() || opening) && second {
            "Solana burns are open or opening; close burns first (the normal quorum suffices)"
        } else if solana_exit::open_height(governance).is_some() || opening {
            "Solana burns are open or opening; close burns in a separate unanimous block"
        } else if let Some(reason) =
            redemption_obligation(&genesis.chain_id, read_ledger()?.borrow(), height, second)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?
        {
            reason
        } else if !governance.amendment_activation_records.iter().any(|r| {
            r.kind == solana_exit::OPEN && r.activated_height > descriptor.authorized_height
        }) {
            "registered Solana exit has never opened; open or unanimously retire the descriptor"
        } else {
            return Ok(());
        };
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("Frozen Solana payout checker cannot follow {change}: {reason}"),
    ))
}
