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
    let signed_amendment_file = sign_amendment(dir, keys, amendment_file, 1)?;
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

fn sign_amendment(
    dir: &Path,
    keys: &ValidatorKeyFile,
    amendment_file: PathBuf,
    proposal_slot: u64,
) -> io::Result<PathBuf> {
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
            proposal_slot,
            expires_at_height: proposal_slot + 3,
            authorization_file: file.clone(),
        })?;
        authorizations.push(file);
    }
    let signed_amendment_file = dir.join("signed.json");
    assemble_signed_governance_amendment(GovernanceAmendmentAssembleOptions {
        data_dir: dir.into(),
        amendment_file,
        authorization_files: authorizations,
        proposal_slot,
        output_file: signed_amendment_file.clone(),
    })?;
    Ok(signed_amendment_file)
}

fn payment(
    committee: &FastPayRecoveryCommitteeV1,
    validators: &ValidatorKeyFile,
    owner: &postfiat_crypto_provider::MlDsa65KeyPair,
    input: &OwnedObject,
    height: u64,
    nonce: u64,
    fee: u64,
) -> OwnedTransferCertificateV3 {
    let order = OwnedTransferOrderV3 {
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
            value: input.value - fee,
            asset: input.asset.clone(),
        }],
        fee,
        nonce,
        memos: vec![],
    };
    sign_payment(order, validators, owner)
}

fn sign_payment(
    mut order: OwnedTransferOrderV3,
    validators: &ValidatorKeyFile,
    owner: &postfiat_crypto_provider::MlDsa65KeyPair,
) -> OwnedTransferCertificateV3 {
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
        owner_pubkey_hex: bytes_to_hex(&owner.public_key),
        owner_signature_hex: sign(&owner.private_key),
        votes,
    }
}

fn unwrap(
    transfer: &OwnedTransferCertificateV3,
    validators: &ValidatorKeyFile,
    owner: &postfiat_crypto_provider::MlDsa65KeyPair,
    input: &OwnedObject,
) -> OwnedUnwrapCertificateV3 {
    let mut order = OwnedUnwrapOrderV3 {
        domain: transfer.order.domain.clone(),
        recovery: transfer.order.recovery.clone(),
        inputs: transfer.order.inputs.clone(),
        to_address: "pffencestatusunwrap000000000000000000001".into(),
        amount: input.value - 1,
        fee: 1,
        asset: input.asset.clone(),
        nonce: 2,
        memos: vec![],
    };
    order.recovery.lock_id = fastpay_unwrap_lock_id_v1(&order);
    let bytes = postfiat_execution::owned_unwrap_v3_signing_bytes(&order);
    let sign = |key: &[u8]| {
        bytes_to_hex(
            &ml_dsa_65_sign_with_context(key, &bytes, postfiat_execution::OWNED_UNWRAP_CONTEXT_V3)
                .unwrap(),
        )
    };
    let votes = validators
        .validators
        .iter()
        .take(5)
        .map(|v| OwnedUnwrapVote {
            validator_id: v.node_id.clone(),
            signature_hex: sign(&hex_to_bytes(&v.private_key_hex).unwrap()),
        })
        .collect();
    OwnedUnwrapCertificateV3 {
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
    /// Unwrap of the same input, votes in reverse validator order.
    reversed_unwrap: OwnedUnwrapCertificateV3,
    /// Independent payment of a second object, votes in validator order.
    other: OwnedTransferCertificateV3,
}

fn fixture() -> io::Result<Fixture> {
    fixture_with(true)
}

/// `transactional: false` keeps legacy JSON storage (no ordered history v2).
fn fixture_with(transactional: bool) -> io::Result<Fixture> {
    #[cfg(feature = "new-devnet-accounts")]
    if transactional {
        return engine_fixture();
    }
    legacy_fixture(transactional, 1)
}

#[cfg(feature = "new-devnet-accounts")]
fn engine_fixture() -> io::Result<Fixture> {
    use super::fastpay_compact_fences::{fund_inputs, install_committee};
    use postfiat_crypto_provider::signature::sign;
    use postfiat_execution::{owned_unwrap_v3_signing_bytes, OWNED_UNWRAP_CONTEXT_V3};
    use root_accounts::{everyday_lane_context, EVERYDAY};

    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("validator");
    let mut genesis = Genesis::new_with_validator_count("vote-order", 6);
    genesis.fastpay_recovery_v2_activation_height = Some(1);
    genesis.fastpay_compact_recovery_activation_height = Some(1);
    let council = super::fastpay_account_epoch::init_engine_profile(&dir, &mut genesis)?;
    let store = NodeStore::new(&dir);
    let keys = read_validator_key_file(&dir.join(VALIDATOR_KEYS_FILE))?;
    let committee = install_committee(&dir, &keys, &genesis, &council)?;
    let owner = fund_inputs(&dir, &genesis, 2, 101)?;
    let parent = store.read_ledger()?;
    let height = store.read_chain_tip()?.height;
    let payment = |input: &OwnedObject, nonce| {
        super::fastpay_account_epoch::certified_transfer(
            &committee,
            &keys,
            &owner,
            vec![OwnedObjectRef {
                id: input.id.clone(),
                version: input.version,
            }],
            vec![OwnedOutputSpec {
                owner_pubkey_hex: input.owner_pubkey_hex.clone(),
                value: input.value - 1,
                asset: input.asset.clone(),
            }],
            1,
            nonce,
            (height, height + 2, height + 4),
        )
        .1
    };
    let input = &parent.owned_objects[0];
    let reversed = reversed_votes(payment(input, 1));
    let other = payment(&parent.owned_objects[1], 3);
    let mut order = OwnedUnwrapOrderV3 {
        domain: reversed.order.domain.clone(),
        recovery: reversed.order.recovery.clone(),
        inputs: reversed.order.inputs.clone(),
        to_address: input.owner_address.clone().unwrap(),
        amount: input.value - 1,
        fee: 1,
        asset: input.asset.clone(),
        nonce: 2,
        memos: vec![],
    };
    order.recovery.lock_id = fastpay_unwrap_lock_id_v1(&order);
    let bytes = owned_unwrap_v3_signing_bytes(&order);
    let reversed_unwrap = OwnedUnwrapCertificateV3 {
        order,
        owner_pubkey_hex: input.owner_pubkey_hex.clone(),
        owner_signature_hex: bytes_to_hex(
            &sign(
                EVERYDAY,
                &owner.private_key,
                &everyday_lane_context(OWNED_UNWRAP_CONTEXT_V3, 1),
                &bytes,
            )
            .unwrap(),
        ),
        votes: keys
            .validators
            .iter()
            .take(committee.quorum)
            .rev()
            .map(|v| OwnedUnwrapVote {
                validator_id: v.node_id.clone(),
                signature_hex: bytes_to_hex(
                    &sign(
                        validator_profile::ACTIVE,
                        &hex_to_bytes(&v.private_key_hex).unwrap(),
                        OWNED_UNWRAP_CONTEXT_V3,
                        &bytes,
                    )
                    .unwrap(),
                ),
            })
            .collect(),
    };
    assert!(store.transactional_store()?.ledger()?.is_none());
    Ok(Fixture {
        _tmp: tmp,
        dir,
        store,
        genesis,
        reversed,
        reversed_unwrap,
        other,
    })
}

fn legacy_fixture(transactional: bool, fee: u64) -> io::Result<Fixture> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("validator");
    let mut genesis = Genesis::new_with_validator_count("vote-order", 6);
    genesis.replicated_state_v2_activation_height = Some(1);
    genesis.ordered_history_v2_activation_height = transactional.then_some(1);
    // These archived V3 orders use legacy owner and committee keys even
    // when the binary also supports root-account engine chains.
    genesis.fastpay_recovery_v2_activation_height = Some(1);
    init_with_genesis(dir.clone(), "validator-0".into(), genesis.clone())?;
    let store = NodeStore::new(&dir);
    let keys = read_validator_key_file(&dir.join(VALIDATOR_KEYS_FILE))?;
    let committee = install_committee(&dir, &keys, &genesis)?;
    let faucet = read_transfer_key_file(&dir, None)?;
    let owner = ml_dsa_65_keygen_from_seed(&[71; 32]);
    for (sequence, nonce) in [(1, [27; 32]), (2, [28; 32])] {
        let deposit = super::fastpay_payment_safety::signed_owned_deposit_for_test(
            &genesis,
            &faucet,
            owner.public_key.clone(),
            sequence,
            100 + fee,
            nonce,
        );
        assert!(
            super::fastpay_payment_safety::commit_fastlane_primary_for_test(
                &dir, "deposit", deposit
            )
            .accepted
        );
    }
    let parent = store.read_ledger()?;
    let height = store.read_chain_tip()?.height;
    let reversed = reversed_votes(payment(
        &committee,
        &keys,
        &owner,
        &parent.owned_objects[0],
        height,
        1,
        fee,
    ));
    let mut reversed_unwrap = unwrap(&reversed, &keys, &owner, &parent.owned_objects[0]);
    reversed_unwrap
        .votes
        .sort_by(|a, b| b.validator_id.cmp(&a.validator_id));
    let other = payment(
        &committee,
        &keys,
        &owner,
        &parent.owned_objects[1],
        height,
        3,
        fee,
    );
    assert!(is_sorted(&other.votes));
    assert_eq!(store.transactional_storage_active()?, transactional);
    Ok(Fixture {
        _tmp: tmp,
        dir,
        store,
        genesis,
        reversed,
        reversed_unwrap,
        other,
    })
}

