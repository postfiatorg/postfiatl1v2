use super::*;

fn signed_owned_order(
    owner: &postfiat_crypto_provider::MlDsa65KeyPair,
    owner_pubkey_hex: &str,
    order: postfiat_types::OwnedTransferOrder,
) -> postfiat_types::SignedOwnedTransferOrder {
    let signing_bytes = postfiat_execution::owned_transfer_signing_bytes(&order);
    let signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
        &owner.private_key,
        &signing_bytes,
        postfiat_execution::OWNED_TRANSFER_CONTEXT,
    )
    .expect("owner sign");
    postfiat_types::SignedOwnedTransferOrder {
        order,
        owner_pubkey_hex: owner_pubkey_hex.to_string(),
        owner_signature_hex: postfiat_crypto_provider::bytes_to_hex(&signature),
    }
}

fn owned_sign_fixture(label: &str) -> (PathBuf, postfiat_crypto_provider::MlDsa65KeyPair, String) {
    let data_dir = unique_test_dir(label);
    std::fs::create_dir_all(&data_dir).expect("create fixture");
    let owner = postfiat_crypto_provider::ml_dsa_65_keygen().expect("owner keygen");
    let owner_pubkey_hex = postfiat_crypto_provider::bytes_to_hex(&owner.public_key);
    let validator = postfiat_crypto_provider::ml_dsa_65_keygen().expect("validator keygen");
    let validator_keys = serde_json::json!({
        "validators": [{
            "node_id": "validator-0",
            "public_key_hex": postfiat_crypto_provider::bytes_to_hex(&validator.public_key),
            "private_key_hex": postfiat_crypto_provider::bytes_to_hex(&validator.private_key),
        }]
    });
    atomic_write(
        data_dir.join("validator_keys.json"),
        format!(
            "{}\n",
            serde_json::to_string_pretty(&validator_keys).expect("keys json")
        ),
    )
    .expect("write validator keys");
    atomic_write(
        data_dir.join("validator_registry.json"),
        b"{\"validators\":[\"validator-0\"]}\n",
    )
    .expect("write registry");
    NodeStore::new(&data_dir)
        .write_genesis(&postfiat_types::Genesis::new_with_validator_count(
            "postfiat-fastpay-payment-safety",
            1,
        ))
        .expect("write genesis");

    let mut ledger = postfiat_types::LedgerState::empty();
    ledger.owned_objects.push(postfiat_types::OwnedObject {
        owner_address: None,
        id: "object-0".to_string(),
        version: 7,
        owner_pubkey_hex: owner_pubkey_hex.clone(),
        value: 100,
        asset: "PFT".to_string(),
    });
    NodeStore::new(&data_dir)
        .write_ledger(&ledger)
        .expect("write ledger");
    (data_dir, owner, owner_pubkey_hex)
}

fn transfer_order(
    data_dir: &std::path::Path,
    recipient: &str,
    nonce: u64,
) -> postfiat_types::OwnedTransferOrder {
    postfiat_types::OwnedTransferOrder {
        domain: owned_certificate_domain(data_dir).expect("owned certificate domain"),
        inputs: vec![postfiat_types::OwnedObjectRef {
            id: "object-0".to_string(),
            version: 7,
        }],
        outputs: vec![postfiat_types::OwnedOutputSpec {
            owner_pubkey_hex: recipient.to_string(),
            value: 99,
            asset: "PFT".to_string(),
        }],
        fee: 1,
        nonce,
        memos: Vec::new(),
    }
}

pub(super) fn commit_fastlane_primary_for_test(
    data_dir: &Path,
    label: &str,
    transaction: postfiat_types::FastLanePrimaryTransactionV1,
) -> Receipt {
    admit_fastlane_primary_to_mempool(data_dir, transaction)
        .unwrap_or_else(|error| panic!("admit {label}: {error}"));
    let batch_file = data_dir.join(format!("{label}.batch.json"));
    create_mempool_batch(MempoolBatchOptions {
        data_dir: data_dir.to_path_buf(),
        batch_file: batch_file.clone(),
        max_transactions: 1,
    })
    .unwrap_or_else(|error| panic!("build {label} batch: {error}"));
    let certificate_file = NodeStore::new(data_dir)
        .read_genesis()
        .unwrap()
        .validator_profile
        .is_some()
        .then(|| {
            super::genesis_external_lane_tests::release_path::signed_batch_certificate(
                data_dir,
                &batch_file,
                label,
                BATCH_KIND_TRANSPARENT,
                &data_dir.join(VALIDATOR_KEYS_FILE),
            )
        });
    let mut receipts = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.to_path_buf(),
        batch_file,
        certificate_file,
    })
    .unwrap_or_else(|error| panic!("apply {label}: {error}"));
    assert_eq!(receipts.len(), 1, "{label} receipt count");
    receipts.remove(0)
}

pub(super) fn copy_fastpay_node_dir(source: &Path, destination: &Path) {
    std::fs::create_dir_all(destination).expect("create copied FastPay node");
    for entry in std::fs::read_dir(source).expect("read FastPay source node") {
        let entry = entry.expect("read FastPay source entry");
        let target = destination.join(entry.file_name());
        if entry
            .file_type()
            .expect("FastPay source entry type")
            .is_dir()
        {
            copy_fastpay_node_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("copy FastPay node file");
        }
    }
}

pub(super) fn rewrite_fastpay_node_id(data_dir: &Path, node_id: &str) {
    let store = NodeStore::new(data_dir);
    let mut state = store.read_node_state().expect("read copied node state");
    state.node_id = node_id.to_string();
    store
        .write_node_state(&state)
        .expect("write copied node identity");
}

// Budget for the signed deposit and for a one-input certificate with up
// to six votes. Fund chained transfers before signing their first order.
const DEPOSIT_FEE: u64 = 64;
pub(super) const CERT_FEE: u64 = 300;
pub(super) const ACTIVE_INPUT: u64 = 2_000;

pub(super) fn signed_owned_deposit_for_test(
    genesis: &postfiat_types::Genesis,
    source: &DevKeyFile,
    destination_owner_pubkey: Vec<u8>,
    sequence: u64,
    amount_atoms: u64,
    nonce: [u8; 32],
) -> postfiat_types::FastLanePrimaryTransactionV1 {
    let deposit = postfiat_types::OwnedDepositV1 {
        everyday_intent: None,
        domain: postfiat_types::FastSwapChainDomainV1 {
            chain_id: genesis.chain_id.clone(),
            genesis_hash: postfiat_types::FastSwapOpaqueHashV1(
                postfiat_crypto_provider::hex_to_bytes(&genesis_hash(genesis))
                    .expect("genesis hash bytes")
                    .try_into()
                    .expect("genesis hash width"),
            ),
            protocol_version: genesis.protocol_version,
        },
        source_address: source.address.clone(),
        source_pubkey: postfiat_crypto_provider::hex_to_bytes(&source.public_key_hex)
            .expect("source public key"),
        sequence,
        fee_pft: DEPOSIT_FEE,
        destination_owner_pubkey,
        asset: "PFT".to_string(),
        amount_atoms,
        valid_through_height: 20,
        nonce,
    };
    let signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
        &postfiat_crypto_provider::hex_to_bytes(&source.private_key_hex)
            .expect("source private key"),
        &deposit
            .signing_bytes()
            .expect("owned deposit signing bytes"),
        postfiat_types::OWNED_DEPOSIT_CONTEXT_V1,
    )
    .expect("sign owned deposit");
    postfiat_types::FastLanePrimaryTransactionV1 {
        operation: postfiat_types::FastLanePrimaryOperationV1::OwnedDeposit {
            signed: postfiat_types::SignedOwnedDepositV1 {
                deposit,
                algorithm_id: postfiat_types::FASTSWAP_ML_DSA_65.to_string(),
                signature,
            },
        },
    }
}

#[test]
fn unsigned_wrap_owned_rejects_every_asset_without_mutation() {
    let data_dir = unique_test_dir("postfiat-wrap-owned-native-only");
    std::fs::create_dir_all(&data_dir).expect("create fixture");
    atomic_write(
        data_dir.join("validator_registry.json"),
        b"{\"validators\":[\"validator-0\"]}\n",
    )
    .expect("write registry");
    let mut ledger = postfiat_types::LedgerState::empty();
    ledger.accounts.push(postfiat_types::Account {
        root_authority: None,
        address: "pf-alice".to_string(),
        balance: 100,
        sequence: 0,
        public_key_hex: None,
        flags: 0,
    });
    NodeStore::new(&data_dir)
        .write_ledger(&ledger)
        .expect("write ledger");
    let object_id = "ab".repeat(32);

    for asset in ["PFT", "pfUSDC", "a651", "pft"] {
        let error = wrap_owned(
            NodeOptions {
                data_dir: data_dir.clone(),
            },
            "pf-alice",
            "alicepk",
            50,
            asset,
            Some(&object_id),
        )
        .expect_err("unsigned wrap must fail closed");
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(error
            .to_string()
            .contains("signed FastLane primary deposit"));
    }
    let untouched = NodeStore::new(&data_dir)
        .read_ledger()
        .expect("read ledger");
    assert_eq!(untouched.account("pf-alice").map(|a| a.balance), Some(100));
    assert!(untouched.owned_objects.is_empty());

    let _ = std::fs::remove_dir_all(data_dir);
}

#[test]
fn concurrent_unsigned_wrap_requests_all_reject_without_mutation() {
    let data_dir = unique_test_dir("postfiat-wrap-owned-concurrent-rejection");
    std::fs::create_dir_all(&data_dir).expect("create fixture");
    let mut ledger = postfiat_types::LedgerState::empty();
    ledger.accounts.push(postfiat_types::Account {
        root_authority: None,
        address: "pf-alice".to_string(),
        balance: 1_000,
        sequence: 0,
        public_key_hex: None,
        flags: 0,
    });
    NodeStore::new(&data_dir)
        .write_ledger(&ledger)
        .expect("write ledger");
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
    let workers = (0..8)
        .map(|worker| {
            let data_dir = data_dir.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                wrap_owned(
                    NodeOptions { data_dir },
                    "pf-alice",
                    "attacker-owner",
                    100,
                    "PFT",
                    Some(&format!("{:064x}", worker)),
                )
            })
        })
        .collect::<Vec<_>>();
    for worker in workers {
        let error = worker
            .join()
            .expect("wrap worker")
            .expect_err("unsigned wrap must reject under concurrency");
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    }
    assert_eq!(
        NodeStore::new(&data_dir)
            .read_ledger()
            .expect("ledger after"),
        ledger
    );

    let _ = std::fs::remove_dir_all(data_dir);
}

#[test]
fn certified_owned_unwrap_cannot_convert_issued_asset_to_native_balance() {
    let data_dir = unique_test_dir("postfiat-owned-unwrap-asset-binding");
    std::fs::create_dir_all(&data_dir).expect("create fixture");
    let owner = postfiat_crypto_provider::ml_dsa_65_keygen().expect("owner keygen");
    let owner_pubkey_hex = postfiat_crypto_provider::bytes_to_hex(&owner.public_key);
    let validator = postfiat_crypto_provider::ml_dsa_65_keygen().expect("validator keygen");
    let validator_pubkey_hex = postfiat_crypto_provider::bytes_to_hex(&validator.public_key);
    let registry = ValidatorRegistry {
        validators: vec![ValidatorRegistryRecord {
            node_id: "validator-0".to_string(),
            algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
            public_key_hex: validator_pubkey_hex.clone(),
        }],
    };
    write_validator_registry_file(&data_dir.join("validator_registry.json"), &registry)
        .expect("write registry");
    atomic_write(
        data_dir.join("validator_keys.json"),
        format!(
            "{}\n",
            serde_json::to_string_pretty(&serde_json::json!({
                "validators": [{
                    "node_id": "validator-0",
                    "algorithm_id": ML_DSA_65_ALGORITHM,
                    "public_key_hex": validator_pubkey_hex,
                    "private_key_hex": postfiat_crypto_provider::bytes_to_hex(
                        &validator.private_key,
                    ),
                }]
            }))
            .expect("key json")
        ),
    )
    .expect("write validator key");
    let store = NodeStore::new(&data_dir);
    let genesis =
        postfiat_types::Genesis::new_with_validator_count("postfiat-owned-unwrap-asset-binding", 1);
    store.write_genesis(&genesis).expect("write genesis");
    store
        .write_governance(&postfiat_types::GovernanceState::new(1))
        .expect("write governance");
    store
        .write_chain_tip(&postfiat_types::ChainTipState {
            schema: CHAIN_TIP_SCHEMA.to_string(),
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash(&genesis),
            protocol_version: genesis.protocol_version,
            height: 0,
            block_hash: genesis_hash(&genesis),
            state_root: genesis_hash(&genesis),
            ordered_batch_count: 0,
            receipt_count: 0,
            history_base_height: 0,
        })
        .expect("write tip");
    let mut ledger = postfiat_types::LedgerState::empty();
    ledger.owned_objects.push(postfiat_types::OwnedObject {
        owner_address: None,
        id: "issued-object".to_string(),
        version: 1,
        owner_pubkey_hex: owner_pubkey_hex.clone(),
        value: 25,
        asset: "pfUSDC".to_string(),
    });
    store.write_ledger(&ledger).expect("write ledger");

    let order = postfiat_types::OwnedUnwrapOrder {
        domain: owned_certificate_domain(&data_dir).expect("certificate domain"),
        inputs: vec![postfiat_types::OwnedObjectRef {
            id: "issued-object".to_string(),
            version: 1,
        }],
        to_address: "pf-recipient".to_string(),
        amount: 25,
        asset: "pfUSDC".to_string(),
        fee: 0,
        nonce: 1,
        memos: Vec::new(),
    };
    let signing_bytes = postfiat_execution::owned_unwrap_signing_bytes(&order);
    let owner_signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
        &owner.private_key,
        &signing_bytes,
        postfiat_execution::OWNED_UNWRAP_CONTEXT,
    )
    .expect("owner sign");
    let validator_signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
        &validator.private_key,
        &signing_bytes,
        postfiat_execution::OWNED_UNWRAP_CONTEXT,
    )
    .expect("validator sign");
    let certificate = postfiat_types::OwnedUnwrapCertificate {
        order,
        owner_pubkey_hex,
        owner_signature_hex: postfiat_crypto_provider::bytes_to_hex(&owner_signature),
        votes: vec![postfiat_types::OwnedUnwrapVote {
            validator_id: "validator-0".to_string(),
            signature_hex: postfiat_crypto_provider::bytes_to_hex(&validator_signature),
        }],
    };
    let before = store.read_ledger().expect("ledger before");
    let error = owned_unwrap_apply_report(
        NodeOptions {
            data_dir: data_dir.clone(),
        },
        &serde_json::to_string(&certificate).expect("certificate json"),
    )
    .expect_err("issued owned value must not credit the native account lane");
    assert!(error.to_string().contains("UnsupportedAsset"));
    assert_eq!(store.read_ledger().expect("ledger after"), before);

    let _ = std::fs::remove_dir_all(data_dir);
}

#[test]
fn signed_account_deposit_enters_fastpay_through_ordered_batch_and_replays() {
    let data_dir = unique_test_dir("postfiat-signed-owned-deposit-consensus-boundary");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-owned-deposit-boundary".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("init");
    let store = NodeStore::new(&data_dir);
    let genesis = store.read_genesis().expect("genesis");
    let source = read_transfer_key_file(&data_dir, None).expect("faucet key");
    let source_pubkey =
        postfiat_crypto_provider::hex_to_bytes(&source.public_key_hex).expect("source public key");
    let source_private_key = postfiat_crypto_provider::hex_to_bytes(&source.private_key_hex)
        .expect("source private key");
    let genesis_hash_bytes: [u8; 48] =
        postfiat_crypto_provider::hex_to_bytes(&genesis_hash(&genesis))
            .expect("genesis hash hex")
            .try_into()
            .expect("genesis hash length");
    let before = store.read_ledger().expect("ledger before");
    let before_balance = before
        .account(&source.address)
        .expect("source account")
        .balance;
    let deposit = postfiat_types::OwnedDepositV1 {
        everyday_intent: None,
        domain: postfiat_types::FastSwapChainDomainV1 {
            chain_id: genesis.chain_id.clone(),
            genesis_hash: postfiat_types::FastSwapOpaqueHashV1(genesis_hash_bytes),
            protocol_version: genesis.protocol_version,
        },
        source_address: source.address.clone(),
        source_pubkey: source_pubkey.clone(),
        sequence: 1,
        fee_pft: DEPOSIT_FEE,
        destination_owner_pubkey: source_pubkey,
        asset: "PFT".to_string(),
        amount_atoms: 40,
        valid_through_height: 10,
        nonce: [71; 32],
    };
    let signed = postfiat_types::SignedOwnedDepositV1 {
        signature: postfiat_crypto_provider::ml_dsa_65_sign_with_context(
            &source_private_key,
            &deposit.signing_bytes().expect("deposit signing bytes"),
            postfiat_types::OWNED_DEPOSIT_CONTEXT_V1,
        )
        .expect("sign deposit"),
        algorithm_id: postfiat_types::FASTSWAP_ML_DSA_65.to_string(),
        deposit,
    };
    let transaction = postfiat_types::FastLanePrimaryTransactionV1 {
        operation: postfiat_types::FastLanePrimaryOperationV1::OwnedDeposit { signed },
    };
    let entry = admit_fastlane_primary_to_mempool(&data_dir, transaction.clone())
        .expect("admit signed deposit");
    assert_eq!(
        mempool_state(NodeOptions {
            data_dir: data_dir.clone()
        })
        .expect("mempool")
        .pending_fastlane_primary
        .len(),
        1
    );

    let batch_file = data_dir.join("owned-deposit.batch.json");
    let batch = create_mempool_batch(MempoolBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: batch_file.clone(),
        max_transactions: 1,
    })
    .expect("create ordered batch");
    assert_eq!(batch.fastlane_primary_transactions, vec![transaction]);
    let receipts = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file,
        certificate_file: None,
    })
    .expect("apply ordered batch");
    assert_eq!(receipts.len(), 1);
    assert!(receipts[0].accepted);
    assert_eq!(receipts[0].tx_id, entry.tx_id);
    assert_eq!(receipts[0].code, "owned_deposit_applied");
    assert_eq!(receipts[0].fee_burned, DEPOSIT_FEE);

    // Reproduce a non-proposer that admitted the same transaction before
    // learning the certified block from the actual proposer.
    store
        .append_mempool_fastlane_primary_entry(entry.clone())
        .expect("seed non-proposer stale entry");
    assert_eq!(
        mempool_state(NodeOptions {
            data_dir: data_dir.clone()
        })
        .expect("stale mempool")
        .pending_fastlane_primary
        .len(),
        1
    );
    assert_eq!(
        reconcile_terminal_mempool_entries(&data_dir).expect("reconcile terminal mempool"),
        1
    );
    assert!(mempool_state(NodeOptions {
        data_dir: data_dir.clone()
    })
    .expect("reconciled mempool")
    .pending_fastlane_primary
    .is_empty());

    let after = store.read_ledger().expect("ledger after");
    let account = after
        .account(&source.address)
        .expect("source account after");
    assert_eq!(account.balance, before_balance - 40 - DEPOSIT_FEE);
    assert_eq!(account.sequence, 1);
    assert_eq!(after.owned_objects.len(), 1);
    assert_eq!(after.owned_objects[0].value, 40);
    assert_eq!(
        account.balance + after.owned_objects[0].value + DEPOSIT_FEE,
        before_balance
    );
    let replay = verify_blocks(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("replay verification");
    assert!(replay.verified);
    assert_eq!(replay.block_count, 1);

    let after_success = after.clone();
    let duplicate = admit_fastlane_primary_to_mempool(
        &data_dir,
        batch.fastlane_primary_transactions[0].clone(),
    )
    .expect_err("sequence replay must reject at admission");
    assert_eq!(duplicate.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(
        store.read_ledger().expect("ledger after duplicate"),
        after_success
    );
    assert!(mempool_state(NodeOptions {
        data_dir: data_dir.clone()
    })
    .expect("mempool after duplicate")
    .pending_fastlane_primary
    .is_empty());

    let _ = std::fs::remove_dir_all(data_dir);
}

#[test]
fn signed_account_deposit_wrong_chain_domain_rejects_without_mempool_or_ledger_mutation() {
    let data_dir = unique_test_dir("postfiat-owned-deposit-domain-rejection");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-owned-deposit-domain".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("init");
    let store = NodeStore::new(&data_dir);
    let genesis = store.read_genesis().expect("genesis");
    let source = read_transfer_key_file(&data_dir, None).expect("faucet key");
    let source_pubkey =
        postfiat_crypto_provider::hex_to_bytes(&source.public_key_hex).expect("source public key");
    let source_private_key = postfiat_crypto_provider::hex_to_bytes(&source.private_key_hex)
        .expect("source private key");
    let deposit = postfiat_types::OwnedDepositV1 {
        everyday_intent: None,
        domain: postfiat_types::FastSwapChainDomainV1 {
            chain_id: "wrong-chain".to_string(),
            genesis_hash: postfiat_types::FastSwapOpaqueHashV1([72; 48]),
            protocol_version: genesis.protocol_version,
        },
        source_address: source.address,
        source_pubkey: source_pubkey.clone(),
        sequence: 1,
        fee_pft: 1,
        destination_owner_pubkey: source_pubkey,
        asset: "PFT".to_string(),
        amount_atoms: 10,
        valid_through_height: 10,
        nonce: [73; 32],
    };
    let signed = postfiat_types::SignedOwnedDepositV1 {
        signature: postfiat_crypto_provider::ml_dsa_65_sign_with_context(
            &source_private_key,
            &deposit.signing_bytes().expect("deposit signing bytes"),
            postfiat_types::OWNED_DEPOSIT_CONTEXT_V1,
        )
        .expect("sign deposit"),
        algorithm_id: postfiat_types::FASTSWAP_ML_DSA_65.to_string(),
        deposit,
    };
    let before = store.read_ledger().expect("ledger before");
    let error = admit_fastlane_primary_to_mempool(
        &data_dir,
        postfiat_types::FastLanePrimaryTransactionV1 {
            operation: postfiat_types::FastLanePrimaryOperationV1::OwnedDeposit { signed },
        },
    )
    .expect_err("wrong domain must reject");
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert!(error.to_string().contains("owned_deposit_wrong_domain"));
    assert_eq!(store.read_ledger().expect("ledger after"), before);
    assert!(mempool_state(NodeOptions {
        data_dir: data_dir.clone()
    })
    .expect("mempool after")
    .pending_fastlane_primary
    .is_empty());
    let _ = std::fs::remove_dir_all(data_dir);
}

#[test]
fn owned_sign_rejects_unauthorized_and_invalid_admission_without_locking() {
    let (data_dir, owner, owner_pubkey_hex) =
        owned_sign_fixture("postfiat-owned-sign-admission-safety");
    let mut unauthorized = signed_owned_order(
        &owner,
        &owner_pubkey_hex,
        transfer_order(&data_dir, "recipient-a", 1),
    );
    unauthorized.owner_signature_hex = "00".to_string();
    let unauthorized_error = owned_sign(
        NodeOptions {
            data_dir: data_dir.clone(),
        },
        &serde_json::to_string(&unauthorized).expect("signed json"),
        "validator-0",
    )
    .expect_err("unauthorized order must fail");
    assert_eq!(unauthorized_error.kind(), io::ErrorKind::InvalidInput);
    assert!(!data_dir.join("owned_locks.json").exists());

    let mut invalid_order = transfer_order(&data_dir, "recipient-b", 2);
    invalid_order.inputs[0].version = 8;
    let invalid = signed_owned_order(&owner, &owner_pubkey_hex, invalid_order);
    let invalid_error = owned_sign(
        NodeOptions {
            data_dir: data_dir.clone(),
        },
        &serde_json::to_string(&invalid).expect("signed json"),
        "validator-0",
    )
    .expect_err("stale input must fail");
    assert_eq!(invalid_error.kind(), io::ErrorKind::InvalidInput);
    assert!(!data_dir.join("owned_locks.json").exists());
    let _ = std::fs::remove_dir_all(data_dir);
}

#[test]
fn concurrent_conflicting_owned_sign_calls_emit_at_most_one_vote() {
    let (data_dir, owner, owner_pubkey_hex) =
        owned_sign_fixture("postfiat-owned-sign-concurrent-safety");
    let signed_a = serde_json::to_string(&signed_owned_order(
        &owner,
        &owner_pubkey_hex,
        transfer_order(&data_dir, "recipient-a", 10),
    ))
    .expect("signed a");
    let signed_b = serde_json::to_string(&signed_owned_order(
        &owner,
        &owner_pubkey_hex,
        transfer_order(&data_dir, "recipient-b", 11),
    ))
    .expect("signed b");
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(3));
    let spawn = |signed_json: String| {
        let thread_data_dir = data_dir.clone();
        let thread_barrier = std::sync::Arc::clone(&barrier);
        std::thread::spawn(move || {
            thread_barrier.wait();
            owned_sign(
                NodeOptions {
                    data_dir: thread_data_dir,
                },
                &signed_json,
                "validator-0",
            )
        })
    };
    let handle_a = spawn(signed_a);
    let handle_b = spawn(signed_b);
    barrier.wait();
    let results = [
        handle_a.join().expect("join a"),
        handle_b.join().expect("join b"),
    ];
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    assert_eq!(
        results
            .iter()
            .filter_map(|result| result.as_ref().err())
            .filter(|error| error.kind() == io::ErrorKind::AlreadyExists)
            .count(),
        1
    );
    let locks = super::super::consensus_artifacts::load_owned_input_locks_for_test(&data_dir)
        .expect("load locks");
    assert_eq!(locks.len(), 1);
    let _ = std::fs::remove_dir_all(data_dir);
}

