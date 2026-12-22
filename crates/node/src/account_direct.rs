//! First-anchored account orders are inputs to the same block overlay as the payload.
use super::{
    BridgeActionBatch, BridgeState, Genesis, GovernanceActionBatch, GovernanceState, LedgerState,
    Receipt, ShieldedState, ValidatorRegistry,
};
use postfiat_types::{FastPayCertificateV1, FastPayRecoveryDecisionV1, FastPayVersionFenceV1};
use std::io;

pub(super) fn phases<'a>(
    parent: &LedgerState,
    effects: &'a [FastPayVersionFenceV1],
) -> io::Result<[Vec<&'a FastPayVersionFenceV1>; 3]> {
    let mut groups = [Vec::new(), Vec::new(), Vec::new()];
    for effect in effects {
        let certificate = effect.certificate.as_ref().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "missing direct certificate")
        })?;
        let guarded = postfiat_execution::fastpay_certificate_root_authorized(parent, certificate)
            .map_err(|e| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("invalid direct owner: {e:?}"),
                )
            })?;
        groups[if guarded { 1 } else { 2 }].push(effect);
    }
    Ok(groups)
}

pub(super) fn settle(
    ledger: &mut LedgerState,
    shielded: &ShieldedState,
    effects: &[&FastPayVersionFenceV1],
    fee_activation: super::block_replay_wallet::FastPayFenceRules,
    height: u64,
) -> io::Result<Vec<Receipt>> {
    let mut receipts = Vec::with_capacity(effects.len());
    for &effect in effects {
        super::block_replay_wallet::validate_fastpay_anchor_height(
            ledger,
            std::slice::from_ref(effect),
            height,
        )?;
        super::replay_confirmed_fastpay_fence(ledger, shielded, effect, fee_activation)?;
        let FastPayRecoveryDecisionV1::Confirmed { order_digest, .. } = &effect.decision else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid direct decision",
            ));
        };
        let fee = match &effect.certificate {
            Some(FastPayCertificateV1::Transfer(c)) => c.order.fee,
            Some(FastPayCertificateV1::Unwrap(c)) => c.order.fee,
            None => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "missing direct certificate",
                ))
            }
        };
        let mut receipt = Receipt::accepted(order_digest, "confirmed direct account order");
        receipt.fee_charged = fee;
        receipt.fee_burned = fee;
        receipts.push(receipt);
    }
    Ok(receipts)
}

// Each bridge batch contains fixed relays. A governance batch charges one signed
// payer for its complete decision. Its hash witnesses do not set the relay phase.
fn single_phase_section(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    shielded: &ShieldedState,
    effects: &[FastPayVersionFenceV1],
    fee_activation: super::block_replay_wallet::FastPayFenceRules,
    height: u64,
    root_payer: bool,
    execute: impl FnOnce(&mut LedgerState) -> io::Result<Vec<Receipt>>,
) -> io::Result<Vec<Receipt>> {
    if genesis.root_account_hash.is_none() || effects.is_empty() {
        return execute(ledger);
    }
    let [_, root, daily] = phases(ledger, effects)?;
    let mut staged = ledger.clone();
    let mut receipts = settle(&mut staged, shielded, &root, fee_activation, height)?;
    if root_payer {
        receipts.extend(execute(&mut staged)?);
        receipts.extend(settle(
            &mut staged,
            shielded,
            &daily,
            fee_activation,
            height,
        )?);
    } else {
        receipts.extend(settle(
            &mut staged,
            shielded,
            &daily,
            fee_activation,
            height,
        )?);
        receipts.extend(execute(&mut staged)?);
    }
    *ledger = staged;
    Ok(receipts)
}

