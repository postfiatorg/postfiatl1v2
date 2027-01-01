use super::fastpay_payment_safety::{
    commit_fastlane_primary_for_test, copy_fastpay_node_dir, rewrite_fastpay_node_id,
};
use super::*;
use postfiat_crypto_provider::signature;
use postfiat_rpc_sdk::root_accounts::{
    sign_control, Domain, EverydayBackup, Operation, RootBackup,
};
use postfiat_types::{
    root_accounts::{everyday_lane_context, ChainHash, RootAddress, EVERYDAY},
    *,
};

pub(crate) mod registrations {
    include!("../../../types/test_support/validator_registrations.rs");
}

/// Register the engine profile before computing the genesis digest and retain
/// the matching vote keys so the test can certify blocks after initialization.
pub(crate) fn init_engine_profile(
    dir: &Path,
    genesis: &mut Genesis,
) -> io::Result<signature::SignatureKeyPair> {
    Ok(init_engine_profile_with_keys(dir, genesis)?.0)
}

pub(super) fn init_engine_profile_with_keys(
    dir: &Path,
    genesis: &mut Genesis,
) -> io::Result<(signature::SignatureKeyPair, Vec<registrations::ValidatorKeys>)> {
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    genesis.replicated_state_v2_activation_height = Some(0);
    genesis.ordered_history_v2_activation_height = Some(1);
    genesis.ledger_engine_activation_height = Some(1);
    genesis.ledger_engine_row_version = Some(1);
    let (council, members) = registrations::register(genesis).unwrap();
    init_with_genesis(dir.into(), "validator-0".into(), genesis.clone())?;
    let validators = genesis
        .validator_profile
        .as_ref()
        .unwrap()
        .validators
        .iter()
        .zip(&members)
        .map(|(member, (key, _, _))| ValidatorKeyRecord {
            node_id: member.binding.validator_id.clone(),
            algorithm_id: key.scheme.algorithm_id().into(),
            public_key_hex: bytes_to_hex(&key.public_key),
            private_key_hex: bytes_to_hex(&key.private_key),
        })
        .collect();
    write_validator_key_file(
        &dir.join(VALIDATOR_KEYS_FILE),
        &ValidatorKeyFile { validators },
    )?;
    Ok((council, members))
}

/// Register before hashing genesis and retain the matching vote key for test blocks.
pub(super) fn init_single_validator_profile(
    data_dir: &Path,
    genesis: &mut Genesis,
) -> signature::SignatureKeyPair {
    assert_eq!(genesis.validator_count, 1);
    let (council, members) = registrations::register(genesis).unwrap();
    let faucet = data_dir.with_extension("faucet");
    init_with_genesis_and_faucet(
        data_dir.to_owned(),
        "validator-0".into(),
        genesis.clone(),
        GenesisFaucetKeyTarget::WriteOutsideDataDir(faucet.clone()),
    )
    .unwrap();
    fs::remove_file(faucet).unwrap();
    let vote = &members[0].0;
    write_validator_key_file(
        &data_dir.join(VALIDATOR_KEYS_FILE),
        &ValidatorKeyFile {
            validators: vec![ValidatorKeyRecord {
                node_id: "validator-0".into(),
                algorithm_id: vote.scheme.algorithm_id().into(),
                public_key_hex: bytes_to_hex(&vote.public_key),
                private_key_hex: bytes_to_hex(&vote.private_key),
            }],
        },
    )
    .unwrap();
    council
}

pub(super) fn approve_profile_batch(
    genesis: &Genesis,
    council: &signature::SignatureKeyPair,
    batch: &mut GovernanceActionBatch,
    nonce: u64,
    inclusion_height: u64,
) {
    let mut approval = validator_profile::GovernanceBatchApproval {
        nonce,
        inclusion_height,
        signatures: vec![],
    };
    let message = approval
        .signing_message(genesis, &genesis_hash(genesis), batch, "council-0")
        .unwrap();
    let signed = signature::sign(
        council.scheme,
        &council.private_key,
        validator_profile::GOVERNANCE_CONTEXT,
        &message,
    )
    .unwrap();
    approval.signatures.push(validator_profile::Approval {
        position: 0,
        signature: bytes_to_hex(&signed),
    });
    batch.profile_approval = Some(approval);
}

pub(super) fn certify(dir: &Path, batch: &Path, kind: &str) -> PathBuf {
    super::genesis_external_lane_tests::release_path::signed_batch_certificate(
        dir, batch, "epoch", kind, &dir.join(VALIDATOR_KEYS_FILE),
    )
}

pub(super) fn commit_control(dir: &Path, signed: &str) {
    submit_signed_asset_transaction_json_to_mempool(SignedAssetTransactionJsonSubmitOptions {
        data_dir: dir.to_owned(),
        signed_asset_transaction_json: signed.to_string(),
    })
    .unwrap();
    let batch_file = dir.join("control.batch.json");
    create_mempool_batch(MempoolBatchOptions {
        data_dir: dir.to_owned(),
        batch_file: batch_file.clone(),
        max_transactions: 1,
    })
    .unwrap();
    let receipts = apply_batch(ApplyBatchOptions {
        data_dir: dir.to_owned(),
        certificate_file: Some(certify(dir, &batch_file, BATCH_KIND_TRANSPARENT)),
        batch_file,
    })
    .unwrap();
    let tx: SignedAssetTransaction = serde_json::from_str(signed).unwrap();
    assert!(receipts.iter().any(|r| r.tx_id == asset_transaction_tx_id(&tx)));
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
}

#[test]
fn six_member_fastpay_certificate_survives_root_key_replacement() {
    exercise_epoch(false, false);
}

#[test]
fn six_member_replay_and_restart_recovery() {
    exercise_epoch(true, false);
}

#[test]
fn owned_deposit_settlement_window_boundary() {
    exercise_epoch(false, true);
}

#[test]
#[ignore = "started by the six-member fixture"]
fn replay_and_restart_recovery() {
    let dir = PathBuf::from(std::env::var_os("POSTFIAT_TEST_RESTART_DIR").unwrap());
    let cert_json = fs::read_to_string(dir.join("retry-certificate.json")).unwrap();
    let cert: OwnedUnwrapCertificateV3 = serde_json::from_str(&cert_json).unwrap();
    let recovered = read_fastpay_ledger(&NodeStore::new(&dir)).unwrap();
    assert_eq!(recovered.account(&cert.order.to_address).unwrap().balance, 98);
    assert_eq!(recovered.fastpay_version_fences.iter().filter(|f| f.lock_id == cert.order.recovery.lock_id).count(), 1);
    let retry = owned_unwrap_apply_report(NodeOptions {data_dir: dir.clone()}, &cert_json).unwrap();
    assert_eq!((retry.quorum, retry.credited), (5, 0));
    fs::write(dir.join("restart-verified"), b"ok").unwrap();
}

/// One transparent block anchors one direct FastPay unwrap with fee 0, then
/// with fee 1, on a root-key chain whose commits run through the keyed ledger engine.
#[test]
fn keyed_commit_burns_a_direct_fastpay_fee_once() {
    for fee in [0, 1] {
        on_large_stack(move || exercise_epoch_mode(true, false, Some(fee), Anchor::Transparent));
    }
}

#[test]
fn fastpay_strict_votes_direct_apply_across_activation() {
    on_large_stack(|| exercise_epoch_mode(true, false, Some(1), Anchor::StrictVotes));
}

/// Several instances hold one committed state with the owned objects in two
/// equivalent orders. Three direct FastPay effects are pending, written to the
/// journal under one of the orders. Every instance undoes them to the same parent root, builds the same
/// block, accepts and applies the block the other order certified, and ends
/// with the same block hash and state root; then each builds the next block
/// by itself and they agree again.
#[test]
fn keyed_instances_with_different_object_orders_build_and_apply_the_same_blocks() {
    on_large_stack(|| exercise_epoch_mode(true, false, Some(1), Anchor::TwoOrders));
}

/// The same direct unwrap, anchored by a certified governance block with one
/// account-policy action, on the same root-key keyed chain, with fee 0 and fee 1.
#[test]
fn keyed_commit_accepts_a_governance_block_with_a_direct_effect() {
    for fee in [0, 1] {
        on_large_stack(move || exercise_epoch_mode(true, false, Some(fee), Anchor::Policy));
    }
}

/// The same chain anchors a two-action account policy that execution refuses
/// as a whole (its lane control names no current FastSwap committee), so the
/// block holds the direct receipt and one refused receipt.
#[test]
fn keyed_commit_accepts_a_refused_governance_batch_with_a_direct_effect() {
    for fee in [0, 1] {
        on_large_stack(move || exercise_epoch_mode(true, false, Some(fee), Anchor::RefusedPolicy));
    }
}

/// The refused two-action policy without a direct effect: one refused receipt.
#[test]
fn keyed_commit_accepts_a_refused_governance_batch_alone() {
    on_large_stack(|| exercise_epoch_mode(true, false, Some(1), Anchor::RefusedPolicyAlone));
}

/// On the root-key keyed chain, an issuer account, an asset, a trustline and an
/// issued payment are committed by transactions; ordered recovery then confirms
/// a certified issued-asset FastPay transfer (first output issued) paying fee
/// 1027 from a native input, through the keyed commit.
#[test]
fn keyed_commit_burns_a_recovery_confirmed_issued_transfer_fee() {
    on_large_stack(|| exercise_epoch_mode(true, false, Some(1027), Anchor::IssuedRecovery));
}

/// On the same root-key keyed chain: the receipts of a native transfer and of
/// an unwrap confirmed by ordered recovery, and of a direct transfer anchored
/// by a committed block, each fee 1, pinned byte for byte (id cleared).
#[test]
fn recovery_and_direct_fastpay_receipts_are_pinned() {
    on_large_stack(|| exercise_epoch_mode(true, false, Some(1), Anchor::ReceiptPins));
}

/// A council-approved storage cancellation whose target activation does not
/// exist: execution emits one rejected receipt for the record and its
/// authorization amendment, under the amendment id, beside the direct receipt.
#[test]
fn keyed_commit_accepts_a_storage_cancellation_with_a_direct_effect() {
    on_large_stack(|| exercise_epoch_mode(true, false, Some(1), Anchor::StorageCancellation));
}

/// Tampered governance receipt ids (one changed, or one dropped with the header
/// count adjusted) are refused before the keyed commit executes the block: a
/// certified tampered proposal by the re-proposal check, and the same edit to the
/// stored block by `verify_blocks`' receipt store lookup (changed id) or its
/// consensus v2 commit binding (dropped id). Neither reaches the keyed
/// execution comparison.
#[test]
fn tampered_governance_receipts_are_refused_before_the_keyed_commit() {
    for anchor in [Anchor::PolicyChangedReceipt, Anchor::PolicyDroppedReceipt] {
        on_large_stack(move || exercise_epoch_mode(true, false, Some(1), anchor));
    }
}

#[test]
fn switch_with_fastpay_anchor_replays_through_checkpoint() {
    for offset in 1..=3 {
        on_large_stack(move || exercise_epoch_mode(true, false, Some(1), Anchor::Switch(offset)));
    }
}

/// The block that anchors the keyed fixture's direct unwrap.
#[derive(Clone, Copy, PartialEq)]
enum Anchor {
    WaitsForRoom,
    RecoveryFit(bool),
    Switch(u64),
    /// A payment misses the last pre-activation block and is carried into activation.
    StrictVotes,
    /// An empty transparent batch.
    Transparent,
    /// A governance batch scheduling a future everyday-key retirement.
    Policy,
    /// A governance batch with two counted actions, refused at execution.
    RefusedPolicy,
    /// The refused batch without the direct unwrap.
    RefusedPolicyAlone,
    /// A storage commitment cancellation with its authorization amendment.
    StorageCancellation,
    /// `Policy`, first certified with its last receipt id changed.
    PolicyChangedReceipt,
    /// `Policy`, first certified with its last receipt id dropped.
    PolicyDroppedReceipt,
    /// No anchor block: an issued-asset transfer confirmed by ordered recovery,
    /// after its issuer, asset and trustline are committed.
    IssuedRecovery,
    /// No anchor block: recovery and direct FastPay receipts, pinned.
    ReceiptPins,
    /// Four instances of one state, two holding the owned objects in another
    /// order, propose, vote on and apply the same blocks.
    TwoOrders,
    MixedOrders,
    CarriedRetry,
    Voter,
}

impl Anchor {
    /// Whether the anchor is the accepted one-action retirement policy.
    fn retires(self) -> bool {
        matches!(
            self,
            Self::Policy | Self::PolicyChangedReceipt | Self::PolicyDroppedReceipt
        )
    }
}

/// Runs `body` on a thread with a 1 GiB stack: the keyed commit nests deeper
/// than the default test thread holds in a debug build.
fn on_large_stack(body: impl FnOnce() + Send + 'static) {
    let thread = std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(body)
        .unwrap();
    if let Err(panic) = thread.join() {
        std::panic::resume_unwind(panic);
    }
}

fn exercise_epoch(transactional: bool, deposit_only: bool) {
    on_large_stack(move || {
        exercise_epoch_mode(transactional, deposit_only, None, Anchor::Transparent)
    });
}