#[test]
fn persisted_lock_survives_signer_restart_window_and_refuses_conflict() {
    let (data_dir, owner, owner_pubkey_hex) =
        owned_sign_fixture("postfiat-owned-sign-restart-safety");
    let signed_a = signed_owned_order(
        &owner,
        &owner_pubkey_hex,
        transfer_order(&data_dir, "recipient-a", 20),
    );
    super::super::consensus_artifacts::reserve_owned_transfer_lock_for_test(
        NodeOptions {
            data_dir: data_dir.clone(),
        },
        &signed_a.order,
    )
    .expect("persist lock before simulated crash");
    assert!(data_dir.join("owned_locks.wal").exists());
    assert!(
        !data_dir.join("owned_locks.json").exists(),
        "new reservations must use the single-sync WAL path"
    );

    owned_sign(
        NodeOptions {
            data_dir: data_dir.clone(),
        },
        &serde_json::to_string(&signed_a).expect("same signed json"),
        "validator-0",
    )
    .expect("idempotent recovery may emit the same vote");

    let signed_b = signed_owned_order(
        &owner,
        &owner_pubkey_hex,
        transfer_order(&data_dir, "recipient-b", 21),
    );
    let conflict = owned_sign(
        NodeOptions {
            data_dir: data_dir.clone(),
        },
        &serde_json::to_string(&signed_b).expect("conflicting signed json"),
        "validator-0",
    )
    .expect_err("durable lock must refuse conflict after restart");
    assert_eq!(conflict.kind(), io::ErrorKind::AlreadyExists);
    let _ = std::fs::remove_dir_all(data_dir);
}

#[test]
fn owned_lock_wal_ignores_only_an_uncommitted_torn_tail() {
    let (data_dir, owner, owner_pubkey_hex) =
        owned_sign_fixture("postfiat-owned-lock-wal-torn-tail");
    let signed = signed_owned_order(
        &owner,
        &owner_pubkey_hex,
        transfer_order(&data_dir, "recipient-a", 30),
    );
    super::super::consensus_artifacts::reserve_owned_transfer_lock_for_test(
        NodeOptions {
            data_dir: data_dir.clone(),
        },
        &signed.order,
    )
    .expect("persist lock");
    let mut wal = std::fs::OpenOptions::new()
        .append(true)
        .open(data_dir.join("owned_locks.wal"))
        .expect("open WAL");
    use std::io::Write as _;
    wal.write_all(b"{\"schema\":\"postfiat-owned-lock-wal-v1\"")
        .expect("append simulated torn tail");
    wal.sync_all().expect("sync simulated torn tail");

    let locks = super::super::consensus_artifacts::load_owned_input_locks_for_test(&data_dir)
        .expect("load committed prefix");
    assert_eq!(locks.len(), 1);

    let conflict = owned_sign(
        NodeOptions {
            data_dir: data_dir.clone(),
        },
        &serde_json::to_string(&signed_owned_order(
            &owner,
            &owner_pubkey_hex,
            transfer_order(&data_dir, "recipient-b", 31),
        ))
        .expect("conflicting signed json"),
        "validator-0",
    )
    .expect_err("committed prefix lock must survive a torn tail");
    assert_eq!(conflict.kind(), io::ErrorKind::AlreadyExists);
    let _ = std::fs::remove_dir_all(data_dir);
}

#[test]
fn owned_safe_unlock_is_structurally_disabled_and_preserves_old_locks() {
    let data_dir = unique_test_dir("postfiat-owned-safe-unlock-disabled");
    std::fs::create_dir_all(&data_dir).expect("create data dir");
    let original = b"{\"object-0:7:old-registry\":\"order-hash\"}\n";
    atomic_write(data_dir.join("owned_locks.json"), original).expect("write old lock");
    let error = owned_safe_unlock(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect_err("unsafe unlock must fail closed");
    assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    assert_eq!(
        std::fs::read(data_dir.join("owned_locks.json")).expect("read retained lock"),
        original
    );
    let _ = std::fs::remove_dir_all(data_dir);
}

pub(super) fn fastpay_committee_fixture(
    count: usize,
) -> (
    std::path::PathBuf,
    postfiat_crypto_provider::MlDsa65KeyPair,
    Vec<(String, postfiat_crypto_provider::MlDsa65KeyPair)>,
) {
    fastpay_fee_fixture(count, None, 100)
}

fn fastpay_fee_fixture(
    count: usize,
    activation: Option<u64>,
    balance: u64,
) -> (
    std::path::PathBuf,
    postfiat_crypto_provider::MlDsa65KeyPair,
    Vec<(String, postfiat_crypto_provider::MlDsa65KeyPair)>,
) {
    let data_dir = unique_test_dir("postfiat-fastpay-v3-atomic-apply");
    std::fs::create_dir_all(&data_dir).expect("create data dir");
    let owner = postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[80; 32]);
    let owner_pubkey_hex = postfiat_crypto_provider::bytes_to_hex(&owner.public_key);
    let validators = (0..count)
        .map(|index| {
            (
                format!("validator-{index}"),
                postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[index as u8 + 1; 32]),
            )
        })
        .collect::<Vec<_>>();
    let registry = ValidatorRegistry {
        validators: validators
            .iter()
            .map(|(node_id, keypair)| ValidatorRegistryRecord {
                node_id: node_id.clone(),
                algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
                public_key_hex: postfiat_crypto_provider::bytes_to_hex(&keypair.public_key),
            })
            .collect(),
    };
    write_validator_registry_file(&data_dir.join("validator_registry.json"), &registry)
        .expect("write registry");
    let key_records = validators
        .iter()
        .map(|(node_id, keypair)| {
            serde_json::json!({
                "node_id": node_id,
                "algorithm_id": ML_DSA_65_ALGORITHM,
                "public_key_hex": postfiat_crypto_provider::bytes_to_hex(&keypair.public_key),
                "private_key_hex": postfiat_crypto_provider::bytes_to_hex(&keypair.private_key),
            })
        })
        .collect::<Vec<_>>();
    atomic_write(
        data_dir.join("validator_keys.json"),
        format!(
            "{}\n",
            serde_json::to_string_pretty(&serde_json::json!({"validators": key_records}))
                .expect("key json")
        ),
    )
    .expect("write validator keys");
    set_private_file_permissions(&data_dir.join(VALIDATOR_KEYS_FILE)).unwrap();

    let mut genesis =
        postfiat_types::Genesis::new_with_validator_count("fastpay-v3-node-test", count as u32);
    genesis.fee_schedule_v1_activation_height = activation;
    genesis.fastpay_pruning_v1_activation_height = activation;
    let store = NodeStore::new(&data_dir);
    store.write_genesis(&genesis).expect("write genesis");
    store
        .write_governance(&postfiat_types::GovernanceState::new(count as u32))
        .expect("write governance");
    store
        .write_chain_tip(&postfiat_types::ChainTipState {
            schema: CHAIN_TIP_SCHEMA.to_string(),
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash(&genesis),
            protocol_version: genesis.protocol_version,
            height: 105,
            block_hash: "aa".repeat(48),
            state_root: "bb".repeat(48),
            ordered_batch_count: 0,
            receipt_count: 0,
            history_base_height: 0,
        })
        .expect("write tip");
    let mut ledger = postfiat_types::LedgerState::empty();
    ledger.fastpay_recovery_policy = Some(postfiat_types::FastPayRecoveryPolicyV1 {
        retired_schemes: Default::default(),
        schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.to_string(),
        activation_height: 90,
        max_validity_blocks: 20,
        max_recovery_blocks: 20,
    });
    ledger.fastpay_recovery_committees.push(
        postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
            genesis.chain_id.clone(),
            genesis_hash(&genesis),
            genesis.protocol_version,
            1,
            90,
            120,
            validators
                .iter()
                .map(|(validator_id, keypair)| {
                    (
                        validator_id.clone(),
                        postfiat_crypto_provider::bytes_to_hex(&keypair.public_key),
                    )
                })
                .collect(),
        )
        .expect("build v3 recovery committee"),
    );
    ledger.owned_objects.push(postfiat_types::OwnedObject {
        owner_address: None,
        id: "v3-node-input".to_string(),
        version: 7,
        owner_pubkey_hex: owner_pubkey_hex.clone(),
        value: balance,
        asset: "PFT".to_string(),
    });
    store.write_ledger(&ledger).expect("write ledger");

    (data_dir, owner, validators)
}

#[test]
fn fastpay_v3_real_store_persists_certificate_effect_fence_before_signed_ack() {
    let (data_dir, owner, validators) = fastpay_committee_fixture(4);
    let owner_pubkey_hex = postfiat_crypto_provider::bytes_to_hex(&owner.public_key);
    let store = NodeStore::new(&data_dir);

    let mut order = postfiat_types::OwnedTransferOrderV3 {
        domain: owned_certificate_domain_v3(&data_dir).expect("v3 domain"),
        recovery: postfiat_types::FastPayOrderRecoveryV1 {
            owner_key_epoch: None,
            schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
            committee_epoch: 1,
            lock_id: "00".repeat(48),
            valid_from_height: 100,
            expires_at_height: 110,
            recovery_closes_at_height: 120,
        },
        inputs: vec![postfiat_types::OwnedObjectRef {
            id: "v3-node-input".to_string(),
            version: 7,
        }],
        outputs: vec![postfiat_types::OwnedOutputSpec {
            owner_pubkey_hex: "recipient-v3".to_string(),
            value: 99,
            asset: "PFT".to_string(),
        }],
        fee: 1,
        nonce: 1,
        memos: Vec::new(),
    };
    order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
    let signing_bytes = postfiat_execution::owned_transfer_v3_signing_bytes(&order);
    let owner_signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
        &owner.private_key,
        &signing_bytes,
        postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
    )
    .expect("owner sign");
    let signed = postfiat_types::SignedOwnedTransferOrderV3 {
        order: order.clone(),
        owner_pubkey_hex: owner_pubkey_hex.clone(),
        owner_signature_hex: postfiat_crypto_provider::bytes_to_hex(&owner_signature),
    };
    let signed_json = serde_json::to_string(&signed).expect("signed order json");
    let certify_start = std::time::Instant::now();
    let votes = validators
        .iter()
        .take(3)
        .map(|(validator_id, _)| {
            let response = owned_sign_v3(
                NodeOptions {
                    data_dir: data_dir.clone(),
                },
                &signed_json,
                validator_id,
            )
            .expect("v3 validator vote");
            serde_json::from_str::<postfiat_types::OwnedTransferVote>(&response)
                .expect("vote response")
        })
        .collect::<Vec<_>>();
    let certificate = postfiat_types::OwnedTransferCertificateV3 {
        order,
        owner_pubkey_hex: owner_pubkey_hex.clone(),
        owner_signature_hex: signed.owner_signature_hex,
        votes,
    };
    let cert_json = serde_json::to_string(&certificate).expect("certificate json");
    eprintln!(
        "fastpay_v3_certify_ns={}",
        certify_start.elapsed().as_nanos()
    );
    let ack_json = owned_apply_v3(
        NodeOptions {
            data_dir: data_dir.clone(),
        },
        &cert_json,
        "validator-0",
    )
    .expect("v3 apply");
    let acknowledgement: postfiat_types::FastPayApplyAckV1 =
        serde_json::from_str(&ack_json).expect("ack json");
    assert!(postfiat_execution::verify_fastpay_apply_ack_v1(
        &acknowledgement,
        &postfiat_crypto_provider::bytes_to_hex(&validators[0].1.public_key),
    ));

    let after = store.read_ledger().expect("ledger after apply");
    assert!(after
        .owned_objects
        .iter()
        .all(|object| object.id != "v3-node-input"));
    assert_eq!(
        after
            .owned_objects
            .iter()
            .map(|object| object.value)
            .sum::<u64>(),
        99
    );
    assert_eq!(after.fastpay_version_fences.len(), 1);
    assert!(after.fastpay_version_fences[0].certificate.is_some());
    assert_eq!(
        after.fastpay_version_fences[0].lock_id,
        certificate.order.recovery.lock_id
    );

    let replay_ack = owned_apply_v3(
        NodeOptions {
            data_dir: data_dir.clone(),
        },
        &cert_json,
        "validator-1",
    )
    .expect("idempotent apply ack");
    let replay_ack: postfiat_types::FastPayApplyAckV1 =
        serde_json::from_str(&replay_ack).expect("replay ack json");
    assert!(postfiat_execution::verify_fastpay_apply_ack_v1(
        &replay_ack,
        &postfiat_crypto_provider::bytes_to_hex(&validators[1].1.public_key),
    ));
    assert_eq!(store.read_ledger().expect("idempotent ledger"), after);

    let retrieved = owned_certificate_v3(
        NodeOptions {
            data_dir: data_dir.clone(),
        },
        &certificate.order.recovery.lock_id,
    )
    .expect("retrieve durable certificate");
    assert_eq!(
        serde_json::from_str::<postfiat_types::FastPayCertificateV1>(&retrieved)
            .expect("retrieved certificate"),
        postfiat_types::FastPayCertificateV1::Transfer(certificate)
    );
    let _ = std::fs::remove_dir_all(data_dir);
}

#[test]
fn fastpay_v3_rotated_registry_preserves_five_signers_without_unauthorized_mutation() {
    for unwrap in [false, true] {
        let (data_dir, owner, validators) = fastpay_committee_fixture(6);
        let options = || NodeOptions {
            data_dir: data_dir.clone(),
        };
        let store = NodeStore::new(&data_dir);
        let before = store.read_ledger().expect("fixture ledger");
        let committee = &before.fastpay_recovery_committees[0];
        let replacement = ml_dsa_65_keygen_from_seed(&[90; 32]);
        let mut registry = read_validator_registry_file(&data_dir.join(VALIDATOR_REGISTRY_FILE))
            .expect("fixture registry");
        registry.validators[5].public_key_hex = bytes_to_hex(&replacement.public_key);
        write_validator_registry_file(&data_dir.join(VALIDATOR_REGISTRY_FILE), &registry)
            .expect("rotate registry member five");
        let original_keys =
            read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).expect("fixture keys");
        let capabilities: postfiat_types::FastPayRecoveryCapabilitiesV1 = serde_json::from_str(
            &owned_recovery_capabilities_v3(options()).expect("capabilities after rotation"),
        )
        .expect("capabilities JSON");
        assert_eq!(capabilities.quorum, 5);
        assert_eq!(capabilities.validator_count, 6);
        assert_eq!(capabilities.domain, committee.certificate_domain());

        let recovery = postfiat_types::FastPayOrderRecoveryV1 {
            owner_key_epoch: None,
            schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
            committee_epoch: 1,
            lock_id: "00".repeat(48),
            valid_from_height: 100,
            expires_at_height: 110,
            recovery_closes_at_height: 120,
        };
        let inputs = vec![postfiat_types::OwnedObjectRef {
            id: "v3-node-input".into(),
            version: 7,
        }];
        let (order, signing_bytes, context) = if unwrap {
            let mut order = postfiat_types::OwnedUnwrapOrderV3 {
                domain: committee.certificate_domain(),
                recovery,
                inputs,
                to_address: "unwrap-recipient".into(),
                amount: 99,
                fee: 1,
                asset: "PFT".into(),
                nonce: 1,
                memos: Vec::new(),
            };
            order.recovery.lock_id = postfiat_types::fastpay_unwrap_lock_id_v1(&order);
            (
                serde_json::to_value(&order).unwrap(),
                postfiat_execution::owned_unwrap_v3_signing_bytes(&order),
                postfiat_execution::OWNED_UNWRAP_CONTEXT_V3,
            )
        } else {
            let mut order = postfiat_types::OwnedTransferOrderV3 {
                domain: committee.certificate_domain(),
                recovery,
                inputs,
                outputs: vec![postfiat_types::OwnedOutputSpec {
                    owner_pubkey_hex: "transfer-recipient".into(),
                    value: 99,
                    asset: "PFT".into(),
                }],
                fee: 1,
                nonce: 1,
                memos: Vec::new(),
            };
            order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
            (
                serde_json::to_value(&order).unwrap(),
                postfiat_execution::owned_transfer_v3_signing_bytes(&order),
                postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            )
        };
        let signed = serde_json::json!({
            "order": order,
            "owner_pubkey_hex": bytes_to_hex(&owner.public_key),
            "owner_signature_hex": bytes_to_hex(&ml_dsa_65_sign_with_context(
                &owner.private_key, &signing_bytes, context).expect("owner signature")),
        });
        let signed_json = signed.to_string();
        let sign: fn(NodeOptions, &str, &str) -> io::Result<String> = if unwrap {
            owned_unwrap_sign_v3
        } else {
            owned_sign_v3
        };
        let apply: fn(NodeOptions, &str, &str) -> io::Result<String> = if unwrap {
            owned_unwrap_apply_v3
        } else {
            owned_apply_v3
        };
        let assert_no_locks = || {
            assert!(
                super::super::consensus_artifacts::load_owned_input_locks_for_test(&data_dir)
                    .expect("read durable locks")
                    .is_empty()
            );
            assert_eq!(store.read_ledger().expect("unchanged ledger"), before);
        };
        for use_replacement in [false, true] {
            let mut keys = original_keys.clone();
            if use_replacement {
                keys.validators[5].private_key_hex = bytes_to_hex(&replacement.private_key);
                keys.validators[5].public_key_hex = bytes_to_hex(&replacement.public_key);
            }
            write_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE), &keys).unwrap();
            let error =
                sign(options(), &signed_json, "validator-5").expect_err("rotated signer rejected");
            assert!(error.to_string().contains("local signer key"), "{error}");
            assert_no_locks();
        }
        assert!(sign(options(), &signed_json, "absent-validator").is_err());
        assert_no_locks();
        let mut wrong_keys = original_keys.clone();
        wrong_keys.validators[0].private_key_hex = bytes_to_hex(&replacement.private_key);
        atomic_write(
            data_dir.join(VALIDATOR_KEYS_FILE),
            serde_json::to_vec(&wrong_keys).unwrap(),
        )
        .unwrap();
        set_private_file_permissions(&data_dir.join(VALIDATOR_KEYS_FILE)).unwrap();
        let error =
            sign(options(), &signed_json, "validator-0").expect_err("wrong private key rejected");
        assert!(error.to_string().contains("local signing key"), "{error}");
        assert_no_locks();
        write_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE), &original_keys).unwrap();

        let votes = (0..5)
            .map(|i| {
                serde_json::from_str::<serde_json::Value>(
                    &sign(options(), &signed_json, &format!("validator-{i}"))
                        .expect("unchanged signer vote"),
                )
                .unwrap()
            })
            .collect::<Vec<_>>();
        let mut certificate = signed.clone();
        certificate["votes"] = serde_json::json!(votes);
        let assert_no_apply = || {
            assert_eq!(store.read_ledger().expect("unchanged apply ledger"), before);
            assert!(!data_dir.join(FASTPAY_SPECULATIVE_JOURNAL_FILE).exists());
        };
        assert!(apply(options(), &certificate.to_string(), "absent-validator").is_err());
        assert_no_apply();
        atomic_write(
            data_dir.join(VALIDATOR_KEYS_FILE),
            serde_json::to_vec(&wrong_keys).unwrap(),
        )
        .unwrap();
        set_private_file_permissions(&data_dir.join(VALIDATOR_KEYS_FILE)).unwrap();
        assert!(apply(options(), &certificate.to_string(), "validator-0").is_err());
        assert_no_apply();
        write_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE), &original_keys).unwrap();
        for attack in ["four-votes", "duplicate", "forged", "cross-domain"] {
            let mut invalid = certificate.clone();
            match attack {
                "four-votes" => {
                    invalid["votes"].as_array_mut().unwrap().pop();
                }
                "duplicate" => {
                    invalid["votes"][4] = invalid["votes"][0].clone();
                }
                "forged" => {
                    invalid["votes"][4]["signature_hex"] = "00".into();
                }
                _ => {
                    invalid["order"]["domain"]["chain_id"] = "different-chain".into();
                }
            }
            for id in ["validator-0", "validator-5"] {
                assert!(
                    apply(options(), &invalid.to_string(), id).is_err(),
                    "{attack} {id}"
                );
                assert_no_apply();
            }
        }
        let cert_json = certificate.to_string();
        for (id, key) in validators.iter().take(5) {
            let ack: postfiat_types::FastPayApplyAckV1 = serde_json::from_str(
                &apply(options(), &cert_json, id).expect("eligible apply and replay"),
            )
            .expect("ack JSON");
            assert!(postfiat_execution::verify_fastpay_apply_ack_v1(
                &ack,
                &bytes_to_hex(&key.public_key)
            ));
        }
        let after = store.read_ledger().expect("applied ledger");
        assert_eq!(after.fastpay_version_fences.len(), 1);
        assert!(after.owned_objects.iter().all(|o| o.id != "v3-node-input"));
        if unwrap {
            assert_eq!(
                after
                    .account("unwrap-recipient")
                    .expect("credited account")
                    .balance,
                99
            );
        } else {
            assert_eq!(after.owned_objects.iter().map(|o| o.value).sum::<u64>(), 99);
        }
        // The rotated member holds the verified effect but never acknowledges it.
        let held: serde_json::Value = serde_json::from_str(
            &apply(options(), &cert_json, "validator-5").expect("held replay"),
        )
        .unwrap();
        assert_eq!(held["schema"], FASTPAY_HELD_EFFECT_SCHEMA_V1);
        assert_eq!(held["signed"], false);
        assert!(held.get("signature_hex").is_none());
        assert_eq!(store.read_ledger().unwrap(), after);
        std::fs::remove_dir_all(data_dir).unwrap();
    }
}

