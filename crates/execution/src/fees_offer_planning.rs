use fee_schedule_v1::{minimum_fee_v1, SigScheme, TxFamily, TxMetrics};

/// The NAV overlay verifier is a branch of NavReserveSubmit in this protocol.
/// None rejects unlisted proof and quorum-certificate carriers at preflight.
pub fn asset_fee_family_v1(operation: &AssetTransactionOperation) -> Option<TxFamily> {
    use AssetTransactionOperation::*;
    Some(match operation {
        VaultBridgeFastIngressLifecycle(_) | ExternalLaneReleaseV1(_) => return None,
        PftlUniswapDestinationConsume(op) if op.external_event_proof.is_some() => return None,
        PftlUniswapRefundSource(op) if op.external_event_proof.is_some() => return None,
        PftlUniswapReturnImport(op) if op.external_event_proof.is_some() => return None,
        NavReserveSubmit(_)
        | SolanaBridgeProof(_)
        | YoloTargetSubmitV1(_)
        | ArcHeaderSync(_)
        | VaultBridgeDepositPropose(_)
        | VaultBridgeDepositFinalize(_) => TxFamily::Sp1Groth16Asset,
        NavMintAtNav(_) => TxFamily::NavCoinMint,
        RootPayment(_)
        | RecoverOwnedObject(_)
        | FundProtection(_)
        | AppointEverydayKey(_)
        | SetFastPayGuard(_)
        | ReplaceEverydayKey(_)
        | YoloTargetRegisterV1(_)
        | AssetCreate(_)
        | TrustSet(_)
        | IssuedPayment(_)
        | IssuedPaymentV2(_)
        | AccountSet(_)
        | AssetBurn(_)
        | AssetClawback(_)
        | NavAssetRegister(_)
        | NavReserveChallenge(_)
        | NavEpochFinalize(_)
        | MarketOpsPolicyRegister(_)
        | MarketOpsFinalize(_)
        | FxFixRegisterV1(_)
        | FxFixPauseV1(_)
        | FxFixReservationCreateV1(_)
        | FxFixReservationReleaseV1(_)
        | NavRedeemAtNav(_)
        | NavHalt(_)
        | NavProfileRegister(_)
        | NavRedeemSettle(_)
        | NavReserveAttest(_)
        | NavAttestorRegister(_)
        | VaultBridgeDepositChallenge(_)
        | VaultBridgeDepositAttest(_)
        | VaultBridgeDepositClaim(_)
        | VaultBridgeReceiptSubmit(_)
        | VaultBridgeReceiptCount(_)
        | VaultBridgeMintFromReceipts(_)
        | VaultBridgeBurnToRedeem(_)
        | VaultBridgeRedeemSettle(_)
        | VaultBridgeBucketImpair(_)
        | VaultBridgeNavSubscriptionAllocate(_)
        | PftlUniswapRouteInit(_)
        | PftlUniswapPrimarySubscribe(_)
        | PftlUniswapRouteInitV2(_)
        | PftlUniswapOrderReserve(_)
        | PftlUniswapOrderRelease(_)
        | PftlUniswapPrimarySubscribeV2(_)
        | PftlUniswapRedemptionFund(_)
        | PftlUniswapPrimaryRedeem(_)
        | PftlUniswapRouteEpochAdvance(_)
        | PftlUniswapRoutePause(_)
        | PftlUniswapExportDebit(_)
        | PftlUniswapDestinationConsume(_)
        | PftlUniswapRefundSource(_)
        | PftlUniswapReturnImport(_)
        | PftlUniswapRouteBridgePolicyUpdate(_)
        | ExternalLaneExportV1(_)
        | BridgeHoldClaim(_)
        | BridgeHoldReturn(_)
        | ArcDepositCancel(_) => TxFamily::TransparentTransfer,
    })
}

pub fn signed_fee_v1(
    payload: serde_json::Result<Vec<u8>>,
    family: TxFamily,
    algorithm: &str,
    approval: bool,
    creation_reserve: u64,
    creates_new_account: bool,
) -> Option<u64> {
    minimum_fee_v1(&TxMetrics {
        sig_scheme: SigScheme::for_algorithm(algorithm, approval),
        creation_reserve,
        creates_new_account,
        proof_count: u64::from(family == TxFamily::Sp1Groth16Asset),
        ..TxMetrics::new(family, payload.ok()?.len().try_into().ok()?)
    })
}

fn asset_fee_v1(tx: &SignedAssetTransaction, reserve: u64) -> Option<u64> {
    let op = &tx.unsigned.operation;
    let root_payment = match op {
        AssetTransactionOperation::RootPayment(op) => Some(op),
        _ => None,
    };
    let approval = root_payment.is_some_and(|op| op.everyday_approval.is_some())
        || tx
            .unsigned
            .root_business
            .as_ref()
            .is_some_and(|a| a.everyday_approval.is_some());
    signed_fee_v1(
        serde_json::to_vec(tx),
        asset_fee_family_v1(op)?,
        &tx.algorithm_id,
        approval,
        reserve,
        root_payment.is_some() && reserve > 0,
    )
}

pub fn nft_fee_family_v1(op: &NftTransactionOperation) -> TxFamily {
    match op {
        NftTransactionOperation::NftMint(_) => TxFamily::NftMint,
        NftTransactionOperation::NftOffer(op)
            if matches!(op.action, postfiat_types::NftOfferAction::Accept { .. }) =>
        {
            TxFamily::NftOfferAccept
        }
        NftTransactionOperation::NftOffer(_)
        | NftTransactionOperation::NftTransfer(_)
        | NftTransactionOperation::NftBurn(_) => TxFamily::TransparentTransfer,
    }
}

fn successor_verification_fee(algorithm: &str) -> u64 {
    if algorithm == postfiat_types::root_accounts::SUCCESSOR.algorithm_id() {
        postfiat_types::root_accounts::ROOT_VERIFY_FEE
    } else {
        0
    }
}

pub fn required_account_reserve(address: &str) -> u64 {
    if address == FEE_COLLECTOR_ADDRESS {
        0
    } else {
        ACCOUNT_RESERVE
    }
}

pub fn transfer_weight_bytes(transfer: &SignedTransfer) -> usize {
    transfer
        .unsigned
        .signing_bytes()
        .len()
        .saturating_add(transfer.algorithm_id.len())
        .saturating_add(transfer.public_key_hex.len())
        .saturating_add(transfer.signature_hex.len())
}

/// Consensus uses a fixed 1x congestion multiplier at every occupancy.
/// Never consult a node's local queue or wall clock when replaying a block.
pub fn transparent_fee_floor(weight_bytes: usize, algorithm: &str) -> u64 {
    let quanta = weight_bytes.div_ceil(TRANSFER_FEE_BYTE_QUANTUM);
    let byte_fee = u64::try_from(quanta)
        .unwrap_or(u64::MAX)
        .saturating_mul(TRANSFER_FEE_PER_QUANTUM);
    MIN_TRANSFER_FEE
        .max(byte_fee)
        .saturating_add(successor_verification_fee(algorithm))
}

pub fn minimum_transfer_fee(transfer: &SignedTransfer) -> u64 {
    transparent_fee_floor(transfer_weight_bytes(transfer), &transfer.algorithm_id)
}

