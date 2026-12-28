use super::*;
use postfiat_types::{
    FastAssetIdV1, FastLaneReserveBalanceV1, GenesisExternalLane,
    GenesisExternalLanePolicy, SnapshotManifest, GENESIS_NATIVE_SUPPLY_ATOMS,
};

const LANE_RESERVED_ATOMS: u64 = 300_000_000;

pub(super) fn lane_genesis(chain_id: &str, validator_count: u32) -> Genesis {
    let mut genesis = Genesis::new_with_validator_count(chain_id, validator_count);
    genesis.external_lanes = Some(vec![GenesisExternalLane {
        id: "base-erc20".to_string(),
        reserved_atoms: LANE_RESERVED_ATOMS,
        release_window_blocks: 86_400,
        release_cap_bps: 200,
        policy: GenesisExternalLanePolicy {
            settlement: None,
            chain_id: 8453,
            lock_contract_address: format!("0x{}", "1a".repeat(20)),
            token_address: format!("0x{}", "2b".repeat(20)),
            token_runtime_code_hash: format!("0x{}", "3c".repeat(32)),
            lock_runtime_code_hash: format!("0x{}", "4d".repeat(32)),
            committee_epoch: 2,
            committee_root: format!("0x{}", "5e".repeat(48)),
            confirmation_depth: 64,
            exports_enabled: false,
        },
    }]);
    genesis.validate().expect("valid lane genesis");
    genesis
}

fn apply_one_transfer(data_dir: &Path, to: &str) -> Receipt {
    let batch_file = data_dir.join(format!("{to}.batch.json"));
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.to_path_buf(),
        key_file: None,
        to: to.to_string(),
        amount: ACCOUNT_RESERVE + 15,
        batch_file: batch_file.clone(),
    })
    .expect("create transfer batch");
    let receipts = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.to_path_buf(),
        batch_file,
        certificate_file: None,
    })
    .expect("apply transfer batch");
    assert!(receipts[0].accepted, "{receipts:?}");
    receipts.into_iter().next().expect("one receipt")
}

fn sibling_dir(data_dir: &Path, suffix: &str) -> PathBuf {
    data_dir.with_file_name(format!(
        "{}-{suffix}",
        data_dir.file_name().unwrap().to_string_lossy()
    ))
}

/// Archives and prunes heights `from..=to` and returns the written checkpoint.
fn prune_through(data_dir: &Path, from: u64, to: u64) -> io::Result<HistoryCheckpointState> {
    let proof_file = data_dir.join(format!("archive-handoff-{to}.json"));
    create_history_archive_handoff(HistoryArchiveHandoffCreateOptions {
        data_dir: data_dir.to_path_buf(),
        from_height: from,
        to_height: to,
        archive_uri: Some("archive://controlled-testnet/external-lane".to_string()),
        output_file: proof_file.clone(),
        overwrite: false,
    })?;
    let mut prune_options = HistoryOptions::with_defaults(data_dir.to_path_buf());
    prune_options.retain_recent_blocks = 0;
    prune_options.minimum_replay_window_blocks = 0;
    prune_options.archive_handoff_file = Some(proof_file);
    let prune = history_prune(prune_options)?;
    assert!(prune.pruned && prune.verify_after_prune.verified);
    let store = NodeStore::new(data_dir);
    assert!(!store.transactional_storage_active()?, "checkpoint is a file");
    Ok(read_history_checkpoint_state_optional(&store)?.expect("checkpoint written"))
}

/// A lane node with one fee-burning block, pruned through height 1.
fn pruned_lane_node(label: &str) -> (PathBuf, HistoryCheckpointState, Receipt) {
    let data_dir = unique_test_dir(&format!("postfiat-external-lane-{label}"));
    init_with_genesis(
        data_dir.clone(),
        "validator-0".to_string(),
        lane_genesis(&format!("postfiat-lane-{label}"), 3),
    )
    .expect("init lane genesis");
    let receipt = apply_one_transfer(&data_dir, "pfexternallane000000000000000000000002");
    let checkpoint = prune_through(&data_dir, 1, 1).expect("history prune");
    (data_dir, checkpoint, receipt)
}

/// Rewrites one snapshot file and its manifest entry, as a tamperer would.
fn rewrite_snapshot_file(snapshot_dir: &Path, name: &str, bytes: Vec<u8>) {
    let manifest_path = snapshot_dir.join(SNAPSHOT_MANIFEST_FILE);
    let mut manifest: SnapshotManifest =
        serde_json::from_slice(&fs::read(&manifest_path).expect("read manifest"))
            .expect("parse manifest");
    let entry = manifest
        .files
        .iter_mut()
        .find(|file| file.name == name)
        .expect("snapshot file listed");
    entry.hash_hex = hash_hex("postfiat.snapshot.file.v1", &bytes);
    entry.bytes = bytes.len() as u64;
    fs::write(snapshot_dir.join(name), bytes).expect("write tampered file");
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).expect("encode manifest"),
    )
    .expect("write manifest");
}