#[test]
fn ordered_fastpay_recovery_cancels_partial_and_withheld_certificates_and_replays() {
    let data_dir = unique_test_dir("postfiat-fastpay-v3-ordered-recovery");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-fastpay-v3-ordered-recovery".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 4,
    })
    .expect("init ordered recovery node");
    let store = NodeStore::new(&data_dir);
    let genesis = store.read_genesis().expect("ordered recovery genesis");
    let validator_keys = read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE))
        .expect("ordered recovery validator keys");
    let validators = local_validator_ids(4).expect("ordered recovery validators");
    let committee = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
        genesis.chain_id.clone(),
        genesis_hash(&genesis),
        genesis.protocol_version,
        1,
        2,
        100,
        validator_keys
            .validators
            .iter()
            .map(|record| (record.node_id.clone(), record.public_key_hex.clone()))
            .collect(),
    )
    .expect("ordered recovery committee");
    let payload = postfiat_types::FastPayRecoveryGovernancePayloadV1 {
        policy: postfiat_types::FastPayRecoveryPolicyV1 {
            retired_schemes: Default::default(),
            schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.to_string(),
            activation_height: 2,
            max_validity_blocks: 2,
            max_recovery_blocks: 2,
        },
        committee: committee.clone(),
    };
    let payload_file = data_dir.join("ordered-recovery-policy.json");
    let amendment_file = data_dir.join("ordered-recovery-amendment.json");
    let bootstrap_file = data_dir.join("ordered-recovery-bootstrap.json");
    atomic_write(
        &payload_file,
        format!(
            "{}\n",
            serde_json::to_string_pretty(&payload).expect("recovery payload JSON")
        ),
    )
    .expect("write recovery payload");
    create_fastpay_recovery_governance_bootstrap(FastPayRecoveryGovernanceBootstrapOptions {
        data_dir: data_dir.clone(),
        validators: validators.clone(),
        support: validators.clone(),
        veto_until_height: 0,
        payload_file,
        amendment_file,
        batch_file: bootstrap_file.clone(),
    })
    .expect("create recovery bootstrap");
    let bootstrap_receipts = apply_unsigned_governance_fixture_for_test(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: bootstrap_file,
        certificate_file: None,
    })
    .expect("commit recovery bootstrap");
    assert_eq!(bootstrap_receipts.len(), 1);
    assert!(bootstrap_receipts[0].accepted, "{bootstrap_receipts:?}");
    assert_eq!(
        store.read_chain_tip().expect("tip after bootstrap").height,
        1
    );

    let owner = postfiat_crypto_provider::ml_dsa_65_keygen().expect("owned object owner");
    let owner_pubkey_hex = postfiat_crypto_provider::bytes_to_hex(&owner.public_key);
    let source = read_transfer_key_file(&data_dir, None).expect("faucet transfer key");
    let initial_balance = store
        .read_ledger()
        .expect("initial ledger")
        .account(&source.address)
        .expect("faucet account")
        .balance;
    let first_deposit = commit_fastlane_primary_for_test(
        &data_dir,
        "recovery-deposit-one",
        signed_owned_deposit_for_test(
            &genesis,
            &source,
            owner.public_key.clone(),
            1,
            99 + CERT_FEE,
            [81; 32],
        ),
    );
    assert!(first_deposit.accepted, "{first_deposit:?}");
    assert_eq!(first_deposit.code, "owned_deposit_applied");
    assert_eq!(
        store
            .read_chain_tip()
            .expect("tip after first deposit")
            .height,
        2
    );
    let first_object = store
        .read_ledger()
        .expect("ledger after first deposit")
        .owned_objects
        .into_iter()
        .find(|object| object.owner_pubkey_hex == owner_pubkey_hex && object.value == 99 + CERT_FEE)
        .expect("first deposited object");

    let signed_order = |object: &postfiat_types::OwnedObject,
                        valid_from_height: u64,
                        expires_at_height: u64,
                        recovery_closes_at_height: u64,
                        nonce: u64| {
        let mut order = postfiat_types::OwnedTransferOrderV3 {
            domain: committee.certificate_domain(),
            recovery: postfiat_types::FastPayOrderRecoveryV1 {
                owner_key_epoch: None,
                schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
                committee_epoch: committee.committee_epoch,
                lock_id: "00".repeat(48),
                valid_from_height,
                expires_at_height,
                recovery_closes_at_height,
            },
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: object.id.clone(),
                version: object.version,
            }],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: "ordered-recovery-recipient".to_string(),
                value: object.value - CERT_FEE,
                asset: object.asset.clone(),
            }],
            fee: CERT_FEE,
            nonce,
            memos: Vec::new(),
        };
        order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
        let signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
            &owner.private_key,
            &postfiat_execution::owned_transfer_v3_signing_bytes(&order),
            postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
        )
        .expect("sign v3 owned order");
        postfiat_types::SignedOwnedTransferOrderV3 {
            order,
            owner_pubkey_hex: owner_pubkey_hex.clone(),
            owner_signature_hex: postfiat_crypto_provider::bytes_to_hex(&signature),
        }
    };
    let withheld_signed = signed_order(&first_object, 2, 2, 4, 1);
    let withheld_json = serde_json::to_string(&withheld_signed).expect("withheld order JSON");
    let withheld_votes = validators
        .iter()
        .take(committee.quorum)
        .map(|validator| {
            serde_json::from_str::<postfiat_types::OwnedTransferVote>(
                &owned_sign_v3(
                    NodeOptions {
                        data_dir: data_dir.clone(),
                    },
                    &withheld_json,
                    validator,
                )
                .expect("withheld certificate vote"),
            )
            .expect("decode withheld vote")
        })
        .collect::<Vec<_>>();
    let withheld_certificate = postfiat_types::OwnedTransferCertificateV3 {
        order: withheld_signed.order.clone(),
        owner_pubkey_hex: withheld_signed.owner_pubkey_hex.clone(),
        owner_signature_hex: withheld_signed.owner_signature_hex.clone(),
        votes: withheld_votes,
    };

    let second_deposit = commit_fastlane_primary_for_test(
        &data_dir,
        "recovery-deposit-two",
        signed_owned_deposit_for_test(
            &genesis,
            &source,
            owner.public_key.clone(),
            2,
            19 + CERT_FEE,
            [82; 32],
        ),
    );
    assert!(second_deposit.accepted, "{second_deposit:?}");
    assert_eq!(
        store
            .read_chain_tip()
            .expect("tip after second deposit")
            .height,
        3
    );
    let second_object = store
        .read_ledger()
        .expect("ledger after second deposit")
        .owned_objects
        .into_iter()
        .find(|object| object.owner_pubkey_hex == owner_pubkey_hex && object.value == 19 + CERT_FEE)
        .expect("second deposited object");
    let partial_signed = signed_order(&second_object, 3, 3, 4, 2);
    let partial_json = serde_json::to_string(&partial_signed).expect("partial order JSON");
    for validator in validators.iter().take(committee.quorum - 1) {
        owned_sign_v3(
            NodeOptions {
                data_dir: data_dir.clone(),
            },
            &partial_json,
            validator,
        )
        .expect("partial order vote");
    }

    let decision = |signed: postfiat_types::SignedOwnedTransferOrderV3| {
        postfiat_types::FastLanePrimaryTransactionV1 {
            operation: postfiat_types::FastLanePrimaryOperationV1::FastPayRecoveryDecision {
                request: postfiat_types::FastPayRecoveryDecisionRequestV1 {
                    schema: postfiat_types::FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.to_string(),
                    submitted_at_height: 4,
                    signed_order: postfiat_types::FastPaySignedOrderV1::Transfer(signed),
                    cancel_attestations: Vec::new(),
                },
            },
        }
    };
    for transaction in [decision(withheld_signed), decision(partial_signed)] {
        admit_fastlane_primary_to_mempool(&data_dir, transaction)
            .expect("admit exact-boundary recovery decision");
    }
    // Admitted to the mempool only: every validator signs "not terminal".
    let withheld_lock = withheld_certificate.order.recovery.lock_id.clone();
    let pending_height = store.read_chain_tip().expect("tip before recovery").height;
    for index in 0..4 {
        let pending = owned_fence_status_v3(
            NodeOptions {
                data_dir: data_dir.clone(),
            },
            &format!("validator-{index}"),
            &withheld_lock,
        )
        .expect("pending fence status");
        assert_eq!(pending.terminal_answer(), (None, None, None));
        assert_eq!(pending.anchored_at_or_before_height, None);
        assert_eq!(pending.observed_height, pending_height);
    }
    let decision_batch_file = data_dir.join("ordered-recovery-decisions.batch.json");
    let decision_batch = create_mempool_batch(MempoolBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: decision_batch_file.clone(),
        max_transactions: 2,
    })
    .expect("create recovery decision batch");
    assert_eq!(decision_batch.fastlane_primary_transactions.len(), 2);
    let decision_receipts = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: decision_batch_file,
        certificate_file: None,
    })
    .expect("commit recovery decisions");
    assert_eq!(decision_receipts.len(), 2);
    assert!(decision_receipts.iter().all(|receipt| receipt.accepted));
    assert!(decision_receipts
        .iter()
        .all(|receipt| receipt.code == "fastpay_recovery_cancelled"));
    assert_eq!(
        store.read_chain_tip().expect("tip after recovery").height,
        4
    );

    let recovered = store.read_ledger().expect("ledger after recovery");
    assert_eq!(recovered.fastpay_version_fences.len(), 2);
    // Cancelled only once its certified block committed, at that height;
    // the same answer after a restart (no cached status).
    let cancelled_fence = recovered
        .fastpay_version_fences
        .iter()
        .find(|fence| fence.lock_id == withheld_lock)
        .expect("cancelled fence");
    let fence_committee = recovered
        .fastpay_recovery_committees
        .iter()
        .find(|committee| committee.committee_epoch == cancelled_fence.committee_epoch)
        .expect("fence committee")
        .clone();
    for restart in [false, true] {
        if restart {
            clear_fastpay_fence_status_cache_for_data_dirs([&data_dir]);
        }
        let statuses = (0..4)
            .map(|index| {
                owned_fence_status_v3(
                    NodeOptions {
                        data_dir: data_dir.clone(),
                    },
                    &format!("validator-{index}"),
                    &withheld_lock,
                )
                .expect("cancelled fence status")
            })
            .collect::<Vec<_>>();
        for status in &statuses {
            assert_eq!(
                status.decision,
                Some(postfiat_types::FastPayRecoveryDecisionV1::Cancelled)
            );
            assert_eq!(status.anchored_at_or_before_height, Some(4));
            assert_eq!(status.observed_height, 4);
        }
        let proved = postfiat_execution::verify_fastpay_fence_status_quorum_ml_dsa_v2(
            &statuses[..3],
            &fence_committee,
            &fence_committee.registry_root,
            &withheld_lock,
        )
        .expect("a quorum proves the cancellation");
        assert_eq!(proved.anchored_at_or_before_height, Some(4));
        assert!(matches!(
            postfiat_execution::verify_fastpay_fence_status_quorum_ml_dsa_v2(
                &statuses[..2],
                &fence_committee,
                &fence_committee.registry_root,
                &withheld_lock,
            ),
            Err(postfiat_types::FastPayFenceStatusRefusalV2::BelowQuorum {
                agreeing: 2,
                quorum: 3
            })
        ));
    }
    for original in [&first_object, &second_object] {
        let advanced = recovered
            .owned_objects
            .iter()
            .find(|object| object.id == original.id)
            .expect("advanced recovery object");
        assert_eq!(advanced.version, original.version + 1);
        assert_eq!(advanced.value, original.value);
        assert_eq!(advanced.owner_pubkey_hex, original.owner_pubkey_hex);
    }
    let final_account_balance = recovered
        .account(&source.address)
        .expect("faucet after deposits")
        .balance;
    assert_eq!(
        final_account_balance + first_object.value + second_object.value + 2 * DEPOSIT_FEE,
        initial_balance
    );

    let before_late = recovered.clone();
    let late_apply = owned_apply_v3(
        NodeOptions {
            data_dir: data_dir.clone(),
        },
        &serde_json::to_string(&withheld_certificate).expect("withheld certificate JSON"),
        "validator-0",
    )
    .expect_err("withheld certificate must not apply after ordered cancellation");
    assert!(
        late_apply.to_string().contains("Expired")
            || late_apply.to_string().contains("VersionFenced"),
        "{late_apply}"
    );
    assert_eq!(
        store.read_ledger().expect("ledger after late apply"),
        before_late
    );

    let late_reveal = postfiat_types::FastLanePrimaryTransactionV1 {
        operation: postfiat_types::FastLanePrimaryOperationV1::FastPayRecoveryReveal {
            certificate: postfiat_types::FastPayCertificateV1::Transfer(
                withheld_certificate.clone(),
            ),
        },
    };
    let late_reveal_error = admit_fastlane_primary_to_mempool(&data_dir, late_reveal)
        .expect_err("ordered late reveal must fail without entering the mempool");
    assert_eq!(late_reveal_error.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(
        store.read_ledger().expect("ledger after late reveal"),
        before_late
    );
    assert!(mempool_state(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("mempool after late reveal")
    .pending_fastlane_primary
    .is_empty());

    let third_deposit = commit_fastlane_primary_for_test(
        &data_dir,
        "recovery-deposit-three",
        signed_owned_deposit_for_test(
            &genesis,
            &source,
            owner.public_key.clone(),
            3,
            29 + CERT_FEE,
            [83; 32],
        ),
    );
    assert!(third_deposit.accepted, "{third_deposit:?}");
    let third_object = store
        .read_ledger()
        .expect("ledger after third deposit")
        .owned_objects
        .into_iter()
        .find(|object| object.owner_pubkey_hex == owner_pubkey_hex && object.value == 29 + CERT_FEE)
        .expect("third deposited object");
    let lagging_snapshot_dir = data_dir.with_file_name(format!(
        "{}-lagging-snapshot",
        data_dir.file_name().unwrap().to_string_lossy()
    ));
    let lagging_data_dir = data_dir.with_file_name(format!(
        "{}-lagging",
        data_dir.file_name().unwrap().to_string_lossy()
    ));
    export_snapshot(SnapshotExportOptions {
        data_dir: data_dir.clone(),
        snapshot_dir: lagging_snapshot_dir.clone(),
    })
    .expect("export pre-FastPay lagging snapshot");
    import_snapshot(SnapshotImportOptions {
        data_dir: lagging_data_dir.clone(),
        snapshot_dir: lagging_snapshot_dir.clone(),
        node_id: Some("validator-lagging".to_string()),
    })
    .expect("restore pre-FastPay lagging validator");
    let direct_signed = signed_order(&third_object, 5, 7, 9, 3);
    let direct_json = serde_json::to_string(&direct_signed).expect("direct order JSON");
    let direct_votes = validators
        .iter()
        .take(committee.quorum)
        .map(|validator| {
            serde_json::from_str::<postfiat_types::OwnedTransferVote>(
                &owned_sign_v3(
                    NodeOptions {
                        data_dir: data_dir.clone(),
                    },
                    &direct_json,
                    validator,
                )
                .expect("direct certificate vote"),
            )
            .expect("decode direct vote")
        })
        .collect::<Vec<_>>();
    let direct_certificate = postfiat_types::OwnedTransferCertificateV3 {
        order: direct_signed.order.clone(),
        owner_pubkey_hex: direct_signed.owner_pubkey_hex.clone(),
        owner_signature_hex: direct_signed.owner_signature_hex.clone(),
        votes: direct_votes,
    };
    owned_apply_v3(
        NodeOptions {
            data_dir: data_dir.clone(),
        },
        &serde_json::to_string(&direct_certificate).expect("direct certificate JSON"),
        "validator-0",
    )
    .expect("direct FastPay apply at block tip");
    let tip_overlay_replay = verify_blocks(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("replay direct FastPay effect after its decision height");
    assert_eq!(tip_overlay_replay.block_count, 5);

    let fourth_deposit = commit_fastlane_primary_for_test(
        &data_dir,
        "recovery-deposit-four",
        signed_owned_deposit_for_test(&genesis, &source, owner.public_key.clone(), 4, 10, [84; 32]),
    );
    assert!(fourth_deposit.accepted, "{fourth_deposit:?}");

    let source_block = store
        .read_blocks()
        .expect("source blocks after direct effect anchor")
        .blocks
        .last()
        .cloned()
        .expect("source anchor block");
    assert_eq!(source_block.fastpay_pre_state_effects.len(), 1);
    assert_eq!(
        source_block.fastpay_pre_state_effects[0].lock_id,
        direct_certificate.order.recovery.lock_id
    );
    let lagging_block_file = lagging_data_dir.join("fastpay-anchor-block.json");
    let lagging_certificate_file = lagging_data_dir.join("fastpay-anchor-certificate.json");
    atomic_write(
        &lagging_block_file,
        format!(
            "{}\n",
            serde_json::to_string_pretty(&source_block).expect("anchor block JSON")
        ),
    )
    .expect("write lagging anchor block");
    let lagging_certificate =
        reconstruct_block_certificate_from_archive(BlockCertificateFromArchiveOptions {
            data_dir: lagging_data_dir.clone(),
            block_file: lagging_block_file.clone(),
            batch_file: data_dir.join("recovery-deposit-four.batch.json"),
            certificate_file: lagging_certificate_file.clone(),
        })
        .expect("reconstruct lagging anchor certificate");
    assert_eq!(
        lagging_certificate.fastpay_pre_state_effects,
        source_block.fastpay_pre_state_effects
    );
    apply_batch_with_replay(
        ApplyBatchOptions {
            data_dir: lagging_data_dir.clone(),
            batch_file: data_dir.join("recovery-deposit-four.batch.json"),
            certificate_file: Some(lagging_certificate_file),
        },
        Some(lagging_block_file),
    )
    .expect("lagging validator catches up through block-carried FastPay effect");
    assert_eq!(
        NodeStore::new(&lagging_data_dir)
            .read_ledger()
            .expect("lagging ledger after anchor"),
        store.read_ledger().expect("source ledger after anchor"),
        "lagging validator must reconstruct the direct effect from certified history",
    );

    for (label, mutate) in [
        (
            "omitted",
            (|block: &mut BlockRecord| block.fastpay_pre_state_effects.clear())
                as fn(&mut BlockRecord),
        ),
        ("duplicated", |block: &mut BlockRecord| {
            block
                .fastpay_pre_state_effects
                .push(block.fastpay_pre_state_effects[0].clone());
        }),
    ] {
        let mut malformed = source_block.clone();
        mutate(&mut malformed);
        let malformed_block_file = lagging_data_dir.join(format!("fastpay-{label}-block.json"));
        let malformed_certificate_file =
            lagging_data_dir.join(format!("fastpay-{label}-certificate.json"));
        atomic_write(
            &malformed_block_file,
            format!(
                "{}\n",
                serde_json::to_string_pretty(&malformed).expect("malformed block JSON")
            ),
        )
        .expect("write malformed anchor block");
        reconstruct_block_certificate_from_archive(BlockCertificateFromArchiveOptions {
            data_dir: lagging_data_dir.clone(),
            block_file: malformed_block_file,
            batch_file: data_dir.join("recovery-deposit-four.batch.json"),
            certificate_file: malformed_certificate_file,
        })
        .expect_err("omitted or duplicated FastPay anchor evidence must reject");
    }

    let replay = verify_blocks(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("replay ordered and consensusless FastPay history");
    assert!(replay.verified);
    assert_eq!(replay.block_count, 6);
    let final_ledger = store.read_ledger().expect("final recovery ledger");
    // fastpay_pruning_v1 (height 1 on a new chain) reclaims the two fences whose inputs advanced.
    assert_eq!(final_ledger.fastpay_version_fences.len(), 1);
    // With its cancel fence reclaimed, the withheld certificate is still refused.
    let pruned_apply = owned_apply_v3(
        NodeOptions {
            data_dir: data_dir.clone(),
        },
        &serde_json::to_string(&withheld_certificate).expect("withheld certificate JSON"),
        "validator-0",
    )
    .expect_err("withheld certificate must not apply after its fence is pruned");
    assert_eq!(
        pruned_apply.to_string(),
        "FastPay v3 transfer apply failed: Expired"
    );
    assert_eq!(
        store.read_ledger().expect("ledger after pruned apply"),
        final_ledger
    );
    assert!(final_ledger
        .owned_objects
        .iter()
        .any(
            |object| object.owner_pubkey_hex == "ordered-recovery-recipient" && object.value == 29
        ));
    let mut tampered_ledger = final_ledger.clone();
    let direct_fence = tampered_ledger
        .fastpay_version_fences
        .iter_mut()
        .find(|fence| fence.lock_id == direct_certificate.order.recovery.lock_id)
        .expect("direct confirmed fence");
    match direct_fence
        .certificate
        .as_mut()
        .expect("direct certificate")
    {
        postfiat_types::FastPayCertificateV1::Transfer(certificate) => {
            let replacement = if certificate.owner_signature_hex.starts_with("00") {
                "01"
            } else {
                "00"
            };
            certificate
                .owner_signature_hex
                .replace_range(0..2, replacement);
        }
        postfiat_types::FastPayCertificateV1::Unwrap(_) => panic!("expected transfer fence"),
    }
    store
        .write_ledger(&tampered_ledger)
        .expect("write tampered FastPay replay fixture");
    verify_blocks(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect_err("replay must reject a tampered retained FastPay certificate");
    store
        .write_ledger(&final_ledger)
        .expect("restore authenticated FastPay ledger");
    let source_status = status(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("ordered recovery status");
    let snapshot_dir = data_dir.with_file_name(format!(
        "{}-snapshot",
        data_dir.file_name().unwrap().to_string_lossy()
    ));
    let restored_dir = data_dir.with_file_name(format!(
        "{}-restored",
        data_dir.file_name().unwrap().to_string_lossy()
    ));
    export_snapshot(SnapshotExportOptions {
        data_dir: data_dir.clone(),
        snapshot_dir: snapshot_dir.clone(),
    })
    .expect("export ordered recovery snapshot");
    let restored = import_snapshot(SnapshotImportOptions {
        data_dir: restored_dir.clone(),
        snapshot_dir: snapshot_dir.clone(),
        node_id: Some("validator-restored".to_string()),
    })
    .expect("restore ordered recovery snapshot");
    assert_eq!(restored.state_root, source_status.state_root);
    assert_eq!(
        NodeStore::new(&restored_dir)
            .read_ledger()
            .expect("restored recovery ledger"),
        final_ledger
    );
    verify_blocks(NodeOptions {
        data_dir: restored_dir.clone(),
    })
    .expect("replay restored ordered recovery history");

    std::fs::remove_dir_all(data_dir).expect("cleanup ordered recovery data");
    std::fs::remove_dir_all(lagging_snapshot_dir).expect("cleanup lagging snapshot");
    std::fs::remove_dir_all(lagging_data_dir).expect("cleanup lagging validator");
    std::fs::remove_dir_all(snapshot_dir).expect("cleanup ordered recovery snapshot");
    std::fs::remove_dir_all(restored_dir).expect("cleanup ordered recovery restore");
}

#[test]
fn six_validators_certify_anchor_and_catch_up_one_missing_fastpay_effect() {
    six_validator_fastpay_anchor_fixture(false);
}

#[test]
fn fastpay_rotated_sixth_validator_converges_through_certified_anchor() {
    six_validator_fastpay_anchor_fixture(true);
}

fn six_validator_fastpay_anchor_fixture(rotate_member_five: bool) {
    let root = unique_test_dir("postfiat-fastpay-v3-six-validator-anchor");
    let source_dir = root.join("validator-0");
    init(InitOptions {
        data_dir: source_dir.clone(),
        chain_id: "postfiat-fastpay-v3-six-validator-anchor".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 6,
    })
    .expect("init six-validator FastPay source");
    let source_store = NodeStore::new(&source_dir);
    let genesis = source_store.read_genesis().expect("six-validator genesis");
    let validators = local_validator_ids(6).expect("six-validator IDs");
    let validator_keys =
        read_validator_key_file(&source_dir.join(VALIDATOR_KEYS_FILE)).expect("six-validator keys");
    let committee = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
        genesis.chain_id.clone(),
        genesis_hash(&genesis),
        genesis.protocol_version,
        1,
        2,
        100,
        validator_keys
            .validators
            .iter()
            .map(|record| (record.node_id.clone(), record.public_key_hex.clone()))
            .collect(),
    )
    .expect("six-validator FastPay committee");
    let payload = postfiat_types::FastPayRecoveryGovernancePayloadV1 {
        policy: postfiat_types::FastPayRecoveryPolicyV1 {
            retired_schemes: Default::default(),
            schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.to_string(),
            activation_height: 2,
            max_validity_blocks: 4,
            max_recovery_blocks: 4,
        },
        committee: committee.clone(),
    };
    let payload_file = root.join("fastpay-policy.json");
    let amendment_file = root.join("fastpay-amendment.json");
    let bootstrap_file = root.join("fastpay-bootstrap.json");
    atomic_write(
        &payload_file,
        format!(
            "{}\n",
            serde_json::to_string_pretty(&payload).expect("six-validator policy JSON")
        ),
    )
    .expect("write six-validator FastPay policy");
    create_fastpay_recovery_governance_bootstrap(FastPayRecoveryGovernanceBootstrapOptions {
        data_dir: source_dir.clone(),
        validators: validators.clone(),
        support: validators.clone(),
        veto_until_height: 0,
        payload_file,
        amendment_file,
        batch_file: bootstrap_file.clone(),
    })
    .expect("create six-validator FastPay bootstrap");
    let bootstrap_receipts = apply_unsigned_governance_fixture_for_test(ApplyBatchOptions {
        data_dir: source_dir.clone(),
        batch_file: bootstrap_file,
        certificate_file: None,
    })
    .expect("apply six-validator FastPay bootstrap");
    assert_eq!(bootstrap_receipts.len(), 1);
    assert!(bootstrap_receipts[0].accepted, "{bootstrap_receipts:?}");

    if rotate_member_five {
        let registry_path = source_dir.join(VALIDATOR_REGISTRY_FILE);
        let registry = read_validator_registry_file(&registry_path).unwrap();
        let mut rotated = registry.clone();
        let replacement = ml_dsa_65_keygen_from_seed(&[91; 32]);
        let previous = rotated
            .validators
            .iter_mut()
            .find(|v| v.node_id == "validator-5")
            .unwrap();
        let old_entry = ValidatorRegistryEntry {
            node_id: previous.node_id.clone(),
            algorithm_id: previous.algorithm_id.clone(),
            public_key_hex: previous.public_key_hex.clone(),
            active: true,
        };
        previous.public_key_hex = bytes_to_hex(&replacement.public_key);
        let new_entry = ValidatorRegistryEntry {
            public_key_hex: previous.public_key_hex.clone(),
            ..old_entry.clone()
        };
        let previous_entry_file = root.join("previous-entry.json");
        let new_entry_file = root.join("replacement-entry.json");
        atomic_write(
            &previous_entry_file,
            serde_json::to_vec(&old_entry).unwrap(),
        )
        .unwrap();
        atomic_write(&new_entry_file, serde_json::to_vec(&new_entry).unwrap()).unwrap();
        let update_file = root.join("rotation-update.json");
        create_validator_registry_update(ValidatorRegistryUpdateOptions {
            data_dir: source_dir.clone(),
            validators: validators.clone(),
            support: validators.clone(),
            activation_height: 2,
            previous_registry_root: validator_registry_root(&registry, &validators).unwrap(),
            new_registry_root: validator_registry_root(&rotated, &validators).unwrap(),
            previous_validators: validators.clone(),
            new_validators: validators.clone(),
            operation: VALIDATOR_REGISTRY_OP_ROTATE_KEY.to_string(),
            subject_node_id: "validator-5".to_string(),
            previous_record_file: Some(previous_entry_file),
            new_record_file: Some(new_entry_file),
            update_file: update_file.clone(),
        })
        .expect("certify current-registry key rotation");
        let batch_file = root.join("rotation-batch.json");
        create_governance_batch(GovernanceBatchOptions {
            data_dir: source_dir.clone(),
            amendment_file: None,
            registry_update_file: Some(update_file),
            batch_file: batch_file.clone(),
        })
        .unwrap();
        let receipts = apply_unsigned_governance_fixture_for_test(ApplyBatchOptions {
            data_dir: source_dir.clone(),
            batch_file,
            certificate_file: None,
        })
        .expect("commit governed key rotation");
        assert!(
            receipts.iter().any(|receipt| receipt.accepted),
            "{receipts:?}"
        );
        assert_eq!(
            read_validator_registry_file(&registry_path).unwrap(),
            rotated
        );
        let mut keys = validator_keys.clone();
        let member = keys
            .validators
            .iter_mut()
            .find(|v| v.node_id == "validator-5")
            .unwrap();
        member.public_key_hex = bytes_to_hex(&replacement.public_key);
        member.private_key_hex = bytes_to_hex(&replacement.private_key);
        write_validator_key_file(&source_dir.join(VALIDATOR_KEYS_FILE), &keys).unwrap();
    }

    let owner = postfiat_crypto_provider::ml_dsa_65_keygen().expect("six-validator owner");
    let owner_pubkey_hex = postfiat_crypto_provider::bytes_to_hex(&owner.public_key);
    let source = read_transfer_key_file(&source_dir, None).expect("six-validator faucet key");
    let deposit = commit_fastlane_primary_for_test(
        &source_dir,
        "six-validator-deposit",
        signed_owned_deposit_for_test(
            &genesis,
            &source,
            owner.public_key.clone(),
            1,
            99 + CERT_FEE,
            [91; 32],
        ),
    );
    assert!(deposit.accepted, "{deposit:?}");
    let input = source_store
        .read_ledger()
        .expect("six-validator deposited ledger")
        .owned_objects
        .into_iter()
        .find(|object| object.owner_pubkey_hex == owner_pubkey_hex && object.value == 99 + CERT_FEE)
        .expect("six-validator deposited object");

    let mut data_dirs = vec![source_dir.clone()];
    for index in 1..6 {
        let data_dir = root.join(format!("validator-{index}"));
        copy_fastpay_node_dir(&source_dir, &data_dir);
        rewrite_fastpay_node_id(&data_dir, &format!("validator-{index}"));
        data_dirs.push(data_dir);
    }

    let mut order = postfiat_types::OwnedTransferOrderV3 {
        domain: committee.certificate_domain(),
        recovery: postfiat_types::FastPayOrderRecoveryV1 {
            owner_key_epoch: None,
            schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
            committee_epoch: committee.committee_epoch,
            lock_id: "00".repeat(48),
            valid_from_height: 2,
            expires_at_height: 6,
            recovery_closes_at_height: 10,
        },
        inputs: vec![postfiat_types::OwnedObjectRef {
            id: input.id.clone(),
            version: input.version,
        }],
        outputs: vec![postfiat_types::OwnedOutputSpec {
            owner_pubkey_hex: "six-validator-recipient".to_string(),
            value: 99,
            asset: input.asset.clone(),
        }],
        fee: CERT_FEE,
        nonce: 1,
        memos: Vec::new(),
    };
    order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
    let owner_signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
        &owner.private_key,
        &postfiat_execution::owned_transfer_v3_signing_bytes(&order),
        postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
    )
    .expect("sign six-validator FastPay order");
    let signed = postfiat_types::SignedOwnedTransferOrderV3 {
        order: order.clone(),
        owner_pubkey_hex: owner_pubkey_hex.clone(),
        owner_signature_hex: postfiat_crypto_provider::bytes_to_hex(&owner_signature),
    };
    let signed_json = serde_json::to_string(&signed).expect("six-validator signed order JSON");
    let votes = data_dirs
        .iter()
        .zip(&validators)
        .take(committee.quorum)
        .map(|(data_dir, validator)| {
            serde_json::from_str::<postfiat_types::OwnedTransferVote>(
                &owned_sign_v3(
                    NodeOptions {
                        data_dir: data_dir.clone(),
                    },
                    &signed_json,
                    validator,
                )
                .expect("six-validator FastPay vote"),
            )
            .expect("decode six-validator FastPay vote")
        })
        .collect::<Vec<_>>();
    assert_eq!(votes.len(), 5);
    let certificate = postfiat_types::OwnedTransferCertificateV3 {
        order,
        owner_pubkey_hex: owner_pubkey_hex.clone(),
        owner_signature_hex: signed.owner_signature_hex,
        votes,
    };
    let certificate_json =
        serde_json::to_string(&certificate).expect("six-validator certificate JSON");
    for (data_dir, validator) in data_dirs.iter().zip(&validators).take(committee.quorum) {
        owned_apply_v3(
            NodeOptions {
                data_dir: data_dir.clone(),
            },
            &certificate_json,
            validator,
        )
        .expect("quorum validator applies FastPay certificate");
    }
    assert!(NodeStore::new(&data_dirs[5])
        .read_ledger()
        .expect("lagging sixth ledger")
        .fastpay_version_fences
        .is_empty());

    if rotate_member_five {
        for data_dir in &data_dirs {
            owned_recovery_capabilities_v3(NodeOptions {
                data_dir: data_dir.clone(),
            })
            .expect("all six nodes expose committee capabilities");
        }
        let sixth = NodeOptions {
            data_dir: data_dirs[5].clone(),
        };
        assert!(owned_sign_v3(sixth.clone(), &signed_json, "validator-5").is_err());
        let held: serde_json::Value = serde_json::from_str(
            &owned_apply_v3(sixth, &certificate_json, "validator-5").expect("rotated member holds"),
        )
        .unwrap();
        assert_eq!(held["schema"], FASTPAY_HELD_EFFECT_SCHEMA_V1);
        assert!(held.get("signature_hex").is_none());
    }

    let anchor_transaction = signed_owned_deposit_for_test(
        &genesis,
        &source,
        owner.public_key.clone(),
        2,
        9 + CERT_FEE,
        [92; 32],
    );
    admit_fastlane_primary_to_mempool(&source_dir, anchor_transaction)
        .expect("admit FastPay anchor transaction");
    let batch_file = root.join("fastpay-anchor-batch.json");
    create_mempool_batch(MempoolBatchOptions {
        data_dir: source_dir.clone(),
        batch_file: batch_file.clone(),
        max_transactions: 1,
    })
    .expect("create FastPay anchor batch");
    let proposal_file = root.join("fastpay-anchor-proposal.json");
    let proposal = propose_batch(BatchProposalOptions {
        data_dir: source_dir.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_TRANSPARENT.to_string()),
        batch_file: batch_file.clone(),
        proposal_file: proposal_file.clone(),
        view: Some(0),
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .expect("propose FastPay anchor block");
    assert_eq!(proposal.fastpay_pre_state_effects.len(), 1);
    let oversized_effects = vec![
        proposal.fastpay_pre_state_effects[0].clone();
        postfiat_types::MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK + 1
    ];
    let oversized_error = validate_fastpay_pre_state_effects(&oversized_effects)
        .expect_err("oversized FastPay block evidence must reject before allocation or replay");
    assert!(oversized_error.to_string().contains("per-block limit"));

    let mut vote_files = Vec::new();
    for (data_dir, validator) in data_dirs.iter().zip(&validators) {
        let vote_file = root.join(format!("{validator}.anchor-vote.json"));
        create_block_vote(BlockVoteOptions {
            data_dir: data_dir.clone(),
            verify_block_log: true,
            key_file: data_dir.join(VALIDATOR_KEYS_FILE),
            validator_id: Some(validator.clone()),
            batch_file: Some(batch_file.clone()),
            proposal_file: Some(proposal_file.clone()),
            timeout_certificate_file: None,
            block_height: Some(proposal.block_height),
            vote_file: vote_file.clone(),
        })
        .expect("validator votes for FastPay anchor block");
        vote_files.push(vote_file);
    }
    let block_certificate_file = root.join("fastpay-anchor-block-certificate.json");
    let block_certificate = aggregate_verified_block_certificate(BlockCertificateOptions {
        data_dir: source_dir.clone(),
        verify_block_log: true,
        batch_file: Some(batch_file.clone()),
        proposal_file: Some(proposal_file),
        timeout_certificate_file: None,
        block_height: Some(proposal.block_height),
        vote_files,
        certificate_file: block_certificate_file.clone(),
    })
    .expect("aggregate FastPay anchor block certificate");
    assert_eq!(
        block_certificate
            .as_block_certificate_file()
            .fastpay_pre_state_effects,
        proposal.fastpay_pre_state_effects
    );

    for data_dir in &data_dirs {
        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: batch_file.clone(),
            certificate_file: Some(block_certificate_file.clone()),
        })
        .expect("apply certified FastPay anchor block");
        assert_eq!(receipts.len(), 1);
        assert!(receipts[0].accepted, "{receipts:?}");
        verify_blocks(NodeOptions {
            data_dir: data_dir.clone(),
        })
        .expect("replay six-validator FastPay anchor history");
    }
    let terminal_ledgers = data_dirs
        .iter()
        .map(|data_dir| {
            NodeStore::new(data_dir)
                .read_ledger()
                .expect("terminal ledger")
        })
        .collect::<Vec<_>>();
    assert!(terminal_ledgers.windows(2).all(|pair| pair[0] == pair[1]));
    let terminal_statuses = data_dirs
        .iter()
        .map(|data_dir| {
            status(NodeOptions {
                data_dir: data_dir.clone(),
            })
            .expect("terminal FastPay status")
        })
        .collect::<Vec<_>>();
    assert!(terminal_statuses.windows(2).all(|pair| {
        pair[0].block_height == pair[1].block_height
            && pair[0].block_tip_hash == pair[1].block_tip_hash
            && pair[0].state_root == pair[1].state_root
    }));

    if rotate_member_five {
        std::fs::remove_dir_all(root).unwrap();
        return;
    }

    // A certificate applied by fewer than q validators is not product final.
    // The other q validators can therefore certify a canonical block without
    // that speculative effect. The minority validator must be able to follow
    // the certified chain while retaining the full certificate for ordered
    // recovery; otherwise one withheld apply strands an honest replica.
    let minority_input = terminal_ledgers[0]
        .owned_objects
        .iter()
        .find(|object| object.owner_pubkey_hex == owner_pubkey_hex && object.value == 9 + CERT_FEE)
        .cloned()
        .expect("minority FastPay input");
    let mut minority_order = postfiat_types::OwnedUnwrapOrderV3 {
        domain: committee.certificate_domain(),
        recovery: postfiat_types::FastPayOrderRecoveryV1 {
            owner_key_epoch: None,
            schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
            committee_epoch: committee.committee_epoch,
            lock_id: "00".repeat(48),
            valid_from_height: proposal.block_height,
            expires_at_height: proposal.block_height + 4,
            recovery_closes_at_height: proposal.block_height + 8,
        },
        inputs: vec![postfiat_types::OwnedObjectRef {
            id: minority_input.id.clone(),
            version: minority_input.version,
        }],
        to_address: "pf-minority-unwrap-recipient".to_string(),
        amount: 9,
        asset: minority_input.asset.clone(),
        fee: CERT_FEE,
        nonce: 2,
        memos: Vec::new(),
    };
    minority_order.recovery.lock_id = postfiat_types::fastpay_unwrap_lock_id_v1(&minority_order);
    let minority_owner_signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
        &owner.private_key,
        &postfiat_execution::owned_unwrap_v3_signing_bytes(&minority_order),
        postfiat_execution::OWNED_UNWRAP_CONTEXT_V3,
    )
    .expect("sign minority FastPay order");
    let minority_signed = postfiat_types::SignedOwnedUnwrapOrderV3 {
        order: minority_order.clone(),
        owner_pubkey_hex: owner_pubkey_hex.clone(),
        owner_signature_hex: postfiat_crypto_provider::bytes_to_hex(&minority_owner_signature),
    };
    let minority_signed_json =
        serde_json::to_string(&minority_signed).expect("minority signed order JSON");
    let minority_votes = data_dirs
        .iter()
        .zip(&validators)
        .take(committee.quorum)
        .map(|(data_dir, validator)| {
            serde_json::from_str::<postfiat_types::OwnedUnwrapVote>(
                &owned_unwrap_sign_v3(
                    NodeOptions {
                        data_dir: data_dir.clone(),
                    },
                    &minority_signed_json,
                    validator,
                )
                .expect("minority FastPay vote"),
            )
            .expect("decode minority FastPay vote")
        })
        .collect::<Vec<_>>();
    let minority_certificate = postfiat_types::OwnedUnwrapCertificateV3 {
        order: minority_order,
        owner_pubkey_hex: owner_pubkey_hex.clone(),
        owner_signature_hex: minority_signed.owner_signature_hex,
        votes: minority_votes,
    };
    let minority_certificate_json =
        serde_json::to_string(&minority_certificate).expect("minority FastPay certificate JSON");
    let minority_direct_crash_seed_dir = root.join("minority-direct-journal-crash-seed");
    copy_fastpay_node_dir(&data_dirs[5], &minority_direct_crash_seed_dir);
    let minority_pre_apply_ledger = NodeStore::new(&data_dirs[5])
        .read_ledger()
        .expect("minority pre-apply ledger");
    owned_unwrap_apply_v3(
        NodeOptions {
            data_dir: data_dirs[5].clone(),
        },
        &minority_certificate_json,
        &validators[5],
    )
    .expect("one validator applies non-final FastPay certificate");
    let minority_applied_ledger = NodeStore::new(&data_dirs[5])
        .read_ledger()
        .expect("minority FastPay unwrap ledger");
    assert!(minority_applied_ledger
        .owned_objects
        .iter()
        .all(|object| object.id != minority_input.id));
    assert_eq!(
        minority_applied_ledger
            .account(&minority_signed.order.to_address)
            .expect("minority unwrap recipient")
            .balance,
        9
    );
    std::fs::copy(
        data_dirs[5].join(FASTPAY_SPECULATIVE_JOURNAL_FILE),
        minority_direct_crash_seed_dir.join(FASTPAY_SPECULATIVE_JOURNAL_FILE),
    )
    .expect("simulate crash after FastPay inverse journal and before ledger");
    status(NodeOptions {
        data_dir: minority_direct_crash_seed_dir.clone(),
    })
    .expect("restart after FastPay inverse journal persistence");
    assert_eq!(
        NodeStore::new(&minority_direct_crash_seed_dir)
            .read_ledger()
            .expect("journal-only crash ledger"),
        minority_pre_apply_ledger,
        "journal persistence alone must not expose the speculative effect"
    );
    owned_unwrap_apply_v3(
        NodeOptions {
            data_dir: minority_direct_crash_seed_dir.clone(),
        },
        &minority_certificate_json,
        &validators[5],
    )
    .expect("retry after journal-only crash completes the exact effect");
    assert_eq!(
        NodeStore::new(&minority_direct_crash_seed_dir)
            .read_ledger()
            .expect("recovered direct FastPay ledger"),
        minority_applied_ledger
    );
    verify_blocks(NodeOptions {
        data_dir: minority_direct_crash_seed_dir.clone(),
    })
    .expect("replay recovered direct FastPay overlay");
    std::fs::remove_dir_all(minority_direct_crash_seed_dir)
        .expect("cleanup direct FastPay crash seed");
    let minority_fence = minority_applied_ledger
        .fastpay_version_fences
        .last()
        .cloned()
        .expect("minority FastPay fence");
    let mut canonical_effect_order = vec![
        proposal.fastpay_pre_state_effects[0].clone(),
        minority_fence,
    ];
    canonical_effect_order.sort_by(|left, right| left.lock_id.cmp(&right.lock_id));
    validate_fastpay_pre_state_effects(&canonical_effect_order)
        .expect("canonical FastPay effect ordering");
    canonical_effect_order.reverse();
    let reorder_error = validate_fastpay_pre_state_effects(&canonical_effect_order)
        .expect_err("reordered FastPay block evidence must reject");
    assert!(reorder_error.to_string().contains("strictly ordered"));

    let canonical_transaction =
        signed_owned_deposit_for_test(&genesis, &source, owner.public_key.clone(), 3, 5, [93; 32]);
    admit_fastlane_primary_to_mempool(&source_dir, canonical_transaction)
        .expect("admit canonical block after minority FastPay apply");
    let canonical_batch_file = root.join("fastpay-minority-canonical-batch.json");
    create_mempool_batch(MempoolBatchOptions {
        data_dir: source_dir.clone(),
        batch_file: canonical_batch_file.clone(),
        max_transactions: 1,
    })
    .expect("create canonical block after minority FastPay apply");
    let canonical_proposal_file = root.join("fastpay-minority-canonical-proposal.json");
    let canonical_proposal = propose_batch(BatchProposalOptions {
        data_dir: source_dir.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_TRANSPARENT.to_string()),
        batch_file: canonical_batch_file.clone(),
        proposal_file: canonical_proposal_file.clone(),
        view: Some(0),
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .expect("propose canonical block without minority FastPay effect");
    assert!(canonical_proposal.fastpay_pre_state_effects.is_empty());

    let minority_vote_error = create_block_vote(BlockVoteOptions {
        data_dir: data_dirs[5].clone(),
        verify_block_log: true,
        key_file: data_dirs[5].join(VALIDATOR_KEYS_FILE),
        validator_id: Some(validators[5].clone()),
        batch_file: Some(canonical_batch_file.clone()),
        proposal_file: Some(canonical_proposal_file.clone()),
        timeout_certificate_file: None,
        block_height: Some(canonical_proposal.block_height),
        vote_file: root.join("validator-5.minority-omission-vote.json"),
    })
    .expect_err("minority validator must not vote to omit its local FastPay effect");
    assert!(
        minority_vote_error
            .to_string()
            .contains("omitted a locally durable unanchored FastPay effect"),
        "{minority_vote_error}"
    );

    let mut canonical_vote_files = Vec::new();
    for (data_dir, validator) in data_dirs.iter().zip(&validators).take(committee.quorum) {
        let vote_file = root.join(format!("{validator}.minority-canonical-vote.json"));
        create_block_vote(BlockVoteOptions {
            data_dir: data_dir.clone(),
            verify_block_log: true,
            key_file: data_dir.join(VALIDATOR_KEYS_FILE),
            validator_id: Some(validator.clone()),
            batch_file: Some(canonical_batch_file.clone()),
            proposal_file: Some(canonical_proposal_file.clone()),
            timeout_certificate_file: None,
            block_height: Some(canonical_proposal.block_height),
            vote_file: vote_file.clone(),
        })
        .expect("canonical quorum votes without minority FastPay effect");
        canonical_vote_files.push(vote_file);
    }
    let canonical_certificate_file = root.join("fastpay-minority-canonical-certificate.json");
    aggregate_verified_block_certificate(BlockCertificateOptions {
        data_dir: source_dir.clone(),
        verify_block_log: true,
        batch_file: Some(canonical_batch_file.clone()),
        proposal_file: Some(canonical_proposal_file),
        timeout_certificate_file: None,
        block_height: Some(canonical_proposal.block_height),
        vote_files: canonical_vote_files,
        certificate_file: canonical_certificate_file.clone(),
    })
    .expect("certify canonical block without minority FastPay effect");
    let minority_crash_seed_dir = root.join("minority-certified-rollback-crash-seed");
    copy_fastpay_node_dir(&data_dirs[5], &minority_crash_seed_dir);
    for data_dir in &data_dirs {
        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: canonical_batch_file.clone(),
            certificate_file: Some(canonical_certificate_file.clone()),
        })
        .expect("all validators follow canonical block after minority FastPay apply");
        assert_eq!(receipts.len(), 1);
        assert!(receipts[0].accepted, "{receipts:?}");
    }
    let post_minority_ledgers = data_dirs
        .iter()
        .map(|data_dir| {
            NodeStore::new(data_dir)
                .read_ledger()
                .expect("post-minority ledger")
        })
        .collect::<Vec<_>>();
    assert!(post_minority_ledgers
        .windows(2)
        .all(|pair| pair[0] == pair[1]));
    assert!(post_minority_ledgers[5]
        .owned_objects
        .iter()
        .any(|object| object == &minority_input));
    assert!(post_minority_ledgers[5]
        .account(&minority_signed.order.to_address)
        .is_none());

    let minority_terminal_store = NodeStore::new(&data_dirs[5]);
    let minority_terminal_receipts = minority_terminal_store
        .read_receipts()
        .expect("minority terminal receipts");
    let minority_terminal_ordered = minority_terminal_store
        .read_ordered_batches()
        .expect("minority terminal ordered batches");
    let minority_terminal_archive = minority_terminal_store
        .read_batch_archive()
        .expect("minority terminal archive");
    let minority_terminal_blocks = minority_terminal_store
        .read_blocks()
        .expect("minority terminal blocks");
    let minority_terminal_tip = minority_terminal_store
        .read_chain_tip()
        .expect("minority terminal tip");
    let minority_terminal_block = minority_terminal_blocks
        .blocks
        .last()
        .cloned()
        .expect("minority terminal block");
    let minority_terminal_archive_entry = minority_terminal_archive
        .batches
        .last()
        .cloned()
        .expect("minority terminal archive entry");
    let minority_terminal_receipt_delta = receipts_for_block(
        &minority_terminal_receipts,
        &minority_terminal_block.receipt_ids,
    )
    .expect("minority terminal receipt delta");
    let minority_rollback_journal = OrderedCommitDeltaJournal {
        schema: "postfiat-ordered-commit-delta-journal-v1".to_string(),
        height: minority_terminal_block.header.height,
        ledger: Some(post_minority_ledgers[5].clone()),
        governance: None,
        shielded: None,
        bridge: None,
        receipt_delta: minority_terminal_receipt_delta,
        ordered_batch_id: minority_terminal_block.header.batch_id.clone(),
        archive_entry: minority_terminal_archive_entry,
        block: minority_terminal_block,
        validator_registry: None,
    };
    for write_prefix in 0..=9 {
        let crash_dir = root.join(format!("minority-rollback-crash-prefix-{write_prefix}"));
        copy_fastpay_node_dir(&minority_crash_seed_dir, &crash_dir);
        let crash_store = NodeStore::new(&crash_dir);
        crash_store
            .write_ordered_commit_journal(&minority_rollback_journal)
            .expect("write FastPay rollback ordered journal");
        if write_prefix >= 1 {
            crash_store
                .write_ledger(
                    minority_rollback_journal
                        .ledger
                        .as_ref()
                        .expect("FastPay rollback journal ledger"),
                )
                .expect("write FastPay rollback ledger prefix");
        }
        if write_prefix >= 5 {
            for receipt in &minority_rollback_journal.receipt_delta {
                crash_store
                    .append_receipt_record(receipt)
                    .expect("write FastPay rollback receipt prefix");
            }
        }
        if write_prefix >= 6 {
            crash_store
                .append_ordered_batch_record(&minority_rollback_journal.ordered_batch_id)
                .expect("write FastPay rollback ordered-batch prefix");
        }
        if write_prefix >= 7 {
            crash_store
                .append_batch_archive_entry(minority_rollback_journal.archive_entry.clone())
                .expect("write FastPay rollback archive prefix");
        }
        if write_prefix >= 8 {
            crash_store
                .append_block_record(&minority_rollback_journal.block)
                .expect("write FastPay rollback block prefix");
        }
        if write_prefix >= 9 {
            crash_store
                .write_chain_tip(&minority_terminal_tip)
                .expect("write FastPay rollback tip prefix");
        }
        status(NodeOptions {
            data_dir: crash_dir.clone(),
        })
        .expect("recover FastPay rollback ordered journal");
        assert_eq!(
            crash_store.read_ledger().expect("recovered FastPay ledger"),
            post_minority_ledgers[5]
        );
        assert_eq!(
            crash_store
                .read_receipts()
                .expect("recovered FastPay receipts"),
            minority_terminal_receipts
        );
        assert_eq!(
            crash_store
                .read_ordered_batches()
                .expect("recovered FastPay ordered batches"),
            minority_terminal_ordered
        );
        assert_eq!(
            crash_store
                .read_batch_archive()
                .expect("recovered FastPay archive"),
            minority_terminal_archive
        );
        assert_eq!(
            crash_store.read_blocks().expect("recovered FastPay blocks"),
            minority_terminal_blocks
        );
        assert_eq!(
            crash_store.read_chain_tip().expect("recovered FastPay tip"),
            minority_terminal_tip
        );
        verify_blocks(NodeOptions {
            data_dir: crash_dir.clone(),
        })
        .expect("replay recovered FastPay rollback prefix");
        assert!(crash_store
            .read_ordered_commit_journal_raw()
            .expect("read recovered FastPay ordered journal")
            .is_none());
        std::fs::remove_dir_all(crash_dir).expect("cleanup FastPay crash prefix");
    }
    let retained_certificate = owned_certificate_v3(
        NodeOptions {
            data_dir: data_dirs[5].clone(),
        },
        &minority_certificate.order.recovery.lock_id,
    )
    .expect("minority validator retains certificate for ordered recovery");
    assert_eq!(
        serde_json::from_str::<postfiat_types::FastPayCertificateV1>(&retained_certificate)
            .expect("retained minority certificate"),
        postfiat_types::FastPayCertificateV1::Unwrap(minority_certificate)
    );

    let minority_snapshot_dir = root.join("minority-recovery-snapshot");
    let minority_restored_dir = root.join("minority-recovery-restored");
    export_snapshot(SnapshotExportOptions {
        data_dir: data_dirs[5].clone(),
        snapshot_dir: minority_snapshot_dir.clone(),
    })
    .expect("snapshot rolled-back minority recovery evidence");
    import_snapshot(SnapshotImportOptions {
        data_dir: minority_restored_dir.clone(),
        snapshot_dir: minority_snapshot_dir,
        node_id: Some("validator-minority-restored".to_string()),
    })
    .expect("restore rolled-back minority recovery evidence");
    verify_blocks(NodeOptions {
        data_dir: minority_restored_dir.clone(),
    })
    .expect("replay restored minority recovery state");
    assert_eq!(
        load_owned_input_locks_for_test(&minority_restored_dir)
            .expect("restored FastPay input locks"),
        load_owned_input_locks_for_test(&data_dirs[5]).expect("source FastPay input locks")
    );
    assert_eq!(
        serde_json::from_str::<postfiat_types::FastPayCertificateV1>(
            &owned_certificate_v3(
                NodeOptions {
                    data_dir: minority_restored_dir,
                },
                &minority_signed.order.recovery.lock_id,
            )
            .expect("restored minority certificate"),
        )
        .expect("restored minority certificate JSON"),
        postfiat_types::FastPayCertificateV1::Unwrap(
            serde_json::from_str::<postfiat_types::OwnedUnwrapCertificateV3>(
                &minority_certificate_json,
            )
            .expect("minority certificate fixture"),
        )
    );

    std::fs::remove_dir_all(root).expect("cleanup six-validator FastPay anchor test");
}

