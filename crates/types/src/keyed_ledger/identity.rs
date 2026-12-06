//! Record identities for the carried-over LedgerState projection.
use super::{bad, encode, key, Rows};
use crate::*;
use serde::{de::DeserializeOwned, Serialize};
use std::io;

pub trait LedgerRecord: Clone + Serialize + DeserializeOwned {
    fn identity(&self) -> io::Result<Vec<u8>>;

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
    ($ty:ty, |$r:ident| $id:expr) => {
        impl LedgerRecord for $ty {
            fn identity(&$r) -> io::Result<Vec<u8>> { $id }
        }
    }
}
macro_rules! text_ids {
    ($($ty:ty => $field:ident),* $(,)?) => {
        $(record!($ty, |self| Ok(self.$field.as_bytes().to_vec()));)*
    }
}
text_ids! {
    Account => address, AssetDefinition => asset_id, TrustLine => trustline_id,
    Escrow => escrow_id, NftDefinition => nft_id, Offer => offer_id, NavTrackedAsset => asset_id,
    NavReservePacket => packet_id, NavRedemption => redemption_id, NavProofProfile => profile_id,
    YoloTargetRegistrationV1 => registration_id, YoloTargetReceiptV1 => registration_id,
    VaultBridgeBucketState => bucket_id, NavAttestor => address, FxFixReservationV1 => reservation_id, VaultBridgeReceipt => receipt_id,
    VaultBridgeAllocation => allocation_id, VaultBridgeRedemption => redemption_id,
    PftlUniswapConsensusRouteState => route_id, PftlUniswapConsensusReceipt => receipt_hash,
    OwnedObject => id, ExternalLaneState => lane_id,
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
record!(VaultBridgeDepositRecord, |self| encode(&(
    &self.asset_id,
    &self.evidence_root
)));
record!(PftlUniswapSourceCustody, |self| encode(&(
    &self.route_id,
    &self.asset_id
)));
record!(FastPayRecoveryCommitteeV1, |self| Ok(self
    .committee_epoch
    .to_be_bytes()
    .to_vec()));
record!(FastLaneReserveBalanceV1, |self| Ok(self
    .asset_id
    .0
    .to_vec()));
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
