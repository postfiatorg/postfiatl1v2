use super::*;
use crate::validator_signer::{
    validator_signer_holds_registered_profile_keys, ValidatorPublicKey, ValidatorSignerDescription,
};

const H: u64 = 2;
const SEATS: u32 = 6;
const VALIDATOR: &str = "validator-0";

#[derive(Clone, Copy)]
enum Restore {
    Finalized,
    History(u64),
}

#[test]
fn finalized_import_and_certified_suffix() {
    on_large_stack(|| exercise(Restore::Finalized).unwrap());
}

#[test]
fn pruned_history_import() {
    for cut in [H - 1, H] {
        on_large_stack(move || exercise(Restore::History(cut)).unwrap());
    }
}

fn commit_decision(dir: &Path, batch: &GovernanceActionBatch) -> io::Result<()> {
    let batch_file = dir.join("decision.json");
    atomic_write(&batch_file, serde_json::to_vec(batch)?)?;
    let rows = apply_governance_batch(ApplyBatchOptions {
        data_dir: dir.to_owned(),
        certificate_file: Some(certify(dir, &batch_file, BATCH_KIND_GOVERNANCE)),
        batch_file,
    })?;
    assert!(rows.len() == 1 && rows[0].accepted);
    Ok(())
}

fn exercise(restore: Restore) -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("source");
    let backup = tmp.path().join("faucet.json");
    let mut g = Genesis::new_with_validator_count("policy-upgrade", SEATS);
    g.root_account_hash = Some(ChainHash::Sha3_384);
    g.ordered_history_v2_activation_height = Some(1);
    let (council, members) = registrations::register(&mut g).unwrap();
    let ids = local_validator_ids(SEATS)?;
    let policy_keys = crate::policy::test_keys(&ids);
    init_with_genesis_and_faucet(
        dir.clone(),
        VALIDATOR.into(),
        g.clone(),
        GenesisFaucetKeyTarget::WriteOutsideDataDir(backup.clone()),
    )?;
    let keys = ValidatorKeyFile {
        validators: ids
            .iter()
            .zip(&members)
            .map(|(id, (key, _, _))| ValidatorKeyRecord {
                node_id: id.clone(),
                algorithm_id: key.scheme.algorithm_id().into(),
                public_key_hex: bytes_to_hex(&key.public_key),
                private_key_hex: bytes_to_hex(&key.private_key),
            })
            .collect(),
    };
    write_validator_key_file(&dir.join(VALIDATOR_KEYS_FILE), &keys)?;
    let store = NodeStore::new(&dir);
    let prefix = tmp.path().join("restored-prefix");
    let switched = tmp.path().join("restored-switch");
    let complete = tmp.path().join("restored-complete");

    // File an ordinary council schedule before selecting a release on the receiver.
    let amendment = postfiat_consensus_cobalt::ratify_governance_amendment(
        &cobalt_domain(&g),
        &EssentialSubsetConfig::all_of(ids.clone()),
        GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT,
        20,
        ids.clone(),
    )
    .unwrap();
    let mut batch = build_governance_action_batch(&g, vec![amendment], vec![])?;
    let mut approval = validator_profile::GovernanceBatchApproval {
        nonce: 1,
        inclusion_height: H - 1,
        signatures: vec![],
    };
    let msg = approval
        .signing_message(&g, &genesis_hash(&g), &batch, "council-0")
        .unwrap();
    approval.signatures.push(validator_profile::Approval {
        position: 0,
        signature: bytes_to_hex(
            &signature::sign(
                council.scheme,
                &council.private_key,
                validator_profile::GOVERNANCE_CONTEXT,
                &msg,
            )
            .unwrap(),
        ),
    });
    batch.profile_approval = Some(approval);
    commit_decision(&dir, &batch)?;
    let parent = store.read_chain_tip()?;
    assert_eq!(parent.height, H - 1);
    assert!(store.read_governance()?.policy_cutover.is_none());
    crate::cobalt_authority::TEST_RELEASE.set(Some(H));
    validator_profile::POLICY_RELEASE_FOR_TESTS.set(Some(H));
    let snapshots = !matches!(restore, Restore::History(_));
    if snapshots {
        round_trip(restore, &dir, &prefix)?;
    }

    let domain = Domain {
        chain_id: g.chain_id.clone(),
        chain_hash: ChainHash::Sha3_384,
        genesis: hex_to_bytes(&genesis_hash(&g)).unwrap().try_into().unwrap(),
        protocol_version: g.protocol_version,
    };
    let root: RootBackup = serde_json::from_slice(&fs::read(&backup)?)?;
    let appointment = EverydayBackup::generate()
        .unwrap()
        .consent(&domain, root.address, 0)
        .unwrap();
    let control =
        sign_control(&root, &domain, Operation::Appoint(appointment), 1, 0, 1500).unwrap();
    commit_control(&dir, std::str::from_utf8(&control).unwrap());
    let tip = store.read_chain_tip()?;
    assert_eq!(tip.height, H);
    let state = store.read_governance()?;
    let marker = state.policy_cutover.as_ref().unwrap();
    assert_eq!(marker.parent, parent.block_hash);
    assert_eq!(marker.pending.len(), 1);
    if snapshots {
        round_trip(restore, &dir, &switched)?;
    }

    // Dismiss the pending schedule with the first validator decision.
    let mut dismissal = GovernanceActionBatch::new("", vec![]);
    dismissal.validator_decision_v2 = Some(ValidatorDecisionV2 {
        ancestor: marker.parent.clone(),
        nonce: state.profile_governance_nonce + 1,
        reference: marker.pending.keys().next().cloned(),
        first: H + 1,
        last: H + 1,
        ..Default::default()
    });
    let statement = crate::policy::statement(&g, &state, &dismissal, H + 1, &tip.block_hash)?;
    let threshold = postfiat_ordering_fast::bft_quorum_threshold(ids.len()).unwrap();
    let votes = policy_keys
        .iter()
        .take(threshold)
        .enumerate()
        .map(|(i, key)| {
            let position = i as u16;
            let msg = statement.message(position, &ids[i]).unwrap();
            validator_profile::Approval {
                position,
                signature: bytes_to_hex(
                    &signature::sign(key.scheme, &key.private_key, statement.context(), &msg)
                        .unwrap(),
                ),
            }
        })
        .collect();
    let signed = crate::policy::assemble(&g, &state, dismissal, H + 1, &tip.block_hash, votes)?;
    commit_decision(&dir, &signed)?;
    let post = store.read_governance()?;
    assert!(post.policy_cutover.as_ref().unwrap().pending.is_empty());
    assert_eq!(
        post.profile_governance_nonce,
        state.profile_governance_nonce + 1
    );
    assert!(
        verify_state(NodeOptions {
            data_dir: dir.clone()
        })?
        .verified
    );
    if let Restore::History(cut) = restore {
        prune(&dir, cut)?;
    }
    round_trip(restore, &dir, &complete)?;
    if snapshots {
        replay_suffix(&dir, &prefix)?;
        replay_suffix(&dir, &switched)?;
    }
    Ok(())
}

