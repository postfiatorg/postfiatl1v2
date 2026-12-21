//! Compare admission in a long-lived node with a separately built reference revision.
use super::*;
use postfiat_types::{
    FastAssetDefinitionHashV1, FastAssetIdV1, FastAssetRuleV1, FastLaneDepositV1,
    FastLanePrimaryOperationV1, FastLanePrimaryTransactionV1, FastSwapChainDomainV1,
    FastSwapCommitteeDomainV1, FastSwapCommitteeRootV1, FastSwapCommitteeV1, FastSwapOpaqueHashV1,
    FastSwapValidatorV1, SignedFastLaneDepositV1, FASTLANE_DEPOSIT_CONTEXT_V1,
    FASTSWAP_SCHEMA_VERSION_V1,
};
use std::process::Command;

fn install_deposit_rules(
    net: &Net,
    keys: &[DevKeyFile],
) -> (FastSwapChainDomainV1, FastAssetRuleV1, FastAssetRuleV1) {
    let domain = FastSwapChainDomainV1 {
        chain_id: net.genesis.chain_id.clone(),
        genesis_hash: FastSwapOpaqueHashV1(
            hex_to_bytes(&genesis_hash(&net.genesis))
                .unwrap()
                .try_into()
                .unwrap(),
        ),
        protocol_version: net.genesis.protocol_version,
    };
    let mut committee = FastSwapCommitteeV1 {
        domain: FastSwapCommitteeDomainV1 {
            chain: domain.clone(),
            fastswap_schema_version: FASTSWAP_SCHEMA_VERSION_V1,
            committee_epoch: 1,
            committee_root: FastSwapCommitteeRootV1::ZERO,
            validator_count: 4,
            quorum: 3,
        },
        validators: keys[..4]
            .iter()
            .enumerate()
            .map(|(index, key)| FastSwapValidatorV1 {
                validator_id: format!("validator-{index}"),
                public_key: hex_to_bytes(&key.public_key_hex).unwrap(),
            })
            .collect(),
    };
    committee.domain.committee_root = committee.computed_root().unwrap();
    let rule = FastAssetRuleV1 {
        asset_id: FastAssetIdV1::native_pft(),
        asset_definition_hash: FastAssetDefinitionHashV1::ZERO,
        issuer_address: "native".into(),
        issuer_control_pubkey: vec![1],
        requires_authorization: false,
        freeze_enabled: false,
        clawback_enabled: false,
        fast_lane_enabled: true,
        valid_from_height: 1,
        valid_through_height: 100,
    };
    let mut ledger = net.store.read_ledger().unwrap();
    ledger.fastswap_committees.push(committee);
    ledger.fast_lane_asset_rules.push(rule.clone());
    let asset =
        AssetDefinition::new(&net.genesis.chain_id, &keys[0].address, "LANE", 1, 2).unwrap();
    let mut line = TrustLine::new(
        &keys[5].address,
        &asset.issuer,
        &asset.asset_id,
        1000,
        TRUSTLINE_STATE_EXPANSION_FEE,
    )
    .unwrap();
    line.balance = 100;
    line.authorized = true;
    let issued = FastAssetRuleV1 {
        asset_id: FastAssetIdV1(hex_to_bytes(&asset.asset_id).unwrap().try_into().unwrap()),
        asset_definition_hash: postfiat_execution::fastswap_bridge::asset_definition_hash(&asset)
            .unwrap(),
        issuer_address: asset.issuer.clone(),
        requires_authorization: asset.requires_authorization,
        freeze_enabled: asset.freeze_enabled,
        clawback_enabled: asset.clawback_enabled,
        ..rule.clone()
    };
    ledger.fast_lane_asset_rules.push(issued.clone());
    ledger.asset_definitions.push(asset);
    ledger.trustlines.push(line);
    net.store.write_ledger(&ledger).unwrap();
    (domain, rule, issued)
}

