//! The vote order of one certified FastPay payment never changes acceptance or state.
use super::*;
use postfiat_types::*;

fn install_committee(
    dir: &Path,
    keys: &ValidatorKeyFile,
    genesis: &Genesis,
) -> io::Result<FastPayRecoveryCommitteeV1> {
    let committee = FastPayRecoveryCommitteeV1::from_public_keys(
        genesis.chain_id.clone(),
        genesis_hash(genesis),
        genesis.protocol_version,
        1,
        2,
        10_000,
        keys.validators
            .iter()
            .map(|v| (v.node_id.clone(), v.public_key_hex.clone()))
            .collect(),
    )
    .map_err(io::Error::other)?;
    let payload = FastPayRecoveryGovernancePayloadV1 {
        committee: committee.clone(),
        policy: FastPayRecoveryPolicyV1 {
            retired_schemes: Default::default(),
            schema: FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
            activation_height: 2,
            max_validity_blocks: 4,
            max_recovery_blocks: 4,
        },
    };
    let validators = local_validator_ids(6)?;
    let payload_file = dir.join("policy.json");
    let amendment_file = dir.join("amendment.json");
    atomic_write(&payload_file, serde_json::to_vec(&payload)?)?;
    create_fastpay_recovery_governance_bootstrap(FastPayRecoveryGovernanceBootstrapOptions {
        data_dir: dir.into(),
        validators: validators.clone(),
        support: validators,
        veto_until_height: 0,
        payload_file: payload_file.clone(),
        amendment_file: amendment_file.clone(),
        batch_file: dir.join("unsigned.json"),
    })?;
    let mut authorizations = Vec::new();
    for (validator, validator_key_file) in
        super::consensus_history::write_split_validator_key_files(dir, keys)
    {
        let file = dir.join(format!("{validator}-auth.json"));
        sign_governance_amendment_authorization(GovernanceAuthorizationSignOptions {
            data_dir: dir.into(),
            amendment_file: amendment_file.clone(),
            validator,
            validator_key_file,
            proposal_slot: 1,
            expires_at_height: 4,
            authorization_file: file.clone(),
        })?;
        authorizations.push(file);
    }
    let signed_amendment_file = dir.join("signed.json");
    assemble_signed_governance_amendment(GovernanceAmendmentAssembleOptions {
        data_dir: dir.into(),
        amendment_file,
        authorization_files: authorizations,
        proposal_slot: 1,
        output_file: signed_amendment_file.clone(),
    })?;
    let batch_file = dir.join("bootstrap.json");
    assemble_signed_fastpay_recovery_governance_bootstrap(
        SignedFastPayRecoveryGovernanceBootstrapOptions {
            data_dir: dir.into(),
            payload_file,
            signed_amendment_file,
            proposal_slot: 1,
            batch_file: batch_file.clone(),
        },
    )?;
    let receipts = apply_governance_batch(ApplyBatchOptions {
        data_dir: dir.into(),
        batch_file,
        certificate_file: None,
    })?;
    assert!(receipts[0].accepted, "{receipts:?}");
    Ok(committee)
}

fn payment(
    committee: &FastPayRecoveryCommitteeV1,
    validators: &ValidatorKeyFile,
    owner: &postfiat_crypto_provider::MlDsa65KeyPair,
    input: &OwnedObject,
    height: u64,
    nonce: u64,
) -> OwnedTransferCertificateV3 {
    let mut order = OwnedTransferOrderV3 {
        domain: committee.certificate_domain(),
        recovery: FastPayOrderRecoveryV1 {
            owner_key_epoch: None,
            schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
            committee_epoch: 1,
            lock_id: String::new(),
            valid_from_height: height,
            expires_at_height: height + 2,
            recovery_closes_at_height: height + 4,
        },
        inputs: vec![OwnedObjectRef {
            id: input.id.clone(),
            version: input.version,
        }],
        outputs: vec![OwnedOutputSpec {
            owner_pubkey_hex: input.owner_pubkey_hex.clone(),
            value: input.value - 1,
            asset: input.asset.clone(),
        }],
        fee: 1,
        nonce,
        memos: vec![],
    };
    order.recovery.lock_id = fastpay_transfer_lock_id_v1(&order);
    let bytes = postfiat_execution::owned_transfer_v3_signing_bytes(&order);
    let sign = |key: &[u8]| {
        bytes_to_hex(
            &ml_dsa_65_sign_with_context(
                key,
                &bytes,
                postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            )
            .unwrap(),
        )
    };
    let votes = validators
        .validators
        .iter()
        .take(5)
        .map(|v| OwnedTransferVote {
            validator_id: v.node_id.clone(),
            signature_hex: sign(&hex_to_bytes(&v.private_key_hex).unwrap()),
        })
        .collect();
    OwnedTransferCertificateV3 {
        order,
        owner_pubkey_hex: input.owner_pubkey_hex.clone(),
        owner_signature_hex: sign(&owner.private_key),
        votes,
    }
}

