// `owned_fence_status`: a validator signs "anchored" or "cancelled" only from
// certified-block state, and "not terminal at H" otherwise.

fn fence_status_at(dir: &Path, index: usize, lock_id: &str) -> postfiat_types::FastPayFenceStatusV2 {
    owned_fence_status_v3(
        NodeOptions {
            data_dir: dir.to_path_buf(),
        },
        &format!("validator-{index}"),
        lock_id,
    )
    .expect("fence status")
}

/// Not terminal at `observed_height`, and signed by a committee member.
fn assert_not_terminal(
    dir: &Path,
    status: &postfiat_types::FastPayFenceStatusV2,
    observed_height: u64,
) {
    assert_eq!(status.terminal_answer(), (None, None, None));
    assert_eq!(status.anchored_at_or_before_height, None);
    assert_eq!(status.observed_height, observed_height);
    let ledger = NodeStore::new(dir).read_ledger().unwrap();
    let key = ledger
        .fastpay_recovery_committees
        .iter()
        .find(|committee| committee.committee_epoch == status.committee_epoch)
        .and_then(|committee| {
            committee
                .validators
                .iter()
                .find(|member| member.validator_id == status.validator_id)
        })
        .map(|member| member.public_key_hex.clone())
        .expect("committee member");
    assert!(postfiat_execution::verify_fastpay_fence_status_v2(
        status, &key
    ));
}

fn active_fastpay_unwrap(
    dirs: &[PathBuf],
    owner: &postfiat_crypto_provider::MlDsa65KeyPair,
    transfer: &postfiat_types::OwnedTransferCertificateV3,
) -> postfiat_types::OwnedUnwrapCertificateV3 {
    let mut order = postfiat_types::OwnedUnwrapOrderV3 {
        domain: transfer.order.domain.clone(),
        recovery: transfer.order.recovery.clone(),
        inputs: transfer.order.inputs.clone(),
        to_address: "pffencestatusunwrap000000000000000000001".into(),
        amount: transfer.order.outputs[0].value,
        fee: transfer.order.fee,
        asset: "PFT".into(),
        nonce: 44,
        memos: Vec::new(),
    };
    order.recovery.lock_id = postfiat_types::fastpay_unwrap_lock_id_v1(&order);
    let bytes = postfiat_execution::owned_unwrap_v3_signing_bytes(&order);
    let owner_signature_hex = bytes_to_hex(
        &ml_dsa_65_sign_with_context(
            &owner.private_key,
            &bytes,
            postfiat_execution::OWNED_UNWRAP_CONTEXT_V3,
        )
        .unwrap(),
    );
    let keys = read_validator_key_file(&dirs[0].join(VALIDATOR_KEYS_FILE)).unwrap();
    let votes = keys
        .validators
        .iter()
        .take(5)
        .map(|key| postfiat_types::OwnedUnwrapVote {
            validator_id: key.node_id.clone(),
            signature_hex: bytes_to_hex(
                &ml_dsa_65_sign_with_context(
                    &hex_to_bytes(&key.private_key_hex).unwrap(),
                    &bytes,
                    postfiat_execution::OWNED_UNWRAP_CONTEXT_V3,
                )
                .unwrap(),
            ),
        })
        .collect();
    postfiat_types::OwnedUnwrapCertificateV3 {
        order,
        owner_pubkey_hex: bytes_to_hex(&owner.public_key),
        owner_signature_hex,
        votes,
    }
}