fn sign_deposit(
    key: &DevKeyFile,
    domain: &FastSwapChainDomainV1,
    rule: &FastAssetRuleV1,
    sequence: u64,
) -> FastLanePrimaryTransactionV1 {
    let public_key = hex_to_bytes(&key.public_key_hex).unwrap();
    let deposit = FastLaneDepositV1 {
        everyday_intent: None,
        domain: domain.clone(),
        source_address: key.address.clone(),
        source_pubkey: public_key.clone(),
        sequence,
        fee_pft: 100,
        destination_owner_pubkey: public_key,
        destination_holder_permit_id: None,
        asset_id: rule.asset_id,
        asset_rule_hash: rule.rule_hash().unwrap(),
        amount_atoms: 10,
        nonce: [3; 32],
    };
    let signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
        &hex_to_bytes(&key.private_key_hex).unwrap(),
        &deposit.signing_bytes().unwrap(),
        FASTLANE_DEPOSIT_CONTEXT_V1,
    )
    .unwrap();
    FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::Deposit {
            signed: SignedFastLaneDepositV1 {
                deposit,
                signature,
                algorithm_id: ML_DSA_65_ALGORITHM.into(),
            },
        },
    }
}

struct Submission {
    method: &'static str,
    flag: &'static str,
    json: String,
}

impl Submission {
    fn new(method: &'static str, flag: &'static str, signed: impl serde::Serialize) -> Self {
        Self {
            method,
            flag,
            json: serde_json::to_string(&signed).unwrap(),
        }
    }

    fn submit(&self, dir: &Path) -> io::Result<String> {
        let data_dir = dir.to_owned();
        match self.method {
            "mempool_submit_signed_escrow_transaction" => {
                submit_signed_escrow_transaction_json_to_mempool(
                    SignedEscrowTransactionJsonSubmitOptions {
                        data_dir,
                        signed_escrow_transaction_json: self.json.clone(),
                    },
                )
                .map(|entry| entry.tx_id)
            }
            "mempool_submit_signed_atomic_swap_transaction" => {
                submit_signed_atomic_swap_transaction_json_to_mempool(
                    SignedAtomicSwapTransactionJsonSubmitOptions {
                        data_dir,
                        signed_atomic_swap_transaction_json: self.json.clone(),
                    },
                )
                .map(|e| e.tx_id)
            }
            "mempool_submit_fastlane_primary" => {
                admit_fastlane_primary_to_mempool(dir, serde_json::from_str(&self.json).unwrap())
                    .map(|e| e.tx_id)
            }
            "mempool_submit_signed_asset_transaction" => {
                submit_signed_asset_transaction_json_to_mempool(
                    SignedAssetTransactionJsonSubmitOptions {
                        data_dir,
                        signed_asset_transaction_json: self.json.clone(),
                    },
                )
                .map(|e| e.tx_id)
            }
            "mempool_submit_signed_nft_transaction" => {
                submit_signed_nft_transaction_json_to_mempool(
                    SignedNftTransactionJsonSubmitOptions {
                        data_dir,
                        signed_nft_transaction_json: self.json.clone(),
                    },
                )
                .map(|e| e.tx_id)
            }
            "mempool_submit_signed_offer_transaction" => {
                submit_signed_offer_transaction_json_to_mempool(
                    SignedOfferTransactionJsonSubmitOptions {
                        data_dir,
                        signed_offer_transaction_json: self.json.clone(),
                    },
                )
                .map(|e| e.tx_id)
            }
            _ => unreachable!(),
        }
    }

    fn compare(&self, current: &Net, old: &Net, binary: &Path, accepted: bool) -> Option<String> {
        let result = self.submit(&current.data_dir);
        assert_eq!(result.is_ok(), accepted, "{}: {result:?}", self.method);
        let output = Command::new(binary)
            .args(["rpc", "--method", self.method, "--data-dir"])
            .arg(&old.data_dir)
            .args([self.flag, &self.json])
            .output()
            .expect("run reference");
        let response: serde_json::Value =
            serde_json::from_slice(&output.stdout).expect("reference RPC response");
        assert_eq!(
            output.status.success(),
            accepted,
            "{}: {}",
            self.method,
            response["error"]
        );
        assert_eq!(
            current.store.read_mempool().unwrap(),
            old.store.read_mempool().unwrap(),
            "{}",
            self.method
        );
        if let Ok(id) = result {
            assert_eq!(response["result"]["tx_id"], id);
            Some(id)
        } else {
            assert!(response["error"].is_object(), "expected reference refusal");
            None
        }
    }
}