struct Fixture {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    store: NodeStore,
    genesis: Genesis,
    /// Certificate with its votes in reverse validator order.
    reversed: OwnedTransferCertificateV3,
}

fn fixture() -> io::Result<Fixture> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("validator");
    let mut genesis = Genesis::new_with_validator_count("vote-order", 6);
    genesis.replicated_state_v2_activation_height = Some(1);
    genesis.ordered_history_v2_activation_height = Some(1);
    #[cfg(feature = "keyed-ledger")]
    {
        genesis.ledger_engine_activation_height = Some(1);
        genesis.ledger_engine_row_version = Some(1);
    }
    genesis.fastpay_recovery_v2_activation_height = Some(1);
    init_with_genesis(dir.clone(), "validator-0".into(), genesis.clone())?;
    let store = NodeStore::new(&dir);
    let keys = read_validator_key_file(&dir.join(VALIDATOR_KEYS_FILE))?;
    let committee = install_committee(&dir, &keys, &genesis)?;
    let faucet = read_transfer_key_file(&dir, None)?;
    let owner = ml_dsa_65_keygen_from_seed(&[71; 32]);
    let deposit = super::fastpay_payment_safety::signed_owned_deposit_for_test(
        &genesis,
        &faucet,
        owner.public_key.clone(),
        1,
        101,
        [27; 32],
    );
    assert!(
        super::fastpay_payment_safety::commit_fastlane_primary_for_test(&dir, "deposit", deposit)
            .accepted
    );
    let parent = store.read_ledger()?;
    let height = store.read_chain_tip()?.height;
    let mut reversed = payment(&committee, &keys, &owner, &parent.owned_objects[0], height, 1);
    reversed
        .votes
        .sort_by(|a, b| b.validator_id.cmp(&a.validator_id));
    Ok(Fixture {
        _tmp: tmp,
        dir,
        store,
        genesis,
        reversed,
    })
}

fn transfer_votes(fence: &mut FastPayVersionFenceV1) -> &mut Vec<OwnedTransferVote> {
    match fence.certificate.as_mut() {
        Some(FastPayCertificateV1::Transfer(certificate)) => &mut certificate.votes,
        other => panic!("unexpected certificate {other:?}"),
    }
}

fn is_sorted(votes: &[OwnedTransferVote]) -> bool {
    votes.windows(2).all(|w| w[0].validator_id < w[1].validator_id)
}

/// Local durable effect plus peer variants: other vote order, other vote set, other signature.
fn local_and_variants(
    fixture: &Fixture,
) -> io::Result<(LedgerState, [FastPayVersionFenceV1; 4])> {
    owned_apply_v3_typed(
        NodeOptions {
            data_dir: fixture.dir.clone(),
        },
        fixture.reversed.clone(),
        "validator-0",
    )?;
    let ledger = crate::fastpay_recovery_node::read_fastpay_ledger(&fixture.store)?;
    let local = ledger.fastpay_version_fences.last().unwrap().clone();
    let mut reordered = local.clone();
    transfer_votes(&mut reordered).reverse();
    let mut fewer = local.clone();
    transfer_votes(&mut fewer).pop();
    let mut resigned = local.clone();
    let signature = &mut transfer_votes(&mut resigned)[0].signature_hex;
    let last = if signature.ends_with('0') { "1" } else { "0" };
    signature.replace_range(signature.len() - 1.., last);
    Ok((ledger, [local, reordered, fewer, resigned]))
}

