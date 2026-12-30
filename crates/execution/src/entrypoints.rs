#[cfg(test)]
use postfiat_crypto_provider::ML_DSA_65_ALGORITHM;
use postfiat_crypto_provider::{
    address_from_public_key, bytes_to_hex, hash_hex, hex_to_bytes, ml_dsa_65_verify,
    signature::{AllowedSchemes, SignatureScheme},
    TX_SIGNATURE_CONTEXT,
};
use postfiat_types::{
    escrow_id, market_ops_asset_id, market_ops_evidence_root, market_ops_reserve_packet_hash,
    market_ops_supply_packet_hash, nav_per_unit_floor_with_unit_scale, nav_redemption_id, nft_id,
    offer_id, pftl_uniswap_non_consumption_proof_hash, pftl_uniswap_return_burn_id_from_fields,
    pfusdc_source_series_id, proof_bounded_nav_cap_checkpoint_hash,
    validate_nav_reserve_collateralization_with_unit_scale, vault_bridge_bucket_id,
    vault_bridge_counted_value_for_asset, vault_bridge_deposit_evidence_root,
    vault_bridge_deposit_observation_root, vault_bridge_route_binding,
    vault_bridge_route_id_for_source, vault_bridge_source_root_for_asset,
    vault_bridge_withdrawal_execution_observation_root,
    vault_bridge_withdrawal_packet_legacy_domainless_evm_digest,
    vault_bridge_withdrawal_packet_legacy_domainless_hash, AssetDefinition,
    AssetOrchardAssetBalance, AssetOrchardPrivatePrimaryIssueActionPayload,
    AssetOrchardPrivatePrimaryRedeemActionPayload, AssetTransactionOperation,
    AtomicSwapAuthorization, AtomicSwapLeg, AtomicSwapLegReceipt, Escrow, EscrowCreateOperation,
    EscrowTransactionOperation, FastIngressVerifierConfigV1, FinalizedMarketOpsEnvelope,
    FxFixReservationV1, FxFixStateV1, Genesis, IssuedPaymentOperation, LedgerState,
    MarketOpsAlignmentParams, MarketOpsEnvelope, MarketOpsFinalizeOperation, MarketOpsMintLimits,
    MarketOpsReserveDeployLimits, MarketOpsVenueObservation, NavAttestor, NavMintAtNavOperation,
    NavProofProfile, NavRedeemSettleOperation, NavRedemption, NavReserveAttestation,
    NavReservePacket, NavReserveSubmitOperation, NavTrackedAsset, NftDefinition,
    NftTransactionOperation, NftTransferOperation, Offer, OfferCreateOperation, OfferFillReceipt,
    OfferTransactionOperation, PftlUniswapConsensusExportPacket, PftlUniswapConsensusReceipt,
    PftlUniswapConsensusReturnImport, PftlUniswapConsensusRouteState,
    PftlUniswapDestinationConsumeOperation, PftlUniswapExportDebitOperation,
    PftlUniswapExportEntitlementV2, PftlUniswapMintPacketV2, PftlUniswapOrderReleaseOperation,
    PftlUniswapOrderReservationV2, PftlUniswapOrderReserveOperation,
    PftlUniswapPrimaryRedeemOperation, PftlUniswapPrimarySubscribeOperation,
    PftlUniswapPrimarySubscribeV2Operation, PftlUniswapRedemptionFundOperation,
    PftlUniswapRefundSourceOperation, PftlUniswapReturnImportOperation,
    PftlUniswapRouteBridgePolicyUpdateOperation, PftlUniswapRouteEpochAdvanceOperation,
    PftlUniswapRouteInitOperation, PftlUniswapRouteInitV2Operation, PftlUniswapRoutePauseOperation,
    PftlUniswapRouteV2State, Receipt, SignedAssetTransaction, SignedAtomicSwapTransaction,
    SignedEscrowTransaction, SignedNftTransaction, SignedOfferTransaction, SignedPaymentV2,
    SignedTransfer, TrustLine, VaultBridgeAllocation, VaultBridgeBucketImpairOperation,
    VaultBridgeBucketState, VaultBridgeBurnToRedeemOperation, VaultBridgeDepositAttestOperation,
    VaultBridgeDepositAttestation, VaultBridgeDepositChallengeOperation,
    VaultBridgeDepositClaimOperation, VaultBridgeDepositEvidence,
    VaultBridgeDepositFinalizeOperation, VaultBridgeDepositObservation,
    VaultBridgeDepositProposeOperation, VaultBridgeDepositRecord,
    VaultBridgeFastIngressLifecycleOperation, VaultBridgeMintFromReceiptsOperation,
    VaultBridgeNavSubscriptionAllocateOperation, VaultBridgeReceipt,
    VaultBridgeReceiptCountOperation, VaultBridgeReceiptSubmitOperation,
    VaultBridgeRedeemSettleOperation, VaultBridgeRedemption,
    VaultBridgeWithdrawalExecutionAttestation, ADDRESS_NAMESPACE, ASSET_BURN_TRANSACTION_KIND,
    ASSET_CLAWBACK_TRANSACTION_KIND, ASSET_CREATE_TRANSACTION_KIND, ESCROW_CANCEL_TRANSACTION_KIND,
    ESCROW_CREATE_TRANSACTION_KIND, ESCROW_FINISH_TRANSACTION_KIND, ESCROW_STATE_CANCELED,
    ESCROW_STATE_FINISHED, ESCROW_STATE_OPEN, ETHEREUM_MAINNET_CHAIN_ID, ETHEREUM_SEPOLIA_CHAIN_ID,
    FX_FIX_PAUSE_TRANSACTION_KIND_V1, FX_FIX_REGISTER_TRANSACTION_KIND_V1,
    FX_FIX_RESERVATION_CREATE_TRANSACTION_KIND_V1, FX_FIX_RESERVATION_RELEASE_TRANSACTION_KIND_V1,
    FX_FIX_RESERVATION_STATE_ACTIVE, FX_FIX_RESERVATION_STATE_FILLED,
    FX_FIX_RESERVATION_STATE_RELEASED, ISSUED_PAYMENT_TRANSACTION_KIND,
    MARKET_OPS_FINALIZE_TRANSACTION_KIND, MARKET_OPS_POLICY_REGISTER_TRANSACTION_KIND,
    MAX_ACTIVE_FX_FIX_RESERVATIONS_PER_FIX, MAX_DEX_CROSSES_PER_TRANSACTION,
    MAX_FX_FIX_RESERVATIONS, MAX_FX_FIX_STATES, MAX_NAV_ATTESTATIONS_PER_PACKET,
    MAX_PFTL_UNISWAP_PRICING_AGE_BLOCKS, MAX_PFTL_UNISWAP_ROUTES_PER_NATIVE_ISSUER,
    MAX_YOLO_TARGET_RECEIPTS, MAX_YOLO_TARGET_REGISTRATIONS, NAV_ASSET_REGISTER_TRANSACTION_KIND,
    NAV_ATTESTOR_REGISTER_TRANSACTION_KIND, NAV_EPOCH_FINALIZE_TRANSACTION_KIND,
    NAV_HALT_TRANSACTION_KIND, NAV_MINT_AT_NAV_TRANSACTION_KIND, NAV_PROFILE_ID_HEX_LEN,
    NAV_PROFILE_REGISTER_TRANSACTION_KIND, NAV_PROFILE_VERIFIER_LEDGER_TRANSPARENT,
    NAV_PROFILE_VERIFIER_MULTI_FETCH, NAV_PROFILE_VERIFIER_SP1_ARBITRUM_BONDED_V1,
    NAV_PROFILE_VERIFIER_SP1_ARBITRUM_FINALITY_V1, NAV_PROFILE_VERIFIER_SP1_ARC_FINALITY_V1,
    NAV_PROFILE_VERIFIER_SP1_GROTH16, NAV_REDEEM_AT_NAV_TRANSACTION_KIND,
    NAV_REDEEM_SETTLE_TRANSACTION_KIND, NAV_REDEMPTION_STATE_PENDING, NAV_REDEMPTION_STATE_SETTLED,
    NAV_RESERVE_ATTEST_TRANSACTION_KIND, NAV_RESERVE_CHALLENGE_TRANSACTION_KIND,
    NAV_RESERVE_STATE_CHALLENGED, NAV_RESERVE_STATE_FINALIZED, NAV_RESERVE_STATE_SUBMITTED,
    NAV_RESERVE_SUBMIT_TRANSACTION_KIND, NFT_BURN_TRANSACTION_KIND,
    NFT_COLLECTION_FLAG_BURN_LOCKED, NFT_COLLECTION_FLAG_TRANSFER_LOCKED, NFT_FLAG_TRANSFERABLE,
    NFT_MINT_TRANSACTION_KIND, NFT_TRANSFER_TRANSACTION_KIND, OFFER_CANCEL_TRANSACTION_KIND,
    OFFER_CREATE_TRANSACTION_KIND, OFFER_OBJECT_RESERVE, OFFER_STATE_CANCELED, OFFER_STATE_FILLED,
    OFFER_STATE_OPEN, PAYMENT_V2_TRANSACTION_KIND,
    PFTL_UNISWAP_DESTINATION_CONSUME_TRANSACTION_KIND, PFTL_UNISWAP_EXPORT_DEBIT_TRANSACTION_KIND,
    PFTL_UNISWAP_EXPORT_STATUS_DESTINATION_CONSUMED, PFTL_UNISWAP_EXPORT_STATUS_SOURCE_DEBITED,
    PFTL_UNISWAP_EXPORT_STATUS_SOURCE_REFUNDED, PFTL_UNISWAP_EXTERNAL_PACKET_SCHEMA_V2,
    PFTL_UNISWAP_ORDER_RELEASE_TRANSACTION_KIND, PFTL_UNISWAP_ORDER_RESERVE_TRANSACTION_KIND,
    PFTL_UNISWAP_ORDER_STATUS_CONSUMED, PFTL_UNISWAP_ORDER_STATUS_RELEASED,
    PFTL_UNISWAP_ORDER_STATUS_RESERVED, PFTL_UNISWAP_PRIMARY_REDEEM_TRANSACTION_KIND,
    PFTL_UNISWAP_PRIMARY_SUBSCRIBE_TRANSACTION_KIND,
    PFTL_UNISWAP_PRIMARY_SUBSCRIBE_V2_TRANSACTION_KIND,
    PFTL_UNISWAP_REDEMPTION_FUND_TRANSACTION_KIND, PFTL_UNISWAP_REFUND_SOURCE_TRANSACTION_KIND,
    PFTL_UNISWAP_RETURN_IMPORT_TRANSACTION_KIND, PFTL_UNISWAP_RETURN_STATUS_IMPORTED,
    PFTL_UNISWAP_ROUTE_BRIDGE_POLICY_UPDATE_TRANSACTION_KIND,
    PFTL_UNISWAP_ROUTE_EPOCH_ADVANCE_TRANSACTION_KIND, PFTL_UNISWAP_ROUTE_FAMILY_PRIMARY_MINT,
    PFTL_UNISWAP_ROUTE_INIT_TRANSACTION_KIND, PFTL_UNISWAP_ROUTE_INIT_V2_TRANSACTION_KIND,
    PFTL_UNISWAP_ROUTE_PAUSE_TRANSACTION_KIND, PFTL_UNISWAP_ROUTE_SCHEMA_V2,
    SOURCE_PROOF_KIND_SP1_ETHEREUM_FINALITY_V1, TRANSFER_TRANSACTION_KIND,
    TRUST_SET_TRANSACTION_KIND, VAULT_BRIDGE_ALLOCATION_PURPOSE_NAV_SUBSCRIPTION,
    VAULT_BRIDGE_ALLOCATION_PURPOSE_REDEMPTION, VAULT_BRIDGE_ALLOCATION_PURPOSE_SUPPLY,
    VAULT_BRIDGE_BUCKET_IMPAIR_TRANSACTION_KIND, VAULT_BRIDGE_BUCKET_STATUS_ACTIVE,
    VAULT_BRIDGE_BUCKET_STATUS_IMPAIRED, VAULT_BRIDGE_BUCKET_STATUS_PAUSED,
    VAULT_BRIDGE_BURN_TO_REDEEM_TRANSACTION_KIND, VAULT_BRIDGE_CLAIM_TYPE_BRIDGE_DEPOSIT,
    VAULT_BRIDGE_DEPOSIT_ATTEST_TRANSACTION_KIND, VAULT_BRIDGE_DEPOSIT_CHALLENGE_TRANSACTION_KIND,
    VAULT_BRIDGE_DEPOSIT_CLAIM_TRANSACTION_KIND, VAULT_BRIDGE_DEPOSIT_FINALIZE_TRANSACTION_KIND,
    VAULT_BRIDGE_DEPOSIT_PROPOSE_TRANSACTION_KIND, VAULT_BRIDGE_DEPOSIT_SOURCE_DOMAIN_PREFIX,
    VAULT_BRIDGE_DEPOSIT_STATUS_CHALLENGED, VAULT_BRIDGE_DEPOSIT_STATUS_FINALIZED,
    VAULT_BRIDGE_DEPOSIT_STATUS_PENDING, VAULT_BRIDGE_FAST_INGRESS_LIFECYCLE_TRANSACTION_KIND,
    VAULT_BRIDGE_MINT_FROM_RECEIPTS_TRANSACTION_KIND,
    VAULT_BRIDGE_NAV_SUBSCRIPTION_ALLOCATE_TRANSACTION_KIND,
    VAULT_BRIDGE_PROFILE_SOURCE_CLASS_PREFIX, VAULT_BRIDGE_RECEIPT_COUNT_TRANSACTION_KIND,
    VAULT_BRIDGE_RECEIPT_STATUS_COUNTED, VAULT_BRIDGE_RECEIPT_STATUS_FINALIZED,
    VAULT_BRIDGE_RECEIPT_STATUS_IMPAIRED, VAULT_BRIDGE_RECEIPT_STATUS_PENDING,
    VAULT_BRIDGE_RECEIPT_STATUS_REJECTED, VAULT_BRIDGE_RECEIPT_STATUS_RETIRED,
    VAULT_BRIDGE_RECEIPT_SUBMIT_TRANSACTION_KIND, VAULT_BRIDGE_REDEEM_SETTLE_TRANSACTION_KIND,
    VAULT_BRIDGE_REDEMPTION_STATE_PENDING, VAULT_BRIDGE_REDEMPTION_STATE_SETTLED,
    VAULT_BRIDGE_UNIT,
};
use verification::verify as verify_signature;

#[cfg(test)]
use postfiat_types::{
    PftlUniswapPrimaryMarketPolicyV2, PFTL_UNISWAP_A666_ISSUE_MULTIPLIER_BPS,
    PFTL_UNISWAP_A666_REDEEM_MULTIPLIER_BPS, PFTL_UNISWAP_BPS_DENOMINATOR,
    PFTL_UNISWAP_TRUST_CLASS_BFT_CHECKPOINT, PFTL_UNISWAP_TRUST_CLASS_TRUSTLESS_FINALITY,
    VAULT_BRIDGE_ROUTE_ETHEREUM_MAINNET_USDC_V1, VAULT_BRIDGE_ROUTE_ETHEREUM_MAINNET_WETH_V1,
    VAULT_BRIDGE_ROUTE_ETHEREUM_SEPOLIA_USDC_V1,
};