fn reversed_votes(mut certificate: OwnedTransferCertificateV3) -> OwnedTransferCertificateV3 {
    certificate
        .votes
        .sort_by(|a, b| b.validator_id.cmp(&a.validator_id));
    certificate
}

fn sorted_votes(mut certificate: OwnedTransferCertificateV3) -> OwnedTransferCertificateV3 {
    certificate.canonicalize_votes();
    certificate
}

fn apply(dir: &Path, certificate: &OwnedTransferCertificateV3) -> io::Result<()> {
    owned_apply_v3_typed(
        NodeOptions { data_dir: dir.to_path_buf() },
        certificate.clone(),
        "validator-0",
    )?;
    Ok(())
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
    apply(&fixture.dir, &fixture.reversed)?;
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
fn fastpay_entry_point_stores_the_arrival_vote_order() -> io::Result<()> {
    let fixture = fixture()?;
    assert!(!is_sorted(&fixture.reversed.votes));
    let (ledger, [local, ..]) = local_and_variants(&fixture)?;
    let FastPayCertificateV1::Transfer(stored) = local.certificate.as_ref().unwrap() else {
        panic!("transfer certificate expected");
    };
    assert_eq!(stored, &fixture.reversed);
    assert_eq!(ledger.fastpay_version_fences.len(), 1);
    #[cfg(feature = "keyed-ledger")]
    crate::keyed_ledger::forget_test_parent(&fixture.dir)?;
    Ok(())
}

#[test]
fn fastpay_proposal_check_forgives_only_vote_order() -> io::Result<()> {
    let fixture = fixture()?;
    let (ledger, [local, reordered, fewer, resigned]) = local_and_variants(&fixture)?;
    let shielded = fixture.store.read_shielded()?;
    let check = |fence: &FastPayVersionFenceV1| {
        let mut next = ledger.clone();
        crate::block_replay_wallet::reconcile_fastpay_pre_state_effects(
            &fixture.store,
            &mut next,
            &shielded,
            std::slice::from_ref(fence),
        )
        .map(|_| next)
    };
    check(&local).expect("same payment");
    let replayed = check(&reordered).expect("same payment, other vote order");
    // The block's copy replaces the local one.
    assert_eq!(replayed.fastpay_fence(&reordered.lock_id), Some(&reordered));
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
    let (stored, [_, reordered, ..]) = local_and_variants(&fixture)?;
    // A ledger that already holds the block's vote order.
    let mut other = stored.clone();
    transfer_votes(other.fastpay_version_fences.last_mut().unwrap()).reverse();
    let shielded = fixture.store.read_shielded()?;
    let (gov, bridge) = (fixture.store.read_governance()?, fixture.store.read_bridge()?);
    let mut roots = Vec::new();
    for mut ledger in [stored, other] {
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
    forget_parents(&[&fixture.dir])
}

/// Proposal, five votes and the aggregated certificate for `batch_file`.
fn certify_block(
    proposer: &Path,
    batch_file: &Path,
    kind: &str,
) -> io::Result<(Vec<FastPayVersionFenceV1>, PathBuf)> {
    let proposer = proposer.to_path_buf();
    let batch_file = batch_file.to_path_buf();
    let keys = read_validator_key_file(&proposer.join(VALIDATOR_KEYS_FILE))?;
    let proposal_file = proposer.join("anchor.proposal.json");
    #[cfg(feature = "new-devnet-accounts")]
    if NodeStore::new(&proposer).read_genesis()?.validator_profile.is_some() {
        let certificate = super::genesis_external_lane_tests::release_path::signed_batch_certificate(
            &proposer, &batch_file, "anchor", kind, &proposer.join(VALIDATOR_KEYS_FILE),
        );
        let proposal: BlockProposalFile = serde_json::from_slice(&fs::read(proposal_file)?)?;
        return Ok((proposal.fastpay_pre_state_effects, certificate));
    }
    let proposal = propose_batch(BatchProposalOptions {
        data_dir: proposer.clone(),
        verify_block_log: true,
        batch_kind: Some(kind.to_string()),
        batch_file: batch_file.clone(),
        proposal_file: proposal_file.clone(),
        view: Some(0),
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })?;
    let mut vote_files = Vec::new();
    for validator in keys.validators.iter().take(5) {
        vote_files.push(vote(&proposer, &proposer, &batch_file, &validator.node_id)?);
    }
    let certificate_file = proposer.join("anchor.certificate.json");
    aggregate_verified_block_certificate(BlockCertificateOptions {
        data_dir: proposer.clone(),
        verify_block_log: true,
        batch_file: Some(batch_file.clone()),
        proposal_file: Some(proposal_file),
        timeout_certificate_file: None,
        block_height: Some(proposal.block_height),
        vote_files,
        certificate_file: certificate_file.clone(),
    })?;
    Ok((proposal.fastpay_pre_state_effects, certificate_file))
}

/// `voter` checks the proposal `proposer` wrote for `batch_file` and votes.
fn vote(voter: &Path, proposer: &Path, batch_file: &Path, validator: &str) -> io::Result<PathBuf> {
    let vote_file = voter.join(format!("{validator}.vote.json"));
    create_block_vote(BlockVoteOptions {
        data_dir: voter.to_path_buf(),
        verify_block_log: true,
        key_file: voter.join(VALIDATOR_KEYS_FILE),
        validator_id: Some(validator.to_string()),
        batch_file: Some(batch_file.to_path_buf()),
        proposal_file: Some(proposer.join("anchor.proposal.json")),
        timeout_certificate_file: None,
        block_height: Some(NodeStore::new(voter).read_chain_tip()?.height + 1),
        vote_file: vote_file.clone(),
    })?;
    Ok(vote_file)
}

fn replicated_root(store: &NodeStore, genesis: &Genesis) -> io::Result<String> {
    crate::lifecycle_queries::replicated_state_root_of_parts(
        store,
        genesis,
        &store.read_governance()?,
        &store.read_ledger()?,
        &store.read_shielded()?,
        &store.read_bridge()?,
    )
}

/// What a node keeps after a block, read back as after a restart.
#[derive(Debug, PartialEq)]
struct NodeBytes {
    ledger: Vec<u8>,
    fastpay_ledger: Vec<u8>,
    journal: Vec<u8>,
    root: String,
    tip_root: String,
}

fn assert_same(left: &NodeBytes, right: &NodeBytes, label: &str) {
    if left == right {
        return;
    }
    for (name, l, r) in [
        ("ledger", &left.ledger, &right.ledger),
        ("fastpay_ledger", &left.fastpay_ledger, &right.fastpay_ledger),
        ("journal", &left.journal, &right.journal),
    ] {
        if l == r {
            continue;
        }
        let parse = |b: &[u8]| serde_json::from_slice::<serde_json::Value>(b).unwrap();
        let (l, r) = (parse(l), parse(r));
        for (key, value) in l.as_object().unwrap() {
            if r.get(key) != Some(value) {
                panic!("{label}: {name}.{key}\n left: {value}\nright: {:?}", r.get(key));
            }
        }
        panic!("{label}: {name} differs");
    }
    assert_eq!(left, right, "{label}");
}

fn node_bytes(dir: &Path, genesis: &Genesis) -> io::Result<NodeBytes> {
    #[cfg(feature = "keyed-ledger")]
    crate::keyed_ledger::forget_test_parent(dir)?;
    let store = NodeStore::new(dir);
    Ok(NodeBytes {
        ledger: serde_json::to_vec(&store.read_ledger()?)?,
        fastpay_ledger: serde_json::to_vec(&crate::fastpay_recovery_node::read_fastpay_ledger(
            &store,
        )?)?,
        journal: crate::fastpay_recovery_node::fastpay_speculative_journal_snapshot_bytes(dir)?,
        root: replicated_root(&store, genesis)?,
        tip_root: store.read_chain_tip()?.state_root,
    })
}

fn bridge_batch(dir: &Path, name: &str) -> io::Result<PathBuf> {
    let batch_file = dir.join(format!("{name}.batch.json"));
    create_bridge_domain_batch(BridgeDomainBatchOptions {
        data_dir: dir.to_path_buf(),
        domain_id: name.into(),
        name: name.into(),
        source_chain: String::new(),
        target_chain: String::new(),
        bridge_id: String::new(),
        door_account: String::new(),
        inbound_cap: 100,
        outbound_cap: 100,
        batch_file: batch_file.clone(),
    })?;
    Ok(batch_file)
}

fn transfer_batch(dir: &Path, name: &str) -> io::Result<PathBuf> {
    let batch_file = dir.join(format!("{name}.batch.json"));
    #[cfg(feature = "new-devnet-accounts")]
    {
        let store = NodeStore::new(dir);
        let genesis = store.read_genesis()?;
        if genesis.validator_profile.is_some() {
            let batch = super::replicated_state_activation::engine_transfer_batch(
                &store,
                &genesis,
                &store.read_ledger()?,
            );
            write_batch_file(&batch_file, &batch)?;
            return Ok(batch_file);
        }
    }
    create_transfer_batch(BatchTransferOptions {
        data_dir: dir.to_path_buf(),
        key_file: None,
        to: read_transfer_key_file(dir, None)?.address,
        amount: 1,
        batch_file: batch_file.clone(),
    })?;
    Ok(batch_file)
}

fn apply_block(
    dir: &Path,
    batch_file: &Path,
    certificate_file: Option<&Path>,
    bridge: bool,
) -> io::Result<()> {
    #[cfg(feature = "new-devnet-accounts")]
    let generated = if certificate_file.is_none()
        && NodeStore::new(dir)
            .read_genesis()?
            .validator_profile
            .is_some()
    {
        Some(super::fastpay_account_epoch::certify(
            dir,
            batch_file,
            BATCH_KIND_TRANSPARENT,
        ))
    } else {
        None
    };
    #[cfg(feature = "new-devnet-accounts")]
    let certificate_file = certificate_file.or(generated.as_deref());
    let options = ApplyBatchOptions {
        data_dir: dir.to_path_buf(),
        batch_file: batch_file.to_path_buf(),
        certificate_file: certificate_file.map(Path::to_path_buf),
    };
    let receipts = if bridge {
        apply_bridge_batch(options)?
    } else {
        apply_batch(options)?
    };
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
    Ok(())
}

fn forget_parents(dirs: &[&PathBuf]) -> io::Result<()> {
    #[cfg(feature = "keyed-ledger")]
    for dir in dirs {
        crate::keyed_ledger::forget_test_parent(dir)?;
    }
    let _ = dirs;
    Ok(())
}

/// Two payments applied B,A with other vote orders by a holder, A,B by the
/// proposer: the holder votes for the block and afterwards keeps the same
/// bytes as a fresh peer. A minority peer whose unwrap the block replaces
/// rolls it back and reaches the same ledger.
fn holder_matches_a_fresh_peer(transactional: bool, bridge: bool) -> io::Result<()> {
    let fixture = fixture_with(transactional)?;
    let proposer = fixture.dir.clone();
    let peer = |name: &str| {
        let dir = fixture._tmp.path().join(name);
        super::fastpay_payment_safety::copy_fastpay_node_dir(&proposer, &dir);
        dir
    };
    let (fresh, holder, minority) = (peer("fresh"), peer("holder"), peer("minority"));
    let mut pair = [sorted_votes(fixture.reversed.clone()), fixture.other.clone()];
    pair.sort_by(|a, b| a.order.recovery.lock_id.cmp(&b.order.recovery.lock_id));
    for certificate in &pair {
        apply(&proposer, certificate)?;
    }
    for certificate in pair.iter().rev() {
        apply(&holder, &reversed_votes(certificate.clone()))?;
    }
    owned_unwrap_apply_v3(
        NodeOptions { data_dir: minority.clone() },
        &serde_json::to_string(&fixture.reversed_unwrap)?,
        "validator-0",
    )?;
    let (batch_file, kind) = if bridge {
        (bridge_batch(&proposer, "vote-order")?, BATCH_KIND_BRIDGE)
    } else {
        (transfer_batch(&proposer, "vote-order")?, BATCH_KIND_TRANSPARENT)
    };
    let (effects, certificate_file) = certify_block(&proposer, &batch_file, kind)?;
    assert_eq!(effects.len(), 2);
    assert!(effects.iter().all(|e| is_sorted(transfer_votes(&mut e.clone()))));
    vote(&holder, &proposer, &batch_file, "validator-5")?;
    for dir in [&proposer, &holder, &fresh, &minority] {
        apply_block(dir, &batch_file, Some(&certificate_file), bridge)?;
    }
    // Legacy JSON keeps anchored journal records until the next FastPay apply
    // on every node that applied them, the proposer included: compare locks.
    let bytes = |dir: &Path| -> io::Result<NodeBytes> {
        let mut bytes = node_bytes(dir, &fixture.genesis)?;
        if !transactional {
            let journal: serde_json::Value = serde_json::from_slice(&bytes.journal)?;
            let mut locks: Vec<_> = journal["effects"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e["fence"]["lock_id"].as_str().unwrap().to_string())
                .collect();
            locks.sort();
            bytes.journal = serde_json::to_vec(&locks)?;
        }
        Ok(bytes)
    };
    let expected = bytes(&proposer)?;
    if transactional {
        assert_same(&node_bytes(&fresh, &fixture.genesis)?, &expected, "fresh");
    } else {
        let fresh = node_bytes(&fresh, &fixture.genesis)?;
        assert_same(&NodeBytes { journal: expected.journal.clone(), ..fresh }, &expected, "fresh");
    }
    let ledger = NodeStore::new(&fresh).read_ledger()?;
    for effect in &effects {
        assert_eq!(ledger.fastpay_fence(&effect.lock_id), Some(effect));
    }
    assert_same(&bytes(&holder)?, &expected, "holder");
    // The minority keeps its rolled-back unwrap in the journal for recovery.
    let rolled_back = node_bytes(&minority, &fixture.genesis)?;
    assert_same(
        &NodeBytes { journal: expected.journal.clone(), ..rolled_back },
        &expected,
        "minority",
    );
    for dir in [&proposer, &holder, &fresh, &minority] {
        forget_parents(&[dir])?;
        let options = NodeOptions { data_dir: dir.clone() };
        verify_blocks(options.clone())?;
        verify_state(options)?;
    }
    // The next block applies on the restarted holder.
    let next = transfer_batch(&holder, "next")?;
    apply_block(&holder, &next, None, false)?;
    forget_parents(&[&proposer, &holder, &fresh, &minority])
}

#[test]
fn fastpay_holder_in_another_vote_order_matches_a_fresh_peer() -> io::Result<()> {
    holder_matches_a_fresh_peer(true, false)
}

#[test]
fn fastpay_bridge_holder_in_another_vote_order_matches_a_fresh_peer() -> io::Result<()> {
    holder_matches_a_fresh_peer(true, true)
}

#[cfg(not(feature = "keyed-ledger"))]
#[test]
fn fastpay_bridge_holder_in_another_vote_order_matches_a_fresh_peer_legacy_json(
) -> io::Result<()> {
    holder_matches_a_fresh_peer(false, true)
}

/// A bridge block without FastPay effects leaves a peer's stored ledger alone;
/// a minority peer whose effect it omits persists the rolled-back ledger.
fn bridge_block_without_fastpay(transactional: bool) -> io::Result<()> {
    let fixture = fixture_with(transactional)?;
    let proposer = fixture.dir.clone();
    let minority = fixture._tmp.path().join("minority");
    super::fastpay_payment_safety::copy_fastpay_node_dir(&proposer, &minority);
    apply(&minority, &fixture.reversed)?;
    let lock = &fixture.reversed.order.recovery.lock_id;
    let batch_file = bridge_batch(&proposer, "no-fastpay")?;
    let (effects, certificate_file) = certify_block(&proposer, &batch_file, BATCH_KIND_BRIDGE)?;
    assert!(effects.is_empty());
    let ledger_file = proposer.join(LEDGER_FILE);
    let stamp = |path: &Path| {
        std::fs::metadata(path).and_then(|m| Ok((m.len(), m.modified()?))).ok()
    };
    let before = stamp(&ledger_file);
    for dir in [&proposer, &minority] {
        apply_block(dir, &batch_file, Some(&certificate_file), true)?;
    }
    if !transactional {
        assert!(before.is_some());
        assert_eq!(stamp(&ledger_file), before, "ledger file rewritten");
    }
    forget_parents(&[&minority])?;
    let store = NodeStore::new(&minority);
    assert!(store.read_ledger()?.fastpay_fence(lock).is_none(), "rolled back");
    assert!(crate::fastpay_recovery_node::read_fastpay_ledger(&store)?
        .fastpay_fence(lock)
        .is_none());
    assert_eq!(
        replicated_root(&store, &fixture.genesis)?,
        replicated_root(&fixture.store, &fixture.genesis)?
    );
    verify_state(NodeOptions { data_dir: minority.clone() })?;
    forget_parents(&[&proposer, &minority])
}

#[test]
fn fastpay_bridge_block_without_fastpay_keeps_the_ledger() -> io::Result<()> {
    bridge_block_without_fastpay(true)
}

#[cfg(not(feature = "keyed-ledger"))]
#[test]
fn fastpay_bridge_block_without_fastpay_keeps_the_ledger_legacy_json() -> io::Result<()> {
    bridge_block_without_fastpay(false)
}

/// A payment rolled back by a certified block that omitted it applies again
/// from the original certificate, in its original vote order.
#[test]
fn fastpay_retry_after_rollback_with_the_original_certificate() -> io::Result<()> {
    let fixture = fixture()?;
    let node = fixture.dir.clone();
    let proposer = fixture._tmp.path().join("proposer");
    super::fastpay_payment_safety::copy_fastpay_node_dir(&node, &proposer);
    apply(&node, &fixture.reversed)?;
    let batch_file = transfer_batch(&proposer, "omit")?;
    let (effects, certificate_file) =
        certify_block(&proposer, &batch_file, BATCH_KIND_TRANSPARENT)?;
    assert!(effects.is_empty());
    for dir in [&proposer, &node] {
        apply_block(dir, &batch_file, Some(&certificate_file), false)?;
    }
    let store = NodeStore::new(&node);
    let lock = fixture.reversed.order.recovery.lock_id.clone();
    assert!(store.read_ledger()?.fastpay_fence(&lock).is_none(), "rolled back");
    apply(&node, &fixture.reversed)?;
    let ledger = crate::fastpay_recovery_node::read_fastpay_ledger(&store)?;
    let fence = ledger.fastpay_fence(&lock).expect("reapplied");
    let Some(FastPayCertificateV1::Transfer(stored)) = fence.certificate.as_ref() else {
        panic!("transfer certificate expected");
    };
    assert_eq!(stored, &fixture.reversed);
    forget_parents(&[&proposer, &node])
}

/// An unwrap certificate is stored in its arrival vote order and passes the
/// proposal check in either order.
#[test]
fn fastpay_unwrap_in_another_vote_order_is_stored_as_received() -> io::Result<()> {
    let fixture = fixture()?;
    owned_unwrap_apply_v3(
        NodeOptions { data_dir: fixture.dir.clone() },
        &serde_json::to_string(&fixture.reversed_unwrap)?,
        "validator-0",
    )?;
    let ledger = crate::fastpay_recovery_node::read_fastpay_ledger(&fixture.store)?;
    let local = ledger.fastpay_version_fences.last().unwrap().clone();
    let Some(FastPayCertificateV1::Unwrap(stored)) = local.certificate.as_ref() else {
        panic!("unwrap certificate expected");
    };
    assert_eq!(stored, &fixture.reversed_unwrap);
    let mut reordered = local.clone();
    let Some(FastPayCertificateV1::Unwrap(other)) = reordered.certificate.as_mut() else {
        unreachable!()
    };
    other.votes.reverse();
    let shielded = fixture.store.read_shielded()?;
    for fence in [&local, &reordered] {
        crate::block_replay_wallet::reconcile_fastpay_pre_state_effects(
            &fixture.store,
            &mut ledger.clone(),
            &shielded,
            std::slice::from_ref(fence),
        )?;
    }
    forget_parents(&[&fixture.dir])
}

/// A fresh node replays a block whose fence carries unsorted votes, stores
/// those bytes verbatim and reaches the proposer's state root.
#[test]
fn fastpay_replay_keeps_an_unsorted_block_fence_verbatim() -> io::Result<()> {
    let fixture = fixture()?;
    let proposer = fixture.dir.clone();
    let fresh = fixture._tmp.path().join("fresh");
    super::fastpay_payment_safety::copy_fastpay_node_dir(&proposer, &fresh);
    apply(&proposer, &fixture.reversed)?;
    let batch_file = transfer_batch(&proposer, "old")?;
    let (mut effects, certificate_file) =
        certify_block(&proposer, &batch_file, BATCH_KIND_TRANSPARENT)?;
    let mut block_fence = effects.pop().expect("anchored fence");
    assert!(!is_sorted(transfer_votes(&mut block_fence.clone())), "unsorted block");
    for dir in [&proposer, &fresh] {
        apply_block(dir, &batch_file, Some(&certificate_file), false)?;
    }
    #[cfg(feature = "keyed-ledger")]
    let proposer_full_root = format!(
        "{:?}",
        crate::keyed_ledger::full_root(&fixture.store.read_ledger()?)?
    );
    let expected = replicated_root(&fixture.store, &fixture.genesis)?;
    forget_parents(&[&fresh])?;
    let reopened = NodeStore::new(&fresh);
    let ledger = reopened.read_ledger()?;
    let stored = ledger.fastpay_fence(&block_fence.lock_id).expect("fence");
    assert_eq!(serde_json::to_vec(stored)?, serde_json::to_vec(&block_fence)?);
    assert!(!is_sorted(transfer_votes(&mut block_fence)));
    let block = reopened.read_blocks()?.blocks.pop().unwrap();
    assert_eq!(block.fastpay_pre_state_effects, vec![stored.clone()]);
    assert_eq!(replicated_root(&reopened, &fixture.genesis)?, expected);
    assert_eq!(reopened.read_chain_tip()?.state_root, fixture.store.read_chain_tip()?.state_root);
    #[cfg(feature = "keyed-ledger")]
    assert_eq!(format!("{:?}", crate::keyed_ledger::full_root(&ledger)?), proposer_full_root);
    forget_parents(&[&fresh, &proposer])
}

/// Only a local effect the block carries in another vote order enters the
/// rollback and replay path. A local effect the everyday-key projection
/// dropped (absent from the block) or a different certificate does not.
#[test]
fn fastpay_vote_order_rollback_only_for_a_reordered_effect() -> io::Result<()> {
    let fixture = fixture()?;
    let (ledger, [local, reordered, fewer, _]) = local_and_variants(&fixture)?;
    apply(&fixture.dir, &fixture.other)?;
    let dropped = crate::fastpay_recovery_node::read_fastpay_ledger(&fixture.store)?
        .fastpay_fence(&fixture.other.order.recovery.lock_id)
        .unwrap()
        .clone();
    let only_reordered = crate::block_replay_wallet::fastpay_effects_only_reordered;
    let unanchored = [local.clone(), dropped];
    // Projection drop: the block holds exactly the kept effect.
    assert!(!only_reordered(&unanchored, std::slice::from_ref(&local)));
    assert!(!only_reordered(std::slice::from_ref(&local), std::slice::from_ref(&local)));
    assert!(!only_reordered(&unanchored, std::slice::from_ref(&fewer)));
    assert!(only_reordered(&unanchored, std::slice::from_ref(&reordered)));
    assert_eq!(ledger.fastpay_version_fences.len(), 1);
    forget_parents(&[&fixture.dir])
}

/// A bridge block whose FastPay effects the node already holds byte for byte
/// leaves its stored ledger alone; a fresh peer applies and stores them.
#[cfg(not(feature = "keyed-ledger"))]
#[test]
fn fastpay_bridge_block_with_held_fastpay_keeps_the_ledger_legacy_json() -> io::Result<()> {
    let fixture = fixture_with(false)?;
    let proposer = fixture.dir.clone();
    let fresh = fixture._tmp.path().join("fresh");
    super::fastpay_payment_safety::copy_fastpay_node_dir(&proposer, &fresh);
    apply(&proposer, &fixture.other)?;
    let batch_file = bridge_batch(&proposer, "held-fastpay")?;
    let (effects, certificate_file) = certify_block(&proposer, &batch_file, BATCH_KIND_BRIDGE)?;
    assert_eq!(effects.len(), 1);
    let ledger_file = proposer.join(LEDGER_FILE);
    let stamp = |path: &Path| std::fs::metadata(path).and_then(|m| Ok((m.len(), m.modified()?)));
    let before = stamp(&ledger_file)?;
    for dir in [&proposer, &fresh] {
        apply_block(dir, &batch_file, Some(&certificate_file), true)?;
    }
    assert_eq!(stamp(&ledger_file)?, before, "ledger file rewritten");
    let store = NodeStore::new(&fresh);
    assert_eq!(store.read_ledger()?.fastpay_fence(&effects[0].lock_id), Some(&effects[0]));
    assert_eq!(
        replicated_root(&store, &fixture.genesis)?,
        replicated_root(&fixture.store, &fixture.genesis)?
    );
    for dir in [&proposer, &fresh] {
        verify_state(NodeOptions { data_dir: dir.clone() })?;
    }
    forget_parents(&[&proposer, &fresh])
}

/// Forwarded signing: the designated proposer holds the requester's payments
/// in another vote order and rebuilds the requested proposal exactly from the
/// requester's effects. Its own effects, or a re-signed effect, do not match.
#[test]
fn fastpay_vote_order_forwarded_rebuild_uses_the_requested_effects() -> io::Result<()> {
    let fixture = fixture()?;
    let requester = fixture.dir.clone();
    let proposer = fixture._tmp.path().join("proposer");
    super::fastpay_payment_safety::copy_fastpay_node_dir(&requester, &proposer);
    let mut pair = [sorted_votes(fixture.reversed.clone()), fixture.other.clone()];
    pair.sort_by(|a, b| a.order.recovery.lock_id.cmp(&b.order.recovery.lock_id));
    for certificate in &pair {
        apply(&requester, certificate)?;
        apply(&proposer, &reversed_votes(certificate.clone()))?;
    }
    let batch_file = transfer_batch(&requester, "forwarded")?;
    let tip = NodeStore::new(&requester).read_chain_tip()?;
    let parent = RequiredBlockParent {
        height: tip.height,
        block_hash: tip.block_hash.clone(),
        state_root: tip.state_root.clone(),
    };
    let options = |dir: &Path| BatchProposalOptions {
        data_dir: dir.to_path_buf(),
        verify_block_log: false,
        batch_kind: Some(BATCH_KIND_TRANSPARENT.into()),
        batch_file: batch_file.clone(),
        proposal_file: dir.join("forwarded.proposal.json"),
        view: Some(0),
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    };
    let expected = propose_batch_with_required_parent_with_timings(options(&requester), &parent)?.proposal;
    assert_eq!(expected.fastpay_pre_state_effects.len(), 2);
    let effects = expected.fastpay_pre_state_effects.clone();
    let rebuilt = propose_batch_with_required_parent_and_effects_with_timings(
        options(&proposer),
        &parent,
        &effects,
    )?
    .proposal;
    assert_eq!(rebuilt, expected);
    // The old route rebuilt with the proposer's own vote order.
    let local = propose_batch_with_required_parent_with_timings(options(&proposer), &parent)?.proposal;
    assert_ne!(local, expected);
    let mut resigned = effects.clone();
    let signature = &mut transfer_votes(&mut resigned[0])[0].signature_hex;
    let last = if signature.ends_with('0') { "1" } else { "0" };
    signature.replace_range(signature.len() - 1.., last);
    let error = propose_batch_with_required_parent_and_effects_with_timings(
        options(&proposer),
        &parent,
        &resigned,
    )
    .unwrap_err();
    assert!(error.to_string().contains(OMITTED), "{error}");
    forget_parents(&[&requester, &proposer])
}

fn activate_redemption(dir: &Path, keys: &ValidatorKeyFile, close: u64) -> io::Result<()> {
    schedule_fastpay_rule(dir, keys, GOVERNANCE_KIND_FASTPAY_REDEMPTION_V1_ACTIVATION_HEIGHT, close + 1)
}

fn schedule_fastpay_rule(dir: &Path, keys: &ValidatorKeyFile, kind: &str, height: u64) -> io::Result<()> {
    let validators = local_validator_ids(6)?;
    let amendment_file = dir.join("activation.json");
    ratify_governance(RatifyGovernanceOptions {
        data_dir: dir.to_path_buf(),
        validators: validators.clone(),
        support: validators,
        kind: kind.into(),
        value: height as u32,
        activation_height: 0,
        veto_until_height: 0,
        paused: false,
        amendment_file: amendment_file.clone(),
    })?;
    let slot = NodeStore::new(dir).read_chain_tip()?.height + 1;
    let signed = sign_amendment(dir, keys, amendment_file, slot)?;
    let batch_file = dir.join("activate.json");
    create_governance_batch(GovernanceBatchOptions {
        data_dir: dir.to_path_buf(),
        amendment_file: Some(signed),
        registry_update_file: None,
        batch_file: batch_file.clone(),
    })?;
    let receipts = apply_governance_batch(ApplyBatchOptions {
        data_dir: dir.to_path_buf(),
        batch_file,
        certificate_file: None,
    })?;
    assert!(receipts[0].accepted, "{receipts:?}");
    Ok(())
}

// Exercise the same signed, historical text chain in both node builds.
fn strict_votes_fixture(offset: u64) -> io::Result<(Fixture, u64)> {
    let f = legacy_fixture(true, 500)?;
    let h = f.store.read_chain_tip()?.height + offset;
    assert_eq!(f.store.read_governance()?.fastpay_strict_votes_v1_activation_height(), None);
    let keys = read_validator_key_file(&f.dir.join(VALIDATOR_KEYS_FILE))?;
    schedule_fastpay_rule(&f.dir, &keys, GOVERNANCE_KIND_FASTPAY_STRICT_VOTES_V1_ACTIVATION_HEIGHT, h)?;
    assert_eq!(f.store.read_governance()?.fastpay_strict_votes_v1_activation_height(), Some(h));
    Ok((f, h))
}

pub(super) fn invalid_sixth_vote(
    mut cert: OwnedTransferCertificateV3,
) -> OwnedTransferCertificateV3 {
    assert_eq!(cert.votes.len(), 5);
    cert.votes.push(OwnedTransferVote {
        validator_id: "validator-5".into(),
        signature_hex: cert.votes[0].signature_hex.clone(),
    });
    sorted_votes(cert)
}

#[test]
fn fastpay_rejects_an_invalid_sixth_vote_before_persisting_a_fence() -> io::Result<()> {
    let (f, h) = strict_votes_fixture(2)?;
    assert_eq!(f.store.read_chain_tip()?.height + 1, h);
    let before = crate::fastpay_recovery_node::read_fastpay_ledger(&f.store)?;
    assert!(before.fastpay_version_fences.is_empty());
    let error = apply(&f.dir, &invalid_sixth_vote(f.reversed.clone())).unwrap_err();
    assert!(error.to_string().contains("InvalidRecovery"), "{error}");
    assert_eq!(
        crate::fastpay_recovery_node::read_fastpay_ledger(&f.store)?,
        before
    );
    apply(&f.dir, &f.reversed)?;
    assert_eq!(
        crate::fastpay_recovery_node::read_fastpay_ledger(&f.store)?
            .fastpay_version_fences
            .len(),
        1
    );

    let (early, h) = strict_votes_fixture(3)?;
    let parent = early.store.read_chain_tip()?;
    assert_eq!(parent.height, h - 2);
    let mut unwrap = early.reversed_unwrap;
    assert_eq!(unwrap.order.recovery.expires_at_height, h - 1);
    unwrap.votes.push(OwnedUnwrapVote {
        validator_id: "validator-5".into(),
        signature_hex: unwrap.votes[0].signature_hex.clone(),
    });
    let from_peer = |cert| {
        crate::fastpay_recovery_node::apply_fastpay_from_peer(
            &early.dir,
            "validator-0",
            &parent.block_hash,
            FastPayCertificateV1::Unwrap(cert),
        )
    };
    let error = from_peer(unwrap.clone()).unwrap_err();
    assert!(error.to_string().contains("InvalidRecovery"), "{error}");
    assert!(
        crate::fastpay_recovery_node::read_fastpay_ledger(&early.store)?
            .fastpay_version_fences
            .is_empty()
    );
    unwrap.votes.pop();
    from_peer(unwrap)
}

#[test]
fn fastpay_strict_votes_replay_across_activation() -> io::Result<()> {
    let (f, h) = strict_votes_fixture(4)?;
    apply_block(&f.dir, &transfer_batch(&f.dir, "advance")?, None, false)?;
    let parent = f.store.read_ledger()?;
    let invalid = invalid_sixth_vote(f.reversed);
    assert_eq!(invalid.order.recovery.expires_at_height, h - 2);
    apply(&f.dir, &invalid)?;
    apply_block(&f.dir, &transfer_batch(&f.dir, "anchor")?, None, false)?;
    let blocks = f.store.read_blocks()?;
    let block = blocks.blocks.last().unwrap();
    assert_eq!(block.header.height, h - 1);
    let effect = &block.fastpay_pre_state_effects[0];
    assert_eq!(effect.certificate, Some(FastPayCertificateV1::Transfer(invalid)));
    apply_block(&f.dir, &transfer_batch(&f.dir, "cross")?, None, false)?;
    assert_eq!(f.store.read_chain_tip()?.height, h);
    assert!(verify_blocks(NodeOptions { data_dir: f.dir })?.verified);

    // The same pre-activation decision would fail if first anchored at h.
    let governance = f.store.read_governance()?;
    let shielded = f.store.read_shielded()?;
    for height in [h - 1, h, h + 1] {
        let rules = crate::block_replay_wallet::FastPayFenceRules::at(&f.genesis, &governance, height);
        let mut ledger = parent.clone();
        let replay = replay_confirmed_fastpay_fence(&mut ledger, &shielded, effect, rules);
        if height < h {
            replay?;
        } else {
            let error = replay.unwrap_err();
            assert!(error.to_string().contains("InvalidRecovery"), "{error}");
            assert_eq!(ledger, parent);
        }
    }
    Ok(())
}

#[test]
fn fastpay_strict_votes_pre_activation_reveal_confirms_and_replays() -> io::Result<()> {
    use super::fastpay_payment_safety::commit_fastlane_primary_for_test;
    let (f, h) = strict_votes_fixture(4)?;
    let cert = invalid_sixth_vote(f.reversed);
    let signed_order = FastPaySignedOrderV1::Transfer(SignedOwnedTransferOrderV3 {
        order: cert.order.clone(),
        owner_pubkey_hex: cert.owner_pubkey_hex.clone(),
        owner_signature_hex: cert.owner_signature_hex.clone(),
    });
    apply_block(&f.dir, &transfer_batch(&f.dir, "advance")?, None, false)?;
    let reveal = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayRecoveryReveal {
            certificate: FastPayCertificateV1::Transfer(cert),
        },
    };
    let recorded = commit_fastlane_primary_for_test(&f.dir, "reveal", reveal);
    assert_eq!(recorded.code, "fastpay_recovery_certificate_revealed", "{recorded:?}");
    assert_eq!(f.store.read_ledger()?.fastpay_recovery_reveals[0].revealed_at_height, h - 1);
    apply_block(&f.dir, &transfer_batch(&f.dir, "cross")?, None, false)?;
    let decision = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayRecoveryDecision {
            request: FastPayRecoveryDecisionRequestV1 {
                schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                submitted_at_height: h + 1,
                signed_order,
                cancel_attestations: vec![],
            },
        },
    };
    let confirmed = commit_fastlane_primary_for_test(&f.dir, "confirm", decision);
    assert_eq!(confirmed.code, "fastpay_recovery_confirmed", "{confirmed:?}");
    assert_eq!(f.store.read_chain_tip()?.height, h + 1);
    assert!(verify_blocks(NodeOptions { data_dir: f.dir })?.verified);
    Ok(())
}