/// `keyed_fee` runs the keyed ledger engine from height 1 and stops after one
/// block, chosen by `anchor`, anchoring a direct FastPay unwrap with that fee.
fn exercise_epoch_mode(
    transactional: bool,
    deposit_only: bool,
    keyed_fee: Option<u64>,
    anchor: Anchor,
) {
    let root_dir = unique_test_dir("fastpay-account-epoch");
    fs::create_dir_all(&root_dir).unwrap();
    let first = root_dir.join("validator-0");
    let mut genesis = Genesis::new_with_validator_count("postfiat-epoch-test", 6);
    genesis.ordered_history_v2_activation_height = transactional.then_some(1);
    genesis.heartbeat_block_activation_height = (anchor == Anchor::StrictVotes).then_some(1);
    if anchor == Anchor::WaitsForRoom {
        genesis.heartbeat_block_activation_height = Some(1);
        let root = root_accounts::ROOT_VERIFY_FEE;
        genesis.account_verification_units =
            std::num::NonZeroU32::new((8 * root + 2 * (root + 1)) as u32);
    }
    if let Anchor::RecoveryFit(fits) = anchor {
        let root = root_accounts::ROOT_VERIFY_FEE;
        let work = 2 * (1 + 2 * root + MAX_FASTPAY_RECOVERY_VALIDATORS as u64);
        let limit = 8 * root + work - 1 + 2 * u64::from(fits);
        genesis.account_verification_units = std::num::NonZeroU32::new(limit as u32);
    }
    genesis.governance_bft_quorum_v1_activation_height = deposit_only.then_some(3);
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    if keyed_fee.is_some() {
        genesis.ledger_engine_activation_height = Some(1);
        genesis.ledger_engine_row_version = Some(1);
        genesis.replicated_state_v2_activation_height = Some(0);
    }
    let governor = postfiat_rpc_sdk::root_accounts::GovernanceBackup::generate().unwrap();
    genesis.account_governance = Some(postfiat_types::root_accounts::GovernanceRoster {
        threshold: 1,
        members: vec![governor.member("account-governor".into())],
    });
    let (council, members) = registrations::register(&mut genesis).unwrap();
    let domain = Domain {
        chain_hash: ChainHash::Sha3_384,
        chain_id: genesis.chain_id.clone(),
        genesis: hex_to_bytes(&genesis_hash(&genesis))
            .unwrap()
            .try_into()
            .unwrap(),
        protocol_version: genesis.protocol_version,
    };
    let root = RootBackup::generate(&domain).unwrap();
    let public_file = root_dir.join("faucet-public.json");
    atomic_write(
        &public_file,
        serde_json::to_vec(&serde_json::json!({"address":root.address.to_string(),
        "public_key_hex":bytes_to_hex(&root.public_key(&domain).unwrap())}))
        .unwrap(),
    )
    .unwrap();
    init_with_genesis_and_faucet(
        first.clone(),
        "validator-0".into(),
        genesis.clone(),
        GenesisFaucetKeyTarget::PublicAccountFile(public_file),
    )
    .unwrap();
    let validators = local_validator_ids(6).unwrap();
    let keys = ValidatorKeyFile { validators: validators.iter().zip(members).map(|(id,(key,_,_))| ValidatorKeyRecord {
        node_id:id.clone(), algorithm_id:key.scheme.algorithm_id().into(), public_key_hex:bytes_to_hex(&key.public_key),
        private_key_hex:bytes_to_hex(&key.private_key),
    }).collect() };
    write_validator_key_file(&first.join(VALIDATOR_KEYS_FILE), &keys).unwrap();
    let committee = FastPayRecoveryCommitteeV1::from_public_keys_for_scheme(
        genesis.chain_id.clone(),
        genesis_hash(&genesis),
        genesis.protocol_version,
        1,
        2,
        100,
        keys.validators
            .iter()
            .map(|v| (v.node_id.clone(), v.public_key_hex.clone()))
            .collect(),
        validator_profile::ACTIVE,
    )
    .unwrap();
    let payload = FastPayRecoveryGovernancePayloadV1 {
        policy: FastPayRecoveryPolicyV1 {
            retired_schemes: Default::default(),
            schema: FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
            activation_height: 2,
            max_validity_blocks: 5,
            max_recovery_blocks: 5,
        },
        committee: committee.clone(),
    };
    let batch_file = root_dir.join("bootstrap.json");
    let mut batch = unsigned_fastpay_recovery_governance_batch(&genesis, payload.clone(), validators.clone(), validators.clone(), 0).unwrap();
    let mut approval = validator_profile::GovernanceBatchApproval {nonce:1,inclusion_height:1,signatures:vec![]};
    let message=approval.signing_message(&genesis,&genesis_hash(&genesis),&batch,"council-0").unwrap();
    approval.signatures.push(validator_profile::Approval {position:0, signature:bytes_to_hex(&signature::sign(council.scheme,&council.private_key,validator_profile::GOVERNANCE_CONTEXT,&message).unwrap())});
    batch.profile_approval=Some(approval);
    atomic_write(&batch_file,serde_json::to_vec(&batch).unwrap()).unwrap();
    let cert = certify(&first, &batch_file, BATCH_KIND_GOVERNANCE);
    assert!(apply_governance_batch(ApplyBatchOptions { data_dir:first.clone(),batch_file,certificate_file:Some(cert) }).unwrap()[0].accepted);
    let old = EverydayBackup::generate().unwrap();
    let replacement = EverydayBackup::generate().unwrap();
    let appoint = sign_control(
        &root,
        &domain,
        Operation::Appoint(old.consent(&domain, root.address, 0).unwrap()),
        1,
        0,
        1500,
    )
    .unwrap();
    commit_control(&first, std::str::from_utf8(&appoint).unwrap());
    let key = old.restore().unwrap();
    let deposit = OwnedDepositV1 {
        everyday_intent: None,
        domain: FastSwapChainDomainV1 {
            chain_id: genesis.chain_id.clone(),
            genesis_hash: FastSwapOpaqueHashV1(domain.genesis),
            protocol_version: domain.protocol_version,
        },
        source_address: root.address.to_string(),
        source_pubkey: key.public_key.clone(),
        sequence: 1,
        fee_pft: 1,
        destination_owner_pubkey: key.public_key.clone(),
        asset: "PFT".into(),
        amount_atoms: 100,
        valid_through_height: 12,
        nonce: [42; 32],
    };
    let signature = signature::sign(
        EVERYDAY,
        &key.private_key,
        &everyday_lane_context(OWNED_DEPOSIT_CONTEXT_V1, 1),
        &deposit.signing_bytes().unwrap(),
    )
    .unwrap();
    let deposit_tx = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::OwnedDeposit {
            signed: SignedOwnedDepositV1 { deposit, signature, algorithm_id: EVERYDAY.algorithm_id().into() },
        },
    };
    if deposit_only {
        let store = NodeStore::new(&first);
        let base = store.read_ledger().unwrap();
        let height = store.read_chain_tip().unwrap().height + 1;
        for (stop, accepted) in [(height + 2, true), (height + 1, false), (height, false)] {
            let mut ledger = base.clone();
            ledger.fastpay_recovery_policy.as_mut().unwrap().retired_schemes.insert(
                EVERYDAY.algorithm_id().into(), stop,
            );
            let before = ledger.clone();
            let result = crate::execution_actions::execute_fastlane_primary_for_chain(&genesis, &mut ledger, &deposit_tx, height);
            assert_eq!(result.accepted, accepted, "{result:?}");
            if !accepted { assert_eq!(ledger, before); }
        }
        exercise_issued_owned_custody(&genesis, &domain, &root, &old, &base, &deposit_tx, &committee, height);
        exercise_independent_object(&genesis, &domain, &root, &old, &base, &deposit_tx, &committee, height);
        // Replay the second governance nonce after the first batch installed a
        // FastPay committee in the ledger. The certificate pass needs that accepted parent.
        let approval: postfiat_types::root_accounts::GovernanceApproval = serde_json::from_value(
            serde_json::json!({"nonce":1, "inclusion_height":height, "retire_everyday_at":height+10})
        ).unwrap();
        let id = postfiat_types::root_accounts::account_policy_batch_id(domain.chain_hash, &domain.genesis, &approval).unwrap();
        let mut policy = GovernanceActionBatch::new(id, Vec::new());
        policy.root_approval = Some(approval);
        governor.approve(&domain, &mut policy, "account-governor", 0).unwrap();
        let batch_file = root_dir.join("governed-retirement.batch");
        atomic_write(&batch_file,serde_json::to_vec(&policy).unwrap()).unwrap();
        let cert = certify(&first, &batch_file, BATCH_KIND_GOVERNANCE);
        assert!(apply_governance_batch(ApplyBatchOptions { data_dir:first.clone(), batch_file, certificate_file:Some(cert) }).unwrap()[0].accepted);
        let verified = verify_blocks(NodeOptions { data_dir: first.clone() }).unwrap();
        assert_eq!(verified.block_count, usize::try_from(height).unwrap());
        fs::remove_dir_all(root_dir).unwrap();
        return;
    }
    let receipt = commit_fastlane_primary_for_test(&first, "deposit", deposit_tx.clone());
    assert!(receipt.accepted, "{receipt:?}");
    if let Anchor::RecoveryFit(fits) = anchor {
        let store = NodeStore::new(&first);
        let tip = store.read_chain_tip().unwrap().height;
        let ledger = store.read_ledger().unwrap();
        let input = &ledger.owned_objects[0];
        let (order, cert) = certified_transfer(
            &committee,
            &keys,
            &key,
            vec![OwnedObjectRef {
                id: input.id.clone(),
                version: input.version,
            }],
            vec![OwnedOutputSpec {
                owner_pubkey_hex: bytes_to_hex(&key.public_key),
                asset: "PFT".into(),
                value: 99,
            }],
            1,
            60,
            (tip, tip, tip + 2),
        );
        assert!(commit_fastlane_primary_for_test(&first, "reveal", recovery_reveal(cert)).accepted);
        let decision = recovery_decision(FastPaySignedOrderV1::Transfer(order), tip + 2);
        if fits {
            assert!(commit_fastlane_primary_for_test(&first, "decision", decision).accepted);
        } else {
            let error = admit_fastlane_primary_to_mempool(&first, decision.clone()).unwrap_err();
            assert_eq!(error.to_string(), "exceeds_block_limits");
            let mut next = deposit_tx;
            let FastLanePrimaryOperationV1::OwnedDeposit { signed } = &mut next.operation else {
                unreachable!()
            };
            signed.deposit.sequence += 1;
            signed.deposit.nonce = [43; 32];
            signed.signature = signature::sign(
                EVERYDAY,
                &key.private_key,
                &everyday_lane_context(OWNED_DEPOSIT_CONTEXT_V1, 1),
                &signed.deposit.signing_bytes().unwrap(),
            )
            .unwrap();
            let id = bytes_to_hex(&decision.tx_id().unwrap().0);
            eprintln!("recovery expected {id}");
            let mut pool = MempoolState::empty();
            pool.pending_fastlane_primary
                .push(MempoolFastLanePrimaryEntry::new(id, decision));
            pool.pending_fastlane_primary
                .push(MempoolFastLanePrimaryEntry::new(
                    bytes_to_hex(&next.tx_id().unwrap().0),
                    next.clone(),
                ));
            store.write_mempool(&pool).unwrap();
            let file = first.join("selected.json");
            let batch = create_mempool_batch_with_max_bytes_retaining_pending(
                MempoolBatchOptions {
                    data_dir: first.clone(),
                    batch_file: file.clone(),
                    max_transactions: 2,
                },
                None,
            )
            .unwrap();
            assert_eq!(batch.fastlane_primary_transactions, [next]);
            assert_eq!(store.read_mempool().unwrap().len(), 1);
            let cert = certify(&first, &file, BATCH_KIND_TRANSPARENT);
            let receipts = apply_batch(ApplyBatchOptions {
                data_dir: first.clone(),
                batch_file: file,
                certificate_file: Some(cert),
            })
            .unwrap();
            assert!(receipts[0].accepted);
        }
        fs::remove_dir_all(root_dir).unwrap();
        return;
    }
    if anchor == Anchor::ReceiptPins {
        exercise_receipt_pins(&genesis, &first, &old, &committee, &keys);
        fs::remove_dir_all(root_dir).unwrap();
        return;
    }
    if anchor == Anchor::TwoOrders {
        exercise_two_object_orders(&genesis, &root_dir, &old, &deposit_tx, &committee, &validators);
        fs::remove_dir_all(root_dir).unwrap();
        return;
    }
    if anchor == Anchor::MixedOrders {
        let asset = prepare_issued_objects(&genesis, &domain, &first, &root, &old, &deposit_tx, 1, true);
        exercise_mixed_orders(
            &root_dir,
            &genesis,
            &old,
            &deposit_tx,
            &committee,
            &keys,
            &asset,
            &root.address.to_string(),
        );
        fs::remove_dir_all(root_dir).unwrap();
        return;
    }
    if anchor == Anchor::CarriedRetry {
        exercise_carried_retry(
            &root_dir,
            &genesis,
            &old,
            &deposit_tx,
            &committee,
            &keys,
            &root.address.to_string(),
        );
        fs::remove_dir_all(root_dir).unwrap();
        return;
    }
    if anchor == Anchor::IssuedRecovery {
        exercise_issued_recovery_commit(
            &genesis,
            &domain,
            &first,
            &root,
            &old,
            &deposit_tx,
            &committee,
            &keys,
            keyed_fee.unwrap(),
        );
        fs::remove_dir_all(root_dir).unwrap();
        return;
    }
    if keyed_fee.is_none() || anchor == Anchor::StrictVotes {
        let mut second_deposit = deposit_tx;
        let FastLanePrimaryOperationV1::OwnedDeposit { signed: extra } = &mut second_deposit.operation else { unreachable!() };
        extra.deposit.sequence += 1;
        extra.deposit.nonce = [43; 32];
        extra.signature = signature::sign(EVERYDAY, &key.private_key,
            &everyday_lane_context(OWNED_DEPOSIT_CONTEXT_V1, 1), &extra.deposit.signing_bytes().unwrap()).unwrap();
        let receipt = commit_fastlane_primary_for_test(&first, "second-deposit", second_deposit);
        assert!(receipt.accepted, "{receipt:?}");
    }
    if anchor == Anchor::StrictVotes {
        exercise_strict_votes(&first, &genesis, &council, &committee, &keys, &key);
        fs::remove_dir_all(root_dir).unwrap();
        return;
    }
    if let Anchor::Switch(file_at) = anchor {
        let store = NodeStore::new(&first);
        let base = store.read_chain_tip().unwrap().height;
        crate::cobalt_authority::TEST_RELEASE.set(Some(base+4));
        for offset in 1..=3 {
            let h = base + offset;
            let batch = if offset == file_at {
                let action = serde_json::from_value(serde_json::json!({
                    "nonce":1, "inclusion_height":h, "retire_everyday_at":h+10
                })).unwrap();
                let id = root_accounts::account_policy_batch_id(domain.chain_hash, &domain.genesis, &action).unwrap();
                let mut batch = GovernanceActionBatch::new(id, vec![]);
                batch.root_approval = Some(action);
                governor.approve(&domain, &mut batch, "account-governor", 0).unwrap();
                batch
            } else {
                let gate = |kind:&str, value| postfiat_consensus_cobalt::ratify_governance_amendment(
                    &cobalt_domain(&genesis), &EssentialSubsetConfig::all_of(validators.clone()), kind, value, validators.clone()
                ).unwrap();
                let value = if offset==2 && file_at==3 {h+1} else {h+10};
                let actions = vec![
                    gate(GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT, value as u32),
                    gate(&format!("dex_tick_lot_v1:PFT:{}:10:2", "a".repeat(96)), (h+6) as u32),
                    gate(&format!("asset_orchard_egress_policy_v1:{}:{}:local", "a".repeat(96),"b".repeat(96)),(h+7) as u32)
                ];
                let mut batch = build_governance_action_batch(&genesis,actions,vec![]).unwrap();
                let nonce = store.read_governance().unwrap().profile_governance_nonce+1;
                let mut vote = validator_profile::GovernanceBatchApproval {nonce, inclusion_height:h, signatures:vec![]};
                let bytes = vote.signing_message(&genesis,&genesis_hash(&genesis),&batch,"council-0").unwrap();
                vote.signatures.push(validator_profile::Approval{position:0,signature:bytes_to_hex(
                    &signature::sign(council.scheme,&council.private_key,validator_profile::GOVERNANCE_CONTEXT,&bytes).unwrap()
                )});
                batch.profile_approval=Some(vote);
                batch
            };
            let batch_file = root_dir.join(format!("filing-{h}"));
            atomic_write(&batch_file,serde_json::to_vec(&batch).unwrap()).unwrap();
            let certificate_file = Some(certify(&first,&batch_file,BATCH_KIND_GOVERNANCE));
            let rows = apply_governance_batch(ApplyBatchOptions{data_dir:first.clone(),batch_file,certificate_file}).unwrap();
            assert!(rows.iter().all(|r|r.accepted),"{rows:?}");
        }
        crate::policy_cutover::fixture::FILED.set(Some(base+file_at));
        let mut parent = store.read_governance().unwrap();
        let mut ledger = store.read_ledger().unwrap();
        let tip = store.read_chain_tip().unwrap();
        assert!(crate::policy_cutover::project(&genesis,&mut parent,&mut ledger,tip.height+1,&tip.block_hash));
        assert!(parent.everyday_retirement_height.is_none() && ledger.everyday_retirement_height.is_none());
        let marker=parent.policy_cutover.unwrap();
        for kind in ["amendments","everyday_retirement_height","validator_changes","scheduled_account_roster",
            "account_parameters","scheduled_lane_control","validator_registry_updates","cobalt_authority_transitions",
            "vault_bridge_route_profiles","solana_route","additional_solana_routes","storage_commitment_activations",
            "fastswap_bootstrap","fast_lane_asset_rules","fast_lane_holder_permits","revoked_fast_lane_holder_permits",
            "fastswap_policy_snapshots","fastpay_retirement","fastpay_recovery_committees"] {
            assert!(marker.pending.values().any(|v|v==kind), "pending inventory must match {kind}");
        }
    }
    let store = NodeStore::new(&first);
    let tip = store.read_chain_tip().unwrap().height;
    let input = store.read_ledger().unwrap().owned_objects[0].clone();
    let recipient = RootAddress([37; 32]).to_string();
    let mut order = OwnedUnwrapOrderV3 {
        domain: committee.certificate_domain(),
        recovery: FastPayOrderRecoveryV1 {
            owner_key_epoch: Some(1),
            schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
            committee_epoch: 1,
            lock_id: String::new(),
            valid_from_height: tip,
            expires_at_height: tip + 1,
            recovery_closes_at_height: tip + 3,
        },
        inputs: vec![OwnedObjectRef {
            id: input.id,
            version: input.version,
        }],
        to_address: recipient.clone(),
        asset: "PFT".into(),
        amount: 98,
        fee: keyed_fee.unwrap_or(1),
        nonce: 1,
        memos: vec![],
    };
    order.recovery.lock_id = fastpay_unwrap_lock_id_v1(&order);
    let owner_signature_hex = bytes_to_hex(
        &signature::sign(
            EVERYDAY,
            &key.private_key,
            &everyday_lane_context(postfiat_execution::OWNED_UNWRAP_CONTEXT_V3, 1),
            &postfiat_execution::owned_unwrap_v3_signing_bytes(&order),
        )
        .unwrap(),
    );
    let signed = SignedOwnedUnwrapOrderV3 {
        owner_pubkey_hex: bytes_to_hex(&key.public_key),
        owner_signature_hex,
        order,
    };
    let change_id = |order: &OwnedUnwrapOrderV3| {
        let mut scratch = (*NodeStore::new(&first).read_block_ledger().unwrap()).clone();
        postfiat_execution::apply_fastpay_unwrap_v3_outputs(
            &mut scratch, order, &signed.owner_pubkey_hex, false, true, Some(tip + 1),
            postfiat_types::FastPayProfileRules::LEGACY,
        ).unwrap().change_object.unwrap().id
    };
    let canonical = change_id(&signed.order);
    let mut later = signed.order.clone();
    later.recovery.recovery_closes_at_height += 1;
    later.recovery.lock_id = fastpay_unwrap_lock_id_v1(&later);
    assert_ne!(canonical, change_id(&later));
    let mut another_recipient = signed.order.clone();
    another_recipient.to_address = root.address.to_string();
    another_recipient.recovery.lock_id = fastpay_unwrap_lock_id_v1(&another_recipient);
    assert_ne!(canonical, change_id(&another_recipient));
    assert_eq!(canonical, change_id(&signed.order));
    let signed_json = serde_json::to_string(&signed).unwrap();
    let options = |i: usize| NodeOptions {
        data_dir: root_dir.join(&validators[i]),
    };
    let mut votes = Vec::new();
    for (i, id) in validators.iter().enumerate() {
        let opts = options(i);
        if i > 0 {
            copy_fastpay_node_dir(&first, &opts.data_dir);
            rewrite_fastpay_node_id(&opts.data_dir, id);
        }
    }
    for (i, id) in validators.iter().take(committee.quorum).enumerate() {
        votes.push(
            serde_json::from_str(&owned_unwrap_sign_v3(options(i), &signed_json, id).unwrap())
                .unwrap(),
        );
    }
    assert_eq!(votes.len(), 5);
    let cert = OwnedUnwrapCertificateV3 {
        order: signed.order.clone(),
        owner_pubkey_hex: signed.owner_pubkey_hex.clone(),
        owner_signature_hex: signed.owner_signature_hex.clone(),
        votes,
    };
    let cert_json = serde_json::to_string(&cert).unwrap();
    if anchor == Anchor::WaitsForRoom {
        use postfiat_rpc_sdk::root_accounts::{approve_payment, sign_root_payment};
        let store = NodeStore::new(&first);
        let mut payment = RootPayment {
            account: root.address.to_string(),
            epoch: 1,
            recipient: recipient.clone(),
            amount: 100,
            memos: vec![],
            everyday_approval: None,
        };
        approve_payment(&old, &domain, &mut payment, 2, 5000).unwrap();
        let wire = sign_root_payment(&root, &domain, payment, 2, 5000).unwrap();
        let pending = submit_signed_asset_transaction_json_to_mempool(
            SignedAssetTransactionJsonSubmitOptions {
                data_dir: first.clone(),
                signed_asset_transaction_json: String::from_utf8(wire).unwrap(),
            },
        )
        .unwrap();
        owned_unwrap_apply_v3(options(0), &cert_json, &validators[0]).unwrap();
        let batch_file = first.join("room.json");
        let select = || {
            create_mempool_batch_with_max_bytes_retaining_pending(
                MempoolBatchOptions {
                    data_dir: first.clone(),
                    batch_file: batch_file.clone(),
                    max_transactions: 1,
                },
                None,
            )
        };
        let error = select().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound, "{error}");
        assert_eq!(
            store.read_mempool().unwrap().pending_asset_transactions,
            std::slice::from_ref(&pending)
        );
        let commit = || {
            let certificate = certify(&first, &batch_file, BATCH_KIND_TRANSPARENT);
            apply_batch(ApplyBatchOptions {
                data_dir: first.clone(),
                batch_file: batch_file.clone(),
                certificate_file: Some(certificate),
            })
            .unwrap()
        };
        let heartbeat =
            postfiat_mempool_dag::build_heartbeat_batch(&mempool_batch_domain(&genesis), tip + 1)
                .unwrap()
                .batch;
        write_batch_file(&batch_file, &heartbeat).unwrap();
        commit();
        assert!(fastpay_pre_state_effects_for_next_block(
            &store,
            &read_fastpay_ledger(&store).unwrap()
        )
        .unwrap()
        .is_empty());
        assert_eq!(select().unwrap().asset_transactions, [pending.transaction]);
        assert!(commit()
            .iter()
            .any(|r| r.accepted && r.tx_id == pending.tx_id));
        assert_eq!(store.read_chain_tip().unwrap().height, tip + 2);
        fs::remove_dir_all(root_dir).unwrap();
        return;
    }
    if let Some(fee) = keyed_fee {
        let fresh = root_dir.join("keyed-fresh");
        copy_fastpay_node_dir(&first, &fresh);
        let parent = NodeStore::new(&fresh);
        let before = native_pft_live_total(
            &parent.read_ledger().unwrap(),
            &parent.read_shielded().unwrap(),
        )
        .unwrap();
        let direct = anchor != Anchor::RefusedPolicyAlone;
        if direct {
            owned_unwrap_apply_v3(options(0), &cert_json, &validators[0]).unwrap();
        }
        let batch_file = first.join("keyed-fee.batch.json");
        // The governance receipt: its id, whether it is accepted, and its code if not.
        let governance = if matches!(anchor, Anchor::Transparent | Anchor::Switch(_) | Anchor::Voter) {
            let batch = postfiat_mempool_dag::build_transaction_batch(
                &mempool_batch_domain(&genesis),
                vec![],
            )
            .unwrap()
            .batch;
            atomic_write(&batch_file, serde_json::to_vec(&batch).unwrap()).unwrap();
            None
        } else if anchor == Anchor::StorageCancellation {
            let height = tip + 1;
            let mut record = StorageCommitmentCancellationRecordV1 {
                schema: STORAGE_COMMITMENT_CANCELLATION_SCHEMA_V1.to_owned(),
                cancellation_id: String::new(),
                activation_id: "ab".repeat(48),
                authorization_amendment_id: "0".repeat(96),
                chain_id: genesis.chain_id.clone(),
                genesis_hash: genesis_hash(&genesis),
                protocol_version: genesis.protocol_version,
                cancellation_height: height,
                reason: "no such activation".into(),
            };
            record.cancellation_id = record.expected_cancellation_id().unwrap();
            let amendment = ratify_governance(RatifyGovernanceOptions {
                data_dir: first.clone(),
                validators: validators.clone(),
                support: validators.clone(),
                kind: record.authorization_kind(),
                value: u32::try_from(height).unwrap(),
                activation_height: 0,
                veto_until_height: 0,
                paused: false,
                amendment_file: first.join("storage-cancellation.amendment.json"),
            })
            .unwrap();
            record.authorization_amendment_id = amendment.amendment_id.clone();
            let id = amendment.amendment_id.clone();
            let mut batch =
                build_storage_commitment_cancellation_batch(&genesis, amendment, record).unwrap();
            let nonce = parent.read_governance().unwrap().profile_governance_nonce + 1;
            approve_profile_batch(&genesis, &council, &mut batch, nonce, height);
            atomic_write(&batch_file, serde_json::to_vec(&batch).unwrap()).unwrap();
            Some((id, false, "storage_commitment_cancellation_rejected"))
        } else {
            let actions = if anchor.retires() {
                serde_json::json!({"retire_everyday_at": tip + 11})
            } else {
                // No FastSwap committee is current on this chain, so the lane
                // control, and with it the roster change, is refused at execution.
                let committee = FastSwapCommitteeDomainV1 {
                    chain: FastSwapChainDomainV1 {
                        chain_id: genesis.chain_id.clone(),
                        genesis_hash: FastSwapOpaqueHashV1(domain.genesis),
                        protocol_version: domain.protocol_version,
                    },
                    fastswap_schema_version: FASTSWAP_SCHEMA_VERSION_ML_DSA_87,
                    committee_epoch: 1,
                    committee_root: FastSwapCommitteeRootV1::ZERO,
                    validator_count: 6,
                    quorum: 5,
                };
                serde_json::json!({
                    "lane_control": postfiat_types::root_accounts::LaneControlChange::Schedule {
                        committee,
                        action_digest: FastSwapOpaqueHashV1(domain.genesis),
                        effective_height: tip + 5,
                    },
                    "next_roster": {
                        "threshold": 1,
                        "members": [governor.member("account-governor".into())],
                    },
                    "roster_effective_height": tip + 20,
                })
            };
            let mut approval = serde_json::json!({"nonce": 1, "inclusion_height": tip + 1});
            approval
                .as_object_mut()
                .unwrap()
                .extend(actions.as_object().unwrap().clone());
            let approval: postfiat_types::root_accounts::GovernanceApproval =
                serde_json::from_value(approval).unwrap();
            let id = postfiat_types::root_accounts::account_policy_batch_id(
                domain.chain_hash,
                &domain.genesis,
                &approval,
            )
            .unwrap();
            let mut policy = GovernanceActionBatch::new(id.clone(), Vec::new());
            policy.root_approval = Some(approval);
            let expected_actions = if anchor.retires() { 1 } else { 2 };
            assert_eq!(policy.account_policy_action_count(), expected_actions);
            governor
                .approve(&domain, &mut policy, "account-governor", 0)
                .unwrap();
            atomic_write(&batch_file, serde_json::to_vec(&policy).unwrap()).unwrap();
            Some((id, anchor.retires(), "account_governance_refused"))
        };
        let kind = match governance {
            Some(_) => BATCH_KIND_GOVERNANCE,
            None => BATCH_KIND_TRANSPARENT,
        };
        if matches!(
            anchor,
            Anchor::PolicyChangedReceipt | Anchor::PolicyDroppedReceipt
        ) {
            // Certify the tampered block on a copy, so `first` signs only once.
            let tampered = root_dir.join("keyed-tampered");
            copy_fastpay_node_dir(&first, &tampered);
            use super::genesis_external_lane_tests::release_path::signed_batch_certificate_with;
            let keys = tampered.join(VALIDATOR_KEYS_FILE);
            let bad_cert =
                signed_batch_certificate_with(&tampered, &batch_file, "bad", kind, &keys, |p| {
                    if anchor == Anchor::PolicyChangedReceipt {
                        *p.receipt_ids.last_mut().unwrap() = "cd".repeat(48);
                    } else {
                        p.receipt_ids.pop();
                        p.receipt_count -= 1;
                    }
                });
            for dir in [&tampered, &fresh] {
                let tip_before = NodeStore::new(dir).read_chain_tip().unwrap().block_hash;
                let error = apply_governance_batch(ApplyBatchOptions {
                    data_dir: dir.clone(),
                    batch_file: batch_file.clone(),
                    certificate_file: Some(bad_cert.clone()),
                })
                .unwrap_err()
                .to_string();
                assert!(
                    error.contains("consensus v2 proposal does not match ordered block proposal"),
                    "{}: {error}",
                    dir.display()
                );
                let tip_after = NodeStore::new(dir).read_chain_tip().unwrap().block_hash;
                assert_eq!(tip_after, tip_before);
                crate::keyed_ledger::forget_test_parent(dir).unwrap();
            }
        }
        if anchor == Anchor::Policy {
            rebuild_account_tx_index(AccountTxIndexOptions { data_dir: first.clone() }).unwrap();
        }
        if anchor == Anchor::Voter {
            // An unsigned, empty payload isolates the certificate in the same
            // proposal reconstruction used by a remote profile voter.
            let proposal_file = first.join("voter.proposal.json");
            let proposal = propose_batch(BatchProposalOptions {
                data_dir: first.clone(),
                verify_block_log: false,
                batch_kind: Some(kind.into()),
                batch_file: batch_file.clone(),
                proposal_file: proposal_file.clone(),
                view: None,
                timeout_certificate_file: None,
                key_file: None,
                validator_id: None,
            })
            .unwrap();
            assert_eq!(proposal.fastpay_pre_state_effects.len(), 1);
            assert_eq!(proposal.fastpay_pre_state_effects[0].lock_id, cert.order.recovery.lock_id);
            rewrite_fastpay_node_id(&fresh, &validators[1]);
            postfiat_crypto_provider::take_signature_verifications();
            validate_profile_vote_target(
                &fresh, &validators[1], &batch_file, &proposal_file, None, proposal.block_height,
            )
            .unwrap();
            // Main settles once during execution: one owner and each vote.
            assert_eq!(
                postfiat_crypto_provider::take_signature_verifications(),
                1 + cert.votes.len() as u64,
            );
            for dir in [&first, &fresh] {
                crate::keyed_ledger::forget_test_parent(dir).unwrap();
            }
            fs::remove_dir_all(root_dir).unwrap();
            return;
        }
        let block_cert = certify(&first, &batch_file, kind);
        let burned = if direct { fee } else { 0 };
        let mut results = Vec::new();
        for dir in [&first, &fresh] {
            let options = ApplyBatchOptions {
                data_dir: dir.clone(),
                batch_file: batch_file.clone(),
                certificate_file: Some(block_cert.clone()),
            };
            let receipts = match governance {
                Some(_) => apply_governance_batch(options),
                None => apply_batch(options),
            }
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
            let expected = usize::from(direct) + usize::from(governance.is_some());
            assert_eq!(receipts.len(), expected, "{receipts:?}");
            if direct {
                let order_digest = postfiat_execution::fastpay_unwrap_order_digest_v3(&cert.order);
                assert!(receipts[0].accepted, "{receipts:?}");
                assert_eq!(receipts[0].tx_id, order_digest);
                assert_eq!(receipts[0].fee_burned, fee);
                if anchor == Anchor::Policy {
                    let tx = tx_finality(TxFinalityQueryOptions {
                        data_dir: dir.clone(),
                        tx_id: order_digest,
                        audit_block_log: false,
                    }).unwrap();
                    assert_eq!(tx.transaction_rows.len(), 1);
                    for address in [root.address.to_string(), recipient.clone()] {
                        let history = account_tx(AccountTxQueryOptions {
                            data_dir: dir.clone(),
                            address,
                            from_height: Some(tip + 1),
                            to_height: None,
                            limit: Some(10),
                        }).unwrap();
                        assert_eq!(history.index_used, dir == &first);
                        assert_eq!(history.rows, tx.transaction_rows);
                    }
                }
            }
            if let Some((id, accepted, code)) = &governance {
                let receipt = receipts.last().unwrap();
                assert_eq!(&receipt.tx_id, id, "{receipts:?}");
                assert_eq!(receipt.fee_burned, 0);
                assert_eq!(receipt.accepted, *accepted, "{receipts:?}");
                if !receipt.accepted {
                    assert_eq!(receipt.code, *code, "{receipts:?}");
                }
            }
            let store = NodeStore::new(dir);
            let ledger = store.read_ledger().unwrap();
            let after = native_pft_live_total(&ledger, &store.read_shielded().unwrap()).unwrap();
            assert_eq!(after, before - u128::from(burned));
            let verified = verify_blocks(NodeOptions {
                data_dir: dir.clone(),
            })
            .unwrap();
            assert_eq!(verified.block_count, (tip + 1) as usize);
            verify_state(NodeOptions {
                data_dir: dir.clone(),
            })
            .unwrap();
            if matches!(anchor, Anchor::Switch(_)) {
                let proof = create_history_archive_handoff(HistoryArchiveHandoffCreateOptions {
                    data_dir:dir.clone(),from_height:1,to_height:tip+1,
                    output_file:dir.join("handoff.json"),archive_uri:None,overwrite:false,
                }).unwrap();
                let checkpoint = build_history_checkpoint_state(&store,tip+1,&proof).unwrap();
                assert_eq!(checkpoint.checkpoint_state_root, verified.state_root);
                assert_eq!(checkpoint.governance, store.read_governance().unwrap());
                assert_eq!(checkpoint.ledger, ledger);
            }
            let root = crate::keyed_ledger::full_root(&ledger).unwrap();
            results.push((receipts, ledger.clone(), root));
            crate::keyed_ledger::forget_test_parent(dir).unwrap();
        }
        assert_eq!(results[0], results[1]);
        if matches!(
            anchor,
            Anchor::PolicyChangedReceipt | Anchor::PolicyDroppedReceipt
        ) {
            use crate::block_replay_wallet::DAMAGE_READ_BLOCKS;
            DAMAGE_READ_BLOCKS.with(|damage| {
                *damage.borrow_mut() = Some(Box::new(move |blocks: &mut BlockLog| {
                    let block = blocks.blocks.last_mut().unwrap();
                    if anchor == Anchor::PolicyChangedReceipt {
                        *block.receipt_ids.last_mut().unwrap() = "cd".repeat(48);
                    } else {
                        block.receipt_ids.pop();
                        block.header.receipt_count -= 1;
                    }
                }));
            });
            let error = verify_blocks(NodeOptions {
                data_dir: first.clone(),
            });
            DAMAGE_READ_BLOCKS.with(|damage| damage.borrow_mut().take());
            let error = error.unwrap_err().to_string();
            let refusal = if anchor == Anchor::PolicyChangedReceipt {
                "references missing receipt"
            } else {
                "consensus v2 commit does not match replayed block"
            };
            assert!(error.contains(refusal), "{error}");
            verify_blocks(NodeOptions {
                data_dir: first.clone(),
            })
            .unwrap();
        }
        fs::remove_dir_all(root_dir).unwrap();
        return;
    }
    let rotate = String::from_utf8(
        sign_control(
            &root,
            &domain,
            Operation::Replace(replacement.consent(&domain, root.address, 1).unwrap()),
            2,
            1,
            0,
        )
        .unwrap(),
    )
    .unwrap();

    let guard = String::from_utf8(
        postfiat_rpc_sdk::root_accounts::sign_fastpay_guard(&root, &domain, 1, true, 0).unwrap(),
    )
    .unwrap();
    let minority = root_dir.join("minority-replay");
    copy_fastpay_node_dir(&options(4).data_dir, &minority);
    let mut earlier = signed.clone();
    let second = store.read_ledger().unwrap().owned_objects[1].clone();
    earlier.order.inputs = vec![OwnedObjectRef { id: second.id, version: second.version }];
    earlier.order.amount = 30;
    earlier.order.nonce += 10;
    earlier.order.recovery.expires_at_height = tip;
    earlier.order.recovery.lock_id = fastpay_unwrap_lock_id_v1(&earlier.order);
    earlier.owner_signature_hex = bytes_to_hex(&signature::sign(EVERYDAY, &key.private_key,
        &everyday_lane_context(postfiat_execution::OWNED_UNWRAP_CONTEXT_V3, 1),
        &postfiat_execution::owned_unwrap_v3_signing_bytes(&earlier.order)).unwrap());
    let earlier_json = serde_json::to_string(&earlier).unwrap();
    let votes = validators.iter().take(committee.quorum).enumerate().map(|(i, id)| {
        serde_json::from_str(&owned_unwrap_sign_v3(options(i), &earlier_json, id).unwrap()).unwrap()
    }).collect();
    let earlier_cert = OwnedUnwrapCertificateV3 {
        order: earlier.order, owner_pubkey_hex: earlier.owner_pubkey_hex,
        owner_signature_hex: earlier.owner_signature_hex, votes,
    };
    owned_unwrap_apply_v3(NodeOptions { data_dir: minority.clone() },
        &serde_json::to_string(&earlier_cert).unwrap(), &validators[4]).unwrap();
    owned_unwrap_apply_v3(NodeOptions { data_dir: minority.clone() }, &cert_json, &validators[4]).unwrap();
    let minority_options = || NodeOptions { data_dir: minority.clone() };
    let minority_store = NodeStore::new(&minority);
    assert_eq!(minority_store.transactional_storage_active().unwrap(), transactional);
    let mut local_suffix = read_fastpay_ledger(&minority_store).unwrap();
    assert_eq!(local_suffix.account(&recipient).unwrap().balance, 128);

    // Both certificates are genuinely signed and pending first anchoring on this peer.
    let effects = fastpay_pre_state_effects_for_next_block(&minority_store, &local_suffix).unwrap();
    assert_eq!(effects.len(), 2);
    let parent_cert = FastPayCertificateV1::Unwrap(earlier_cert.clone());
    let change_id = postfiat_execution::account_fastpay_certificate_outputs(&local_suffix, &parent_cert).unwrap().remove(0);
    let change = local_suffix.owned_objects.iter().find(|object|object.id == change_id).unwrap();
    assert!(change.value > 2);
    let mut child = signed.clone();
    child.order.inputs = vec![OwnedObjectRef { id: change.id.clone(), version: change.version }];
    child.order.amount = 1;
    child.order.nonce += 20;
    child.order.recovery.lock_id = fastpay_unwrap_lock_id_v1(&child.order);
    child.owner_signature_hex = bytes_to_hex(&signature::sign(EVERYDAY, &key.private_key,
        &everyday_lane_context(postfiat_execution::OWNED_UNWRAP_CONTEXT_V3, 1),
        &postfiat_execution::owned_unwrap_v3_signing_bytes(&child.order)).unwrap());
    let child_error = owned_unwrap_sign_v3(minority_options(), &serde_json::to_string(&child).unwrap(), &validators[4]).unwrap_err();
    assert!(child_error.to_string().contains("waiting for its first certified block"), "{child_error}");
    let mut child_fence = effects[0].clone();
    child_fence.inputs = child.order.inputs;
    let mut candidate = effects.clone();
    candidate.push(child_fence);
    let candidate_error = crate::block_replay_wallet::validate_fastpay_anchor_height(&local_suffix, &candidate, tip + 1).unwrap_err();
    assert!(candidate_error.to_string().contains("certified parent"));
    assert_eq!(read_fastpay_ledger(&minority_store).unwrap(), local_suffix);
    let work = crate::account_block_budget::owner_and_votes(cert.owner_signature_hex.len(), cert.votes.len());
    let mut capacity = genesis.clone();
    capacity.account_verification_units = std::num::NonZeroU32::new(
        (8 * postfiat_types::root_accounts::ROOT_VERIFY_FEE + work) as u32,
    );
    crate::account_block_budget::check_direct_capacity(&capacity, &[], work).unwrap();
    assert!(crate::account_block_budget::check_direct_capacity(&capacity, &effects[..1], work).is_err());
    let transparent = postfiat_mempool_dag::build_transaction_batch(&mempool_batch_domain(&genesis), vec![]).unwrap().batch;
    crate::account_block_budget::check_batch(&capacity, &transparent, &effects[..1]).unwrap();
    assert!(crate::account_block_budget::check_batch(&capacity, &transparent, &effects).is_err());

    // Check the external budget before either proposal or certified reconciliation can mutate the overlay.
    let before = local_suffix.clone();
    let shielded = minority_store.read_shielded().unwrap();
    for certified in [false, true] {
        let refused = crate::account_block_budget::block_effects(&minority_store, &capacity,
            &mut local_suffix, &shielded, &transparent, Some(&effects), certified).unwrap_err();
        assert!(refused.to_string().contains("budget"), "{refused}");
        assert_eq!(local_suffix, before);
    }

    if !transactional {
        // Each independent chain anchors the same quorum certificate beside a
        // different payload and must reproduce its receipt and supply on replay.
        for kind in ["bridge", "shielded", "governance"] {
            let dir = root_dir.join(format!("ordered-{kind}"));
            copy_fastpay_node_dir(&first, &dir);
            // A fresh peer never held the certificate; the block's fences and
            // settlement both land in its stored ledger.
            let fresh = root_dir.join(format!("fresh-{kind}"));
            copy_fastpay_node_dir(&first, &fresh);
            let options = NodeOptions { data_dir: dir.clone() };
            owned_unwrap_apply_v3(options.clone(), &cert_json, &validators[0]).unwrap();
            let batch_file = dir.join("section.batch.json");
            let receipts = if kind == "bridge" {
                create_bridge_domain_batch(BridgeDomainBatchOptions {
                    data_dir:dir.clone(),domain_id:"account-bridge".into(),name:"Local bridge".into(),
                    source_chain:String::new(),target_chain:String::new(),bridge_id:String::new(),door_account:String::new(),
                    inbound_cap:100, outbound_cap:100, batch_file: batch_file.clone(),
                }).unwrap();
                let block_cert = certify(&dir, &batch_file, BATCH_KIND_BRIDGE);
                let receipts = apply_bridge_batch(ApplyBatchOptions {data_dir:dir.clone(),batch_file:batch_file.clone(),certificate_file:Some(block_cert.clone())}).unwrap();
                apply_bridge_batch(ApplyBatchOptions {data_dir:fresh.clone(),batch_file,certificate_file:Some(block_cert)}).unwrap();
                for peer in [&dir, &fresh] {
                    let store = NodeStore::new(peer);
                    assert!(store.read_ledger().unwrap().fastpay_fence(&cert.order.recovery.lock_id).is_some());
                    verify_state(NodeOptions { data_dir: peer.clone() }).unwrap();
                }
                assert_eq!(
                    NodeStore::new(&fresh).read_ledger().unwrap(),
                    NodeStore::new(&dir).read_ledger().unwrap(),
                );
                receipts
            } else if kind == "shielded" {
                create_shielded_migrate_batch(ShieldMigrateBatchOptions {data_dir:dir.clone(),note_id:"unfunded-note".into(),target_pool:"orchard".into(),memo:"phase fixture".into(),batch_file: batch_file.clone()}).unwrap();
                let cert = certify(&dir, &batch_file, BATCH_KIND_SHIELDED);
                apply_shielded_batch(ApplyBatchOptions {data_dir:dir.clone(),batch_file,certificate_file:Some(cert)}).unwrap()
            } else {
                let approval: postfiat_types::root_accounts::GovernanceApproval = serde_json::from_value(
                    serde_json::json!({"nonce":1, "inclusion_height":tip+1, "retire_everyday_at":tip+12})
                ).unwrap();
                let id = postfiat_types::root_accounts::account_policy_batch_id(domain.chain_hash, &domain.genesis, &approval).unwrap();
                let mut policy = GovernanceActionBatch::new(id, Vec::new());
                policy.root_approval = Some(approval);
                governor.approve(&domain, &mut policy, "account-governor", 0).unwrap();
                atomic_write(&batch_file,serde_json::to_vec(&policy).unwrap()).unwrap();
                let cert = certify(&dir, &batch_file, BATCH_KIND_GOVERNANCE);
                apply_governance_batch(ApplyBatchOptions {data_dir:dir.clone(),batch_file,certificate_file:Some(cert)}).unwrap()
            };
            assert_eq!(receipts.len(),2,"{kind}: {receipts:?}");
            assert!(receipts[0].accepted,"{kind}: {receipts:?}");
            assert_eq!(receipts[1].accepted,kind != "shielded","{kind}: {receipts:?}");
            assert_eq!(receipts[0].tx_id,postfiat_execution::fastpay_unwrap_order_digest_v3(&cert.order));
            assert_eq!(receipts[0].fee_burned,1);
            assert_eq!(verify_blocks(options).unwrap().block_count,(tip+1) as usize);
        }
    }
    // Member zero anchors its applied certificate in the actual replacement block.
    owned_unwrap_apply_v3(options(0), &cert_json, &validators[0]).unwrap();
    for (i, id) in validators.iter().enumerate() {
        commit_control(&options(i).data_dir, if i == 2 { &guard } else { &rotate });
        assert!(owned_unwrap_sign_v3(options(i), &signed_json, id).is_err());
    }
    let canonical_store = NodeStore::new(&options(1).data_dir);
    let canonical = canonical_store.read_blocks().unwrap().blocks.pop().unwrap();
    assert!(canonical.fastpay_pre_state_effects.is_empty());
    let block_file = root_dir.join("canonical-block.json");
    atomic_write(&block_file, serde_json::to_vec(&canonical).unwrap()).unwrap();
    let archive = read_archived_batch_for_block(&canonical_store, &canonical)
        .unwrap()
        .expect("canonical block batch in archive");
    let batch_file = root_dir.join("canonical-batch.json");
    fs::write(&batch_file, archive.payload_json.as_bytes()).unwrap();
    let certificate_file = root_dir.join("canonical-certificate.json");
    reconstruct_block_certificate_from_archive(BlockCertificateFromArchiveOptions {
        data_dir: minority.clone(), block_file: block_file.clone(), batch_file: batch_file.clone(),
        certificate_file: certificate_file.clone(),
    }).unwrap();
    apply_batch_with_replay(ApplyBatchOptions {
        data_dir: minority.clone(), batch_file, certificate_file: Some(certificate_file),
    }, Some(block_file)).unwrap();
    assert!(read_fastpay_ledger(&minority_store).unwrap().account(&recipient).is_none_or(|a| a.balance == 0));
    reconcile_certified_fastpay_pre_state_effects(&minority_store, &mut local_suffix,
        &minority_store.read_shielded().unwrap(), &[]).unwrap();
    assert!(local_suffix.account(&recipient).is_none_or(|a| a.balance == 0));
    owned_unwrap_apply_v3(minority_options(), &cert_json, &validators[4]).unwrap();
    fs::write(minority.join("retry-certificate.json"), &cert_json).unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::fastpay_account_epoch::replay_and_restart_recovery", "--ignored"])
        .env("POSTFIAT_TEST_RESTART_DIR", &minority)
        .status().unwrap();
    assert!(status.success());
    assert_eq!(fs::read(minority.join("restart-verified")).unwrap(), b"ok");
    let signed_at = |backup: &EverydayBackup, epoch, start| {
        let mut body = signed.order.clone();
        body.nonce += 1;
        body.recovery.owner_key_epoch = Some(epoch);
        body.recovery.valid_from_height = start;
        body.recovery.lock_id = fastpay_unwrap_lock_id_v1(&body);
        let bytes = postfiat_rpc_sdk::root_accounts::sign_everyday_transaction(
            backup,
            epoch,
            "fastpay-unwrap",
            &serde_json::to_vec(&body).unwrap(),
        )
        .unwrap();
        serde_json::from_slice::<SignedOwnedUnwrapOrderV3>(&bytes).unwrap()
    };
    let backdated = serde_json::to_string(&signed_at(&old, 1, tip)).unwrap();
    for (i, id) in validators.iter().enumerate() {
        let error = owned_unwrap_sign_v3(options(i), &backdated, id).unwrap_err();
        assert!(error.to_string().contains("OwnerAuthFailed"), "{error}");
    }
    let fresh = serde_json::to_string(&signed_at(&replacement, 2, tip + 1)).unwrap();
    let conflict = owned_unwrap_sign_v3(options(1), &fresh, &validators[1]).unwrap_err();
    assert!(
        conflict.to_string().contains("locked by a different order"),
        "{conflict}"
    );
    owned_unwrap_sign(options(5), &fresh, &validators[5]).unwrap();

    let guard_only = signed_at(&old, 2, tip + 1);
    let guard_ledger = NodeStore::new(&options(2).data_dir).read_ledger().unwrap();
    let checked = |v: &SignedOwnedUnwrapOrderV3| {
        postfiat_execution::validate_owned_unwrap_v3_admission(
            &guard_ledger,
            v,
            &committee.certificate_domain(),
            1,
            &payload.policy,
            tip + 1,
        )
    };
    // R1: guarded account uses everyday ML-DSA-87 only in-lane; an SLH-DSA root tail is refused.
    checked(&guard_only).unwrap();
    let mut tailed = guard_only.clone();
    tailed
        .owner_signature_hex
        .push_str(&"ab".repeat(postfiat_types::root_accounts::ROOT.signature_len()));
    assert_eq!(
        checked(&tailed),
        Err(postfiat_execution::OwnedTransferError::OwnerAuthFailed)
    );
    // R5: after ML-DSA-87 retirement height H, FastPay refuses BOTH EVERYDAY and SUCCESSOR owners,
    // even when a successor account-lane scheme is active. Cold recovery unwraps back to the account lane.
    {
        use postfiat_types::root_accounts::{
            everyday_key_fingerprint, EverydayEpoch, EverydaySuccessor, KeyAppointment,
            ScheduledAccountParameters, ROOT, SUCCESSOR,
        };
        let mut next = guard_ledger.clone();
        let scheme = SUCCESSOR.algorithm_id();
        let backup = EverydayBackup::generate_for(scheme).unwrap();
        let owner_key = backup.restore().unwrap().public_key;
        let owner_hex = bytes_to_hex(&owner_key);
        next.everyday_retirement_height = Some(tip + 1);
        next.account_parameters = Some(ScheduledAccountParameters {
            nonce: 1,
            successor: EverydaySuccessor {
                scheme: scheme.into(),
                effective_height: tip + 1,
            },
        });
        let payer = next.account_mut(&root.address.to_string()).unwrap();
        payer.public_key_hex = Some(owner_hex.clone());
        let auth = payer.root_authority.as_mut().unwrap();
        auth.epochs.last_mut().unwrap().superseded_at_height = Some(tip + 1);
        auth.epoch += 1;
        auth.everyday_scheme = scheme.into();
        let epoch = auth.epoch;
        auth.epochs.push(EverydayEpoch {
            rotated_root: None,
            epoch,
            everyday_scheme: scheme.into(),
            public_key_hex: owner_hex,
            guard: true,
            active_from_height: tip + 1,
            superseded_at_height: None,
        });
        next.everyday_key_owners.as_mut().unwrap().insert(
            everyday_key_fingerprint(&owner_key),
            KeyAppointment {
                owner: root.address.to_string(),
                epoch,
            },
        );
        let mut policy = payload.policy.clone();
        policy
            .retired_schemes
            .insert(EVERYDAY.algorithm_id().into(), tip + 1);
        let authorize = |order: &SignedOwnedUnwrapOrderV3| {
            postfiat_execution::validate_owned_unwrap_v3_admission(
                &next,
                order,
                &committee.certificate_domain(),
                1,
                &policy,
                tip + 1,
            )
        };
        let successor = signed_at(&backup, epoch, tip + 1);
        assert!(authorize(&successor).is_err(), "R5 must refuse SUCCESSOR in-lane after H");
        assert!(authorize(&guard_only).is_err(), "R5 must refuse EVERYDAY in-lane after H");
        // Even with an SLH-DSA root tail appended, SUCCESSOR is still refused in-lane.
        let mut successor_tailed = successor.clone();
        successor_tailed
            .owner_signature_hex
            .push_str(&"cd".repeat(ROOT.signature_len()));
        assert!(authorize(&successor_tailed).is_err());

        // Cold recovery (RecoverOwnedObject) succeeds after H so funds are never stranded.
        let object = next
            .owned_objects
            .iter()
            .find(|o| o.id == signed.order.inputs[0].id)
            .unwrap()
            .clone();
        let terms = RecoverOwnedObject {
            rebind_descriptor: None,
            account: root.address.to_string(),
            epoch,
            input: signed.order.inputs[0].clone(),
            asset: object.asset.clone(),
            amount: object.value,
        };
        let sequence = next
            .account(&terms.account)
            .unwrap()
            .root_authority
            .as_ref()
            .unwrap()
            .root_sequence()
            + 1;
        let cold: SignedAssetTransaction = serde_json::from_slice(
            &postfiat_rpc_sdk::root_accounts::sign_owned_recovery(
                &root, &domain, terms, sequence, 1000,
            )
            .unwrap(),
        )
        .unwrap();
        let rules = postfiat_execution::AssetExecutionCompatibility::strict()
            .with_account_profile(&genesis)
            .with_rejected_tx_fee_activation_height(Some(1));
        assert!(
            postfiat_execution::execute_asset_transaction_with_compatibility(
                &genesis,
                &mut next,
                &cold,
                tip + 1,
                rules,
            )
            .accepted
        );
    }
    owned_unwrap_apply_v3(options(2), &cert_json, &validators[2]).unwrap();
    let blocks = store.read_blocks().unwrap();
    assert_eq!(
        blocks
            .blocks
            .last()
            .unwrap()
            .fastpay_pre_state_effects
            .len(),
        1
    );
    assert_eq!(
        store
            .read_ledger()
            .unwrap()
            .account(&recipient)
            .unwrap()
            .balance,
        98
    );
    let anchor = blocks.blocks.last().unwrap();
    let fence = &anchor.fastpay_pre_state_effects[0];
    let FastPayRecoveryDecisionV1::Confirmed { order_digest, .. } = &fence.decision else { unreachable!() };
    let control_tx: SignedAssetTransaction = serde_json::from_str(&rotate).unwrap();
    assert_eq!(anchor.receipt_ids, vec![asset_transaction_tx_id(&control_tx), order_digest.clone()]);
    let direct_finality = tx_finality(TxFinalityQueryOptions {data_dir: options(0).data_dir, tx_id: order_digest.clone(), audit_block_log: false}).unwrap();
    assert_eq!(direct_finality.receipt_index, 1);
    assert_eq!(direct_finality.receipt.fee_burned, 1);
    assert!(!direct_finality.transaction_rows.is_empty());
    assert!(direct_finality.transaction_rows.iter().all(|row|row.transaction_index == 1));
    let rows = account_tx_rows_for_fastpay_effects(
        Some(&store.read_ledger().unwrap()),
        blocks.blocks.last().unwrap(),
        None,
    )
    .unwrap();
    assert!(rows
        .iter()
        .any(|r| r.from_address == root.address.to_string() && r.to_address == recipient));
    verify_blocks(options(0)).unwrap();

    // The sixth member first sees the certificate after it finalized the replacement.
    let report = owned_unwrap_apply_report(options(5), &cert_json).unwrap();
    assert_eq!(
        (report.credited, report.quorum, report.validator_count),
        (98, 5, 6)
    );
    assert_eq!(
        read_fastpay_ledger(&NodeStore::new(&options(5).data_dir))
            .unwrap()
            .account(&recipient)
            .unwrap()
            .balance,
        98
    );

    // Rotation and expiry alone cannot advance a certified input version.
    let mut cancellation_ledger = NodeStore::new(&options(3).data_dir).read_ledger().unwrap();
    let cancel = |ledger: &mut LedgerState, signed_order| {
        let tx = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::FastPayRecoveryDecision {
                request: FastPayRecoveryDecisionRequestV1 {
                    schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                    submitted_at_height: 200,
                    signed_order,
                    cancel_attestations: vec![],
                },
            },
        };
        postfiat_execution::fastlane_primary::execute_fastlane_primary_transaction(ledger, &tx, 200)
    };
    let denied = cancel(
        &mut cancellation_ledger,
        FastPaySignedOrderV1::Unwrap(signed.clone()),
    );
    assert!(
        !denied.accepted && denied.message.contains("OwnerAuthFailed"),
        "{denied:?}"
    );
    let current = postfiat_rpc_sdk::root_accounts::sign_everyday_transaction(
        &replacement,
        2,
        "fastpay-cancel-unwrap",
        &serde_json::to_vec(&signed.order).unwrap(),
    )
    .unwrap();
    let before = cancellation_ledger.clone();
    let denied = cancel(
        &mut cancellation_ledger,
        FastPaySignedOrderV1::Unwrap(serde_json::from_slice(&current).unwrap()),
    );
    assert!(!denied.accepted && denied.message.contains("InsufficientQuorum"), "{denied:?}");
    assert_eq!(cancellation_ledger, before);

    let recovery = &options(1).data_dir;
    let reveal = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayRecoveryReveal {
            certificate: FastPayCertificateV1::Unwrap(cert),
        },
    };
    let receipt = commit_fastlane_primary_for_test(recovery, "reveal", reveal);
    assert!(receipt.accepted, "{receipt:?}");
    // A finalized reveal remains payable at its recorded terms after suite retirement.
    let mut expired = NodeStore::new(recovery).read_ledger().unwrap();
    let cutoff = tip + 3;
    expired.everyday_retirement_height = Some(cutoff);
    let terms = |input: &OwnedObject| RecoverOwnedObject {
        account: root.address.to_string(),
        epoch: 2,
        input: OwnedObjectRef { id: input.id.clone(), version: input.version },
        asset: input.asset.clone(),
        amount: input.value,
        rebind_descriptor: None,
    };
    let redeem = |state: &mut LedgerState, op, h| {
        let wire = postfiat_rpc_sdk::root_accounts::sign_owned_recovery(&root, &domain, op, 3, 2000).unwrap();
        let signed = serde_json::from_slice(&wire).unwrap();
        let rules = postfiat_execution::AssetExecutionCompatibility::strict().with_account_profile(&genesis);
        postfiat_execution::execute_asset_transaction_with_compatibility(&genesis, state, &signed, h, rules)
    };
    let original = expired.owned_objects.iter().find(|o| o.id == signed.order.inputs[0].id).unwrap().clone();
    let before = expired.clone();
    assert!(!redeem(&mut expired, terms(&original), cutoff).accepted);
    assert_eq!(expired, before);
    let late = cutoff + 10;
    let fixed = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayRecoveryDecision {
            request: FastPayRecoveryDecisionRequestV1 {
                schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                submitted_at_height: late,
                signed_order: FastPaySignedOrderV1::Unwrap(signed.clone()),
                cancel_attestations: Vec::new(),
            },
        },
    };
    let receipt = crate::execution_actions::execute_fastlane_primary_for_chain(&genesis, &mut expired, &fixed, late);
    assert_eq!(receipt.code, postfiat_execution::fastlane_primary::FASTPAY_RECOVERY_CONFIRMED, "{receipt:?}");
    assert_eq!(expired.account(&recipient).unwrap().balance, 98);
    let change = expired.owned_objects.iter().find(|o| o.value == 1).unwrap().clone();
    assert_eq!(change.owner_address, original.owner_address);
    assert!(!expired.owned_objects.iter().any(|o| o.id == original.id));
    let balance = expired.account(&root.address.to_string()).unwrap().balance;
    let receipt = redeem(&mut expired, terms(&change), late + 1);
    assert!(receipt.accepted, "{receipt:?}");
    assert_eq!(expired.account(&root.address.to_string()).unwrap().balance, balance + 1 - 2000);
    let after = expired.clone();
    assert!(!redeem(&mut expired, terms(&change), late + 1).accepted);
    assert_eq!(expired, after);

    let signed_order = FastPaySignedOrderV1::Unwrap(signed);
    let error =
        owned_cancel_attest_v3_typed(options(1), signed_order.clone(), &validators[1]).unwrap_err();
    assert!(
        error.to_string().contains("owner") || error.to_string().contains("OwnerAuthFailed"),
        "{error}"
    );
    let decision = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayRecoveryDecision {
            request: FastPayRecoveryDecisionRequestV1 {
                schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                submitted_at_height: tip + 3,
                signed_order: FastPaySignedOrderV1::Unwrap(serde_json::from_slice(&current).unwrap()),
                cancel_attestations: vec![],
            },
        },
    };
    let receipt = commit_fastlane_primary_for_test(recovery, "confirm", decision);
    assert_eq!(
        receipt.code,
        postfiat_execution::fastlane_primary::FASTPAY_RECOVERY_CONFIRMED,
        "{receipt:?}"
    );
    assert_eq!(
        NodeStore::new(recovery)
            .read_ledger()
            .unwrap()
            .account(&recipient)
            .unwrap()
            .balance,
        98
    );
    verify_blocks(options(1)).unwrap();

    // A matching local fence cannot bypass the block's actual parent height.
    let recovering_store = NodeStore::new(recovery);
    let error = reconcile_certified_fastpay_pre_state_effects(
        &recovering_store,
        &mut recovering_store.read_ledger().unwrap(),
        &recovering_store.read_shielded().unwrap(),
        &blocks.blocks.last().unwrap().fastpay_pre_state_effects,
    )
    .unwrap_err();
    assert!(error.to_string().contains("Expired"), "{error}");
    fs::remove_dir_all(root_dir).unwrap();
}

