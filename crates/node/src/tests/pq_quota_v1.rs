use super::pq_payment_activation::{amendment, payment, rehearsal_genesis};
use super::*;
use crate::pq_payment_actions::{self as workers, PqWorkClass};
use postfiat_execution::pq_proof_quota::*;
use postfiat_types::{
    pq_payment::{Chain, Mode, PqPayment, PqPool},
    pq_proof_quota::*,
};
use PqQuotaError::*;
use GOVERNANCE_KIND_PQ_CONGESTION_PRICING_V1_ACTIVATION_HEIGHT as PRICE;
use GOVERNANCE_KIND_PQ_MAX_PROOFS_PER_BLOCK_V1 as P;
use GOVERNANCE_KIND_PQ_MAX_VERIFY_UNITS_PER_BLOCK_V1 as U;
use GOVERNANCE_KIND_PQ_QUOTA_V1_ACTIVATION_HEIGHT as START;

fn genesis() -> Genesis {
    static G: std::sync::OnceLock<Genesis> = std::sync::OnceLock::new();
    G.get_or_init(|| {
        let dir = unique_test_dir("quota-genesis");
        let g = rehearsal_genesis(&dir);
        fs::remove_dir_all(dir).unwrap();
        g
    })
    .clone()
}
fn change(g: &Genesis, k: &str, v: u32) -> GovernanceAmendment {
    let mut a = amendment(g, v);
    a.kind = k.into();
    a.amendment_id = format!("{k}-{v}");
    a
}
fn record(g: &Genesis, gov: &mut GovernanceState, h: u64, k: &str, v: u32) {
    crate::execution_actions::apply_governance_amendment_with_lifecycle_records(
        gov,
        change(g, k, v),
        &format!("batch-{h}"),
        h,
    );
}
fn base(g: &Genesis) -> GovernanceState {
    let mut gov = GovernanceState::new(35);
    gov.apply(change(
        g,
        GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT,
        1,
    ));
    gov.apply(amendment(g, 1));
    gov
}
fn ramp(g: &Genesis) -> GovernanceState {
    let mut gov = base(g);
    for (h, k, v) in [
        (100, START, 164),
        (164, P, 8),
        (164, U, 2048),
        (228, U, 4096),
        (228, P, 16),
    ] {
        record(g, &mut gov, h, k, v);
    }
    gov
}
fn chain() -> Chain<'static> {
    Chain {
        id: postfiat_types::PQ_REHEARSAL_CHAIN_ID,
        genesis: hex_to_bytes(postfiat_types::PQ_REHEARSAL_GENESIS_HASH)
            .unwrap()
            .try_into()
            .unwrap(),
        protocol: 1,
    }
}
fn batch(g: &Genesis, n: usize) -> ShieldedActionBatch {
    let actions = vec![ShieldedAction::PqPaymentV1(payment("pft-shield")); n];
    ShieldedActionBatch::new_atomic(
        atomic_batch_id(&g.chain_id, &genesis_hash(g), 1, &actions).unwrap(),
        actions,
    )
}
fn meter(
    g: &Genesis,
    gov: &GovernanceState,
    h: u64,
    b: &ShieldedActionBatch,
    work: u64,
) -> io::Result<PqBlockMeter> {
    consensus_artifacts::check_pq_block_with_pricing(
        g,
        gov,
        h,
        std::slice::from_ref(b),
        None,
        0,
        work,
        35,
    )
}

fn ratified_quota(
    g: &Genesis,
    ids: &[String],
    n: usize,
    kind: &str,
    value: u32,
    h: u64,
) -> GovernanceAmendment {
    let mut cfg = EssentialSubsetConfig::all_of(ids.to_vec());
    cfg.quorum = n;
    let mut a = postfiat_consensus_cobalt::ratify_governance_amendment(
        &cobalt_domain(g),
        &cfg,
        kind,
        value,
        ids[..n].to_vec(),
    )
    .unwrap();
    a.signed_authorizations = a
        .votes
        .iter()
        .map(|v| postfiat_types::SignedGovernanceAuthorizationV2 {
            schema: postfiat_types::SIGNED_GOVERNANCE_AUTHORIZATION_SCHEMA_V2.into(),
            validator: v.validator.clone(),
            vote_id: v.vote_id.clone(),
            old_registry_root: "00".repeat(48),
            committee_epoch: 0,
            proposal_slot: h,
            expires_at_height: h,
            algorithm_id: ML_DSA_65_ALGORITHM.into(),
            signature_hex: "01".into(),
        })
        .collect();
    a
}

#[test]
fn quorum_lead_and_pair_order() {
    let g = genesis();
    let mut gov = base(&g);
    let ids: Vec<_> = (0..35).map(|n| format!("v{n:02}")).collect();
    // Structural authorization bindings only. Signature checking is performed
    // separately by verify_governance_action_authorizations against the registry.
    let validate = |gov: &GovernanceState, h: u64, kinds: &[(&str, u32)], n: usize, bft: bool| {
        let amendments: Vec<_> = kinds
            .iter()
            .map(|&(kind, value)| ratified_quota(&g, &ids, n, kind, value, h))
            .collect();
        gov.validate_pq_quota_governance_subset(
            &g.chain_id,
            &genesis_hash(&g),
            1,
            h,
            &ids,
            bft,
            &amendments.iter().collect::<Vec<_>>(),
        )
    };
    assert_eq!(
        validate(&gov, 100, &[(START, 163)], 24, true),
        Err(GovernanceLead)
    );
    assert_eq!(
        validate(&gov, 100, &[(START, 164)], 23, true),
        Err(GovernanceQuorum)
    );
    assert_eq!(
        validate(&gov, 100, &[(START, 164)], 24, false),
        Err(GovernanceQuorum)
    );
    validate(&gov, 100, &[(PRICE, 164), (START, 164)], 24, true).unwrap();
    record(&g, &mut gov, 100, START, 164);
    assert_eq!(
        validate(&gov, 164, &[(P, 16)], 24, true),
        Err(GovernanceOrder)
    );
    for (h, p, u) in [(164, 8, 2048), (228, 16, 4096)] {
        if h == 228 {
            assert_eq!(
                validate(&gov, h, &[(P, 16), (U, 4079)], 24, true),
                Err(GovernanceCoupling)
            );
        }
        for pair in [[(P, p), (U, u)], [(U, u), (P, p)]] {
            validate(&gov, h, &pair, 24, true).unwrap();
        }
        record(&g, &mut gov, h, P, p);
        record(&g, &mut gov, h, U, u);
        assert_eq!(
            validate(&gov, h + 1, &[(P, 1)], 24, true),
            Err(GovernanceOrder)
        );
        assert_eq!(
            consensus_artifacts::quota_at(&g, &gov, h + 63)
                .unwrap()
                .max_pq_proofs_per_block,
            u64::from(p / 2)
        );
        assert_eq!(
            consensus_artifacts::quota_at(&g, &gov, h + 64).unwrap(),
            PqBlockQuota::new(p.into(), u.into()).unwrap()
        );
    }
    gov.amendment_activation_records.pop();
    assert_eq!(
        gov.pq_block_quota_at(&g.chain_id, &genesis_hash(&g), 1, 292),
        Err(LocalUnavailable)
    );
}

#[test]
fn same_verdict_every_path() {
    let g = genesis();
    let gov = ramp(&g);
    for (h, n) in [(164, 4), (228, 8), (292, 16)] {
        let b = batch(&g, n);
        let expected = meter(&g, &gov, h, &b, 0).unwrap();
        assert_eq!(
            (
                expected.proofs,
                expected.account_units,
                expected.pq_verify_units
            ),
            (n as u64, 3 * n as u64, 255 * n as u64)
        );
        let reconstructed =
            assemble_shielded_atomic_batch_for_height(&g, &gov, h, b.actions.clone()).unwrap();
        assert_eq!(b, reconstructed);
        let q = consensus_artifacts::quota_at(&g, &gov, h).unwrap();
        let binary = encode_binary_batch(&b, q).unwrap();
        let decoded = decode_binary_batch(
            &binary,
            q,
            &g.chain_id,
            &genesis_hash(&g),
            1,
            Some(&b.batch_id),
        )
        .unwrap();
        assert_eq!(
            expected,
            consensus_artifacts::check_pq_candidate(
                &g,
                &gov,
                h,
                &decoded,
                &ShieldedState::empty(),
                &[]
            )
            .unwrap()
        );
        assert_eq!(
            expected,
            consensus_artifacts::check_pq_effects(&g, &gov, h, &b, None, &[]).unwrap()
        );
        consensus_artifacts::check_pq_block(&g, &gov, h, [&b]).unwrap();
        assert_eq!(
            meter(&g, &gov, h, &batch(&g, n + 1), 0)
                .unwrap_err()
                .to_string(),
            BlockLimit.code()
        );
        assert_eq!(
            meter(&g, &gov, h, &b, 4096).unwrap_err().to_string(),
            AccountBudget.code()
        );
        let mut changed = b.clone();
        changed.batch_id.push('0');
        assert_eq!(
            meter(&g, &gov, h, &changed, 0).unwrap_err().to_string(),
            BatchId.code()
        );
    }
}