#[test]
fn owned_fence_status_anchors_an_unwrap_only_at_its_certified_block_and_after_restart() {
    let (root, dirs, owner) = active_fastpay_fixture();
    let transfer = active_fastpay_transfer(&dirs, &owner);
    let unwrap = active_fastpay_unwrap(&dirs, &owner, &transfer);
    let lock_id = unwrap.order.recovery.lock_id.clone();
    let json = serde_json::to_string(&unwrap).unwrap();
    let mut acks = Vec::new();
    for (index, dir) in dirs.iter().take(5).enumerate() {
        // Applied speculatively and acknowledged: still not terminal.
        let ack: postfiat_types::FastPayApplyAckV1 = serde_json::from_str(
            &owned_unwrap_apply_v3(
                NodeOptions {
                    data_dir: dir.clone(),
                },
                &json,
                &format!("validator-{index}"),
            )
            .unwrap(),
        )
        .unwrap();
        acks.push(ack);
        assert_not_terminal(dir, &fence_status_at(dir, index, &lock_id), 1);
    }
    let batch_file = root.join("fence-status-anchor-batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: dirs[0].clone(),
        key_file: None,
        to: "pffastpayanchor00000000000000000000000001".into(),
        amount: 1,
        batch_file: batch_file.clone(),
    })
    .unwrap();
    let (cert_file, proposal) = active_fastpay_certify(&dirs[0], &root, batch_file.clone());
    assert_eq!(proposal.fastpay_pre_state_effects.len(), 1);
    // A certified proposal that is not yet this node's committed block does
    // not anchor anything here.
    for (index, dir) in dirs.iter().enumerate().take(5) {
        assert_not_terminal(dir, &fence_status_at(dir, index, &lock_id), 1);
    }
    for dir in &dirs {
        apply_batch(ApplyBatchOptions {
            data_dir: dir.clone(),
            batch_file: batch_file.clone(),
            certificate_file: Some(cert_file.clone()),
        })
        .unwrap();
    }
    let committee = NodeStore::new(&dirs[0]).read_ledger().unwrap().fastpay_recovery_committees[0].clone();
    let statuses = dirs
        .iter()
        .take(5)
        .enumerate()
        .map(|(index, dir)| fence_status_at(dir, index, &lock_id))
        .collect::<Vec<_>>();
    for status in &statuses {
        assert_eq!(status.anchored_at_or_before_height, Some(2));
        assert_eq!(status.observed_height, 2);
        assert_eq!(status.operation, Some(postfiat_types::FastPayOperationKindV1::Unwrap));
        // The fence digest is the apply acknowledgement's terminal state.
        assert_eq!(status.fence_digest.as_deref(), Some(acks[0].terminal_state_digest.as_str()));
        assert!(matches!(
            status.decision,
            Some(postfiat_types::FastPayRecoveryDecisionV1::Confirmed { ref certificate_digest, .. })
                if *certificate_digest == acks[0].certificate_digest
        ));
    }
    let proved = postfiat_execution::verify_fastpay_fence_status_quorum_ml_dsa_v2(
        &statuses,
        &committee,
        &committee.registry_root,
        &lock_id,
    )
    .expect("a quorum of distinct members proves the anchored unwrap");
    assert_eq!((proved.anchored_at_or_before_height, proved.signers.len()), (Some(2), 5));
    // A restart (no cached answer) gives the same answer at the same tip.
    clear_fastpay_fence_status_cache_for_data_dirs(&dirs);
    for (index, dir) in dirs.iter().take(5).enumerate() {
        assert_eq!(
            fence_status_at(dir, index, &lock_id).terminal_answer(),
            statuses[index].terminal_answer()
        );
    }
    // Repeated reads at one tip are served from the cache: no new signature.
    assert_eq!(fence_status_at(&dirs[0], 0, &lock_id), fence_status_at(&dirs[0], 0, &lock_id));
    // A registered validator outside the committee (validator-5 here) gets a
    // typed refusal, not an unsigned answer; an unknown one fails closed.
    for (validator, code) in [
        ("validator-5", "fastpay_fence_status_not_a_signer"),
        ("validator-9", "not in the local validator registry"),
    ] {
        let refused = owned_fence_status_v3(
            NodeOptions {
                data_dir: dirs[5].clone(),
            },
            validator,
            &lock_id,
        )
        .unwrap_err();
        assert!(refused.to_string().contains(code), "{refused}");
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn owned_fence_status_never_reports_a_rolled_back_speculative_effect_anchored() {
    let (root, dirs, owner) = active_fastpay_fixture();
    let certificate = active_fastpay_transfer(&dirs, &owner);
    let lock_id = certificate.order.recovery.lock_id.clone();
    let batch_file = root.join("omitting-batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: dirs[0].clone(),
        key_file: None,
        to: "pffastpayanchor00000000000000000000000001".into(),
        amount: 1,
        batch_file: batch_file.clone(),
    })
    .unwrap();
    let (cert_file, proposal) = active_fastpay_certify(&dirs[5], &root, batch_file.clone());
    assert!(proposal.fastpay_pre_state_effects.is_empty());
    owned_apply_v3(
        NodeOptions {
            data_dir: dirs[0].clone(),
        },
        &serde_json::to_string(&certificate).unwrap(),
        "validator-0",
    )
    .unwrap();
    // Speculatively applied on node 0 only.
    assert_not_terminal(&dirs[0], &fence_status_at(&dirs[0], 0, &lock_id), 1);
    for (index, dir) in dirs.iter().enumerate() {
        apply_batch(ApplyBatchOptions {
            data_dir: dir.clone(),
            batch_file: batch_file.clone(),
            certificate_file: Some(cert_file.clone()),
        })
        .unwrap();
        // The certified block omitted the effect and node 0 rolled it back.
        if index < 5 {
            assert_not_terminal(dir, &fence_status_at(dir, index, &lock_id), 2);
        }
    }
    clear_fastpay_fence_status_cache_for_data_dirs(&dirs);
    assert_not_terminal(&dirs[0], &fence_status_at(&dirs[0], 0, &lock_id), 2);
    std::fs::remove_dir_all(root).unwrap();
}

const OMITTED_EFFECT: &str = "block proposal omitted a locally durable unanchored FastPay effect";
const SIGNERS: usize = 5;

/// A certified transfer block, proposed from one validator's own data.
struct NextBlock {
    batch_file: PathBuf,
    cert_file: PathBuf,
    proposal_file: PathBuf,
    proposal: BlockProposalFile,
}

impl NextBlock {
    fn certify(root: &Path, dirs: &[PathBuf], proposer: usize, name: &str) -> Self {
        let batch_file = root.join(format!("{name}-batch.json"));
        create_transfer_batch(BatchTransferOptions {
            data_dir: dirs[0].clone(),
            key_file: None,
            to: "pffastpayanchor00000000000000000000000001".into(),
            amount: 1,
            batch_file: batch_file.clone(),
        })
        .unwrap();
        let (cert_file, proposal) = active_fastpay_certify(&dirs[proposer], root, batch_file.clone());
        Self {
            batch_file,
            cert_file,
            proposal_file: root.join("proposal.json"),
            proposal,
        }
    }

    /// The check a validator runs on the proposal, from its own data, before
    /// it votes.
    fn vote_check(&self, dir: &Path) -> std::io::Result<()> {
        let store = NodeStore::new(dir);
        crate::block_vote_target(
            &store,
            &store.read_genesis().unwrap(),
            Some(&self.batch_file),
            Some(&self.proposal_file),
            None,
            Some(self.proposal.block_height),
        )
        .map(|_| ())
    }

    fn commit(&self, dirs: &[PathBuf]) {
        for dir in dirs {
            apply_batch(ApplyBatchOptions {
                data_dir: dir.clone(),
                batch_file: self.batch_file.clone(),
                certificate_file: Some(self.cert_file.clone()),
            })
            .unwrap();
        }
    }

    fn locks(&self) -> Vec<String> {
        self.proposal
            .fastpay_pre_state_effects
            .iter()
            .map(|effect| effect.lock_id.clone())
            .collect()
    }
}

/// `dirs[index]` takes the step as `validator-{index}`.
fn take_fastpay_step(dirs: &[PathBuf], certificate: &postfiat_types::OwnedTransferCertificateV3) {
    let json = serde_json::to_string(certificate).unwrap();
    for (index, dir) in dirs.iter().enumerate() {
        owned_apply_v3(
            NodeOptions {
                data_dir: dir.clone(),
            },
            &json,
            &format!("validator-{index}"),
        )
        .expect("the signer takes the step and answers ok");
    }
}