pub fn transfer_state_expansion_fee(ledger: &LedgerState, transfer: &SignedTransfer) -> u64 {
    if transfer.unsigned.to != transfer.unsigned.from
        && ledger.account(&transfer.unsigned.to).is_none()
    {
        TRANSFER_ACCOUNT_CREATION_FEE
    } else {
        0
    }
}

pub fn minimum_transfer_fee_for_ledger(ledger: &LedgerState, transfer: &SignedTransfer) -> u64 {
    minimum_transfer_fee(transfer).saturating_add(transfer_state_expansion_fee(ledger, transfer))
}

pub fn payment_v2_weight_bytes(payment: &SignedPaymentV2) -> usize {
    payment.tx_id_preimage_bytes().len()
}

pub fn minimum_payment_v2_fee(payment: &SignedPaymentV2) -> u64 {
    transparent_fee_floor(payment_v2_weight_bytes(payment), &payment.algorithm_id)
}

pub fn payment_v2_state_expansion_fee(ledger: &LedgerState, payment: &SignedPaymentV2) -> u64 {
    if payment.unsigned.to != payment.unsigned.from
        && ledger.account(&payment.unsigned.to).is_none()
    {
        TRANSFER_ACCOUNT_CREATION_FEE
    } else {
        0
    }
}

pub fn minimum_payment_v2_fee_for_ledger(ledger: &LedgerState, payment: &SignedPaymentV2) -> u64 {
    minimum_payment_v2_fee(payment).saturating_add(payment_v2_state_expansion_fee(ledger, payment))
}

pub fn asset_transaction_weight_bytes(transaction: &SignedAssetTransaction) -> usize {
    transaction.tx_id_preimage_bytes().len()
}

pub fn minimum_asset_transaction_fee(transaction: &SignedAssetTransaction) -> u64 {
    let quanta = asset_transaction_weight_bytes(transaction).div_ceil(TRANSFER_FEE_BYTE_QUANTUM);
    let byte_fee = u64::try_from(quanta)
        .unwrap_or(u64::MAX)
        .saturating_mul(TRANSFER_FEE_PER_QUANTUM);
    let verify_charge = if let Some(auth) = &transaction.unsigned.root_business {
        postfiat_types::root_accounts::ROOT_VERIFY_FEE
            + postfiat_types::root_accounts::approval_work(auth.everyday_approval.as_deref())
    } else {
        match transaction.unsigned.operation {
            // First appointment also prepays a future protective edit.
            AssetTransactionOperation::AppointEverydayKey(ref op) => {
                2 * postfiat_types::root_accounts::ROOT_VERIFY_FEE
                    + op.everyday_scheme
                        .as_deref()
                        .map_or(0, successor_verification_fee)
            }
            AssetTransactionOperation::RootPayment(ref op) => {
                postfiat_types::root_accounts::ROOT_VERIFY_FEE
                    + postfiat_types::root_accounts::approval_work(op.everyday_approval.as_deref())
            }
            AssetTransactionOperation::ReplaceEverydayKey(ref op) => {
                postfiat_types::root_accounts::ROOT_VERIFY_FEE
                    + op.rotation_work()
                    + op.everyday_scheme
                        .as_deref()
                        .map_or(0, successor_verification_fee)
            }
            AssetTransactionOperation::SetFastPayGuard(_) => {
                postfiat_types::root_accounts::ROOT_VERIFY_FEE
            }
            _ => successor_verification_fee(&transaction.algorithm_id),
        }
    };
    let observer_work = match &transaction.unsigned.operation {
        AssetTransactionOperation::VaultBridgeRedeemSettle(op)
            if op
                .withdrawal_observations
                .iter()
                .any(|a| a.account_grant.is_some()) =>
        {
            op.account_observer_work()
        }
        _ => 0,
    };
    MIN_TRANSFER_FEE
        .max(byte_fee)
        .saturating_add(verify_charge)
        .saturating_add(observer_work)
}

pub fn asset_transaction_state_expansion_fee(
    ledger: &LedgerState,
    transaction: &SignedAssetTransaction,
) -> u64 {
    match &transaction.unsigned.operation {
        AssetTransactionOperation::RootPayment(op) if ledger.account(&op.recipient).is_none() => {
            TRANSFER_ACCOUNT_CREATION_FEE
        }
        AssetTransactionOperation::AssetCreate(operation) => {
            let asset_id = match postfiat_types::issued_asset_id(
                &transaction.unsigned.chain_id,
                &operation.issuer,
                &operation.code,
                operation.version,
            ) {
                Ok(asset_id) => asset_id,
                Err(_) => return 0,
            };
            if ledger.asset_definition(&asset_id).is_none() {
                ASSET_DEFINITION_STATE_EXPANSION_FEE
            } else {
                0
            }
        }
        AssetTransactionOperation::TrustSet(operation)
            if transaction.unsigned.source == operation.account
                && ledger
                    .trustline_for_account_asset(&operation.account, &operation.asset_id)
                    .is_none() =>
        {
            operation.reserve_paid.max(TRUSTLINE_STATE_EXPANSION_FEE)
        }
        AssetTransactionOperation::NavAssetRegister(operation)
            if ledger.nav_asset(&operation.asset_id).is_none() =>
        {
            ASSET_DEFINITION_STATE_EXPANSION_FEE
        }
        AssetTransactionOperation::NavReserveSubmit(operation)
            if ledger
                .nav_reserve_packet(
                    &operation.asset_id,
                    operation.epoch,
                    &operation.reserve_packet_hash,
                )
                .is_none() =>
        {
            TRUSTLINE_STATE_EXPANSION_FEE
        }
        AssetTransactionOperation::NavRedeemAtNav(_) => TRUSTLINE_STATE_EXPANSION_FEE,
        AssetTransactionOperation::SolanaBridgeProof(op)
            if op.proof_kind == postfiat_types::SOLANA_EXCLUSION_PROOF =>
        {
            TRUSTLINE_STATE_EXPANSION_FEE
        }
        AssetTransactionOperation::SolanaBridgeProof(op)
            if op.proof_kind == postfiat_types::SOLANA_DEPOSIT_PROOF
                && op.public_values.len()
                    <= postfiat_types::DEFAULT_MAX_NAV_SP1_PUBLIC_VALUES_BYTES as usize =>
        {
            let count = postfiat_types::SolanaDepositPublicValues::decode(&op.public_values)
                .map_or(0, |values| values.receipts.len() as u64);
            TRUSTLINE_STATE_EXPANSION_FEE
                .saturating_mul(3)
                .saturating_mul(count)
        }
        AssetTransactionOperation::VaultBridgeDepositClaim(_) => {
            TRUSTLINE_STATE_EXPANSION_FEE.saturating_mul(3)
        }
        AssetTransactionOperation::YoloTargetRegisterV1(operation)
            if !ledger
                .yolo_target_registrations
                .iter()
                .any(|row| row.registration_id == operation.registration_id()) =>
        {
            YOLO_TARGET_REGISTRATION_STATE_EXPANSION_FEE
        }
        AssetTransactionOperation::YoloTargetSubmitV1(operation)
            if !ledger
                .yolo_target_receipts
                .iter()
                .any(|row| row.registration_id == operation.registration_id) =>
        {
            YOLO_TARGET_RECEIPT_STATE_EXPANSION_FEE
        }
        _ => 0,
    }
}