#[test]
fn account_tx_fastpay_governance_live_history_matches_scan_rebuild_and_tx() -> io::Result<()> {
    let f = legacy_fixture(true, 1)?;
    let dir = &f.dir;
    let build = || {
        rebuild_account_tx_index(AccountTxIndexOptions {
            data_dir: dir.clone(),
        })
    };
    let before = build()?;
    let owner = ml_dsa_65_keygen_from_seed(&[71; 32]);
    let recipient = ml_dsa_65_keygen_from_seed(&[72; 32]);
    let sender = address_from_public_key(&owner.public_key);
    let receiver = address_from_public_key(&recipient.public_key);
    let keys = read_validator_key_file(&dir.join(VALIDATOR_KEYS_FILE))?;
    for mut order in [f.reversed.order, f.other.order] {
        order.outputs[0].owner_pubkey_hex = bytes_to_hex(&recipient.public_key);
        apply(dir, &sign_payment(order, &keys, &owner))?;
    }
    activate_redemption(
        dir,
        &keys,
        f.reversed_unwrap.order.recovery.recovery_closes_at_height,
    )?;
    let block = f.store.read_blocks_window(None, 1)?.pop().unwrap();
    assert_eq!(block.header.batch_kind, BATCH_KIND_GOVERNANCE);
    assert_eq!(block.receipt_ids.len(), 1);
    assert_eq!(block.fastpay_pre_state_effects.len(), 2);
    let height = block.header.height;
    let history = |address: &str, from_height, limit| {
        account_tx(AccountTxQueryOptions {
            data_dir: dir.clone(),
            address: address.into(),
            from_height,
            to_height: Some(height),
            limit: Some(limit),
        })
    };
    let parties = [&sender, &receiver];
    let live = history(&sender, Some(height), 2)?;
    assert!(live.index_used && !live.truncated);
    assert_eq!(live.rows.len(), 2);
    let lookup = |tx_id: &str| {
        tx_finality(TxFinalityQueryOptions {
            data_dir: dir.clone(),
            tx_id: tx_id.into(),
            audit_block_log: false,
        })
    };
    let amendment = lookup(&block.receipt_ids[0])?;
    assert!(amendment.transaction_rows.is_empty());
    for (index, row) in live.rows.iter().enumerate() {
        assert_eq!(row.from_address, sender);
        assert_eq!(row.to_address, receiver);
        assert_eq!(row.amount, 100);
        assert_eq!(row.asset_id, None);
        assert_eq!(row.transaction_index, index as u64);
        assert_eq!(
            lookup(&row.tx_id)?.transaction_rows,
            std::slice::from_ref(row)
        );
    }
    assert_ne!(live.rows[0].tx_id, live.rows[1].tx_id);
    let meta_path = account_tx_disk_index_path(dir);
    let live_meta = fs::read(&meta_path)?;
    let meta: AccountTxDiskIndex = serde_json::from_slice(&live_meta)?;
    assert_eq!(meta.indexed_row_count, before.indexed_row_count + 2);
    assert_eq!(meta.indexed_block_count, before.indexed_block_count + 1);
    let entry = read_archived_batch_for_block(&f.store, &block)?.unwrap();
    let receipts = [amendment.receipt];
    assert_eq!(
        append_account_tx_index_after_commit(&f.store, &f.genesis, &block, &entry, &receipts)?,
        AccountTxIndexAppend::AlreadyCurrent
    );
    forget_parents(&[dir])?;
    // Reopen the persisted index, then force the bounded fallback and a full rebuild.
    for indexed in [true, false] {
        for address in parties {
            let report = history(address, Some(height), 2)?;
            assert_eq!(report.index_used, indexed);
            assert_eq!(report.archive_lookup_count, 0);
            assert_eq!(report.rows, live.rows);
            let oldest = history(address, Some(height), 1)?;
            let newest = history(address, None, 1)?;
            assert!(oldest.truncated && newest.truncated);
            assert_eq!(oldest.rows, live.rows[..1]);
            assert_eq!(newest.rows, live.rows[1..]);
        }
        if indexed {
            fs::remove_file(&meta_path)?;
            fs::remove_file(account_tx_index_path(dir))?;
        }
    }
    assert!(build()?.disk_index_usable);
    assert_eq!(fs::read(meta_path)?, live_meta);
    for address in parties {
        let rebuilt = history(address, Some(height), 2)?;
        assert!(rebuilt.index_used);
        assert_eq!(rebuilt.rows, live.rows);
    }
    assert!(
        verify_blocks(NodeOptions {
            data_dir: dir.clone()
        })?
        .verified
    );
    forget_parents(&[dir])
}