fn anchored_heights(dirs: &[PathBuf], lock_id: &str) -> Vec<Option<u64>> {
    clear_fastpay_fence_status_cache_for_data_dirs(dirs);
    dirs.iter()
        .take(SIGNERS)
        .enumerate()
        .map(|(index, dir)| fence_status_at(dir, index, lock_id).anchored_at_or_before_height)
        .collect()
}

fn carried_over_locks(dir: &Path) -> Vec<String> {
    let store = NodeStore::new(dir);
    crate::carried_over_fastpay_effects(&store, &read_fastpay_ledger(&store).unwrap())
        .unwrap()
        .into_iter()
        .map(|effect| effect.lock_id)
        .collect()
}

/// Tracker, "A FastPay step that never reaches a block": every validator
/// checks the next block before the step reaches it, then every signer takes
/// the step at the old tip and answers ok, then that block is committed
/// without it. The next proposer offers the step and every validator accepts
/// the block that carries it.
#[test]
fn fastpay_step_taken_by_every_signer_after_the_next_block_was_checked_is_anchored_later() {
    let (root, dirs, owner) = active_fastpay_fixture();
    let certificate = active_fastpay_transfer(&dirs, &owner);
    let lock_id = certificate.order.recovery.lock_id.clone();

    let first = NextBlock::certify(&root, &dirs, 0, "first");
    assert!(first.proposal.fastpay_pre_state_effects.is_empty());
    for dir in &dirs {
        first.vote_check(dir).expect("vote check before the step");
    }
    take_fastpay_step(&dirs[..SIGNERS], &certificate);
    // The same check made now refuses the block: it holds only before the step.
    for dir in dirs.iter().take(SIGNERS) {
        let refused = first.vote_check(dir).unwrap_err();
        assert!(refused.to_string().contains(OMITTED_EFFECT), "{refused}");
    }
    first.commit(&dirs);

    let second = NextBlock::certify(&root, &dirs, 0, "second");
    assert_eq!(
        second.locks(),
        vec![lock_id.clone()],
        "the next block must carry the step every signer took"
    );
    for dir in &dirs {
        second.vote_check(dir).expect("every validator accepts the block");
    }
    second.commit(&dirs);
    assert_eq!(anchored_heights(&dirs, &lock_id), vec![Some(3); SIGNERS]);
    // Once anchored, the step is never offered again.
    let third = NextBlock::certify(&root, &dirs, 0, "third");
    assert!(third.locks().is_empty());
    third.commit(&dirs);
    std::fs::remove_dir_all(root).unwrap();
}

/// A step only one validator took: the first block after it leaves it out as
/// today, and no later block is refused for leaving it out. When the holder
/// proposes, it offers the step and the validators that never took it accept.
#[test]
fn a_minority_fastpay_step_is_never_demanded_and_is_anchored_when_a_holder_proposes() {
    let (root, dirs, owner) = active_fastpay_fixture();
    let certificate = active_fastpay_transfer(&dirs, &owner);
    let lock_id = certificate.order.recovery.lock_id.clone();
    take_fastpay_step(&dirs[..1], &certificate);

    let omitting = NextBlock::certify(&root, &dirs, 5, "omitting");
    assert!(omitting.proposal.fastpay_pre_state_effects.is_empty());
    let refused = omitting.vote_check(&dirs[0]).unwrap_err();
    assert!(refused.to_string().contains(OMITTED_EFFECT), "{refused}");
    for dir in &dirs[1..] {
        omitting.vote_check(dir).expect("a validator without the step accepts");
    }
    omitting.commit(&dirs);

    let without = NextBlock::certify(&root, &dirs, 5, "without");
    assert!(without.proposal.fastpay_pre_state_effects.is_empty());
    for dir in &dirs {
        without.vote_check(dir).expect("a carried-over step is never demanded");
    }
    without.commit(&dirs);
    assert_not_terminal(&dirs[0], &fence_status_at(&dirs[0], 0, &lock_id), 3);

    let offering = NextBlock::certify(&root, &dirs, 0, "offering");
    assert_eq!(offering.locks(), vec![lock_id.clone()]);
    for dir in &dirs {
        offering.vote_check(dir).expect("every validator accepts the offered step");
    }
    offering.commit(&dirs);
    assert_eq!(anchored_heights(&dirs, &lock_id), vec![Some(4); SIGNERS]);
    std::fs::remove_dir_all(root).unwrap();
}

/// The block in between spends the input of a step that missed a block: the
/// step is never offered again, so the same money cannot move twice.
#[test]
fn a_carried_over_fastpay_step_whose_input_was_spent_is_never_offered() {
    let (root, dirs, owner) = active_fastpay_fixture();
    let transfer = active_fastpay_transfer(&dirs, &owner);
    // Signed straight from the keys: a second order on the same input, which
    // honest signers never certify, lets a block spend that input.
    let unwrap = active_fastpay_unwrap(&dirs, &owner, &transfer);
    take_fastpay_step(&dirs[..1], &transfer);
    owned_unwrap_apply_v3(
        NodeOptions {
            data_dir: dirs[1].clone(),
        },
        &serde_json::to_string(&unwrap).unwrap(),
        "validator-1",
    )
    .unwrap();

    let spending = NextBlock::certify(&root, &dirs, 1, "spending");
    assert_eq!(spending.locks(), vec![unwrap.order.recovery.lock_id.clone()]);
    spending.commit(&dirs);
    assert!(carried_over_locks(&dirs[0]).is_empty());

    let next = NextBlock::certify(&root, &dirs, 0, "next");
    assert!(next.proposal.fastpay_pre_state_effects.is_empty());
    next.commit(&dirs);
    clear_fastpay_fence_status_cache_for_data_dirs(&dirs);
    let lock_id = &transfer.order.recovery.lock_id;
    assert_not_terminal(&dirs[0], &fence_status_at(&dirs[0], 0, lock_id), 3);
    std::fs::remove_dir_all(root).unwrap();
}

