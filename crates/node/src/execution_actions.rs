use super::*;

#[cfg(test)]
pub(super) fn execute_fastlane_primary_for_chain(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &postfiat_types::FastLanePrimaryTransactionV1,
    block_height: u64,
) -> Receipt {
    execute_fastlane_primary_for_chain_with_compatibility(
        genesis,
        ledger,
        transaction,
        block_height,
        AssetExecutionCompatibility::strict(),
    )
}

pub(super) fn execute_fastlane_primary_for_chain_with_compatibility(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &postfiat_types::FastLanePrimaryTransactionV1,
    block_height: u64,
    compatibility: AssetExecutionCompatibility,
) -> Receipt {
    if let postfiat_types::FastLanePrimaryOperationV1::OwnedDeposit { signed } =
        &transaction.operation
    {
        let tx_id = || {
            transaction
                .tx_id()
                .map(|id| bytes_to_hex(&id.0))
                .unwrap_or_else(|_| "owned-deposit-invalid-id".to_string())
        };
        let genesis_hash_bytes: [u8; 48] = match hex_to_bytes(&genesis_hash(genesis))
            .ok()
            .and_then(|bytes| bytes.try_into().ok())
        {
            Some(bytes) => bytes,
            None => {
                return Receipt::rejected(
                    tx_id(),
                    "owned_deposit_invalid_local_genesis",
                    "local genesis hash is not a canonical 48-byte value",
                )
            }
        };
        let expected = postfiat_types::FastSwapChainDomainV1 {
            chain_id: genesis.chain_id.clone(),
            genesis_hash: postfiat_types::FastSwapOpaqueHashV1(genesis_hash_bytes),
            protocol_version: genesis.protocol_version,
        };
        if signed.deposit.domain != expected {
            return Receipt::rejected(
                tx_id(),
                "owned_deposit_wrong_domain",
                "signed account-to-FastPay deposit does not match chain genesis",
            );
        }
    }
    if let postfiat_types::FastLanePrimaryOperationV1::AnchorCheckpoint { certificate, .. } =
        &transaction.operation
    {
        if postfiat_types::solana_exit::release_height(&genesis.chain_id, &genesis_hash(genesis))
            .is_some_and(|h| block_height >= h)
            && certificate.votes.first().is_some_and(|vote| {
                vote.checkpoint.pending_fee_burn_totals.iter().any(|row| {
                    row.amount_atoms > 0
                        && postfiat_execution::solana_exit_series_bucket_at(
                            genesis,
                            ledger,
                            &bytes_to_hex(&row.asset_id.0),
                            block_height,
                        )
                        .is_some()
                })
            })
        {
            let second = postfiat_types::solana_exit::second_release_active(
                &genesis.chain_id,
                &genesis_hash(genesis),
                block_height,
            );
            return Receipt::rejected(
                transaction
                    .tx_id()
                    .map(|id| bytes_to_hex(&id.0))
                    .unwrap_or_else(|_| "fastlane-invalid-id".into()),
                "solana_exit_unmatched_supply_change",
                if second {
                    "FastLane checkpoint fees cannot burn Solana-source reserves"
                } else {
                    "FastLane checkpoint fees cannot burn revision-8 reserves"
                },
            );
        }
    }
    execute_fastlane_primary_transaction_with_compatibility(
        ledger,
        transaction,
        block_height,
        compatibility.with_account_profile(genesis),
    )
}

#[cfg(test)]
pub(super) fn execute_transparent_batch(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &mut LedgerState,
    batch: &TransactionBatch,
    block_height: u64,
    asset_execution_compatibility: AssetExecutionCompatibility,
) -> Vec<Receipt> {
    execute_transparent_batch_with_orchard(
        genesis,
        governance,
        ledger,
        batch,
        block_height,
        asset_execution_compatibility,
        &[],
    )
}

// Receipts stay in wire order for archive indexing. Protective edits execute
// against parent state before any ordinary account transaction.
fn protective_receipts(
    genesis: &Genesis,
    governance: &GovernanceState,
    orchard_balances: &[postfiat_types::AssetOrchardAssetBalance],
    ledger: &mut LedgerState,
    batch: &TransactionBatch,
    height: u64,
    compatibility: AssetExecutionCompatibility,
) -> std::collections::VecDeque<Receipt> {
    let roots: Vec<_> = batch
        .asset_transactions
        .iter()
        .filter(|tx| tx.unsigned.uses_root_authority())
        .collect();
    let (protective, other): (Vec<_>, Vec<_>) = roots.iter().enumerate().partition(|(_, tx)| {
        let op = &tx.unsigned.operation;
        matches!(op, AssetTransactionOperation::ReplaceEverydayKey(_))
            || (matches!(op, AssetTransactionOperation::SetFastPayGuard(_))
                && ledger
                    .account(&tx.unsigned.source)
                    .is_some_and(|a| op.can_use_prepaid_edit(a)))
    });
    let mut receipts = vec![None; roots.len()];
    for (index, tx) in protective.into_iter().chain(other) {
        let receipt = governed_vault_bridge_route_rejection(tx, governance, ledger, height)
            .unwrap_or_else(|| {
                execute_asset_transaction_with_compatibility_and_orchard(
                    genesis,
                    ledger,
                    tx,
                    height,
                    compatibility,
                    orchard_balances,
                )
            });
        receipts[index] = Some(claim_rejected_asset_transaction_fee(
            genesis,
            ledger,
            tx,
            receipt,
            height,
            compatibility,
        ));
    }
    receipts.into_iter().flatten().collect()
}

enum TransparentInput<'a> {
    Transfer(&'a SignedTransfer),
    Payment(&'a SignedPaymentV2),
    Asset(&'a SignedAssetTransaction),
    Swap(&'a SignedAtomicSwapTransaction),
    Lane(&'a postfiat_types::FastLanePrimaryTransactionV1),
    Escrow(&'a SignedEscrowTransaction),
    Nft(&'a SignedNftTransaction),
    Offer(&'a SignedOfferTransaction),
}

impl TransparentInput<'_> {
    fn phase(&self, ledger: &LedgerState) -> u8 {
        use postfiat_types::FastLanePrimaryOperationV1 as Lane;
        let root = match self {
            Self::Transfer(_) | Self::Payment(_) => false,
            Self::Asset(tx) => {
                let op = &tx.unsigned.operation;
                if matches!(op, AssetTransactionOperation::ReplaceEverydayKey(_))
                    || (matches!(op, AssetTransactionOperation::SetFastPayGuard(_))
                        && ledger
                            .account(&tx.unsigned.source)
                            .is_some_and(|account| op.can_use_prepaid_edit(account)))
                {
                    return 0;
                }
                tx.unsigned.uses_root_authority()
            }
            Self::Swap(tx) => tx.unsigned.wholly_root_authorized(),
            Self::Lane(tx) => match &tx.operation {
                Lane::Deposit { signed } => {
                    signed.algorithm_id == postfiat_types::root_accounts::ROOT.algorithm_id()
                }
                Lane::OwnedDeposit { signed } => {
                    signed.algorithm_id == postfiat_types::root_accounts::ROOT.algorithm_id()
                }
                _ => false,
            },
            Self::Escrow(tx) => tx.unsigned.root_business.is_some(),
            Self::Nft(tx) => tx.unsigned.root_business.is_some(),
            Self::Offer(tx) => tx.unsigned.root_business.is_some(),
        };
        if root {
            1
        } else {
            2
        }
    }
}

pub(super) fn with_fastpay_block_pruning(
    ledger: &mut LedgerState,
    activation: Option<u64>,
    redemption: Option<u64>,
    height: u64,
    effects: &[postfiat_types::FastPayVersionFenceV1],
    execute: impl FnOnce(&mut LedgerState) -> io::Result<Vec<Receipt>>,
) -> io::Result<Vec<Receipt>> {
    // Redemption also requires the mint floor, even on chains without pruning v1.
    let permanent = redemption.is_some_and(|start| start > 0 && height >= start);
    let activation = if permanent { redemption } else { activation };
    if activation.is_none_or(|start| height < start) {
        return execute(ledger);
    }
    // Keep both collection passes atomic with phased execution.
    let mut staged = ledger.clone();
    postfiat_execution::begin_fastpay_pruning_block_with_redemption(
        &mut staged,
        activation,
        height,
        effects,
        permanent,
    );
    let receipts = execute(&mut staged)?;
    postfiat_execution::prune_finalized_fastpay_records(&mut staged, activation, height, effects);
    *ledger = staged;
    Ok(receipts)
}

pub(super) fn execute_transparent_batch_with_limits(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &mut LedgerState,
    batch: &TransactionBatch,
    block_height: u64,
    asset_execution_compatibility: AssetExecutionCompatibility,
    shielded: &ShieldedState,
    effects: &[postfiat_types::FastPayVersionFenceV1],
) -> io::Result<Vec<Receipt>> {
    if fee_schedule_v1::active(genesis, governance, block_height) {
        account_block_budget::check_v1(
            genesis,
            effects,
            postfiat_mempool_dag::account_verification_units(batch),
        )?;
    }
    postfiat_mempool_dag::check_pre_execution_budget(batch)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    with_fastpay_block_pruning(
        ledger,
        postfiat_types::fastpay_pruning_v1_activation_height(genesis, governance),
        governance.fastpay_redemption_v1_activation_height(),
        block_height,
        effects,
        |ledger| {
            execute_transparent_batch_with_limits_inner(
                genesis,
                governance,
                ledger,
                batch,
                block_height,
                asset_execution_compatibility,
                shielded,
                effects,
            )
        },
    )
}

fn execute_transparent_batch_with_limits_inner(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &mut LedgerState,
    batch: &TransactionBatch,
    block_height: u64,
    asset_execution_compatibility: AssetExecutionCompatibility,
    shielded: &ShieldedState,
    effects: &[postfiat_types::FastPayVersionFenceV1],
) -> io::Result<Vec<Receipt>> {
    let orchard_balances = shielded
        .orchard
        .as_ref()
        .map_or(&[][..], |p| p.asset_orchard_balances.as_slice());
    if genesis.root_account_hash.is_none() {
        return Ok(execute_transparent_batch_with_orchard(
            genesis,
            governance,
            ledger,
            batch,
            block_height,
            asset_execution_compatibility,
            orchard_balances,
        ));
    }
    let edits: Vec<_> = batch
        .asset_transactions
        .iter()
        .map(|tx| {
            ledger
                .account(&tx.unsigned.source)
                .is_some_and(|payer| tx.unsigned.operation.can_use_prepaid_edit(payer))
        })
        .collect();
    let domain = mempool_batch_domain(genesis);
    let external = crate::account_block_budget::anchored_work(effects)?;
    let budget = |success: &dyn Fn(usize) -> bool| {
        postfiat_mempool_dag::check_account_budget_with_external_work(
            &domain,
            batch,
            |i| edits[i] && success(i),
            external,
        )
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    };
    budget(&|_| true)?;
    if effects.is_empty() && !edits.iter().any(|edit| *edit) {
        return Ok(execute_transparent_batch_with_orchard(
            genesis,
            governance,
            ledger,
            batch,
            block_height,
            asset_execution_compatibility,
            orchard_balances,
        ));
    }
    let mut staged = ledger.clone();
    let compatibility =
        transparent_block_fee_claim_compatibility(asset_execution_compatibility, governance);
    migrate_nfts_to_keyed_state_if_needed(&mut staged, block_height, compatibility);
    let mut inputs: Vec<_> = transparent_inputs(batch)
        .into_iter()
        .map(|(i, input)| (input.phase(&staged), i, input))
        .collect();
    inputs.sort_by_key(|(phase, _, _)| *phase);
    let mut inputs = inputs.into_iter().peekable();
    let offset = batch.transactions.len() + batch.payments_v2.len();
    let mut accepted = vec![false; edits.len()];
    let mut proof_budget = fee_schedule_v1::Budget::default();
    let mut receipts = Vec::with_capacity(batch.transaction_count() + effects.len());
    let direct = crate::account_direct::phases(&staged, effects)?;
    for (phase, confirmations) in direct.into_iter().enumerate() {
        receipts.extend(crate::account_direct::settle(
            &mut staged,
            shielded,
            &confirmations,
            crate::block_replay_wallet::FastPayFenceRules::at(genesis, governance, block_height),
        )?);
        while inputs
            .peek()
            .is_some_and(|(p, _, _)| usize::from(*p) == phase)
        {
            let (_, index, input) = inputs.next().expect("peeked input");
            let receipt = execute_transparent_input(
                &mut proof_budget,
                input,
                genesis,
                governance,
                &mut staged,
                block_height,
                compatibility,
                orchard_balances,
            );
            if let Some(slot) = index.checked_sub(offset).and_then(|i| accepted.get_mut(i)) {
                *slot = receipt.accepted;
            }
            receipts.push(receipt);
        }
    }
    budget(&|index| accepted[index])?;
    *ledger = staged;
    Ok(receipts)
}

pub(super) fn execute_transparent_batch_with_orchard(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &mut LedgerState,
    batch: &TransactionBatch,
    block_height: u64,
    asset_execution_compatibility: AssetExecutionCompatibility,
    orchard_balances: &[postfiat_types::AssetOrchardAssetBalance],
) -> Vec<Receipt> {
    #[cfg(all(test, feature = "keyed-ledger"))]
    if let Some(_guard) = crate::keyed_ledger::fixture_audit::begin() {
        use crate::keyed_ledger::fixture_audit as audit;
        let mut other = audit::reload(ledger);
        let run = |ledger: &mut LedgerState| {
            execute_transparent_batch_with_orchard(
                genesis,
                governance,
                ledger,
                batch,
                block_height,
                asset_execution_compatibility,
                orchard_balances,
            )
        };
        let receipts = run(ledger);
        assert_eq!(receipts, run(&mut other));
        audit::equal(ledger, &other);
        crate::keyed_ledger::fixture_audit::record_kinds(batch);
        return receipts;
    }

    execute_transparent_inputs(
        genesis,
        governance,
        ledger,
        batch,
        block_height,
        asset_execution_compatibility,
        orchard_balances,
    )
    .into_iter()
    .map(|(_, receipt)| receipt)
    .collect()
}

fn execute_transparent_inputs(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &mut LedgerState,
    batch: &TransactionBatch,
    block_height: u64,
    asset_execution_compatibility: AssetExecutionCompatibility,
    orchard_balances: &[postfiat_types::AssetOrchardAssetBalance],
) -> Vec<(usize, Receipt)> {
    let compatibility =
        transparent_block_fee_claim_compatibility(asset_execution_compatibility, governance);
    migrate_nfts_to_keyed_state_if_needed(ledger, block_height, compatibility);
    let mut proof_budget = fee_schedule_v1::Budget::default();
    let mut indexed = transparent_inputs(batch);
    if genesis.root_account_hash.is_some() {
        indexed.sort_by_key(|(_, input)| input.phase(ledger));
    }
    indexed
        .into_iter()
        .map(|(index, input)| {
            (
                index,
                execute_transparent_input(
                    &mut proof_budget,
                    input,
                    genesis,
                    governance,
                    ledger,
                    block_height,
                    compatibility,
                    orchard_balances,
                ),
            )
        })
        .collect()
}

fn transparent_inputs(batch: &TransactionBatch) -> Vec<(usize, TransparentInput<'_>)> {
    let mut inputs = Vec::with_capacity(batch.transaction_count());
    inputs.extend(batch.transactions.iter().map(TransparentInput::Transfer));
    inputs.extend(batch.payments_v2.iter().map(TransparentInput::Payment));
    inputs.extend(batch.asset_transactions.iter().map(TransparentInput::Asset));
    inputs.extend(
        batch
            .atomic_swap_transactions
            .iter()
            .map(TransparentInput::Swap),
    );
    inputs.extend(
        batch
            .fastlane_primary_transactions
            .iter()
            .map(TransparentInput::Lane),
    );
    inputs.extend(
        batch
            .escrow_transactions
            .iter()
            .map(TransparentInput::Escrow),
    );
    inputs.extend(batch.nft_transactions.iter().map(TransparentInput::Nft));
    inputs.extend(batch.offer_transactions.iter().map(TransparentInput::Offer));
    inputs.into_iter().enumerate().collect()
}

/// `batch` without the inputs its block runs after the asset transaction at
/// `last`. On a root-account chain that is phase order, not list order.
pub(super) fn transparent_batch_through(
    genesis: &Genesis,
    ledger: &LedgerState,
    batch: &TransactionBatch,
    last: usize,
) -> TransactionBatch {
    let last = batch.transactions.len() + batch.payments_v2.len() + last;
    let mut inputs = transparent_inputs(batch);
    if genesis.root_account_hash.is_some() {
        inputs.sort_by_key(|(_, input)| input.phase(ledger));
    }
    let mut through = TransactionBatch::new(batch.batch_id.clone(), Vec::new());
    for (index, input) in inputs {
        match input {
            TransparentInput::Transfer(tx) => through.transactions.push(tx.clone()),
            TransparentInput::Payment(tx) => through.payments_v2.push(tx.clone()),
            TransparentInput::Asset(tx) => through.asset_transactions.push(tx.clone()),
            TransparentInput::Swap(tx) => through.atomic_swap_transactions.push(tx.clone()),
            TransparentInput::Lane(tx) => through.fastlane_primary_transactions.push(tx.clone()),
            TransparentInput::Escrow(tx) => through.escrow_transactions.push(tx.clone()),
            TransparentInput::Nft(tx) => through.nft_transactions.push(tx.clone()),
            TransparentInput::Offer(tx) => through.offer_transactions.push(tx.clone()),
        }
        if index == last {
            break;
        }
    }
    through
}

fn execute_transparent_input(
    proof_budget: &mut fee_schedule_v1::Budget,
    input: TransparentInput<'_>,
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &mut LedgerState,
    block_height: u64,
    compatibility: AssetExecutionCompatibility,
    orchard_balances: &[postfiat_types::AssetOrchardAssetBalance],
) -> Receipt {
    postfiat_execution::with_transaction_verification(|| match input {
        TransparentInput::Transfer(transfer) => {
            let receipt = execute_transfer_with_compatibility(
                genesis,
                ledger,
                transfer,
                block_height,
                compatibility,
            );
            claim_rejected_transfer_fee(
                genesis,
                ledger,
                transfer,
                receipt,
                block_height,
                compatibility,
            )
        }
        TransparentInput::Payment(payment) => {
            let receipt = execute_payment_v2_with_compatibility(
                genesis,
                ledger,
                payment,
                block_height,
                compatibility,
            );
            claim_rejected_payment_v2_fee(
                genesis,
                ledger,
                payment,
                receipt,
                block_height,
                compatibility,
            )
        }
        TransparentInput::Asset(transaction) => {
            let mut next = None;
            if fee_schedule_v1::active(genesis, governance, block_height)
                && fee_schedule_v1::sp1(transaction)
            {
                let floor =
                    postfiat_execution::minimum_asset_transaction_fee_for_ledger_with_compatibility(
                        ledger,
                        transaction,
                        block_height,
                        compatibility,
                    );
                if transaction.unsigned.fee < floor {
                    return Receipt::rejected(
                        asset_transaction_tx_id(transaction),
                        "rejectedFeeTooLow",
                        "SP1 fee below floor",
                    )
                    .with_fee_policy(0, 0, floor, ACCOUNT_RESERVE);
                }
                use postfiat_execution::fee_schedule_v1::{TxFamily, TxMetrics};
                next = match proof_budget.next(&TxMetrics::new(TxFamily::Sp1Groth16Asset, 0)) {
                    Ok(b) => Some(b),
                    Err(code) => {
                        return Receipt::rejected(asset_transaction_tx_id(transaction), code, code)
                    }
                };
            }
            let receipt = governed_vault_bridge_route_rejection(
                transaction,
                governance,
                ledger,
                block_height,
            )
            .unwrap_or_else(|| {
                execute_asset_transaction_with_compatibility_and_orchard(
                    genesis,
                    ledger,
                    transaction,
                    block_height,
                    compatibility,
                    orchard_balances,
                )
            });
            if let Some(next) = next {
                // The asset executor attaches the preflight minimum to every
                // operation result, including proof and later apply failures.
                if receipt.accepted
                    || (receipt.minimum_fee > 0 && receipt.code != "below_account_reserve")
                {
                    *proof_budget = next;
                } else {
                    return receipt;
                }
            }
            claim_rejected_asset_transaction_fee(
                genesis,
                ledger,
                transaction,
                receipt,
                block_height,
                compatibility,
            )
        }
        TransparentInput::Swap(transaction) => {
            let receipt = execute_atomic_swap_transaction_with_compatibility(
                genesis,
                ledger,
                transaction,
                block_height,
                compatibility,
            );
            claim_rejected_atomic_swap_fee(
                genesis,
                ledger,
                transaction,
                receipt,
                block_height,
                compatibility,
            )
        }
        TransparentInput::Lane(transaction) => {
            execute_fastlane_primary_for_chain_with_compatibility(
                genesis,
                ledger,
                transaction,
                block_height,
                compatibility,
            )
        }
        TransparentInput::Escrow(transaction) => {
            let receipt = execute_escrow_transaction_with_compatibility(
                genesis,
                ledger,
                transaction,
                block_height,
                compatibility,
            );
            claim_rejected_escrow_transaction_fee(
                genesis,
                ledger,
                transaction,
                receipt,
                block_height,
                compatibility,
            )
        }
        TransparentInput::Nft(transaction) => {
            let receipt = execute_nft_transaction_with_compatibility(
                genesis,
                ledger,
                transaction,
                block_height,
                compatibility,
            );
            claim_rejected_nft_transaction_fee(
                genesis,
                ledger,
                transaction,
                receipt,
                block_height,
                compatibility,
            )
        }
        TransparentInput::Offer(transaction) => {
            let receipt = execute_offer_transaction_with_compatibility(
                genesis,
                ledger,
                transaction,
                block_height,
                compatibility,
            );
            claim_rejected_offer_transaction_fee(
                genesis,
                ledger,
                transaction,
                receipt,
                block_height,
                compatibility,
            )
        }
    })
}

pub(super) fn governed_vault_bridge_route_rejection(
    transaction: &SignedAssetTransaction,
    governance: &GovernanceState,
    ledger: &LedgerState,
    block_height: u64,
) -> Option<Receipt> {
    // Check retired ingress and minting before generic route-authority errors.
    // Let the executor handle NAV registrations after normal preflight.
    if matches!(
        transaction.unsigned.operation,
        AssetTransactionOperation::VaultBridgeDepositPropose(_)
            | AssetTransactionOperation::VaultBridgeReceiptSubmit(_)
            | AssetTransactionOperation::VaultBridgeMintFromReceipts(_)
    ) && governance
        .arbitrum_bridge_retirement_v1_activation_height()
        .is_some_and(|height| block_height >= height)
    {
        if let Some((code, message)) = postfiat_execution::arbitrum_bridge_retirement_rejection(
            ledger,
            &transaction.unsigned.operation,
        ) {
            return Some(Receipt::rejected(
                asset_transaction_tx_id(transaction),
                code,
                message,
            ));
        }
    }
    let authority_height = governance.vault_bridge_route_authority_activation_height()?;
    if block_height < authority_height {
        return None;
    }
    let result = governed_vault_bridge_route_target(&transaction.unsigned.operation, ledger)
        .and_then(|target| {
            let Some(target) = target else {
                return Ok(());
            };
            let solana_route = match &transaction.unsigned.operation {
                AssetTransactionOperation::VaultBridgeNavSubscriptionAllocate(op) => {
                    AssetExecutionCompatibility::strict()
                        .with_governance_bindings(governance)
                        .active_solana_nav_subscription_route(ledger, op, block_height)
                }
                _ => None,
            };
            let record = if let Some(route) = solana_route {
                route
            } else if target.require_active {
                governance.active_vault_bridge_route_profile(&target.asset_id, block_height)?
            } else {
                governance
                    .authorized_vault_bridge_route_profile(&target.asset_id, &target.policy_hash)?
            };
            if record.profile_hash != target.policy_hash {
                return Err(if target.require_active {
                    "vault bridge transaction policy_hash does not match the active governed route"
                        .to_string()
                } else {
                    "vault bridge lifecycle policy_hash is not an authorized pinned route"
                        .to_string()
                });
            }
            if target.source_domain != record.profile.source_domain() {
                return Err(
                    "vault bridge lifecycle source does not match its governed route".to_string(),
                );
            }
            if let Some(evidence) = target.evidence.as_ref() {
                if evidence.source_chain_id != record.profile.source_chain_id
                    || evidence.vault_address != record.profile.vault_address
                    || evidence.token_address != record.profile.token_address
                {
                    return Err(
                        "vault bridge deposit source does not match its governed route".to_string(),
                    );
                }
                let expected_binding =
                    vault_bridge_route_binding(&record.profile_hash, record.profile.route_epoch)?;
                if evidence.route_binding != expected_binding {
                    return Err(
                        "vault bridge deposit route binding does not match its governed route"
                            .to_string(),
                    );
                }
            }
            if let Some(packet) = target.withdrawal_packet.as_ref() {
                if packet.source_chain_id != record.profile.source_chain_id
                    || packet.vault_address != record.profile.vault_address
                    || packet.token_address != record.profile.token_address
                {
                    return Err(
                        "vault bridge withdrawal packet does not match its governed pinned route"
                            .to_string(),
                    );
                }
            }
            Ok(())
        });
    result.err().map(|message| {
        Receipt::rejected(
            asset_transaction_tx_id(transaction),
            "vault_bridge_route_authority_mismatch",
            message,
        )
    })
}

#[derive(Debug, Clone)]
struct GovernedVaultBridgeRouteTarget {
    asset_id: String,
    policy_hash: String,
    source_domain: String,
    evidence: Option<VaultBridgeDepositEvidence>,
    withdrawal_packet: Option<VaultBridgeWithdrawalPacket>,
    require_active: bool,
}

fn governed_vault_bridge_route_target(
    operation: &AssetTransactionOperation,
    ledger: &LedgerState,
) -> Result<Option<GovernedVaultBridgeRouteTarget>, String> {
    let deposit_target = |asset_id: &str, evidence_root: &str| {
        let deposit = ledger
            .vault_bridge_deposit(asset_id, evidence_root)
            .ok_or_else(|| "vault bridge lifecycle deposit is missing".to_string())?;
        Ok::<_, String>(GovernedVaultBridgeRouteTarget {
            asset_id: asset_id.to_string(),
            policy_hash: deposit.policy_hash.clone(),
            source_domain: deposit.evidence.source_domain(),
            evidence: Some(deposit.evidence.clone()),
            withdrawal_packet: None,
            require_active: false,
        })
    };
    let bucket_target = |asset_id: &str, bucket_id: &str, require_active: bool| {
        let bucket = ledger
            .vault_bridge_bucket(bucket_id)
            .ok_or_else(|| "vault bridge lifecycle bucket is missing".to_string())?;
        if bucket.asset_id != asset_id {
            return Err("vault bridge lifecycle bucket asset mismatch".to_string());
        }
        Ok::<_, String>(GovernedVaultBridgeRouteTarget {
            asset_id: asset_id.to_string(),
            policy_hash: bucket.policy_hash.clone(),
            source_domain: bucket.source_domain.clone(),
            evidence: None,
            withdrawal_packet: None,
            require_active,
        })
    };

    let target = match operation {
        AssetTransactionOperation::VaultBridgeDepositPropose(operation) => {
            GovernedVaultBridgeRouteTarget {
                asset_id: operation.asset_id.clone(),
                policy_hash: operation.policy_hash.clone(),
                source_domain: operation.evidence.source_domain(),
                evidence: Some(operation.evidence.clone()),
                withdrawal_packet: None,
                require_active: true,
            }
        }
        AssetTransactionOperation::VaultBridgeReceiptSubmit(operation) => {
            let evidence = operation.bridge_deposit_evidence.clone().ok_or_else(|| {
                "governed vault bridge receipt submission requires deposit evidence".to_string()
            })?;
            GovernedVaultBridgeRouteTarget {
                asset_id: operation.asset_id.clone(),
                policy_hash: operation.policy_hash.clone(),
                source_domain: operation.source_domain.clone(),
                evidence: Some(evidence),
                withdrawal_packet: None,
                require_active: true,
            }
        }
        AssetTransactionOperation::ArcDepositCancel(op) => {
            if let Some(evidence) = op.unadmitted.as_ref() {
                let state = ledger
                    .arc_finality_states
                    .iter()
                    .find(|state| state.route_binding == evidence.route_binding)
                    .ok_or("missing Arc exclusion route")?;
                GovernedVaultBridgeRouteTarget {
                    asset_id: op.asset_id.clone(),
                    policy_hash: state.route_profile_hash.clone(),
                    source_domain: evidence.source_domain(),
                    evidence: Some(*evidence.clone()),
                    withdrawal_packet: None,
                    require_active: false,
                }
            } else {
                deposit_target(&op.asset_id, &op.evidence_root)?
            }
        }
        AssetTransactionOperation::VaultBridgeDepositChallenge(operation) => {
            deposit_target(&operation.asset_id, &operation.evidence_root)?
        }
        AssetTransactionOperation::VaultBridgeDepositAttest(operation) => {
            deposit_target(&operation.asset_id, &operation.evidence_root)?
        }
        AssetTransactionOperation::VaultBridgeDepositFinalize(operation) => {
            deposit_target(&operation.asset_id, &operation.evidence_root)?
        }
        AssetTransactionOperation::VaultBridgeDepositClaim(operation) => {
            let target = deposit_target(&operation.asset_id, &operation.evidence_root)?;
            if target.policy_hash != operation.policy_hash {
                return Err("vault bridge claim policy does not match pinned deposit".to_string());
            }
            target
        }
        AssetTransactionOperation::VaultBridgeReceiptCount(operation) => {
            let receipt = ledger
                .vault_bridge_receipt(&operation.receipt_id)
                .ok_or_else(|| "vault bridge lifecycle receipt is missing".to_string())?;
            if receipt.asset_id != operation.asset_id
                || receipt.policy_hash != operation.policy_hash
            {
                return Err(
                    "vault bridge count operation does not match pinned receipt".to_string()
                );
            }
            GovernedVaultBridgeRouteTarget {
                asset_id: operation.asset_id.clone(),
                policy_hash: receipt.policy_hash.clone(),
                source_domain: receipt.source_domain.clone(),
                evidence: receipt.bridge_deposit_evidence.clone(),
                withdrawal_packet: None,
                require_active: false,
            }
        }
        AssetTransactionOperation::VaultBridgeMintFromReceipts(operation) => {
            bucket_target(&operation.asset_id, &operation.bucket_id, false)?
        }
        AssetTransactionOperation::VaultBridgeBurnToRedeem(operation) => {
            bucket_target(&operation.asset_id, &operation.bucket_id, false)?
        }
        AssetTransactionOperation::VaultBridgeRedeemSettle(operation) => {
            let redemption = ledger
                .vault_bridge_redemption(&operation.redemption_id)
                .ok_or_else(|| "vault bridge lifecycle redemption is missing".to_string())?;
            if redemption.asset_id != operation.asset_id {
                return Err("vault bridge settlement redemption asset mismatch".to_string());
            }
            let mut target = bucket_target(&operation.asset_id, &redemption.bucket_id, false)?;
            target.withdrawal_packet = Some(redemption.withdrawal_packet.clone());
            target
        }
        AssetTransactionOperation::VaultBridgeBucketImpair(operation) => {
            let target = bucket_target(&operation.asset_id, &operation.bucket_id, false)?;
            if target.policy_hash != operation.policy_hash {
                return Err(
                    "vault bridge impairment policy does not match pinned bucket".to_string(),
                );
            }
            target
        }
        AssetTransactionOperation::VaultBridgeNavSubscriptionAllocate(operation) => bucket_target(
            &operation.settlement_asset_id,
            &operation.settlement_bucket_id,
            true,
        )?,
        _ => return Ok(None),
    };
    Ok(Some(target))
}

pub(super) fn bridge_verification_activation_height_for_chain(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> Option<u64> {
    governance
        .bridge_verification_activation_height()
        .or(genesis.bridge_verification_activation_height)
}

pub(super) fn orchard_aware_bridge_claim_activation_height_for_chain(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> Option<u64> {
    governance
        .orchard_aware_bridge_claim_activation_height()
        .or(genesis.orchard_aware_bridge_claim_activation_height)
}

pub(super) fn pfusdc_source_series_activation_height_for_chain(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> Option<u64> {
    governance
        .pfusdc_source_series_activation_height()
        .or(genesis.pfusdc_source_series_activation_height)
}

pub(super) fn atomic_swap_activation_height_for_chain(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> Option<u64> {
    governance
        .atomic_swap_activation_height()
        .or(genesis.atomic_swap_activation_height)
}

/// The rejected-transaction fee claim applies only to transactions executed as
/// part of a certified transparent block (live commit, proposal and archive
/// replay), and only from the v2 activation height; unset means off. Release
/// 6.4 does not apply the original kind. The shared compatibility builders
/// above leave it unset, so mempool admission, RPC simulation and shielded or
/// bridge workflows keep their side-effect-free rejection semantics.
pub(super) fn transparent_block_fee_claim_compatibility<'g>(
    compatibility: AssetExecutionCompatibility<'g>,
    governance: &GovernanceState,
) -> AssetExecutionCompatibility<'g> {
    compatibility
        .with_rejected_tx_fee_activation_height(governance.rejected_tx_fee_v2_activation_height())
}

pub(super) fn bridge_exit_root_activation_height_for_chain(
    governance: &GovernanceState,
) -> Option<u64> {
    governance.bridge_exit_root_activation_height()
}

pub(super) fn asset_execution_compatibility_for_genesis_and_governance<'g>(
    genesis: &Genesis,
    governance: &'g GovernanceState,
) -> AssetExecutionCompatibility<'g> {
    AssetExecutionCompatibility::strict()
        .with_bridge_verification_activation_height(
            bridge_verification_activation_height_for_chain(genesis, governance),
        )
        .with_governed_solana_exit(genesis, governance)
        .with_orchard_aware_bridge_claim_activation_height(
            orchard_aware_bridge_claim_activation_height_for_chain(genesis, governance),
        )
        .with_pfusdc_source_series_activation_height(
            pfusdc_source_series_activation_height_for_chain(genesis, governance),
        )
        .with_atomic_swap_activation_height(atomic_swap_activation_height_for_chain(
            genesis, governance,
        ))
        .with_yolo_target_activation_height(governance.yolo_target_activation_height())
        .with_atomic_swap_paused(governance.atomic_swap_paused)
        .with_recipient_format_activation_height(governance.recipient_format_v2_activation_height())
        .with_require_memo_activation_height(governance.require_memo_v2_activation_height())
        .with_asset_orchard_pricing_enforcement(
            governance.asset_orchard_pricing_enforcement_activation_height(),
            governance.asset_orchard_pricing_max_nav_age_blocks(),
        )
        .with_external_lane_release_caps(governance.external_lane_release_caps(genesis))
        .with_external_lane_committees(governance.external_lane_committees(genesis))
        .with_external_lane_export_root_activation_height(
            postfiat_types::external_lane_export_root_activation_height(genesis, governance),
        )
        .with_fee_schedule_v1_activation_height(postfiat_types::fee_schedule_v1_activation_height(
            genesis, governance,
        ))
        .with_fee_schedule_v2_activation_height(governance.fee_schedule_v2_activation_height())
        .with_fastpay_pruning_v1_activation_height(
            postfiat_types::fastpay_pruning_v1_activation_height(genesis, governance),
        )
        .with_fastpay_fee_v1_activation_height(governance.fastpay_fee_v1_activation_height())
        .with_nft_scaling_v1_activation_height(governance.nft_scaling_v1_activation_height())
        .with_asset_gate_v1_activation_height(governance.asset_gate_v1_activation_height())
        .with_dex_fill_budget_v1_activation_height(
            governance.dex_fill_budget_v1_activation_height(),
        )
        .with_dex_limit_price_v1_activation_height(
            governance.dex_limit_price_v1_activation_height(),
        )
        .with_orchard_deposit_binding_v1_activation_height(
            governance.orchard_deposit_binding_v1_activation_height(),
        )
        .with_navcoin_vault_safety_v1_activation_height(
            governance.navcoin_vault_safety_v1_activation_height(),
        )
        .with_vault_bridge_deposit_liveness_v1_activation_height(
            governance.vault_bridge_deposit_liveness_v1_activation_height(),
        )
        .with_arbitrum_bridge_retirement_v1_activation_height(
            governance.arbitrum_bridge_retirement_v1_activation_height(),
        )
        .with_pfusdc_arc_recovery_v1_activation_height(
            governance.pfusdc_arc_recovery_v1_activation_height(),
            governance.bridge_exit_root_activation_height(),
        )
        .with_orchard_ingress_binding_v1_activation_height(
            postfiat_types::orchard_ingress_binding_v1_activation_height(genesis, governance),
        )
        .with_asset_orchard_sound_circuits_v1_activation_height(
            postfiat_types::asset_orchard_sound_circuits_v1_activation_height(genesis, governance),
        )
        .with_fastpay_committee_rules_v1_activation_height(
            governance.fastpay_committee_rules_v1_activation_height(),
        )
        .with_fastpay_redemption_v1_activation_height(
            governance.fastpay_redemption_v1_activation_height(),
        )
        .with_fastpay_strict_votes_v1_activation_height(
            governance.fastpay_strict_votes_v1_activation_height(),
        )
        .with_fastpay_recovery_v2_activation_height(
            postfiat_types::fastpay_recovery_v2_activation_height(genesis, governance),
        )
        .with_escrow_security_v2_activation_height(
            postfiat_types::escrow_security_v2_activation_height(genesis, governance),
        )
        .with_solana_epoch_history_bounds_v1_activation_height(
            postfiat_types::solana_epoch_history_bounds_v1_activation_height(genesis, governance),
        )
        .with_navcoin_valuation_scale_v1_activation_height(
            postfiat_types::navcoin_valuation_scale_v1_activation_height(genesis, governance),
        )
        .with_governance_bindings(governance)
        .with_bridge_quorum_policy_v2_activation_height(
            postfiat_types::bridge_quorum_policy_v2_activation_height(genesis, governance),
        )
        .with_bridge_cancel_v2_activation_height(
            postfiat_types::bridge_cancel_v2_activation_height(genesis, governance),
        )
        .with_navcoin_overlay_guardrails_v1_activation_height(
            postfiat_types::navcoin_overlay_guardrails_v1_activation_height(genesis, governance),
        )
}

pub(super) fn asset_execution_compatibility_with_chain_activation<'g>(
    compatibility: AssetExecutionCompatibility,
    genesis: &Genesis,
    governance: &'g GovernanceState,
) -> AssetExecutionCompatibility<'g> {
    compatibility
        .with_bridge_verification_activation_height(
            bridge_verification_activation_height_for_chain(genesis, governance),
        )
        .with_governed_solana_exit(genesis, governance)
        .with_orchard_aware_bridge_claim_activation_height(
            orchard_aware_bridge_claim_activation_height_for_chain(genesis, governance),
        )
        .with_pfusdc_source_series_activation_height(
            pfusdc_source_series_activation_height_for_chain(genesis, governance),
        )
        .with_atomic_swap_activation_height(atomic_swap_activation_height_for_chain(
            genesis, governance,
        ))
        .with_yolo_target_activation_height(governance.yolo_target_activation_height())
        .with_atomic_swap_paused(governance.atomic_swap_paused)
        .with_recipient_format_activation_height(governance.recipient_format_v2_activation_height())
        .with_require_memo_activation_height(governance.require_memo_v2_activation_height())
        .with_asset_orchard_pricing_enforcement(
            governance.asset_orchard_pricing_enforcement_activation_height(),
            governance.asset_orchard_pricing_max_nav_age_blocks(),
        )
        .with_external_lane_release_caps(governance.external_lane_release_caps(genesis))
        .with_external_lane_committees(governance.external_lane_committees(genesis))
        .with_external_lane_export_root_activation_height(
            postfiat_types::external_lane_export_root_activation_height(genesis, governance),
        )
        .with_fee_schedule_v1_activation_height(postfiat_types::fee_schedule_v1_activation_height(
            genesis, governance,
        ))
        .with_fee_schedule_v2_activation_height(governance.fee_schedule_v2_activation_height())
        .with_fastpay_pruning_v1_activation_height(
            postfiat_types::fastpay_pruning_v1_activation_height(genesis, governance),
        )
        .with_fastpay_fee_v1_activation_height(governance.fastpay_fee_v1_activation_height())
        .with_nft_scaling_v1_activation_height(governance.nft_scaling_v1_activation_height())
        .with_asset_gate_v1_activation_height(governance.asset_gate_v1_activation_height())
        .with_dex_fill_budget_v1_activation_height(
            governance.dex_fill_budget_v1_activation_height(),
        )
        .with_dex_limit_price_v1_activation_height(
            governance.dex_limit_price_v1_activation_height(),
        )
        .with_orchard_deposit_binding_v1_activation_height(
            governance.orchard_deposit_binding_v1_activation_height(),
        )
        .with_navcoin_vault_safety_v1_activation_height(
            governance.navcoin_vault_safety_v1_activation_height(),
        )
        .with_vault_bridge_deposit_liveness_v1_activation_height(
            governance.vault_bridge_deposit_liveness_v1_activation_height(),
        )
        .with_arbitrum_bridge_retirement_v1_activation_height(
            governance.arbitrum_bridge_retirement_v1_activation_height(),
        )
        .with_pfusdc_arc_recovery_v1_activation_height(
            governance.pfusdc_arc_recovery_v1_activation_height(),
            governance.bridge_exit_root_activation_height(),
        )
        .with_orchard_ingress_binding_v1_activation_height(
            postfiat_types::orchard_ingress_binding_v1_activation_height(genesis, governance),
        )
        .with_asset_orchard_sound_circuits_v1_activation_height(
            postfiat_types::asset_orchard_sound_circuits_v1_activation_height(genesis, governance),
        )
        .with_fastpay_committee_rules_v1_activation_height(
            governance.fastpay_committee_rules_v1_activation_height(),
        )
        .with_fastpay_redemption_v1_activation_height(
            governance.fastpay_redemption_v1_activation_height(),
        )
        .with_fastpay_strict_votes_v1_activation_height(
            governance.fastpay_strict_votes_v1_activation_height(),
        )
        .with_fastpay_recovery_v2_activation_height(
            postfiat_types::fastpay_recovery_v2_activation_height(genesis, governance),
        )
        .with_escrow_security_v2_activation_height(
            postfiat_types::escrow_security_v2_activation_height(genesis, governance),
        )
        .with_solana_epoch_history_bounds_v1_activation_height(
            postfiat_types::solana_epoch_history_bounds_v1_activation_height(genesis, governance),
        )
        .with_navcoin_valuation_scale_v1_activation_height(
            postfiat_types::navcoin_valuation_scale_v1_activation_height(genesis, governance),
        )
        .with_governance_bindings(governance)
        .with_bridge_quorum_policy_v2_activation_height(
            postfiat_types::bridge_quorum_policy_v2_activation_height(genesis, governance),
        )
        .with_bridge_cancel_v2_activation_height(
            postfiat_types::bridge_cancel_v2_activation_height(genesis, governance),
        )
        .with_navcoin_overlay_guardrails_v1_activation_height(
            postfiat_types::navcoin_overlay_guardrails_v1_activation_height(genesis, governance),
        )
}

pub(super) fn ensure_atomic_swap_batch_allowed(
    batch: &TransactionBatch,
    block_height: u64,
    compatibility: AssetExecutionCompatibility,
) -> io::Result<()> {
    if batch.atomic_swap_transactions.is_empty() {
        return Ok(());
    }
    if compatibility.atomic_swap_paused {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "atomic_swap_paused: atomic-swap-bearing batches are disabled by governance",
        ));
    }
    if !compatibility.atomic_swap_active(block_height) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "atomic_swap_not_active: atomic-swap-bearing batch is invalid at height {block_height}"
            ),
        ));
    }
    Ok(())
}