#[test]
#[ignore = "set POSTFIAT_ADMISSION_REFERENCE_NODE to a node built from the comparison revision"]
fn randomized_family_admission_matches_reference_node() {
    let binary = PathBuf::from(
        std::env::var_os("POSTFIAT_ADMISSION_REFERENCE_NODE").expect("reference node path"),
    );
    let current = init_net("admission-family-equivalence");
    let keys: Vec<_> = (600..607).map(key_from_seed).collect();
    fund(&current, &keys, FUNDING);
    let (swap, low_fee) = super::super::atomic_swap_consensus::install_admission_swap_fixture(
        &current.store,
        &keys[2].address,
    );
    let (domain, rule, issued) = install_deposit_rules(&current, &keys);
    let ledger = current.store.read_ledger().unwrap();
    let candidates = |sequence, swap: &SignedAtomicSwapTransaction| {
        let asset = signed_asset_transaction_for_test(
            &current.genesis,
            &ledger,
            &keys[0].address,
            &keys[0].public_key_hex,
            &keys[0].private_key_hex,
            ASSET_CREATE_TRANSACTION_KIND,
            sequence,
            AssetTransactionOperation::AssetCreate(AssetCreateOperation {
                issuer: keys[0].address.clone(),
                code: "VIEW".into(),
                version: 1,
                precision: 2,
                display_name: "Admission fixture".into(),
                max_supply: Some(1000),
                requires_authorization: false,
                freeze_enabled: false,
                clawback_enabled: false,
            }),
        );
        let nft = signed_nft_transaction_for_test(
            &current.genesis,
            &ledger,
            &keys[1].address,
            &keys[1].public_key_hex,
            &keys[1].private_key_hex,
            NFT_MINT_TRANSACTION_KIND,
            sequence,
            NftTransactionOperation::NftMint(NftMintOperation {
                issuer: keys[1].address.clone(),
                collection_id: "NFT-003".into(),
                serial: 1,
                owner: keys[1].address.clone(),
                metadata_hash: "ab".repeat(32),
                metadata_uri: "ipfs://admission".into(),
                flags: NFT_FLAG_TRANSFERABLE,
                collection_flags: 0,
                issuer_transfer_fee: 0,
            }),
        );
        let offer = signed_offer_transaction_for_test(
            &current.genesis,
            &ledger,
            &keys[2].address,
            &keys[2].public_key_hex,
            &keys[2].private_key_hex,
            OFFER_CREATE_TRANSACTION_KIND,
            sequence,
            OfferTransactionOperation::OfferCreate(OfferCreateOperation {
                owner: keys[2].address.clone(),
                taker_gets_asset_id: "PFT".into(),
                taker_gets_amount: 60,
                taker_pays_asset_id: swap.unsigned.leg_0.asset_id.clone(),
                taker_pays_amount: 30,
                expiration_height: 100,
            }),
        );
        let owned = super::super::fastpay_payment_safety::signed_owned_deposit_for_test(
            &current.genesis,
            &keys[4],
            hex_to_bytes(&keys[4].public_key_hex).unwrap(),
            sequence,
            10,
            [4; 32],
        );
        vec![
            Submission::new(
                "mempool_submit_signed_escrow_transaction",
                "--signed-escrow-transaction-json",
                sign_escrow_create(
                    &current,
                    &ledger,
                    &keys[6],
                    &keys[0].address,
                    1,
                    sequence,
                    12,
                ),
            ),
            Submission::new(
                "mempool_submit_signed_asset_transaction",
                "--signed-asset-transaction-json",
                asset,
            ),
            Submission::new(
                "mempool_submit_signed_nft_transaction",
                "--signed-nft-transaction-json",
                nft,
            ),
            Submission::new(
                "mempool_submit_signed_offer_transaction",
                "--signed-offer-transaction-json",
                offer,
            ),
            Submission::new(
                "mempool_submit_fastlane_primary",
                "--fastlane-primary-json",
                sign_deposit(&keys[3], &domain, &rule, sequence),
            ),
            Submission::new(
                "mempool_submit_fastlane_primary",
                "--fastlane-primary-json",
                owned,
            ),
            Submission::new(
                "mempool_submit_fastlane_primary",
                "--fastlane-primary-json",
                sign_deposit(&keys[5], &domain, &issued, sequence),
            ),
            Submission::new(
                "mempool_submit_signed_atomic_swap_transaction",
                "--signed-atomic-swap-transaction-json",
                swap,
            ),
        ]
    };
    let old_dir = unique_test_dir("admission-family-reference");
    copy_dir(&current.data_dir, &old_dir);
    let old = open_net(old_dir);
    let good = candidates(1, &swap);
    let early = candidates(2, &low_fee);
    let mut rng = Lcg(143);
    let mut order: Vec<_> = (0..good.len()).collect();
    for round in 0..2 {
        for end in (1..order.len()).rev() {
            let pick = rng.below((end + 1) as u64) as usize;
            order.swap(end, pick);
        }
        for (position, &index) in order.iter().enumerate() {
            early[index].compare(&current, &old, &binary, false);
            let id = good[index].compare(&current, &old, &binary, true).unwrap();
            good[index].compare(&current, &old, &binary, false);
            if round == 0 {
                for net in [&current, &old] {
                    assert_eq!(
                        net.store
                            .retain_mempool_tx_ids(|tx_id| tx_id != id)
                            .unwrap(),
                        1
                    );
                }
            }
            if position == order.len() / 2 {
                view_test::drop_view(&ledger);
            }
        }
    }
    let mut included = 0;
    while !current.store.read_mempool().unwrap().is_empty() {
        let limit = 1 + rng.below(3) as usize;
        let (batch, receipts) = include(&current, "family", limit);
        let batch_path = old.data_dir.join("family.json");
        let output = Command::new(&binary)
            .arg("mempool-batch")
            .arg("--data-dir")
            .arg(&old.data_dir)
            .arg("--batch-file")
            .arg(&batch_path)
            .arg("--max-transactions")
            .arg(limit.to_string())
            .output()
            .unwrap();
        assert!(output.status.success(), "reference batch");
        assert_eq!(
            batch,
            serde_json::from_slice::<TransactionBatch>(&output.stdout).unwrap()
        );
        let output = Command::new(&binary)
            .arg("apply-batch")
            .arg("--data-dir")
            .arg(&old.data_dir)
            .arg("--batch-file")
            .arg(&batch_path)
            .output()
            .unwrap();
        assert!(output.status.success(), "reference apply");
        assert_eq!(
            receipts,
            serde_json::from_slice::<Vec<Receipt>>(&output.stdout).unwrap()
        );
        assert!(receipts.iter().all(|r| r.accepted));
        assert!(!receipts.is_empty());
        included += receipts.len();
        // Entries selected in this block now have committed sequences. The
        // others are still pending. Both populations must refuse resubmission.
        for &index in &order {
            good[index].compare(&current, &old, &binary, false);
        }
        assert_eq!(
            current.store.read_mempool().unwrap(),
            old.store.read_mempool().unwrap()
        );
        assert_eq!(
            current.store.read_ledger().unwrap(),
            old.store.read_ledger().unwrap()
        );
        assert_eq!(
            current.store.read_chain_tip().unwrap(),
            old.store.read_chain_tip().unwrap()
        );
    }
    assert_eq!(included, good.len());
    fs::remove_dir_all(current.data_dir).unwrap();
    fs::remove_dir_all(old.data_dir).unwrap();
}

