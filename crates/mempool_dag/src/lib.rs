use postfiat_crypto_provider::hash_hex;
use postfiat_types::{
    FastLanePrimaryOperationV1, SignedAssetTransaction, SignedAtomicSwapTransaction,
    SignedEscrowTransaction, SignedNftTransaction, SignedOfferTransaction, SignedPaymentV2,
    SignedTransfer, TransactionBatch,
};
use serde::{Deserialize, Serialize};

pub const CRATE_PURPOSE: &str = "DAG batch dissemination and payload availability";
pub const MAX_BATCH_PAYLOAD_BYTES: usize = 1024 * 1024;
pub const MAX_BATCH_TRANSACTIONS: usize = 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchReference {
    pub batch_id: String,
    pub payload_hash: String,
    pub transaction_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MempoolBatchDomain {
    pub root_accounts: bool,
    pub account_verification_units: Option<std::num::NonZeroU32>,
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    /// The genesis sets `fastpay_compact_recovery_activation_height` on the
    /// root-key profile. Without it a batch carrying a compact FastPay filing
    /// (tags 9 and 10) is refused, as before the compact form existed; with
    /// it, the height rule is applied at execution (a batch has no height).
    pub fastpay_compact_filings: bool,
}

impl MempoolBatchDomain {
    fn account_schemes(
        &self,
        root_control: bool,
    ) -> Result<postfiat_crypto_provider::AllowedSchemes, AvailabilityError> {
        if !self.root_accounts {
            if root_control {
                return Err(AvailabilityError::new("root controls require root genesis"));
            }
            return Ok(postfiat_crypto_provider::AllowedSchemes::default());
        }
        let scheme = if root_control {
            postfiat_types::root_accounts::ROOT
        } else {
            postfiat_types::root_accounts::EVERYDAY
        };
        let successors: &[_] =
            if !root_control && postfiat_types::root_accounts::SUCCESSOR.is_built() {
                &[postfiat_types::root_accounts::SUCCESSOR]
            } else {
                &[]
            };
        postfiat_crypto_provider::AllowedSchemes::new(scheme, successors)
            .map_err(|error| AvailabilityError::new(error.to_string()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableTransactionBatch {
    pub reference: BatchReference,
    pub batch: TransactionBatch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailabilityError {
    message: String,
}

impl AvailabilityError {
    const REGULAR_BYTES: &'static str = "batch exceeds regular account byte budget";

    pub fn exceeds_regular_bytes(&self) -> bool {
        self.message == Self::REGULAR_BYTES
    }

    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for AvailabilityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AvailabilityError {}

pub fn build_transaction_batch(
    domain: &MempoolBatchDomain,
    transactions: Vec<SignedTransfer>,
) -> Result<AvailableTransactionBatch, AvailabilityError> {
    let reference = reference_for_transactions(domain, &transactions)?;
    let batch = TransactionBatch::new(reference.batch_id.clone(), transactions);
    check_account_budget(domain, &batch)?;
    Ok(AvailableTransactionBatch { reference, batch })
}

pub fn build_mixed_transaction_batch(
    domain: &MempoolBatchDomain,
    transactions: Vec<SignedTransfer>,
    payments_v2: Vec<SignedPaymentV2>,
) -> Result<AvailableTransactionBatch, AvailabilityError> {
    if payments_v2.is_empty() {
        return build_transaction_batch(domain, transactions);
    }
    let reference = reference_for_mixed_transactions(domain, &transactions, &payments_v2)?;
    let batch = TransactionBatch::new_with_payments_v2(
        reference.batch_id.clone(),
        transactions,
        payments_v2,
    );
    check_account_budget(domain, &batch)?;
    Ok(AvailableTransactionBatch { reference, batch })
}

pub fn build_mixed_transaction_batch_with_assets(
    domain: &MempoolBatchDomain,
    transactions: Vec<SignedTransfer>,
    payments_v2: Vec<SignedPaymentV2>,
    asset_transactions: Vec<SignedAssetTransaction>,
) -> Result<AvailableTransactionBatch, AvailabilityError> {
    if asset_transactions.is_empty() {
        return build_mixed_transaction_batch(domain, transactions, payments_v2);
    }
    let reference = reference_for_mixed_transactions_with_assets(
        domain,
        &transactions,
        &payments_v2,
        &asset_transactions,
    )?;
    let batch = TransactionBatch::new_with_asset_transactions(
        reference.batch_id.clone(),
        transactions,
        payments_v2,
        asset_transactions,
    );
    check_account_budget(domain, &batch)?;
    Ok(AvailableTransactionBatch { reference, batch })
}

pub fn build_mixed_transaction_batch_with_escrows(
    domain: &MempoolBatchDomain,
    transactions: Vec<SignedTransfer>,
    payments_v2: Vec<SignedPaymentV2>,
    asset_transactions: Vec<SignedAssetTransaction>,
    escrow_transactions: Vec<SignedEscrowTransaction>,
) -> Result<AvailableTransactionBatch, AvailabilityError> {
    if escrow_transactions.is_empty() {
        return build_mixed_transaction_batch_with_assets(
            domain,
            transactions,
            payments_v2,
            asset_transactions,
        );
    }
    let reference = reference_for_mixed_transactions_with_assets_and_escrows(
        domain,
        &transactions,
        &payments_v2,
        &asset_transactions,
        &escrow_transactions,
    )?;
    let batch = TransactionBatch::new_with_escrow_transactions(
        reference.batch_id.clone(),
        transactions,
        payments_v2,
        asset_transactions,
        escrow_transactions,
    );
    check_account_budget(domain, &batch)?;
    Ok(AvailableTransactionBatch { reference, batch })
}

pub fn build_mixed_transaction_batch_with_nfts(
    domain: &MempoolBatchDomain,
    transactions: Vec<SignedTransfer>,
    payments_v2: Vec<SignedPaymentV2>,
    asset_transactions: Vec<SignedAssetTransaction>,
    escrow_transactions: Vec<SignedEscrowTransaction>,
    nft_transactions: Vec<SignedNftTransaction>,
) -> Result<AvailableTransactionBatch, AvailabilityError> {
    if nft_transactions.is_empty() {
        return build_mixed_transaction_batch_with_escrows(
            domain,
            transactions,
            payments_v2,
            asset_transactions,
            escrow_transactions,
        );
    }
    let reference = reference_for_mixed_transactions_with_assets_escrows_and_nfts(
        domain,
        &transactions,
        &payments_v2,
        &asset_transactions,
        &escrow_transactions,
        &nft_transactions,
    )?;
    let batch = TransactionBatch::new_with_nft_transactions(
        reference.batch_id.clone(),
        transactions,
        payments_v2,
        asset_transactions,
        escrow_transactions,
        nft_transactions,
    );
    check_account_budget(domain, &batch)?;
    Ok(AvailableTransactionBatch { reference, batch })
}

pub fn build_mixed_transaction_batch_with_offers(
    domain: &MempoolBatchDomain,
    transactions: Vec<SignedTransfer>,
    payments_v2: Vec<SignedPaymentV2>,
    asset_transactions: Vec<SignedAssetTransaction>,
    escrow_transactions: Vec<SignedEscrowTransaction>,
    nft_transactions: Vec<SignedNftTransaction>,
    offer_transactions: Vec<SignedOfferTransaction>,
) -> Result<AvailableTransactionBatch, AvailabilityError> {
    if offer_transactions.is_empty() {
        return build_mixed_transaction_batch_with_nfts(
            domain,
            transactions,
            payments_v2,
            asset_transactions,
            escrow_transactions,
            nft_transactions,
        );
    }
    let reference = reference_for_mixed_transactions_with_assets_escrows_nfts_and_offers(
        domain,
        &transactions,
        &payments_v2,
        &asset_transactions,
        &escrow_transactions,
        &nft_transactions,
        &offer_transactions,
    )?;
    let batch = TransactionBatch::new_with_offer_transactions(
        reference.batch_id.clone(),
        transactions,
        payments_v2,
        asset_transactions,
        escrow_transactions,
        nft_transactions,
        offer_transactions,
    );
    check_account_budget(domain, &batch)?;
    Ok(AvailableTransactionBatch { reference, batch })
}

#[allow(clippy::too_many_arguments)]
pub fn build_mixed_transaction_batch_with_atomic_swaps(
    domain: &MempoolBatchDomain,
    transactions: Vec<SignedTransfer>,
    payments_v2: Vec<SignedPaymentV2>,
    asset_transactions: Vec<SignedAssetTransaction>,
    atomic_swap_transactions: Vec<SignedAtomicSwapTransaction>,
    escrow_transactions: Vec<SignedEscrowTransaction>,
    nft_transactions: Vec<SignedNftTransaction>,
    offer_transactions: Vec<SignedOfferTransaction>,
) -> Result<AvailableTransactionBatch, AvailabilityError> {
    if atomic_swap_transactions.is_empty() {
        return build_mixed_transaction_batch_with_offers(
            domain,
            transactions,
            payments_v2,
            asset_transactions,
            escrow_transactions,
            nft_transactions,
            offer_transactions,
        );
    }
    let reference = reference_for_mixed_transactions_with_atomic_swaps(
        domain,
        &transactions,
        &payments_v2,
        &asset_transactions,
        &atomic_swap_transactions,
        &escrow_transactions,
        &nft_transactions,
        &offer_transactions,
    )?;
    let batch = TransactionBatch::new_with_atomic_swap_transactions(
        reference.batch_id.clone(),
        transactions,
        payments_v2,
        asset_transactions,
        atomic_swap_transactions,
        escrow_transactions,
        nft_transactions,
        offer_transactions,
    );
    check_account_budget(domain, &batch)?;
    Ok(AvailableTransactionBatch { reference, batch })
}

/// An empty heartbeat batch for `height`: an idle chain's block. Its batch
/// id covers the height, so each one is unique in the ordered history. The
/// node accepts it only from the genesis heartbeat activation height on and
/// only at the height it names.
pub fn build_heartbeat_batch(
    domain: &MempoolBatchDomain,
    height: u64,
) -> Result<AvailableTransactionBatch, AvailabilityError> {
    let reference = reference_for_heartbeat(domain, height)?;
    let mut batch = TransactionBatch::new(reference.batch_id.clone(), Vec::new());
    batch.heartbeat_height = Some(height);
    check_account_budget(domain, &batch)?;
    Ok(AvailableTransactionBatch { reference, batch })
}

fn reference_for_heartbeat(
    domain: &MempoolBatchDomain,
    height: u64,
) -> Result<BatchReference, AvailabilityError> {
    validate_domain(domain)?;
    if height == 0 {
        return Err(AvailabilityError::new(
            "heartbeat batch height must be positive",
        ));
    }
    let payload = serde_json::to_vec(&(
        domain.chain_id.as_str(),
        domain.genesis_hash.as_str(),
        domain.protocol_version,
        "heartbeat",
        height,
    ))
    .map_err(|error| AvailabilityError::new(error.to_string()))?;
    let payload_hash = hash_hex("postfiat.mempool.heartbeat.payload.v1", &payload);
    let batch_id = hash_hex(
        "postfiat.mempool.heartbeat.batch.v1",
        format!("{payload_hash}:0").as_bytes(),
    );
    Ok(BatchReference {
        batch_id,
        payload_hash,
        transaction_count: 0,
    })
}

/// A direct owner may sign once or combine an everyday witness with the root.
/// Bound malformed frames by the most expensive complete witnesses they can hold.
pub fn direct_owner_work(hex_len: usize) -> u64 {
    use postfiat_types::root_accounts::{EVERYDAY, ROOT, ROOT_VERIFY_FEE};
    if hex_len < 2 * ROOT.signature_len() {
        1
    } else if hex_len < 2 * (ROOT.signature_len() + EVERYDAY.signature_len()) {
        ROOT_VERIFY_FEE
    } else if hex_len < 4 * ROOT.signature_len() {
        ROOT_VERIFY_FEE + 1
    } else {
        2 * ROOT_VERIFY_FEE
    }
}

/// Charge the worst case for business execution and a separate rejected-fee check.
/// FastLane certificates keep their own committee validation and size bounds.
pub fn account_verification_units(batch: &TransactionBatch) -> u64 {
    use postfiat_types::root_accounts::{approval_work, everyday_work, ROOT, ROOT_VERIFY_FEE};
    use postfiat_types::{AssetTransactionOperation as Asset, FastLanePrimaryOperationV1 as Lane};
    let role_cost = |algorithm: &str, approval: Option<&str>| {
        if algorithm == ROOT.algorithm_id() {
            ROOT_VERIFY_FEE + approval_work(approval)
        } else {
            everyday_work(algorithm)
        }
    };
    let mut units: u64 = batch
        .transactions
        .iter()
        .map(|t| everyday_work(&t.algorithm_id))
        .chain(
            batch
                .payments_v2
                .iter()
                .map(|t| everyday_work(&t.algorithm_id)),
        )
        .sum();
    for tx in &batch.asset_transactions {
        if let Asset::VaultBridgeRedeemSettle(op) = &tx.unsigned.operation {
            // The outer authorization, the business quorum and a possible fee claim recheck observers.
            units += 2 * op.account_observer_work();
        }
        units += match &tx.unsigned.operation {
            Asset::RootPayment(op) => {
                ROOT_VERIFY_FEE + approval_work(op.everyday_approval.as_deref())
            }
            Asset::AppointEverydayKey(op) | Asset::ReplaceEverydayKey(op) => {
                ROOT_VERIFY_FEE + op.everyday_scheme.as_deref().map_or(1, everyday_work)
            }
            _ if tx.unsigned.uses_root_authority() => {
                ROOT_VERIFY_FEE
                    + approval_work(
                        tx.unsigned
                            .root_business
                            .as_ref()
                            .and_then(|a| a.everyday_approval.as_deref()),
                    )
            }
            _ => everyday_work(&tx.algorithm_id),
        };
    }
    for (algorithm, auth) in batch
        .escrow_transactions
        .iter()
        .map(|t| (&t.algorithm_id, &t.unsigned.root_business))
        .chain(
            batch
                .nft_transactions
                .iter()
                .map(|t| (&t.algorithm_id, &t.unsigned.root_business)),
        )
        .chain(
            batch
                .offer_transactions
                .iter()
                .map(|t| (&t.algorithm_id, &t.unsigned.root_business)),
        )
    {
        units += role_cost(
            algorithm,
            auth.as_ref().and_then(|a| a.everyday_approval.as_deref()),
        );
    }
    for tx in &batch.atomic_swap_transactions {
        for auth in [&tx.authorization_0, &tx.authorization_1] {
            units += role_cost(&auth.algorithm_id, auth.everyday_approval.as_deref());
        }
    }
    let deposit_work =
        |id: &str, witness: &[u8]| {
            if id == ROOT.algorithm_id() {
                ROOT_VERIFY_FEE
                    + postfiat_types::root_accounts::deposit::DepositWitness::decode(witness)
                        .map_or(ROOT_VERIFY_FEE, |w| {
                            w.everyday.map_or(0, |sig| {
                                if sig.len() == ROOT.signature_len() {
                                    ROOT_VERIFY_FEE
                                } else {
                                    1
                                }
                            })
                        })
            } else {
                everyday_work(id)
            }
        };
    let owned_deposit_work = |id: &str, signature: &[u8]| {
        if id == ROOT.algorithm_id() {
            deposit_work(id, signature)
        } else {
            let base = everyday_work(id);
            if signature.len() > postfiat_types::root_accounts::EVERYDAY.signature_len() {
                base.saturating_add(ROOT_VERIFY_FEE)
            } else {
                base
            }
        }
    };
    for tx in &batch.fastlane_primary_transactions {
        // Compact FastPay filings cost what the filing they expand to costs.
        // A malformed compact filing is refused by the encoding check.
        let Ok(expanded) = tx.expanded() else {
            continue;
        };
        let tx = expanded.as_ref();
        units += u64::from(tx.operation.submission_fee().is_some());
        units += match &tx.operation {
            Lane::OwnedDeposit { signed } => {
                owned_deposit_work(&signed.algorithm_id, &signed.signature)
            }
            Lane::Deposit { signed } => deposit_work(&signed.algorithm_id, &signed.signature),
            Lane::Redeem { signed, .. } => signed.exit_effects_qc.votes.len() as u64,
            Lane::AnchorCheckpoint { certificate, .. } => certificate.votes.len() as u64,
            Lane::Control { certificate, .. } | Lane::IssuerControl { certificate, .. } => {
                let checkpoint_votes = match &certificate.action {
                    postfiat_types::FastLaneControlActionV1::ActivateCommittee {
                        final_checkpoint,
                        ..
                    } => final_checkpoint.votes.len(),
                    _ => 0,
                };
                let issuer_work = match &tx.operation {
                    Lane::IssuerControl { approval, .. } => approval.verification_work(),
                    _ => 0,
                };
                (certificate.votes.len() + checkpoint_votes) as u64 + issuer_work
            }
            Lane::FastPayRecoveryReveal { certificate } => {
                use postfiat_types::FastPayCertificateV1::*;
                let (owner, votes) = match certificate {
                    Transfer(c) => (&c.owner_signature_hex, c.votes.len()),
                    Unwrap(c) => (&c.owner_signature_hex, c.votes.len()),
                };
                direct_owner_work(owner.len()) + votes as u64
            }
            Lane::FastPayRecoveryDecision { request } => {
                use postfiat_types::FastPaySignedOrderV1::*;
                let owner = match &request.signed_order {
                    Transfer(s) => &s.owner_signature_hex,
                    Unwrap(s) => &s.owner_signature_hex,
                };
                // A previous reveal can settle here. Its owner and quorum are
                // rechecked from ledger state, absent from the submitted frame.
                let settlement =
                    2 * ROOT_VERIFY_FEE + postfiat_types::MAX_FASTPAY_RECOVERY_VALIDATORS as u64;
                direct_owner_work(owner.len())
                    + settlement.max(request.cancel_attestations.len() as u64)
            }
            Lane::FastPayCompactRecoveryReveal { .. }
            | Lane::FastPayCompactRecoveryDecision { .. } => 0,
        };
    }
    units.saturating_mul(2)
}

/// Reserve a slot even for unsigned, malformed or otherwise free rejections.
/// Apply before cloning state for pruning, including on legacy chains.
pub fn check_pre_execution_budget(batch: &TransactionBatch) -> Result<(), AvailabilityError> {
    if batch.transaction_count() > MAX_BATCH_TRANSACTIONS {
        return Err(AvailabilityError::new(
            "pre-execution transaction budget exceeded",
        ));
    }
    // A lower bound on the encoded payload, without allocating or decoding
    // untrusted hex. Include both authorizations even if leg zero will fail.
    // FastLane filings retain their separate shape and committee limits.
    let mut remaining = MAX_BATCH_PAYLOAD_BYTES;
    let mut reserve = |key: &str, signature: &str| -> Result<(), AvailabilityError> {
        remaining = remaining
            .checked_sub(key.len())
            .and_then(|n| n.checked_sub(signature.len()))
            .ok_or_else(|| AvailabilityError::new("pre-execution witness budget exceeded"))?;
        Ok(())
    };
    macro_rules! reserve_witnesses {
        ($($family:ident),+) => {
            $(for tx in &batch.$family {
                reserve(&tx.public_key_hex, &tx.signature_hex)?;
            })+
        };
    }
    reserve_witnesses!(
        transactions,
        payments_v2,
        asset_transactions,
        escrow_transactions,
        nft_transactions,
        offer_transactions
    );
    for tx in &batch.atomic_swap_transactions {
        for leg in [&tx.authorization_0, &tx.authorization_1] {
            reserve(&leg.public_key_hex, &leg.signature_hex)?;
        }
    }
    Ok(())
}

// A selected profile reserves a paid edit and a ticket redemption in different
// parts of the existing payload. Both still pay the full verification work.
fn check_account_budget(
    domain: &MempoolBatchDomain,
    batch: &TransactionBatch,
) -> Result<(), AvailabilityError> {
    check_account_budget_with_edits(domain, batch, |_| true)
}

pub fn check_account_budget_with_edits(
    domain: &MempoolBatchDomain,
    batch: &TransactionBatch,
    eligible: impl Fn(usize) -> bool,
) -> Result<(), AvailabilityError> {
    check_account_budget_with_external_work(domain, batch, eligible, 0)
}

pub fn check_account_budget_with_external_work(
    domain: &MempoolBatchDomain,
    batch: &TransactionBatch,
    eligible: impl Fn(usize) -> bool,
    external_units: u64,
) -> Result<(), AvailabilityError> {
    if !domain.root_accounts {
        return Ok(());
    }
    use postfiat_types::{
        root_accounts::{MAX_ROOT_RPC_BYTES, ROOT_VERIFY_FEE},
        AssetTransactionOperation as Asset,
    };
    let limit = u64::from(domain.account_verification_units.map_or(
        postfiat_types::root_accounts::DEFAULT_VERIFICATION_UNITS,
        |value| value.get(),
    ));
    let edit_units = 4 * ROOT_VERIFY_FEE;
    let total = account_verification_units(batch).saturating_add(external_units);
    if total > limit {
        return Err(AvailabilityError::new(
            "batch exceeds account signature verification budget",
        ));
    }
    let mut tickets = 0;
    let mut paid = false;
    let mut ticket_size = 0;
    let mut paid_size = 0;
    for (index, tx) in batch.asset_transactions.iter().enumerate() {
        let edit = match &tx.unsigned.operation {
            Asset::ReplaceEverydayKey(_) => true,
            Asset::SetFastPayGuard(edit) => edit.enabled,
            _ => false,
        };
        if !edit {
            continue;
        }
        if !eligible(index) {
            if tx.unsigned.fee == 0 {
                return Err(AvailabilityError::new(
                    "ticket-funded edit must succeed and qualify for protection",
                ));
            }
            continue;
        }
        let size = serde_json::to_vec(tx)
            .map_err(|e| AvailabilityError::new(e.to_string()))?
            .len();
        if size > MAX_ROOT_RPC_BYTES {
            return Err(AvailabilityError::new(
                "account edit exceeds reserved byte capacity",
            ));
        }
        if tx.unsigned.fee == 0 {
            tickets += 1;
            ticket_size = size;
        } else if !paid {
            paid = true;
            paid_size = size;
        }
    }
    if tickets > 1 {
        return Err(AvailabilityError::new(
            "batch exceeds ticket-funded edit capacity",
        ));
    }
    let unoccupied = u64::from(tickets == 0) + u64::from(!paid);
    if total.saturating_add(unoccupied * edit_units) > limit {
        return Err(AvailabilityError::new(
            "batch exceeds regular account verification budget",
        ));
    }
    let bytes = serde_json::to_vec(batch)
        .map_err(|e| AvailabilityError::new(e.to_string()))?
        .len();
    let other = bytes.saturating_sub(ticket_size + paid_size);
    if other > MAX_BATCH_PAYLOAD_BYTES - 2 * MAX_ROOT_RPC_BYTES {
        return Err(AvailabilityError::new(AvailabilityError::REGULAR_BYTES));
    }
    Ok(())
}

pub fn reference_for_batch(
    domain: &MempoolBatchDomain,
    batch: &TransactionBatch,
) -> Result<BatchReference, AvailabilityError> {
    check_account_budget(domain, batch)?;
    if let Some(height) = batch.heartbeat_height {
        if !batch.is_empty() {
            return Err(AvailabilityError::new(
                "a heartbeat batch must carry no transactions",
            ));
        }
        let reference = reference_for_heartbeat(domain, height)?;
        if reference.batch_id != batch.batch_id {
            return Err(AvailabilityError::new(format!(
                "batch id mismatch expected {} got {}",
                reference.batch_id, batch.batch_id
            )));
        }
        return Ok(reference);
    }
    let reference = if !batch.fastlane_primary_transactions.is_empty() {
        reference_for_batch_with_fastlane_primary(domain, batch)?
    } else if !batch.atomic_swap_transactions.is_empty() {
        reference_for_mixed_transactions_with_atomic_swaps(
            domain,
            &batch.transactions,
            &batch.payments_v2,
            &batch.asset_transactions,
            &batch.atomic_swap_transactions,
            &batch.escrow_transactions,
            &batch.nft_transactions,
            &batch.offer_transactions,
        )?
    } else if !batch.offer_transactions.is_empty() {
        reference_for_mixed_transactions_with_assets_escrows_nfts_and_offers(
            domain,
            &batch.transactions,
            &batch.payments_v2,
            &batch.asset_transactions,
            &batch.escrow_transactions,
            &batch.nft_transactions,
            &batch.offer_transactions,
        )?
    } else if !batch.nft_transactions.is_empty() {
        reference_for_mixed_transactions_with_assets_escrows_and_nfts(
            domain,
            &batch.transactions,
            &batch.payments_v2,
            &batch.asset_transactions,
            &batch.escrow_transactions,
            &batch.nft_transactions,
        )?
    } else if !batch.escrow_transactions.is_empty() {
        reference_for_mixed_transactions_with_assets_and_escrows(
            domain,
            &batch.transactions,
            &batch.payments_v2,
            &batch.asset_transactions,
            &batch.escrow_transactions,
        )?
    } else if !batch.asset_transactions.is_empty() {
        reference_for_mixed_transactions_with_assets(
            domain,
            &batch.transactions,
            &batch.payments_v2,
            &batch.asset_transactions,
        )?
    } else if batch.payments_v2.is_empty() {
        reference_for_transactions(domain, &batch.transactions)?
    } else {
        reference_for_mixed_transactions(domain, &batch.transactions, &batch.payments_v2)?
    };
    if reference.batch_id != batch.batch_id {
        return Err(AvailabilityError::new(format!(
            "batch id mismatch expected {} got {}",
            reference.batch_id, batch.batch_id
        )));
    }
    Ok(reference)
}

pub fn attach_fastlane_primary_transactions(
    domain: &MempoolBatchDomain,
    mut batch: TransactionBatch,
    transactions: Vec<postfiat_types::FastLanePrimaryTransactionV1>,
) -> Result<AvailableTransactionBatch, AvailabilityError> {
    if transactions.is_empty() {
        let reference = reference_for_batch(domain, &batch)?;
        return Ok(AvailableTransactionBatch { reference, batch });
    }
    batch.fastlane_primary_transactions = transactions;
    let reference = reference_for_batch_with_fastlane_primary(domain, &batch)?;
    batch.batch_id = reference.batch_id.clone();
    check_account_budget(domain, &batch)?;
    Ok(AvailableTransactionBatch { reference, batch })
}

fn reference_for_batch_with_fastlane_primary(
    domain: &MempoolBatchDomain,
    batch: &TransactionBatch,
) -> Result<BatchReference, AvailabilityError> {
    validate_domain(domain)?;
    if batch.transaction_count() > MAX_BATCH_TRANSACTIONS {
        return Err(AvailabilityError::new(format!(
            "batch transaction count {} exceeds limit {}",
            batch.transaction_count(),
            MAX_BATCH_TRANSACTIONS
        )));
    }
    for (index, transaction) in batch.transactions.iter().enumerate() {
        validate_transaction_domain(domain, transaction, index)?;
    }
    for (index, payment) in batch.payments_v2.iter().enumerate() {
        validate_payment_v2_domain(domain, payment, index)?;
    }
    validate_control_budget(&batch.asset_transactions)?;
    for (index, transaction) in batch.asset_transactions.iter().enumerate() {
        validate_asset_transaction_domain(domain, transaction, index)?;
    }
    for (index, transaction) in batch.atomic_swap_transactions.iter().enumerate() {
        validate_atomic_swap_transaction_domain(domain, transaction, index)?;
    }
    for (index, transaction) in batch.escrow_transactions.iter().enumerate() {
        validate_escrow_transaction_domain(domain, transaction, index)?;
    }
    for (index, transaction) in batch.nft_transactions.iter().enumerate() {
        validate_nft_transaction_domain(domain, transaction, index)?;
    }
    for (index, transaction) in batch.offer_transactions.iter().enumerate() {
        validate_offer_transaction_domain(domain, transaction, index)?;
    }
    for transaction in &batch.fastlane_primary_transactions {
        if !domain.fastpay_compact_filings
            && matches!(
                transaction.operation,
                FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal { .. }
                    | FastLanePrimaryOperationV1::FastPayCompactRecoveryDecision { .. }
            )
        {
            return Err(AvailabilityError::new(
                "compact FastPay recovery filings are not active on this chain",
            ));
        }
        transaction.canonical_bytes().map_err(|error| {
            AvailabilityError::new(format!("invalid FastLane primary transaction: {error:?}"))
        })?;
        // A compact filing names its chain in the filing it expands to.
        let expanded = transaction.expanded().map_err(|error| {
            AvailabilityError::new(format!("invalid FastLane primary transaction: {error:?}"))
        })?;
        let chain_matches = match &expanded.operation {
            FastLanePrimaryOperationV1::Deposit { signed } => {
                fastlane_chain_domain_matches(domain, &signed.deposit.domain)
            }
            FastLanePrimaryOperationV1::OwnedDeposit { signed } => {
                fastlane_chain_domain_matches(domain, &signed.deposit.domain)
            }
            FastLanePrimaryOperationV1::Redeem { signed, .. } => {
                fastlane_chain_domain_matches(domain, &signed.claim.committee.chain)
            }
            FastLanePrimaryOperationV1::AnchorCheckpoint { certificate, .. } => {
                let chain = &certificate
                    .votes
                    .first()
                    .ok_or_else(|| AvailabilityError::new("empty FastLane checkpoint certificate"))?
                    .checkpoint
                    .committee
                    .chain;
                fastlane_chain_domain_matches(domain, chain)
            }
            FastLanePrimaryOperationV1::Control { certificate, .. }
            | FastLanePrimaryOperationV1::IssuerControl { certificate, .. } => {
                let chain = &certificate
                    .votes
                    .first()
                    .ok_or_else(|| AvailabilityError::new("empty FastLane control certificate"))?
                    .committee
                    .chain;
                fastlane_chain_domain_matches(domain, chain)
            }
            FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate } => {
                let chain = certificate.domain();
                chain.chain_id == domain.chain_id
                    && chain.genesis_hash == domain.genesis_hash
                    && chain.protocol_version == domain.protocol_version
            }
            FastLanePrimaryOperationV1::FastPayRecoveryDecision { request } => {
                let chain = request.signed_order.domain();
                chain.chain_id == domain.chain_id
                    && chain.genesis_hash == domain.genesis_hash
                    && chain.protocol_version == domain.protocol_version
            }
            FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal { .. }
            | FastLanePrimaryOperationV1::FastPayCompactRecoveryDecision { .. } => false,
        };
        if !chain_matches {
            return Err(AvailabilityError::new(
                "FastLane primary transaction domain mismatch",
            ));
        }
    }
    let payload = serde_json::to_vec(&(
        domain.chain_id.as_str(),
        domain.genesis_hash.as_str(),
        domain.protocol_version,
        &batch.transactions,
        &batch.payments_v2,
        &batch.asset_transactions,
        &batch.atomic_swap_transactions,
        &batch.fastlane_primary_transactions,
        &batch.escrow_transactions,
        &batch.nft_transactions,
        &batch.offer_transactions,
    ))
    .map_err(|error| AvailabilityError::new(error.to_string()))?;
    if payload.len() > MAX_BATCH_PAYLOAD_BYTES {
        return Err(AvailabilityError::new(format!(
            "batch payload size {} exceeds limit {}",
            payload.len(),
            MAX_BATCH_PAYLOAD_BYTES
        )));
    }
    let payload_hash = hash_hex("postfiat.mempool.payload.fastlane.v1", &payload);
    let transaction_count = batch.transaction_count();
    let batch_id = hash_hex(
        "postfiat.mempool.batch_reference.fastlane.v1",
        format!(
            "chain_id={}\ngenesis_hash={}\nprotocol_version={}\npayload_hash={payload_hash}\ntransaction_count={transaction_count}\nfastlane_primary_count={}\n",
            domain.chain_id,
            domain.genesis_hash,
            domain.protocol_version,
            batch.fastlane_primary_transactions.len(),
        )
        .as_bytes(),
    );
    Ok(BatchReference {
        batch_id,
        payload_hash,
        transaction_count: transaction_count as u64,
    })
}

fn fastlane_chain_domain_matches(
    domain: &MempoolBatchDomain,
    chain: &postfiat_types::FastSwapChainDomainV1,
) -> bool {
    chain.chain_id == domain.chain_id
        && postfiat_crypto_provider::bytes_to_hex(&chain.genesis_hash.0) == domain.genesis_hash
        && chain.protocol_version == domain.protocol_version
}

#[allow(clippy::too_many_arguments)]
fn reference_for_mixed_transactions_with_atomic_swaps(
    domain: &MempoolBatchDomain,
    transactions: &[SignedTransfer],
    payments_v2: &[SignedPaymentV2],
    asset_transactions: &[SignedAssetTransaction],
    atomic_swap_transactions: &[SignedAtomicSwapTransaction],
    escrow_transactions: &[SignedEscrowTransaction],
    nft_transactions: &[SignedNftTransaction],
    offer_transactions: &[SignedOfferTransaction],
) -> Result<BatchReference, AvailabilityError> {
    validate_domain(domain)?;
    let transaction_count = transactions
        .len()
        .saturating_add(payments_v2.len())
        .saturating_add(asset_transactions.len())
        .saturating_add(atomic_swap_transactions.len())
        .saturating_add(escrow_transactions.len())
        .saturating_add(nft_transactions.len())
        .saturating_add(offer_transactions.len());
    if transaction_count > MAX_BATCH_TRANSACTIONS {
        return Err(AvailabilityError::new(format!(
            "batch transaction count {} exceeds limit {}",
            transaction_count, MAX_BATCH_TRANSACTIONS
        )));
    }
    for (index, transaction) in transactions.iter().enumerate() {
        validate_transaction_domain(domain, transaction, index)?;
    }
    for (index, payment) in payments_v2.iter().enumerate() {
        validate_payment_v2_domain(domain, payment, index)?;
    }
    validate_control_budget(asset_transactions)?;
    for (index, transaction) in asset_transactions.iter().enumerate() {
        validate_asset_transaction_domain(domain, transaction, index)?;
    }
    for (index, transaction) in atomic_swap_transactions.iter().enumerate() {
        validate_atomic_swap_transaction_domain(domain, transaction, index)?;
    }
    for (index, transaction) in escrow_transactions.iter().enumerate() {
        validate_escrow_transaction_domain(domain, transaction, index)?;
    }
    for (index, transaction) in nft_transactions.iter().enumerate() {
        validate_nft_transaction_domain(domain, transaction, index)?;
    }
    for (index, transaction) in offer_transactions.iter().enumerate() {
        validate_offer_transaction_domain(domain, transaction, index)?;
    }
    let payload = serde_json::to_vec(&(
        domain.chain_id.as_str(),
        domain.genesis_hash.as_str(),
        domain.protocol_version,
        transactions,
        payments_v2,
        asset_transactions,
        atomic_swap_transactions,
        escrow_transactions,
        nft_transactions,
        offer_transactions,
    ))
    .map_err(|error| AvailabilityError::new(error.to_string()))?;
    if payload.len() > MAX_BATCH_PAYLOAD_BYTES {
        return Err(AvailabilityError::new(format!(
            "batch payload size {} exceeds limit {}",
            payload.len(),
            MAX_BATCH_PAYLOAD_BYTES
        )));
    }
    let payload_hash = hash_hex("postfiat.mempool.payload.v8", &payload);
    let batch_id = hash_hex(
        "postfiat.mempool.batch_reference.v7",
        format!(
            "chain_id={}\ngenesis_hash={}\nprotocol_version={}\npayload_hash={payload_hash}\ntransaction_count={transaction_count}\nlegacy_transfer_count={}\npayment_v2_count={}\nasset_transaction_count={}\natomic_swap_transaction_count={}\nescrow_transaction_count={}\nnft_transaction_count={}\noffer_transaction_count={}\n",
            domain.chain_id,
            domain.genesis_hash,
            domain.protocol_version,
            transactions.len(),
            payments_v2.len(),
            asset_transactions.len(),
            atomic_swap_transactions.len(),
            escrow_transactions.len(),
            nft_transactions.len(),
            offer_transactions.len()
        )
        .as_bytes(),
    );
    Ok(BatchReference {
        batch_id,
        payload_hash,
        transaction_count: transaction_count as u64,
    })
}

pub fn verify_batch_payload(
    domain: &MempoolBatchDomain,
    batch: &TransactionBatch,
    reference: &BatchReference,
) -> Result<(), AvailabilityError> {
    let actual = reference_for_batch(domain, batch)?;
    if &actual != reference {
        return Err(AvailabilityError::new(format!(
            "batch reference mismatch expected {} got {}",
            reference.batch_id, actual.batch_id
        )));
    }
    Ok(())
}

fn reference_for_mixed_transactions_with_assets_and_escrows(
    domain: &MempoolBatchDomain,
    transactions: &[SignedTransfer],
    payments_v2: &[SignedPaymentV2],
    asset_transactions: &[SignedAssetTransaction],
    escrow_transactions: &[SignedEscrowTransaction],
) -> Result<BatchReference, AvailabilityError> {
    validate_domain(domain)?;
    let transaction_count = transactions
        .len()
        .saturating_add(payments_v2.len())
        .saturating_add(asset_transactions.len())
        .saturating_add(escrow_transactions.len());
    if transaction_count > MAX_BATCH_TRANSACTIONS {
        return Err(AvailabilityError::new(format!(
            "batch transaction count {} exceeds limit {}",
            transaction_count, MAX_BATCH_TRANSACTIONS
        )));
    }
    for (index, transaction) in transactions.iter().enumerate() {
        validate_transaction_domain(domain, transaction, index)?;
    }
    for (index, payment) in payments_v2.iter().enumerate() {
        validate_payment_v2_domain(domain, payment, index)?;
    }
    validate_control_budget(asset_transactions)?;
    for (index, transaction) in asset_transactions.iter().enumerate() {
        validate_asset_transaction_domain(domain, transaction, index)?;
    }
    for (index, transaction) in escrow_transactions.iter().enumerate() {
        validate_escrow_transaction_domain(domain, transaction, index)?;
    }
    let payload = serde_json::to_vec(&(
        domain.chain_id.as_str(),
        domain.genesis_hash.as_str(),
        domain.protocol_version,
        transactions,
        payments_v2,
        asset_transactions,
        escrow_transactions,
    ))
    .map_err(|error| AvailabilityError::new(error.to_string()))?;
    if payload.len() > MAX_BATCH_PAYLOAD_BYTES {
        return Err(AvailabilityError::new(format!(
            "batch payload size {} exceeds limit {}",
            payload.len(),
            MAX_BATCH_PAYLOAD_BYTES
        )));
    }
    let payload_hash = hash_hex("postfiat.mempool.payload.v5", &payload);
    let batch_id = hash_hex(
        "postfiat.mempool.batch_reference.v4",
        format!(
            "chain_id={}\ngenesis_hash={}\nprotocol_version={}\npayload_hash={payload_hash}\ntransaction_count={transaction_count}\nlegacy_transfer_count={}\npayment_v2_count={}\nasset_transaction_count={}\nescrow_transaction_count={}\n",
            domain.chain_id,
            domain.genesis_hash,
            domain.protocol_version,
            transactions.len(),
            payments_v2.len(),
            asset_transactions.len(),
            escrow_transactions.len()
        )
        .as_bytes(),
    );
    Ok(BatchReference {
        batch_id,
        payload_hash,
        transaction_count: transaction_count as u64,
    })
}

fn reference_for_mixed_transactions_with_assets_escrows_and_nfts(
    domain: &MempoolBatchDomain,
    transactions: &[SignedTransfer],
    payments_v2: &[SignedPaymentV2],
    asset_transactions: &[SignedAssetTransaction],
    escrow_transactions: &[SignedEscrowTransaction],
    nft_transactions: &[SignedNftTransaction],
) -> Result<BatchReference, AvailabilityError> {
    validate_domain(domain)?;
    let transaction_count = transactions
        .len()
        .saturating_add(payments_v2.len())
        .saturating_add(asset_transactions.len())
        .saturating_add(escrow_transactions.len())
        .saturating_add(nft_transactions.len());
    if transaction_count > MAX_BATCH_TRANSACTIONS {
        return Err(AvailabilityError::new(format!(
            "batch transaction count {} exceeds limit {}",
            transaction_count, MAX_BATCH_TRANSACTIONS
        )));
    }
    for (index, transaction) in transactions.iter().enumerate() {
        validate_transaction_domain(domain, transaction, index)?;
    }
    for (index, payment) in payments_v2.iter().enumerate() {
        validate_payment_v2_domain(domain, payment, index)?;
    }
    validate_control_budget(asset_transactions)?;
    for (index, transaction) in asset_transactions.iter().enumerate() {
        validate_asset_transaction_domain(domain, transaction, index)?;
    }
    for (index, transaction) in escrow_transactions.iter().enumerate() {
        validate_escrow_transaction_domain(domain, transaction, index)?;
    }
    for (index, transaction) in nft_transactions.iter().enumerate() {
        validate_nft_transaction_domain(domain, transaction, index)?;
    }
    let payload = serde_json::to_vec(&(
        domain.chain_id.as_str(),
        domain.genesis_hash.as_str(),
        domain.protocol_version,
        transactions,
        payments_v2,
        asset_transactions,
        escrow_transactions,
        nft_transactions,
    ))
    .map_err(|error| AvailabilityError::new(error.to_string()))?;
    if payload.len() > MAX_BATCH_PAYLOAD_BYTES {
        return Err(AvailabilityError::new(format!(
            "batch payload size {} exceeds limit {}",
            payload.len(),
            MAX_BATCH_PAYLOAD_BYTES
        )));
    }
    let payload_hash = hash_hex("postfiat.mempool.payload.v6", &payload);
    let batch_id = hash_hex(
        "postfiat.mempool.batch_reference.v5",
        format!(
            "chain_id={}\ngenesis_hash={}\nprotocol_version={}\npayload_hash={payload_hash}\ntransaction_count={transaction_count}\nlegacy_transfer_count={}\npayment_v2_count={}\nasset_transaction_count={}\nescrow_transaction_count={}\nnft_transaction_count={}\n",
            domain.chain_id,
            domain.genesis_hash,
            domain.protocol_version,
            transactions.len(),
            payments_v2.len(),
            asset_transactions.len(),
            escrow_transactions.len(),
            nft_transactions.len()
        )
        .as_bytes(),
    );
    Ok(BatchReference {
        batch_id,
        payload_hash,
        transaction_count: transaction_count as u64,
    })
}

fn reference_for_mixed_transactions_with_assets_escrows_nfts_and_offers(
    domain: &MempoolBatchDomain,
    transactions: &[SignedTransfer],
    payments_v2: &[SignedPaymentV2],
    asset_transactions: &[SignedAssetTransaction],
    escrow_transactions: &[SignedEscrowTransaction],
    nft_transactions: &[SignedNftTransaction],
    offer_transactions: &[SignedOfferTransaction],
) -> Result<BatchReference, AvailabilityError> {
    validate_domain(domain)?;
    let transaction_count = transactions
        .len()
        .saturating_add(payments_v2.len())
        .saturating_add(asset_transactions.len())
        .saturating_add(escrow_transactions.len())
        .saturating_add(nft_transactions.len())
        .saturating_add(offer_transactions.len());
    if transaction_count > MAX_BATCH_TRANSACTIONS {
        return Err(AvailabilityError::new(format!(
            "batch transaction count {} exceeds limit {}",
            transaction_count, MAX_BATCH_TRANSACTIONS
        )));
    }
    for (index, transaction) in transactions.iter().enumerate() {
        validate_transaction_domain(domain, transaction, index)?;
    }
    for (index, payment) in payments_v2.iter().enumerate() {
        validate_payment_v2_domain(domain, payment, index)?;
    }
    validate_control_budget(asset_transactions)?;
    for (index, transaction) in asset_transactions.iter().enumerate() {
        validate_asset_transaction_domain(domain, transaction, index)?;
    }
    for (index, transaction) in escrow_transactions.iter().enumerate() {
        validate_escrow_transaction_domain(domain, transaction, index)?;
    }
    for (index, transaction) in nft_transactions.iter().enumerate() {
        validate_nft_transaction_domain(domain, transaction, index)?;
    }
    for (index, transaction) in offer_transactions.iter().enumerate() {
        validate_offer_transaction_domain(domain, transaction, index)?;
    }
    let payload = serde_json::to_vec(&(
        domain.chain_id.as_str(),
        domain.genesis_hash.as_str(),
        domain.protocol_version,
        transactions,
        payments_v2,
        asset_transactions,
        escrow_transactions,
        nft_transactions,
        offer_transactions,
    ))
    .map_err(|error| AvailabilityError::new(error.to_string()))?;
    if payload.len() > MAX_BATCH_PAYLOAD_BYTES {
        return Err(AvailabilityError::new(format!(
            "batch payload size {} exceeds limit {}",
            payload.len(),
            MAX_BATCH_PAYLOAD_BYTES
        )));
    }
    let payload_hash = hash_hex("postfiat.mempool.payload.v7", &payload);
    let batch_id = hash_hex(
        "postfiat.mempool.batch_reference.v6",
        format!(
            "chain_id={}\ngenesis_hash={}\nprotocol_version={}\npayload_hash={payload_hash}\ntransaction_count={transaction_count}\nlegacy_transfer_count={}\npayment_v2_count={}\nasset_transaction_count={}\nescrow_transaction_count={}\nnft_transaction_count={}\noffer_transaction_count={}\n",
            domain.chain_id,
            domain.genesis_hash,
            domain.protocol_version,
            transactions.len(),
            payments_v2.len(),
            asset_transactions.len(),
            escrow_transactions.len(),
            nft_transactions.len(),
            offer_transactions.len()
        )
        .as_bytes(),
    );
    Ok(BatchReference {
        batch_id,
        payload_hash,
        transaction_count: transaction_count as u64,
    })
}

fn reference_for_mixed_transactions_with_assets(
    domain: &MempoolBatchDomain,
    transactions: &[SignedTransfer],
    payments_v2: &[SignedPaymentV2],
    asset_transactions: &[SignedAssetTransaction],
) -> Result<BatchReference, AvailabilityError> {
    validate_domain(domain)?;
    let transaction_count = transactions
        .len()
        .saturating_add(payments_v2.len())
        .saturating_add(asset_transactions.len());
    if transaction_count > MAX_BATCH_TRANSACTIONS {
        return Err(AvailabilityError::new(format!(
            "batch transaction count {} exceeds limit {}",
            transaction_count, MAX_BATCH_TRANSACTIONS
        )));
    }
    for (index, transaction) in transactions.iter().enumerate() {
        validate_transaction_domain(domain, transaction, index)?;
    }
    for (index, payment) in payments_v2.iter().enumerate() {
        validate_payment_v2_domain(domain, payment, index)?;
    }
    validate_control_budget(asset_transactions)?;
    for (index, transaction) in asset_transactions.iter().enumerate() {
        validate_asset_transaction_domain(domain, transaction, index)?;
    }
    let payload = serde_json::to_vec(&(
        domain.chain_id.as_str(),
        domain.genesis_hash.as_str(),
        domain.protocol_version,
        transactions,
        payments_v2,
        asset_transactions,
    ))
    .map_err(|error| AvailabilityError::new(error.to_string()))?;
    if payload.len() > MAX_BATCH_PAYLOAD_BYTES {
        return Err(AvailabilityError::new(format!(
            "batch payload size {} exceeds limit {}",
            payload.len(),
            MAX_BATCH_PAYLOAD_BYTES
        )));
    }
    let payload_hash = hash_hex("postfiat.mempool.payload.v4", &payload);
    let batch_id = hash_hex(
        "postfiat.mempool.batch_reference.v3",
        format!(
            "chain_id={}\ngenesis_hash={}\nprotocol_version={}\npayload_hash={payload_hash}\ntransaction_count={transaction_count}\nlegacy_transfer_count={}\npayment_v2_count={}\nasset_transaction_count={}\n",
            domain.chain_id,
            domain.genesis_hash,
            domain.protocol_version,
            transactions.len(),
            payments_v2.len(),
            asset_transactions.len()
        )
        .as_bytes(),
    );
    Ok(BatchReference {
        batch_id,
        payload_hash,
        transaction_count: transaction_count as u64,
    })
}

fn reference_for_mixed_transactions(
    domain: &MempoolBatchDomain,
    transactions: &[SignedTransfer],
    payments_v2: &[SignedPaymentV2],
) -> Result<BatchReference, AvailabilityError> {
    validate_domain(domain)?;
    let transaction_count = transactions.len().saturating_add(payments_v2.len());
    if transaction_count > MAX_BATCH_TRANSACTIONS {
        return Err(AvailabilityError::new(format!(
            "batch transaction count {} exceeds limit {}",
            transaction_count, MAX_BATCH_TRANSACTIONS
        )));
    }
    for (index, transaction) in transactions.iter().enumerate() {
        validate_transaction_domain(domain, transaction, index)?;
    }
    for (index, payment) in payments_v2.iter().enumerate() {
        validate_payment_v2_domain(domain, payment, index)?;
    }
    let payload = serde_json::to_vec(&(
        domain.chain_id.as_str(),
        domain.genesis_hash.as_str(),
        domain.protocol_version,
        transactions,
        payments_v2,
    ))
    .map_err(|error| AvailabilityError::new(error.to_string()))?;
    if payload.len() > MAX_BATCH_PAYLOAD_BYTES {
        return Err(AvailabilityError::new(format!(
            "batch payload size {} exceeds limit {}",
            payload.len(),
            MAX_BATCH_PAYLOAD_BYTES
        )));
    }
    let payload_hash = hash_hex("postfiat.mempool.payload.v3", &payload);
    let batch_id = hash_hex(
        "postfiat.mempool.batch_reference.v2",
        format!(
            "chain_id={}\ngenesis_hash={}\nprotocol_version={}\npayload_hash={payload_hash}\ntransaction_count={transaction_count}\nlegacy_transfer_count={}\npayment_v2_count={}\n",
            domain.chain_id,
            domain.genesis_hash,
            domain.protocol_version,
            transactions.len(),
            payments_v2.len()
        )
        .as_bytes(),
    );
    Ok(BatchReference {
        batch_id,
        payload_hash,
        transaction_count: transaction_count as u64,
    })
}

fn reference_for_transactions(
    domain: &MempoolBatchDomain,
    transactions: &[SignedTransfer],
) -> Result<BatchReference, AvailabilityError> {
    validate_domain(domain)?;
    if transactions.len() > MAX_BATCH_TRANSACTIONS {
        return Err(AvailabilityError::new(format!(
            "batch transaction count {} exceeds limit {}",
            transactions.len(),
            MAX_BATCH_TRANSACTIONS
        )));
    }
    for (index, transaction) in transactions.iter().enumerate() {
        validate_transaction_domain(domain, transaction, index)?;
    }
    let payload = serde_json::to_vec(&(
        domain.chain_id.as_str(),
        domain.genesis_hash.as_str(),
        domain.protocol_version,
        transactions,
    ))
    .map_err(|error| AvailabilityError::new(error.to_string()))?;
    if payload.len() > MAX_BATCH_PAYLOAD_BYTES {
        return Err(AvailabilityError::new(format!(
            "batch payload size {} exceeds limit {}",
            payload.len(),
            MAX_BATCH_PAYLOAD_BYTES
        )));
    }
    let payload_hash = hash_hex("postfiat.mempool.payload.v2", &payload);
    let batch_id = hash_hex(
        "postfiat.mempool.batch_reference.v1",
        format!(
            "chain_id={}\ngenesis_hash={}\nprotocol_version={}\npayload_hash={payload_hash}\ntransaction_count={}\n",
            domain.chain_id,
            domain.genesis_hash,
            domain.protocol_version,
            transactions.len()
        )
        .as_bytes(),
    );
    Ok(BatchReference {
        batch_id,
        payload_hash,
        transaction_count: transactions.len() as u64,
    })
}

fn validate_domain(domain: &MempoolBatchDomain) -> Result<(), AvailabilityError> {
    if domain.chain_id.trim().is_empty() {
        return Err(AvailabilityError::new("batch domain chain_id is empty"));
    }
    if domain.genesis_hash.trim().is_empty() {
        return Err(AvailabilityError::new("batch domain genesis_hash is empty"));
    }
    if !is_lower_hex_len(&domain.genesis_hash, 96) {
        return Err(AvailabilityError::new(
            "batch domain genesis_hash must be 96 lowercase hex characters",
        ));
    }
    if domain.protocol_version == 0 {
        return Err(AvailabilityError::new(
            "batch domain protocol_version must be nonzero",
        ));
    }
    Ok(())
}

fn validate_payment_v2_domain(
    domain: &MempoolBatchDomain,
    payment: &SignedPaymentV2,
    index: usize,
) -> Result<(), AvailabilityError> {
    payment
        .validate_with_allowed_schemes(&domain.account_schemes(false)?)
        .map_err(|error| AvailabilityError::new(format!("batch payment_v2 {index}: {error}")))?;
    if payment.unsigned.chain_id != domain.chain_id {
        return Err(AvailabilityError::new(format!(
            "batch payment_v2 {index} chain_id mismatch expected {} got {}",
            domain.chain_id, payment.unsigned.chain_id
        )));
    }
    if payment.unsigned.genesis_hash != domain.genesis_hash {
        return Err(AvailabilityError::new(format!(
            "batch payment_v2 {index} genesis_hash mismatch expected {} got {}",
            domain.genesis_hash, payment.unsigned.genesis_hash
        )));
    }
    if payment.unsigned.protocol_version != domain.protocol_version {
        return Err(AvailabilityError::new(format!(
            "batch payment_v2 {index} protocol_version mismatch expected {} got {}",
            domain.protocol_version, payment.unsigned.protocol_version
        )));
    }
    Ok(())
}

fn validate_control_budget(assets: &[SignedAssetTransaction]) -> Result<(), AvailabilityError> {
    if assets
        .iter()
        .filter(|tx| tx.unsigned.uses_root_authority())
        .count()
        > postfiat_types::root_accounts::MAX_ROOT_CONTROLS_PER_BATCH
    {
        return Err(AvailabilityError::new(
            "protective control verification budget exceeded",
        ));
    }
    Ok(())
}

fn validate_asset_transaction_domain(
    domain: &MempoolBatchDomain,
    transaction: &SignedAssetTransaction,
    index: usize,
) -> Result<(), AvailabilityError> {
    if !domain.root_accounts && transaction.unsigned.operation.requires_root_profile() {
        return Err(AvailabilityError::new("operation requires root genesis"));
    }
    transaction
        .validate_for_account_schemes(
            false,
            &domain.account_schemes(transaction.unsigned.uses_root_authority())?,
        )
        .map_err(|error| {
            AvailabilityError::new(format!("batch asset transaction {index}: {error}"))
        })?;
    if transaction.unsigned.chain_id != domain.chain_id {
        return Err(AvailabilityError::new(format!(
            "batch asset transaction {index} chain_id mismatch expected {} got {}",
            domain.chain_id, transaction.unsigned.chain_id
        )));
    }
    if transaction.unsigned.genesis_hash != domain.genesis_hash {
        return Err(AvailabilityError::new(format!(
            "batch asset transaction {index} genesis_hash mismatch expected {} got {}",
            domain.genesis_hash, transaction.unsigned.genesis_hash
        )));
    }
    if transaction.unsigned.protocol_version != domain.protocol_version {
        return Err(AvailabilityError::new(format!(
            "batch asset transaction {index} protocol_version mismatch expected {} got {}",
            domain.protocol_version, transaction.unsigned.protocol_version
        )));
    }
    Ok(())
}

fn validate_atomic_swap_transaction_domain(
    domain: &MempoolBatchDomain,
    transaction: &SignedAtomicSwapTransaction,
    index: usize,
) -> Result<(), AvailabilityError> {
    transaction
        .validate_with_allowed_schemes(&domain.account_schemes(false)?)
        .map_err(|error| {
            AvailabilityError::new(format!("batch atomic swap transaction {index}: {error}"))
        })?;
    if transaction.unsigned.chain_id != domain.chain_id {
        return Err(AvailabilityError::new(format!(
            "batch atomic swap transaction {index} chain_id mismatch expected {} got {}",
            domain.chain_id, transaction.unsigned.chain_id
        )));
    }
    if transaction.unsigned.genesis_hash != domain.genesis_hash {
        return Err(AvailabilityError::new(format!(
            "batch atomic swap transaction {index} genesis_hash mismatch expected {} got {}",
            domain.genesis_hash, transaction.unsigned.genesis_hash
        )));
    }
    if transaction.unsigned.protocol_version != domain.protocol_version {
        return Err(AvailabilityError::new(format!(
            "batch atomic swap transaction {index} protocol_version mismatch expected {} got {}",
            domain.protocol_version, transaction.unsigned.protocol_version
        )));
    }
    Ok(())
}

fn validate_escrow_transaction_domain(
    domain: &MempoolBatchDomain,
    transaction: &SignedEscrowTransaction,
    index: usize,
) -> Result<(), AvailabilityError> {
    transaction
        .validate_with_allowed_schemes(
            &domain.account_schemes(transaction.unsigned.root_business.is_some())?,
        )
        .map_err(|error| {
            AvailabilityError::new(format!("batch escrow transaction {index}: {error}"))
        })?;
    if transaction.unsigned.chain_id != domain.chain_id {
        return Err(AvailabilityError::new(format!(
            "batch escrow transaction {index} chain_id mismatch expected {} got {}",
            domain.chain_id, transaction.unsigned.chain_id
        )));
    }
    if transaction.unsigned.genesis_hash != domain.genesis_hash {
        return Err(AvailabilityError::new(format!(
            "batch escrow transaction {index} genesis_hash mismatch expected {} got {}",
            domain.genesis_hash, transaction.unsigned.genesis_hash
        )));
    }
    if transaction.unsigned.protocol_version != domain.protocol_version {
        return Err(AvailabilityError::new(format!(
            "batch escrow transaction {index} protocol_version mismatch expected {} got {}",
            domain.protocol_version, transaction.unsigned.protocol_version
        )));
    }
    Ok(())
}

fn validate_nft_transaction_domain(
    domain: &MempoolBatchDomain,
    transaction: &SignedNftTransaction,
    index: usize,
) -> Result<(), AvailabilityError> {
    transaction
        .validate_with_allowed_schemes(
            &domain.account_schemes(transaction.unsigned.root_business.is_some())?,
        )
        .map_err(|error| {
            AvailabilityError::new(format!("batch nft transaction {index}: {error}"))
        })?;
    if transaction.unsigned.chain_id != domain.chain_id {
        return Err(AvailabilityError::new(format!(
            "batch nft transaction {index} chain_id mismatch expected {} got {}",
            domain.chain_id, transaction.unsigned.chain_id
        )));
    }
    if transaction.unsigned.genesis_hash != domain.genesis_hash {
        return Err(AvailabilityError::new(format!(
            "batch nft transaction {index} genesis_hash mismatch expected {} got {}",
            domain.genesis_hash, transaction.unsigned.genesis_hash
        )));
    }
    if transaction.unsigned.protocol_version != domain.protocol_version {
        return Err(AvailabilityError::new(format!(
            "batch nft transaction {index} protocol_version mismatch expected {} got {}",
            domain.protocol_version, transaction.unsigned.protocol_version
        )));
    }
    Ok(())
}

fn validate_offer_transaction_domain(
    domain: &MempoolBatchDomain,
    transaction: &SignedOfferTransaction,
    index: usize,
) -> Result<(), AvailabilityError> {
    transaction
        .validate_with_allowed_schemes(
            &domain.account_schemes(transaction.unsigned.root_business.is_some())?,
        )
        .map_err(|error| {
            AvailabilityError::new(format!("batch offer transaction {index}: {error}"))
        })?;
    if transaction.unsigned.chain_id != domain.chain_id {
        return Err(AvailabilityError::new(format!(
            "batch offer transaction {index} chain_id mismatch expected {} got {}",
            domain.chain_id, transaction.unsigned.chain_id
        )));
    }
    if transaction.unsigned.genesis_hash != domain.genesis_hash {
        return Err(AvailabilityError::new(format!(
            "batch offer transaction {index} genesis_hash mismatch expected {} got {}",
            domain.genesis_hash, transaction.unsigned.genesis_hash
        )));
    }
    if transaction.unsigned.protocol_version != domain.protocol_version {
        return Err(AvailabilityError::new(format!(
            "batch offer transaction {index} protocol_version mismatch expected {} got {}",
            domain.protocol_version, transaction.unsigned.protocol_version
        )));
    }
    Ok(())
}

fn validate_transaction_domain(
    domain: &MempoolBatchDomain,
    transaction: &SignedTransfer,
    index: usize,
) -> Result<(), AvailabilityError> {
    transaction
        .validate_with_allowed_schemes(&domain.account_schemes(false)?)
        .map_err(|error| AvailabilityError::new(format!("batch transaction {index}: {error}")))?;
    if transaction.unsigned.chain_id != domain.chain_id {
        return Err(AvailabilityError::new(format!(
            "batch transaction {index} chain_id mismatch expected {} got {}",
            domain.chain_id, transaction.unsigned.chain_id
        )));
    }
    if transaction.unsigned.genesis_hash != domain.genesis_hash {
        return Err(AvailabilityError::new(format!(
            "batch transaction {index} genesis_hash mismatch expected {} got {}",
            domain.genesis_hash, transaction.unsigned.genesis_hash
        )));
    }
    if transaction.unsigned.protocol_version != domain.protocol_version {
        return Err(AvailabilityError::new(format!(
            "batch transaction {index} protocol_version mismatch expected {} got {}",
            domain.protocol_version, transaction.unsigned.protocol_version
        )));
    }
    Ok(())
}

fn is_lower_hex_len(value: &str, expected_len: usize) -> bool {
    value.len() == expected_len
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use postfiat_types::{
        AssetCreateOperation, AssetTransactionOperation, AtomicSwapAuthorization, AtomicSwapLeg,
        EscrowCreateOperation, EscrowTransactionOperation, NftMintOperation,
        NftTransactionOperation, OfferCreateOperation, OfferTransactionOperation,
        SignedAssetTransaction, SignedAtomicSwapTransaction, SignedEscrowTransaction,
        SignedNftTransaction, SignedOfferTransaction, UnsignedAssetTransaction,
        UnsignedAtomicSwapTransaction, UnsignedEscrowTransaction, UnsignedNftTransaction,
        UnsignedOfferTransaction, UnsignedTransfer, ADDRESS_NAMESPACE,
        ASSET_CREATE_TRANSACTION_KIND, ESCROW_CREATE_TRANSACTION_KIND, ISSUED_ASSET_ID_HEX_LEN,
        MAX_TRANSFER_PUBLIC_KEY_HEX_LEN, MAX_TRANSFER_SIGNATURE_HEX_LEN, NFT_MINT_TRANSACTION_KIND,
        OFFER_CREATE_TRANSACTION_KIND, TRANSFER_TRANSACTION_KIND,
    };

    const TEST_GENESIS_HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn batch_domain(chain_id: &str) -> MempoolBatchDomain {
        MempoolBatchDomain {
            chain_id: chain_id.to_string(),
            genesis_hash: TEST_GENESIS_HASH.to_string(),
            protocol_version: 1,
            root_accounts: false,
            account_verification_units: None,
            fastpay_compact_filings: false,
        }
    }

    fn signed(sequence: u64) -> SignedTransfer {
        SignedTransfer {
            unsigned: UnsignedTransfer {
                everyday_intent: None,
                chain_id: "postfiat-local".to_string(),
                genesis_hash: TEST_GENESIS_HASH.to_string(),
                protocol_version: 1,
                address_namespace: ADDRESS_NAMESPACE.to_string(),
                transaction_kind: TRANSFER_TRANSACTION_KIND.to_string(),
                signature_algorithm_id: "test".to_string(),
                from: "pfsource".to_string(),
                to: "pfdest".to_string(),
                amount: 10,
                fee: 1,
                sequence,
                orchard_deposit_binding: None,
            },
            algorithm_id: "test".to_string(),
            public_key_hex: "00".to_string(),
            signature_hex: "11".to_string(),
        }
    }

    #[test]
    fn direct_owner_budget_accounts_for_both_devices_and_the_successor() {
        use postfiat_types::root_accounts::{EVERYDAY, ROOT, ROOT_VERIFY_FEE};
        for (bytes, work) in [
            (EVERYDAY.signature_len(), 1),
            (ROOT.signature_len(), ROOT_VERIFY_FEE),
            (
                ROOT.signature_len() + EVERYDAY.signature_len(),
                ROOT_VERIFY_FEE + 1,
            ),
            (2 * ROOT.signature_len(), 2 * ROOT_VERIFY_FEE),
        ] {
            assert_eq!(direct_owner_work(2 * bytes), work);
        }
    }

    #[test]
    fn account_work_budget_counts_fee_rechecks_and_both_business_signers() {
        let mut domain = batch_domain("postfiat-local");
        domain.root_accounts = true;
        let mut asset = signed_asset(1);
        asset.unsigned.root_business = Some(postfiat_types::RootBusinessAuthorization {
            epoch: 1,
            everyday_approval: Some(String::new()),
        });
        let batch = TransactionBatch::new_with_asset_transactions(
            "fixture",
            vec![signed(1)],
            vec![],
            vec![asset],
        );
        let cost = 2 * (postfiat_types::root_accounts::ROOT_VERIFY_FEE + 2);
        assert_eq!(account_verification_units(&batch), cost);
        domain.account_verification_units = std::num::NonZeroU32::new(cost as u32 - 1);
        assert!(reference_for_batch(&domain, &batch)
            .unwrap_err()
            .to_string()
            .contains("verification budget"));
        domain.account_verification_units = std::num::NonZeroU32::new(
            (cost + 8 * postfiat_types::root_accounts::ROOT_VERIFY_FEE) as u32,
        );
        assert!(!reference_for_batch(&domain, &batch)
            .unwrap_err()
            .to_string()
            .contains("verification budget"));
    }

    #[test]
    fn paid_and_ticket_edits_have_separate_capacity() {
        use postfiat_types::{AssetTransactionOperation, FastPayGuardEdit};
        let mut domain = batch_domain("postfiat-local");
        domain.root_accounts = true;
        let mut edit = signed_asset(1);
        edit.unsigned.operation = AssetTransactionOperation::SetFastPayGuard(FastPayGuardEdit {
            limit: Some(5),
            epoch: 1,
            enabled: true,
            account: edit.unsigned.source.clone(),
        });
        edit.unsigned.fee = 0;
        let mut paid = edit.clone();
        paid.unsigned.fee = 1000;
        let mut batch = TransactionBatch::new_with_asset_transactions(
            "fixture",
            vec![],
            vec![],
            vec![edit.clone(), paid],
        );
        domain.account_verification_units = std::num::NonZeroU32::new(516);
        assert!(check_account_budget_with_edits(&domain, &batch, |_| true).is_ok());
        assert!(check_account_budget_with_edits(&domain, &batch, |i| i != 0).is_err());
        batch.asset_transactions.push(edit);
        assert!(check_account_budget(&domain, &batch).is_err());
    }

    fn heavy_signed(sequence: u64) -> SignedTransfer {
        let mut transaction = signed(sequence);
        transaction.public_key_hex = "aa".repeat(MAX_TRANSFER_PUBLIC_KEY_HEX_LEN / 2);
        transaction.signature_hex = "bb".repeat(MAX_TRANSFER_SIGNATURE_HEX_LEN / 2);
        transaction
    }

    fn signed_asset(sequence: u64) -> SignedAssetTransaction {
        SignedAssetTransaction {
            unsigned: UnsignedAssetTransaction {
                everyday_intent: None,
                root_business: None,
                chain_id: "postfiat-local".to_string(),
                genesis_hash: TEST_GENESIS_HASH.to_string(),
                protocol_version: 1,
                address_namespace: ADDRESS_NAMESPACE.to_string(),
                transaction_kind: ASSET_CREATE_TRANSACTION_KIND.to_string(),
                signature_algorithm_id: "test".to_string(),
                source: "pfissuer".to_string(),
                fee: 1,
                sequence,
                operation: AssetTransactionOperation::AssetCreate(AssetCreateOperation {
                    issuer: "pfissuer".to_string(),
                    code: "USD".to_string(),
                    version: 1,
                    precision: 6,
                    display_name: String::new(),
                    max_supply: Some(1_000),
                    requires_authorization: false,
                    freeze_enabled: true,
                    clawback_enabled: false,
                }),
            },
            algorithm_id: "test".to_string(),
            public_key_hex: "00".to_string(),
            signature_hex: "11".to_string(),
        }
    }

    fn signed_atomic_swap() -> SignedAtomicSwapTransaction {
        let owner_0 = format!("pf{}", "01".repeat(20));
        let owner_1 = format!("pf{}", "02".repeat(20));
        SignedAtomicSwapTransaction {
            unsigned: UnsignedAtomicSwapTransaction {
                chain_id: "postfiat-local".to_string(),
                genesis_hash: TEST_GENESIS_HASH.to_string(),
                protocol_version: 1,
                address_namespace: ADDRESS_NAMESPACE.to_string(),
                signature_algorithm_id: "test".to_string(),
                rfq_hash: "03".repeat(48),
                market_envelope_hash: "00".repeat(48),
                nav_epoch: 0,
                expires_at_height: 25,
                swap_nonce: "04".repeat(48),
                leg_0: AtomicSwapLeg {
                    everyday_intent: None,
                    root_authority: None,
                    owner: owner_0.clone(),
                    recipient: owner_1.clone(),
                    issuer: format!("pf{}", "05".repeat(20)),
                    asset_id: "06".repeat(48),
                    amount: 10,
                    sequence: 1,
                    fee: 1,
                },
                leg_1: AtomicSwapLeg {
                    everyday_intent: None,
                    root_authority: None,
                    owner: owner_1.clone(),
                    recipient: owner_0.clone(),
                    issuer: format!("pf{}", "07".repeat(20)),
                    asset_id: "08".repeat(48),
                    amount: 20,
                    sequence: 1,
                    fee: 1,
                },
            },
            authorization_0: AtomicSwapAuthorization {
                everyday_approval: None,
                owner: owner_0,
                algorithm_id: "test".to_string(),
                public_key_hex: "09".to_string(),
                signature_hex: "0a".to_string(),
            },
            authorization_1: AtomicSwapAuthorization {
                everyday_approval: None,
                owner: owner_1,
                algorithm_id: "test".to_string(),
                public_key_hex: "0b".to_string(),
                signature_hex: "0c".to_string(),
            },
        }
    }

    fn signed_escrow(sequence: u64) -> SignedEscrowTransaction {
        SignedEscrowTransaction {
            unsigned: UnsignedEscrowTransaction {
                everyday_intent: None,
                root_business: None,
                chain_id: "postfiat-local".to_string(),
                genesis_hash: TEST_GENESIS_HASH.to_string(),
                protocol_version: 1,
                address_namespace: ADDRESS_NAMESPACE.to_string(),
                transaction_kind: ESCROW_CREATE_TRANSACTION_KIND.to_string(),
                signature_algorithm_id: "test".to_string(),
                source: "pfowner".to_string(),
                fee: 1,
                sequence,
                operation: EscrowTransactionOperation::EscrowCreate(EscrowCreateOperation {
                    owner: "pfowner".to_string(),
                    recipient: "pfrecipient".to_string(),
                    asset_id: "PFT".to_string(),
                    amount: 10,
                    condition: "time_lock".to_string(),
                    finish_after: 10,
                    cancel_after: 20,
                }),
            },
            algorithm_id: "test".to_string(),
            public_key_hex: "00".to_string(),
            signature_hex: "11".to_string(),
        }
    }

    fn signed_nft(sequence: u64) -> SignedNftTransaction {
        SignedNftTransaction {
            unsigned: UnsignedNftTransaction {
                everyday_intent: None,
                root_business: None,
                chain_id: "postfiat-local".to_string(),
                genesis_hash: TEST_GENESIS_HASH.to_string(),
                protocol_version: 1,
                address_namespace: ADDRESS_NAMESPACE.to_string(),
                transaction_kind: NFT_MINT_TRANSACTION_KIND.to_string(),
                signature_algorithm_id: "test".to_string(),
                source: "pfissuer".to_string(),
                fee: 1,
                sequence,
                operation: NftTransactionOperation::NftMint(NftMintOperation {
                    issuer: "pfissuer".to_string(),
                    collection_id: "ART".to_string(),
                    serial: 1,
                    owner: "pfowner".to_string(),
                    metadata_hash: "aa".to_string(),
                    metadata_uri: String::new(),
                    flags: 1,
                    collection_flags: 0,
                    issuer_transfer_fee: 0,
                }),
            },
            algorithm_id: "test".to_string(),
            public_key_hex: "00".to_string(),
            signature_hex: "11".to_string(),
        }
    }

    fn signed_offer(sequence: u64) -> SignedOfferTransaction {
        SignedOfferTransaction {
            unsigned: UnsignedOfferTransaction {
                everyday_intent: None,
                root_business: None,
                chain_id: "postfiat-local".to_string(),
                genesis_hash: TEST_GENESIS_HASH.to_string(),
                protocol_version: 1,
                address_namespace: ADDRESS_NAMESPACE.to_string(),
                transaction_kind: OFFER_CREATE_TRANSACTION_KIND.to_string(),
                signature_algorithm_id: "test".to_string(),
                source: "pfowner".to_string(),
                fee: 1,
                sequence,
                operation: OfferTransactionOperation::OfferCreate(OfferCreateOperation {
                    owner: "pfowner".to_string(),
                    taker_gets_asset_id: "PFT".to_string(),
                    taker_gets_amount: 10,
                    taker_pays_asset_id: "01".repeat(ISSUED_ASSET_ID_HEX_LEN / 2),
                    taker_pays_amount: 4,
                    expiration_height: 25,
                }),
            },
            algorithm_id: "test".to_string(),
            public_key_hex: "00".to_string(),
            signature_hex: "11".to_string(),
        }
    }

    #[test]
    fn pre_execution_counts_invalid_attempts_before_authentication() {
        let mut tx = signed(1);
        tx.signature_hex.clear();
        let mut batch = TransactionBatch::new("bad", vec![tx; MAX_BATCH_TRANSACTIONS]);
        assert!(check_pre_execution_budget(&batch).is_ok());
        batch.atomic_swap_transactions.push(signed_atomic_swap());
        assert!(check_pre_execution_budget(&batch).is_err());
        batch.transactions.clear();
        let swap = &mut batch.atomic_swap_transactions[0];
        swap.authorization_1.signature_hex = "0".repeat(MAX_BATCH_PAYLOAD_BYTES);
        assert!(check_pre_execution_budget(&batch).is_err());
    }

    #[test]
    fn builds_deterministic_references() {
        let domain = batch_domain("postfiat-local");
        let first = build_transaction_batch(&domain, vec![signed(1)]).expect("build first");
        let second = build_transaction_batch(&domain, vec![signed(1)]).expect("build second");

        assert_eq!(first.reference, second.reference);
        assert_eq!(
            first.reference.batch_id,
            "71ae23fe7ed18554c5e6f70eb8704fd6c403165c33eb2a8aa646766ff0b7195858072902be0dbf450f2cd88ab9e38608"
        );
        assert_eq!(
            first.reference.payload_hash,
            "f015485c48ecc67a0a3c33770b488e1fc07df57690ef900e1f6151de903757a251ebd008a9eabc48f9d5190c28f5fe8b"
        );
        assert_eq!(first.batch.batch_id, first.reference.batch_id);
        assert_eq!(first.reference.transaction_count, 1);
        verify_batch_payload(&domain, &first.batch, &first.reference).expect("payload available");
    }

    include!("../../types/test_support/invalid_native_init.rs");

    #[test]
    fn native_market_invalid_envelope_is_not_admitted() {
        let mut tx = signed_asset(1);
        tx.unsigned.operation = postfiat_types::AssetTransactionOperation::PftlUniswapRouteInitV2(
            invalid_native_init(&tx.unsigned.source),
        );
        tx.unsigned.transaction_kind = tx.unsigned.operation.transaction_kind().to_owned();
        let domain = batch_domain("postfiat-local");
        let error = validate_asset_transaction_domain(&domain, &tx, 0).unwrap_err();
        assert!(error.to_string().contains("handoff_controller"), "{error}");
        assert!(
            build_mixed_transaction_batch_with_assets(&domain, vec![], vec![], vec![tx],).is_err()
        );
    }

    #[test]
    fn asset_transactions_are_committed_to_batch_reference() {
        let domain = batch_domain("postfiat-local");
        let available = build_mixed_transaction_batch_with_assets(
            &domain,
            Vec::new(),
            Vec::new(),
            vec![signed_asset(1)],
        )
        .expect("asset batch");
        assert_eq!(available.reference.transaction_count, 1);
        assert_eq!(available.batch.asset_transactions.len(), 1);
        assert_eq!(
            reference_for_batch(&domain, &available.batch).expect("reference"),
            available.reference
        );

        let mut tampered = available.batch.clone();
        tampered.asset_transactions[0].unsigned.sequence = 2;
        assert!(reference_for_batch(&domain, &tampered).is_err());
    }

    #[test]
    fn atomic_swap_transactions_use_new_reference_domain_and_cover_signed_bytes() {
        let domain = batch_domain("postfiat-local");
        let available = build_mixed_transaction_batch_with_atomic_swaps(
            &domain,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![signed_atomic_swap()],
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )
        .expect("atomic swap batch");
        assert_eq!(available.reference.transaction_count, 1);
        assert_eq!(available.batch.atomic_swap_transactions.len(), 1);
        assert_eq!(
            reference_for_batch(&domain, &available.batch).expect("reference"),
            available.reference
        );

        let mut amount_tampered = available.batch.clone();
        amount_tampered.atomic_swap_transactions[0]
            .unsigned
            .leg_0
            .amount += 1;
        assert!(reference_for_batch(&domain, &amount_tampered).is_err());

        let mut authorization_tampered = available.batch.clone();
        authorization_tampered.atomic_swap_transactions[0]
            .authorization_0
            .signature_hex = "0d".to_string();
        assert!(reference_for_batch(&domain, &authorization_tampered).is_err());
    }

    #[test]
    fn atomic_swap_batch_keeps_fixed_family_order() {
        let domain = batch_domain("postfiat-local");
        let available = build_mixed_transaction_batch_with_atomic_swaps(
            &domain,
            Vec::new(),
            Vec::new(),
            vec![signed_asset(1)],
            vec![signed_atomic_swap()],
            vec![signed_escrow(1)],
            Vec::new(),
            Vec::new(),
        )
        .expect("mixed atomic swap batch");
        assert_eq!(available.reference.transaction_count, 3);
        let json = serde_json::to_string(&available.batch).expect("serialize mixed batch");
        let asset_index = json.find("asset_transactions").expect("asset family");
        let atomic_index = json
            .find("atomic_swap_transactions")
            .expect("atomic family");
        let escrow_index = json.find("escrow_transactions").expect("escrow family");
        assert!(asset_index < atomic_index && atomic_index < escrow_index);
    }

    #[test]
    fn empty_atomic_swap_family_delegates_to_legacy_reference_path() {
        let domain = batch_domain("postfiat-local");
        let legacy = build_transaction_batch(&domain, vec![signed(1)]).expect("legacy batch");
        let delegated = build_mixed_transaction_batch_with_atomic_swaps(
            &domain,
            vec![signed(1)],
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )
        .expect("delegated legacy batch");
        assert_eq!(delegated, legacy);
        assert!(!serde_json::to_string(&delegated.batch)
            .expect("serialize delegated batch")
            .contains("atomic_swap_transactions"));
    }

    #[test]
    fn escrow_transactions_are_committed_to_batch_reference() {
        let domain = batch_domain("postfiat-local");
        let available = build_mixed_transaction_batch_with_escrows(
            &domain,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![signed_escrow(1)],
        )
        .expect("escrow batch");
        assert_eq!(available.reference.transaction_count, 1);
        assert_eq!(available.batch.escrow_transactions.len(), 1);
        assert_eq!(
            reference_for_batch(&domain, &available.batch).expect("reference"),
            available.reference
        );

        let mut tampered = available.batch.clone();
        tampered.escrow_transactions[0].unsigned.sequence = 2;
        assert!(reference_for_batch(&domain, &tampered).is_err());
    }

    #[test]
    fn nft_transactions_are_committed_to_batch_reference() {
        let domain = batch_domain("postfiat-local");
        let available = build_mixed_transaction_batch_with_nfts(
            &domain,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![signed_nft(1)],
        )
        .expect("nft batch");
        assert_eq!(available.reference.transaction_count, 1);
        assert_eq!(available.batch.nft_transactions.len(), 1);
        assert_eq!(
            reference_for_batch(&domain, &available.batch).expect("reference"),
            available.reference
        );

        let mut tampered = available.batch.clone();
        tampered.nft_transactions[0].unsigned.sequence = 2;
        assert!(reference_for_batch(&domain, &tampered).is_err());
    }

    #[test]
    fn offer_transactions_are_committed_to_batch_reference() {
        let domain = batch_domain("postfiat-local");
        let available = build_mixed_transaction_batch_with_offers(
            &domain,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![signed_offer(1)],
        )
        .expect("offer batch");
        assert_eq!(available.reference.transaction_count, 1);
        assert_eq!(available.batch.offer_transactions.len(), 1);
        assert_eq!(
            reference_for_batch(&domain, &available.batch).expect("reference"),
            available.reference
        );

        let mut tampered = available.batch.clone();
        tampered.offer_transactions[0].unsigned.sequence = 2;
        assert!(reference_for_batch(&domain, &tampered).is_err());
    }

    #[test]
    fn reference_commits_to_chain_domain() {
        let local = build_transaction_batch(&batch_domain("postfiat-local"), Vec::new())
            .expect("local batch");
        let other = build_transaction_batch(&batch_domain("postfiat-other"), Vec::new())
            .expect("other batch");

        assert_ne!(local.reference.payload_hash, other.reference.payload_hash);
        assert_ne!(local.reference.batch_id, other.reference.batch_id);
    }

    #[test]
    fn rejects_tampered_batch_id() {
        let domain = batch_domain("postfiat-local");
        let mut available = build_transaction_batch(&domain, vec![signed(1)]).expect("build batch");
        available.batch.batch_id = "bad".to_string();

        assert!(reference_for_batch(&domain, &available.batch).is_err());
    }

    #[test]
    fn rejects_malformed_batch_domain() {
        let mut domain = batch_domain("postfiat-local");
        domain.chain_id = " ".to_string();
        assert!(build_transaction_batch(&domain, Vec::new()).is_err());

        let mut domain = batch_domain("postfiat-local");
        domain.genesis_hash.clear();
        assert!(build_transaction_batch(&domain, Vec::new()).is_err());

        let mut domain = batch_domain("postfiat-local");
        domain.genesis_hash = "not-a-genesis-hash".to_string();
        assert!(build_transaction_batch(&domain, Vec::new()).is_err());

        let mut domain = batch_domain("postfiat-local");
        domain.protocol_version = 0;
        assert!(build_transaction_batch(&domain, Vec::new()).is_err());
    }

    #[test]
    fn rejects_batches_above_transaction_limit() {
        let domain = batch_domain("postfiat-local");
        let transactions = (0..=MAX_BATCH_TRANSACTIONS)
            .map(|index| signed(index as u64 + 1))
            .collect::<Vec<_>>();

        assert!(build_transaction_batch(&domain, transactions).is_err());
    }

    #[test]
    fn rejects_malformed_batch_transactions() {
        let domain = batch_domain("postfiat-local");
        let mut transaction = signed(1);
        transaction.public_key_hex = "not-lower-hex".to_string();

        assert!(build_transaction_batch(&domain, vec![transaction]).is_err());
    }

    #[test]
    fn rejects_cross_domain_batch_transactions() {
        let domain = batch_domain("postfiat-local");
        let mut transaction = signed(1);
        transaction.unsigned.chain_id = "postfiat-other".to_string();

        assert!(build_transaction_batch(&domain, vec![transaction]).is_err());
    }

    #[test]
    fn rejects_batches_above_payload_limit() {
        let domain = batch_domain("postfiat-local");
        let transactions = (0..100)
            .map(|index| heavy_signed(index as u64 + 1))
            .collect::<Vec<_>>();

        assert!(build_transaction_batch(&domain, transactions).is_err());
    }

    #[test]
    fn heartbeat_batches_have_one_id_per_height_and_carry_nothing() {
        let domain = batch_domain("postfiat-heartbeat-test");
        let first = build_heartbeat_batch(&domain, 7).expect("heartbeat 7");
        let second = build_heartbeat_batch(&domain, 8).expect("heartbeat 8");
        assert_ne!(first.batch.batch_id, second.batch.batch_id);
        assert_eq!(first.reference.transaction_count, 0);
        assert_eq!(
            reference_for_batch(&domain, &first.batch).expect("verifies"),
            first.reference
        );
        // A plain empty batch keeps its old id, and that id differs from any
        // heartbeat id.
        let plain = build_transaction_batch(&domain, Vec::new()).expect("plain empty");
        assert!(plain.batch.heartbeat_height.is_none());
        assert!(!serde_json::to_string(&plain.batch)
            .expect("json")
            .contains("heartbeat_height"));
        assert_ne!(plain.batch.batch_id, first.batch.batch_id);
        // The height is bound into the id and the batch must stay empty.
        let mut moved = first.batch.clone();
        moved.heartbeat_height = Some(9);
        assert!(reference_for_batch(&domain, &moved).is_err());
        let mut loaded = first.batch.clone();
        loaded.transactions.push(signed(1));
        assert!(reference_for_batch(&domain, &loaded).is_err());
        assert!(build_heartbeat_batch(&domain, 0).is_err());
    }

    #[test]
    fn guarded_owned_deposit_charges_root_verification_work_budget() {
        use postfiat_types::root_accounts::{EVERYDAY, ROOT, ROOT_VERIFY_FEE};
        use postfiat_types::{
            FastLanePrimaryOperationV1, FastLanePrimaryTransactionV1, FastSwapChainDomainV1,
            FastSwapOpaqueHashV1, OwnedDepositV1, SignedOwnedDepositV1,
        };
        use std::num::NonZeroU32;

        let mut domain = batch_domain("postfiat-local");
        domain.root_accounts = true;

        let make_batch = |sig_len: usize| {
            let deposit = OwnedDepositV1 {
                everyday_intent: None,
                domain: FastSwapChainDomainV1 {
                    chain_id: domain.chain_id.clone(),
                    genesis_hash: FastSwapOpaqueHashV1([0x11; 48]),
                    protocol_version: domain.protocol_version,
                },
                source_address: "pft_source".to_string(),
                source_pubkey: vec![0x11; EVERYDAY.public_key_len()],
                sequence: 1,
                asset: "PFT".to_string(),
                amount_atoms: 1_000,
                fee_pft: 10,
                destination_owner_pubkey: vec![0x22; EVERYDAY.public_key_len()],
                valid_through_height: 50,
                nonce: [0x44; 32],
            };
            let tx = FastLanePrimaryTransactionV1 {
                operation: FastLanePrimaryOperationV1::OwnedDeposit {
                    signed: SignedOwnedDepositV1 {
                        deposit,
                        algorithm_id: EVERYDAY.algorithm_id().to_string(),
                        signature: vec![0x33; sig_len],
                    },
                },
            };
            let mut batch = TransactionBatch::new("fixture", Vec::new());
            batch.fastlane_primary_transactions.push(tx);
            batch
        };

        let unguarded = make_batch(EVERYDAY.signature_len());
        let guarded = make_batch(EVERYDAY.signature_len() + ROOT.signature_len());

        // Unguarded: 1 everyday verify * 2 = 2 units.
        // Guarded: (1 everyday verify + 128 ROOT verify) * 2 = 258 units.
        assert_eq!(account_verification_units(&unguarded), 2);
        assert_eq!(account_verification_units(&guarded), 258);

        // Two unoccupied protective edit slots reserve 2 * (4 * ROOT_VERIFY_FEE) = 1024 units.
        let reserved_edit_units = (2 * 4 * ROOT_VERIFY_FEE) as u32;
        domain.account_verification_units = NonZeroU32::new(258 + reserved_edit_units);
        assert!(check_account_budget_with_edits(&domain, &guarded, |_| true).is_ok());

        domain.account_verification_units = NonZeroU32::new(257 + reserved_edit_units);
        assert!(check_account_budget_with_edits(&domain, &guarded, |_| true)
            .unwrap_err()
            .to_string()
            .contains("verification budget"));
    }
}

/// Local policy only. Keep a bounded negative cache and temporarily exclude
/// repeat offenders. Only attribute failures to an authenticated principal.
#[derive(Default)]
pub struct ProofAdmission {
    failures: std::collections::VecDeque<(std::time::Instant, String, Option<String>)>,
}

impl ProofAdmission {
    pub fn check(
        &mut self,
        digest: &str,
        principal: Option<&str>,
    ) -> Result<(), AvailabilityError> {
        while self
            .failures
            .front()
            .is_some_and(|(time, _, _)| time.elapsed().as_secs() >= 300)
        {
            self.failures.pop_front();
        }
        if self.failures.iter().any(|(_, id, _)| id == digest) {
            return Err(AvailabilityError::new("known invalid proof"));
        }
        if principal.is_some()
            && self
                .failures
                .iter()
                .filter(|(_, _, who)| who.as_deref() == principal)
                .take(3)
                .count()
                == 3
        {
            return Err(AvailabilityError::new(
                "proof submitter temporarily suspended",
            ));
        }
        Ok(())
    }

    pub fn penalize(&mut self, digest: String, principal: Option<String>) {
        if self.failures.len() == 4096 {
            self.failures.pop_front();
        }
        self.failures
            .push_back((std::time::Instant::now(), digest, principal));
    }
}

/// Admission checks an individual envelope, never the cumulative pending load.
pub fn check_fee_v1(declared: u64, floor: u64, bytes: usize) -> Result<(), AvailabilityError> {
    if bytes > MAX_BATCH_PAYLOAD_BYTES {
        return Err(AvailabilityError::new(
            "transaction exceeds block payload limit",
        ));
    }
    if declared < floor {
        return Err(AvailabilityError::new("rejectedFeeTooLow"));
    }
    Ok(())
}

#[test]
fn fee_schedule_v1_admission_and_repeat_penalty() {
    assert!(check_fee_v1(42057, 42058, 20999).is_err());
    assert!(check_fee_v1(42058, 42058, 20999).is_ok());
    assert!(check_fee_v1(u64::MAX, 1, MAX_BATCH_PAYLOAD_BYTES + 1).is_err());
    let mut gate = ProofAdmission::default();
    for id in ["a", "b", "c"] {
        assert!(gate.check(id, Some("alice")).is_ok());
        gate.penalize(id.into(), Some("alice".into()));
        assert!(gate.check(id, None).is_err());
    }
    assert!(gate.check("d", Some("alice")).is_err());
    assert!(gate.check("d", Some("bob")).is_ok());
}