pub fn asset_transaction_state_expansion_fee_with_compatibility(
    ledger: &LedgerState,
    transaction: &SignedAssetTransaction,
    block_height: u64,
    compatibility: AssetExecutionRules<'_>,
) -> u64 {
    let compatibility = compatibility.without_bridge_bindings();
    let base = asset_transaction_state_expansion_fee(ledger, transaction);
    let v1 = compatibility.fee_schedule_v1_active(block_height);
    let base = if v1
        && matches!(
            transaction.unsigned.operation,
            AssetTransactionOperation::TrustSet(_)
        ) {
        base.min(TRUSTLINE_STATE_EXPANSION_FEE)
    } else {
        base
    };
    let gate = compatibility.asset_gate_v1_active(block_height);
    if !gate && !v1 {
        return base;
    }
    let extra = match &transaction.unsigned.operation {
        AssetTransactionOperation::IssuedPayment(operation)
            if operation.to != operation.issuer
                && ledger
                    .trustline_for_account_asset(&operation.to, &operation.asset_id)
                    .is_none() =>
        {
            TRUSTLINE_STATE_EXPANSION_FEE
        }
        AssetTransactionOperation::IssuedPaymentV2(operation)
            if operation.to != operation.issuer
                && ledger
                    .trustline_for_account_asset(&operation.to, &operation.asset_id)
                    .is_none() =>
        {
            TRUSTLINE_STATE_EXPANSION_FEE
        }
        AssetTransactionOperation::NavMintAtNav(operation)
            if gate
                && operation.to != operation.issuer
                && ledger
                    .trustline_for_account_asset(&operation.to, &operation.asset_id)
                    .is_none() =>
        {
            TRUSTLINE_STATE_EXPANSION_FEE
        }
        AssetTransactionOperation::BridgeHoldClaim(operation)
            if gate
                && ledger
                    .trustline_for_account_asset(&operation.recipient, &operation.asset_id)
                    .is_none() =>
        {
            TRUSTLINE_STATE_EXPANSION_FEE
        }
        _ => 0,
    };
    base.saturating_add(extra)
}

pub fn minimum_asset_transaction_fee_for_ledger(
    ledger: &LedgerState,
    transaction: &SignedAssetTransaction,
) -> u64 {
    minimum_asset_transaction_fee(transaction)
        .saturating_add(asset_transaction_state_expansion_fee(ledger, transaction))
}

pub fn minimum_asset_transaction_fee_for_ledger_with_compatibility(
    ledger: &LedgerState,
    transaction: &SignedAssetTransaction,
    block_height: u64,
    compatibility: AssetExecutionRules<'_>,
) -> u64 {
    let compatibility = compatibility.without_bridge_bindings();
    if compatibility.fee_schedule_v1_active(block_height) {
        let reserve = asset_transaction_state_expansion_fee_with_compatibility(
            ledger,
            transaction,
            block_height,
            compatibility,
        );
        // Preserve the u64 quote API. Execution checks the fallible result directly.
        return asset_fee_v1(transaction, reserve).unwrap_or(u64::MAX);
    }
    minimum_asset_transaction_fee(transaction).saturating_add(
        asset_transaction_state_expansion_fee_with_compatibility(
            ledger,
            transaction,
            block_height,
            compatibility,
        ),
    )
}

pub fn effective_atomic_leg_fee(
    ledger: &LedgerState,
    tx: &SignedAtomicSwapTransaction,
    leg: &AtomicSwapLeg,
    active: bool,
) -> u64 {
    if !active {
        return minimum_atomic_swap_leg_fee_for_ledger(ledger, tx, leg);
    }
    let witness = if leg.owner == tx.unsigned.leg_0.owner {
        &tx.authorization_0
    } else {
        &tx.authorization_1
    };
    signed_fee_v1(
        serde_json::to_vec(tx),
        TxFamily::TransparentTransfer,
        &witness.algorithm_id,
        witness.everyday_approval.is_some(),
        atomic_swap_leg_state_expansion_fee(ledger, leg),
        false,
    )
    .unwrap_or(u64::MAX)
}

pub fn atomic_swap_transaction_weight_bytes(transaction: &SignedAtomicSwapTransaction) -> usize {
    transaction.tx_id_preimage_bytes().len()
}

pub fn minimum_atomic_swap_fee(transaction: &SignedAtomicSwapTransaction) -> u64 {
    let quanta =
        atomic_swap_transaction_weight_bytes(transaction).div_ceil(TRANSFER_FEE_BYTE_QUANTUM);
    let byte_fee = u64::try_from(quanta)
        .unwrap_or(u64::MAX)
        .saturating_mul(TRANSFER_FEE_PER_QUANTUM);
    MIN_TRANSFER_FEE.max(byte_fee)
}

pub fn atomic_swap_leg_state_expansion_fee(ledger: &LedgerState, leg: &AtomicSwapLeg) -> u64 {
    if leg.recipient != leg.issuer
        && ledger
            .trustline_for_account_asset(&leg.recipient, &leg.asset_id)
            .is_none()
    {
        TRUSTLINE_STATE_EXPANSION_FEE
    } else {
        0
    }
}

pub fn minimum_atomic_swap_leg_fee_for_ledger(
    ledger: &LedgerState,
    transaction: &SignedAtomicSwapTransaction,
    leg: &AtomicSwapLeg,
) -> u64 {
    let witness = if leg.owner == transaction.unsigned.leg_0.owner {
        &transaction.authorization_0
    } else {
        &transaction.authorization_1
    };
    let verification = match leg.root_authority {
        Some(postfiat_types::SwapRootAuthority::Dual { .. }) => {
            postfiat_types::root_accounts::ROOT_VERIFY_FEE
                + postfiat_types::root_accounts::approval_work(witness.everyday_approval.as_deref())
        }
        Some(postfiat_types::SwapRootAuthority::Recovery { .. }) => {
            postfiat_types::root_accounts::ROOT_VERIFY_FEE
        }
        None => successor_verification_fee(&witness.algorithm_id),
    };
    minimum_atomic_swap_fee(transaction)
        .saturating_add(verification)
        .saturating_add(atomic_swap_leg_state_expansion_fee(ledger, leg))
}

pub fn escrow_transaction_weight_bytes(transaction: &SignedEscrowTransaction) -> usize {
    transaction.tx_id_preimage_bytes().len()
}

pub fn minimum_escrow_transaction_fee(transaction: &SignedEscrowTransaction) -> u64 {
    let quanta = escrow_transaction_weight_bytes(transaction).div_ceil(TRANSFER_FEE_BYTE_QUANTUM);
    let byte_fee = u64::try_from(quanta)
        .unwrap_or(u64::MAX)
        .saturating_mul(TRANSFER_FEE_PER_QUANTUM);
    let verify_fee = transaction.unsigned.root_business.as_ref().map_or_else(
        || successor_verification_fee(&transaction.algorithm_id),
        |auth| {
            postfiat_types::root_accounts::ROOT_VERIFY_FEE
                + postfiat_types::root_accounts::approval_work(auth.everyday_approval.as_deref())
        },
    );
    MIN_TRANSFER_FEE.max(byte_fee).saturating_add(verify_fee)
}

