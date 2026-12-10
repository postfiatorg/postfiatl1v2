//! Record identities for the carried-over LedgerState projection.
use super::{bad, encode, key, Rows};
use crate::*;
use serde::{de::DeserializeOwned, Serialize};
use std::io;

pub trait LedgerRecord: Clone + Serialize + DeserializeOwned + Send + Sync + 'static {
    fn identity(&self) -> io::Result<Vec<u8>>;

    /// Native atoms held by this row (outside circulation for external lanes).
    fn native_atoms(&self) -> Option<u128> {
        Some(0)
    }

    fn index_terms(&self) -> Vec<Vec<u8>> {
        Vec::new()
    }

    fn keys(&self, tag: u8) -> io::Result<Vec<Vec<u8>>> {
        Ok(vec![key(tag, &self.identity()?)])
    }

    fn write_rows(&self, tag: u8, rows: &mut Rows) -> io::Result<()> {
        insert(rows, key(tag, &self.identity()?), encode(self)?)
    }
}

pub(super) fn insert(rows: &mut Rows, k: Vec<u8>, v: Vec<u8>) -> io::Result<()> {
    if rows.insert(k, v).is_some() {
        return Err(bad("duplicate ledger record identity"));
    }
    Ok(())
}

macro_rules! record {
    ($ty:ty, |$r:ident| $id:expr $(, |$c:ident| $amount:expr)?) => {
        impl LedgerRecord for $ty {
            fn identity(&$r) -> io::Result<Vec<u8>> { $id }
            $(fn native_atoms(&$c) -> Option<u128> { $amount })?
        }
    }
}
macro_rules! text_ids {
    ($($ty:ty => $field:ident $( [|$c:ident| $amount:expr] )?),* $(,)?) => {
        $(record!($ty, |self| Ok(self.$field.as_bytes().to_vec()) $(, |$c| $amount)?);)*
    }
}
text_ids! {
    AssetDefinition => asset_id,
    Escrow => escrow_id [|self| Some(if self.state == ESCROW_STATE_OPEN && self.asset_id == NATIVE_PFT_ASSET { self.amount.into() } else { 0 })], NftDefinition => nft_id, Offer => offer_id [|self| Some(u128::from(self.reserve_paid) + if self.state == OFFER_STATE_OPEN && self.taker_gets_asset_id == NATIVE_PFT_ASSET { u128::from(self.taker_gets_amount_remaining) } else { 0 })], NavTrackedAsset => asset_id,
    NavReservePacket => packet_id [|self| Some(self.challenge_bond.into())], NavRedemption => redemption_id, NavProofProfile => profile_id,
    YoloTargetRegistrationV1 => registration_id, YoloTargetReceiptV1 => registration_id,
    VaultBridgeBucketState => bucket_id, NavAttestor => address [|self| Some(self.bond.into())], FxFixReservationV1 => reservation_id, VaultBridgeReceipt => receipt_id,
    VaultBridgeAllocation => allocation_id, VaultBridgeRedemption => redemption_id,
    PftlUniswapConsensusReceipt => receipt_hash,
    ExternalLaneState => lane_id [|self| { self.validate().ok()?; Some(self.remainder_atoms().ok()?.into()) }],
}

impl LedgerRecord for Account {
    fn identity(&self) -> io::Result<Vec<u8>> {
        Ok(self.address.as_bytes().to_vec())
    }

    fn native_atoms(&self) -> Option<u128> {
        let balance = u128::from(self.balance);
        #[cfg(feature = "new-devnet-accounts")]
        if let Some(authority) = &self.root_authority {
            return balance.checked_add(u128::from(authority.protection_fees));
        }
        Some(balance)
    }
}

impl LedgerRecord for PftlUniswapConsensusRouteState {
    fn identity(&self) -> io::Result<Vec<u8>> {
        Ok(self.route_id.as_bytes().to_vec())
    }
    fn index_terms(&self) -> Vec<Vec<u8>> {
        self.v2.iter().map(|_| b"v2".to_vec()).collect()
    }
}

