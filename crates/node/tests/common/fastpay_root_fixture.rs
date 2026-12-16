use postfiat_crypto_provider::{bytes_to_hex, hex_to_bytes, signature};
use postfiat_execution::{
    genesis_hash, owned_transfer_v3_signing_bytes, OWNED_TRANSFER_CONTEXT_V3,
};
use postfiat_node::{
    apply_batch, create_mempool_batch, init_chain_from_genesis_file,
    submit_signed_transfer_json_to_mempool, transfer_fee_quote, ApplyBatchOptions,
    GenesisFaucetKeyTarget, InitFromGenesisFileOptions, MempoolBatchOptions,
    SignedTransferJsonSubmitOptions, TransferFeeQuoteOptions,
};
use postfiat_rpc_sdk::root_accounts::{
    sign_control, sign_everyday_transaction, sign_spending_guard, Domain, EverydayBackup,
    Operation, RootBackup,
};
use postfiat_storage::NodeStore;
use postfiat_types::{
    root_accounts::{ChainHash, EVERYDAY},
    *,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub fn write_fixture_keys(
    data_dir: &Path,
    genesis: &postfiat_types::Genesis,
    keys: Vec<registrations::ValidatorKeys>,
) {
    let keys = postfiat_node::ValidatorKeyFile {
        validators: genesis
            .validator_profile
            .as_ref()
            .unwrap()
            .validators
            .iter()
            .zip(keys)
            .map(|(member, (key, _, _))| postfiat_node::ValidatorKeyRecord {
                node_id: member.binding.validator_id.clone(),
                algorithm_id: EVERYDAY.algorithm_id().into(),
                public_key_hex: bytes_to_hex(&key.public_key),
                private_key_hex: bytes_to_hex(&key.private_key),
            })
            .collect(),
    };
    use std::os::unix::fs::OpenOptionsExt;
    let output = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(data_dir.join(postfiat_node::VALIDATOR_KEYS_FILE))
        .unwrap();
    serde_json::to_writer(output, &keys).unwrap();
}

pub mod registrations {
    include!("../../../types/test_support/validator_registrations.rs");
}

pub fn copy_dir_recursive(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dest = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir_recursive(&entry.path(), &dest);
        } else {
            fs::copy(entry.path(), dest).unwrap();
        }
    }
}

pub fn make_committee_members(count: usize) -> Vec<(String, signature::SignatureKeyPair)> {
    (0..count)
        .map(|i| {
            (
                format!("member-{i:03}"),
                signature::keygen_from_seed(EVERYDAY, &[i as u8; 32]).unwrap(),
            )
        })
        .collect()
}

pub fn build_committee(
    genesis: &Genesis,
    members: &[(String, signature::SignatureKeyPair)],
    valid_from_height: u64,
    valid_through_height: u64,
) -> FastPayRecoveryCommitteeV1 {
    FastPayRecoveryCommitteeV1::from_public_keys_for_scheme(
        genesis.chain_id.clone(),
        genesis_hash(genesis),
        genesis.protocol_version,
        1,
        valid_from_height,
        valid_through_height,
        members
            .iter()
            .map(|(id, k)| (id.clone(), bytes_to_hex(&k.public_key)))
            .collect(),
        EVERYDAY,
    )
    .unwrap()
}