#[test]
fn lane_less_snapshot_with_short_faucet_is_refused_by_height_zero_replay() {
    let data_dir = unique_test_dir("postfiat-laneless-short-faucet");
    init_with_genesis(
        data_dir.clone(),
        "validator-0".to_string(),
        Genesis::new_with_validator_count("postfiat-laneless-short-faucet", 1),
    )
    .expect("init lane-less genesis");
    apply_one_transfer(&data_dir, "pfexternallane000000000000000000000005");
    let snapshot_dir = sibling_dir(&data_dir, "snapshot");
    let restored_dir = sibling_dir(&data_dir, "restored");
    export_snapshot(SnapshotExportOptions {
        data_dir: data_dir.clone(),
        snapshot_dir: snapshot_dir.clone(),
    })
    .expect("export snapshot");
    let mut faucet = read_faucet_account_file(&snapshot_dir.join(FAUCET_ACCOUNT_FILE))
        .expect("snapshot faucet");
    faucet.balance -= 1;
    // A short faucet passes the genesis-free bound of `validate_faucet_account`.
    validate_faucet_account(&faucet).expect("short faucet within the bound");
    rewrite_snapshot_file(
        &snapshot_dir,
        FAUCET_ACCOUNT_FILE,
        serde_json::to_vec_pretty(&faucet).expect("encode faucet"),
    );
    // Refused by the height-zero replay of `verify_replayed_blocks`: its exact
    // faucet check (`read_genesis_faucet_account_file`) compares the faucet
    // with the genesis supply.
    let error = import_snapshot(SnapshotImportOptions {
        data_dir: restored_dir.clone(),
        snapshot_dir: snapshot_dir.clone(),
        node_id: None,
    })
    .unwrap_err();
    assert!(
        error.to_string().contains(&format!(
            "genesis faucet balance {} does not equal genesis native supply",
            GENESIS_NATIVE_SUPPLY_ATOMS - 1
        )),
        "{error}"
    );
    for dir in [data_dir, snapshot_dir] {
        let _ = fs::remove_dir_all(dir);
    }
}

#[test]
fn history_prune_with_checkpoint_refuses_short_faucet() {
    let (data_dir, _, _) = pruned_lane_node("prune-short-faucet");
    apply_one_transfer(&data_dir, "pfexternallane000000000000000000000006");
    let faucet_path = data_dir.join(FAUCET_ACCOUNT_FILE);
    let mut faucet = read_faucet_account_file(&faucet_path).expect("faucet");
    faucet.balance -= 1;
    write_faucet_account_file(&faucet_path, &faucet).expect("faucet within the bound");
    // With a checkpoint the prune never rebuilds the genesis ledger, so only
    // its exact faucet read refuses the short faucet.
    let error = prune_through(&data_dir, 2, 2).unwrap_err();
    assert!(
        error.to_string().contains(&format!(
            "genesis faucet balance {} does not equal genesis native supply",
            GENESIS_NATIVE_SUPPLY_ATOMS - LANE_RESERVED_ATOMS - 1
        )),
        "{error}"
    );
    fs::remove_dir_all(data_dir).expect("cleanup");
}

/// A populated lane-less ledger from the fixture of
/// `replicated_state_root_commits_every_fastlane_ledger_field`: accounts, an
/// asset definition and a FastLane reserve.
fn populated_laneless_ledger(genesis: &Genesis) -> LedgerState {
    let asset = AssetDefinition::new(&genesis.chain_id, "pfissuer0", "ROOTA", 1, 0)
        .expect("root asset A");
    let asset_id = FastAssetIdV1(
        hex_to_bytes(&asset.asset_id)
            .expect("asset id hex")
            .try_into()
            .expect("asset id length"),
    );
    let mut ledger = LedgerState::new(vec![
        Account::new(
            "pfexternallanefaucet000000000000000001",
            GENESIS_NATIVE_SUPPLY_ATOMS - 1_000,
            Some("ab".repeat(32)),
        ),
        Account::new("pfexternallaneholder000000000000000002", 1_000, None),
    ]);
    ledger.asset_definitions = postfiat_types::ledger_vec(vec![asset]);
    ledger.fast_lane_reserves.push(FastLaneReserveBalanceV1 {
        asset_id,
        amount_atoms: 7,
    });
    ledger
}

#[test]
fn populated_laneless_ledger_bytes_and_root_are_unchanged() {
    let genesis = Genesis::new("postfiat-fastlane-root-test");
    let ledger = populated_laneless_ledger(&genesis);
    let json = serde_json::to_vec(&ledger).expect("ledger json");
    assert!(!String::from_utf8_lossy(&json).contains("external_lanes"));
    let root = replicated_state_root(
        &genesis,
        &GovernanceState::new(4),
        &ledger,
        &Vec::<String>::new(),
        &ShieldedState::empty(),
        &BridgeState::empty(),
    )
    .expect("state root");
    // Frozen at base commit 417c0d51 (before genesis external lanes existed)
    // by running this fixture in a scratch worktree of that commit.
    let json_hash: String = <sha3::Sha3_384 as sha3::Digest>::digest(&json)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(json.len(), 817);
    assert_eq!(
        json_hash,
        "00b223ef12d3685374dabac985d346c25a288c2318cd293be5e3af7636f7332147ed8fd644187d5416ab7dea8c3c81c9"
    );
    assert_eq!(
        root,
        "c1edff6b30f85947c014054c19fb1bf91a2304dd22a17000cee0bd9ead6edf7a4a1ac2c37be163d6e6bc4794c0a3bc54"
    );
}