pub fn escrow_transaction_state_expansion_fee(
    ledger: &LedgerState,
    transaction: &SignedEscrowTransaction,
) -> u64 {
    match &transaction.unsigned.operation {
        EscrowTransactionOperation::EscrowCreate(operation) => {
            let object = match transaction.account_intent() {
                Some(intent) => intent.object_id(b"postfiat.escrow.v2"),
                None => escrow_id(
                    &transaction.unsigned.chain_id,
                    &operation.owner,
                    transaction.unsigned.sequence,
                ),
            };
            let Ok(escrow_id) = object else {
                return 0;
            };
            if ledger.escrow(&escrow_id).is_none() {
                ESCROW_STATE_EXPANSION_FEE
            } else {
                0
            }
        }
        _ => 0,
    }
}

pub fn minimum_escrow_transaction_fee_for_ledger(
    ledger: &LedgerState,
    transaction: &SignedEscrowTransaction,
) -> u64 {
    minimum_escrow_transaction_fee(transaction)
        .saturating_add(escrow_transaction_state_expansion_fee(ledger, transaction))
}

pub fn nft_transaction_weight_bytes(transaction: &SignedNftTransaction) -> usize {
    transaction.tx_id_preimage_bytes().len()
}

pub fn minimum_nft_transaction_fee(transaction: &SignedNftTransaction) -> u64 {
    let quanta = nft_transaction_weight_bytes(transaction).div_ceil(TRANSFER_FEE_BYTE_QUANTUM);
    let byte_fee = u64::try_from(quanta)
        .unwrap_or(u64::MAX)
        .saturating_mul(TRANSFER_FEE_PER_QUANTUM);
    let verify_fee = transaction.unsigned.root_business.as_ref().map_or_else(
        || successor_verification_fee(&transaction.algorithm_id),
        |auth| {
            postfiat_types::root_accounts::ROOT_VERIFY_FEE
                + postfiat_types::root_accounts::approval_work(auth.everyday_approval.as_deref())
        },
    );
    MIN_TRANSFER_FEE.max(byte_fee).saturating_add(verify_fee)
}

pub fn nft_transaction_state_expansion_fee(
    ledger: &LedgerState,
    transaction: &SignedNftTransaction,
) -> u64 {
    match &transaction.unsigned.operation {
        NftTransactionOperation::NftOffer(op)
            if matches!(op.action, postfiat_types::NftOfferAction::Create { .. }) =>
        {
            NFT_STATE_EXPANSION_FEE
        }
        NftTransactionOperation::NftMint(operation) => {
            let nft_id = match nft_id(
                &transaction.unsigned.chain_id,
                &operation.issuer,
                &operation.collection_id,
                operation.serial,
            ) {
                Ok(nft_id) => nft_id,
                Err(_) => return 0,
            };
            if ledger.nft(&nft_id).is_none() {
                NFT_STATE_EXPANSION_FEE
            } else {
                0
            }
        }
        _ => 0,
    }
}

pub fn minimum_nft_transaction_fee_for_ledger(
    ledger: &LedgerState,
    transaction: &SignedNftTransaction,
) -> u64 {
    minimum_nft_transaction_fee(transaction)
        .saturating_add(nft_transaction_state_expansion_fee(ledger, transaction))
}

pub fn offer_transaction_weight_bytes(transaction: &SignedOfferTransaction) -> usize {
    transaction.tx_id_preimage_bytes().len()
}

pub fn minimum_offer_transaction_fee(transaction: &SignedOfferTransaction) -> u64 {
    let quanta = offer_transaction_weight_bytes(transaction).div_ceil(TRANSFER_FEE_BYTE_QUANTUM);
    let byte_fee = u64::try_from(quanta)
        .unwrap_or(u64::MAX)
        .saturating_mul(TRANSFER_FEE_PER_QUANTUM);
    let verify_fee = transaction.unsigned.root_business.as_ref().map_or_else(
        || successor_verification_fee(&transaction.algorithm_id),
        |auth| {
            postfiat_types::root_accounts::ROOT_VERIFY_FEE
                + postfiat_types::root_accounts::approval_work(auth.everyday_approval.as_deref())
        },
    );
    MIN_TRANSFER_FEE.max(byte_fee).saturating_add(verify_fee)
}

pub struct OfferFeeEstimate {
    pub state_expansion_fee: u64,
    pub estimated_cross_count: usize,
    pub will_create_residual_offer: bool,
    pub match_fee: u64,
    pub minimum_fee: u64,
}

#[derive(Debug, Clone, Copy, Default)]
struct DexMatchRules {
    fill_budget: bool,
    limit_price: bool,
    grid: Option<postfiat_types::DexGrid>,
}

impl DexMatchRules {
    fn at(genesis: &Genesis, compatibility: AssetExecutionRules<'_>, height: u64) -> Self {
        let active = |activation: Option<u64>| activation.is_some_and(|h| h > 0 && height >= h);
        Self {
            fill_budget: active(compatibility.dex_fill_budget_v1_activation_height(genesis)),
            limit_price: active(compatibility.dex_limit_price_v1_activation_height),
            grid: None,
        }
    }
}

impl AssetExecutionRules<'_> {
    fn offer_grid(
        &self,
        op: &OfferCreateOperation,
        height: u64,
    ) -> Option<postfiat_types::DexGrid> {
        self.bridge_governance?
            .dex_grid(&op.taker_gets_asset_id, &op.taker_pays_asset_id, height)
    }

    pub fn validate_offer_grid(
        &self,
        operation: &OfferTransactionOperation,
        height: u64,
    ) -> Result<(), (&'static str, String)> {
        if let OfferTransactionOperation::OfferCreate(op) = operation {
            if let Some(grid) = self.offer_grid(op, height) {
                signed_grid_units(grid, op)?;
            }
        }
        Ok(())
    }
}

fn signed_grid_units(
    grid: postfiat_types::DexGrid,
    op: &OfferCreateOperation,
) -> Result<(u64, u64), (&'static str, String)> {
    grid.units(
        op.taker_gets_asset_id < op.taker_pays_asset_id,
        op.taker_gets_amount,
        op.taker_pays_amount,
    )
    .map_err(|code| {
        (
            code,
            "offer must use whole base lots and exact quote ticks per lot".into(),
        )
    })
}

fn offer_creation_id(
    transaction: &SignedOfferTransaction,
    operation: &OfferCreateOperation,
    intent: Option<&postfiat_types::root_accounts::AccountIntent>,
) -> Result<String, String> {
    match intent {
        Some(intent) => intent.object_id(b"postfiat.offer.v2"),
        None => offer_id(
            &transaction.unsigned.chain_id,
            &operation.owner,
            transaction.unsigned.sequence,
        ),
    }
}

pub fn offer_fee_estimate_with_compatibility(
    genesis: &Genesis,
    ledger: &LedgerState,
    transaction: &SignedOfferTransaction,
    block_height: u64,
    compatibility: AssetExecutionRules<'_>,
) -> OfferFeeEstimate {
    let mut rules = DexMatchRules::at(genesis, compatibility, block_height);
    if let OfferTransactionOperation::OfferCreate(op) = &transaction.unsigned.operation {
        rules.grid = compatibility.offer_grid(op, block_height);
    }
    let v1 = compatibility.fee_schedule_v1_for_genesis(genesis, block_height);
    let mut estimate = offer_fee_estimate(
        ledger,
        transaction,
        block_height,
        rules,
        v1.then_some(&compatibility),
    );
    if v1 {
        // Keep the planner’s cross-cost estimate. The v1 floor only prices creation.
        estimate.minimum_fee = signed_fee_v1(
            serde_json::to_vec(transaction),
            TxFamily::TransparentTransfer,
            &transaction.algorithm_id,
            transaction
                .unsigned
                .root_business
                .as_ref()
                .is_some_and(|a| a.everyday_approval.is_some()),
            estimate.state_expansion_fee,
            false,
        )
        .unwrap_or(u64::MAX);
    }
    estimate
}