#[test]
fn fastpay_late_unwrap_through_governance_mempool_commit_and_replay() -> io::Result<()> {
    // This scenario exercises legacy amendment signatures and text recovery filings.
    let f = legacy_fixture(true, 1)?;
    let dir = &f.dir;
    let mut cert = f.reversed_unwrap;
    cert.canonicalize_votes();
    let recipient = cert.order.to_address.clone();
    let amount = cert.order.amount;
    let close = cert.order.recovery.recovery_closes_at_height;
    let tx = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayRecoveryReveal {
            certificate: FastPayCertificateV1::Unwrap(cert),
        },
    };
    let keys = read_validator_key_file(&dir.join(VALIDATOR_KEYS_FILE))?;
    activate_redemption(dir, &keys, close)?;
    while f.store.read_chain_tip()?.height + 1 < close {
        apply_block(dir, &transfer_batch(dir, "advance")?, None, false)?;
    }
    let error = admit_fastlane_primary_to_mempool(dir, tx.clone()).unwrap_err();
    assert!(error.to_string().contains("Expired"), "{error}");
    apply_block(dir, &transfer_batch(dir, "close")?, None, false)?;
    // At the last pre-activation tip, new attestations must already
    // reserve against the rules of the first possible decision block.
    let other = FastPaySignedOrderV1::Transfer(SignedOwnedTransferOrderV3 {
        order: f.other.order,
        owner_pubkey_hex: f.other.owner_pubkey_hex,
        owner_signature_hex: f.other.owner_signature_hex,
    });
    let options = NodeOptions { data_dir: dir.clone() };
    let attestation = owned_cancel_attest_v3_typed(options.clone(), other, "validator-0")?;
    let key = &keys.validators[0].public_key_hex;
    assert!(postfiat_execution::verify_fastpay_cancel_reservation(&attestation, key));
    assert!(!postfiat_execution::verify_fastpay_cancel_attestation_v1(&attestation, key));

    let receipt = super::fastpay_payment_safety::commit_fastlane_primary_for_test(
        dir, "late-unwrap", tx.clone(),
    );
    assert_eq!(receipt.code, "fastpay_recovery_confirmed", "{receipt:?}");
    assert_eq!((receipt.fee_charged, receipt.fee_burned), (1, 1));
    assert!(fastlane_primary_receipt_is_success(&tx.operation, &receipt));
    assert_eq!(f.store.read_ledger()?.account(&recipient).unwrap().balance, amount);
    assert!(admit_fastlane_primary_to_mempool(dir, tx.clone()).is_err());
    apply_block(dir, &transfer_batch(dir, "prune")?, None, false)?;
    assert!(f.store.read_ledger()?.fastpay_version_fences.is_empty());
    assert!(admit_fastlane_primary_to_mempool(dir, tx).is_err());
    verify_blocks(options.clone())?;
    verify_state(options)?;
    Ok(())
}