// ---- P2.4: the release path on a local chain --------------------------------

pub(super) mod release_path {
    use super::*;
    use postfiat_crypto_provider::{
        address_from_public_key, bytes_to_hex, hex_to_bytes, ml_dsa_65_keygen_from_seed,
        ml_dsa_65_sign, ml_dsa_65_sign_with_context_seed, MlDsa65KeyPair, ML_DSA_65_ALGORITHM,
    };
    use postfiat_types::{
        AssetTransactionOperation, EthereumCheckpointCertificateV1, EthereumCheckpointVoteV1,
        EthereumExternalEventProofV1, EthereumFinalizedCheckpointV1, EthereumReceiptProofV1, ExternalLaneReleaseOperationV1, FastSwapChainDomainV1, FastSwapCommitteeDomainV1,
        FastSwapCommitteeRootV1, FastSwapCommitteeV1, FastSwapOpaqueHashV1, FastSwapValidatorV1,
        SignedAssetTransaction, UnsignedAssetTransaction, ETHEREUM_CHECKPOINT_SCHEMA_V1,
        ETHEREUM_CHECKPOINT_VOTE_CONTEXT_V1, EXTERNAL_LANE_RELEASE_TRANSACTION_KIND_V1,
        FASTSWAP_SCHEMA_VERSION_V1,
    };

    struct Chain {
        data_dir: PathBuf,
        genesis: Genesis,
        keys: Vec<MlDsa65KeyPair>,
        committee: FastSwapCommitteeV1,
        recipient: String,
    }

    fn keccak(bytes: &[u8]) -> [u8; 32] {
        postfiat_bridge::ethereum_keccak256(bytes)
    }

    fn rlp(base: u8, payload: &[u8]) -> Vec<u8> {
        if base == 0x80 && payload.len() == 1 && payload[0] <= 0x7f {
            return payload.to_vec();
        }
        let mut encoded = if payload.len() < 56 {
            vec![base + payload.len() as u8]
        } else {
            let length = payload.len().to_be_bytes();
            let first = length.iter().position(|byte| *byte != 0).unwrap_or(7);
            let mut prefix = vec![base + 55 + (8 - first) as u8];
            prefix.extend_from_slice(&length[first..]);
            prefix
        };
        encoded.extend_from_slice(payload);
        encoded
    }

    fn word(value: u64) -> [u8; 32] {
        let mut word = [0_u8; 32];
        word[24..].copy_from_slice(&value.to_be_bytes());
        word
    }

    /// A four-validator local chain whose genesis lane names the epoch-one
    /// committee (validator ids `validator-0..3`, deterministic checkpoint
    /// keys). A signed FastSwap governance bootstrap registers it, so replay,
    /// prune and snapshots reproduce it.
    mod l1 { include!("../../../execution/test_support/base_finality.rs"); }
    fn lane_chain(label: &str) -> Chain {
        lane_chain_with_window(label, 86_400)
    }

    fn lane_chain_with_window(label: &str, release_window_blocks: u64) -> Chain {
        lane_chain_with(label, release_window_blocks, None, 4)
    }

    /// `validator_count` sizes the validator set and the lane committee,
    /// which the FastSwap bootstrap binds to it, at quorum ⌊2n/3⌋ + 1.
    fn lane_chain_with(
        label: &str,
        release_window_blocks: u64,
        consensus_v2_activation_height: Option<u64>,
        validator_count: u32,
    ) -> Chain {
        lane_chain_configured(label, release_window_blocks, consensus_v2_activation_height, validator_count, |_| {})
    }

    /// [`lane_chain_with`] whose lane policy `edit_policy` changes before
    /// the genesis is written.
    fn lane_chain_configured(
        label: &str,
        release_window_blocks: u64,
        consensus_v2_activation_height: Option<u64>,
        validator_count: u32,
        edit_policy: impl FnOnce(&mut GenesisExternalLanePolicy),
    ) -> Chain {
        lane_chain_with_genesis(label, release_window_blocks, consensus_v2_activation_height, validator_count, |genesis| {
            edit_policy(&mut genesis.external_lanes.as_mut().expect("lanes")[0].policy)
        })
    }