pub const CRATE_PURPOSE: &str = "deterministic state transition and receipts";
pub const MIN_TRANSFER_FEE: u64 = 1;
pub const TRANSFER_FEE_BYTE_QUANTUM: usize = 512;
pub const TRANSFER_FEE_PER_QUANTUM: u64 = 1;
pub const ACCOUNT_RESERVE: u64 = 10;
pub const TRANSFER_ACCOUNT_CREATION_FEE: u64 = 10;
pub const ASSET_DEFINITION_STATE_EXPANSION_FEE: u64 = 20;
pub const TRUSTLINE_STATE_EXPANSION_FEE: u64 = 10;
pub const ESCROW_STATE_EXPANSION_FEE: u64 = 10;
pub const NFT_STATE_EXPANSION_FEE: u64 = 10;
pub const OFFER_STATE_EXPANSION_FEE: u64 = 10;
pub const YOLO_TARGET_REGISTRATION_STATE_EXPANSION_FEE: u64 = 10;
pub const YOLO_TARGET_RECEIPT_STATE_EXPANSION_FEE: u64 = 10;
pub const OFFER_MATCH_CROSS_FEE: u64 = 1;
pub const NATIVE_PFT_ESCROW_ASSET_ID: &str = postfiat_types::NATIVE_PFT_ASSET;
// Historical reserved sink address. Fees burn at execution and are not credited here.
pub const FEE_COLLECTOR_ADDRESS: &str = "pffee000000000000000000000000000000000000";

#[derive(Debug, Clone, PartialEq, Eq)]
struct OfferApplyOutcome {
    receipt_code: &'static str,
    offer_id: Option<String>,
    fills: Vec<OfferFillReceipt>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OfferMatchPlan {
    fills: Vec<OfferFillPlan>,
    taker_gets_remaining: u64,
    taker_pays_remaining: u64,
    taker_sell_refund: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OfferFillPlan {
    maker_offer_index: usize,
    maker_sends_amount: u64,
    taker_sends_amount: u64,
}

fn account_schemes(genesis: &Genesis, root_control: bool) -> AllowedSchemes {
    #[cfg(feature = "new-devnet-accounts")]
    if genesis.root_account_hash.is_some() && !root_control {
        return AllowedSchemes::new(
            postfiat_types::root_accounts::EVERYDAY,
            &[postfiat_types::root_accounts::SUCCESSOR],
        )
        .expect("account schemes are built");
    }
    AllowedSchemes::new(genesis.account_signature_scheme(root_control), &[])
        .expect("genesis selects a supported account scheme")
}

#[derive(Clone, Copy)]
enum AccountAuthError {
    SenderMismatch,
    BadSignature,
    #[cfg_attr(not(feature = "new-devnet-accounts"), allow(dead_code))]
    Retired,
}
impl AccountAuthError {
    fn receipt(self, id: String, mismatch: &'static str) -> Receipt {
        match self {
            Self::Retired => Receipt::rejected(
                id,
                "everyday_scheme_retired",
                "everyday authorization retired",
            ),
            Self::SenderMismatch => Receipt::rejected(id, "sender_mismatch", mismatch),
            Self::BadSignature => {
                Receipt::rejected(id, "bad_signature", "signature verification failed")
            }
        }
    }
}

#[cfg(feature = "new-devnet-accounts")]
fn verify_appointed_key(
    scheme: SignatureScheme,
    account: &postfiat_types::Account,
    public_key: &[u8],
    domain: &[u8],
    message: &[u8],
    signature: &[u8],
) -> Result<(), AccountAuthError> {
    let appointment = account
        .root_authority
        .as_ref()
        .ok_or(AccountAuthError::SenderMismatch)?;
    if appointment.epoch == 0
        || appointment.everyday_scheme != scheme.algorithm_id()
        || account.public_key_hex.as_deref() != Some(bytes_to_hex(public_key).as_str())
    {
        return Err(AccountAuthError::SenderMismatch);
    }
    verify_signature(
        scheme,
        public_key,
        &postfiat_types::root_accounts::everyday_lane_context(domain, appointment.epoch),
        message,
        signature,
    )
    .map_err(|_| AccountAuthError::BadSignature)
}

/// The primary lane supplies its existing application domain in addition to the appointment epoch.
pub fn verify_lane_account(
    ledger: &LedgerState,
    sender: &str,
    algorithm: &str,
    public_key: &[u8],
    domain: &[u8],
    message: &[u8],
    signature: &[u8],
) -> bool {
    #[cfg(feature = "new-devnet-accounts")]
    return postfiat_types::root_accounts::everyday_scheme(algorithm).is_some_and(|scheme| {
        ledger.account(sender).is_some_and(|a| {
            verify_appointed_key(scheme, a, public_key, domain, message, signature).is_ok()
        })
    });
    #[cfg(not(feature = "new-devnet-accounts"))]
    {
        let _ = (
            ledger, sender, algorithm, public_key, domain, message, signature,
        );
        false
    }
}

/// Check the same signed appointment for execution, admission preview and fee claims.
fn everyday_intent_matches(
    supplied: Option<postfiat_types::root_accounts::EverydayIntent>,
    chain_hash: Option<postfiat_types::root_accounts::ChainHash>,
    ledger: &LedgerState,
    source: &str,
    algorithm: &str,
) -> bool {
    use postfiat_types::root_accounts::{everyday_scheme, RootAddress};
    if !cfg!(feature = "new-devnet-accounts")
        || everyday_scheme(algorithm).is_none()
        || !RootAddress::is_canonical(source)
    {
        return supplied.is_none();
    }
    let intent = supplied.unwrap_or_default();
    chain_hash == Some(intent.chain_hash)
        && ledger
            .account(source)
            .and_then(|account| account.root_authority.as_ref())
            .is_some_and(|auth| auth.epoch == intent.epoch && intent.epoch != 0)
}

/// Authenticate an existing transaction preimage against the authority selected in genesis.
#[allow(clippy::too_many_arguments)]
fn verify_account_signature(
    genesis: &Genesis,
    ledger: &LedgerState,
    sender: &str,
    scheme: SignatureScheme,
    public_key: &[u8],
    signing_bytes: &[u8],
    signature: &[u8],
    height: Option<u64>,
) -> Result<(), AccountAuthError> {
    use AccountAuthError::{BadSignature, SenderMismatch};
    #[cfg(feature = "new-devnet-accounts")]
    if let Some(hash) = genesis.root_account_hash {
        use postfiat_types::root_accounts::{RootAddress, EVERYDAY, ROOT};
        let account = ledger.account(sender).ok_or(SenderMismatch)?;
        if scheme == EVERYDAY || scheme == postfiat_types::root_accounts::SUCCESSOR {
            let active = height.map_or_else(
                || scheme == EVERYDAY && ledger.everyday_cutoff().is_none(),
                |h| ledger.allows_appointment(scheme, h),
            );
            if !active {
                return Err(AccountAuthError::Retired);
            }
            return verify_appointed_key(
                scheme,
                account,
                public_key,
                &[],
                signing_bytes,
                signature,
            );
        }
        let root = public_key.try_into().map_err(|_| SenderMismatch)?;
        if scheme != ROOT
            || RootAddress::derive(hash, root).to_string() != sender
            || account
                .root_authority
                .as_ref()
                .is_some_and(|a| a.root_public_key_hex != bytes_to_hex(public_key))
        {
            return Err(SenderMismatch);
        }
        // The envelope carries the immutable address key for intent IDs.
        // Only the signing root committed at this epoch can authorize it.
        let active = account
            .root_authority
            .as_ref()
            .map(|a| hex_to_bytes(a.active_root()))
            .transpose()
            .map_err(|_| SenderMismatch)?;
        return crate::root_accounts::verify_control_signature(
            active.as_deref().unwrap_or(public_key),
            signing_bytes,
            signature,
        )
        .then_some(())
        .ok_or(BadSignature);
    }
    let _ = (genesis, ledger, height);
    if address_from_public_key(public_key) != sender {
        return Err(SenderMismatch);
    }
    verify_signature(
        scheme,
        public_key,
        TX_SIGNATURE_CONTEXT,
        signing_bytes,
        signature,
    )
    .map_err(|_| BadSignature)
}

fn everyday_asset_needs_root(
    ledger: &LedgerState,
    op: &AssetTransactionOperation,
    height: u64,
) -> bool {
    use AssetTransactionOperation::*;
    match op {
        FundProtection(_)
        | ExternalLaneReleaseV1(_)
        | BridgeHoldClaim(_)
        | SolanaBridgeProof(_)
        | PftlUniswapDestinationConsume(_)
        | PftlUniswapRefundSource(_)
        | PftlUniswapReturnImport(_) => false,
        VaultBridgeDepositClaim(claim) => ledger
            .vault_bridge_deposit(&claim.asset_id, &claim.evidence_root)
            .is_none_or(|record| record.evidence.pftl_recipient != claim.recipient),
        PftlUniswapOrderRelease(release) => ledger
            .pftl_uniswap_routes
            .iter()
            .find(|route| route.route_id == release.route_id)
            .and_then(|route| route.v2.as_ref())
            .and_then(|v2| {
                v2.active_reservations
                    .get(&release.reservation_id)
                    .map(|r| r.expires_at_height)
                    .or_else(|| {
                        v2.export_entitlements
                            .get(&release.reservation_id)
                            .map(|r| r.expires_at_height)
                    })
            })
            .is_none_or(|expiry| height <= expiry),
        _ => true,
    }
}

fn check_guarded_debit(
    genesis: &Genesis,
    source: &mut postfiat_types::Account,
    height: u64,
    native: u128,
    discretionary: bool,
) -> Result<(), &'static str> {
    if genesis.root_account_hash.is_some() && discretionary && source.spending_guard_enabled() {
        return Err("guard_requires_root");
    }
    meter_native_debit(genesis, source, Some(height), native)
}

/// Track an everyday-authorized native debit on the committing account.
fn meter_native_debit(
    genesis: &Genesis,
    payer: &mut postfiat_types::Account,
    height: Option<u64>,
    amount: u128,
) -> Result<(), &'static str> {
    if genesis.root_account_hash.is_none() {
        return Ok(());
    }
    let auth = payer
        .root_authority
        .as_mut()
        .ok_or("missing_account_authority")?;
    let width = genesis
        .account_window_blocks
        .map_or(100, |width| width.get());
    // Heightless projections retain the current window. Consensus supplies the block height.
    let height = match height {
        Some(h) if h != 0 => h,
        _ => auth
            .spending
            .window
            .checked_mul(width)
            .and_then(|h| h.checked_add(1))
            .ok_or("bad_guard_height")?,
    };
    auth.spending = auth.spending.after_debit(height, width, amount)?;
    Ok(())
}

pub fn execute_transfer(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transfer: &SignedTransfer,
) -> Receipt {
    execute_transfer_checked(
        genesis,
        ledger,
        transfer,
        None,
        &account_schemes(genesis, false),
        false,
    )
}

/// Executes the burn-sink funding transfer of a native Orchard deposit.
///
/// This is the only entry point that accepts a transfer carrying a signed
/// `orchard_deposit_binding`. It must be called solely from atomic Orchard
/// deposit application, which checks the binding against the Orchard action
/// and commits the debit together with the shielded note. Every other transfer
/// path refuses a bound transfer, so it can never be executed on its own.
pub fn execute_orchard_deposit_funding_transfer(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transfer: &SignedTransfer,
) -> Receipt {
    execute_transfer_checked(
        genesis,
        ledger,
        transfer,
        None,
        &account_schemes(genesis, false),
        true,
    )
}

/// Executes a `transparent_transfer` under an explicit [`AllowedSchemes`] set.
///
/// With [`AllowedSchemes::default()`] (`{ML-DSA-65}`), this is identical to
/// [`execute_transfer`].
pub fn execute_transfer_with_allowed_schemes(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transfer: &SignedTransfer,
    allowed_schemes: &AllowedSchemes,
) -> Receipt {
    #[cfg(feature = "new-devnet-accounts")]
    if genesis.root_account_hash.is_some() {
        return execute_transfer(genesis, ledger, transfer);
    }
    execute_transfer_checked(genesis, ledger, transfer, None, allowed_schemes, false)
}

/// Executes a `transparent_transfer` with the governed destination-memo rule.
/// A transfer has no memo field, so once `require_memo_activation_height` is
/// reached it is rejected (`destination_memo_required`) when the recipient
/// requires a memo. Before activation this is exactly `execute_transfer`.
pub fn execute_transfer_with_compatibility(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transfer: &SignedTransfer,
    block_height: u64,
    compatibility: AssetExecutionRules<'_>,
) -> Receipt {
    let compatibility = compatibility.without_bridge_bindings();
    let allowed_schemes = account_schemes(genesis, false);
    if compatibility.recipient_format_active(block_height)
        && transfer
            .validate_with_allowed_schemes(&allowed_schemes)
            .is_ok()
    {
        if let Some((code, message)) = destination_address_rejection_for_genesis(
            genesis,
            &transfer_destination_addresses(transfer),
        ) {
            return Receipt::rejected(transfer_tx_id(transfer), code, message);
        }
    }
    execute_transfer_checked(
        genesis,
        ledger,
        transfer,
        Some((block_height, compatibility)),
        &allowed_schemes,
        false,
    )
}

