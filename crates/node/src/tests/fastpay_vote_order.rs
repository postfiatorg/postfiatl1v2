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
}

fn fixture() -> io::Result<Fixture> {
    fixture_with(true)
}

/// `transactional: false` keeps legacy JSON storage (no ordered history v2).
fn fixture_with(transactional: bool) -> io::Result<Fixture> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("validator");
    let mut genesis = Genesis::new_with_validator_count("vote-order", 6);
    genesis.replicated_state_v2_activation_height = Some(1);
    genesis.ordered_history_v2_activation_height = transactional.then_some(1);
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
    let mut reversed_unwrap = unwrap(&reversed, &keys, &owner, &parent.owned_objects[0]);
    reversed_unwrap
        .votes
        .sort_by(|a, b| b.validator_id.cmp(&a.validator_id));
    assert_eq!(store.transactional_storage_active()?, transactional);
    Ok(Fixture {
        _tmp: tmp,
        dir,
        store,
        genesis,
        reversed,
        reversed_unwrap,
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

fn wal_crc32c(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0x82F6_3B78 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

/// Rewrite the speculative WAL (12-byte header, CBOR effect) with reversed votes.
fn reverse_journal_votes(dir: &Path) -> io::Result<bool> {
    use serde_cbor::Value;
    let path = dir.join(crate::lifecycle_queries::FASTPAY_SPECULATIVE_WAL_FILE);
    if !path.exists() {
        return Ok(false);
    }
    fn field<'a>(value: &'a mut Value, key: &str) -> &'a mut Value {
        let Value::Map(map) = value else {
            panic!("CBOR map expected")
        };
        map.get_mut(&Value::Text(key.into())).expect(key)
    }
    let bytes = std::fs::read(&path)?;
    let (mut offset, mut out) = (0, Vec::new());
    while offset < bytes.len() {
        let len = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap()) as usize;
        let mut effect: Value = serde_cbor::from_slice(&bytes[offset + 12..offset + 12 + len])
            .map_err(io::Error::other)?;
        let certificate = field(field(field(&mut effect, "fence"), "certificate"), "certificate");
        let Value::Array(votes) = field(certificate, "votes") else {
            panic!("votes array expected")
        };
        votes.reverse();
        let payload = serde_cbor::to_vec(&effect).map_err(io::Error::other)?;
        out.extend_from_slice(&bytes[offset..offset + 4]);
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&wal_crc32c(&payload).to_le_bytes());
        out.extend_from_slice(&payload);
        offset += 12 + len;
    }
    std::fs::write(&path, out)?;
    Ok(true)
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
        let vote_file = proposer.join(format!("{}.vote.json", validator.node_id));
        create_block_vote(BlockVoteOptions {
            data_dir: proposer.clone(),
            verify_block_log: true,
            key_file: proposer.join(VALIDATOR_KEYS_FILE),
            validator_id: Some(validator.node_id.clone()),
            batch_file: Some(batch_file.clone()),
            proposal_file: Some(proposal_file.clone()),
            timeout_certificate_file: None,
            block_height: Some(proposal.block_height),
            vote_file: vote_file.clone(),
        })?;
        vote_files.push(vote_file);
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

/// A node that stored the payment in arrival order (before canonical storage).
fn hold_arrival_order(holder: &Path) -> io::Result<()> {
    let holder_store = NodeStore::new(holder);
    if !holder_store.transactional_storage_active()? {
        // Legacy JSON journal.
        let path = holder.join(crate::lifecycle_queries::FASTPAY_SPECULATIVE_JOURNAL_FILE);
        let mut journal: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
        for effect in journal["effects"].as_array_mut().expect("effects") {
            effect["fence"]["certificate"]["certificate"]["votes"]
                .as_array_mut()
                .expect("votes")
                .reverse();
        }
        std::fs::write(&path, serde_json::to_vec(&journal)?)?;
        let mut ledger = holder_store.read_ledger()?;
        transfer_votes(ledger.fastpay_version_fences.last_mut().unwrap()).reverse();
        holder_store.write_ledger(&ledger)?;
    } else {
        assert!(reverse_journal_votes(holder)?, "speculative journal file");
    }
    let held = crate::fastpay_recovery_node::read_fastpay_ledger(&holder_store)?;
    let mut held_fence = held.fastpay_version_fences.last().unwrap().clone();
    assert!(!is_sorted(transfer_votes(&mut held_fence)));
    Ok(())
}