#[test]
fn swap_and_fastlane_admission_check_available_balances() {
    let net = init_net("admission-deposit-balances");
    let keys: Vec<_> = (620..626).map(key_from_seed).collect();
    fund(&net, &keys, FUNDING);
    let (mut swap, mut low_fee) =
        super::super::atomic_swap_consensus::install_admission_swap_fixture(
            &net.store,
            &keys[2].address,
        );
    let (domain, rule, issued) = install_deposit_rules(&net, &keys);
    let submit_swap = |tx: &SignedAtomicSwapTransaction| {
        submit_signed_atomic_swap_transaction_json_to_mempool(
            SignedAtomicSwapTransactionJsonSubmitOptions {
                data_dir: net.data_dir.clone(),
                signed_atomic_swap_transaction_json: serde_json::to_string(tx).unwrap(),
            },
        )
    };
    flip_signature(&mut low_fee.authorization_0.signature_hex);
    flip_signature(&mut swap.authorization_0.signature_hex);
    view_test::take_precheck_refusals();
    postfiat_crypto_provider::take_signature_verifications();
    assert!(submit_swap(&low_fee)
        .unwrap_err()
        .to_string()
        .contains("fee_too_low"));
    assert_eq!(view_test::take_precheck_refusals(), 1);
    assert_eq!(postfiat_crypto_provider::take_signature_verifications(), 0);
    let mut ledger = net.store.read_ledger().unwrap();
    let leg = &swap.unsigned.leg_0;
    let row = ledger
        .trustlines
        .iter_mut()
        .find(|l| l.account == leg.owner && l.asset_id == leg.asset_id)
        .unwrap();
    row.balance = leg.amount - 1;
    let row = ledger
        .trustlines
        .iter_mut()
        .find(|l| l.account == keys[5].address && l.asset_id == bytes_to_hex(&issued.asset_id.0))
        .unwrap();
    row.balance = 9;
    ledger.account_mut(&keys[3].address).unwrap().balance = 11;
    net.store.write_ledger(&ledger).unwrap();
    assert!(submit_swap(&swap)
        .unwrap_err()
        .to_string()
        .contains("insufficient_issued_balance"));
    assert_eq!(view_test::take_precheck_refusals(), 1);
    assert_eq!(postfiat_crypto_provider::take_signature_verifications(), 0);
    let owned = super::super::fastpay_payment_safety::signed_owned_deposit_for_test(
        &net.genesis,
        &keys[3],
        hex_to_bytes(&keys[2].public_key_hex).unwrap(),
        1,
        12,
        [1; 32],
    );
    for (mut tx, reason) in [
        (
            sign_deposit(&keys[3], &domain, &rule, 1),
            "InsufficientBalance",
        ),
        (
            sign_deposit(&keys[5], &domain, &issued, 1),
            "InsufficientBalance",
        ),
        (owned, "NotConserved"),
    ] {
        match &mut tx.operation {
            FastLanePrimaryOperationV1::Deposit { signed } => signed.signature[0] ^= 1,
            FastLanePrimaryOperationV1::OwnedDeposit { signed } => signed.signature[0] ^= 1,
            _ => unreachable!(),
        }
        let err = admit_fastlane_primary_to_mempool(&net.data_dir, tx).unwrap_err();
        assert!(err.to_string().contains(reason), "{err}");
        assert_eq!(view_test::take_precheck_refusals(), 1);
        assert_eq!(postfiat_crypto_provider::take_signature_verifications(), 0);
    }
    assert!(net.store.read_mempool().unwrap().is_empty());
    assert_eq!(net.store.read_ledger().unwrap(), ledger);
    fs::remove_dir_all(net.data_dir).unwrap();
}