#[allow(clippy::too_many_arguments)]
fn exercise_independent_object(
    genesis: &Genesis,
    domain: &Domain,
    root: &RootBackup,
    old: &EverydayBackup,
    base: &LedgerState,
    template: &FastLanePrimaryTransactionV1,
    committee: &FastPayRecoveryCommitteeV1,
    height: u64,
) {
    use postfiat_rpc_sdk::root_accounts::{
        sign_owned_recovery, sign_spending_guard, sign_transaction_with_object_key,
    };
    use postfiat_types::root_accounts::{
        object_key::ObjectKey, EverydaySuccessor, ScheduledAccountParameters, SUCCESSOR,
    };
    let mut ledger = base.clone();
    let dedicated = EverydayBackup::generate().unwrap();
    let descriptor = ObjectKey::encode(
        root.address,
        EVERYDAY,
        &dedicated.restore().unwrap().public_key,
    )
    .unwrap();
    let mut deposit = template.clone();
    let FastLanePrimaryOperationV1::OwnedDeposit { signed } = &mut deposit.operation else {
        unreachable!()
    };
    signed.deposit.destination_owner_pubkey = descriptor.clone();
    let source = old.restore().unwrap();
    signed.signature = signature::sign(
        EVERYDAY,
        &source.private_key,
        &everyday_lane_context(OWNED_DEPOSIT_CONTEXT_V1, 1),
        &signed.deposit.signing_bytes().unwrap(),
    )
    .unwrap();
    let receipt = crate::execution_actions::execute_fastlane_primary_for_chain(
        genesis,
        &mut ledger,
        &deposit,
        height,
    );
    assert!(receipt.accepted, "{receipt:?}");
    let object = ledger.owned_objects.last().unwrap().clone();
    assert_eq!(
        object.owner_address.as_deref(),
        Some(root.address.to_string().as_str())
    );
    assert_eq!(object.owner_pubkey_hex, bytes_to_hex(&descriptor));
    let account = root.address.to_string();
    let rules =
        postfiat_execution::AssetExecutionCompatibility::strict().with_account_profile(genesis);
    let control = |state: &mut LedgerState, wire: Vec<u8>, h| {
        let signed = serde_json::from_slice(&wire).unwrap();
        postfiat_execution::execute_asset_transaction_with_compatibility(
            genesis, state, &signed, h, rules,
        )
    };
    let sign_order = |key: &EverydayBackup, descriptor: &[u8], object: &OwnedObject, epoch, h| {
        let order = OwnedUnwrapOrderV3 {
            domain: committee.certificate_domain(),
            recovery: FastPayOrderRecoveryV1 {
                owner_key_epoch: Some(epoch),
                schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
                committee_epoch: 1,
                lock_id: String::new(),
                valid_from_height: h,
                expires_at_height: h + 1,
                recovery_closes_at_height: h + 3,
            },
            inputs: vec![OwnedObjectRef {
                id: object.id.clone(),
                version: object.version,
            }],
            to_address: account.clone(),
            asset: "PFT".into(),
            amount: 98,
            fee: 1,
            nonce: 5,
            memos: vec![],
        };
        let wire = sign_transaction_with_object_key(
            key,
            epoch,
            "fastpay-unwrap",
            &serde_json::to_vec(&order).unwrap(),
            Some(descriptor),
        )
        .unwrap();
        serde_json::from_slice::<SignedOwnedUnwrapOrderV3>(&wire).unwrap()
    };
    let admit = |state: &LedgerState, order: &SignedOwnedUnwrapOrderV3, h| {
        postfiat_execution::validate_owned_unwrap_v3_admission(
            state,
            order,
            &committee.certificate_domain(),
            1,
            state.fastpay_recovery_policy.as_ref().unwrap(),
            h,
        )
    };
    let day_order = sign_order(&dedicated, &descriptor, &object, 1, height);
    admit(&ledger, &day_order, height).unwrap();
    let mut wrong = day_order.clone();
    wrong.owner_pubkey_hex = bytes_to_hex(&source.public_key);
    assert!(admit(&ledger, &wrong, height).is_err());

    let next = EverydayBackup::generate().unwrap();
    let wire = sign_control(
        root,
        domain,
        Operation::Replace(next.consent(domain, root.address, 1).unwrap()),
        2,
        1,
        2000,
    )
    .unwrap();
    assert!(control(&mut ledger, wire, height + 1).accepted);
    assert!(admit(&ledger, &day_order, height + 1).is_err());
    admit(
        &ledger,
        &sign_order(&dedicated, &descriptor, &object, 2, height + 1),
        height + 1,
    )
    .unwrap();
    let wire = sign_spending_guard(root, domain, 2, 3, true, Some(0), 2000).unwrap();
    assert!(control(&mut ledger, wire, height + 2).accepted);
    // R1: guarded dedicated ObjectKey uses everyday ML-DSA-87 alone in-lane; root tail is refused.
    let unsigned = sign_order(&dedicated, &descriptor, &object, 3, height + 2);
    admit(&ledger, &unsigned, height + 2).unwrap();
    let mut tailed = unsigned.clone();
    tailed
        .owner_signature_hex
        .push_str(&"ab".repeat(postfiat_types::root_accounts::ROOT.signature_len()));
    assert_eq!(
        admit(&ledger, &tailed, height + 2),
        Err(postfiat_execution::OwnedTransferError::OwnerAuthFailed)
    );

    let cutoff = height + 4;
    ledger.everyday_retirement_height = Some(cutoff);
    ledger.account_parameters = Some(ScheduledAccountParameters {
        nonce: 1,
        successor: EverydaySuccessor {
            scheme: SUCCESSOR.algorithm_id().into(),
            effective_height: cutoff,
        },
    });
    let successor = EverydayBackup::generate_for(SUCCESSOR.algorithm_id()).unwrap();
    let wire = sign_control(
        root,
        domain,
        Operation::Replace(successor.consent(domain, root.address, 3).unwrap()),
        4,
        3,
        2000,
    )
    .unwrap();
    assert!(control(&mut ledger, wire, cutoff).accepted);
    assert!(admit(&ledger, &unsigned, cutoff).is_err());
    let new_key = EverydayBackup::generate_for(SUCCESSOR.algorithm_id()).unwrap();
    let fresh = ObjectKey::encode(
        root.address,
        SUCCESSOR,
        &new_key.restore().unwrap().public_key,
    )
    .unwrap();
    let mut terms = RecoverOwnedObject {
        account: account.clone(),
        epoch: 4,
        input: OwnedObjectRef {
            id: object.id.clone(),
            version: object.version,
        },
        asset: object.asset.clone(),
        amount: object.value,
        rebind_descriptor: Some(bytes_to_hex(&descriptor)),
    };
    let before = ledger.clone();
    let wire = sign_owned_recovery(root, domain, terms.clone(), 5, 2000).unwrap();
    assert!(!control(&mut ledger, wire, cutoff + 1).accepted);
    assert_eq!(ledger, before);
    // R5: rebinding to a SUCCESSOR ObjectKey inside FastPay is also refused after cutoff.
    terms.rebind_descriptor = Some(bytes_to_hex(&fresh));
    let wire = sign_owned_recovery(root, domain, terms.clone(), 5, 2000).unwrap();
    assert!(!control(&mut ledger, wire, cutoff + 1).accepted);
    assert_eq!(ledger, before);
    // Cold recovery back to the account lane succeeds after cutoff.
    terms.rebind_descriptor = None;
    let wire = sign_owned_recovery(root, domain, terms, 5, 2000).unwrap();
    let receipt = control(&mut ledger, wire.clone(), cutoff + 1);
    assert!(receipt.accepted, "{receipt:?}");
    assert_eq!(
        ledger.account(&account).unwrap().balance,
        before.account(&account).unwrap().balance + object.value - 2000
    );
    let committed = ledger.clone();
    assert!(!control(&mut ledger, wire, cutoff + 2).accepted);
    assert_eq!(ledger, committed);

    // High #1 regression: a persisted SUCCESSOR-scheme ObjectKey remains cold-recoverable
    // after FastPay retirement H, while an active FastPay version reservation still blocks it.
    let successor_obj = OwnedObject {
        id: "aa".repeat(32),
        version: 1,
        asset: "PFT".into(),
        owner_pubkey_hex: bytes_to_hex(&fresh),
        owner_address: Some(account.clone()),
        value: 5_000,
    };
    ledger.owned_objects.push(successor_obj.clone());
    let successor_spend = sign_order(&new_key, &fresh, &successor_obj, 4, cutoff + 1);
    assert!(admit(&ledger, &successor_spend, cutoff + 1).is_err());

    let successor_terms = RecoverOwnedObject {
        account: account.clone(),
        epoch: 4,
        input: OwnedObjectRef {
            id: successor_obj.id.clone(),
            version: successor_obj.version,
        },
        asset: successor_obj.asset.clone(),
        amount: successor_obj.value,
        rebind_descriptor: None,
    };
    let reserved_fence = postfiat_types::FastPayVersionFenceV1 {
        schema: postfiat_types::FASTPAY_VERSION_FENCE_SCHEMA_V1.into(),
        operation: postfiat_types::FastPayOperationKindV1::Transfer,
        origin: postfiat_types::FastPayFenceOriginV1::OrderedRecovery,
        committee_epoch: 1,
        registry_root: "00".repeat(48),
        lock_id: "11".repeat(48),
        inputs: vec![successor_terms.input.clone()],
        decision: postfiat_types::FastPayRecoveryDecisionV1::Cancelled,
        certificate: None,
        decided_at_height: cutoff,
        next_versions: vec![OwnedObjectRef {
            id: successor_obj.id.clone(),
            version: successor_obj.version + 1,
        }],
    };
    ledger.fastpay_version_fences.push(reserved_fence);
    let reserved_before = ledger.clone();
    let recover_wire = sign_owned_recovery(root, domain, successor_terms, 6, 2000).unwrap();
    assert!(!control(&mut ledger, recover_wire.clone(), cutoff + 1).accepted);
    assert_eq!(ledger, reserved_before);

    ledger.fastpay_version_fences.pop();
    let balance_before = ledger.account(&account).unwrap().balance;
    let receipt = control(&mut ledger, recover_wire, cutoff + 1);
    assert!(receipt.accepted, "{receipt:?}");
    assert_eq!(
        ledger.account(&account).unwrap().balance,
        balance_before + successor_obj.value - 2000
    );
    assert!(
        !ledger
            .owned_objects
            .iter()
            .any(|item| item.id == successor_obj.id),
        "cold recovery must consume the persisted SUCCESSOR ObjectKey object"
    );
}