/// A node that held the payment with another vote order adopts the block's
/// copy, keeps it across a restart and agrees with the proposer's state root.
#[test]
fn fastpay_fence_adopted_in_another_vote_order_survives_restart() -> io::Result<()> {
    let fixture = fixture()?;
    owned_apply_v3_typed(
        NodeOptions { data_dir: fixture.dir.clone() },
        fixture.reversed.clone(),
        "validator-0",
    )?;
    let proposer = fixture.dir.clone();
    let holder = fixture._tmp.path().join("holder");
    super::fastpay_payment_safety::copy_fastpay_node_dir(&proposer, &holder);
    hold_arrival_order(&holder)?;

    let faucet = read_transfer_key_file(&proposer, None)?;
    let batch_file = proposer.join("anchor.batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: proposer.clone(),
        key_file: None,
        to: faucet.address.clone(),
        amount: 1,
        batch_file: batch_file.clone(),
    })?;
    let (mut block_fence, certificate_file) =
        certify_block(&proposer, &batch_file, BATCH_KIND_TRANSPARENT)?;
    let block_fence = block_fence.pop().expect("anchored fence");
    assert!(is_sorted(transfer_votes(&mut block_fence.clone())));
    for dir in [&proposer, &holder] {
        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: dir.clone(),
            batch_file: batch_file.clone(),
            certificate_file: Some(certificate_file.clone()),
        })?;
        assert!(receipts[0].accepted, "{receipts:?}");
    }

    // Restart: drop the cached parent and reopen the store.
    #[cfg(feature = "keyed-ledger")]
    crate::keyed_ledger::forget_test_parent(&holder)?;
    let reopened = NodeStore::new(&holder);
    let ledger = reopened.read_ledger()?;
    assert_eq!(ledger.fastpay_fence(&block_fence.lock_id), Some(&block_fence));
    assert_eq!(
        crate::fastpay_recovery_node::read_fastpay_ledger(&reopened)?.fastpay_version_fences,
        ledger.fastpay_version_fences
    );
    let root = |store: &NodeStore| -> io::Result<String> {
        crate::lifecycle_queries::replicated_state_root_of_parts(
            store,
            &fixture.genesis,
            &store.read_governance()?,
            &store.read_ledger()?,
            &store.read_shielded()?,
            &store.read_bridge()?,
        )
    };
    assert_eq!(root(&reopened)?, root(&fixture.store)?);
    assert_eq!(reopened.read_chain_tip()?, fixture.store.read_chain_tip()?);

    // The next block applies on the restarted node.
    let next = holder.join("next.batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: holder.clone(),
        key_file: None,
        to: faucet.address,
        amount: 1,
        batch_file: next.clone(),
    })?;
    let receipts = apply_batch(ApplyBatchOptions {
        data_dir: holder.clone(),
        batch_file: next,
        certificate_file: None,
    })?;
    assert!(receipts[0].accepted, "{receipts:?}");
    #[cfg(feature = "keyed-ledger")]
    {
        crate::keyed_ledger::forget_test_parent(&holder)?;
        crate::keyed_ledger::forget_test_parent(&proposer)?;
    }
    Ok(())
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