fn prune(dir: &Path, cut: u64) -> io::Result<()> {
    let output_file = dir.join("handoff.json");
    create_history_archive_handoff(HistoryArchiveHandoffCreateOptions {
        data_dir: dir.to_owned(),
        from_height: 1,
        to_height: cut,
        archive_uri: Some("archive://test/policy-upgrade".into()),
        output_file: output_file.clone(),
        overwrite: false,
    })?;
    let mut options = HistoryOptions::with_defaults(dir.to_owned());
    options.retain_recent_blocks = H + 1 - cut;
    options.minimum_replay_window_blocks = options.retain_recent_blocks;
    options.archive_handoff_file = Some(output_file);
    let pruned = history_prune(options)?;
    assert!(pruned.pruned && pruned.verify_after_prune.verified);
    Ok(())
}

fn round_trip(restore: Restore, dir: &Path, dest: &Path) -> io::Result<()> {
    let snapshot_dir = dest.with_extension("snapshot");
    let export = SnapshotExportOptions {
        data_dir: dir.to_owned(),
        snapshot_dir: snapshot_dir.clone(),
    };
    let import = SnapshotImportOptions {
        data_dir: dest.to_owned(),
        snapshot_dir: snapshot_dir.clone(),
        node_id: Some("receiver".into()),
    };
    match restore {
        Restore::Finalized => {
            export_snapshot_from_finalized_checkpoint(export)?;
            let digest = sha256_file_hex(&snapshot_dir.join(SNAPSHOT_MANIFEST_FILE), "manifest")?;
            import_snapshot_from_finalized_checkpoint(import, &digest)?;
        }
        Restore::History(cut) => {
            export_snapshot(export)?;
            import_snapshot(import)?;
            let saved = read_history_checkpoint_state_optional(&NodeStore::new(dest))?.unwrap();
            assert_eq!(saved.pruned_up_to_height, cut);
            assert_eq!(saved.governance.policy_cutover.is_some(), cut >= H);
        }
    }
    compare(dir, dest)
}