#[test]
fn reject_split_mixed_and_nonatomic_before_crypto() {
    let g = genesis();
    let gov = ramp(&g);
    let b = batch(&g, 1);
    let starts = workers::proof_verifications();
    let check = |batches: Vec<&ShieldedActionBatch>| {
        consensus_artifacts::check_pq_block(&g, &gov, 164, batches)
            .unwrap_err()
            .to_string()
    };
    assert_eq!(check(vec![&b, &b]), MultipleBatches.code());
    let mut mixed = b.clone();
    for action in [
        ShieldedAction::OrchardV1(postfiat_types::OrchardActionPayload {
            action_json: "{}".into(),
        }),
        ShieldedAction::PqFixtureHop {
            payment_hex: String::new(),
        },
        ShieldedAction::ShieldedSwapV1(postfiat_types::ShieldedSwapActionPayload {
            relayer: None,
            swap_json: "{}".into(),
        }),
    ] {
        mixed.actions.push(action);
        assert_eq!(check(vec![&mixed]), MixedBatch.code());
        mixed.actions.pop();
    }
    mixed.atomic = false;
    assert_eq!(check(vec![&mixed]), AtomicBatchRequired.code());
    assert_eq!(starts, workers::proof_verifications());
}
#[test]
fn fastpay_and_pq_share_account_limit() {
    let g = genesis();
    let gov = ramp(&g);
    let b = batch(&g, 4);
    assert_eq!(meter(&g, &gov, 164, &b, 4084).unwrap().account_units, 12);
    assert_eq!(
        meter(&g, &gov, 164, &b, 4085).unwrap_err().to_string(),
        AccountBudget.code()
    );
    assert_eq!(
        meter(&g, &gov, 164, &b, u64::MAX).unwrap_err().to_string(),
        MeterOverflow.code()
    );
    let view = PqValidationView {
        genesis: &g,
        genesis_hash: &genesis_hash(&g),
        governance: &gov,
        candidate_height: 164,
        active_validator_count: 35,
        effects_encoded_bytes: 0,
        anchored_effects_work: 0,
        account_work_limit: 11,
        pricing_state: None,
    };
    assert_eq!(check_pq_block_v1(&view, &[b]), Err(AccountBudget));
    use postfiat_types::root_accounts::{EVERYDAY, ROOT};
    let r = ROOT.signature_len() * 2;
    for (len, cost) in [
        (r - 1, 1),
        (r, 128),
        (r + EVERYDAY.signature_len() * 2, 129),
        (2 * r, 256),
    ] {
        assert_eq!(
            crate::account_block_budget::owner_and_votes(len, 24),
            cost + 24
        );
    }
}

#[test]
fn frame_and_detachment_boundaries() {
    let g = genesis();
    let mut bytes = payment("pft-shield").bytes().to_vec();
    bytes.resize(156359, 0);
    let proof = 5361 + 14170;
    bytes[proof - 4..proof].copy_from_slice(&136828u32.to_le_bytes());
    let q = PqBlockQuota::new(16, 4096).unwrap();
    let b = build_atomic_shielded_action_batch_for_quota(
        &g,
        vec![ShieldedAction::PqPaymentV1(PqPayment::from_bytes(bytes).unwrap()); 16],
        q,
    )
    .unwrap();
    let binary = encode_binary_batch(&b, q).unwrap();
    assert_eq!(binary.len(), 2_501_816);
    let decode = |raw: &[u8]| {
        decode_binary_batch(raw, q, &g.chain_id, &genesis_hash(&g), 1, Some(&b.batch_id))
    };
    assert_eq!(decode(&binary).unwrap(), b);
    assert_eq!(decode(&binary[..binary.len() - 1]), Err(Encoding));
    let mut extra = binary.clone();
    extra.push(0);
    assert_eq!(decode(&extra), Err(Encoding));
    assert_eq!(check_transport_budget(2501816, 156952, 35), Ok(4194304));
    assert_eq!(
        check_transport_budget(2501816, 156953, 35),
        Err(TransportBudget)
    );
    assert!(check_transport_budget(3000000, 0, 25).is_ok());
    assert_eq!(check_transport_budget(3000001, 0, 25), Err(TransportBudget));
    let mut f = PqFrame {
        batch: binary,
        effects: vec![1; 156952],
        metadata: vec![2; 1535520],
    };
    let inline = f.encode(35).unwrap();
    assert_eq!(inline[0].len(), 4194304);
    assert_eq!(PqFrame::decode(&inline, 35).unwrap(), f);
    f.metadata.resize(4194304, 3);
    let mut frames = f.encode(35).unwrap();
    assert_eq!(PqFrame::decode(&frames, 35).unwrap(), f);
    frames.swap(1, 2);
    assert_eq!(PqFrame::decode(&frames, 35), Err(TransportInvalid));
    frames.swap(1, 2);
    frames[1][56] ^= 1;
    assert_eq!(PqFrame::decode(&frames, 35), Err(TransportInvalid));
    frames.pop();
    assert_eq!(PqFrame::decode(&frames, 35), Err(TransportInvalid));
}

#[test]
fn verifier_error_mapping() {
    let g = genesis();
    let gov = ramp(&g);
    let good = payment("pft-pay");
    let check = |payments: Vec<PqPayment>| {
        let b = build_atomic_shielded_action_batch(
            &g,
            payments
                .into_iter()
                .map(ShieldedAction::PqPaymentV1)
                .collect(),
        )
        .unwrap();
        consensus_artifacts::verify_development_pq_payments_for_height(
            &g,
            &gov,
            164,
            &b,
            PqWorkClass::Consensus,
        )
        .err()
        .unwrap()
        .to_string()
    };
    for i in 0..8 {
        let mut bytes = good.bytes().to_vec();
        bytes[72 + 7548 + i] ^= 1;
        let bad = PqPayment::from_bytes(bytes).unwrap();
        let mut group = vec![good.clone(), bad];
        if i % 2 == 1 {
            group.reverse();
        }
        assert_eq!(check(group), InvalidProof.code());
    }
    let mut shield = payment("pft-shield").bytes().to_vec();
    shield[2052] ^= 1;
    assert_eq!(
        check(vec![PqPayment::from_bytes(shield).unwrap()]),
        InvalidProof.code()
    );
    let mut bytes = good.bytes().to_vec();
    bytes.truncate(72 + 14171);
    bytes[72 + 14166..72 + 14170].copy_from_slice(&1u32.to_le_bytes());
    assert_eq!(
        check(vec![good, PqPayment::from_bytes(bytes).unwrap()]),
        Encoding.code()
    );
    for errors in [
        [LocalUnavailable, InvalidProof],
        [InvalidProof, LocalUnavailable],
    ] {
        assert_eq!(workers::group_failure(errors), Some(InvalidProof));
    }
    assert_eq!(
        workers::group_failure([LocalUnavailable]),
        Some(LocalUnavailable)
    );
}
#[test]
fn isolated_workers_and_fifo() {
    let _guard = workers::ADMISSION_SLOT_TEST.lock().unwrap();
    let q = PqBlockQuota::default();
    let policy = resolve_pq_operator_policy(8, q, Default::default()).unwrap();
    let slots: Vec<_> = (0..2)
        .map(|_| workers::VerificationSlot::acquire(PqWorkClass::Admission, &policy).unwrap())
        .collect();
    assert_eq!(
        workers::VerificationSlot::acquire(PqWorkClass::Admission, &policy).err(),
        Some(AdmissionVerifierBusy)
    );
    let all = ["pft-shield", "pft-pay", "pft-exit", "pft-topup"].map(payment);
    for count in [1, 4] {
        let inputs: Vec<_> = all[..count].iter().collect();
        workers::verify_group(&inputs, chain(), PqWorkClass::Consensus, policy, 164, 255).unwrap();
    }
    drop(slots);
    let one = resolve_pq_operator_policy(1, PqBlockQuota::new(1, 256).unwrap(), Default::default())
        .unwrap();
    assert_eq!(
        workers::VerificationSlot::acquire(PqWorkClass::Admission, &one).err(),
        Some(AdmissionVerifierBusy)
    );
    assert_eq!(
        workers::verify_statement_classified(
            &all[0],
            chain(),
            &std::sync::atomic::AtomicBool::new(false),
            PqWorkClass::Admission,
            &policy,
            Some(std::time::Instant::now())
        )
        .err(),
        Some(AdmissionTimeout)
    );
    let s = postfiat_privacy_binius::verify_l1(&all[0], chain()).unwrap();
    let mut queue = std::collections::VecDeque::new();
    for i in 0..17 {
        if i == 16 {
            let first = queue.front().unwrap();
            assert!(workers::matches_key(first, chain(), "0"));
            assert!(!workers::matches_key(
                first,
                Chain {
                    id: "other",
                    ..chain()
                },
                "0"
            ));
            assert!(!workers::matches_key(
                first,
                Chain {
                    genesis: [0; 48],
                    ..chain()
                },
                "0"
            ));
            assert!(!workers::matches_key(
                first,
                Chain {
                    protocol: 2,
                    ..chain()
                },
                "0"
            ));
            assert!(!workers::matches_key(first, chain(), "1"));
        }
        queue.push_back((
            chain().id.into(),
            chain().genesis,
            1,
            i.to_string(),
            s.clone(),
        ));
        workers::trim(&mut queue, 16);
    }
    assert_eq!(queue[0].3, "1");
    workers::trim(&mut queue, 4);
    assert_eq!(queue[0].3, "13");
}