/// Commits `tx` in one certified transparent block on `dir`, as
/// `commit_fastlane_primary_for_test`, returning the commit error.
fn try_commit_fastlane_primary(
    dir: &Path,
    label: &str,
    tx: FastLanePrimaryTransactionV1,
) -> io::Result<Vec<Receipt>> {
    admit_fastlane_primary_to_mempool(dir, tx)?;
    let batch_file = dir.join(format!("{label}.batch.json"));
    create_mempool_batch(MempoolBatchOptions {
        data_dir: dir.to_path_buf(),
        batch_file: batch_file.clone(),
        max_transactions: 1,
    })?;
    let certificate_file = certify(dir, &batch_file, BATCH_KIND_TRANSPARENT);
    apply_batch(ApplyBatchOptions {
        data_dir: dir.to_path_buf(),
        batch_file,
        certificate_file: Some(certificate_file),
    })
}

/// One owned transfer order of `key`, signed by the owner and certified by a
/// quorum of `keys`, valid at `window` (valid from, expires, closes).
#[allow(clippy::too_many_arguments)]
pub(super) fn certified_transfer(
    committee: &FastPayRecoveryCommitteeV1,
    keys: &ValidatorKeyFile,
    key: &signature::SignatureKeyPair,
    inputs: Vec<OwnedObjectRef>,
    outputs: Vec<OwnedOutputSpec>,
    fee: u64,
    nonce: u64,
    window: (u64, u64, u64),
) -> (SignedOwnedTransferOrderV3, OwnedTransferCertificateV3) {
    let mut order = OwnedTransferOrderV3 {
        domain: committee.certificate_domain(),
        recovery: FastPayOrderRecoveryV1 {
            owner_key_epoch: Some(1),
            schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
            committee_epoch: 1,
            lock_id: String::new(),
            valid_from_height: window.0,
            expires_at_height: window.1,
            recovery_closes_at_height: window.2,
        },
        inputs,
        outputs,
        fee,
        nonce,
        memos: vec![],
    };
    order.recovery.lock_id = fastpay_transfer_lock_id_v1(&order);
    let bytes = postfiat_execution::owned_transfer_v3_signing_bytes(&order);
    let context = postfiat_execution::OWNED_TRANSFER_CONTEXT_V3;
    let signed = SignedOwnedTransferOrderV3 {
        order: order.clone(),
        owner_pubkey_hex: bytes_to_hex(&key.public_key),
        owner_signature_hex: bytes_to_hex(
            &signature::sign(EVERYDAY, &key.private_key, &everyday_lane_context(context, 1), &bytes)
                .unwrap(),
        ),
    };
    let votes = keys
        .validators
        .iter()
        .take(committee.quorum)
        .map(|v| OwnedTransferVote {
            validator_id: v.node_id.clone(),
            signature_hex: bytes_to_hex(
                &signature::sign(
                    signature::SignatureScheme::from_algorithm_id(&v.algorithm_id).unwrap(),
                    &hex_to_bytes(&v.private_key_hex).unwrap(),
                    context,
                    &bytes,
                )
                .unwrap(),
            ),
        })
        .collect();
    let mut cert = OwnedTransferCertificateV3 {
        order,
        owner_pubkey_hex: signed.owner_pubkey_hex.clone(),
        owner_signature_hex: signed.owner_signature_hex.clone(),
        votes,
    };
    cert.canonicalize_votes();
    (signed, cert)
}

fn exercise_strict_votes(
    dir: &Path,
    genesis: &Genesis,
    council: &signature::SignatureKeyPair,
    committee: &FastPayRecoveryCommitteeV1,
    keys: &ValidatorKeyFile,
    owner: &signature::SignatureKeyPair,
) {
    use super::fastpay_vote_order::invalid_sixth_vote;

    let store = NodeStore::new(dir);
    let tip = store.read_chain_tip().unwrap().height + 1;
    let h = tip + 2;
    let validators = local_validator_ids(genesis.validator_count).unwrap();
    let amendment = postfiat_consensus_cobalt::ratify_governance_amendment(
        &cobalt_domain(genesis),
        &EssentialSubsetConfig::all_of(validators.clone()),
        GOVERNANCE_KIND_FASTPAY_STRICT_VOTES_V1_ACTIVATION_HEIGHT,
        h as u32,
        validators,
    )
    .unwrap();
    let mut batch = build_governance_action_batch(genesis, vec![amendment], vec![]).unwrap();
    let nonce = store.read_governance().unwrap().profile_governance_nonce + 1;
    approve_profile_batch(genesis, council, &mut batch, nonce, tip);
    let batch_file = dir.join("strict-votes.json");
    atomic_write(&batch_file, serde_json::to_vec(&batch).unwrap()).unwrap();
    let receipts = apply_governance_batch(ApplyBatchOptions {
        data_dir: dir.into(),
        certificate_file: Some(certify(dir, &batch_file, BATCH_KIND_GOVERNANCE)),
        batch_file,
    })
    .unwrap();
    assert!(receipts[0].accepted, "{receipts:?}");
    assert_eq!(
        store
            .read_governance()
            .unwrap()
            .fastpay_strict_votes_v1_activation_height(),
        Some(h)
    );
    assert_eq!(store.read_chain_tip().unwrap().height, h - 2);

    let ledger = store.read_ledger().unwrap();
    let payment = |index: usize, expiry| {
        let input = &ledger.owned_objects[index];
        certified_transfer(
            committee,
            keys,
            owner,
            vec![OwnedObjectRef {
                id: input.id.clone(),
                version: input.version,
            }],
            vec![OwnedOutputSpec {
                owner_pubkey_hex: input.owner_pubkey_hex.clone(),
                asset: input.asset.clone(),
                value: input.value - 1,
            }],
            1,
            index as u64,
            (tip, expiry, expiry + 2),
        )
        .1
    };
    let options = NodeOptions {
        data_dir: dir.into(),
    };
    let apply = |cert| owned_apply_v3_typed(options.clone(), cert, "validator-0");
    let batch_file = dir.join("heartbeat.batch.json");
    let certify_next = || {
        let height = store.read_chain_tip().unwrap().height + 1;
        let batch = postfiat_mempool_dag::build_heartbeat_batch(&mempool_batch_domain(genesis), height)
            .unwrap()
            .batch;
        atomic_write(&batch_file, serde_json::to_vec(&batch).unwrap()).unwrap();
        certify(dir, &batch_file, BATCH_KIND_TRANSPARENT)
    };
    let commit = |certificate_file, height, expected| {
        apply_batch(ApplyBatchOptions {
            data_dir: dir.into(),
            batch_file: batch_file.clone(),
            certificate_file: Some(certificate_file),
        })
        .unwrap();
        let blocks = store.read_blocks().unwrap();
        let block = blocks.blocks.last().unwrap();
        assert_eq!(block.header.height, height);
        assert_eq!(block.fastpay_pre_state_effects.len(), 1);
        assert_eq!(
            block.fastpay_pre_state_effects[0].certificate,
            Some(FastPayCertificateV1::Transfer(expected))
        );
    };

    // The last eligible parent is h-2. Only h-1 can anchor this payment.
    let early = invalid_sixth_vote(payment(0, h - 2));
    apply(early.clone()).unwrap();
    let pre_activation = certify_next();

    // The block is already certified when the second payment arrives.
    let before = read_fastpay_ledger(&store).unwrap();
    for expiry in [h, h - 1] {
        let error = apply(invalid_sixth_vote(payment(1, expiry))).unwrap_err();
        assert!(error.to_string().contains("InvalidRecovery"), "{error}");
        assert_eq!(read_fastpay_ledger(&store).unwrap(), before);
    }
    let valid = payment(1, h);
    apply(valid.clone()).unwrap();
    commit(pre_activation, h - 1, early);
    // No resubmission. The next proposal must pick up the journaled certificate.
    commit(certify_next(), h, valid);
    assert!(verify_blocks(options).unwrap().verified);
    crate::keyed_ledger::forget_test_parent(dir).unwrap();
}

fn recovery_reveal(cert: OwnedTransferCertificateV3) -> FastLanePrimaryTransactionV1 {
    FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayRecoveryReveal {
            certificate: FastPayCertificateV1::Transfer(cert),
        },
    }
}