#[test]
fn owned_apply_uses_public_registry_with_isolated_local_signer() {
    let data_dir = unique_test_dir("postfiat-owned-apply-public-registry");
    std::fs::create_dir_all(&data_dir).expect("create data dir");
    let owner = postfiat_crypto_provider::ml_dsa_65_keygen().expect("owner keygen");
    let owner_pubkey_hex = postfiat_crypto_provider::bytes_to_hex(&owner.public_key);
    let validators: Vec<(String, postfiat_crypto_provider::MlDsa65KeyPair)> = (0..6)
        .map(|index| {
            (
                format!("validator-{index}"),
                postfiat_crypto_provider::ml_dsa_65_keygen().expect("validator keygen"),
            )
        })
        .collect();
    let registry = ValidatorRegistry {
        validators: validators
            .iter()
            .map(|(node_id, keypair)| ValidatorRegistryRecord {
                node_id: node_id.clone(),
                algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
                public_key_hex: postfiat_crypto_provider::bytes_to_hex(&keypair.public_key),
            })
            .collect(),
    };
    write_validator_registry_file(&data_dir.join("validator_registry.json"), &registry)
        .expect("write public registry");
    let local_key = serde_json::json!({
        "validators": [{
            "node_id": "validator-0",
            "algorithm_id": ML_DSA_65_ALGORITHM,
            "public_key_hex": postfiat_crypto_provider::bytes_to_hex(&validators[0].1.public_key),
            "private_key_hex": postfiat_crypto_provider::bytes_to_hex(&validators[0].1.private_key),
        }]
    });
    atomic_write(
        data_dir.join("validator_keys.json"),
        format!(
            "{}\n",
            serde_json::to_string_pretty(&local_key).expect("keys json")
        ),
    )
    .expect("write isolated local signer");
    let genesis = postfiat_types::Genesis::new_with_validator_count("fastpay-registry-test", 6);
    let store = NodeStore::new(&data_dir);
    store.write_genesis(&genesis).expect("write genesis");
    store
        .write_governance(&postfiat_types::GovernanceState::new(6))
        .expect("write governance");
    store
        .write_chain_tip(&postfiat_types::ChainTipState {
            schema: CHAIN_TIP_SCHEMA.to_string(),
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash(&genesis),
            protocol_version: genesis.protocol_version,
            height: 0,
            block_hash: genesis_hash(&genesis),
            state_root: genesis_hash(&genesis),
            ordered_batch_count: 0,
            receipt_count: 0,
            history_base_height: 0,
        })
        .expect("write tip");
    let mut ledger = postfiat_types::LedgerState::empty();
    ledger.owned_objects.push(postfiat_types::OwnedObject {
        owner_address: None,
        id: "registry-object".to_string(),
        version: 1,
        owner_pubkey_hex: owner_pubkey_hex.clone(),
        value: 100,
        asset: "PFT".to_string(),
    });
    store.write_ledger(&ledger).expect("write ledger");

    let order = postfiat_types::OwnedTransferOrder {
        domain: owned_certificate_domain(&data_dir).expect("owned certificate domain"),
        inputs: vec![postfiat_types::OwnedObjectRef {
            id: "registry-object".to_string(),
            version: 1,
        }],
        outputs: vec![postfiat_types::OwnedOutputSpec {
            owner_pubkey_hex: "recipient".to_string(),
            value: 99,
            asset: "PFT".to_string(),
        }],
        fee: 1,
        nonce: 1,
        memos: Vec::new(),
    };
    let signing_bytes = postfiat_execution::owned_transfer_signing_bytes(&order);
    let owner_signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
        &owner.private_key,
        &signing_bytes,
        postfiat_execution::OWNED_TRANSFER_CONTEXT,
    )
    .expect("owner sign");
    let votes = validators
        .iter()
        .skip(1)
        .map(|(validator_id, keypair)| {
            let signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
                &keypair.private_key,
                &signing_bytes,
                postfiat_execution::OWNED_TRANSFER_CONTEXT,
            )
            .expect("validator sign");
            postfiat_types::OwnedTransferVote {
                validator_id: validator_id.clone(),
                signature_hex: postfiat_crypto_provider::bytes_to_hex(&signature),
            }
        })
        .collect();
    let certificate = postfiat_types::OwnedTransferCertificate {
        order,
        owner_pubkey_hex,
        owner_signature_hex: postfiat_crypto_provider::bytes_to_hex(&owner_signature),
        votes,
    };
    let report = owned_apply_report(
        NodeOptions {
            data_dir: data_dir.clone(),
        },
        &serde_json::to_string(&certificate).expect("certificate json"),
    )
    .expect("five-vote certificate applies with isolated local signer");
    assert_eq!(report.validator_count, 6);
    assert_eq!(report.quorum, 5);
    assert_eq!(report.consumed_count, 1);
    assert_eq!(report.created_count, 1);
    let _ = std::fs::remove_dir_all(data_dir);
}