pub(super) fn execute_transparent_batch_for_archive_replay(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    batch: &TransactionBatch,
    block: &BlockRecord,
    governance: &GovernanceState,
    shielded: &ShieldedState,
) -> io::Result<Vec<Receipt>> {
    let effects = if genesis.root_account_hash.is_some() {
        block.fastpay_pre_state_effects.len()
    } else {
        0
    };
    let expected = batch.transaction_count() + effects;
    if block.receipt_ids.len() != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block {} receipt id count {} does not match transparent input count {}",
                block.header.height,
                block.receipt_ids.len(),
                expected
            ),
        ));
    }

    let compatibility =
        asset_execution_compatibility_for_genesis_and_governance(genesis, governance);
    ensure_atomic_swap_batch_allowed(batch, block.header.height, compatibility)?;
    if genesis.root_account_hash.is_some()
        || fee_schedule_v1::active(genesis, governance, block.header.height)
    {
        return execute_transparent_batch_with_limits(
            genesis,
            governance,
            ledger,
            batch,
            block.header.height,
            compatibility,
            shielded,
            &block.fastpay_pre_state_effects,
        );
    }
    with_fastpay_block_pruning(
        ledger,
        postfiat_types::fastpay_pruning_v1_activation_height(genesis, governance),
        governance.fastpay_redemption_v1_activation_height(),
        block.header.height,
        &block.fastpay_pre_state_effects,
        |ledger| {
            let orchard_balances = shielded
                .orchard
                .as_ref()
                .map_or(&[][..], |p| p.asset_orchard_balances.as_slice());
            // Same fee-claim and memo rules as live execution of the certified block.
            let compatibility =
                transparent_block_fee_claim_compatibility(compatibility, governance);
            let block_height = block.header.height;
            migrate_nfts_to_keyed_state_if_needed(ledger, block_height, compatibility);

            let mut protective = protective_receipts(
                genesis,
                governance,
                orchard_balances,
                ledger,
                batch,
                block_height,
                compatibility,
            );
            let mut receipts = Vec::with_capacity(batch.transaction_count());
            for transfer in &batch.transactions {
                let receipt = execute_transfer_with_compatibility(
                    genesis,
                    ledger,
                    transfer,
                    block_height,
                    compatibility,
                );
                receipts.push(claim_rejected_transfer_fee(
                    genesis,
                    ledger,
                    transfer,
                    receipt,
                    block_height,
                    compatibility,
                ));
            }
            for payment in &batch.payments_v2 {
                let receipt = execute_payment_v2_with_compatibility(
                    genesis,
                    ledger,
                    payment,
                    block_height,
                    compatibility,
                );
                receipts.push(claim_rejected_payment_v2_fee(
                    genesis,
                    ledger,
                    payment,
                    receipt,
                    block_height,
                    compatibility,
                ));
            }
            for transaction in &batch.asset_transactions {
                if transaction.unsigned.uses_root_authority() {
                    receipts.push(
                        protective
                            .pop_front()
                            .expect("one receipt per protective edit"),
                    );
                    continue;
                }
                let receipt_index = receipts.len();
                let receipt = execute_asset_transaction_for_archive_replay(
                    genesis,
                    ledger,
                    transaction,
                    block,
                    receipt_index,
                    governance,
                    orchard_balances,
                )?;
                receipts.push(claim_rejected_asset_transaction_fee(
                    genesis,
                    ledger,
                    transaction,
                    receipt,
                    block_height,
                    compatibility,
                ));
            }
            for transaction in &batch.atomic_swap_transactions {
                let receipt = execute_atomic_swap_transaction_with_compatibility(
                    genesis,
                    ledger,
                    transaction,
                    block_height,
                    compatibility,
                );
                receipts.push(claim_rejected_atomic_swap_fee(
                    genesis,
                    ledger,
                    transaction,
                    receipt,
                    block_height,
                    compatibility,
                ));
            }
            for transaction in &batch.fastlane_primary_transactions {
                receipts.push(execute_fastlane_primary_for_chain_with_compatibility(
                    genesis,
                    ledger,
                    transaction,
                    block_height,
                    compatibility,
                ));
            }
            for transaction in &batch.escrow_transactions {
                let receipt = execute_escrow_transaction_with_compatibility(
                    genesis,
                    ledger,
                    transaction,
                    block_height,
                    compatibility,
                );
                receipts.push(claim_rejected_escrow_transaction_fee(
                    genesis,
                    ledger,
                    transaction,
                    receipt,
                    block_height,
                    compatibility,
                ));
            }
            for transaction in &batch.nft_transactions {
                let receipt = execute_nft_transaction_with_compatibility(
                    genesis,
                    ledger,
                    transaction,
                    block_height,
                    compatibility,
                );
                receipts.push(claim_rejected_nft_transaction_fee(
                    genesis,
                    ledger,
                    transaction,
                    receipt,
                    block_height,
                    compatibility,
                ));
            }
            for transaction in &batch.offer_transactions {
                let receipt = execute_offer_transaction_with_compatibility(
                    genesis,
                    ledger,
                    transaction,
                    block_height,
                    compatibility,
                );
                receipts.push(claim_rejected_offer_transaction_fee(
                    genesis,
                    ledger,
                    transaction,
                    receipt,
                    block_height,
                    compatibility,
                ));
            }
            Ok(receipts)
        },
    )
}

fn archived_bridge_claim_supply_compatibility(
    compatibility: AssetExecutionCompatibility,
    orchard_aware_claim: bool,
    block_height: u64,
) -> AssetExecutionCompatibility {
    if orchard_aware_claim && compatibility.pfusdc_source_series_active(block_height) {
        compatibility
    } else {
        compatibility.with_legacy_non_nav_spread_supply_omission()
    }
}

#[cfg(test)]
mod transparent_batch_through_tests {
    use super::*;
    use postfiat_types::{
        root_accounts::ChainHash, PftlUniswapRoutePauseOperation, RootBusinessAuthorization,
        UnsignedAssetTransaction,
    };

    fn asset(route: &str, root_epoch: Option<u64>) -> SignedAssetTransaction {
        let operation =
            AssetTransactionOperation::PftlUniswapRoutePause(PftlUniswapRoutePauseOperation {
                operator: "pfoperator".to_string(),
                route_id: route.to_string(),
                paused: true,
            });
        SignedAssetTransaction {
            unsigned: UnsignedAssetTransaction {
                everyday_intent: None,
                root_business: root_epoch.map(|epoch| RootBusinessAuthorization {
                    epoch,
                    everyday_approval: None,
                }),
                chain_id: "postfiat-local".to_string(),
                genesis_hash: "00".repeat(48),
                protocol_version: 1,
                address_namespace: String::new(),
                transaction_kind: operation.transaction_kind().to_string(),
                signature_algorithm_id: String::new(),
                source: "pfoperator".to_string(),
                fee: 1,
                sequence: 1,
                operation,
            },
            algorithm_id: String::new(),
            public_key_hex: String::new(),
            signature_hex: String::new(),
        }
    }

    /// A root-account chain runs root-key inputs first, wherever they are listed.
    #[test]
    fn keeps_what_the_block_runs_up_to_the_named_transaction() {
        let mut batch = TransactionBatch::new("batch", Vec::new());
        batch.asset_transactions = vec![
            asset("first", None),
            asset("named", None),
            asset("later", None),
            asset("root", Some(1)),
        ];
        let ledger = LedgerState::empty();
        let mut genesis = Genesis::new("postfiat-local");
        let kept = |genesis: &Genesis, last| {
            transparent_batch_through(genesis, &ledger, &batch, last)
                .asset_transactions
                .iter()
                .map(|transaction| match &transaction.unsigned.operation {
                    AssetTransactionOperation::PftlUniswapRoutePause(pause) => {
                        pause.route_id.clone()
                    }
                    _ => unreachable!("only pauses are listed"),
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(kept(&genesis, 1), ["first", "named"]);
        assert_eq!(kept(&genesis, 3), ["first", "named", "later", "root"]);
        genesis.root_account_hash = Some(ChainHash::Sha3_384);
        assert_eq!(kept(&genesis, 1), ["root", "first", "named"]);
        assert_eq!(kept(&genesis, 3), ["root"]);
    }
}

#[cfg(test)]
mod archived_bridge_claim_compatibility_tests {
    use super::*;

    #[test]
    fn source_series_activation_selects_deployed_spread_inclusive_claim_semantics() {
        let compatibility = AssetExecutionCompatibility::strict()
            .with_pfusdc_source_series_activation_height(Some(906));
        assert!(
            archived_bridge_claim_supply_compatibility(compatibility, true, 905)
                .allow_legacy_non_nav_spread_supply_omission
        );
        assert!(
            !archived_bridge_claim_supply_compatibility(compatibility, true, 906)
                .allow_legacy_non_nav_spread_supply_omission
        );
        assert!(
            archived_bridge_claim_supply_compatibility(compatibility, false, 906)
                .allow_legacy_non_nav_spread_supply_omission
        );
    }
}

pub(super) fn execute_asset_transaction_for_archive_replay(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedAssetTransaction,
    block: &BlockRecord,
    receipt_index: usize,
    governance: &GovernanceState,
    orchard_balances: &[postfiat_types::AssetOrchardAssetBalance],
) -> io::Result<Receipt> {
    if archived_wan_devnet2_legacy_non_nav_spread_claim_allowed(genesis, block, transaction) {
        let orchard_aware_claim =
            archived_wan_devnet2_orchard_aware_bridge_claim_allowed(genesis, block, transaction);
        let compatibility = asset_execution_compatibility_with_chain_activation(
            AssetExecutionCompatibility::strict(),
            genesis,
            governance,
        );
        let mut compatibility = archived_bridge_claim_supply_compatibility(
            compatibility,
            orchard_aware_claim,
            block.header.height,
        );
        if orchard_aware_claim {
            compatibility = compatibility
                .with_orchard_aware_bridge_claim_activation_height(Some(block.header.height));
            return Ok(execute_asset_transaction_with_compatibility_and_orchard(
                genesis,
                ledger,
                transaction,
                block.header.height,
                compatibility,
                orchard_balances,
            ));
        }
        return Ok(execute_asset_transaction_with_replay_compatibility(
            genesis,
            ledger,
            transaction,
            block.header.height,
            compatibility,
        ));
    }
    if archived_wan_devnet2_disabled_live_value_route_allowed(genesis, block, transaction) {
        let compatibility = asset_execution_compatibility_with_chain_activation(
            AssetExecutionCompatibility::strict()
                .with_legacy_pftl_uniswap_disabled_live_value_replay(),
            genesis,
            governance,
        );
        return Ok(execute_asset_transaction_with_replay_compatibility(
            genesis,
            ledger,
            transaction,
            block.header.height,
            compatibility,
        ));
    }
    if archived_wan_devnet2_incremental_age_release_allowed(genesis, block, transaction) {
        let compatibility = asset_execution_compatibility_with_chain_activation(
            AssetExecutionCompatibility::strict().with_incremental_age_release_replay(),
            genesis,
            governance,
        );
        return Ok(execute_asset_transaction_with_replay_compatibility(
            genesis,
            ledger,
            transaction,
            block.header.height,
            compatibility,
        ));
    }
    if archived_wan_devnet_legacy_nav_profile_id_allowed(genesis, block) {
        let compatibility = if archived_wan_devnet_legacy_domainless_withdrawal_packet_emit_allowed(
            genesis,
            block,
            transaction,
        ) {
            AssetExecutionCompatibility::wan_devnet_legacy_replay()
        } else {
            AssetExecutionCompatibility::wan_devnet_legacy_nav_replay()
        };
        let compatibility =
            asset_execution_compatibility_with_chain_activation(compatibility, genesis, governance);
        if let Some(signing_bytes) =
            verified_legacy_wan_asset_transaction_signing_bytes(transaction)
        {
            let Some(receipt_id) = block.receipt_ids.get(receipt_index) else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "block {} missing receipt id for legacy asset transaction at index {receipt_index}",
                        block.header.height
                    ),
                ));
            };
            return Ok(
                execute_asset_transaction_with_replay_preimage_and_compatibility(
                    genesis,
                    ledger,
                    transaction,
                    block.header.height,
                    receipt_id.clone(),
                    &signing_bytes,
                    compatibility,
                ),
            );
        }
        return Ok(execute_asset_transaction_with_replay_compatibility(
            genesis,
            ledger,
            transaction,
            block.header.height,
            compatibility,
        ));
    }
    if archived_wan_devnet_legacy_cash_omitted_sp1_nav_allowed(genesis, block, transaction) {
        let compatibility = asset_execution_compatibility_with_chain_activation(
            AssetExecutionCompatibility::wan_devnet_legacy_cash_omitted_sp1_replay(),
            genesis,
            governance,
        );
        return Ok(execute_asset_transaction_with_replay_compatibility(
            genesis,
            ledger,
            transaction,
            block.header.height,
            compatibility,
        ));
    }

    if let Some(receipt) =
        governed_vault_bridge_route_rejection(transaction, governance, ledger, block.header.height)
    {
        return Ok(receipt);
    }

    let mut compatibility =
        asset_execution_compatibility_for_genesis_and_governance(genesis, governance);
    compatibility.allow_legacy_base_only_vault_reserve_supply =
        archived_pfeth_base_only_reserve_allowed(genesis, block, transaction);
    // Replay must receive the same shielded supply as live execution. The
    // governed activation inside the executor retains pre-activation semantics.
    Ok(execute_asset_transaction_with_compatibility_and_orchard(
        genesis,
        ledger,
        transaction,
        block.header.height,
        compatibility,
        orchard_balances,
    ))
}

// Release ef2dec31 checked base-only supply; 1bcd0f0d changed new execution
// to family supply. These two exact, certified, unfinalized reserve packets
// predate that change. Replay re-executes the old calculation, still checking
// signatures, receipts, backing, every state root and the complete block chain.
// No height range, new transaction or other genesis can select this rule.
fn archived_pfeth_base_only_reserve_allowed(
    genesis: &Genesis,
    block: &BlockRecord,
    transaction: &SignedAssetTransaction,
) -> bool {
    if genesis.chain_id != "postfiat-wan-devnet-2"
        || genesis_hash(genesis) != "ce22ca8c932da0998b484483a09647138a30e0bf44408dd49a8d6d452787ad25521aff3ed334da07e150a7233a3e90a9"
        || block.header.batch_kind != BATCH_KIND_TRANSPARENT
        || block.header.receipt_count != 1
        || block.receipt_ids.len() != 1
        || !matches!(&transaction.unsigned.operation, AssetTransactionOperation::NavReserveSubmit(_))
    {
        return false;
    }
    let tx_id = postfiat_execution::asset_transaction_tx_id(transaction);
    const PACKETS: &[(u64, &str, &str, &str, &str)] = &[
        (962,
            "c6b83fb578782d83fab3af54707b5ff5941a5082505e7da09a1fe5f5a0d9cf215f2b1767a9e47d35e452a027938ed7ef",
            "8beeb255c8b49383400eeb6a8ff3ff599ab735a9d0e29cbfd7f123ad25cc7196296fa62ac18e9098cf582227ef4bf3e9",
            "a45f22378bc912e45730184151515605a35bc5dfc2deb3f3aa9adbb2340da9e2a173d166e791174841ae19e693c1eaf9",
            "8acd66d1ac46597b20045928462bdf5e5ab581bc7a5d7480e68e93b6b384421d37be9ea334022b141c419a087cdcf814"),
        (967,
            "1d14ea10cd5b4c50d327011a181cd7e40be823faa9cbfdc325065bf205aa8a292791881c4151673e09f1011ca2fc16ed",
            "d49e6becb1f1d0a3e304d6d1f20371fcfe7a42eb212f11672d16b43d6636bff941c1fcabb7c70c7c019520233bae9adf",
            "8bc78375cebc3dbc082f7ff65017ad8cfe6a240cb50df304e9faca365956d37bcd82167b348bf06fae33082239b1f4e6",
            "8fb66f6863220a89338b03bef9750a8b8eb93e2c50374bd632dabc3e3ae3598bffb748e0547fde19f85144bb453398e0"),
    ];
    PACKETS
        .iter()
        .any(|(height, batch_id, block_hash, state_root, receipt_id)| {
            block.header.height == *height
                && block.header.batch_id == *batch_id
                && block.header.block_hash == *block_hash
                && block.header.state_root == *state_root
                && block.receipt_ids[0] == *receipt_id
                && tx_id == *receipt_id
        })
}

fn archived_wan_devnet2_disabled_live_value_route_allowed(
    genesis: &Genesis,
    block: &BlockRecord,
    transaction: &SignedAssetTransaction,
) -> bool {
    let operation = match &transaction.unsigned.operation {
        AssetTransactionOperation::PftlUniswapPrimarySubscribe(_) => "primary_subscribe",
        AssetTransactionOperation::PftlUniswapExportDebit(_) => "export_debit",
        AssetTransactionOperation::PftlUniswapDestinationConsume(_) => "destination_consume",
        _ => return false,
    };
    archived_wan_devnet2_disabled_live_value_route_identity_allowed(
        genesis,
        block,
        &asset_transaction_tx_id(transaction),
        operation,
    )
}

pub(super) fn archived_wan_devnet2_disabled_live_value_route_identity_allowed(
    genesis: &Genesis,
    block: &BlockRecord,
    tx_id: &str,
    operation: &str,
) -> bool {
    let expected = match block.header.height {
        304 => (
            "5bafceed094b192308fee657bbf0cb643f9d1f434a19b8efd9492177bccc21b0676147e0aeae2234a3abb2f806021ff6",
            "325a75211f6927fd23baebc9185363de27adf17c57693758c2405286cb2d275b4f5a24d12a6ee641d4f406bd91f2ab3c",
            "primary_subscribe",
        ),
        305 => (
            "0c95f092894438e363a220632a94745366af1e02224af2675b9aade4615decae46b8be55c6796dd5eac9e12911f555d9",
            "8cb04e83136f5799990e457aec0a42083d1cb2ff5ecd683d00c56552bb75471fc6e5b47fdfb6498befacfcb5d8063e15",
            "export_debit",
        ),
        306 => (
            "45b5893bf557ee59d9b4385fea2ae27b1222bfc00192162f64111da3e5a875d9634c1ab9bd4b60b7ccf0ee22c815045a",
            "ca3809d91d958e98953a1d0a41a7023396dead48e4d15acd9f0753590219db816d4895932fe1d31b7e547138da0bc18f",
            "destination_consume",
        ),
        _ => return false,
    };
    genesis.chain_id == "postfiat-wan-devnet-2"
        && block.header.batch_id == expected.0
        && block.receipt_ids.as_slice() == [expected.1]
        && tx_id == expected.1
        && operation == expected.2
}

fn archived_wan_devnet2_incremental_age_release_allowed(
    genesis: &Genesis,
    block: &BlockRecord,
    transaction: &SignedAssetTransaction,
) -> bool {
    archived_wan_devnet2_incremental_age_release_identity_allowed(
        genesis,
        block,
        &asset_transaction_tx_id(transaction),
        matches!(
            transaction.unsigned.operation,
            AssetTransactionOperation::VaultBridgeFastIngressLifecycle(_)
        ),
    )
}

pub(super) fn archived_wan_devnet2_incremental_age_release_identity_allowed(
    genesis: &Genesis,
    block: &BlockRecord,
    tx_id: &str,
    is_fast_ingress_lifecycle: bool,
) -> bool {
    const BATCH_ID: &str =
        "e0bd2eca7b23294afd24dae19b535fbcc8ef26159b5718dac02b30918d5f7d36418fd53114b072c48e39d816c8ad243c";
    const TX_ID: &str =
        "6a93f92d067fe32acac2a04afcddfa017324102d2c3ccb73c4f0d1e0e13710c97ab2922e114a5dadf28ad0f8d4cb4f49";
    genesis.chain_id == "postfiat-wan-devnet-2"
        && block.header.height == 170
        && block.header.batch_id == BATCH_ID
        && block.receipt_ids.as_slice() == [TX_ID]
        && tx_id == TX_ID
        && is_fast_ingress_lifecycle
}

fn archived_wan_devnet2_legacy_non_nav_spread_claim_allowed(
    genesis: &Genesis,
    block: &BlockRecord,
    transaction: &SignedAssetTransaction,
) -> bool {
    archived_wan_devnet2_legacy_non_nav_spread_supply_check_allowed(genesis, block)
        && matches!(
            transaction.unsigned.operation,
            AssetTransactionOperation::VaultBridgeDepositClaim(_)
        )
}

fn archived_wan_devnet2_orchard_aware_bridge_claim_allowed(
    genesis: &Genesis,
    block: &BlockRecord,
    transaction: &SignedAssetTransaction,
) -> bool {
    archived_wan_devnet2_orchard_aware_bridge_claim_identity_allowed(
        genesis,
        block,
        matches!(
            transaction.unsigned.operation,
            AssetTransactionOperation::VaultBridgeDepositClaim(_)
        ),
    )
}

pub(super) fn archived_wan_devnet2_orchard_aware_bridge_claim_identity_allowed(
    genesis: &Genesis,
    block: &BlockRecord,
    is_vault_bridge_deposit_claim: bool,
) -> bool {
    const ARCHIVED_CLAIMS: &[(u64, &str, &str, &str, &str)] = &[
        (
            779,
            "7f503168661e3a74a21d11f28a0c9a3b53504ca5f64ab5e438dd65db59b82ee0b2fd7f0c9480e16625581344679303ec",
            "866bdb4b0f71b57b8922a7f8fa265e64be7c1b5726b9386c7f0a0e10b948cd0883043055666502be22ee7d4dfea072e1",
            "2a2a9bf6a7aca98b45e9daadd9b233045ffc225a26eda380233964a56c6e894ce598a198279a24bc52386fc597777b71",
            "46dde341b0a5eb6dc9359e40bfbf0cc7f7dd489b9fc2bb915c17a8948f675917e635cf05557a5a53944039c7771b9afd",
        ),
        (
            798,
            "22c040bd695e69bc9e3c3529d4e2ce9fd8823c60229b95eb0d911f259a84a2328fdbdc2f1f2f25cda0e33aa3cb03b7f6",
            "e5a40de9636c7916f320095ec810f460e67d70e2ad539476837a1f54a5e9cd1aaef37b510816f0c61b3f0bfc52e606f7",
            "d5a1c417fd38a1d0d2d756f6ad2db26f9d91cce750785e184dd0e248e152a2261d024ee845d4209d418313ffee5b44f9",
            "860e0f119d63723728526797c37f95ba40823d077939004d8467a618e5c657d3e2cee507dfc5e7a1f12657c47af9f3ca",
        ),
        (
            803,
            "a99df42c93f7f4ce439635abc770ae69675c46141f96c64497505b2c889f9b8bfcdc3a9f7eed3866bbb8d6a54c21ef41",
            "df0c69990676a088f496d56df75b4d0913d21f940a4073797022212986103ac96963adabeab3ddac2116e293ea266229",
            "af2ae716a63bb30cb4da41091a5fa99c1afb80cf625222e6dc7eda3cdd14eabe49292477dcf95578425dd8364822d3f4",
            "debc3100cb7fd6ccea6fe7191ad1e69804d6630efc3f858868545f836e8b4b2e4c7d395e70aca6907a57a032391dd038",
        ),
        (
            814,
            "8258fc310d30031aed66381b5baf6170212c728bdbcb48bc358e94e6abc56597f2bf1bce303fd9be93f9fb6019ac9e54",
            "ffe93862ab226c735a2ee205aa6baf7cae23ae8ced437e115f1d67108ff615e92a9883c64b7df1d45b40c5270f4f84ee",
            "8ecdb30af9d58aedfe5638f8e5e016928226702a2dc78464ee83d7a1cea7c39095430de4dcbd61821042bed5e269697b",
            "e31c2856843d31f2391020d4fa08cffaded5013553f06b8edca2ca87f5707c95332b5e279708ac7b69e590f4e383afc8",
        ),
        (
            825,
            "3d1e8f94749159ecf376da3e2ff2150c9a69742299b1100ff8f820ead8d5df6e565dc9b40e6bcf2f5a5c6952e3f3f731",
            "4eb58508409980205adfa60eb846883c74f0045c751e560e799800d6137757c88dd969606936c8eef88e301afa88b96e",
            "402ddf1ba58c83938c74d927d9e0d3988a80850bd81a70ea71f62257801003e6251d4c6d77e1fb5ce76bdc9377452080",
            "42fea35a210f45a5d7109578284521a0b432734f6c8e64a08a1edcd61282ce36cd6657fa02f4e13c02195752a280278c",
        ),
        (
            836,
            "50dbb7c94c70252b2a0b032c9dedc7ecfc219f2ff489c7ab07cc1bb8c87e43df299764c6d1ea54d044a85dcdded8853e",
            "229d4a401bb58c5dd9c823a6e45ac812eed0203cc00125886497fe209f6e8012bcf7fff2a2eed6cc12d8329268aba4f6",
            "bd34512c026330c760e7c8700ab1cf0dcdfe4ac0892be99b6bc97e1ee9e74e23b84767c6b7f314970a28e7d521e4ab20",
            "1ededdbc8e51e35f2c89c5774f55d593233a9f00354d3a11760f7402ed5e4f5d17465a00fa8e4b9199c963068d5a09df",
        ),
        (
            847,
            "190f50796f81fc1144ac037e2a2a99051b0af8c4b3a49704a9edc3c2268b19f68d57e577fda6661ba291841281128a5f",
            "dbcb5d2995e5944ca340794b8afb443c8dcff5a95dd387dd055b18ee8161d1c3fa8061861aed898a03a6f40bef169829",
            "cbc0185650ecfc3498ef3c7b59dd05b650e918b2ee7679a9bdacb477ca8b9cd963e91710802983e282e946eca922a177",
            "c234668a61434b5e5fd4ecbf9983e3e5eda078a14f94c75d001a341b4beb43ac8b9a10522b30404af73b5c849a17a9e3",
        ),
        (
            858,
            "de6dcd069dac6b6f884ed0d22028791cb624aba71227e48f93e780680eaa9e2ac6b80b8925d7ed1c193a3659ceff6065",
            "8573e09b5fef8319183217e2e90fdecb64e89014eea6eb320f3a89a1d5fb43b3d427fd817d9fa047925d1d9cf9b5fe41",
            "6ac9bb1e0478585c440541ab9da16b0f4c288b2edf4d0c133eb6c14967b9098f218e3e98e91bbb5334ebed35f7ddabe0",
            "a74474afc815f3cdd5fbfba80405932dec67e41b9a17c608127eb26b23ba17a302e3b4ae6ca193167501bf646472680c",
        ),
        (
            878,
            "7e3293c9f599ccff3ae077da193aa9de7d632539dc96e5a17b1298fc6cc4d3a6511bfa03d59df5620c7ae2f94d6415b2",
            "3916cfe0fcba390c4c9705e5fade7f7fe495128c2af6df7c8ad863fa6c5598cd3a51c3e8a6e5a5587daf886be6a623fc",
            "41bb05ac4259a00b79fce2ef13f36115060b58bd528a051e5aeb22878d822fc6a6958d274913493eee6a33600aeb264f",
            "3e87d9ec1464dadd7d3c78673417bbf22b84f1c55e435761105b3dbd96ed839a12f352754194cae55630a2639a0877ee",
        ),
        (
            906,
            "c3956e2d6d7285de4222632144f2d5038c5a7e83beb899b6234f8afc44255674cbb495f00ebc9559f4d78334bb41cbfd",
            "e57bd766ba843e9e30a908451874a50e3e9fd1e13e23830844808a105b54442a4cd50722a7ae29cdeb539ba42c1b0a94",
            "d62ec7003ed36a90c767cbf6cf306184258104b5b0d2a72fe2bdb78f90e7f0c018042398cbfd319824ddb40d724d2cce",
            "60b6a5dc308b5665408336ff16d2b4f042112556e587394c517c59290cc871d93d29cb8429e617aa8c3e904eaeafa031",
        ),
    ];

    genesis.chain_id == "postfiat-wan-devnet-2"
        && is_vault_bridge_deposit_claim
        && ARCHIVED_CLAIMS
            .iter()
            .any(|(height, block_hash, batch_id, state_root, receipt_id)| {
                block.header.height == *height
                    && block.header.block_hash == *block_hash
                    && block.header.batch_id == *batch_id
                    && block.header.state_root == *state_root
                    && block.receipt_ids.as_slice() == [*receipt_id]
            })
}

/// `genesis` gives the lane rules their genesis policies and the amendment
/// checks the consensus v2 activation: a block executes with it and the ledger.
pub(super) fn execute_governance_batch(
    governance: &mut GovernanceState,
    ledger: Option<&mut LedgerState>,
    genesis: Option<&Genesis>,
    batch: &GovernanceActionBatch,
    block_height: u64,
) -> Vec<Receipt> {
    execute_governance_batch_with_replay(
        governance,
        ledger,
        genesis,
        batch,
        block_height,
        false,
        &[],
        None,
    )
}

#[cfg(test)]
pub(super) fn execute_archived_governance_batch(
    governance: &mut GovernanceState,
    ledger: Option<&mut LedgerState>,
    genesis: Option<&Genesis>,
    batch: &GovernanceActionBatch,
    block_height: u64,
) -> Vec<Receipt> {
    execute_governance_batch_with_replay(
        governance,
        ledger,
        genesis,
        batch,
        block_height,
        true,
        &[],
        None,
    )
}

/// An archived governance batch executed with no ledger, as the certificate
/// replay does: the genesis lanes stand in for the ledger's lanes, so a release
/// cap amendment for a lane genesis does not configure is refused as at block
/// execution and both governance states agree.
#[cfg(test)]
pub(super) fn execute_ledgerless_archived_governance_batch(
    governance: &mut GovernanceState,
    genesis: &Genesis,
    batch: &GovernanceActionBatch,
    block_height: u64,
) -> Vec<Receipt> {
    execute_governance_batch_with_replay(
        governance,
        None,
        Some(genesis),
        batch,
        block_height,
        true,
        &[],
        None,
    )
}

