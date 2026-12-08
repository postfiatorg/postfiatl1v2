use super::*;
use crate::tests::fastpay_account_epoch::registrations;
use postfiat_crypto_provider::signature::{keygen, sign};
use postfiat_rpc_sdk::root_accounts::{
    sign_control, sign_everyday_transaction, Domain, EverydayBackup, Operation, RootBackup,
};
use postfiat_types::{
    root_accounts::ChainHash, validator_profile::*, FASTSWAP_SCHEMA_VERSION_ML_DSA_87,
};
use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn with_rpc_server<T>(dir: &Path, requests: usize, call: impl FnOnce(u16) -> T) -> T {
    let exe = std::env::var_os("POSTFIAT_PROFILE_TEST_NODE")
        .expect("set POSTFIAT_PROFILE_TEST_NODE to the profile postfiat-node binary");
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let ready = dir.join(format!("ready-{port}.json"));
    let mut server = Command::new(exe)
        .args([
            "rpc-serve",
            "--unsafe-devnet-json-storage",
            "--allow-mempool-submit",
            "--allow-orchard-batch-create",
            "--child-timeout-ms",
            "120000",
            "--unsafe-devnet-file-signer",
            "--data-dir",
        ])
        .arg(dir)
        .arg("--spool-dir")
        .arg(dir.join("spool"))
        .arg("--ready-file")
        .arg(&ready)
        .args([
            "--bind-host",
            "127.0.0.1",
            "--port",
            &port.to_string(),
            "--max-requests",
            &requests.to_string(),
            "--timeout-ms",
            "60000",
        ])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(120);
    while !ready.exists() {
        assert!(
            server.try_wait().unwrap().is_none(),
            "rpc-serve exited before readiness"
        );
        if Instant::now() > deadline {
            let _ = server.kill();
            let _ = server.wait();
            panic!("rpc readiness timed out");
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let result = call(port);
    let _ = server.kill();
    server.wait().unwrap();
    result
}

fn rpc_response(dir: &Path, request: &postfiat_rpc_sdk::RpcRequest) -> serde_json::Value {
    with_rpc_server(dir, 1, |port| {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(120))).unwrap();
        serde_json::to_writer(&mut stream, request).unwrap();
        stream.write_all(b"\n").unwrap();
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    })
}

fn submit_rpc(dir: &Path, request: &postfiat_rpc_sdk::RpcRequest) -> serde_json::Value {
    let response = rpc_response(dir, request);
    assert_eq!(response["ok"], true, "{:?}", response["error"]);
    response["result"].clone()
}