#[allow(clippy::too_many_arguments)]
pub fn build_signed_reveal(
    key: &EverydayBackup,
    committee: &FastPayRecoveryCommitteeV1,
    members: &[(String, signature::SignatureKeyPair)],
    inputs: Vec<OwnedObjectRef>,
    recipients: &[String],
    asset: &str,
    memos: Vec<PaymentMemo>,
    valid_from_height: u64,
    expires_at_height: u64,
    recovery_closes_at_height: u64,
    vote_count: usize,
) -> FastLanePrimaryTransactionV1 {
    let change = [bytes_to_hex(&key.restore().unwrap().public_key)];
    let recipients = if recipients.is_empty() {
        &change[..]
    } else {
        recipients
    };
    let total = inputs.len() as u64;
    let mut outputs: Vec<_> = recipients
        .iter()
        .map(|public| OwnedOutputSpec {
            owner_pubkey_hex: public.clone(),
            asset: asset.into(),
            value: 1,
        })
        .collect();
    outputs.last_mut().unwrap().value = total - (recipients.len() as u64 - 1);
    let cert_domain = committee.certificate_domain();
    let mut order = OwnedTransferOrderV3 {
        domain: cert_domain,
        recovery: FastPayOrderRecoveryV1 {
            schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
            committee_epoch: committee.committee_epoch,
            owner_key_epoch: Some(2),
            lock_id: String::new(),
            valid_from_height,
            expires_at_height,
            recovery_closes_at_height,
        },
        inputs,
        outputs,
        fee: 0,
        nonce: 29,
        memos,
    };
    order.recovery.lock_id = fastpay_transfer_lock_id_v1(&order);
    let order_json = serde_json::to_vec(&order).unwrap();
    let signed: SignedOwnedTransferOrderV3 = serde_json::from_slice(
        &sign_everyday_transaction(key, 2, "fastpay-transfer", &order_json).unwrap(),
    )
    .unwrap();
    let message = owned_transfer_v3_signing_bytes(&order);
    let votes = members[..vote_count]
        .iter()
        .map(|(id, k)| OwnedTransferVote {
            validator_id: id.clone(),
            signature_hex: bytes_to_hex(
                &signature::sign(
                    EVERYDAY,
                    &k.private_key,
                    OWNED_TRANSFER_CONTEXT_V3,
                    &message,
                )
                .unwrap(),
            ),
        })
        .collect();
    FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayRecoveryReveal {
            certificate: FastPayCertificateV1::Transfer(OwnedTransferCertificateV3 {
                order,
                owner_pubkey_hex: signed.owner_pubkey_hex,
                owner_signature_hex: signed.owner_signature_hex,
                votes,
            }),
        },
    }
}

pub fn sign_ordinary_transfer(
    data_dir: &Path,
    genesis: &Genesis,
    root: &RootBackup,
    key: &EverydayBackup,
    receiver: &str,
    sequence: Option<u64>,
) -> SignedTransfer {
    let quote = postfiat_node::retry_admission_version(|| {
        transfer_fee_quote(TransferFeeQuoteOptions {
            data_dir: data_dir.to_path_buf(),
            from: root.address.to_string(),
            to: receiver.to_string(),
            amount: 10,
            sequence,
            memo_type: None,
            memo_format: None,
            memo_data: None,
        })
    })
    .unwrap();
    postfiat_rpc_sdk::wallet_sign_transfer_from_fields(
        postfiat_rpc_sdk::WalletAccount::Appointed {
            chain_hash: ChainHash::Sha3_384,
            backup: key,
            owner: root.address,
            epoch: 2,
            chain_id: &genesis.chain_id,
            genesis_hash: &genesis_hash(genesis),
            protocol_version: genesis.protocol_version,
        },
        postfiat_rpc_sdk::WalletSignTransferFields {
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash(genesis),
            protocol_version: genesis.protocol_version,
            to: receiver.to_string(),
            amount: 10,
            fee: quote.minimum_fee,
            sequence: quote.sequence,
        },
    )
    .unwrap()
}

pub fn submit_ordinary_transfer(
    data_dir: &Path,
    genesis: &Genesis,
    root: &RootBackup,
    key: &EverydayBackup,
    receiver: &str,
) {
    let signed = sign_ordinary_transfer(data_dir, genesis, root, key, receiver, None);
    submit_signed_transfer_json_to_mempool(SignedTransferJsonSubmitOptions {
        data_dir: data_dir.to_path_buf(),
        signed_transfer_json: serde_json::to_string(&signed).unwrap(),
    })
    .unwrap();
}

pub type SeededRootChain = (
    PathBuf,
    Genesis,
    Domain,
    RootBackup,
    EverydayBackup,
    FastPayRecoveryCommitteeV1,
    Vec<OwnedObjectRef>,
    String,
);