#[test]
fn fastpay_replay_schedules_same_block_object_dependencies_before_lock_id_order() {
    let fence = |lock_id: &str, input_id: &str| postfiat_types::FastPayVersionFenceV1 {
        schema: postfiat_types::FASTPAY_VERSION_FENCE_SCHEMA_V1.to_string(),
        operation: postfiat_types::FastPayOperationKindV1::Unwrap,
        origin: postfiat_types::FastPayFenceOriginV1::Consensusless,
        committee_epoch: 1,
        registry_root: "11".repeat(48),
        lock_id: lock_id.repeat(48),
        inputs: vec![postfiat_types::OwnedObjectRef {
            id: input_id.to_string(),
            version: 1,
        }],
        decision: postfiat_types::FastPayRecoveryDecisionV1::Confirmed {
            order_digest: "22".repeat(48),
            certificate_digest: "33".repeat(48),
        },
        certificate: None,
        decided_at_height: 1,
        next_versions: vec![postfiat_types::OwnedObjectRef {
            id: input_id.to_string(),
            version: 2,
        }],
    };
    let consumer = fence("00", "same-block-change");
    let producer = fence("ff", "prior-block-input");
    let wire_order = vec![&consumer, &producer];
    let mut ledger = postfiat_types::LedgerState::empty();
    ledger.owned_objects.push(postfiat_types::OwnedObject {
        owner_address: None,
        id: "prior-block-input".to_string(),
        version: 1,
        owner_pubkey_hex: "owner".to_string(),
        value: 2,
        asset: postfiat_execution::OWNED_NATIVE_ASSET.to_string(),
    });

    assert_eq!(
        next_replayable_fastpay_effect_index(&ledger, &wire_order),
        Some(1),
        "the producer must run before the lexicographically earlier consumer"
    );

    ledger.owned_objects.clear();
    ledger.owned_objects.push(postfiat_types::OwnedObject {
        owner_address: None,
        id: "same-block-change".to_string(),
        version: 1,
        owner_pubkey_hex: "owner".to_string(),
        value: 1,
        asset: postfiat_execution::OWNED_NATIVE_ASSET.to_string(),
    });
    assert_eq!(
        next_replayable_fastpay_effect_index(&ledger, &wire_order),
        Some(0),
        "the canonical first effect becomes ready after its dependency is produced"
    );

    ledger.owned_objects.clear();
    assert_eq!(
        next_replayable_fastpay_effect_index(&ledger, &wire_order),
        None,
        "missing or cyclic dependencies must fail closed"
    );
}

// Activated storage is essential here: legacy JSON fixtures cannot detect a
// signed acknowledgement whose effect never reaches the business read view.
pub(super) fn active_fastpay_certify(
    data_dir: &Path,
    root: &Path,
    batch_file: PathBuf,
) -> (PathBuf, BlockProposalFile) {
    let data_dir = data_dir.to_path_buf();
    let validators = local_validator_ids(6).unwrap();
    let height = NodeStore::new(&data_dir).read_chain_tip().unwrap().height + 1;
    let proposer = block_proposer(BlockProposerOptions {
        data_dir: data_dir.clone(),
        block_height: height,
        view: 0,
    })
    .unwrap()
    .proposer;
    let proposal_file = root.join("proposal.json");
    let proposal = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: false,
        batch_kind: None,
        batch_file: batch_file.clone(),
        proposal_file: proposal_file.clone(),
        view: Some(0),
        timeout_certificate_file: None,
        key_file: Some(data_dir.join(VALIDATOR_KEYS_FILE)),
        validator_id: Some(proposer.clone()),
    })
    .expect("propose anomaly-bearing state");
    let mut vote_files = Vec::new();
    for validator in &validators {
        let vote_file = root.join(format!("{validator}.vote.json"));
        create_block_vote(BlockVoteOptions {
            data_dir: data_dir.clone(),
            verify_block_log: false,
            key_file: data_dir.join(VALIDATOR_KEYS_FILE),
            validator_id: Some(validator.clone()),
            batch_file: Some(batch_file.clone()),
            proposal_file: Some(proposal_file.clone()),
            timeout_certificate_file: None,
            block_height: Some(proposal.block_height),
            vote_file: vote_file.clone(),
        })
        .expect("create transport certificate vote");
        vote_files.push(vote_file);
    }
    let certificate_file = root.join("certificate.json");
    let mut certificate = aggregate_block_certificate(BlockCertificateOptions {
        data_dir: data_dir.clone(),
        verify_block_log: false,
        batch_file: Some(batch_file.clone()),
        proposal_file: Some(proposal_file),
        timeout_certificate_file: None,
        block_height: Some(proposal.block_height),
        vote_files,
        certificate_file: certificate_file.clone(),
    })
    .expect("aggregate transport certificate");

    let consensus_proposal = create_consensus_v2_proposal_for_block(
        &data_dir,
        &proposal,
        None,
        &data_dir.join(VALIDATOR_KEYS_FILE),
    )
    .expect("create consensus v2 proposal");
    // The fixture holds all test keys. Construct all six cryptographic votes;
    // production local anti-double-vote state deliberately authorizes one key.
    let sign_votes = |phase| {
        read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE))
            .unwrap()
            .validators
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
                        algorithm_id: ML_DSA_65_ALGORITHM.into(),
                        signer: key.node_id.clone(),
                        public_key_hex: key.public_key_hex.clone(),
                        signature_hex: "00".into(),
                    },
                };
                vote.signature.signature_hex = bytes_to_hex(
                    &ml_dsa_65_sign_with_context(
                        &hex_to_bytes(&key.private_key_hex).unwrap(),
                        &postfiat_ordering_fast::consensus_v2_vote_signing_bytes(&vote).unwrap(),
                        postfiat_ordering_fast::CONSENSUS_V2_VOTE_CONTEXT,
                    )
                    .unwrap(),
                );
                vote
            })
            .collect()
    };
    let prepare_votes = sign_votes(postfiat_types::ConsensusV2Phase::Prepare);
    let prepare_qc = certify_and_persist_consensus_v2_votes(
        &data_dir,
        consensus_proposal.round,
        postfiat_types::ConsensusV2Phase::Prepare,
        Some(consensus_proposal.block.clone()),
        prepare_votes,
    )
    .expect("prepare QC");
    let precommit_votes = sign_votes(postfiat_types::ConsensusV2Phase::Precommit);
    let precommit_qc = certify_and_persist_consensus_v2_votes(
        &data_dir,
        consensus_proposal.round,
        postfiat_types::ConsensusV2Phase::Precommit,
        Some(consensus_proposal.block.clone()),
        precommit_votes,
    )
    .expect("precommit QC");
    certificate.consensus_v2_commit = Some(
        assemble_consensus_v2_commit(
            &data_dir,
            &proposal,
            consensus_proposal,
            None,
            prepare_qc,
            precommit_qc,
        )
        .expect("assemble consensus v2 commit"),
    );
    write_block_certificate_file(&certificate_file, &certificate)
        .expect("write complete external certificate");
    (certificate_file, proposal)
}

pub(super) fn active_fastpay_fixture() -> (
    PathBuf,
    Vec<PathBuf>,
    postfiat_crypto_provider::MlDsa65KeyPair,
) {
    active_fastpay_fixture_with_accounts(unique_test_dir("postfiat-fastpay-active-storage"), 0)
}

pub(super) fn active_fastpay_fixture_with_accounts(
    root: PathBuf,
    extra_accounts: usize,
) -> (
    PathBuf,
    Vec<PathBuf>,
    postfiat_crypto_provider::MlDsa65KeyPair,
) {
    active_fastpay_fixture_with_value(root, extra_accounts, ACTIVE_INPUT)
}

pub(super) fn active_fastpay_fixture_with_value(
    root: PathBuf,
    extra_accounts: usize,
    input_value: u64,
) -> (
    PathBuf,
    Vec<PathBuf>,
    postfiat_crypto_provider::MlDsa65KeyPair,
) {
    active_fastpay_fixture_with_rotation(root, extra_accounts, input_value, true)
}

fn active_fastpay_fixture_with_rotation(
    root: PathBuf,
    extra_accounts: usize,
    input_value: u64,
    rotate_member_five: bool,
) -> (
    PathBuf,
    Vec<PathBuf>,
    postfiat_crypto_provider::MlDsa65KeyPair,
) {
    let data_dir = root.join("validator-0");
    init_consensus_v2(InitConsensusV2Options {
        data_dir: data_dir.clone(),
        chain_id: "fastpay-active-storage-test".into(),
        node_id: "validator-0".into(),
        validator_count: 6,
        activation_height: 1,
        storage_activation_height: Some(1),
    })
    .unwrap();
    let store = NodeStore::new(&data_dir);
    let genesis = store.read_genesis().unwrap();
    let governance = store.read_governance().unwrap();
    let mut ledger = store.read_ledger().unwrap();
    for index in 0..extra_accounts {
        ledger.accounts.push(postfiat_types::Account {
            address: format!("pf{index:040x}"),
            root_authority: None,
            balance: 0,
            sequence: 0,
            public_key_hex: None,
            flags: 0,
        });
    }
    let mut keys = read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).unwrap();
    ledger.fastpay_recovery_policy = Some(postfiat_types::FastPayRecoveryPolicyV1 {
        retired_schemes: Default::default(),
        schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
        activation_height: 1,
        max_validity_blocks: 20,
        max_recovery_blocks: 20,
    });
    ledger.fastpay_recovery_committees.push(
        postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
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
        .unwrap(),
    );
    let mut registry =
        read_validator_registry_file(&data_dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    if rotate_member_five {
        let replacement = ml_dsa_65_keygen_from_seed(&[91; 32]);
        registry
            .validators
            .iter_mut()
            .find(|v| v.node_id == "validator-5")
            .unwrap()
            .public_key_hex = bytes_to_hex(&replacement.public_key);
        let key = keys
            .validators
            .iter_mut()
            .find(|v| v.node_id == "validator-5")
            .unwrap();
        key.public_key_hex = bytes_to_hex(&replacement.public_key);
        key.private_key_hex = bytes_to_hex(&replacement.private_key);
        write_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE), &keys).unwrap();
        write_validator_registry_file(&data_dir.join(VALIDATOR_REGISTRY_FILE), &registry).unwrap();
    }
    let owner = ml_dsa_65_keygen_from_seed(&[80; 32]);
    ledger
        .accounts
        .iter_mut()
        .find(|a| a.balance >= input_value)
        .unwrap()
        .balance -= input_value;
    ledger.owned_objects.push(postfiat_types::OwnedObject {
        owner_address: None,
        id: "active-fastpay-input".into(),
        version: 1,
        owner_pubkey_hex: bytes_to_hex(&owner.public_key),
        value: input_value,
        asset: "PFT".into(),
    });
    store.write_ledger(&ledger).unwrap();
    let fixture_dir = data_dir.join("fastpay-fixture-generation");
    let target = store.open_transactional_store_at(&fixture_dir).unwrap();
    let initial = store.transactional_store().unwrap();
    let tip = store.read_chain_tip().unwrap();
    let commitment = postfiat_storage::OrderedHistoryCommitment::genesis(
        &genesis.chain_id,
        &genesis_hash(&genesis),
        genesis.protocol_version,
    )
    .unwrap();

    let shielded = store.read_shielded().unwrap();
    let bridge = store.read_bridge().unwrap();
    let node_state = store.read_node_state().unwrap();

    drop(initial);
    let additional = [postfiat_storage::transactional::NamedStateValue {
        domain: "validator_registry".to_owned(),
        canonical_bytes: serde_json::to_vec(&registry).unwrap(),
    }];
    target
        .initialize_with_activation(
            &tip,
            &commitment,
            postfiat_storage::CurrentStateUpdate {
                ledger: Some(&ledger),
                governance: Some(&governance),
                shielded: Some(&shielded),
                bridge: Some(&bridge),
                node_state: Some(&node_state),
                additional: &additional,
            },
            Some(1),
        )
        .unwrap();
    let packet = hash_hex("postfiat.test.historical-fixture", b"checkpoint");
    target.verify_and_bind_migration(&packet).unwrap();
    drop(target);
    store
        .publish_transactional_generation(&fixture_dir, &packet)
        .unwrap();
    let batch_file = root.join("initial-batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pffastpayanchor00000000000000000000000001".into(),
        amount: 1,
        batch_file: batch_file.clone(),
    })
    .unwrap();
    let (certificate_file, _) = active_fastpay_certify(&data_dir, &root, batch_file.clone());
    apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file,
        certificate_file: Some(certificate_file),
    })
    .unwrap();
    assert!(store.transactional_storage_active().unwrap());
    verify_finalized_checkpoint(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .unwrap();
    let snapshot_dir = root.join("initial-snapshot");
    export_snapshot_from_finalized_checkpoint(SnapshotExportOptions {
        data_dir: data_dir.clone(),
        snapshot_dir: snapshot_dir.clone(),
    })
    .unwrap();
    let mut dirs = vec![data_dir.clone()];
    for index in 1..6 {
        let dir = root.join(format!("validator-{index}"));
        import_snapshot_from_finalized_checkpoint(SnapshotImportOptions {
            data_dir: dir.clone(),
            snapshot_dir: snapshot_dir.clone(),
            node_id: Some(format!("validator-{index}")),
        })
        .unwrap();
        write_validator_key_file(&dir.join(VALIDATOR_KEYS_FILE), &keys).unwrap();
        dirs.push(dir);
    }
    (root, dirs, owner)
}