pub(super) fn bridge(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    shielded: &ShieldedState,
    bridge: &mut BridgeState,
    governance: &GovernanceState,
    batch: &BridgeActionBatch,
    registry: &ValidatorRegistry,
    effects: &[FastPayVersionFenceV1],
    height: u64,
) -> io::Result<Vec<Receipt>> {
    crate::policy::check_bridge(genesis, height)?;
    super::execution_actions::with_fastpay_block_pruning(
        ledger,
        postfiat_types::fastpay_pruning_v1_activation_height(genesis, governance),
        governance.fastpay_redemption_v1_activation_height(),
        height,
        effects,
        |ledger| {
            single_phase_section(
                genesis,
                ledger,
                shielded,
                effects,
                super::block_replay_wallet::FastPayFenceRules::at(genesis, governance, height),
                height,
                false,
                |_| {
                    Ok(super::execute_bridge_batch(
                        genesis,
                        bridge,
                        batch,
                        governance.bridge_witness_epoch,
                        registry,
                    ))
                },
            )
        },
    )
}

pub(super) fn governance(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    shielded: &ShieldedState,
    governance: &mut GovernanceState,
    bridge: &mut BridgeState,
    batch: &GovernanceActionBatch,
    registry: Option<&ValidatorRegistry>,
    effects: &[FastPayVersionFenceV1],
    height: u64,
    archive: bool,
    parent: &str,
    decision: Option<crate::cobalt_authority::Verified<'_>>,
) -> io::Result<Vec<Receipt>> {
    if crate::fee_schedule_v1::active(genesis, governance, height) {
        crate::fee_schedule_v1::governance_gate(batch).map_err(crate::invalid_data)?;
        crate::account_block_budget::check_v1(
            genesis,
            effects,
            crate::fee_schedule_v1::governance_signature_work(batch),
        )?;
    }
    let root_payer = batch
        .root_approval
        .as_ref()
        .and_then(|approval| approval.relay_fee.as_ref())
        .is_some_and(|fee| fee.scheme == postfiat_types::root_accounts::ROOT.algorithm_id());
    super::execution_actions::with_fastpay_block_pruning(
        ledger,
        postfiat_types::fastpay_pruning_v1_activation_height(genesis, governance),
        governance.fastpay_redemption_v1_activation_height(),
        height,
        effects,
        |ledger| {
            single_phase_section(
                genesis,
                ledger,
                shielded,
                effects,
                super::block_replay_wallet::FastPayFenceRules::at(genesis, governance, height),
                height,
                root_payer,
                |state| {
                    super::execution_actions::governance_relay_account(
                        genesis, state, batch, height,
                    )
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                    let receipts = super::execution_actions::execute_authorized_governance(
                        governance,
                        Some(state),
                        Some(genesis),
                        batch,
                        height,
                        archive,
                        shielded.asset_orchard_balances(),
                        registry,
                        parent,
                        decision,
                    );
                    if let Some(control) = crate::policy::bridge_control(batch) {
                        if !receipts.is_empty() {
                            return Err(crate::invalid_data("unexpected bridge policy receipt"));
                        }
                        let actions =
                            BridgeActionBatch::new(&batch.batch_id, vec![control.clone()]);
                        let receipts = super::execute_bridge_batch(
                            genesis,
                            bridge,
                            &actions,
                            governance.bridge_witness_epoch,
                            registry
                                .ok_or_else(|| crate::invalid_data("missing bridge registry"))?,
                        );
                        if receipts.len() != 1 || !receipts[0].accepted {
                            return Err(crate::invalid_data("invalid bridge control"));
                        }
                        return Ok(receipts);
                    }
                    if let Some(decision) = &batch.validator_decision_v2 {
                        let expected = match decision.route_action {
                            Some(postfiat_types::RouteAction::RecordPayouts) => {
                                batch.amendments.len()
                            }
                            _ => 1,
                        };
                        if expected == 0
                            || receipts.len() != expected
                            || receipts.iter().any(|r| !r.accepted)
                        {
                            return Err(crate::invalid_data(format!(
                                "policy execution refused: {receipts:?}"
                            )));
                        }
                    }
                    Ok(receipts)
                },
            )
        },
    )
}