fn recovery_decision(signed: FastPaySignedOrderV1, height: u64) -> FastLanePrimaryTransactionV1 {
    FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayRecoveryDecision {
            request: FastPayRecoveryDecisionRequestV1 {
                schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                submitted_at_height: height,
                signed_order: signed,
                cancel_attestations: vec![],
            },
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn prepare_issued_objects(
    genesis: &Genesis,
    domain: &Domain,
    dir: &Path,
    root: &RootBackup,
    wallet: &EverydayBackup,
    template: &FastLanePrimaryTransactionV1,
    fee: u64,
    extra_input: bool,
) -> String {
    use postfiat_rpc_sdk::root_accounts::{
        approve_business, approve_payment, sign_root_payment, sign_root_unsigned,
    };
    const TX_FEE: u64 = 5000;
    let store = NodeStore::new(dir);
    let holder = root.address.to_string();
    let issuer_root = RootBackup::generate(domain).unwrap();
    let issuer_wallet = EverydayBackup::generate().unwrap();
    let issuer = issuer_root.address.to_string();
    let sequence = |account: &str| store.read_ledger().unwrap().account(account).unwrap().sequence + 1;
    // A transaction signed by the root key advances the root counter.
    let root_sequence = |account: &str| {
        let ledger = store.read_ledger().unwrap();
        ledger.account(account).unwrap().root_authority.as_ref().unwrap().root_sequence() + 1
    };
    let business = |signer: &RootBackup, day: &EverydayBackup, source: &str, op| {
        let mut tx = crate::storage_commit::quote_asset_for_scheme(
            genesis,
            EVERYDAY,
            source.to_owned(),
            TX_FEE,
            root_sequence(source),
            op,
        )
        .unwrap()
        .unsigned;
        approve_business(day, &mut tx, 1).unwrap();
        let signed = sign_root_unsigned(signer, domain, tx).unwrap();
        commit_control(dir, std::str::from_utf8(&signed).unwrap());
    };
    let seq = root_sequence(&holder);
    let mut payment = RootPayment {
        account: holder.clone(),
        epoch: 1,
        recipient: issuer.clone(),
        amount: 1_000_000,
        memos: vec![],
        everyday_approval: None,
    };
    approve_payment(wallet, domain, &mut payment, seq, TX_FEE).unwrap();
    let signed = sign_root_payment(root, domain, payment, seq, TX_FEE).unwrap();
    commit_control(dir, std::str::from_utf8(&signed).unwrap());
    let appoint = sign_control(
        &issuer_root,
        domain,
        Operation::Appoint(issuer_wallet.consent(domain, issuer_root.address, 0).unwrap()),
        1,
        0,
        TX_FEE,
    )
    .unwrap();
    commit_control(dir, std::str::from_utf8(&appoint).unwrap());
    business(
        &issuer_root,
        &issuer_wallet,
        &issuer,
        AssetTransactionOperation::AssetCreate(AssetCreateOperation {
            issuer: issuer.clone(),
            code: "WRP".into(),
            version: 1,
            precision: 0,
            display_name: "Wrapped".into(),
            max_supply: None,
            requires_authorization: false,
            freeze_enabled: false,
            clawback_enabled: false,
        }),
    );
    let id = store
        .read_ledger()
        .unwrap()
        .asset_definitions
        .iter()
        .find(|a| a.issuer == issuer)
        .unwrap()
        .asset_id
        .clone();
    business(
        root,
        wallet,
        &holder,
        AssetTransactionOperation::TrustSet(TrustSetOperation {
            account: holder.clone(),
            issuer: issuer.clone(),
            asset_id: id.clone(),
            limit: 100,
            authorized: false,
            frozen: false,
            reserve_paid: postfiat_execution::TRUSTLINE_STATE_EXPANSION_FEE,
        }),
    );
    business(
        &issuer_root,
        &issuer_wallet,
        &issuer,
        AssetTransactionOperation::IssuedPayment(IssuedPaymentOperation {
            from: issuer.clone(),
            to: holder.clone(),
            issuer: issuer.clone(),
            asset_id: id.clone(),
            amount: 100,
        }),
    );
    let key = wallet.restore().unwrap();
    let deposits = [(id.as_str(), 100, 50), ("PFT", fee, 51)];
    for (asset, amount, nonce) in deposits.into_iter().chain(extra_input.then_some(("PFT", 50, 52))) {
        let mut tx = template.clone();
        let FastLanePrimaryOperationV1::OwnedDeposit { signed } = &mut tx.operation else {
            unreachable!()
        };
        signed.deposit.asset = asset.into();
        signed.deposit.amount_atoms = amount;
        signed.deposit.nonce = [nonce; 32];
        signed.deposit.sequence = sequence(&holder);
        signed.deposit.valid_through_height = store.read_chain_tip().unwrap().height + 5;
        signed.signature = signature::sign(
            EVERYDAY,
            &key.private_key,
            &everyday_lane_context(OWNED_DEPOSIT_CONTEXT_V1, 1),
            &signed.deposit.signing_bytes().unwrap(),
        )
        .unwrap();
        let receipt = commit_fastlane_primary_for_test(dir, &format!("wrap-{nonce}"), tx);
        assert!(receipt.accepted, "{receipt:?}");
    }
    id
}

/// On the keyed root-key chain at `dir`: funds and appoints an issuer account,
/// creates its asset, sets the holder's trustline and issues 100 to it, all by
/// committed transactions; wraps the 100 and `fee` native atoms into owned
/// objects; then reveals and confirms by ordered recovery, in blocks committed
/// by the keyed engine, a certified transfer of the issued objects (first
/// output issued) paying `fee` from the native object.
#[allow(clippy::too_many_arguments)]
fn exercise_issued_recovery_commit(
    genesis: &Genesis,
    domain: &Domain,
    dir: &Path,
    root: &RootBackup,
    wallet: &EverydayBackup,
    template: &FastLanePrimaryTransactionV1,
    committee: &FastPayRecoveryCommitteeV1,
    keys: &ValidatorKeyFile,
    fee: u64,
) {
    let id = prepare_issued_objects(genesis, domain, dir, root, wallet, template, fee, false);
    let store = NodeStore::new(dir);
    let key = wallet.restore().unwrap();
    let public = bytes_to_hex(&key.public_key);
    let tip = store.read_chain_tip().unwrap().height;
    let ledger = store.read_ledger().unwrap();
    let object = |asset: &str, value: u64| {
        let o = ledger.owned_objects.iter().find(|o| o.asset == asset && o.value == value).unwrap();
        OwnedObjectRef { id: o.id.clone(), version: o.version }
    };
    let output = |value| OwnedOutputSpec { owner_pubkey_hex: public.clone(), asset: id.clone(), value };
    let (signed, cert) = certified_transfer(
        committee,
        keys,
        &key,
        vec![object(&id, 100), object("PFT", fee)],
        vec![output(80), output(20)],
        fee,
        52,
        (tip, tip, tip + 2),
    );
    let receipt = commit_fastlane_primary_for_test(dir, "issued-reveal", recovery_reveal(cert));
    assert_eq!(receipt.code, postfiat_execution::fastlane_primary::FASTPAY_RECOVERY_CERTIFICATE_REVEALED, "{receipt:?}");
    let height = tip + 2;
    let before = native_pft_live_total(&store.read_ledger().unwrap(), &store.read_shielded().unwrap()).unwrap();
    let options = || NodeOptions { data_dir: dir.to_path_buf() };
    let burned_before = metrics(options()).unwrap().execution.burned_fee_total;
    let decision = recovery_decision(FastPaySignedOrderV1::Transfer(signed), height);
    let receipts = try_commit_fastlane_primary(dir, "issued-confirm", decision).unwrap();
    assert_eq!(receipts.len(), 1, "{receipts:?}");
    let receipt = &receipts[0];
    assert_eq!(receipt.code, postfiat_execution::fastlane_primary::FASTPAY_RECOVERY_CONFIRMED, "{receipt:?}");
    assert_eq!((receipt.fee_charged, receipt.fee_burned), (fee, fee), "{receipt:?}");
    assert_eq!(store.read_chain_tip().unwrap().height, height);
    let ledger = store.read_ledger().unwrap();
    let after = native_pft_live_total(&ledger, &store.read_shielded().unwrap()).unwrap();
    assert_eq!(after, before - u128::from(fee));
    let mut issued: Vec<_> = ledger.owned_objects.iter().filter(|o| o.asset == id).map(|o| o.value).collect();
    issued.sort_unstable();
    assert_eq!(issued, [20, 80]);
    assert_eq!(verify_blocks(options()).unwrap().block_count, usize::try_from(height).unwrap());
    verify_state(options()).unwrap();
    // The lifecycle metrics count the burn; with the live supply it accounts for genesis.
    let burned = metrics(options()).unwrap().execution.burned_fee_total;
    assert_eq!(burned - burned_before, fee);
    let supply = u128::from(genesis.expected_native_supply_atoms());
    assert_eq!(after + u128::from(burned), supply);
    crate::keyed_ledger::forget_test_parent(dir).unwrap();
    // A fresh copy replays every block from genesis.
    let replay = dir.with_file_name("issued-replay");
    copy_fastpay_node_dir(dir, &replay);
    let replayed = verify_blocks(NodeOptions { data_dir: replay.clone() }).unwrap();
    assert_eq!(replayed.block_count, usize::try_from(height).unwrap());
    crate::keyed_ledger::forget_test_parent(&replay).unwrap();
}

/// A receipt encoded with its transaction id cleared: the id hashes hedged
/// signatures and random account keys, so the caller checks it, and the rest
/// is pinned.
fn receipt_without_id(mut receipt: Receipt) -> String {
    receipt.tx_id.clear();
    serde_json::to_string(&receipt).unwrap()
}

const PINNED_NATIVE_RECOVERY: &str = r#"{"tx_id":"","accepted":true,"code":"fastpay_recovery_confirmed","message":"FastPay recovery confirmed certified payment","fee_charged":1,"fee_burned":1,"minimum_fee":0,"account_reserve":0,"state_expansion_fee":0}"#;
const PINNED_UNWRAP_RECOVERY: &str = r#"{"tx_id":"","accepted":true,"code":"fastpay_recovery_confirmed","message":"FastPay recovery confirmed certified payment","fee_charged":1,"fee_burned":1,"minimum_fee":0,"account_reserve":0,"state_expansion_fee":0}"#;
const PINNED_DIRECT_TRANSFER: &str = r#"{"tx_id":"","accepted":true,"code":"accepted","message":"confirmed direct account order","fee_charged":1,"fee_burned":1,"minimum_fee":0,"account_reserve":0,"state_expansion_fee":0}"#;

/// On the keyed root-key chain at `dir`, after one native wrap of 100: a
/// native transfer (fee 1) and an unwrap (fee 1), each revealed and confirmed
/// by ordered recovery on a copy of the ledger, and a direct transfer (fee 1)
/// applied by validator-0 and anchored by a committed transparent block.
fn exercise_receipt_pins(
    genesis: &Genesis,
    dir: &Path,
    wallet: &EverydayBackup,
    committee: &FastPayRecoveryCommitteeV1,
    keys: &ValidatorKeyFile,
) {
    let store = NodeStore::new(dir);
    let tip = store.read_chain_tip().unwrap().height;
    let ledger = store.read_ledger().unwrap();
    let key = wallet.restore().unwrap();
    let public = bytes_to_hex(&key.public_key);
    let input = ledger.owned_objects.iter().find(|o| o.asset == "PFT" && o.value == 100).unwrap();
    let input = OwnedObjectRef { id: input.id.clone(), version: input.version };
    let native = |value| OwnedOutputSpec { owner_pubkey_hex: public.clone(), asset: "PFT".into(), value };
    let run = |state: &mut LedgerState, tx: &FastLanePrimaryTransactionV1, h: u64| {
        let receipt = crate::execution_actions::execute_fastlane_primary_for_chain(genesis, state, tx, h);
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(receipt.tx_id, bytes_to_hex(&tx.tx_id().unwrap().0));
        receipt
    };

    let (signed, cert) = certified_transfer(
        committee, keys, &key, vec![input.clone()], vec![native(99)], 1, 60, (tip, tip, tip + 2),
    );
    let mut native_ledger = ledger.clone();
    run(&mut native_ledger, &recovery_reveal(cert), tip + 1);
    let decision = recovery_decision(FastPaySignedOrderV1::Transfer(signed), tip + 2);
    let receipt = run(&mut native_ledger, &decision, tip + 2);
    assert_eq!(receipt_without_id(receipt), PINNED_NATIVE_RECOVERY);

    let mut order = OwnedUnwrapOrderV3 {
        domain: committee.certificate_domain(),
        recovery: FastPayOrderRecoveryV1 {
            owner_key_epoch: Some(1),
            schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
            committee_epoch: 1,
            lock_id: String::new(),
            valid_from_height: tip,
            expires_at_height: tip,
            recovery_closes_at_height: tip + 2,
        },
        inputs: vec![input.clone()],
        to_address: RootAddress([37; 32]).to_string(),
        asset: "PFT".into(),
        amount: 98,
        fee: 1,
        nonce: 62,
        memos: vec![],
    };
    order.recovery.lock_id = fastpay_unwrap_lock_id_v1(&order);
    let context = postfiat_execution::OWNED_UNWRAP_CONTEXT_V3;
    let bytes = postfiat_execution::owned_unwrap_v3_signing_bytes(&order);
    let signed = SignedOwnedUnwrapOrderV3 {
        order: order.clone(),
        owner_pubkey_hex: public.clone(),
        owner_signature_hex: bytes_to_hex(
            &signature::sign(EVERYDAY, &key.private_key, &everyday_lane_context(context, 1), &bytes)
                .unwrap(),
        ),
    };
    let mut cert = OwnedUnwrapCertificateV3 {
        order,
        owner_pubkey_hex: signed.owner_pubkey_hex.clone(),
        owner_signature_hex: signed.owner_signature_hex.clone(),
        votes: keys
            .validators
            .iter()
            .take(committee.quorum)
            .map(|v| OwnedUnwrapVote {
                validator_id: v.node_id.clone(),
                signature_hex: bytes_to_hex(
                    &signature::sign(
                        signature::SignatureScheme::from_algorithm_id(&v.algorithm_id).unwrap(),
                        &hex_to_bytes(&v.private_key_hex).unwrap(),
                        context,
                        &bytes,
                    )
                    .unwrap(),
                ),
            })
            .collect(),
    };
    cert.canonicalize_votes();
    let mut unwrap_ledger = ledger.clone();
    let reveal = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayRecoveryReveal {
            certificate: FastPayCertificateV1::Unwrap(cert),
        },
    };
    run(&mut unwrap_ledger, &reveal, tip + 1);
    let decision = recovery_decision(FastPaySignedOrderV1::Unwrap(signed), tip + 2);
    let receipt = run(&mut unwrap_ledger, &decision, tip + 2);
    assert_eq!(receipt_without_id(receipt), PINNED_UNWRAP_RECOVERY);

    let (_, cert) = certified_transfer(
        committee, keys, &key, vec![input], vec![native(99)], 1, 61, (tip, tip + 1, tip + 3),
    );
    let digest = postfiat_execution::fastpay_transfer_order_digest_v3(&cert.order);
    owned_apply_v3_typed(NodeOptions { data_dir: dir.to_path_buf() }, cert, "validator-0").unwrap();
    let batch = postfiat_mempool_dag::build_transaction_batch(&mempool_batch_domain(genesis), vec![])
        .unwrap()
        .batch;
    let batch_file = dir.join("direct-transfer.batch.json");
    atomic_write(&batch_file, serde_json::to_vec(&batch).unwrap()).unwrap();
    let mut receipts = apply_batch(ApplyBatchOptions {
        data_dir: dir.to_path_buf(),
        certificate_file: Some(certify(dir, &batch_file, BATCH_KIND_TRANSPARENT)),
        batch_file,
    })
    .unwrap();
    assert_eq!(receipts.len(), 1, "{receipts:?}");
    let receipt = receipts.remove(0);
    assert_eq!(receipt.tx_id, digest);
    assert_eq!(receipt_without_id(receipt), PINNED_DIRECT_TRANSFER);
    verify_blocks(NodeOptions { data_dir: dir.to_path_buf() }).unwrap();
    crate::keyed_ledger::forget_test_parent(dir).unwrap();
}

#[allow(clippy::too_many_arguments)]
fn exercise_issued_owned_custody(
    genesis: &Genesis,
    domain: &Domain,
    root: &RootBackup,
    wallet: &EverydayBackup,
    base: &LedgerState,
    template: &FastLanePrimaryTransactionV1,
    committee: &FastPayRecoveryCommitteeV1,
    height: u64,
) {
    let mut ledger = base.clone();
    let holder = root.address.to_string();
    let issuer = RootAddress([9; 32]).to_string();
    let key = wallet.restore().unwrap();
    let public = bytes_to_hex(&key.public_key);
    let mut asset = AssetDefinition::new(&genesis.chain_id, &issuer, "WRP", 1, 0).unwrap();
    asset.max_supply = Some(100);
    let id = asset.asset_id.clone();
    ledger.asset_definitions.push(asset);
    let mut line = TrustLine::new(&holder, &issuer, &id, 100, 0).unwrap();
    line.balance = 100;
    ledger.trustlines.push(line);
    let deposit = |state: &mut LedgerState, asset: &str, amount: u64| {
        let mut tx = template.clone();
        let FastLanePrimaryOperationV1::OwnedDeposit { signed } = &mut tx.operation else {
            unreachable!()
        };
        signed.deposit.asset = asset.into();
        signed.deposit.amount_atoms = amount;
        signed.deposit.sequence = state.account(&holder).unwrap().sequence + 1;
        signed.signature = signature::sign(
            EVERYDAY,
            &key.private_key,
            &everyday_lane_context(OWNED_DEPOSIT_CONTEXT_V1, 1),
            &signed.deposit.signing_bytes().unwrap(),
        )
        .unwrap();
        crate::execution_actions::execute_fastlane_primary_for_chain(genesis, state, &tx, height)
    };
    let native = ledger.account(&holder).unwrap().balance;
    ledger
        .asset_definitions
        .last_mut()
        .unwrap()
        .clawback_enabled = true;
    let definition = ledger.asset_definitions.last_mut().unwrap();
    definition.requires_authorization = true;
    definition.freeze_enabled = true;
    ledger.trustlines.last_mut().unwrap().authorized = false;
    let before = ledger.clone();
    assert!(!deposit(&mut ledger, &id, 100).accepted);
    assert_eq!(ledger, before);
    ledger.trustlines.last_mut().unwrap().authorized = true;
    ledger.trustlines.last_mut().unwrap().frozen = true;
    let frozen = ledger.clone();
    assert!(!deposit(&mut ledger, &id, 100).accepted);
    assert_eq!(ledger, frozen);
    ledger.trustlines.last_mut().unwrap().frozen = false;
    let before = ledger.clone();
    assert!(!deposit(&mut ledger, &id, 101).accepted);
    assert_eq!(ledger, before);
    let receipt = deposit(&mut ledger, &id, 100);
    assert!(receipt.accepted, "{receipt:?}");
    assert_eq!(ledger.account(&holder).unwrap().balance, native - 1);
    assert!(deposit(&mut ledger, "PFT", 2).accepted);
    let issued = ledger.owned_objects[0].clone();
    let fee = ledger.owned_objects[1].clone();
    let input = |object: &OwnedObject| OwnedObjectRef {
        id: object.id.clone(),
        version: object.version,
    };
    let output = |asset: &str, value| OwnedOutputSpec {
        owner_pubkey_hex: public.clone(),
        asset: asset.into(),
        value,
    };
    let mut order = OwnedTransferOrder {
        domain: committee.certificate_domain(),
        inputs: vec![input(&issued), input(&fee)],
        outputs: vec![output(&id, 80), output(&id, 20), output("PFT", 1)],
        fee: 1,
        nonce: 33,
        memos: vec![],
    };
    {
        // Two processes on one data directory hold these objects in different orders.
        let mut padded = ledger.clone();
        let copy = |object: &OwnedObject, id: u8, value: u64| OwnedObject {
            id: format!("{id:02x}").repeat(32),
            value,
            ..object.clone()
        };
        // The issued supply stays 100: the first object is split in two.
        padded.owned_objects[0].value = 60;
        let (issued_2, fee_2) = (copy(&issued, 0xa2, 40), copy(&fee, 0xa4, 1));
        let transfer = OwnedTransferOrder {
            outputs: vec![output(&id, 50), output(&id, 10), output("PFT", 1)],
            ..order.clone()
        };
        for object in [copy(&fee, 0xa1, 7), issued_2.clone(), copy(&fee, 0xa3, 7), fee_2.clone()] {
            padded.owned_objects.push(object);
        }
        let unwrap = OwnedUnwrapOrder {
            domain: committee.certificate_domain(),
            inputs: vec![input(&issued_2), input(&fee_2)],
            to_address: holder.clone(),
            amount: 25,
            asset: id.clone(),
            fee: 1,
            nonce: 35,
            memos: vec![],
        };
        crate::fastpay_recovery_node::assert_issued_rollback_accepts_another_object_order(
            &padded, &transfer, &unwrap, &public, height,
        );
    }
    let before = ledger.clone();
    order.outputs[0].value -= 1;
    assert!(
        postfiat_execution::apply_fastpay_transfer_outputs_at_height(
            &mut ledger,
            &order,
            &public,
            false,
            false,
            Some(height)
        )
        .is_err()
    );
    assert_eq!(ledger, before);
    order.outputs[0].value += 1;
    for (authorized, frozen) in [(false, false), (true, true)] {
        let line = ledger.trustlines.last_mut().unwrap();
        line.authorized = authorized;
        line.frozen = frozen;
        let before = ledger.clone();
        assert!(postfiat_execution::apply_fastpay_transfer_outputs_at_height(
            &mut ledger, &order, &public, false, false, Some(height)
        ).is_err());
        assert_eq!(ledger, before);
    }
    let line = ledger.trustlines.last_mut().unwrap();
    line.authorized = true;
    line.frozen = false;
    let transfer = postfiat_execution::apply_fastpay_transfer_outputs_at_height(
        &mut ledger,
        &order,
        &public,
        false,
        false,
        Some(height),
    )
    .unwrap();
    assert_eq!(
        postfiat_execution::issued_asset_supply(&ledger, &id).unwrap(),
        100
    );
    let mut unwrap = OwnedUnwrapOrder {
        domain: committee.certificate_domain(),
        inputs: vec![input(&transfer.created[0])],
        to_address: holder.clone(),
        amount: 45,
        asset: id.clone(),
        fee: 1,
        nonce: 34,
        memos: vec![],
    };
    let before = ledger.clone();
    assert!(postfiat_execution::apply_fastpay_unwrap_outputs_at_height(
        &mut ledger,
        &unwrap,
        &public,
        false,
        false,
        Some(height)
    )
    .is_err());
    assert_eq!(ledger, before);
    unwrap.inputs.push(input(&transfer.created[2]));
    let unwrap_result = postfiat_execution::apply_fastpay_unwrap_outputs_at_height(
        &mut ledger,
        &unwrap,
        &public,
        false,
        false,
        Some(height),
    )
    .unwrap();
    let change = unwrap_result.change_object.unwrap();
    assert_eq!(change.value, 35);
    assert_eq!(change.asset, id);
    assert_eq!(
        ledger
            .trustline_for_account_asset(&holder, &id)
            .unwrap()
            .balance,
        45
    );
    assert_eq!(ledger.account(&holder).unwrap().balance, native - 4);
    assert_eq!(
        postfiat_execution::issued_asset_supply(&ledger, &id).unwrap(),
        100
    );
    ledger.everyday_retirement_height = Some(height);
    let terms = RecoverOwnedObject {
        account: holder.clone(),
        epoch: 1,
        input: input(&change),
        asset: id.clone(),
        amount: 35,
        rebind_descriptor: None,
    };
    let sequence = ledger
        .account(&holder)
        .unwrap()
        .root_authority
        .as_ref()
        .unwrap()
        .root_sequence()
        + 1;
    let signed =
        postfiat_rpc_sdk::root_accounts::sign_owned_recovery(root, domain, terms, sequence, 2000)
            .unwrap();
    let tx = serde_json::from_slice(&signed).unwrap();
    let rules =
        postfiat_execution::AssetExecutionCompatibility::strict().with_account_profile(genesis);
    let result = postfiat_execution::execute_asset_transaction_with_compatibility(
        genesis,
        &mut ledger,
        &tx,
        height,
        rules,
    );
    assert!(result.accepted, "{result:?}");
    assert_eq!(
        ledger
            .trustline_for_account_asset(&holder, &id)
            .unwrap()
            .balance,
        80
    );
    assert_eq!(ledger.account(&holder).unwrap().balance, native - 2004);
    assert_eq!(
        postfiat_execution::issued_asset_supply(&ledger, &id).unwrap(),
        100
    );
    let settled = ledger.clone();
    assert!(
        !postfiat_execution::execute_asset_transaction_with_compatibility(
            genesis,
            &mut ledger,
            &tx,
            height,
            rules
        )
        .accepted
    );
    assert_eq!(ledger, settled);
}

#[test]
fn hash_governance_schedules_and_cancels_exact_lane_controls() {
    use postfiat_execution::fastswap_control::execute_fastlane_control;
    use postfiat_rpc_sdk::root_accounts::GovernanceBackup;
    use postfiat_types::root_accounts::{
        account_policy_batch_id, GovernanceApproval, GovernanceRoster, LaneControlChange,
    };
    let governors = [
        GovernanceBackup::generate().unwrap(),
        GovernanceBackup::generate().unwrap(),
    ];
    let mut genesis = Genesis::new_with_validator_count("lane-account-control", 6);
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    genesis.account_governance = Some(GovernanceRoster {
        members: governors
            .iter()
            .enumerate()
            .map(|(i, key)| key.member(format!("governor-{i}")))
            .collect(),
        threshold: 2,
    });
    let _ = registrations::register(&mut genesis).unwrap();
    let domain = Domain {
        chain_hash: ChainHash::Sha3_384,
        chain_id: genesis.chain_id.clone(),
        genesis: hex_to_bytes(&genesis_hash(&genesis))
            .unwrap()
            .try_into()
            .unwrap(),
        protocol_version: genesis.protocol_version,
    };
    let keys: Vec<_> = (0..6)
        .map(|i| signature::keygen_from_seed(validator_profile::ACTIVE, &[57 + i; 32]).unwrap())
        .collect();
    let mut committee = FastSwapCommitteeV1 {
        domain: FastSwapCommitteeDomainV1 {
            chain: FastSwapChainDomainV1 {
                chain_id: domain.chain_id.clone(),
                genesis_hash: FastSwapOpaqueHashV1(domain.genesis),
                protocol_version: domain.protocol_version,
            },
            fastswap_schema_version: FASTSWAP_SCHEMA_VERSION_ML_DSA_87,
            committee_epoch: 1,
            committee_root: FastSwapCommitteeRootV1::ZERO,
            validator_count: 6,
            quorum: 5,
        },
        validators: keys
            .iter()
            .enumerate()
            .map(|(i, k)| FastSwapValidatorV1 {
                validator_id: format!("validator-{i}"),
                public_key: k.public_key.clone(),
            })
            .collect(),
    };
    committee.domain.committee_root = committee.computed_root().unwrap();
    let mut ledger = LedgerState::empty();
    ledger.everyday_key_owners = Some(Default::default());
    ledger.fastswap_committees.push(committee.clone());
    let mut governance = GovernanceState::new(6);
    let action = FastLaneControlActionV1::ActivateProtocol {
        activation_height: 12,
    };
    let reservation = LaneControlChange::Schedule {
        committee: committee.domain.clone(),
        action_digest: action.digest().unwrap(),
        effective_height: 8,
    };
    let signed_batch = |nonce, height, change: LaneControlChange| {
        let approval: GovernanceApproval = serde_json::from_value(serde_json::json!({
            "nonce":nonce,"inclusion_height":height,"lane_control":change
        }))
        .unwrap();
        let id = account_policy_batch_id(domain.chain_hash, &domain.genesis, &approval).unwrap();
        let mut batch = GovernanceActionBatch::new(id, vec![]);
        batch.root_approval = Some(approval);
        for (i, signer) in governors.iter().enumerate() {
            signer
                .approve(&domain, &mut batch, &format!("governor-{i}"), i as u16)
                .unwrap();
        }
        batch
    };
    let apply =
        |gov: &mut GovernanceState, state: &mut LedgerState, batch: &GovernanceActionBatch, h| {
            crate::execution_actions::execute_governance_batch_with_replay(
                gov,
                Some(state),
                Some(&genesis),
                batch,
                h,
                false,
                &[],
                None,
            )
        };
    let cert = |action: FastLaneControlActionV1| {
        let digest = action.digest().unwrap();
        let votes = keys
            .iter()
            .take(5)
            .enumerate()
            .map(|(i, key)| {
                let mut vote = FastLaneControlVoteV1 {
                    committee: committee.domain.clone(),
                    action_digest: digest,
                    validator_id: format!("validator-{i}"),
                    signature: vec![],
                };
                vote.signature = signature::sign(
                    validator_profile::ACTIVE,
                    &key.private_key,
                    FASTLANE_CONTROL_CONTEXT_V1,
                    &vote.signing_bytes().unwrap(),
                )
                .unwrap();
                vote
            })
            .collect();
        FastLaneControlCertificateV1 { action, votes }
    };
    let temp = unique_test_dir("scheduled-lane-admission");
    let template = temp.join("genesis");
    fs::create_dir_all(&temp).unwrap();
    init_with_genesis_and_faucet(
        template.clone(),
        "validator-0".into(),
        genesis.clone(),
        GenesisFaucetKeyTarget::WriteOutsideDataDir(temp.join("faucet.json")),
    )
    .unwrap();
    let cases = std::cell::Cell::new(0);
    let check_primary = |state: &LedgerState, operation: FastLanePrimaryOperationV1,
                           height: u64, expected: bool| {
        let case = cases.get() + 1;
        cases.set(case);
        let dir = temp.join(format!("case-{case}"));
        copy_fastpay_node_dir(&template, &dir);
        let store = NodeStore::new(&dir);
        store.write_ledger(state).unwrap();
        let mut tip = store.read_chain_tip().unwrap();
        tip.height = height - 1;
        store.write_chain_tip(&tip).unwrap();
        let transaction = FastLanePrimaryTransactionV1 {
            operation,
        };
        let result = admit_fastlane_primary_to_mempool(&dir, transaction.clone());
        assert_eq!(result.is_ok(), expected, "lane admission at {height}: {result:?}");
        let mempool = store.read_mempool().unwrap();
        assert_eq!(mempool.pending_fastlane_primary.len(), usize::from(expected));
        if expected {
            assert_eq!(mempool.pending_fastlane_primary[0].transaction, transaction);
        }
        assert_eq!(&store.read_ledger().unwrap(), state);
        let mut applied = state.clone();
        let receipt = crate::execution_actions::execute_fastlane_primary_for_chain_with_compatibility(
            &genesis, &mut applied, &transaction, height,
            postfiat_execution::AssetExecutionCompatibility::strict(),
        );
        assert_eq!(receipt.accepted, expected, "{receipt:?}");
        assert_eq!((receipt.fee_charged, receipt.fee_burned), (0, 0));
        if expected {
            assert_eq!(applied.accounts, state.accounts);
            if matches!(transaction.operation, FastLanePrimaryOperationV1::Control { .. }) {
                assert!(applied.scheduled_lane_control.is_none());
            }
        } else {
            assert_eq!(&applied, state);
        }
    };
    let check_admission = |state: &LedgerState, certificate: &FastLaneControlCertificateV1,
                           height: u64, expected: bool| {
        check_primary(state, FastLanePrimaryOperationV1::Control { submission_fee: None, certificate: certificate.clone() }, height, expected);
    };
    let certificate = cert(action);
    let batch = signed_batch(1, 2, reservation.clone());
    let initial = (governance.clone(), ledger.clone());
    let mut one = batch.clone();
    one.root_approval.as_mut().unwrap().witnesses.pop();
    assert!(!apply(&mut governance, &mut ledger, &one, 2)[0].accepted);
    assert_eq!((&governance, &ledger), (&initial.0, &initial.1));
    check_admission(&ledger, &certificate, 8, false);
    assert!(execute_fastlane_control(&mut ledger, &certificate, 8).is_err());
    assert_eq!(ledger, initial.1);
    assert!(apply(&mut governance, &mut ledger, &batch, 2)[0].accepted);
    let pending = (governance.clone(), ledger.clone());
    assert!(execute_fastlane_control(&mut ledger, &certificate, 7).is_err());
    assert!(execute_fastlane_control(
        &mut ledger,
        &cert(FastLaneControlActionV1::ActivateProtocol {
            activation_height: 13
        }),
        8
    )
    .is_err());
    assert!(!apply(&mut governance, &mut ledger, &batch, 2)[0].accepted);
    assert!(
        !apply(
            &mut governance,
            &mut ledger,
            &signed_batch(2, 3, reservation.clone()),
            3
        )[0]
        .accepted
    );
    assert!(
        !apply(
            &mut governance,
            &mut ledger,
            &signed_batch(2, 3, LaneControlChange::Cancel { scheduled_nonce: 2 }),
            3
        )[0]
        .accepted
    );
    assert_eq!((&governance, &ledger), (&pending.0, &pending.1));
    assert!(
        apply(
            &mut governance,
            &mut ledger,
            &signed_batch(2, 3, LaneControlChange::Cancel { scheduled_nonce: 1 }),
            3
        )[0]
        .accepted
    );
    assert!(execute_fastlane_control(&mut ledger, &certificate, 8).is_err());
    assert!(
        apply(
            &mut governance,
            &mut ledger,
            &signed_batch(3, 4, reservation),
            4
        )[0]
        .accepted
    );
    let mut short = certificate.clone();
    short.votes.pop();
    let pending = ledger.clone();
    assert!(execute_fastlane_control(&mut ledger, &short, 8).is_err());
    assert_eq!(ledger, pending);
    check_admission(&ledger, &short, 8, false);
    check_admission(&ledger, &certificate, 8, true);
    execute_fastlane_control(&mut ledger, &certificate, 8).unwrap();
    assert_eq!(ledger.fastswap_activation_height, Some(12));
    assert!(ledger.scheduled_lane_control.is_none());
    let settled = ledger.clone();
    assert!(execute_fastlane_control(&mut ledger, &certificate, 8).is_err());
    assert_eq!(ledger, settled);

    // After activation, exercise each administrative action with its normal lane preconditions.
    let execute_scheduled = |governance: &mut GovernanceState,
                             ledger: &mut LedgerState,
                             action: FastLaneControlActionV1,
                             nonce,
                             inclusion: u64| {
        let height = inclusion + 1;
        let reservation = LaneControlChange::Schedule {
            committee: committee.domain.clone(),
            action_digest: action.digest().unwrap(),
            effective_height: height,
        };
        let certificate = cert(action);
        let before = ledger.clone();
        check_admission(ledger, &certificate, height, false);
        assert!(execute_fastlane_control(ledger, &certificate, height).is_err());
        assert_eq!(*ledger, before);
        let batch = signed_batch(nonce, inclusion, reservation);
        let receipts = apply(governance, ledger, &batch, inclusion);
        assert!(receipts[0].accepted, "{receipts:?}");
        let mut short = certificate.clone();
        short.votes.pop();
        let pending = ledger.clone();
        assert!(execute_fastlane_control(ledger, &short, height).is_err());
        assert_eq!(*ledger, pending);
        check_admission(ledger, &short, height, false);
        check_admission(ledger, &certificate, height, true);
        execute_fastlane_control(ledger, &certificate, height).unwrap();
        assert!(ledger.scheduled_lane_control.is_none());
    };
    let mut rules = Vec::new();
    for code in ["ONE", "TWO"] {
        let definition = AssetDefinition::new(&genesis.chain_id, "issuer", code, 1, 6).unwrap();
        let rule = FastAssetRuleV1 {
            asset_id: FastAssetIdV1(
                hex_to_bytes(&definition.asset_id)
                    .unwrap()
                    .try_into()
                    .unwrap(),
            ),
            asset_definition_hash: postfiat_execution::fastswap_bridge::asset_definition_hash(
                &definition,
            )
            .unwrap(),
            issuer_address: definition.issuer.clone(),
            issuer_control_pubkey: keys[0].public_key.clone(),
            requires_authorization: false,
            freeze_enabled: false,
            clawback_enabled: false,
            fast_lane_enabled: true,
            valid_from_height: 1,
            valid_through_height: 100,
        };
        ledger.asset_definitions.push(definition);
        postfiat_execution::fastswap_control::register_fastlane_asset_rule(
            &mut ledger,
            rule.clone(),
        )
        .unwrap();
        rules.push(rule);
    }
    rules.sort_by_key(|rule| rule.asset_id);
    let mut policy = FastSwapPolicySnapshotV1 {
        domain: committee.domain.chain.clone(),
        policy_epoch: 1,
        policy_hash: FastSwapPolicyHashV1::ZERO,
        pair_asset_0: rules[0].asset_id,
        pair_asset_1: rules[1].asset_id,
        asset_rule_hash_0: rules[0].rule_hash().unwrap(),
        asset_rule_hash_1: rules[1].rule_hash().unwrap(),
        price_numerator: u128::from(u64::MAX) + 1,
        price_denominator: u128::MAX,
        rounding: FastSwapQuoteRoundingV1::Exact,
        nav_epoch: 1,
        market_envelope_hash: FastSwapMarketEnvelopeHashV1([21; 48]),
        valid_from_height: 12,
        valid_through_height: 100,
        fee_schedule_hash: FastSwapOpaqueHashV1([22; 48]),
        max_inputs_per_party: 1,
        max_outputs: 2,
        paused: false,
    };
    policy.policy_hash = policy.computed_hash().unwrap();
    execute_scheduled(
        &mut governance,
        &mut ledger,
        FastLaneControlActionV1::RegisterPolicy {
            policy: policy.clone(),
        },
        4,
        11,
    );
    assert_eq!(ledger.fastswap_policy_snapshots, vec![policy.clone()]);
    let fence = FastLanePrepareFenceV1 {
        committee_epoch: 1,
        policy_epoch: 1,
        finalized_primary_height: 14,
    };
    execute_scheduled(
        &mut governance,
        &mut ledger,
        FastLaneControlActionV1::StopPrepare {
            fence: fence.clone(),
        },
        5,
        13,
    );
    assert_eq!(ledger.fast_lane_prepare_fences, vec![fence.clone()]);

    let mut lane = FastLaneStateV1::empty(committee.domain.clone());
    lane.policy_snapshots.insert(policy.policy_hash, policy);
    lane.prepare_fences.insert(fence.policy_epoch, fence);
    let checkpoint =
        postfiat_execution::fastswap_checkpoint::build_fastlane_checkpoint(&lane, &ledger, None, 1)
            .unwrap();
    let votes = keys
        .iter()
        .take(5)
        .enumerate()
        .map(|(i, key)| {
            let mut vote = FastLaneCheckpointVoteV1 {
                checkpoint: checkpoint.clone(),
                validator_id: format!("validator-{i}"),
                signature: vec![],
            };
            vote.signature = signature::sign(
                validator_profile::ACTIVE,
                &key.private_key,
                FASTLANE_CHECKPOINT_CONTEXT_V1,
                &vote.signing_bytes().unwrap(),
            )
            .unwrap();
            vote
        })
        .collect();
    let final_checkpoint = FastLaneCheckpointCertificateV1 { votes };
    let mut short_checkpoint = final_checkpoint.clone();
    short_checkpoint.votes.pop();
    check_primary(&ledger, FastLanePrimaryOperationV1::AnchorCheckpoint { submission_fee: None, certificate: short_checkpoint }, 15, false);
    check_primary(&ledger, FastLanePrimaryOperationV1::AnchorCheckpoint { submission_fee: None, certificate: final_checkpoint.clone() }, 15, true);
    postfiat_execution::fastswap_checkpoint::anchor_fastlane_checkpoint(
        &mut ledger,
        &final_checkpoint,
    )
    .unwrap();
    let mut successor = committee.clone();
    successor.domain.committee_epoch = 2;
    successor.domain.committee_root = successor.computed_root().unwrap();
    execute_scheduled(
        &mut governance,
        &mut ledger,
        FastLaneControlActionV1::ActivateCommittee {
            committee: successor.clone(),
            final_checkpoint,
        },
        6,
        15,
    );
    assert_eq!(ledger.fastswap_committees.last(), Some(&successor));
    assert_eq!(cases.get(), 14);
    fs::remove_dir_all(temp).unwrap();
}

#[test]
fn signer_readiness_uses_the_next_profile_epoch() {
    use crate::validator_signer::{
        validator_signer_holds_registered_key, validator_signer_key_matches_registry,
        ValidatorPublicKey, ValidatorSignerDescription,
    };
    use validator_profile::{Change, ValidatorChange, ACTIVE};
    let dir = unique_test_dir("signer-next-profile-epoch");
    fs::create_dir_all(&dir).unwrap();
    let store = NodeStore::new(&dir);
    let mut genesis = Genesis::new_with_validator_count("socket-effective-height", 4);
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    let (_, keys) = registrations::register(&mut genesis).unwrap();
    store.write_genesis(&genesis).unwrap();
    let id = "validator-0";
    let old = &keys[0].0;
    let new = signature::keygen(ACTIVE).unwrap();
    let describe = |key: &signature::SignatureKeyPair| {
        let public = ValidatorPublicKey {
            node_id: id.into(),
            algorithm_id: key.scheme.algorithm_id().into(),
            public_key_hex: bytes_to_hex(&key.public_key),
        };
        ValidatorSignerDescription {
            uid: 0,
            pid: 1,
            durable_double_sign_protection: true,
            fastpay_entries: 0,
            highest_signed_height: None,
            link_keys: vec![],
            committee_keys: vec![],
            vote_keys: vec![public.clone()],
            proposal_keys: vec![public],
        }
    };
    let mut history = genesis.initial_governance();
    let registry = crate::consensus_artifacts::vote_registry_at(
        &genesis,
        &history,
        &ValidatorRegistry { validators: vec![] },
        1,
    )
    .unwrap()
    .1;
    fs::write(
        dir.join(VALIDATOR_REGISTRY_FILE),
        serde_json::to_vec(&registry).unwrap(),
    )
    .unwrap();
    store
        .write_chain_tip(&ChainTipState {
            schema: CHAIN_TIP_SCHEMA.into(),
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash(&genesis),
            protocol_version: genesis.protocol_version,
            height: 1,
            block_hash: "1".repeat(96),
            state_root: "2".repeat(96),
            ordered_batch_count: 1,
            receipt_count: 0,
            history_base_height: 0,
        })
        .unwrap();
    for (change, current) in [
        (
            Change::Rotate {
                validator_id: id.into(),
                new_vote_key: bytes_to_hex(&new.public_key),
            },
            &new,
        ),
        (
            Change::Retire {
                readiness_digest: String::new(),
                cancel_rotation_nonce: None,
            },
            &keys[0].1,
        ),
    ] {
        history.validator_changes = vec![ValidatorChange {
            nonce: 1,
            first_effective: 2,
            previous_roster: String::new(),
            change,
            replacement_proof: None,
            fallback_approval: None,
            governance: vec![],
        }];
        store.write_governance(&history).unwrap();
        validator_signer_holds_registered_key(&describe(current), &dir, id).unwrap();
        assert!(validator_signer_key_matches_registry(&describe(current), &dir, id).unwrap());
        assert!(!validator_signer_key_matches_registry(&describe(old), &dir, id).unwrap());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn persisted_profile_checkpoint_checks_each_header_commitment() {
    let parent = unique_test_dir("persisted-profile-checkpoint");
    fs::create_dir_all(&parent).unwrap();
    let dir = parent.join("node");
    let backup = parent.join("test-faucet.json");
    let mut genesis = Genesis::new("persisted-profile-checkpoint");
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    let (_, members) = registrations::register(&mut genesis).unwrap();
    init_with_genesis_and_faucet(
        dir.clone(),
        "validator-0".into(),
        genesis.clone(),
        GenesisFaucetKeyTarget::WriteOutsideDataDir(backup.clone()),
    )
    .unwrap();
    let key = &members[0].0;
    write_validator_key_file(
        &dir.join(VALIDATOR_KEYS_FILE),
        &ValidatorKeyFile {
            validators: vec![ValidatorKeyRecord {
                node_id: "validator-0".into(),
                algorithm_id: key.scheme.algorithm_id().into(),
                public_key_hex: bytes_to_hex(&key.public_key),
                private_key_hex: bytes_to_hex(&key.private_key),
            }],
        },
    )
    .unwrap();
    let domain = Domain {
        chain_hash: ChainHash::Sha3_384,
        chain_id: genesis.chain_id.clone(),
        genesis: hex_to_bytes(&genesis_hash(&genesis))
            .unwrap()
            .try_into()
            .unwrap(),
        protocol_version: genesis.protocol_version,
    };
    let root: RootBackup = serde_json::from_slice(&fs::read(backup).unwrap()).unwrap();
    let appointment = EverydayBackup::generate()
        .unwrap()
        .consent(&domain, root.address, 0)
        .unwrap();
    let tx = sign_control(&root, &domain, Operation::Appoint(appointment), 1, 0, 1500).unwrap();
    commit_control(&dir, std::str::from_utf8(&tx).unwrap());
    let verify = || {
        verify_finalized_checkpoint(NodeOptions {
            data_dir: dir.clone(),
        })
    };
    assert_eq!(verify().unwrap().checkpoint_height, 1);
    let store = NodeStore::new(&dir);
    let original = store.read_blocks().unwrap();
    assert_eq!(original.blocks.len(), 1);
    assert!(original.blocks[0].header.consensus_v2_commit.is_some());
    for field in [
        "pftl_uniswap_receipt_root",
        "external_lane_export_root",
        "block_time_ms",
        "late_votes",
    ] {
        let mut damaged = original.clone();
        let header = &mut damaged.blocks[0].header;
        match field {
            "pftl_uniswap_receipt_root" => header.pftl_uniswap_receipt_root = Some("a".repeat(96)),
            "external_lane_export_root" => header.external_lane_export_root = Some("b".repeat(96)),
            "block_time_ms" => header.block_time_ms = Some(header.block_time_ms.unwrap_or(0) + 1),
            "late_votes" => header.late_votes.push(LateBlockVote {
                block_height: 1,
                block_id: header.block_hash.clone(),
                validator: "validator-0".into(),
                algorithm_id: key.scheme.algorithm_id().into(),
                signature_hex: String::new(),
            }),
            _ => unreachable!(),
        }
        store.write_blocks(&damaged).unwrap();
        assert_eq!(
            store.read_blocks().unwrap().blocks[0]
                .header
                .consensus_v2_commit,
            original.blocks[0].header.consensus_v2_commit
        );
        let error = verify().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(
            error
                .to_string()
                .contains("checkpoint header commitment mismatch"),
            "{field}: {error}"
        );
    }
    store.write_blocks(&original).unwrap();
    assert!(verify().unwrap().verified);
    fs::remove_dir_all(parent).unwrap();
}

#[test]
fn issued_asset_owned_deposit_mempool_admission_checks_trustline_not_pft_principal() {
    let parent = unique_test_dir("issued-owned-deposit-mempool");
    fs::create_dir_all(&parent).unwrap();
    let dir = parent.join("node");
    let backup = parent.join("test-faucet.json");
    let mut genesis = Genesis::new("issued-owned-deposit-mempool");
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    let (_, members) = registrations::register(&mut genesis).unwrap();
    init_with_genesis_and_faucet(
        dir.clone(),
        "validator-0".into(),
        genesis.clone(),
        GenesisFaucetKeyTarget::WriteOutsideDataDir(backup.clone()),
    )
    .unwrap();
    let key = &members[0].0;
    write_validator_key_file(
        &dir.join(VALIDATOR_KEYS_FILE),
        &ValidatorKeyFile {
            validators: vec![ValidatorKeyRecord {
                node_id: "validator-0".into(),
                algorithm_id: key.scheme.algorithm_id().into(),
                public_key_hex: bytes_to_hex(&key.public_key),
                private_key_hex: bytes_to_hex(&key.private_key),
            }],
        },
    )
    .unwrap();
    let domain = Domain {
        chain_hash: ChainHash::Sha3_384,
        chain_id: genesis.chain_id.clone(),
        genesis: hex_to_bytes(&genesis_hash(&genesis))
            .unwrap()
            .try_into()
            .unwrap(),
        protocol_version: genesis.protocol_version,
    };
    let root: RootBackup = serde_json::from_slice(&fs::read(backup).unwrap()).unwrap();
    let wallet = EverydayBackup::generate().unwrap();
    let appointment = wallet.consent(&domain, root.address, 0).unwrap();
    let tx = sign_control(&root, &domain, Operation::Appoint(appointment), 1, 0, 1500).unwrap();
    commit_control(&dir, std::str::from_utf8(&tx).unwrap());

    let store = NodeStore::new(&dir);
    let mut ledger = store.read_ledger().unwrap();
    let holder = root.address.to_string();
    let issuer = RootAddress([9; 32]).to_string();
    let asset = AssetDefinition::new(&genesis.chain_id, &issuer, "WRP", 1, 0).unwrap();
    let asset_id = asset.asset_id.clone();
    ledger.asset_definitions.push(asset);
    let mut line = TrustLine::new(&holder, &issuer, &asset_id, 100_000, 0).unwrap();
    line.balance = 100_000;
    ledger.trustlines.push(line);

    let fee_pft = 500u64;
    let reserve = postfiat_execution::ACCOUNT_RESERVE;
    ledger.account_mut(&holder).unwrap().balance = reserve + fee_pft;
    store.write_ledger(&ledger).unwrap();

    let everyday = wallet.restore().unwrap();
    let genesis_bytes: [u8; 48] = hex_to_bytes(&genesis_hash(&genesis))
        .unwrap()
        .try_into()
        .unwrap();
    let make_deposit = |amount_atoms: u64, seq: u64, nonce_byte: u8| {
        let deposit = OwnedDepositV1 {
            everyday_intent: None,
            domain: FastSwapChainDomainV1 {
                chain_id: genesis.chain_id.clone(),
                genesis_hash: FastSwapOpaqueHashV1(genesis_bytes),
                protocol_version: genesis.protocol_version,
            },
            source_address: holder.clone(),
            source_pubkey: everyday.public_key.clone(),
            sequence: seq,
            asset: asset_id.clone(),
            amount_atoms,
            fee_pft,
            destination_owner_pubkey: everyday.public_key.clone(),
            valid_through_height: 100,
            nonce: [nonce_byte; 32],
        };
        let sig = signature::sign(
            EVERYDAY,
            &everyday.private_key,
            &everyday_lane_context(OWNED_DEPOSIT_CONTEXT_V1, 1),
            &deposit.signing_bytes().unwrap(),
        )
        .unwrap();
        let signed = SignedOwnedDepositV1 {
            deposit,
            algorithm_id: EVERYDAY.algorithm_id().into(),
            signature: sig,
        };
        FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::OwnedDeposit { signed },
        }
    };

    // Modest PFT balance (reserve + fee_pft << 100_000 principal) must admit funded issued wrap.
    let valid = make_deposit(100_000, 1, 1);
    let admitted = admit_fastlane_primary_to_mempool(&dir, valid.clone()).unwrap();
    assert_eq!(admitted.transaction, valid);

    // Clear mempool before negative checks.
    let mut mempool = store.read_mempool().unwrap();
    mempool.pending_fastlane_primary.clear();
    store.write_mempool(&mempool).unwrap();

    // Principal above trustline balance must be refused.
    let over_trustline = make_deposit(100_001, 1, 2);
    assert!(admit_fastlane_primary_to_mempool(&dir, over_trustline).is_err());

    // PFT balance below reserve + fee_pft must be refused.
    let mut low_pft = ledger.clone();
    low_pft.account_mut(&holder).unwrap().balance = reserve + fee_pft - 1;
    store.write_ledger(&low_pft).unwrap();
    assert!(admit_fastlane_primary_to_mempool(&dir, valid.clone()).is_err());

    // Execution of the admitted wrap leaves PFT at ACCOUNT_RESERVE and debits the trustline.
    let mut executed = ledger.clone();
    let receipt =
        crate::execution_actions::execute_fastlane_primary_for_chain(&genesis, &mut executed, &valid, 2);
    assert!(receipt.accepted, "{receipt:?}");
    assert_eq!(executed.account(&holder).unwrap().balance, reserve);
    assert_eq!(
        executed
            .trustline_for_account_asset(&holder, &asset_id)
            .unwrap()
            .balance,
        0
    );

    fs::remove_dir_all(parent).unwrap();
}

/// Governance replay with an external certificate reads its block file with
/// the profile limit only when the genesis sets the compact recovery
/// activation height, as the other replay callers do.
#[test]
fn governance_replay_block_file_limit_follows_the_compact_recovery_field() {
    for activation in [None, Some(10)] {
        let parent = unique_test_dir("governance-replay-block-limit");
        fs::create_dir_all(&parent).unwrap();
        let dir = parent.join("node");
        let mut genesis = Genesis::new("governance-replay-block-limit");
        genesis.root_account_hash = Some(ChainHash::Sha3_384);
        genesis.fastpay_compact_recovery_activation_height = activation;
        let (council, _) = registrations::register(&mut genesis).unwrap();
        init_with_genesis_and_faucet(
            dir.clone(),
            "validator-0".into(),
            genesis.clone(),
            GenesisFaucetKeyTarget::WriteOutsideDataDir(parent.join("faucet.json")),
        )
        .unwrap();
        write_validator_registry_file(
            &dir.join(VALIDATOR_REGISTRY_FILE),
            &ValidatorRegistry { validators: vec![] },
        )
        .unwrap();
        use postfiat_types::validator_profile::{
            roster_digest, Approval, Change, ValidatorChange, EMERGENCY, GOVERNANCE_CONTEXT,
        };
        let hash = genesis_hash(&genesis);
        let epoch = genesis
            .validator_profile
            .as_ref()
            .unwrap()
            .epoch_at(&[], 1)
            .unwrap();
        let mut retire = ValidatorChange {
            nonce: 1,
            first_effective: 2,
            previous_roster: bytes_to_hex(&epoch.digest(ChainHash::Sha3_384).unwrap()),
            change: Change::Retire {
                readiness_digest: bytes_to_hex(
                    &roster_digest(ChainHash::Sha3_384, EMERGENCY, &epoch.members).unwrap(),
                ),
                cancel_rotation_nonce: None,
            },
            replacement_proof: None,
            fallback_approval: None,
            governance: vec![],
        };
        retire.governance.push(Approval {
            position: 0,
            signature: bytes_to_hex(
                &signature::sign(
                    EMERGENCY,
                    &council.private_key,
                    GOVERNANCE_CONTEXT,
                    &retire.approval_message(&hash, "council-0").unwrap(),
                )
                .unwrap(),
            ),
        });
        let mut batch = GovernanceActionBatch::new("", vec![]);
        batch.validator_change = Some(retire);
        batch.batch_id = validator_change_batch_id(&genesis, &batch).unwrap();
        let batch_file = parent.join("batch.json");
        fs::write(&batch_file, serde_json::to_vec(&batch).unwrap()).unwrap();
        let certificate = BlockCertificate {
            validators: vec![],
            quorum: 1,
            registry_root: String::new(),
            votes: CertificateVotes::Precommit {
                precommit: PrecommitReference {
                    certificate_id: "c".into(),
                    signer_positions: vec![0],
                },
            },
        };
        let certificate_file = parent.join("certificate.json");
        let file = serde_json::json!({
            "schema": "postfiat-block-certificate-v1",
            "chain_id": genesis.chain_id,
            "genesis_hash": "00",
            "protocol_version": genesis.protocol_version,
            "block_height": 1,
            "certificate_id": "c",
            "certificate": certificate,
        });
        fs::write(&certificate_file, serde_json::to_vec(&file).unwrap()).unwrap();
        let block = serde_json::json!({
            "header": {
                "height": 1,
                "parent_hash": "00",
                "proposer": "validator-0",
                "batch_kind": "governance",
                "batch_id": batch.batch_id,
                "state_root": "00",
                "receipt_count": 0,
                "certificate_id": "c",
                "certificate": certificate,
                "block_hash": "00",
            },
            "receipt_ids": vec!["ab".repeat(48); 9 * 1024 * 1024 / 96],
        });
        let block_file = parent.join("block.json");
        fs::write(&block_file, serde_json::to_vec(&block).unwrap()).unwrap();
        assert!(fs::metadata(&block_file).unwrap().len() > 8 * 1024 * 1024);
        let error = apply_governance_batch_with_replay(
            ApplyBatchOptions {
                data_dir: dir,
                batch_file,
                certificate_file: Some(certificate_file),
            },
            Some(block_file),
        )
        .expect_err("the fixture certificate is not valid")
        .to_string();
        let refused_for_size = error.contains("historical replay block record") && error.contains("exceeds");
        assert_eq!(refused_for_size, activation.is_none(), "{error}");
        fs::remove_dir_all(parent).unwrap();
    }
}

/// On a chain that can switch, a FastPay v2 frame whose chain tip cannot be
/// read is answered with the retryable status, not judged malformed.
#[test]
fn fastpay_v2_frame_without_a_readable_tip_gets_a_retryable_answer() {
    use crate::fastpay_rpc_v2::{FASTPAY_RPC_V2_VERSION, STATUS_TIP_UNAVAILABLE};
    let dir = unique_test_dir("fastpay-v2-tip-unavailable");
    fs::create_dir_all(&dir).unwrap();
    let mut genesis = Genesis::new("fastpay-v2-tip-unavailable");
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    genesis.fastpay_compact_recovery_activation_height = Some(5);
    registrations::register(&mut genesis).unwrap();
    NodeStore::new(&dir).write_genesis(&genesis).unwrap();
    let mut input = vec![FASTPAY_RPC_V2_VERSION];
    input.extend_from_slice(&4u32.to_be_bytes());
    input.extend_from_slice(&[0; 4]);
    let out = crate::fastpay_rpc_v2::tests::serve_frames_for_test(&dir, input);
    assert!(out.len() > 5, "a response frame is written");
    assert!(out[5..]
        .windows(2)
        .any(|w| w == [0x10, STATUS_TIP_UNAVAILABLE as u8]));
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("chain tip unavailable, retry"), "{text}");
    assert!(!text.contains("malformed"), "{text}");
    fs::remove_dir_all(dir).unwrap();
}

#[allow(dead_code)]
#[path = "../../tests/common/fastpay_root_fixture.rs"]
mod fastpay_root_fixture;

/// Block A-1 committed between an admission's height read and its ledger and
/// pending snapshot does not leave a text reveal pending for block A: the
/// admission refuses with a retryable conflict, and the retry reads A. On a
/// chain without the activation height the same interleaving admits, as main.
#[test]
fn admission_height_moves_with_its_snapshot() {
    admission_height_race(Some(8));
    admission_height_race(None);
}

fn admission_height_race(activation_height: Option<u64>) {
    use fastpay_root_fixture::*;
    let root = unique_test_dir("admission-height-snapshot");
    fs::create_dir_all(&root).unwrap();
    let activation = activation_height.unwrap_or(8);
    let members = make_committee_members(4);
    let (dir, genesis, _, faucet, key, _, inputs, receiver) =
        setup_seeded_root_chain_with(&root, "chain", 4, &members, 1, activation_height);
    let store = NodeStore::new(&dir);
    let keys: ValidatorKeyFile =
        serde_json::from_slice(&fs::read(dir.join(VALIDATOR_KEYS_FILE)).unwrap()).unwrap();
    let members = keys
        .validators
        .into_iter()
        .map(|v| {
            (
                v.node_id,
                signature::SignatureKeyPair {
                    scheme: EVERYDAY,
                    public_key: hex_to_bytes(&v.public_key_hex).unwrap(),
                    private_key: hex_to_bytes(&v.private_key_hex).unwrap().into(),
                },
            )
        })
        .collect::<Vec<_>>();
    let committee = build_committee(&genesis, &members, 1, 50);
    let mut ledger = store.read_ledger().unwrap();
    ledger.fastpay_recovery_committees = ledger_vec(vec![committee.clone()]);
    store.write_ledger(&ledger).unwrap();
    let reveal = build_signed_reveal(
        &key, &committee, &members, vec![inputs[0].clone()], &[], "PFT", vec![], 4, 6, 12,
        members.len(),
    );
    let commit_next = |dir: &Path| {
        let path = dir.join("race-batch.json");
        create_mempool_batch(MempoolBatchOptions {
            data_dir: dir.to_path_buf(),
            batch_file: path.clone(),
            max_transactions: 1,
        })
        .unwrap();
        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: dir.to_path_buf(),
            certificate_file: Some(batch_certificate(dir, &path)),
            batch_file: path,
        })
        .unwrap();
        assert!(receipts[0].accepted, "{receipts:?}");
    };
    submit_ordinary_transfer(&dir, &genesis, &faucet, &key, &receiver);
    commit_next(&dir);
    assert_eq!(store.read_chain_tip().unwrap().height + 1, activation - 1);
    submit_ordinary_transfer(&dir, &genesis, &faucet, &key, &receiver);
    let heights = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let (seen, commit_dir) = (heights.clone(), dir.clone());
    crate::mempool_proposals::ADMISSION_HEIGHT_READ.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move |height| {
            seen.borrow_mut().push(height);
            if seen.borrow().len() > 1 {
                return;
            }
            // Another thread commits block A-1 here.
            commit_next(&commit_dir);
        }));
    });
    let raced = admit_fastlane_primary_to_mempool(&dir, reveal.clone());
    if activation_height.is_none() {
        crate::mempool_proposals::ADMISSION_HEIGHT_READ.with(|hook| hook.borrow_mut().take());
        let admitted = raced.unwrap();
        assert_eq!(store.read_chain_tip().unwrap().height + 1, activation);
        let pending = store.read_mempool().unwrap().pending_fastlane_primary;
        assert_eq!(pending.len(), 1, "{}", admitted.tx_id);
        let _ = fs::remove_dir_all(&root);
        return;
    }
    assert!(raced.is_err(), "a text reveal admitted for block A: {:?}", raced.map(|e| e.tx_id));
    let raced = raced.unwrap_err();
    assert!(postfiat_storage::is_admission_version_conflict(&raced), "{raced}");
    assert_eq!(store.read_chain_tip().unwrap().height + 1, activation);
    let retried = admit_fastlane_primary_to_mempool(&dir, reveal).unwrap_err();
    assert_eq!(*heights.borrow(), vec![Some(activation - 1), Some(activation)]);
    assert!(retried.to_string().contains("must be compact"), "{retried}");
    assert!(store.read_mempool().unwrap().pending_fastlane_primary.is_empty());
    crate::mempool_proposals::ADMISSION_HEIGHT_READ.with(|hook| hook.borrow_mut().take());
    let _ = fs::remove_dir_all(&root);
}