fn execute_transfer_checked(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transfer: &SignedTransfer,
    destination_memo_rule: Option<(u64, AssetExecutionCompatibility)>,
    allowed_schemes: &AllowedSchemes,
    orchard_deposit_funding: bool,
) -> Receipt {
    audit_ledger_fixture!(
        ledger,
        "execute_transfer_checked",
        execute_transfer_checked(
            genesis,
            ledger,
            transfer,
            destination_memo_rule,
            allowed_schemes,
            orchard_deposit_funding
        )
    );
    let tx_id = transfer_tx_id(transfer);

    if let Err(error) = transfer.validate_with_allowed_schemes(allowed_schemes) {
        return Receipt::rejected(tx_id, "bad_transfer_envelope", error);
    }
    if genesis.root_account_hash.is_some() {
        if let Some((code, message)) = destination_address_rejection_for_genesis(
            genesis,
            &transfer_destination_addresses(transfer),
        ) {
            return Receipt::rejected(tx_id, code, message);
        }
    }

    if transfer.unsigned.chain_id != genesis.chain_id {
        return Receipt::rejected(
            tx_id,
            "wrong_chain",
            format!(
                "expected chain `{}`, got `{}`",
                genesis.chain_id, transfer.unsigned.chain_id
            ),
        );
    }

    let expected_genesis_hash = genesis_hash(genesis);
    if transfer.unsigned.genesis_hash != expected_genesis_hash {
        return Receipt::rejected(
            tx_id,
            "wrong_genesis",
            format!(
                "expected genesis `{expected_genesis_hash}`, got `{}`",
                transfer.unsigned.genesis_hash
            ),
        );
    }

    if transfer.unsigned.protocol_version != genesis.protocol_version {
        return Receipt::rejected(
            tx_id,
            "wrong_protocol_version",
            format!(
                "expected protocol version {}, got {}",
                genesis.protocol_version, transfer.unsigned.protocol_version
            ),
        );
    }

    if !everyday_intent_matches(
        transfer.unsigned.everyday_intent,
        genesis.root_account_hash,
        ledger,
        &transfer.unsigned.from,
        &transfer.algorithm_id,
    ) {
        return Receipt::rejected(
            tx_id,
            "sender_mismatch",
            "account intent differs from the current appointment",
        );
    }
    if transfer.unsigned.address_namespace != ADDRESS_NAMESPACE {
        return Receipt::rejected(
            tx_id,
            "wrong_address_namespace",
            format!(
                "expected address namespace `{ADDRESS_NAMESPACE}`, got `{}`",
                transfer.unsigned.address_namespace
            ),
        );
    }

    if transfer.unsigned.transaction_kind != TRANSFER_TRANSACTION_KIND {
        return Receipt::rejected(
            tx_id,
            "wrong_transaction_kind",
            format!(
                "expected transaction kind `{TRANSFER_TRANSACTION_KIND}`, got `{}`",
                transfer.unsigned.transaction_kind
            ),
        );
    }

    // A bound transfer pays for one signed Orchard note. Executed on its own it
    // would burn the sender's funds without creating that note, so it is only
    // accepted as the burn-sink funding leg of atomic Orchard deposit application.
    if transfer.unsigned.orchard_deposit_binding.is_some()
        && !(orchard_deposit_funding && transfer.unsigned.to == FEE_COLLECTOR_ADDRESS)
    {
        return Receipt::rejected(
            tx_id,
            "orchard_deposit_binding_unexpected",
            "orchard_deposit_binding is only valid inside an atomic Orchard deposit",
        );
    }

    let scheme = match allowed_schemes.parse(&transfer.unsigned.signature_algorithm_id) {
        Ok(scheme) => scheme,
        Err(error) => {
            return Receipt::rejected(tx_id, error.code(), error.to_string());
        }
    };

    if transfer.algorithm_id != transfer.unsigned.signature_algorithm_id {
        return Receipt::rejected(
            tx_id,
            "signature_algorithm_mismatch",
            "signed envelope algorithm does not match signed payload",
        );
    }

    if transfer.unsigned.amount == 0 {
        return Receipt::rejected(tx_id, "zero_amount", "transfer amount must be nonzero");
    }

    let state_expansion_fee = transfer_state_expansion_fee(ledger, transfer);
    let minimum_fee = if destination_memo_rule
        .is_some_and(|(h, rules)| rules.fee_schedule_v1_for_genesis(genesis, h))
    {
        let Some(fee) = signed_fee_v1(
            serde_json::to_vec(transfer),
            TxFamily::TransparentTransfer,
            &transfer.algorithm_id,
            false,
            state_expansion_fee,
            state_expansion_fee > 0,
        ) else {
            return Receipt::rejected(tx_id, "fee_overflow", "invalid v1 fee metrics");
        };
        fee
    } else {
        minimum_transfer_fee_for_ledger(ledger, transfer)
    };
    if transfer.unsigned.fee < minimum_fee {
        return Receipt::rejected(
            tx_id,
            "fee_too_low",
            format!("minimum transfer fee is {minimum_fee}"),
        )
        .with_fee_policy_and_state_expansion(
            0,
            0,
            minimum_fee,
            ACCOUNT_RESERVE,
            state_expansion_fee,
        );
    }

    let public_key = match hex_to_bytes(&transfer.public_key_hex) {
        Ok(public_key) => public_key,
        Err(error) => {
            return Receipt::rejected(tx_id, "bad_public_key", error.to_string());
        }
    };
    let signature = match hex_to_bytes(&transfer.signature_hex) {
        Ok(signature) => signature,
        Err(error) => {
            return Receipt::rejected(tx_id, "bad_signature", error.to_string());
        }
    };

    if let Err(error) = verify_account_signature(
        genesis,
        ledger,
        &transfer.unsigned.from,
        scheme,
        &public_key,
        &transfer.unsigned.signing_bytes(),
        &signature,
        destination_memo_rule.map(|r| r.0),
    ) {
        return error.receipt(tx_id, "sender address does not match public key");
    }

    let Some(sender) = ledger.account(&transfer.unsigned.from) else {
        return Receipt::rejected(tx_id, "missing_sender", "sender account does not exist");
    };

    if let Some(sender_public_key_hex) = sender.public_key_hex.as_deref() {
        if sender_public_key_hex != transfer.public_key_hex.as_str() {
            return Receipt::rejected(
                tx_id,
                "sender_key_mismatch",
                "sender public key does not match ledger account",
            );
        }
    }

    apply_verified_transfer(genesis, ledger, &transfer.unsigned, &transfer.public_key_hex,
        tx_id, destination_memo_rule, minimum_fee, state_expansion_fee)
}

// Shared after authentication. Reference payments already have a bound key.
#[allow(clippy::too_many_arguments)]
fn apply_verified_transfer(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    unsigned: &postfiat_types::UnsignedTransfer,
    public_key_hex: &str,
    tx_id: String,
    destination_memo_rule: Option<(u64, AssetExecutionCompatibility)>,
    minimum_fee: u64,
    state_expansion_fee: u64,
) -> Receipt {
    let Some(sender) = ledger.account(&unsigned.from) else {
        return Receipt::rejected(tx_id, "missing_sender", "sender account does not exist");
    };
    let Some(expected_sequence) = sender.sequence.checked_add(1) else {
        return Receipt::rejected(tx_id, "sequence_overflow", "sender sequence is exhausted");
    };
    if unsigned.sequence != expected_sequence {
        return Receipt::rejected(
            tx_id,
            "bad_sequence",
            format!(
                "expected sequence {expected_sequence}, got {}",
                unsigned.sequence
            ),
        );
    }

    if let Some((block_height, compatibility)) = destination_memo_rule {
        if let Err((code, message)) = require_destination_memo(
            ledger,
            &unsigned.to,
            0,
            compatibility,
            block_height,
        ) {
            return Receipt::rejected(tx_id, code, message).with_fee_policy_and_state_expansion(
                0,
                0,
                minimum_fee,
                ACCOUNT_RESERVE,
                state_expansion_fee,
            );
        }
    }

    let total_debit = match unsigned.amount.checked_add(unsigned.fee) {
        Some(total) => total,
        None => return Receipt::rejected(tx_id, "amount_overflow", "amount plus fee overflowed"),
    };

    if sender.balance < total_debit {
        return Receipt::rejected(
            tx_id,
            "insufficient_funds",
            "sender balance is too low for amount plus fee",
        );
    }

    let sender_after_debit = sender.balance - total_debit;
    let recipient_base = if unsigned.to == unsigned.from {
        sender_after_debit
    } else {
        ledger
            .account(&unsigned.to)
            .map(|account| account.balance)
            .unwrap_or_default()
    };
    let Some(recipient_after_credit) = recipient_base.checked_add(unsigned.amount) else {
        return Receipt::rejected(
            tx_id,
            "balance_overflow",
            "recipient balance would overflow",
        )
        .with_fee_policy_and_state_expansion(
            0,
            0,
            minimum_fee,
            ACCOUNT_RESERVE,
            state_expansion_fee,
        );
    };

    let sender_final_balance = if unsigned.from == unsigned.to {
        recipient_after_credit
    } else {
        sender_after_debit
    };
    if let Some(message) = account_reserve_violation(&unsigned.from, sender_final_balance)
    {
        return Receipt::rejected(tx_id, "below_account_reserve", message)
            .with_fee_policy_and_state_expansion(
                0,
                0,
                minimum_fee,
                ACCOUNT_RESERVE,
                state_expansion_fee,
            );
    }

    if unsigned.to != unsigned.from {
        if let Some(message) =
            account_reserve_violation(&unsigned.to, recipient_after_credit)
        {
            return Receipt::rejected(tx_id, "below_account_reserve", message)
                .with_fee_policy_and_state_expansion(
                    0,
                    0,
                    minimum_fee,
                    ACCOUNT_RESERVE,
                    state_expansion_fee,
                );
        }
    }

    let Some(sender) = ledger.account_mut(&unsigned.from) else {
        return Receipt::rejected(
            tx_id,
            "missing_sender",
            "sender account does not exist before state mutation",
        );
    };
    if let Err(code) = meter_native_debit(
        genesis,
        sender,
        destination_memo_rule.map(|r| r.0),
        u128::from(total_debit),
    ) {
        return Receipt::rejected(tx_id, code, "payment exceeds the account spending policy");
    }
    if sender.public_key_hex.is_none() {
        sender.public_key_hex = Some(public_key_hex.to_owned());
    }
    sender.balance = sender_after_debit;
    sender.sequence = expected_sequence;

    let recipient = ledger.ensure_account(&unsigned.to);
    recipient.balance = recipient_after_credit;

    Receipt::accepted(tx_id, "transfer applied; fee burned").with_fee_policy_and_state_expansion(
        unsigned.fee,
        unsigned.fee,
        minimum_fee,
        ACCOUNT_RESERVE,
        state_expansion_fee,
    )
}

pub fn execute_payment_v2(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    payment: &SignedPaymentV2,
) -> Receipt {
    execute_payment_v2_checked(genesis, ledger, payment, None)
}

/// Executes a `payment_v2` with the governed destination-memo rule: once
/// `require_memo_activation_height` is reached, a payment without memos to an
/// account that requires one is rejected (`destination_memo_required`).
/// Before activation this is exactly `execute_payment_v2`.
pub fn execute_payment_v2_with_compatibility(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    payment: &SignedPaymentV2,
    block_height: u64,
    compatibility: AssetExecutionRules<'_>,
) -> Receipt {
    let compatibility = compatibility.without_bridge_bindings();
    if compatibility.recipient_format_active(block_height)
        && payment
            .validate_with_allowed_schemes(&account_schemes(genesis, false))
            .is_ok()
    {
        if let Some((code, message)) = destination_address_rejection_for_genesis(
            genesis,
            &payment_v2_destination_addresses(payment),
        ) {
            return Receipt::rejected(payment_v2_tx_id(payment), code, message);
        }
    }
    execute_payment_v2_checked(
        genesis,
        ledger,
        payment,
        Some((block_height, compatibility)),
    )
}

fn execute_payment_v2_checked(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    payment: &SignedPaymentV2,
    destination_memo_rule: Option<(u64, AssetExecutionCompatibility)>,
) -> Receipt {
    audit_ledger_fixture!(
        ledger,
        "execute_payment_v2_checked",
        execute_payment_v2_checked(genesis, ledger, payment, destination_memo_rule)
    );
    let tx_id = payment_v2_tx_id(payment);

    if let Err(error) = payment.validate_with_allowed_schemes(&account_schemes(genesis, false)) {
        return Receipt::rejected(tx_id, "bad_payment_envelope", error);
    }
    if genesis.root_account_hash.is_some() {
        if let Some((code, message)) = destination_address_rejection_for_genesis(
            genesis,
            &payment_v2_destination_addresses(payment),
        ) {
            return Receipt::rejected(tx_id, code, message);
        }
    }

    if payment.unsigned.chain_id != genesis.chain_id {
        return Receipt::rejected(
            tx_id,
            "wrong_chain",
            format!(
                "expected chain `{}`, got `{}`",
                genesis.chain_id, payment.unsigned.chain_id
            ),
        );
    }

    let expected_genesis_hash = genesis_hash(genesis);
    if payment.unsigned.genesis_hash != expected_genesis_hash {
        return Receipt::rejected(
            tx_id,
            "wrong_genesis",
            format!(
                "expected genesis `{expected_genesis_hash}`, got `{}`",
                payment.unsigned.genesis_hash
            ),
        );
    }

    if payment.unsigned.protocol_version != genesis.protocol_version {
        return Receipt::rejected(
            tx_id,
            "wrong_protocol_version",
            format!(
                "expected protocol version {}, got {}",
                genesis.protocol_version, payment.unsigned.protocol_version
            ),
        );
    }

    if !everyday_intent_matches(
        payment.unsigned.everyday_intent,
        genesis.root_account_hash,
        ledger,
        &payment.unsigned.from,
        &payment.algorithm_id,
    ) {
        return Receipt::rejected(
            tx_id,
            "sender_mismatch",
            "account intent differs from the current appointment",
        );
    }
    if payment.unsigned.address_namespace != ADDRESS_NAMESPACE {
        return Receipt::rejected(
            tx_id,
            "wrong_address_namespace",
            format!(
                "expected address namespace `{ADDRESS_NAMESPACE}`, got `{}`",
                payment.unsigned.address_namespace
            ),
        );
    }

    if payment.unsigned.transaction_kind != PAYMENT_V2_TRANSACTION_KIND {
        return Receipt::rejected(
            tx_id,
            "wrong_transaction_kind",
            format!(
                "expected transaction kind `{PAYMENT_V2_TRANSACTION_KIND}`, got `{}`",
                payment.unsigned.transaction_kind
            ),
        );
    }

    let scheme =
        match account_schemes(genesis, false).parse(&payment.unsigned.signature_algorithm_id) {
            Ok(scheme) => scheme,
            Err(error) => return Receipt::rejected(tx_id, error.code(), error.to_string()),
        };

    if payment.algorithm_id != payment.unsigned.signature_algorithm_id {
        return Receipt::rejected(
            tx_id,
            "signature_algorithm_mismatch",
            "signed envelope algorithm does not match signed payload",
        );
    }

    let state_expansion_fee = payment_v2_state_expansion_fee(ledger, payment);
    let minimum_fee = if destination_memo_rule
        .is_some_and(|(h, rules)| rules.fee_schedule_v1_for_genesis(genesis, h))
    {
        let Some(fee) = signed_fee_v1(
            serde_json::to_vec(payment),
            TxFamily::TransparentTransfer,
            &payment.algorithm_id,
            false,
            state_expansion_fee,
            state_expansion_fee > 0,
        ) else {
            return Receipt::rejected(tx_id, "fee_overflow", "invalid v1 fee metrics");
        };
        fee
    } else {
        minimum_payment_v2_fee_for_ledger(ledger, payment)
    };
    if payment.unsigned.fee < minimum_fee {
        return Receipt::rejected(
            tx_id,
            "fee_too_low",
            format!("minimum payment fee is {minimum_fee}"),
        )
        .with_fee_policy_and_state_expansion(
            0,
            0,
            minimum_fee,
            ACCOUNT_RESERVE,
            state_expansion_fee,
        );
    }

    let public_key = match hex_to_bytes(&payment.public_key_hex) {
        Ok(public_key) => public_key,
        Err(error) => {
            return Receipt::rejected(tx_id, "bad_public_key", error.to_string());
        }
    };
    let signature = match hex_to_bytes(&payment.signature_hex) {
        Ok(signature) => signature,
        Err(error) => {
            return Receipt::rejected(tx_id, "bad_signature", error.to_string());
        }
    };

    if let Err(error) = verify_account_signature(
        genesis,
        ledger,
        &payment.unsigned.from,
        scheme,
        &public_key,
        &payment.unsigned.signing_bytes(),
        &signature,
        destination_memo_rule.map(|r| r.0),
    ) {
        return error.receipt(tx_id, "sender address does not match public key");
    }

    let Some(sender) = ledger.account(&payment.unsigned.from) else {
        return Receipt::rejected(tx_id, "missing_sender", "sender account does not exist");
    };

    if let Some(sender_public_key_hex) = sender.public_key_hex.as_deref() {
        if sender_public_key_hex != payment.public_key_hex.as_str() {
            return Receipt::rejected(
                tx_id,
                "sender_key_mismatch",
                "sender public key does not match ledger account",
            );
        }
    }

    let Some(expected_sequence) = sender.sequence.checked_add(1) else {
        return Receipt::rejected(tx_id, "sequence_overflow", "sender sequence is exhausted");
    };
    if payment.unsigned.sequence != expected_sequence {
        return Receipt::rejected(
            tx_id,
            "bad_sequence",
            format!(
                "expected sequence {expected_sequence}, got {}",
                payment.unsigned.sequence
            ),
        );
    }

    if let Some((block_height, compatibility)) = destination_memo_rule {
        if let Err((code, message)) = require_destination_memo(
            ledger,
            &payment.unsigned.to,
            payment.unsigned.memos.len(),
            compatibility,
            block_height,
        ) {
            return Receipt::rejected(tx_id, code, message).with_fee_policy_and_state_expansion(
                0,
                0,
                minimum_fee,
                ACCOUNT_RESERVE,
                state_expansion_fee,
            );
        }
    }

    let total_debit = match payment.unsigned.amount.checked_add(payment.unsigned.fee) {
        Some(total) => total,
        None => return Receipt::rejected(tx_id, "amount_overflow", "amount plus fee overflowed"),
    };

    if sender.balance < total_debit {
        return Receipt::rejected(
            tx_id,
            "insufficient_funds",
            "sender balance is too low for amount plus fee",
        );
    }

    let sender_after_debit = sender.balance - total_debit;
    let recipient_base = if payment.unsigned.to == payment.unsigned.from {
        sender_after_debit
    } else {
        ledger
            .account(&payment.unsigned.to)
            .map(|account| account.balance)
            .unwrap_or_default()
    };
    let Some(recipient_after_credit) = recipient_base.checked_add(payment.unsigned.amount) else {
        return Receipt::rejected(
            tx_id,
            "balance_overflow",
            "recipient balance would overflow",
        )
        .with_fee_policy_and_state_expansion(
            0,
            0,
            minimum_fee,
            ACCOUNT_RESERVE,
            state_expansion_fee,
        );
    };

    let sender_final_balance = if payment.unsigned.from == payment.unsigned.to {
        recipient_after_credit
    } else {
        sender_after_debit
    };
    if let Some(message) = account_reserve_violation(&payment.unsigned.from, sender_final_balance) {
        return Receipt::rejected(tx_id, "below_account_reserve", message)
            .with_fee_policy_and_state_expansion(
                0,
                0,
                minimum_fee,
                ACCOUNT_RESERVE,
                state_expansion_fee,
            );
    }

    if payment.unsigned.to != payment.unsigned.from {
        if let Some(message) =
            account_reserve_violation(&payment.unsigned.to, recipient_after_credit)
        {
            return Receipt::rejected(tx_id, "below_account_reserve", message)
                .with_fee_policy_and_state_expansion(
                    0,
                    0,
                    minimum_fee,
                    ACCOUNT_RESERVE,
                    state_expansion_fee,
                );
        }
    }

    let Some(sender) = ledger.account_mut(&payment.unsigned.from) else {
        return Receipt::rejected(
            tx_id,
            "missing_sender",
            "sender account does not exist before state mutation",
        );
    };
    if let Err(code) = meter_native_debit(
        genesis,
        sender,
        destination_memo_rule.map(|r| r.0),
        u128::from(total_debit),
    ) {
        return Receipt::rejected(tx_id, code, "payment exceeds the account spending policy");
    }
    if sender.public_key_hex.is_none() {
        sender.public_key_hex = Some(payment.public_key_hex.clone());
    }
    sender.balance = sender_after_debit;
    sender.sequence = expected_sequence;

    let recipient = ledger.ensure_account(&payment.unsigned.to);
    recipient.balance = recipient_after_credit;

    Receipt::accepted(tx_id, "payment_v2 applied; fee burned").with_fee_policy_and_state_expansion(
        payment.unsigned.fee,
        payment.unsigned.fee,
        minimum_fee,
        ACCOUNT_RESERVE,
        state_expansion_fee,
    )
}