#[test]
fn policy_and_watchdog() {
    let q = PqBlockQuota::default();
    let policy = resolve_pq_operator_policy(8, q, Default::default()).unwrap();
    assert_eq!(
        (
            policy.consensus_max_verifiers,
            policy.admission_max_verifiers,
            policy.cache_entries_limit
        ),
        (4, 2, 16)
    );
    for o in [
        PqOperatorPolicyOverrides {
            consensus_max_verifiers: Some(0),
            ..Default::default()
        },
        PqOperatorPolicyOverrides {
            admission_verifier_timeout_ms: Some(30001),
            ..Default::default()
        },
    ] {
        assert_eq!(resolve_pq_operator_policy(8, q, o), Err(PolicyInvalid));
    }
    let explicit = resolve_pq_operator_policy(
        8,
        q,
        PqOperatorPolicyOverrides {
            consensus_max_verifiers: Some(3),
            admission_max_verifiers: Some(2),
            ..Default::default()
        },
    )
    .unwrap();
    let clamped = explicit
        .for_quota(PqBlockQuota::new(1, 256).unwrap())
        .unwrap();
    assert_eq!(
        (
            clamped.consensus_max_verifiers,
            clamped.admission_max_verifiers
        ),
        (1, 1)
    );
    assert_eq!(clamped.for_quota(q).unwrap(), explicit);
    let dir = unique_test_dir("pq-quota-policy");
    let g = rehearsal_genesis(&dir);
    let store = NodeStore::new(&dir);
    let before = current_replicated_state_root(&store, &g).unwrap();
    let report =
        serde_json::to_value(build_pq_operator_policy_report(&dir, Default::default()).unwrap())
            .unwrap();
    let quote = serde_json::to_value(build_pq_fee_resource_policy_report(&dir).unwrap()).unwrap();
    assert_eq!(report["schema"], PQ_OPERATOR_POLICY_REPORT_SCHEMA);
    assert_eq!(quote["schema"], PQ_FEE_RESOURCE_POLICY_REPORT_SCHEMA);
    assert_eq!(quote["effective_min_pft_fee"]["internal"], "1");
    assert_eq!(quote["quota_active"], false);
    assert_eq!(report["candidate_height"], 1);
    let large = PqBlockQuota::new(16, 4096).unwrap();
    assert_eq!(
        crate::lifecycle_queries::pq_runtime_policy(large, true)
            .unwrap()
            .cache_entries_limit,
        64
    );
    let mut m = PqProofLatencyMetrics {
        height: 1,
        elapsed_ms: 1499,
        ..Default::default()
    };
    assert_eq!(pq_consensus_watchdog_alert(&policy, m), None);
    m.elapsed_ms += 1;
    assert_eq!(pq_consensus_watchdog_alert(&policy, m), Some(m));
    crate::lifecycle_queries::record_local_proof_verify_latency(&store, 2.0).unwrap();
    crate::lifecycle_queries::record_local_pq_proof_verify_latency(&store, m).unwrap();
    let data: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join("proof_latency_metrics.json")).unwrap()).unwrap();
    assert_eq!(data["last_verify_micros"], 2000);
    assert_eq!(data["pq"]["elapsed_ms"], 1500);
    assert_eq!(current_replicated_state_root(&store, &g).unwrap(), before);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn fee_epoch_vectors_and_pause() {
    for (used, prev, expected) in [
        (16383, 12500, 10000),
        (16384, 12500, 12500),
        (16385, 12500, 15625),
        (0, 10000, 10000),
        (20000, 160000, 160000),
    ] {
        let mut s = PqPricingState::initial(1);
        s.current_multiplier_bps = prev;
        s.epoch_target_units = 15872;
        s.epoch_used_units = used;
        s.apply_accepted_block(32, PqBlockQuota::default(), 0)
            .unwrap();
        assert_eq!(
            (
                s.current_multiplier_bps,
                s.previous_multiplier_bps,
                s.epoch_start,
                s.epoch_used_units,
                s.epoch_target_units
            ),
            (expected, prev, 33, 0, 0)
        );
    }
    let mut s = PqPricingState::initial(1);
    s.current_multiplier_bps = 12500;
    for h in 1..=32 {
        s.apply_accepted_block(h, PqBlockQuota::new(4, 1500).unwrap(), 750)
            .unwrap();
    }
    assert_eq!(s.current_multiplier_bps, 12500);
    let g = genesis();
    let mut gov = base(&g);
    record(&g, &mut gov, 100, START, 164);
    record(&g, &mut gov, 100, PRICE, 230);
    record(&g, &mut gov, 168, U, 1027);
    gov.apply(amendment(&g, 0));
    let mut shielded = ShieldedState::empty();
    let mut pool = PqPool::default();
    for name in ["pft-shield", "pft-pay", "pft-topup"] {
        pool = crate::pq_pool_state::prepare_pair(&pool, &payment(name), chain(), 229)
            .unwrap()
            .0;
    }
    shielded.pq_pool_v1 = Some(pool);
    let hash = genesis_hash(&g);
    let mut parent = None;
    for (h, used, target) in [
        (230, 0, 512),
        (231, 250, 1024),
        (232, 250, 1537),
        (233, 250, 2050),
    ] {
        if h == 233 {
            gov.apply(amendment(&g, 233));
        }
        let restored = recover_pq_pricing(&g, &hash, &gov, &shielded, h).unwrap();
        let accepted = if h == 231 {
            let exit = payment("pft-exit");
            let b = build_atomic_shielded_action_batch(
                &g,
                vec![ShieldedAction::PqPaymentV1(exit.clone())],
            )
            .unwrap();
            let m =
                consensus_artifacts::check_pq_candidate(&g, &gov, h, &b, &shielded, &[]).unwrap();
            assert_eq!(m.pq_verify_units, 250);
            let next = crate::pq_pool_state::prepare_pair(
                shielded.pq_pool_v1.as_ref().unwrap(),
                &exit,
                chain(),
                h,
            )
            .unwrap()
            .0;
            shielded.pq_pool_v1 = Some(next);
            m
        } else {
            PqBlockMeter::default()
        };
        let inner = hash_hex("test", &h.to_le_bytes());
        let advance = |prior: Option<&PqPricingState>| {
            advance_pq_pricing_for_accepted_block(prior, &g, &hash, &gov, h, &accepted, &inner)
                .unwrap()
        };
        let proposal = advance(parent.as_ref());
        let commit = advance(restored.as_ref());
        assert_eq!(proposal, commit);
        let (state, root) = commit;
        let state = state.unwrap();
        assert_eq!(
            (
                state.epoch_used_units,
                state.epoch_target_units,
                state.epoch_start,
                state.current_multiplier_bps
            ),
            (used, target, 230, 10000)
        );
        verify_pq_pricing_checkpoint(&state, &inner, &root).unwrap();
        let replay = recover_pq_pricing(&g, &hash, &gov, &shielded, h + 1)
            .unwrap()
            .unwrap();
        assert_eq!(
            serde_json::to_vec(&state).unwrap(),
            serde_json::to_vec(&replay).unwrap()
        );
        assert_eq!(replay.wrap_post_state_root(&inner).unwrap(), root);
        parent = Some(replay);
    }
}

