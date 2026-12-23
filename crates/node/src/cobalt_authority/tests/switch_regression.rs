use super::*;
use crate::execution_actions::apply_governance_amendment_with_lifecycle_records as file;
use postfiat_types::{
    FastPayRecoveryCommitteeV1, FastPayRecoveryGovernanceBootstrapV1 as Bootstrap,
    FastPayRecoveryGovernancePayloadV1 as Payload, FastPayRecoveryPolicyV1,
};

fn ratify(g: &Genesis, kind: &str, value: u32) -> GovernanceAmendment {
    let ids = active_validator_ids(&g.initial_governance()).unwrap();
    postfiat_consensus_cobalt::ratify_governance_amendment(
        &cobalt_domain(g),
        &EssentialSubsetConfig::all_of(ids.clone()),
        kind,
        value,
        ids,
    )
    .unwrap()
}

#[test]
fn legacy_batch_extension_is_ignored_only_outside_new_decisions() {
    let g = Genesis::new("postfiat-local");
    let a = ratify(
        &g,
        postfiat_types::GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT,
        12,
    );
    let b = GovernanceActionBatch::new("legacy", vec![a]);
    let mut wire = serde_json::to_value(&b).unwrap();
    wire["operator_note"] = serde_json::json!("archived");
    assert_eq!(
        serde_json::from_value::<GovernanceActionBatch>(wire.clone()).unwrap(),
        b
    );
    wire["validator_decision_v2"] =
        serde_json::json!(postfiat_types::ValidatorDecisionV2::default());
    assert!(serde_json::from_value::<GovernanceActionBatch>(wire).is_err());
}

#[test]
fn postponed_dates_cannot_restore_an_earlier_filing() {
    use postfiat_types::*;
    let g = Genesis::new("postfiat-local");
    TEST_RELEASE.set(Some(10));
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
        PQ_REHEARSAL_V1,
    ] {
        for date in [9, 10, 11] {
            let mut s = g.initial_governance();
            file(&mut s, ratify(&g, kind, 8), "first", 1);
            file(&mut s, ratify(&g, kind, date), "second", 2);
            let original = s.clone();
            let mut l = LedgerState::empty();
            assert!(!crate::policy_cutover::project(
                &g, &mut s, &mut l, 9, "parent"
            ));
            assert_eq!(original, s);
            assert!(crate::policy_cutover::project(
                &g, &mut s, &mut l, 10, "parent"
            ));
            assert_eq!(
                s.amendments
                    .iter()
                    .rev()
                    .find(|a| a.kind == kind)
                    .map(|a| a.value),
                (date < 10).then_some(date),
                "{kind}"
            );
        }
    }
    TEST_RELEASE.set(None);
}

fn rotation(g: &Genesis, epoch: u64, start: u64, end: u64, retirement: Option<u64>) -> Bootstrap {
    let committee = FastPayRecoveryCommitteeV1::from_public_keys_for_scheme(
        g.chain_id.clone(),
        genesis_hash(g),
        g.protocol_version,
        epoch,
        start,
        end,
        g.validator_profile
            .as_ref()
            .unwrap()
            .validators
            .iter()
            .map(|v| (v.binding.validator_id.clone(), v.binding.vote_key.clone()))
            .collect(),
        postfiat_types::validator_profile::ACTIVE,
    )
    .unwrap();
    let mut policy = FastPayRecoveryPolicyV1 {
        schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
        activation_height: 1,
        max_validity_blocks: 10,
        max_recovery_blocks: 10,
        retired_schemes: Default::default(),
    };
    if let Some(at) = retirement {
        policy.retired_schemes.insert(
            postfiat_types::root_accounts::EVERYDAY
                .algorithm_id()
                .into(),
            at,
        );
    }
    let payload = Payload { committee, policy };
    let kind = format!(
        "{}{}",
        postfiat_types::FASTPAY_RECOVERY_GOVERNANCE_KIND_PREFIX_V1,
        payload.payload_id().unwrap()
    );
    Bootstrap {
        amendment: ratify(g, &kind, 1),
        payload,
    }
}

fn projected(
    g: &Genesis,
    start: u64,
    retire: Option<u64>,
) -> (GovernanceState, LedgerState, String) {
    let mut s = g.initial_governance();
    let mut l = LedgerState::empty();
    l.everyday_key_owners = Some(Default::default());
    let first = rotation(g, 1, 1, start - 1, None);
    let second = rotation(g, 2, start, 5000, retire);
    let id = second.amendment.amendment_id.clone();
    l.fastpay_recovery_policy = Some(second.payload.policy);
    l.fastpay_recovery_committees.push(first.payload.committee);
    l.fastpay_recovery_committees.push(second.payload.committee);
    file(&mut s, first.amendment, "first", 1);
    file(&mut s, second.amendment, "second", 4);
    TEST_RELEASE.set(Some(10));
    assert!(crate::policy_cutover::project(
        g, &mut s, &mut l, 10, "parent"
    ));
    TEST_RELEASE.set(None);
    (s, l, id)
}