fn active_fastpay_order(dirs: &[PathBuf], value: u64) -> postfiat_types::OwnedTransferOrderV3 {
    let ledger = NodeStore::new(&dirs[0]).read_ledger().unwrap();
    let committee = &ledger.fastpay_recovery_committees[0];
    postfiat_types::OwnedTransferOrderV3 {
        domain: committee.certificate_domain(),
        recovery: postfiat_types::FastPayOrderRecoveryV1 {
            owner_key_epoch: None,
            schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
            committee_epoch: 1,
            lock_id: "00".repeat(48),
            valid_from_height: 1,
            expires_at_height: 10,
            recovery_closes_at_height: 20,
        },
        inputs: vec![postfiat_types::OwnedObjectRef {
            id: "active-fastpay-input".into(),
            version: 1,
        }],
        outputs: vec![postfiat_types::OwnedOutputSpec {
            owner_pubkey_hex: bytes_to_hex(&ml_dsa_65_keygen_from_seed(&[81; 32]).public_key),
            value: value - CERT_FEE,
            asset: "PFT".into(),
        }],
        fee: CERT_FEE,
        nonce: 42,
        memos: Vec::new(),
    }
}

fn active_fastpay_signed_order(
    dirs: &[PathBuf],
    owner: &postfiat_crypto_provider::MlDsa65KeyPair,
) -> postfiat_types::SignedOwnedTransferOrderV3 {
    let mut order = active_fastpay_order(dirs, ACTIVE_INPUT);
    order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
    postfiat_types::SignedOwnedTransferOrderV3 {
        owner_pubkey_hex: bytes_to_hex(&owner.public_key),
        owner_signature_hex: bytes_to_hex(
            &ml_dsa_65_sign_with_context(
                &owner.private_key,
                &postfiat_execution::owned_transfer_v3_signing_bytes(&order),
                postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            )
            .unwrap(),
        ),
        order,
    }
}

pub(super) fn active_fastpay_transfer(
    dirs: &[PathBuf],
    owner: &postfiat_crypto_provider::MlDsa65KeyPair,
) -> postfiat_types::OwnedTransferCertificateV3 {
    let signed = active_fastpay_signed_order(dirs, owner);
    let json = serde_json::to_string(&signed).unwrap();
    let votes = dirs
        .iter()
        .take(5)
        .enumerate()
        .map(|(i, dir)| {
            serde_json::from_str(
                &owned_sign_v3(
                    NodeOptions {
                        data_dir: dir.clone(),
                    },
                    &json,
                    &format!("validator-{i}"),
                )
                .unwrap(),
            )
            .unwrap()
        })
        .collect();
    assert!(owned_sign_v3(
        NodeOptions {
            data_dir: dirs[5].clone()
        },
        &json,
        "validator-5"
    )
    .is_err());
    postfiat_types::OwnedTransferCertificateV3 {
        order: signed.order,
        owner_pubkey_hex: signed.owner_pubkey_hex,
        owner_signature_hex: signed.owner_signature_hex,
        votes,
    }
}