/// The account envelope carries raw key and signature bytes. The legacy action
/// body retains its existing encoding.
fn governance_relay_minimum(batch: &GovernanceActionBatch, v1: bool) -> Result<u64, String> {
    let Some(approval) = &batch.root_approval else {
        return Ok(0);
    };
    let Some(fee) = &approval.relay_fee else {
        return Ok(0);
    };
    let length = serde_json::to_vec(batch).map_err(|e| e.to_string())?.len();
    if v1 {
        use postfiat_execution::fee_schedule_v1::{minimum_fee_v1, SigScheme, TxFamily, TxMetrics};
        let root = SigScheme::SlhDsaRoot.fee();
        let mut work = u128::from(root) * approval.witnesses.len() as u128
            + u128::from(SigScheme::for_algorithm(&fee.scheme, false).fee());
        for signed in batch
            .fastswap_bootstraps
            .iter()
            .flat_map(|b| &b.payload.issuer_approvals)
        {
            use postfiat_types::FastSwapOwnerAuthority::*;
            work += u128::from(match signed.instruction.authority {
                Everyday { .. } => SigScheme::for_algorithm(&signed.algorithm_id, false).fee(),
                Dual { .. } => SigScheme::SlhDsaRootWithEveryday.fee(),
                Recovery { .. } => root,
            });
        }
        return minimum_fee_v1(&TxMetrics {
            governance_work: work.try_into().map_err(|_| "governance work overflow")?,
            amendment_count: batch.amendments.len() as u64,
            ..TxMetrics::new(TxFamily::GovernanceRelayedBatch, length as u64)
        })
        .ok_or_else(|| "governance fee overflow".into());
    }
    let hex_overhead = approval
        .witnesses
        .iter()
        .map(|member| member.signature_hex.len() / 2)
        .sum::<usize>()
        + fee.public_key_hex.len() / 2
        + fee.signature_hex.len() / 2;
    let raw_bytes = length
        .checked_sub(hex_overhead)
        .ok_or("invalid governance fee envelope")?;
    let bytes_fee = raw_bytes
        .div_ceil(postfiat_execution::TRANSFER_FEE_BYTE_QUANTUM)
        .max(1) as u64;
    let work = crate::account_block_budget::governance_work(batch);
    Ok(bytes_fee * postfiat_execution::TRANSFER_FEE_PER_QUANTUM + work)
}

/// Compute the fee payer's next account without publishing a partial governance action.
pub(super) fn governance_relay_account(
    genesis: &Genesis,
    ledger: &LedgerState,
    batch: &GovernanceActionBatch,
    height: u64,
) -> Result<Option<postfiat_types::Account>, String> {
    let Some(fee) = batch
        .root_approval
        .as_ref()
        .and_then(|approval| approval.relay_fee.as_ref())
    else {
        return Ok(None);
    };
    let mut payer = ledger
        .account(&fee.payer)
        .cloned()
        .ok_or("missing governance fee payer")?;
    payer.balance = payer
        .balance
        .checked_sub(fee.fee)
        .filter(|n| *n >= postfiat_execution::ACCOUNT_RESERVE)
        .ok_or("governance relay fee exceeds available balance")?;
    if fee.scheme == postfiat_types::root_accounts::ROOT.algorithm_id() {
        #[cfg(feature = "new-devnet-accounts")]
        {
            let hash = genesis
                .root_account_hash
                .ok_or("root-account genesis required")?;
            postfiat_execution::root_accounts::authorize_recovered_relay(
                hash, ledger, &mut payer, fee, height,
            )?;
            return Ok(Some(payer));
        }
        #[cfg(not(feature = "new-devnet-accounts"))]
        return Err("root-account profile required".into());
    }
    let suite = postfiat_types::root_accounts::everyday_scheme(&fee.scheme)
        .ok_or("unknown governance relay scheme")?;
    if !ledger.allows_appointment(suite, height) {
        return Err("governance relay suite retired".into());
    }
    let auth = payer
        .root_authority
        .as_mut()
        .ok_or("no appointed governance fee payer")?;
    if auth.epoch != fee.epoch
        || auth.everyday_scheme != fee.scheme
        || payer.public_key_hex.as_ref() != Some(&fee.public_key_hex)
        || payer.sequence.checked_add(1) != Some(fee.sequence)
    {
        return Err("governance fee payer epoch, key or spend sequence differs".into());
    }
    auth.spending = auth
        .spending
        .after_debit(
            height,
            genesis
                .account_window_blocks
                .map_or(100, |width| width.get()),
            fee.fee.into(),
        )
        .map_err(str::to_owned)?;
    payer.sequence = fee.sequence;
    Ok(Some(payer))
}

pub(super) fn verify_account_governance(
    genesis: &Genesis,
    state: &GovernanceState,
    batch: &GovernanceActionBatch,
    height: u64,
) -> Result<(), String> {
    let policy = crate::cobalt_authority::active(genesis, height);
    if !policy
        && batch.root_approval.as_ref().is_some_and(|a| {
            matches!(
                a.lane_control,
                Some(postfiat_types::root_accounts::LaneControlChange::StopPrepare { .. })
            )
        })
    {
        return Err("prepare stop requires validator policy".into());
    }
    let Some(initial) = &genesis.account_governance else {
        if genesis.root_account_hash.is_some() || batch.root_approval.is_some() {
            return Err("root account governance requires a genesis roster".into());
        }
        return Ok(());
    };
    let hash = genesis
        .root_account_hash
        .ok_or("root account profile required")?;
    let approval = batch
        .root_approval
        .as_ref()
        .ok_or("missing hash-based governance approval")?;
    if !postfiat_types::root_accounts::governance_work_fits(
        approval.witnesses.len(),
        genesis.account_verification_units,
    ) || approval.next_roster.as_ref().is_some_and(|next| {
        !postfiat_types::root_accounts::governance_work_fits(
            usize::from(next.threshold),
            genesis.account_verification_units,
        )
    }) {
        return Err(
            "governance witnesses or successor quorum exceed the verification budget".into(),
        );
    }
    if let Some(fee) = &approval.relay_fee {
        let v1 = postfiat_types::fee_schedule_v1_activation_height(genesis, state)
            .is_some_and(|h| height >= h);
        if fee.fee < governance_relay_minimum(batch, v1)? {
            return Err("governance relay fee below signed size and verification minimum".into());
        }
    }
    crate::account_block_budget::check_total(
        genesis,
        0,
        crate::account_block_budget::governance_work(batch),
    )
    .map_err(|error| error.to_string())?;
    let digest = hex_to_bytes(&genesis_hash(genesis))
        .map_err(|e| e.to_string())?
        .try_into()
        .map_err(|_| "invalid genesis digest length")?;
    if let Some(stop) = approval.retire_everyday_at {
        if stop <= height
            || state
                .everyday_retirement_height
                .is_some_and(|old| old <= height || stop > old)
        {
            return Err("account retirement must be future and cannot be postponed".into());
        }
    }
    let cutoff = approval
        .retire_everyday_at
        .or(state.everyday_retirement_height);
    for bootstrap in &batch.fastpay_recovery_bootstraps {
        let lane = bootstrap
            .payload
            .policy
            .retired_schemes
            .get(postfiat_types::root_accounts::EVERYDAY.algorithm_id())
            .copied();
        if lane != cutoff {
            return Err("FastPay policy must use the account retirement height".into());
        }
    }
    approval.validate_parameters(
        state.account_parameters.as_ref(),
        state.scheduled_lane_control.as_ref(),
        cutoff,
        height,
    )?;
    if policy {
        if !approval.witnesses.is_empty()
            || approval.next_roster.is_some()
            || approval.roster_effective_height.is_some()
            || approval.cancel_roster_nonce.is_some()
            || batch
                .validator_decision_v2
                .as_ref()
                .is_none_or(|v| v.nonce != approval.nonce)
            || approval.inclusion_height != height
            || state.profile_governance_nonce.checked_add(1) != Some(approval.nonce)
        {
            return Err("account policy requires the next validator decision".into());
        }
        if let Some(fee) = &approval.relay_fee {
            let mut payer = batch.clone();
            payer.batch_id.clear();
            payer
                .validator_decision_v2
                .as_mut()
                .unwrap()
                .approvals
                .clear();
            payer.root_approval.as_mut().unwrap().inclusion_height = 0;
            let body = postfiat_types::root_accounts::governance_body(hash, &digest, &payer)?;
            fee.verify(&body)?;
        }
        return Ok(());
    }
    approval.validate_schedule(state.scheduled_account_roster.as_ref(), height)?;
    let roster = state
        .scheduled_account_roster
        .as_ref()
        .filter(|row| row.height <= height)
        .map(|row| &row.roster)
        .or(state.account_governance_roster.as_ref())
        .unwrap_or(initial);
    let body = postfiat_types::root_accounts::governance_body(hash, &digest, batch)?;
    approval.verify(roster, state.account_governance_nonce, height, &body)?;
    if let Some(fee) = &approval.relay_fee {
        fee.verify(&body)?;
    }
    Ok(())
}

pub(super) fn execute_governance_batch_with_replay(
    governance: &mut GovernanceState,
    ledger: Option<&mut LedgerState>,
    genesis: Option<&Genesis>,
    batch: &GovernanceActionBatch,
    block_height: u64,
    historical_replay: bool,
    orchard_balances: &[postfiat_types::AssetOrchardAssetBalance],
    registry: Option<&ValidatorRegistry>,
) -> Vec<Receipt> {
    execute_authorized_governance(
        governance,
        ledger,
        genesis,
        batch,
        block_height,
        historical_replay,
        orchard_balances,
        registry,
        "",
        None,
    )
}

pub(super) fn execute_authorized_governance(
    governance: &mut GovernanceState,
    ledger: Option<&mut LedgerState>,
    genesis: Option<&Genesis>,
    batch: &GovernanceActionBatch,
    block_height: u64,
    historical_replay: bool,
    orchard_balances: &[postfiat_types::AssetOrchardAssetBalance],
    registry: Option<&ValidatorRegistry>,
    parent: &str,
    decision: Option<crate::cobalt_authority::Verified<'_>>,
) -> Vec<Receipt> {
    let active = genesis.is_some_and(|g| crate::cobalt_authority::active(g, block_height));
    if active != decision.is_some()
        || active
            != (batch.validator_decision_v1.is_some() || batch.validator_decision_v2.is_some())
        || decision
            .as_ref()
            .is_some_and(|d| !d.matches(governance, batch, block_height, parent))
    {
        return vec![Receipt::rejected(
            batch.batch_id.clone(),
            "governance_approval_refused",
            "missing or stale validator approval",
        )];
    }
    let registry = decision.as_ref().map(|d| &d.registry).or(registry);
    if genesis.is_some_and(|g| fee_schedule_v1::active(g, governance, block_height)) {
        if let Err(code) = fee_schedule_v1::governance_gate(batch) {
            return vec![Receipt::rejected(batch.batch_id.clone(), code, code)];
        }
    }
    let uses_profile_governance =
        active || batch.validator_change.is_some() || batch.profile_approval.is_some();
    if batch.validator_change.is_some() && batch.root_approval.is_some() {
        return vec![Receipt::rejected(
            batch.batch_id.clone(),
            "account_governance_refused",
            "validator change cannot carry account root approval",
        )];
    }
    if let Some(domain) = genesis {
        if !uses_profile_governance || batch.root_approval.is_some() {
            if let Err(error) = verify_account_governance(domain, governance, batch, block_height) {
                return vec![Receipt::rejected(
                    batch.batch_id.clone(),
                    "account_governance_refused",
                    error,
                )];
            }
        }
    } else if batch.root_approval.is_some() || governance.account_governance_nonce != 0 {
        return vec![Receipt::rejected(
            batch.batch_id.clone(),
            "account_governance_refused",
            "missing genesis",
        )];
    }
    if let Some(approval) = &batch.root_approval {
        if ledger.is_none() && (approval.relay_fee.is_some() || approval.lane_control.is_some()) {
            return vec![Receipt::rejected(
                batch.batch_id.clone(),
                "account_governance_refused",
                "governance relay or lane action requires the account ledger",
            )];
        }
        let mut shadow = governance.clone();
        if shadow
            .scheduled_account_roster
            .as_ref()
            .is_some_and(|row| row.height <= block_height)
        {
            shadow.account_governance_roster =
                shadow.scheduled_account_roster.take().map(|row| row.roster);
        }
        if approval.cancel_roster_nonce.is_some() {
            shadow.scheduled_account_roster = None;
        }
        let mut shadow_ledger = ledger.as_deref().cloned();
        if let (Some(domain), Some(snapshot)) = (genesis, shadow_ledger.as_mut()) {
            match governance_relay_account(domain, snapshot, batch, block_height) {
                Ok(Some(payer)) => {
                    let address = payer.address.clone();
                    *snapshot
                        .account_mut(&address)
                        .expect("existing relay payer") = payer;
                }
                Ok(None) => (),
                Err(error) => {
                    return vec![Receipt::rejected(
                        batch.batch_id.clone(),
                        "account_governance_refused",
                        error,
                    )]
                }
            }
        }
        let mut receipts = execute_governance_actions(
            &mut shadow,
            shadow_ledger.as_mut(),
            genesis,
            batch,
            block_height,
            historical_replay,
            orchard_balances,
            registry,
        );
        if let Some(rejected) = receipts.iter().find(|r| !r.accepted) {
            return vec![Receipt::rejected(
                batch.batch_id.clone(),
                "account_governance_refused",
                rejected.message.clone(),
            )];
        }
        let policy_receipt_id = |role: &[u8]| {
            if batch.account_policy_action_count() == 1 {
                batch.batch_id.clone()
            } else {
                let hash = genesis
                    .and_then(|g| g.root_account_hash)
                    .expect("verified account governance");
                bytes_to_hex(&hash.digest(&[
                    b"postfiat.account.policy.receipt.v1",
                    batch.batch_id.as_bytes(),
                    role,
                ]))
            }
        };
        if let Some(change) = &approval.lane_control {
            let state = shadow_ledger
                .as_mut()
                .expect("lane schedule has an account ledger");
            let applied = match change {
                postfiat_types::root_accounts::LaneControlChange::StopPrepare {
                    committee,
                    policy_epoch,
                } if active => postfiat_execution::fastswap_control::stop_prepares(
                    state,
                    committee,
                    *policy_epoch,
                    block_height,
                ),
                _ => change.apply(state, approval.nonce, block_height),
            };
            if let Err(reason) = applied {
                return vec![Receipt::rejected(
                    batch.batch_id.clone(),
                    "account_governance_refused",
                    reason,
                )];
            }
            shadow
                .scheduled_lane_control
                .clone_from(&state.scheduled_lane_control);
            receipts.push(Receipt::accepted(
                policy_receipt_id(b"lane-control"),
                "lane control schedule updated",
            ));
        }
        if let Some(cancel) = approval.cancel_parameter_nonce {
            if shadow
                .scheduled_lane_control
                .as_ref()
                .is_some_and(|row| row.governance_nonce == cancel)
            {
                shadow.scheduled_lane_control = None;
                if let Some(state) = shadow_ledger.as_mut() {
                    state.scheduled_lane_control = None;
                }
            } else {
                shadow.account_parameters = None;
                if let Some(state) = shadow_ledger.as_mut() {
                    state.account_parameters = None;
                }
            }
        }
        if let Some(next) = &approval.successor {
            let row = postfiat_types::root_accounts::ScheduledAccountParameters {
                nonce: approval.nonce,
                successor: next.clone(),
            };
            shadow.account_parameters = Some(row.clone());
            if let Some(state) = shadow_ledger.as_mut() {
                state.account_parameters = Some(row);
            }
            receipts.push(Receipt::accepted(
                policy_receipt_id(b"successor"),
                "everyday successor scheduled",
            ));
        }
        if let Some(stop) = approval.retire_everyday_at {
            shadow.everyday_retirement_height = Some(stop);
            if let Some(state) = shadow_ledger.as_mut() {
                state.everyday_retirement_height = Some(stop);
                if let Some(policy) = &mut state.fastpay_recovery_policy {
                    policy.retired_schemes.insert(
                        postfiat_types::root_accounts::EVERYDAY
                            .algorithm_id()
                            .into(),
                        stop,
                    );
                }
            }
            receipts.push(Receipt::accepted(
                policy_receipt_id(b"retirement"),
                "everyday scheme retirement scheduled",
            ));
        }
        if let Some(next) = &approval.next_roster {
            shadow.scheduled_account_roster =
                Some(postfiat_types::root_accounts::ScheduledGovernanceRoster {
                    nonce: approval.nonce,
                    height: approval
                        .roster_height()
                        .expect("validated future roster height"),
                    roster: next.clone(),
                });
            receipts.push(Receipt::accepted(
                policy_receipt_id(b"roster"),
                "governance roster change scheduled",
            ));
        }
        if receipts.is_empty() {
            return vec![Receipt::rejected(
                batch.batch_id.clone(),
                "empty_governance_batch",
                "no governance action",
            )];
        }
        if let Some(fee) = &approval.relay_fee {
            let receipt = &mut receipts[0];
            receipt.fee_charged = fee.fee;
            receipt.fee_burned = fee.fee;
            let v1 = genesis
                .and_then(|g| postfiat_types::fee_schedule_v1_activation_height(g, governance))
                .is_some_and(|h| block_height >= h);
            receipt.minimum_fee =
                governance_relay_minimum(batch, v1).expect("validated governance relay minimum");
            receipt.account_reserve = postfiat_execution::ACCOUNT_RESERVE;
        }
        if !active {
            shadow.account_governance_nonce = approval.nonce;
        }
        *governance = shadow;
        if let (Some(state), Some(after)) = (ledger, shadow_ledger) {
            *state = after;
        }
        return receipts;
    }
    execute_governance_actions(
        governance,
        ledger,
        genesis,
        batch,
        block_height,
        historical_replay,
        orchard_balances,
        registry,
    )
}

fn apply_governance_amendments(
    governance: &mut GovernanceState,
    mut ledger: Option<&mut LedgerState>,
    genesis: Option<&Genesis>,
    batch: &GovernanceActionBatch,
    block_height: u64,
    orchard_balances: &[postfiat_types::AssetOrchardAssetBalance],
    receipts: &mut Vec<Receipt>,
    reject_quota: Option<&'static str>,
) -> Result<(), postfiat_types::pq_proof_quota::PqQuotaError> {
    let genesis_lanes = genesis.map(Genesis::external_lanes);
    for amendment in &batch.amendments {
        let quota = postfiat_types::is_pq_quota_governance_kind(&amendment.kind);
        if let Some(code) = reject_quota.filter(|_| quota) {
            receipts.push(Receipt::rejected(
                amendment.amendment_id.clone(),
                code,
                code,
            ));
            continue;
        }
        if batch
            .storage_commitment_activations
            .iter()
            .any(|record| record.authorization_amendment_id == amendment.amendment_id)
            || batch
                .storage_commitment_cancellations
                .iter()
                .any(|record| record.authorization_amendment_id == amendment.amendment_id)
        {
            if quota {
                return Err(postfiat_types::pq_proof_quota::PqQuotaError::GovernanceOrder);
            }
            // Storage activation/cancellation is atomic with its authorization
            // amendment. The dedicated loop below either applies both state
            // changes or neither one and emits one literal receipt.
            continue;
        }
        if let Some((code, message)) =
            governance_amendment_rejection_with_genesis(amendment, block_height, genesis)
                .or_else(|| {
                    bridge_amendment_rejection(
                        governance,
                        ledger.as_deref(),
                        genesis,
                        amendment,
                        block_height,
                    )
                })
                .or_else(|| {
                    external_lane_committee_amendment_rejection(
                        governance,
                        ledger.as_deref(),
                        genesis_lanes,
                        amendment,
                    )
                    .or_else(|| {
                        external_lane_amendment_authority_rejection(
                            governance,
                            ledger.as_deref(),
                            genesis_lanes,
                            amendment,
                            block_height,
                        )
                    })
                })
        {
            receipts.push(Receipt::rejected(
                amendment.amendment_id.clone(),
                code,
                message,
            ));
        } else if amendment.kind == postfiat_types::PQ_EXIT_FREEZE_UNTIL_V1
            && (amendment.quorum
                < postfiat_types::pq_exit_freeze_quorum(amendment.validators.len())
                || amendment.support.len()
                    < postfiat_types::pq_exit_freeze_quorum(amendment.validators.len()))
        {
            receipts.push(Receipt::rejected(
                amendment.amendment_id.clone(),
                "pq_exit_freeze_threshold",
                "Emergency PQ exit freeze requires elevated pq_exit_freeze_quorum",
            ));
        } else if amendment.kind == postfiat_types::PQ_EXIT_FREEZE_UNTIL_V1
            && amendment.value != 0
            && u64::from(amendment.value)
                > block_height.saturating_add(postfiat_types::MAX_PQ_EXIT_FREEZE_BLOCKS)
        {
            receipts.push(Receipt::rejected(
                amendment.amendment_id.clone(),
                "pq_exit_freeze_exceeds_cap",
                "Emergency PQ exit freeze cannot exceed MAX_PQ_EXIT_FREEZE_BLOCKS past inclusion height",
            ));
        } else if amendment.kind == postfiat_types::PQ_REHEARSAL_V1
            && amendment.value != 0
            && governance.pq_fee_schedule_in_force(block_height)
        {
            receipts.push(Receipt::rejected(
                amendment.amendment_id.clone(),
                "pq_fee_unconfigured",
                "Supply the replacement fee or explicitly pause the pool with value zero",
            ));
        } else if amendment.kind
            == postfiat_types::GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT
            && genesis
                .map(|g| {
                    postfiat_types::orchard_ingress_binding_v1_activation_height(g, governance)
                })
                .unwrap_or_else(|| governance.orchard_ingress_binding_v1_activation_height())
                .is_some_and(|existing| u64::from(amendment.value) >= existing)
        {
            let existing = genesis
                .map(|g| {
                    postfiat_types::orchard_ingress_binding_v1_activation_height(g, governance)
                })
                .unwrap_or_else(|| governance.orchard_ingress_binding_v1_activation_height())
                .unwrap_or(0);
            receipts.push(Receipt::rejected(
                amendment.amendment_id.clone(),
                ORCHARD_INGRESS_BINDING_V1_ACTIVATION_NOT_EARLIER,
                format!(
                    "orchard-ingress-binding-v1 activation height {} does not move existing height {existing} earlier",
                    amendment.value
                ),
            ));
        } else if amendment.kind
            == postfiat_types::GOVERNANCE_KIND_ASSET_ORCHARD_SOUND_CIRCUITS_V1_ACTIVATION_HEIGHT
            && genesis
                .map(|g| {
                    postfiat_types::asset_orchard_sound_circuits_v1_activation_height(g, governance)
                })
                .unwrap_or_else(|| governance.asset_orchard_sound_circuits_v1_activation_height())
                .is_some_and(|existing| u64::from(amendment.value) >= existing)
        {
            let existing = genesis
                .map(|g| {
                    postfiat_types::asset_orchard_sound_circuits_v1_activation_height(g, governance)
                })
                .unwrap_or_else(|| governance.asset_orchard_sound_circuits_v1_activation_height())
                .unwrap_or(0);
            receipts.push(Receipt::rejected(
                amendment.amendment_id.clone(),
                ASSET_ORCHARD_SOUND_CIRCUITS_V1_ACTIVATION_NOT_EARLIER,
                format!(
                    "asset-orchard-sound-circuits-v1 activation height {} does not move existing height {existing} earlier",
                    amendment.value
                ),
            ));
        } else if governance
            .amendments
            .iter()
            .any(|existing| existing.amendment_id == amendment.amendment_id)
        {
            receipts.push(Receipt::rejected(
                amendment.amendment_id.clone(),
                "duplicate_amendment",
                "governance amendment already applied",
            ));
        } else {
            if postfiat_types::solana_exit::is_decision(
                &amendment.kind,
                genesis.is_some_and(|g| {
                    crate::solana_exit_governance::second_release(g, block_height)
                }),
            ) {
                if let Err(message) = crate::solana_exit_governance::apply_decision(
                    genesis,
                    governance,
                    ledger.as_deref_mut(),
                    orchard_balances,
                    amendment,
                    block_height,
                    batch.profile_approval.is_some()
                        || (batch.validator_decision_v1.is_some()
                            || batch.validator_decision_v2.is_some()),
                ) {
                    receipts.push(Receipt::rejected(
                        amendment.amendment_id.clone(),
                        "solana_exit_decision_rejected",
                        message,
                    ));
                    continue;
                }
            }
            if let Some(recipient) = postfiat_types::pq_fee_withdraw_recipient(&amendment.kind) {
                let result = (|| {
                    if amendment.value == 0 {
                        return Err("pq_fee_balance");
                    }
                    crate::pq_payment_actions::withdraw_fees(
                        genesis.ok_or("pq_genesis")?,
                        governance,
                        ledger.as_deref_mut().ok_or("pq_ledger")?,
                        recipient,
                        u64::from(amendment.value),
                        block_height,
                    )
                })();
                if let Err(code) = result {
                    receipts.push(Receipt::rejected(
                        amendment.amendment_id.clone(),
                        code,
                        "PQ fee withdrawal refused",
                    ));
                    continue;
                }
            }
            apply_governance_amendment_with_lifecycle_records(
                governance,
                amendment.clone(),
                &batch.batch_id,
                block_height,
            );
            receipts.push(Receipt::accepted(
                amendment.amendment_id.clone(),
                "governance amendment applied",
            ));
        }
        if quota && receipts.last().is_none_or(|r| !r.accepted) {
            return Err(postfiat_types::pq_proof_quota::PqQuotaError::GovernanceOrder);
        }
    }
    Ok(())
}