/// A step that missed a block is offered only while its order window is open,
/// although the journal keeps it until its recovery window closes.
#[test]
fn a_carried_over_fastpay_step_is_not_offered_after_its_order_window_closed() {
    let (root, dirs, owner) = active_fastpay_fixture();
    let mut order = active_fastpay_order(&dirs, ACTIVE_INPUT);
    order.recovery.expires_at_height = 2;
    let certificate = active_fastpay_transfer_of_order(&dirs, &owner, order);
    let lock_id = certificate.order.recovery.lock_id.clone();
    take_fastpay_step(&dirs[..1], &certificate);

    NextBlock::certify(&root, &dirs, 5, "omitting").commit(&dirs);
    // Tip 2 is the last parent inside the window.
    assert_eq!(carried_over_locks(&dirs[0]), vec![lock_id.clone()]);
    NextBlock::certify(&root, &dirs, 5, "closing").commit(&dirs);
    assert!(carried_over_locks(&dirs[0]).is_empty());

    let late = NextBlock::certify(&root, &dirs, 0, "late");
    assert!(late.proposal.fastpay_pre_state_effects.is_empty());
    late.commit(&dirs);
    clear_fastpay_fence_status_cache_for_data_dirs(&dirs);
    assert_not_terminal(&dirs[0], &fence_status_at(&dirs[0], 0, &lock_id), 4);
    std::fs::remove_dir_all(root).unwrap();
}

/// The offer is read from the durable journal, so a restart between the block
/// that left the step out and the next proposal keeps the step a candidate.
#[test]
fn a_carried_over_fastpay_step_stays_a_candidate_across_a_restart() {
    let (root, dirs, owner) = active_fastpay_fixture();
    let certificate = active_fastpay_transfer(&dirs, &owner);
    let lock_id = certificate.order.recovery.lock_id.clone();
    take_fastpay_step(&dirs[..1], &certificate);
    NextBlock::certify(&root, &dirs, 5, "omitting").commit(&dirs);

    // A restart drops every process-local FastPay cache and prewarms again.
    crate::invalidate_fastpay_ledger_cache(&dirs[0]);
    clear_fastpay_fence_status_cache_for_data_dirs(&dirs);
    crate::prewarm_fastpay_ledger_cache_from_sidecar(&dirs[0]);

    let offering = NextBlock::certify(&root, &dirs, 0, "offering");
    assert_eq!(offering.locks(), vec![lock_id.clone()]);
    offering.commit(&dirs);
    assert_eq!(anchored_heights(&dirs, &lock_id), vec![Some(3); SIGNERS]);
    std::fs::remove_dir_all(root).unwrap();
}

/// Two steps that missed a block spend the same input, because the owner
/// signed twice: together they fail the check every peer runs. The proposer
/// then offers them one at a time, so the first still reaches a block that
/// every validator accepts and the second never does.
#[test]
fn a_failing_carried_over_fastpay_step_does_not_keep_a_valid_one_out() {
    let (root, dirs, owner) = active_fastpay_fixture();
    let transfer = active_fastpay_transfer(&dirs, &owner);
    let unwrap = active_fastpay_unwrap(&dirs, &owner, &transfer);
    take_fastpay_step(&dirs[..1], &transfer);
    NextBlock::certify(&root, &dirs, 5, "omitting-transfer").commit(&dirs);
    // The view skips the left-out transfer, so its input is free there again.
    owned_unwrap_apply_v3(
        NodeOptions {
            data_dir: dirs[0].clone(),
        },
        &serde_json::to_string(&unwrap).unwrap(),
        "validator-0",
    )
    .unwrap();
    NextBlock::certify(&root, &dirs, 5, "omitting-unwrap").commit(&dirs);
    let mut locks = vec![
        transfer.order.recovery.lock_id.clone(),
        unwrap.order.recovery.lock_id.clone(),
    ];
    locks.sort();
    assert_eq!(carried_over_locks(&dirs[0]), locks);

    let offering = NextBlock::certify(&root, &dirs, 0, "offering");
    assert_eq!(offering.locks(), vec![locks[0].clone()]);
    for dir in &dirs {
        offering
            .vote_check(dir)
            .expect("every validator accepts the step that passes");
    }
    offering.commit(&dirs);
    assert_eq!(anchored_heights(&dirs, &locks[0]), vec![Some(4); SIGNERS]);
    assert!(carried_over_locks(&dirs[0]).is_empty());
    std::fs::remove_dir_all(root).unwrap();
}