#[test]
fn fee_grace_exit_and_collector() {
    let g = genesis();
    let mut gov = base(&g);
    gov.apply(change(&g, "pq_payment_rehearsal_v1:fee:3", 1));
    let mut s = PqPricingState::initial(100);
    s.current_multiplier_bps = 12500;
    let mut terms = payment("pfusdc-pay").parts().unwrap().0;
    terms.asset = hex_to_bytes(postfiat_types::PQ_REHEARSAL_ISSUE)
        .unwrap()
        .try_into()
        .unwrap();
    for h in 100..=108 {
        let quote = effective_pq_fee_requirements_v1(&gov, h, Some(&s), None).unwrap();
        assert_eq!(quote.grace_blocks_remaining, 108 - h);
        assert_eq!(
            quote.accepted_issued_fees.internal,
            if h < 108 { vec!["3", "4"] } else { vec!["4"] }
        );
        for paid in [2, 3, 4, 5] {
            let got = workers::fee_terms_with_pricing(&gov, &terms, paid, h, Some(&s));
            if paid == 4 || (paid == 3 && h < 108) {
                assert_eq!(got, Ok((paid, paid)));
                let (charged, _) = got.unwrap();
                assert_eq!(
                    workers::issued_fee_custody(17, charged, 100, 100 - paid),
                    Ok((17 + paid, 117))
                );
            } else {
                assert_eq!(got, Err("pq_fee_mismatch"));
            }
        }
    }
    assert_eq!(
        workers::issued_fee_custody(u64::MAX, 1, 0, 0),
        Err("pq_fee_balance")
    );
    assert_eq!(
        workers::issued_fee_custody(0, 1, 0, u64::MAX),
        Err("pq_issue_backing")
    );
    s.current_multiplier_bps = 160000;
    terms.mode = Mode::Exit;
    assert_eq!(
        check_pq_fee_terms_v1(&gov, &terms, 6, 108, Some(&s), false),
        Ok((6, 6))
    );
    terms.asset = [0; 48];
    assert_eq!(
        check_pq_fee_terms_v1(&gov, &terms, 12, 108, Some(&s), true),
        Ok((12, 12))
    );
    terms.mode = Mode::Internal;
    assert_eq!(
        check_pq_fee_terms_v1(&gov, &terms, 15, 108, Some(&s), false),
        Err(MinimumFee)
    );
    assert_eq!(scale_fee_bps(u64::MAX, 160000), u64::MAX);
}

#[test]
fn archive_boundary_and_restart() {
    let g = genesis();
    let mut gov = base(&g);
    record(&g, &mut gov, 100, START, 164);
    record(&g, &mut gov, 100, PRICE, 200);
    let mut b = batch(&g, 1);
    b.atomic = false;
    consensus_artifacts::check_pq_block(&g, &gov, 163, [&b]).unwrap();
    assert_eq!(
        consensus_artifacts::check_pq_block(&g, &gov, 164, [&b])
            .unwrap_err()
            .to_string(),
        AtomicBatchRequired.code()
    );
    assert_eq!(
        consensus_artifacts::shielded_account_work_for_height(&gov, &g, 163, &b),
        Ok(0)
    );
    assert_eq!(
        consensus_artifacts::shielded_account_work_for_height(&gov, &g, 164, &b),
        Ok(3)
    );
    let inner = "77".repeat(48);
    let mut prior = None;
    for h in 199..=240 {
        let m = PqBlockMeter::default();
        let (s, root) = advance_pq_pricing_for_accepted_block(
            prior.as_ref(),
            &g,
            &genesis_hash(&g),
            &gov,
            h,
            &m,
            &inner,
        )
        .unwrap();
        if h < 200 {
            assert_eq!(root, inner);
            assert!(s.is_none());
            continue;
        }
        let mut restored: PqPricingState =
            serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        verify_pq_pricing_checkpoint(&restored, &inner, &root).unwrap();
        assert_eq!(
            s,
            recover_pq_pricing(&g, &genesis_hash(&g), &gov, &ShieldedState::empty(), h + 1)
                .unwrap()
        );
        assert_eq!(
            advance_pq_pricing_for_accepted_block(
                Some(&restored),
                &g,
                &genesis_hash(&g),
                &gov,
                h,
                &m,
                &inner
            ),
            Err(LocalUnavailable)
        );
        restored.epoch_used_units += 1;
        assert_eq!(
            verify_pq_pricing_checkpoint(&restored, &inner, &root),
            Err(PricingRoot)
        );
        prior = s;
    }
}

