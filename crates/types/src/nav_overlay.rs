//! Host ledger records only. None of these fields is part of the guest ABI.
use serde::{
    de::{self, MapAccess, Visitor},
    Deserialize, Serialize,
};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavOverlayAllocationRowV2 {
    pub allocation_id: String,
    pub asset_id: String,
    pub bucket_id: String,
    pub receipt_id: String,
    pub amount_atoms: u64,
    pub released_atoms: u64,
    pub retired_at_height: u64,
    pub value_nav_units: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavOverlayPrincipalRowV2 {
    pub route_id: String,
    pub ethereum_chain_id: u64,
    pub handoff_controller: String,
    pub settlement_asset_id: String,
    pub series_id: String,
    pub bucket_id: String,
    pub credit_height: u64,
    pub last_principal_update_height: u64,
    pub remaining_atoms: u64,
    pub value_nav_units: u64,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "[[u64; 2]; 7]", into = "[[u64; 2]; 7]")]
pub struct NavAssetFlowCountersV1 {
    pub credit: u128,
    pub debit: u128,
    pub flow_in: u128,
    pub flow_out: u128,
    pub shares_added: u128,
    pub shares_redeemed: u128,
    pub shares_burned_direct: u128,
}

impl NavAssetFlowCountersV1 {
    pub fn amounts(self) -> [u128; 7] {
        [
            self.credit,
            self.debit,
            self.flow_in,
            self.flow_out,
            self.shares_added,
            self.shares_redeemed,
            self.shares_burned_direct,
        ]
    }
}
impl From<[u128; 7]> for NavAssetFlowCountersV1 {
    fn from(
        [credit,debit,flow_in,flow_out,shares_added,shares_redeemed,shares_burned_direct]:[u128;7],
    ) -> Self {
        Self {
            credit,
            debit,
            flow_in,
            flow_out,
            shares_added,
            shares_redeemed,
            shares_burned_direct,
        }
    }
}
impl From<NavAssetFlowCountersV1> for [[u64; 2]; 7] {
    fn from(c: NavAssetFlowCountersV1) -> Self {
        c.amounts().map(|v| [(v >> 64) as u64, v as u64])
    }
}
impl From<[[u64; 2]; 7]> for NavAssetFlowCountersV1 {
    fn from(words: [[u64; 2]; 7]) -> Self {
        words
            .map(|[hi, lo]| u128::from(hi) << 64 | u128::from(lo))
            .into()
    }
}

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavAssetFlowStateV1 {
    pub counters: NavAssetFlowCountersV1,
    pub impaired: bool,
    pub impaired_at_height: u64,
    /// Lot identity -> (original height, surviving atoms), including folded lots.
    pub unreconciled: BTreeMap<String, (u64, u64)>,
    pub reconciled_base: u64,
    pub reconciled_cutoff: u64,
    pub reserve_updates: BTreeMap<String, u64>,
    pub backing_commitment: String,
    pub backing_expiry: BTreeMap<String, u64>,
}

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavCutoffSnapshotRecordV1 {
    pub asset_id: String,
    pub epoch: u64,
    pub reserve_packet_hash: String,
    pub snapshot_id: String,
    pub ancestor_ledger_root: String,
    pub observation_not_before: u64,
    pub observation_not_after: u64,
    pub counter_origins: NavAssetFlowCountersV1,
    pub cutoff_issued_inventory: u64,
    pub circulating_supply: u64,
    pub nav_per_unit: u64,
    pub verified_net_assets: u64,
    pub overlay_value: u64,
    pub total_assets: u64,
    pub overlay_source_root: String,
    pub overlay_policy_hash: String,
    pub composite_source_root: String,
    pub allocations: Vec<NavOverlayAllocationRowV2>,
    pub principals: Vec<NavOverlayPrincipalRowV2>,
    pub pinned: bool,
    pub previous_overlay_value: u64,
    pub projection_hash: String,
}

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavCutoffAncestorV1 {
    pub height: u64,
    pub ancestor_ledger_root: String,
    pub assets: BTreeMap<String, NavCutoffProjectionV1>,
}