    /// [`lane_chain_with`] whose genesis `edit_genesis` changes, after the
    /// lane committee is set, before it is written.
    fn lane_chain_with_genesis(
        label: &str,
        release_window_blocks: u64,
        consensus_v2_activation_height: Option<u64>,
        validator_count: u32,
        edit_genesis: impl FnOnce(&mut Genesis),
    ) -> Chain {
        let keys: Vec<_> = (0..u8::try_from(validator_count).expect("count"))
            .map(|index| ml_dsa_65_keygen_from_seed(&[0x81 + index; 32]))
            .collect();
        let mut committee = FastSwapCommitteeV1 {
            domain: FastSwapCommitteeDomainV1 {
                chain: FastSwapChainDomainV1 {
                    chain_id: String::new(),
                    genesis_hash: FastSwapOpaqueHashV1([0; 48]),
                    protocol_version: 1,
                },
                fastswap_schema_version: FASTSWAP_SCHEMA_VERSION_V1,
                committee_epoch: 1,
                committee_root: FastSwapCommitteeRootV1::ZERO,
                validator_count: u16::try_from(validator_count).expect("count"),
                quorum: u16::try_from(2 * validator_count / 3 + 1).expect("quorum"),
            },
            validators: keys
                .iter()
                .enumerate()
                .map(|(index, key)| FastSwapValidatorV1 {
                    validator_id: format!("validator-{index}"),
                    public_key: key.public_key.clone(),
                })
                .collect(),
        };
        committee.domain.committee_root = committee.computed_root().expect("root");
        let mut genesis = lane_genesis(&format!("postfiat-lane-{label}"), validator_count);
        genesis.external_lanes.as_mut().expect("lanes")[0].release_window_blocks =
            release_window_blocks;
        genesis.consensus_v2_activation_height = consensus_v2_activation_height;
        let policy = &mut genesis.external_lanes.as_mut().expect("lanes")[0].policy;
        policy.committee_epoch = 1;
        policy.committee_root = format!("0x{}", bytes_to_hex(&committee.domain.committee_root.0));
        genesis.external_lanes.as_mut().unwrap()[0].policy.settlement = Some(l1::config(Vec::new()));
        edit_genesis(&mut genesis);
        // Pin only the synthetic finalized L1 receipts used by these release and export fixtures.
        let recipient=address_from_public_key(&ml_dsa_65_keygen_from_seed(&[0x99;32]).public_key);
        let lane=&genesis.external_lanes()[0];
        let mut cases=vec![(1,ACCOUNT_RESERVE+1000),(2,lane.window_cap_atoms()),(1,lane.window_cap_atoms()+1),
            (1,lane.window_cap_atoms_for_bps(100)+1),(2,lane.window_cap_atoms_for_bps(200)),(2,ACCOUNT_RESERVE+100)];
        cases.extend([
            (1, 1_000_000), (1, ACCOUNT_RESERVE + 100_000), (1, ACCOUNT_RESERVE + 2_000_000),
            (2, ACCOUNT_RESERVE + 1_000), (2, 1_000), (3, 1_000),
        ]);
        cases.extend((1..=5).map(|i|(i,ACCOUNT_RESERVE+100*i)));
        let roots=cases.into_iter().map(|(nonce,amount)| {
            let root=unsigned_lock_proof(&genesis,&recipient,&committee,nonce,amount).checkpoint_certificate.checkpoint.receipts_root;
            l1::seal(8453,1000+nonce,root,604800).l1_receipts_root
        }).collect();
        genesis.external_lanes.as_mut().unwrap()[0].policy.settlement.as_mut().unwrap().finalized_receipts_roots = roots;
        genesis.validate().expect("lane genesis");
        committee.domain.chain = FastSwapChainDomainV1 {
            chain_id: genesis.chain_id.clone(),
            genesis_hash: FastSwapOpaqueHashV1(
                hex_to_bytes(&genesis_hash(&genesis))
                    .expect("hash hex")
                    .try_into()
                    .expect("48-byte hash"),
            ),
            protocol_version: genesis.protocol_version,
        };
        let data_dir = unique_test_dir(&format!("postfiat-external-lane-{label}"));
        init_with_genesis(data_dir.clone(), "validator-0".to_string(), genesis.clone())
            .expect("init lane genesis");
        bootstrap_committee(&data_dir, &committee, validator_count);
        let recipient_key = ml_dsa_65_keygen_from_seed(&[0x99; 32]);
        Chain {
            data_dir,
            genesis,
            keys,
            committee,
            recipient: address_from_public_key(&recipient_key.public_key),
        }
    }