/// Start with a funded rehearsal parent and already scheduled gates. Exercise
/// the real proposal, certified write, cold page read and archived execution.
#[test]
fn certified_priced_shield_roundtrip() {
    let dir = unique_test_dir("pq-priced-roundtrip");
    let g = rehearsal_genesis(&dir);
    let store = NodeStore::new(&dir);
    let mut gov = store.read_governance().unwrap();
    for k in [
        GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT,
        postfiat_types::PQ_REHEARSAL_V1,
        START,
        PRICE,
    ] {
        gov.apply(change(&g, k, 1));
    }
    store.write_governance(&gov).unwrap();
    let mut ledger = store.read_ledger().unwrap();
    let mut shielded = store.read_shielded().unwrap();
    let auth = payment("pft-shield").parts().unwrap().0.account.unwrap();
    ledger.accounts[0].balance -= 1000;
    ledger
        .ensure_account(&format!("pf{}", bytes_to_hex(&auth.id)))
        .balance = 1000;
    store.write_ledger(&ledger).unwrap();
    let b = batch(&g, 1);
    let path = dir.join("priced.pqb");
    fs::write(
        &path,
        encode_binary_batch(&b, PqBlockQuota::default()).unwrap(),
    )
    .unwrap();
    let proposal = crate::mempool_proposals::build_ordered_batch_proposal_with_timings(
        &store, "shielded", &path, None, None,
    )
    .unwrap()
    .0;
    let repeated = crate::mempool_proposals::build_ordered_batch_proposal_with_timings(
        &store,
        "shielded",
        &path,
        None,
        Some(&[]),
    )
    .unwrap()
    .0;
    assert_eq!(proposal.state_root, repeated.state_root);
    check_envelopes(&g, &b, proposal.clone());
    let receipts = apply_shielded_batch(ApplyBatchOptions {
        data_dir: dir.clone(),
        batch_file: path,
        certificate_file: None,
    })
    .unwrap();
    assert!(receipts[0].accepted);
    assert_eq!(
        current_replicated_state_root(&store, &g).unwrap(),
        proposal.state_root
    );
    let cold = NodeStore::new(&dir).read_shielded().unwrap();
    let state = recover_pq_pricing(&g, &genesis_hash(&g), &gov, &cold, 2)
        .unwrap()
        .unwrap();
    assert_eq!(
        (state.epoch_used_units, state.epoch_target_units),
        (255, 512)
    );
    let registry = read_validator_registry_file(&dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    let mut block = super::dummy_block_record(1);
    block.header.batch_kind = "shielded".into();
    block.header.batch_id = b.batch_id.clone();
    let entry = BatchArchiveEntry {
        batch_kind: "shielded".into(),
        batch_id: b.batch_id.clone(),
        payload_json: serde_json::to_string(&b).unwrap(),
        payload_hash: proposal.payload_hash,
    };
    block.receipt_ids = receipts.iter().map(|r| r.tx_id.clone()).collect();
    block.header.receipt_count = block.receipt_ids.len() as u64;
    block_replay_wallet::verify_archived_payload_with_state(&g, &block, &entry, &gov, &cold)
        .unwrap();
    let mut bridge = store.read_bridge().unwrap();
    let replay = block_replay_wallet::replay_archived_payload(
        &g,
        &block,
        &entry,
        block_replay_wallet::RegistryReplayPolicy::Historical,
        block_replay_wallet::ArchivedReplayState {
            parent_numbered_count: None,
            governance: &mut gov,
            ledger: &mut ledger,
            shielded: &mut shielded,
            bridge: &mut bridge,
            validator_registry: &registry,
        },
    )
    .unwrap();
    assert_eq!(replay, receipts);
    assert_eq!(
        replicated_state_root(&g, &gov, &ledger, &[b.batch_id], &shielded, &bridge).unwrap(),
        proposal.state_root
    );
    fs::remove_dir_all(dir).unwrap();
}

// Exercise the transport mapping separately from certificate authentication.
fn check_envelopes(g: &Genesis, b: &ShieldedActionBatch, mut proposal: BlockProposalFile) {
    use crate::pq_transport::*;
    use postfiat_types::{
        FastPayFenceOriginV1, FastPayOperationKindV1, FastPayRecoveryDecisionV1,
        FastPayVersionFenceV1,
    };
    let hash = genesis_hash(g);
    let quota = PqBlockQuota::default();
    let quote = |s: &str| serde_json::to_string(s).unwrap();
    let body = quote(&serde_json::to_string(b).unwrap());
    let mut certificate: BlockCertificateFile = serde_json::from_value(serde_json::json!({
        "schema":"test", "chain_id":g.chain_id,"genesis_hash":hash,"protocol_version":1,"block_height":1,
        "certificate_id":"test", "certificate":super::dummy_block_record(1).header.certificate
    })).unwrap();
    for detached in [false, true] {
        let timeout = if detached {
            "x".repeat(320000)
        } else {
            String::new()
        };
        if detached {
            proposal
                .fastpay_pre_state_effects
                .push(FastPayVersionFenceV1 {
                    schema: "test".into(),
                    operation: FastPayOperationKindV1::Transfer,
                    origin: FastPayFenceOriginV1::Consensusless,
                    committee_epoch: 0,
                    registry_root: String::new(),
                    lock_id: String::new(),
                    inputs: vec![],
                    decision: FastPayRecoveryDecisionV1::Cancelled,
                    certificate: None,
                    decided_at_height: 1,
                    next_versions: vec![],
                });
            certificate.fastpay_pre_state_effects = proposal.fastpay_pre_state_effects.clone();
        }
        let proposal_json = serde_json::to_string(&proposal).unwrap();
        let vote = quote(&proposal_json);
        let cert = quote(&serde_json::to_string(&certificate).unwrap());
        let header = r#""schema":"test","topology_id":"t","frame":{},"auth":{"signature_hex":"aa"},"batch_kind":"shielded""#;
        let delivery_header = header.replace("aa", &timeout);
        for json in [
            format!(
                r#"{{{header},"block_height":1,"view":0,"batch_json":{body},"expected_proposal":{proposal_json},"required_parent":{{}},"timeout_certificate_json":"{timeout}"}}"#
            ),
            format!(
                r#"{{{header},"block_height":1,"view":0,"batch_json":{body},"proposal_json":{vote},"timeout_certificate_json":"{timeout}"}}"#
            ),
            format!(r#"{{{delivery_header},"payload_json":{body},"certificate_json":{cert}}}"#),
        ] {
            let frame = split_pq_envelope(&json, quota, &g.chain_id, &hash, 1).unwrap();
            assert_eq!(!frame.effects.is_empty(), detached);
            let chunks = frame.encode(6).unwrap();
            assert_eq!(chunks.len() > 1, detached);
            let mut decoded = PqFrame::decode(&chunks, 6).unwrap();
            let restore =
                |frame: &PqFrame| restore_pq_envelope(frame, quota, &g.chain_id, &hash, 1);
            assert_eq!(restore(&decoded).unwrap(), json);
            decoded.metadata = String::from_utf8(decoded.metadata)
                .unwrap()
                .replacen(":null", ":false", 1)
                .into_bytes();
            assert_eq!(restore(&decoded), Err(TransportInvalid));
        }
    }
}

#[test]
fn duplicate_proof_reversion_rejects_only_the_quota_pair() {
    let g = genesis();
    let mut gov = base(&g);
    gov.apply(change(
        &g,
        postfiat_types::GOVERNANCE_KIND_GOVERNANCE_BFT_QUORUM_V1_ACTIVATION_HEIGHT,
        1,
    ));
    record(&g, &mut gov, 100, START, 164);
    let ids = active_validator_ids(&gov).unwrap();
    let h = 292;
    let pair = vec![
        ratified_quota(&g, &ids, 24, U, 2100, h),
        ratified_quota(&g, &ids, 24, P, 8, h),
    ];
    let run = |state: &mut GovernanceState, h: u64, actions| {
        let b = GovernanceActionBatch::new(format!("batch-{h}"), actions);
        crate::execution_actions::execute_governance_batch_with_replay(
            state,
            None,
            Some(&g),
            &b,
            h,
            false,
            &[],
            None,
        )
    };
    for (at, p, u) in [(164, 8, 2048), (228, 16, 4096)] {
        let rows = run(
            &mut gov,
            at,
            vec![
                ratified_quota(&g, &ids, 24, P, p, at),
                ratified_quota(&g, &ids, 24, U, u, at),
            ],
        );
        assert!(rows.iter().all(|r| r.accepted), "{rows:?}");
    }
    assert!(gov
        .amendments
        .iter()
        .any(|a| a.amendment_id == pair[1].amendment_id));
    let prior = gov.clone();
    let rows = run(&mut gov, h, pair.clone());
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .all(|r| !r.accepted && r.code == GovernanceOrder.code()),
        "{rows:?}"
    );
    assert_eq!(gov, prior);
    // Force a late duplicate between the trial rows. Neither ID was in
    // the parent, so the first row actually executes before the second fails.
    let mut collision = pair.clone();
    collision[1].amendment_id = collision[0].amendment_id.clone();
    let rows = run(&mut gov, h, collision);
    assert_eq!(rows.len(), 2);
    assert!(rows
        .iter()
        .all(|r| !r.accepted && r.code == GovernanceOrder.code()));
    assert_eq!(gov, prior);
    let mut mixed = pair;
    mixed.insert(1, change(&g, GOVERNANCE_KIND_ORCHARD_POOL_PAUSE, 1));
    let rows = run(&mut gov, h, mixed);
    assert_eq!(rows.len(), 3);
    assert!(rows[1].accepted && gov.orchard_pool_paused, "{rows:?}");
    assert_eq!(rows[0].code, GovernanceOrder.code());
    assert_eq!(rows[2].code, GovernanceOrder.code());
    assert_eq!(gov.amendments.len(), prior.amendments.len() + 1);
    assert_eq!(
        gov.amendment_activation_records.len(),
        prior.amendment_activation_records.len() + 1
    );
    assert_eq!(
        consensus_artifacts::quota_at(&g, &gov, h + 64).unwrap(),
        PqBlockQuota::new(16, 4096).unwrap()
    );
}

#[test]
fn foreign_quota_domain_precedes_unsigned_quorum() {
    let dir = unique_test_dir("quota-domain");
    let g = rehearsal_genesis(&dir);
    let registry = read_validator_registry_file(&dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    let mut a = change(&g, START, 164);
    a.chain_id = "foreign".into();
    let b = GovernanceActionBatch::new("foreign", vec![a]);
    assert_eq!(
        consensus_artifacts::verify_live_signed_governance_batch(&g, &base(&g), &registry, &b, 100)
            .unwrap_err()
            .to_string(),
        GovernanceDomain.code()
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn pricing_cache_matches_uncached_history_and_validates_skips() {
    let g = genesis();
    let hash = genesis_hash(&g);
    let mut gov = ramp(&g);
    record(&g, &mut gov, 100, PRICE, 164);
    let empty = ShieldedState::empty();
    let mut expected = PqPricingState::initial(164);
    let mut h = 164;
    let schedule = gov.pq_quota_schedule(&g.chain_id, &hash, 1).unwrap();
    for end in [171, 196, 229, 292, 100_164, 100_165] {
        while h < end {
            let q = schedule[schedule.partition_point(|(due, _)| *due <= h) - 1].1;
            expected.apply_accepted_block(h, q, 0).unwrap();
            h += 1;
        }
        for _ in 0..2 {
            let now = std::time::Instant::now();
            assert_eq!(
                recover_pq_pricing(&g, &hash, &gov, &empty, h).unwrap(),
                Some(expected)
            );
            assert!(now.elapsed() < std::time::Duration::from_millis(250));
        }
    }
    let mut paid = empty.clone();
    paid.pq_pool_v1 = Some(
        crate::pq_pool_state::prepare_pair(
            &PqPool::default(),
            &payment("pft-shield"),
            chain(),
            100_164,
        )
        .unwrap()
        .0,
    );
    assert_eq!(
        recover_pq_pricing(&g, &hash, &gov, &paid, 100_165)
            .unwrap()
            .unwrap()
            .epoch_used_units,
        255
    );
    gov.amendment_activation_records.retain(|r| r.kind != U);
    assert_eq!(
        recover_pq_pricing(&g, &hash, &gov, &empty, 100_164),
        Err(LocalUnavailable)
    );
}

#[test]
fn pq_snapshot_quotes_internal_and_capped_exit_outside_grace() {
    use postfiat_types::PQ_REHEARSAL_ISSUE;
    let dir = unique_test_dir("quota-issued-mode");
    let g = rehearsal_genesis(&dir);
    let mut snapshot =
        crate::asset_orchard_pricing_reads::read_finalized_pair_snapshot(&dir).unwrap();
    snapshot.tip.height = 107;
    snapshot.governance = base(&g);
    snapshot
        .governance
        .apply(change(&g, "pq_payment_rehearsal_v1:fee:1", 1));
    let mut pricing = PqPricingState::initial(100);
    pricing.current_multiplier_bps = 30_000;
    let report = crate::private_pool_reads::snapshot_with_pq_quote(
        PrivatePoolSnapshotOptions {
            data_dir: dir.clone(),
            pool_id: postfiat_types::pq_payment::POOL_ID.into(),
            address: None,
            base_asset_id: None,
            quote_asset_id: None,
            inclusion_height: None,
        },
        &snapshot,
        |s| {
            Ok(effective_pq_fee_requirements_v1(
                &s.governance,
                s.tip.height + 1,
                Some(&pricing),
                None,
            )
            .unwrap())
        },
    )
    .unwrap();
    assert_eq!(report.inclusion_height, 108);
    assert_eq!(report.grace_blocks_remaining, Some(0));
    assert_eq!(
        report.issued_series_id,
        Some(Some(PQ_REHEARSAL_ISSUE.into()))
    );
    assert_eq!(
        report.pq_issued_fee,
        Some((PQ_REHEARSAL_ISSUE.into(), "2".into()))
    );
    let quote = report.effective_issued_fee.unwrap();
    assert_eq!(quote.internal.as_deref(), Some("3"));
    assert_eq!(quote.exit.as_deref(), Some("2"));
    let mut terms = payment("pfusdc-pay").parts().unwrap().0;
    terms.asset = hex_to_bytes(PQ_REHEARSAL_ISSUE)
        .unwrap()
        .try_into()
        .unwrap();
    let check = |terms: &postfiat_types::pq_payment::Terms, paid| {
        check_pq_fee_terms_v1(
            &snapshot.governance,
            terms,
            paid,
            108,
            Some(&pricing),
            false,
        )
    };
    assert_eq!(check(&terms, 3), Ok((3, 3)));
    assert_eq!(check(&terms, 2), Err(FeeMismatch));
    terms.mode = Mode::Exit;
    assert_eq!(check(&terms, 2), Ok((2, 2)));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn pq_snapshot_gates_issued_quotes_during_exit_freeze_and_pause() {
    let dir = unique_test_dir("quota-issued-freeze");
    let g = rehearsal_genesis(&dir);
    let store = NodeStore::new(&dir);
    for (paused, frozen) in [(false, true), (true, false), (true, true)] {
        let mut gov = base(&g);
        gov.apply(change(&g, "pq_payment_rehearsal_v1:fee:1", 1));
        if paused {
            gov.apply(amendment(&g, 0));
        }
        if frozen {
            gov.apply(change(&g, postfiat_types::PQ_EXIT_FREEZE_UNTIL_V1, 1));
        }
        store.write_governance(&gov).unwrap();
        let mut tip = store.read_chain_tip().unwrap();
        tip.state_root = current_replicated_state_root(&store, &g).unwrap();
        store.write_chain_tip(&tip).unwrap();
        let report = private_pool_snapshot(PrivatePoolSnapshotOptions {
            data_dir: dir.clone(),
            pool_id: postfiat_types::pq_payment::POOL_ID.into(),
            address: None,
            base_asset_id: None,
            quote_asset_id: None,
            inclusion_height: None,
        })
        .unwrap();
        assert_eq!(report.inclusion_height, 1);
        let issue = postfiat_types::PQ_REHEARSAL_ISSUE;
        assert_eq!(
            report.pq_issued_fee,
            (!frozen).then(|| (issue.into(), "1".into()))
        );
        assert_eq!(
            report.issued_series_id,
            Some((!paused || !frozen).then(|| issue.into()))
        );
        if paused && frozen {
            let json = serde_json::to_value(&report).unwrap();
            assert!(json.get("issued_series_id").unwrap().is_null());
        }
        let fees = report.effective_issued_fee.unwrap();
        assert_eq!(fees.internal.as_deref(), (!paused).then_some("1"));
        assert_eq!(fees.exit.as_deref(), (!frozen).then_some("1"));
        let accepted = report.accepted_issued_fees.unwrap();
        assert_eq!(accepted.internal.is_empty(), paused);
        assert_eq!(accepted.exit.is_empty(), frozen);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn flat_private_pool_quote_roundtrips() {
    let dir = unique_test_dir("quota-flat");
    let g = rehearsal_genesis(&dir);
    let store = NodeStore::new(&dir);
    for scheduled in [false, true] {
        if scheduled {
            let mut gov = store.read_governance().unwrap();
            gov.apply(change(&g, START, 1));
            gov.apply(change(&g, PRICE, 1));
            store.write_governance(&gov).unwrap();
            let mut tip = store.read_chain_tip().unwrap();
            tip.state_root = current_replicated_state_root(&store, &g).unwrap();
            store.write_chain_tip(&tip).unwrap();
        }
        let report = private_pool_snapshot(PrivatePoolSnapshotOptions {
            data_dir: dir.clone(),
            pool_id: postfiat_types::pq_payment::POOL_ID.into(),
            address: None,
            base_asset_id: None,
            quote_asset_id: None,
            inclusion_height: None,
        })
        .unwrap();
        let json = serde_json::to_string(&report).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["pq_fee_multiplier_bps"], 10000);
        assert!(v.get("pq_fee_quote").is_none());
        assert!(v.get("issued_series_id").unwrap().is_null());
        assert_eq!(v["next_fee_epoch_height"].as_u64(), scheduled.then_some(33));
        assert_eq!(
            serde_json::from_str::<PrivatePoolSnapshotReport>(&json).unwrap(),
            report
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

// Commit the pre-pricing prefix so the tip, ordered history and archive
// all authenticate the same parent at the 64-block governance boundary.
fn quota_parent(store: &NodeStore, g: &Genesis, gov: &GovernanceState, height: u64) {
    store.write_governance(gov).unwrap();
    let key = read_transfer_key_file(store.data_dir(), None).unwrap();
    let payer = payment("pft-shield").parts().unwrap().0.account.unwrap();
    let recipient = format!("pf{}", bytes_to_hex(&payer.id));
    let path = store.data_dir().join("prefix.json");
    for h in 1..=height {
        let tx = build_signed_transfer_for_key(
            g,
            &store.read_ledger().unwrap(),
            &key,
            recipient.clone(),
            20,
            h,
        )
        .unwrap();
        let b = postfiat_mempool_dag::build_transaction_batch(&mempool_batch_domain(g), vec![tx])
            .unwrap()
            .batch;
        write_batch_file(&path, &b).unwrap();
        let rows = apply_batch(ApplyBatchOptions {
            data_dir: store.data_dir().into(),
            batch_file: path.clone(),
            certificate_file: None,
        })
        .unwrap();
        assert!(rows[0].accepted, "height {h}: {rows:?}");
    }
}

#[test]
fn eight_shields_use_binary_batch_file_and_json_stays_bounded() {
    let dir = unique_test_dir("pq-8-file");
    let g = rehearsal_genesis(&dir);
    let store = NodeStore::new(&dir);
    let mut gov = store.read_governance().unwrap();
    for (k, v) in [
        (GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT, 1),
        (postfiat_types::PQ_REHEARSAL_V1, 1),
        (START, 1),
    ] {
        gov.apply(change(&g, k, v));
    }
    record(&g, &mut gov, 1, P, 8);
    record(&g, &mut gov, 1, U, 2048);
    quota_parent(&store, &g, &gov, 64);
    let source =
        build_shielded_action_batch(&g, vec![ShieldedAction::PqPaymentV1(payment("pft-shield"))])
            .unwrap();
    let input = dir.join("source.json");
    let output = dir.join("payments.pqb");
    write_shielded_action_batch_file(&input, &source).unwrap();
    // The meter charges repeated proofs too. Settlement checks serials separately.
    let options = |n| ShieldedAtomicBatchOptions {
        data_dir: dir.clone(),
        source_batch_files: vec![input.clone(); n],
        batch_file: output.clone(),
    };
    assert_eq!(
        create_shielded_atomic_batch(options(9))
            .unwrap_err()
            .to_string(),
        BlockLimit.code()
    );
    let expected = batch(&g, 8);
    if std::thread::available_parallelism().is_ok_and(|n| n.get() > 1) {
        assert_eq!(create_shielded_atomic_batch(options(8)).unwrap(), expected);
    } else {
        assert_eq!(
            create_shielded_atomic_batch(options(8))
                .unwrap_err()
                .to_string(),
            AdmissionVerifierBusy.code()
        );
        fs::write(
            &output,
            encode_binary_batch(&expected, PqBlockQuota::new(8, 2048).unwrap()).unwrap(),
        )
        .unwrap();
    }
    let bytes = fs::read(&output).unwrap();
    assert!(bytes.starts_with(b"PQB1") && bytes.len() > 1_048_576);
    let read =
        || consensus_artifacts::read_shielded_action_batch_file_for_chain(&store, &g, &output);
    let decoded = read().unwrap();
    assert_eq!(decoded, expected);
    assert_eq!(
        consensus_artifacts::check_pq_candidate(
            &g,
            &gov,
            65,
            &decoded,
            &store.read_shielded().unwrap(),
            &[]
        )
        .unwrap()
        .proofs,
        8
    );
    write_shielded_action_batch_file(&output, &expected).unwrap();
    assert!(read().unwrap_err().to_string().contains("1048576"));
    let mut too_big = bytes;
    too_big.resize(PQ_BATCH_LIMIT_BYTES as usize + 1, 0);
    fs::write(&output, too_big).unwrap();
    assert_eq!(read().unwrap_err().to_string(), TransportBudget.code());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn paused_exit_store_checkpoint_and_archived_replay() {
    let dir = unique_test_dir("pq-paused-exit");
    let g = rehearsal_genesis(&dir);
    let hash = genesis_hash(&g);
    let store = NodeStore::new(&dir);
    let mut gov = store.read_governance().unwrap();
    for (k, v) in [
        (GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT, 1),
        (postfiat_types::PQ_REHEARSAL_V1, 1),
        (START, 1),
        (PRICE, 63),
    ] {
        gov.apply(change(&g, k, v));
    }
    record(&g, &mut gov, 1, U, 1027);
    // Seed the rehearsal parent with the verified, funded input notes.
    let mut pool = PqPool::default();
    for name in ["pft-shield", "pft-pay", "pft-topup"] {
        pool = crate::pq_pool_state::prepare_pair(&pool, &payment(name), chain(), 1)
            .unwrap()
            .0;
    }
    let mut shielded = store.read_shielded().unwrap();
    let reserve = pool.head.assets[postfiat_types::pq_payment::NATIVE_ASSET_HEX].reserve;
    shielded.pq_pool_v1 = Some(pool);
    store.write_shielded(&shielded).unwrap();
    let mut ledger = store.read_ledger().unwrap();
    let payer = payment("pft-shield").parts().unwrap().0.account.unwrap();
    let recipient = format!("pf{}", bytes_to_hex(&payer.id));
    ledger.accounts[0].balance -= 1000 + reserve;
    ledger.ensure_account(&recipient).balance = 1000;
    store.write_ledger(&ledger).unwrap();
    gov.apply(amendment(&g, 0));
    quota_parent(&store, &g, &gov, 62);
    ledger = store.read_ledger().unwrap();
    let mut ordered = store.read_ordered_batches().unwrap();
    let mut bridge = store.read_bridge().unwrap();
    let registry = read_validator_registry_file(&dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    let key = read_transfer_key_file(&dir, None).unwrap();
    let mut parent = None;
    drop(store);
    for (h, used, target) in [
        (63, 0, 512),
        (64, 250, 1024),
        (65, 250, 1537),
        (66, 250, 2050),
    ] {
        let store = NodeStore::new(&dir);
        let prior = store.read_shielded().unwrap();
        if h == 65 {
            // Resume from the authenticated post-Exit checkpoint in a new store.
            let tip = store.read_chain_tip().unwrap();
            let inner = crate::state_commitment::replicated_inner_root(
                &g,
                &gov,
                &store.read_ledger().unwrap(),
                &ordered,
                None,
                &prior,
                &bridge,
            )
            .unwrap();
            parent = recover_pq_pricing(&g, &hash, &gov, &prior, tip.height + 1).unwrap();
            verify_pq_pricing_checkpoint(parent.as_ref().unwrap(), &inner, &tip.state_root)
                .unwrap();
            assert_eq!(parent.unwrap().epoch_used_units, 250);
            assert_eq!(
                prior
                    .pq_pool_v1
                    .as_ref()
                    .unwrap()
                    .indexes
                    .accepted_units(64),
                250
            );
        }
        let path = dir.join("candidate.json");
        let mut meter = PqBlockMeter::default();
        let kind = if h == 64 {
            let exit = payment("pft-exit");
            assert_eq!(exit.parts().unwrap().0.mode, Mode::Exit);
            let b = build_atomic_shielded_action_batch(&g, vec![ShieldedAction::PqPaymentV1(exit)])
                .unwrap();
            meter = consensus_artifacts::check_pq_candidate(&g, &gov, h, &b, &prior, &[]).unwrap();
            assert_eq!(meter.pq_verify_units, 250);
            write_shielded_action_batch_file(&path, &b).unwrap();
            "shielded"
        } else {
            let tx = build_signed_transfer_for_key(
                &g,
                &ledger,
                &key,
                recipient.clone(),
                10,
                if h > 64 { h - 1 } else { h },
            )
            .unwrap();
            let b =
                postfiat_mempool_dag::build_transaction_batch(&mempool_batch_domain(&g), vec![tx])
                    .unwrap()
                    .batch;
            write_batch_file(&path, &b).unwrap();
            "transparent"
        };
        let proposal = crate::mempool_proposals::build_ordered_batch_proposal_with_timings(
            &store, kind, &path, None, None,
        )
        .unwrap()
        .0;
        let options = ApplyBatchOptions {
            data_dir: dir.clone(),
            batch_file: path,
            certificate_file: None,
        };
        let receipts = if h == 64 {
            apply_shielded_batch(options)
        } else {
            apply_batch(options)
        }
        .unwrap();
        assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
        drop(store);
        let cold = NodeStore::new(&dir);
        let block = cold.read_blocks().unwrap().blocks.pop().unwrap();
        assert_eq!(block.header.height, h);
        assert_eq!(block.header.state_root, proposal.state_root);
        assert_eq!(
            current_replicated_state_root(&cold, &g).unwrap(),
            proposal.state_root
        );
        let entry = cold.read_batch_archive().unwrap().batches.pop().unwrap();
        assert_eq!(entry.payload_hash, proposal.payload_hash);
        block_replay_wallet::verify_archived_payload_with_state(&g, &block, &entry, &gov, &prior)
            .unwrap();
        let replay = block_replay_wallet::replay_archived_payload(
            &g,
            &block,
            &entry,
            block_replay_wallet::RegistryReplayPolicy::Historical,
            block_replay_wallet::ArchivedReplayState {
                parent_numbered_count: None,
                governance: &mut gov,
                ledger: &mut ledger,
                shielded: &mut shielded,
                bridge: &mut bridge,
                validator_registry: &registry,
            },
        )
        .unwrap();
        assert_eq!(replay, receipts);
        ordered.push(block.header.batch_id.clone());
        let inner = crate::state_commitment::replicated_inner_root(
            &g, &gov, &ledger, &ordered, None, &shielded, &bridge,
        )
        .unwrap();
        let (next, root) = advance_pq_pricing_for_accepted_block(
            parent.as_ref(),
            &g,
            &hash,
            &gov,
            h,
            &meter,
            &inner,
        )
        .unwrap();
        let next = next.unwrap();
        assert_eq!(
            (next.epoch_used_units, next.epoch_target_units),
            (used, target)
        );
        assert_eq!(root, proposal.state_root);
        assert_eq!(
            replicated_state_root(&g, &gov, &ledger, &ordered, &shielded, &bridge).unwrap(),
            root
        );
        let hydrated = cold.read_shielded().unwrap();
        // Force an uncached walk of every page as well as normal hydration.
        postfiat_storage::pq_pool::audit(&dir, &hydrated, None).unwrap();
        assert_eq!(hydrated, shielded);
        for state in [&hydrated, &shielded] {
            let recovered = recover_pq_pricing(&g, &hash, &gov, state, h + 1)
                .unwrap()
                .unwrap();
            assert_eq!(
                serde_json::to_vec(&recovered).unwrap(),
                serde_json::to_vec(&next).unwrap()
            );
            verify_pq_pricing_checkpoint(&recovered, &inner, &block.header.state_root).unwrap();
        }
        parent = Some(next);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn pack_mandatory_effects_first() {
    let q = PqBlockQuota::new(16, 4096).unwrap();
    let mut bytes = payment("pft-shield").bytes().to_vec();
    bytes.resize(156359, 0);
    let proof = 5361 + 14170;
    bytes[proof - 4..proof].copy_from_slice(&136828u32.to_le_bytes());
    let candidates = vec![PqPayment::from_bytes(bytes).unwrap(); 16];
    let encoded = vec![7; 1_713_362];
    let (effects, selected) =
        pq_transport::pack_mandatory_effects_first(&encoded, 35, q, &candidates).unwrap();
    assert_eq!(effects, encoded);
    assert_eq!(selected.len(), 6);
    assert!(check_transport_budget(8 + 6 * 156363, 1_713_362, 35).is_ok());
    assert_eq!(
        check_transport_budget(8 + 7 * 156363, 1_713_362, 35),
        Err(TransportBudget)
    );
    for len in [
        4_194_304 - 1_535_536 - 156_371 + 1,
        4_194_304 - 1_535_536 + 1,
    ] {
        let mandatory = vec![9; len];
        let (effects, selected) =
            pq_transport::pack_mandatory_effects_first(&mandatory, 35, q, &candidates).unwrap();
        assert!(selected.is_empty());
        assert_eq!(effects, mandatory);
    }
}

#[test]
fn operator_policy_per_peer_pending_cap() {
    let dir = unique_test_dir("pq-peer-limit");
    let g = rehearsal_genesis(&dir);
    let policy = build_pq_operator_policy_report(&dir, Default::default()).unwrap();
    assert_eq!(policy.max_pending_bytes_per_peer, 1_048_576);
    let make = |name: &str| {
        let action = ShieldedAction::PqPaymentV1(payment(name));
        let action_json = serde_json::to_string(&action).unwrap();
        let domain = PrivateActionSubmitDomain {
            chain_id: g.chain_id.clone(),
            genesis_hash: genesis_hash(&g),
            protocol_version: 1,
            pool_id: postfiat_types::pq_payment::POOL_ID.into(),
            session_scope: name.into(),
        };
        let b = build_atomic_shielded_action_batch(&g, vec![action]).unwrap();
        PrivateActionRecord {
            schema: PRIVATE_ACTION_RECORD_SCHEMA.into(),
            intent_id: private_action_intent_id(&domain.intent_domain(), &action_json).unwrap(),
            domain,
            action_hash: private_action_hash_for_json(&action_json).unwrap(),
            action_kind: "pq_payment_v1".into(),
            action_json,
            batch_id: b.batch_id.clone(),
            batch_json: serde_json::to_string(&b).unwrap(),
            state: PrivateActionState::Queued,
            received_height: 0,
            dispatch_count: 0,
            outcome: None,
        }
    };
    let mut first = make("pft-shield");
    let mut second = make("pft-pay");
    let third = make("pft-topup");
    let peer = Some("192.0.2.1:1010");
    let mut queue = PrivateActionAdmissionStore::open(&dir).unwrap();
    queue.write_from_peer(first.clone(), peer).unwrap();
    first.state = PrivateActionState::Dispatched;
    queue.write(first.clone()).unwrap();
    second.state = PrivateActionState::Unknown;
    queue.write_from_peer(second, peer).unwrap();
    drop(queue);
    // Displace the last-index cache so the journal must supply the bucket.
    drop(PrivateActionAdmissionStore::open(&dir.join("other")).unwrap());
    let mut queue = PrivateActionAdmissionStore::open(&dir).unwrap();
    let err = queue
        .write_from_peer(third.clone(), Some("[::ffff:192.0.2.1]:5050"))
        .unwrap_err();
    assert!(err.to_string().starts_with("private_action_queue_full"));
    assert!(queue.get(&third.intent_id).is_none());
    queue
        .write_from_peer(make("pft-exit"), Some("192.0.2.2:1010"))
        .unwrap();
    first.state = PrivateActionState::Rejected;
    queue.write(first).unwrap();
    queue.write_from_peer(third, peer).unwrap();
    drop(queue);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn local_verifier_faults_are_not_receipt_codes() {
    for e in [
        LocalUnavailable,
        PolicyInvalid,
        AdmissionTimeout,
        AdmissionVerifierBusy,
    ] {
        assert!(matches!(workers::ApplyError::from(e),workers::ApplyError::Local(f) if f==e));
    }
    for e in [InvalidProof, Encoding] {
        assert!(
            matches!(workers::ApplyError::from(e),workers::ApplyError::Rejected(code) if code==e.code())
        );
    }
    let mut frame = PqFrame {
        batch: b"PQB1".to_vec(),
        effects: vec![],
        metadata: vec![],
    };
    let mut raw = frame.encode(1).unwrap();
    raw[0][4..8].copy_from_slice(&3_000_001u32.to_le_bytes());
    assert_eq!(PqFrame::decode(&raw, 1), Err(TransportBudget));
    raw[0].resize(4_194_305, 0);
    assert_eq!(PqFrame::decode(&raw, 1), Err(TransportBudget));
    frame.batch.resize(3_000_001, 0);
    assert_eq!(frame.encode(1), Err(TransportBudget));
}

#[test]
fn rejected_quota_state_preserves_the_action_cause() {
    let g = genesis();
    let gov = ramp(&g);
    let mut ledger = LedgerState::new(vec![]);
    let mut shielded = ShieldedState::empty();
    let err = crate::execution_actions::execute_ordered_shielded_block(
        &g,
        &mut ledger,
        &mut shielded,
        &batch(&g, 1),
        292,
        asset_execution_compatibility_for_genesis_and_governance(&g, &gov),
        &gov,
        false,
        true,
        &[],
    )
    .unwrap_err()
    .to_string();
    assert!(
        err.contains("pq_state_rejected") && err.contains("pq_unfunded_source"),
        "{err}"
    );
    assert!(shielded.pq_pool_v1.is_none());
}

#[test]
fn cobalt_pq_block_and_fee_limits_precede_proof_verification() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("validator");
    let g = rehearsal_genesis(&dir);
    let store = NodeStore::new(&dir);
    let mut gov = store.read_governance().unwrap();
    for kind in [
        GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT,
        postfiat_types::PQ_REHEARSAL_V1,
        START,
    ] {
        gov.apply(change(&g, kind, 1));
    }
    store.write_governance(&gov).unwrap();
    let quota = consensus_artifacts::quota_at(&g, &gov, 1).unwrap();
    assert_eq!(quota, PqBlockQuota::default());
    let full = batch(&g, 4);
    let full_meter = meter(&g, &gov, 1, &full, 0).unwrap();
    assert_eq!(full_meter.pq_verify_units, 4 * PQ_VERIFY_UNITS_SHIELD);
    // Governance couples the two caps. Test the independent unit guard at
    // the meter boundary with a partially consumed verification allowance.
    let before = PqBlockMeter {
        pq_verify_units: quota.max_pq_verify_units_per_block - PQ_VERIFY_UNITS_SHIELD + 1,
        ..Default::default()
    };
    let mut charged = before;
    assert_eq!(charged.charge(Mode::Shield, 1, quota), Err(BlockUnitLimit));
    assert_eq!(charged, before);

    let shield = payment("pft-shield");
    let (terms, signature, inner) = shield.parts().unwrap();
    let mut underpaid = inner.to_vec();
    let floor = postfiat_execution::MIN_TRANSFER_FEE.max(postfiat_types::PQ_REHEARSAL_MIN_FEE);
    underpaid[104..112].copy_from_slice(&(floor - 1).to_le_bytes());
    let low = PqPayment::encode(&terms, signature, &underpaid).unwrap();
    let cheap =
        build_atomic_shielded_action_batch(&g, vec![ShieldedAction::PqPaymentV1(low)]).unwrap();
    let file = dir.join("candidate.pqb");
    let starts = workers::proof_verifications();
    for (candidate, expected) in [(batch(&g, 5), BlockLimit), (cheap, MinimumFee)] {
        assert_eq!(
            meter(&g, &gov, 1, &candidate, 0).unwrap_err().to_string(),
            expected.code()
        );
        // Use a wider encoding allowance to exercise the receiving node's own limit.
        fs::write(
            &file,
            encode_binary_batch(&candidate, PqBlockQuota::new(8, 2048).unwrap()).unwrap(),
        )
        .unwrap();
        // This fixture installs governance at genesis. Exercise the same
        // proposal builder as the priced roundtrip without replaying a log.
        let error = crate::mempool_proposals::build_ordered_batch_proposal_with_timings(
            &store,
            BATCH_KIND_SHIELDED,
            &file,
            None,
            None,
        )
        .unwrap_err();
        assert_eq!(error.to_string(), expected.code());
        assert_eq!(workers::proof_verifications(), starts);
    }
}