pub fn execute_asset_transaction(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedAssetTransaction,
    block_height: u64,
) -> Receipt {
    let tx_id = asset_transaction_tx_id(transaction);
    let signing_bytes = transaction.unsigned.signing_bytes();
    execute_asset_transaction_with_checked_preimage(
        genesis,
        ledger,
        transaction,
        block_height,
        tx_id,
        &signing_bytes,
        // The bare entry passes the genesis activation only, not a governed
        // one; it stays safe because it never applies an export: one that
        // passes the earlier checks is refused for missing governed caps
        // (`external_lane_export_needs_governed_caps`), pinned by the node test
        // `external_lane_export_is_halted_under_a_zero_active_cap`.
        AssetExecutionCompatibility::strict().with_external_lane_export_root_activation_height(
            genesis.external_lane_export_root_activation_height,
        ),
        &[],
        0,
        None,
    )
}

#[cfg(test)]
pub(crate) fn execute_asset_transaction_with_unverified_pftl_uniswap_fixture(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedAssetTransaction,
    block_height: u64,
) -> Receipt {
    execute_asset_transaction_with_compatibility(
        genesis,
        ledger,
        transaction,
        block_height,
        AssetExecutionCompatibility::strict().with_unverified_pftl_uniswap_bridge_fixture(),
    )
}

pub fn execute_asset_transaction_with_compatibility(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedAssetTransaction,
    block_height: u64,
    compatibility: AssetExecutionRules<'_>,
) -> Receipt {
    execute_asset_transaction_with_compatibility_and_orchard(
        genesis,
        ledger,
        transaction,
        block_height,
        compatibility,
        &[],
    )
}

pub fn execute_asset_transaction_with_compatibility_and_orchard(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedAssetTransaction,
    block_height: u64,
    compatibility: AssetExecutionRules<'_>,
    orchard_balances: &[AssetOrchardAssetBalance],
) -> Receipt {
    let tx_id = asset_transaction_tx_id(transaction);
    let signing_bytes = transaction.unsigned.signing_bytes();
    execute_asset_transaction_with_checked_preimage(
        genesis,
        ledger,
        transaction,
        block_height,
        tx_id,
        &signing_bytes,
        compatibility,
        orchard_balances,
        0,
        None,
    )
}

pub fn execute_asset_transaction_with_replay_preimage(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedAssetTransaction,
    block_height: u64,
    tx_id: String,
    signing_bytes: &[u8],
) -> Receipt {
    execute_asset_transaction_with_checked_preimage(
        genesis,
        ledger,
        transaction,
        block_height,
        tx_id,
        signing_bytes,
        AssetExecutionCompatibility::strict(),
        &[],
        0,
        None,
    )
}

pub fn execute_asset_transaction_with_replay_preimage_and_compatibility(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedAssetTransaction,
    block_height: u64,
    tx_id: String,
    signing_bytes: &[u8],
    compatibility: AssetExecutionRules<'_>,
) -> Receipt {
    execute_asset_transaction_with_checked_preimage(
        genesis,
        ledger,
        transaction,
        block_height,
        tx_id,
        signing_bytes,
        compatibility,
        &[],
        0,
        None,
    )
}

pub fn execute_asset_transaction_with_replay_compatibility(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedAssetTransaction,
    block_height: u64,
    compatibility: AssetExecutionRules<'_>,
) -> Receipt {
    let tx_id = asset_transaction_tx_id(transaction);
    let signing_bytes = transaction.unsigned.signing_bytes();
    execute_asset_transaction_with_checked_preimage(
        genesis,
        ledger,
        transaction,
        block_height,
        tx_id,
        &signing_bytes,
        compatibility,
        &[],
        0,
        None,
    )
}

/// Debit leg of an atomic AssetOrchard ingress. The caller credits the matching
/// Orchard amount before publishing either trial state.
pub fn execute_asset_orchard_ingress_burn(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedAssetTransaction,
    height: u64,
    compatibility: AssetExecutionRules<'_>,
) -> Receipt {
    execute_asset_orchard_ingress_burn_with_delivery(
        genesis,
        ledger,
        transaction,
        height,
        compatibility,
        None,
    )
}

pub fn execute_asset_orchard_ingress_burn_with_delivery(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedAssetTransaction,
    height: u64,
    compatibility: AssetExecutionRules<'_>,
    delivery: Option<&str>,
) -> Receipt {
    let paired_credit = match &transaction.unsigned.operation {
        AssetTransactionOperation::AssetBurn(burn)
            if solana_exit_series_bucket_at(genesis, ledger, &burn.asset_id, height).is_some() =>
        {
            burn.amount
        }
        _ => 0,
    };
    execute_asset_transaction_with_checked_preimage(
        genesis,
        ledger,
        transaction,
        height,
        asset_transaction_tx_id(transaction),
        &transaction.unsigned.signing_bytes(),
        compatibility,
        &[],
        paired_credit,
        delivery,
    )
}