/// On a genesis that cannot switch to compact filings the form check reads
/// no chain tip: an unreadable tip does not fail it, and a compact filing is
/// still refused.
#[test]
fn filing_form_check_reads_no_tip_on_a_chain_that_cannot_switch() {
    for root_account_hash in [None, Some(ChainHash::Sha3_384)] {
        let parent = unique_test_dir("form-check-no-tip");
        fs::create_dir_all(&parent).unwrap();
        let dir = parent.join("node");
        let mut genesis = Genesis::new("form-check-no-tip");
        genesis.root_account_hash = root_account_hash;
        if root_account_hash.is_some() {
            registrations::register(&mut genesis).unwrap();
        }
        init_with_genesis_and_faucet(
            dir.clone(),
            "validator-0".into(),
            genesis,
            GenesisFaucetKeyTarget::WriteOutsideDataDir(parent.join("faucet.json")),
        )
        .unwrap();
        fs::write(dir.join(postfiat_storage::CHAIN_TIP_FILE), b"not a tip").unwrap();
        let compact = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal {
                compact: vec![],
            },
        };
        let error = check_fastlane_primary_filing_form(&dir, &compact).unwrap_err();
        assert!(error.to_string().contains("not active"), "{error}");
        fs::remove_dir_all(parent).unwrap();
    }
}

/// A store read of the filing form check that fails, even with the kind of a
/// form refusal, is a store error and not a refusal; an unopenable store is
/// an error and not a panic.
#[test]
fn filing_form_refusal_keeps_store_errors_apart_from_refusals() {
    let parent = unique_test_dir("form-refusal-store-error");
    fs::create_dir_all(&parent).unwrap();
    let dir = parent.join("node");
    let mut genesis = Genesis::new("form-refusal-store-error");
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    genesis.fastpay_compact_recovery_activation_height = Some(5);
    registrations::register(&mut genesis).unwrap();
    init_with_genesis_and_faucet(
        dir.clone(),
        "validator-0".into(),
        genesis,
        GenesisFaucetKeyTarget::WriteOutsideDataDir(parent.join("faucet.json")),
    )
    .unwrap();
    let compact = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal { compact: vec![] },
    };
    let refused = fastlane_primary_filing_form_refusal(&dir, &compact).unwrap();
    assert!(refused.is_some_and(|message| message.contains("not active")));
    crate::lifecycle_queries::NEXT_HEIGHT_READ_FAULT
        .with(|fault| fault.set(Some(io::ErrorKind::InvalidInput)));
    let faulted = fastlane_primary_filing_form_refusal(&dir, &compact);
    crate::lifecycle_queries::NEXT_HEIGHT_READ_FAULT.with(|fault| fault.set(None));
    assert_eq!(faulted.unwrap_err().kind(), io::ErrorKind::InvalidInput);
    // A NUL byte in the data directory: the integrity key cannot be read.
    let unopenable = parent.join("no\0de");
    let opened = std::panic::catch_unwind(|| {
        fastlane_primary_filing_form_refusal(&unopenable, &compact).map(|_| ())
    });
    assert!(opened.expect("no panic").is_err());
    fs::remove_dir_all(parent).unwrap();
}

#[test]
fn keyed_mixed_fastpay_suffix_survives_restart_and_minority_omission() {
    on_large_stack(|| exercise_epoch_mode(true, false, Some(1), Anchor::MixedOrders));
}

#[test]
fn keyed_root_account_voter_checks_each_fastpay_certificate_once() {
    on_large_stack(|| exercise_epoch_mode(true, false, Some(1), Anchor::Voter));
}

#[test]
fn keyed_root_account_declined_whole_offer_uses_identity_rollback() {
    on_large_stack(|| exercise_epoch_mode(true, false, Some(1), Anchor::CarriedRetry));
}

#[test]
#[ignore = "started in a fresh process by keyed_mixed_fastpay_suffix"]
fn reopen_mixed_fastpay_journal() {
    on_large_stack(|| {
        crate::keyed_ledger::install_ledger_reader();
        let dir = PathBuf::from(std::env::var_os("POSTFIAT_TEST_MIXED_RESTART").unwrap());
        let store = NodeStore::new(&dir);
        let parent = store.read_block_ledger().unwrap();
        assert!(parent.owned_objects.iter().map(|o| &o.id).is_sorted());
        check_mixed_projection(&dir, true);
        fs::write(dir.join("reopened"), b"ok").unwrap();
    });
}

/// The dependent spend makes the wallet project the eligible subset. The
/// ordered account path independently selects it when building the proposal.
fn check_mixed_projection(dir: &Path, decoded: bool) -> Vec<FastPayVersionFenceV1> {
    let store = NodeStore::new(dir);
    let mut ledger = read_fastpay_ledger(&store).unwrap();
    let local = fastpay_pre_state_effects_for_next_block(&store, &ledger).unwrap();
    assert_eq!(local.len(), 3);
    let positional = rollback_unanchored_fastpay_effects_with_order_rule(
        &store,
        &mut ledger.clone(),
        &local,
        false,
    );
    if decoded {
        assert!(
            positional.is_err(),
            "fresh order must exercise identity rollback"
        );
    } else {
        positional.unwrap();
    }
    let projected = crate::block_replay_wallet::fastpay_block_effects(
        &store,
        &mut ledger,
        &store.read_shielded().unwrap(),
    )
    .unwrap();
    assert_eq!(projected.len(), 2);
    assert_eq!(ledger.fastpay_version_fences.len(), 2);
    assert!(ledger
        .owned_objects
        .iter()
        .any(|o| o.asset == "PFT" && o.value == 99));
    projected
}

#[allow(clippy::too_many_arguments)]
fn exercise_mixed_orders(
    root: &Path,
    genesis: &Genesis,
    wallet: &EverydayBackup,
    deposit_tx: &FastLanePrimaryTransactionV1,
    committee: &FastPayRecoveryCommitteeV1,
    keys: &ValidatorKeyFile,
    asset: &str,
    holder: &str,
) {
    let writer = root.join("validator-0");
    let fresh = root.join("validator-1");
    let minority = root.join("validator-2");
    let options = |dir: &Path| NodeOptions {
        data_dir: dir.into(),
    };
    let store = NodeStore::new(&writer);
    let tip = crate::keyed_ledger::export_checkpoint(&writer, &root.join("cut"))
        .unwrap()
        .height;
    crate::keyed_ledger::forget_test_parent(&writer).unwrap();
    let parent = store.read_block_ledger().unwrap();
    let object = |asset: &str, value| {
        parent
            .owned_objects
            .iter()
            .find(|o| o.asset == asset && o.value == value)
            .unwrap()
    };
    let native = object("PFT", 100);
    let spare = object("PFT", 50);
    let issued = object(asset, 100);
    let fee = object("PFT", 1);
    // After consuming the native input, the issued unwrap swap-removes
    // two of the first three objects. The transfer output lands at slot 0
    // iff the spare is in the middle. Put it in the opposite slot from a
    // fresh decode, so undoing the child by position misplaces issued change.
    let mut sorted = parent.owned_objects.to_vec();
    sorted.sort_by(|a, b| a.id.cmp(&b.id));
    sorted.swap_remove(sorted.iter().position(|o| o.id == native.id).unwrap());
    let mut order = [issued, spare, fee, native];
    if sorted[1].id == spare.id {
        order.swap(0, 1);
    }
    crate::keyed_ledger::set_owned_object_order_for_test(&writer, &order.map(|o| o.id.clone()))
        .unwrap();

    let key = wallet.restore().unwrap();
    let owner = bytes_to_hex(&key.public_key);
    let input = |o: &OwnedObject| OwnedObjectRef {
        id: o.id.clone(),
        version: o.version,
    };
    let transfer = |o: &OwnedObject, nonce| {
        certified_transfer(
            committee,
            keys,
            &key,
            vec![input(o)],
            vec![OwnedOutputSpec {
                owner_pubkey_hex: owner.clone(),
                asset: "PFT".into(),
                value: o.value - 1,
            }],
            1,
            nonce,
            (tip, tip + 2, tip + 4),
        )
        .1
    };
    let first = transfer(native, 60);
    owned_apply_v3_typed(options(&writer), first.clone(), "validator-0").unwrap();
    let mut order = OwnedUnwrapOrderV3 {
        domain: committee.certificate_domain(),
        recovery: first.order.recovery.clone(),
        inputs: vec![input(issued), input(fee)],
        to_address: holder.into(),
        asset: asset.into(),
        amount: 75,
        fee: 1,
        nonce: 61,
        memos: vec![],
    };
    order.recovery.lock_id = fastpay_unwrap_lock_id_v1(&order);
    let context = postfiat_execution::OWNED_UNWRAP_CONTEXT_V3;
    let bytes = postfiat_execution::owned_unwrap_v3_signing_bytes(&order);
    let mut unwrap = OwnedUnwrapCertificateV3 {
        order,
        owner_pubkey_hex: owner.clone(),
        owner_signature_hex: bytes_to_hex(
            &signature::sign(
                EVERYDAY,
                &key.private_key,
                &everyday_lane_context(context, 1),
                &bytes,
            )
            .unwrap(),
        ),
        votes: keys
            .validators
            .iter()
            .take(committee.quorum)
            .map(|v| OwnedUnwrapVote {
                validator_id: v.node_id.clone(),
                signature_hex: bytes_to_hex(
                    &signature::sign(
                        signature::SignatureScheme::from_algorithm_id(&v.algorithm_id).unwrap(),
                        &hex_to_bytes(&v.private_key_hex).unwrap(),
                        context,
                        &bytes,
                    )
                    .unwrap(),
                ),
            })
            .collect(),
    };
    unwrap.canonicalize_votes();
    owned_unwrap_apply_v3(
        options(&writer),
        &serde_json::to_string(&unwrap).unwrap(),
        "validator-0",
    )
    .unwrap();
    let pending = read_fastpay_ledger(&store).unwrap();
    let output = pending
        .owned_objects
        .iter()
        .find(|o| o.value == 99)
        .unwrap();
    let child = transfer(output, 62);
    let refused = owned_apply_v3_typed(options(&writer), child.clone(), "validator-0").unwrap_err();
    assert!(
        refused
            .to_string()
            .contains("waiting for its first certified block"),
        "{refused}"
    );
    crate::fastpay_recovery_node::retain_pending_child_for_test(&store, &child);
    let eligible = check_mixed_projection(&writer, false);
    for (dir, id) in [(&fresh, "validator-1"), (&minority, "validator-2")] {
        copy_fastpay_node_dir(&writer, dir);
        rewrite_fastpay_node_id(dir, id);
    }
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "tests::fastpay_account_epoch::reopen_mixed_fastpay_journal",
            "--ignored",
        ])
        .env("POSTFIAT_TEST_MIXED_RESTART", &fresh)
        .status()
        .unwrap();
    assert!(status.success() && fresh.join("reopened").exists());
    assert_eq!(check_mixed_projection(&fresh, true), eligible);
    let extra = transfer(spare, 63);
    owned_apply_v3_typed(options(&minority), extra.clone(), "validator-2").unwrap();

    for round in 1..=2 {
        let batch_file = root.join(format!("mixed-round-{round}.batch.json"));
        let proposal_name = format!("mixed-round-{round}.proposal.json");
        let extra_receipts = if round == 1 {
            let batch = postfiat_mempool_dag::build_transaction_batch(
                &mempool_batch_domain(genesis),
                vec![],
            )
            .unwrap()
            .batch;
            atomic_write(&batch_file, serde_json::to_vec(&batch).unwrap()).unwrap();
            0
        } else {
            let mut next_deposit = deposit_tx.clone();
            let FastLanePrimaryOperationV1::OwnedDeposit { signed } = &mut next_deposit.operation
            else {
                unreachable!()
            };
            let current_seq = NodeStore::new(&writer)
                .read_ledger()
                .unwrap()
                .account(holder)
                .unwrap()
                .sequence;
            signed.deposit.asset = "PFT".into();
            signed.deposit.amount_atoms = 1;
            signed.deposit.nonce = [55; 32];
            signed.deposit.sequence = current_seq + 1;
            signed.deposit.valid_through_height = tip + 10;
            signed.signature = signature::sign(
                EVERYDAY,
                &key.private_key,
                &everyday_lane_context(OWNED_DEPOSIT_CONTEXT_V1, 1),
                &signed.deposit.signing_bytes().unwrap(),
            )
            .unwrap();
            admit_fastlane_primary_to_mempool(&writer, next_deposit).unwrap();
            create_mempool_batch(MempoolBatchOptions {
                data_dir: writer.clone(),
                batch_file: batch_file.clone(),
                max_transactions: 1,
            })
            .unwrap();
            1
        };
        let propose = |dir: &Path| {
            propose_batch(BatchProposalOptions {
                data_dir: dir.into(),
                verify_block_log: false,
                batch_kind: Some(BATCH_KIND_TRANSPARENT.into()),
                batch_file: batch_file.clone(),
                proposal_file: dir.join(&proposal_name),
                view: None,
                timeout_certificate_file: None,
                key_file: None,
                validator_id: None,
            })
            .unwrap()
        };
        let a = propose(&writer);
        let b = propose(&fresh);
        assert_eq!(
            serde_json::to_vec(&a).unwrap(),
            serde_json::to_vec(&b).unwrap()
        );
        if round == 1 {
            assert_eq!(a.fastpay_pre_state_effects, eligible);
        } else {
            assert_eq!(a.fastpay_pre_state_effects.len(), 1);
            assert_eq!(
                a.fastpay_pre_state_effects[0].lock_id,
                child.order.recovery.lock_id
            );
        }
        let vote = |dir: &Path, proposer: &Path| {
            crate::block_vote_target(
                &NodeStore::new(dir),
                genesis,
                Some(&batch_file),
                Some(&proposer.join(&proposal_name)),
                None,
                Some(tip + round),
            )
            .map(drop)
        };
        vote(&writer, &fresh).unwrap();
        vote(&fresh, &writer).unwrap();
        if round == 1 {
            let error = vote(&minority, &writer).unwrap_err();
            assert!(
                error.to_string().contains("omitted a locally durable"),
                "{error}"
            );
        } else {
            vote(&minority, &fresh).unwrap();
        }
        let cert = certify(
            if round == 1 { &fresh } else { &writer },
            &batch_file,
            BATCH_KIND_TRANSPARENT,
        );
        let mut results = Vec::new();
        for dir in [&writer, &fresh, &minority] {
            let receipts = apply_batch(ApplyBatchOptions {
                data_dir: dir.clone(),
                batch_file: batch_file.clone(),
                certificate_file: Some(cert.clone()),
            })
            .unwrap();
            assert_eq!(receipts.len(), a.fastpay_pre_state_effects.len() + extra_receipts);
            assert!(receipts.iter().all(|r| r.accepted));
            let node = NodeStore::new(dir);
            let ledger = node.read_ledger().unwrap();
            assert_eq!(
                ledger
                    .trustline_for_account_asset(holder, asset)
                    .unwrap()
                    .balance,
                75
            );
            assert!(ledger
                .fastpay_fence(&extra.order.recovery.lock_id)
                .is_none());
            assert_eq!(ledger.owned_object(&spare.id), Some(spare));
            assert_eq!(ledger.owned_object(&output.id).is_some(), round == 1);
            assert_eq!(ledger.fastpay_version_fences.len(), round as usize + 1);
            results.push((
                receipts,
                node.read_chain_tip().unwrap(),
                crate::keyed_ledger::full_root(&ledger).unwrap(),
            ));
        }
        assert!(results.windows(2).all(|pair| pair[0] == pair[1]));
    }
    for dir in [&writer, &fresh, &minority] {
        crate::keyed_ledger::forget_test_parent(dir).unwrap();
        verify_blocks(options(dir)).unwrap();
        verify_state(options(dir)).unwrap();
        crate::keyed_ledger::forget_test_parent(dir).unwrap();
    }
}