/// Twenty transfers and an unwrap of the last transfer's input missed a block,
/// so the whole offer fails late, at whichever of that pair comes second. Each
/// one-at-a-time try checks every step kept so far again: 15 tries check
/// 1 + 2 + ... + 15 = 120 steps, and a 16th would pass the bound of 128. So
/// the proposal carries the first 15 steps (without the bound it made 21 tries
/// and carried 20), every validator accepts it, and the others wait for a later
/// block.
#[test]
fn a_declined_carried_over_offer_checks_a_bounded_number_of_steps() {
    const TRANSFERS: usize = 20;
    const BOUNDED_TRIES: usize = 15;
    let ids = (0..TRANSFERS)
        .map(|index| format!("{ACTIVE_INPUT_ID}-{index:02}"))
        .collect::<Vec<_>>();
    let (root, dirs, owner) = active_fastpay_fixture_with_inputs(
        unique_test_dir("postfiat-fastpay-bounded-retries"),
        0,
        ACTIVE_INPUT,
        &ids.iter().map(String::as_str).collect::<Vec<_>>(),
        true,
    );
    let mut transfers = ids
        .iter()
        .enumerate()
        .map(|(index, id)| {
            let mut order = active_fastpay_order(&dirs, ACTIVE_INPUT);
            order.inputs[0].id = id.clone();
            // Another nonce per step, so no two steps create the same output.
            order.nonce += index as u64;
            let transfer = active_fastpay_transfer_of_order(&dirs, &owner, order);
            take_fastpay_step(&dirs[..1], &transfer);
            transfer
        })
        .collect::<Vec<_>>();
    transfers.sort_by_key(|transfer| transfer.order.recovery.lock_id.clone());
    let last = transfers.last().unwrap();
    let unwrap = active_fastpay_unwrap(&dirs, &owner, last);
    NextBlock::certify(&root, &dirs, 5, "omitting-transfers").commit(&dirs);
    owned_unwrap_apply_v3(
        NodeOptions {
            data_dir: dirs[0].clone(),
        },
        &serde_json::to_string(&unwrap).unwrap(),
        "validator-0",
    )
    .unwrap();
    NextBlock::certify(&root, &dirs, 5, "omitting-unwrap").commit(&dirs);
    let unwrap_lock = unwrap.order.recovery.lock_id.clone();
    let mut offered = transfers
        .iter()
        .map(|transfer| transfer.order.recovery.lock_id.clone())
        .chain([unwrap_lock.clone()])
        .collect::<Vec<_>>();
    offered.sort();
    assert_eq!(carried_over_locks(&dirs[0]), offered);

    let offering = NextBlock::certify(&root, &dirs, 0, "offering");
    let (kept, waiting) = offered.split_at(BOUNDED_TRIES);
    assert_eq!(offering.locks(), kept);
    for dir in &dirs {
        offering
            .vote_check(dir)
            .expect("every validator accepts the bounded offer");
    }
    offering.commit(&dirs);
    // A kept unwrap spends the last transfer's input, so that transfer is gone.
    let spent = kept
        .contains(&unwrap_lock)
        .then(|| last.order.recovery.lock_id.clone());
    let still_carried = waiting
        .iter()
        .filter(|lock| Some(*lock) != spent.as_ref())
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(carried_over_locks(&dirs[0]), still_carried);
    std::fs::remove_dir_all(root).unwrap();
}