#[allow(clippy::too_many_arguments)]
fn execute_asset_transaction_with_checked_preimage(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedAssetTransaction,
    block_height: u64,
    tx_id: String,
    signing_bytes: &[u8],
    compatibility: AssetExecutionRules<'_>,
    orchard_balances: &[AssetOrchardAssetBalance],
    paired_orchard_credit: u64,
    orchard_delivery: Option<&str>,
) -> Receipt {
    let compatibility = compatibility.with_fee_schedule_v1_genesis(genesis);
    let v1 = compatibility.fee_schedule_v1_active(block_height);
    let bridge_rules = compatibility;
    let compatibility = compatibility.without_bridge_bindings();
    audit_ledger_fixture!(
        ledger,
        transaction.unsigned.operation.transaction_kind(),
        execute_asset_transaction_with_checked_preimage_and_orchard_delivery(
            genesis,
            ledger,
            transaction,
            block_height,
            tx_id.clone(),
            signing_bytes,
            bridge_rules,
            orchard_balances,
            paired_orchard_credit,
            orchard_delivery
        )
    );
    if !everyday_intent_matches(
        transaction.unsigned.everyday_intent,
        genesis.root_account_hash,
        ledger,
        &transaction.unsigned.source,
        &transaction.algorithm_id,
    ) {
        return Receipt::rejected(
            tx_id,
            "sender_mismatch",
            "account intent differs from the current appointment",
        );
    }

    if let AssetTransactionOperation::AssetBurn(burn) = &transaction.unsigned.operation {
        // Chains without root accounts carry no signed delivery below the
        // `orchard_deposit_binding_v1` height; keep refusing one there.
        if burn.orchard_delivery.as_deref() != orchard_delivery
            || (orchard_delivery.is_some()
                && genesis.root_account_hash.is_none()
                && !compatibility.orchard_deposit_binding_v1_active(genesis, block_height))
        {
            return Receipt::rejected(
                tx_id,
                "orchard_delivery_mismatch",
                "burn requires the signed Orchard delivery",
            );
        }
    }
    if (transaction.unsigned.root_business.is_some()
        || transaction.unsigned.operation.requires_root_profile())
        && genesis.root_account_hash.is_none()
    {
        return Receipt::rejected(tx_id, "root_profile_inactive", "root profile is inactive");
    }
    let allow_legacy_vault_bridge_consume_supply_operator =
        !compatibility.bridge_verification_rules_active(block_height);
    if let Err(error) = transaction.validate_for_account_schemes(
        allow_legacy_vault_bridge_consume_supply_operator,
        &account_schemes(genesis, transaction.unsigned.uses_root_authority()),
    ) {
        let code = match &transaction.unsigned.operation {
            AssetTransactionOperation::AssetClawback(op)
                if op
                    .offer_ids
                    .len()
                    .saturating_add(op.escrow_ids.len())
                    .saturating_add(usize::from(op.include_bridge_hold))
                    > postfiat_types::MAX_CLAWBACK_LOCKED_TARGETS =>
            {
                "clawback_target_limit_exceeded"
            }
            AssetTransactionOperation::PftlUniswapRefundSource(op)
                if op.cancellation_heights().is_err() =>
            {
                "pftl_uniswap_cancel_heights_invalid"
            }
            AssetTransactionOperation::PftlUniswapRefundSource(op)
                if compatibility.bridge_cancel_v2_active_for_genesis(genesis, block_height)
                    && op.external_event_proof.as_ref().is_some_and(|proof| {
                        proof
                            .checkpoint_certificate
                            .validate_canonical_order()
                            .is_err()
                    }) =>
            {
                "invalid_pftl_uniswap_ethereum_checkpoint"
            }
            AssetTransactionOperation::PftlUniswapRefundSource(op)
                if compatibility.bridge_cancel_v2_active_for_genesis(genesis, block_height)
                    && op
                        .external_event_proof
                        .as_ref()
                        .is_some_and(|proof| proof.receipt_proof.validate_bounds().is_err()) =>
            {
                "invalid_pftl_uniswap_ethereum_receipt_proof"
            }
            AssetTransactionOperation::PftlUniswapExportDebit(op)
                if op.settlement_value_atoms == Some(0)
                    && compatibility.bridge_cancel_v2_active_for_genesis(genesis, block_height)
                    && ledger
                        .pftl_uniswap_route(&op.route_id)
                        .is_some_and(|route| {
                            route.ethereum_verification_policy.is_some()
                                && ledger
                                    .pftl_uniswap_receipts
                                    .lineage_height(route)
                                    .is_some_and(|h| {
                                        compatibility
                                            .bridge_cancel_v2_active_for_genesis(genesis, h)
                                    })
                        }) =>
            {
                "pftl_uniswap_cancel_settlement_missing"
            }
            _ => "bad_asset_transaction_envelope",
        };
        return Receipt::rejected(tx_id, code, error);
    }

    if genesis.root_account_hash.is_some() || compatibility.recipient_format_active(block_height) {
        if let Some((code, message)) = destination_address_rejection_for_genesis(
            genesis,
            &asset_transaction_destination_addresses(transaction),
        ) {
            return Receipt::rejected(tx_id, code, message);
        }
    }

    if transaction.unsigned.chain_id != genesis.chain_id {
        return Receipt::rejected(
            tx_id,
            "wrong_chain",
            format!(
                "expected chain `{}`, got `{}`",
                genesis.chain_id, transaction.unsigned.chain_id
            ),
        );
    }

    let expected_genesis_hash = genesis_hash(genesis);
    if transaction.unsigned.genesis_hash != expected_genesis_hash {
        return Receipt::rejected(
            tx_id,
            "wrong_genesis",
            format!(
                "expected genesis `{expected_genesis_hash}`, got `{}`",
                transaction.unsigned.genesis_hash
            ),
        );
    }

    if transaction.unsigned.protocol_version != genesis.protocol_version {
        return Receipt::rejected(
            tx_id,
            "wrong_protocol_version",
            format!(
                "expected protocol version {}, got {}",
                genesis.protocol_version, transaction.unsigned.protocol_version
            ),
        );
    }

    if transaction.unsigned.address_namespace != ADDRESS_NAMESPACE {
        return Receipt::rejected(
            tx_id,
            "wrong_address_namespace",
            format!(
                "expected address namespace `{ADDRESS_NAMESPACE}`, got `{}`",
                transaction.unsigned.address_namespace
            ),
        );
    }

    let scheme = match account_schemes(genesis, transaction.unsigned.uses_root_authority())
        .parse(&transaction.unsigned.signature_algorithm_id)
    {
        Ok(scheme) => scheme,
        Err(error) => return Receipt::rejected(tx_id, error.code(), error.to_string()),
    };

    if transaction.algorithm_id != transaction.unsigned.signature_algorithm_id {
        return Receipt::rejected(
            tx_id,
            "signature_algorithm_mismatch",
            "signed envelope algorithm does not match signed payload",
        );
    }

    let public_key = match hex_to_bytes(&transaction.public_key_hex) {
        Ok(public_key) => public_key,
        Err(error) => return Receipt::rejected(tx_id, "bad_public_key", error.to_string()),
    };
    let signature = match hex_to_bytes(&transaction.signature_hex) {
        Ok(signature) => signature,
        Err(error) => return Receipt::rejected(tx_id, "bad_signature", error.to_string()),
    };

    if genesis.root_account_hash.is_some()
        && ledger.everyday_retired(block_height)
        && matches!(&transaction.unsigned.operation, AssetTransactionOperation::AppointEverydayKey(op) | AssetTransactionOperation::ReplaceEverydayKey(op) if op.everyday_scheme.is_none())
    {
        return Receipt::rejected(
            tx_id,
            "everyday_scheme_retired",
            "appointment requires an active scheme",
        );
    }
    let prepaid = transaction.unsigned.fee == 0
        && ledger
            .account(&transaction.unsigned.source)
            .is_some_and(|source| transaction.unsigned.operation.has_prepaid_edit(source));
    let preflight = if v1 {
        if asset_fee_family_v1(&transaction.unsigned.operation).is_none() {
            return Receipt::rejected(
                tx_id,
                "unsupported_fee_family",
                "unlisted v1 proof or certificate",
            );
        }
        let reserve = asset_transaction_state_expansion_fee_with_compatibility(
            ledger,
            transaction,
            block_height,
            compatibility,
        );
        let Some(minimum) = asset_fee_v1(transaction, reserve) else {
            return Receipt::rejected(tx_id, "fee_overflow", "invalid v1 asset metrics");
        };
        let minimum = if prepaid { 0 } else { minimum };
        if transaction.unsigned.fee < minimum {
            return Receipt::rejected(
                tx_id,
                "fee_too_low",
                format!("minimum asset transaction fee is {minimum}"),
            )
            .with_fee_policy_and_state_expansion(
                0,
                0,
                minimum,
                ACCOUNT_RESERVE,
                reserve,
            );
        }
        // A historical replay preimage cannot authorize a different proof.
        if asset_fee_family_v1(&transaction.unsigned.operation) == Some(TxFamily::Sp1Groth16Asset)
            && (signing_bytes != transaction.unsigned.signing_bytes()
                || tx_id != asset_transaction_tx_id(transaction))
        {
            return Receipt::rejected(
                tx_id,
                "bad_signature",
                "v1 requires the canonical proof preimage",
            );
        }
        if let AssetTransactionOperation::NavReserveSubmit(op) = &transaction.unsigned.operation {
            if ledger
                .nav_proof_profile(&op.proof_profile)
                .is_some_and(|profile| {
                    profile.verifier_kind == NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1
                })
            {
                if let Some(asset) = ledger.asset_definition(&op.asset_id) {
                    let Some(scale) = 10_u128.checked_pow(asset.precision.into()) else {
                        return Receipt::rejected(
                            tx_id,
                            "bad_nav_asset_precision",
                            "nav asset precision scale would overflow",
                        );
                    };
                    if let Err((code, message)) = check_reserve_nav_floor(op, scale) {
                        return Receipt::rejected(tx_id, code, message);
                    }
                }
            }
        }
        Some((minimum, reserve))
    } else {
        None
    };
    let control = transaction.unsigned.root_epoch();
    if let Some(expected_epoch) = control {
        let auth = ledger
            .account(&transaction.unsigned.source)
            .and_then(|a| a.root_authority.as_ref());
        if auth.map_or(0, |a| a.epoch) != expected_epoch
            || auth.map_or(0, |a| a.root_sequence()).checked_add(1)
                != Some(transaction.unsigned.sequence)
        {
            return Receipt::rejected(tx_id, "bad_key_epoch", "root sequence or epoch mismatch");
        }
    }
    if let Err(error) = verify_account_signature(
        genesis,
        ledger,
        &transaction.unsigned.source,
        scheme,
        &public_key,
        signing_bytes,
        &signature,
        Some(block_height),
    ) {
        return error.receipt(tx_id, "asset transaction source does not match public key");
    }

    let Some(source) = ledger.account(&transaction.unsigned.source) else {
        return Receipt::rejected(tx_id, "missing_sender", "source account does not exist");
    };

    #[cfg(feature = "new-devnet-accounts")]
    if let Some(auth) = &transaction.unsigned.root_business {
        if let Err(code) = root_accounts::verify_business(ledger, transaction, auth, block_height) {
            return Receipt::rejected(tx_id, code, "account business authorization refused");
        }
    }

    if let Some(source_public_key_hex) = source.public_key_hex.as_deref() {
        if !transaction.unsigned.uses_root_authority()
            && source_public_key_hex != transaction.public_key_hex.as_str()
        {
            return Receipt::rejected(
                tx_id,
                "sender_key_mismatch",
                "source public key does not match ledger account",
            );
        }
    }

    let Some(expected_sequence) = control
        .map_or(source.sequence, |_| {
            source
                .root_authority
                .as_ref()
                .map_or(0, |a| a.root_sequence())
        })
        .checked_add(1)
    else {
        return Receipt::rejected(tx_id, "sequence_overflow", "source sequence is exhausted");
    };
    if transaction.unsigned.sequence != expected_sequence {
        return Receipt::rejected(
            tx_id,
            "bad_sequence",
            format!(
                "expected sequence {expected_sequence}, got {}",
                transaction.unsigned.sequence
            ),
        );
    }

    let (minimum_fee, state_expansion_fee) = preflight.unwrap_or_else(|| {
        (
            minimum_asset_transaction_fee_for_ledger_with_compatibility(
                ledger,
                transaction,
                block_height,
                compatibility,
            ),
            asset_transaction_state_expansion_fee_with_compatibility(
                ledger,
                transaction,
                block_height,
                compatibility,
            ),
        )
    });
    let spendable_charge = transaction
        .unsigned
        .operation
        .spendable_fee(source, transaction.unsigned.fee);
    let protected_charge = transaction.unsigned.fee - spendable_charge;
    if transaction.unsigned.fee < minimum_fee && !prepaid {
        return Receipt::rejected(
            tx_id,
            "fee_too_low",
            format!("minimum asset transaction fee is {minimum_fee}"),
        )
        .with_fee_policy_and_state_expansion(
            0,
            0,
            minimum_fee,
            ACCOUNT_RESERVE,
            state_expansion_fee,
        );
    }

    if source.balance < spendable_charge {
        return Receipt::rejected(
            tx_id,
            "insufficient_funds",
            "source balance is too low for fee",
        );
    }
    let source_after_fee = source.balance - spendable_charge;
    if let Some(message) = account_reserve_violation(&transaction.unsigned.source, source_after_fee)
        .filter(|_| {
            transaction.unsigned.root_business.is_some()
                || control.is_none()
                || spendable_charge != 0
        })
    {
        return Receipt::rejected(tx_id, "below_account_reserve", message)
            .with_fee_policy_and_state_expansion(
                0,
                0,
                minimum_fee,
                ACCOUNT_RESERVE,
                state_expansion_fee,
            );
    }

    let mut next_ledger = ledger.clone();
    let Some(source) = next_ledger.account_mut(&transaction.unsigned.source) else {
        return Receipt::rejected(
            tx_id,
            "missing_sender",
            "source account does not exist before state mutation",
        );
    };
    if source.public_key_hex.is_none() && control.is_none() {
        source.public_key_hex = Some(transaction.public_key_hex.clone());
    }
    source.balance = source_after_fee;
    if control.is_none() {
        let op = &transaction.unsigned.operation;
        let native = u128::from(transaction.unsigned.fee)
            + match op {
                AssetTransactionOperation::FundProtection(funding) => u128::from(funding.amount),
                AssetTransactionOperation::NavReserveChallenge(op) => u128::from(op.bond),
                AssetTransactionOperation::NavAttestorRegister(op) => u128::from(op.bond),
                AssetTransactionOperation::VaultBridgeDepositChallenge(op) => u128::from(op.bond),
                _ => 0,
            };
        if let Err(code) = check_guarded_debit(
            genesis,
            source,
            block_height,
            native,
            genesis.root_account_hash.is_some()
                && everyday_asset_needs_root(ledger, op, block_height),
        ) {
            return Receipt::rejected(tx_id, code, "account spending policy");
        }
        source.sequence = expected_sequence;
    } else if let Some(authority) = &mut source.root_authority {
        authority.protection_fees -= protected_charge;
    }

    let mut reserve_proof = None;
    let reject = |code: &'static str, message: String| {
        let code = if v1 && code == "sp1_proof_invalid" {
            "invalid_proof"
        } else if v1
            && matches!(
                transaction.unsigned.operation,
                AssetTransactionOperation::NavReserveSubmit(_)
            )
        {
            // A minimum on the receipt tells the node to consume proof units.
            return Receipt::rejected(tx_id.clone(), code, message);
        } else {
            code
        };
        Receipt::rejected(tx_id.clone(), code, message).with_fee_policy_and_state_expansion(
            0,
            0,
            minimum_fee,
            ACCOUNT_RESERVE,
            state_expansion_fee,
        )
    };
    let mut bridge_hold_events = Vec::new();
    if let Err((code, message)) = apply_asset_operation(
        genesis,
        ledger,
        &mut next_ledger,
        transaction,
        block_height,
        bridge_rules,
        orchard_balances,
        &mut bridge_hold_events,
        &mut reserve_proof,
    )
    .and_then(|()| {
        if postfiat_types::solana_exit::release_height(
            &genesis.chain_id,
            &transaction.unsigned.genesis_hash,
        )
        .is_some_and(|h| block_height >= h)
        {
            // Orchard is unchanged during transparent execution, so it cancels
            // in the delta. The paired ingress credits its signed burn amount.
            let second = postfiat_types::solana_exit::second_release_active(
                &genesis.chain_id,
                &transaction.unsigned.genesis_hash,
                block_height,
            );
            let before = SolanaExitAccounting::read(&genesis.chain_id, ledger, &[], second)?;
            let mut after =
                SolanaExitAccounting::read(&genesis.chain_id, &next_ledger, &[], second)?;
            if let AssetTransactionOperation::AssetBurn(burn) = &transaction.unsigned.operation {
                after.credit(&burn.asset_id, paired_orchard_credit)?;
            }
            before.verify_change(&after)?;
        }
        Ok(())
    }) {
        return reject(code, message);
    }
    if control.is_some() {
        #[cfg(feature = "new-devnet-accounts")]
        if transaction.unsigned.root_business.is_some() {
            let payer = next_ledger
                .account_mut(&transaction.unsigned.source)
                .expect("existing payer");
            root_accounts::bind_recovered_account(payer, &transaction.public_key_hex, block_height);
        }
        let auth = next_ledger
            .account_mut(&transaction.unsigned.source)
            .and_then(|a| a.root_authority.as_mut())
            .expect("successful root operation binds authority");
        auth.root_sequence = (expected_sequence != auth.epoch).then_some(expected_sequence);
    }
    if let Err(error) = next_ledger.validate_asset_state(&genesis.chain_id) {
        return reject("invalid_asset_state", error);
    }
    if compatibility.reject_legacy_domainless_withdrawal_packet_state {
        if let Some(error) = legacy_domainless_withdrawal_packet_state_error(&next_ledger) {
            return reject("invalid_asset_state", error);
        }
    }
    if let Err(error) = next_ledger.validate_nav_state(&genesis.chain_id) {
        return reject("invalid_nav_state", error);
    }
    // Only the trial ledger has used the unverified public values. Nothing
    // becomes visible until the proof authenticates those exact bytes.
    if let Some(proof) = reserve_proof {
        if let Err((code, message)) = proof.verify() {
            return reject(code, message);
        }
    }

    *ledger = next_ledger;
    let mut receipt = Receipt::accepted(tx_id, "asset transaction applied; fee burned")
        .with_fee_policy_and_state_expansion(
            transaction.unsigned.fee,
            transaction.unsigned.fee,
            minimum_fee,
            ACCOUNT_RESERVE,
            state_expansion_fee,
        );
    if !bridge_hold_events.is_empty() {
        receipt = receipt.with_bridge_hold_events(bridge_hold_events);
    }
    receipt
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AtomicSwapOwnerPreparation {
    height: u64,
    spending: Option<postfiat_types::root_accounts::SpendingMeter>,
    balance_after_fee: u64,
    pre_sequence: u64,
}

pub fn execute_atomic_swap_transaction(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedAtomicSwapTransaction,
    block_height: u64,
) -> Receipt {
    execute_atomic_swap_transaction_with_compatibility(
        genesis,
        ledger,
        transaction,
        block_height,
        AssetExecutionCompatibility::strict().with_atomic_swap_activation_height(None),
    )
}

pub fn execute_atomic_swap_transaction_with_compatibility(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedAtomicSwapTransaction,
    block_height: u64,
    compatibility: AssetExecutionRules<'_>,
) -> Receipt {
    let compatibility = compatibility.without_bridge_bindings();
    audit_ledger_fixture!(
        ledger,
        "execute_atomic_swap_transaction_with_compatibility",
        execute_atomic_swap_transaction_with_compatibility(
            genesis,
            ledger,
            transaction,
            block_height,
            compatibility
        )
    );
    let tx_id = atomic_swap_transaction_tx_id(transaction);
    let issuer_endpoint = [&transaction.unsigned.leg_0, &transaction.unsigned.leg_1]
        .iter()
        .any(|leg| leg.owner == leg.issuer || leg.recipient == leg.issuer);
    if issuer_endpoint {
        return Receipt::rejected(
            tx_id,
            "issuer_leg_not_supported",
            "atomic swap v1 permits holder-to-holder issued-asset legs only",
        );
    }
    if let Err(error) = transaction.validate_with_allowed_schemes(&account_schemes(genesis, false))
    {
        return Receipt::rejected(tx_id, "bad_atomic_swap_envelope", error);
    }
    if transaction.unsigned.chain_id != genesis.chain_id {
        return Receipt::rejected(
            tx_id,
            "wrong_chain",
            format!(
                "expected chain `{}`, got `{}`",
                genesis.chain_id, transaction.unsigned.chain_id
            ),
        );
    }
    let expected_genesis_hash = genesis_hash(genesis);
    if transaction.unsigned.genesis_hash != expected_genesis_hash {
        return Receipt::rejected(
            tx_id,
            "wrong_genesis",
            format!(
                "expected genesis `{expected_genesis_hash}`, got `{}`",
                transaction.unsigned.genesis_hash
            ),
        );
    }
    if transaction.unsigned.protocol_version != genesis.protocol_version {
        return Receipt::rejected(
            tx_id,
            "wrong_protocol_version",
            format!(
                "expected protocol version {}, got {}",
                genesis.protocol_version, transaction.unsigned.protocol_version
            ),
        );
    }
    if transaction.unsigned.address_namespace != ADDRESS_NAMESPACE {
        return Receipt::rejected(
            tx_id,
            "wrong_address_namespace",
            format!(
                "expected address namespace `{ADDRESS_NAMESPACE}`, got `{}`",
                transaction.unsigned.address_namespace
            ),
        );
    }
    if compatibility.atomic_swap_paused {
        return Receipt::rejected(
            tx_id,
            "atomic_swap_paused",
            "atomic swap execution is paused by governance",
        );
    }
    if !compatibility.atomic_swap_active(block_height) {
        return Receipt::rejected(
            tx_id,
            "atomic_swap_not_active",
            format!("atomic swap is not active at block height {block_height}"),
        );
    }
    if block_height > transaction.unsigned.expires_at_height {
        return Receipt::rejected(
            tx_id,
            "swap_expired",
            format!(
                "atomic swap expired at height {}, current height is {block_height}",
                transaction.unsigned.expires_at_height
            ),
        );
    }
    let scheme =
        match account_schemes(genesis, false).parse(&transaction.unsigned.signature_algorithm_id) {
            Ok(scheme) => scheme,
            Err(error) => return Receipt::rejected(tx_id, error.code(), error.to_string()),
        };

    let minimum_fee_0 = effective_atomic_leg_fee(
        ledger,
        transaction,
        &transaction.unsigned.leg_0,
        compatibility.fee_schedule_v1_for_genesis(genesis, block_height),
    );
    let minimum_fee_1 = effective_atomic_leg_fee(
        ledger,
        transaction,
        &transaction.unsigned.leg_1,
        compatibility.fee_schedule_v1_for_genesis(genesis, block_height),
    );
    let state_expansion_fee_0 =
        atomic_swap_leg_state_expansion_fee(ledger, &transaction.unsigned.leg_0);
    let state_expansion_fee_1 =
        atomic_swap_leg_state_expansion_fee(ledger, &transaction.unsigned.leg_1);
    let Some(minimum_fee) = minimum_fee_0.checked_add(minimum_fee_1) else {
        return Receipt::rejected(
            tx_id,
            "fee_overflow",
            "atomic swap minimum fee total overflowed",
        );
    };
    let Some(state_expansion_fee) = state_expansion_fee_0.checked_add(state_expansion_fee_1) else {
        return Receipt::rejected(
            tx_id,
            "fee_overflow",
            "atomic swap state-expansion fee total overflowed",
        );
    };
    let reject = |code: &'static str, message: String| {
        Receipt::rejected(tx_id.clone(), code, message).with_fee_policy_and_state_expansion(
            0,
            0,
            minimum_fee,
            ACCOUNT_RESERVE,
            state_expansion_fee,
        )
    };
    if compatibility.fee_schedule_v1_for_genesis(genesis, block_height)
        && (transaction.unsigned.leg_0.fee < minimum_fee_0
            || transaction.unsigned.leg_1.fee < minimum_fee_1)
    {
        return reject(
            "fee_too_low",
            format!("atomic swap leg minima are {minimum_fee_0} and {minimum_fee_1}"),
        );
    }
    let signing_bytes = transaction.unsigned.signing_bytes();
    let prepared_0 = match prepare_atomic_swap_owner(
        genesis,
        ledger,
        &transaction.unsigned.leg_0,
        &transaction.authorization_0,
        scheme,
        &signing_bytes,
        block_height,
        minimum_fee_0,
    ) {
        Ok(prepared) => prepared,
        Err((code, message)) => return reject(code, message),
    };
    let prepared_1 = match prepare_atomic_swap_owner(
        genesis,
        ledger,
        &transaction.unsigned.leg_1,
        &transaction.authorization_1,
        scheme,
        &signing_bytes,
        block_height,
        minimum_fee_1,
    ) {
        Ok(prepared) => prepared,
        Err((code, message)) => return reject(code, message),
    };
    if let Err((code, message)) = validate_atomic_swap_market_binding(ledger, transaction) {
        return reject(code, message);
    }
    let Some(fee_charged) = transaction
        .unsigned
        .leg_0
        .fee
        .checked_add(transaction.unsigned.leg_1.fee)
    else {
        return reject(
            "fee_overflow",
            "atomic swap charged fee total overflowed".to_string(),
        );
    };

    let mut next_ledger = ledger.clone();
    if let Err((code, message)) = apply_atomic_swap_owner_fee(
        &mut next_ledger,
        &transaction.unsigned.leg_0,
        &transaction.authorization_0,
        &prepared_0,
    ) {
        return reject(code, message);
    }
    if let Err((code, message)) = apply_atomic_swap_owner_fee(
        &mut next_ledger,
        &transaction.unsigned.leg_1,
        &transaction.authorization_1,
        &prepared_1,
    ) {
        return reject(code, message);
    }
    for leg in [&transaction.unsigned.leg_0, &transaction.unsigned.leg_1] {
        let operation = IssuedPaymentOperation {
            from: leg.owner.clone(),
            to: leg.recipient.clone(),
            issuer: leg.issuer.clone(),
            asset_id: leg.asset_id.clone(),
            amount: leg.amount,
        };
        if let Err(error) = apply_issued_payment_for_op(
            genesis,
            &mut next_ledger,
            &operation,
            block_height,
            compatibility,
            AssetMovementOpKind::AtomicSwap,
        ) {
            let (code, message) = atomic_swap_issued_payment_error(error);
            return reject(code, message);
        }
    }
    if let Err(error) = next_ledger.validate_asset_state(&genesis.chain_id) {
        return reject("invalid_asset_state", error);
    }
    if let Err(error) = next_ledger.validate_nav_state(&genesis.chain_id) {
        return reject("invalid_nav_state", error);
    }

    *ledger = next_ledger;
    Receipt::accepted(tx_id, "atomic swap applied; both fees burned")
        .with_fee_policy_and_state_expansion(
            fee_charged,
            fee_charged,
            minimum_fee,
            ACCOUNT_RESERVE,
            state_expansion_fee,
        )
        .with_atomic_swap_legs(vec![
            atomic_swap_leg_receipt(&transaction.unsigned.leg_0, prepared_0.pre_sequence),
            atomic_swap_leg_receipt(&transaction.unsigned.leg_1, prepared_1.pre_sequence),
        ])
}

