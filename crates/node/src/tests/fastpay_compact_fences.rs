//! Measure uncompressed production rows after certified payments and replay from genesis.
use super::*;
use postfiat_types::{
    keyed_ledger::{entries, Mirror},
    *,
};
use std::collections::{BTreeMap, BTreeSet};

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

fn check_recovery(mut ledger: LedgerState, cert: &OwnedTransferCertificateV3) -> io::Result<()> {
    let committee = &ledger.fastpay_recovery_committees[0];
    let keys = committee.validator_public_keys();
    let policy = ledger.fastpay_recovery_policy.clone().unwrap();
    let ctx = postfiat_execution::FastPayRecoveryVerificationContext {
        expected_domain: &cert.order.domain,
        validator_public_keys: &keys,
        policy: &policy,
        committee_epoch: 1,
        quorum: 5,
        profile_rules: postfiat_types::FastPayProfileRules::LEGACY,
    };
    let mut mirror = Mirror::new(&mut ledger)?;
    postfiat_execution::record_fastpay_recovery_reveal_v2(
        &mut ledger,
        FastPayCertificateV1::Transfer(cert.clone()),
        ctx,
        cert.order.recovery.expires_at_height + 1,
    )
    .unwrap();
    let reveal = mirror.advance(&mut ledger)?;
    assert_eq!(reveal.keys().filter(|k| k[0] == 55).count(), 1);
    let height = cert.order.recovery.recovery_closes_at_height;
    let request = FastPayRecoveryDecisionRequestV1 {
        schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
        submitted_at_height: height,
        cancel_attestations: vec![],
        signed_order: FastPaySignedOrderV1::Transfer(SignedOwnedTransferOrderV3 {
            order: cert.order.clone(),
            owner_pubkey_hex: cert.owner_pubkey_hex.clone(),
            owner_signature_hex: cert.owner_signature_hex.clone(),
        }),
    };
    postfiat_execution::execute_fastpay_recovery_decision_v2(&mut ledger, &request, ctx, height)
        .unwrap();
    assert!(mirror.advance(&mut ledger)?.keys().all(|k| k[0] != 55));
    assert_eq!(mirror.rows(), &entries(&ledger)?);
    for (key, value) in mirror.rows().iter().filter(|(k, _)| k[0] == 30) {
        println!(
            "recovery only: tag 30 key={} value={} additional confirmation body rows=0",
            key.len(),
            value.len()
        );
    }
    Ok(())
}

#[derive(Default)]
struct Size {
    rows: usize,
    key: usize,
    value: usize,
    body: usize,
}
impl Size {
    fn add(&mut self, key: usize, value: usize, body: usize) {
        self.rows += 1;
        self.key += key;
        self.value += value;
        self.body += body;
    }
}

