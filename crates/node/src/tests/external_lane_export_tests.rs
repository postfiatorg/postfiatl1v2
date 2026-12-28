// Included in `genesis_external_lane_tests::release_path::export_path`: the
// refused skeleton of `external_lane_export_v1`
// (docs/specs/pft-erc20-base-bridge-phase3-export-design-20261105.md).

/// The lane fixture's lock contract (`release_tx_with`).
const LANE_LOCK: &str = "0x1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a";

fn base_recipient() -> String {
    format!("0x{}", "2c".repeat(20))
}

fn export_tx(chain: &Chain, lane_id: &str, amount: u64, recipient: &str) -> SignedAssetTransaction {
    let faucet = read_transfer_key_file(&chain.data_dir, None).expect("faucet key");
    export_tx_from(chain, lane_id, amount, recipient, &faucet.address)
}

/// `export_tx` with `sender` in the operation; the faucet still signs.
fn export_tx_from(
    chain: &Chain,
    lane_id: &str,
    amount: u64,
    recipient: &str,
    sender: &str,
) -> SignedAssetTransaction {
    export_tx_at(chain, lane_id, amount, recipient, sender, faucet_sequence(chain))
}

/// `export_tx_from` at an explicit faucet `sequence`.
fn export_tx_at(
    chain: &Chain,
    lane_id: &str,
    amount: u64,
    recipient: &str,
    sender: &str,
    sequence: u64,
) -> SignedAssetTransaction {
    let faucet = read_transfer_key_file(&chain.data_dir, None).expect("faucet key");
    let unsigned = UnsignedAssetTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: chain.genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&chain.genesis),
        protocol_version: chain.genesis.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
        transaction_kind: postfiat_types::EXTERNAL_LANE_EXPORT_TRANSACTION_KIND_V1.to_string(),
        signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        source: faucet.address.clone(),
        fee: 1_000,
        sequence,
        operation: AssetTransactionOperation::ExternalLaneExportV1(postfiat_types::ExternalLaneExportOperationV1 {
            sender: sender.to_string(),
            lane_id: lane_id.to_string(),
            amount_atoms: amount,
            base_recipient: recipient.to_string(),
        }),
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

/// Refused with `code` at mempool admission, batch building and execution,
/// with the ledger, the mempool and the chain tip unchanged.
fn refused_at_every_entry_point(chain: &Chain, tx: &SignedAssetTransaction, code: &str, label: &str) {
    let store = NodeStore::new(&chain.data_dir);
    let ledger_before = store.read_ledger().expect("ledger");
    let mempool_before = store.read_mempool().expect("mempool");
    let tip_before = crate::status(NodeOptions {
        data_dir: chain.data_dir.clone(),
    })
    .expect("status");
    refused_everywhere(chain, tx, code, label);
    let mut ledger = ledger_before.clone();
    let receipt = postfiat_execution::execute_asset_transaction(
        &chain.genesis,
        &mut ledger,
        tx,
        tip_before.block_height + 1,
    );
    assert!(!receipt.accepted, "{receipt:?}");
    assert_eq!(receipt.code, code, "{receipt:?}");
    assert_eq!(ledger, ledger_before, "execution changed the ledger");
    assert_eq!(store.read_ledger().expect("ledger"), ledger_before);
    assert_eq!(store.read_mempool().expect("mempool"), mempool_before);
    let tip_after = crate::status(NodeOptions {
        data_dir: chain.data_dir.clone(),
    })
    .expect("status");
    assert_eq!(
        (tip_after.block_height, tip_after.state_root),
        (tip_before.block_height, tip_before.state_root)
    );
}

#[test]
fn external_lane_export_is_refused_until_it_is_built() {
    let chain = lane_chain("export-refused");
    let tx = export_tx(&chain, "base-erc20", ACCOUNT_RESERVE + 1_000, &base_recipient());
    refused_at_every_entry_point(&chain, &tx, "external_lane_export_not_supported", "export");
    let _ = fs::remove_dir_all(&chain.data_dir);
}