#[allow(clippy::too_many_arguments)]
fn prepare_atomic_swap_owner(
    genesis: &Genesis,
    ledger: &LedgerState,
    leg: &AtomicSwapLeg,
    authorization: &AtomicSwapAuthorization,
    scheme: SignatureScheme,
    signing_bytes: &[u8],
    block_height: u64,
    minimum_fee: u64,
) -> Result<AtomicSwapOwnerPreparation, (&'static str, String)> {
    if !everyday_intent_matches(
        leg.everyday_intent,
        genesis.root_account_hash,
        ledger,
        &leg.owner,
        &authorization.algorithm_id,
    ) {
        return Err((
            "sender_mismatch",
            "swap leg differs from the current appointment".into(),
        ));
    }
    let root = leg.root_authority.is_some();
    let scheme = if root {
        if genesis.root_account_hash.is_none() {
            return Err((
                "root_profile_inactive",
                "root account profile is inactive".into(),
            ));
        }
        postfiat_types::root_accounts::ROOT
    } else {
        scheme
    };
    if authorization.algorithm_id != scheme.algorithm_id() {
        return Err((
            "signature_algorithm_mismatch",
            format!("atomic swap authorization algorithm does not match {scheme}"),
        ));
    }
    let public_key = hex_to_bytes(&authorization.public_key_hex)
        .map_err(|error| ("bad_public_key", error.to_string()))?;
    let signature = hex_to_bytes(&authorization.signature_hex)
        .map_err(|error| ("bad_signature", error.to_string()))?;
    verify_account_signature(
        genesis,
        ledger,
        &leg.owner,
        scheme,
        &public_key,
        signing_bytes,
        &signature,
        Some(block_height),
    )
    .map_err(|error| match error {
        AccountAuthError::SenderMismatch => (
            "sender_mismatch",
            format!(
                "atomic swap authorization does not match owner `{}`",
                leg.owner
            ),
        ),
        AccountAuthError::Retired => (
            "everyday_scheme_retired",
            "everyday authorization retired".to_owned(),
        ),
        AccountAuthError::BadSignature => (
            "bad_signature",
            format!(
                "atomic swap signature verification failed for `{}`",
                leg.owner
            ),
        ),
    })?;
    let account = ledger.account(&leg.owner).ok_or_else(|| {
        (
            "missing_sender",
            format!("atomic swap owner account `{}` does not exist", leg.owner),
        )
    })?;
    let auth = authorization.root_business(leg);
    let previous = family_signer_counter(
        ledger,
        account,
        &authorization.public_key_hex,
        auth.as_ref(),
        block_height,
        || signing_bytes.to_vec(),
    )
    .map_err(|(code, message)| {
        if code == "sender_key_mismatch" {
            (
                code,
                format!(
                    "atomic swap owner `{}` public key does not match ledger",
                    leg.owner
                ),
            )
        } else {
            (code, message)
        }
    })?;
    let expected_sequence = previous.checked_add(1).ok_or_else(|| {
        (
            "sequence_overflow",
            format!("atomic swap owner `{}` sequence cannot advance", leg.owner),
        )
    })?;
    if leg.sequence != expected_sequence {
        return Err((
            "bad_sequence",
            format!(
                "expected sequence {expected_sequence} for `{}`, got {}",
                leg.owner, leg.sequence
            ),
        ));
    }
    if leg.fee < minimum_fee {
        return Err((
            "fee_too_low",
            format!(
                "minimum atomic swap fee for `{}` is {minimum_fee}",
                leg.owner
            ),
        ));
    }
    let balance_after_fee = account.balance.checked_sub(leg.fee).ok_or_else(|| {
        (
            "insufficient_funds",
            format!(
                "atomic swap owner `{}` balance is too low for fee",
                leg.owner
            ),
        )
    })?;
    if let Some(message) = account_reserve_violation(&leg.owner, balance_after_fee) {
        return Err(("below_account_reserve", message));
    }
    let spending = if !root && genesis.root_account_hash.is_some() {
        if account.spending_guard_enabled() {
            return Err((
                "guard_requires_root",
                "guarded swap leg requires root approval".into(),
            ));
        }
        let auth = account.root_authority.as_ref().ok_or((
            "missing_account_authority",
            "missing appointment".to_string(),
        ))?;
        let width = genesis
            .account_window_blocks
            .map_or(100, |width| width.get());
        Some(
            auth.spending
                .after_debit(block_height, width, u128::from(leg.fee))
                .map_err(|code| (code, "swap fee exceeds spending policy".to_string()))?,
        )
    } else {
        None
    };
    Ok(AtomicSwapOwnerPreparation {
        spending,
        balance_after_fee,
        pre_sequence: previous,
        height: block_height,
    })
}

fn apply_atomic_swap_owner_fee(
    ledger: &mut LedgerState,
    leg: &AtomicSwapLeg,
    authorization: &AtomicSwapAuthorization,
    prepared: &AtomicSwapOwnerPreparation,
) -> Result<(), (&'static str, String)> {
    let account = ledger.account_mut(&leg.owner).ok_or_else(|| {
        (
            "missing_sender",
            format!("atomic swap owner account `{}` disappeared", leg.owner),
        )
    })?;
    commit_family_signer(
        account,
        leg.root_authority.is_some(),
        &authorization.public_key_hex,
        prepared.height,
        leg.sequence,
    );
    if let (Some(auth), Some(spending)) = (&mut account.root_authority, prepared.spending) {
        auth.spending = spending;
    }
    account.balance = prepared.balance_after_fee;
    Ok(())
}

pub fn validate_atomic_swap_market_binding(
    ledger: &LedgerState,
    transaction: &SignedAtomicSwapTransaction,
) -> Result<(), (&'static str, String)> {
    // `nav_assets` also contains bridge-backed assets for reserve accounting.
    // Price-NAV classification is therefore derived from finalized market
    // envelopes, once per leg (not once per historical envelope row).
    let mut price_nav_legs = [&transaction.unsigned.leg_0, &transaction.unsigned.leg_1]
        .into_iter()
        .filter(|leg| {
            ledger
                .market_ops_envelopes
                .iter()
                .any(|record| record.asset_id == leg.asset_id)
        });
    let Some(leg) = price_nav_legs.next() else {
        return Err((
            "wrong_market_envelope",
            "atomic swap v1 requires exactly one price-NAV leg backed by a finalized market-ops envelope"
                .to_string(),
        ));
    };
    if price_nav_legs.next().is_some() {
        return Err((
            "nav_pair_not_supported",
            "atomic swap v1 does not support two price-NAV legs".to_string(),
        ));
    }
    let nav_asset = ledger.nav_asset(&leg.asset_id).ok_or_else(|| {
        (
            "wrong_nav_epoch",
            format!(
                "price-NAV asset `{}` has no NAV accounting record",
                leg.asset_id
            ),
        )
    })?;
    if nav_asset.finalized_epoch != transaction.unsigned.nav_epoch {
        return Err((
            "wrong_nav_epoch",
            format!(
                "asset `{}` finalized NAV epoch is {}, transaction binds {}",
                leg.asset_id, nav_asset.finalized_epoch, transaction.unsigned.nav_epoch
            ),
        ));
    }
    let record = ledger
        .market_ops_envelope(&leg.asset_id, transaction.unsigned.nav_epoch)
        .ok_or_else(|| {
            (
                "wrong_market_envelope",
                format!(
                    "asset `{}` has no finalized market-ops envelope at epoch {}",
                    leg.asset_id, transaction.unsigned.nav_epoch
                ),
            )
        })?;
    if transaction.unsigned.market_envelope_hash != record.envelope_hash {
        return Err((
            "wrong_market_envelope",
            format!(
                "expected finalized market envelope `{}`, got `{}`",
                record.envelope_hash, transaction.unsigned.market_envelope_hash
            ),
        ));
    }
    Ok(())
}

fn atomic_swap_leg_receipt(leg: &AtomicSwapLeg, pre_sequence: u64) -> AtomicSwapLegReceipt {
    AtomicSwapLegReceipt {
        owner: leg.owner.clone(),
        recipient: leg.recipient.clone(),
        asset_id: leg.asset_id.clone(),
        amount: leg.amount,
        fee_charged: leg.fee,
        pre_sequence,
        post_sequence: leg.sequence,
    }
}