#[test]
fn fastlane_primary_native_recovery_without_root_accounts_replays() -> io::Result<()> {
    use super::fastpay_payment_safety::commit_fastlane_primary_for_test;
    let f = legacy_fixture(true, 500)?;
    let cert = sorted_votes(f.reversed);
    let close = cert.order.recovery.recovery_closes_at_height;
    let signed_order = FastPaySignedOrderV1::Transfer(SignedOwnedTransferOrderV3 {
        order: cert.order.clone(),
        owner_pubkey_hex: cert.owner_pubkey_hex.clone(),
        owner_signature_hex: cert.owner_signature_hex.clone(),
    });
    while f.store.read_chain_tip()?.height < cert.order.recovery.expires_at_height {
        apply_block(&f.dir, &transfer_batch(&f.dir, "advance")?, None, false)?;
    }
    let reveal = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayRecoveryReveal {
            certificate: FastPayCertificateV1::Transfer(cert),
        },
    };
    let revealed = commit_fastlane_primary_for_test(&f.dir, "reveal", reveal);
    assert_eq!(revealed.code, "fastpay_recovery_certificate_revealed");
    assert_eq!(revealed.fee_burned, 0);
    let ledger = f.store.read_ledger()?;
    assert!(ledger.everyday_key_owners.is_none());
    let shielded = f.store.read_shielded()?;
    let before = crate::block_replay_wallet::native_pft_live_total(&ledger, &shielded)?;
    let decision = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayRecoveryDecision {
            request: FastPayRecoveryDecisionRequestV1 {
                schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                submitted_at_height: close,
                signed_order,
                cancel_attestations: vec![],
            },
        },
    };
    let receipt = commit_fastlane_primary_for_test(&f.dir, "confirm", decision);
    assert_eq!(receipt.code, "fastpay_recovery_confirmed");
    let after =
        crate::block_replay_wallet::native_pft_live_total(&f.store.read_ledger()?, &shielded)?;
    assert_eq!(before - after, 500);
    assert_eq!(u128::from(receipt.fee_burned), before - after);
    assert_eq!(receipt.fee_charged, receipt.fee_burned);
    assert!(verify_blocks(NodeOptions { data_dir: f.dir })?.verified);
    Ok(())
}