impl LedgerRecord for TrustLine {
    fn identity(&self) -> io::Result<Vec<u8>> {
        Ok(self.trustline_id.as_bytes().to_vec())
    }
    fn index_terms(&self) -> Vec<Vec<u8>> {
        vec![pair_key(&self.account, &self.asset_id)]
    }
}
impl LedgerRecord for OwnedObject {
    fn identity(&self) -> io::Result<Vec<u8>> {
        Ok(self.id.as_bytes().to_vec())
    }
    fn native_atoms(&self) -> Option<u128> {
        Some(if self.asset == NATIVE_PFT_ASSET {
            self.value.into()
        } else {
            0
        })
    }
    fn index_terms(&self) -> Vec<Vec<u8>> {
        match &self.owner_address {
            Some(address) => vec![pair_key("address", address)],
            None => vec![self.owner_pubkey_hex.as_bytes().to_vec()],
        }
    }
}

// Framed secondary keys are in-memory only.
pub(crate) fn pair_key(first: &str, second: &str) -> Vec<u8> {
    [
        (first.len() as u64).to_be_bytes().as_slice(),
        first.as_bytes(),
        second.as_bytes(),
    ]
    .concat()
}
pub(crate) fn fence_key(input: &OwnedObjectRef) -> Vec<u8> {
    [input.id.as_bytes(), &input.version.to_be_bytes()].concat()
}

record!(MarketOpsPolicyRegistration, |self| encode(&(
    self.program_id,
    self.policy_hash,
    self.parameter_hash,
    self.venue_id,
    self.pool_config_hash,
    self.hook_code_hash,
    self.activation_epoch
)));
record!(FinalizedMarketOpsEnvelope, |self| encode(&(
    &self.asset_id,
    self.epoch
)));
record!(FxFixStateV1, |self| Ok(self
    .packet
    .packet_hash
    .as_bytes()
    .to_vec()));
record!(
    VaultBridgeDepositRecord,
    |self| encode(&(&self.asset_id, &self.evidence_root)),
    |self| Some(self.challenge_bond.into())
);
record!(PftlUniswapSourceCustody, |self| encode(&(
    &self.route_id,
    &self.asset_id
)));
record!(FastPayRecoveryCommitteeV1, |self| Ok(self
    .committee_epoch
    .to_be_bytes()
    .to_vec()));
record!(
    FastLaneReserveBalanceV1,
    |self| Ok(self.asset_id.0.to_vec()),
    |self| Some(if self.asset_id == FastAssetIdV1::native_pft() {
        self.amount_atoms
    } else {
        0
    })
);
record!(FastLaneDepositReceiptV1, |self| Ok(self
    .deposit_id
    .0
    .to_vec()));
record!(FastSwapExitClaimIdV1, |self| Ok(self.0.to_vec()));
record!(FastAssetRuleV1, |self| Ok(self
    .rule_hash()
    .map_err(|_| bad("invalid asset rule identity"))?
    .0
    .to_vec()));
record!(FastHolderPermitV1, |self| Ok(self.permit_id.0.to_vec()));
record!(FastSwapPolicySnapshotV1, |self| Ok(self
    .policy_hash
    .0
    .to_vec()));
record!(FastSwapCommitteeV1, |self| Ok(self
    .domain
    .committee_epoch
    .to_be_bytes()
    .to_vec()));
record!(FastLanePrepareFenceV1, |self| Ok([
    self.committee_epoch.to_be_bytes(),
    self.policy_epoch.to_be_bytes()
]
.concat()));
record!(FastLaneCheckpointCertificateV1, |self| {
    let vote = self
        .votes
        .first()
        .ok_or_else(|| bad("missing checkpoint vote"))?;
    Ok(vote
        .checkpoint
        .checkpoint_id()
        .map_err(|_| bad("invalid checkpoint identity"))?
        .0
        .to_vec())
});
macro_rules! route_epoch {
    ($($ty:ty),+) => { $(record!($ty, |self| encode(&(&self.route_profile_hash, self.route_epoch)));)+ }
}
route_epoch!(
    EthereumArbitrumFinalityStateV2,
    PfUsdcArcFinalityStateV1,
    PfUsdcBeaconFinalityStateV1,
    FastIngressCampaignStateV1
);