fn atomic_swap_issued_payment_error(error: (&'static str, String)) -> (&'static str, String) {
    match error.0 {
        "missing_trustline" => (
            "missing_asset_balance",
            "atomic swap owner has no balance for the issued asset".to_string(),
        ),
        "insufficient_issued_balance" => (
            "insufficient_issued_balance",
            "atomic swap amount exceeds the owner's issued-asset balance".to_string(),
        ),
        "missing_issuer_authorization" => (
            "asset_transfer_not_authorized",
            "atomic swap transfer is not authorized under the existing asset policy".to_string(),
        ),
        "frozen_trustline" => (
            "asset_balance_frozen",
            "atomic swap issued-asset balance is frozen".to_string(),
        ),
        _ => error,
    }
}

fn legacy_domainless_withdrawal_packet_state_error(ledger: &LedgerState) -> Option<String> {
    ledger
        .vault_bridge_redemptions
        .iter()
        .find(|redemption| redemption.withdrawal_packet.is_legacy_domainless())
        .map(|_| "vault_bridge_withdrawal_packet.source_chain_id must be nonzero".to_string())
}

/// Account-side checks shared by escrow, offer and NFT transactions and their fee claims.
/// The caller has verified the primary signature over the complete typed envelope.
fn family_signer_counter(
    ledger: &LedgerState,
    source: &postfiat_types::Account,
    public_key_hex: &str,
    auth: Option<&postfiat_types::RootBusinessAuthorization>,
    height: u64,
    body: impl FnOnce() -> Vec<u8>,
) -> Result<u64, (&'static str, String)> {
    if let Some(auth) = auth {
        #[cfg(feature = "new-devnet-accounts")]
        {
            root_accounts::verify_business_approval(ledger, &source.address, auth, height, || {
                postfiat_types::RootBusinessAuthorization::approval_bytes(body(), auth.epoch)
            })
            .map_err(|code| (code, "account business authorization refused".into()))?;
            return Ok(source
                .root_authority
                .as_ref()
                .map_or(0, |a| a.root_sequence()));
        }
        #[cfg(not(feature = "new-devnet-accounts"))]
        {
            let _ = (ledger, auth, height, body);
            return Err((
                "root_profile_inactive",
                "root account profile is inactive".into(),
            ));
        }
    }
    if source
        .public_key_hex
        .as_deref()
        .is_some_and(|bound| bound != public_key_hex)
    {
        return Err((
            "sender_key_mismatch",
            "source public key does not match ledger account".into(),
        ));
    }
    Ok(source.sequence)
}

fn commit_family_signer(
    source: &mut postfiat_types::Account,
    root: bool,
    key: &str,
    height: u64,
    sequence: u64,
) {
    #[cfg(feature = "new-devnet-accounts")]
    if root {
        root_accounts::bind_recovered_account(source, key, height);
        let auth = source
            .root_authority
            .as_mut()
            .expect("verified account root");
        auth.root_sequence = (sequence != auth.epoch).then_some(sequence);
        return;
    }
    let _ = (root, height);
    if source.public_key_hex.is_none() {
        source.public_key_hex = Some(key.to_owned());
    }
    source.sequence = sequence;
}

pub fn execute_escrow_transaction(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedEscrowTransaction,
    block_height: u64,
) -> Receipt {
    execute_escrow_transaction_inner(
        genesis,
        ledger,
        transaction,
        block_height,
        AssetExecutionCompatibility::strict(),
    )
}

fn execute_escrow_transaction_inner(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedEscrowTransaction,
    block_height: u64,
    compatibility: AssetExecutionCompatibility,
) -> Receipt {
    audit_ledger_fixture!(
        ledger,
        transaction.unsigned.operation.transaction_kind(),
        execute_escrow_transaction_inner(genesis, ledger, transaction, block_height, compatibility)
    );
    let tx_id = escrow_transaction_tx_id(transaction);
    if !everyday_intent_matches(
        transaction.unsigned.everyday_intent,
        genesis.root_account_hash,
        ledger,
        &transaction.unsigned.source,
        &transaction.algorithm_id,
    ) {
        return Receipt::rejected(
            tx_id,
            "sender_mismatch",
            "account intent differs from the current appointment",
        );
    }

    let root = transaction.unsigned.root_business.is_some();
    if root && genesis.root_account_hash.is_none() {
        return Receipt::rejected(
            tx_id,
            "root_profile_inactive",
            "root account profile is inactive",
        );
    }
    if let Err(error) = transaction.validate_with_allowed_schemes(&account_schemes(genesis, root)) {
        return Receipt::rejected(tx_id, "bad_escrow_transaction_envelope", error);
    }
    if genesis.root_account_hash.is_some() {
        if let Some((code, message)) = destination_address_rejection_for_genesis(
            genesis,
            &escrow_transaction_destination_addresses(transaction),
        ) {
            return Receipt::rejected(tx_id, code, message);
        }
    }

    if transaction.unsigned.chain_id != genesis.chain_id {
        return Receipt::rejected(
            tx_id,
            "wrong_chain",
            format!(
                "expected chain `{}`, got `{}`",
                genesis.chain_id, transaction.unsigned.chain_id
            ),
        );
    }

    let expected_genesis_hash = genesis_hash(genesis);
    if transaction.unsigned.genesis_hash != expected_genesis_hash {
        return Receipt::rejected(
            tx_id,
            "wrong_genesis",
            format!(
                "expected genesis `{expected_genesis_hash}`, got `{}`",
                transaction.unsigned.genesis_hash
            ),
        );
    }

    if transaction.unsigned.protocol_version != genesis.protocol_version {
        return Receipt::rejected(
            tx_id,
            "wrong_protocol_version",
            format!(
                "expected protocol version {}, got {}",
                genesis.protocol_version, transaction.unsigned.protocol_version
            ),
        );
    }

    if transaction.unsigned.address_namespace != ADDRESS_NAMESPACE {
        return Receipt::rejected(
            tx_id,
            "wrong_address_namespace",
            format!(
                "expected address namespace `{ADDRESS_NAMESPACE}`, got `{}`",
                transaction.unsigned.address_namespace
            ),
        );
    }

    let v1 = compatibility.fee_schedule_v1_for_genesis(genesis, block_height);
    let check_fee = || {
        let state_expansion_fee = escrow_transaction_state_expansion_fee(ledger, transaction);
        let minimum_fee = if v1 {
            let Some(fee) = signed_fee_v1(
                serde_json::to_vec(transaction),
                TxFamily::TransparentTransfer,
                &transaction.algorithm_id,
                transaction
                    .unsigned
                    .root_business
                    .as_ref()
                    .is_some_and(|a| a.everyday_approval.is_some()),
                state_expansion_fee,
                false,
            ) else {
                return Err(Box::new(Receipt::rejected(
                    tx_id.clone(),
                    "fee_overflow",
                    "invalid v1 fee metrics",
                )));
            };
            fee
        } else {
            minimum_escrow_transaction_fee_for_ledger(ledger, transaction)
        };
        if transaction.unsigned.fee < minimum_fee {
            return Err(Box::new(
                Receipt::rejected(
                    tx_id.clone(),
                    "fee_too_low",
                    format!("minimum escrow transaction fee is {minimum_fee}"),
                )
                .with_fee_policy_and_state_expansion(
                    0,
                    0,
                    minimum_fee,
                    ACCOUNT_RESERVE,
                    state_expansion_fee,
                ),
            ));
        }
        Ok((minimum_fee, state_expansion_fee))
    };
    let preflight = match v1.then(check_fee).transpose() {
        Ok(quote) => quote,
        Err(rejection) => return *rejection,
    };

    let scheme =
        match account_schemes(genesis, root).parse(&transaction.unsigned.signature_algorithm_id) {
            Ok(scheme) => scheme,
            Err(error) => return Receipt::rejected(tx_id, error.code(), error.to_string()),
        };

    if transaction.algorithm_id != transaction.unsigned.signature_algorithm_id {
        return Receipt::rejected(
            tx_id,
            "signature_algorithm_mismatch",
            "signed envelope algorithm does not match signed payload",
        );
    }

    let public_key = match hex_to_bytes(&transaction.public_key_hex) {
        Ok(public_key) => public_key,
        Err(error) => return Receipt::rejected(tx_id, "bad_public_key", error.to_string()),
    };
    let signature = match hex_to_bytes(&transaction.signature_hex) {
        Ok(signature) => signature,
        Err(error) => return Receipt::rejected(tx_id, "bad_signature", error.to_string()),
    };

    if let Err(error) = verify_account_signature(
        genesis,
        ledger,
        &transaction.unsigned.source,
        scheme,
        &public_key,
        &transaction.unsigned.signing_bytes(),
        &signature,
        Some(block_height),
    ) {
        return error.receipt(tx_id, "escrow transaction source does not match public key");
    }

    let Some(source) = ledger.account(&transaction.unsigned.source) else {
        return Receipt::rejected(tx_id, "missing_sender", "source account does not exist");
    };

    let counter = match family_signer_counter(
        ledger,
        source,
        &transaction.public_key_hex,
        transaction.unsigned.root_business.as_ref(),
        block_height,
        || transaction.unsigned.business_signing_bytes(),
    ) {
        Ok(counter) => counter,
        Err((code, message)) => return Receipt::rejected(tx_id, code, message),
    };
    let Some(expected_sequence) = counter.checked_add(1) else {
        return Receipt::rejected(tx_id, "sequence_overflow", "source sequence is exhausted");
    };
    if transaction.unsigned.sequence != expected_sequence {
        return Receipt::rejected(
            tx_id,
            "bad_sequence",
            format!(
                "expected sequence {expected_sequence}, got {}",
                transaction.unsigned.sequence
            ),
        );
    }

    let (minimum_fee, state_expansion_fee) = match preflight.map(Ok).unwrap_or_else(check_fee) {
        Ok(quote) => quote,
        Err(rejection) => return *rejection,
    };

    if source.balance < transaction.unsigned.fee {
        return Receipt::rejected(
            tx_id,
            "insufficient_funds",
            "source balance is too low for fee",
        );
    }
    let source_after_fee = source.balance - transaction.unsigned.fee;
    if let Some(message) = account_reserve_violation(&transaction.unsigned.source, source_after_fee)
    {
        return Receipt::rejected(tx_id, "below_account_reserve", message)
            .with_fee_policy_and_state_expansion(
                0,
                0,
                minimum_fee,
                ACCOUNT_RESERVE,
                state_expansion_fee,
            );
    }

    let mut next_ledger = ledger.clone();
    let Some(source) = next_ledger.account_mut(&transaction.unsigned.source) else {
        return Receipt::rejected(
            tx_id,
            "missing_sender",
            "source account does not exist before state mutation",
        );
    };
    commit_family_signer(
        source,
        root,
        &transaction.public_key_hex,
        block_height,
        expected_sequence,
    );
    source.balance = source_after_fee;

    let native = u128::from(transaction.unsigned.fee)
        + match &transaction.unsigned.operation {
            EscrowTransactionOperation::EscrowCreate(create)
                if create.asset_id == NATIVE_PFT_ESCROW_ASSET_ID =>
            {
                u128::from(create.amount)
            }
            _ => 0,
        };
    if !root {
        if let Err(code) = check_guarded_debit(
            genesis,
            source,
            block_height,
            native,
            !matches!(
                transaction.unsigned.operation,
                EscrowTransactionOperation::EscrowFinish(_)
            ),
        ) {
            return Receipt::rejected(tx_id, code, "account spending policy");
        }
    }
    if let Err((code, message)) = apply_escrow_operation(
        genesis,
        &mut next_ledger,
        transaction,
        block_height,
        compatibility,
    ) {
        return Receipt::rejected(tx_id, code, message).with_fee_policy_and_state_expansion(
            0,
            0,
            minimum_fee,
            ACCOUNT_RESERVE,
            state_expansion_fee,
        );
    }
    if let Err(error) = next_ledger.validate_escrow_state(&genesis.chain_id) {
        return Receipt::rejected(tx_id, "invalid_escrow_state", error)
            .with_fee_policy_and_state_expansion(
                0,
                0,
                minimum_fee,
                ACCOUNT_RESERVE,
                state_expansion_fee,
            );
    }
    if let Err(error) = next_ledger.validate_asset_state(&genesis.chain_id) {
        return Receipt::rejected(tx_id, "invalid_asset_state", error)
            .with_fee_policy_and_state_expansion(
                0,
                0,
                minimum_fee,
                ACCOUNT_RESERVE,
                state_expansion_fee,
            );
    }

    *ledger = next_ledger;
    Receipt::accepted(tx_id, "escrow transaction applied; fee burned")
        .with_fee_policy_and_state_expansion(
            transaction.unsigned.fee,
            transaction.unsigned.fee,
            minimum_fee,
            ACCOUNT_RESERVE,
            state_expansion_fee,
        )
}

pub fn execute_nft_transaction(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedNftTransaction,
) -> Receipt {
    execute_nft_transaction_inner(
        genesis,
        ledger,
        transaction,
        0,
        AssetExecutionCompatibility::strict(),
    )
}

fn execute_nft_transaction_inner(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedNftTransaction,
    block_height: u64,
    compatibility: AssetExecutionCompatibility,
) -> Receipt {
    audit_ledger_fixture!(
        ledger,
        transaction.unsigned.operation.transaction_kind(),
        execute_nft_transaction_inner(genesis, ledger, transaction, block_height, compatibility)
    );
    let tx_id = nft_transaction_tx_id(transaction);
    if !everyday_intent_matches(
        transaction.unsigned.everyday_intent,
        genesis.root_account_hash,
        ledger,
        &transaction.unsigned.source,
        &transaction.algorithm_id,
    ) {
        return Receipt::rejected(
            tx_id,
            "sender_mismatch",
            "account intent differs from the current appointment",
        );
    }

    let root = transaction.unsigned.root_business.is_some();
    if root && genesis.root_account_hash.is_none() {
        return Receipt::rejected(
            tx_id,
            "root_profile_inactive",
            "root account profile is inactive",
        );
    }
    if let Err(error) = transaction.validate_with_allowed_schemes(&account_schemes(genesis, root)) {
        return Receipt::rejected(tx_id, "bad_nft_transaction_envelope", error);
    }
    if genesis.root_account_hash.is_some() {
        if let Some((code, message)) = destination_address_rejection_for_genesis(
            genesis,
            &nft_transaction_destination_addresses(transaction),
        ) {
            return Receipt::rejected(tx_id, code, message);
        }
    }

    if transaction.unsigned.chain_id != genesis.chain_id {
        return Receipt::rejected(
            tx_id,
            "wrong_chain",
            format!(
                "expected chain `{}`, got `{}`",
                genesis.chain_id, transaction.unsigned.chain_id
            ),
        );
    }

    let expected_genesis_hash = genesis_hash(genesis);
    if transaction.unsigned.genesis_hash != expected_genesis_hash {
        return Receipt::rejected(
            tx_id,
            "wrong_genesis",
            format!(
                "expected genesis `{expected_genesis_hash}`, got `{}`",
                transaction.unsigned.genesis_hash
            ),
        );
    }

    if transaction.unsigned.protocol_version != genesis.protocol_version {
        return Receipt::rejected(
            tx_id,
            "wrong_protocol_version",
            format!(
                "expected protocol version {}, got {}",
                genesis.protocol_version, transaction.unsigned.protocol_version
            ),
        );
    }

    if transaction.unsigned.address_namespace != ADDRESS_NAMESPACE {
        return Receipt::rejected(
            tx_id,
            "wrong_address_namespace",
            format!(
                "expected address namespace `{ADDRESS_NAMESPACE}`, got `{}`",
                transaction.unsigned.address_namespace
            ),
        );
    }

    let v1 = compatibility.fee_schedule_v1_for_genesis(genesis, block_height);
    let check_fee = || {
        let state_expansion_fee = nft_transaction_state_expansion_fee(ledger, transaction);
        let minimum_fee = if v1 {
            let Some(fee) = signed_fee_v1(
                serde_json::to_vec(transaction),
                nft_fee_family_v1(&transaction.unsigned.operation),
                &transaction.algorithm_id,
                transaction
                    .unsigned
                    .root_business
                    .as_ref()
                    .is_some_and(|a| a.everyday_approval.is_some()),
                state_expansion_fee,
                false,
            ) else {
                return Err(Box::new(Receipt::rejected(
                    tx_id.clone(),
                    "fee_overflow",
                    "invalid v1 fee metrics",
                )));
            };
            fee
        } else {
            minimum_nft_transaction_fee_for_ledger(ledger, transaction)
        };
        if transaction.unsigned.fee < minimum_fee {
            return Err(Box::new(
                Receipt::rejected(
                    tx_id.clone(),
                    "fee_too_low",
                    format!("minimum nft transaction fee is {minimum_fee}"),
                )
                .with_fee_policy_and_state_expansion(
                    0,
                    0,
                    minimum_fee,
                    ACCOUNT_RESERVE,
                    state_expansion_fee,
                ),
            ));
        }
        Ok((minimum_fee, state_expansion_fee))
    };
    let preflight = match v1.then(check_fee).transpose() {
        Ok(quote) => quote,
        Err(rejection) => return *rejection,
    };

    let scheme =
        match account_schemes(genesis, root).parse(&transaction.unsigned.signature_algorithm_id) {
            Ok(scheme) => scheme,
            Err(error) => return Receipt::rejected(tx_id, error.code(), error.to_string()),
        };

    if transaction.algorithm_id != transaction.unsigned.signature_algorithm_id {
        return Receipt::rejected(
            tx_id,
            "signature_algorithm_mismatch",
            "signed envelope algorithm does not match signed payload",
        );
    }

    let public_key = match hex_to_bytes(&transaction.public_key_hex) {
        Ok(public_key) => public_key,
        Err(error) => return Receipt::rejected(tx_id, "bad_public_key", error.to_string()),
    };
    let signature = match hex_to_bytes(&transaction.signature_hex) {
        Ok(signature) => signature,
        Err(error) => return Receipt::rejected(tx_id, "bad_signature", error.to_string()),
    };

    if let Err(error) = verify_account_signature(
        genesis,
        ledger,
        &transaction.unsigned.source,
        scheme,
        &public_key,
        &transaction.unsigned.signing_bytes(),
        &signature,
        Some(block_height),
    ) {
        return error.receipt(tx_id, "nft transaction source does not match public key");
    }

    let Some(source) = ledger.account(&transaction.unsigned.source) else {
        return Receipt::rejected(tx_id, "missing_sender", "source account does not exist");
    };

    let counter = match family_signer_counter(
        ledger,
        source,
        &transaction.public_key_hex,
        transaction.unsigned.root_business.as_ref(),
        block_height,
        || transaction.unsigned.business_signing_bytes(),
    ) {
        Ok(counter) => counter,
        Err((code, message)) => return Receipt::rejected(tx_id, code, message),
    };
    let Some(expected_sequence) = counter.checked_add(1) else {
        return Receipt::rejected(tx_id, "sequence_overflow", "source sequence is exhausted");
    };
    if transaction.unsigned.sequence != expected_sequence {
        return Receipt::rejected(
            tx_id,
            "bad_sequence",
            format!(
                "expected sequence {expected_sequence}, got {}",
                transaction.unsigned.sequence
            ),
        );
    }

    let (minimum_fee, state_expansion_fee) = match preflight.map(Ok).unwrap_or_else(check_fee) {
        Ok(quote) => quote,
        Err(rejection) => return *rejection,
    };

    if source.balance < transaction.unsigned.fee {
        return Receipt::rejected(
            tx_id,
            "insufficient_funds",
            "source balance is too low for fee",
        );
    }
    let source_after_fee = source.balance - transaction.unsigned.fee;
    if let Some(message) = account_reserve_violation(&transaction.unsigned.source, source_after_fee)
    {
        return Receipt::rejected(tx_id, "below_account_reserve", message)
            .with_fee_policy_and_state_expansion(
                0,
                0,
                minimum_fee,
                ACCOUNT_RESERVE,
                state_expansion_fee,
            );
    }

    let mut next_ledger = ledger.clone();
    let Some(source) = next_ledger.account_mut(&transaction.unsigned.source) else {
        return Receipt::rejected(
            tx_id,
            "missing_sender",
            "source account does not exist before state mutation",
        );
    };
    commit_family_signer(
        source,
        root,
        &transaction.public_key_hex,
        block_height,
        expected_sequence,
    );
    source.balance = source_after_fee;

    let issuer_fee = match &transaction.unsigned.operation {
        NftTransactionOperation::NftTransfer(op) => op.issuer_transfer_fee,
        _ => 0,
    };
    let native = u128::from(transaction.unsigned.fee) + u128::from(issuer_fee);
    if !root {
        if let Err(code) = check_guarded_debit(genesis, source, block_height, native, true) {
            return Receipt::rejected(tx_id, code, "account spending policy");
        }
    }
    if let Err((code, message)) = apply_nft_operation(
        genesis,
        &mut next_ledger,
        transaction,
        block_height,
        compatibility,
    ) {
        return Receipt::rejected(tx_id, code, message).with_fee_policy_and_state_expansion(
            0,
            0,
            minimum_fee,
            ACCOUNT_RESERVE,
            state_expansion_fee,
        );
    }
    if let Err(error) = next_ledger.validate_nft_state(&genesis.chain_id) {
        return Receipt::rejected(tx_id, "invalid_nft_state", error)
            .with_fee_policy_and_state_expansion(
                0,
                0,
                minimum_fee,
                ACCOUNT_RESERVE,
                state_expansion_fee,
            );
    }

    *ledger = next_ledger;
    let mut receipt = Receipt::accepted(tx_id, "nft transaction applied; fee burned")
        .with_fee_policy_and_state_expansion(
            transaction.unsigned.fee,
            transaction.unsigned.fee,
            minimum_fee,
            ACCOUNT_RESERVE,
            state_expansion_fee,
        );
    if let NftTransactionOperation::NftTransfer(operation) = &transaction.unsigned.operation {
        if operation.issuer_transfer_fee != 0 {
            receipt = receipt.with_nft_issuer_transfer_fee(
                operation.issuer_transfer_fee,
                operation.issuer.clone(),
            );
        }
    } else if let NftTransactionOperation::NftMint(operation) = &transaction.unsigned.operation {
        if operation.collection_flags != 0 {
            receipt = receipt.with_nft_collection_flags(operation.collection_flags);
        }
    }
    receipt
}

pub fn execute_offer_transaction(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedOfferTransaction,
    block_height: u64,
) -> Receipt {
    execute_offer_transaction_with_compatibility(
        genesis,
        ledger,
        transaction,
        block_height,
        AssetExecutionCompatibility::strict(),
    )
}

pub fn execute_offer_transaction_with_compatibility(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedOfferTransaction,
    block_height: u64,
    compatibility: AssetExecutionRules<'_>,
) -> Receipt {
    audit_ledger_fixture!(
        ledger,
        transaction.unsigned.operation.transaction_kind(),
        execute_offer_transaction_with_compatibility(
            genesis,
            ledger,
            transaction,
            block_height,
            compatibility
        )
    );
    let tx_id = offer_transaction_tx_id(transaction);
    if !everyday_intent_matches(
        transaction.unsigned.everyday_intent,
        genesis.root_account_hash,
        ledger,
        &transaction.unsigned.source,
        &transaction.algorithm_id,
    ) {
        return Receipt::rejected(
            tx_id,
            "sender_mismatch",
            "account intent differs from the current appointment",
        );
    }

    let root = transaction.unsigned.root_business.is_some();
    if root && genesis.root_account_hash.is_none() {
        return Receipt::rejected(
            tx_id,
            "root_profile_inactive",
            "root account profile is inactive",
        );
    }
    if let Err(error) = transaction.validate_with_allowed_schemes(&account_schemes(genesis, root)) {
        let code = match &transaction.unsigned.operation {
            OfferTransactionOperation::OfferPruneIneligible(op)
                if op.offer_ids.is_empty()
                    || op.offer_ids.len() > postfiat_types::MAX_OFFER_PRUNE_BATCH =>
            {
                "offer_prune_batch_limit_exceeded"
            }
            _ => "bad_offer_transaction_envelope",
        };
        return Receipt::rejected(tx_id, code, error);
    }

    if transaction.unsigned.chain_id != genesis.chain_id {
        return Receipt::rejected(
            tx_id,
            "wrong_chain",
            format!(
                "expected chain `{}`, got `{}`",
                genesis.chain_id, transaction.unsigned.chain_id
            ),
        );
    }

    let expected_genesis_hash = genesis_hash(genesis);
    if transaction.unsigned.genesis_hash != expected_genesis_hash {
        return Receipt::rejected(
            tx_id,
            "wrong_genesis",
            format!(
                "expected genesis `{expected_genesis_hash}`, got `{}`",
                transaction.unsigned.genesis_hash
            ),
        );
    }

    if transaction.unsigned.protocol_version != genesis.protocol_version {
        return Receipt::rejected(
            tx_id,
            "wrong_protocol_version",
            format!(
                "expected protocol version {}, got {}",
                genesis.protocol_version, transaction.unsigned.protocol_version
            ),
        );
    }

    if transaction.unsigned.address_namespace != ADDRESS_NAMESPACE {
        return Receipt::rejected(
            tx_id,
            "wrong_address_namespace",
            format!(
                "expected address namespace `{ADDRESS_NAMESPACE}`, got `{}`",
                transaction.unsigned.address_namespace
            ),
        );
    }

    let v1 = compatibility.fee_schedule_v1_for_genesis(genesis, block_height);
    let check_fee = || {
        let OfferFeeEstimate {
            state_expansion_fee,
            minimum_fee,
            ..
        } = offer_fee_estimate_with_compatibility(
            genesis,
            ledger,
            transaction,
            block_height,
            compatibility,
        );
        if transaction.unsigned.fee < minimum_fee {
            return Err(Box::new(
                Receipt::rejected(
                    tx_id.clone(),
                    "fee_too_low",
                    format!("minimum offer transaction fee is {minimum_fee}"),
                )
                .with_fee_policy_and_state_expansion(
                    0,
                    0,
                    minimum_fee,
                    ACCOUNT_RESERVE,
                    state_expansion_fee,
                ),
            ));
        }
        Ok((minimum_fee, state_expansion_fee))
    };
    let preflight = match v1.then(check_fee).transpose() {
        Ok(quote) => quote,
        Err(rejection) => return *rejection,
    };

    let scheme =
        match account_schemes(genesis, root).parse(&transaction.unsigned.signature_algorithm_id) {
            Ok(scheme) => scheme,
            Err(error) => return Receipt::rejected(tx_id, error.code(), error.to_string()),
        };

    if transaction.algorithm_id != transaction.unsigned.signature_algorithm_id {
        return Receipt::rejected(
            tx_id,
            "signature_algorithm_mismatch",
            "signed envelope algorithm does not match signed payload",
        );
    }

    let public_key = match hex_to_bytes(&transaction.public_key_hex) {
        Ok(public_key) => public_key,
        Err(error) => return Receipt::rejected(tx_id, "bad_public_key", error.to_string()),
    };
    let signature = match hex_to_bytes(&transaction.signature_hex) {
        Ok(signature) => signature,
        Err(error) => return Receipt::rejected(tx_id, "bad_signature", error.to_string()),
    };

    if let Err(error) = verify_account_signature(
        genesis,
        ledger,
        &transaction.unsigned.source,
        scheme,
        &public_key,
        &transaction.unsigned.signing_bytes(),
        &signature,
        Some(block_height),
    ) {
        return error.receipt(tx_id, "offer transaction source does not match public key");
    }

    let Some(source) = ledger.account(&transaction.unsigned.source) else {
        return Receipt::rejected(tx_id, "missing_sender", "source account does not exist");
    };

    let counter = match family_signer_counter(
        ledger,
        source,
        &transaction.public_key_hex,
        transaction.unsigned.root_business.as_ref(),
        block_height,
        || transaction.unsigned.business_signing_bytes(),
    ) {
        Ok(counter) => counter,
        Err((code, message)) => return Receipt::rejected(tx_id, code, message),
    };
    let Some(expected_sequence) = counter.checked_add(1) else {
        return Receipt::rejected(tx_id, "sequence_overflow", "source sequence is exhausted");
    };
    if transaction.unsigned.sequence != expected_sequence {
        return Receipt::rejected(
            tx_id,
            "bad_sequence",
            format!(
                "expected sequence {expected_sequence}, got {}",
                transaction.unsigned.sequence
            ),
        );
    }

    if let Err((code, message)) =
        compatibility.validate_offer_grid(&transaction.unsigned.operation, block_height)
    {
        return Receipt::rejected(tx_id, code, message);
    }
    let (minimum_fee, state_expansion_fee) = match preflight.map(Ok).unwrap_or_else(check_fee) {
        Ok(quote) => quote,
        Err(rejection) => return *rejection,
    };

    if source.balance < transaction.unsigned.fee {
        return Receipt::rejected(
            tx_id,
            "insufficient_funds",
            "source balance is too low for fee",
        );
    }
    let source_after_fee = source.balance - transaction.unsigned.fee;
    if let Some(message) = account_reserve_violation(&transaction.unsigned.source, source_after_fee)
    {
        return Receipt::rejected(tx_id, "below_account_reserve", message)
            .with_fee_policy_and_state_expansion(
                0,
                0,
                minimum_fee,
                ACCOUNT_RESERVE,
                state_expansion_fee,
            );
    }

    let mut next_ledger = ledger.clone();
    let Some(source) = next_ledger.account_mut(&transaction.unsigned.source) else {
        return Receipt::rejected(
            tx_id,
            "missing_sender",
            "source account does not exist before state mutation",
        );
    };
    commit_family_signer(
        source,
        root,
        &transaction.public_key_hex,
        block_height,
        expected_sequence,
    );
    source.balance = source_after_fee;

    let native = u128::from(transaction.unsigned.fee)
        + match &transaction.unsigned.operation {
            OfferTransactionOperation::OfferCreate(create) => u128::from(
                if create.taker_gets_asset_id == NATIVE_PFT_ESCROW_ASSET_ID {
                    create.taker_gets_amount
                } else {
                    0
                },
            ),
            _ => 0,
        };
    if !root {
        if let Err(code) = check_guarded_debit(
            genesis,
            source,
            block_height,
            native,
            !matches!(
                transaction.unsigned.operation,
                OfferTransactionOperation::OfferPruneIneligible(_)
            ),
        ) {
            return Receipt::rejected(tx_id, code, "account spending policy");
        }
    }
    let offer_outcome = match apply_offer_operation(
        genesis,
        &mut next_ledger,
        transaction,
        block_height,
        compatibility,
    ) {
        Ok(outcome) => outcome,
        Err((code, message)) => {
            return Receipt::rejected(tx_id, code, message).with_fee_policy_and_state_expansion(
                0,
                0,
                minimum_fee,
                ACCOUNT_RESERVE,
                state_expansion_fee,
            );
        }
    };
    if !root
        && genesis.root_account_hash.is_some()
        && matches!(
            transaction.unsigned.operation,
            OfferTransactionOperation::OfferCreate(_)
        )
        && offer_outcome.offer_id.is_some()
    {
        let owner = next_ledger
            .account_mut(&transaction.unsigned.source)
            .expect("authenticated owner");
        if let Err(code) = meter_native_debit(
            genesis,
            owner,
            Some(block_height),
            OFFER_OBJECT_RESERVE.into(),
        ) {
            return Receipt::rejected(tx_id, code, "account spending policy");
        }
    }
    if let Err(error) = next_ledger.validate_offer_state(&genesis.chain_id) {
        return Receipt::rejected(tx_id, "invalid_offer_state", error)
            .with_fee_policy_and_state_expansion(
                0,
                0,
                minimum_fee,
                ACCOUNT_RESERVE,
                state_expansion_fee,
            );
    }
    if let Err(error) = next_ledger.validate_asset_state(&genesis.chain_id) {
        return Receipt::rejected(tx_id, "invalid_asset_state", error)
            .with_fee_policy_and_state_expansion(
                0,
                0,
                minimum_fee,
                ACCOUNT_RESERVE,
                state_expansion_fee,
            );
    }

    *ledger = next_ledger;
    let mut receipt = Receipt::accepted(tx_id, "offer transaction applied; fee burned")
        .with_code(offer_outcome.receipt_code)
        .with_offer_fills(offer_outcome.fills)
        .with_fee_policy_and_state_expansion(
            transaction.unsigned.fee,
            transaction.unsigned.fee,
            minimum_fee,
            ACCOUNT_RESERVE,
            state_expansion_fee,
        );
    if let Some(offer_id) = offer_outcome.offer_id {
        receipt = receipt.with_offer_id(offer_id);
    }
    receipt
}

/// Prepare the public PFT side of a verified PQ action. The fixed wire account
/// ID uses the same pf namespace and key derivation as a transparent transfer.
pub fn prepare_pq_account_debit(
    ledger: &LedgerState,
    authorization: &postfiat_types::pq_payment::Account,
    debit: u64,
) -> Result<postfiat_types::Account, &'static str> {
    let address = address_from_public_key(authorization.public_key.as_ref());
    if address != format!("pf{}", bytes_to_hex(&authorization.id)) {
        return Err("pq_source_authorization");
    }
    let mut account = ledger
        .account(&address)
        .cloned()
        .ok_or("pq_unfunded_source")?;
    let key = bytes_to_hex(authorization.public_key.as_ref());
    if account.sequence.checked_add(1) != Some(authorization.sequence)
        || account.public_key_hex.as_ref().is_some_and(|p| p != &key)
    {
        return Err("pq_source_authorization");
    }
    account.balance = account
        .balance
        .checked_sub(debit)
        .filter(|v| *v >= required_account_reserve(&address))
        .ok_or("pq_unfunded_source")?;
    account.public_key_hex = Some(key);
    account.sequence = authorization.sequence;
    Ok(account)
}