fn execute_governance_actions(
    governance: &mut GovernanceState,
    mut ledger: Option<&mut LedgerState>,
    genesis: Option<&Genesis>,
    batch: &GovernanceActionBatch,
    block_height: u64,
    historical_replay: bool,
    orchard_balances: &[postfiat_types::AssetOrchardAssetBalance],
    registry: Option<&ValidatorRegistry>,
) -> Vec<Receipt> {
    #[cfg(all(test, feature = "keyed-ledger"))]
    if let Some(_guard) = crate::keyed_ledger::fixture_audit::begin() {
        use crate::keyed_ledger::fixture_audit as audit;
        let mut other = ledger.as_deref().map(audit::reload);
        let mut other_governance = governance.clone();
        let run = |g: &mut GovernanceState, l: Option<&mut LedgerState>| {
            // Replay the already authorized action on both ledger representations.
            let execute =
                if batch.validator_decision_v1.is_some() || batch.validator_decision_v2.is_some() {
                    execute_governance_actions
                } else {
                    execute_governance_batch_with_replay
                };
            execute(
                g,
                l,
                genesis,
                batch,
                block_height,
                historical_replay,
                orchard_balances,
                registry,
            )
        };
        let receipts = run(governance, ledger.as_deref_mut());
        assert_eq!(receipts, run(&mut other_governance, other.as_mut()));
        assert_eq!(*governance, other_governance);
        if let (Some(a), Some(b)) = (ledger.as_deref(), other.as_ref()) {
            audit::equal(a, b);
        }
        crate::keyed_ledger::fixture_audit::record_kinds(batch);
        return receipts;
    }

    if batch.validator_decision_v1.is_some() || batch.validator_decision_v2.is_some() {
        if let Err(message) = crate::cobalt_authority::record(governance, batch, block_height) {
            return vec![Receipt::rejected(
                batch.batch_id.clone(),
                "validator_decision_refused",
                message,
            )];
        }
        if crate::policy::disables(batch) {
            return vec![Receipt::accepted(
                batch.batch_id.clone(),
                "automatic Solana action disabled",
            )];
        }
        if crate::policy::dismissal(batch) {
            return vec![Receipt::accepted(
                batch.batch_id.clone(),
                "policy record dismissed",
            )];
        }
        if crate::cobalt_authority::is_trust_batch(batch) {
            return vec![Receipt::accepted(
                batch.batch_id.clone(),
                "Cobalt decision recorded",
            )];
        }
    } else if let Some(change) = &batch.validator_change {
        let result = genesis
            .ok_or_else(|| invalid_data("missing validator change genesis"))
            .and_then(|genesis| {
                verify_governance_action_batch_id(genesis, batch)?;
                change
                    .check_with_nonce(
                        genesis,
                        &genesis_hash(genesis),
                        &governance.validator_changes,
                        block_height,
                        governance.profile_governance_nonce,
                    )
                    .map_err(invalid_data)
            });
        let receipt = match result {
            Ok(()) => {
                governance.profile_governance_nonce = change.nonce;
                governance.validator_changes.push(change.clone());
                Receipt::accepted(batch.batch_id.clone(), "validator change scheduled")
            }
            Err(error) => Receipt::rejected(
                batch.batch_id.clone(),
                "validator_change_refused",
                error.to_string(),
            ),
        };
        return vec![receipt];
    }
    if let Some(genesis) = genesis.filter(|g| {
        batch.validator_decision_v1.is_none()
            && batch.validator_decision_v2.is_none()
            && ((g.validator_profile.is_some() && batch.root_approval.is_none())
                || batch.profile_approval.is_some())
    }) {
        if let Err(error) = postfiat_types::validator_profile::verify_batch_approval(
            genesis,
            &genesis_hash(genesis),
            governance,
            batch,
            block_height,
        ) {
            return vec![Receipt::rejected(
                batch.batch_id.clone(),
                "governance_approval_refused",
                error,
            )];
        }
        if let Some(approval) = &batch.profile_approval {
            governance.profile_governance_nonce = approval.nonce;
        }
    }
    // Fixed before any action executes, as the batch verification sees it.
    let one_pending_registry_update = genesis.is_some_and(|genesis| {
        postfiat_types::governance_bft_quorum_v1_active(genesis, governance, block_height)
    });
    let mut receipts = Vec::with_capacity(
        batch.amendments.len()
            + batch.validator_registry_updates.len()
            + batch.cobalt_authority_transitions.len()
            + batch.governance_agent_dry_runs.len()
            + batch.fastswap_bootstraps.len()
            + batch.fastpay_recovery_bootstraps.len()
            + batch.vault_bridge_route_profile_activations.len()
            + batch.storage_commitment_activations.len()
            + batch.storage_commitment_cancellations.len(),
    );
    for transition in &batch.cobalt_authority_transitions {
        match crate::cobalt_handoff::apply_cobalt_authority_transition(
            governance,
            transition,
            block_height,
        ) {
            Ok(()) => receipts.push(Receipt::accepted(
                transition.transition_id.clone(),
                "Cobalt governance authority transition applied",
            )),
            Err(error) => receipts.push(Receipt::rejected(
                transition.transition_id.clone(),
                "cobalt_authority_transition_rejected",
                error,
            )),
        }
    }
    let group: Vec<_> = batch
        .amendments
        .iter()
        .filter(|a| postfiat_types::is_pq_quota_governance_kind(&a.kind))
        .collect();

    // Preserve action and receipt order, even for interleaved amendments.
    // Only the trial may contain quota writes. On failure run the ordinary
    // amendments once against the original state, filling quota refusal rows.
    let mut rejection = None;
    if !group.is_empty() {
        use postfiat_types::pq_proof_quota::PqQuotaError::*;
        let trial = || {
            let g = genesis.ok_or(GovernanceDomain)?;
            if group
                .iter()
                .any(|a| pq_governance_domain_rejection(a, Some(g)).is_some())
            {
                return Err(GovernanceDomain);
            }
            let validators = active_validator_ids(governance).map_err(|_| GovernanceQuorum)?;
            governance.validate_pq_quota_governance_subset(
                &g.chain_id,
                &genesis_hash(g),
                g.protocol_version,
                block_height,
                &validators,
                one_pending_registry_update,
                &group,
            )?;
            let mut shadow = governance.clone();
            // Only mixed batches can also have ledger side effects.
            let mut accounts = ledger
                .as_deref()
                .filter(|_| group.len() != batch.amendments.len())
                .cloned();
            let mut rows = Vec::new();
            apply_governance_amendments(
                &mut shadow,
                accounts.as_mut(),
                genesis,
                batch,
                block_height,
                orchard_balances,
                &mut rows,
                None,
            )?;
            Ok((shadow, accounts, rows))
        };
        match trial() {
            Ok((shadow, accounts, rows)) => {
                *governance = shadow;
                if let (Some(dest), Some(src)) = (ledger.as_deref_mut(), accounts) {
                    *dest = src;
                }
                receipts.extend(rows);
            }
            Err(e) => rejection = Some(e.code()),
        }
    }
    if group.is_empty() || rejection.is_some() {
        apply_governance_amendments(
            governance,
            ledger.as_deref_mut(),
            genesis,
            batch,
            block_height,
            orchard_balances,
            &mut receipts,
            rejection,
        )
        .expect("no quota amendments execute outside the trial");
    }
    for activation in &batch.storage_commitment_activations {
        let applied = (|| -> Result<(), String> {
            activation.validate()?;
            if activation.scheduling_block_height != block_height {
                return Err("storage commitment activation scheduling height mismatch".to_string());
            }
            if governance
                .storage_commitment_activations
                .iter()
                .any(|existing| existing.activation_id == activation.activation_id)
            {
                return Err("storage commitment activation already recorded".to_string());
            }
            if governance
                .scheduled_storage_commitment_activation()
                .is_some()
            {
                return Err("a storage commitment activation is already scheduled".to_string());
            }
            let amendment = batch
                .amendments
                .iter()
                .find(|amendment| amendment.amendment_id == activation.authorization_amendment_id)
                .ok_or_else(|| {
                    "storage commitment activation authorization amendment is missing".to_string()
                })?;
            let expected_value = u32::try_from(activation.activation_height)
                .map_err(|_| "storage commitment activation height exceeds u32".to_string())?;
            if amendment.kind != activation.authorization_kind()
                || amendment.value != expected_value
                || amendment.activation_height != 0
            {
                return Err(
                    "storage commitment activation authorization binding mismatch".to_string(),
                );
            }
            if let Some((code, message)) =
                governance_amendment_rejection_with_genesis(amendment, block_height, genesis)
            {
                return Err(format!("{code}: {message}"));
            }
            if governance
                .amendments
                .iter()
                .any(|existing| existing.amendment_id == amendment.amendment_id)
            {
                return Err(
                    "storage commitment activation authorization already applied".to_string(),
                );
            }
            apply_governance_amendment_with_lifecycle_records(
                governance,
                amendment.clone(),
                &batch.batch_id,
                block_height,
            );
            governance
                .storage_commitment_activations
                .push(activation.clone());
            Ok(())
        })();
        match applied {
            Ok(()) => receipts.push(
                Receipt::accepted(
                    activation.authorization_amendment_id.clone(),
                    "storage commitment activation scheduled",
                )
                .with_code("storage_commitment_activation_scheduled"),
            ),
            Err(error) => receipts.push(Receipt::rejected(
                activation.authorization_amendment_id.clone(),
                "storage_commitment_activation_rejected",
                error,
            )),
        }
    }
    for cancellation in &batch.storage_commitment_cancellations {
        let applied = (|| -> Result<(), String> {
            cancellation.validate()?;
            if cancellation.cancellation_height != block_height {
                return Err("storage commitment cancellation height mismatch".to_string());
            }
            if governance
                .storage_commitment_cancellations
                .iter()
                .any(|existing| existing.cancellation_id == cancellation.cancellation_id)
            {
                return Err("storage commitment cancellation already recorded".to_string());
            }
            let activation = governance
                .storage_commitment_activations
                .iter()
                .find(|activation| activation.activation_id == cancellation.activation_id)
                .ok_or_else(|| "storage commitment cancellation target is missing".to_string())?;
            if governance
                .storage_commitment_cancellations
                .iter()
                .any(|existing| existing.activation_id == cancellation.activation_id)
            {
                return Err("storage commitment activation is already cancelled".to_string());
            }
            if block_height >= activation.activation_height {
                return Err(
                    "storage commitment activation cannot be cancelled at or after activation"
                        .to_string(),
                );
            }
            let amendment = batch
                .amendments
                .iter()
                .find(|amendment| amendment.amendment_id == cancellation.authorization_amendment_id)
                .ok_or_else(|| {
                    "storage commitment cancellation authorization amendment is missing".to_string()
                })?;
            let expected_value = u32::try_from(cancellation.cancellation_height)
                .map_err(|_| "storage commitment cancellation height exceeds u32".to_string())?;
            if amendment.kind != cancellation.authorization_kind()
                || amendment.value != expected_value
                || amendment.activation_height != 0
            {
                return Err(
                    "storage commitment cancellation authorization binding mismatch".to_string(),
                );
            }
            if let Some((code, message)) =
                governance_amendment_rejection_with_genesis(amendment, block_height, genesis)
            {
                return Err(format!("{code}: {message}"));
            }
            if governance
                .amendments
                .iter()
                .any(|existing| existing.amendment_id == amendment.amendment_id)
            {
                return Err(
                    "storage commitment cancellation authorization already applied".to_string(),
                );
            }
            apply_governance_amendment_with_lifecycle_records(
                governance,
                amendment.clone(),
                &batch.batch_id,
                block_height,
            );
            governance
                .storage_commitment_cancellations
                .push(cancellation.clone());
            Ok(())
        })();
        match applied {
            Ok(()) => receipts.push(
                Receipt::accepted(
                    cancellation.authorization_amendment_id.clone(),
                    "storage commitment activation cancelled",
                )
                .with_code("storage_commitment_activation_cancelled"),
            ),
            Err(error) => receipts.push(Receipt::rejected(
                cancellation.authorization_amendment_id.clone(),
                "storage_commitment_cancellation_rejected",
                error,
            )),
        }
    }
    let mut registry_update_recorded = false;
    for update in &batch.validator_registry_updates {
        if governance
            .validator_registry_updates
            .iter()
            .any(|existing| existing.update_id == update.update_id)
        {
            receipts.push(Receipt::rejected(
                update.update_id.clone(),
                "duplicate_validator_registry_update",
                "validator registry update already applied",
            ));
        } else if one_pending_registry_update
            && (registry_update_recorded
                || pending_validator_registry_update(governance, block_height).is_some())
        {
            receipts.push(Receipt::rejected(
                update.update_id.clone(),
                "validator_registry_update_pending",
                "another validator registry update is pending",
            ));
        } else if let Some(reason) = one_pending_registry_update
            .then(|| gated_registry_update_refusal(registry, update, block_height))
            .flatten()
        {
            receipts.push(Receipt::rejected(
                update.update_id.clone(),
                "validator_registry_update_cannot_activate",
                reason,
            ));
        } else {
            registry_update_recorded = true;
            governance.validator_registry_updates.push(update.clone());
            receipts.push(Receipt::accepted(
                update.update_id.clone(),
                "validator registry update recorded",
            ));
        }
    }
    for dry_run in &batch.governance_agent_dry_runs {
        if let Some((code, message)) = governance_agent_dry_run_rejection(governance, dry_run) {
            receipts.push(Receipt::rejected(dry_run.dry_run_id.clone(), code, message));
        } else {
            let record = governance_agent_dry_run_record(
                dry_run,
                &batch.batch_id,
                block_height,
                governance
                    .governance_agent_dry_run_records
                    .last()
                    .map(|record| record.dry_run_id.clone())
                    .unwrap_or_default(),
            );
            governance.governance_agent_dry_run_records.push(record);
            receipts.push(Receipt::accepted(
                dry_run.dry_run_id.clone(),
                "governance agent dry run recorded",
            ));
        }
    }
    for bootstrap in &batch.fastswap_bootstraps {
        let amendment = &bootstrap.amendment;
        if let Some((code, message)) =
            governance_amendment_rejection_with_genesis(amendment, block_height, genesis)
        {
            receipts.push(Receipt::rejected(
                amendment.amendment_id.clone(),
                code,
                message,
            ));
        } else if governance
            .amendments
            .iter()
            .any(|existing| existing.amendment_id == amendment.amendment_id)
        {
            receipts.push(Receipt::rejected(
                amendment.amendment_id.clone(),
                "duplicate_fastswap_bootstrap",
                "FastSwap governance bootstrap already applied",
            ));
        } else if let Some(ledger) = ledger.as_deref_mut() {
            match postfiat_execution::fastswap_control::execute_fastswap_governance_bootstrap(
                ledger,
                bootstrap,
                block_height,
            ) {
                Ok(()) => {
                    apply_governance_amendment_with_lifecycle_records(
                        governance,
                        amendment.clone(),
                        &batch.batch_id,
                        block_height,
                    );
                    receipts.push(Receipt::accepted(
                        amendment.amendment_id.clone(),
                        "FastSwap governance bootstrap applied",
                    ));
                }
                Err(error) => receipts.push(Receipt::rejected(
                    amendment.amendment_id.clone(),
                    "fastswap_bootstrap_rejected",
                    format!("FastSwap governance bootstrap rejected: {error:?}"),
                )),
            }
        } else {
            receipts.push(Receipt::rejected(
                amendment.amendment_id.clone(),
                "fastswap_bootstrap_ledger_unavailable",
                "FastSwap governance bootstrap requires canonical ledger context",
            ));
        }
    }
    for bootstrap in &batch.fastpay_recovery_bootstraps {
        let amendment = &bootstrap.amendment;
        if let Some((code, message)) =
            governance_amendment_rejection_with_genesis(amendment, block_height, genesis)
        {
            receipts.push(Receipt::rejected(
                amendment.amendment_id.clone(),
                code,
                message,
            ));
        } else if governance
            .amendments
            .iter()
            .any(|existing| existing.amendment_id == amendment.amendment_id)
        {
            receipts.push(Receipt::rejected(
                amendment.amendment_id.clone(),
                "duplicate_fastpay_recovery_bootstrap",
                "FastPay recovery governance bootstrap already applied",
            ));
        } else if let Some(ledger) = ledger.as_deref_mut() {
            match postfiat_execution::execute_fastpay_recovery_governance_at_cutover(
                ledger,
                bootstrap,
                block_height,
                governance.fastpay_committee_rules_v1_active(block_height),
                genesis.map_or(postfiat_types::FastPayProfileRules::LEGACY, |genesis| {
                    genesis.fastpay_profile_rules_at(block_height)
                }),
                governance.policy_cutover.as_ref().map(|c| c.height),
            ) {
                Ok(outcome) => {
                    apply_governance_amendment_with_lifecycle_records(
                        governance,
                        amendment.clone(),
                        &batch.batch_id,
                        block_height,
                    );
                    let (code, message) = match outcome {
                        postfiat_execution::FastPayRecoveryGovernanceOutcomeV1::Bootstrapped => (
                            "fastpay_recovery_bootstrap_applied",
                            "FastPay recovery governance bootstrap applied",
                        ),
                        postfiat_execution::FastPayRecoveryGovernanceOutcomeV1::RetirementScheduled => (
                            "fastpay_scheme_retirement_scheduled", "FastPay signature suite retirement scheduled",
                        ),
                        postfiat_execution::FastPayRecoveryGovernanceOutcomeV1::CommitteeRotated => (
                            "fastpay_recovery_committee_rotated",
                            "FastPay recovery committee rotation applied",
                        ),
                    };
                    receipts.push(
                        Receipt::accepted(amendment.amendment_id.clone(), message).with_code(code),
                    );
                }
                Err(error) => receipts.push(Receipt::rejected(
                    amendment.amendment_id.clone(),
                    "fastpay_recovery_bootstrap_rejected",
                    format!("FastPay recovery bootstrap rejected: {error}"),
                )),
            }
        } else {
            receipts.push(Receipt::rejected(
                amendment.amendment_id.clone(),
                "fastpay_recovery_bootstrap_ledger_unavailable",
                "FastPay recovery bootstrap requires canonical ledger context",
            ));
        }
    }
    for activation in &batch.vault_bridge_route_profile_activations {
        let amendment = &activation.amendment;
        // Covers both a new epoch and a bonded verifier update on an old one.
        if governance
            .arbitrum_bridge_retirement_v1_activation_height()
            .is_some_and(|height| block_height >= height)
            && postfiat_types::is_arbitrum_bridge(
                &activation.profile.verifier_kind,
                activation.profile.source_chain_id,
            )
        {
            receipts.push(Receipt::rejected(
                amendment.amendment_id.clone(),
                "arbitrum_bridge_route_retired",
                "Arbitrum bridge route activation and verifier updates are retired",
            ));
            continue;
        }
        let existing_profile = activation
            .profile
            .profile_hash()
            .ok()
            .and_then(|profile_hash| {
                governance
                    .vault_bridge_route_profiles
                    .iter()
                    .find(|existing| existing.profile_hash == profile_hash)
                    .cloned()
            });
        if let Some(existing_profile) = existing_profile {
            let updated = (|| -> Result<(), String> {
                if historical_replay {
                    activation.validate_for_replay()?;
                } else {
                    activation.validate()?;
                }
                if existing_profile.profile != activation.profile {
                    return Err(
                        "fast-ingress verifier update must preserve the exact route profile"
                            .to_string(),
                    );
                }
                if governance
                    .vault_bridge_route_authority_activation_height()
                    .is_none_or(|height| block_height < height)
                {
                    return Err("vault bridge route authority is not active".to_string());
                }
                if let Some((code, message)) =
                    governance_amendment_rejection_with_genesis(amendment, block_height, genesis)
                {
                    return Err(format!("{code}: {message}"));
                }
                if activation.profile.activation_height > block_height {
                    return Err(
                        "fast-ingress verifier update cannot commit before route activation"
                            .to_string(),
                    );
                }
                if governance
                    .amendments
                    .iter()
                    .any(|existing| existing.amendment_id == amendment.amendment_id)
                {
                    return Err("vault bridge route amendment already applied".to_string());
                }
                let ledger = ledger.as_deref_mut().ok_or_else(|| {
                    "fast-ingress verifier update requires canonical ledger context".to_string()
                })?;
                let replacement =
                    activation
                        .tier4_finality_bootstrap
                        .as_ref()
                        .ok_or_else(|| {
                            "fast-ingress verifier update requires a complete finality state"
                                .to_string()
                        })?;
                let current = ledger
                    .ethereum_arbitrum_finality_state(
                        &replacement.route_profile_hash,
                        replacement.route_epoch,
                    )
                    .ok_or_else(|| {
                        "fast-ingress verifier update target finality state is missing".to_string()
                    })?
                    .clone();
                let replacement_fast =
                    replacement.fast_ingress_verifier.clone().ok_or_else(|| {
                        "fast-ingress verifier update is missing its secondary verifier".to_string()
                    })?;
                if current.fast_ingress_verifier.as_ref() == Some(&replacement_fast) {
                    return Err("fast-ingress verifier update is a no-op".to_string());
                }
                let has_bonded_exposure = !ledger.fast_ingress_campaigns.is_empty()
                    || ledger.vault_bridge_deposits.iter().any(|deposit| {
                        deposit.source_proof_kind
                            == postfiat_types::NAV_PROFILE_VERIFIER_SP1_ARBITRUM_BONDED_V1
                    });
                if has_bonded_exposure {
                    let current_fast = current.fast_ingress_verifier.as_ref().ok_or_else(|| {
                        "active bonded exposure is missing its verifier configuration".to_string()
                    })?;
                    let mut permitted = current_fast.clone();
                    permitted.verifier_program_vkey =
                        replacement_fast.verifier_program_vkey.clone();
                    permitted.age_release_enabled = replacement_fast.age_release_enabled;
                    if permitted != replacement_fast
                        || current_fast.age_release_enabled
                        || !replacement_fast.age_release_enabled
                        || ledger.fast_ingress_campaigns.iter().any(|campaign| {
                            campaign.paused
                                || campaign.route_profile_hash != replacement.route_profile_hash
                                || campaign.route_epoch != replacement.route_epoch
                                || campaign.mints.iter().any(|mint| {
                                    mint.claimed
                                        || mint.status
                                            != postfiat_types::FAST_INGRESS_MINT_STATUS_ESCROWED
                                })
                        })
                    {
                        return Err(
                            "post-exposure fast-ingress update may only rotate the vkey and enable age release while every mint remains escrowed"
                                .to_string(),
                        );
                    }
                }
                let mut expected = current.clone();
                expected.fast_ingress_verifier = Some(replacement_fast.clone());
                if &expected != replacement {
                    return Err(
                        "fast-ingress verifier update may change only the secondary verifier"
                            .to_string(),
                    );
                }
                let target = ledger
                    .ethereum_arbitrum_finality_state_mut(
                        &replacement.route_profile_hash,
                        replacement.route_epoch,
                    )
                    .ok_or_else(|| "fast-ingress verifier update target disappeared".to_string())?;
                target.fast_ingress_verifier = Some(replacement_fast.clone());
                if let Some(campaign) = ledger.fast_ingress_campaign_mut(
                    &replacement.route_profile_hash,
                    replacement.route_epoch,
                ) {
                    campaign.age_release_enabled = replacement_fast.age_release_enabled;
                    campaign.validate()?;
                }
                apply_governance_amendment_with_lifecycle_records(
                    governance,
                    amendment.clone(),
                    &batch.batch_id,
                    block_height,
                );
                Ok(())
            })();
            match updated {
                Ok(()) => receipts.push(Receipt::accepted(
                    amendment.amendment_id.clone(),
                    "vault bridge fast-ingress verifier updated",
                )),
                Err(error) => receipts.push(Receipt::rejected(
                    amendment.amendment_id.clone(),
                    "vault_bridge_fast_ingress_verifier_update_rejected",
                    error,
                )),
            }
            continue;
        }
        let validated = (|| -> Result<postfiat_types::VaultBridgeRouteProfileRecordV1, String> {
            // Old archived envelopes must reach the same NAV-profile rejection
            // as the base binary. They still cannot pass state.validate() below.
            if historical_replay
                || activation
                    .beacon_finality_bootstrap
                    .as_ref()
                    .is_some_and(|state| state.current_sync_committee_root.is_empty())
            {
                activation.validate_for_replay()?;
            } else {
                activation.validate()?;
            }
            if governance
                .vault_bridge_route_authority_activation_height()
                .is_none_or(|height| block_height < height)
            {
                return Err("vault bridge route authority is not active".to_string());
            }
            if let Some((code, message)) =
                governance_amendment_rejection_with_genesis(amendment, block_height, genesis)
            {
                return Err(format!("{code}: {message}"));
            }
            // A profile may be committed after its scheduled activation height when
            // an earlier activation attempt failed closed.  The route only becomes
            // usable once this governed record is committed, so accepting it late
            // cannot make the route active retroactively.  Rejecting late commits
            // would instead strand immutable EVM route bindings that include the
            // scheduled height.
            if activation.profile.activation_height > block_height {
                return Err(
                    "vault bridge route profile cannot be committed before its activation height"
                        .to_string(),
                );
            }
            if governance
                .amendments
                .iter()
                .any(|existing| existing.amendment_id == amendment.amendment_id)
            {
                return Err("vault bridge route amendment already applied".to_string());
            }
            let profile_hash = activation.profile.profile_hash()?;
            if governance
                .vault_bridge_route_profiles
                .iter()
                .any(|existing| existing.profile_hash == profile_hash)
            {
                return Err("vault bridge route profile already recorded".to_string());
            }
            if let Some(genesis) = genesis.filter(|g| {
                profile_hash == postfiat_types::solana_exit::custody(&g.chain_id).profile_hash
                    && postfiat_types::solana_exit::release_height(&g.chain_id, &genesis_hash(g))
                        .is_some_and(|height| block_height >= height)
            }) {
                crate::solana_exit_governance::require_registration(
                    genesis,
                    amendment,
                    &active_validator_ids(governance).map_err(|e| e.to_string())?,
                    batch.profile_approval.is_some()
                        || (batch.validator_decision_v1.is_some()
                            || batch.validator_decision_v2.is_some()),
                    batch.validator_decision_v2.is_some(),
                )?;
                if activation.beacon_finality_bootstrap.is_some()
                    || postfiat_types::solana_exit::registered(governance).is_some()
                {
                    return Err(
                        if crate::solana_exit_governance::second_release(genesis, block_height) {
                            "Solana exit registration requires a bucket of the shared custody, no beacon bootstrap and no earlier registration"
                        } else {
                            "Solana exit requires its original bucket and a single authorization"
                        }
                        .into(),
                    );
                }
                crate::solana_exit_governance::verify_checkpoint_history(
                    genesis,
                    governance,
                    block_height,
                )?;
                crate::solana_exit_governance::require_reconciled_bucket(
                    genesis,
                    ledger
                        .as_deref()
                        .ok_or("Solana exit registration requires the committed ledger")?,
                    orchard_balances,
                    block_height,
                )?;
                return postfiat_types::VaultBridgeRouteProfileRecordV1::new(
                    activation,
                    block_height,
                );
            }
            if governance
                .vault_bridge_route_profiles
                .iter()
                .filter(|existing| {
                    !matches!(
                        existing.profile_hash.as_str(),
                        postfiat_types::solana_exit::PROFILE_HASH
                            | postfiat_types::solana_exit::TESTNET_PROFILE_HASH
                    ) || postfiat_types::solana_exit::registered(governance)
                        .is_none_or(|(r, _)| r.profile_hash != existing.profile_hash)
                })
                .filter(|existing| {
                    existing.profile.asset_id == activation.profile.asset_id
                        && existing.profile.solana.is_some() == activation.profile.solana.is_some()
                        && (activation.profile.solana.is_none()
                            || existing.profile.route_id == activation.profile.route_id)
                })
                .any(|existing| {
                    existing.profile.route_epoch >= activation.profile.route_epoch
                        || existing.profile.activation_height
                            >= activation.profile.activation_height
                })
            {
                return Err(
                    "vault bridge route profile epoch and activation must advance monotonically"
                        .to_string(),
                );
            }
            let ledger = ledger.as_deref().ok_or_else(|| {
                "vault bridge route activation requires canonical ledger context".to_string()
            })?;
            if let Some(new) = &activation.profile.solana {
                let height = governance
                    .amendments
                    .iter()
                    .filter(|a| a.kind == postfiat_types::SOLANA_ACTIVATION_HEIGHT)
                    .map(|a| u64::from(a.value))
                    .min();
                if height.is_none_or(|at| block_height < at) {
                    return Err("Solana bridge is not active".into());
                }
                if block_height >= activation.profile.expires_at_height {
                    return Err("Solana route already expired".into());
                }
                postfiat_execution::verify_solana_anchor(
                    new,
                    genesis.map_or("", |g| g.chain_id.as_str()),
                    block_height,
                )?;
                if let Some(previous) = ledger
                    .solana_clients()
                    .filter(|r| r.profile.route_id == activation.profile.route_id)
                    .max_by_key(|r| r.profile.route_epoch)
                {
                    let old = previous
                        .profile
                        .solana
                        .as_ref()
                        .ok_or("missing Solana predecessor pins")?;
                    if old.safety.is_some() && new.safety.is_none() {
                        return Err("cannot downgrade Solana ingress safety".into());
                    }
                    if governance.policy_cutover.is_some() {
                        crate::policy::renewal::check_parent(ledger, batch)
                            .map_err(|e| e.to_string())?;
                    }
                    // From the policy switch on, reanchoring a known epoch
                    // must agree with the authenticated client. Handoff metadata
                    // records provenance and is absent from a fresh snapshot.
                    if governance.policy_cutover.is_some()
                        && !previous.rotates_deposit_key(&activation.profile)
                        && new.anchor.epoch == previous.client.epoch
                        && (new.anchor.validator_set_hash != previous.client.validator_set_hash
                            || new.anchor.total_stake != previous.client.total_stake
                            || new.anchor.known_key_table_hash
                                != previous.client.known_key_table_hash)
                    {
                        return Err("Solana anchor conflicts with authenticated epoch".into());
                    }
                    if previous.profile.asset_id != activation.profile.asset_id
                        || previous.profile.source_domain() != activation.profile.source_domain()
                        || new.route_binding != old.route_binding
                        || (!previous.rotates_deposit_key(&activation.profile)
                            && (new.anchor_slot <= old.anchor_slot
                                || new.anchor.epoch < previous.client.epoch))
                    {
                        return Err("Solana route revision must preserve custody and advance its governed anchor".into());
                    }
                }
            }
            validate_vault_bridge_route_profile_against_ledger(
                ledger,
                &activation.profile,
                &profile_hash,
            )?;
            if let Some(state) = activation.tier4_finality_bootstrap.as_ref() {
                if ledger
                    .ethereum_arbitrum_finality_state(&state.route_profile_hash, state.route_epoch)
                    .is_some()
                {
                    return Err(
                        "Tier-4 route finality bootstrap already exists for route epoch"
                            .to_string(),
                    );
                }
            }
            if let Some(state) = activation.arc_finality_bootstrap.as_ref() {
                if state.validator_era_floor.is_some()
                    && governance
                        .vault_bridge_deposit_liveness_v1_activation_height()
                        .is_none_or(|h| h == 0 || h > block_height)
                {
                    return Err("Arc validator eras require active deposit liveness".into());
                }
                if state.deposit_refunds_enabled
                    && [
                        governance.pfusdc_arc_recovery_v1_activation_height(),
                        governance.bridge_exit_root_activation_height(),
                    ]
                    .iter()
                    .any(|h| h.is_none_or(|h| h == 0 || h > block_height))
                {
                    return Err(
                        "Arc refunds require active recovery and bridge exit root amendments"
                            .into(),
                    );
                }
                if ledger
                    .arc_finality_state(&state.route_profile_hash, state.route_epoch)
                    .is_some()
                {
                    return Err(
                        "Arc Tier-4 route finality bootstrap already exists for route epoch"
                            .to_string(),
                    );
                }
            }
            if let Some(state) = activation.beacon_finality_bootstrap.as_ref() {
                state.validate()?;
                if ledger.beacon_finality_states.iter().any(|existing| {
                    existing.route_profile_hash == state.route_profile_hash
                        && existing.route_epoch == state.route_epoch
                }) {
                    return Err(
                        "Ethereum beacon finality anchor already exists for route epoch"
                            .to_string(),
                    );
                }
            }
            if historical_replay {
                postfiat_types::VaultBridgeRouteProfileRecordV1::new_for_replay(
                    activation,
                    block_height,
                )
            } else {
                postfiat_types::VaultBridgeRouteProfileRecordV1::new(activation, block_height)
            }
        })();
        match validated {
            Ok(record) => {
                if let (Some(ledger), Some(pins)) =
                    (ledger.as_deref_mut(), &activation.profile.solana)
                {
                    let predecessor = ledger
                        .solana_clients()
                        .filter(|r| r.profile.route_id == activation.profile.route_id)
                        .max_by_key(|r| r.profile.route_epoch)
                        .filter(|r| r.rotates_deposit_key(&activation.profile));
                    let client =
                        predecessor.map_or_else(|| pins.anchor.clone(), |r| r.client.clone());
                    let mut epoch_history = predecessor
                        .map(|r| r.epoch_history.clone())
                        .unwrap_or_default();
                    if predecessor.is_some() {
                        epoch_history.insert(pins.anchor.epoch, pins.anchor.clone());
                    }
                    let mut route = postfiat_types::SolanaRouteState {
                        exclusions: Default::default(),
                        profile: activation.profile.clone(),
                        client,
                        epoch_history,
                    };
                    let bounds_activation = genesis
                        .and_then(|g| g.solana_epoch_history_bounds_v1_activation_height)
                        .or_else(|| governance.solana_epoch_history_bounds_v1_activation_height());
                    if bounds_activation.is_some_and(|a| a > 0 && block_height >= a) {
                        route.prune_epoch_history();
                    }
                    if ledger.solana_route.is_none() {
                        ledger.solana_route = postfiat_types::ledger_option(Some(route));
                    } else {
                        ledger
                            .additional_solana_routes
                            .insert(record.profile_hash.clone(), route);
                    }
                }
                if let Some(state) = activation.tier4_finality_bootstrap.clone() {
                    // The validation closure required canonical ledger context;
                    // therefore an accepted Tier-4 activation must have it.
                    if let Some(ledger) = ledger.as_deref_mut() {
                        ledger.ethereum_arbitrum_finality_states.push(state);
                    }
                }
                if let Some(state) = activation.arc_finality_bootstrap.clone() {
                    if let Some(ledger) = ledger.as_deref_mut() {
                        ledger.arc_finality_states.push(state);
                    }
                }
                if let Some(state) = activation.beacon_finality_bootstrap.clone() {
                    if let Some(ledger) = ledger.as_deref_mut() {
                        ledger.beacon_finality_states.push(state);
                    }
                }
                apply_governance_amendment_with_lifecycle_records(
                    governance,
                    amendment.clone(),
                    &batch.batch_id,
                    block_height,
                );
                governance.vault_bridge_route_profiles.push(record);
                receipts.push(Receipt::accepted(
                    amendment.amendment_id.clone(),
                    "vault bridge route profile activated",
                ));
            }
            Err(error) => receipts.push(Receipt::rejected(
                amendment.amendment_id.clone(),
                "vault_bridge_route_profile_rejected",
                error,
            )),
        }
    }
    receipts
}

/// Governance BFT quorum v1: the furthest a validator registry update may
/// be scheduled after the block that records it. A pending update blocks
/// every other one until it activates, so this bounds how long a mistaken
/// height can hold registry maintenance. Tools and tests schedule a few
/// blocks ahead; 100,000 blocks leaves room for any announced notice period
/// while ruling out the unreachable heights (`u64::MAX`). Blocks are made on
/// demand, so in time this is about 28 hours at one block a second and far
/// longer on a quiet chain: it is a bound, not a recovery path.
pub const GOVERNANCE_BFT_REGISTRY_UPDATE_HORIZON_BLOCKS: u64 = 100_000;

/// Governance BFT quorum v1: why `update`, recorded at `block_height`, could
/// not activate, or `None`. It must activate within the horizon, and applied
/// to `registry` (the registry current at `block_height`; one update is
/// pending at a time, so it is the one the update will meet) it must pass
/// the activation checks: previous root, resulting registry and the new root
/// it declares. Without a registry only the horizon is checked.
pub(super) fn gated_registry_update_refusal(
    registry: Option<&ValidatorRegistry>,
    update: &ValidatorRegistryUpdateRecord,
    block_height: u64,
) -> Option<String> {
    if update.activation_height
        > block_height.saturating_add(GOVERNANCE_BFT_REGISTRY_UPDATE_HORIZON_BLOCKS)
    {
        return Some(format!(
            "governance_bft_quorum_v1: validator registry update `{}` activates at block {}, \
             more than {} blocks ahead of block {block_height}",
            update.update_id,
            update.activation_height,
            GOVERNANCE_BFT_REGISTRY_UPDATE_HORIZON_BLOCKS
        ));
    }
    let mut projected = registry?.clone();
    apply_verified_validator_registry_update_to_registry_inner(
        &mut projected,
        update,
        update.activation_height,
        "governance_bft_quorum_v1: projected",
    )
    .err()
    .map(|error| error.to_string())
}

/// The recorded validator registry update not yet resolved at `block_height`.
/// An update applies to the registry when the block at its activation height
/// commits, so it is pending through that block. Each update binds the
/// registry root current when it was signed; with governance BFT quorum v1 a
/// second update is refused while one is pending, because applying both in
/// sequence fails the second one's previous-root check and no node could
/// commit the activation block.
pub(super) fn pending_validator_registry_update(
    governance: &GovernanceState,
    block_height: u64,
) -> Option<&ValidatorRegistryUpdateRecord> {
    governance
        .validator_registry_updates
        .iter()
        .find(|update| update.activation_height >= block_height)
}

pub(super) fn validate_vault_bridge_route_profile_against_ledger(
    ledger: &LedgerState,
    route: &postfiat_types::VaultBridgeRouteProfileV1,
    route_hash: &str,
) -> Result<(), String> {
    route.validate()?;
    if route.profile_hash()? != route_hash {
        return Err("vault bridge route profile hash mismatch".to_string());
    }
    let nav_asset = ledger
        .nav_asset(&route.asset_id)
        .ok_or_else(|| "vault bridge route asset is missing from the NAV registry".to_string())?;
    if route.solana.is_some() {
        // Solana is a second backing series of the same family. Its signed
        // route pins are independent of the Ethereum NAV verifier profile.
        let asset = ledger
            .asset_definition(&route.asset_id)
            .ok_or("missing Solana pfUSDC family")?;
        if asset.issuer != nav_asset.issuer
            || asset.precision != 6
            || !asset.asset_family_id.is_empty()
        {
            return Err("invalid Solana pfUSDC family".into());
        }
        return Ok(());
    }
    let profile = ledger
        .nav_proof_profile(&nav_asset.proof_profile)
        .ok_or_else(|| "vault bridge route NAV proof profile is missing".to_string())?;
    validate_route_nav_profile(route, route_hash, profile)
}

pub(super) use postfiat_execution::validate_route_nav_profile;

/// The ledger-bound refusal of a committee move of an external lane
/// (`external_lane_committee_move_refusal`), `None` for any other kind. Every
/// kind of the family is matched by its prefix, so a kind without its
/// binding is refused here too. The move needs the canonical ledger, as the
/// FastSwap bootstrap does, and the genesis lanes, whose policy epoch it
/// must advance over.
pub(super) fn external_lane_committee_amendment_rejection(
    governance: &GovernanceState,
    ledger: Option<&LedgerState>,
    genesis_lanes: Option<&[postfiat_types::GenesisExternalLane]>,
    amendment: &GovernanceAmendment,
) -> Option<(&'static str, String)> {
    if !postfiat_types::is_external_lane_committee_amendment_kind(&amendment.kind) {
        return None;
    }
    if let Some(refusal) =
        postfiat_types::external_lane_amendment_refusal(&amendment.kind, amendment.value)
    {
        return Some(refusal);
    }
    let (Some(ledger), Some(genesis_lanes)) = (ledger, genesis_lanes) else {
        return Some((
            postfiat_types::EXTERNAL_LANE_COMMITTEE_LEDGER_UNAVAILABLE,
            "external lane committee move requires canonical ledger and genesis lane context"
                .to_string(),
        ));
    };
    let (lane_id, _) = postfiat_types::external_lane_committee_amendment_parts(&amendment.kind)?;
    postfiat_types::external_lane_committee_move_refusal(
        ledger,
        genesis_lanes,
        &governance.external_lane_committee_amendments(lane_id),
        &amendment.kind,
        amendment.value,
    )
}

/// The refusal of a release cap amendment or committee move at block
/// execution: its lane must be one the ledger (that is, genesis) configures,
/// and it must be declared by the active validator set at the registry
/// threshold with this block as its activation height (design sections 4.1
/// and 5.1). The ledger-less certificate replay passes the genesis lanes
/// instead, so it refuses the same cap amendments; a caller with neither
/// checks the authority alone, and a committee move is refused without a
/// ledger by its ledger rule.
pub(super) fn external_lane_amendment_authority_rejection(
    governance: &GovernanceState,
    ledger: Option<&LedgerState>,
    genesis_lanes: Option<&[postfiat_types::GenesisExternalLane]>,
    amendment: &GovernanceAmendment,
    block_height: u64,
) -> Option<(&'static str, String)> {
    if postfiat_types::external_lane_release_cap_amendment_lane(&amendment.kind).is_none()
        && postfiat_types::external_lane_committee_amendment_parts(&amendment.kind).is_none()
    {
        return None;
    }
    let lane_refusal = match (ledger, genesis_lanes) {
        (Some(ledger), _) => postfiat_types::external_lane_amendment_lane_refusal(
            &amendment.kind,
            ledger
                .external_lanes
                .iter()
                .map(|lane| lane.lane_id.as_str()),
        ),
        (None, Some(lanes)) => postfiat_types::external_lane_amendment_lane_refusal(
            &amendment.kind,
            lanes.iter().map(|lane| lane.id.as_str()),
        ),
        (None, None) => None,
    };
    if lane_refusal.is_some() {
        return lane_refusal;
    }
    let active = match active_validator_ids(governance) {
        Ok(active) => active,
        Err(error) => {
            let code = if postfiat_types::external_lane_release_cap_amendment_lane(&amendment.kind)
                .is_some()
            {
                postfiat_types::EXTERNAL_LANE_RELEASE_CAP_AUTHORITY_INVALID
            } else {
                postfiat_types::EXTERNAL_LANE_COMMITTEE_MOVE_AUTHORITY_INVALID
            };
            return Some((
                code,
                format!("governed lane amendment has no active validator set: {error}"),
            ));
        }
    };
    postfiat_types::external_lane_amendment_authority_refusal(amendment, Some(&active)).or_else(
        || postfiat_types::external_lane_amendment_slot_refusal(amendment, Some(block_height)),
    )
}

pub(super) fn pq_governance_domain_rejection(
    amendment: &GovernanceAmendment,
    genesis: Option<&Genesis>,
) -> Option<(&'static str, String)> {
    if postfiat_types::is_pq_quota_governance_kind(&amendment.kind)
        && (!postfiat_types::pq_rehearsal_domain(&amendment.chain_id, &amendment.genesis_hash)
            || genesis.is_none_or(|g| {
                g.chain_id != amendment.chain_id
                    || genesis_hash(g) != amendment.genesis_hash
                    || g.protocol_version != amendment.protocol_version
            }))
    {
        return Some(("pq_governance_domain", "pq_governance_domain".into()));
    }
    if postfiat_types::pq_fee_governance_kind(&amendment.kind)
        && !(postfiat_types::pq_rehearsal_domain(&amendment.chain_id, &amendment.genesis_hash)
            && genesis.is_some_and(|g| {
                postfiat_types::pq_rehearsal_domain(&g.chain_id, &genesis_hash(g))
            }))
    {
        return Some((
            "unsupported_governance_amendment_kind",
            format!("unsupported governance amendment kind `{}`", amendment.kind),
        ));
    }
    None
}

/// Check the ledger at both drafting and inclusion. Only the latest approved
/// EVM route binds each asset. Older epochs still govern their own obligations.
fn validate_vault_bridge_proof_lock_bindings(
    governance: &GovernanceState,
    ledger: Option<&LedgerState>,
) -> Result<(), String> {
    let mut latest = std::collections::BTreeMap::new();
    for record in postfiat_execution::vault_bridge_nav_routes(governance) {
        let route = &record.profile;
        let key = (route.route_epoch, route.activation_height);
        let entry = latest.entry(&route.asset_id).or_insert((key, record));
        if key > entry.0 {
            *entry = (key, record);
        } else if key == entry.0 && record.profile_hash != entry.1.profile_hash {
            return Err(format!("ambiguous approved route for {}", route.asset_id));
        }
    }
    for (asset_id, (_, record)) in latest {
        let ledger = ledger.ok_or("vault bridge proof lock requires the canonical ledger")?;
        validate_vault_bridge_route_profile_against_ledger(
            ledger,
            &record.profile,
            &record.profile_hash,
        )
        .and_then(|()| {
            postfiat_execution::validate_live_vault_bridge_profiles(governance, ledger, asset_id)
        })
        .map_err(|error| format!("{asset_id}: {error}"))?;
    }
    Ok(())
}

pub(super) fn bridge_amendment_rejection(
    governance: &GovernanceState,
    ledger: Option<&LedgerState>,
    genesis: Option<&Genesis>,
    amendment: &GovernanceAmendment,
    block_height: u64,
) -> Option<(&'static str, String)> {
    use postfiat_types::{
        BRIDGE_GUARDRAIL_PREREQUISITE_MISSING, BRIDGE_QUORUM_V2_PREFIX,
        GOVERNANCE_KIND_BRIDGE_CANCEL_V2_ACTIVATION_HEIGHT as CANCEL,
        GOVERNANCE_KIND_BRIDGE_QUORUM_POLICY_V2_ACTIVATION_HEIGHT as QUORUM,
        GOVERNANCE_KIND_NAVCOIN_OVERLAY_GUARDRAILS_V1_ACTIVATION_HEIGHT as NAV,
        INVALID_BRIDGE_QUORUM_V2_BINDING,
    };
    let kind = amendment.kind.as_str();
    if kind == postfiat_types::GOVERNANCE_KIND_VAULT_BRIDGE_PROOF_LOCK_V1_ACTIVATION_HEIGHT {
        return validate_vault_bridge_proof_lock_bindings(governance, ledger)
            .err()
            .map(|error| ("vault_bridge_route_authority_mismatch", error));
    }
    if !matches!(kind, QUORUM | CANCEL | NAV) && !kind.starts_with(BRIDGE_QUORUM_V2_PREFIX) {
        return None;
    }
    let quorum = genesis
        .and_then(|g| g.bridge_quorum_policy_v2_activation_height)
        .or_else(|| governance.bridge_quorum_policy_v2_activation_height());
    let cancel = genesis
        .and_then(|g| g.bridge_cancel_v2_activation_height)
        .or_else(|| governance.bridge_cancel_v2_activation_height());
    let nav = genesis
        .and_then(|g| g.navcoin_overlay_guardrails_v1_activation_height)
        .or_else(|| governance.navcoin_overlay_guardrails_v1_activation_height());
    let scale = genesis
        .and_then(|g| g.navcoin_valuation_scale_v1_activation_height)
        .or_else(|| governance.navcoin_valuation_scale_v1_activation_height());
    let target = u64::from(amendment.value);
    let scheduled = |height: Option<u64>| height.is_some_and(|h| h > 0 && h <= target);
    let missing = || {
        (
            BRIDGE_GUARDRAIL_PREREQUISITE_MISSING,
            "required bridge or valuation guardrail is not scheduled by activation".into(),
        )
    };
    let (existing, code) = match kind {
        QUORUM => (quorum, "invalid_bridge_quorum_policy_v2_activation_height"),
        CANCEL => (cancel, "invalid_bridge_cancel_v2_activation_height"),
        NAV => (
            nav,
            "invalid_navcoin_overlay_guardrails_v1_activation_height",
        ),
        _ => {
            let invalid = || {
                (
                    INVALID_BRIDGE_QUORUM_V2_BINDING,
                    "missing, invalid or repeated governed roster binding".into(),
                )
            };
            let Some(binding) = postfiat_types::BridgeQuorumBinding::parse(kind, amendment.value)
            else {
                return Some(invalid());
            };
            if !quorum.is_some_and(|h| h > 0 && h <= block_height) {
                return Some(missing());
            }
            let (Some(g), Some(ledger)) = (genesis, ledger) else {
                return Some(invalid());
            };
            let weighted_root = |b: &postfiat_types::BridgeQuorumBinding| {
                postfiat_execution::weighted_bridge_authority(g, ledger, b)
                    .ok()?
                    .weighted
                    .map(|c| c.committee_root)
            };
            let Some(root) = weighted_root(&binding) else {
                return Some(invalid());
            };
            if amendment.chain_id != g.chain_id
                || amendment.genesis_hash != postfiat_execution::genesis_hash(g)
                || amendment.protocol_version != g.protocol_version
                || governance.amendments.iter().any(|a| {
                    postfiat_types::BridgeQuorumBinding::parse(&a.kind, a.value).is_some_and(
                        |prior| {
                            (prior.epoch == binding.epoch
                                && prior.source_root == binding.source_root)
                                || weighted_root(&prior) == Some(root)
                        },
                    )
                })
            {
                return Some(invalid());
            }
            return None;
        }
    };
    // Drafting checks the next block before a proposal enters the lifecycle.
    // Execution also checks the actual inclusion height in the lifecycle guard.
    if target <= block_height {
        return Some((code, "activation must follow the amendment block".into()));
    }
    if existing.is_some() || governance.amendments.iter().any(|a| a.kind == kind) {
        return Some((code, "activation already scheduled".into()));
    }
    if (kind == CANCEL && !scheduled(quorum))
        || (kind == NAV
            && !(scheduled(cancel)
                && scheduled(quorum)
                && scheduled(scale)
                && scheduled(governance.navcoin_vault_safety_v1_activation_height())))
    {
        return Some(missing());
    }
    None
}