/// A bridge block anchoring a payment: a peer holding the other vote order and
/// a peer that never saw it both persist the block's exact fence and agree.
fn bridge_block_persists_the_anchored_fence(transactional: bool) -> io::Result<()> {
    let fixture = fixture_with(transactional)?;
    let proposer = fixture.dir.clone();
    let fresh = fixture._tmp.path().join("fresh");
    super::fastpay_payment_safety::copy_fastpay_node_dir(&proposer, &fresh);
    owned_apply_v3_typed(
        NodeOptions { data_dir: proposer.clone() },
        fixture.reversed.clone(),
        "validator-0",
    )?;
    let holder = fixture._tmp.path().join("holder");
    super::fastpay_payment_safety::copy_fastpay_node_dir(&proposer, &holder);
    hold_arrival_order(&holder)?;
    let batch_file = proposer.join("bridge.batch.json");
    create_bridge_domain_batch(BridgeDomainBatchOptions {
        data_dir: proposer.clone(),
        domain_id: "vote-order-bridge".into(),
        name: "Vote order bridge".into(),
        source_chain: String::new(),
        target_chain: String::new(),
        bridge_id: String::new(),
        door_account: String::new(),
        inbound_cap: 100,
        outbound_cap: 100,
        batch_file: batch_file.clone(),
    })?;
    let (mut effects, certificate_file) = certify_block(&proposer, &batch_file, BATCH_KIND_BRIDGE)?;
    let block_fence = effects.pop().expect("anchored fence");
    for dir in [&proposer, &holder, &fresh] {
        let receipts = apply_bridge_batch(ApplyBatchOptions {
            data_dir: dir.clone(),
            batch_file: batch_file.clone(),
            certificate_file: Some(certificate_file.clone()),
        })?;
        assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
    }
    let expected = replicated_root(&fixture.store, &fixture.genesis)?;
    for dir in [&proposer, &fresh, &holder] {
        #[cfg(feature = "keyed-ledger")]
        crate::keyed_ledger::forget_test_parent(dir)?;
        let reopened = NodeStore::new(dir);
        let ledger = reopened.read_ledger()?;
        assert_eq!(ledger.fastpay_fence(&block_fence.lock_id), Some(&block_fence), "{dir:?}");
        assert_eq!(ledger.owned_objects, fixture.store.read_ledger()?.owned_objects, "{dir:?}");
        assert_eq!(replicated_root(&reopened, &fixture.genesis)?, expected, "{dir:?}");
        let options = NodeOptions { data_dir: dir.clone() };
        verify_blocks(options.clone())?;
        verify_state(options)?;
    }
    #[cfg(feature = "keyed-ledger")]
    for dir in [&proposer, &holder, &fresh] {
        crate::keyed_ledger::forget_test_parent(dir)?;
    }
    Ok(())
}

#[test]
fn fastpay_bridge_block_persists_the_anchored_fence() -> io::Result<()> {
    bridge_block_persists_the_anchored_fence(true)
}

#[cfg(not(feature = "keyed-ledger"))]
#[test]
fn fastpay_bridge_block_persists_the_anchored_fence_legacy_json() -> io::Result<()> {
    bridge_block_persists_the_anchored_fence(false)
}

/// A journal record kept in arrival order, rolled back by a certified block
/// that omitted it, is refreshed when the same certificate arrives again.
#[test]
fn fastpay_retry_after_rollback_refreshes_an_arrival_order_record() -> io::Result<()> {
    let fixture = fixture()?;
    let node = fixture.dir.clone();
    let proposer = fixture._tmp.path().join("proposer");
    super::fastpay_payment_safety::copy_fastpay_node_dir(&node, &proposer);
    owned_apply_v3_typed(
        NodeOptions { data_dir: node.clone() },
        fixture.reversed.clone(),
        "validator-0",
    )?;
    hold_arrival_order(&node)?;
    let faucet = read_transfer_key_file(&proposer, None)?;
    let batch_file = proposer.join("omit.batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: proposer.clone(),
        key_file: None,
        to: faucet.address,
        amount: 1,
        batch_file: batch_file.clone(),
    })?;
    let (effects, certificate_file) =
        certify_block(&proposer, &batch_file, BATCH_KIND_TRANSPARENT)?;
    assert!(effects.is_empty());
    for dir in [&proposer, &node] {
        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: dir.clone(),
            batch_file: batch_file.clone(),
            certificate_file: Some(certificate_file.clone()),
        })?;
        assert!(receipts[0].accepted, "{receipts:?}");
    }
    let store = NodeStore::new(&node);
    let lock = fixture.reversed.order.recovery.lock_id.clone();
    assert!(store.read_ledger()?.fastpay_fence(&lock).is_none(), "rolled back");
    owned_apply_v3_typed(
        NodeOptions { data_dir: node.clone() },
        fixture.reversed.clone(),
        "validator-0",
    )?;
    let ledger = crate::fastpay_recovery_node::read_fastpay_ledger(&store)?;
    let mut fence = ledger.fastpay_fence(&lock).expect("reapplied").clone();
    assert!(is_sorted(transfer_votes(&mut fence)));
    #[cfg(feature = "keyed-ledger")]
    for dir in [&proposer, &node] {
        crate::keyed_ledger::forget_test_parent(dir)?;
    }
    Ok(())
}