pub fn setup_seeded_root_chain(
    root_dir: &Path,
    name: &str,
    validator_count: u32,
    committee_members: &[(String, signature::SignatureKeyPair)],
    input_count: usize,
) -> SeededRootChain {
    setup_seeded_root_chain_with(
        root_dir,
        name,
        validator_count,
        committee_members,
        input_count,
        None,
    )
}

/// `compact_activation`: genesis `fastpay_compact_recovery_activation_height`.
#[allow(dead_code)]
pub fn setup_seeded_root_chain_with(
    root_dir: &Path,
    name: &str,
    validator_count: u32,
    committee_members: &[(String, signature::SignatureKeyPair)],
    input_count: usize,
    compact_activation: Option<u64>,
) -> SeededRootChain {
    setup_seeded_root_chain_with_fees(
        root_dir,
        name,
        validator_count,
        committee_members,
        input_count,
        compact_activation,
        None,
    )
}

pub fn setup_seeded_root_chain_with_fees(
    root_dir: &Path,
    name: &str,
    validator_count: u32,
    committee_members: &[(String, signature::SignatureKeyPair)],
    input_count: usize,
    compact_activation: Option<u64>,
    fee_activation: Option<u64>,
) -> SeededRootChain {
    let data_dir = root_dir.join(name);
    let mut genesis = Genesis::new_with_validator_count("root-fastpay-test", validator_count);
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    genesis.fastpay_compact_recovery_activation_height = compact_activation;
    genesis.fee_schedule_v1_activation_height = fee_activation;
    genesis.fastpay_pruning_v1_activation_height = fee_activation;
    let (_, keys) = registrations::register(&mut genesis).unwrap();
    let domain = Domain {
        chain_id: genesis.chain_id.clone(),
        chain_hash: ChainHash::Sha3_384,
        genesis: hex_to_bytes(&genesis_hash(&genesis))
            .unwrap()
            .try_into()
            .unwrap(),
        protocol_version: genesis.protocol_version,
    };
    let genesis_file = root_dir.join(format!("{name}-genesis.json"));
    fs::write(&genesis_file, serde_json::to_vec(&genesis).unwrap()).unwrap();
    let backup_file = root_dir.join(format!("{name}-root.json"));
    init_chain_from_genesis_file(
        InitFromGenesisFileOptions {
            data_dir: data_dir.clone(),
            node_id: "validator-0".into(),
            genesis_file,
        },
        GenesisFaucetKeyTarget::WriteOutsideDataDir(backup_file.clone()),
    )
    .unwrap();
    write_fixture_keys(&data_dir, &genesis, keys);
    let root: RootBackup = serde_json::from_slice(&fs::read(backup_file).unwrap()).unwrap();
    let key = EverydayBackup::generate().unwrap();
    let public = bytes_to_hex(&key.restore().unwrap().public_key);
    let store = NodeStore::new(&data_dir);
    let mut ledger = store.read_ledger().unwrap();
    let appointment = key.consent(&domain, root.address, 0).unwrap();
    for (height, control) in [
        (
            1,
            sign_control(&root, &domain, Operation::Appoint(appointment), 1, 0, 1500),
        ),
        (
            2,
            sign_spending_guard(&root, &domain, 1, 2, true, Some(100_000), 0),
        ),
    ] {
        let tx = serde_json::from_slice(&control.unwrap()).unwrap();
        let receipt =
            postfiat_execution::execute_asset_transaction(&genesis, &mut ledger, &tx, height);
        assert!(receipt.accepted, "{receipt:?}");
    }
    let committee = build_committee(&genesis, committee_members, 1, 50);
    let inputs: Vec<OwnedObjectRef> = (0..input_count)
        .map(|i| OwnedObjectRef {
            id: format!("{i:096x}"),
            version: 1,
        })
        .collect();
    ledger.owned_objects = inputs
        .iter()
        .map(|input| OwnedObject {
            value: 1,
            id: input.id.clone(),
            version: input.version,
            asset: "PFT".into(),
            owner_pubkey_hex: public.clone(),
            owner_address: Some(root.address.to_string()),
        })
        .collect();
    ledger.fastpay_recovery_committees = postfiat_types::ledger_vec(vec![committee.clone()]);
    ledger.fastpay_recovery_policy = Some(FastPayRecoveryPolicyV1 {
        schema: FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
        activation_height: 1,
        max_validity_blocks: 20,
        max_recovery_blocks: 20,
        retired_schemes: Default::default(),
    });
    store.write_ledger(&ledger).unwrap();
    let receiver = RootBackup::generate(&domain).unwrap().address.to_string();
    for _ in 0..5 {
        submit_ordinary_transfer(&data_dir, &genesis, &root, &key, &receiver);
        let path = data_dir.join("setup-batch.json");
        create_mempool_batch(MempoolBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: path.clone(),
            max_transactions: 1,
        })
        .unwrap();
        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            certificate_file: Some(batch_certificate(&data_dir, &path)),
            batch_file: path,
        })
        .unwrap();
        assert!(receipts[0].accepted, "{receipts:?}");
    }
    (
        data_dir, genesis, domain, root, key, committee, inputs, receiver,
    )
}