/// Strict deposit-debit guard requiring the depositor's full 1,952-byte ML-DSA-65
/// public key to already be pinned on-chain (`account.public_key_hex.is_some()`),
/// eliminating the 160-bit unpinned address preimage window on brand-new accounts.
pub fn prepare_pq_account_debit_pinned(
    ledger: &LedgerState,
    authorization: &postfiat_types::pq_payment::Account,
    debit: u64,
) -> Result<postfiat_types::Account, &'static str> {
    let address = address_from_public_key(authorization.public_key.as_ref());
    let account = ledger.account(&address).ok_or("pq_unfunded_source")?;
    if account.public_key_hex.is_none() {
        return Err("pq_unpinned_source_account");
    }
    prepare_pq_account_debit(ledger, authorization, debit)
}

pub fn check_pq_recipient(
    genesis: &Genesis,
    ledger: &LedgerState,
    address: &str,
    height: u64,
    compatibility: AssetExecutionRules<'_>,
) -> Result<(), &'static str> {
    let compatibility = compatibility.without_bridge_bindings();
    if destination_address_rejection_for_genesis(genesis, &[("pq_exit", address)]).is_some()
        || address == FEE_COLLECTOR_ADDRESS
    {
        return Err("pq_recipient_policy");
    }
    require_destination_memo(ledger, address, 0, compatibility, height).map_err(|(code, _)| code)
}

pub fn prepare_pq_native_credit(
    ledger: &LedgerState,
    address: &str,
    amount: u64,
) -> Result<(postfiat_types::Account, u64), &'static str> {
    let existing = ledger.account(address);
    let creation_fee = if existing.is_none() {
        TRANSFER_ACCOUNT_CREATION_FEE
    } else {
        0
    };
    let mut account = existing
        .cloned()
        .unwrap_or_else(|| postfiat_types::Account::new(address, 0, None));
    account.balance = account
        .balance
        .checked_add(amount)
        .ok_or("pq_recipient_overflow")?;
    if account.balance < required_account_reserve(address) {
        return Err("pq_recipient_reserve");
    }
    Ok((account, creation_fee))
}