#[test]
fn mixed_admission_work_by_pending_count() {
    let net = init_net("mixed-admission-work");
    let keys: Vec<_> = (800..823).map(key_from_seed).collect();
    fund(&net, &keys, FUNDING / 2);
    let (swap, low_fee) = super::super::atomic_swap_consensus::install_admission_swap_fixture(
        &net.store,
        &keys[2].address,
    );
    let (domain, rule, _) = install_deposit_rules(&net, &keys[..6]);
    let ledger = net.store.read_ledger().unwrap();
    let fee = transfer_fee(&net, &ledger, &keys[7], &keys[6].address);
    let mut pool = Vec::new();
    for key in &keys[7..] {
        for sequence in 1..=64 {
            let tx = sign_transfer(&net, key, &keys[6].address, 1, fee, sequence);
            pool.push(MempoolEntry::new(transfer_tx_id(&tx), tx));
        }
    }
    let deposit = sign_deposit(&keys[3], &domain, &rule, 1);
    let deposit_id = bytes_to_hex(&deposit.tx_id().unwrap().0);
    let submit_swap = |swap: &SignedAtomicSwapTransaction| {
        admit_signed_atomic_swap_to_mempool(&net.data_dir, swap.clone())
    };
    let counts = || {
        (
            postfiat_crypto_provider::take_signature_verifications(),
            postfiat_storage::take_mempool_reads(),
        )
    };
    let early = sign_escrow_create(&net, &ledger, &keys[6], &keys[0].address, 1, 2, 1);
    let good = sign_escrow_create(&net, &ledger, &keys[6], &keys[0].address, 1, 1, 1);
    view_test::set_shadow_check(false);
    for n in [0usize, 256, 1023] {
        let mut state = MempoolState::empty();
        if n != 0 {
            state.pending = pool[..n - 1].to_vec();
            state
                .pending_fastlane_primary
                .push(MempoolFastLanePrimaryEntry::new(
                    deposit_id.clone(),
                    deposit.clone(),
                ));
        }
        net.store.write_mempool(&state).unwrap();
        prepare_finality_admission(&net.data_dir).unwrap();
        counts();
        prepare_finality_admission(&net.data_dir).unwrap();
        assert_eq!(counts(), (0, 0));
        assert!(submit_swap(&low_fee)
            .unwrap_err()
            .to_string()
            .contains("fee_too_low"));
        assert_eq!(counts(), (0, 0));
        assert!(submit_escrow(&net, &early)
            .unwrap_err()
            .to_string()
            .contains("bad_sequence"));
        assert_eq!(counts(), (0, 0));
        let mut invalid = swap.clone();
        flip_signature(&mut invalid.authorization_1.signature_hex);
        let error = submit_swap(&invalid).unwrap_err();
        assert!(error.to_string().contains("signature"), "{error}");
        let (verified, reads) = counts();
        assert_eq!(verified, 2);
        assert_eq!(reads, 0);
        submit_escrow(&net, &good).unwrap();
        assert_eq!(counts(), (1, 0));
        let snapshot = admission_snapshot(&net.store).unwrap();
        assert_eq!(snapshot.pending_escrow_transactions.len(), 1);
        view_test::ENTRY_COMPARISONS.with(|n| n.set(0));
        let bridge_governance = net.store.read_governance().unwrap();
        let execution = crate::mempool_pending_view::PendingExecution {
            genesis: &net.genesis,
            block_height: next_block_height_from_chain_tip(&net.store, &net.genesis).unwrap(),
            compatibility: asset_execution_compatibility_from_store(&net.store, &bridge_governance)
                .unwrap(),
            orchard_balances: &[],
        };
        snapshot
            .checkpoint(
                &ledger,
                &execution,
                crate::mempool_pending_view::PendingStage::Escrows,
            )
            .unwrap();
        assert_eq!(view_test::ENTRY_COMPARISONS.with(|n| n.get()), 0);
        assert_eq!(counts(), (0, 0));
        net.store.write_mempool(&state).unwrap();
        prepare_finality_admission(&net.data_dir).unwrap();
        counts();
        submit_swap(&swap).unwrap();
        let cost = counts();
        eprintln!("swap admission {n}: {cost:?}");
        assert_eq!(cost, (2 + u64::from(n != 0), 0));
    }
    let mut state = MempoolState::empty();
    let stale = sign_deposit(&keys[3], &domain, &rule, 3);
    state
        .pending_fastlane_primary
        .push(MempoolFastLanePrimaryEntry::new(
            bytes_to_hex(&stale.tx_id().unwrap().0),
            stale,
        ));
    state
        .pending_escrow_transactions
        .push(MempoolEscrowTransactionEntry::new(
            escrow_transaction_tx_id(&good),
            good.clone(),
        ));
    net.store.write_mempool(&state).unwrap();
    let future = sign_escrow_create(&net, &ledger, &keys[6], &keys[0].address, 1, 3, 2);
    for warm in [false, true] {
        counts();
        let error = submit_escrow(&net, &future).unwrap_err();
        assert!(error.to_string().contains("bad_sequence"), "{error}");
        let (verified, _) = counts();
        assert_eq!(verified == 0, warm);
    }
    view_test::set_shadow_check(true);
    fs::remove_dir_all(net.data_dir).unwrap();
}