    /// Registers `committee` through a governance batch signed by all
    /// `validator_count` validators, as `fastswap_epoch_one_bootstrap_is_governance_bound_and_canonically_committed` does.
    fn bootstrap_committee(data_dir: &Path, committee: &FastSwapCommitteeV1, validator_count: u32) {
        let validator_keys =
            read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).expect("validator keys");
        let payload = postfiat_types::FastSwapGovernanceBootstrapPayloadV1 {
            issuer_approvals: Vec::new(),
            committee: committee.clone(),
            asset_rules: Vec::new(),
            policies: Vec::new(),
            activation_height: 10,
        };
        let payload_file = data_dir.join("fastswap-bootstrap-payload.json");
        let amendment_file = data_dir.join("fastswap-bootstrap-amendment.unsigned.json");
        let signed_amendment_file = data_dir.join("fastswap-bootstrap-amendment.signed.json");
        let batch_file = data_dir.join("fastswap-bootstrap-batch.json");
        fs::write(&payload_file, serde_json::to_vec_pretty(&payload).expect("payload json"))
            .expect("write payload");
        let validators = local_validator_ids(validator_count).expect("validator ids");
        create_fastswap_governance_bootstrap(FastSwapGovernanceBootstrapOptions {
            data_dir: data_dir.to_path_buf(),
            validators: validators.clone(),
            support: validators,
            activation_height: 0,
            veto_until_height: 0,
            paused: false,
            payload_file: payload_file.clone(),
            amendment_file: amendment_file.clone(),
            batch_file: data_dir.join("fastswap-bootstrap-batch.unsigned.json"),
        })
        .expect("bootstrap proposal");
        let authorization_files = write_split_validator_key_files(data_dir, &validator_keys)
            .iter()
            .map(|(validator, key_file)| {
                let authorization_file =
                    data_dir.join(format!("{validator}.fastswap-authorization.json"));
                sign_governance_amendment_authorization(GovernanceAuthorizationSignOptions {
                    data_dir: data_dir.to_path_buf(),
                    amendment_file: amendment_file.clone(),
                    validator: validator.clone(),
                    validator_key_file: key_file.clone(),
                    proposal_slot: 1,
                    expires_at_height: 8,
                    authorization_file: authorization_file.clone(),
                })
                .expect("sign bootstrap");
                authorization_file
            })
            .collect::<Vec<_>>();
        assemble_signed_governance_amendment(GovernanceAmendmentAssembleOptions {
            data_dir: data_dir.to_path_buf(),
            amendment_file,
            authorization_files,
            proposal_slot: 1,
            output_file: signed_amendment_file.clone(),
        })
        .expect("assemble amendment");
        assemble_signed_fastswap_governance_bootstrap(SignedFastSwapGovernanceBootstrapOptions {
            data_dir: data_dir.to_path_buf(),
            payload_file,
            signed_amendment_file,
            proposal_slot: 1,
            batch_file: batch_file.clone(),
        })
        .expect("assemble bootstrap");
        let receipts = apply_governance_batch(ApplyBatchOptions {
            data_dir: data_dir.to_path_buf(),
            batch_file,
            certificate_file: None,
        })
        .expect("apply bootstrap");
        assert!(receipts[0].accepted, "{receipts:?}");
        let ledger = NodeStore::new(data_dir).read_ledger().expect("ledger");
        assert_eq!(ledger.fastswap_committees, vec![committee.clone()]);
    }

    /// A committee checkpoint of a Base block whose one receipt holds
    /// `Locked(nonce, holder, keccak(recipient), recipient, amount)`.
    /// A `0x` lane policy field as bytes.
    fn lane_bytes<const N: usize>(value: &str) -> [u8; N] {
        hex_to_bytes(&value[2..]).expect("lane hex").try_into().expect("lane field length")
    }

    fn lock_proof(chain: &Chain, nonce: u64, amount: u64) -> EthereumExternalEventProofV1 {
        lock_proof_by(chain, &chain.committee, &chain.keys, nonce, amount)
    }

    /// [`lock_proof`] attested by `committee`, whose members hold `keys`.
    fn lock_proof_by(
        chain: &Chain,
        committee: &FastSwapCommitteeV1,
        keys: &[MlDsa65KeyPair],
        nonce: u64,
        amount: u64,
    ) -> EthereumExternalEventProofV1 {
        let mut proof = unsigned_lock_proof(&chain.genesis, &chain.recipient, committee, nonce, amount);
        let checkpoint = &proof.checkpoint_certificate.checkpoint;
        proof.checkpoint_certificate.votes = keys
            .iter()
            .enumerate()
            .take(usize::from(committee.domain.quorum))
            .map(|(index, key)| {
                let mut vote = EthereumCheckpointVoteV1 {
                    validator_id: format!("validator-{index}"),
                    signature: Vec::new(),
                };
                vote.signature = ml_dsa_65_sign_with_context_seed(
                    &key.private_key,
                    &vote.signing_bytes(checkpoint).expect("vote bytes"),
                    ETHEREUM_CHECKPOINT_VOTE_CONTEXT_V1,
                    &[0xc0 + index as u8; 32],
                )
                .expect("vote");
                vote
            })
            .collect();
        proof
    }

    fn unsigned_lock_proof(
        genesis: &Genesis, recipient: &str, committee: &FastSwapCommitteeV1, nonce: u64, amount: u64,
    ) -> EthereumExternalEventProofV1 {
        let lane = &genesis.external_lanes()[0];
        let lock_contract = lane_bytes(&lane.policy.lock_contract_address);
        let mut holder = [0_u8; 32];
        holder[12..].copy_from_slice(&[0x11; 20]);
        let topics = [
            keccak(b"Locked(uint64,address,bytes32,bytes,uint64)"),
            word(nonce),
            holder,
            keccak(recipient.as_bytes()),
        ];
        let mut data = word(0x40).to_vec();
        data.extend_from_slice(&word(amount));
        data.extend_from_slice(&word(recipient.len() as u64));
        data.extend_from_slice(recipient.as_bytes());
        data.resize(data.len().div_ceil(32) * 32, 0);
        let topic_items: Vec<u8> = topics.iter().flat_map(|topic| rlp(0x80, topic)).collect();
        let log = rlp(
            0xc0,
            &[rlp(0x80, &lock_contract), rlp(0xc0, &topic_items), rlp(0x80, &data)].concat(),
        );
        let receipt = rlp(
            0xc0,
            &[rlp(0x80, &[1]), rlp(0x80, &[1]), rlp(0x80, &[0; 256]), rlp(0xc0, &log)].concat(),
        );
        let leaf = rlp(0xc0, &[rlp(0x80, &[0x20, 0x80]), rlp(0x80, &receipt)].concat());
        let checkpoint = EthereumFinalizedCheckpointV1 {
            schema_version: ETHEREUM_CHECKPOINT_SCHEMA_V1,
            pftl_domain: committee.domain.chain.clone(),
            route_id: lane.id.clone(),
            route_config_digest: FastSwapOpaqueHashV1(lane.route_config_digest().expect("digest")),
            ethereum_chain_id: lane.policy.chain_id,
            block_number: 1_000 + nonce,
            block_hash: keccak(&l1::seal(8453,1000+nonce,keccak(&leaf),604800).output_header),
            receipts_root: keccak(&leaf),
            observed_head_number: 2_000 + nonce,
            minimum_confirmations: 64,
            authority_epoch: committee.domain.committee_epoch,
            committee_root: committee.domain.committee_root,
            handoff_controller: lock_contract,
            wrapped_navcoin_token: lane_bytes(&lane.policy.token_address),
            handoff_controller_code_hash: lane_bytes(&lane.policy.lock_runtime_code_hash),
            wrapped_navcoin_code_hash: lane_bytes(&lane.policy.token_runtime_code_hash),
        };
        EthereumExternalEventProofV1 {
            inbound: None,
            checkpoint_certificate: EthereumCheckpointCertificateV1 { checkpoint, votes: vec![] },
            receipt_proof: EthereumReceiptProofV1 {
                transaction_index: 0,
                receipt_rlp: receipt,
                proof_nodes_rlp: vec![leaf],
            },
            log_index: 0,
        }
    }

    #[cfg(feature = "new-devnet-accounts")]
    mod profile_submissions {
        include!("profile_submissions.rs");
    }

    fn release_tx(
        chain: &Chain,
        lane_id: &str,
        nonce: u64,
        amount: u64,
        sequence: u64,
    ) -> SignedAssetTransaction {
        release_tx_with(chain, lane_id, nonce, amount, sequence, lock_proof(chain, nonce, amount))
    }

    fn release_tx_with(
        chain: &Chain,
        lane_id: &str,
        nonce: u64,
        amount: u64,
        sequence: u64,
        proof: EthereumExternalEventProofV1,
    ) -> SignedAssetTransaction {
        let faucet = read_transfer_key_file(&chain.data_dir, None).expect("faucet key");
        let unsigned = UnsignedAssetTransaction {
            everyday_intent: None,
            root_business: None,
            chain_id: chain.genesis.chain_id.clone(),
            genesis_hash: genesis_hash(&chain.genesis),
            protocol_version: chain.genesis.protocol_version,
            address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
            transaction_kind: EXTERNAL_LANE_RELEASE_TRANSACTION_KIND_V1.to_string(),
            signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
            source: faucet.address.clone(),
            fee: 1_000,
            sequence,
            operation: AssetTransactionOperation::ExternalLaneReleaseV1(
                ExternalLaneReleaseOperationV1 {
                    finality: Some(l1::seal(8453,1000+nonce,proof.checkpoint_certificate.checkpoint.receipts_root,604800)),
                    submitter: faucet.address.clone(),
                    lane_id: lane_id.to_string(),
                    source_chain_id: 8453,
                    lock_contract_address: chain.genesis.external_lanes()[0]
                        .policy
                        .lock_contract_address
                        .clone(),
                    lock_nonce: nonce,
                    amount_atoms: amount,
                    recipient: chain.recipient.clone(),
                    proof,
                },
            ),
        };
        let private_key = hex_to_bytes(&faucet.private_key_hex).expect("key bytes");
        let signature = ml_dsa_65_sign(&private_key, &unsigned.signing_bytes()).expect("sign");
        SignedAssetTransaction {
            unsigned,
            algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
            public_key_hex: faucet.public_key_hex.clone(),
            signature_hex: bytes_to_hex(&signature),
        }
    }

    /// Admits the transaction through the mempool, proposes a batch from the
    /// mempool and applies it: the path a submitted release takes.
    /// Certified with a consensus v2 commit from the chain's v2 activation on.
    fn admit_and_apply(chain: &Chain, tx: &SignedAssetTransaction, label: &str) -> Receipt {
        let store = NodeStore::new(&chain.data_dir);
        let genesis = store.read_genesis().expect("genesis");
        let next = next_block_height_from_chain_tip(&store, &genesis).expect("next height");
        admit_and_apply_with(chain, tx, label, consensus_v2_active_at(&genesis, next))
    }

    /// With `consensus_v2`, the block carries a block certificate and a
    /// consensus v2 commit signed by all validators named by genesis, so it can be a
    /// finalized checkpoint.
    fn admit_and_apply_with(
        chain: &Chain,
        tx: &SignedAssetTransaction,
        label: &str,
        consensus_v2: bool,
    ) -> Receipt {
        submit_signed_asset_transaction_json_to_mempool(SignedAssetTransactionJsonSubmitOptions {
            data_dir: chain.data_dir.clone(),
            signed_asset_transaction_json: serde_json::to_string(tx).expect("tx json"),
        })
        .expect("mempool admits the release");
        let batch_file = chain.data_dir.join(format!("{label}.batch.json"));
        create_mempool_batch(MempoolBatchOptions {
            data_dir: chain.data_dir.clone(),
            batch_file: batch_file.clone(),
            max_transactions: 8,
        })
        .expect("mempool batch");
        let certificate_file =
            consensus_v2.then(|| consensus_v2_certificate(&chain.data_dir, &batch_file, label));
        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: chain.data_dir.clone(),
            batch_file,
            certificate_file,
        })
        .expect("apply batch");
        assert_eq!(receipts.len(), 1, "{receipts:?}");
        receipts.into_iter().next().expect("receipt")
    }

    /// A block certificate with a consensus v2 commit for the next block, as
    /// `active_fastpay_certify` builds it: the fixture holds every validator
    /// key, so it signs every vote directly.
    fn consensus_v2_certificate(data_dir: &Path, batch_file: &Path, label: &str) -> PathBuf {
        signed_batch_certificate(
            data_dir,
            batch_file,
            label,
            BATCH_KIND_TRANSPARENT,
            &data_dir.join(VALIDATOR_KEYS_FILE),
        )
    }

    pub(in crate::tests) fn signed_batch_certificate(
        data_dir: &Path,
        batch_file: &Path,
        label: &str,
        kind: &str,
        key_file: &Path,
    ) -> PathBuf {
        signed_batch_certificate_with(data_dir, batch_file, label, kind, key_file, |_| {})
    }

    /// `signed_batch_certificate`, with `tamper` applied to the proposal before
    /// the consensus V2 votes sign it (profile chains only).
    pub(in crate::tests) fn signed_batch_certificate_with(
        data_dir: &Path,
        batch_file: &Path,
        label: &str,
        kind: &str,
        key_file: &Path,
        tamper: impl FnOnce(&mut crate::BlockProposalFile),
    ) -> PathBuf {
        let data_dir = data_dir.to_path_buf();
        let key_file = key_file.to_path_buf();
        let height = NodeStore::new(&data_dir).read_chain_tip().expect("tip").height + 1;
        let proposer = block_proposer(BlockProposerOptions {
            data_dir: data_dir.clone(),
            block_height: height,
            view: 0,
        })
        .expect("proposer")
        .proposer;
        let proposal_file = data_dir.join(format!("{label}.proposal.json"));
        let mut proposal = propose_batch(BatchProposalOptions {
            data_dir: data_dir.clone(),
            verify_block_log: false,
            batch_kind: Some(kind.into()),
            batch_file: batch_file.to_path_buf(),
            proposal_file: proposal_file.clone(),
            view: Some(0),
            timeout_certificate_file: None,
            key_file: Some(key_file.clone()),
            validator_id: Some(proposer),
        })
        .expect("proposal");
        let certificate_file = data_dir.join(format!("{label}.certificate.json"));
        let profile = NodeStore::new(&data_dir).read_genesis().unwrap().validator_profile.is_some();
        let legacy = (!profile).then(|| {
        let validator_count = NodeStore::new(&data_dir).read_genesis().expect("genesis").validator_count;
        let vote_files = local_validator_ids(validator_count)
            .expect("validator ids")
            .into_iter()
            .map(|validator| {
                let vote_file = data_dir.join(format!("{label}.{validator}.vote.json"));
                create_block_vote(BlockVoteOptions {
                    data_dir: data_dir.clone(),
                    verify_block_log: false,
                    key_file: key_file.clone(),
                    validator_id: Some(validator),
                    batch_file: Some(batch_file.to_path_buf()),
                    proposal_file: Some(proposal_file.clone()),
                    timeout_certificate_file: None,
                    block_height: Some(proposal.block_height),
                    vote_file: vote_file.clone(),
                })
                .expect("block vote");
                vote_file
            })
            .collect();
        aggregate_block_certificate(BlockCertificateOptions {
            data_dir: data_dir.clone(),
            verify_block_log: false,
            batch_file: Some(batch_file.to_path_buf()),
            proposal_file: Some(proposal_file),
            timeout_certificate_file: None,
            block_height: Some(proposal.block_height),
            vote_files,
            certificate_file: certificate_file.clone(),
        })
        .expect("block certificate")
        });
        tamper(&mut proposal);
        let consensus_proposal =
            create_consensus_v2_proposal_for_block(&data_dir, &proposal, None, &key_file)
                .expect("consensus v2 proposal");
        let keys = read_validator_key_file(&key_file).expect("validator keys");
        let sign_votes = |phase| {
            keys.validators
                .iter()
                .map(|key| {
                    let mut vote = postfiat_types::ConsensusV2Vote {
                        schema: postfiat_types::CONSENSUS_V2_VOTE_SCHEMA.into(),
                        domain: consensus_proposal.domain.clone(),
                        round: consensus_proposal.round,
                        phase,
                        block: Some(consensus_proposal.block.clone()),
                        validator: key.node_id.clone(),
                        signature: postfiat_types::ConsensusV2Signature {
                            algorithm_id: key.algorithm_id.clone(),
                            signer: key.node_id.clone(),
                            public_key_hex: key.public_key_hex.clone(),
                            signature_hex: "00".into(),
                        },
                    };
                    vote.signature.signature_hex = bytes_to_hex(
                        &postfiat_crypto_provider::signature::sign(
                            postfiat_types::validator_profile::signer_scheme(&key.algorithm_id).unwrap(),
                            &hex_to_bytes(&key.private_key_hex).expect("key hex"),
                            postfiat_ordering_fast::CONSENSUS_V2_VOTE_CONTEXT,
                            &postfiat_ordering_fast::consensus_v2_vote_signing_bytes(&vote)
                                .expect("vote bytes"),
                        )
                        .expect("vote signature"),
                    );
                    vote
                })
                .collect()
        };
        let qc = |phase| {
            certify_and_persist_consensus_v2_votes(
                &data_dir,
                consensus_proposal.round,
                phase,
                Some(consensus_proposal.block.clone()),
                sign_votes(phase),
            )
            .expect("consensus v2 QC")
        };
        let prepare_qc = qc(postfiat_types::ConsensusV2Phase::Prepare);
        let precommit_qc = qc(postfiat_types::ConsensusV2Phase::Precommit);
        let commit = assemble_consensus_v2_commit(&data_dir, &proposal, consensus_proposal, None, prepare_qc, precommit_qc).expect("consensus v2 commit");
        let certificate = if let Some(mut certificate) = legacy {
            certificate.consensus_v2_commit = Some(commit);
            certificate
        } else {
            VerifiedBlockCertificateFile::from_profile_commit(&data_dir, &proposal, commit).expect("profile block certificate").as_block_certificate_file().clone()
        };
        write_block_certificate_file(&certificate_file, &certificate).expect("write certificate");
        certificate_file
    }

    /// A refused release: mempool admission refuses it with `code`, and so
    /// does the batch builder's dry run when it is handed the transaction
    /// directly, so no block proposed by this node carries it.
    fn refused_everywhere(chain: &Chain, tx: &SignedAssetTransaction, code: &str, label: &str) {
        let error = submit_signed_asset_transaction_json_to_mempool(
            SignedAssetTransactionJsonSubmitOptions {
                data_dir: chain.data_dir.clone(),
                signed_asset_transaction_json: serde_json::to_string(tx).expect("tx json"),
            },
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains(&format!("mempool admission rejected `{code}`")), "{error}");
        let tx_file = chain.data_dir.join(format!("{label}.tx.json"));
        fs::write(&tx_file, serde_json::to_vec(tx).expect("tx json")).expect("write tx");
        let error = create_signed_asset_transaction_batch(SignedAssetTransactionBatchOptions {
            data_dir: chain.data_dir.clone(),
            batch_file: chain.data_dir.join(format!("{label}.batch.json")),
            signed_asset_transaction_files: vec![tx_file],
        })
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("rejected in batch dry-run at height") && error.contains(&format!(": {code} (")),
            "{error}"
        );
    }

    // ---- P2.5: the governed release cap on a local chain -------------------

    fn tip_height(chain: &Chain) -> u64 {
        read_chain_tip_or_reconstruct_for_genesis(&NodeStore::new(&chain.data_dir), &chain.genesis)
            .expect("tip")
            .height
    }

    fn faucet_sequence(chain: &Chain) -> u64 {
        let faucet = read_transfer_key_file(&chain.data_dir, None).expect("faucet key");
        let ledger = NodeStore::new(&chain.data_dir).read_ledger().expect("ledger");
        ledger.account(&faucet.address).expect("faucet").sequence + 1
    }

    // ---- P2.5: the governed committee epoch move -----------------------------

    /// The Base checkpoint source commands against a mock Base RPC.
    mod checkpoint_source {
        
    }

    mod export_path {
        use super::*;
        include!("external_lane_export_tests.rs");
    }
}