fn workload(count: usize) -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let source = tmp.path().join("source");
    let receiver = tmp.path().join("receiver");
    let archive = tmp.path().join("checkpoint");
    let mut genesis = Genesis::new_with_validator_count("fastpay-compact-fences", 6);
    genesis.replicated_state_v2_activation_height = Some(1);
    genesis.ordered_history_v2_activation_height = Some(1);
    genesis.ledger_engine_activation_height = Some(1);
    genesis.ledger_engine_row_version = Some(1);
    // A scheduled clock retains recent headers in the sealed restart anchor.
    genesis.consensus_v2_activation_height = Some(10_001);
    genesis.block_clock_activation_height = Some(10_001);
    genesis.fastpay_recovery_v2_activation_height = Some(1);
    init_with_genesis(source.clone(), "validator-0".into(), genesis.clone())?;
    let store = NodeStore::new(&source);
    let keys = read_validator_key_file(&source.join(VALIDATOR_KEYS_FILE))?;
    let committee = install_committee(&source, &keys, &genesis)?;
    let faucet = read_transfer_key_file(&source, None)?;
    let owner = ml_dsa_65_keygen_from_seed(&[71; 32]);
    let deposit = super::fastpay_payment_safety::signed_owned_deposit_for_test(
        &genesis,
        &faucet,
        owner.public_key.clone(),
        1,
        count as u64 + 100,
        [27; 32],
    );
    let receipt = super::fastpay_payment_safety::commit_fastlane_primary_for_test(
        &source, "deposit", deposit,
    );
    assert!(receipt.accepted, "{receipt:?}");
    let mut input = store.read_ledger()?.owned_objects[0].clone();
    let mut originals = BTreeMap::new();
    let mut digests = BTreeSet::new();
    let batch_file = tmp.path().join("anchor-batch.json");
    for start in (0..count).step_by(16) {
        let height = store.read_chain_tip()?.height;
        for n in start..count.min(start + 16) {
            let cert = payment(&committee, &keys, &owner, &input, height, n as u64);
            if n == 0 {
                check_recovery(store.read_ledger()?, &cert)?;
            }
            input = postfiat_execution::owned_transfer_output_objects(
                &cert.owner_pubkey_hex,
                cert.order.nonce,
                &cert.order.outputs,
            )
            .remove(0);
            assert!(digests.insert(
                postfiat_execution::fastpay_transfer_certificate_digest_v3(&cert).unwrap()
            ));
            originals.insert(
                cert.order.recovery.lock_id.clone(),
                FastPayCertificateV1::Transfer(cert.clone()),
            );
            owned_apply_v3_typed(
                NodeOptions {
                    data_dir: source.clone(),
                },
                cert,
                "validator-0",
            )?;
        }
        create_transfer_batch(BatchTransferOptions {
            data_dir: source.clone(),
            key_file: None,
            to: faucet.address.clone(),
            amount: 1,
            batch_file: batch_file.clone(),
        })?;
        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: source.clone(),
            batch_file: batch_file.clone(),
            certificate_file: None,
        })?;
        assert!(receipts[0].accepted, "{receipts:?}");
        if count >= 10_000 && (start + 16) % 64 == 0 {
            println!("soak: {} certified payments", start + 16);
        }
    }
    let genesis_file = tmp.path().join("genesis.json");
    fs::write(&genesis_file, genesis.to_json().map_err(io::Error::other)?)?;
    let cut = crate::keyed_ledger::export_checkpoint(&source, &archive)?;
    let replayed = crate::keyed_ledger::import_checkpoint(
        &receiver,
        &archive,
        "validator-1",
        &genesis_file,
        &source.join(FAUCET_ACCOUNT_FILE),
        &source.join(VALIDATOR_REGISTRY_GENESIS_FILE),
        &cut.state_root,
    )?;
    assert_eq!(cut, replayed);
    let mut sizes = BTreeMap::<&str, Size>::new();
    let mut max_metadata = 0;
    let mut max_values = 0;
    for dir in [&source, &receiver] {
        crate::keyed_ledger::forget_test_parent(dir)?;
        let node = NodeStore::new(dir);
        let ledger = node.read_ledger()?;
        assert_eq!(
            current_replicated_state_root(&node, &genesis)?,
            cut.state_root
        );
        let view = crate::keyed_ledger::runtime::durable_view(&node, &genesis)?;
        let mut rows = BTreeMap::new();
        view.visit(|k, v| {
            rows.insert(k.to_vec(), v.len());
            Ok(())
        })?;
        assert_eq!(view.root(), crate::keyed_ledger::full_root(&ledger)?);
        drop(view);
        let engine = dir.join("ledger-engine");
        let manifest_id: [u8; 32] = fs::read(engine.join("CURRENT"))?.try_into().unwrap();
        let pack = engine.join("gen").join(bytes_to_hex(&manifest_id));
        let packed: usize = rows.iter().map(|(k, v)| k.len() + v + 57).sum();
        assert_eq!(fs::metadata(pack.join("rows"))?.len(), packed as u64);
        let anchor: serde_json::Value =
            serde_json::from_slice(&node.read_engine_anchor(&manifest_id)?.unwrap())?;
        assert!(!anchor["clock"].as_array().unwrap().is_empty());
        assert!(anchor["clock"].as_array().unwrap().iter().all(|block| block
            .get("fastpay_pre_state_effects")
            .is_none_or(|v| v.as_array().unwrap().is_empty())));
        assert!(!dir.join(FASTPAY_LEDGER_SNAPSHOT_SIDECAR_FILE).exists());
        assert_eq!(
            rows.keys()
                .filter(|k| k[0] == 55)
                .map(|k| String::from_utf8(k[1..].to_vec()).unwrap())
                .collect::<BTreeSet<_>>(),
            digests
        );
        assert_eq!(ledger.fastpay_version_fences.len(), count);
        let db = node.transactional_store()?;
        db.verify_logical_integrity()?;
        assert_eq!(db.canonical_history_index_entries()?.len(), 2 * count);
        let indexes: BTreeMap<_, _> = db.fastpay_storage_row_sizes()?.into_iter().collect();
        assert_eq!(indexes.len(), 2 * count);
        for fence in &ledger.fastpay_version_fences {
            let certificate = &originals[&fence.lock_id];
            assert!(ledger.fastpay_input_fenced(&fence.inputs[0]));
            let served = owned_certificate_v3(
                NodeOptions {
                    data_dir: dir.clone(),
                },
                &fence.lock_id,
            )?;
            assert_eq!(serde_json::to_vec(certificate)?, served.as_bytes());
            let FastPayRecoveryDecisionV1::Confirmed {
                order_digest,
                certificate_digest,
            } = &fence.decision
            else {
                panic!("expected confirmation")
            };
            assert_eq!(
                db.anchored_fastpay_effect(&fence.lock_id)?.as_ref(),
                Some(fence)
            );
            assert_eq!(
                db.fastpay_order_index_entry(order_digest)?.unwrap().lock_id,
                fence.lock_id
            );
            let fk = [&[31], fence.lock_id.as_bytes()].concat();
            let bk = [&[55], certificate_digest.as_bytes()].concat();
            let ak = [b"fastpay_anchor_v1\0".as_slice(), fence.lock_id.as_bytes()].concat();
            let ok = [b"fastpay_order_v1\0".as_slice(), order_digest.as_bytes()].concat();
            let values = rows[&fk] + indexes[&ak] + indexes[&ok];
            let total = values + fk.len() + ak.len() + ok.len() + bk.len();
            max_values = max_values.max(values);
            max_metadata = max_metadata.max(total);
            assert!(
                values <= 1536 && total <= 1604,
                "{values} value, {total} key+value"
            );
            if dir == &source {
                sizes
                    .entry("31 fence, including spent-version guard")
                    .or_default()
                    .add(fk.len(), rows[&fk], 0);
                sizes
                    .entry("55 shared body")
                    .or_default()
                    .add(bk.len(), rows[&bk], rows[&bk]);
                sizes
                    .entry("redb lock index (sealed)")
                    .or_default()
                    .add(ak.len(), indexes[&ak], 0);
                sizes.entry("redb order index (sealed)").or_default().add(
                    ok.len(),
                    indexes[&ok],
                    0,
                );
            }
        }
        if dir == &source {
            for h in 3..=cut.height {
                let mut block = db.block(h)?.unwrap();
                let evidence = fs::read(archive.join(format!("{h:016x}.json")))?;
                let saved: serde_json::Value = serde_json::from_slice(&evidence)?;
                let exported: BlockRecord = serde_json::from_value(saved["block"].clone())?;
                assert_eq!(exported, block);
                let full = serde_json::to_vec(&block)?.len();
                let bodies = block
                    .fastpay_pre_state_effects
                    .iter()
                    .map(|f| {
                        serde_json::to_vec(f.certificate.as_ref().unwrap())
                            .unwrap()
                            .len()
                    })
                    .sum();
                if h == cut.height {
                    let manifest = fs::read(pack.join("manifest"))?;
                    assert!(manifest.ends_with(&evidence));
                    sizes
                        .entry("active cut manifest (one replaceable tip)")
                        .or_default()
                        .add(0, manifest.len(), bodies);
                }
                block.fastpay_pre_state_effects.clear();
                let (key_len, value_len) = db.block_row_size(h)?;
                assert_eq!(value_len, full + 49);
                sizes
                    .entry("redb anchoring blocks (sealed)")
                    .or_default()
                    .add(key_len, value_len, bodies);
                sizes
                    .entry("engine certified evidence (JSON)")
                    .or_default()
                    .add(0, evidence.len(), bodies);
                sizes
                    .entry("effect field in each block/evidence (subset)")
                    .or_default()
                    .add(0, full - serde_json::to_vec(&block)?.len(), bodies);
            }
        }
    }
    println!("largest decision and indexes: value={max_values} key+value={max_metadata} including body key");
    println!("spent-version guard: embedded in tag 31, standalone rows=0 key=0 value=0");
    for (table, s) in sizes {
        println!(
            "{count} payments | {table} | rows={} key={} value={} embedded_body={}",
            s.rows, s.key, s.value, s.body
        );
    }
    Ok(())
}

#[test]
fn fastpay_compact_fence_budget_and_two_node_restore() -> io::Result<()> {
    workload(100)
}

#[test]
#[ignore = "10,000 signed payments and certified checkpoint restore"]
fn fastpay_compact_fence_budget_and_two_node_restore_10000() -> io::Result<()> {
    workload(10_000)
}