#[test]
fn fastpay_active_storage_transfer_restart_and_six_validator_anchor() {
    let (root, dirs, owner) = active_fastpay_fixture();
    let certificate = active_fastpay_transfer(&dirs, &owner);
    let cert_json = serde_json::to_string(&certificate).unwrap();
    let mut expected = postfiat_execution::owned_transfer_output_objects(
        &certificate.owner_pubkey_hex,
        certificate.order.nonce,
        &certificate.order.outputs,
    );
    for (index, dir) in dirs.iter().take(5).enumerate() {
        let store = NodeStore::new(dir);
        let canonical = store.read_ledger().unwrap();
        let tip = store.read_chain_tip().unwrap();
        let options = NodeOptions {
            data_dir: dir.clone(),
        };
        let ack =
            owned_apply_v3(options.clone(), &cert_json, &format!("validator-{index}")).unwrap();
        assert_same_fastpay_ack_effect(
            &ack,
            &owned_apply_v3(options.clone(), &cert_json, &format!("validator-{index}")).unwrap(),
        );
        let view = read_fastpay_ledger(&NodeStore::new(dir)).unwrap();
        assert_eq!(view.owned_objects, expected);
        assert_eq!(store.read_ledger().unwrap(), canonical);
        assert_eq!(store.read_chain_tip().unwrap(), tip);
        assert_eq!(
            owned_objects(OwnedObjectsOptions {
                data_dir: dir.clone(),
                owner_public_key_hex: expected[0].owner_pubkey_hex.clone(),
                asset: None,
                limit: None,
                cursor: None,
                omit_owner_keys: false,
                include_inventory_revision: false,
                max_page_bytes: None,
            })
            .unwrap()
            .objects,
            expected
                .iter()
                .cloned()
                .map(|object| OwnedObjectsRow::from_object(object, false))
                .collect::<Vec<_>>()
        );
        verify_finalized_checkpoint(options).unwrap();
    }
    // Missing/forged evidence and a journal from another tip cannot publish a
    // partial view. Old-format single-effect journals remain recoverable.
    let _ = fastpay_wal_export_v1(NodeOptions {
        data_dir: dirs[0].clone(),
    })
    .unwrap();
    let _ = std::fs::remove_file(dirs[0].join(FASTPAY_SPECULATIVE_WAL_FILE));
    let journal_path = dirs[0].join(FASTPAY_SPECULATIVE_JOURNAL_FILE);
    let original = std::fs::read(&journal_path).unwrap();
    let value: serde_json::Value = serde_json::from_slice(&original).unwrap();
    for attack in ["future", "different-root", "forged-vote", "missing-input"] {
        let mut tampered = value.clone();
        match attack {
            "future" => tampered["effects"][0]["retained_tip"]["height"] = 2.into(),
            "different-root" => {
                tampered["effects"][0]["retained_tip"]["state_root"] = "00".repeat(48).into()
            }
            "forged-vote" => {
                tampered["effects"][0]["fence"]["certificate"]["certificate"]["votes"][0]
                    ["signature_hex"] = "00".into()
            }
            _ => {
                tampered["effects"][0]["fence"]["certificate"]["certificate"]["order"]["inputs"]
                    [0]["id"] = "missing".into()
            }
        }
        atomic_write(&journal_path, serde_json::to_vec(&tampered).unwrap()).unwrap();
        assert!(
            read_fastpay_ledger(&NodeStore::new(&dirs[0])).is_err(),
            "{attack}"
        );
    }
    let mut legacy = value;
    legacy["effects"][0]
        .as_object_mut()
        .unwrap()
        .remove("retained_tip");
    atomic_write(&journal_path, serde_json::to_vec(&legacy).unwrap()).unwrap();
    assert_eq!(
        read_fastpay_ledger(&NodeStore::new(&dirs[0]))
            .unwrap()
            .owned_objects,
        expected
    );
    atomic_write(&journal_path, original).unwrap();
    let snapshot_dir = root.join("pending-snapshot");
    export_snapshot_from_finalized_checkpoint(SnapshotExportOptions {
        data_dir: dirs[0].clone(),
        snapshot_dir: snapshot_dir.clone(),
    })
    .unwrap();
    let restored = root.join("restored-pending");
    import_snapshot_from_finalized_checkpoint(SnapshotImportOptions {
        data_dir: restored.clone(),
        snapshot_dir,
        node_id: None,
    })
    .unwrap();
    assert_eq!(
        read_fastpay_ledger(&NodeStore::new(&restored))
            .unwrap()
            .owned_objects,
        expected
    );
    // A dependent transfer intentionally sorts before its producer in the
    // canonical journal. Replay must follow dependencies and preserve undo order.
    let child_owner = ml_dsa_65_keygen_from_seed(&[81; 32]);
    let mut child = certificate.order.clone();
    child.inputs = vec![postfiat_types::OwnedObjectRef {
        id: expected[0].id.clone(),
        version: 1,
    }];
    child.outputs[0].value -= child.fee;
    child.outputs[0].owner_pubkey_hex = bytes_to_hex(&owner.public_key);
    for nonce in 100..10_000 {
        child.nonce = nonce;
        child.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&child);
        if child.recovery.lock_id < certificate.order.recovery.lock_id {
            break;
        }
    }
    assert!(child.recovery.lock_id < certificate.order.recovery.lock_id);
    let signed = postfiat_types::SignedOwnedTransferOrderV3 {
        owner_pubkey_hex: bytes_to_hex(&child_owner.public_key),
        owner_signature_hex: bytes_to_hex(
            &ml_dsa_65_sign_with_context(
                &child_owner.private_key,
                &postfiat_execution::owned_transfer_v3_signing_bytes(&child),
                postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            )
            .unwrap(),
        ),
        order: child.clone(),
    };
    let votes = dirs
        .iter()
        .take(5)
        .enumerate()
        .map(|(index, dir)| {
            serde_json::from_str(
                &owned_sign_v3(
                    NodeOptions {
                        data_dir: dir.clone(),
                    },
                    &serde_json::to_string(&signed).unwrap(),
                    &format!("validator-{index}"),
                )
                .unwrap(),
            )
            .unwrap()
        })
        .collect();
    let child = postfiat_types::OwnedTransferCertificateV3 {
        order: child,
        owner_pubkey_hex: signed.owner_pubkey_hex,
        owner_signature_hex: signed.owner_signature_hex,
        votes,
    };
    expected = postfiat_execution::owned_transfer_output_objects(
        &child.owner_pubkey_hex,
        child.order.nonce,
        &child.order.outputs,
    );
    for (index, dir) in dirs.iter().take(5).enumerate() {
        owned_apply_v3(
            NodeOptions {
                data_dir: dir.clone(),
            },
            &serde_json::to_string(&child).unwrap(),
            &format!("validator-{index}"),
        )
        .unwrap();
        assert_eq!(
            read_fastpay_ledger(&NodeStore::new(dir))
                .unwrap()
                .owned_objects,
            expected
        );
    }
    // The effects now live in the v2 WAL. A WAL that lost its last whole
    // record must not publish a partial view either.
    let wal_path = dirs[0].join(FASTPAY_SPECULATIVE_WAL_FILE);
    let wal = std::fs::read(&wal_path).unwrap();
    let magic = 0x5046_5732u32.to_le_bytes();
    let last_frame = wal
        .windows(4)
        .rposition(|window| window == magic)
        .expect("a WAL frame");
    assert!(last_frame > 0, "two effects, two frames");
    atomic_write(&wal_path, &wal[..last_frame]).unwrap();
    assert!(
        read_fastpay_ledger(&NodeStore::new(&dirs[0])).is_err(),
        "a WAL without its last effect was accepted"
    );
    atomic_write(&wal_path, wal).unwrap();
    assert!(read_fastpay_ledger(&NodeStore::new(&dirs[0])).is_ok());
    // The same for the exported v1 journal.
    let _ = fastpay_wal_export_v1(NodeOptions {
        data_dir: dirs[0].clone(),
    })
    .unwrap();
    std::fs::remove_file(&wal_path).unwrap();
    let original = std::fs::read(&journal_path).unwrap();
    let mut missing: serde_json::Value = serde_json::from_slice(&original).unwrap();
    assert_eq!(
        missing["effects"][0]["fence"]["lock_id"],
        child.order.recovery.lock_id
    );
    missing["effects"].as_array_mut().unwrap().pop();
    atomic_write(&journal_path, serde_json::to_vec(&missing).unwrap()).unwrap();
    assert!(read_fastpay_ledger(&NodeStore::new(&dirs[0])).is_err());
    atomic_write(&journal_path, original).unwrap();
    let batch_file = root.join("anchor-batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: dirs[0].clone(),
        key_file: None,
        to: "pffastpayanchor00000000000000000000000001".into(),
        amount: 1,
        batch_file: batch_file.clone(),
    })
    .unwrap();
    let (cert_file, proposal) = active_fastpay_certify(&dirs[0], &root, batch_file.clone());
    assert_eq!(proposal.fastpay_pre_state_effects.len(), 2);
    for dir in &dirs {
        apply_batch(ApplyBatchOptions {
            data_dir: dir.clone(),
            batch_file: batch_file.clone(),
            certificate_file: Some(cert_file.clone()),
        })
        .unwrap();
        let store = NodeStore::new(dir);
        assert_eq!(store.read_ledger().unwrap().owned_objects, expected);
        assert_eq!(
            read_fastpay_ledger(&store).unwrap(),
            store.read_ledger().unwrap()
        );
        assert_eq!(
            store.read_chain_tip().unwrap(),
            NodeStore::new(&dirs[0]).read_chain_tip().unwrap()
        );
        verify_finalized_checkpoint(NodeOptions {
            data_dir: dir.clone(),
        })
        .unwrap();
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn fastpay_active_storage_minority_omission_then_unwrap_at_later_height() {
    let (root, dirs, owner) = active_fastpay_fixture();
    let certificate = active_fastpay_transfer(&dirs, &owner);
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
    assert!(create_block_vote(BlockVoteOptions {
        data_dir: dirs[0].clone(),
        verify_block_log: false,
        key_file: dirs[0].join(VALIDATOR_KEYS_FILE),
        validator_id: Some("validator-0".into()),
        batch_file: Some(batch_file.clone()),
        proposal_file: Some(root.join("proposal.json")),
        timeout_certificate_file: None,
        block_height: Some(2),
        vote_file: root.join("must-reject.vote.json"),
    })
    .is_err());
    for dir in &dirs {
        apply_batch(ApplyBatchOptions {
            data_dir: dir.clone(),
            batch_file: batch_file.clone(),
            certificate_file: Some(cert_file.clone()),
        })
        .unwrap();
        let store = NodeStore::new(dir);
        assert_eq!(
            read_fastpay_ledger(&store).unwrap(),
            store.read_ledger().unwrap()
        );
        assert_eq!(
            store.read_ledger().unwrap().owned_objects[0].id,
            "active-fastpay-input"
        );
    }
    // A later local application must use its real retained tip, not valid_from.
    // Use the untouched input on other nodes: node 0 retains the competing lock.
    let mut order = postfiat_types::OwnedUnwrapOrderV3 {
        domain: certificate.order.domain.clone(),
        recovery: certificate.order.recovery.clone(),
        inputs: certificate.order.inputs.clone(),
        to_address: "pfactiveunwraprecipient00000000000000001".into(),
        amount: ACTIVE_INPUT - CERT_FEE,
        fee: CERT_FEE,
        asset: "PFT".into(),
        nonce: 43,
        memos: Vec::new(),
    };
    order.recovery.lock_id = postfiat_types::fastpay_unwrap_lock_id_v1(&order);
    let signature = bytes_to_hex(
        &ml_dsa_65_sign_with_context(
            &owner.private_key,
            &postfiat_execution::owned_unwrap_v3_signing_bytes(&order),
            postfiat_execution::OWNED_UNWRAP_CONTEXT_V3,
        )
        .unwrap(),
    );
    let signed = postfiat_types::SignedOwnedUnwrapOrderV3 {
        order: order.clone(),
        owner_pubkey_hex: bytes_to_hex(&owner.public_key),
        owner_signature_hex: signature.clone(),
    };
    // The existing transfer locks correctly prohibit signing a conflicting unwrap.
    assert!(owned_unwrap_sign_v3(
        NodeOptions {
            data_dir: dirs[0].clone()
        },
        &serde_json::to_string(&signed).unwrap(),
        "validator-0"
    )
    .is_err());
    // Build fixture votes directly to test certified execution independently of
    // the previously established local signing locks.
    let keys = read_validator_key_file(&dirs[0].join(VALIDATOR_KEYS_FILE)).unwrap();
    let votes = keys
        .validators
        .iter()
        .take(5)
        .map(|key| {
            let signature = ml_dsa_65_sign_with_context(
                &hex_to_bytes(&key.private_key_hex).unwrap(),
                &postfiat_execution::owned_unwrap_v3_signing_bytes(&order),
                postfiat_execution::OWNED_UNWRAP_CONTEXT_V3,
            )
            .unwrap();
            postfiat_types::OwnedUnwrapVote {
                validator_id: key.node_id.clone(),
                signature_hex: bytes_to_hex(&signature),
            }
        })
        .collect();
    let unwrap = postfiat_types::OwnedUnwrapCertificateV3 {
        order,
        owner_pubkey_hex: signed.owner_pubkey_hex,
        owner_signature_hex: signature,
        votes,
    };
    let store = NodeStore::new(&dirs[1]);
    let before = store.read_ledger().unwrap();
    let options = NodeOptions {
        data_dir: dirs[1].clone(),
    };
    let json = serde_json::to_string(&unwrap).unwrap();
    let ack = owned_unwrap_apply_v3(options.clone(), &json, "validator-1").unwrap();
    assert_same_fastpay_ack_effect(
        &ack,
        &owned_unwrap_apply_v3(options.clone(), &json, "validator-1").unwrap(),
    );
    assert_eq!(
        account(options, &unwrap.order.to_address).unwrap().balance,
        ACTIVE_INPUT - CERT_FEE
    );
    assert!(read_fastpay_ledger(&NodeStore::new(&dirs[1]))
        .unwrap()
        .owned_objects
        .is_empty());
    assert_eq!(store.read_ledger().unwrap(), before);
    let _ = fastpay_wal_export_v1(NodeOptions {
        data_dir: dirs[1].clone(),
    })
    .unwrap();
    let journal: serde_json::Value = serde_json::from_slice(
        &std::fs::read(dirs[1].join(FASTPAY_SPECULATIVE_JOURNAL_FILE)).unwrap(),
    )
    .unwrap();
    assert_eq!(journal["effects"][0]["retained_tip"]["height"], 2);
    assert_eq!(journal["effects"][0]["fence"]["decided_at_height"], 1);
    std::fs::remove_dir_all(root).unwrap();
}

fn assert_same_fastpay_ack_effect(left: &str, right: &str) {
    let mut left: serde_json::Value = serde_json::from_str(left).unwrap();
    let mut right: serde_json::Value = serde_json::from_str(right).unwrap();
    // ML-DSA signatures are randomized; the authenticated terminal fact is stable.
    left.as_object_mut().unwrap().remove("signature_hex");
    right.as_object_mut().unwrap().remove("signature_hex");
    assert_eq!(left, right);
}

#[test]
fn fastpay_v3_transactional_apply_avoids_full_block_scan_and_invalidates_cache() {
    let (root, dirs, owner) = active_fastpay_fixture();
    let cert1 = active_fastpay_transfer(&dirs, &owner);
    let cert1_json = serde_json::to_string(&cert1).unwrap();
    for (index, dir) in dirs.iter().take(5).enumerate() {
        let store = NodeStore::new(dir);
        let tx_store = store.transactional_store().unwrap();
        let scans_before = tx_store.work_counters().full_history_scans;
        owned_apply_v3(
            NodeOptions {
                data_dir: dir.clone(),
            },
            &cert1_json,
            &format!("validator-{index}"),
        )
        .unwrap();
        let scans_after = tx_store.work_counters().full_history_scans;
        assert_eq!(
            scans_after, scans_before,
            "transactional owned_apply_v3 must not scan full block history"
        );
    }

    // Chain a second transfer spending the output created by cert1 (hits in-process cache).
    let recip1 = ml_dsa_65_keygen_from_seed(&[81; 32]);
    let recip2 = ml_dsa_65_keygen_from_seed(&[82; 32]);
    let out1 = postfiat_execution::owned_transfer_output_objects(
        &cert1.owner_pubkey_hex,
        cert1.order.nonce,
        &cert1.order.outputs,
    );
    let mut order2 = postfiat_types::OwnedTransferOrderV3 {
        domain: cert1.order.domain.clone(),
        recovery: postfiat_types::FastPayOrderRecoveryV1 {
            owner_key_epoch: None,
            schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
            committee_epoch: cert1.order.recovery.committee_epoch,
            valid_from_height: cert1.order.recovery.valid_from_height,
            expires_at_height: cert1.order.recovery.expires_at_height,
            recovery_closes_at_height: cert1.order.recovery.recovery_closes_at_height,
            lock_id: String::new(),
        },
        inputs: vec![postfiat_types::OwnedObjectRef {
            id: out1[0].id.clone(),
            version: out1[0].version,
        }],
        outputs: vec![postfiat_types::OwnedOutputSpec {
            owner_pubkey_hex: bytes_to_hex(&recip2.public_key),
            value: out1[0].value - CERT_FEE,
            asset: "PFT".into(),
        }],
        fee: CERT_FEE,
        nonce: 43,
        memos: Vec::new(),
    };
    order2.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order2);
    let signed2 = postfiat_types::SignedOwnedTransferOrderV3 {
        owner_pubkey_hex: bytes_to_hex(&recip1.public_key),
        owner_signature_hex: bytes_to_hex(
            &ml_dsa_65_sign_with_context(
                &recip1.private_key,
                &postfiat_execution::owned_transfer_v3_signing_bytes(&order2),
                postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            )
            .unwrap(),
        ),
        order: order2.clone(),
    };
    let signed2_json = serde_json::to_string(&signed2).unwrap();
    // Explicitly reopen and drop the transactional store between calls so redb
    // updates the database file's mtime/ctime (mirroring sibling RPC traffic),
    // and assert that owned_sign_v3 still hits the in-process FastPay cache
    // rather than reloading the finalized ledger snapshot.
    for dir in dirs.iter().take(5) {
        let reopened = NodeStore::new(dir).transactional_store().unwrap();
        let _ = reopened.meta().unwrap();
    }
    let votes2: Vec<postfiat_types::OwnedTransferVote> = dirs
        .iter()
        .take(5)
        .enumerate()
        .map(|(i, dir)| {
            let vote: postfiat_types::OwnedTransferVote = serde_json::from_str(
                &owned_sign_v3(
                    NodeOptions {
                        data_dir: dir.clone(),
                    },
                    &signed2_json,
                    &format!("validator-{i}"),
                )
                .unwrap(),
            )
            .unwrap();
            let metrics = crate::take_fastpay_rpc_metrics().expect("sign metrics");
            assert_eq!(
                metrics.ledger_cache_hit,
                Some(true),
                "owned_sign_v3 must hit the in-process FastPay cache across redb reopen on validator-{i}"
            );
            vote
        })
        .collect();
    let cert2 = postfiat_types::OwnedTransferCertificateV3 {
        order: order2,
        owner_pubkey_hex: signed2.owner_pubkey_hex,
        owner_signature_hex: signed2.owner_signature_hex,
        votes: votes2,
    };
    let cert2_json = serde_json::to_string(&cert2).unwrap();
    for (index, dir) in dirs.iter().take(5).enumerate() {
        owned_apply_v3(
            NodeOptions {
                data_dir: dir.clone(),
            },
            &cert2_json,
            &format!("validator-{index}"),
        )
        .unwrap();
    }
    let out2 = postfiat_execution::owned_transfer_output_objects(
        &cert2.owner_pubkey_hex,
        cert2.order.nonce,
        &cert2.order.outputs,
    );
    let final_objects = read_fastpay_ledger(&NodeStore::new(&dirs[0]))
        .unwrap()
        .owned_objects;
    assert_eq!(final_objects, out2);

    // Corrupting the speculative journal externally must immediately bust the cache.
    std::fs::write(
        dirs[0].join(FASTPAY_SPECULATIVE_JOURNAL_FILE),
        b"{\"schema\":\"corrupted\"}\n",
    )
    .unwrap();
    assert!(
        owned_sign_v3(
            NodeOptions {
                data_dir: dirs[0].clone(),
            },
            &signed2_json,
            "validator-0",
        )
        .is_err(),
        "corrupted journal must invalidate the in-process FastPay cache"
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// Opens of the transactional database behind `data_dir` so far in this process.
fn fastpay_redb_opens(data_dir: &std::path::Path) -> u64 {
    let db_dir = NodeStore::new(data_dir)
        .transactional_generation_pointer()
        .expect("generation pointer")
        .map(|pointer| pointer.database_directory)
        .unwrap_or_else(|| data_dir.to_path_buf());
    postfiat_storage::transactional::transactional_open_counts_for(&db_dir).database_opens
}

#[test]
fn fastpay_v3_w2_warm_cache_hit_opens_redb_once_torn_wal_tail_and_export_v1() {
    let (root, dirs, owner) = active_fastpay_fixture();
    let cert1 = active_fastpay_transfer(&dirs, &owner);
    let cert1_json = serde_json::to_string(&cert1).unwrap();
    for (index, dir) in dirs.iter().take(5).enumerate() {
        owned_apply_v3(
            NodeOptions {
                data_dir: dir.clone(),
            },
            &cert1_json,
            &format!("validator-{index}"),
        )
        .unwrap();
        assert!(
            dir.join(FASTPAY_SPECULATIVE_WAL_FILE).exists(),
            "transactional apply must write fastpay_speculative_effects_v2.wal"
        );
        assert!(
            dir.join(CHAIN_TIP_GENERATION_SIDECAR_FILE).exists(),
            "transactional apply must maintain chain_tip_generation.v1 sidecar"
        );
    }

    // Build second chained transfer spending cert1's output.
    let recip1 = ml_dsa_65_keygen_from_seed(&[81; 32]);
    let recip2 = ml_dsa_65_keygen_from_seed(&[82; 32]);
    let out1 = postfiat_execution::owned_transfer_output_objects(
        &cert1.owner_pubkey_hex,
        cert1.order.nonce,
        &cert1.order.outputs,
    );
    let mut order2 = postfiat_types::OwnedTransferOrderV3 {
        domain: cert1.order.domain.clone(),
        recovery: postfiat_types::FastPayOrderRecoveryV1 {
            owner_key_epoch: None,
            schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
            committee_epoch: cert1.order.recovery.committee_epoch,
            valid_from_height: cert1.order.recovery.valid_from_height,
            expires_at_height: cert1.order.recovery.expires_at_height,
            recovery_closes_at_height: cert1.order.recovery.recovery_closes_at_height,
            lock_id: String::new(),
        },
        inputs: vec![postfiat_types::OwnedObjectRef {
            id: out1[0].id.clone(),
            version: out1[0].version,
        }],
        outputs: vec![postfiat_types::OwnedOutputSpec {
            owner_pubkey_hex: bytes_to_hex(&recip2.public_key),
            value: out1[0].value - CERT_FEE,
            asset: "PFT".into(),
        }],
        fee: CERT_FEE,
        nonce: 43,
        memos: Vec::new(),
    };
    order2.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order2);
    let signed2 = postfiat_types::SignedOwnedTransferOrderV3 {
        owner_pubkey_hex: bytes_to_hex(&recip1.public_key),
        owner_signature_hex: bytes_to_hex(
            &ml_dsa_65_sign_with_context(
                &recip1.private_key,
                &postfiat_execution::owned_transfer_v3_signing_bytes(&order2),
                postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            )
            .unwrap(),
        ),
        order: order2.clone(),
    };
    let signed2_json = serde_json::to_string(&signed2).unwrap();

    // Warm sign + warm apply hit the ledger cache on all 5 validators, and each call
    // still opens redb exactly once: the lease is taken before the commit lock.
    let votes2: Vec<postfiat_types::OwnedTransferVote> = dirs
        .iter()
        .take(5)
        .enumerate()
        .map(|(i, dir)| {
            let opens_before = fastpay_redb_opens(dir);
            let vote: postfiat_types::OwnedTransferVote = serde_json::from_str(
                &owned_sign_v3(
                    NodeOptions {
                        data_dir: dir.clone(),
                    },
                    &signed2_json,
                    &format!("validator-{i}"),
                )
                .unwrap(),
            )
            .unwrap();
            let metrics = crate::take_fastpay_rpc_metrics().expect("sign metrics");
            assert_eq!(
                metrics.ledger_cache_hit,
                Some(true),
                "warm owned_sign_v3 must hit FastPay ledger cache on validator-{i}"
            );
            assert_eq!(
                fastpay_redb_opens(dir) - opens_before,
                1,
                "warm owned_sign_v3 must open redb once, for its lease, on validator-{i}"
            );
            vote
        })
        .collect();
    let cert2 = postfiat_types::OwnedTransferCertificateV3 {
        order: order2,
        owner_pubkey_hex: signed2.owner_pubkey_hex,
        owner_signature_hex: signed2.owner_signature_hex,
        votes: votes2,
    };
    let cert2_json = serde_json::to_string(&cert2).unwrap();
    for (index, dir) in dirs.iter().take(5).enumerate() {
        let opens_before = fastpay_redb_opens(dir);
        owned_apply_v3(
            NodeOptions {
                data_dir: dir.clone(),
            },
            &cert2_json,
            &format!("validator-{index}"),
        )
        .unwrap();
        let metrics = crate::take_fastpay_rpc_metrics().expect("apply metrics");
        assert_eq!(
            metrics.ledger_cache_hit,
            Some(true),
            "warm owned_apply_v3 must hit FastPay ledger cache on validator-{index}"
        );
        assert_eq!(
            fastpay_redb_opens(dir) - opens_before,
            1,
            "warm owned_apply_v3 must open redb once, for its lease, on validator-{index}"
        );
        assert!(
            metrics.wal_fdatasync_ms.is_some(),
            "warm owned_apply_v3 must record WAL fdatasync timing on validator-{index}"
        );
    }

    // Torn trailing WAL frame recovery: append truncated bytes and corrupt-CRC tail,
    // verify startup recovery truncates cleanly and preserves both committed effects.
    let wal_path = dirs[0].join(FASTPAY_SPECULATIVE_WAL_FILE);
    let clean_len = std::fs::metadata(&wal_path).unwrap().len();
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&wal_path)
            .unwrap();
        // Partial frame header + payload (torn write on power loss)
        f.write_all(&0x5046_5732_u32.to_le_bytes()).unwrap();
        f.write_all(&500_u32.to_le_bytes()).unwrap();
        f.write_all(&0xDEAD_BEEF_u32.to_le_bytes()).unwrap();
        f.write_all(b"partial-torn-tail").unwrap();
    }
    crate::fastpay_recovery_node::invalidate_fastpay_ledger_cache(&dirs[0]);
    let recovered_objects = read_fastpay_ledger(&NodeStore::new(&dirs[0]))
        .unwrap()
        .owned_objects;
    let out2 = postfiat_execution::owned_transfer_output_objects(
        &cert2.owner_pubkey_hex,
        cert2.order.nonce,
        &cert2.order.outputs,
    );
    assert_eq!(recovered_objects, out2);
    assert_eq!(
        std::fs::metadata(&wal_path).unwrap().len(),
        clean_len,
        "torn trailing WAL frame must be truncated back to exact last valid offset"
    );

    // Export v2 WAL back to v1 JSON via rollback command and verify exact equivalence.
    let export_report: serde_json::Value = serde_json::from_str(
        &fastpay_wal_export_v1(NodeOptions {
            data_dir: dirs[0].clone(),
        })
        .unwrap(),
    )
    .unwrap();
    assert_eq!(export_report["exported_effects"], 2);
    let v1_bytes = std::fs::read(dirs[0].join(FASTPAY_SPECULATIVE_JOURNAL_FILE)).unwrap();
    let v1_json: serde_json::Value = serde_json::from_slice(&v1_bytes).unwrap();
    assert_eq!(v1_json["effects"].as_array().unwrap().len(), 2);

    // Removing v2.wal and leaving only exported v1.json must reproduce exact same ledger.
    std::fs::remove_file(&wal_path).unwrap();
    crate::fastpay_recovery_node::invalidate_fastpay_ledger_cache(&dirs[0]);
    assert_eq!(
        read_fastpay_ledger(&NodeStore::new(&dirs[0]))
            .unwrap()
            .owned_objects,
        out2
    );

    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn fastpay_v3_w4_protobuf_v2_wire_budget_lru_fallback_and_cross_codec_equivocation() {
    use crate::fastpay_rpc_v2::{
        decode_fastpay_rpc_v2_frame, dispatch_fastpay_rpc_v2_request,
        encode_fastpay_rpc_v2_request_frame, FastPayRpcV2MethodPayload, FastPayRpcV2Request,
        STATUS_OK, STATUS_ORDER_NOT_CACHED,
    };

    let (root, dirs, owner) = active_fastpay_fixture();
    let base_ledger = read_fastpay_ledger(&NodeStore::new(&dirs[0])).unwrap();
    let input_obj = base_ledger.owned_objects[0].clone();
    let domain = owned_certificate_domain_v3(&dirs[0]).unwrap();
    let payee = ml_dsa_65_keygen_from_seed(&[91; 32]);
    let attacker = ml_dsa_65_keygen_from_seed(&[92; 32]);

    // 2-output transfer (payee + change back to owner) exercises owner_is_change_recipient flag!
    const TWO_OUTPUT_FEE: u64 = 1_300;
    let mut order1 = postfiat_types::OwnedTransferOrderV3 {
        domain: domain.clone(),
        recovery: postfiat_types::FastPayOrderRecoveryV1 {
            owner_key_epoch: None,
            schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
            committee_epoch: 1,
            valid_from_height: 1,
            expires_at_height: 10,
            recovery_closes_at_height: 20,
            lock_id: String::new(),
        },
        inputs: vec![postfiat_types::OwnedObjectRef {
            id: input_obj.id.clone(),
            version: input_obj.version,
        }],
        outputs: vec![
            postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: bytes_to_hex(&payee.public_key),
                value: 40,
                asset: "PFT".into(),
            },
            postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: bytes_to_hex(&owner.public_key),
                value: input_obj.value - 40 - TWO_OUTPUT_FEE,
                asset: "PFT".into(),
            },
        ],
        fee: TWO_OUTPUT_FEE,
        nonce: 77,
        memos: Vec::new(),
    };
    order1.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order1);
    let signed1 = postfiat_types::SignedOwnedTransferOrderV3 {
        owner_pubkey_hex: bytes_to_hex(&owner.public_key),
        owner_signature_hex: bytes_to_hex(
            &ml_dsa_65_sign_with_context(
                &owner.private_key,
                &postfiat_execution::owned_transfer_v3_signing_bytes(&order1),
                postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            )
            .unwrap(),
        ),
        order: order1.clone(),
    };

    // 1. Encode v2 owned_sign_v3 frame: MUST fit inside 7,800 B (<< 14.6 KB initcwnd)!
    let sign_req_frame = encode_fastpay_rpc_v2_request_frame(&FastPayRpcV2Request {
        request_id: 1,
        validator_id: "validator-0".to_string(),
        payload: FastPayRpcV2MethodPayload::OwnedSignV3(signed1.clone()),
    })
    .unwrap();
    assert!(
        sign_req_frame.len() <= 7_800,
        "v2 owned_sign_v3 frame must fit under 7.8 KB (14.6 KB initcwnd), got {} B",
        sign_req_frame.len()
    );
    let decoded_sign_req = decode_fastpay_rpc_v2_frame(&sign_req_frame).unwrap();
    assert_eq!(
        decoded_sign_req.payload,
        FastPayRpcV2MethodPayload::OwnedSignV3(signed1.clone())
    );

    // 2. Sign via v2 Protobuf on all 5 validators.
    let mut votes = Vec::new();
    for (i, dir) in dirs.iter().take(5).enumerate() {
        let resp = dispatch_fastpay_rpc_v2_request(
            dir,
            FastPayRpcV2Request {
                request_id: (i + 1) as u64,
                validator_id: format!("validator-{i}"),
                payload: FastPayRpcV2MethodPayload::OwnedSignV3(signed1.clone()),
            },
        );
        assert_eq!(
            resp.status, STATUS_OK,
            "v2 sign failed: {}",
            resp.error_message
        );
        votes.push(resp.vote.expect("vote"));
    }

    // 3. Cross-codec equivocation refusal: conflicting order spending the SAME input via v1 JSON
    //    MUST be rejected against the exact same durable lock table.
    let mut equivocating = order1.clone();
    equivocating.outputs[0].owner_pubkey_hex = bytes_to_hex(&attacker.public_key);
    equivocating.nonce = 78;
    equivocating.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&equivocating);
    let signed_equiv = postfiat_types::SignedOwnedTransferOrderV3 {
        owner_pubkey_hex: bytes_to_hex(&owner.public_key),
        owner_signature_hex: bytes_to_hex(
            &ml_dsa_65_sign_with_context(
                &owner.private_key,
                &postfiat_execution::owned_transfer_v3_signing_bytes(&equivocating),
                postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            )
            .unwrap(),
        ),
        order: equivocating,
    };
    assert!(
        owned_sign_v3(
            NodeOptions {
                data_dir: dirs[0].clone(),
            },
            &serde_json::to_string(&signed_equiv).unwrap(),
            "validator-0",
        )
        .is_err(),
        "conflicting order via v1 JSON after v2 Protobuf sign must be refused"
    );

    // 4. owned_apply_v3_fast (~16.7 KB votes-only): hits 256-entry LRU on validators 0..3.
    let fast_apply_frame = encode_fastpay_rpc_v2_request_frame(&FastPayRpcV2Request {
        request_id: 10,
        validator_id: "validator-0".to_string(),
        payload: FastPayRpcV2MethodPayload::OwnedApplyV3Fast {
            lock_id: order1.recovery.lock_id.clone(),
            votes: votes.clone(),
        },
    })
    .unwrap();
    assert!(
        fast_apply_frame.len() <= 17_200,
        "v2 owned_apply_v3_fast frame must be <= 17.2 KB, got {} B",
        fast_apply_frame.len()
    );
    for (i, dir) in dirs.iter().take(4).enumerate() {
        let resp = dispatch_fastpay_rpc_v2_request(
            dir,
            FastPayRpcV2Request {
                request_id: (10 + i) as u64,
                validator_id: format!("validator-{i}"),
                payload: FastPayRpcV2MethodPayload::OwnedApplyV3Fast {
                    lock_id: order1.recovery.lock_id.clone(),
                    votes: votes.clone(),
                },
            },
        );
        assert_eq!(
            resp.status, STATUS_OK,
            "fast apply failed: {}",
            resp.error_message
        );
        let metrics = crate::take_fastpay_rpc_metrics().expect("fast apply metrics");
        assert_eq!(metrics.order_lru_hit, Some(true));
    }

    // 5. LRU-miss fallback on validator-4: clear LRU -> OrderNotCached -> full v2 apply succeeds!
    crate::clear_fastpay_signed_order_lru_for_test();
    let miss_resp = dispatch_fastpay_rpc_v2_request(
        &dirs[4],
        FastPayRpcV2Request {
            request_id: 20,
            validator_id: "validator-4".to_string(),
            payload: FastPayRpcV2MethodPayload::OwnedApplyV3Fast {
                lock_id: order1.recovery.lock_id.clone(),
                votes: votes.clone(),
            },
        },
    );
    assert_eq!(miss_resp.status, STATUS_ORDER_NOT_CACHED);
    let cert1 = postfiat_types::OwnedTransferCertificateV3 {
        order: order1,
        owner_pubkey_hex: signed1.owner_pubkey_hex,
        owner_signature_hex: signed1.owner_signature_hex,
        votes,
    };
    let full_resp = dispatch_fastpay_rpc_v2_request(
        &dirs[4],
        FastPayRpcV2Request {
            request_id: 21,
            validator_id: "validator-4".to_string(),
            payload: FastPayRpcV2MethodPayload::OwnedApplyV3Full(cert1),
        },
    );
    assert_eq!(
        full_resp.status, STATUS_OK,
        "full v2 fallback failed: {}",
        full_resp.error_message
    );
    assert_eq!(
        read_fastpay_ledger(&NodeStore::new(&dirs[0]))
            .unwrap()
            .owned_objects,
        read_fastpay_ledger(&NodeStore::new(&dirs[4]))
            .unwrap()
            .owned_objects,
        "fast LRU apply and full fallback apply must produce identical ledger state"
    );

    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn fastpay_v3_votes_only_apply_requires_verified_full_order_on_validator_that_never_saw_it() {
    use crate::fastpay_rpc_v2::{
        decode_fastpay_rpc_v2_frame, dispatch_fastpay_rpc_v2_request,
        encode_fastpay_rpc_v2_request_frame, FastPayRpcV2MethodPayload::*, FastPayRpcV2Request,
        STATUS_INVALID_INPUT, STATUS_OK, STATUS_ORDER_NOT_CACHED,
    };

    // Keep all six eligible, but never send the signing request to the last validator.
    let (root, dirs, owner) = active_fastpay_fixture_with_rotation(
        unique_test_dir("postfiat-fastpay-votes-only"),
        0,
        ACTIVE_INPUT,
        false,
    );
    let (target, signers) = dirs.split_last().unwrap();
    let target_id = format!("validator-{}", signers.len());
    let store = NodeStore::new(target);
    let snapshot = || {
        // A duplicate append can leave the same reconstructed balance and lock set.
        let files = [
            OWNED_LOCKS_FILE,
            OWNED_LOCKS_WAL_FILE,
            FASTPAY_SPECULATIVE_JOURNAL_FILE,
            FASTPAY_SPECULATIVE_WAL_FILE,
        ]
        .map(|name| {
            let path = target.join(name);
            path.try_exists()
                .unwrap()
                .then(|| std::fs::read(path).unwrap())
        });
        (
            store.read_ledger().unwrap(),
            read_fastpay_ledger(&store).unwrap(),
            crate::consensus_artifacts::load_owned_input_locks_for_test(target).unwrap(),
            files,
        )
    };
    let before = snapshot();
    let signed = active_fastpay_signed_order(signers, &owner);
    let votes = signers
        .iter()
        .enumerate()
        .map(|(i, dir)| {
            let response = dispatch_fastpay_rpc_v2_request(
                dir,
                FastPayRpcV2Request {
                    request_id: 1,
                    validator_id: format!("validator-{i}"),
                    payload: OwnedSignV3(signed.clone()),
                },
            );
            assert_eq!(response.status, STATUS_OK, "{}", response.error_message);
            response.vote.unwrap()
        })
        .collect();
    let cert = postfiat_types::OwnedTransferCertificateV3 {
        order: signed.order,
        owner_pubkey_hex: signed.owner_pubkey_hex,
        owner_signature_hex: signed.owner_signature_hex,
        votes,
    };
    assert!(cert.votes.iter().all(|vote| vote.validator_id != target_id));
    let apply = |request_id, payload| {
        let frame = encode_fastpay_rpc_v2_request_frame(&FastPayRpcV2Request {
            request_id,
            validator_id: target_id.clone(),
            payload,
        })
        .unwrap();
        dispatch_fastpay_rpc_v2_request(target, decode_fastpay_rpc_v2_frame(&frame).unwrap())
    };
    let missing = apply(
        2,
        OwnedApplyV3Fast {
            lock_id: cert.order.recovery.lock_id.clone(),
            votes: cert.votes.clone(),
        },
    );
    assert_eq!(missing.status, STATUS_ORDER_NOT_CACHED);
    assert!(missing.apply_outcome.is_none());
    assert_eq!(snapshot(), before);

    // A real signature of the right size, but from a voter instead of the owner.
    let mut invalid = cert.clone();
    invalid.owner_signature_hex = cert.votes[0].signature_hex.clone();
    let rejected = apply(3, OwnedApplyV3Full(invalid));
    assert_eq!(rejected.status, STATUS_INVALID_INPUT);
    assert!(
        rejected.error_message.contains("OwnerAuthFailed"),
        "{}",
        rejected.error_message
    );
    assert!(rejected.apply_outcome.is_none());
    assert_eq!(snapshot(), before);

    let full = apply(4, OwnedApplyV3Full(cert.clone()));
    assert_eq!(full.status, STATUS_OK, "{}", full.error_message);
    assert!(matches!(
        &full.apply_outcome,
        Some(FastPayApplyOutcomeV3::Ack(ack)) if ack.validator_id == target_id
    ));
    let after = snapshot();
    let (canonical, ledger, locks, _) = &after;
    assert_eq!(canonical, &before.0);
    assert_eq!(locks, &before.2);
    assert_eq!(
        ledger.owned_objects,
        postfiat_execution::owned_transfer_output_objects(
            &cert.owner_pubkey_hex,
            cert.order.nonce,
            &cert.order.outputs,
        )
    );
    assert_eq!(ledger.fastpay_version_fences.len(), 1);
    assert_eq!(
        ledger.fastpay_version_fences[0].lock_id,
        cert.order.recovery.lock_id
    );
    let journal =
        crate::fastpay_recovery_node::fastpay_speculative_journal_snapshot_bytes(target).unwrap();
    let journal: serde_json::Value = serde_json::from_slice(&journal).unwrap();
    assert_eq!(journal["effects"].as_array().unwrap().len(), 1);
    assert_eq!(
        journal["effects"][0]["fence"]["lock_id"],
        cert.order.recovery.lock_id
    );

    let replay = apply(5, OwnedApplyV3Full(cert));
    assert_eq!(replay.status, STATUS_OK, "{}", replay.error_message);
    assert_same_fastpay_ack_effect(
        &full.apply_outcome.unwrap().to_json_string().unwrap(),
        &replay.apply_outcome.unwrap().to_json_string().unwrap(),
    );
    assert_eq!(snapshot(), after);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn fastpay_v3_snapshot_sidecar_and_prewarmer_rebuild_cold_cache_with_one_redb_open() {
    let (root, dirs, owner) = active_fastpay_fixture();
    // validator-0 committed block 1 via apply_batch; snapshot sidecar must already exist there.
    assert!(
        dirs[0].join(FASTPAY_LEDGER_SNAPSHOT_SIDECAR_FILE).exists(),
        "committed transactional block on validator-0 must write fastpay_ledger_snapshot.v1.json"
    );
    // Clear in-process RAM cache on validator-0 and prove pre-warmer hydrates block 1 with 0 redb opens.
    crate::invalidate_fastpay_ledger_cache(&dirs[0]);
    assert!(
        crate::prewarm_fastpay_ledger_cache_from_sidecar(&dirs[0]),
        "pre-warmer must hydrate post-block cold cache on validator-0 from snapshot sidecar"
    );
    assert!(!crate::prewarm_fastpay_ledger_cache_from_sidecar(&dirs[0]));

    // Run one transfer across validator-0..4 (validator-1..4 were snapshot-imported so their first
    // cold load seeds their snapshot sidecar too), then clear RAM cache across all 5 validators
    // and verify that pre-warmed (v0..2) and sidecar-hydrated (v3..4) owned_sign_v3 each open
    // redb exactly once, for the lease taken before the commit lock.
    let cert1 = active_fastpay_transfer(&dirs, &owner);
    let cert1_json = serde_json::to_string(&cert1).unwrap();
    for (i, dir) in dirs.iter().take(5).enumerate() {
        owned_apply_v3(
            NodeOptions {
                data_dir: dir.clone(),
            },
            &cert1_json,
            &format!("validator-{i}"),
        )
        .unwrap();
        assert!(
            dir.join(FASTPAY_LEDGER_SNAPSHOT_SIDECAR_FILE).exists(),
            "snapshot sidecar must exist on validator-{i}"
        );
    }

    // Build chained order spending cert1's output.
    let recip1 = ml_dsa_65_keygen_from_seed(&[81; 32]);
    let recip2 = ml_dsa_65_keygen_from_seed(&[82; 32]);
    let out1 = postfiat_execution::owned_transfer_output_objects(
        &cert1.owner_pubkey_hex,
        cert1.order.nonce,
        &cert1.order.outputs,
    );
    let mut order2 = postfiat_types::OwnedTransferOrderV3 {
        domain: cert1.order.domain.clone(),
        recovery: postfiat_types::FastPayOrderRecoveryV1 {
            owner_key_epoch: None,
            schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
            committee_epoch: cert1.order.recovery.committee_epoch,
            valid_from_height: cert1.order.recovery.valid_from_height,
            expires_at_height: cert1.order.recovery.expires_at_height,
            recovery_closes_at_height: cert1.order.recovery.recovery_closes_at_height,
            lock_id: String::new(),
        },
        inputs: vec![postfiat_types::OwnedObjectRef {
            id: out1[0].id.clone(),
            version: out1[0].version,
        }],
        outputs: vec![postfiat_types::OwnedOutputSpec {
            owner_pubkey_hex: bytes_to_hex(&recip2.public_key),
            value: out1[0].value - CERT_FEE,
            asset: "PFT".into(),
        }],
        fee: CERT_FEE,
        nonce: 99,
        memos: Vec::new(),
    };
    order2.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order2);
    let signed2 = postfiat_types::SignedOwnedTransferOrderV3 {
        owner_pubkey_hex: bytes_to_hex(&recip1.public_key),
        owner_signature_hex: bytes_to_hex(
            &ml_dsa_65_sign_with_context(
                &recip1.private_key,
                &postfiat_execution::owned_transfer_v3_signing_bytes(&order2),
                postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            )
            .unwrap(),
        ),
        order: order2,
    };
    let signed2_json = serde_json::to_string(&signed2).unwrap();

    // Simulate fresh rpc-serve / post-block cold RAM cache across all 5 validators.
    for dir in dirs.iter().take(5) {
        crate::invalidate_fastpay_ledger_cache(dir);
    }
    // Pre-warm v0..2 off the hot path; leave v3..4 cold so owned_sign_v3 hydrates them from the
    // snapshot sidecar under its redb lease.
    for dir in dirs.iter().take(3) {
        assert!(crate::prewarm_fastpay_ledger_cache_from_sidecar(dir));
    }
    for (i, dir) in dirs.iter().take(5).enumerate() {
        let opens_before = fastpay_redb_opens(dir);
        owned_sign_v3(
            NodeOptions {
                data_dir: dir.clone(),
            },
            &signed2_json,
            &format!("validator-{i}"),
        )
        .unwrap();
        let metrics = crate::take_fastpay_rpc_metrics().expect("sign metrics");
        assert_eq!(
            fastpay_redb_opens(dir) - opens_before,
            1,
            "post-block/cold owned_sign_v3 must open redb once, for its lease, on validator-{i}"
        );
        assert_eq!(
            metrics.ledger_cache_hit,
            Some(i < 3),
            "prewarmed validator-{i} must be a RAM cache hit; cold ones hydrate from the sidecar"
        );
    }

    std::fs::remove_dir_all(root).unwrap();
}