/// The lifecycle checks, then the ones that read the genesis: every path that
/// accepts an amendment (admission, batch building, execution, replay) runs it.
pub(super) fn governance_amendment_rejection_with_genesis(
    amendment: &GovernanceAmendment,
    block_height: u64,
    genesis: Option<&Genesis>,
) -> Option<(&'static str, String)> {
    pq_governance_domain_rejection(amendment, genesis)
        .or_else(|| governance_amendment_lifecycle_rejection(amendment, block_height))
        .or_else(|| external_lane_export_root_consensus_v2_rejection(amendment, genesis))
}

/// The export root needs consensus v2 finality from its activation height on
/// (`external_lane_export_root_for_block` errors otherwise), so a ratified
/// activation where consensus v2 is not active would stop block production at
/// that height: it is refused, as `init` refuses such a genesis. Without a
/// genesis the consensus v2 activation is unknown and the amendment is refused.
/// No existing chain carries this kind, so replay is unchanged. The
/// bridge-exit root's activation rule stays as it is.
pub(super) fn external_lane_export_root_consensus_v2_rejection(
    amendment: &GovernanceAmendment,
    genesis: Option<&Genesis>,
) -> Option<(&'static str, String)> {
    if amendment.kind != postfiat_types::GOVERNANCE_KIND_EXTERNAL_LANE_EXPORT_ROOT_ACTIVATION_HEIGHT
    {
        return None;
    }
    let height = u64::from(amendment.value);
    if genesis.is_some_and(|genesis| consensus_v2_active_at(genesis, height)) {
        return None;
    }
    Some((
        EXTERNAL_LANE_EXPORT_ROOT_ACTIVATION_REQUIRES_CONSENSUS_V2,
        format!(
            "external-lane export-root activation height {height} is below the consensus v2 activation height"
        ),
    ))
}

pub(super) const EXTERNAL_LANE_EXPORT_ROOT_ACTIVATION_REQUIRES_CONSENSUS_V2: &str =
    "external_lane_export_root_activation_requires_consensus_v2";

pub(super) fn governance_amendment_lifecycle_rejection(
    amendment: &GovernanceAmendment,
    block_height: u64,
) -> Option<(&'static str, String)> {
    if amendment.kind.starts_with(postfiat_types::DEX_GRID_PREFIX) {
        if let Err(error) = postfiat_types::DexGrid::parse(&amendment.kind) {
            return Some(("invalid_dex_grid", error));
        }
        if u64::from(amendment.value) <= block_height {
            return Some((
                "invalid_dex_grid_height",
                "DEX grid must be scheduled after its amendment block".into(),
            ));
        }
    }
    if (amendment
        .kind
        .starts_with(postfiat_types::BRIDGE_QUORUM_V2_PREFIX)
        || amendment.kind == "bridge_quorum_v2")
        && postfiat_types::BridgeQuorumBinding::parse(&amendment.kind, amendment.value).is_none()
    {
        return Some((
            postfiat_types::INVALID_BRIDGE_QUORUM_V2_BINDING,
            "invalid bridge roster root, weights or authority epoch".into(),
        ));
    }
    if postfiat_types::is_pq_quota_governance_kind(&amendment.kind) {
        use postfiat_types::pq_proof_quota::*;
        return validate_quota_lifecycle(amendment)
            .and_then(|_| validate_quota_value(&amendment.kind, amendment.value))
            .and_then(|_| validate_quota_lead(amendment, block_height))
            .err()
            .map(|e| (e.code(), e.to_string()));
    }
    if let Some(refusal) =
        postfiat_types::external_lane_amendment_refusal(&amendment.kind, amendment.value)
    {
        return Some(refusal);
    }
    if amendment.kind == postfiat_types::GOVERNANCE_KIND_YOLO_TARGET_ACTIVATION_HEIGHT
        && u64::from(amendment.value) <= block_height
    {
        return Some((
            "invalid_yolo_target_activation_height",
            "YOLO target activation must be scheduled strictly after the amendment block"
                .to_string(),
        ));
    }
    if amendment.kind == GOVERNANCE_KIND_ORCHARD_POOL_PAUSE && amendment.value > 1 {
        return Some((
            "invalid_orchard_pool_pause_value",
            "orchard pool pause amendment value must be 0 or 1".to_string(),
        ));
    }
    if amendment.kind == GOVERNANCE_KIND_ATOMIC_SWAP_PAUSE && amendment.value > 1 {
        return Some((
            "invalid_atomic_swap_pause_value",
            "atomic swap pause amendment value must be 0 or 1".to_string(),
        ));
    }
    if amendment.kind == GOVERNANCE_KIND_REPLICATED_STATE_V2_ACTIVATION_HEIGHT
        && u64::from(amendment.value) <= block_height
    {
        return Some((
            "invalid_replicated_state_v2_activation_height",
            "replicated-state-v2 activation must be scheduled strictly after the amendment block"
                .to_string(),
        ));
    }
    if amendment.kind == postfiat_types::GOVERNANCE_KIND_EXTERNAL_LANE_EXPORT_ROOT_ACTIVATION_HEIGHT
        && u64::from(amendment.value) <= block_height
    {
        return Some((
            "invalid_external_lane_export_root_activation_height",
            "external-lane export-root activation must be scheduled strictly after the amendment block"
                .to_string(),
        ));
    }
    if amendment.kind
        == postfiat_types::GOVERNANCE_KIND_CONSENSUS_V2_TIMEOUT_QC_MERGE_ACTIVATION_HEIGHT
        && u64::from(amendment.value) <= block_height
    {
        return Some((
            "invalid_consensus_v2_timeout_qc_merge_activation_height",
            "consensus v2 timeout-QC merge activation must be scheduled strictly after the amendment block"
                .to_string(),
        ));
    }
    if amendment.kind == GOVERNANCE_KIND_BRIDGE_EXIT_ROOT_ACTIVATION_HEIGHT
        && u64::from(amendment.value) <= block_height
    {
        return Some((
            "invalid_bridge_exit_root_activation_height",
            "bridge-exit-root activation must be scheduled strictly after the amendment block"
                .to_string(),
        ));
    }
    if postfiat_types::is_pq_rehearsal_kind(&amendment.kind)
        && amendment.value != 0
        && u64::from(amendment.value) <= block_height
    {
        return Some((
            "pq_activation_height",
            "schedule PQ rehearsal after the amendment block".into(),
        ));
    }
    if amendment.kind == GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT
        && u64::from(amendment.value) <= block_height
    {
        return Some((
            "invalid_shielded_atomic_batch_activation_height",
            "shielded atomic batch activation must be scheduled strictly after the amendment block"
                .to_string(),
        ));
    }
    if amendment.kind == GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_ENFORCEMENT_ACTIVATION_HEIGHT
        && u64::from(amendment.value) <= block_height
    {
        return Some((
            "invalid_asset_orchard_pricing_enforcement_activation_height",
            "Asset-Orchard pricing enforcement activation must be scheduled strictly after the amendment block"
                .to_string(),
        ));
    }
    if (amendment.kind
        == postfiat_types::GOVERNANCE_KIND_ASSET_ORCHARD_EGRESS_POLICY_ACTIVATION_HEIGHT
        || amendment.kind.starts_with(&format!(
            "{}:",
            postfiat_types::GOVERNANCE_KIND_ASSET_ORCHARD_EGRESS_POLICY_PREFIX_V1
        )))
        && u64::from(amendment.value) <= block_height
    {
        return Some((
            "invalid_asset_orchard_egress_policy_effective_height",
            "Asset-Orchard egress policy activation and records must take effect strictly after the amendment block"
                .to_string(),
        ));
    }
    if amendment.kind.starts_with(&format!(
        "{}:",
        postfiat_types::GOVERNANCE_KIND_ASSET_ORCHARD_EGRESS_POLICY_PREFIX_V1
    )) {
        if let Err(error) =
            postfiat_types::validate_asset_orchard_egress_policy_kind(&amendment.kind)
        {
            return Some(("invalid_asset_orchard_egress_policy_record", error));
        }
    }
    if amendment.kind == GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_MAX_NAV_AGE_BLOCKS
        && amendment.value == 0
    {
        return Some((
            "invalid_asset_orchard_pricing_max_nav_age_blocks",
            "Asset-Orchard pricing max NAV age must be nonzero".to_string(),
        ));
    }
    if amendment.kind == GOVERNANCE_KIND_RECIPIENT_FORMAT_ACTIVATION_HEIGHT
        && u64::from(amendment.value) <= block_height
    {
        return Some((
            "invalid_recipient_format_activation_height",
            "recipient-format activation must be scheduled strictly after the amendment block"
                .to_string(),
        ));
    }
    if amendment.kind == GOVERNANCE_KIND_ORCHARD_AWARE_BRIDGE_CLAIM_ACTIVATION_HEIGHT
        && u64::from(amendment.value) <= block_height
    {
        return Some((
            "invalid_orchard_aware_bridge_claim_activation_height",
            "Orchard-aware bridge-claim activation must be scheduled strictly after the amendment block"
                .to_string(),
        ));
    }
    if amendment.kind == GOVERNANCE_KIND_REJECTED_TX_FEE_ACTIVATION_HEIGHT
        && u64::from(amendment.value) <= block_height
    {
        return Some((
            "invalid_rejected_tx_fee_activation_height",
            "rejected-transaction fee activation must be scheduled strictly after the amendment block"
                .to_string(),
        ));
    }
    if amendment.kind == GOVERNANCE_KIND_REQUIRE_MEMO_ACTIVATION_HEIGHT
        && u64::from(amendment.value) <= block_height
    {
        return Some((
            "invalid_require_memo_activation_height",
            "require-memo activation must be scheduled strictly after the amendment block"
                .to_string(),
        ));
    }
    for (kind, code, rule) in [
        (
            GOVERNANCE_KIND_REJECTED_TX_FEE_V2_ACTIVATION_HEIGHT,
            "invalid_rejected_tx_fee_v2_activation_height",
            "rejected-transaction fee",
        ),
        (
            GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT,
            "invalid_require_memo_v2_activation_height",
            "require-memo",
        ),
        (
            GOVERNANCE_KIND_RECIPIENT_FORMAT_V2_ACTIVATION_HEIGHT,
            "invalid_recipient_format_v2_activation_height",
            "recipient-format",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_FEE_SCHEDULE_V1_ACTIVATION_HEIGHT,
            "invalid_fee_schedule_v1_activation_height",
            "fee-schedule-v1",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_FEE_SCHEDULE_V2_ACTIVATION_HEIGHT,
            "invalid_fee_schedule_v2_activation_height",
            "fee-schedule-v2",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT,
            "invalid_fastpay_fee_v1_activation_height",
            "fastpay-fee-v1",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_NFT_SCALING_V1_ACTIVATION_HEIGHT,
            "invalid_nft_scaling_v1_activation_height",
            "nft-scaling-v1",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_ASSET_GATE_V1_ACTIVATION_HEIGHT,
            "invalid_asset_gate_v1_activation_height",
            "asset-gate-v1",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_DEX_FILL_BUDGET_V1_ACTIVATION_HEIGHT,
            "invalid_dex_fill_budget_v1_activation_height",
            "dex-fill-budget-v1",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_DEX_LIMIT_PRICE_V1_ACTIVATION_HEIGHT,
            "invalid_dex_limit_price_v1_activation_height",
            "dex-limit-price-v1",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_ORCHARD_DEPOSIT_BINDING_V1_ACTIVATION_HEIGHT,
            "invalid_orchard_deposit_binding_v1_activation_height",
            "orchard-deposit-binding-v1",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_NAVCOIN_VAULT_SAFETY_V1_ACTIVATION_HEIGHT,
            "invalid_navcoin_vault_safety_v1_activation_height",
            "navcoin-vault-safety-v1",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_VAULT_BRIDGE_PROOF_LOCK_V1_ACTIVATION_HEIGHT,
            "invalid_vault_bridge_proof_lock_v1_activation_height",
            "vault-bridge-proof-lock-v1",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_VAULT_BRIDGE_DEPOSIT_LIVENESS_V1_ACTIVATION_HEIGHT,
            "invalid_vault_bridge_deposit_liveness_v1_activation_height",
            "vault-bridge-deposit-liveness-v1",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_PFUSDC_ARC_RECOVERY_V1_ACTIVATION_HEIGHT,
            "invalid_pfusdc_arc_recovery_v1_activation_height",
            "pfusdc-arc-recovery-v1",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_GOVERNANCE_BFT_QUORUM_V1_ACTIVATION_HEIGHT,
            "invalid_governance_bft_quorum_v1_activation_height",
            "governance-bft-quorum-v1",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_FASTPAY_COMMITTEE_RULES_V1_ACTIVATION_HEIGHT,
            "invalid_fastpay_committee_rules_v1_activation_height",
            "fastpay-committee-rules-v1",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_FASTPAY_RECOVERY_V2_ACTIVATION_HEIGHT,
            "invalid_fastpay_recovery_v2_activation_height",
            "fastpay-recovery-v2",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_FASTPAY_PRUNING_V1_ACTIVATION_HEIGHT,
            "invalid_fastpay_pruning_v1_activation_height",
            "fastpay-pruning-v1",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_FASTPAY_REDEMPTION_V1_ACTIVATION_HEIGHT,
            "invalid_fastpay_redemption_v1_activation_height",
            "fastpay-redemption-v1",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_FASTPAY_STRICT_VOTES_V1_ACTIVATION_HEIGHT,
            "invalid_fastpay_strict_votes_v1_activation_height",
            "fastpay-strict-votes-v1",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_ESCROW_SECURITY_V2_ACTIVATION_HEIGHT,
            "invalid_escrow_security_v2_activation_height",
            "escrow-security-v2",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_SOLANA_EPOCH_HISTORY_BOUNDS_V1_ACTIVATION_HEIGHT,
            "invalid_solana_epoch_history_bounds_v1_activation_height",
            "solana-epoch-history-bounds-v1",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_NAVCOIN_VALUATION_SCALE_V1_ACTIVATION_HEIGHT,
            "invalid_navcoin_valuation_scale_v1_activation_height",
            "navcoin-valuation-scale-v1",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_BRIDGE_QUORUM_POLICY_V2_ACTIVATION_HEIGHT,
            "invalid_bridge_quorum_policy_v2_activation_height",
            "bridge-quorum-policy-v2",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_BRIDGE_CANCEL_V2_ACTIVATION_HEIGHT,
            "invalid_bridge_cancel_v2_activation_height",
            "bridge-cancel-v2",
        ),
        (
            postfiat_types::GOVERNANCE_KIND_NAVCOIN_OVERLAY_GUARDRAILS_V1_ACTIVATION_HEIGHT,
            "invalid_navcoin_overlay_guardrails_v1_activation_height",
            "navcoin-overlay-guardrails-v1",
        ),
    ] {
        if amendment.kind == kind && u64::from(amendment.value) <= block_height {
            return Some((
                code,
                format!(
                    "{rule} v2 activation must be scheduled strictly after the amendment block"
                ),
            ));
        }
    }
    if amendment.kind
        == postfiat_types::GOVERNANCE_KIND_ARBITRUM_BRIDGE_RETIREMENT_V1_ACTIVATION_HEIGHT
        && u64::from(amendment.value) <= block_height
    {
        return Some((
            "invalid_arbitrum_bridge_retirement_v1_activation_height",
            "Arbitrum bridge retirement must be scheduled strictly after the amendment block"
                .to_string(),
        ));
    }
    if amendment.kind
        == postfiat_types::GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT
        && u64::from(amendment.value) <= block_height
    {
        return Some((
            "invalid_orchard_ingress_binding_v1_activation_height",
            "orchard-ingress-binding-v1 activation must be scheduled strictly after the amendment block"
                .to_string(),
        ));
    }
    if amendment.kind
        == postfiat_types::GOVERNANCE_KIND_ASSET_ORCHARD_SOUND_CIRCUITS_V1_ACTIVATION_HEIGHT
        && u64::from(amendment.value) <= block_height
    {
        return Some((
            "invalid_asset_orchard_sound_circuits_v1_activation_height",
            "asset-orchard-sound-circuits-v1 activation must be scheduled strictly after the amendment block"
                .to_string(),
        ));
    }
    if amendment.kind == GOVERNANCE_KIND_PFUSDC_SOURCE_SERIES_ACTIVATION_HEIGHT
        && u64::from(amendment.value) <= block_height
    {
        return Some((
            "invalid_pfusdc_source_series_activation_height",
            "pfUSDC source-series activation must be scheduled strictly after the amendment block"
                .to_string(),
        ));
    }
    if amendment.paused {
        return Some((
            "governance_amendment_paused",
            "governance amendment is paused".to_string(),
        ));
    }
    if amendment.veto_until_height > 0 && block_height <= amendment.veto_until_height {
        return Some((
            "governance_amendment_veto_window",
            format!(
                "governance amendment veto window is active until height {}",
                amendment.veto_until_height
            ),
        ));
    }
    if amendment.activation_height > 0 && block_height < amendment.activation_height {
        return Some((
            "governance_amendment_activation_pending",
            format!(
                "governance amendment activation height {} is not reached at height {block_height}",
                amendment.activation_height
            ),
        ));
    }
    None
}

pub(super) const ORCHARD_INGRESS_BINDING_V1_ACTIVATION_NOT_EARLIER: &str =
    "orchard_ingress_binding_v1_activation_not_earlier";

pub(super) const ASSET_ORCHARD_SOUND_CIRCUITS_V1_ACTIVATION_NOT_EARLIER: &str =
    "asset_orchard_sound_circuits_v1_activation_not_earlier";

pub(super) fn ensure_orchard_ingress_binding_v1_activation_earlier(
    genesis: &Genesis,
    governance: &GovernanceState,
    batch: &GovernanceActionBatch,
) -> io::Result<()> {
    let mut current =
        postfiat_types::orchard_ingress_binding_v1_activation_height(genesis, governance);
    for amendment in &batch.amendments {
        if amendment.kind
            != postfiat_types::GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT
        {
            continue;
        }
        let candidate = u64::from(amendment.value);
        if let Some(existing) = current {
            if candidate >= existing {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "{ORCHARD_INGRESS_BINDING_V1_ACTIVATION_NOT_EARLIER}: orchard-ingress-binding-v1 activation height {candidate} does not move existing height {existing} earlier"
                    ),
                ));
            }
        }
        current = Some(candidate);
    }
    Ok(())
}

pub(super) fn ensure_asset_orchard_sound_circuits_v1_activation_earlier(
    genesis: &Genesis,
    governance: &GovernanceState,
    batch: &GovernanceActionBatch,
) -> io::Result<()> {
    let mut current =
        postfiat_types::asset_orchard_sound_circuits_v1_activation_height(genesis, governance);
    for amendment in &batch.amendments {
        if amendment.kind
            != postfiat_types::GOVERNANCE_KIND_ASSET_ORCHARD_SOUND_CIRCUITS_V1_ACTIVATION_HEIGHT
        {
            continue;
        }
        let candidate = u64::from(amendment.value);
        if let Some(existing) = current {
            if candidate >= existing {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "{ASSET_ORCHARD_SOUND_CIRCUITS_V1_ACTIVATION_NOT_EARLIER}: asset-orchard-sound-circuits-v1 activation height {candidate} does not move existing height {existing} earlier"
                    ),
                ));
            }
        }
        current = Some(candidate);
    }
    Ok(())
}

pub(super) fn ensure_governance_batch_lifecycle_ready(
    genesis: &Genesis,
    batch: &GovernanceActionBatch,
    block_height: u64,
) -> io::Result<()> {
    let genesis = Some(genesis);
    for amendment in batch
        .amendments
        .iter()
        .chain(
            batch
                .fastswap_bootstraps
                .iter()
                .map(|bootstrap| &bootstrap.amendment),
        )
        .chain(
            batch
                .fastpay_recovery_bootstraps
                .iter()
                .map(|bootstrap| &bootstrap.amendment),
        )
        .chain(
            batch
                .vault_bridge_route_profile_activations
                .iter()
                .map(|activation| &activation.amendment),
        )
    {
        if let Some((code, message)) =
            governance_amendment_rejection_with_genesis(amendment, block_height, genesis)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{code}: {message}"),
            ));
        }
    }
    Ok(())
}

pub(super) fn apply_governance_amendment_with_lifecycle_records(
    governance: &mut GovernanceState,
    amendment: GovernanceAmendment,
    batch_id: &str,
    activated_height: u64,
) {
    let previous_value = governance_amendment_current_value(governance, &amendment.kind);
    let supersession_record = governance_amendment_supersession_record(
        governance,
        &amendment,
        batch_id,
        activated_height,
        previous_value,
    );
    let rollback_record = governance_amendment_rollback_record(
        governance,
        &amendment,
        batch_id,
        activated_height,
        previous_value,
    );
    let record = governance_amendment_activation_record(
        governance,
        &amendment,
        batch_id,
        activated_height,
        previous_value,
    );
    governance.apply(amendment);
    governance.amendment_activation_records.push(record);
    if let Some(record) = supersession_record {
        governance.amendment_supersession_records.push(record);
    }
    if let Some(record) = rollback_record {
        governance.amendment_rollback_records.push(record);
    }
}

/// A release cap amendment has no arm and records 0: the cap in force at
/// its commit height needs the genesis lane (its cap and window), which the
/// governance-only replay paths do not carry. `external_lane_info` reports
/// the cap in force (`release_cap_schedule_at`).
fn same_amendment_family(left: &str, right: &str) -> bool {
    left == right
        || (postfiat_types::is_pq_rehearsal_kind(left)
            && postfiat_types::is_pq_rehearsal_kind(right))
}

pub(super) fn governance_amendment_current_value(governance: &GovernanceState, kind: &str) -> u32 {
    match kind {
        k if k.starts_with(postfiat_types::DEX_GRID_PREFIX) => governance
            .amendments
            .iter()
            .rev()
            .find(|am| am.kind == k)
            .map_or(0, |am| am.value),
        GOVERNANCE_KIND_VALIDATOR_SET => governance.active_validator_count,
        GOVERNANCE_KIND_CRYPTO_POLICY => governance.crypto_policy_version,
        GOVERNANCE_KIND_BRIDGE_WITNESS_EPOCH => governance.bridge_witness_epoch,
        GOVERNANCE_KIND_AUTHORITY_MODE => governance.authority_mode,
        GOVERNANCE_KIND_ORCHARD_POOL_PAUSE => u32::from(governance.orchard_pool_paused),
        GOVERNANCE_KIND_ATOMIC_SWAP_PAUSE => u32::from(governance.atomic_swap_paused),
        GOVERNANCE_KIND_BRIDGE_VERIFICATION_ACTIVATION_HEIGHT => governance
            .bridge_verification_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        GOVERNANCE_KIND_ORCHARD_AWARE_BRIDGE_CLAIM_ACTIVATION_HEIGHT => governance
            .orchard_aware_bridge_claim_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        GOVERNANCE_KIND_PFUSDC_SOURCE_SERIES_ACTIVATION_HEIGHT => governance
            .pfusdc_source_series_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_YOLO_TARGET_ACTIVATION_HEIGHT => governance
            .yolo_target_activation_height()
            .and_then(|h| u32::try_from(h).ok())
            .unwrap_or(0),
        GOVERNANCE_KIND_ATOMIC_SWAP_ACTIVATION_HEIGHT => governance
            .atomic_swap_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        GOVERNANCE_KIND_REJECTED_TX_FEE_ACTIVATION_HEIGHT => governance
            .rejected_tx_fee_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        GOVERNANCE_KIND_REQUIRE_MEMO_ACTIVATION_HEIGHT => governance
            .require_memo_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        GOVERNANCE_KIND_REJECTED_TX_FEE_V2_ACTIVATION_HEIGHT => governance
            .rejected_tx_fee_v2_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT => governance
            .require_memo_v2_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        GOVERNANCE_KIND_RECIPIENT_FORMAT_V2_ACTIVATION_HEIGHT => governance
            .recipient_format_v2_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        GOVERNANCE_KIND_REPLICATED_STATE_V2_ACTIVATION_HEIGHT => governance
            .replicated_state_v2_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        GOVERNANCE_KIND_BRIDGE_EXIT_ROOT_ACTIVATION_HEIGHT => governance
            .bridge_exit_root_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_EXTERNAL_LANE_EXPORT_ROOT_ACTIVATION_HEIGHT => governance
            .external_lane_export_root_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_CONSENSUS_V2_TIMEOUT_QC_MERGE_ACTIVATION_HEIGHT => {
            governance
                .consensus_v2_timeout_qc_merge_activation_height()
                .and_then(|height| u32::try_from(height).ok())
                .unwrap_or(0)
        }
        postfiat_types::GOVERNANCE_KIND_FEE_SCHEDULE_V1_ACTIVATION_HEIGHT => governance
            .fee_schedule_v1_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_FEE_SCHEDULE_V2_ACTIVATION_HEIGHT => governance
            .fee_schedule_v2_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT => governance
            .fastpay_fee_v1_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_NFT_SCALING_V1_ACTIVATION_HEIGHT => governance
            .nft_scaling_v1_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_ASSET_GATE_V1_ACTIVATION_HEIGHT => governance
            .asset_gate_v1_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_DEX_FILL_BUDGET_V1_ACTIVATION_HEIGHT => governance
            .dex_fill_budget_v1_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_DEX_LIMIT_PRICE_V1_ACTIVATION_HEIGHT => governance
            .dex_limit_price_v1_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_ORCHARD_DEPOSIT_BINDING_V1_ACTIVATION_HEIGHT => governance
            .orchard_deposit_binding_v1_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_NAVCOIN_VAULT_SAFETY_V1_ACTIVATION_HEIGHT => governance
            .navcoin_vault_safety_v1_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_VAULT_BRIDGE_PROOF_LOCK_V1_ACTIVATION_HEIGHT => governance
            .vault_bridge_proof_lock_v1_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_VAULT_BRIDGE_DEPOSIT_LIVENESS_V1_ACTIVATION_HEIGHT => {
            governance
                .vault_bridge_deposit_liveness_v1_activation_height()
                .and_then(|height| u32::try_from(height).ok())
                .unwrap_or(0)
        }
        postfiat_types::GOVERNANCE_KIND_ARBITRUM_BRIDGE_RETIREMENT_V1_ACTIVATION_HEIGHT => {
            governance
                .arbitrum_bridge_retirement_v1_activation_height()
                .and_then(|height| u32::try_from(height).ok())
                .unwrap_or(0)
        }
        postfiat_types::GOVERNANCE_KIND_PFUSDC_ARC_RECOVERY_V1_ACTIVATION_HEIGHT => governance
            .pfusdc_arc_recovery_v1_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT => governance
            .orchard_ingress_binding_v1_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_ASSET_ORCHARD_SOUND_CIRCUITS_V1_ACTIVATION_HEIGHT => {
            governance
                .asset_orchard_sound_circuits_v1_activation_height()
                .and_then(|height| u32::try_from(height).ok())
                .unwrap_or(0)
        }
        postfiat_types::GOVERNANCE_KIND_GOVERNANCE_BFT_QUORUM_V1_ACTIVATION_HEIGHT => governance
            .governance_bft_quorum_v1_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_FASTPAY_COMMITTEE_RULES_V1_ACTIVATION_HEIGHT => governance
            .fastpay_committee_rules_v1_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_FASTPAY_RECOVERY_V2_ACTIVATION_HEIGHT => governance
            .fastpay_recovery_v2_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_FASTPAY_PRUNING_V1_ACTIVATION_HEIGHT => governance
            .fastpay_pruning_v1_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_FASTPAY_REDEMPTION_V1_ACTIVATION_HEIGHT => governance
            .fastpay_redemption_v1_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_FASTPAY_STRICT_VOTES_V1_ACTIVATION_HEIGHT => governance
            .fastpay_strict_votes_v1_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_ESCROW_SECURITY_V2_ACTIVATION_HEIGHT => governance
            .escrow_security_v2_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_SOLANA_EPOCH_HISTORY_BOUNDS_V1_ACTIVATION_HEIGHT => {
            governance
                .solana_epoch_history_bounds_v1_activation_height()
                .and_then(|height| u32::try_from(height).ok())
                .unwrap_or(0)
        }
        postfiat_types::GOVERNANCE_KIND_NAVCOIN_VALUATION_SCALE_V1_ACTIVATION_HEIGHT => governance
            .navcoin_valuation_scale_v1_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_BRIDGE_QUORUM_POLICY_V2_ACTIVATION_HEIGHT => governance
            .bridge_quorum_policy_v2_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_BRIDGE_CANCEL_V2_ACTIVATION_HEIGHT => governance
            .bridge_cancel_v2_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        postfiat_types::GOVERNANCE_KIND_NAVCOIN_OVERLAY_GUARDRAILS_V1_ACTIVATION_HEIGHT => {
            governance
                .navcoin_overlay_guardrails_v1_activation_height()
                .and_then(|height| u32::try_from(height).ok())
                .unwrap_or(0)
        }
        kind if postfiat_types::is_pq_rehearsal_kind(kind)
            || postfiat_types::is_pq_quota_governance_kind(kind) =>
        {
            governance
                .amendments
                .iter()
                .rev()
                .find(|a| same_amendment_family(&a.kind, kind))
                .map_or(0, |a| a.value)
        }
        GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT => governance
            .shielded_atomic_batch_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        GOVERNANCE_KIND_RECIPIENT_FORMAT_ACTIVATION_HEIGHT => governance
            .recipient_format_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_ENFORCEMENT_ACTIVATION_HEIGHT => governance
            .asset_orchard_pricing_enforcement_activation_height()
            .and_then(|height| u32::try_from(height).ok())
            .unwrap_or(0),
        GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_MAX_NAV_AGE_BLOCKS => governance
            .asset_orchard_pricing_max_nav_age_blocks()
            .and_then(|blocks| u32::try_from(blocks).ok())
            .unwrap_or(0),
        _ => 0,
    }
}

pub(super) fn governance_agent_dry_run_rejection(
    governance: &GovernanceState,
    dry_run: &GovernanceAgentDryRunAmendment,
) -> Option<(&'static str, String)> {
    if let Err(error) = validate_governance_agent_dry_run_amendment(dry_run) {
        return Some(("invalid_governance_agent_dry_run", error.to_string()));
    }
    if governance
        .governance_agent_dry_run_records
        .iter()
        .any(|record| record.dry_run_id == dry_run.dry_run_id)
    {
        return Some((
            "duplicate_governance_agent_dry_run",
            "governance agent dry run already recorded".to_string(),
        ));
    }
    let latest = governance
        .governance_agent_dry_run_records
        .last()
        .map(|record| record.dry_run_id.as_str())
        .unwrap_or_default();
    if dry_run.expected_previous_dry_run_id != latest {
        return Some((
            "stale_governance_agent_dry_run",
            "governance agent dry run does not extend latest recorded dry run".to_string(),
        ));
    }
    None
}

pub(super) fn governance_agent_dry_run_record(
    dry_run: &GovernanceAgentDryRunAmendment,
    batch_id: &str,
    recorded_height: u64,
    previous_dry_run_id: String,
) -> GovernanceAgentDryRunRecord {
    let mut record = GovernanceAgentDryRunRecord {
        schema: GOVERNANCE_AGENT_DRY_RUN_RECORD_SCHEMA.to_string(),
        record_id: String::new(),
        dry_run_id: dry_run.dry_run_id.clone(),
        chain_id: dry_run.chain_id.clone(),
        genesis_hash: dry_run.genesis_hash.clone(),
        protocol_version: dry_run.protocol_version,
        batch_id: batch_id.to_string(),
        recorded_height,
        action_mode: dry_run.action_mode.clone(),
        previous_dry_run_id,
        bundle_hash: dry_run.bundle_hash.clone(),
        architecture_statement_hash: dry_run.architecture_statement_hash.clone(),
        objective_statement_hash: dry_run.objective_statement_hash.clone(),
        ruleset_hash: dry_run.ruleset_hash.clone(),
        compiled_policy_hash: dry_run.compiled_policy_hash.clone(),
        replay_bundle_root: dry_run.replay_bundle_root.clone(),
        replay_bundle_uri: dry_run.replay_bundle_uri.clone(),
        report_root: dry_run.report_root.clone(),
        report_uri: dry_run.report_uri.clone(),
        validator_registry_root_before: dry_run.validator_registry_root_before.clone(),
        validator_registry_root_after: dry_run.validator_registry_root_after.clone(),
        registry_mutation_count: dry_run.registry_mutation_count,
    };
    record.record_id = governance_agent_dry_run_record_id(&record);
    record
}

pub(super) fn validate_governance_agent_dry_run_amendment(
    dry_run: &GovernanceAgentDryRunAmendment,
) -> io::Result<()> {
    if dry_run.schema != GOVERNANCE_AGENT_DRY_RUN_AMENDMENT_SCHEMA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance agent dry-run amendment schema mismatch",
        ));
    }
    validate_chain_bound_id("governance agent dry_run_id", &dry_run.dry_run_id)?;
    validate_chain_id_text("governance agent chain_id", &dry_run.chain_id)?;
    validate_lower_hex_96("governance agent genesis_hash", &dry_run.genesis_hash)?;
    if dry_run.protocol_version == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance agent dry-run protocol_version must be nonzero",
        ));
    }
    if dry_run.action_mode != GOVERNANCE_AGENT_ACTION_MODE_DRY_RUN_VALIDATE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance agent dry-run action_mode must be DryRunValidate",
        ));
    }
    if !dry_run.expected_previous_dry_run_id.is_empty() {
        validate_chain_bound_id(
            "governance agent expected_previous_dry_run_id",
            &dry_run.expected_previous_dry_run_id,
        )?;
    }
    for (label, value) in [
        ("bundle_hash", dry_run.bundle_hash.as_str()),
        (
            "architecture_statement_hash",
            dry_run.architecture_statement_hash.as_str(),
        ),
        (
            "objective_statement_hash",
            dry_run.objective_statement_hash.as_str(),
        ),
        (
            "ruleset_source_bundle_hash",
            dry_run.ruleset_source_bundle_hash.as_str(),
        ),
        ("ruleset_hash", dry_run.ruleset_hash.as_str()),
        (
            "compiled_policy_ruleset_hash",
            dry_run.compiled_policy_ruleset_hash.as_str(),
        ),
        (
            "compiled_policy_hash",
            dry_run.compiled_policy_hash.as_str(),
        ),
        ("replay_bundle_root", dry_run.replay_bundle_root.as_str()),
        ("report_root", dry_run.report_root.as_str()),
        (
            "validator_registry_root_before",
            dry_run.validator_registry_root_before.as_str(),
        ),
        (
            "validator_registry_root_after",
            dry_run.validator_registry_root_after.as_str(),
        ),
    ] {
        validate_lower_hex_96(&format!("governance agent {label}"), value)?;
    }
    validate_chain_id_text(
        "governance agent replay_bundle_uri",
        &dry_run.replay_bundle_uri,
    )?;
    validate_chain_id_text("governance agent report_uri", &dry_run.report_uri)?;
    if dry_run.bundle_hash != dry_run.ruleset_source_bundle_hash {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance agent dry-run ruleset source bundle hash mismatch",
        ));
    }
    if dry_run.ruleset_hash != dry_run.compiled_policy_ruleset_hash {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance agent dry-run compiled policy ruleset hash mismatch",
        ));
    }
    if dry_run.validator_registry_root_before != dry_run.validator_registry_root_after {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance agent dry-run cannot change validator registry root",
        ));
    }
    if dry_run.registry_mutation_count != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance agent dry-run registry_mutation_count must be zero",
        ));
    }
    if dry_run.dry_run_id != governance_agent_dry_run_amendment_id(dry_run) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance agent dry-run id mismatch",
        ));
    }
    Ok(())
}