fn offer_fee_estimate(
    ledger: &LedgerState,
    transaction: &SignedOfferTransaction,
    block_height: u64,
    rules: DexMatchRules,
    v1_rules: Option<&AssetExecutionRules<'_>>,
) -> OfferFeeEstimate {
    let (estimated_cross_count, will_create_residual_offer, state_expansion_fee) =
        match &transaction.unsigned.operation {
            OfferTransactionOperation::OfferCreate(operation) => {
                // Historical quotes used every maker and the sequence-based offer ID.
                let gate = v1_rules.is_some_and(|rules| rules.asset_gate_v1_active(block_height));
                let (cross_count, residual) =
                    plan_offer_matches(ledger, operation, block_height, gate, rules)
                        .map(|(plan, _)| (plan.fills.len(), offer_create_has_residual(&plan)))
                        .unwrap_or((0, true));
                let intent = v1_rules.and_then(|_| transaction.account_intent());
                let expansion_fee = if residual
                    && offer_creation_id(transaction, operation, intent.as_ref())
                        .is_ok_and(|id| ledger.offer(&id).is_none())
                {
                    OFFER_STATE_EXPANSION_FEE
                } else {
                    0
                };
                (cross_count, residual, expansion_fee)
            }
            _ => (0, false, 0),
        };
    let match_fee = (estimated_cross_count as u64).saturating_mul(OFFER_MATCH_CROSS_FEE);
    OfferFeeEstimate {
        estimated_cross_count,
        will_create_residual_offer,
        match_fee,
        state_expansion_fee,
        minimum_fee: minimum_offer_transaction_fee(transaction)
            .saturating_add(state_expansion_fee)
            .saturating_add(match_fee),
    }
}

/// Legacy fee planning for callers without chain activation information.
pub fn offer_transaction_state_expansion_fee(
    ledger: &LedgerState,
    transaction: &SignedOfferTransaction,
    block_height: u64,
) -> u64 {
    offer_fee_estimate(
        ledger,
        transaction,
        block_height,
        DexMatchRules::default(),
        None,
    )
    .state_expansion_fee
}

/// Legacy fee planning for callers without chain activation information.
pub fn offer_transaction_estimated_cross_count(
    ledger: &LedgerState,
    transaction: &SignedOfferTransaction,
    block_height: u64,
) -> usize {
    offer_fee_estimate(
        ledger,
        transaction,
        block_height,
        DexMatchRules::default(),
        None,
    )
    .estimated_cross_count
}

/// Legacy fee planning for callers without chain activation information.
pub fn offer_transaction_will_create_residual_offer(
    ledger: &LedgerState,
    transaction: &SignedOfferTransaction,
    block_height: u64,
) -> bool {
    offer_fee_estimate(
        ledger,
        transaction,
        block_height,
        DexMatchRules::default(),
        None,
    )
    .will_create_residual_offer
}

/// Legacy fee planning for callers without chain activation information.
pub fn offer_transaction_match_fee(
    ledger: &LedgerState,
    transaction: &SignedOfferTransaction,
    block_height: u64,
) -> u64 {
    offer_fee_estimate(
        ledger,
        transaction,
        block_height,
        DexMatchRules::default(),
        None,
    )
    .match_fee
}

/// Legacy fee planning for callers without chain activation information.
pub fn minimum_offer_transaction_fee_for_ledger(
    ledger: &LedgerState,
    transaction: &SignedOfferTransaction,
    block_height: u64,
) -> u64 {
    offer_fee_estimate(
        ledger,
        transaction,
        block_height,
        DexMatchRules::default(),
        None,
    )
    .minimum_fee
}

fn offer_maker_is_eligible_at_height(
    ledger: &LedgerState,
    offer: &Offer,
    block_height: u64,
) -> bool {
    if offer_is_expired(offer, block_height) {
        return false;
    }
    if offer.taker_gets_asset_id != NATIVE_PFT_ESCROW_ASSET_ID {
        let Some(asset) = ledger.asset_definition(&offer.taker_gets_asset_id) else {
            return false;
        };
        if !matches!(
            asset_gate(
                ledger,
                asset,
                Some(&offer.owner),
                None,
                AssetMovementOpKind::OfferFill,
                block_height,
            ),
            AssetGateOutcome::Allow
        ) {
            return false;
        }
    }
    if offer.taker_pays_asset_id != NATIVE_PFT_ESCROW_ASSET_ID {
        let Some(asset) = ledger.asset_definition(&offer.taker_pays_asset_id) else {
            return false;
        };
        if !matches!(
            asset_gate(
                ledger,
                asset,
                None,
                Some(&offer.owner),
                AssetMovementOpKind::OfferFill,
                block_height,
            ),
            AssetGateOutcome::Allow
        ) {
            return false;
        }
    }
    true
}

fn cancel_offer_and_refund_gated(
    ledger: &mut LedgerState,
    offer_index: usize,
    block_height: u64,
) -> Result<(), (&'static str, String)> {
    let offer = ledger.offers[offer_index].clone();
    if offer.taker_gets_amount_remaining > 0 {
        if offer.taker_gets_asset_id == NATIVE_PFT_ESCROW_ASSET_ID {
            refund_offer_sell_side(
                ledger,
                &offer.owner,
                &offer.taker_gets_asset_id,
                offer.taker_gets_amount_remaining,
                Some(&offer.offer_id),
            )?;
        } else {
            let asset = ledger
                .asset_definition(&offer.taker_gets_asset_id)
                .cloned()
                .ok_or_else(|| {
                    (
                        "missing_asset",
                        format!("asset `{}` does not exist", offer.taker_gets_asset_id),
                    )
                })?;
            let _ = asset_gate(
                ledger,
                &asset,
                Some(&offer.owner),
                Some(&offer.owner),
                AssetMovementOpKind::OfferCancelRefund,
                block_height,
            );
            let owner_index = issued_asset_credit_recipient_line_index_gated(
                ledger,
                &asset,
                &offer.owner,
                offer.taker_gets_amount_remaining,
                "offer cancel refund",
            )?;
            let owner_after = ledger.trustlines[owner_index]
                .balance
                .checked_add(offer.taker_gets_amount_remaining)
                .ok_or_else(|| {
                    (
                        "issued_balance_overflow",
                        "offer issued-asset refund would overflow".to_string(),
                    )
                })?;
            let reserved_after_cancel = issued_asset_reserved_total_for_account(
                ledger,
                &offer.owner,
                &offer.taker_gets_asset_id,
                None,
                Some(&offer.offer_id),
            )?;
            let required_limit =
                owner_after
                    .checked_add(reserved_after_cancel)
                    .ok_or_else(|| {
                        (
                            "issued_balance_overflow",
                            "offer issued-asset refund reservations would overflow".to_string(),
                        )
                    })?;
            apply_prepared_issued_asset_credit(ledger, owner_index, owner_after, required_limit);
        }
    }
    refund_offer_reserve(ledger, &offer.owner, offer.reserve_paid)?;
    let offer_mut = &mut ledger.offers[offer_index];
    offer_mut.taker_gets_amount_remaining = 0;
    offer_mut.taker_pays_amount_remaining = 0;
    offer_mut.state = OFFER_STATE_CANCELED.to_string();
    offer_mut.reserve_paid = 0;
    Ok(())
}