#[test]
fn external_lane_export_refuses_an_unknown_lane_and_the_lock_as_recipient() {
    let chain = lane_chain("export-lane-and-lock");
    let unknown = export_tx(&chain, "base-erc21", ACCOUNT_RESERVE + 1_000, &base_recipient());
    refused_at_every_entry_point(
        &chain,
        &unknown,
        postfiat_types::EXTERNAL_LANE_NOT_CONFIGURED,
        "unknown-lane",
    );
    let to_lock = export_tx(&chain, "base-erc20", ACCOUNT_RESERVE + 1_000, LANE_LOCK);
    refused_at_every_entry_point(
        &chain,
        &to_lock,
        "external_lane_export_recipient_is_lock",
        "to-lock",
    );
    let to_token = export_tx(&chain, "base-erc20", ACCOUNT_RESERVE + 1_000, &format!("0x{}", "2b".repeat(20)));
    refused_at_every_entry_point(
        &chain,
        &to_token,
        postfiat_types::EXTERNAL_LANE_EXPORT_RECIPIENT_IS_TOKEN,
        "to-token",
    );
    let _ = fs::remove_dir_all(&chain.data_dir);
}

// ---- Exports behind `exports_enabled` (design sections 3 and 4) ----------

/// Consensus v2 and the export root start after the committee bootstrap.
const EXPORT_ROOT_HEIGHT: u64 = 2;

/// Exports enabled, with consensus v2 and the export root from `height`.
fn export_chain_from(label: &str, height: u64) -> Chain {
    lane_chain_with_genesis(label, 86_400, Some(height), 4, |genesis| {
        genesis.external_lanes.as_mut().expect("lanes")[0].policy.exports_enabled = true;
        genesis.external_lane_export_root_activation_height = Some(height);
    })
}

/// A lane chain with exports enabled after one release of `amount` atoms.
fn released_export_chain(label: &str, amount: u64) -> Chain {
    released_export_chain_from(label, amount, EXPORT_ROOT_HEIGHT)
}

fn released_export_chain_from(label: &str, amount: u64, height: u64) -> Chain {
    let chain = export_chain_from(label, height);
    let receipt = admit_and_apply(&chain, &release_tx(&chain, "base-erc20", 1, amount, 1), "release");
    assert!(receipt.accepted, "{receipt:?}");
    chain
}

// ---- The holder's commands: `external-lane-export` and its status read ----

fn export_command_with_key(
    chain: &Chain,
    key_file: PathBuf,
    lane_id: &str,
    amount: u64,
    recipient: &str,
    dry_run: bool,
) -> std::io::Result<crate::ExternalLaneExportReport> {
    // A dry run opens no key file: the sender comes from `--sender`.
    let sender = dry_run.then(|| crate::read_key_file(&key_file).expect("key").address);
    export_command_as(chain, key_file, sender, lane_id, amount, recipient, dry_run)
}

fn export_command_as(
    chain: &Chain,
    key_file: PathBuf,
    sender: Option<String>,
    lane_id: &str,
    amount: u64,
    recipient: &str,
    dry_run: bool,
) -> std::io::Result<crate::ExternalLaneExportReport> {
    crate::external_lane_export(crate::ExternalLaneExportOptions {
        data_dir: chain.data_dir.clone(),
        key_file,
        sender,
        lane_id: lane_id.to_string(),
        amount_atoms: amount,
        base_recipient: recipient.to_string(),
        dry_run,
        max_fee_atoms: crate::EXTERNAL_LANE_EXPORT_DEFAULT_MAX_FEE_ATOMS,
    })
}

/// The command refuses with `code` before signing: no report, and the
/// mempool, the ledger and the tip are unchanged.
fn command_refused_before_signing(
    chain: &Chain,
    key_file: PathBuf,
    lane_id: &str,
    amount: u64,
    recipient: &str,
    code: &str,
) -> String {
    let store = NodeStore::new(&chain.data_dir);
    let ledger_before = store.read_ledger().expect("ledger");
    let mempool_before = store.read_mempool().expect("mempool");
    let tip_before = tip_height(chain);
    for dry_run in [true, false] {
        let error = export_command_with_key(chain, key_file.clone(), lane_id, amount, recipient, dry_run)
            .expect_err("refused")
            .to_string();
        assert!(error.starts_with(&format!("refused before signing: {code}: ")), "{error}");
    }
    assert_eq!(store.read_mempool().expect("mempool"), mempool_before, "something was submitted");
    assert_eq!(store.read_ledger().expect("ledger"), ledger_before);
    assert_eq!(tip_height(chain), tip_before);
    export_command_with_key(chain, key_file, lane_id, amount, recipient, true)
        .expect_err("refused")
        .to_string()
}