#[allow(clippy::too_many_arguments)]
fn exercise_carried_retry(
    root: &Path,
    genesis: &Genesis,
    wallet: &EverydayBackup,
    deposit_tx: &FastLanePrimaryTransactionV1,
    committee: &FastPayRecoveryCommitteeV1,
    keys: &ValidatorKeyFile,
    holder: &str,
) {
    let source = root.join("validator-0");
    let peer = root.join("validator-1");
    let options = |dir: &Path| NodeOptions {
        data_dir: dir.into(),
    };
    let key = wallet.restore().unwrap();
    let owner = bytes_to_hex(&key.public_key);
    let make_deposit = |dir: &Path, amount: u64, nonce: u8| {
        let store = NodeStore::new(dir);
        let mut tx = deposit_tx.clone();
        let FastLanePrimaryOperationV1::OwnedDeposit { signed } = &mut tx.operation else {
            unreachable!()
        };
        signed.deposit.asset = "PFT".into();
        signed.deposit.amount_atoms = amount;
        signed.deposit.nonce = [nonce; 32];
        signed.deposit.sequence = store.read_ledger().unwrap().account(holder).unwrap().sequence + 1;
        signed.deposit.valid_through_height = store.read_chain_tip().unwrap().height + 10;
        signed.signature = signature::sign(
            EVERYDAY,
            &key.private_key,
            &everyday_lane_context(OWNED_DEPOSIT_CONTEXT_V1, 1),
            &signed.deposit.signing_bytes().unwrap(),
        )
        .unwrap();
        tx
    };
    for (amount, nonce) in [(60, 70), (50, 71)] {
        let tx = make_deposit(&source, amount, nonce);
        let receipt = commit_fastlane_primary_for_test(&source, &format!("carry-wrap-{nonce}"), tx);
        assert!(receipt.accepted, "{receipt:?}");
    }
    copy_fastpay_node_dir(&source, &peer);
    rewrite_fastpay_node_id(&peer, "validator-1");

    let store = NodeStore::new(&source);
    let objects = store.read_ledger().unwrap().owned_objects.to_vec();
    assert_eq!(objects.len(), 3);
    let step = |obj: &OwnedObject, nonce: u64| {
        let tip = store.read_chain_tip().unwrap().height;
        let cert = certified_transfer(
            committee,
            keys,
            &key,
            vec![OwnedObjectRef {
                id: obj.id.clone(),
                version: obj.version,
            }],
            vec![OwnedOutputSpec {
                owner_pubkey_hex: owner.clone(),
                asset: "PFT".into(),
                value: obj.value - 1,
            }],
            1,
            nonce,
            (tip, tip + 4, tip + 6),
        )
        .1;
        owned_apply_v3_typed(options(&source), cert, "validator-0").unwrap();
    };
    let certify_and_commit = |proposer: &Path, label: &str, deposit_nonce: u8| {
        let batch_file = root.join(format!("carry-{label}.batch.json"));
        let tx = make_deposit(proposer, 1, deposit_nonce);
        admit_fastlane_primary_to_mempool(proposer, tx).unwrap();
        create_mempool_batch(MempoolBatchOptions {
            data_dir: proposer.into(),
            batch_file: batch_file.clone(),
            max_transactions: 1,
        })
        .unwrap();
        let proposal = propose_batch(BatchProposalOptions {
            data_dir: proposer.into(),
            verify_block_log: false,
            batch_kind: Some(BATCH_KIND_TRANSPARENT.into()),
            batch_file: batch_file.clone(),
            proposal_file: proposer.join(format!("carry-{label}.proposal.json")),
            view: None,
            timeout_certificate_file: None,
            key_file: None,
            validator_id: None,
        })
        .unwrap();
        let cert = certify(proposer, &batch_file, BATCH_KIND_TRANSPARENT);
        for dir in [&source, &peer] {
            let receipts = apply_batch(ApplyBatchOptions {
                data_dir: dir.clone(),
                batch_file: batch_file.clone(),
                certificate_file: Some(cert.clone()),
            })
            .unwrap();
            assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
        }
        assert_eq!(
            store.read_chain_tip().unwrap(),
            NodeStore::new(&peer).read_chain_tip().unwrap()
        );
        proposal
    };

    // Two separately omitted certificates for the same input (`objects[2]`).
    // Both pass the carry filter. The proposer must refuse the conflict
    // before checking signatures, then retry with identity rollback.
    for (i, deposit_nonce) in [80u8, 81u8].into_iter().enumerate() {
        step(&objects[2], (i + 1) as u64);
        let proposal = certify_and_commit(&peer, &format!("omit-{}", i + 1), deposit_nonce);
        assert!(proposal.fastpay_pre_state_effects.is_empty());
    }

    // The projected fee floor is absent on disk. Both old certificates
    // must be declined under the caller's rules, with no change to the parent.
    let empty =
        postfiat_mempool_dag::build_transaction_batch(&mempool_batch_domain(genesis), vec![])
            .unwrap()
            .batch;
    let shielded = store.read_shielded().unwrap();
    let governance = store.read_governance().unwrap();
    let mut projected = governance.clone();
    let validators = local_validator_ids(genesis.validator_count).unwrap();
    projected.amendments.push(
        postfiat_consensus_cobalt::ratify_governance_amendment(
            &cobalt_domain(genesis),
            &EssentialSubsetConfig::all_of(validators.clone()),
            GOVERNANCE_KIND_FEE_SCHEDULE_V1_ACTIVATION_HEIGHT,
            1,
            validators,
        )
        .unwrap(),
    );
    let (parent, tip) = read_fastpay_ledger_with_tip(&store).unwrap();
    let mut declined = parent.clone();
    let effects = crate::account_block_budget::proposal_effects(
        &store, genesis, &projected, &mut declined, &shielded, &empty, None, tip,
    )
    .unwrap();
    assert!(effects.is_empty());
    assert_eq!(declined, parent);

    // A stale snapshot during a retry must escape the offer loop, even
    // though the proposer could otherwise fall back to an empty local list.
    struct StaleBatch;
    impl crate::account_block_budget::BatchAccountWork for StaleBatch {
        fn checks_with_effects(&self, _: &Genesis, _: u64) -> io::Result<()> {
            Err(io::ErrorKind::WouldBlock.into())
        }
    }
    let stale = crate::account_block_budget::proposal_effects(
        &store, genesis, &governance, &mut declined, &shielded, &StaleBatch, None, tip,
    )
    .unwrap_err();
    assert_eq!(stale.kind(), io::ErrorKind::WouldBlock);
    assert_eq!(declined, parent);

    let mut ids = store
        .read_block_ledger()
        .unwrap()
        .owned_objects
        .iter()
        .map(|o| o.id.clone())
        .collect::<Vec<_>>();
    // Put objects[0] and objects[1] at slots 0 and 1, apply local steps, then
    // swap slots 1 and 2 so positional rollback must fail.
    let pos0 = ids.iter().position(|id| id == &objects[0].id).unwrap();
    ids.swap(0, pos0);
    let pos1 = ids.iter().position(|id| id == &objects[1].id).unwrap();
    ids.swap(1, pos1);
    crate::keyed_ledger::set_owned_object_order_for_test(&source, &ids).unwrap();
    step(&objects[0], 3);
    step(&objects[1], 4);
    ids.swap(1, 2);
    crate::keyed_ledger::set_owned_object_order_for_test(&source, &ids).unwrap();

    let (ledger, snapshot_tip) = read_fastpay_ledger_with_tip(&store).unwrap();
    assert!(genesis.root_account_hash.is_some());
    assert!(ledger.everyday_key_owners.is_some());
    let local = crate::fastpay_pre_state_effects_for_next_block(&store, &ledger).unwrap();
    let carried = crate::carried_over_fastpay_effects(&store, &ledger).unwrap();
    assert_eq!((local.len(), carried.len()), (2, 2));
    assert_eq!(carried[0].inputs, carried[1].inputs);
    assert!(
        crate::rollback_unanchored_fastpay_effects_with_order_rule(
            &store,
            &mut ledger.clone(),
            &local,
            false,
        )
        .is_err()
    );

    let mut candidate = ledger;
    postfiat_crypto_provider::take_signature_verifications();
    let selected = crate::account_block_budget::proposal_effects(
        &store,
        genesis,
        &governance,
        &mut candidate,
        &shielded,
        &empty,
        None,
        snapshot_tip,
    )
    .unwrap();
    // Whole and second retry share an input. Only the first retry may
    // verify signatures, once each for the two locals and the first carry.
    let checks = postfiat_crypto_provider::take_signature_verifications();
    assert_eq!(checks, (local.len() + 1) as u64 * (1 + committee.quorum as u64));
    assert_eq!(
        crate::keyed_ledger::full_root(&candidate).unwrap(),
        crate::keyed_ledger::full_root(&store.read_block_ledger().unwrap()).unwrap()
    );
    let mut expected = local;
    expected.push(carried[0].clone());
    expected.sort_by(|a, b| a.lock_id.cmp(&b.lock_id));
    assert_eq!(selected, expected);

    let proposal = certify_and_commit(&source, "retry", 82);
    assert_eq!(proposal.fastpay_pre_state_effects, expected);
    for dir in [&source, &peer] {
        crate::keyed_ledger::forget_test_parent(dir).unwrap();
        let node = NodeStore::new(dir);
        let final_ledger = read_fastpay_ledger(&node).unwrap();
        assert!(crate::carried_over_fastpay_effects(&node, &final_ledger)
            .unwrap()
            .is_empty());
        assert_eq!(final_ledger.fastpay_version_fences.len(), 3);
        assert!(final_ledger.fastpay_fence(&carried[1].lock_id).is_none());
        verify_blocks(options(dir)).unwrap();
        verify_state(options(dir)).unwrap();
        crate::keyed_ledger::forget_test_parent(dir).unwrap();
    }
}

fn exercise_two_object_orders(
    genesis: &Genesis,
    root_dir: &Path,
    wallet: &EverydayBackup,
    deposit_tx: &FastLanePrimaryTransactionV1,
    committee: &FastPayRecoveryCommitteeV1,
    validators: &[String],
) {
    let first = root_dir.join(&validators[0]);
    let key = wallet.restore().unwrap();
    let deposit = |dir: &Path, label: &str, step: u64| {
        let mut tx = deposit_tx.clone();
        let FastLanePrimaryOperationV1::OwnedDeposit { signed } = &mut tx.operation else {
            unreachable!()
        };
        signed.deposit.sequence += step;
        signed.deposit.nonce = [50 + step as u8; 32];
        signed.signature = signature::sign(
            EVERYDAY,
            &key.private_key,
            &everyday_lane_context(OWNED_DEPOSIT_CONTEXT_V1, 1),
            &signed.deposit.signing_bytes().unwrap(),
        )
        .unwrap();
        let receipt = commit_fastlane_primary_for_test(dir, label, tx);
        assert!(receipt.accepted, "{receipt:?}");
    };
    for step in 1..=4 {
        deposit(&first, &format!("deposit-{step}"), step);
    }
    let store = NodeStore::new(&first);
    let tip = store.read_chain_tip().unwrap().height;
    let objects = store.read_ledger().unwrap().owned_objects.to_vec();
    assert_eq!(objects.len(), 5);

    // Three direct unwraps of four of the five objects; the second has two inputs.
    let owner = bytes_to_hex(&key.public_key);
    let signed_unwrap = |inputs: &[&OwnedObject], recipient: u8, nonce: u64| {
        let mut order = OwnedUnwrapOrderV3 {
            domain: committee.certificate_domain(),
            recovery: FastPayOrderRecoveryV1 {
                owner_key_epoch: Some(1),
                schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
                committee_epoch: 1,
                lock_id: String::new(),
                valid_from_height: tip,
                expires_at_height: tip + 1,
                recovery_closes_at_height: tip + 3,
            },
            inputs: inputs
                .iter()
                .map(|object| OwnedObjectRef {
                    id: object.id.clone(),
                    version: object.version,
                })
                .collect(),
            to_address: RootAddress([recipient; 32]).to_string(),
            asset: "PFT".into(),
            amount: inputs.iter().map(|object| object.value).sum::<u64>() - 2,
            fee: 1,
            nonce,
            memos: vec![],
        };
        order.recovery.lock_id = fastpay_unwrap_lock_id_v1(&order);
        let owner_signature_hex = bytes_to_hex(
            &signature::sign(
                EVERYDAY,
                &key.private_key,
                &everyday_lane_context(postfiat_execution::OWNED_UNWRAP_CONTEXT_V3, 1),
                &postfiat_execution::owned_unwrap_v3_signing_bytes(&order),
            )
            .unwrap(),
        );
        SignedOwnedUnwrapOrderV3 {
            owner_pubkey_hex: owner.clone(),
            owner_signature_hex,
            order,
        }
    };
    let orders = [
        signed_unwrap(&[&objects[0]], 37, 1),
        signed_unwrap(&[&objects[1], &objects[4]], 38, 2),
        signed_unwrap(&[&objects[2]], 39, 3),
    ];
    let options = |i: usize| NodeOptions {
        data_dir: root_dir.join(&validators[i]),
    };
    for (i, id) in validators.iter().enumerate().skip(1) {
        copy_fastpay_node_dir(&first, &options(i).data_dir);
        rewrite_fastpay_node_id(&options(i).data_dir, id);
    }
    let certificates = orders
        .iter()
        .map(|signed| {
            let signed_json = serde_json::to_string(signed).unwrap();
            let votes = validators
                .iter()
                .take(committee.quorum)
                .enumerate()
                .map(|(i, id)| {
                    serde_json::from_str(
                        &owned_unwrap_sign_v3(options(i), &signed_json, id).unwrap(),
                    )
                    .unwrap()
                })
                .collect();
            serde_json::to_string(&OwnedUnwrapCertificateV3 {
                order: signed.order.clone(),
                owner_pubkey_hex: signed.owner_pubkey_hex.clone(),
                owner_signature_hex: signed.owner_signature_hex.clone(),
                votes,
            })
            .unwrap()
        })
        .collect::<Vec<_>>();

    // Four instances of the committed state. `first` applies the effects and
    // writes the journal; the others read that journal, as two processes on
    // one data directory do.
    let a1 = first.clone();
    let instance = |name: &str| {
        let dir = root_dir.join(name);
        copy_fastpay_node_dir(&first, &dir);
        dir
    };
    let (a2, a3, b1, b2, b3) = (
        instance("a2"),
        instance("a3"),
        instance("b1"),
        instance("b2"),
        instance("b3"),
    );
    for certificate in &certificates {
        owned_unwrap_apply_v3(options(0), certificate, &validators[0]).unwrap();
    }
    let journal = "fastpay_speculative_effects_v2.wal";
    assert!(a1.join(journal).is_file());
    for dir in [&a2, &a3, &b1, &b2, &b3] {
        fs::copy(a1.join(journal), dir.join(journal)).unwrap();
    }
    let order_of = |dir: &Path| {
        NodeStore::new(dir)
            .read_block_ledger()
            .unwrap()
            .owned_objects
            .iter()
            .map(|object| object.id.clone())
            .collect::<Vec<_>>()
    };
    // The A copies keep the order the journal was written under. The B
    // copies get a second, equivalent order of the same objects, chosen with
    // a small model of the list so that the identity rule is the one
    // exercised there. Both orders must give the same block hashes and roots.
    let writer_order = order_of(&a1);
    let spent = orders
        .iter()
        .map(|signed| {
            signed
                .order
                .inputs
                .iter()
                .map(|input| input.id.clone())
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let apply_in = |list: &mut Vec<String>, inputs: &[String], change: usize| {
        let mut slots = inputs
            .iter()
            .map(|id| list.iter().position(|held| held == id).unwrap())
            .collect::<Vec<_>>();
        slots.sort_unstable();
        let recorded = slots
            .iter()
            .map(|slot| (*slot, list[*slot].clone()))
            .collect::<Vec<_>>();
        for slot in slots.iter().rev() {
            list.swap_remove(*slot);
        }
        list.push(format!("change-{change}"));
        recorded
    };
    let mut writer_list = writer_order.clone();
    let recorded = spent
        .iter()
        .enumerate()
        .map(|(change, inputs)| apply_in(&mut writer_list, inputs, change))
        .collect::<Vec<_>>();
    let inverts_by_position = |order: &[String]| {
        let mut list = order.to_vec();
        for (change, inputs) in spent.iter().enumerate() {
            apply_in(&mut list, inputs, change);
        }
        for (change, slots) in recorded.iter().enumerate().rev() {
            if list.pop() != Some(format!("change-{change}")) {
                return false;
            }
            for (slot, id) in slots {
                match (*slot).cmp(&list.len()) {
                    std::cmp::Ordering::Greater => return false,
                    std::cmp::Ordering::Equal => list.push(id.clone()),
                    std::cmp::Ordering::Less => {
                        let moved = std::mem::replace(&mut list[*slot], id.clone());
                        list.push(moved);
                    }
                }
            }
        }
        true
    };
    assert!(inverts_by_position(&writer_order));
    // Rotations and the reverse of the writer's order are tried in turn.
    let mut candidates = (1..writer_order.len())
        .map(|shift| {
            let mut order = writer_order.clone();
            order.rotate_left(shift);
            order
        })
        .collect::<Vec<_>>();
    candidates.push(writer_order.iter().rev().cloned().collect());
    let other_order = candidates
        .into_iter()
        .find(|order| !inverts_by_position(order))
        .expect("an order the positional rule cannot invert");
    let reversed = |order: &[String]| order.iter().rev().cloned().collect::<Vec<_>>();
    for dir in [&a2, &a3] {
        crate::keyed_ledger::set_owned_object_order_for_test(dir, &writer_order).unwrap();
        assert_eq!(order_of(dir), writer_order);
    }
    for dir in [&b1, &b2, &b3] {
        crate::keyed_ledger::set_owned_object_order_for_test(dir, &other_order).unwrap();
        assert_eq!(order_of(dir), other_order);
    }

    // The parent after the rollback, under the positional rule alone and
    // under the chain's rule.
    let pending = |dir: &Path| {
        let store = NodeStore::new(dir);
        let ledger = crate::fastpay_recovery_node::read_fastpay_ledger(&store).unwrap();
        let local =
            crate::block_replay_wallet::fastpay_pre_state_effects_for_next_block(&store, &ledger)
                .unwrap();
        assert_eq!(local.len(), 3);
        (store, ledger, local)
    };
    let committed_root = crate::keyed_ledger::full_root(&store.read_block_ledger().unwrap()).unwrap();
    for dir in [&a1, &a2, &b1, &b2] {
        let (store, ledger, local) = pending(dir);
        let mut by_position = ledger.clone();
        let positional =
            crate::fastpay_recovery_node::rollback_unanchored_fastpay_effects_with_order_rule(
                &store,
                &mut by_position,
                &local,
                false,
            );
        if dir == &a1 || dir == &a2 {
            positional.expect("the writer's own order inverts by position");
        } else if dir == &b1 || dir == &b2 {
            let error = positional.expect_err("another order cannot be inverted by position");
            assert!(
                [
                    "FastPay unwrap rollback change object was changed or reordered",
                    "FastPay rollback input position or identity mismatch",
                ]
                .contains(&error.to_string().as_str()),
                "{error}"
            );
        }
        let mut parent = ledger.clone();
        crate::fastpay_recovery_node::rollback_unanchored_fastpay_effects_for_certified_block(
            &store,
            genesis,
            &mut parent,
            &local,
        )
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
        assert!(parent.fastpay_version_fences.len() + 3 == ledger.fastpay_version_fences.len());
        assert_eq!(
            crate::keyed_ledger::full_root(&parent).unwrap(),
            committed_root,
            "{}",
            dir.display()
        );

        // An unrelated object missing from the ledger is refused.
        let mut missing = ledger.clone();
        let unrelated = missing
            .owned_objects
            .iter()
            .position(|object| object.id == objects[3].id)
            .unwrap();
        missing.owned_objects.swap_remove(unrelated);
        let missing_before = missing.clone();
        assert!(
            crate::fastpay_recovery_node::rollback_unanchored_fastpay_effects_for_certified_block(
                &store,
                genesis,
                &mut missing,
                &local,
            )
            .is_err(),
            "{}",
            dir.display()
        );
        assert_eq!(missing, missing_before, "{}", dir.display());
    }

    // Two recorded inputs changed by opposite amounts in the journal. Each
    // record alone conserves its total, so the positional rule undoes all
    // three in the writer's order (`a3`) and identity undoes them in the other
    // (`b3`). Both are refused against the committed parent, and the caller's
    // ledger and fences are left as they were.
    for dir in [&a3, &b3] {
        crate::fastpay_recovery_node::shift_two_recorded_input_values_for_test(dir, 5).unwrap();
        let (store, mut ledger, local) = pending(dir);
        let before = ledger.clone();
        let error =
            crate::fastpay_recovery_node::rollback_unanchored_fastpay_effects_for_certified_block(
                &store,
                genesis,
                &mut ledger,
                &local,
            )
            .expect_err("changed inputs");
        assert_eq!(
            error.to_string(),
            "FastPay rollback does not restore the committed parent's owned objects",
            "{}",
            dir.display()
        );
        assert_eq!(ledger, before, "{}", dir.display());
        // The positional rule by itself, as on a chain without the engine,
        // accepts the changed inputs where the positions are its own.
        if dir == &a3 {
            crate::fastpay_recovery_node::rollback_unanchored_fastpay_effects_with_order_rule(
                &store,
                &mut ledger,
                &local,
                false,
            )
            .expect("each record alone conserves its total");
        }
    }

    // The same proposal from both orders.
    let batch_file = root_dir.join("two-orders.batch.json");
    let batch = postfiat_mempool_dag::build_transaction_batch(&mempool_batch_domain(genesis), vec![])
        .unwrap()
        .batch;
    atomic_write(&batch_file, serde_json::to_vec(&batch).unwrap()).unwrap();
    let proposal = |dir: &Path| {
        propose_batch(BatchProposalOptions {
            data_dir: dir.to_owned(),
            verify_block_log: false,
            batch_kind: Some(BATCH_KIND_TRANSPARENT.to_owned()),
            batch_file: batch_file.clone(),
            proposal_file: dir.join("two-orders.proposal.json"),
            view: None,
            timeout_certificate_file: None,
            key_file: None,
            validator_id: None,
        })
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
    };
    let (from_a, from_b) = (proposal(&a1), proposal(&b1));
    assert_eq!(from_a.fastpay_pre_state_effects.len(), 3);
    assert_eq!(
        serde_json::to_vec(&from_a).unwrap(),
        serde_json::to_vec(&from_b).unwrap()
    );

    // Each order certifies the block; the other order accepts and applies it.
    let state = |dir: &Path| {
        let store = NodeStore::new(dir);
        let tip = store.read_chain_tip().unwrap();
        let ledger = store.read_ledger().unwrap();
        let mut owned = ledger.owned_objects.to_vec();
        owned.sort_by(|left, right| left.id.cmp(&right.id));
        (
            tip.height,
            tip.block_hash,
            tip.state_root,
            crate::keyed_ledger::full_root(&ledger).unwrap(),
            owned,
        )
    };
    let certified_by_a = certify(&a1, &batch_file, BATCH_KIND_TRANSPARENT);
    let certified_by_b = certify(&b2, &batch_file, BATCH_KIND_TRANSPARENT);
    let mut results = Vec::new();
    for (dir, certificate) in [
        (&b1, &certified_by_a),
        (&a1, &certified_by_a),
        (&a2, &certified_by_b),
        (&b2, &certified_by_b),
    ] {
        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: dir.clone(),
            batch_file: batch_file.clone(),
            certificate_file: Some(certificate.clone()),
        })
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
        assert_eq!(receipts.len(), 3, "{receipts:?}");
        assert!(receipts.iter().all(|receipt| receipt.accepted), "{receipts:?}");
        verify_blocks(NodeOptions { data_dir: dir.clone() }).unwrap();
        verify_state(NodeOptions { data_dir: dir.clone() }).unwrap();
        results.push((receipts, state(dir)));
    }
    assert_eq!(results[0].1 .0, tip + 1);
    for result in &results[1..] {
        assert_eq!(result, &results[0]);
    }
    let still_different = order_of(&a1) != order_of(&b1);

    // The next block carries a deposit. Both orders build the same proposal
    // for it, the other order certifies it this time, and all four apply it.
    let mut after = deposit_tx.clone();
    let FastLanePrimaryOperationV1::OwnedDeposit { signed } = &mut after.operation else {
        unreachable!()
    };
    signed.deposit.sequence += 5;
    signed.deposit.nonce = [55; 32];
    signed.signature = signature::sign(
        EVERYDAY,
        &key.private_key,
        &everyday_lane_context(OWNED_DEPOSIT_CONTEXT_V1, 1),
        &signed.deposit.signing_bytes().unwrap(),
    )
    .unwrap();
    // Applying one block can bring two orders together; the second block is
    // built and applied under two orders again.
    for (a, b) in [(&a1, &b1), (&a2, &b2)] {
        if order_of(a) == order_of(b) {
            crate::keyed_ledger::set_owned_object_order_for_test(b, &reversed(&order_of(a)))
                .unwrap();
        }
        assert_ne!(order_of(a), order_of(b));
    }
    admit_fastlane_primary_to_mempool(&b1, after).unwrap();
    let next_batch = root_dir.join("two-orders-next.batch.json");
    create_mempool_batch(MempoolBatchOptions {
        data_dir: b1.clone(),
        batch_file: next_batch.clone(),
        max_transactions: 1,
    })
    .unwrap();
    let next_proposal = |dir: &Path| {
        propose_batch(BatchProposalOptions {
            data_dir: dir.to_owned(),
            verify_block_log: false,
            batch_kind: Some(BATCH_KIND_TRANSPARENT.to_owned()),
            batch_file: next_batch.clone(),
            proposal_file: dir.join("two-orders-next.proposal.json"),
            view: None,
            timeout_certificate_file: None,
            key_file: None,
            validator_id: None,
        })
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
    };
    assert_eq!(
        serde_json::to_vec(&next_proposal(&a1)).unwrap(),
        serde_json::to_vec(&next_proposal(&b1)).unwrap()
    );
    let next_certificate = certify(&b1, &next_batch, BATCH_KIND_TRANSPARENT);
    let mut next = Vec::new();
    for dir in [&a1, &a2, &b1, &b2] {
        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: dir.clone(),
            batch_file: next_batch.clone(),
            certificate_file: Some(next_certificate.clone()),
        })
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
        assert!(receipts.len() == 1 && receipts[0].accepted, "{receipts:?}");
        verify_blocks(NodeOptions { data_dir: dir.clone() }).unwrap();
        verify_state(NodeOptions { data_dir: dir.clone() }).unwrap();
        next.push(state(dir));
    }
    assert_eq!(next[0].0, tip + 2);
    for result in &next[1..] {
        assert_eq!(result, &next[0]);
    }
    eprintln!(
        "two orders: still different after the first block: {still_different}; \
         block {} hash {} root {}; block {} hash {} root {}",
        results[0].1 .0,
        &results[0].1 .1[..16],
        &results[0].1 .2[..16],
        next[0].0,
        &next[0].1[..16],
        &next[0].2[..16],
    );
    for dir in [&a1, &a2, &a3, &b1, &b2, &b3] {
        crate::keyed_ledger::forget_test_parent(dir).unwrap();
    }
}