fn apply_offer_operation(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedOfferTransaction,
    block_height: u64,
    compatibility: AssetExecutionRules<'_>,
) -> Result<OfferApplyOutcome, (&'static str, String)> {
    let gate_active = compatibility.asset_gate_v1_active(block_height);
    match &transaction.unsigned.operation {
        OfferTransactionOperation::OfferCreate(operation) => {
            if transaction.unsigned.transaction_kind != OFFER_CREATE_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "offer_create transaction kind mismatch".to_string(),
                ));
            }
            if operation.expiration_height != 0 && operation.expiration_height <= block_height {
                return Err((
                    "offer_expired",
                    "offer expiration_height must be greater than current block height".to_string(),
                ));
            }
            let intent = transaction.account_intent();
            let offer_id = offer_creation_id(transaction, operation, intent.as_ref())
                .map_err(|error| ("bad_offer_id", error))?;
            if ledger.offer(&offer_id).is_some() {
                return Err((
                    "duplicate_offer",
                    format!("offer `{offer_id}` already exists"),
                ));
            }
            if gate_active {
                if operation.taker_gets_asset_id != NATIVE_PFT_ESCROW_ASSET_ID {
                    let sell_asset = ledger
                        .asset_definition(&operation.taker_gets_asset_id)
                        .cloned()
                        .ok_or_else(|| {
                            (
                                "missing_asset",
                                format!("asset `{}` does not exist", operation.taker_gets_asset_id),
                            )
                        })?;
                    match asset_gate(
                        ledger,
                        &sell_asset,
                        Some(&operation.owner),
                        None,
                        AssetMovementOpKind::OfferCreate,
                        block_height,
                    ) {
                        AssetGateOutcome::Allow => {}
                        AssetGateOutcome::AllowReturnOnly => {
                            return Err((
                                "asset_gate_sender_ineligible",
                                "offer_create is not a return-only exit".to_string(),
                            ));
                        }
                        AssetGateOutcome::RouteToHold { reason_code } => {
                            return Err((
                                reason_code,
                                "offer_create sell-side rejected by asset_gate".to_string(),
                            ));
                        }
                        AssetGateOutcome::Reject { code, message } => return Err((code, message)),
                    }
                }
                if operation.taker_pays_asset_id != NATIVE_PFT_ESCROW_ASSET_ID {
                    let buy_asset = ledger
                        .asset_definition(&operation.taker_pays_asset_id)
                        .cloned()
                        .ok_or_else(|| {
                            (
                                "missing_asset",
                                format!("asset `{}` does not exist", operation.taker_pays_asset_id),
                            )
                        })?;
                    match asset_gate(
                        ledger,
                        &buy_asset,
                        None,
                        Some(&operation.owner),
                        AssetMovementOpKind::OfferCreate,
                        block_height,
                    ) {
                        AssetGateOutcome::Allow => {}
                        AssetGateOutcome::AllowReturnOnly => {
                            return Err((
                                "asset_gate_recipient_ineligible",
                                "offer_create is not a return-only exit".to_string(),
                            ));
                        }
                        AssetGateOutcome::RouteToHold { reason_code } => {
                            return Err((
                                reason_code,
                                "offer_create buy-side rejected by asset_gate".to_string(),
                            ));
                        }
                        AssetGateOutcome::Reject { code, message } => return Err((code, message)),
                    }
                }
            }
            ensure_offer_asset_participation(
                ledger,
                &operation.owner,
                &operation.taker_gets_asset_id,
                true,
            )?;
            ensure_offer_asset_participation(
                ledger,
                &operation.owner,
                &operation.taker_pays_asset_id,
                false,
            )?;
            if operation.taker_pays_asset_id != NATIVE_PFT_ESCROW_ASSET_ID {
                ensure_issued_offer_receive_capacity(
                    ledger,
                    &operation.owner,
                    &operation.taker_pays_asset_id,
                    operation.taker_pays_amount,
                    None,
                )?;
            }

            lock_offer_sell_side(
                ledger,
                &operation.owner,
                &operation.taker_gets_asset_id,
                operation.taker_gets_amount,
            )?;

            let (plan, ineligible_to_cancel) = plan_offer_matches(
                ledger,
                operation,
                block_height,
                gate_active,
                DexMatchRules {
                    grid: compatibility.offer_grid(operation, block_height),
                    ..DexMatchRules::at(genesis, compatibility, block_height)
                },
            )?;
            // Inline DEX anti-poisoning: cancel & refund skipped ineligible makers inline so
            // cancellations persist even on partial fills or resting book!
            for maker_idx in ineligible_to_cancel {
                cancel_offer_and_refund_gated(ledger, maker_idx, block_height)?;
            }
            let fills = apply_offer_fills(ledger, operation, &plan)?;
            refund_offer_sell_side(
                ledger,
                &operation.owner,
                &operation.taker_gets_asset_id,
                plan.taker_sell_refund,
                None,
            )?;
            if offer_create_has_residual(&plan) {
                lock_offer_reserve(ledger, &operation.owner, OFFER_OBJECT_RESERVE)?;
                let mut offer = Offer::new(
                    &genesis.chain_id,
                    operation.owner.clone(),
                    transaction.unsigned.sequence,
                    operation.taker_gets_asset_id.clone(),
                    plan.taker_gets_remaining,
                    operation.taker_pays_asset_id.clone(),
                    plan.taker_pays_remaining,
                    block_height,
                    operation.expiration_height,
                )
                .map_err(|error| ("bad_offer", error))?;
                offer.creation_intent = intent;
                offer.offer_id.clone_from(&offer_id);
                offer.original_taker_gets_amount = operation.taker_gets_amount;
                offer.original_taker_pays_amount = operation.taker_pays_amount;
                offer.reserve_paid = OFFER_OBJECT_RESERVE;
                ledger.offers.push(offer);
                if gate_active && operation.taker_gets_asset_id != NATIVE_PFT_ESCROW_ASSET_ID {
                    auto_prune_empty_implicit_trustline(
                        ledger,
                        &operation.owner,
                        &operation.taker_gets_asset_id,
                    )?;
                }
                Ok(OfferApplyOutcome {
                    receipt_code: if fills.is_empty() {
                        "accepted"
                    } else {
                        "partially_filled"
                    },
                    offer_id: Some(offer_id),
                    fills,
                })
            } else {
                if gate_active && operation.taker_gets_asset_id != NATIVE_PFT_ESCROW_ASSET_ID {
                    auto_prune_empty_implicit_trustline(
                        ledger,
                        &operation.owner,
                        &operation.taker_gets_asset_id,
                    )?;
                }
                Ok(OfferApplyOutcome {
                    receipt_code: if fills.is_empty() {
                        "accepted"
                    } else {
                        "filled"
                    },
                    offer_id: None,
                    fills,
                })
            }
        }
        OfferTransactionOperation::OfferCancel(operation) => {
            if transaction.unsigned.transaction_kind != OFFER_CANCEL_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "offer_cancel transaction kind mismatch".to_string(),
                ));
            }
            let offer_index = offer_index(ledger, &operation.offer_id).ok_or_else(|| {
                (
                    "missing_offer",
                    format!("offer `{}` does not exist", operation.offer_id),
                )
            })?;
            let offer = ledger.offers[offer_index].clone();
            if offer.owner != operation.owner {
                return Err((
                    "offer_owner_mismatch",
                    "offer_cancel owner does not match offer".to_string(),
                ));
            }
            if offer.state != OFFER_STATE_OPEN {
                return Err(("offer_not_open", "offer is not open for cancel".to_string()));
            }
            if gate_active {
                cancel_offer_and_refund_gated(ledger, offer_index, block_height)?;
            } else {
                refund_offer_sell_side(
                    ledger,
                    &offer.owner,
                    &offer.taker_gets_asset_id,
                    offer.taker_gets_amount_remaining,
                    Some(&offer.offer_id),
                )?;
                refund_offer_reserve(ledger, &offer.owner, offer.reserve_paid)?;
                let offer = &mut ledger.offers[offer_index];
                offer.state = OFFER_STATE_CANCELED.to_string();
                offer.reserve_paid = 0;
            }
            Ok(OfferApplyOutcome {
                receipt_code: "accepted",
                offer_id: Some(operation.offer_id.clone()),
                fills: Vec::new(),
            })
        }
        OfferTransactionOperation::OfferPruneIneligible(operation) => {
            if transaction.unsigned.transaction_kind
                != postfiat_types::OFFER_PRUNE_INELIGIBLE_TRANSACTION_KIND
            {
                return Err((
                    "wrong_transaction_kind",
                    "offer_prune_ineligible transaction kind mismatch".to_string(),
                ));
            }
            if !gate_active {
                return Err((
                    "asset_gate_not_active",
                    format!("offer_prune_ineligible is not active at block height {block_height}"),
                ));
            }
            if operation.offer_ids.is_empty()
                || operation.offer_ids.len() > postfiat_types::MAX_OFFER_PRUNE_BATCH
            {
                return Err((
                    "offer_prune_batch_limit_exceeded",
                    format!(
                        "offer_prune_ineligible requires 1..={} offer IDs",
                        postfiat_types::MAX_OFFER_PRUNE_BATCH
                    ),
                ));
            }
            let mut indices = Vec::with_capacity(operation.offer_ids.len());
            for offer_id in &operation.offer_ids {
                let idx = offer_index(ledger, offer_id).ok_or_else(|| {
                    (
                        "missing_offer",
                        format!("offer `{offer_id}` does not exist"),
                    )
                })?;
                let offer = &ledger.offers[idx];
                if offer.state != OFFER_STATE_OPEN {
                    return Err((
                        "offer_not_open",
                        format!("offer `{offer_id}` is not open for pruning"),
                    ));
                }
                if offer_maker_is_eligible_at_height(ledger, offer, block_height) {
                    return Err((
                        "offer_still_eligible",
                        format!("offer `{offer_id}` is still eligible and unexpired"),
                    ));
                }
                indices.push(idx);
            }
            for idx in indices {
                cancel_offer_and_refund_gated(ledger, idx, block_height)?;
            }
            Ok(OfferApplyOutcome {
                receipt_code: "accepted",
                offer_id: operation.offer_ids.first().cloned(),
                fills: Vec::new(),
            })
        }
    }
}

