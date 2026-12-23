//! Extra parent rows for the certified FastPay switch test. Some schedules
//! are mutually exclusive at admission. Supply them at the state boundary
//! on each replay, independently of the certified filings in the prefix.
use super::*;
use postfiat_types::{root_accounts as ra, validator_profile as vp, *};

thread_local! {
    pub(crate) static FILED: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}
pub(super) fn populate(g: &Genesis, s: &mut GovernanceState, l: &mut LedgerState, h: u64) {
    let Some(at) = FILED.get() else { return };
    let hash = genesis_hash(g);
    let id = format!("{at:096x}");
    s.validator_changes.push(vp::ValidatorChange {
        nonce: at,
        first_effective: h,
        previous_roster: id.clone(),
        change: vp::Change::Remove {
            validator_id: "fixture".into(),
        },
        governance: vec![],
        replacement_proof: None,
        fallback_approval: None,
    });
    s.scheduled_account_roster = Some(ra::ScheduledGovernanceRoster {
        nonce: at,
        height: h,
        roster: ra::GovernanceRoster {
            members: vec![],
            threshold: 1,
        },
    });
    s.account_parameters = Some(ra::ScheduledAccountParameters {
        nonce: at,
        successor: ra::EverydaySuccessor {
            scheme: "fixture".into(),
            effective_height: h,
        },
    });
    l.account_parameters = s.account_parameters.clone();
    s.validator_registry_updates.push(serde_json::from_value(serde_json::json!({
        "schema":"fixture","update_id":id,"chain_id":g.chain_id,"genesis_hash":hash,"protocol_version":1,
        "instance_id":id,"proposal_id":id,"certificate_id":id,"proposer":"fixture","validators":[],
        "quorum":1,"support":[],"votes":[],"activation_height":h,"previous_registry_root":id,
        "new_registry_root":id,"operation":"remove","subject_node_id":"fixture"
    })).unwrap());
    s.cobalt_authority_transitions.push(serde_json::from_value(serde_json::json!({
        "schema":"fixture","transition_id":id,"chain_id":g.chain_id,"genesis_hash":hash,
        "from_authority_mode":1,"to_authority_mode":2,"transition_kind":"fixture","old_registry_root":id,
        "cobalt_lock_hash":id,"trust_graph_root":id,"cobalt_registry_root":id,"amendment_sequence":at,
        "activation_height":h,"cobalt_protocol_version":1,"authority_scope":"fixture","validators":[],
        "approval_quorum":1,"approvals":[]
    })).unwrap());
    s.storage_commitment_activations.push(serde_json::from_value(serde_json::json!({
        "schema":"fixture","feature_id":"fixture","activation_id":id,"authorization_amendment_id":id,
        "chain_id":g.chain_id,"genesis_hash":hash,"protocol_version":1,"scheduling_block_height":at,
        "activation_height":h,"legacy_commitment_version":"a","new_commitment_version":"b",
        "pre_activation_finalized_height":at-1,"pre_activation_block_hash":id,"pre_activation_state_root":id,
        "pre_activation_ordered_count":at-1,"pre_activation_ordered_accumulator":id,
        "migration_packet_root":id,"required_verifier_version":"fixture"
    })).unwrap());
    let mut profile: VaultBridgeRouteProfileV1 =
        serde_json::from_str(include_str!("../../testdata/solana-bridge/profile.json")).unwrap();
    profile.activation_height = h;
    let route = SolanaRouteState {
        client: profile.solana.clone().unwrap().anchor,
        profile: profile.clone(),
        exclusions: Default::default(),
        epoch_history: Default::default(),
    };
    l.solana_route = ledger_option(Some(route.clone()));
    l.additional_solana_routes.insert(id.clone(), route);
    s.vault_bridge_route_profiles
        .push(VaultBridgeRouteProfileRecordV1 {
            schema: "fixture".into(),
            profile_hash: id.clone(),
            profile,
            governance_amendment_id: id.clone(),
            authorized_height: at,
            arc_bootstrap_hash: None,
        });
    let domain = FastSwapChainDomainV1 {
        chain_id: g.chain_id.clone(),
        genesis_hash: FastSwapOpaqueHashV1::ZERO,
        protocol_version: g.protocol_version,
    };
    let committee = FastSwapCommitteeDomainV1 {
        chain: domain.clone(),
        committee_root: FastSwapCommitteeRootV1::ZERO,
        committee_epoch: at,
        validator_count: 6,
        quorum: 5,
        fastswap_schema_version: FASTSWAP_SCHEMA_VERSION_ML_DSA_87,
    };
    s.scheduled_lane_control = Some(ra::ScheduledLaneControl {
        governance_nonce: at,
        effective_height: h,
        committee: committee.clone(),
        action_digest: FastSwapOpaqueHashV1::ZERO,
    });
    l.scheduled_lane_control = s.scheduled_lane_control.clone();
    l.fastswap_activation_height = Some(h);
    l.fastswap_committees.push(FastSwapCommitteeV1 {
        domain: committee,
        validators: vec![],
    });
    l.fast_lane_asset_rules.push(FastAssetRuleV1 {
        asset_id: FastAssetIdV1::native_pft(),
        asset_definition_hash: FastAssetDefinitionHashV1::ZERO,
        issuer_address: "fixture".into(),
        issuer_control_pubkey: vec![1],
        requires_authorization: false,
        freeze_enabled: false,
        clawback_enabled: false,
        fast_lane_enabled: true,
        valid_from_height: h,
        valid_through_height: h + 100,
    });
    l.fast_lane_holder_permits.push(FastHolderPermitV1 {
        permit_id: FastHolderPermitIdV1::ZERO,
        asset_id: FastAssetIdV1::native_pft(),
        owner_pubkey: vec![1],
        recovery_address: None,
        valid_from_height: h,
        valid_through_height: h + 100,
        consensus_receipt_digest: FastSwapOpaqueHashV1::ZERO,
    });
    l.revoked_fast_lane_holder_permits.insert(id, h);
    l.fastswap_policy_snapshots.push(FastSwapPolicySnapshotV1 {
        domain,
        policy_epoch: at,
        policy_hash: FastSwapPolicyHashV1::ZERO,
        pair_asset_0: FastAssetIdV1::native_pft(),
        pair_asset_1: FastAssetIdV1::native_pft(),
        asset_rule_hash_0: FastAssetRuleHashV1::ZERO,
        asset_rule_hash_1: FastAssetRuleHashV1::ZERO,
        price_numerator: 1,
        price_denominator: 1,
        rounding: FastSwapQuoteRoundingV1::Exact,
        nav_epoch: at,
        market_envelope_hash: FastSwapMarketEnvelopeHashV1::ZERO,
        valid_from_height: h,
        valid_through_height: h + 100,
        fee_schedule_hash: FastSwapOpaqueHashV1::ZERO,
        max_inputs_per_party: 1,
        max_outputs: 1,
        paused: false,
    });
    let mut future = l.fastpay_recovery_committees[0].clone();
    future.committee_epoch += 1;
    future.valid_from_height = h;
    l.fastpay_recovery_committees.push(future);
    l.fastpay_recovery_policy
        .as_mut()
        .unwrap()
        .retired_schemes
        .insert(ra::EVERYDAY.algorithm_id().into(), h);
}