/// A step that missed a block and a step taken at the current tip go into one
/// block, in lock order, and every validator accepts it.
#[test]
fn a_carried_over_fastpay_step_and_a_step_of_the_current_tip_share_one_block() {
    let (root, dirs, owner) = active_fastpay_fixture_with_inputs(
        unique_test_dir("postfiat-fastpay-carried-and-tip"),
        0,
        ACTIVE_INPUT,
        &[ACTIVE_INPUT_ID, SECOND_ACTIVE_INPUT_ID],
        true,
    );
    let carried = active_fastpay_transfer(&dirs, &owner);
    take_fastpay_step(&dirs[..1], &carried);
    NextBlock::certify(&root, &dirs, 5, "omitting").commit(&dirs);
    let mut order = active_fastpay_order(&dirs, ACTIVE_INPUT);
    order.inputs[0].id = SECOND_ACTIVE_INPUT_ID.into();
    // Another nonce, so the two steps do not create the same output.
    order.nonce += 1;
    let at_tip = active_fastpay_transfer_of_order(&dirs, &owner, order);
    take_fastpay_step(&dirs[..SIGNERS], &at_tip);

    let both = NextBlock::certify(&root, &dirs, 0, "both");
    let mut locks = vec![
        carried.order.recovery.lock_id.clone(),
        at_tip.order.recovery.lock_id.clone(),
    ];
    locks.sort();
    assert_eq!(both.locks(), locks);
    for dir in &dirs {
        both.vote_check(dir)
            .expect("every validator accepts both steps in one block");
    }
    both.commit(&dirs);
    for lock_id in &locks {
        assert_eq!(anchored_heights(&dirs, lock_id), vec![Some(3); SIGNERS]);
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// On the last parent inside the order window the step still reaches a block
/// that every validator accepts, not only the proposer's candidate list.
#[test]
fn a_carried_over_fastpay_step_is_anchored_on_the_last_parent_inside_its_window() {
    let (root, dirs, owner) = active_fastpay_fixture();
    let mut order = active_fastpay_order(&dirs, ACTIVE_INPUT);
    order.recovery.expires_at_height = 2;
    let certificate = active_fastpay_transfer_of_order(&dirs, &owner, order);
    let lock_id = certificate.order.recovery.lock_id.clone();
    take_fastpay_step(&dirs[..1], &certificate);
    NextBlock::certify(&root, &dirs, 5, "omitting").commit(&dirs);

    let boundary = NextBlock::certify(&root, &dirs, 0, "boundary");
    assert_eq!(boundary.locks(), vec![lock_id.clone()]);
    for dir in &dirs {
        boundary
            .vote_check(dir)
            .expect("every validator accepts the step at the end of its window");
    }
    boundary.commit(&dirs);
    assert_eq!(anchored_heights(&dirs, &lock_id), vec![Some(3); SIGNERS]);
    std::fs::remove_dir_all(root).unwrap();
}

/// Certifies a plain transfer batch on every node and returns its proposal.
fn commit_transfer_block(
    root: &Path,
    dirs: &[PathBuf],
    name: &str,
) -> BlockProposalFile {
    let batch_file = root.join(format!("{name}-batch.json"));
    create_transfer_batch(BatchTransferOptions {
        data_dir: dirs[0].clone(),
        key_file: None,
        to: "pffastpayanchor00000000000000000000000001".into(),
        amount: 1,
        batch_file: batch_file.clone(),
    })
    .unwrap();
    let (cert_file, proposal) = active_fastpay_certify(&dirs[0], root, batch_file.clone());
    for dir in dirs {
        apply_batch(ApplyBatchOptions {
            data_dir: dir.clone(),
            batch_file: batch_file.clone(),
            certificate_file: Some(cert_file.clone()),
        })
        .unwrap();
    }
    proposal
}

#[test]
fn owned_fence_status_stays_anchored_after_pruning_retires_the_fence() {
    let (root, dirs, owner) = active_fastpay_fixture();
    let transfer = active_fastpay_transfer(&dirs, &owner);
    let unwrap = active_fastpay_unwrap(&dirs, &owner, &transfer);
    let lock_id = unwrap.order.recovery.lock_id.clone();
    let json = serde_json::to_string(&unwrap).unwrap();
    for (index, dir) in dirs.iter().take(5).enumerate() {
        owned_unwrap_apply_v3(
            NodeOptions {
                data_dir: dir.clone(),
            },
            &json,
            &format!("validator-{index}"),
        )
        .unwrap();
    }
    let anchor = commit_transfer_block(&root, &dirs, "anchor");
    assert_eq!(anchor.fastpay_pre_state_effects.len(), 1);
    let anchored = fence_status_at(&dirs[0], 0, &lock_id);
    assert_eq!(anchored.anchored_at_or_before_height, Some(2));
    let committee = NodeStore::new(&dirs[0]).read_ledger().unwrap().fastpay_recovery_committees[0].clone();
    for (tip, name) in [(3, "after-anchor"), (4, "later")] {
        let block = commit_transfer_block(&root, &dirs, name);
        assert!(block.fastpay_pre_state_effects.is_empty());
        // Pruning retired the anchored fence from every ledger.
        for dir in &dirs {
            assert!(NodeStore::new(dir).read_ledger().unwrap().fastpay_fence(&lock_id).is_none());
        }
        clear_fastpay_fence_status_cache_for_data_dirs(&dirs);
        let statuses = dirs
            .iter()
            .take(5)
            .enumerate()
            .map(|(index, dir)| fence_status_at(dir, index, &lock_id))
            .collect::<Vec<_>>();
        for status in &statuses {
            assert_eq!(status.observed_height, tip);
            assert_eq!(status.terminal_answer(), anchored.terminal_answer());
            assert_eq!(status.anchored_at_or_before_height, Some(2));
        }
        let proved = postfiat_execution::verify_fastpay_fence_status_quorum_ml_dsa_v2(
            &statuses,
            &committee,
            &committee.registry_root,
            &lock_id,
        )
        .expect("a quorum still proves the anchored unwrap after pruning");
        assert_eq!((proved.anchored_at_or_before_height, proved.signers.len()), (Some(2), 5));
    }
    clear_fastpay_fence_status_cache_for_data_dirs(&dirs);
    std::fs::remove_dir_all(root).unwrap();
}

/// Certified tip of the legacy-storage node below; only its last block is
/// retained after the history prune.
const CHECKPOINTED_FENCE_TIP: u64 = 6;
/// Height of that node's history checkpoint.
const CHECKPOINTED_FENCE_CHECKPOINT_HEIGHT: u64 = 5;
/// Height the checkpointed fence was decided at: below the checkpoint, so an
/// answer that reused it instead of the checkpoint height shows.
const CHECKPOINTED_FENCE_DECIDED_AT_HEIGHT: u64 = 3;

/// A legacy-storage node whose history is pruned through the checkpoint
/// height, with a confirmed FastPay fence of `origin` for a transfer lock
/// only in the history checkpoint: the live ledger holds no fence and no
/// retained block names the lock. Returns the root, the data dir and the lock.
fn legacy_node_with_checkpointed_fence(
    origin: postfiat_types::FastPayFenceOriginV1,
) -> (PathBuf, PathBuf, String) {
    let root = unique_test_dir("postfiat-fence-status-legacy-checkpoint");
    let data_dir = root.join("validator-0");
    init_consensus_v2(InitConsensusV2Options {
        data_dir: data_dir.clone(),
        chain_id: "fence-status-legacy-checkpoint".into(),
        node_id: "validator-0".into(),
        validator_count: 6,
        activation_height: 1,
        storage_activation_height: None,
    })
    .unwrap();
    let dirs = std::slice::from_ref(&data_dir);
    for height in 1..=CHECKPOINTED_FENCE_TIP {
        commit_transfer_block(&root, dirs, &format!("legacy-{height}"));
    }
    let store = NodeStore::new(&data_dir);
    assert!(!store.transactional_storage_active().unwrap());
    let handoff = root.join("archive-handoff.json");
    create_history_archive_handoff(HistoryArchiveHandoffCreateOptions {
        data_dir: data_dir.clone(),
        from_height: 1,
        to_height: CHECKPOINTED_FENCE_CHECKPOINT_HEIGHT,
        archive_uri: Some("archive://fence-status/legacy-checkpoint".into()),
        output_file: handoff.clone(),
        overwrite: false,
    })
    .unwrap();
    let mut prune = HistoryOptions::with_defaults(data_dir.clone());
    prune.retain_recent_blocks = CHECKPOINTED_FENCE_TIP - CHECKPOINTED_FENCE_CHECKPOINT_HEIGHT;
    prune.minimum_replay_window_blocks = 0;
    prune.archive_handoff_file = Some(handoff);
    assert!(history_prune(prune).unwrap().pruned);

    // The committee joins the live ledger after the prune, so the replayed
    // blocks stay plain transfers.
    let genesis = store.read_genesis().unwrap();
    let keys = read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).unwrap();
    let committee = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
        genesis.chain_id.clone(),
        genesis_hash(&genesis),
        genesis.protocol_version,
        1,
        1,
        100,
        keys.validators
            .iter()
            .map(|v| (v.node_id.clone(), v.public_key_hex.clone()))
            .collect(),
    )
    .unwrap();
    let mut ledger = store.read_ledger().unwrap();
    ledger.fastpay_recovery_policy = Some(postfiat_types::FastPayRecoveryPolicyV1 {
        retired_schemes: Default::default(),
        schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
        activation_height: 1,
        max_validity_blocks: 20,
        max_recovery_blocks: 20,
    });
    ledger.fastpay_recovery_committees.push(committee.clone());
    store.write_ledger(&ledger).unwrap();

    let mut order = active_fastpay_order(dirs, ACTIVE_INPUT);
    order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
    let lock_id = order.recovery.lock_id.clone();
    let fence = postfiat_types::FastPayVersionFenceV1 {
        schema: postfiat_types::FASTPAY_VERSION_FENCE_SCHEMA_V1.to_string(),
        operation: postfiat_types::FastPayOperationKindV1::Transfer,
        origin,
        committee_epoch: committee.committee_epoch,
        registry_root: committee.registry_root.clone(),
        lock_id: lock_id.clone(),
        inputs: order.inputs.clone(),
        decision: postfiat_types::FastPayRecoveryDecisionV1::Confirmed {
            order_digest: "22".repeat(48),
            certificate_digest: "33".repeat(48),
        },
        certificate: Some(postfiat_types::FastPayCertificateV1::Transfer(
            postfiat_types::OwnedTransferCertificateV3 {
                order: order.clone(),
                owner_pubkey_hex: String::new(),
                owner_signature_hex: String::new(),
                votes: Vec::new(),
            },
        )),
        decided_at_height: CHECKPOINTED_FENCE_DECIDED_AT_HEIGHT,
        next_versions: order
            .inputs
            .iter()
            .map(|input| postfiat_types::OwnedObjectRef {
                id: input.id.clone(),
                version: input.version + 1,
            })
            .collect(),
    };
    fence.validate_shape().unwrap();

    let mut checkpoint = read_history_checkpoint_state_optional(&store)
        .unwrap()
        .expect("history checkpoint");
    assert_eq!(checkpoint.pruned_up_to_height, CHECKPOINTED_FENCE_CHECKPOINT_HEIGHT);
    checkpoint.ledger.fastpay_version_fences.push(fence);
    checkpoint.checkpoint_state_root = replicated_state_root(
        &genesis,
        &checkpoint.governance,
        &checkpoint.ledger,
        &checkpoint.ordered_batches,
        &checkpoint.shielded,
        &checkpoint.bridge,
    )
    .unwrap();
    let mut canonical = checkpoint.clone();
    canonical.checkpoint_hash.clear();
    checkpoint.checkpoint_hash = hash_hex(
        "postfiat.history_checkpoint.v2",
        &serde_json::to_vec(&canonical).unwrap(),
    );
    write_history_checkpoint_state_file(&data_dir.join(HISTORY_CHECKPOINT_FILE), &checkpoint)
        .unwrap();
    // The checkpoint still validates, and it is the only place the lock is.
    assert!(read_history_checkpoint_state_optional(&store).unwrap().is_some());
    assert!(store.read_ledger().unwrap().fastpay_fence(&lock_id).is_none());
    let retained = store.read_blocks().unwrap().blocks;
    assert_eq!(
        retained.iter().map(|block| block.header.height).collect::<Vec<_>>(),
        vec![CHECKPOINTED_FENCE_TIP]
    );
    assert!(retained
        .iter()
        .all(|block| block.fastpay_pre_state_effects.iter().all(|effect| effect.lock_id != lock_id)));
    (root, data_dir, lock_id)
}