fn plan_offer_matches(
    ledger: &LedgerState,
    operation: &OfferCreateOperation,
    block_height: u64,
    gate_active: bool,
    rules: DexMatchRules,
) -> Result<(OfferMatchPlan, Vec<usize>), (&'static str, String)> {
    use postfiat_types::MAX_DEX_OFFER_SCAN_PER_TRANSACTION as SCAN_LIMIT;

    let signed_units = rules
        .grid
        .map(|grid| signed_grid_units(grid, operation))
        .transpose()?;
    let protect_limit = rules.limit_price || rules.grid.is_some();
    // Ascending exact prices make the first non-crossable quote a hard stop.
    // Exclude unsafe legacy residuals before consuming the historical window.
    let candidates = ledger
        .offers
        .book(
            &operation.taker_pays_asset_id,
            &operation.taker_gets_asset_id,
            block_height,
        )
        .take_while(|&slot| offer_is_crossable_at_taker_limit(&ledger.offers[slot], operation))
        .filter_map(|slot| {
            let maker = &ledger.offers[slot];
            if protect_limit && !offer_respects_maker_limit(maker) {
                return None;
            }
            let units = match rules.grid {
                Some(grid) => Some(
                    grid.units(
                        maker.taker_gets_asset_id < maker.taker_pays_asset_id,
                        maker.taker_gets_amount_remaining,
                        maker.taker_pays_amount_remaining,
                    )
                    .ok()?,
                ),
                None => None,
            };
            Some((slot, units))
        })
        .take(SCAN_LIMIT);

    let mut taker_gets_remaining = operation.taker_gets_amount;
    let mut taker_pays_remaining = operation.taker_pays_amount;
    let mut fills = Vec::new();
    let mut ineligible_to_cancel = Vec::new();
    // Before activation each eligible candidate consumes one cross, even on an integer skip.
    let mut eligible_candidates = 0;
    for (offer_index, units) in candidates {
        let crosses = if rules.fill_budget {
            fills.len()
        } else {
            eligible_candidates
        };
        if taker_gets_remaining == 0
            || taker_pays_remaining == 0
            || crosses >= MAX_DEX_CROSSES_PER_TRANSACTION
        {
            break;
        }
        let offer = &ledger.offers[offer_index];
        if gate_active && !offer_maker_is_eligible_at_height(ledger, offer, block_height) {
            if ineligible_to_cancel.len()
                >= postfiat_types::MAX_DEX_INELIGIBLE_SKIPS_PER_TRANSACTION
            {
                break;
            }
            ineligible_to_cancel.push(offer_index);
            continue;
        }
        eligible_candidates += 1;
        let Some((maker_sends_amount, taker_sends_amount)) =
            integer_offer_fill_amounts(offer, taker_gets_remaining, taker_pays_remaining, units)
        else {
            continue;
        };
        taker_gets_remaining = taker_gets_remaining
            .checked_sub(taker_sends_amount)
            .ok_or_else(|| {
                (
                    "offer_fill_underflow",
                    "taker send-side remaining underflowed".to_string(),
                )
            })?;
        taker_pays_remaining = taker_pays_remaining
            .checked_sub(maker_sends_amount)
            .ok_or_else(|| {
                (
                    "offer_fill_underflow",
                    "taker receive-side remaining underflowed".to_string(),
                )
            })?;
        fills.push(OfferFillPlan {
            maker_offer_index: offer_index,
            maker_sends_amount,
            taker_sends_amount,
        });
    }

    // Keep the full budget during crossing. Only the final standing inventory
    // is capped, rounding down in the owner's favor. Both operands are u64
    // and the unmet target never exceeds the submitted target.
    let resting_sell = if let Some((sell, buy)) = signed_units {
        // Rest only whole lots at the signed rate. Sub-lot inventory and
        // price improvement go back to the owner, never into a worse quote.
        let lots = (taker_gets_remaining / sell).min(taker_pays_remaining / buy);
        taker_pays_remaining = lots * buy;
        lots * sell
    } else if taker_pays_remaining == 0 {
        0
    } else if rules.limit_price && !fills.is_empty() {
        let cap = u128::from(taker_pays_remaining) * u128::from(operation.taker_gets_amount)
            / u128::from(operation.taker_pays_amount);
        taker_gets_remaining.min(cap as u64)
    } else {
        taker_gets_remaining
    };
    Ok((
        OfferMatchPlan {
            fills,
            taker_gets_remaining: resting_sell,
            taker_pays_remaining,
            taker_sell_refund: taker_gets_remaining - resting_sell,
        },
        ineligible_to_cancel,
    ))
}