mod switch_replay {
    use super::*;
    use crate::{block_replay_wallet as replay, cobalt_authority::TEST_RELEASE, policy};
    use postfiat_crypto_provider::signature::SignatureKeyPair;
    use postfiat_types::validator_profile::{
        Approval, GovernanceBatchApproval, GOVERNANCE_CONTEXT,
    };

    const SEATS: u32 = 6;
    const QUORUM: usize = 5;
    const MEMO: &str = GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT;

    struct Chain {
        tmp: tempfile::TempDir,
        dir: PathBuf,
        genesis: Genesis,
        ids: Vec<String>,
        council: SignatureKeyPair,
        policy_keys: Vec<SignatureKeyPair>,
    }

    impl Chain {
        fn new(keyed: bool) -> Self {
            TEST_RELEASE.set(None);
            let tmp = tempfile::tempdir().unwrap();
            let dir = tmp.path().join("source");
            let mut genesis = Genesis::new_with_validator_count("switch-replay", SEATS);
            genesis.root_account_hash = Some(ChainHash::Sha3_384);
            genesis.heartbeat_block_activation_height = Some(1);
            if keyed {
                genesis.ledger_engine_activation_height = Some(1);
                genesis.ledger_engine_row_version = Some(1);
                genesis.ordered_history_v2_activation_height = Some(1);
            }
            let (council, members) = registrations::register(&mut genesis).unwrap();
            genesis.validate().unwrap();
            init_with_genesis(dir.clone(), "validator-0".into(), genesis.clone()).unwrap();
            let ids = local_validator_ids(SEATS).unwrap();
            let keys = ValidatorKeyFile {
                validators: ids
                    .iter()
                    .zip(members)
                    .map(|(id, (key, _, _))| ValidatorKeyRecord {
                        node_id: id.clone(),
                        algorithm_id: key.scheme.algorithm_id().into(),
                        public_key_hex: bytes_to_hex(&key.public_key),
                        private_key_hex: bytes_to_hex(&key.private_key),
                    })
                    .collect(),
            };
            write_validator_key_file(&dir.join(VALIDATOR_KEYS_FILE), &keys).unwrap();
            let policy_keys = policy::test_keys(&ids);
            Self {
                tmp,
                dir,
                genesis,
                ids,
                council,
                policy_keys,
            }
        }

        fn store(&self) -> NodeStore {
            NodeStore::new(&self.dir)
        }

        fn amendment(&self, kind: &str, value: u32) -> GovernanceAmendment {
            postfiat_consensus_cobalt::ratify_governance_amendment(
                &cobalt_domain(&self.genesis),
                &EssentialSubsetConfig::all_of(self.ids.clone()),
                kind,
                value,
                self.ids.clone(),
            )
            .unwrap()
        }

        fn legacy(&self, mut batch: GovernanceActionBatch) {
            let store = self.store();
            let mut approval = GovernanceBatchApproval {
                nonce: store.read_governance().unwrap().profile_governance_nonce + 1,
                inclusion_height: store.read_chain_tip().unwrap().height + 1,
                signatures: vec![],
            };
            let message = approval
                .signing_message(
                    &self.genesis,
                    &genesis_hash(&self.genesis),
                    &batch,
                    "council-0",
                )
                .unwrap();
            approval.signatures.push(Approval {
                position: 0,
                signature: bytes_to_hex(
                    &signature::sign(
                        self.council.scheme,
                        &self.council.private_key,
                        GOVERNANCE_CONTEXT,
                        &message,
                    )
                    .unwrap(),
                ),
            });
            batch.profile_approval = Some(approval);
            self.commit(BATCH_KIND_GOVERNANCE, &batch);
        }

        fn schedule(&self, value: u32) {
            self.legacy(
                build_governance_action_batch(
                    &self.genesis,
                    vec![self.amendment(MEMO, value)],
                    vec![],
                )
                .unwrap(),
            );
        }

        fn heartbeat(&self) -> TransactionBatch {
            let height = self.store().read_chain_tip().unwrap().height + 1;
            postfiat_mempool_dag::build_heartbeat_batch(
                &mempool_batch_domain(&self.genesis),
                height,
            )
            .unwrap()
            .batch
        }

        fn commit(&self, kind: &str, batch: &impl serde::Serialize) {
            let file = self.dir.join("next.json");
            atomic_write(&file, serde_json::to_vec(batch).unwrap()).unwrap();
            let cert = certify(&self.dir, &file, kind);
            let rows = apply(kind, &self.dir, &file, &cert);
            assert!(rows.iter().all(|r| r.accepted), "{rows:?}");
        }

        fn projected(&self) -> GovernanceState {
            let store = self.store();
            let tip = store.read_chain_tip().unwrap();
            let mut gov = store.read_governance().unwrap();
            let mut ledger = store.read_ledger().unwrap();
            policy::project_tip(
                &self.genesis,
                &mut gov,
                &mut ledger,
                tip.height + 1,
                &tip.block_hash,
            );
            gov
        }

        fn decision(
            &self,
            mut batch: GovernanceActionBatch,
            control: Option<BridgeAction>,
            reference: Option<String>,
        ) -> GovernanceActionBatch {
            let tip = self.store().read_chain_tip().unwrap();
            let height = tip.height + 1;
            let gov = self.projected();
            let marker = gov.policy_cutover.as_ref().unwrap();
            batch.validator_decision_v2 = Some(ValidatorDecisionV2 {
                ancestor: marker.parent.clone(),
                first: marker.height,
                last: height,
                nonce: gov.profile_governance_nonce + 1,
                approvals: vec![],
                reference,
                bridge_control: control,
                route_action: None,
            });
            let statement =
                policy::statement(&self.genesis, &gov, &batch, height, &tip.block_hash).unwrap();
            let votes = self
                .policy_keys
                .iter()
                .take(QUORUM)
                .enumerate()
                .map(|(i, key)| {
                    let position = i as u16;
                    let message = statement.message(position, &self.ids[i]).unwrap();
                    Approval {
                        position,
                        signature: bytes_to_hex(
                            &signature::sign(
                                key.scheme,
                                &key.private_key,
                                statement.context(),
                                &message,
                            )
                            .unwrap(),
                        ),
                    }
                })
                .collect();
            policy::assemble(&self.genesis, &gov, batch, height, &tip.block_hash, votes).unwrap()
        }

        fn storage_template(&self, activation_height: u64) -> StorageCommitmentActivationRecordV1 {
            let tip = self.store().read_chain_tip().unwrap();
            rebuild_transactional_storage(StorageMigrationOptions {
                data_dir: self.dir.clone(),
                output_dir: self.tmp.path().join("migration"),
                expected_tip: tip.block_hash,
                expected_state_root: tip.state_root,
                verify_only: false,
            })
            .unwrap();
            create_storage_activation_template(StorageActivationTemplateOptions {
                data_dir: self.dir.clone(),
                activation_height,
                record_file: self.dir.join("activation.json"),
            })
            .unwrap()
            .record
        }
    }

    fn apply(kind: &str, dir: &Path, file: &Path, cert: &Path) -> Vec<Receipt> {
        let options = ApplyBatchOptions {
            data_dir: dir.to_owned(),
            batch_file: file.to_owned(),
            certificate_file: Some(cert.to_owned()),
        };
        match kind {
            BATCH_KIND_TRANSPARENT => apply_batch(options),
            BATCH_KIND_GOVERNANCE => apply_governance_batch(options),
            BATCH_KIND_SHIELDED => apply_shielded_batch(options),
            _ => unreachable!(),
        }
        .unwrap()
    }

    #[test]
    fn superseded_start_never_becomes_effective() {
        on_large_stack(|| {
            let chain = Chain::new(true);
            TEST_RELEASE.set(Some(4));
            chain.schedule(3);
            chain.schedule(6);
            chain.commit(BATCH_KIND_TRANSPARENT, &chain.heartbeat());
            let store = chain.store();
            let before = store.read_governance().unwrap();
            assert_eq!(before.require_memo_v2_activation_height(), Some(6));
            assert_eq!(before.amendment_supersession_records.len(), 1);
            chain.commit(BATCH_KIND_TRANSPARENT, &chain.heartbeat());
            let after = store.read_governance().unwrap();
            let replayed = verify_blocks(NodeOptions {
                data_dir: chain.dir.clone(),
            })
            .unwrap();
            assert_eq!(
                replayed.state_root,
                store.read_chain_tip().unwrap().state_root
            );
            assert_eq!(after.policy_cutover.as_ref().unwrap().height, 4);
            assert_eq!(after.profile_governance_nonce, 2);
            crate::keyed_ledger::forget_test_parent(&chain.dir).unwrap();
            assert_eq!(
                after.require_memo_v2_activation_height(),
                None,
                "the date 3 was replaced at 2, before it could ever take effect"
            );
        });
    }

    #[test]
    fn start_moved_past_the_switch_stays_off() {
        on_large_stack(|| {
            let chain = Chain::new(true);
            TEST_RELEASE.set(Some(6));
            chain.schedule(3);
            chain.commit(BATCH_KIND_TRANSPARENT, &chain.heartbeat());
            chain.commit(BATCH_KIND_TRANSPARENT, &chain.heartbeat());
            chain.schedule(9);
            chain.commit(BATCH_KIND_TRANSPARENT, &chain.heartbeat());
            let store = chain.store();
            assert_eq!(store.read_chain_tip().unwrap().height, 5);
            assert_eq!(
                store
                    .read_governance()
                    .unwrap()
                    .require_memo_v2_activation_height(),
                Some(9),
                "moving the start to 9 switched require-memo v2 off again before the switch"
            );
            chain.commit(BATCH_KIND_TRANSPARENT, &chain.heartbeat());
            let after = store.read_governance().unwrap();
            assert_eq!(after.policy_cutover.as_ref().unwrap().height, 6);
            crate::keyed_ledger::forget_test_parent(&chain.dir).unwrap();
            assert_eq!(after.require_memo_v2_activation_height(), None,
                "the start at 3 was replaced at 4; the pending start at 9 was removed at the switch");
        });
    }

    #[test]
    fn storage_switch_discards_due_schedule_before_proposal() {
        on_large_stack(|| {
            let chain = Chain::new(false);
            TEST_RELEASE.set(Some(3));
            chain.commit(BATCH_KIND_TRANSPARENT, &chain.heartbeat());
            let mut record = chain.storage_template(3);
            let a = chain.amendment(&record.authorization_kind(), 3);
            record.authorization_amendment_id = a.amendment_id.clone();
            chain.legacy(
                crate::consensus_artifacts::build_storage_commitment_activation_batch(
                    &chain.genesis,
                    a,
                    record,
                )
                .unwrap(),
            );
            let store = chain.store();
            assert_eq!(
                store
                    .read_governance()
                    .unwrap()
                    .storage_commitment_activation_height(),
                Some(3)
            );
            let projected = chain.projected();
            assert_eq!(projected.storage_commitment_activation_height(), None);
            assert!(projected
                .policy_cutover
                .unwrap()
                .pending
                .values()
                .any(|source| source == "storage_commitment_activations"));
            let file = chain.dir.join("heartbeat.json");
            atomic_write(&file, serde_json::to_vec(&chain.heartbeat()).unwrap()).unwrap();
            let propose = || {
                crate::mempool_proposals::build_ordered_batch_proposal_with_timings(
                    &store,
                    BATCH_KIND_TRANSPARENT,
                    &file,
                    Some(0),
                    None,
                )
            };
            TEST_RELEASE.set(None);
            propose().expect("without a switch height the same block is proposed");
            TEST_RELEASE.set(Some(3));
            let result = propose();
            assert!(result.is_ok(), "proposal at the switch: {:?}", result.err());
        });
    }

    #[derive(Clone, Copy)]
    enum Payload {
        Heartbeat,
        Payment,
        Orchard,
        BridgeDomain,
        Retirement,
    }

    /// A keyed second node is imported from an H-1 engine checkpoint; a plain
    /// one is a copy of the first node's directory at H-1, as after a restart.
    fn check_boundary(payload: Payload, keyed: bool) {
        use postfiat_rpc_sdk::root_accounts::{approve_payment, sign_root_payment};
        const HEIGHT: u64 = 3;
        const FEE: u64 = 5000;
        let chain = Chain::new(keyed);
        let dir = &chain.dir;
        let genesis = &chain.genesis;
        let store = chain.store();
        let domain = Domain {
            chain_hash: ChainHash::Sha3_384,
            chain_id: genesis.chain_id.clone(),
            genesis: hex_to_bytes(&genesis_hash(genesis))
                .unwrap()
                .try_into()
                .unwrap(),
            protocol_version: genesis.protocol_version,
        };
        let root: RootBackup =
            serde_json::from_slice(&fs::read(dir.join(FAUCET_KEY_FILE)).unwrap()).unwrap();
        let day = EverydayBackup::generate().unwrap();
        let appoint = sign_control(
            &root,
            &domain,
            Operation::Appoint(day.consent(&domain, root.address, 0).unwrap()),
            1,
            0,
            FEE,
        )
        .unwrap();
        commit_control(dir, std::str::from_utf8(&appoint).unwrap());
        chain.schedule(HEIGHT as u32);
        let parent = store.read_chain_tip().unwrap();
        assert_eq!(parent.height, HEIGHT - 1);
        let source = NodeOptions {
            data_dir: dir.clone(),
        };
        assert_eq!(
            verify_blocks(source.clone()).unwrap().state_root,
            parent.state_root
        );

        TEST_RELEASE.set(Some(HEIGHT));
        assert_eq!(
            verify_blocks(source.clone()).unwrap().state_root,
            parent.state_root
        );
        let projected = chain.projected();
        let pending = projected.policy_cutover.as_ref().unwrap();
        assert_eq!(pending.pending.len(), 1);
        assert_eq!(pending.parent, parent.block_hash);
        let id = pending.pending.keys().next().unwrap().clone();
        assert!(projected.require_memo_v2_activation_height().is_none());

        let cold = chain.tmp.path().join("receiver");
        let voter = if keyed { "validator-1" } else { "validator-0" };
        if keyed {
            let snapshot = chain.tmp.path().join("checkpoint");
            let genesis_file = chain.tmp.path().join("genesis.json");
            fs::write(&genesis_file, genesis.to_json().unwrap()).unwrap();
            assert_eq!(
                crate::keyed_ledger::export_checkpoint(dir, &snapshot).unwrap(),
                parent
            );
            let imported = crate::keyed_ledger::import_checkpoint(
                &cold,
                &snapshot,
                voter,
                &genesis_file,
                &dir.join(FAUCET_ACCOUNT_FILE),
                &dir.join(VALIDATOR_REGISTRY_GENESIS_FILE),
                &parent.state_root,
            )
            .unwrap();
            assert_eq!(imported, parent);
        } else {
            copy_fastpay_node_dir(dir, &cold);
            assert_eq!(NodeStore::new(&cold).read_chain_tip().unwrap(), parent);
        }
        let file = dir.join("switch.json");
        let kind = match payload {
            Payload::Heartbeat => {
                atomic_write(&file, serde_json::to_vec(&chain.heartbeat()).unwrap()).unwrap();
                BATCH_KIND_TRANSPARENT
            }
            Payload::Payment => {
                let mut payment = RootPayment {
                    account: root.address.to_string(),
                    epoch: 1,
                    recipient: RootBackup::generate(&domain).unwrap().address.to_string(),
                    amount: 1_000_000,
                    memos: vec![],
                    everyday_approval: None,
                };
                approve_payment(&day, &domain, &mut payment, 2, FEE).unwrap();
                let signed = sign_root_payment(&root, &domain, payment, 2, FEE).unwrap();
                submit_signed_asset_transaction_json_to_mempool(
                    SignedAssetTransactionJsonSubmitOptions {
                        data_dir: dir.clone(),
                        signed_asset_transaction_json: String::from_utf8(signed).unwrap(),
                    },
                )
                .unwrap();
                create_mempool_batch(MempoolBatchOptions {
                    data_dir: dir.clone(),
                    batch_file: file.clone(),
                    max_transactions: 1,
                })
                .unwrap();
                BATCH_KIND_TRANSPARENT
            }
            Payload::Orchard => {
                let action = test_orchard_action_for_genesis(genesis);
                let batch = crate::consensus_artifacts::build_shielded_action_batch(
                    genesis,
                    vec![ShieldedAction::OrchardV1(OrchardActionPayload {
                        action_json: serde_json::to_string(&action).unwrap(),
                    })],
                )
                .unwrap();
                atomic_write(&file, serde_json::to_vec(&batch).unwrap()).unwrap();
                BATCH_KIND_SHIELDED
            }
            Payload::BridgeDomain => {
                let action = BridgeAction::Domain(BridgeDomainAction {
                    domain_id: "switch-bridge".into(),
                    name: "Local bridge".into(),
                    source_chain: String::new(),
                    target_chain: String::new(),
                    bridge_id: String::new(),
                    door_account: String::new(),
                    inbound_cap: 100,
                    outbound_cap: 100,
                });
                let raw = crate::consensus_artifacts::build_bridge_action_batch(
                    genesis,
                    vec![action.clone()],
                )
                .unwrap();
                atomic_write(&file, serde_json::to_vec(&raw).unwrap()).unwrap();
                let refused = crate::mempool_proposals::build_ordered_batch_proposal_with_timings(
                    &store,
                    BATCH_KIND_BRIDGE,
                    &file,
                    Some(0),
                    None,
                )
                .err()
                .unwrap();
                assert!(
                    refused.to_string().contains("raw bridge batch"),
                    "{refused}"
                );
                let batch =
                    chain.decision(GovernanceActionBatch::new("", vec![]), Some(action), None);
                atomic_write(&file, serde_json::to_vec(&batch).unwrap()).unwrap();
                BATCH_KIND_GOVERNANCE
            }
            Payload::Retirement => {
                let mut batch = GovernanceActionBatch::new("", vec![]);
                batch.root_approval = Some(
                    serde_json::from_value(serde_json::json!({
                        "nonce": projected.profile_governance_nonce + 1,
                        "inclusion_height": HEIGHT, "retire_everyday_at": HEIGHT + 10
                    }))
                    .unwrap(),
                );
                let batch = chain.decision(batch, None, None);
                atomic_write(&file, serde_json::to_vec(&batch).unwrap()).unwrap();
                BATCH_KIND_GOVERNANCE
            }
        };
        let cert = certify(dir, &file, kind);
        let proposal_file = dir.join("epoch.proposal.json");
        validate_profile_vote_target(&cold, voter, &file, &proposal_file, None, HEIGHT).unwrap();
        let proposal =
            read_block_proposal_file(&proposal_file, genesis.large_block_files()).unwrap();
        let rows = apply(kind, dir, &file, &cert);
        assert_eq!(
            rows.len(),
            usize::from(!matches!(payload, Payload::Heartbeat))
        );
        assert!(rows.iter().all(|r| r.accepted), "{rows:?}");
        assert_eq!(rows, apply(kind, &cold, &file, &cert));
        let tip = store.read_chain_tip().unwrap();
        assert_eq!(tip.height, HEIGHT);
        assert_eq!(tip.state_root, proposal.state_root);
        let committed = store.read_governance().unwrap();
        assert_eq!(committed.policy_cutover.as_ref().unwrap(), pending);
        if matches!(payload, Payload::Retirement) {
            assert_eq!(
                store.read_ledger().unwrap().everyday_retirement_height,
                Some(HEIGHT + 10)
            );
        }
        let proof = create_history_archive_handoff(HistoryArchiveHandoffCreateOptions {
            data_dir: dir.clone(),
            from_height: 1,
            to_height: HEIGHT,
            output_file: dir.join("handoff.json"),
            archive_uri: None,
            overwrite: false,
        })
        .unwrap();
        let checkpoint = build_history_checkpoint_state(&store, HEIGHT, &proof).unwrap();
        assert_eq!(checkpoint.checkpoint_state_root, tip.state_root);
        assert_eq!(checkpoint.governance, committed);
        for path in [dir, &cold] {
            if keyed {
                crate::keyed_ledger::forget_test_parent(path).unwrap();
                crate::keyed_ledger::recover_before_service(path).unwrap();
            }
            let reopened = NodeStore::new(path);
            assert_eq!(reopened.read_chain_tip().unwrap(), tip);
            assert_eq!(reopened.read_governance().unwrap(), committed);
            assert_eq!(reopened.read_ledger().unwrap(), checkpoint.ledger);
            let replayed = replay::verify_replayed_blocks(
                &reopened,
                genesis,
                &reopened.read_blocks().unwrap(),
                &reopened.read_batch_archive().unwrap(),
                &reopened.read_receipts().unwrap(),
                replay::RegistryReplayPolicy::Historical,
            )
            .unwrap();
            assert_eq!(replayed, tip.state_root);
            assert_eq!(
                verify_state(NodeOptions {
                    data_dir: path.clone()
                })
                .unwrap()
                .block_log
                .state_root,
                tip.state_root
            );
            if keyed {
                crate::keyed_ledger::forget_test_parent(path).unwrap();
            }
        }
        let round_trip = |name: &str| {
            let snapshot = chain.tmp.path().join(format!("{name}-checkpoint"));
            let restored = chain.tmp.path().join(format!("{name}-restored"));
            let expected = store.read_chain_tip().unwrap();
            assert_eq!(crate::keyed_ledger::export_checkpoint(dir, &snapshot).unwrap(), expected);
            assert_eq!(
                crate::keyed_ledger::import_checkpoint(
                    &restored,
                    &snapshot,
                    voter,
                    &chain.tmp.path().join("genesis.json"),
                    &dir.join(FAUCET_ACCOUNT_FILE),
                    &dir.join(VALIDATOR_REGISTRY_GENESIS_FILE),
                    &expected.state_root,
                ).unwrap(),
                expected
            );
            let reopened = NodeStore::new(&restored);
            assert_eq!(reopened.read_governance().unwrap(), store.read_governance().unwrap());
            // Account rows are committed by address. The checkpoint walks
            // keys, while a live ledger can still have insertion order.
            let by_address = |mut ledger: LedgerState| {
                ledger.accounts.sort_by_key(|a| a.address.clone());
                ledger
            };
            assert_eq!(
                by_address(reopened.read_ledger().unwrap()),
                by_address(store.read_ledger().unwrap())
            );
            crate::keyed_ledger::forget_test_parent(&restored).unwrap();
        };
        if keyed {
            round_trip("switch");
        }
        let dismiss = chain.decision(GovernanceActionBatch::new("", vec![]), None, Some(id));
        chain.commit(BATCH_KIND_GOVERNANCE, &dismiss);
        let after = store.read_governance().unwrap();
        assert_eq!(
            after.profile_governance_nonce,
            committed.profile_governance_nonce + 1
        );
        assert!(after.policy_cutover.unwrap().pending.is_empty());
        assert_eq!(
            verify_blocks(source).unwrap().state_root,
            store.read_chain_tip().unwrap().state_root
        );
        if keyed {
            round_trip("after");
            crate::keyed_ledger::forget_test_parent(dir).unwrap();
        }
    }

    #[test]
    fn heartbeat_at_switch() {
        on_large_stack(|| check_boundary(Payload::Heartbeat, true));
    }

    #[test]
    fn plain_heartbeat_at_switch() {
        on_large_stack(|| check_boundary(Payload::Heartbeat, false));
    }

    #[test]
    fn payment_at_switch() {
        on_large_stack(|| check_boundary(Payload::Payment, true));
    }

    #[test]
    fn plain_payment_at_switch() {
        on_large_stack(|| check_boundary(Payload::Payment, false));
    }

    #[test]
    fn orchard_at_switch() {
        on_large_stack(|| check_boundary(Payload::Orchard, true));
    }

    #[test]
    fn plain_orchard_at_switch() {
        on_large_stack(|| check_boundary(Payload::Orchard, false));
    }

    #[test]
    fn bridge_domain_at_switch() {
        on_large_stack(|| check_boundary(Payload::BridgeDomain, true));
    }

    #[test]
    fn plain_bridge_domain_at_switch() {
        on_large_stack(|| check_boundary(Payload::BridgeDomain, false));
    }

    #[test]
    fn retirement_at_switch() {
        on_large_stack(|| check_boundary(Payload::Retirement, true));
    }

    #[test]
    fn plain_retirement_at_switch() {
        on_large_stack(|| check_boundary(Payload::Retirement, false));
    }
}

#[path = "policy_upgrade.rs"]
mod policy_upgrade;

#[test]
fn waits_for_room() {
    on_large_stack(|| exercise_epoch_mode(true, false, Some(1), Anchor::WaitsForRoom));
}

#[test]
fn removed_while_running() {
    on_large_stack(|| exercise_epoch_mode(true, false, Some(1), Anchor::RecoveryFit(false)));
}

#[test]
fn too_large_is_refused() {
    on_large_stack(|| exercise_epoch_mode(true, false, Some(1), Anchor::RecoveryFit(true)));
}