#[test]
fn owned_fence_status_anchors_a_checkpoint_only_consensusless_effect_at_the_checkpoint_height() {
    let (root, dir, lock_id) =
        legacy_node_with_checkpointed_fence(postfiat_types::FastPayFenceOriginV1::Consensusless);
    let committee = NodeStore::new(&dir).read_ledger().unwrap().fastpay_recovery_committees[0].clone();
    // One data dir holds every validator key, so it signs as five members.
    let statuses = (0..5)
        .map(|index| fence_status_at(&dir, index, &lock_id))
        .collect::<Vec<_>>();
    for status in &statuses {
        assert_eq!(status.observed_height, CHECKPOINTED_FENCE_TIP);
        assert_eq!(
            status.anchored_at_or_before_height,
            Some(CHECKPOINTED_FENCE_CHECKPOINT_HEIGHT)
        );
        assert_eq!(status.operation, Some(postfiat_types::FastPayOperationKindV1::Transfer));
        assert!(matches!(
            status.decision,
            Some(postfiat_types::FastPayRecoveryDecisionV1::Confirmed { .. })
        ));
    }
    let proved = postfiat_execution::verify_fastpay_fence_status_quorum_ml_dsa_v2(
        &statuses,
        &committee,
        &committee.registry_root,
        &lock_id,
    )
    .expect("a quorum proves the checkpointed effect");
    assert_eq!(
        (proved.anchored_at_or_before_height, proved.signers.len()),
        (Some(CHECKPOINTED_FENCE_CHECKPOINT_HEIGHT), 5)
    );
    clear_fastpay_fence_status_cache_for_data_dirs([&dir]);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn owned_fence_status_never_anchors_a_checkpoint_only_ordered_recovery() {
    let (root, dir, lock_id) =
        legacy_node_with_checkpointed_fence(postfiat_types::FastPayFenceOriginV1::OrderedRecovery);
    assert_not_terminal(&dir, &fence_status_at(&dir, 0, &lock_id), CHECKPOINTED_FENCE_TIP);
    clear_fastpay_fence_status_cache_for_data_dirs([&dir]);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn clearing_fastpay_fence_status_cache_for_one_data_dir_preserves_other_dirs() {
    let (root, dirs, _owner) = active_fastpay_fixture();
    let lock_id = "ab".repeat(48);

    let dir_a_first = fence_status_at(&dirs[0], 0, &lock_id);
    let dir_b_first = fence_status_at(&dirs[1], 1, &lock_id);
    assert_not_terminal(&dirs[0], &dir_a_first, 1);
    assert_not_terminal(&dirs[1], &dir_b_first, 1);
    // Both entries are served from the process-global cache on repeat reads.
    assert_eq!(fence_status_at(&dirs[0], 0, &lock_id), dir_a_first);
    assert_eq!(fence_status_at(&dirs[1], 1, &lock_id), dir_b_first);

    // Clearing only dir_a (even via a non-canonical path) evicts dir_a
    // while leaving dir_b's cached signed status intact.
    clear_fastpay_fence_status_cache_for_data_dirs([dirs[0].join(".")]);

    let dir_b_after = fence_status_at(&dirs[1], 1, &lock_id);
    assert_eq!(dir_b_after, dir_b_first);

    let dir_a_after = fence_status_at(&dirs[0], 0, &lock_id);
    assert_not_terminal(&dirs[0], &dir_a_after, 1);
    assert_ne!(
        dir_a_after.signature_hex, dir_a_first.signature_hex,
        "evicted data_dir should produce a fresh signature instead of reusing the evicted cache entry"
    );
    assert_eq!(fence_status_at(&dirs[0], 0, &lock_id), dir_a_after);

    clear_fastpay_fence_status_cache_for_data_dirs(&dirs);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn fastpay_legacy_ledger_read_does_not_reconstruct_the_tip() {
    let (dir, _, _) = fastpay_committee_fixture(4);
    let store = NodeStore::new(&dir);
    assert!(!store.transactional_storage_active().unwrap());
    let expected = store.read_ledger().unwrap();
    std::fs::remove_file(dir.join(postfiat_storage::CHAIN_TIP_FILE)).unwrap();
    std::fs::write(dir.join(postfiat_storage::BLOCKS_FILE), b"unreadable log").unwrap();
    assert!(crate::fastpay_recovery_node::fastpay_height(&store).is_err());
    assert_eq!(read_fastpay_ledger(&store).unwrap(), expected);
    assert_eq!(read_fastpay_ledger_with_tip(&store).unwrap(), (expected, None));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn fastpay_rollback_rejects_an_unrestored_version_fence() {
    let (root, dirs, owner) = active_fastpay_fixture();
    let transfer = active_fastpay_transfer(&dirs, &owner);
    take_fastpay_step(&dirs[..1], &transfer);
    let store = NodeStore::new(&dirs[0]);
    let mut ledger = read_fastpay_ledger(&store).unwrap();
    let local = crate::fastpay_pre_state_effects_for_next_block(&store, &ledger).unwrap();
    // Leave a spurious spent-version guard below the otherwise valid suffix.
    let mut extra = local[0].clone();
    extra.lock_id = "aa".repeat(48);
    ledger.fastpay_version_fences = std::iter::once(extra)
        .chain(ledger.fastpay_version_fences.iter().cloned())
        .collect();
    let before = ledger.clone();
    let error = crate::rollback_unanchored_fastpay_effects_with_order_rule(
        &store, &mut ledger, &local, true,
    )
    .unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    assert!(error.to_string().contains("committed parent's FastPay state"), "{error}");
    assert_eq!(ledger, before);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn fastpay_parent_mismatch_retries_only_after_a_tip_advance() {
    let (root, dirs, owner) = active_fastpay_fixture_with_inputs(
        unique_test_dir("postfiat-fastpay-parent-mismatch-retry"),
        0,
        ACTIVE_INPUT,
        &[ACTIVE_INPUT_ID, SECOND_ACTIVE_INPUT_ID],
        true,
    );
    let transfer = active_fastpay_transfer(&dirs, &owner);
    take_fastpay_step(&dirs[..1], &transfer);
    let store = NodeStore::new(&dirs[0]);
    let (snapshot, snapshot_tip) = read_fastpay_ledger_with_tip(&store).unwrap();
    assert_eq!(snapshot_tip, Some(store.read_chain_tip().unwrap().height));
    let local = crate::fastpay_pre_state_effects_for_next_block(&store, &snapshot).unwrap();
    let rollback_error = |mut ledger: LedgerState, tip: Option<u64>| {
        let before = ledger.clone();
        let error = crate::rollback_unanchored_fastpay_effects_with_order_rule_at_tip(
            &store,
            &mut ledger,
            &local,
            true,
            tip,
        )
        .unwrap_err();
        assert_eq!(ledger, before);
        error
    };
    let mut corrupt = snapshot.clone();
    let mut extra = corrupt.owned_objects[0].clone();
    extra.id = "bb".repeat(32);
    corrupt.owned_objects = std::iter::once(extra)
        .chain(corrupt.owned_objects.iter().cloned())
        .collect();
    let error = rollback_error(corrupt.clone(), snapshot_tip);
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    assert!(
        error
            .to_string()
            .contains("committed parent's owned objects"),
        "{error}"
    );
    assert_eq!(
        rollback_error(corrupt, None).kind(),
        std::io::ErrorKind::InvalidData
    );

    // Advance the finalized tip with a separate FastPay spend while omitting
    // `transfer`, then reapply `transfer` at the newer tip so its journal
    // binding moves forward to the new height. A stale rollback must still
    // classify as WouldBlock when the original snapshot tip is preserved.
    let mut other_order = active_fastpay_order(&dirs, ACTIVE_INPUT);
    other_order.inputs[0].id = SECOND_ACTIVE_INPUT_ID.into();
    other_order.nonce = 43;
    let other_transfer = active_fastpay_transfer_of_order(&dirs, &owner, other_order);
    take_fastpay_step(&dirs[1..2], &other_transfer);
    NextBlock::certify(&root, &dirs, 1, "advance-unrelated").commit(&dirs);
    assert_eq!(
        rollback_error(snapshot.clone(), None).kind(),
        std::io::ErrorKind::WouldBlock
    );
    take_fastpay_step(&dirs[..1], &transfer);
    assert_eq!(
        rollback_error(snapshot.clone(), snapshot_tip).kind(),
        std::io::ErrorKind::WouldBlock
    );

    // A certified competing spend also advances the store and clears `transfer`.
    let unwrap = active_fastpay_unwrap(&dirs, &owner, &transfer);
    owned_unwrap_apply_v3(
        NodeOptions {
            data_dir: dirs[1].clone(),
        },
        &serde_json::to_string(&unwrap).unwrap(),
        "validator-1",
    )
    .unwrap();
    NextBlock::certify(&root, &dirs, 1, "competing").commit(&dirs);
    assert_eq!(
        rollback_error(snapshot.clone(), None).kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert_eq!(
        rollback_error(snapshot, snapshot_tip).kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert_eq!(
        read_fastpay_ledger(&store).unwrap(),
        store.read_ledger().unwrap()
    );
    std::fs::remove_dir_all(root).unwrap();
}