pub(super) fn validate_governance_agent_dry_run_record(
    expected_previous_dry_run_id: &str,
    record: &GovernanceAgentDryRunRecord,
) -> io::Result<()> {
    if record.schema != GOVERNANCE_AGENT_DRY_RUN_RECORD_SCHEMA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance agent dry-run record schema mismatch",
        ));
    }
    validate_chain_bound_id("governance agent dry-run record id", &record.record_id)?;
    validate_chain_bound_id("governance agent dry_run_id", &record.dry_run_id)?;
    if !record.previous_dry_run_id.is_empty() {
        validate_chain_bound_id(
            "governance agent previous_dry_run_id",
            &record.previous_dry_run_id,
        )?;
    }
    if record.previous_dry_run_id != expected_previous_dry_run_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance agent dry-run record lineage mismatch",
        ));
    }
    if record.action_mode != GOVERNANCE_AGENT_ACTION_MODE_DRY_RUN_VALIDATE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance agent dry-run record action_mode must be DryRunValidate",
        ));
    }
    validate_chain_id_text("governance agent dry-run record chain_id", &record.chain_id)?;
    validate_lower_hex_96(
        "governance agent dry-run record genesis_hash",
        &record.genesis_hash,
    )?;
    if record.protocol_version == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance agent dry-run record protocol_version must be nonzero",
        ));
    }
    validate_chain_id_text("governance agent dry-run record batch_id", &record.batch_id)?;
    for (label, value) in [
        ("bundle_hash", record.bundle_hash.as_str()),
        (
            "architecture_statement_hash",
            record.architecture_statement_hash.as_str(),
        ),
        (
            "objective_statement_hash",
            record.objective_statement_hash.as_str(),
        ),
        ("ruleset_hash", record.ruleset_hash.as_str()),
        ("compiled_policy_hash", record.compiled_policy_hash.as_str()),
        ("replay_bundle_root", record.replay_bundle_root.as_str()),
        ("report_root", record.report_root.as_str()),
        (
            "validator_registry_root_before",
            record.validator_registry_root_before.as_str(),
        ),
        (
            "validator_registry_root_after",
            record.validator_registry_root_after.as_str(),
        ),
    ] {
        validate_lower_hex_96(&format!("governance agent dry-run record {label}"), value)?;
    }
    validate_chain_id_text(
        "governance agent dry-run record replay_bundle_uri",
        &record.replay_bundle_uri,
    )?;
    validate_chain_id_text(
        "governance agent dry-run record report_uri",
        &record.report_uri,
    )?;
    if record.validator_registry_root_before != record.validator_registry_root_after {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance agent dry-run record changed validator registry root",
        ));
    }
    if record.registry_mutation_count != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance agent dry-run record mutation count must be zero",
        ));
    }
    if record.record_id != governance_agent_dry_run_record_id(record) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance agent dry-run record id mismatch",
        ));
    }
    Ok(())
}

pub(super) fn governance_agent_dry_run_amendment_id(
    dry_run: &GovernanceAgentDryRunAmendment,
) -> String {
    let payload = format!(
        "schema={}\nchain_id={}\ngenesis_hash={}\nprotocol_version={}\naction_mode={}\nexpected_previous_dry_run_id={}\nbundle_hash={}\narchitecture_statement_hash={}\nobjective_statement_hash={}\nruleset_source_bundle_hash={}\nruleset_hash={}\ncompiled_policy_ruleset_hash={}\ncompiled_policy_hash={}\nreplay_bundle_root={}\nreplay_bundle_uri={}\nreport_root={}\nreport_uri={}\nvalidator_registry_root_before={}\nvalidator_registry_root_after={}\nregistry_mutation_count={}\n",
        dry_run.schema,
        dry_run.chain_id,
        dry_run.genesis_hash,
        dry_run.protocol_version,
        dry_run.action_mode,
        dry_run.expected_previous_dry_run_id,
        dry_run.bundle_hash,
        dry_run.architecture_statement_hash,
        dry_run.objective_statement_hash,
        dry_run.ruleset_source_bundle_hash,
        dry_run.ruleset_hash,
        dry_run.compiled_policy_ruleset_hash,
        dry_run.compiled_policy_hash,
        dry_run.replay_bundle_root,
        dry_run.replay_bundle_uri,
        dry_run.report_root,
        dry_run.report_uri,
        dry_run.validator_registry_root_before,
        dry_run.validator_registry_root_after,
        dry_run.registry_mutation_count,
    );
    hash_hex(
        "postfiat.governance_agent_dry_run_amendment.v1",
        payload.as_bytes(),
    )
}

pub(super) fn governance_agent_dry_run_record_id(record: &GovernanceAgentDryRunRecord) -> String {
    let payload = format!(
        "schema={}\ndry_run_id={}\nchain_id={}\ngenesis_hash={}\nprotocol_version={}\nbatch_id={}\nrecorded_height={}\naction_mode={}\nprevious_dry_run_id={}\nbundle_hash={}\narchitecture_statement_hash={}\nobjective_statement_hash={}\nruleset_hash={}\ncompiled_policy_hash={}\nreplay_bundle_root={}\nreplay_bundle_uri={}\nreport_root={}\nreport_uri={}\nvalidator_registry_root_before={}\nvalidator_registry_root_after={}\nregistry_mutation_count={}\n",
        record.schema,
        record.dry_run_id,
        record.chain_id,
        record.genesis_hash,
        record.protocol_version,
        record.batch_id,
        record.recorded_height,
        record.action_mode,
        record.previous_dry_run_id,
        record.bundle_hash,
        record.architecture_statement_hash,
        record.objective_statement_hash,
        record.ruleset_hash,
        record.compiled_policy_hash,
        record.replay_bundle_root,
        record.replay_bundle_uri,
        record.report_root,
        record.report_uri,
        record.validator_registry_root_before,
        record.validator_registry_root_after,
        record.registry_mutation_count,
    );
    hash_hex(
        "postfiat.governance_agent_dry_run_record.v1",
        payload.as_bytes(),
    )
}

pub(super) fn governance_amendment_activation_record(
    governance: &GovernanceState,
    amendment: &GovernanceAmendment,
    batch_id: &str,
    activated_height: u64,
    previous_value: u32,
) -> GovernanceAmendmentActivationRecord {
    let mut record = GovernanceAmendmentActivationRecord {
        schema: GOVERNANCE_AMENDMENT_ACTIVATION_SCHEMA.to_string(),
        activation_record_id: String::new(),
        amendment_id: amendment.amendment_id.clone(),
        chain_id: amendment.chain_id.clone(),
        genesis_hash: amendment.genesis_hash.clone(),
        protocol_version: amendment.protocol_version,
        batch_id: batch_id.to_string(),
        kind: amendment.kind.clone(),
        value: amendment.value,
        previous_value,
        new_value: amendment.value,
        activation_height: amendment.activation_height,
        veto_until_height: amendment.veto_until_height,
        activated_height,
    };
    record.activation_record_id = governance_amendment_activation_record_id(&record);

    let expected_previous = governance_amendment_current_value(governance, &record.kind);
    debug_assert_eq!(record.previous_value, expected_previous);
    record
}

pub(super) fn governance_amendment_activation_record_id(
    record: &GovernanceAmendmentActivationRecord,
) -> String {
    let payload = format!(
        "schema={}\namendment_id={}\nchain_id={}\ngenesis_hash={}\nprotocol_version={}\nbatch_id={}\nkind={}\nvalue={}\nprevious_value={}\nnew_value={}\nactivation_height={}\nveto_until_height={}\nactivated_height={}\n",
        record.schema,
        record.amendment_id,
        record.chain_id,
        record.genesis_hash,
        record.protocol_version,
        record.batch_id,
        record.kind,
        record.value,
        record.previous_value,
        record.new_value,
        record.activation_height,
        record.veto_until_height,
        record.activated_height,
    );
    hash_hex(
        "postfiat.governance_amendment_activation_record.v1",
        payload.as_bytes(),
    )
}

pub(super) fn governance_amendment_supersession_record(
    governance: &GovernanceState,
    amendment: &GovernanceAmendment,
    batch_id: &str,
    supersession_height: u64,
    previous_value: u32,
) -> Option<GovernanceAmendmentSupersessionRecord> {
    let superseded = governance
        .amendments
        .iter()
        .rev()
        .find(|existing| same_amendment_family(&existing.kind, &amendment.kind))?;
    let mut record = GovernanceAmendmentSupersessionRecord {
        schema: GOVERNANCE_AMENDMENT_SUPERSESSION_SCHEMA.to_string(),
        supersession_record_id: String::new(),
        superseded_amendment_id: superseded.amendment_id.clone(),
        superseding_amendment_id: amendment.amendment_id.clone(),
        chain_id: amendment.chain_id.clone(),
        genesis_hash: amendment.genesis_hash.clone(),
        protocol_version: amendment.protocol_version,
        batch_id: batch_id.to_string(),
        kind: amendment.kind.clone(),
        previous_value,
        new_value: amendment.value,
        supersession_height,
    };
    record.supersession_record_id = governance_amendment_supersession_record_id(&record);
    Some(record)
}

pub(super) fn governance_amendment_supersession_record_id(
    record: &GovernanceAmendmentSupersessionRecord,
) -> String {
    let payload = format!(
        "schema={}\nsuperseded_amendment_id={}\nsuperseding_amendment_id={}\nchain_id={}\ngenesis_hash={}\nprotocol_version={}\nbatch_id={}\nkind={}\nprevious_value={}\nnew_value={}\nsupersession_height={}\n",
        record.schema,
        record.superseded_amendment_id,
        record.superseding_amendment_id,
        record.chain_id,
        record.genesis_hash,
        record.protocol_version,
        record.batch_id,
        record.kind,
        record.previous_value,
        record.new_value,
        record.supersession_height,
    );
    hash_hex(
        "postfiat.governance_amendment_supersession_record.v1",
        payload.as_bytes(),
    )
}

pub(super) fn governance_amendment_rollback_record(
    governance: &GovernanceState,
    amendment: &GovernanceAmendment,
    batch_id: &str,
    rollback_height: u64,
    previous_value: u32,
) -> Option<GovernanceAmendmentRollbackRecord> {
    let rolled_back = governance
        .amendments
        .iter()
        .rev()
        .find(|existing| same_amendment_family(&existing.kind, &amendment.kind))?;
    let restored = governance
        .amendments
        .iter()
        .rev()
        .skip_while(|existing| existing.amendment_id != rolled_back.amendment_id)
        .skip(1)
        .find(|existing| existing.kind == amendment.kind && existing.value == amendment.value)?;
    let mut record = GovernanceAmendmentRollbackRecord {
        schema: GOVERNANCE_AMENDMENT_ROLLBACK_SCHEMA.to_string(),
        rollback_record_id: String::new(),
        rolled_back_amendment_id: rolled_back.amendment_id.clone(),
        restored_amendment_id: restored.amendment_id.clone(),
        rollback_amendment_id: amendment.amendment_id.clone(),
        chain_id: amendment.chain_id.clone(),
        genesis_hash: amendment.genesis_hash.clone(),
        protocol_version: amendment.protocol_version,
        batch_id: batch_id.to_string(),
        kind: amendment.kind.clone(),
        previous_value,
        restored_value: amendment.value,
        rollback_height,
    };
    record.rollback_record_id = governance_amendment_rollback_record_id(&record);
    Some(record)
}

pub(super) fn governance_amendment_rollback_record_id(
    record: &GovernanceAmendmentRollbackRecord,
) -> String {
    let payload = format!(
        "schema={}\nrolled_back_amendment_id={}\nrestored_amendment_id={}\nrollback_amendment_id={}\nchain_id={}\ngenesis_hash={}\nprotocol_version={}\nbatch_id={}\nkind={}\nprevious_value={}\nrestored_value={}\nrollback_height={}\n",
        record.schema,
        record.rolled_back_amendment_id,
        record.restored_amendment_id,
        record.rollback_amendment_id,
        record.chain_id,
        record.genesis_hash,
        record.protocol_version,
        record.batch_id,
        record.kind,
        record.previous_value,
        record.restored_value,
        record.rollback_height,
    );
    hash_hex(
        "postfiat.governance_amendment_rollback_record.v1",
        payload.as_bytes(),
    )
}

pub(super) fn verify_governance_amendment_activation_records(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> io::Result<()> {
    if governance.amendments.len() != governance.amendment_activation_records.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment activation record count mismatch",
        ));
    }

    let mut seen_record_ids = HashSet::new();
    let mut seen_amendment_ids = HashSet::new();
    let mut replay = genesis.initial_governance();
    for (index, amendment) in governance.amendments.iter().enumerate() {
        let record = &governance.amendment_activation_records[index];
        if record.amendment_id != amendment.amendment_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "governance amendment activation record order mismatch for {}",
                    amendment.amendment_id
                ),
            ));
        }
        verify_governance_amendment_activation_record(
            &replay,
            amendment,
            record,
            governance.validator_registry_updates.is_empty(),
        )?;
        if !seen_record_ids.insert(record.activation_record_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate governance amendment activation record id",
            ));
        }
        if !seen_amendment_ids.insert(record.amendment_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate governance amendment activation record amendment id",
            ));
        }
        replay.apply(amendment.clone());
    }

    // Profile membership is verified against the scheduled roster at the committed tip.
    let active_validator_count_mismatch = genesis.validator_profile.is_none()
        && governance.validator_registry_updates.is_empty()
        && replay.active_validator_count != governance.active_validator_count;
    let authority_mode_mismatch = governance.cobalt_authority_transitions.is_empty()
        && replay.authority_mode != governance.authority_mode;
    if active_validator_count_mismatch
        || replay.crypto_policy_version != governance.crypto_policy_version
        || replay.bridge_witness_epoch != governance.bridge_witness_epoch
        || authority_mode_mismatch
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment activation replay does not match governance state",
        ));
    }
    Ok(())
}

pub(super) fn verify_governance_amendment_activation_record(
    replay: &GovernanceState,
    amendment: &GovernanceAmendment,
    record: &GovernanceAmendmentActivationRecord,
    can_replay_validator_set_previous_value: bool,
) -> io::Result<()> {
    if record.schema != GOVERNANCE_AMENDMENT_ACTIVATION_SCHEMA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment activation record schema mismatch",
        ));
    }
    if record.activation_record_id != governance_amendment_activation_record_id(record) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment activation record id mismatch",
        ));
    }
    if record.amendment_id != amendment.amendment_id
        || record.chain_id != amendment.chain_id
        || record.genesis_hash != amendment.genesis_hash
        || record.protocol_version != amendment.protocol_version
        || record.kind != amendment.kind
        || record.value != amendment.value
        || record.new_value != amendment.value
        || record.activation_height != amendment.activation_height
        || record.veto_until_height != amendment.veto_until_height
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment activation record does not match amendment",
        ));
    }
    if record.batch_id.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment activation record batch id is empty",
        ));
    }
    let can_replay_previous_value =
        amendment.kind != GOVERNANCE_KIND_VALIDATOR_SET || can_replay_validator_set_previous_value;
    if can_replay_previous_value
        && record.previous_value != governance_amendment_current_value(replay, &amendment.kind)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment activation record previous value mismatch",
        ));
    }
    if amendment.paused {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "paused governance amendment has an activation record",
        ));
    }
    if amendment.activation_height > 0 && record.activated_height < amendment.activation_height {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment activation record is before activation height",
        ));
    }
    if amendment.veto_until_height > 0 && record.activated_height <= amendment.veto_until_height {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment activation record is inside veto window",
        ));
    }
    Ok(())
}

pub(super) fn verify_governance_amendment_supersession_records(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> io::Result<()> {
    let expected = expected_governance_amendment_supersessions_with_previous(
        genesis.validator_count,
        &governance.amendments,
    );
    if expected.len() != governance.amendment_supersession_records.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment supersession record count mismatch",
        ));
    }

    let domain = cobalt_domain(genesis);
    let mut seen_record_ids = HashSet::new();
    let mut seen_superseding_ids = HashSet::new();
    for (index, (superseded, superseding, replayed_previous_value)) in expected.iter().enumerate() {
        let record = &governance.amendment_supersession_records[index];
        verify_governance_amendment_supersession_record_for_domain_with_previous(
            &domain,
            superseded,
            superseding,
            record,
            governance.validator_registry_updates.is_empty(),
            *replayed_previous_value,
        )?;
        if !seen_record_ids.insert(record.supersession_record_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate governance amendment supersession record id",
            ));
        }
        if !seen_superseding_ids.insert(record.superseding_amendment_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate governance amendment supersession record superseding amendment id",
            ));
        }
    }
    Ok(())
}

pub(super) fn expected_governance_amendment_supersessions_with_previous(
    validator_count: u32,
    amendments: &[GovernanceAmendment],
) -> Vec<(&GovernanceAmendment, &GovernanceAmendment, u32)> {
    let mut expected = Vec::new();
    let mut replay = GovernanceState::new(validator_count);
    for (index, amendment) in amendments.iter().enumerate() {
        if let Some(previous_index) = amendments[..index]
            .iter()
            .rposition(|previous| same_amendment_family(&previous.kind, &amendment.kind))
        {
            let replayed_previous_value =
                governance_amendment_current_value(&replay, &amendment.kind);
            expected.push((
                &amendments[previous_index],
                amendment,
                replayed_previous_value,
            ));
        }
        replay.apply(amendment.clone());
    }
    expected
}

pub(super) fn verify_governance_amendment_supersession_record_for_domain_with_previous(
    domain: &CobaltDomain,
    superseded: &GovernanceAmendment,
    superseding: &GovernanceAmendment,
    record: &GovernanceAmendmentSupersessionRecord,
    can_replay_validator_set_previous_value: bool,
    expected_previous_value: u32,
) -> io::Result<()> {
    if record.schema != GOVERNANCE_AMENDMENT_SUPERSESSION_SCHEMA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment supersession record schema mismatch",
        ));
    }
    if record.supersession_record_id != governance_amendment_supersession_record_id(record) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment supersession record id mismatch",
        ));
    }
    if record.superseded_amendment_id != superseded.amendment_id
        || record.superseding_amendment_id != superseding.amendment_id
        || record.chain_id != superseding.chain_id
        || record.genesis_hash != superseding.genesis_hash
        || record.protocol_version != superseding.protocol_version
        || record.kind != superseding.kind
        || !same_amendment_family(&record.kind, &superseded.kind)
        || record.new_value != superseding.value
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment supersession record does not match amendments",
        ));
    }
    let can_replay_previous_value =
        record.kind != GOVERNANCE_KIND_VALIDATOR_SET || can_replay_validator_set_previous_value;
    if can_replay_previous_value && record.previous_value != expected_previous_value {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment supersession record previous value mismatch",
        ));
    }
    if record.chain_id != domain.chain_id
        || record.genesis_hash != domain.genesis_hash
        || record.protocol_version != domain.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment supersession record domain mismatch",
        ));
    }
    if record.batch_id.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment supersession record batch id is empty",
        ));
    }
    if superseding.paused {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "paused governance amendment has a supersession record",
        ));
    }
    if superseding.activation_height > 0
        && record.supersession_height < superseding.activation_height
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment supersession record is before activation height",
        ));
    }
    if superseding.veto_until_height > 0
        && record.supersession_height <= superseding.veto_until_height
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment supersession record is inside veto window",
        ));
    }
    Ok(())
}

pub(super) fn verify_governance_amendment_rollback_records(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> io::Result<()> {
    let expected = expected_governance_amendment_rollbacks_with_previous(
        genesis.validator_count,
        &governance.amendments,
    );
    if expected.len() != governance.amendment_rollback_records.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment rollback record count mismatch",
        ));
    }

    let domain = cobalt_domain(genesis);
    let mut seen_record_ids = HashSet::new();
    let mut seen_rollback_ids = HashSet::new();
    for (index, (rolled_back, restored, rollback, replayed_previous_value)) in
        expected.iter().enumerate()
    {
        let record = &governance.amendment_rollback_records[index];
        verify_governance_amendment_rollback_record_for_domain_with_previous(
            &domain,
            rolled_back,
            restored,
            rollback,
            record,
            governance.validator_registry_updates.is_empty(),
            *replayed_previous_value,
        )?;
        if !seen_record_ids.insert(record.rollback_record_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate governance amendment rollback record id",
            ));
        }
        if !seen_rollback_ids.insert(record.rollback_amendment_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate governance amendment rollback record rollback amendment id",
            ));
        }
    }
    Ok(())
}

pub(super) fn expected_governance_amendment_rollbacks_with_previous(
    validator_count: u32,
    amendments: &[GovernanceAmendment],
) -> Vec<(
    &GovernanceAmendment,
    &GovernanceAmendment,
    &GovernanceAmendment,
    u32,
)> {
    let mut expected = Vec::new();
    let mut replay = GovernanceState::new(validator_count);
    for (index, rollback) in amendments.iter().enumerate() {
        let previous = &amendments[..index];
        if let Some(rolled_back_index) = previous
            .iter()
            .rposition(|existing| same_amendment_family(&existing.kind, &rollback.kind))
        {
            if let Some(restored_index) =
                previous[..rolled_back_index].iter().rposition(|existing| {
                    existing.kind == rollback.kind && existing.value == rollback.value
                })
            {
                let replayed_previous_value =
                    governance_amendment_current_value(&replay, &rollback.kind);
                expected.push((
                    &amendments[rolled_back_index],
                    &amendments[restored_index],
                    rollback,
                    replayed_previous_value,
                ));
            }
        }
        replay.apply(rollback.clone());
    }
    expected
}

pub(super) fn verify_governance_amendment_rollback_record_for_domain_with_previous(
    domain: &CobaltDomain,
    rolled_back: &GovernanceAmendment,
    restored: &GovernanceAmendment,
    rollback: &GovernanceAmendment,
    record: &GovernanceAmendmentRollbackRecord,
    can_replay_validator_set_previous_value: bool,
    expected_previous_value: u32,
) -> io::Result<()> {
    if record.schema != GOVERNANCE_AMENDMENT_ROLLBACK_SCHEMA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment rollback record schema mismatch",
        ));
    }
    if record.rollback_record_id != governance_amendment_rollback_record_id(record) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment rollback record id mismatch",
        ));
    }
    if record.rolled_back_amendment_id != rolled_back.amendment_id
        || record.restored_amendment_id != restored.amendment_id
        || record.rollback_amendment_id != rollback.amendment_id
        || record.chain_id != rollback.chain_id
        || record.genesis_hash != rollback.genesis_hash
        || record.protocol_version != rollback.protocol_version
        || !same_amendment_family(&record.kind, &rolled_back.kind)
        || record.kind != restored.kind
        || record.kind != rollback.kind
        || record.restored_value != restored.value
        || record.restored_value != rollback.value
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment rollback record does not match amendments",
        ));
    }
    let can_replay_previous_value =
        record.kind != GOVERNANCE_KIND_VALIDATOR_SET || can_replay_validator_set_previous_value;
    if can_replay_previous_value && record.previous_value != expected_previous_value {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment rollback record previous value mismatch",
        ));
    }
    if record.chain_id != domain.chain_id
        || record.genesis_hash != domain.genesis_hash
        || record.protocol_version != domain.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment rollback record domain mismatch",
        ));
    }
    if record.batch_id.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment rollback record batch id is empty",
        ));
    }
    if rollback.paused {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "paused governance amendment has a rollback record",
        ));
    }
    if rollback.activation_height > 0 && record.rollback_height < rollback.activation_height {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment rollback record is before activation height",
        ));
    }
    if rollback.veto_until_height > 0 && record.rollback_height <= rollback.veto_until_height {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment rollback record is inside veto window",
        ));
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn execute_shielded_batch(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    shielded: &mut ShieldedState,
    batch: &ShieldedActionBatch,
    block_height: u64,
    asset_execution_compatibility: AssetExecutionCompatibility,
    orchard_pool_paused: bool,
    shielded_atomic_batch_activation_height: Option<u64>,
    governance: &GovernanceState,
    archive_replay: bool,
) -> Vec<Receipt> {
    execute_shielded_batch_for_class(
        genesis,
        ledger,
        shielded,
        batch,
        block_height,
        asset_execution_compatibility,
        orchard_pool_paused,
        shielded_atomic_batch_activation_height,
        governance,
        archive_replay,
        pq_payment_actions::PqWorkClass::Consensus,
    )
    .unwrap()
}

pub(super) fn execute_shielded_batch_for_class(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    shielded: &mut ShieldedState,
    batch: &ShieldedActionBatch,
    block_height: u64,
    asset_execution_compatibility: AssetExecutionCompatibility,
    orchard_pool_paused: bool,
    shielded_atomic_batch_activation_height: Option<u64>,
    governance: &GovernanceState,
    archive_replay: bool,
    class: pq_payment_actions::PqWorkClass,
) -> io::Result<Vec<Receipt>> {
    consensus_artifacts::check_shielded_budget_at(genesis, governance, block_height, batch, &[])?;
    #[cfg(all(test, feature = "keyed-ledger"))]
    if let Some(_guard) = crate::keyed_ledger::fixture_audit::begin() {
        use crate::keyed_ledger::fixture_audit as audit;
        let mut other = audit::reload(ledger);
        let mut other_shielded = shielded.clone();
        let run = |l: &mut LedgerState, s: &mut ShieldedState| {
            execute_shielded_batch_for_class(
                genesis,
                l,
                s,
                batch,
                block_height,
                asset_execution_compatibility,
                orchard_pool_paused,
                shielded_atomic_batch_activation_height,
                governance,
                archive_replay,
                class,
            )
        };
        let receipts = run(ledger, shielded)?;
        assert_eq!(receipts, run(&mut other, &mut other_shielded)?);
        audit::equal(ledger, &other);
        assert_eq!(*shielded, other_shielded);
        crate::keyed_ledger::fixture_audit::record_kinds(batch);
        return Ok(receipts);
    }

    if !batch.atomic {
        return execute_shielded_batch_actions(
            genesis,
            ledger,
            shielded,
            batch,
            block_height,
            asset_execution_compatibility,
            orchard_pool_paused,
            governance,
            archive_replay,
            0..batch.actions.len(),
            class,
        );
    }

    let atomic_active = shielded_atomic_batch_activation_height
        .is_some_and(|activation_height| block_height >= activation_height);
    if !atomic_active {
        return Ok(batch
            .actions
            .iter()
            .enumerate()
            .map(|(index, _)| {
                Receipt::rejected(
                    shielded_action_rejection_id(
                        &batch.batch_id,
                        index,
                        "shielded_atomic_batch_not_active",
                    ),
                    "shielded_atomic_batch_not_active",
                    "shielded atomic batch execution is not active at this block height",
                )
            })
            .collect());
    }

    let mut trial_ledger = ledger.clone();
    let mut trial_shielded = shielded.clone();
    let receipts = execute_shielded_batch_actions(
        genesis,
        &mut trial_ledger,
        &mut trial_shielded,
        batch,
        block_height,
        asset_execution_compatibility,
        orchard_pool_paused,
        governance,
        archive_replay,
        0..batch.actions.len(),
        class,
    )?;
    if receipts.iter().all(|receipt| receipt.accepted) {
        *ledger = trial_ledger;
        *shielded = trial_shielded;
        return Ok(receipts);
    }

    // Atomic rollback discards business effects, but never an authenticated
    // relayer burn. Reconstruct only fee debits from the pre-batch state.
    let v1 = fee_schedule_v1::active(genesis, governance, block_height);
    if v1 && class == pq_payment_actions::PqWorkClass::Consensus {
        fee_schedule_v1::retain_atomic_burns(ledger, batch, &receipts)?;
    }
    Ok(aborted_shielded_receipts(batch, receipts, v1))
}

fn aborted_shielded_receipts(
    batch: &ShieldedActionBatch,
    receipts: Vec<Receipt>,
    v1: bool,
) -> Vec<Receipt> {
    receipts
        .into_iter()
        .enumerate()
        .map(|(index, receipt)| {
            if !receipt.accepted {
                return receipt;
            }
            let mut aborted = Receipt::rejected(
                shielded_action_rejection_id(&batch.batch_id, index, "atomic_batch_aborted"),
                "atomic_batch_aborted",
                "action validated, but the atomic shielded batch contained a rejected action",
            );
            if v1 && fee_schedule_v1::asset_metrics(&batch.actions[index]).is_some() {
                aborted = aborted.with_fee_policy(
                    receipt.fee_charged,
                    receipt.fee_burned,
                    receipt.minimum_fee,
                    receipt.account_reserve,
                );
            }
            aborted
        })
        .collect()
}

pub(super) fn execute_ordered_shielded_block(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    shielded: &mut ShieldedState,
    batch: &ShieldedActionBatch,
    height: u64,
    compatibility: AssetExecutionCompatibility,
    governance: &GovernanceState,
    archive: bool,
    check_atomic: bool,
    effects: &[postfiat_types::FastPayVersionFenceV1],
) -> io::Result<Vec<Receipt>> {
    consensus_artifacts::check_shielded_budget_at(genesis, governance, height, batch, effects)?;
    let active = consensus_artifacts::active_pq(genesis, governance, height, batch);
    if active {
        consensus_artifacts::check_pq_candidate(
            genesis, governance, height, batch, shielded, effects,
        )?;
    }
    let check_atomic = check_atomic || active;
    with_fastpay_block_pruning(
        ledger,
        postfiat_types::fastpay_pruning_v1_activation_height(genesis, governance),
        governance.fastpay_redemption_v1_activation_height(),
        height,
        effects,
        |ledger| {
            execute_ordered_shielded_block_inner(
                genesis,
                ledger,
                shielded,
                batch,
                height,
                compatibility,
                governance,
                archive,
                check_atomic,
                effects,
            )
        },
    )
}

fn execute_ordered_shielded_block_inner(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    shielded: &mut ShieldedState,
    batch: &ShieldedActionBatch,
    height: u64,
    compatibility: AssetExecutionCompatibility,
    governance: &GovernanceState,
    archive: bool,
    check_atomic: bool,
    effects: &[postfiat_types::FastPayVersionFenceV1],
) -> io::Result<Vec<Receipt>> {
    let validate = |receipts: &[Receipt]| {
        pq_payment_fixture::ensure_valid(batch, receipts)?;
        if check_atomic
            && (!fee_schedule_v1::active(genesis, governance, height)
                || consensus_artifacts::active_pq(genesis, governance, height, batch))
        {
            ensure_atomic_shielded_batch_accepted(batch, receipts).map_err(|e| {
                if consensus_artifacts::active_pq(genesis, governance, height, batch) {
                    io::Error::new(e.kind(), format!("pq_state_rejected: {e}"))
                } else {
                    e
                }
            })?;
        }
        Ok::<(), io::Error>(())
    };
    let root_action = |action: &ShieldedAction| match action {
        ShieldedAction::AssetOrchardIngressV1(p) => {
            p.burn_transaction.unsigned.uses_root_authority()
        }
        ShieldedAction::AssetOrchardIngressV2(p) => {
            p.burn_transaction.unsigned.uses_root_authority()
        }
        _ => false,
    };
    let root_count = if genesis.root_account_hash.is_some() {
        let boundary = batch.actions.iter().take_while(|a| root_action(a)).count();
        if batch.actions[boundary..].iter().any(root_action) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "shielded inputs are not in account authority order",
            ));
        }
        boundary
    } else {
        0
    };
    let atomic_height = governance.shielded_atomic_batch_activation_height();
    if genesis.root_account_hash.is_none() || effects.is_empty() {
        let receipts = execute_shielded_batch_for_class(
            genesis,
            ledger,
            shielded,
            batch,
            height,
            compatibility,
            governance.orchard_pool_paused,
            atomic_height,
            governance,
            archive,
            pq_payment_actions::PqWorkClass::Consensus,
        )?;
        validate(&receipts)?;
        return Ok(receipts);
    }
    if batch.atomic && atomic_height.is_none_or(|h| height < h) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "shielded_atomic_batch_not_active",
        ));
    }
    let [_, roots, daily] = crate::account_direct::phases(ledger, effects)?;
    let mut staged_ledger = ledger.clone();
    let mut staged_pool = shielded.clone();
    let mut receipts = Vec::with_capacity(batch.actions.len() + effects.len());
    let mut payload = Vec::with_capacity(batch.actions.len());
    for (group, range) in [
        (roots, 0..root_count),
        (daily, root_count..batch.actions.len()),
    ] {
        receipts.extend(crate::account_direct::settle(
            &mut staged_ledger,
            &staged_pool,
            &group,
            crate::block_replay_wallet::FastPayFenceRules::at(genesis, governance, height),
        )?);
        if !range.is_empty() {
            let rows = execute_shielded_batch_actions(
                genesis,
                &mut staged_ledger,
                &mut staged_pool,
                batch,
                height,
                compatibility,
                governance.orchard_pool_paused,
                governance,
                archive,
                range,
                pq_payment_actions::PqWorkClass::Consensus,
            )?;
            payload.extend(rows.iter().cloned());
            receipts.extend(rows);
        }
    }
    validate(&payload)?;
    if batch.atomic && payload.iter().any(|r| !r.accepted) {
        if !fee_schedule_v1::active(genesis, governance, height)
            || consensus_artifacts::active_pq(genesis, governance, height, batch)
        {
            ensure_atomic_shielded_batch_accepted(batch, &payload)?;
        }
        // Anchored effects survive an aborted payload. Replay only those
        // effects against the original ledger, never the failed proofs.
        let [_, roots, daily] = crate::account_direct::phases(ledger, effects)?;
        staged_ledger = ledger.clone();
        staged_pool = shielded.clone();
        receipts.clear();
        let aborted = aborted_shielded_receipts(batch, payload, true);
        for (group, rows) in [
            (roots, &aborted[..root_count]),
            (daily, &aborted[root_count..]),
        ] {
            receipts.extend(crate::account_direct::settle(
                &mut staged_ledger,
                &staged_pool,
                &group,
                crate::block_replay_wallet::FastPayFenceRules::at(genesis, governance, height),
            )?);
            receipts.extend_from_slice(rows);
        }
        fee_schedule_v1::retain_atomic_burns(&mut staged_ledger, batch, &aborted)?;
    }
    *ledger = staged_ledger;
    *shielded = staged_pool;
    Ok(receipts)
}

pub(super) fn ensure_atomic_shielded_batch_accepted(
    batch: &ShieldedActionBatch,
    receipts: &[Receipt],
) -> io::Result<()> {
    if !batch.atomic {
        return Ok(());
    }
    if receipts.len() != batch.actions.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "atomic shielded batch receipt count does not match action count",
        ));
    }
    if let Some(receipt) = receipts.iter().find(|receipt| !receipt.accepted) {
        // Earlier successful actions acquire rollback receipts. Preserve that
        // status and report the action that caused the rollback as well.
        let mut reason = receipt.code.clone();
        if reason == "atomic_batch_aborted" {
            if let Some(cause) = receipts.iter().find(|r| !r.accepted && r.code != reason) {
                reason.push_str(" (");
                reason.push_str(&cause.code);
                reason.push(')');
            }
        }
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("atomic shielded batch rejected before proposal: {reason}"),
        ));
    }
    Ok(())
}