/// The height-dependent checks run once on the finalized parent. The proof's
/// inclusive base watermark is applied later, when selecting frozen rows.
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavCutoffProjectionV1 {
    pub counter_origins: NavAssetFlowCountersV1,
    pub issued_inventory: u64,
    pub pending_liabilities: u64,
    pub route_activity: bool,
    pub allocations: Vec<NavOverlayAllocationRowV2>,
    pub principals: Vec<NavOverlayPrincipalRowV2>,
    // Validation belongs to the frozen parent. Only the proof's base can
    // determine which of these candidate buckets actually contributes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bucket_errors: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicting_buckets: Vec<Vec<String>>,
    pub error: Option<String>,
}

pub(crate) fn principal_map<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<u64, u64>, D::Error> {
    struct Heights;
    impl<'de> Visitor<'de> for Heights {
        type Value = BTreeMap<u64, u64>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("ordered decimal principal heights")
        }
        fn visit_map<M: MapAccess<'de>>(self, mut m: M) -> Result<Self::Value, M::Error> {
            let mut out = BTreeMap::new();
            while let Some((key, amount)) = m.next_entry::<String, u64>()? {
                let h = key.parse::<u64>().map_err(de::Error::custom)?;
                if h == 0
                    || h.to_string() != key
                    || amount == 0
                    || out.last_key_value().is_some_and(|(&last, _)| last >= h)
                    || out.len() >= 101
                {
                    return Err(de::Error::custom("invalid principal height or amount"));
                }
                out.insert(h, amount);
            }
            Ok(out)
        }
    }
    d.deserialize_map(Heights)
}
impl crate::PftlUniswapSourceCustody {
    pub fn validate_principal(&self, activation: u64, height: u64) -> Result<u64, String> {
        let last = self.last_principal_update_height;
        if last > height || (last != 0 && last < activation) || self.principal_by_height.len() > 101
        {
            return Err("invalid principal update height".into());
        }
        self.principal_by_height
            .iter()
            .try_fold(self.principal_atoms, |residual, (&h, &a)| {
                if h == 0 || h < activation || h > last || last - h > 100 || a == 0 {
                    return Err("invalid principal lot".into());
                }
                residual
                    .checked_sub(a)
                    .ok_or_else(|| "negative unmapped principal".into())
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PftlUniswapSourceCustody as Custody;

    #[test]
    fn principal_map_requires_minimal_numeric_order_and_nonnegative_residual() {
        let parse = |map: &str| {
            let row = format!(
                r#"{{"route_id":"route","asset_id":"series","enabled_for_issue":true,"principal_atoms":10,"spread_atoms":0,"principal_by_height":{{{map}}},"last_principal_update_height":1000}}"#
            );
            serde_json::from_str::<Custody>(&row)
        };
        for invalid in [
            r#""0950":1"#,
            r#""950":1,"950":2"#,
            r#""950":0"#,
            r#""1000":2,"950":1"#,
        ] {
            assert!(parse(invalid).is_err());
        }
        let row = parse(r#""950":3,"1000":4"#).unwrap();
        assert_eq!(row.validate_principal(950, 1000), Ok(3));
        assert!(row.validate_principal(951, 1000).is_err());
        assert!(row.validate_principal(950, 999).is_err());
        assert!(parse(r#""999":11"#)
            .unwrap()
            .validate_principal(900, 1000)
            .is_err());
    }

    #[test]
    fn counter_words_are_ordered_and_lossless() {
        let counters: NavAssetFlowCountersV1 = [1u128 << 64, 2, 3, 4, 5, 6, u128::MAX].into();
        let json = serde_json::to_string(&counters).unwrap();
        assert_eq!(
            json,
            "[[1,0],[0,2],[0,3],[0,4],[0,5],[0,6],[18446744073709551615,18446744073709551615]]"
        );
        assert_eq!(
            serde_json::from_str::<NavAssetFlowCountersV1>(&json).unwrap(),
            counters
        );
    }
}