/// Use the actual Halo2 prover and the remote batch builder. A fixed circuit
/// produces a fixed-size proof. Test the wire boundary separately using legal
/// JSON whitespace outside the signed action.
fn funded_shielded_swap(
    store: &NodeStore,
    genesis: &Genesis,
    issuer: &str,
) -> postfiat_privacy_orchard::AssetOrchardSwapAction {
    use postfiat_privacy_orchard::{
        asset_orchard_domain_genesis_hash, build_asset_orchard_swap_action_with_cutover,
        build_asset_orchard_wallet_note, AssetOrchardPricingClaim, AssetTag,
    };
    let domain = asset_orchard_domain_genesis_hash(&genesis_hash(genesis)).unwrap();
    let mut ledger = store.read_ledger().unwrap();
    let assets = ["A666", "PFUSDC"]
        .map(|code| AssetDefinition::new(&genesis.chain_id, issuer, code, 1, 6).unwrap());
    let [base, quote] = assets.each_ref().map(|asset| asset.asset_id.clone());
    ledger.asset_definitions.extend(assets);
    let policy = postfiat_types::NavProofProfile::new(
        issuer,
        postfiat_types::NAV_PROFILE_VERIFIER_PLACEHOLDER,
        "test-finalized-nav",
        100,
        1,
        200,
        0,
        0,
        0,
        0,
        "",
        "",
        "",
        0,
        0,
    )
    .unwrap();
    let mut nav = postfiat_types::NavTrackedAsset::new(
        base.clone(),
        issuer,
        issuer,
        policy.profile_id.clone(),
        "USD",
        issuer,
    )
    .unwrap();
    nav.finalized_epoch = 1;
    nav.circulating_supply = 10;
    nav.nav_per_unit = 2 * postfiat_types::VAULT_BRIDGE_UNIT;
    nav.finalized_reserve_packet_hash = "aa".repeat(48);
    ledger.nav_proof_profiles.push(policy);
    ledger.nav_assets.push(nav);
    store.write_ledger(&ledger).unwrap();
    let note = |asset: &str, value: u64, seed: &str| {
        build_asset_orchard_wallet_note(
            &genesis.chain_id,
            domain,
            genesis.protocol_version,
            asset,
            value,
            &seed.repeat(32),
        )
        .unwrap()
    };
    let notes = [note(&base, 10, "1a"), note(&quote, 20, "1b")];
    let commitments = notes
        .iter()
        .map(|n| n.output_commitment.as_hex().to_owned())
        .collect::<Vec<_>>();
    let mut shielded = store.read_shielded().unwrap();
    let pool = shielded.orchard.get_or_insert_with(|| {
        OrchardPoolState::empty(postfiat_privacy_orchard::ASSET_ORCHARD_POOL_ID_V1.to_string())
    });
    ensure_orchard_root_history_for_apply(pool).unwrap();
    for (asset, value, commitment) in [(&base, 10, &commitments[0]), (&quote, 20, &commitments[1])]
    {
        pool.output_commitments.push(commitment.clone());
        pool.asset_orchard_outputs
            .push(postfiat_types::AssetOrchardEncryptedOutputRecord {
                output_commitment: commitment.clone(),
                encrypted_output: "aa".repeat(16),
            });
        credit_asset_orchard_balance(pool, asset, value).unwrap();
    }
    append_orchard_current_root(pool).unwrap();
    store.write_shielded(&shielded).unwrap();
    let base = AssetTag::derive(&base).unwrap();
    let quote = AssetTag::derive(&quote).unwrap();
    let claim = AssetOrchardPricingClaim {
        nav_epoch: 1,
        reserve_packet_hash: "aa".repeat(48),
        ratio_numerator: 2,
        ratio_denominator: 1,
        mode: "at_nav_with_band".into(),
        band_bps: 0,
        base_asset_tag_lo: base.lo,
        base_asset_tag_hi: base.hi,
        quote_asset_tag_lo: quote.lo,
        quote_asset_tag_hi: quote.hi,
    };
    build_asset_orchard_swap_action_with_cutover(
        &genesis.chain_id,
        domain,
        genesis.protocol_version,
        notes,
        [&"2a".repeat(32), &"2b".repeat(32)],
        &commitments,
        claim,
        false,
    )
    .unwrap()
    .action
}

fn submit_shielded_swap(
    dir: &Path,
    genesis: &Genesis,
    action: &postfiat_privacy_orchard::AssetOrchardSwapAction,
) {
    let mut at_limit = serde_json::to_value(action).unwrap();
    at_limit["proof"] =
        serde_json::json!("00".repeat(postfiat_privacy_orchard::ASSET_ORCHARD_PROOF_MAX_BYTES));
    let boundary =
        postfiat_rpc_sdk::shield_batch_swap_json_request("proof-limit", at_limit.to_string());
    let rejected = rpc_response(dir, &boundary);
    assert_eq!(rejected["ok"], false);
    let error = rejected["error"]["message"].as_str().unwrap();
    assert!(
        error.contains("proof") && !error.contains("exceeds") && !error.contains("too large"),
        "expected proof verification to refuse a full-width invalid proof: {error}"
    );
    let mut json = serde_json::to_string(action).unwrap();
    let action_bytes = json.len();
    let empty = postfiat_rpc_sdk::shield_batch_swap_json_request("shield", &json);
    let remaining = postfiat_rpc_sdk::MAX_PROFILE_COMMITTEE_FRAME_BYTES
        - serde_json::to_vec(&empty).unwrap().len();
    json.extend(std::iter::repeat_n(' ', remaining));
    let request = postfiat_rpc_sdk::shield_batch_swap_json_request("shield", json);
    let bytes = serde_json::to_vec(&request).unwrap().len();
    assert_eq!(bytes, postfiat_rpc_sdk::MAX_PROFILE_COMMITTEE_FRAME_BYTES);
    let batch = submit_rpc(dir, &request);
    let received: serde_json::Value =
        serde_json::from_str(batch["actions"][0]["swap_json"].as_str().unwrap()).unwrap();
    assert_eq!(received, serde_json::to_value(action).unwrap());
    let file = dir.join("funded-shielded.batch.json");
    fs::write(&file, serde_json::to_vec(&batch).unwrap()).unwrap();
    let cert = signed_batch_certificate(
        dir,
        &file,
        "shielded",
        BATCH_KIND_SHIELDED,
        &dir.join(VALIDATOR_KEYS_FILE),
    );
    let receipt = apply_shielded_batch(ApplyBatchOptions {
        data_dir: dir.into(),
        batch_file: file,
        certificate_file: Some(cert),
    })
    .unwrap();
    assert_eq!(receipt.len(), 1);
    assert!(receipt[0].accepted, "{receipt:?}");
    assert!(
        verify_finalized_checkpoint(NodeOptions {
            data_dir: dir.into()
        })
        .unwrap()
        .verified
    );
    eprintln!(
        "committee={} shielded_proof_bytes={} action_bytes={action_bytes} frame_bytes={bytes}",
        genesis.validator_count,
        action.proof.byte_len()
    );
}