fn execute_shielded_batch_actions(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    shielded: &mut ShieldedState,
    batch: &ShieldedActionBatch,
    block_height: u64,
    asset_execution_compatibility: AssetExecutionCompatibility,
    orchard_pool_paused: bool,
    governance: &GovernanceState,
    archive_replay: bool,
    range: std::ops::Range<usize>,
    class: pq_payment_actions::PqWorkClass,
) -> io::Result<Vec<Receipt>> {
    let isolated_pq_batch = batch.atomic
        && batch
            .actions
            .iter()
            .all(|action| matches!(action, ShieldedAction::PqPaymentV1(_)));
    if orchard_pool_paused && !isolated_pq_batch {
        return Ok(batch
            .actions
            .iter()
            .enumerate()
            .skip(range.start)
            .take(range.len())
            .map(|(index, _)| {
                Receipt::rejected(
                    shielded_action_rejection_id(&batch.batch_id, index, "orchard_pool_paused"),
                    "orchard_pool_paused",
                    "shielded actions are disabled by the active governance pause",
                )
            })
            .collect());
    }
    let mut receipts = Vec::with_capacity(range.len());
    let genesis_hash_hex = genesis_hash(genesis);
    let debug_pool_enabled =
        debug_shielded_pool_enabled_for_chain(&genesis.chain_id, &genesis_hash_hex);
    let egress_policies = governance.asset_orchard_egress_policy_registry();
    let active = fee_schedule_v1::active(genesis, governance, block_height);
    let mut budget = fee_schedule_v1::Budget::default();
    for index in range {
        let action = &batch.actions[index];
        let run = |ledger: &mut LedgerState,
                   shielded: &mut ShieldedState,
                   proof_verified: &mut bool| {
            Ok(match action {
                ShieldedAction::PqPaymentV1(payment) if batch.atomic => {
                    match pq_payment_actions::apply_for_class(
                        genesis,
                        &genesis_hash_hex,
                        ledger,
                        shielded,
                        payment,
                        block_height,
                        asset_execution_compatibility,
                        governance,
                        &egress_policies,
                        class,
                    ) {
                        Ok(receipt) => receipt,
                        Err(pq_payment_actions::ApplyError::Local(e)) => {
                            return Err(invalid_data(e))
                        }
                        Err(pq_payment_actions::ApplyError::Rejected(code)) => Receipt::rejected(
                            shielded_action_rejection_id(&batch.batch_id, index, code),
                            code,
                            code,
                        ),
                    }
                }
                ShieldedAction::PqPaymentV1(_) => Receipt::rejected(
                    shielded_action_rejection_id(&batch.batch_id, index, "pq_settlement_inactive"),
                    "pq_settlement_inactive",
                    "PQ settlement awaits pool and account activation",
                ),
                ShieldedAction::PqFixtureHop { payment_hex } => {
                    match pq_payment_fixture::apply(&genesis_hash_hex, shielded, payment_hex) {
                        Ok(id) => Receipt::accepted(id, "PFSH02 fixture hop"),
                        Err(code) => Receipt::rejected(
                            shielded_action_rejection_id(&batch.batch_id, index, code),
                            code,
                            code,
                        ),
                    }
                }
                ShieldedAction::Mint(action) => {
                    if !archive_replay {
                        legacy_cleartext_shielded_action_disabled_receipt(
                            &batch.batch_id,
                            index,
                            "mint",
                        )
                    } else if !debug_pool_enabled {
                        debug_shielded_pool_disabled_receipt(
                            &batch.batch_id,
                            index,
                            "mint",
                            &genesis.chain_id,
                        )
                    } else {
                        match mint_debug_note_with_creator_for_chain(
                            shielded,
                            postfiat_privacy::ShieldedChainContext {
                                chain_id: &genesis.chain_id,
                                genesis_hash: &genesis_hash_hex,
                            },
                            action.owner.clone(),
                            action.asset_id.clone(),
                            action.amount,
                            action.memo.clone(),
                            ordered_shielded_mint_creator(&batch.batch_id, index),
                        ) {
                            Ok(note) => {
                                Receipt::accepted(note.note_id, "shielded mint action applied")
                            }
                            Err(error) => Receipt::rejected(
                                shielded_action_rejection_id(&batch.batch_id, index, error.code()),
                                error.code(),
                                error.to_string(),
                            ),
                        }
                    }
                }
                ShieldedAction::Spend(action) => {
                    if !archive_replay {
                        legacy_cleartext_shielded_action_disabled_receipt(
                            &batch.batch_id,
                            index,
                            "spend",
                        )
                    } else if !debug_pool_enabled {
                        debug_shielded_pool_disabled_receipt(
                            &batch.batch_id,
                            index,
                            "spend",
                            &genesis.chain_id,
                        )
                    } else {
                        match spend_debug_note_for_chain(
                            shielded,
                            &genesis.chain_id,
                            &genesis_hash_hex,
                            &action.note_id,
                            action.to.clone(),
                            action.amount,
                            action.memo.clone(),
                        ) {
                            Ok(result) => {
                                Receipt::accepted(result.spend_id, "shielded spend action applied")
                            }
                            Err(error) => Receipt::rejected(
                                shielded_action_rejection_id(&batch.batch_id, index, error.code()),
                                error.code(),
                                error.to_string(),
                            ),
                        }
                    }
                }
                ShieldedAction::Migrate(action) => {
                    if !debug_pool_enabled {
                        debug_shielded_pool_disabled_receipt(
                            &batch.batch_id,
                            index,
                            "migrate",
                            &genesis.chain_id,
                        )
                    } else {
                        match migrate_debug_note(
                            shielded,
                            &action.note_id,
                            action.target_pool.clone(),
                            action.memo.clone(),
                        ) {
                            Ok(event) => Receipt::accepted(
                                event.event_id,
                                "shielded turnstile migration recorded",
                            ),
                            Err(error) => Receipt::rejected(
                                shielded_action_rejection_id(&batch.batch_id, index, error.code()),
                                error.code(),
                                error.to_string(),
                            ),
                        }
                    }
                }
                ShieldedAction::OrchardV1(action) => execute_orchard_shielded_action(
                    genesis,
                    shielded,
                    &batch.batch_id,
                    index,
                    action,
                ),
                ShieldedAction::OrchardWithdrawV1(action) => {
                    execute_orchard_withdraw_shielded_action(
                        genesis,
                        ledger,
                        shielded,
                        &batch.batch_id,
                        index,
                        action,
                    )
                }
                ShieldedAction::OrchardDepositV1(action) => {
                    execute_orchard_deposit_shielded_action(
                        genesis,
                        ledger,
                        shielded,
                        &batch.batch_id,
                        index,
                        action,
                        block_height,
                        asset_execution_compatibility,
                    )
                }
                ShieldedAction::ShieldedSwapV1(action) => execute_shielded_swap_action(
                    proof_verified,
                    genesis,
                    ledger,
                    shielded,
                    &batch.batch_id,
                    block_height,
                    index,
                    action,
                    archive_replay,
                    asset_execution_compatibility,
                ),
                ShieldedAction::AssetOrchardIngressV1(action) => {
                    if archive_replay {
                        execute_asset_orchard_ingress_action(
                            genesis,
                            ledger,
                            shielded,
                            &batch.batch_id,
                            index,
                            action,
                            block_height,
                            asset_execution_compatibility,
                        )
                    } else {
                        Receipt::rejected(
                            shielded_action_rejection_id(
                                &batch.batch_id,
                                index,
                                "asset_orchard_ingress_v1_privacy_disabled",
                            ),
                            "asset_orchard_ingress_v1_privacy_disabled",
                            "AssetOrchard ingress v1 exposes the note opening and is historical-replay-only",
                        )
                    }
                }
                ShieldedAction::AssetOrchardIngressV2(action) => {
                    execute_asset_orchard_ingress_v2_action(
                        genesis,
                        ledger,
                        shielded,
                        &batch.batch_id,
                        index,
                        action,
                        block_height,
                        asset_execution_compatibility,
                    )
                }
                ShieldedAction::AssetOrchardEgressV1(action) => {
                    execute_asset_orchard_egress_action(
                        genesis,
                        ledger,
                        shielded,
                        &batch.batch_id,
                        block_height,
                        index,
                        action,
                        &egress_policies,
                        asset_execution_compatibility,
                    )
                }
                ShieldedAction::AssetOrchardPrivateEgressV1(action) => {
                    execute_asset_orchard_private_egress_action(
                        proof_verified,
                        genesis,
                        ledger,
                        shielded,
                        &batch.batch_id,
                        block_height,
                        index,
                        action,
                        &egress_policies,
                        archive_replay,
                        asset_execution_compatibility,
                    )
                }
                ShieldedAction::AssetOrchardPrivatePrimaryIssueV1(action) => {
                    execute_asset_orchard_private_primary_issue_action(
                        proof_verified,
                        genesis,
                        ledger,
                        shielded,
                        &batch.batch_id,
                        block_height,
                        index,
                        action,
                        archive_replay,
                        asset_execution_compatibility,
                    )
                }
                ShieldedAction::AssetOrchardPrivatePrimaryRedeemV1(action) => {
                    execute_asset_orchard_private_primary_redeem_action(
                        proof_verified,
                        genesis,
                        ledger,
                        shielded,
                        &batch.batch_id,
                        block_height,
                        index,
                        action,
                        archive_replay,
                        asset_execution_compatibility,
                    )
                }
            })
        };
        let receipt = if active {
            fee_schedule_v1::execute(
                genesis,
                block_height,
                asset_execution_compatibility,
                ledger,
                shielded,
                action,
                &mut budget,
                class == pq_payment_actions::PqWorkClass::Admission,
                &batch.batch_id,
                index,
                run,
            )?
        } else {
            run(ledger, shielded, &mut false)?
        };
        receipts.push(receipt);
    }
    Ok(receipts)
}

pub(super) fn debug_shielded_pool_disabled_receipt(
    batch_id: &str,
    index: usize,
    action_kind: &str,
    chain_id: &str,
) -> Receipt {
    Receipt::rejected(
        shielded_action_rejection_id(batch_id, index, "debug_shielded_pool_disabled"),
        "debug_shielded_pool_disabled",
        format!("debug shielded {action_kind} action is disabled for chain `{chain_id}`"),
    )
}

fn legacy_cleartext_shielded_action_disabled_receipt(
    batch_id: &str,
    index: usize,
    action_kind: &str,
) -> Receipt {
    Receipt::rejected(
        shielded_action_rejection_id(batch_id, index, "legacy_cleartext_shielded_action_disabled"),
        "legacy_cleartext_shielded_action_disabled",
        format!(
            "legacy cleartext shielded {action_kind} is historical-replay-only; use Asset-Orchard"
        ),
    )
}

pub(super) fn execute_orchard_shielded_action(
    genesis: &Genesis,
    shielded: &mut ShieldedState,
    batch_id: &str,
    index: usize,
    payload: &OrchardActionPayload,
) -> Receipt {
    if payload.action_json.trim().is_empty() {
        return Receipt::rejected(
            shielded_action_rejection_id(batch_id, index, "empty_orchard_action"),
            "empty_orchard_action",
            "Orchard action JSON is empty",
        );
    }
    if payload.action_json.len() as u64 > MAX_LOCAL_JSON_FILE_BYTES {
        return Receipt::rejected(
            shielded_action_rejection_id(batch_id, index, "orchard_action_too_large"),
            "orchard_action_too_large",
            format!("Orchard action JSON exceeds {MAX_LOCAL_JSON_FILE_BYTES} bytes"),
        );
    }

    let action = match serde_json::from_str::<OrchardShieldedAction>(&payload.action_json) {
        Ok(action) => action,
        Err(error) => {
            return Receipt::rejected(
                shielded_action_rejection_id(batch_id, index, "invalid_orchard_action_json"),
                "invalid_orchard_action_json",
                format!("Orchard action JSON parse failed: {error}"),
            );
        }
    };
    let domain = match orchard_authorizing_domain(genesis, &action.pool_id) {
        Ok(domain) => domain,
        Err(error) => {
            return Receipt::rejected(
                shielded_action_rejection_id(batch_id, index, "invalid_orchard_domain"),
                "invalid_orchard_domain",
                error.to_string(),
            );
        }
    };
    let verified = match verify_serialized_orchard_action_with_built_key(&action, &domain) {
        Ok(verified) => verified,
        Err(error) => {
            return Receipt::rejected(
                shielded_action_rejection_id(batch_id, index, error.code()),
                error.code(),
                error.to_string(),
            );
        }
    };
    match apply_verified_orchard_action_to_shielded_state(genesis, shielded, &action, &verified) {
        Ok(receipt) => receipt,
        Err(error) => Receipt::rejected(
            shielded_action_rejection_id(batch_id, index, "orchard_apply_error"),
            "orchard_apply_error",
            error.to_string(),
        ),
    }
}

pub(super) fn execute_orchard_withdraw_shielded_action(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    shielded: &mut ShieldedState,
    batch_id: &str,
    index: usize,
    payload: &OrchardWithdrawActionPayload,
) -> Receipt {
    if let Err(error) = validate_orchard_withdraw_payload(payload) {
        return Receipt::rejected(
            shielded_action_rejection_id(batch_id, index, "orchard_withdraw_bad_payload"),
            "orchard_withdraw_bad_payload",
            error.to_string(),
        );
    }
    if payload.action_json.trim().is_empty() {
        return Receipt::rejected(
            shielded_action_rejection_id(batch_id, index, "empty_orchard_action"),
            "empty_orchard_action",
            "Orchard withdraw action JSON is empty",
        );
    }
    if payload.action_json.len() as u64 > MAX_LOCAL_JSON_FILE_BYTES {
        return Receipt::rejected(
            shielded_action_rejection_id(batch_id, index, "orchard_action_too_large"),
            "orchard_action_too_large",
            format!("Orchard withdraw action JSON exceeds {MAX_LOCAL_JSON_FILE_BYTES} bytes"),
        );
    }

    let action = match serde_json::from_str::<OrchardShieldedAction>(&payload.action_json) {
        Ok(action) => action,
        Err(error) => {
            return Receipt::rejected(
                shielded_action_rejection_id(batch_id, index, "invalid_orchard_action_json"),
                "invalid_orchard_action_json",
                format!("Orchard withdraw action JSON parse failed: {error}"),
            );
        }
    };
    let domain = match orchard_authorizing_domain(genesis, &action.pool_id) {
        Ok(domain) => domain,
        Err(error) => {
            return Receipt::rejected(
                shielded_action_rejection_id(batch_id, index, "invalid_orchard_domain"),
                "invalid_orchard_domain",
                error.to_string(),
            );
        }
    };
    let verified = match verify_serialized_orchard_action_with_built_key(&action, &domain) {
        Ok(verified) => verified,
        Err(error) => {
            return Receipt::rejected(
                shielded_action_rejection_id(batch_id, index, error.code()),
                error.code(),
                error.to_string(),
            );
        }
    };
    match apply_verified_orchard_withdraw_action_to_state(
        genesis, ledger, shielded, &action, &verified, payload,
    ) {
        Ok(receipt) => receipt,
        Err(error) => Receipt::rejected(
            shielded_action_rejection_id(batch_id, index, "orchard_apply_error"),
            "orchard_apply_error",
            error.to_string(),
        ),
    }
}

pub(super) fn execute_orchard_deposit_shielded_action(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    shielded: &mut ShieldedState,
    batch_id: &str,
    index: usize,
    payload: &OrchardDepositActionPayload,
    block_height: u64,
    asset_execution_compatibility: AssetExecutionCompatibility,
) -> Receipt {
    if let Err(error) = check_native_orchard_deposit_launch(genesis) {
        let code = "orchard_private_pool_disabled_at_launch";
        return Receipt::rejected(
            shielded_action_rejection_id(batch_id, index, code),
            code,
            error.to_string(),
        );
    }
    if let Err(error) = validate_orchard_deposit_payload(payload) {
        return Receipt::rejected(
            shielded_action_rejection_id(batch_id, index, "orchard_deposit_bad_payload"),
            "orchard_deposit_bad_payload",
            error.to_string(),
        );
    }
    if payload.action_json.trim().is_empty() {
        return Receipt::rejected(
            shielded_action_rejection_id(batch_id, index, "empty_orchard_action"),
            "empty_orchard_action",
            "Orchard deposit action JSON is empty",
        );
    }
    if payload.action_json.len() as u64 > MAX_LOCAL_JSON_FILE_BYTES {
        return Receipt::rejected(
            shielded_action_rejection_id(batch_id, index, "orchard_action_too_large"),
            "orchard_action_too_large",
            format!("Orchard deposit action JSON exceeds {MAX_LOCAL_JSON_FILE_BYTES} bytes"),
        );
    }

    let action = match serde_json::from_str::<OrchardShieldedAction>(&payload.action_json) {
        Ok(action) => action,
        Err(error) => {
            return Receipt::rejected(
                shielded_action_rejection_id(batch_id, index, "invalid_orchard_action_json"),
                "invalid_orchard_action_json",
                format!("Orchard deposit action JSON parse failed: {error}"),
            );
        }
    };
    let domain = match orchard_authorizing_domain(genesis, &action.pool_id) {
        Ok(domain) => domain,
        Err(error) => {
            return Receipt::rejected(
                shielded_action_rejection_id(batch_id, index, "invalid_orchard_domain"),
                "invalid_orchard_domain",
                error.to_string(),
            );
        }
    };
    let verified = match verify_serialized_orchard_action_with_built_key(&action, &domain) {
        Ok(verified) => verified,
        Err(error) => {
            return Receipt::rejected(
                shielded_action_rejection_id(batch_id, index, error.code()),
                error.code(),
                error.to_string(),
            );
        }
    };
    match apply_verified_orchard_deposit_action_to_state(
        genesis,
        ledger,
        shielded,
        &action,
        &verified,
        payload,
        OrchardDepositBindingRule::at(genesis, asset_execution_compatibility, block_height),
    ) {
        Ok(receipt) => receipt,
        Err(error) => Receipt::rejected(
            shielded_action_rejection_id(batch_id, index, "orchard_apply_error"),
            "orchard_apply_error",
            error.to_string(),
        ),
    }
}

pub(super) fn execute_asset_orchard_ingress_action(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    shielded: &mut ShieldedState,
    batch_id: &str,
    index: usize,
    payload: &AssetOrchardIngressActionPayload,
    block_height: u64,
    asset_execution_compatibility: AssetExecutionCompatibility,
) -> Receipt {
    if let Err(error) = validate_asset_orchard_ingress_payload_for_genesis(genesis, payload) {
        return Receipt::rejected(
            shielded_action_rejection_id(batch_id, index, "asset_orchard_ingress_bad_payload"),
            "asset_orchard_ingress_bad_payload",
            error.to_string(),
        );
    }
    match apply_asset_orchard_ingress_action_to_state(
        genesis,
        ledger,
        shielded,
        &asset_orchard_ingress_v1_state_payload(
            asset_orchard_ingress_delivery_hash(
                genesis,
                asset_execution_compatibility,
                block_height,
            ),
            payload,
        ),
        block_height,
        asset_execution_compatibility,
    ) {
        Ok(receipt) => receipt,
        Err(error) => Receipt::rejected(
            shielded_action_rejection_id(batch_id, index, "asset_orchard_ingress_apply_error"),
            "asset_orchard_ingress_apply_error",
            error.to_string(),
        ),
    }
}

pub(super) fn execute_asset_orchard_ingress_v2_action(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    shielded: &mut ShieldedState,
    batch_id: &str,
    index: usize,
    payload: &AssetOrchardIngressV2ActionPayload,
    block_height: u64,
    asset_execution_compatibility: AssetExecutionCompatibility,
) -> Receipt {
    if let Err(error) = validate_asset_orchard_ingress_v2_payload(payload) {
        return Receipt::rejected(
            shielded_action_rejection_id(batch_id, index, "asset_orchard_ingress_v2_bad_payload"),
            "asset_orchard_ingress_v2_bad_payload",
            error.to_string(),
        );
    }
    if asset_execution_compatibility
        .orchard_ingress_binding_v1_activation_height
        .is_none()
    {
        if payload.commitment_opening.is_some() {
            return Receipt::rejected(
                shielded_action_rejection_id(
                    batch_id,
                    index,
                    ASSET_ORCHARD_INGRESS_V2_COMMITMENT_OPENING_NOT_ACTIVE,
                ),
                ASSET_ORCHARD_INGRESS_V2_COMMITMENT_OPENING_NOT_ACTIVE,
                "AssetOrchard ingress v2 commitment_opening is refused while orchard_ingress_binding_v1_activation_height is unset"
                    .to_string(),
            );
        }
    } else if asset_execution_compatibility.orchard_ingress_binding_v1_active(block_height)
        || payload.commitment_opening.is_some()
    {
        // Once the activation height is scheduled (all validators upgraded),
        // clients attach commitment_opening during the pre-activation window;
        // verify any attached opening immediately while still accepting
        // in-flight legacy deposits without an opening until activation height.
        if let Err((code, message)) =
            validate_asset_orchard_ingress_v2_commitment_binding(genesis, payload)
        {
            return Receipt::rejected(
                shielded_action_rejection_id(batch_id, index, code),
                code,
                message,
            );
        }
    }
    match apply_asset_orchard_ingress_action_to_state(
        genesis,
        ledger,
        shielded,
        &asset_orchard_ingress_v2_state_payload(
            asset_orchard_ingress_delivery_hash(
                genesis,
                asset_execution_compatibility,
                block_height,
            ),
            payload,
        ),
        block_height,
        asset_execution_compatibility,
    ) {
        Ok(receipt) => receipt,
        Err(error) => Receipt::rejected(
            shielded_action_rejection_id(batch_id, index, "asset_orchard_ingress_v2_apply_error"),
            "asset_orchard_ingress_v2_apply_error",
            error.to_string(),
        ),
    }
}

pub(super) fn execute_asset_orchard_egress_action(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    shielded: &mut ShieldedState,
    batch_id: &str,
    block_height: u64,
    index: usize,
    payload: &AssetOrchardEgressActionPayload,
    egress_policies: &postfiat_types::AssetOrchardEgressPolicyRegistry,
    compatibility: AssetExecutionCompatibility,
) -> Receipt {
    if compatibility.orchard_ingress_binding_v1_active(block_height) {
        if let Some((code, message)) = asset_orchard_egress_policy_refusal_for_fields(
            egress_policies,
            &payload.asset_id,
            None,
            block_height,
        ) {
            return Receipt::rejected(
                shielded_action_rejection_id(batch_id, index, code),
                code,
                message,
            );
        }
    }
    if let Err(error) = validate_asset_orchard_egress_payload_for_genesis(genesis, payload) {
        return Receipt::rejected(
            shielded_action_rejection_id(batch_id, index, "asset_orchard_egress_bad_payload"),
            "asset_orchard_egress_bad_payload",
            error.to_string(),
        );
    }
    match apply_asset_orchard_egress_action_to_state(
        genesis,
        ledger,
        shielded,
        payload,
        block_height,
        compatibility,
    ) {
        Ok(receipt) => receipt,
        Err(error) => Receipt::rejected(
            shielded_action_rejection_id(batch_id, index, "asset_orchard_egress_apply_error"),
            "asset_orchard_egress_apply_error",
            error.to_string(),
        ),
    }
}

fn asset_orchard_egress_policy_refusal_for_fields(
    egress_policies: &postfiat_types::AssetOrchardEgressPolicyRegistry,
    asset_id: &str,
    policy_binding: Option<(&str, &str)>,
    block_height: u64,
) -> Option<(&'static str, String)> {
    match egress_policies.record_at(asset_id, block_height) {
        Some(record) => match policy_binding {
            Some((policy_id, disclosure_hash))
                if policy_id == record.policy_id
                    && disclosure_hash == record.disclosure_schema_hash =>
            {
                None
            }
            Some(_) => Some((
                "asset_orchard_egress_policy_mismatch",
                format!(
                    "private egress must bind governed policy `{}` and disclosure hash `{}` for asset {}",
                    record.policy_id, record.disclosure_schema_hash, record.asset_id
                ),
            )),
            None => Some((
                "asset_orchard_egress_policy_mismatch",
                format!(
                    "disclosed egress cannot bind governed policy `{}` and disclosure hash `{}` for asset {}",
                    record.policy_id, record.disclosure_schema_hash, record.asset_id
                ),
            )),
        },
        None if egress_policies.activated_at(block_height) => Some((
            "asset_orchard_egress_policy_not_governed",
            format!(
                "asset {asset_id} has no governed egress policy in force at height {block_height}"
            ),
        )),
        None => None,
    }
}

/// The governed egress policy check: once a record for the egress's asset is
/// effective, its `policy_id` must equal the record's and its
/// `disclosure_hash` must equal the record's governed disclosure schema
/// hash; once the global activation is reached, an asset without an
/// effective record is refused. With no record and no activation nothing is
/// checked, so execution before governance writes either is unchanged.
pub(super) fn asset_orchard_egress_policy_refusal(
    egress_policies: &postfiat_types::AssetOrchardEgressPolicyRegistry,
    payload: &AssetOrchardPrivateEgressActionPayload,
    block_height: u64,
) -> Option<(&'static str, String)> {
    asset_orchard_egress_policy_refusal_for_fields(
        egress_policies,
        &payload.asset_id,
        Some((&payload.policy_id, &payload.disclosure_hash)),
        block_height,
    )
}

pub(super) fn execute_asset_orchard_private_egress_action(
    proof_verified: &mut bool,
    genesis: &Genesis,
    ledger: &mut LedgerState,
    shielded: &mut ShieldedState,
    batch_id: &str,
    block_height: u64,
    index: usize,
    payload: &AssetOrchardPrivateEgressActionPayload,
    egress_policies: &postfiat_types::AssetOrchardEgressPolicyRegistry,
    archive_replay: bool,
    compatibility: AssetExecutionCompatibility,
) -> Receipt {
    // Checked first: it reads only the public asset, policy and disclosure
    // fields, and it is inert until governance writes a record or activation.
    if let Some((code, message)) =
        asset_orchard_egress_policy_refusal(egress_policies, payload, block_height)
    {
        return Receipt::rejected(
            shielded_action_rejection_id(batch_id, index, code),
            code,
            message,
        );
    }
    let sound_circuits_active = compatibility.asset_orchard_sound_circuits_v1_active(block_height);
    if let Err(error) = validate_asset_orchard_private_egress_payload_for_cutover(
        genesis,
        payload,
        sound_circuits_active,
    ) {
        return Receipt::rejected(
            shielded_action_rejection_id(
                batch_id,
                index,
                "asset_orchard_private_egress_bad_payload",
            ),
            "asset_orchard_private_egress_bad_payload",
            error.to_string(),
        );
    }
    let archived_pre_repin = archived_pre_repin_private_egress_execution_allowed(
        archive_replay,
        genesis,
        block_height,
        batch_id,
    );
    match apply_asset_orchard_private_egress_action_to_state(
        proof_verified,
        genesis,
        ledger,
        shielded,
        payload,
        archived_pre_repin,
        archive_replay,
        block_height,
        compatibility,
    ) {
        Ok(receipt) => receipt,
        Err(error) => Receipt::rejected(
            shielded_action_rejection_id(
                batch_id,
                index,
                "asset_orchard_private_egress_apply_error",
            ),
            "asset_orchard_private_egress_apply_error",
            error.to_string(),
        ),
    }
}

pub(super) fn execute_asset_orchard_private_primary_issue_action(
    proof_verified: &mut bool,
    genesis: &Genesis,
    ledger: &mut LedgerState,
    shielded: &mut ShieldedState,
    batch_id: &str,
    block_height: u64,
    index: usize,
    payload: &AssetOrchardPrivatePrimaryIssueActionPayload,
    archive_replay: bool,
    compatibility: AssetExecutionCompatibility,
) -> Receipt {
    if let Some(route) = ledger.pftl_uniswap_route(&payload.route_id) {
        if let Err((code, message)) = ensure_shielded_entry_allowed_with_compatibility(
            ledger,
            &payload.subscriber,
            &route.native_nav_asset_id,
            block_height,
            compatibility,
        ) {
            return Receipt::rejected(
                shielded_action_rejection_id(batch_id, index, code),
                code,
                message,
            );
        }
    }
    // Private-primary issuance replays through the live transition. The
    // certificate-bound wan-devnet-2 archive list changes only the historical
    // supply calculation; proof, policy, nullifier, state, and receipt checks
    // remain active.
    let allow_legacy_non_nav_spread_supply_omission = archive_replay
        && archived_wan_devnet2_private_primary_execution_allowed(
            genesis,
            block_height,
            batch_id,
            false,
        );
    let sound_circuits_active = compatibility.asset_orchard_sound_circuits_v1_active(block_height);
    if let Err(error) = validate_asset_orchard_private_primary_issue_payload_for_cutover(
        payload,
        sound_circuits_active,
    ) {
        return Receipt::rejected(
            shielded_action_rejection_id(
                batch_id,
                index,
                "asset_orchard_private_primary_issue_bad_payload",
            ),
            "asset_orchard_private_primary_issue_bad_payload",
            error.to_string(),
        );
    }
    match apply_asset_orchard_private_primary_issue_action_to_state(
        proof_verified,
        genesis,
        ledger,
        shielded,
        payload,
        block_height,
        allow_legacy_non_nav_spread_supply_omission,
        compatibility,
    ) {
        Ok(receipt) => receipt,
        Err(error) => Receipt::rejected(
            shielded_action_rejection_id(
                batch_id,
                index,
                "asset_orchard_private_primary_issue_apply_error",
            ),
            "asset_orchard_private_primary_issue_apply_error",
            error.to_string(),
        ),
    }
}

pub(super) fn execute_asset_orchard_private_primary_redeem_action(
    proof_verified: &mut bool,
    genesis: &Genesis,
    ledger: &mut LedgerState,
    shielded: &mut ShieldedState,
    batch_id: &str,
    block_height: u64,
    index: usize,
    payload: &AssetOrchardPrivatePrimaryRedeemActionPayload,
    archive_replay: bool,
    compatibility: AssetExecutionCompatibility,
) -> Receipt {
    // Redemption uses the same bounded archive supply calculation as issue;
    // current/live execution always keeps the strict spread-inclusive rule.
    let allow_legacy_non_nav_spread_supply_omission = archive_replay
        && archived_wan_devnet2_private_primary_execution_allowed(
            genesis,
            block_height,
            batch_id,
            true,
        );
    let sound_circuits_active = compatibility.asset_orchard_sound_circuits_v1_active(block_height);
    if let Err(error) = validate_asset_orchard_private_primary_redeem_payload_for_cutover(
        payload,
        sound_circuits_active,
    ) {
        return Receipt::rejected(
            shielded_action_rejection_id(
                batch_id,
                index,
                "asset_orchard_private_primary_redeem_bad_payload",
            ),
            "asset_orchard_private_primary_redeem_bad_payload",
            error.to_string(),
        );
    }
    match apply_asset_orchard_private_primary_redeem_action_to_state(
        proof_verified,
        genesis,
        ledger,
        shielded,
        payload,
        block_height,
        allow_legacy_non_nav_spread_supply_omission,
        compatibility,
    ) {
        Ok(receipt) => receipt,
        Err(error) => Receipt::rejected(
            shielded_action_rejection_id(
                batch_id,
                index,
                "asset_orchard_private_primary_redeem_apply_error",
            ),
            "asset_orchard_private_primary_redeem_apply_error",
            error.to_string(),
        ),
    }
}

pub(super) fn archived_pre_repin_private_egress_execution_allowed(
    archive_replay: bool,
    genesis: &Genesis,
    block_height: u64,
    batch_id: &str,
) -> bool {
    archive_replay
        && archived_wan_devnet2_pre_repin_private_egress_allowed(genesis, block_height, batch_id)
}

pub(super) fn archived_pre_pricing_swap_execution_allowed(
    archive_replay: bool,
    genesis: &Genesis,
    block_height: u64,
    batch_id: &str,
) -> bool {
    archive_replay && archived_wan_devnet2_pre_pricing_swap_allowed(genesis, block_height, batch_id)
}

#[derive(Debug, Deserialize)]
pub(super) struct ArchivedAssetOrchardSwapReplayAction {
    pub(super) pool_id: String,
    pub(super) anchor: AssetOrchardFieldElement,
    pub(super) nullifiers: Vec<AssetOrchardFieldElement>,
    pub(super) output_commitments: Vec<AssetOrchardFieldElement>,
    pub(super) encrypted_outputs: Vec<AssetOrchardBoundedBytes>,
    pub(super) fee: u64,
}

pub(super) fn apply_archived_wan_devnet2_pre_pricing_swap(
    shielded: &mut ShieldedState,
    batch_id: &str,
    index: usize,
    action: ArchivedAssetOrchardSwapReplayAction,
) -> io::Result<Receipt> {
    if action.pool_id != ASSET_ORCHARD_POOL_ID_V1
        || action.fee != 0
        || action.nullifiers.len() != ASSET_ORCHARD_LEG_COUNT
        || action.output_commitments.len() != ASSET_ORCHARD_LEG_COUNT
        || action.encrypted_outputs.len() != ASSET_ORCHARD_LEG_COUNT
        || has_duplicate_strings(action.nullifiers.iter().map(|value| value.as_hex()))
        || has_duplicate_strings(action.output_commitments.iter().map(|value| value.as_hex()))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "allowlisted archived pre-pricing swap has invalid public shape",
        ));
    }

    let action_anchor = action.anchor.as_hex().to_string();
    if let Some(pool) = shielded.orchard.as_ref() {
        if pool.pool_id != action.pool_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "allowlisted archived pre-pricing swap pool id mismatch",
            ));
        }
        if action
            .nullifiers
            .iter()
            .any(|value| pool.is_nullified(value.as_hex()))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "allowlisted archived pre-pricing swap repeats a nullifier",
            ));
        }
        if action.output_commitments.iter().any(|value| {
            pool.output_commitments
                .iter()
                .any(|existing| existing == value.as_hex())
        }) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "allowlisted archived pre-pricing swap repeats an output commitment",
            ));
        }
        if !orchard_anchor_is_retained_for_apply(pool, &action_anchor)? {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "allowlisted archived pre-pricing swap anchor is not retained",
            ));
        }
    } else if action_anchor != orchard_empty_root_hex() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "allowlisted archived pre-pricing swap does not use the empty initial root",
        ));
    }

    let shielded_before_apply = shielded.clone();
    let apply_result = (|| -> io::Result<()> {
        let pool = shielded
            .orchard
            .get_or_insert_with(|| OrchardPoolState::empty(action.pool_id));
        ensure_orchard_root_history_for_apply(pool)?;
        pool.nullifiers.extend(
            action
                .nullifiers
                .iter()
                .map(|value| value.as_hex().to_string()),
        );
        pool.output_commitments.extend(
            action
                .output_commitments
                .iter()
                .map(|value| value.as_hex().to_string()),
        );
        for (output_commitment, encrypted_output) in action
            .output_commitments
            .iter()
            .zip(action.encrypted_outputs.iter())
        {
            pool.asset_orchard_outputs
                .push(AssetOrchardEncryptedOutputRecord {
                    output_commitment: output_commitment.as_hex().to_string(),
                    encrypted_output: encrypted_output.as_hex().to_string(),
                });
        }
        if !pool
            .accepted_anchors
            .iter()
            .any(|root| root == &action_anchor)
        {
            pool.accepted_anchors.push(action_anchor);
        }
        append_orchard_current_root(pool)
    })();
    if let Err(error) = apply_result {
        *shielded = shielded_before_apply;
        return Err(error);
    }
    if let Err(error) = verify_shielded_state(shielded) {
        *shielded = shielded_before_apply;
        return Err(error);
    }
    Ok(Receipt::accepted(
        shielded_action_rejection_id(batch_id, index, "archived_pre_pricing_swap_accepted"),
        "asset-orchard swap verified and public pool state updated",
    ))
}

