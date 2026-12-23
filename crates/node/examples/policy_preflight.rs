//! Read finalized state without projecting the candidate policy switch.
use postfiat_storage::NodeStore;
use postfiat_types::*;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let [_, dir, height]: [String; 3] = std::env::args()
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| "usage: policy_preflight DATA_DIR SWITCH_HEIGHT")?;
    let h = height.parse::<u64>()?;
    #[cfg(feature = "keyed-ledger")]
    postfiat_node::keyed_ledger::install_ledger_reader();
    let store = NodeStore::try_new_read_only(dir)?;
    let tip = store.read_chain_tip()?;
    let g = store.read_genesis()?;
    if g.ledger_engine_activation_height.is_some() && !cfg!(feature = "keyed-ledger") {
        return Err("rebuild with keyed-ledger".into());
    }
    let s = store.read_governance()?;
    let l = store.read_ledger()?;
    if tip != store.read_chain_tip()? || h <= tip.height || s.policy_cutover.is_some() {
        return Err("require a stable pre-switch snapshot and a future height".into());
    }
    let records = s
        .amendment_activation_records
        .iter()
        .map(|r| (&r.amendment_id, r.activated_height))
        .collect::<BTreeMap<_, _>>();
    let missing = s
        .amendments
        .iter()
        .filter(|a| !records.contains_key(&a.amendment_id))
        .map(|a| &a.amendment_id)
        .collect::<Vec<_>>();
    let mut gates = BTreeMap::new();
    for kind in [
        GOVERNANCE_KIND_REQUIRE_MEMO_ACTIVATION_HEIGHT,
        GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT,
        GOVERNANCE_KIND_REJECTED_TX_FEE_ACTIVATION_HEIGHT,
        GOVERNANCE_KIND_REJECTED_TX_FEE_V2_ACTIVATION_HEIGHT,
        GOVERNANCE_KIND_BRIDGE_VERIFICATION_ACTIVATION_HEIGHT,
        GOVERNANCE_KIND_ORCHARD_AWARE_BRIDGE_CLAIM_ACTIVATION_HEIGHT,
        GOVERNANCE_KIND_PFUSDC_SOURCE_SERIES_ACTIVATION_HEIGHT,
        GOVERNANCE_KIND_YOLO_TARGET_ACTIVATION_HEIGHT,
        GOVERNANCE_KIND_ATOMIC_SWAP_ACTIVATION_HEIGHT,
    ] {
        let mut earlier = false;
        let mut moved = false;
        let rows = s
            .amendments
            .iter()
            .filter(|a| a.kind == kind)
            .map(|a| {
                moved |= earlier && u64::from(a.value) >= h;
                earlier |= u64::from(a.value) < h;
                json!({"filed":records.get(&a.amendment_id),"start":a.value})
            })
            .collect::<Vec<_>>();
        gates.insert(kind, json!({"moved_across_switch":moved,"history":rows}));
    }
    let mut windows = vec![];
    for c in l.fastpay_recovery_committees.iter() {
        let mut versions = vec![l
            .fastpay_recovery_policy
            .clone()
            .ok_or("committee without policy")?];
        for scheme in versions[0].retired_schemes.clone().keys() {
            for i in 0..versions.len() {
                let mut prior = versions[i].clone();
                prior.retired_schemes.remove(scheme);
                versions.push(prior);
            }
        }
        let mut kinds = BTreeMap::new();
        for policy in versions {
            let payload = FastPayRecoveryGovernancePayloadV1 {
                policy,
                committee: c.clone(),
            };
            let id = payload.payload_id()?;
            let dates = payload
                .policy
                .retired_schemes
                .values()
                .copied()
                .filter(|at| *at >= h)
                .collect::<BTreeSet<_>>();
            kinds.insert(
                format!("{FASTPAY_RECOVERY_GOVERNANCE_KIND_PREFIX_V1}{id}"),
                dates,
            );
        }
        // The first matching filing installs the committee. Later filings
        // may retire a suite under that same committee.
        let installation = s.amendments.iter().find_map(|a| {
            kinds.get(&a.kind).map(|dates| {
                json!({
                    "filed":records.get(&a.amendment_id),"pending_retirements_at_install":dates
                })
            })
        });
        windows.push(json!({"epoch":c.committee_epoch,"from":c.valid_from_height,"through":c.new_orders_through_height,
            "current":(c.valid_from_height..=c.new_orders_through_height).contains(&tip.height),"installation":installation}));
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "height":tip.height,"block":tip.block_hash,"switch":h,
            "storage":{"genesis":g.ordered_history_v2_activation_height,"scheduled":s.storage_commitment_activation_height()},
            "gates":gates,"rules":{"activation":s.fastpay_committee_rules_v1_activation_height(),"active":s.fastpay_committee_rules_v1_active(tip.height)},
            "committees":windows,"retirements":l.fastpay_recovery_policy.as_ref().map(|p|&p.retired_schemes),
            "validator_profile":g.validator_profile.is_some(),"missing_activation_records":missing
        }))?
    );
    Ok(())
}