fn faucet_refused(chain: &Chain, lane_id: &str, amount: u64, recipient: &str, code: &str) -> String {
    command_refused_before_signing(chain, chain.data_dir.join(FAUCET_KEY_FILE), lane_id, amount, recipient, code)
}

#[test]
fn external_lane_export_command_refuses_an_unknown_lane_before_signing() {
    let chain = released_export_chain("export-command-lane", ACCOUNT_RESERVE + 1_000);
    let error = faucet_refused(&chain, "base-erc21", 1, &base_recipient(), postfiat_types::EXTERNAL_LANE_NOT_CONFIGURED);
    assert!(error.contains("`base-erc21` does not exist"), "{error}");
    let _ = fs::remove_dir_all(&chain.data_dir);
}

/// Block hash, proposal hash, vote message and consensus v2 block id of a
/// header without the lane export root, pinned to the values main's code gives:
/// this branch leaves those encodings unchanged. Every header variant (no
/// optional root; bridge-exit root only; PFTL-Uniswap root only; both), each
/// with an empty and a non-empty `fastpay_pre_state_effects` array (the older
/// v2 encodings), and the vote message under both registry-root forms (the
/// encoder branches on an empty registry root).
///
/// The values were produced by running this same loop as a throwaway test in a
/// scratch worktree of origin/main (d67153bda), with main's encoders and
/// main's `BlockEvidence` (no export-root field), and printing the results; the
/// first three variants' values equal the pins first computed on main
/// 5c8f693ca. None was produced by this branch's encoder.
#[test]
fn external_lane_block_encodings_without_the_export_root_hash_as_on_main() {
    let genesis = Genesis::new("postfiat-hash-pin");
    let receipt_ids = vec!["ab".repeat(48)];
    let domain = postfiat_types::ConsensusV2Domain {
        schema: postfiat_types::CONSENSUS_V2_DOMAIN_SCHEMA.to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        committee_epoch: 1,
        committee_root: "41".repeat(48),
    };
    let fences = [postfiat_types::FastPayVersionFenceV1 {
        schema: postfiat_types::FASTPAY_VERSION_FENCE_SCHEMA_V1.to_string(),
        operation: postfiat_types::FastPayOperationKindV1::Transfer,
        origin: postfiat_types::FastPayFenceOriginV1::OrderedRecovery,
        committee_epoch: 1,
        registry_root: "42".repeat(48),
        lock_id: "43".repeat(48),
        inputs: vec![postfiat_types::OwnedObjectRef { id: "44".repeat(32), version: 1 }],
        decision: postfiat_types::FastPayRecoveryDecisionV1::Cancelled,
        certificate: None,
        decided_at_height: 4,
        next_versions: vec![postfiat_types::OwnedObjectRef { id: "44".repeat(32), version: 2 }],
    }];
    let (bridge, uniswap) = ("e".repeat(96), "f".repeat(96));
    let mut values = Vec::new();
    for effects in [&[][..], &fences[..]] {
        for (bridge_exit_root, pftl_uniswap_receipt_root) in [
            (None, None),
            (Some(bridge.as_str()), None),
            (None, Some(uniswap.as_str())),
            (Some(bridge.as_str()), Some(uniswap.as_str())),
        ] {
            let evidence = BlockEvidence {
                height: 5,
                view: 1,
                parent_hash: &"1".repeat(96),
                proposer: "validator-0",
                batch_kind: "transparent",
                batch_id: &"2".repeat(96),
                state_root: &"3".repeat(96),
                bridge_exit_root,
                pftl_uniswap_receipt_root,
                external_lane_export_root: None,
                time_and_late_votes_root: None,
                receipt_ids: &receipt_ids,
                fastpay_pre_state_effects: effects,
            };
            values.push(block_hash(&genesis, &evidence, &"c".repeat(96)).expect("block hash"));
            values.push(block_proposal_hash_from_evidence(&genesis, &evidence, &"d".repeat(96)).expect("proposal hash"));
            for registry_root in ["a".repeat(96), String::new()] {
                let vote = block_certificate_vote_message(&genesis, &evidence, "validator-0", true, &registry_root)
                    .expect("vote message");
                values.push(postfiat_crypto_provider::hash_hex("postfiat.test.vote_message_pin", &vote));
            }
            let block = match (bridge_exit_root, pftl_uniswap_receipt_root) {
                (None, None) => postfiat_ordering_fast::consensus_v2_block_ref(&domain, 5, "1".repeat(96), "2".repeat(96), "3".repeat(96)),
                (Some(bridge), None) => postfiat_ordering_fast::consensus_v2_block_ref_with_bridge_exit_root(
                    &domain, 5, "1".repeat(96), "2".repeat(96), "3".repeat(96), bridge,
                ),
                (bridge, Some(uniswap)) => postfiat_ordering_fast::consensus_v2_block_ref_with_commitment_roots(
                    &domain, 5, "1".repeat(96), "2".repeat(96), "3".repeat(96), bridge.map(str::to_string), uniswap,
                ),
            };
            values.push(block.expect("consensus v2 block").block_id);
        }
    }
    // Per FastPay array (empty, then one fence) and header variant (no root,
    // bridge-exit root, PFTL-Uniswap root, both): block hash, proposal hash,
    // vote-message digest with a registry root, without one, consensus v2
    // block id.
    let expected = [
        "34fea2e2ad5af642c0d764eb5009fc2a4500dbfef37c38125d925bb94aed159071a0144a94843f0579592cdd93f077f9",
        "6e88a13f5470ac7ed85107370b3c7eea9b09d41a339f7aca1a3e27577fbbc424862e0a8e76a05fa7c84d918de5f1ac09",
        "3708b97f9061746d0abc8a75242b2734d8920a116fdd88f346d709f98ef9f0002703b4adf6f5577730309644b1f8d40e",
        "f6bbbcb8d19c53c01814f54d82ffa1d9909aa0e7041898431d5f2eebf158dbe6740a3d1abb0ad49b5c8f70a208c314e9",
        "22905f922156b15ae3a648451171cc7ff34086b69493082de8ae3cd400a80b6a18266ed9e90c2d111381c1bdf180a97f",
        "67b352f21b847efc9efdee426ef5faded4236411dd32189c02b37ca4cb54ba9a9797a9ce7a0ce1f395a624ce1c247626",
        "4ce2c2174495bfc6ce801862b1d584f2ce2ab9373420f465d7c25cc08c16a78933e55b4fb9f886e00969577ffb368c95",
        "90ab2160020855bb5cd608fbba4b124d76d110d91e9eeac8d0e4af4508c60649e806161bbbc509a00b45980630277b18",
        "9792464ef4b7759b4b38392e9c0af7f707785384872ce00ce4992b5d32fb1037c1d45d5f283e8d60b5034f98d21772a3",
        "8bf2b730aa8769993e3ba862a8b58041a7bbaa80917c6ab5146a5d2bd3783fce65db59f88b4cffd5243e7c2a7bf54cd7",
        "a2bbb53de9e7ee0f8223570000120ec5f86cd312a68f2420faa91a72aec429d622d178b6e48a7b3f1d0a51b82f081f76",
        "517cd6d714d7fb80a3394422f4dfc609047d41a0430108f4d1b5ab65f4bbcabc828a98b2fdcf85d74f82fe1fc4d41d13",
        "bb8ff901d9cac8924f99b5b5166dcd7708cb271a414786969237c858688983bd405a160f09a6f7921d1b364bf8685ae9",
        "ca7b93439a73856656b14402e4a4c0481e1440a541db26dc466fb58f4b4f47f5158287fa973980f0a9073d75cddc48a6",
        "a789b7be07d1a3449a02ed4ea83142c0fa99338d54fd110c799ab556175f93cc16ba19eac5a009a0626b068b4700dbbf",
        "d664052b432488ac3ab7d3552610dfd8266cf7a55647fdf582a3433e9e0bf1dd3c91e700f9a64532a3ef4249ef032ea9",
        "15ea0b1781104df5813deec1b76a16c6d2280cd7ba1055f98d131ce089c111d353e32e151dcca9df510395d0401ce7f1",
        "a9c6c9f50f1c4c38abb6919ad7d72583215b9dfa1ecce4cdb82ce5a120ba8e7dfd3ccd46780d675d0e02b400b584de45",
        "ad59989a14e64fe2c2354c8a329454390fa89306b564a9fdf98ce96cb8847970b2d87489e7d47fb10e8e3eefd3abd2ff",
        "fa60977290fd1d51c75993b6ff5d39bd90a8cfcb524bdfc983f2b2f49579bddcb6e1c4cbe9e206757886c42c07aa08c5",
        "d7ffa77f3f70f201304cee2837f10e1f07269ce48354f218bd74dc1b03db0f86776d35f88f539bf62939e1cc73df971d",
        "e114dca81ffb378ed7bbc9821e94dc4c08493cd27e8475f47d09a8abced9b97c47f9d619c4b65ca0b3b11eaa6211d5d5",
        "f7695b34df4c3b0ac5f23a1c532da9fd8cbdff4b22ea99d810e0d1427187dcf8a8e26b036c9787b2ebace744d7ad563b",
        "cdea573aac0ce4fd58efc75b1fc87d07629bfe5cbe75f8beb2470973aa3c4ed1b51e49eb1fd85df5ed3e3d26adfab47d",
        "22905f922156b15ae3a648451171cc7ff34086b69493082de8ae3cd400a80b6a18266ed9e90c2d111381c1bdf180a97f",
        "26ba483aa2550d6611b84b1ea3e086a362243fede0c2bd8702a2b8b6c3ecd163d01de0779780177ef13a806630e9c521",
        "a406354d3ae3a1c237ecaa8bee326776eb5fefe7938417d0a02b3602da046df9a38e7952be59ee923b8a1a2a6937956d",
        "1d869d2d4cfb627d24b1dc18aff24672b826f29875ed8e1ec107d9ddc2c449da2d46dc9690fb007a32074e7b75379b85",
        "ba5d5a5e9cbd4b063cf943201cf91fdd0eca516ef24f4f8f578d59421fcc8fde9a24f9b90c06106db14b098b1976b8f1",
        "8bf2b730aa8769993e3ba862a8b58041a7bbaa80917c6ab5146a5d2bd3783fce65db59f88b4cffd5243e7c2a7bf54cd7",
        "d12a380996c93138a3e64a9db2fb4d8cf74db20c03601fbd7c0e963154dd2f9948c15edd6c7b035e1519cf2c35658079",
        "1654af38f243f9fac50dc20c1c8eeca8b43bec725051def83f2e999ee59641f5709d8904f3794c6e69b8d35654dcc2c3",
        "1128d9e5accabd3f016b7472015c52ed2e78e88f738eb89df4409b99f7b92c93203058eb5e14afb52fe6c762e1695bde",
        "89f5f015d75b0cd3451e2408f2ed44f7e680ad057884e746d52caca5ae92b8b412d02fdc49fac03d22c1e6ffca2cf7ad",
        "a789b7be07d1a3449a02ed4ea83142c0fa99338d54fd110c799ab556175f93cc16ba19eac5a009a0626b068b4700dbbf",
        "5b745df33a7db2407a6ff039bfde356f5f7478ddf0384dda0c1d4dc84060180369da8645f86106a9e73a8be2ef0bef3f",
        "dac14f8bee904be011971a42c669fefd2ed7c3a684841d6efe7c41ff4579352c01d24e17b5b856b47f36d7df12459568",
        "86f887c8d28dfc37860c2c7d347edbdd8eb0436d867089502790d668375695748ac1ade8f88c3367ffbb30e7bf9de359",
        "466f0446a18e3a40cd0246b259310a6e79e5fc61239b5843a4cb582351adf108391b4fe52562d7cf016b0b4cd7dc28d6",
        "fa60977290fd1d51c75993b6ff5d39bd90a8cfcb524bdfc983f2b2f49579bddcb6e1c4cbe9e206757886c42c07aa08c5",
    ];
    assert_eq!(values, expected);
}