pub(super) fn execute_shielded_swap_action(
    proof_verified: &mut bool,
    genesis: &Genesis,
    ledger: &mut LedgerState,
    shielded: &mut ShieldedState,
    batch_id: &str,
    block_height: u64,
    index: usize,
    payload: &ShieldedSwapActionPayload,
    archive_replay: bool,
    asset_execution_compatibility: AssetExecutionCompatibility,
) -> Receipt {
    if payload.swap_json.trim().is_empty() {
        return Receipt::rejected(
            shielded_action_rejection_id(batch_id, index, "empty_shielded_swap"),
            "empty_shielded_swap",
            "shielded swap JSON is empty",
        );
    }
    if payload.swap_json.len() as u64 > MAX_LOCAL_JSON_FILE_BYTES {
        return Receipt::rejected(
            shielded_action_rejection_id(batch_id, index, "shielded_swap_too_large"),
            "shielded_swap_too_large",
            format!("shielded swap JSON exceeds {MAX_LOCAL_JSON_FILE_BYTES} bytes"),
        );
    }
    if let Ok(action) = serde_json::from_str::<AssetOrchardSwapAction>(&payload.swap_json) {
        let domain = match orchard_authorizing_domain(genesis, &action.pool_id) {
            Ok(domain) => domain,
            Err(error) => {
                return Receipt::rejected(
                    shielded_action_rejection_id(batch_id, index, "invalid_shielded_swap_domain"),
                    "invalid_shielded_swap_domain",
                    error.to_string(),
                );
            }
        };
        let sound_circuits_active =
            asset_execution_compatibility.asset_orchard_sound_circuits_v1_active(block_height);
        let verified_result = verify_serialized_asset_orchard_swap_action_for_execution(
            &action,
            &domain,
            sound_circuits_active,
            archive_replay,
        );
        let verified = match verified_result {
            Ok(verified) => verified,
            Err(error) => {
                return Receipt::rejected(
                    shielded_action_rejection_id(batch_id, index, error.code()),
                    error.code(),
                    error.to_string(),
                );
            }
        };
        *proof_verified = true;
        let enforcement =
            asset_orchard_pricing_enforcement_at(&asset_execution_compatibility, block_height);
        let fx_fix_plan = match asset_orchard_swap_pricing_plan_with_enforcement(
            ledger,
            &verified,
            block_height,
            enforcement,
        ) {
            Ok(plan) => plan,
            Err(error) => {
                return Receipt::rejected(
                    shielded_action_rejection_id(batch_id, index, error.code()),
                    error.code(),
                    error.to_string(),
                );
            }
        };
        return match apply_verified_asset_orchard_swap_action_to_state(
            genesis, shielded, &action, &verified,
        ) {
            Ok(receipt) => {
                if receipt.accepted {
                    if let Some(plan) = fx_fix_plan {
                        consume_fx_fix_swap_plan(ledger, plan, block_height);
                    }
                }
                receipt
            }
            Err(error) => Receipt::rejected(
                shielded_action_rejection_id(batch_id, index, "asset_orchard_swap_apply_error"),
                "asset_orchard_swap_apply_error",
                error.to_string(),
            ),
        };
    }

    if archived_pre_pricing_swap_execution_allowed(archive_replay, genesis, block_height, batch_id)
    {
        return match serde_json::from_str::<ArchivedAssetOrchardSwapReplayAction>(
            &payload.swap_json,
        ) {
            Ok(action) => {
                match apply_archived_wan_devnet2_pre_pricing_swap(shielded, batch_id, index, action)
                {
                    Ok(receipt) => receipt,
                    Err(error) => Receipt::rejected(
                        shielded_action_rejection_id(
                            batch_id,
                            index,
                            "archived_pre_pricing_swap_apply_error",
                        ),
                        "archived_pre_pricing_swap_apply_error",
                        error.to_string(),
                    ),
                }
            }
            Err(error) => Receipt::rejected(
                shielded_action_rejection_id(
                    batch_id,
                    index,
                    "invalid_archived_pre_pricing_swap_json",
                ),
                "invalid_archived_pre_pricing_swap_json",
                format!("archived pre-pricing swap JSON parse failed: {error}"),
            ),
        };
    }

    let action = match serde_json::from_str::<ShieldedSwapAction>(&payload.swap_json) {
        Ok(action) => action,
        Err(error) => {
            return Receipt::rejected(
                shielded_action_rejection_id(batch_id, index, "invalid_shielded_swap_json"),
                "invalid_shielded_swap_json",
                format!("shielded swap JSON parse failed: {error}"),
            );
        }
    };
    let domain = match orchard_authorizing_domain(genesis, &action.pool_id) {
        Ok(domain) => domain,
        Err(error) => {
            return Receipt::rejected(
                shielded_action_rejection_id(batch_id, index, "invalid_shielded_swap_domain"),
                "invalid_shielded_swap_domain",
                error.to_string(),
            );
        }
    };
    let verified = match verify_serialized_shielded_swap_action(&action, &domain) {
        Ok(verified) => verified,
        Err(error) => {
            return Receipt::rejected(
                shielded_action_rejection_id(batch_id, index, error.code()),
                error.code(),
                error.to_string(),
            );
        }
    };
    match apply_verified_shielded_swap_action_to_state(genesis, shielded, &action, &verified) {
        Ok(receipt) => receipt,
        Err(error) => Receipt::rejected(
            shielded_action_rejection_id(batch_id, index, "shielded_swap_apply_error"),
            "shielded_swap_apply_error",
            error.to_string(),
        ),
    }
}

pub(super) const ASSET_ORCHARD_NAV_USD_E8_ACTIVATION_HEIGHT: u64 = 608;

/// Quote atoms per base atom, assuming one USD per settlement unit.
/// Keep historical pricing and the existing equal-precision claim encoding.
pub(super) fn asset_orchard_nav_ratio(
    nav_per_unit: u64,
    valuation_unit: &str,
    base_precision: u8,
    quote_precision: u8,
    block_height: u64,
) -> Result<(u64, u64), postfiat_privacy_orchard::OrchardVerificationError> {
    use postfiat_privacy_orchard::OrchardVerificationError;

    if block_height < ASSET_ORCHARD_NAV_USD_E8_ACTIVATION_HEIGHT {
        return Ok((nav_per_unit, postfiat_types::VAULT_BRIDGE_UNIT));
    }
    let scale =
        postfiat_execution::valuation_unit_scale_strict(valuation_unit).map_err(|error| {
            OrchardVerificationError::new("asset_orchard_pricing_invalid_valuation_unit", error)
        })?;
    let overflow = || {
        OrchardVerificationError::new(
            "asset_orchard_pricing_overflow",
            "NAV atom ratio exceeds the swap circuit's pricing bounds",
        )
    };
    // The strict parser returns powers of ten. Cancel precision factors before
    // multiplying so equal-precision pairs never inflate either term.
    let decimals = scale.ilog10() + u32::from(base_precision);
    let quote = u32::from(quote_precision);
    if quote > decimals {
        let multiplier = 10_u64.checked_pow(quote - decimals).ok_or_else(overflow)?;
        return Ok((
            nav_per_unit.checked_mul(multiplier).ok_or_else(overflow)?,
            1,
        ));
    }
    let mut denominator = 10_u128.checked_pow(decimals - quote).ok_or_else(overflow)?;
    let mut numerator = u128::from(nav_per_unit);
    // The circuit bounds both remainder and slack to 32 bits. Reduce large
    // ratios exactly so every possible remainder fits, or refuse the claim.
    if denominator > 1_u128 << 32 {
        let (mut a, mut b) = (numerator, denominator);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        numerator /= a;
        denominator /= a;
        if denominator > 1_u128 << 32 {
            return Err(overflow());
        }
    }
    Ok((numerator as u64, denominator as u64))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FxFixSwapPlan {
    state_index: usize,
    reservation_index: usize,
    next_fill_count: u32,
}

/// Rules an at-NAV pricing claim must also satisfy once governance
/// `asset_orchard_pricing_enforcement_activation_height` is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct AssetOrchardPricingEnforcement {
    /// Governed maximum age in blocks of the latest finalized NAV epoch;
    /// `None` uses the NAV proof profile's `max_epoch_gap_blocks`.
    pub(super) max_nav_age_blocks: Option<u64>,
}

pub(super) fn asset_orchard_pricing_enforcement_at(
    compatibility: &AssetExecutionCompatibility,
    block_height: u64,
) -> Option<AssetOrchardPricingEnforcement> {
    compatibility
        .asset_orchard_pricing_enforced(block_height)
        .then_some(AssetOrchardPricingEnforcement {
            max_nav_age_blocks: compatibility.asset_orchard_pricing_max_nav_age_blocks,
        })
}

/// Pre-enforcement validator pricing plan; identical to
/// [`asset_orchard_swap_pricing_plan_with_enforcement`] with no enforcement.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn asset_orchard_swap_pricing_plan(
    ledger: &LedgerState,
    verified: &postfiat_privacy_orchard::VerifiedAssetOrchardSwap,
    block_height: u64,
) -> Result<Option<FxFixSwapPlan>, postfiat_privacy_orchard::OrchardVerificationError> {
    asset_orchard_swap_pricing_plan_with_enforcement(ledger, verified, block_height, None)
}

pub(super) fn asset_orchard_swap_pricing_plan_with_enforcement(
    ledger: &LedgerState,
    verified: &postfiat_privacy_orchard::VerifiedAssetOrchardSwap,
    block_height: u64,
    enforcement: Option<AssetOrchardPricingEnforcement>,
) -> Result<Option<FxFixSwapPlan>, postfiat_privacy_orchard::OrchardVerificationError> {
    use postfiat_privacy_orchard::{
        validate_asset_orchard_pricing_policy, AssetOrchardPricingPolicy, AssetTag,
        OrchardVerificationError,
    };

    let claim = &verified.pricing.claim;
    let base_tag = AssetTag {
        lo: claim.base_asset_tag_lo,
        hi: claim.base_asset_tag_hi,
    };
    let quote_tag = AssetTag {
        lo: claim.quote_asset_tag_lo,
        hi: claim.quote_asset_tag_hi,
    };
    if claim.mode == "negotiated" {
        let matching_states = ledger
            .fx_fix_states
            .iter()
            .enumerate()
            .filter(|(_, state)| state.packet.packet_hash == claim.reserve_packet_hash)
            .collect::<Vec<_>>();
        if matching_states.len() != 1 {
            return Err(OrchardVerificationError::new(
                "asset_orchard_fx_fix_packet_mismatch",
                "negotiated pricing packet must resolve to exactly one consensus FX fix",
            ));
        }
        let (state_index, state) = matching_states[0];
        state.validate().map_err(|error| {
            OrchardVerificationError::new("asset_orchard_fx_fix_state_invalid", error)
        })?;
        if !state.accepts_height(block_height) {
            return Err(OrchardVerificationError::new(
                "asset_orchard_fx_fix_not_active",
                "FX fix is paused, expired, not yet active, or fully filled",
            ));
        }
        if state.packet.fee_bps != 0 || verified.fee != 0 {
            return Err(OrchardVerificationError::new(
                "asset_orchard_fx_fix_fee_unsupported",
                "FX fix v1 requires zero fee",
            ));
        }
        let expected_base_tag = AssetTag::derive(&state.packet.base_asset_id).map_err(|error| {
            OrchardVerificationError::new(
                "asset_orchard_fx_fix_base_asset_invalid",
                error.to_string(),
            )
        })?;
        let expected_quote_tag =
            AssetTag::derive(&state.packet.quote_asset_id).map_err(|error| {
                OrchardVerificationError::new(
                    "asset_orchard_fx_fix_quote_asset_invalid",
                    error.to_string(),
                )
            })?;
        let base_matches = ledger
            .asset_definitions
            .iter()
            .filter(|asset| AssetTag::derive(&asset.asset_id).ok().as_ref() == Some(&base_tag))
            .count();
        let quote_matches = ledger
            .asset_definitions
            .iter()
            .filter(|asset| AssetTag::derive(&asset.asset_id).ok().as_ref() == Some(&quote_tag))
            .count();
        if base_matches != 1 || quote_matches != 1 {
            return Err(OrchardVerificationError::new(
                "asset_orchard_fx_fix_asset_mismatch",
                "FX fix asset tags must each resolve to exactly one registered issued asset",
            ));
        }
        let policy = AssetOrchardPricingPolicy {
            nav_epoch: state.packet.epoch,
            reserve_packet_hash: state.packet.packet_hash.clone(),
            nav_ratio_numerator: state.packet.ratio_numerator,
            nav_ratio_denominator: state.packet.ratio_denominator,
            band_bps: state.packet.band_bps,
            base_asset_tag: expected_base_tag,
            quote_asset_tag: expected_quote_tag,
            halted: state.paused,
        };
        validate_asset_orchard_pricing_policy(&verified.pricing, &policy)?;

        let action_binding_hash = verified.pricing.action_binding_hash.as_hex();
        let matching_reservations = ledger
            .fx_fix_reservations
            .iter()
            .enumerate()
            .filter(|(_, reservation)| {
                reservation.fix_packet_hash == state.packet.packet_hash
                    && reservation.action_binding_hash == action_binding_hash
                    && reservation.active_at(block_height)
            })
            .collect::<Vec<_>>();
        if matching_reservations.len() != 1 {
            return Err(OrchardVerificationError::new(
                "asset_orchard_fx_fix_reservation_mismatch",
                "negotiated swap action must have exactly one active action-bound reservation",
            ));
        }
        let (reservation_index, reservation) = matching_reservations[0];
        reservation.validate().map_err(|error| {
            OrchardVerificationError::new("asset_orchard_fx_fix_reservation_invalid", error)
        })?;
        let next_fill_count = state.fill_count.checked_add(1).ok_or_else(|| {
            OrchardVerificationError::new(
                "asset_orchard_fx_fix_fill_overflow",
                "FX fix fill count would overflow",
            )
        })?;
        if next_fill_count > state.packet.max_fills {
            return Err(OrchardVerificationError::new(
                "asset_orchard_fx_fix_capacity_exhausted",
                "FX fix has no remaining fill capacity",
            ));
        }
        return Ok(Some(FxFixSwapPlan {
            state_index,
            reservation_index,
            next_fill_count,
        }));
    }

    let policy = asset_orchard_at_nav_pricing_policy(ledger, base_tag, quote_tag, block_height)?;
    if let Some(enforcement) = enforcement {
        enforce_asset_orchard_at_nav_pricing_rules(ledger, claim, block_height, enforcement)?;
    }
    validate_asset_orchard_pricing_policy(&verified.pricing, &policy)?;
    Ok(None)
}

/// Governed at-NAV rules, checked after the pricing policy resolved exactly
/// one NAV base asset and one quote asset for the claim's tags: the pair must
/// be a governed NAV/settlement route, the mode must be the validator
/// policy's mode, and the claim must name the latest finalized NAV epoch and
/// reserve packet within the governed age bound at `block_height`.
pub(super) fn enforce_asset_orchard_at_nav_pricing_rules(
    ledger: &LedgerState,
    claim: &postfiat_privacy_orchard::AssetOrchardPricingClaim,
    block_height: u64,
    enforcement: AssetOrchardPricingEnforcement,
) -> Result<(), postfiat_privacy_orchard::OrchardVerificationError> {
    use postfiat_privacy_orchard::{AssetTag, OrchardVerificationError};

    let tag_of = |asset_id: &str| AssetTag::derive(asset_id).ok().map(|tag| (tag.lo, tag.hi));
    let base_tag = Some((claim.base_asset_tag_lo, claim.base_asset_tag_hi));
    let quote_tag = Some((claim.quote_asset_tag_lo, claim.quote_asset_tag_hi));
    let nav_asset = ledger
        .nav_assets
        .iter()
        .find(|asset| tag_of(&asset.asset_id) == base_tag)
        .ok_or_else(|| {
            OrchardVerificationError::new(
                "asset_orchard_pricing_nav_asset_mismatch",
                "pricing base asset tag must resolve to exactly one ledger NAV asset",
            )
        })?;
    let quote_asset_id = ledger
        .asset_definitions
        .iter()
        .find(|asset| tag_of(&asset.asset_id) == quote_tag)
        .map(|asset| asset.asset_id.as_str())
        .ok_or_else(|| {
            OrchardVerificationError::new(
                "asset_orchard_pricing_quote_asset_mismatch",
                "pricing quote asset tag must resolve to exactly one ledger asset",
            )
        })?;
    let mut routes = ledger
        .pftl_uniswap_routes
        .iter()
        .filter(|route| {
            route.native_nav_asset_id == nav_asset.asset_id
                && route.settlement_asset_id == quote_asset_id
        })
        .peekable();
    if quote_asset_id == nav_asset.asset_id || routes.peek().is_none() {
        return Err(OrchardVerificationError::new(
            "asset_orchard_pricing_pair_not_governed",
            "pricing quote asset is not the governed settlement asset of the NAV base asset",
        ));
    }
    // Claims identify a pair, so another route for the same pair must not
    // allow a private swap to bypass a governance pause.
    if routes.any(|route| route.paused) {
        return Err(OrchardVerificationError::new(
            "asset_orchard_pricing_route_paused",
            "governance has paused the NAV settlement route for this pair",
        ));
    }
    if claim.mode != ASSET_ORCHARD_AT_NAV_PRICING_MODE {
        return Err(OrchardVerificationError::new(
            "asset_orchard_pricing_mode_mismatch",
            format!(
                "at-NAV pricing claim mode must be `{ASSET_ORCHARD_AT_NAV_PRICING_MODE}`, got `{}`",
                claim.mode
            ),
        ));
    }
    if claim.nav_epoch < nav_asset.finalized_epoch
        || (claim.nav_epoch == nav_asset.finalized_epoch
            && claim.reserve_packet_hash != nav_asset.finalized_reserve_packet_hash)
    {
        return Err(OrchardVerificationError::new(
            "asset_orchard_pricing_nav_stale",
            "pricing claim does not name the latest finalized NAV epoch and reserve packet",
        ));
    }
    if let Some(live_through) =
        asset_orchard_nav_live_through_height(ledger, nav_asset, enforcement.max_nav_age_blocks)
    {
        if live_through.is_none_or(|live_through| block_height > live_through) {
            return Err(OrchardVerificationError::new(
                "asset_orchard_pricing_nav_stale",
                "latest finalized NAV epoch is older than the governed maximum age",
            ));
        }
    }
    Ok(())
}

/// The last height at which `nav_asset`'s latest finalized epoch may price an
/// at-NAV claim: `Some(None)` when an age bound applies but the epoch carries
/// no finalization height, `None` when no bound applies.
pub(super) fn asset_orchard_nav_live_through_height(
    ledger: &LedgerState,
    nav_asset: &postfiat_types::NavTrackedAsset,
    max_nav_age_blocks: Option<u64>,
) -> Option<Option<u64>> {
    let bound = max_nav_age_blocks
        .filter(|blocks| *blocks != 0)
        .or_else(|| {
            ledger
                .nav_proof_profile(&nav_asset.proof_profile)
                .map(|profile| profile.max_epoch_gap_blocks)
                .filter(|blocks| *blocks != 0)
        })?;
    Some(
        (nav_asset.finalized_at_height != 0)
            .then(|| nav_asset.finalized_at_height.saturating_add(bound)),
    )
}

/// Validator pricing policy for an at-NAV swap of `base_tag` against
/// `quote_tag` executed at `block_height`. Consensus and the
/// `asset_orchard_pricing_claim` read share this one derivation.
pub(super) fn asset_orchard_at_nav_pricing_policy(
    ledger: &LedgerState,
    base_tag: postfiat_privacy_orchard::AssetTag,
    quote_tag: postfiat_privacy_orchard::AssetTag,
    block_height: u64,
) -> Result<
    postfiat_privacy_orchard::AssetOrchardPricingPolicy,
    postfiat_privacy_orchard::OrchardVerificationError,
> {
    use postfiat_privacy_orchard::{AssetOrchardPricingPolicy, AssetTag, OrchardVerificationError};

    let matching_nav_assets = ledger
        .nav_assets
        .iter()
        .filter(|asset| AssetTag::derive(&asset.asset_id).ok().as_ref() == Some(&base_tag))
        .collect::<Vec<_>>();
    if matching_nav_assets.len() != 1 {
        return Err(OrchardVerificationError::new(
            "asset_orchard_pricing_nav_asset_mismatch",
            "pricing base asset tag must resolve to exactly one ledger NAV asset",
        ));
    }
    let nav_asset = matching_nav_assets[0];
    let mut quote_matches = ledger
        .asset_definitions
        .iter()
        .filter(|asset| AssetTag::derive(&asset.asset_id).ok().as_ref() == Some(&quote_tag));
    let quote_asset = quote_matches
        .next()
        .filter(|_| quote_matches.next().is_none())
        .ok_or_else(|| {
            OrchardVerificationError::new(
                "asset_orchard_pricing_quote_asset_mismatch",
                "pricing quote asset tag must resolve to exactly one ledger asset",
            )
        })?;
    let base_asset = ledger
        .asset_definition(&nav_asset.asset_id)
        .ok_or_else(|| {
            OrchardVerificationError::new(
                "asset_orchard_pricing_nav_asset_mismatch",
                "pricing NAV asset is missing its issued asset definition",
            )
        })?;
    let profile = ledger
        .nav_proof_profile(&nav_asset.proof_profile)
        .ok_or_else(|| {
            OrchardVerificationError::new(
                "asset_orchard_pricing_profile_missing",
                "pricing NAV asset references a missing active proof profile",
            )
        })?;
    if nav_asset.finalized_epoch == 0
        || nav_asset.nav_per_unit == 0
        || nav_asset.finalized_reserve_packet_hash.is_empty()
    {
        return Err(OrchardVerificationError::new(
            "asset_orchard_pricing_not_finalized",
            "pricing NAV asset does not have a finalized epoch tuple",
        ));
    }
    let band_bps = u16::try_from(profile.tolerance_bp).map_err(|_| {
        OrchardVerificationError::new(
            "asset_orchard_pricing_band_invalid",
            "active NAV profile tolerance does not fit validator pricing band",
        )
    })?;
    let (nav_ratio_numerator, nav_ratio_denominator) = asset_orchard_nav_ratio(
        nav_asset.nav_per_unit,
        &nav_asset.valuation_unit,
        base_asset.precision,
        quote_asset.precision,
        block_height,
    )?;
    Ok(AssetOrchardPricingPolicy {
        nav_epoch: nav_asset.finalized_epoch,
        reserve_packet_hash: nav_asset.finalized_reserve_packet_hash.clone(),
        nav_ratio_numerator,
        nav_ratio_denominator,
        band_bps,
        base_asset_tag: base_tag,
        quote_asset_tag: quote_tag,
        halted: nav_asset.halted,
    })
}

pub(super) fn consume_fx_fix_swap_plan(
    ledger: &mut LedgerState,
    plan: FxFixSwapPlan,
    block_height: u64,
) {
    // Every bound is checked before the shielded state transition. No fallible
    // work remains here, so an accepted private swap and reservation fill are
    // one deterministic state transition even outside a multi-action batch.
    let state = &mut ledger.fx_fix_states[plan.state_index];
    state.fill_count = plan.next_fill_count;
    state.last_updated_height = block_height;
    let reservation = &mut ledger.fx_fix_reservations[plan.reservation_index];
    reservation.state = postfiat_types::FX_FIX_RESERVATION_STATE_FILLED.to_string();
    reservation.terminal_at_height = block_height;
}

pub(super) fn execute_bridge_batch(
    genesis: &Genesis,
    bridge: &mut BridgeState,
    batch: &BridgeActionBatch,
    governed_witness_epoch: u32,
    validator_registry: &ValidatorRegistry,
) -> Vec<Receipt> {
    #[cfg(all(test, feature = "keyed-ledger"))]
    if let Some(_guard) = crate::keyed_ledger::fixture_audit::begin() {
        let mut other = bridge.clone();
        let run = |b: &mut BridgeState| {
            execute_bridge_batch(
                genesis,
                b,
                batch,
                governed_witness_epoch,
                validator_registry,
            )
        };
        let receipts = run(bridge);
        assert_eq!(receipts, run(&mut other));
        assert_eq!(*bridge, other);
        crate::keyed_ledger::fixture_audit::record_kinds(batch);
        return receipts;
    }

    let mut receipts = Vec::with_capacity(batch.actions.len());
    for (index, action) in batch.actions.iter().enumerate() {
        // Each simulation domain can have several updates over its lifetime.
        let domain_receipt = |domain_id: String| match genesis.root_account_hash {
            Some(hash) => bytes_to_hex(&hash.digest(&[
                b"postfiat.bridge.domain-action.v2",
                batch.batch_id.as_bytes(),
                &(index as u64).to_be_bytes(),
            ])),
            None => domain_id,
        };
        let receipt = match action {
            BridgeAction::Domain(action) => match upsert_domain_with_metadata(
                bridge,
                BridgeDomainSpec {
                    domain_id: action.domain_id.clone(),
                    name: action.name.clone(),
                    source_chain: action.source_chain.clone(),
                    target_chain: action.target_chain.clone(),
                    bridge_id: action.bridge_id.clone(),
                    door_account: action.door_account.clone(),
                    inbound_cap: action.inbound_cap,
                    outbound_cap: action.outbound_cap,
                },
            ) {
                Ok(domain) => Receipt::accepted(
                    domain_receipt(domain.domain_id),
                    "bridge domain action applied",
                ),
                Err(error) => Receipt::rejected(
                    bridge_action_rejection_id(&batch.batch_id, index, error.code()),
                    error.code(),
                    error.to_string(),
                ),
            },
            BridgeAction::Transfer(action) => {
                if action.witness_epoch != governed_witness_epoch {
                    Receipt::rejected(
                        bridge_action_rejection_id(&batch.batch_id, index, "bad_witness_epoch"),
                        "bad_witness_epoch",
                        format!(
                            "bridge witness epoch {} does not match governed epoch {}",
                            action.witness_epoch, governed_witness_epoch
                        ),
                    )
                } else if let Some((code, message)) =
                    bridge_witness_registry_error(action, validator_registry)
                {
                    Receipt::rejected(
                        bridge_action_rejection_id(&batch.batch_id, index, code),
                        code,
                        message,
                    )
                } else if let Some((code, message)) =
                    bridge_witness_chain_domain_error(action, genesis)
                {
                    Receipt::rejected(
                        bridge_action_rejection_id(&batch.batch_id, index, code),
                        code,
                        message,
                    )
                } else {
                    let request = BridgeTransferRequest {
                        domain_id: action.domain_id.clone(),
                        direction: action.direction.clone(),
                        from: action.from.clone(),
                        to: action.to.clone(),
                        asset_id: action.asset_id.clone(),
                        amount: action.amount,
                        witness_id: action.witness_id.clone(),
                        witness_epoch: action.witness_epoch,
                        witness_attestation: action.witness_attestation.clone(),
                    };
                    match postfiat_bridge::apply_simulated_transfer_for_profile(
                        bridge,
                        request,
                        genesis.validator_profile.is_some(),
                    ) {
                        Ok(transfer) => Receipt::accepted(
                            transfer.transfer_id,
                            "bridge transfer action applied",
                        ),
                        Err(error) => Receipt::rejected(
                            bridge_action_rejection_id(&batch.batch_id, index, error.code()),
                            error.code(),
                            error.to_string(),
                        ),
                    }
                }
            }
            BridgeAction::Pause(action) => {
                match set_domain_paused(bridge, &action.domain_id, action.paused) {
                    Ok(domain) => Receipt::accepted(
                        domain_receipt(domain.domain_id),
                        if action.paused {
                            "bridge pause action applied"
                        } else {
                            "bridge resume action applied"
                        },
                    ),
                    Err(error) => Receipt::rejected(
                        bridge_action_rejection_id(&batch.batch_id, index, error.code()),
                        error.code(),
                        error.to_string(),
                    ),
                }
            }
        };
        receipts.push(receipt);
    }
    receipts
}

pub(super) fn bridge_witness_registry_error(
    action: &BridgeTransferAction,
    validator_registry: &ValidatorRegistry,
) -> Option<(&'static str, String)> {
    let attestation = action.witness_attestation.as_ref()?;
    let registry_record = match validator_registry_record(validator_registry, &attestation.signer) {
        Ok(record) => record,
        Err(_) => {
            return Some((
                "unknown_witness_signer",
                format!(
                    "bridge witness signer `{}` is not in validator registry",
                    attestation.signer
                ),
            ))
        }
    };
    if attestation.algorithm_id != registry_record.algorithm_id {
        return Some((
            "bad_witness_registry",
            format!(
                "bridge witness signer `{}` algorithm does not match validator registry",
                attestation.signer
            ),
        ));
    }
    if attestation.public_key_hex != registry_record.public_key_hex {
        return Some((
            "bad_witness_registry",
            format!(
                "bridge witness signer `{}` public key does not match validator registry",
                attestation.signer
            ),
        ));
    }
    None
}

#[cfg(test)]
mod pfeth_reserve_replay_tests {
    use super::*;

    #[test]
    fn pfeth_reserve_new_execution_rejects_understatement_but_archive_recomputes_old_rule() {
        let genesis: Genesis = serde_json::from_str(include_str!(
            "../testdata/pfeth-reserve-replay/genesis.json"
        ))
        .unwrap();
        let ledger: LedgerState = serde_json::from_str(include_str!(
            "../testdata/pfeth-reserve-replay/synthetic-series-ledger.json"
        ))
        .unwrap();
        let tx: SignedAssetTransaction =
            serde_json::from_str(include_str!("../testdata/pfeth-reserve-replay/tx-962.json"))
                .unwrap();
        let block: BlockRecord = serde_json::from_str(include_str!(
            "../testdata/pfeth-reserve-replay/block-962.json"
        ))
        .unwrap();
        let mut strict_ledger = ledger.clone();
        let strict = execute_asset_transaction_with_compatibility(
            &genesis,
            &mut strict_ledger,
            &tx,
            962,
            AssetExecutionCompatibility::strict(),
        );
        assert!(!strict.accepted, "{strict:?}");
        assert_eq!(
            strict.code, "vault_bridge_circulating_supply_mismatch",
            "{strict:?}"
        );
        assert_eq!(strict_ledger, ledger);
        let mut historical_ledger = ledger.clone();
        let receipt = execute_asset_transaction_for_archive_replay(
            &genesis,
            &mut historical_ledger,
            &tx,
            &block,
            0,
            &GovernanceState::new(6),
            &[],
        )
        .unwrap();
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(receipt.fee_charged, 34);
        assert_eq!(historical_ledger.nav_reserve_packets.len(), 1);
    }

    #[test]
    fn pfeth_reserve_replay_is_pinned_to_exact_historical_packets() {
        let genesis: Genesis = serde_json::from_str(include_str!(
            "../testdata/pfeth-reserve-replay/genesis.json"
        ))
        .unwrap();
        for (block_json, tx_json) in [
            (
                include_str!("../testdata/pfeth-reserve-replay/block-962.json"),
                include_str!("../testdata/pfeth-reserve-replay/tx-962.json"),
            ),
            (
                include_str!("../testdata/pfeth-reserve-replay/block-967.json"),
                include_str!("../testdata/pfeth-reserve-replay/tx-967.json"),
            ),
        ] {
            let block: BlockRecord = serde_json::from_str(block_json).unwrap();
            let tx: SignedAssetTransaction = serde_json::from_str(tx_json).unwrap();
            assert!(archived_pfeth_base_only_reserve_allowed(
                &genesis, &block, &tx
            ));
            for field in [
                "height", "batch", "hash", "root", "receipt", "count", "kind",
            ] {
                let mut bad = block.clone();
                match field {
                    "height" => bad.header.height += 1,
                    "batch" => bad.header.batch_id.push('0'),
                    "hash" => bad.header.block_hash.push('0'),
                    "root" => bad.header.state_root.push('0'),
                    "receipt" => bad.receipt_ids[0].push('0'),
                    "count" => bad.header.receipt_count += 1,
                    "kind" => bad.header.batch_kind = BATCH_KIND_SHIELDED.to_string(),
                    _ => unreachable!(),
                }
                assert!(
                    !archived_pfeth_base_only_reserve_allowed(&genesis, &bad, &tx),
                    "{field}"
                );
            }
            let mut altered_tx = tx.clone();
            altered_tx.unsigned.sequence += 1;
            assert!(!archived_pfeth_base_only_reserve_allowed(
                &genesis,
                &block,
                &altered_tx
            ));
            let mut other_genesis = genesis.clone();
            other_genesis.chain_id = "postfiat-local".to_string();
            assert!(!archived_pfeth_base_only_reserve_allowed(
                &other_genesis,
                &block,
                &tx
            ));
            let same_name_genesis =
                Genesis::try_new_with_validator_count("postfiat-wan-devnet-2".to_string(), 1)
                    .unwrap();
            assert!(!archived_pfeth_base_only_reserve_allowed(
                &same_name_genesis,
                &block,
                &tx
            ));
        }
        assert!(!AssetExecutionCompatibility::strict().allow_legacy_base_only_vault_reserve_supply);
        assert!(
            !asset_execution_compatibility_for_genesis_and_governance(
                &genesis,
                &GovernanceState::new(6)
            )
            .allow_legacy_base_only_vault_reserve_supply
        );
    }
}

#[cfg(test)]
pub(super) mod bridge_governance_tests {
    use super::*;
    use postfiat_types::{
        BRIDGE_GUARDRAIL_PREREQUISITE_MISSING as MISSING,
        GOVERNANCE_KIND_BRIDGE_CANCEL_V2_ACTIVATION_HEIGHT as C,
        GOVERNANCE_KIND_BRIDGE_QUORUM_POLICY_V2_ACTIVATION_HEIGHT as Q,
        GOVERNANCE_KIND_NAVCOIN_OVERLAY_GUARDRAILS_V1_ACTIVATION_HEIGHT as N,
        GOVERNANCE_KIND_NAVCOIN_VALUATION_SCALE_V1_ACTIVATION_HEIGHT as SCALE,
        GOVERNANCE_KIND_NAVCOIN_VAULT_SAFETY_V1_ACTIVATION_HEIGHT as VAULT,
    };

    pub(crate) fn commit(
        g: &Genesis,
        gov: &mut GovernanceState,
        ledger: &mut LedgerState,
        kind: &str,
        value: u32,
        height: u64,
    ) -> Receipt {
        let a = GovernanceAmendment {
            amendment_id: format!("bridge-{kind}-{value}-{height}"),
            chain_id: g.chain_id.clone(),
            genesis_hash: postfiat_execution::genesis_hash(g),
            protocol_version: g.protocol_version,
            instance_id: "test".into(),
            proposal_id: "test".into(),
            certificate_id: "test".into(),
            proposer: "a".into(),
            validators: vec!["a".into()],
            quorum: 1,
            kind: kind.into(),
            value,
            activation_height: height,
            veto_until_height: 0,
            paused: false,
            support: vec!["a".into()],
            votes: vec![],
            signed_authorizations: vec![],
        };
        execute_governance_batch(
            gov,
            Some(ledger),
            Some(g),
            &GovernanceActionBatch::new("bridge", vec![a]),
            height,
        )
        .remove(0)
    }

    #[test]
    fn g01_gate_schedule_order_boundaries_and_precedence() {
        let mut g = Genesis::new("bridge-test");
        let mut ledger = LedgerState::new(vec![]);
        let mut gov = GovernanceState::new(1);
        let empty = AssetExecutionCompatibility::strict();
        let zero = empty
            .with_bridge_quorum_policy_v2_activation_height(Some(0))
            .with_bridge_cancel_v2_activation_height(Some(0))
            .with_navcoin_overlay_guardrails_v1_activation_height(Some(0));
        for r in [empty, zero] {
            assert!(!r.bridge_quorum_policy_v2_active(u64::MAX));
            assert!(!r.bridge_cancel_v2_active(u64::MAX));
            assert!(!r.navcoin_overlay_guardrails_v1_active(u64::MAX));
        }
        for kind in [Q, C, N] {
            let code = format!("invalid_{kind}");
            assert_eq!(commit(&g, &mut gov, &mut ledger, kind, 100, 100).code, code);
            let mut json = serde_json::to_value(&g).unwrap();
            assert!(json.get(kind).is_none());
            json[kind] = serde_json::json!(0);
            assert_eq!(
                serde_json::from_value::<Genesis>(json)
                    .unwrap()
                    .validate()
                    .unwrap_err(),
                code
            );
        }
        assert_eq!(
            commit(&g, &mut gov, &mut ledger, C, 20100, 100).code,
            MISSING
        );
        assert!(commit(&g, &mut gov, &mut ledger, Q, 10100, 100).accepted);
        assert_eq!(
            commit(&g, &mut gov, &mut ledger, C, 10099, 100).code,
            MISSING
        );
        assert!(commit(&g, &mut gov, &mut ledger, C, 20100, 100).accepted);
        assert_eq!(
            commit(&g, &mut gov, &mut ledger, N, 30100, 100).code,
            MISSING
        );
        assert!(commit(&g, &mut gov, &mut ledger, SCALE, 30100, 100).accepted);
        assert_eq!(
            commit(&g, &mut gov, &mut ledger, N, 30100, 100).code,
            MISSING
        );
        assert!(commit(&g, &mut gov, &mut ledger, VAULT, 30100, 100).accepted);
        assert_eq!(
            commit(&g, &mut gov, &mut ledger, N, 30099, 100).code,
            MISSING
        );
        assert!(commit(&g, &mut gov, &mut ledger, N, 30100, 100).accepted);
        for (kind, h) in [(Q, 10100), (C, 20100), (N, 30100)] {
            assert_eq!(governance_amendment_current_value(&gov, kind), h);
            assert_eq!(
                commit(&g, &mut gov, &mut ledger, kind, h + 1, 101).code,
                format!("invalid_{kind}")
            );
        }
        for r in [
            asset_execution_compatibility_for_genesis_and_governance(&g, &gov),
            asset_execution_compatibility_with_chain_activation(empty, &g, &gov),
        ] {
            for h in [10099, 10100, 20099, 20100, 30099, 30100] {
                assert_eq!(
                    r.bridge_quorum_policy_v2_active_for_genesis(&g, h),
                    h >= 10100
                );
                assert_eq!(r.bridge_cancel_v2_active_for_genesis(&g, h), h >= 20100);
                assert_eq!(
                    r.navcoin_overlay_guardrails_v1_active_for_genesis(&g, h),
                    h >= 30100
                );
            }
        }
        let r = asset_execution_compatibility_for_genesis_and_governance(&g, &gov);
        g.bridge_quorum_policy_v2_activation_height = Some(40000);
        g.bridge_cancel_v2_activation_height = Some(40000);
        g.navcoin_overlay_guardrails_v1_activation_height = Some(40000);
        assert!(!r.bridge_quorum_policy_v2_active_for_genesis(&g, 39999));
        assert!(!r.bridge_cancel_v2_active_for_genesis(&g, 39999));
        assert!(!r.navcoin_overlay_guardrails_v1_active_for_genesis(&g, 39999));
        let mut fresh = Genesis::for_new_chain("bridge-test", 1);
        assert_eq!(fresh.bridge_quorum_policy_v2_activation_height, None);
        assert_eq!(fresh.bridge_cancel_v2_activation_height, None);
        assert_eq!(fresh.navcoin_overlay_guardrails_v1_activation_height, None);
        fresh.bridge_quorum_policy_v2_activation_height = Some(1);
        assert!(
            !commit(
                &fresh,
                &mut GovernanceState::new(1),
                &mut ledger,
                Q,
                10100,
                100
            )
            .accepted
        );
    }
}