pub fn batch_certificate(dir: &Path, batch: &Path) -> PathBuf {
    use postfiat_node::*;
    let keys = dir.join(VALIDATOR_KEYS_FILE);
    let height = NodeStore::new(dir).read_chain_tip().unwrap().height + 1;
    let proposer = block_proposer(BlockProposerOptions {
        data_dir: dir.into(),
        block_height: height,
        view: 0,
    })
    .unwrap()
    .proposer;
    let proposal = propose_batch(BatchProposalOptions {
        data_dir: dir.into(),
        verify_block_log: false,
        batch_kind: Some("transparent".into()),
        batch_file: batch.into(),
        proposal_file: dir.join("test-proposal.json"),
        view: Some(0),
        timeout_certificate_file: None,
        key_file: Some(keys.clone()),
        validator_id: Some(proposer),
    })
    .unwrap();
    let signed = create_consensus_v2_proposal_for_block(dir, &proposal, None, &keys).unwrap();
    let keys: ValidatorKeyFile = serde_json::from_slice(&fs::read(keys).unwrap()).unwrap();
    let qc = |phase| {
        let votes = keys
            .validators
            .iter()
            .map(|key| {
                let mut vote = ConsensusV2Vote {
                    schema: CONSENSUS_V2_VOTE_SCHEMA.into(),
                    domain: signed.domain.clone(),
                    round: signed.round,
                    phase,
                    block: Some(signed.block.clone()),
                    validator: key.node_id.clone(),
                    signature: ConsensusV2Signature {
                        algorithm_id: key.algorithm_id.clone(),
                        signer: key.node_id.clone(),
                        public_key_hex: key.public_key_hex.clone(),
                        signature_hex: "00".into(),
                    },
                };
                vote.signature.signature_hex = bytes_to_hex(
                    &signature::sign(
                        EVERYDAY,
                        &hex_to_bytes(&key.private_key_hex).unwrap(),
                        postfiat_ordering_fast::CONSENSUS_V2_VOTE_CONTEXT,
                        &postfiat_ordering_fast::consensus_v2_vote_signing_bytes(&vote).unwrap(),
                    )
                    .unwrap(),
                );
                vote
            })
            .collect();
        certify_and_persist_consensus_v2_votes(
            dir,
            signed.round,
            phase,
            Some(signed.block.clone()),
            votes,
        )
        .unwrap()
    };
    let prepare = qc(ConsensusV2Phase::Prepare);
    let precommit = qc(ConsensusV2Phase::Precommit);
    let commit =
        assemble_consensus_v2_commit(dir, &proposal, signed, None, prepare, precommit).unwrap();
    let certificate =
        VerifiedBlockCertificateFile::from_profile_commit(dir, &proposal, commit).unwrap();
    let path = dir.join("test-certificate.json");
    write_consensus_v2_block_certificate_file(&path, certificate.as_block_certificate_file())
        .unwrap();
    path
}