fn profile_checkpoint_submission(n: u32) {
    let ids = local_validator_ids(n).unwrap();
    let lane_keys: Vec<_> = ids.iter().map(|_| keygen(ACTIVE).unwrap()).collect();
    let mut genesis = lane_genesis("profile-submission", n);
    let mut committee = FastSwapCommitteeV1 {
        domain: FastSwapCommitteeDomainV1 {
            chain: FastSwapChainDomainV1 {
                chain_id: genesis.chain_id.clone(),
                genesis_hash: FastSwapOpaqueHashV1([0; 48]),
                protocol_version: genesis.protocol_version,
            },
            fastswap_schema_version: FASTSWAP_SCHEMA_VERSION_ML_DSA_87,
            committee_epoch: 1,
            committee_root: FastSwapCommitteeRootV1::ZERO,
            validator_count: n as u16,
            quorum: (2 * n / 3 + 1) as u16,
        },
        validators: ids
            .iter()
            .zip(&lane_keys)
            .map(|(id, k)| FastSwapValidatorV1 {
                validator_id: id.clone(),
                public_key: k.public_key.clone(),
            })
            .collect(),
    };
    committee.domain.committee_root = committee.computed_root().unwrap();
    let lane = &mut genesis.external_lanes.as_mut().unwrap()[0];
    lane.policy.committee_epoch = 1;
    lane.policy.committee_root = format!("0x{}", bytes_to_hex(&committee.domain.committee_root.0));
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    let (council, members) = registrations::register(&mut genesis).unwrap();
    let hash = genesis_hash(&genesis);
    let domain = Domain {
        chain_hash: ChainHash::Sha3_384,
        chain_id: genesis.chain_id.clone(),
        genesis: hex_to_bytes(&hash).unwrap().try_into().unwrap(),
        protocol_version: genesis.protocol_version,
    };
    committee.domain.chain.genesis_hash = FastSwapOpaqueHashV1(domain.genesis);
    let parent = unique_test_dir("fallback-submission");
    fs::create_dir_all(&parent).unwrap();
    let dir = parent.join("node");
    let root = RootBackup::generate(&domain).unwrap();
    let public = parent.join("public.json");
    let public_account = serde_json::json!({
        "address": root.address.to_string(),
        "public_key_hex": bytes_to_hex(&root.public_key(&domain).unwrap()),
    });
    fs::write(&public, serde_json::to_vec(&public_account).unwrap()).unwrap();
    init_with_genesis_and_faucet(
        dir.clone(),
        "validator-0".into(),
        genesis.clone(),
        GenesisFaucetKeyTarget::PublicAccountFile(public),
    )
    .unwrap();
    let store = NodeStore::new(&dir);
    // The fixture starts with the lane committee in the replicated ledger.
    let mut ledger = store.read_ledger().unwrap();
    ledger.fastswap_committees.push(committee.clone());
    store.write_ledger(&ledger).unwrap();
    let shielded_swap = funded_shielded_swap(&store, &genesis, &root.address.to_string());
    let keys = dir.join(VALIDATOR_KEYS_FILE);
    let install = |fallback: bool| {
        let records = ids
            .iter()
            .zip(&members)
            .map(|(id, (active, emergency, _))| {
                let key = if fallback { emergency } else { active };
                ValidatorKeyRecord {
                    node_id: id.clone(),
                    algorithm_id: key.scheme.algorithm_id().into(),
                    public_key_hex: bytes_to_hex(&key.public_key),
                    private_key_hex: bytes_to_hex(&key.private_key),
                }
            })
            .collect();
        write_validator_key_file(
            &keys,
            &ValidatorKeyFile {
                validators: records,
            },
        )
        .unwrap();
    };
    install(false);
    let profile = genesis.validator_profile.as_ref().unwrap();
    let epoch = profile.epoch_at(&[], 1).unwrap();
    let mut retire = ValidatorChange {
        nonce: 1,
        first_effective: 2,
        previous_roster: bytes_to_hex(&epoch.digest(domain.chain_hash).unwrap()),
        change: Change::Retire {
            readiness_digest: bytes_to_hex(
                &roster_digest(domain.chain_hash, EMERGENCY, &epoch.members).unwrap(),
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
            &sign(
                EMERGENCY,
                &council.private_key,
                GOVERNANCE_CONTEXT,
                &retire.approval_message(&hash, "council-0").unwrap(),
            )
            .unwrap(),
        ),
    });
    let mut governance = GovernanceActionBatch::new("", vec![]);
    governance.validator_change = Some(retire);
    governance.batch_id = validator_change_batch_id(&genesis, &governance).unwrap();
    let file = dir.join("retire.json");
    fs::write(&file, serde_json::to_vec(&governance).unwrap()).unwrap();
    let cert = signed_batch_certificate(&dir, &file, "retire", BATCH_KIND_GOVERNANCE, &keys);
    assert!(
        apply_governance_batch(ApplyBatchOptions {
            data_dir: dir.clone(),
            batch_file: file,
            certificate_file: Some(cert)
        })
        .unwrap()[0]
            .accepted
    );
    install(true);
    let include = |label: &str| {
        let batch = dir.join(format!("{label}.batch.json"));
        create_mempool_batch(MempoolBatchOptions {
            data_dir: dir.clone(),
            batch_file: batch.clone(),
            max_transactions: 1,
        })
        .unwrap();
        let cert = signed_batch_certificate(&dir, &batch, label, BATCH_KIND_TRANSPARENT, &keys);
        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: dir.clone(),
            batch_file: batch,
            certificate_file: Some(cert),
        })
        .unwrap();
        assert_eq!(receipts.len(), 1);
        assert!(receipts[0].accepted, "{receipts:?}");
    };
    let everyday = EverydayBackup::generate().unwrap();
    let control = sign_control(
        &root,
        &domain,
        Operation::Appoint(everyday.consent(&domain, root.address, 0).unwrap()),
        1,
        0,
        1500,
    )
    .unwrap();
    let admit = |tx: Vec<u8>| {
        let request = postfiat_rpc_sdk::mempool_submit_signed_asset_transaction_json_request(
            "submit",
            String::from_utf8(tx).unwrap(),
        );
        let result = submit_rpc(&dir, &request);
        assert!(result["tx_id"].as_str().is_some_and(|id| !id.is_empty()));
    };
    admit(control);
    include("appoint");
    for (nonce, k) in [(1, usize::from(committee.domain.quorum)), (2, n as usize)] {
        let recipient = root.address.to_string();
        let amount = 100_000;
        let mut proof = unsigned_lock_proof(&genesis, &recipient, &committee, nonce, amount);
        let certificate = &mut proof.checkpoint_certificate;
        for (id, key) in ids.iter().zip(&lane_keys).take(k) {
            let mut vote = EthereumCheckpointVoteV1 {
                validator_id: id.clone(),
                signature: vec![],
            };
            vote.signature = sign(
                ACTIVE,
                &key.private_key,
                ETHEREUM_CHECKPOINT_VOTE_CONTEXT_V1,
                &vote.signing_bytes(&certificate.checkpoint).unwrap(),
            )
            .unwrap();
            certificate.votes.push(vote);
        }
        let operation =
            AssetTransactionOperation::ExternalLaneReleaseV1(ExternalLaneReleaseOperationV1 {
                submitter: recipient.clone(),
                lane_id: "base-erc20".into(),
                source_chain_id: 8453,
                lock_contract_address: genesis.external_lanes()[0]
                    .policy
                    .lock_contract_address
                    .clone(),
                lock_nonce: nonce,
                amount_atoms: amount,
                recipient: recipient.clone(),
                proof,
            });
        let quote = submit_rpc(
            &dir,
            &postfiat_rpc_sdk::asset_fee_quote_request(
                "quote",
                &recipient,
                serde_json::to_string(&operation).unwrap(),
                None,
            ),
        );
        let unsigned = UnsignedAssetTransaction {
            everyday_intent: None,
            root_business: None,
            chain_id: genesis.chain_id.clone(),
            genesis_hash: hash.clone(),
            protocol_version: genesis.protocol_version,
            address_namespace: postfiat_types::ADDRESS_NAMESPACE.into(),
            transaction_kind: operation.transaction_kind().into(),
            signature_algorithm_id: ACTIVE.algorithm_id().into(),
            source: recipient,
            fee: quote["minimum_fee"].as_u64().unwrap(),
            sequence: quote["sequence"].as_u64().unwrap(),
            operation,
        };
        let signed = sign_everyday_transaction(
            &everyday,
            1,
            "asset",
            &serde_json::to_vec(&unsigned).unwrap(),
        )
        .unwrap();
        eprintln!("committee={n} votes={k} signed_bytes={}", signed.len());
        admit(signed);
        include(&format!("release-{nonce}"));
        assert_eq!(
            store.read_ledger().unwrap().external_lanes[0].released_atoms,
            amount * nonce
        );
        assert!(
            verify_finalized_checkpoint(NodeOptions {
                data_dir: dir.clone()
            })
            .unwrap()
            .verified
        );
    }
    submit_shielded_swap(&dir, &genesis, &shielded_swap);
    fs::remove_dir_all(parent).unwrap();
}