#[test]
fn fastpay_history_preserves_each_output_asset_and_unwrap_asset() -> io::Result<()> {
    let fixture = fixture()?;
    let (ledger, [mut effect, ..]) = local_and_variants(&fixture)?;
    let block = dummy_block_record(4);
    let asset = "a1".repeat(48);
    let Some(FastPayCertificateV1::Transfer(cert)) = &mut effect.certificate else {
        unreachable!()
    };
    let mut issued = cert.order.outputs[0].clone();
    issued.asset = asset.clone();
    cert.order.outputs.push(issued);
    let rows = account_tx_rows_for_fastpay_effect(Some(&ledger), &block, &effect, 0)?;
    assert_eq!(rows[0].asset_id, None);
    assert_eq!(rows[1].asset_id.as_ref(), Some(&asset));

    let mut unwrap = fixture.reversed_unwrap.clone();
    unwrap.order.asset = asset.clone();
    effect.operation = FastPayOperationKindV1::Unwrap;
    effect.certificate = Some(FastPayCertificateV1::Unwrap(unwrap));
    let rows = account_tx_rows_for_fastpay_effect(Some(&ledger), &block, &effect, 0)?;
    assert_eq!(rows[0].asset_id, Some(asset));
    #[cfg(feature = "keyed-ledger")]
    crate::keyed_ledger::forget_test_parent(&fixture.dir)?;
    Ok(())
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn fastpay_history_resolves_independent_object_keys() -> io::Result<()> {
    use postfiat_rpc_sdk::root_accounts::EverydayBackup;
    use postfiat_types::root_accounts::{object_key::ObjectKey, RootAddress, EVERYDAY};

    let fixture = fixture()?;
    let (ledger, [mut effect, ..]) = local_and_variants(&fixture)?;
    let block = dummy_block_record(4);
    let sender = RootAddress([7; 32]);
    let receiver = RootAddress([8; 32]);
    let descriptor = |owner| {
        let key = EverydayBackup::generate().unwrap().restore().unwrap();
        bytes_to_hex(&ObjectKey::encode(owner, EVERYDAY, &key.public_key).unwrap())
    };
    let Some(FastPayCertificateV1::Transfer(cert)) = &mut effect.certificate else {
        unreachable!()
    };
    cert.order.recovery.owner_key_epoch = Some(1);
    cert.owner_pubkey_hex = descriptor(sender);
    cert.order.outputs[0].owner_pubkey_hex = descriptor(receiver);
    let rows = account_tx_rows_for_fastpay_effect(Some(&ledger), &block, &effect, 0)?;
    assert_eq!(rows[0].from_address, sender.to_string());
    assert_eq!(rows[0].to_address, receiver.to_string());
    assert_eq!(rows[0].tx_role.as_deref(), Some("fastpay_transfer"));

    let Some(FastPayCertificateV1::Transfer(cert)) = &mut effect.certificate else {
        unreachable!()
    };
    cert.order.outputs[0].owner_pubkey_hex = "ff".repeat(32);
    assert!(account_tx_rows_for_fastpay_effect(Some(&ledger), &block, &effect, 0).is_err());
    crate::keyed_ledger::forget_test_parent(&fixture.dir)?;
    Ok(())
}

/// Read-side fixture for a receipt-linked issued payment. The governance
/// payload is deliberately absent from the archive.
#[test]
fn account_tx_issued_fastpay_governance_history_survives_v8_upgrade() -> io::Result<()> {
    let f = legacy_fixture(true, 1)?;
    let (_, [mut effect, ..]) = local_and_variants(&f)?;
    let dir = f._tmp.path().join("history");
    let store = NodeStore::new(&dir);
    let genesis = Genesis::new_with_validator_count("issued-history", 1);
    store.init(&genesis, &NodeState::initialized("validator-0"))?;
    let asset = "a1".repeat(48);
    let Some(FastPayCertificateV1::Transfer(cert)) = &mut effect.certificate else {
        unreachable!()
    };
    let sender = fastpay_address_from_pubkey_hex(&cert.owner_pubkey_hex)?;
    let key = ml_dsa_65_keygen_from_seed(&[72; 32]);
    let recipient = address_from_public_key(&key.public_key);
    cert.order.outputs[0].asset = asset.clone();
    cert.order.outputs[0].owner_pubkey_hex = bytes_to_hex(&key.public_key);
    effect.lock_id = fastpay_transfer_lock_id_v1(&cert.order);
    cert.order.recovery.lock_id = effect.lock_id.clone();
    let digest = postfiat_execution::fastpay_transfer_order_digest_v3(&cert.order);
    effect.decision = FastPayRecoveryDecisionV1::Confirmed {
        order_digest: digest.clone(),
        certificate_digest: postfiat_execution::fastpay_transfer_certificate_digest_v3(cert)
            .unwrap(),
    };
    let build = || {
        rebuild_account_tx_index(AccountTxIndexOptions {
            data_dir: dir.clone(),
        })
    };
    build()?;
    let meta_path = account_tx_disk_index_path(&dir);
    let mut previous = read_account_tx_disk_index_file(&meta_path)?;
    let mut block = dummy_block_record(1);
    block.header.parent_hash = previous.tip_hash.clone();
    block.header.batch_kind = BATCH_KIND_GOVERNANCE.into();
    let receipts = [
        Receipt::accepted(digest.clone(), "confirmed direct account order"),
        Receipt::accepted("ab".repeat(48), "amendment"),
    ];
    block.receipt_ids = receipts.iter().map(|r| r.tx_id.clone()).collect();
    block.header.receipt_count = receipts.len() as u64;
    block.fastpay_pre_state_effects.push(effect);
    store.write_receipts(&receipts)?;
    store.append_block(block.clone())?;
    let entry = BatchArchiveEntry {
        batch_kind: block.header.batch_kind.clone(),
        batch_id: block.header.batch_id.clone(),
        payload_hash: String::new(),
        payload_json: String::new(),
    };
    assert_eq!(
        append_account_tx_index_after_commit(&store, &genesis, &block, &entry, &receipts)?,
        AccountTxIndexAppend::Appended
    );
    let tx = tx_finality(TxFinalityQueryOptions {
        data_dir: dir.clone(),
        tx_id: digest,
        audit_block_log: false,
    })?;
    assert_eq!(tx.transaction_rows.len(), 1);
    let row = &tx.transaction_rows[0];
    assert_eq!(row.transaction_index, 0);
    assert_eq!(row.asset_id.as_ref(), Some(&asset));
    assert_eq!(row.from_address, sender);
    assert_eq!(row.to_address, recipient);
    let check = |indexed| -> io::Result<()> {
        for address in [&sender, &recipient] {
            let history = account_tx(AccountTxQueryOptions {
                data_dir: dir.clone(),
                address: address.clone(),
                from_height: None,
                to_height: None,
                limit: Some(10),
            })?;
            assert_eq!(history.index_used, indexed);
            assert_eq!(history.rows, tx.transaction_rows);
        }
        Ok(())
    };
    check(true)?;
    let live_meta = fs::read(&meta_path)?;
    // A missed append is recoverable by incremental catch-up.
    fs::remove_dir_all(account_tx_account_shards_dir(&dir))?;
    write_account_tx_disk_index_file(&meta_path, &previous)?;
    build()?;
    assert_eq!(fs::read(&meta_path)?, live_meta);
    check(true)?;
    // v8 advanced both tips without writing either account. Reject both
    // metadata files even at the current tip, then replace them on build.
    fs::remove_dir_all(account_tx_account_shards_dir(&dir))?;
    previous.tip_hash = block.header.block_hash;
    previous.schema = "postfiat-account-tx-disk-index-v8".into();
    let mut aggregate = previous.aggregate();
    aggregate.schema = "postfiat-account-tx-index-v8".into();
    write_account_tx_disk_index_file(&meta_path, &previous)?;
    write_account_tx_index_file(&account_tx_index_path(&dir), &aggregate)?;
    check(false)?;
    build()?;
    assert_eq!(fs::read(meta_path)?, live_meta);
    check(true)?;
    forget_parents(&[&f.dir])
}