/// An unwrap certificate in another vote order is stored sorted and passes
/// the proposal check in either order.
#[test]
fn fastpay_unwrap_in_another_vote_order_is_stored_sorted() -> io::Result<()> {
    let fixture = fixture()?;
    let unsorted = |votes: &[OwnedUnwrapVote]| {
        !votes.windows(2).all(|w| w[0].validator_id < w[1].validator_id)
    };
    assert!(unsorted(&fixture.reversed_unwrap.votes));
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
    assert!(!unsorted(&stored.votes));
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
    #[cfg(feature = "keyed-ledger")]
    crate::keyed_ledger::forget_test_parent(&fixture.dir)?;
    Ok(())
}

/// History written before canonical storage: a fresh node replays a block
/// whose fence carries unsorted votes, stores those bytes verbatim and reaches
/// the proposer's state root.
#[test]
fn fastpay_replay_keeps_an_unsorted_block_fence_verbatim() -> io::Result<()> {
    let fixture = fixture()?;
    let proposer = fixture.dir.clone();
    let fresh = fixture._tmp.path().join("fresh");
    super::fastpay_payment_safety::copy_fastpay_node_dir(&proposer, &fresh);
    owned_apply_v3_typed(
        NodeOptions { data_dir: proposer.clone() },
        fixture.reversed.clone(),
        "validator-0",
    )?;
    // The proposer kept the arrival order, as the old code did.
    hold_arrival_order(&proposer)?;
    let faucet = read_transfer_key_file(&proposer, None)?;
    let batch_file = proposer.join("old.batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: proposer.clone(),
        key_file: None,
        to: faucet.address,
        amount: 1,
        batch_file: batch_file.clone(),
    })?;
    let (mut effects, certificate_file) =
        certify_block(&proposer, &batch_file, BATCH_KIND_TRANSPARENT)?;
    let mut block_fence = effects.pop().expect("anchored fence");
    assert!(!is_sorted(transfer_votes(&mut block_fence.clone())), "old-order block");
    for dir in [&proposer, &fresh] {
        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: dir.clone(),
            batch_file: batch_file.clone(),
            certificate_file: Some(certificate_file.clone()),
        })?;
        assert!(receipts[0].accepted, "{receipts:?}");
    }
    #[cfg(feature = "keyed-ledger")]
    let proposer_full_root = format!(
        "{:?}",
        crate::keyed_ledger::full_root(&fixture.store.read_ledger()?)?
    );
    let expected = replicated_root(&fixture.store, &fixture.genesis)?;
    #[cfg(feature = "keyed-ledger")]
    crate::keyed_ledger::forget_test_parent(&fresh)?;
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
    {
        assert_eq!(format!("{:?}", crate::keyed_ledger::full_root(&ledger)?), proposer_full_root);
        crate::keyed_ledger::forget_test_parent(&fresh)?;
        crate::keyed_ledger::forget_test_parent(&proposer)?;
    }
    Ok(())
}