#[test]
#[ignore = "starts rpc-serve from POSTFIAT_PROFILE_TEST_NODE and proves a Halo2 swap"]
fn fallback_checkpoint_submissions_16() {
    profile_checkpoint_submission(16);
}

#[test]
#[ignore = "starts rpc-serve from POSTFIAT_PROFILE_TEST_NODE and proves a Halo2 swap"]
fn fallback_checkpoint_submissions_35() {
    profile_checkpoint_submission(35);
}

#[test]
#[ignore = "starts rpc-serve and rpc-catch-up from POSTFIAT_PROFILE_TEST_NODE"]
fn certified_membership_changes_verify_and_catch_up() {
    use postfiat_crypto_provider::signature::SignatureKeyPair;

    let root = unique_test_dir("profile-membership-catch-up");
    fs::create_dir_all(&root).unwrap();
    let source = root.join("source");
    let follower = root.join("validator-6");
    let mut genesis = Genesis::new_with_validator_count("profile-membership", 6);
    genesis.heartbeat_block_activation_height = Some(1);
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    let (council, members) = registrations::register(&mut genesis).unwrap();
    let faucet = root.join("faucet-public.json");
    let faucet_key = keygen(postfiat_types::root_accounts::ROOT).unwrap();
    let account = serde_json::json!({"public_key_hex": bytes_to_hex(&faucet_key.public_key)});
    fs::write(&faucet, serde_json::to_vec(&account).unwrap()).unwrap();
    for (dir, id) in [(&source, "validator-0"), (&follower, "validator-6")] {
        init_with_genesis_and_faucet(
            dir.clone(),
            id.into(),
            genesis.clone(),
            GenesisFaucetKeyTarget::PublicAccountFile(faucet.clone()),
        )
        .unwrap();
    }
    let options = |dir: &Path| NodeOptions {
        data_dir: dir.to_owned(),
    };
    let before = status(options(&follower)).unwrap();
    assert_eq!(
        (
            before.node_id.as_str(),
            before.block_height,
            before.validator_count
        ),
        ("validator-6", 0, 6)
    );

    let domain = postfiat_mempool_dag::MempoolBatchDomain {
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        root_accounts: true,
        account_verification_units: genesis.account_verification_units,
    };
    let joining = (
        keygen(ACTIVE).unwrap(),
        keygen(EMERGENCY).unwrap(),
        keygen(EMERGENCY).unwrap(),
    );
    let binding = ValidatorBinding {
        validator_id: "validator-6".into(),
        vote_key: bytes_to_hex(&joining.0.public_key),
        emergency_key: bytes_to_hex(&joining.1.public_key),
        link_key: bytes_to_hex(&joining.2.public_key),
    };
    let sign_hex = |key: &SignatureKeyPair, context: &[u8], msg: &[u8]| {
        bytes_to_hex(&sign(key.scheme, &key.private_key, context, msg).unwrap())
    };
    let store = NodeStore::new(&source);
    let key_file = source.join(VALIDATOR_KEYS_FILE);
    let batch_file = source.join("membership-batch.json");
    for height in 1..=6 {
        let governance = store.read_governance().unwrap();
        let epoch = genesis
            .validator_profile
            .as_ref()
            .unwrap()
            .epoch_at(&governance.validator_changes, height)
            .unwrap();
        let keys = epoch
            .members
            .iter()
            .map(|member| {
                let key = members
                    .iter()
                    .map(|keys| &keys.0)
                    .chain([&joining.0])
                    .find(|key| bytes_to_hex(&key.public_key) == member.vote_key)
                    .unwrap();
                ValidatorKeyRecord {
                    node_id: member.validator_id.clone(),
                    algorithm_id: ACTIVE.algorithm_id().into(),
                    public_key_hex: member.vote_key.clone(),
                    private_key_hex: bytes_to_hex(&key.private_key),
                }
            })
            .collect();
        write_validator_key_file(&key_file, &ValidatorKeyFile { validators: keys }).unwrap();

        let change = match height {
            3 => Some(Change::Admit {
                binding: Box::new(binding.clone()),
                vote_proof: None,
                emergency_proof: String::new(),
                link_proof: String::new(),
            }),
            4 => Some(Change::Remove {
                validator_id: "validator-5".into(),
            }),
            5 => Some(Change::Remove {
                validator_id: "validator-4".into(),
            }),
            _ => None,
        };
        let kind = if let Some(change) = change {
            let mut change = ValidatorChange {
                nonce: height - 2,
                first_effective: height + 1,
                previous_roster: bytes_to_hex(&epoch.digest(ChainHash::Sha3_384).unwrap()),
                change,
                replacement_proof: None,
                fallback_approval: None,
                governance: vec![],
            };
            let body = change.signing_body(&domain.genesis_hash).unwrap();
            if let Change::Admit {
                vote_proof,
                emergency_proof,
                link_proof,
                ..
            } = &mut change.change
            {
                let proof = |key, slot| {
                    sign_hex(
                        key,
                        REGISTRATION_CONTEXT,
                        &[body.as_slice(), &[slot]].concat(),
                    )
                };
                *vote_proof = Some(proof(&joining.0, 0));
                *emergency_proof = proof(&joining.1, 2);
                *link_proof = proof(&joining.2, 3);
            }
            change.governance.push(Approval {
                position: 0,
                signature: sign_hex(
                    &council,
                    GOVERNANCE_CONTEXT,
                    &change
                        .approval_message(&domain.genesis_hash, "council-0")
                        .unwrap(),
                ),
            });
            let mut batch = GovernanceActionBatch::new("", vec![]);
            batch.validator_change = Some(change);
            batch.batch_id = validator_change_batch_id(&genesis, &batch).unwrap();
            fs::write(&batch_file, serde_json::to_vec(&batch).unwrap()).unwrap();
            BATCH_KIND_GOVERNANCE
        } else {
            let heartbeat = postfiat_mempool_dag::build_heartbeat_batch(&domain, height)
                .unwrap()
                .batch;
            fs::write(&batch_file, serde_json::to_vec(&heartbeat).unwrap()).unwrap();
            BATCH_KIND_TRANSPARENT
        };
        let cert = signed_batch_certificate(&source, &batch_file, "membership", kind, &key_file);
        let apply = ApplyBatchOptions {
            data_dir: source.clone(),
            batch_file: batch_file.clone(),
            certificate_file: Some(cert),
        };
        if kind == BATCH_KIND_GOVERNANCE {
            assert!(apply_governance_batch(apply).unwrap()[0].accepted);
        } else {
            apply_batch(apply).unwrap();
        }
        let tip = status(options(&source)).unwrap();
        assert_eq!(
            (tip.block_height, tip.validator_count),
            (height, [6, 6, 6, 7, 6, 5][height as usize - 1])
        );
        assert!(verify_governance(options(&source)).unwrap().verified);
        assert!(verify_state(options(&source)).unwrap().verified);
        if height == 4 {
            let out = with_rpc_server(&source, 6, |port| {
                std::process::Command::new(std::env::var_os("POSTFIAT_PROFILE_TEST_NODE").unwrap())
                    .args(["rpc-catch-up", "--data-dir"])
                    .arg(&follower)
                    .args([
                        "--source-host",
                        "127.0.0.1",
                        "--source-rpc-port",
                        &port.to_string(),
                    ])
                    .output()
                    .unwrap()
            });
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let result: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(result["applied_count"], 4);
            assert_eq!(result["verification"]["verified"], true);
            let caught_up = status(options(&follower)).unwrap();
            assert_eq!((caught_up.block_height, caught_up.validator_count), (4, 7));
            assert_eq!(caught_up.block_tip_hash, tip.block_tip_hash);
            assert_eq!(caught_up.state_root, tip.state_root);
        }
    }
    let mut corrupt = store.read_governance().unwrap();
    let assert_invalid_roster = |state: &GovernanceState| {
        store.write_governance(state).unwrap();
        assert!(verify_governance(options(&source)).is_err());
        assert!(verify_state(options(&source)).is_err());
    };
    corrupt.active_validators = local_validator_ids(5).unwrap();
    assert_invalid_roster(&corrupt);
    corrupt.active_validators = local_validator_ids(6).unwrap();
    corrupt.active_validator_count = 6;
    assert_invalid_roster(&corrupt);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn profile_proposer_after_a_removal_is_never_the_removed_validator() {
    let root = unique_test_dir("profile-removed-proposer");
    let dir = root.join("validator-0");
    let mut genesis = Genesis::new_with_validator_count("profile-removed-proposer", 4);
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    registrations::register(&mut genesis).unwrap();
    fs::create_dir_all(&root).unwrap();
    let faucet = root.join("faucet-public.json");
    let faucet_key = keygen(postfiat_types::root_accounts::ROOT).unwrap();
    let account = serde_json::json!({"public_key_hex": bytes_to_hex(&faucet_key.public_key)});
    fs::write(&faucet, serde_json::to_vec(&account).unwrap()).unwrap();
    init_with_genesis_and_faucet(
        dir.clone(),
        "validator-0".into(),
        genesis.clone(),
        GenesisFaucetKeyTarget::PublicAccountFile(faucet),
    )
    .unwrap();
    // validator-2 leaves the roster from height 3. The journal row is what a
    // committed removal leaves; the proposer reads only the roster it yields.
    let store = NodeStore::new(&dir);
    let mut governance = store.read_governance().unwrap();
    let before = genesis
        .validator_profile
        .as_ref()
        .unwrap()
        .epoch_at(&[], 2)
        .unwrap();
    governance.validator_changes.push(ValidatorChange {
        nonce: 1,
        first_effective: 3,
        previous_roster: bytes_to_hex(&before.digest(ChainHash::Sha3_384).unwrap()),
        change: Change::Remove {
            validator_id: "validator-2".into(),
        },
        replacement_proof: None,
        fallback_approval: None,
        governance: vec![],
    });
    store.write_governance(&governance).unwrap();
    let local = status(NodeOptions {
        data_dir: dir.clone(),
    })
    .unwrap();
    let proposer = |block_height, view| {
        block_proposer_for_status(
            BlockProposerOptions {
                data_dir: dir.clone(),
                block_height,
                view,
            },
            local.clone(),
        )
        .unwrap()
        .proposer
    };
    assert!(
        (0..4).any(|view| proposer(2, view) == "validator-2"),
        "validator-2 proposes before its removal"
    );
    for height in 3..=10 {
        for view in 0..8 {
            assert_ne!(
                proposer(height, view),
                "validator-2",
                "height {height} view {view}"
            );
        }
    }
    fs::remove_dir_all(root).unwrap();
}