include!("fastpay_fence_status_tests.rs");

/// A crash between the database commit and the sidecar refresh leaves both
/// sidecars one block behind; a snapshot can also embed a genesis that is not
/// the store's. The FastPay state then comes from the cold path: the durable
/// tip and the store genesis.
#[test]
fn fastpay_cached_state_is_bound_to_the_durable_tip_and_store_genesis() {
    let (root, dirs, _owner) = active_fastpay_fixture();
    let dir = &dirs[0];
    let store = NodeStore::new(dir);
    let store_genesis = genesis_hash(&store.read_genesis().unwrap());
    let sidecars = [
        CHAIN_TIP_GENERATION_SIDECAR_FILE,
        FASTPAY_LEDGER_SNAPSHOT_SIDECAR_FILE,
    ];
    crate::invalidate_fastpay_ledger_cache(dir);
    crate::fastpay_recovery_node::loaded_fastpay_height_and_genesis_hash(&store).unwrap();
    let stale: Vec<_> = sidecars
        .iter()
        .map(|name| std::fs::read(dir.join(name)).unwrap())
        .collect();
    let stale_height = store.read_chain_tip().unwrap().height;
    let batch_file = root.join("stale-sidecar-batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: dir.clone(),
        key_file: None,
        to: "pffastpayanchor00000000000000000000000002".into(),
        amount: 1,
        batch_file: batch_file.clone(),
    })
    .unwrap();
    let (certificate_file, _) = active_fastpay_certify(dir, &root, batch_file.clone());
    apply_batch(ApplyBatchOptions {
        data_dir: dir.clone(),
        batch_file,
        certificate_file: Some(certificate_file),
    })
    .unwrap();
    let tip = store.read_chain_tip().unwrap().height;
    assert_eq!(tip, stale_height + 1);
    for (name, bytes) in sidecars.iter().zip(&stale) {
        std::fs::write(dir.join(name), bytes).unwrap();
    }
    crate::invalidate_fastpay_ledger_cache(dir);
    let loaded = crate::fastpay_recovery_node::loaded_fastpay_height_and_genesis_hash(&store);
    assert_eq!(loaded.unwrap(), (tip, store_genesis.clone()));

    // Fresh sidecars at the durable tip; then a snapshot with another genesis.
    crate::invalidate_fastpay_ledger_cache(dir);
    crate::fastpay_recovery_node::loaded_fastpay_height_and_genesis_hash(&store).unwrap();
    let path = dir.join(FASTPAY_LEDGER_SNAPSHOT_SIDECAR_FILE);
    let mut snapshot: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    snapshot["genesis"]["fastpay_compact_recovery_activation_height"] = 8.into();
    std::fs::write(&path, serde_json::to_vec(&snapshot).unwrap()).unwrap();
    crate::invalidate_fastpay_ledger_cache(dir);
    let loaded = crate::fastpay_recovery_node::loaded_fastpay_height_and_genesis_hash(&store);
    assert_eq!(loaded.unwrap(), (tip, store_genesis));
    std::fs::remove_dir_all(root).unwrap();
}

/// A cancel attestation is a lock in the same durable table as a vote: a
/// validator that voted for a conflicting order refuses to attest, and after
/// attesting it refuses to vote for a conflicting order. (This fixture keeps
/// every validator in one data directory, so they share one lock table.)
/// The attestations it returns are the ones the chain accepts.
#[test]
fn cancel_attestation_and_vote_lock_each_other_out() {
    let (data_dir, owner, validators) = fastpay_committee_fixture(4);
    let owner_pubkey_hex = postfiat_crypto_provider::bytes_to_hex(&owner.public_key);
    let store = NodeStore::new(&data_dir);
    let mut ledger = store.read_ledger().expect("fixture ledger");
    ledger.owned_objects.push(postfiat_types::OwnedObject {
        owner_address: None,
        id: "v3-node-input-2".to_string(),
        version: 7,
        owner_pubkey_hex: owner_pubkey_hex.clone(),
        value: 100,
        asset: "PFT".to_string(),
    });
    store.write_ledger(&ledger).expect("write ledger");
    let options = || NodeOptions {
        data_dir: data_dir.clone(),
    };
    let domain = owned_certificate_domain_v3(&data_dir).expect("v3 domain");
    // Local height is 105.
    let order = |input: &str,
                 nonce: u64,
                 expires: u64,
                 signer: &postfiat_crypto_provider::MlDsa65KeyPair| {
        let mut order = postfiat_types::OwnedTransferOrderV3 {
            domain: domain.clone(),
            recovery: postfiat_types::FastPayOrderRecoveryV1 {
                owner_key_epoch: None,
                schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
                committee_epoch: 1,
                lock_id: "00".repeat(48),
                valid_from_height: 100,
                expires_at_height: expires,
                recovery_closes_at_height: 120,
            },
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: input.to_string(),
                version: 7,
            }],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: format!("recipient-{nonce}"),
                value: 99,
                asset: "PFT".to_string(),
            }],
            fee: 1,
            nonce,
            memos: Vec::new(),
        };
        order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
        let signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
            &signer.private_key,
            &postfiat_execution::owned_transfer_v3_signing_bytes(&order),
            postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
        )
        .expect("owner sign");
        postfiat_types::SignedOwnedTransferOrderV3 {
            order,
            owner_pubkey_hex: postfiat_crypto_provider::bytes_to_hex(&signer.public_key),
            owner_signature_hex: postfiat_crypto_provider::bytes_to_hex(&signature),
        }
    };
    let as_json = |signed: &postfiat_types::SignedOwnedTransferOrderV3| {
        serde_json::to_string(&postfiat_types::FastPaySignedOrderV1::Transfer(
            signed.clone(),
        ))
        .expect("order json")
    };

    // Vote first: A (valid through 110) is voted; shadow B (expired at 104)
    // on the same object cannot then be attested.
    let a = order("v3-node-input", 1, 110, &owner);
    owned_sign_v3(
        options(),
        &serde_json::to_string(&a).unwrap(),
        &validators[0].0,
    )
    .expect("vote for A");
    let b = order("v3-node-input", 2, 104, &owner);
    let refused = owned_cancel_attest_v3(options(), &as_json(&b), &validators[1].0)
        .expect_err("attestation over a voted order");
    assert!(
        refused.to_string().contains("locked by a different order"),
        "{refused}"
    );

    // Attest first: C (expired) on the second object is attested by a
    // quorum; a conflicting order D is then refused a vote.
    let c = order("v3-node-input-2", 3, 104, &owner);
    let attestations = validators
        .iter()
        .take(3)
        .map(|(validator_id, _)| {
            serde_json::from_str::<postfiat_types::FastPayCancelAttestationV1>(
                &owned_cancel_attest_v3(options(), &as_json(&c), validator_id).expect("attest C"),
            )
            .expect("attestation json")
        })
        .collect::<Vec<_>>();
    let d = order("v3-node-input-2", 4, 110, &owner);
    let refused = owned_sign_v3(
        options(),
        &serde_json::to_string(&d).unwrap(),
        &validators[3].0,
    )
    .expect_err("vote over an attested cancellation");
    assert!(
        refused.to_string().contains("locked by a different order"),
        "{refused}"
    );
    // Attesting the same lock again is allowed (same lock id).
    owned_cancel_attest_v3(options(), &as_json(&c), &validators[3].0).expect("re-attest C");

    // Not the owner, or not yet expired: refused.
    let mallory = postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[99; 32]);
    let stolen = order("v3-node-input-2", 3, 104, &mallory);
    assert!(owned_cancel_attest_v3(options(), &as_json(&stolen), &validators[0].0).is_err());
    let live = order("v3-node-input-2", 5, 110, &owner);
    let refused = owned_cancel_attest_v3(options(), &as_json(&live), &validators[0].0)
        .expect_err("attestation before expiry");
    assert!(refused.to_string().contains("NotYetValid"), "{refused}");

    // The chain accepts these attestations and cancels C at its close.
    let mut ledger = store.read_ledger().expect("ledger");
    let committee = ledger.fastpay_recovery_committees[0].clone();
    let policy = ledger.fastpay_recovery_policy.clone().unwrap();
    let keys = committee.validator_public_keys();
    let request = postfiat_types::FastPayRecoveryDecisionRequestV1 {
        schema: postfiat_types::FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.to_string(),
        submitted_at_height: 120,
        signed_order: postfiat_types::FastPaySignedOrderV1::Transfer(c),
        cancel_attestations: attestations,
    };
    let fence = postfiat_execution::execute_fastpay_recovery_decision_v2(
        &mut ledger,
        &request,
        postfiat_execution::FastPayRecoveryVerificationContext {
            validator_public_keys: &keys,
            expected_domain: &committee.certificate_domain(),
            committee_epoch: 1,
            policy: &policy,
            quorum: committee.quorum,
            profile_rules: postfiat_types::FastPayProfileRules::LEGACY,
        },
        120,
    )
    .expect("attested cancellation");
    assert_eq!(
        fence.decision,
        postfiat_types::FastPayRecoveryDecisionV1::Cancelled
    );
}

/// Run on a local disk in an optimized test build. No anchoring between sends:
/// every apply adds another speculative effect. Only validator 0 is timed.
#[test]
#[ignore = "disk benchmark, use POSTFIAT_FASTPAY_HOT_PATH=1 CARGO_PROFILE_TEST_OPT_LEVEL=2"]
fn fastpay_v3_local_disk_latency() {
    use std::time::Instant;
    let (root, dirs, owner) =
        active_fastpay_fixture_with_value(unique_test_dir("fastpay-latency"), 0, 100_000);
    let signer = ml_dsa_65_keygen_from_seed(&[81; 32]);
    let mut order = active_fastpay_order(&dirs, 100_000);
    let mut history =
        std::io::BufWriter::new(std::fs::File::create(dirs[0].join("owned_locks.wal")).unwrap());
    for i in 0..8192 {
        let hash = format!("{i:096x}");
        let registry = &order.domain.registry_id;
        let record = serde_json::json!({
            "schema":"postfiat-owned-lock-wal-v2", "operation":"owned-sign-v3",
            "registry_id":registry, "order_hash":hash,
            "entries": {format!("{hash}:1:{registry}"):hash},
        });
        std::io::Write::write_fmt(&mut history, format_args!("{record}\n")).unwrap();
    }
    history.into_inner().unwrap().sync_all().unwrap();
    let mut signs = Vec::new();
    let mut applies = Vec::new();
    for i in 0..50 {
        let signing_key = if i == 0 { &owner } else { &signer };
        order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
        let signed = postfiat_types::SignedOwnedTransferOrderV3 {
            order: order.clone(),
            owner_pubkey_hex: bytes_to_hex(&signing_key.public_key),
            owner_signature_hex: bytes_to_hex(
                &ml_dsa_65_sign_with_context(
                    &signing_key.private_key,
                    &postfiat_execution::owned_transfer_v3_signing_bytes(&order),
                    postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
                )
                .unwrap(),
            ),
        };
        let json = serde_json::to_string(&signed).unwrap();
        let mut votes = Vec::new();
        for (index, dir) in dirs.iter().take(5).enumerate() {
            let options = NodeOptions {
                data_dir: dir.clone(),
            };
            let id = format!("validator-{index}");
            let started = Instant::now();
            let vote = owned_sign_v3(options, &json, &id).unwrap();
            if index == 0 {
                signs.push(started.elapsed().as_secs_f64() * 1000.);
                let metrics = crate::take_fastpay_rpc_metrics().unwrap();
                println!("sign {i} {metrics:?}");
                assert!(metrics.phases.lock_fsync_ms > 0.);
            }
            votes.push(serde_json::from_str(&vote).unwrap());
        }
        let cert = postfiat_types::OwnedTransferCertificateV3 {
            order: order.clone(),
            votes,
            owner_pubkey_hex: signed.owner_pubkey_hex,
            owner_signature_hex: signed.owner_signature_hex,
        };
        let json = serde_json::to_string(&cert).unwrap();
        for (index, dir) in dirs.iter().take(5).enumerate() {
            let options = NodeOptions {
                data_dir: dir.clone(),
            };
            let id = format!("validator-{index}");
            let started = Instant::now();
            owned_apply_v3(options, &json, &id).unwrap();
            if index == 0 {
                applies.push(started.elapsed().as_secs_f64() * 1000.);
                let metrics = crate::take_fastpay_rpc_metrics().unwrap();
                println!("apply {i} {metrics:?}");
                assert!(metrics.phases.journal_ms > 0.);
            }
        }
        let objects = postfiat_execution::owned_transfer_output_objects(
            &cert.owner_pubkey_hex,
            order.nonce,
            &order.outputs,
        );
        order.inputs[0].id = objects[0].id.clone();
        order.inputs[0].version = objects[0].version;
        order.nonce += 1;
        order.outputs[0].value -= CERT_FEE;
    }
    std::fs::remove_dir_all(root).unwrap();
    for (name, samples) in [("sign", &mut signs), ("apply", &mut applies)] {
        samples.sort_by(f64::total_cmp);
        println!(
            "{name} n=50 p50={:.3} p95={:.3} max={:.3} ms",
            samples[24], samples[47], samples[49]
        );
    }
    if std::env::var_os("POSTFIAT_FASTPAY_HOT_PATH").as_deref() == Some(std::ffi::OsStr::new("1")) {
        assert!(
            signs[24] <= 25.,
            "sign p50 {:.3} ms exceeded 25 ms",
            signs[24]
        );
    }
}

#[test]
fn fastpay_v3_crash_during_vote_lock_refuses_equivocation() {
    const CHILD_DIR: &str = "POSTFIAT_TEST_CRASH_LOCK_DIR";
    let sign = |dir: PathBuf, nonce: u64| {
        let mut order = active_fastpay_order(std::slice::from_ref(&dir), ACTIVE_INPUT);
        order.nonce = nonce;
        order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
        let owner = ml_dsa_65_keygen_from_seed(&[80; 32]);
        let signed = postfiat_types::SignedOwnedTransferOrderV3 {
            owner_pubkey_hex: bytes_to_hex(&owner.public_key),
            owner_signature_hex: bytes_to_hex(
                &ml_dsa_65_sign_with_context(
                    &owner.private_key,
                    &postfiat_execution::owned_transfer_v3_signing_bytes(&order),
                    postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
                )
                .unwrap(),
            ),
            order,
        };
        owned_sign_v3_typed(NodeOptions { data_dir: dir }, signed, "validator-0")
    };
    if let Some(dir) = std::env::var_os(CHILD_DIR) {
        sign(dir.into(), 42).unwrap();
        panic!("vote escaped crash barrier");
    }

    for point in ["before", "after"] {
        let (root, dirs, _) = active_fastpay_fixture();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("fastpay_v3_crash_during_vote_lock_refuses_equivocation")
            .env(CHILD_DIR, &dirs[0])
            .env("POSTFIAT_TEST_LOCK_CRASH", point)
            .env("POSTFIAT_FASTPAY_HOT_PATH", "1")
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(86), "missed {point}-sync barrier");
        // A process crash can leave a whole, still dirty line. A retry must
        // sync that line before returning, even though it need not append.
        if point == "before" {
            sign(dirs[0].clone(), 42).unwrap();
            assert!(
                crate::take_fastpay_rpc_metrics()
                    .unwrap()
                    .phases
                    .lock_fsync_ms
                    > 0.
            );
        }
        let err = sign(dirs[0].clone(), 43).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists, "{err}");
        assert!(err.to_string().contains("equivocation refused"));
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn fastpay_votes_price_the_settlement_quorum() {
    check_fastpay_settlement_fee("transfer", 1, false);
    check_fastpay_settlement_fee("unwrap", 0, false);
    check_fastpay_settlement_fee("transfer", 8, false);
}

#[test]
fn fastpay_default_quote_covers_multiple_recipients() {
    check_fastpay_settlement_fee("transfer", 8, true);
    check_fastpay_settlement_fee("unwrap", 0, true);
}

fn check_fastpay_settlement_fee(operation: &str, outputs: usize, default_quote: bool) {
    const BALANCE: u64 = 100_000;
    let (data_dir, owner, validators) = fastpay_fee_fixture(6, Some(1), BALANCE);
    let options = || NodeOptions {
        data_dir: data_dir.clone(),
    };
    let quote = |estimated_weight_bytes| {
        fastpay_fee_quote(FastPayFeeQuoteOptions {
            data_dir: data_dir.clone(),
            operation: operation.into(),
            owner_pubkey_hex: None,
            inputs_count: 1,
            outputs_count: outputs,
            memo_bytes: 0,
            estimated_weight_bytes,
        })
        .unwrap()
    };
    let estimate = quote(None);
    assert_eq!((estimate.quote_height, estimate.quorum_votes), (106, 5));
    let quorum = estimate.quorum_votes as usize;
    let unwrap = operation == "unwrap";
    let sign: fn(NodeOptions, &str, &str) -> io::Result<String> = if unwrap {
        owned_unwrap_sign_v3
    } else {
        owned_sign_v3
    };
    let apply: fn(NodeOptions, &str, &str) -> io::Result<String> = if unwrap {
        owned_unwrap_apply_v3
    } else {
        owned_apply_v3
    };
    let order = |fee: u64| {
        let domain = owned_certificate_domain_v3(&data_dir).unwrap();
        let recovery = postfiat_types::FastPayOrderRecoveryV1 {
            owner_key_epoch: None,
            schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
            committee_epoch: 1,
            lock_id: "00".repeat(48),
            valid_from_height: 100,
            expires_at_height: 110,
            recovery_closes_at_height: 120,
        };
        let inputs = vec![postfiat_types::OwnedObjectRef {
            id: "v3-node-input".into(),
            version: 7,
        }];
        let (order, message, context) = if unwrap {
            let mut order = postfiat_types::OwnedUnwrapOrderV3 {
                domain,
                recovery,
                inputs,
                to_address: "unwrap-recipient".into(),
                amount: BALANCE - fee,
                fee,
                asset: "PFT".into(),
                nonce: 1,
                memos: vec![],
            };
            order.recovery.lock_id = postfiat_types::fastpay_unwrap_lock_id_v1(&order);
            (
                serde_json::to_value(&order).unwrap(),
                postfiat_execution::owned_unwrap_v3_signing_bytes(&order),
                postfiat_execution::OWNED_UNWRAP_CONTEXT_V3,
            )
        } else {
            let mut order = postfiat_types::OwnedTransferOrderV3 {
                domain,
                recovery,
                inputs,
                fee,
                nonce: 1,
                memos: vec![],
                outputs: (0..outputs)
                    .map(|i| postfiat_types::OwnedOutputSpec {
                        owner_pubkey_hex: bytes_to_hex(
                            &ml_dsa_65_keygen_from_seed(&[100 + i as u8; 32]).public_key,
                        ),
                        value: if i == 0 {
                            BALANCE - fee - outputs as u64 + 1
                        } else {
                            1
                        },
                        asset: "PFT".into(),
                    })
                    .collect(),
            };
            order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
            (
                serde_json::to_value(&order).unwrap(),
                postfiat_execution::owned_transfer_v3_signing_bytes(&order),
                postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            )
        };
        serde_json::json!({
            "order": order,
            "owner_pubkey_hex": bytes_to_hex(&owner.public_key),
            "owner_signature_hex": bytes_to_hex(&ml_dsa_65_sign_with_context(&owner.private_key, &message, context).unwrap()),
        })
    };
    let mut sample = order(estimate.effective_minimum_fee);
    sample["votes"] = validators
        .iter()
        .take(quorum)
        .map(|(id, _)| {
            serde_json::json!({
                "validator_id": id, "signature_hex": sample["owner_signature_hex"],
            })
        })
        .collect();
    let exact = quote(Some(sample.to_string().len()));
    let minimum = exact.effective_minimum_fee;
    for fee in [100, minimum - 1] {
        let error = sign(options(), &order(fee).to_string(), "validator-0").unwrap_err();
        assert!(
            error.to_string().contains(&format!("minimum {minimum},")),
            "{error}"
        );
        assert!(
            crate::consensus_artifacts::load_owned_input_locks_for_test(&data_dir)
                .unwrap()
                .is_empty()
        );
    }
    let mut certificate = order(if default_quote {
        estimate.effective_minimum_fee
    } else {
        minimum
    });
    let signed = certificate.to_string();
    certificate["votes"] = validators
        .iter()
        .take(quorum)
        .map(|(id, _)| {
            serde_json::from_str::<serde_json::Value>(&sign(options(), &signed, id).unwrap())
                .unwrap()
        })
        .collect();
    let json = certificate.to_string();
    assert_eq!(json.len(), sample.to_string().len());
    assert!(json.len() <= estimate.weight_bytes);
    apply(options(), &json, "validator-0").unwrap();
    std::fs::remove_dir_all(data_dir).unwrap();
}