#[test]
fn retained_rotation_keeps_its_original_policy_digest() {
    let g = switch_network().0.clone();
    for at in [9, 10, 12] {
        let (s, l, id) = projected(&g, 7, Some(at));
        assert_eq!(l.fastpay_recovery_committees.len(), 2);
        assert_eq!(
            l.fastpay_recovery_policy
                .unwrap()
                .retired_schemes
                .is_empty(),
            at >= 10
        );
        assert!(
            s.amendment_activation_records
                .iter()
                .any(|r| r.amendment_id == id),
            "retirement {at}"
        );
    }
}

#[test]
fn due_committee_can_be_reissued_after_projection() {
    let g = switch_network().0.clone();
    for (start, height) in [(10, 10), (10, 12), (11, 11), (13, 17)] {
        let (mut s, mut l, _) = projected(&g, start, None);
        assert_eq!(l.fastpay_recovery_committees.len(), 1);
        assert!(!s.fastpay_committee_rules_v1_active(height));
        let mut b = GovernanceActionBatch::new("reissue", vec![]);
        b.fastpay_recovery_bootstraps
            .push(rotation(&g, 2, height + 1, 5001, None));
        let mut legacy = s.clone();
        legacy.policy_cutover = None;
        let refused = crate::execution_actions::execute_governance_batch(
            &mut legacy,
            Some(&mut l.clone()),
            None,
            &b,
            height,
        );
        assert!(!refused[0].accepted);
        let r = crate::execution_actions::execute_governance_batch(
            &mut s,
            Some(&mut l),
            None,
            &b,
            height,
        );
        assert!(r[0].accepted, "{r:?}");
        assert_eq!(
            l.fastpay_recovery_committees[1].valid_from_height,
            height + 1
        );
    }
}

#[test]
fn ineligible_later_gate_cannot_displace_effective_filing() {
    let g = Genesis::new("postfiat-local");
    let kind = postfiat_types::GOVERNANCE_KIND_REQUIRE_MEMO_ACTIVATION_HEIGHT;
    for case in 0..3 {
        let mut s = g.initial_governance();
        file(&mut s, ratify(&g, kind, 5), "first", 1);
        file(&mut s, ratify(&g, kind, 15), "second", 2);
        match case {
            0 => s.amendments.last_mut().unwrap().paused = true,
            1 => s.amendments.last_mut().unwrap().veto_until_height = 11,
            _ => {
                s.amendment_activation_records.pop();
            }
        }
        TEST_RELEASE.set(Some(10));
        assert!(crate::policy_cutover::project(
            &g,
            &mut s,
            &mut LedgerState::empty(),
            10,
            "p"
        ));
        TEST_RELEASE.set(None);
        assert_eq!(
            s.amendments.iter().find(|a| a.kind == kind).unwrap().value,
            5
        );
    }
}

#[test]
fn active_retirement_keeps_its_filing_even_with_prior_pending_cutoff() {
    let g = switch_network().0.clone();
    let mut s = g.initial_governance();
    let mut l = LedgerState::empty();
    let first = rotation(&g, 1, 1, 6, None);
    let second = rotation(&g, 2, 7, 5000, Some(12));
    let mut later = second.payload.clone();
    later
        .policy
        .retired_schemes
        .insert(postfiat_types::root_accounts::ROOT.algorithm_id().into(), 8);
    let kind = format!(
        "{}{}",
        postfiat_types::FASTPAY_RECOVERY_GOVERNANCE_KIND_PREFIX_V1,
        later.payload_id().unwrap()
    );
    l.fastpay_recovery_policy = Some(later.policy);
    l.fastpay_recovery_committees.push(first.payload.committee);
    l.fastpay_recovery_committees.push(second.payload.committee);
    file(&mut s, first.amendment, "first", 1);
    file(&mut s, second.amendment, "second", 4);
    file(&mut s, ratify(&g, &kind, 1), "third", 5);
    TEST_RELEASE.set(Some(10));
    assert!(crate::policy_cutover::project(&g, &mut s, &mut l, 10, "p"));
    TEST_RELEASE.set(None);
    assert!(s.amendments.iter().any(|a| a.kind == kind));
    assert_eq!(
        l.fastpay_recovery_policy
            .as_ref()
            .unwrap()
            .retired_schemes
            .len(),
        1
    );
}