fn offer_create_has_residual(plan: &OfferMatchPlan) -> bool {
    plan.taker_gets_remaining > 0 && plan.taker_pays_remaining > 0
}

fn apply_offer_fills(
    ledger: &mut LedgerState,
    operation: &OfferCreateOperation,
    plan: &OfferMatchPlan,
) -> Result<Vec<OfferFillReceipt>, (&'static str, String)> {
    let mut receipts = Vec::new();
    for (fill_index, fill) in plan.fills.iter().enumerate() {
        let maker = ledger
            .offers
            .get(fill.maker_offer_index)
            .cloned()
            .ok_or_else(|| {
                (
                    "missing_offer",
                    "planned maker offer no longer exists".to_string(),
                )
            })?;
        if maker.state != OFFER_STATE_OPEN {
            return Err((
                "offer_not_open",
                "planned maker offer is not open".to_string(),
            ));
        }
        let maker_offer_id = maker.offer_id.clone();
        {
            let maker_offer = ledger
                .offers
                .get_mut(fill.maker_offer_index)
                .ok_or_else(|| {
                    (
                        "missing_offer",
                        "planned maker offer no longer exists".to_string(),
                    )
                })?;
            maker_offer.taker_gets_amount_remaining = maker_offer
                .taker_gets_amount_remaining
                .checked_sub(fill.maker_sends_amount)
                .ok_or_else(|| {
                    (
                        "offer_fill_underflow",
                        "maker send-side remaining underflowed".to_string(),
                    )
                })?;
            maker_offer.taker_pays_amount_remaining = maker_offer
                .taker_pays_amount_remaining
                .checked_sub(fill.taker_sends_amount)
                .ok_or_else(|| {
                    (
                        "offer_fill_underflow",
                        "maker receive-side remaining underflowed".to_string(),
                    )
                })?;
            if maker_offer.taker_gets_amount_remaining == 0
                || maker_offer.taker_pays_amount_remaining == 0
            {
                maker_offer.taker_gets_amount_remaining = 0;
                maker_offer.taker_pays_amount_remaining = 0;
                maker_offer.state = OFFER_STATE_FILLED.to_string();
            }
        }

        b23_facility_transfer_offer_inventory(
            ledger,
            &maker.taker_gets_asset_id,
            &maker.owner,
            &operation.owner,
            fill.maker_sends_amount,
        )?;
        b23_facility_transfer_offer_inventory(
            ledger,
            &maker.taker_pays_asset_id,
            &operation.owner,
            &maker.owner,
            fill.taker_sends_amount,
        )?;
        credit_offer_received_asset(
            ledger,
            &operation.owner,
            &maker.taker_gets_asset_id,
            fill.maker_sends_amount,
        )?;
        credit_offer_received_asset(
            ledger,
            &maker.owner,
            &maker.taker_pays_asset_id,
            fill.taker_sends_amount,
        )?;

        let maker_offer = ledger
            .offers
            .get(fill.maker_offer_index)
            .cloned()
            .ok_or_else(|| {
                (
                    "missing_offer",
                    "planned maker offer no longer exists".to_string(),
                )
            })?;
        let terminal_maker_state = if maker_offer.state == OFFER_STATE_FILLED {
            refund_offer_reserve(ledger, &maker_offer.owner, maker_offer.reserve_paid)?;
            let maker_offer = ledger
                .offers
                .get_mut(fill.maker_offer_index)
                .ok_or_else(|| {
                    (
                        "missing_offer",
                        "planned maker offer no longer exists".to_string(),
                    )
                })?;
            maker_offer.reserve_paid = 0;
            Some(OFFER_STATE_FILLED.to_string())
        } else {
            None
        };
        let maker_offer = ledger.offers.get(fill.maker_offer_index).ok_or_else(|| {
            (
                "missing_offer",
                "planned maker offer no longer exists".to_string(),
            )
        })?;
        receipts.push(OfferFillReceipt {
            fill_index: u64::try_from(fill_index).unwrap_or(u64::MAX),
            maker_offer_id,
            maker_owner: maker.owner,
            taker: operation.owner.clone(),
            maker_sends_asset_id: maker.taker_gets_asset_id,
            maker_sends_amount: fill.maker_sends_amount,
            taker_sends_asset_id: maker.taker_pays_asset_id,
            taker_sends_amount: fill.taker_sends_amount,
            maker_taker_gets_remaining: maker_offer.taker_gets_amount_remaining,
            maker_taker_pays_remaining: maker_offer.taker_pays_amount_remaining,
            terminal_maker_state,
        });
    }
    Ok(receipts)
}

fn offer_is_expired(offer: &Offer, block_height: u64) -> bool {
    offer.expiration_height != 0 && offer.expiration_height <= block_height
}

fn offer_respects_maker_limit(offer: &Offer) -> bool {
    u128::from(offer.taker_gets_amount_remaining) * u128::from(offer.original_taker_pays_amount)
        <= u128::from(offer.taker_pays_amount_remaining)
            * u128::from(offer.original_taker_gets_amount)
}

fn offer_is_crossable_at_taker_limit(offer: &Offer, operation: &OfferCreateOperation) -> bool {
    u128::from(offer.taker_pays_amount_remaining)
        .saturating_mul(u128::from(operation.taker_pays_amount))
        <= u128::from(operation.taker_gets_amount)
            .saturating_mul(u128::from(offer.taker_gets_amount_remaining))
}

fn integer_offer_fill_amounts(
    offer: &Offer,
    taker_gets_remaining: u64,
    taker_pays_remaining: u64,
    grid_units: Option<(u64, u64)>,
) -> Option<(u64, u64)> {
    let (unit_gets, unit_pays) = if let Some(units) = grid_units {
        units
    } else {
        let gets = offer.taker_gets_amount_remaining;
        let pays = offer.taker_pays_amount_remaining;
        let divisor = gcd_u64(gets, pays);
        (gets.checked_div(divisor)?, pays.checked_div(divisor)?)
    };
    if unit_gets == 0 || unit_pays == 0 {
        return None;
    }
    let units = (offer.taker_gets_amount_remaining / unit_gets)
        .min(offer.taker_pays_amount_remaining / unit_pays)
        .min(taker_pays_remaining / unit_gets)
        .min(taker_gets_remaining / unit_pays);
    if units == 0 {
        return None;
    }
    Some((units.checked_mul(unit_gets)?, units.checked_mul(unit_pays)?))
}

fn gcd_u64(mut left: u64, mut right: u64) -> u64 {
    while right != 0 {
        let remainder = left % right;
        left = right;
        right = remainder;
    }
    left
}