fn compare(dir: &Path, dest: &Path) -> io::Result<()> {
    let source = NodeStore::new(dir);
    let restored = NodeStore::new(dest);
    let tip = source.read_chain_tip()?;
    let actual = restored.read_chain_tip()?;
    assert_eq!(actual.height, tip.height);
    assert_eq!(actual.block_hash, tip.block_hash);
    assert_eq!(actual.state_root, tip.state_root);
    assert!(source.read_governance()? == restored.read_governance()?);
    assert!(source.read_ledger()? == restored.read_ledger()?);
    assert!(source.read_receipts()? == restored.read_receipts()?);
    assert!(source.read_batch_archive()? == restored.read_batch_archive()?);
    let registry = crate::consensus_artifacts::next_profile_vote_registry(dest)?.unwrap();
    assert_eq!(registry["height"], tip.height + 1);
    assert!(Some(registry) == crate::consensus_artifacts::next_profile_vote_registry(dir)?);
    let g = source.read_genesis()?;
    let member = &g.validator_profile.as_ref().unwrap().validators[0].binding;
    let public = |key: &str, algorithm: &str| ValidatorPublicKey {
        node_id: member.validator_id.clone(),
        algorithm_id: algorithm.into(),
        public_key_hex: key.into(),
    };
    let vote = public(&member.vote_key, validator_profile::ACTIVE.algorithm_id());
    let signer = ValidatorSignerDescription {
        uid: 0,
        pid: 1,
        durable_double_sign_protection: true,
        fastpay_entries: 0,
        highest_signed_height: None,
        vote_keys: vec![vote.clone()],
        proposal_keys: vec![vote],
        link_keys: vec![public(
            &member.link_key,
            validator_profile::EMERGENCY.algorithm_id(),
        )],
        committee_keys: vec![],
    };
    validator_signer_holds_registered_profile_keys(&signer, dest, VALIDATOR)?;
    assert!(
        verify_state(NodeOptions {
            data_dir: dest.to_owned()
        })?
        .verified
    );
    Ok(())
}

fn replay_suffix(dir: &Path, dest: &Path) -> io::Result<()> {
    let source = NodeStore::new(dir);
    let archive = source.read_batch_archive()?;
    let start = NodeStore::new(dest).read_chain_tip()?.height;
    // Use the same certificate reconstruction and per-kind apply calls as Follow.
    for block in source
        .read_blocks()?
        .blocks
        .into_iter()
        .filter(|b| b.header.height > start)
    {
        let header = &block.header;
        let entry = archive.find(&header.batch_kind, &header.batch_id).unwrap();
        let block_file = dest.join("block.json");
        let batch_file = dest.join("batch.json");
        let certificate_file = dest.join("certificate.json");
        atomic_write(&block_file, serde_json::to_vec_pretty(&block)?)?;
        atomic_write(&batch_file, entry.payload_json.as_bytes())?;
        reconstruct_block_certificate_from_archive(BlockCertificateFromArchiveOptions {
            data_dir: dest.to_owned(),
            block_file: block_file.clone(),
            batch_file: batch_file.clone(),
            certificate_file: certificate_file.clone(),
        })?;
        let options = ApplyBatchOptions {
            data_dir: dest.to_owned(),
            batch_file,
            certificate_file: Some(certificate_file),
        };
        let rows = match header.batch_kind.as_str() {
            BATCH_KIND_TRANSPARENT => apply_batch_with_replay(options, Some(block_file))?.receipts,
            BATCH_KIND_GOVERNANCE => apply_governance_batch_with_replay(options, Some(block_file))?,
            _ => unreachable!(),
        };
        assert!(rows.len() == 1 && rows[0].accepted);
        let tip = NodeStore::new(dest).read_chain_tip()?;
        assert_eq!(tip.height, header.height);
        assert_eq!(tip.block_hash, header.block_hash);
        assert_eq!(tip.state_root, header.state_root);
    }
    compare(dir, dest)
}