const OMITTED: &str = "omitted a locally durable unanchored FastPay effect";

#[test]
fn fastpay_entry_point_stores_canonical_vote_order() -> io::Result<()> {
    let fixture = fixture()?;
    assert!(!is_sorted(&fixture.reversed.votes));
    let (ledger, [local, ..]) = local_and_variants(&fixture)?;
    let FastPayCertificateV1::Transfer(stored) = local.certificate.as_ref().unwrap() else {
        panic!("transfer certificate expected");
    };
    assert!(is_sorted(&stored.votes));
    assert_eq!(ledger.fastpay_version_fences.len(), 1);
    #[cfg(feature = "keyed-ledger")]
    crate::keyed_ledger::forget_test_parent(&fixture.dir)?;
    Ok(())
}

#[test]
fn fastpay_proposal_check_forgives_only_vote_order() -> io::Result<()> {
    let fixture = fixture()?;
    let (ledger, [_, reordered, fewer, resigned]) = local_and_variants(&fixture)?;
    let shielded = fixture.store.read_shielded()?;
    let check = |fence: &FastPayVersionFenceV1| {
        crate::block_replay_wallet::reconcile_fastpay_pre_state_effects(
            &fixture.store,
            &mut ledger.clone(),
            &shielded,
            std::slice::from_ref(fence),
        )
    };
    check(&reordered).expect("same payment, other vote order");
    for refused in [&fewer, &resigned] {
        let error = check(refused).expect_err("different certificate");
        assert!(error.to_string().contains(OMITTED), "{error}");
    }
    // The account-budget copy of the check (root-account genesis).
    let mut genesis = fixture.genesis.clone();
    genesis.root_account_hash = Some(postfiat_types::root_accounts::ChainHash::Sha3_384);
    let batch = postfiat_mempool_dag::build_transaction_batch(&mempool_batch_domain(&genesis), vec![])
        .unwrap()
        .batch;
    let budget = |fence: &FastPayVersionFenceV1| {
        crate::account_block_budget::block_effects(
            &fixture.store,
            &genesis,
            &mut ledger.clone(),
            &shielded,
            &batch,
            Some(std::slice::from_ref(fence)),
            false,
        )
    };
    budget(&reordered).expect("budget site: same payment, other vote order");
    for refused in [&fewer, &resigned] {
        let error = budget(refused).expect_err("budget site: different certificate");
        assert!(error.to_string().contains(OMITTED), "{error}");
    }
    #[cfg(feature = "keyed-ledger")]
    crate::keyed_ledger::forget_test_parent(&fixture.dir)?;
    Ok(())
}

#[test]
fn fastpay_block_state_root_ignores_local_vote_order() -> io::Result<()> {
    let fixture = fixture()?;
    let (canonical, [_, reordered, ..]) = local_and_variants(&fixture)?;
    // A node that kept the arrival order before canonical storage.
    let mut arrival = canonical.clone();
    transfer_votes(arrival.fastpay_version_fences.last_mut().unwrap()).reverse();
    let shielded = fixture.store.read_shielded()?;
    let (gov, bridge) = (fixture.store.read_governance()?, fixture.store.read_bridge()?);
    let mut roots = Vec::new();
    for mut ledger in [canonical, arrival] {
        crate::block_replay_wallet::reconcile_fastpay_pre_state_effects(
            &fixture.store,
            &mut ledger,
            &shielded,
            std::slice::from_ref(&reordered),
        )?;
        roots.push(crate::lifecycle_queries::replicated_state_root_of_parts(
            &fixture.store,
            &fixture.genesis,
            &gov,
            &ledger,
            &shielded,
            &bridge,
        )?);
        #[cfg(feature = "keyed-ledger")]
        roots.push(format!("{:?}", crate::keyed_ledger::full_root(&ledger)?));
    }
    let half = roots.len() / 2;
    assert_eq!(roots[..half], roots[half..]);
    #[cfg(feature = "keyed-ledger")]
    crate::keyed_ledger::forget_test_parent(&fixture.dir)?;
    Ok(())
}
